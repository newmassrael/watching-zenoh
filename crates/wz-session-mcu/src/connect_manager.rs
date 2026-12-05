// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2830 (§5.23 `adminspace-write`) — the MCU node holds a session with every
//! endpoint its connection control names, and re-dials the ones that drop.
//!
//! The control is an [`EndpointSource`]: `ConnectControl` (`adminspace-write`) is what a host
//! writes, `StaticEndpoints` is what an image was built with; this module is
//! what makes either mean something. [`crate::connect_manager::ConnectManager`]
//! is ticked by the firmware's main loop. On every tick it
//!
//! 1. notices a new generation on the control and reconciles: an endpoint no
//!    longer named is hung up, a new one is dialled at once;
//! 2. notices a session that has come up or has ended, and tells its endpoint's
//!    machine; and
//! 3. dials whatever is due.
//!
//! Each endpoint is a peer of the connection machine of decision D5 of
//! `docs/session-lifecycle-intent.md`, and the manager is that machine's host on this
//! profile, as the face loop of an AP node is on its own. What both do for a
//! machine (which face a dial opened, which timer is still its peer's, when to
//! start a schedule over) is written once, in `wz_session_core::peer_planner`;
//! what is this profile's is here: the rows in the order the list named them, the
//! session each holds, the moment its next dial is due, and the endpoints the build
//! cannot dial, which the machine knows as a peer with no candidate (`NoLocator`).
//!
//! The waits are upstream's `connect.retry` schedule, from the one
//! transcription the AP uses too (`wz_session_core::retry_period`): 1 s, 2 s,
//! 4 s, then 4 s, growing while a dial keeps failing. A session that had been
//! ESTABLISHED and then dropped starts the schedule again from its first wait,
//! because upstream builds a fresh period per outage.
//!
//! The dialling itself is behind [`crate::connect_manager::Dialer`], so the
//! bookkeeping above is decided (and tested) without a network. The dialer that
//! opens a session over a network stack is `crate::dial::UdpDialer`.
//!
//! An endpoint this build cannot dial at all (a scheme it has no link for, an
//! address it cannot parse) is REFUSED rather than retried: retrying cannot
//! change the answer, and a hot loop of doomed dials is the one thing the
//! schedule exists to prevent. It is tried again only when the list is
//! written again, since that is the only event that can change it.

use core::convert::Infallible;

#[cfg(any(
    feature = "lifecycle-verbs",
    all(feature = "adminspace-fixed", feature = "session-slot")
))]
use crate::decision_log::{DecisionLog, DECISION_ROWS};
use heapless::Vec as FixedVec;
use wz_session_core::bounded::BoundedVec;
use wz_session_core::caps::{self, MAX_PEER_NODES};
use wz_session_core::connect_endpoints::{group_len, ConnectEndpoints, ConnectEntry, EndpointText};
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
#[cfg(any(
    feature = "lifecycle-verbs",
    all(feature = "adminspace-fixed", feature = "session-slot")
))]
use wz_session_core::lifecycle_monitor::{Grant, Monitor, Policy};
#[cfg(any(
    feature = "lifecycle-verbs",
    all(feature = "adminspace-fixed", feature = "session-slot")
))]
use wz_session_core::lifecycle_node::Verb;
#[cfg(feature = "lifecycle-verbs")]
use wz_session_core::lifecycle_node::{Generation, LifecycleNode, Zid};
#[cfg(feature = "lifecycle-verbs")]
use wz_session_core::lifecycle_wire::{CloseOrder, MachineReport, SessionLinks};
use wz_session_core::lifecycle_wire::{OpenMode, OpenOutcome};
use wz_session_core::locator_directory::{
    DirectoryRefusal, DirectoryZid, Lifetime, LocatorDirectory, LocatorSource,
};
use wz_session_core::peer_connection::PeerConnectionState;
use wz_session_core::peer_planner::{DialEnd, PeerAction, PeerPlanner, PeerPorts};
use wz_session_core::retry_period::{FixedRetryPeriod, ZenohDefaultRetry};

/// Where a [`ConnectManager`] reads the endpoints it should hold sessions with.
///
/// The manager used to read `admin_host::ConnectControl` only, the list a host writes at
/// runtime, which made every node that dials an admin node. A firmware that dials a router it was
/// built to know has no list to write: it names the endpoints once. Both are sources.
pub trait EndpointSource {
    /// The generation of the list, which moves whenever the list does. The manager asks this
    /// every tick and takes the list only when it has moved, so an idle node copies nothing.
    fn generation(&self) -> u32;

    /// The list and the generation it was read at.
    fn endpoints(&self) -> (u32, ConnectEndpoints);
}

/// Endpoints fixed when the image is built: `udp/192.168.100.1:7447`, once, for the life of the
/// node. A `static` of this type is checked at compile time (an endpoint over `MAX_LOCATOR_LEN`
/// bytes, or more than `MAX_STATIC_CONNECT` of them, does not build), so the list the manager
/// reads can never be the truncation of the one the image was written with.
pub struct StaticEndpoints {
    list: &'static [&'static str],
}

impl StaticEndpoints {
    /// The endpoints the node holds sessions with, in the order it dials them.
    pub const fn new(list: &'static [&'static str]) -> Self {
        assert!(
            list.len() <= caps::MAX_STATIC_CONNECT,
            "more endpoints than the node holds rows for"
        );
        let mut rest = list;
        while let [endpoint, tail @ ..] = rest {
            assert!(
                endpoint.len() <= caps::MAX_LOCATOR_LEN,
                "an endpoint longer than a locator row"
            );
            rest = tail;
        }
        Self { list }
    }
}

impl EndpointSource for StaticEndpoints {
    fn generation(&self) -> u32 {
        0
    }

    fn endpoints(&self) -> (u32, ConnectEndpoints) {
        let mut out = ConnectEndpoints::new();
        for text in self.list {
            let mut endpoint = EndpointText::new();
            // `new` checked the length, so neither push can refuse.
            let _ = endpoint.push_str(text);
            let _ = out.push(ConnectEntry::single(endpoint));
        }
        (0, out)
    }
}

pub use wz_session_core::transport_refusal::DialRefused;

/// Why a dial did not start a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialFailed {
    /// This endpoint can never be dialled by this build; not retried.
    Refused(DialRefused),
    /// The node could not afford a session right now (no socket, no
    /// buffer). Counted as a failed attempt of the same outage, so the
    /// endpoint waits its next period, as a dial that never answered would.
    Exhausted,
    /// The other end did not take the link (a TCP connection refused or
    /// unreachable). A failed attempt of the same outage, as `Exhausted` is:
    /// the endpoint waits its next period.
    Unreachable,
}

/// How a session that was dialled has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It never reached an established session.
    BeforeEstablished,
    /// It was established and then closed or lost.
    AfterEstablished,
}

/// Starts, watches and ends the sessions a [`ConnectManager`] asks for.
pub trait Dialer {
    /// Whatever the dialer needs to keep per live session.
    type Session;

    /// Whether this build can dial `endpoint` at all, asked before any dial is made. An
    /// endpoint it cannot (a scheme it has no link for, an address it cannot read) is a peer
    /// with no candidate: refused, and not retried. The default can dial anything, and a dial
    /// that finds otherwise says [`DialFailed::Refused`].
    ///
    /// Asked of the type and not of a value: what a build can dial is a fact of the build, and
    /// the node's opener answers it without holding the dialer, which the manager owns.
    fn classify(_endpoint: &str) -> Result<(), DialRefused> {
        Ok(())
    }

    /// Whether [`Self::dial_for`] makes a dial the session's handshake holds to the node it was
    /// made for (decision D4): the dial is refused at the InitAck when another node answers. A
    /// dialer that cannot say so is not asked to dial a node, because a session to whichever node
    /// answers a stale hint is not a session to the zid.
    const VERIFIES_NODES: bool = false;

    /// Start a session towards `endpoint`.
    fn dial(&mut self, endpoint: &str) -> Result<Self::Session, DialFailed>;

    /// Start a session towards `endpoint` FOR the node `node`: the locator is a hint for reaching
    /// the zid, and the session closes at the InitAck if another node answers. The default
    /// refuses, so a dialer opens no unverified session for a zid by leaving this out
    /// ([`Self::VERIFIES_NODES`] says it does).
    fn dial_for(
        &mut self,
        _endpoint: &str,
        _node: &DirectoryZid,
    ) -> Result<Self::Session, DialFailed> {
        Err(DialFailed::Refused(DialRefused::Unsupported))
    }

    /// Whether the session is established now. The manager tells the endpoint's machine
    /// the first time it is, so the machine reads `Established` while the session is up. The
    /// default never says so, and the manager learns it from [`Self::ended`] instead, as it
    /// did before the machine: an end after establishing is reported as established and then
    /// lost.
    fn established(&mut self, _session: &mut Self::Session) -> bool {
        false
    }

    /// The zid the session's remote named, once it has, in the sixteen-byte form of a derived
    /// zid. Remembered by the machine, so that a `close` can name the node an endpoint reached.
    fn remote(&self, _session: &Self::Session) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        None
    }

    /// `Some` once the session has ended, saying how.
    fn ended(&mut self, session: &mut Self::Session) -> Option<Ended>;

    /// End a session the list no longer names.
    fn hang_up(&mut self, session: Self::Session);
}

/// Where one endpoint stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    /// A session is live (or being opened).
    Live,
    /// Waiting to (re-)dial at this time.
    Waiting {
        /// When the next dial is due, in the manager's clock.
        at_ms: u64,
    },
    /// This build cannot dial it.
    Refused(DialRefused),
}

/// Where one node held by its zid stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeState {
    /// A session is live (or being opened).
    Live,
    /// Waiting to (re-)dial at this time.
    Waiting {
        /// When the next dial is due, in the manager's clock.
        at_ms: u64,
    },
    /// The node is waited for under a passive intent (decision D10): nothing is dialled, and its
    /// own session is held when it arrives.
    Passive,
    /// The directory has no live hint of it that this build can dial: it is dialled again when a
    /// source confirms one.
    NoHint,
    /// Another node answered at the hint it was dialled at (decision D4): the session was hung
    /// up, and the node is dialled no more until it is opened again.
    Mismatched,
}

/// Where one peer stands, before it is said as an endpoint's or a node's.
enum Standing {
    Live,
    Passive,
    Waiting { at_ms: u64 },
    NoLocator,
    Mismatched,
}

/// Why a node could not be held by its zid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRefusal {
    /// The dialer does not hold a session to the node it was made for, so no dial of it could
    /// be told from one to another node ([`Dialer::VERIFIES_NODES`]).
    Unverifiable,
    /// The node holds as many nodes as it was built for ([`MAX_PEER_NODES`]), which is none
    /// unless the image states more.
    NoRoom,
}

/// A peer a build declares: the node it holds by its zid, and the locator it may be found at.
///
/// The intent's baseline of decision D6, the third transport of decision D7: a node whose peers
/// are known when it is built holds them from its first tick, with no verb to ask. The locator is
/// a hint of where the zid may be and not a claim that it is (decision D3): every dial of it is
/// made for the zid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredPeer {
    /// The node, by its zid.
    pub zid: DirectoryZid,
    /// Where it may be reached.
    pub locator: &'static str,
}

/// Why a declared peer could not be held at start, and which one (its index in the list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredRefusal {
    /// The directory refused the peer's locator (a row that does not fit).
    Locator(usize, DirectoryRefusal),
    /// The peer could not be held as a node ([`NodeRefusal`]).
    Node(usize, NodeRefusal),
    /// The peer's locator is one this build cannot dial. An open asked for at run time takes
    /// such a peer into the table, where its machine says it has no locator (decision D15); a
    /// peer the build itself declares is a defect of the build, and the list stops at it.
    Undialable(usize),
}

impl DeclaredRefusal {
    /// Which declared peer, by its index in the list.
    pub const fn index(&self) -> usize {
        match *self {
            DeclaredRefusal::Locator(index, _)
            | DeclaredRefusal::Node(index, _)
            | DeclaredRefusal::Undialable(index) => index,
        }
    }

    /// Why, as the words a console line carries: the kind of refusal and the refusal itself, the
    /// names `Debug` gave them, so a line a lab has read keeps meaning what it meant.
    pub const fn reason(&self) -> &'static str {
        match *self {
            DeclaredRefusal::Locator(_, DirectoryRefusal::LocatorTooLong) => {
                "Locator LocatorTooLong"
            }
            DeclaredRefusal::Locator(_, DirectoryRefusal::Full) => "Locator Full",
            DeclaredRefusal::Locator(_, DirectoryRefusal::LifetimeOfAnotherSource) => {
                "Locator LifetimeOfAnotherSource"
            }
            DeclaredRefusal::Node(_, NodeRefusal::Unverifiable) => "Node Unverifiable",
            DeclaredRefusal::Node(_, NodeRefusal::NoRoom) => "Node NoRoom",
            DeclaredRefusal::Undialable(_) => "Node NoDialableLocator",
        }
    }
}

/// The request to hold a node by its zid (a lifecycle `open`, decision D6), made where the
/// manager is not: a query a node answers is served beside its loop and not inside it.
///
/// It answers at once with everything the node knows without the loop: whether this dialer can
/// hold a session to the node it dials for, and whether the node has room for one more. A request
/// that passes is kept for the manager's next tick, which holds the node, whether or not the
/// directory has a hint for it yet (decision D15): an intent is recorded before it can be
/// satisfied, and the machine of a node nothing can be dialled for says so in
/// [`ConnectManager::node_states`]. Accepted and not completed, as the port's contract says.
///
/// It holds no dialer, which the manager owns, and is not typed by one: what the dialer can do
/// (whether it holds a session to the node it dials for, which locators it can dial) is written
/// into the store by the manager when it is made, so an image can declare its opener beside its
/// store, in a `static`, before there is a manager. Until there is one the opener says
/// `Unverifiable`, which is what a node that dials nothing is. It is a reference to the store, so
/// it is `Copy`.
#[derive(Clone, Copy)]
pub struct NodeOpener {
    store: &'static PeerStore,
}

impl NodeOpener {
    /// The opener of the nodes held in `store`. `const`, so a `static` can be one.
    pub const fn in_store(store: &'static PeerStore) -> Self {
        Self { store }
    }

    /// Ask the manager to hold the node `zid`. A node already held, or already asked for, is
    /// unchanged, and says the same.
    pub fn open(&self, zid: &DirectoryZid) -> Result<(), NodeRefusal> {
        self.open_in(zid, OpenMode::Dial)
    }

    /// Ask the manager to hold the node `zid` in its passive form (decision D10): it waits for
    /// the node's own session and dials nothing. A node already held or asked for is unchanged.
    pub fn open_passive(&self, zid: &DirectoryZid) -> Result<(), NodeRefusal> {
        self.open_in(zid, OpenMode::Passive)
    }

    /// Ask the manager to hold the node `zid` in `mode`. The one request both forms make.
    ///
    /// A node that is held or asked for is unchanged, with one exception: an `open` that dials,
    /// asked of a node whose intent is passive, is the other start event and changes it, so the
    /// node is dialled as well (the passive intent is the weaker, and a second `open` of the
    /// same mode changes nothing).
    pub fn open_in(&self, zid: &DirectoryZid, mode: OpenMode) -> Result<(), NodeRefusal> {
        self.store.with(|t| {
            if !t.verifies_nodes {
                return Err(NodeRefusal::Unverifiable);
            }
            #[cfg(feature = "lifecycle-verbs")]
            let leaving = t.pending(zid).is_some_and(|pending| pending.withdraw);
            #[cfg(not(feature = "lifecycle-verbs"))]
            let leaving = false;
            // A node that is held or asked for, and is not on its way out, is unchanged.
            if t.knows(zid) && !leaving {
                if mode == OpenMode::Dial {
                    return t.dial_a_passive_node(zid);
                }
                return Ok(());
            }
            // Written so that it holds for any value of the limit, none included. A node that
            // is on its way out already has its place.
            if !t.knows(zid) && MAX_PEER_NODES.saturating_sub(t.nodes()) == 0 {
                return Err(NodeRefusal::NoRoom);
            }
            #[cfg(feature = "lifecycle-verbs")]
            if leaving {
                // Asked again after a close: taken again once the close has run.
                if let Some(pending) = t.pending_mut(zid) {
                    pending.reopen = true;
                    pending.passive = mode == OpenMode::Passive;
                }
                return Ok(());
            }
            t.requests
                .push(Pending::asked(*zid, mode))
                .map_err(|_| NodeRefusal::NoRoom)
        })
    }
}

/// What a node's lifecycle verbs read and order outside the loop, under the store of the manager
/// that holds the nodes: the requests it makes are kept for the manager's next tick, and what it
/// answers is what the node knows without the loop (the mirror of the nodes held, their links and
/// the state of their machines as of the last tick).
///
/// It decides nothing and checks no permit: that is `lifecycle_node::lifecycle_verdict`'s, over
/// [`StoreNode`], which pairs this with a permit. As [`NodeOpener`], it holds only a reference to
/// the store, so it is `Copy` and an image declares it in a `static`.
#[cfg(feature = "lifecycle-verbs")]
#[derive(Clone, Copy)]
pub struct NodeDesk {
    store: &'static PeerStore,
}

#[cfg(feature = "lifecycle-verbs")]
impl NodeDesk {
    /// The desk of the nodes held in `store`. `const`, so a `static` can be one.
    pub const fn in_store(store: &'static PeerStore) -> Self {
        Self { store }
    }

    /// Ask the manager to hold the node `zid` ([`NodeOpener::open`]).
    pub fn open(&self, zid: &DirectoryZid) -> Result<(), NodeRefusal> {
        NodeOpener::in_store(self.store).open(zid)
    }

    /// Ask the manager to hold the node `zid` in `mode` ([`NodeOpener::open_in`]).
    pub fn open_in(&self, zid: &DirectoryZid, mode: OpenMode) -> Result<(), NodeRefusal> {
        NodeOpener::in_store(self.store).open_in(zid, mode)
    }

    /// Take the node out of the intent: it is dialled no more once the manager's next tick has
    /// hung its session up. A node the node does not know is nothing to take it out of.
    pub fn withdraw(&self, zid: &DirectoryZid) {
        // Only a close takes a node out of the intent; a build without it never reaches this.
        if !cfg!(feature = "lifecycle-close") {
            return;
        }
        self.store.with(|t| {
            if let Some(p) = t.pending_of_known(zid) {
                p.withdraw = true;
                p.reopen = false;
            }
        });
    }

