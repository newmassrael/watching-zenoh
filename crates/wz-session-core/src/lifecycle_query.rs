// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session lifecycle as a QUERY: close a session and be told what happened,
//! open one, read what a node holds for a peer, and ask a node which lifecycle
//! verbs it has.
//!
//! The close verb has always been a Push on a switchboard row
//! (`@/<zid>/<whatami>/session/close/<peer-zid>`, [`crate::drive::LifecycleKey`]):
//! a matched sample becomes a close request on the session it is bound to, gated
//! by the node's reference monitor ([`crate::lifecycle_monitor`]), and nothing comes back. A
//! Push has no reply path, so a caller could not tell a close that ran from one
//! that was refused or aimed at nobody. This is the same verb asked as a GET, which has one.
//!
//! # The five queries
//!
//! * `GET @/<zid>/<whatami>/session/close/<peer-zid>` takes the peer out of the
//!   node's intent, orders EVERY session this node holds with that peer closed
//!   and answers one JSON object: `{"verdict":"closing","links":N}`,
//!   `{"verdict":"already_closed"}`, `{"verdict":"not_found"}` or
//!   `{"verdict":"refused","reason":"..."}`.
//! * `GET @/<zid>/<whatami>/session/reset/<generation>/<peer-zid>` orders those
//!   sessions closed once per generation and leaves the intent, so a peer the
//!   node should hold is connected again (decision D6 of
//!   `docs/session-lifecycle-intent.md`). A generation no later than one already
//!   taken answers `{"verdict":"duplicate","generation":G}` and closes nothing;
//!   otherwise `resetting` with `links`, `already_closed`, `not_found` or
//!   `refused`.
//! * `GET @/<zid>/<whatami>/session/status/<peer-zid>` reads what the node holds
//!   for the peer, so the outcome of a verb that has no reply (a Push) is
//!   observable (decision D6): the links of its sessions, whether the peer is in
//!   the intent, and the state of each machine that works to hold it,
//!   `{"verdict":"status","links":{"open":N,"closing":M},"intent":true,"machines":[..]}`.
//!   A machine is `{"state":"established"}`, with `"cause"` beside a `refused`
//!   state and `"endpoint"` on a configured endpoint's machine. A refusal answers
//!   `{"verdict":"refused","reason":"..."}`.
//! * `GET @/<zid>/<whatami>/session/open/<peer-zid>` asks the node to hold the
//!   peer: it joins the intent and its machine connects (decision D6). The reply
//!   says the request was taken, `{"verdict":"opening"}`, not that a session is
//!   up; the status query reads how the dial ends. A second open of a held peer
//!   changes nothing and says the same, which is what makes a retransmission
//!   safe. `{"verdict":"refused","reason":"..."}` names a peer the node has no
//!   locator for, one it cannot dial, or a loop that is gone. A host with no
//!   opener serves no open query.
//! * `GET @/<zid>/<whatami>/session/verbs` answers `{"verbs":["close","reset","status"]}`,
//!   with `"open"` last on a node that serves it: the verbs this node has bound.
//!   It says what the node KNOWS, not whether this caller may use it; permission
//!   is judged by `refused` on each verb's query.
//!
//! A node that binds none of them answers nothing, which a querier reads as "no
//! surface". That is the honest answer for a node that has no lifecycle ingress.
//!
//! # What "closing" promises
//!
//! The reply is sent when the close is ORDERED, not when the session is gone,
//! because the query can arrive over the very session it closes and the reply has
//! to leave before the link does. So `closing` means: the drive loop has been told,
//! and the session is on its way to Closed through the ordinary Closing path. A
//! caller that wants completion watches the transport close, as it would for a
//! close from either side.
//!
//! # Whole session, every link
//!
//! A peer may be joined by several links. A close ends the SESSION with that peer,
//! not one link: every link to the peer's zid is ordered closed, and `links` is how
//! many this call ordered. A close that finds the peer's links all already ordered
//! answers `already_closed`.
//!
//! # Why the close, reset, status and open queries are exact-key only
//!
//! A GET may carry a wildcard, and a wildcard close is "close everything that
//! matches". The close query is answered only for a literal key that names this
//! node, this role, the `close` verb and one peer, and the reset query only for
//! one that also names one generation. A wildcard that merely
//! intersects it gets no reply, so a destructive verb is never reached by a pattern
//! the caller did not mean as a target. The status query reads one peer the same
//! way: its reply is about the peer its key names, and a pattern names none. The
//! capability query has no target, so it answers any key that intersects it.
//!
//! # A sealed command in the attachment
//!
//! A close, reset, status or open query may carry, as its attachment, the command sealed by its
//! commander's key (decision D17, `docs/command-seal.md`). It is then judged for the commander
//! that key proves and not for the link it came over, which behind a router proves only the
//! router: [`crate::sealed_command`] verifies it, holds it to the request the key names and to
//! its freshness, and takes its counter only once the monitor permits it. A query whose sealed
//! command is refused is answered `{"verdict":"refused","reason":"..."}`, with `"echo"` beside
//! the challenge a node that has just started puts to a commander it holds no counter for, and is
//! never judged as the link's commander. A node given no verifier ([`LifecycleQueries::with_seal`])
//! refuses every query that carries an attachment.
//!
//! Every reply to a sealed command whose signature verified, whatever it says, is sealed with the
//! key of this node's zid and bound to the request (decision D21): a COSE_Sign1 whose payload is
//! the document above, under the key that was asked, encoded `application/cbor`. Only such a
//! reply carries a `"last"` or an `"echo"`; a command refused before its signature verified is
//! answered with the plain document, which names neither.

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

// Re-exported: the types a host binds the queries with, so it names one module. The policy of a
// heap node is the grants of its declaration (`HeapGrants`), judged by the reference monitor of
// every profile (decision D16), and every decision is written to the host's record.
pub use crate::drive::LifecycleKey;
pub use crate::lifecycle_monitor::{
    CommanderGrant, Decided, Decision, DecisionRecord, GrantError, Grounds, HeapGrants, LogRecord,
    NoGrants, Policy, Refusal,
};
// The vocabulary a node with no allocator answers in too: the words of every verb are
// written once, in `lifecycle_wire`.
use crate::credential_identity::canonical_zid;
use crate::lifecycle_monitor::{Asker, Monitor};
use crate::lifecycle_node::{
    lifecycle_verdict, Command, Generation, LifecycleNode, Verb, Verdict, Zid,
};
pub use crate::lifecycle_wire::{
    write_verbs_json, CloseOrder, CloseVerdict, ConfigureVerdict, MachineReport, OpenMode,
    OpenOutcome, OpenVerdict, RefusedReason, ResetVerdict, SessionLinks, StatusVerdict,
    PASSIVE_CHUNK, VERBS,
};
use crate::lifecycle_wire::{CLOSE_VERB, OPEN_VERB, RESET_VERB, STATUS_VERB};
use crate::query_sink::{QueryRef, ReplyError, ReplyOut};
use crate::reset_generations::HeapResetGenerations;
pub use crate::reset_generations::MapSeed;
use crate::sealed_command::{claim_bound, BoundClaim, ReplyTo, SealedNode, REPLY_OVERHEAD};
pub use crate::sealed_command::{SealHost, SealRefused, SealVerifier};
use crate::text_out::FixedText;
use crate::zid_hex::same_zid;

/// The node's table of sessions, as the close query needs it: told a peer's zid,
/// it orders closed every session it holds with that peer.
///
/// A port, for the reason [`Policy`] is one: the sessions live
/// in a host's face table, which this crate cannot name. The host implements it
/// over that table (`request_close` on each face's session bundle), and the same
/// answerer serves every host.
pub trait SessionDirectory {
    /// Order every session with the peer whose zid is `peer_zid` (wire bytes, any
    /// trailing zero bytes) closed, and say how many it ordered and how many had
    /// been ordered already. An unknown peer is the default: both zero.
    fn order_close(&self, peer_zid: &[u8]) -> CloseOrder;

    /// The links of the sessions this node has with the peer whose zid is
    /// `peer_zid`, read without changing them: the status query's account of the
    /// sessions (decision D6's status, apart from the intent).
    fn links(&self, peer_zid: &[u8]) -> SessionLinks;
}

impl<D: SessionDirectory + ?Sized> SessionDirectory for &D {
    fn order_close(&self, peer_zid: &[u8]) -> CloseOrder {
        (**self).order_close(peer_zid)
    }

    fn links(&self, peer_zid: &[u8]) -> SessionLinks {
        (**self).links(peer_zid)
    }
}

