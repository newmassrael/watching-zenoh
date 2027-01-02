// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session makes of a token its node took back where it was not heard, and that a token asks
//! nothing of the group as its node first says it.

use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::frame_encode::encode_frame_with_declare;
use wz_session_core::interest_build::interest_body;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::policy::{SessionPolicy, TokenEndOnLinkLoss};
use wz_session_core::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant, InterestOwned};
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_session_core_test_support as fx;

use super::group_stack::{joining, profile, Network, Turns, WorldMember, GROUP};
use super::group_wire::{beacon_under, hand_in, numbered, params, saying_life, walk_datagram, Ask};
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

/// How often the nodes of a group speak, and how long each of them and the session is held alive for.
#[derive(Clone, Copy)]
struct Beats {
    lease_ms: u64,
    join_ms: u64,
    /// How often each says a KeepAlive, which names no number.
    alive_ms: Option<u64>,
}

impl Beats {
    const OFTEN: Self = Self {
        lease_ms: LEASE_MS,
        join_ms: BEAT_MS,
        alive_ms: None,
    };
}

/// What a node does with the asks it hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answers {
    /// It answers those zenoh-pico's members answer.
    Known,
    /// And the one for each to say its tokens again ([`Ask::again`]).
    Every,
    /// It answers those too, and its JOINs say its life and how many of its words named no Interest.
    Living,
    /// It ends its answer to those zenoh-pico's members answer, and leaves out of it the tokens it
    /// holds.
    Ends,
    /// It answers none.
    Nothing,
}

/// A node of the group the test plays.
struct Node {
    id: u8,
    answers: Answers,
    /// The next number of its reliable channel.
    next: u8,
    /// How many of its words named no Interest.
    changes: u32,
    /// Its token, and the id it says it by.
    holds: Option<(u64, &'static str)>,
    /// Whether the session and it hear each other.
    up: bool,
}

/// A session of the group and the nodes beside it.
struct Group {
    beats: Beats,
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
        Self::opens_under(SessionPolicy::defaults())
    }

    fn opens_under(policy: SessionPolicy) -> Self {
        Self::opens_at(policy, Beats::OFTEN)
    }

