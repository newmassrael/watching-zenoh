// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The scouting RESPONDER — the half of multicast scouting that makes a node
//! DISCOVERABLE rather than discovering.
//!
//! # What was missing, precisely
//!
//! `scouting_glue` (active mode) and `crate::scout_static` (static mode) are
//! both INITIATOR paths: wz asks who is out there and dials what answers. The
//! mode enum records exactly that — §2.2 lists five states across three modes,
//! and every one of them is a state of a node that is looking. Nothing in wz
//! ever answered a Scout, so a stock zenoh peer running its default
//! `scouting/multicast/listen: true` could not find a wz node at all; it had to
//! be TOLD wz's endpoint with `connect/endpoints`. For a drop-in replacement
//! that is the wrong way round: the existing network is the thing that must not
//! be reconfigured.
//!
//! Note that wz's "passive" mode (§1.4, deferred Phase D+) is NOT this. Passive
//! there means an initiator that re-scouts on a period, with `Cooldown` as its
//! inter-period dwell (§2.2). Answering a Scout is a different axis entirely,
//! which is why it had no name in the mode enum and no sink for the upstream
//! `scouting/multicast/listen` key.
//!
//! # Why this is not a state machine
//!
//! One datagram in, at most one datagram out, no state carried between them.
//! Upstream agrees structurally: `Runtime::responder` is a bare `loop` around
//! `recv_from` with no state of its own (zenoh `net/runtime/orchestrator.rs`
//! :1112-1191). The scouting FSM exists because the INITIATOR has states worth
//! naming (Sending -> AwaitingHello -> resolved / timed out); a responder that
//! grew one would be a machine with a single state.
//!
//! So the decision is a pure function ([`answer_scout`]) and the socket loop is
//! the runtime's (`wz_runtime_tokio::scouting_responder`), the same IO split
//! `scouting_glue` documents: the pure half is testable without a socket, and
//! the reasons for NOT answering are values rather than log lines.
//!
//! # The three gates, and why each one is upstream's
//!
//! 1. **It must be a Scout.** A Hello on the group is another node ANSWERING,
//!    and replying to it would turn one Scout into an unbounded storm as every
//!    responder answered every other's reply. Upstream matches
//!    `ScoutingBody::Scout` and drops everything else (`orchestrator.rs:1154`).
//! 2. **`what` must include our role.** The Scout's `what` is a bitmask over
//!    the API-form role bytes (Router=1, Peer=2, Client=4; `zenoh-codec`
//!    `scouting/scout.rs:48` writes `what & 0b111`), and upstream answers only
//!    `if what.matches(self.whatami())` (`orchestrator.rs:1155`). A client
//!    scouting for routers must not be handed a peer's Hello — it would dial a
//!    node that cannot serve it.
//! 3. **It must not be our own echo.** Upstream compares the source address
//!    against its own unicast sockets (`orchestrator.rs:1143`) and can, because
//!    it SENDS scouts from a different socket than the one it listens on. wz's
//!    `UdpDriver::bind_multicast` socket both sends and receives and sets
//!    `IP_MULTICAST_LOOP`, and a co-located wz scouter additionally joins the
//!    same group on its own `SO_REUSEPORT` socket, so the responder sees its own
//!    process's Scout either way. The gate here is therefore the ZID, for a Scout
//!    that names one ([`ResponderIdentity::try_new`] refuses an empty zid, so
//!    there is always one to compare).
//!
//!    A Scout that names NO zid, as zenoh's autoconnect sends
//!    (`zenoh/src/net/runtime/orchestrator.rs` @ `zid: None,`), is told apart
//!    by the socket that holds the answering: it is passed the exact addresses
//!    its own session's scouting asks by and passes over a datagram from one of
//!    them, which is upstream's address gate. The cheap version of that gate is
//!    WRONG and is not used: a "refuse a datagram whose source port is the group
//!    port" rule would refuse a second wz NODE scouting from its own group socket
//!    on another host, which is exactly the wz-to-wz discovery this exists to
//!    enable.
//!
//! # The reply is UNICAST
//!
//! Back to the datagram's source, not to the group
//! (`orchestrator.rs:1168`, `socket.send_to(wbuf.as_slice(), peer)`). This is
//! not an optimisation: a scouting node reads replies on the EPHEMERAL unicast
//! sockets it sent the Scout from (`Runtime::scout`'s recv half iterates
//! `sockets`, `orchestrator.rs:879-885`), so a Hello multicast to the group is
//! not delivered where the asker is listening at all.

use alloc::string::String;
use alloc::vec::Vec;
use core::net::IpAddr;

use sce_forge_runtime::codec::VecSink;
use wz_codecs::hello::HelloParts;
use wz_codecs::locator::LocatorParts;
use wz_codecs::scouting_hello::{ScoutingHelloParts, ScoutingHelloWire};
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

use crate::credential_identity::canonical_zid;
use crate::ext_admit::{ExtAdmission, ScoutingExtRule};
use crate::scouting_message::{parse_scouting, ScoutingFrame};

/// Everything a Hello says about this node.
///
/// Owned rather than borrowed because its lifetime is the node's, not one
/// datagram's: the runtime loop builds it once at startup and answers every
/// Scout from it. The locator list is the node's ADVERTISED reachability — the
/// same strings `BoundListener::advertised_locator` hands the linkstate
/// forwarder — so a scouter dials what wz itself chose to publish, and there is
/// one advertise decision in the tree rather than two.
///
/// Fields are private and reached through [`ResponderIdentity::try_new`]
/// because the zid carries an INVARIANT rather than a value: it is the
/// self-echo discriminator (gate 3), and it is also a wire field whose length
/// travels in four bits. A struct literal could set it to a value that defeats
/// one and cannot encode into the other, so the check lives where the value is
/// made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponderIdentity {
    whatami: WhatAmI,
    zid: Vec<u8>,
    locators: Vec<String>,
    /// R3071 -- the list a Hello carries to an asker that is NOT on this host, when it differs
    /// from `locators`. `None` is "the same list for everyone", which is every identity built
    /// before an asker's address mattered.
    locators_noloopback: Option<Vec<String>>,
}

