// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session asks its group once for the tokens its members hold as the first token of a member
//! stands (`MulticastDispatcher::note_token_stands`): that the member says it in answer is what an
//! answer without it is read by, once the member was lost and took it back unheard.

use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::frame_encode::encode_frame_with_declare;
use wz_session_core::interest_build::interest_body;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant, InterestOwned};
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_session_core_test_support as fx;

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::group_wire::{beacon_at, hand_in, walk_datagram, Ask};
use crate::EngineHold;

/// The key of the session's liveliness subscriber.
const WATCHED: &str = "demo/alive/**";
/// The keys of the tokens a node holds in turn.
const HELD: &str = "demo/alive/held";
const LATER: &str = "demo/alive/later";
/// The lease of every node (`super::group_wire::params`) and of the session.
const LEASE_MS: u64 = 10_000;
/// How often a node says a JOIN: a beat of the lease, the longest pause between two asks.
const BEAT_MS: u64 = LEASE_MS / 8;
const STEP_MS: u64 = 5;
/// Of the nodes the test plays, the first; the session is the member 1.
const FIRST: u8 = 9;

/// What a node does with the asks it hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answers {
    /// It answers those zenoh-pico's members answer.
    Known,
    /// And the one for each to say its tokens again ([`Ask::again`]).
    Every,
    /// It ends its answer to those zenoh-pico's members answer, and leaves out of it the tokens it
    /// holds.
    Ends,
    /// None.
    Nothing,
}

/// A node of the group the test plays.
struct Node {
    id: u8,
    answers: Answers,
    /// The next number of its reliable channel.
    next: u8,
    /// Its token, and the id it says it by.
    holds: Option<(u64, &'static str)>,
    /// Whether the session and it hear each other.
    up: bool,
}

/// A session of the group and the nodes beside it.
struct Group {
    turns: Turns,
    network: Arc<Network>,
    session: EngineHold<WorldMember>,
    nodes: Vec<Node>,
    /// What the session's subscriber was told since it was looked at: `P` of a token alive, `D` of
    /// one gone.
    told: Arc<Mutex<String>>,
    read: usize,
    now_ms: u64,
    /// When the session asked for the tokens its members hold ([`is_for_the_held`]).
    asked: Vec<u64>,
}

/// Whether `asked` is a session's ask of its group for the tokens the members hold, on the key every
/// token meets: none of a subscriber's own, which is on its key. `named` is the keys the datagram
/// that bore it declared ahead of it, by their numbers.
fn is_for_the_held(asked: &InterestOwned, named: &[(u64, String)]) -> bool {
    let Some(body) = interest_body(&asked.header_c_or_f) else {
        return false;
    };
    let on_every = body.keyexpr.as_option().is_some_and(|key| {
        let (number, _) = id_and_suffix(&key.body);
        let mut named = named.iter().filter(|(id, _)| *id == u64::from(number));
        named.any(|(_, key)| key == "**")
    });
    asked.c() && body.to() && !body.su() && on_every
}

impl Group {
    /// Of a session that joined, and asked what it asks as it does.
    fn opens() -> Self {
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        let session = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the member joins");
        let mut group = Self {
            turns,
            network,
            session,
            nodes: Vec::new(),
            told: Arc::default(),
            read: 0,
            now_ms: 0,
            asked: Vec::new(),
        };
        group.passes(100);
        group
    }

