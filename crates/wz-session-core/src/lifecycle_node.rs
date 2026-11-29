// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The contract of decision D7, `docs/session-lifecycle-intent.md`, for every verb: a node is
//! asked to open, close or reset a session with a peer, or to report what it holds for one, and
//! answers in the words of [`crate::lifecycle_wire`].
//!
//! The transports differ only in what feeds the function here: a query the node serves
//! (in-band), a line an agent writes to the node's control channel (out-of-band), or, for the
//! open verb, nothing at run time because the build declared the peers.
//! [`lifecycle_verdict`] is
//! the one place that turns a [`Command`] into a verdict and a
//! document, so no transport owns a
//! copy of the semantics: the order of checks, the spelling of the peer and the words are the
//! same on every one.
//!
//! The order of checks is the same for every verb, and it is written once: the decision of the
//! reference monitor ([`crate::lifecycle_monitor`], decision D16) on the request, then the
//! spelling of the peer, then (for a reset) the spelling of the generation, then the effect. A
//! refusal therefore never touches the node, and a node that does not permit a verb says so
//! whatever else is wrong with the request.
//!
//! The function writes through any text sink and holds nothing, so a node with no allocator calls
//! it as the heap profile does. What a node holds is behind one port,
//! [`LifecycleNode`], and
//! what it costs a node to hold it is that node's own.

use crate::credential_identity::{zid_from_key_text, CREDENTIAL_ZID_BYTES};
use crate::lifecycle_monitor::{Asker, Monitor, Object, Request, ValueDigest};
use crate::lifecycle_wire::{
    CloseOrder, CloseVerdict, ConfigureOutcome, ConfigureRefusal, ConfigureVerdict, MachineReport,
    OpenMode, OpenOutcome, OpenVerdict, RefusedReason, ResetVerdict, SessionLinks, StatusVerdict,
};
use crate::text_out::TextOut;

/// A zid in the sixteen-byte form: the little-endian bytes of the id, as a key spells it.
pub type Zid = [u8; CREDENTIAL_ZID_BYTES];

/// One of the verbs a node may serve, for the node to say which it permits.
///
/// Five permissions rather than one, because "may be asked to hold a peer", "may close every
/// session", "may cycle a session", "may learn which peers the node holds" and "may write the
/// node's configuration" are permissions a policy can mean to grant apart (least privilege, and a
/// node refuses by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Hold a peer by its zid.
    Open,
    /// End the sessions with a peer and take it out of the intent.
    Close,
    /// End the sessions with a peer once per generation and leave the intent.
    Reset,
    /// Read what the node holds for a peer.
    Status,
    /// Write a key of the node's own configuration. Its object is the node and the key written,
    /// not a peer: a write that arrives as a sample asks the monitor for it directly, and a sealed
    /// write arrives as the lifecycle command [`Command::Configure`] (decision D22).
    Configure,
}