/// Why an identity could not be built. Both arms are about the zid, and both
/// are refusals of a node that could answer but should not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponderIdentityError {
    /// A responder with no identity cannot be self-echo-gated: it would answer
    /// its own Scout, and on a loopback-enabled group it would keep doing so.
    /// It also has no encodable Hello — upstream writes `(zid.size() - 1) as u8`
    /// (`zenoh-codec` `scouting/hello.rs:62`), which underflows at zero.
    EmptyZid,
    /// The Hello's flags byte carries `zid_len - 1` in four bits, so 16 is the
    /// longest zid the wire can express — the same bound
    /// `ZenohIdProto::MAX_SIZE` puts on it upstream. Carries the offending
    /// length so the error names the value rather than the rule.
    ZidTooLong {
        /// The length that was offered.
        len: usize,
    },
}

impl core::fmt::Display for ResponderIdentityError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::EmptyZid => f.write_str(
                "a scouting responder needs a non-empty zid: it is what \
                 distinguishes another node's Scout from its own echo",
            ),
            Self::ZidTooLong { len } => write!(
                f,
                "zid is {len} bytes; a Hello encodes zid_len-1 in 4 bits, so 16 is the maximum"
            ),
        }
    }
}

impl ResponderIdentity {
    /// The longest zid a Hello's 4-bit length field can express.
    pub const MAX_ZID_LEN: usize = 16;

    /// Build the identity a responder answers with.
    ///
    /// A Hello carries the protocol's version
    /// ([`wz_codecs::wire_const::PROTOCOL_VERSION`]), not the Scout's and not a
    /// value the caller picks: upstream answers with its own
    /// `zenoh_protocol::VERSION` (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `version: zenoh_protocol::VERSION,`), which nothing configures.
    ///
    /// `locators` may be empty. Upstream tolerates that on the receiving side
    /// with a warning ("Received Hello with no locators",
    /// `orchestrator.rs:1102`) and simply does not connect, so an empty list is
    /// an honest "I am here but not dialable" rather than a malformed reply.
    pub fn try_new(
        whatami: WhatAmI,
        zid: Vec<u8>,
        locators: Vec<String>,
    ) -> Result<Self, ResponderIdentityError> {
        if zid.is_empty() {
            return Err(ResponderIdentityError::EmptyZid);
        }
        if zid.len() > Self::MAX_ZID_LEN {
            return Err(ResponderIdentityError::ZidTooLong { len: zid.len() });
        }
        Ok(Self {
            whatami,
            zid,
            locators,
            locators_noloopback: None,
        })
    }

    /// R3071 -- give a Hello to an asker on ANOTHER host the list without the loopback addresses
    /// an unspecified bind expands to, and keep `locators` for an asker on this one.
    ///
    /// Upstream keeps the two lists side by side and picks per asker: `get_hello_locators`
    /// answers the full list when the asker's source address is loopback and the list without
    /// loopback otherwise (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `fn get_hello_locators(&self, peer: &SocketAddr) -> Vec<Locator> {`). A node bound to
    /// `0.0.0.0` therefore tells a neighbour its LAN addresses and tells a process beside it
    /// `127.0.0.1` as well, and an address the asker could not use is never offered.
    #[must_use]
    pub fn with_noloopback_locators(mut self, locators: Vec<String>) -> Self {
        self.locators_noloopback = Some(locators);
        self
    }

    /// R3089 -- this identity with the locators of listeners that were bound AFTER it was made,
    /// each list appended in the order given and without repeating one it already holds: `local`
    /// to the full list and `remote` to the list for an asker on another host.
    ///
    /// A node whose listener binds in the background (`listen/timeout_ms` with
    /// `listen/exit_on_failure: false`) answers a Scout with no locator until it has bound, and
    /// with the new one after, as upstream's does: it reads the locators its transport manager
    /// holds each time it answers (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `fn get_hello_locators(&self, peer: &SocketAddr) -> Vec<Locator> {`). An identity with no
    /// separate list for another host keeps none until `remote` adds one, and that list then
    /// starts from the full one it was the same as.
    #[must_use]
    pub fn with_extra_locators(&self, local: &[String], remote: &[String]) -> Self {
        let mut extended = self.clone();
        append_new(&mut extended.locators, local);
        if let Some(noloopback) = extended.locators_noloopback.as_mut() {
            append_new(noloopback, remote);
        } else if !remote.is_empty() {
            let mut noloopback = self.locators.clone();
            append_new(&mut noloopback, remote);
            extended.locators_noloopback = Some(noloopback);
        }
        extended
    }

    /// The list a Hello to `asker` carries: the one without loopback addresses for an asker that
    /// is not on this host, and the full one for a loopback asker and for one whose address is not
    /// known (the pure decision may have none to look at).
    pub fn locators_for(&self, asker: Option<IpAddr>) -> &[String] {
        match (&self.locators_noloopback, asker) {
            (Some(noloopback), Some(ip)) if !ip.is_loopback() => noloopback,
            _ => &self.locators,
        }
    }

    /// This node's role — the `what` gate reads it, and the Hello carries its
    /// 2-bit handshake form.
    pub fn whatami(&self) -> WhatAmI {
        self.whatami
    }

    /// This node's ZID: the Hello's identity field and the self-echo
    /// discriminator. Never empty (see [`Self::try_new`]).
    pub fn zid(&self) -> &[u8] {
        &self.zid
    }

    /// The reachability this node advertises.
    pub fn locators(&self) -> &[String] {
        &self.locators
    }
}

