// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declarations a link owes its peer, told in turns at the session's pace (the
//! `declaration-sync-pacing` policy).
//!
//! A link that has just come up has a peer that holds none of what the session declared, so the
//! session declares it again, under the ids it was declared with. What each face's peer holds is
//! kept beside the rows (`wz_session_core::session_tables::told`), and the one writer of what a
//! face is owed (`Replays::tell_owed`) tells the face the difference, in the tables' order: so a
//! replay is that writer begun from a face told nothing, and keeps its pace alone. It is under way
//! from the link's coming up until the writer finds the face owed nothing, and a declaration or a
//! retraction made meanwhile is told, or not, in its turns, as the tables stand at each.
//!
//! Without the `declaration-sync-pacing` policy the replay is one turn of the whole sequence, as
//! zenoh-pico's client reopens (`vendor/zenoh-pico/src/net/session.c` @
//! `_z_fut_fn_result_t _z_client_reopen_task_fn(void *ztc_arg, _z_executor_t *executor) {`). With
//! it a turn is a burst of declarations and the next turn is an interval away, which the read's
//! idle wait is shortened to.
//!
//! A build whose domain of the policy leaves `on` out (`ReplayPacing::REACHABLE`) reaches no
//! pace, so its replay is one turn when the link comes up, and what the link had no room for goes
//! on as it has room.
//!
//! What a datagram link lost alone (`lost_alone`) its peer is told again on that link, paced or
//! not: the link stands, and the turn that tells it is due as long after the loss as the replay
//! has told nothing.
//!
//! A refused send is answered by the replay's pace. Without one, it ends the link, as zenoh-pico's
//! reopen task clears a transport it could not send a declaration over and opens again
//! (`vendor/zenoh-pico/src/net/session.c` @ `_z_transport_clear(&s->_tp);`): this engine builds
//! every frame on the heap, so a send is refused only when the link is gone or the declaration
//! cannot be made at all, and neither is a thing a later try on the same link outlives. A paced
//! replay answers a refused turn as its pace says (`ReplayPacing::after_refusal`), as the tokio
//! host does: it tries what the link refused again after the pace's own retry wait, or,
//! with no retry wait or after the no-progress bound, gives the replay up and the link with it
//! ([`TurnEnd::EndsLink`]). A send refused by a stream whose sends had ended, its writer gone, gives
//! the replay up and leaves the link to its receive, paced or not: the receive ends it once it has
//! read what its peer sent before its end, which an end asked of the link would lose, as a client
//! that closes right after its put leaves its put behind it.
//!
//! The replay a link comes up with ends, when the session and the remote meet as the peer hat's
//! two north-bound peers, or wherever the session pushes to any remote (`initial-push-remote`), and
//! the session's rule says so (`CoopConfig::initial_final`), with the `DeclareFinal` of the initial interest: upstream's peer sends it to a new face right after
//! it has propagated what it holds to it
//! (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`), and a zenoh peer's
//! open waits for it. It goes out once, after the last owed declaration and in that declaration's
//! turn, as upstream sends it in the same call; where the session's
//! `declaration-sync-final-in-burst` counts it in a burst that turn spent, the next turn sends it
//! alone (`Replay::end_waits_a_turn`). A replay given up on sends none. The Final
//! answers the Interest the peer hat acts as if the new face had sent, and a build that listens
//! sends it whether or not it answers its peers' Interests (`interest-answer`), as zenoh-pico's
//! peer ends its push to a new peer with it (`vendor/zenoh-pico/src/session/interest.c` @
//! `_Z_RETURN_IF_ERR(_z_interest_send_declare_final(zn, 0, peer));`): a build that does neither,
//! a client that only dials, owes no face the Final, whatever its config says. The Final says that the
//! peer was told all the session holds, so a client it is sent is told every subscriber, and not only
//! those its Interests ask for (`told_as_asked`). Under zenoh-pico's
//! rule the session's first transport, to which zenoh-pico pushes nothing, is owed none
//! (`InitialFinal::BESIDE_THE_FIRST_TRANSPORT`).

#[cfg(not(wz_told_at_once))]
use core::hint::cold_path;
#[cfg(any(feature = "interest-answer", wz_replies_paced))]
use core::num::NonZeroU16;

use wz_capi_port::EngineCallbacks;

#[cfg(feature = "group")]
use super::link_sets;
use super::CoopLinks;
use super::LinkActions;
use super::{DynSink, SinkOf};
#[cfg(any(
    all(
        feature = "declaration-refusal-excludes",
        any(feature = "query", wz_plans)
    ),
    not(wz_told_at_once)
))]
use wz_runtime_coop::faces::LinkWire;
use wz_runtime_coop::faces::{FacePlaces, PeerLink};
use wz_runtime_coop::ClockSource;
#[cfg(not(wz_told_at_once))]
use wz_session_control::owed::{OwedWalk, WriteEnd};
#[cfg(all(wz_plans, feature = "group"))]
use wz_session_control::Texts;
use wz_session_control::{owed::Wrote, Change};
#[cfg(feature = "group")]
use wz_session_core::declare_form::GroupDeclaration;
#[cfg(wz_initial_final)]
use wz_session_core::extbound::{
    declaration_interest, DeclarationCause, DeclaredFace, INITIAL_INTEREST_ID,
};
#[cfg(feature = "group")]
use wz_session_core::interest_build::InterestKinds;
#[cfg(feature = "group")]
use wz_session_core::lent_control::LentDeclaration;
#[cfg(not(wz_told_at_once))]
use wz_session_core::link_life::LinkPhase;
#[cfg(feature = "interest-answer")]
use wz_session_core::link_restriction::FaceLink;
#[cfg(any(feature = "interest-answer", feature = "group"))]
use wz_session_core::link_restriction::RowLinks;
#[cfg(feature = "group")]
use wz_session_core::locality::Locality;
#[cfg(feature = "group")]
use wz_session_core::multicast_reply_sink::MulticastReply;
#[cfg(all(wz_plans, feature = "group"))]
use wz_session_core::named_key::KeyShape;
use wz_session_core::named_key::NamedKey;
use wz_session_core::policy::SendWithoutLink;
#[cfg(any(feature = "interest-answer", feature = "group"))]
use wz_session_core::pubsub::LinkKey;
#[cfg(feature = "interest-answer")]
use wz_session_core::pubsub::{
    AggregateBy, Itself, KeptTold, LinkInterest, LocalSubscribers, Moved, SubscriberPeer,
};
use wz_session_core::replay_pacing::{RefusalStep, ReplayPacing};
#[cfg(any(feature = "group", feature = "interest-answer"))]
use wz_session_core::wireexpr_resolve::KeyexprBuf;
// The trait of the one send that reads it, the initial interest's Final.
#[cfg(wz_initial_final)]
use wz_session_core::response_sink::DeclareReplySink;
#[cfg(not(wz_told_at_once))]
use wz_session_core::response_sink::ResponseSink;
#[cfg(any(wz_told_at_once, feature = "interest-answer", feature = "group", test))]
use wz_session_core::session_actions::DeclaredKind;
use wz_session_core::session_actions::{InterestAsk, RoomAsk};
#[cfg(not(wz_told_at_once))]
use wz_session_core::session_tables::told::ToldFace;
#[cfg(any(wz_told_at_once, test))]
use wz_session_core::session_tables::told::ToldOn;
#[cfg(any(feature = "interest-answer", feature = "group", not(wz_told_at_once)))]
use wz_session_core::session_tables::told::ToldPasses;
use wz_session_core::session_tables::told::{KeyBeside, MadeSays, Telling};
#[cfg(not(wz_told_at_once))]
use wz_session_core::session_tables::told::{Owed, KEY_BESIDE};
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable};
use wz_session_core::wire_id::EntityId;
#[cfg(any(feature = "group", feature = "push", feature = "query"))]
use wz_session_core::wire_id::ExprId;
#[cfg(any(feature = "interest-answer", feature = "group"))]
use wz_session_core::wire_id::{interest_id_as_read, InterestId};
use wz_session_core::WhatAmI;

#[cfg(all(wz_plans, feature = "group"))]
use super::plan::{HeldPlan, Span};
use super::{EngineHalf, EngineState};

#[cfg(wz_told_at_once)]
mod at_once;

#[cfg(all(
    test,
    feature = "std",
    feature = "group",
    feature = "app-transport",
    feature = "threads",
    not(wz_told_at_once)
))]
std::thread_local! {
    /// How many declarations' rows this thread read to tell a group (`rows_read_for_groups`).
    static ROWS_READ_FOR_GROUPS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// How many declarations' rows this thread read to tell a group of them.
#[cfg(all(
    test,
    feature = "std",
    feature = "group",
    feature = "app-transport",
    feature = "threads",
    not(wz_told_at_once)
))]
pub(crate) fn rows_read_for_groups() -> usize {
    ROWS_READ_FOR_GROUPS.get()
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

/// How a write of what a face is owed reaches the face's link ([`Replays::tell_owed`]).
#[cfg(not(wz_told_at_once))]
pub(super) enum Reach<'a, C: ClockSource + 'static, L: CoopLinks + 'static> {
    /// Through the hold an operation took, which lends the link or not; `waits` where each change
    /// waits for its link's room, as a message of an operation's own does.
    Held {
        tx: super::LinkTxOf<'a, C, L>,
        #[cfg(not(wz_plans))]
        waits: bool,
    },
    /// Over the link's actions, which the caller holds lent.
    #[cfg(any(all(wz_send_waits, wz_plans), feature = "link-facts"))]
    Lent(&'a super::LinkHandle<C, SinkOf<L>>),
    /// To no link: each message is answered as taken and counted here, its session closing while another
    /// holds the link's place ([`Replays::count_owed`]).
    #[cfg(feature = "link-facts")]
    Counts(&'a core::cell::Cell<u32>, KeysOnUse),
}

/// Whether a link may tell a key expression only at its first use, as its session's forms and policy
/// say: what a count of what a link is owed goes by, which reads no link ([`Reach::Counts`]). Of a
/// session whose links differ in it no link's key expressions are counted.
#[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
#[derive(Clone, Copy)]
pub(super) struct KeysOnUse(bool);

/// What the rows an operation declares are told a face over ([`Replays::tell_made`]): the link's
/// actions, lent, where the build writes plans, and otherwise as the operation's hold reaches it.
#[cfg(all(wz_plans, not(wz_told_at_once)))]
pub(super) type MadeOver<'a, C, L> = &'a super::LinkHandle<C, SinkOf<L>>;
#[cfg(not(any(wz_plans, wz_told_at_once)))]
pub(super) type MadeOver<'a, C, L> = &'a Reach<'a, C, L>;

#[cfg(not(wz_told_at_once))]
impl<C: ClockSource + 'static, L: CoopLinks + 'static> Reach<'_, C, L> {
    /// Send the face whose link is `wire` the change `change`, with the key expression's message
    /// `key` in its frame, or the end of its transfer where there is none, asking for room once where
    /// nothing waits, in the envelope `push_id` names: what the link did with it ([`send_change`]),
    /// [`Wrote::NoRoom`] too while the face holds no wire. `ended` is set where a stream refused it
    /// with its sends ended ([`ended_stream`]): nothing more is told over it, and its receive ends it.
    /// A change `owed` still then is no loss of the link's (`LinkTx::owes_still`).
    // Out of line: the end of a transfer and what a peer is told as it asks are sent by this one body.
    #[cfg(any(wz_initial_final, feature = "interest-answer"))]
    #[inline(never)]
    fn send<Abi: EngineCallbacks>(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        change: Option<&Delta<'_>>,
        key: Option<&KeyBeside<'_>>,
        push_id: PushId,
        owed: bool,
        ended: &mut bool,
    ) -> Wrote {
        self.send_here(wire, change, key, push_id, owed, ended)
    }

    /// [`Self::send`] in its caller's frame, for a change told as it is made: the deepest send of a
    /// declaration stands on it.
    #[inline(always)]
    fn send_here<Abi: EngineCallbacks>(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        change: Option<&Delta<'_>>,
        key: Option<&KeyBeside<'_>>,
        push_id: PushId,
        owed: bool,
        ended: &mut bool,
    ) -> Wrote {
        #[cfg(feature = "link-facts")]
        if let Self::Counts(counted, on_use) = self {
            if change.is_some_and(|change| tells_nothing(change, || on_use.0)) {
                return Wrote::Untold;
            }
            let messages = if key.is_some() { 2 } else { 1 };
            counted.set(counted.get().saturating_add(messages));
            return Wrote::Took;
        }
        let ask = (self.ask(), owed);
        // A link its caller holds lent is sent over in this frame: the send over one that is to be
        // tried for has one body for its tries, and a frame of it.
        #[cfg(any(all(wz_send_waits, wz_plans), feature = "link-facts"))]
        if let Self::Lent(actions) = self {
            return send_over(actions, change, key, push_id, ask, ended);
        }
        self.on_link(wire, |actions| {
            send_over(actions, change, key, push_id, ask, ended)
        })
        .unwrap_or(Wrote::NoRoom)
    }

    /// [`Self::send_here`] of a change an operation tells as it makes it, owed to nobody: what the link
    /// lost before it is not read for it.
    #[cfg(not(wz_plans))]
    #[inline(always)]
    fn send_made<Abi: EngineCallbacks>(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        change: &Delta<'_>,
        key: Option<&KeyBeside<'_>>,
        push_id: PushId,
        ended: &mut bool,
    ) -> Wrote {
        let ask = self.ask();
        self.on_link(wire, |actions| {
            send_change(Some(change), key, push_id, ask, ended, actions)
        })
        .unwrap_or(Wrote::NoRoom)
    }

    /// How a send asks its link for room: once, or as the link's other sends do where each change
    /// waits for it.
    #[inline(always)]
    fn ask(&self) -> Option<RoomAsk> {
        #[cfg(not(wz_plans))]
        if matches!(self, Self::Held { waits: true, .. }) {
            return None;
        }
        Some(RoomAsk::Tries)
    }

    /// Hand the link of the face whose link is `wire` to `send`: what it answered, `None` while
    /// the face holds no wire or its place is not lent.
    #[inline(always)]
    fn on_link<Abi: EngineCallbacks, U>(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        send: impl FnOnce(&LinkActions<C, SinkOf<L>>) -> U,
    ) -> Option<U> {
        match self {
            Self::Held { tx, .. } => super::with_link(wire, *tx, send),
            #[cfg(any(all(wz_send_waits, wz_plans), feature = "link-facts"))]
            Self::Lent(actions) => Some(send(actions)),
            #[cfg(feature = "link-facts")]
            Self::Counts(..) => None,
        }
    }

    /// Send the face whose link is `wire` by `say` what the link's other sends are held behind until
    /// it is taken, as [`Self::send`] sends a change: what the link did with it.
    // Out of line: the topology list and the question behind it are sent by this one body.
    #[cfg(feature = "gossip")]
    #[inline(never)]
    fn send_ahead<Abi: EngineCallbacks>(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        ended: &mut bool,
        say: &SayAhead<'_, C, L>,
    ) -> Wrote {
        #[cfg(feature = "link-facts")]
        if let Self::Counts(counted, _) = self {
            counted.set(counted.get().saturating_add(1));
            return Wrote::Took;
        }
        let ask = self.ask();
        self.on_link(wire, |actions| {
            actions.hold_sends(false);
            let wrote = tried(actions, ask, ended, || say(actions));
            if wrote == Wrote::NoRoom {
                actions.hold_sends(true);
            }
            wrote
        })
        .unwrap_or(Wrote::NoRoom)
    }

    /// Have what the face whose link is `wire` is sent from now on leave together, until
    /// [`Self::scatter`]: whether this call opened the window it gathers in. The window of the
    /// program, or of the link's writer, gathers it where one is open. None is opened where another
    /// thread may take the face's place before the end, which would then not close it.
    fn gather<Abi: EngineCallbacks>(&self, wire: &super::FaceLink<'_, C, L, Abi>) -> bool {
        let keeps_place = match self {
            Self::Held { tx, .. } => {
                cfg!(any(
                    not(feature = "threads"),
                    wz_one_lock,
                    wz_one_send_place
                )) || tx.held_wire(wire).is_some()
            }
            #[cfg(any(all(wz_send_waits, wz_plans), feature = "link-facts"))]
            Self::Lent(_) => true,
            #[cfg(feature = "link-facts")]
            Self::Counts(..) => false,
        };
        keeps_place && self.on_link(wire, |actions| actions.begin_burst()) == Some(true)
    }

    /// Send what [`Self::gather`] gathered for the face whose link is `wire`: whether its link
    /// took it, `ended` as [`Self::send`] sets it. What a frame the link failed held was answered
    /// as taken by the send that joined it, and a link whose writer that frame found gone takes
    /// no send after it, whatever the session answers a lost write.
    fn scatter<Abi: EngineCallbacks>(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        ended: &mut bool,
    ) -> bool {
        self.on_link(wire, |actions| {
            let took = !actions.close_burst(true) && actions.sends_open();
            *ended |= !took && ended_stream(actions);
            took
        })
        .unwrap_or(true)
    }

    /// Whether the link of the face whose link is `wire` lost alone what it did not take
    /// ([`lost_alone`]).
    fn lost_alone<Abi: EngineCallbacks>(&self, wire: &super::FaceLink<'_, C, L, Abi>) -> bool {
        self.on_link(wire, |actions| lost_alone(actions)) == Some(true)
    }

    /// Send the face `face`, whose link is `wire`, the topology list `gossip` owes it, `ended` as
    /// [`Self::send`] sets it: whether the face is owed it still.
    // Out of line: a face owed no list pays no stack for the list's write under its changes'.
    #[cfg(all(feature = "gossip", not(wz_told_at_once)))]
    #[inline(never)]
    fn tell_list<Abi: EngineCallbacks>(
        &self,
        gossip: &mut super::gossip::SessionGossip,
        face: super::FaceId,
        wire: &super::FaceLink<'_, C, L, Abi>,
        ended: &mut bool,
    ) -> bool {
        gossip.tell(face, |list| {
            // A list is written anew for each try, so no part of one is kept for the writer whose
            // send this is made ahead of.
            let wrote = self.send_ahead(wire, ended, &|actions| {
                let sender = actions.set_chain_sender(0);
                let took = actions.send_linkstate_list(list, true).is_ok();
                actions.set_chain_sender(sender);
                took
            });
            wrote != Wrote::NoRoom || *ended
        })
    }

    /// Ask the face `face`, whose link is `wire` and which was told what the session declares, whether
    /// it holds it, where `gossip` asks it, under an entity id `number` takes: whether the face is
    /// owed the question still.
    #[cfg(all(feature = "gossip", not(wz_told_at_once)))]
    #[inline(never)]
    fn ask_gateway<Abi: EngineCallbacks>(
        &self,
        gossip: &mut super::gossip::SessionGossip,
        face: super::FaceId,
        wire: &super::FaceLink<'_, C, L, Abi>,
        number: impl FnOnce() -> Option<EntityId>,
    ) -> bool {
        gossip.ask_gateway(face, number, |id| {
            // A stream whose sends ended is told nothing more: its receive ends the face.
            let mut ended = false;
            match self.send_ahead(wire, &mut ended, &|actions| ask_gateway(id, actions)) {
                Wrote::NoRoom => None,
                wrote => Some(wrote != Wrote::Refused),
            }
        })
    }
}

/// What a write of what a face is owed came to ([`Replays::tell_owed`]): what it left of the link,
/// and whether a link refused the change whose refusal is the operation's answer (`Made::whole`).
#[cfg(not(wz_told_at_once))]
#[derive(Clone, Copy)]
pub(super) struct OwedTurn {
    pub(super) end: TurnEnd,
    pub(super) whole_refused: bool,
    /// Whether the link refused any change of it.
    #[cfg(not(wz_plans))]
    refused: bool,
}

#[cfg(not(wz_told_at_once))]
impl OwedTurn {
    /// A write of nothing.
    const NONE: Self = Self {
        end: TurnEnd::Kept,
        whole_refused: false,
        #[cfg(not(wz_plans))]
        refused: false,
    };
}

/// What the walk of a face's debts came to ([`Replays::walk_owed`]), which its settling reads
/// ([`Replays::settle_owed`]).
#[cfg(not(wz_told_at_once))]
pub(super) struct OwedWalked {
    ended: WriteEnd,
    /// Whether the walk was a turn of the link's replay.
    turn: bool,
    /// Whether the link took a change of it.
    told: bool,
    /// How many changes the link took, counted only where a session of the build can be paced: what
    /// the turn's burst was spent by.
    #[cfg(wz_initial_final)]
    sent: usize,
    /// Whether the changes wait in the link's frame for the end behind them ([`Reach::gather`]).
    gathered: bool,
    /// The declarations a paced turn gathered.
    turned: Turned,
    /// Whether a stream refused a change with its sends ended: they stay so.
    sends_ended: bool,
    /// Whether the face was owed the operation's change as the walk began.
    owed_whole: bool,
    /// Whether the link refused the operation's change.
    whole_refused: bool,
    /// Whether the link refused any change of the walk.
    #[cfg(not(wz_plans))]
    refused: bool,
    /// The time the write is paced at (`Replay::paced_at`).
    now_ms: u64,
}

/// The places, in the tables' order, of the first and the last declaration a paced turn gathered in
/// the link's frame (`SessionTables::told_place`), which are told again
/// where that frame is lost ([`Self::untell`]): what the turns before it told stands. In no byte where
/// no session of the build is paced.
#[cfg(not(wz_told_at_once))]
#[derive(Clone, Copy, Default)]
struct Turned {
    first: [Option<usize>; ReplayPacing::REACHABLE as usize],
    last: [usize; ReplayPacing::REACHABLE as usize],
}

#[cfg(not(wz_told_at_once))]
impl Turned {
    /// The turn offers its link the declaration at `place`: whether it is the first it does.
    fn offers(&mut self, place: Option<usize>) -> bool {
        let ([first, ..], [last, ..], Some(place)) =
            (&mut self.first[..], &mut self.last[..], place)
        else {
            return false;
        };
        *last = place;
        let is_first = first.is_none();
        first.get_or_insert(place);
        is_first
    }

    /// Hold the face at `at`, told as `face` is, as told none of the turn's declarations: whether the
    /// turn gathered any.
    // Out of line, for the walk's frame: only a frame its link lost has it called.
    #[cold]
    #[inline(never)]
    fn untell<Abi: EngineCallbacks>(
        self,
        tables: &mut super::CoopTables<Abi>,
        at: usize,
        face: ToldFace,
    ) -> bool {
        let ([Some(first), ..], [last, ..]) = (&self.first[..], &self.last[..]) else {
            return false;
        };
        let (mut from, last) = (*first, *last);
        // The face first: a mark of a row made in a quiet spell would be let go of with it.
        tables.owe_face(at);
        while from <= last {
            let next = tables.next_declared(
                &mut from,
                ToldPasses::EVERY,
                |on| face.hears(on),
                Telling::Again,
                |_, _| true,
                &mut None::<Delta<'_>>,
            );
            let turned = next.filter(|row| {
                super::CoopTables::<Abi>::told_place(*row).is_some_and(|place| place <= last)
            });
            let Some(row) = turned else {
                break;
            };
            // The face holds it no more, as one that took its retraction does.
            tables.settle_owed(at, Owed::Retraction(row));
            tables.owe(Owed::Declared(row), &Default::default());
        }
        true
    }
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

    /// It goes to the face at place `at` next: what a message that names its key by what each
    /// face's link was told reads to name it there (a get's). Whether it goes ahead of the changes
    /// of the declarations the face is owed, which such a message names nothing of. `false` by
    /// default: the message stands behind them, as it may name what they declare.
    fn to_face(&self, _at: usize) -> bool {
        false
    }

    /// The face at place `at` was written nothing of it at a plan's write: the link its leg was
    /// decided on is no longer the face's, having ended between the decision and the write. By
    /// default what an operation keeps of a face whose link refused it ([`Self::told`]). Read by
    /// a plan's write and, where a get's request is written after the take that decides it or by
    /// passes that go on from it, by that write (`Session::own_after_take`).
    #[cfg(any(wz_plans, wz_request_passes, wz_request_after_take))]
    fn told_no_link(&self, at: usize) {
        self.told(at, false);
    }

    /// A plan's write found no room for it on the links of the faces `no_room`, and waits for that
    /// room with nothing held. Nothing by default: a get's request alone has a row that is to stand
    /// meanwhile.
    #[cfg(wz_request_planned)]
    fn on_wait(&self, _no_room: &super::DroppedOn) {}

    /// Answer the query a group's member asked through `push`, the group's send part under its
    /// row's send place: what the operation's own message is where its query came in on a group
    /// (`Session::write_at_query_place`). Nothing by default: only an answer is told a group as an operation's
    /// own message.
    #[cfg(all(feature = "group", feature = "queryable"))]
    fn answer_group(&self, _push: &super::group::GroupTx<D, C>) {}
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink, F: Fn(&LinkActions<C, D>) -> bool> SendTo<C, D>
    for F
{
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        self(actions)
    }
}

/// The interest id the envelope of each declaration of a link's push carries
/// ([`Replay::push_id`]): the initial interest's (`INITIAL_INTEREST_ID`, where the build ends a
/// push with its `DeclareFinal`) or none, as the session's envelope rule settled it once for the
/// link (`declaration_interest`). One bit where the build ends a push so (`wz_initial_final`), the
/// one id that envelope names; nothing where it ends none, whose pushes are in no interest's
/// envelope, so no such build passes an id down the send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PushId {
    #[cfg(wz_initial_final)]
    initial: bool,
}

impl PushId {
    /// In no interest's envelope: a declaration told as it is made, a retraction, and every
    /// declaration of a push the rule settled none for.
    pub(super) const NONE: Self = Self {
        #[cfg(wz_initial_final)]
        initial: false,
    };

    /// The push's id as the envelope rule settled it for the push to a link
    /// (`declaration_interest` of `DeclarationCause::InitialPush`), which names the initial
    /// interest or none.
    #[cfg(wz_initial_final)]
    fn settled(id: Option<u64>) -> Self {
        debug_assert!(
            id.is_none_or(|id| id == INITIAL_INTEREST_ID),
            "a push is in the initial interest's envelope or in none"
        );
        Self {
            initial: id.is_some(),
        }
    }

    /// The interest id the envelope carries.
    #[inline(always)]
    pub(super) fn get(self) -> Option<u64> {
        #[cfg(wz_initial_final)]
        if self.initial {
            return Some(INITIAL_INTEREST_ID);
        }
        None
    }
}

/// Where the replay of the current link stands; its pace is the session's
/// (`SessionState::replay_pacing`). What the peer holds is the tables' to say
/// (`SessionTables::told_to`), so a replay keeps no place in what it tells.
pub(super) struct Replay {
    /// Whether the peer is being told everything the session holds: from the link's coming up, or a
    /// redeclaration, until the writer of what a face is owed finds it owed nothing. Never while
    /// no link is established.
    under_way: bool,
    /// Not before this time, in milliseconds on the session's clock, does the next turn tell
    /// anything: `None` for one that waits on no time, which goes on as the link has room. With no
    /// replay under way, the end of the interval a paced session's answers to the peer's Interests
    /// were last told in, which tells no more than `answers` (`Replays::answer_waits_until`). At a
    /// group's place, which no replay is under way at, the end of the interval its answers were last
    /// told in (`Replays::replies_left`).
    next_turn_ms: Option<u64>,
    /// When the replay last told the peer a declaration, or began, in milliseconds on the
    /// session's clock: what a pace's no-progress bound on retrying refused turns counts from.
    last_progress_ms: u64,
    /// The push whose `DeclareFinal`, the initial interest's, the peer is owed once it has been told
    /// everything, by the interest id the envelope of each of its declarations carries: settled
    /// once as the link came up (`Replays::start_link_replay`), taken by the write that leaves
    /// nothing owed, and gone with the link. A replay begun again over the same link (a
    /// redeclaration) keeps it.
    #[cfg(wz_initial_final)]
    initial_final: Option<PushId>,
    /// What is left to the answers of the interval that ends at `next_turn_ms`, the last turn of the
    /// replay or an answer before them having told the rest. Read with no replay under way alone.
    #[cfg(any(feature = "interest-answer", wz_replies_paced))]
    answers: AnswerTurn,
    /// Whether the last turn's send was refused and the replay waits to try it again: what holds
    /// back the declarations still owed over this link (`Self::held_back`).
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    held_back: bool,
    /// Whether the destination left the view: no later change reaches it, and its link is ended, so
    /// its return is a join whose transfer repairs what it missed. Set where its stream's sends
    /// ended under a change, which its receive ends the link by ([`ended_stream`]), and where it
    /// refused one and a refusal excludes (`declaration-refusal-excludes`); gone with the link.
    excluded: core::cell::Cell<bool>,
    /// The place of the next row the replay under way tells (`SessionTables::told_place`): what
    /// the peer was told is every row before it.
    #[cfg(wz_told_at_once)]
    next: usize,
    /// The first id of a liveliness subscriber the link's peer is asked of: one numbered before it
    /// was declared before the link came up, where the session's dialect asks a new link nothing
    /// ([`Self::came_up`]). `0`, which numbers no entity, where every id was handed out as the
    /// link came up, so none is asked.
    #[cfg(feature = "liveliness")]
    asks_from: EntityId,
    /// Whether an entity the peer was not told went while the face was owed it, so a declaration that
    /// answers an AGGREGATE Interest of the peer's, told for that entity, may stand with nothing left
    /// to say its end: the write that leaves nothing owed settles them ([`settle_aggregates`]).
    #[cfg(all(feature = "interest-answer", not(wz_told_at_once)))]
    unsettled: bool,
    /// The tokens the peer of a link that came up is still to be told, which the link's other sends
    /// stand behind (`Replays::sends_first_at`).
    #[cfg(wz_tokens_first)]
    tokens_first: TokensFirst,
    /// What the peer is told ahead of the replay's turns (`Replays::tell_ahead`,
    /// `Replays::owe_at_once`), while the link has not taken it.
    #[cfg(wz_tells_ahead)]
    ahead: Ahead,
}

/// Whether a link's sends stand behind the tokens its peer was not told yet
/// (`Replays::sends_first_at`), and when those are told.
#[cfg(wz_tokens_first)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokensFirst {
    /// None stands untold: the sends stand behind nothing.
    Told,
    /// Some do, each told in its turn: a pace stands while no send waits for them.
    Owed,
    /// A send met them (`Replays::ask_first`): they are told ahead of the turns, as a declaration
    /// the program asks for is (`Replays::tell_ahead`).
    Asked,
}

/// What a replay under way tells its peer ahead of its turns (`Replays::tell_ahead`,
/// `Replays::owe_at_once`).
#[cfg(wz_tells_ahead)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ahead {
    /// Nothing: each declaration in its turn.
    Nothing,
    /// The declaration of this row.
    #[cfg(feature = "replay-cache")]
    Row(DeclaredRow),
    /// Everything the peer of a session that is not paced is owed, with no turn waited for: its
    /// Interest is to be answered, or a second declaration was asked ahead while the link had no
    /// room for the first, and one place holds one row. A pace stands, whatever is asked: what it
    /// holds apart is what the peer has room to take.
    Everything,
}

/// Which changes of a liveliness subscriber a link's peer is told ([`Asks::asked`]), read off
/// its replay ([`Replay::asks`]).
#[derive(Clone, Copy)]
pub(super) struct Asks {
    /// [`Replay::came_up`]'s first id the peer is asked of; `0` where it is asked of none.
    #[cfg(feature = "liveliness")]
    from: EntityId,
}

impl Asks {
    /// Whether the link's peer is told `change` of the row `row` names: every change but the Interest
    /// of a liveliness subscriber its peer is asked of none of ([`Replay::came_up`]) and that
    /// Interest's end. zenoh-pico sends the end to every peer, asked or not
    /// (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_z_interest_t interest = _z_make_interest_final(_Z_RC_IN_VAL(&s)->_id);`), a preset defect
    /// fixed here: the peer never held the Interest, and zenoh's drops the end.
    #[inline(always)]
    pub(super) fn asked(&self, row: DeclaredRow, change: &Delta<'_>) -> bool {
        #[cfg(feature = "liveliness")]
        if row.table == DeclaredTable::LivelinessSubscribers {
            let id = match change {
                Change::Ask { id, .. } => u64::from(*id),
                Change::InterestEnds { id, .. } => *id,
                _ => return true,
            };
            return self.from != 0 && id >= u64::from(self.from);
        }
        #[cfg(not(feature = "liveliness"))]
        let _ = (row, change);
        true
    }
}

impl Default for Replay {
    /// A replay of a face whose link is not up: nothing is owed.
    fn default() -> Self {
        Self {
            under_way: false,
            next_turn_ms: None,
            last_progress_ms: 0,
            #[cfg(wz_initial_final)]
            initial_final: None,
            #[cfg(any(feature = "interest-answer", wz_replies_paced))]
            answers: AnswerTurn::TO_COME,
            #[cfg(all(feature = "link-sets", feature = "liveliness"))]
            held_back: false,
            excluded: core::cell::Cell::new(false),
            #[cfg(wz_told_at_once)]
            next: 0,
            #[cfg(feature = "liveliness")]
            asks_from: 1,
            #[cfg(all(feature = "interest-answer", not(wz_told_at_once)))]
            unsettled: false,
            #[cfg(wz_tokens_first)]
            tokens_first: TokensFirst::Told,
            #[cfg(wz_tells_ahead)]
            ahead: Ahead::Nothing,
        }
    }
}

impl Replay {
    /// Whether a replay ever waits for a time: a paced one between its turns, and any whose peer is
    /// told again what a standing link lost ([`Self::tell_again`]).
    pub(super) const TIMED: bool = ReplayPacing::REACHABLE || cfg!(not(wz_told_at_once));

    /// The link came up as the session had numbered its entities up to `made_from` (`None` where
    /// it had no id left): where the dialect asks a new link nothing (`asks` false), its peer is
    /// asked of none of the liveliness subscribers numbered before it, as zenoh-pico's peer tells a
    /// new peer its declarations alone.
    #[cfg(feature = "liveliness")]
    pub(super) fn came_up(&mut self, asks: bool, made_from: Option<EntityId>) {
        self.asks_from = if asks { 1 } else { made_from.unwrap_or(0) };
    }

    /// What its link's peer is asked of ([`Asks::asked`]), apart from the replay: a write that holds
    /// the replay mutably while its sink tells the link reads the copy.
    #[inline(always)]
    pub(super) fn asks(&self) -> Asks {
        Asks {
            #[cfg(feature = "liveliness")]
            from: self.asks_from,
        }
    }

    /// Tell the peer the declaration of `row` ahead of the turns of the replay under way. Where
    /// the session is `paced`, one asked while the link had no room for another is told in its turn.
    #[cfg(all(feature = "replay-cache", not(wz_told_at_once)))]
    fn put_ahead(&mut self, row: DeclaredRow, paced: bool) {
        self.ahead = match self.ahead {
            Ahead::Nothing => Ahead::Row(row),
            Ahead::Row(first) if first == row || paced => self.ahead,
            Ahead::Row(_) | Ahead::Everything => Ahead::Everything,
        };
    }

    /// Whether the replay waits for the time of its next turn, still to come at `now_ms`, with nothing
    /// to tell before it: a face such a replay is under way on is owed nothing until then. A turn that
    /// is due is owed, the first of a replay just begun among them, whoever writes the face first.
    #[cfg(not(wz_told_at_once))]
    fn waits_its_turn(&self, now_ms: impl FnOnce() -> u64) -> bool {
        #[cfg(wz_tokens_first)]
        if self.tokens_ahead() {
            return false;
        }
        #[cfg(wz_tells_ahead)]
        if self.ahead != Ahead::Nothing {
            return false;
        }
        self.next_turn_ms().is_some_and(|due_ms| now_ms() < due_ms)
    }

    /// Whether the peer was told the row at place `at`, or is to be told it as it is made: not a
    /// row the replay under way has still to reach.
    #[cfg(wz_told_at_once)]
    pub(super) fn reaches(&self, at: usize) -> bool {
        !self.under_way || at < self.next
    }

    /// Whether a change reaches the destination: not once its stream ended under one, nor once it
    /// refused one where a refusal excludes (`declaration-refusal-excludes`), until its link is
    /// gone. Any other refusal is the refusing destination's miss alone, as zenoh-pico's peer reads
    /// no peer's refusal.
    #[inline(always)]
    pub(super) fn admits_changes(&self) -> bool {
        !self.excluded.get()
    }

    /// The link's sends ended under a change ([`ended_stream`]): the destination is told nothing
    /// more, and the link is left to its receive to end.
    pub(super) fn sends_ended(&self) {
        self.excluded.set(true);
    }

    /// What the link was not told is said again, to be counted ([`Replays::send_owed_nowhere`]).
    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    fn counts_again(&self) {
        self.excluded.set(false);
    }

    /// The link has just come up: whether its peer is owed the `DeclareFinal` of the initial
    /// interest after its replay, and the interest id the envelope of each declaration of that
    /// push carries.
    #[cfg(wz_initial_final)]
    fn owe_initial_final(&mut self, owed: bool, push_id: PushId) {
        self.initial_final = owed.then_some(push_id);
    }