    /// Order the node's session closed. The links it ordered are those the node holds, and a
    /// session already ordered closed (by a close or a reset not yet carried out) is counted as
    /// that, so asking again says so.
    pub fn order_close(&self, zid: &DirectoryZid) -> CloseOrder {
        // A close and a reset order sessions closed; a build with neither orders nothing.
        if !cfg!(any(
            feature = "lifecycle-close",
            feature = "lifecycle-reset"
        )) {
            return CloseOrder::default();
        }
        self.store.with(|t| {
            let links = t.held_node(zid).map_or(0, |node| node.links);
            let Some(p) = t.pending_of_known(zid) else {
                return CloseOrder::default();
            };
            if p.closing {
                CloseOrder {
                    newly_ordered: 0,
                    already_ordered: links,
                }
            } else {
                p.closing = true;
                CloseOrder {
                    newly_ordered: links,
                    already_ordered: 0,
                }
            }
        })
    }

    /// Take `generation` as the latest of the peer `zid`, unless one as late was taken. A build
    /// without `reset` keeps no record, so it has no place for any.
    #[cfg(not(feature = "lifecycle-reset"))]
    pub fn take_generation(&self, _zid: &DirectoryZid, _generation: u64) -> Generation {
        Generation::NoRoom
    }

    /// Take `generation` as the latest of the peer `zid`, unless one as late was taken.
    #[cfg(feature = "lifecycle-reset")]
    pub fn take_generation(&self, zid: &DirectoryZid, generation: u64) -> Generation {
        self.store.with(|t| {
            if let Some(entry) = t.generations.iter_mut().find(|(peer, _)| peer == zid) {
                if generation <= entry.1 {
                    return Generation::Duplicate { last: entry.1 };
                }
                entry.1 = generation;
                return Generation::Taken;
            }
            match t.generations.push((*zid, generation)) {
                Ok(()) => Generation::Taken,
                Err(_) => Generation::NoRoom,
            }
        })
    }

    /// The links of the node `zid`, by whether a close was ordered for them.
    pub fn links(&self, zid: &DirectoryZid) -> SessionLinks {
        if !cfg!(feature = "lifecycle-status") {
            return SessionLinks::default();
        }
        self.store.with(|t| {
            let links = t.held_node(zid).map_or(0, |node| node.links);
            let closing = t.pending(zid).is_some_and(|pending| pending.closing);
            if closing {
                SessionLinks {
                    open: 0,
                    closing: links,
                }
            } else {
                SessionLinks {
                    open: links,
                    closing: 0,
                }
            }
        })
    }

    /// Lend `read` the machine of the node `zid` if the node holds it in its intent: one row, or
    /// none for a node it does not hold or one a close has taken out of the intent. A build
    /// without `status` mirrors no state, so it lends none.
    #[cfg(not(feature = "lifecycle-status"))]
    pub fn read_machines(&self, _zid: &DirectoryZid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
        read(&[]);
    }

    /// Lend `read` the machine of the node `zid` if the node holds it in its intent: one row, or
    /// none for a node it does not hold or one a close has taken out of the intent.
    #[cfg(feature = "lifecycle-status")]
    pub fn read_machines(&self, zid: &DirectoryZid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
        let row = self.store.with(|t| {
            let leaving = t.pending(zid).is_some_and(|pending| pending.withdraw);
            if leaving {
                return None;
            }
            t.held_node(zid).map(|node| node.state)
        });
        match row {
            Some(state) => {
                let words = state.words();
                read(&[MachineReport {
                    endpoint: None,
                    state: words.state,
                    cause: words.cause,
                    in_intent: state.in_intent(),
                }]);
            }
            None => read(&[]),
        }
    }
}

/// The zids that may command each verb, compiled into the image (decision D12): a list per verb
/// because "may hold a peer", "may close", "may cycle" and "may read the status" are permissions
/// to grant apart. A verb with an empty list is commanded by nobody, which is where an image
/// starts, and a wildcard commander does not exist: a zid is on a list or it is not.
///
/// It is the fixed profile's policy for the reference monitor every verb is judged by (decision
/// D16): data, which the monitor reads, and no predicate. It names a zid a key proved, by a link
/// (`Commander::Verified`) or by a sealed command (`Commander::Sealed`); the owner of a control
/// pipe is the pipe's ([`PipeOr`]), and a commander nothing proved is on no list.
#[cfg(feature = "lifecycle-verbs")]
#[derive(Debug, Clone, Copy)]
pub struct Commanders {
    /// May hold a peer by its zid.
    pub open: &'static [DirectoryZid],
    /// May close the sessions with a peer and take it out of the intent.
    pub close: &'static [DirectoryZid],
    /// May cycle the sessions with a peer.
    pub reset: &'static [DirectoryZid],
    /// May read which peers the node holds.
    pub status: &'static [DirectoryZid],
}

#[cfg(feature = "lifecycle-verbs")]
impl Commanders {
    /// Nobody commands any verb: the image's default.
    pub const NONE: Self = Self {
        open: &[],
        close: &[],
        reset: &[],
        status: &[],
    };

    /// The zids that may command `verb`. None may write the configuration: a write arrives as a
    /// sample, which proves no writer, so a list of zids could never permit one, and the write
    /// permission of the configuration is what grants it (`ConnectControl`).
    pub const fn of(&self, verb: Verb) -> &'static [DirectoryZid] {
        match verb {
            Verb::Open => self.open,
            Verb::Close => self.close,
            Verb::Reset => self.reset,
            Verb::Status => self.status,
            Verb::Configure => &[],
        }
    }
}

#[cfg(feature = "lifecycle-verbs")]
impl Policy for Commanders {
    fn each_grant(&self, verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
        for commander in self.of(verb) {
            if visit(Grant {
                commander,
                key: None,
            }) {
                return;
            }
        }
    }
}

/// The zids of one verb's list, read from the text a build states them in (decision D12, step 4):
/// the zids as lowercase hex, separated by commas, the way a zid is written everywhere else, and
/// nothing else in the text (no space, no empty entry, no uppercase). A `static` of this type is
/// evaluated when the image is compiled, so a text that is not a list of zids, or that names more
/// than `N`, is a build that does not compile and not a node that refuses everybody at run time.
///
/// The bytes of a zid are those of the number its hex spells, least significant first, which is
/// the form a link's key proves (`scripts/lib/wz_node.py` writes the same bytes for a declared
/// commander).
#[cfg(feature = "lifecycle-verbs")]
pub struct CommanderList<const N: usize> {
    zids: [DirectoryZid; N],
    len: usize,
}

#[cfg(feature = "lifecycle-verbs")]
impl<const N: usize> CommanderList<N> {
    /// The zids `text` names, none for an empty text. Refuses what it cannot read by panicking,
    /// which in a `static` is a compile error that says why.
    pub const fn parse(text: &str) -> Self {
        let mut zids = [[0u8; CREDENTIAL_ZID_BYTES]; N];
        let mut slots: &mut [DirectoryZid] = &mut zids;
        let mut len: usize = 0;
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let (zid, after) = zid_from_hex(rest);
            assert!(
                !slots.is_empty(),
                "the text names more commanders than the list holds"
            );
            // The zid goes into the first row left, so no write names an index.
            slots = match slots {
                [slot, more @ ..] => {
                    *slot = zid;
                    more
                }
                none @ [] => none,
            };
            // At most `N`, the rows the list holds.
            len = len.wrapping_add(1);
            rest = match after {
                // A comma is followed by another entry.
                [b',', more @ ..] => {
                    assert!(!more.is_empty(), "a commander entry is empty");
                    more
                }
                _ => after,
            };
        }
        Self { zids, len }
    }

    /// The zids the text named.
    pub const fn as_slice(&self) -> &[DirectoryZid] {
        self.zids.split_at(self.len).0
    }
}

/// Hex digits of a zid, two to a byte.
#[cfg(feature = "lifecycle-verbs")]
const ZID_HEX_DIGITS: usize = 2 * CREDENTIAL_ZID_BYTES;

/// The zid the lowercase hex at the start of `text` spells, up to the first comma or the end, and
/// what follows it. The digits name a number, whose bytes the zid is, least significant first.
/// Refuses what it cannot read by an assertion, which in a `static` is a compile error.
#[cfg(feature = "lifecycle-verbs")]
const fn zid_from_hex(text: &[u8]) -> (DirectoryZid, &[u8]) {
    let mut value: u128 = 0;
    let mut digits = 0usize;
    let mut rest = text;
    while let [c, tail @ ..] = rest {
        let digit = match *c {
            b',' => break,
            b'0'..=b'9' => (*c).wrapping_sub(b'0'),
            b'a'..=b'f' => (*c).wrapping_sub(b'a').wrapping_add(10),
            _ => 16,
        };
        assert!(digit < 16, "a zid is written in lowercase hex digits");
        assert!(
            digits < ZID_HEX_DIGITS,
            "a zid is at most thirty-two hex digits"
        );
        value = (value << 4) | digit as u128;
        digits = digits.wrapping_add(1);
        rest = tail;
    }
    assert!(digits > 0, "a commander entry is empty");
    (value.to_le_bytes(), rest)
}

/// The policy of a node that is commanded over a pipe as well as by peers (decision D12): the
/// node's statement gives the owner of the pipe every verb, since the process that starts a node
/// owns it, and every other commander is granted what `P` grants.
#[cfg(feature = "lifecycle-verbs")]
#[derive(Debug, Clone, Copy)]
pub struct PipeOr<P>(pub P);

#[cfg(feature = "lifecycle-verbs")]
impl<P: Policy> Policy for PipeOr<P> {
    fn pipe_commands(&self, _verb: Verb) -> bool {
        true
    }

    fn grants_anyone(&self, verb: Verb) -> bool {
        self.0.grants_anyone(verb)
    }

    fn each_grant(&self, verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
        self.0.each_grant(verb, visit);
    }
}

/// A node's lifecycle verbs, for `lifecycle_node::lifecycle_verdict` to decide: the desk of the
/// store that holds its nodes, the policy its monitor reads, and the record of every decision.
#[cfg(feature = "lifecycle-verbs")]
pub struct StoreNode<P> {
    desk: NodeDesk,
    policy: P,
    record: DecisionLog<DECISION_ROWS>,
}

#[cfg(feature = "lifecycle-verbs")]
impl<P: Policy> StoreNode<P> {
    /// The verbs of the nodes held in `store`, granted as `policy` says. `const`, so the image
    /// declares it in a `static` beside the store.
    pub const fn new(store: &'static PeerStore, policy: P) -> Self {
        Self {
            desk: NodeDesk::in_store(store),
            policy,
            record: DecisionLog::new(),
        }
    }

    /// The record of the monitor's decisions on this node.
    pub fn decisions(&self) -> &DecisionLog<DECISION_ROWS> {
        &self.record
    }
}

#[cfg(feature = "lifecycle-verbs")]
impl<P: Policy> LifecycleNode for StoreNode<P> {
    /// The verbs the build compiled in: `open` whenever the machinery is, and each of the others
    /// by its own feature. The configuration is written through the node's connection control,
    /// which decides its writes itself, and never through the store.
    fn binds(&self, verb: Verb) -> bool {
        match verb {
            Verb::Open => true,
            Verb::Close => cfg!(feature = "lifecycle-close"),
            Verb::Reset => cfg!(feature = "lifecycle-reset"),
            Verb::Status => cfg!(feature = "lifecycle-status"),
            Verb::Configure => false,
        }
    }

    fn monitor(&self) -> Monitor<'_> {
        Monitor::new(&self.policy, &self.record)
    }

    fn open(&self, peer: &Zid, mode: OpenMode) -> OpenOutcome {
        match self.desk.open_in(peer, mode) {
            Ok(()) => OpenOutcome::Accepted,
            Err(refusal) => refusal.into(),
        }
    }

    fn withdraw(&self, peer: &Zid) {
        self.desk.withdraw(peer);
    }

    fn order_close(&self, peer: &Zid) -> CloseOrder {
        self.desk.order_close(peer)
    }

    fn take_generation(&self, peer: &Zid, generation: u64) -> Generation {
        self.desk.take_generation(peer, generation)
    }

    fn links(&self, peer: &Zid) -> SessionLinks {
        self.desk.links(peer)
    }

    fn read_machines(&self, peer: &Zid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
        self.desk.read_machines(peer, read);
    }
}

/// The word a lifecycle open is answered with for a refusal: the same list the heap profile's
/// opener answers in (`wz_session_core::lifecycle_wire`).
impl From<NodeRefusal> for OpenOutcome {
    fn from(refusal: NodeRefusal) -> Self {
        match refusal {
            NodeRefusal::Unverifiable => Self::Unverifiable,
            NodeRefusal::NoRoom => Self::NoRoom,
        }
    }
}

/// A [`NodeOpener`] under a permit: what a node binds to answer `session/open/<peer>`, as the
/// node's write permit says (which gates the config write too), with the record of every decision
/// its monitor makes.
#[cfg(all(feature = "adminspace-fixed", feature = "session-slot"))]
pub struct ControlledOpener {
    opener: NodeOpener,
    permit: &'static (dyn crate::admin_status::ConnectStatusSource + Sync),
    record: DecisionLog<DECISION_ROWS>,
}

#[cfg(all(feature = "adminspace-fixed", feature = "session-slot"))]
impl ControlledOpener {
    /// The opener of the nodes held in `store`, permitted as `permit` says. `const`, so the
    /// image declares it in a `static` beside the store and the control it is made of.
    pub const fn new(
        store: &'static PeerStore,
        permit: &'static (dyn crate::admin_status::ConnectStatusSource + Sync),
    ) -> Self {
        Self {
            opener: NodeOpener::in_store(store),
            permit,
            record: DecisionLog::new(),
        }
    }

    /// The record of the monitor's decisions on this opener.
    pub fn decisions(&self) -> &DecisionLog<DECISION_ROWS> {
        &self.record
    }
}

/// The policy of the opener: the write permission of the node's configuration grants the open
/// verb to anyone, and no other verb. An image that names its commanders states them by
/// `Commanders` in a `StoreNode` (a build with `lifecycle-verbs`) and not by this opener.
#[cfg(all(feature = "adminspace-fixed", feature = "session-slot"))]
impl Policy for ControlledOpener {
    fn grants_anyone(&self, verb: Verb) -> bool {
        matches!(verb, Verb::Open) && self.permit.write_permit()
    }

    fn each_grant(&self, _verb: Verb, _visit: &mut dyn FnMut(Grant<'_>) -> bool) {}
}

#[cfg(all(feature = "adminspace-fixed", feature = "session-slot"))]
impl crate::admin_fixed::NodeOpening for ControlledOpener {
    fn monitor(&self) -> Monitor<'_> {
        Monitor::new(self, &self.record)
    }

    fn open(&self, zid: &DirectoryZid, mode: OpenMode) -> OpenOutcome {
        match self.opener.open_in(zid, mode) {
            Ok(()) => OpenOutcome::Accepted,
            Err(refusal) => refusal.into(),
        }
    }
}

/// The policy of a node whose only authority is the write permit of its configuration
/// (`adminspace.permissions.write`): it lets a request open a session and grants no other verb.
/// Close, reset and status each need a grant of their own, which an image that binds one states by
/// its own [`Commanders`]; this one grants them nothing.
#[cfg(all(
    feature = "adminspace-fixed",
    feature = "session-slot",
    feature = "lifecycle-verbs"
))]
pub struct WritePermit(pub &'static (dyn crate::admin_status::ConnectStatusSource + Sync));

#[cfg(all(
    feature = "adminspace-fixed",
    feature = "session-slot",
    feature = "lifecycle-verbs"
))]
impl Policy for WritePermit {
    /// A grant to anyone, which is what the write permit has always been; an image that wants
    /// the commanders named gives [`Commanders`] in its place.
    fn grants_anyone(&self, verb: Verb) -> bool {
        matches!(verb, Verb::Open) && self.0.write_permit()
    }

    fn each_grant(&self, _verb: Verb, _visit: &mut dyn FnMut(Grant<'_>) -> bool) {}
}

/// What names a peer to the machines: a configured endpoint by the slot of its row, or a node by
/// its zid.
///
/// A name is an identity and not a copy of what it names, so it is small: seventeen bytes, where
/// the text of an endpoint is sixty-four and more. The planner holds a name in each of its tables,
/// in every action it asks for and in the sort of a `withdraw`, and the manager's frames hold a
/// few of those actions at a time, on the stack of the thread that ticks it. The endpoint's text
/// stays in its row, and a dial reads it there when it is made.
///
/// A build with no room for nodes (`MAX_PEER_NODES` of 0) names a node by a type with no value
/// ([`NodeName`]): no row, action or table entry can be a node's, every path a node takes is one
/// the compiler sees nothing reach and does not emit, and a name is the byte of a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// The row of a configured endpoint, by its slot: the lowest not taken by another endpoint,
    /// so a slot freed by a rewrite of the list is the next endpoint's. The planner forgets a
    /// peer before its slot is reused (`reconcile`).
    Endpoint(u8),
    Node(NodeName),
}

/// What the manager names a node by: its zid in a build with room for nodes, a type with no value
/// in one with none. The build's limit chooses it, so the choice is the compiler's and no branch
/// of the image.
type NodeName = <NodeRoom<{ MAX_PEER_NODES != 0 }> as NodeSpace>::Name;

/// Whether a build has room for nodes, as the type a node's name is chosen by. Never a value.
enum NodeRoom<const HOLDS: bool> {}

/// The name of a node in a build with room for nodes, and in one with none.
trait NodeSpace {
    type Name: NodeKey;
}

impl NodeSpace for NodeRoom<true> {
    type Name = DirectoryZid;
}

impl NodeSpace for NodeRoom<false> {
    type Name = Infallible;
}

/// A node's name in the manager's tables.
trait NodeKey: Copy + Eq + Ord + core::fmt::Debug {
    /// The name of the node `zid`, or `None` in a build with no room for nodes.
    fn of(zid: DirectoryZid) -> Option<Self>;

    /// The zid this names.
    fn zid(&self) -> &DirectoryZid;
}

impl NodeKey for DirectoryZid {
    fn of(zid: DirectoryZid) -> Option<Self> {
        Some(zid)
    }

    fn zid(&self) -> &DirectoryZid {
        self
    }
}

impl NodeKey for Infallible {
    fn of(_zid: DirectoryZid) -> Option<Self> {
        None
    }

