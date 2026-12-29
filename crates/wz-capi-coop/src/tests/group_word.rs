// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Every way a group of one session and two nodes can go, up to a depth: a node opens its transport
//! at one of three addresses, again or anew, declares and takes back, answers what it is asked, has a
//! datagram lost, and leaves without a word. After each the session is told of each key what the
//! nodes that stand hold, and once all is quiet it owes no ask.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::frame_encode::encode_frame_with_declare;
use wz_session_core::interest_build::interest_body;
use wz_session_core::join_decode::read_join;
use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_session_core_test_support as fx;

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::group_wire::{hand_in_from, params, walk_datagram};
use crate::EngineHold;

const NODES: usize = 2;
const AT: [&str; 3] = [
    "udp/198.51.100.7:40001",
    "udp/198.51.100.7:40002",
    "udp/198.51.100.7:40003",
];
const KEYS: [&str; 2] = ["demo/alive/a", "demo/alive/b"];
/// The lease the nodes state: nothing lapses but by [`Does::Lapse`].
const LEASE_MS: u64 = 1_000_000;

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
}

/// An ask a node heard and has not answered.
#[derive(Clone)]
struct Asked {
    id: u64,
    tokens: bool,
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
    /// Whether it opened where it stood, by a JOIN the session did not hear, and none was since: the
    /// session reads each number it says again as one more copy of the datagram that bore it.
    hidden: bool,
}

struct Group {
    turns: Turns,
    network: Arc<Network>,
    session: EngineHold<WorldMember>,
    told: Arc<Mutex<Vec<(bool, String)>>>,
    nodes: [Node; NODES],
    /// Whose row each address is the last word of, as the session was told it.
    whose: [Option<usize>; 3],
    replays: bool,
    read: usize,
    seen: usize,
    /// How many times each key may still be told alive.
    puts: [usize; 2],
    alive: [bool; 2],
    trace: Vec<String>,
    verbose: bool,
}

impl Group {
    fn opens(replays: bool) -> Self {
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.join_interval_ms = 60_000_000;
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
            replays,
            read: 0,
            seen: 0,
            puts: [0; 2],
            alive: [false; 2],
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
        hand_in_from(&self.network, 1, AT[at], datagram);
        self.turns.for_ms(5);
    }

    fn joins(&mut self, node: usize, ago: u8) {
        let mut stated = params(11 + node as u8);
        stated.lease_ms = LEASE_MS;
        let conduits = wz_session_core::sn::MulticastTxConduits::new(
            wz_session_core::sn::mask_from_res(stated.seq_num_res),
        );
        let mut join = wz_session_core::multicast_join::encode_join(&stated, &conduits);
        let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
        let end = join.len() - if join.ends_with(&level) { 2 } else { 0 };
        join[end - 2..end].fill(self.nodes[node].next - ago);
        self.nodes[node].stated = self.nodes[node].next - ago;
        if !self.nodes[node].loses {
            self.whose[self.nodes[node].at.expect("it stands")] = Some(node);
            self.nodes[node].unheard = false;
            self.nodes[node].hidden = false;
        }
        self.sends(node, &join);
    }

    fn says(&mut self, node: usize, id: u64, key: usize, asked: Option<u64>) {
        let at = self.nodes[node].at.expect("it stands");
        let heard = !self.nodes[node].loses
            && self.whose[at] == Some(node)
            && u64::from(self.nodes[node].next) >= self.waits_for(at);
        if heard {
            self.nodes[node].fresh.push(id);
        }
        self.declares(node, token(id, key, asked));
    }

    fn declares(
        &mut self,
        node: usize,
        said: wz_session_core::transport_profile::owned::DeclareOwned,
    ) {
        let sn = u64::from(self.nodes[node].next);
        self.nodes[node].next += 1;
        assert!(self.nodes[node].next < 128, "a number of one byte");
        let frame = encode_frame_with_declare(sn, fx::stamped(said), true);
        self.sends(node, &frame);
    }