/// The machines a node works to hold its peers by (decision D5), as the status
/// query reads them: each one that holds the peer a key names.
///
/// A port for the reason [`SessionDirectory`] is one: the machines live with the
/// host that drives them (the face loop of AP), which this crate cannot name.
pub trait PeerMachines {
    /// Call `each` for every machine that holds the peer whose zid is `peer_zid`
    /// (wire bytes, any trailing zero bytes): the node's own machine, and each
    /// configured endpoint's whose last session reached that peer.
    fn each_machine(&self, peer_zid: &[u8], each: &mut dyn FnMut(&MachineReport<'_>));
}

impl<M: PeerMachines + ?Sized> PeerMachines for &M {
    fn each_machine(&self, peer_zid: &[u8], each: &mut dyn FnMut(&MachineReport<'_>)) {
        (**self).each_machine(peer_zid, each)
    }
}

/// The machines of a host that holds no peer by a machine: the status query then
/// reports the sessions alone, and no peer is in the intent.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMachines;

impl PeerMachines for NoMachines {
    fn each_machine(&self, _peer_zid: &[u8], _each: &mut dyn FnMut(&MachineReport<'_>)) {}
}

/// The node's intent, as the close query changes it (decision D6 of
/// `docs/session-lifecycle-intent.md`): the peers the node should be connected
/// to, apart from the sessions it has.
///
/// A port for the reason [`SessionDirectory`] is one, and a SEPARATE one because
/// the two are held apart on purpose: a close takes the peer out of the intent
/// and ends its sessions, a reset ends the sessions and leaves the intent, so a
/// peer the node should still hold is connected again by its machine.
pub trait PeerIntent {
    /// Take the peer whose zid is `peer_zid` (wire bytes, any trailing zero
    /// bytes) out of the intent: it is not dialled again, by any machine that
    /// held it, until an `open` or a connect-list edit names it again.
    fn withdraw(&self, peer_zid: &[u8]);
}

impl<I: PeerIntent + ?Sized> PeerIntent for &I {
    fn withdraw(&self, peer_zid: &[u8]) {
        (**self).withdraw(peer_zid)
    }
}

/// The intent of a host that holds no peer by intent: it dials nobody again, so
/// a close has no intent to withdraw. Said by a type rather than by an
/// `Option`, so the queries of such a host state it where they are built.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoIntent;

impl PeerIntent for NoIntent {
    fn withdraw(&self, _peer_zid: &[u8]) {}
}

/// The node's opener, as the open query asks it (decision D6): told a peer's
/// zid, it asks the node's machines to hold that peer.
///
/// A port for the reason [`SessionDirectory`] is one: the locators the node has
/// for a peer, and the machines that dial them, live with the host. The in-band
/// form of the verb asks the same host through [`crate::drive::SessionOpener`],
/// so one request is one request however it arrives (decision D7).
pub trait PeerOpener {
    /// Whether the host has an opener at all. A host without one answers no open
    /// query and lists no `open` verb, because the capability document says what
    /// the node has bound.
    const BOUND: bool = true;

    /// Ask the node to hold the peer whose zid is `peer_zid` (wire bytes, any
    /// trailing zero bytes), by dialling it or, in the passive mode, by waiting
    /// for its own session (decision D10). A peer already held is unchanged.
    fn open(&self, peer_zid: &[u8], mode: OpenMode) -> OpenOutcome;
}

impl<O: PeerOpener + ?Sized> PeerOpener for &O {
    const BOUND: bool = O::BOUND;

    fn open(&self, peer_zid: &[u8], mode: OpenMode) -> OpenOutcome {
        (**self).open(peer_zid, mode)
    }
}

/// The opener of a host that cannot create a session by a zid (a profile with no
/// session manager to bind): the open query is not served.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoOpener;

impl PeerOpener for NoOpener {
    const BOUND: bool = false;

    fn open(&self, _peer_zid: &[u8], _mode: OpenMode) -> OpenOutcome {
        OpenOutcome::OpenerGone
    }
}

/// The queryables a node hosts to serve the lifecycle queries, as the key
/// patterns to register them on: the close query for any peer, the reset query
/// for any generation and peer, the status query for any peer, the open query for
/// any peer when `open_bound`, and the capability query.
pub fn query_patterns(zid_hex: &str, whatami: &str, open_bound: bool) -> Vec<String> {
    let root = alloc::format!("@/{zid_hex}/{whatami}/session");
    let mut patterns = Vec::from([
        alloc::format!("{root}/{CLOSE_VERB}/*"),
        alloc::format!("{root}/{RESET_VERB}/*/*"),
        alloc::format!("{root}/{STATUS_VERB}/*"),
    ]);
    if open_bound {
        patterns.push(alloc::format!("{root}/{OPEN_VERB}/*"));
        patterns.push(alloc::format!("{root}/{OPEN_VERB}/{PASSIVE_CHUNK}/*"));
    }
    patterns.push(alloc::format!("{root}/verbs"));
    patterns
}

/// Answers the lifecycle queries of one node.
///
/// Holds nothing it does not borrow from the host but one table: the node's
/// identity, the policy that says who may open, close, reset or read (the grants of
/// its declaration, judged by the reference monitor of decision D16), the record each
/// decision is written to, the directory that holds the sessions, the intent a close withdraws the peer from, the
/// machines the status query reads and the opener an open asks. The table
/// is the latest reset generation taken per peer, the duplicate suppression of
/// at-most-once calls (decision D6; Birrell and Nelson, 1984), and it lives here
/// because this is where a reset is taken. [`Self::answer`] is the body of the
/// queryable handler the host registers on [`query_patterns`].
pub struct LifecycleQueries<A, D, I = NoIntent, M = NoMachines, O = NoOpener, R = LogRecord> {
    zid_hex: String,
    whatami: String,
    policy: A,
    record: R,
    directory: D,
    intent: I,
    machines: M,
    opener: O,
    /// The latest reset generation taken for each peer, by the rule of
    /// `sources/algorithms/take_generation.scxml`. A heap node keeps the table on the heap, which
    /// grows as it fills, so it never refuses a peer for room. Volatile, as every runtime edit of
    /// D6 is.
    resets: RefCell<HeapResetGenerations>,
    /// The verifier of the sealed commands a query may carry and the key that seals the replies to
    /// them (decisions D17 and D21), or `None` for a node that verifies none and refuses every
    /// query that carries an attachment.
    seal: Option<alloc::boxed::Box<dyn SealHost + Send>>,
}

/// What [`LifecycleQueries::answer`] did with a query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answered {
    /// A reply was staged: the close query's verdict.
    Close(CloseVerdict),
    /// A reply was staged: the reset query's verdict.
    Reset(ResetVerdict),
    /// A reply was staged: the status query's verdict.
    Status(StatusVerdict),
    /// A reply was staged: the open query's verdict.
    Open(OpenVerdict),
    /// A reply was staged: the verdict on a write of the configuration (decision D22).
    Configure(ConfigureVerdict),
    /// A reply was staged: the capability document.
    Verbs,
    /// A reply was staged: the query carried a sealed command, refused before the monitor judged
    /// it (decision D17), and nothing of the node was asked.
    Sealed(SealRefused),
    /// The query is no lifecycle query this node serves, or is a close, reset,
    /// status or open query that is not an exact key; nothing was replied.
    Unserved,
}

impl<A: Policy, D: SessionDirectory> LifecycleQueries<A, D> {
    /// The queries of the node `zid_hex` (zenoh's spelling) of role `whatami`,
    /// granted as `policy` states, for a host that holds no peer by intent, by a
    /// machine or by an opener ([`Self::with_intent`], [`Self::with_machines`] and
    /// [`Self::with_opener`] say it does), and whose decisions are written to the
    /// process's log ([`Self::with_record`] names another record). `reset_seed` keys the table of reset generations
    /// (`ResetGenerations::with_seed` says what a host hands): a seed drawn from the host's
    /// entropy, so a peer cannot choose zids that crowd one chain of that table.
    pub fn new(zid_hex: &str, whatami: &str, policy: A, directory: D, reset_seed: MapSeed) -> Self {
        Self {
            zid_hex: String::from(zid_hex),
            whatami: String::from(whatami),
            policy,
            record: LogRecord,
            directory,
            intent: NoIntent,
            machines: NoMachines,
            opener: NoOpener,
            resets: RefCell::new(HeapResetGenerations::with_seed(reset_seed)),
            seal: None,
        }
    }
}

impl<A, D, I, M, O, R> LifecycleQueries<A, D, I, M, O, R>
where
    A: Policy,
    D: SessionDirectory,
    I: PeerIntent,
    M: PeerMachines,
    O: PeerOpener,
    R: DecisionRecord,
{
    /// These queries with their decisions written to `record`.
    pub fn with_record<S: DecisionRecord>(self, record: S) -> LifecycleQueries<A, D, I, M, O, S> {
        LifecycleQueries {
            zid_hex: self.zid_hex,
            whatami: self.whatami,
            policy: self.policy,
            record,
            directory: self.directory,
            intent: self.intent,
            machines: self.machines,
            opener: self.opener,
            resets: self.resets,
            seal: self.seal,
        }
    }

    /// These queries for a host that holds its peers by `intent`: a close also
    /// withdraws the peer from it, so no machine dials the peer again.
    pub fn with_intent<J: PeerIntent>(self, intent: J) -> LifecycleQueries<A, D, J, M, O, R> {
        LifecycleQueries {
            zid_hex: self.zid_hex,
            whatami: self.whatami,
            policy: self.policy,
            record: self.record,
            directory: self.directory,
            intent,
            machines: self.machines,
            opener: self.opener,
            resets: self.resets,
            seal: self.seal,
        }
    }

    /// These queries for a host that holds its peers by `machines`: the status
    /// query reports each one that holds the peer it names.
    pub fn with_machines<N: PeerMachines>(self, machines: N) -> LifecycleQueries<A, D, I, N, O, R> {
        LifecycleQueries {
            zid_hex: self.zid_hex,
            whatami: self.whatami,
            policy: self.policy,
            record: self.record,
            directory: self.directory,
            intent: self.intent,
            machines,
            opener: self.opener,
            resets: self.resets,
            seal: self.seal,
        }
    }

    /// These queries for a host that can open a session by a zid: the open query
    /// is served, and the capability query lists `open`.
    pub fn with_opener<P: PeerOpener>(self, opener: P) -> LifecycleQueries<A, D, I, M, P, R> {
        LifecycleQueries {
            zid_hex: self.zid_hex,
            whatami: self.whatami,
            policy: self.policy,
            record: self.record,
            directory: self.directory,
            intent: self.intent,
            machines: self.machines,
            opener,
            resets: self.resets,
            seal: self.seal,
        }
    }

    /// These queries for a node that verifies the sealed commands a query may carry in its
    /// attachment (decision D17) with `host`: such a query is judged for the commander whose key
    /// signed the command, whatever link it came over, and is refused by name when the command
    /// does not verify, is not the request its key names or is not fresh. Every reply to a command
    /// whose signature verified is sealed by `host` with the key of this node's zid (decision D21).
    pub fn with_seal<V: SealHost + Send + 'static>(self, host: V) -> Self {
        Self {
            seal: Some(alloc::boxed::Box::new(host)),
            ..self
        }
    }

    /// The patterns to register this on.
    pub fn patterns(&self) -> Vec<String> {
        query_patterns(&self.zid_hex, &self.whatami, O::BOUND)
    }

    fn verbs_key(&self) -> String {
        alloc::format!("@/{}/{}/session/verbs", self.zid_hex, self.whatami)
    }

    /// Answer one query: the close or reset query with its verdict, the status
    /// query with what the node holds for the peer, the capability query with the
    /// verb list, or nothing.
    pub fn answer(&self, query: &QueryRef<'_>, out: &mut dyn ReplyOut) -> Answered {
        let (answered, reply) = self.judge(query);
        // A reply the stage refused still happened as an order or a read: the verdict is
        // what the node did, and the host's reply-stage counters say the rest. A verb list
        // that was not staged told nobody anything.
        match reply.map(|reply| reply.send(out)) {
            Some(Err(_)) if answered == Answered::Verbs => Answered::Unserved,
            _ => answered,
        }
    }

    /// Judge one query and do what it asks, its reply left for the caller to send: for a host
    /// that shares these queries between threads behind a lock, which must not be held as a
    /// reply is handed out, since a reply to the host's own query runs the program's callback.
    pub fn judge(&self, query: &QueryRef<'_>) -> (Answered, Option<LifecycleReply>) {
        let key = query.keyexpr;

        let verbs_key = self.verbs_key();
        if crate::keyexpr_match::keyexpr_intersects(key, &verbs_key) {
            let mut body: FixedText<64> = FixedText::new();
            write_verbs_json(&mut body, O::BOUND);
            return match body.finish() {
                Ok(text) => {
                    let reply = LifecycleReply::json(&verbs_key, String::from(text));
                    (Answered::Verbs, Some(reply))
                }
                Err(_) => (Answered::Unserved, None),
            };
        }

        // The close, reset and status queries: an exact key naming this node and
        // one peer. A pattern is never a target (module docs), the generation
        // included.
        let Some(parsed) = LifecycleKey::parse(key) else {
            return (Answered::Unserved, None);
        };
        if parsed.node_zid != self.zid_hex
            || parsed.whatami != self.whatami
            || parsed.peer_zid.contains(['*', '$'])
            || parsed.argument.is_some_and(|a| a.contains(['*', '$']))
        {
            return (Answered::Unserved, None);
        }
        let command = match parsed.verb {
            CLOSE_VERB => Command::Close {
                peer: parsed.peer_zid,
            },
            RESET_VERB => Command::Reset {
                peer: parsed.peer_zid,
                // The key grammar gives a reset its generation chunk; a key with none
                // is read as a generation that is no number.
                generation: parsed.argument.unwrap_or(""),
            },
            STATUS_VERB => Command::Status {
                peer: parsed.peer_zid,
            },
            // A host with no opener binds no open query, so the verb is no query
            // of this node's and nothing is replied.
            OPEN_VERB if O::BOUND => Command::Open {
                peer: parsed.peer_zid,
                // The grammar admits no argument of an open but `passive`.
                mode: match OpenMode::of_argument(parsed.argument) {
                    Some(mode) => mode,
                    None => return (Answered::Unserved, None),
                },
            },
            _ => return (Answered::Unserved, None),
        };
        // The body is a list for a status, so it has no bound a fixed buffer could be
        // sized to: a string, which this profile has.
        let mut body = String::new();
        // The commander is whom the key of the link the query arrived on proved, and nobody shown
        // otherwise (decision D12): the dispatch of the host hands the record that says it. A query
        // that carries a sealed command is the commander's whose key signed it (decision D17).
        let requester = query.requester;
        let verifier = self.seal.as_deref().map(|host| host.verifier());
        let node = Asked { queries: self };
        let (verdict, reply_to) = match claim_bound(query.attachment, &command, verifier) {
            BoundClaim::Channel => (
                lifecycle_verdict(
                    &node,
                    command,
                    Asker::query(requester.as_ref(), key),
                    &mut body,
                ),
                None,
            ),
            BoundClaim::Sealed(sealed) => (
                lifecycle_verdict(
                    &SealedNode::new(&node, sealed.admission()),
                    command,
                    Asker::sealed(sealed.commander(), key),
                    &mut body,
                ),
                Some(sealed.reply_to()),
            ),
            BoundClaim::Unverified(refused) => {
                crate::diag_warn!(
                    "lifecycle query on {key}: sealed command refused: {}",
                    refused.words()
                );
                refused.write_json(&mut body);
                return (
                    Answered::Sealed(refused),
                    Some(LifecycleReply::json(key, body)),
                );
            }
            BoundClaim::Refused(refused, reply_to) => {
                crate::diag_warn!(
                    "lifecycle query on {key}: sealed command refused: {}",
                    refused.words()
                );
                refused.write_json(&mut body);
                return (
                    Answered::Sealed(refused),
                    self.sealed_reply(key, &body, &reply_to),
                );
            }
        };
        let reply = match reply_to {
            Some(to) => self.sealed_reply(key, &body, &to),
            None => Some(LifecycleReply::json(key, body)),
        };
        let answered = match verdict {
            Verdict::Open(verdict) => Answered::Open(verdict),
            Verdict::Close(verdict) => Answered::Close(verdict),
            Verdict::Reset(verdict) => Answered::Reset(verdict),
            Verdict::Status(verdict) => Answered::Status(verdict),
            Verdict::Configure(verdict) => Answered::Configure(verdict),
        };
        (answered, reply)
    }

    /// `body`, the reply to the sealed request `to`, sealed with the key of this node's zid
    /// (decision D21). A reply that cannot be sealed is not sent: a plain one would carry what only
    /// a sealed one may, and the commander takes no other.
    fn sealed_reply(&self, key: &str, body: &str, to: &ReplyTo) -> Option<LifecycleReply> {
        let host = self.seal.as_deref()?;
        let mut sealed = alloc::vec![0u8; body.len().saturating_add(REPLY_OVERHEAD)];
        let Some(len) = host.seal_reply(to, body.as_bytes(), &mut sealed) else {
            crate::diag_warn!(
                "lifecycle query on {key}: the reply could not be sealed, none is sent"
            );
            return None;
        };
        sealed.truncate(len);
        Some(LifecycleReply {
            key: String::from(key),
            body: sealed,
            packed_encoding: crate::sample::EncodingHint::APPLICATION_CBOR.packed_id,
        })
    }
}

/// The reply to one judged query ([`LifecycleQueries::judge`]), which its host sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleReply {
    key: String,
    body: Vec<u8>,
    /// The PACKED id (`id << 1`) of the body's encoding: its low bit says a schema string
    /// follows, so the bare id of `application/json` (5) would announce a schema that is not
    /// there and the querier would read the reply as malformed and close the session.
    packed_encoding: u32,
}

impl LifecycleReply {
    /// The document `body` under `key`.
    fn json(key: &str, body: String) -> Self {
        Self {
            key: String::from(key),
            body: body.into_bytes(),
            packed_encoding: crate::sample::EncodingHint::APPLICATION_JSON.packed_id,
        }
    }

    /// Send it through `out`, the responder of the query it answers.
    pub fn send(&self, out: &mut dyn ReplyOut) -> Result<(), ReplyError> {
        out.send(crate::query_sink::AnswerParts::keyed_encoded_parts(
            &self.key,
            &self.body,
            self.packed_encoding,
            None,
        ))
    }
}

/// The node of one query: the host's ports, as the [`LifecycleNode`] [`lifecycle_verdict`]
/// decides on.
struct Asked<'q, A, D, I, M, O, R> {
    queries: &'q LifecycleQueries<A, D, I, M, O, R>,
}

impl<A, D, I, M, O, R> LifecycleNode for Asked<'_, A, D, I, M, O, R>
where
    A: Policy,
    D: SessionDirectory,
    I: PeerIntent,
    M: PeerMachines,
    O: PeerOpener,
    R: DecisionRecord,
{
    /// The open verb is bound only on a host with an opener; the answer serves no open query on
    /// one without, so this is said for the record's sake.
    fn binds(&self, verb: Verb) -> bool {
        match verb {
            Verb::Open => O::BOUND,
            // A write of the configuration is the admin write path's, which these queries do not
            // hold: a write is judged where the admin space applies it.
            Verb::Configure => false,
            Verb::Close | Verb::Reset | Verb::Status => true,
        }
    }

    /// The grants of the node's declaration, judged by the monitor of every profile (decision
    /// D16): the commander and, for a grant narrowed to one, the key the query arrived on.
    fn monitor(&self) -> Monitor<'_> {
        Monitor::new(&self.queries.policy, &self.queries.record)
    }