/// Why a datagram on the scouting group produced no Hello.
///
/// A value, not a log line: the runtime loop counts these, and the tests assert
/// on them, so "we did not answer" is distinguishable from "we did not answer
/// for the RIGHT reason". A responder that dropped a well-formed Scout as
/// undecodable and one that dropped it on the `what` gate look identical from
/// the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoutIgnored {
    /// The bytes did not decode in the scouting namespace.
    Undecodable,
    /// A Hello, or a MID this build cannot name. Someone else's answer, or not
    /// a question at all.
    NotAScout,
    /// A Scout whose extension chain this build's preset refuses
    /// ([`ScoutingExtRule::BUILD`]): the verdict the admission rule gave it.
    ChainRefused {
        /// What the admission rule judged the Scout's chain.
        verdict: ExtAdmission,
    },
    /// A well-formed Scout asking for roles this node does not have. Carries
    /// the mask so a caller can say WHICH roles were wanted.
    WhatMismatch {
        /// The Scout's `what` bitmask (API-form: Router=1, Peer=2, Client=4).
        what: u8,
    },
    /// Our own Scout, looped back by `IP_MULTICAST_LOOP`.
    SelfEcho,
    /// This node's identity spells no Hello the codec writes: its zid is outside the field's
    /// bounds. [`ResponderIdentity::try_new`] refuses such a zid, so no identity it built
    /// reaches here.
    NoHello,
}

/// The responder's verdict on one datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoutDecision {
    /// Send these bytes back to the datagram's SOURCE address (unicast).
    Answer(Vec<u8>),
    /// Send nothing, for this reason.
    Ignored(ScoutIgnored),
}

/// Decide what to send back for one datagram observed on the scouting group.
///
/// Pure: no clock, no socket, no interior mutability. The caller states the
/// namespace by calling this rather than a transport decoder — the same
/// contract [`crate::scouting_message::parse_scouting`] documents, and for the
/// same reason (`S_MID_SCOUT` and `T_MID_INIT` are the same byte).
pub fn answer_scout(identity: &ResponderIdentity, datagram: &[u8]) -> ScoutDecision {
    answer_scout_from(identity, datagram, None)
}

/// [`answer_scout`] for a Scout whose SOURCE address is known: the Hello carries the locator list
/// that source is owed ([`ResponderIdentity::locators_for`]). The gates are the same; only the
/// list differs, so an asker with no known address gets what [`answer_scout`] gives.
pub fn answer_scout_from(
    identity: &ResponderIdentity,
    datagram: &[u8],
    asker: Option<IpAddr>,
) -> ScoutDecision {
    answer_scout_under(
        identity,
        datagram,
        asker,
        ScoutingExtRule::BUILD,
        crate::ext_admit::ChainRules::BUILD,
    )
}

/// [`answer_scout_from`] under the scouting rule `rule` and the chain rules `rules`: a Scout
/// whose chain `rules` judge so that `rule` refuses it is not answered, before any gate reads
/// its body.
fn answer_scout_under(
    identity: &ResponderIdentity,
    datagram: &[u8],
    asker: Option<IpAddr>,
    rule: ScoutingExtRule,
    rules: crate::ext_admit::ChainRules,
) -> ScoutDecision {
    let frame = match parse_scouting(datagram) {
        Ok(f) => f,
        Err(_) => return ScoutDecision::Ignored(ScoutIgnored::Undecodable),
    };
    let verdict = frame.ext_admission(rules);
    let body = match frame {
        ScoutingFrame::Scout { body, .. } => body,
        _ => return ScoutDecision::Ignored(ScoutIgnored::NotAScout),
    };
    if rule.refuses(verdict) {
        return ScoutDecision::Ignored(ScoutIgnored::ChainRefused { verdict });
    }
    // Gate 3 before gate 2 deliberately: our own Scout's `what` is whatever we
    // are looking FOR, which routinely includes our own role, so the echo would
    // pass the `what` gate and be answered — to ourselves.
    if let Some(zid) = body.zid.as_option() {
        if canonical_zid(zid.as_ref()) == canonical_zid(&identity.zid) {
            return ScoutDecision::Ignored(ScoutIgnored::SelfEcho);
        }
    }
    let what = body.what();
    if what & identity.whatami.to_api() == 0 {
        return ScoutDecision::Ignored(ScoutIgnored::WhatMismatch { what });
    }
    match hello_datagram_with(identity, identity.locators_for(asker)) {
        Some(hello) => ScoutDecision::Answer(hello),
        None => ScoutDecision::Ignored(ScoutIgnored::NoHello),
    }
}

/// How many LEADING octets `asker` and `local` share, or `None` when the two are
/// not the same address family.
///
/// The count is upstream's: `matching_octets` zips the two octet strings and
/// takes the position of the first that differs, or the full length when none
/// does (zenoh `net/runtime/orchestrator.rs:1119-1127`).
///
/// The `None` arm is where wz DIVERGES, deliberately and in its own favour.
/// Upstream's `zip` truncates to the shorter string, so a v4 asker scored
/// against a v6 socket compares four octets of an IPv4 address against the first
/// four of an IPv6 one — a number with no meaning that can nonetheless WIN the
/// election, electing a socket that cannot carry the reply to that asker at all.
/// A cross-family candidate is not a worse candidate here; it is not a
/// candidate.
fn leading_equal_octets(asker: IpAddr, local: IpAddr) -> Option<usize> {
    fn shared(a: &[u8], b: &[u8]) -> usize {
        a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
    }
    match (asker, local) {
        (IpAddr::V4(a), IpAddr::V4(b)) => Some(shared(&a.octets(), &b.octets())),
        (IpAddr::V6(a), IpAddr::V6(b)) => Some(shared(&a.octets(), &b.octets())),
        _ => None,
    }
}