    /// The next number of the reliable channel the session waits for from the address `at`.
    fn waits_for(&self, at: usize) -> u64 {
        let (rows, _, _) = self.session.group_print();
        let port = |row: &u16| AT[at].ends_with(&format!(":{row}"));
        rows.iter().find(|row| port(&row.0)).map_or(0, |row| row.6)
    }

    /// Whether a node that opens at `at` anew says nothing of a token the session never heard, while
    /// the session owes no ask for what it holds: all it hears of the node is what it would of one
    /// that holds none.
    fn opens_untold(&self, node: usize, at: usize) -> bool {
        let opens = &self.nodes[node];
        let (rows, _, _) = self.session.group_print();
        let owed = rows.iter().any(|row| {
            let (step, why) = (row.2 & 0b111, row.2 >> 3 & 0b1111);
            // Asked for as it stood or stands elsewhere, it is not asked for its tokens.
            let tokens =
                matches!(step, 2 | 4) || step == 1 && matches!(why, 0b0001 | 0b0100 | 0b0110);
            row.1 == Some(11 + node as u8) && tokens
        });
        !self.replays
            && opens.tokens.iter().any(|t| !opens.heard.contains(&t.0))
            && !owed
            && !(self.whose[at] == Some(node) && self.waits_for(at) != 0)
    }