    fn open(&self, peer: &Zid, mode: OpenMode) -> OpenOutcome {
        self.queries.opener.open(canonical_zid(peer), mode)
    }

    fn withdraw(&self, peer: &Zid) {
        self.queries.intent.withdraw(canonical_zid(peer));
    }

    fn order_close(&self, peer: &Zid) -> CloseOrder {
        self.queries.directory.order_close(canonical_zid(peer))
    }

    fn take_generation(&self, peer: &Zid, generation: u64) -> Generation {
        self.queries.resets.borrow_mut().take(peer, generation)
    }

    fn links(&self, peer: &Zid) -> SessionLinks {
        self.queries.directory.links(canonical_zid(peer))
    }

    fn read_machines(&self, peer: &Zid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
        // A machine's words are lent for the length of the callback, so each is copied once
        // here and the rows are lent on from the copies.
        struct Row {
            endpoint: Option<String>,
            state: String,
            cause: Option<String>,
            in_intent: bool,
        }
        let mut rows: Vec<Row> = Vec::new();
        self.queries
            .machines
            .each_machine(canonical_zid(peer), &mut |machine| {
                rows.push(Row {
                    endpoint: machine.endpoint.map(String::from),
                    state: String::from(machine.state),
                    cause: machine.cause.map(String::from),
                    in_intent: machine.in_intent,
                });
            });
        let reports: Vec<MachineReport<'_>> = rows
            .iter()
            .map(|row| MachineReport {
                endpoint: row.endpoint.as_deref(),
                state: &row.state,
                cause: row.cause.as_deref(),
                in_intent: row.in_intent,
            })
            .collect();
        read(&reports);
    }
}

/// One session a host holds, as the close query reads it. Implemented for the
/// session bundle itself, so a host's face table is a list of these and its
/// directory is one call to [`order_close_over`].
pub trait SessionTarget {
    /// The zid of the peer this session is with, once the handshake named it.
    fn peer_zid(&self) -> Option<alloc::vec::Vec<u8>>;
    /// Whether a close has already been ordered for this session.
    fn close_ordered(&self) -> bool;
    /// Order this session closed.
    fn order_close(&self);
}

impl<R: crate::link::SessionRuntime, T: wz_runtime_core::TimeSource> SessionTarget
    for crate::session_actions::SessionLinkActions<R, T>
{
    fn peer_zid(&self) -> Option<alloc::vec::Vec<u8>> {
        crate::session_actions::SessionLinkActions::peer_zid(self)
    }

    fn close_ordered(&self) -> bool {
        crate::session_actions::SessionLinkActions::close_ordered(self)
    }

    fn order_close(&self) {
        self.request_close();
    }
}

/// Order closed every session of `sessions` that is with `peer_zid`, once each.
///
/// The one place "count the links, order the ones not yet ordered, never order one
/// twice" is decided, so that every host's [`SessionDirectory`] is the enumeration
/// of its own face table and nothing more. Zids are compared as values
/// ([`same_zid`]), so a peer that pads its id with trailing zero bytes is the peer
/// its key names.
pub fn order_close_over<'a, S, I>(sessions: I, peer_zid: &[u8]) -> CloseOrder
where
    S: SessionTarget + ?Sized + 'a,
    I: IntoIterator<Item = &'a S>,
{
    let mut order = CloseOrder::default();
    for session in sessions {
        let Some(zid) = session.peer_zid() else {
            continue;
        };
        if !same_zid(&zid, peer_zid) {
            continue;
        }
        if session.close_ordered() {
            order.already_ordered = order.already_ordered.saturating_add(1);
        } else {
            session.order_close();
            order.newly_ordered = order.newly_ordered.saturating_add(1);
        }
    }
    order
}