    /// The end of the transfer, taken once by the write that leaves nothing owed
    /// ([`Replays::tell_owed`]): the push whose `DeclareFinal` the link owes ([`send_change`]).
    #[cfg(wz_initial_final)]
    fn take_end(&mut self) -> Option<PushId> {
        self.initial_final.take()
    }

    /// Whether the link is owed the end of its transfer (`Self::take_end`) still.
    #[cfg(not(wz_told_at_once))]
    fn owes_end(&self) -> bool {
        #[cfg(wz_initial_final)]
        {
            self.initial_final.is_some()
        }
        #[cfg(not(wz_initial_final))]
        {
            false
        }
    }

    /// When the replay last told its peer something, where a turn since then told it nothing: its
    /// link takes nothing now. `None` while each turn tells, at the pace `pacing` names.
    #[cfg(wz_holds_chains)]
    fn stalled_since_ms(&self, pacing: Option<ReplayPacing>) -> Option<u64> {
        let interval_ms = pacing.map_or(0, |pace| pace.interval_ms());
        let next_ms = self.last_progress_ms.saturating_add(interval_ms);
        let tells = self.next_turn_ms().is_some_and(|due_ms| due_ms <= next_ms);
        (!tells).then_some(self.last_progress_ms)
    }

    /// The `end` taken ([`Self::take_end`]) was not sent: it is owed again.
    #[cfg(all(not(wz_told_at_once), wz_initial_final))]
    fn owe_end_again(&mut self, end: PushId) {
        self.initial_final = Some(end);
    }

    /// The time a write of what the face is owed is paced at: `now_ms`, or the session's clock
    /// read by `clock_ms` where it is `None`; none is read for a finished replay, whose write is
    /// paced by no time.
    #[cfg(not(wz_told_at_once))]
    fn paced_at(&self, now_ms: Option<u64>, clock_ms: impl FnOnce() -> u64) -> u64 {
        match now_ms {
            Some(now_ms) => now_ms,
            None if self.under_way => clock_ms(),
            None => 0,
        }
    }

    /// How many changes a write of what the face is owed tells at most at `now_ms`, the replay
    /// paced by `pacing`: all of them once the replay is finished, and in a replay that is not
    /// paced; a burst in a paced one's turn; `None` before that turn is due.
    fn budget(&self, now_ms: u64, pacing: Option<ReplayPacing>) -> Option<usize> {
        if !Self::TIMED || !self.under_way {
            return Some(usize::MAX);
        }
        #[cfg(wz_tells_ahead)]
        if self.ahead == Ahead::Everything {
            return Some(usize::MAX);
        }
        if self.next_turn_ms.is_some_and(|due_ms| now_ms < due_ms) {
            return None;
        }
        Some(pacing.map_or(usize::MAX, |pace| pace.burst()))
    }

    /// A turn at `now_ms` paced by `pacing` left the face owed something with nothing refused,
    /// `told` whether the link took any of it: the next is the pace's interval away, or goes on as
    /// the link has room where the session is not paced.
    fn goes_on(&mut self, told: bool, now_ms: u64, pacing: Option<ReplayPacing>) {
        self.progressed(told, now_ms);
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = false;
        }
        self.next_turn_ms = pacing.map(|pace| now_ms.saturating_add(pace.interval_ms()));
    }

    /// Whether the peer is told the tokens it is owed ahead of the replay's turns.
    #[cfg(wz_tokens_first)]
    fn tokens_ahead(&self) -> bool {
        self.under_way && self.tokens_first == TokensFirst::Asked
    }

    /// Whether the end of the transfer waits for a turn of its own after the turn that told the
    /// replay's last owed declaration, `told` of them: where the replay under way owes the end and
    /// its pace counts the end in a burst that turn spent (`ReplayPacing::final_fits`). That next
    /// turn, an interval away and owed no declaration, sends the end alone. A replay paced by no
    /// such rule ends in the turn of its last declaration, as upstream sends the Final in the call
    /// that tells the last declaration (see the module's note).
    #[cfg(wz_initial_final)]
    fn end_waits_a_turn(&self, told: usize, pacing: Option<ReplayPacing>) -> bool {
        ReplayPacing::FINAL_IN_BURST_REACHABLE
            && self.under_way
            && self.initial_final.is_some()
            && pacing.is_some_and(|pace| !pace.final_fits(told))
    }

    /// The link refused a change of a turn at `now_ms` paced by `pacing`, `told` whether it took
    /// any before: what the turn leaves of the link. The pace answers a refusal
    /// ([`ReplayPacing::after_refusal`]); a session that is not paced gives the replay up, as
    /// upstream's one call does (see the module's note). When it is given up, nothing more is owed
    /// over this link.
    fn refused(&mut self, told: bool, now_ms: u64, pacing: Option<ReplayPacing>) -> TurnEnd {
        self.progressed(told, now_ms);
        // What the link refuses is the pace's to try again, and holds back nothing behind it.
        #[cfg(wz_tells_ahead)]
        {
            self.ahead = Ahead::Nothing;
        }
        let step = match pacing.filter(|_| ReplayPacing::REACHABLE) {
            Some(pace) => pace.after_refusal(self.last_progress_ms, now_ms),
            None => RefusalStep::EndsLink,
        };
        match step {
            RefusalStep::RetryIn(wait_ms) => {
                #[cfg(all(feature = "link-sets", feature = "liveliness"))]
                {
                    self.held_back = true;
                }
                // A turn that told the last of it may have had its frame lost after that.
                self.under_way = true;
                self.next_turn_ms = Some(now_ms.saturating_add(wait_ms));
                TurnEnd::Kept
            }
            RefusalStep::EndsLink => {
                self.discard();
                TurnEnd::EndsLink
            }
        }
    }

    /// The link stands and lost, at `now_ms`, what it was told ([`lost_alone`]), in a `turn` of the
    /// replay or past it: a turn tells its peer what the face is owed as long after as the replay
    /// has told nothing, a millisecond at least, so a socket that takes nothing is asked at waits
    /// that double.
    #[cfg(not(wz_told_at_once))]
    #[cold]
    fn tell_again(&mut self, turn: bool, now_ms: u64) {
        if !turn {
            self.last_progress_ms = now_ms;
        }
        self.under_way = true;
        #[cfg(wz_tells_ahead)]
        {
            self.ahead = Ahead::Nothing;
        }
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = true;
        }
        let quiet_ms = now_ms.saturating_sub(self.last_progress_ms);
        self.next_turn_ms = Some(now_ms.saturating_add(quiet_ms.max(1)));
    }

    /// A turn at `now_ms` told the link something, where `told`: progress, which a refused turn's
    /// retries count from.
    fn progressed(&mut self, told: bool, now_ms: u64) {
        if told {
            self.last_progress_ms = now_ms;
        }
    }

    /// The peer has been told everything the session holds.
    fn finish(&mut self) {
        // Past the replay the time is the answers', which a change told between them leaves alone.
        if core::mem::take(&mut self.under_way) {
            self.next_turn_ms = None;
        }
        #[cfg(wz_tokens_first)]
        {
            self.tokens_first = TokensFirst::Told;
        }
        #[cfg(wz_tells_ahead)]
        {
            self.ahead = Ahead::Nothing;
        }
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = false;
        }
    }

    /// The peer was told declarations at `now_ms`, by the last turn of the replay or by an answer,
    /// which leave `left` to the answers for the rest of an interval of `pacing`: the one under way,
    /// or one that begins with them.
    #[cfg(any(feature = "interest-answer", wz_replies_paced))]
    fn leaves_answers(&mut self, left: AnswerTurn, now_ms: u64, pacing: Option<ReplayPacing>) {
        // A replay begun since has turns of its own.
        if self.under_way {
            return;
        }
        if self.next_turn_ms.is_none_or(|end_ms| now_ms >= end_ms) {
            self.next_turn_ms = pacing.map(|pace| now_ms.saturating_add(pace.interval_ms()));
        }
        self.answers = left;
    }

    /// The end of the interval under way at `now_ms`, which the answers wait for: `None` where that
    /// interval has something left for them, or none is.
    #[cfg(any(feature = "interest-answer", wz_replies_paced))]
    fn answers_wait_until(&self, now_ms: u64) -> Option<u64> {
        self.next_turn_ms
            .filter(|end_ms| now_ms < *end_ms && self.answers.spent())
    }

    /// What the answers to the peer's Interests may tell at `now_ms`: what is left of the interval
    /// under way, or a turn of `pacing`.
    #[cfg(any(feature = "interest-answer", wz_replies_paced))]
    fn answer_turn(&self, now_ms: u64, pacing: Option<ReplayPacing>) -> AnswerTurn {
        if !self.under_way && self.next_turn_ms.is_some_and(|end_ms| now_ms < end_ms) {
            self.answers
        } else {
            AnswerTurn::of(pacing)
        }
    }

    /// The link is gone: what the peer was told went with it.
    pub(super) fn discard(&mut self) {
        *self = Self::default();
    }

    /// Whether the peer has been told everything the session owes it as its link came up.
    pub(super) fn finished(&self) -> bool {
        !self.under_way
    }

    /// The interest id the envelope of each declaration a turn of this replay tells carries: the
    /// push's, settled as the link came up, while the link owes the push's `DeclareFinal`, and none
    /// for a declaration told as it is made.
    pub(super) fn push_id(&self) -> PushId {
        #[cfg(wz_initial_final)]
        if let Some(push_id) = self.initial_final.filter(|_| self.under_way) {
            return push_id;
        }
        PushId::NONE
    }

    /// Whether what is still owed over this link waits on a turn the link refused, which the
    /// pace tries again: no longer once a turn is taken or the link is gone.
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    pub(super) fn held_back(&self) -> bool {
        self.held_back
    }

    /// When the next turn is due, while the replay under way waits on a time: never, in a build
    /// whose replays wait for none ([`Self::TIMED`]).
    pub(super) fn next_turn_ms(&self) -> Option<u64> {
        self.next_turn_ms.filter(|_| Self::TIMED && self.under_way)
    }

    /// Whether a turn is owed and due at `now_ms` (`Self::next_turn_ms`): never, in a build whose
    /// replays wait for no time. Asked by the read that steps each face itself (`direct`).
    pub(super) fn turn_due(&self, now_ms: u64) -> bool {
        self.next_turn_ms().is_some_and(|due_ms| now_ms >= due_ms)
    }

    /// Set the replay to tell its peer everything the session holds from `now_ms` on, its first
    /// turn due at once. The end owed the link is kept: a redeclaration begins a replay again over
    /// a link that may owe it still.
    fn start(&mut self, now_ms: u64) {
        self.under_way = true;
        self.next_turn_ms = Some(now_ms);
        self.last_progress_ms = now_ms;
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = false;
        }
        #[cfg(wz_told_at_once)]
        {
            self.next = 0;
        }
    }
}

