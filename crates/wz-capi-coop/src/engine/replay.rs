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
//! (`announce` and `retract`, by the one walk of the faces, `fan_out`).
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
//! ([`TurnEnd::EndsLink`]). A send refused by a stream whose sends had ended, its writer gone, gives
//! the replay up and leaves the link to its receive, paced or not: the receive ends it once it has
//! read what its peer sent before its end, which an end asked of the link would lose, as a client
//! that closes right after its put leaves its put behind it.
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

use core::ops::Range;
use wz_capi_port::EngineCallbacks;

use super::link_sets;
use super::CoopLinks;
use super::LinkActions;
use super::{DynSink, SinkOf};
use wz_runtime_coop::faces::{FacePlaces, FaceRecord};
use wz_runtime_coop::ClockSource;
#[cfg(feature = "group")]
use wz_session_core::declare_form::GroupDeclaration;
#[cfg(wz_initial_final)]
use wz_session_core::extbound::INITIAL_INTEREST_ID;
#[cfg(feature = "group")]
use wz_session_core::lent_control::declare_kexpr;
use wz_session_core::link_life::LinkPhase;
use wz_session_core::link_restriction::{FaceLink, RowLinks};
#[cfg(feature = "group")]
use wz_session_core::locality::Locality;
#[cfg(feature = "group")]
use wz_session_core::multicast_reply_sink::MulticastReply;
#[cfg(feature = "group")]
use wz_session_core::multicast_tx::DeclarationReply;
use wz_session_core::named_key::NamedKey;
#[cfg(feature = "interest-answer")]
use wz_session_core::pubsub::{LinkInterest, LinkKey, SubscriberPeer};
use wz_session_core::replay_cursor::{Insertion, Removal, ReplayCursor};
use wz_session_core::replay_pacing::{RefusalStep, ReplayPacing};
use wz_session_core::row_callback::ListenerKind;
#[cfg(any(feature = "group", feature = "interest-answer"))]
use wz_session_core::wireexpr_resolve::KeyexprBuf;
// The trait of the one send that reads it, the initial interest's Final.
use wz_session_control::owed::{write_owed, WriteEnd, Wrote};
#[cfg(wz_plans)]
use wz_session_control::Texts;
use wz_session_control::{Change, ControlMsg};
#[cfg(wz_plans)]
use wz_session_core::named_key::KeyShape;
#[cfg(wz_initial_final)]
use wz_session_core::response_sink::DeclareReplySink;
use wz_session_core::session_actions::DeclaredKind;
use wz_session_core::session_tables::told::Owed;
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable};
use wz_session_core::slot_map::Handle;
use wz_session_core::wire_id::EntityId;
#[cfg(any(feature = "interest-answer", feature = "group"))]
use wz_session_core::wire_id::ExprId;
use wz_session_core::WhatAmI;

#[cfg(wz_plans)]
use super::plan::{Plan, Span};
#[cfg(not(wz_plans))]
use super::Timing as _;
use super::{EngineHalf, EngineState, Face};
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
/// liveliness subscriber, a token, a queryable and a matching listener, whose rows are that table's, so a row's place is
/// its rank among them.
fn lap_of(table: DeclaredTable) -> DeclaredTable {
    match table {
        DeclaredTable::LivelinessSubscribers
        | DeclaredTable::Tokens
        | DeclaredTable::Queryables
        | DeclaredTable::MatchingListeners => DeclaredTable::Subscribers,
        #[cfg(feature = "open-plan")]
        DeclaredTable::Aggregates => DeclaredTable::Subscribers,
        other => other,
    }
}

/// A turn of a transfer, as [`Replay::plan`] lays it out.
struct Turn {
    /// The places of the sequence the turn tells.
    places: Range<usize>,
    /// Where the replay stands once the turn told its places; idle in a build that reaches no
    /// pace.
    cursor: ReplayCursor,
    /// What the turn sends once its places are told, when it is the turn that leaves nothing owed.
    end: Option<Delta<'static>>,
    /// Whether the places are fewer than the pace's burst, cut to what a plan has room for: the
    /// rest is the next part of the turn, due at once.
    cut: bool,
}

/// What a transfer of a range of places did ([`transfer_rows`]).
#[derive(Clone, Copy)]
struct Transferred {
    /// Whether the link took any declaration of it, a place with nothing to send counting as
    /// taken.
    told: bool,
    /// Where it stopped short of the range's end, when it did.
    stopped: Option<Stopped>,
}

/// How the sends of a turn went beside what they told ([`Legs::written`]): whether one found a plan
/// with no room left for it, and whether the turn was decided into a plan, which is known to have
/// reached the link only at its write.
#[derive(Clone, Copy, Default)]
struct Written {
    short: bool,
    #[cfg(wz_plans)]
    planned: bool,
}

/// The place a transfer stopped at, and why.
#[derive(Clone, Copy)]
struct Stopped {
    /// The place of the declaration not told.
    at: usize,
    /// Whether the link refused it; a link whose place lent no wire stopped it with no refusal.
    refused: bool,
    /// Whether it is a stream whose sends had ended as it refused it ([`Legs::take_ended`]): its writer
    /// gone, so nothing more is told over it, and its receive ends it.
    ended: bool,
}

/// What a turn of a replay leaves of the link it was told over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TurnEnd {
    /// The link stays; the replay goes on at its next turn, if one is owed.
    Kept,
    /// The replay was given up on a turn the link refused, at once without a pace or when the
    /// pace said so: the link is to end, and the session tells everything again over the next one.
    /// Never for a stream whose sends had ended under the turn, which its receive ends.
    EndsLink,
}

/// How [`Replays::tell_owed`] sends one change to the face's link: what the link answered it.
pub(super) type OwedTell<'t, C, L, Abi> =
    dyn FnMut(&super::FaceLink<'_, C, L, Abi>, Option<DeclaredRow>, &Delta<'_>) -> OwedSend + 't;

/// What a face's link answered one change [`Replays::tell_owed`] sent it ([`OwedTell`]): whether
/// it took it, as [`Legs::tell`] answers, and whether it refused it as a stream whose sends had
/// ended ([`ended_stream`]).
#[derive(Clone, Copy)]
pub(super) struct OwedSend {
    pub(super) took: Option<bool>,
    pub(super) ended: bool,
}

impl OwedSend {
    /// Whether a stream refused the change with its sends ended: nothing more is told over it, and
    /// its receive ends it once it has read what its peer sent before its end.
    fn refused_ended(self) -> bool {
        self.took == Some(false) && self.ended
    }
}

/// What a write of what a face is owed came to ([`Replays::tell_owed`]): what it left of the link,
/// and whether a link refused the declaration the operation fails whole
/// (`Legs::fails_whole_at_write`).
#[derive(Clone, Copy)]
pub(super) struct OwedTurn {
    pub(super) end: TurnEnd,
    pub(super) whole_refused: bool,
}

/// What a declaration sends a link, handed to the walks of the faces by reference: whether the link
/// took it. A trait of one method, so a value handed as `&dyn` has its body made once, where a
/// `dyn Fn`'s table holds `call` and `call_once` apart, each a copy of a small body.
pub(super) trait SendTo<C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// Send it over `actions`: whether the link took it.
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool;

    /// The face at place `at` was told it, `took` whether its link took it: what an operation
    /// keeps of each face its message reaches (a get's legs), told where the message is written,
    /// now or at a plan's write. Nothing by default.
    fn told(&self, _at: usize, _took: bool) {}

    /// The face at place `at` was written nothing of it at a plan's write: the link its leg was
    /// decided on is no longer the face's, having ended between the decision and the write. By
    /// default what an operation keeps of a face whose link refused it ([`Self::told`]). Read by
    /// a plan's write and, where the faces share the send lock, by a get's request written after
    /// the take (`Session::own_after_take`).
    #[cfg(any(wz_plans, all(wz_send_lock, feature = "query")))]
    fn told_no_link(&self, at: usize) {
        self.told(at, false);
    }

    /// Answer the query a group's member asked through `push`, the group's send part under its
    /// row's send place: what the operation's own message is where its query came in on a group
    /// (`Legs::own_group`). Nothing by default: only an answer is told a group as an operation's
    /// own message.
    #[cfg(all(feature = "group", feature = "queryable"))]
    fn answer_group(&self, _push: &dyn super::group::GroupPush) {}
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink, F: Fn(&LinkActions<C, D>) -> bool> SendTo<C, D>
    for F
{
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        self(actions)
    }
}

/// An answer to a query as the operation's own message, which reaches the query's link or the
/// group it came in on: `link` sends it over the link's actions, `group` through the group's
/// send part.
#[cfg(all(feature = "group", feature = "queryable"))]
pub(super) struct Answer<F, G> {
    pub(super) link: F,
    pub(super) group: G,
}

