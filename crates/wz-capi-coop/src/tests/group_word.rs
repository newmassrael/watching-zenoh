// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Every way a group of one session and two nodes can go, up to [`DEPTH`] events: a node opens its
//! transport at one of three addresses, as the program it was or as one that starts again, declares
//! and takes back tokens, answers what it is asked, has a datagram lost, and leaves without a word;
//! an ask is given the time to be answered in, what the session sends is lost for longer than the lease
//! of a node, or its own link is cut twice in a row.
//! After each event the session was told of each key what it heard the nodes that stand hold, and once
//! all is quiet it owes no ask. A node says the tokens it holds again as it opens its transport, and
//! either says them again to the ask the session makes ahead of the one for the rest where it may have
//! missed one, as wz's do, or reads no such ask, as zenoh-pico's. One of wz's may say too, as it starts
//! again, that the life before is over ([`Kind`]).
//!
//! Two ways after which the session holds and owes the same go on as one (`Group::print`), as do
//! two that differ by which node, which key or which address did it alone.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::declare::remote::NAMELESS;
use wz_session_core::frame_encode::encode_frame_with_declare;
use wz_session_core::group_member::{GroupMemberDueEnum as Due, GroupMemberState as State};
use wz_session_core::interest_build::interest_body;
use wz_session_core::join_decode::read_join;
use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::multicast_dispatch::RowRead;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::transport_profile::owned::DeclareOwnedVariant;
use wz_session_core::wire_id::entity_sender;
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_session_core_test_support as fx;

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::group_wire::{hand_in_from, params, saying_life, walk_datagram, Ask};
use crate::engine::GroupRead;
use crate::EngineHold;

/// How many events a way has. The walk of each is some eight times that of the one before, so one
/// more would take minutes.
const DEPTH: usize = 5;

const NODES: usize = 2;
/// The first byte of the id of the first node.
const FIRST: u8 = 11;
const AT: [&str; 3] = [
    "udp/198.51.100.7:40001",
    "udp/198.51.100.7:40002",
    "udp/198.51.100.7:40003",
];
const KEYS: [&str; 2] = ["demo/alive/a", "demo/alive/b"];
/// The lease every node states, by which the session counts all it waits for of one: so long that no
/// event but those that say so brings a time of it.
const LEASE_MS: u64 = 1_000_000;
/// Past the time an ask has to be answered in, an eighth of the lease of the node it is of.
const WINDOW_MS: u64 = LEASE_MS / 8 + 5;
/// How many of those are past the last ask of a beat and its time, and past a lease.
const WINDOWS_OF_A_BEAT: usize = 10;
/// How long what is lost may be owed once nothing is lost any more. An ask behind a beat that had no
/// answer waits no longer than the asks have gone on without one, and they do so for the events of a way
/// at the most; the beat it was lost in may end ahead of them.
const TOLD_IN_WINDOWS: usize = (DEPTH + 1) * WINDOWS_OF_A_BEAT;
/// How long an event that brings no time takes at the least.
const EVENT_MS: u64 = 1_400;

/// The address and the node of a row of the session's table.
fn at_and_node(row: &RowRead) -> (Option<usize>, Option<usize>) {
    let port = row.src.map(|src| format!(":{}", src.port()));
    let at = port.and_then(|port| AT.iter().position(|at| at.ends_with(&port)));
    let node = row.zid.map(|zid| usize::from(zid.as_slice()[0] - FIRST));
    (at, node)
}

/// A row of the node whose token `id` names. The sender of an entity is the row its machine lies in,
/// whose own address may be another node's by now.
fn row_of(read: &GroupRead, id: u64) -> Option<&RowRead> {
    let its = |row: &&RowRead| row.src.is_some() && row.home + 1 == entity_sender(id) as u16;
    read.rows.iter().find(its)
}

/// Whether the session asks the row's node for what it declares, waits for its answer, or may ask it
/// again once a time is over.
fn waits(row: &RowRead) -> bool {
    row.due != Due::None
}

/// Whether the session cannot say if the row's node stands in the life it knew.
fn doubted(row: &RowRead) -> bool {
    row.is_in(State::Doubt) || row.former
}

/// What the two nodes are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// They answer the ask for the tokens they hold made where one may be lost ([`Ask::again`]).
    Answers,
    /// The same, and one that starts again says so in one datagram with its first JOIN.
    AnswersAndBegins,
    /// They answer that ask nothing, as zenoh-pico's.
    Pico,
    /// They answer it, and their JOINs say the life they are in and how often what they declare
    /// changed in it: one that opens its transport anew as the program it was goes on in its life.
    Named,
    /// The first is such a one, the other one of zenoh-pico's.
    NamedAndPico,
}

impl Kind {
    /// Whether `node` reads the ask made where a token may be lost.
    fn reads(self, node: usize) -> bool {
        match self {
            Kind::Answers | Kind::AnswersAndBegins | Kind::Named => true,
            Kind::Pico => false,
            Kind::NamedAndPico => node == 0,
        }
    }

    /// Whether the JOINs of `node` say its life.
    fn names(self, node: usize) -> bool {
        match self {
            Kind::Answers | Kind::AnswersAndBegins | Kind::Pico => false,
            Kind::Named => true,
            Kind::NamedAndPico => node == 0,
        }
    }
}

/// What happens in the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// A node opens its transport at an address: the program it was, or one that starts again.
    Opens {
        node: usize,
        at: usize,
        again: bool,
    },
    Joins(usize),
    /// Its JOIN of so many reliable messages ago arrives now.
    JoinsLate(usize, u8),
    Answers(usize),
    /// What it was asked did not reach it.
    Ignores(usize),
    Says(usize, usize),
    Unsays(usize, usize),
    /// It leaves without a word.
    Goes(usize),
    /// The next datagram of the node is lost.
    Loses(usize),
    /// Each address no node was heard at for its lease ends, and with it the one of a node that
    /// stands and was not heard.
    Lapse(Option<usize>),
    /// The time an ask has to be answered in goes by.
    Waits,
    /// For longer than a node's lease nothing the session sends reaches one, and each that stands is
    /// heard.
    Mute,
    /// The session's link is cut, and again as soon as it joined the group anew.
    CutTwice,
}

/// An ask a node heard and has not answered, and the key it is on.
#[derive(Clone)]
struct Asked {
    ask: Ask,
    key: Option<String>,
}