    fn zid(&self) -> &DirectoryZid {
        match *self {}
    }
}

/// How many peers the machines hold: the endpoints the control names and the nodes asked for.
const PEERS: usize = caps::MAX_STATIC_CONNECT + MAX_PEER_NODES;

/// How many dials can be in flight for the peers, with the ones a peer stopped wanting while
/// they ran: each of the peers dials once at a time.
const DIALS: usize = 2 * PEERS;

/// How many hints the directory holds: two for each node, since a node advertises a few
/// locators and the soft ones displace each other when it is full.
const DIRECTORY_ROWS: usize = 2 * MAX_PEER_NODES;

type Planner = PeerPlanner<Key, u64, PEERS, DIALS>;

/// A manager's tables: the machines of its peers and the locators it knows for its nodes.
struct Tables {
    planner: Planner,
    directory: LocatorDirectory<DIRECTORY_ROWS>,
    /// The moment the manager last ticked, which an opener reads the directory's live hints at:
    /// it is asked outside the loop and has no clock of its own.
    now_ms: u64,
    /// The nodes the manager holds a row for, mirrored here so that a request made outside the
    /// loop can tell a node that is held (an open of it changes nothing) from one that needs room,
    /// and can answer a status without the loop: the links of each and the state of its machine.
    held: FixedVec<HeldNode, MAX_PEER_NODES>,
    /// What requests made outside the loop ask of a node, kept until the manager's next tick, which
    /// takes them in the loop that owns its rows. One entry per node, so the table is the size of
    /// the room the node was built with and a request is never lost for want of a place: an entry
    /// exists only for a node that is held or was asked for, and those are counted against that
    /// room. The order of requests of one node is kept in its flags ([`Pending`]).
    requests: FixedVec<Pending, MAX_PEER_NODES>,
    /// The latest reset generation taken for each peer (decision D6; the duplicate suppression of
    /// at-most-once calls, Birrell and Nelson, 1984), one entry per peer up to the room the node
    /// was built with. It never grows past that and never evicts, since evicting a peer's entry
    /// would let a retransmission of its reset close the session once more: a peer with no entry
    /// and no place for one is refused, and the sender learns why (`Generation::NoRoom`).
    #[cfg(feature = "lifecycle-reset")]
    generations: FixedVec<(DirectoryZid, u64), MAX_PEER_NODES>,
    /// Whether the manager's dialer holds a session to the node it dials for
    /// ([`Dialer::VERIFIES_NODES`]), written when the manager is made. `false` before: a store
    /// nobody dials from holds no node.
    verifies_nodes: bool,
}

/// What a build can dial, as a dialer answers it ([`Dialer::classify`]).
type Classify = fn(&str) -> Result<(), DialRefused>;

/// A node the manager holds a row for, as a reader outside the loop sees it.
#[derive(Debug, Clone, Copy)]
struct HeldNode {
    zid: DirectoryZid,
    /// The node's intent is the passive form of `open` (decision D10): it is waited for, and
    /// an `open` that dials is a change to make.
    passive: bool,
    /// Sessions the node is held by: the one its dial opened and the one it opened to this node
    /// under a passive intent, none while it waits. A session an endpoint's dial reached is the
    /// endpoint's row, not counted here.
    #[cfg(feature = "lifecycle-verbs")]
    links: u32,
    /// The state of the node's machine, as of the manager's last tick.
    #[cfg(feature = "lifecycle-status")]
    state: PeerConnectionState,
}

/// What requests made outside the loop ask of one node, until the loop's next tick.
#[derive(Debug, Clone, Copy)]
struct Pending {
    zid: DirectoryZid,
    /// The node is asked for in the passive form (decision D10): it is waited for, not dialled.
    passive: bool,
    /// The node was asked for and the manager holds no row for it yet.
    #[cfg(feature = "lifecycle-verbs")]
    open: bool,
    /// The node leaves the intent: its session is hung up and it is dialled no more (a close).
    #[cfg(feature = "lifecycle-verbs")]
    withdraw: bool,
    /// Its session is ordered closed (a close, or a reset that leaves the intent).
    #[cfg(feature = "lifecycle-verbs")]
    closing: bool,
    /// An open came after a close, so the node is taken again once it has gone.
    #[cfg(feature = "lifecycle-verbs")]
    reopen: bool,
}

impl Pending {
    /// An entry for a node asked for, which the next tick takes.
    const fn asked(zid: DirectoryZid, mode: OpenMode) -> Self {
        Self {
            zid,
            passive: matches!(mode, OpenMode::Passive),
            #[cfg(feature = "lifecycle-verbs")]
            open: true,
            #[cfg(feature = "lifecycle-verbs")]
            withdraw: false,
            #[cfg(feature = "lifecycle-verbs")]
            closing: false,
            #[cfg(feature = "lifecycle-verbs")]
            reopen: false,
        }
    }

    /// An entry for a node the manager holds, with nothing asked of it yet.
    #[cfg(feature = "lifecycle-verbs")]
    const fn held(zid: DirectoryZid) -> Self {
        Self {
            zid,
            passive: false,
            open: false,
            withdraw: false,
            closing: false,
            reopen: false,
        }
    }
}

impl Tables {
    /// An `open` that dials, asked of a node the manager holds or was asked for (decision D10):
    /// a passive intent becomes one that dials, as BGP's other start event does to a peer that
    /// was started passive. A node whose intent already dials is left as it is.
    fn dial_a_passive_node(&mut self, zid: &DirectoryZid) -> Result<(), NodeRefusal> {
        if let Some(pending) = self.requests.iter_mut().find(|p| p.zid == *zid) {
            pending.passive = false;
            #[cfg(feature = "lifecycle-verbs")]
            {
                pending.open = true;
            }
            return Ok(());
        }
        if self
            .held
            .iter()
            .any(|node| node.zid == *zid && node.passive)
        {
            return self
                .requests
                .push(Pending::asked(*zid, OpenMode::Dial))
                .map_err(|_| NodeRefusal::NoRoom);
        }
        Ok(())
    }

    /// Whether the node holds `zid` or was asked to.
    #[cfg(not(feature = "lifecycle-verbs"))]
    fn knows(&self, zid: &DirectoryZid) -> bool {
        self.held.iter().any(|node| node.zid == *zid) || self.requests.iter().any(|p| p.zid == *zid)
    }

    /// How many nodes the room is spent on: the ones held and the ones asked for.
    #[cfg(not(feature = "lifecycle-verbs"))]
    fn nodes(&self) -> usize {
        // Both are rows of tables the size of the room.
        self.held.len().saturating_add(self.requests.len())
    }

    #[cfg(feature = "lifecycle-verbs")]
    fn held_node(&self, zid: &DirectoryZid) -> Option<&HeldNode> {
        self.held.iter().find(|node| node.zid == *zid)
    }

    /// The request of `zid`, if it has one.
    #[cfg(feature = "lifecycle-verbs")]
    fn pending(&self, zid: &DirectoryZid) -> Option<&Pending> {
        self.requests.iter().find(|p| p.zid == *zid)
    }

    /// The request of `zid` to change, if it has one.
    #[cfg(feature = "lifecycle-verbs")]
    fn pending_mut(&mut self, zid: &DirectoryZid) -> Option<&mut Pending> {
        self.requests.iter_mut().find(|p| p.zid == *zid)
    }

    /// Whether the node holds `zid` or was asked to.
    #[cfg(feature = "lifecycle-verbs")]
    fn knows(&self, zid: &DirectoryZid) -> bool {
        self.held_node(zid).is_some() || self.pending(zid).is_some()
    }

    /// How many nodes the room is spent on: the ones held, and the ones asked for and not yet
    /// taken. A node that is both is one.
    #[cfg(feature = "lifecycle-verbs")]
    fn nodes(&self) -> usize {
        let asked = self
            .requests
            .iter()
            .filter(|p| self.held_node(&p.zid).is_none())
            .count();
        // Both are rows of tables the size of the room.
        self.held.len().saturating_add(asked)
    }

    /// The entry of a node the node knows, made if it has none. A node it does not know has no
    /// entry made: the table is the size of the room, and an unknown node has none.
    #[cfg(feature = "lifecycle-verbs")]
    fn pending_of_known(&mut self, zid: &DirectoryZid) -> Option<&mut Pending> {
        if !self.knows(zid) {
            return None;
        }
        if self.pending(zid).is_none() {
            self.requests.push(Pending::held(*zid)).ok()?;
        }
        self.pending_mut(zid)
    }
}

/// The machines of a manager's peers and the locators of its nodes, in a table of their own.
///
/// One connection machine per peer is some 930 bytes on the target (`size_of` of its engine, read
/// off a `thumbv7m-none-eabi` build: two event queues, the delayed-send ring and the rest of the
/// runtime's engine, none of which this machine uses), so the table of `MAX_STATIC_CONNECT`
/// of them (and `MAX_PEER_NODES` more, none by default), with the planner's tables beside it, is
/// some 10 KB. That does not belong in the
/// manager, which is a local of the node's loop and sits on the stack of the thread that runs it.
/// It is a type of its own so that it can be declared where the node's other big tables are, in a
/// `static` whose initial value is all zero bytes (`slot_node::NodeStorage`), and so that a
/// manager holds only a reference to it.
///
/// A critical section guards it, as the crate's other shared state is (`ConnectControl`): the
/// node is driven by one cooperative loop, which is the only thing that reaches it, and the guard
/// makes that a property the type has and not a rule a caller keeps.
pub struct PeerStore {
    tables: wz_runtime_coop::cs::Mutex<core::cell::RefCell<Tables>>,
}

impl PeerStore {
    /// An empty store: no peer held. `const`, so a `static` can be one.
    pub const fn new() -> Self {
        Self {
            tables: wz_runtime_coop::cs::Mutex::new(core::cell::RefCell::new(Tables {
                planner: Planner::new(),
                directory: LocatorDirectory::new(),
                now_ms: 0,
                held: FixedVec::new(),
                requests: FixedVec::new(),
                #[cfg(feature = "lifecycle-reset")]
                generations: FixedVec::new(),
                verifies_nodes: false,
            })),
        }
    }

    /// Run `f` on the tables.
    fn with<R>(&self, f: impl FnOnce(&mut Tables) -> R) -> R {
        wz_runtime_coop::cs::with(|cs| f(&mut self.tables.borrow_ref_mut(cs)))
    }
}

#[cfg(all(feature = "lifecycle-status", feature = "test-support"))]
impl PeerStore {
    /// Put a node in the mirror the way the manager's tick leaves it, with `links` sessions and its
    /// machine in `state`: the world an adapter of the conformance table puts the store in without a
    /// manager and a dialer. Refused when the store has no room for another node.
    pub fn seed_node_for_test(
        &self,
        zid: DirectoryZid,
        links: u32,
        state: PeerConnectionState,
    ) -> bool {
        self.with(|t| {
            t.held
                .push(HeldNode {
                    zid,
                    passive: matches!(
                        state,
                        PeerConnectionState::Passive | PeerConnectionState::PassiveUp
                    ),
                    links,
                    state,
                })
                .is_ok()
        })
    }
}

impl Default for PeerStore {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a manager's [`PeerStore`] is: in a `static` the image declared, or, on a profile with a
/// heap, in a box the manager owns.
enum StoreRef {
    Static(&'static PeerStore),
    #[cfg(not(feature = "session-slot"))]
    Boxed(alloc::boxed::Box<PeerStore>),
}

impl StoreRef {
    fn get(&self) -> &PeerStore {
        match self {
            Self::Static(store) => store,
            #[cfg(not(feature = "session-slot"))]
            Self::Boxed(store) => store,
        }
    }
}

/// What one call of the planner asked, at most: a session closed, a wait armed and a dial, of
/// one peer. Room for one more of each, so that a count is never the reason an action is
/// lost.
type Actions = FixedVec<PeerAction<Key, u64, ()>, 6>;

/// One call of the planner, given the planner, this profile's ports, the next face id and the sink
/// of the actions it asks for. A trait object so that `drive` and `ask`, which run it, are one
/// copy each and not one for every closure the manager passes.
#[allow(type_alias_bounds)]
type PlannerCall<'c, D: Dialer> =
    dyn FnMut(&mut Planner, &mut Ports<'_, D>, &mut u64, &mut dyn FnMut(Action)) + 'c;

/// A session a peer holds, with the face the planner knows it as.
struct Held<S> {
    face: u64,
    session: S,
    /// Whether the peer's machine has been told the session is up.
    up: bool,
}

/// The moment a peer's next dial is due, and which arming of its timer that is.
#[derive(Clone, Copy)]
struct Due {
    generation: u64,
    at_ms: u64,
}

/// One peer: an endpoint of the list, in the order the list named it, or a node asked for by its
/// zid, after them.
struct Row<S> {
    key: Key,
    /// The text of the endpoint the row is of: where the endpoint is dialled, and what the list
    /// names it by. `None` for a node.
    endpoint: Option<EndpointText>,
    /// One locator of a group of several: one session over several links, which this node's
    /// session cannot hold, so it has no candidate. Only an endpoint can be one.
    multi_link: bool,
    held: Option<Held<S>>,
    due: Option<Due>,
}

impl<S> Row<S> {
    /// A row of `key`, with no session and no timer.
    fn new(key: Key, endpoint: Option<EndpointText>, multi_link: bool) -> Self {
        Self {
            key,
            endpoint,
            multi_link,
            held: None,
            due: None,
        }
    }

    /// The endpoint the row is of, `None` for a node.
    fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_ref().map(|text| text.as_str())
    }
}

/// The peers a manager holds, one row each. The list a host writes is itself
/// held in `MAX_STATIC_CONNECT` rows (`ConnectEndpoints`), so no list can name more
/// endpoints than that, and a node is taken only while fewer than `MAX_PEER_NODES` are held
/// (`open_node`): the table is bounded by the numbers that bound what feeds it, and a manager
/// holds no row it was not told of. The backing
/// is the profile's (`BoundedVec`): the growable one where there is a heap, a fixed
/// table of that many rows under `bounded-heapless`, where a row past the bound could
/// only be a defect and is hung up and refused rather than grown (`reconcile`).
type Rows<S> = BoundedVec<Row<S>, PEERS>;

/// The retry schedule a manager runs: upstream's default. No door sets another, so it is a
/// constant of the build, and a period of it is the index of its next wait.
type Schedule = ZenohDefaultRetry;

/// The retry schedule of each peer that is in an outage.
type Periods = BoundedVec<(Key, FixedRetryPeriod<Schedule>), PEERS>;

/// The sessions nodes opened that their machines hold, by node and face. Only a node is waited for
/// (an endpoint is dialled), and each is held once, so there are no more than the nodes the node
/// was built to hold.
type Inbound = FixedVec<(DirectoryZid, u64), MAX_PEER_NODES>;

/// What this profile answers for the planner.
struct Ports<'a, D: Dialer> {
    /// What the dialer type can dial is its own and is asked of the type.
    dialer: core::marker::PhantomData<fn() -> D>,
    rows: &'a Rows<D::Session>,
    periods: &'a mut Periods,
    directory: &'a LocatorDirectory<DIRECTORY_ROWS>,
    now_ms: u64,
}

impl<D: Dialer> Ports<'_, D> {
    /// The row of `key`.
    fn row(&self, key: &Key) -> Option<&Row<D::Session>> {
        self.rows.iter().find(|row| row.key == *key)
    }
}

impl<D: Dialer> PeerPorts<Key> for Ports<'_, D> {
    /// What a dial is made at is not carried by the action: it is read where it lives when the
    /// dial is made (`ConnectManager::dial_peer`), so the actions hold names and not copies.
    type Target = ();

    /// An endpoint is dialled at itself, unless this build cannot dial it: a peer with no
    /// candidate. A node is dialled at the first of its live hints that this build can dial,
    /// FOR the node: the hint is where the zid may be, and the session closes at the InitAck
    /// if another node answers (decision D4). A dialer that cannot hold a session to the node
    /// it was made for dials none, since a session to whichever node answered would not be one
    /// to the zid.
    fn dialable(&self, key: &Key) -> Option<()> {
        let row = self.row(key)?;
        match (key, row.endpoint.as_ref()) {
            (Key::Endpoint(_), Some(endpoint)) => {
                if row.multi_link || D::classify(endpoint).is_err() {
                    return None;
                }
                Some(())
            }
            (Key::Node(name), _) => {
                if !D::VERIFIES_NODES {
                    return None;
                }
                first_dialable(self.directory, name.zid(), self.now_ms, D::classify).map(|_| ())
            }
            // An endpoint's row always holds its text.
            (Key::Endpoint(_), None) => None,
        }
    }

    fn retry_wait_ms(&mut self, key: &Key) -> u64 {
        if let Some((_, period)) = self.periods.iter_mut().find(|(k, _)| k == key) {
            return period.next_ms();
        }
        let mut period = FixedRetryPeriod::<Schedule>::new();
        let wait = period.next_ms();
        // A table of as many rows as there are endpoints holds every endpoint in an outage; an
        // endpoint it could not hold would start from the first wait again.
        let _ = self.periods.push((*key, period));
        wait
    }

    fn retry_restart(&mut self, key: &Key) {
        self.periods.retain(|(k, _)| k != key);
    }
}

/// The first live hint of `zid` that `classify` says can be dialled, in the order the directory
/// gives them.
fn first_dialable<'a>(
    directory: &'a LocatorDirectory<DIRECTORY_ROWS>,
    zid: &'a DirectoryZid,
    now_ms: u64,
    classify: Classify,
) -> Option<&'a str> {
    directory
        .candidates(zid, now_ms)
        .map(|row| row.locator())
        .find(|locator| classify(locator).is_ok())
}

/// Keeps a node's sessions in step with its [`EndpointSource`], and holds the nodes it is asked
/// to open by their zid.
pub struct ConnectManager<D: Dialer> {
    control: &'static dyn EndpointSource,
    dialer: D,
    generation: Option<u32>,
    rows: Rows<D::Session>,
    periods: Periods,
    store: StoreRef,
    /// The counter the planner mints the face of a dial from.
    next_id: u64,
    /// What the planner asked for in the call being run: filled by `ask`, read by `take`. A
    /// field and not a local of `drive` (some 250 bytes), because the manager lives in the
    /// node's storage and `drive` is on the stack of the thread that ticks it, under `reconcile`.
    /// Empty between two calls of `drive`, which is not its own callee.
    actions: Actions,
    /// The sessions nodes opened to this node that their machines hold (decision D10), each by
    /// the face the planner holds it as. The sessions are the shell's, which accepted them: the
    /// manager holds the face and not the session.
    inbound: Inbound,
    /// The nodes whose sessions to this node their machines let go of (a `close`, a `reset`) since
    /// the shell last took them: the shell holds those sessions, so it is the one that ends them
    /// ([`Self::take_inbound_hang_ups`]).
    hang_ups: FixedVec<DirectoryZid, MAX_PEER_NODES>,
}

impl<D: Dialer> ConnectManager<D> {
    /// A manager over `control`, dialling with `dialer`, on upstream's default retry schedule,
    /// holding its machines in a box. Only a profile with a heap has one; the slot profile hands
    /// the manager a store the image declared (`Self::in_store`).
    #[cfg(not(feature = "session-slot"))]
    pub fn new(control: &'static dyn EndpointSource, dialer: D) -> Self {
        Self::in_store(
            control,
            dialer,
            StoreRef::Boxed(alloc::boxed::Box::default()),
        )
    }