#[cfg(all(feature = "group", feature = "queryable"))]
impl<
        C: ClockSource + 'static,
        D: ?Sized + DynSink,
        F: Fn(&LinkActions<C, D>) -> bool,
        G: Fn(&dyn super::group::GroupPush),
    > SendTo<C, D> for Answer<F, G>
{
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        (self.link)(actions)
    }

    fn answer_group(&self, push: &dyn super::group::GroupPush) {
        (self.group)(push)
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
    /// (`Replays::transfer`): a declaration or a retraction made meanwhile is not told to
    /// it, as the lap reads the tables as they stand when it runs. A build that reaches a pace
    /// keeps the same in its cursor and never sets it.
    lap_owed: bool,
    /// Whether the peer is owed the `DeclareFinal` of the initial interest once it has been told
    /// everything: set when the link comes up, taken by the turn that finishes the replay, and
    /// gone with the link. A replay begun again over the same link (a redeclaration) keeps it.
    #[cfg(wz_initial_final)]
    initial_final: bool,
    /// Whether the last turn's send was refused and the replay waits to try it again: what holds
    /// back the declarations still owed over this link (`Self::held_back`).
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    held_back: bool,
    /// Whether the destination refused a change and left the view: no later change reaches it, and
    /// its link is ended, so its return is a join whose transfer repairs what it missed. Set only
    /// where a refusal excludes (`declaration-refusal-excludes`); gone with the link.
    #[cfg(feature = "declaration-refusal-excludes")]
    excluded: bool,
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
            #[cfg(wz_initial_final)]
            initial_final: false,
            #[cfg(all(feature = "link-sets", feature = "liveliness"))]
            held_back: false,
            #[cfg(feature = "declaration-refusal-excludes")]
            excluded: false,
        }
    }

    /// Whether a change reaches the destination: not once it refused one, where a refusal excludes
    /// (`declaration-refusal-excludes`), until its link is gone; always where a refusal is the
    /// refusing destination's miss alone, as zenoh-pico's peer reads no peer's refusal.
    pub(super) fn admits_changes(&self) -> bool {
        #[cfg(feature = "declaration-refusal-excludes")]
        {
            !self.excluded
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        {
            true
        }
    }

    /// The link has just come up: whether its peer is owed the `DeclareFinal` of the initial
    /// interest after its replay.
    #[cfg(wz_initial_final)]
    fn owe_initial_final(&mut self, owed: bool) {
        self.initial_final = owed;
    }

    /// The end of the transfer, taken once by the turn that leaves nothing owed
    /// ([`Self::plan`]): the `DeclareFinal` of the initial interest when the link owes it.
    fn take_end(&mut self) -> Option<Delta<'static>> {
        #[cfg(wz_initial_final)]
        if core::mem::take(&mut self.initial_final) {
            return Some(Delta::Final(INITIAL_INTEREST_ID));
        }
        None
    }

    /// Whether the link is owed the end of its transfer (`Self::take_end`) still.
    fn owes_end(&self) -> bool {
        #[cfg(wz_initial_final)]
        {
            self.initial_final
        }
        #[cfg(not(wz_initial_final))]
        {
            false
        }
    }

    /// Whether the link is owed a turn of its transfer still: a replay under way, or, in a build
    /// that reaches no pace, the one lap its link came up with.
    fn owes_turn(&self) -> bool {
        !self.finished() || (!ReplayPacing::REACHABLE && self.lap_owed)
    }

    /// The end taken ([`Self::take_end`]) was not sent: it is owed again.
    fn owe_end_again(&mut self) {
        #[cfg(wz_initial_final)]
        {
            self.initial_final = true;
        }
    }

    /// The next turn of the transfer this replay owes, at `now_ms` paced by `pacing`: the places
    /// it tells, at most `room` of them (what a plan has room for, past the end it may send), the
    /// cursor it leaves, and the end it sends after them when it is the turn that leaves nothing
    /// owed ([`Self::take_end`]). In a build that reaches no pace the turn is the one lap of the
    /// whole sequence, and the destination is synced from here on: what is declared or retracted
    /// after it is told as it is made. `None` while no turn is due, or the replay owes nothing.
    fn plan(&mut self, now_ms: u64, pacing: Option<ReplayPacing>, room: usize) -> Option<Turn> {
        let mut cursor = self.cursor;
        let mut cut = false;
        let places = if ReplayPacing::REACHABLE {
            if !cursor.finished() && now_ms < self.next_turn_ms {
                return None;
            }
            let burst = pacing.map_or(usize::MAX, |pace| pace.burst());
            cut = room < burst;
            cursor.turn(burst.min(room))
        } else {
            self.lap_owed = false;
            0..usize::MAX
        };
        let end = if !ReplayPacing::REACHABLE || cursor.finished() {
            self.take_end()
        } else {
            None
        };
        if places.is_empty() && end.is_none() {
            return None;
        }
        Some(Turn {
            places,
            cursor,
            end,
            cut,
        })
    }

    /// Keep what the turn `turn` at `now_ms` paced by `pacing` did (`done`), its sends having
    /// gone as `written` says, and say what the link is left with ([`Self::settle`] under a
    /// pace, [`Self::settle_planned`] for a turn decided into a plan; a refusal ends the link
    /// otherwise). A turn that stopped short resumes at the place it stopped at, one that found no
    /// wire to tell it through, or no room in a plan, having stopped with no refusal; a turn a
    /// plan's room cut short of its burst goes on at once. An end the link did not take stays
    /// owed, unless the turn ends the link, the next link being owed its own.
    fn end_turn(
        &mut self,
        mut turn: Turn,
        done: Transferred,
        written: Written,
        now_ms: u64,
        pacing: Option<ReplayPacing>,
    ) -> TurnEnd {
        // A stream whose sends ended under the turn is told nothing more, and is not ended here: its
        // receive ends it once it has read what its peer sent before its end, which an end asked of
        // it now would lose.
        if done.stopped.is_some_and(|stopped| stopped.ended) {
            self.discard();
            return TurnEnd::Kept;
        }
        let refused = done.stopped.is_some_and(|stopped| stopped.refused);
        let end = if ReplayPacing::REACHABLE {
            if let Some(stopped) = done.stopped {
                turn.cursor.refused(stopped.at);
            }
            #[cfg(wz_plans)]
            let end = if written.planned && !refused {
                self.settle_planned(turn.cursor, done.told, now_ms, pacing)
            } else {
                self.settle(turn.cursor, done.told, refused, now_ms, pacing)
            };
            #[cfg(not(wz_plans))]
            let end = self.settle(turn.cursor, done.told, refused, now_ms, pacing);
            if !refused && (turn.cut || written.short) {
                self.next_turn_ms = now_ms;
            }
            end
        } else if refused {
            TurnEnd::EndsLink
        } else {
            TurnEnd::Kept
        };
        #[cfg(wz_initial_final)]
        if turn.end.is_some() && done.stopped.is_some() && end == TurnEnd::Kept {
            self.initial_final = true;
        }
        end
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
        #[cfg(wz_initial_final)]
        if owes_final {
            self.initial_final = true;
        }
        #[cfg(not(wz_initial_final))]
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
        #[cfg(feature = "declaration-refusal-excludes")]
        {
            self.excluded = false;
        }
        #[cfg(wz_initial_final)]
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
    /// `place` of the replay's order (`Replays::place_of`): once the one lap of a build that reaches no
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
    /// reaches no pace. Asked by the read that steps each face itself (`direct`).
    pub(super) fn turn_due(&self, now_ms: u64) -> bool {
        self.next_turn_ms().is_some_and(|due_ms| now_ms >= due_ms)
    }

    /// Set the replay to tell its peer, from `now_ms` on, the `owed` declarations the session
    /// holds, its first turn due at once. A build that reaches no pace, whose replay is one lap and
    /// keeps no cursor, marks the lap owed: what is declared or retracted before it runs is the
    /// lap's to tell, not the operation's.
    fn start(&mut self, owed: usize, now_ms: u64) {
        if !ReplayPacing::REACHABLE {
            self.lap_owed = true;
            return;
        }
        self.begin(owed, now_ms);
    }

    /// Whether this replay is past the declaration at `place`, so its face, whose link is `link`,
    /// is told it now: in a build that reaches no pace, once the lap its link came up with ran. A
    /// face the declaration's links (`links`) do not admit is told nothing of it, now or in its
    /// replay. The cursor is read as a declaration inserted at `place` would move it, which for one
    /// standing there is whether the replay already passed it.
    fn emits_now(&self, place: usize, link: FaceLink, links: RowLinks) -> bool {
        if !links.admits(link) {
            return false;
        }
        if !ReplayPacing::REACHABLE {
            return !self.lap_owed;
        }
        let mut cursor = self.cursor;
        cursor.inserted(place) == Insertion::EmitNow
    }

    /// A change at `place` reached the face of this replay, whose link is `link`, the change's
    /// `links` naming the links it is for: whether the face is told it now. The cursor moves by the
    /// change whether or not it is: past a declaration made behind it, back over one that went
    /// before it. A face whose replay has not reached the place tells the declaration in its turn,
    /// and was never told one that went before it; in a build that reaches no pace, the replay is
    /// the one lap its link came up with, past everything once it ran. A face that left the view,
    /// or that the change's links do not admit, is told nothing.
    fn meets(&mut self, place: Place, link: FaceLink, links: RowLinks) -> bool {
        self.moved_by(place) && self.admits_changes() && links.admits(link)
    }

    /// Move the cursor by a change at `place`, past a declaration made behind it and back over one
    /// that went before it, so it counts every declaration the session holds: whether the replay
    /// is past the change, which a face whose replay has not reached it tells in its turn.
    fn moved_by(&mut self, place: Place) -> bool {
        if !ReplayPacing::REACHABLE {
            return !self.lap_owed;
        }
        match place {
            Place::Made(made_at, _) => self.cursor.inserted(made_at) == Insertion::EmitNow,
            Place::Gone(gone_at) => self.cursor.removed(gone_at) == Removal::Retract,
        }
    }

    /// The face's link answered the change at `place` it was told as `took` says
    /// ([`Legs::tell`]): a declaration it did not take, refused or with no room in a plan, puts the
    /// replay back to the declaration's place, so its next turn tells it and what follows it.
    /// Whether the face leaves the view for a refusal ([`exclude_refusing`]): where a refusal
    /// excludes (`declaration-refusal-excludes`), unless it fails the change whole
    /// (`refusal_fails_whole`, a client's declaration), which then goes back, so the face missed
    /// nothing that stands.
    fn answered(&mut self, place: Place, took: Option<bool>, refusal_fails_whole: bool) -> bool {
        if let Place::Made(made, _) = place {
            if ReplayPacing::REACHABLE && took != Some(true) {
                self.cursor.refused(made);
            }
        }
        #[cfg(feature = "declaration-refusal-excludes")]
        {
            took == Some(false) && !refusal_fails_whole
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        {
            let _ = (took, refusal_fails_whole);
            false
        }
    }
}

/// What a face is told the session holds: the transfer of its declarations at the session's pace,
/// the announcement of one and its retraction.
pub(super) trait Replays<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The place of the declaration at `rank` of `table`'s slot order in the replay's order.
    /// Only a replay's cursor reads a place, so a build that reaches no pace reads none.
    fn place(&self, table: DeclaredTable, rank: usize) -> usize;

    /// The place in the replay's order of the declaration `declared` names, the one past the last
    /// of its table for a row that names none: its rank in its table's slot order, which the
    /// replay tells them in.
    fn place_of(&self, declared: DeclaredRow) -> usize;

    /// The place in the replay's order of the declaration `declared` names while its table holds it:
    /// `None` for a row that went, which a replay tells no more.
    #[cfg(wz_plans)]
    fn held_place(&self, declared: DeclaredRow) -> Option<usize>;

    /// A write to the face at `at` refused the declaration at `place` (`Replay::refused_at_write`):
    /// what it leaves of the link. A build that reaches no pace forgets a refused live
    /// declaration: its replay is one lap, told under the face's own place and not from a plan.
    #[cfg(wz_plans)]
    fn refused_at_write(
        &mut self,
        at: usize,
        place: usize,
        told: bool,
        owes_final: bool,
        now_ms: u64,
    ) -> TurnEnd;

    /// The link of the face at `at` refused a change at a plan's write: whether the face leaves the
    /// view for it, as one that refused under the lock does ([`exclude_refusing`]), where a refusal
    /// excludes (`declaration-refusal-excludes`); its link is then the caller's to end, after the
    /// session's lock as every end of a link is. Without the feature a refusal is the refusing
    /// face's miss alone, and nothing leaves.
    #[cfg(wz_plans)]
    fn excluded_at_write(&mut self, at: usize) -> bool;

    /// The stream of the face at `at` refused a change at a plan's write with its sends ended, its
    /// writer gone (`Session::leg_refused`): the face's replay is given up, nothing more being
    /// owed over that link, and the link is left to its receive, which ends it.
    #[cfg(wz_plans)]
    fn ended_at_write(&mut self, at: usize);

    /// The link of the face at `at` refused the operation's own message as it was sent, under the
    /// session's lock (`Legs::own`): the face leaves the view and its link is ended, as one whose
    /// link refused it at a plan's write does (`Session::leg_refused`), where a refusal excludes
    /// (`declaration-refusal-excludes`). How the session takes its locks does not decide what a
    /// later operation finds: the excluded face is told nothing more and its next link everything.
    /// Without the feature a refusal is the refusing face's miss alone, and nothing leaves.
    #[cfg(feature = "query")]
    fn exclude_refused_now(&mut self, at: usize);

    /// How many declarations the replay of each face [`fan_out`] walks (its link up and holding a
    /// wire) counts in its sequence, and how many the session holds (`Session::replay_totals`).
    #[cfg(all(test, feature = "std"))]
    fn replay_totals(&mut self) -> (std::vec::Vec<usize>, usize);

    /// How many faces left the view for a refusal and hold their links still
    /// (`Session::excluded_faces`, built where its one reader is).
    #[cfg(all(
        test,
        feature = "std",
        feature = "declaration-refusal-excludes",
        feature = "query"
    ))]
    fn excluded_faces(&mut self) -> usize;

    /// [`Self::announce`] of a declaration its caller takes back when it fails whole: whether it
    /// failed under the lock. Where the session is a client ([`fails_whole`]), a refusal a write
    /// finds after it fails it too, which the write reports to the caller
    /// (`Session::planned_whole`): a plan's, after the lock, and one of a change a link had no room
    /// for.
    fn announce_whole(
        &mut self,
        declared: DeclaredRow,
        ask: GroupAsk<'_>,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

    /// Tell each face of the declaration `declared` names ([`fan_out`]) through `legs`, read off
    /// its row once before any face is walked, and each group the declaration's links reach, in
    /// the group's own words (`GroupFace::tell`), with `ask`, what the declaration asks the groups
    /// that its row keeps no part of: the tables stored it before any link is told of it. Whether
    /// the declaration failed whole: a destination's refusal is that destination's, and the
    /// declaration stands at every other one, as zenoh-pico's peer sends a declaration to each of
    /// its peers and reads no peer's refusal (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_buffer(`), the refusing face's
    /// replay telling it again in its next turn; only where the session is a client, whose one
    /// link is every destination it has, does a refusal fail it ([`fails_whole`]), and then no
    /// group is told of it. A refusal found at a plan's write, after the lock, is the face's
    /// replay's to answer (`Replays::refused_at_write`), and a client's caller's to take back where
    /// it fails the declaration whole ([`Self::announce_whole`]), which `whole` says it does.
    /// Call it once for each declaration.
    fn announce(
        &mut self,
        declared: DeclaredRow,
        ask: GroupAsk<'_>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

    /// Tell the peer of each face that is up, that the links of the declaration `declared` names
    /// admit and whose replay is past it, the declaration again, through `legs`: how many links
    /// took it. A face whose replay has not reached it is told it by the replay, and not counted;
    /// no replay moves, the declaration standing where it stood. Refused for a row that no longer
    /// stands.
    fn reannounce(
        &mut self,
        declared: DeclaredRow,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Result<usize, wz_capi_port::RedeclareRefusal>;

    /// [`Self::reannounce`] of any declaration that stands, a key expression's among them, the
    /// caller having found it standing: how many links took it.
    fn tell_faces_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> usize;

    /// Tell the declaration `declared` names again, as the program declared what it declares once
    /// more: to each face [`Self::tell_faces_again`] tells, and to each group its links reach, in the
    /// group's own words, as [`Self::announce`] tells a new one. A refusal is that link's: the
    /// declaration stands where it was told before.
    fn announce_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>);

    /// The write filter whose place among the Interests was `rank`, read while it stood, went,
    /// with `interest`, the Interest it held last, and `asked_groups`, the id it asked the groups
    /// by, told through the faces `links` (its set, read while it stood) admits: tell each face
    /// whose peer was asked it, and each group asked it, its Final through `legs`, and move every
    /// face's replay past the place ([`Self::retract`]), which a filter that asked nothing held
    /// too. Nothing when `rank` is `None`.
    fn end_interest(
        &mut self,
        interest: Option<EntityId>,
        asked_groups: Option<EntityId>,
        rank: Option<usize>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
    );

    /// The declaration that lay at `place` in the replay's order was removed: tell `gone`, its
    /// retraction when there is one, to each group `links` (the declaration's, read while it
    /// stood) reaches, and to each face ([`fan_out`]) through `legs`, and move every face's
    /// replay past it. Call it once, after the row went, with the place read while it stood: a
    /// send then finds none of the session's tables borrowed. A retraction is told as it is made
    /// or not at all, as a replay tells only declarations that stand: a refusal of one, or a plan
    /// with no room for it, is the refusing link's, whose peer learns what stands when the session
    /// declares over a new link.
    fn retract(
        &mut self,
        place: usize,
        gone: Option<Delta<'_>>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
    );

    /// Tell `change`, of the declaration `row` where it is one, to each group `links` reach, in the
    /// group's own words, through `legs` (`Legs::tell_group`): the one walk of the groups for every
    /// change, as [`fan_out`] is of the faces, sharing the change's `entry` in a plan with it.
    #[cfg(feature = "group")]
    fn tell_groups(
        &self,
        change: &Delta<'_>,
        row: Option<DeclaredRow>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
        entry: &mut EntryAt,
    );

    /// Tell the peer of every face whose link is up everything the session holds again, as a link
    /// that has just come up is told (`begin_replay`), at the session's pace; the count of faces.
    /// What the application asks for when it holds that a peer lost declarations the session made.
    /// A face whose first turn the replay is given up on is not counted: its link ends, and the
    /// read's next look at the face takes it as lost. `legs` is what the caller holds
    /// of the faces, through which each is told, and `now_ms` the time on the session's clock the
    /// replays begin at. A build that writes plans begins each face's replay under the lock and
    /// tells each its first turn from a plan of its own (`Session::redeclare_faces`).
    #[cfg(not(wz_plans))]
    fn redeclare(&mut self, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> usize;

    /// Tell the peer of the face at `at` everything the session holds again (`redeclare`),
    /// through `legs`: whether it was told, which a place with no face, or a face whose link is
    /// not up, is not.
    #[cfg(not(wz_plans))]
    fn redeclare_on(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> bool;

    /// Set every face's replay to owe its peer nothing: the router, made under this hold, tells
    /// each face's peer what the session declares (`EngineHalf::speaks_on_faces`).
    #[cfg(feature = "router")]
    fn quiet_replays(&mut self);

    /// How many declarations `session` holds, which is how many a replay owes.
    fn sequence_len(&self) -> usize;

    /// The link of the face at `at` has been established: begin to tell its peer what the session
    /// holds, and send the first turn of it through `legs` ([`Self::transfer`]); what that turn
    /// leaves of the link. In a build that reaches no pace the first turn is the whole of it. A
    /// build that writes plans begins the replay under the lock and makes the turn apart
    /// (`Session::replay_face`).
    #[cfg(not(wz_plans))]
    fn begin_replay(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd;

    /// Set the replay of the face at `at` to tell its peer, from `now_ms` on, everything the
    /// session holds, its first turn due at once. A build that reaches no pace, whose replay is
    /// one lap and keeps no cursor, marks the lap owed: what is declared or retracted before it
    /// runs is the lap's to tell, not the operation's.
    fn start_replay(&mut self, at: usize, now_ms: u64);

    /// One turn of the state transfer the face at `at` is owed, at `now_ms`, through `legs`,
    /// when one is due ([`Replay::plan`]): the declarations of its places in the replay's order
    /// ([`transfer_rows`]), then, from the turn that leaves nothing owed, the `DeclareFinal` of
    /// the initial interest when the link owes it, as upstream's peer ends what it propagates to
    /// a new face with it. In a build that reaches no pace the one turn is the whole sequence, as
    /// upstream's reopen sends its whole cache of declarations (see the module's note); under a
    /// pace it is a burst, as much of it as a plan has room for, and the next is an interval
    /// away. What the turn leaves of the link: [`TurnEnd::EndsLink`] when the transfer was given
    /// up on a refused send, at once without a pace or when the pace says so, which the caller
    /// answers by ending the link, as the reopen clears a transport it could not send a
    /// declaration over.
    fn transfer(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd;

    /// The link of the face at `at` has just come up, its peer met as `peer_hat` says
    /// (`SessionLinkActions::meets_remote_as_peer_hat`, read off the link as it came up): owe
    /// its peer the `DeclareFinal` of the initial interest once the replay has told it
    /// everything when the session's config ends a push so and the two meet as the peer hat's
    /// two north-bound peers, over a link it dialled or one it took, under every dialect: zenoh's
    /// peer waits for it before its open returns (`zenoh/src/net/routing/hat/peer/mod.rs` @
    /// `let wait_declares =`). A client, a router and a remote whose role never arrived are owed
    /// none.
    #[cfg(wz_initial_final)]
    fn owe_link_initial_final(&mut self, at: usize, peer_hat: Option<bool>);

    /// Write the face at `at` what it is owed of the declarations (`SessionTables::next_owed`),
    /// where the tables keep what each face was told, at `now_ms`: each change through `tell`,
    /// which sends one to the face's link as [`Legs::tell`] answers, asking for room once. A face
    /// whose replay is under way is written its turn when one is due, at the replay's pace, the end
    /// of the transfer after the last of it; one whose replay is done is written all it is owed.
    /// What the link has no room for stays owed, and so does what it refused, but a refusal
    /// excludes the face where a refusal excludes, ends a paced turn as a refused turn does, and
    /// is the face's miss otherwise, unless it is of `whole`, the declaration the operation fails
    /// whole, which the operation takes back. A refusal by a stream whose sends had ended, its writer
    /// gone, gives the face's replay up and leaves the link to its receive, nothing more owed over
    /// it.
    fn tell_owed(
        &mut self,
        at: usize,
        now_ms: u64,
        tell: &mut OwedTell<'_, C, L, Abi>,
        whole: Option<DeclaredRow>,
    ) -> OwedTurn;

    /// [`Self::tell_owed`] of every face, through `legs`, the links a replay gave up on ended:
    /// whether a link refused the declaration the operation fails whole.
    #[cfg(not(wz_plans))]
    fn tell_owed_faces(&mut self, legs: &mut Legs<'_, C, L, Abi>, now_ms: u64) -> bool;

    /// The faces that are up, whose replay is done, and that are owed something still: what the
    /// session's reader writes once their links have room.
    fn owing_faces(&mut self) -> super::ToldFaces;

    /// Whether the face at `at` is up, takes changes and is owed something of the declarations: a
    /// turn of a replay under way, a change, or the end of its transfer. None is once the engine's
    /// router speaks for the session (`EngineHalf::speaks_on_faces`). Read off that face's place
    /// alone, with no reach of a face to change it.
    fn owes_changes(&self, at: usize) -> bool;

    /// The faces [`Self::owes_changes`] holds for, found among the faces the tables mark as owed
    /// (`SessionTables::next_owing_face`) alone: a face is marked as the declarations change, as
    /// its link comes up, and while its replay owes a turn or its end, so no other face can owe.
    /// The mark of a place that holds no face is taken off on the way.
    fn owing_changes(&mut self) -> super::ToldFaces;
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Replays<L, C, Abi> for EngineState<L, C, Abi>
{
    fn place(&self, table: DeclaredTable, rank: usize) -> usize {
        place_in(super::tables(&self.app), table, rank)
    }

    fn place_of(&self, declared: DeclaredRow) -> usize {
        place_of_row(super::tables(&self.app), declared)
    }

    #[cfg(wz_plans)]
    fn held_place(&self, declared: DeclaredRow) -> Option<usize> {
        held_place_of(super::tables(&self.app), declared)
    }

    #[cfg(wz_plans)]
    fn refused_at_write(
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
        let pacing = self.replay_pacing;
        self.engine
            .transport
            .links
            .face_mut(&mut self.faces, at)
            .map_or(TurnEnd::Kept, |face| {
                face.up
                    .replay
                    .refused_at_write(place, told, owes_final, now_ms, pacing)
            })
    }

    #[cfg(wz_plans)]
    fn ended_at_write(&mut self, at: usize) {
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            face.up.replay.discard();
        }
    }

    #[cfg(wz_plans)]
    fn excluded_at_write(&mut self, at: usize) -> bool {
        #[cfg(feature = "declaration-refusal-excludes")]
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            face.up.replay.excluded = true;
            return true;
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        let _ = at;
        false
    }

    #[cfg(feature = "query")]
    fn exclude_refused_now(&mut self, at: usize) {
        #[cfg(feature = "declaration-refusal-excludes")]
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            if let Some(wire) = face.link.wire() {
                exclude_refusing(&mut face.up.replay, &wire);
            }
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        let _ = at;
    }

    #[cfg(all(test, feature = "std"))]
    fn replay_totals(&mut self) -> (std::vec::Vec<usize>, usize) {
        let held = self.sequence_len();
        let totals = self
            .engine
            .transport
            .links
            .places_mut(&mut self.faces)
            .placed_mut()
            .filter(|(_, held)| {
                held.row.life.phase() == LinkPhase::Up && held.face.link.placed().is_some()
            })
            .map(|(_, held)| held.face.up.replay.cursor.total())
            .collect();
        (totals, held)
    }

    #[cfg(all(
        test,
        feature = "std",
        feature = "declaration-refusal-excludes",
        feature = "query"
    ))]
    fn excluded_faces(&mut self) -> usize {
        self.engine
            .transport
            .links
            .places_mut(&mut self.faces)
            .placed_mut()
            .filter(|(_, held)| !held.face.up.replay.admits_changes())
            .count()
    }

    fn announce_whole(
        &mut self,
        declared: DeclaredRow,
        ask: GroupAsk<'_>,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        let failed = self.announce(declared, ask, true, legs);
        if !failed && fails_whole(true, self.engine.config.whatami) {
            legs.fails_whole_at_write(declared);
        }
        failed
    }

    // Out of line: every kind's declaration announces through it, and the message of each kind is
    // built by the one write of a message (`ControlMsg`'s `send_to`).
    #[inline(never)]
    fn announce(
        &mut self,
        declared: DeclaredRow,
        ask: GroupAsk<'_>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        let place = self.place_of(declared);
        let whatami = self.engine.config.whatami;
        // The router tells the faces' peers what the session declares; the groups are the
        // session's still.
        #[cfg(feature = "router")]
        let on_faces = self.engine.speaks_on_faces();
        #[cfg(not(feature = "router"))]
        let on_faces = true;
        // Where the tables keep what each face was told, every face may be owed the declaration,
        // written by the one writer of what a face is owed (`Self::tell_owed`).
        let owed = super::CoopTables::<Abi>::TOLD_KEPT;
        if owed && on_faces {
            super::tables_mut(&mut self.app).owe_every();
            count_in_replays(
                self.engine.transport.links.places_mut(&mut self.faces),
                Place::Made(place, declared),
            );
            // A declaration that fails whole is written now where the sends are made under the
            // take, so its refusal takes it back under the same take: left to a later one, the row
            // would stand owed, and a write that fails no declaration whole would be refused it
            // and exclude the face.
            #[cfg(not(wz_plans))]
            if whole && fails_whole(true, whatami) {
                legs.fails_whole_at_write(declared);
                let now_ms = self.now_us() / 1000;
                if self.tell_owed_faces(legs, now_ms) {
                    return true;
                }
            }
        }
        #[cfg(wz_plans)]
        let _ = whole;
        let tables = super::tables(&self.app);
        // An entity declared on a set is told to the faces and groups its links admit alone.
        let links = tables.links_of(declared);
        let delta = declared_value(tables, declared, ask);
        // The change's entry in a plan, made once for every face and group it is told to.
        let mut entry = None;
        if owed || !on_faces {
            #[cfg(feature = "group")]
            if let Some(delta) = delta.as_ref() {
                self.tell_groups(delta, Some(declared), links, legs, &mut entry);
            }
            return false;
        }
        #[cfg(feature = "interest-answer")]
        let asked = self.engine.asks_faces().then_some(tables);
        let refused = fan_out(
            self.engine.transport.links.places_mut(&mut self.faces),
            Place::Made(place, declared),
            delta.as_ref(),
            links,
            fails_whole(true, whatami),
            #[cfg(feature = "interest-answer")]
            asked,
            ToldThrough {
                legs,
                entry: &mut entry,
            },
        );
        let failed = fails_whole(refused, whatami);
        // The groups are told the same change, unless the declaration failed.
        #[cfg(feature = "group")]
        if let Some(delta) = delta.as_ref().filter(|_| !failed) {
            self.tell_groups(delta, Some(declared), links, legs, &mut entry);
        }
        failed
    }

    fn reannounce(
        &mut self,
        declared: DeclaredRow,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        if super::tables(&self.app).entity_of(declared).is_none() {
            return Err(wz_capi_port::RedeclareRefusal::Undeclared);
        }
        Ok(self.tell_faces_again(declared, legs))
    }

    fn tell_faces_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> usize {
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return 0;
        }
        // Where the tables keep what each face was told, every face is owed it again, written by
        // the one writer of what a face is owed: the faces it will reach are counted.
        if super::CoopTables::<Abi>::TOLD_KEPT {
            super::tables_mut(&mut self.app).tell_again(declared);
            let links = super::tables(&self.app).links_of(declared);
            return self
                .faces
                .placed()
                .filter(|(_, place)| {
                    place.face.up_wire(place.row).is_some()
                        && links.admits(link_sets::face_link(place.row))
                })
                .count();
        }
        let place = self.place_of(declared);
        let tables = super::tables(&self.app);
        let links = tables.links_of(declared);
        let Some(value) =
            declared_value(tables, declared, None).filter(|value| !matches!(value, Delta::Unnamed))
        else {
            return 0;
        };
        #[cfg(feature = "interest-answer")]
        let asks = self.engine.asks_faces();
        let faces = self.engine.transport.links.places_mut(&mut self.faces);
        let mut entry = None;
        #[cfg(not(feature = "interest-answer"))]
        return faces
            .placed()
            .filter(|(at, held)| {
                held.face.up_wire(held.row).is_some_and(|wire| {
                    held.face
                        .up
                        .replay
                        .emits_now(place, link_sets::face_link(held.row), links)
                        && legs.tell(*at, &wire, Some(declared), &value, &mut entry) == Some(true)
                })
            })
            .count();
        // A face whose peer is told only what its kept Interests ask is told it where they do.
        #[cfg(feature = "interest-answer")]
        {
            faces
                .placed_mut()
                .map(|(at, held)| {
                    let Some(wire) = held.face.up_wire(held.row).filter(|_| {
                        held.face.up.replay.emits_now(
                            place,
                            link_sets::face_link(&*held.row),
                            links,
                        )
                    }) else {
                        return false;
                    };
                    let asked = asked_by(asks, held.face.up.facts.as_ref(), held.row);
                    tell_face(
                        legs,
                        at,
                        &wire,
                        Some(declared),
                        &value,
                        &mut entry,
                        asked.map(|peer| (peer, tables)),
                    ) == Telling::Told(Some(true))
                })
                .filter(|told| *told)
                .count()
        }
    }

    fn announce_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) {
        self.tell_faces_again(declared, legs);
        #[cfg(feature = "group")]
        {
            let tables = super::tables(&self.app);
            if let Some(value) = declared_value(tables, declared, None) {
                let mut entry = None;
                self.tell_groups(
                    &value,
                    Some(declared),
                    tables.links_of(declared),
                    legs,
                    &mut entry,
                );
            }
        }
    }

    // Out of line: the filter's and the listener's undeclarations end their Interest alike.
    #[inline(never)]
    fn end_interest(
        &mut self,
        interest: Option<EntityId>,
        asked_groups: Option<EntityId>,
        rank: Option<usize>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
    ) {
        let Some(at) = rank else {
            return;
        };
        let place = self.place(DeclaredTable::Interests, at);
        // The groups were asked by the id the filter spent, the links' Interest's where it held
        // one, so one id ends both.
        #[cfg(feature = "group")]
        let ends = interest.or(asked_groups).map(|id| Delta::InterestEnds {
            id: u64::from(id),
            links: interest.is_some(),
            groups: asked_groups.map(|_| super::group::Asked::Filter),
        });
        #[cfg(not(feature = "group"))]
        let ends = {
            let _ = asked_groups;
            interest.map(|id| Delta::InterestEnds { id: u64::from(id) })
        };
        self.retract(place, ends, links, legs);
    }

    #[inline(never)]
    fn retract(
        &mut self,
        place: usize,
        gone: Option<Delta<'_>>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
    ) {
        // The change's entry in a plan, made once for every group and face it is told to.
        let mut entry = None;
        #[cfg(feature = "group")]
        if let Some(gone) = &gone {
            self.tell_groups(gone, None, links, legs, &mut entry);
        }
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return;
        }
        // Where the tables keep what each face was told, a retraction is owed as the row goes, to
        // the faces it was told to, read off the slot the row keeps until each took it.
        if super::CoopTables::<Abi>::TOLD_KEPT {
            count_in_replays(
                self.engine.transport.links.places_mut(&mut self.faces),
                Place::Gone(place),
            );
            return;
        }
        #[cfg(feature = "interest-answer")]
        let asked = self.engine.asks_faces().then(|| super::tables(&self.app));
        let faces = self.engine.transport.links.places_mut(&mut self.faces);
        let _ = fan_out(
            faces,
            Place::Gone(place),
            gone.as_ref(),
            links,
            false,
            #[cfg(feature = "interest-answer")]
            asked,
            ToldThrough {
                legs,
                entry: &mut entry,
            },
        );
    }

    // Out of line: each change a group is told inlined the walk of the groups and their words.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn tell_groups(
        &self,
        change: &Delta<'_>,
        row: Option<DeclaredRow>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
        entry: &mut EntryAt,
    ) {
        let groups = self.engine.groups.joins();
        for group in groups.filter(|group| link_sets::reaches_group(links, group.row())) {
            legs.tell_group(group, row, change, entry);
        }
    }

    #[cfg(not(wz_plans))]
    fn redeclare(&mut self, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> usize {
        let places = self.faces.places();
        (0..places)
            .filter(|&at| self.redeclare_on(at, now_ms, legs))
            .count()
    }

    #[cfg(not(wz_plans))]
    fn redeclare_on(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> bool {
        let up = self
            .faces
            .place(at)
            .is_some_and(|place| place.face.up(place.row).is_some());
        if !up {
            return false;
        }
        match self.begin_replay(at, now_ms, legs) {
            TurnEnd::Kept => true,
            TurnEnd::EndsLink => {
                if let Some(wire) = self
                    .faces
                    .place(at)
                    .and_then(|place| place.face.up_wire(place.row))
                {
                    wz_runtime_coop::faces::FaceWire::abort(&wire);
                }
                false
            }
        }
    }

    #[cfg(feature = "router")]
    fn quiet_replays(&mut self) {
        let faces = self.engine.transport.links.places_mut(&mut self.faces);
        for (_, held) in faces.placed_mut() {
            held.face.up.replay = Replay::idle();
        }
    }

    fn sequence_len(&self) -> usize {
        held_before(super::tables(&self.app), None)
    }

    #[cfg(not(wz_plans))]
    fn begin_replay(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd {
        self.start_replay(at, now_ms);
        self.transfer(at, now_ms, legs)
    }

    fn start_replay(&mut self, at: usize, now_ms: u64) {
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return;
        }
        // The peer of a link that comes up holds nothing, and is asked nothing of the session's
        // liveliness subscribers where the dialect asks a new link nothing.
        if super::CoopTables::<Abi>::TOLD_KEPT {
            let tables = super::tables_mut(&mut self.app);
            tables.forget_told(at);
            #[cfg(feature = "liveliness")]
            if !self
                .engine
                .config
                .wire_dialect
                .asks_each_new_link(self.engine.config.whatami == WhatAmI::Client)
            {
                tables.tell_asks(at);
            }
        }
        // A build that reaches no pace owes the one lap, whatever its length.
        let owed = if ReplayPacing::REACHABLE {
            self.sequence_len()
        } else {
            0
        };
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            face.up.replay.start(owed, now_ms);
        }
    }

    // Out of line: the one body of every transfer, a link brought up, a redeclare and a paced turn
    // alike.
    #[inline(never)]
    fn transfer(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd {
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return TurnEnd::Kept;
        }
        // Where the tables keep what each face was told, a turn writes what the face is owed.
        if super::CoopTables::<Abi>::TOLD_KEPT {
            if legs.lends_no_link() {
                return TurnEnd::Kept;
            }
            let turn = self.tell_owed(
                at,
                now_ms,
                &mut |wire, row, delta| legs.tell_owed_change(at, wire, row, delta),
                None,
            );
            turn.end
        } else {
            let pacing = self.replay_pacing;
            let tables = super::tables(&self.app);
            #[cfg(feature = "interest-answer")]
            let asks = self.engine.asks_faces();
            // The face is reached once for the whole turn: its replay and its wire are fields apart,
            // and the rows are read off the tables beside it.
            let Some(held) = self.engine.transport.links.place_mut(&mut self.faces, at) else {
                return TurnEnd::Kept;
            };
            let face = held.face;
            let Some(turn) = face.up.replay.plan(now_ms, pacing, legs.turn_room()) else {
                return TurnEnd::Kept;
            };
            let walk = TransferWalk::new(
                tables,
                link_sets::face_link(&*held.row),
                #[cfg(feature = "liveliness")]
                self.engine
                    .config
                    .wire_dialect
                    .asks_each_new_link(self.engine.config.whatami == WhatAmI::Client),
                turn.places.clone(),
                turn.end,
            );
            let done = transfer_rows::<C, L, Abi>(
                walk,
                TransferTo {
                    wire: face.link.wire(),
                    at,
                    #[cfg(feature = "interest-answer")]
                    asked: asked_by(asks, face.up.facts.as_ref(), held.row),
                },
                legs,
            );
            face.up
                .replay
                .end_turn(turn, done, legs.written(), now_ms, pacing)
        }
    }

    #[cfg(wz_initial_final)]
    fn owe_link_initial_final(&mut self, at: usize, peer_hat: Option<bool>) {
        let owed = self.engine.config.initial_interest && peer_hat == Some(true);
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            face.up.replay.owe_initial_final(owed);
        }
        if owed {
            super::tables_mut(&mut self.app).owe_face(at);
        }
    }

    // Out of line: the one body of every write of what a face is owed, an operation's, a turn's
    // and the reader's alike.
    #[inline(never)]
    fn tell_owed(
        &mut self,
        at: usize,
        now_ms: u64,
        tell: &mut OwedTell<'_, C, L, Abi>,
        whole: Option<DeclaredRow>,
    ) -> OwedTurn {
        let mut out = OwedTurn {
            end: TurnEnd::Kept,
            whole_refused: false,
        };
        // A face owed nothing is not reached to change it, which the bookkeeping would count as
        // a move of the faces (`Seen`).
        if !self.owes_changes(at) {
            return out;
        }
        let pacing = self.replay_pacing;
        #[cfg(feature = "interest-answer")]
        let asks = self.engine.asks_faces();
        let tables = super::tables_mut(&mut self.app);
        let Some(held) = self.engine.transport.links.place_mut(&mut self.faces, at) else {
            return out;
        };
        let face = held.face;
        let Some(wire) = face.link.wire() else {
            return out;
        };
        let link = link_sets::face_link(&*held.row);
        let mut turn = if !face.up.replay.owes_turn() {
            None
        } else {
            match face.up.replay.plan(now_ms, pacing, usize::MAX) {
                Some(turn) => Some(turn),
                None => return out,
            }
        };
        let start = turn.as_ref().map_or(0, |turn| turn.places.start);
        let budget = turn.as_ref().map_or(usize::MAX, |turn| turn.places.len());
        #[cfg(feature = "interest-answer")]
        let mut asked = asked_by(asks, face.up.facts.as_ref(), held.row);
        let mut told = false;
        // Whether a stream refused a change with its sends ended: they stay so, so the write stops.
        let mut sends_ended = false;
        let ended = loop {
            let wrote = write_owed(tables, at, link, budget, &mut |read, owed, change| {
                let row = match owed {
                    Owed::Declared(row) => Some(row),
                    Owed::Retraction(_) => None,
                };
                #[cfg(feature = "interest-answer")]
                let took = tell_face_by(
                    &mut |row, delta, _| {
                        let answer = tell(&wire, row, delta);
                        sends_ended |= answer.refused_ended();
                        answer.took
                    },
                    row,
                    change,
                    asked.as_mut().map(|peer| (peer.reborrow(), read)),
                )
                .took();
                #[cfg(not(feature = "interest-answer"))]
                let took = {
                    let _ = read;
                    let answer = tell(&wire, row, change);
                    sends_ended |= answer.refused_ended();
                    answer.took
                };
                match took {
                    Some(true) => {
                        told = true;
                        Wrote::Took
                    }
                    None => Wrote::NoRoom,
                    Some(false) => Wrote::Refused,
                }
            });
            match wrote {
                // A refusal outside a turn is the refusing face's miss alone, as zenoh-pico's peer
                // reads no peer's refusal: the face is held to hold it, and told the rest.
                WriteEnd::Refused(owed)
                    if !sends_ended
                        && !cfg!(feature = "declaration-refusal-excludes")
                        && turn.is_none()
                        && whole.map(Owed::Declared) != Some(owed) =>
                {
                    tables.settle_owed(at, owed);
                }
                ended => break ended,
            }
        };
        let stopped = match ended {
            _ if sends_ended => None,
            WriteEnd::Done => {
                if let Some(turn) = turn.as_mut() {
                    turn.cursor = ReplayCursor::idle();
                }
                let end = turn
                    .as_mut()
                    .and_then(|turn| turn.end.take())
                    .or_else(|| face.up.replay.take_end());
                match end.map(|end| tell(&wire, None, &end)) {
                    Some(answer) if answer.took == Some(true) => None,
                    None => None,
                    Some(answer) if answer.refused_ended() => {
                        sends_ended = true;
                        None
                    }
                    Some(_) => {
                        face.up.replay.owe_end_again();
                        Some(Stopped {
                            at: start,
                            refused: false,
                            ended: false,
                        })
                    }
                }
            }
            WriteEnd::Spent => {
                // A burst that told as many as it may leaves the end owed while anything is.
                if turn.as_mut().and_then(|turn| turn.end.take()).is_some() {
                    face.up.replay.owe_end_again();
                }
                None
            }
            WriteEnd::NoRoom => Some(Stopped {
                at: start,
                refused: false,
                ended: false,
            }),
            WriteEnd::Refused(owed) if whole.map(Owed::Declared) == Some(owed) => {
                out.whole_refused = true;
                Some(Stopped {
                    at: start,
                    refused: false,
                    ended: false,
                })
            }
            WriteEnd::Refused(_) => {
                #[cfg(feature = "declaration-refusal-excludes")]
                exclude_refusing(&mut face.up.replay, &wire);
                Some(Stopped {
                    at: start,
                    refused: true,
                    ended: false,
                })
            }
        };
        // A stream whose sends ended under the write is told nothing more, and is not ended here:
        // its receive ends it once it has read what its peer sent before its end, which an end
        // asked of it now would lose. It refuses the declaration the operation fails whole with
        // the rest, whichever change it refused first.
        if sends_ended {
            out.whole_refused = whole.is_some_and(|row| {
                tables.links_of(row).admits(link) && !tables.told_to(row).has(at)
            });
            face.up.replay.discard();
            tables.owes_nothing(at);
            return out;
        }
        if let Some(turn) = turn {
            out.end = face.up.replay.end_turn(
                turn,
                Transferred { told, stopped },
                Written::default(),
                now_ms,
                pacing,
            );
        }
        // The write settles the tables' mark of the face by the declarations alone: a replay that
        // still owes a turn or its end keeps the face marked, so the next walk reaches it.
        if face.up.replay.owes_turn() || face.up.replay.owes_end() {
            tables.owe_face(at);
        }
        out
    }

    #[cfg(not(wz_plans))]
    fn tell_owed_faces(&mut self, legs: &mut Legs<'_, C, L, Abi>, now_ms: u64) -> bool {
        if legs.lends_no_link() {
            return false;
        }
        let whole = legs.whole();
        let mut refused = false;
        // The faces owed something are found once: a face's write changes what its own place
        // owes and nothing of another's, so a face found owing nothing here is written nothing.
        for at in self.owing_changes().places() {
            let turn = self.tell_owed(
                at,
                now_ms,
                &mut |wire, row, delta| legs.tell_owed_change(at, wire, row, delta),
                whole,
            );
            refused |= turn.whole_refused;
            if turn.end == TurnEnd::EndsLink {
                self.engine.transport.links.abort_link(&self.faces, at);
            }
        }
        refused
    }

    fn owes_changes(&self, at: usize) -> bool {
        // The router speaks for the session on its faces, so the session owes their peers nothing.
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return false;
        }
        let Some(place) = self.faces.place(at) else {
            return false;
        };
        let replay = &place.face.up.replay;
        place.row.life.phase() == LinkPhase::Up
            && place.face.link.wire().is_some()
            && replay.admits_changes()
            && (replay.owes_turn() || super::tables(&self.app).owes_face(at) || replay.owes_end())
    }

    fn owing_changes(&mut self) -> super::ToldFaces {
        let places = self.faces.places();
        #[cfg(feature = "router")]
        let routed = !self.engine.speaks_on_faces();
        #[cfg(not(feature = "router"))]
        let routed = false;
        let mut owing = super::ToldFaces::NONE;
        let mut from = 0;
        while let Some(at) = super::tables(&self.app).next_owing_face(from) {
            if at >= places {
                break;
            }
            from = at.saturating_add(1);
            if self.owes_changes(at) {
                owing.set(at);
            } else if routed || self.faces.place(at).is_none() {
                // A face placed here later is marked as its link comes up (`start_replay`); once
                // the router speaks for the session, none is told by it again.
                super::tables_mut(&mut self.app).owes_nothing(at);
            }
        }
        #[cfg(test)]
        for (at, _) in self.faces.placed() {
            assert!(
                !self.owes_changes(at) || owing.has(at),
                "the face at {at} is owed changes its mark does not name"
            );
        }
        owing
    }

    fn owing_faces(&mut self) -> super::ToldFaces {
        let mut owing = self.owing_changes();
        for at in owing.places() {
            let turning = self
                .faces
                .place(at)
                .is_none_or(|place| place.face.up.replay.owes_turn());
            if turning {
                owing.clear(at);
            }
        }
        owing
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineHalf<L, C, Abi>
{
    /// Whether a face whose peer is a client is told a subscriber only where one of the FUTURE
    /// Interests its row keeps asks for it ([`asked_by`]): in a session that answers its links'
    /// Interests (its policy `interest-answer`) and is no client itself, as a router or a peer
    /// tells the clients south of it only what they asked for. Every other face is told every
    /// change.
    #[cfg(feature = "interest-answer")]
    pub(super) fn asks_faces(&self) -> bool {
        self.config.whatami != WhatAmI::Client && self.policy.interest_answer()
    }
}

/// What a declaration asks the groups beside what its row tells them: a write filter's ask of
/// their members' declarations, which only its declaration names the id and the key form of
/// (`group::FilterAsk`). `None` for every other declaration.
#[cfg(feature = "group")]
pub(super) type GroupAsk<'a> = Option<super::group::FilterAsk<'a>>;

/// A build that joins no group asks none.
#[cfg(not(feature = "group"))]
pub(super) type GroupAsk<'a> = Option<&'a core::convert::Infallible>;

/// Whether a declaration some destination `refused` failed whole in a session that is `whatami`:
/// only in a client's, whose one link is every destination it has, as zenoh-pico's client takes
/// back what it registered and answers the program with the refusal of its one transport
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_resource(zn, *out_id, NULL);`). A
/// peer's and a router's destination refusing is that destination's alone.
fn fails_whole(refused: bool, whatami: WhatAmI) -> bool {
    refused && whatami == WhatAmI::Client
}

/// How many declarations the session holds in the tables before `end` in the replay's order, or
/// in every table when `end` is `None`: the place of `end`'s first declaration, or the length
/// of the sequence. The counts are of declarations the session holds in memory, so no sum of them
/// reaches `usize::MAX`; were one to, it would saturate to a place past the sequence, which has
/// nothing to send.
fn held_before<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    end: Option<DeclaredTable>,
) -> usize {
    ORDER
        .iter()
        .take_while(|&&table| Some(table) != end)
        .map(|&table| tables.slots_of(table).len())
        .fold(0, usize::saturating_add)
}

/// The place in the replay's order of the declaration at `rank` of `table`'s slot order. Only a
/// replay's cursor reads a place, so a build that reaches no pace reads none.
fn place_in<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    table: DeclaredTable,
    rank: usize,
) -> usize {
    if !ReplayPacing::REACHABLE {
        return 0;
    }
    held_before(tables, Some(lap_of(table))).saturating_add(rank)
}

/// The place in the replay's order of the declaration `declared` names, the one past the last of
/// its table for a row that names none: its rank in its table's slot order, which the replay tells
/// them in.
// Out of line: every kind's declaration, and the retraction of a key expression, read it.
#[inline(never)]
fn place_of_row<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    declared: DeclaredRow,
) -> usize {
    if !ReplayPacing::REACHABLE {
        return 0;
    }
    let slots = tables.slots_of(declared.table);
    let rank = slots.rank_of(declared.row).unwrap_or(slots.len());
    held_before(tables, Some(lap_of(declared.table))).saturating_add(rank)
}

/// The place in the replay's order of the declaration `declared` names while its table holds it:
/// `None` for a row that went, which a replay tells no more.
#[cfg(wz_plans)]
fn held_place_of<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    declared: DeclaredRow,
) -> Option<usize> {
    let rank = tables.slots_of(declared.table).rank_of(declared.row)?;
    Some(held_before(tables, Some(lap_of(declared.table))).saturating_add(rank))
}

/// The tables of declarations read in [`ORDER`] at rising places, each table found once as the
/// places pass into it: the scan of a transfer.
struct Scan<'t, Abi: EngineCallbacks> {
    tables: &'t super::CoopTables<Abi>,
    /// The tables after the current one.
    order: core::slice::Iter<'static, DeclaredTable>,
    /// The table the last place asked lay in; `None` past the last.
    table: Option<DeclaredTable>,
    /// The place of the first row of `table`: the count of the tables before it.
    first: usize,
}

impl<'t, Abi: EngineCallbacks> Scan<'t, Abi> {
    fn new(tables: &'t super::CoopTables<Abi>) -> Self {
        let mut order = ORDER.iter();
        let table = order.next().copied();
        Self {
            tables,
            order,
            table,
            first: 0,
        }
    }

    /// The declaration at `place`, which is at no place before the one last asked: `Some(None)`
    /// for a place that holds none, `None` past the last declaration the tables hold.
    fn at(&mut self, place: usize) -> Option<Option<DeclaredRow>> {
        loop {
            let table = self.table?;
            let slots = self.tables.slots_of(table);
            let past = self.first.saturating_add(slots.len());
            if place < past {
                return Some(
                    slots
                        .nth_live(place.wrapping_sub(self.first))
                        .map(|row| DeclaredRow { table, row }),
                );
            }
            self.first = past;
            self.table = self.order.next().copied();
        }
    }
}

/// A change of the session's declarations as a link is told it, its texts borrowed from the
/// tables ([`Change`]): a declaration, read off its row while the tables hold it, or a retraction,
/// read before its row went and borrowing nothing of the tables, or the end of a transfer. One send
/// for all of them ([`ControlMsg`]'s `SendTo`), so a change fanned out to the faces and a turn of a
/// transfer build each kind's message there alone.
pub(super) type Delta<'t> = Change<&'t str, NamedKey<'t>>;

/// A change written to a link asked for room once, with no wait (`RoomAsk::Tries`): how a face is
/// written what it is owed where the faces share the session's send lock, so no write of a change
/// waits for room under a take; one the link had no room for stays owed, for the session's reader
/// or the next operation to write once it has room (`Replays::tell_owed`).
pub(super) struct TriedSend<'d, 't> {
    delta: &'d Delta<'t>,
    no_room: core::cell::Cell<bool>,
}

impl<'d, 't> TriedSend<'d, 't> {
    /// The write of `delta`.
    pub(super) fn new(delta: &'d Delta<'t>) -> Self {
        Self {
            delta,
            no_room: core::cell::Cell::new(false),
        }
    }

    /// What the write came to, `took` being what its send answered: `None` where the link had no
    /// room for it, as [`Legs::tell`] answers.
    pub(super) fn answer(&self, took: bool) -> Option<bool> {
        (!self.no_room.get()).then_some(took)
    }
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for TriedSend<'_, '_> {
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let before = actions.set_room_ask(wz_session_core::session_actions::RoomAsk::Tries);
        // A refusal before this send was another send's.
        let _ = actions.take_room_refused();
        let took = ControlMsg::Change(self.delta).send_to(actions);
        self.no_room.set(actions.take_room_refused());
        actions.set_room_ask(before);
        took
    }
}

/// Whether a send `actions` refused was refused as its stream's end was found by a write: a write
/// that finds the link's writer gone closes its sends, and a stream's receive reads what its peer
/// sent before its end and then ends the link, so the refusal leaves the link to it. A datagram
/// link has no end for its receive to read, so the refusal is answered as any other is.
pub(super) fn ended_stream<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
) -> bool {
    !actions.sends_open() && actions.link_kind().is_some_and(|kind| kind.is_streamed())
}

/// The one write of every message of the control plane, a change of the fan-out's and the
/// transfer's alike, a link-state list and a keep-alive, reached through the send's table
/// (`send_through`), so its body is made once for each link's actions.
impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for ControlMsg<'_> {
    /// Send it over `actions`: whether the link took it, every kind alike, so a message its link
    /// had no room for is never counted as told. Every kind's message is built by the session's
    /// one send of that kind. Out of line: the tried write's
    /// send (`TriedSend`) calls it beside the send's table.
    #[inline(never)]
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let change = match *self {
            ControlMsg::Change(change) => change,
            #[cfg(feature = "gossip")]
            ControlMsg::LinkState(list) => return actions.send_linkstate_list(list, true).is_ok(),
            // A build without a peer's gossip makes no list.
            #[cfg(not(feature = "gossip"))]
            ControlMsg::LinkState(_) => return false,
            ControlMsg::KeepAlive => return actions.send_keep_alive().is_ok(),
        };
        match *change {
            Delta::Keyexpr(id, key) => actions.send_declare_keyexpr(id, key).is_ok(),
            #[cfg(not(feature = "group"))]
            Delta::Interest(interest) => super::send_interest(interest.into(), actions),
            #[cfg(feature = "group")]
            Delta::Filter { links, .. } => {
                links.is_none_or(|interest| super::send_interest(interest.into(), actions))
            }
            Delta::Entity {
                kind,
                id,
                key,
                complete,
                ..
            } => actions
                .send_declare_entity(kind, id, super::key_on_link(actions, key), complete)
                .is_ok(),
            #[cfg(feature = "liveliness")]
            Delta::Ask {
                id,
                key,
                form,
                history,
            } => super::liveliness::ask(actions, id, key, form.into(), history),
            Delta::Unnamed => false,
            #[cfg(wz_initial_final)]
            Delta::Final(id) => actions.send_declare_final_reply(id).is_ok(),
            // A build that owes no face the Final makes none.
            #[cfg(not(wz_initial_final))]
            Delta::Final(_) => false,
            Delta::KeyexprGone(id) => actions.send_undeclare_kexpr(id).is_ok(),
            Delta::InterestEnds { id, .. } => actions.send_interest_final(id).is_ok(),
            Delta::EntityGone {
                kind, id, names, ..
            } => actions
                .send_undeclare_entity(kind, u64::from(id), names)
                .is_ok(),
        }
    }
}

/// The declaration `declared` names, read off its row in `tables`, with `ask`, what its declaration
/// asks the groups beside it: `None` for a row that names none, and for a write filter that asks
/// neither the links nor the groups. Generic over nothing, so a build that sends through several links' actions reads the row
/// by one body whichever it sends through; a build of one link's has one caller, which it is left
/// to the compiler to inline, as a body kept apart for one caller is a call and a returned value
/// more and no copy fewer.
pub(super) fn declared_value<'t, Abi: EngineCallbacks>(
    tables: &'t super::CoopTables<Abi>,
    declared: DeclaredRow,
    ask: GroupAsk<'t>,
) -> Option<Delta<'t>> {
    #[cfg(not(feature = "group"))]
    let _ = ask;
    let bits = declared.row;
    let (kind, id, key, complete, origin) = match declared.table {
        // A declaration the session holds back until its first entity is told no peer.
        DeclaredTable::Keyexprs => {
            let row = tables.keyexpr(Handle::from_bits(bits)?)?;
            return row.told().then(|| Delta::Keyexpr(row.id(), row.key()));
        }
        // An aggregate's row lies in the one table of entities, read as its other rows are.
        #[cfg(feature = "open-plan")]
        DeclaredTable::Aggregates => {
            let declared = DeclaredRow {
                table: DeclaredTable::Subscribers,
                ..declared
            };
            return declared_value(tables, declared, ask);
        }
        // One table holds every kind of entity, whichever of their names the word gives: the row's
        // kind is read off the row. A liveliness subscriber's row is told as its Interest, with
        // the tokens alive now when it asked for them.
        DeclaredTable::Subscribers
        | DeclaredTable::LivelinessSubscribers
        | DeclaredTable::Tokens
        | DeclaredTable::Queryables
        | DeclaredTable::MatchingListeners => {
            let row = tables.subscriber(Handle::from_bits(bits)?)?;
            let kind = match row.callback().kind() {
                // A subscriber under an aggregate is told as the aggregate's row, at that row's
                // place, and not at its own.
                #[cfg(feature = "open-plan")]
                ListenerKind::Samples if row.untold() => return None,
                ListenerKind::Samples => DeclaredKind::Subscriber,
                #[cfg(feature = "open-plan")]
                ListenerKind::Aggregate => DeclaredKind::Subscriber,
                #[cfg(feature = "liveliness")]
                ListenerKind::Token => DeclaredKind::Token,
                #[cfg(feature = "liveliness")]
                ListenerKind::Tokens => {
                    let row = row.liveliness()?;
                    return Some(Delta::Ask {
                        id: row.id(),
                        key: row.key().as_str(),
                        form: tables.wire_of(row.key()).into(),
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
                // A listener is told to no peer: its place holds nothing to send.
                ListenerKind::Matching => return None,
            };
            (kind, row.id(), row.key(), row.complete(), row.origin())
        }
        // A write filter is told as the Interest it holds, with its ask of the groups where its
        // declaration asks them; one that holds and asks neither has nothing to send.
        DeclaredTable::Interests => {
            let row = tables.write_filter(Handle::from_bits(bits)?)?;
            let links = row.interest();
            #[cfg(feature = "group")]
            return (links.is_some() || ask.is_some()).then_some(Delta::Filter {
                links: links.map(Into::into),
                groups: ask,
            });
            #[cfg(not(feature = "group"))]
            return Some(Delta::Interest(links?.into()));
        }
    };
    #[cfg(not(feature = "group"))]
    let _ = origin;
    Some(match tables.named(key) {
        Some(key) => Delta::Entity {
            kind,
            id,
            key,
            complete,
            #[cfg(feature = "group")]
            origin,
        },
        None => Delta::Unnamed,
    })
}

/// The kind of entity the rows of `table` hold, as the session's one send of an entity's
/// declaration and retraction names it: `None` for a table whose rows are not entities a link
/// is told by kind (the key expressions, the write filters' and the liveliness subscribers'
/// Interests) and for one the build keeps no rows of.
pub(super) fn entity_kind(table: DeclaredTable) -> Option<DeclaredKind> {
    match table {
        DeclaredTable::Subscribers => Some(DeclaredKind::Subscriber),
        // An aggregate's row is told and retracted as a subscriber on the aggregate.
        #[cfg(feature = "open-plan")]
        DeclaredTable::Aggregates => Some(DeclaredKind::Subscriber),
        #[cfg(feature = "queryable")]
        DeclaredTable::Queryables => Some(DeclaredKind::Queryable),
        #[cfg(feature = "liveliness")]
        DeclaredTable::Tokens => Some(DeclaredKind::Token),
        _ => None,
    }
}

/// What a group member's Interest asks of the session's declarations (`answer_member`): the kinds
/// it names, and the key it restricts them to, `None` for every key.
#[cfg(feature = "group")]
pub(super) struct MemberAsk<'k> {
    pub(super) id: u64,
    pub(super) keyexprs: bool,
    pub(super) subscribers: bool,
    pub(super) queryables: bool,
    pub(super) tokens: bool,
    pub(super) key: Option<&'k str>,
}

#[cfg(feature = "group")]
impl MemberAsk<'_> {
    /// This ask with no kind: what an Interest whose key is past the bound asks, as no row's key
    /// is longer and so none meets it.
    pub(super) fn reaching_nothing(self) -> Self {
        Self {
            keyexprs: false,
            subscribers: false,
            queryables: false,
            tokens: false,
            ..self
        }
    }

    /// Whether it asks for the entities a group is told as `what`.
    fn names(&self, what: GroupDeclaration) -> bool {
        match what {
            GroupDeclaration::Subscriber => self.subscribers,
            GroupDeclaration::Queryable { .. } => self.queryables,
            GroupDeclaration::Token => self.tokens,
        }
    }

    /// Whether `key` meets the key it asks about.
    fn meets(&self, key: &str) -> bool {
        self.key
            .is_none_or(|asked| wz_session_core::keyexpr_match::keyexpr_intersects(asked, key))
    }

    /// This ask kept past the frame it came in, its key copied: what a member is owed while its
    /// answer is refused (`group::GroupNotes::answer_member`). `None` for a key longer than the
    /// session composes one, which no row's key is.
    pub(super) fn owed(&self) -> Option<OwedAsk> {
        let key = match self.key {
            Some(key) => {
                let mut kept = KeyexprBuf::new();
                kept.push_str(key).ok()?;
                Some(kept)
            }
            None => None,
        };
        Some(OwedAsk {
            id: self.id,
            keyexprs: self.keyexprs,
            subscribers: self.subscribers,
            queryables: self.queryables,
            tokens: self.tokens,
            key,
        })
    }
}

/// A member's ask kept to be answered again whole ([`MemberAsk::owed`]), its key in a buffer of
/// the build's longest key (`MAX_KEYEXPR_BYTES`).
#[cfg(feature = "group")]
pub(super) struct OwedAsk {
    id: u64,
    keyexprs: bool,
    subscribers: bool,
    queryables: bool,
    tokens: bool,
    key: Option<KeyexprBuf>,
}

#[cfg(feature = "group")]
impl OwedAsk {
    /// The ask it keeps, as it was asked.
    pub(super) fn ask(&self) -> MemberAsk<'_> {
        MemberAsk {
            id: self.id,
            keyexprs: self.keyexprs,
            subscribers: self.subscribers,
            queryables: self.queryables,
            tokens: self.tokens,
            key: self.key.as_ref().map(KeyexprBuf::as_str),
        }
    }
}

/// An entity the scan of an Interest's answer met, which the answer reaches and whose key the
/// Interest's key meets ([`answer_interest`]).
#[cfg(any(feature = "interest-answer", feature = "group"))]
#[derive(Clone, Copy)]
struct Met<'t> {
    kind: DeclaredKind,
    id: EntityId,
    key: &'t str,
    /// Whether a queryable answers for the whole of its key.
    #[cfg(any(feature = "queryable", feature = "group"))]
    complete: bool,
    /// The traffic the entity takes, which a group is told it by.
    #[cfg(feature = "group")]
    origin: Locality,
}

/// Where an Interest's answer goes, in its own terms: a linked peer's face or a group. The scan
/// and its order are [`answer_interest`]'s; what a row is told as, and what ends the answer, are
/// the reach's.
#[cfg(any(feature = "interest-answer", feature = "group"))]
trait InterestAnswer {
    /// Whether a declaration whose links are `links` is told where the answer goes.
    fn reaches(&self, links: RowLinks) -> bool;
    /// Whether the Interest's key meets `key`.
    fn meets(&self, key: &str) -> bool;
    /// The key expression declared as `id` on `key`, which the answer reaches: told nowhere
    /// unless the reach answers key expressions.
    fn keyexpr(&mut self, _id: ExprId, _key: &str) {}
    /// An entity the answer reaches and the Interest's key meets.
    fn entity(&mut self, met: Met<'_>);
    /// What follows the last row: what the answer gathered, then the Interest's `DeclareFinal`.
    fn end(&mut self);
    /// Whether the last row handed, or the end, found no room where the answer goes, which stops
    /// the answer there to go on later. A reach that never stops answers `false`.
    fn stopped(&self) -> bool {
        false
    }
}

/// Where an Interest's answer stands in the session's tables: the table of [`ORDER`] and the
/// place of a slot in it ([`wz_session_core::slot_map::Slots::live_at`]). A slot keeps its place while rows before it go
/// and come, so an answer that stopped goes on from the row it stopped at, where a rank among the
/// live rows, as a transfer's [`Scan`] reads one, would pass a row over for each that went
/// before it and tell one twice for each that came.
#[cfg(any(feature = "interest-answer", feature = "group"))]
#[derive(Clone, Copy)]
struct AnswerAt {
    table: u8,
    slot: usize,
}

#[cfg(any(feature = "interest-answer", feature = "group"))]
impl AnswerAt {
    /// The first slot of the first table.
    const FIRST: Self = Self { table: 0, slot: 0 };
}

/// Answer an Interest from the session's tables through `to`: one walk of the tables in [`ORDER`],
/// slot by slot from `from`, each live row `to` reaches handed to it in that order, then its
/// end. An entity numbered `made_from` or later was declared after the Interest was read and is
/// passed over: the answer tells what the session held when it read the Interest, as a whole
/// answer written there does, and the FUTURE half of the Interest tells the rest; `None` where
/// the session had no id left to number a later one by. The one body of a linked peer's answer and
/// a group member's. Where `to` stopped (`InterestAnswer::stopped`): the row it stopped at, to
/// be handed again, or past the last table, where only the end is left; `None` once it ended.
#[cfg(any(feature = "interest-answer", feature = "group"))]
fn answer_interest<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    to: &mut dyn InterestAnswer,
    from: AnswerAt,
    made_from: Option<EntityId>,
) -> Option<AnswerAt> {
    let mut at = from;
    while let Some(&table) = ORDER.get(usize::from(at.table)) {
        let slots = tables.slots_of(table);
        while at.slot < slots.places() {
            let here = at;
            at.slot = at.slot.saturating_add(1);
            let Some(declared) = slots
                .live_at(here.slot)
                .map(|row| DeclaredRow { table, row })
                .filter(|declared| to.reaches(tables.links_of(*declared)))
            else {
                continue;
            };
            match declared_value(tables, declared, None) {
                Some(Delta::Keyexpr(id, key)) => to.keyexpr(id, key),
                Some(Delta::Entity {
                    kind,
                    id,
                    key,
                    #[cfg(any(feature = "queryable", feature = "group"))]
                    complete,
                    #[cfg(feature = "group")]
                    origin,
                    ..
                }) if made_from.is_none_or(|made_from| id < made_from) && to.meets(key.text()) => {
                    to.entity(Met {
                        kind,
                        id,
                        key: key.text(),
                        #[cfg(any(feature = "queryable", feature = "group"))]
                        complete,
                        #[cfg(feature = "group")]
                        origin,
                    });
                }
                _ => {}
            }
            if to.stopped() {
                return Some(here);
            }
        }
        at = AnswerAt {
            table: at.table.saturating_add(1),
            slot: 0,
        };
    }
    to.end();
    to.stopped().then_some(at)
}

/// Answer a group member's Interest, `asked`, on the group `answering` names, through `replies`:
/// one walk of the tables in [`ORDER`] ([`answer_interest`]), each row the group's links
/// reach that the Interest asks for, in the group's dialect, then the Interest's `DeclareFinal`,
/// as zenoh-pico answers a CURRENT Interest on its multicast transport
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_SET_IF_OK(ret, _z_interest_send_declare_final(zn, id, NULL));`). An entity is answered by
/// the id the group is told it by and its key (`GroupDeclarations::announced_id`), so one of the
/// session alone, or of a kind the dialect tells the group nothing of, is not; a key expression
/// only where the group is told the session's keyexprs. An AGGREGATE Interest is answered entity
/// by entity, as zenoh-pico's answer reads no AGGREGATE flag
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `ret = _z_interest_send_decl_subscriber(zn, id, NULL, restr_key_opt);`): the group keeps nothing of an Interest,
/// so a declaration made for the aggregate would stay with the member after the last entity it
/// stood for went, while each entity's own retraction reaches the group. Whether it was written
/// whole: one the group refused a reply of stops at that reply and sends no `DeclareFinal`, as a
/// member told the Final of an answer missing a row would hold a set it believes whole.
#[cfg(feature = "group")]
pub(super) fn answer_member<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    asked: &MemberAsk<'_>,
    answering: super::group::Answering,
    replies: &dyn MemberReplies,
) -> bool {
    let mut answer = MemberAnswer {
        asked,
        answering,
        replies,
        refused: false,
    };
    // A member's answer is never stopped: one the group refused is answered again whole.
    let _ = answer_interest(tables, &mut answer, AnswerAt::FIRST, None);
    !answer.refused
}

