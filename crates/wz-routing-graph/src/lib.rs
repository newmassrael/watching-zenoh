// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Linkstate-peer routing topology graph (P4 routing, step c2).
//!
//! The wz mirror of zenoh `net/protocol/network.rs` — the in-memory graph
//! a peer maintains of the mesh it has learned about, so it can later
//! compute a loop-free spanning tree to forward on. Each vertex is a peer
//! [`Node`] (its zid + advertised state); each [`Link`] holds the
//! `psid <-> zid` translation a received `LinkStateList` is decoded
//! against (a peer references nodes by a compact local `psid`, which this
//! side resolves to the global `zid`).
//!
//! This is pure host logic with no async coupling: the accept / peer
//! loops drive it in step c3 (feeding it parsed LinkStateLists and the
//! face lifecycle), and the spanning-tree / shortest-path computation over
//! the edges built here is step d. Built so far: c2a the graph foundation
//! with psid<->zid mappings, c2b the
//! [`LinkstateNetwork::ingest_linkstate_list`] node update under the
//! sn-staleness gate, c2c the mutual-link edge rebuild (`update_edge`), d
//! the spanning-tree computation (`compute_trees`), and (c3c-3 D3) the
//! `remove_detached_nodes` GC
//! that prunes nodes no longer reachable from self once a link drops or an
//! advertisement is withdrawn (zenoh `network.rs:786,948,990`).
//!
//! Each entry below names its KIND first, because "deferred" on its own cannot
//! separate a thing we decided not to build from a thing nobody has built yet.
//! That ambiguity has already cost: an outside reader put both of these, plus a
//! third entry that was in fact finished, on one table as gaps of one size.
//!
//! EXPLICITLY DEFERRED (tracked, not silently dropped):
//! - DECIDED — the `local_mappings` forwarding table. Round 311qq deferred it
//!   as YAGNI and Round 311sk argued why: normalize-to-literal is a deliberate
//!   SIMPLIFICATION of zenoh's per-face re-aliasing (its `local_mappings` /
//!   `remote_mappings` two-table scheme), not a match for it, and it is valid
//!   here because wz keeps no outbound alias table — it never emits a
//!   DeclKexpr. Not to be confused with the keyexpr-id mapping spaces of the
//!   same name, which ARE implemented, in `wz-session-core`
//!   `wireexpr_resolve::MappingSpaces`.
//! - NOT STARTED — PRODUCTION ACTIVATION of gossip-autoconnect. The chain is
//!   wired end to end in code — the [`AutoConnect`] / [`AutoConnectStrategy`]
//!   policy, the driver's discovery emit, and the accept-loop dial — and it has
//!   a zenohd interop witness, so what is missing is not the mechanism but a
//!   deploy that turns it on: none of the four `deploy/*.yaml` names it. The
//!   onward re-flood `propagate_link_states` (zenoh `network.rs:804`) is DONE:
//!   the graph supplies the `build_linkstate_split` payload builder — `new`
//!   nodes full, `updated` nodes links-only, the D4 `Details` split — and the
//!   per-face re-flood lives in the driver, `RouterForwarder::propagate_tier`
//!   in wz-runtime-tokio, R311ra+sl.
//!
//! What that list must NEVER hold is a claim about what a CALLER hands this
//! crate, and one did for months: "the driver records every peer-mesh
//! neighbour as Peer". The role arrives as a PARAMETER of `add_link`, so this
//! crate records whatever it is given and is structurally unable to check that
//! sentence — which is why it outlived the driver by many rounds and was still
//! being read as a live gap long after the runtime driver began threading the
//! real handshake role at R311td. Both rules are enforced by the test
//! `every_deferred_entry_names_its_kind`, which reads this comment.
//!
//! Drop observability (E2): a dropped ingest entry — an unresolvable psid /
//! link / zid, an invalid whatami — is surfaced through the session core's
//! diagnostics (`wz_session_core::diag_error!` and its siblings), which are the
//! `log` facade with `wz-session-core/log` and nothing without it, so a library
//! that installs no logger links none of it (zenoh `tracing::error!`s the same
//! sites). `error` for an unresolvable reference (a protocol inconsistency),
//! `warn` for a host-validation drop of malformed input, `debug` for a GC
//! prune. An operator who installs a logger sees why a peer or edge silently
//! failed to appear.
//!
//! This crate is pulled by wz-runtime-tokio's `routing-peer` feature (AP/full-node mesh routing)
//! and by the gossip plane of `wz-router-core`, which a cooperative engine runs; it needs an
//! allocator and no `std`. Backed by `petgraph`'s `StableUnGraph`, so node indices stay
//! stable across removals and a freed one is handed out again as zenoh's petgraph 0.6.5 hands it
//! out (`node_indices_are_reused_as_petgraph_0_6_5_reuses_them`).

#![cfg_attr(not(test), no_std)]

#[cfg(test)]
use wz_test_panics as _;

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use core::num::NonZeroU16;

use hashbrown::HashMap;

use petgraph::dot::Dot;
use petgraph::graph::NodeIndex;
use petgraph::stable_graph::StableUnGraph;
use sce_forge_runtime::codec::{Aligned, Bounded, CodecError, GrowVec, Heap};
use wz_codecs::linkstate::LinkstateOptionsH;
use wz_codecs::linkstate_link::LinkstateLink;
use wz_codecs::linkstate_weight::LinkstateWeight;
use wz_codecs::locator::{MAX_DECODED_LOCATOR_LEN, MAX_LOCATORS_PER_NODE};

/// One LinkState entry as the graph builds and ingests it. This crate always
/// builds with an allocator, so the lists the protocol bounds by nothing are
/// held on the heap.
type LinkstateOwned = wz_codecs::linkstate::LinkstateOwned<Heap>;
/// A LinkStateList as the graph builds and ingests it; see [`LinkstateOwned`].
type LinkstateListOwned = wz_codecs::linkstate_list::LinkstateListOwned<Heap>;
/// A locator of a [`LinkstateOwned`].
type LocatorOwned = wz_codecs::locator::LocatorOwned<Heap>;

/// The node-role type, re-exported from `wz-codecs` (the SSOT). The graph keys
/// a node's role on this typed enum; the former `WHATAMI_*` byte constants and
/// the `is_valid_whatami` predicate are subsumed by [`WhatAmI`] and its
/// `TryFrom<u8>` (the codec carries the raw byte on the wire; the ingest
/// validates it through the type, so an out-of-set role is unrepresentable in
/// the graph rather than guarded by a hand-rolled match).
pub use wz_codecs::whatami::WhatAmI;

mod autoconnect;
/// The autoconnect policy ([`AutoConnect`] / [`AutoConnectStrategy`]) — the
/// role matcher and zid tie-break a discovering node consults before dialing one
/// it just learned about. The gossip driver (`RouterForwarder`) holds an
/// instance and applies the gate at its discovery emit; the accept-loop dials.
///
/// R2141 — and [`AutoConnectStrategies`], the per-TARGET tie-break table
/// `scouting/{multicast,gossip}/autoconnect_strategy` resolves to, which the
/// multicast-scouting plane needed and a single [`AutoConnectStrategy`] could
/// not express.
pub use autoconnect::{
    AutoConnect, AutoConnectStrategies, AutoConnectStrategiesError, AutoConnectStrategy,
};

mod versioned;
/// R2908 — [`Versioned`], the counted-mutation cell a route cache keys its
/// freshness on; see the module for why the count lives in the table.
pub use versioned::Versioned;

/// Maximum zid length in bytes (zenoh `ZenohIdProto::MAX_SIZE`). zenoh
/// rejects an oversized zid at DECODE (the zid codec caps at this); the wz
/// codec carries the raw bytes without that check, so the ingest discharges
/// the host-validation obligation (the same contract as the `whatami` range
/// check) by dropping a longer zid. Keeping every `Node.zid` <= 16 by
/// construction is also what makes the `build_linkstate_list` re-encode
/// infallible.
pub const ZENOHID_MAX_SIZE: usize = 16;

/// LinkState `options` flag bits (zenoh `linkstate.rs:20-23`): which optional
/// fields a built LinkState carries. P=zid, W=whatami, L=locators, H=link
/// weights. L gates a node's advertised reachability locators — the gossip
/// payload a discovering peer dials (zenoh `make_link_state` `locators` field,
/// `network.rs:336-341`).
const OPT_P: u8 = 0x01;
const OPT_W: u8 = 0x02;
const OPT_L: u8 = 0x04;
const OPT_H: u8 = 0x08;
/// R2878 (open-debt item 751, step 4) — G: the node is a region gateway. A flag
/// that gates no field
/// (`zenoh/src/net/protocol/linkstate.rs` @ `pub const GWY: u64 = 1 << 4;`).
const OPT_G: u8 = 0x10;

/// The sub-1% tie-break budget the edge jitter rides on (zenoh
/// `network.rs:453`): equal base-weight edges differ by at most this
/// fraction so Bellman-Ford breaks ties deterministically.
const JITTER_FRACTION: f64 = 0.01;

/// The cost of the edge between `zid1` and `zid2` of the weight `weight`: the weight and a
/// deterministic sub-1% jitter derived from the ordered zid pair, so equal-cost paths break ties
/// identically on EVERY peer, including a zenohd peer (zenoh `update_edge`,
/// `network.rs:424-455`). The jitter hashes the fixed 16-byte zero-padded zid (zenoh's
/// `ZenohIdProto::to_le_bytes()`, `network.rs:430-434`), NOT the trimmed wire bytes, so a
/// sub-16-byte zid produces the byte-identical jitter zenohd computes; otherwise a mixed
/// wz/zenohd mesh could pick different equal-cost next hops and loop. Cross-process
/// reproducibility relies on `DefaultHasher::new()` being fixed-seed (std's SipHash-1-3 with zero
/// keys), the same implementation detail zenoh depends on. The hasher here is that one without
/// `std` (`siphasher`'s `SipHasher13` under zero keys);
/// `edge_jitter_hashes_16_byte_padded_zid` holds it to std's `DefaultHasher`.
pub fn edge_cost(zid1: &Zid, zid2: &Zid, weight: u16) -> f64 {
    use core::hash::Hasher;

    let (low, high) = if zid1 > zid2 {
        (zid2, zid1)
    } else {
        (zid1, zid2)
    };
    let mut hasher = siphasher::sip::SipHasher13::new_with_keys(0, 0);
    hasher.write(&low.le16());
    hasher.write(&high.le16());
    let jitter = 1.0 + JITTER_FRACTION * ((hasher.finish() as u32) as f64 / u32::MAX as f64);
    f64::from(weight) * jitter
}

/// The wire `psid` for a local node — its petgraph `NodeIndex` as the
/// compact integer a peer references the node by (zenoh `idx.index()`).
/// Named once so the TX build does not re-spell the `as u64` cast.
fn local_psid(idx: NodeIndex) -> u64 {
    idx.index() as u64
}

/// Assemble a `LinkStateList` from its entries, deriving `num_link_states`
/// from the vec length — the single SSOT for the list tail, so the count can
/// never desync from the entry count. Shared by every list builder
/// ([`build_linkstate_list`](LinkstateNetwork::build_linkstate_list) /
/// [`build_linkstate_split`](LinkstateNetwork::build_linkstate_split)). zenoh
/// `make_msg` writes the list the same way (`network.rs:355-357`).
///
/// The graph has no cap on its nodes, and the protocol bounds the list by
/// nothing, so a list of any length is built. An entry that could not be built
/// refuses the list, which is then not sent.
fn into_list(
    entries: impl IntoIterator<Item = Result<LinkstateOwned, CodecError>>,
) -> Result<LinkstateListOwned, CodecError> {
    let link_states = entries.into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok(LinkstateListOwned {
        num_link_states: link_states.len() as u64,
        link_states: within_bound(link_states)?,
    })
}

/// `list` within the bound of the codec's list it fills, refused as
/// `TooManyElements` past it. The lists this graph fills have no bound, so
/// none is refused today; the check stays for a list the protocol bounds.
fn within_bound<T, const MAX: usize>(list: Vec<T>) -> Result<Bounded<GrowVec<T>, MAX>, CodecError> {
    let list = GrowVec::try_from_iter(list).map_err(|_| CodecError::TooManyElements)?;
    Bounded::new(list).ok_or(CodecError::TooManyElements)
}

/// Project a node's host locators (`&[String]`) into the codec's owned
/// `LocatorOwned` list for a TX entry, capping against the codec's own wire
/// bounds. Returns `None` when the node advertises no usable locator — the
/// caller then leaves the `L` option clear, exactly as a node with no locators
/// emits no locator field. The TX inverse of [`locators_from_wire`].
///
/// The two caps are a RUNTIME boundary check, not a by-construction invariant
/// like the zid one ([`make_link_state`] re-encodes `node.zid` with an
/// `expect`, since every graph zid is `<= 16` by construction): a locator is an
/// arbitrary host string (a deploy listen address, or a peer's wire bytes) with
/// no upstream length/count guarantee, so the obligation to keep the wire within
/// what a no-alloc receiver can decode is discharged HERE — the producer-side
/// analog of the ingest's oversized-zid drop. Both bounds are sourced from
/// `wz-codecs` ([`MAX_DECODED_LOCATOR_LEN`] = the longest locator a no-alloc
/// wz node decodes, [`MAX_LOCATORS_PER_NODE`] = how many locators of one entry
/// a wz node stores), so this never hand-copies a literal that could silently
/// drift from them. The protocol bounds the list by nothing; the cap is the
/// receiver's.
///
/// The length cap is the DECODE bound, not a receiver's storage limit (the
/// session's `MAX_LOCATOR_LEN`, a per-build value of each receiver that a
/// producer cannot know): a receiver whose own limit is shorter refuses the
/// longer locator where it stores it, and counts the refusal.
fn locators_to_wire(locators: &[String]) -> Option<Bounded<GrowVec<LocatorOwned>, { usize::MAX }>> {
    let owned: Vec<LocatorOwned> = locators
        .iter()
        .filter_map(|loc| {
            if loc.len() > MAX_DECODED_LOCATOR_LEN {
                wz_session_core::diag_warn!(
                    "dropping over-long locator ({} bytes, cap {MAX_DECODED_LOCATOR_LEN}) \
                     from a link-state entry",
                    loc.len()
                );
                return None;
            }
            // `from_text` refuses only text past the codec's bound, which the
            // `> MAX_DECODED_LOCATOR_LEN` guard above has already kept out; the `?`
            // drops the locator rather than panic if the two ever disagree.
            Some(LocatorOwned {
                locator_len: loc.len() as u64,
                locator: Bounded::from_text(loc).ok()?,
            })
        })
        .take(MAX_LOCATORS_PER_NODE)
        .collect();
    (!owned.is_empty()).then(|| within_bound(owned).expect("a list with no bound holds any count"))
}

/// Project a decoded entry's `LocatorOwned` list back into host `String`s for
/// the graph `Node.locators`. Returns `None` for an absent OR empty list, so a
/// node's stored locators are never `Some(empty)` (a degenerate "advertises
/// zero locators" state). The RX inverse of [`locators_to_wire`].
///
/// DIVERGENCE from zenoh on the empty case: zenoh sets `L` whenever
/// `locators.is_some()` INCLUDING `Some([])`, and on update does
/// `if ls.locators.is_some() { node.locators = ls.locators }` — so a `Some([])`
/// CLEARS a node's locators (`network.rs:713-716`). wz collapses `Some([])` to
/// `None` here, which under the apply step's preserve-on-None rule instead KEEPS
/// the prior locators. The divergence is unreachable from a wz producer
/// ([`locators_to_wire`] never emits `Some([])` — an empty list returns `None`,
/// leaving `L` clear), so it only differs for a peer that explicitly wires an
/// empty `L`; wz treats that as "no new locators" rather than "clear", which is
/// the safer reading for discovery data.
fn locators_from_wire(locators: Option<Vec<LocatorOwned>>) -> Option<Vec<String>> {
    let strings: Vec<String> = locators?
        .into_iter()
        .map(|loc| loc.locator.as_text().into_inner().as_str().to_string())
        .collect();
    (!strings.is_empty()).then_some(strings)
}

/// A routing identity — a zenoh zid (1..=16 bytes). Stored as a fixed 16-byte
/// zero-padded buffer plus a length, so it is no-alloc (`Copy`) and the
/// edge-jitter tie-break hashes the buffer directly. The wz mirror of zenoh
/// `ZenohIdProto` (a fixed buffer + size), replacing the prior `Vec<u8>`.
///
/// CANONICAL invariant: `bytes[len..]` is always zero (the constructor
/// guarantees it). This makes the derived `Ord` — compare `bytes`
/// lexicographically, then `len` — byte-for-byte identical to the ordering of
/// the trimmed `Vec<u8>` it replaces: a shorter zid that is a zero-extended
/// prefix of a longer one compares equal on `bytes` and then orders BEFORE it
/// on `len`, exactly as `Vec<u8>` orders a prefix before its extension. So the
/// deterministic cross-implementation jitter tie-break with a zenohd peer
/// (`update_edge`, which orders the pair by `Ord` then hashes [`le16`](Self::le16))
/// is unchanged by the representation switch.
///
/// Cross-impl note: this equivalence is stated against the OLD `Vec<u8>` (the
/// thing being replaced — exact). The load-bearing property is equivalence to
/// ZENOH, whose `ZenohIdProto` Ord is lexicographic over the 16-byte LE array.
/// Both `Zid` and the old `Vec<u8>` agree with zenoh for every CANONICAL wire
/// zid, because zenoh's codec trims trailing zeros (`size()`), so a received
/// zid never has a trailing-zero byte — the only inputs where a zero-extended
/// prefix could order differently.
///
/// R311y411: that "latent corner" — a non-canonical SELF zid carrying a trailing
/// zero — was NOT unreachable, and the cost of assuming it was is recorded here.
/// `wz-ap-demo` derives its mesh zid from its listen PORT, so an ephemeral port
/// whose low byte is `0x00` (1 in 256) produced a 4-byte self zid ending in zero.
/// The peer announced it, zenohd canonicalised it to 3 bytes on the wire, and the
/// LinkStateList flood came back carrying the TRIMMED form — which no longer
/// compared equal to self. The node then entered its OWN topology graph as a
/// phantom third peer with no edges, and the spanning-tree next-hop computation
/// silently stopped forwarding: a wz `--publish` peer's data never left the box.
/// Measured at 5 failures in 184 mesh-lane runs, every one of them with a
/// zero-low-byte port.
///
/// So [`from_slice`](Self::from_slice) now CANONICALISES — trailing zero bytes are
/// trimmed on construction, exactly as `uhlc::ID::size()` computes significance
/// (`MAX_SIZE - leading_zeros(u128::from_le_bytes(..))/8`, uhlc-0.8.1 `src/id.rs:67`,
/// which is what zenoh's `ZenohIdProto` wraps). Identity is therefore the VALUE, not
/// the byte count the caller happened to pass, and the ordering equivalence above
/// holds unconditionally rather than only for canonical inputs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Zid {
    bytes: [u8; 16],
    len: u8,
}

impl Zid {
    /// The maximum zid length (zenoh `ZenohIdProto::MAX_SIZE`).
    pub const MAX_SIZE: usize = 16;

    /// From TRUSTED bytes — this node's own zid, or a handshake neighbour's —
    /// infallible, truncated to 16, zero-padded, and CANONICALISED: trailing zero
    /// bytes do not count toward the length, so `[0x70, 0x72, 0x83, 0x00]` and
    /// `[0x70, 0x72, 0x83]` are the SAME zid. That is the identity rule of the
    /// canonical impl (`uhlc::ID::size()` counts significant LE bytes, and zenoh's
    /// `ZenohIdProto` is a transparent wrapper over it), so a zid that survives a
    /// round trip through the wire — where zenoh trims — still compares equal to
    /// the one this node started with. Constructing without trimming is what let a
    /// node fail to recognise ITSELF in a link-state flood (see the type doc).
    ///
    /// For an UNTRUSTED zid decoded off the wire use the validating
    /// `TryFrom<&[u8]>` / `TryFrom<Vec<u8>>` instead, which reject an empty /
    /// all-zero / oversized one rather than silently admitting or truncating it. A
    /// slice longer than 16 is truncated defensively (the wire ingest already
    /// rejects an oversized zid via `TryFrom` before it reaches here).
    pub fn from_slice(src: &[u8]) -> Self {
        let mut bytes = [0u8; 16];
        let copied = src.len().min(Self::MAX_SIZE);
        bytes[..copied].copy_from_slice(&src[..copied]);
        // Canonical length = significant LE bytes, i.e. trailing zeros trimmed.
        let len = bytes[..copied]
            .iter()
            .rposition(|&b| b != 0)
            .map_or(0, |i| i + 1);
        Zid {
            bytes,
            len: len as u8,
        }
    }

    /// The trimmed zid bytes — the wire form (`to_le_bytes()[..size]`).
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    /// The trimmed length (1..=16 for a real zid).
    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether the zid carries no bytes (only an empty/placeholder value).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The fixed 16-byte zero-padded form zenoh hashes for the edge-jitter
    /// tie-break (`ZenohIdProto::to_le_bytes()`).
    pub fn le16(&self) -> [u8; 16] {
        self.bytes
    }
}

impl core::fmt::Display for Zid {
    /// zenoh's `ZenohIdProto::Display`: the 16-byte little-endian id read as a
    /// `u128`, in lowercase hex, with a single leading zero stripped — so
    /// `[0x1a, 0x2b]` renders `"2b1a"`. The string zenoh prints for the same id
    /// in its logs, its adminspace and its key expressions, and the one an
    /// operator writes in a config `id`.
    ///
    /// R2956 — this printed per-byte hex in WIRE order until now, and its doc
    /// argued that zenoh's form was needed only for key expressions, which wz had
    /// no analogue of. Both halves had stopped being true: wz's adminspace keys
    /// carry zenoh's form (`zid_hex::zid_to_zenoh_hex`), and zenoh prints this
    /// form everywhere a zid is shown, so wz's logs named a node by a string
    /// found nowhere else — the reversed id the `--zid` parse met from the other side. The
    /// recipe is `zid_to_zenoh_hex`'s; this crate cannot depend on the crate
    /// that holds it, so it is rendered here from the same `le16` input, and a
    /// test in `wz-runtime-tokio` pins the two equal.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:x}", u128::from_le_bytes(self.le16()))
    }
}

impl core::fmt::Debug for Zid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Zid({self})")
    }
}

impl AsRef<[u8]> for Zid {
    /// The trimmed wire bytes — the borrow form for an API expecting `&[u8]`
    /// (the session boundary, hashing, a codec). The same bytes as
    /// [`as_slice`](Self::as_slice).
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

/// Why a byte slice is not a valid [`Zid`]. The zid size contract is zenoh's
/// `ZenohIdProto`: 1..=16 SIGNIFICANT bytes. The typed reject the validating
/// [`Zid`] `TryFrom` conversions return for an untrusted wire zid, mirroring the
/// two cases zenoh's `ZenohIdProto::try_from(&[u8])` rejects via `SizeError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZidError {
    /// No significant bytes — an empty slice OR an all-zero buffer. zenoh's
    /// u128-backed `ZenohIdProto` reports an all-zero id as size 0 (a zid is
    /// `NonZero` by construction), so both collapse to one reject; a conformant
    /// peer never sends either.
    Empty,
    /// More than [`Zid::MAX_SIZE`] (16) bytes — carries the offending length,
    /// like zenoh's `SizeError(size)`.
    Oversized(usize),
}

impl core::fmt::Display for ZidError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ZidError::Empty => write!(f, "zid has no significant (non-zero) bytes"),
            ZidError::Oversized(n) => {
                write!(f, "zid is {n} bytes, over the {} max", Zid::MAX_SIZE)
            }
        }
    }
}

impl core::error::Error for ZidError {}

impl TryFrom<&[u8]> for Zid {
    type Error = ZidError;

    /// The VALIDATING wire-bytes -> zid conversion (the UNTRUSTED path): an
    /// empty / all-zero slice, or one over [`MAX_SIZE`](Self::MAX_SIZE), is
    /// rejected — exactly as zenoh `ZenohIdProto::try_from(&[u8])` rejects via
    /// `SizeError`. Use this for any zid decoded off the wire; for a trusted,
    /// already-canonical zid (self / a handshake neighbour) use the infallible
    /// [`from_slice`](Self::from_slice). Replaces the prior infallible
    /// `From<&[u8]>`, whose silent truncation made an over-length zid a
    /// representable illegal state.
    fn try_from(src: &[u8]) -> Result<Self, Self::Error> {
        // Size first (matches zenoh's size-checked-first order), then the
        // all-zero / empty check (`all` is vacuously true for an empty slice).
        if src.len() > Self::MAX_SIZE {
            return Err(ZidError::Oversized(src.len()));
        }
        if src.iter().all(|&b| b == 0) {
            return Err(ZidError::Empty);
        }
        Ok(Zid::from_slice(src))
    }
}

impl TryFrom<Vec<u8>> for Zid {
    type Error = ZidError;

    /// The session / handshake layer carries a peer zid as `Vec<u8>`; the
    /// validating boundary conversion into the routing identity (delegates to
    /// the slice form).
    fn try_from(src: Vec<u8>) -> Result<Self, Self::Error> {
        Zid::try_from(src.as_slice())
    }
}

/// A local link id (the index the runtime assigns a peer face).
pub type LinkId = usize;

/// A peer-state id — the compact integer a peer uses to reference a node
/// inside its `LinkStateList` (zenoh `psid`). Resolved to a global [`Zid`]
/// through the receiving [`Link`]'s mapping.
pub type Psid = u64;

/// A received link-state entry after pass 1 of
/// `convert_to_local_link_states` (its own zid resolved + mapping
/// registered), still carrying its raw psid-space `links` / `weights` for
/// pass 2 to resolve. A named struct (not a tuple) so the fields cannot be
/// transposed — and to match [`LocalLinkState`], the pass-2 output.
struct ResolvedEntry {
    zid: Zid,
    whatami: WhatAmI,
    sn: u64,
    links: Vec<LinkstateLink>,
    weights: Option<Vec<LinkstateWeight>>,
    locators: Option<Vec<String>>,
    is_gateway: bool,
}

/// An edge weight (zenoh `LinkEdgeWeight`, `net/protocol/linkstate.rs:54`):
/// an optional explicit weight; absent means the default. A `NonZeroU16`
/// makes "unset" (the default-weight case) unrepresentable as a stored 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkEdgeWeight(Option<NonZeroU16>);

impl LinkEdgeWeight {
    /// The default edge weight when a peer advertises no explicit weight
    /// (zenoh `LinkEdgeWeight::DEFAULT_LINK_WEIGHT`).
    pub const DEFAULT: u16 = 100;

    /// From a wire value: 0 (the "no weight" sentinel) maps to unset.
    pub fn from_raw(value: u16) -> Self {
        LinkEdgeWeight(NonZeroU16::new(value))
    }

    /// The effective weight — the explicit value, or `DEFAULT` if unset.
    pub fn value(&self) -> u16 {
        self.0.map(NonZeroU16::get).unwrap_or(Self::DEFAULT)
    }

    /// The raw wire value — the explicit value, or 0 (the "no weight"
    /// sentinel) if unset. The TX inverse of [`from_raw`](Self::from_raw),
    /// mirroring zenoh `LinkEdgeWeight::as_raw` (used by `make_link_state`).
    pub fn as_raw(&self) -> u16 {
        self.0.map(NonZeroU16::get).unwrap_or(0)
    }

    /// Whether an explicit weight was advertised.
    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }

    /// The ADVERTISED weight, or `None` when none was — zenoh's
    /// `impl From<LinkEdgeWeight> for Option<u16>`
    /// (`zenoh/src/net/protocol/linkstate.rs` @ `impl From<LinkEdgeWeight> for Option<u16>`).
    ///
    /// Distinct from [`value`](Self::value) on exactly the unset case, and the
    /// distinction is the whole point of the admin report: `value` answers
    /// "what does routing use" (the default stands in), while this answers
    /// "what did anyone actually say", where the default is silence and must
    /// travel as `null`.
    pub fn advertised(&self) -> Option<u16> {
        self.0.map(NonZeroU16::get)
    }
}

/// What this node can report about ONE of its links — zenoh `LinkInfo`
/// (`zenoh/src/net/protocol/linkstate.rs` @ `pub(crate) struct LinkInfo`), the
/// value behind an admin `sessions[].weight`.
///
/// Three numbers and not one, because a link has three different weights and
/// collapsing them loses the operator's whole question. `src_weight` and
/// `dst_weight` are what the two ENDS advertise (`None` = advertised nothing),
/// while `actual_weight` is what routing actually used after the graph resolved
/// the pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkInfo {
    /// What SELF advertises toward this neighbour.
    pub src_weight: Option<u16>,
    /// What the NEIGHBOUR advertises back toward self.
    pub dst_weight: Option<u16>,
    /// The weight routing resolved for the edge — `max` of whatever the two
    /// ends advertised (the default standing in for silence), truncated back
    /// from the jittered `f64` the graph stores.
    pub actual_weight: u16,
}

/// The weight each link is configured or advertised at, by the zid at its far end. The graph's maps
/// are `hashbrown`'s, which need no `std`, so a caller names them by these aliases.
pub type LinkWeights = HashMap<Zid, LinkEdgeWeight>;

/// What [`LinkstateNetwork::links_info`] reports, by the zid at each link's far end.
pub type LinksInfo = HashMap<Zid, LinkInfo>;

/// One CONFIGURED link weight: the weight this node advertises on its link to
/// `dst_zid`. Mirrors zenoh `TransportWeight`
/// (`commons/zenoh-config/src/lib.rs` @ `pub struct TransportWeight`), the row
/// shape of `routing.router.linkstate.transport_weights`.
///
/// The weight is a `NonZeroU16` because upstream's is: a zero weight is not a
/// weight of zero but an unrepresentable value, and a stock zenohd refuses the
/// document that carries one ("invalid value: integer `0`, expected a nonzero
/// u16" — measured, R2633). Holding the config row in the routing layer rather
/// than the config reader follows upstream's own split: the config crate carries
/// the row, the network layer turns rows into weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportWeight {
    /// The neighbour this weight applies to.
    pub dst_zid: Zid,
    /// The weight to advertise toward it.
    pub weight: NonZeroU16,
}

/// Two configured rows named the same destination — the one way a
/// well-formed `transport_weights` list is still refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateLinkWeight {
    /// The destination named twice.
    pub dst_zid: Zid,
}

/// Turn configured rows into the map [`LinkstateNetwork::update_link_weights`]
/// takes, refusing a duplicate destination. Mirrors zenoh
/// `link_weights_from_config` (`zenoh/src/net/protocol/linkstate.rs` @
/// `fn link_weights_from_config`), including that the refusal happens HERE and
/// not at the config parse.
///
/// R2633 measured why that placement matters: a stock zenohd RESOLVES a document
/// whose rows collide (the parser is satisfied) and then dies building the
/// network — `[Routers Network] config contains a duplicate zid value for
/// transport weight: 1`, exit 255, against exit 134 for a value the parser
/// itself rejects. wz's config ingest also validates documents destined for
/// OTHER nodes, so it must accept what the parser accepts; this is where the
/// collision is caught.
pub fn link_weights_from_config(
    rows: &[TransportWeight],
) -> Result<LinkWeights, DuplicateLinkWeight> {
    let mut out = HashMap::with_capacity(rows.len());
    for row in rows {
        if out
            .insert(row.dst_zid, LinkEdgeWeight::from_raw(row.weight.get()))
            .is_some()
        {
            return Err(DuplicateLinkWeight {
                dst_zid: row.dst_zid,
            });
        }
    }
    Ok(out)
}

/// A node (vertex) in the topology graph — one peer's advertised state.
/// Mirrors zenoh `Node` (`network.rs:56-62`). `whatami` is the typed
/// [`WhatAmI`] role (`None` until a link-state for the node arrives); the wire
/// codec carries the raw role byte, and the ingest validates it into the type,
/// so an out-of-set role is unrepresentable here. `locators` stays the codec's
/// host type (UTF-8 strings).
#[derive(Debug, Clone)]
pub struct Node {
    pub zid: Zid,
    pub whatami: Option<WhatAmI>,
    pub locators: Option<Vec<String>>,
    pub sn: u64,
    pub links: LinkWeights,
    /// R2878 (open-debt item 751, step 4) — whether the node is a region
    /// gateway, as the node itself advertised it (the G bit); several nodes of
    /// one net may carry it (`zenoh/src/net/protocol/network.rs`
    /// @ `pub(crate) is_gateway: bool,`). Self's is fixed by
    /// [`LinkstateNetwork::new_in_region`].
    pub is_gateway: bool,
}

