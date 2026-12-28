// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declarations a node tells a face at once, sent in turns where its session's
//! `declaration-sync-pacing` says so.
//!
//! A node tells a face all of what it holds at two moments: as the face comes up, one taken over
//! from the session among them, and as the tree that routes its declarations gains the node behind
//! it. Each is one call of the tables, and without a pace its declarations leave in that call, as
//! upstream's do (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`).
//!
//! With one ([`ReplayPacing`]) the face keeps a [`Replay`] from the beginning of the call: a burst
//! leaves in it and the rest waits here, a burst for each interval of the router's clock, which the
//! engine's tick reads ([`FaceRouter::replay_due_us`]). What the node says of its declarations while
//! some wait goes behind them, so the face reads everything in the order it was said: a later
//! declaration, the end of an answer, an interest that asks what the face holds, a list of links by
//! whose numbers a declaration names its node. Data goes at once. The end of what the face was told
//! nothing of is said by saying nothing, and neither is what it ended.
//!
//! What a link has no room for is held by its lanes ([`egress`](super::egress)), whose own bound
//! closes a face that takes nothing, so a turn is refused by no link and the pace's answer to a
//! refusal is not read here.

use std::sync::atomic::{AtomicU64, Ordering};

use super::taken_over::HeldByPeer;
use super::*;
use crate::face_io::FaceIo;
use wz_session_core::replay_pacing::ReplayPacing;

/// An entity as a face is told it: by its id where it has one, and otherwise by its key and the node
/// it is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Entity {
    kind: EntityKind,
    id: u64,
    key: Option<String>,
    source: u16,
}

/// What a message is to the turns of a replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A declaration or the end of one, which a turn's burst counts.
    Declaration,
    /// The end of the node's initial declarations, which the pace has its own rule for
    /// ([`ReplayPacing::final_fits`]).
    InitialEnd,
    /// Said of the declarations before it, and counted by no burst.
    Behind,
}

/// A message to a face that is told its declarations in turns.
struct Said {
    message: NetworkMessage,
    part: Part,
    /// The entity it declares, or ends where the second is set.
    entity: Option<(Entity, bool)>,
    /// The key it is about where it names none ([`RouterFaceContext::known`]).
    known: Option<String>,
    reliable: bool,
    express: bool,
    priority: Priority,
}

/// Why a face is told all of what the node holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Replayed {
    /// It comes up: it was told nothing, or what `take_told` says next.
    ComingUp,
    /// The tree gained the node behind it: it was told what the node sent it so far.
    Gained,
}

/// The declarations a face is told in turns: kept from the beginning of the call that says them
/// until none waits.
pub(super) struct Replay {
    /// Whether the call that says them goes on: its burst leaves in it.
    open: bool,
    /// How many of the turn's burst went.
    in_turn: usize,
    waiting: VecDeque<Said>,
    /// What the face holds of the node, where all it was told is known: the end of anything else
    /// is not sent.
    told: Option<HashSet<Entity>>,
    /// Whether a turn's messages are being sent, by a thread that let go of the replay: what is
    /// said meanwhile goes behind them.
    sending: bool,
    /// Whether the next turn has its time.
    timed: bool,
}

impl Replay {
    fn begun(why: Replayed) -> Self {
        Self {
            open: true,
            in_turn: 0,
            waiting: VecDeque::new(),
            told: (why == Replayed::ComingUp).then(HashSet::new),
            sending: false,
            timed: false,
        }
    }

    /// `said` where it goes now, and `None` where it waits or nothing is to be said.
    fn say(&mut self, pace: ReplayPacing, said: Said) -> Option<Said> {
        if let Some((entity, true)) = &said.entity {
            if self.take_back(entity) {
                return None;
            }
        }
        if self.open && !self.sending && self.waiting.is_empty() && self.fits(pace, said.part) {
            self.count(pace, &said);
            return Some(said);
        }
        self.waiting.push_back(said);
        None
    }

    /// Whether the face was told nothing of `entity` while its declaration waits, which is let go.
    fn take_back(&mut self, entity: &Entity) -> bool {
        if self.told.as_ref().is_none_or(|told| told.contains(entity)) {
            return false;
        }
        let waited = self.waiting.len();
        self.waiting
            .retain(|said| !matches!(&said.entity, Some((of, false)) if of == entity));
        self.waiting.len() < waited
    }

    /// Whether the turn has room for `part`.
    fn fits(&self, pace: ReplayPacing, part: Part) -> bool {
        match part {
            Part::Declaration => self.in_turn < pace.burst(),
            Part::InitialEnd => pace.final_fits(self.in_turn),
            Part::Behind => true,
        }
    }

    /// `said` goes in this turn.
    fn count(&mut self, pace: ReplayPacing, said: &Said) {
        let counts = match said.part {
            Part::Declaration => true,
            // Counted where a full burst has no room for it.
            Part::InitialEnd => !pace.final_fits(pace.burst()),
            Part::Behind => false,
        };
        self.in_turn += usize::from(counts);
        if let (Some(told), Some((entity, ends))) = (&mut self.told, &said.entity) {
            if *ends {
                told.remove(entity);
            } else {
                told.insert(entity.clone());
            }
        }
    }