/// Where a group member's answer is written (`answer_member`): each reply offered to the group at
/// once, and what became of it.
#[cfg(feature = "group")]
pub(super) trait MemberReplies {
    /// Offer `reply`: taken, refused for want of room, or one the wire cannot carry.
    fn offer(&self, reply: MulticastReply<'_>) -> wz_session_mcu::group_drive::ReplyOffer;
}

/// A group member's Interest as [`answer_interest`] answers it: in the group's dialect, into the
/// group's replies, up to the first the group refused.
#[cfg(feature = "group")]
struct MemberAnswer<'a, 'k> {
    asked: &'a MemberAsk<'k>,
    answering: super::group::Answering,
    replies: &'a dyn MemberReplies,
    /// Whether the group refused a reply of the answer, which ends what it writes there.
    refused: bool,
}

#[cfg(feature = "group")]
impl MemberAnswer<'_, '_> {
    /// Offer `reply` unless the answer stopped at a refusal, which a refusal of it does. A reply
    /// the wire cannot carry is answered with nothing, and the answer goes on. Out of line: each
    /// kind of the answer's replies is offered by this one body.
    #[inline(never)]
    fn reply(&mut self, reply: MulticastReply<'_>) {
        if !self.refused {
            self.refused =
                self.replies.offer(reply) == wz_session_mcu::group_drive::ReplyOffer::Refused;
        }
    }
}

#[cfg(feature = "group")]
impl InterestAnswer for MemberAnswer<'_, '_> {
    fn reaches(&self, links: RowLinks) -> bool {
        super::link_sets::reaches_group(links, self.answering.row)
    }