/// Per-link routing state — the `psid -> zid` translation a received
/// `LinkStateList` from this link is decoded against. Mirrors zenoh `Link`
/// (`network.rs:70-108`) minus the transport: the runtime owns the
/// face/transport; this holds only the routing identity and the mapping.
/// (zenoh's secondary `local_mappings` is a forwarding concern and lands
/// with the forwarding atom, not here.)
#[derive(Debug, Clone)]
pub struct Link {
    pub zid: Zid,
    /// R2894b (open-debt item 751, rule 8e) — whether the far end announced
    /// itself SOUTH-bound of this node, i.e. a gateway of the region this
    /// link belongs to. The pin's peer-side `Gossip` keeps the remote bound
    /// on every link and reads three decisions off it
    /// (`zenoh/src/net/protocol/gossip.rs` @ `is_gateway: remote_bound.is_south(),`):
    /// whether the neighbour is a gateway, whether a link-added change is
    /// sent on this link, and whether a new link's bootstrap carries links.
    pub remote_is_gateway: bool,
    mappings: HashMap<Psid, Zid>,
}

impl Link {
    /// A fresh link to the neighbour identified by `zid`, no mappings yet.
    pub fn new(zid: Zid, remote_is_gateway: bool) -> Self {
        Link {
            zid,
            remote_is_gateway,
            mappings: HashMap::new(),
        }
    }

    /// Record that this link's peer refers to `zid` by `psid`
    /// (zenoh `set_zid_mapping`).
    pub fn set_zid_mapping(&mut self, psid: Psid, zid: Zid) {
        self.mappings.insert(psid, zid);
    }

    /// Resolve a `psid` this link's peer used to the global `zid`
    /// (zenoh `get_zid`).
    pub fn get_zid(&self, psid: Psid) -> Option<&Zid> {
        self.mappings.get(&psid)
    }
}

/// Which fields of a node's `LinkState` a TX entry carries — the wz mirror of
/// zenoh `Details` (`network.rs:49`), narrowed to the field combinations wz
/// emits. An ENUM, not a `(zid, links, locators)` bool triple, so the
/// meaningless "neither zid nor links" combo is unrepresentable (the project's
/// make-illegal-states-unrepresentable rule). Each variant is one of zenoh's
/// selective re-advertisements:
/// - [`Full`](Self::Full) (zid + links + locators) — a new node: the receiver
///   learns its psid<->zid mapping, its links, AND its dial locators
///   ([`build_linkstate_list`](LinkstateNetwork::build_linkstate_list), the
///   `new` half of [`build_linkstate_split`](LinkstateNetwork::build_linkstate_split)).
/// - [`LinksOnly`](Self::LinksOnly) (links, no zid, no locators) — an updated
///   node the receiver already mapped: omit the ~16-byte zid, re-advertise just
///   its links/whatami (the D4 propagate optimisation; the receiver resolves the
///   omitted zid from the psid it learned earlier, and KEEPS the locators it
///   learned when the node was new — the ingest's preserve-on-None rule).
/// - [`ZidOnly`](Self::ZidOnly) (zid, no links, no locators) — a newly-linked
///   neighbour announced to EXISTING peers so a sibling entry referencing it by
///   psid resolves, without re-sending the neighbour's own (irrelevant to them)
///   links — the first entry of zenoh `add_link`'s 2-entry delta
///   (`network.rs:873-890`),
///   [`build_link_added_delta`](LinkstateNetwork::build_link_added_delta).
///
/// Locators ride [`Full`](Self::Full) only — a node's locators are advertised
/// when it is first introduced (a new neighbour's bootstrap full flood, and the
/// `new` half of a propagation), and the ingest's preserve-on-None rule keeps
/// them across the links-only updates that follow. A late-joining face is
/// bootstrapped with the FULL topology
/// ([`build_linkstate_list`](LinkstateNetwork::build_linkstate_list), every node
/// [`Full`](Self::Full)), so it learns this peer's and its direct neighbours'
/// locators (the per-source gate below withholds distant ones).
///
/// `Full` REQUESTS a node's locators, but the gossip-policy filter (zenoh's
/// two-part `gossip` gate) narrows which actually ride the wire:
/// - per SOURCE node: [`make_link_state`](LinkstateNetwork::make_link_state)
///   admits a node's locators only when
///   [`propagate_locators`](LinkstateNetwork::propagate_locators) does — self or
///   a direct neighbour — so a distant multihop node's locators are withheld
///   (the A4b port of zenoh `zenoh/src/net/protocol/gossip.rs`
///   @ `fn make_link_state`).
/// - per TARGET face: the driver's link-state fan-out skips a face whose role is
///   outside the `gossip_target` set (a client), zenoh's per-target
///   `send_on_link` (the A4a port, threaded on the handshake whatami — "F1").
///
/// Still pending (zenoh has it, wz does not yet): the `gossip_multihop` flag
/// that relays every node's locators across all hops, and config-sourcing the
/// gossip target per local whatami.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Details {
    Full,
    LinksOnly,
    /// zid, NO links — also the shape zenoh's GOSSIP re-flood uses
    /// (`zenoh/src/net/protocol/network.rs` @ `links: false,`): a gossip mesh
    /// advertises WHERE a node is, never how it is wired.
    ZidOnly,
}

impl Details {
    /// `(carry_zid, carry_links)` — the `LinkState` field gates this variant
    /// selects, the form [`make_link_state`](LinkstateNetwork::make_link_state)
    /// consumes.
    ///
    /// R2897 — there is NO locators column, because the pin has none that
    /// matters: every send overwrites the caller's choice with the per-node
    /// gate (`zenoh/src/net/protocol/network.rs` @ `idx.1.locators = self.propagate_locators(idx.0, transport);`).
    /// wz used to let the variant decide, so a links-only update or a zid-only
    /// introduction left out the self and direct-neighbour locators the pin
    /// sends with them, and a separate zid-plus-locators variant existed only
    /// to put them back for the gossip re-flood.
    fn fields(self) -> (bool, bool) {
        match self {
            Details::Full => (true, true),
            Details::LinksOnly => (false, true),
            Details::ZidOnly => (true, false),
        }
    }
}

/// A LinkState resolved from psid-space into zid-space — the intermediate
/// the ingest produces before applying it to the graph. Mirrors zenoh
/// `LocalLinkState` (`network.rs:96-103`). `locators` is `None` when the entry
/// carried no `L` field — a links-only re-advertisement — and the apply step
/// then KEEPS the node's existing locators (preserve-on-None).
struct LocalLinkState {
    sn: u64,
    zid: Zid,
    whatami: WhatAmI,
    links: LinkWeights,
    locators: Option<Vec<String>>,
    is_gateway: bool,
}

/// What a LinkStateList ingest changed, split the way zenoh's re-flood needs:
/// `new` = nodes seen for the first time with full state (a fresh insert, or a
/// placeholder getting its first real link-state — `oldsn == 0`); `updated` =
/// nodes already mapped that re-advertised (`oldsn > 0`); `removed` = nodes the
/// ensuing reachability prune dropped. The driver (step c3) re-floods `new`
/// FULL and `updated` LINKS-ONLY (the D4 `Details` split — zenoh
/// `network.rs:645-678`), and purges each `removed` node's subscription
/// interest (zenoh's per-removed-node purge on a link-state OAM,
/// `zenoh/src/net/routing/hat/peer/mod.rs` @ `fn handle_oam`). A NARROWED subset
/// of zenoh `Changes`
/// (`network.rs:110-114`, `(NodeIndex, Node)` pairs): wz carries only the zids
/// (the node payloads land when gossip needs them).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub new: Vec<Zid>,
    pub updated: Vec<Zid>,
    pub removed: Vec<Zid>,
}

/// A spanning tree rooted at one node, computed from THIS peer's vantage
/// (`self.idx`). `parent` is the next hop toward the root; `children` are
/// the nodes for which this peer is the next hop from the root; and
/// `directions[dest]` is the first hop from this peer toward `dest` along
/// the tree. Forwarding a message along its source's tree cannot loop —
/// a tree has no cycles. Mirrors zenoh `Tree` (`network.rs:116-121`).
#[derive(Debug, Clone, Default)]
pub struct Tree {
    pub parent: Option<NodeIndex>,
    pub children: Vec<NodeIndex>,
    pub directions: Vec<Option<NodeIndex>>,
}

/// The linkstate-peer topology graph. Mirrors zenoh `Network` (the
/// petgraph of `Node`s + the per-link state), narrowed to the routing
/// state c2 owns: the self node, the neighbour links, and their
/// psid<->zid mappings. The spanning trees + shortest-path distances
/// (zenoh's `trees` / `distances`) are step d.
///
/// `Clone` so that a holder sharing one graph between several versions of its
/// state can copy it before the first write to one of them.
#[derive(Clone)]
pub struct LinkstateNetwork {
    idx: NodeIndex,
    graph: Versioned<StableUnGraph<Node, f64>>,
    /// Secondary index `zid -> NodeIndex` so `get_idx` is O(1) instead of
    /// the O(n) scan zenoh does over its `Copy` 16-byte ids. Maintained as
    /// an invariant by `insert_node` (the single node-insertion path) and
    /// `remove_detached_nodes` (the single node-removal path), which keep it
    /// in lockstep with the petgraph node set — zenoh needs no such index
    /// (its O(n) `get_idx` reads the graph directly), so this is wz's added
    /// bookkeeping obligation.
    idx_by_zid: Versioned<HashMap<Zid, NodeIndex>>,
    links: Versioned<HashMap<LinkId, Link>>,
    next_link_id: LinkId,
    /// For a node of a single-hop gossip net, the sn of the entry that last SET its links, which
    /// is not the node's `sn`: an entry that names no links (what a neighbour says of a node it
    /// knows) raises the sn and leaves the links as they were. The ingest compares the two to
    /// take the node's own entry of an sn that hearsay reached first
    /// ([`process_linkstates_peer_to_peer`](Self::process_linkstates_peer_to_peer)). A node with
    /// no row has had no links set.
    links_sn: HashMap<Zid, u64>,
    /// Per-root spanning trees from this peer's vantage, indexed by the
    /// root node's `NodeIndex::index()` (sparse; gaps are default Trees).
    /// Rebuilt by `compute_trees`.
    trees: Versioned<Vec<Tree>>,
    /// Shortest-path distance from this peer to each node, indexed by
    /// `NodeIndex::index()`. The self-rooted Bellman-Ford result.
    distances: Versioned<Vec<f64>>,
    /// zenoh `gossip_multihop` (`scouting.gossip.multihop`, default false): when
    /// true, EVERY node's locators ride a flood, not just self's and its direct
    /// neighbours' — [`propagate_locators`](Self::propagate_locators) then admits
    /// all sources. Off by default (the next-hop-only locator gossip the
    /// non-multihop default gives), flipped via
    /// [`set_gossip_multihop`](Self::set_gossip_multihop).
    gossip_multihop: bool,
    /// zenoh `full_linkstate` (`Network::new`'s parameter, sourced from
    /// `routing.peer.mode`): `true` = the LINKSTATE peer mode this graph was
    /// written for (`hat/linkstate_peer`), where an ingest rebuilds edges and
    /// GCs whatever the update detached; `false` = zenoh's DEFAULT
    /// `peer_to_peer` GOSSIP mode (`hat/p2p_peer`), where an ingest only learns
    /// nodes and their locators — no edges, no prune.
    ///
    /// R311y431 — the flag exists because the two ingests are not
    /// interchangeable and the difference is observable: a gossip flood carries
    /// links-less entries, and running them through the linkstate ingest makes
    /// every one of them unreachable, so the trailing
    /// [`remove_detached_nodes`](Self::remove_detached_nodes) deletes the node
    /// the flood just introduced. That is why a wz peer in a default-configured
    /// zenoh subsystem saw its sibling appear and vanish rather than becoming a
    /// dial candidate. Defaults to `true` (wz's own mode); flipped via
    /// [`set_full_linkstate`](Self::set_full_linkstate).
    full_linkstate: Versioned<bool>,
    /// zenoh `Network::link_weights`
    /// (`zenoh/src/net/protocol/network.rs` @ `pub(crate) link_weights`): the CONFIGURED weight
    /// self advertises on its link to each named neighbour, sourced upstream
    /// from `routing.router.linkstate.transport_weights`
    /// (`zenoh/src/net/protocol/linkstate.rs` @ `fn link_weights_from_config`).
    /// A neighbour absent from the map is advertised
    /// at the unset weight, so the edge falls back to whatever the far end
    /// advertises, or [`LinkEdgeWeight::DEFAULT`]. Read by
    /// [`add_link`](Self::add_link) and replaced by
    /// [`update_link_weights`](Self::update_link_weights). Empty by default.
    link_weights: LinkWeights,
    /// R2893 (open-debt item 751, rule 8d) — WHICH of the pin's two gossiping
    /// objects this graph stands for. The two agree whenever links are
    /// flooded, and diverge in single-hop gossip; see [`NetObject`].
    object: NetObject,
}

/// R2893 (open-debt item 751, rule 8d) — the pin has TWO objects that gossip,
/// and wz had one flag for both. A region's net is `Network`
/// (`zenoh/src/net/protocol/network.rs` @ `pub(crate) full_linkstate: bool,`),
/// which with `full_linkstate` and `gossip_multihop` both off keeps a new link's neighbour out of the graph,
/// writes no self link and tells existing links nothing
/// (`zenoh/src/net/protocol/network.rs` @ `if self.full_linkstate || self.gossip_multihop {`);
/// the router's south peer region is that object. A peer's own north region
/// is `Gossip` (`zenoh/src/net/protocol/gossip.rs` @ `pub(crate) fn add_link`),
/// which adds the neighbour's node and announces self on every link. The two
/// only differ in single-hop gossip, so this is read only there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NetObject {
    /// A region's net: what [`LinkstateNetwork::new_in_region`] builds.
    Network,
    /// A peer's own gossip graph: what [`LinkstateNetwork::new`] builds. Its
    /// single-hop behaviour is wz's earlier gossip port, unchanged by R2893;
    /// holding it to the pin's `Gossip` object is item 751's rule 8e.
    Gossip,
}

impl LinkstateNetwork {
    /// A graph seeded with the local (self) node — sn starts at 1, as in
    /// zenoh `Network::new` (`network.rs:156-162`). The peer's graph: in
    /// single-hop gossip it is the pin's `Gossip` object (`NetObject`).
    pub fn new(self_zid: Zid, self_whatami: WhatAmI) -> Self {
        let mut net = Self::new_in_region(self_zid, self_whatami, false);
        net.object = NetObject::Gossip;
        net
    }

    /// R2893 — a region's `Network` with links flooded by neither mode: the
    /// state in which the pin's `Network` keeps its graph to what neighbours
    /// announce and sends nothing on a link change.
    fn is_single_hop_network(&self) -> bool {
        self.object == NetObject::Network && !*self.full_linkstate && !self.gossip_multihop
    }

    /// R2894b (751 rule 8e) — a peer's graph in the state the pin's `Gossip`
    /// object always is: gossip, single hop. Its flood decisions read the
    /// far end's bound off each link.
    fn is_single_hop_gossip(&self) -> bool {
        self.object == NetObject::Gossip && !*self.full_linkstate && !self.gossip_multihop
    }

    /// R2894b — whether a link-added change is sent on `link`. A single-hop
    /// `Network` tells no existing link (see
    /// [`build_link_added_delta_for_existing`](Self::build_link_added_delta_for_existing));
    /// a single-hop `Gossip` tells only its gateways
    /// (`zenoh/src/net/protocol/gossip.rs` @ `.filter(|link| link.zid != zid && link.remote_bound.is_south())`);
    /// every other graph tells every link.
    pub fn link_hears_link_added(&self, link: LinkId) -> bool {
        if !self.is_single_hop_gossip() {
            return true;
        }
        self.links.get(&link).is_some_and(|l| l.remote_is_gateway)
    }

    /// R2878 (open-debt item 751, step 4) — [`new`](Self::new) for a net that
    /// serves a region, with self a gateway of it exactly when the region lies
    /// south: the pin seeds its self node that way, at sn 1, and never changes
    /// it (`zenoh/src/net/protocol/network.rs` @ `is_gateway: bound.is_south(),`).
    /// [`new`](Self::new) is the north-bound case, as the pin's
    /// `Bound::default()` is `North`.
    pub fn new_in_region(self_zid: Zid, self_whatami: WhatAmI, is_gateway: bool) -> Self {
        let mut graph = StableUnGraph::default();
        let idx = graph.add_node(Node {
            zid: self_zid,
            whatami: Some(self_whatami),
            locators: None,
            sn: 1,
            links: HashMap::new(),
            is_gateway,
        });
        let mut idx_by_zid = HashMap::new();
        idx_by_zid.insert(self_zid, idx);
        LinkstateNetwork {
            idx,
            graph: Versioned::new(graph),
            idx_by_zid: Versioned::new(idx_by_zid),
            links: Versioned::new(HashMap::new()),
            next_link_id: 0,
            links_sn: HashMap::new(),
            // one (trivial) self-rooted tree + a zero self-distance, as in
            // zenoh `Network::new` (`network.rs:174-179`).
            trees: Versioned::new(vec![Tree {
                parent: None,
                children: vec![],
                directions: vec![None],
            }]),
            distances: Versioned::new(vec![0.0]),
            // non-multihop by default: a node's locators travel one hop (zenoh
            // `scouting.gossip.multihop` default false).
            gossip_multihop: false,
            // wz's own peer mode is zenoh's `routing.peer.mode = "linkstate"`
            // (this graph mirrors `hat/linkstate_peer`), so the linkstate ingest
            // is the default; a deploy joining a gossip subsystem flips it.
            full_linkstate: Versioned::new(true),
            // no configured weights: every self link advertises the unset
            // weight, as a zenoh router with no `transport_weights` does.
            link_weights: HashMap::new(),
            object: NetObject::Network,
        }
    }

    /// The self node index.
    pub fn self_idx(&self) -> NodeIndex {
        self.idx
    }

    /// The self node's zid.
    pub fn self_zid(&self) -> &Zid {
        &self.graph[self.idx].zid
    }

    /// Set self's advertised dial locators (its listen addresses) on the self
    /// node, so they ride every FULL flood self originates — the wz analog of
    /// zenoh reading `runtime.get_locators()` for the self entry
    /// (`network.rs:337-339`). The driver calls this once at startup (before
    /// the first face registers, so the first flood already carries them). An
    /// empty list clears the advertisement (self emits no `L` field — the
    /// signature-stable default for a node that does not announce locators).
    pub fn set_self_locators(&mut self, locators: Vec<String>) {
        self.graph[self.idx].locators = (!locators.is_empty()).then_some(locators);
    }

    /// Number self's next entry after `last`, the last its node was told under by another speaker
    /// for it: a neighbour takes no entry numbered before the one it holds. Nothing is written where
    /// the entry is numbered so far already, as a write of the graph moves
    /// [`Self::route_version`] and every route kept goes with it.
    pub fn number_after(&mut self, last: u64) {
        if self.graph[self.idx].sn < last {
            self.graph[self.idx].sn = last;
        }
    }

    /// Number self's entry anew where nothing of it changed: a neighbour that was told it with less
    /// than it holds ([`Self::build_new_link_bootstrap`]) reads one that says more only as newer.
    pub fn renumber(&mut self) {
        self.graph[self.idx].sn += 1;
    }

    /// The nodes of this net that advertise themselves as region gateways,
    /// self included (`zenoh/src/net/routing/hat/router/mod.rs`
    /// @ `.filter_map(|n| n.is_gateway.then_some(n.zid))`).
    pub fn gateways(&self) -> Vec<Zid> {
        self.graph
            .node_weights()
            .filter(|node| node.is_gateway)
            .map(|node| node.zid)
            .collect()
    }

    /// The gateways `zid` itself links to, or `None` when `zid` is not in the
    /// net: the candidates the pin's inter-region filter picks the forwarding
    /// gateway from
    /// (`zenoh/src/net/routing/hat/router/mod.rs` @ `.filter_map(|n| (n.is_gateway && node.links.contains_key(&n.zid)).then_some(n.zid))`).
    /// The links read are the ones `zid` ADVERTISED, not the graph's edges.
    pub fn gateways_of(&self, zid: &Zid) -> Option<Vec<Zid>> {
        let node = self.get_node(zid)?;
        Some(
            self.graph
                .node_weights()
                .filter(|n| n.is_gateway && node.links.contains_key(&n.zid))
                .map(|n| n.zid)
                .collect(),
        )
    }

    /// Enable or disable zenoh `gossip_multihop` (`scouting.gossip.multihop`).
    /// On: a node's locators ride every flood regardless of hop distance; off
    /// (the default): only self's and direct neighbours' do
    /// (`propagate_locators`). The config seam the
    /// driver threads its deploy setting through; an all-default deploy never
    /// calls it, so the non-multihop one-hop behaviour is unchanged.
    pub fn set_gossip_multihop(&mut self, enabled: bool) {
        self.gossip_multihop = enabled;
    }

    /// Whether this graph rides distant nodes' locators on every flood — the
    /// reader half of [`set_gossip_multihop`](Self::set_gossip_multihop).
    ///
    /// R2641 added it for the reason [`full_linkstate`](Self::full_linkstate)
    /// already had one: a setter whose value nothing can read back is a
    /// write-only knob, so a caller that sets it on several graphs cannot check
    /// that it landed on all of them. Its sibling was symmetric; this one was
    /// not.
    pub fn gossip_multihop(&self) -> bool {
        self.gossip_multihop
    }

    /// Select the peer routing mode this graph ingests for — zenoh
    /// `routing.peer.mode`. `true` (the default) = `"linkstate"`; `false` =
    /// zenoh's default `"peer_to_peer"` gossip mode.
    ///
    /// zenoh takes this at `Network::new` because the mode is a subsystem-wide
    /// config decided before anything connects ("needs to be set to the same
    /// value in all peers and routers of the subsystem",
    /// `DEFAULT_CONFIG.json5`); wz exposes it as a setter for the same reason
    /// [`set_gossip_multihop`](Self::set_gossip_multihop) is one — the driver
    /// threads deploy settings in after construction, and a constructor
    /// parameter would churn every `LinkstateNetwork::new` call site for a value
    /// almost all of them leave alone.
    pub fn set_full_linkstate(&mut self, enabled: bool) {
        *self.full_linkstate = enabled;
    }

    /// Whether this graph ingests in the LINKSTATE peer mode (see
    /// [`set_full_linkstate`](Self::set_full_linkstate)). The driver reads it to
    /// pick the matching RE-FLOOD shape, so the two halves of the mode cannot
    /// drift apart.
    pub fn full_linkstate(&self) -> bool {
        *self.full_linkstate
    }

    /// Whether a gossip re-flood may carry `zid`'s announcement onward — zenoh
    /// `network.rs:595` (`self.gossip_multihop || self.links.values().any(|link|
    /// link.zid == ls.zid)`). Without multihop a gossip node relays only its
    /// DIRECT neighbours' announcements, which is what keeps a gossip mesh's
    /// locator knowledge one hop deep.
    pub fn gossip_reflood_admits(&self, zid: &Zid) -> bool {
        self.gossip_multihop || self.links.values().any(|link| link.zid == *zid)
    }

    /// Build the gossip (`peer_to_peer`) re-flood list: one zid-only entry per
    /// node, which carries its locators where the per-node gate admits them
    /// (see `Details::fields`) and no links. The
    /// gossip-mode counterpart of
    /// [`build_linkstate_split`](Self::build_linkstate_split), which is the
    /// linkstate-mode shape.
    pub fn build_linkstate_gossip(&self, nodes: &[Zid]) -> Result<LinkstateListOwned, CodecError> {
        into_list(
            nodes
                .iter()
                .filter_map(|zid| self.get_idx(zid))
                .map(|idx| self.make_link_state(idx, Details::ZidOnly)),
        )
    }

    /// The dial locators a node has advertised, or `None` if it is unknown or
    /// has announced none. The discovery read a gossip/autoconnect consumer
    /// dials toward (the data this ingest populates).
    pub fn node_locators(&self, zid: &Zid) -> Option<&[String]> {
        self.get_idx(zid)
            .and_then(|idx| self.graph[idx].locators.as_deref())
    }

    /// The number of nodes currently known (including self).
    pub fn node_count(&self) -> usize {
        self.graph.node_count()
    }

    /// R2908 — a number that changes whenever anything a ROUTE is read from
    /// may have changed: the graph, the zid index, the links (their psid
    /// mappings and the gossip neighbour test), the trees, the distances and
    /// the peer mode. A route cached against one value is stale once this
    /// differs, which is upstream's `routes_version` read off the table
    /// rather than bumped at each call site
    /// (`zenoh/src/net/routing/dispatcher/tables.rs` @ `pub(crate) routes_version: RoutesVersion,`).
    ///
    /// Each input is a [`Versioned`] field, so no mutation of one can skip
    /// the count; the sum of increasing counters moves whenever any of them
    /// does. What is deliberately NOT here: `link_weights` and the gossip
    /// flags, which decide what this node FLOODS, not where a route goes; a
    /// weight change reaches routes through the recompute of `trees` it
    /// schedules.
    pub fn route_version(&self) -> u64 {
        [
            self.graph.version(),
            self.idx_by_zid.version(),
            self.links.version(),
            self.trees.version(),
            self.distances.version(),
            self.full_linkstate.version(),
        ]
        .into_iter()
        .fold(0u64, u64::wrapping_add)
    }