    fn opens_at(policy: SessionPolicy, beats: Beats) -> Self {
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        let terms = wz_capi_port::group::GroupProfile {
            lease_ms: beats.lease_ms,
            ..profile()
        };
        let session = turns
            .open_under(&network, 1, joining(1, GROUP, terms), policy)
            .expect("the member joins");
        let mut group = Self {
            beats,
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
        self.hears_into(history, &self.told);
    }

    /// The same, of one that is told into `told`.
    fn hears_into(&self, history: bool, told: &Arc<Mutex<String>>) {
        let into = Arc::clone(told);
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
            changes: 0,
            holds: None,
            up: true,
        });
        self.joins(at);
        at
    }

    fn joins(&self, at: usize) {
        let node = &self.nodes[at];
        if node.up {
            let terms = wz_session_core::multicast_params::MulticastParams {
                lease_ms: self.beats.lease_ms,
                ..params(node.id)
            };
            let mut join = numbered(beacon_under(&terms), node.next);
            if node.answers == Answers::Living {
                join = saying_life(join, 0x51, node.changes);
            }
            hand_in(&self.network, 1, node.id, &join);
        }
    }

    /// The node at `at` says `declares`, heard by the session while it is up.
    fn says(&mut self, at: usize, declares: DeclareOwned) {
        let node = &mut self.nodes[at];
        node.changes += u32::from(declares.interest_id.as_option().is_none());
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
            if self.now_ms.is_multiple_of(self.beats.join_ms) {
                for at in 0..self.nodes.len() {
                    self.joins(at);
                }
            }
            if (self.beats.alive_ms).is_some_and(|every| self.now_ms.is_multiple_of(every)) {
                for node in self.nodes.iter().filter(|node| node.up) {
                    let said = [wz_session_core::wire_const::T_MID_KEEP_ALIVE];
                    hand_in(&self.network, 1, node.id, &said);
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
            Answers::Known | Answers::Ends => !ask.again,
            Answers::Every | Answers::Living => true,
            Answers::Nothing => false,
        };
        if !node.up || !answers {
            return;
        }
        let said = node
            .holds
            .filter(|_| ask.tokens && node.answers != Answers::Ends);
        if let Some(token) = said {
            self.says(at, alive(token, Some(ask.id)));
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

/// A token stands while its member does and is told gone as the member is past its lease, whichever node
/// stands beside it and whether that one comes back too: the end of the session's own link is no end of
/// it. Taken back where the session did not hear, it is told gone as the member's answer leaves it out,
/// where the member has shown that its answers are whole, and else stands until its life is over. The
/// CONTROLs are the member that holds its token on, and the one that began again with it. Turned red by
/// a lost link that ends what its members declared (`EngineState::read_group_end`), or by an answer that
/// lets go of nothing (`DirectSink::member_lines`).
#[test]
fn a_token_taken_back_unheard_is_told_gone_where_an_answer_says_so() {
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
                        let mut right = String::from(if own_link { "P" } else { "PDP" });
                        if meanwhile == TookBack && answers == Answers::Every {
                            right.push('D');
                        }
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

/// What the end of the session's own link to the group does to the tokens of its nodes is what the policy
/// `token-end-on-link-loss` says. By the default nothing: a node heard again within its lease never went,
/// and one that is not is told gone once, as its own lease is over. `at-once` is zenoh-pico's: each is told
/// gone as the link ends, and alive again as it is heard. The CONTROL is each told alive. Turned red by
/// a policy the group's table does not read (`MulticastConfig::of_group`), by a link's end that tells
/// nothing under `at-once` (`MulticastDispatcher::silent_ms`), or by one lease read for every node.
#[test]
fn a_lost_link_ends_the_tokens_of_its_nodes_as_the_policy_says() {
    /// How far apart the two nodes are heard last: more than a beat.
    const APART_MS: u64 = 3_000;
    /// The session is told of its link's end, and has not joined its group again.
    const SOON_MS: u64 = 100;
    for end in [TokenEndOnLinkLoss::AtLeaseEnd, TokenEndOnLinkLoss::AtOnce] {
        for back in [false, true] {
            let case = format!("{end:?}, back {back}");
            let mut policy = SessionPolicy::defaults();
            policy
                .select_token_end_on_link_loss(end)
                .expect("a build that holds groups admits both values");
            let mut group = Group::opens_under(policy);
            group.hears(false);
            let nodes = [(); 2].map(|()| group.meets(Answers::Every, 0));
            for (node, key) in nodes.into_iter().zip([HELD, LATER]) {
                group.holds(node, (4, key));
            }
            group.passes(APART_MS);
            assert_eq!(group.told(), "PP", "CONTROL: {case}");
            for node in nodes {
                group.nodes[node].up = false;
                if node == nodes[0] {
                    group.passes(APART_MS);
                }
            }
            group.network.cut(1);
            group.passes(SOON_MS);
            let at_once = end == TokenEndOnLinkLoss::AtOnce;
            let with_link = if at_once { "DD" } else { "" };
            assert_eq!(group.told(), with_link, "with the link: {case}");
            if back {
                for node in nodes {
                    group.nodes[node].up = true;
                }
                group.passes(3 * LEASE_MS);
                let again = if at_once { "PP" } else { "" };
                assert_eq!(group.told(), again, "heard again: {case}");
            } else {
                // Of the first, and of the second: heard last within a beat of when it was heard no more.
                let one = if at_once { "" } else { "D" };
                group.passes(LEASE_MS - APART_MS - BEAT_MS - 2 * SOON_MS);
                assert_eq!(group.told(), "", "before either lease: {case}");
                group.passes(BEAT_MS + 2 * SOON_MS);
                assert_eq!(group.told(), one, "with the first's lease: {case}");
                group.passes(APART_MS - BEAT_MS - 2 * SOON_MS);
                assert_eq!(group.told(), "", "before the second's lease: {case}");
                group.passes(3 * LEASE_MS);
                assert_eq!(group.told(), one, "with the second's lease: {case}");
            }
            group.closes();
        }
    }
}

/// A history says of no token that its node may have taken back where the session did not hear, by the
/// mark an ask reads (`docs/group-token-knowledge.md`, rule 11): a subscriber that asks for the tokens
/// that stand hears of one its node confirms since, in answer to that ask too, and of no other, however
/// long after the loss it asks, and whether a subscriber heard the group before it or none did, which has
/// the session ask for no token. A get on the key says the same as it does, but the token of a node that
/// answers with none. One declared before the loss shows is told of the token, and of its end with the
/// subscriber that was there. The CONTROLs are that one and the token that stands on, of a node that says
/// it when asked, or whose JOIN says that it took nothing back.
/// Turned red by a token that is not confirmed read as one that stands (`RowSaid::stands`), or by one that
/// is confirmed by the end of an answer to an ask for no token (`group_member.scxml`, `answer.end`).
#[test]
fn a_history_says_no_token_that_may_have_been_taken_back_unheard() {
    let mut wrong = Vec::new();
    let nodes = [
        Answers::Known,
        Answers::Every,
        Answers::Living,
        Answers::Ends,
    ];
    // How long after the loss the later one asks: before a JOIN shows it, behind that JOIN, and past the
    // asks it has the session make.
    for (answers, watched) in nodes
        .into_iter()
        .flat_map(|node| [(node, true), (node, false)])
    {
        for later_ms in [0, BEAT_MS + 100, 4_000, 17_500] {
            for stands in [true, false] {
                let shown = later_ms > 0;
                let mut group = Group::opens();
                if watched {
                    group.hears(false);
                }
                let node = group.meets(answers, 0);
                group.holds(node, (4, HELD));
                group.passes(3_000);
                assert_eq!(group.told(), if watched { "P" } else { "" }, "CONTROL");
                group.nodes[node].up = false;
                if stands {
                    group.nodes[node].next += 1;
                } else {
                    group.takes_back(node);
                }
                group.nodes[node].up = true;
                // Its next JOIN shows it.
                group.passes(later_ms);
                let later = Arc::default();
                group.hears_into(true, &later);
                #[cfg(all(feature = "query", feature = "queryable", feature = "liveliness-get"))]
                {
                    use wz_session_core::reply_sink::ReplyKind;
                    let of = wz_capi_port::GetOf::tokens(3_000);
                    let heard = super::group_start::get(&group.session, HELD, of);
                    group.passes(4_000);
                    let (replies, over) = &*heard.lock().unwrap();
                    let says = stands && answers != Answers::Ends;
                    // One the loss shows behind is told that a word of its answer may be missing.
                    let alive = |(kind, _): &&(ReplyKind, _)| *kind == ReplyKind::Put;
                    let told = replies.iter().filter(alive).count();
                    let cut = replies.len() - told;
                    if !over || told != usize::from(says) || cut != usize::from(!shown) {
                        wrong.push(format!(
                            "a get: {replies:?}, over {over}: {answers:?}, watched {watched}, {later_ms} ms, stands {stands}"
                        ));
                    }
                }
                group.passes(3 * LEASE_MS);
                group.nodes[node].up = false;
                group.passes(2 * LEASE_MS);
                let told = (group.told(), later.lock().unwrap().clone());
                let confirms = stands && answers != Answers::Ends;
                let right = if shown && !confirms { "" } else { "PD" };
                let first = if watched { "D" } else { "" };
                if (told.0.as_str(), told.1.as_str()) != (first, right) {
                    wrong.push(format!(
                        "{told:?}, not {right}: {answers:?}, watched {watched}, {later_ms} ms, stands {stands}"
                    ));
                }
                group.closes();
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

/// A subscriber that asks for the tokens that stand is told nothing of one its node took back unheard,
/// where a JOIN has shown the loss since: three short leases after the loss, the node heard all the while
/// by KeepAlives that name no number, and a JOIN of it behind the loss 3.5 s before. Nor is a get that
/// asks between the two, and its answer, or the time it ends by, makes the token no surer for the
/// subscriber. So whatever the node answers, and where it answers nothing, and whether a subscriber heard
/// the token before. The CONTROLs are the token that stands on, of a node that says it when asked, and
/// that its node is in the group until the test ends it, as the first subscriber says. Turned red by a
/// token that is not confirmed read as one that stands (`RowSaid::stands`).
#[test]
fn a_history_asked_behind_a_shown_loss_says_no_token_taken_back_in_it() {
    /// A short lease, kept by KeepAlives between JOINs as far apart as zenoh-pico's.
    const BEATS: Beats = Beats {
        lease_ms: 2_000,
        join_ms: 2_500,
        alive_ms: Some(500),
    };
    /// When the get and the subscriber ask, after the loss, which the next JOIN shows within
    /// [`Beats::join_ms`].
    const GET_MS: u64 = 3_500;
    const LATER_MS: u64 = 6_000;
    let mut wrong = Vec::new();
    let nodes = [
        Answers::Known,
        Answers::Every,
        Answers::Living,
        Answers::Ends,
        Answers::Nothing,
    ];
    for answers in nodes {
        for which in 0..8u8 {
            let [watched, gets, stands] = [1, 2, 4].map(|bit| which & bit != 0);
            let case = format!("{answers:?}, watched {watched}, a get {gets}, stands {stands}");
            let mut group = Group::opens_at(SessionPolicy::defaults(), BEATS);
            if watched {
                group.hears(false);
            }
            let node = group.meets(answers, 0);
            group.holds(node, (4, HELD));
            // Lost just behind a JOIN, so the next is as far away as it can be.
            group.passes(2 * BEATS.join_ms + STEP_MS - group.now_ms);
            let lost_ms = group.now_ms;
            assert_eq!(
                group.told(),
                if watched { "P" } else { "" },
                "CONTROL: {case}"
            );
            group.nodes[node].up = false;
            if stands {
                group.nodes[node].next += 1;
            } else {
                group.takes_back(node);
            }
            group.nodes[node].up = true;
            group.passes(GET_MS);
            #[cfg(all(feature = "query", feature = "queryable", feature = "liveliness-get"))]
            if gets {
                use wz_session_core::reply_sink::ReplyKind;
                let of = wz_capi_port::GetOf::tokens(1_000);
                let heard = super::group_start::get(&group.session, HELD, of);
                group.passes(1_500);
                let (replies, over) = &*heard.lock().unwrap();
                let alive = replies.iter().filter(|(kind, _)| *kind == ReplyKind::Put);
                if !over || (!stands && alive.count() != 0) {
                    wrong.push(format!("the get: {replies:?}, over {over}: {case}"));
                }
            }
            group.passes(lost_ms + LATER_MS - group.now_ms);
            let later = Arc::default();
            group.hears_into(true, &later);
            group.passes(4 * BEATS.lease_ms);
            if watched && stands && !group.told().is_empty() {
                wrong.push(format!("CONTROL: told gone with its node there: {case}"));
            }
            group.nodes[node].up = false;
            group.passes(3 * BEATS.lease_ms);
            let told = later.lock().unwrap().clone();
            let says = stands && !matches!(answers, Answers::Ends | Answers::Nothing);
            let right = if says { "PD" } else { "" };
            if told != right {
                wrong.push(format!("{told:?}, not {right:?}: {case}"));
            }
            group.closes();
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The first word a node says, its token, is lost beside one that names its keys by a list and holds
/// none: the next JOIN of the node shows the loss, the group is asked in the form that ends no list
/// node (`docs/group-token-knowledge.md`, row 1, rules 1 and 2), and the token is told alive once by the
/// answer. It is so of a node that answers as zenoh-pico's does and of one that says its own again,
/// whether the subscriber asked for a history or not. The CONTROL is the token of a node that answers with
/// none, as a list node does, which nothing says again. Turned red by an ask that waits for what the
/// other node shows (`MulticastDispatcher::word_unread`), or by a hole that asks for none
/// (`group_member.scxml`, `node.hole`).
#[test]
fn a_first_token_lost_beside_a_node_of_a_list_is_told() {
    /// The number of a key in the list, which the list node declares nowhere.
    const NUMBER: u16 = 40;
    for (answers, told) in [
        (Answers::Known, "P"),
        (Answers::Every, "P"),
        (Answers::Ends, ""),
    ] {
        for (next, declares) in [(0, true), (40, true), (0, false), (40, false)] {
            for history in [false, true] {
                let mut group = Group::opens();
                group.hears(history);
                let list = group.meets(Answers::Ends, next);
                if declares {
                    group.says(list, fx::declare(fx::decl_subscriber(6, NUMBER, None)));
                }
                group.passes(3_000);
                let node = group.meets(answers, 0);
                group.nodes[node].up = false;
                group.holds(node, (4, HELD));
                group.nodes[node].up = true;
                let case = format!("{answers:?}, from {next}, {declares}, history {history}");
                assert_eq!(group.told(), "", "CONTROL: {case}");
                group.passes(2 * BEAT_MS);
                assert_eq!(group.told(), told, "{case}");
                group.passes(3 * LEASE_MS);
                assert_eq!(group.told(), "", "once: {case}");
                group.closes();
            }
        }
    }
}

/// A token is asked about by none as its node says it, whether something hears it or not, nor as another
/// takes its place: a node whose words were all heard is known whole. The CONTROL is a node heard
/// from a later number on, which may hold one said before. Turned red by an ask for a word that was heard
/// (`MulticastDispatcher::word_token`).
#[test]
fn a_token_heard_as_its_node_says_it_is_asked_about_by_none() {
    for hears in [None, Some(false), Some(true)] {
        for (next, asks) in [(0, false), (40, true)] {
            let case = format!("{hears:?}, from {next}");
            let mut group = Group::opens();
            if let Some(history) = hears {
                group.hears(history);
            }
            group.passes(LEASE_MS);
            group.asked();
            let nodes = [(); 3].map(|()| group.meets(Answers::Every, next));
            for node in nodes {
                group.holds(node, (4, HELD));
            }
            group.passes(2 * LEASE_MS);
            let asked = group.asked();
            assert_eq!(
                !asked.is_empty(),
                asks && hears.is_some(),
                "{asked:?}, {case}"
            );
            for node in nodes {
                group.takes_back(node);
                group.holds(node, (5, LATER));
            }
            group.passes(2 * LEASE_MS);
            assert_eq!(group.asked(), [], "of a later one, {case}");
            let told = if hears.is_some() { "PPPDPDPDP" } else { "" };
            assert_eq!(group.told(), told, "{case}");
            group.closes();
        }
    }
}