    fn meets(&self, key: &str) -> bool {
        self.asked.meets(key)
    }

    fn keyexpr(&mut self, id: ExprId, key: &str) {
        let form = self.answering.form.get();
        let asks = self.asked.keyexprs && self.answering.told.declares_keyexprs();
        // A keyexpr the wire cannot carry is answered with nothing, as it was announced.
        let carried = core::num::NonZero::new(id).filter(|&mapping_id| {
            asks && self.asked.meets(key) && declare_kexpr(form, mapping_id, key).is_ok()
        });
        if let Some(mapping_id) = carried {
            self.reply(MulticastReply::Declaration(
                DeclarationReply::Keyexpr {
                    interest_id: self.asked.id,
                    mapping_id,
                    keyexpr: key,
                },
                form,
            ));
        }
    }

    fn entity(&mut self, met: Met<'_>) {
        let what = met.kind.on_group(met.complete);
        if !self.asked.names(what) {
            return;
        }
        let reply = self
            .answering
            .told
            .announced_id(what, met.id, met.origin)
            .and_then(|announced| {
                entity_reply(
                    self.answering.form.get(),
                    what,
                    announced,
                    met.key,
                    self.asked.id,
                )
            });
        if let Some(reply) = reply {
            self.reply(reply);
        }
    }

    fn end(&mut self) {
        self.reply(MulticastReply::Declaration(
            DeclarationReply::Final {
                interest_id: self.asked.id,
            },
            self.answering.form.get(),
        ));
    }
}

/// The answer to Interest `interest_id` that declares the entity a group is told as `what`, by
/// `id` on `keyexpr`, written in `form`: `None` for a kind this build keeps no row of.
#[cfg(feature = "group")]
fn entity_reply(
    form: wz_session_core::policy::DeclareQosExt,
    what: GroupDeclaration,
    id: u64,
    keyexpr: &str,
    interest_id: u64,
) -> Option<MulticastReply<'_>> {
    match what {
        GroupDeclaration::Subscriber => Some(MulticastReply::Declaration(
            DeclarationReply::Subscriber {
                interest_id,
                subscriber_id: id,
                keyexpr,
            },
            form,
        )),
        #[cfg(feature = "queryable")]
        GroupDeclaration::Queryable { complete } => Some(MulticastReply::Declaration(
            DeclarationReply::Queryable {
                interest_id,
                queryable_id: id,
                keyexpr,
                complete,
            },
            form,
        )),
        #[cfg(feature = "liveliness")]
        GroupDeclaration::Token => Some(MulticastReply::Token {
            token_id: id,
            keyexpr,
            interest_id,
            form,
        }),
        #[cfg(not(all(feature = "queryable", feature = "liveliness")))]
        _ => None,
    }
}

/// Answer a linked peer's CURRENT Interest, `asked`, through `sink`, its face's actions, whose link
/// is `link`, from where `progress` says it stopped: one walk of the tables in [`ORDER`]
/// ([`answer_interest`]), each subscriber, queryable and token the session held when it read the
/// Interest that the Interest asks for, `link` admits and its key meets, declared stamped with the Interest's id, then the Interest's
/// `DeclareFinal`. An AGGREGATE Interest is answered, for each kind it asks, by one declaration
/// under its own key where an entity of that kind meets it, a client's write filter matching an
/// aggregate's answer by its key: its subscribers by the id its kept row took
/// (`LinkInterest::kept`), `0` where no row keeps it, as every other kind is. A key past the bound
/// meets no entity. A send the link has no room for stops the answer there, nothing of it taken as
/// told: whether the aggregated subscribers were declared by a kept row's id, which then holds them
/// as told, and where the answer goes on once the link has room, `None` once it is written whole.
#[cfg(feature = "interest-answer")]
pub(super) fn answer_link<
    S: wz_session_core::response_sink::DeclareReplySink + ?Sized,
    Abi: EngineCallbacks,
>(
    tables: &super::CoopTables<Abi>,
    asked: &LinkInterest<'_>,
    progress: AnswerProgress,
    link: FaceLink,
    sink: &S,
) -> (bool, Option<AnswerProgress>) {
    let mut answer = LinkAnswer {
        asked,
        link,
        sink,
        met: progress.met,
        stopped: false,
        told_kept: false,
    };
    let from = answer_interest(tables, &mut answer, progress.from, progress.made_from);
    (
        answer.told_kept,
        from.map(|from| AnswerProgress {
            from,
            made_from: progress.made_from,
            met: answer.met,
        }),
    )
}

/// How far a linked peer's answer went ([`answer_link`]): the row it goes on from, the id from
/// which an entity was declared after the Interest was read, and what it met so far of each kind
/// an AGGREGATE Interest asks, and which of the end's declarations it told.
#[cfg(feature = "interest-answer")]
#[derive(Clone, Copy)]
pub(super) struct AnswerProgress {
    from: AnswerAt,
    made_from: Option<EntityId>,
    met: AnswerMet,
}

#[cfg(feature = "interest-answer")]
impl AnswerProgress {
    /// The same progress, its end to tell the aggregated subscribers where `tell`, and not to
    /// tell them otherwise: what the Interest's kept row says of them as the answer goes on
    /// (`link_interest_untold`), which outweighs what the answer met before it stopped.
    pub(super) fn aggregated_subscribers(mut self, tell: bool) -> Self {
        if tell {
            self.met.subscribers = true;
        } else {
            self.met.told |= TOLD_SUBSCRIBERS;
        }
        self
    }

    /// An answer not begun, to an Interest `tables` hold the declarations of as it is read: an
    /// entity they number from here on is told by the Interest's FUTURE half, and not by the
    /// answer, however far it has gone when the entity is declared.
    pub(super) fn start<Abi: EngineCallbacks>(tables: &super::CoopTables<Abi>) -> Self {
        Self {
            from: AnswerAt::FIRST,
            made_from: tables.next_entity_id(),
            met: AnswerMet {
                subscribers: false,
                #[cfg(feature = "queryable")]
                queryables: None,
                #[cfg(feature = "liveliness")]
                tokens: false,
                told: 0,
            },
        }
    }
}

/// What an answer met of each kind an AGGREGATE Interest asks, and which of the end's
/// declarations it told already ([`TOLD_SUBSCRIBERS`] and its siblings).
#[cfg(feature = "interest-answer")]
#[derive(Clone, Copy)]
struct AnswerMet {
    subscribers: bool,
    /// A queryable met, and whether one met is complete.
    #[cfg(feature = "queryable")]
    queryables: Option<bool>,
    #[cfg(feature = "liveliness")]
    tokens: bool,
    told: u8,
}

/// The bit of [`AnswerMet::told`] set once the aggregated subscribers were declared.
#[cfg(feature = "interest-answer")]
const TOLD_SUBSCRIBERS: u8 = 1;
/// The bit set once the aggregated queryables were declared.
#[cfg(all(feature = "interest-answer", feature = "queryable"))]
const TOLD_QUERYABLES: u8 = 2;
/// The bit set once the aggregated tokens were declared.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
const TOLD_TOKENS: u8 = 4;

/// A linked peer's Interest whose answer stopped for room, kept past the frame it came in, its key
/// copied, with how far its answer went: what the face's read owes before it reads on
/// (`direct::FaceRecords::owed_answer`). One a face at most: the read stops at it.
#[cfg(feature = "interest-answer")]
pub(super) struct OwedAnswer {
    id: u64,
    subscribers: bool,
    queryables: bool,
    tokens: bool,
    aggregate: bool,
    key: OwedKey,
    /// The key's text when `key` is [`OwedKey::Key`], empty otherwise: the row's one place for
    /// it, in a buffer of the build's longest key (`MAX_KEYEXPR_BYTES`).
    key_text: KeyexprBuf,
    kept: Option<u32>,
    progress: AnswerProgress,
}

/// The key an owed answer's Interest restricts it to ([`LinkKey`]); a key itself is the text the
/// row holds in [`OwedAnswer::key_text`], so no form of it carries a buffer of its own.
#[cfg(feature = "interest-answer")]
#[derive(Clone, Copy)]
enum OwedKey {
    Every,
    Key,
    PastBound,
}

#[cfg(feature = "interest-answer")]
impl OwedAnswer {
    /// `asked`, whose answer stopped where `progress` says, kept. `None` for a key longer than
    /// the session composes one, which no Interest's resolved key is.
    pub(super) fn of(asked: &LinkInterest<'_>, progress: AnswerProgress) -> Option<Self> {
        let mut key_text = KeyexprBuf::new();
        let key = match asked.key {
            LinkKey::Every => OwedKey::Every,
            LinkKey::Key(key) => {
                key_text.push_str(key).ok()?;
                OwedKey::Key
            }
            LinkKey::PastBound => OwedKey::PastBound,
        };
        Some(Self {
            id: asked.id,
            subscribers: asked.subscribers,
            queryables: asked.queryables,
            tokens: asked.tokens,
            aggregate: asked.aggregate,
            key,
            key_text,
            kept: asked.kept,
            progress,
        })
    }

    /// The Interest it keeps, as it was asked.
    pub(super) fn asked(&self) -> LinkInterest<'_> {
        LinkInterest {
            id: self.id,
            subscribers: self.subscribers,
            queryables: self.queryables,
            tokens: self.tokens,
            aggregate: self.aggregate,
            key: match self.key {
                OwedKey::Every => LinkKey::Every,
                OwedKey::Key => LinkKey::Key(self.key_text.as_str()),
                OwedKey::PastBound => LinkKey::PastBound,
            },
            kept: self.kept,
        }
    }

    /// How far its answer went.
    pub(super) fn progress(&self) -> AnswerProgress {
        self.progress
    }

    /// The same answer, gone as far as `progress` says.
    pub(super) fn went(self, progress: AnswerProgress) -> Self {
        Self { progress, ..self }
    }
}

/// A linked peer's Interest as [`answer_interest`] answers it: through its face's actions, and,
/// for an AGGREGATE Interest, what it met of each kind it asks. Stopped at the first send its link
/// had no room for.
#[cfg(feature = "interest-answer")]
struct LinkAnswer<'a, 'k, S: wz_session_core::response_sink::DeclareReplySink + ?Sized> {
    asked: &'a LinkInterest<'k>,
    link: FaceLink,
    sink: &'a S,
    met: AnswerMet,
    stopped: bool,
    /// Whether the aggregated subscribers were declared by a kept row's id.
    told_kept: bool,
}