/// Which of this node's own addresses should carry the Hello back to `asker` —
/// the index into `candidates`, or `None` when none of them can.
///
/// # Why the reply's SOURCE is a choice at all
///
/// A Hello is answered to the datagram's source, so the DESTINATION is never in
/// doubt. The source is: a node with several interfaces holds several sockets,
/// and the one the Scout arrived on is the group socket — bound once, on one
/// interface's terms, before any asker existed. Upstream therefore does not
/// reply from it. `Runtime::responder` selects among its UNICAST sockets by
/// longest-octet match against the asker's address and sends from that one
/// (`get_best_match`, zenoh `net/runtime/orchestrator.rs:1113-1134`, applied at
/// `:1167`), so on a multi-homed host the Hello leaves the interface nearest the
/// asker and carries a source address that asker can route back to.
///
/// # The tie rule is upstream's, not an arbitrary one
///
/// Two addresses can share the same prefix length with one asker, and upstream
/// resolves that with `Iterator::max_by`, whose documented behaviour is to
/// return the LAST of several equal maxima. This mirrors it, so an identical
/// candidate list in an identical order elects the identical socket. A rule that
/// merely looked tidier would be a divergence nobody could see.
///
/// # Pure on purpose
///
/// It takes ADDRESSES, not sockets: the runtime half owns the sockets and the
/// bind order, and this owns the rule. That is the same split [`answer_scout`]
/// documents, and it earns the same thing — a multi-homed election is testable
/// on a host that has exactly one interface.
pub fn best_reply_source(asker: IpAddr, candidates: &[IpAddr]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (index, local) in candidates.iter().enumerate() {
        let Some(score) = leading_equal_octets(asker, *local) else {
            continue;
        };
        // `>=` and not `>`: upstream's `max_by` keeps the LAST maximum, and the
        // tie rule is part of the behaviour being mirrored.
        let better = match best {
            None => true,
            Some((_, seen)) => score >= seen,
        };
        if better {
            best = Some((index, score));
        }
    }
    best.map(|(index, _)| index)
}

/// Encode this node's Hello as a complete scouting datagram, header included.
///
/// Public because it is also the wire wz publishes about itself: a caller that
/// wants to announce unprompted (a future gossip leg) needs the same bytes, and
/// two encoders of one message is how the `whatami` packing drifted before
/// [`WhatAmI`] existed.
///
/// The `L` header flag and the locator list travel together — upstream sets the
/// flag `if !locators.is_empty()` and writes the list under the same condition
/// (`zenoh-codec` `scouting/hello.rs:50-70`), so a Hello with the flag and no
/// list is a decode failure at the other end rather than an empty list.
///
/// `None` for an identity whose zid the Hello's field does not hold, which
/// [`ResponderIdentity::try_new`] refuses.
pub fn hello_datagram(identity: &ResponderIdentity) -> Option<Vec<u8>> {
    hello_datagram_with(identity, &identity.locators)
}

/// [`hello_datagram`] carrying `advertised` in place of the identity's own list, for the asker the
/// list was chosen for.
fn hello_datagram_with(identity: &ResponderIdentity, advertised: &[String]) -> Option<Vec<u8>> {
    let mut texts = Vec::with_capacity(advertised.len().min(HELLO_LOCATORS_HELD));
    for l in advertised {
        // A locator past the `u8` length the protocol reads one with has no
        // frame, so it is left out of the list as a locator the list has no
        // room for is.
        let Ok(locator) = sce_forge_runtime::codec::Text::try_from(l.as_str()) else {
            continue;
        };
        // The bound is what a node holds of a Hello's list (the `hello` capacity
        // of `deploy/codec_node.yaml`), so overflowing it is not an error to
        // propagate but a list to TRUNCATE: a Hello carrying 64 of a node's
        // locators is still a usable dial hint that every wz node can read, while
        // a responder that returned an error would stop answering entirely.
        if texts.len() == HELLO_LOCATORS_HELD {
            break;
        }
        texts.push(locator);
    }
    // The parts lend each text where the list above holds it.
    let locators: Vec<LocatorParts<'_>> = texts
        .iter()
        .map(|locator| LocatorParts {
            locator: sce_forge_runtime::codec::Bounded::lent(locator),
        })
        .collect();
    let zid =
        sce_forge_runtime::codec::Bytes::<'_, 16, 1>::try_from(identity.zid.as_slice()).ok()?;
    let body = HelloParts {
        version: wz_codecs::wire_const::PROTOCOL_VERSION,
        // The role in the low two bits; the zid's length above them is the
        // document's, from the zid.
        cbyte: identity.whatami.to_wire(),
        // `try_new` refuses an empty zid and one longer than the 4-bit field,
        // which is the whole reason it is a constructor rather than a struct
        // literal.
        zid: sce_forge_runtime::codec::Bounded::lent(&zid),
        // A list only when there is a locator: the document sets `L` from it.
        locators: sce_forge_runtime::codec::Bounded::new(
            sce_forge_runtime::codec::FrameSlice::new(locators.as_slice()),
        )
        .filter(|_| !locators.is_empty())
        .into(),
    };
    // The whole message, header and chain included, by its document
    // (`sources/codecs/scouting_hello.scxml`).
    let message = ScoutingHelloParts {
        header: wire_const::S_MID_HELLO,
        body,
        extensions: Default::default(),
    };
    let mut datagram = Vec::with_capacity(ScoutingHelloWire::measure(&message).len());
    match ScoutingHelloWire::encode_form(&message, &mut VecSink::new(&mut datagram)) {
        Ok(()) => {}
        Err(never) => match never {},
    }
    Some(datagram)
}

/// How many locators a Hello written here carries at most: what a wz node holds
/// of a received Hello's list (`deploy/codec_node.yaml`, `hello`), so every Hello
/// this writes is one a node can read whole.
const HELLO_LOCATORS_HELD: usize = 64;