    /// Take out what the next turn sends.
    fn turn(&mut self, pace: ReplayPacing) -> Vec<Said> {
        self.in_turn = 0;
        self.sending = true;
        let mut turn = Vec::new();
        while let Some(next) = self.waiting.front() {
            if !self.fits(pace, next.part) {
                break;
            }
            let Some(said) = self.waiting.pop_front() else {
                break;
            };
            self.count(pace, &said);
            turn.push(said);
        }
        turn
    }
}

/// When the turns the node's faces wait for are due.
pub(super) struct ReplayTurns<L: RouterEngine> {
    faces: L::Lock<Vec<(FaceRowRef, u64)>>,
    /// The first of them by the router's clock, `u64::MAX` for none: read without the lock by every
    /// tick, and written under it.
    next_us: AtomicU64,
}

impl<L: RouterEngine> Default for ReplayTurns<L> {
    fn default() -> Self {
        Self {
            faces: L::mutex(Vec::new()),
            next_us: AtomicU64::new(u64::MAX),
        }
    }
}

impl<L: RouterEngine> ReplayTurns<L> {
    /// `face` has a turn at `due_us`.
    fn time(&self, face: FaceRowRef, due_us: u64) {
        L::with(&self.faces, |faces| {
            faces.push((face, due_us));
            self.next_us.fetch_min(due_us, Ordering::Relaxed);
        });
    }

    /// Take out the faces whose turn is due at `now_us`.
    fn due(&self, now_us: u64) -> Vec<FaceRowRef> {
        if self.next_us.load(Ordering::Relaxed) > now_us {
            return Vec::new();
        }
        L::with(&self.faces, |faces| {
            let mut due = Vec::new();
            faces.retain(|(face, at_us)| {
                let waits = *at_us > now_us;
                if !waits {
                    due.push(*face);
                }
                waits
            });
            let next = faces.iter().map(|(_, at_us)| *at_us).min();
            self.next_us
                .store(next.unwrap_or(u64::MAX), Ordering::Relaxed);
            due
        })
    }
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// When the first turn of the declarations a face is told in turns is due by the router's
    /// clock, `None` while no face waits for one: a [`tick_due`](Self::tick_due) from then on sends
    /// it. The [`wake_signal`](crate::router_inbound::RouterInbound::wake_signal) is told as a
    /// turn is given its time.
    pub fn replay_due_us(&self) -> Option<u64> {
        let due_us = self.replay_turns.next_us.load(Ordering::Relaxed);
        (due_us != u64::MAX).then_some(due_us)
    }

    /// The pace the node's session states, `None` where a face is told everything at once.
    fn replay_pace(&self) -> Option<ReplayPacing> {
        if !ReplayPacing::REACHABLE {
            return None;
        }
        ReplayPacing::of_snapshot(&self.policy, &self.limits)
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// The face `id` is told all of what the node holds from here until
    /// [`end_replay`](Self::end_replay). One whose last replay goes on goes on from it.
    pub(super) fn begin_replay(&self, id: FaceId, why: Replayed) {
        if self.replay_pace().is_none() {
            return;
        }
        if let Some(state) = self.tables.faces.get(&id) {
            L::with(&state.runtime.replay, |replay| {
                replay
                    .get_or_insert_with(|| Box::new(Replay::begun(why)))
                    .open = true;
            });
        }
    }

    /// The face `id`, which comes up, holds what `held` says it was told.
    pub(super) fn replay_after(&self, id: FaceId, held: &HeldByPeer) {
        let Some(state) = self.tables.faces.get(&id) else {
            return;
        };
        L::with(&state.runtime.replay, |replay| {
            if let Some(told) = replay.as_mut().and_then(|replay| replay.told.as_mut()) {
                told.extend(held.declared.iter().map(|told| Entity {
                    kind: told.kind,
                    id: told.id,
                    key: None,
                    source: 0,
                }));
            }
        });
    }

    /// The face `id` was told all of what the node holds: what waits has its turn an interval from
    /// now.
    pub(super) fn end_replay(&self, id: FaceId) {
        let Some(pace) = self.replay_pace() else {
            return;
        };
        let Some(state) = self.tables.faces.get(&id) else {
            return;
        };
        let waits = L::with(&state.runtime.replay, |kept| {
            let Some(replay) = kept else {
                return false;
            };
            replay.open = false;
            if replay.waiting.is_empty() && !replay.sending {
                *kept = None;
                return false;
            }
            !core::mem::replace(&mut replay.timed, true)
        });
        if waits {
            self.time_replay(state.runtime, pace);
        }
    }

    /// [`begin_replay`](Self::begin_replay) of the faces of `tier` whose node is one of the children
    /// `gained` names, which are returned for their [`end_replay`](Self::end_replay).
    pub(super) fn begin_replays_to(&self, tier: Region, gained: &[(Zid, Vec<Zid>)]) -> Vec<FaceId> {
        if self.replay_pace().is_none() {
            return Vec::new();
        }
        let is_gained = |zid: &Zid| gained.iter().any(|(_, children)| children.contains(zid));
        let faces: Vec<FaceId> = self
            .tables
            .faces
            .of_tier(tier)
            .filter(|(_, state)| state.runtime.peer_zid.as_ref().is_some_and(is_gained))
            .map(|(id, _)| id)
            .collect();
        for &id in &faces {
            self.begin_replay(id, Replayed::Gained);
        }
        faces
    }

    /// The next turn of the face of `runtime` is due an interval of `pace` from now.
    fn time_replay(&self, runtime: &FaceRuntime<F, L>, pace: ReplayPacing) {
        let due_us = self.deadline_after(Duration::from_millis(pace.interval_ms()));
        self.replay_turns.time(runtime.place(), due_us);
        L::wake(&self.wake_signal_of());
    }

    /// Send `msg` to the face `id`, or have it wait for a turn of the declarations the face is told
    /// in turns. Whether the face took it, now or later.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn egress_in_turn(
        &self,
        id: FaceId,
        state: Face<'_, F, L>,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        known: Option<&str>,
    ) -> bool {
        let turns = matches!(
            msg,
            NetworkMessage::Declare(_) | NetworkMessage::Interest(_) | NetworkMessage::Oam(_)
        );
        let msg = match self.replay_pace().filter(|_| turns) {
            None => msg,
            Some(pace) => {
                let goes = L::with(&state.runtime.replay, |replay| match replay {
                    None => Some(msg),
                    Some(replay) => {
                        let (part, entity) = part_of(&msg, state);
                        let said = Said {
                            message: msg,
                            part,
                            entity,
                            known: known.map(str::to_owned),
                            reliable,
                            express,
                            priority,
                        };
                        replay.say(pace, said).map(|said| said.message)
                    }
                });
                let Some(msg) = goes else {
                    return true;
                };
                msg
            }
        };
        let context = RouterFaceContext {
            face: state,
            known,
            clock: &*self.clock,
        };
        self.egress_through(
            id,
            state.runtime,
            &context,
            msg,
            reliable,
            express,
            priority,
        )
    }