/// Who asks a verb of the node (decision D12): the authority is a function of the commander, per
/// verb, and a node refuses by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commander<'a> {
    /// The owner of the node's control pipe. The process that starts a node owns the pipe, and a
    /// pipe proves no zid, so what this commander may do is the node's own statement about its
    /// pipe and not a list of zids.
    Pipe,
    /// A peer whose link's key proved this zid (decision D1): a commander a list of zids names.
    Verified(&'a Zid),
    /// The commander a sealed command proved (decision D17): the zid of the key the command was
    /// signed with, which the node verified whatever channel carried it. Judged by the same lists
    /// as [`Self::Verified`].
    Sealed(&'a Zid),
    /// Nobody shown: the link proved no zid (a link nothing protects, or a query of this very
    /// node), and a zid the sender claims proves nothing. Never permitted by a list.
    Unproven,
}

impl<'a> Commander<'a> {
    /// The commander of a query that arrived from `requester`
    /// ([`crate::query_sink::QueryView::requester`]): the zid the link proved, or nobody shown.
    pub const fn of_requester(requester: Option<&'a Zid>) -> Self {
        match requester {
            Some(zid) => Self::Verified(zid),
            None => Self::Unproven,
        }
    }
}

/// One request, as a transport reads it: the peer and the generation are the text the transport
/// carried, and [`lifecycle_verdict`] reads them, so that no transport spells a zid its own way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command<'a> {
    /// Hold the peer.
    Open {
        /// The peer, spelled as a key carries a zid.
        peer: &'a str,
        /// Dial it, or wait for its own session (decision D10).
        mode: OpenMode,
    },
    /// Close every session with the peer and withdraw it from the intent.
    Close {
        /// The peer, spelled as a key carries a zid.
        peer: &'a str,
    },
    /// Close every session with the peer once for `generation`.
    Reset {
        /// The peer, spelled as a key carries a zid.
        peer: &'a str,
        /// The generation, as the text the request carried.
        generation: &'a str,
    },
    /// Read what the node holds for the peer.
    Status {
        /// The peer, spelled as a key carries a zid.
        peer: &'a str,
    },
    /// Write `value` to the key `key` of the node's configuration (decision D22): a sealed write,
    /// whose command signs the key and the SHA-256 of the value, carried as the request's payload.
    Configure {
        /// The key written, as the write names it.
        key: &'a str,
        /// The value written.
        value: &'a [u8],
    },
}

/// What the node did with a generation a reset carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generation {
    /// No generation of this peer as late as this one was taken before; this one is now the
    /// latest, and the reset runs.
    Taken,
    /// A reset of this generation or a later one was already taken, so this is a retransmission.
    Duplicate {
        /// The latest generation taken for the peer.
        last: u64,
    },
    /// The node has no room to remember this peer's generations, so it cannot promise a
    /// retransmission closes nothing and takes no request that carries one. Never a heap node.
    NoRoom,
}

/// What a node holds and does, as the verbs ask it: the port of [`lifecycle_verdict`].
///
/// A port for the reason the heap profile's ports are: the sessions, the machines and the record
/// of generations live with the host, which this crate cannot name. Each method is one effect or
/// one read, and none judges a request or spells a zid: the monitor judges, and the function
/// spells, each written once.
pub trait LifecycleNode {
    /// Whether the node has `verb` at all: whether the build compiled it in. A verb the node does
    /// not bind is served by no transport and listed in no capability document, and a node that
    /// does not bind a verb permits none of it (the monitor refuses it as not bound), so it is
    /// refused by name if it is asked anyway. Not a permit: a node that binds a verb still refuses a
    /// caller its policy does not grant it to.
    fn binds(&self, _verb: Verb) -> bool {
        true
    }

    /// The node's reference monitor (decision D16): its policy, as data, and the record every
    /// decision on it is written to. Asked first, so a request it refuses asks the node nothing
    /// else.
    fn monitor(&self) -> Monitor<'_>;

    /// Ask the node to hold the peer, by dialling it or, in the passive mode, by waiting for its
    /// own session (decision D10). Accepted, not completed: how the dial ends is read in the
    /// status. Asking again for a peer already held changes nothing and is accepted again.
    fn open(&self, peer: &Zid, mode: OpenMode) -> OpenOutcome;

    /// Take the peer out of the node's intent: no machine dials it again until an open or a
    /// configuration edit names it again.
    fn withdraw(&self, peer: &Zid);

    /// Order every session with the peer closed, and say how many links this ordered and how
    /// many had been ordered already.
    fn order_close(&self, peer: &Zid) -> CloseOrder;

    /// Take `generation` as the latest of the peer, unless one as late was taken (decision D6;
    /// the duplicate suppression of at-most-once calls, Birrell and Nelson, 1984).
    fn take_generation(&self, peer: &Zid, generation: u64) -> Generation;

    /// The links of the sessions with the peer, read without changing them.
    fn links(&self, peer: &Zid) -> SessionLinks;