/// What a face is told the session holds: the transfer of its declarations at the session's pace,
/// the announcement of one and its retraction.
pub(super) trait Replays<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The link of the face at `at` refused the operation's own message as it was sent, under the
    /// session's lock (`Legs::own`) or at a plan's write (`Session::leg_refused`): the face leaves
    /// the view and its link is ended ([`exclude_refusing`]), where a refusal excludes
    /// (`declaration-refusal-excludes`). How the session takes its locks does not decide what a
    /// later operation finds: the excluded face is told nothing more and its next link everything.
    /// Without the feature a refusal is the refusing face's miss alone, and nothing leaves.
    #[cfg(any(feature = "query", wz_plans))]
    fn exclude_refused_now(&mut self, at: usize);

    /// How many faces left the view for a refusal and hold their links still
    /// (`Session::excluded_faces`, built where its one reader is).
    #[cfg(all(
        test,
        feature = "std",
        feature = "declaration-refusal-excludes",
        feature = "query"
    ))]
    fn excluded_faces(&mut self) -> usize;

    /// Owe every face the declaration `declared` names, written by the one writer of what a face
    /// is owed ([`Self::tell_owed`]), and tell each group the declaration's links reach, in the
    /// group's own words (`GroupFace::tell`), as its row says it, a write filter's ask of the
    /// groups among it: the tables stored it before any link is told of it. A destination's
    /// refusal is that destination's, and the declaration stands at every other one,
    /// as zenoh-pico's peer sends a declaration to each of its peers and reads no peer's refusal
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_buffer(`); only where the session is a client,
    /// whose one link is every destination it has, does a refusal fail it ([`fails_whole`]), where
    /// its caller takes back a declaration that fails (`whole`). The write of what the operation
    /// decided finds that refusal and reports it to the caller (`Session::planned_whole`). Whether
    /// it failed before that, no group told of it then: in a build that tells each change as it is
    /// made, and where the link was lost to what it was owed. Call it once for each declaration.
    fn announce(
        &mut self,
        declared: DeclaredRow,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

    /// [`Self::announce`] of `declared`, a row the operation's own declaration made or moved to the
    /// wire, told as `says` says (`SessionTables::declare`), its key the operation's (`Legs::about`),
    /// with no look at the row; one `says` says nothing of is read as any other, and so is each
    /// where the operation has none.
    fn announce_made(
        &mut self,
        declared: DeclaredRow,
        says: Option<&MadeSays>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

    /// Tell `change`, the declaration `declared` names, on `on`, `None` where it is told to no
    /// face, and to each group `links` reach: whether it failed, as [`Self::announce`] answers.
    #[cfg(wz_told_at_once)]
    fn tell_declared(
        &self,
        declared: DeclaredRow,
        on: Option<ToldOn>,
        #[cfg(feature = "group")] links: RowLinks,
        change: &Delta<'_>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

    /// Tell the declaration `declared` names, which stands, again: each face as
    /// [`Self::reannounce`] does and each group its links reach, the declaration standing where it
    /// was told before. A destination's refusal is that destination's, and fails a client's
    /// operation whole as [`Self::announce`] says, and answers as it does.
    fn announce_again(
        &mut self,
        declared: DeclaredRow,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

    /// The key expression `declared` names, which stands told, is declared again: whether a
    /// client's link refused it, as [`Self::announce`] answers. Where the session tells such a key
    /// again (`redeclared-key-announce`), what is refused is that send, as zenoh-pico's client
    /// answers it (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _z_send_declare(zn, &n_msg);`).
    /// Elsewhere nothing is sent where the link took the key; one it was owed for want of room is
    /// written with this decision, so a link that fails it refuses this declaration, no peer holding
    /// the key.
    fn declared_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> bool;

    /// Hand the declaration `declared` names to the operation's rows (`Legs::makes`), which each
    /// face is written straight ([`Self::tell_made_faces`]); where the operation keeps none, or no
    /// more, every face is marked as owed it. Whether a face is told it: one that tells none
    /// ([`Self::tells_no_face`]) is no row of the operation's, and no face is walked for it.
    #[cfg(not(wz_told_at_once))]
    fn hand_declared(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> bool;

    /// Hand the retraction of `row`, which the operation let go of, to its rows as
    /// [`Self::hand_declared`] hands a declaration: nothing of a row no face was told. What each
    /// row's going ends with, whatever else tells of it.
    #[cfg(not(wz_told_at_once))]
    fn hand_gone(&mut self, row: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>);

    /// The entity `row` goes, or is told no more: each group a member's answer may have named it to while
    /// it was owed its declaration (`GroupFace::answered_untold`) is held as told it, so it is owed its
    /// end. Before the row leaves its slot; nothing of a row `word` names no more.
    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn hold_answered(&mut self, row: DeclaredRow, word: Option<u64>);

    /// Every row that went was handed ([`Self::hand_gone`]): no face marked as owed nothing was told
    /// a row whose retraction it has not taken. Asked once an operation told its rows.
    #[cfg(all(test, not(wz_told_at_once)))]
    fn assert_goings_handed(&self);

    /// Whether the declaration `declared` names, of a key expression or a write filter, tells none
    /// of the faces that are up anything: a filter that asks the peers nothing, and a key every
    /// node holds the id of where each of those faces names keys by such ids. A face that comes up
    /// later is asked in its replay.
    #[cfg(not(wz_told_at_once))]
    fn tells_no_face(&self, declared: DeclaredRow) -> bool;

    /// Tell each face that came up the rows of `made`, which hold none after: straight where the
    /// face takes changes, its replay is done and it is owed nothing, so nothing it was not told
    /// goes ahead of them, through the link `lend` lends for a call of [`Self::tell_made`]; any
    /// other face, and one `lend` answers `None` for, is marked as owed them. A row is told to a
    /// face, or marked owed to it, before the session's lock is let go of, so a link that ends
    /// later leaves none told that its peer never took. Whether a link refused the change whose refusal is
    /// the operation's answer (`Made::whole`).
    #[cfg(not(wz_told_at_once))]
    fn tell_made_faces(
        &mut self,
        made: &mut Made,
        lend: impl FnMut(&mut Self, usize, &Made) -> Option<bool>,
    ) -> bool;

    /// Tell the face at `at` the rows of `made` over its link, in their order, each change asked for
    /// room once: a key expression and the entity made on it in one frame where the link holds
    /// both, and so an entity's retraction and that of the key expression that went with it. A
    /// retraction is told a face that was told its row. The rows its link did not take are marked owed. Whether the link refused the
    /// change whose refusal is the operation's answer (`Made::whole`): one of a declaration's, or
    /// the retraction an undeclaration answers for. `about` is the key of the operation's
    /// declaration (`Legs::about`), which a row told as it was made is named by
    /// (`MadeRows::said`); any other is read.
    #[cfg(not(wz_told_at_once))]
    fn tell_made(&mut self, at: usize, made: &Made, about: &str, over: MadeOver<'_, C, L>) -> bool;

    /// Mark the face at `at` as owed the rows of `made` from the `from`th on.
    #[cfg(not(wz_told_at_once))]
    fn owe_made(&mut self, at: usize, made: &Made, from: usize);

    /// Whether a declaration made now is told to anyone: a face is up or a group is joined. While
    /// none is, a declaration is its row alone, which the replay tells each face as its link comes
    /// up and each group as it is joined. A build that tells each change as it is made keeps no set
    /// of the faces up, and finds them as it tells.
    fn hears_declarations(&self) -> bool;

    /// Tell each group the declaration `declared` names reaches of it, in the group's own words.
    ///
    /// Each of them is held as told it, as a face is (`RowTold`): the row's going is owed to it from then
    /// on (`tell_group_ends`). One with no room for it is not, and nor is one owed what it was never
    /// told, which is told that first and this behind it, here where it has room
    /// (`GroupFace::tell_held`).
    #[cfg(not(wz_told_at_once))]
    fn tell_groups_declared(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>);

    /// Hold each group `links` reach as told the declaration `declared` names, but one owed what it was
    /// never told, this declaration among it (`GroupFace::holds_back`).
    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn note_on_groups(&mut self, declared: DeclaredRow, links: RowLinks);

    /// Hold the group whose face lies at `at`, `group` of the session's, as told every declaration that
    /// stands and reaches it, as its members come to be able to hear the session: one older than the
    /// join is told by no announcement, but a member that asks is answered it, and is owed its end. What
    /// the session asks of the group is held as told to nobody, and asked next (`GroupFace::tell_held`).
    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn hold_on_group(&mut self, at: usize, group: super::group::NthGroup);

    /// Tell each group owed what it was never told all of that, by a try of its row's send place and
    /// offered at once (`GroupFace::tell_held`). What is left stays its row's next walk's.
    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn tell_groups_held(&mut self);

    /// Count lost what each group was never told of the declarations and of its ends, as the session
    /// closes (`GroupFace::count_untold`): what they come to.
    #[cfg(all(feature = "group", feature = "link-facts"))]
    fn count_untold_groups(&mut self) -> wz_session_core::link::NeverLeft;

    /// Count lost the declaration of the entity `row`, which goes with the released session, for each link
    /// that stands still and whose peer was never told it: another thread holds the place of such a link,
    /// and finds the row gone as it ends it (`Session::count_what_stays`). What its bytes would have been
    /// on that link its holder alone could say, so none are counted.
    #[cfg(all(wz_close_hands_on, feature = "link-facts", not(wz_told_at_once)))]
    fn count_untold_links(&mut self, row: DeclaredRow);

    /// Owe the peer of each face the declaration `declared` names again: how many faces that are
    /// up its links admit, which the one writer of what a face is owed writes it to. Refused for a
    /// row that no longer stands.
    fn reannounce(
        &mut self,
        declared: DeclaredRow,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Result<usize, wz_capi_port::RedeclareRefusal>;

    /// [`Self::reannounce`] of any declaration that stands, a key expression's among them, the
    /// caller having found it standing: how many links took it.
    fn tell_faces_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> usize;

    /// Have the face at `at` told all it is owed of the declarations before what follows it: whether
    /// it is to be written now, with no turn of its replay waited for. Where the session is paced the
    /// replay under way keeps its turns, whose bursts are what the peer has room for, and the answer
    /// waits behind the last of them (`Self::answer_waits_until`). What an Interest of its peer asks before its answer, which
    /// names each declaration that stands: one named there that the tables hold as untold would be
    /// retracted to nobody as it goes. Nor does the answer count as its telling. zenoh-pico hands a
    /// declaration that carries an Interest's id to that Interest alone
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `if (interest_id.has_value && interest_id.value != 0 && interest_id.value != _Z_RC_IN_VAL(intr)->_id) {`),
    /// so its write filters older than the link learn it from the replay, and zenoh keeps no token
    /// that answers an Interest in what stands alone
    /// (`zenoh/src/net/routing/dispatcher/token.rs` @ `if interest.mode.is_future() {`).
    #[cfg(feature = "interest-answer")]
    fn owe_at_once(&mut self, at: usize) -> bool;

    /// Whether the peer of the face at `at` is still to be told what goes before an answer
    /// ([`Self::owe_at_once`]): a paced replay goes on, the link had no room, or another send held it.
    #[cfg(feature = "interest-answer")]
    fn owes_before_answer(&self, at: usize) -> bool;

    /// The time the answer owed the peer of the face at `at` waits for, in milliseconds on the
    /// session's clock: the next turn of the paced replay it stands behind, or its own next turn,
    /// where the interval's burst is spent. `None` where it waits for no time.
    #[cfg(feature = "interest-answer")]
    fn answer_waits_until(&self, at: usize) -> Option<u64>;

    /// What an answer to the peer of the face at `at` may tell now: what the last turn of the
    /// replay and the answers before it left of the pace's burst, or all of it.
    #[cfg(feature = "interest-answer")]
    fn answer_turn(&self, at: usize) -> AnswerTurn;

    /// Answers to the peer of the face at `at` left `left` of the turn [`Self::answer_turn`] gave.
    #[cfg(feature = "interest-answer")]
    fn answers_left(&mut self, at: usize, left: AnswerTurn);

    /// How many replies more of an answer its maker goes on with may be sent the group at `at` now: what
    /// the answers before it left of the pace's burst, or all of it. `None` where no pace holds them: the
    /// session's replays are told at once, or a link stands at `at`, whose room its answers wait for.
    #[cfg(wz_replies_paced)]
    fn replies_left(&self, at: usize) -> Option<usize>;

    /// `told` replies of the interval under way were sent the group at `at`, of which its answers had
    /// [`Self::replies_left`]; `None` where its socket had no room for one, which ends that interval's.
    #[cfg(wz_replies_paced)]
    fn replies_told(&mut self, at: usize, told: Option<usize>);

    /// When the answers to the group at `at` go on, in milliseconds on the session's clock: `None` where
    /// they wait for no time.
    #[cfg(wz_replies_paced)]
    fn replies_wait_until(&self, at: usize) -> Option<u64>;

    /// Tell the peer of every link that is up the declaration of the entity `row` names ahead of
    /// what else the link's replay tells, so a message sent after this finds it told: a face the
    /// replay has told it, or that is told each change as it is made, is told nothing here. A link
    /// with no room for it keeps the face owing (`Self::owing_faces`), and what is sent on that
    /// face waits for it as for room; its replay tells it no more. Where the tables keep nothing of
    /// what a face was told (`at_once`), the replay tells it again in its place.
    #[cfg(feature = "replay-cache")]
    fn tell_ahead(
        &mut self,
        row: DeclaredRow,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Result<(), wz_capi_port::RedeclareRefusal>;

    /// The declaration `row` named was removed: tell `gone`, its retraction when there is one, to the
    /// face and to each group the links of `on` (the declaration's, read while it stood) reach,
    /// through `legs`, in a build that keeps nothing of what its peers were told (`at_once`). In every
    /// other the row that went owes it to each it was told to ([`Self::hand_gone`],
    /// `Session::tell_groups_ends`). Call it once, after the row went: a send then
    /// finds none of the session's tables borrowed.
    #[cfg(wz_told_at_once)]
    fn retract(
        &mut self,
        row: DeclaredRow,
        gone: Option<Delta<'_>>,
        on: ToldOn,
        legs: &mut Legs<'_, C, L, Abi>,
    );

    /// Tell `change` to each group `links` reach, in the group's own words, through `legs`
    /// (`Legs::tell_group`): the one walk of the groups for every change, one entry of a plan
    /// shared among them. Whether one of them was not told it for what it is owed ahead of it
    /// (`GroupFace::holds_back`): it is told it behind that.
    #[cfg(feature = "group")]
    fn tell_groups(
        &self,
        change: &Delta<'_>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool;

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

    /// Set every face's replay to owe its peer nothing, and the session's gossip to owe no face a
    /// list: the router, made under this hold, tells each face's peer what the session declares
    /// and gossips (`EngineHalf::speaks_on_faces`).
    #[cfg(feature = "router")]
    fn quiet_replays(&mut self);

    /// What the peer of the face at `at` holds of the session, as it was told it: the entities, the
    /// interests asked of it, and whether it was told the end of the session's initial
    /// declarations, for the router that goes on from it (`FaceRouter::go_on_from`).
    #[cfg(feature = "router")]
    fn held_by_peer(&self, at: usize) -> wz_router_core::router_forward::HeldByPeer;

    /// The link of the face at `at` has been established: begin to tell its peer what the session
    /// holds, and send the first turn of it through `legs` ([`Self::transfer`]); what that turn
    /// leaves of the link. A build that writes plans begins the replay under the lock and makes the turn apart
    /// (`Session::replay_face`).
    #[cfg(not(wz_plans))]
    fn begin_replay(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd;

    /// Set the replay of the face at `at` to tell its peer, from `now_ms` on, everything the
    /// session holds, its first turn due at once: what is declared or retracted before it runs is
    /// that turn's to tell, not the operation's.
    fn start_replay(&mut self, at: usize, now_ms: u64);

    /// [`Self::start_replay`], answering the replay it set: `None` where the face holds no link,
    /// or where the session does not speak on its faces.
    fn started_replay(&mut self, at: usize, now_ms: u64) -> Option<&mut Replay>;

    /// One turn of the state transfer the face at `at` is owed, at `now_ms`, through `legs`,
    /// when one is due ([`Self::tell_owed`]): the declarations the face is owed, then, once none is
    /// left, the `DeclareFinal` of the initial interest when the link owes it, as upstream's peer
    /// ends what it propagates to a new face with it. With no pace the one turn is all of them, as
    /// upstream's reopen sends its whole cache of declarations (see the module's note); under a
    /// pace it is a burst, and the next is an interval away. What the turn leaves of the link:
    /// [`TurnEnd::EndsLink`] when the transfer was given up on a refused send, at once without a
    /// pace or when the pace says so, which the caller answers by ending the link, as the reopen
    /// clears a transport it could not send a declaration over.
    fn transfer(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd;

    /// The link of the face at `at` has just come up, its peer met as `peer_hat` says
    /// (`SessionLinkActions::meets_remote_as_peer_hat`, read off the link as it came up): start
    /// its replay at `now_ms` ([`Self::start_replay`]), owing its peer the `DeclareFinal` of the
    /// initial interest once the replay has told it everything when the session's rule tells that
    /// link so (`CoopConfig::initial_final`, as the open settled it) and the session's
    /// `initial-push-remote` pushes to that remote (`InitialPushRemote::pushes_to`): the peer
    /// hat's north-bound peer alone under zenoh's value, any remote whose role arrived under
    /// zenoh-pico's. A client session and a remote whose role never arrived are owed none.
    #[cfg(wz_initial_final)]
    fn start_link_replay(&mut self, at: usize, now_ms: u64, peer_hat: Option<bool>);

    /// Write the face at `at` what it is owed of the declarations (`SessionTables::next_owed`),
    /// where the tables keep what each face was told, at `now_ms`, read off the session's clock
    /// where it is `None` and the face's replay is under way: each change sent over `reach`
    /// ([`Reach::send`]). A face whose replay is under way is written its turn when one is due, at the replay's pace, the end
    /// of the transfer after the last of it; one whose replay is done is written all it is owed.
    /// What the link has no room for stays owed, and so does what it refused, but a refusal
    /// excludes the face where a refusal excludes, ends a paced turn as a refused turn does, and
    /// is the face's miss otherwise, unless it is of `whole`, the change whose refusal is the
    /// operation's answer, whose declaration the operation takes back. A link a replay is given up on is ended here. A refusal by a stream whose sends had ended, its writer
    /// gone, gives the face's replay up and leaves the link to its receive, nothing more owed over
    /// it.
    #[cfg(not(wz_told_at_once))]
    fn tell_owed(
        &mut self,
        at: usize,
        now_ms: Option<u64>,
        reach: &Reach<'_, C, L>,
        whole: Option<Owed>,
    ) -> OwedTurn;

    /// The changes of [`Self::tell_owed`] written to the face's link: what the walk came to, for
    /// [`Self::settle_owed`]; `None` where the write stops with nothing to settle, the face owed as
    /// it was.
    #[cfg(not(wz_told_at_once))]
    fn walk_owed(
        &mut self,
        at: usize,
        now_ms: Option<u64>,
        reach: &Reach<'_, C, L>,
        whole: Option<Owed>,
    ) -> Option<OwedWalked>;

    /// Hold the other sends of the face at `at` behind the tokens a walk of it left untold, if it left
    /// any, as they were held before the walk let them go for its own.
    #[cfg(all(not(wz_told_at_once), wz_tokens_first))]
    fn hold_behind_tokens(&mut self, at: usize, reach: &Reach<'_, C, L>);

    /// Send the face at `at` all it is owed of the declarations over `actions`, whose sends go nowhere
    /// (`LinkTx::sends_nowhere`), as its session closes: each counted, whatever its replay's pace and
    /// whether its stream refused one before.
    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    fn send_owed_nowhere(&mut self, at: usize, actions: &super::LinkHandle<C, SinkOf<L>>);

    /// How many messages the face at `at` is owed of the declarations, each held as told from then on:
    /// what [`Self::send_owed_nowhere`] counts on the link, for one whose place another holds.
    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    fn count_owed(&mut self, at: usize) -> u32;

    /// Have the face at `at` owed again all it was not told of the declarations, whatever its replay's
    /// pace and whether its stream refused one before: whether there is such a face for the session to
    /// tell.
    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    fn owes_again(&mut self, at: usize) -> bool;

    /// What [`Self::walk_owed`] left settled, in the same hold of the session: the end of the
    /// transfer sent behind the last change, the frame the changes wait in let go, a refusal
    /// answered, and the tables' mark of the face.
    #[cfg(not(wz_told_at_once))]
    fn settle_owed(
        &mut self,
        at: usize,
        reach: &Reach<'_, C, L>,
        whole: Option<Owed>,
        walked: &OwedWalked,
    ) -> OwedTurn;

    /// Tell every face the operation's rows ([`Self::tell_made_faces`]), through `legs`: whether a
    /// link refused the change whose refusal is the operation's answer.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    fn tell_rows(&mut self, legs: &mut Legs<'_, C, L, Abi>) -> bool;

    /// [`Self::tell_owed`] of every face, through `legs`: whether a link refused the change whose
    /// refusal is the operation's answer. A face the operation's own message was held back from (`Legs::own`)
    /// is written what it is owed waiting for its link's room, as the message waits, then the
    /// message.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    fn tell_owed_faces(&mut self, legs: &mut Legs<'_, C, L, Abi>) -> bool;

    /// The faces that are up and owed something still ([`Self::owes_changes`]), but for those whose
    /// replay waits for the time of its next turn: what the session's reader writes once their links
    /// have room. Found among the faces the tables mark as owed (`SessionTables::next_owing_face`)
    /// alone: a face is marked as the declarations change, as its link comes up, and while its replay
    /// owes a turn or its end, so no other face can owe. The mark of a place that holds no face is
    /// taken off on the way.
    #[cfg(not(wz_told_at_once))]
    fn owing_faces(&mut self) -> super::ToldFaces;

    /// Whether the face at `at` is up, takes changes and is owed something of the declarations: a
    /// turn of a replay under way, a change, or the end of its transfer. None is once the engine's
    /// router speaks for the session (`EngineHalf::speaks_on_faces`). Read off that face's place
    /// alone, with no reach of a face to change it.
    #[cfg(not(wz_told_at_once))]
    fn owes_changes(&self, at: usize) -> bool;

    /// Have the other sends of the link of the face at `at`, which has just come up, stand behind
    /// the tokens its peer is to be told ([`Self::sends_first_at`]): a session that holds none, or
    /// whose router tells the peer for it, holds nothing back.
    #[cfg(wz_tokens_first)]
    fn owe_tokens_first(&mut self, at: usize);

    /// Whether the sends of the link of the face at `at` stand behind what its peer is told first,
    /// not taken by the link yet (`SessionLinkActions::hold_sends`): the topology list, by which the
    /// peer judges what the session forwards, or the tokens of a link that came up, by which it
    /// knows whose values it reads.
    #[cfg(wz_holds_sends)]
    fn sends_first_at(&self, at: usize) -> bool;

    /// A send met the hold of the link of the face at `at`: whether it stands behind anything
    /// ([`Self::sends_first_at`]), the tokens it stands behind told ahead of the replay's turns by the
    /// face's next write from here on.
    #[cfg(wz_holds_sends)]
    fn ask_first(&mut self, at: usize) -> bool;

    /// What the sends of the link of the face at `at`, which stood behind its tokens as a walk of what
    /// it is owed began, stand behind after it: the tokens still untold, one the link lost again
    /// among them.
    #[cfg(wz_tokens_first)]
    fn tokens_left_at(&mut self, at: usize);

    /// Whether the link of the face at `at` begins no chain of fragments now: the session tells it
    /// its declarations and it owes its peer the end of those of its coming up, before which a peer
    /// may take a fragment for a fault.
    #[cfg(wz_holds_chains)]
    fn holds_chains(&self, at: usize) -> bool;

    /// When the peer of the face at `at`, which owes it the end of its declarations
    /// ([`Self::holds_chains`]), was last told one, where its link takes none now: `None` while
    /// each turn of the replay tells it some. A face that went was told none.
    #[cfg(wz_holds_chains)]
    fn stalled_since_ms(&self, at: usize) -> Option<u64>;

    /// Whether the face at `at` is up and takes changes of the declarations
    /// ([`Self::owes_changes`]), and, of such a face, whether it is owed something.
    #[cfg(not(wz_told_at_once))]
    fn takes_changes(&self, at: usize) -> Option<bool>;

    /// Whether a message to the face at `at` may name the key expression declaration `id`: the
    /// face's link was told that declaration, or tells none of it. `0` names the key whole, and a
    /// face owed nothing (`Self::owes_changes`) was told every declaration its link takes. A face
    /// whose replay has not reached the declaration yet, or whose link had no room for it, is
    /// not, so its peer, which resolves the id against what that one link told it, cannot read
    /// the message: zenoh-pico pushes a new peer every declaration before anything names one
    /// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
    /// `(void)_z_interest_push_declarations_to_peer(_z_transport_common_get_session(&ztu->_common), (void *)new_peer);`).
    /// What a put and a get's request read of every face at once (`Self::names_everywhere`).
    #[cfg(all(not(wz_told_at_once), any(feature = "push", feature = "query")))]
    fn names_on(&self, at: usize, id: ExprId) -> bool;

    /// Whether a message to every face may name the key expression declaration `id`
    /// (`Self::names_on` of each): the one rule a put and a get's request read before they name a
    /// declaration, whose key goes to every face alike, by `id` only then and whole otherwise,
    /// waiting for no replay. A session that keeps nothing of what its peers were told
    /// (`wz_told_at_once`) holds it only while no face's replay is under way
    /// (`Self::told_every_link`). A face whose link was told nothing yet holds its peer's reading
    /// to the whole key, as zenoh names a message on each face by the declaration that face holds
    /// (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`). Its answer for `0`, which
    /// names no declaration, is not read: such a key goes whole either way.
    #[cfg(any(feature = "push", feature = "query"))]
    fn names_everywhere(&self, id: ExprId) -> bool;

    /// Whether every face that is up and that `reach` takes a put or a get to was told the key
    /// expression declaration `declared` names, where it is told by match
    /// (`SessionTables::matched_at`): what both read beside [`Self::names_everywhere`], as a face owes nothing of such a declaration
    /// its peer declared nothing for. Always where it is told on every link.
    #[cfg(any(feature = "push", feature = "query"))]
    fn names_to(
        &self,
        declared: wz_session_core::session_tables::KeyexprRef,
        reach: &super::Reach<'_>,
    ) -> bool;

    /// Whether the peer of every face was told every declaration the session holds: no face's
    /// replay is under way, read off the faces. A session that keeps nothing of what its peers
    /// were told (`wz_told_at_once`) names the key of a put and of a get by a declaration only
    /// while it holds, and whole otherwise: a peer not told the id yet cannot read it.
    fn told_every_link(&self) -> bool;
}

/// Hold `change`, what the declaration `row` names was told as with no look at its row
/// (`MadeSays::said`), and `on`, the links it was told on, to what its row says.
#[cfg(test)]
#[track_caller]
fn assert_said<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    row: DeclaredRow,
    on: ToldOn,
    change: &Delta<'_>,
) {
    let read = tables.declared_as::<Delta<'_>>(row, Telling::AsMade);
    assert_eq!(read.as_ref(), Some(change), "what {row:?} is told as");
    assert_eq!(
        tables.told_on(row),
        Some(on),
        "the links {row:?} is told on"
    );
}

/// Whether the session whose table `faces` is joined a group.
#[cfg(any(not(wz_told_at_once), feature = "shared-key-ids"))]
#[inline(always)]
pub(super) fn joins_a_group<
    C: ClockSource + 'static,
    L: CoopLinks + 'static,
    Abi: EngineCallbacks,
>(
    faces: &super::FaceTable<super::FaceRec<C, L, Abi>>,
) -> bool {
    #[cfg(feature = "group")]
    {
        crate::engine::groups_of(faces).joins().next().is_some()
    }
    #[cfg(not(feature = "group"))]
    {
        let _ = faces;
        false
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Replays<L, C, Abi> for EngineState<L, C, Abi>
{
    #[cfg(any(feature = "query", wz_plans))]
    fn exclude_refused_now(&mut self, at: usize) {
        #[cfg(feature = "declaration-refusal-excludes")]
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            if let Some(wire) = face.link.wire() {
                exclude_refusing(&face.replay, &wire);
            }
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        let _ = at;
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
            .filter(|(_, held)| !held.replay.admits_changes())
            .count()
    }

    // Told off the one read of its row, the faces and then the groups.
    #[cfg(wz_told_at_once)]
    #[inline(never)]
    fn announce(
        &mut self,
        declared: DeclaredRow,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        let tables = super::tables(&self.app);
        let Some(change) = tables.declared_as::<Delta<'_>>(declared, Telling::AsMade) else {
            return false;
        };
        self.tell_declared(
            declared,
            tables.told_on(declared),
            #[cfg(feature = "group")]
            tables.links_of(declared),
            &change,
            whole,
            legs,
        )
    }

    // Out of line: a key step's rows, the entity's and a row read again are told by this one body.
    #[cfg(wz_told_at_once)]
    #[inline(never)]
    fn tell_declared(
        &self,
        declared: DeclaredRow,
        on: Option<ToldOn>,
        #[cfg(feature = "group")] links: RowLinks,
        change: &Delta<'_>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        let refused = on.is_some_and(|on| at_once::tell(self, declared, on, change, legs));
        let failed = whole && self.engine.fails_whole(refused);
        #[cfg(feature = "group")]
        if !failed {
            let _ = self.tell_groups(change, links, legs);
        }
        failed
    }

    // Out of line: a key's row and its entity's, and each kind of declaration, are told by this one
    // body, what the row says laid out once.
    #[cfg(wz_told_at_once)]
    #[inline(never)]
    fn announce_made(
        &mut self,
        declared: DeclaredRow,
        says: Option<&MadeSays>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        let Some((on, change)) = says.and_then(|says| says.said::<Delta<'_>>(declared, legs.key))
        else {
            return self.announce(declared, whole, legs);
        };
        #[cfg(test)]
        assert_said(super::tables(&self.app), declared, on, &change);
        self.tell_declared(
            declared,
            Some(on),
            #[cfg(feature = "group")]
            on.links(),
            &change,
            whole,
            legs,
        )
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    fn announce_made(
        &mut self,
        declared: DeclaredRow,
        says: Option<&MadeSays>,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        if let Some(says) = says {
            legs.say(says);
        }
        self.announce(declared, whole, legs)
    }

    // Out of line where groups are told: a key step's rows and the entity's are told by this one
    // body, the groups' telling laid out once.
    #[cfg(not(wz_told_at_once))]
    #[cfg_attr(feature = "group", inline(never))]
    fn announce(
        &mut self,
        declared: DeclaredRow,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        // The groups were told a key told by match with the first link that was: asked where the
        // operation does not know it was told none before (`Legs::judged`).
        #[cfg(feature = "group")]
        let groups_know = {
            let tables = super::tables(&self.app);
            tables.tells_by_match()
                && !legs.names_to_all()
                && declared.table == DeclaredTable::Keyexprs
                && !tables.told_to(declared).is_empty()
        };
        #[cfg(not(feature = "group"))]
        let groups_know = false;
        let handed = self.hand_declared(declared, legs);
        // One no face is told is refused by none, and what the operation declared before it is
        // written before the operation ends.
        if (handed || legs.made_some()) && self.engine.fails_whole(whole) {
            // Its write, and what a link's refusal of it comes to, is the operation's once it has
            // decided, so what it was decided in lies under no send.
            legs.fails_whole_at_write(declared);
            #[cfg(not(wz_plans))]
            if legs.left_view() {
                return true;
            }
        }
        if !groups_know {
            self.tell_groups_declared(declared, legs);
        }
        false
    }

    fn declared_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> bool {
        if super::tables(&self.app).tells_again() {
            return self.announce_again(declared, true, legs);
        }
        // A link told each change as it is made is owed none.
        #[cfg(wz_told_at_once)]
        {
            false
        }
        // The plan's write finds the refusal, after the lock.
        #[cfg(all(wz_plans, not(wz_told_at_once)))]
        {
            if self.engine.fails_whole(true) {
                legs.fails_whole_at_write(declared);
            }
            false
        }
        // What the link was owed was written before this decision.
        #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
        {
            self.engine.fails_whole(legs.link_failed)
        }
    }

    #[cfg(wz_told_at_once)]
    #[inline(always)]
    fn announce_again(
        &mut self,
        declared: DeclaredRow,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        self.announce(declared, whole, legs)
    }

    #[cfg(not(wz_told_at_once))]
    fn announce_again(
        &mut self,
        declared: DeclaredRow,
        whole: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        self.tell_faces_again(declared, legs);
        if self.engine.fails_whole(whole) {
            legs.fails_whole_at_write(declared);
            // One the link was owed was written before this decision.
            #[cfg(not(wz_plans))]
            if legs.link_failed {
                return true;
            }
        }
        self.tell_groups_declared(declared, legs);
        false
    }

    // Laid out in `announce`, which each declaration runs, and in the one body that tells a
    // declaration again.
    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    fn hand_declared(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> bool {
        // The router tells the faces' peers what the session declares.
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return false;
        }
        if self.tells_no_face(declared) {
            return false;
        }
        if legs.makes(Owed::Declared(declared)) {
            return true;
        }
        // A face owed one of the operation's rows is written none of them straight, so they still
        // go out in their order.
        let tables = super::tables_mut(&mut self.app);
        let up = tables.up_faces();
        tables.owe(Owed::Declared(declared), &up);
        true
    }

    #[cfg(all(test, not(wz_told_at_once)))]
    fn assert_goings_handed(&self) {
        let tables = super::tables(&self.app);
        for (at, face) in self.faces.placed() {
            if self.takes_changes(at) != Some(false) {
                continue;
            }
            let face = super::FaceRec::told_face(face);
            let mut said: Option<Delta<'_>> = None;
            let owed = tables.next_owed(at, face, Telling::AsMade, &mut 0, &mut said);
            assert!(
                !matches!(owed, Some(Owed::Retraction(_))),
                "the face at {at} is marked as owed nothing, and was told a row that went: {owed:?}"
            );
        }
    }

    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn hold_answered(&mut self, row: DeclaredRow, word: Option<u64>) {
        let tables = super::tables_mut(&mut self.app);
        let groups = crate::engine::groups_of(&self.faces).joins();
        for group in groups.filter(|group| group.answered_untold()) {
            let entity = matches!(
                row.table,
                DeclaredTable::Subscribers | DeclaredTable::Queryables | DeclaredTable::Tokens
            );
            let stands = word.is_none_or(|word| tables.row_of_entity_word(word).is_ok());
            if entity && stands && link_sets::reaches_group(tables.links_of(row), group.nth()) {
                tables.settle_owed(group.at(), Owed::Declared(row));
            }
        }
    }

    // Out of line: a row's going and that of the key expression it let go of hand theirs by it.
    #[cfg(not(wz_told_at_once))]
    #[inline(never)]
    fn hand_gone(&mut self, row: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) {
        let tables = super::tables_mut(&mut self.app);
        let gone = Owed::Retraction(row);
        // What a face still owed the row may have been told of it is the answers of its peer's
        // Interests, whose ends no row owes.
        #[cfg(feature = "interest-answer")]
        if matches!(
            row.table,
            DeclaredTable::Subscribers | DeclaredTable::Queryables
        ) {
            let told = tables.told_to(row);
            let mut from = 0;
            while let Some(at) = tables.next_owing_face(from) {
                from = at.saturating_add(1);
                if told.has(at) {
                    continue;
                }
                if let Some(face) = self.faces.face_mut(at) {
                    face.replay.unsettled = true;
                }
            }
        }
        if !tables.owes_retraction(row) {
            return;
        }
        // The close tells no peer of a row it takes, so no link that outlives the row owes its going: one
        // whose place another thread holds still says what it was owed before, and nothing of this.
        if self.engine.released {
            tables.untell(row);
        } else if !legs.makes(gone) {
            let told = tables.told_to(row);
            tables.owe(gone, &told);
        }
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    fn tells_no_face(&self, declared: DeclaredRow) -> bool {
        let may = match declared.table {
            // A session that holds no dictionary has declared no key of one.
            #[cfg(feature = "shared-key-ids")]
            DeclaredTable::Keyexprs => super::tables(&self.app).shared_key_ids().is_some(),
            DeclaredTable::Interests => true,
            // An entity's links are asked of each face as it is told it.
            _ => false,
        };
        if !may {
            return false;
        }
        let tables = super::tables(&self.app);
        tables.told_on(declared).is_none_or(|on| {
            on.held_by_all()
                && !tables.up_faces().places().any(|at| {
                    self.faces
                        .face(at)
                        .is_some_and(|face| super::FaceRec::told_face(face).hears(on))
                })
        })
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    fn tell_made_faces(
        &mut self,
        made: &mut Made,
        mut lend: impl FnMut(&mut Self, usize, &Made) -> Option<bool>,
    ) -> bool {
        if made.is_empty() {
            return false;
        }
        let mut refused = false;
        for at in super::tables(&self.app).up_faces().places() {
            let lent = match self.takes_changes(at) {
                Some(false) => lend(self, at, made),
                _ => None,
            };
            match lent {
                Some(whole) => refused |= whole,
                None => self.owe_made(at, made, 0),
            }
        }
        made.take_rows();
        refused
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(never)]
    fn tell_made(&mut self, at: usize, made: &Made, about: &str, over: MadeOver<'_, C, L>) -> bool {
        #[cfg(wz_plans)]
        let reach = &Reach::Lent(over);
        #[cfg(not(wz_plans))]
        let reach = over;
        #[cfg(feature = "interest-answer")]
        let asks = self.engine.asks_faces();
        let tables = super::tables_mut(&mut self.app);
        // Where one face stands alone, what the peers answered for the key is what that face does.
        let answered =
            made.met.get() && tables.tells_by_match() && self.faces.taken().nth(1).is_none();
        let Some(face) = self.faces.face_mut(at) else {
            cold_path();
            return false;
        };
        let Some(wire) = face.link.wire() else {
            cold_path();
            return false;
        };
        let told_face = super::FaceRec::told_face(face);
        #[cfg(all(feature = "session-counts", feature = "link-loss-detail"))]
        face.facts.declare_to();
        let peer_asks = face.replay.asks();
        let Some(first) = made.row(0) else {
            return false;
        };
        let mut offer = Offer {
            reach,
            wire: &wire,
            push_id: PushId::NONE,
            #[cfg(feature = "interest-answer")]
            asks: told_as_asked(asks, face.facts.get()),
            at,
            row: &mut face.row,
            owed: false,
            sends_ended: false,
            #[cfg(feature = "interest-answer")]
            took_any: false,
        };
        let mut walk = MadeWalk {
            made,
            about,
            face: told_face,
            asks: peer_asks,
            from: 0,
            told: first,
            answered,
            holds_key: made.named.get(),
            pairs: KEY_BESIDE,
            unsent: false,
        };
        let ended = loop {
            let read: &super::CoopTables<Abi> = tables;
            let (mut key, mut said) = (None::<KeyBeside<'_>>, None::<Delta<'_>>);
            let next = walk.next(read, &offer, &mut key, &mut said);
            let wrote = match (next, &mut said) {
                (MadeNext::Send, Some(change)) => {
                    offer.change_made(read, change, key.as_ref(), over)
                }
                (MadeNext::Is(wrote), _) => wrote,
                _ => return walk.unsent,
            };
            let paired = key.is_some();
            if !walk.took(tables, at, wrote, paired, offer.sends_ended) {
                break wrote;
            }
        };
        let (whole, from) = (walk.whole(), walk.from);
        // What the link did not take is the reader's to write once the link has room, or to end.
        self.engine.transport.links.moved();
        let sends_ended = offer.sends_ended;
        // A retraction a standing link lost is owed still, and no refusal.
        let refused = ended != Wrote::NoRoom
            && (matches!(whole, Some(Owed::Declared(_))) || !offer.reach.lost_alone(offer.wire));
        // A stream whose sends ended is told nothing more, and its receive ends it.
        if sends_ended {
            face.replay.discard();
            face.replay.sends_ended();
            return made.whole.is_some();
        }
        #[cfg(feature = "declaration-refusal-excludes")]
        if refused && !matches!(whole, Some(Owed::Declared(_))) {
            exclude_refusing(&face.replay, &wire);
        }
        self.owe_made(at, made, from);
        refused && whole.is_some()
    }

    #[cfg(not(wz_told_at_once))]
    #[cold]
    #[inline(never)]
    fn owe_made(&mut self, at: usize, made: &Made, from: usize) {
        let mut face = super::ToldFaces::NONE;
        face.set(at);
        for row in (from..).map_while(|place| made.row(place)) {
            super::tables_mut(&mut self.app).owe(row, &face);
        }
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    fn hears_declarations(&self) -> bool {
        #[cfg(feature = "group")]
        if joins_a_group(&self.faces) {
            return true;
        }
        !super::tables(&self.app).up_faces().is_empty()
    }

    #[cfg(wz_told_at_once)]
    #[inline(always)]
    fn hears_declarations(&self) -> bool {
        true
    }

    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn note_on_groups(&mut self, declared: DeclaredRow, links: RowLinks) {
        let tables = super::tables_mut(&mut self.app);
        let groups = crate::engine::groups_of(&self.faces).joins();
        let groups = groups.filter(|group| link_sets::reaches_group(links, group.nth()));
        for group in groups.filter(|group| !group.holds_back()) {
            tables.settle_owed(group.at(), Owed::Declared(declared));
        }
    }

    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn hold_on_group(&mut self, at: usize, group: super::group::NthGroup) {
        let reach = AnswerReach::Group(group);
        let tables = super::tables_mut(&mut self.app);
        let mut from = 0;
        loop {
            let mut said: Option<Delta<'_>> = None;
            let Some(row) = reach.next_told(tables, &mut from, ToldPasses::EVERY, &mut said) else {
                return;
            };
            if said.is_some_and(|change| groups_hold(&change)) {
                tables.settle_owed(at, Owed::Declared(row));
            }
        }
    }

    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    #[cold]
    #[inline(never)]
    fn tell_groups_held(&mut self) {
        let tables = super::tables_mut(&mut self.app);
        let groups = crate::engine::groups_of(&self.faces).joins();
        for group in groups.filter(|group| group.holds_back() && !group.has_ended()) {
            // An end is told behind each declaration decided before it, which the group's row's walk
            // sees to (`GroupNotes::tell_untold`).
            let ends = tables.next_retraction(group.at(), &mut None::<Delta<'_>>);
            if ends.is_none() {
                // SAFETY: the session's lock is held for as long as its state is lent, past this try.
                let key = unsafe { super::direct::PlaceKey::held() };
                group.tell_now(key, |tx| group.tell_held(tx, tables));
            }
        }
    }

    #[cfg(all(feature = "group", feature = "link-facts"))]
    fn count_untold_groups(&mut self) -> wz_session_core::link::NeverLeft {
        let tables = super::tables_mut(&mut self.app);
        let mut left = wz_session_core::link::NeverLeft::default();
        for group in crate::engine::groups_of(&self.faces).joins() {
            // SAFETY: the session's lock is held for as long as its state is lent, past this try.
            let key = unsafe { super::direct::PlaceKey::held() };
            left.add(group.count_untold(tables, key));
        }
        left
    }

    #[cfg(all(wz_close_hands_on, feature = "link-facts", not(wz_told_at_once)))]
    fn count_untold_links(&mut self, row: DeclaredRow) {
        // The router tells the faces' peers for the session, so the session owes them nothing.
        #[cfg(feature = "router")]
        if !self.engine.tells_faces() {
            return;
        }
        let tables = super::tables(&self.app);
        let untold = (self.faces.placed()).filter(|(at, face)| {
            face.facts.standing().is_some()
                && tables.untaken(*at, super::FaceRec::told_face(face), Owed::Declared(row))
        });
        let messages = untold.count() as u64;
        if messages != 0 {
            let left = wz_session_core::link::NeverLeft {
                messages,
                ..Default::default()
            };
            self.engine.transport.links.retire_never_left(left);
        }
    }

    #[cfg(not(wz_told_at_once))]
    fn tell_groups_declared(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) {
        #[cfg(feature = "group")]
        {
            // The row is read for a group's words alone: a session that joined none reads it not,
            // and nor does one whose declaration answered what it is told as.
            if !joins_a_group(&self.faces) {
                return;
            }
            let made = legs.made.as_deref();
            let said = made.and_then(|made| made.said(Owed::Declared(declared), legs.key));
            if let Some((on, delta)) = said {
                #[cfg(test)]
                assert_said(super::tables(&self.app), declared, on, &delta);
                let held = self.tell_groups(&delta, on.links(), legs);
                if groups_hold(&delta) {
                    self.note_on_groups(declared, on.links());
                }
                if held {
                    self.tell_groups_held();
                }
                return;
            }
            #[cfg(all(test, feature = "std", feature = "app-transport", feature = "threads"))]
            ROWS_READ_FOR_GROUPS.set(ROWS_READ_FOR_GROUPS.get() + 1);
            let tables = super::tables(&self.app);
            if let Some(delta) = tables.declared_as::<Delta<'_>>(declared, Telling::AsMade) {
                // An entity declared on a set is told to the groups its links admit alone.
                let links = tables.links_of(declared);
                let held = self.tell_groups(&delta, links, legs);
                if groups_hold(&delta) {
                    self.note_on_groups(declared, links);
                }
                if held {
                    self.tell_groups_held();
                }
            }
        }
        #[cfg(not(feature = "group"))]
        let _ = (declared, legs);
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

    #[cfg(feature = "replay-cache")]
    fn tell_ahead(
        &mut self,
        row: DeclaredRow,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Result<(), wz_capi_port::RedeclareRefusal> {
        if super::tables(&self.app).entity_of(row).is_none() {
            return Err(wz_capi_port::RedeclareRefusal::Undeclared);
        }
        #[cfg(wz_told_at_once)]
        at_once::ahead(self, row, legs);
        #[cfg(not(wz_told_at_once))]
        let _ = legs;
        #[cfg(not(wz_told_at_once))]
        let paced = ReplayPacing::REACHABLE && self.replay_pacing.is_some();
        #[cfg(not(wz_told_at_once))]
        for at in 0..self.faces.places() {
            let owed = self.owes_changes(at)
                && self.faces.face(at).is_some_and(|place| {
                    !place.replay.finished()
                        && super::tables(&self.app).owes_row(
                            at,
                            super::FaceRec::told_face(place),
                            row,
                        )
                });
            if !owed {
                continue;
            }
            if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
                face.replay.put_ahead(row, paced);
            }
        }
        Ok(())
    }

    #[cfg(feature = "interest-answer")]
    fn owe_at_once(&mut self, at: usize) -> bool {
        if !self.owes_changes(at) {
            return false;
        }
        if ReplayPacing::REACHABLE && self.replay_pacing.is_some() {
            let place = self.faces.face(at);
            return place.is_some_and(|place| place.replay.finished());
        }
        if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
            face.replay.ahead = Ahead::Everything;
        }
        true
    }

    #[cfg(feature = "interest-answer")]
    fn owes_before_answer(&self, at: usize) -> bool {
        self.owes_changes(at)
            && (ReplayPacing::REACHABLE && self.replay_pacing.is_some()
                || self
                    .faces
                    .face(at)
                    .is_some_and(|place| place.replay.ahead == Ahead::Everything))
    }

    #[cfg(feature = "interest-answer")]
    fn answer_waits_until(&self, at: usize) -> Option<u64> {
        if !ReplayPacing::REACHABLE {
            return None;
        }
        self.replay_pacing?;
        let replay = &self.faces.face(at)?.replay;
        if replay.finished() {
            replay.answers_wait_until(self.engine.now_us() / 1000)
        } else {
            replay.next_turn_ms.filter(|_| self.owes_changes(at))
        }
    }

    #[cfg(feature = "interest-answer")]
    fn answer_turn(&self, at: usize) -> AnswerTurn {
        let place = self.faces.face(at).filter(|_| ReplayPacing::REACHABLE);
        place.map_or(AnswerTurn::of(self.replay_pacing), |place| {
            let now_ms = self.engine.now_us() / 1000;
            place.replay.answer_turn(now_ms, self.replay_pacing)
        })
    }

    #[cfg(feature = "interest-answer")]
    fn answers_left(&mut self, at: usize, left: AnswerTurn) {
        let (now_ms, pacing) = (self.engine.now_us() / 1000, self.replay_pacing);
        if let Some(place) = self.faces.face_mut(at) {
            place.replay.leaves_answers(left, now_ms, pacing);
        }
    }

    #[cfg(wz_replies_paced)]
    fn replies_left(&self, at: usize) -> Option<usize> {
        if !ReplayPacing::REACHABLE {
            return None;
        }
        let pacing = self.replay_pacing?;
        let place = self.faces.get(at)?;
        crate::engine::group_at(&self.faces, at)?;
        let now_ms = self.engine.now_us() / 1000;
        Some(place.replay.answer_turn(now_ms, Some(pacing)).tells())
    }

    #[cfg(wz_replies_paced)]
    fn replies_told(&mut self, at: usize, told: Option<usize>) {
        let (now_ms, pacing) = (self.engine.now_us() / 1000, self.replay_pacing);
        if let Some(place) = self.faces.get_mut(at) {
            let turn = place.replay.answer_turn(now_ms, pacing);
            let left = told.map_or(AnswerTurn::TO_COME, |told| turn.less(told));
            place.replay.leaves_answers(left, now_ms, pacing);
        }
    }

    #[cfg(wz_replies_paced)]
    fn replies_wait_until(&self, at: usize) -> Option<u64> {
        let place = self.faces.get(at).filter(|_| ReplayPacing::REACHABLE)?;
        self.replay_pacing?;
        place.replay.answers_wait_until(self.engine.now_us() / 1000)
    }

    fn tell_faces_again(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L, Abi>) -> usize {
        let on = super::tables(&self.app).told_on(declared);
        #[cfg(wz_told_at_once)]
        if let (Some(on), Some(change)) = (
            on,
            super::tables(&self.app).declared_as::<Delta<'_>>(declared, Telling::AsMade),
        ) {
            at_once::tell(self, declared, on, &change, legs);
        }
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return 0;
        }
        // A face whose replay has still to reach the row is told it by that replay, and is none of
        // those told it again. Asked before the row is marked owed to every face, which leaves the
        // two alike.
        #[cfg(not(wz_told_at_once))]
        let tables = super::tables(&self.app);
        #[cfg(wz_told_at_once)]
        let told_at = super::CoopTables::<Abi>::told_place(declared);
        let told = self
            .faces
            .placed()
            .filter(|&(at, place)| {
                #[cfg(wz_told_at_once)]
                let awaited = {
                    let _ = at;
                    told_at.is_some_and(|told_at| !place.replay.reaches(told_at))
                };
                #[cfg(not(wz_told_at_once))]
                let awaited = !place.replay.finished()
                    && tables.owes_row(at, super::FaceRec::told_face(place), declared);
                super::FaceRec::up_wire(place).is_some()
                    && on.is_some_and(|on| super::FaceRec::told_face(place).hears(on))
                    && !awaited
            })
            .count();
        // Every face is told it again, as one whose peer holds none of it.
        super::tables_mut(&mut self.app).untell(declared);
        #[cfg(not(wz_told_at_once))]
        self.hand_declared(declared, legs);
        told
    }

    #[cfg(wz_told_at_once)]
    fn retract(
        &mut self,
        row: DeclaredRow,
        gone: Option<Delta<'_>>,
        on: ToldOn,
        legs: &mut Legs<'_, C, L, Abi>,
    ) {
        let Some(gone) = &gone else {
            return;
        };
        #[cfg(feature = "group")]
        let _ = self.tell_groups(gone, on.links(), legs);
        // The row went: a retraction a link refuses is told by none, and one a client's one
        // link did not take answers the undeclaration as zenoh-pico's whose send failed.
        legs.unsent |= at_once::tell(self, row, on, gone, legs);
    }

    // Out of line: each change a group is told inlined the walk of the groups and their words.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn tell_groups(
        &self,
        change: &Delta<'_>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> bool {
        #[cfg(not(wz_told_at_once))]
        let mut held = false;
        #[cfg(wz_told_at_once)]
        let held = false;
        let mut entry = None;
        let groups = crate::engine::groups_of(&self.faces).joins();
        for group in groups.filter(|group| link_sets::reaches_group(links, group.nth())) {
            // A key declared again while the group is owed the end of the row before it is told
            // behind that end: a member told it first hears the key end as it stands. What is sent
            // meanwhile names its key whole (`GroupTx::owes_telling`).
            #[cfg(not(wz_told_at_once))]
            if group.holds_back() {
                held = true;
                continue;
            }
            legs.tell_group(group, change, &mut entry);
        }
        held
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
            .face(at)
            .is_some_and(|place| super::FaceRec::up(place).is_some());
        if !up {
            return false;
        }
        self.begin_replay(at, now_ms, legs) == TurnEnd::Kept
    }

    #[cfg(feature = "router")]
    fn held_by_peer(&self, at: usize) -> wz_router_core::router_forward::HeldByPeer {
        use wz_router_core::router_forward::{HeldByPeer, ToldBefore};
        let mut held = HeldByPeer::default();
        let Some(place) = self.faces.face(at) else {
            return held;
        };
        held.ended = !place.replay.owes_end();
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &self.engine.gossip {
            held.handover = gossip.handover(place.id);
            // The answer to come does not speak of what was numbered since: the router asks anew.
            let next = super::tables(&self.app).next_entity_id();
            if super::gossip::numbered_after(held.handover.question(), next) {
                held.handover.ask(0);
            }
        }
        let asks = place.replay.asks();
        #[cfg(feature = "interest-answer")]
        let as_asked = told_as_asked(self.engine.asks_faces(), place.facts.get())
            .then(|| place.row.peer.subscribers());
        // Whether the peer was told the subscriber itself on this key, or its end is owed it.
        #[cfg(feature = "interest-answer")]
        let was_told = |kind: DeclaredKind, id: EntityId, key: Option<&str>| {
            kind != DeclaredKind::Subscriber
                || as_asked.is_none_or(|peer| key.is_some_and(|key| peer.tells_itself(id, key)))
        };
        #[cfg(feature = "interest-answer")]
        if let Some(peer) = as_asked {
            peer.each_aggregate_told(&mut |id, key| {
                held.declared.push(ToldBefore {
                    kind: DeclaredKind::Subscriber.entity(),
                    complete: false,
                    id: u64::from(id),
                    keyexpr: Some(key.to_owned()),
                });
            });
            peer.each_queryables_told(&mut |id, key, complete| {
                held.declared.push(ToldBefore {
                    kind: DeclaredKind::Queryable.entity(),
                    complete,
                    id: u64::from(id),
                    keyexpr: Some(key.to_owned()),
                });
            });
        }
        super::tables(&self.app).each_told_to::<Delta<'_>>(at, &mut |row, said| {
            if !asks.asked(row, &said) {
                return;
            }
            #[cfg(feature = "interest-answer")]
            let told = match &said {
                Change::Entity { kind, id, key, .. } => was_told(*kind, *id, Some(key.text())),
                Change::EntityGone { kind, id, key, .. } => was_told(*kind, *id, *key),
                _ => true,
            };
            #[cfg(feature = "interest-answer")]
            if !told {
                return;
            }
            match said {
                Change::Entity {
                    kind,
                    id,
                    key,
                    complete,
                    ..
                } => held.declared.push(ToldBefore {
                    kind: kind.entity(),
                    complete,
                    id: u64::from(id),
                    keyexpr: Some(key.text().to_owned()),
                }),
                Change::EntityGone { kind, id, .. } => held.declared.push(ToldBefore {
                    kind: kind.entity(),
                    complete: false,
                    id: u64::from(id),
                    keyexpr: None,
                }),
                #[cfg(not(feature = "group"))]
                Change::Interest(asked) => held.asked.push(u64::from(asked.id)),
                #[cfg(feature = "group")]
                Change::Filter { links, .. } => {
                    held.asked.extend(links.map(|asked| u64::from(asked.id)));
                }
                #[cfg(feature = "liveliness")]
                Change::Ask { id, .. } => held.asked.push(u64::from(id)),
                #[cfg(not(feature = "group"))]
                Change::InterestEnds { id } => held.asked.push(id),
                #[cfg(feature = "group")]
                Change::InterestEnds { id, links, .. } => held.asked.extend(links.then_some(id)),
                Change::Keyexpr(id, key) => held.named.push((id, key.to_owned())),
                Change::KeyexprGone(id) => held.unnamed.push(id),
                Change::Unnamed => {}
            }
        });
        held
    }

    #[cfg(feature = "router")]
    fn quiet_replays(&mut self) {
        let faces = self.engine.transport.links.places_mut(&mut self.faces);
        for (_, held) in faces.placed_mut() {
            held.replay = Replay::default();
        }
        #[cfg(feature = "gossip")]
        if let Some(gossip) = self.engine.gossip.as_mut() {
            gossip.forget_lists();
        }
    }

    #[cfg(not(wz_plans))]
    fn begin_replay(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd {
        self.start_replay(at, now_ms);
        self.transfer(at, now_ms, legs)
    }

    fn start_replay(&mut self, at: usize, now_ms: u64) {
        self.started_replay(at, now_ms);
    }

    fn started_replay(&mut self, at: usize, now_ms: u64) -> Option<&mut Replay> {
        #[cfg(feature = "router")]
        if !self.engine.tells_faces() {
            // The router tells the peer what it declares for the session from here on.
            #[cfg(all(feature = "session-counts", feature = "link-loss-detail"))]
            if let Some(face) = self.engine.transport.links.face_mut(&mut self.faces, at) {
                face.facts.declare_to();
            }
            return None;
        }
        // The peer of a link that comes up holds nothing: what it is not asked of the session's
        // liveliness subscribers its writer leaves out (`Asks::asked`).
        super::tables_mut(&mut self.app).forget_told(at);
        let face = self.engine.transport.links.face_mut(&mut self.faces, at)?;
        face.replay.start(now_ms);
        Some(&mut face.replay)
    }

    // Out of line where it writes the changes itself: the one body of every transfer, a link brought
    // up, a redeclare and a paced turn alike. Elsewhere that body is `tell_owed`, and this a call of
    // it.
    #[cfg_attr(wz_told_at_once, inline(never))]
    fn transfer(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> TurnEnd {
        #[cfg(feature = "router")]
        if !self.engine.tells_faces() {
            return TurnEnd::Kept;
        }
        // A turn writes what the face is owed.
        if legs.lends_no_link() {
            return TurnEnd::Kept;
        }
        #[cfg(wz_told_at_once)]
        return at_once::transfer(self, at, now_ms, legs);
        #[cfg(not(wz_told_at_once))]
        self.tell_owed(at, Some(now_ms), &legs.reach(), None).end
    }

    #[cfg(wz_initial_final)]
    fn start_link_replay(&mut self, at: usize, now_ms: u64, peer_hat: Option<bool>) {
        let owed = self.engine.config.initial_final.owes(at)
            && self
                .engine
                .policy
                .initial_push_remote()
                .pushes_to(self.engine.config.whatami, peer_hat);
        // The Final says the session told the peer all it holds, and a client holds back from then on
        // what matches nothing it was told: it is told each subscriber, whatever it asks for.
        #[cfg(feature = "interest-answer")]
        if owed {
            let asks = self.engine.asks_faces();
            if let Some(face) = self.faces.face_mut(at) {
                if told_as_asked(asks, face.facts.get()) {
                    face.row.peer.subscribers_mut().tell_every_unasked();
                }
            }
        }
        // The push the Final ends carries the id the peer hat's push does, to whichever remote the
        // session's `initial-push-remote` pushes: zenoh-pico writes it whatever the remote's role.
        let push_id = PushId::settled(declaration_interest(
            DeclarationCause::InitialPush,
            DeclaredFace::PeerHat,
            self.engine.policy.initial_push_interest_id(),
        ));
        #[cfg(not(wz_told_at_once))]
        if owed {
            super::tables_mut(&mut self.app).owe_face(at);
        }
        if let Some(replay) = self.started_replay(at, now_ms) {
            replay.owe_initial_final(owed, push_id);
        }
    }

    // Out of line: the one door of every write of what a face is owed, an operation's, a turn's
    // and the reader's alike. The walk has returned by the time its write is settled, so the end of
    // a transfer is sent over no frame of the walk.
    #[cfg(not(wz_told_at_once))]
    #[inline(never)]
    fn tell_owed(
        &mut self,
        at: usize,
        now_ms: Option<u64>,
        reach: &Reach<'_, C, L>,
        whole: Option<Owed>,
    ) -> OwedTurn {
        if !self.owes_changes(at) {
            return OwedTurn::NONE;
        }
        #[cfg(wz_tokens_first)]
        let tokens_first = self
            .faces
            .face(at)
            .map_or(TokensFirst::Told, |face| face.replay.tokens_first);
        let out = match self.walk_owed(at, now_ms, reach, whole) {
            Some(walked) => self.settle_owed(at, reach, whole, &walked),
            None => OwedTurn::NONE,
        };
        // The walk let the link's sends go for its own.
        #[cfg(wz_tokens_first)]
        if tokens_first != TokensFirst::Told {
            cold_path();
            self.hold_behind_tokens(at, reach);
        }
        out
    }

    // Out of line: the walk, and the send of every change it writes, stand on the frame that calls this.
    #[cfg(all(not(wz_told_at_once), wz_tokens_first))]
    #[cold]
    #[inline(never)]
    fn hold_behind_tokens(&mut self, at: usize, reach: &Reach<'_, C, L>) {
        self.tokens_left_at(at);
        let held = self.sends_first_at(at);
        if let Some(wire) = self.faces.face(at).and_then(|face| face.link.wire()) {
            let _ = reach.on_link(&wire, |actions| actions.hold_sends(held));
        }
    }

    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    #[cold]
    #[inline(never)]
    fn send_owed_nowhere(&mut self, at: usize, actions: &super::LinkHandle<C, SinkOf<L>>) {
        if !self.owes_again(at) {
            return;
        }
        let tx = &actions.link.tx;
        loop {
            let counted = tx.messages_lost_this_life();
            // Every turn of a paced replay is due at the end of the clock.
            let _ = self.walk_owed(at, Some(u64::MAX), &Reach::Lent(actions), None);
            if tx.messages_lost_this_life() == counted {
                return;
            }
        }
    }

    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    #[cold]
    #[inline(never)]
    fn count_owed(&mut self, at: usize) -> u32 {
        if !self.owes_again(at) {
            return 0;
        }
        #[cfg(feature = "keyexpr-declare-on-use")]
        let on_use = self.engine.transport.key_forms.declares_on_use();
        #[cfg(not(feature = "keyexpr-declare-on-use"))]
        let on_use = false;
        #[cfg(feature = "keyexpr-declare-on-interest")]
        let on_use =
            on_use || super::key_interests_kept(&self.engine.policy, &self.engine.limits).is_some();
        let counted = core::cell::Cell::new(0);
        loop {
            let before = counted.get();
            let _ = self.walk_owed(
                at,
                Some(u64::MAX),
                &Reach::Counts(&counted, KeysOnUse(on_use)),
                None,
            );
            if counted.get() == before {
                return before;
            }
        }
    }

    #[cfg(all(not(wz_told_at_once), feature = "link-facts"))]
    fn owes_again(&mut self, at: usize) -> bool {
        // The router tells the faces' peers for the session, so the session owes them nothing.
        #[cfg(feature = "router")]
        if !self.engine.tells_faces() {
            return false;
        }
        let Some(face) = self.faces.face(at) else {
            return false;
        };
        if face.facts.standing().is_none() {
            return false;
        }
        face.replay.counts_again();
        super::tables_mut(&mut self.app).owe_face(at);
        true
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(never)]
    fn walk_owed(
        &mut self,
        at: usize,
        now_ms: Option<u64>,
        reach: &Reach<'_, C, L>,
        whole: Option<Owed>,
    ) -> Option<OwedWalked> {
        let mut whole_refused = false;
        #[cfg(not(wz_plans))]
        let mut refused = false;
        let pacing = self.replay_pacing;
        #[cfg(feature = "interest-answer")]
        let asks = self.engine.asks_faces();
        let tables = super::tables_mut(&mut self.app);
        // Reached uncounted: a change told as it is made moves nothing the bookkeeping or a read's
        // wait follows (`Seen`), and what a write leaves for them is counted where it is left.
        let face = self.faces.face_mut(at)?;
        let wire = face.link.wire()?;
        // Whether a stream refused a list or a change with its sends ended: they stay so.
        #[cfg_attr(not(feature = "gossip"), allow(unused_mut))]
        let mut sends_ended = false;
        // The topology list first, and nothing else while its link has no room for it: the peer
        // judges what this session forwards by the links the list names, so a message that came
        // before it would be carried on by two of the peer's neighbours.
        #[cfg(feature = "gossip")]
        if let Some(gossip) = self
            .engine
            .gossip
            .as_mut()
            .filter(|gossip| gossip.owes_list(face.id))
        {
            if reach.tell_list(gossip, face.id, &wire, &mut sends_ended) {
                // The reader's to write once the link has room, or to end.
                self.engine.transport.links.moved();
                return None;
            }
        }
        let told_face = super::FaceRec::told_face(face);
        let replay = &mut face.replay;
        // What the walk writes is what the link's other sends stand behind, and no other send has the
        // link while it is written.
        #[cfg(wz_tokens_first)]
        if replay.tokens_first != TokensFirst::Told {
            let _ = reach.on_link(&wire, |actions| actions.hold_sends(false));
        }
        let turn = !replay.finished();
        let push_id = replay.push_id();
        let mut offer = Offer {
            reach,
            wire: &wire,
            push_id,
            #[cfg(feature = "interest-answer")]
            asks: told_as_asked(asks, face.facts.get()),
            at,
            row: &mut face.row,
            owed: true,
            sends_ended,
            #[cfg(feature = "interest-answer")]
            took_any: false,
        };
        // Whether the face is owed the operation's change as the write begins, and whether the
        // operation takes back a refused one: a retraction's row went.
        let owed_whole = whole.is_some_and(|whole| tables.untaken(at, told_face, whole));
        let taken_back = matches!(whole, Some(Owed::Declared(_)));
        let mut told = false;
        // How many changes the link took this turn, counted only where a session of the build can
        // be paced: what its burst was spent by.
        let mut sent = 0usize;
        // Read apart from the replay, which the writes below hold mutably.
        let peer_asks = replay.asks();
        let now_ms = replay.paced_at(now_ms, || self.engine.now_us() / 1000);
        // A turn of the link's replay tells each row again, as zenoh-pico's push to a new peer
        // does; past it, each declaration is told as it is made.
        let telling = if turn {
            Telling::Again
        } else {
            Telling::AsMade
        };
        // A refusal outside a turn is the refusing face's miss alone, as zenoh-pico's peer reads no
        // peer's refusal: the face is held to hold it, and told the rest. One a standing link lost is
        // owed still.
        let misses_alone = |offer: &Offer<'_, '_, C, L, Abi>| {
            !(offer.sends_ended
                || offer.reach.lost_alone(offer.wire)
                || cfg!(feature = "declaration-refusal-excludes")
                || turn)
        };
        let mut gathered = false;
        let mut turned = Turned::default();
        // The place the walks of the tokens told ahead read on from.
        #[cfg(wz_tokens_first)]
        let mut tokens_from = 0;
        // The walks of what is told ahead of the replay's turns, the tokens a send asked for and then
        // the row one names, and then the walk of what the face is owed, each change written here,
        // over the walk's own frame, by one body.
        let ended = loop {
            // One place for the walk, whichever of them it is: each holds the frame under its sends.
            #[cfg(wz_tokens_first)]
            let mut walk = match replay.tokens_ahead() {
                true => {
                    OwedWalk::token_ahead(tables, at, told_face, Telling::Again, &mut tokens_from)
                }
                false => None,
            };
            #[cfg(not(wz_tokens_first))]
            let mut walk = None::<OwedWalk>;
            let of_token = walk.is_some();
            #[cfg(feature = "replay-cache")]
            let row = match replay.ahead {
                Ahead::Row(row) => Some(row),
                Ahead::Nothing | Ahead::Everything => None,
            };
            #[cfg(not(feature = "replay-cache"))]
            let row = None::<DeclaredRow>;
            // Whether what is told is told ahead of the turns.
            let ahead = of_token || row.is_some();
            if !of_token {
                walk = if let Some(row) = row {
                    OwedWalk::ahead(tables, at, told_face, Telling::Again, row)
                } else {
                    let budget = replay.budget(now_ms, pacing)?;
                    // The declarations of a replay of one turn, and its end, leave together: in as
                    // few frames as hold them, in the order they are told. A paced turn's do from its
                    // first declaration on, below.
                    gathered = turn && pacing.is_none() && reach.gather(&wire);
                    Some(OwedWalk::new(at, told_face, telling, budget))
                };
            }
            #[cfg(all(feature = "session-counts", feature = "link-loss-detail"))]
            face.facts.declare_to();
            let ended = match &mut walk {
                None => WriteEnd::Done,
                Some(walk) => loop {
                    let read: &super::CoopTables<Abi> = tables;
                    let mut change = None;
                    let (owed, key) = match walk.next(read, &mut change) {
                        Ok(next) => next,
                        Err(end) => break walk.ends(tables, end),
                    };
                    let (Owed::Declared(row) | Owed::Retraction(row)) = owed;
                    // The retractions before them leave one by one: a frame lost with one could not
                    // be told again, the row it ends being gone as its link takes it.
                    if ReplayPacing::REACHABLE
                        && turn
                        && !ahead
                        && pacing.is_some()
                        && matches!(owed, Owed::Declared(_))
                        && turned.offers(super::CoopTables::<Abi>::told_place(row))
                    {
                        gathered = reach.gather(&wire);
                    }
                    offer.owed = !(taken_back && whole == Some(owed));
                    let wrote = match &mut change {
                        None | Some(Delta::Unnamed) => Wrote::Untold,
                        // What the peer is not asked it holds as told, with nothing written.
                        Some(change) if !peer_asks.asked(row, change) => match key {
                            Some(_) => Wrote::Apart,
                            None => Wrote::Untold,
                        },
                        Some(change) if offer.passes_over(read, row, change, false) => Wrote::Held,
                        Some(change) => offer.change(read, row, change, key.as_ref()),
                    };
                    let wrote = match wrote {
                        // A refusal of the row told ahead is the turn's to answer, and its telling
                        // is no progress of the turn.
                        _ if ahead => wrote,
                        Wrote::Took => {
                            told = true;
                            if ReplayPacing::REACHABLE {
                                sent = sent
                                    .saturating_add(1)
                                    .saturating_add(usize::from(key.is_some()));
                            }
                            wrote
                        }
                        Wrote::Refused => {
                            whole_refused |= whole == Some(owed);
                            #[cfg(not(wz_plans))]
                            {
                                refused = true;
                            }
                            if misses_alone(&offer) && !(taken_back && whole_refused) {
                                Wrote::Took
                            } else {
                                wrote
                            }
                        }
                        Wrote::Untold | Wrote::Held | Wrote::NoRoom | Wrote::Apart => wrote,
                    };
                    if let Some(end) = walk.wrote(tables, wrote) {
                        break end;
                    }
                },
            };
            if !ahead {
                break ended;
            }
            if ended == WriteEnd::NoRoom {
                // The reader's to write once the link has room, or to end.
                if of_token {
                    self.engine.transport.links.moved();
                }
                return None;
            }
            // One its link refused is the replay's, whose turn tells it and answers the refusal.
            #[cfg(wz_tokens_first)]
            if of_token && ended == WriteEnd::Refused {
                replay.tokens_first = TokensFirst::Owed;
            }
            #[cfg(feature = "replay-cache")]
            if !of_token {
                replay.ahead = Ahead::Nothing;
            }
            #[cfg(feature = "interest-answer")]
            {
                offer.took_any = false;
            }
        };
        #[cfg(not(wz_initial_final))]
        let _ = sent;
        #[cfg(feature = "interest-answer")]
        let ended = match ended {
            WriteEnd::Done if replay.unsettled => {
                let read: &super::CoopTables<Abi> = tables;
                let settled = if offer.asks {
                    offer.as_asked(|tell, mut peer| settle_aggregates(tell, None, &mut peer, read))
                } else {
                    Wrote::Untold
                };
                match settled {
                    Wrote::NoRoom => WriteEnd::NoRoom,
                    Wrote::Refused if !misses_alone(&offer) => WriteEnd::Refused,
                    // One refused as the refusing face's miss alone is asked of its link no more.
                    _ => {
                        replay.unsettled = false;
                        WriteEnd::Done
                    }
                }
            }
            ended => ended,
        };
        #[cfg(feature = "interest-answer")]
        let told = told || offer.took_any;
        Some(OwedWalked {
            ended,
            turn,
            told,
            #[cfg(wz_initial_final)]
            sent,
            gathered,
            turned,
            sends_ended: offer.sends_ended,
            owed_whole,
            whole_refused,
            #[cfg(not(wz_plans))]
            refused,
            now_ms,
        })
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(never)]
    fn settle_owed(
        &mut self,
        at: usize,
        reach: &Reach<'_, C, L>,
        whole: Option<Owed>,
        walked: &OwedWalked,
    ) -> OwedTurn {
        let &OwedWalked {
            ended,
            turn,
            told,
            #[cfg(wz_initial_final)]
            sent,
            gathered,
            turned,
            mut sends_ended,
            owed_whole,
            whole_refused,
            #[cfg(not(wz_plans))]
            refused,
            now_ms,
        } = walked;
        let mut out = OwedTurn {
            end: TurnEnd::Kept,
            whole_refused,
            #[cfg(not(wz_plans))]
            refused,
        };
        let pacing = self.replay_pacing;
        let tables = super::tables_mut(&mut self.app);
        // The face and the link the walk wrote, which the one hold of the session keeps.
        let Some(face) = self.faces.face_mut(at) else {
            return out;
        };
        let Some(wire) = face.link.wire() else {
            return out;
        };
        let told_face = super::FaceRec::told_face(face);
        #[cfg(wz_initial_final)]
        let push_id = face.replay.push_id();
        let taken_back = matches!(whole, Some(Owed::Declared(_)));
        // What the link did not take is the reader's to write once the link has room, or to end. A
        // turn that spent its burst left the rest to the face's next one, which the face is armed at.
        if matches!(ended, WriteEnd::NoRoom | WriteEnd::Refused) || sends_ended {
            self.engine.transport.links.moved();
        }
        // Whether the link stands and lost what the face was told, which it is told again.
        let mut again = false;
        let progress_ms = face.replay.last_progress_ms;
        #[cfg(wz_initial_final)]
        let mut sent_end = None;
        match ended {
            _ if sends_ended => {}
            // The last declaration's turn spent the burst the end takes room in: the next sends it.
            #[cfg(wz_initial_final)]
            WriteEnd::Done if turn && face.replay.end_waits_a_turn(sent, pacing) => {
                face.replay.goes_on(told, now_ms, pacing);
            }
            WriteEnd::Done => {
                face.replay.finish();
                // An answer that waited behind it takes what this turn left of its burst.
                #[cfg(feature = "interest-answer")]
                if ReplayPacing::REACHABLE && turn && sent != 0 {
                    let left = AnswerTurn::after(sent, pacing);
                    face.replay.leaves_answers(left, now_ms, pacing);
                }
                #[cfg(wz_initial_final)]
                if let Some(end) = face.replay.take_end() {
                    if reach.send(&wire, None, None, push_id, false, &mut sends_ended)
                        == Wrote::Took
                    {
                        sent_end = Some(end);
                    } else {
                        face.replay.owe_end_again(end);
                    }
                }
            }
            WriteEnd::Refused if !(taken_back && out.whole_refused) && reach.lost_alone(&wire) => {
                again = true;
            }
            WriteEnd::Refused if !(taken_back && out.whole_refused) => {
                if turn {
                    out.end = face.replay.refused(told, now_ms, pacing);
                }
                #[cfg(feature = "declaration-refusal-excludes")]
                exclude_refusing(&face.replay, &wire);
            }
            _ => {
                if turn {
                    face.replay.goes_on(told, now_ms, pacing);
                }
            }
        }
        // A frame the link failed is a refusal of what it held, the operation's change too, but
        // for one a standing link lost, whose peer is owed again all the frame may have held.
        let lost = gathered && !reach.scatter(&wire, &mut sends_ended);
        let frame_alone = lost && reach.lost_alone(&wire);
        // What a paced turn told in it is no progress.
        let paced_lost = ReplayPacing::REACHABLE && lost && pacing.is_some();
        if paced_lost {
            face.replay.last_progress_ms = progress_ms;
        }
        if frame_alone {
            again = true;
            #[cfg(wz_initial_final)]
            if let Some(end) = sent_end {
                face.replay.owe_end_again(end);
            }
        }
        if again {
            if gathered && !turned.untell(tables, at, told_face) {
                tables.forget_told(at);
            }
            face.replay.tell_again(turn, self.engine.now_us() / 1000);
            self.engine.transport.links.moved();
        }
        if lost && !sends_ended && !frame_alone {
            out.whole_refused |= owed_whole;
            #[cfg(not(wz_plans))]
            {
                out.refused = true;
            }
            out.end = face.replay.refused(told && !paced_lost, now_ms, pacing);
            // The pace tries the turn again: all the frame held, its end too.
            if paced_lost && out.end == TurnEnd::Kept {
                let _ = turned.untell(tables, at, told_face);
                #[cfg(wz_initial_final)]
                if let Some(end) = sent_end {
                    face.replay.owe_end_again(end);
                }
            }
            #[cfg(feature = "declaration-refusal-excludes")]
            exclude_refusing(&face.replay, &wire);
        }
        // A refusal of another change, which ended the walk before the operation's and put the face
        // out of the view, refuses the operation's with it.
        #[cfg(feature = "declaration-refusal-excludes")]
        {
            out.whole_refused |= owed_whole
                && !face.replay.admits_changes()
                && whole.is_some_and(|whole| tables.untaken(at, told_face, whole));
        }
        if out.end == TurnEnd::EndsLink {
            wz_runtime_coop::faces::FaceWire::abort(&wire);
        }
        // A stream whose sends ended under the write is told nothing more, and is not ended here: its
        // receive ends it once it has read what its peer sent before its end, which an end asked
        // of it now would lose. It refuses the operation's change with the
        // rest, whichever change it refused first.
        if sends_ended {
            out.whole_refused |= owed_whole
                && (lost || whole.is_some_and(|whole| tables.untaken(at, told_face, whole)));
            face.replay.discard();
            face.replay.sends_ended();
            tables.owes_nothing(at);
            return out;
        }
        // The write settles the tables' mark of the face by the declarations alone: a replay that
        // still owes a turn or its end keeps the face marked, so the next walk reaches it.
        let whole = face.replay.finished() && !face.replay.owes_end();
        #[cfg(feature = "interest-answer")]
        let whole = whole && !face.replay.unsettled;
        // A new gateway is asked behind all of them.
        #[cfg(feature = "gossip")]
        let whole = whole
            && (ended != WriteEnd::Done
                || out.end == TurnEnd::EndsLink
                || !self.engine.gossip.as_mut().is_some_and(|gossip| {
                    let number = || tables.take_entity_id();
                    reach.ask_gateway(gossip, face.id, &wire, number)
                }));
        if !whole {
            tables.owe_face(at);
        }
        out
    }

    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    fn tell_rows(&mut self, legs: &mut Legs<'_, C, L, Abi>) -> bool {
        let lends = !legs.lends_no_link();
        let reach = legs.reach();
        let key = legs.key;
        legs.made.as_deref_mut().is_some_and(|made| {
            self.tell_made_faces(made, |core, at, made| {
                lends.then(|| core.tell_made(at, made, key, &reach))
            })
        })
    }

    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    fn tell_owed_faces(&mut self, legs: &mut Legs<'_, C, L, Abi>) -> bool {
        if legs.lends_no_link() {
            return false;
        }
        let whole = legs.whole();
        let held = legs.take_held_own();
        let mut refused = false;
        // A face's write changes what its own place owes and nothing of another's. The mark of a
        // place that holds no face is the walk after this one's to take off (`Self::owing_faces`).
        let mut from = 0;
        while let Some(at) = super::tables(&self.app).next_owing_face(from) {
            from = at.saturating_add(1);
            let reach = Reach::Held {
                tx: legs.tx,
                waits: held.has(at),
            };
            let turn = self.tell_owed(at, None, &reach, whole);
            refused |= turn.whole_refused;
            legs.link_failed |= turn.refused;
        }
        for at in held.places() {
            let wire = self
                .faces
                .face(at)
                .and_then(|place| super::FaceRec::up_wire(place));
            if let Some(wire) = wire {
                let _ = legs.own(at, &wire, &mut None);
            }
        }
        refused
    }

    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    fn owes_changes(&self, at: usize) -> bool {
        self.takes_changes(at) == Some(true)
    }

    #[cfg(wz_tokens_first)]
    fn owe_tokens_first(&mut self, at: usize) {
        #[cfg(feature = "router")]
        if !self.engine.tells_faces() {
            return;
        }
        let holds = !super::tables(&self.app).tokens().is_empty();
        if let Some(face) = self.faces.face_mut(at) {
            face.replay.tokens_first = match holds {
                true => TokensFirst::Owed,
                false => TokensFirst::Told,
            };
        }
    }

    #[cfg(wz_holds_sends)]
    fn sends_first_at(&self, at: usize) -> bool {
        #[cfg(feature = "gossip")]
        let list = super::gossip::owes_list_at(self, at);
        #[cfg(wz_tokens_first)]
        let tokens =
            (self.faces.face(at)).is_some_and(|face| face.replay.tokens_first != TokensFirst::Told);
        #[cfg(all(feature = "gossip", wz_tokens_first))]
        {
            list || tokens
        }
        #[cfg(not(wz_tokens_first))]
        {
            list
        }
        #[cfg(not(feature = "gossip"))]
        {
            tokens
        }
    }

    #[cfg(wz_holds_sends)]
    #[cold]
    fn ask_first(&mut self, at: usize) -> bool {
        #[cfg(wz_tokens_first)]
        if let Some(face) = self.faces.face_mut(at) {
            if face.replay.tokens_first == TokensFirst::Owed {
                face.replay.tokens_first = TokensFirst::Asked;
            }
        }
        self.sends_first_at(at)
    }

    #[cfg(wz_tokens_first)]
    fn tokens_left_at(&mut self, at: usize) {
        let tables = super::tables(&self.app);
        let Some(face) = self.faces.face_mut(at) else {
            return;
        };
        let told_face = super::FaceRec::told_face(face);
        let untold =
            || OwedWalk::token_ahead(tables, at, told_face, Telling::Again, &mut 0).is_some();
        face.replay.tokens_first = match face.replay.tokens_first {
            _ if face.replay.finished() || !untold() => TokensFirst::Told,
            TokensFirst::Asked => TokensFirst::Asked,
            TokensFirst::Told | TokensFirst::Owed => TokensFirst::Owed,
        };
    }

    #[cfg(wz_holds_chains)]
    fn holds_chains(&self, at: usize) -> bool {
        self.takes_changes(at).is_some()
            && self
                .faces
                .face(at)
                .is_some_and(|place| place.replay.owes_end())
    }

    #[cfg(wz_holds_chains)]
    fn stalled_since_ms(&self, at: usize) -> Option<u64> {
        self.faces.face(at).map_or(Some(0), |place| {
            place.replay.stalled_since_ms(self.replay_pacing)
        })
    }

    #[cfg(not(wz_told_at_once))]
    fn takes_changes(&self, at: usize) -> Option<bool> {
        // The router tells the faces' peers for the session, so the session owes them nothing.
        #[cfg(feature = "router")]
        if !self.engine.tells_faces() {
            return None;
        }
        let place = self.faces.face(at)?;
        let replay = &place.replay;
        // A face whose session is over, its link draining its Close, is owed nothing, nor is one
        // whose link was told its end: it is told nothing more, and a change made now is the next
        // link's to tell.
        (place.life.phase() == LinkPhase::Up
            && super::FaceRec::sent_to(place).is_some()
            && place.link.wire().is_some()
            && replay.admits_changes())
        .then(|| !replay.finished() || super::tables(&self.app).owes_face(at) || replay.owes_end())
    }

    #[cfg(all(not(wz_told_at_once), any(feature = "push", feature = "query")))]
    fn names_on(&self, at: usize, id: ExprId) -> bool {
        // While the session's router is made the faces' peers are told nothing more, and the session
        // writes to them still: what each was told is read of any of them.
        #[cfg(feature = "router")]
        let stands_still = self.engine.hushed;
        #[cfg(not(feature = "router"))]
        let stands_still = false;
        let tables = super::tables(&self.app);
        // A face owes nothing of a key told by match its peer declared nothing for.
        if id == 0 || !(stands_still || tables.tells_by_match() || self.owes_changes(at)) {
            return true;
        }
        let Some(place) = self.faces.face(at) else {
            return true;
        };
        // An id no declaration of the session holds is no declaration a link is owed.
        let Some(handle) = tables.keyexpr_by_id(id) else {
            return true;
        };
        let row = DeclaredRow::of(handle);
        !tables.tells(row, super::FaceRec::told_face(place)) || tables.told_to(row).has(at)
    }

    #[cfg(any(feature = "push", feature = "query"))]
    fn names_to(
        &self,
        declared: wz_session_core::session_tables::KeyexprRef,
        reach: &super::Reach<'_>,
    ) -> bool {
        let tables = super::tables(&self.app);
        let Some(row) = tables.matched_at(declared).map(DeclaredRow::of) else {
            return true;
        };
        self.faces.placed().all(|(at, place)| {
            tables.is_told(row, at)
                || !tables.tells(row, super::FaceRec::told_face(place))
                || !super::FaceWires::reaches_face(self, reach, at, place)
                || super::FaceRec::up_wire(place).is_none()
        })
    }

    // A face `names_on` holds against owes changes, so the faces the tables mark as owed are the
    // only ones asked (`Self::owing_faces`).
    #[cfg(all(any(feature = "push", feature = "query"), not(wz_told_at_once)))]
    fn names_everywhere(&self, id: ExprId) -> bool {
        let tables = super::tables(&self.app);
        // One word answers for a session none of whose faces is owed anything.
        if id == 0 || tables.owes_no_face() {
            return true;
        }
        let mut from = 0;
        while let Some(at) = tables.next_owing_face(from) {
            if at >= self.faces.places() {
                break;
            }
            if !self.names_on(at, id) {
                return false;
            }
            from = at.saturating_add(1);
        }
        true
    }

    #[inline]
    fn told_every_link(&self) -> bool {
        // A face that no longer stands, its session over while its link drains, is owed nothing:
        // no change is told to it, and a replay its Close cut short begins again on the next link.
        // Nor is one whose link was told its end.
        self.faces.faces().all(|face| {
            face.facts.standing().is_none()
                || face.replay.finished()
                || wz_runtime_coop::faces::told_end(face)
        })
    }

    // The id is not asked: a key named by no declaration goes whole either way.
    #[cfg(all(wz_told_at_once, any(feature = "push", feature = "query")))]
    fn names_everywhere(&self, _id: ExprId) -> bool {
        self.told_every_link()
    }

    #[cfg(not(wz_told_at_once))]
    fn owing_faces(&mut self) -> super::ToldFaces {
        let places = self.faces.places();
        #[cfg(feature = "router")]
        let routed = !self.engine.speaks_on_faces();
        #[cfg(not(feature = "router"))]
        let routed = false;
        let mut owing = super::ToldFaces::NONE;
        let mut now_ms = None;
        let mut from = 0;
        while let Some(at) = super::tables(&self.app).next_owing_face(from) {
            if at >= places {
                break;
            }
            from = at.saturating_add(1);
            let place = self.faces.face(at);
            if self.owes_changes(at) {
                let now_ms = || *now_ms.get_or_insert_with(|| self.engine.now_us() / 1000);
                let waits = place.is_none_or(|place| place.replay.waits_its_turn(now_ms));
                // A topology list waits for no turn of the replay's.
                #[cfg(feature = "gossip")]
                let waits = waits && !super::gossip::owes_list_at(self, at);
                if !waits {
                    owing.set(at);
                }
            } else if routed || place.is_none() || group_owed_none(self, at) {
                // A face placed here later is marked as its link comes up (`start_replay`); once
                // the router speaks for the session, none is told by it again.
                super::tables_mut(&mut self.app).owes_nothing(at);
            }
        }
        #[cfg(test)]
        for (at, _) in self.faces.placed() {
            assert!(
                !self.owes_changes(at) || super::tables(&self.app).owes_face(at),
                "the face at {at} is owed changes and is not marked"
            );
        }
        owing
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineHalf<L, C, Abi>
{
    /// Whether a face whose peer is a client south of the session is told a subscriber only where
    /// one of the FUTURE Interests its row keeps asks for it ([`told_as_asked`]): in a session that answers its links'
    /// Interests (its policy `interest-answer`) and is no client itself, as a router or a peer
    /// tells the clients south of it only what they asked for. Every other face is told every
    /// change.
    #[cfg(feature = "interest-answer")]
    pub(super) fn asks_faces(&self) -> bool {
        self.config.whatami != WhatAmI::Client && self.policy.interest_answer()
    }

    /// Whether a change of the session's declarations that some destination `refused` failed whole
    /// ([`fails_whole`]).
    #[inline(always)]
    pub(super) fn fails_whole(&self, refused: bool) -> bool {
        fails_whole(
            refused,
            self.config.whatami,
            self.policy.send_without_link(),
        )
    }
}

/// Whether a change some destination `refused` failed whole in a session that is `whatami` and
/// answers a write no link took as `unsent` says: only in a client's that refuses such a write, whose
/// one link is every destination it has, as zenoh-pico's client takes
/// back what it registered and answers the program with the refusal of its one transport
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_resource(zn, *out_id, NULL);`). A
/// peer's and a router's destination refusing is that destination's alone, and a client that accepts
/// a write with no link keeps the change for the link that comes up next.
fn fails_whole(refused: bool, whatami: WhatAmI, unsent: SendWithoutLink) -> bool {
    refused && whatami == WhatAmI::Client && unsent.refuses_unlinked()
}

/// A change of the session's declarations as a link is told it, its texts borrowed from the
/// tables ([`Change`]): a declaration, read off its row while the tables hold it, or a retraction,
/// read before its row went and borrowing nothing of the tables. One send for all of them
/// ([`send_change`]), so a change fanned out to the faces and a turn of a transfer build each
/// kind's message there alone.
pub(super) type Delta<'t> = Change<&'t str, NamedKey<'t>>;

/// Ask the peer behind `actions`, under the Interest `id`, whether it holds the declarations it was
/// told: whether the link took the question. One it never takes is none the peer is waited for on.
#[cfg(feature = "gossip")]
fn ask_gateway<C: ClockSource + 'static, D: ?Sized + DynSink>(
    id: u64,
    actions: &LinkActions<C, D>,
) -> bool {
    let key = Some(wz_session_core::wz_root::LINK_BARRIER_KEY);
    actions.send_interest_liveliness_get(id, 0, key).is_ok()
}

/// Whether a link that declares a key expression as `on_use` answers is told nothing of `change`, which
/// it holds as told all the same: a key expression's declaration under `on-use`, told only before the
/// first message that names a key by it (`key_on_link`), and what is the groups' alone
/// ([`Delta::tells_links`]).
#[inline(always)]
fn tells_nothing(change: &Delta<'_>, on_use: impl FnOnce() -> bool) -> bool {
    #[cfg(feature = "keyexpr-declare-on-use")]
    let nothing = matches!(change, Delta::Keyexpr(..)) && on_use();
    #[cfg(not(feature = "keyexpr-declare-on-use"))]
    let nothing = {
        let _ = (change, on_use);
        false
    };
    #[cfg(feature = "group")]
    let nothing = nothing || !change.tells_links();
    nothing
}

/// Whether one frame of the link of `actions` holds the key expression's message `key` and that of
/// `change`, which it is owed next to: a change made on no key goes with none.
// Out of line: what it reads lies under no send.
#[cfg(not(wz_told_at_once))]
#[inline(never)]
fn goes_beside<C: ClockSource + 'static, D: ?Sized + DynSink>(
    key: &KeyBeside<'_>,
    change: &Delta<'_>,
    actions: &LinkActions<C, D>,
) -> bool {
    let rest = |suffix: Option<&str>| suffix.map_or(0, str::len);
    let named = match change {
        Delta::Entity { key, .. } => rest(key.wire().suffix()),
        #[cfg(feature = "liveliness")]
        Delta::Ask { form, .. } => form.suffix.len(),
        #[cfg(not(feature = "group"))]
        Delta::Interest(interest) => rest(interest.suffix),
        #[cfg(feature = "group")]
        Delta::Filter {
            links: Some(links), ..
        } => rest(links.suffix),
        #[cfg(feature = "declare")]
        Delta::EntityGone { kind, names, .. } => actions.retraction_text(*kind, *names),
        Delta::InterestEnds { .. } => 0,
        _ => return false,
    };
    (key.text_len().checked_add(named)).is_some_and(|text| actions.keeps_together(text))
}

/// What `send`, made over `actions` with room asked for as `ask` says, as the link's other sends ask
/// for it where it says nothing, came to. One the link had no room for stays owed, for the
/// session's reader or the next operation to write once it has room (`Replays::tell_owed`), or is
/// given up on where each change is told as it is made (`at_once::send`). `ended` is set as [`ended_stream`] says.
#[inline(always)]
fn tried<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    ask: Option<RoomAsk>,
    ended: &mut bool,
    send: impl FnOnce() -> bool,
) -> Wrote {
    let before = actions.room_ask();
    if let Some(ask) = ask {
        actions.set_room_ask(ask);
    }
    // A refusal before this send was another send's.
    let _ = actions.take_room_refused();
    let took = send();
    // A wait spent in the send is told as no room too, and where the session's expiry ends the
    // link for it, by that end's order.
    let no_room = actions.take_room_refused()
        || (cfg!(wz_told_at_once) && actions.congestion_close_ordered());
    actions.set_room_ask(before);
    *ended |= !took && !no_room && ended_stream(actions);
    match took {
        _ if no_room => Wrote::NoRoom,
        true => Wrote::Took,
        false => Wrote::Refused,
    }
}

/// A message by which what a link lost of its declarations is asked for, or said again to the peer that
/// asked.
#[derive(Clone, Copy)]
pub(super) enum Reasks<'a> {
    /// Asks for all the peer declares, under the Interest `id` (`SessionLinkActions::ask_declarations`), without
    /// its tokens where the link's rules refuse an ask for them, which `tokens` is told. The rules are
    /// asked with this ask alone: some of them note when they last let a message by.
    All {
        id: EntityId,
        tokens: &'a core::cell::Cell<bool>,
    },
    /// Ends the ask of this id.
    End(EntityId),
    /// Asks for the key the peer declared under this number (`SessionLinkActions::ask_key`).
    Key(wz_session_core::wire_id::ExprId),
    /// Says the key this session declared under this number, or that the number stands for none.
    Says(wz_session_core::wire_id::ExprId, Option<&'a str>),
    /// Ends the answer to the peer's Interest of this id.
    Said(u64),
}

/// Send the peer of `actions` what `asks` says, with room asked for once: what the link did with it.
#[cold]
#[inline(never)]
pub(super) fn ask<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    asks: Reasks<'_>,
) -> Wrote {
    let ask = || {
        let asked = match asks {
            Reasks::All { id, tokens } => {
                tokens.set(actions.may_ask_tokens());
                actions.ask_declarations(id.into(), false, tokens.get())
            }
            Reasks::End(id) => actions.ask_declarations(id.into(), true, true),
            Reasks::Key(number) => actions.ask_key(wz_session_core::reask::key_ask(number), number),
            Reasks::Says(number, Some(key)) => {
                return actions.resend_declare_keyexpr(number, key).is_ok()
            }
            Reasks::Says(number, None) => actions.say_no_key(number),
            Reasks::Said(id) => actions.end_answer(id),
        };
        asked.is_ok()
    };
    tried(actions, Some(RoomAsk::Tries), &mut false, ask)
}

/// Answer the peer of `actions`, which asked for the key it was told under `number` by the
/// Interest `id`: that key and those it was told next after it, as `keys` says them
/// (`SessionTables::say_keys_from`), or that the number stands for none, then the end of the answer,
/// in one frame where the link holds them. Room is asked for once for each, and what the link had
/// none for is dropped with the rest: its peer asks again.
#[cold]
#[inline(never)]
pub(super) fn answer_key<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    id: u64,
    number: wz_session_core::wire_id::ExprId,
    keys: impl FnOnce(&mut dyn FnMut(wz_session_core::wire_id::ExprId, &str) -> bool) -> bool,
) {
    use wz_session_core::response_sink::ResponseSink;
    let took = |says: Reasks<'_>| ask(actions, says) == Wrote::Took;
    let burst = actions.begin_burst();
    let mut all = true;
    let told = keys(&mut |number, key| {
        all = took(Reasks::Says(number, Some(key)));
        all
    });
    if !told {
        all = took(Reasks::Says(number, None));
    }
    if all {
        let _ = took(Reasks::Said(id));
    }
    actions.end_burst(burst);
}

/// [`Reach::send`] over `actions`, the link's own, room asked for as `ask` says.
#[cfg(not(wz_told_at_once))]
#[inline(always)]
fn send_over<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    change: Option<&Delta<'_>>,
    key: Option<&KeyBeside<'_>>,
    push_id: PushId,
    (ask, owed): (Option<RoomAsk>, bool),
    ended: &mut bool,
) -> Wrote {
    #[cfg(feature = "link-facts")]
    let lost = actions.link.tx.messages_lost_this_life();
    let wrote = send_change(change, key, push_id, ask, ended, actions);
    #[cfg(feature = "link-facts")]
    if owed && *ended && wrote == Wrote::Refused {
        let messages = if key.is_some() { 2 } else { 1 };
        actions.link.tx.owes_still(lost, messages);
    }
    #[cfg(not(feature = "link-facts"))]
    let _ = owed;
    wrote
}

/// Send `change` over `actions`, or the end of the link's transfer where there is none, the
/// `DeclareFinal` of the initial interest: what the link did with it. `key` is the key expression's
/// message to go in the change's frame, [`Wrote::Apart`] with neither sent where the link holds the
/// two in no frame of its own. A change the link is told nothing of ([`tells_nothing`]) is
/// [`Wrote::Untold`], which a paced replay spends no part of a turn's burst on. `push_id`, `ask` and
/// `ended` are as [`write_change`] and [`tried`] read them.
// In the caller's body, which holds none of it under the send.
#[inline(always)]
fn send_change<C: ClockSource + 'static, D: ?Sized + DynSink>(
    change: Option<&Delta<'_>>,
    #[cfg(not(wz_told_at_once))] key: Option<&KeyBeside<'_>>,
    push_id: PushId,
    ask: Option<RoomAsk>,
    ended: &mut bool,
    actions: &LinkActions<C, D>,
) -> Wrote {
    #[cfg(wz_told_at_once)]
    let key = None;
    #[cfg(not(wz_told_at_once))]
    if let (Some(key), Some(change)) = (key, change) {
        if !goes_beside(key, change, actions) {
            return Wrote::Apart;
        }
    }
    send_told(change, key, push_id, ask, ended, actions)
}

/// [`send_change`] with `beside`, the message of a key expression, in the change's frame where there
/// is one.
// Out of line, and its arguments in registers: what lies under the write is the room asked for
// before it and nothing of a change.
#[inline(never)]
fn send_told<C: ClockSource + 'static, D: ?Sized + DynSink>(
    change: Option<&Delta<'_>>,
    beside: Option<&KeyBeside<'_>>,
    push_id: PushId,
    ask: Option<RoomAsk>,
    ended: &mut bool,
    actions: &LinkActions<C, D>,
) -> Wrote {
    #[cfg(feature = "keyexpr-declare-on-use")]
    let on_use = || actions.declares_on_use();
    #[cfg(not(feature = "keyexpr-declare-on-use"))]
    let on_use = || false;
    if change.is_some_and(|change| tells_nothing(change, on_use)) {
        // Where no replay is paced nothing reads the two apart.
        return match ReplayPacing::REACHABLE {
            true => Wrote::Untold,
            false => Wrote::Took,
        };
    }
    tried(actions, ask, ended, || {
        write_change(change, beside, push_id, actions)
    })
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

/// Whether the link of `actions` lost alone a message it did not take: a datagram link that takes
/// sends still, whose socket had no room for the one datagram or refused it. That is no end of the
/// link, and the next datagram may leave. The one place that tells such a loss from a stream's
/// refusal, for a frame of one message and one of several alike.
#[cfg(any(
    not(wz_told_at_once),
    all(feature = "query", feature = "declaration-refusal-excludes"),
    wz_plans
))]
pub(super) fn lost_alone<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
) -> bool {
    actions.sends_open() && actions.link_kind().is_some_and(|kind| !kind.is_streamed())
}

/// Whether the link of `actions`, which refused a message, is left as it stands: a stream to its
/// receive ([`ended_stream`]), and a datagram link that lost the message alone ([`lost_alone`]).
#[cfg(any(
    all(feature = "query", feature = "declaration-refusal-excludes"),
    wz_plans
))]
pub(super) fn leaves_link<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
) -> bool {
    ended_stream(actions) || lost_alone(actions)
}

/// Send `change`, which its link is told ([`tells_nothing`]), over `actions`, a declaration in the
/// envelope of the interest `push_id` names (`SessionLinkActions::send_declare_entity_in`): whether the link took it, by the session's one
/// send of each kind. `beside` is the key expression's message that goes in its frame, which only a
/// change made on a key has ([`goes_beside`]). With no change it is the end of the link's transfer, the
/// `DeclareFinal` of the initial interest.
// In `send_told`, the one send of a change of the fan-out's and the transfer's alike, and its end.
// Each kind is written by a function of its own, so what one is made of lies under no other.
#[inline(always)]
fn write_change<C: ClockSource + 'static, D: ?Sized + DynSink>(
    change: Option<&Delta<'_>>,
    beside: Option<&KeyBeside<'_>>,
    push_id: PushId,
    actions: &LinkActions<C, D>,
) -> bool {
    let Some(change) = change else {
        #[cfg(wz_initial_final)]
        return end_transfer(actions);
        // A build that owes no face the Final ends no transfer with one.
        #[cfg(not(wz_initial_final))]
        return false;
    };
    match change {
        Delta::Unnamed => false,
        #[cfg(feature = "declare")]
        Delta::Entity { .. } => write_entity(change, beside, push_id, actions),
        Delta::Keyexpr(..) | Delta::KeyexprGone(_) | Delta::EntityGone { .. } => {
            write_declaration(change, beside, push_id, actions)
        }
        _ => write_interest(change, beside, actions),
    }
}

/// End the transfer of the link of `actions`: whether it took the end.
// Out of line, as each kind of change is (`write_change`).
#[cfg(wz_initial_final)]
#[inline(never)]
fn end_transfer<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
) -> bool {
    actions
        .send_declare_final_reply(INITIAL_INTEREST_ID)
        .is_ok()
}

/// Send `change`, an interest of the session's or its end, as [`write_change`] does: whether the link
/// took it. `false` for a declaration, which is no interest.
// Out of line: the names an interest is sent by lie under no declaration.
#[inline(never)]
fn write_interest<C: ClockSource + 'static, D: ?Sized + DynSink>(
    change: &Delta<'_>,
    beside: Option<&KeyBeside<'_>>,
    actions: &LinkActions<C, D>,
) -> bool {
    match *change {
        #[cfg(not(feature = "group"))]
        Delta::Interest(interest) => super::send_interest(interest.into(), beside, actions),
        #[cfg(feature = "group")]
        Delta::Filter { links, .. } => {
            links.is_none_or(|interest| super::send_interest(interest.into(), beside, actions))
        }
        #[cfg(feature = "liveliness")]
        Delta::Ask {
            id,
            key,
            form,
            history,
        } => super::liveliness::ask(actions, id, key, form.into(), history, beside),
        Delta::InterestEnds { id, .. } => actions
            .send_interest(id, InterestAsk::FINAL, 0, None, beside)
            .is_ok(),
        _ => false,
    }
}

/// Send `change`, an entity's declaration, as [`write_change`] does: whether the link took it.
/// `false` for any other change.
// Out of line: the deepest send of a declaration stands on this frame, which holds its key as the
// link names it and none of a retraction's parts.
#[cfg(feature = "declare")]
#[inline(never)]
fn write_entity<C: ClockSource + 'static, D: ?Sized + DynSink>(
    change: &Delta<'_>,
    beside: Option<&KeyBeside<'_>>,
    push_id: PushId,
    actions: &LinkActions<C, D>,
) -> bool {
    let Delta::Entity {
        kind,
        id,
        key,
        complete,
        ..
    } = *change
    else {
        return false;
    };
    actions
        .send_declare_entity_in(
            kind,
            id,
            super::entity_key_on_link(actions, kind, key),
            complete,
            push_id.get(),
            beside,
        )
        .is_ok()
}

/// Send `change`, a key expression's declaration or the retraction of one or of an entity, as
/// [`write_change`] does: whether the link took it. `false` for any other change.
// Out of line: the parts these are written from lie in no frame an interest or an entity's
// declaration is sent under, whose sends are the deeper ones.
#[inline(never)]
fn write_declaration<C: ClockSource + 'static, D: ?Sized + DynSink>(
    change: &Delta<'_>,
    beside: Option<&KeyBeside<'_>>,
    push_id: PushId,
    actions: &LinkActions<C, D>,
) -> bool {
    // A build that declares nothing holds no entity to tell a link of.
    #[cfg(not(feature = "declare"))]
    let _ = beside;
    match *change {
        Delta::Keyexpr(id, key) => actions
            .send_declare_keyexpr_in(id, key, push_id.get())
            .is_ok(),
        Delta::KeyexprGone(id) => actions.send_undeclare_kexpr(id).is_ok(),
        #[cfg(feature = "declare")]
        Delta::EntityGone {
            kind,
            id,
            names,
            #[cfg(feature = "key-wire-forms")]
            whole,
            ..
        } => {
            // Named as the link named the declaration, which may be other than the session's.
            #[cfg(feature = "key-wire-forms")]
            let names = match (names, whole) {
                (Some(named), Some(whole)) => Some(actions.retraction_on_link(kind, named, whole)),
                _ => names,
            };
            actions
                .send_undeclare_entity_beside(kind, u64::from(id), names, beside)
                .is_ok()
        }
        _ => false,
    }
}

/// The kind of entity the rows of `table` hold, as the session's one send of an entity's
/// declaration and retraction names it: `None` for a table whose rows are not entities a link
/// is told by kind (the key expressions, the write filters' and the liveliness subscribers'
/// Interests) and for one the build keeps no rows of.
#[cfg(any(wz_told_at_once, test))]
pub(super) fn entity_kind(table: DeclaredTable) -> Option<DeclaredKind> {
    match table {
        #[cfg(feature = "declare")]
        DeclaredTable::Subscribers => Some(DeclaredKind::Subscriber),
        // An aggregate's row is told and retracted as a subscriber on the aggregate.
        #[cfg(all(feature = "declare", feature = "open-plan"))]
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
#[derive(Clone, Copy)]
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

    /// The kinds it asks for, the bits of `InterestKinds`.
    #[cfg(any(feature = "interest-answer", feature = "liveliness"))]
    pub(super) fn kinds(&self) -> u8 {
        let kind = |asked, kind: InterestKinds| if asked { kind.bits() } else { 0 };
        kind(self.keyexprs, InterestKinds::KEYEXPRS)
            | kind(self.subscribers, InterestKinds::SUBSCRIBERS)
            | kind(self.queryables, InterestKinds::QUERYABLES)
            | kind(self.tokens, InterestKinds::TOKENS)
    }

    /// Whether `key` meets the key it asks about.
    fn meets(&self, key: &str) -> bool {
        self.key
            .is_none_or(|asked| wz_session_core::keyexpr_match::keyexpr_intersects(asked, key))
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
    /// The key as the session names it, by the declaration of its own it stands on where it has one:
    /// how a linked peer told a declaration just before its first use is answered.
    #[cfg(all(feature = "interest-answer", feature = "keyexpr-declare-on-use"))]
    named: NamedKey<'t>,
    /// Whether a queryable answers for the whole of its key.
    #[cfg(any(feature = "queryable", feature = "group"))]
    complete: bool,
    /// The traffic the entity takes, which a group is told it by.
    #[cfg(feature = "group")]
    origin: Locality,
}

/// Where an Interest's answer goes, which decides the declarations it is told of by their links.
#[cfg(any(feature = "interest-answer", feature = "group"))]
#[derive(Clone, Copy)]
enum AnswerReach {
    /// The face of the linked peer whose link this is.
    #[cfg(feature = "interest-answer")]
    Link(FaceLink),
    /// This group of the session's.
    #[cfg(feature = "group")]
    Group(super::group::NthGroup),
}

#[cfg(any(feature = "interest-answer", feature = "group"))]
impl AnswerReach {
    /// Whether a declaration whose links are `links` is told where the answer goes.
    fn reaches(self, links: RowLinks) -> bool {
        match self {
            #[cfg(feature = "interest-answer")]
            Self::Link(link) => links.admits(link),
            #[cfg(feature = "group")]
            Self::Group(nth) => super::link_sets::reaches_group(links, nth),
        }
    }

    /// The next row of the tables `read`, from the place `from` on, that stands and is told where
    /// the answer goes, as it was made (`SessionTables::next_declared`).
    // Out of line: an Interest's answer and a group told again walk the tables by this one body.
    #[inline(never)]
    fn next_told<'t, Abi: EngineCallbacks>(
        self,
        tables: &'t super::CoopTables<Abi>,
        from: &mut usize,
        read: ToldPasses,
        said: &mut Option<Delta<'t>>,
    ) -> Option<DeclaredRow> {
        tables.next_declared(
            from,
            read,
            |on| self.reaches(on.links()),
            Telling::AsMade,
            |_, _| true,
            said,
        )
    }
}

/// One step of an Interest's answer ([`InterestAnswer`]).
#[cfg(any(feature = "interest-answer", feature = "group"))]
enum AnswerStep<'a> {
    /// The key expression declared as the id on the key, which the answer reaches: told a group's
    /// member alone, as a linked peer's answer tells one with the first entity that names it, if any.
    #[cfg(feature = "group")]
    Keyexpr(ExprId, &'a str),
    /// An entity the answer reaches, told where the Interest's key meets its own.
    Entity(Met<'a>),
    /// What follows the last row: what the answer gathered, then the Interest's `DeclareFinal`.
    End,
}

#[cfg(any(feature = "interest-answer", feature = "group"))]
wz_session_core::thin_fn_mut! {
    /// An Interest's answer in the terms of where it goes, a linked peer's face or a group: the
    /// scan and its order are [`answer_interest`]'s, and what a row is told as, and what ends the
    /// answer, are this one's. Whether the step found no room where the answer goes, which stops
    /// the answer there to go on later.
    struct InterestAnswer: FnMut(step: AnswerStep<'_>) -> bool;
}

/// Answer an Interest from the session's tables through `to`, which goes where `reach` says: the
/// one walk of what a peer is told of the rows that stand (`SessionTables::next_declared`), from
/// the place `from`, over the tables `asked` names alone: the key expressions first, since an
/// entity's answer may name one, then the entities one kind after another, each row `to` reaches
/// handed to it in that order, then its end. The write filters' Interests answer none, so no ask
/// names them. So an answer and a face's replay reach the wire in one order, as
/// zenoh-pico's answer and its push to a new peer do. An entity numbered `made_from` or later was
/// declared after the Interest was read and is passed over: the answer tells what the session held
/// when it read the Interest, as a whole answer written there does, and the FUTURE half of the
/// Interest tells the rest; `None` where the session had no id left to number a later one by. The
/// one body of a linked peer's answer and a group member's. Where `to` stopped
/// ([`InterestAnswer`]): the place the walk found the row it stopped at from, to be handed
/// again, or past the last row, where only the end is left; `None` once it ended. A place keeps
/// its row while rows before it go and come, so an answer that stopped goes on from that row.
#[cfg(any(feature = "interest-answer", feature = "group"))]
fn answer_interest<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    reach: AnswerReach,
    mut to: InterestAnswer<'_>,
    asked: ToldPasses,
    from: usize,
    made_from: Option<EntityId>,
) -> Option<usize> {
    let mut at = from;
    loop {
        let here = at;
        let mut said: Option<Delta<'_>> = None;
        let found = reach.next_told(tables, &mut at, asked, &mut said);
        if found.is_none() {
            break;
        }
        let stopped = match said {
            #[cfg(feature = "group")]
            Some(Delta::Keyexpr(id, key)) => to.call(AnswerStep::Keyexpr(id, key)),
            Some(Delta::Entity {
                kind,
                id,
                key,
                #[cfg(any(feature = "queryable", feature = "group"))]
                complete,
                #[cfg(feature = "group")]
                origin,
                ..
            }) if made_from.is_none_or(|made_from| id < made_from) => {
                to.call(AnswerStep::Entity(Met {
                    kind,
                    id,
                    key: key.text(),
                    #[cfg(all(feature = "interest-answer", feature = "keyexpr-declare-on-use"))]
                    named: key,
                    #[cfg(any(feature = "queryable", feature = "group"))]
                    complete,
                    #[cfg(feature = "group")]
                    origin,
                }))
            }
            _ => false,
        };
        if stopped {
            return Some(here);
        }
    }
    to.call(AnswerStep::End).then_some(at)
}

/// Answer a group member's Interest, `asked`, on the group `answering` names, through `replies`:
/// the one walk of the tables ([`answer_interest`]), each row the group's links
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
/// stood for went, while each entity's own retraction reaches the group. Answered from where
/// `progress` says it stopped, as a linked peer's is ([`answer_link`]): an entity numbered
/// past the Interest's reading is passed over, as the group is told it by its own declaration,
/// so a row that came after the Interest was read is told once, by that declaration, wherever
/// its slot lies; a row that went before the answer reached it is not told. One the group refused a
/// reply of stops at that reply and sends no `DeclareFinal`, as a member told the Final of an
/// answer missing a row would hold a set it believes whole: `progress` then says where it goes
/// on, the refused reply offered again, or the Final alone. Whether it is written whole.
#[cfg(feature = "group")]
pub(super) fn answer_member<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    asked: &MemberAsk<'_>,
    progress: &mut AnswerProgress,
    answering: super::group::Answering,
    replies: MemberReplies<'_>,
) -> bool {
    let mut answer = MemberAnswer {
        asked,
        answering,
        replies,
        refused: false,
    };
    let reach = AnswerReach::Group(answering.group);
    let to = InterestAnswer::over(&mut answer, MemberAnswer::step);
    let tells_keyexprs = asked.keyexprs && answering.told.declares_keyexprs();
    let read = ToldPasses::NONE
        .with(DeclaredTable::Keyexprs, tells_keyexprs)
        .with(DeclaredTable::Subscribers, asked.subscribers)
        .with(DeclaredTable::Queryables, asked.queryables)
        .with(DeclaredTable::Tokens, asked.tokens);
    match answer_interest(tables, reach, to, read, progress.from, progress.made_from) {
        Some(from) => {
            progress.from = from;
            false
        }
        None => true,
    }
}

/// Whether the group `group` is told a subscriber or a queryable of the session's on a key no wildcard
/// stands for (`super::names_verbatim`), which an ask on `super::group::EVERY_KEY` is not for.
#[cfg(all(feature = "group", feature = "interest-answer"))]
#[cold]
pub(super) fn tells_a_verbatim<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    group: super::group::NthGroup,
) -> bool {
    let read = ToldPasses::NONE
        .with(DeclaredTable::Subscribers, true)
        .with(DeclaredTable::Queryables, true);
    let (reach, mut from, mut said) = (AnswerReach::Group(group), 0, None);
    while reach
        .next_told(tables, &mut from, read, &mut said)
        .is_some()
    {
        if let Some(Delta::Entity { key, .. }) = &said {
            if super::names_verbatim(key.text()) {
                return true;
            }
        }
    }
    false
}

/// What a walk tells a group again ([`tell_group_again`]).
#[cfg(feature = "group")]
#[derive(Clone, Copy)]
pub(super) struct ToldAgain {
    /// The session's asks beside its declarations.
    pub(super) asks: bool,
    /// The kinds of declaration told, the bits of `InterestKinds`.
    #[cfg(feature = "interest-answer")]
    pub(super) kinds: u8,
    /// The most told in one call.
    #[cfg(feature = "interest-answer")]
    pub(super) most: usize,
}

#[cfg(feature = "group")]
impl ToldAgain {
    /// The passes over the tables told of.
    fn read(self) -> ToldPasses {
        #[cfg(feature = "interest-answer")]
        let tells = |kind: InterestKinds| self.kinds & kind.bits() != 0;
        #[cfg(not(feature = "interest-answer"))]
        let tells = |_: InterestKinds| true;
        ToldPasses::NONE
            .with(DeclaredTable::Keyexprs, tells(InterestKinds::KEYEXPRS))
            .with(
                DeclaredTable::Subscribers,
                tells(InterestKinds::SUBSCRIBERS),
            )
            .with(DeclaredTable::Queryables, tells(InterestKinds::QUERYABLES))
            .with(DeclaredTable::Tokens, tells(InterestKinds::TOKENS))
            .with(DeclaredTable::LivelinessSubscribers, self.asks)
            .with(DeclaredTable::Interests, self.asks)
    }
}

/// Tell the group `group` names again, through `tell`, which answers whether it had room for one,
/// what stands of what `again` names that its links reach,
/// from the place `from` on in the order of the one walk of what a peer is told
/// (`SessionTables::next_declared`): the place of the first there was no room for, or of the first
/// past the most told in one call, which is told first as the walk goes on, or `None` once each was
/// told.
#[cfg(feature = "group")]
#[inline(never)]
pub(super) fn tell_group_again<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    group: super::group::NthGroup,
    again: ToldAgain,
    from: usize,
    tell: &mut dyn FnMut(&Delta<'_>) -> bool,
) -> Option<usize> {
    let reach = AnswerReach::Group(group);
    let read = again.read();
    let mut at = from;
    #[cfg(feature = "interest-answer")]
    let mut left = again.most;
    loop {
        let here = at;
        let mut said: Option<Delta<'_>> = None;
        reach.next_told(tables, &mut at, read, &mut said)?;
        let Some(change) = said else {
            continue;
        };
        #[cfg(feature = "interest-answer")]
        {
            let Some(rest) = left.checked_sub(1) else {
                return Some(here);
            };
            left = rest;
        }
        if !tell(&change) {
            return Some(here);
        }
    }
}

/// Tell the group `group`, its face's place and which of the session's groups it is, through `tell`,
/// which answers whether it had room for one, each declaration that stands, reaches it and it is not
/// held as told: whether none is left. What the session offers goes first and its asks last, which a
/// member answers. It is held as told each it took (`SessionTables::settle_owed`), and the first it did
/// not is where the next walk begins.
#[cfg(all(feature = "group", not(wz_told_at_once)))]
#[inline(never)]
pub(super) fn tell_group_held<Abi: EngineCallbacks>(
    tables: &mut super::CoopTables<Abi>,
    (at, group): (usize, super::group::NthGroup),
    tell: &mut dyn FnMut(&Delta<'_>) -> bool,
) -> bool {
    let mut reads = [ToldPasses::TOKEN_ASKS, ToldPasses::FILTER_ASKS].into_iter();
    let (mut read, mut from) = (ToldPasses::OFFERS, 0);
    loop {
        let mut said: Option<Delta<'_>> = None;
        let Some(row) = tables.next_declared(
            &mut from,
            read,
            |on| link_sets::reaches_group(on.links(), group),
            Telling::AsMade,
            |table, handle| !tables.holds(table, handle, at),
            &mut said,
        ) else {
            let Some(next) = reads.next() else {
                return true;
            };
            (read, from) = (next, 0);
            continue;
        };
        let Some(change) = said.filter(groups_hold) else {
            continue;
        };
        if !tell(&change) {
            return false;
        }
        tables.settle_owed(at, Owed::Declared(row));
    }
}

/// The group `group` had no room for `change`, the declaration of a row that stands, which it was
/// held as told as it was decided: it is held as told it no more, and owed it
/// (`GroupTx::owe_telling`).
#[cfg(all(feature = "group", wz_plans, not(wz_told_at_once)))]
#[cold]
#[inline(never)]
pub(super) fn untell_group<Abi: EngineCallbacks>(
    tables: &mut super::CoopTables<Abi>,
    (at, group): (usize, super::group::NthGroup),
    change: &Delta<'_>,
) {
    let mut from = 0;
    loop {
        let mut said: Option<Delta<'_>> = None;
        let read = ToldPasses::EVERY;
        let reach = AnswerReach::Group(group);
        let Some(row) = reach.next_told(tables, &mut from, read, &mut said) else {
            return;
        };
        if said.is_some_and(|said| declares_one_row(&said, change)) {
            tables.unsettle(at, row);
            return;
        }
    }
}

/// Whether two declarations are of one row, which its id names in its table.
#[cfg(all(feature = "group", wz_plans, not(wz_told_at_once)))]
fn declares_one_row(one: &Delta<'_>, other: &Delta<'_>) -> bool {
    match (one, other) {
        (Delta::Keyexpr(one, _), Delta::Keyexpr(other, _)) => one == other,
        (
            Delta::Entity { kind, id, .. },
            Delta::Entity {
                kind: of,
                id: other,
                ..
            },
        ) => kind == of && id == other,
        #[cfg(feature = "liveliness")]
        (Delta::Ask { id, .. }, Delta::Ask { id: other, .. }) => id == other,
        (
            Delta::Filter {
                groups: Some(one), ..
            },
            Delta::Filter {
                groups: Some(other),
                ..
            },
        ) => one.id == other.id,
        _ => false,
    }
}

/// Tell the group whose face lies at `at`, through `tell`, which answers whether it had room for one,
/// the end of each row it was told that went, in the order the rows went: whether it is owed none
/// after it. The row of each it took is let go of, and the first it did not stays in its slot, told
/// to nobody else for it (`SessionTables::next_retraction`, as a face's writer reads what a face is
/// owed). Marked as owing while any is left, so an entity withdrawn while its row stands is not
/// taken as told everywhere (`ToldState::owe_faces`).
#[cfg(all(feature = "group", not(wz_told_at_once)))]
#[inline(never)]
pub(super) fn tell_group_ends<Abi: EngineCallbacks>(
    tables: &mut super::CoopTables<Abi>,
    at: usize,
    tell: &mut dyn FnMut(&Delta<'_>) -> bool,
) -> bool {
    loop {
        let mut said: Option<Delta<'_>> = None;
        let Some(row) = tables.next_retraction(at, &mut said) else {
            tables.owes_nothing(at);
            return true;
        };
        // A group is told the end of what a write filter asked it alone, which the row's table says.
        if let Some(Delta::InterestEnds { groups, .. }) = &mut said {
            *groups = row.table == DeclaredTable::Interests;
        }
        if said.is_some_and(|end| !tell(&end)) {
            tables.owe_face(at);
            return false;
        }
        tables.settle_owed(at, Owed::Retraction(row));
    }
}

/// Whether the face at `at` is a group's, which is owed no end of a row it was told: a group's face
/// is marked as owing for those alone ([`tell_group_ends`]).
#[cfg(not(wz_told_at_once))]
fn group_owed_none<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
) -> bool {
    #[cfg(feature = "group")]
    {
        crate::engine::group_at(&core.faces, at).is_some()
            && super::tables(&core.app)
                .next_retraction(at, &mut None::<Delta<'_>>)
                .is_none()
    }
    #[cfg(not(feature = "group"))]
    {
        let _ = (core, at);
        false
    }
}

/// Whether a group told `change`, the declaration of a row, may hold it: one it is told nothing of
/// is owed no end.
#[cfg(all(feature = "group", not(wz_told_at_once)))]
fn groups_hold(change: &Delta<'_>) -> bool {
    match change {
        Delta::Entity { origin, .. } => origin.allows_remote(),
        change => change.tells_groups(),
    }
}

#[cfg(feature = "group")]
wz_session_core::thin_fn! {
    /// Where a group member's answer is written (`answer_member`): each reply offered to the group
    /// at once, and what became of it: taken, refused for want of room, or one the wire cannot
    /// carry.
    pub(super) struct MemberReplies: Fn(reply: MulticastReply<'_>) -> wz_session_mcu::group_drive::ReplyOffer;
}

/// A group member's Interest as [`answer_interest`] answers it: in the group's dialect, into the
/// group's replies, stopped at the first the group refused.
#[cfg(feature = "group")]
struct MemberAnswer<'a, 'k> {
    asked: &'a MemberAsk<'k>,
    answering: super::group::Answering,
    replies: MemberReplies<'a>,
    /// Whether the group refused the last reply offered, which stops the answer there.
    refused: bool,
}

#[cfg(feature = "group")]
impl MemberAnswer<'_, '_> {
    /// Offer `reply`: one the group refuses stops the answer at it, to be offered again where the
    /// answer goes on. A reply the wire cannot carry is answered with nothing, and the answer goes
    /// on. Out of line: each kind of the answer's replies is offered by this one body.
    #[inline(never)]
    fn reply(&mut self, reply: MulticastReply<'_>) {
        self.refused = self.replies.call(reply) == wz_session_mcu::group_drive::ReplyOffer::Refused;
    }
}

#[cfg(feature = "group")]
impl MemberAnswer<'_, '_> {
    /// Tell `step` ([`InterestAnswer`]).
    fn step(&mut self, step: AnswerStep<'_>) -> bool {
        match step {
            AnswerStep::Keyexpr(id, key) => self.keyexpr(id, key),
            AnswerStep::Entity(met) => {
                if self.asked.meets(met.key) {
                    self.entity(met);
                }
            }
            AnswerStep::End => self.end(),
        }
        self.refused
    }

    fn keyexpr(&mut self, id: ExprId, key: &str) {
        let form = self.answering.form.get();
        // A keyexpr the wire cannot carry is answered with nothing, as it was announced
        // (`Self::reply`).
        let asked = core::num::NonZero::new(id).filter(|_| self.asked.meets(key));
        if let Some(mapping_id) = asked {
            self.reply(MulticastReply::Declaration(
                LentDeclaration::KeyexprReply {
                    interest_id: self.asked.id,
                    mapping_id,
                    keyexpr: key,
                },
                form,
            ));
        }
    }

    /// The ask the tokens said in answer to this one name, `None` where they name none.
    #[cfg(feature = "liveliness")]
    fn named_ask(&self) -> Option<u64> {
        let (id, kinds) = (self.asked.id, self.asked.kinds());
        (!wz_session_core::interest_build::says_tokens_unnamed(id, kinds)).then_some(id)
    }

    fn entity(&mut self, met: Met<'_>) {
        let what = met.kind.on_group(met.complete);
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
                    #[cfg(feature = "liveliness")]
                    self.named_ask(),
                )
            });
        if let Some(reply) = reply {
            self.reply(reply);
        }
    }

    fn end(&mut self) {
        self.reply(MulticastReply::Declaration(
            LentDeclaration::FinalReply {
                interest_id: self.asked.id,
            },
            self.answering.form.get(),
        ));
    }
}

/// The answer to Interest `interest_id` that declares the entity a group is told as `what`, by
/// `id` on `keyexpr`, written in `form`: `None` for a kind this build keeps no row of. That of a
/// token names `token_ask` for the Interest.
#[cfg(feature = "group")]
fn entity_reply(
    form: wz_session_core::policy::DeclareQosExt,
    what: GroupDeclaration,
    id: u64,
    keyexpr: &str,
    interest_id: u64,
    #[cfg(feature = "liveliness")] token_ask: Option<u64>,
) -> Option<MulticastReply<'_>> {
    match what {
        GroupDeclaration::Subscriber => Some(MulticastReply::Declaration(
            LentDeclaration::SubscriberReply {
                interest_id,
                subscriber_id: id,
                keyexpr,
            },
            form,
        )),
        #[cfg(feature = "queryable")]
        GroupDeclaration::Queryable { complete } => Some(MulticastReply::Declaration(
            LentDeclaration::QueryableReply {
                interest_id,
                queryable_id: id,
                keyexpr,
                complete,
            },
            form,
        )),
        #[cfg(feature = "liveliness")]
        GroupDeclaration::Token => Some(MulticastReply::Declaration(
            LentDeclaration::TokenReply {
                token_id: id,
                keyexpr,
                interest_id: token_ask,
            },
            form,
        )),
        #[cfg(not(all(feature = "queryable", feature = "liveliness")))]
        _ => None,
    }
}

/// Answer a linked peer's CURRENT Interest, `asked`, through `sink`, its face's actions, whose link
/// is `link`, from where `progress` says it stopped: the one walk of the tables
/// ([`answer_interest`]), each subscriber, queryable and token the session held when it read the
/// Interest that the Interest asks for, `link` admits and its key meets, declared stamped with the Interest's id, then the Interest's
/// `DeclareFinal`. An AGGREGATE Interest is answered, for each kind it asks, by one declaration
/// under its own key where an entity of that kind meets it, a client's write filter matching an
/// aggregate's answer by its key: its subscribers and its queryables by the id `LinkInterest::by`
/// names, as the peer holds one declaration of a kind under an id, `0` where nothing is to follow,
/// as zenoh numbers one (`zenoh/src/net/routing/hat/broker/interests.rs` @
/// `QueryableId::default(),`), and whatever stands where no row keeps what it asks of those to come
/// (`AggregateBy::Open`). A key past the bound
/// meets no entity. A send the link refuses stops the answer there, nothing of it taken as told and
/// its `DeclareFinal` not sent, as zenoh-pico ends one
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_SET_IF_OK(ret, _z_interest_send_declare_final(zn, id, NULL));`): which aggregated
/// declarations were told by a kept row's id, which then holds them as told, and where the
/// answer goes on once the link has room, `None` once it is written whole or was refused for
/// another cause than room, which the link's room does not mend.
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
    turn: &mut AnswerTurn,
) -> (KeptTold, Option<AnswerProgress>) {
    let mut answer = LinkAnswer {
        asked,
        sink,
        subscribers: &|asked| {
            tables.any_subscription(link, &mut |_, key, origin| {
                origin.allows_remote()
                    && asked.is_none_or(|asked| {
                        wz_session_core::keyexpr_match::keyexpr_intersects(asked, key)
                    })
            })
        },
        #[cfg(feature = "queryable")]
        queryables: &|key| tables.aggregated_queryable(key, link),
        met: progress.met,
        turn: *turn,
        sent: Ok(()),
        told_kept: KeptTold::default(),
    };
    let to = InterestAnswer::over(&mut answer, LinkAnswer::<'_, '_, S>::step);
    let reach = AnswerReach::Link(link);
    let ended = asked.by.is_ended();
    // A linked peer is told no key expression as an answer: one its entities stand on goes just
    // before the first that names it, and an entry of the dictionary both ends hold is known.
    let read = ToldPasses::NONE
        .with(DeclaredTable::Subscribers, asked.subscribers && !ended)
        // Aggregated, they are read whole as the answer ends.
        .with(
            DeclaredTable::Queryables,
            asked.queryables && !asked.aggregate && !ended,
        )
        .with(DeclaredTable::Tokens, asked.tokens);
    let from =
        answer_interest(tables, reach, to, read, progress.from, progress.made_from).filter(|_| {
            answer.turn.waits()
                || answer.sent == Err(wz_session_core::send_wire_error::SendWireError::NoRoom)
        });
    *turn = answer.turn;
    // An ended Interest has no row to hold it: another kept under its id is another Interest.
    answer.told_kept.whole = answer.sent.is_ok() && !answer.turn.waits() && !ended;
    (
        answer.told_kept,
        from.map(|from| AnswerProgress {
            from,
            made_from: progress.made_from,
            met: answer.met,
        }),
    )
}

/// Answer `asked` through `sink`, its face's actions, whose link is `link`, from `start`
/// ([`answer_link`]): which aggregated declarations were told by its kept row's id. What
/// is left of it is kept in `owed`, written where it is kept, where the link had no room or the turn
/// `owed` holds was spent, and no answer is left there where nothing is left. With no `sink`, another send holding its face's
/// place, nothing is written and it is kept from `start`.
// One body for an Interest answered as it is read and for one kept owed behind another's answer.
#[cfg(feature = "interest-answer")]
#[inline(never)]
pub(super) fn answer_link_from<
    S: wz_session_core::response_sink::DeclareReplySink + ?Sized,
    Abi: EngineCallbacks,
>(
    tables: &super::CoopTables<Abi>,
    asked: &LinkInterest<'_>,
    start: AnswerProgress,
    link: FaceLink,
    sink: Option<&S>,
    owed: &mut OwedAnswers,
) -> KeptTold {
    let (mut told_kept, stopped) = match sink {
        Some(sink) => answer_link(tables, asked, start, link, sink, &mut owed.turn),
        None => (KeptTold::default(), Some(start)),
    };
    match stopped {
        Some(progress) => {
            told_kept.keeps_key = OwedAnswer::keep_link(&mut owed.head, asked, progress);
        }
        None => owed.head = None,
    }
    told_kept
}

/// How far an answer went ([`answer_link`], [`answer_member`]): the row it goes on from, the id
/// from which an entity was declared after the Interest was read, and, for a linked peer's, what it
/// met so far of each kind an AGGREGATE Interest asks, and which of the end's declarations it told.
#[cfg(any(feature = "interest-answer", feature = "group"))]
#[derive(Clone, Copy)]
pub(super) struct AnswerProgress {
    from: usize,
    made_from: Option<EntityId>,
    #[cfg(feature = "interest-answer")]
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
}

#[cfg(any(feature = "interest-answer", feature = "group"))]
impl AnswerProgress {
    /// An answer not begun, to an Interest `tables` hold the declarations of as it is read: an
    /// entity they number from here on is told by the Interest's FUTURE half, or to a group by the
    /// entity's own declaration, and not by the answer, however far it has gone when the entity is
    /// declared.
    pub(super) fn start<Abi: EngineCallbacks>(tables: &super::CoopTables<Abi>) -> Self {
        Self::made_from(tables.next_entity_id())
    }

    /// The place of the row the answer stopped at, or past the last where its end alone is left.
    #[cfg(feature = "group")]
    pub(super) fn stopped_at(&self) -> usize {
        self.from
    }

    /// An answer not begun, to an Interest read once the session had numbered its entities up to
    /// `made_from` (`None` where it had no id left): one its read kept owed while the answer to
    /// an earlier Interest of the same link was under way begins from what it was read under.
    pub(super) fn made_from(made_from: Option<EntityId>) -> Self {
        Self {
            from: 0,
            made_from,
            #[cfg(feature = "interest-answer")]
            met: AnswerMet {
                subscribers: false,
                #[cfg(feature = "liveliness")]
                tokens: false,
                told: 0,
            },
        }
    }
}

/// What an answer met of the subscribers and the tokens an AGGREGATE Interest asks, and which of
/// the end's declarations it told already ([`TOLD_SUBSCRIBERS`] and its siblings).
#[cfg(feature = "interest-answer")]
#[derive(Clone, Copy)]
struct AnswerMet {
    subscribers: bool,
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

/// Where the key of an owed answer's Interest lies ([`OwedAnswer::key`]).
#[cfg(any(feature = "interest-answer", feature = "group"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum OwedKeyAt {
    /// In `OwedAnswer::key_text`.
    Here,
    /// In a row of the peer's side (`TableViewMut::under_way_key`): a linked peer's, longer than the
    /// text's place.
    #[cfg(feature = "interest-answer")]
    Row,
}

/// An Interest whose answer stopped where its face had no room, a linked peer's or a group
/// member's, kept past the frame it came in, its key copied, with how far its answer went: what
/// a link's records owe (`OwedAnswers::head`), or a group's row (`group::RowCells`). One
/// a face at most: the Interests a link reads after it are kept owed in the rows of its peer's
/// side until it is written (`OwedAnswers`), and a group answers another member's Interest with
/// nothing while it is owed.
#[cfg(any(feature = "interest-answer", feature = "group"))]
pub(super) struct OwedAnswer {
    /// The Interest's id, as its asker reads the one it is answered under.
    id: InterestId,
    /// Whether a member's Interest asks for the key expressions the group is told.
    #[cfg(feature = "group")]
    keyexprs: bool,
    subscribers: bool,
    queryables: bool,
    tokens: bool,
    #[cfg(feature = "interest-answer")]
    aggregate: bool,
    /// The key its Interest restricts it to, a member's `Option` among them, its text in
    /// `key_text` or in a row ([`OwedKeyAt`]). A member's key past the bound asks no kind (`MemberAsk::reaching_nothing`) and
    /// is kept as every key.
    key: LinkKey<OwedKeyAt>,
    /// The key's text when `key` says it lies here, empty otherwise, in a buffer of the build's
    /// longest key of its own (`MAX_KEYEXPR_BYTES`).
    key_text: KeyexprBuf,
    #[cfg(feature = "interest-answer")]
    by: AggregateBy,
    progress: AnswerProgress,
    /// The member whose Interest a group's answer answers ([`Self::asked_by`]), kept where the
    /// build's domain holds `answer-once`, for the next Interest of that member's id to be known.
    /// Its tag lies in 32 bits (`wire_id::entity_sender`); a `u64` would align the answer to one even
    /// where none is kept.
    #[cfg(feature = "group")]
    asker: [u32; ANSWER_ONCE_ALLOWED as usize],
}

/// What a link's read owes the Interests its peer asked: the answer it goes on with (`head`), the
/// first that stopped where the link had no room or its face's place was held, and whether the
/// rows of the peer's side, which keep owed each Interest read after it
/// (`TableViewMut::owe_link_interest`), hold their quota (`full`). The read goes on past an
/// Interest while one is owed, and stops only where one more could not be kept: the peer's
/// Interests do not stop its data.
///
/// Laid out as declared (`repr(C)`), the two marks each step reads first (`peer_row`, "Lines").
#[cfg(feature = "interest-answer")]
#[derive(Default)]
#[repr(C)]
pub(super) struct OwedAnswers {
    pub(super) full: bool,
    /// Whether the frame the face reads put off answers its end writes ([`PutOff`]).
    pub(super) put_off: PutOff,
    /// What is left of the turn the last step of the answers was ([`AnswerTurn`]).
    pub(super) turn: AnswerTurn,
    pub(super) head: Option<OwedAnswer>,
}

#[cfg(feature = "interest-answer")]
impl OwedAnswers {
    /// Whether an answer is owed.
    pub(super) fn owes(&self) -> bool {
        self.head.is_some()
    }

    /// Whether the read stops before its next record: an answer is owed and no other Interest
    /// could be kept owed beside it. Answers a frame put off stop nothing: an Interest no row
    /// could keep owed beside them has them written first, and is answered as it is read.
    pub(super) fn stops(&self) -> bool {
        self.head.is_some() && self.full
    }
}

/// Whether the build's domain of `repeated-current-interest` holds `answer-once`: where it does
/// not, no face puts off the answers of its frames ([`PutOff`]) nor keeps who asked an owed answer
/// of a group, and none of it is in the image.
#[cfg(any(feature = "interest-answer", feature = "group"))]
pub(super) const ANSWER_ONCE_ALLOWED: bool =
    <wz_session_core::policy::RepeatedCurrentInterest as wz_session_core::policy_binding::PolicyValue>::DOMAIN
        .contains_index(wz_session_core::policy::RepeatedCurrentInterest::AnswerOnce as usize);

/// Whether a face put off to the end of the frame it reads the answers of the CURRENT Interests
/// that frame asked, as a session whose `repeated-current-interest` is `answer-once` answers
/// them: every Interest of the frame is then not begun when the next of its id is read, which
/// stands beside it or takes its place. In no byte where the build's domain leaves `answer-once`
/// out, where it never is.
#[cfg(any(feature = "interest-answer", feature = "group"))]
#[derive(Clone, Copy, Default)]
pub(super) struct PutOff([bool; ANSWER_ONCE_ALLOWED as usize]);

/// What is left of a turn of the answers a session whose replays are paced
/// (`declaration-sync-pacing`) writes a link, over every Interest one step of them answers: one over how
/// many declarations more it tells, the pace's burst at first, or `None` once one of them is left for a
/// later turn. An answer is as long as a replay, and the peer has no more room for it. So are the answers
/// its queryables' programs go on with that it writes a group, each reply counted as a declaration is. In
/// no byte where no session of the build is paced.
#[cfg(any(feature = "interest-answer", wz_replies_paced))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AnswerTurn([Option<NonZeroU16>; ReplayPacing::REACHABLE as usize]);

#[cfg(any(feature = "interest-answer", wz_replies_paced))]
impl AnswerTurn {
    /// A turn whose answers wait for its time, none of them written.
    pub(super) const TO_COME: Self = Self([None; ReplayPacing::REACHABLE as usize]);

    /// What a turn that tells all there is has left, and one of a burst no table's rows fill.
    const UNBOUNDED: NonZeroU16 = NonZeroU16::MAX;

    /// A turn of a session paced by `pacing`.
    fn of(pacing: Option<ReplayPacing>) -> Self {
        Self::after(0, pacing)
    }

    /// What `told` declarations leave of such a turn.
    fn after(told: usize, pacing: Option<ReplayPacing>) -> Self {
        let left = pacing
            .and_then(|pace| u16::try_from(pace.burst().saturating_sub(told)).ok())
            .and_then(|left| NonZeroU16::MIN.checked_add(left));
        Self([Some(left.unwrap_or(Self::UNBOUNDED)); ReplayPacing::REACHABLE as usize])
    }

    /// Whether the turn tells no declaration more.
    fn spent(self) -> bool {
        self.0
            .first()
            .is_some_and(|left| left.is_none_or(|left| left == NonZeroU16::MIN))
    }

    /// How many replies more the turn tells.
    #[cfg(wz_replies_paced)]
    fn tells(self) -> usize {
        match self.0.first() {
            None | Some(Some(Self::UNBOUNDED)) => usize::MAX,
            Some(left) => left.map_or(0, |left| usize::from(left.get() - 1)),
        }
    }

    /// What `told` replies, at most what it [`Self::tells`], leave of the turn.
    #[cfg(wz_replies_paced)]
    fn less(self, told: usize) -> Self {
        Self(self.0.map(|left| match left {
            Some(Self::UNBOUNDED) => left,
            left => left.map(|left| {
                let told = u16::try_from(told).unwrap_or(u16::MAX);
                NonZeroU16::new(left.get().saturating_sub(told)).unwrap_or(NonZeroU16::MIN)
            }),
        }))
    }

    /// Take the place of one declaration in the turn: whether it had one.
    #[cfg(feature = "interest-answer")]
    fn takes(&mut self) -> bool {
        let Some(left) = self.0.first_mut() else {
            return true;
        };
        *left = match *left {
            Some(Self::UNBOUNDED) => return true,
            left => left.and_then(|left| NonZeroU16::new(left.get() - 1)),
        };
        left.is_some()
    }

    /// Whether what is owed waits for the turn after it.
    #[cfg(feature = "interest-answer")]
    pub(super) fn waits(self) -> bool {
        self.0.contains(&None)
    }
}

#[cfg(any(feature = "interest-answer", feature = "group"))]
impl PutOff {
    /// Note that the frame put an answer off.
    pub(super) fn put_off(&mut self) {
        if let Some(put_off) = self.0.first_mut() {
            *put_off = true;
        }
    }

    /// Whether the frame put an answer off.
    pub(super) fn any(self) -> bool {
        self.0.contains(&true)
    }
}

#[cfg(any(feature = "interest-answer", feature = "group"))]
impl OwedAnswer {
    /// Keep `asked`, a group member's Interest whose answer stopped where `progress` says, in
    /// `owed`, written where it is kept, as the key's buffer is the row's largest part: whether it
    /// is kept, which one with a key longer than the session composes one, which no row's key is,
    /// is not, `owed` left empty.
    #[cfg(feature = "group")]
    pub(super) fn keep_member(
        owed: &mut Option<Self>,
        asked: &MemberAsk<'_>,
        progress: AnswerProgress,
    ) -> bool {
        let kept = owed.insert(Self {
            id: interest_id_as_read(asked.id),
            keyexprs: asked.keyexprs,
            subscribers: asked.subscribers,
            queryables: asked.queryables,
            tokens: asked.tokens,
            #[cfg(feature = "interest-answer")]
            aggregate: false,
            key: LinkKey::Every,
            key_text: KeyexprBuf::new(),
            #[cfg(feature = "interest-answer")]
            by: AggregateBy::Current,
            progress,
            asker: [0; ANSWER_ONCE_ALLOWED as usize],
        });
        if let Some(key) = asked.key {
            if kept.key_text.push_str(key).is_err() {
                *owed = None;
                return false;
            }
            kept.key = LinkKey::Key(OwedKeyAt::Here);
        }
        true
    }

    /// The member's Interest it keeps, as it was asked ([`Self::keep_member`]), and how far its
    /// answer went, which the answer goes on from and moves where it is kept
    /// ([`answer_member`]).
    #[cfg(feature = "group")]
    pub(super) fn member_answer(&mut self) -> (MemberAsk<'_>, &mut AnswerProgress) {
        let Self {
            id,
            keyexprs,
            subscribers,
            queryables,
            tokens,
            key,
            key_text,
            progress,
            ..
        } = self;
        let key_text: &KeyexprBuf = key_text;
        let asked = MemberAsk {
            id: u64::from(*id),
            keyexprs: *keyexprs,
            subscribers: *subscribers,
            queryables: *queryables,
            tokens: *tokens,
            key: match key {
                LinkKey::Key(_) => Some(key_text.as_str()),
                _ => None,
            },
        };
        (asked, progress)
    }

    /// Note `member` as the member whose Interest it answers, where the build keeps it.
    #[cfg(feature = "group")]
    pub(super) fn asked_by(&mut self, member: u64) {
        self.asker.fill(Self::asker_of(member));
    }

    /// The member of the tag `member` as it is kept ([`Self::asker`]).
    #[cfg(feature = "group")]
    fn asker_of(member: u64) -> u32 {
        wz_session_core::wire_id::sender_tag(member) as u32
    }

    /// Whether it answers the Interest `id` of `member` ([`Self::asked_by`]).
    #[cfg(feature = "group")]
    pub(super) fn answers_member(&self, member: u64, id: u64) -> bool {
        let member = Self::asker_of(member);
        self.id == interest_id_as_read(id) && self.asker.iter().all(|asker| *asker == member)
    }

    /// Whether `ask` asks what the member's Interest it keeps asks: the same kinds, under the same
    /// key.
    #[cfg(feature = "group")]
    pub(super) fn asks_as_member(&self, ask: &MemberAsk<'_>) -> bool {
        let key = match self.key {
            LinkKey::Key(_) => Some(self.key_text.as_str()),
            _ => None,
        };
        self.keyexprs == ask.keyexprs
            && self.subscribers == ask.subscribers
            && self.queryables == ask.queryables
            && self.tokens == ask.tokens
            && key == ask.key
    }

    /// The member's Interest it keeps, as it was asked ([`Self::keep_member`]), read alone.
    #[cfg(all(test, feature = "group"))]
    fn member_ask(&self) -> MemberAsk<'_> {
        MemberAsk {
            id: u64::from(self.id),
            keyexprs: self.keyexprs,
            subscribers: self.subscribers,
            queryables: self.queryables,
            tokens: self.tokens,
            key: match self.key {
                LinkKey::Key(_) => Some(self.key_text.as_str()),
                _ => None,
            },
        }
    }
}

#[cfg(feature = "interest-answer")]
impl OwedAnswer {
    /// The id of the Interest it answers.
    #[cfg(feature = "interest-answer")]
    pub(super) fn id(&self) -> u64 {
        u64::from(self.id)
    }

    /// Whether it answers the Interest `id`, whose end or asking again ends it: not one that takes back
    /// what an ended Interest was told, whose id its asker may give another.
    pub(super) fn answers(&self, id: u64) -> bool {
        self.id == interest_id_as_read(id) && !self.by.is_ended()
    }

    /// Whether it takes back what an ended Interest was told ([`AggregateBy::Ended`]).
    pub(super) fn takes_back(&self) -> bool {
        self.by.is_ended()
    }

    /// How far its answer went.
    pub(super) fn progress(&self) -> AnswerProgress {
        self.progress
    }

    /// The answer, gone as far as `progress` says, where it is kept.
    pub(super) fn went(&mut self, progress: AnswerProgress) {
        self.progress = progress;
    }

    /// Keep `asked`, a linked peer's Interest whose answer stopped where `progress` says, in
    /// `owed`, written where it is kept, as the key's buffer is the row's largest part. Whether its
    /// key is longer than that buffer, as one lent where its frame lies or from the peer's names may be:
    /// a row of the peer's side is to keep it then (`KeptTold::keeps_key`).
    pub(super) fn keep_link(
        owed: &mut Option<Self>,
        asked: &LinkInterest<'_>,
        progress: AnswerProgress,
    ) -> bool {
        let kept = owed.insert(Self {
            id: interest_id_as_read(asked.id),
            #[cfg(feature = "group")]
            keyexprs: false,
            subscribers: asked.subscribers,
            queryables: asked.queryables,
            tokens: asked.tokens,
            aggregate: asked.aggregate,
            key: LinkKey::Every,
            key_text: KeyexprBuf::new(),
            by: asked.by,
            progress,
            #[cfg(feature = "group")]
            asker: [0; ANSWER_ONCE_ALLOWED as usize],
        });
        match asked.key {
            LinkKey::Every => {}
            LinkKey::Key(key) => {
                if kept.key_text.push_str(key).is_err() {
                    kept.key = LinkKey::Key(OwedKeyAt::Row);
                    return true;
                }
                kept.key = LinkKey::Key(OwedKeyAt::Here);
            }
            LinkKey::PastBound => kept.key = LinkKey::PastBound,
        }
        false
    }

    /// Whether a row of the peer's side keeps its Interest's key ([`Self::keep_link`]).
    pub(super) fn key_in_row(&self) -> bool {
        self.key == LinkKey::Key(OwedKeyAt::Row)
    }

    /// The Interest it keeps, as it was asked, `in_row` the key a row of the peer's side keeps for it
    /// ([`Self::key_in_row`]). One no row could keep is asked as one past the bound: what it
    /// asks after is lost with it, and its answer ends.
    pub(super) fn asked<'a>(&'a self, in_row: Option<&'a str>) -> LinkInterest<'a> {
        LinkInterest {
            id: u64::from(self.id),
            subscribers: self.subscribers,
            queryables: self.queryables,
            tokens: self.tokens,
            aggregate: self.aggregate,
            key: match self.key {
                LinkKey::Every => LinkKey::Every,
                LinkKey::Key(OwedKeyAt::Here) => LinkKey::Key(self.key_text.as_str()),
                LinkKey::Key(OwedKeyAt::Row) => in_row.map_or(LinkKey::PastBound, LinkKey::Key),
                LinkKey::PastBound => LinkKey::PastBound,
            },
            by: self.by,
        }
    }
}

/// A linked peer's Interest as [`answer_interest`] answers it: through its face's actions, and,
/// for an AGGREGATE Interest, what it met of each kind it asks. Stopped at the first send its link
/// refused.
#[cfg(feature = "interest-answer")]
struct LinkAnswer<'a, 'k, S: wz_session_core::response_sink::DeclareReplySink + ?Sized> {
    asked: &'a LinkInterest<'k>,
    sink: &'a S,
    /// Whether a subscriber the peer may be told of stands on a key, `None` for every key.
    subscribers: &'a dyn Fn(Option<&str>) -> bool,
    /// What the one declaration that answers for the queryables on a key says
    /// (`SessionTables::aggregated_queryable`).
    #[cfg(feature = "queryable")]
    queryables: &'a dyn Fn(&str) -> Option<bool>,
    met: AnswerMet,
    /// What is left of the turn it is written in.
    turn: AnswerTurn,
    /// What its last send came to.
    sent: wz_session_core::response_sink::ReplySent,
    /// What was declared by a kept row's id.
    told_kept: KeptTold,
}

#[cfg(feature = "interest-answer")]
impl<S: wz_session_core::response_sink::DeclareReplySink + ?Sized> LinkAnswer<'_, '_, S> {
    /// Whether the link took `sent`: one it refused stops the answer.
    fn took(&mut self, sent: wz_session_core::response_sink::ReplySent) -> bool {
        self.sent = sent;
        sent.is_ok()
    }
}

#[cfg(feature = "interest-answer")]
impl<S: wz_session_core::response_sink::DeclareReplySink + ?Sized> LinkAnswer<'_, '_, S> {
    /// Tell `step` ([`InterestAnswer`]): no key expression is one of them (`answer_link`).
    fn step(&mut self, step: AnswerStep<'_>) -> bool {
        match step {
            #[cfg(feature = "group")]
            AnswerStep::Keyexpr(..) => {}
            AnswerStep::Entity(met) => {
                if self.meets(met.key) {
                    // One an aggregate answers for is told with the end.
                    if !self.asked.aggregate && !self.turn.takes() {
                        return true;
                    }
                    self.entity(met);
                }
            }
            AnswerStep::End => self.end(),
        }
        self.sent.is_err()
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
        #[cfg(feature = "keyexpr-declare-on-use")]
        if let Some(sent) = self.on_own_key(&met) {
            let _ = self.took(sent);
            return;
        }
        match met.kind {
            DeclaredKind::Subscriber => {
                if asked.aggregate {
                    self.met.subscribers = true;
                } else {
                    let sent = self.sink.send_declare_subscriber_reply(id, key, asked.id);
                    let _ = self.took(sent);
                }
            }
            #[cfg(feature = "queryable")]
            DeclaredKind::Queryable => {
                let sent = self
                    .sink
                    .send_declare_queryable_reply(id, key, met.complete, asked.id);
                let _ = self.took(sent);
            }
            #[cfg(feature = "liveliness")]
            DeclaredKind::Token => {
                if asked.aggregate {
                    self.met.tokens = true;
                } else {
                    let sent = self.sink.send_declare_token_reply(id, key, asked.id);
                    let _ = self.took(sent);
                }
            }
            // A build without one of these kinds holds no row of it.
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    /// Take back what the peer was told by `id` for an Interest it ended
    /// ([`AggregateBy::Ended`]): once each, as the end of an id it does not know ends zenoh-pico's
    /// session (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`).
    fn take_back(&mut self, id: u64) {
        if self.asked.subscribers && self.met.told & TOLD_SUBSCRIBERS == 0 {
            let sent = self.sink.send_undeclare_subscriber_reply(id);
            if !self.took(sent) {
                return;
            }
            self.met.told |= TOLD_SUBSCRIBERS;
        }
        #[cfg(feature = "queryable")]
        if self.asked.queryables {
            let sent = self.sink.send_undeclare_queryable_reply(id);
            let _ = self.took(sent);
        }
    }

    /// Tell `met` by the declaration its key stands on, where the peer is told one before its first
    /// use: what the send came to, or `None` for an entity told by its whole key. A token is, as
    /// every other send of one names it (`entity_key_on_link`), and an aggregate is told by the key
    /// that was asked.
    #[cfg(feature = "keyexpr-declare-on-use")]
    fn on_own_key(&self, met: &Met<'_>) -> Option<wz_session_core::response_sink::ReplySent> {
        let (keyed, complete) = (met.kind == DeclaredKind::Subscriber, false);
        #[cfg(feature = "queryable")]
        let (keyed, complete) = match met.kind {
            DeclaredKind::Queryable => (true, met.complete),
            _ => (keyed, complete),
        };
        if !keyed || self.asked.aggregate {
            return None;
        }
        let (id, asked) = (u64::from(met.id), self.asked.id);
        self.sink
            .send_reply_on_own_key(met.kind, id, met.named, complete, asked)
    }

    fn end(&mut self) {
        let (asked, sink) = (self.asked, self.sink);
        if asked.by.is_ended() {
            return self.take_back(u64::from(asked.by.id()));
        }
        // An Interest that names no key is answered under the key every key meets.
        let own = match asked.key {
            LinkKey::Key(key) => key,
            LinkKey::Every | LinkKey::PastBound => "**",
        };
        let (id, open) = (u64::from(asked.by.id()), asked.by.is_open());
        // Those that stand now: the last one met may have gone while the answer waited for room,
        // and the row kept, told nothing yet, had no end of it to tell.
        let asked_key = match asked.key {
            LinkKey::Key(key) => Some(key),
            LinkKey::Every | LinkKey::PastBound => None,
        };
        if (self.met.subscribers || open && asked.subscribers)
            && self.met.told & TOLD_SUBSCRIBERS == 0
        {
            if open || (self.subscribers)(asked_key) {
                let sent = sink.send_declare_subscriber_reply(id, own, asked.id);
                if !self.took(sent) {
                    return;
                }
                self.told_kept.subscribers = asked.by.is_kept();
            }
            self.met.told |= TOLD_SUBSCRIBERS;
        }
        #[cfg(feature = "queryable")]
        if asked.aggregate
            && asked.queryables
            && asked.key != LinkKey::PastBound
            && self.met.told & TOLD_QUERYABLES == 0
        {
            // Those that stand now: one that came or went since the Interest was read moved the kept
            // row's word of them already, and the end says that word once more. One told with none
            // that stands is not complete: a querier takes a complete one ahead of the others
            // (`zenoh/src/net/routing/dispatcher/queries.rs` @ `QueryTarget::BestMatching => {`).
            if let Some(complete) = (self.queryables)(own).or(open.then_some(false)) {
                let sent = sink.send_declare_queryable_reply(id, own, complete, asked.id);
                if !self.took(sent) {
                    return;
                }
                self.told_kept.queryables = asked.by.is_kept().then_some(complete);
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
}

/// Whether the peer of a face is told a subscriber only where a FUTURE Interest its row keeps asks
/// for it: a client's held south of the session (`facts`, what its link
/// said as it came up), of a session that asks its faces (`asks`, [`EngineHalf::asks_faces`]); any
/// other face is told every change. One of them sent the end of the initial declarations is told every
/// subscriber too, beside what its Interests ask for (`Replays::start_link_replay`). What it is not told counts as told in the tables, which owe it nothing
/// of it, so what its peer holds is read through its Interests ([`Replays::held_by_peer`]).
#[cfg(feature = "interest-answer")]
fn told_as_asked(asks: bool, facts: Option<&super::UpFacts>) -> bool {
    asks && facts.is_some_and(|facts| facts.asked.is_client_south())
}

/// A change of the declarations offered a face's link, by the writer of what a face is owed
/// (`Replays::tell_owed`) and by that of the rows an operation declares (`Replays::tell_made`).
#[cfg(not(wz_told_at_once))]
struct Offer<'f, 'r, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> {
    reach: &'f Reach<'r, C, L>,
    wire: &'f super::FaceLink<'f, C, L, Abi>,
    /// The interest id a declaration's envelope carries (`Replay::push_id`).
    push_id: PushId,
    /// Whether the peer is told a subscriber only where one of the Interests `row` keeps asks for it
    /// ([`told_as_asked`]).
    #[cfg(feature = "interest-answer")]
    asks: bool,
    /// The face's place, by which the tables say what it was told.
    at: usize,
    /// What the face's peer declared and asked.
    row: &'f mut super::registry::FaceRow,
    /// Whether the session owes the face the change still where its link refuses it, which an
    /// operation that takes a refused one back does not.
    owed: bool,
    /// Whether a stream refused a change with its sends ended: they stay so, so the write stops.
    sends_ended: bool,
    /// Whether the link took a message of what the peer is told as it asks, one that takes no part of
    /// a paced turn or one of a change it did not take whole: progress of the replay all the same.
    #[cfg(feature = "interest-answer")]
    took_any: bool,
}

#[cfg(not(wz_told_at_once))]
impl<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>
    Offer<'_, '_, C, L, Abi>
{
    /// Whether the face is told nothing of `change`, the declaration of the row `row` names: of a
    /// key expression told by match (`SessionTables::tells_by_match`), one the face was told
    /// already, or one its peer declared nothing for, which `answered` says it did.
    #[inline(always)]
    fn passes_over(
        &self,
        read: &super::CoopTables<Abi>,
        row: DeclaredRow,
        change: &Delta<'_>,
        answered: bool,
    ) -> bool {
        let Delta::Keyexpr(_, key) = change else {
            return false;
        };
        // A key whose telling a peer's answer decides was told to no face before it.
        read.tells_by_match()
            && !answered
            && (read.is_told(row, self.at)
                || row
                    .handle()
                    .is_some_and(|handle| read.told_by_match(handle))
                    && !super::registry::face_reaches(self.row, key))
    }

    /// Have `change`, of the row `row` names, name its key whole where it is an Interest whose key the
    /// face does not hold: one names its key by the declaration told ahead of it, or in its frame.
    #[inline(always)]
    fn name_on_face(
        &self,
        read: &super::CoopTables<Abi>,
        row: DeclaredRow,
        change: &mut Delta<'_>,
    ) {
        if row.table == DeclaredTable::Interests && !read.names_filter_on(row, self.at) {
            change.ask_whole();
        }
    }

    /// Tell the face through `tells`, handed what sends it one message and what its peer asked: what
    /// its link did with them. One told unasked takes no part of a paced turn: the end of the push is
    /// not held back for it, which a query of the peer's waits for (`Replays::holds_chains`).
    // Out of line, as `tell_asked` is.
    #[cfg(feature = "interest-answer")]
    #[inline(never)]
    fn as_asked(
        &mut self,
        tells: impl FnOnce(&mut TellOne<'_>, AskingPeer<'_>) -> Option<bool>,
    ) -> Wrote {
        let ended = &mut self.sends_ended;
        let took_any = &mut self.took_any;
        let mut wrote = false;
        let took = tells(
            &mut |delta: &Delta<'_>, asked| match self.reach.send(
                self.wire,
                Some(delta),
                None,
                self.push_id,
                self.owed,
                ended,
            ) {
                Wrote::NoRoom | Wrote::Apart => None,
                told => {
                    *took_any |= told == Wrote::Took;
                    wrote |= asked && told == Wrote::Took;
                    Some(told != Wrote::Refused)
                }
            },
            self.row.peer.subscribers_mut(),
        );
        match took {
            // Where no replay is paced nothing reads the two apart.
            Some(true) if ReplayPacing::REACHABLE && !wrote => Wrote::Untold,
            Some(true) => Wrote::Took,
            Some(false) => Wrote::Refused,
            None => Wrote::NoRoom,
        }
    }

    /// Send `change`, of the row `row` names, read off `read`, with the key expression's message
    /// `key` in its frame: what the link did with it, [`Wrote::Apart`] where one frame does not
    /// hold the two. `change` is left as the link was sent it: its key named as the face holds it
    /// ([`Self::name_on_face`]).
    // In its caller's frame, which holds the change.
    #[inline(always)]
    fn change(
        &mut self,
        read: &super::CoopTables<Abi>,
        row: DeclaredRow,
        change: &mut Delta<'_>,
        key: Option<&KeyBeside<'_>>,
    ) -> Wrote {
        if key.is_none() {
            self.name_on_face(read, row, change);
        }
        #[cfg(feature = "interest-answer")]
        if self.asks {
            return self.change_as_asked(read, change, key);
        }
        let (push_id, owed) = (self.push_id, self.owed);
        let ended = &mut self.sends_ended;
        (self.reach).send_here(self.wire, Some(change), key, push_id, owed, ended)
    }

    /// [`Self::change`] of one an operation made, over what its rows are told over: named by
    /// [`MadeWalk::next`], and owed to nobody.
    // Its send is made in the frame of its one caller: a frame of its own would stand under every
    // write of a declaration.
    #[inline(always)]
    fn change_made(
        &mut self,
        read: &super::CoopTables<Abi>,
        change: &Delta<'_>,
        key: Option<&KeyBeside<'_>>,
        over: MadeOver<'_, C, L>,
    ) -> Wrote {
        #[cfg(feature = "interest-answer")]
        if self.asks {
            return self.change_as_asked(read, change, key);
        }
        let _ = read;
        let push_id = self.push_id;
        let ended = &mut self.sends_ended;
        #[cfg(wz_plans)]
        {
            send_change(
                Some(change),
                key,
                push_id,
                Some(RoomAsk::Tries),
                ended,
                over,
            )
        }
        #[cfg(not(wz_plans))]
        over.send_made(self.wire, change, key, push_id, ended)
    }

    /// [`Self::change`] where the face is told what its peer asks for: a peer told of its own
    /// Interests' keys is told each by the change's own walk, so a change with a `key` goes apart.
    #[cfg(feature = "interest-answer")]
    #[inline(always)]
    fn change_as_asked(
        &mut self,
        read: &super::CoopTables<Abi>,
        change: &Delta<'_>,
        key: Option<&KeyBeside<'_>>,
    ) -> Wrote {
        if key.is_some() {
            return Wrote::Apart;
        }
        self.as_asked(|tell, peer| tell_asked(tell, change, peer, read))
    }
}

/// What [`MadeWalk::next`] found.
#[cfg(not(wz_told_at_once))]
enum MadeNext {
    /// A change to send.
    Send,
    /// One that is sent to nobody: what its telling came to.
    Is(Wrote),
    /// No row is left.
    End,
}

/// The rows an operation declares as one face is told them (`Replays::tell_made`): what its writer keeps
/// from one message to the next.
// Read and moved in calls of their own: a send stands on what is kept here, and on nothing it was
// found by.
#[cfg(not(wz_told_at_once))]
struct MadeWalk<'w> {
    made: &'w Made,
    /// The key of the operation's declaration (`Legs::about`).
    about: &'w str,
    face: ToldFace,
    asks: Asks,
    /// The first row not told yet.
    from: usize,
    /// The row the change at hand was read of: the one at `from`, or the one behind it where the
    /// key's message goes in the change's frame.
    told: Owed,
    /// Whether what the peers answered for the key is what this face does.
    answered: bool,
    /// Whether the face holds the entity's own key: not where it was passed over for one.
    holds_key: bool,
    /// Whether two rows may go in one frame: not where the link just took neither of them so.
    pairs: bool,
    /// Whether the link refused the retraction the operation answers for.
    unsent: bool,
}

#[cfg(not(wz_told_at_once))]
impl<'w> MadeWalk<'w> {
    /// The row of the change at hand.
    #[inline(always)]
    fn row(&self) -> DeclaredRow {
        let (Owed::Declared(row) | Owed::Retraction(row)) = self.told;
        row
    }

    /// The change whose refusal is the operation's answer, where it is the one at hand: each
    /// declaration of one that declares, and the one retraction an undeclaration answers for.
    fn whole(&self) -> Option<Owed> {
        self.made.whole.filter(|whole| match whole {
            Owed::Declared(_) => matches!(self.told, Owed::Declared(_)),
            Owed::Retraction(_) => self.told == *whole,
        })
    }

    /// Read the next change `offer`'s face is told into `said`, and into `key` the message of the key
    /// expression that goes in its frame, both handed empty. A key and the entity made on it are
    /// read one after the other, one whole change held at a time, and a key whose entity goes apart is
    /// read again to go alone.
    #[inline(never)]
    fn next<'t, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
        &mut self,
        read: &'t super::CoopTables<Abi>,
        offer: &Offer<'_, '_, C, L, Abi>,
        key: &mut Option<KeyBeside<'t>>,
        said: &mut Option<Delta<'t>>,
    ) -> MadeNext
    where
        'w: 't,
    {
        let made = self.made;
        loop {
            let next = self.from.saturating_add(1);
            let Some(row) = made.row(self.from) else {
                return MadeNext::End;
            };
            self.told = match key {
                Some(_) => made.row(next).unwrap_or(row),
                None => row,
            };
            let named = self.row();
            #[cfg(test)]
            if let Some((on, change)) = made.said::<Delta<'_>>(self.told, self.about) {
                assert_said(read, named, on, &change);
            }
            *said = None;
            let spoken = match (self.told, &made.says) {
                (Owed::Declared(row), Some(says)) => says.say_to(row, self.about, self.face, said),
                _ => false,
            };
            if !spoken {
                read.say_owed(offer.at, self.told, self.face, Telling::AsMade, said);
            }
            let Some(change) = said else {
                // A row that tells this face nothing is no row it is held as told.
                match key.take() {
                    Some(_) => self.pairs = false,
                    None => self.from = next,
                }
                continue;
            };
            if key.is_none() && offer.passes_over(read, named, change, self.answered) {
                self.holds_key = false;
                self.from = next;
                continue;
            }
            if key.is_none() && self.pairs {
                match (&*change, made.row(next)) {
                    (Delta::Keyexpr(id, text), Some(Owed::Declared(_))) => {
                        *key = KeyBeside::declared(*id, text);
                        if key.is_some() {
                            continue;
                        }
                    }
                    (
                        Delta::EntityGone { .. } | Delta::InterestEnds { .. },
                        Some(Owed::Retraction(gone)),
                    ) => *key = read.key_gone(offer.at, gone).and_then(KeyBeside::retracted),
                    _ => {}
                }
            }
            return match (&*change, self.asks.asked(named, change)) {
                _ if key.is_some_and(KeyBeside::goes_ahead) && !change.goes_with_its_key() => {
                    MadeNext::Is(Wrote::Apart)
                }
                (Delta::Unnamed, _) | (_, false) if key.is_some() => MadeNext::Is(Wrote::Apart),
                (Delta::Unnamed, _) | (_, false) => MadeNext::Is(Wrote::Untold),
                _ => {
                    if key.is_none() && !self.holds_key {
                        offer.name_on_face(read, named, change);
                    }
                    MadeNext::Send
                }
            };
        }
    }

    /// The link of the face at `at` did `wrote` with the change at hand, `paired` with its key's
    /// message or not, and its stream's sends ended where `sends_ended` says so: whether the walk goes
    /// on, what the link took held as told the face.
    #[inline(never)]
    fn took<Abi: EngineCallbacks>(
        &mut self,
        tables: &mut super::CoopTables<Abi>,
        at: usize,
        wrote: Wrote,
        paired: bool,
        sends_ended: bool,
    ) -> bool {
        match wrote {
            Wrote::Took | Wrote::Untold => {}
            Wrote::Apart if paired => {
                cold_path();
                self.pairs = false;
                return true;
            }
            // A refusal is the refusing face's miss alone where nothing takes it back, as
            // zenoh-pico's peer reads no peer's refusal: the face is held to hold it. Nothing
            // takes back a retraction either, whose row went.
            _ if wrote != Wrote::NoRoom
                && !matches!(self.whole(), Some(Owed::Declared(_)))
                && !sends_ended
                && !cfg!(feature = "declaration-refusal-excludes") =>
            {
                cold_path();
                self.unsent |= self.whole().is_some();
            }
            _ => {
                cold_path();
                return false;
            }
        }
        let past = self.from.saturating_add(if paired { 2 } else { 1 });
        for row in (self.from..past).map_while(|place| self.made.row(place)) {
            tables.settle_owed(at, row);
        }
        self.from = past;
        self.pairs = KEY_BESIDE;
        true
    }
}

/// The rows an operation declares and those it let go of, which it hands the writer of its faces
/// (`Replays::tell_made_faces`) once it has decided: at most a key expression told again, the two of
/// an entity's key (`own_key::Made::told`), the entity, and the aggregate it stands on. One past
/// them is marked owed (`Replays::hand_declared`, `Replays::hand_gone`).
#[cfg(not(wz_told_at_once))]
pub(super) type Made =
    wz_session_core::session_tables::told::MadeRows<{ 4 + cfg!(feature = "open-plan") as usize }>;

/// The send of what a link's other sends are held behind ([`Reach::send_ahead`]): whether the
/// session took it.
#[cfg(all(feature = "gossip", not(wz_told_at_once)))]
type SayAhead<'s, C, L> = dyn Fn(&LinkActions<C, SinkOf<L>>) -> bool + 's;

/// One message told to a face ([`Offer::change`]), and whether an Interest of its peer asks for it or
/// every peer is told it, which a paced turn counts: what its link answered, as [`Legs::tell`]
/// answers.
#[cfg(feature = "interest-answer")]
pub(super) type TellOne<'t> = dyn FnMut(&Delta<'_>, bool) -> Option<bool> + 't;

/// What a face's peer asked, as its rows are changed by what it is told.
#[cfg(feature = "interest-answer")]
type AskingPeer<'v> =
    wz_session_core::table_view::TableViewMut<'v, SubscriberPeer<crate::FacePolicy>>;

/// Tell a face the change `delta` through `tell` as the FUTURE Interests in `peer` ask for it: first
/// each declaration that answers an AGGREGATE one and says another thing for the change
/// ([`settle_aggregates`]), then the change itself: a subscriber's where a plain one asks for it, or
/// the peer is told every one, and every queryable's and token's. The end of a subscriber the peer
/// may not have been told of ([`Itself::InPart`], [`Itself::Ended`]) goes with
/// its declaration ahead: the end of an id it
/// does not know ends zenoh-pico's session (`vendor/zenoh-pico/src/session/interest.c` @
/// `if (prev_decl == NULL) {`), where a declaration of one it holds replaces it. Nothing is told past
/// a message the link did not take: the change is told again whole, and a retraction told by then
/// would be told a second time.
// Out of line: the messages it makes of a change would stand on the stack under every write of a
// face whose peer is asked nothing.
#[cfg(feature = "interest-answer")]
#[inline(never)]
pub(super) fn tell_asked<Abi: EngineCallbacks>(
    tell: &mut TellOne<'_>,
    delta: &Delta<'_>,
    mut peer: AskingPeer<'_>,
    tables: &super::CoopTables<Abi>,
) -> Option<bool> {
    let (id, moved) = match *delta {
        Delta::Entity {
            kind,
            id,
            key,
            complete,
            ..
        } => {
            let key = key.text();
            let stands = Some(complete);
            (id, Moved { kind, key, stands })
        }
        Delta::EntityGone {
            kind,
            id,
            key: Some(key),
            ..
        } => {
            let stands = None;
            (id, Moved { kind, key, stands })
        }
        _ => return tell(delta, true),
    };
    let took = settle_aggregates(tell, Some(moved), &mut peer, tables);
    if took != Some(true) {
        return took;
    }
    let mut asked = true;
    if moved.kind == DeclaredKind::Subscriber {
        let itself = peer.itself(id, moved.key);
        match itself {
            // Told nothing, which counts as taken.
            Itself::No => return Some(true),
            Itself::Ended if moved.stands.is_some() => return Some(true),
            Itself::Asked | Itself::InPart => {}
            Itself::Unasked | Itself::Ended => asked = false,
        }
        if let (None, Itself::InPart | Itself::Ended, Some(key)) =
            (moved.stands, itself, NamedKey::literal(moved.key))
        {
            let took = tell(
                &Delta::Entity {
                    kind: moved.kind,
                    id,
                    key,
                    complete: false,
                    #[cfg(feature = "group")]
                    origin: Locality::Any,
                },
                asked,
            );
            if took != Some(true) {
                return took;
            }
        }
    }
    tell(delta, asked)
}

/// Tell a face through `tell` each declaration that answers an AGGREGATE Interest in `peer` and says
/// another thing by what stands in `tables` now than its peer was told
/// (`zenoh/src/net/routing/dispatcher/local_resources.rs` @ `for a_res in &s_res_data.aggregated_to {`):
/// of those `moved` may have changed, or of all. What the link did with the last one: the first it
/// did not take ends it, and is told by the next.
#[cfg(feature = "interest-answer")]
fn settle_aggregates<Abi: EngineCallbacks>(
    tell: &mut TellOne<'_>,
    moved: Option<Moved<'_>>,
    peer: &mut AskingPeer<'_>,
    tables: &super::CoopTables<Abi>,
) -> Option<bool> {
    let mut took = Some(true);
    peer.settle_aggregates(
        tables,
        moved,
        #[cfg(feature = "queryable")]
        &|asked, link| tables.aggregated_queryable(asked, link),
        #[cfg(not(feature = "queryable"))]
        &|_, _| None,
        &mut |kind, id, asked, now| {
            took = match (now, NamedKey::literal(asked)) {
                (Some(complete), Some(key)) => tell(
                    &Delta::Entity {
                        kind,
                        id,
                        key,
                        complete,
                        #[cfg(feature = "group")]
                        origin: Locality::Any,
                    },
                    true,
                ),
                // No key an Interest is kept under is none.
                (Some(_), None) => Some(false),
                (None, _) => tell(
                    &Delta::EntityGone {
                        kind,
                        id,
                        names: None,
                        #[cfg(feature = "group")]
                        groups: None,
                        key: None,
                        #[cfg(feature = "key-wire-forms")]
                        whole: None,
                    },
                    true,
                ),
            };
            took == Some(true)
        },
    );
    took
}

/// The destination whose link refused a change leaves the view (fail-stop exclusion: F. B.
/// Schneider, "Byzantine Generals in Action: Implementing Fail-Stop Processors", ACM TOCS 2(2),
/// 1984): no later change reaches it, and its link is ended, after the session's lock as every
/// end of a link is, so its return is a join whose transfer repairs what it missed.
// Out of line: the one place a refusal excludes, named by the capability-cost gate.
#[cfg(feature = "declaration-refusal-excludes")]
#[inline(never)]
fn exclude_refusing<W: wz_runtime_coop::faces::FaceWire + ?Sized>(replay: &Replay, wire: &W) {
    replay.excluded.set(true);
    wire.abort();
}

/// Where the entry of one message stands in a plan as its rows are told it ([`Legs`]): not made
/// yet, made at its index, or found no room for.
type EntryAt = Option<Option<usize>>;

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
    #[cfg(not(wz_dial_alone))]
    tells: bool,
    /// The faces still owed changes of the declarations as the operation decides, which no message
    /// of its own overtakes (`Self::stand_behind`), and those its own message was held back from.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    behind: super::ToldFaces,
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    held_own: super::ToldFaces,
    /// Whether a link refused what it was owed as the operation wrote it
    /// (`Replays::tell_owed_faces`), ahead of its decision too: the call that wrote it answers the
    /// failure, as its own message goes behind.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    link_failed: bool,
    /// The key of the operation's declaration, which what its rows are told as names
    /// (`MadeSays::said`): empty where the operation declares on none.
    key: &'a str,
    /// The rows the operation declares, which its caller keeps (`Self::making`).
    #[cfg(not(wz_told_at_once))]
    made: Option<&'a mut Made>,
    /// The faces whose links made no room within the wait the operation made before its take
    /// (`Session::wait_links_room`): a change waits for none of them again.
    #[cfg(all(wz_send_lock, wz_in_place, feature = "push"))]
    spent: super::FacesSpent,
    /// Whether the session's reader sits in its seat as the operation sends
    /// (`at_once::resynced`).
    #[cfg(all(wz_told_at_once, not(wz_in_place)))]
    seated: bool,
    /// Whether a link refused a retraction the operation told (`Replays::retract`).
    #[cfg(wz_told_at_once)]
    unsent: bool,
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
            key: "",
            #[cfg(wz_plans)]
            draft: None,
            own,
            #[cfg(not(wz_dial_alone))]
            tells: true,
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            behind: super::ToldFaces::NONE,
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            held_own: super::ToldFaces::NONE,
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            link_failed: false,
            #[cfg(not(wz_told_at_once))]
            made: None,
            #[cfg(all(wz_send_lock, wz_in_place, feature = "push"))]
            spent: super::FacesSpent::NONE,
            #[cfg(all(wz_told_at_once, not(wz_in_place)))]
            seated: false,
            #[cfg(wz_told_at_once)]
            unsent: false,
        }
    }

    /// These legs, `seated` whether the session's reader sits in its seat.
    #[cfg(all(wz_told_at_once, not(wz_in_place)))]
    pub(super) fn in_seat(mut self, seated: bool) -> Self {
        self.seated = seated;
        self
    }

    /// These legs, the wait for the room of the links of `spent` made and spent before the take.
    #[cfg(all(wz_send_lock, wz_in_place, feature = "push"))]
    pub(super) fn after_waits(mut self, spent: super::FacesSpent) -> Self {
        self.spent = spent;
        self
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
            key: "",
            #[cfg(wz_plans)]
            draft: None,
            own: None,
            #[cfg(not(wz_dial_alone))]
            tells: false,
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            behind: super::ToldFaces::NONE,
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            held_own: super::ToldFaces::NONE,
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            link_failed: false,
            #[cfg(not(wz_told_at_once))]
            made: None,
            #[cfg(all(wz_send_lock, wz_in_place, feature = "push"))]
            spent: super::FacesSpent::NONE,
            #[cfg(all(wz_told_at_once, not(wz_in_place)))]
            seated: false,
            #[cfg(wz_told_at_once)]
            unsent: false,
        }
    }

    /// Sends written into `draft`, the plan of the slot the operation holds; `tx` reaches the
    /// groups' rows.
    #[cfg(wz_plans)]
    pub(super) fn planned(tx: super::LinkTxOf<'a, C, L>, draft: super::plan::Draft<'a>) -> Self {
        Self {
            tx,
            abi: core::marker::PhantomData,
            key: "",
            draft: Some(draft),
            own: None,
            #[cfg(not(wz_dial_alone))]
            tells: true,
            #[cfg(not(wz_told_at_once))]
            made: None,
            #[cfg(wz_told_at_once)]
            unsent: false,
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
            let index = (*entry.get_or_insert_with(|| draft.own()))?;
            draft.leg(at, index);
            return Some(true);
        }
        let _ = entry;
        let own = self.own?;
        let ahead = own.to_face(at);
        // A face still owed changes of the declarations is written them first, after the decision
        // (`Session::planned_told`): a message of the operation's own may name what they declare.
        #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
        if self.behind.has(at) && !ahead {
            self.held_own.set(at);
            return None;
        }
        #[cfg(any(wz_plans, wz_told_at_once))]
        let _ = ahead;
        let took = super::send_through(wire, self.tx, own)?;
        own.told(at, took);
        Some(took)
    }

    /// Tell `group` the change `delta` in its own words (`super::group::tell_group`): a leg of the
    /// plan to the group's row, which its writer writes under the row's send place once the
    /// session's lock is let go of, or now, through the row's send place `tx` reaches. A group
    /// whose session ended is told nothing. `entry` keeps the change's entry in the plan, the
    /// groups' one.
    #[cfg(feature = "group")]
    fn tell_group(
        &mut self,
        group: &super::group::GroupFace<SinkOf<L>, C, super::GroupOf<L>, Abi>,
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
            let made = entry.get_or_insert_with(|| draft.change(|plan| told_of(plan, delta)));
            if let Some(index) = *made {
                draft.leg(group.at(), index);
            }
            return;
        }
        let _ = entry;
        super::through_group::<L, C, Abi>(group, self.tx, |push| group.tell(push, delta));
    }

    /// Whether no send through these legs reaches a link, as the hold the caller took says before
    /// any send ([`super::lends_no_link`]): never for a plan, whose legs are written after the
    /// lock, each under its face's own place; always for legs that tell nothing.
    pub(super) fn lends_no_link(&self) -> bool {
        #[cfg(not(wz_dial_alone))]
        if !self.tells {
            return true;
        }
        #[cfg(wz_plans)]
        if self.draft.is_some() {
            return false;
        }
        super::lends_no_link(self.tx)
    }

    /// Mark `row` as the declaration the operation fails whole where a link refuses it
    /// ([`Replays::announce`]).
    #[cfg(not(wz_told_at_once))]
    fn fails_whole_at_write(&mut self, row: DeclaredRow) {
        if let Some(made) = self.made.as_deref_mut() {
            made.whole = Some(Owed::Declared(row));
        }
    }

    /// Keep what the declaration of the entity the operation declares found of its key: whether a
    /// peer declared what `meets` it, and whether no face lacks it once it is told (`named`).
    #[cfg(not(wz_told_at_once))]
    pub(super) fn judged(&mut self, meets: bool, named: bool) {
        if let Some(made) = self.made.as_deref_mut() {
            use wz_session_core::session_tables::OfMatch;
            (made.met, made.named) = (OfMatch::new(meets), OfMatch::new(named));
        }
    }

    /// Whether the operation declares an entity whose key was told no link in part before
    /// ([`Self::judged`]).
    #[cfg(all(feature = "group", not(wz_told_at_once)))]
    fn names_to_all(&self) -> bool {
        self.made.as_deref().is_some_and(|made| made.named.get())
    }

    /// These legs of an operation that declares on `key`.
    pub(super) fn about(mut self, key: &'a str) -> Self {
        self.key = key;
        self
    }

    /// The rows the operation declares are told as `says` says from here on, for as long as they
    /// stand ([`Self::unsaid`]). An operation makes one declaration that is spoken for so.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn say(&mut self, says: &MadeSays) {
        if let Some(made) = self.made.as_deref_mut() {
            made.says.get_or_insert(*says);
        }
    }

    /// Where the tables write what the operation's one declaration is told as
    /// (`SessionTables::declare`), as [`Self::say`] keeps it: `None` for an operation that keeps
    /// no rows, whose declarations are read where they are told.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn says_place(&mut self) -> Option<&mut Option<MadeSays>> {
        self.made.as_deref_mut().map(|made| &mut made.says)
    }

    /// The operation takes back what a link refused at its write ([`Self::unsaid`]), and what its going
    /// tells is no answer of the operation's.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn takes_back(&mut self) {
        self.unsaid();
        if let Some(made) = self.made.as_deref_mut() {
            made.whole = None;
        }
    }

    /// The operation takes back what it declared: each of its rows is read where it is told, which
    /// says nothing of one that went.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn unsaid(&mut self) {
        if let Some(made) = self.made.as_deref_mut() {
            made.says = None;
        }
    }

    /// Keep the rows the operation declares in `made`, which it tells once it has decided
    /// (`Replays::tell_made_faces`).
    #[cfg(not(wz_told_at_once))]
    pub(super) fn make_in(&mut self, made: &'a mut Made) {
        self.made = Some(made);
    }

    /// Whether the operation declares no row and let go of none its peers were told.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn declares_nothing(&self) -> bool {
        !self.made_some()
    }

    /// Whether the operation declares a row, or let go of one, it tells once it has decided.
    #[cfg(not(wz_told_at_once))]
    fn made_some(&self) -> bool {
        self.made.as_deref().is_some_and(|made| !made.is_empty())
    }

    /// Keep `row` as one the operation declares or let go of: whether it has room for it.
    #[cfg(not(wz_told_at_once))]
    fn makes(&mut self, row: Owed) -> bool {
        self.made.as_deref_mut().is_some_and(|made| made.push(row))
    }

    /// The faces still owed changes of the declarations as the operation decides: no message of
    /// its own is sent them before what they are owed (`Self::own`).
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn stand_behind(&mut self, faces: super::ToldFaces) {
        self.behind = faces;
    }

    /// Send the face whose link is `wire` the topology list `list`, as a send of this build's form
    /// is made: whether the link took it, `None` where it was not lent.
    #[cfg(all(feature = "gossip", wz_told_at_once))]
    pub(super) fn list(&self, wire: &super::FaceLink<'_, C, L, Abi>, list: &[u8]) -> Option<bool> {
        super::with_link(wire, self.tx, |actions| {
            actions.send_linkstate_list(list, true).is_ok()
        })
    }

    /// Ask the face whose link is `wire`, under the Interest `id`, whether it holds the declarations it
    /// was told, as [`Self::list`] sends one: whether the link took it, `None` where it was not lent.
    #[cfg(all(feature = "gossip", wz_told_at_once))]
    pub(super) fn ask_gateway(
        &self,
        wire: &super::FaceLink<'_, C, L, Abi>,
        id: u64,
    ) -> Option<bool> {
        super::with_link(wire, self.tx, |actions| ask_gateway(id, actions))
    }

    /// Whether the operation's own message was held back from no face (`Self::own`).
    #[cfg(all(test, not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn holds_back_none(&self) -> bool {
        self.held_own.is_empty()
    }

    /// The faces the operation's own message was held back from (`Self::own`), which stand behind
    /// nothing from here on: what the operation writes them once they were told what they are owed.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn take_held_own(&mut self) -> super::ToldFaces {
        self.behind = super::ToldFaces::NONE;
        core::mem::take(&mut self.held_own)
    }

    /// Whether the refusal `Self::link_failed` keeps put the face out of the view, so no write of
    /// the decision's own finds the link's failure. One that is the refusing face's miss alone leaves the decision's write
    /// to be made and answered.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    fn left_view(&self) -> bool {
        self.link_failed && cfg!(feature = "declaration-refusal-excludes")
    }

    /// The change whose refusal by a face's link is the operation's answer (`Made::whole`).
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn whole(&self) -> Option<Owed> {
        self.made.as_deref()?.whole
    }

    /// Whether a retraction the operation told was taken by no link of a session that `fails` a
    /// refused change whole ([`fails_whole`]), whose undeclaration answers so (`Replays::retract`).
    #[cfg(wz_told_at_once)]
    pub(super) fn retraction_unsent(&mut self, fails: bool) -> bool {
        self.unsent && fails
    }

    /// Not known yet where the faces are told once the operation has decided: the retraction of the
    /// row it undeclares, the first it let go of, is marked as the change whose refusal is its
    /// answer in such a session, which the write reports (`Session::planned_whole`). One a link has
    /// no room for is refused by none: its writer tells it once there is room.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn retraction_unsent(&mut self, fails: bool) -> bool {
        if let Some(made) = self.made.as_deref_mut() {
            made.whole = made
                .row(0)
                .filter(|gone| fails && matches!(gone, Owed::Retraction(_)));
            #[cfg(not(wz_plans))]
            if made.whole.is_some() {
                return self.left_view();
            }
        }
        false
    }

    /// How the faces are written what they are owed through these legs, each change asked for room
    /// once: one a link has no room for stays owed (`Replays::tell_owed`).
    #[cfg(not(wz_told_at_once))]
    fn reach(&self) -> Reach<'a, C, L> {
        Reach::Held {
            tx: self.tx,
            #[cfg(not(wz_plans))]
            waits: false,
        }
    }
}