    /// A manager over `control`, dialling with `dialer`, holding its machines in `store`, on
    /// upstream's default retry schedule. One store serves one manager: a second manager over the
    /// same store would share its machines.
    pub fn in_static_store(
        control: &'static dyn EndpointSource,
        dialer: D,
        store: &'static PeerStore,
    ) -> Self {
        Self::in_store(control, dialer, StoreRef::Static(store))
    }

    fn in_store(control: &'static dyn EndpointSource, dialer: D, store: StoreRef) -> Self {
        // What this dialer can do is the store's to say to an opener, which has no dialer.
        store.get().with(|t| t.verifies_nodes = D::VERIFIES_NODES);
        Self {
            control,
            dialer,
            generation: None,
            rows: BoundedVec::new(),
            periods: BoundedVec::new(),
            store,
            next_id: 0,
            actions: Actions::new(),
            inbound: Inbound::new(),
            hang_ups: FixedVec::new(),
        }
    }

    /// The dialer, for a caller that needs to reach the sessions it holds.
    pub fn dialer(&mut self) -> &mut D {
        &mut self.dialer
    }

    /// Where every endpoint stands, in the order the list named them.
    pub fn states(&self) -> impl Iterator<Item = (&str, SlotState)> + '_ {
        self.rows.iter().filter_map(|row| {
            let endpoint = row.endpoint()?;
            let state = match self.standing(row) {
                Standing::Waiting { at_ms } => SlotState::Waiting { at_ms },
                Standing::NoLocator => SlotState::Refused(self.refusal(row, endpoint)),
                // An endpoint names no node, so no dial of it can find another one answering.
                // An endpoint is dialled and never waited for, so it is never passive.
                Standing::Live | Standing::Mismatched | Standing::Passive => SlotState::Live,
            };
            Some((endpoint, state))
        })
    }

    /// Where every node asked for by its zid stands, in the order they were asked for.
    pub fn node_states(&self) -> impl Iterator<Item = (&DirectoryZid, NodeState)> + '_ {
        self.rows.iter().filter_map(|row| {
            let Key::Node(name) = &row.key else {
                return None;
            };
            let state = match self.standing(row) {
                Standing::Live => NodeState::Live,
                Standing::Passive => NodeState::Passive,
                Standing::Waiting { at_ms } => NodeState::Waiting { at_ms },
                Standing::NoLocator => NodeState::NoHint,
                Standing::Mismatched => NodeState::Mismatched,
            };
            Some((name.zid(), state))
        })
    }

    /// Where one peer stands.
    fn standing(&self, row: &Row<D::Session>) -> Standing {
        match self.store.get().with(|t| t.planner.state(&row.key)) {
            Some(PeerConnectionState::NoLocator) => Standing::NoLocator,
            Some(PeerConnectionState::Backoff) => Standing::Waiting {
                at_ms: row.due.map_or(0, |due| due.at_ms),
            },
            Some(PeerConnectionState::IdentityMismatch) => Standing::Mismatched,
            Some(PeerConnectionState::Passive) => Standing::Passive,
            // The manager tells a machine that a session came up, that a dial failed, or that
            // another node answered, so no other refusal is a state a peer is in.
            _ => Standing::Live,
        }
    }

    /// R2834 — the sessions this manager holds right now, with the endpoint
    /// each was dialled for, in the list's order. A session is here from its
    /// dial until the manager sees it end, so it may still be handshaking; a
    /// caller that reports sessions asks each one whether it is established.
    /// The sessions of nodes are not here: they have no endpoint, and a caller that pairs this
    /// with [`Self::states`] by position must not find one in it. They are
    /// [`Self::node_sessions`].
    pub fn sessions(&self) -> impl Iterator<Item = (&str, &D::Session)> + '_ {
        self.rows.iter().filter_map(|row| {
            let held = row.held.as_ref()?;
            Some((row.endpoint()?, &held.session))
        })
    }

    /// The sessions this manager holds with the nodes it was asked to open by their zid, with
    /// the zid each was dialled for, in the order the nodes were asked for. As
    /// [`Self::sessions`], a session is here from its dial until the manager sees it end, so it
    /// may still be handshaking. A node's session is a session of the node like any other: the
    /// code that declares on the node's sessions and reports them reads these beside the others.
    pub fn node_sessions(&self) -> impl Iterator<Item = (&DirectoryZid, &D::Session)> + '_ {
        self.rows.iter().filter_map(|row| {
            let held = row.held.as_ref()?;
            match &row.key {
                Key::Node(name) => Some((name.zid(), &held.session)),
                Key::Endpoint(_) => None,
            }
        })
    }

    /// Why this build has no candidate for `row`'s endpoint.
    fn refusal(&self, row: &Row<D::Session>, endpoint: &str) -> DialRefused {
        if row.multi_link {
            return DialRefused::MultiLinkGroup;
        }
        // The endpoint is refused by the dialer when it is refused at all; a refusal the
        // dialer no longer gives (it was a group the list has since split) falls back to the
        // one an unreadable endpoint is.
        D::classify(endpoint)
            .err()
            .unwrap_or(DialRefused::Unsupported)
    }

    /// `source` confirms that the node `zid` may be reached at `locator`, for `lifetime`: the
    /// hint a node asked for by its zid is dialled at (decision D3). A build states a node's
    /// hints this way (`Declared`), and a scouting Hello of the node gives them (`Hello`).
    pub fn confirm_locator(
        &mut self,
        zid: DirectoryZid,
        locator: &str,
        source: LocatorSource,
        now_ms: u64,
        lifetime: Lifetime,
    ) -> Result<(), DirectoryRefusal> {
        self.store.get().with(|t| {
            t.now_ms = t.now_ms.max(now_ms);
            t.directory.confirm(zid, locator, source, now_ms, lifetime)
        })?;
        // A build with no room for nodes holds none to start.
        let Some(name) = NodeName::of(zid) else {
            return Ok(());
        };
        // A node that was opened before anything could be dialled for it waits in `NoLocator`,
        // which only a start leaves: the hint is what it waited for, so it starts again with no
        // second `open` (decision D15). Any other state is a node that is held or being reached,
        // and is left as it is.
        let key = Key::Node(name);
        if self.rows.iter().any(|row| row.key == key)
            && self.store.get().with(|t| t.planner.state(&key))
                == Some(PeerConnectionState::NoLocator)
        {
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                let _ = planner.open(key, ports, next_id, emit);
            });
        }
        Ok(())
    }

    /// The opener of this manager's nodes, for the code that serves a request to hold a peer by
    /// its zid (a lifecycle `open`), which runs where the manager does not. `None` when the
    /// manager's store is not a `static`: an opener outlives any one borrow of the manager, and
    /// only the slot profile's store is declared where one can be held.
    pub fn node_opener(&self) -> Option<NodeOpener> {
        match &self.store {
            StoreRef::Static(store) => Some(NodeOpener::in_store(store)),
            #[cfg(not(feature = "session-slot"))]
            StoreRef::Boxed(_) => None,
        }
    }

    /// Take the nodes an opener accepted since the last tick, and hold each as if
    /// [`Self::open_node`] had been asked here. An open the tables refuse by now (the hint
    /// lapsed between the request and this tick) leaves no row, and is asked again.
    #[cfg(not(feature = "lifecycle-verbs"))]
    #[inline(never)]
    fn serve_requests(&mut self, now_ms: u64) {
        loop {
            let next = self.store.get().with(|t| {
                if t.requests.is_empty() {
                    None
                } else {
                    Some(t.requests.remove(0))
                }
            });
            let Some(asked) = next else {
                return;
            };
            let _ = self.start_node(asked.zid, asked.passive, now_ms);
        }
    }

    /// Take what requests made outside the loop asked of each node since the last tick, in the
    /// order a node's flags keep: a node leaving is closed (and taken again if an open came after),
    /// otherwise it is taken if it was asked for, and its session ended if a reset ordered it.
    #[cfg(feature = "lifecycle-verbs")]
    #[inline(never)]
    fn serve_requests(&mut self, now_ms: u64) {
        loop {
            let next = self.store.get().with(|t| {
                if t.requests.is_empty() {
                    None
                } else {
                    Some(t.requests.remove(0))
                }
            });
            let Some(asked) = next else {
                return;
            };
            // Only a close sets `withdraw`, and only a reset sets `closing` without it.
            if cfg!(feature = "lifecycle-close") && asked.withdraw {
                self.close_node(&asked.zid, now_ms);
                if asked.reopen {
                    let _ = self.start_node(asked.zid, asked.passive, now_ms);
                }
                continue;
            }
            if asked.open {
                let _ = self.start_node(asked.zid, asked.passive, now_ms);
            }
            #[cfg(feature = "lifecycle-reset")]
            if asked.closing {
                self.reset_node(&asked.zid, now_ms);
            }
        }
    }

    /// Say which nodes this manager holds a row for, where an opener reads it.
    #[cfg(not(feature = "lifecycle-verbs"))]
    fn mirror_held(&self) {
        self.store.get().with(|t| {
            t.held.clear();
            for row in self.rows.iter() {
                if let Key::Node(name) = &row.key {
                    // As many rows for nodes as the limit, which the mirror is sized by.
                    let passive = matches!(
                        t.planner.state(&row.key),
                        Some(PeerConnectionState::Passive | PeerConnectionState::PassiveUp)
                    );
                    let _ = t.held.push(HeldNode {
                        zid: *name.zid(),
                        passive,
                    });
                }
            }
        });
    }

    /// Say which nodes this manager holds a row for, where a request made outside the loop
    /// reads it: each node's links and the state of its machine, as of now.
    #[cfg(feature = "lifecycle-verbs")]
    fn mirror_held(&self) {
        self.store.get().with(|t| {
            t.held.clear();
            for row in self.rows.iter() {
                if let Key::Node(name) = &row.key {
                    let zid = name.zid();
                    let node = HeldNode {
                        zid: *zid,
                        passive: matches!(
                            t.planner.state(&row.key),
                            Some(PeerConnectionState::Passive | PeerConnectionState::PassiveUp)
                        ),
                        links: u32::from(row.held.is_some()).saturating_add(u32::from(
                            self.inbound.iter().any(|(node, _)| node == zid),
                        )),
                        #[cfg(feature = "lifecycle-status")]
                        state: t
                            .planner
                            .state(&row.key)
                            .unwrap_or(PeerConnectionState::Idle),
                    };
                    // As many rows for nodes as the limit, which the mirror is sized by.
                    let _ = t.held.push(node);
                }
            }
        });
    }

    /// `source` no longer confirms any hint of the node `zid`.
    pub fn withdraw_locators(&mut self, zid: &DirectoryZid, source: LocatorSource) {
        self.store.get().with(|t| t.directory.withdraw(zid, source));
    }

    /// Hold a session with the node `zid`, dialled at what the directory knows of it (decision D6:
    /// a lifecycle `open`). A node already held is unchanged, and one that had no hint to dial
    /// resolves again. A node nothing can be dialled for yet takes its row all the same, and its
    /// machine says it has no locator until a source confirms one (decision D15). The node is
    /// refused, and takes no row, when its dial could not be told from one to another node, or
    /// when the node holds as many as it was built for.
    pub fn open_node(&mut self, zid: DirectoryZid, now_ms: u64) -> Result<(), NodeRefusal> {
        self.hold_node(zid, OpenMode::Dial, now_ms)
    }

    /// Hold the node `zid` in the passive form of `open` (decision D10): the node's own session
    /// is waited for and nothing is dialled. A node already held is unchanged; one held for
    /// dialling is not made passive, since a dialling intent is the stronger.
    pub fn open_node_passive(&mut self, zid: DirectoryZid, now_ms: u64) -> Result<(), NodeRefusal> {
        self.hold_node(zid, OpenMode::Passive, now_ms)
    }

    /// Hold the node `zid` as a request made outside the loop asked: dialling it, or waiting
    /// for it.
    fn start_node(
        &mut self,
        zid: DirectoryZid,
        passive: bool,
        now_ms: u64,
    ) -> Result<(), NodeRefusal> {
        let mode = if passive {
            OpenMode::Passive
        } else {
            OpenMode::Dial
        };
        self.hold_node(zid, mode, now_ms)
    }

    fn hold_node(
        &mut self,
        zid: DirectoryZid,
        mode: OpenMode,
        now_ms: u64,
    ) -> Result<(), NodeRefusal> {
        if !D::VERIFIES_NODES {
            return Err(NodeRefusal::Unverifiable);
        }
        // A build with no room for nodes has no name for one.
        let Some(name) = NodeName::of(zid) else {
            return Err(NodeRefusal::NoRoom);
        };
        let key = Key::Node(name);
        if !self.rows.iter().any(|row| row.key == key) {
            let held = self
                .rows
                .iter()
                .filter(|row| matches!(row.key, Key::Node(_)))
                .count();
            // Written so that it holds for any value of the limit, none included.
            if MAX_PEER_NODES.saturating_sub(held) == 0 {
                return Err(NodeRefusal::NoRoom);
            }
            // Fewer than `MAX_PEER_NODES` nodes are held and the endpoints fit their rows, so
            // the row fits; one that did not could only be a defect.
            if self.rows.push(Row::new(key, None, false)).is_err() {
                return Err(NodeRefusal::NoRoom);
            }
        }
        self.mirror_held();
        self.drive(now_ms, &mut |planner, ports, next_id, emit| {
            // The table holds as many peers as the rows do.
            let _ = match mode {
                OpenMode::Dial => planner.open(key, ports, next_id, emit),
                OpenMode::Passive => planner.open_passive(key, ports, next_id, emit),
            };
        });
        // The mirror says whether the node is waited for, which the machine has just decided.
        self.mirror_held();
        Ok(())
    }

    /// Hold each peer a build declares, as if its locator had been confirmed `Declared` and the
    /// node opened by its zid, in the order they are listed. The first that cannot be held stops
    /// the list and is named, since a node that silently lost a peer it was built to hold would
    /// run and be wrong; the ones before it stay held.
    pub fn hold_declared(
        &mut self,
        peers: &[DeclaredPeer],
        now_ms: u64,
    ) -> Result<(), DeclaredRefusal> {
        for (index, peer) in peers.iter().enumerate() {
            self.confirm_locator(
                peer.zid,
                peer.locator,
                LocatorSource::Declared,
                now_ms,
                Lifetime::Permanent,
            )
            .map_err(|why| DeclaredRefusal::Locator(index, why))?;
            let dialable = self
                .store
                .get()
                .with(|t| first_dialable(&t.directory, &peer.zid, now_ms, D::classify).is_some());
            if !dialable {
                return Err(DeclaredRefusal::Undialable(index));
            }
            self.open_node(peer.zid, now_ms)
                .map_err(|why| DeclaredRefusal::Node(index, why))?;
        }
        Ok(())
    }

    /// Stop holding the node `zid`: the session it holds, and the session of any endpoint that
    /// reached the same node, is hung up (decision D6: a lifecycle `close`), and the node is
    /// dialled no more. The hints stay: they are the directory's, and a later `open` uses them.
    pub fn close_node(&mut self, zid: &DirectoryZid, now_ms: u64) {
        // A build with no room for nodes has no machine of the node's own: the endpoints that
        // reached it are stopped all the same.
        let key = NodeName::of(*zid).map(Key::Node);
        self.drive(now_ms, &mut |planner, ports, next_id, emit| {
            planner.withdraw(zid, key, ports, next_id, emit);
        });
        let held = match key {
            Some(key) => self.row_mut(&key).and_then(|row| row.held.take()),
            None => None,
        };
        if let Some(held) = held {
            let face = held.face;
            self.dialer.hang_up(held.session);
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                planner.dial_ended(face, DialEnd::Failed, ports, next_id, emit);
            });
        }
        // The machine's stop closed the session the node opened here, if it held one; a node that
        // leaves the table leaves no session behind it whatever state its machine was in.
        let _ = self.release_inbound(zid);
        if let Some(key) = key {
            self.store.get().with(|t| t.planner.forget(&key));
            self.periods.retain(|(k, _)| *k != key);
            self.rows.retain(|row| row.key != key);
        }
        self.mirror_held();
    }

    /// End the session the node `zid` holds and keep the node in the intent (decision D6: a
    /// lifecycle `reset`): its machine is told the session was lost, and dials again after its
    /// wait, or, held under a passive intent, waits for the node's next session (decision D10).
    /// A node with no session is unchanged.
    #[cfg(feature = "lifecycle-reset")]
    pub fn reset_node(&mut self, zid: &DirectoryZid, now_ms: u64) {
        let held = match NodeName::of(*zid) {
            Some(name) => self
                .row_mut(&Key::Node(name))
                .and_then(|row| row.held.take()),
            None => None,
        };
        if let Some(held) = held {
            let (face, up) = (held.face, held.up);
            self.dialer.hang_up(held.session);
            // As `observe` tells it: a session that was up is down, one still being dialled is a
            // dial that failed. Either way the machine waits and dials the node again.
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                if up {
                    planner.face_down(face, ports, next_id, emit);
                } else {
                    planner.dial_ended(face, DialEnd::Failed, ports, next_id, emit);
                }
            });
        } else if let Some(face) = self.release_inbound(zid) {
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                planner.face_down(face, ports, next_id, emit);
            });
        }
        self.mirror_held();
    }

    /// Let go of the session the node `zid` opened to this node, if its machine holds one: the
    /// order to end it is kept for the shell, which holds the session, and the face the planner
    /// held it as is handed back.
    fn release_inbound(&mut self, zid: &DirectoryZid) -> Option<u64> {
        let at = self.inbound.iter().position(|(node, _)| node == zid)?;
        let (_, face) = self.inbound.swap_remove(at);
        if !self.hang_ups.contains(zid) {
            // One order per node, and each node is held once.
            let _ = self.hang_ups.push(*zid);
        }
        Some(face)
    }

    /// Hand `hang_up` each node whose session to this node, which the node opened and its
    /// machine held, the machines let go of since the last call (a `close`, or a `reset`, of a
    /// node held under a passive intent: decision D10). Those sessions were accepted by the
    /// shell and are not the manager's, so ending them is the shell's: it ends every running
    /// session whose link's key proved that zid, before it next reports the sessions it holds
    /// ([`Self::inbound_sessions`]), so a session on its way out is not held again.
    pub fn take_inbound_hang_ups(&mut self, mut hang_up: impl FnMut(&DirectoryZid)) {
        for zid in self.hang_ups.iter() {
            hang_up(zid);
        }
        self.hang_ups.clear();
    }

    /// Say which nodes have a session of their own to this node whose key proved their zid, as
    /// of now (decision D10): `zids` is every such node, from the running sessions the node
    /// accepted. A node waiting under a passive intent whose zid is among them holds that
    /// session. A session a machine holds that is no longer among them has ended, and its
    /// machine is told it was lost, whatever state the machine has moved to since it took the
    /// session (a dialling `open` of a node held this way keeps the session as its own). A node
    /// in any other state is left as it is: the accept policy admitted or refused the session
    /// before this was asked.
    pub fn inbound_sessions(&mut self, zids: &[DirectoryZid], now_ms: u64) {
        let mut at = 0usize;
        while let Some(&(zid, face)) = self.inbound.get(at) {
            if zids.contains(&zid) {
                // Below the table's length.
                at = at.wrapping_add(1);
                continue;
            }
            self.inbound.swap_remove(at);
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                planner.face_down(face, ports, next_id, emit);
            });
        }
        for at in 0..self.rows.len() {
            let Some(Key::Node(name)) = self.rows.get(at).map(|row| row.key) else {
                continue;
            };
            let (key, zid) = (Key::Node(name), *name.zid());
            if !zids.contains(&zid)
                || self.store.get().with(|t| t.planner.state(&key))
                    != Some(PeerConnectionState::Passive)
            {
                continue;
            }
            let mut held = None;
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                // A face of the planner's own numbering, as a dial is given: the planner holds
                // the session by it until the session is gone.
                let id = *next_id;
                *next_id = next_id.saturating_add(1);
                if planner.inbound_up(key, id, ports, next_id, emit) {
                    held = Some(id);
                }
            });
            if let Some(face) = held {
                // A node waits once, so it takes one of the places the nodes it holds have.
                let _ = self.inbound.push((zid, face));
            }
        }
        self.mirror_held();
    }

    /// Advance to `now_ms`: reconcile a new list, take the nodes an opener asked for, notice
    /// sessions that came up or ended, and dial what is due.
    pub fn tick(&mut self, now_ms: u64) {
        self.store.get().with(|t| t.now_ms = now_ms);
        if self.generation != Some(self.control.generation()) {
            let (generation, list) = self.control.endpoints();
            self.reconcile(&list, now_ms);
            self.generation = Some(generation);
        }
        self.store.get().with(|t| t.directory.expire(now_ms));
        self.serve_requests(now_ms);
        self.observe(now_ms);
        self.fire_due(now_ms);
        // The mirror is read outside the loop (the status of a node), so it is as of this tick.
        #[cfg(feature = "lifecycle-verbs")]
        self.mirror_held();
    }

    /// Run one call of the planner against this profile's ports, and take what it asked for.
    ///
    /// A dial that does not start is a failed attempt of the endpoint's outage, which the
    /// planner is told of in the next turn of this loop and answers with a wait and no further
    /// dial. It is a loop and not a call back into this function, so that no call of the
    /// manager is its own callee and the worst chain of calls under a tick is a bound.
    ///
    /// The call is a trait object and not a type parameter: this function and `ask` hold the
    /// loop, the ports and the table, and the thirteen calls of the manager would each have its
    /// own copy of them, one for every closure type. A call through the object is a few cycles
    /// in a path that dials a router, and the copies were 1.7 KB of text.
    ///
    /// The actions are one buffer that every call fills and every turn reads in place: handed
    /// back by value, the six of them (about 300 bytes) were a copy in `ask`, one in this frame
    /// and one more for `take`, on the stack of the thread that ticks the manager.
    fn drive(&mut self, now_ms: u64, call: &mut PlannerCall<'_, D>) {
        let mut failed: FixedVec<u64, 6> = FixedVec::new();
        self.actions.clear();
        self.ask(now_ms, call);
        loop {
            self.take(now_ms, &mut failed);
            let Some(id) = failed.pop() else {
                return;
            };
            // The turn after a failed dial asks for no dial, so the list only shrinks.
            self.actions.clear();
            self.ask(now_ms, &mut |planner, ports, next_id, emit| {
                planner.dial_ended(id, DialEnd::Failed, ports, next_id, emit);
            });
        }
    }

    /// One call of the planner against this profile's ports, and what it asked for, pushed to
    /// `self.actions`.
    fn ask(&mut self, now_ms: u64, call: &mut PlannerCall<'_, D>) {
        let next_id = &mut self.next_id;
        let actions = &mut self.actions;
        self.store.get().with(|tables| {
            let mut ports = Ports {
                dialer: core::marker::PhantomData,
                rows: &self.rows,
                periods: &mut self.periods,
                directory: &tables.directory,
                now_ms,
            };
            call(&mut tables.planner, &mut ports, next_id, &mut |action| {
                // At most one of each kind per call and `Actions` holds six.
                let _ = actions.push(action);
            })
        });
    }

    /// Take the actions of one call: start the dials, arm the waits, hang up the sessions.
    /// The faces of the dials that did not start go to `failed`.
    fn take(&mut self, now_ms: u64, failed: &mut FixedVec<u64, 6>) {
        // By index, one action at a time: the actions are a field of `self`, which the arms
        // below borrow whole.
        for at in 0..self.actions.len() {
            match self.actions.get(at) {
                Some(&PeerAction::Dial { id, key, .. }) => match self.dial_peer(&key, now_ms) {
                    Ok(session) => {
                        if let Some(row) = self.row_mut(&key) {
                            row.held = Some(Held {
                                face: id,
                                session,
                                up: false,
                            });
                        }
                    }
                    // `Refused` is the answer `classify` already gave, so a dial that finds it
                    // is the dialer disagreeing with itself; it is a failed attempt and the
                    // endpoint waits, which cannot do harm.
                    Err(_) => {
                        // At most six actions, so at most six dials.
                        let _ = failed.push(id);
                    }
                },
                Some(&PeerAction::Retry {
                    key,
                    generation,
                    after_ms,
                    ..
                }) => {
                    if let Some(row) = self.row_mut(&key) {
                        row.due = Some(Due {
                            generation,
                            at_ms: now_ms.saturating_add(after_ms),
                        });
                    }
                }
                Some(&PeerAction::Close { id }) => self.hang_up_face(id),
                None => {}
            }
        }
    }

    /// Dial `key`: an endpoint at its own text, a node at the first live hint of the directory
    /// that this build can dial, FOR the node. The planner asked for the dial having found there
    /// was something to dial, and nothing moves the rows or the directory between that and here,
    /// so a peer with nothing to dial now is the dialer disagreeing with itself, a failed attempt.
    ///
    /// Out of line, so that the locator it holds (sixty-four bytes of a node's hint) is a frame of
    /// the dial and not of the loop that ticks the manager.
    #[inline(never)]
    fn dial_peer(&mut self, key: &Key, now_ms: u64) -> Result<D::Session, DialFailed> {
        match key {
            Key::Endpoint(_) => {
                let endpoint = self
                    .rows
                    .iter()
                    .find(|row| row.key == *key)
                    .and_then(|row| row.endpoint.as_ref())
                    .ok_or(DialFailed::Unreachable)?;
                self.dialer.dial(endpoint)
            }
            Key::Node(name) => {
                let zid = name.zid();
                // Read out of the critical section: a dial is not made inside one.
                let locator: Option<EndpointText> = self.store.get().with(|t| {
                    first_dialable(&t.directory, zid, now_ms, D::classify)
                        .and_then(|locator| EndpointText::try_from(locator).ok())
                });
                let locator = locator.ok_or(DialFailed::Unreachable)?;
                self.dialer.dial_for(&locator, zid)
            }
        }
    }

    fn row_mut(&mut self, key: &Key) -> Option<&mut Row<D::Session>> {
        self.rows.iter_mut().find(|row| row.key == *key)
    }

    /// The lowest slot no endpoint's row holds. A freed slot is the next endpoint's, which is why
    /// `reconcile` forgets a peer in the planner before it drops its row.
    fn free_slot(&self) -> Option<u8> {
        (0..=u8::MAX).find(|slot| !self.rows.iter().any(|row| row.key == Key::Endpoint(*slot)))
    }

    /// Hang up the session held as face `id`: one a row's dial opened here, one a node opened to
    /// this node by the shell that holds it.
    fn hang_up_face(&mut self, id: u64) {
        let held = self
            .rows
            .iter_mut()
            .find(|row| row.held.as_ref().is_some_and(|held| held.face == id))
            .and_then(|row| row.held.take());
        if let Some(held) = held {
            self.dialer.hang_up(held.session);
            return;
        }
        let node = self
            .inbound
            .iter()
            .find(|(_, face)| *face == id)
            .map(|(node, _)| *node);
        if let Some(node) = node {
            let _ = self.release_inbound(&node);
        }
    }

    /// Tell each machine whose session came up or ended.
    fn observe(&mut self, now_ms: u64) {
        for at in 0..self.rows.len() {
            let Some(row) = self.rows.get_mut(at) else {
                continue;
            };
            let node = match &row.key {
                Key::Node(name) => Some(*name.zid()),
                Key::Endpoint(_) => None,
            };
            let Some(held) = row.held.as_mut() else {
                continue;
            };
            let face = held.face;
            let was_up = held.up;
            let came_up = !was_up && self.dialer.established(&mut held.session);
            let remote = if came_up {
                self.dialer.remote(&held.session)
            } else {
                None
            };
            if came_up {
                held.up = true;
            }
            // A session to a node that names another node is not one to the node, whatever
            // the dialer's handshake let through (decision D4): it is hung up, and the dial
            // is the mismatch of a stale hint.
            if matches!((node, remote), (Some(expected), Some(named)) if expected != named) {
                if let Some(held) = self.rows.get_mut(at).and_then(|row| row.held.take()) {
                    self.dialer.hang_up(held.session);
                }
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    planner.dial_ended(face, DialEnd::Mismatch, ports, next_id, emit);
                });
                continue;
            }
            let ended = self.dialer.ended(&mut held.session);
            let mut up = was_up || came_up;
            if came_up {
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    planner.dial_ended(face, DialEnd::Established { remote }, ports, next_id, emit);
                });
            }
            let Some(how) = ended else {
                continue;
            };
            if !up && how == Ended::AfterEstablished {
                // A dialer that does not say when a session comes up says only that it did, at
                // its end: the machine is told it was up, and then that it was lost.
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    planner.dial_ended(
                        face,
                        DialEnd::Established { remote: None },
                        ports,
                        next_id,
                        emit,
                    );
                });
                up = true;
            }
            // The session is over: nothing is left to hang up, and its handle goes.
            if let Some(row) = self.rows.get_mut(at) {
                row.held = None;
            }
            if up {
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    planner.face_down(face, ports, next_id, emit);
                });
            } else {
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    planner.dial_ended(face, DialEnd::Failed, ports, next_id, emit);
                });
            }
        }
    }

    /// Dial the endpoints whose wait is up.
    fn fire_due(&mut self, now_ms: u64) {
        let mut due: FixedVec<(Key, u64), PEERS> = FixedVec::new();
        for row in self.rows.iter_mut() {
            if let Some(timer) = row.due {
                if now_ms >= timer.at_ms {
                    row.due = None;
                    // At most one timer per row, and the table has a row each.
                    let _ = due.push((row.key, timer.generation));
                }
            }
        }
        for (key, generation) in due {
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                planner.retry_due(key, generation, ports, next_id, emit);
            });
        }
    }

    // Out of line: it runs when the list moves, which for an image-built list is once, and it holds
    // the list, the rows that stay and the rows it builds, a few KB. Inlined into `tick` those sit
    // under the loop of the node for its whole life, beneath every receive.
    #[inline(never)]
    fn reconcile(&mut self, list: &ConnectEndpoints, now_ms: u64) {
        // An empty group names nothing to dial.
        let dialable = |e: &ConnectEntry| !e.endpoint.is_empty();
        // Whether the entry is one locator of a group of several, which this node cannot
        // open as one transport.
        let in_group = |e: &ConnectEntry| e.group.is_some_and(|g| group_len(list, g.index) > 1);
        // A node is not the list's to name: it stays until it is closed. An endpoint is
        // named as it was held: one the list now writes as a member of a group of several
        // (or no longer does) is another entry, so its session is hung up and the row is
        // made again, as the rows were compared whole before they were keyed by peer.
        let named = |row: &Row<D::Session>| match row.endpoint() {
            Some(endpoint) => list.iter().any(|entry| {
                dialable(entry)
                    && entry.endpoint.as_str() == endpoint
                    && in_group(entry) == row.multi_link
            }),
            None => true,
        };

        // Hang up what the list no longer names: stop the machine (a session it holds is
        // hung up by the close that asks for), then hang up what is still held (a session
        // still handshaking has no face the machine holds), and forget the endpoint.
        let mut gone: FixedVec<Key, { caps::MAX_STATIC_CONNECT }> = FixedVec::new();
        for row in self.rows.iter() {
            if !named(row) {
                // One row per endpoint, and the table has as many rows as this holds.
                let _ = gone.push(row.key);
            }
        }
        for key in gone {
            self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                planner.stop(&key, ports, next_id, emit);
            });
            if let Some(held) = self.row_mut(&key).and_then(|row| row.held.take()) {
                let face = held.face;
                self.dialer.hang_up(held.session);
                // A dial the machine stopped is abandoned, and its end is the planner's to
                // clear.
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    planner.dial_ended(face, DialEnd::Failed, ports, next_id, emit);
                });
            }
            self.store.get().with(|t| t.planner.forget(&key));
            self.periods.retain(|(k, _)| *k != key);
            self.rows.retain(|row| row.key != key);
        }

        // A new endpoint is due now, and a refused one is given another chance, since a
        // rewrite is what could change it. R2841 — upstream opens a group of several
        // locators as ONE transport over all its locators (`allOf`, the only strategy its
        // runtime implements); an MCU session holds one link, so each is refused by name
        // rather than dialled as separate sessions to what is one peer.
        for entry in list.iter().filter(|e| dialable(e)) {
            let multi_link = in_group(entry);
            let held = self
                .rows
                .iter_mut()
                .find(|row| row.endpoint() == Some(entry.endpoint.as_str()));
            let key = match held {
                // A row that stayed was named as it is (`named`), group or not.
                Some(row) => row.key,
                None => {
                    // The list holds as many entries as this table has rows for endpoints, so a
                    // slot is always free and a row always fits; one that did not could only
                    // be a defect.
                    let Some(slot) = self.free_slot() else {
                        continue;
                    };
                    let key = Key::Endpoint(slot);
                    // Built in the table's row: a row is 152 bytes, and as a value it was one
                    // in this frame and one more in `push`'s.
                    if !self
                        .rows
                        .push_with(|| Row::new(key, Some(entry.endpoint.clone()), multi_link))
                    {
                        continue;
                    }
                    key
                }
            };
            // `open` of an endpoint already held or being reached changes nothing; one its
            // machine refused resolves again.
            let state = self.store.get().with(|t| t.planner.state(&key));
            if state == Some(PeerConnectionState::NoLocator) || state.is_none() {
                self.drive(now_ms, &mut |planner, ports, next_id, emit| {
                    let _ = planner.open(key, ports, next_id, emit);
                });
            }
        }

        // Keep the list's order, and the nodes after it in the order they were asked for: each
        // entry's row is moved to the front of the rows not yet placed, which leaves the rest in
        // the order they had. In place: taking the table out and building it again held two
        // copies of it (a kilobyte each) in this frame, under every tick that reconciles. The
        // row moves down by swaps of neighbours and not by `rotate_right(1)`: the library's
        // rotation inlined here holds a row (152 bytes) and a buffer of its own in the frame, a
        // swap holds neither.
        let mut placed = 0usize;
        for entry in list.iter().filter(|e| dialable(e)) {
            let Some(rest) = self.rows.get_mut(placed..) else {
                break;
            };
            if let Some(at) = rest
                .iter()
                .position(|row| row.endpoint() == Some(entry.endpoint.as_str()))
            {
                // `i` is below `at`, a place in `rest`, and `placed` below the rows' length:
                // neither sum wraps.
                for i in (0..at).rev() {
                    rest.swap(i, i.wrapping_add(1));
                }
                placed = placed.wrapping_add(1);
            }
        }
    }
}