    /// Call `read` once with every machine that holds the peer. The rows are lent for the call,
    /// so a node that keeps them in a table of fixed size lends a slice of its own stack.
    fn read_machines(&self, peer: &Zid, read: &mut dyn FnMut(&[MachineReport<'_>]));

    /// Write `value` to the key `key` of the node's configuration, through the path the node
    /// applies an admin write by. Asked only once the monitor has permitted the write. A node that
    /// writes no configuration this way does not bind [`Verb::Configure`], so the monitor refuses
    /// the write before this is asked; it refuses the value all the same.
    fn configure(&self, _key: &str, _value: &[u8]) -> ConfigureOutcome {
        ConfigureOutcome::ValueRefused
    }
}

/// What [`lifecycle_verdict`] decided, for a caller that counts or reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The verdict on an open.
    Open(OpenVerdict),
    /// The verdict on a close.
    Close(CloseVerdict),
    /// The verdict on a reset.
    Reset(ResetVerdict),
    /// The verdict on a status read.
    Status(StatusVerdict),
    /// The verdict on a write of the configuration.
    Configure(ConfigureVerdict),
}

/// Decide `command` on `node`, asked by `asker`, and write the reply document into `out`.
///
/// The one place the lifecycle contract is written: the monitor's decision, the spelling, then the
/// effect, in that order for every verb. The words are `lifecycle_wire`'s.
pub fn lifecycle_verdict<N, W>(
    node: &N,
    command: Command<'_>,
    asker: Asker<'_>,
    out: &mut W,
) -> Verdict
where
    N: LifecycleNode + ?Sized,
    W: TextOut + ?Sized,
{
    match command {
        Command::Open { peer, mode } => {
            let verdict = open_verdict(node, peer, mode, asker);
            verdict.write_json(out);
            Verdict::Open(verdict)
        }
        Command::Close { peer } => {
            let verdict = close(node, peer, asker);
            verdict.write_json(out);
            Verdict::Close(verdict)
        }
        Command::Reset { peer, generation } => {
            let verdict = reset(node, peer, generation, asker);
            verdict.write_json(out);
            Verdict::Reset(verdict)
        }
        Command::Status { peer } => Verdict::Status(status(node, peer, asker, out)),
        Command::Configure { key, value } => {
            let verdict = configure(node, key, value, asker);
            verdict.write_json(out);
            Verdict::Configure(verdict)
        }
    }
}

/// Configure: the monitor judges the write by the node and the key written, and records the
/// digest of the value (decision D22); a permitted write is applied by the node's own path.
fn configure<N: LifecycleNode + ?Sized>(
    node: &N,
    key: &str,
    value: &[u8],
    asker: Asker<'_>,
) -> ConfigureVerdict {
    let digest = value_digest(value);
    let request = Request::write(asker, key, &digest);
    if !node
        .monitor()
        .decide(node.binds(Verb::Configure), &request)
        .permits()
    {
        return ConfigureVerdict::Refused(ConfigureRefusal::NotPermitted);
    }
    ConfigureVerdict::of(node.configure(key, value))
}

/// The SHA-256 of a written value, as a sealed write signs it and the record keeps it.
pub fn value_digest(value: &[u8]) -> ValueDigest {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(value);
    let mut out = [0u8; 32];
    for (into, byte) in out.iter_mut().zip(digest.iter()) {
        *into = *byte;
    }
    out
}

/// Whether the node's monitor permits `verb` on `peer` (and a reset's `generation`) to `asker`:
/// the request every verb is judged as, decided and recorded before anything else is read.
fn permitted<N: LifecycleNode + ?Sized>(
    node: &N,
    verb: Verb,
    peer: &str,
    generation: Option<&str>,
    asker: Asker<'_>,
) -> bool {
    let request = Request {
        subject: asker.commander,
        verb,
        object: Object {
            peer,
            generation,
            key: asker.key,
            digest: None,
        },
        channel: asker.channel,
    };
    node.monitor().decide(node.binds(verb), &request).permits()
}

/// Open: the peer joins the intent and the node's machine connects. A peer already held is
/// unchanged, so a retransmission is safe.
///
/// Public so that a node which binds only this verb (the fixed-memory in-band query asks nothing
/// else) decides it with the same function, and no profile owns a copy of the order of checks.
pub fn open_verdict<N: LifecycleNode + ?Sized>(
    node: &N,
    peer: &str,
    mode: OpenMode,
    asker: Asker<'_>,
) -> OpenVerdict {
    if !permitted(node, Verb::Open, peer, None, asker) {
        return OpenVerdict::Refused(RefusedReason::OpenNotPermitted);
    }
    match zid_from_key_text(peer) {
        Some(peer) => OpenVerdict::of(node.open(&peer, mode)),
        None => OpenVerdict::Refused(RefusedReason::PeerNotAZid),
    }
}

/// Close: the peer leaves the intent, and every session with it is ordered closed. Withdrawn
/// first, so a session that ends before the withdrawal reaches the node's machines is not dialled
/// again for long: the machine that took the loss is stopped where it waits.
fn close<N: LifecycleNode + ?Sized>(node: &N, peer: &str, asker: Asker<'_>) -> CloseVerdict {
    if !permitted(node, Verb::Close, peer, None, asker) {
        return CloseVerdict::Refused(RefusedReason::NotPermitted);
    }
    let Some(peer) = zid_from_key_text(peer) else {
        return CloseVerdict::Refused(RefusedReason::PeerNotAZid);
    };
    node.withdraw(&peer);
    CloseVerdict::of(node.order_close(&peer))
}

/// Reset: every session with the peer is ordered closed once for the generation, and the intent
/// is left as it is, so a peer the node should hold is connected again. A generation no later
/// than the latest taken for the peer is a retransmission and closes nothing. The generation is
/// taken before the close is ordered: a close the node could not carry out (no session) is still
/// this generation's, so a retransmission after the peer is back does not close it.
fn reset<N: LifecycleNode + ?Sized>(
    node: &N,
    peer: &str,
    generation: &str,
    asker: Asker<'_>,
) -> ResetVerdict {
    if !permitted(node, Verb::Reset, peer, Some(generation), asker) {
        return ResetVerdict::Refused(RefusedReason::ResetNotPermitted);
    }
    let Some(peer) = zid_from_key_text(peer) else {
        return ResetVerdict::Refused(RefusedReason::PeerNotAZid);
    };
    let Ok(generation) = generation.parse::<u64>() else {
        return ResetVerdict::Refused(RefusedReason::GenerationNotANumber);
    };
    match node.take_generation(&peer, generation) {
        Generation::Duplicate { last } => ResetVerdict::Duplicate { last },
        Generation::NoRoom => ResetVerdict::Refused(RefusedReason::NoRoom),
        Generation::Taken => ResetVerdict::of(node.order_close(&peer)),
    }
}

/// Status: the links of the sessions with the peer and each machine that holds it, written into
/// `out`. Reads only: nothing here changes a session, a machine or the intent.
fn status<N, W>(node: &N, peer: &str, asker: Asker<'_>, out: &mut W) -> StatusVerdict
where
    N: LifecycleNode + ?Sized,
    W: TextOut + ?Sized,
{
    let refused = |reason: RefusedReason, out: &mut W| {
        let verdict = StatusVerdict::Refused(reason);
        verdict.write_json(out, &[]);
        verdict
    };
    if !permitted(node, Verb::Status, peer, None, asker) {
        return refused(RefusedReason::StatusNotPermitted, out);
    }
    let Some(peer) = zid_from_key_text(peer) else {
        return refused(RefusedReason::PeerNotAZid, out);
    };
    let links = node.links(&peer);
    // The document opens with the intent and the count, and both are read from the rows it
    // lists, in the one call that lends them.
    let mut read = None;
    node.read_machines(&peer, &mut |machines| {
        let verdict = StatusVerdict::of(links, machines);
        verdict.write_json(out, machines);
        read = Some(verdict);
    });
    // A node that lent no rows holds no machine for the peer.
    read.unwrap_or_else(|| {
        let verdict = StatusVerdict::of(links, &[]);
        verdict.write_json(out, &[]);
        verdict
    })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::text_out::FixedText;
    use core::cell::{Cell, RefCell};
    use std::vec::Vec;

    use crate::lifecycle_monitor::{Decision, DecisionRecord, Grant, Policy};

    /// The zid a test's link proved.
    const PROVEN: Zid = [0x2f; CREDENTIAL_ZID_BYTES];

    /// A node that records what it was asked, in order. Its policy grants a verb it permits to
    /// the pipe and to [`PROVEN`], and it keeps every decision its monitor makes.
    struct Recording {
        permit: [bool; 5],
        taken: Cell<Generation>,
        asked: RefCell<Vec<&'static str>>,
        /// Each decision of the monitor, as the verb, the commander's word and whether it permits.
        decided: RefCell<Vec<(Verb, std::string::String, bool)>>,
    }

    impl Policy for Recording {
        fn pipe_commands(&self, verb: Verb) -> bool {
            self.permit[verb as usize]
        }
        fn each_grant(&self, verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
            if self.permit[verb as usize] {
                visit(Grant {
                    commander: &PROVEN,
                    key: None,
                });
            }
        }
    }

    impl DecisionRecord for Recording {
        fn record(&self, request: &Request<'_>, decision: Decision) {
            self.decided.borrow_mut().push((
                request.verb,
                std::format!("{}", request.subject),
                decision.permits(),
            ));
        }
    }

    impl Recording {
        fn new(permit: bool) -> Self {
            Self {
                permit: [permit; 5],
                taken: Cell::new(Generation::Taken),
                asked: RefCell::new(Vec::new()),
                decided: RefCell::new(Vec::new()),
            }
        }
        fn note(&self, what: &'static str) {
            self.asked.borrow_mut().push(what);
        }
    }

    impl LifecycleNode for Recording {
        fn monitor(&self) -> Monitor<'_> {
            Monitor::new(self, self)
        }
        fn open(&self, _peer: &Zid, mode: OpenMode) -> OpenOutcome {
            self.note(match mode {
                OpenMode::Dial => "open",
                OpenMode::Passive => "open_passive",
            });
            OpenOutcome::Accepted
        }
        fn withdraw(&self, _peer: &Zid) {
            self.note("withdraw");
        }
        fn order_close(&self, _peer: &Zid) -> CloseOrder {
            self.note("order_close");
            CloseOrder {
                newly_ordered: 1,
                already_ordered: 0,
            }
        }
        fn take_generation(&self, _peer: &Zid, _generation: u64) -> Generation {
            self.note("take_generation");
            self.taken.get()
        }
        fn links(&self, _peer: &Zid) -> SessionLinks {
            self.note("links");
            SessionLinks::default()
        }
        fn read_machines(&self, _peer: &Zid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
            self.note("read_machines");
            read(&[]);
        }
        fn configure(&self, key: &str, value: &[u8]) -> ConfigureOutcome {
            self.note("configure");
            if !key.starts_with("@/a1b2/") {
                return ConfigureOutcome::NotThisNode;
            }
            if value.is_empty() {
                ConfigureOutcome::ValueRefused
            } else {
                ConfigureOutcome::Written
            }
        }
    }

    /// A write of the configuration is decided as every verb is: the monitor first, by the key
    /// written, then the node's write path, whose outcome is the verdict. Red if the write path
    /// were asked before or without a permit, or its outcome were answered as another.
    #[test]
    fn a_write_is_judged_then_written_by_the_nodes_path() {
        const KEY: &str = "@/a1b2/peer/config/connect/endpoints";
        let refusing = Recording::new(false);
        let (verdict, doc) = run(
            &refusing,
            Command::Configure {
                key: KEY,
                value: b"[]",
            },
        );
        assert_eq!(
            verdict,
            Verdict::Configure(ConfigureVerdict::Refused(ConfigureRefusal::NotPermitted))
        );
        assert_eq!(
            doc,
            "{\"verdict\":\"refused\",\"reason\":\"this node does not permit writing that key of \
             its configuration\"}"
        );
        assert!(refusing.asked.borrow().is_empty());
        assert_eq!(
            refusing.decided.borrow().as_slice(),
            [(Verb::Configure, std::string::String::from("pipe"), false)]
        );

        let writing = Recording::new(true);
        for (key, value, verdict) in [
            (KEY, &b"[]"[..], ConfigureVerdict::Configured),
            (
                KEY,
                &b""[..],
                ConfigureVerdict::Refused(ConfigureRefusal::ValueRefused),
            ),
            (
                "@/c3d4/peer/config/connect/endpoints",
                &b"[]"[..],
                ConfigureVerdict::Refused(ConfigureRefusal::NotThisNode),
            ),
        ] {
            assert_eq!(
                run(&writing, Command::Configure { key, value }).0,
                Verdict::Configure(verdict),
                "{key}"
            );
        }
        assert_eq!(writing.asked.borrow().len(), 3);
        let (_, doc) = run(
            &writing,
            Command::Configure {
                key: KEY,
                value: b"[]",
            },
        );
        assert_eq!(doc, "{\"verdict\":\"configured\"}");
    }

    fn run(node: &Recording, command: Command<'_>) -> (Verdict, std::string::String) {
        run_as(node, command, Commander::Pipe)
    }

    fn run_as(
        node: &Recording,
        command: Command<'_>,
        commander: Commander<'_>,
    ) -> (Verdict, std::string::String) {
        let mut text: FixedText<256> = FixedText::new();
        let asker = Asker {
            commander,
            ..Asker::PIPE
        };
        let verdict = lifecycle_verdict(node, command, asker, &mut text);
        (
            verdict,
            std::string::String::from(text.finish().expect("fits")),
        )
    }

    const EVERY: [fn(&str) -> Command<'_>; 4] = [
        |peer| Command::Open {
            peer,
            mode: OpenMode::Dial,
        },
        |peer| Command::Close { peer },
        |peer| Command::Reset {
            peer,
            generation: "1",
        },
        |peer| Command::Status { peer },
    ];

    #[test]
    fn a_node_that_does_not_permit_a_verb_is_asked_nothing_whatever_else_is_wrong() {
        for command in EVERY {
            let node = Recording::new(false);
            // A peer that spells no zid: the permit is read before the spelling.
            let (_, doc) = run(&node, command("01"));
            assert!(doc.contains("does not permit"), "{doc}");
            assert!(node.asked.borrow().is_empty());
        }
    }

    #[test]
    fn a_peer_that_spells_no_zid_is_refused_before_the_node_is_asked() {
        for command in EVERY {
            let node = Recording::new(true);
            let (_, doc) = run(&node, command("01"));
            assert_eq!(
                doc,
                "{\"verdict\":\"refused\",\"reason\":\"the last chunk of the key is not a zid\"}"
            );
            assert!(node.asked.borrow().is_empty());
        }
    }

    #[test]
    fn each_permit_is_its_own() {
        for (granted, verb) in [Verb::Open, Verb::Close, Verb::Reset, Verb::Status]
            .into_iter()
            .enumerate()
        {
            let mut node = Recording::new(false);
            node.permit[granted] = true;
            for (at, command) in EVERY.into_iter().enumerate() {
                let (_, doc) = run(&node, command("1"));
                assert_eq!(
                    doc.contains("does not permit"),
                    at != granted,
                    "{verb:?} granted, command {at}: {doc}"
                );
            }
        }
    }

    /// Decisions D12 and D16: the monitor is asked about the commander of every verb, once, first,
    /// whoever the commander is, and records what it decided. A commander nobody shown is refused
    /// even by a node whose policy grants every verb, and a refused request asks the node nothing.
    /// A sealed command's commander is refused too when the node's monitor holds no admission to
    /// take its counter (decision D17): the entry point that verified it gives one.
    /// Red if `lifecycle_verdict` read the node before the monitor or skipped the record.
    #[test]
    fn the_monitor_decides_every_verb_about_the_commander() {
        let verified = "link:2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f";
        for (commander, word, permits) in [
            (Commander::Pipe, "pipe", true),
            (Commander::Verified(&PROVEN), verified, true),
            (
                Commander::Sealed(&PROVEN),
                "sealed:2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f",
                false,
            ),
            (Commander::Unproven, "nobody", false),
        ] {
            for (verb, command) in [Verb::Open, Verb::Close, Verb::Reset, Verb::Status]
                .into_iter()
                .zip(EVERY)
            {
                let node = Recording::new(true);
                run_as(&node, command("1"), commander);
                assert_eq!(
                    *node.decided.borrow(),
                    [(verb, std::string::String::from(word), permits)],
                    "{verb:?} as {word}"
                );
                if !permits {
                    assert!(node.asked.borrow().is_empty(), "{verb:?} as {word}");
                }
            }
        }
        assert_eq!(
            Commander::of_requester(Some(&PROVEN)),
            Commander::Verified(&PROVEN)
        );
        assert_eq!(Commander::of_requester(None), Commander::Unproven);
    }

    /// Decision D10: an open carries its mode to the node, and a passive open has the same permit
    /// and the same spelling as any other.
    #[test]
    fn an_open_carries_its_mode_to_the_node() {
        for (mode, said) in [
            (OpenMode::Dial, "open"),
            (OpenMode::Passive, "open_passive"),
        ] {
            let node = Recording::new(true);
            let (verdict, doc) = run(&node, Command::Open { peer: "1", mode });
            assert_eq!(verdict, Verdict::Open(OpenVerdict::Opening));
            assert_eq!(doc, "{\"verdict\":\"opening\"}");
            assert_eq!(*node.asked.borrow(), [said]);
        }
        let node = Recording::new(false);
        let (_, doc) = run(
            &node,
            Command::Open {
                peer: "1",
                mode: OpenMode::Passive,
            },
        );
        assert!(doc.contains("does not permit"), "{doc}");
        assert!(node.asked.borrow().is_empty());
    }

    #[test]
    fn a_close_withdraws_before_it_orders_and_a_reset_never_withdraws() {
        let node = Recording::new(true);
        run(&node, Command::Close { peer: "1" });
        assert_eq!(*node.asked.borrow(), ["withdraw", "order_close"]);
        let node = Recording::new(true);
        let (verdict, _) = run(
            &node,
            Command::Reset {
                peer: "1",
                generation: "7",
            },
        );
        assert_eq!(
            verdict,
            Verdict::Reset(ResetVerdict::Resetting { links: 1 })
        );
        assert_eq!(*node.asked.borrow(), ["take_generation", "order_close"]);
    }

    #[test]
    fn a_generation_is_read_after_the_peer_and_a_duplicate_closes_nothing() {
        let node = Recording::new(true);
        let (_, doc) = run(
            &node,
            Command::Reset {
                peer: "1",
                generation: "x",
            },
        );
        assert!(doc.contains("generation chunk"), "{doc}");
        assert!(node.asked.borrow().is_empty());

        node.taken.set(Generation::Duplicate { last: 5 });
        let (_, doc) = run(
            &node,
            Command::Reset {
                peer: "1",
                generation: "3",
            },
        );
        assert_eq!(doc, "{\"verdict\":\"duplicate\",\"generation\":5}");
        assert_eq!(*node.asked.borrow(), ["take_generation"]);

        node.taken.set(Generation::NoRoom);
        let (verdict, _) = run(
            &node,
            Command::Reset {
                peer: "1",
                generation: "3",
            },
        );
        assert_eq!(
            verdict,
            Verdict::Reset(ResetVerdict::Refused(RefusedReason::NoRoom))
        );
    }

    #[test]
    fn a_status_reads_and_changes_nothing() {
        let node = Recording::new(true);
        let (verdict, doc) = run(&node, Command::Status { peer: "1" });
        assert_eq!(
            doc,
            "{\"verdict\":\"status\",\"links\":{\"open\":0,\"closing\":0},\"intent\":false,\
             \"machines\":[]}"
        );
        assert!(matches!(
            verdict,
            Verdict::Status(StatusVerdict::Status { .. })
        ));
        assert_eq!(*node.asked.borrow(), ["links", "read_machines"]);
    }
}