/// A change as a plan keeps it ([`Change`]): its texts copied into the plan's text, an entity's
/// key with the shape the tables named it by, so the copy is named on the wire as the tables
/// named the key.
#[cfg(all(wz_plans, feature = "group"))]
pub(super) type Kept = Change<Span, (Span, KeyShape)>;

/// A change's texts copied into a plan: `None` where the plan has no room for one.
#[cfg(all(wz_plans, feature = "group"))]
struct Copying<'p>(&'p mut HeldPlan);

#[cfg(all(wz_plans, feature = "group"))]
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
#[cfg(all(wz_plans, feature = "group"))]
struct Reading<'p>(&'p HeldPlan);

#[cfg(all(wz_plans, feature = "group"))]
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
/// the tables name no more, or where the plan has no room for its texts. One entry is told to
/// every group (`Legs::tell_group`).
#[cfg(all(wz_plans, feature = "group"))]
fn told_of(plan: &mut HeldPlan, delta: &Delta<'_>) -> Option<Kept> {
    delta.in_form(&mut Copying(plan))
}

/// The change `kept` tells a group, read off `plan`, which copied it: [`Change::Unnamed`] for a key
/// its copy names no more.
#[cfg(all(wz_plans, feature = "group"))]
pub(super) fn told_back<'p>(kept: &Kept, plan: &'p HeldPlan) -> Delta<'p> {
    kept.in_form(&mut Reading(plan)).unwrap_or(Change::Unnamed)
}