/// The links of `sessions` that are with `peer_zid`, by whether a close was
/// ordered for each: the read [`order_close_over`] makes before it orders, so a
/// host's [`SessionDirectory::links`] is the same enumeration of its face table.
pub fn count_links_over<'a, S, I>(sessions: I, peer_zid: &[u8]) -> SessionLinks
where
    S: SessionTarget + ?Sized + 'a,
    I: IntoIterator<Item = &'a S>,
{
    let mut links = SessionLinks::default();
    for session in sessions {
        let Some(zid) = session.peer_zid() else {
            continue;
        };
        if !same_zid(&zid, peer_zid) {
            continue;
        }
        if session.close_ordered() {
            links.closing = links.closing.saturating_add(1);
        } else {
            links.open = links.open.saturating_add(1);
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle_monitor::Grant;
    use crate::peer_connection::PeerConnectionState;
    use crate::query_sink::{AnswerParts, ErrParts};
    use crate::sample::{EncodingHint, QosLevel};
    use crate::zid_hex::zenoh_hex_to_zid;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};

    const ME: &str = "a1b2";
    const PEER_A: &str = "c3d4";
    const PEER_B: &str = "e5f6";

    /// A reply sink that keeps what it was given.
    #[derive(Default)]
    struct Recorder {
        /// `(key, body, packed encoding id)` per reply.
        replies: Vec<(String, String, u32)>,
        /// `(key, sealed reply)` per reply sealed to a sealed command's request (decision D21).
        sealed: Vec<(String, Vec<u8>)>,
    }

    impl ReplyOut for Recorder {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            // Every lifecycle answer is a Put under the key it is about.
            let (Some(keyexpr), Some(payload)) = (parts.key, parts.body.bytes()) else {
                return Ok(());
            };
            let packed_id = parts
                .encoding
                .expect("a lifecycle reply is typed")
                .packed_id;
            if packed_id == EncodingHint::APPLICATION_CBOR.packed_id {
                self.sealed.push((String::from(keyexpr), payload.to_vec()));
                return Ok(());
            }
            self.replies.push((
                String::from(keyexpr),
                String::from_utf8(payload.to_vec()).expect("a lifecycle reply is text"),
                packed_id,
            ));
            Ok(())
        }
        fn send_err(&mut self, _parts: ErrParts<'_>) -> Result<(), ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// The zid the link of every test query proved, unless a test says otherwise.
    const COMMANDER: Zid = [0x1f; 16];

    /// `query` as the dispatch hands it when the link's key proved `requester`.
    fn proven<'q>(query: &QueryRef<'q>, requester: Option<Zid>) -> QueryRef<'q> {
        QueryRef {
            requester,
            ..*query
        }
    }

    fn query(keyexpr: &str) -> QueryRef<'_> {
        QueryRef::new(1, keyexpr, QosLevel::DEFAULT)
    }

    /// A policy with one answer for every verb: a grant of it to [`COMMANDER`] when it admits,
    /// none when it does not. Counts how often its grants are read.
    struct Authority {
        admits: bool,
        asked: Cell<u32>,
    }

    impl Policy for Authority {
        fn each_grant(&self, _verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
            self.asked.set(self.asked.get() + 1);
            if self.admits {
                visit(Grant {
                    commander: &COMMANDER,
                    key: None,
                });
            }
        }
    }

    /// Sessions that remember being ordered closed.
    struct Fake {
        zid: Option<Vec<u8>>,
        ordered: Cell<bool>,
    }

    impl SessionTarget for Fake {
        fn peer_zid(&self) -> Option<Vec<u8>> {
            self.zid.clone()
        }
        fn close_ordered(&self) -> bool {
            self.ordered.get()
        }
        fn order_close(&self) {
            self.ordered.set(true);
        }
    }

    struct Table(RefCell<Vec<Fake>>);

    impl SessionDirectory for Table {
        fn order_close(&self, peer_zid: &[u8]) -> CloseOrder {
            order_close_over(self.0.borrow().iter(), peer_zid)
        }

        fn links(&self, peer_zid: &[u8]) -> SessionLinks {
            count_links_over(self.0.borrow().iter(), peer_zid)
        }
    }

    fn fake(zid: &str) -> Fake {
        Fake {
            zid: zenoh_hex_to_zid(zid),
            ordered: Cell::new(false),
        }
    }

    fn node(admits: bool, sessions: Vec<Fake>) -> LifecycleQueries<Authority, Table> {
        LifecycleQueries::new(
            ME,
            "peer",
            Authority {
                admits,
                asked: Cell::new(0),
            },
            Table(RefCell::new(sessions)),
            TEST_SEED,
        )
    }

    /// The seed of every table a test here builds: a fixed one, as a host with no entropy hands.
    const TEST_SEED: MapSeed = MapSeed::from_halves(0x7a69_6420_7465_7374, 0x7265_7365_7473_2121);

    fn ask<I: PeerIntent, M: PeerMachines, O: PeerOpener>(
        node: &LifecycleQueries<Authority, Table, I, M, O>,
        key: &str,
    ) -> (Answered, Vec<(String, String)>) {
        let mut out = Recorder::default();
        let answered = node.answer(&proven(&query(key), Some(COMMANDER)), &mut out);
        for (_, _, encoding) in &out.replies {
            // The PACKED id of application/json, 5 << 1: the bare 5 has its
            // schema-present bit set, and a querier reads it as a malformed reply.
            assert_eq!(*encoding, 10);
        }
        (
            answered,
            out.replies.into_iter().map(|(k, b, _)| (k, b)).collect(),
        )
    }

    /// The four verdicts are four different documents, each a single JSON object
    /// with only the keys its word carries, under the key that was asked.
    #[test]
    fn each_verdict_is_its_own_document_under_the_asked_key() {
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let node = node(true, vec![fake(PEER_A), fake(PEER_B)]);

        let (answered, replies) = ask(&node, &key);
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Closing { links: 1 })
        );
        assert_eq!(
            replies,
            vec![(
                key.clone(),
                String::from("{\"verdict\":\"closing\",\"links\":1}")
            )]
        );

        // The same peer again: nothing new to order, and it says so.
        let (answered, replies) = ask(&node, &key);
        assert_eq!(answered, Answered::Close(CloseVerdict::AlreadyClosed));
        assert_eq!(
            replies,
            vec![(
                key.clone(),
                String::from("{\"verdict\":\"already_closed\"}")
            )]
        );

        // A peer this node has no session with.
        let nobody = alloc::format!("@/{ME}/peer/session/close/1f0e");
        let (answered, replies) = ask(&node, &nobody);
        assert_eq!(answered, Answered::Close(CloseVerdict::NotFound));
        assert_eq!(
            replies,
            vec![(nobody, String::from("{\"verdict\":\"not_found\"}"))]
        );

        // The other peer was not touched by any of it.
        assert!(!node.directory.0.borrow()[1].ordered.get());
    }

    /// A close ends the WHOLE session: every link to the peer, counted, each
    /// ordered once. The control is the peer's neighbour, which stays open.
    #[test]
    fn a_close_orders_every_link_to_the_peer_and_counts_them() {
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let one_already = fake(PEER_A);
        one_already.ordered.set(true);
        let node = node(
            true,
            vec![fake(PEER_A), fake(PEER_A), one_already, fake(PEER_B)],
        );

        let (answered, _) = ask(&node, &key);
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Closing { links: 2 }),
            "two links were ordered by this call; the third had been ordered before"
        );
        let table = node.directory.0.borrow();
        assert!(table[..3].iter().all(|s| s.ordered.get()));
        assert!(!table[3].ordered.get(), "CONTROL: another peer's session");
    }

    /// A session whose peer zid is padded with trailing zero bytes is the peer its
    /// key names: ids are compared as values.
    #[test]
    fn a_peer_with_a_padded_zid_is_the_peer_its_key_names() {
        let mut padded = fake(PEER_A);
        padded
            .zid
            .as_mut()
            .expect("a zid")
            .extend_from_slice(&[0, 0]);
        let node = node(true, vec![padded]);
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        assert_eq!(
            ask(&node, &key).0,
            Answered::Close(CloseVerdict::Closing { links: 1 })
        );
    }

    /// A refusal asks the directory nothing: the sessions are not touched, and the
    /// reply carries the reason in the implementation's own words.
    #[test]
    fn a_refused_close_touches_no_session_and_says_why() {
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let node = node(false, vec![fake(PEER_A)]);
        let (answered, replies) = ask(&node, &key);
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted))
        );
        assert_eq!(
            replies,
            vec![(
                key,
                String::from(
                    "{\"verdict\":\"refused\",\"reason\":\"this node does not permit closing \
                     the session with that peer\"}"
                )
            )]
        );
        assert!(!node.directory.0.borrow()[0].ordered.get());

        // A last chunk that is not a zid is refused, after the authority has spoken.
        let node = node_for_bad_peer();
        let bad = alloc::format!("@/{ME}/peer/session/close/not-a-zid");
        let (answered, replies) = ask(&node, &bad);
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Refused(RefusedReason::PeerNotAZid))
        );
        assert!(replies[0]
            .1
            .contains("\"reason\":\"the last chunk of the key is not a zid\""));
    }

    fn node_for_bad_peer() -> LifecycleQueries<Authority, Table> {
        node(true, vec![fake(PEER_A)])
    }

    /// A destructive verb is reached only by a key that names its target. A pattern,
    /// another node's key, another role's key and a key of another verb get no reply,
    /// and the authority is not even asked.
    #[test]
    fn a_close_is_reached_only_by_a_key_that_names_one_peer_of_this_node() {
        let node = node(true, vec![fake(PEER_A)]);
        for key in [
            alloc::format!("@/{ME}/peer/session/close/*"),
            alloc::format!("@/{ME}/peer/session/close/**"),
            alloc::format!("@/{ME}/peer/session/close/$*"),
            alloc::format!("@/{ME}/peer/session/cl$*/{PEER_A}"),
            alloc::format!("@/ffff/peer/session/close/{PEER_A}"),
            alloc::format!("@/{ME}/router/session/close/{PEER_A}"),
            alloc::format!("@/{ME}/peer/session/open/{PEER_A}"),
            alloc::format!("@/{ME}/peer/session/close"),
            String::from("demo/anything"),
        ] {
            let (answered, replies) = ask(&node, &key);
            assert_eq!(answered, Answered::Unserved, "{key}");
            assert!(replies.is_empty(), "{key}");
        }
        assert_eq!(
            node.policy.asked.get(),
            0,
            "no key above reached the authority"
        );
        assert!(!node.directory.0.borrow()[0].ordered.get());

        // A pattern that covers the capability key is answered with the capability
        // and nothing else: it is a question about the verbs, never a target.
        for pattern in [
            alloc::format!("@/{ME}/peer/session/**"),
            alloc::format!("@/{ME}/peer/**"),
        ] {
            let (answered, _) = ask(&node, &pattern);
            assert_eq!(answered, Answered::Verbs, "{pattern}");
        }
        assert_eq!(node.policy.asked.get(), 0);
        assert!(!node.directory.0.borrow()[0].ordered.get());
    }

    /// A judged query is done with before its reply is sent: the close is ordered, and the reply
    /// says so under the asked key when its host sends it. A query the node does not serve leaves
    /// no reply, and a verb list no stage took told nobody the verbs.
    #[test]
    fn a_judged_query_leaves_its_reply_to_its_host() {
        let node = node(true, vec![fake(PEER_A)]);
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let (answered, reply) = node.judge(&proven(&query(&key), Some(COMMANDER)));
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Closing { links: 1 })
        );
        assert!(node.directory.0.borrow()[0].ordered.get());
        let mut out = Recorder::default();
        reply.expect("a reply").send(&mut out).expect("it is taken");
        assert_eq!(
            out.replies,
            [(
                key,
                String::from("{\"verdict\":\"closing\",\"links\":1}"),
                10
            )]
        );

        let (answered, reply) = node.judge(&query("demo/anything"));
        assert_eq!((answered, reply), (Answered::Unserved, None));

        struct Full;
        impl ReplyOut for Full {
            fn send(&mut self, _parts: AnswerParts<'_>) -> Result<(), ReplyError> {
                Err(ReplyError::StagingFull)
            }
            fn send_err(&mut self, _parts: ErrParts<'_>) -> Result<(), ReplyError> {
                Err(ReplyError::StagingFull)
            }
            fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
            fn clear_responder(&mut self) {}
            fn responder(&self) -> Option<(&[u8], u32)> {
                None
            }
        }
        let verbs = alloc::format!("@/{ME}/peer/session/verbs");
        assert_eq!(node.answer(&query(&verbs), &mut Full), Answered::Unserved);
    }

    /// The capability query names the verbs the node has bound, to a literal key and
    /// to a pattern that covers it; and it does not depend on the authority.
    #[test]
    fn the_capability_query_lists_the_bound_verbs() {
        let verbs = alloc::format!("@/{ME}/peer/session/verbs");
        for admits in [true, false] {
            let node = node(admits, Vec::new());
            for asked in [
                verbs.clone(),
                alloc::format!("@/{ME}/peer/session/*"),
                alloc::format!("@/{ME}/peer/**"),
            ] {
                let (answered, replies) = ask(&node, &asked);
                assert_eq!(answered, Answered::Verbs, "{asked}");
                assert_eq!(
                    replies,
                    vec![(
                        verbs.clone(),
                        String::from("{\"verbs\":[\"close\",\"reset\",\"status\"]}")
                    )],
                    "{asked}"
                );
            }
            assert_eq!(node.policy.asked.get(), 0);
        }
        // Another node's capability is not this node's to answer.
        let node = node(true, Vec::new());
        assert_eq!(
            ask(&node, "@/ffff/peer/session/verbs").0,
            Answered::Unserved
        );
    }

    /// The patterns a host registers are the four keys the queries are asked on.
    #[test]
    fn the_registered_patterns_cover_exactly_the_queries_a_host_serves() {
        assert_eq!(
            query_patterns(ME, "peer", false),
            [
                "@/a1b2/peer/session/close/*",
                "@/a1b2/peer/session/reset/*/*",
                "@/a1b2/peer/session/status/*",
                "@/a1b2/peer/session/verbs",
            ]
        );
        assert_eq!(
            query_patterns(ME, "peer", true),
            [
                "@/a1b2/peer/session/close/*",
                "@/a1b2/peer/session/reset/*/*",
                "@/a1b2/peer/session/status/*",
                "@/a1b2/peer/session/open/*",
                "@/a1b2/peer/session/open/passive/*",
                "@/a1b2/peer/session/verbs",
            ]
        );
    }

    /// An opener that records each peer it is asked to hold and answers as told.
    struct Opener {
        asked: RefCell<Vec<Vec<u8>>>,
        modes: RefCell<Vec<OpenMode>>,
        outcome: OpenOutcome,
    }

    impl Opener {
        fn answering(outcome: OpenOutcome) -> Self {
            Self {
                asked: RefCell::new(Vec::new()),
                modes: RefCell::new(Vec::new()),
                outcome,
            }
        }
    }

    impl PeerOpener for Opener {
        fn open(&self, peer_zid: &[u8], mode: OpenMode) -> OpenOutcome {
            self.asked.borrow_mut().push(peer_zid.to_vec());
            self.modes.borrow_mut().push(mode);
            self.outcome
        }
    }

    /// Decision D10 — a key with the literal `passive` before the peer is the same open in its
    /// passive mode, and any other chunk there is no query of this node's.
    #[test]
    fn a_passive_open_is_the_same_open_in_the_passive_mode() {
        let node = node(true, Vec::new()).with_opener(Opener::answering(OpenOutcome::Accepted));
        let passive = alloc::format!("@/{ME}/peer/session/open/passive/{PEER_A}");
        let (answered, replies) = ask(&node, &passive);
        assert_eq!(answered, Answered::Open(OpenVerdict::Opening));
        assert_eq!(replies[0].1, "{\"verdict\":\"opening\"}");
        let plain = alloc::format!("@/{ME}/peer/session/open/{PEER_A}");
        assert_eq!(ask(&node, &plain).0, Answered::Open(OpenVerdict::Opening));
        assert_eq!(
            *node.opener.modes.borrow(),
            vec![OpenMode::Passive, OpenMode::Dial]
        );
        let other = alloc::format!("@/{ME}/peer/session/open/active/{PEER_A}");
        assert_eq!(ask(&node, &other).0, Answered::Unserved);
        assert_eq!(
            node.opener.asked.borrow().len(),
            2,
            "the other asked nothing"
        );
    }

    /// Decision D6 — an open asks the node's machines to hold the peer and says the
    /// request was taken; asked again it asks again and says the same, because the
    /// machines treat a second open as no change. Each outcome of the opener is its
    /// own refusal word.
    #[test]
    fn an_open_asks_the_opener_and_each_outcome_is_its_own_word() {
        let key = alloc::format!("@/{ME}/peer/session/open/{PEER_A}");
        let a = zenoh_hex_to_zid(PEER_A).expect("a zid");

        let taking = node(true, Vec::new()).with_opener(Opener::answering(OpenOutcome::Accepted));
        for _ in 0..2 {
            let (answered, replies) = ask(&taking, &key);
            assert_eq!(answered, Answered::Open(OpenVerdict::Opening));
            assert_eq!(
                replies,
                vec![(key.clone(), String::from("{\"verdict\":\"opening\"}"))]
            );
        }
        assert_eq!(*taking.opener.asked.borrow(), vec![a.clone(), a]);

        for (outcome, reason) in [
            (OpenOutcome::NotAZid, RefusedReason::PeerNotAZid),
            (OpenOutcome::OpenerGone, RefusedReason::OpenerGone),
            (OpenOutcome::NoRoom, RefusedReason::NoRoom),
            (OpenOutcome::Unverifiable, RefusedReason::Unverifiable),
        ] {
            let refusing = node(true, Vec::new()).with_opener(Opener::answering(outcome));
            let (answered, replies) = ask(&refusing, &key);
            assert_eq!(answered, Answered::Open(OpenVerdict::Refused(reason)));
            assert_eq!(
                replies[0].1,
                alloc::format!(
                    "{{\"verdict\":\"refused\",\"reason\":\"{}\"}}",
                    reason.words()
                )
            );
        }
    }

    /// An open the authority does not admit, or aimed at what is not a zid, asks
    /// the opener nothing; a pattern is no target; and a host with no opener serves
    /// no open query and lists no such verb.
    #[test]
    fn an_open_is_refused_unserved_or_not_a_query_of_a_host_with_no_opener() {
        let key = alloc::format!("@/{ME}/peer/session/open/{PEER_A}");

        let denied = node(false, Vec::new()).with_opener(Opener::answering(OpenOutcome::Accepted));
        assert_eq!(
            ask(&denied, &key).0,
            Answered::Open(OpenVerdict::Refused(RefusedReason::OpenNotPermitted))
        );
        let (answered, _) = ask(&denied, &alloc::format!("@/{ME}/peer/session/open/0f1e"));
        assert_eq!(
            answered,
            Answered::Open(OpenVerdict::Refused(RefusedReason::OpenNotPermitted)),
            "the authority speaks before the key's last chunk is read"
        );
        assert!(denied.opener.asked.borrow().is_empty());

        let permitted =
            node(true, Vec::new()).with_opener(Opener::answering(OpenOutcome::Accepted));
        let (answered, _) = ask(&permitted, &alloc::format!("@/{ME}/peer/session/open/0f1e"));
        assert_eq!(
            answered,
            Answered::Open(OpenVerdict::Refused(RefusedReason::PeerNotAZid))
        );
        for pattern in [
            alloc::format!("@/{ME}/peer/session/open/*"),
            alloc::format!("@/{ME}/peer/session/open/**"),
        ] {
            assert_eq!(ask(&permitted, &pattern).0, Answered::Unserved, "{pattern}");
        }
        assert!(permitted.opener.asked.borrow().is_empty());

        // No opener: not served, and the capability document does not list it.
        let bare = node(true, Vec::new());
        assert_eq!(ask(&bare, &key).0, Answered::Unserved);
        let verbs = alloc::format!("@/{ME}/peer/session/verbs");
        assert!(!ask(&bare, &verbs).1[0].1.contains("open"));
        assert_eq!(
            ask(&permitted, &verbs).1[0].1,
            "{\"verbs\":[\"close\",\"reset\",\"status\",\"open\"]}"
        );
    }

    /// The in-band query of the heap profile held to the table every transport of the contract is
    /// held to (`lifecycle_contract`, decision D7): the same cases the fixed-memory profile's query
    /// and the control port answer, asked as a GET on the node's own key. The opener here is told
    /// the zid as wire bytes without their trailing zeros, which is this profile's form; the judge
    /// reads it in the sixteen-byte form the others give.
    #[cfg(feature = "lifecycle-contract")]
    #[test]
    fn the_heap_query_conforms_to_the_contract_every_transport_is_held_to() {
        use crate::credential_identity::zid_from_wire;
        use crate::lifecycle_contract::{judge_answers, judge_asking, Binding, CASES, REPEATS};

        for case in CASES {
            let key = alloc::format!(
                "@/{ME}/peer/session/open/{}{}",
                case.key_mode_chunk(),
                case.peer_text
            );
            let bound =
                node(case.permitted, Vec::new()).with_opener(Opener::answering(case.outcome));
            let bare = node(case.permitted, Vec::new());
            let answers: Vec<Option<String>> = (0..REPEATS)
                .map(|_| {
                    let replies = match case.binding {
                        Binding::Bound => ask(&bound, &key).1,
                        Binding::Unbound => ask(&bare, &key).1,
                    };
                    replies
                        .into_iter()
                        .find(|(reply_key, _)| *reply_key == key)
                        .map(|(_, body)| body)
                })
                .collect();
            let seen: Vec<Option<&str>> = answers.iter().map(Option::as_deref).collect();
            judge_answers(case, &seen).unwrap_or_else(|v| panic!("{v:?}: {seen:?}"));
            if matches!(case.binding, Binding::Bound) {
                let asked = bound.opener.asked.borrow();
                let last = asked
                    .last()
                    .and_then(|zid| zid_from_wire(zid))
                    .unwrap_or([0; crate::credential_identity::CREDENTIAL_ZID_BYTES]);
                let mode = bound
                    .opener
                    .modes
                    .borrow()
                    .last()
                    .copied()
                    .unwrap_or_default();
                judge_asking(case, asked.len() as u32, last, mode)
                    .unwrap_or_else(|v| panic!("{v:?}"));
            }
        }
    }

    /// The machines of a host, each with the zid of the peer it holds.
    struct Machines(Vec<(Vec<u8>, Option<&'static str>, PeerConnectionState)>);

    impl PeerMachines for Machines {
        fn each_machine(&self, peer_zid: &[u8], each: &mut dyn FnMut(&MachineReport<'_>)) {
            for (zid, endpoint, state) in &self.0 {
                if same_zid(zid, peer_zid) {
                    let words = state.words();
                    each(&MachineReport {
                        endpoint: *endpoint,
                        state: words.state,
                        cause: words.cause,
                        in_intent: state.in_intent(),
                    });
                }
            }
        }
    }

    /// Decision D6 — the status of a peer is read, not changed: the links of its
    /// sessions by whether a close was ordered, and each machine that holds it,
    /// a refusal with its cause and an endpoint's machine with its endpoint.
    #[test]
    fn a_status_reads_the_links_and_every_machine_that_holds_the_peer() {
        let a = zenoh_hex_to_zid(PEER_A).expect("a zid");
        let b = zenoh_hex_to_zid(PEER_B).expect("a zid");
        let node = node(true, vec![fake(PEER_A), fake(PEER_A), fake(PEER_B)]).with_machines(
            Machines(vec![
                (a.clone(), None, PeerConnectionState::Established),
                (
                    a.clone(),
                    Some("127.0.0.1:7447"),
                    PeerConnectionState::NoSlot,
                ),
                (b.clone(), None, PeerConnectionState::Idle),
            ]),
        );
        node.directory.0.borrow()[1].ordered.set(true);
        let key = alloc::format!("@/{ME}/peer/session/status/{PEER_A}");

        let (answered, replies) = ask(&node, &key);
        assert_eq!(
            answered,
            Answered::Status(StatusVerdict::Status {
                links: SessionLinks {
                    open: 1,
                    closing: 1
                },
                intent: true,
                machines: 2,
            })
        );
        assert_eq!(
            replies,
            vec![(
                key,
                String::from(
                    "{\"verdict\":\"status\",\"links\":{\"open\":1,\"closing\":1},\"intent\":true,\
                     \"machines\":[{\"state\":\"established\"},{\"state\":\"refused\",\
                     \"cause\":\"no_slot\",\"endpoint\":\"127.0.0.1:7447\"}]}"
                )
            )]
        );
        assert_eq!(
            node.directory
                .0
                .borrow()
                .iter()
                .filter(|s| s.ordered.get())
                .count(),
            1,
            "a status orders no close"
        );

        // A peer whose only machine was closed is out of the intent.
        let (answered, replies) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/status/{PEER_B}"),
        );
        assert_eq!(
            answered,
            Answered::Status(StatusVerdict::Status {
                links: SessionLinks {
                    open: 1,
                    closing: 0
                },
                intent: false,
                machines: 1,
            })
        );
        assert!(
            replies[0].1.contains("\"intent\":false"),
            "{}",
            replies[0].1
        );
    }

    /// A host with no machines reads the sessions alone; a status the authority
    /// does not admit reads nothing; a pattern is no target.
    #[test]
    fn a_status_is_refused_unserved_or_read_from_the_sessions_alone() {
        let bare = node(true, vec![fake(PEER_A)]);
        let (answered, replies) = ask(
            &bare,
            &alloc::format!("@/{ME}/peer/session/status/{PEER_A}"),
        );
        assert_eq!(
            answered,
            Answered::Status(StatusVerdict::Status {
                links: SessionLinks {
                    open: 1,
                    closing: 0
                },
                intent: false,
                machines: 0,
            })
        );
        assert_eq!(
            replies[0].1,
            "{\"verdict\":\"status\",\"links\":{\"open\":1,\"closing\":0},\"intent\":false,\"machines\":[]}"
        );

        let refused = node(false, vec![fake(PEER_A)]);
        let (answered, replies) = ask(
            &refused,
            &alloc::format!("@/{ME}/peer/session/status/{PEER_A}"),
        );
        assert_eq!(
            answered,
            Answered::Status(StatusVerdict::Refused(RefusedReason::StatusNotPermitted))
        );
        assert_eq!(
            replies[0].1,
            alloc::format!(
                "{{\"verdict\":\"refused\",\"reason\":\"{}\"}}",
                RefusedReason::StatusNotPermitted.words()
            )
        );

        for key in [
            alloc::format!("@/{ME}/peer/session/status/*"),
            alloc::format!("@/{ME}/peer/session/status/**"),
        ] {
            assert_eq!(ask(&bare, &key).0, Answered::Unserved, "{key}");
        }
    }

    /// The intent of a host that records each peer a close withdraws.
    #[derive(Default)]
    struct Intent(RefCell<Vec<Vec<u8>>>);

    impl PeerIntent for Intent {
        fn withdraw(&self, peer_zid: &[u8]) {
            self.0.borrow_mut().push(peer_zid.to_vec());
        }
    }

    /// Decision D6 — a close takes the peer out of the intent and ends its
    /// sessions; a reset ends them and leaves the intent.
    #[test]
    fn a_close_withdraws_the_peer_and_a_reset_does_not() {
        let node = node(true, vec![fake(PEER_A)]).with_intent(Intent::default());
        let (answered, _) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/reset/1/{PEER_A}"),
        );
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Resetting { links: 1 })
        );
        assert!(
            node.intent.0.borrow().is_empty(),
            "a reset leaves the intent"
        );

        node.directory.0.borrow()[0].ordered.set(false);
        let (answered, _) = ask(&node, &alloc::format!("@/{ME}/peer/session/close/{PEER_A}"));
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Closing { links: 1 })
        );
        assert_eq!(
            *node.intent.0.borrow(),
            vec![zenoh_hex_to_zid(PEER_A).expect("a zid")],
            "a close withdraws the peer it names"
        );
    }

    /// Decision D6 — a reset closes once per generation: a retransmission of a
    /// generation already taken, or of an earlier one, closes nothing and says
    /// which generation was taken; a later one closes again.
    #[test]
    fn a_reset_closes_once_per_generation() {
        let node = node(true, vec![fake(PEER_A)]);
        let reset =
            |generation: u64| alloc::format!("@/{ME}/peer/session/reset/{generation}/{PEER_A}");

        let (answered, replies) = ask(&node, &reset(7));
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Resetting { links: 1 })
        );
        assert_eq!(replies[0].1, "{\"verdict\":\"resetting\",\"links\":1}");

        node.directory.0.borrow()[0].ordered.set(false);
        for again in [7, 3] {
            let (answered, replies) = ask(&node, &reset(again));
            assert_eq!(
                answered,
                Answered::Reset(ResetVerdict::Duplicate { last: 7 })
            );
            assert_eq!(replies[0].1, "{\"verdict\":\"duplicate\",\"generation\":7}");
        }
        assert!(
            !node.directory.0.borrow()[0].ordered.get(),
            "a duplicate orders no close"
        );

        let (answered, _) = ask(&node, &reset(8));
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Resetting { links: 1 })
        );

        // A generation taken for a peer the node holds no session with is still
        // taken: its retransmission after the peer is back closes nothing.
        let (answered, _) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/reset/1/{PEER_B}"),
        );
        assert_eq!(answered, Answered::Reset(ResetVerdict::NotFound));
        let (answered, _) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/reset/1/{PEER_B}"),
        );
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Duplicate { last: 1 })
        );
    }

    /// A reset is refused when the authority does not admit it, or when its
    /// generation is not a number, and then takes no generation; a pattern in
    /// the generation is no target at all.
    #[test]
    fn a_reset_is_refused_or_unserved_and_then_takes_no_generation() {
        let node = node(false, vec![fake(PEER_A)]);
        let (answered, _) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/reset/1/{PEER_A}"),
        );
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Refused(RefusedReason::ResetNotPermitted))
        );

        let node = node_for_bad_peer();
        let (answered, _) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/reset/x/{PEER_A}"),
        );
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Refused(RefusedReason::GenerationNotANumber))
        );
        for key in [
            alloc::format!("@/{ME}/peer/session/reset/*/{PEER_A}"),
            alloc::format!("@/{ME}/peer/session/reset/{PEER_A}"),
        ] {
            assert_eq!(ask(&node, &key).0, Answered::Unserved, "{key}");
        }
        assert!(!node.directory.0.borrow()[0].ordered.get());
        let (answered, _) = ask(
            &node,
            &alloc::format!("@/{ME}/peer/session/reset/1/{PEER_A}"),
        );
        assert_eq!(
            answered,
            Answered::Reset(ResetVerdict::Resetting { links: 1 }),
            "the refused and unserved keys took no generation"
        );
    }

    /// The words a querier switches on are one closed set, each its own document.
    #[test]
    fn the_verdict_words_are_the_declared_set() {
        let all = [
            CloseVerdict::Closing { links: 3 },
            CloseVerdict::AlreadyClosed,
            CloseVerdict::NotFound,
            CloseVerdict::Refused(RefusedReason::NotPermitted),
        ];
        let words: Vec<&str> = all.iter().map(CloseVerdict::word).collect();
        assert_eq!(words, CloseVerdict::WORDS);
        for verdict in all {
            let mut text: FixedText<192> = FixedText::new();
            verdict.write_json(&mut text);
            let doc = text.finish().expect("fits");
            assert!(
                doc.starts_with(&alloc::format!("{{\"verdict\":\"{}\"", verdict.word())),
                "{doc}"
            );
            assert_eq!(
                doc.contains("\"links\""),
                matches!(verdict, CloseVerdict::Closing { .. })
            );
            assert_eq!(
                doc.contains("\"reason\""),
                matches!(verdict, CloseVerdict::Refused(_))
            );
        }
        for reason in RefusedReason::ALL {
            assert!(
                !reason.words().contains(['"', '\\']),
                "a reason is written into the JSON as it stands"
            );
        }
        let all = [
            ResetVerdict::Resetting { links: 2 },
            ResetVerdict::AlreadyClosed,
            ResetVerdict::NotFound,
            ResetVerdict::Duplicate { last: 4 },
            ResetVerdict::Refused(RefusedReason::ResetNotPermitted),
        ];
        let words: Vec<&str> = all.iter().map(ResetVerdict::word).collect();
        assert_eq!(words, ResetVerdict::WORDS);
        for verdict in all {
            let mut text: FixedText<192> = FixedText::new();
            verdict.write_json(&mut text);
            let doc = text.finish().expect("fits");
            assert!(
                doc.starts_with(&alloc::format!("{{\"verdict\":\"{}\"", verdict.word())),
                "{doc}"
            );
        }
        let all = [
            StatusVerdict::Status {
                links: SessionLinks::default(),
                intent: false,
                machines: 0,
            },
            StatusVerdict::Refused(RefusedReason::StatusNotPermitted),
        ];
        let words: Vec<&str> = all.iter().map(StatusVerdict::word).collect();
        assert_eq!(words, StatusVerdict::WORDS);
        let all = [
            OpenVerdict::Opening,
            OpenVerdict::Refused(RefusedReason::NoRoom),
        ];
        let words: Vec<&str> = all.iter().map(OpenVerdict::word).collect();
        assert_eq!(words, OpenVerdict::WORDS);
    }

    /// Decision D16 on the heap profile: a query whose link proved no zid is refused whatever the
    /// policy grants, and the sessions are not touched. Red if the heap queries judged the key
    /// alone again, as their authority did before the monitor.
    #[test]
    fn an_unproven_commander_is_refused_on_the_heap_profile() {
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let node = node(true, vec![fake(PEER_A)]);
        let mut out = Recorder::default();
        let answered = node.answer(&query(&key), &mut out);
        assert_eq!(
            answered,
            Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted))
        );
        assert!(!node.directory.0.borrow()[0].ordered.get());
        // The control: the same query from the commander the policy grants closes the session.
        assert_eq!(
            ask(&node, &key).0,
            Answered::Close(CloseVerdict::Closing { links: 1 })
        );
    }

    /// The grants of a heap node, read as its declaration states them: a listed zid commands only
    /// the verbs it is listed for, and a zid on no list commands none. Red if `HeapGrants` granted
    /// a zid every verb it is listed for any one of, or if an unlisted zid passed.
    #[test]
    fn a_listed_zid_commands_only_its_verbs_on_the_heap_profile() {
        let grants = HeapGrants::parse(["1f=status"]).expect("grants");
        let node = LifecycleQueries::new(
            ME,
            "peer",
            grants,
            Table(RefCell::new(vec![fake(PEER_A)])),
            TEST_SEED,
        );
        let reader = crate::credential_identity::zid_from_key_text("1f");
        let stranger = crate::credential_identity::zid_from_key_text("2e");
        let status = alloc::format!("@/{ME}/peer/session/status/{PEER_A}");
        let close = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let asked = |key: &str, requester: Option<Zid>| {
            let mut out = Recorder::default();
            node.answer(&proven(&query(key), requester), &mut out)
        };
        assert!(matches!(
            asked(&status, reader),
            Answered::Status(StatusVerdict::Status { .. })
        ));
        assert_eq!(
            asked(&close, reader),
            Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted))
        );
        assert_eq!(
            asked(&status, stranger),
            Answered::Status(StatusVerdict::Refused(RefusedReason::StatusNotPermitted))
        );
        assert!(!node.directory.0.borrow()[0].ordered.get());
    }

    /// Every decision of the heap queries reaches the host's record, the permit and the refusal,
    /// with the subject, the verb, the peer and the channel. Red if a verdict were reached without
    /// the monitor's record.
    #[test]
    fn the_record_carries_every_decision_of_the_heap_queries() {
        #[derive(Default)]
        struct Kept(RefCell<Vec<Decided>>);
        impl DecisionRecord for Kept {
            fn record(&self, request: &crate::lifecycle_monitor::Request<'_>, decision: Decision) {
                self.0.borrow_mut().push(Decided::of(request, decision));
            }
        }
        let kept = Kept::default();
        let node = node(true, vec![fake(PEER_A)]).with_record(&kept);
        let key = alloc::format!("@/{ME}/peer/session/close/{PEER_A}");
        let mut out = Recorder::default();
        node.answer(&query(&key), &mut out);
        node.answer(&proven(&query(&key), Some(COMMANDER)), &mut out);
        // A key that is no query of this node's reaches no decision.
        node.answer(&query("demo/anything"), &mut out);
        use crate::lifecycle_monitor::{Channel, Detail, Subject};
        let peer = crate::credential_identity::zid_from_key_text(PEER_A);
        assert_eq!(
            *kept.0.borrow(),
            [
                Decided {
                    subject: Subject::Unproven,
                    verb: Verb::Close,
                    peer,
                    detail: Detail::None,
                    channel: Channel::Query,
                    decision: Decision::Deny(Refusal::Unproven),
                },
                Decided {
                    subject: Subject::Verified(COMMANDER),
                    verb: Verb::Close,
                    peer,
                    detail: Detail::None,
                    channel: Channel::Query,
                    decision: Decision::Permit(Grounds::Granted),
                },
            ]
        );
    }

    /// What a case's world is, for the ports of the heap profile: the sessions the directory
    /// holds, and one flag that is both the intent a close withdraws the peer from and the
    /// machine that holds it while it is there.
    #[cfg(feature = "lifecycle-contract")]
    struct World {
        permits: crate::lifecycle_contract::verbs::Permits,
        in_intent: Cell<bool>,
        orders: Cell<u32>,
        table: Table,
    }

    #[cfg(feature = "lifecycle-contract")]
    impl Policy for World {
        fn each_grant(&self, verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
            let granted = match verb {
                Verb::Close => self.permits.close,
                Verb::Reset => self.permits.reset,
                Verb::Status => self.permits.status,
                Verb::Open | Verb::Configure => false,
            };
            if granted {
                visit(Grant {
                    commander: &COMMANDER,
                    key: None,
                });
            }
        }
    }

    #[cfg(feature = "lifecycle-contract")]
    impl SessionDirectory for World {
        fn order_close(&self, peer_zid: &[u8]) -> CloseOrder {
            self.orders.set(self.orders.get() + 1);
            self.table.order_close(peer_zid)
        }
        fn links(&self, peer_zid: &[u8]) -> SessionLinks {
            self.table.links(peer_zid)
        }
    }

    #[cfg(feature = "lifecycle-contract")]
    impl PeerIntent for World {
        fn withdraw(&self, peer_zid: &[u8]) {
            let held = zenoh_hex_to_zid(crate::lifecycle_contract::verbs::HELD).expect("a zid");
            if crate::zid_hex::same_zid(peer_zid, &held) {
                self.in_intent.set(false);
            }
        }
    }

    #[cfg(feature = "lifecycle-contract")]
    impl PeerMachines for World {
        fn each_machine(&self, peer_zid: &[u8], each: &mut dyn FnMut(&MachineReport<'_>)) {
            let held = zenoh_hex_to_zid(crate::lifecycle_contract::verbs::HELD).expect("a zid");
            if self.in_intent.get() && crate::zid_hex::same_zid(peer_zid, &held) {
                each(&MachineReport {
                    endpoint: None,
                    state: "established",
                    cause: None,
                    in_intent: true,
                });
            }
        }
    }

    /// The heap profile conforms to the table of `close`, `reset` and `status` that every
    /// transport of every profile is held to (decision D7), through its in-band queries.
    #[cfg(feature = "lifecycle-contract")]
    #[test]
    fn the_heap_query_conforms_to_the_table_of_every_verb() {
        use crate::lifecycle_contract::verbs::{judge_session, Profile, Request, SESSION_CASES};
        for case in SESSION_CASES {
            let world = World {
                permits: case.world.permits,
                in_intent: Cell::new(case.world.in_intent),
                orders: Cell::new(0),
                table: Table(RefCell::new(
                    (0..case.world.open_links)
                        .map(|_| fake(crate::lifecycle_contract::verbs::HELD))
                        .collect(),
                )),
            };
            let queries = LifecycleQueries::new(ME, "peer", &world, &world, TEST_SEED)
                .with_intent(&world)
                .with_machines(&world);
            let answers: Vec<Option<String>> = case
                .requests
                .iter()
                .map(|request| {
                    let key = match request {
                        Request::Close(peer) => alloc::format!("@/{ME}/peer/session/close/{peer}"),
                        Request::Reset(peer, generation) => {
                            alloc::format!("@/{ME}/peer/session/reset/{generation}/{peer}")
                        }
                        Request::Status(peer) => {
                            alloc::format!("@/{ME}/peer/session/status/{peer}")
                        }
                    };
                    let mut out = Recorder::default();
                    queries.answer(&proven(&query(&key), Some(COMMANDER)), &mut out);
                    out.replies.into_iter().next().map(|(_, body, _)| body)
                })
                .collect();
            let answers: Vec<Option<&str>> = answers.iter().map(Option::as_deref).collect();
            judge_session(case, Profile::Heap, &answers, world.orders.get())
                .unwrap_or_else(|violation| panic!("{violation:?}"));
        }
    }
    /// Decision D17 at the heap profile's entry point: a query that carries a sealed command, as
    /// it reaches a node through a router whose own key no grant names.
    #[cfg(feature = "sealed-commands")]
    mod sealed {
        use super::*;
        use crate::credential_identity::zid_from_key_text;
        use crate::sealed_command::seal::{self, Echo, Freshness};
        use crate::sealed_command::witness::{DigestEs256, DigestSigner};
        use crate::sealed_command::SealedCommands;
        use alloc::vec;

        /// The echo this node drew when it started.
        const BOOT: Echo = [0x5e; 16];
        /// The key of this node's zid, which seals its replies (decision D21).
        const NODE_KEY: DigestSigner = DigestSigner(0x4e);
        /// The commander the grant lists, and one it does not.
        const LISTED: DigestSigner = DigestSigner(0x41);
        const STRANGER: DigestSigner = DigestSigner(0x42);
        /// The zid the link proved: the router's, which no grant names (the test's [`COMMANDER`]).
        const ROUTER: Zid = COMMANDER;

        fn zid_text(zid: &Zid) -> String {
            alloc::format!("{:x}", u128::from_le_bytes(*zid))
        }

        /// This node's zid: the zid of [`NODE_KEY`].
        fn me() -> Zid {
            NODE_KEY.commander()
        }

        /// This node's zid as its keys spell it.
        fn me_text() -> String {
            zid_text(&me())
        }

        fn peer_a() -> Zid {
            zid_from_key_text(PEER_A).expect("a zid")
        }

        /// The sealed commands of this node after a start with [`BOOT`], with the one slot its
        /// grant makes (decision D19), answered under [`NODE_KEY`].
        fn host() -> SealedCommands<DigestEs256, [seal::Slot; 1], DigestSigner> {
            SealedCommands::new(
                me(),
                DigestEs256,
                NODE_KEY,
                Freshness::started(
                    seal::ReplayWindow::granting([seal::Slot::granted(LISTED.commander())]),
                    BOOT,
                ),
            )
            .expect("the key of this node's zid")
        }

        /// A node that grants `close` and `reset` to [`LISTED`] and nothing to the router, holds a
        /// session with [`PEER_A`], and verifies sealed commands with [`host`].
        fn node() -> LifecycleQueries<HeapGrants, Table> {
            let grant = alloc::format!("{}=close,reset", zid_text(&LISTED.commander()));
            LifecycleQueries::new(
                &me_text(),
                "peer",
                HeapGrants::parse([grant.as_str()]).expect("a grant"),
                Table(RefCell::new(vec![fake(PEER_A)])),
                TEST_SEED,
            )
            .with_seal(host())
        }

        fn command(verb: seal::Verb, counter: u64, echo: Option<Echo>) -> seal::Command<'static> {
            seal::Command {
                verb,
                node: me(),
                object: seal::Object::Peer {
                    peer: peer_a(),
                    generation: (verb == seal::Verb::Reset).then_some(3),
                },
                counter,
                echo,
            }
        }

        fn sealed_by(signer: DigestSigner, command: &seal::Command) -> Vec<u8> {
            let (bytes, len) = signer.sealed(command).expect("seals");
            bytes[..len].to_vec()
        }

        /// What a query was answered with: the plain document, or the sealed reply's bytes.
        #[derive(Debug)]
        enum Replied {
            Plain(String),
            Sealed(Vec<u8>),
        }

        impl Replied {
            /// The plain document; a panic for a sealed reply.
            fn plain(&self) -> &str {
                match self {
                    Self::Plain(body) => body,
                    Self::Sealed(_) => panic!("a sealed reply where a plain one was due"),
                }
            }

            /// The sealed reply opened as `by`'s request under `counter`.
            fn open(&self, by: DigestSigner, counter: u64) -> Result<String, seal::SealError> {
                let Self::Sealed(bytes) = self else {
                    panic!("a plain reply where a sealed one was due: {self:?}");
                };
                let request = seal::Request {
                    node: me(),
                    commander: by.commander(),
                    counter,
                };
                let mut scratch = vec![0u8; bytes.len()];
                let reply = seal::open_reply(bytes, &request, &DigestEs256, &mut scratch)?;
                Ok(String::from_utf8(reply.body().to_vec()).expect("a lifecycle reply is text"))
            }

            /// The sealed reply opened as `by`'s request under `counter`; a panic if it does not
            /// open.
            fn opened(&self, by: DigestSigner, counter: u64) -> String {
                self.open(by, counter)
                    .expect("the node's reply to this request")
            }
        }

        /// Ask `key` over a link that proved the router, carrying `attachment`.
        fn ask_with<O: PeerOpener>(
            node: &LifecycleQueries<HeapGrants, Table, NoIntent, NoMachines, O>,
            key: &str,
            attachment: Option<&[u8]>,
        ) -> (Answered, Replied) {
            let view = QueryRef {
                attachment,
                ..QueryRef::new(1, key, QosLevel::DEFAULT)
            };
            let mut out = Recorder::default();
            let answered = node.answer(&proven(&view, Some(ROUTER)), &mut out);
            let mut replied: Vec<Replied> = out
                .replies
                .into_iter()
                .map(|(_, body, _)| Replied::Plain(body))
                .chain(
                    out.sealed
                        .into_iter()
                        .map(|(_, bytes)| Replied::Sealed(bytes)),
                )
                .collect();
            assert_eq!(replied.len(), 1, "one reply to one query: {replied:?}");
            (answered, replied.remove(0))
        }

        fn close_key() -> String {
            alloc::format!("@/{}/peer/session/close/{PEER_A}", me_text())
        }

        fn closed(node: &LifecycleQueries<HeapGrants, Table>) -> bool {
            node.directory.0.borrow()[0].ordered.get()
        }

        /// The case D17 exists for: the router is not listed, so its own query is refused; the
        /// listed commander's sealed close, after the echo a started node asks for, is permitted
        /// and closes the session; the same object sent again is a replay. Every reply to the
        /// sealed commands is sealed to its request (decision D21) and the router's own is plain.
        /// Red if the entry point judged a sealed query as the link's commander, took a counter
        /// without the echo, or answered a verified command with a plain document.
        #[test]
        fn a_listed_commanders_sealed_close_is_permitted_through_an_unlisted_router() {
            let node = node();
            let (answered, replied) = ask_with(&node, &close_key(), None);
            assert_eq!(
                answered,
                Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted)),
                "the router's own query is the router's"
            );
            assert!(replied.plain().contains("\"verdict\":\"refused\""));
            assert!(!closed(&node));

            let first = sealed_by(LISTED, &command(seal::Verb::Close, 1, None));
            let (answered, replied) = ask_with(&node, &close_key(), Some(&first));
            assert_eq!(
                answered,
                Answered::Sealed(SealRefused::EchoRequired { echo: BOOT })
            );
            assert_eq!(
                replied.opened(LISTED, 1),
                alloc::format!(
                    "{{\"verdict\":\"refused\",\"reason\":\"the sealed command must carry this \
                     node's echo\",\"echo\":\"{}\"}}",
                    "5e".repeat(16)
                )
            );
            assert!(!closed(&node), "a challenge closes nothing");

            let repeat = sealed_by(LISTED, &command(seal::Verb::Close, 2, Some(BOOT)));
            let (answered, replied) = ask_with(&node, &close_key(), Some(&repeat));
            assert_eq!(
                answered,
                Answered::Close(CloseVerdict::Closing { links: 1 })
            );
            assert!(
                replied
                    .opened(LISTED, 2)
                    .starts_with("{\"verdict\":\"closing\""),
                "{replied:?}"
            );
            assert!(closed(&node));

            let (answered, replied) = ask_with(&node, &close_key(), Some(&repeat));
            assert_eq!(answered, Answered::Sealed(SealRefused::Replay { last: 2 }));
            assert!(
                replied.opened(LISTED, 2).ends_with(",\"last\":2}"),
                "{replied:?}"
            );
            assert_eq!(
                replied.open(LISTED, 1).err(),
                Some(seal::SealError::BadSignature),
                "the replay's reply answers counter 2 and no other"
            );
        }

        /// A sealed command that fails is refused by name and never judged as the router. One
        /// refused before its signature verified (a flipped byte, a command for another node, bytes
        /// that are no sealed command) is answered plain; one refused after it (another peer or
        /// verb than the key names) is answered sealed to its request (decision D21). Red if a
        /// refusal before the signature verified were sealed, or one after it plain.
        #[test]
        fn a_tampered_or_misdirected_sealed_command_is_refused_by_name() {
            let node = node();
            let mut tampered = sealed_by(LISTED, &command(seal::Verb::Close, 5, Some(BOOT)));
            let last = tampered.len() - 1;
            tampered[last] ^= 0x01;
            let other_peer = sealed_by(
                LISTED,
                &seal::Command {
                    object: seal::Object::Peer {
                        peer: zid_from_key_text(PEER_B).expect("a zid"),
                        generation: None,
                    },
                    ..command(seal::Verb::Close, 6, Some(BOOT))
                },
            );
            let other_verb = sealed_by(LISTED, &command(seal::Verb::Reset, 7, Some(BOOT)));
            let other_node = sealed_by(
                LISTED,
                &seal::Command {
                    node: zid_from_key_text(PEER_B).expect("a zid"),
                    ..command(seal::Verb::Close, 8, Some(BOOT))
                },
            );
            for (attachment, refused, sealed_to) in [
                (tampered, SealRefused::BadSignature, None),
                (other_peer, SealRefused::NotTheRequest, Some(6)),
                (other_verb, SealRefused::NotTheRequest, Some(7)),
                (other_node, SealRefused::WrongNode, None),
                (
                    b"not a sealed command".to_vec(),
                    SealRefused::Malformed,
                    None,
                ),
            ] {
                let (answered, replied) = ask_with(&node, &close_key(), Some(&attachment));
                assert_eq!(answered, Answered::Sealed(refused), "{replied:?}");
                let body = match sealed_to {
                    Some(counter) => replied.opened(LISTED, counter),
                    None => String::from(replied.plain()),
                };
                assert!(body.contains(refused.words()), "{body}");
            }
            assert!(!closed(&node));
        }

        /// A sealed reset names its generation as its key does: the generation of the key and of
        /// the object must agree.
        #[test]
        fn a_sealed_reset_is_held_to_the_generation_its_key_names() {
            let node = node();
            let reset = sealed_by(LISTED, &command(seal::Verb::Reset, 1, Some(BOOT)));
            let other = alloc::format!("@/{}/peer/session/reset/4/{PEER_A}", me_text());
            assert_eq!(
                ask_with(&node, &other, Some(&reset)).0,
                Answered::Sealed(SealRefused::NotTheRequest)
            );
            let named = alloc::format!("@/{}/peer/session/reset/3/{PEER_A}", me_text());
            assert_eq!(
                ask_with(&node, &named, Some(&reset)).0,
                Answered::Reset(ResetVerdict::Resetting { links: 1 })
            );
        }

        /// A verified command of a key no grant names is the monitor's to refuse, each time: the
        /// node holds no slot for it, so it is neither asked for the echo nor given a counter. The
        /// monitor's refusal is sealed to the stranger's request, as every reply to a verified
        /// command is. Red if the window made a slot for a key it was sent, or judged it before the
        /// monitor.
        #[test]
        fn a_sealed_command_no_grant_permits_takes_no_counter() {
            let node = node();
            let stranger = sealed_by(STRANGER, &command(seal::Verb::Close, 1, Some(BOOT)));
            let (answered, replied) = ask_with(&node, &close_key(), Some(&stranger));
            assert_eq!(
                answered,
                Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted))
            );
            assert!(replied
                .opened(STRANGER, 1)
                .starts_with("{\"verdict\":\"refused\""));
            assert!(!closed(&node));
            let again = sealed_by(STRANGER, &command(seal::Verb::Close, 2, None));
            assert_eq!(
                ask_with(&node, &close_key(), Some(&again)).0,
                Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted)),
                "the stranger has no slot here, so no echo is asked of it"
            );
            assert!(!closed(&node));
        }

        /// A node given no verifier refuses a query that carries an attachment, even from a link
        /// its grants name: the attachment is a claim, and an unverified claim is no command. The
        /// refusal is plain: nothing was verified to bind it to.
        #[test]
        fn a_node_with_no_verifier_refuses_an_attachment_even_from_a_listed_link() {
            let grant = alloc::format!("{}=close", zid_text(&ROUTER));
            let node: LifecycleQueries<HeapGrants, Table> = LifecycleQueries::new(
                &me_text(),
                "peer",
                HeapGrants::parse([grant.as_str()]).expect("a grant"),
                Table(RefCell::new(vec![fake(PEER_A)])),
                TEST_SEED,
            );
            let sealed = sealed_by(LISTED, &command(seal::Verb::Close, 1, Some(BOOT)));
            let (answered, replied) = ask_with(&node, &close_key(), Some(&sealed));
            assert_eq!(answered, Answered::Sealed(SealRefused::NotVerified));
            assert!(replied.plain().contains(SealRefused::NotVerified.words()));
            assert!(!closed(&node));
            assert_eq!(
                ask_with(&node, &close_key(), None).0,
                Answered::Close(CloseVerdict::Closing { links: 1 }),
                "CONTROL: the same link without the attachment is its grant"
            );
        }

        /// A node that verifies sealed commands holds the key of its zid: the sealed commands are
        /// not made with a key of another zid (decision D21). Red if a node could verify commands
        /// it cannot answer under the key its commanders hold it to.
        #[test]
        fn sealed_commands_are_not_made_without_the_key_of_the_nodes_zid() {
            let made = SealedCommands::new(
                me(),
                DigestEs256,
                LISTED,
                Freshness::started(
                    seal::ReplayWindow::granting([seal::Slot::granted(LISTED.commander())]),
                    BOOT,
                ),
            );
            assert_eq!(made.err(), Some(seal::SealError::WrongNode));
        }
    }
}