type Action = PeerAction<Key, u64, ()>;

#[cfg(all(test, feature = "adminspace-write"))]
mod tests {
    use super::*;
    use crate::admin_host::ConnectControl;
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::RefCell;

    /// A dialer that records what it was asked and ends sessions on demand.
    #[derive(Default)]
    struct FakeDialer {
        dials: RefCell<Vec<String>>,
        hang_ups: Vec<String>,
        /// Sessions to end on the next `ended` call, and how.
        endings: Vec<(String, Ended)>,
        /// Sessions that are established now, and the zid each names.
        up: Vec<(String, Option<[u8; CREDENTIAL_ZID_BYTES]>)>,
        /// Answer every dial with `Exhausted`.
        exhausted: bool,
        /// The dials made for a node: the locator and the zid it was made for.
        dials_for: RefCell<Vec<(String, DirectoryZid)>>,
    }

    impl Dialer for FakeDialer {
        type Session = String;

        const VERIFIES_NODES: bool = true;

        /// The session of a dial made for a node is the locator and `@`, so that a test can
        /// tell it from an endpoint's and have the dialer say it is up or has ended.
        fn dial_for(&mut self, endpoint: &str, node: &DirectoryZid) -> Result<String, DialFailed> {
            self.dials_for
                .borrow_mut()
                .push((String::from(endpoint), *node));
            Ok(alloc::format!("{endpoint}@"))
        }

        fn classify(endpoint: &str) -> Result<(), DialRefused> {
            if endpoint.starts_with("serial/") {
                return Err(DialRefused::Unsupported);
            }
            Ok(())
        }

        fn dial(&mut self, endpoint: &str) -> Result<String, DialFailed> {
            if self.exhausted {
                return Err(DialFailed::Exhausted);
            }
            self.dials.borrow_mut().push(String::from(endpoint));
            Ok(String::from(endpoint))
        }

        fn established(&mut self, session: &mut String) -> bool {
            self.up.iter().any(|(s, _)| s == session)
        }

        fn remote(&self, session: &String) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
            self.up
                .iter()
                .find(|(s, _)| s == session)
                .and_then(|(_, zid)| *zid)
        }

        fn ended(&mut self, session: &mut String) -> Option<Ended> {
            let i = self.endings.iter().position(|(e, _)| e == session)?;
            Some(self.endings.remove(i).1)
        }