    /// Whether a JOIN of `node` lost as it opens at `at` leaves the session with the numbers it said
    /// there before.
    fn opens_hidden(&self, node: usize, at: usize) -> bool {
        self.nodes[node].loses && self.whose[at] == Some(node) && self.waits_for(at) != 0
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
                    && !(self.nodes[node].loses && self.whose[at].is_some_and(|whose| whose != node))
                    && (again || !self.opens_untold(node, at))
                    && !(!again && self.replays && !self.nodes[node].tokens.is_empty()
                        && self.opens_hidden(node, at))
                    // The first of the addresses that nothing tells apart.
                    && (self.whose[at].is_some()
                        || (0..at).all(|before| self.whose[before].is_some()))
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
            Does::Lapse(None) => (0..3)
                .any(|at| self.whose[at].is_some_and(|whose| self.nodes[whose].at != Some(at))),
            Does::Lapse(Some(node)) => self.nodes[node]
                .at
                .is_some_and(|at| self.whose[at] == Some(node)),
        }
    }

    fn does(&mut self, does: Does) -> Result<(), String> {
        self.trace.push(format!("{does:?}"));
        self.turns.passes(1_300);
        let mut own = [0; 2];
        match does {
            Does::Opens { node, at, again } => {
                let hidden = self.opens_hidden(node, at);
                let opened = &mut self.nodes[node];
                opened.hidden = hidden;
                opened.at = Some(at);
                opened.next = 0;
                opened.knows = false;
                opened.asked.clear();
                if again {
                    opened.tokens.clear();
                    opened.heard.clear();
                    opened.ids = 0;
                }
                self.joins(node, 0);
                if self.replays {
                    for (id, key) in self.nodes[node].tokens.clone() {
                        self.says(node, id, key, None);
                    }
                }
            }
            Does::Joins(node) => {
                // The session's own beacon came meanwhile.
                self.nodes[node].knows = true;
                self.joins(node, 0);
            }
            Does::JoinsLate(node, ago) => {
                self.nodes[node].knows = true;
                self.joins(node, ago);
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
                self.declares(
                    node,
                    fx::declare_envelope_undecl_token(fx::undecl_token(id)),
                );
            }
            Does::Goes(node) => self.nodes[node].at = None,
            Does::Loses(node) => self.nodes[node].loses = true,
            Does::Lapse(deaf) => {
                for _ in 0..3 {
                    self.turns.passes(LEASE_MS / 5 * 2);
                    for node in 0..NODES {
                        if let Some(at) = self.nodes[node].at.filter(|_| deaf != Some(node)) {
                            hand_in_from(&self.network, 1, AT[at], &[0x04]);
                        }
                    }
                    self.turns.for_ms(10);
                }
                for at in 0..3 {
                    self.whose[at] = self.whose[at]
                        .filter(|whose| deaf != Some(*whose) && self.nodes[*whose].at == Some(at));
                }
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
            let print = self.session.group_print();
            let rows = print.0.iter().filter(|row| row.1.is_some());
            for row in rows {
                self.trace.push(format!(
                    "    row {row:?} step {} why {:#b}",
                    row.2 & 7,
                    row.2 >> 3 & 15
                ));
            }
            for (id, key, holds, unheard) in &print.1 {
                self.trace.push(format!(
                    "    token {}:{} {key} holds {holds} unheard {unheard}",
                    id >> 32,
                    *id as u32
                ));
            }
        }
        self.hears();
        // A node of no address the session knows is met as one never heard.
        let (rows, _, _) = self.session.group_print();
        for (at, node) in self.nodes.iter_mut().enumerate() {
            if rows
                .iter()
                .all(|row| row.1 != Some(11 + at as u8) || row.2 == 0)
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
            let untold = |t: &&(u64, usize)| node.heard.contains(&t.0) && !self.alive[t.1];
            if stands && !node.unheard && node.tokens.iter().any(|t| untold(&t)) {
                return Err("heard and not told".to_owned());
            }
        }
        Ok(())
    }

    /// Have each node take what the session sent since.
    fn hears(&mut self) {
        let datagrams = self.network.datagrams.lock().unwrap();
        for (_, datagram) in &datagrams[self.read..] {
            for node in self.nodes.iter_mut().filter(|node| node.at.is_some()) {
                if read_join(datagram).is_some() {
                    node.knows = true;
                    continue;
                }
                if !node.knows {
                    continue;
                }
                walk_datagram(datagram, |message| {
                    let Some(NetworkMessage::Interest(interest)) = message else {
                        return;
                    };
                    let Some(body) =
                        interest_body(&interest.header_c_or_f).filter(|_| interest.c())
                    else {
                        return;
                    };
                    let key = body.keyexpr.as_option().map(|key| {
                        let (_, suffix) = id_and_suffix(&key.body);
                        suffix.unwrap_or_default().to_owned()
                    });
                    node.asked.push(Asked {
                        id: interest.interest_id,
                        tokens: body.to(),
                        key,
                    });
                });
            }
        }
        self.read = datagrams.len();
    }

    fn answers(&mut self, node: usize) {
        for ask in core::mem::take(&mut self.nodes[node].asked) {
            for (id, key) in self.nodes[node].tokens.clone() {
                let meets = |asked: &String| keyexpr_intersects(asked, KEYS[key]);
                if ask.tokens && ask.key.as_ref().is_none_or(meets) {
                    self.says(node, id, key, Some(ask.id));
                }
            }
            self.declares(node, fx::declare_envelope_decl_final_with_interest(ask.id));
        }
    }

    /// How many tokens the session holds on the key.
    fn rows_of(&self, key: usize) -> usize {
        let (_, tokens, _) = self.session.group_print();
        let holds = |(_, held, holds, _): &&(u64, String, bool, bool)| *holds && held == KEYS[key];
        tokens.iter().filter(holds).count()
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
                let holds = |node: &Node| {
                    node.at.is_some() && !node.unheard && node.tokens.iter().any(|t| t.1 == key)
                };
                let heard = |at: usize| {
                    let node = &self.nodes[at];
                    let heard = |t: &(u64, usize)| t.1 == key && node.heard.contains(&t.0);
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
            for _ in 0..30 {
                self.trace.truncate(400);
                for node in 0..NODES {
                    for does in [Does::Joins(node), Does::Answers(node)] {
                        if self.can(does) {
                            self.does(does)?;
                        }
                    }
                }
                if !self.session.group_words().contains(&true) {
                    break;
                }
            }
        }
        for key in 0..2 {
            let held = self
                .nodes
                .iter()
                .any(|n| n.at.is_some() && n.tokens.iter().any(|t| t.1 == key));
            if held != self.alive[key] {
                let what = if held { "unknown" } else { "still alive" };
                return Err(format!("{what} at rest"));
            }
        }
        if self.session.group_words().contains(&true) {
            return Err("owed at rest".to_owned());
        }
        Ok(())
    }

    /// What tells this group from another, for all that comes after.
    fn print(&self) -> u64 {
        let (rows, tokens, rest) = self.session.group_print();
        let mut least = u64::MAX;
        for nodes in [[0, 1], [1, 0]] {
            for keys in [[0, 1], [1, 0]] {
                for at in [
                    [0, 1, 2],
                    [0, 2, 1],
                    [1, 0, 2],
                    [1, 2, 0],
                    [2, 0, 1],
                    [2, 1, 0],
                ] {
                    least = least.min(self.print_as(&rows, &tokens, rest, nodes, keys, at));
                }
            }
        }
        least
    }

    /// [`Self::print`] with the nodes, the keys and the addresses named by these in their stead.
    fn print_as(
        &self,
        rows: &[(u16, Option<u8>, u8, u8, u8, u64, u64)],
        tokens: &[(u64, String, bool, bool)],
        rest: (u8, u16),
        nodes: [usize; 2],
        keys: [usize; 2],
        ats: [usize; 3],
    ) -> u64 {
        let mut into = std::collections::hash_map::DefaultHasher::new();
        let place = |port: u16| {
            let at = AT.iter().position(|at| at.ends_with(&format!(":{port}")));
            at.map(|at| ats[at])
        };
        let mut said: Vec<_> = rows
            .iter()
            .map(|&(port, zid, state, joins, asks, stated, expected)| {
                let at = AT.iter().position(|at| at.ends_with(&format!(":{port}")));
                let whose = zid.map(|zid| usize::from(zid) - 11);
                let node = whose.map(|node| &self.nodes[node]);
                let current = node.filter(|node| at.is_some() && node.at == at);
                let ahead = match current {
                    Some(node) => (
                        u64::from(node.next).wrapping_sub(expected),
                        u64::from(node.next).wrapping_sub(stated),
                    ),
                    None => (expected.min(1), stated.min(1)),
                };
                let whose = whose.map(|node| nodes[node]);
                (place(port), whose, state, joins, asks, ahead)
            })
            .collect();
        said.sort_unstable();
        let mut held: Vec<_> = tokens
            .iter()
            .map(|(id, key, holds, unheard)| {
                let row = (id >> 32) as usize - 1;
                let key = KEYS.iter().position(|held| held == key).unwrap();
                let id = *id as u32;
                (place(rows[row].0), id, keys[key], *holds, *unheard)
            })
            .collect();
        held.sort_unstable();
        (said, held, rest).hash(&mut into);
        let mut whose = [None; 3];
        for (at, node) in self.whose.iter().enumerate() {
            whose[ats[at]] = node.map(|node| nodes[node]);
        }
        let mut told = [(0, false); 2];
        for key in 0..2 {
            told[keys[key]] = (self.puts[key], self.alive[key]);
        }
        (whose, told).hash(&mut into);
        let asks = self.nodes.iter().flat_map(|n| n.asked.iter());
        let latest = asks.map(|asked| asked.id).max();
        let mut said: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(at, node)| {
                let asked = node.asked.iter();
                let asked: Vec<_> = asked.map(|a| (latest.unwrap() - a.id, a.tokens)).collect();
                let tokens = node.tokens.iter();
                let tokens: Vec<_> = tokens
                    .map(|t| (t.0, keys[t.1], node.heard.contains(&t.0)))
                    .collect();
                let words = (node.knows, node.loses, node.unheard, node.hidden);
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
    let mut every = vec![Does::Lapse(None)];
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

#[test]
fn every_way_explore() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let every = every();
    let started = std::time::Instant::now();
    let mut reds: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    'worlds: for replays in [false, true] {
        let mut seen: HashSet<u64> = HashSet::new();
        let mut frontier: Vec<Vec<Does>> = vec![Vec::new()];
        for depth in 1..=8 {
            let at = AtomicUsize::new(0);
            let threads = if cfg!(feature = "threads") { 16 } else { 1 };
            let found: Vec<(Vec<Does>, u64, Option<(String, Vec<String>)>)> =
                std::thread::scope(|scope| {
                    let hands: Vec<_> = (0..threads)
                        .map(|_| {
                            scope.spawn(|| {
                                let mut found = Vec::new();
                                loop {
                                    let Some(path) =
                                        frontier.get(at.fetch_add(1, Ordering::Relaxed))
                                    else {
                                        break found;
                                    };
                                    if started.elapsed().as_secs() > 5400 {
                                        break found;
                                    }
                                    let walks = || {
                                        let mut group = Group::opens(replays);
                                        for &before in path {
                                            group.does(before).expect("a way walked before");
                                        }
                                        group
                                    };
                                    let mut walked = Some(walks());
                                    let can: Vec<Does> = every
                                        .iter()
                                        .copied()
                                        .filter(|does| walked.as_ref().unwrap().can(*does))
                                        .collect();
                                    for does in can {
                                        let mut group = walked.take().unwrap_or_else(walks);
                                        let went = group.does(does);
                                        let print = group.print();
                                        let went = went.and_then(|()| {
                                            if seen.contains(&print) {
                                                Ok(())
                                            } else {
                                                group.settles()
                                            }
                                        });
                                        // One seen in a depth before tells nothing.
                                        if went.is_ok() && seen.contains(&print) {
                                            SessionDrive::close(&*group.session);
                                            continue;
                                        }
                                        let mut path = path.clone();
                                        path.push(does);
                                        let red = went
                                            .err()
                                            .map(|why| (why, core::mem::take(&mut group.trace)));
                                        found.push((path, print, red));
                                        SessionDrive::close(&*group.session);
                                    }
                                }
                            })
                        })
                        .collect();
                    hands
                        .into_iter()
                        .flat_map(|hand| hand.join().unwrap())
                        .collect()
                });
            let mut next = Vec::new();
            for (path, print, red) in found {
                let new = seen.insert(print);
                match red {
                    Some((why, trace)) => {
                        let kinds: Vec<String> = path
                            .iter()
                            .map(|does| {
                                let does = format!("{does:?}");
                                does.split(['(', ' ']).next().unwrap().to_owned()
                            })
                            .collect();
                        let why = format!("{why}: {depth} replays {replays} {kinds:?}");
                        reds.entry(why)
                            .or_insert_with(|| {
                                let mut again = Group::opens(replays);
                                again.verbose = true;
                                let went = path.iter().try_for_each(|&does| again.does(does));
                                let _ = went.and_then(|()| again.settles());
                                SessionDrive::close(&*again.session);
                                let _ = trace;
                                (0, core::mem::take(&mut again.trace))
                            })
                            .0 += 1;
                    }
                    None if new => next.push(path),
                    None => {}
                }
            }
            eprintln!(
                "replays {replays} depth {depth}: {} new states, {} threads, {:?}",
                next.len(),
                threads,
                started.elapsed()
            );
            frontier = next;
            if started.elapsed().as_secs() > 5400 {
                break 'worlds;
            }
            if started.elapsed().as_secs() > 2700 && !replays {
                continue 'worlds;
            }
        }
    }
    let mut whys: BTreeMap<String, usize> = BTreeMap::new();
    for (why, (count, trace)) in &reds {
        eprintln!("RED {why}: {count}");
        let shown = whys
            .entry(why.split(':').next().unwrap().to_owned())
            .or_default();
        *shown += 1;
        if *shown > 7 {
            continue;
        }
        for line in trace {
            eprintln!("    {line}");
        }
    }
    panic!("{} kinds red", reds.len());
}