#[cfg(feature = "interest-answer")]
impl<S: wz_session_core::response_sink::DeclareReplySink + ?Sized> LinkAnswer<'_, '_, S> {
    /// Whether the link took `sent`: one refused for want of room stops the answer. Any other
    /// refusal is the link's going, which takes the answer with it, so it is passed over.
    fn took(&mut self, sent: wz_session_core::response_sink::ReplySent) -> bool {
        self.stopped = sent == Err(wz_session_core::send_wire_error::SendWireError::NoRoom);
        !self.stopped
    }
}

#[cfg(feature = "interest-answer")]
impl<S: wz_session_core::response_sink::DeclareReplySink + ?Sized> InterestAnswer
    for LinkAnswer<'_, '_, S>
{
    fn reaches(&self, links: RowLinks) -> bool {
        links.admits(self.link)
    }

    fn meets(&self, key: &str) -> bool {
        match self.asked.key {
            LinkKey::Every => true,
            LinkKey::Key(asked) => wz_session_core::keyexpr_match::keyexpr_intersects(asked, key),
            LinkKey::PastBound => false,
        }
    }

    fn entity(&mut self, met: Met<'_>) {
        let asked = self.asked;
        let (id, key) = (u64::from(met.id), met.key);
        match met.kind {
            DeclaredKind::Subscriber if asked.subscribers => {
                if asked.aggregate {
                    self.met.subscribers = true;
                } else {
                    let sent = self.sink.send_declare_subscriber_reply(id, key, asked.id);
                    let _ = self.took(sent);
                }
            }
            #[cfg(feature = "queryable")]
            DeclaredKind::Queryable if asked.queryables => {
                if asked.aggregate {
                    self.met.queryables = Some(met.complete || self.met.queryables == Some(true));
                } else {
                    let sent =
                        self.sink
                            .send_declare_queryable_reply(id, key, met.complete, asked.id);
                    let _ = self.took(sent);
                }
            }
            #[cfg(feature = "liveliness")]
            DeclaredKind::Token if asked.tokens => {
                if asked.aggregate {
                    self.met.tokens = true;
                } else {
                    let sent = self.sink.send_declare_token_reply(id, key, asked.id);
                    let _ = self.took(sent);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self) {
        let (asked, sink) = (self.asked, self.sink);
        // An Interest that names no key is answered under the key every key meets.
        let own = match asked.key {
            LinkKey::Key(key) => key,
            LinkKey::Every | LinkKey::PastBound => "**",
        };
        if self.met.subscribers && self.met.told & TOLD_SUBSCRIBERS == 0 {
            let sent =
                sink.send_declare_subscriber_reply(asked.kept.map_or(0, u64::from), own, asked.id);
            if !self.took(sent) {
                return;
            }
            self.met.told |= TOLD_SUBSCRIBERS;
            self.told_kept = asked.kept.is_some();
        }
        #[cfg(feature = "queryable")]
        if let Some(complete) = self
            .met
            .queryables
            .filter(|_| self.met.told & TOLD_QUERYABLES == 0)
        {
            if !self.took(sink.send_declare_queryable_reply(0, own, complete, asked.id)) {
                return;
            }
            self.met.told |= TOLD_QUERYABLES;
        }
        #[cfg(feature = "liveliness")]
        if self.met.tokens && self.met.told & TOLD_TOKENS == 0 {
            if !self.took(sink.send_declare_token_reply(0, own, asked.id)) {
                return;
            }
            self.met.told |= TOLD_TOKENS;
        }
        let _ = self.took(sink.send_declare_final_reply(asked.id));
    }

    fn stopped(&self) -> bool {
        self.stopped
    }
}

/// Where a change lies in the replay's order, and which way it moves a face's replay.
#[derive(Clone, Copy)]
enum Place {
    /// The declaration of this row was made at this place.
    Made(usize, DeclaredRow),
    /// The declaration that lay at this place went.
    Gone(usize),
}

/// The face a transfer tells ([`transfer_rows`]): its place `at`, its `wire`, and, where a peer
/// is told only what its kept Interests ask, what it `asked`.
struct TransferTo<'a, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> {
    wire: Option<super::FaceLink<'a, C, L, Abi>>,
    at: usize,
    #[cfg(feature = "interest-answer")]
    asked: Option<wz_session_core::table_view::TableViewMut<'a, SubscriberPeer<crate::FacePolicy>>>,
}

/// The walk of one turn of a transfer over its places in the replay's order, then its `end` when
/// there is one: the change each place tells a face whose link is `link`, read off its row in
/// `tables` as it is reached, over the tables in [`ORDER`] ([`Scan`]). Which change comes next
/// and where the walk stops is the walk's; the telling is its caller's ([`transfer_rows`]), which
/// hands it each answer before it asks for the next change. A place with nothing to send, and a
/// declaration whose links do not admit `link`, count as taken: the latter's retraction is not
/// told to the face either (`fan_out`). One stop rule: the walk ends at the first change the link
/// does not take, refused, with no wire to go through, or with no room left in a plan; the places
/// end at the last declaration the tables hold, so a lap names no length.
struct TransferWalk<'t, Abi: EngineCallbacks> {
    tables: &'t super::CoopTables<Abi>,
    scan: Scan<'t, Abi>,
    link: FaceLink,
    /// Whether the face's peer is asked for what the session's liveliness subscribers hear, as
    /// the session's dialect says of a link that comes up (`WireDialect::asks_each_new_link`).
    #[cfg(feature = "liveliness")]
    asks: bool,
    /// The place of the change last handed out, or of the next to read.
    place: usize,
    /// The end of the places: the turn's, or the place past the last declaration the tables hold.
    last: usize,
    end: Option<Delta<'static>>,
    /// Whether the link took any declaration of the walk.
    told: bool,
}

impl<'t, Abi: EngineCallbacks> TransferWalk<'t, Abi> {
    /// The walk of `places`, then of `end`, for a face whose link is `link`.
    fn new(
        tables: &'t super::CoopTables<Abi>,
        link: FaceLink,
        #[cfg(feature = "liveliness")] asks: bool,
        places: Range<usize>,
        end: Option<Delta<'static>>,
    ) -> Self {
        Self {
            tables,
            scan: Scan::new(tables),
            link,
            #[cfg(feature = "liveliness")]
            asks,
            place: places.start,
            last: places.end,
            end,
            told: false,
        }
    }

    /// The next change to tell and the declaration it is read off, where it is one: `None` once
    /// every place and the end are told.
    // Out of line: the walk's one body, whatever link its caller tells the changes over.
    #[inline(never)]
    fn next(&mut self) -> Option<(Option<DeclaredRow>, Delta<'t>)> {
        loop {
            if self.place >= self.last {
                return self.end.take().map(|end| (None, end));
            }
            let Some(declared) = self.scan.at(self.place) else {
                // Past the last declaration the tables hold.
                self.last = self.place;
                continue;
            };
            let tables = self.tables;
            let row = declared.filter(|declared| tables.links_of(*declared).admits(self.link));
            let delta = row.and_then(|declared| declared_value(tables, declared, None));
            // A liveliness subscriber's Interest where the dialect asks a new link nothing is a
            // place with nothing to send.
            #[cfg(feature = "liveliness")]
            let delta = delta.filter(|delta| self.asks || !matches!(delta, Delta::Ask { .. }));
            match delta {
                Some(delta) => return Some((row, delta)),
                None => self.place = self.place.saturating_add(1),
            }
        }
    }

    /// The link answered the change [`Self::next`] handed out as [`Legs::tell`] does, its sends
    /// `ended` where it refused it as one whose writer is gone: what the walk did, where it stops
    /// at that change, which one the link took does not.
    fn answer(&mut self, took: Option<bool>, ended: bool) -> Option<Transferred> {
        if took == Some(true) {
            self.told = true;
            self.place = self.place.saturating_add(1);
            return None;
        }
        Some(Transferred {
            told: self.told,
            stopped: Some(Stopped {
                at: self.place,
                refused: took.is_some(),
                ended: ended && took == Some(false),
            }),
        })
    }

    /// What a walk that told every change it handed out did.
    fn done(&self) -> Transferred {
        Transferred {
            told: self.told,
            stopped: None,
        }
    }

    /// What a walk did that could tell nothing, its face holding no wire or the caller's hold
    /// lending none: it stops at its first place, where a stop at its first declaration would
    /// resume too, the places before it holding nothing to send.
    fn unlinked(&self) -> Transferred {
        Transferred {
            told: false,
            stopped: Some(Stopped {
                at: self.place,
                refused: false,
                ended: false,
            }),
        }
    }
}

/// Tell the face `to` each change `walk` hands out, through the face's `wire` and `legs`
/// ([`Legs::tell`]), one send for every change, each answer handed back to the walk before the
/// next change: the one loop of every transfer, a lap's of the whole sequence and a paced turn's of
/// its burst alike. A turn the hold already says reaches no link (`Legs::lends_no_link`), or whose
/// face holds none, tells nothing.
fn transfer_rows<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    mut walk: TransferWalk<'_, Abi>,
    to: TransferTo<'_, C, L, Abi>,
    legs: &mut Legs<'_, C, L, Abi>,
) -> Transferred {
    let TransferTo {
        wire,
        at,
        #[cfg(feature = "interest-answer")]
        mut asked,
    } = to;
    let Some(wire) = wire.filter(|_| !legs.lends_no_link()) else {
        return walk.unlinked();
    };
    #[cfg(feature = "interest-answer")]
    let tables = walk.tables;
    while let Some((row, delta)) = walk.next() {
        #[cfg(feature = "interest-answer")]
        let took = tell_face(
            legs,
            at,
            &wire,
            row,
            &delta,
            &mut None,
            asked.as_mut().map(|peer| (peer.reborrow(), tables)),
        )
        .took();
        #[cfg(not(feature = "interest-answer"))]
        let took = legs.tell(at, &wire, row, &delta, &mut None);
        if let Some(done) = walk.answer(took, legs.take_ended()) {
            return done;
        }
    }
    walk.done()
}

/// Tell `delta`, when there is one, to each face of `faces` that is up, through `legs`, where the
/// face's replay is past `place` and the declaration's `links` admit the face's link, and move
/// the replay of every face that is up by `place`: whether a face it was sent to refused it. The
/// one walk of the faces for every change, a declaration and a retraction of every kind alike;
/// `faces` alone, so a caller can read another part of the session (a row of the session core's
/// tables, which `delta` borrows) while the faces are written. A plan tells the change in one
/// entry, made for the first face it is told to and marked for each face after.
///
/// A face whose replay has not reached the place tells the declaration in its turn, and was never
/// told one that went before it, so a retraction is told only to a face whose peer was told what
/// it retracts; in a build that reaches no pace, the replay is the one lap its link came up with,
/// past everything once it ran. A face the declaration's links do not admit is told nothing of it,
/// now or in its replay. A refusal is the refusing face's: every other face is told all the same,
/// and nothing is taken back from a face that took it. A face that refuses a declaration, or that
/// a plan has no room left to tell it, has its replay put back to the declaration's place, so its
/// next turn tells it and what follows it. Where a refusal excludes
/// (`declaration-refusal-excludes`) the refusing face leaves the view ([`exclude_refusing`]),
/// and no later change is sent it, unless a refusal fails the change whole
/// (`refusal_fails_whole`, a client's declaration): the change then goes back, so the face missed
/// nothing that stands and stays in the view. A face whose link refused it with its sends ended
/// has its replay given up and its link left to its receive, which ends it, nothing sent over the
/// link reaching its peer again.
#[inline(never)]
/// Move the replay of each face [`fan_out`] walks (its link up and holding a wire) by a change at
/// `place` (`Replay::moved_by`), where the tables keep what each face was told and the one writer
/// of what a face is owed tells the change (`Replays::tell_owed`): the change's walk tells no
/// face, and each replay's turns still count every declaration the session holds.
fn count_in_replays<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    faces: &mut impl FacePlaces<Face<C, L, Abi>, LinkCount>,
    place: Place,
) {
    if !ReplayPacing::REACHABLE {
        return;
    }
    for (_, held) in faces.placed_mut() {
        if held.row.life.phase() == LinkPhase::Up && held.face.link.wire().is_some() {
            let _ = held.face.up.replay.moved_by(place);
        }
    }
}

fn fan_out<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    faces: &mut impl FacePlaces<Face<C, L, Abi>, LinkCount>,
    place: Place,
    delta: Option<&Delta<'_>>,
    links: RowLinks,
    refusal_fails_whole: bool,
    #[cfg(feature = "interest-answer")] asked: Option<&super::CoopTables<Abi>>,
    through: ToldThrough<'_, '_, C, L, Abi>,
) -> bool {
    let ToldThrough { legs, entry } = through;
    // Where the tables keep what each face was told, a face is written a change by the one writer
    // of what it is owed (`Replays::tell_owed`), never by the change's walk.
    if super::CoopTables::<Abi>::TOLD_KEPT {
        return false;
    }
    // Nothing is sent through a hold that lends no link, and a walk with nothing to send only moves
    // the replays' cursors, of which a build that reaches no pace keeps none.
    let delta = delta.filter(|_| !legs.lends_no_link());
    #[cfg(feature = "group")]
    let delta = delta.filter(|delta| delta.tells_links());
    if delta.is_none() && !ReplayPacing::REACHABLE {
        return false;
    }
    let row = match place {
        Place::Made(_, row) => Some(row),
        Place::Gone(_) => None,
    };
    let mut refused = false;
    for (at, held) in faces.placed_mut() {
        if held.row.life.phase() != LinkPhase::Up {
            continue;
        }
        // The wire and the replay are fields apart: the replay's cursor moves while the wire is
        // held.
        let face = held.face;
        let Some(wire) = face.link.wire() else {
            continue;
        };
        let meets = face
            .up
            .replay
            .meets(place, link_sets::face_link(&*held.row), links);
        let Some(delta) = delta.filter(|_| meets) else {
            continue;
        };
        #[cfg(feature = "interest-answer")]
        let took = tell_face(
            legs,
            at,
            &wire,
            row,
            delta,
            entry,
            asked.and_then(|tables| {
                Some((asked_by(true, face.up.facts.as_ref(), held.row)?, tables))
            }),
        )
        .took();
        #[cfg(not(feature = "interest-answer"))]
        let took = legs.tell(at, &wire, row, delta, entry);
        refused |= took == Some(false);
        // A stream whose sends ended under the change is told nothing more and is not ended here:
        // its receive ends it once it has read what its peer sent before its end.
        if legs.take_ended() && took == Some(false) {
            face.up.replay.discard();
            continue;
        }
        let leaves = face.up.replay.answered(place, took, refusal_fails_whole);
        #[cfg(feature = "declaration-refusal-excludes")]
        if leaves {
            exclude_refusing(&mut face.up.replay, &wire);
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        let _ = leaves;
    }
    refused
}

/// The FUTURE Interests the row `row` of a face keeps, where the face's peer is told a subscriber
/// only where one of them asks for it: a client's (`facts`, what its link said as it came up), of a
/// session that asks its faces (`asks`, [`EngineHalf::asks_faces`]). `None` for every other face,
/// told every change.
#[cfg(feature = "interest-answer")]
fn asked_by<'r>(
    asks: bool,
    facts: Option<&super::UpFacts>,
    row: &'r mut super::registry::FaceRow,
) -> Option<wz_session_core::table_view::TableViewMut<'r, SubscriberPeer<crate::FacePolicy>>> {
    let client = facts.and_then(|facts| facts.whatami) == Some(WhatAmI::Client.to_wire());
    (asks && client).then(|| row.peer.subscribers_mut())
}

/// What a tell to a face whose peer may be told only what it asks came to ([`tell_face`]).
#[cfg(feature = "interest-answer")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Telling {
    /// Nothing was told: none of the Interests the face's peer keeps asks for the change.
    Unasked,
    /// Told, taken as [`Legs::tell`] says: the first of its messages that was not taken.
    Told(Option<bool>),
}

#[cfg(feature = "interest-answer")]
impl Telling {
    /// As [`Legs::tell`] answers: a change the face was told nothing of counts as taken, as a
    /// declaration its links do not admit does.
    fn took(self) -> Option<bool> {
        match self {
            Self::Unasked => Some(true),
            Self::Told(took) => took,
        }
    }
}

/// Tell the face at `at`, whose link is `wire`, the change `delta` through `legs`
/// ([`Legs::tell`]), as its peer is told it. Where `asked` holds the FUTURE Interests its row keeps
/// ([`asked_by`]), a subscriber is told as itself where a plain one asks for it, and as each
/// AGGREGATE one's declaration under that Interest's own key where none was told yet; its retraction
/// as itself where a plain one asked for it, and as an aggregate's retraction where no subscriber
/// left in `asked`'s tables meets it. An aggregate whose message was not taken stays untold, so the
/// next subscriber, or the face's replay, tells it. A queryable and a token are told every face.
#[cfg(feature = "interest-answer")]
fn tell_face<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    legs: &mut Legs<'_, C, L, Abi>,
    at: usize,
    wire: &super::FaceLink<'_, C, L, Abi>,
    row: Option<DeclaredRow>,
    delta: &Delta<'_>,
    entry: &mut EntryAt,
    asked: Option<(
        wz_session_core::table_view::TableViewMut<'_, SubscriberPeer<crate::FacePolicy>>,
        &super::CoopTables<Abi>,
    )>,
) -> Telling {
    tell_face_by(
        &mut |row, delta, shares| {
            if shares {
                legs.tell(at, wire, row, delta, entry)
            } else {
                legs.tell(at, wire, row, delta, &mut None)
            }
        },
        row,
        delta,
        asked,
    )
}

/// One message told to a face ([`tell_face_by`]): the row it names, the message, and whether it is
/// the change itself; what its link answered, as [`Legs::tell`] answers.
#[cfg(feature = "interest-answer")]
type TellOne<'t> = dyn FnMut(Option<DeclaredRow>, &Delta<'_>, bool) -> Option<bool> + 't;

/// [`tell_face`] through `tell`, which sends one message to the face as [`Legs::tell`] answers,
/// told whether the message is the change itself, which shares the change's entry in a plan, or
/// an aggregate's, the face's alone: the one body of a face's tell, through the decision's legs
/// and through a link lent to the writer of what the face is owed (`Replays::tell_owed`) alike.
#[cfg(feature = "interest-answer")]
fn tell_face_by<Abi: EngineCallbacks>(
    tell: &mut TellOne<'_>,
    row: Option<DeclaredRow>,
    delta: &Delta<'_>,
    asked: Option<(
        wz_session_core::table_view::TableViewMut<'_, SubscriberPeer<crate::FacePolicy>>,
        &super::CoopTables<Abi>,
    )>,
) -> Telling {
    let Some((mut peer, tables)) = asked else {
        return Telling::Told(tell(row, delta, true));
    };
    let mut took = Some(true);
    let mut told = false;
    // An aggregate's message is its face's alone, so it takes no entry another face shares.
    let mut tell_aggregate = |tell: &mut TellOne<'_>, message: &Delta<'_>| {
        told = true;
        let this = tell(None, message, false);
        if took == Some(true) {
            took = this;
        }
        this == Some(true)
    };
    let plain = match *delta {
        Delta::Entity {
            kind: DeclaredKind::Subscriber,
            key,
            #[cfg(feature = "group")]
            origin,
            ..
        } => peer.ask_declared(key.text(), &mut |id, asked_key| {
            NamedKey::literal(asked_key).is_some_and(|key| {
                let declared = Delta::Entity {
                    kind: DeclaredKind::Subscriber,
                    id,
                    key,
                    complete: false,
                    #[cfg(feature = "group")]
                    origin,
                };
                tell_aggregate(&mut *tell, &declared)
            })
        }),
        Delta::EntityGone {
            kind: DeclaredKind::Subscriber,
            key: Some(key),
            ..
        } => peer.ask_retracted(tables, key, &mut |id| {
            let gone = Delta::EntityGone {
                kind: DeclaredKind::Subscriber,
                id,
                names: None,
                #[cfg(feature = "group")]
                groups: None,
                key: None,
            };
            tell_aggregate(&mut *tell, &gone)
        }),
        _ => return Telling::Told(tell(row, delta, true)),
    };
    if plain {
        let this = tell(row, delta, true);
        told = true;
        if took == Some(true) {
            took = this;
        }
    }
    if told {
        Telling::Told(took)
    } else {
        Telling::Unasked
    }
}

/// The destination whose link refused a change leaves the view (fail-stop exclusion: F. B.
/// Schneider, "Byzantine Generals in Action: Implementing Fail-Stop Processors", ACM TOCS 2(2),
/// 1984): no later change reaches it, and its link is ended, after the session's lock as every
/// end of a link is, so its return is a join whose transfer repairs what it missed.
// Out of line: the one place a refusal excludes, named by the capability-cost gate.
#[cfg(feature = "declaration-refusal-excludes")]
#[inline(never)]
fn exclude_refusing<W: wz_runtime_coop::faces::FaceWire + ?Sized>(replay: &mut Replay, wire: &W) {
    replay.excluded = true;
    wire.abort();
}

/// Where the entry of one message stands in a plan as its faces are told it ([`Legs`]): not made
/// yet, made at its index, or found no room for.
type EntryAt = Option<Option<usize>>;

/// What one change is told through ([`fan_out`]): the `legs` of the decision and the change's
/// `entry` in a plan, shared by every face and group it is told to.
// Two references only: a call passes the pair in two registers, as it passes them apart.
struct ToldThrough<'l, 'a, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> {
    legs: &'l mut Legs<'a, C, L, Abi>,
    entry: &'l mut EntryAt,
}

/// What a decision tells the faces through ([`Replays::announce`], [`Replays::retract`], a turn of a
/// transfer): where the build writes plans (`wz_plans`) and the caller holds a slot, the plan of
/// that slot, written to each face after the session's lock; otherwise each face's link, sent now
/// through `tx`, the hold the caller took. `tx` is also what a group's row is reached through.
pub(super) struct Legs<'a, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> {
    tx: super::LinkTxOf<'a, C, L>,
    /// The callbacks of the engine whose faces and groups are told.
    abi: core::marker::PhantomData<fn() -> Abi>,
    #[cfg(wz_plans)]
    draft: Option<super::plan::Draft<'a>>,
    /// The operation's own message (`Self::own`), as its caller made it.
    own: Option<&'a dyn SendTo<C, SinkOf<L>>>,
    /// Whether the faces and the groups are told anything ([`Self::untold`]). Where the dial
    /// role's face is the only one and an operation holds its place, a hold of no wire says it
    /// alone.
    #[cfg(any(feature = "listen", feature = "group", wz_one_lock))]
    tells: bool,
    /// Whether the last change sent now was refused by a stream whose sends had ended
    /// ([`Self::take_ended`]).
    ended: bool,
    /// The faces still owed changes of the declarations as the operation decides, which no message
    /// of its own overtakes (`Self::stand_behind`), and those its own message was held back from.
    #[cfg(not(wz_plans))]
    behind: super::ToldFaces,
    #[cfg(not(wz_plans))]
    held_own: super::ToldFaces,
    /// The declaration the operation fails whole where a face's link refuses it.
    #[cfg(not(wz_plans))]
    whole: Option<DeclaredRow>,
}