    /// Declare the session's liveliness subscriber, which asks for the tokens that stand where
    /// `history`.
    fn hears(&self, history: bool) {
        let into = Arc::clone(&self.told);
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            into.lock().unwrap().push(match sample.kind {
                LivelinessSampleKind::Put => 'P',
                LivelinessSampleKind::Delete => 'D',
            });
        });
        self.session
            .declare_entity_on_wire(
                WATCHED,
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(history, sink),
            )
            .expect("the engine has liveliness");
    }

    /// A node that `answers` so joins, its next number `next`. Its place among the nodes.
    fn meets(&mut self, answers: Answers, next: u8) -> usize {
        let at = self.nodes.len();
        let id = FIRST + u8::try_from(at).expect("a node's id");
        self.nodes.push(Node {
            id,
            answers,
            next,
            holds: None,
            up: true,
        });
        self.joins(at);
        at
    }

    fn joins(&self, at: usize) {
        let node = &self.nodes[at];
        if node.up {
            hand_in(&self.network, 1, node.id, &beacon_at(node.id, node.next));
        }
    }

    /// The node at `at` says `declares`, heard by the session while it is up.
    fn says(&mut self, at: usize, declares: DeclareOwned) {
        let node = &mut self.nodes[at];
        let datagram = encode_frame_with_declare(node.next.into(), fx::stamped(declares), true);
        node.next += 1;
        assert!(node.next < 128, "a number of one byte");
        if node.up {
            hand_in(&self.network, 1, node.id, &datagram);
        }
    }

    /// It declares the token `token`.
    fn holds(&mut self, at: usize, token: (u64, &'static str)) {
        self.nodes[at].holds = Some(token);
        self.says(at, alive(token, None));
    }

    /// It takes its token back.
    fn takes_back(&mut self, at: usize) {
        let (id, _) = self.nodes[at].holds.take().expect("it holds one");
        self.says(at, fx::declare_envelope_undecl_token(fx::undecl_token(id)));
    }

    /// Time passes for `ms`, each node up saying its JOINs and answering what it is asked.
    fn passes(&mut self, ms: u64) {
        for _ in 0..ms / STEP_MS {
            if self.now_ms % BEAT_MS == 0 {
                for at in 0..self.nodes.len() {
                    self.joins(at);
                }
            }
            self.turns.for_ms(STEP_MS);
            self.now_ms += STEP_MS;
            let mut asks = Vec::new();
            {
                let sent = self.network.datagrams.lock().unwrap();
                for (from, datagram) in &sent[self.read..] {
                    if *from != 1 {
                        continue;
                    }
                    let mut named = Vec::new();
                    walk_datagram(datagram, |message| match message {
                        Some(NetworkMessage::Declare(said)) => {
                            if let DeclareOwnedVariant::CodecZenohDeclKexpr(key) = &said.body {
                                let (_, text) = id_and_suffix(&key.keyexpr.body);
                                named.push((key.id, text.unwrap_or_default().to_owned()));
                            }
                        }
                        Some(NetworkMessage::Interest(asked)) => {
                            if is_for_the_held(&asked, &named) {
                                self.asked.push(self.now_ms);
                            }
                            asks.extend(Ask::of(&asked));
                        }
                        _ => {}
                    });
                }
                self.read = sent.len();
            }
            for ask in asks {
                for at in 0..self.nodes.len() {
                    self.answers(at, ask);
                }
            }
        }
    }

    fn answers(&mut self, at: usize, ask: Ask) {
        let node = &self.nodes[at];
        let answers = match node.answers {
            Answers::Nothing => false,
            Answers::Known | Answers::Ends => !ask.again,
            Answers::Every => true,
        };
        if !node.up || !answers {
            return;
        }
        let said = node
            .holds
            .filter(|_| ask.tokens && node.answers != Answers::Ends);
        if let Some(token) = said {
            self.says(at, alive(token, ask.named()));
        }
        self.says(at, fx::declare_envelope_decl_final_with_interest(ask.id));
    }

    /// What the subscriber was told since this was asked last.
    fn told(&self) -> String {
        core::mem::take(&mut *self.told.lock().unwrap())
    }

    /// When the group was asked for the tokens its members hold since this was asked last.
    fn asked(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.asked)
    }

    fn closes(self) {
        SessionDrive::close(&*self.session);
    }
}

/// The declaration of `token`, in answer to the Interest `asked`.
fn alive((id, key): (u64, &str), asked: Option<u64>) -> DeclareOwned {
    let said = fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(key)));
    match asked {
        Some(asked) => fx::answering(said, asked),
        None => said,
    }
}

/// What the member did while the session heard nothing of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meanwhile {
    Nothing,
    /// It said something of no token.
    Spoke,
    TookBack,
    /// It began again, and what it said as it did was lost too.
    Anew,
}