#[derive(Clone, Default)]
struct Node {
    at: Option<usize>,
    next: u8,
    /// The next number its JOIN heard last stated.
    stated: u8,
    /// The id and the key of each token it holds.
    tokens: Vec<(u64, usize)>,
    ids: u64,
    knows: bool,
    asked: Vec<Asked>,
    loses: bool,
    /// Whether its address ended while it stood, and nothing of it was heard since.
    unheard: bool,
    /// The ids of the tokens it holds the session heard, and those it heard in this event.
    heard: Vec<u64>,
    fresh: Vec<u64>,
    /// The ids of those it said by a transport it opened anew since, and was not heard to say again:
    /// where it answers nothing, the session hears of it what it would of a node that holds them no
    /// more.
    before: Vec<u64>,
    /// The ids of those the session heard at the one address the node stood at till it ended, in the
    /// transport it goes on with: once it is heard again, they are told there.
    let_go: Vec<u64>,
    /// Whether it opened where it stood, by a JOIN the session did not hear, and none was since: the
    /// session reads each number it says again as one more copy of the datagram that bore it.
    hidden: bool,
    /// Whether the session did not hear all it said of its tokens while it held the node for one that
    /// stands, and heard no answer to an ask for them since.
    untold: bool,
    /// Whether the session heard it answer the group's ask for all tokens with one in this life: it says
    /// those it holds as it is asked so, and the end of its answer ends the rest. An ask on the key of
    /// a subscriber has another form, and shows nothing of this one.
    shows: bool,
    /// The keys of the tokens it took back where the session did not hear, or said in a life this one of
    /// its is not told from, never having shown so: its answer is that of a node that says none as it is
    /// asked, whose tokens stand until its life ends.
    kept: [bool; 2],
    /// The keys it said a token on, in whichever life, since the last was told gone.
    said: [bool; 2],
    /// The number of its life, where its JOINs say one.
    life: u32,
    /// How often what it declares had changed in that life ahead of each of its numbers.
    changes: Vec<u32>,
    /// Whether the session heard no JOIN of that life.
    unjoined: bool,
    /// Whether that JOIN found the life before held, whose words may come behind it: one that is not the
    /// next of this life then waits for a JOIN of its, and so does each behind it.
    behind: bool,
    adrift: bool,
    /// The keys of the tokens the session heard it say since its last JOIN heard.
    since: Vec<usize>,
}

impl Node {
    /// How often what it declares changed in its life by now, and by so many numbers ago.
    fn changes_by(&self, ago: u8) -> u32 {
        let at = usize::from(self.next - ago);
        self.changes.get(at).copied().unwrap_or(0)
    }
}

struct Group {
    turns: Turns,
    network: Arc<Network>,
    session: EngineHold<WorldMember>,
    told: Arc<Mutex<Vec<(bool, String)>>>,
    nodes: [Node; NODES],
    /// Whose row each address is the last word of, as the session was told it.
    whose: [Option<usize>; 3],
    /// Whose each address was that ended, or was cut off with the session's link, and the next number it
    /// waited for there: where that node was met last, a frame that goes on is read as one that stands.
    fell: [Option<(usize, u64)>; 3],
    /// The address each node was met at last.
    met: [Option<usize>; NODES],
    /// For how many times of [`WINDOW_MS`] nothing was heard from each address.
    silent: [usize; 3],
    kind: Kind,
    read: usize,
    seen: usize,
    /// How many times each key may still be told alive.
    puts: [usize; 2],
    alive: [bool; 2],
    now_ms: u64,
    /// Since when a token on each key is held of a node under no name it gave.
    unnamed: [Option<u64>; 2],
    trace: Vec<String>,
    verbose: bool,
}