        fn hang_up(&mut self, session: String) {
            self.hang_ups.push(session);
        }
    }

    fn write(control: &'static ConnectControl, list: &[&str]) {
        let mut body = String::from("[");
        for (i, e) in list.iter().enumerate() {
            if i > 0 {
                body.push(',');
            }
            body.push('"');
            body.push_str(e);
            body.push('"');
        }
        body.push(']');
        control.apply_for_test(body.as_bytes());
    }

    fn dials(m: &mut ConnectManager<FakeDialer>) -> Vec<String> {
        m.dialer().dials.borrow_mut().drain(..).collect()
    }

    #[test]
    fn a_written_list_is_dialled_at_once_and_an_empty_one_dials_nothing() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        m.tick(0);
        std::assert!(dials(&mut m).is_empty(), "no list, no dial");

        write(&CONTROL, &["udp/10.0.0.1:7447", "udp/10.0.0.2:7447"]);
        m.tick(5);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447", "udp/10.0.0.2:7447"]);
        std::assert!(m.states().all(|(_, s)| s == SlotState::Live));
        // R2834 — every live slot's session is reachable, with its endpoint.
        let held: Vec<(&str, &String)> = m.sessions().collect();
        std::assert_eq!(
            held,
            [
                ("udp/10.0.0.1:7447", &String::from("udp/10.0.0.1:7447")),
                ("udp/10.0.0.2:7447", &String::from("udp/10.0.0.2:7447")),
            ]
        );
    }

    /// Failures before establishing are ONE outage and the wait grows on
    /// upstream's default, 1 s then 2 s; a session that had been up and then
    /// drops starts again from 1 s.
    #[test]
    fn re_dials_follow_upstreams_schedule_per_outage() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:7447"]);
        m.tick(0);
        std::assert_eq!(dials(&mut m).len(), 1);

        let fail = |m: &mut ConnectManager<FakeDialer>, how| {
            m.dialer()
                .endings
                .push((String::from("udp/10.0.0.1:7447"), how));
        };

        fail(&mut m, Ended::BeforeEstablished);
        m.tick(100);
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Waiting { at_ms: 1100 }
        );
        m.tick(1099);
        std::assert!(dials(&mut m).is_empty(), "not before the wait is up");
        m.tick(1100);
        std::assert_eq!(dials(&mut m).len(), 1, "re-dialled when due");

        fail(&mut m, Ended::BeforeEstablished);
        m.tick(1200);
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Waiting { at_ms: 3200 },
            "the same outage: the wait grew to 2 s"
        );
        m.tick(3200);
        std::assert_eq!(dials(&mut m).len(), 1);

        fail(&mut m, Ended::AfterEstablished);
        m.tick(9000);
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Waiting { at_ms: 10000 },
            "a new outage starts from 1 s again"
        );
    }

    /// A dialer that says when a session comes up gives the same schedule: a session
    /// that was seen up and then dropped starts again from the first wait, and one that
    /// is up is Live, not waiting.
    #[test]
    fn a_session_seen_up_and_then_lost_starts_the_schedule_over() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:7447"]);
        m.tick(0);
        std::assert_eq!(dials(&mut m).len(), 1);

        // Two failed attempts first, so the wait has grown.
        m.dialer()
            .endings
            .push((String::from("udp/10.0.0.1:7447"), Ended::BeforeEstablished));
        m.tick(100);
        m.tick(1100);
        std::assert_eq!(dials(&mut m).len(), 1);

        m.dialer()
            .up
            .push((String::from("udp/10.0.0.1:7447"), Some([0xab; 16])));
        m.tick(1500);
        std::assert_eq!(m.states().next().unwrap().1, SlotState::Live);

        m.dialer().up.clear();
        m.dialer()
            .endings
            .push((String::from("udp/10.0.0.1:7447"), Ended::AfterEstablished));
        m.tick(9000);
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Waiting { at_ms: 10000 },
            "the first wait again, not the grown one"
        );
    }

    /// A node that cannot afford a session right now is not refused: the
    /// endpoint waits its period like a dial nobody answered, and is dialled
    /// once the node can.
    #[test]
    fn an_exhausted_dial_waits_its_period_and_is_not_refused() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(
            &CONTROL,
            FakeDialer {
                exhausted: true,
                ..FakeDialer::default()
            },
            &STORE,
        );
        write(&CONTROL, &["udp/10.0.0.1:7447"]);
        m.tick(0);
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Waiting { at_ms: 1000 }
        );
        m.tick(1000);
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Waiting { at_ms: 3000 },
            "still the same outage: the wait grew"
        );
        m.dialer().exhausted = false;
        m.tick(3000);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447"]);
    }

    /// R2841 — upstream's group element: a group of one locator is dialled
    /// like a bare endpoint; a group of several is one session over several
    /// links, refused by name and never dialled; an empty group names nothing.
    #[test]
    fn a_group_of_one_is_dialled_and_a_group_of_several_is_refused() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        CONTROL.apply_for_test(
            br#"[{ strategy: "allOf", locators: ["udp/10.0.0.1:1", "udp/10.0.0.2:1"] },
                 { strategy: "allOf", locators: ["udp/10.0.0.3:1"] },
                 { strategy: "oneOf", locators: [] }]"#,
        );
        m.tick(0);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.3:1"]);
        let states: Vec<(String, SlotState)> =
            m.states().map(|(e, s)| (String::from(e), s)).collect();
        std::assert_eq!(
            states,
            [
                (
                    String::from("udp/10.0.0.1:1"),
                    SlotState::Refused(DialRefused::MultiLinkGroup)
                ),
                (
                    String::from("udp/10.0.0.2:1"),
                    SlotState::Refused(DialRefused::MultiLinkGroup)
                ),
                (String::from("udp/10.0.0.3:1"), SlotState::Live),
            ]
        );
    }

    /// An endpoint that is up when a rewrite makes it a member of a group of several is
    /// hung up and refused with the others (the lane's step 6: a group of two is refused
    /// whole, the live member included), and a group split again is dialled again.
    #[test]
    fn a_live_endpoint_made_a_group_member_is_hung_up_and_refused() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:1"]);
        m.tick(0);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:1"]);
        std::assert_eq!(m.states().next().unwrap().1, SlotState::Live);

        CONTROL.apply_for_test(
            br#"[{ strategy: "allOf", locators: ["udp/10.0.0.1:1", "udp/10.0.0.2:9"] }]"#,
        );
        m.tick(1);
        std::assert_eq!(m.dialer().hang_ups, vec![String::from("udp/10.0.0.1:1")]);
        std::assert_eq!(m.sessions().count(), 0, "a refused member holds no session");
        let states: Vec<SlotState> = m.states().map(|(_, s)| s).collect();
        std::assert_eq!(
            states,
            [
                SlotState::Refused(DialRefused::MultiLinkGroup),
                SlotState::Refused(DialRefused::MultiLinkGroup),
            ]
        );
        std::assert!(dials(&mut m).is_empty(), "a group is never dialled");

        write(&CONTROL, &["udp/10.0.0.1:1"]);
        m.tick(2);
        std::assert_eq!(
            dials(&mut m),
            ["udp/10.0.0.1:1"],
            "a group split is dialled again"
        );
        std::assert_eq!(m.states().next().unwrap().1, SlotState::Live);
    }

    #[test]
    fn an_endpoint_the_list_drops_is_hung_up_and_one_it_cannot_dial_waits_for_a_rewrite() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:7447", "serial//dev/ttyS0"]);
        m.tick(0);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447"]);
        std::assert_eq!(
            m.states().nth(1).unwrap().1,
            SlotState::Refused(DialRefused::Unsupported)
        );
        m.tick(60_000);
        std::assert!(
            dials(&mut m).is_empty(),
            "a refused endpoint is not retried"
        );

        write(&CONTROL, &["serial//dev/ttyS0"]);
        m.tick(60_001);
        std::assert_eq!(m.dialer().hang_ups, vec![String::from("udp/10.0.0.1:7447")]);
        std::assert_eq!(m.sessions().count(), 0, "a refused slot holds no session");
        std::assert_eq!(
            m.states().next().unwrap().1,
            SlotState::Refused(DialRefused::Unsupported),
            "a rewrite tries the refused endpoint again, and it is refused again"
        );
    }

    /// An endpoint the list drops while its session is up is hung up too, and the machine
    /// it leaves behind holds nothing: the list written again with it is a new endpoint,
    /// dialled at once.
    #[test]
    fn a_dropped_endpoint_with_a_session_up_is_hung_up_and_a_rewrite_dials_it_afresh() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:7447"]);
        m.tick(0);
        m.dialer()
            .up
            .push((String::from("udp/10.0.0.1:7447"), None));
        m.tick(10);
        std::assert_eq!(dials(&mut m).len(), 1);

        write(&CONTROL, &["udp/10.0.0.2:7447"]);
        m.tick(20);
        std::assert_eq!(m.dialer().hang_ups, vec![String::from("udp/10.0.0.1:7447")]);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.2:7447"]);
        std::assert_eq!(m.states().count(), 1, "the dropped endpoint is gone");

        write(&CONTROL, &["udp/10.0.0.1:7447", "udp/10.0.0.2:7447"]);
        m.dialer().up.clear();
        m.tick(30);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447"], "dialled afresh");
    }

    /// The manager is a local of the node's loop, which runs on a stack of a few KB on the
    /// smallest image, so it does not carry the machines of its peers (the planner's table): they
    /// are in a [`PeerStore`] it only refers to. A manager that held them would pass every other
    /// test here and overflow that stack, which round 3613 did and this bound exists to refuse.
    ///
    /// What is asked is that the manager is its own fields and nothing the size of the planner:
    /// its bytes beyond the sum of its fields' (padding) are fewer than the planner's, so a field
    /// that held the planner would be red whatever the machines weigh. Comparing the manager with
    /// the store does not read this: machines lighter than the manager's own rows leave the store
    /// the smaller with every machine in it. Turned red by a field of the manager that holds a
    /// [`PeerPlanner`], or by a manager past the 4 KiB its stack allows.
    #[test]
    fn the_manager_does_not_carry_the_machines_of_its_peers() {
        use core::mem::size_of;
        let manager = size_of::<ConnectManager<FakeDialer>>();
        let planner = size_of::<Planner>();
        let fields = size_of::<&'static dyn EndpointSource>()
            + size_of::<FakeDialer>()
            + size_of::<Option<u32>>()
            + size_of::<Rows<<FakeDialer as Dialer>::Session>>()
            + size_of::<Periods>()
            + size_of::<StoreRef>()
            + size_of::<u64>()
            + size_of::<Actions>()
            + size_of::<Inbound>()
            + size_of::<FixedVec<DirectoryZid, MAX_PEER_NODES>>();
        let padding = manager.saturating_sub(fields);
        std::assert!(
            padding < planner,
            "the manager is {manager} bytes, {padding} beyond its fields: room for the planner \
             and its machines ({planner} bytes), which are the store's"
        );
        std::assert!(
            manager < 4 * 1024,
            "the manager is {manager} bytes: it is carrying more than its rows and references"
        );
    }

    /// The list is a set: an endpoint written twice is one endpoint, one session.
    #[test]
    fn an_endpoint_written_twice_is_one_endpoint() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:7447", "udp/10.0.0.1:7447"]);
        m.tick(0);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447"]);
        std::assert_eq!(m.states().count(), 1);
    }

    /// The nodes a build is asked to hold by their zid are `MAX_PEER_NODES`, and the default is
    /// none, so a node-holding test has a build that states some (`WZ_LIMIT_MAX_PEER_NODES`, as
    /// the leg that counts these tests does). A build that states none refuses every open for
    /// want of room, which is what is asserted of it.
    fn nodes_asked_for() -> bool {
        MAX_PEER_NODES != 0
    }

    const NODE_A: DirectoryZid = [0xa1; CREDENTIAL_ZID_BYTES];
    const NODE_B: DirectoryZid = [0xb2; CREDENTIAL_ZID_BYTES];

    fn declare(m: &mut ConnectManager<FakeDialer>, zid: DirectoryZid, locator: &str) {
        m.confirm_locator(
            zid,
            locator,
            LocatorSource::Declared,
            0,
            Lifetime::Permanent,
        )
        .expect("the directory has a row for the hint");
    }

    /// A node whose zid the build was told a locator of is dialled at that locator, FOR the zid,
    /// and held beside the endpoints the list names, which a rewrite of the list leaves alone.
    #[test]
    fn a_node_with_a_hint_is_dialled_for_its_zid_beside_the_endpoints() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            std::assert_eq!(m.open_node(NODE_A, 0), Err(NodeRefusal::NoRoom));
            return;
        }
        write(&CONTROL, &["udp/10.0.0.1:7447"]);
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        m.tick(0);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447"]);

        std::assert_eq!(m.open_node(NODE_A, 1), Ok(()));
        let made: Vec<(String, DirectoryZid)> =
            m.dialer().dials_for.borrow_mut().drain(..).collect();
        std::assert_eq!(made, [(String::from("udp/10.0.0.9:7447"), NODE_A)]);
        std::assert_eq!(m.node_states().count(), 1);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        std::assert_eq!(m.states().count(), 1, "the endpoints are the list's alone");
        let nodes: Vec<(DirectoryZid, String)> = m
            .node_sessions()
            .map(|(zid, session)| (*zid, session.clone()))
            .collect();
        std::assert_eq!(nodes, [(NODE_A, String::from("udp/10.0.0.9:7447@"))]);
        std::assert_eq!(
            m.sessions().count(),
            1,
            "a node's session is not an endpoint's: states and sessions pair by position"
        );

        write(&CONTROL, &["udp/10.0.0.2:7447"]);
        m.tick(2);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.2:7447"]);
        std::assert_eq!(
            m.node_states().count(),
            1,
            "a rewrite of the list leaves the node"
        );
        std::assert!(m.dialer().hang_ups.iter().all(|s| !s.ends_with('@')));
    }

    /// A build that declares its peers holds each by its zid from the call, dialled at the locator
    /// it declared and FOR the zid, with no verb asked; the first it cannot hold is named by its
    /// place in the list.
    #[test]
    fn the_peers_a_build_declares_are_held_with_no_verb_and_the_first_refused_is_named() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        let peers = [
            DeclaredPeer {
                zid: NODE_A,
                locator: "udp/10.0.0.9:7447",
            },
            DeclaredPeer {
                zid: NODE_B,
                locator: "serial//dev/ttyS0",
            },
        ];
        if !nodes_asked_for() {
            // A build with no room for a node has no row for its hint either: the first peer is
            // refused, by its place, at one or the other.
            std::assert!(matches!(
                m.hold_declared(&peers[..1], 0),
                Err(DeclaredRefusal::Locator(0, _) | DeclaredRefusal::Node(0, NodeRefusal::NoRoom))
            ));
            return;
        }
        std::assert_eq!(m.hold_declared(&peers[..1], 0), Ok(()));
        let made: Vec<(String, DirectoryZid)> =
            m.dialer().dials_for.borrow_mut().drain(..).collect();
        std::assert_eq!(made, [(String::from("udp/10.0.0.9:7447"), NODE_A)]);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        // Held again is unchanged, and a peer nothing can dial is refused by its place.
        std::assert_eq!(
            m.hold_declared(&peers, 1),
            Err(DeclaredRefusal::Undialable(1))
        );
        std::assert_eq!(m.node_states().count(), 1);
    }

    /// An open for a node nothing can be dialled for takes its row (decision D15): the machine
    /// says it has no locator, a hint this build cannot dial changes nothing, and the first it
    /// can dial starts the node with no second open. A close removes the row.
    #[test]
    fn a_node_nothing_can_be_dialled_for_is_held_until_a_hint_is_confirmed() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        std::assert_eq!(m.open_node(NODE_A, 0), Ok(()));
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::NoHint);
        std::assert!(m.dialer().dials_for.borrow().is_empty());

        declare(&mut m, NODE_A, "serial//dev/ttyS0");
        std::assert_eq!(
            m.node_states().next().unwrap().1,
            NodeState::NoHint,
            "a hint this build cannot dial is not one"
        );
        std::assert!(m.dialer().dials_for.borrow().is_empty());

        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        let made: Vec<(String, DirectoryZid)> =
            m.dialer().dials_for.borrow_mut().drain(..).collect();
        std::assert_eq!(made, [(String::from("udp/10.0.0.9:7447"), NODE_A)]);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
    }

    /// The row an open took for a node with no locator is removed by a close, so a node asked
    /// for and then given up does not hold a place of the bounded table.
    #[test]
    fn a_close_removes_the_row_of_a_node_that_had_no_locator() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        std::assert_eq!(m.open_node(NODE_A, 0), Ok(()));
        std::assert_eq!(m.node_states().count(), 1);
        m.close_node(&NODE_A, 1);
        std::assert_eq!(m.node_states().count(), 0);
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert!(
            m.dialer().dials_for.borrow().is_empty(),
            "a node that was closed is not started by a hint"
        );
    }

    /// A build with no room for nodes names a peer by the byte of its slot alone: a node's name
    /// has no value there, so no name, row or action can be a node's.
    #[test]
    fn a_name_is_the_slot_alone_where_the_build_holds_no_node() {
        let expected = if MAX_PEER_NODES == 0 {
            1
        } else {
            1 + CREDENTIAL_ZID_BYTES
        };
        std::assert_eq!(core::mem::size_of::<Key>(), expected);
        std::assert_eq!(NodeName::of(NODE_A).is_some(), MAX_PEER_NODES != 0);
    }

    /// A close names a node: the endpoint whose session reached it is hung up and not dialled
    /// again, whether or not the build has room to hold the node itself, and an endpoint that
    /// reached another node is left as it was.
    #[test]
    fn a_close_hangs_up_the_endpoint_that_reached_the_node_in_every_build() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        write(&CONTROL, &["udp/10.0.0.1:7447", "udp/10.0.0.2:7447"]);
        m.tick(0);
        std::assert_eq!(dials(&mut m), ["udp/10.0.0.1:7447", "udp/10.0.0.2:7447"]);
        m.dialer()
            .up
            .push((String::from("udp/10.0.0.1:7447"), Some(NODE_A)));
        m.dialer()
            .up
            .push((String::from("udp/10.0.0.2:7447"), Some(NODE_B)));
        m.tick(1);

        m.close_node(&NODE_A, 2);
        std::assert_eq!(
            m.dialer().hang_ups,
            ["udp/10.0.0.1:7447"],
            "the session that reached A, and not the one that reached B"
        );
        m.tick(60_000);
        std::assert!(
            dials(&mut m).is_empty(),
            "a withdrawn endpoint waits for an open, and the other is still up"
        );
    }

    /// Decision D10: a node held under the passive form of `open` is waited for and not dialled,
    /// though a hint is there; the session it opens is held, its loss is waited out, and a
    /// dialling `open` is the other start event and dials it.
    #[test]
    fn a_passive_node_is_waited_for_and_a_dialling_open_dials_it_as_well() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(m.open_node_passive(NODE_A, 0), Ok(()));
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Passive);
        m.tick(1_000);
        std::assert!(
            m.dialer().dials_for.borrow().is_empty(),
            "a hint is there, and nothing is dialled"
        );

        m.inbound_sessions(&[NODE_B], 2_000);
        std::assert_eq!(
            m.node_states().next().unwrap().1,
            NodeState::Passive,
            "another node's session is not this node's"
        );
        m.inbound_sessions(&[NODE_A], 2_000);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        m.inbound_sessions(&[], 3_000);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Passive);
        std::assert!(m.dialer().dials_for.borrow().is_empty());

        std::assert_eq!(m.open_node(NODE_A, 4_000), Ok(()));
        let made: Vec<(String, DirectoryZid)> =
            m.dialer().dials_for.borrow_mut().drain(..).collect();
        std::assert_eq!(made, [(String::from("udp/10.0.0.9:7447"), NODE_A)]);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);

        // A node dialled is not made passive by a passive open, and a session the peer opens
        // changes nothing of a node whose intent dials.
        std::assert_eq!(m.open_node_passive(NODE_A, 5_000), Ok(()));
        m.inbound_sessions(&[NODE_A], 5_000);
        m.inbound_sessions(&[], 6_000);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        std::assert!(m.dialer().dials_for.borrow().is_empty());
    }

    /// Decision D10: the opener a request is made through takes the passive form, and a dialling
    /// `open` of a node held that way is the one that changes it; asked twice, either is the same.
    #[test]
    fn the_opener_takes_a_passive_open_and_a_dialling_open_changes_it() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        let opener = m.node_opener().expect("a static store has an opener");
        if !nodes_asked_for() {
            return;
        }
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(opener.open_passive(&NODE_A), Ok(()));
        std::assert_eq!(opener.open_passive(&NODE_A), Ok(()));
        std::assert_eq!(m.node_states().count(), 0, "nothing is held until the tick");
        m.tick(1);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Passive);
        std::assert!(m.dialer().dials_for.borrow().is_empty());
        std::assert_eq!(opener.open_passive(&NODE_A), Ok(()));
        m.tick(2);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Passive);

        std::assert_eq!(opener.open(&NODE_A), Ok(()));
        m.tick(3);
        std::assert_eq!(
            m.dialer().dials_for.borrow().len(),
            1,
            "the other start event"
        );
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        std::assert_eq!(opener.open_passive(&NODE_A), Ok(()));
        m.tick(4);
        std::assert_eq!(m.dialer().dials_for.borrow().len(), 1);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
    }

    /// The orders to end a session a node opened, as the shell that holds those sessions takes them.
    fn hang_ups(m: &mut ConnectManager<FakeDialer>) -> Vec<DirectoryZid> {
        let mut taken = Vec::new();
        m.take_inbound_hang_ups(|zid| taken.push(*zid));
        taken
    }

    /// Decision D10: the session a node opened to this one and its machine holds is the shell's,
    /// which accepted it, so a `close` of the node hands the shell the order to end it, once. A
    /// session of a node nobody waits for is no order, the dialer holds none of these sessions,
    /// and the session reported again before the shell has ended it is held by nobody.
    #[test]
    fn a_close_of_a_passive_node_orders_the_shell_to_end_the_session_it_opened() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        std::assert_eq!(m.open_node_passive(NODE_A, 0), Ok(()));
        m.inbound_sessions(&[NODE_A, NODE_B], 1_000);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        std::assert!(
            hang_ups(&mut m).is_empty(),
            "nothing is let go of while the node is held"
        );

        m.close_node(&NODE_A, 2_000);
        std::assert_eq!(
            hang_ups(&mut m),
            [NODE_A],
            "the closed node's session, and not the session of a node nobody waits for"
        );
        std::assert!(hang_ups(&mut m).is_empty(), "an order is handed over once");
        std::assert_eq!(m.node_states().count(), 0);
        std::assert!(
            m.dialer().hang_ups.is_empty(),
            "the dialer holds no session a node opened"
        );

        m.inbound_sessions(&[NODE_A], 3_000);
        std::assert_eq!(m.node_states().count(), 0, "the node left the intent");
        std::assert!(hang_ups(&mut m).is_empty());
    }

    /// Decision D10: a dialling `open` of a node that holds the session it opened keeps that
    /// session as its own, and when the shell no longer reports the session the machine is told it
    /// was lost and dials the node after its wait. A machine that was not told would hold the node
    /// by a session that no longer exists.
    #[test]
    fn a_session_a_dialling_open_took_over_from_a_passive_one_is_lost_when_it_ends() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(m.open_node_passive(NODE_A, 0), Ok(()));
        m.inbound_sessions(&[NODE_A], 1_000);
        std::assert_eq!(m.open_node(NODE_A, 2_000), Ok(()));
        std::assert!(
            m.dialer().dials_for.borrow().is_empty(),
            "the session the node holds is the one the open asks for"
        );
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);

        m.inbound_sessions(&[], 3_000);
        std::assert!(
            matches!(m.node_states().next().unwrap().1, NodeState::Waiting { .. }),
            "the session is lost, and the machine waits to dial the node"
        );
        std::assert!(
            hang_ups(&mut m).is_empty(),
            "a session that ended is no order"
        );
        m.tick(60_000);
        let made: Vec<(String, DirectoryZid)> =
            m.dialer().dials_for.borrow_mut().drain(..).collect();
        std::assert_eq!(made, [(String::from("udp/10.0.0.9:7447"), NODE_A)]);
    }

    /// A dialer that does not hold a session to the node it was made for is not asked to dial one:
    /// the session would be to whichever node answered the hint.
    #[test]
    fn a_dialer_that_cannot_verify_a_node_opens_none() {
        struct Plain;
        impl Dialer for Plain {
            type Session = ();
            fn dial(&mut self, _endpoint: &str) -> Result<(), DialFailed> {
                Ok(())
            }
            fn ended(&mut self, _session: &mut ()) -> Option<Ended> {
                None
            }
            fn hang_up(&mut self, _session: ()) {}
        }
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, Plain, &STORE);
        std::assert_eq!(m.open_node(NODE_A, 0), Err(NodeRefusal::Unverifiable));
    }

    /// The node holds as many nodes as it was built for, and a further open is refused.
    #[test]
    fn a_node_past_the_built_capacity_is_refused() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        for at in (1u8..).take(MAX_PEER_NODES) {
            let zid = [at; CREDENTIAL_ZID_BYTES];
            declare(&mut m, zid, "udp/10.0.0.9:7447");
            std::assert_eq!(m.open_node(zid, 0), Ok(()));
        }
        let over = [0xee; CREDENTIAL_ZID_BYTES];
        declare(&mut m, over, "udp/10.0.0.9:7447");
        std::assert_eq!(m.open_node(over, 0), Err(NodeRefusal::NoRoom));
        std::assert_eq!(m.node_states().count(), MAX_PEER_NODES);
        // One already held is not another: asking again changes nothing.
        std::assert_eq!(m.open_node([1; CREDENTIAL_ZID_BYTES], 0), Ok(()));
        std::assert_eq!(m.node_states().count(), MAX_PEER_NODES);
    }

    /// The opener answers outside the loop with what the node knows without it, and the
    /// manager holds the node it accepted at its next tick.
    #[test]
    fn the_opener_accepts_a_node_and_the_next_tick_holds_it() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        let opener = m.node_opener().expect("a static store has an opener");
        if !nodes_asked_for() {
            std::assert_eq!(opener.open(&NODE_A), Err(NodeRefusal::NoRoom));
            return;
        }
        m.tick(0);
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(opener.open(&NODE_A), Ok(()));
        std::assert_eq!(
            opener.open(&NODE_A),
            Ok(()),
            "a second open of it is the same open"
        );
        std::assert_eq!(
            m.node_states().count(),
            0,
            "nothing is held until the loop ticks"
        );
        m.tick(1);
        let made: Vec<(String, DirectoryZid)> =
            m.dialer().dials_for.borrow_mut().drain(..).collect();
        std::assert_eq!(made, [(String::from("udp/10.0.0.9:7447"), NODE_A)]);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);
        std::assert_eq!(
            opener.open(&NODE_A),
            Ok(()),
            "a node that is held is not another"
        );

        m.close_node(&NODE_A, 2);
        std::assert_eq!(m.node_states().count(), 0);
        std::assert_eq!(
            opener.open(&NODE_A),
            Ok(()),
            "a closed node can be opened again"
        );
        m.tick(3);
        std::assert_eq!(m.node_states().count(), 1);
    }

    /// An opener takes a node whether or not anything can be dialled for it (decision D15), and a
    /// flood of opens for zids nobody advertised is refused by the room and not by a guess about
    /// what is reachable. A refused open leaves nothing to take.
    #[test]
    fn the_opener_refuses_what_the_node_cannot_hold() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        let opener = m.node_opener().expect("a static store has an opener");
        if !nodes_asked_for() {
            return;
        }
        for at in (1u8..).take(MAX_PEER_NODES) {
            let zid = [at; CREDENTIAL_ZID_BYTES];
            std::assert_eq!(opener.open(&zid), Ok(()));
        }
        let over = [0xee; CREDENTIAL_ZID_BYTES];
        std::assert_eq!(
            opener.open(&over),
            Err(NodeRefusal::NoRoom),
            "the nodes asked for and not yet taken count against the room"
        );
        m.tick(1);
        std::assert_eq!(m.node_states().count(), MAX_PEER_NODES);
        std::assert_eq!(opener.open(&over), Err(NodeRefusal::NoRoom));
    }

    /// Each refusal of a node is one word of the lifecycle's open vocabulary, and no two share
    /// one.
    #[test]
    fn a_refusal_of_a_node_is_one_word_of_the_open_vocabulary() {
        let words = [
            (NodeRefusal::Unverifiable, OpenOutcome::Unverifiable),
            (NodeRefusal::NoRoom, OpenOutcome::NoRoom),
        ];
        for (refusal, outcome) in words {
            std::assert_eq!(OpenOutcome::from(refusal), outcome);
        }
    }

    /// An opener is made from the store alone, so an image declares it in a `static` beside the
    /// store before any manager exists. Until a manager is made over the store it says
    /// `Unverifiable`, and once there is one it answers for that manager's dialer.
    #[test]
    fn an_opener_made_from_the_store_alone_answers_for_the_manager_made_after_it() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        static OPENER: NodeOpener = NodeOpener::in_store(&STORE);
        std::assert_eq!(OPENER.open(&NODE_A), Err(NodeRefusal::Unverifiable));
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            std::assert_eq!(OPENER.open(&NODE_A), Err(NodeRefusal::NoRoom));
            return;
        }
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(OPENER.open(&NODE_A), Ok(()));
        m.tick(1);
        std::assert_eq!(m.node_states().count(), 1);
    }

    /// A dialer that cannot hold a session to the node it dials for has an opener that says so,
    /// whatever the directory knows.
    #[test]
    fn the_opener_of_a_dialer_that_cannot_verify_says_so() {
        struct Plain;
        impl Dialer for Plain {
            type Session = ();
            fn dial(&mut self, _endpoint: &str) -> Result<(), DialFailed> {
                Ok(())
            }
            fn ended(&mut self, _session: &mut ()) -> Option<Ended> {
                None
            }
            fn hang_up(&mut self, _session: ()) {}
        }
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let m = ConnectManager::in_static_store(&CONTROL, Plain, &STORE);
        let opener = m.node_opener().expect("a static store has an opener");
        std::assert_eq!(opener.open(&NODE_A), Err(NodeRefusal::Unverifiable));
    }

    /// A session that comes up naming another node than the one asked for is no session to it,
    /// whatever the dialer let through: it is hung up, and the machine refuses the node as one
    /// another answered for (decision D4), so it is not dialled again until it is opened.
    #[test]
    fn a_session_that_names_another_node_is_hung_up() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(m.open_node(NODE_A, 0), Ok(()));
        m.dialer()
            .up
            .push((String::from("udp/10.0.0.9:7447@"), Some(NODE_B)));
        m.tick(10);
        std::assert_eq!(
            m.dialer().hang_ups,
            vec![String::from("udp/10.0.0.9:7447@")],
            "the session of another node is not kept"
        );
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Mismatched);
        m.dialer().up.clear();
        m.tick(60_000);
        std::assert_eq!(
            m.dialer().dials_for.borrow().len(),
            1,
            "a node another answered for is not dialled again by waiting"
        );
    }

    /// A `close` of a node hangs up its session and takes its row, and leaves the hints: they are
    /// the directory's, and a later `open` dials them again.
    #[test]
    fn closing_a_node_hangs_it_up_and_keeps_its_hints() {
        static CONTROL: ConnectControl = ConnectControl::new(true);
        static STORE: PeerStore = PeerStore::new();
        let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
        if !nodes_asked_for() {
            return;
        }
        declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
        std::assert_eq!(m.open_node(NODE_A, 0), Ok(()));
        m.dialer()
            .up
            .push((String::from("udp/10.0.0.9:7447@"), Some(NODE_A)));
        m.tick(10);
        std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Live);

        m.close_node(&NODE_A, 20);
        std::assert_eq!(
            m.dialer().hang_ups,
            vec![String::from("udp/10.0.0.9:7447@")]
        );
        std::assert_eq!(m.node_states().count(), 0);

        m.dialer().up.clear();
        std::assert_eq!(
            m.open_node(NODE_A, 30),
            Ok(()),
            "the hint outlived the node"
        );
        std::assert_eq!(m.dialer().dials_for.borrow().len(), 2);
    }

    /// The tests of the verbs the fixed node serves, compiled with all three of them.
    #[cfg(all(
        feature = "lifecycle-close",
        feature = "lifecycle-reset",
        feature = "lifecycle-status"
    ))]
    mod lifecycle_verbs {
        use super::*;
        use wz_session_core::lifecycle_monitor::{decide, Asker, Channel, Object, Request};
        use wz_session_core::lifecycle_node::Commander;

        /// Whether `policy` permits `verb` to `commander`, as the monitor decides a request of a
        /// verb the node binds.
        fn grants(policy: &dyn Policy, verb: Verb, commander: Commander<'_>) -> bool {
            let request = Request {
                subject: commander,
                verb,
                object: Object {
                    peer: "1f",
                    generation: None,
                    key: None,
                    digest: None,
                },
                channel: Channel::Query,
            };
            decide(policy, true, &request).permits()
        }

        /// A node under test: the verbs of the store under the permits a case's world states, with the
        /// number of times it was told to order a close counted, as the heap profile's test counts it.
        struct CasePermits(wz_session_core::lifecycle_contract::verbs::Permits);

        /// The owner of the pipe is given what the case permits; no zid is.
        impl Policy for CasePermits {
            fn pipe_commands(&self, verb: Verb) -> bool {
                match verb {
                    Verb::Open => true,
                    Verb::Close => self.0.close,
                    Verb::Reset => self.0.reset,
                    Verb::Status => self.0.status,
                    Verb::Configure => false,
                }
            }
            fn each_grant(&self, _verb: Verb, _visit: &mut dyn FnMut(Grant<'_>) -> bool) {}
        }

        struct Counting<N> {
            inner: N,
            orders: core::cell::Cell<u32>,
        }

        impl<N: LifecycleNode> LifecycleNode for Counting<N> {
            fn binds(&self, verb: Verb) -> bool {
                self.inner.binds(verb)
            }
            fn monitor(&self) -> Monitor<'_> {
                self.inner.monitor()
            }
            fn open(&self, peer: &Zid, mode: OpenMode) -> OpenOutcome {
                self.inner.open(peer, mode)
            }
            fn withdraw(&self, peer: &Zid) {
                self.inner.withdraw(peer);
            }
            fn order_close(&self, peer: &Zid) -> CloseOrder {
                self.orders.set(self.orders.get() + 1);
                self.inner.order_close(peer)
            }
            fn take_generation(&self, peer: &Zid, generation: u64) -> Generation {
                self.inner.take_generation(peer, generation)
            }
            fn links(&self, peer: &Zid) -> SessionLinks {
                self.inner.links(peer)
            }
            fn read_machines(&self, peer: &Zid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
                self.inner.read_machines(peer, read);
            }
        }

        /// A manager over a store of its own, with the peer a case's world holds established (one
        /// session, as a fixed node holds a node), and the node that serves the verbs of that store.
        fn world_of(
            case: &wz_session_core::lifecycle_contract::verbs::SessionCase,
            full_generations: bool,
        ) -> (ConnectManager<FakeDialer>, Counting<StoreNode<CasePermits>>) {
            use wz_session_core::credential_identity::zid_from_key_text;
            use wz_session_core::lifecycle_contract::verbs::HELD;
            let store: &'static PeerStore =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(PeerStore::new()));
            let control: &'static ConnectControl =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(ConnectControl::new(true)));
            let mut m = ConnectManager::in_static_store(control, FakeDialer::default(), store);
            let held = zid_from_key_text(HELD).expect("a zid");
            if case.world.open_links == 1 {
                declare(&mut m, held, "udp/10.0.0.9:7447");
                std::assert_eq!(m.open_node(held, 0), Ok(()));
                m.dialer()
                    .up
                    .push((String::from("udp/10.0.0.9:7447@"), Some(held)));
                m.tick(1);
            } else {
                m.tick(1);
            }
            let node = Counting {
                inner: StoreNode::new(store, CasePermits(case.world.permits)),
                orders: core::cell::Cell::new(0),
            };
            if full_generations {
                // Every place of the record taken by other peers.
                for at in (0u8..).take(MAX_PEER_NODES) {
                    let other = [0xe0 + at; CREDENTIAL_ZID_BYTES];
                    std::assert_eq!(node.take_generation(&other, 1), Generation::Taken);
                }
            }
            (m, node)
        }

        fn serve_case(
            case: &wz_session_core::lifecycle_contract::verbs::SessionCase,
            profile: wz_session_core::lifecycle_contract::verbs::Profile,
            full_generations: bool,
        ) {
            use wz_session_core::lifecycle_contract::verbs::{judge_session, Request};
            use wz_session_core::lifecycle_node::{lifecycle_verdict, Command};
            use wz_session_core::text_out::FixedText;
            let (_manager, node) = world_of(case, full_generations);
            let answers: Vec<Option<String>> = case
                .requests
                .iter()
                .map(|request| {
                    let command = match *request {
                        Request::Close(peer) => Command::Close { peer },
                        Request::Reset(peer, generation) => Command::Reset { peer, generation },
                        Request::Status(peer) => Command::Status { peer },
                    };
                    let mut out = FixedText::<256>::new();
                    lifecycle_verdict(&node, command, Asker::PIPE, &mut out);
                    std::assert!(!out.overflowed());
                    Some(String::from(out.prefix()))
                })
                .collect();
            let seen: Vec<Option<&str>> = answers.iter().map(Option::as_deref).collect();
            judge_session(case, profile, &seen, node.orders.get())
                .unwrap_or_else(|violation| std::panic!("{violation:?}: {seen:?}"));
        }

        /// The fixed-memory node answers the table of every verb that the heap profile answers
        /// (decision D7), on the cases a node that holds one session per peer can be put in. The
        /// reset of a peer the node holds nothing of is run twice: with room in its record of
        /// generations, where it answers as the heap profile does, and with the record full, where it
        /// refuses by name.
        #[test]
        fn the_fixed_node_conforms_to_the_table_of_every_verb() {
            use wz_session_core::lifecycle_contract::verbs::{Profile, SESSION_CASES};
            if !nodes_asked_for() {
                return;
            }
            let mut ran = 0;
            for case in SESSION_CASES
                .iter()
                .filter(|c| c.reachable_with_one_link_per_peer())
            {
                serve_case(case, Profile::Heap, false);
                if case.fixed.is_some() {
                    serve_case(case, Profile::Fixed, true);
                }
                ran += 1;
            }
            std::assert!(ran >= 7, "the cases a fixed node can be put in: {ran}");
        }

        /// A reset ends the session and keeps the node in the intent, so the machine dials again
        /// after its wait; a close ends it and the node is dialled no more.
        #[test]
        fn a_reset_dials_again_and_a_close_does_not() {
            use wz_session_core::lifecycle_node::{lifecycle_verdict, Command};
            use wz_session_core::text_out::FixedText;
            static CONTROL: ConnectControl = ConnectControl::new(true);
            static STORE: PeerStore = PeerStore::new();
            if !nodes_asked_for() {
                return;
            }
            let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
            let node = StoreNode::new(&STORE, CasePermits(all_permits()));
            declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
            std::assert_eq!(m.open_node(NODE_A, 0), Ok(()));
            m.dialer()
                .up
                .push((String::from("udp/10.0.0.9:7447@"), Some(NODE_A)));
            m.tick(1);
            std::assert_eq!(m.dialer().dials_for.borrow().len(), 1);

            // The order is kept until the loop's next tick, and the tick carries it out.
            let mut out = FixedText::<256>::new();
            lifecycle_verdict(
                &node,
                Command::Reset {
                    peer: "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
                    generation: "1",
                },
                Asker::PIPE,
                &mut out,
            );
            std::assert_eq!(out.prefix(), "{\"verdict\":\"resetting\",\"links\":1}");
            std::assert!(
                m.dialer().hang_ups.is_empty(),
                "nothing is hung up outside the loop"
            );
            m.dialer().up.clear();
            m.tick(2);
            std::assert_eq!(
                m.dialer().hang_ups,
                vec![String::from("udp/10.0.0.9:7447@")]
            );
            std::assert_eq!(m.node_states().count(), 1, "a reset keeps the node");
            // After its wait the machine dials the node again.
            m.tick(60_000);
            std::assert_eq!(m.dialer().dials_for.borrow().len(), 2);

            // A close takes the node out, and nothing dials it again.
            m.dialer()
                .up
                .push((String::from("udp/10.0.0.9:7447@"), Some(NODE_A)));
            m.tick(60_001);
            let mut out = FixedText::<256>::new();
            lifecycle_verdict(
                &node,
                Command::Close {
                    peer: "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
                },
                Asker::PIPE,
                &mut out,
            );
            std::assert_eq!(out.prefix(), "{\"verdict\":\"closing\",\"links\":1}");
            m.tick(60_002);
            std::assert_eq!(m.node_states().count(), 0, "a close takes the node out");
            m.tick(600_000);
            std::assert_eq!(
                m.dialer().dials_for.borrow().len(),
                2,
                "and nothing dials it again"
            );
        }

        /// The answer of the node to one command of the owner of its pipe.
        fn verdict(
            node: &StoreNode<CasePermits>,
            command: wz_session_core::lifecycle_node::Command<'_>,
        ) -> String {
            let mut out = wz_session_core::text_out::FixedText::<256>::new();
            wz_session_core::lifecycle_node::lifecycle_verdict(
                node,
                command,
                Asker::PIPE,
                &mut out,
            );
            std::assert!(!out.overflowed());
            String::from(out.prefix())
        }

        /// Decision D10 through the verbs: a node held by the session it opened to this node has
        /// that session as its link in the status read, a reset ends it through the shell and
        /// leaves the node waiting for the next, which it holds again, and a close ends it and
        /// takes the node out. A session that is no link of the node would answer the reset and
        /// the close with nothing to end.
        #[test]
        fn the_verbs_reach_the_session_a_passive_node_opened() {
            use wz_session_core::lifecycle_node::Command;
            static CONTROL: ConnectControl = ConnectControl::new(true);
            static STORE: PeerStore = PeerStore::new();
            const PEER: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
            if !nodes_asked_for() {
                return;
            }
            let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
            let node = StoreNode::new(&STORE, CasePermits(all_permits()));
            std::assert_eq!(
                verdict(
                    &node,
                    Command::Open {
                        peer: PEER,
                        mode: OpenMode::Passive
                    }
                ),
                "{\"verdict\":\"opening\"}"
            );
            m.tick(1);
            std::assert_eq!(
                verdict(&node, Command::Status { peer: PEER }),
                "{\"verdict\":\"status\",\"links\":{\"open\":0,\"closing\":0},\"intent\":true,\
                 \"machines\":[{\"state\":\"passive\"}]}",
                "waited for, and no session yet"
            );

            m.inbound_sessions(&[NODE_A], 2);
            m.tick(2);
            std::assert_eq!(
                verdict(&node, Command::Status { peer: PEER }),
                "{\"verdict\":\"status\",\"links\":{\"open\":1,\"closing\":0},\"intent\":true,\
                 \"machines\":[{\"state\":\"established\",\"cause\":\"passive\"}]}",
                "the session the node opened is its link"
            );

            // A reset ends that session once, through the shell, and keeps the node waiting.
            std::assert_eq!(
                verdict(
                    &node,
                    Command::Reset {
                        peer: PEER,
                        generation: "1"
                    }
                ),
                "{\"verdict\":\"resetting\",\"links\":1}"
            );
            std::assert!(
                hang_ups(&mut m).is_empty(),
                "nothing is let go of outside the loop"
            );
            m.tick(3);
            std::assert_eq!(hang_ups(&mut m), [NODE_A]);
            std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Passive);
            m.inbound_sessions(&[], 4);
            std::assert_eq!(m.node_states().next().unwrap().1, NodeState::Passive);
            std::assert!(
                m.dialer().dials_for.borrow().is_empty(),
                "nothing is dialled"
            );
            m.inbound_sessions(&[NODE_A], 5);
            std::assert_eq!(
                m.node_states().next().unwrap().1,
                NodeState::Live,
                "the node's next session is held"
            );

            // A close ends it and takes the node out.
            m.tick(6);
            std::assert_eq!(
                verdict(&node, Command::Close { peer: PEER }),
                "{\"verdict\":\"closing\",\"links\":1}"
            );
            m.tick(7);
            std::assert_eq!(hang_ups(&mut m), [NODE_A]);
            std::assert_eq!(m.node_states().count(), 0);
            std::assert!(m.dialer().hang_ups.is_empty());
        }

        /// Decision D12: a list of commanders is per verb and default deny; only a zid the link's
        /// key proved can be on it, a commander nothing proved is on no list, a node with no list
        /// is commanded by nobody, and the owner of a pipe is the pipe's.
        #[test]
        fn a_commander_is_judged_by_the_list_of_the_verb_it_asks() {
            const ADMIN: DirectoryZid = [0x1f; CREDENTIAL_ZID_BYTES];
            const READER: DirectoryZid = [0x2f; CREDENTIAL_ZID_BYTES];
            static ADMINS: [DirectoryZid; 1] = [ADMIN];
            static READERS: [DirectoryZid; 2] = [ADMIN, READER];
            let listed = Commanders {
                open: &ADMINS,
                close: &ADMINS,
                reset: &ADMINS,
                status: &READERS,
            };
            let verbs = [Verb::Open, Verb::Close, Verb::Reset, Verb::Status];
            for verb in verbs {
                std::assert!(
                    grants(&listed, verb, Commander::Verified(&ADMIN)),
                    "{verb:?}"
                );
                std::assert!(!grants(&listed, verb, Commander::Unproven), "{verb:?}");
                std::assert!(
                    !grants(&listed, verb, Commander::Pipe),
                    "a list is no pipe's"
                );
                std::assert!(
                    !grants(&Commanders::NONE, verb, Commander::Verified(&ADMIN)),
                    "a node with no list is commanded by nobody"
                );
            }
            std::assert!(grants(&listed, Verb::Status, Commander::Verified(&READER)));
            for verb in [Verb::Open, Verb::Close, Verb::Reset] {
                std::assert!(
                    !grants(&listed, verb, Commander::Verified(&READER)),
                    "{verb:?}: a zid listed for one verb commands no other"
                );
            }
            std::assert!(!grants(
                &listed,
                Verb::Open,
                Commander::Verified(&[0u8; CREDENTIAL_ZID_BYTES])
            ));

            let with_pipe = PipeOr(listed);
            for verb in verbs {
                std::assert!(grants(&with_pipe, verb, Commander::Pipe), "{verb:?}");
                std::assert!(!grants(&with_pipe, verb, Commander::Unproven), "{verb:?}");
            }
            std::assert!(grants(
                &with_pipe,
                Verb::Status,
                Commander::Verified(&READER)
            ));
            std::assert!(!grants(
                &with_pipe,
                Verb::Open,
                Commander::Verified(&READER)
            ));
        }

        /// Decision D12, step 4: the text a build states its commanders in reads as the bytes a
        /// link's key proves (the number the hex spells, least significant byte first), an empty
        /// text names nobody, and the list is the slice the text named.
        #[test]
        fn a_list_of_commanders_is_read_from_its_text() {
            static NONE: CommanderList<4> = CommanderList::parse("");
            std::assert!(NONE.as_slice().is_empty());

            static ONE: CommanderList<4> = CommanderList::parse("1f");
            let mut one = [0u8; CREDENTIAL_ZID_BYTES];
            one[0] = 0x1f;
            std::assert_eq!(ONE.as_slice(), &[one]);

            static TWO: CommanderList<4> =
                CommanderList::parse("ccbbaa005452,0123456789abcdef0123456789abcdef");
            let mut kit = [0u8; CREDENTIAL_ZID_BYTES];
            kit[..6].copy_from_slice(&[0x52, 0x54, 0x00, 0xaa, 0xbb, 0xcc]);
            let half = [0xef, 0xcd, 0xab, 0x89, 0x67, 0x45, 0x23, 0x01];
            let mut full = [0u8; CREDENTIAL_ZID_BYTES];
            full[..8].copy_from_slice(&half);
            full[8..].copy_from_slice(&half);
            std::assert_eq!(TWO.as_slice(), &[kit, full]);

            let listed = Commanders {
                open: ONE.as_slice(),
                ..Commanders::NONE
            };
            std::assert!(grants(&listed, Verb::Open, Commander::Verified(&one)));
            std::assert!(!grants(&listed, Verb::Open, Commander::Verified(&kit)));
        }

        /// A list fills to the rows it holds, and a text that names one commander more is refused.
        /// Turned red by a list that drops the commander past its rows instead of refusing it.
        #[test]
        #[should_panic(expected = "the text names more commanders than the list holds")]
        fn a_text_naming_more_commanders_than_the_list_holds_is_refused() {
            static FULL: CommanderList<2> = CommanderList::parse("1f,2f");
            std::assert_eq!(FULL.as_slice().len(), 2, "CONTROL: a full list is read");
            let _ = CommanderList::<2>::parse("1f,2f,3f");
        }

        /// Decision D12 end to end through the node's one function: the same request is refused
        /// by name for a commander the list does not name and for one nothing proved, answered
        /// for the one it names, and the node is asked nothing in the first two.
        #[test]
        fn a_listed_commander_is_answered_and_the_others_are_refused_by_name() {
            use wz_session_core::lifecycle_node::{lifecycle_verdict, Command, Verdict};
            use wz_session_core::lifecycle_wire::{RefusedReason, StatusVerdict};
            use wz_session_core::text_out::FixedText;
            const READER: DirectoryZid = [0x2f; CREDENTIAL_ZID_BYTES];
            static READERS: [DirectoryZid; 1] = [READER];
            static STORE: PeerStore = PeerStore::new();
            let node = StoreNode::new(
                &STORE,
                Commanders {
                    status: &READERS,
                    ..Commanders::NONE
                },
            );
            let ask = |commander: Commander<'_>| {
                let mut out = FixedText::<256>::new();
                let asker = Asker {
                    commander,
                    channel: Channel::Query,
                    key: None,
                };
                let verdict = lifecycle_verdict(
                    &node,
                    Command::Status {
                        peer: "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
                    },
                    asker,
                    &mut out,
                );
                (verdict, String::from(out.prefix()))
            };
            let (verdict, _) = ask(Commander::Verified(&READER));
            std::assert!(
                matches!(verdict, Verdict::Status(StatusVerdict::Status { .. })),
                "{verdict:?}"
            );
            for commander in [
                Commander::Verified(&[0x3f; CREDENTIAL_ZID_BYTES]),
                Commander::Unproven,
                Commander::Pipe,
            ] {
                let (verdict, doc) = ask(commander);
                std::assert_eq!(
                    verdict,
                    Verdict::Status(StatusVerdict::Refused(RefusedReason::StatusNotPermitted)),
                    "{doc}"
                );
            }
            // Decision D16: the node's record carries every decision, the permit and the three
            // refusals, each with its subject and reason. Red if a verdict skipped the monitor.
            use wz_session_core::lifecycle_monitor::{Decision, Grounds, Refusal, Subject};
            let mut kept = Vec::new();
            node.decisions()
                .each(|_, row| kept.push((row.subject, row.verb, row.decision)));
            std::assert_eq!(
                kept,
                [
                    (
                        Subject::Verified(READER),
                        Verb::Status,
                        Decision::Permit(Grounds::Granted)
                    ),
                    (
                        Subject::Verified([0x3f; CREDENTIAL_ZID_BYTES]),
                        Verb::Status,
                        Decision::Deny(Refusal::NotListed)
                    ),
                    (
                        Subject::Unproven,
                        Verb::Status,
                        Decision::Deny(Refusal::Unproven)
                    ),
                    (
                        Subject::Pipe,
                        Verb::Status,
                        Decision::Deny(Refusal::PipeNotPermitted)
                    ),
                ]
            );
            std::assert_eq!(node.decisions().made(), 4);
        }

        fn all_permits() -> wz_session_core::lifecycle_contract::verbs::Permits {
            wz_session_core::lifecycle_contract::verbs::Permits {
                close: true,
                reset: true,
                status: true,
            }
        }

        /// An open that comes after a close is taken again once the close has run, in the order the
        /// requests came; a close after an open cancels it; and no request is lost for want of a
        /// place, since an entry exists only for a node the room is already spent on.
        #[test]
        fn requests_made_outside_the_loop_run_in_the_order_they_came() {
            static CONTROL: ConnectControl = ConnectControl::new(true);
            static STORE: PeerStore = PeerStore::new();
            if !nodes_asked_for() {
                return;
            }
            let mut m = ConnectManager::in_static_store(&CONTROL, FakeDialer::default(), &STORE);
            let desk = NodeDesk::in_store(&STORE);
            declare(&mut m, NODE_A, "udp/10.0.0.9:7447");
            std::assert_eq!(desk.open(&NODE_A), Ok(()));
            // A close after an open (the node is not yet taken) cancels the open.
            desk.withdraw(&NODE_A);
            desk.order_close(&NODE_A);
            m.tick(1);
            std::assert_eq!(m.node_states().count(), 0);
            std::assert!(m.dialer().dials_for.borrow().is_empty());

            // An open after a close of a held node: closed first, taken again after.
            std::assert_eq!(desk.open(&NODE_A), Ok(()));
            m.tick(2);
            std::assert_eq!(m.node_states().count(), 1);
            desk.withdraw(&NODE_A);
            desk.order_close(&NODE_A);
            std::assert_eq!(desk.open(&NODE_A), Ok(()));
            m.tick(3);
            std::assert_eq!(
                m.node_states().count(),
                1,
                "taken again once the close has run"
            );
            std::assert_eq!(m.dialer().dials_for.borrow().len(), 2);

            // The room is spent on distinct nodes: a node with several requests is one place.
            for at in (1u8..).take(MAX_PEER_NODES) {
                let zid = [at; CREDENTIAL_ZID_BYTES];
                declare(&mut m, zid, "udp/10.0.0.9:7447");
                let _ = desk.open(&zid);
                desk.withdraw(&zid);
                desk.order_close(&zid);
            }
            // One entry per node, however many requests a node made.
            STORE.with(|t| {
                for (at, entry) in t.requests.iter().enumerate() {
                    std::assert!(
                        !t.requests[at + 1..]
                            .iter()
                            .any(|other| other.zid == entry.zid),
                        "two entries for one node"
                    );
                }
            });
        }

        /// The record of generations is the size of the room, never grows past it, and never
        /// evicts: a peer outside it is refused, and the peers inside keep their answers.
        #[test]
        fn the_record_of_generations_is_the_size_of_the_room_and_never_evicts() {
            static STORE: PeerStore = PeerStore::new();
            let desk = NodeDesk::in_store(&STORE);
            for at in (1u8..).take(MAX_PEER_NODES) {
                let zid = [at; CREDENTIAL_ZID_BYTES];
                std::assert_eq!(desk.take_generation(&zid, 5), Generation::Taken);
                std::assert_eq!(
                    desk.take_generation(&zid, 5),
                    Generation::Duplicate { last: 5 }
                );
                std::assert_eq!(
                    desk.take_generation(&zid, 4),
                    Generation::Duplicate { last: 5 }
                );
                std::assert_eq!(desk.take_generation(&zid, 6), Generation::Taken);
            }
            let outside = [0xee; CREDENTIAL_ZID_BYTES];
            std::assert_eq!(desk.take_generation(&outside, 1), Generation::NoRoom);
            // Still refused after being asked again, and the ones inside are as they were.
            std::assert_eq!(desk.take_generation(&outside, 2), Generation::NoRoom);
            for at in (1u8..).take(MAX_PEER_NODES) {
                let zid = [at; CREDENTIAL_ZID_BYTES];
                std::assert_eq!(
                    desk.take_generation(&zid, 6),
                    Generation::Duplicate { last: 6 }
                );
            }
        }
    }
}