    /// Send each face whose turn is due what it is told in it.
    pub(super) fn take_replay_turns(&self) {
        let Some(pace) = self.replay_pace() else {
            return;
        };
        for place in self.replay_turns.due(self.now_us()) {
            // One that left is told nothing more.
            let Some(state) = self.tables.faces.at(place) else {
                continue;
            };
            let turn = L::with(&state.runtime.replay, |replay| {
                replay.as_mut().map(|replay| replay.turn(pace))
            });
            for said in turn.into_iter().flatten() {
                let context = RouterFaceContext {
                    face: state,
                    known: said.known.as_deref(),
                    clock: &*self.clock,
                };
                self.egress_through(
                    place.id,
                    state.runtime,
                    &context,
                    said.message,
                    said.reliable,
                    said.express,
                    said.priority,
                );
            }
            let goes_on = L::with(&state.runtime.replay, |kept| {
                let Some(replay) = kept else {
                    return false;
                };
                replay.sending = false;
                if replay.waiting.is_empty() {
                    *kept = None;
                    return false;
                }
                true
            });
            if goes_on {
                self.time_replay(state.runtime, pace);
            }
        }
    }
}

/// What `msg`, which leaves for the face of `state`, is to the turns of its replay, and the entity
/// it declares or ends.
fn part_of<F: FaceIo, L: RouterEngine>(
    msg: &NetworkMessage,
    state: Face<'_, F, L>,
) -> (Part, Option<(Entity, bool)>) {
    let NetworkMessage::Declare(declare) = msg else {
        return (Part::Behind, None);
    };
    let (kind, id, ends) = match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclFinal(_) => {
            let of = declare.interest_id.as_option();
            let initial = of == Some(&INITIAL_INTEREST_ID);
            let part = if initial {
                Part::InitialEnd
            } else {
                Part::Behind
            };
            return (part, None);
        }
        DeclareOwnedVariant::CodecZenohDeclSubscriber(s) => (EntityKind::Subscriber, s.id, false),
        DeclareOwnedVariant::CodecZenohDeclQueryable(q) => (EntityKind::Queryable, q.id, false),
        DeclareOwnedVariant::CodecZenohDeclToken(t) => (EntityKind::Token, t.id, false),
        DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => (EntityKind::Subscriber, u.id, true),
        DeclareOwnedVariant::CodecZenohUndeclQueryable(u) => (EntityKind::Queryable, u.id, true),
        DeclareOwnedVariant::CodecZenohUndeclToken(u) => (EntityKind::Token, u.id, true),
        _ => return (Part::Declaration, None),
    };
    // A sourced declaration has no id: its key and its node say which it is.
    let (key, source) = if id == 0 {
        let facts = JudgedFacts::of_message(msg, true);
        let key = resolve_governed_keyexpr(&facts, &state.facts.keyexpr_table);
        (key, read_declare_source(declare))
    } else {
        (None, 0)
    };
    let entity = Entity {
        kind,
        id,
        key,
        source,
    };
    (Part::Declaration, Some((entity, ends)))
}