impl Group {
    fn opens(kind: Kind) -> Self {
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP).over_fresh_pages();
        config.groups[0].profile.join_interval_ms = 60_000_000;
        config.groups[0].profile.lease_ms = LEASE_MS;
        let session = turns.open(&network, 1, config).expect("the member joins");
        let told: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
        let into = Arc::clone(&told);
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            let alive = sample.kind == LivelinessSampleKind::Put;
            into.lock()
                .unwrap()
                .push((alive, sample.keyexpr.to_owned()));
        });
        session
            .declare_entity_on_wire(
                "demo/alive/**",
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(true, sink),
            )
            .expect("the engine has liveliness");
        turns.for_ms(10);
        Self {
            turns,
            network,
            session,
            told,
            nodes: Default::default(),
            whose: [None; 3],
            fell: [None; 3],
            met: [None; NODES],
            silent: [0; 3],
            kind,
            read: 0,
            seen: 0,
            puts: [0; 2],
            alive: [false; 2],
            now_ms: 0,
            unnamed: [None; 2],
            trace: Vec::new(),
            verbose: false,
        }
    }

    fn sends(&mut self, node: usize, datagram: &[u8]) {
        let at = self.nodes[node].at.expect("it stands");
        if core::mem::take(&mut self.nodes[node].loses) {
            self.trace.push("    lost".to_owned());
            return;
        }
        if self.goes_on(node, at) {
            self.stands_at(node, at);
        }
        self.is_heard_at(node, at);
        hand_in_from(&self.network, 1, AT[at], datagram);
        self.turns.for_ms(5);
    }

    /// Whether a frame of `node` from `at`, where it stands no more for the session, brings it back.
    fn goes_on(&self, node: usize, at: usize) -> bool {
        self.fell[at].is_some_and(|(fell, _)| fell == node) && self.met[node] == Some(at)
    }

    /// The session meets `node` at `at`.
    fn stands_at(&mut self, node: usize, at: usize) {
        self.whose[at] = Some(node);
        self.fell[at] = None;
        self.met[node] = Some(at);
        self.nodes[node].unheard = false;
        self.nodes[node].hidden = false;
    }

    /// Whose numbers the session holds at `at`.
    fn owner(&self, at: usize) -> Option<usize> {
        self.whose[at].or(self.fell[at].map(|(node, _)| node))
    }

    /// Whether the lease of what was heard last at `at` is over.
    fn is_over(&self, at: usize) -> bool {
        self.silent[at] as u64 * WINDOW_MS >= LEASE_MS
    }

    /// A datagram of `node` comes from its address `at`.
    fn is_heard_at(&mut self, node: usize, at: usize) {
        if self.whose[at] == Some(node) {
            self.silent[at] = 0;
        }
    }

    /// So many times an ask has to be answered in go by, each node that stands heard at the end of each
    /// but `deaf`: a node says its JOIN again four times a lease.
    fn windows_go_by(&mut self, windows: usize, deaf: Option<usize>) {
        for window in 0..windows {
            self.a_window_goes_by(deaf, window % 2 == 1);
        }
    }

    /// One goes by, a node saying its JOIN at the end of it where `joins`, and else that it stands. An
    /// address no node was heard at for its lease ends.
    fn a_window_goes_by(&mut self, deaf: Option<usize>, joins: bool) {
        let next = [0, 1, 2].map(|at| self.waits_for(at));
        self.turns.passes(WINDOW_MS);
        self.now_ms += WINDOW_MS;
        self.silent = self.silent.map(|windows| windows + 1);
        for node in (0..NODES).filter(|node| deaf != Some(*node)) {
            match self.nodes[node].at {
                Some(_) if joins => {
                    self.nodes[node].knows = true;
                    self.joins(node, 0, false);
                }
                Some(at) => {
                    self.is_heard_at(node, at);
                    hand_in_from(&self.network, 1, AT[at], &[0x04]);
                }
                None => {}
            }
        }
        self.turns.for_ms(10);
        for (at, next) in next.into_iter().enumerate() {
            if self.is_over(at) {
                self.falls(at, next);
            }
        }
    }

    /// The node at `at` stands there no more for the session, which waited for the number `next`.
    fn falls(&mut self, at: usize, next: u64) {
        if let Some(node) = self.whose[at].take() {
            self.fell[at] = Some((node, next));
        }
    }

    /// The JOIN of `node` of so many reliable messages ago, one that begins a life behind the word that
    /// the one before is over.
    fn joins(&mut self, node: usize, ago: u8, begins: bool) {
        let mut stated = params(FIRST + node as u8);
        stated.lease_ms = LEASE_MS;
        let conduits = wz_session_core::sn::MulticastTxConduits::new(
            wz_session_core::sn::mask_from_res(stated.seq_num_res),
        );
        let mut join = wz_session_core::multicast_join::encode_join(&stated, &conduits);
        let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
        let end = join.len() - if join.ends_with(&level) { 2 } else { 0 };
        join[end - 2..end].fill(self.nodes[node].next - ago);
        self.nodes[node].stated = self.nodes[node].next - ago;
        let mut begun = false;
        if self.kind.names(node) {
            let of = &mut self.nodes[node];
            begun = of.unjoined;
            join = saying_life(join, of.life, of.changes_by(ago));
            if !of.loses && core::mem::take(&mut of.unjoined) {
                // What it said in this life ahead of its first JOIN went to the one before.
                of.before = of.heard.clone();
                of.let_go.clear();
            }
        }
        if !self.nodes[node].loses {
            // What a node said before it was met is kept, and read behind the JOIN it is met by.
            let rows = self.session.group_read().rows;
            let met = rows.iter().any(|row| at_and_node(row).1 == Some(node));
            let of = &mut self.nodes[node];
            of.adrift = false;
            of.behind = met && (of.behind || begun);
            of.since.clear();
            if !met {
                of.since.extend(of.tokens.iter().map(|token| token.1));
            }
            self.stands_at(node, self.nodes[node].at.expect("it stands"));
        }
        if begins {
            let expired = wz_session_core::close_reason::CloseReason::Expired as u8;
            let ended = wz_session_core::handshake_encode::encode_close(expired, false);
            join.splice(0..0, ended);
        }
        self.sends(node, &join);
    }

    fn says(&mut self, node: usize, id: u64, key: usize, asked: Option<Ask>) {
        self.nodes[node].said[key] |= !self.nodes[node].loses;
        if self.is_heard(node) {
            self.nodes[node].fresh.push(id);
            self.nodes[node].since.push(key);
            self.nodes[node].before.retain(|said| *said != id);
        } else if asked.is_none() {
            self.misses(node);
        }
        let changes = u32::from(asked.is_none());
        self.declares(node, token(id, key, asked.map(|ask| ask.id)), changes);
    }

    /// Whether what `node` says next reaches the session from an address it knows it by.
    fn reaches(&self, node: usize) -> bool {
        let at = self.nodes[node].at.expect("it stands");
        !self.nodes[node].loses && (self.whose[at] == Some(node) || self.goes_on(node, at))
    }

    /// Whether the session reads what `node` says next.
    fn is_heard(&self, node: usize) -> bool {
        let at = self.nodes[node].at.expect("it stands");
        // Where a node that names its life was not met last, a word may be of either life.
        let met = !self.kind.names(node) || self.met[node] == Some(at);
        self.reaches(node)
            && met
            && !self.goes_adrift(node)
            && u64::from(self.nodes[node].next) >= self.waits_for(at)
    }

    /// Whether what `node` says next waits for a JOIN of its.
    fn goes_adrift(&self, node: usize) -> bool {
        let of = &self.nodes[node];
        let next = self.waits_for(of.at.expect("it stands"));
        of.behind && (of.adrift || u64::from(of.next) != next)
    }

    /// The session does not hear what `node` says of a token now: it asks for them again, which one of
    /// zenoh-pico's reads nothing of, and what a loss told gone is not told there again.
    fn misses(&mut self, node: usize) {
        let (reads, names) = (self.kind.reads(node), self.kind.names(node));
        let node = &mut self.nodes[node];
        // Of one that says how often it changed the session knows that it missed a change.
        node.untold |= !names && (!reads || !node.unheard);
        node.let_go.clear();
    }

    fn declares(
        &mut self,
        node: usize,
        said: wz_session_core::transport_profile::owned::DeclareOwned,
        changes: u32,
    ) {
        self.nodes[node].adrift |= self.reaches(node) && self.goes_adrift(node);
        let sn = u64::from(self.nodes[node].next);
        let changed = self.nodes[node].changes_by(0) + changes;
        self.nodes[node].next += 1;
        self.nodes[node].changes.push(changed);
        assert!(self.nodes[node].next < 128, "a number of one byte");
        let frame = encode_frame_with_declare(sn, fx::stamped(said), true);
        self.sends(node, &frame);
    }

    /// The next number of the reliable channel the session waits for from the address `at`.
    fn waits_for(&self, at: usize) -> u64 {
        if let Some((_, next)) = self.fell[at] {
            return next;
        }
        let rows = self.session.group_read().rows;
        let of = rows.iter().find(|row| at_and_node(row).0 == Some(at));
        of.and_then(|row| row.next).unwrap_or(0)
    }

    /// Whether a JOIN of `node` lost as it opens at `at` leaves the session with the numbers it said
    /// there before.
    fn opens_hidden(&self, node: usize, at: usize, again: bool) -> bool {
        (again || !self.kind.names(node))
            && self.nodes[node].loses
            && self.owner(at) == Some(node)
            && self.waits_for(at) != 0
    }

    /// Whether `does` can happen now.
    fn can(&self, does: Does) -> bool {
        let up = |node: usize| self.nodes[node].at.is_some();
        match does {
            Does::Opens { node, at, again } => {
                self.nodes.iter().all(|other| other.at != Some(at) || other.at == self.nodes[node].at)
                    && (again || self.nodes[node].next != 0 || !self.nodes[node].tokens.is_empty())
                    // The JOIN of a node lost at another's address: what it says after is heard of
                    // that one, which nothing on the wire tells apart.
                    && !(self.nodes[node].loses && self.owner(at).is_some_and(|whose| whose != node))
                    && !(!again && !self.nodes[node].tokens.is_empty()
                        && self.opens_hidden(node, at, again))
                    // The first of the addresses that nothing tells apart.
                    && (self.owner(at).is_some()
                        || (0..at).all(|before| self.owner(before).is_some()))
            }
            Does::Joins(node) => up(node),
            Does::JoinsLate(node, ago) => {
                let node = &self.nodes[node];
                node.at.is_some() && !node.loses && node.next >= node.stated + ago
            }
            Does::Loses(node) => !self.nodes[node].loses,
            Does::Goes(node) => up(node),
            Does::Says(node, _) | Does::Unsays(node, _) | Does::Answers(node)
                if self.nodes[node].hidden =>
            {
                false
            }
            Does::Answers(node) => up(node) && !self.nodes[node].asked.is_empty(),
            Does::Ignores(node) => up(node) && !self.nodes[node].asked.is_empty(),
            Does::Says(node, key) => up(node) && self.nodes[node].tokens.iter().all(|t| t.1 != key),
            Does::Unsays(node, key) => {
                up(node) && self.nodes[node].tokens.iter().any(|t| t.1 == key)
            }
            Does::Waits | Does::Mute => self.owes(),
            Does::CutTwice => self.whose.iter().any(Option::is_some),
            Does::Lapse(None) => (0..3).filter(|at| !self.is_over(*at)).any(|at| {
                self.owner(at)
                    .is_some_and(|whose| self.nodes[whose].at != Some(at))
            }),
            Does::Lapse(Some(node)) => self.nodes[node]
                .at
                .is_some_and(|at| self.whose[at] == Some(node)),
        }
    }

    fn does(&mut self, does: Does) -> Result<(), String> {
        self.trace.push(format!("{does:?}"));
        self.turns.passes(1_300);
        self.now_ms += EVENT_MS;
        let mut own = [0; 2];
        match does {
            Does::Opens { node, at, again } => {
                let hidden = self.opens_hidden(node, at, again);
                let names = self.kind.names(node);
                let goes_on = names && !again;
                let begins = again && self.kind == Kind::AnswersAndBegins;
                let ends = (begins || again && names) && !self.nodes[node].loses;
                // It states the number the session waits for from there: nothing says of it that the
                // life it had is over.
                let alike = !ends && self.owner(at) == Some(node) && self.waits_for(at) == 0;
                let reads = self.kind.reads(node);
                let opened = &mut self.nodes[node];
                opened.shows &= alike;
                opened.kept = opened.kept.map(|kept| kept && alike);
                if again && alike && !reads && !opened.shows {
                    opened.kept = opened.said;
                }
                opened.hidden = hidden;
                opened.at = Some(at);
                opened.knows = false;
                opened.asked.clear();
                if !goes_on {
                    opened.next = 0;
                    opened.changes = vec![0];
                }
                if names && (again || opened.life == 0) {
                    opened.life += 1;
                    opened.unjoined = true;
                }
                if again {
                    opened.tokens.clear();
                    opened.heard.clear();
                    opened.ids = 0;
                }
                if !goes_on {
                    opened.before = opened.heard.clone();
                    opened.let_go.clear();
                }
                opened.untold = false;
                let since = self.nodes[node].since.clone();
                self.joins(node, 0, begins);
                if ends {
                    self.has_ended(node, if names { &since } else { &[] })?;
                }
                for (id, key) in self.nodes[node].tokens.clone() {
                    self.says(node, id, key, None);
                }
            }
            Does::Joins(node) => {
                // The session's own beacon came meanwhile.
                self.nodes[node].knows = true;
                self.joins(node, 0, false);
            }
            Does::JoinsLate(node, ago) => {
                self.nodes[node].knows = true;
                let at = self.nodes[node].at.expect("it stands");
                let rows = self.session.group_read().rows;
                let row = rows.iter().find(|row| at_and_node(row).0 == Some(at));
                let stated = row.map_or(0, |row| row.stated);
                let names = self.kind.names(node);
                let late = &mut self.nodes[node];
                if names {
                    // It says the life that is held, whatever number it states.
                } else if late.unheard {
                    // It states less than the node was heard to send, as another life of it does.
                    late.let_go.clear();
                } else if u64::from(late.next - ago) < stated {
                    // Behind one sent after it: what another life said is over, and the node stands.
                    late.before = late.heard.clone();
                    late.untold = true;
                }
                self.joins(node, ago, false);
            }
            Does::Answers(node) => self.answers(node),
            Does::Ignores(node) => self.nodes[node].asked.clear(),
            Does::Says(node, key) => {
                self.nodes[node].ids += 1;
                let id = self.nodes[node].ids;
                self.nodes[node].tokens.push((id, key));
                self.puts[key] += 1;
                self.says(node, id, key, None);
            }
            Does::Unsays(node, key) => {
                let at = self.nodes[node]
                    .tokens
                    .iter()
                    .position(|t| t.1 == key)
                    .unwrap();
                let (id, _) = self.nodes[node].tokens.remove(at);
                own[key] = 1;
                if !self.is_heard(node) {
                    self.misses(node);
                    let reads = self.kind.reads(node);
                    let node = &mut self.nodes[node];
                    node.kept[key] = !reads && !node.shows;
                }
                self.declares(
                    node,
                    fx::declare_envelope_undecl_token(fx::undecl_token(id)),
                    1,
                );
            }
            Does::Goes(node) => self.nodes[node].at = None,
            Does::Loses(node) => self.nodes[node].loses = true,
            Does::Waits => self.windows_go_by(1, None),
            Does::Mute => {
                self.windows_go_by(WINDOWS_OF_A_BEAT, None);
                self.read = self.network.datagrams.lock().unwrap().len();
            }
            Does::CutTwice => {
                for at in 0..3 {
                    self.falls(at, self.waits_for(at));
                }
                for _ in 0..2 {
                    let joined = self.network.joins_of(1);
                    self.network.cut(1);
                    let mut waits = 0..1_000;
                    while self.network.joins_of(1) == joined {
                        assert!(waits.next().is_some(), "it joins again");
                        self.turns.passes(50);
                        self.turns.for_ms(10);
                        self.now_ms += 60;
                    }
                }
                for node in &mut self.nodes {
                    node.unheard = node.at.is_some();
                    node.hidden = false;
                    node.heard.clear();
                    node.before.clear();
                    node.let_go.clear();
                    node.shows = false;
                }
            }
            Does::Lapse(deaf) => {
                if let Some(node) = deaf {
                    let stood = self.whose.iter().filter(|whose| **whose == Some(node));
                    // A life that was taken for over ends with the lease, and is not gone on with.
                    let goes_on = stood.count() == 1 && !self.is_doubted(node);
                    let node = &mut self.nodes[node];
                    let named = node.heard.iter().filter(|id| !node.before.contains(id));
                    let named: Vec<u64> = named.copied().collect();
                    node.let_go.extend(named);
                    if !goes_on {
                        node.let_go.clear();
                    }
                }
                self.windows_go_by(WINDOWS_OF_A_BEAT, deaf);
                if let Some(node) = deaf {
                    self.nodes[node].unheard = true;
                    self.nodes[node].heard.clear();
                }
            }
        }
        self.turns.for_ms(10);
        self.turns.passes(110);
        self.turns.for_ms(10);
        if self.verbose {
            let sent = self.network.datagrams.lock().unwrap()[self.read..].to_vec();
            for (_, datagram) in &sent {
                walk_datagram(datagram, |message| {
                    if let Some(NetworkMessage::Interest(interest)) = message {
                        let tokens = interest_body(&interest.header_c_or_f).map(|body| body.to());
                        self.trace
                            .push(format!("    asks {} {tokens:?}", interest.interest_id));
                    }
                });
            }
            let GroupRead { rows, tokens, .. } = self.session.group_read();
            for row in rows.iter().filter(|row| row.zid.is_some()) {
                self.trace.push(format!("    {row:?}"));
            }
            for held in &tokens {
                let (row, id) = (entity_sender(held.id), held.id as u32);
                self.trace.push(format!(
                    "    token {row}:{id} {} holds {} unheard {}",
                    held.key, held.holds, held.unheard
                ));
            }
        }
        self.hears();
        // A node of no address the session knows is met as one never heard.
        let rows = self.session.group_read().rows;
        for (at, node) in self.nodes.iter_mut().enumerate() {
            if rows
                .iter()
                .all(|row| at_and_node(row).1 != Some(at) || row.is_in(State::None))
            {
                node.heard.clear();
            }
        }
        self.judges(own)?;
        for node in &mut self.nodes {
            let fresh = core::mem::take(&mut node.fresh);
            node.heard.extend(fresh);
        }
        for (at, node) in self.nodes.iter().enumerate() {
            let stands = node.at.is_some_and(|here| self.whose[here] == Some(at));
            let named = |id: &u64| node.heard.contains(id) && !node.before.contains(id);
            let untold = |t: &&(u64, usize)| named(&t.0) && !self.alive[t.1];
            if stands && !node.unheard && node.tokens.iter().any(|t| untold(&t)) {
                return Err("heard and not told".to_owned());
            }
            let gone = |t: &(u64, usize)| node.let_go.contains(&t.0) && !self.alive[t.1];
            if stands && !node.unheard && node.tokens.iter().any(gone) {
                return Err("told gone for a lease of a node that goes on".to_owned());
            }
        }
        let read = self.session.group_read();
        let mut unnamed = [None; 2];
        for held in read.tokens.iter().filter(|held| held.holds) {
            if u64::from(held.id as u32) < NAMELESS {
                continue;
            }
            let Some(row) = row_of(&read, held.id) else {
                return Err("held of a node that has no address".to_owned());
            };
            if !waits(row) && !doubted(row) {
                return Err("held of a node under no name it gave and not asked for".to_owned());
            }
            let key = KEYS.iter().position(|key| *key == held.key).unwrap();
            let since = self.unnamed[key].unwrap_or(self.now_ms);
            // No lease ends a life that is named: its node is asked on, further apart each beat.
            let names = at_and_node(row).1.is_some_and(|node| self.kind.names(node));
            let most_ms = if names {
                TOLD_IN_WINDOWS as u64 * WINDOW_MS
            } else {
                2 * LEASE_MS
            };
            if self.now_ms - since > most_ms && !doubted(row) {
                return Err("held under no name past the time to answer".to_owned());
            }
            unnamed[key] = Some(since);
        }
        self.unnamed = unnamed;
        Ok(())
    }

    /// The session holds nothing of the life of `node` that is said to be over, but for the tokens
    /// on the keys `since`, which it heard behind the last JOIN of that life: they may be of the one that begins, and
    /// the node is asked for them.
    fn has_ended(&self, node: usize, since: &[usize]) -> Result<(), String> {
        let read = self.session.group_read();
        let of = |id| row_of(&read, id).and_then(|row| at_and_node(row).1);
        let its = |id| of(id) == Some(node);
        let asked = |held: &crate::engine::TokenRead| {
            let asks = row_of(&read, held.id).is_some_and(waits);
            held.unheard && asks && since.iter().any(|key| KEYS[*key] == held.key)
        };
        let mut held = read.tokens.iter().filter(|held| held.holds && its(held.id));
        if held.any(|held| !asked(held)) {
            return Err("held of a life that is said to be over".to_owned());
        }
        Ok(())
    }

    /// Have each node take what the session sent since.
    fn hears(&mut self) {
        let kind = self.kind;
        let datagrams = self.network.datagrams.lock().unwrap();
        for (_, datagram) in &datagrams[self.read..] {
            // A key an ask names by a number is declared ahead of it, where it is asked.
            let mut numbers = Vec::new();
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Declare(declare)) = message {
                    if let DeclareOwnedVariant::CodecZenohDeclKexpr(key) = &declare.body {
                        let (_, text) = id_and_suffix(&key.keyexpr.body);
                        numbers.push((key.id, text.unwrap_or_default().to_owned()));
                    }
                }
            });
            for (nth, node) in self.nodes.iter_mut().enumerate() {
                if node.at.is_none() {
                    continue;
                }
                let reads = kind.reads(nth);
                node.knows |= read_join(datagram).is_some();
                if !node.knows {
                    continue;
                }
                walk_datagram(datagram, |message| {
                    let Some(NetworkMessage::Interest(interest)) = message else {
                        return;
                    };
                    let ask = Ask::of(&interest).filter(|ask| reads || !ask.again);
                    let Some((ask, body)) = ask.zip(interest_body(&interest.header_c_or_f)) else {
                        return;
                    };
                    let key = body.keyexpr.as_option().map(|key| {
                        let (number, suffix) = id_and_suffix(&key.body);
                        let named = numbers.iter().find(|(id, _)| *id == u64::from(number));
                        let named = named.map_or("", |(_, text)| text);
                        [named, suffix.unwrap_or_default()].concat()
                    });
                    node.asked.push(Asked { ask, key });
                });
            }
        }
        self.read = datagrams.len();
    }

    fn answers(&mut self, node: usize) {
        for Asked { ask, key: on } in core::mem::take(&mut self.nodes[node].asked) {
            let every = on.as_ref().is_none_or(|on| on == "**");
            if ask.tokens && every && self.is_heard(node) {
                self.nodes[node].untold = false;
            }
            for (id, key) in self.nodes[node].tokens.clone() {
                let meets = |asked: &String| keyexpr_intersects(asked, KEYS[key]);
                if ask.tokens && on.as_ref().is_none_or(meets) {
                    if every && self.is_heard(node) {
                        self.nodes[node].shows = true;
                        self.nodes[node].kept = [false; 2];
                    }
                    self.says(node, id, key, Some(ask));
                }
            }
            self.declares(
                node,
                fx::declare_envelope_decl_final_with_interest(ask.id),
                0,
            );
        }
    }

    /// How many tokens the session holds on the key.
    fn rows_of(&self, key: usize) -> usize {
        let tokens = self.session.group_read().tokens;
        let holds = tokens.iter().filter(|held| held.holds);
        holds.filter(|held| held.key == KEYS[key]).count()
    }

    /// Whether each thing told since is one the contract has.
    fn judges(&mut self, mut own: [usize; 2]) -> Result<(), String> {
        let told = self.told.lock().unwrap()[self.seen..].to_vec();
        self.seen += told.len();
        for (alive, key) in told {
            self.trace.push(format!("    told {key} {alive}"));
            let key = KEYS.iter().position(|held| *held == key).unwrap();
            self.alive[key] = alive;
            if alive {
                if self.puts[key] == 0 && self.rows_of(key) < 2 {
                    return Err("alive again and not gone between".to_owned());
                }
                self.puts[key] = self.puts[key].saturating_sub(1);
            } else {
                self.puts[key] += 1;
                if self.rows_of(key) == 0 {
                    self.nodes
                        .iter_mut()
                        .for_each(|node| node.said[key] = false);
                }
                let holds = |node: &Node| {
                    node.at.is_some() && !node.unheard && node.tokens.iter().any(|t| t.1 == key)
                };
                let heard = |at: usize| {
                    let node = &self.nodes[at];
                    let ends = |id: &u64| node.before.contains(id);
                    let heard =
                        |t: &(u64, usize)| t.1 == key && node.heard.contains(&t.0) && !ends(&t.0);
                    node.at.is_some_and(|here| self.whose[here] == Some(at))
                        && holds(node)
                        && node.tokens.iter().any(heard)
                };
                if own[key] != 0 {
                    // A token its node takes back is told gone whoever else says its key.
                    own[key] -= 1;
                    self.alive[key] = self.rows_of(key) != 0;
                } else if (0..NODES).any(heard) {
                    return Err("gone while a node that stands holds it".to_owned());
                } else {
                    // Of a node whose address ended: what it says from here on is news.
                    for node in &mut self.nodes {
                        let tokens = &node.tokens;
                        node.heard.retain(|id| !tokens.contains(&(*id, key)));
                    }
                }
            }
        }
        Ok(())
    }

    /// All that is lost is over: every node that stands says JOINs and answers, then the addresses
    /// none stands at end.
    fn settles(&mut self) -> Result<(), String> {
        for node in &mut self.nodes {
            node.loses = false;
        }
        for lapse in [false, true] {
            if lapse && self.can(Does::Lapse(None)) {
                self.does(Does::Lapse(None))?;
            }
            for waited in 0..=TOLD_IN_WINDOWS {
                for node in 0..NODES {
                    for does in [Does::Joins(node), Does::Answers(node)] {
                        if self.can(does) {
                            self.does(does)?;
                        }
                    }
                }
                if !self.owes() {
                    break;
                }
                if waited == TOLD_IN_WINDOWS && self.owes_one_that_stands() {
                    return Err("asked too late".to_owned());
                }
                self.does(Does::Waits)?;
            }
        }
        for key in 0..2 {
            let held = self
                .nodes
                .iter()
                .any(|n| n.at.is_some() && n.tokens.iter().any(|t| t.1 == key));
            let excused = |at: usize| {
                let node = &self.nodes[at];
                let holds = node.tokens.iter().any(|t| t.1 == key);
                node.at.is_some() && (node.untold || self.is_doubted(at)) && (holds || !held)
            };
            let kept = |node: &Node| node.at.is_some() && node.kept[key];
            let excused = (0..NODES).any(excused) || !held && self.nodes.iter().any(kept);
            if held != self.alive[key] && !excused {
                let what = if held { "unknown" } else { "still alive" };
                return Err(format!("{what} at rest"));
            }
        }
        if self.owes() {
            return Err("owed at rest".to_owned());
        }
        Ok(())
    }

    /// Whether the session cannot say if `node` stands in the life it knew: what that life said is then
    /// held until the node says otherwise.
    fn is_doubted(&self, node: usize) -> bool {
        let rows = self.session.group_read().rows;
        rows.iter()
            .any(|row| at_and_node(row).1 == Some(node) && doubted(row))
    }

    /// Whether the session still waits for what a node that stands declared.
    fn owes(&self) -> bool {
        self.session.group_read().rows.iter().any(waits)
    }

    /// [`Self::owes`] of a node at the address it stands at.
    fn owes_one_that_stands(&self) -> bool {
        self.session.group_read().rows.iter().any(|row| {
            let (at, node) = at_and_node(row);
            waits(row) && at.is_some() && node.is_some_and(|node| self.nodes[node].at == at)
        })
    }

    /// What tells this group from another, for all that comes after.
    fn print(&self) -> u64 {
        let read = self.session.group_read();
        let mut least = u64::MAX;
        // Two of a kind are told apart by nothing else.
        let apart = self.kind == Kind::NamedAndPico;
        for nodes in [[0, 1], [1, 0]].into_iter().take(if apart { 1 } else { 2 }) {
            for keys in [[0, 1], [1, 0]] {
                for at in [
                    [0, 1, 2],
                    [0, 2, 1],
                    [1, 0, 2],
                    [1, 2, 0],
                    [2, 0, 1],
                    [2, 1, 0],
                ] {
                    least = least.min(self.print_as(&read, nodes, keys, at));
                }
            }
        }
        least
    }

    /// [`Self::print`] with the nodes, the keys and the addresses named by these in their stead.
    fn print_as(
        &self,
        read: &GroupRead,
        nodes: [usize; 2],
        keys: [usize; 2],
        ats: [usize; 3],
    ) -> u64 {
        let mut into = std::collections::hash_map::DefaultHasher::new();
        let mut said: Vec<_> = read
            .rows
            .iter()
            // One of no address holds no node: how many there are is the table's own affair, which makes
            // them ahead or as a node takes one.
            .filter(|row| row.src.is_some())
            .map(|row| {
                let (at, whose) = at_and_node(row);
                let node = whose.map(|node| &self.nodes[node]);
                let current = node.filter(|node| at.is_some() && node.at == at);
                let next = row.next.unwrap_or(0);
                // The numbers count for how far they are from the node's own alone.
                let ahead = match current {
                    Some(node) => (
                        u64::from(node.next).wrapping_sub(next),
                        u64::from(node.next).wrapping_sub(row.stated),
                    ),
                    None => (next.min(1), row.stated.min(1)),
                };
                // What is held of its life counts for whether it is the one it is in.
                let life = node.map(|node| {
                    let (number, changes, last) = row.life;
                    let missed = node.changes_by(0).wrapping_sub(changes);
                    (
                        number != 0,
                        number == node.life,
                        missed,
                        last != 0,
                        last == node.life,
                    )
                });
                let ahead = (ahead, life);
                let whose = whose.map(|node| nodes[node]);
                let debt = (row.states, row.due as u8, row.asks, row.former, row.last);
                (at.map(|at| ats[at]), whose, debt, ahead)
            })
            .collect();
        said.sort_unstable();
        let mut held: Vec<_> = read
            .tokens
            .iter()
            .map(|token| {
                let whose = row_of(read, token.id).and_then(|row| at_and_node(row).1);
                let key = KEYS.iter().position(|key| *key == token.key).unwrap();
                let whose = whose.map(|node| nodes[node]);
                (
                    whose,
                    token.id as u32,
                    keys[key],
                    token.holds,
                    token.unheard,
                )
            })
            .collect();
        held.sort_unstable();
        (said, held, read.asked).hash(&mut into);
        let mut whose = [(None, None, 0); 3];
        for (at, node) in self.whose.iter().enumerate() {
            // The session goes on from the numbers it held there.
            let fell = self.fell[at].map(|(node, next)| {
                let ahead = u64::from(self.nodes[node].next).wrapping_sub(next);
                (nodes[node], self.met[node] == Some(at), ahead)
            });
            whose[ats[at]] = (node.map(|node| nodes[node]), fell, self.silent[at]);
        }
        let mut told = [(0, false, None); 2];
        for key in 0..2 {
            let unnamed = self.unnamed[key].map(|since| (self.now_ms - since) / WINDOW_MS);
            told[keys[key]] = (self.puts[key], self.alive[key], unnamed);
        }
        (whose, told).hash(&mut into);
        let asks = self.nodes.iter().flat_map(|n| n.asked.iter());
        let latest = asks.map(|asked| asked.ask.id).max();
        let mut said: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(at, node)| {
                let asked = node.asked.iter();
                let asked: Vec<_> = asked
                    .map(|a| (latest.unwrap() - a.ask.id, a.ask.tokens, a.ask.again))
                    .collect();
                let tokens = node.tokens.iter();
                let tokens: Vec<_> = tokens
                    .map(|t| {
                        let told = [&node.heard, &node.before, &node.let_go];
                        (t.0, keys[t.1], told.map(|ids| ids.contains(&t.0)))
                    })
                    .collect();
                let words = (
                    node.knows,
                    node.loses,
                    node.unheard,
                    node.hidden,
                    node.untold,
                    node.shows,
                    (node.unjoined, node.behind, node.adrift),
                    keys.map(|key| node.since.contains(&key)),
                    [1, 2].map(|ago| {
                        let before = node.next.checked_sub(ago);
                        before.map(|_| node.changes_by(0) - node.changes_by(ago))
                    }),
                    keys.map(|key| (node.kept[key], node.said[key])),
                );
                (
                    nodes[at],
                    node.at.map(|at| ats[at]),
                    node.next != 0,
                    tokens,
                    node.ids,
                    node.next - node.stated,
                    asked,
                    words,
                )
            })
            .collect();
        said.sort_unstable();
        said.hash(&mut into);
        into.finish()
    }
}