/// The node beside the member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    None,
    /// One that said nothing, its number 0 or past it.
    New,
    Late,
    /// One that declared a subscriber.
    Declares,
}

/// A token a member took back where the session did not hear is told there no more as the member is
/// back, and any other is, whichever node stands beside it, whether that one comes back too, and
/// whether the member was lost with the session's link or by its lease. The session heard no other
/// token of the member and lost nothing of it before, so what tells the two apart is its answer as its
/// token stood. The CONTROLs are the member that holds its token on, and the one that began again with
/// it. Turned red by no ask as the first token stands
/// (`MulticastDispatcher::note_token_stands`).
#[test]
fn a_token_taken_back_unheard_is_not_there_again_beside_any_node() {
    use Meanwhile::{Anew, Nothing, Spoke, TookBack};
    let mut wrong = Vec::new();
    for own_link in [true, false] {
        for beside in [Beside::None, Beside::New, Beside::Late, Beside::Declares] {
            for meanwhile in [Nothing, Spoke, TookBack, Anew] {
                for answers in [Answers::Known, Answers::Every] {
                    for back in [true, false] {
                        if beside == Beside::None && !back {
                            continue;
                        }
                        let told = lost_and_back(own_link, beside, meanwhile, answers, back);
                        let right = if meanwhile == TookBack { "PD" } else { "PDP" };
                        if told != right {
                            wrong.push(format!(
                                "{told}, not {right}: link {own_link}, {beside:?}, {meanwhile:?}, {answers:?}, back {back}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// What the session was told of the member's token, from its first word on.
fn lost_and_back(
    own_link: bool,
    beside: Beside,
    meanwhile: Meanwhile,
    answers: Answers,
    back: bool,
) -> String {
    let mut group = Group::opens();
    group.hears(false);
    let member = group.meets(answers, 0);
    group.holds(member, (4, HELD));
    let other = (beside != Beside::None).then(|| {
        let next = if beside == Beside::New { 0 } else { 40 };
        let other = group.meets(Answers::Ends, next);
        if beside == Beside::Declares {
            let subscriber = fx::decl_subscriber(6, 0, Some("demo/b"));
            group.says(other, fx::declare(subscriber));
        }
        other
    });
    group.passes(3_000);
    for node in &mut group.nodes {
        node.up = false;
    }
    if own_link {
        group.network.cut(1);
        group.passes(1_500);
    } else {
        group.passes(LEASE_MS + 1_000);
    }
    match meanwhile {
        Meanwhile::Nothing => {}
        Meanwhile::Spoke => group.nodes[member].next += 1,
        Meanwhile::TookBack => group.takes_back(member),
        Meanwhile::Anew => {
            group.nodes[member].next = 0;
            group.nodes[member].up = true;
            group.joins(member);
            group.passes(STEP_MS);
            group.nodes[member].next += 1;
        }
    }
    group.nodes[member].up = true;
    group.joins(member);
    group.passes(200);
    if let Some(other) = other.filter(|_| back) {
        group.nodes[other].up = true;
    }
    group.passes(3 * LEASE_MS);
    let told = group.told();
    group.closes();
    told
}

/// Nodes that come together, each with a token, are asked about by few asks: one is for all whose
/// token stands by then, the next waits twice as long after it, up to a beat of the lease, and none is
/// made once each was asked for the token it holds. Whether they come at once or one behind another,
/// as the session joins or long after. Turned red by an ask for each node, or by one that waits for
/// none before it (`MulticastDispatcher::takes_ask`).
#[test]
fn nodes_that_come_together_are_asked_about_together() {
    for many in [2, 8, 64] {
        for late in [false, true] {
            for apart_ms in [0, STEP_MS, 10 * STEP_MS] {
                let case = format!("{many} nodes {apart_ms} ms apart, late {late}");
                let mut group = Group::opens();
                group.hears(false);
                if late {
                    // The nodes met within a lease of the first are asked for all they declare.
                    group.meets(Answers::Known, 0);
                    group.passes(LEASE_MS + BEAT_MS);
                }
                group.asked();
                let mut last_ms = 0;
                for _ in 0..many {
                    let node = group.meets(Answers::Known, 0);
                    group.holds(node, (4, HELD));
                    last_ms = group.now_ms;
                    group.passes(apart_ms);
                }
                group.passes(2 * LEASE_MS);
                let asked = group.asked();
                assert!(
                    asked.last().is_some_and(|at| *at >= last_ms),
                    "the last is asked about: {asked:?}, {last_ms}, {case}"
                );
                // The pauses of the ladder: a sixteenth of a beat, and twice as long at each.
                for (nth, pair) in asked.windows(2).enumerate() {
                    let pause_ms = BEAT_MS >> 4_usize.saturating_sub(nth);
                    assert!(
                        pair[1] - pair[0] + STEP_MS >= pause_ms,
                        "{pause_ms}: {asked:?}, {case}"
                    );
                }
                let behind = asked.iter().filter(|at| **at > last_ms + BEAT_MS).count();
                assert!(behind <= 1, "{asked:?}, {last_ms}, {case}");
                assert_eq!(group.told(), "P".repeat(many), "each once, {case}");
                group.closes();
            }
        }
    }
}

/// Past a lease with the first member it met, a session asks about a token as it stands, once in the
/// life of its node: again for no later token, whether the node said the first in answer, ended its
/// answer without it or gave none, and whatever became of it. The token of one that did not say it
/// stands on. The CONTROL is the life the node begins next, whose first token is asked about. Turned
/// red by an ask made again where none answered (`NodeDebt::is_unasked`), or by an answer without a
/// token that ends one never said so (`MulticastDispatcher::told_tokens`).
#[test]
fn a_nodes_first_token_is_asked_about_once_in_its_life() {
    for answers in [
        Answers::Known,
        Answers::Every,
        Answers::Ends,
        Answers::Nothing,
    ] {
        let case = format!("{answers:?}");
        let mut group = Group::opens();
        group.hears(false);
        group.meets(Answers::Known, 0);
        group.passes(LEASE_MS + BEAT_MS);
        let node = group.meets(answers, 0);
        group.passes(2 * BEAT_MS);
        group.asked();
        group.passes(LEASE_MS);
        assert_eq!(group.asked(), [], "CONTROL: it holds none, {case}");
        let from_ms = group.now_ms;
        group.holds(node, (4, HELD));
        group.passes(5 * LEASE_MS);
        let asked = group.asked();
        assert_eq!(asked.len(), 1, "{asked:?}, {case}");
        assert!(asked[0] <= from_ms + BEAT_MS, "{asked:?}, {case}");
        assert_eq!(group.told(), "P", "it stands on, {case}");

        group.takes_back(node);
        group.holds(node, (5, LATER));
        group.passes(2 * LEASE_MS);
        assert_eq!(group.asked(), [], "once, {case}");
        assert_eq!(group.told(), "DP", "{case}");

        group.nodes[node].next = 0;
        group.joins(node);
        group.passes(STEP_MS);
        group.holds(node, (4, HELD));
        group.passes(BEAT_MS);
        assert!(!group.asked().is_empty(), "CONTROL: another life, {case}");
        group.closes();
    }
}

/// A session no subscriber of which hears a token asks about none, and asks about one that stands
/// once as a subscriber comes, whether that one asks for the tokens that stand or for those to come
/// alone. Turned red by an ask nothing hears the answer of (`GroupNotes::note_token_stands`), or by a
/// token never asked about for it (`GroupTx::note_hears_on`,
/// `MulticastDispatcher::note_history_asked`).
#[test]
fn a_token_is_asked_about_once_something_hears_it() {
    for history in [false, true] {
        let mut group = Group::opens();
        group.meets(Answers::Known, 0);
        group.passes(LEASE_MS + BEAT_MS);
        let node = group.meets(Answers::Known, 0);
        group.asked();
        group.holds(node, (4, HELD));
        group.passes(2 * LEASE_MS);
        assert_eq!(group.asked(), [], "nothing hears it, history {history}");
        group.hears(history);
        group.passes(2 * LEASE_MS);
        let asked = group.asked();
        assert_eq!(asked.len(), 1, "{asked:?}, history {history}");
        group.closes();
    }
}