/// The faces owed changes of the declarations, read in one walk (`Replays::owing_faces`) and
/// place by place (`Replays::owes_changes`), each place of the face table first marked owed where
/// `owe_every` says so: what a test holds the two reads equal by.
#[cfg(all(test, feature = "std", not(wz_told_at_once)))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    super::Session<L, C, Abi>
{
    pub(crate) fn owing_read_both_ways(&self, owe_every: bool) -> (Vec<usize>, Vec<usize>) {
        let Some(mut live) = self.live() else {
            return (Vec::new(), Vec::new());
        };
        let core = &mut live.0;
        if owe_every {
            for at in 0..core.faces.places() {
                super::tables_mut(&mut core.app).owe_face(at);
            }
        }
        let walked = core.owing_faces().places().collect();
        let each = (0..core.faces.places())
            .filter(|&at| core.owes_changes(at))
            .collect();
        (walked, each)
    }

    /// For each face whose link came up, its place and the places marked owed once the entity `row`
    /// was offered to every face as one an operation declares (`Replays::tell_made_faces`), the
    /// link of that face alone not lent. The marks are let go of between, each peer having been
    /// told the entity already.
    // Read by `tests::congestion::stalled_link` alone, so compiled where that module is.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "threads",
        wz_held_waits,
        not(wz_in_place)
    ))]
    pub(crate) fn owed_where_not_lent(
        &self,
        row: wz_capi_port::EntityRow,
    ) -> Vec<(usize, Vec<usize>)> {
        let Some(mut live) = self.live() else {
            return Vec::new();
        };
        let core = &mut live.0;
        let row = Self::told_row(core, row).expect("the entity stands");
        let up: Vec<usize> = super::tables(&core.app).up_faces().places().collect();
        up.into_iter()
            .map(|refuses| {
                let mut made = Made::NONE;
                assert!(
                    made.push(Owed::Declared(row)),
                    "an operation has room for one row"
                );
                let refused =
                    core.tell_made_faces(&mut made, |_, at, _| (at != refuses).then_some(false));
                assert!(!refused, "no link refused the row");
                let tables = super::tables_mut(&mut core.app);
                let marked: Vec<usize> = (0..core.faces.places())
                    .filter(|&at| tables.owes_face(at))
                    .collect();
                for &at in &marked {
                    tables.owes_nothing(at);
                }
                (refuses, marked)
            })
            .collect()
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

    /// When the next turn of a replay under way is due, the earliest of every face's.
    pub(crate) fn next_replay_turn_ms(&self) -> Option<u64> {
        let live = self.live()?;
        let core = &live.0;
        core.faces
            .faces()
            .filter_map(|face| face.replay.next_turn_ms())
            .min()
    }

    /// The count of the reaches of a face or a port the bookkeeping settles by
    /// (`LinkSupervisor::moves`), zero once the session closed.
    pub(crate) fn link_moves(&self) -> u32 {
        self.live()
            .map_or(0, |live| live.0.engine.transport.links.moves())
    }

    /// Owe each face the end of its transfer again, as a write of it its link refused leaves it
    /// (`Replay::owe_end_again`), and have the reader write it.
    #[cfg(wz_initial_final)]
    pub(crate) fn owe_ends_again(&self) {
        let Some(mut live) = self.live() else {
            return;
        };
        let core = &mut live.0;
        for at in 0..core.faces.places() {
            if let Some(face) = core.faces.face_mut(at) {
                face.replay.owe_end_again(PushId::NONE);
                super::tables_mut(&mut core.app).owe_face(at);
            }
        }
        let _ = self.note_owing(core);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "declare")]
    use wz_session_core::session_tables::Retracting;

    /// A turn of a paced session's answers tells as many declarations as its burst and then waits,
    /// one still to come tells none, and the next is an interval after the last; a session with no
    /// pace tells them all in one, waiting for nothing. Turned red by an `AnswerTurn::takes` that
    /// gives one place too many or takes one of an unbounded turn, or by a
    /// `Replay::leaves_answers` that has a session with no pace wait or begins an interval amid one.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn a_turn_of_the_answers_tells_its_burst_and_waits_for_the_next() {
        assert_eq!(
            size_of::<AnswerTurn>(),
            2 * usize::from(ReplayPacing::REACHABLE),
            "no more than the marks of a link's answers leave free before their head"
        );
        let whole = {
            let mut turn = AnswerTurn::of(None);
            (0..=usize::from(u16::MAX)).all(|_| turn.takes()) && !turn.waits()
        };
        assert!(whole, "no pace: all of it in one");
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pacing = ReplayPacing::new(2, 10);
        let mut turn = AnswerTurn::of(pacing);
        assert_eq!([turn.takes(), turn.takes()], [true; 2]);
        assert!(!turn.waits(), "a burst that was enough leaves nothing");
        assert!(!turn.takes());
        assert!(turn.waits(), "one more is left for the next");
        let mut to_come = AnswerTurn::TO_COME;
        assert!(to_come.waits() && !to_come.takes());
        assert!(to_come.spent() && turn.spent(), "neither tells one more");
        // The last turn of a replay that told one leaves one, in that interval alone.
        let mut replay = Replay::default();
        assert_eq!(replay.answer_turn(5, pacing), AnswerTurn::of(pacing));
        replay.leaves_answers(AnswerTurn::after(1, pacing), 5, pacing);
        let mut left = replay.answer_turn(14, pacing);
        assert_eq!([left.takes(), left.takes()], [true, false]);
        replay.leaves_answers(left, 14, pacing);
        assert_eq!(replay.next_turn_ms, Some(15), "the same interval");
        assert!(replay.answer_turn(14, pacing).spent());
        replay.finish();
        assert!(
            replay.answer_turn(14, pacing).spent(),
            "a change told past it"
        );
        assert_eq!(replay.answer_turn(15, pacing), AnswerTurn::of(pacing));
        replay.leaves_answers(AnswerTurn::of(None), 15, None);
        assert_eq!(replay.next_turn_ms, None, "no pace has no interval");
    }

    /// A turn of the answers to a group tells as many replies as the burst, however many of them leave
    /// together, and the next is an interval after the last; one the group's socket refused ends its turn,
    /// and a turn with no pace is never spent. Turned red by an `AnswerTurn::less` that takes one too
    /// few or bounds an unbounded turn, an `AnswerTurn::tells` that counts the one more `left` is over,
    /// or a `Replay::answers_wait_until` that waits with something left.
    #[cfg(wz_replies_paced)]
    #[test]
    fn a_turn_of_a_groups_answers_tells_its_burst_and_waits_for_the_next() {
        let whole = AnswerTurn::of(None);
        assert_eq!(whole.less(usize::MAX), whole);
        assert_eq!(whole.tells(), usize::MAX);
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pacing = ReplayPacing::new(8, 10);
        let mut replay = Replay::default();
        let turn = replay.answer_turn(5, pacing);
        assert_eq!(turn.tells(), 8);
        replay.leaves_answers(turn.less(7), 5, pacing);
        assert_eq!(replay.answer_turn(5, pacing).tells(), 1);
        assert_eq!(replay.answers_wait_until(5), None, "one is left");
        let turn = replay.answer_turn(9, pacing);
        replay.leaves_answers(turn.less(1), 9, pacing);
        assert_eq!(replay.answer_turn(14, pacing).tells(), 0);
        assert_eq!(replay.answers_wait_until(14), Some(15), "the same interval");
        assert_eq!(replay.answers_wait_until(15), None);
        assert_eq!(replay.answer_turn(15, pacing).tells(), 8);
        replay.leaves_answers(AnswerTurn::TO_COME, 15, pacing);
        assert_eq!(replay.answer_turn(24, pacing).tells(), 0, "refused");
        assert_eq!(replay.answers_wait_until(24), Some(25));
    }

    /// What a paced replay tells ahead of its turns has the face owing it at once, one row alone; a
    /// second row asked ahead before the link took the first is told in its turn, no turn of the rest
    /// taken early; with no pace it has the whole replay told with no turn waited for, the same row
    /// asked twice being one; and a refusal, the replay's end and the link's leave nothing ahead.
    /// CONTROL: with nothing ahead the replay waits for its turn. Turned red by an arm of
    /// `Replay::put_ahead` that forgets a row or lifts the pace, a `Replay::waits_its_turn` that
    /// leaves the row to the turn or holds a turn that is due, or an end that keeps it.
    #[cfg(all(feature = "replay-cache", not(wz_told_at_once)))]
    #[test]
    fn a_row_told_ahead_waits_for_no_turn_and_a_second_takes_the_rest_with_it() {
        let row = |bits| DeclaredRow {
            table: DeclaredTable::Subscribers,
            row: core::num::NonZeroU32::new(bits).expect("a row"),
        };
        let pacing = ReplayPacing::new(1, 10);
        let mut replay = Replay::default();
        replay.start(0);
        assert!(!replay.waits_its_turn(|| 0), "the first turn is owed");
        replay.goes_on(true, 0, pacing);
        assert_eq!(
            replay.waits_its_turn(|| 5),
            Replay::TIMED,
            "CONTROL: nothing ahead"
        );
        assert!(!replay.waits_its_turn(|| 10), "a turn that came is owed");
        let between = replay.budget(5, pacing);
        replay.put_ahead(row(1), true);
        replay.put_ahead(row(1), true);
        assert_eq!(replay.ahead, Ahead::Row(row(1)));
        assert!(!replay.waits_its_turn(|| 5), "owed at once");
        assert_eq!(replay.budget(5, pacing), between, "the rest in its turn");
        replay.put_ahead(row(2), true);
        assert_eq!(replay.ahead, Ahead::Row(row(1)), "the second in its turn");
        assert_eq!(replay.budget(5, pacing), between, "and the rest in theirs");
        replay.put_ahead(row(2), false);
        assert_eq!(replay.ahead, Ahead::Everything);
        assert_eq!(replay.budget(5, None), Some(usize::MAX), "no turn waited");
        replay.put_ahead(row(1), false);
        assert_eq!(replay.ahead, Ahead::Everything);
        let _ = replay.refused(true, 5, pacing);
        assert_eq!(replay.ahead, Ahead::Nothing, "a refusal holds nothing back");
        replay.put_ahead(row(1), false);
        replay.finish();
        assert_eq!(replay.ahead, Ahead::Nothing, "everything was told");
        replay.put_ahead(row(1), true);
        replay.discard();
        assert_eq!(replay.ahead, Ahead::Nothing, "the link went");
    }

    /// A write of what a face is owed is paced at the time its caller read, or at the session's
    /// clock read for a replay under way alone: a finished replay's write reads no clock. The
    /// CONTROL is the time the caller read. Turned red by `Replay::paced_at` reading the clock for
    /// a finished replay, or not for one under way.
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_finished_replays_write_reads_no_clock() {
        let no_clock = || -> u64 { panic!("the clock read for a finished replay") };
        let mut replay = Replay::default();
        assert_eq!(replay.paced_at(Some(3), no_clock), 3, "CONTROL");
        assert_eq!(replay.paced_at(None, no_clock), 0);
        replay.start(5);
        assert_eq!(
            replay.paced_at(None, || 7),
            7,
            "a replay under way reads it"
        );
        replay.finish();
        assert_eq!(replay.paced_at(None, no_clock), 0);
    }

    /// An owed answer keeps its Interest's key in the row's one place for it and gives each form
    /// of the key back as it was asked; one with a key longer than that place is kept too, and gives
    /// back the key it is handed from the row that keeps it, or, handed none, one past the bound.
    /// Turned red by an arm of `asked` that reads the row's text for another form, by `keep_link`
    /// keeping no text for a key, or by one that keeps nothing of an answer whose key is long.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn an_owed_answer_gives_back_the_key_it_was_asked_under() {
        let progress = AnswerProgress {
            from: 0,
            made_from: None,
            met: AnswerMet {
                subscribers: false,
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
            by: AggregateBy::Current,
        };
        // Each form written over the one before it, where an owed answer is kept.
        let mut owed = None;
        for key in [LinkKey::Key("demo/**"), LinkKey::Every, LinkKey::PastBound] {
            assert!(!OwedAnswer::keep_link(&mut owed, &asked(key), progress));
            let kept = owed.as_ref().expect("it is kept");
            assert_eq!(kept.asked(None).key, key);
            assert_eq!(kept.asked(None).id, 7);
        }
        // Past the buffer of a build whose buffer is fixed; a growable one holds it here.
        let long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        let held = KeyexprBuf::new().push_str(&long).is_ok();
        let in_row = OwedAnswer::keep_link(&mut owed, &asked(LinkKey::Key(&long)), progress);
        assert_eq!(in_row, !held);
        let owed = owed.expect("kept whatever its key's length");
        assert_eq!(owed.key_in_row(), !held);
        assert_eq!(owed.asked(Some(&long)).key, LinkKey::Key(long.as_str()));
        if !held {
            assert_eq!(owed.asked(None).key, LinkKey::PastBound);
        }
    }

    /// Each table of entities names the kind its rows are told and retracted as, through the
    /// session's one send of an entity's declaration and retraction, and a table whose rows are
    /// key expressions or Interests names none; a retraction carries the kind and the id, a
    /// liveliness subscriber's is its Interest's Final, and an entity whose row handed no facts is
    /// told to no group. The CONTROL is the subscribers' table, which every build keeps. Turned
    /// red by an arm of `entity_kind` that names another kind or names one for a table of no
    /// entities, and by `retraction_of` dropping the kind or ending no ask of the groups.
    #[cfg(feature = "declare")]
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
        // It ends on the links alone, as the groups were asked for what stood, which has no end.
        #[cfg(feature = "group")]
        assert!(matches!(
            super::super::retraction_of(DeclaredTable::LivelinessSubscribers, 9, none),
            Some(Delta::InterestEnds {
                links: true,
                groups: false,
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
    /// facts, or by `end_entity` reading them after the declaration went.
    #[cfg(feature = "declare")]
    #[test]
    fn a_retraction_is_told_from_the_facts_its_row_handed_as_it_went() {
        use wz_capi_port::SubscriberSink;
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::{Going, KeyForm, KeyGoes, Retraction, RowGone};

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
                    super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(sink, false),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared");
            assert_eq!(
                tables
                    .let_go_of_keyexpr(declared.handle, KeyGoes::WithRow)
                    .map(|gone| gone.id),
                None,
                "the subscriber holds the declaration"
            );
            let row = DeclaredRow::of(subscriber.handle);
            let mut undeclared = RowGone::of(row);
            assert_eq!(
                tables.undeclare(row, None, Going::Told, false, &mut undeclared),
                Some(Ok(())),
                "the subscriber stood"
            );
            assert_eq!(
                undeclared.key.map(|gone| gone.id),
                Some(declared.id),
                "the declaration went with the row"
            );
            let facts = undeclared.facts.as_ref();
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
            groups: true,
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
    /// alone (`told_of`, `told_back`), which tells a group nothing of a change decided into a
    /// plan.
    #[cfg(all(wz_plans, feature = "group"))]
    #[test]
    fn a_plans_entry_tells_the_groups_what_the_change_told_them() {
        use super::super::group::{FilterAsk, Gone as GroupGone};
        use super::super::plan::PlanRoom;
        use wz_session_control::Wire;
        use wz_session_core::session_tables::{FilterInterest, InterestKind, Plane};

        let mut place = alloc::boxed::Box::<PlanRoom>::new_uninit();
        // SAFETY: the box's place is aligned for a room, holds none and does not move.
        unsafe {
            PlanRoom::init_at(
                core::ptr::NonNull::from(&mut *place).cast(),
                crate::engine::table_rows::UnmadeRows::for_a_test(0),
                1,
            )
        };
        // SAFETY: written whole above.
        let room = unsafe { place.assume_init() };
        let mut slot = room.take().expect("CONTROL: a free slot");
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
                groups: true,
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
            complete: true,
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
                #[cfg(feature = "key-wire-forms")]
                whole: None,
            },
        )
        .expect("room for the retraction");
        let asked_back = |told: Kept| match told_back(&told, plan) {
            Delta::Filter { links, groups } => (links.map(|links| links.key), groups),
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
        match told_back(&ends, plan) {
            Delta::InterestEnds { id, links, groups } => {
                assert_eq!((id, links), (9, false), "an end the links were not asked");
                assert!(groups, "the groups are told its end");
            }
            _ => panic!("an end reads back as an end"),
        }
        match told_back(&retracted, plan) {
            Delta::EntityGone {
                names,
                groups: Some(group),
                ..
            } => {
                assert_eq!(
                    names,
                    Some((3, "/x")),
                    "the key the links' retraction names"
                );
                assert_eq!(group, gone, "what the group is told the entity by");
            }
            _ => panic!("a retraction reads back with what the groups are told"),
        }
    }

    /// A link's replay reaches the rows before the one it tells next, and every row once it is done;
    /// one begun again reaches none. The CONTROL is a face with no replay, which reaches all.
    /// Turned red by a row of the replay's to come told as it is made (`Replay::reaches`), or by a
    /// replay begun where the last one left (`Replay::start`).
    #[cfg(wz_told_at_once)]
    #[test]
    fn a_replay_reaches_the_rows_it_is_past() {
        let mut replay = Replay::default();
        assert!(replay.reaches(0), "CONTROL");
        replay.start(0);
        assert!(!replay.reaches(0), "the first row is its first to tell");
        replay.next = 3;
        assert!(replay.reaches(2));
        assert!(!replay.reaches(3), "the next to tell");
        replay.start(0);
        assert!(!replay.reaches(2), "begun again on another link");
        replay.finish();
        assert!(replay.reaches(usize::MAX));
    }

    /// A destination that refused a change admits none after it, where a refusal excludes, until
    /// its link is gone, and every change before; where a refusal is the refusing destination's
    /// miss alone, it admits every change. The CONTROL is a replay of a face that refused nothing.
    /// Turned red by an exclusion that the end of the link does not clear (`Replay::discard`), or
    /// by an admission that does not read the flag (`Replay::admits_changes`).
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_refusal_excludes_a_destination_until_its_link_is_gone() {
        let mut replay = Replay::default();
        assert!(replay.admits_changes(), "CONTROL: nothing refused");
        replay.sends_ended();
        assert!(!replay.admits_changes(), "the destination left the view");
        replay.discard();
        assert!(replay.admits_changes(), "its return is a join");
    }

    /// A destination's refusal fails a declaration whole only in the session of a client that
    /// refuses a write with no link, whose one link is every destination it has; a peer's and a
    /// router's declaration stands at every other destination, a client's that accepts such a write
    /// waits for the next link, and a declaration no destination refused fails in none. The CONTROL
    /// is the refusing client's refused declaration. Turned red by a refusal that fails a peer's or a
    /// router's declaration (the undo of every destination's refusal), by one that reads no policy, or
    /// by one that fails none of a client's.
    #[test]
    fn a_refusal_fails_a_declaration_whole_in_a_clients_session_alone() {
        use SendWithoutLink::{Accept, Refuse};
        assert!(
            fails_whole(true, WhatAmI::Client, Refuse),
            "CONTROL: a client's one link refused it"
        );
        if SendWithoutLink::MAY_ACCEPT_UNLINKED {
            assert!(
                !fails_whole(true, WhatAmI::Client, Accept),
                "it waits for the next link"
            );
        }
        for whatami in [WhatAmI::Peer, WhatAmI::Router] {
            assert!(
                !fails_whole(true, whatami, Refuse),
                "{whatami:?}: one destination's refusal is its own"
            );
        }
        for whatami in [WhatAmI::Client, WhatAmI::Peer, WhatAmI::Router] {
            assert!(
                !fails_whole(false, whatami, Refuse),
                "{whatami:?}: nothing refused"
            );
        }
    }

    /// A linked peer and a group member asked the same Interest over the same tables are answered
    /// the same declarations in the same order, each answer ended by its `DeclareFinal`, where the
    /// group is told each entity by its own id (`GroupDeclarations::Entities`). The CONTROL is the
    /// link's answer, which names every subscriber in the order declared. Turned red by either
    /// answer's scan skipping, adding or reordering a row the other hands on, as two bodies of
    /// the scan could.
    #[cfg(all(feature = "group", feature = "interest-answer"))]
    #[test]
    fn a_link_and_a_group_asked_the_same_interest_are_answered_the_same_rows_in_order() {
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use core::cell::RefCell;
        use wz_capi_port::group::GroupDeclarations;
        use wz_capi_port::SubscriberSink;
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

        impl Written {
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
                            sink, false,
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
                by: AggregateBy::Current,
            };
            let _ = answer_link(
                tables,
                &asked,
                AnswerProgress::start(tables),
                FaceLink::UNNAMED,
                &MulticastReplySink::new(
                    &link_written,
                    wz_session_core::policy::DeclareQosExt::Stamped,
                    wz_session_core::policy::ErrForm::default(),
                ),
                &mut AnswerTurn::of(None),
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
                &mut AnswerProgress::start(tables),
                super::super::group::Answering {
                    group: super::super::group::NthGroup::of_config(0),
                    told: GroupDeclarations::Entities,
                    form: wz_session_core::declare_ext_qos::DeclareForm::of(
                        wz_session_core::policy::DeclareQosExt::Stamped,
                    ),
                },
                MemberReplies::new(&|reply| member_written.offer(reply)),
            ));
            assert_eq!(
                link_written.0.take(),
                expected,
                "CONTROL: the link's answer"
            );
            assert_eq!(member_written.0.take(), expected, "the group's answer");
        });
    }

    /// A linked peer and a group member asked the same Interest, each stopped at the same row for
    /// room, go on alike after the session's tables changed in between: a row told before the stop
    /// that went is not told again, a row past the stop that went is not told, and a row declared
    /// after the Interest was read is passed over wherever its slot lies (before the stop or
    /// past it), as the link's FUTURE half and the group's own declaration tell it; each answer
    /// tells the row it stopped at, then its one Final. The CONTROL is the two answers up to the
    /// stop. Turned red by a member's answer that goes on from its first row or tells a row
    /// declared after the Interest (`answer_member`'s progress), or by either going on from
    /// another row than the one it stopped at (`answer_interest`'s place).
    #[cfg(all(feature = "group", feature = "interest-answer"))]
    #[test]
    fn a_link_and_a_member_answer_go_on_alike_past_rows_that_came_and_went() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};
        use wz_capi_port::group::GroupDeclarations;
        use wz_capi_port::SubscriberSink;
        use wz_session_core::response_sink::{DeclareReplySink, ReplySent};
        use wz_session_core::send_wire_error::SendWireError;
        use wz_session_core::session_tables::KeyForm;
        use wz_session_mcu::group_drive::ReplyOffer;

        /// A face with room for `room` replies, a link's or a group's, which writes a line for
        /// each it takes.
        #[derive(Default)]
        struct Room {
            room: Cell<usize>,
            lines: RefCell<Vec<String>>,
        }

        impl Room {
            fn take(&self, line: String) -> bool {
                let Some(left) = self.room.get().checked_sub(1) else {
                    return false;
                };
                self.room.set(left);
                self.lines.borrow_mut().push(line);
                true
            }

            fn sent(&self, line: String) -> ReplySent {
                if self.take(line) {
                    Ok(())
                } else {
                    Err(SendWireError::NoRoom)
                }
            }
        }

        impl DeclareReplySink for Room {
            #[cfg(feature = "liveliness")]
            fn send_declare_token_reply(
                &self,
                token_id: u64,
                keyexpr: &str,
                interest_id: u64,
            ) -> ReplySent {
                self.sent(alloc::format!("token {token_id} {keyexpr} {interest_id}"))
            }

            fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
                self.sent(alloc::format!("final {interest_id}"))
            }

            fn send_declare_subscriber_reply(
                &self,
                subscriber_id: u64,
                keyexpr: &str,
                interest_id: u64,
            ) -> ReplySent {
                self.sent(alloc::format!(
                    "subscriber {subscriber_id} {keyexpr} {interest_id}"
                ))
            }

            fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
                self.sent(alloc::format!("undeclare {subscriber_id}"))
            }
        }

        impl Room {
            fn offer(&self, reply: MulticastReply<'_>) -> ReplyOffer {
                if self.take(answer_line(reply)) {
                    ReplyOffer::Taken
                } else {
                    ReplyOffer::Refused
                }
            }
        }

        let subscribe = |tables: &mut super::super::CoopTables<wz_capi_port::PortCallbacks>,
                         key: &str| {
            // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
            let sink = unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
            tables
                .declare_subscriber(
                    key,
                    Locality::Remote,
                    KeyForm::default(),
                    super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(sink, false),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared")
        };
        with_placed_tables(|tables| {
            let rows =
                ["demo/a", "demo/b", "demo/c", "demo/d"].map(|key| subscribe(&mut *tables, key));
            let line = |at: usize, key: &str| alloc::format!("subscriber {} {key} 5", rows[at].id);
            let start = AnswerProgress::start(tables);
            let asked = LinkInterest {
                id: 5,
                subscribers: true,
                queryables: false,
                tokens: false,
                aggregate: false,
                key: LinkKey::Every,
                by: AggregateBy::Current,
            };
            let member = MemberAsk {
                id: 5,
                keyexprs: false,
                subscribers: true,
                queryables: false,
                tokens: false,
                key: None,
            };
            let answering = super::super::group::Answering {
                group: super::super::group::NthGroup::of_config(0),
                told: GroupDeclarations::Entities,
                form: wz_session_core::declare_ext_qos::DeclareForm::of(
                    wz_session_core::policy::DeclareQosExt::Stamped,
                ),
            };
            let link = Room::default();
            link.room.set(2);
            let (_, link_stop) = answer_link(
                tables,
                &asked,
                start,
                FaceLink::UNNAMED,
                &link,
                &mut AnswerTurn::of(None),
            );
            let link_stop = link_stop.expect("the link's answer stops for room");
            let group = Room::default();
            group.room.set(2);
            let mut group_stop = start;
            assert!(
                !answer_member(
                    tables,
                    &member,
                    &mut group_stop,
                    answering,
                    MemberReplies::new(&|reply| group.offer(reply))
                ),
                "the member's answer stops for room"
            );
            let before = [line(0, "demo/a"), line(1, "demo/b")];
            assert_eq!(*link.lines.borrow(), before, "CONTROL: the link's two rows");
            assert_eq!(
                *group.lines.borrow(),
                before,
                "CONTROL: the member's two rows"
            );

            // A told row and an untold one go, and two rows come into whatever slots are free.
            for row in [rows[0], rows[3]].map(|row| DeclaredRow::of(row.handle)) {
                let mut gone = wz_session_core::session_tables::RowGone::of(row);
                let told = wz_session_core::session_tables::Going::Told;
                assert!(tables
                    .undeclare(row, None, told, false, &mut gone)
                    .is_some());
            }
            let _later = ["demo/e", "demo/f"].map(|key| subscribe(&mut *tables, key));

            link.room.set(usize::MAX);
            let (_, again) = answer_link(
                tables,
                &asked,
                link_stop,
                FaceLink::UNNAMED,
                &link,
                &mut AnswerTurn::of(None),
            );
            assert!(again.is_none(), "the link's answer ends");
            group.room.set(usize::MAX);
            assert!(
                answer_member(
                    tables,
                    &member,
                    &mut group_stop,
                    answering,
                    MemberReplies::new(&|reply| group.offer(reply))
                ),
                "the member's answer ends"
            );
            let whole = alloc::vec![
                line(0, "demo/a"),
                line(1, "demo/b"),
                line(2, "demo/c"),
                String::from("final 5"),
            ];
            assert_eq!(link.lines.take(), whole, "the link's answer");
            assert_eq!(
                group.lines.take(),
                whole,
                "the member's answer, as the link's"
            );
        });
    }

    /// A linked peer's answer that stops where its link has no room goes on from where it stopped,
    /// each declaration told once and in order, then the Final, as the answer with room tells
    /// them; an AGGREGATE answer stopped at its Final goes on with the Final alone, its gathered
    /// declaration told once and held as told by the kept row's id once it is. The CONTROL is the
    /// answer with room. Turned red by a send the link refused taken as told
    /// (`LinkAnswer::took`), by an answer that goes on from another row than the one it stopped
    /// at (`answer_interest`'s place), by an end that tells its gathered declaration again, or by one
    /// that names subscribers gone while it waited (`LinkAnswer::end`).
    #[cfg(feature = "interest-answer")]
    #[test]
    fn a_link_answer_stopped_for_room_goes_on_where_it_stopped() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};
        use wz_capi_port::SubscriberSink;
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
                let (kept, stopped) = answer_link(
                    tables,
                    asked,
                    progress,
                    FaceLink::UNNAMED,
                    &link,
                    &mut AnswerTurn::of(None),
                );
                let lines = link.lines.borrow();
                told_kept |= kept.subscribers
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
            let rows = ["demo/a", "other/b", "demo/c"].map(|key| {
                // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
                let sink =
                    unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
                tables
                    .declare_subscriber(
                        key,
                        wz_session_core::locality::Locality::Remote,
                        KeyForm::default(),
                        super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                            sink, false,
                        ),
                    )
                    .map_err(|refused| refused.why)
                    .expect("the subscriber is declared")
            });
            let plain = LinkInterest {
                id: 5,
                subscribers: true,
                queryables: false,
                tokens: false,
                aggregate: false,
                key: LinkKey::Every,
                by: AggregateBy::Current,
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
                by: AggregateBy::Kept(9),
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
            let link = Rationed::default();
            let start = AnswerProgress::start(tables);
            let (_, stopped) = answer_link(
                tables,
                &aggregate,
                start,
                FaceLink::UNNAMED,
                &link,
                &mut AnswerTurn::of(None),
            );
            let stopped = stopped.expect("CONTROL: it waits for room ahead of its declaration");
            for row in rows {
                let row = DeclaredRow::of(row.handle);
                let mut gone = wz_session_core::session_tables::RowGone::of(row);
                let told = wz_session_core::session_tables::Going::Told;
                assert!(tables
                    .undeclare(row, None, told, false, &mut gone)
                    .is_some());
            }
            link.room.set(usize::MAX);
            let (told, again) = answer_link(
                tables,
                &aggregate,
                stopped,
                FaceLink::UNNAMED,
                &link,
                &mut AnswerTurn::of(None),
            );
            assert!(again.is_none() && !told.subscribers);
            assert_eq!(link.lines.take(), ["final 5"], "nothing stands to be named");
        });
    }

    /// A linked peer's answer one of whose declarations its link refuses for any cause but room ends
    /// there: no later declaration leaves and no `DeclareFinal`, which would tell the peer it was
    /// told every entity, and nothing is kept to go on with, as zenoh-pico ends one
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `_Z_SET_IF_OK(ret, _z_interest_send_declare_final(zn, id, NULL));`); an AGGREGATE one is not
    /// held as told by its kept row's id. The CONTROL is the same answers refused for want of room,
    /// kept to go on. Turned red by a refusal passed over (`LinkAnswer::took`), or one kept as if
    /// for room (`answer_link`).
    #[cfg(feature = "interest-answer")]
    #[test]
    fn a_link_answer_refused_a_declaration_ends_without_its_final() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};
        use wz_capi_port::SubscriberSink;
        use wz_session_core::response_sink::{DeclareReplySink, ReplySent};
        use wz_session_core::send_wire_error::SendWireError;
        use wz_session_core::session_tables::KeyForm;

        /// A link that takes `first` messages, refuses the next with `why` and takes every one
        /// after it, writing a line for each it takes.
        struct Refusing {
            first: Cell<usize>,
            why: Cell<Option<SendWireError>>,
            lines: RefCell<Vec<String>>,
        }

        impl Refusing {
            fn take(&self, line: String) -> ReplySent {
                if let Some(left) = self.first.get().checked_sub(1) {
                    self.first.set(left);
                } else if let Some(why) = self.why.take() {
                    return Err(why);
                }
                self.lines.borrow_mut().push(line);
                Ok(())
            }
        }

        impl DeclareReplySink for Refusing {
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
                _subscriber_id: u64,
                keyexpr: &str,
                interest_id: u64,
            ) -> ReplySent {
                self.take(alloc::format!("subscriber {keyexpr} {interest_id}"))
            }

            fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
                self.take(alloc::format!("undeclare {subscriber_id}"))
            }
        }

        with_placed_tables(|tables| {
            for key in ["demo/a", "demo/b", "demo/c"] {
                // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
                let sink =
                    unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
                tables
                    .declare_subscriber(
                        key,
                        wz_session_core::locality::Locality::Remote,
                        KeyForm::default(),
                        super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(
                            sink, false,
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
                by: AggregateBy::Current,
            };
            let aggregate = LinkInterest {
                aggregate: true,
                key: LinkKey::Key("demo/**"),
                by: AggregateBy::Kept(9),
                ..plain
            };
            // What an answer refused its message past the first `first` with `why` wrote, whether
            // the kept row holds its aggregate as told, and whether it is kept to go on.
            let answered = |asked: &LinkInterest<'_>, first, why| {
                let link = Refusing {
                    first: Cell::new(first),
                    why: Cell::new(Some(why)),
                    lines: RefCell::default(),
                };
                let start = AnswerProgress::start(tables);
                let (told, left) = answer_link(
                    tables,
                    asked,
                    start,
                    FaceLink::UNNAMED,
                    &link,
                    &mut AnswerTurn::of(None),
                );
                (link.lines.take(), told.subscribers, left.is_some())
            };
            for (why, goes_on) in [
                (SendWireError::NoRoom, true),
                (
                    SendWireError::Codec(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
                    false,
                ),
                (SendWireError::TransportUnavailable, false),
                (SendWireError::FragmentTxBudgetExhausted, false),
                (SendWireError::Expired, false),
            ] {
                assert_eq!(
                    answered(&plain, 1, why),
                    (
                        alloc::vec![String::from("subscriber demo/a 5")],
                        false,
                        goes_on
                    ),
                    "{why:?}"
                );
                assert_eq!(
                    answered(&aggregate, 0, why),
                    (Vec::new(), false, goes_on),
                    "an aggregate: {why:?}"
                );
            }
        });
    }

    /// The line a test writes for an answer's reply: a subscriber's declaration, the Final, or
    /// another kind.
    #[cfg(feature = "group")]
    fn answer_line(reply: MulticastReply<'_>) -> alloc::string::String {
        match reply {
            MulticastReply::Declaration(
                LentDeclaration::SubscriberReply {
                    interest_id,
                    subscriber_id,
                    keyexpr,
                },
                _,
            ) => alloc::format!("subscriber {subscriber_id} {keyexpr} {interest_id}"),
            MulticastReply::Declaration(LentDeclaration::FinalReply { interest_id }, _) => {
                alloc::format!("final {interest_id}")
            }
            _ => alloc::string::String::from("other"),
        }
    }

    /// A member's answer the group refuses a reply of stops at that reply with no `DeclareFinal`,
    /// and the ask kept from it (`OwedAnswer::keep_member`), its key copied, goes on from the refused
    /// reply, each declaration told once, the Final last and once; one refused at its Final goes
    /// on with the Final alone. The CONTROL is the same ask answered whole at once. Turned red by
    /// an answer that writes past a refusal or sends its Final after one
    /// (`MemberAnswer::step`), by one that goes on from its first row or past the refused
    /// reply (`answer_member`'s progress), or by a kept ask that asks another key or other kinds
    /// (`OwedAnswer::member_ask`).
    #[cfg(feature = "group")]
    #[test]
    fn a_member_answer_stops_at_a_refusal_and_goes_on_where_it_stopped() {
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};
        use wz_capi_port::group::GroupDeclarations;
        use wz_capi_port::SubscriberSink;
        use wz_session_core::session_tables::KeyForm;
        use wz_session_mcu::group_drive::ReplyOffer;

        /// What the group takes, one line each, refusing each reply once it holds `room`.
        struct Offered {
            lines: RefCell<Vec<String>>,
            room: Cell<usize>,
        }

        impl Offered {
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
                            sink, false,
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
                group: super::super::group::NthGroup::of_config(0),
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
            let start = AnswerProgress::start(tables);
            let offered = |room| Offered {
                lines: RefCell::new(Vec::new()),
                room: Cell::new(room),
            };
            let whole = offered(usize::MAX);
            let mut whole_at = start;
            assert!(answer_member(
                tables,
                &asked,
                &mut whole_at,
                answering,
                MemberReplies::new(&|reply| whole.offer(reply))
            ));
            assert_eq!(whole.lines.take(), expected, "CONTROL: the whole answer");

            let short = offered(expected.len() - 1);
            let mut at_final = start;
            assert!(
                !answer_member(
                    tables,
                    &asked,
                    &mut at_final,
                    answering,
                    MemberReplies::new(&|reply| short.offer(reply))
                ),
                "the answer stops at its refused Final"
            );
            let mut written = short.lines.take();
            assert_eq!(written, expected[..expected.len() - 1], "no Final yet");
            short.room.set(usize::MAX);
            assert!(answer_member(
                tables,
                &asked,
                &mut at_final,
                answering,
                MemberReplies::new(&|reply| short.offer(reply))
            ));
            written.extend(short.lines.take());
            assert_eq!(written, expected, "the Final alone after");

            let refusing = offered(1);
            let mut stopped = start;
            assert!(
                !answer_member(
                    tables,
                    &asked,
                    &mut stopped,
                    answering,
                    MemberReplies::new(&|reply| refusing.offer(reply))
                ),
                "the answer stops at the refused reply"
            );
            let mut written = refusing.lines.take();
            assert_eq!(
                written,
                expected[..1],
                "the answer stops at the refused reply, with no Final"
            );
            let mut owed = None;
            assert!(OwedAnswer::keep_member(&mut owed, &asked, stopped));
            let mut owed = owed.expect("the ask's key is kept");
            drop(key);
            refusing.room.set(usize::MAX);
            let (kept, progress) = owed.member_answer();
            assert!(answer_member(
                tables,
                &kept,
                progress,
                answering,
                MemberReplies::new(&|reply| refusing.offer(reply))
            ));
            written.extend(refusing.lines.take());
            assert_eq!(
                written, expected,
                "the kept ask goes on from the refused reply, each told once, its Final last"
            );
        });
    }

    /// An ask is kept with its key copied into a buffer of the build's longest key: a key that
    /// fits it is kept as asked, and one the buffer refuses (past the bound of a build without a
    /// heap, whose buffer is bounded; a heap's buffer refuses none) is not kept at all. The
    /// CONTROL is the buffer's own verdict on the long key. Turned red by a kept ask that keeps
    /// another key, another kind or a cut one, or by one that says it kept an ask it did not
    /// (`OwedAnswer::keep_member`, `OwedAnswer::member_ask`).
    #[cfg(feature = "group")]
    #[test]
    fn an_ask_is_kept_with_its_key_or_not_at_all() {
        let progress = AnswerProgress {
            from: 0,
            made_from: None,
            #[cfg(feature = "interest-answer")]
            met: AnswerMet {
                subscribers: false,
                #[cfg(feature = "liveliness")]
                tokens: false,
                told: 0,
            },
        };
        let owed = |asked: &MemberAsk<'_>| {
            let mut slot = None;
            let kept = OwedAnswer::keep_member(&mut slot, asked, progress);
            assert_eq!(
                kept,
                slot.is_some(),
                "what it says it kept is what it holds"
            );
            slot
        };
        let ask = |key| MemberAsk {
            id: 3,
            keyexprs: true,
            subscribers: false,
            queryables: true,
            tokens: false,
            key,
        };
        let every = owed(&ask(None)).expect("an ask of every key is kept");
        let kept = every.member_ask();
        assert_eq!((kept.id, kept.keyexprs, kept.queryables), (3, true, true));
        assert!(!kept.subscribers && !kept.tokens && kept.key.is_none());
        let fits = owed(&ask(Some("demo/**"))).expect("a short key is kept");
        assert_eq!(fits.member_ask().key, Some("demo/**"));
        let long =
            alloc::string::String::from("k").repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        let past = owed(&ask(Some(&long)));
        if KeyexprBuf::new().push_str(&long).is_err() {
            assert!(
                past.is_none(),
                "a key past the bounded buffer is not kept cut"
            );
        } else {
            assert_eq!(
                past.expect("a growable buffer keeps every key")
                    .member_ask()
                    .key,
                Some(long.as_str())
            );
        }
    }

    /// The bytes of the rows a session's tables' description lays out.
    #[cfg(feature = "declare")]
    const ONE_TABLE_BYTES: usize = match wz_session_core::bounded::laid_out_bytes(
        super::super::CoopTables::<wz_capi_port::PortCallbacks>::places(0).seq_lines(),
        false,
    ) {
        Ok(bytes) => bytes,
        Err(refused) => panic!("{}", refused.reason()),
    };

    /// The writes of a region's open over a `OneTables`, folded from its tables' description.
    #[cfg(feature = "declare")]
    const ONE_TABLE_LAID: [wz_session_core::bounded::LaidLine; OneTables::LINES.seq_lines().len()] =
        match wz_session_core::bounded::laid_out(OneTables::LINES.seq_lines()) {
            Ok(laid) => laid,
            Err(refused) => panic!("{}", refused.reason()),
        };

    /// A session's tables of the region policy, their rows and their key arena, laid out as a
    /// region of the build's shape lays them out: tables made rowless hold no row to declare in.
    #[cfg(feature = "declare")]
    struct OneTables {
        tables: super::super::CoopTables<wz_capi_port::PortCallbacks>,
        rows: wz_session_core::bounded::LaidRows<ONE_TABLE_BYTES>,
        keys: wz_session_core::key_arena::KeyArena<4096>,
    }

    #[cfg(feature = "declare")]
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
    #[cfg(feature = "declare")]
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
    #[cfg(feature = "declare")]
    unsafe fn hears_nothing(
        _context: *mut core::ffi::c_void,
        _sample: &wz_session_core::sink::SampleRef<'_>,
    ) {
    }

    /// A subscriber's row is read into the one declaration value every link's send writes, under
    /// the id and kind its table names; the same handle named as a row of another table reads as
    /// none, and so does the row once it is undeclared. The CONTROL is the subscriber read while
    /// it stands. Turned red by an arm of `SessionTables::declared_as` that reads another table's
    /// row, drops the row's id or kind, or reads a row the tables hold no more.
    #[cfg(feature = "declare")]
    #[test]
    fn a_row_is_read_into_its_declaration_by_its_own_table_alone() {
        use wz_capi_port::SubscriberSink;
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
                    super::super::SubscriberRow::<wz_capi_port::PortCallbacks>::new(sink, false),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared");
            let row = DeclaredRow::of(declared.handle);
            match tables.declared_as::<Delta<'_>>(row, Telling::AsMade) {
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
                tables
                    .declared_as::<Delta<'_>>(elsewhere, Telling::AsMade)
                    .is_none(),
                "a handle named as another table's row reads that table, which holds none"
            );
            let mut gone = wz_session_core::session_tables::RowGone::of(row);
            let told = wz_session_core::session_tables::Going::Told;
            let undeclared = tables.undeclare(row, None, told, false, &mut gone);
            assert!(undeclared.is_some(), "the subscriber stood");
            drop(gone);
            assert!(
                tables
                    .declared_as::<Delta<'_>>(row, Telling::AsMade)
                    .is_none(),
                "a row the tables hold no more names no declaration"
            );
        });
    }

    /// Hears nothing of a token it is handed: the callback of a liveliness subscriber whose calls
    /// this module never makes.
    #[cfg(feature = "liveliness")]
    unsafe fn hears_no_token(
        _context: *mut core::ffi::c_void,
        _sample: wz_session_core::declare::liveliness_sample::LivelinessSample<'_>,
    ) {
    }

    /// A liveliness subscriber's row is a row of the subscribers' one table: read through a word
    /// of either table it is its Interest, with its history. Turned red by
    /// `SessionTables::declared_as` reading the row as a subscriber's declaration.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_liveliness_subscribers_row_is_told_as_its_interest() {
        use wz_capi_port::LivelinessSink;
        use wz_session_core::session_tables::KeyForm;

        with_placed_tables(|tables| {
            // SAFETY: `hears_no_token` reads nothing, and no context or drop is given.
            let sink = unsafe { LivelinessSink::raw(hears_no_token, core::ptr::null_mut(), None) };
            let live = tables
                .declare_liveliness_subscriber(
                    "demo/l",
                    true,
                    KeyForm::default(),
                    super::super::LivelinessRow::<wz_capi_port::PortCallbacks>::new(sink),
                )
                .map_err(|refused| refused.why)
                .expect("the liveliness subscriber is declared");
            let bits = DeclaredRow::of(live.handle).row;
            for table in [
                DeclaredTable::LivelinessSubscribers,
                DeclaredTable::Subscribers,
            ] {
                match tables
                    .declared_as::<Delta<'_>>(DeclaredRow { table, row: bits }, Telling::AsMade)
                {
                    Some(Delta::Ask { id, history, .. }) => {
                        assert_eq!(id, live.id, "the row's own id is told");
                        assert!(history, "with the history it asked for");
                    }
                    _ => panic!("a liveliness subscriber's row is told as its Interest"),
                }
            }
        });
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

    /// A link that stands and lost what it was told is asked again at waits that double while it
    /// loses every turn, a millisecond after the first, and from a millisecond again once a turn
    /// was taken or a change past the replay was lost. Turned red by a lost turn that counts as
    /// progress, or by a retelling that leaves the replay finished.
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_lost_datagram_is_told_again_at_waits_that_double() {
        let mut replay = Replay::default();
        replay.start(100);
        let mut now_ms = 100;
        let waits = [1, 1, 2, 4, 8, 16].map(|_: u64| {
            replay.tell_again(true, now_ms);
            assert!(!replay.finished(), "the face is owed what was lost");
            let due_ms = replay.next_turn_ms().expect("a turn is due");
            let wait_ms = due_ms - now_ms;
            now_ms = due_ms;
            wait_ms
        });
        assert_eq!(waits, [1, 1, 2, 4, 8, 16]);
        replay.progressed(true, now_ms);
        replay.tell_again(true, now_ms);
        assert_eq!(replay.next_turn_ms(), Some(now_ms + 1), "a turn was taken");
        replay.tell_again(false, now_ms + 500);
        assert_eq!(
            replay.next_turn_ms(),
            Some(now_ms + 501),
            "a change made past the replay"
        );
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
        let mut replay = Replay::default();
        replay.start(100);
        assert_eq!(replay.refused(false, 100, pace), TurnEnd::EndsLink);
        assert!(replay.finished(), "the link that ends is owed nothing more");
        assert_eq!(replay.next_turn_ms(), None);
    }

    /// With a retry wait, a refused turn is tried again after that wait and not the turn's
    /// interval, until no declaration has gone out for the no-progress bound, counted from the
    /// start of the replay when none has.
    #[test]
    fn a_refused_turn_is_retried_at_the_retry_wait_until_no_progress_ends_the_link() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 50);
        let mut replay = Replay::default();
        replay.start(100);
        assert_eq!(replay.refused(false, 120, pace), TurnEnd::Kept);
        assert_eq!(
            replay.next_turn_ms(),
            Some(123),
            "the retry wait (3 ms), not the turn interval (10 ms)"
        );
        assert_eq!(replay.refused(false, 149, pace), TurnEnd::Kept);
        assert_eq!(
            replay.refused(false, 150, pace),
            TurnEnd::EndsLink,
            "50 ms with nothing told since the replay began"
        );
        assert!(replay.finished());
    }

    /// A declaration the link took starts the no-progress stretch again, even in a turn the link
    /// then refused; and a no-progress bound of 0 never gives up.
    #[test]
    fn a_declaration_told_starts_the_no_progress_stretch_again() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 50);
        let mut replay = Replay::default();
        replay.start(100);
        assert_eq!(replay.refused(true, 140, pace), TurnEnd::Kept);
        assert_eq!(replay.refused(false, 189, pace), TurnEnd::Kept);
        assert_eq!(replay.refused(false, 190, pace), TurnEnd::EndsLink);

        let patient = pace_answering(3, 0);
        let mut replay = Replay::default();
        replay.start(0);
        assert_eq!(replay.refused(false, u64::MAX, patient), TurnEnd::Kept);
    }

    /// A refused turn holds back what is owed until a turn is taken. Turned red by a refusal still
    /// held after a turn the link took (`Replay::goes_on`, `Replay::finish`).
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    #[test]
    fn a_refusal_holds_the_rest_back_until_a_turn_is_taken() {
        // A build that reaches no pace ends the link on a refused turn.
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 0);
        let mut replay = Replay::default();
        replay.start(0);
        replay.goes_on(true, 0, pace);
        assert!(!replay.held_back(), "CONTROL: nothing refused");
        assert_eq!(replay.refused(false, 10, pace), TurnEnd::Kept);
        assert!(replay.held_back(), "the refused turn holds the rest back");
        replay.goes_on(true, 13, pace);
        assert!(!replay.held_back(), "a turn the link took");
        assert_eq!(replay.refused(false, 23, pace), TurnEnd::Kept);
        replay.finish();
        assert!(!replay.held_back(), "all is told");
        replay.start(30);
        assert_eq!(replay.refused(false, 30, pace), TurnEnd::Kept);
        replay.discard();
        assert!(!replay.held_back(), "the link is gone");
    }

    /// A replay whose turns tell its peer something, at the pace's interval, is no stalled one,
    /// however late the next turn is made; one whose last turn told nothing stands still since the
    /// turn that did, until a turn tells again. So does one with no pace, whose link had no room.
    /// Turned red by a stall read of a turn that waits its time (`Replay::stalled_since_ms`), or by
    /// one told by the time of the turn that told nothing.
    #[cfg(wz_holds_chains)]
    #[test]
    fn a_replay_stalls_since_the_last_turn_that_told_something() {
        let mut replay = Replay::default();
        replay.start(5);
        assert_eq!(replay.stalled_since_ms(None), None, "its first turn is due");
        replay.goes_on(true, 7, None);
        assert_eq!(
            replay.stalled_since_ms(None),
            Some(7),
            "no room for the rest"
        );
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        let pace = ReplayPacing::new(1, 10);
        if pace.is_none() {
            return;
        }
        let mut replay = Replay::default();
        replay.start(0);
        replay.goes_on(true, 3, pace);
        assert_eq!(replay.stalled_since_ms(pace), None);
        replay.goes_on(false, 14, pace);
        assert_eq!(replay.stalled_since_ms(pace), Some(3));
        replay.goes_on(false, 24, pace);
        assert_eq!(replay.stalled_since_ms(pace), Some(3));
        replay.goes_on(true, 34, pace);
        assert_eq!(replay.stalled_since_ms(pace), None, "told again");
    }

    /// A turn that leaves something owed waits the interval, its budget a burst when it is due and
    /// none before; once all is told a write's budget is everything. The CONTROL is an idle replay,
    /// which owes no turn. Turned red by a budget handed before its time (`Replay::budget`), or by a
    /// wait that is not the interval (`Replay::goes_on`).
    #[test]
    fn a_turn_tells_a_burst_at_its_time_until_all_is_told() {
        let pace = ReplayPacing::new(2, 10);
        let mut replay = Replay::default();
        assert!(replay.finished() && !replay.turn_due(u64::MAX), "CONTROL");
        assert_eq!(replay.budget(0, pace), Some(usize::MAX), "CONTROL");
        replay.start(100);
        assert!(!replay.finished());
        // A build whose replays wait for no time has no turn to time.
        if !Replay::TIMED {
            assert_eq!(replay.budget(99, None), Some(usize::MAX), "one turn");
            assert!(!replay.turn_due(u64::MAX));
            return;
        }
        assert_eq!(replay.budget(99, pace), None, "not before its time");
        assert!(!replay.turn_due(99));
        assert!(replay.turn_due(100), "the first turn is due at once");
        // A build that reaches no pace times the beginning alone: its one turn tells everything, and
        // what the link had no room for waits for the room.
        let paced = ReplayPacing::REACHABLE;
        let burst = if paced { 2 } else { usize::MAX };
        let pace = pace.filter(|_| paced);
        assert_eq!(replay.budget(100, pace), Some(burst), "a burst");
        replay.goes_on(true, 100, pace);
        assert_eq!(replay.next_turn_ms(), paced.then_some(110));
        assert!(!replay.turn_due(109), "the next turn waits the interval");
        assert_eq!(replay.turn_due(110), paced);
        replay.finish();
        assert!(replay.finished() && !replay.turn_due(u64::MAX));
        assert_eq!(replay.budget(110, pace), Some(usize::MAX));
    }

    /// The Final of the initial interest is owed until it is taken, once, a replay begun anew over
    /// the same link owing no second, and is gone with the link. The CONTROL is a link that comes
    /// up owing none. Turned red by a Final taken twice, or carried to the next link.
    #[cfg(wz_initial_final)]
    #[test]
    fn the_initial_final_is_taken_once_and_gone_with_its_link() {
        let mut replay = Replay::default();
        replay.owe_initial_final(false, PushId::NONE);
        replay.start(0);
        assert_eq!(replay.take_end(), None, "CONTROL: none was owed");
        replay.owe_initial_final(true, PushId::NONE);
        replay.start(0);
        #[cfg(not(wz_told_at_once))]
        assert!(replay.owes_end(), "a replay begun anew keeps it");
        let end = replay.take_end();
        assert_eq!(end, Some(PushId::NONE), "a replay begun anew keeps it");
        assert_eq!(replay.take_end(), None, "and only once");
        // A build that keeps what each face was told keeps an end not sent too.
        #[cfg(not(wz_told_at_once))]
        {
            assert!(!replay.owes_end());
            replay.owe_end_again(PushId::NONE);
            assert_eq!(replay.take_end(), end, "one not sent is owed again");
        }
        replay.owe_initial_final(true, PushId::NONE);
        assert_eq!(replay.refused(false, 0, None), TurnEnd::EndsLink);
        assert_eq!(replay.take_end(), None, "given up with the link");
        replay.owe_initial_final(true, PushId::NONE);
        replay.discard();
        assert_eq!(replay.take_end(), None, "gone with the link");
    }

    /// The push's interest id is the one settled as the link came up, while the replay is under
    /// way and the link owes the push's `DeclareFinal`, and none once the Final is taken, for a
    /// link that owes no Final, or before the replay begins. The CONTROL is the push under way.
    /// Turned red by a `Replay::push_id` that reads the id without the Final owed, or after it.
    #[cfg(wz_initial_final)]
    #[test]
    fn the_push_id_marks_the_push_alone() {
        let mut replay = Replay::default();
        let pushed = PushId::settled(Some(INITIAL_INTEREST_ID));
        replay.owe_initial_final(true, pushed);
        assert_eq!(replay.push_id().get(), None, "before the replay begins");
        replay.start(0);
        assert_eq!(
            replay.push_id().get(),
            Some(INITIAL_INTEREST_ID),
            "CONTROL: the push under way"
        );
        let end = replay.take_end();
        assert_eq!(end, Some(pushed), "the Final of the push");
        assert_eq!(replay.push_id().get(), None, "once the Final is taken");
        // A build that tells a lost end again tells what goes before it in the push's envelope.
        #[cfg(not(wz_told_at_once))]
        {
            replay.owe_end_again(pushed);
            assert_eq!(replay.push_id(), pushed, "a Final owed again");
        }
        let mut unowed = Replay::default();
        unowed.owe_initial_final(false, pushed);
        unowed.start(0);
        assert_eq!(unowed.push_id().get(), None, "a link owing no Final");
        assert_eq!(
            core::mem::size_of::<Option<PushId>>(),
            core::mem::size_of::<PushId>(),
            "that none is owed takes no byte of the row's"
        );
    }

    /// The push's id is the one the envelope rule settles for the push to the peer hat's face,
    /// under either value of the session's `initial-push-interest-id`: the initial interest's
    /// under `zero`, none under `none`. The CONTROL is `zero`'s. Turned red by a `PushId::settled`
    /// that drops the id the rule names, or a `PushId::get` that names another.
    #[cfg(wz_initial_final)]
    #[test]
    fn the_push_id_is_the_id_the_envelope_rule_settles() {
        use wz_session_core::policy::InitialPushInterestId;
        for policy in [InitialPushInterestId::Zero, InitialPushInterestId::None] {
            let id =
                declaration_interest(DeclarationCause::InitialPush, DeclaredFace::PeerHat, policy);
            assert_eq!(PushId::settled(id).get(), id, "{policy:?}");
        }
        assert_eq!(
            PushId::settled(Some(INITIAL_INTEREST_ID)).get(),
            Some(INITIAL_INTEREST_ID),
            "CONTROL: zero's"
        );
        assert_eq!(PushId::NONE.get(), None);
    }

    /// A build that ends no push with the initial interest's `DeclareFinal` passes no push id down
    /// the send: the id is no bytes and names no interest. Turned red by a `PushId` that holds a
    /// field in such a build.
    #[cfg(not(wz_initial_final))]
    #[test]
    fn a_build_that_ends_no_push_passes_no_push_id() {
        assert_eq!(core::mem::size_of::<PushId>(), 0);
        assert_eq!(PushId::NONE.get(), None);
        assert_eq!(Replay::default().push_id(), PushId::NONE);
    }

    /// A session that is not paced gives its replay up on the first send the link refuses, even
    /// after the link took some of the turn, so the link ends and the next one is told everything
    /// from the start, as upstream's reopen does; it does not try the send again on this link. The
    /// CONTROL is a turn the link had no room to finish, which goes on as it has room, with no time
    /// to wait for. Turned red by `Replay::refused` retrying with no pace, or `Replay::goes_on`
    /// timing a turn of no pace.
    #[test]
    fn an_unpaced_refusal_ends_the_link() {
        let mut unpaced = Replay::default();
        unpaced.start(100);
        unpaced.goes_on(true, 100, None);
        assert!(!unpaced.finished(), "CONTROL: more is owed");
        assert_eq!(
            unpaced.next_turn_ms(),
            None,
            "CONTROL: as the link has room"
        );
        assert_eq!(unpaced.budget(100, None), Some(usize::MAX), "CONTROL");
        assert_eq!(unpaced.refused(true, 100, None), TurnEnd::EndsLink);
        assert!(
            unpaced.finished(),
            "the link that ends is owed nothing more"
        );
        assert_eq!(unpaced.next_turn_ms(), None);
    }
}