fn token(
    id: u64,
    key: usize,
    asked: Option<u64>,
) -> wz_session_core::transport_profile::owned::DeclareOwned {
    let token = fx::decl_token(id, 0, Some(KEYS[key]));
    match asked {
        Some(id) => fx::declare_envelope_decl_token_with_interest(token, id),
        None => fx::declare_envelope_decl_token(token),
    }
}

fn every() -> Vec<Does> {
    let mut every = vec![Does::Lapse(None), Does::Waits, Does::Mute, Does::CutTwice];
    for node in 0..NODES {
        every.extend([
            Does::Joins(node),
            Does::JoinsLate(node, 1),
            Does::JoinsLate(node, 2),
            Does::Answers(node),
            Does::Ignores(node),
            Does::Goes(node),
            Does::Loses(node),
        ]);
        every.push(Does::Lapse(Some(node)));
        for key in 0..2 {
            every.extend([Does::Says(node, key), Does::Unsays(node, key)]);
        }
        for at in 0..3 {
            every.extend([true, false].map(|again| Does::Opens { node, at, again }));
        }
    }
    every
}

/// What `does` is whichever node, address and key it is of.
fn sort_of(does: Does) -> Does {
    match does {
        Does::Opens { again, .. } => Does::Opens {
            node: 0,
            at: 0,
            again,
        },
        Does::Joins(_) => Does::Joins(0),
        Does::JoinsLate(_, ago) => Does::JoinsLate(0, ago),
        Does::Answers(_) => Does::Answers(0),
        Does::Ignores(_) => Does::Ignores(0),
        Does::Says(..) => Does::Says(0, 0),
        Does::Unsays(..) => Does::Unsays(0, 0),
        Does::Goes(_) => Does::Goes(0),
        Does::Loses(_) => Does::Loses(0),
        Does::Lapse(node) => Does::Lapse(node.map(|_| 0)),
        Does::Waits | Does::Mute | Does::CutTwice => does,
    }
}