/// Append each of `more` that `list` does not already hold, in the order given.
fn append_new(list: &mut Vec<String>, more: &[String]) {
    for locator in more {
        if !list.contains(locator) {
            list.push(locator.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;
    use wz_codecs::scout::Scout;

    const OUR_ZID: &[u8] = &[0xAA, 0xBB, 0xCC, 0xDD];
    const OUR_LOCATOR: &str = "tcp/127.0.0.1:7447";

    fn identity(whatami: WhatAmI, zid: &[u8], locators: &[&str]) -> ResponderIdentity {
        ResponderIdentity::try_new(
            whatami,
            zid.to_vec(),
            locators.iter().map(|l| l.to_string()).collect(),
        )
        .expect("fixture identity is well-formed")
    }

    fn peer_identity() -> ResponderIdentity {
        identity(WhatAmI::Peer, OUR_ZID, &[OUR_LOCATOR])
    }

    /// A Scout datagram in the shape `scouting_glue::scout_emit` produces, so
    /// the tests below feed the responder the exact bytes a wz initiator puts
    /// on the group. `zid: None` is also what zenoh sends
    /// (`orchestrator.rs:840`), so both foreign shapes are reachable here.
    fn scout_wire(what: u8, zid: Option<&[u8]>) -> Vec<u8> {
        let mut scout = Scout::new();
        scout.version = 0x09;
        scout.set_what(what);
        if let Some(z) = zid {
            scout.set_i(true);
            scout.set_zid_len_m1((z.len() - 1) as u8);
            scout.zid = Some(sce_forge_runtime::codec::Bytes::try_from(z).unwrap()).into();
        }
        let body = scout.encode_to_vec();
        let mut wire = vec![wire_const::S_MID_SCOUT];
        wire.extend_from_slice(&body);
        wire
    }

    fn answered(decision: ScoutDecision) -> Vec<u8> {
        match decision {
            ScoutDecision::Answer(bytes) => bytes,
            ScoutDecision::Ignored(why) => panic!("expected a Hello, got Ignored({why:?})"),
        }
    }

    /// A Scout asking for every role, with no zid, whose chain is the one unit extension headed
    /// `ext`.
    fn scout_with_ext(ext: u8) -> Vec<u8> {
        let mut wire = scout_wire(0b111, None);
        wire[0] |= 0x80;
        wire.push(ext);
        wire
    }

    /// A responder judges a Scout's chain by the rules it is handed: a Scout carrying an entry of
    /// the reserved encoding with the `M` bit clear is answered under zenoh-pico's rules and not
    /// under C33's, under either scouting rule, and its frame's own verdict says the same. Turned
    /// red by a responder or a verdict that judges by `ChainRules::BUILD`.
    #[cfg(feature = "ext-body-rules")]
    #[test]
    fn a_scouts_chain_is_judged_by_the_rules_the_responder_is_handed() {
        use crate::ext_admit::ChainRules;
        let me = peer_identity();
        let reserved = scout_with_ext(0x6F);
        let refused = ExtAdmission::ReservedEncoding { eid: 0x6F };
        let frame = parse_scouting(&reserved).expect("the Scout decodes");
        assert_eq!(
            frame.ext_admission(ChainRules::PICO),
            ExtAdmission::Admissible
        );
        assert_eq!(frame.ext_admission(ChainRules::BODY), refused);
        for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
            let hello = answered(answer_scout_under(
                &me,
                &reserved,
                None,
                rule,
                ChainRules::PICO,
            ));
            assert!(!hello.is_empty(), "{rule:?}");
            assert_eq!(
                answer_scout_under(&me, &reserved, None, rule, ChainRules::BODY),
                ScoutDecision::Ignored(ScoutIgnored::ChainRefused { verdict: refused }),
                "{rule:?}"
            );
        }
    }

    /// A Scout whose chain carries an unknown extension, under each preset's rule: one not marked
    /// mandatory (`0x05`) is answered under both, and a mandatory one (`0x15`) is read past under
    /// the zenoh preset's rule and refuses the Scout under the zenoh-pico preset's, before any gate
    /// reads its body. Turned red by a responder that ignores its rule, or one that refuses an
    /// entry that is not mandatory.
    #[test]
    fn a_scouts_unknown_mandatory_extension_is_the_presets_to_refuse() {
        let me = peer_identity();
        for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
            let hello = answered(answer_scout_under(
                &me,
                &scout_with_ext(0x05),
                None,
                rule,
                crate::ext_admit::ChainRules::BUILD,
            ));
            assert!(!hello.is_empty(), "{rule:?} answered with no Hello");
        }
        let mandatory = scout_with_ext(0x15);
        let hello = answered(answer_scout_under(
            &me,
            &mandatory,
            None,
            ScoutingExtRule::ReadPast,
            crate::ext_admit::ChainRules::BUILD,
        ));
        assert!(!hello.is_empty());
        assert_eq!(
            answer_scout_under(
                &me,
                &mandatory,
                None,
                ScoutingExtRule::Refuse,
                crate::ext_admit::ChainRules::BUILD,
            ),
            ScoutDecision::Ignored(ScoutIgnored::ChainRefused {
                verdict: ExtAdmission::UnknownMandatory { eid: 0x15 },
            })
        );
    }

    /// The responder answers under the build's rule: a Scout carrying an unknown mandatory
    /// extension is answered exactly when the build's preset reads past it. Turned red by
    /// `answer_scout` reading the chain under a rule other than `ScoutingExtRule::BUILD`.
    #[test]
    fn the_responder_answers_under_the_builds_rule() {
        let decision = answer_scout(&peer_identity(), &scout_with_ext(0x15));
        if ScoutingExtRule::BUILD == ScoutingExtRule::ReadPast {
            assert!(!answered(decision).is_empty());
        } else {
            assert!(
                matches!(
                    decision,
                    ScoutDecision::Ignored(ScoutIgnored::ChainRefused { .. })
                ),
                "{decision:?}"
            );
        }
    }

    /// R3089 -- locators of listeners bound after the identity was made are appended to both
    /// lists, in the order given and once each; the identity it came from is not changed.
    #[test]
    fn locators_added_later_extend_both_lists_without_repeating() {
        let base = identity(WhatAmI::Peer, OUR_ZID, &["tcp/10.0.0.1:1"])
            .with_noloopback_locators(vec!["tcp/10.0.0.1:1".to_string()]);
        let more = vec!["tcp/10.0.0.1:2".to_string(), "tcp/10.0.0.1:1".to_string()];
        let extended = base.with_extra_locators(&more, &more);
        assert_eq!(extended.locators(), ["tcp/10.0.0.1:1", "tcp/10.0.0.1:2"]);
        let neighbour = Some("192.168.0.9".parse().expect("an address"));
        assert_eq!(
            extended.locators_for(neighbour),
            ["tcp/10.0.0.1:1", "tcp/10.0.0.1:2"]
        );
        assert_eq!(base.locators(), ["tcp/10.0.0.1:1"], "the original is kept");
    }

    /// R3089 -- the full list and the list for another host are extended separately: a locator
    /// only a process on this host can use is added to the first and not to the second.
    #[test]
    fn a_loopback_locator_added_later_is_not_offered_to_a_neighbour() {
        let base = identity(WhatAmI::Peer, OUR_ZID, &[]).with_noloopback_locators(Vec::new());
        let extended = base.with_extra_locators(&["tcp/127.0.0.1:7".to_string()], &[]);
        let neighbour = Some("192.168.0.9".parse().expect("an address"));
        let beside = Some("127.0.0.1".parse().expect("an address"));
        assert_eq!(extended.locators_for(beside), ["tcp/127.0.0.1:7"]);
        assert!(extended.locators_for(neighbour).is_empty());
    }

    /// R3089 -- an identity that kept ONE list for everyone starts a second from the first when
    /// a later locator is meant for another host as well, and stays with one when it is not.
    #[test]
    fn an_identity_with_one_list_grows_a_second_only_when_it_has_to() {
        let base = identity(WhatAmI::Peer, OUR_ZID, &["tcp/10.0.0.1:1"]);
        let local_only = base.with_extra_locators(&["tcp/127.0.0.1:7".to_string()], &[]);
        let neighbour = Some("192.168.0.9".parse().expect("an address"));
        assert_eq!(
            local_only.locators_for(neighbour),
            ["tcp/10.0.0.1:1", "tcp/127.0.0.1:7"],
            "with no second list everyone is answered with the one list"
        );
        let both = base.with_extra_locators(
            &["tcp/10.0.0.1:2".to_string()],
            &["tcp/10.0.0.1:2".to_string()],
        );
        assert_eq!(
            both.locators_for(neighbour),
            ["tcp/10.0.0.1:1", "tcp/10.0.0.1:2"]
        );
    }

    /// R3071 -- the Hello an asker is answered with carries the list that asker is owed: the full
    /// one for a process on this host, the one without loopback for a neighbour, and the full one
    /// when the pure decision was not told where the Scout came from. An identity given no second
    /// list answers everyone with the one it has.
    #[test]
    fn the_locator_list_follows_the_asker() {
        let both = peer_identity().with_noloopback_locators(vec!["tcp/10.0.0.7:7447".to_string()]);
        let carried = |id: &ResponderIdentity, asker: Option<IpAddr>| -> Vec<String> {
            let reply = answered(answer_scout_from(id, &scout_wire(0b011, None), asker));
            match parse_scouting(&reply).expect("our own Hello must decode") {
                ScoutingFrame::Hello { body, .. } => body
                    .locators
                    .as_option()
                    .map(|list| {
                        list.iter()
                            .map(|l| l.locator.as_str().to_string())
                            .collect()
                    })
                    .unwrap_or_default(),
                other => panic!("the reply is not a Hello: {other:?}"),
            }
        };
        let loopback: IpAddr = "127.0.0.1".parse().unwrap();
        let neighbour: IpAddr = "10.0.0.9".parse().unwrap();
        assert_eq!(carried(&both, Some(loopback)), vec![OUR_LOCATOR]);
        assert_eq!(carried(&both, Some(neighbour)), vec!["tcp/10.0.0.7:7447"]);
        assert_eq!(carried(&both, None), vec![OUR_LOCATOR]);
        // The loopback of the v6 family is loopback too.
        assert_eq!(
            carried(&both, Some("::1".parse().unwrap())),
            vec![OUR_LOCATOR]
        );
        // One list for everyone when no second was given.
        let single = peer_identity();
        assert_eq!(carried(&single, Some(neighbour)), vec![OUR_LOCATOR]);
        // A second list that is EMPTY is a Hello with no locators, not the first list: a node
        // bound only to loopback tells a neighbour nothing it could dial.
        let empty = peer_identity().with_noloopback_locators(Vec::new());
        assert!(carried(&empty, Some(neighbour)).is_empty());
        assert_eq!(carried(&empty, Some(loopback)), vec![OUR_LOCATOR]);
    }

    /// The positive arm — and it asserts the DECODED reply, not that bytes came
    /// back. A responder that answered with the Scout it was handed would pass
    /// a length check and fail this.
    #[test]
    fn a_matching_scout_is_answered_with_this_nodes_hello() {
        let id = peer_identity();
        // ROUTER|PEER, the mask of a peer whose autoconnect names routers and peers.
        let reply = answered(answer_scout(&id, &scout_wire(0b011, None)));
        match parse_scouting(&reply).expect("our own Hello must decode") {
            ScoutingFrame::Hello { body, .. } => {
                assert_eq!(body.version, 0x09);
                assert_eq!(
                    body.whatami(),
                    WhatAmI::Peer.to_wire(),
                    "the Hello carries the 2-bit handshake form of our role"
                );
                assert_eq!(body.zid.to_vec(), OUR_ZID);
                let locators = body
                    .locators
                    .as_option()
                    .expect("L flag set => list present");
                assert_eq!(locators.len(), 1);
                assert_eq!(locators[0].locator.as_str(), OUR_LOCATOR);
            }
            other => panic!("the reply is not a Hello: {other:?}"),
        }
    }

    /// THE DISCRIMINATOR for gate 2. A responder that answered everything
    /// passes the test above; only this one separates it from a responder that
    /// reads `what`. Both arms are asserted on ONE identity so the difference is
    /// the Scout's mask and nothing else.
    #[test]
    fn the_what_mask_decides_and_both_arms_are_reachable() {
        let id = peer_identity();
        // CLIENT only: no peer wanted.
        assert_eq!(
            answer_scout(&id, &scout_wire(0b100, None)),
            ScoutDecision::Ignored(ScoutIgnored::WhatMismatch { what: 0b100 }),
        );
        // ROUTER only: still not us.
        assert_eq!(
            answer_scout(&id, &scout_wire(0b001, None)),
            ScoutDecision::Ignored(ScoutIgnored::WhatMismatch { what: 0b001 }),
        );
        // PEER alone: us.
        assert!(matches!(
            answer_scout(&id, &scout_wire(0b010, None)),
            ScoutDecision::Answer(_)
        ));
        // And the same masks against a ROUTER identity flip the verdict, which
        // is what proves the gate reads OUR role rather than a constant.
        let router = identity(WhatAmI::Router, OUR_ZID, &[OUR_LOCATOR]);
        assert!(matches!(
            answer_scout(&router, &scout_wire(0b001, None)),
            ScoutDecision::Answer(_)
        ));
        assert_eq!(
            answer_scout(&router, &scout_wire(0b010, None)),
            ScoutDecision::Ignored(ScoutIgnored::WhatMismatch { what: 0b010 }),
        );
    }

    /// Gate 3. The mask here is `ROUTER|PEER`, which INCLUDES our own role — so
    /// this datagram passes gate 2 and is refused only because it is ours. A
    /// responder without the zid check answers itself and, on a loopback-enabled
    /// group, does so forever.
    #[test]
    fn our_own_scout_looped_back_is_not_answered() {
        let id = peer_identity();
        assert_eq!(
            answer_scout(&id, &scout_wire(0b011, Some(OUR_ZID))),
            ScoutDecision::Ignored(ScoutIgnored::SelfEcho),
        );
        // Trailing zeros are no part of a zid, so our own with one is ours still.
        assert_eq!(
            answer_scout(
                &id,
                &scout_wire(0b011, Some(&[0xAA, 0xBB, 0xCC, 0xDD, 0x00]))
            ),
            ScoutDecision::Ignored(ScoutIgnored::SelfEcho),
        );
        // CONTROL: the same shape from a DIFFERENT node is answered, so the
        // gate is the identity and not the presence of a zid.
        assert!(matches!(
            answer_scout(&id, &scout_wire(0b011, Some(&[0x11, 0x22, 0x33, 0x44]))),
            ScoutDecision::Answer(_)
        ));
    }

    /// Gate 1. A Hello is another node's ANSWER; answering it is how a group
    /// turns one question into a storm.
    #[test]
    fn a_hello_on_the_group_is_not_a_question() {
        let id = peer_identity();
        let someone_elses_hello = hello_datagram(&identity(
            WhatAmI::Peer,
            &[0x11, 0x22, 0x33, 0x44],
            &[OUR_LOCATOR],
        ))
        .expect("an identity spells a Hello");
        assert_eq!(
            answer_scout(&id, &someone_elses_hello),
            ScoutDecision::Ignored(ScoutIgnored::NotAScout),
        );
        // A MID this namespace cannot name is also not a question.
        assert_eq!(
            answer_scout(&id, &[0x07, 0, 0, 0]),
            ScoutDecision::Ignored(ScoutIgnored::NotAScout),
        );
    }

    #[test]
    fn a_datagram_that_does_not_decode_is_named_as_such() {
        let id = peer_identity();
        assert_eq!(
            answer_scout(&id, &[]),
            ScoutDecision::Ignored(ScoutIgnored::Undecodable),
        );
        // A Scout header with a truncated body: the MID is right and the rest
        // is not, which is the shape a torn datagram takes.
        assert_eq!(
            answer_scout(&id, &[wire_const::S_MID_SCOUT]),
            ScoutDecision::Ignored(ScoutIgnored::Undecodable),
        );
    }

    /// The `L` flag and the list are one decision, asserted at the BYTE the
    /// remote decoder reads. A Hello with the flag set and no list is what
    /// upstream reads as a decode failure, so the two must never disagree.
    #[test]
    fn the_locator_flag_tracks_the_list() {
        let with = hello_datagram(&peer_identity()).expect("an identity spells a Hello");
        assert_eq!(
            with[0],
            wire_const::S_MID_HELLO | wire_const::FLAG_S_HELLO_L,
            "a Hello carrying a locator sets L in the header"
        );

        let without = hello_datagram(&identity(WhatAmI::Peer, OUR_ZID, &[]))
            .expect("an identity spells a Hello");
        assert_eq!(
            without[0],
            wire_const::S_MID_HELLO,
            "a Hello with no locator must NOT set L"
        );
        match parse_scouting(&without).expect("a locator-less Hello is well-formed") {
            ScoutingFrame::Hello { body, .. } => {
                assert!(body.locators.is_none(), "no L flag => no list decoded");
                assert_eq!(body.zid.to_vec(), OUR_ZID);
            }
            other => panic!("not a Hello: {other:?}"),
        }
    }

    /// The invariant behind gate 3. An empty zid is the identity that CANNOT be
    /// self-echo-gated — the Scout carries none, so there is nothing to compare
    /// — and refusing it at construction is what lets `answer_scout` compare
    /// unconditionally instead of carrying an `is_empty` arm that silently
    /// answered.
    #[test]
    fn an_identity_that_cannot_be_self_echo_gated_is_refused() {
        assert_eq!(
            ResponderIdentity::try_new(WhatAmI::Peer, vec![], vec![]),
            Err(ResponderIdentityError::EmptyZid),
        );
        // The other end of the same field: 16 bytes is the longest the Hello's
        // 4-bit length can express, so 17 is refused and 16 is not.
        assert_eq!(
            ResponderIdentity::try_new(WhatAmI::Peer, vec![0xAB; 17], vec![]),
            Err(ResponderIdentityError::ZidTooLong { len: 17 }),
        );
        let longest = ResponderIdentity::try_new(WhatAmI::Peer, vec![0xAB; 16], vec![])
            .expect("16 bytes is the maximum, not past it");
        // And it ENCODES: the boundary is asserted on the wire, not only on the
        // constructor, because `zid_len_m1` masks to 4 bits and would silently
        // wrap a value the constructor had let through.
        let wire = hello_datagram(&longest).expect("an identity spells a Hello");
        assert_eq!(wire[2] >> 4, 15, "zid_len-1 = 15 for a 16-byte zid");
        assert_eq!(&wire[3..19], &[0xABu8; 16]);
    }

    /// The wire layout, pinned against upstream's writer rather than against
    /// our own reader — a round trip through one codec cannot catch a field
    /// order both halves share. `zenoh-codec` `scouting/hello.rs:52-66` writes
    /// header, version, `flags = whatami | (zid_len-1) << 4`, then the zid.
    #[test]
    fn the_hello_body_bytes_are_upstreams_layout() {
        let wire = hello_datagram(&peer_identity()).expect("an identity spells a Hello");
        assert_eq!(wire[1], 0x09, "version");
        assert_eq!(
            wire[2],
            WhatAmI::Peer.to_wire() | (((OUR_ZID.len() - 1) as u8) << 4),
            "flags = whatami in the low 2 bits, zid_len-1 in the high nibble"
        );
        assert_eq!(
            &wire[3..3 + OUR_ZID.len()],
            OUR_ZID,
            "zid follows the flags"
        );
        // Then the locator list: a VLE count, then each locator as VLE len +
        // bytes. One locator here, so the count byte is 1.
        let after_zid = 3 + OUR_ZID.len();
        assert_eq!(wire[after_zid], 1, "one locator in the list");
        assert_eq!(wire[after_zid + 1], OUR_LOCATOR.len() as u8);
        assert_eq!(
            &wire[after_zid + 2..],
            OUR_LOCATOR.as_bytes(),
            "the locator string is the tail"
        );
    }

    /// R2219 — the multi-homed election, and its CONTROL is the second arm: the
    /// same candidate list answers differently for a different asker. Without
    /// that arm a function returning a constant index passes.
    #[test]
    fn the_reply_leaves_the_address_nearest_the_asker() {
        let candidates = [
            IpAddr::from([10, 0, 0, 1]),
            IpAddr::from([192, 168, 1, 7]),
            IpAddr::from([172, 16, 0, 1]),
        ];
        assert_eq!(
            best_reply_source(IpAddr::from([192, 168, 1, 5]), &candidates),
            Some(1),
            "an asker on 192.168.1/24 is answered from the address on its own subnet"
        );
        assert_eq!(
            best_reply_source(IpAddr::from([10, 0, 0, 9]), &candidates),
            Some(0),
            "and the SAME list elects a different address for a different asker"
        );
    }

    /// A longer shared prefix wins, and it wins from either end of the list —
    /// the control that separates the score from the position, since the tie
    /// rule alone would make the last candidate win every time.
    #[test]
    fn a_longer_shared_prefix_wins_from_either_end_of_the_list() {
        let asker = IpAddr::from([127, 0, 0, 2]);
        let near = IpAddr::from([127, 0, 0, 2]);
        let far = IpAddr::from([127, 0, 0, 1]);
        assert_eq!(best_reply_source(asker, &[far, near]), Some(1));
        assert_eq!(best_reply_source(asker, &[near, far]), Some(0));
    }

    /// Upstream's tie rule, pinned. `Iterator::max_by` returns the LAST of
    /// several equal maxima, so an identical candidate list in an identical
    /// order must elect the identical address here.
    #[test]
    fn equal_prefixes_are_broken_the_way_upstream_breaks_them() {
        let candidates = [IpAddr::from([10, 9, 9, 9]), IpAddr::from([10, 8, 8, 8])];
        assert_eq!(
            best_reply_source(IpAddr::from([10, 1, 2, 3]), &candidates),
            Some(1),
        );
    }

    /// THE DIVERGENCE, asserted rather than described. This v6 candidate's first
    /// four octets ARE the asker's v4 address, so upstream's `zip` scores it a
    /// perfect 4 and elects a socket that cannot reach the asker at all, ahead
    /// of the v4 address that can. wz scores it not at all.
    #[test]
    fn a_candidate_of_another_family_cannot_win_on_a_truncated_comparison() {
        let asker = IpAddr::from([192, 168, 1, 5]);
        let trap = IpAddr::from([192, 168, 1, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let reachable = IpAddr::from([192, 168, 1, 7]);
        assert_eq!(best_reply_source(asker, &[trap, reachable]), Some(1));
        assert_eq!(
            best_reply_source(asker, &[trap]),
            None,
            "a list of only unreachable candidates elects nothing, rather than \
             electing one of them"
        );
    }

    /// Nothing to choose from is a `None`, not a panic. Upstream `unwrap`s here
    /// (`orchestrator.rs:1167`), which is a node that answers no Scout at all
    /// once its socket list is empty.
    #[test]
    fn an_empty_candidate_list_elects_nothing() {
        assert_eq!(best_reply_source(IpAddr::from([127, 0, 0, 1]), &[]), None);
    }
}