impl<'a, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>
    Legs<'a, C, L, Abi>
{
    /// Sends made now, through `tx`, the operation's own message being `own`.
    pub(super) fn now(
        tx: super::LinkTxOf<'a, C, L>,
        own: Option<&'a dyn SendTo<C, SinkOf<L>>>,
    ) -> Self {
        Self {
            tx,
            abi: core::marker::PhantomData,
            #[cfg(wz_plans)]
            draft: None,
            own,
            #[cfg(any(feature = "listen", feature = "group", wz_one_lock))]
            tells: true,
            ended: false,
            #[cfg(not(wz_plans))]
            behind: super::ToldFaces::NONE,
            #[cfg(not(wz_plans))]
            held_own: super::ToldFaces::NONE,
            #[cfg(not(wz_plans))]
            whole: None,
        }
    }

    /// Legs that tell no face and no group: what the program's undeclaration on a session a step
    /// ended takes its rows out through, the replays' order moved past them, as that
    /// undeclaration sends nothing (`Session::unreleased`), though a face's link may stand
    /// until the close ends it. `tx` is a hold of no face's place
    /// (`Session::unheld_tx`), which, where the dial role's face is the only one, lends no
    /// link by itself.
    pub(super) fn untold(tx: super::LinkTxOf<'a, C, L>) -> Self {
        Self {
            tx,
            abi: core::marker::PhantomData,
            #[cfg(wz_plans)]
            draft: None,
            own: None,
            #[cfg(any(feature = "listen", feature = "group", wz_one_lock))]
            tells: false,
            ended: false,
            #[cfg(not(wz_plans))]
            behind: super::ToldFaces::NONE,
            #[cfg(not(wz_plans))]
            held_own: super::ToldFaces::NONE,
            #[cfg(not(wz_plans))]
            whole: None,
        }
    }

    /// Sends written into `draft`, the plan of the slot the operation holds; `tx` reaches the
    /// groups' rows.
    #[cfg(wz_plans)]
    pub(super) fn planned(tx: super::LinkTxOf<'a, C, L>, draft: super::plan::Draft<'a>) -> Self {
        Self {
            tx,
            abi: core::marker::PhantomData,
            draft: Some(draft),
            own: None,
            #[cfg(any(feature = "listen", feature = "group", wz_one_lock))]
            tells: true,
            ended: false,
        }
    }

    /// Tell the face at place `at`, whose link is `wire`, the operation's own message, the one
    /// its caller handed (`Session::planned_with`): whether it took it, `Some(true)` for a leg
    /// of the plan; `None` while the face holds no wire, the plan has no room for it, or the
    /// operation has no message of its own. `entry` keeps its entry for the next face.
    pub(super) fn own(
        &mut self,
        at: usize,
        wire: &super::FaceLink<'_, C, L, Abi>,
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
        // A face still owed changes of the declarations is written them first, after the decision
        // (`Session::planned_told`): a message of the operation's own may name what they declare.
        #[cfg(not(wz_plans))]
        if self.behind.has(at) {
            self.held_own.set(at);
            return None;
        }
        let took = super::send_through(wire, self.tx, own)?;
        own.told(at, took);
        Some(took)
    }

    /// Tell `group` the change `delta` in its own words (`super::group::tell_group`): a leg of the
    /// plan to the group's row, which its writer writes under the row's send place once the
    /// session's lock is let go of, or now, through the row's send place `tx` reaches. A group
    /// whose session ended is told nothing. `entry` keeps the change's entry in the plan, the
    /// faces' and the groups' one, which a declaration's row `row` names.
    #[cfg(feature = "group")]
    fn tell_group(
        &mut self,
        group: &super::group::GroupFace<SinkOf<L>, C, super::GroupOf<L>, Abi>,
        row: Option<DeclaredRow>,
        delta: &Delta<'_>,
        entry: &mut EntryAt,
    ) {
        if !self.tells {
            return;
        }
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            if group.has_ended() || !delta.tells_groups() {
                return;
            }
            let made = entry.get_or_insert_with(|| draft.entry(row, |plan| told_of(plan, delta)));
            if let Some(index) = *made {
                draft.leg(group.at(), index);
            }
            return;
        }
        let _ = (row, entry);
        super::through_group::<L, C, Abi>(group, self.tx, |push| group.tell(push, delta));
    }

    /// Answer the query that came in on `group` with the operation's own message
    /// (`SendTo::answer_group`): a leg of the plan to the group's row, written under the row's send
    /// place once the session's lock is let go of, or now, through the row's send place `tx`
    /// reaches.
    #[cfg(all(feature = "group", feature = "queryable"))]
    pub(super) fn own_group(
        &mut self,
        group: &super::group::GroupFace<SinkOf<L>, C, super::GroupOf<L>, Abi>,
    ) {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            if let Some(index) = draft.entry(None, |_| Some(Told::Own)) {
                draft.leg(group.at(), index);
            }
            return;
        }
        let Some(own) = self.own else {
            return;
        };
        super::through_group::<L, C, Abi>(group, self.tx, |push| own.answer_group(push));
    }

    /// Whether no send through these legs reaches a link, as the hold the caller took says before
    /// any send ([`super::lends_no_link`]): never for a plan, whose legs are written after the
    /// lock, each under its face's own place; always for legs that tell nothing.
    pub(super) fn lends_no_link(&self) -> bool {
        #[cfg(any(feature = "listen", feature = "group", wz_one_lock))]
        if !self.tells {
            return true;
        }
        #[cfg(wz_plans)]
        if self.draft.is_some() {
            return false;
        }
        super::lends_no_link(self.tx)
    }

    /// Mark `row` as the declaration the operation fails whole where a plan's write refuses it
    /// ([`Replays::announce_whole`]). Sends made now find a refusal as they are made, and mark nothing.
    fn fails_whole_at_write(&mut self, row: DeclaredRow) {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            draft.fails_whole(row);
        }
        #[cfg(not(wz_plans))]
        {
            self.whole = Some(row);
        }
    }

    /// The faces still owed changes of the declarations as the operation decides: no message of
    /// its own is sent them before what they are owed (`Self::own`).
    #[cfg(not(wz_plans))]
    pub(super) fn stand_behind(&mut self, faces: super::ToldFaces) {
        self.behind = faces;
    }

    /// The faces the operation's own message was held back from (`Self::own`), which stand behind
    /// nothing from here on: what the operation writes them once they were told what they are owed.
    #[cfg(not(wz_plans))]
    pub(super) fn take_held_own(&mut self) -> super::ToldFaces {
        self.behind = super::ToldFaces::NONE;
        core::mem::take(&mut self.held_own)
    }

    /// The declaration the operation fails whole where a face's link refuses it
    /// (`Self::fails_whole_at_write`).
    #[cfg(not(wz_plans))]
    pub(super) fn whole(&self) -> Option<DeclaredRow> {
        self.whole
    }

    /// Tell the face at `at`, whose link is `wire`, the change `delta` as a message of the
    /// operation's own is sent, waiting for its link's room: what a face its own message was held
    /// back from is written first (`Self::take_held_own`), as the message would have waited.
    #[cfg(not(wz_plans))]
    pub(super) fn tell_waiting(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        delta: &Delta<'_>,
    ) -> OwedSend {
        let ended = core::cell::Cell::new(false);
        let took = super::send_through(wire, self.tx, &|actions: &LinkActions<C, SinkOf<L>>| {
            let took = ControlMsg::Change(delta).send_to(actions);
            ended.set(!took && ended_stream(actions));
            took
        });
        OwedSend {
            took,
            ended: ended.get(),
        }
    }

    /// [`Self::tell`] of a change a face is owed (`Replays::tell_owed`), with whether a refusal
    /// was its link's with its sends ended ([`Self::take_ended`]).
    fn tell_owed_change(
        &mut self,
        at: usize,
        wire: &super::FaceLink<'_, C, L, Abi>,
        row: Option<DeclaredRow>,
        delta: &Delta<'_>,
    ) -> OwedSend {
        let took = self.tell(at, wire, row, delta, &mut None);
        OwedSend {
            took,
            ended: self.take_ended(),
        }
    }

    /// How many declarations a turn of a transfer tells through these legs at most: a plan's room,
    /// less the Final that may end the turn; no bound for sends made now.
    fn turn_room(&self) -> usize {
        #[cfg(wz_plans)]
        if self.draft.is_some() {
            return super::plan::PLAN_ENTRIES - 1;
        }
        usize::MAX
    }

    /// How the sends made through these legs went ([`Written`]).
    fn written(&self) -> Written {
        Written {
            #[cfg(wz_plans)]
            short: self.draft.as_ref().is_some_and(|draft| draft.is_short()),
            #[cfg(not(wz_plans))]
            short: false,
            #[cfg(wz_plans)]
            planned: self.draft.is_some(),
        }
    }

    /// Tell the face at place `at`, whose link is `wire`, the change `delta`, read off the
    /// declaration `row` where it is one: whether it took it, `Some(true)` for a leg of the
    /// plan, whose refusal at its write is answered there; `None` while the face holds no wire, or
    /// the plan has no room for it. `entry` keeps the change's entry in the plan for the next face
    /// it is told to.
    fn tell(
        &mut self,
        at: usize,
        wire: &super::FaceLink<'_, C, L, Abi>,
        row: Option<DeclaredRow>,
        delta: &Delta<'_>,
        entry: &mut EntryAt,
    ) -> Option<bool> {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            if matches!(delta, Delta::Unnamed) {
                return Some(false);
            }
            // A change that tells the links nothing has no message to plan.
            #[cfg(feature = "group")]
            if !delta.tells_links() {
                return Some(true);
            }
            let index =
                (*entry.get_or_insert_with(|| draft.entry(row, |plan| told_of(plan, delta))))?;
            draft.leg(at, index);
            return Some(true);
        }
        let _ = (at, row, entry);
        // A write that finds a stream's writer gone closes its sends, so a refusal is read with
        // them: the first change refused for it, and every one after it.
        let ended = core::cell::Cell::new(false);
        // No change waits for room under a hold: one a link has no room for stays owed
        // (`Replays::tell_owed`).
        let send = TriedSend::new(delta);
        let took = super::send_through(wire, self.tx, &|actions: &LinkActions<C, SinkOf<L>>| {
            let took = send.send_to(actions);
            ended.set(!took && ended_stream(actions));
            took
        });
        self.ended = ended.get();
        send.answer(took?)
    }

    /// Whether the last change sent through these legs, since this was last asked, was refused by
    /// a stream whose sends had ended: its writer gone, which nothing sent over it outlives. A link's
    /// sends that ended stay ended, so of the changes told one face the last says it whichever
    /// first found them ended. Read with the refusal it explains. Such a link is not ended by the
    /// refusal; its receive ends it once it has read what its peer sent before its end. Never for a
    /// plan's legs, whose write reads it (`Session::leg_refused`).
    fn take_ended(&mut self) -> bool {
        core::mem::take(&mut self.ended)
    }
}

/// A change as a plan keeps it ([`Change`]): its texts copied into the plan's text, an entity's
/// key with the shape the tables named it by, so the copy is named on the wire as the tables
/// named the key.
#[cfg(wz_plans)]
pub(super) type Kept = Change<Span, (Span, KeyShape)>;

/// One message of a plan ([`super::plan::Entry`]): a change with its texts copied into the plan,
/// so it borrows nothing of the session's state, or the operation's own message.
#[cfg(wz_plans)]
#[derive(Clone, Copy)]
pub(super) enum Told {
    /// A change, as a link and a group are told it.
    Change(Kept),
    /// The operation's own message, which its caller hands the plan's write and which borrows
    /// nothing of the session's state (a reply's parts, a keep-alive): written as the caller made
    /// it, its link's forms resolved at the write.
    Own,
}

/// A change's texts copied into a plan: `None` where the plan has no room for one.
#[cfg(wz_plans)]
struct Copying<'p>(&'p mut Plan);

#[cfg(wz_plans)]
impl<'t> Texts<&'t str, NamedKey<'t>> for Copying<'_> {
    type Out = Span;
    type OutKey = (Span, KeyShape);

    fn text(&mut self, text: &'t str) -> Option<Span> {
        self.0.copy(text)
    }

    fn rest(&mut self, kept: Span, whole: &'t str, rest: &'t str) -> Option<Span> {
        if whole.ends_with(rest) {
            kept.tail(rest.len())
        } else {
            self.0.copy(rest)
        }
    }

    fn key(&mut self, key: NamedKey<'t>) -> Option<(Span, KeyShape)> {
        Some((self.0.copy(key.text())?, key.shape()))
    }
}

/// A change's texts read back off the plan that copied them.
#[cfg(wz_plans)]
struct Reading<'p>(&'p Plan);

#[cfg(wz_plans)]
impl<'p> Texts<Span, (Span, KeyShape)> for Reading<'p> {
    type Out = &'p str;
    type OutKey = NamedKey<'p>;

    fn text(&mut self, text: Span) -> Option<&'p str> {
        let plan = self.0;
        Some(plan.text(text))
    }

    fn rest(&mut self, _: &'p str, _: Span, rest: Span) -> Option<&'p str> {
        let plan = self.0;
        Some(plan.text(rest))
    }

    /// `None` for a copy the key's shape names no key by.
    fn key(&mut self, (key, shape): (Span, KeyShape)) -> Option<NamedKey<'p>> {
        let plan = self.0;
        shape.name(plan.text(key))
    }
}

/// `delta` as a plan keeps it, its texts copied into `plan`: `None` for a declaration whose key
/// the tables name no more, or where the plan has no room for its texts. It keeps what the change
/// tells the groups beside what it tells the links, so one entry is told to the faces and the
/// groups alike (`Legs::tell_group`).
#[cfg(wz_plans)]
fn told_of(plan: &mut Plan, delta: &Delta<'_>) -> Option<Told> {
    delta.in_form(&mut Copying(plan)).map(Told::Change)
}

#[cfg(wz_plans)]
impl Told {
    /// The change it tells a link and a group, read off `plan`, which copied it: `None` for the
    /// operation's own message, and [`Change::Unnamed`] for a key its copy names no more.
    pub(super) fn delta<'p>(&self, plan: &'p Plan) -> Option<Delta<'p>> {
        match self {
            Self::Change(change) => Some(
                change
                    .in_form(&mut Reading(plan))
                    .unwrap_or(Change::Unnamed),
            ),
            Self::Own => None,
        }
    }

    /// Whether it is a declaration, which a refusal at its write leaves to the face's replay:
    /// a retraction is told as it is made or not at all, and the Final is owed again by its replay.
    pub(super) fn is_declaration(&self) -> bool {
        match self {
            Self::Change(change) => !change.is_retraction() && !matches!(change, Change::Final(_)),
            Self::Own => false,
        }
    }

    /// Its kind as the bits a plan keeps of an entry at index 0 (`Plan::push`): the operation's
    /// own message, or an entry a refusal leaves to the replay, a declaration or a Final, the
    /// Final marked as such too; a retraction is neither.
    pub(super) fn kind_bits(&self) -> u64 {
        match self {
            Self::Own => super::plan::KIND_OWN,
            Self::Change(change) if change.is_retraction() => 0,
            Self::Change(Change::Final(_)) => super::plan::KIND_REPLAYED | super::plan::KIND_FINAL,
            Self::Change(_) => super::plan::KIND_REPLAYED,
        }
    }

    /// Whether it is the Final of a transfer.
    pub(super) fn is_final(&self) -> bool {
        matches!(self, Self::Change(Change::Final(_)))
    }

    /// Write it to the link whose actions are `actions`, its texts read off `plan`, the
    /// operation's own message by `own`: whether the link took it, by the one send of a change
    /// ([`ControlMsg`]'s `send_to`). A retraction and the Final count as taken, as a send of them does
    /// where it is made now.
    pub(super) fn tell_link<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        plan: &Plan,
        actions: &LinkActions<C, D>,
        own: Option<&dyn SendTo<C, D>>,
    ) -> bool {
        match self.delta(plan) {
            Some(delta) => ControlMsg::Change(&delta).send_to(actions),
            None => own.is_none_or(|own| own.send_to(actions)),
        }
    }
}