/// The states of what is known of a node that a way can come to. In `None` no row is of it, and
/// `Awaited` is that of one met before the session's subscriber asked, which is there first here.
const KNOWN: [State; 6] = [
    State::Here,
    State::Doubt,
    State::Right,
    State::ToAsk,
    State::Waiting,
    State::NoWay,
];

/// Walk every way of two nodes of `kind`. A way that goes wrong is walked again, and all of it told.
fn walks_every_way(kind: Kind) {
    let every = every();
    let walked = |way: &[Does]| {
        let mut group = Group::opens(kind);
        for &does in way {
            group.does(does).expect("a way walked before");
        }
        group
    };
    let mut seen: HashSet<u64> = HashSet::new();
    let mut ways: Vec<Vec<Does>> = vec![Vec::new()];
    let mut known: HashSet<State> = HashSet::new();
    // What led where no way was before, of the last event of the longest ways.
    let mut leads = Vec::new();
    for _ in 0..DEPTH {
        leads.clear();
        let mut longer = Vec::new();
        for way in &ways {
            let group = walked(way);
            let can = every.iter().filter(|&&does| group.can(does)).copied();
            let can: Vec<Does> = can.collect();
            SessionDrive::close(&*group.session);
            for does in can {
                let mut group = walked(way);
                let way: Vec<Does> = way.iter().copied().chain([does]).collect();
                let went = group.does(does).and_then(|()| {
                    let rows = group.session.group_read().rows;
                    let rows = rows.iter().filter(|row| row.src.is_some());
                    known.extend(
                        rows.flat_map(|row| KNOWN.into_iter().filter(|known| row.is_in(*known))),
                    );
                    if seen.insert(group.print()) {
                        leads.push(sort_of(does));
                        longer.push(way.clone());
                        group.settles()
                    } else {
                        Ok(())
                    }
                });
                SessionDrive::close(&*group.session);
                if let Err(why) = went {
                    let mut group = Group::opens(kind);
                    group.verbose = true;
                    let _ = (way.iter().try_for_each(|&does| group.does(does)))
                        .and_then(|()| group.settles());
                    panic!("{why}: {way:?}\n{}", group.trace.join("\n"));
                }
            }
        }
        ways = longer;
    }
    // How many ways there are is for the form to say, as by the rows its table keeps of who left. That
    // the scene does what it says is that each event leads on to the end, and what is known of a node
    // comes to be all it can.
    for does in every {
        assert!(leads.contains(&sort_of(does)), "{does:?} leads nowhere");
    }
    for state in KNOWN {
        assert!(known.contains(&state), "no node is ever in {state:?}");
    }
}