    /// Iterate the zids of every node currently in the graph — self (seeded at
    /// construction) plus every node discovered via link-state. This is the
    /// membership set zenoh's `shared_nodes` intersects across the two router
    /// meshes (`network.rs:1197`, `node_references()`), used by the router
    /// master election. Reads the `idx_by_zid` secondary index, which
    /// `insert_node` / `remove_detached_nodes` keep in lockstep with the graph,
    /// so a pruned node is absent here exactly as it is in the graph (no stale
    /// membership).
    pub fn node_zids(&self) -> impl Iterator<Item = Zid> + '_ {
        self.idx_by_zid.keys().copied()
    }

    /// The number of edges (mutual links) in the topology graph.
    pub fn edge_count(&self) -> usize {
        self.graph.edge_count()
    }

    /// The weight of the edge between two nodes, if a mutual link exists.
    /// Used by the spanning-tree / shortest-path computation (step d) and
    /// by tests; the value carries the sub-1% tie-break jitter.
    pub fn edge_weight(&self, a: &Zid, b: &Zid) -> Option<f64> {
        let ia = self.get_idx(a)?;
        let ib = self.get_idx(b)?;
        let edge = self.graph.find_edge(ia, ib)?;
        self.graph.edge_weight(edge).copied()
    }

    /// What this node can report about EACH of its own links — zenoh
    /// `Net::links_info` (`zenoh/src/net/protocol/network.rs` @ `fn links_info`),
    /// the map an admin `sessions[].weight` is looked up in.
    ///
    /// ONE derivation site, deliberately, and that is the reason this is a graph
    /// method rather than something the admin layer assembles. `src_weight` and
    /// `dst_weight` are the SAME lookup with the two zids swapped, so a caller
    /// doing it itself can transpose them and produce a report that is
    /// well-formed, plausible, and backwards — no type and no test of the
    /// caller's would catch it. Here the swap is written once.
    ///
    /// Keyed by NEIGHBOUR zid, over self's incident edges only: an edge exists
    /// exactly where a mutual link does, so a neighbour that has not yet
    /// reciprocated is absent rather than present-with-nulls — which is what
    /// makes the admin layer's `None` mean "no such link" and not "no weight".
    ///
    /// ⚠ `actual_weight` truncates the stored `f64` back to `u16`, as upstream
    /// does. That is NOT always the configured number: the stored value carries
    /// the sub-1% tie-break jitter, so a weight above ~100 can truncate a whole
    /// unit high. The cast is upstream's, and mirroring it is the point.
    pub fn links_info(&self) -> LinksInfo {
        use petgraph::visit::EdgeRef;

        let self_idx = self.self_idx();
        let self_zid = *self.self_zid();
        let mut out = HashMap::new();
        for edge in self.graph.edges(self_idx) {
            // `edges()` on an UNdirected graph normalises `source()` to the
            // queried node, but the far end is taken by comparison rather than
            // by trusting that, because getting it backwards here is exactly
            // the transposition this method exists to prevent.
            let peer_idx = if edge.source() == self_idx {
                edge.target()
            } else {
                edge.source()
            };
            let peer_zid = self.graph[peer_idx].zid;
            out.insert(
                peer_zid,
                LinkInfo {
                    src_weight: self.graph[self_idx]
                        .links
                        .get(&peer_zid)
                        .copied()
                        .unwrap_or_default()
                        .advertised(),
                    dst_weight: self.graph[peer_idx]
                        .links
                        .get(&self_zid)
                        .copied()
                        .unwrap_or_default()
                        .advertised(),
                    actual_weight: *edge.weight() as u16,
                },
            );
        }
        out
    }

    /// Find a node index by zid — an O(1) secondary-index lookup (the
    /// `zid -> NodeIndex` map kept by `insert_node`). zenoh does an O(n)
    /// scan (`network.rs:256`); the index avoids the compounding scan cost
    /// across `rebuild_edges` / ingest / the per-query accessors.
    pub fn get_idx(&self, zid: &Zid) -> Option<NodeIndex> {
        self.idx_by_zid.get(zid).copied()
    }

    /// Look up a node by zid.
    pub fn get_node(&self, zid: &Zid) -> Option<&Node> {
        self.get_idx(zid).map(|i| &self.graph[i])
    }

    /// This node's wire `psid` for `zid` (its petgraph `NodeIndex` as the
    /// compact local id, `local_psid`), or `None` if `zid` is unknown. The
    /// routing-context `node_id` a forwarder stamps on a data message it
    /// floods FROM `zid`'s spanning tree: each receiver remaps it back to a
    /// `zid` via its own link's `psid <-> zid` mapping (zenoh
    /// `get_local_context`, `network.rs:273`).
    pub fn local_psid_of(&self, zid: &Zid) -> Option<u64> {
        self.get_idx(zid).map(local_psid)
    }

    /// The single node-insertion path: add the node to the petgraph AND the
    /// `idx_by_zid` secondary index together, so the two never desync.
    fn insert_node(&mut self, node: Node) -> NodeIndex {
        let zid = node.zid;
        let idx = self.graph.add_node(node);
        self.idx_by_zid.insert(zid, idx);
        idx
    }

    /// Insert a node for `zid` if absent, returning its index (the upsert
    /// primitive the LinkStateList ingest in c2b builds on). A freshly
    /// inserted node has sn 0 / unknown whatami until a link-state for it
    /// arrives.
    pub fn ensure_node(&mut self, zid: Zid) -> NodeIndex {
        if let Some(i) = self.get_idx(&zid) {
            return i;
        }
        self.insert_node(Node {
            zid,
            whatami: None,
            locators: None,
            sn: 0,
            links: HashMap::new(),
            // a placeholder carries no bit until its own link-state does, as
            // the pin's reintroduced node does not.
            is_gateway: false,
        })
    }

    /// Register a new link to a neighbour and connect self to it in the
    /// graph, returning the link id. The runtime calls this when a peer
    /// face is established (step c3). Mirrors zenoh `add_link`
    /// (`network.rs:812-859`): introduce the neighbour node, record that
    /// self now links to it (bumping self's link-state sn), and form the
    /// edge if the neighbour already advertises self back. The link carries
    /// the weight configured for `peer_zid`, as zenoh's does through
    /// `get_default_link_weight_to`
    /// (`zenoh/src/net/protocol/network.rs` @ `fn get_default_link_weight_to`).
    ///
    /// A link whose far end announced no south bound; see
    /// [`add_link_bound`](Self::add_link_bound).
    pub fn add_link(&mut self, peer_zid: Zid, peer_whatami: WhatAmI) -> LinkId {
        self.add_link_bound(peer_zid, peer_whatami, false)
    }

    /// R2894b (open-debt item 751, rule 8e) — [`add_link`](Self::add_link)
    /// for a link whose far end's bound is known: `remote_is_gateway` is
    /// whether it announced itself south-bound of this node. A peer's
    /// single-hop `Gossip` graph takes the neighbour's gateway bit from it,
    /// where the pin's does (`zenoh/src/net/protocol/gossip.rs` @ `is_gateway: remote_bound.is_south(),`);
    /// every graph keeps it on the link for the flood decisions that read it.
    pub fn add_link_bound(
        &mut self,
        peer_zid: Zid,
        peer_whatami: WhatAmI,
        remote_is_gateway: bool,
    ) -> LinkId {
        let id = self.next_link_id;
        self.next_link_id += 1;
        self.links
            .insert(id, Link::new(peer_zid, remote_is_gateway));

        // R2893 (open-debt item 751, rule 8d) — a single-hop gossip `Network`
        // keeps the LINK and nothing else: no node for the neighbour, no self
        // link, no sn bump. The pin puts all three under the same mode test
        // (`zenoh/src/net/protocol/network.rs` @ `if self.full_linkstate || self.gossip_multihop {`),
        // because such a graph floods no links and builds no edges; the
        // neighbour's node arrives with its own announcement, and a route to
        // it is read off the link table (`is_direct_neighbour`).
        if self.is_single_hop_network() {
            return id;
        }
        if self.get_idx(&peer_zid).is_none() {
            self.insert_node(Node {
                zid: peer_zid,
                whatami: Some(peer_whatami),
                locators: None,
                sn: 0,
                links: HashMap::new(),
                // the pin's `Network::add_link` introduces the neighbour
                // without the bit; its own link-state brings it. Its peer-side
                // `Gossip` reads the bit off the link's remote bound instead.
                is_gateway: self.is_single_hop_gossip() && remote_is_gateway,
            });
        }
        let weight = self
            .link_weights
            .get(&peer_zid)
            .copied()
            .unwrap_or_default();
        self.graph[self.idx].links.insert(peer_zid, weight);
        self.graph[self.idx].sn += 1;
        self.rebuild_edges(self.idx);
        id
    }

    /// Replace the configured per-neighbour link weights, re-weighting every
    /// self link whose configured weight changed. Mirrors zenoh
    /// `update_link_weights`
    /// (`zenoh/src/net/protocol/network.rs` @ `fn update_link_weights`) clause
    /// for clause:
    ///
    /// - a link is touched only when its entry in the OLD map differs from its
    ///   entry in the NEW one; it then takes the new weight, or the unset
    ///   weight when the neighbour left the map;
    /// - the new map is stored whether or not any link moved, so a neighbour
    ///   that connects later reads it in [`add_link`](Self::add_link);
    /// - returns `false`, with self's sn untouched, when no link moved or when
    ///   this graph is in neither linkstate nor multihop mode — a gossip graph
    ///   carries no edges to re-weight and floods no links;
    /// - otherwise refreshes the edge to every touched neighbour that already
    ///   advertises self back, bumps self's sn, and returns `true`.
    ///
    /// `true` is the caller's obligation to flood self's links-only
    /// link-state — zenoh does that inside this function
    /// (`zenoh/src/net/protocol/network.rs` @ `fn send_on_links`); this graph owns no transports,
    /// so the driver does it on the return value.
    pub fn update_link_weights(&mut self, link_weights: LinkWeights) -> bool {
        let mut dests_to_update = Vec::new();
        for (dst_zid, weight) in &mut self.graph[self.idx].links {
            let old_weight = self.link_weights.get(dst_zid);
            let new_weight = link_weights.get(dst_zid);
            if old_weight == new_weight {
                continue;
            }
            *weight = new_weight.copied().unwrap_or_default();
            dests_to_update.push(*dst_zid);
        }

        self.link_weights = link_weights;

        if dests_to_update.is_empty() || !(*self.full_linkstate || self.gossip_multihop) {
            return false;
        }

        let self_zid = self.graph[self.idx].zid;
        for dest in dests_to_update {
            if let Some(dest_idx) = self.get_idx(&dest) {
                if self.graph[dest_idx].links.contains_key(&self_zid) {
                    self.update_edge(self.idx, dest_idx);
                }
            }
        }

        self.graph[self.idx].sn += 1;
        true
    }

    /// Borrow a link by id.
    pub fn get_link(&self, id: LinkId) -> Option<&Link> {
        self.links.get(&id)
    }

    /// Mutably borrow a link by id (for recording psid<->zid mappings).
    pub fn get_link_mut(&mut self, id: LinkId) -> Option<&mut Link> {
        self.links.get_mut(&id)
    }

    /// Remove a link (the peer face went down): drop the per-link mapping
    /// state, disconnect self from the neighbour in the graph (self no longer
    /// advertises the link, so the self<->neighbour edge is pruned and self's
    /// link-state sn is bumped), then GC every node the link's loss detached
    /// from the mesh. Returns the zids of those pruned nodes (the departed
    /// neighbour itself when it had no other path, plus anything reachable
    /// only through it). Mirrors zenoh `remove_link` (`network.rs:936-988`):
    /// self-side bookkeeping then `remove_detached_nodes`. An unknown link id
    /// is a no-op returning an empty vec.
    pub fn remove_link(&mut self, id: LinkId) -> Vec<Zid> {
        let link = match self.links.remove(&id) {
            Some(link) => link,
            None => return Vec::new(),
        };
        // R2893 (751 rule 8d) — the single-hop gossip `Network` arm: no self link was
        // written and no edge exists, so there is nothing to re-flood or DFS;
        // the neighbour's node goes with its last link, as the pin removes it
        // (`zenoh/src/net/protocol/network.rs` @ `self.graph.remove_node(idx);`).
        // The pin returns no detached set because its peer hat purges per
        // face; this graph's caller purges interest per zid, so the removed
        // neighbour is returned instead, which is the same purge.
        if self.is_single_hop_network() {
            if self.is_direct_neighbour(&link.zid) {
                return Vec::new();
            }
            // The neighbour is gone whether or not it ever announced itself:
            // its declarations were registered off the link, not the graph.
            if let Some(idx) = self.get_idx(&link.zid) {
                if self.graph.remove_node(idx).is_some() {
                    self.idx_by_zid.remove(&link.zid);
                    self.scrub_trees(&[idx]);
                }
            }
            return vec![link.zid];
        }
        self.graph[self.idx].links.remove(&link.zid);
        self.graph[self.idx].sn += 1;
        self.rebuild_edges(self.idx);
        self.remove_detached_nodes()
    }

    /// GC every node no longer reachable from self over the ADVERTISEMENT
    /// graph, returning the pruned nodes' zids. Mirrors zenoh
    /// `remove_detached_nodes` (`network.rs:990-1013`): a DFS from `self.idx`
    /// following each visited node's advertised `links` (NOT the petgraph
    /// edges — reachability is over what nodes claim to link to, so a node is
    /// kept as long as a chain of advertisements leads to it), then any
    /// node the DFS never reached is removed. A node that left the mesh (its
    /// last advertiser dropped it, or the only link toward it went down)
    /// would otherwise linger as a ghost vertex — unbounded memory growth and
    /// topology divergence from a zenoh peer that did prune. Run after every
    /// topology mutation that can sever reachability: the ingest tail
    /// (`process_linkstates`) and `remove_link`.
    ///
    /// Unlike zenoh (which returns `(NodeIndex, Node)` pairs for gossip), wz
    /// returns just the zids — the only thing the driver needs to purge the
    /// pruned nodes' subscription interest. Keeps the `idx_by_zid` secondary
    /// index in lockstep: every node dropped from the graph is dropped from
    /// the index too (wz's removal-side invariant — see the field doc).
    fn remove_detached_nodes(&mut self) -> Vec<Zid> {
        use petgraph::visit::{VisitMap, Visitable};

        let mut dfs_stack = vec![self.idx];
        let mut visit_map = self.graph.visit_map();
        while let Some(node) = dfs_stack.pop() {
            if visit_map.visit(node) {
                // Collect first: the `links` borrow of `self.graph` must end
                // before `get_idx` borrows `self` again.
                let succ_zids: Vec<Zid> = self.graph[node].links.keys().cloned().collect();
                for succ_zid in succ_zids {
                    if let Some(succ) = self.get_idx(&succ_zid) {
                        if !visit_map.is_visited(&succ) {
                            dfs_stack.push(succ);
                        }
                    }
                }
            }
        }

        let mut removed = Vec::new();
        let mut removed_idxs: Vec<NodeIndex> = Vec::new();
        for idx in self.graph.node_indices().collect::<Vec<NodeIndex>>() {
            if !visit_map.is_visited(&idx) {
                if let Some(node) = self.graph.remove_node(idx) {
                    // GC event (zenoh debug!s the same, `network.rs:1008`): a
                    // node left the reachable mesh and is pruned.
                    wz_session_core::diag_debug!("pruning detached node {:?}", node.zid);
                    self.idx_by_zid.remove(&node.zid);
                    removed.push(node.zid);
                    removed_idxs.push(idx);
                }
            }
        }
        if !removed_idxs.is_empty() {
            self.scrub_trees(&removed_idxs);
        }
        removed
    }

    /// Drop every reference to a freed `NodeIndex` from the cached spanning
    /// trees + distances, maintaining the invariant: the trees NEVER reference
    /// an index that has left the graph. This is load-bearing for safety, not
    /// just tidiness — `StableUnGraph` REUSES a freed index on the next
    /// `add_node`, and the tree recompute is COALESCED onto a later tick (D2c),
    /// so a stale `trees` entry holding a freed index would, after a reuse,
    /// resolve via `node_weight` to a DIFFERENT live node and silently misroute
    /// a Push toward the wrong neighbour during the coalescing window. (The
    /// `node_weight` guard in the accessors only catches a still-absent index;
    /// it cannot catch a reused one.) Scrubbing the freed indices here leaves
    /// the trees consistent-but-possibly-incomplete — affected routes resolve
    /// to None (drop) until the tick recompute rebuilds them, exactly the
    /// bounded staleness D2c already accepts, and NEVER an aliased misroute.
    fn scrub_trees(&mut self, freed: &[NodeIndex]) {
        for &f in freed {
            // the tree ROOTED at a freed index is meaningless; a node that
            // reuses the index must not read the departed node's tree.
            if let Some(tree) = self.trees.get_mut(f.index()) {
                *tree = Tree::default();
            }
            if let Some(dist) = self.distances.get_mut(f.index()) {
                *dist = f64::INFINITY;
            }
        }
        for tree in self.trees.iter_mut() {
            tree.children.retain(|c| !freed.contains(c));
            if tree.parent.is_some_and(|p| freed.contains(&p)) {
                tree.parent = None;
            }
            // a freed index appearing as a direction VALUE (a first hop), or as
            // a direction SLOT (a destination), is nulled.
            for dir in &mut tree.directions {
                if dir.is_some_and(|d| freed.contains(&d)) {
                    *dir = None;
                }
            }
            for &f in freed {
                if let Some(slot) = tree.directions.get_mut(f.index()) {
                    *slot = None;
                }
            }
        }
    }

    /// Ingest a `LinkStateList` received on link `src_link_id`: learn its
    /// psid<->zid mappings, then apply the (zid-resolved) link-states to
    /// the graph under the sn-staleness gate. Returns the nodes it changed.
    /// Mirrors zenoh's receive path for the linkstate-peer (full-linkstate)
    /// mode — `convert_to_local_link_states` (`network.rs:457`) then the
    /// `link_states` full path (`network.rs:705-808`: node update + edge
    /// rebuild). NOT the `!full_linkstate` `process_linkstates_peer_to_peer`
    /// (that path does no edge rebuild); the linkstate-peer HAT sets
    /// the mesh arm (`zenoh/src/net/routing/hat/peer/mod.rs` @ `Network {`;
    /// 1.10.0 replaced the `full_linkstate` flag with the peer hat's
    /// `Gossip`/`Network` enum).
    pub fn ingest_linkstate_list(
        &mut self,
        src_link_id: LinkId,
        list: LinkstateListOwned,
    ) -> Changes {
        let local = self.convert_to_local_link_states(src_link_id, list);
        self.process_linkstates(local)
    }

    /// Build one node's `LinkState` keyed by its local `psid` (the petgraph
    /// `NodeIndex`), carrying exactly the fields [`details`](Details) selects:
    /// its links (each resolved to the neighbour's local psid) with weights when
    /// `details.links`, and its zid (so the receiver learns the psid<->zid
    /// mapping) when `details.zid`. whatami + sn ride every entry. Mirrors zenoh
    /// `make_link_state` (`network.rs:304-348`), whose `Details` likewise gates
    /// the links iteration and the zid field. The links-only / zid-only forms
    /// are the D4 selective-re-advertisement deltas (a node the receiver already
    /// mapped need not re-send its ~16-byte zid; a sibling need not re-send a
    /// new neighbour's links). Locators ride the FULL form only (a node's dial
    /// addresses, advertised when it is first introduced); the ingest's
    /// preserve-on-None rule keeps them across the links-only updates that follow.
    ///
    /// Self has no cap on its links, and the protocol bounds the codec's `links`
    /// by nothing, so the entry holds every one of them.
    fn make_link_state(
        &self,
        idx: NodeIndex,
        details: Details,
    ) -> Result<LinkstateOwned, CodecError> {
        let node = &self.graph[idx];
        let (want_zid, want_links) = details.fields();
        // links: resolve each neighbour zid to its local psid, with a weight per
        // link (zenoh make_link_state, `network.rs:308-325`) — ONLY when the
        // variant carries links; an entry that omits links (a zid-only neighbour
        // announcement) leaves the list empty, like zenoh's `if details.links`.
        let mut links = Vec::new();
        let mut weights = Vec::new();
        let mut has_weight = false;
        if want_links {
            for (dest_zid, weight) in &node.links {
                if let Some(dest_idx) = self.get_idx(dest_zid) {
                    links.push(LinkstateLink {
                        psid: local_psid(dest_idx),
                    });
                    weights.push(LinkstateWeight {
                        // The EMIT boundary widens explicitly. `as_raw` is a
                        // `u16` and the codec field is the wire's full zint, so
                        // wz can never write a weight a conforming peer would
                        // truncate to a different edge — the emit-side hole
                        // `OamOwned.id` still has (R311y879 carry 3).
                        weight: u64::from(weight.as_raw()),
                    });
                    has_weight = has_weight || weight.is_set();
                } else {
                    // a link to an unknown node is an internal inconsistency: the
                    // graph holds an edge to a vertex it cannot index. Skip it
                    // rather than emit an unresolvable psid; zenoh error!s the
                    // same (`network.rs:317`).
                    wz_session_core::diag_error!(
                        "building linkstate: link dest {dest_zid:?} is not in the graph"
                    );
                }
            }
        }
        // locators: the node's dial addresses, whenever zenoh's per-source
        // `propagate_locators` gate admits the node (self or a direct
        // neighbour, or every node under multihop) and the node has some, on
        // EVERY form. R2897: the pin overwrites whatever the caller asked for
        // with that gate on each send
        // (`zenoh/src/net/protocol/network.rs` @ `idx.1.locators = self.propagate_locators(idx.0, transport);`),
        // so a links-only update or a zid-only introduction carries them too;
        // wz used to carry them on the full form only. Self reads the live
        // `runtime.get_locators()` upstream; wz stores self's locators on the
        // self node, so both read `node.locators` here. The per-TARGET half of
        // the gate (`gossip_target`) is the driver's fan-out.
        let locators = self
            .propagate_locators(idx)
            .then(|| node.locators.as_deref().and_then(locators_to_wire))
            .flatten();
        // options: P (zid) set iff the variant carries the zid (the codec gates
        // the zid field on P; a zid-omitting entry relies on the receiver's
        // existing psid->zid mapping). W (if whatami known) | L (if locators are
        // carried) | H (if a non-default weight was emitted) apply on top.
        let mut options = if want_zid { OPT_P } else { 0 };
        if node.whatami.is_some() {
            options |= OPT_W;
        }
        if locators.is_some() {
            options |= OPT_L;
        }
        if has_weight {
            options |= OPT_H;
        }
        // R2878 — G on every entry whose node is a gateway, relayed ones
        // included, on every form (`zenoh/src/net/protocol/network.rs`
        // @ `is_gateway: self.graph[idx].is_gateway,`).
        if node.is_gateway {
            options |= OPT_G;
        }
        Ok(LinkstateOwned {
            options,
            psid: local_psid(idx),
            sn: node.sn,
            zid_len: want_zid.then_some(node.zid.len() as u64).into(),
            // every graph zid is <= ZENOHID_MAX_SIZE by construction (the
            // ingest drops an oversized wire zid; the handshake supplies a
            // valid self/neighbour zid), so this never exceeds capacity.
            zid: want_zid
                .then(|| {
                    Bounded::from_slice(node.zid.as_slice())
                        .expect("graph zid is <= ZENOHID_MAX_SIZE")
                })
                .into(),
            // the wire carries the raw API-form role byte; the node holds the
            // typed role, so project it back to the byte here at the codec edge.
            whatami: node.whatami.map(WhatAmI::to_api).into(),
            num_locators: locators.as_ref().map(|l| l.len() as u64).into(),
            locators: locators.into(),
            links_len: links.len() as u64,
            // H, and with it the weights block, rides only when a weight is set;
            // the encode derives the flag from the arm.
            options_h: if has_weight {
                LinkstateOptionsH::H {
                    links_weights: Aligned::new(within_bound(links)?, within_bound(weights)?)
                        .expect("one weight is pushed per link"),
                }
            } else {
                LinkstateOptionsH::NotH {
                    links: within_bound(links)?,
                }
            },
        })
    }

    /// Whether node `idx`'s dial locators may ride a FULL link-state entry this
    /// peer floods — zenoh's own self-or-neighbour test
    /// (`zenoh/src/net/protocol/gossip.rs` @ `fn make_link_state`).
    /// True for self (this peer advertises its own listen addresses) and for a
    /// DIRECT neighbour (a node self holds a link to); a distant multihop node's
    /// locators are withheld, so reachability data travels one hop — a receiver
    /// learns a far node's locators from that node's OWN neighbour, not relayed
    /// across every hop.
    ///
    /// When [`gossip_multihop`](Self::set_gossip_multihop) is set, EVERY node's
    /// locators ride (zenoh's `gossip_multihop` arm); off (the default), only
    /// self's and direct neighbours' do. zenoh's `gossip` enabled flag is
    /// implicitly true here — wz only builds a link-state when it gossips.
    fn propagate_locators(&self, idx: NodeIndex) -> bool {
        // A neighbour is a node self holds a link to, as the pin's own test reads its link table
        // (`zenoh/src/net/protocol/network.rs` @ `self.links.values().any(|link| {`), not an
        // edge of the graph: a single-hop gossip `Network` writes no edge for its own links, and
        // the peers a router holds would otherwise be withheld from each other.
        self.gossip_multihop || idx == self.idx || self.is_direct_neighbour(&self.graph[idx].zid)
    }

    /// R2893 (open-debt item 751, rule 8d) — what a NEW link is told, by mode.
    /// The pin sends every node when the graph floods links, and otherwise
    /// only the nodes that are its direct neighbours, by zid alone
    /// (`zenoh/src/net/protocol/network.rs` @ `// Send all nodes linkstate on new link`):
    /// a single-hop gossip `Network` has no links to give and does not relay
    /// one neighbour's existence past the next, and self is not among them.
    ///
    /// R2894b (rule 8e) — a peer's single-hop `Gossip` sends every node, zid
    /// and locators, and self's links only when `new_link` leads to a gateway,
    /// which needs them to de-duplicate across several gateways and is the
    /// only receiver that reads them
    /// (`zenoh/src/net/protocol/gossip.rs` @ `links: remote_bound.is_south(),`);
    /// its links are self's alone (`zenoh/src/net/protocol/gossip.rs` @ `let links = if details.links && idx == self.idx {`).
    ///
    /// Locators ride every form where the per-node gate admits them (see
    /// `Details::fields`). ⛔ R2897 CORRECTS R2893, which wrote here that the
    /// pin's bootstrap "carries none" and registered that as a divergence: the
    /// pin's own send overwrites the bootstrap's locator choice with the gate,
    /// so it carries them exactly as wz's full list does.
    ///
    /// Without `own_links` a peer's `Gossip` leaves self's links out: a new gateway is linked that
    /// `new_link` is not to be told of yet.
    pub fn build_new_link_bootstrap(
        &self,
        new_link: LinkId,
        own_links: bool,
    ) -> Result<LinkstateListOwned, CodecError> {
        if self.object == NetObject::Gossip && !own_links {
            let others = if self.is_single_hop_gossip() {
                Details::ZidOnly
            } else {
                Details::Full
            };
            return into_list(self.graph.node_indices().map(|idx| {
                let own = idx == self.idx;
                self.make_link_state(idx, if own { Details::ZidOnly } else { others })
            }));
        }
        if self.is_single_hop_gossip() {
            let to_gateway = self
                .links
                .get(&new_link)
                .is_some_and(|l| l.remote_is_gateway);
            return into_list(self.graph.node_indices().map(|idx| {
                let details = if idx == self.idx && to_gateway {
                    Details::Full
                } else {
                    Details::ZidOnly
                };
                self.make_link_state(idx, details)
            }));
        }
        if !self.is_single_hop_network() {
            return self.build_linkstate_list();
        }
        into_list(
            self.graph
                .node_indices()
                .filter(|&idx| self.is_direct_neighbour(&self.graph[idx].zid))
                .map(|idx| self.make_link_state(idx, Details::ZidOnly)),
        )
    }

    /// Build the `LinkStateList` advertising THIS peer's full known topology,
    /// for flooding to neighbours (the TX counterpart of
    /// [`ingest_linkstate_list`](Self::ingest_linkstate_list)). Every graph
    /// node, full state. Mirrors zenoh `make_msg` over all nodes
    /// (`network.rs:350-365`).
    pub fn build_linkstate_list(&self) -> Result<LinkstateListOwned, CodecError> {
        into_list(
            self.graph
                .node_indices()
                .map(|idx| self.make_link_state(idx, Details::Full)),
        )
    }

    /// Build the re-flood payload `propagate_link_states` (c3d-2) sends onward
    /// when an ingest changed a subset of the graph: `new` nodes carry FULL
    /// state (zid + links, so a receiver can map a psid it has not seen) and
    /// `updated` nodes carry LINKS-ONLY state (the D4 `Details` split — the
    /// receiver already mapped them when they were new, so the zid is omitted).
    /// New nodes are listed first so, within the single list, a links-only
    /// entry that happens to reference a brand-new node still resolves. Unknown
    /// zids are skipped. Mirrors zenoh `make_msg` over the `propagate_link_states`
    /// per-link `out` list (`network.rs:645-678`: new = `Details{zid:true}`,
    /// updated = `Details{zid:false}`).
    pub fn build_linkstate_split(
        &self,
        new: &[Zid],
        updated: &[Zid],
    ) -> Result<LinkstateListOwned, CodecError> {
        into_list(
            new.iter()
                .filter_map(|zid| self.get_idx(zid))
                .map(|idx| self.make_link_state(idx, Details::Full))
                .chain(
                    updated
                        .iter()
                        .filter_map(|zid| self.get_idx(zid))
                        .map(|idx| self.make_link_state(idx, Details::LinksOnly)),
                ),
        )
    }

    /// Build the 1-entry `[self LINKS-ONLY]` delta — self's own node entry with
    /// its links but no zid. This is what zenoh `remove_link` floods to all links
    /// on a link loss (`network.rs:952-962`), and what `add_link` sends existing
    /// links when the new neighbour was already known. Named once here so both
    /// driver flood paths share one construction (the self-links-only delta is one
    /// concept). Equivalent to `build_linkstate_split(&[], &[self_zid])` without
    /// the zid round-trip.
    pub fn build_self_links_delta(&self) -> Result<LinkstateListOwned, CodecError> {
        into_list([self.make_link_state(self.idx, Details::LinksOnly)])
    }

    /// Build the minimal delta zenoh `add_link` sends to its EXISTING links when
    /// self gains a NEW neighbour (`network.rs:873-890`): a 2-entry list —
    /// `[neighbour ZID-ONLY, self LINKS-ONLY]`. The neighbour entry carries only
    /// its zid (no links — the existing peers do not need a freshly-linked
    /// neighbour's links; the neighbour floods its own full state) so that self's
    /// links-only entry, which references the neighbour by psid, resolves against
    /// the just-registered mapping. The neighbour is listed FIRST so the mapping
    /// is registered before self's entry is resolved within the one list (the
    /// two-pass ingest tolerates either order, but this matches zenoh). If the
    /// neighbour is not in the graph the delta degrades to self's links-only
    /// entry alone.
    pub fn build_link_added_delta(
        &self,
        neighbour: &Zid,
    ) -> Result<LinkstateListOwned, CodecError> {
        let mut entries = Vec::with_capacity(2);
        if let Some(n_idx) = self.get_idx(neighbour) {
            entries.push(self.make_link_state(n_idx, Details::ZidOnly));
        }
        entries.push(self.make_link_state(self.idx, Details::LinksOnly));
        into_list(entries)
    }

    /// [`Self::build_link_added_delta`] without self's links, for a link that is not to be told them
    /// yet.
    pub fn build_neighbour_delta(&self, neighbour: &Zid) -> Result<LinkstateListOwned, CodecError> {
        into_list(
            self.get_idx(neighbour)
                .map(|idx| self.make_link_state(idx, Details::ZidOnly)),
        )
    }

    /// R2893 (open-debt item 751, rule 8d) — what self's EXISTING links are
    /// told when self gains a link to `neighbour`, by mode, or `None` when the
    /// pin sends them nothing: its whole existing-links send sits under
    /// `if self.full_linkstate || self.gossip_multihop {`
    /// (`zenoh/src/net/protocol/network.rs` @ `// Send updated self linkstate on all existing links except new one`),
    /// so a single-hop gossip `Network`, which wrote no self link, has no
    /// change to tell. Otherwise the 2-entry form for a neighbour new to the
    /// graph and self's links alone for a parallel link; a peer's `Gossip`
    /// graph keeps the 2-entry form in every gossip case (R311y431: a gossip
    /// receiver has no other way to learn self's psid for the neighbour). The
    /// forwarders ask this rather than deciding the shape themselves, because
    /// the mode is this graph's.
    pub fn build_link_added_delta_for_existing(
        &self,
        neighbour: &Zid,
        neighbour_was_new: bool,
    ) -> Result<Option<LinkstateListOwned>, CodecError> {
        if self.is_single_hop_network() {
            return Ok(None);
        }
        let gossip_introduces =
            self.object == NetObject::Gossip && !*self.full_linkstate && !self.gossip_multihop;
        let delta = if neighbour_was_new || gossip_introduces {
            self.build_link_added_delta(neighbour)
        } else {
            self.build_self_links_delta()
        };
        delta.map(Some)
    }

    /// R2893 — what the surviving links are told when self LOSES a link, or
    /// `None` in a single-hop gossip `Network`, where the pin removes the node
    /// and sends nothing (`zenoh/src/net/protocol/network.rs` @ `pub(crate) fn remove_link`).
    pub fn build_link_removed_delta(&self) -> Result<Option<LinkstateListOwned>, CodecError> {
        (!self.is_single_hop_network())
            .then(|| self.build_self_links_delta())
            .transpose()
    }

    /// R2893 — the re-flood an ingest's `changes` owe the face whose neighbour
    /// is `target`, or `None` when that face is owed nothing. ONE decision for
    /// both forwarders: the peer forwarder held it alone, and the router's
    /// per-region copy had drifted from it, still withholding the whole list
    /// from the source face that R311y431 found must receive the `new` half.
    ///
    /// - gossip (`full_linkstate` off): one zid+locators entry per changed node
    ///   [`gossip_reflood_admits`](Self::gossip_reflood_admits) passes, never
    ///   the target's own; the source is not otherwise excluded
    ///   (`zenoh/src/net/protocol/network.rs` @ `|link| link.zid != ls.zid,`).
    /// - linkstate: `new` in full and `updated` links-only, minus the target's
    ///   own entry, and `updated` withheld from the source face
    ///   (`zenoh/src/net/protocol/network.rs` @ `fn propagate_link_states`).
    pub fn build_reflood_for(
        &self,
        changes: &Changes,
        target: Option<Zid>,
        target_is_source: bool,
    ) -> Result<Option<LinkstateListOwned>, CodecError> {
        let not_target = |z: &&Zid| target != Some(**z);
        // A multihop net floods links as a link-state one does: the pin reads both flags in the
        // one test (`zenoh/src/net/protocol/network.rs` @ `if self.full_linkstate || self.gossip_multihop {`).
        if !*self.full_linkstate && !self.gossip_multihop {
            let nodes: Vec<Zid> = changes
                .new
                .iter()
                .chain(changes.updated.iter())
                .filter(not_target)
                .filter(|z| self.gossip_reflood_admits(z))
                .cloned()
                .collect();
            return (!nodes.is_empty())
                .then(|| self.build_linkstate_gossip(&nodes))
                .transpose();
        }
        let new: Vec<Zid> = changes.new.iter().filter(not_target).cloned().collect();
        let updated: Vec<Zid> = if target_is_source {
            Vec::new()
        } else {
            changes.updated.iter().filter(not_target).cloned().collect()
        };
        (!(new.is_empty() && updated.is_empty()))
            .then(|| self.build_linkstate_split(&new, &updated))
            .transpose()
    }

    /// Resolve a received list from psid-space to zid-space against the
    /// source link's mappings (registering newly-advertised psid->zid
    /// pairs), dropping entries whose node/whatami cannot be resolved.
    /// Mirrors zenoh `convert_to_local_link_states` (`network.rs:457`); the
    /// `set_local_psid_mapping` step (a forwarding-table concern) lands
    /// with the forwarding atom, so this needs only the source link.
    fn convert_to_local_link_states(
        &mut self,
        src_link_id: LinkId,
        list: LinkstateListOwned,
    ) -> Vec<LocalLinkState> {
        // A list from an unknown link is dropped (zenoh logs + returns
        // empty, `network.rs:469-476`).
        if !self.links.contains_key(&src_link_id) {
            wz_session_core::diag_error!("linkstate list received on unknown link {src_link_id}");
            return Vec::new();
        }

        // Pass 1 — register EVERY entry's psid->zid mapping before resolving
        // any link. zenoh is two-pass (`network.rs:479-517` register, then
        // `:519-556` resolve) precisely so a link referencing a node whose
        // entry appears LATER in the same list still resolves. A single-pass
        // resolve would drop such a link (e.g. self's own flood, where self's
        // entry lists links to neighbours whose entries follow it).
        let resolved: Vec<ResolvedEntry> = {
            let src_link = self
                .links
                .get_mut(&src_link_id)
                .expect("link present (checked above)");
            let mut resolved = Vec::with_capacity(list.link_states.len());
            for entry in list.link_states.into_inner() {
                // The G bit, read before any field moves out of `entry`.
                let is_gateway = entry.g();
                // The entry's own zid: present (register the psid->zid
                // mapping) or referenced by a previously-learned psid.
                let zid = match entry.zid.into_option() {
                    Some(bytes) => {
                        // host-validation obligation (like whatami below): zenoh
                        // rejects a non-conformant zid at decode (its
                        // `ZenohIdProto::try_from` enforces 1..=16 significant
                        // bytes); the wz codec carries the raw bytes, so the
                        // validating `Zid::try_from` drops an oversized OR an
                        // empty / all-zero one here, before it reaches the graph
                        // (the length-only guard this replaced admitted an empty
                        // zid as a len-0 identity).
                        let zid = match Zid::try_from(bytes.as_slice()) {
                            Ok(zid) => zid,
                            Err(e) => {
                                wz_session_core::diag_warn!(
                                    "dropping linkstate entry (psid {}): {e}",
                                    entry.psid
                                );
                                continue;
                            }
                        };
                        src_link.set_zid_mapping(entry.psid, zid);
                        zid
                    }
                    None => match src_link.get_zid(entry.psid) {
                        Some(zid) => *zid,
                        None => {
                            // unknown psid mapping -> drop entry (the node
                            // silently vanishes); zenoh error!s the same
                            // (`network.rs:507`).
                            wz_session_core::diag_error!(
                                "linkstate entry on link {src_link_id} has an unresolvable \
                                 node psid {} (no zid mapping)",
                                entry.psid
                            );
                            continue;
                        }
                    },
                };
                // whatami: absent defaults to Router; an out-of-set byte is
                // dropped (the c2 host-validation obligation — zenoh rejects it
                // at decode, the wz codec carries the raw byte and the typed
                // `WhatAmI::try_from` is the single validator).
                let whatami = match entry.whatami.into_option() {
                    None => WhatAmI::Router,
                    Some(w) => match WhatAmI::try_from(w) {
                        Ok(role) => role,
                        Err(()) => {
                            wz_session_core::diag_warn!(
                                "dropping linkstate entry on link {src_link_id}: invalid whatami {w}"
                            );
                            continue;
                        }
                    },
                };
                let (links, weights) = match entry.options_h {
                    LinkstateOptionsH::H { links_weights } => {
                        let (links, weights) = links_weights.into_parts();
                        (
                            links.into_inner().into_vec(),
                            Some(weights.into_inner().into_vec()),
                        )
                    }
                    LinkstateOptionsH::NotH { links } => (links.into_inner().into_vec(), None),
                };
                resolved.push(ResolvedEntry {
                    zid,
                    whatami,
                    is_gateway,
                    sn: entry.sn,
                    links,
                    weights,
                    // a `None`/empty `L` field projects to `None`, which the
                    // apply step reads as "keep the node's existing locators".
                    locators: locators_from_wire(
                        entry
                            .locators
                            .into_option()
                            .map(|list| list.into_inner().into_vec()),
                    ),
                });
            }
            resolved
        };

        // Pass 2 — every mapping is now registered; resolve each entry's link
        // psids to zids, attaching the advertised weight (or the default when
        // no weights block). zenoh `network.rs:519-556`.
        let src_link = self
            .links
            .get(&src_link_id)
            .expect("link present (checked above)");
        resolved
            .into_iter()
            .map(
                |ResolvedEntry {
                     zid,
                     whatami,
                     sn,
                     links: entry_links,
                     weights,
                     locators,
                     is_gateway,
                 }| {
                    let mut links = HashMap::with_capacity(entry_links.len());
                    for (i, link) in entry_links.iter().enumerate() {
                        if let Some(dst) = src_link.get_zid(link.psid) {
                            let weight = weights
                                .as_ref()
                                .and_then(|ws| ws.get(i))
                                .map(|w| {
                                    LinkEdgeWeight::from_raw(
                                        wz_codecs::wire_const::linkstate_weight_from_wire(w.weight),
                                    )
                                })
                                .unwrap_or_default();
                            links.insert(*dst, weight);
                        } else {
                            // unknown link psid -> drop that edge; zenoh error!s
                            // the same (`network.rs:538`).
                            wz_session_core::diag_error!(
                                "linkstate entry on link {src_link_id} references an \
                                 unresolvable link psid {}",
                                link.psid
                            );
                        }
                    }
                    LocalLinkState {
                        sn,
                        zid,
                        whatami,
                        links,
                        locators,
                        is_gateway,
                    }
                },
            )
            .collect()
    }

    /// Apply zid-resolved link-states to the graph under the sn-staleness
    /// gate, rebuild the changed nodes' edges, then GC any node the update
    /// detached from the mesh. A new node is added; an existing node is
    /// updated only if the advertised sn is strictly newer (a stale or
    /// duplicate advertisement is ignored). Mirrors the `full_linkstate`
    /// `link_states` node-update + edge-rebuild + trailing
    /// `remove_detached_nodes` (`network.rs:728-808`) minus only the
    /// `propagate_link_states` receive-side re-flood (a tracked deferral —
    /// see the module doc). Returns the changed and the pruned nodes' zids:
    /// a node the prune removed is dropped from `updated` (zenoh
    /// `network.rs:787-788` `new_nodes.retain` / `updated_nodes.retain`).
    fn process_linkstates(&mut self, states: Vec<LocalLinkState>) -> Changes {
        // zenoh `link_states` (`network.rs:699-700`) dispatches on the same flag
        // before doing anything else: the GOSSIP mode has a different ingest, not
        // a narrowed one.
        if !*self.full_linkstate && !self.gossip_multihop {
            return self.process_linkstates_peer_to_peer(states);
        }
        let mut changes = Changes::default();
        for ls in states {
            // `is_new` = the receiver does not yet have this node's full state,
            // so the re-flood must carry its zid: a fresh insert, or an
            // existing node whose `sn` was still 0 (a placeholder that never
            // had a real link-state). zenoh `oldsn == 0` (network.rs:717).
            let (idx, is_new) = match self.get_idx(&ls.zid) {
                None => (
                    self.insert_node(Node {
                        zid: ls.zid,
                        whatami: Some(ls.whatami),
                        // a fresh node takes whatever locators the entry carried
                        // (`None` if it was a links-only introduction — a later
                        // FULL entry for it then supplies them).
                        locators: ls.locators,
                        sn: ls.sn,
                        links: ls.links,
                        is_gateway: ls.is_gateway,
                    }),
                    true,
                ),
                Some(idx) => {
                    let node = &mut self.graph[idx];
                    // sn-staleness gate (zenoh network.rs:580): ignore a
                    // not-newer advertisement.
                    if node.sn >= ls.sn {
                        continue;
                    }
                    let was_placeholder = node.sn == 0;
                    node.sn = ls.sn;
                    node.links = ls.links;
                    // R2878 — a newer link-state restates the gateway bit, and
                    // a cleared bit clears it
                    // (`zenoh/src/net/protocol/network.rs` @ `*is_gateway = ls.is_gateway;`).
                    node.is_gateway = ls.is_gateway;
                    // A newer link-state restates the node's role, known or not
                    // (zenoh 1.10.2, `zenoh/src/net/protocol/network.rs` @
                    // `*whatami = Some(ls.whatami);`; 1.10.1's update path never
                    // touched `whatami`). That also fills the role of a node first
                    // seen as a link TARGET (a whatami-less `ensure_node`
                    // placeholder) when its own link-state arrives here. An entry
                    // that OMITS the W field reads as Router
                    // (`convert_to_local_link_states`, as upstream's
                    // `link_state.whatami.unwrap_or(WhatAmI::Router)`), so it
                    // restates an established Peer as Router, which the pin accepts.
                    // wz's autoconnect emit reads `node.whatami` back from the graph
                    // (the `Changes` it gets carry only zids), so the stored role is
                    // what the emit sees; threading the entry's role through
                    // `Changes` instead is the larger follow-up.
                    node.whatami = Some(ls.whatami);
                    // preserve-on-None: a links-only re-advertisement (no `L`
                    // field) keeps the locators learned when the node was new;
                    // only an entry that actually carries locators overwrites
                    // them. zenoh `network.rs:714-715`.
                    if ls.locators.is_some() {
                        node.locators = ls.locators;
                    }
                    (idx, was_placeholder)
                }
            };
            // A node this entry advertises but we did not yet know is introduced
            // as a placeholder and must re-flood FULL so a downstream learns it
            // (zenoh `new_nodes.push`, `network.rs:763`). Deduped — it may also
            // carry its own entry later in the list (processed as `new` then).
            for placeholder in self.rebuild_edges(idx) {
                if !changes.new.contains(&placeholder) {
                    changes.new.push(placeholder);
                }
            }
            let zid = self.graph[idx].zid;
            if is_new {
                if !changes.new.contains(&zid) {
                    changes.new.push(zid);
                }
            } else {
                changes.updated.push(zid);
            }
        }
        // Prune nodes the update made unreachable, then drop any pruned zid
        // from `new` / `updated` (a node cannot be both freshly-advertised and
        // detached in the same ingest, but the retain keeps the sets disjoint
        // by construction — zenoh `network.rs:786-788`).
        let removed = self.remove_detached_nodes();
        if !removed.is_empty() {
            changes.new.retain(|z| !removed.contains(z));
            changes.updated.retain(|z| !removed.contains(z));
        }
        changes.removed = removed;
        changes
    }

    /// The GOSSIP (`peer_to_peer`) ingest — zenoh
    /// `process_linkstates_peer_to_peer` (`network.rs:559-614`). Three things it
    /// deliberately does NOT do, and each absence is the point:
    ///
    /// - **no edge rebuild.** A gossip entry carries no links, so there is
    ///   nothing to rebuild from; a gossip mesh's graph is a set of known nodes
    ///   and where to reach them, not a topology.
    /// - **no reachability prune.** With no edges, EVERY learned node is
    ///   detached, so running [`remove_detached_nodes`](Self::remove_detached_nodes)
    ///   here would delete each node the moment the flood introduced it. That is
    ///   precisely what a wz peer in a default-configured zenoh subsystem used to
    ///   do, and why its sibling never became a dial candidate.
    /// - **no `removed` reporting.** Nothing is pruned, so `Changes::removed`
    ///   stays empty and the driver's subscription-purge pass is a no-op.
    ///
    /// What it DOES mirror exactly: the sn-staleness gate, the preserve-on-None
    /// locator rule, and the "a node whose entry carried no locators is recorded
    /// but is not a gossip/autoconnect candidate" behaviour — zenoh expresses the
    /// last one by `continue`-ing past its gossip block, wz by leaving the node's
    /// `locators` at `None` so the driver's own locator gate declines it.
    fn process_linkstates_peer_to_peer(&mut self, states: Vec<LocalLinkState>) -> Changes {
        let mut changes = Changes::default();
        for ls in states {
            match self.get_idx(&ls.zid) {
                None => {
                    if !ls.links.is_empty() {
                        self.links_sn.insert(ls.zid, ls.sn);
                    }
                    self.insert_node(Node {
                        zid: ls.zid,
                        whatami: Some(ls.whatami),
                        locators: ls.locators,
                        sn: ls.sn,
                        links: ls.links,
                        // R2878 — the gossip ingest takes the bit on INSERT only;
                        // its update arm below leaves it, as the pin's does
                        // (`zenoh/src/net/protocol/network.rs` @ `fn process_singlehop_gossip_linkstate`).
                        is_gateway: ls.is_gateway,
                    });
                    changes.new.push(ls.zid);
                }
                Some(idx) => {
                    let links_at = self.links_sn.get(&ls.zid).copied().unwrap_or(0);
                    let node = &mut self.graph[idx];
                    // sn-staleness gate (zenoh `network.rs:577-579`), with ONE exception that
                    // the pin's gate does not have: an entry of the SAME sn that carries the
                    // links no entry of that sn has set yet. What a neighbour says of another
                    // node it knows is a zid and an sn and no links (`Details { links: false }`),
                    // and it raises the sn the node's own entry is later compared with. Which of
                    // the two arrives first depends on how two handshakes interleave, and when
                    // the second-hand one wins, the node's own entry, the only one that names
                    // its links, is ignored: `gateways_of` then answers none, or the links of
                    // the sn before, and the inter-region filter reads that as a smaller set of
                    // gateways to choose among, so that more than one gateway of the region
                    // carries what only the primary should. The same sn is the same state, so
                    // taking the links it adds changes nothing a node that had them would hold,
                    // and once they are set the gate is the pin's again, which is what keeps two
                    // nodes from announcing each other forever.
                    let completes_hearsay =
                        node.sn == ls.sn && !ls.links.is_empty() && links_at < ls.sn;
                    if node.sn > ls.sn || (node.sn == ls.sn && !completes_hearsay) {
                        continue;
                    }
                    // A node the graph holds only because a face registered it
                    // (`add_link`, sn = 0) has never carried a real link-state,
                    // so its FIRST announcement is NEW — the `oldsn == 0` rule
                    // the linkstate ingest applies too. Read before the write.
                    let was_placeholder = node.sn == 0;
                    node.sn = ls.sn;
                    // R2893 — an EMPTY links list is not "no links": a gossip
                    // announcement carries none by construction, so it must not
                    // wipe what a node's own link-state said
                    // (`zenoh/src/net/protocol/network.rs` @ `if !ls.links.is_empty() {`).
                    // A `Network`'s rule; a peer's `Gossip` graph is item 751 8e.
                    if !ls.links.is_empty() || self.object == NetObject::Gossip {
                        node.links = ls.links;
                        self.links_sn.insert(ls.zid, ls.sn);
                    }
                    if node.whatami.is_none() {
                        node.whatami = Some(ls.whatami);
                    }
                    // preserve-on-None (zenoh `network.rs:588-591`).
                    if ls.locators.is_some() {
                        node.locators = ls.locators;
                    }
                    if was_placeholder {
                        changes.new.push(ls.zid);
                    } else {
                        changes.updated.push(ls.zid);
                    }
                }
            }
        }
        changes
    }

    /// Rebuild node `idx1`'s edges from its (just-updated) `links`: add or
    /// update an edge to every advertised destination that ALSO advertises
    /// `idx1` back (a mutual link), introducing a placeholder node for a
    /// not-yet-known destination, and pruning edges `idx1` no longer
    /// advertises. Mirrors zenoh's edge-rebuild loop (`network.rs:742-783`):
    /// an edge exists iff both endpoints advertise the link. Returns the zids
    /// of any placeholders it INTRODUCED — zenoh pushes a reintroduced node
    /// into `new_nodes` so it re-floods onward (`network.rs:755-764`), which
    /// `process_linkstates` mirrors via `changes.new`.
    fn rebuild_edges(&mut self, idx1: NodeIndex) -> Vec<Zid> {
        let zid1 = self.graph[idx1].zid;
        let link_zids: Vec<Zid> = self.graph[idx1].links.keys().cloned().collect();
        let mut introduced = Vec::new();

        // add / update mutual edges; introduce unknown destinations so a
        // later mutual advertisement can complete the edge.
        for dest in &link_zids {
            match self.get_idx(dest) {
                Some(idx2) => {
                    if idx2 != idx1 && self.graph[idx2].links.contains_key(&zid1) {
                        self.update_edge(idx1, idx2);
                    }
                }
                None => {
                    self.ensure_node(*dest);
                    introduced.push(*dest);
                }
            }
        }

        // prune edges to neighbours `idx1` no longer advertises.
        let mut stale = Vec::new();
        let mut walker = self.graph.neighbors_undirected(idx1).detach();
        while let Some((edge, neighbour)) = walker.next(&self.graph) {
            if !link_zids.contains(&self.graph[neighbour].zid) {
                stale.push(edge);
            }
        }
        for edge in stale {
            self.graph.remove_edge(edge);
        }
        introduced
    }

    /// Set the petgraph edge weight between two mutually-linked nodes. The
    /// weight is the stronger of the two advertised directions (or the
    /// default when neither is explicit), at the cost [`edge_cost`] gives it.
    /// Mirrors zenoh `update_edge` (`network.rs:424-455`).
    fn update_edge(&mut self, idx1: NodeIndex, idx2: NodeIndex) {
        let zid1 = self.graph[idx1].zid;
        let zid2 = self.graph[idx2].zid;

        let w1 = self.graph[idx1]
            .links
            .get(&zid2)
            .filter(|w| w.is_set())
            .map(LinkEdgeWeight::value);
        let w2 = self.graph[idx2]
            .links
            .get(&zid1)
            .filter(|w| w.is_set())
            .map(LinkEdgeWeight::value);
        let w = match (w1, w2) {
            (None, None) => LinkEdgeWeight::DEFAULT,
            (None, Some(b)) => b,
            (Some(a), None) => a,
            (Some(a), Some(b)) => a.max(b),
        };

        self.graph
            .update_edge(idx1, idx2, edge_cost(&zid1, &zid2, w));
    }

    /// Recompute the per-root spanning trees and this peer's shortest-path
    /// distances from the current graph: for every possible root, a
    /// Bellman-Ford from that root gives the shortest-path predecessors,
    /// from which this peer (`self.idx`) derives its parent / children /
    /// per-destination next hop in that root's tree. Forwarding a message
    /// along its source's tree is loop-free (a tree has no cycles) — the
    /// whole point of linkstate-peer routing. Mirrors zenoh `compute_trees`
    /// (`network.rs:1015-1113`). Call after the topology changes (add_link
    /// / ingest) and before querying the trees.
    ///
    /// Returns the per-tree `new_children` DELTA: each `(root_zid, [child_zid,
    /// ..])` names a tree root whose set of this-peer children GAINED members
    /// vs the previous trees, with only the newly-added children — zenoh's
    /// `compute_trees -> Vec<Vec<NodeIndex>>` (`network.rs:1097-1111`, children
    /// filtered to those not in `old_children`). A tree whose children did not
    /// grow contributes nothing. The subscription re-advertise
    /// (`pubsub_tree_change`) floods a sourced declaration only to a source
    /// tree's NEW children, not all of them — so a recompute that adds one child
    /// re-advertises to that child alone, not the whole subtree. The return is
    /// ignorable by callers that only need the recompute (the topology-query
    /// methods read `self.trees` directly).
    pub fn compute_trees(&mut self) -> Vec<(Zid, Vec<Zid>)> {
        let indexes: Vec<NodeIndex> = self.graph.node_indices().collect();
        let max_idx = match indexes.iter().max() {
            Some(m) => *m,
            None => return Vec::new(),
        };

        // Snapshot each tree's children BEFORE the rebuild so the post-rebuild
        // diff yields the new-children delta (zenoh captures `old_children`
        // ahead of the recompute, `network.rs:1019-1020`). A tree index absent
        // from the old set (a node that did not exist before) has every child
        // counted new — zenoh's `else { children.clone() }` arm.
        let old_children: Vec<Vec<NodeIndex>> =
            self.trees.iter().map(|t| t.children.clone()).collect();

        self.trees.clear();
        self.trees.resize_with(max_idx.index() + 1, Tree::default);

        for tree_root_idx in &indexes {
            // Every edge weight is `base * (1.0 + jitter)` with base >= 1 and
            // jitter > 0, so all weights are strictly positive and
            // Bellman-Ford cannot find a negative cycle. Assert it loudly
            // rather than silently leaving an empty tree, so a future
            // weight-model change that breaks the invariant fails fast.
            let paths = petgraph::algo::bellman_ford(&*self.graph, *tree_root_idx)
                .expect("positive edge weights guarantee no negative cycle");
            if tree_root_idx.index() == self.idx.index() {
                *self.distances = paths.distances.clone();
            }

            let tree = &mut self.trees[tree_root_idx.index()];
            tree.parent = paths.predecessors[self.idx.index()];
            for idx in &indexes {
                if paths.predecessors[idx.index()] == Some(self.idx) {
                    tree.children.push(*idx);
                }
            }
            tree.directions.resize(max_idx.index() + 1, None);
            let parent = tree.parent;

            let mut dfs = petgraph::algo::DfsSpace::new(&*self.graph);
            for destination in &indexes {
                if self.idx == *destination
                    || !petgraph::algo::has_path_connecting(
                        &*self.graph,
                        self.idx,
                        *destination,
                        Some(&mut dfs),
                    )
                {
                    continue;
                }
                // walk the predecessor chain back from `destination` until a
                // node whose predecessor is self -> that node is the first
                // hop; if none (destination is toward the root), use parent.
                let mut direction = None;
                let mut current = *destination;
                while let Some(pred) = paths.predecessors[current.index()] {
                    if pred == self.idx {
                        direction = Some(current);
                        break;
                    }
                    current = pred;
                }
                self.trees[tree_root_idx.index()].directions[destination.index()] =
                    direction.or(parent);
            }
        }

        // Per-tree new-children delta: children present now but not in the
        // pre-rebuild snapshot (zenoh `network.rs:1101-1107`). A tree that did
        // not gain a child contributes nothing, so an unchanged topology (a
        // sn-stale re-flood) yields an empty delta and re-advertises nothing.
        let mut new_children = Vec::new();
        for tree_root_idx in &indexes {
            let old = old_children.get(tree_root_idx.index());
            let delta: Vec<Zid> = self.trees[tree_root_idx.index()]
                .children
                .iter()
                .filter(|child| old.is_none_or(|o| !o.contains(child)))
                .map(|child| self.graph[*child].zid)
                .collect();
            if !delta.is_empty() {
                new_children.push((self.graph[*tree_root_idx].zid, delta));
            }
        }
        new_children
    }

    /// This peer's children in the spanning tree rooted at `source` — the
    /// neighbours to forward a message flooded along `source`'s tree to.
    /// Empty if `source` is unknown or `compute_trees` has not run for
    /// the current topology.
    pub fn tree_children_of(&self, source: &Zid) -> Vec<Zid> {
        let root = match self.get_idx(source) {
            Some(idx) => idx,
            None => return Vec::new(),
        };
        match self.trees.get(root.index()) {
            Some(tree) => tree
                .children
                .iter()
                // `node_weight` (not the panicking index op): a child pruned
                // by `remove_detached_nodes` since the last `compute_trees` —
                // possible because the recompute is COALESCED onto a later
                // tick — resolves to None and is skipped. The pruned node is
                // unreachable, so it was never a valid forward target anyway;
                // the next recompute drops it from the tree for good.
                .filter_map(|child| self.graph.node_weight(*child).map(|n| n.zid))
                .collect(),
            None => Vec::new(),
        }
    }

    /// Whether `zid` is a DIRECT neighbour: this node holds a link to it.
    fn is_direct_neighbour(&self, zid: &Zid) -> bool {
        self.links.values().any(|link| link.zid == *zid)
    }

    /// The first hop from this peer toward `dest` along `source`'s tree
    /// (the unicast next-hop), if a path exists.
    ///
    /// R2811 — in GOSSIP mode ([`full_linkstate`](Self::full_linkstate) off)
    /// there is no tree: a gossip announcement carries no links, so the graph
    /// has no edges and every tree query here used to answer "no path". That
    /// was right for nothing. Upstream's single peer HAT routes over its OWN
    /// faces rather than a graph, and only for traffic that did not arrive
    /// from its peer region (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `if ctx.subs.is_some() && self.region() != *src_region {`, and the
    /// query twin in `zenoh/src/net/routing/hat/peer/queries.rs` @
    /// `if self.region() != *src_region {`).
    /// So the answer is decided HERE, once, for every caller: from SELF, a
    /// direct neighbour is its own next hop; from any other source there is
    /// none, because a gossip peer never relays one peer's traffic to another.
    /// R2236 had patched that rule into one data-plane call site; the query
    /// plane asked this method, got the edgeless answer, and a client of a wz
    /// peer could not reach a queryable behind a stock zenohd peer.
    pub fn next_hop(&self, source: &Zid, dest: &Zid) -> Option<Zid> {
        if !*self.full_linkstate {
            return (source == self.self_zid() && self.is_direct_neighbour(dest)).then_some(*dest);
        }
        let root = self.get_idx(source)?;
        let dest_idx = self.get_idx(dest)?;
        let tree = self.trees.get(root.index())?;
        let hop = tree.directions.get(dest_idx.index()).copied().flatten()?;
        // `node_weight` is the non-panicking accessor (the `graph[hop]`
        // indexing op panics on a removed `NodeIndex`). In practice this None
        // arm is UNREACHABLE, for ONE reason: the single node-removal path
        // (`remove_detached_nodes`) always runs `scrub_trees`, whose by-value
        // clause nulls every `directions` slot whose VALUE is a freed hop. So a
        // hop freed since the last `compute_trees` leaves its `directions` slot
        // `None` and is caught at the `.flatten()?` above — it never reaches
        // this line. Note the "live `dest`, freed first-hop" state DOES exist
        // transiently: in a diamond, `dest` can survive via an alternate subtree
        // while its cached first-hop is pruned, so the slot is nulled by VALUE,
        // not because `dest` itself left the graph (an earlier comment wrongly
        // claimed a freed hop always detaches `dest`). Kept as defensive
        // belt-and-suspenders for that scrub invariant.
        Some(self.graph.node_weight(hop)?.zid)
    }

    /// The deduped set of first-hop children of this peer toward ANY of
    /// `dests` along `source`'s tree — the per-`dest` topology successor query
    /// the data-route filter (c3c-3) builds on. For each `dest`,
    /// [`next_hop`](Self::next_hop) gives the child to forward toward (zenoh's
    /// `route_successor`, i.e. `trees[source].directions[dest]`); the children
    /// are DEDUPED, so several destinations sharing one subtree yield that child
    /// once. A Push replicated to this set reaches every `dest`'s subtree
    /// exactly once instead of flooding every tree child
    /// ([`tree_children_of`](Self::tree_children_of) is the unfiltered
    /// broadcast). This is the multicast generalisation of the unicast
    /// `next_hop`.
    ///
    /// Placement: this is a pure TOPOLOGY query — it knows nothing of
    /// subscriptions (the caller passes the interested-peer set). zenoh's
    /// data-route ASSEMBLY `insert_faces_for_subs` (the HAT, `pubsub.rs:909-944`)
    /// is mirrored by the forwarder's `forward_push`, which supplies the
    /// interested set and resolves children to faces; the per-`sub`
    /// `directions[sub]` lookup it performs is exactly this method's body.
    ///
    /// A `dest` unknown or unreachable in `source`'s tree contributes nothing.
    /// A `dest` UPSTREAM of self toward the source (including `dest == source`)
    /// resolves to self's PARENT direction — zenoh's
    /// `directions[dest] = direction.or(parent)` — so it DOES appear in the
    /// output (it is not dropped here); the caller's inbound-face exclusion
    /// (`forward_push`) is what suppresses actually sending upstream. Output
    /// order is first-seen-deterministic over `dests`.
    pub fn directions_toward(&self, source: &Zid, dests: &[Zid]) -> Vec<Zid> {
        let mut out: Vec<Zid> = Vec::new();
        for dest in dests {
            if let Some(hop) = self.next_hop(source, dest) {
                if !out.contains(&hop) {
                    out.push(hop);
                }
            }
        }
        out
    }

    /// Shortest-path distance from this peer to `dest`, if reachable
    /// (`None` for an unreachable node — Bellman-Ford infinity).
    ///
    /// R2811 — in GOSSIP mode a direct neighbour is one hop away and nothing
    /// else is reachable, for the reason [`next_hop`](Self::next_hop) gives.
    /// Every candidate a gossip peer can route to is therefore at the same
    /// distance, which is upstream's shape too: its peer HAT ranks peer
    /// queryables by their DECLARED distance, never by a graph.
    pub fn distance_to(&self, dest: &Zid) -> Option<f64> {
        if !*self.full_linkstate {
            return if dest == self.self_zid() {
                Some(0.0)
            } else {
                self.is_direct_neighbour(dest).then_some(1.0)
            };
        }
        let dest_idx = self.get_idx(dest)?;
        self.distances
            .get(dest_idx.index())
            .copied()
            .filter(|d| d.is_finite())
    }

    /// Render the topology graph as GraphViz DOT — the wz mirror of zenoh
    /// `Network::dot()` (`network.rs:246-248`,
    /// `format!("{:?}", petgraph::dot::Dot::new(&self.graph))`), the body the
    /// router adminspace `@/<zid>/<whatami>/linkstate/{routers,peers}` GET
    /// replies with (§5.23).
    ///
    /// The zid label is INJECTED (`fmt`), not self-rendered, for two reasons.
    /// (1) zenoh's `Node` has a CUSTOM `Debug` that prints only the zid
    /// (`network.rs:64-68`), so a zenoh DOT node label is the bare zid; wz's
    /// [`Node`] derives `Debug` (the whole struct, incl. a `HashMap` whose order
    /// is non-deterministic), which would neither match zenoh nor render
    /// stably. (2) the faithful recipe for zenoh's LE-`u128` form is
    /// `zid_to_zenoh_hex`, a wz-session-core SSOT this crate sits BELOW, so the
    /// adminspace host passes it in. ([`Zid`]'s `Display` renders the same form
    /// since R2956, by its own copy of the recipe; the injection keeps the SSOT
    /// the one that answers.) The GRAMMAR reuses petgraph's `Dot::new`
    /// (on a relabeled throwaway graph), so undirected `graph {`, `--` edges,
    /// and edge `label` = the `f64` weight are faithful to zenoh's grammar. The
    /// per-run zid values differ, and the node NUMBERING can too: this compacted
    /// throwaway graph numbers `0..n` while zenoh renders its live `StableGraph`,
    /// which retains index GAPS after a node removal — immaterial, since a DOT
    /// node id is an arbitrary local handle and the zid LABEL carries identity.
    pub fn dot_with(&self, fmt: impl Fn(&Zid) -> String) -> String {
        // A node-label newtype whose `Debug` writes the (already zenoh-hex)
        // string BARE, so petgraph wraps it as `label = "<hex>"` — matching
        // zenoh's custom-`Debug` `Node` label. A plain `String` would `Debug`
        // as `"\"<hex>\""` (double-quoted), so the newtype is required.
        struct DotLabel(String);
        impl core::fmt::Debug for DotLabel {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
        // R2684 — `map` PRESERVES node and edge indices; the loop this replaced
        // re-added every node into a fresh graph and so renumbered them `0..n`.
        //
        // That renumbering was the `adminspace-router-linkstate` DOT-body
        // residual, and the reason it is not cosmetic: zenoh renders its LIVE
        // `StableGraph`, which retains index GAPS after a node is removed, and wz
        // holds the same structure (`graph: StableUnGraph<Node, f64>`) and threw
        // the property away at render time. Within ONE render a DOT node id is an
        // arbitrary local handle, which is what the old note argued; ACROSS
        // successive renders it is not, and diffing successive admin GETs is the
        // obvious way to watch a topology change. A single removal renumbered
        // every node on wz and none on zenoh.
        let relabeled = self
            .graph
            .map(|_, node| DotLabel(fmt(&node.zid)), |_, weight| *weight);
        format!("{:?}", Dot::new(&relabeled))
    }

    /// Every `(source, destination, successor)` triple in the topology — the wz
    /// mirror of zenoh `Network::route_successors()` (`network.rs:1187-1193`):
    /// the cartesian product of node pairs, each resolved through
    /// [`next_hop`](Self::next_hop) (zenoh's `successor_entry` =
    /// `trees[source].directions[destination]`). A pair with no direction
    /// (`destination` == this node, or unreachable — the `compute_trees`
    /// self-skip + reachability guard, matching zenoh `network.rs:1069`) is
    /// omitted. The body the router adminspace
    /// `@/<zid>/router/route/successor/**` GET enumerates (§5.23); the caller
    /// renders each zid through `zid_to_zenoh_hex`.
    pub fn route_successors(&self) -> Vec<(Zid, Zid, Zid)> {
        let zids: Vec<Zid> = self
            .graph
            .node_indices()
            .map(|i| self.graph[i].zid)
            .collect();
        let mut out = Vec::new();
        for &source in &zids {
            for &destination in &zids {
                if let Some(successor) = self.next_hop(&source, &destination) {
                    out.push((source, destination, successor));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zid(b: u8) -> Zid {
        Zid::from_slice(&[b, b, b, b])
    }

    /// The module doc's deferral list, adjudicated out of this very file.
    ///
    /// TWO RULES, BOTH PAID FOR.
    ///
    /// (1) Every entry names its KIND. "Deferred" on its own cannot separate a
    /// thing we decided not to build from a thing nobody has built yet, and a
    /// 2026-08-23 outside review read a decided simplification, an unactivated
    /// feature and an item that was FINISHED as three gaps of one size.
    ///
    /// (2) No entry mentions the neighbour role. That value reaches this crate
    /// only as an ARGUMENT to `add_link`, so the crate records whatever it is
    /// handed and cannot check a sentence about what a caller passes. One such
    /// sentence lived here for months -- "the driver records every peer-mesh
    /// neighbour as Peer" -- and stayed readable as a live gap long after
    /// the runtime driver began threading the handshake role at R311td. The
    /// tests that prove it does are in that driver, not in this crate, which
    /// is exactly the point: the claim was made where it could not be tested.
    ///
    /// The block is delimited as the comment is written: it opens at the
    /// deferral header and closes at the first later doc line that has content,
    /// is not a `- ` bullet, and is not a three-space continuation. Blank doc
    /// lines do not close it.
    #[test]
    fn every_deferred_entry_names_its_kind() {
        const SRC: &str = include_str!("lib.rs");
        const HEADER: &str = concat!("EXPLICITLY ", "DEFERRED");

        let mut lines = SRC.lines().skip_while(|l| !l.contains(HEADER));
        assert!(
            lines.next().is_some(),
            "the module doc no longer carries a `{HEADER}` header; this gate has lost its subject"
        );

        let mut bullets: Vec<String> = Vec::new();
        for line in lines {
            let Some(doc) = line.strip_prefix("//!") else {
                break;
            };
            if doc.trim().is_empty() {
                continue;
            }
            if let Some(rest) = doc.strip_prefix(" - ") {
                bullets.push(rest.to_string());
            } else if let Some(cont) = doc.strip_prefix("   ") {
                let last = bullets
                    .last_mut()
                    .expect("a continuation line before any bullet");
                last.push(' ');
                last.push_str(cont.trim());
            } else {
                break;
            }
        }

        // ANTI-VACUITY, both halves. An empty harvest satisfies every rule
        // below by having nothing to judge, and a harvest that stopped at each
        // entry's FIRST line would miss the `Round` citations that live on the
        // continuations -- so the joined length is checked too.
        assert!(
            !bullets.is_empty(),
            "harvested no entries: the delimiters moved and this gate now judges nothing"
        );
        let harvested: usize = bullets.iter().map(String::len).sum();
        assert!(
            harvested > 300,
            "harvested only {harvested} chars across {} entries -- continuations were not joined",
            bullets.len()
        );

        for bullet in &bullets {
            let decided = bullet.starts_with("DECIDED ");
            assert!(
                decided || bullet.starts_with("NOT STARTED "),
                "a deferral must open with DECIDED or NOT STARTED, so a decision \
                 cannot be read as unstarted work; this one opens: {bullet:.60}"
            );
            if decided {
                assert!(
                    bullet.contains("Round "),
                    "a DECIDED deferral must cite the ledger round that decided \
                     it, otherwise it is an assertion with no author: {bullet:.60}"
                );
            }
            assert!(
                !bullet.contains("whatami"),
                "this list must not describe what a CALLER hands `add_link` -- \
                 the crate cannot check such a claim, which is how the last one \
                 outlived the code by months: {bullet:.60}"
            );
        }
    }

    #[test]
    fn zid_ord_matches_zenoh_le16_ordering_and_folds_zero_extension() {
        // F2 (session-review): Zid Ord is LOAD-BEARING for the cross-impl
        // edge-jitter tie-break (update_edge orders the pair by Ord, then hashes
        // le16), so it must agree with the peer that participates in that
        // tie-break: ZENOH. `ZenohIdProto` is a transparent wrapper over
        // `uhlc::ID`, whose Ord is lexicographic over the 16-byte LE array — so
        // that array, not a `Vec<u8>` of the bytes the caller passed, is the
        // reference this pins against.
        //
        // R311y411 retired the previous `Vec<u8>` proxy. It agreed with zenoh for
        // every canonical zid but diverged on zero-extended prefixes, where it
        // ordered `[1]` BEFORE `[1, 0]` — treating them as two identities. zenoh
        // treats them as ONE (`ID::size()` counts significant LE bytes), and
        // `from_slice` now canonicalises to match; a node that got this wrong
        // could not recognise its own zid coming back off the wire (see the Zid
        // type doc for the failure it caused).
        let cases: &[&[u8]] = &[
            &[1],
            &[1, 0],
            &[1, 5],
            &[2],
            &[1, 9],
            &[1, 9, 3],
            &[0xff; 15],
            &[0xff; 16],
        ];
        for a in cases {
            for b in cases {
                assert_eq!(
                    Zid::from_slice(a).cmp(&Zid::from_slice(b)),
                    Zid::from_slice(a).le16().cmp(&Zid::from_slice(b).le16()),
                    "Zid Ord must match zenoh's 16-byte LE ordering for {a:?} vs {b:?}"
                );
            }
        }
        // A zero-extended prefix is the SAME identity, not an adjacent one.
        assert_eq!(Zid::from_slice(&[1]), Zid::from_slice(&[1, 0]));
        assert!(Zid::from_slice(&[1, 0]) < Zid::from_slice(&[1, 5]));
        assert!(Zid::from_slice(&[1, 9]) < Zid::from_slice(&[1, 9, 3]));
    }

    #[test]
    fn zid_eq_hash_truncation_and_from_are_canonical() {
        use std::collections::HashSet;
        // Eq + Hash consistency — Zid is a HashMap/HashSet key (idx_by_zid,
        // Link mappings, the subs table), so equal trimmed bytes must hash +
        // compare equal regardless of how they were built.
        assert_eq!(Zid::from_slice(&[1, 2, 3]), Zid::from_slice(&[1, 2, 3]));
        let mut set = HashSet::new();
        assert!(set.insert(Zid::from_slice(&[1, 2, 3])));
        assert!(
            !set.insert(Zid::from_slice(&[1, 2, 3])),
            "an equal zid dedups in a HashSet (Eq/Hash agree)"
        );
        assert!(
            set.insert(Zid::from_slice(&[1, 2, 4])),
            "a distinct zid is a new member"
        );
        // a >16-byte slice truncates to the 16-byte canonical form.
        let big = Zid::from_slice(&[0xAB; 17]);
        assert_eq!(big.len(), 16);
        assert_eq!(big.as_slice(), &[0xAB; 16]);
        // The validating TryFrom (the session(Vec<u8>) / wire -> routing
        // boundary) agrees with from_slice for a canonical zid; its rejects are
        // covered in zid_try_from_rejects_empty_and_oversized.
        assert_eq!(
            Zid::try_from(&[1, 2][..]).unwrap(),
            Zid::from_slice(&[1, 2])
        );
        assert_eq!(Zid::try_from(vec![1, 2]).unwrap(), Zid::from_slice(&[1, 2]));
    }

    #[test]
    fn zid_try_from_rejects_empty_and_oversized() {
        // The UNTRUSTED wire path: TryFrom enforces the zenoh ZenohIdProto size
        // contract (1..=16 significant bytes), unlike the trusted infallible
        // from_slice which admits / truncates.
        assert_eq!(Zid::try_from(&[][..]), Err(ZidError::Empty), "empty slice");
        assert_eq!(
            Zid::try_from(&[0u8, 0, 0][..]),
            Err(ZidError::Empty),
            "an all-zero buffer has size 0 (a zid is NonZero in zenoh)"
        );
        assert_eq!(
            Zid::try_from(&[0xAB; 17][..]),
            Err(ZidError::Oversized(17)),
            "17 bytes is over the 16 max"
        );
        // oversized is checked first, so a >16 all-zero slice reports Oversized
        // (matches zenoh's size-checked-first order).
        assert_eq!(Zid::try_from(&[0u8; 20][..]), Err(ZidError::Oversized(20)));
        // a conformant 1- and 16-byte zid round-trips through as_slice.
        assert_eq!(Zid::try_from(&[1][..]).unwrap().as_slice(), &[1]);
        assert_eq!(
            Zid::try_from(&[7u8; 16][..]).unwrap().as_slice(),
            &[7u8; 16]
        );
        // the Vec form delegates to the slice form.
        assert_eq!(
            Zid::try_from(vec![1u8, 2]).unwrap(),
            Zid::from_slice(&[1, 2])
        );
        assert!(Zid::try_from(Vec::<u8>::new()).is_err());
    }

    #[test]
    fn zid_display_is_zenohs_rendering() {
        // Display (and Debug, which wraps it) render zenoh's
        // `ZenohIdProto::Display` (R2956; per-byte hex in WIRE order before it):
        // the LE bytes read as a `u128`, so the order is reversed and ONE
        // leading zero is stripped.
        let z = Zid::from_slice(&[0x1a, 0x2b, 0x0c]);
        assert_eq!(z.to_string(), "c2b1a");
        assert_eq!(format!("{z:?}"), "Zid(c2b1a)");
        // A zero byte INSIDE the identity is kept: it is a digit of the u128.
        let inner0 = Zid::from_slice(&[0x01, 0x00, 0x02]);
        assert_eq!(inner0.to_string(), "20001");
        // A TRAILING zero is not part of the identity at all (R311y411
        // canonicalisation), so `[0x01, 0x00]` IS `[0x01]`, which is `1`.
        assert_eq!(Zid::from_slice(&[0x01, 0x00]).to_string(), "1");
    }

    #[test]
    fn zid_as_ref_is_the_trimmed_bytes() {
        let z = Zid::from_slice(&[9, 8, 7]);
        let r: &[u8] = z.as_ref();
        assert_eq!(r, z.as_slice());
        assert_eq!(r, &[9, 8, 7]);
    }

    #[test]
    fn link_edge_weight_default_and_explicit() {
        assert_eq!(LinkEdgeWeight::default().value(), 100);
        assert!(!LinkEdgeWeight::default().is_set());
        assert_eq!(
            LinkEdgeWeight::from_raw(0).value(),
            100,
            "0 => unset => default"
        );
        assert!(!LinkEdgeWeight::from_raw(0).is_set());
        assert_eq!(LinkEdgeWeight::from_raw(250).value(), 250);
        assert!(LinkEdgeWeight::from_raw(250).is_set());
    }

    #[test]
    fn new_seeds_self_node() {
        let net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        assert_eq!(net.node_count(), 1);
        assert_eq!(net.self_zid(), &zid(0x01));
        assert_eq!(net.get_idx(&zid(0x01)), Some(net.self_idx()));
        let self_node = net.get_node(&zid(0x01)).unwrap();
        assert_eq!(self_node.whatami, Some(WhatAmI::Peer));
        assert_eq!(self_node.sn, 1, "self sn starts at 1 (zenoh parity)");
    }

    #[test]
    fn ensure_node_is_idempotent_upsert() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let a = net.ensure_node(zid(0x07));
        assert_eq!(net.node_count(), 2);
        let again = net.ensure_node(zid(0x07));
        assert_eq!(a, again, "same zid => same node index");
        assert_eq!(net.node_count(), 2, "no duplicate node");
        // a freshly inserted (not-yet-advertised) node has sn 0.
        assert_eq!(net.get_node(&zid(0x07)).unwrap().sn, 0);
        assert!(net.get_idx(&zid(0x09)).is_none());
    }

    #[test]
    fn link_psid_to_zid_mapping() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let id = net.add_link(zid(0x07), WhatAmI::Peer);
        assert_eq!(net.get_link(id).unwrap().zid, zid(0x07));

        let link = net.get_link_mut(id).unwrap();
        link.set_zid_mapping(5, zid(0xAB));
        assert_eq!(net.get_link(id).unwrap().get_zid(5), Some(&zid(0xAB)));
        assert_eq!(net.get_link(id).unwrap().get_zid(6), None);
    }

    #[test]
    fn add_and_remove_link() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let a = net.add_link(zid(0x07), WhatAmI::Peer);
        let b = net.add_link(zid(0x08), WhatAmI::Peer);
        assert_ne!(a, b, "distinct link ids");
        assert!(net.get_link(a).is_some());
        // A is a leaf neighbour (no other advertiser), so dropping its link
        // detaches it: remove_link prunes the node and returns its zid.
        let removed = net.remove_link(a);
        assert_eq!(
            removed,
            vec![zid(0x07)],
            "dropping the only link to A detaches and prunes it"
        );
        assert!(net.get_link(a).is_none());
        assert!(net.get_link(b).is_some(), "removing one link leaves others");
        assert!(
            net.get_idx(&zid(0x07)).is_none(),
            "the pruned node left the graph and the idx_by_zid index"
        );
        assert!(net.get_idx(&zid(0x08)).is_some(), "B remains a graph node");
    }

    /// The next entry is numbered after what another speaker told, and a number that is no news
    /// moves no route. Turned red by a graph written for a number it holds, or by one set back.
    #[test]
    fn a_number_that_is_no_news_moves_no_route() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        net.number_after(5);
        assert_eq!(net.graph[net.idx].sn, 5);
        let before = net.route_version();
        net.number_after(5);
        net.number_after(3);
        assert_eq!(net.route_version(), before);
        assert_eq!(net.graph[net.idx].sn, 5, "nor is it set back");
    }

    /// R2908 — `route_version` moves on every change a route reads and on no
    /// read. Each step names the input it changes, so a field that stops
    /// being counted reds the step that changes it.
    #[test]
    fn route_version_moves_on_each_route_input_and_not_on_a_read() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let mut last = net.route_version();
        let mut moved = |net: &LinkstateNetwork, what: &str| {
            let now = net.route_version();
            assert_ne!(now, last, "{what} must move route_version");
            last = now;
        };
        let a = net.add_link(zid(0x07), WhatAmI::Peer);
        moved(&net, "a new link");
        net.compute_trees();
        moved(&net, "a tree recompute");
        net.set_full_linkstate(false);
        moved(&net, "the peer mode");
        net.remove_link(a);
        moved(&net, "a removed link");

        let before = net.route_version();
        let _ = net.directions_toward(&zid(0x01), &[zid(0x07), zid(0x08)]);
        let _ = net.next_hop(&zid(0x01), &zid(0x08));
        let _ = net.distance_to(&zid(0x08));
        let _ = net.node_count();
        let _ = net.local_psid_of(&zid(0x01));
        assert_eq!(net.route_version(), before, "a read must not move it");
    }

    // ── c2b ingest ──────────────────────────────────────────────────

    use sce_forge_runtime::codec::SceCursor;
    use wz_codecs::lent::LinkstateList;
    use wz_codecs::linkstate_link::LinkstateLink;

    /// `wire` read back as a peer reads a link-state list: into the heap
    /// profile, as `try_parse_linkstate_oam` decodes it. A node's storing
    /// profile reserves 64 entries of 64 links inline, so reading through it
    /// and then owning the result moves that whole bound through every frame
    /// on the way, however few entries the wire held.
    fn read_back(wire: &[u8]) -> LinkstateListOwned {
        LinkstateListOwned::decode(&mut SceCursor::new(wire)).expect("decode the link-state list")
    }

    /// What a node's storing decode answers for `wire`, read into a list that
    /// lives on the heap: the decode fills the list where it lives, so its
    /// 64-entry bound is not held by a frame of the decode or of its caller.
    fn stored_decode(wire: &[u8]) -> Result<(), CodecError> {
        let mut stored = Box::<LinkstateList<'_>>::default();
        LinkstateList::decode_into(&mut SceCursor::new(wire), &mut stored)
    }

    /// Build a LinkState entry. The ingest reads the typed `Option` fields,
    /// not their flag bits, so `options` is left 0; the one bit it reads is G,
    /// which gates no field (see [`gateway`]).
    fn entry(
        psid: u64,
        sn: u64,
        zid: Option<&Zid>,
        whatami: Option<u8>,
        links: &[u64],
    ) -> LinkstateOwned {
        LinkstateOwned {
            options: 0,
            psid,
            sn,
            zid_len: zid.map(|z| z.len() as u64).into(),
            zid: zid
                .map(|z| Bounded::from_slice(z.as_slice()).unwrap())
                .into(),
            whatami: whatami.into(),
            num_locators: Default::default(),
            locators: Default::default(),
            links_len: links.len() as u64,
            options_h: LinkstateOptionsH::NotH {
                links: within_bound(
                    links
                        .iter()
                        .map(|&p| LinkstateLink { psid: p })
                        .collect::<Vec<_>>(),
                )
                .expect("a fixture's links are within the bound"),
            },
        }
    }

    /// The links `e` carries, in whichever arm of the weights flag it holds.
    fn entry_links(e: &LinkstateOwned) -> &[LinkstateLink] {
        match &e.options_h {
            LinkstateOptionsH::H { links_weights } => links_weights.first().as_slice(),
            LinkstateOptionsH::NotH { links } => links.as_slice(),
        }
    }

    /// The weights `e` carries, `None` where its weights flag is clear.
    fn entry_weights(e: &LinkstateOwned) -> Option<&[LinkstateWeight]> {
        match &e.options_h {
            LinkstateOptionsH::H { links_weights } => Some(links_weights.second().as_slice()),
            LinkstateOptionsH::NotH { .. } => None,
        }
    }

    fn list(entries: Vec<LinkstateOwned>) -> LinkstateListOwned {
        LinkstateListOwned {
            num_link_states: entries.len() as u64,
            link_states: within_bound(entries).expect("a fixture's entries are within the bound"),
        }
    }

    /// A link-state entry for the link peer 0x07 (psid 7) advertising links
    /// to `node_psids`. Co-list it with those nodes' entries so the
    /// reachability prune (c3c-3 D3) keeps them: a node only reachable as a
    /// floating A<->B pair (no advertiser leading back to self) is detached
    /// and pruned, so the edge/ingest mechanics below relay their nodes
    /// behind 0x07 (self -> 0x07 -> nodes). 0x07 does NOT advertise self
    /// back, so it adds no self<->0x07 edge — the tests still isolate the
    /// A<->B edge. Sent once; its `links` persist (0x07 is not re-advertised,
    /// so a later node-only ingest cannot sn-gate it away).
    fn relay(sn: u64, node_psids: &[u64]) -> LinkstateOwned {
        entry(7, sn, Some(&zid(0x07)), Some(2), node_psids)
    }

    /// [`entry`] plus an advertised `L` (locators) field — for the locator
    /// ingest tests. `num_locators` rides the count and `OPT_L` is set, exactly
    /// as the TX path emits a node that advertises locators.
    fn entry_with_locators(
        psid: u64,
        sn: u64,
        zid: Option<&Zid>,
        whatami: Option<u8>,
        links: &[u64],
        locators: &[&str],
    ) -> LinkstateOwned {
        let mut e = entry(psid, sn, zid, whatami, links);
        e.options |= OPT_L;
        e.num_locators = Some(locators.len() as u64).into();
        e.locators = Some(
            within_bound(
                locators
                    .iter()
                    .map(|s| LocatorOwned {
                        locator_len: s.len() as u64,
                        locator: Bounded::from_text(s).unwrap(),
                    })
                    .collect::<Vec<_>>(),
            )
            .expect("a fixture's locators are within the bound"),
        )
        .into();
        e
    }

    #[test]
    fn ingest_adds_node_and_learns_mapping() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 relays node 0xAA (psid 10) behind it, so 0xAA is reachable and
        // the prune keeps it. 0xAA is listed BEFORE the relay so it is
        // inserted from its own entry (whatami Some(2)) rather than as a
        // whatami-None placeholder created by the relay's advertisement. (The
        // update path DOES backfill a placeholder's role from its own later entry
        // — see `a_placeholder_nodes_whatami_is_set_when_its_own_entry_arrives` —
        // but only while the stored role is None; here 0xAA takes the insert arm,
        // recording its role directly.)
        let changes = net.ingest_linkstate_list(
            link,
            list(vec![
                entry(10, 5, Some(&zid(0xAA)), Some(2), &[]),
                relay(1, &[10]),
            ]),
        );
        assert!(
            changes.new.contains(&zid(0xAA)),
            "0xAA is freshly added -> the `new` (full-state) set"
        );
        let node = net.get_node(&zid(0xAA)).expect("node added");
        assert_eq!(node.sn, 5);
        assert_eq!(node.whatami, Some(WhatAmI::Peer));
        // the source link learned psid 10 -> 0xAA.
        assert_eq!(net.get_link(link).unwrap().get_zid(10), Some(&zid(0xAA)));
    }

    /// Self's next entry is numbered after what another speaker for its node told, and a number the
    /// graph is past already changes nothing. Turned red by `number_after` writing the number
    /// whatever self's is.
    #[test]
    fn selfs_entries_go_on_after_what_another_speaker_told() {
        let zid = |b: u8| Zid::from_slice(&[b; 4]);
        let mut net = LinkstateNetwork::new(zid(1), WhatAmI::Peer);
        let own = |net: &LinkstateNetwork| net.graph[net.idx].sn;
        net.number_after(7);
        assert_eq!(own(&net), 7);
        net.add_link(zid(2), WhatAmI::Peer);
        assert_eq!(own(&net), 8, "the next is after it");
        net.number_after(3);
        assert_eq!(own(&net), 8, "CONTROL: a lower number changes nothing");
    }

    #[test]
    fn ingest_sn_staleness_gate() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 relays 0xAA so it stays reachable across the re-ingests below.
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[10]),
                entry(10, 5, Some(&zid(0xAA)), None, &[]),
            ]),
        );
        // a duplicate (same sn) is ignored.
        let dup = net.ingest_linkstate_list(link, list(vec![entry(10, 5, None, None, &[])]));
        assert!(dup.updated.is_empty(), "stale/duplicate sn ignored");
        assert_eq!(net.get_node(&zid(0xAA)).unwrap().sn, 5);
        // a strictly-newer sn updates.
        let newer = net.ingest_linkstate_list(link, list(vec![entry(10, 6, None, None, &[])]));
        assert_eq!(newer.updated, vec![zid(0xAA)]);
        assert_eq!(net.get_node(&zid(0xAA)).unwrap().sn, 6);
    }

    #[test]
    fn ingest_drops_entry_with_invalid_whatami() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // whatami=3 is not a valid single role -> the entry is dropped.
        let changes = net.ingest_linkstate_list(
            link,
            list(vec![entry(10, 5, Some(&zid(0xAA)), Some(3), &[])]),
        );
        assert!(changes.updated.is_empty());
        assert!(net.get_node(&zid(0xAA)).is_none());
    }

    #[test]
    fn a_placeholder_nodes_whatami_is_set_when_its_own_entry_arrives() {
        // A node first seen as a link TARGET is a whatami-less placeholder
        // (`ensure_node`); when its OWN link-state arrives — via the update path,
        // not a fresh insert — its role must be recorded, else a role gate (the
        // gossip-autoconnect emit) skips it forever (it is `changes.new` once).
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 (the relay) links to D (psid 1) FIRST, so D is placeholder'd
        // before its own entry; D's own entry then advertises role ROUTER.
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[1]),
                entry(1, 5, Some(&zid(0xDD)), Some(WhatAmI::Router.to_api()), &[7]),
            ]),
        );
        assert_eq!(
            net.get_node(&zid(0xDD)).and_then(|n| n.whatami),
            Some(WhatAmI::Router),
            "D's role from its own entry, though it was placeholder'd first",
        );
    }

    #[test]
    fn a_newer_linkstate_restates_a_known_role() {
        // zenoh 1.10.2 writes `*whatami = Some(ls.whatami)` on every newer link-state, so a node
        // whose role was recorded is restated by the next advertisement, and an entry that
        // omits the role reads as Router (1.10.1 left the stored role alone).
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[10]),
                entry(10, 5, Some(&zid(0xAA)), Some(WhatAmI::Peer.to_api()), &[]),
            ]),
        );
        assert_eq!(
            net.get_node(&zid(0xAA)).and_then(|n| n.whatami),
            Some(WhatAmI::Peer)
        );
        net.ingest_linkstate_list(
            link,
            list(vec![entry(
                10,
                6,
                None,
                Some(WhatAmI::Router.to_api()),
                &[],
            )]),
        );
        assert_eq!(
            net.get_node(&zid(0xAA)).and_then(|n| n.whatami),
            Some(WhatAmI::Router),
            "a newer entry restates the role it carries"
        );
        net.ingest_linkstate_list(
            link,
            list(vec![entry(10, 7, None, Some(WhatAmI::Peer.to_api()), &[])]),
        );
        net.ingest_linkstate_list(link, list(vec![entry(10, 8, None, None, &[])]));
        assert_eq!(
            net.get_node(&zid(0xAA)).and_then(|n| n.whatami),
            Some(WhatAmI::Router),
            "an entry without the role reads as Router"
        );
        // A stale entry restates nothing.
        net.ingest_linkstate_list(
            link,
            list(vec![entry(10, 8, None, Some(WhatAmI::Peer.to_api()), &[])]),
        );
        assert_eq!(
            net.get_node(&zid(0xAA)).and_then(|n| n.whatami),
            Some(WhatAmI::Router)
        );
    }

    #[test]
    fn ingest_resolves_link_psids_to_zid_edges() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // A (psid 1 -> 0xAA) appears before B, so B's link psid 1 resolves
        // against the mapping A registered earlier in the same list. 0x07
        // relays both so they are reachable and survive the prune.
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[1, 2]),
                entry(1, 5, Some(&zid(0xAA)), Some(2), &[]),
                entry(2, 5, Some(&zid(0xBB)), Some(2), &[1]),
            ]),
        );
        let b = net.get_node(&zid(0xBB)).expect("node B added");
        assert_eq!(b.links.len(), 1);
        let weight = b.links.get(&zid(0xAA)).expect("edge B->A resolved");
        assert_eq!(weight.value(), 100, "no weights block => default");
        assert!(!weight.is_set());
    }

    #[test]
    fn ingest_from_unknown_link_is_dropped() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        // link id 99 was never registered.
        let changes =
            net.ingest_linkstate_list(99, list(vec![entry(10, 5, Some(&zid(0xAA)), None, &[])]));
        assert!(changes.updated.is_empty());
        assert!(net.get_node(&zid(0xAA)).is_none());
    }

    // ── c2c edge rebuild ────────────────────────────────────────────

    use wz_codecs::linkstate_weight::LinkstateWeight;

    fn entry_weighted(
        psid: u64,
        sn: u64,
        zid: Option<&Zid>,
        whatami: Option<u8>,
        links: &[u64],
        weights: &[u16],
    ) -> LinkstateOwned {
        let mut e = entry(psid, sn, zid, whatami, links);
        let LinkstateOptionsH::NotH { links } = e.options_h else {
            unreachable!("`entry` builds the arm with no weights");
        };
        let weights = within_bound(
            weights
                .iter()
                .map(|&w| LinkstateWeight {
                    weight: u64::from(w),
                })
                .collect::<Vec<_>>(),
        )
        .expect("a fixture's weights are within the bound");
        e.options_h = LinkstateOptionsH::H {
            links_weights: Aligned::new(links, weights)
                .expect("a fixture gives one weight per link"),
        };
        e
    }

    #[test]
    fn edge_forms_only_on_mutual_advertisement() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 relays A and B (reachability), plus B (psid 2, no links yet)
        // and A->B one-sided.
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[1, 2]),
                entry(2, 1, Some(&zid(0xBB)), Some(2), &[]),
                entry(1, 1, Some(&zid(0xAA)), Some(2), &[2]),
            ]),
        );
        assert_eq!(net.edge_count(), 0, "one-sided link => no edge");
        // B advertises a link back to A => mutual => the edge forms.
        net.ingest_linkstate_list(link, list(vec![entry(2, 2, None, Some(2), &[1])]));
        assert_eq!(net.edge_count(), 1, "mutual link => edge");
        assert!(net.edge_weight(&zid(0xAA), &zid(0xBB)).is_some());
    }

    #[test]
    fn edge_pruned_when_link_no_longer_advertised() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 relays A and B so they remain reachable even after A drops its
        // link below (the edge prune is the subject; the node prune is not).
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[1, 2]),
                entry(2, 1, Some(&zid(0xBB)), Some(2), &[]),
                entry(1, 1, Some(&zid(0xAA)), Some(2), &[2]),
            ]),
        );
        net.ingest_linkstate_list(link, list(vec![entry(2, 2, None, Some(2), &[1])]));
        assert_eq!(net.edge_count(), 1);
        // A re-advertises with no links => the A<->B edge is pruned (A and B
        // both stay in the graph — still reachable via the 0x07 relay).
        net.ingest_linkstate_list(link, list(vec![entry(1, 2, None, Some(2), &[])]));
        assert_eq!(net.edge_count(), 0, "dropped link => edge pruned");
        // explicitly: the edge went, but A and B did NOT (still reachable via the
        // 0x07 relay) — so edge_count==0 is the edge prune, not a node prune.
        assert!(
            net.get_idx(&zid(0xAA)).is_some() && net.get_idx(&zid(0xBB)).is_some(),
            "A and B survive (only the A<->B edge was pruned, not the nodes)"
        );
    }

    #[test]
    fn edge_weight_is_max_of_both_directions() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 relays A and B (reachability), plus B (psid 2, no links yet)
        // and A->B weight 50, in one consistent snapshot.
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[1, 2]),
                entry(2, 1, Some(&zid(0xBB)), Some(2), &[]),
                entry_weighted(1, 1, Some(&zid(0xAA)), Some(2), &[2], &[50]),
            ]),
        );
        // B->A weight 80 => mutual; the edge takes max(50, 80) = 80 + jitter.
        net.ingest_linkstate_list(
            link,
            list(vec![entry_weighted(2, 2, None, Some(2), &[1], &[80])]),
        );
        let w = net
            .edge_weight(&zid(0xAA), &zid(0xBB))
            .expect("edge present");
        assert!(
            (80.0..=80.8).contains(&w),
            "max(50,80)=80 plus sub-1% jitter, got {w}"
        );
    }

    // ── configured link weights (zenoh `Network::link_weights`) ─────

    fn weights(entries: &[(u8, u16)]) -> HashMap<Zid, LinkEdgeWeight> {
        entries
            .iter()
            .map(|&(b, w)| (zid(b), LinkEdgeWeight::from_raw(w)))
            .collect()
    }

    fn self_link_weight(net: &LinkstateNetwork, peer: u8) -> LinkEdgeWeight {
        net.get_node(net.self_zid())
            .expect("self node")
            .links
            .get(&zid(peer))
            .copied()
            .expect("self links to the peer")
    }

    /// The weight emitted for `peer` in self's links-only delta, or `None`
    /// when the entry carries no weights at all (no link is set).
    fn advertised_weight(net: &LinkstateNetwork, peer: u8) -> Option<u64> {
        let delta = net.build_self_links_delta().expect("within the bound");
        let entry = &delta.link_states[0];
        let psid = net.local_psid_of(&zid(peer)).expect("peer indexed");
        let slot = entry_links(entry)
            .iter()
            .position(|l| l.psid == psid)
            .expect("self advertises the link");
        entry_weights(entry).map(|w| w[slot].weight)
    }

    /// Rows become weights keyed by destination, and a destination named twice
    /// is refused rather than last-wins — zenoh's own disposition, and the
    /// reason it lives here instead of in the config parse.
    #[test]
    fn configured_rows_become_weights_and_a_repeated_destination_is_refused() {
        let row = |b: u8, w: u16| TransportWeight {
            dst_zid: zid(b),
            weight: NonZeroU16::new(w).expect("test weight is non-zero"),
        };
        let map = link_weights_from_config(&[row(0xAA, 250), row(0xBB, 10)])
            .expect("distinct destinations");
        assert_eq!(map.len(), 2);
        assert_eq!(map[&zid(0xAA)], LinkEdgeWeight::from_raw(250));
        assert_eq!(map[&zid(0xBB)], LinkEdgeWeight::from_raw(10));

        assert_eq!(
            link_weights_from_config(&[row(0xAA, 250), row(0xAA, 10)]),
            Err(DuplicateLinkWeight { dst_zid: zid(0xAA) }),
            "the second row does not silently win"
        );
        // An empty list is a valid configuration: no link is weighted.
        assert!(link_weights_from_config(&[]).expect("no rows").is_empty());
    }

    /// A weight configured BEFORE the neighbour connects is the one its link
    /// carries and advertises; an unconfigured neighbour's link stays unset.
    /// zenoh `add_link` reads `get_default_link_weight_to`
    /// (`zenoh/src/net/protocol/network.rs` @ `fn get_default_link_weight_to`).
    #[test]
    fn a_configured_link_weight_rides_the_link_add_link_creates() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let sn = net.get_node(&zid(0x01)).expect("self").sn;
        assert!(
            !net.update_link_weights(weights(&[(0xAA, 250)])),
            "no self link to re-weight => false"
        );
        assert_eq!(net.get_node(&zid(0x01)).expect("self").sn, sn, "no sn bump");

        net.add_link(zid(0xAA), WhatAmI::Router);
        net.add_link(zid(0xBB), WhatAmI::Router);
        assert_eq!(self_link_weight(&net, 0xAA), LinkEdgeWeight::from_raw(250));
        assert!(!self_link_weight(&net, 0xBB).is_set());
        assert_eq!(advertised_weight(&net, 0xAA), Some(250));
        assert_eq!(advertised_weight(&net, 0xBB), Some(0), "unset rides as 0");
    }

    /// Only a link whose configured entry CHANGED is touched; a repeat of the
    /// same map is `false` with no sn bump; leaving the map resets the link to
    /// unset. The edge to a neighbour that advertises self back is re-priced.
    #[test]
    fn update_link_weights_reweights_only_the_links_whose_entry_changed() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let la = net.add_link(zid(0xAA), WhatAmI::Router);
        net.add_link(zid(0xBB), WhatAmI::Router);
        // A advertises self back => the self<->A edge exists; B does not.
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(1), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(1), &[10]),
            ]),
        );
        let base = net.edge_weight(&zid(0x01), &zid(0xAA)).expect("edge");
        assert!((100.0..=101.0).contains(&base), "default edge, got {base}");
        let sn = net.get_node(&zid(0x01)).expect("self").sn;

        assert!(net.update_link_weights(weights(&[(0xAA, 300)])));
        assert_eq!(net.get_node(&zid(0x01)).expect("self").sn, sn + 1);
        assert_eq!(self_link_weight(&net, 0xAA), LinkEdgeWeight::from_raw(300));
        assert!(!self_link_weight(&net, 0xBB).is_set(), "B untouched");
        let priced = net.edge_weight(&zid(0x01), &zid(0xAA)).expect("edge");
        assert!(
            (300.0..=303.0).contains(&priced),
            "re-priced edge, got {priced}"
        );

        assert!(
            !net.update_link_weights(weights(&[(0xAA, 300)])),
            "the same map moves no link"
        );
        assert_eq!(net.get_node(&zid(0x01)).expect("self").sn, sn + 1);

        assert!(net.update_link_weights(HashMap::new()), "A left the map");
        assert!(!self_link_weight(&net, 0xAA).is_set());
        let reset = net.edge_weight(&zid(0x01), &zid(0xAA)).expect("edge");
        assert_eq!(reset, base, "back to the default edge");
        assert_eq!(net.get_node(&zid(0x01)).expect("self").sn, sn + 2);
    }

    /// A graph in neither linkstate nor multihop mode re-weights its self link
    /// but reports `false` and keeps its sn — upstream's early return sits
    /// AFTER the weight write
    /// (`zenoh/src/net/protocol/network.rs` @ `dests_to_update.is_empty()`).
    /// Multihop alone suffices.
    #[test]
    fn update_link_weights_is_false_on_a_graph_that_floods_no_links() {
        let mut gossip = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        gossip.set_full_linkstate(false);
        gossip.add_link(zid(0xAA), WhatAmI::Peer);
        let sn = gossip.get_node(&zid(0x01)).expect("self").sn;
        assert!(!gossip.update_link_weights(weights(&[(0xAA, 300)])));
        assert_eq!(gossip.get_node(&zid(0x01)).expect("self").sn, sn);
        assert_eq!(
            self_link_weight(&gossip, 0xAA),
            LinkEdgeWeight::from_raw(300)
        );

        let mut multihop = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        multihop.set_full_linkstate(false);
        multihop.set_gossip_multihop(true);
        multihop.add_link(zid(0xAA), WhatAmI::Peer);
        assert!(multihop.update_link_weights(weights(&[(0xAA, 300)])));
    }

    /// R2893 (open-debt item 751, rule 8d) — a region's single-hop gossip
    /// `Network` and a peer's `Gossip` graph take the SAME links and answer
    /// differently, each as its pin object does. The `Network` keeps the link
    /// alone, bootstraps a new link with its announced direct neighbours by
    /// zid (never self, never links), tells existing and surviving
    /// links nothing, and hands back a departed neighbour it never held a node
    /// for. The `Gossip` graph keeps wz's earlier port: a node per link and
    /// self in the full bootstrap. Side by side, so neither can pass by
    /// behaving like the other.
    #[test]
    fn a_single_hop_network_and_a_gossip_graph_answer_a_link_as_their_pin_objects() {
        let (me, near, quiet) = (zid(0x01), zid(0xAA), zid(0xBB));

        let mut network = LinkstateNetwork::new_in_region(me, WhatAmI::Router, true);
        network.set_full_linkstate(false);
        let near_link = network.add_link(near, WhatAmI::Peer);
        let quiet_link = network.add_link(quiet, WhatAmI::Peer);
        assert_eq!(network.node_count(), 1, "no node for a link alone");
        assert!(
            network.get_node(&me).expect("self").links.is_empty(),
            "no self link written"
        );
        assert_eq!(
            network.next_hop(&me, &quiet),
            Some(quiet),
            "routed off the link"
        );
        network.ensure_node(near); // `near` has announced itself; `quiet` has not
        let bootstrap = network
            .build_new_link_bootstrap(quiet_link, true)
            .expect("within the bound");
        assert_eq!(bootstrap.link_states.len(), 1, "announced neighbours only");
        let entry = &bootstrap.link_states[0];
        assert_ne!(entry.psid, 0, "self is not in the bootstrap");
        assert!(entry.zid.is_some() && entry_links(entry).is_empty() && entry.locators.is_none());
        assert!(network
            .build_link_added_delta_for_existing(&near, true)
            .expect("within the bound")
            .is_none());
        assert!(network
            .build_link_removed_delta()
            .expect("within the bound")
            .is_none());
        assert_eq!(
            network.remove_link(quiet_link),
            vec![quiet],
            "never a node, still purged"
        );
        assert_eq!(network.remove_link(near_link), vec![near]);
        assert_eq!(network.node_count(), 1);

        let mut gossip = LinkstateNetwork::new(me, WhatAmI::Peer);
        gossip.set_full_linkstate(false);
        let gossip_link = gossip.add_link(near, WhatAmI::Peer);
        assert_eq!(
            gossip.node_count(),
            2,
            "the Gossip graph adds the neighbour"
        );
        assert!(gossip
            .build_new_link_bootstrap(gossip_link, true)
            .expect("within the bound")
            .link_states
            .iter()
            .any(|e| e.psid == 0));
        assert!(gossip
            .build_link_added_delta_for_existing(&near, false)
            .expect("within the bound")
            .is_some());
        assert!(gossip
            .build_link_removed_delta()
            .expect("within the bound")
            .is_some());
    }

    /// R2897 — locators are decided per NODE, never per form: the pin
    /// overwrites every entry's locator choice with its gate on each send
    /// (`zenoh/src/net/protocol/network.rs` @ `idx.1.locators = self.propagate_locators(idx.0, transport);`).
    /// So self's links-only update and a neighbour's zid-only introduction
    /// carry the locators the gate admits, and a distant node's are withheld
    /// on every form alike. A distant node is set beside the two admitted ones
    /// so the gate, not a blanket rule, is what is graded.
    #[test]
    fn every_form_carries_the_locators_the_gate_admits() {
        let (me, near, far) = (zid(0x01), zid(0xAA), zid(0xCC));
        let mut net = LinkstateNetwork::new(me, WhatAmI::Router);
        net.set_self_locators(vec!["tcp/10.0.0.1:7447".to_string()]);
        net.add_link(near, WhatAmI::Router);
        // `near` announces itself with a locator and a link to `far`, which
        // announces its own locator: `far` is known but not a neighbour.
        let mut near_graph = LinkstateNetwork::new(near, WhatAmI::Router);
        near_graph.set_self_locators(vec!["tcp/10.0.0.2:7447".to_string()]);
        near_graph.add_link(me, WhatAmI::Router);
        near_graph.add_link(far, WhatAmI::Router);
        let mut far_graph = LinkstateNetwork::new(far, WhatAmI::Router);
        far_graph.set_self_locators(vec!["tcp/10.0.0.3:7447".to_string()]);
        let far_link = near_graph.add_link(far, WhatAmI::Router);
        near_graph.ingest_linkstate_list(
            far_link,
            far_graph.build_linkstate_list().expect("within the bound"),
        );
        let link_from_near = net
            .links
            .iter()
            .find(|(_, l)| l.zid == near)
            .map(|(id, _)| *id)
            .expect("the link to near");
        net.ingest_linkstate_list(
            link_from_near,
            near_graph.build_linkstate_list().expect("within the bound"),
        );
        assert!(net.get_node(&far).is_some(), "far is known");

        let self_update = net.build_self_links_delta().expect("within the bound");
        assert!(
            self_update.link_states[0].locators.is_some(),
            "self's links-only update carries self's locators"
        );
        let introduction = net.build_link_added_delta(&near).expect("within the bound");
        let near_entry = introduction
            .link_states
            .iter()
            .find(|e| e.zid.is_some())
            .expect("the neighbour's zid-only entry");
        assert!(
            near_entry.locators.is_some(),
            "a direct neighbour's zid-only introduction carries its locators"
        );
        let far_idx = net.get_idx(&far).expect("far indexed");
        let far_entry = net
            .make_link_state(far_idx, Details::Full)
            .expect("within the bound");
        assert!(
            far_entry.locators.is_none(),
            "a distant node's locators are withheld even on the full form"
        );
    }

    /// R2894b (open-debt item 751, rule 8e) — a peer's single-hop `Gossip`
    /// reads the far end's BOUND off each link, as the pin's does: a gateway
    /// neighbour (the far end south-bound) is marked a gateway, only a gateway
    /// link hears a link-added change, and only a bootstrap sent to a gateway
    /// carries links — self's alone. A peer and a gateway side by side, so
    /// neither rule can pass by treating every link alike.
    #[test]
    fn a_single_hop_gossip_peer_reads_each_links_bound() {
        let (me, peer, router) = (zid(0x01), zid(0xAA), zid(0xCC));
        let mut gossip = LinkstateNetwork::new(me, WhatAmI::Peer);
        gossip.set_full_linkstate(false);
        let to_peer = gossip.add_link_bound(peer, WhatAmI::Peer, false);
        let to_router = gossip.add_link_bound(router, WhatAmI::Router, true);

        assert!(gossip.get_node(&router).expect("router").is_gateway);
        assert!(!gossip.get_node(&peer).expect("peer").is_gateway);
        assert!(gossip.link_hears_link_added(to_router));
        assert!(!gossip.link_hears_link_added(to_peer));

        let links_of = |list: &LinkstateListOwned| -> Vec<(u64, usize)> {
            list.link_states
                .iter()
                .map(|e| (e.psid, entry_links(e).len()))
                .collect()
        };
        let to_gateway = links_of(
            &gossip
                .build_new_link_bootstrap(to_router, true)
                .expect("within the bound"),
        );
        let to_sibling = links_of(
            &gossip
                .build_new_link_bootstrap(to_peer, true)
                .expect("within the bound"),
        );
        assert_eq!(to_gateway.len(), 3, "every node, to a gateway");
        assert_eq!(to_sibling.len(), 3, "every node, to a sibling peer");
        assert!(
            to_gateway.iter().any(|&(psid, n)| psid == 0 && n == 2),
            "self's two links ride to the gateway"
        );
        assert!(
            to_gateway.iter().all(|&(psid, n)| psid == 0 || n == 0),
            "no other node's links"
        );
        assert!(
            to_sibling.iter().all(|&(_, n)| n == 0),
            "a sibling peer is sent no links"
        );

        // Linkstate mode reads none of it: every link hears every change.
        let mut linkstate = LinkstateNetwork::new(me, WhatAmI::Peer);
        let quiet = linkstate.add_link_bound(peer, WhatAmI::Peer, false);
        assert!(linkstate.link_hears_link_added(quiet));
    }

    /// R2811 — the route queries answer upstream's peer-HAT rule in GOSSIP mode:
    /// from self a direct neighbour is its own next hop at one hop, and from any
    /// other source nothing is, since a gossip peer relays no peer's traffic to
    /// another. The same topology in LINKSTATE mode, with no trees computed yet,
    /// keeps answering "no path" — the rule is scoped to the mode, not global.
    #[test]
    fn gossip_mode_routes_to_direct_neighbours_from_self_only() {
        let (me, near, other_near, far) = (zid(0x01), zid(0xAA), zid(0xBB), zid(0xCC));
        let mut gossip = LinkstateNetwork::new(me, WhatAmI::Peer);
        gossip.set_full_linkstate(false);
        gossip.add_link(near, WhatAmI::Peer);
        gossip.add_link(other_near, WhatAmI::Peer);
        gossip.ensure_node(far);

        assert_eq!(gossip.next_hop(&me, &near), Some(near));
        assert_eq!(gossip.next_hop(&me, &far), None, "not a neighbour");
        assert_eq!(
            gossip.next_hop(&near, &other_near),
            None,
            "a neighbour's traffic is never relayed to another neighbour"
        );
        assert_eq!(
            gossip.directions_toward(&me, &[near, far, other_near, near]),
            vec![near, other_near]
        );
        assert_eq!(
            gossip.directions_toward(&near, &[other_near]),
            Vec::<Zid>::new()
        );
        assert_eq!(gossip.distance_to(&me), Some(0.0));
        assert_eq!(gossip.distance_to(&near), Some(1.0));
        assert_eq!(gossip.distance_to(&far), None);

        let mut linkstate = LinkstateNetwork::new(me, WhatAmI::Peer);
        linkstate.add_link(near, WhatAmI::Peer);
        assert_eq!(linkstate.next_hop(&me, &near), None);
        assert_eq!(linkstate.distance_to(&near), None);
    }

    /// R2635 — the report names WHICH END said what, and the two ends are given
    /// DIFFERENT weights on purpose: transposing `src_weight` and `dst_weight`
    /// is the one defect this accessor exists to make impossible, and it is
    /// invisible to any test whose two ends agree.
    #[test]
    fn links_info_does_not_transpose_the_two_ends() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let la = net.add_link(zid(0xAA), WhatAmI::Router);
        // A advertises self back at 50 => the edge exists and A's end says 50.
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(1), &[]),
                entry_weighted(11, 5, Some(&zid(0xAA)), Some(1), &[10], &[50]),
            ]),
        );
        // Self's end says 300 — deliberately not 50.
        assert!(net.update_link_weights(weights(&[(0xAA, 300)])));

        let info = net.links_info();
        let a = info
            .get(&zid(0xAA))
            .copied()
            .expect("the link to A is reported");
        assert_eq!(a.src_weight, Some(300), "src is what SELF advertises");
        assert_eq!(
            a.dst_weight,
            Some(50),
            "dst is what the NEIGHBOUR advertises"
        );
        // Routing resolved the pair by `max`, and the report agrees with the
        // graph's own stored edge — asserted against the graph rather than a
        // literal, so the jitter is not re-derived here.
        let stored = net.edge_weight(&zid(0x01), &zid(0xAA)).expect("edge");
        assert_eq!(a.actual_weight, stored as u16);
        assert!(
            (300..=303).contains(&a.actual_weight),
            "max(300, 50) plus the sub-1% jitter, got {}",
            a.actual_weight
        );
    }

    /// An advertised weight and an ABSENT one are different facts, and the
    /// report keeps them apart: silence travels as `None`, never as the 100 the
    /// router substitutes when it prices the edge. `LinkEdgeWeight::value` would
    /// have flattened the two.
    #[test]
    fn links_info_reports_silence_as_none_not_as_the_default() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let la = net.add_link(zid(0xAA), WhatAmI::Router);
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(1), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(1), &[10]),
            ]),
        );

        let info = net.links_info();
        let a = info
            .get(&zid(0xAA))
            .copied()
            .expect("the link to A is reported");
        assert_eq!(a.src_weight, None, "self advertised nothing");
        assert_eq!(a.dst_weight, None, "A advertised nothing");
        assert!(
            (100..=101).contains(&a.actual_weight),
            "the DEFAULT still prices the edge, got {}",
            a.actual_weight
        );
    }

    /// Only links that EXIST are reported. A neighbour self has a face to but
    /// which has not advertised self back has no edge, so it is absent from the
    /// map rather than present with nulls — which is what lets a consumer read
    /// an absent entry as "no such link" instead of "no weight".
    #[test]
    fn links_info_omits_a_neighbour_that_has_not_reciprocated() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let la = net.add_link(zid(0xAA), WhatAmI::Router);
        net.add_link(zid(0xBB), WhatAmI::Router);
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(1), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(1), &[10]),
            ]),
        );
        // Weights are configured for BOTH, so a map keyed off the configured
        // weights rather than off the graph would wrongly report B.
        assert!(net.update_link_weights(weights(&[(0xAA, 300), (0xBB, 250)])));

        let info = net.links_info();
        assert!(info.contains_key(&zid(0xAA)), "A reciprocated");
        assert!(
            !info.contains_key(&zid(0xBB)),
            "B has a face but no mutual link, so there is nothing to report"
        );
        assert_eq!(info.len(), 1);
    }

    /// A fresh node reports nothing rather than reporting itself: self is in the
    /// graph from the start, and a self-entry would be a link to nowhere.
    #[test]
    fn links_info_is_empty_on_a_node_with_no_links() {
        let net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        assert!(net.links_info().is_empty());
    }

    /// The weight is a route PRICE, not bookkeeping: self reaches D through A
    /// or B at equal default cost; pricing the link to A sends D through B,
    /// and moving the price to B sends it back through A. Whichever way the
    /// jitter breaks the initial tie, one of the two flips is a change.
    #[test]
    fn a_configured_link_weight_changes_the_route_it_prices() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let la = net.add_link(zid(0xAA), WhatAmI::Router);
        net.add_link(zid(0xBB), WhatAmI::Router);
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(1), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(1), &[10, 13]),
                entry(12, 5, Some(&zid(0xBB)), Some(1), &[10, 13]),
                entry(13, 5, Some(&zid(0xDD)), Some(1), &[11, 12]),
            ]),
        );
        net.compute_trees();
        assert!(
            matches!(net.next_hop(&zid(0x01), &zid(0xDD)), Some(h) if h == zid(0xAA) || h == zid(0xBB)),
            "D is reachable at equal cost"
        );

        assert!(net.update_link_weights(weights(&[(0xAA, 1000)])));
        net.compute_trees();
        assert_eq!(net.next_hop(&zid(0x01), &zid(0xDD)), Some(zid(0xBB)));

        assert!(net.update_link_weights(weights(&[(0xBB, 1000)])));
        net.compute_trees();
        assert_eq!(net.next_hop(&zid(0x01), &zid(0xDD)), Some(zid(0xAA)));
    }

    /// A weight whose wire encoding is wider than `u16` must be FOLDED, at the
    /// value every conforming peer computes.
    ///
    /// R311y880. Upstream reads a link weight on the plain `Zenoh080`
    /// (`zenoh/src/net/codec/linkstate.rs:125`) and therefore TRUNCATES; wz's
    /// generated codec declared the field `uint16` and so refused, which cost
    /// the whole advertisement rather than the field — `try_parse_linkstate_oam`
    /// answered `Malformed` and this table never learned the topology every
    /// other router had already folded in.
    ///
    /// The value asserted discriminates truncation from the two answers a
    /// nearby fix would give: a SATURATING read would fold `u16::MAX`, and a
    /// refusing one would leave no edge at all.
    #[test]
    fn a_link_weight_wider_than_u16_is_folded_at_the_value_peers_compute() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // A->B advertises 65736, which every peer reads as 65736 & 0xFFFF = 200.
        let mut a = entry(1, 1, Some(&zid(0xAA)), Some(2), &[2]);
        let LinkstateOptionsH::NotH { links } = a.options_h else {
            unreachable!("`entry` builds the arm with no weights");
        };
        a.options_h = LinkstateOptionsH::H {
            links_weights: Aligned::new(links, alloc_weights(&[65_736]))
                .expect("one weight for the one link"),
        };
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[1, 2]),
                entry(2, 1, Some(&zid(0xBB)), Some(2), &[]),
                a,
            ]),
        );
        // B->A advertises a plain 80, so the edge takes max(200, 80) = 200.
        net.ingest_linkstate_list(
            link,
            list(vec![entry_weighted(2, 2, None, Some(2), &[1], &[80])]),
        );
        let w = net
            .edge_weight(&zid(0xAA), &zid(0xBB))
            .expect("a wide weight must not cost the whole advertisement");
        assert!(
            (200.0..=202.0).contains(&w),
            "65736 truncates to 200, so max(200,80)=200 plus sub-1% jitter, got {w}"
        );
    }

    /// Weights at the WIRE's width — the codec field is the full zint since
    /// R311y880, and [`entry_weighted`] takes the value width its callers mean.
    fn alloc_weights(raw: &[u64]) -> Bounded<GrowVec<LinkstateWeight>, { usize::MAX }> {
        within_bound(
            raw.iter()
                .map(|&weight| LinkstateWeight { weight })
                .collect::<Vec<_>>(),
        )
        .expect("a fixture's weights are within the bound")
    }

    // ── d spanning-tree forwarding ──────────────────────────────────

    #[test]
    fn add_link_connects_self_and_edge_forms_on_mutual() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        // add_link connects self to A in the graph (node + self link).
        assert_eq!(net.node_count(), 2);
        assert_eq!(net.edge_count(), 0, "A has not advertised self back yet");
        // A advertises a link back to self => the self<->A edge forms.
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]), // teach psid 10 -> self
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]), // A links to self
            ]),
        );
        assert_eq!(net.edge_count(), 1, "self<->A mutual edge");
    }

    #[test]
    fn self_rooted_tree_lists_direct_neighbour_as_child() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        net.compute_trees();
        assert_eq!(net.tree_children_of(&zid(0x01)), vec![zid(0xAA)]);
        assert_eq!(net.distance_to(&zid(0x01)), Some(0.0), "self distance is 0");
        assert!(net.distance_to(&zid(0xAA)).unwrap() > 0.0);
    }

    #[test]
    fn compute_trees_returns_only_the_newly_added_children() {
        // First compute: self gains child A (every child is new vs the empty
        // initial trees). A second neighbour B then joins; the next recompute's
        // delta for self's tree is JUST B — A is an existing child, not re-emitted.
        // This is the new-children delta the subscription re-advertise floods to.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let la = net.add_link(zid(0xAA), WhatAmI::Peer);
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        let first = net.compute_trees();
        assert_eq!(
            first
                .iter()
                .find(|(root, _)| *root == zid(0x01))
                .map(|(_, c)| c.clone()),
            Some(vec![zid(0xAA)]),
            "first compute: A is a new child of self"
        );

        // B joins as a second direct neighbour of self.
        let lb = net.add_link(zid(0xBB), WhatAmI::Peer);
        net.ingest_linkstate_list(
            lb,
            list(vec![
                entry(20, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(21, 5, Some(&zid(0xBB)), Some(2), &[20]),
            ]),
        );
        let second = net.compute_trees();
        assert_eq!(
            second
                .iter()
                .find(|(root, _)| *root == zid(0x01))
                .map(|(_, c)| c.clone()),
            Some(vec![zid(0xBB)]),
            "second compute: only the NEW child B is in self's tree delta, not A"
        );
        // The full tree DOES include both — the delta is only the new ones.
        let mut children = net.tree_children_of(&zid(0x01));
        children.sort();
        assert_eq!(children, vec![zid(0xAA), zid(0xBB)]);
    }

    #[test]
    fn dropping_a_self_link_can_add_a_child_via_re_homing() {
        // R311sg session-review counterexample: a self-link drop does NOT always
        // shrink self's tree children — under non-uniform weights it can RE-HOME a
        // node THROUGH self, ADDING a child to a remote root's tree. This refutes
        // the retracted "deregister delta is provably empty" claim.
        //
        // Topology rooted at R (self = S): R-S(100), S-F(250), S-M(100), M-F(100).
        // F's cheapest path from R is R-S-M-F (300) < R-S-F (350), so F is M's
        // child, NOT S's — S's children in R's tree = [M]. Dropping S-M forces
        // F onto R-S-F, so F RE-HOMES as S's child — a NEW child of S in R's tree.
        let s = zid(0x05); // self
        let r = zid(0x0D); // root (a remote node, e.g. a subscription source)
        let m = zid(0x0B); // the detour relay
        let f = zid(0x0F); // the node that re-homes
        let mut net = LinkstateNetwork::new(s, WhatAmI::Peer);
        let lr = net.add_link(r, WhatAmI::Peer);
        let lf = net.add_link(f, WhatAmI::Peer);
        let lm = net.add_link(m, WhatAmI::Peer);

        // Pass 1 — teach each link's psid -> zid mappings (low sn, no links).
        net.ingest_linkstate_list(lr, list(vec![entry(0, 1, Some(&s), Some(2), &[])]));
        net.ingest_linkstate_list(
            lf,
            list(vec![
                entry(0, 1, Some(&s), Some(2), &[]),
                entry(2, 1, Some(&m), Some(2), &[]),
            ]),
        );
        net.ingest_linkstate_list(
            lm,
            list(vec![
                entry(0, 1, Some(&s), Some(2), &[]),
                entry(2, 1, Some(&f), Some(2), &[]),
            ]),
        );
        // Pass 2 — advertise links (high sn). R->S; F->{S w250, M default};
        // M->{S default, F default}. The S-F edge takes 250, S-M / M-F take 100.
        net.ingest_linkstate_list(lr, list(vec![entry(1, 5, Some(&r), Some(2), &[0])]));
        net.ingest_linkstate_list(
            lf,
            list(vec![entry_weighted(
                1,
                5,
                Some(&f),
                Some(2),
                &[0, 2],
                &[250, 0],
            )]),
        );
        net.ingest_linkstate_list(lm, list(vec![entry(1, 5, Some(&m), Some(2), &[0, 2])]));

        net.compute_trees();
        assert_eq!(
            net.tree_children_of(&r),
            vec![m],
            "before the drop: F routes via the cheaper detour M, so S's only child \
             in R's tree is M (F is M's child, not S's)"
        );

        // Drop the S-M link: F can now only reach R via R-S-F, so it re-homes as
        // S's child. compute_trees must report F as a NEW child of S in R's tree.
        // M itself stays reachable via F (S-F-M), so the reachability prune keeps
        // it — a node with another path is NOT detached (zenoh parity).
        let pruned = net.remove_link(lm);
        assert!(
            pruned.is_empty(),
            "M is still reachable via F, so dropping S-M prunes nothing"
        );
        let delta = net.compute_trees();
        assert_eq!(
            net.tree_children_of(&r),
            vec![f],
            "after the drop: F re-homed as S's child in R's tree"
        );
        let r_delta = delta
            .iter()
            .find(|(root, _)| *root == r)
            .map(|(_, c)| c.clone());
        assert_eq!(
            r_delta,
            Some(vec![f]),
            "the self-link drop ADDED F as a new child of R's tree — a non-empty \
             delta deregister MUST re-advertise to (not discard as 'provably empty')"
        );
    }

    #[test]
    fn next_hop_follows_shortest_path_over_a_line() {
        // Topology: self -- A -- B (a line). next hop self->B is A.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        // One consistent snapshot (a real flood is one list): A (the direct
        // peer) advertises self + B, and B advertises A back. The 2-pass
        // convert resolves a link to an entry appearing later in the same
        // list, so B stays reachable (self -> A -> B) and is not pruned —
        // unlike a split build where B is transiently detached between lists.
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]), // teach self mapping
                entry(12, 5, Some(&zid(0xBB)), Some(2), &[11]), // B -> A
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]), // A -> self, B
            ]),
        );
        assert_eq!(net.edge_count(), 2, "self<->A and A<->B");
        net.compute_trees();

        // self forwards toward B via A; B is not a direct child of self.
        assert_eq!(net.next_hop(&zid(0x01), &zid(0xBB)), Some(zid(0xAA)));
        assert_eq!(net.tree_children_of(&zid(0x01)), vec![zid(0xAA)]);
        // distance to B is roughly two hops (~2x the ~100 default weight).
        let d_b = net.distance_to(&zid(0xBB)).unwrap();
        assert!(
            (199.0..=202.0).contains(&d_b),
            "two-hop distance, got {d_b}"
        );
    }

    // A `self -- A -- B` line for the adminspace render tests below.
    fn line_self_a_b() -> LinkstateNetwork {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let l = net.add_link(zid(0xAA), WhatAmI::Router);
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(12, 5, Some(&zid(0xBB)), Some(2), &[11]), // B -> A
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]), // A -> self, B
            ]),
        );
        net.compute_trees();
        net
    }

    #[test]
    fn route_successors_enumerates_next_hops_and_excludes_self_destinations() {
        // zenoh `route_successors` = the cartesian product of node pairs mapped
        // through `next_hop` (`network.rs:1187`). On self--A--B, self forwards
        // toward B via A, so `(self, B, A)` is present. Every triple's successor
        // must equal `next_hop(source, destination)`, and NO triple may have a
        // destination == self (the `compute_trees` self-skip nulls
        // `directions[self]`, so `next_hop(_, self)` is always `None`).
        let net = line_self_a_b();
        let succ = net.route_successors();
        assert!(
            succ.contains(&(zid(0x01), zid(0xBB), zid(0xAA))),
            "self forwards toward B via A"
        );
        assert!(
            succ.iter().all(|(s, d, h)| net.next_hop(s, d) == Some(*h)),
            "every triple is exactly next_hop(source, destination)"
        );
        assert!(
            !succ.iter().any(|(_, d, _)| *d == zid(0x01)),
            "no successor entry targets self (directions[self] is None)"
        );
    }

    // R2684 — the DOT node ids must be the GRAPH's own indices, so a removal
    // leaves a GAP instead of renumbering every survivor.
    //
    // Upstream renders its live `StableGraph` (`zenoh/src/net/protocol/
    // network.rs` @ `Dot::new(&self.graph)`), which retains gaps; wz holds the
    // same structure and used to re-add every node into a fresh graph, numbering
    // them `0..n`. Within one render an id is an arbitrary handle — across two it
    // is not, and diffing successive admin GETs is how a topology change is
    // watched. This pins the property rather than the bytes: the ids are read out
    // of the DOT and compared before and after, so it cannot pass by agreeing
    // with a transcription of what wz used to emit.
    #[test]
    fn dot_node_ids_survive_a_removal_instead_of_renumbering() {
        fn node_ids(dot: &str) -> Vec<u32> {
            dot.lines()
                .filter_map(|l| {
                    let t = l.trim();
                    // petgraph node lines are `<id> [ label = "…" ]`; edges carry `--`.
                    if t.contains("--") {
                        return None;
                    }
                    t.split_whitespace().next()?.parse::<u32>().ok()
                })
                .collect()
        }

        // A STAR, not the line fixture, and the shape is load-bearing. On a line
        // (self-A-B) dropping the only link strands BOTH far nodes, leaving one
        // survivor at index 0 — where compacting and preserving agree, so the
        // test passes under the defect. Measured: the first draft did exactly
        // that and its control came back green. A star lets a MIDDLE node go and
        // a LATER one survive, which is the only arrangement where the two
        // renderers disagree.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let l_a = net.add_link(zid(0xAA), WhatAmI::Router);
        net.ingest_linkstate_list(
            l_a,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[11]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        let l_b = net.add_link(zid(0xBB), WhatAmI::Router);
        net.ingest_linkstate_list(
            l_b,
            list(vec![
                entry(10, 1, Some(&zid(0x01)), Some(2), &[11, 12]),
                entry(12, 5, Some(&zid(0xBB)), Some(2), &[10]),
            ]),
        );
        net.compute_trees();

        let before = node_ids(&net.dot_with(|z| format!("z{}", z.as_slice()[0])));
        assert_eq!(before.len(), 3, "fixture renders three nodes: {before:?}");

        // Drop the MIDDLE node's link. `remove_link` prunes what it strands and
        // returns the dropped zids, so its own result is the anti-vacuity
        // evidence: with an empty return this would assert over an unchanged
        // graph.
        let pruned = net.remove_link(l_a);
        assert!(!pruned.is_empty(), "the fixture must actually lose a node");

        let after = node_ids(&net.dot_with(|z| format!("z{}", z.as_slice()[0])));
        assert!(
            after.len() < before.len(),
            "the removal must shrink the rendered set: {before:?} -> {after:?}"
        );
        // THE PROPERTY, asserted as the GAP itself rather than as set membership.
        //
        // "every survivor was already that id" is satisfied by a COMPACTING
        // renderer whenever the survivors happen to form a prefix, which is how
        // the first two drafts of this test passed under the defect. What only
        // preservation can produce is an id at or above the surviving COUNT --
        // i.e. a hole where the removed node was.
        let max = after.iter().copied().max().expect("a survivor remains");
        assert!(
            max as usize >= after.len(),
            "the rendered ids are contiguous `0..n`, so the renderer renumbered \
             after a removal instead of leaving the graph's own gap: \
             {before:?} -> {after:?}"
        );
    }

    #[test]
    fn dot_with_injects_the_label_and_reuses_petgraph_grammar() {
        // The DOT must be petgraph's undirected grammar (`graph {`, `--` edges)
        // with the INJECTED zid label — NOT wz `Node`'s derived struct Debug
        // (which would dump `Node { .. whatami .. }` and a non-deterministic
        // `HashMap`). Structural asserts only: exact-string / edge-order compare
        // would be flaky (the `links` HashMap + edge insertion order).
        let net = line_self_a_b();
        let dot = net.dot_with(|z| format!("z{}", z.as_slice()[0]));
        assert!(dot.starts_with("graph {"), "undirected petgraph DOT: {dot}");
        assert!(dot.contains("--"), "undirected edges present: {dot}");
        // The injected labels for self (0x01), A (0xAA=170), B (0xBB=187).
        for label in ["z1", "z170", "z187"] {
            assert!(dot.contains(label), "injected label {label} present: {dot}");
        }
        // GAP-1 lock: no struct dump, no wz `Zid` Debug leaked into the label.
        assert!(
            !dot.contains("Node {"),
            "no derived-struct node label: {dot}"
        );
        assert!(
            !dot.contains("whatami"),
            "no struct fields in the label: {dot}"
        );
        assert!(!dot.contains("Zid("), "no wz Zid Debug in the label: {dot}");
        // The `DotLabel` newtype writes the label BARE — a plain `String` would
        // Debug as `"\"z1\""`, so petgraph would emit an escaped `\"`. None here.
        assert!(
            !dot.contains("\\\""),
            "labels are bare, not double-quoted: {dot}"
        );
    }

    #[test]
    fn remove_link_disconnects_self() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        assert_eq!(net.edge_count(), 1);
        net.remove_link(l);
        assert_eq!(net.edge_count(), 0, "self<->A edge pruned on link removal");
    }

    // ── c3c-3 D3 remove_detached_nodes ──────────────────────────────

    #[test]
    fn ingest_prunes_a_node_no_longer_advertised() {
        // self -- A, and A advertises a link to B, so B is reachable THROUGH
        // A's advertisement. When A re-advertises (newer sn) WITHOUT B, B has
        // no remaining path from self and remove_detached_nodes prunes it; the
        // ingest reports it in `changes.removed` (zenoh network.rs:786-808).
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(12, 0, Some(&zid(0xBB)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]), // A -> self, B
            ]),
        );
        assert!(net.get_idx(&zid(0xBB)).is_some(), "B is reachable via A");

        // A re-advertises (sn 6) dropping its link to B.
        let changes = net.ingest_linkstate_list(
            l,
            list(vec![entry(11, 6, Some(&zid(0xAA)), Some(2), &[10])]),
        );
        assert_eq!(
            changes.removed,
            vec![zid(0xBB)],
            "B lost its only advertiser, so the ingest prunes it"
        );
        assert!(
            net.get_idx(&zid(0xBB)).is_none(),
            "B left both the graph and the idx_by_zid index"
        );
        assert!(net.get_idx(&zid(0xAA)).is_some(), "A is still reachable");
    }

    #[test]
    fn remove_link_transitively_prunes_unreachable_nodes() {
        // self -- A -- B (a line): B is reachable ONLY through A. Dropping the
        // self--A link detaches A AND, transitively, B; remove_link prunes both
        // and returns their zids (zenoh remove_link -> remove_detached_nodes,
        // network.rs:948).
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(12, 5, Some(&zid(0xBB)), Some(2), &[11]), // B -> A
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]), // A -> self, B
            ]),
        );
        assert_eq!(net.node_count(), 3, "self, A, B");

        let mut removed = net.remove_link(l);
        removed.sort();
        assert_eq!(
            removed,
            vec![zid(0xAA), zid(0xBB)],
            "dropping self--A detaches A and (transitively) B"
        );
        assert_eq!(net.node_count(), 1, "only self remains");
        assert!(net.get_idx(&zid(0xAA)).is_none());
        assert!(net.get_idx(&zid(0xBB)).is_none());
    }

    #[test]
    fn tree_accessors_tolerate_a_node_pruned_since_the_last_recompute() {
        // D2c coalesces the recompute, so a node can be pruned (remove_link /
        // ingest) AFTER compute_trees built a tree still referencing its
        // NodeIndex, BEFORE the next recompute runs. The accessors must use
        // node_weight (not the panicking index op): a dangling child is
        // skipped, a pruned destination yields no next hop. Never a panic.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let la = net.add_link(zid(0xAA), WhatAmI::Peer);
        let lc = net.add_link(zid(0xCC), WhatAmI::Peer);
        // A and C each advertise self back -> both are self's tree children.
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        net.ingest_linkstate_list(
            lc,
            list(vec![
                entry(20, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(21, 5, Some(&zid(0xCC)), Some(2), &[20]),
            ]),
        );
        net.compute_trees();
        let mut kids = net.tree_children_of(&zid(0x01));
        kids.sort();
        assert_eq!(
            kids,
            vec![zid(0xAA), zid(0xCC)],
            "A and C are both children"
        );

        // Drop A's link WITHOUT recomputing — A is pruned but the trees still
        // hold its now-dangling NodeIndex.
        let removed = net.remove_link(la);
        assert_eq!(removed, vec![zid(0xAA)], "leaf A is pruned");

        assert_eq!(
            net.tree_children_of(&zid(0x01)),
            vec![zid(0xCC)],
            "the pruned child A is skipped (not panicked on); C remains"
        );
        assert_eq!(
            net.directions_toward(&zid(0x01), &[zid(0xAA), zid(0xCC)]),
            vec![zid(0xCC)],
            "a pruned destination yields no direction (no next hop, no panic)"
        );
    }

    #[test]
    fn a_reused_node_index_does_not_alias_a_stale_tree_entry() {
        // F1 (session-review): StableUnGraph REUSES a freed index on the next
        // add_node, and the tree recompute is COALESCED (D2c), so between a
        // prune (which frees an index) and the next compute_trees a NEW node can
        // reuse that index. The `node_weight` accessor guard only catches a
        // still-absent index — it would resolve a REUSED one to the wrong live
        // node and misroute. remove_detached_nodes scrubs the freed indices from
        // the trees so no stale entry can alias the reused node.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let la = net.add_link(zid(0xAA), WhatAmI::Peer);
        // self -- A -- C: C is reachable only via A, so self's tree routes toward
        // C through A (directions[C] = A).
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(12, 5, Some(&zid(0xCC)), Some(2), &[11]), // C -> A
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]), // A -> self, C
            ]),
        );
        net.compute_trees();
        let c_idx = net.get_idx(&zid(0xCC)).expect("C present");
        assert_eq!(
            net.next_hop(&zid(0x01), &zid(0xCC)),
            Some(zid(0xAA)),
            "self routes toward C via A"
        );

        // Prune C (A re-advertises without it) — freeing C's index. NO recompute
        // (the coalesced D2c window).
        let changes = net.ingest_linkstate_list(
            la,
            list(vec![entry(11, 6, Some(&zid(0xAA)), Some(2), &[10])]),
        );
        assert_eq!(changes.removed, vec![zid(0xCC)]);

        // A new node D reuses C's freed StableGraph index.
        let d_idx = net.ensure_node(zid(0xDD));
        assert_eq!(d_idx, c_idx, "D reused C's freed index");

        // Without the scrub these would alias to C's stale entries: next_hop
        // would return C's old hop A, and tree_children_of(D) would return the
        // departed C's stale tree. The scrub makes both resolve to nothing.
        assert_eq!(
            net.next_hop(&zid(0x01), &zid(0xDD)),
            None,
            "no stale next hop toward the reused-index node D (not C's old hop A)"
        );
        assert!(
            net.tree_children_of(&zid(0xDD)).is_empty(),
            "D has no tree rooted at the reused index (not C's stale tree)"
        );
    }

    #[test]
    fn a_reintroduced_placeholder_re_floods_as_new() {
        // F3 (session-review): a node advertised as a link dest but not (or no
        // longer) in the graph is reintroduced as a placeholder; zenoh pushes it
        // into new_nodes so it re-floods onward (network.rs:763). It must appear
        // in changes.new even though it carries no own entry in this list.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        // A advertises self + B; B advertises A. The link learns psid 12 -> B.
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(12, 5, Some(&zid(0xBB)), Some(2), &[11]), // B -> A
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]), // A -> self, B
            ]),
        );
        // A drops B -> B detaches and is pruned (the link keeps the psid 12 -> B
        // mapping).
        net.ingest_linkstate_list(
            l,
            list(vec![entry(11, 6, Some(&zid(0xAA)), Some(2), &[10])]),
        );
        assert!(net.get_idx(&zid(0xBB)).is_none(), "B was pruned");
        // A re-advertises a link to B (psid 12 still mapped) with NO B entry: B
        // is reintroduced as a placeholder and re-floods as new.
        let changes = net.ingest_linkstate_list(
            l,
            list(vec![entry(11, 7, Some(&zid(0xAA)), Some(2), &[10, 12])]),
        );
        assert!(
            changes.new.contains(&zid(0xBB)),
            "the reintroduced placeholder B is reported in changes.new for re-flood"
        );
    }

    // ── c3c-3 D4 Details split (full-for-new / links-only-for-updated) ──

    #[test]
    fn build_linkstate_split_full_carries_the_zid_links_only_omits_it() {
        // D4: a NEW node re-floods full (zid + P flag); an UPDATED node
        // re-floods links-only (no zid, P clear) — the links/psid/sn survive so
        // the receiver applies the update against its existing psid->zid map.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        net.add_link(zid(0xAA), WhatAmI::Peer); // self advertises a link, so it has one
        let full = net
            .build_linkstate_split(&[zid(0x01)], &[]) // self as NEW
            .expect("within the bound");
        let links_only = net
            .build_linkstate_split(&[], &[zid(0x01)]) // self as UPDATED
            .expect("within the bound");
        let fe = &full.link_states[0];
        let le = &links_only.link_states[0];
        assert!(fe.zid.is_some(), "full carries the zid");
        assert_eq!(
            fe.options & 0x01,
            0x01,
            "full sets the P (zid-present) flag"
        );
        assert!(le.zid.is_none(), "links-only omits the zid");
        assert_eq!(le.options & 0x01, 0, "links-only clears the P flag");
        // identity + the links delta survive in both (the point of links-only).
        assert_eq!(fe.psid, le.psid);
        assert_eq!(fe.sn, le.sn);
        assert_eq!(fe.links_len, le.links_len, "links present in both variants");
    }

    #[test]
    fn build_link_added_delta_is_neighbour_zid_only_then_self_links_only() {
        // zenoh add_link's 2-entry delta to existing links: the NEW neighbour as
        // ZID-ONLY (zid present, NO links) first, then self LINKS-ONLY (no zid,
        // links present incl the neighbour). It is a delta -- NOT the full
        // topology -- so a third (unrelated) node is absent.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        net.add_link(zid(0x0C), WhatAmI::Peer); // an unrelated existing neighbour C
        net.add_link(zid(0x0B), WhatAmI::Peer); // the just-added neighbour B
        let delta = net
            .build_link_added_delta(&zid(0x0B))
            .expect("within the bound");
        assert_eq!(
            delta.link_states.len(),
            2,
            "exactly [neighbour, self] -- the unrelated node C is NOT re-sent"
        );
        let nb = &delta.link_states[0];
        let me = &delta.link_states[1];
        // neighbour B: zid-only.
        assert!(nb.zid.is_some(), "the neighbour entry carries its zid");
        assert_eq!(nb.options & 0x01, 0x01, "neighbour sets the P flag");
        assert_eq!(nb.links_len, 0, "the neighbour entry carries NO links");
        // self: links-only, referencing B by psid.
        assert!(me.zid.is_none(), "self omits its zid (links-only)");
        assert_eq!(me.options & 0x01, 0, "self clears the P flag");
        assert_eq!(me.psid, 0, "self is psid 0");
        assert!(
            me.links_len >= 1,
            "self's links-only entry advertises its links (incl the new B)"
        );
    }

    #[test]
    fn build_link_added_delta_resolves_at_the_receiver() {
        // The 2-entry add-delta's LOAD-BEARING claim (session-review coverage
        // gap): the receiver resolves self's links-only entry — which references
        // the NEW neighbour by psid — because the SAME list's zid-only neighbour
        // entry registered that psid->zid mapping. R is an EXISTING neighbour of A
        // (already mapped A via a bootstrap); A then gains C and sends R the delta,
        // so R must learn C AND resolve A's freshly-advertised link to C.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let mut r = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        a.add_link(zid(0x0B), WhatAmI::Peer); // A knows R
        let ra = r.add_link(zid(0x0A), WhatAmI::Peer); // R knows A
        r.ingest_linkstate_list(ra, a.build_linkstate_list().expect("within the bound")); // bootstrap: R maps A
        assert!(
            r.get_node(&zid(0x0A)).is_some(),
            "R mapped A from the bootstrap"
        );
        assert!(r.get_node(&zid(0x0C)).is_none(), "R does not know C yet");

        // A gains a NEW neighbour C -> the 2-entry delta to its existing link R.
        a.add_link(zid(0x0C), WhatAmI::Peer);
        let delta = a
            .build_link_added_delta(&zid(0x0C))
            .expect("within the bound");
        assert_eq!(delta.link_states.len(), 2, "[C zid-only, A links-only]");
        let changes = r.ingest_linkstate_list(ra, delta);

        // The zid-only entry taught R that C exists...
        assert!(
            r.get_node(&zid(0x0C)).is_some(),
            "R resolved C from the same-list zid-only entry"
        );
        assert!(changes.new.contains(&zid(0x0C)), "C is reported new to R");
        // ...and A's links-only entry resolved its link to C against the psid that
        // zid-only entry just registered — the cross-entry resolution that is the
        // whole point of the 2-entry delta.
        assert!(
            r.get_node(&zid(0x0A))
                .unwrap()
                .links
                .contains_key(&zid(0x0C)),
            "A's links-only entry resolved its A->C link via the same-list mapping"
        );
    }

    /// A gossip-shaped announcement about a third party: zid + locators, NO
    /// links — what a `peer_to_peer` subsystem actually puts on the wire. Built
    /// from real graphs rather than hand-rolled bytes so the entry SHAPE is the
    /// builder's output, not the test's opinion of it.
    fn gossip_announcement_about_a_third_party() -> (LinkstateListOwned, Zid) {
        let third = zid(0x0C);
        let mut t = LinkstateNetwork::new(third, WhatAmI::Peer);
        t.set_self_locators(vec!["tcp/127.0.0.1:7447".to_string()]);
        t.add_link(zid(0x0A), WhatAmI::Peer);
        let mut s = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let st = s.add_link(third, WhatAmI::Peer);
        s.ingest_linkstate_list(st, t.build_linkstate_list().expect("within the bound"));
        s.set_full_linkstate(false);
        (
            s.build_linkstate_gossip(&[third])
                .expect("within the bound"),
            third,
        )
    }

    #[test]
    fn gossip_ingest_keeps_a_links_less_node_the_linkstate_ingest_prunes() {
        // R311y431 — the whole difference between zenoh's two peer modes, on the
        // entry shape a gossip mesh actually sends. Under the LINKSTATE ingest
        // that node is reachable from nobody, so the trailing reachability GC
        // deletes the node the flood just introduced and the discovery is lost;
        // under the GOSSIP ingest there is no GC and it stands. Same list, same
        // receiver, one flag apart — which is what made a wz peer in a
        // default-configured zenoh subsystem see its sibling and forget it.
        let (list, third) = gossip_announcement_about_a_third_party();
        assert_eq!(list.link_states.len(), 1, "one zid-only entry");
        assert!(
            list.link_states[0].zid.is_some(),
            "the gossip entry carries the zid"
        );
        assert!(
            list.link_states[0].locators.is_some(),
            "the gossip entry carries the locators — without them it is not a dial candidate"
        );
        assert!(
            entry_links(&list.link_states[0]).is_empty(),
            "the gossip entry carries NO links; a gossip mesh advertises WHERE, not how-wired"
        );

        // GOSSIP receiver: the node stands and is reported for discovery.
        let mut gossip = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        gossip.set_full_linkstate(false);
        let g_link = gossip.add_link(zid(0x0A), WhatAmI::Peer);
        let (g_list, _) = gossip_announcement_about_a_third_party();
        let changes = gossip.ingest_linkstate_list(g_link, g_list);
        assert!(
            changes.new.contains(&third),
            "the gossip ingest must report the third party as NEW — that is what the \
             driver turns into a dial intent"
        );
        assert_eq!(
            gossip.node_locators(&third).map(<[String]>::len),
            Some(1),
            "...carrying the locators a dial needs"
        );
        assert!(
            changes.removed.is_empty(),
            "the gossip ingest prunes nothing; there are no edges to detach from"
        );

        // LINKSTATE receiver, the SAME announcement: the reachability GC eats it.
        let mut linkstate = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let l_link = linkstate.add_link(zid(0x0A), WhatAmI::Peer);
        let (l_list, _) = gossip_announcement_about_a_third_party();
        let changes = linkstate.ingest_linkstate_list(l_link, l_list);
        assert!(
            !changes.new.contains(&third),
            "the linkstate ingest must NOT report it — the prune drops it from `new`"
        );
        assert!(
            linkstate.get_node(&third).is_none(),
            "...and the node itself is gone from the graph"
        );
    }

    #[test]
    fn gossip_reflood_relays_direct_neighbours_only_unless_multihop() {
        // zenoh `network.rs:595` — without multihop a gossip node relays only its
        // OWN neighbours' announcements, which is what keeps gossip locator
        // knowledge one hop deep. The third party learned from a flood is NOT a
        // neighbour, so it is not relayed; flipping multihop admits it.
        let mut net = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        net.set_full_linkstate(false);
        let link = net.add_link(zid(0x0A), WhatAmI::Peer);
        let (list, third) = gossip_announcement_about_a_third_party();
        net.ingest_linkstate_list(link, list);

        assert!(
            net.gossip_reflood_admits(&zid(0x0A)),
            "a DIRECT neighbour's announcement is relayed"
        );
        assert!(
            !net.gossip_reflood_admits(&third),
            "a node learned from a flood is not relayed without multihop"
        );
        net.set_gossip_multihop(true);
        assert!(
            net.gossip_reflood_admits(&third),
            "multihop relays every node's announcement"
        );
    }

    #[test]
    fn link_added_delta_resolves_regardless_of_entry_order() {
        // The docstring claims the two-pass ingest tolerates either entry order
        // (it lists neighbour-first only to match zenoh). Prove it: feed the SAME
        // delta with its entries REVERSED (self links-only FIRST, then C zid-only)
        // and the receiver must still resolve C and A's A->C link.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let mut r = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        a.add_link(zid(0x0B), WhatAmI::Peer);
        let ra = r.add_link(zid(0x0A), WhatAmI::Peer);
        r.ingest_linkstate_list(ra, a.build_linkstate_list().expect("within the bound"));
        a.add_link(zid(0x0C), WhatAmI::Peer);

        let mut reversed = a
            .build_link_added_delta(&zid(0x0C))
            .expect("within the bound")
            .link_states
            .into_inner()
            .into_vec();
        reversed.reverse(); // self links-only now precedes C zid-only
        r.ingest_linkstate_list(ra, list(reversed));

        assert!(
            r.get_node(&zid(0x0C)).is_some(),
            "C resolved even though its zid-only entry came AFTER self's links entry"
        );
        assert!(
            r.get_node(&zid(0x0A))
                .unwrap()
                .links
                .contains_key(&zid(0x0C)),
            "A->C resolved regardless of entry order (two-pass ingest)"
        );
    }

    #[test]
    fn a_links_only_reflood_resolves_against_the_prior_full_mapping() {
        // The D4 round-trip: B first ingests A's FULL flood (registering A's
        // psid->zid), then ingests A's links-only re-advertise (no zid) and
        // resolves A from that earlier mapping — applying the newer sn, no drop.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let _la = a.add_link(zid(0x0B), WhatAmI::Peer);
        let lb = b.add_link(zid(0x0A), WhatAmI::Peer);

        b.ingest_linkstate_list(lb, a.build_linkstate_list().expect("within the bound")); // A full -> B maps A
        assert!(
            b.get_idx(&zid(0x0A)).is_some(),
            "B mapped A from the full flood"
        );
        let sn_before = b.get_node(&zid(0x0A)).unwrap().sn;

        a.add_link(zid(0x0C), WhatAmI::Peer); // bumps A's sn so the re-advertise is newer
        let links_only = a
            .build_linkstate_split(&[], &[zid(0x0A)])
            .expect("within the bound");
        assert!(
            links_only.link_states[0].zid.is_none(),
            "A's re-flood omits its zid (links-only)"
        );

        let changes = b.ingest_linkstate_list(lb, links_only);
        assert_eq!(
            changes.updated,
            vec![zid(0x0A)],
            "B resolved the zid-less entry to A and recorded an update"
        );
        assert!(changes.new.is_empty(), "A was already known, so not `new`");
        assert!(
            b.get_node(&zid(0x0A)).unwrap().sn > sn_before,
            "B applied the newer sn from the links-only re-advertise"
        );
    }

    #[test]
    fn a_links_only_entry_for_an_unmapped_psid_is_dropped() {
        // The D4 SAFETY boundary (session-review): a links-only re-flood (zid
        // omitted) is valid ONLY against a prior full mapping. An entry with no
        // zid whose psid the link never learned must be DROPPED — never admitted
        // with a guessed identity. (Also path-covers the E2 unresolvable-psid
        // error log in convert.)
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0x07), WhatAmI::Peer);
        let links_only_unmapped = LinkstateOwned {
            options: 0, // P clear -> no zid (links-only)
            psid: 50,   // never mapped on this link
            sn: 5,
            zid_len: Default::default(),
            zid: Default::default(),
            whatami: Some(2).into(),
            num_locators: Default::default(),
            locators: Default::default(),
            links_len: 0,
            options_h: LinkstateOptionsH::NotH {
                links: Bounded::default(),
            },
        };
        let changes = net.ingest_linkstate_list(l, list(vec![links_only_unmapped]));
        assert!(
            changes.new.is_empty() && changes.updated.is_empty(),
            "an unmapped links-only entry is dropped, not admitted"
        );
        assert_eq!(
            net.node_count(),
            2,
            "only self + the link peer 0x07; the zid-less unmapped node never entered the graph"
        );
    }

    /// Independently recompute the default-weight jittered edge weight the
    /// way zenoh does — hashing the 16-byte zero-padded zids. Used to pin
    /// that `update_edge` pads (not trims); a trimmed-bytes hash would
    /// produce a different value and fail the assertion below.
    fn expected_default_edge_weight(a: &Zid, b: &Zid) -> f64 {
        use std::hash::Hasher;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let (lo, hi) = if a > b { (b, a) } else { (a, b) };
        h.write(&lo.le16());
        h.write(&hi.le16());
        let jitter = 1.0 + 0.01 * ((h.finish() as u32) as f64 / u32::MAX as f64);
        LinkEdgeWeight::DEFAULT as f64 * jitter
    }

    #[test]
    fn edge_jitter_hashes_16_byte_padded_zid() {
        // a mutual edge between two SHORT (4-byte) zids; the jitter must hash
        // the 16-byte zero-padded form (zenoh's to_le_bytes), so wz agrees
        // with zenohd on equal-cost tie-breaks.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let l = net.add_link(zid(0xAA), WhatAmI::Peer);
        net.ingest_linkstate_list(
            l,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        let w = net
            .edge_weight(&zid(0x01), &zid(0xAA))
            .expect("edge present");
        let expected = expected_default_edge_weight(&zid(0x01), &zid(0xAA));
        assert!(
            (w - expected).abs() < 1e-9,
            "edge weight {w} must match the 16-byte-padded jitter {expected}"
        );
    }

    #[test]
    fn spanning_tree_is_acyclic_on_a_triangle() {
        // self -- A, self -- B, A -- B (a 3-cycle). self's own tree must be
        // acyclic: A and B are both direct children; the A-B edge is unused.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let la = net.add_link(zid(0xAA), WhatAmI::Peer);
        let lb = net.add_link(zid(0xBB), WhatAmI::Peer);
        // A floods (its link): teach self/A/B zids, A links to self + B.
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(12, 0, Some(&zid(0xBB)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10, 12]),
            ]),
        );
        // B floods (its own link): B links to self + A.
        net.ingest_linkstate_list(
            lb,
            list(vec![
                entry(20, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(21, 0, Some(&zid(0xAA)), Some(2), &[]),
                entry(22, 5, Some(&zid(0xBB)), Some(2), &[20, 21]),
            ]),
        );
        net.compute_trees();
        assert_eq!(net.edge_count(), 3, "triangle has 3 edges (the cycle)");
        let mut children = net.tree_children_of(&zid(0x01));
        children.sort();
        assert_eq!(
            children,
            vec![zid(0xAA), zid(0xBB)],
            "both neighbours are direct children; the tree does not use A-B"
        );
        assert_eq!(net.next_hop(&zid(0x01), &zid(0xAA)), Some(zid(0xAA)));
        assert_eq!(net.next_hop(&zid(0x01), &zid(0xBB)), Some(zid(0xBB)));
    }

    #[test]
    fn directions_toward_splits_and_dedups_by_subtree() {
        // self -- A, self -- B, B -- D (D behind B). In self's own tree A and
        // B are direct children; D is reached via B. The subscription filter:
        //  - [A, D]  -> {A, B}  (two distinct subtrees, no dedup)
        //  - [B, D]  -> {B}     (both via child B -> deduped to one)
        //  - [D]     -> {B}     (forward only down B's subtree, NOT to A)
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let la = net.add_link(zid(0xAA), WhatAmI::Peer);
        let lb = net.add_link(zid(0xBB), WhatAmI::Peer);
        // A floods: teach self/A zids, A links self -> edge self<->A.
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0xAA)), Some(2), &[10]),
            ]),
        );
        // B floods: teach self/B/D zids; B links self + D -> edges self<->B,
        // B<->D (D's own link advertised next pass).
        net.ingest_linkstate_list(
            lb,
            list(vec![
                entry(20, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(22, 0, Some(&zid(0xDD)), Some(2), &[]),
                entry(21, 5, Some(&zid(0xBB)), Some(2), &[20, 22]),
            ]),
        );
        net.ingest_linkstate_list(
            lb,
            list(vec![entry(22, 5, Some(&zid(0xDD)), Some(2), &[21])]),
        );
        net.compute_trees();

        let mut split = net.directions_toward(&zid(0x01), &[zid(0xAA), zid(0xDD)]);
        split.sort();
        assert_eq!(
            split,
            vec![zid(0xAA), zid(0xBB)],
            "A direct + D via B -> two distinct directions"
        );
        assert_eq!(
            net.directions_toward(&zid(0x01), &[zid(0xBB), zid(0xDD)]),
            vec![zid(0xBB)],
            "B and D-behind-B collapse to the single child B"
        );
        assert_eq!(
            net.directions_toward(&zid(0x01), &[zid(0xDD)]),
            vec![zid(0xBB)],
            "interest only behind B -> forward down B's subtree, not to A"
        );
        assert!(
            net.directions_toward(&zid(0x01), &[]).is_empty(),
            "no interested peers -> no outbound children"
        );
        assert!(
            net.directions_toward(&zid(0x01), &[zid(0xFF)]).is_empty(),
            "an unknown / unreachable dest contributes no direction"
        );
    }

    #[test]
    fn directions_toward_follows_a_non_self_source_tree() {
        // Line A -- self -- C -- E. A Push SOURCED at A floods along A's tree,
        // in which self's children are C (toward C and E). The filter on A's
        // tree for interest {C, E} must pick child C once (E is behind C);
        // interest in the source A itself resolves to the UPSTREAM (parent)
        // direction, which forward_push's inbound-face exclusion suppresses.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let la = net.add_link(zid(0x0A), WhatAmI::Peer);
        let lc = net.add_link(zid(0x0C), WhatAmI::Peer);
        // A floods: A links self -> edge A<->self.
        net.ingest_linkstate_list(
            la,
            list(vec![
                entry(10, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(11, 5, Some(&zid(0x0A)), Some(2), &[10]),
            ]),
        );
        // C floods: teach self/C/E zids; C links self + E; E links C.
        net.ingest_linkstate_list(
            lc,
            list(vec![
                entry(20, 0, Some(&zid(0x01)), Some(2), &[]),
                entry(22, 0, Some(&zid(0x0E)), Some(2), &[]),
                entry(21, 5, Some(&zid(0x0C)), Some(2), &[20, 22]),
            ]),
        );
        net.ingest_linkstate_list(
            lc,
            list(vec![entry(22, 5, Some(&zid(0x0E)), Some(2), &[21])]),
        );
        net.compute_trees();

        assert_eq!(
            net.directions_toward(&zid(0x0A), &[zid(0x0C), zid(0x0E)]),
            vec![zid(0x0C)],
            "in A's tree, interest in C and E-behind-C both route via child C"
        );
        assert_eq!(
            net.directions_toward(&zid(0x0A), &[zid(0x0A)]),
            vec![zid(0x0A)],
            "interest in the source resolves to the upstream (parent) direction \
             (zenoh directions[source]=parent); forward_push's inbound-face \
             exclusion is what suppresses sending it back"
        );
    }

    // ── c3b TX: build_linkstate_list + cross-peer convergence ───────

    #[test]
    fn two_peers_converge_via_build_then_ingest() {
        // A and B are directly linked. Each builds its own link-state list
        // (the TX path) and the other ingests it (the RX path); both must
        // learn the A<->B edge from the round-trip — the real mesh property.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let la_b = a.add_link(zid(0x0B), WhatAmI::Peer);
        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Peer);

        // Two flood rounds (linkstate is idempotent under re-flood).
        for _ in 0..2 {
            let a_msg = a.build_linkstate_list().expect("within the bound");
            b.ingest_linkstate_list(lb_a, a_msg);
            let b_msg = b.build_linkstate_list().expect("within the bound");
            a.ingest_linkstate_list(la_b, b_msg);
        }
        a.compute_trees();
        b.compute_trees();

        assert!(
            a.edge_weight(&zid(0x0A), &zid(0x0B)).is_some(),
            "A learned the A<->B edge"
        );
        assert!(
            b.edge_weight(&zid(0x0A), &zid(0x0B)).is_some(),
            "B learned the A<->B edge"
        );
        assert_eq!(a.next_hop(&zid(0x0A), &zid(0x0B)), Some(zid(0x0B)));
        assert_eq!(b.next_hop(&zid(0x0B), &zid(0x0A)), Some(zid(0x0A)));
    }

    #[test]
    fn topology_propagates_transitively_over_a_line() {
        // Line A -- B -- C. A has NO direct link to C; it must learn C from
        // B's flood (B advertises its C link + C's node), then route to C
        // through B — multi-hop topology propagation over build/ingest.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let la_b = a.add_link(zid(0x0B), WhatAmI::Peer);
        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Peer);
        let lb_c = b.add_link(zid(0x0C), WhatAmI::Peer);
        let mut c = LinkstateNetwork::new(zid(0x0C), WhatAmI::Peer);
        let lc_b = c.add_link(zid(0x0B), WhatAmI::Peer);

        // Flood until converged: neighbours feed B, then B feeds the far ends.
        for _ in 0..3 {
            let c_msg = c.build_linkstate_list().expect("within the bound");
            b.ingest_linkstate_list(lb_c, c_msg);
            let a_msg = a.build_linkstate_list().expect("within the bound");
            b.ingest_linkstate_list(lb_a, a_msg);
            let b_to_a = b.build_linkstate_list().expect("within the bound");
            a.ingest_linkstate_list(la_b, b_to_a);
            let b_to_c = b.build_linkstate_list().expect("within the bound");
            c.ingest_linkstate_list(lc_b, b_to_c);
        }
        a.compute_trees();

        assert!(
            a.get_node(&zid(0x0C)).is_some(),
            "A learned C transitively via B's flood"
        );
        assert_eq!(
            a.next_hop(&zid(0x0A), &zid(0x0C)),
            Some(zid(0x0B)),
            "A routes to C through B"
        );
    }

    #[test]
    fn full_flood_carries_self_locators_into_the_neighbour_graph() {
        // The locator data round-trip: A advertises its dial locators on its
        // full flood (the FULL form carries the `L` field), and B ingests them
        // into A's node — the discovery data a gossip/autoconnect consumer
        // reads. Mutation guard: if make_link_state stops emitting locators OR
        // process_linkstates stops ingesting them, node_locators(A) is None and
        // this fails.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        a.set_self_locators(vec!["tcp/10.0.0.10:7447".to_string()]);
        a.add_link(zid(0x0B), WhatAmI::Peer);
        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Peer);

        b.ingest_linkstate_list(lb_a, a.build_linkstate_list().expect("within the bound"));

        assert_eq!(
            b.node_locators(&zid(0x0A)),
            Some(["tcp/10.0.0.10:7447".to_string()].as_slice()),
            "B learned A's advertised locators from the full flood"
        );
        // Control: B announced no self locators, so its own node carries none —
        // the L field is omitted, not emitted empty.
        assert_eq!(b.node_locators(&zid(0x0B)), None);
    }

    #[test]
    fn a_full_flood_rides_a_direct_neighbours_locators_but_withholds_a_distant_nodes() {
        // zenoh's per-source `propagate_locators` gate (gossip.rs:281): when S
        // re-floods its topology it advertises a DIRECT neighbour's locators but
        // WITHHOLDS a distant (multihop) node's — reachability data travels one
        // hop. A receiver therefore learns the neighbour's dial addresses through
        // S, not the distant node's (it learns those from the distant node's own
        // neighbour). The non-multihop gossip default.
        let mut s = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link_n = s.add_link(zid(0x20), WhatAmI::Peer); // S — N (direct)
                                                           // N (psid 10) advertises its locators + a link to D; D (psid 11)
                                                           // advertises its own locators + a link back to N. Ingest is ungated, so
                                                           // S stores both.
        s.ingest_linkstate_list(
            link_n,
            list(vec![
                entry_with_locators(
                    10,
                    5,
                    Some(&zid(0x20)),
                    Some(2),
                    &[11],
                    &["tcp/10.0.0.20:7447"],
                ),
                entry_with_locators(
                    11,
                    5,
                    Some(&zid(0x30)),
                    Some(2),
                    &[10],
                    &["tcp/10.0.0.30:7447"],
                ),
            ]),
        );
        assert!(
            s.node_locators(&zid(0x20)).is_some(),
            "S ingested N's locators"
        );
        assert!(
            s.node_locators(&zid(0x30)).is_some(),
            "S ingested D's locators"
        );

        // A fresh receiver R links to S and ingests S's full re-flood.
        let mut r = LinkstateNetwork::new(zid(0x02), WhatAmI::Peer);
        let link_s = r.add_link(zid(0x01), WhatAmI::Peer);
        r.ingest_linkstate_list(link_s, s.build_linkstate_list().expect("within the bound"));

        assert!(
            r.node_locators(&zid(0x20)).is_some(),
            "S advertised its direct neighbour N's locators",
        );
        assert_eq!(
            r.node_locators(&zid(0x30)),
            None,
            "S withheld the distant node D's locators (the per-source gate)",
        );
    }

    #[test]
    fn gossip_multihop_rides_even_a_distant_nodes_locators() {
        // With gossip_multihop set (zenoh `scouting.gossip.multihop`), the
        // per-source gate admits EVERY node, so S re-advertises even a distant
        // node D's locators — the opposite of the non-multihop default. Same
        // S — N — D topology as the sibling test; only the flag differs.
        let mut s = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        s.set_gossip_multihop(true);
        let link_n = s.add_link(zid(0x20), WhatAmI::Peer);
        s.ingest_linkstate_list(
            link_n,
            list(vec![
                entry_with_locators(
                    10,
                    5,
                    Some(&zid(0x20)),
                    Some(2),
                    &[11],
                    &["tcp/10.0.0.20:7447"],
                ),
                entry_with_locators(
                    11,
                    5,
                    Some(&zid(0x30)),
                    Some(2),
                    &[10],
                    &["tcp/10.0.0.30:7447"],
                ),
            ]),
        );
        let mut r = LinkstateNetwork::new(zid(0x02), WhatAmI::Peer);
        let link_s = r.add_link(zid(0x01), WhatAmI::Peer);
        r.ingest_linkstate_list(link_s, s.build_linkstate_list().expect("within the bound"));
        assert!(
            r.node_locators(&zid(0x30)).is_some(),
            "multihop gossip advertises even a distant node's locators",
        );
    }

    #[test]
    fn a_links_only_update_preserves_previously_learned_locators() {
        // preserve-on-None (zenoh network.rs:714-715): once a node's locators
        // are learned, a later links-only re-advertisement (no `L` field) must
        // KEEP them, not wipe them — otherwise every D4 links-only delta would
        // erase the discovery data.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // 0x07 relays 0xAA; 0xAA first advertises locators (full entry, L set).
        net.ingest_linkstate_list(
            link,
            list(vec![
                entry_with_locators(
                    10,
                    5,
                    Some(&zid(0xAA)),
                    Some(2),
                    &[],
                    &["tcp/192.0.2.1:7447"],
                ),
                relay(1, &[10]),
            ]),
        );
        assert_eq!(
            net.node_locators(&zid(0xAA)),
            Some(["tcp/192.0.2.1:7447".to_string()].as_slice()),
            "0xAA's locators were ingested"
        );
        // 0xAA re-advertises with a NEWER sn but NO L field (a links-only
        // update): its locators survive.
        net.ingest_linkstate_list(
            link,
            list(vec![entry(10, 6, Some(&zid(0xAA)), Some(2), &[])]),
        );
        assert_eq!(
            net.get_node(&zid(0xAA)).unwrap().sn,
            6,
            "the newer sn was applied (the entry was not stale-gated)"
        );
        assert_eq!(
            net.node_locators(&zid(0xAA)),
            Some(["tcp/192.0.2.1:7447".to_string()].as_slice()),
            "a links-only (no-L) re-advertisement preserves the locators"
        );
    }

    #[test]
    fn an_over_long_locator_is_dropped_at_the_tx_boundary() {
        // A locator past what a wz node decodes (MAX_DECODED_LOCATOR_LEN) is refused
        // by a no-alloc wz peer's decode, so the TX projection drops it (the same
        // host-validation obligation as the oversized-zid drop) while the
        // valid sibling still rides.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        let ok = "tcp/10.0.0.10:7447".to_string();
        let too_long = format!("tcp/[{}]:7447", "f".repeat(200));
        assert!(too_long.len() > MAX_DECODED_LOCATOR_LEN);
        a.set_self_locators(vec![ok.clone(), too_long]);
        a.add_link(zid(0x0B), WhatAmI::Peer);
        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Peer);

        b.ingest_linkstate_list(lb_a, a.build_linkstate_list().expect("within the bound"));

        assert_eq!(
            b.node_locators(&zid(0x0A)),
            Some([ok].as_slice()),
            "the valid locator rode; the over-128 one was dropped at TX"
        );
    }

    #[test]
    fn locators_survive_a_full_wire_encode_decode_round_trip() {
        // The load-bearing claim is "link-states carry the L field ON THE WIRE".
        // The other locator tests build->ingest owned structs in memory and
        // never touch bytes, so they would still pass if make_link_state set
        // `locators: Some(..)` with OPT_L clear or a wrong num_locators — a real
        // peer's decode gates `locators` on OPT_L (codec linkstate.rs). This
        // drives the FULL path: build -> ENCODE to bytes -> DECODE -> ingest, so
        // OPT_L / num_locators / the locator bytes must all be self-consistent
        // for the locators to survive.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        a.set_self_locators(vec!["tcp/10.0.0.10:7447".to_string()]);
        a.add_link(zid(0x0B), WhatAmI::Peer);

        // TX: build A's full link-state list, then ENCODE it to wire bytes.
        let wire = a
            .build_linkstate_list()
            .expect("within the bound")
            .encode_to_vec();

        // RX: decode the bytes back (the real peer path), then ingest on B.
        let decoded = read_back(&wire);

        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Peer);
        b.ingest_linkstate_list(lb_a, decoded);

        assert_eq!(
            b.node_locators(&zid(0x0A)),
            Some(["tcp/10.0.0.10:7447".to_string()].as_slice()),
            "A's locators survived encode->decode->ingest (OPT_L + num_locators consistent)"
        );
    }

    // ── R2878 (open-debt item 751, step 4): the G (region-gateway) bit ──

    /// `e` with the G bit set, as a south-bound node advertises itself.
    fn gateway(mut e: LinkstateOwned) -> LinkstateOwned {
        e.options |= OPT_G;
        e
    }

    /// Build -> encode -> decode -> ingest: a south-bound net's self entry
    /// carries G on the wire as byte bit 4, and the receiver records it.
    #[test]
    fn a_south_bound_net_advertises_g_and_the_receiver_records_it() {
        let mut north = LinkstateNetwork::new(zid(0x0A), WhatAmI::Router);
        north.add_link(zid(0x0B), WhatAmI::Peer);
        assert!(
            north
                .build_linkstate_list()
                .expect("within the bound")
                .link_states
                .iter()
                .all(|e| !e.g()),
            "`new` is the north-bound net: no entry carries G"
        );

        let mut a = LinkstateNetwork::new_in_region(zid(0x0A), WhatAmI::Router, true);
        assert_eq!(
            a.get_node(&zid(0x0A)).unwrap().sn,
            1,
            "seeded at sn 1, as the pin's self node"
        );
        a.add_link(zid(0x0B), WhatAmI::Peer);
        let wire = a
            .build_linkstate_list()
            .expect("within the bound")
            .encode_to_vec();
        let decoded = read_back(&wire);
        let own = decoded
            .link_states
            .iter()
            .find(|e| e.psid == 0)
            .expect("A's own entry is psid 0");
        assert_eq!(own.options & 0x10, 0x10, "G is bit 4 of the options byte");
        assert!(
            decoded
                .link_states
                .iter()
                .filter(|e| e.psid != 0)
                .all(|e| !e.g()),
            "only self is a gateway here, so no other entry carries G"
        );

        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Router);
        b.ingest_linkstate_list(lb_a, decoded);
        assert!(
            b.get_node(&zid(0x0A)).unwrap().is_gateway,
            "B recorded A as a gateway"
        );
        assert!(
            !b.get_node(&zid(0x0B)).unwrap().is_gateway,
            "and not itself"
        );
        assert_eq!(b.gateways(), vec![zid(0x0A)]);
    }

    /// Every form of a gateway's entry carries G, a relayed one included: the
    /// pin reads the bit off the node, not off the entry's details.
    #[test]
    fn every_form_of_a_gateways_entry_carries_g() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        net.ingest_linkstate_list(
            link,
            list(vec![
                gateway(entry(10, 5, Some(&zid(0xAA)), Some(1), &[])),
                relay(1, &[10]),
            ]),
        );
        let full = net
            .build_linkstate_split(&[zid(0xAA)], &[])
            .expect("within the bound");
        let links_only = net
            .build_linkstate_split(&[], &[zid(0xAA)])
            .expect("within the bound");
        let gossip = net
            .build_linkstate_gossip(&[zid(0xAA), zid(0x07)])
            .expect("within the bound");
        assert!(full.link_states[0].g(), "full");
        assert!(links_only.link_states[0].g(), "links-only");
        assert!(gossip.link_states[0].g(), "node-only (gossip)");
        assert!(
            !gossip.link_states[1].g(),
            "a non-gateway relay does not carry it"
        );
    }

    /// The linkstate ingest restates the bit on every newer state, so a
    /// cleared bit clears it; a stale state changes nothing.
    #[test]
    fn a_newer_link_state_restates_the_gateway_bit() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[10]),
                gateway(entry(10, 5, Some(&zid(0xAA)), Some(1), &[])),
            ]),
        );
        assert!(
            net.get_node(&zid(0xAA)).unwrap().is_gateway,
            "inserted with G"
        );

        net.ingest_linkstate_list(link, list(vec![entry(10, 5, None, None, &[])]));
        assert!(
            net.get_node(&zid(0xAA)).unwrap().is_gateway,
            "a same-sn state is stale: the bit it lacks is not applied"
        );

        net.ingest_linkstate_list(link, list(vec![entry(10, 6, None, None, &[])]));
        assert!(
            !net.get_node(&zid(0xAA)).unwrap().is_gateway,
            "a newer state without G clears it"
        );
        assert!(net.gateways().is_empty());
    }

    /// The gossip ingest takes the bit when it INSERTS a node and never on an
    /// update, as the pin's `process_singlehop_gossip_linkstate` does — a
    /// mirror, not a choice; the linkstate ingest above restates it.
    #[test]
    fn the_gossip_ingest_takes_the_gateway_bit_on_insert_only() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        net.set_full_linkstate(false);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        net.ingest_linkstate_list(
            link,
            list(vec![gateway(entry(10, 5, Some(&zid(0xAA)), Some(1), &[]))]),
        );
        assert!(
            net.get_node(&zid(0xAA)).unwrap().is_gateway,
            "inserted with G"
        );
        net.ingest_linkstate_list(link, list(vec![entry(10, 6, None, None, &[])]));
        let node = net.get_node(&zid(0xAA)).unwrap();
        assert_eq!(node.sn, 6, "the newer state was applied");
        assert!(
            node.is_gateway,
            "but the gossip update does not touch the bit"
        );

        net.ingest_linkstate_list(
            link,
            list(vec![gateway(entry(11, 1, Some(&zid(0xBB)), Some(2), &[]))]),
        );
        net.ingest_linkstate_list(
            link,
            list(vec![gateway(entry(12, 1, Some(&zid(0xCC)), Some(2), &[]))]),
        );
        let mut gws = net.gateways();
        gws.sort_by_key(|z| z.as_slice().to_vec());
        assert_eq!(gws, vec![zid(0xAA), zid(0xBB), zid(0xCC)]);
    }

    /// `gateways_of` reads the links a node ADVERTISED and keeps only the
    /// gateways among them; an unknown node has no answer.
    #[test]
    fn gateways_of_is_the_gateways_a_node_advertises_a_link_to() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Router);
        let link = net.add_link(zid(0x07), WhatAmI::Router);
        // 0xAA and 0xBB are gateways; 0xCC links to 0xAA and to the non-gateway
        // relay 0x07, not to 0xBB.
        net.ingest_linkstate_list(
            link,
            list(vec![
                relay(1, &[10, 11, 12]),
                gateway(entry(10, 1, Some(&zid(0xAA)), Some(1), &[7, 12])),
                gateway(entry(11, 1, Some(&zid(0xBB)), Some(1), &[7])),
                entry(12, 1, Some(&zid(0xCC)), Some(2), &[7, 10]),
            ]),
        );
        assert_eq!(net.gateways_of(&zid(0xCC)), Some(vec![zid(0xAA)]));
        assert_eq!(
            net.gateways_of(&zid(0xBB)),
            Some(vec![]),
            "a gateway linked to no gateway has none"
        );
        assert_eq!(
            net.gateways_of(&zid(0xEE)),
            None,
            "an unknown node has no answer"
        );
    }

    /// What a neighbour says of a node it knows carries the node's sn and none of its links, and
    /// it must not stop the node's OWN entry of that sn from naming them. A router hears of a
    /// peer from another peer before the peer's face and entry reach it, in an order that follows
    /// how two handshakes interleave; with the pin's sn gate alone the entry that carries the
    /// links is then ignored, `gateways_of` answers none for good, and the inter-region filter
    /// lets every gateway of the region carry the data instead of the primary.
    #[test]
    fn a_nodes_own_entry_of_the_same_sn_names_the_links_a_neighbours_hearsay_left_out() {
        let mut net = LinkstateNetwork::new_in_region(zid(0x01), WhatAmI::Router, true);
        net.set_full_linkstate(false);
        let hearsay_link = net.add_link(zid(0x07), WhatAmI::Peer);
        // Peer 0x07 tells of the gateway 0xAA and of the peer 0xD0, whose sn it knows is 5 and
        // whose links it does not say.
        net.ingest_linkstate_list(
            hearsay_link,
            list(vec![
                gateway(entry(10, 1, Some(&zid(0xAA)), Some(1), &[])),
                entry(12, 5, Some(&zid(0xD0)), Some(1), &[]),
            ]),
        );
        // Only now does 0xD0's own face come up, and its own entry arrive: the same sn, with the
        // link it holds to the gateway.
        let own_link = net.add_link(zid(0xD0), WhatAmI::Peer);
        let own = || {
            list(vec![
                entry(20, 5, Some(&zid(0xD0)), Some(1), &[11]),
                gateway(entry(11, 1, Some(&zid(0xAA)), Some(1), &[])),
            ])
        };
        let changes = net.ingest_linkstate_list(own_link, own());
        assert_eq!(
            net.gateways_of(&zid(0xD0)),
            Some(vec![zid(0xAA)]),
            "the entry that names the links is taken"
        );
        assert!(
            changes.updated.contains(&zid(0xD0)),
            "and it is a change like any other: {changes:?}"
        );

        // Once the node has its links the pin's gate is the whole rule again: the same entry
        // twice changes nothing, so two nodes that announce each other do not do it forever,
        // and an entry of that sn that names no links wipes none.
        let again = net.ingest_linkstate_list(own_link, own());
        assert!(
            again.new.is_empty() && again.updated.is_empty(),
            "an entry of the same sn is stale once the links are held: {again:?}"
        );
        net.ingest_linkstate_list(
            hearsay_link,
            list(vec![entry(12, 5, Some(&zid(0xD0)), Some(1), &[])]),
        );
        assert_eq!(
            net.gateways_of(&zid(0xD0)),
            Some(vec![zid(0xAA)]),
            "hearsay of the same sn leaves the links alone"
        );
    }

    /// The same, for a node that already holds the links of an earlier sn: the node links a
    /// second gateway (its sn rises), a neighbour's hearsay of the new sn reaches the net before
    /// the node's own entry, and the entry that names the second gateway must still be taken, or
    /// the net keeps the first gateway alone and two gateways of the region both believe they
    /// are the primary.
    #[test]
    fn a_nodes_own_entry_adds_the_link_that_hearsay_of_its_sn_overtook() {
        let mut net = LinkstateNetwork::new_in_region(zid(0x01), WhatAmI::Router, true);
        net.set_full_linkstate(false);
        let hearsay_link = net.add_link(zid(0x07), WhatAmI::Peer);
        let own_link = net.add_link(zid(0xD0), WhatAmI::Peer);
        // The node's own entry of sn 5 names the gateway 0xAA.
        net.ingest_linkstate_list(
            own_link,
            list(vec![
                entry(20, 5, Some(&zid(0xD0)), Some(1), &[11]),
                gateway(entry(11, 1, Some(&zid(0xAA)), Some(1), &[])),
            ]),
        );
        assert_eq!(net.gateways_of(&zid(0xD0)), Some(vec![zid(0xAA)]));

        // It links the gateway 0xBB too, at sn 6, and hearsay of sn 6 gets here first.
        net.ingest_linkstate_list(
            hearsay_link,
            list(vec![
                gateway(entry(13, 1, Some(&zid(0xBB)), Some(1), &[])),
                entry(12, 6, Some(&zid(0xD0)), Some(1), &[]),
            ]),
        );
        assert_eq!(
            net.gateways_of(&zid(0xD0)),
            Some(vec![zid(0xAA)]),
            "hearsay names no links and leaves the ones it knew"
        );
        net.ingest_linkstate_list(
            own_link,
            list(vec![
                entry(20, 6, Some(&zid(0xD0)), Some(1), &[11, 13]),
                gateway(entry(11, 1, Some(&zid(0xAA)), Some(1), &[])),
                gateway(entry(13, 1, Some(&zid(0xBB)), Some(1), &[])),
            ]),
        );
        let mut gateways = net.gateways_of(&zid(0xD0)).expect("the node is known");
        gateways.sort_by_key(|z| z.as_slice().to_vec());
        assert_eq!(
            gateways,
            vec![zid(0xAA), zid(0xBB)],
            "the node's own entry of sn 6 names both"
        );
    }

    #[test]
    fn an_oversized_zid_never_reaches_the_ingest() {
        // A 17-byte zid exceeds ZENOHID_MAX_SIZE, which is the bound of the
        // codec's `zid` field: an entry cannot hold one (`from_slice` refuses it
        // as `LengthOutOfRange`), and a frame that carries one is refused by its
        // decode the same way, so the zenoh decode-time check holds before the
        // ingest and the later build re-encode stays infallible.
        let big = vec![0xAB_u8; ZENOHID_MAX_SIZE + 1];
        let held: Result<Bounded<sce_forge_runtime::codec::GrowBytes, ZENOHID_MAX_SIZE>, _> =
            Bounded::from_slice(&big);
        assert_eq!(
            held.err(),
            Some(CodecError::LengthOutOfRange),
            "an entry cannot hold an oversized zid"
        );

        // options P, psid 11, sn 5, zid_len 17 and its bytes, links_len 0.
        let mut wire = vec![OPT_P, 11, 5, big.len() as u8];
        wire.extend_from_slice(&big);
        wire.push(0);
        assert_eq!(
            wz_codecs::lent::Linkstate::decode(&mut SceCursor::new(&wire)).err(),
            Some(CodecError::LengthOutOfRange),
            "a frame carrying an oversized zid is refused at decode"
        );
    }

    #[test]
    fn ingest_drops_entry_with_all_zero_zid() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let link = net.add_link(zid(0x07), WhatAmI::Peer);
        // An all-zero (or empty) wire zid has no significant bytes — zenoh's
        // u128-backed ZenohIdProto reports it as size 0 and rejects it at decode;
        // the validating Zid::try_from drops the entry here. This closes the gap
        // the old length-only guard left: an all-zero / empty zid passed the
        // `> MAX` check and reached the graph as a zero identity.
        let zeros = vec![0u8; 4];
        let zero_zid = LinkstateOwned {
            options: 0,
            psid: 11,
            sn: 5,
            zid_len: Some(zeros.len() as u64).into(),
            zid: Some(Bounded::from_slice(&zeros).unwrap()).into(),
            whatami: Some(2).into(),
            num_locators: Default::default(),
            locators: Default::default(),
            links_len: 0,
            options_h: LinkstateOptionsH::NotH {
                links: Bounded::default(),
            },
        };
        let changes = net.ingest_linkstate_list(link, list(vec![zero_zid]));
        assert!(changes.updated.is_empty(), "all-zero-zid entry dropped");
        assert!(changes.new.is_empty());
        assert!(
            net.get_node(&Zid::from_slice(&zeros)).is_none(),
            "the all-zero zid was not admitted"
        );
    }

    #[test]
    fn local_psid_of_is_the_node_index() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer); // self -> idx 0
        net.add_link(zid(0x0A), WhatAmI::Peer); // first neighbour -> idx 1
        assert_eq!(net.local_psid_of(&zid(0x01)), Some(0), "self is psid 0");
        assert_eq!(
            net.local_psid_of(&zid(0x0A)),
            Some(1),
            "neighbour is psid 1"
        );
        assert_eq!(net.local_psid_of(&zid(0xFF)), None, "unknown zid -> None");
    }

    #[test]
    fn node_indices_are_reused_as_petgraph_0_6_5_reuses_them() {
        // A node's psid is its index in the stable graph, so the numbering a peer puts on the
        // wire is the graph's: an index a removed node freed goes to the next node added, the
        // latest freed first, and a fresh index only when none is free. zenoh's petgraph 0.6.5
        // numbers so in its stable graph (src/graph_impl/stable_graph/mod.rs of that release:
        // `add_node` takes the head of the free list, `remove_node` pushes the freed index on
        // it), and 0.8.3's `try_add_node` and `remove_node` are the same code.
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        net.set_full_linkstate(false);
        let psids = |net: &LinkstateNetwork, zids: &[u8]| -> Vec<Option<u64>> {
            zids.iter().map(|z| net.local_psid_of(&zid(*z))).collect()
        };
        net.add_link(zid(0x0A), WhatAmI::Peer);
        let b = net.add_link(zid(0x0B), WhatAmI::Peer);
        let c = net.add_link(zid(0x0C), WhatAmI::Peer);
        assert_eq!(
            psids(&net, &[0x01, 0x0A, 0x0B, 0x0C]),
            [Some(0), Some(1), Some(2), Some(3)]
        );
        assert_eq!(net.remove_link(b), vec![zid(0x0B)]);
        assert_eq!(net.remove_link(c), vec![zid(0x0C)]);
        net.add_link(zid(0x0D), WhatAmI::Peer);
        net.add_link(zid(0x0E), WhatAmI::Peer);
        net.add_link(zid(0x0F), WhatAmI::Peer);
        assert_eq!(
            psids(&net, &[0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F]),
            [Some(1), None, None, Some(3), Some(2), Some(4)],
            "D takes C's index (freed last), E takes B's, F a fresh one"
        );
    }

    #[test]
    fn build_encode_decode_ingest_round_trips_through_the_wire() {
        // A builds its list and serializes it through the REAL LinkStateList
        // codec; B decodes the wire bytes and ingests — exercising the
        // encode/decode round-trip the in-process convergence tests skip.
        let mut a = LinkstateNetwork::new(zid(0x0A), WhatAmI::Peer);
        a.add_link(zid(0x0B), WhatAmI::Peer);
        let wire = a
            .build_linkstate_list()
            .expect("within the bound")
            .encode_to_vec();

        let decoded = read_back(&wire);

        let mut b = LinkstateNetwork::new(zid(0x0B), WhatAmI::Peer);
        let lb_a = b.add_link(zid(0x0A), WhatAmI::Peer);
        b.ingest_linkstate_list(lb_a, decoded);
        b.compute_trees();
        assert!(
            b.get_node(&zid(0x0A)).is_some(),
            "B learned A from the wire-decoded list"
        );
        assert!(
            b.edge_weight(&zid(0x0A), &zid(0x0B)).is_some(),
            "the A<->B edge formed from wire-decoded links"
        );
    }

    /// R311y411 — a zid is its VALUE, not the byte count the caller passed.
    ///
    /// `wz-ap-demo` derives its mesh zid from its listen port, so a port with a
    /// `0x00` low byte yields `[0x70, 0x72, hi, 0x00]`. zenoh trims trailing zeros
    /// on the wire (`uhlc::ID::size()`), so that zid comes BACK from a neighbour's
    /// LinkStateList as 3 bytes. Before this round the two forms were different
    /// values, so the node did not recognise ITSELF and entered its own graph as a
    /// phantom peer — which silently broke spanning-tree forwarding.
    #[test]
    fn zid_from_slice_canonicalises_trailing_zero_bytes() {
        let padded = Zid::from_slice(&[0x70, 0x72, 0x83, 0x00]);
        let trimmed = Zid::from_slice(&[0x70, 0x72, 0x83]);
        assert_eq!(padded.len(), 3, "a trailing zero byte is not significant");
        assert_eq!(
            padded, trimmed,
            "the padded and wire-trimmed forms must be the SAME zid — a node that \
             fails this cannot recognise itself in a link-state flood"
        );
        assert_eq!(padded.as_slice(), trimmed.as_slice());
        // Hash agreement matters too: the graph keys nodes by zid.
        use std::collections::HashSet;
        let mut set = HashSet::new();
        set.insert(padded);
        assert!(
            set.contains(&trimmed),
            "the two forms must hash alike, or a HashMap-keyed graph stores both"
        );
        // Multiple trailing zeros, and the interior zero that must SURVIVE.
        assert_eq!(Zid::from_slice(&[0x01, 0x00, 0x00, 0x00]).len(), 1);
        assert_eq!(
            Zid::from_slice(&[0x01, 0x00, 0x02]).len(),
            3,
            "interior zero is significant"
        );
        // All-zero has no significant bytes; the validating ctor rejects it outright.
        assert_eq!(Zid::from_slice(&[0x00, 0x00]).len(), 0);
        assert!(Zid::try_from(&[0x00u8, 0x00][..]).is_err());
    }

    /// R311y411 — the graph consequence of the rule above: ingesting a link-state
    /// that names SELF in its wire-trimmed form must not add a second node.
    ///
    /// This is the shape the flake took end to end — the node's own zid arrived
    /// back trimmed inside a neighbour's flood, and a non-canonical self zid made
    /// it a stranger.
    #[test]
    fn self_zid_arriving_wire_trimmed_is_not_a_second_node() {
        // Self, built the way a port-derived demo zid is: trailing zero byte.
        let me = Zid::from_slice(&[0x70, 0x72, 0x83, 0x00]);
        let net = LinkstateNetwork::new(me, WhatAmI::Peer);
        assert_eq!(net.node_count(), 1, "self only");
        // The SAME identity as it comes back off the wire (zenoh trimmed it).
        let from_wire = Zid::try_from(&[0x70u8, 0x72, 0x83][..]).expect("canonical wire zid");
        assert_eq!(
            net.node_count(),
            1,
            "the wire form of self must not be a new node"
        );
        assert_eq!(
            from_wire, me,
            "self recognition is what keeps the spanning-tree next-hop correct"
        );
    }

    /// The graph has no cap on its nodes, and the protocol bounds the list by
    /// nothing, so a list past the 64 entries a node stores is built and sent
    /// whole. The wire judge (the heap decode) reads all of it back; a node's
    /// storing decode (`Node`, 64 entries) refuses it as storage,
    /// `CapacityExceeded`, which is the receiver's limit and not the sender's.
    #[test]
    fn a_list_of_more_nodes_than_a_node_stores_is_built_and_read_back_whole() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let mut nodes: Vec<Zid> = (0..64u8).map(|n| zid(0x10 + n)).collect();
        for node in &nodes {
            net.add_link(*node, WhatAmI::Peer);
        }
        assert_eq!(
            net.build_linkstate_gossip(&nodes)
                .map(|list| list.link_states.len()),
            Ok(64),
            "a list of what a node stores is built"
        );
        nodes.push(zid(0x01));
        let list = net
            .build_linkstate_gossip(&nodes)
            .expect("a list past what a node stores is built");
        assert_eq!(list.link_states.len(), 65, "and is not cut short");

        let wire = list.encode_to_vec();
        let read = LinkstateListOwned::decode(&mut sce_forge_runtime::codec::SceCursor::new(&wire))
            .expect("the heap decode reads the whole list");
        assert_eq!(read.link_states.len(), 65);
        assert_eq!(
            stored_decode(&wire),
            Err(CodecError::CapacityExceeded),
            "a node stores 64 entries and refuses the 65th as storage"
        );
    }

    /// A list of the 64 entries a node stores, read by the node's storing decode and moved into
    /// the heap profile on the test thread's own stack: the owned projection takes the entries
    /// out of the inline list where it stands, one at a time, so no frame on the way holds a
    /// copy of the whole bound beyond the one the move itself hands over.
    #[test]
    fn a_stored_list_of_64_entries_moves_into_the_heap_profile_on_the_default_stack() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        let nodes: Vec<Zid> = (0..64u8).map(|n| zid(0x10 + n)).collect();
        for node in &nodes {
            net.add_link(*node, WhatAmI::Peer);
        }
        let wire = net
            .build_linkstate_gossip(&nodes)
            .expect("a list of what a node stores is built")
            .encode_to_vec();

        let owned = LinkstateList::decode(&mut SceCursor::new(&wire))
            .expect("a node stores 64 entries")
            .try_into_owned_in::<Heap>()
            .expect("own the stored list");
        assert_eq!(owned.link_states.len(), 64, "every entry the wire held");
        assert_eq!(
            owned,
            read_back(&wire),
            "the move keeps each entry as the peer's heap decode reads it"
        );
    }

    /// Self has no cap on its links, and the protocol bounds an entry's links by
    /// nothing, so its own entry is built with every link it has. The heap
    /// decode reads them all back; a node's storing decode (`Node`, 64 links an
    /// entry) refuses the entry as storage, `CapacityExceeded`.
    #[test]
    fn a_self_with_more_links_than_a_node_stores_is_built_and_read_back_whole() {
        let mut net = LinkstateNetwork::new(zid(0x01), WhatAmI::Peer);
        for n in 0..64u8 {
            net.add_link(zid(0x10 + n), WhatAmI::Peer);
        }
        assert_eq!(
            net.build_self_links_delta()
                .map(|list| entry_links(&list.link_states[0]).len()),
            Ok(64),
            "an entry of what a node stores is built"
        );
        net.add_link(zid(0x80), WhatAmI::Peer);
        let delta = net
            .build_self_links_delta()
            .expect("an entry past what a node stores is built");
        assert_eq!(
            entry_links(&delta.link_states[0]).len(),
            65,
            "with every link"
        );
        assert!(
            net.build_linkstate_split(&[zid(0x01)], &[]).is_ok(),
            "a split list carrying the entry is built too"
        );

        let wire = delta.encode_to_vec();
        let read = LinkstateListOwned::decode(&mut sce_forge_runtime::codec::SceCursor::new(&wire))
            .expect("the heap decode reads the whole entry");
        assert_eq!(entry_links(&read.link_states[0]).len(), 65);
        assert_eq!(
            stored_decode(&wire),
            Err(CodecError::CapacityExceeded),
            "a node stores 64 links an entry and refuses the 65th as storage"
        );
    }
}