/// The faces owed changes of the declarations, read in one walk (`Replays::owing_changes`) and
/// place by place (`Replays::owes_changes`), each face first marked owed every change where
/// `owe_every` says so: what a test holds the two reads equal by.
#[cfg(all(test, feature = "std"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    super::Session<L, C, Abi>
{
    pub(crate) fn owing_read_both_ways(&self, owe_every: bool) -> (Vec<usize>, Vec<usize>) {
        let Some(mut live) = self.live() else {
            return (Vec::new(), Vec::new());
        };
        let core = &mut live.0;
        if owe_every {
            super::tables_mut(&mut core.app).owe_every();
        }
        let walked = core.owing_changes().places().collect();
        let each = (0..core.faces.places())
            .filter(|&at| core.owes_changes(at))
            .collect();
        (walked, each)
    }

    /// The places the tables mark as owed (`SessionTables::owes_face`), and how many places the
    /// face table has.
    pub(crate) fn marked_owed(&self) -> (Vec<usize>, usize) {
        let Some(live) = self.live() else {
            return (Vec::new(), 0);
        };
        let core = &live.0;
        let places = core.faces.places();
        let marked = (0..places)
            .filter(|&at| super::tables(&core.app).owes_face(at))
            .collect();
        (marked, places)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::session_tables::Retracting;

    /// An owed answer keeps its Interest's key in the row's one place for it and gives each form
    /// of the key back as it was asked; a key longer than the build composes one is not kept.
    /// Turned red by an arm of `asked` that reads the row's text for another form, or by `of`
    /// keeping no text for a key.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn an_owed_answer_gives_back_the_key_it_was_asked_under() {
        let progress = AnswerProgress {
            from: AnswerAt::FIRST,
            made_from: None,
            met: AnswerMet {
                subscribers: false,
                #[cfg(feature = "queryable")]
                queryables: None,
                #[cfg(feature = "liveliness")]
                tokens: false,
                told: 0,
            },
        };
        let asked = |key| LinkInterest {
            id: 7,
            subscribers: true,
            queryables: false,
            tokens: false,
            aggregate: false,
            key,
            kept: None,
        };
        for key in [LinkKey::Every, LinkKey::Key("demo/**"), LinkKey::PastBound] {
            let owed = OwedAnswer::of(&asked(key), progress).expect("a key within the bound");
            assert_eq!(owed.asked().key, key);
            assert_eq!(owed.asked().id, 7);
        }
        // Past the bound: kept exactly where the build's buffer holds it (the growable backing),
        // and not kept where it refuses it (the fixed one).
        let long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        let held = KeyexprBuf::new().push_str(&long).is_ok();
        let owed = OwedAnswer::of(&asked(LinkKey::Key(&long)), progress);
        assert_eq!(owed.is_some(), held);
        if let Some(owed) = owed {
            assert_eq!(owed.asked().key, LinkKey::Key(long.as_str()));
        }
    }

    /// Each table of entities names the kind its rows are told and retracted as, through the
    /// session's one send of an entity's declaration and retraction, and a table whose rows are
    /// key expressions or Interests names none; a retraction carries the kind and the id, a
    /// liveliness subscriber's is its Interest's Final, and an entity whose row handed no facts is
    /// told to no group. The CONTROL is the subscribers' table, which every build keeps. Turned
    /// red by an arm of `entity_kind` that names another kind or names one for a table of no
    /// entities, and by `retraction_of` dropping the kind or ending no ask of the groups.
    #[test]
    fn each_table_of_entities_is_told_and_retracted_by_its_kind_alone() {
        // No facts: a row whose key no retraction was handed for.
        let none: Option<&Retracting<alloc::string::String>> = None;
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
            super::super::retraction_of(DeclaredTable::Subscribers, 7, none),
            Some(Delta::EntityGone {
                kind: DeclaredKind::Subscriber,
                id: 7,
                names: None,
                ..
            })
        ));
        #[cfg(feature = "group")]
        assert!(matches!(
            super::super::retraction_of(DeclaredTable::Subscribers, 7, none),
            Some(Delta::EntityGone { groups: None, .. })
        ));
        assert!(matches!(
            super::super::retraction_of(DeclaredTable::LivelinessSubscribers, 9, none),
            Some(Delta::InterestEnds { id: 9, .. })
        ));
        // It ends on the links, which it asked, and on the groups, as their tokens' ask.
        #[cfg(feature = "group")]
        assert!(matches!(
            super::super::retraction_of(DeclaredTable::LivelinessSubscribers, 9, none),
            Some(Delta::InterestEnds {
                links: true,
                groups: Some(super::super::group::Asked::Liveliness),
                ..
            })
        ));
        assert!(super::super::retraction_of(DeclaredTable::Keyexprs, 1, none).is_none());
    }

    /// An undeclared entity's retraction names its key from the facts its row handed as it went,
    /// though the declaration that named the key went with the row: the links are told its kind,
    /// its id and the declaration and the rest of the key its retraction names, and a group the
    /// key whole, the form the peers were told it by and the traffic the entity took. The CONTROL
    /// is the kind and the id. Turned red by `retraction_of` dropping the names or the group's
    /// facts, or by `read_row` reading them after the declaration went.
    #[cfg(not(wz_on_use))]
    #[test]
    fn a_retraction_is_told_from_the_facts_its_row_handed_as_it_went() {
        use wz_capi_port::{SubscriberSink, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::{KeyForm, Retraction};

        with_placed_tables(|tables| {
            let declared = tables
                .declare_keyexpr("demo/g")
                .expect("the keyexpr is declared");
            let form = KeyForm {
                prefix: Some(declared.handle),
                own: None,
                retraction: Retraction::AsAnnounced,
            };
            // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
            let sink = unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
            let subscriber = tables
                .declare_subscriber(
                    "demo/g/x",
                    Locality::Remote,
                    form,
                    super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                        WireKey::literal().into_anchor(),
                        sink,
                        false,
                    ),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared");
            assert_eq!(
                tables.undeclare_keyexpr(declared.handle),
                None,
                "the subscriber holds the declaration"
            );
            let undeclared = tables
                .undeclare_subscriber(subscriber.handle)
                .expect("the subscriber stood");
            assert_eq!(
                undeclared.keyexpr.map(|gone| gone.id),
                Some(declared.id),
                "the declaration went with the row"
            );
            let facts = undeclared.retraction.as_ref();
            let gone =
                super::super::retraction_of(DeclaredTable::Subscribers, subscriber.id, facts);
            match gone {
                Some(Delta::EntityGone {
                    kind: DeclaredKind::Subscriber,
                    id,
                    names,
                    ..
                }) => {
                    assert_eq!(id, subscriber.id, "CONTROL: the row's own id");
                    assert_eq!(names, Some((declared.id, "/x")), "the key it names");
                }
                _ => panic!("CONTROL: a subscriber's row is retracted as a subscriber"),
            }
            #[cfg(feature = "group")]
            match gone {
                Some(Delta::EntityGone {
                    groups: Some(group),
                    ..
                }) => {
                    assert_eq!(group.key, "demo/g/x", "the key whole");
                    assert_eq!(
                        (group.wire.mapping, group.wire.suffix),
                        (declared.id, "/x"),
                        "the form the peers were told it by"
                    );
                    assert_eq!(group.origin, Locality::Remote, "the traffic it took");
                }
                _ => panic!("a group is told the subscriber's retraction"),
            }
        });
    }

    /// A write filter's ask made of the groups alone, and the end of one, tell the links nothing,
    /// and a filter's Interest and its end that the links were asked tell them. The CONTROL is
    /// the end the links were asked. Turned red by `Delta::tells_links` answering for a change of
    /// the groups alone, which would send a link an Interest it was never asked, or its Final.
    #[cfg(feature = "group")]
    #[test]
    fn a_change_made_of_the_groups_alone_tells_the_links_nothing() {
        use wz_session_core::session_tables::Plane;

        let ends = |links| Delta::InterestEnds {
            id: 4,
            links,
            groups: Some(super::super::group::Asked::Filter),
        };
        assert!(
            ends(true).tells_links(),
            "CONTROL: an end the links were asked"
        );
        assert!(
            !ends(false).tells_links(),
            "an end the groups alone were asked"
        );
        let asked = Delta::Filter {
            links: None,
            groups: Some(super::super::group::FilterAsk {
                id: 4,
                plane: Plane::Subscribers,
                keyexpr: "demo/f",
                names: (0, Some("demo/f")),
            }),
        };
        assert!(!asked.tells_links(), "an ask of the groups alone");
        assert!(Delta::KeyexprGone(3).tells_links(), "any other change");
    }

    /// A plan keeps what a change tells the groups in the change's one entry, beside what it tells
    /// the links: a write filter's ask of the groups, the end of an Interest the groups were asked
    /// and an entity's retraction, read back off the plan, tell a group what the change told it,
    /// and an ask of the groups alone takes an entry that tells the links nothing. The CONTROL is
    /// the links' part of the filter read back. Turned red by an entry that keeps the links' part
    /// alone (`told_of`, `Told::delta`), which tells a group nothing of a change decided into a
    /// plan.
    #[cfg(all(wz_plans, feature = "group"))]
    #[test]
    fn a_plans_entry_tells_the_groups_what_the_change_told_them() {
        use super::super::group::{Asked, FilterAsk, Gone as GroupGone};
        use super::super::plan::{OnFull, PlanRoom};
        use wz_session_control::Wire;
        use wz_session_core::session_tables::{FilterInterest, InterestKind, Plane};

        let mut place = alloc::boxed::Box::<PlanRoom>::new_uninit();
        // SAFETY: the box's place is aligned for a room, holds none and does not move.
        unsafe { PlanRoom::init_at(core::ptr::NonNull::from(&mut *place).cast(), 1) };
        // SAFETY: written whole above.
        let room = unsafe { place.assume_init() };
        let mut slot = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("CONTROL: a free slot");
        let plan = slot.plan_mut();
        let ask = FilterAsk {
            id: 9,
            plane: Plane::Subscribers,
            keyexpr: "demo/f/x",
            names: (3, Some("/x")),
        };
        let interest = FilterInterest {
            id: 9,
            kind: InterestKind::Subscribers,
            key: "demo/f/x",
            mapping_id: 3,
            aggregate: false,
            suffix: Some("/x"),
        };
        let filter = told_of(
            plan,
            &Delta::Filter {
                links: Some(interest.into()),
                groups: Some(ask),
            },
        )
        .expect("room for the filter");
        let alone = told_of(
            plan,
            &Delta::Filter {
                links: None,
                groups: Some(ask),
            },
        )
        .expect("room for the ask of the groups alone");
        let ends = told_of(
            plan,
            &Delta::InterestEnds {
                id: 9,
                links: false,
                groups: Some(Asked::Filter),
            },
        )
        .expect("an end takes no text");
        let gone = GroupGone {
            origin: Locality::Remote,
            key: "demo/f/x",
            wire: Wire {
                mapping: 3,
                suffix: "/x",
            },
        };
        let retracted = told_of(
            plan,
            &Delta::EntityGone {
                kind: DeclaredKind::Subscriber,
                id: 5,
                names: Some((3, "/x")),
                groups: Some(gone),
                #[cfg(feature = "interest-answer")]
                key: None,
            },
        )
        .expect("room for the retraction");
        let asked_back = |told: Told| match told.delta(plan) {
            Some(Delta::Filter { links, groups }) => (links.map(|links| links.key), groups),
            _ => panic!("a filter's entry reads back as a filter"),
        };
        let (links, groups) = asked_back(filter);
        assert_eq!(links, Some("demo/f/x"), "CONTROL: the links' Interest");
        let groups = groups.expect("the ask of the groups is kept beside it");
        assert_eq!(
            (groups.id, groups.plane, groups.keyexpr, groups.names),
            (9, Plane::Subscribers, "demo/f/x", (3, Some("/x"))),
            "the groups are asked what the declaration asked them"
        );
        let (links, groups) = asked_back(alone);
        assert_eq!(
            links, None,
            "an ask of the groups alone tells the links nothing"
        );
        assert_eq!(groups.map(|ask| ask.id), Some(9), "the groups are asked it");
        match ends.delta(plan) {
            Some(Delta::InterestEnds { id, links, groups }) => {
                assert_eq!((id, links), (9, false), "an end the links were not asked");
                assert_eq!(groups, Some(Asked::Filter), "the groups are told its end");
            }
            _ => panic!("an end reads back as an end"),
        }
        match retracted.delta(plan) {
            Some(Delta::EntityGone {
                names,
                groups: Some(group),
                ..
            }) => {
                assert_eq!(
                    names,
                    Some((3, "/x")),
                    "the key the links' retraction names"
                );
                assert_eq!(
                    (
                        group.origin,
                        group.key,
                        group.wire.mapping,
                        group.wire.suffix
                    ),
                    (gone.origin, gone.key, gone.wire.mapping, gone.wire.suffix),
                    "what the group is told the entity by"
                );
            }
            _ => panic!("a retraction reads back with what the groups are told"),
        }
    }

    /// A destination that refused a change admits none after it, where a refusal excludes, until
    /// its link is gone, and every change before; where a refusal is the refusing destination's
    /// miss alone, it admits every change. The CONTROL is a replay of a face that refused nothing.
    /// Turned red by an exclusion that the end of the link does not clear (`Replay::discard`), or
    /// by an admission that does not read the flag (`Replay::admits_changes`).
    #[test]
    fn a_refusal_excludes_a_destination_until_its_link_is_gone() {
        let mut replay = Replay::idle();
        assert!(replay.admits_changes(), "CONTROL: nothing refused");
        #[cfg(feature = "declaration-refusal-excludes")]
        {
            replay.excluded = true;
            assert!(
                !replay.admits_changes(),
                "the refusing destination left the view"
            );
            replay.discard();
            assert!(replay.admits_changes(), "its return is a join");
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        {
            replay.discard();
            assert!(replay.admits_changes(), "a refusal excludes nothing");
        }
    }

    /// A destination's refusal fails a declaration whole only in a client's session, whose one
    /// link is every destination it has; a peer's and a router's declaration stands at every
    /// other destination, and a declaration no destination refused fails in none. The CONTROL is
    /// the client's refused declaration. Turned red by a refusal that fails a peer's or a router's
    /// declaration (the undo of every destination's refusal) or none of a client's.
    #[test]
    fn a_refusal_fails_a_declaration_whole_in_a_clients_session_alone() {
        assert!(
            fails_whole(true, WhatAmI::Client),
            "CONTROL: a client's one link refused it"
        );
        for whatami in [WhatAmI::Peer, WhatAmI::Router] {
            assert!(
                !fails_whole(true, whatami),
                "{whatami:?}: one destination's refusal is its own"
            );
        }
        for whatami in [WhatAmI::Client, WhatAmI::Peer, WhatAmI::Router] {
            assert!(!fails_whole(false, whatami), "{whatami:?}: nothing refused");
        }
    }

    /// A linked peer and a group member asked the same Interest over the same tables are answered
    /// the same declarations in the same order, each answer ended by its `DeclareFinal`, where the
    /// group is told each entity by its own id (`GroupDeclarations::Entities`). The CONTROL is the
    /// link's answer, which names every subscriber in the order declared. Turned red by either
    /// answer's scan skipping, adding or reordering a row the other hands on, as two bodies of
    /// the scan could.
    #[cfg(all(feature = "group", feature = "interest-answer", not(wz_on_use)))]
    #[test]
    fn a_link_and_a_group_asked_the_same_interest_are_answered_the_same_rows_in_order() {
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use core::cell::RefCell;
        use wz_capi_port::group::GroupDeclarations;
        use wz_capi_port::{SubscriberSink, WireKey};
        use wz_session_core::multicast_reply_sink::{MulticastReplyEnqueue, MulticastReplySink};
        use wz_session_core::owned_send::OwnedSend;
        use wz_session_core::session_tables::KeyForm;

        /// The answers written, one line each.
        #[derive(Default)]
        struct Written(RefCell<Vec<String>>);

        impl MulticastReplyEnqueue for &Written {
            fn enqueue(&self, _send: OwnedSend) {
                self.0.borrow_mut().push("owned".to_string());
            }

            fn enqueue_reply(
                &self,
                reply: MulticastReply<'_>,
            ) -> wz_session_core::multicast_reply_sink::Enqueued {
                self.0.borrow_mut().push(answer_line(reply));
                wz_session_core::multicast_reply_sink::Enqueued::Taken
            }

            fn count_unwritable_reply(&self) {}
        }

        impl MemberReplies for Written {
            fn offer(&self, reply: MulticastReply<'_>) -> wz_session_mcu::group_drive::ReplyOffer {
                self.0.borrow_mut().push(answer_line(reply));
                wz_session_mcu::group_drive::ReplyOffer::Taken
            }
        }

        with_placed_tables(|tables| {
            let mut expected = Vec::new();
            for key in ["demo/a", "other/b", "demo/c"] {
                // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
                let sink =
                    unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
                let declared = tables
                    .declare_subscriber(
                        key,
                        Locality::Remote,
                        KeyForm::default(),
                        super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                            WireKey::literal().into_anchor(),
                            sink,
                            false,
                        ),
                    )
                    .map_err(|refused| refused.why)
                    .expect("the subscriber is declared");
                expected.push(alloc::format!("subscriber {} {key} 5", declared.id));
            }
            expected.push("final 5".to_string());
            let link_written = Written::default();
            let asked = LinkInterest {
                id: 5,
                subscribers: true,
                queryables: false,
                tokens: false,
                aggregate: false,
                key: LinkKey::Every,
                kept: None,
            };
            let _ = answer_link(
                tables,
                &asked,
                AnswerProgress::start(tables),
                FaceLink::UNNAMED,
                &MulticastReplySink::new(
                    &link_written,
                    wz_session_core::policy::DeclareQosExt::Stamped,
                    wz_session_core::policy::ReplyErrKey::default(),
                ),
            );
            let member_written = Written::default();
            let asked = MemberAsk {
                id: 5,
                keyexprs: false,
                subscribers: true,
                queryables: false,
                tokens: false,
                key: None,
            };
            assert!(answer_member(
                tables,
                &asked,
                super::super::group::Answering {
                    row: 0,
                    told: GroupDeclarations::Entities,
                    form: wz_session_core::declare_ext_qos::DeclareForm::of(
                        wz_session_core::policy::DeclareQosExt::Stamped,
                    ),
                },
                &member_written,
            ));
            assert_eq!(
                link_written.0.take(),
                expected,
                "CONTROL: the link's answer"
            );
            assert_eq!(member_written.0.take(), expected, "the group's answer");
        });
    }

    /// A linked peer's answer that stops where its link has no room goes on from where it stopped,
    /// each declaration told once and in order, then the Final, as the answer with room tells
    /// them; an AGGREGATE answer stopped at its Final goes on with the Final alone, its gathered
    /// declaration told once and held as told by the kept row's id once it is. The CONTROL is the
    /// answer with room. Turned red by a send the link refused taken as told
    /// (`LinkAnswer::took`), by an answer that goes on from another row than the one it stopped
    /// at (`answer_interest`'s place), or by an end that tells its gathered declaration again.
    #[cfg(all(feature = "interest-answer", not(wz_on_use)))]
    #[test]
    fn a_link_answer_stopped_for_room_goes_on_where_it_stopped() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};
        use wz_capi_port::{SubscriberSink, WireKey};
        use wz_session_core::response_sink::{DeclareReplySink, ReplySent};
        use wz_session_core::send_wire_error::SendWireError;
        use wz_session_core::session_tables::KeyForm;

        /// A link with room for `room` messages, which writes a line for each it takes.
        #[derive(Default)]
        struct Rationed {
            room: Cell<usize>,
            lines: RefCell<Vec<String>>,
        }

        impl Rationed {
            fn take(&self, line: String) -> ReplySent {
                let Some(left) = self.room.get().checked_sub(1) else {
                    return Err(SendWireError::NoRoom);
                };
                self.room.set(left);
                self.lines.borrow_mut().push(line);
                Ok(())
            }
        }

        impl DeclareReplySink for Rationed {
            #[cfg(feature = "liveliness")]
            fn send_declare_token_reply(
                &self,
                token_id: u64,
                keyexpr: &str,
                interest_id: u64,
            ) -> ReplySent {
                self.take(alloc::format!("token {token_id} {keyexpr} {interest_id}"))
            }

            fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
                self.take(alloc::format!("final {interest_id}"))
            }

            fn send_declare_subscriber_reply(
                &self,
                subscriber_id: u64,
                keyexpr: &str,
                interest_id: u64,
            ) -> ReplySent {
                self.take(alloc::format!(
                    "subscriber {subscriber_id} {keyexpr} {interest_id}"
                ))
            }

            fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
                self.take(alloc::format!("undeclare {subscriber_id}"))
            }
        }

        /// The lines `asked` is answered with over a link with room for `room` messages at each
        /// go, how many times it stopped, and whether the gathered subscribers were told by the
        /// kept row's id in the go that told them.
        fn answered(
            tables: &super::super::CoopTables<wz_capi_port::PortCallbacks>,
            asked: &LinkInterest<'_>,
            room: usize,
        ) -> (Vec<String>, usize, bool) {
            let link = Rationed::default();
            let (mut progress, mut stops, mut told_kept) =
                (AnswerProgress::start(tables), 0, false);
            loop {
                link.room.set(room);
                let before = link.lines.borrow().len();
                let (kept, stopped) =
                    answer_link(tables, asked, progress, FaceLink::UNNAMED, &link);
                let lines = link.lines.borrow();
                told_kept |= kept
                    && lines[before..]
                        .iter()
                        .any(|line| line.starts_with("subscriber 9 "));
                drop(lines);
                let Some(next) = stopped else {
                    return (link.lines.take(), stops, told_kept);
                };
                progress = next;
                stops += 1;
                assert!(stops < 64, "the answer goes on");
            }
        }

        with_placed_tables(|tables| {
            for key in ["demo/a", "other/b", "demo/c"] {
                // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
                let sink =
                    unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
                tables
                    .declare_subscriber(
                        key,
                        wz_session_core::locality::Locality::Remote,
                        KeyForm::default(),
                        super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                            WireKey::literal().into_anchor(),
                            sink,
                            false,
                        ),
                    )
                    .map_err(|refused| refused.why)
                    .expect("the subscriber is declared");
            }
            let plain = LinkInterest {
                id: 5,
                subscribers: true,
                queryables: false,
                tokens: false,
                aggregate: false,
                key: LinkKey::Every,
                kept: None,
            };
            let (whole, stops, _) = answered(tables, &plain, usize::MAX);
            assert_eq!(
                (whole.len(), stops),
                (4, 0),
                "CONTROL: the answer with room: {whole:?}"
            );
            assert_eq!(whole.last().map(String::as_str), Some("final 5"));
            let (rationed, stops, _) = answered(tables, &plain, 1);
            assert_eq!(rationed, whole, "the answer goes on where it stopped");
            assert_eq!(stops, 3, "it stopped at each message past the first");
            let aggregate = LinkInterest {
                aggregate: true,
                key: LinkKey::Key("demo/**"),
                kept: Some(9),
                ..plain
            };
            let (whole, stops, told_kept) = answered(tables, &aggregate, usize::MAX);
            assert_eq!(
                (whole.clone(), stops, told_kept),
                (
                    alloc::vec![
                        String::from("subscriber 9 demo/** 5"),
                        String::from("final 5")
                    ],
                    0,
                    true
                ),
                "CONTROL: the aggregate answer with room"
            );
            let (rationed, stops, told_kept) = answered(tables, &aggregate, 1);
            assert_eq!(
                (rationed, stops, told_kept),
                (whole, 1, true),
                "the aggregate answer stopped at its Final tells the Final alone after"
            );
        });
    }

    /// The line a test writes for an answer's reply: a subscriber's declaration, the Final, or
    /// another kind.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    fn answer_line(reply: MulticastReply<'_>) -> alloc::string::String {
        match reply {
            MulticastReply::Declaration(
                DeclarationReply::Subscriber {
                    interest_id,
                    subscriber_id,
                    keyexpr,
                },
                _,
            ) => alloc::format!("subscriber {subscriber_id} {keyexpr} {interest_id}"),
            MulticastReply::Declaration(DeclarationReply::Final { interest_id }, _) => {
                alloc::format!("final {interest_id}")
            }
            _ => alloc::string::String::from("other"),
        }
    }

    /// A member's answer the group refuses a reply of stops at that reply with no `DeclareFinal`,
    /// and the ask kept from it (`MemberAsk::owed`), its key copied, is answered again whole, the
    /// Final last and once. The CONTROL is the same ask answered whole at once. Turned red by an
    /// answer that writes past a refusal or sends its Final after one (`MemberAnswer::reply`), an
    /// answer that says it was whole when refused (`answer_member`), or a kept ask that asks
    /// another key or other kinds (`OwedAsk::ask`).
    #[cfg(all(feature = "group", not(wz_on_use)))]
    #[test]
    fn a_member_answer_stops_at_a_refusal_and_its_kept_ask_is_answered_whole() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};
        use wz_capi_port::group::GroupDeclarations;
        use wz_capi_port::{SubscriberSink, WireKey};
        use wz_session_core::session_tables::KeyForm;
        use wz_session_mcu::group_drive::ReplyOffer;

        /// What the group takes, one line each, refusing each reply once it holds `room`.
        struct Offered {
            lines: RefCell<Vec<String>>,
            room: Cell<usize>,
        }

        impl MemberReplies for Offered {
            fn offer(&self, reply: MulticastReply<'_>) -> ReplyOffer {
                if self.lines.borrow().len() >= self.room.get() {
                    return ReplyOffer::Refused;
                }
                self.lines.borrow_mut().push(answer_line(reply));
                ReplyOffer::Taken
            }
        }

        with_placed_tables(|tables| {
            let mut expected = Vec::new();
            for key in ["demo/a", "other/b", "demo/c"] {
                // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
                let sink =
                    unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
                let declared = tables
                    .declare_subscriber(
                        key,
                        Locality::Remote,
                        KeyForm::default(),
                        super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                            WireKey::literal().into_anchor(),
                            sink,
                            false,
                        ),
                    )
                    .map_err(|refused| refused.why)
                    .expect("the subscriber is declared");
                if key.starts_with("demo/") {
                    expected.push(alloc::format!("subscriber {} {key} 7", declared.id));
                }
            }
            expected.push(String::from("final 7"));
            let answering = super::super::group::Answering {
                row: 0,
                told: GroupDeclarations::Entities,
                form: wz_session_core::declare_ext_qos::DeclareForm::of(
                    wz_session_core::policy::DeclareQosExt::Stamped,
                ),
            };
            let key = String::from("demo/*");
            let asked = MemberAsk {
                id: 7,
                keyexprs: false,
                subscribers: true,
                queryables: false,
                tokens: false,
                key: Some(&key),
            };
            let whole = Offered {
                lines: RefCell::new(Vec::new()),
                room: Cell::new(usize::MAX),
            };
            assert!(answer_member(tables, &asked, answering, &whole));
            assert_eq!(whole.lines.take(), expected, "CONTROL: the whole answer");

            let refusing = Offered {
                lines: RefCell::new(Vec::new()),
                room: Cell::new(1),
            };
            assert!(!answer_member(tables, &asked, answering, &refusing));
            assert_eq!(
                refusing.lines.take(),
                expected[..1],
                "the answer stops at the refused reply, with no Final"
            );
            let owed = asked.owed().expect("the ask's key is kept");
            drop(key);
            refusing.room.set(usize::MAX);
            assert!(answer_member(tables, &owed.ask(), answering, &refusing));
            assert_eq!(
                refusing.lines.take(),
                expected,
                "the kept ask is answered whole, its Final last and once"
            );
        });
    }

    /// An ask is kept with its key copied into a buffer of the build's longest key: a key that
    /// fits it is kept as asked, and one the buffer refuses (past the bound of a build without a
    /// heap, whose buffer is bounded; a heap's buffer refuses none) is not kept at all. The
    /// CONTROL is the buffer's own verdict on the long key. Turned red by a kept ask that keeps
    /// another key or a cut one (`MemberAsk::owed`).
    #[cfg(feature = "group")]
    #[test]
    fn an_ask_is_kept_with_its_key_or_not_at_all() {
        let ask = |key| MemberAsk {
            id: 3,
            keyexprs: true,
            subscribers: false,
            queryables: true,
            tokens: false,
            key,
        };
        let every = ask(None).owed().expect("an ask of every key is kept");
        let kept = every.ask();
        assert_eq!((kept.id, kept.keyexprs, kept.queryables), (3, true, true));
        assert!(!kept.subscribers && !kept.tokens && kept.key.is_none());
        let fits = ask(Some("demo/**")).owed().expect("a short key is kept");
        assert_eq!(fits.ask().key, Some("demo/**"));
        let long =
            alloc::string::String::from("k").repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        let past = ask(Some(&long)).owed();
        if KeyexprBuf::new().push_str(&long).is_err() {
            assert!(
                past.is_none(),
                "a key past the bounded buffer is not kept cut"
            );
        } else {
            assert_eq!(
                past.expect("a growable buffer keeps every key").ask().key,
                Some(long.as_str())
            );
        }
    }

    /// The bytes of the rows a session's tables' description lays out.
    #[cfg(not(wz_on_use))]
    const ONE_TABLE_BYTES: usize = match wz_session_core::bounded::laid_out_bytes(
        super::super::CoopTables::<wz_capi_port::PortCallbacks>::places(0).seq_lines(),
    ) {
        Ok(bytes) => bytes,
        Err(refused) => panic!("{}", refused.reason()),
    };

    /// The writes of a region's open over a `OneTables`, folded from its tables' description.
    #[cfg(not(wz_on_use))]
    const ONE_TABLE_LAID: [wz_session_core::bounded::LaidLine; OneTables::LINES.seq_lines().len()] =
        match wz_session_core::bounded::laid_out(OneTables::LINES.seq_lines()) {
            Ok(laid) => laid,
            Err(refused) => panic!("{}", refused.reason()),
        };

    /// A session's tables of the region policy, their rows and their key arena, laid out as a
    /// region of the build's shape lays them out: tables made rowless hold no row to declare in.
    #[cfg(not(wz_on_use))]
    struct OneTables {
        tables: super::super::CoopTables<wz_capi_port::PortCallbacks>,
        rows: wz_session_core::bounded::LaidRows<ONE_TABLE_BYTES>,
        keys: wz_session_core::key_arena::KeyArena<4096>,
    }

    #[cfg(not(wz_on_use))]
    impl OneTables {
        /// The lines of its tables' description.
        const LINES: wz_session_core::bounded::RegionLines<
            { wz_session_core::session_tables::SESSION_TABLE_LINES },
        > = super::super::CoopTables::<wz_capi_port::PortCallbacks>::places(core::mem::offset_of!(
            OneTables, tables
        ));
    }

    /// Run `test` on tables of a zeroed `OneTables`, lent their rows and the key arena there as a
    /// region's set lends them, dropped in place and given back after.
    #[cfg(not(wz_on_use))]
    fn with_placed_tables(
        test: impl FnOnce(&mut super::super::CoopTables<wz_capi_port::PortCallbacks>),
    ) {
        use alloc::alloc::{alloc_zeroed, dealloc, Layout};
        use core::ptr::{addr_of_mut, NonNull};

        let layout = Layout::new::<OneTables>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { alloc_zeroed(layout) };
        assert!(!block.is_null(), "the test allocator answers");
        let at = block.cast::<OneTables>();
        // SAFETY: the zeroed block is a `OneTables`, each field of which is empty at zero bytes;
        // the key arena is reached by this one reference, made before any key exists and not used
        // after `space`, and stays in the block until it is given back below.
        let keys = unsafe {
            (*addr_of_mut!((*at).keys))
                .space(wz_session_core::limits::SessionLimits::defaults().max_keyexpr_bytes_held())
        };
        // SAFETY: the tables of the zeroed block, which hold nothing, lent the rows field of the
        // block, apart from them, of zero bytes and aligned as a `LaidRows`; the block stays until
        // the tables are dropped below, and every pointer is the block's, made of no reference.
        unsafe {
            wz_session_core::bounded::write_laid_out(
                NonNull::new_unchecked(block),
                &ONE_TABLE_LAID,
                wz_session_core::bounded::LaidRows::first(NonNull::new_unchecked(addr_of_mut!(
                    (*at).rows
                ))),
            );
        }
        // SAFETY: the tables field alone; the rows and the key arena are reached only through the
        // tables from here on.
        let tables = unsafe { &mut *addr_of_mut!((*at).tables) };
        tables.keep_keys_in(wz_session_core::key_arena::LentKeys::from(keys));
        test(tables);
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
                    super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                        WireKey::literal().into_anchor(),
                        sink,
                        false,
                    ),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared");
            let row = DeclaredRow::of(declared.handle);
            match declared_value(tables, row, None) {
                Some(Delta::Entity {
                    kind: DeclaredKind::Subscriber,
                    id,
                    complete: false,
                    ..
                }) => assert_eq!(id, declared.id, "the row's own id is told"),
                _ => panic!("CONTROL: a subscriber's row is read as a subscriber's declaration"),
            }
            let elsewhere = DeclaredRow {
                table: DeclaredTable::Keyexprs,
                row: row.row,
            };
            assert!(
                declared_value(tables, elsewhere, None).is_none(),
                "a handle named as another table's row reads that table, which holds none"
            );
            let undeclared = tables.undeclare_subscriber(declared.handle);
            assert!(undeclared.is_some(), "the subscriber stood");
            drop(undeclared);
            assert!(
                declared_value(tables, row, None).is_none(),
                "a row the tables hold no more names no declaration"
            );
        });
    }

    /// A change meets a face as its replay stands: a declaration made behind the cursor is told now
    /// and one ahead of it in its turn, a retraction of what was told is told and of what was not
    /// is not; a declaration the link did not take puts the cursor back to its place; and a face
    /// whose link the change's links do not admit is told nothing. In a build that reaches no pace
    /// the lap owed holds every change back until it ran, and nothing moves back. Turned red by
    /// `Replay::meets` reading the cursor the wrong way or telling a face its links do not admit,
    /// or by `Replay::answered` leaving the cursor past a declaration not taken.
    #[test]
    fn a_change_meets_a_face_as_its_replay_stands_and_a_refusal_puts_it_back() {
        let link = FaceLink::UNNAMED;
        let any = RowLinks::ANY;
        let made = |at| {
            Place::Made(
                at,
                DeclaredRow {
                    table: DeclaredTable::Keyexprs,
                    row: core::num::NonZeroU32::MIN,
                },
            )
        };
        let mut replay = Replay::idle();
        replay.start(4, 0);
        if !ReplayPacing::REACHABLE {
            assert!(!replay.meets(made(0), link, any), "the lap owed tells it");
            assert!(!replay.emits_now(0, link, any));
            replay.lap_owed = false;
            assert!(replay.meets(made(0), link, any), "once the lap ran");
            assert!(!replay.answered(made(0), Some(false), true));
            return;
        }
        // The first two places told: the cursor stands at 2 of 4.
        assert_eq!(replay.cursor.turn(2), 0..2);
        assert!(
            replay.emits_now(1, link, any),
            "a place behind the cursor is told"
        );
        assert!(
            !replay.emits_now(2, link, any),
            "the cursor's own place is its turn's"
        );
        assert!(
            replay.meets(made(1), link, any),
            "made behind the cursor: told now"
        );
        assert_eq!(replay.cursor.next(), 3, "and the cursor moves over it");
        assert!(
            !replay.meets(made(4), link, any),
            "made ahead: told in its turn"
        );
        assert!(
            replay.meets(Place::Gone(0), link, any),
            "what was told is retracted"
        );
        assert!(
            !replay.meets(Place::Gone(3), link, any),
            "what was not is not"
        );
        assert_eq!(replay.cursor.next(), 2);
        let refuses_whole = false;
        let _ = replay.answered(made(1), Some(false), refuses_whole);
        assert_eq!(
            replay.cursor.next(),
            1,
            "a refused declaration is told again"
        );
        let _ = replay.answered(made(0), None, refuses_whole);
        assert_eq!(replay.cursor.next(), 0, "and one with no room");
        let _ = replay.answered(made(2), Some(true), refuses_whole);
        assert_eq!(replay.cursor.next(), 0, "a taken one moves nothing back");
        #[cfg(feature = "link-sets")]
        {
            let elsewhere = RowLinks::of(
                wz_session_core::link_restriction::LinkRestriction::of_mask(1)
                    .expect("a mask of the dial's slot"),
            );
            assert!(
                !replay.emits_now(0, link, elsewhere),
                "links that do not admit it"
            );
        }
    }

    /// A turn's walk hands out each declaration of its places in the replay's order, then its end,
    /// and stops at the first change its link does not take: at the refused one with a refusal, at
    /// one with no room or wire without, and at its first place where nothing could be told. The
    /// CONTROL is the walk whose every change is taken, which hands out the end and then nothing.
    /// Turned red by a walk that skips a declaration, hands one out twice, moves past a change the
    /// link did not take, or stops at another place than the one it was refused at.
    #[cfg(all(wz_plans, not(wz_on_use)))]
    #[test]
    fn a_turns_walk_stops_at_the_first_change_its_link_does_not_take() {
        use wz_capi_port::{SubscriberSink, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::KeyForm;

        with_placed_tables(|tables| {
            let mut ids = [Default::default(); 2];
            for (key, id) in ["demo/a", "demo/b"].into_iter().zip(&mut ids) {
                // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
                let sink =
                    unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
                *id = tables
                    .declare_subscriber(
                        key,
                        Locality::Any,
                        KeyForm::default(),
                        super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                            WireKey::literal().into_anchor(),
                            sink,
                            false,
                        ),
                    )
                    .map_err(|refused| refused.why)
                    .expect("the subscriber is declared")
                    .id;
            }
            let walk = |start: usize| {
                TransferWalk::new(
                    tables,
                    FaceLink::UNNAMED,
                    #[cfg(feature = "liveliness")]
                    true,
                    start..usize::MAX,
                    Some(Delta::Final(7)),
                )
            };
            let entity = |change: Option<(Option<DeclaredRow>, Delta<'_>)>| match change {
                Some((Some(_), Delta::Entity { id, .. })) => id,
                _ => panic!("a declaration of the tables is handed out with its row"),
            };

            let mut taken = walk(0);
            assert_eq!(entity(taken.next()), ids[0]);
            assert!(taken.answer(Some(true), false).is_none());
            assert_eq!(entity(taken.next()), ids[1]);
            assert!(taken.answer(Some(true), false).is_none());
            assert!(
                matches!(taken.next(), Some((None, Delta::Final(7)))),
                "CONTROL: the end follows the last declaration"
            );
            assert!(taken.answer(Some(true), false).is_none());
            assert!(taken.next().is_none(), "CONTROL: nothing after the end");
            let done = taken.done();
            assert!(done.told && done.stopped.is_none());

            let mut refused = walk(0);
            assert_eq!(entity(refused.next()), ids[0]);
            assert!(refused.answer(Some(true), false).is_none());
            assert_eq!(entity(refused.next()), ids[1]);
            let done = refused
                .answer(Some(false), false)
                .expect("a refusal stops the walk");
            let stopped = done.stopped.expect("stopped short");
            assert!(done.told, "the first declaration was taken");
            assert_eq!(stopped.at, 1, "at the refused declaration's place");
            assert!(stopped.refused && !stopped.ended);

            let mut ended = walk(0);
            assert_eq!(entity(ended.next()), ids[0]);
            let done = ended
                .answer(Some(false), true)
                .expect("a refusal of a link whose sends ended stops the walk");
            let stopped = done.stopped.expect("stopped short");
            assert!(
                stopped.refused && stopped.ended,
                "refused by a link whose sends ended"
            );

            let mut roomless = walk(1);
            assert_eq!(
                entity(roomless.next()),
                ids[1],
                "a walk begins at its first place"
            );
            let done = roomless.answer(None, true).expect("no room stops the walk");
            let stopped = done.stopped.expect("stopped short");
            assert!(!done.told);
            assert_eq!(stopped.at, 1);
            assert!(!stopped.refused, "with no refusal");
            assert!(
                !stopped.ended,
                "an ended note read with no refusal explains none"
            );

            let unlinked = walk(1).unlinked();
            let stopped = unlinked.stopped.expect("a walk with no link stops at once");
            assert_eq!(stopped.at, 1, "at its first place");
            assert!(!unlinked.told && !stopped.refused && !stopped.ended);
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
                    super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                        WireKey::literal().into_anchor(),
                        sink,
                        false,
                    ),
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
                    super::super::LivelinessRow::<wz_capi_port::PortCallbacks>::new(
                        WireKey::literal().into_anchor(),
                        sink,
                    ),
                )
                .map_err(|refused| refused.why)
                .expect("the liveliness subscriber is declared");
            let bits = DeclaredRow::of(live.handle).row;
            for table in [
                DeclaredTable::LivelinessSubscribers,
                DeclaredTable::Subscribers,
            ] {
                match declared_value(tables, DeclaredRow { table, row: bits }, None) {
                    Some(Delta::Ask { id, history, .. }) => {
                        assert_eq!(id, live.id, "the row's own id is told");
                        assert!(history, "with the history it asked for");
                    }
                    _ => panic!("a liveliness subscriber's row is told as its Interest"),
                }
            }
            // The transfer reads the row at each place off its table's slots in [`ORDER`]
            // (`transfer_rows`).
            let slots = tables.slots_of(lap_of(DeclaredTable::LivelinessSubscribers));
            assert_eq!(
                slots.nth_live(0),
                Some(DeclaredRow::of(subscriber.handle).row),
                "CONTROL: the subscriber holds the first place"
            );
            assert_eq!(
                slots.nth_live(1),
                Some(bits),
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

    /// A turn refused by a link whose sends had ended under it gives the replay up and keeps the
    /// link, paced or not, retrying or not: nothing more is owed over it, and its receive ends it
    /// once it has read what its peer sent. The CONTROL is the same turn refused by a link that
    /// still writes, which a session that is not paced answers by ending the link. Turned red by
    /// `Replay::end_turn` answering an ended link's refusal as the pace answers a refusal.
    #[test]
    fn a_turn_refused_by_a_link_whose_sends_ended_keeps_the_link() {
        let refused_at_start = |turn: &Turn, ended: bool| Transferred {
            told: false,
            stopped: Some(Stopped {
                at: turn.places.start,
                refused: true,
                ended,
            }),
        };
        for pace in [None, pace_answering(0, 0), pace_answering(3, 50)] {
            let mut replay = Replay::idle();
            replay.begin(5, 100);
            let turn = replay.plan(100, pace, usize::MAX).expect("a turn is due");
            let done = refused_at_start(&turn, true);
            assert_eq!(
                replay.end_turn(turn, done, Written::default(), 100, pace),
                TurnEnd::Kept,
                "the link is left to its receive"
            );
            assert!(replay.finished(), "nothing more is owed over it");
            assert_eq!(replay.next_turn_ms(), None, "and no turn is due");
        }
        let mut replay = Replay::idle();
        replay.begin(5, 100);
        let turn = replay
            .plan(100, None, usize::MAX)
            .expect("CONTROL: a turn is due");
        let done = refused_at_start(&turn, false);
        assert_eq!(
            replay.end_turn(turn, done, Written::default(), 100, None),
            TurnEnd::EndsLink,
            "CONTROL: a refusal of a link that writes ends it"
        );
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

    /// What a turn did when the link took every change it was sent.
    #[cfg(wz_initial_final)]
    const TAKEN: Transferred = Transferred {
        told: true,
        stopped: None,
    };

    /// What a turn did when its first change was not taken: `refused` by the link, or with no wire
    /// to go through.
    #[cfg(wz_initial_final)]
    fn stopped_at_once(refused: bool) -> Transferred {
        Transferred {
            told: false,
            stopped: Some(Stopped {
                at: 0,
                refused,
                ended: false,
            }),
        }
    }

    /// Whether the next turn of `replay` at `now_ms` would send the Final of the initial interest,
    /// which planning the turn takes.
    #[cfg(wz_initial_final)]
    fn takes_final(replay: &mut Replay, now_ms: u64, pacing: Option<ReplayPacing>) -> bool {
        replay
            .plan(now_ms, pacing, usize::MAX)
            .and_then(|turn| turn.end)
            .is_some_and(|end| matches!(end, Delta::Final(INITIAL_INTEREST_ID)))
    }

    /// A lap of a build that reaches no pace marks the destination synced as it is planned, so
    /// what is declared after it is told as it is made; under a pace a turn is planned only at its
    /// time, a burst of places from the cursor. The CONTROL is an idle replay, which owes no turn.
    /// Turned red by a plan that leaves the lap owed (a later declaration is then told to no one),
    /// or that plans a turn before its time.
    #[test]
    fn a_turn_is_planned_at_its_time_and_a_lap_marks_the_destination_synced() {
        let mut replay = Replay::idle();
        if !ReplayPacing::REACHABLE {
            replay.lap_owed = true;
            let turn = replay
                .plan(0, None, usize::MAX)
                .expect("a lap is planned when it is asked");
            assert_eq!(turn.places, 0..usize::MAX, "a lap names no length");
            assert!(
                !replay.lap_owed,
                "the destination is synced from its lap on"
            );
            return;
        }
        let pace = ReplayPacing::new(2, 10);
        assert!(
            replay.plan(0, pace, usize::MAX).is_none(),
            "CONTROL: an idle replay owes no turn"
        );
        replay.begin(5, 100);
        assert!(
            replay.plan(99, pace, usize::MAX).is_none(),
            "not before its time"
        );
        let turn = replay
            .plan(100, pace, usize::MAX)
            .expect("the first turn is due at once");
        assert_eq!(turn.places, 0..2, "a burst of places from the cursor");
        assert!(turn.end.is_none(), "three declarations are still owed");
    }

    /// A turn whose places a plan's room holds fewer of than the pace's burst tells what fits and
    /// goes on at once, as does one whose sends found the plan with no room left, resuming at the
    /// place that found none; a turn a link refused waits as the pace answers a refusal. The
    /// CONTROL is a turn of the whole burst, which waits the interval. Turned red by a plan that
    /// tells past its room (`Replay::plan`), or by a turn cut short that waits the interval
    /// (`Replay::end_turn`).
    #[test]
    fn a_turn_cut_short_by_a_plans_room_goes_on_at_once() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 50);
        let taken = Transferred {
            told: true,
            stopped: None,
        };
        let mut replay = Replay::idle();
        replay.begin(9, 100);
        let turn = replay
            .plan(100, pace, usize::MAX)
            .expect("CONTROL: the first turn is due at once");
        assert_eq!(turn.places, 0..2, "CONTROL: the whole burst");
        let end = replay.end_turn(turn, taken, Written::default(), 100, pace);
        assert_eq!(end, TurnEnd::Kept);
        assert_eq!(replay.next_turn_ms(), Some(110), "CONTROL: the interval");
        let turn = replay.plan(110, pace, 1).expect("the next turn is due");
        assert_eq!(turn.places, 2..3, "what the plan has room for");
        let end = replay.end_turn(turn, taken, Written::default(), 110, pace);
        assert_eq!(end, TurnEnd::Kept);
        assert_eq!(
            replay.next_turn_ms(),
            Some(110),
            "the rest of the burst at once"
        );
        let turn = replay
            .plan(110, pace, usize::MAX)
            .expect("the rest of the burst is due");
        assert_eq!(turn.places, 3..5);
        let short = Written {
            short: true,
            #[cfg(wz_plans)]
            planned: false,
        };
        let full = Transferred {
            told: true,
            stopped: Some(Stopped {
                at: 4,
                refused: false,
                ended: false,
            }),
        };
        assert_eq!(replay.end_turn(turn, full, short, 110, pace), TurnEnd::Kept);
        assert_eq!(
            replay.next_turn_ms(),
            Some(110),
            "a plan found full goes on at once"
        );
        let turn = replay
            .plan(110, pace, 1)
            .expect("the place it stopped at is due");
        assert_eq!(turn.places, 4..5, "resumed where the plan had no room");
        let refused = Transferred {
            told: false,
            stopped: Some(Stopped {
                at: 4,
                refused: true,
                ended: false,
            }),
        };
        let end = replay.end_turn(turn, refused, Written::default(), 110, pace);
        assert_eq!(end, TurnEnd::Kept);
        assert_eq!(
            replay.next_turn_ms(),
            Some(113),
            "the retry wait of a refusal, not at once"
        );
    }

    /// The Final of the initial interest is the end of the turn that finishes the replay and of no
    /// other: not while a declaration is still owed, once when none is, and not again by a replay
    /// begun anew over the same link. Turned red by a Final taken before the last turn, or twice.
    #[cfg(wz_initial_final)]
    #[test]
    fn the_initial_final_is_taken_once_by_the_turn_that_finishes_the_replay() {
        let pace = ReplayPacing::new(2, 10);
        let mut replay = Replay::idle();
        replay.owe_initial_final(true);
        replay.begin(3, 0);
        // A build that reaches no pace tells the whole sequence in the lap its link comes up with.
        if ReplayPacing::REACHABLE {
            let turn = replay
                .plan(0, pace, usize::MAX)
                .expect("the first turn is due at once");
            assert_eq!(turn.places, 0..2);
            assert!(turn.end.is_none(), "one declaration is still owed");
            assert_eq!(
                replay.end_turn(turn, TAKEN, Written::default(), 0, pace),
                TurnEnd::Kept
            );
        }
        let turn = replay
            .plan(10, pace, usize::MAX)
            .expect("the last turn is due");
        assert!(
            matches!(turn.end, Some(Delta::Final(INITIAL_INTEREST_ID))),
            "the turn that tells the last declaration takes it"
        );
        assert_eq!(
            replay.end_turn(turn, TAKEN, Written::default(), 10, pace),
            TurnEnd::Kept
        );
        assert!(!takes_final(&mut replay, 20, pace), "and only once");
        replay.begin(0, 20);
        assert!(
            !takes_final(&mut replay, 20, pace),
            "a redeclaration over the same link owes no second Final"
        );
    }

    /// A turn that ends the link drops the owed Final, as a link that goes does: the next link is
    /// owed its own, from its own coming up; a turn that found no wire keeps it owed. The CONTROL
    /// is a link that comes up owing none, which is sent none, beside one that owes it. Turned red
    /// by a Final sent over a link whose replay was given up on, carried to the next link, or lost
    /// with a turn that could not send it.
    #[cfg(wz_initial_final)]
    #[test]
    fn a_link_that_ends_drops_the_owed_initial_final() {
        let mut replay = Replay::idle();
        replay.owe_initial_final(true);
        replay.begin(1, 0);
        let turn = replay
            .plan(0, None, usize::MAX)
            .expect("the lap is due at once");
        assert!(
            turn.end.is_some(),
            "the lap that tells everything ends with it"
        );
        assert_eq!(
            replay.end_turn(turn, stopped_at_once(true), Written::default(), 0, None),
            TurnEnd::EndsLink
        );
        assert!(!takes_final(&mut replay, 0, None), "given up with the link");

        replay.owe_initial_final(true);
        replay.begin(1, 0);
        let turn = replay
            .plan(0, None, usize::MAX)
            .expect("the lap is due at once");
        assert_eq!(
            replay.end_turn(turn, stopped_at_once(false), Written::default(), 0, None),
            TurnEnd::Kept
        );
        assert!(
            takes_final(&mut replay, 0, None),
            "a turn with no wire to go through leaves it owed"
        );

        replay.owe_initial_final(true);
        replay.discard();
        assert!(!takes_final(&mut replay, 0, None), "gone with the link");

        replay.owe_initial_final(false);
        replay.begin(0, 0);
        assert!(!takes_final(&mut replay, 0, None), "none was owed");
        replay.owe_initial_final(true);
        assert!(takes_final(&mut replay, 0, None), "one was owed");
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