/// Of two nodes that say all they hold as they open again, and as they are asked for what a lost
/// datagram bore, the session is told what stands, never one gone that does, and owes
/// nothing at rest. Turned red by a token taken for its
/// node's last where another address or node holds the key (`registry::name_entity`), by what
/// a node declared gone on with no ask for it (`known.skipped` of `group_member.scxml`), by what it
/// did not say again kept (`MemberRows::asked_of`), by what a loss told gone let go of
/// (`Duty::Went`), or by a node asked at its JOINs alone (`member_frame_schema.scxml`).
#[test]
fn every_way_of_two_nodes_is_told_as_they_stand() {
    walks_every_way(Kind::Answers);
}

/// The same of two that say, as they start again, that the life before is over: nothing of that life is
/// held once the datagram that says so is read, at whichever address and whatever number it begins at.
/// Turned red by such a JOIN read by its number alone (`begins` of `member_join_schema.scxml`).
#[test]
fn every_way_of_two_nodes_that_say_a_life_begins_is_told_as_they_stand() {
    walks_every_way(Kind::AnswersAndBegins);
}

/// The same of two that read no ask to say their tokens again, as zenoh-pico's do: what they said in a
/// lost datagram is asked for of the whole group, and stays unknown where it was not. One that took a
/// token back in such a datagram, and never answered with one, is told to hold it until its life ends: a
/// node that says its tokens by its own word alone answers the same, byte for byte, and holds them
/// (`WholeKnown` of `docs/formal/group-tokens/GroupMemberKnowledge.tla`). Turned red as the walk beside it is, by a token
/// said again at another address told anew (`pinned::said_by_node`), or by the answers of a node that
/// showed it says its tokens let go of none (`answers` of `group_member.scxml`).
#[test]
fn every_way_of_two_nodes_that_say_it_all_as_they_open_is_told_as_they_stand() {
    walks_every_way(Kind::Pico);
}

/// The same of two whose JOINs say the life they are in and how often what they declare changed in it:
/// nothing of a life is held once a JOIN of another is heard, none that goes on is told gone as its node
/// opens its transport anew or a JOIN of its comes late, and every change that was lost is asked for, so
/// that no loss leaves one unknown at rest.
#[test]
fn every_way_of_two_nodes_that_name_their_life_is_told_as_they_stand() {
    walks_every_way(Kind::Named);
}

/// The same of one of those beside one of zenoh-pico's, each told by its own rules.
#[test]
fn every_way_of_a_node_that_names_its_life_beside_one_that_does_not_is_told_as_they_stand() {
    walks_every_way(Kind::NamedAndPico);
}
