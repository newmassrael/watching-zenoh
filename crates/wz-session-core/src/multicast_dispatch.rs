// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Round A — the multicast Router (dispatcher) that drives the one
//! session-level [`session_fsm_multicast`](crate::session_fsm_multicast)
//! machine plus a bounded pool of per-peer
//! [`multicast_peer`](crate::multicast_peer) machines (the §3.2
//! `multicast_peer_table`): fixed rows, and for a host that builds a table that
//! grows ([`TableGrowth`]), rows added past them up to
//! `transport/multicast/max_sessions`.
//!
//! This is the handshake-free multicast sibling of
//! [`reassembly_dispatch`](crate::reassembly_dispatch): the two engine-free
//! statecharts own the protocol lifecycles, and this Rust Router owns
//! everything a native FSM guard cannot reference — the per-peer last_seen +
//! lease arithmetic, the inbound Join validation / classification, and
//! the lease-sweep clock.
//!
//! ## Division of labour (`docs/session-fsm.md` §3.1 / §3.2)
//!
//! - **Session lifecycle — the session FSM.** Idle -> LinkOpening ->
//!   Running -> Stopped is the [`crate::session_fsm_multicast`] statechart; the
//!   Router drives its four lifecycle events ([`MulticastDispatcher::create`]
//!   / [`notify_link_ready`](MulticastDispatcher::notify_link_ready) /
//!   [`notify_link_lost`](MulticastDispatcher::notify_link_lost) /
//!   [`stop`](MulticastDispatcher::stop)).
//! - **The §3.1 Running parallel concerns — the Router.** Running is a leaf
//!   (`session_fsm_multicast.scxml` does not use the `<parallel>` SCE has;
//!   slice S5 row 47 of `docs/zenoh-logic-as-sce-kinds.md` moves the regions
//!   into it); the host owns JoinEmit /
//!   RxDispatch / PeerSweep. The Router realises RxDispatch
//!   ([`ingest_join`](MulticastDispatcher::ingest_join) for JOIN /
//!   [`refresh_by_src`](MulticastDispatcher::refresh_by_src) for Frame /
//!   KeepAlive / [`close_by_src`](MulticastDispatcher::close_by_src) for
//!   Close) + PeerSweep ([`sweep`](MulticastDispatcher::sweep)) as a no-I/O
//!   surface; the periodic JoinEmit cadence + the real socket are the
//!   `wz-runtime-tokio` drive loop.
//! - **Per-peer membership — the per-peer FSM.** Free -> Discovered ->
//!   Active -> Expired is the [`crate::multicast_peer`] statechart, one machine per
//!   pool slot. A peer is keyed by its transport SOURCE ADDRESS (the
//!   zenoh-pico multicast model — Frame / KeepAlive / Close carry no zid on
//!   the wire, so they are attributed by `_z_find_peer_entry(addr)`); the
//!   `zid` from its JOIN is the stored protocol identity. The Router
//!   pre-classifies (only a validated Join is admitted; a mismatch is
//!   dropped without a transition, §3.2) and owns last_seen; the FSM owns
//!   the lifecycle + its `init_rx_seq` / `emit_peer_lost` entry effects.
//!
//! ## Lease ownership (§3.1 PeerSweep)
//!
//! The per-peer FSM arms no timer (codegen'd `--no-std`, `type Hal =
//! NoOpHal`, so a `<send delay>` is a dead element). The Router owns the
//! clock: each live peer carries `last_seen_ms`, refreshed on every inbound
//! message; [`MulticastDispatcher::sweep`] drives `peer.lost` into only the
//! peers whose hold window has elapsed (a recycled slot is `Free` and
//! cannot see a stale lease). The window is PER
//! PEER: each peer is held for the lease ITS OWN JOIN advertised, as zenoh's
//! transport times each member it adds
//! (`io/zenoh-transport/src/multicast/transport.rs` @
//! `tokio::time::interval_at(tokio::time::Instant::now() + join.lease, join.lease);`),
//! whatever the group's own lease. Mirrors
//! the reassembly Router's deadline split: value = wire advertisement,
//! transition = statechart, clock = runtime.
//!
//! ## Duty bindings
//!
//! Every `<sce:action>` of both machines is a duty (SCE `docs/adr/0038`), and
//! the binding's body is the causal path of its effect: it records the effect
//! in the binding's duty outbox, and the Router takes the outbox right after
//! the `process_event` that ran the body and performs what it holds. The
//! generated policy lends its host back only by shared reference
//! (`actions()`), which is why the outbox is an atomic byte the Router takes
//! through `&self`.
//!
//! - `init_rx_seq` (a peer entering Discovered) — the Router seeds the
//!   admitted peer's RX SN conduits and lease from its JOIN.
//! - `emit_peer_lost` (a peer entering Expired) — the Router hands the
//!   departure
//!   ([`MulticastPeerLost`])
//!   to the eviction's observer.
//! - `enter_running` (the session entering Running) — the Router admits
//!   peers, frames and fragments and sweeps leases from then on
//!   ([`MulticastDispatcher::is_running`](crate::multicast_dispatch::MulticastDispatcher::is_running)).
//! - `release_multicast_link` (the session entering Stopped) — the Router
//!   empties the peer table, and hands the host the link to close.
//! - `open_multicast_link` (the session entering LinkOpening) — the Router
//!   hands the host the link to open; the host answers with
//!   [`notify_link_ready`](crate::multicast_dispatch::MulticastDispatcher::notify_link_ready)
//!   or
//!   [`notify_link_lost`](crate::multicast_dispatch::MulticastDispatcher::notify_link_lost).
//!
//! The two link duties are the host's because the link is: each lifecycle
//! call returns them as
//! [`MulticastLinkDuties`],
//! which the drive loops of both runtimes perform before they do anything
//! else.

use crate::multicast_peer::{
    MulticastPeerActions, MulticastPeerEvent, MulticastPeerMachine, MulticastPeerPolicy,
    MulticastPeerState,
};
// R311y784 / R311y787 — the departure observer types. UNGATED here, unlike the
// reassembly imports above: every eviction reports one, so a build without
// `reassembly` still needs them. Named through `multicast_peer_lost`, which is
// where they live BECAUSE of this line: `driver_loop` is alloc-gated and this
// module is not, so the original import through it was an E0432 on the
// no-alloc MCU profile (run-ci Layer G.12).
use crate::duty_outbox::{Duties, DutyOutbox};
use crate::face_table::PeerFacts;
use crate::group_hold::Hold;
use crate::member_life::{member_life, MemberLife};
use crate::member_row::{MemberColumn, MemberRow, MemberTold};
use crate::multicast_peer_lost::{MulticastPeerLost, MulticastPeerLostReason};
use crate::multicast_peer_rows::PeerRows;
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
use crate::reassembly_dispatch::Fragment as ReassemblyFragment;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::ReassemblyDispatcher;
use crate::runtime_cell::WordCell;
use crate::session_fsm_multicast::{
    SessionFsmMulticastActions, SessionFsmMulticastEvent, SessionFsmMulticastMachine,
    SessionFsmMulticastPolicy, SessionFsmMulticastState,
};
use crate::sn;
#[cfg(feature = "alloc")]
pub use crate::table_growth::GrowingTable;
use crate::table_growth::RowIndex;
pub use crate::table_growth::{FixedTable, NoKeys, TableGrowth};
use crate::wire_id::InterestId;
use core::mem::MaybeUninit;
use core::net::SocketAddr;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicU16, AtomicU32, AtomicU8, Ordering};

// The bits [`Untold`] holds are set and cleared by a read-modify-write, which a core with no
// compare-and-swap (`thumbv6m`) has not, so its byte is portable-atomic's there.
#[cfg(all(feature = "interest-answer", target_has_atomic = "8"))]
use core::sync::atomic::AtomicU8 as SharedBits;
#[cfg(all(feature = "interest-answer", not(target_has_atomic = "8")))]
use portable_atomic::AtomicU8 as SharedBits;

#[cfg(feature = "group-key-form")]
use crate::peer_list::{GroupNaming, PeerList, Said, Shown};
use sce_rust_runtime::helpers::session_id::SessionId;

/// The ids the multicast machines are built under (SCE ADR 0045: the host gives a machine its
/// id, and the generated constructor refuses a text that is not an XML Nmtoken). Constants, so
/// that refusal is never met.
const MULTICAST_PEER_SESSION_ID: SessionId = sce_rust_runtime::session_id!("multicast-peer");
const MULTICAST_SESSION_ID: SessionId = sce_rust_runtime::session_id!("session-multicast");
// §5.21 routing-namespace — the per-session egress prefix + the per-PEER stateful
// ingress decorator live ON the dispatcher (the only always-`&mut` per-session
// multicast handle, the multicast mirror of the unicast `SessionLinkActions`
// holder). `routing-namespace` implies `alloc`, so the `DriverLoopOutcome` the
// strip mutates (alloc-gated, FramePayload carries a `Vec`) is always available
// inside the gated method body; it is named by full path there to avoid a
// duplicate `use` against the `reassembly`-gated import above.
#[cfg(feature = "routing-namespace")]
use crate::keyexpr_prefix::OwnedNonWildKeyExpr;
#[cfg(feature = "routing-namespace")]
use crate::namespace::{Namespace, NamespaceIngress};

use crate::session_zid::SessionZid;

/// Each peer's JOIN-advertised role. The on-group Designated-Router election
/// (§5.21 router-multicast-faces, I3b) classifies Router members by it, and
/// since R2859 every build's member view reports it.
use wz_codecs::whatami::WhatAmI;

/// §5.21 router-multicast-faces (I3a) — the per-peer keyexpr-alias table cap.
/// A multicast peer is admitted on an UNAUTHENTICATED JOIN, so an adversarial
/// LAN host could otherwise flood distinct-id `DeclKexpr` over UDP to grow
/// [`PeerSlot::keyexpr_table`] without bound (memory exhaustion) — the reassembly
/// and peer-pool state are strictly bounded, and this table must be too. The cap
/// gates only NEW growth: removals (`UndeclKexpr`) and re-declares of a known id
/// never grow the table, so a full table stays drainable. 256 is generous for a
/// legitimate repeated-keyexpr publisher (a peer with more distinct keyexprs
/// would send literals, not aliases). The `namespace_ingress` twin carries the
/// same unbounded pattern (pre-existing, `routing-namespace`) — a follow-up
/// unifies the bound across both per-peer decorators.
#[cfg(feature = "multicast-declarations")]
const MAX_ALIASES_PER_PEER: usize = 256;

/// The per-peer `remote_subs` cap (§5.21 router-multicast-faces, sub plane) — the
/// `DeclareSubscriber` twin of [`MAX_ALIASES_PER_PEER`]. A multicast group is an
/// UNAUTHENTICATED broadcast medium, so a peer's declared-subscription table must
/// be bounded against a flood of distinct-id `DeclSubscriber` (memory exhaustion).
/// The cap gates ONLY new growth: an `UndeclSubscriber` removal or a re-declare of
/// a known id never grows the table, so a full table stays drainable. 256 matches
/// `MAX_ALIASES_PER_PEER` — a follow-up unifies the per-peer decorator bounds
/// (aliases / subs / namespace ingress). The AGGREGATE mesh-advertised set is
/// separately bounded by `MAX_PEERS * MAX_SUBS_PER_PEER` (the mesh-bloat concern
/// is a named S2 follow-up).
#[cfg(feature = "multicast-declarations")]
const MAX_SUBS_PER_PEER: usize = 256;

/// Deploy-sourced multicast runtime knobs (§3.1 PeerSweep lease).
///
/// The pool DIMENSION (`MAX_PEERS`) is the [`MulticastDispatcher`] const
/// generic; this is the per-tick behavioural knob. No `Default`: a zero
/// `lease_ms` would expire every peer on the first sweep, so the caller
/// constructs explicitly (mirrors [`crate::reassembly_dispatch::ReassemblyConfig`]'s
/// no-`Default` policy). The deploy.yaml plumbing that sources this is a
/// follow-up; callers pass spec values today.
#[derive(Debug, Clone, Copy)]
pub struct MulticastConfig {
    /// The group's own lease in milliseconds, which holds none of its peers: each is held for the
    /// lease its own JOIN advertised ([`JoinBaseline::lease_ms`]), longer or shorter
    /// ([`MulticastDispatcher::sweep`]).
    pub lease_ms: u64,
    /// `transport/multicast/max_sessions`: how many members the group's table may hold at once,
    /// or `None` when the host states no cap, as zenoh-pico states none. zenoh ignores the Join of
    /// a new member while its table holds this many
    /// (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`).
    /// See [`MulticastDispatcher::member_cap`] for what a table makes of it, which depends on
    /// whether the table grows ([`TableGrowth`]).
    pub max_sessions: Option<usize>,
    /// Whether each member's declarations are kept apart for the session's observer: every record
    /// a member sends reaches it under the member's tag (`multicast_member_scope`), which the
    /// member's departure names (`MulticastPeerLost::sender`). A host whose observer is one
    /// session's, as a C session's group face is, wants it: two zenoh-pico members number their
    /// entities alike, and zenoh-pico keys what a member declared by the member as well as the id
    /// (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_filter_target_t target = {.decl_id = msg->id, .peer = (uintptr_t)peer};`). A host that
    /// hands the ids on, as a router does to its other faces, must not: the scoped ids are wider
    /// than the 32 bits both upstreams number an entity in. A build without `alloc` and
    /// `codec-declare` has no member declarations to keep apart.
    pub scope_members: bool,
    /// The rules the records of the group's members are judged by: the group's link's
    /// (`crate::session_init_params::LinkRxConf::chain_rules`) where the config is a group
    /// session's (`Self::of_group`); the build's for one built of the lease alone.
    pub chain_rules: crate::ext_admit::ChainRules,
    /// What a member's JOIN of terms it can no longer be read by does (`known-peer-mismatch`,
    /// [`MulticastDispatcher::meet_join`]): the group's session's where the config is a group
    /// session's (`Self::of_group`), the build's for one built of the lease alone. Held in no
    /// byte where the build's domain is one value.
    pub known_peer_mismatch: crate::policy_binding::Bound<
        crate::policy::KnownPeerMismatch,
        { <crate::policy::KnownPeerMismatch as crate::policy_binding::PolicyValue>::HELD },
    >,
    /// What a start marker on a member's fragment past a gap does to the message under way in the
    /// member's own buffers (`fragment-first-after-gap`, `MulticastDispatcher::first_after_gap`):
    /// the group's session's where the config is a group session's (`Self::of_group`), the
    /// build's for one built of the lease alone. Held in no byte where the build's domain is one
    /// value.
    pub first_after_gap: crate::policy_binding::Bound<
        crate::policy::FragmentFirstAfterGap,
        { <crate::policy::FragmentFirstAfterGap as crate::policy_binding::PolicyValue>::HELD },
    >,
}

/// Whether the build's domain of `known-peer-mismatch` holds `end-transport`: only there does a
/// read end a group's session and owe its link a release
/// ([`MulticastDispatcher::take_owed_duties`]), so a build without it carries no step that pays
/// one.
pub const MISMATCH_ENDS_TRANSPORT: bool =
    <crate::policy::KnownPeerMismatch as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::KnownPeerMismatch::EndTransport as usize);

/// Whether the build's domain of `group-join-rule` holds `zenoh`: only there is a JOIN judged by
/// zenoh's rule ([`HeardJoin::judges_rejoin`]), so a build of zenoh-pico's rule alone holds none
/// of its code.
pub const ZENOH_JOIN_RULE_BUILT: bool =
    <crate::policy::GroupJoinRule as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::GroupJoinRule::Zenoh as usize);

impl MulticastConfig {
    /// Construct an explicit config. See the field docs for the no-`Default`
    /// rationale. No cap is stated, so a table holds as many members as it has fixed rows, and
    /// the members' declarations are not kept apart.
    pub const fn new(lease_ms: u64) -> Self {
        Self {
            lease_ms,
            max_sessions: None,
            scope_members: false,
            chain_rules: crate::ext_admit::ChainRules::BUILD,
            known_peer_mismatch: crate::policy_binding::Bound::build_default(),
            first_after_gap: crate::policy_binding::Bound::build_default(),
        }
    }

    /// This config with `max_sessions` as its cap on the group's members ([`Self::max_sessions`]).
    pub const fn with_max_sessions(self, max_sessions: Option<usize>) -> Self {
        Self {
            max_sessions,
            ..self
        }
    }

    /// How many members a table of `fixed` rows that grows as `Grow` says may hold under this
    /// config at once: its rows, the fixed ones and the spare ones laid out past them
    /// ([`TableGrowth::SPARE`]), where no cap is stated, so a table grows only to a cap a
    /// configuration asked for; a stated cap as it is in a table that grows
    /// ([`TableGrowth::GROWS`]), and the lesser of it and those rows otherwise, which
    /// [`MulticastDispatcher::stated_cap_fits`] refuses rather than leave the table holding fewer
    /// than the configuration says. What a table kept beside the members, one for each of them,
    /// is bounded by too.
    pub fn member_cap<Grow: TableGrowth>(&self, fixed: usize) -> usize {
        let rows = fixed.saturating_add(Grow::SPARE);
        match self.max_sessions {
            None => rows,
            Some(stated) if Grow::GROWS => stated,
            Some(stated) => stated.min(rows),
        }
    }

    /// Whether a table of `fixed` rows that grows as `Grow` says holds the cap this config
    /// states: `Err` when the config asks for more members than its rows and the table does
    /// not grow, which no host can honour by any means but a larger build. A config that states no
    /// cap, or a table that grows, fits. The one rule of [`MulticastDispatcher::stated_cap_fits`]
    /// and of a host that judges a group before it joins it.
    pub fn cap_fits<Grow: TableGrowth>(&self, fixed: usize) -> Result<(), MaxSessionsBeyondTable> {
        let rows = fixed.saturating_add(Grow::SPARE);
        match self.max_sessions {
            Some(stated) if !Grow::GROWS && stated > rows => {
                Err(MaxSessionsBeyondTable { stated, rows })
            }
            _ => Ok(()),
        }
    }

    /// This config with each member's declarations kept apart ([`Self::scope_members`]).
    pub const fn scoping_members(self) -> Self {
        Self {
            scope_members: true,
            ..self
        }
    }

    /// The config a group session of `params` builds its dispatcher under: the lease and the
    /// member cap its parameters state, with each member's declarations kept apart when
    /// `scope_members` says so (a host whose observer is one session's, as a C session's group
    /// face is). Every engine that joins groups builds its dispatcher from this, so the two read
    /// the same fields in the same place.
    #[cfg(feature = "storage-profile")]
    pub const fn of_group(
        params: &crate::multicast_params::MulticastParams,
        scope_members: bool,
    ) -> Self {
        Self {
            lease_ms: params.lease_ms,
            max_sessions: params.max_sessions,
            scope_members,
            chain_rules: params.link_rx.chain_rules,
            known_peer_mismatch: crate::policy_binding::Bound::inside(
                params.policy.known_peer_mismatch(),
            ),
            first_after_gap: crate::policy_binding::Bound::inside(
                params.policy.fragment_first_after_gap(),
            ),
        }
    }
}

/// A cap on a group's members that a table which does not grow cannot hold: the configuration
/// asks for more members than the build gave the table rows
/// ([`MulticastDispatcher::stated_cap_fits`]). Holding fewer than the configuration states would
/// be a cap nobody set, so the group is not opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaxSessionsBeyondTable {
    /// The members the configuration's `transport/multicast/max_sessions` asks the table to hold.
    pub stated: usize,
    /// The rows the table has.
    pub rows: usize,
}

impl core::fmt::Display for MaxSessionsBeyondTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "transport/multicast/max_sessions: {} members asked of a group table of {} rows, \
             which this build does not grow",
            self.stated, self.rows
        )
    }
}

/// Why the Router refused a Join before admitting a peer (the Join is
/// dropped; no per-peer FSM is allocated).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRefuse {
    /// The table already holds as many members as it may
    /// ([`MulticastDispatcher::member_cap`]): every row of a table that does not grow is live, or
    /// a stated `transport/multicast/max_sessions` is reached.
    PeerTableFull,
    /// A member's JOIN states terms the member can no longer be read by, and the group's
    /// `known-peer-mismatch` is `forget-peer`: the member was let go.
    TermsChanged,
    /// The JOIN states a term the node does not share ([`JoinTerms::Refused`]) and lets no member
    /// go: no row is taken for it.
    Unshared,
    /// A member's JOIN stated terms it can no longer be read by, and the group's
    /// `known-peer-mismatch` is `end-transport`: the session ended, every member released
    /// ([`MulticastDispatcher::take_owed_duties`]).
    EndedTransport,
}

/// The per-peer baselines a validated JOIN advertises and the Router
/// stores (R311ks rename from `JoinSnBaseline` — the lease joined the
/// SN pair; zenoh-pico copies both at the same admit/refresh sites,
/// multicast/rx.c:388-394 / 453-456).
///
/// `next_sn_*` is the next SN the announcer WILL send per channel; the
/// Router seeds the peer's last-seen SN one BEFORE it (zenoh-pico
/// `_z_conduit_sn_list_copy` + `_z_conduit_sn_list_decrement`,
/// multicast/rx.c) so the first data frame at exactly `next_sn` passes
/// the half-window gate (§3.2 "initialize RX seq-num table" — the
/// `init_rx_seq` effect point, realised by the Router). `sn_res` is the
/// announcer's 2-bit `seq_num_res` wire code — the RX classifier has
/// already checked it is compatible (§3.2 rejection rules); the Router
/// derives the peer's ring mask from it ([`sn::mask_from_res`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoinBaseline {
    /// The announcer's `seq_num_res` wire code (a JOIN that omits the
    /// optional advertises the protocol default — the caller projects
    /// that default before constructing this).
    pub sn_res: u8,
    /// Next SN the announcer will send on the reliable channel.
    pub next_sn_reliable: u64,
    /// Next SN the announcer will send on the best-effort channel.
    pub next_sn_best_effort: u64,
    /// The lease window the announcer advertises, in milliseconds (the
    /// JOIN wire T-flag seconds form is already projected back by the
    /// decoder, R311kr). The Router holds the peer alive for
    /// it after each inbound message (R311ks; zenoh-pico
    /// `entry->_lease = msg->_lease`, multicast/rx.c:393/456).
    pub lease_ms: u64,
    /// The announcer's node role, from the JOIN's whatami wire field: one the
    /// protocol defines, as the judge refuses a Join of any other
    /// (`crate::multicast_join::judge_join`). Stored per slot, where the member view
    /// ([`MulticastDispatcher::members`]) reports it and the Designated-Router
    /// election (`router_member_zids`, §5.21 I3b) filters on it.
    ///
    /// R2859 — UNGATED. It used to exist only under `multicast-declarations`,
    /// because the election was the first thing to read it. Upstream's peer
    /// record carries the role in every build
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `whatami: p.whatami,`),
    /// and the admin `sessions[]` row it feeds is owed wherever a group is.
    pub whatami: WhatAmI,
}

/// What [`MulticastDispatcher::admit_member_head`] made of the head of a `Frame` or a `Fragment`
/// from a group's source address: zenoh-pico judges both on one `_sn_rx_sns` of the member
/// (`_z_multicast_handle_frame`, `_z_multicast_handle_fragment_inner`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadIngest {
    /// The member keyed at the address was heard and its gates judged the head.
    /// [`sn::RxAdmit::Stale`] drops it alone; any other verdict admits it, a gap included, as pico's multicast
    /// receive does. `peer_idx` is the member's row, the key of its reassembly chains
    /// ([`multicast_chain_key`]); `sn_mask` the ring its JOIN gave, which a chain's continuation
    /// is compared on.
    Judged {
        peer_idx: usize,
        sn_mask: sn::Sn,
        verdict: sn::RxAdmit,
    },
    /// No member is keyed at the address (pico "Dropping _Z_FRAME from unknown peer"): a peer
    /// JOINs before its data is admitted.
    UnknownPeer,
    /// The session's machine is not `Running` (as [`JoinOutcome::SessionNotRunning`]).
    SessionNotRunning,
}

impl HeadIngest {
    /// The gate's verdict; `None` for a head no member's gates judged.
    pub fn verdict(self) -> Option<sn::RxAdmit> {
        match self {
            Self::Judged { verdict, .. } => Some(verdict),
            Self::UnknownPeer | Self::SessionNotRunning => None,
        }
    }
}

/// What became of one JOIN ([`MulticastDispatcher::meet_join`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinOutcome {
    /// A validated Join from a new peer was admitted: a Free slot went
    /// Free -> Discovered (`init_rx_seq`) -> Active.
    Admitted,
    /// The Join was from a peer already in the table; its `last_seen` was
    /// refreshed and the advertised baselines (RX SN pair + lease window)
    /// re-stored from the fresh announcement (the peer stays Active;
    /// zenoh-pico re-copies both on every JOIN, multicast/rx.c:453-456).
    Refreshed,
    /// The Join was refused: no row was taken for it, and a member it is of stands as it was.
    Refused(JoinRefuse),
    /// The session FSM is not in `Running`, so no peer may be admitted (the
    /// host must `create` + `notify_link_ready` first).
    SessionNotRunning,
}

/// A JOIN the receive read from a member's address, as the table meets it
/// ([`MulticastDispatcher::meet_join`]).
#[derive(Debug, Clone, Copy)]
pub struct HeardJoin {
    /// The zid the JOIN announced: another node's, the caller having filtered its own.
    pub zid: SessionZid,
    /// The address the JOIN came from, which keys the member.
    pub src: SocketAddr,
    /// Whether the node shares the JOIN's terms.
    pub terms: JoinTerms,
    /// Whether the group follows zenoh's rule (`GroupJoinRule::Zenoh`): a new node at a member's
    /// address replaces it, the cap is met before the terms are read, and a member's later JOIN is
    /// judged against its admission and seeds nothing. Under zenoh-pico's rule a member's JOIN
    /// re-seeds it. Only a build whose domain of `group-join-rule` holds `zenoh` reads it
    /// ([`ZENOH_JOIN_RULE_BUILT`]); a caller that states it in another build is in error.
    pub judges_rejoin: bool,
    /// Whether the JOIN came behind the Close a session begins with, in its datagram: what stood at its
    /// address before is over, unless it is the life this JOIN is of.
    pub begins: bool,
    /// The protocol PATCH level the JOIN's extension chain announced
    /// (`crate::multicast_join::join_patch`), [`crate::extpatch::NO_PATCH`] where it carries none.
    #[cfg(feature = "reassembly")]
    pub patch: u8,
    /// When the JOIN was received, on the session's clock.
    pub now_ms: u64,
}

/// What the node made of a JOIN's terms (`crate::multicast_join::judge_join`).
#[derive(Debug, Clone, Copy)]
pub enum JoinTerms {
    /// The node shares them: the baselines a member is seeded from, and the per-priority next
    /// numbers of its JOIN's QoS extension (`None` for a member that offers one conduit).
    Agreed {
        baseline: JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
    },
    /// Terms a member's JOIN is heard by and no other node is admitted by: under zenoh's rule a
    /// JOIN of another batch size, which zenoh reads at a node's admission alone
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `if join.batch_size != batch_size {`).
    OfMember {
        baseline: JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
    },
    /// The node does not share them; `lets_go` where its rule says a member at the JOIN's
    /// address can no longer be read by them (`MulticastPeerLostReason::CapabilitiesChanged`),
    /// which the group's `known-peer-mismatch` meets.
    Refused { lets_go: bool },
}

/// What one JOIN came to ([`MulticastDispatcher::meet_join`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a member the JOIN let go of is told to the session's observer"]
pub struct JoinMet {
    /// The departure of the member the JOIN let go of, for the observer to retract what it
    /// declared; `None` where it let none go, or the member's machine owed none.
    pub left: Option<MulticastPeerLost>,
    /// What became of the JOIN itself.
    pub outcome: JoinOutcome,
}

/// What the session machine asked of the host's group link on one lifecycle
/// call of [`MulticastDispatcher`]: its `open_multicast_link` and
/// `release_multicast_link` duties, which the dispatcher cannot perform
/// because it holds no link.
///
/// Every lifecycle call returns one, and a drive loop performs it before it
/// does anything else: an open is answered with
/// [`notify_link_ready`](MulticastDispatcher::notify_link_ready) or
/// [`notify_link_lost`](MulticastDispatcher::notify_link_lost), whose own
/// duties are performed in turn.
#[must_use = "the session machine asked the host to open or to release its link"]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MulticastLinkDuties {
    open: bool,
    release: bool,
}

impl MulticastLinkDuties {
    /// `open_multicast_link`: bring the group link up (bind the session's
    /// socket and join the group), then report whether it came up.
    pub fn open(self) -> bool {
        self.open
    }

    /// `release_multicast_link`: close the group link. The dispatcher has
    /// already emptied its peer table.
    pub fn release(self) -> bool {
        self.release
    }
}

/// Host binding for the generated [`SessionFsmMulticastActions`]. Each body
/// records its duty, and the dispatcher performs it right after the
/// lifecycle event that ran the body (`MulticastDispatcher::session_duties`):
/// `enter_running` and the peer-table half of `release_multicast_link` it
/// performs itself, and the two link duties it returns to the host as
/// [`MulticastLinkDuties`].
#[derive(Default)]
struct SessionBinding {
    duties: DutyOutbox,
}

impl SessionBinding {
    const OPEN_LINK: u8 = 0b001;
    const ENTER_RUNNING: u8 = 0b010;
    const RELEASE_LINK: u8 = 0b100;
}

impl SessionFsmMulticastActions for SessionBinding {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn open_multicast_link(&mut self) {
        self.duties.record(Self::OPEN_LINK);
    }

    fn enter_running(&mut self) {
        self.duties.record(Self::ENTER_RUNNING);
    }

    fn release_multicast_link(&mut self) {
        self.duties.record(Self::RELEASE_LINK);
    }
}

/// Host binding for the generated [`MulticastPeerActions`]; one per pool
/// slot. Each body records its duty, and the Router performs it right after
/// the event that ran the body: `init_rx_seq` (Discovered entry) seeds the
/// admitted peer from its JOIN in [`MulticastDispatcher::meet_join`],
/// and `emit_peer_lost` (Expired entry) hands the departure to the eviction's
/// observer in `PeerSlot::evict`.
#[derive(Default)]
struct PeerBinding {
    duties: DutyOutbox,
}

impl PeerBinding {
    const INIT_RX_SEQ: u8 = 0b01;
    const PEER_LOST: u8 = 0b10;
}

impl MulticastPeerActions for PeerBinding {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn init_rx_seq(&mut self) {
        self.duties.record(Self::INIT_RX_SEQ);
    }

    fn emit_peer_lost(&mut self) {
        self.duties.record(Self::PEER_LOST);
    }
}

/// Whether what a node of the group declared is owed: it declared some of it where this node did not
/// hear, and it, which knows of no loss, says none of it again of itself. One for a node, however many
/// addresses it stands at and whichever of them it comes and goes by. A node is owed for that was let
/// go of while it stood, and was met again, its loss having taken all of it back; one that stood in
/// the group before this session joined; one whose reliable channel lost a number, which may
/// have been a declaration's; one that began again at its address, of which this node holds what
/// it declared before; and one met at an address beside another. The host asks for it as its JOIN is
/// heard ([`MulticastDispatcher::asks_returned`]) and, each datagram of the ask and of the answer
/// being one the group may lose, again by the group's lease ([`AskAgain`]) for as long as the node
/// stands, until it heard the answer to its end with nothing of the member's reliable channel missing.
///
/// Words shared for writes, as the member's gates are: a frame's admission and the hand-out of its
/// records hold the table shared.
struct NodeDebt {
    /// One of the five steps below, and above them ([`Self::WHY`]) why it is owed.
    state: AtomicU8,
    /// How many beats of the group's lease are left of the time the node has to answer
    /// ([`Self::LEFT`]), and beside them [`Self::NOW`], [`Self::OVER`] and [`Self::DOUBTED`].
    beats: AtomicU8,
    /// How many of the asks of this session's subscribers for the tokens that stand it has yet to
    /// answer ([`MulticastDispatcher::note_history_asked`]), and beside them [`Self::IN_VAIN`] and
    /// what became of the ask for its tokens made ahead of the group's last ([`Self::TOKENS`]).
    #[cfg(feature = "liveliness-subscriber")]
    histories: AtomicU8,
    /// Whether the node stands at more than one address.
    many: bool,
}

/// What a row keeps of the address its member stands at, apart from what is one of the member's node
/// at whichever of its addresses ([`NodeDebt`]).
struct Standing {
    /// When the lease of the life the node was in before it began again at this address ends, on the
    /// session's clock cut to the word: what that life said here ends then at the latest, wherever the
    /// asks stand. 0 of none, or once it was answered for. Where [`Self::BESIDE`] stands, the last of
    /// when the node's other addresses lapsed as it was met here.
    former: AtomicU32,
    /// The row the debt of the member's node is held in, which it is for as long as the node stands
    /// anywhere, whichever members stand in that row meanwhile ([`MulticastDispatcher::debt_of`]).
    debt: u16,
    /// [`Self::BESIDE`], [`Self::OVER`], [`Self::LAST`], [`Self::DOUBTS`], [`Self::SETTLED`] and
    /// [`Self::WHOLE`], and in a row that remembers a member let go of what it showed
    /// ([`NodeDebt::shown`]).
    kept: AtomicU8,
}

/// A row is named in the 16 bits of [`Standing::debt`].
const _: () = assert!(crate::caps::MAX_GROUP_MEMBERS <= 1 << 16);
const _: () = assert!(
    core::mem::size_of::<NodeDebt>() + core::mem::size_of::<Standing>() <= 12,
    "what a member's row has room for in every form"
);

impl Standing {
    /// The node stood at another address as it was met here, and did not begin again here since.
    const BESIDE: u8 = 1;
    /// The life the node was in before at this address is over, which the host has yet to act on
    /// ([`TokenAct::EndFormer`]).
    const OVER: u8 = 1 << 1;
    /// Of a node that stands at more than one address: it was met here last, or began again here since.
    /// What it says at any other may be of a life before ([`MulticastDispatcher::is_met_last`]).
    const LAST: u8 = 1 << 2;
    /// The node took back here, where it was not met last, a token it had said here: a word of the life it
    /// is in, or one of a life before that came late ([`MulticastDispatcher::note_doubt`]).
    const DOUBTS: u8 = 1 << 3;
    /// It goes on here since, so that word was of the life it is in, which the host has yet to act on
    /// ([`TokenAct::TakeBack`]).
    const SETTLED: u8 = 1 << 4;
    /// The node began here, by a JOIN that stated that it had sent nothing, and each thing it said since
    /// was heard: it says its own tokens as it opens, so none of them is unheard
    /// ([`MulticastDispatcher::asks_tokens_that_stand`]).
    const WHOLE: u8 = 1 << 7;
    /// The words above, which stand beside those of what a member showed ([`NodeDebt::KIND`]).
    const WORDS: u8 = ((1 << 5) - 1) | Self::WHOLE;

    /// Of a row no member stands in, which remembers one that showed `shown`, or none and 0.
    const fn left(shown: u8) -> Self {
        Self {
            former: AtomicU32::new(0),
            debt: 0,
            kept: AtomicU8::new(shown),
        }
    }

    /// Of a node met at its first address, its debt in row `debt`.
    const fn first(debt: u16) -> Self {
        Self {
            debt,
            ..Self::left(0)
        }
    }

    /// Of a node whose debt is in row `debt`, met at one address more: the others lapse by
    /// `others_ms` where it is heard there no more.
    fn beside(debt: u16, now_ms: u64, others_ms: u64) -> Self {
        let standing = Self::first(debt);
        standing.ends(now_ms, others_ms);
        standing.kept.store(Self::BESIDE, Ordering::Relaxed);
        standing
    }

    /// What the member the row remembers showed.
    fn shown(&self) -> u8 {
        self.kept.load(Ordering::Relaxed) & !Self::WORDS
    }

    fn is(&self, word: u8) -> bool {
        self.kept.load(Ordering::Relaxed) & word != 0
    }

    fn has(&self, word: u8) {
        let kept = self.kept.load(Ordering::Relaxed) | word;
        self.kept.store(kept, Ordering::Relaxed);
    }

    fn has_no(&self, word: u8) {
        let kept = self.kept.load(Ordering::Relaxed) & !word;
        self.kept.store(kept, Ordering::Relaxed);
    }

    /// The node begins here by a JOIN that states whether it had sent `nothing` ([`Self::WHOLE`]).
    fn opens(&self, nothing: bool) {
        if nothing {
            self.has(Self::WHOLE);
        } else {
            self.has_no(Self::WHOLE);
        }
    }

    fn ends(&self, now_ms: u64, ends_ms: u64) {
        let ends_ms = ends_ms.min(now_ms.saturating_add(i32::MAX as u64));
        // Odd, as 0 is of none.
        self.former.store(ends_ms as u32 | 1, Ordering::Relaxed);
    }

    /// The instant in [`Self::former`], where it is one of a node met `beside` another address, or
    /// not.
    fn at_ms(&self, now_ms: u64, beside: bool) -> Option<u64> {
        let held = self.former.load(Ordering::Relaxed);
        let away = held.wrapping_sub(now_ms as u32) as i32;
        (held != 0 && self.is(Self::BESIDE) == beside)
            .then(|| now_ms.saturating_add_signed(away.into()))
    }

    /// The last of when the node's other addresses lapsed as it was met here.
    fn others_ms(&self, now_ms: u64) -> Option<u64> {
        self.at_ms(now_ms, true)
    }

    /// When the life the node was in before at this address is over.
    fn former_ms(&self, now_ms: u64) -> Option<u64> {
        self.at_ms(now_ms, false)
    }

    /// The life the node was in here is over at `ends_ms`, or as the one before it that is yet to end
    /// is: the instant it is.
    fn former_ends(&self, now_ms: u64, ends_ms: u64) -> u64 {
        let ends_ms = self
            .former_ms(now_ms)
            .map_or(ends_ms, |held| held.min(ends_ms));
        self.has_no(Self::BESIDE | Self::OVER | Self::DOUBTS);
        self.ends(now_ms, ends_ms);
        self.former_ms(now_ms).unwrap_or(ends_ms)
    }

    /// The life the node was in before is over: the host lets go of what it said here.
    fn former_over(&self) {
        self.former.store(0, Ordering::Relaxed);
        self.has(Self::OVER);
    }

    /// Whether it is over, told once.
    fn takes_over(&self) -> bool {
        self.takes(Self::OVER)
    }

    /// Whether `word` stood there, which it does no more.
    fn takes(&self, word: u8) -> bool {
        let stood = self.is(word);
        if stood {
            self.has_no(word);
        }
        stood
    }

    /// The node goes on at this address by its JOIN: whether the host is to act on what it took back here
    /// ([`Self::DOUBTS`]).
    fn settles(&self) -> bool {
        if self.takes(Self::DOUBTS) {
            self.has(Self::SETTLED);
        }
        self.is(Self::SETTLED)
    }

    /// What the node declares was heard to its end: nothing of the life before is left to end.
    fn former_answered(&self) {
        if !self.is(Self::BESIDE) {
            self.former.store(0, Ordering::Relaxed);
            self.has_no(Self::OVER);
        }
    }

    /// The node stands at no other address any more.
    fn alone(&self) {
        if self.is(Self::BESIDE) {
            self.former.store(0, Ordering::Relaxed);
            self.has_no(Self::BESIDE);
        }
    }
}

impl NodeDebt {
    /// Nothing is owed that is known of, or the row holds no member.
    const NONE: u8 = 0;
    /// What it declared is owed: asked for or to be asked for.
    const OWED: u8 = 1;
    /// Owed, and something the member sent since the last ask was lost.
    const HOLED: u8 = 2;
    /// It was heard to its end.
    const HEARD: u8 = 3;
    /// Something the member sent was lost where nothing was owed: owed from its next JOIN on.
    const LOST: u8 = 4;
    /// The bits of the step.
    const STEP: u8 = 0b111;
    /// The bit of a member whose loss told gone what it declared.
    const WHY_RETURNED: u8 = 1 << 3;
    /// The bit of a member that stood before this session joined.
    const WHY_JOINED: u8 = 1 << 4;
    /// The bit of a member that may have said something where this node did not hear: taken a token
    /// back, or declared one.
    const WHY_GAPPED: u8 = 1 << 5;
    /// The bit of a member that goes on in the life it was heard in ahead of that: it stood all the
    /// while, or was let go of and goes on ([`PeerSlot::life_from`]). One in any other life says its
    /// tokens itself as it opens.
    const WHY_GOES_ON: u8 = 1 << 6;
    /// Those of a member that stands, a number of which was lost.
    const WHY_LOST: u8 = Self::WHY_GAPPED | Self::WHY_GOES_ON;
    const WHY: u8 = Self::WHY_RETURNED | Self::WHY_JOINED | Self::WHY_GAPPED | Self::WHY_GOES_ON;
    /// The bit of a debt a node that stands has: one with none is of no node.
    const TAKEN: u8 = 1 << 7;
    /// The bits of how many beats are left: 0 of a node that had all of them, or that is asked for
    /// nothing.
    const LEFT: u8 = 0xf;
    /// Beside them: the group is asked at the JOIN heard last.
    const NOW: u8 = 1 << 4;
    /// The node had all of its beats, which the host has yet to act on
    /// ([`TokenAct::EndFormer`]).
    const OVER: u8 = 1 << 5;
    /// The bit of a node read as one that began again by a JOIN that states
    /// just what the one before it did. A node that sent nothing between the two and whose second came
    /// behind the frame sent after it says the same: what it declared ends by its answer alone, and
    /// not as the time it had to answer does.
    const DOUBTED: u8 = 1 << 7;
    /// The most of the subscribers' asks that are counted, all the bits of their number: as many or
    /// more, which no number of answers ends, so the group is asked once more in their stead.
    #[cfg(feature = "liveliness-subscriber")]
    const HISTORIES: u8 = 7;
    /// Beside their number: some of them had no answer, or the ask for what it said of its tokens since
    /// its loss had none ([`Self::is_unread`]), so the group's asks are for the node's tokens too until
    /// it ended its answer to one.
    #[cfg(feature = "liveliness-subscriber")]
    const IN_VAIN: u8 = 1 << 7;
    /// Beside them: it has yet to end its answer to the ask for the members' tokens made ahead of the
    /// group's last ask ([`MulticastDispatcher::note_tokens_asked`]).
    #[cfg(feature = "liveliness-subscriber")]
    const ASKED: u8 = 1 << 3;
    /// It ended that answer.
    #[cfg(feature = "liveliness-subscriber")]
    const TOLD: u8 = 1 << 4;
    #[cfg(feature = "liveliness-subscriber")]
    const TOKENS: u8 = Self::ASKED | Self::TOLD;
    /// It ended an answer to one such ask at least, so it reads them: one it ends no answer to is lost.
    #[cfg(feature = "liveliness-subscriber")]
    const KNOWS: u8 = 1 << 5;
    /// It says the tokens it holds as it is asked for them on a key named by a number the asker declared,
    /// as it showed by one said in answer to such an ask ([`MulticastDispatcher::note_said_in_answer`]) or
    /// by the end of an answer only such a node gives ([`Self::tokens_told`]). A node that names its keys
    /// by a list ends its answer to that ask with none, as one does that took all of its own back, though
    /// it says them to an ask that names no key: of a node that showed nothing, no end of an answer says
    /// what it holds.
    #[cfg(feature = "liveliness-subscriber")]
    const SAYS: u8 = 1 << 6;
    /// What the node showed of what it reads, in the life it is in: kept past a loss it goes on after.
    #[cfg(feature = "liveliness-subscriber")]
    const KIND: u8 = Self::KNOWS | Self::SAYS;
    /// The bit of a node whose address that ended last was quiet since the node was met at another
    /// ([`MulticastDispatcher::moved_to`]).
    const MOVED: u8 = 1 << 6;
    /// A beat of the asks ([`AskAgain`]) as a part of the group's lease, half of zenoh-pico's interval
    /// of JOINs at its lease. In the first half of the one after an ask no JOIN is counted: a member
    /// says a JOIN ahead of its answer to any member's ask, so with each JOIN counted the asks of the
    /// members would call for one another.
    const PAUSE_OF_LEASE: u64 = 8;
    /// The beats a node has to answer: a lease of them.
    const BEATS: u8 = Self::PAUSE_OF_LEASE as u8;

    /// The debt of no node.
    const fn free() -> Self {
        Self {
            state: AtomicU8::new(Self::NONE),
            beats: AtomicU8::new(0),
            #[cfg(feature = "liveliness-subscriber")]
            histories: AtomicU8::new(0),
            many: false,
        }
    }

    /// The debt of a node met at its first address.
    const fn new(why: Owes) -> Self {
        let (state, beats) = match why {
            Owes::Nothing => (Self::NONE, 0),
            Owes::Returned { goes_on, gapped } => {
                let goes_on = if goes_on { Self::WHY_GOES_ON } else { 0 };
                let gapped = if gapped { Self::WHY_GAPPED } else { 0 };
                (
                    Self::OWED | Self::WHY_RETURNED | goes_on | gapped,
                    Self::NOW,
                )
            }
            Owes::Missed => (Self::OWED | Self::WHY_GAPPED, Self::NOW),
            // Asked for as this session joined, so this JOIN is the one ahead of the answer.
            Owes::Stood { missed: false, .. } | Owes::Stood { opening: true, .. } => {
                (Self::OWED | Self::WHY_JOINED, 0)
            }
            // Its answers to the asks made till now, for its tokens too, may lie ahead of this JOIN,
            // where none of them is read.
            Owes::Stood { .. } => (Self::HOLED | Self::WHY_JOINED | Self::WHY_GAPPED, Self::NOW),
        };
        Self {
            state: AtomicU8::new(state | Self::TAKEN),
            beats: AtomicU8::new(beats),
            #[cfg(feature = "liveliness-subscriber")]
            histories: AtomicU8::new(0),
            many: false,
        }
    }

    /// The node was met at one address more, by a JOIN that says it had sent something reliably
    /// before it (`missed`) or nothing: it is asked for what it declares.
    fn moved(&self, missed: bool) {
        // The life met there may be another.
        let why = self.why() & !Self::WHY_GOES_ON;
        let why = match self.at() {
            _ if missed => why & !Self::WHY_JOINED | Self::WHY_GAPPED,
            Self::NONE | Self::HEARD => Self::WHY_GAPPED,
            Self::OWED if why == Self::WHY_JOINED => Self::WHY_GAPPED,
            _ => why,
        };
        self.set(Self::HOLED, why);
        self.has(Self::NOW, true);
    }

    /// Whether it has yet to answer the ask of a subscriber for the tokens that stand.
    fn owes_histories(&self) -> bool {
        #[cfg(feature = "liveliness-subscriber")]
        let owes = self.has_word(Self::HISTORIES);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let owes = false;
        owes
    }

    /// Whether any bit of `word` stands in [`Self::histories`].
    #[cfg(feature = "liveliness-subscriber")]
    fn has_word(&self, word: u8) -> bool {
        self.histories.load(Ordering::Relaxed) & word != 0
    }

    /// Have `word` stand there in place of the bits of `of`, the others left.
    #[cfg(feature = "liveliness-subscriber")]
    fn set_word(&self, of: u8, word: u8) {
        let held = self.histories.load(Ordering::Relaxed) & !of;
        self.histories.store(held | word, Ordering::Relaxed);
    }

    /// `asks` more subscribers asked the group for the tokens that stand.
    #[cfg(feature = "liveliness-subscriber")]
    fn histories_asked(&self, asks: u8) {
        let held = self.histories.load(Ordering::Relaxed) & Self::HISTORIES;
        let asks = held.saturating_add(asks).min(Self::HISTORIES);
        self.set_word(Self::HISTORIES, asks);
    }

    /// The node ended its answer to one of them.
    #[cfg(feature = "liveliness-subscriber")]
    fn history_answered(&self) {
        let held = self.histories.load(Ordering::Relaxed);
        if !(1..Self::HISTORIES).contains(&(held & Self::HISTORIES)) {
            return;
        }
        self.histories
            .store(held.saturating_sub(1), Ordering::Relaxed);
        if !self.waits() {
            self.begins(0);
        }
    }

    fn set(&self, step: u8, why: u8) {
        self.state
            .store(Self::TAKEN | step | why, Ordering::Relaxed);
    }

    /// Whether it is of no node.
    fn is_free(&self) -> bool {
        self.state.load(Ordering::Relaxed) & Self::TAKEN == 0
    }

    fn at(&self) -> u8 {
        self.state.load(Ordering::Relaxed) & Self::STEP
    }

    /// The bits of why what the member declared is or was owed.
    fn why(&self) -> u8 {
        self.state.load(Ordering::Relaxed) & Self::WHY
    }

    /// Whether what the member says in answer to an Interest is news to every row: it was lost, or
    /// was told gone. What stood before this session joined is news to none that asks for no
    /// history.
    fn news(&self) -> bool {
        self.at() != Self::NONE && self.why() & Self::WHY_JOINED == 0
    }

    fn returned(&self) -> bool {
        self.why() & Self::WHY_RETURNED != 0
    }

    /// Whether what the member's loss told gone may be over ([`Self::WHY_GAPPED`]).
    fn is_gapped(&self) -> bool {
        self.why() & Self::WHY_GAPPED != 0
    }

    fn owed(&self) -> bool {
        matches!(self.at(), Self::OWED | Self::HOLED)
    }

    /// Whether an answer of the node is waited for: to the group's ask, or to a subscriber's.
    fn waits(&self) -> bool {
        self.owed() || self.owes_histories()
    }

    /// Whether it owes the tokens that stand: it ended no answer to a subscriber's ask for them, or to the
    /// one for what it said of them since its loss ([`Self::asked_in_vain`]).
    fn owes_tokens(&self) -> bool {
        #[cfg(feature = "liveliness-subscriber")]
        let in_vain = self.has_word(Self::IN_VAIN);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let in_vain = false;
        in_vain
    }

    /// Whether it may have said something of its tokens this node did not hear, and is asked for what it
    /// declares by the group's next ask. What a member that stood before this session said by then was
    /// asked for as the session joined, where it is met ahead of its answer to that, and one that
    /// returned and sent nothing meanwhile had its own told again.
    fn may_have_said(&self) -> bool {
        (self.owed() || self.at() == Self::LOST) && self.is_gapped()
    }

    /// Whether it is asked to say its tokens again: it may have said something of them unheard, or owes
    /// those that stand, or came back in the life it was let go of in as its numbers have it. A node
    /// that counts from 0 states the same after as many datagrams of another life, and what a loss told
    /// gone is told there again at that JOIN, to be let go of by the whole answer that leaves it out.
    fn says_again(&self) -> bool {
        const BACK: u8 = NodeDebt::WHY_RETURNED | NodeDebt::WHY_GOES_ON;
        self.may_have_said() || self.owes_tokens() || (self.owed() && self.why() & BACK == BACK)
    }

    /// The group is asked for the members' tokens, ahead of the ask noted last.
    fn tokens_asked(&self) {
        #[cfg(feature = "liveliness-subscriber")]
        self.set_word(Self::TOKENS, Self::ASKED);
    }

    /// The node ended its answer to that ask.
    fn tokens_told(&self) {
        #[cfg(feature = "liveliness-subscriber")]
        if self.has_word(Self::ASKED) {
            self.set_word(Self::TOKENS, Self::TOLD | Self::KNOWS | Self::SAYS);
        }
    }

    /// Whether it ended it.
    fn told_tokens(&self) -> bool {
        #[cfg(feature = "liveliness-subscriber")]
        let told = self.has_word(Self::TOLD);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let told = false;
        told
    }

    /// Whether it says the tokens it holds as it is asked for them ([`Self::SAYS`]).
    fn says_tokens(&self) -> bool {
        #[cfg(feature = "liveliness-subscriber")]
        let says = self.has_word(Self::SAYS);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let says = false;
        says
    }

    /// Whether it goes on in the life it may have said something of its tokens in where this node did not
    /// hear, and has yet to show that it reads the ask for them it had: the tokens that stand are to be
    /// asked for by one that every node reads.
    #[cfg(feature = "liveliness-subscriber")]
    fn is_unread(&self) -> bool {
        self.why() & Self::WHY_LOST == Self::WHY_LOST
            && self.owed()
            && self.has_word(Self::ASKED)
            && !self.has_word(Self::KNOWS | Self::IN_VAIN)
    }

    /// Whether what its loss told gone waits for the words of it that are kept for its JOIN: it goes on in
    /// the life it was let go of in, having sent what this node did not hear.
    fn is_held_back(&self) -> bool {
        const BACK: u8 = NodeDebt::WHY_RETURNED | NodeDebt::WHY_LOST;
        self.why() & BACK == BACK && self.owed()
    }

    /// Whether that ask or its answer was lost: it ended none, and reads such an ask.
    fn lost_tokens(&self) -> bool {
        #[cfg(feature = "liveliness-subscriber")]
        let lost = self.has_word(Self::ASKED) && self.has_word(Self::KNOWS);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let lost = false;
        lost
    }

    fn is(&self, word: u8) -> bool {
        self.beats.load(Ordering::Relaxed) & word != 0
    }

    /// Have `word` stand beside the beats, or stand no more.
    fn has(&self, word: u8, stands: bool) {
        let held = self.beats.load(Ordering::Relaxed) & !word;
        let word = if stands { word } else { 0 };
        self.beats.store(held | word, Ordering::Relaxed);
    }

    /// How many beats are left of the time the node has to answer.
    fn left(&self) -> u8 {
        self.beats.load(Ordering::Relaxed) & Self::LEFT
    }

    /// The node has `beats` of them to answer.
    fn begins(&self, beats: u8) {
        self.has(Self::LEFT | Self::OVER, false);
        self.has(beats.min(Self::LEFT), true);
    }

    /// `beats` more are over: whether they are the last of the time the node had to answer.
    fn passes(&self, beats: u8) -> bool {
        let left = self.left();
        let over = self.owed() && left != 0 && left <= beats;
        self.begins(left.saturating_sub(beats));
        self.has(Self::OVER, over);
        over
    }

    /// Whether what the node declared ends by its answer alone ([`Self::DOUBTED`]).
    fn is_doubted(&self) -> bool {
        self.is(Self::DOUBTED)
    }

    /// Whether the host is to ask at the JOIN heard last.
    fn asks(&self) -> bool {
        self.owed() && self.is(Self::NOW)
    }

    /// A JOIN of the member was heard: what was lost of it is asked for at it, since the last ask too,
    /// whose answer brings none of it, however far off the next by the lease is.
    fn join(&self) {
        self.step(Self::LOST, Self::HOLED);
        self.has(Self::NOW, self.at() == Self::HOLED);
    }

    /// A number of the member's reliable channel was lost. It was said while this session stood, so
    /// what a later answer brings is news of a member that stood before too: which of its tokens the
    /// number bore, and which stood, no answer says, and each is told rather than one never.
    fn lost(&self) {
        self.unheard();
        self.set(self.at(), self.why() & !Self::WHY_JOINED);
    }

    /// Something the member declared is not held whole. Of one that returned and has yet to answer it may
    /// be the end of a token its return told again.
    fn unheard(&self) {
        let (step, why) = match self.at() {
            Self::OWED | Self::HOLED => (Self::HOLED, self.why()),
            // Lost of a member that stands, whatever it was owed for before.
            Self::NONE | Self::HEARD => (Self::LOST, 0),
            at => (at, self.why()),
        };
        self.set(step, why | Self::WHY_LOST);
    }

    /// What was lost of the member may have been the end of the life it was heard in: what it says now
    /// is asked for as of any it is met in.
    fn leapt(&self) {
        self.set(self.at(), self.why() & !Self::WHY_GOES_ON);
    }

    /// What the node said at an address that ended is held as said at one it stands at still, or by an
    /// id it gave to another since: owed now, whatever was asked before, as an answer to that may have
    /// left it out for one the node says at that address.
    fn handed_on(&self) {
        let why = match self.at() {
            Self::OWED | Self::HOLED => self.why(),
            _ => Self::WHY_GAPPED,
        };
        self.set(Self::HOLED, why);
    }

    /// The asks of this session's subscribers for its tokens are not answered to this day: they are
    /// asked for with the group's next, until it ended an answer to that.
    #[cfg(feature = "liveliness-subscriber")]
    fn asked_in_vain(&self) {
        if self.is_unread() {
            // An answer to the last ask on its way yet is not the whole: it says none of its tokens.
            self.set_word(0, Self::IN_VAIN);
            self.step(Self::OWED, Self::HOLED);
        }
        if !self.owes_histories() {
            return;
        }
        self.set_word(Self::HISTORIES, Self::IN_VAIN);
        match self.at() {
            // It stood as they were asked for: news to no subscriber that asked for none.
            Self::NONE | Self::HEARD => self.set(Self::HOLED, Self::WHY_JOINED),
            _ => self.step(Self::OWED, Self::HOLED),
        }
    }

    /// The member began again at its address, and declares what it says from here on alone, its tokens
    /// as it opens. `doubted` is whether it may have gone on instead.
    fn began_again(&self, doubted: bool) {
        self.has(Self::DOUBTED, doubted);
        self.lost();
        self.leapt();
        self.step(Self::LOST, Self::HOLED);
        // The asks its life before owed an answer to ended with that one.
        #[cfg(feature = "liveliness-subscriber")]
        self.set_word(Self::HISTORIES | Self::IN_VAIN, 0);
        if !doubted {
            self.shows_as(0);
        }
    }

    /// The node goes on in the life that showed `shown` ([`Self::shown`]): 0 of one of which no word
    /// was heard yet.
    fn shows_as(&self, shown: u8) {
        #[cfg(feature = "liveliness-subscriber")]
        self.set_word(Self::KIND, shown & Self::KIND);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let _ = shown;
    }

    /// What the node showed of what it reads, in the life it is in.
    fn shown(&self) -> u8 {
        #[cfg(feature = "liveliness-subscriber")]
        let shown = self.histories.load(Ordering::Relaxed) & Self::KIND;
        #[cfg(not(feature = "liveliness-subscriber"))]
        let shown = 0;
        shown
    }

    /// The group was asked, for the members' `tokens` that stand too or not. Whether it is the first ask
    /// for what is owed.
    fn asked(&self, tokens: bool) -> bool {
        self.has(Self::NOW, false);
        // Asked for at another member's JOIN, ahead of its own.
        let lost = self.at() == Self::LOST;
        self.step(Self::LOST, Self::OWED);
        self.step(Self::HOLED, Self::OWED);
        #[cfg(feature = "liveliness-subscriber")]
        {
            self.set_word(Self::TOKENS, 0);
            if tokens && self.owed() && self.owes_histories() {
                // This ask's answer brings what those of the subscribers' own would.
                self.set_word(Self::HISTORIES, Self::IN_VAIN);
            }
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        let _ = tokens;
        lost
    }

    /// The member ended its answer to the last ask, whether its tokens were asked for with it (`asked`)
    /// and whether it said them (`tokens`): whether that was the whole of what is owed. `left`, asked of
    /// an answer with nothing of it lost, is whether it is none of the whole all the same. Where the ask
    /// for it is yet to leave, the last was for none of it.
    fn answered(&self, (asked, tokens): (bool, bool), left: impl FnOnce() -> bool) -> bool {
        if self.is(Self::NOW) {
            return false;
        }
        // One that ends the answer behind none to the ask for its tokens reads no such ask.
        #[cfg(feature = "liveliness-subscriber")]
        let unread = !asked && !tokens && self.at() == Self::OWED && self.is_unread();
        #[cfg(not(feature = "liveliness-subscriber"))]
        let unread = {
            let _ = asked;
            false
        };
        let whole = self.at() == Self::OWED && !unread && !left();
        let to = if whole { Self::HEARD } else { Self::HOLED };
        if whole {
            // The beats of a subscriber's ask go on.
            let left = if self.owes_histories() {
                self.left()
            } else {
                0
            };
            // An answer without its tokens says no better whether they are of a life that is over.
            let doubted = if tokens { 0 } else { Self::DOUBTED };
            self.has(!doubted, false);
            self.has(left, true);
            #[cfg(feature = "liveliness-subscriber")]
            self.set_word(Self::IN_VAIN, 0);
        }
        // It answers in the turn of the asks: what it says from here on is of none.
        #[cfg(feature = "liveliness-subscriber")]
        self.set_word(Self::ASKED, if unread { Self::IN_VAIN } else { 0 });
        self.step(Self::OWED, to);
        whole
    }

    /// From one step to another, for the same cause.
    fn step(&self, from: u8, to: u8) {
        if self.at() == from {
            self.set(to, self.why());
        }
    }
}

/// What is done with the tokens a member is held to declare apart from its own words of them
/// ([`MulticastDispatcher::next_due`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenAct {
    /// Those its loss told gone are told again behind the words kept for its JOIN: it goes on in that life
    /// past what this node did not hear.
    TellAgain,
    /// Those it took back at an address by a word that might have been late end, as its node went on there
    /// since ([`MulticastDispatcher::note_doubt`]): due once.
    TakeBack,
    /// Those it is held to say under no name of its own end, as its node did not answer in the time it had,
    /// or a life of it is over at this address, unless it may have gone on all the while
    /// ([`MulticastDispatcher::doubted_at`]): due once.
    EndFormer,
}

/// Which of the tokens a member holds the end of its answer is the end of
/// ([`MulticastDispatcher::told_tokens`]): one it did not say in it, it holds no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokensTold {
    /// Of none that is known: they are held as they were heard.
    Unknown,
    /// Of those on a key they were asked for on (`crate::declare::remote::RowSaid::apart`).
    Asked,
    /// Of every one.
    Every,
}

/// A row of the table as a test over this crate reads it ([`MulticastDispatcher::rows_read`]).
#[cfg(feature = "test-doors")]
#[derive(Clone, Copy, Debug)]
pub struct RowRead {
    pub src: Option<SocketAddr>,
    /// The id of the member that stands in the row, or of the one that left it last.
    pub zid: Option<SessionZid>,
    /// Where the debt of the member's node stands, and why it is owed (`NodeDebt`).
    pub step: u8,
    pub why: u8,
    /// How many beats of the lease its node has left to answer, and the words beside them.
    pub beats: u8,
    /// The next number of its reliable channel the member's last JOIN stated.
    pub stated: u64,
    /// The next number the row waits for on it, of the first byte's; `None` where no member stands.
    pub next: Option<u64>,
    /// Whether the debt is one of a node that stands.
    pub taken: bool,
    /// The asks for its tokens it has yet to answer, and what it showed of those it reads.
    #[cfg(feature = "liveliness-subscriber")]
    pub tokens: u8,
    /// Whether the member stands and what its node declared is still waited for.
    pub waits: bool,
    /// Whether what its node declared ends by its answer alone.
    pub doubted: bool,
    /// Whether the member stands and its node was met here last ([`MulticastDispatcher::is_met_last`]).
    pub last: bool,
}

/// The next number of the DEFAULT conduit's reliable channel a JOIN states: its own, or that
/// priority's of the pairs it states by priority.
fn next_reliable(
    baseline: &JoinBaseline,
    qos_next_sns: Option<&[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
) -> sn::Sn {
    #[cfg(feature = "transport-qos")]
    if let Some(sns) = qos_next_sns {
        return crate::qos::Priority::DEFAULT.of(sns).reliable;
    }
    #[cfg(not(feature = "transport-qos"))]
    let _ = qos_next_sns;
    sn::from_wire(baseline.next_sn_reliable)
}

/// [`MulticastDispatcher::join_due_ms`] of a table of the debt `owes`, the pause after its last ask over
/// at `paused_ms` and the group's lease `lease_ms`.
#[inline]
fn join_due_ms(owes: &JoinDebt, paused_ms: u64, lease_ms: u64) -> u64 {
    if owes.is(JoinDebt::NONE) {
        let by_lease_ms = owes.again.due_ms(paused_ms, lease_ms);
        if owes.next.is(NextAsk::SET) {
            by_lease_ms.min(owes.next.at_ms(paused_ms, lease_ms))
        } else if owes.next.is(NextAsk::WANTED) {
            0
        } else if owes.holds(JoinDebt::UNMET) {
            by_lease_ms.min(owes.unmet_from_ms(paused_ms, lease_ms))
        } else {
            by_lease_ms
        }
    } else {
        owes.leaves_ms()
    }
}

/// The kinds of this session's declarations a member is yet to be told
/// ([`MulticastDispatcher::owe_kinds`]), the bits of `crate::interest_build::InterestKinds`. A word
/// shared for writes, as the member's debt is; zero in a row no member holds.
#[cfg(feature = "interest-answer")]
#[derive(Default)]
struct Untold(SharedBits);

#[cfg(feature = "interest-answer")]
impl Untold {
    const fn none() -> Self {
        Self(SharedBits::new(0))
    }

    fn owes(&self) -> u8 {
        self.0.load(Ordering::Relaxed)
    }

    fn owe(&self, kinds: u8) {
        self.0.fetch_or(kinds, Ordering::Relaxed);
    }

    fn owe_no_more(&self, kinds: u8) {
        self.0.fetch_and(!kinds, Ordering::Relaxed);
    }
}

/// Say in the log how a group of `members` is named its keys from here on, the `nth` change of it: in
/// full for the `held_by` of its members that have not shown that they hold the list, the `first` named,
/// by number where there is none.
#[cfg(all(feature = "group-key-form", wz_group_frames))]
#[cold]
#[inline(never)]
fn tell_naming(members: usize, first: Option<SocketAddr>, held_by: usize, nth: u32) {
    match first {
        Some(first) => crate::diag_info!(
            "group: its keys go in full: {held_by} of {members} members have not shown that they hold this \
             node's list of keys, the first {first} (change {nth}, told at each doubling)"
        ),
        None => crate::diag_info!(
            "group: the listed keys go by number: all {members} members hold this node's list of \
             keys (change {nth}, told at each doubling)"
        ),
    }
}

/// Say in the log that the member at `src`, the `nth` told of, holds another list than this node's.
#[cfg(all(feature = "group-key-form", wz_group_frames))]
#[cold]
#[inline(never)]
fn tell_other_list(src: SocketAddr, nth: u32) {
    crate::diag_warn!(
        "group member {src}: it numbers keys by a list this node does not read its group by: no \
         such number of it is read here, and it reads none this node's list gives ({nth} so far, \
         told at each doubling)"
    );
}

/// Say in the log that the member of `zid` at `src`, the `nth` told of, is stated by the deployment to
/// hold this node's list and shows that it does not.
#[cfg(all(feature = "group-key-form", wz_group_frames))]
#[cold]
#[inline(never)]
fn tell_unlike_stated(zid: Option<&SessionZid>, src: SocketAddr, nth: u32) {
    crate::diag_warn!(
        "group member {src}: node {} is stated to hold this node's list of keys \
         (zext/key-ids/holders), and what it says shows that it does not: it is named no key by a \
         number while it lives ({nth} so far, told at each doubling)",
        crate::diag::PeerId(zid.map(SessionZid::as_slice))
    );
}

/// The first instant after an ask made at `now_ms` a JOIN counts towards the next.
fn pause_after(now_ms: u64, config: &MulticastConfig) -> u64 {
    crate::dues::deadline_after(now_ms, config.lease_ms / NodeDebt::PAUSE_OF_LEASE)
}

/// The least, in milliseconds, between two JOINs that answer nodes that open again
/// (`JoinDebt`): a few times what a datagram takes to every member of a segment and back.
pub const JOIN_AGAIN_MS: u64 = 5;

/// The most, in milliseconds, between the JOINs that answer nodes that open again and again
/// (`JoinDebt`): ten a second however many those nodes are, and a twenty-fifth of the 2,500 ms
/// between two beacons, which is how long a node that is answered nothing waits
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_JOIN_INTERVAL 2500`).
pub const JOIN_APART_MS: u64 = 100;

/// How long after the JOIN a session begins in its group with its next beacon is due, in milliseconds,
/// each of the [`JOINS_BEGUN`] beacons from there on twice as long after the one before it, while that is
/// less than the group's interval: a node that begins says so more than once, further apart each time, as
/// RFC 6762 has a responder announce what it holds (section 8.3). A member that lost the first JOIN, or
/// one of a build that reads any Close as its node's end and reads that of the first JOIN late, drops all
/// the session sends until the next: for about as long as the loss or the delay lasts, then, and not for an
/// interval of 2,500 ms.
pub const JOIN_BEGUN_MS: u64 = 50;

/// How many beacons are due by [`JOIN_BEGUN_MS`]: the last of them is 1,550 ms behind the first JOIN.
pub const JOINS_BEGUN: u8 = 5;

/// How many addresses a group's table holds of one node, each until its lease is over: an interface or two
/// its transports speak from, and those its last few lives had. A node that opens its transport anew has a
/// new port each time and says no word of the one before, so one that does so again and again would hold
/// a row for each of a lease's.
const ADDRESSES_OF_A_NODE: usize = 8;

/// How many of them follow a JOIN that answers a member met, 200, 600 and 1,400 ms behind it: one that lost
/// the answer hears nothing of this session until another, and its own JOINs, said again, name no life that
/// is not known here. One count however many members are met, and begun anew by each; the JOIN of a
/// member that is known begins none, so two that hear each other end.
pub const JOINS_ANSWERED: u8 = 3;

/// How many JOINs in a row answer members met at an address no member stood at, at once. A node
/// that starts anew with each open has another id, and mostly another port, each time, which nothing
/// tells from a new node: past this many with none given back ([`JOIN_SOON_BACK_MS`]), one more is
/// answered as one that opens again where it was.
const JOIN_SOON_MOST: u8 = 128;

/// How long without a JOIN that answered gives back one of [`JOIN_SOON_MOST`], in milliseconds.
/// zenoh-pico that opens its socket again and again, some fifty times a second, is so answered at
/// once each time, and however many nodes come without end have a hundred such JOINs a second past
/// the first, beside the ten of [`JOIN_APART_MS`].
const JOIN_SOON_BACK_MS: u32 = 10;

/// The least, in milliseconds, between two asks for what a node did not answer in a lease, whose own
/// length is the least where that is more: zenoh-pico's interval between two JOINs. One that answers
/// no Interest is asked for as long as it stands, by the ask and the end of the ask before it, and
/// each other member answers it.
const ASK_APART_MS: u64 = 2_500;

/// How much longer an ask waits for another member's with each member past the second, in
/// milliseconds: more than a datagram takes to every member and its answer back, so most of those
/// that would ask meanwhile hear the first that does.
const ASK_APART_OF_MEMBER_MS: u64 = 10;

/// When what a node declared is asked for again, each datagram of the ask and of the answer being one
/// the group may lose: at beats of the group's lease ([`NodeDebt::PAUSE_OF_LEASE`] of them), none of
/// which a JOIN of the node is waited for, for a lease, whichever node it is of, and from there on
/// a lease or [`ASK_APART_MS`] apart, then twice that and four times it, with no last one: a node
/// that ends no answer has each other member say what it declares again at every ask. What a node
/// that did not answer in the time it had said in a life or at an address that is over ends then,
/// and what its loss told gone in a life that goes on is told there again
/// ([`TokenAct::EndFormer`]).
struct AskAgain(AtomicU8);

impl AskAgain {
    /// The bits of how many beats are left, 0 where nothing is asked for.
    const LEFT: u8 = 0xf;
    /// In their stead where the last is over: the asks go on a lease apart, or [`ASK_APART_MS`], and
    /// at each word more, up to [`Self::APART`], twice as far.
    const APART_FIRST: u8 = Self::APART - 2;
    const APART: u8 = 0xf;
    /// Beside them: the JOIN ahead of the first ask has yet to leave.
    const FIRST: u8 = 1 << 4;
    /// The next ask is due ([`NextAsk`]), and the host has yet to make it.
    const ASKS: u8 = 1 << 5;
    /// The last beat is over, and the host has yet to let go of what was asked for.
    const OVER: u8 = 1 << 6;
    /// Beside it: the host was told so.
    const TOLD: u8 = 1 << 7;

    const fn none() -> Self {
        Self(AtomicU8::new(0))
    }

    fn holds(&self) -> u8 {
        self.0.load(Ordering::Relaxed)
    }

    fn left(&self) -> u8 {
        self.holds() & Self::LEFT
    }

    /// Whether a beat of the lease is under way.
    fn beats(&self) -> bool {
        !matches!(self.left(), 0 | Self::APART_FIRST..=Self::APART)
    }

    /// Ask for up to `beats` of them, or as many as are left of another node's; the first ask goes
    /// behind the next JOIN where it is to come (`first`), and is made already elsewhere.
    fn asks(&self, beats: u8, first: bool) {
        let left = if self.beats() { self.left() } else { 0 };
        let first = if first { Self::FIRST } else { 0 };
        let beside = self.holds() & !Self::LEFT | first;
        self.0.store(beside | left.max(beats), Ordering::Relaxed);
    }

    /// Whether the JOIN ahead of the first ask has yet to leave.
    fn is_first(&self) -> bool {
        self.holds() & Self::FIRST != 0
    }

    /// Nothing is asked for any more.
    fn ends(&self) {
        self.0.store(0, Ordering::Relaxed);
    }

    /// The host is to ask ([`MulticastDispatcher::takes_ask`]).
    fn is_made(&self) {
        self.0.store(self.holds() | Self::ASKS, Ordering::Relaxed);
    }

    /// Whether the host is told to ask, or that the time a node had is over, which it is told once: it
    /// reads there whether it is to ask too ([`Self::ends_beats`]).
    fn tells(&self) -> bool {
        let held = self.holds();
        let (told, tells) = match held & (Self::OVER | Self::TOLD) {
            0 => (held & !Self::ASKS, held & Self::ASKS != 0),
            Self::OVER => (held | Self::TOLD, true),
            // One the host left where it was: it keeps no token, and asked as it was told.
            _ => (held & !(Self::ASKS | Self::OVER | Self::TOLD), false),
        };
        if told != held {
            self.0.store(told, Ordering::Relaxed);
        }
        tells
    }

    /// How many beats the next ask is away: the second follows soon, as one lost datagram is what it
    /// is for, and each after it later.
    fn apart(left: u8) -> u8 {
        if left > 1 && left % 2 == 1 {
            2
        } else {
            1
        }
    }

    /// When the next is due, `paused_ms` being one beat of the lease `lease_ms` after the
    /// last ask: `u64::MAX` for none.
    #[inline]
    fn due_ms(&self, paused_ms: u64, lease_ms: u64) -> u64 {
        match self.left() {
            0 => u64::MAX,
            left => Self::due_of(left, paused_ms, lease_ms),
        }
    }

    /// [`Self::due_ms`] of one whose count says `left`.
    // Out of line: each reader of a due laid it out, and a group none of whose members is asked again
    // reads no more than that none is.
    #[cold]
    #[inline(never)]
    fn due_of(left: u8, paused_ms: u64, lease_ms: u64) -> u64 {
        let beat_ms = lease_ms / NodeDebt::PAUSE_OF_LEASE;
        match left {
            word @ Self::APART_FIRST..=Self::APART => {
                let times = 1_u64.wrapping_shl(word.saturating_sub(Self::APART_FIRST).into());
                let apart_ms = lease_ms.max(ASK_APART_MS).saturating_mul(times);
                paused_ms.saturating_add(apart_ms.saturating_sub(beat_ms))
            }
            left => {
                let past = u64::from(Self::apart(left).saturating_sub(1));
                paused_ms.saturating_add(beat_ms.saturating_mul(past))
            }
        }
    }

    /// It is `now_ms`, or a JOIN left by it, `due_ms` being [`Self::due_ms`]: how many beats are over,
    /// and whether an ask is wanted. `None` where nothing is due.
    fn joined(&mut self, now_ms: u64, due_ms: u64) -> Option<(u8, bool)> {
        let held = *self.0.get_mut();
        if held & Self::FIRST != 0 {
            *self.0.get_mut() = held & !Self::FIRST;
            return Some((0, true));
        }
        if now_ms < due_ms {
            return None;
        }
        let beside = held & !Self::LEFT;
        if !self.beats() {
            let further = self.left().saturating_add(1).min(Self::APART);
            *self.0.get_mut() = beside | further;
            return Some((0, true));
        }
        let (left, over) = (held & Self::LEFT, Self::apart(held & Self::LEFT));
        let left = left.saturating_sub(over);
        *self.0.get_mut() = if left == 0 {
            beside | Self::APART_FIRST
        } else {
            beside | left
        };
        Some((over, left != 0))
    }

    /// The time some node had to answer is over.
    fn is_over(&self) {
        self.0.store(self.holds() | Self::OVER, Ordering::Relaxed);
    }

    /// Whether the time some node had to answer is over, and, where it is, whether an ask goes out as
    /// well: told once.
    fn ends_beats(&self) -> Option<bool> {
        let held = self.holds();
        if held & Self::OVER == 0 {
            return None;
        }
        let left = held & !(Self::OVER | Self::TOLD | Self::ASKS);
        self.0.store(left, Ordering::Relaxed);
        Some(held & Self::ASKS != 0)
    }
}

/// The last ask a session made its group, and the one it makes next, for all that is wanted of its
/// members: whatever has it asked, a member met, a number lost or a beat of the lease
/// ([`AskAgain`]), waits for that one. It leaves after a while drawn from the group's number ([`Self::apart_ms`]), so of the
/// members that want the same of the same member one asks and the others, which hear the ask and
/// its answers, take it as theirs ([`MulticastDispatcher::takes_anothers`]); and after a pause since
/// the last, twice as long at each, up to a beat ([`Self::pause_ms`]). A group whose sockets lose
/// the answers would else ask the more, the more it loses.
struct NextAsk {
    /// Whether the group was asked for what its members declared in this session: 0 before it was,
    /// [`ASK_OPENING`] and [`ASKING`], or [`ASK_ENDED`] once told the end of the last ask
    /// ([`MulticastDispatcher::ends_ask`]). Above it, whether that ask was for tokens too
    /// ([`ASK_TOKENS`]), and beside [`ASK_OPENING`] how many subscribers asked for the tokens that
    /// stand ([`ASK_HISTORIES`]).
    asked: AtomicU8,
    /// [`Self::WANTED`], [`Self::SET`], how many were made one soon after another
    /// ([`Self::MADE`]), and what the JOIN heard last was ([`Self::LAST`]).
    word: AtomicU8,
    /// When it is due where that is set, and else when the last was made: in parts of the lease
    /// ([`Self::part_ms`]) of the session's clock, cut to the word.
    at: AtomicU16,
}

impl NextAsk {
    /// Something is wanted of a member that no ask is out for.
    const WANTED: u8 = 1;
    /// When it leaves is drawn.
    const SET: u8 = 1 << 1;
    /// The JOIN heard last is the first word of a member that began again at its address
    /// ([`MulticastDispatcher::began_anew`]).
    const ANEW: u8 = 1 << 2;
    /// The JOIN heard last is of a member met again in the life it was let go of in
    /// ([`MulticastDispatcher::goes_on`]).
    const RESUMED: u8 = 1 << 3;
    /// The JOIN heard last admitted a member in the row that remembered another
    /// ([`MulticastDispatcher::took_over`]).
    const TOOK_OVER: u8 = Self::ANEW | Self::RESUMED;
    /// Where the word says which of the three above the JOIN heard last was, if any.
    const LAST: u8 = Self::TOOK_OVER;
    /// One made, in the bits of how many were.
    const MADE: u8 = 1 << 4;
    const MADES: u8 = 0b111 << 4;
    /// The next is this session's own, whatever the others ask
    /// ([`MulticastDispatcher::note_answered`]).
    const OWN: u8 = 1 << 7;
    /// How many pauses there are before the longest, a beat.
    const PAUSES: u8 = 5;

    const fn none() -> Self {
        Self {
            asked: AtomicU8::new(0),
            word: AtomicU8::new(0),
            at: AtomicU16::new(0),
        }
    }

    fn is(&self, bits: u8) -> bool {
        self.word.load(Ordering::Relaxed) & bits != 0
    }

    fn has(&self, bits: u8, stand: bool) {
        let held = self.word.load(Ordering::Relaxed) & !bits;
        let bits = if stand { bits } else { 0 };
        self.word.store(held | bits, Ordering::Relaxed);
    }

    /// An ask is wanted of what a member declared, `beside` with it: its time is drawn anew where the one
    /// drawn is of frames of no member alone ([`MulticastDispatcher::note_unmet`]), which waits longer.
    fn wants(&self, beside: u8) {
        self.unset_unwanted();
        self.has(Self::WANTED | beside, true);
    }

    /// Let go of the time drawn for frames of no member alone, which hid when the last was made: the next
    /// waits for no pause after that one.
    fn unset_unwanted(&self) {
        if self.is(Self::SET) && !self.is(Self::WANTED) {
            self.has(Self::SET | Self::MADES, false);
        }
    }

    /// The JOIN heard last was `what` of [`Self::LAST`], 0 of none.
    fn hears(&self, what: u8) {
        let held = self.word.load(Ordering::Relaxed) & !Self::LAST;
        self.word.store(held | what, Ordering::Relaxed);
    }

    /// Whether the JOIN heard last was `what` of [`Self::LAST`].
    fn heard(&self, what: u8) -> bool {
        self.word.load(Ordering::Relaxed) & Self::LAST == what
    }

    fn made(&self) -> u8 {
        (self.word.load(Ordering::Relaxed) & Self::MADES) / Self::MADE
    }

    /// The part of the lease `lease_ms` the word counts in: its reach is four leases either way.
    const fn part_ms(lease_ms: u64) -> core::num::NonZeroU64 {
        match core::num::NonZeroU64::new(lease_ms >> 13) {
            Some(part) => part,
            None => core::num::NonZeroU64::MIN,
        }
    }

    /// The instant the word names, the one nearest `near_ms`.
    // Out of line: each reader of the next ask's time laid out its two divisions, and the word is read
    // only while asks go on.
    #[cold]
    #[inline(never)]
    fn at_ms(&self, near_ms: u64, lease_ms: u64) -> u64 {
        let part_ms = Self::part_ms(lease_ms);
        let near = near_ms / part_ms;
        let past = self.at.load(Ordering::Relaxed).wrapping_sub(near as u16) as i16;
        near.saturating_add_signed(i64::from(past))
            .saturating_mul(part_ms.get())
    }

    fn set_at(&self, at_ms: u64, lease_ms: u64) {
        let at = at_ms.div_ceil(Self::part_ms(lease_ms).get());
        self.at.store(at as u16, Ordering::Relaxed);
    }

    /// How long after the last of `made` the next may leave, `beat_ms` being a beat of the lease.
    const fn pause_ms(made: u8, beat_ms: u64) -> u64 {
        match made {
            0 => 0,
            made if made < Self::PAUSES => beat_ms >> Self::PAUSES.saturating_sub(made),
            _ => beat_ms,
        }
    }

    /// The longest an ask waits for another member's, in a group of `members` beside this one: none
    /// where no third is there to ask.
    fn apart_ms(members: usize, beat_ms: u64) -> u64 {
        let others = members.saturating_sub(1) as u64;
        others.saturating_mul(ASK_APART_OF_MEMBER_MS).min(beat_ms)
    }

    /// The next leaves with no pause where the last was made two beats before `now_ms`. Looked at in
    /// each step, so the word never names an instant past its reach.
    fn rests(&self, now_ms: u64, lease_ms: u64) {
        if self.made() == 0 || self.is(Self::SET) {
            return;
        }
        let since_ms = now_ms.saturating_sub(self.at_ms(now_ms, lease_ms));
        if since_ms > (lease_ms / NodeDebt::PAUSE_OF_LEASE).saturating_mul(2) {
            self.has(Self::MADES, false);
        }
    }

    /// One was made at `now_ms`.
    fn makes(&self, now_ms: u64, lease_ms: u64) {
        let made = self.made().saturating_add(1).min(Self::PAUSES);
        let beside = self.word.load(Ordering::Relaxed) & Self::LAST;
        self.word
            .store(beside | made.saturating_mul(Self::MADE), Ordering::Relaxed);
        self.set_at(now_ms, lease_ms);
    }
}

// The last pause is a beat, so a session's asks in a lease are no more than its pauses and beats,
// however much is lost and however many members it is lost of.
const _: () = {
    let beat_ms = 1 << 10;
    assert!(NextAsk::pause_ms(NextAsk::PAUSES, beat_ms) == beat_ms);
    let mut made = 1;
    while made < NextAsk::PAUSES {
        let twice = 2 * NextAsk::pause_ms(made, beat_ms);
        assert!(NextAsk::pause_ms(made + 1, beat_ms) == twice);
        made += 1;
    }
    assert!(NextAsk::PAUSES * NextAsk::MADE <= NextAsk::MADES);
};

/// The first get asked of the group that a member may have left with no word, and how many JOINs went
/// ahead of others since ([`MulticastDispatcher::asks_members`]): in the milliseconds of the session's
/// clock cut to the word, the count in the low bits of it, so the get is read as asked up to 7 ms earlier.
struct Unanswered(AtomicU32);

impl Unanswered {
    const JOINS: u32 = 0b111;
    /// How long a member has to answer the first.
    const ANSWERS_MS: u32 = 2 * JOIN_APART_MS as u32;

    const fn none() -> Self {
        Self(AtomicU32::new(0))
    }

    /// When that get was asked, where the next is late enough behind it at `now_ms` to go behind a JOIN:
    /// twice as late after each.
    #[inline]
    fn is_late(&self, now_ms: u64) -> Option<u32> {
        let held = self.0.load(Ordering::Relaxed);
        let (asked_ms, joins) = (held & !Self::JOINS, held & Self::JOINS);
        let waited_ms = (now_ms as u32).wrapping_sub(asked_ms);
        (waited_ms >= Self::ANSWERS_MS << joins).then_some(asked_ms)
    }

    /// Count a JOIN ahead of the next get: `false` once the word counts no more, and none goes.
    fn joins(&self) -> bool {
        let held = self.0.load(Ordering::Relaxed);
        let counted = held & Self::JOINS != Self::JOINS;
        if counted {
            self.0.store(held.wrapping_add(1), Ordering::Relaxed);
        }
        counted
    }

    /// Every member answered those before the one asked at `now_ms`.
    fn asked(&self, now_ms: u64) {
        self.0
            .store(now_ms as u32 & !Self::JOINS, Ordering::Relaxed);
    }
}

/// The JOIN a session owes the members it met since its last left: one debt, however many they are.
/// One met at an address no member stood at is answered at once, whatever its id, whenever the last
/// answer left: it heard none of them, and its first ask ends with no answer where the members it
/// would ask are not known to it yet. One that opens again where it was, under its id or another,
/// waits [`JOIN_AGAIN_MS`] after the last answer, twice as
/// long at each, up to [`JOIN_APART_MS`], until the session answered none for twice that: so where the
/// session says nothing meanwhile. What it says next, it says behind that JOIN, as the member would
/// drop it, and so at most one leaves for each time a member is met.
struct JoinDebt {
    /// Whether it is owed, and when: a word shared for writes, as a member's return is.
    owes: AtomicU8,
    /// How long after the last answer one for members met again leaves.
    apart_ms: u8,
    /// How many more JOINs answer members never met before at once ([`JOIN_SOON_MOST`]).
    soon_left: u8,
    /// The asks one is owed ahead of that a node has yet to answer.
    again: AskAgain,
    /// The last ask and the next. They lie here for the room beside the debt's own bytes: apart they
    /// would take the member table a word further.
    next: NextAsk,
    /// [`JOIN_AGAIN_MS`] after the last JOIN that answered; 0 before that.
    from_ms: u64,
    /// Until when a member that stood as this session joined answers the JOIN it opened with
    /// ([`Self::answered_by`]), 0 before that left.
    opening_ms: u64,
}

// The debt's own bytes and the asks fill one word ahead of its two instants.
const _: () = assert!(core::mem::size_of::<JoinDebt>() == 24, "the debt of a JOIN");

impl JoinDebt {
    const NONE: u8 = 0;
    /// It leaves at once.
    const NOW: u8 = 1;
    /// It leaves at [`Self::due_ms`]: every member it is owed to was met again.
    const LATER: u8 = 2;
    /// Beside either: the host is yet to be told of it ([`MulticastDispatcher::tells_owed_join`]).
    const UNTOLD: u8 = 4;
    /// Beside either: a member that was met waits for it, and not an ask alone.
    const MET: u8 = 8;
    /// Beside any: a frame came from an address no member holds, whose node is to be asked to say who it
    /// is ([`MulticastDispatcher::note_unmet`]).
    const UNMET: u8 = 1 << 4;
    /// Beside any: the ask for it is due, and the host has yet to make it.
    const UNMET_ASKS: u8 = 1 << 5;
    /// Beside any, as a count of two bits: the asks made for such frames since a member was met, or for
    /// two leases.
    const UNMET_MADE: u8 = 1 << 6;
    /// What of the word is no JOIN's.
    const UNMETS: u8 = Self::UNMET | Self::UNMET_ASKS | (3 * Self::UNMET_MADE);

    const AGAIN_MS: u8 = JOIN_AGAIN_MS as u8;
    const APART_MS: u8 = JOIN_APART_MS as u8;

    fn is(&self, when: u8) -> bool {
        self.owes.load(Ordering::Relaxed) & (Self::NOW | Self::LATER) == when
    }

    /// Owe `what` of a JOIN from here on, whatever was owed.
    fn owes(&self, what: u8) {
        let beside = self.owes.load(Ordering::Relaxed) & Self::UNMETS;
        self.owes.store(beside | what, Ordering::Relaxed);
    }

    fn holds(&self, bits: u8) -> bool {
        self.owes.load(Ordering::Relaxed) & bits != 0
    }

    /// How long after the last ask of the group, whatever it was for, one for frames of no member may
    /// leave: a part of the lease longer at each, as the address may be one that is refused, or none
    /// that answers, and every member answers the ask; a lease in the end, as an ask by the lease is.
    fn unmet_pause_ms(&self, lease_ms: u64) -> u64 {
        match self.owes.load(Ordering::Relaxed) / Self::UNMET_MADE {
            0 => 0,
            1 => lease_ms / 32,
            2 => lease_ms / 4,
            _ => lease_ms,
        }
    }

    /// The next such ask leaves with no pause where the last of any was made two leases before `now_ms`.
    /// Looked at in each step, so the word of that time never names one past its reach.
    fn rests_unmet(&self, now_ms: u64, lease_ms: u64) {
        const MADES: u8 = 3 * JoinDebt::UNMET_MADE;
        if !self.holds(MADES) || self.next.is(NextAsk::SET) {
            return;
        }
        let since_ms = now_ms.saturating_sub(self.next.at_ms(now_ms, lease_ms));
        if since_ms > lease_ms.saturating_mul(2) {
            let held = self.owes.load(Ordering::Relaxed);
            self.owes.store(held & !MADES, Ordering::Relaxed);
        }
    }

    /// The frames of no member that came ask for nothing.
    fn unmet_over(&self) {
        let held = self.owes.load(Ordering::Relaxed);
        let over = Self::UNMET | Self::UNMET_ASKS;
        self.owes.store(held & !over, Ordering::Relaxed);
        self.next.unset_unwanted();
    }

    /// A member was met, which may be the node the frames were of: any that come from here on tell of
    /// another.
    fn met_any(&self) {
        let held = self.owes.load(Ordering::Relaxed);
        self.owes.store(held & !Self::UNMETS, Ordering::Relaxed);
        self.next.unset_unwanted();
    }

    /// From when on, `near_ms` being near the last ask, the time of the next such ask is drawn, the while
    /// a node's JOIN is waited for ahead of it. Not before the JOINs the session opens with are over,
    /// which tell its node as soon: a frame more between them, lost, has the next state more than the
    /// session was heard to say in a life before, and so taken for that life gone on.
    #[cold]
    #[inline(never)]
    fn unmet_from_ms(&self, near_ms: u64, lease_ms: u64) -> u64 {
        let last_ms = self.next.at_ms(near_ms, lease_ms).min(near_ms);
        let pause_ms = self.unmet_pause_ms(lease_ms).saturating_sub(JOIN_APART_MS);
        let opened_ms = (self.opening_ms).saturating_add(JOIN_BEGUN_MS << JOINS_BEGUN);
        last_ms.saturating_add(pause_ms).max(opened_ms)
    }

    /// An ask left that has such a node say who it is: this session's, which is to make it (`own`), or
    /// another member's. Counted towards the pause ahead of the next.
    fn unmet_asked(&self, own: bool) {
        let held = self.owes.load(Ordering::Relaxed);
        let made = (held / Self::UNMET_MADE).saturating_add(1).min(3);
        let beside = held & !Self::UNMETS | made.saturating_mul(Self::UNMET_MADE);
        let asks = if own { Self::UNMET_ASKS } else { 0 };
        self.owes.store(beside | asks, Ordering::Relaxed);
    }

    fn none() -> Self {
        Self {
            owes: AtomicU8::new(Self::NONE),
            apart_ms: Self::AGAIN_MS,
            soon_left: JOIN_SOON_MOST,
            again: AskAgain::none(),
            next: NextAsk::none(),
            from_ms: 0,
            opening_ms: 0,
        }
    }

    /// Whether the JOIN of a member met at `now_ms`, whose next number is `next`, says that the member
    /// heard the one this session opened with, and is owed none: it is met while those that stood
    /// answer that one, and it sent before, so it is no JOIN a node opens with. Told of the nodes
    /// that count from 0, as this crate's and zenoh-pico's do; zenoh's opens at any number, so one
    /// past the few a node sends as it opens tells nothing.
    fn answered_by(&self, next: u64, now_ms: u64) -> bool {
        const AS_IT_OPENS: u64 = 1_024;
        now_ms < self.opening_ms && (1..AS_IT_OPENS).contains(&next)
    }

    /// When a debt that waits leaves.
    fn due_ms(&self) -> u64 {
        let wider = self.apart_ms.saturating_sub(Self::AGAIN_MS);
        self.from_ms.saturating_add(u64::from(wider))
    }

    /// When the debt leaves: 0 at once, `u64::MAX` where none is owed.
    fn leaves_ms(&self) -> u64 {
        if self.is(Self::NONE) {
            u64::MAX
        } else if self.is(Self::NOW) {
            0
        } else {
            self.due_ms()
        }
    }

    /// Answer the next member as the first where the session answered none for a while.
    fn rest(&mut self, now_ms: u64) {
        if now_ms >= self.from_ms.saturating_add(2 * JOIN_APART_MS) {
            self.apart_ms = Self::AGAIN_MS;
            self.soon_left = JOIN_SOON_MOST;
        }
    }

    /// Give back one of [`JOIN_SOON_MOST`] for each [`JOIN_SOON_BACK_MS`] since the last JOIN that
    /// answered.
    fn give_back(&mut self, now_ms: u64) {
        // `from_ms` lies [`JOIN_AGAIN_MS`] past that JOIN. Divided in 32 bits, which a 32-bit
        // target does with no call.
        const FULL_MS: u64 = JOIN_SOON_MOST as u64 * JOIN_SOON_BACK_MS as u64;
        let last_ms = self.from_ms.saturating_sub(JOIN_AGAIN_MS);
        let since_ms = now_ms.saturating_sub(last_ms).min(FULL_MS) as u32;
        let back = (since_ms / JOIN_SOON_BACK_MS) as u8;
        self.soon_left = self.soon_left.saturating_add(back).min(JOIN_SOON_MOST);
    }

    /// One leaves that answers members met again: the next waits longer.
    fn widen(&mut self) {
        self.apart_ms = self.apart_ms.saturating_mul(2).min(Self::APART_MS);
    }

    /// Owe one for a member met at `now_ms`, `again` where its address or its id was known. A node
    /// drops what it is sent by one whose JOIN it has not heard, and one that just joined heard none
    /// of the JOINs sent before it did: with no answer to its own it would drop what this session
    /// sends until its next beacon. A member already known is owed nothing, so two that answer each
    /// other end at one JOIN each.
    fn owe(&mut self, now_ms: u64, again: bool) {
        if self.is(Self::NOW) {
            return;
        }
        self.rest(now_ms);
        if !again {
            self.give_back(now_ms);
        }
        let again = again || self.soon_left == 0;
        let waits = again && now_ms < self.due_ms();
        let owes = if waits { Self::LATER } else { Self::NOW };
        self.owes(owes | Self::UNTOLD | Self::MET);
        if waits {
            return;
        }
        if again {
            self.widen();
        } else {
            // One leaves at once for those met again too, and widens nothing of theirs.
            self.soon_left = self.soon_left.saturating_sub(1);
        }
        self.from_ms = now_ms.saturating_add(JOIN_AGAIN_MS);
    }

    /// Owe one ahead of an ask no JOIN of a member calls for, where none is owed: as far from the last
    /// that answered as those of members met again are, so however many addresses end, together or one
    /// after another, the asks for them are as few. Asked again up to the `beats` of its lease's end.
    fn owe_ahead_of_ask(&self, beats: u8) {
        self.again.asks(beats, true);
        if self.is(Self::NONE) {
            self.owes(Self::LATER | Self::UNTOLD);
        }
    }

    /// One left by `now_ms`, to every member met by now or, where not `to_all`, to all but one met
    /// since.
    fn left(&mut self, now_ms: u64, to_all: bool) {
        self.rest(now_ms);
        if self.is(Self::LATER) {
            self.widen();
        }
        // A beacon, or the JOIN the session opens with, that answers no member holds none back.
        if !self.is(Self::NONE) {
            self.from_ms = now_ms.saturating_add(JOIN_AGAIN_MS);
        }
        let now_owed = self.is(Self::NOW);
        self.owes(match (to_all, now_owed) {
            (true, _) => Self::NONE,
            (false, true) => Self::NOW,
            (false, false) => Self::LATER,
        });
        if self.opening_ms == 0 {
            // One that stood answers no later than its own interval, and its JOIN takes a while more.
            self.opening_ms = now_ms.saturating_add(2 * JOIN_APART_MS);
        }
    }
}

/// The bit of the ids a session asks its group under for what its members declared
/// ([`group_ask_id`]), which no entity id a session counts from one reaches: below it lie a part
/// drawn from the session's id and, in the low bits, the ask's own. The answers go to the whole group
/// under the ask's id alone, so a member that takes another's ask as its own
/// (`MulticastDispatcher::takes_anothers`) needs ids that no two members give at once.
pub const GROUP_ASK: InterestId = 1 << 31;
const ASK_NTH_BITS: u32 = 11;
const ASK_NTH: InterestId = (1 << ASK_NTH_BITS) - 1;

/// The id of the `nth` ask the session `own` makes its group.
pub fn group_ask_id(own: &SessionZid, nth: InterestId) -> InterestId {
    let asker = crate::text_hash::hash_apart(0, own.as_slice()) as InterestId;
    GROUP_ASK | asker & !ASK_NTH | nth & ASK_NTH
}

/// Beside the same parts, in the place of [`GROUP_ASK`]: the bit of the id a session asks its group under
/// for each key its members number ([`keys_ask_id`]). No entity id reaches it either.
const GROUP_KEYS_ASK: InterestId = 1 << 30;

/// The id of the ask for each key the members number that goes ahead of the ask `id` of the same session
/// ([`group_ask_id`]). No member takes that one for its own: what it declares is in no answer to it. So its
/// id is not one of those, as a session of an earlier release takes each of them that names no key, and
/// reads the end of an answer as that of all its sender declares.
pub const fn keys_ask_id(id: InterestId) -> InterestId {
    id & !GROUP_ASK | GROUP_KEYS_ASK
}

/// Which session made its group the ask `id`, as its ids say: `None` for an Interest that is no such
/// ask.
pub fn group_asker(id: u64) -> Option<InterestId> {
    let id = InterestId::try_from(id).ok()?;
    (id & GROUP_ASK != 0).then_some(id & !ASK_NTH)
}

/// The group was asked, and not told the end of it.
const ASKING: u8 = 1;
/// The group was told the end of what it was asked last.
const ASK_ENDED: u8 = 2;
/// The group was asked as the session joined it, before it met a member, and by nothing since.
const ASK_OPENING: u8 = 3;
/// The bits of each.
const ASK_STEP: u8 = 0b11;
/// Beside them: the last ask was for the members' tokens too.
const ASK_TOKENS: u8 = 1 << 2;
/// Where, above both, lies how many subscribers asked for the tokens that stand beside
/// [`ASK_OPENING`].
#[cfg(feature = "liveliness-subscriber")]
const ASK_HISTORIES: u32 = 3;
/// Beside all of them: the last ask had one ahead of it for the keys the members number.
const ASK_KEYEXPRS: u8 = 1 << 6;
/// Beside that: the ask for the members' tokens ahead of it was for those on its key too
/// (`crate::group_ask::KeyedAsk::kinds`).
const ASK_KEYS_BESIDE: u8 = 1 << 7;

// What lies beside a step leaves the others as they are.
#[cfg(feature = "liveliness-subscriber")]
const _: () = assert!(
    (NodeDebt::HISTORIES << ASK_HISTORIES) & (ASK_STEP | ASK_KEYEXPRS | ASK_KEYS_BESIDE) == 0
);

/// Why what a node met at its first address declared is owed as it is admitted ([`NodeDebt`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owes {
    /// Nothing: it joined after this session, which hears what it declares.
    Nothing,
    /// It joined after this session, and had sent something by the JOIN it is met by.
    Missed,
    /// It had been let go of while it stood: whether it goes on in that life ([`PeerSlot::life_from`]),
    /// and whether it sent something reliably where this node did not hear, since it was heard last or,
    /// in another life, by the JOIN it is met by.
    Returned { goes_on: bool, gapped: bool },
    /// It stood before this session joined, which asked its group as it did. `missed` where it had
    /// sent something by the JOIN it is met by, which one that joined with this session had not, and
    /// `opening` where no ask was made since that one, whose answer has the tokens it holds.
    Stood { missed: bool, opening: bool },
}

/// What the table notes of the member in a row, where the row's id and role leave room for it
/// (`crate::peer_row::PeerCommon::noted`): a field of the row's own would take each of its rows a word
/// more.
#[derive(Default)]
struct MemberNotes {
    /// The next number of its reliable channel the member's JOIN heard last stated, or the last one
    /// heard by then where that JOIN came behind it ([`NodeDebt::began_again`]): its low bits, which
    /// the member's ring is read in. In a row that remembers a member let go of, the last one heard of
    /// it ([`PeerSlot::life_from`]). Its bytes, which are aligned to none.
    stated: [u8; 4],
    /// What the member has shown of the list the session names keys by.
    #[cfg(feature = "group-key-form")]
    list: PeerList,
    /// The kinds of this session's declarations the member is yet to be told.
    #[cfg(feature = "interest-answer")]
    untold: Untold,
}

const _: () = assert!(
    core::mem::size_of::<MemberNotes>() <= 6 && core::mem::align_of::<MemberNotes>() <= 2,
    "what the table notes of a member takes its row bytes of its own"
);

impl MemberNotes {
    fn stated(&self) -> u32 {
        u32::from_ne_bytes(self.stated)
    }

    fn states(&mut self, sent: sn::Sn) {
        self.stated = (sn::to_wire(sent) as u32).to_ne_bytes();
    }
}

/// One peer-table slot: the engine-free per-peer FSM plus the Router-owned
/// membership state (peer ZID + last_seen). `src` is `Some` while the slot
/// holds a live peer (FSM != Free) and `None` when the slot is free.
struct PeerSlot<W: MemberRow> {
    engine: MulticastPeerMachine<PeerBinding>,
    /// The peer's transport SOURCE ADDRESS — the slot's primary key. `Some`
    /// while allocated, `None` when Free. Multicast Frame / KeepAlive /
    /// Close carry no zid on the wire, so the peer is FOUND by its datagram
    /// source address (the zenoh-pico multicast model:
    /// `_z_find_peer_entry(addr)`, peer keyed by `_remote_addr`).
    src: Option<SocketAddr>,
    /// The member's receive row, the one a link keeps for its one peer
    /// (`crate::peer_row::PeerCommon`): its zid and role from its JOIN, its inbound gates on the ring
    /// its JOIN states (zenoh-pico `entry->_sn_res = _z_sn_max(msg->_seq_num_res)`), seeded one
    /// before the JOIN-advertised `next_sn` (§3.2 `init_rx_seq`) and moved by each admitted
    /// frame, the patch level its chains are read under, and when it was last heard against the
    /// lease its JOIN advertised (zenoh-pico `entry->_lease = msg->_lease`,
    /// multicast/rx.c:393/456). Holds a peer iff `src.is_some()`.
    ///
    /// Beside them lies what the table notes of the member ([`MemberNotes`]).
    rx: crate::peer_row::PeerCommon<W::Word, MemberNotes>,
    /// What the group's read keeps of the member's messages between two datagrams, where the
    /// row's type says it keeps them here ([`MemberRow::Chains`]). Empty while no member holds
    /// the row.
    chains: W::Chains,
    /// What the host's watchers of its faces are still to be told of the row's member
    /// ([`MemberRow::Told`]): left as it is when the member goes, since that is when it is to be
    /// told, and keeping the row from the next member while it holds it ([`Self::is_free`]).
    told: W::Told,
    /// Whether what a node declared is owed, and where the asking for it stands: of the node whose
    /// members' rows name this one ([`Standing::debt`]), which need not be the one that stands in it.
    /// As many nodes as rows find one each, so none is ever moved.
    debt: NodeDebt,
    /// What is of the member's address alone, and the row its node's debt is held in.
    standing: Standing,
    /// Whether the JOIN that admitted the member offered next numbers per priority.
    #[cfg(feature = "transport-qos")]
    offered_qos: bool,
    /// §5.21 routing-namespace — this peer's stateful ingress decorator (the
    /// `ENamespace` mirror): strips the namespace from inbound keyexprs and
    /// correlates id-only undeclares against the declares it dropped. PER-PEER
    /// (not one per session) because the dispatcher applies the decorator at the
    /// RAW multicast mint point with NO router id-renormalization above it: the
    /// `blocked_{sub,qry,tok,interest}` + `incomplete` sets are keyed on the
    /// SENDER's wire ids, which collide across peers (interest/token ids are
    /// per-sender counters). zenoh's single per-session `ENamespace` is
    /// collision-safe ONLY because its router de-aliases per-peer ids first
    /// (`api/session.rs:688`); wz multicast has no such router, so the faithful
    /// adaptation keys the correlation per peer — the same `src`/slot key every
    /// other multicast correlation already uses (SN gate, lease, reassembly
    /// chains). Lazily seeded from [`MulticastDispatcher::namespace`] at the
    /// first strip for this peer and CLEARED on [`Self::evict`] so a recycled
    /// slot never inherits a dead peer's blocked-id state.
    ///
    /// In a cell, so the walk of a lent frame reads it through
    /// the table it holds shared while it hands records out.
    #[cfg(feature = "routing-namespace")]
    namespace_ingress: core::cell::RefCell<Option<NamespaceIngress>>,
    /// §5.21 router-multicast-faces (I3a) — this peer's `id -> literal` keyexpr
    /// alias table, populated from the `DeclKexpr` declarations it sends over
    /// the group and read to give its aliased records their literal key as the walk lends them
    /// ([`MulticastDispatcher::absorb_declared_view`]). PER-PEER
    /// because a multicast group multiplexes many senders whose wire ids
    /// collide (peer A's id 5 != peer B's id 5) — the same `src`/slot key every
    /// other multicast correlation already uses (SN gate, lease, reassembly
    /// chains, namespace ingress). CLEARED on [`Self::evict`] so a recycled slot
    /// never inherits a dead peer's aliases. The keyexpr-alias twin of
    /// `namespace_ingress`; zenoh keeps the equivalent per-peer resource table
    /// on each `mcast_faces` `FaceState` (`router.rs` `new_peer_multicast`), but
    /// wz has no per-peer router face upstream of the RX dispatch, so — exactly
    /// as `namespace_ingress` documents — the faithful adaptation keys it per
    /// peer here.
    #[cfg(feature = "multicast-declarations")]
    keyexpr_table: core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
    /// §5.21 router-multicast-faces (sub plane, S1) — this peer's
    /// `sub-id -> literal keyexpr` remote-subscription table, populated from the
    /// `DeclareSubscriber` / `UndeclareSubscriber` declarations it sends over the
    /// group ([`MulticastDispatcher::absorb_declared_view`]) and unioned by
    /// [`MulticastDispatcher::group_sub_keyexprs`] into the group's aggregate
    /// subscriber interest advertised into the unicast mesh (S2). Keyed by the wire
    /// SUB id (NOT the keyexpr) because a wz `UndeclSubscriber` carries only the id
    /// (no keyexpr), so the removal must correlate by id — the id-keyed-withdraw
    /// discipline the unicast client-queryable withdraw plane also uses. PER-PEER
    /// because a multicast group multiplexes many senders whose wire sub ids
    /// collide (peer A's id 5 != peer B's id 5) — the same `src`/slot key every
    /// other multicast correlation uses (SN gate, lease, reassembly chains,
    /// namespace ingress, keyexpr aliases). The keyexpr is resolved to LITERAL
    /// against this peer's `keyexpr_table` at ingest (an aliased id-only sub
    /// declaration is stored as its literal). CLEARED on [`Self::evict`] so a
    /// recycled slot never inherits a dead peer's subscriptions — wz reclaims where
    /// zenoh LEAKS the `mcast_faces` shell (`router.rs:239`, write-only Vec).
    #[cfg(feature = "multicast-declarations")]
    remote_subs: core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
}

impl<W: MemberRow> PeerSlot<W> {
    /// Build a free slot in `slot`, where the dispatcher keeps it, and enter its machine's
    /// initial `Free` leaf.
    ///
    /// The machine is a kilobyte and the slot more. Built as a value and moved (into the slot,
    /// the slot into the array, the array into the dispatcher, the dispatcher out of its
    /// constructor) every one of those was a copy in the frame of a function the construction
    /// passed through, and the two-session image builds a dispatcher in the frame of the function
    /// that spawns its tasks. The machine's own `new_in_place` writes it where it will live, and
    /// so does this for the rest of the slot.
    fn init_in(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let at = slot.as_mut_ptr();
        // Names every field of the slot with no `..`, so one added to the struct stops this from
        // compiling until it is named here, and whoever names it reads it against the writes below.
        let _fields_are_written = |free: &Self| {
            let Self {
                engine: _,
                src: _,
                rx: _,
                chains: _,
                told: _,
                debt: _,
                standing: _,
                #[cfg(feature = "transport-qos")]
                    offered_qos: _,
                #[cfg(feature = "routing-namespace")]
                    namespace_ingress: _,
                #[cfg(feature = "multicast-declarations")]
                    keyexpr_table: _,
                #[cfg(feature = "multicast-declarations")]
                    remote_subs: _,
            } = free;
        };
        // SAFETY: `at` points at storage for one slot that holds no value. The machine is built
        // in its field by `new_in_place`, which writes every field of the engine, and every other
        // field is written below; the list above names each of them. With all written the slot is
        // whole, and it is lent as such.
        let peer = unsafe {
            let engine = &mut *addr_of_mut!((*at).engine)
                .cast::<MaybeUninit<MulticastPeerMachine<PeerBinding>>>();
            MulticastPeerMachine::new_in_place(
                engine,
                MulticastPeerPolicy::new_with_checked_session_id(
                    MULTICAST_PEER_SESSION_ID,
                    PeerBinding::default(),
                ),
            );
            addr_of_mut!((*at).src).write(None);
            crate::peer_row::PeerCommon::write_at(addr_of_mut!((*at).rx), 0);
            addr_of_mut!((*at).chains).write(MemberColumn::EMPTY);
            addr_of_mut!((*at).told).write(MemberTold::EMPTY);
            addr_of_mut!((*at).debt).write(NodeDebt::free());
            addr_of_mut!((*at).standing).write(Standing::left(0));
            #[cfg(feature = "transport-qos")]
            addr_of_mut!((*at).offered_qos).write(false);
            #[cfg(feature = "routing-namespace")]
            addr_of_mut!((*at).namespace_ingress).write(core::cell::RefCell::new(None));
            #[cfg(feature = "multicast-declarations")]
            addr_of_mut!((*at).keyexpr_table)
                .write(core::cell::RefCell::new(hashbrown::HashMap::new()));
            #[cfg(feature = "multicast-declarations")]
            addr_of_mut!((*at).remote_subs)
                .write(core::cell::RefCell::new(hashbrown::HashMap::new()));
            &mut *at
        };
        // W3C SCXML 3.3: enter the initial `Free` leaf.
        peer.engine
            .initialize()
            .unwrap_or_else(|never| match never {});
        peer
    }

    /// Store the per-peer state a JOIN advertises: the per-channel RX SN
    /// baselines (§3.2 `init_rx_seq`: baseline = one before, so the first
    /// frame at exactly `next_sn` passes the half-window gate) and the
    /// announcer's lease window (R311ks). One home, mirroring zenoh-pico's
    /// adjacent copies at both the admit and refresh sites
    /// (multicast/rx.c:388-394 / 453-456).
    fn seed_from_join(
        &mut self,
        baseline: JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
    ) {
        let mask = sn::mask_from_res(baseline.sn_res);
        let next = next_reliable(&baseline, qos_next_sns.as_ref());
        // One that states what it did before may have begun again too, neither life having sent
        // anything reliably: the numbers of its best-effort channel are those it states now.
        let anew =
            self.life(baseline.sn_res, next) == MemberLife::Unknown || self.states_again(next);
        self.reseed(mask, &baseline, qos_next_sns, anew);
        // One that came late says of the member what was heard of it by now, which its next is past.
        let gates = self.rx.gates();
        let late = !gates.admits(crate::qos::Priority::DEFAULT, true, next);
        let past = gates.last_reliable().filter(|_| late).unwrap_or(next);
        self.rx.noted_mut().states(past);
        self.rx.hold_to(baseline.lease_ms);
    }

    /// The gates seeded from `baseline` and the pairs its JOIN states, going back only where `anew`.
    fn reseed(
        &self,
        mask: sn::Sn,
        baseline: &JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        anew: bool,
    ) {
        // R311y227 — a qos peer's JOIN `ext_qos` carries a DISTINCT next-SN pair
        // per priority, so seed each conduit from its OWN origin (NOT the
        // single-origin unicast seed — that would stale-drop a high-priority
        // stream whose SN sits far from the DEFAULT's). A non-qos peer (or a
        // non-`transport-qos` build, where `qos_next_sns` is always `None`) seeds
        // only the DEFAULT conduit from the base 2-channel `next_sn` — identical
        // to the pre-R311y227 2-SN seed.
        #[cfg(feature = "transport-qos")]
        if let Some(pairs) = qos_next_sns {
            self.rx.gates().seed_join_per_priority(mask, &pairs, anew);
            return;
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = qos_next_sns;
        self.rx.gates().seed_join(
            mask,
            sn::from_wire(baseline.next_sn_reliable),
            sn::from_wire(baseline.next_sn_best_effort),
            anew,
        );
    }

    /// Whether the member goes on in the life it was heard in last, as its JOIN that states `sent` next
    /// on the ring of `sn_res` says.
    fn life(&self, sn_res: u8, sent: sn::Sn) -> MemberLife {
        member_life(
            sn_res,
            sent,
            self.rx.gates().last_reliable(),
            self.rx.noted().stated(),
        )
    }

    /// The same of the member let go of in the row by a JOIN from `src`: unknown from any address but
    /// the one it stood at, whose numbers alone the row remembers.
    fn life_from(&self, src: SocketAddr, sn_res: u8, sent: sn::Sn) -> MemberLife {
        if self.rx.remembered_at() == source_hash(src) {
            self.life(sn_res, sent)
        } else {
            MemberLife::Unknown
        }
    }

    /// What the member has shown of the list the session names keys by.
    #[cfg(feature = "group-key-form")]
    #[inline]
    fn list(&self) -> &PeerList {
        &self.rx.noted().list
    }

    /// The kinds of this session's declarations the member is yet to be told.
    #[cfg(feature = "interest-answer")]
    #[inline]
    fn untold(&self) -> &Untold {
        &self.rx.noted().untold
    }

    /// Whether `sent` is just what the member's last JOIN stated.
    fn states_again(&self, sent: sn::Sn) -> bool {
        self.rx.noted().stated() == sn::to_wire(sent) as u32
    }

    /// Whether a new member may take the row: no member stands in it ([`Self::stands`]), and its
    /// told column does not keep it for a change of the member before untold.
    fn is_free(&self) -> bool {
        self.src.is_none() && !self.told.holds()
    }

    /// Whether a member holds the row: it was admitted and has not gone.
    fn stands(&self) -> bool {
        self.src.is_some()
    }

    /// The zid of the member that holds the row, where [`Self::as_member`] names one: read alone,
    /// with nothing else of the row copied.
    fn member_zid(&self) -> Option<&SessionZid> {
        self.rx
            .zid()
            .filter(|_| self.rx.whatami().is_some() && self.src.is_some())
    }

    /// The member that holds the row, as the table reports it; `None` for a row no member holds.
    fn as_member(&self) -> Option<PeerFacts> {
        Some(PeerFacts {
            zid: *self.member_zid()?,
            addr: self.src?,
            whatami: self.rx.whatami()?,
        })
    }

    /// Does this slot hold the given source address (the primary key)?
    fn matches_src(&self, src: SocketAddr) -> bool {
        self.src == Some(src)
    }

    /// Does this slot hold the given peer ZID (the protocol-identity index,
    /// used by [`MulticastDispatcher::peer_state`])?
    fn matches_zid(&self, zid: &[u8]) -> bool {
        SessionZid::new(zid).is_ok_and(|asked| self.rx.zid() == Some(&asked))
    }

    /// The duties this slot's machine recorded since they were last taken.
    fn take_duties(&self) -> Duties {
        self.engine.policy().actions().duties.take()
    }

    /// Admit the peer a validated first JOIN announced into this free slot:
    /// Free -> Discovered, whose `init_rx_seq` seeds the peer from `baseline`,
    /// then Discovered -> Active. The two transitions are driven together
    /// because a multicast peer has no further handshake: a validated JOIN is a
    /// live member (§3.2 "first Join validated" -> steady state Active).
    // Always inlined: its one caller, the JOIN's body, is out of line already.
    #[inline(always)]
    fn admit(
        &mut self,
        src: SocketAddr,
        zid: SessionZid,
        baseline: JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        now_ms: u64,
    ) {
        self.src = Some(src);
        #[cfg(feature = "transport-qos")]
        {
            self.offered_qos = qos_next_sns.is_some();
        }
        // The zid, and the node role the member view reports and the Designated-Router
        // election (§5.21 I3b) filters on, heard now and held to the JOIN's lease.
        self.rx
            .admit(zid, baseline.whatami, baseline.lease_ms, now_ms);
        self.engine
            .process_event(MulticastPeerEvent::PeerDiscovered);
        if self.take_duties().has(PeerBinding::INIT_RX_SEQ) {
            self.seed_from_join(baseline, qos_next_sns);
        }
        self.engine.process_event(MulticastPeerEvent::PeerActivated);
    }

    /// Free the member's row ([`Self::leave`]) and answer its departure. The caller has already
    /// established the peer should leave, and why (`reason`).
    ///
    /// The zid is read before anything is cleared, because once it is gone there is no peer left
    /// to name, and the departure answered when `peer.lost` performed `emit_peer_lost`; a row
    /// that holds no zid has none to answer. The caller tells it: no observer is compiled into
    /// the slot's eviction, so every departure shares this one body. `sender` is the tag the
    /// member's records reached the observer under.
    fn evict(
        &mut self,
        reason: MulticastPeerLostReason,
        sender: u64,
        stood_at: Option<u32>,
    ) -> Option<MulticastPeerLost> {
        let peer = self.rx.zid().copied();
        let owed = self.leave(stood_at);
        peer.filter(|_| owed).map(|peer| MulticastPeerLost {
            peer,
            reason,
            sender,
        })
    }

    /// Free the row its member stands in: its machine through `peer.lost` and `peer.recycle`
    /// back to `Free`, its columns emptied. Whether the machine owed a departure is answered and
    /// not told, so a departure and a link's release free a row by this one body. A member that may
    /// still stand is remembered in the row by `stood_at`, its address (`PeerCommon::remember`).
    ///
    /// The row is reused, not rebuilt: its machine is the chart's pool slot, reused across peers
    /// (`sources/session/multicast_peer.scxml`), and a rebuild writes the whole machine again.
    // Out of line: a departure and a release free a row by this one body, which each inlined.
    #[inline(never)]
    fn leave(&mut self, stood_at: Option<u32>) -> bool {
        self.engine.process_event(MulticastPeerEvent::PeerLost);
        let owed = self.take_duties().has(PeerBinding::PEER_LOST);
        self.engine.process_event(MulticastPeerEvent::PeerRecycle);
        self.src = None;
        // The receive row goes back to holding no peer: its role, its lease and its negotiated patch
        // level, and its identity and its gates where it remembers none, so a recycled index can
        // never read a new peer's frames or fragment chains under a dead peer's gates or marker
        // contract: a row that remembers one is cleared before it admits another.
        match stood_at {
            Some(at) => self.rx.remember(at),
            None => self.rx.clear(),
        }
        // A message under way goes with the member that sent it, its buffer with the column.
        self.chains = MemberColumn::EMPTY;
        // §5.21 routing-namespace — drop this peer's blocked-id / incomplete-alias
        // correlation state with the slot so a recycled index can never inherit a
        // dead peer's namespace ingress state (the same recycle-safety the SN /
        // reassembly-chain reset above gives).
        #[cfg(feature = "routing-namespace")]
        {
            *self.namespace_ingress.get_mut() = None;
        }
        // §5.21 router-multicast-faces (I3a) — drop this peer's keyexpr aliases
        // with the slot so a recycled index can never resolve a new peer's
        // id-only Push against a dead peer's declaration (the same recycle-safety
        // the SN / namespace reset above gives; wz reclaims where zenoh leaks the
        // mcast_faces shell).
        #[cfg(feature = "multicast-declarations")]
        {
            *self.keyexpr_table.get_mut() = hashbrown::HashMap::new();
            // §5.21 router-multicast-faces (sub plane) — drop this peer's declared
            // subscriptions with the slot so a recycled index can never advertise a
            // dead peer's interest into the mesh, and the next `group_sub_keyexprs`
            // union no longer counts them (the derive-not-store withdraw path — the
            // forwarder union-refcount then withdraws a keyexpr no live peer holds).
            *self.remote_subs.get_mut() = hashbrown::HashMap::new();
        }
        // The next member of the row is read by no list before its own JOIN says which.
        #[cfg(feature = "group-key-form")]
        {
            self.rx.noted_mut().list = PeerList::free();
        }
        #[cfg(feature = "interest-answer")]
        {
            self.rx.noted_mut().untold = Untold::none();
        }
        owed
    }
}

/// The multicast Router: one session-level FSM plus a pool of per-peer FSMs (the §3.2
/// `multicast_peer_table`): `MAX_PEERS` fixed rows, and when `Grow` is a table that grows
/// ([`TableGrowth`]), rows added past them up to the cap its config states
/// ([`MulticastConfig::max_sessions`]). The host that builds the dispatcher names `Grow`; the
/// default, [`FixedTable`], holds nothing for growth, so a host that never names another links
/// none of it. It names `W` too, the word each member's gates are kept in
/// ([`crate::sn::RxConduitWords`]): a host whose links keep theirs in a word of their runtime's
/// names that word, so a member's frame is judged by the gate a link's is; the default, a cell,
/// serves a host that reaches the dispatcher under `&mut` alone. See the module docs for the division of labour with the engine-free FSMs.
pub struct MulticastDispatcher<
    const MAX_PEERS: usize,
    Grow: TableGrowth = FixedTable,
    W: MemberRow = core::cell::Cell<u64>,
> {
    session: SessionFsmMulticastMachine<SessionBinding>,
    peers: PeerRows<PeerSlot<W>, MAX_PEERS, Grow>,
    /// The row of each member by the address its datagrams come from, kept by a table that grows
    /// and an empty type in one that does not, which scans its few rows and finds one of its spare
    /// rows by their links. Every datagram is
    /// attributed through [`Self::find_by_src`], so a grown table answers it without walking a
    /// thousand rows.
    by_src: Grow::Index<SocketAddr>,
    /// The row the last datagram was attributed to, compared before the index or the scan is
    /// asked ([`Self::find_by_src`]): a group's datagrams come in runs from one member, and each
    /// handler of a datagram asks for its row. A hint, kept in the word the members' gates are,
    /// so the table is read through a shared reference as before: it answers only where its row
    /// holds the datagram's address, so a row freed, or taken by another member, is passed over.
    last_row: W::Word,
    /// How many rows hold a member, kept as a member is admitted and as one leaves: a group's step
    /// asks it to know whether a sweep is due, and every Join asks it against the cap, so neither
    /// walks the rows. Half a word, which leaves the counts below the room beside it.
    members: u32,
    config: MulticastConfig,
    /// Set by the session machine's `enter_running` duty and cleared by its
    /// `release_multicast_link`: whether peers, frames and fragments are
    /// admitted and leases swept.
    running: bool,
    /// The release of the link a member's JOIN ended the session for
    /// ([`Self::take_owed_duties`]): the receive that met the JOIN holds no link.
    owed_release: bool,
    /// The JOIN the session owes the members it met, and what became of its asks of them.
    owes_join: JoinDebt,
    /// The last instant a member met is held to have stood before this session joined
    /// (`Self::stood_before`), 0 before the session's first JOIN left or it met one.
    stood_until_ms: u64,
    /// When the beat after the last ask is over, half of which before it a JOIN counts towards the
    /// next ([`NodeDebt::PAUSE_OF_LEASE`]).
    asks_from_ms: u64,
    /// How many members that may still stand no row remembers any more: a new member took the row
    /// of each. The next node admitted that no row remembers is held one of them
    /// ([`Self::takes_back`]).
    forgotten: u16,
    /// How many of [`Self::members`] are a node's at one more address: the rows of each past its first.
    besides: u16,
    /// How many JOINs found no free row in the peer table ([`JoinRefuse::PeerTableFull`]) since this
    /// dispatcher was built. A peer that is turned away announces itself again each join interval,
    /// so this counts beacons and not peers: it says the table is full, which nothing else does.
    join_refusals: u32,
    /// How many JOINs the node's rule refused for what they advertise
    /// ([`crate::multicast_join::judge_join`]) since this dispatcher was built: a member whose
    /// terms are not the node's is heard from no further, and this is what says so. Beacons, as
    /// [`Self::join_refusals`] counts them.
    incompatible_joins: u32,
    /// How many rows past the fixed ones the host was asked room for beside each, which it keeps
    /// for the table's every session after, as the rows' own memory is kept
    /// ([`EventSink::room_for_member`]): a row grown again after the grown ones were let go of
    /// asks for none.
    ///
    /// [`EventSink::room_for_member`]: crate::driver_loop::EventSink::room_for_member
    // In the 16 bits that name a row, beside the two counts of rows above: a count of 32 took the
    // table a word further.
    seated: u16,
    /// The gets the members may have left with no word.
    unanswered: Unanswered,
    /// §5.21 routing-namespace — the per-session EGRESS prefix (the master
    /// namespace value). `None` until [`Self::set_namespace`] installs it at
    /// bring-up (mirrors the unicast `SessionLinkActions::set_namespace`
    /// config-at-bringup pattern). Read by the AP drive loop at its outbound
    /// chokepoint to namespace local-origin sends, and cloned to seed each
    /// peer's [`PeerSlot::namespace_ingress`] on its first inbound strip. The
    /// egress value + every per-peer ingress derive from THIS one value, so the
    /// egress/ingress prefix can never diverge.
    #[cfg(feature = "routing-namespace")]
    namespace: Option<Namespace>,
    /// The admission gate over every inbound batch, or `None` for a group that admits all. See
    /// [`Self::set_ingress_gate`].
    #[cfg(feature = "multicast-ingress-gate")]
    ingress_gate: Option<MulticastIngressGate>,
    /// The list the numbers of the group's members are read by ([`Self::set_key_list`]).
    #[cfg(feature = "group-key-form")]
    key_list: Option<crate::shared_key_ids::GroupList>,
    /// Whether every member that stands has shown that it holds that list, as of the last step.
    #[cfg(feature = "group-key-form")]
    naming: GroupNaming,
    /// No member lapses before this ([`Self::first_lapse_ms`]): the one due the members share,
    /// raised by the walk that reads them ([`Self::sweep_one`]) and brought down by a member
    /// admitted or restating its lease (`Self::hold_lapse`). A receipt only moves a lapse later and
    /// writes nothing here: the walk made when this comes finds it. 0 until a session's first walk.
    first_lapse_ms: u64,
    /// The least lease a member that stood at the last whole walk of the leases stated
    /// ([`Self::sweep_one`]), or one admitted or restating its lease since (`Self::hold_lapse`);
    /// `u64::MAX` for none: what a group whose keep-alive divides the least lease of the group
    /// reads ([`Self::least_member_lease_ms`]), kept by the walk the leases are judged by, so no
    /// walk of its own is made for it. A member that left another way is counted until the next
    /// walk, which only shortens a tick meanwhile.
    #[cfg(feature = "transport-keepalive")]
    least_lease_ms: u64,
}

/// A group's member table as the walk of its datagrams holds it ([`crate::multicast_rx`]): read
/// through a shared reference while the walk hands its records out ([`Self::get`]), and changed
/// exclusively ([`Self::exclusive`]) only where no hand-out is under way. What the walk writes for
/// each record (a member's gates, the instant it was heard) lies in cells, so the walk writes it through a shared reference too; what changes
/// the rows (a member admitted on its JOIN, a member let go, the table renewed) is made at a point
/// between two hand-outs, before the record that caused it is handed out. So a reader that reaches
/// the table while a record is handed out (its callback, or another thread under the session's lock
/// the hand-out let go of) holds a shared reference beside the walk's shared reference, never beside
/// an exclusive one.
pub struct TableRef<
    't,
    const MAX_PEERS: usize,
    Grow: TableGrowth = FixedTable,
    W: MemberRow = core::cell::Cell<u64>,
> {
    at: core::ptr::NonNull<MulticastDispatcher<MAX_PEERS, Grow, W>>,
    held: core::marker::PhantomData<&'t MulticastDispatcher<MAX_PEERS, Grow, W>>,
}

impl<'t, const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow> TableRef<'t, MAX_PEERS, Grow, W> {
    /// The handle of a table its holder borrows exclusively for `'t`: nothing else reaches it.
    pub fn of(table: &'t mut MulticastDispatcher<MAX_PEERS, Grow, W>) -> Self {
        Self {
            at: core::ptr::NonNull::from(table),
            held: core::marker::PhantomData,
        }
    }

    /// The handle of the table at `table`, which other holders read beside this one
    /// ([`TablePlace`]).
    ///
    /// # Safety
    ///
    /// For as long as the handle lives the table lies whole at `table` and does not move; every
    /// other reference to it is a shared one, made under the lock the handle's holder changes it
    /// under, and let go of before that lock is, and such a reference writes nothing but cells;
    /// and every [`Hold`] the handle is asked with is of that lock: a sink the handle is walked
    /// with takes it in `EventSink::hold`, and holds it as
    /// it answers an event.
    pub unsafe fn at(table: core::ptr::NonNull<MulticastDispatcher<MAX_PEERS, Grow, W>>) -> Self {
        Self {
            at: table,
            held: core::marker::PhantomData,
        }
    }

    /// The table, shared, while `_held` says its lock is: what the walk reads and writes each
    /// record through.
    #[inline(always)]
    pub fn get<'h>(&'h self, _held: Hold<'h>) -> &'h MulticastDispatcher<MAX_PEERS, Grow, W> {
        // SAFETY: the table lies whole at `at` while the handle lives (`Self::of`, `Self::at`),
        // its lock is held (`_held`), and an exclusive reference made through this handle borrows
        // it mutably, so none is live beside this one.
        unsafe { self.at.as_ref() }
    }

    /// [`MulticastDispatcher::join_due_ms`], with no lock held: what a run of reads bounds each
    /// wait by.
    pub fn join_due_ms(&self) -> u64 {
        // SAFETY: the table lies whole at `at` while the handle lives (`Self::of`, `Self::at`). Every
        // other reference to it is a shared one that writes nothing but cells, and the debt's one
        // such is its atomic word; the rest of it is written through `Self::exclusive` alone, which
        // borrows this handle mutably.
        unsafe {
            let at = self.at.as_ptr();
            join_due_ms(&(*at).owes_join, (*at).asks_from_ms, (*at).config.lease_ms)
        }
    }

    /// [`MulticastDispatcher::owes_join`], with no lock held as [`Self::join_due_ms`] is.
    pub fn owes_join(&self) -> bool {
        // SAFETY: as `Self::join_due_ms`'s.
        unsafe { !(*self.at.as_ptr()).owes_join.is(JoinDebt::NONE) }
    }

    /// The table, exclusively, while `_held` says its lock is: what a change of its rows is made
    /// through.
    #[inline(always)]
    pub fn exclusive<'h>(
        &'h mut self,
        _held: Hold<'h>,
    ) -> &'h mut MulticastDispatcher<MAX_PEERS, Grow, W> {
        // SAFETY: the handle is borrowed mutably, so no shared reference made through it is live,
        // and the table's lock is held and nothing handed out for as long as this one is used
        // (`_held`), so no other holder reads the table meanwhile (`Self::at`).
        unsafe { &mut *self.at.as_ptr() }
    }

    /// The table, shared, for what the walk of a member's records keeps of the member's row from
    /// record to record: its namespace, its aliases and the group's gate.
    ///
    /// # Safety
    ///
    /// Nothing is read or written through the reference answered but while the table's lock is
    /// held: the walk holds it again ([`EventSink::hold`](crate::driver_loop::EventSink::hold))
    /// after each record it hands out and before it lets go of what it kept. What no cell keeps
    /// is read without it, as only this handle changes it.
    #[cfg(all(
        any(
            feature = "routing-namespace",
            feature = "multicast-declarations",
            feature = "multicast-ingress-gate",
            all(wz_hears_lists, feature = "reassembly")
        ),
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(always)]
    pub(crate) unsafe fn across_records(&self) -> &MulticastDispatcher<MAX_PEERS, Grow, W> {
        // SAFETY: the table lies whole at `at` while the handle lives, and an exclusive reference
        // made through this handle borrows it mutably; the rest is the caller's contract.
        unsafe { self.at.as_ref() }
    }
}

/// Where a group's member table lies for as long as the group does, across the sessions of its
/// joins: built at the first session ([`Self::prepare`]) and renewed for each after it, so no
/// session of the group builds its rows anew. Its holders reach it
/// through raw places of their own, the stepper of the group's session through a [`TableRef`]
/// ([`Self::handle`]) and its readers by shared references ([`Self::read`]), so no exclusive
/// reference a holder keeps covers the table while another reads it.
pub struct TablePlace<
    const MAX_PEERS: usize,
    Grow: TableGrowth = FixedTable,
    W: MemberRow = core::cell::Cell<u64>,
> {
    built: core::cell::Cell<bool>,
    /// What the table's index of its members hashes under, the session's, kept for the table's
    /// first build: nothing for a table that keeps no index.
    index_keys: Grow::IndexKeys,
    table: core::cell::UnsafeCell<MaybeUninit<MulticastDispatcher<MAX_PEERS, Grow, W>>>,
}

impl<const MAX_PEERS: usize, Grow: TableGrowth<IndexKeys = NoKeys>, W: MemberRow> Default
    for TablePlace<MAX_PEERS, Grow, W>
{
    fn default() -> Self {
        Self::new()
    }
}

/// The places of tables whose members' index needs no keys: the tables that keep none.
impl<const MAX_PEERS: usize, Grow: TableGrowth<IndexKeys = NoKeys>, W: MemberRow>
    TablePlace<MAX_PEERS, Grow, W>
{
    /// A place that holds no table yet, made in `slot`, where it stays: its table's room is left
    /// as it is, so a place of kilobytes is made with no copy of them in a frame.
    pub fn init_in(slot: &mut MaybeUninit<Self>) -> &mut Self {
        Self::init_in_keyed(slot, NoKeys)
    }

    /// A place that holds no table yet.
    pub const fn new() -> Self {
        Self {
            built: core::cell::Cell::new(false),
            index_keys: NoKeys,
            table: core::cell::UnsafeCell::new(MaybeUninit::uninit()),
        }
    }
}

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow> TablePlace<MAX_PEERS, Grow, W> {
    /// [`Self::init_in`] for a table of any growth, whose index of its members hashes under
    /// `index_keys`, the session's ([`TableGrowth::draw_index_keys`]), from its first build on.
    pub fn init_in_keyed(slot: &mut MaybeUninit<Self>, index_keys: Grow::IndexKeys) -> &mut Self {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one place; its flag and keys are written here, and its
        // table is a `MaybeUninit`, whole whatever its bytes hold, so the place is whole once the
        // flag and the keys are.
        unsafe {
            addr_of_mut!((*at).built).write(core::cell::Cell::new(false));
            addr_of_mut!((*at).index_keys).write(index_keys);
            &mut *at
        }
    }

    /// The table for a session over `config`: built in the place at the first, renewed for each
    /// after it ([`MulticastDispatcher::renew`]), its rows kept; and the handle the stepper of the
    /// group's session holds it by, as [`Self::handle`] answers it.
    ///
    /// # Safety
    ///
    /// No reference to the table and no other handle of it is live while it is built or renewed;
    /// from then on, as [`Self::handle`].
    pub unsafe fn prepare(&self, config: MulticastConfig) -> TableRef<'_, MAX_PEERS, Grow, W> {
        let at = self.table.get();
        // SAFETY: nothing else reaches the place now (the caller's contract).
        let slot = unsafe { &mut *at };
        if self.built.replace(true) {
            // SAFETY: the table was built (`built`), and is whole.
            unsafe { slot.assume_init_mut() }.renew(config);
        } else {
            MulticastDispatcher::new_in_place_keyed(slot, config, self.index_keys.clone());
        }
        // SAFETY: the table is built in the place, which the handle borrows; the rest is the
        // caller's contract.
        unsafe { TableRef::at(core::ptr::NonNull::new_unchecked(at.cast())) }
    }

    /// The handle the stepper of the group's session holds the table by; `None` before the table
    /// was built.
    ///
    /// # Safety
    ///
    /// As [`TableRef::at`]: every other reference to the table, while the handle lives, is one
    /// [`Self::read`] answered under the lock the handle's holder changes the table under.
    pub unsafe fn handle(&self) -> Option<TableRef<'_, MAX_PEERS, Grow, W>> {
        if !self.built.get() {
            return None;
        }
        let at = core::ptr::NonNull::new(
            self.table
                .get()
                .cast::<MulticastDispatcher<MAX_PEERS, Grow, W>>(),
        )?;
        // SAFETY: the table is built and lies in the place, which the handle borrows; the rest is
        // the caller's contract.
        Some(unsafe { TableRef::at(at) })
    }

    /// The table, read: `None` before it was built.
    ///
    /// # Safety
    ///
    /// Read under the lock the table's stepper changes it under, and let go of before that lock
    /// is; the reference writes nothing but cells.
    pub unsafe fn read(&self) -> Option<&MulticastDispatcher<MAX_PEERS, Grow, W>> {
        if !self.built.get() {
            return None;
        }
        // SAFETY: the table is built, and no exclusive reference to it is live under the lock
        // (`TableRef::exclusive`, the caller's contract).
        Some(unsafe { (*self.table.get()).assume_init_ref() })
    }
}

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow> Drop
    for TablePlace<MAX_PEERS, Grow, W>
{
    fn drop(&mut self) {
        if self.built.replace(false) {
            // SAFETY: the table was built (`built`), and is dropped once.
            unsafe { self.table.get_mut().assume_init_drop() };
        }
    }
}

/// What the table remembers of a member met again ([`MulticastDispatcher::takes_back`]).
#[derive(Default)]
struct Back {
    /// The free row it was let go of in, of one that goes on in the life it had there, and whether
    /// something it said is not held there.
    own: Option<(usize, bool)>,
    /// What it showed there of what it reads, of one that goes on in that life.
    shown: Option<u8>,
}

/// One walk of a group's members at their lease due ([`MulticastDispatcher::sweep_one`]): the row it
/// reads next, the first lapse of the members it passed that stand, and the least lease they
/// stated.
#[derive(Debug, Clone, Copy)]
pub struct LapseWalk {
    at: usize,
    first_lapse_ms: u64,
    #[cfg(feature = "transport-keepalive")]
    least_lease_ms: u64,
}

impl LapseWalk {
    /// A walk from the first row, with no lapse read yet.
    pub const fn new() -> Self {
        Self {
            at: 0,
            first_lapse_ms: u64::MAX,
            #[cfg(feature = "transport-keepalive")]
            least_lease_ms: u64::MAX,
        }
    }
}

impl Default for LapseWalk {
    fn default() -> Self {
        Self::new()
    }
}

/// The predicate a host installs on a [`MulticastDispatcher`] to admit or drop each inbound
/// message of the group, asked of the message's facts (`crate::judged::JudgedFacts`), whether the
/// walk lent it or a batch held it whole: `true` keeps the message. `Send + Sync` because the
/// dispatcher moves into the drive task and the host keeps the state the predicate reads (its
/// policy) on another thread.
#[cfg(feature = "multicast-ingress-gate")]
pub type MulticastIngressGate =
    alloc::boxed::Box<dyn Fn(&crate::judged::JudgedFacts<'_>) -> bool + Send + Sync>;

/// One declaration a group member sent, read where its frame lies, absorbed into the member's
/// alias table and subscription table (`aliases`, `subs`, cells of its row): an alias bound past
/// `MAX_ALIASES_PER_PEER` or a subscription past `MAX_SUBS_PER_PEER` is refused, a subscription
/// is held as the literal its alias names and one whose alias is unknown is not held, and a
/// retraction removes by id. A keyexpr that does not fit a composed
/// row (`MAX_KEYEXPR_BYTES`) is not absorbed, as the session's own lent tables keep none.
#[cfg(feature = "multicast-declarations")]
fn absorb_declare_view_into(
    aliases: &core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
    subs: &core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
    body: &wz_codecs::declare::DeclareViewVariant<'_>,
) {
    use crate::wireexpr_resolve::{KeyexprRow, MappingSpaces, OwnSpace};
    use wz_codecs::declare::DeclareViewVariant as V;
    match body {
        V::CodecZenohDeclKexpr(d) => {
            let key = crate::wire_id::declared_peer_key(d.id);
            let mut aliases = aliases.borrow_mut();
            if aliases.len() >= MAX_ALIASES_PER_PEER && !aliases.contains_key(&key) {
                return;
            }
            let mut composed = KeyexprRow::new_static();
            let literal = match crate::wireexpr_resolve::resolve_declared_keyexpr_viewed_over(
                &d.keyexpr.body,
                MappingSpaces::peer_only(&aliases),
                None::<&OwnSpace<'_, crate::bounded::Heap>>,
                (&mut composed).into(),
            ) {
                Ok(Some(literal)) => alloc::string::String::from(literal),
                Ok(None) | Err(_) => return,
            };
            aliases.insert(key, literal);
        }
        V::CodecZenohUndeclKexpr(u) => {
            aliases
                .borrow_mut()
                .remove(&crate::wire_id::declared_peer_key(u.id));
        }
        V::CodecZenohDeclSubscriber(d) => {
            let literal = {
                let aliases = aliases.borrow();
                let mut composed = KeyexprRow::new_static();
                match crate::wireexpr_resolve::resolve_wireexpr_viewed(
                    &d.keyexpr.body,
                    MappingSpaces::peer_only(&aliases),
                    (&mut composed).into(),
                ) {
                    Ok(Some(literal)) => alloc::string::String::from(literal),
                    Ok(None) | Err(_) => return,
                }
            };
            let mut subs = subs.borrow_mut();
            if !(subs.len() >= MAX_SUBS_PER_PEER && !subs.contains_key(&d.id)) {
                subs.insert(d.id, literal);
            }
        }
        V::CodecZenohUndeclSubscriber(u) => {
            subs.borrow_mut().remove(&u.id);
        }
        _ => {}
    }
}

/// What the walk of a group member's frame asks of each record before it is lent
/// ([`MulticastDispatcher::member_ingress`]): a Declare is absorbed into the member's tables as it
/// was sent, which hold a member's keys as upstream's router tables hold a multicast face's,
/// namespace and all (`zenoh/src/net/routing/gateway.rs` @
/// `tables.data.hats[region].mcast_faces.push(face.clone());`); then the member's namespace,
/// where the session strips one, judges the record, as upstream strips only on the way to the
/// session (`zenoh/src/net/routing/namespace.rs` @ `impl EPrimitives for ENamespace {`).
#[cfg(all(
    feature = "multicast-declarations",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub(crate) struct MemberIngress<'a> {
    aliases: &'a core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
    subs: &'a core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
    #[cfg(feature = "routing-namespace")]
    namespace: Option<core::cell::RefMut<'a, NamespaceIngress>>,
}

#[cfg(all(
    feature = "multicast-declarations",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
impl crate::lent_ingress::LentIngress for MemberIngress<'_> {
    fn push(&mut self, key: &mut wz_codecs::wireexpr::WireexprView<'_>) -> bool {
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) = self.namespace.as_deref_mut() {
            return crate::lent_ingress::LentIngress::push(namespace, key);
        }
        let _ = key;
        true
    }

    fn keyed(&mut self, key: &mut wz_codecs::wireexpr::WireexprView<'_>) -> bool {
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) = self.namespace.as_deref_mut() {
            return crate::lent_ingress::LentIngress::keyed(namespace, key);
        }
        let _ = key;
        true
    }

    fn declare(&mut self, declare: &mut wz_codecs::declare::DeclareView<'_>) -> bool {
        absorb_declare_view_into(self.aliases, self.subs, &declare.body);
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) = self.namespace.as_deref_mut() {
            return crate::lent_ingress::LentIngress::declare(namespace, declare);
        }
        true
    }

    fn interest(&mut self, interest: &mut wz_codecs::interest::InterestView<'_>) -> bool {
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) = self.namespace.as_deref_mut() {
            return crate::lent_ingress::LentIngress::interest(namespace, interest);
        }
        let _ = interest;
        true
    }
}

/// A group's sink with the dispatcher's ingress gate asked first of each record the walk reads:
/// a record the gate refuses is handed nowhere, and one it keeps is asked of the host's own
/// ingress as any record is. Every other question goes to the host's sink as it is. Built where a
/// group's records are lent (`multicast_rx`'s `Frame` arm and the chain's walk).
#[cfg(all(
    feature = "multicast-ingress-gate",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub(crate) struct GatedSink<'a, F: ?Sized> {
    gate: Option<&'a MulticastIngressGate>,
    sink: &'a mut F,
}

#[cfg(all(
    feature = "multicast-ingress-gate",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
impl<'a, F: crate::driver_loop::EventSink + ?Sized> GatedSink<'a, F> {
    /// `sink`, with `gate` asked first; no gate is `sink` as it is.
    pub(crate) fn new(gate: Option<&'a MulticastIngressGate>, sink: &'a mut F) -> Self {
        Self { gate, sink }
    }
}

// The walk of a payload is the default one, over this sink, so it asks this sink's `admit`.
#[cfg(all(
    feature = "multicast-ingress-gate",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
impl<F: crate::driver_loop::EventSink + ?Sized> crate::driver_loop::EventSink for GatedSink<'_, F> {
    fn event(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.sink.event(event)
    }

    fn hold(&mut self) {
        self.sink.hold()
    }

    fn sends(&mut self, waits: bool, step: crate::thin_call::Step<'_>) -> bool {
        self.sink.sends(waits, step)
    }

    #[cfg(wz_keeps_unmet)]
    fn given(&self) -> crate::wire_id::EntityId {
        self.sink.given()
    }

    #[cfg(wz_keeps_unmet)]
    fn came_after(&mut self, given: crate::wire_id::EntityId) {
        self.sink.came_after(given);
    }

    fn room_for_member(&self) -> bool {
        self.sink.room_for_member()
    }

    fn keeps_requests(&self) -> bool {
        self.sink.keeps_requests()
    }

    fn judges(&self) -> bool {
        self.gate.is_some() || self.sink.judges()
    }

    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> crate::driver_loop::Admission {
        if self.gate.is_some_and(|gate| !gate(facts)) {
            return crate::driver_loop::Admission::Drop;
        }
        if self.sink.judges() {
            self.sink.admit(facts)
        } else {
            crate::driver_loop::Admission::Deliver
        }
    }

    fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
        self.sink.record(record)
    }

    fn takes_asks(&self) -> bool {
        self.sink.takes_asks()
    }

    fn ask_place(&mut self) -> Option<&mut crate::driver_loop::AskPlace> {
        self.sink.ask_place()
    }

    fn hand_asked(&mut self) {
        self.sink.hand_asked();
    }

    fn fragment(&mut self, fragment: crate::driver_loop::InPlaceFragment<'_>) {
        self.sink.fragment(fragment)
    }

    fn takes_another(&mut self) -> bool {
        self.sink.takes_another()
    }

    fn goes_on(&mut self, now_ms: Option<u64>) {
        self.sink.goes_on(now_ms);
    }

    fn leaves_request(&mut self, wire: usize) -> bool {
        self.sink.leaves_request(wire)
    }

    fn leaves_answer(&mut self, head: &[u8], wire: usize) -> bool {
        self.sink.leaves_answer(head, wire)
    }

    fn end_records(&mut self) {
        self.sink.end_records()
    }

    fn takes_units(&mut self, begun: bool) {
        self.sink.takes_units(begun);
    }
}

// A table that does not grow holds no grown row and no index: both are empty types, so nothing a
// table that grows keeps (a vector, a hash map, its hasher's seed) is reachable from it.
const _: () = {
    assert!(
        core::mem::size_of::<<FixedTable as TableGrowth>::Rows<PeerSlot<core::cell::Cell<u64>>>>()
            == 0,
        "a fixed table holds grown rows"
    );
    assert!(
        core::mem::size_of::<<FixedTable as TableGrowth>::Index<SocketAddr>>() == 0,
        "a fixed table holds an index"
    );
};

/// The tables whose members' index needs no keys: the tables that keep none.
impl<const MAX_PEERS: usize, Grow: TableGrowth<IndexKeys = NoKeys>, W: MemberRow>
    MulticastDispatcher<MAX_PEERS, Grow, W>
{
    /// Build a Router with an Idle session and `MAX_PEERS` free slots over
    /// `config`.
    pub fn new(config: MulticastConfig) -> Self {
        Self::new_keyed(config, NoKeys)
    }

    /// [`Self::new`] built inside `slot`: the same dispatcher, written where it will live, so a
    /// caller that keeps it in a cell, a box or a task's state never holds all of it (the
    /// session's machine and `MAX_PEERS` slots, a kilobyte each and more) on its own stack. The
    /// slot may be uninitialised; whatever it held is not dropped.
    pub fn new_in_place(slot: &mut MaybeUninit<Self>, config: MulticastConfig) -> &mut Self {
        Self::new_in_place_keyed(slot, config, NoKeys)
    }
}

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow>
    MulticastDispatcher<MAX_PEERS, Grow, W>
{
    /// [`Self::new`] for a table of any growth, its members' index hashing under `index_keys`,
    /// the session's ([`TableGrowth::draw_index_keys`]).
    pub fn new_keyed(config: MulticastConfig, index_keys: Grow::IndexKeys) -> Self {
        let mut slot = MaybeUninit::uninit();
        Self::new_in_place_keyed(&mut slot, config, index_keys);
        // SAFETY: `new_in_place_keyed` wrote every field of the dispatcher.
        unsafe { slot.assume_init() }
    }

    /// [`Self::new_keyed`] built inside `slot`, as [`Self::new_in_place`] builds.
    pub fn new_in_place_keyed(
        slot: &mut MaybeUninit<Self>,
        config: MulticastConfig,
        index_keys: Grow::IndexKeys,
    ) -> &mut Self {
        let at = slot.as_mut_ptr();
        // Names every field of the dispatcher, for the reason [`PeerSlot::init_in`] names its
        // slot's.
        let _fields_are_written = |dispatcher: &Self| {
            let Self {
                session: _,
                peers: _,
                by_src: _,
                last_row: _,
                members: _,
                config: _,
                running: _,
                owed_release: _,
                owes_join: _,
                stood_until_ms: _,
                asks_from_ms: _,
                forgotten: _,
                besides: _,
                join_refusals: _,
                incompatible_joins: _,
                seated: _,
                unanswered: _,
                #[cfg(feature = "routing-namespace")]
                    namespace: _,
                #[cfg(feature = "multicast-ingress-gate")]
                    ingress_gate: _,
                #[cfg(feature = "group-key-form")]
                    key_list: _,
                #[cfg(feature = "group-key-form")]
                    naming: _,
                first_lapse_ms: _,
                #[cfg(feature = "transport-keepalive")]
                    least_lease_ms: _,
            } = dispatcher;
        };
        // SAFETY: `at` points at storage for one dispatcher that holds no value. Each field is
        // written by its address and the peer slots one at a time in their cells, so no copy of
        // the dispatcher or of its array of slots is built; the list above names each of them.
        // With all written the dispatcher is whole, and it is lent as such.
        let dispatcher = unsafe {
            let session = &mut *addr_of_mut!((*at).session)
                .cast::<MaybeUninit<SessionFsmMulticastMachine<SessionBinding>>>();
            SessionFsmMulticastMachine::new_in_place(
                session,
                SessionFsmMulticastPolicy::new_with_checked_session_id(
                    MULTICAST_SESSION_ID,
                    SessionBinding::default(),
                ),
            );
            let peers = &mut *addr_of_mut!((*at).peers)
                .cast::<MaybeUninit<PeerRows<PeerSlot<W>, MAX_PEERS, Grow>>>();
            PeerRows::init_in(peers, |cell| {
                PeerSlot::init_in(cell);
            });
            addr_of_mut!((*at).by_src).write(
                <Grow::Index<SocketAddr> as RowIndex<SocketAddr>>::empty(index_keys),
            );
            addr_of_mut!((*at).last_row).write(WordCell::new(0));
            addr_of_mut!((*at).members).write(0);
            addr_of_mut!((*at).config).write(config);
            addr_of_mut!((*at).running).write(false);
            addr_of_mut!((*at).owed_release).write(false);
            addr_of_mut!((*at).owes_join).write(JoinDebt::none());
            addr_of_mut!((*at).stood_until_ms).write(0);
            addr_of_mut!((*at).asks_from_ms).write(0);
            addr_of_mut!((*at).forgotten).write(0);
            addr_of_mut!((*at).besides).write(0);
            addr_of_mut!((*at).join_refusals).write(0);
            addr_of_mut!((*at).incompatible_joins).write(0);
            addr_of_mut!((*at).seated).write(0);
            addr_of_mut!((*at).unanswered).write(Unanswered::none());
            #[cfg(feature = "routing-namespace")]
            addr_of_mut!((*at).namespace).write(None);
            #[cfg(feature = "multicast-ingress-gate")]
            addr_of_mut!((*at).ingress_gate).write(None);
            #[cfg(feature = "group-key-form")]
            addr_of_mut!((*at).key_list).write(None);
            #[cfg(feature = "group-key-form")]
            addr_of_mut!((*at).naming).write(GroupNaming::new());
            addr_of_mut!((*at).first_lapse_ms).write(0);
            #[cfg(feature = "transport-keepalive")]
            addr_of_mut!((*at).least_lease_ms).write(u64::MAX);
            &mut *at
        };
        // W3C SCXML 3.3: enter the initial `Idle` leaf.
        dispatcher
            .session
            .initialize()
            .unwrap_or_else(|never| match never {});
        dispatcher
    }
    /// The tag the records of the member in row `idx` reach the observer under, by which it keeps
    /// what each member declared apart ([`MulticastConfig::scope_members`]): the row's place,
    /// counted from one, so no two members that stand have one tag. 0 where the group's members
    /// are not kept apart.
    pub(crate) fn sender_at(&self, idx: usize) -> u64 {
        if self.config.scope_members {
            // A usize fits 64 bits on every target.
            (idx as u64).saturating_add(1)
        } else {
            0
        }
    }

    /// The tag of the member in row `peer_idx` ([`Self::sender_at`]), under which the walk hands
    /// its records, which came on its reliable channel or not (`reliable`): `None` where the group's
    /// members are not kept apart.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn member_sender(&self, peer_idx: usize, reliable: bool) -> Option<u64> {
        let sender = self.config.scope_members.then(|| self.sender_at(peer_idx));
        // A member whose numbers are not read in the session's list says so beside its tag, which
        // every reader of its keys is handed.
        #[cfg(feature = "group-key-form")]
        if let Some(slot) = (self.key_list.as_ref()).and_then(|_| self.peers.get(peer_idx)) {
            // A build that hears nothing of what its members show reads those alone that say the list
            // or are stated to hold it, by its zid or by a form of the group.
            let vouched = || {
                self.key_list
                    .as_ref()
                    .is_some_and(|list| list.forms().vouched)
            };
            let reads = slot.list().is_read(reliable && cfg!(wz_hears_lists))
                || (slot.list().may_hold() && vouched());
            if !reads {
                return sender.map(|sender| sender | crate::wire_id::HOLDS_NO_LIST);
            }
        }
        #[cfg(not(feature = "group-key-form"))]
        let _ = reliable;
        sender
    }

    /// The list the session reads the numbers of this group's members by, and what of a member it
    /// asks for that (call on the owned dispatcher before the drive loop spins, as
    /// [`Self::set_namespace`] is). `None`: no member is judged by the list it says.
    #[cfg(feature = "group-key-form")]
    pub fn set_key_list(&mut self, list: Option<crate::shared_key_ids::GroupList>) {
        self.key_list = list;
    }

    /// The member at `src` said in its JOIN that it names keys by the list of the digest `told`, or
    /// said none. One that holds another list than the session reads its group by is written to the
    /// log, a group of many such at each doubling.
    ///
    /// Whether the group is to be named every key in full from here on: the session names keys by the
    /// list, and this member has not shown that it holds it.
    #[cfg(all(feature = "group-key-form", wz_group_frames))]
    pub(crate) fn hear_list(&mut self, src: SocketAddr, told: Option<u64>) -> bool {
        let said = Said::of(told, self.key_list.as_ref());
        let Some(slot) = self.find_by_src(src).and_then(|idx| self.peers.get(idx)) else {
            return false;
        };
        let named = (self.key_list.as_ref()).is_some_and(|list| list.forms().names);
        // Looked up once for each member the row holds, by its first JOIN.
        if slot.list().said() == Said::Unheard
            && (self.key_list.as_ref().zip(slot.rx.zid()))
                .is_some_and(|(list, zid)| list.is_held_by(zid))
        {
            slot.list().states();
        }
        if slot.list().says(said) {
            self.naming.moved();
            if said == Said::Other {
                if let Some(nth) = self.naming.other_said() {
                    if slot.list().is_stated() {
                        tell_unlike_stated(slot.rx.zid(), src, nth);
                    } else {
                        tell_other_list(src, nth);
                    }
                }
            }
        }
        named && slot.list().shown() != Shown::Holds
    }

    /// The member in row `row` said `record` on its reliable channel: what that shows of the list the
    /// session names the group's keys by is kept. Whether the group is to be named every key in full
    /// from here on by this alone: the member had shown that it holds the list, or was held to it on
    /// the deployment's word, and shows that it lacks it. The caller is to have it so before anything
    /// else is said, as no step of the group may come between. Of any other its JOIN had that said
    /// already (`Self::hear_list`).
    #[cfg(wz_hears_lists)]
    #[cold]
    pub fn hear_shown(
        &self,
        row: usize,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
    ) -> bool {
        use crate::peer_list::Evidence;
        let Some((list, slot)) = self.key_list.as_ref().zip(self.peers.get(row)) else {
            return false;
        };
        let facts = crate::judged::JudgedFacts::of_record(record);
        let numbered = record
            .lent_declare()
            .and_then(crate::driver_loop::LentDeclare::numbered_text);
        let shown = Evidence::of(&facts, numbered, list.entries()).filter(|_| facts.reliable());
        let before = slot.list().shown();
        if let Some(evidence) = shown.filter(|_| slot.list().said() == Said::Silent) {
            slot.list().hears(evidence);
        }
        let now = slot.list().shown();
        if now == before {
            return false;
        }
        self.naming.moved();
        if now != Shown::Lacks || before != Shown::Holds {
            return false;
        }
        if let Some(src) = slot.src.filter(|_| slot.list().is_stated()) {
            if let Some(nth) = self.naming.other_said() {
                tell_unlike_stated(slot.rx.zid(), src, nth);
            }
        }
        true
    }

    /// What the member in row `row` has shown of the session's list.
    #[cfg(all(test, wz_hears_lists, feature = "codec-push"))]
    pub(crate) fn shown_at(&self, row: usize) -> Option<Shown> {
        self.peers.get(row).map(|slot| slot.list().shown())
    }

    /// Whether the records of the member in row `row` are still to show whether it holds the list the
    /// session names the group's keys by, or reads the member by ([`Self::hear_shown`]).
    #[cfg(wz_hears_lists)]
    #[inline]
    pub(crate) fn awaits_shown(&self, row: usize) -> bool {
        (self.key_list.as_ref())
            .and_then(|_| self.peers.get(row))
            .is_some_and(|slot| slot.list().awaits())
    }

    /// Whether the group is named keys by the numbers of the session's list from the step at `now_ms`
    /// on, its JOINs `interval_ms` apart: `None` where the session names none by it. The log is told of
    /// a change ([`GroupNaming::tells`]).
    #[cfg(all(feature = "group-key-form", wz_group_frames))]
    pub(crate) fn names_by_list(&mut self, now_ms: u64, interval_ms: u64) -> Option<bool> {
        self.key_list.as_ref()?.naming()?;
        let Self {
            naming,
            peers,
            members,
            ..
        } = self;
        let peers = &*peers;
        let unshown = || {
            (peers.iter())
                .filter(|peer| peer.stands() && peer.list().shown() != Shown::Holds)
                .filter_map(|peer| peer.src)
        };
        let by_number = naming.step(now_ms, GroupNaming::opening_ms(interval_ms), || {
            *members != 0 && unshown().next().is_none()
        });
        if *members != 0 {
            if let Some(nth) = naming.tells(by_number, now_ms) {
                tell_naming(*members as usize, unshown().next(), unshown().count(), nth);
            }
        }
        Some(by_number)
    }

    /// Whether the member at row `row` numbers its keys by a list this node does not read it by: a
    /// number it says is unknown here however often it is asked, so none is worth an ask.
    #[cfg(feature = "group-key-form")]
    pub fn holds_another_list(&self, row: usize) -> bool {
        self.standing_at(row)
            .is_some_and(|peer| peer.list().said() == Said::Other)
    }

    /// Whether the member at row `row` is held to name its group's keys by the list this session reads
    /// them by, and not only read by it: it showed that it holds the list, or says none and the
    /// deployment vouches for it.
    #[cfg(feature = "group-key-form")]
    pub fn shares_list(&self, row: usize) -> bool {
        (self.key_list.as_ref())
            .zip(self.standing_at(row))
            .is_some_and(|(list, peer)| {
                let vouched = list.forms().vouched && peer.list().said() == Said::Silent;
                vouched || peer.list().shown() == Shown::Holds
            })
    }

    /// Install the admission gate over this group's inbound messages (call on the owned
    /// dispatcher before the drive loop spins, as [`Self::set_namespace`] is). `None` removes it.
    ///
    /// The gate sees each message AFTER the alias pass and the namespace strip, so it judges the
    /// key the application would receive, and a message it refuses never reaches the observer.
    /// Frame bookkeeping is not affected: the frame was admitted by the sequence gate before its
    /// messages are judged, so a refused message costs the group's sequence numbers nothing.
    #[cfg(feature = "multicast-ingress-gate")]
    pub fn set_ingress_gate(&mut self, gate: Option<MulticastIngressGate>) {
        self.ingress_gate = gate;
    }

    /// The admission gate installed ([`Self::set_ingress_gate`]), which the walk of a group's
    /// records asks of each one it lends.
    #[cfg(all(
        feature = "multicast-ingress-gate",
        feature = "codec-join",
        feature = "codec-frame",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn ingress_gate(&self) -> Option<&MulticastIngressGate> {
        self.ingress_gate.as_ref()
    }

    /// The rules the records of the group's members are judged by
    /// ([`MulticastConfig::chain_rules`]).
    // Asked by the group's record walks, which the group's receive (`multicast_rx`) has.
    #[cfg(all(
        feature = "codec-join",
        feature = "codec-frame",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn chain_rules(&self) -> crate::ext_admit::ChainRules {
        self.config.chain_rules
    }

    /// Whether the table admits one more member: the members that stand are fewer than
    /// [`Self::member_cap`].
    fn has_room(&self) -> bool {
        self.active_peers() < self.member_cap()
    }

    /// Count a JOIN turned away for want of room.
    fn count_refusal(&mut self) {
        self.join_refusals = self.join_refusals.saturating_add(1);
    }

    /// Whether `judged` is of the head of a frame that came from an address no member holds, and not
    /// one of a member or of a session that does not run: of a node whose first JOIN is still to come,
    /// as a member met it in the middle of what it says or its first JOIN was lost, one the table had no
    /// room for, or one let go of. Nothing tells the sender that it goes unheard.
    ///
    /// `head` says of `numbers` of its channel that none was lost, which the row that remembers the
    /// member keeps until its JOIN is met ([`Self::frames_missed_by`]).
    #[cfg(wz_group_counts_loss)]
    #[cold]
    pub(crate) fn turned_away_head(
        &self,
        judged: HeadIngest,
        src: SocketAddr,
        head: crate::peer_row::RxHead,
        numbers: u32,
    ) -> bool {
        if judged != HeadIngest::UnknownPeer {
            return false;
        }
        let let_go = self.peers.iter().find(|row| {
            !row.stands() && row.rx.zid().is_some() && row.rx.remembered_at() == source_hash(src)
        });
        if let Some(row) = let_go {
            row.rx.turn_away(head, numbers);
        }
        true
    }

    /// §5.21 routing-namespace — install this session's per-participant keyexpr
    /// namespace at bring-up (call ONCE on the owned dispatcher BEFORE the drive
    /// loop spins; the multicast mirror of the unicast
    /// `SessionLinkActions::set_namespace`). Seeds the EGRESS master value; each
    /// peer's stateful ingress decorator is lazily derived from it on the peer's
    /// first inbound strip, so egress + every per-peer ingress share one prefix
    /// and cannot diverge. Not a post-spawn shared-cell setter — the dispatcher
    /// is single-owned by the loop, so no lock is needed (unlike the unicast
    /// bundle, which is `Arc`-shared at install and thus mutex-guarded).
    ///
    /// Each member's ingress hashes the ids that member chooses under the namespace's keys,
    /// which the caller drew of the session's source ([`Namespace::draw`]).
    #[cfg(feature = "routing-namespace")]
    pub fn set_namespace(&mut self, namespace: Namespace) {
        self.namespace = Some(namespace);
    }

    /// §5.21 routing-namespace — the per-session egress prefix, read by the AP
    /// drive loop's outbound chokepoint to namespace local-origin sends. `None`
    /// when no namespace is installed (the off path: egress is a no-op).
    #[cfg(feature = "routing-namespace")]
    pub fn namespace(&self) -> Option<&OwnedNonWildKeyExpr> {
        self.namespace.as_ref().map(Namespace::prefix)
    }

    /// The namespace ingress of the member in row `peer_idx`, seeded from the session's namespace
    /// the first time, which the walk of a frame it sent asks of each record before it is lent:
    /// `None` on a dispatcher with no namespace. Through the table held shared.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn namespace_scope(
        &self,
        peer_idx: usize,
    ) -> Option<core::cell::RefMut<'_, NamespaceIngress>> {
        let ns = self.namespace.as_ref()?;
        let ingress = self.peers.get(peer_idx)?.namespace_ingress.borrow_mut();
        Some(core::cell::RefMut::map(ingress, |ingress| {
            ingress.get_or_insert_with(|| NamespaceIngress::new(ns.clone()))
        }))
    }

    /// One declaration the member at `src` sent, read where its frame lies, absorbed into that
    /// member's alias table and subscription table (`absorb_declare_view_into`), through the table held shared while the walk hands records out (each
    /// is a cell of the member's row). A keyexpr that does not fit a composed row
    /// (`MAX_KEYEXPR_BYTES`) is not absorbed, as the session's own lent tables keep none. A `src`
    /// no member holds absorbs nothing.
    #[cfg(feature = "multicast-declarations")]
    pub fn absorb_declared_view(
        &self,
        src: SocketAddr,
        body: &wz_codecs::declare::DeclareViewVariant<'_>,
    ) {
        if let Some(slot) = self.find_by_src(src).and_then(|idx| self.peers.get(idx)) {
            absorb_declare_view_into(&slot.keyexpr_table, &slot.remote_subs, body);
        }
    }

    /// The alias table of the member in row `peer_idx`, which the walk of a record it sent reads
    /// the literal of a key it named through its own alias in (`LentWalk::with_aliases`).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn member_aliases(
        &self,
        peer_idx: usize,
    ) -> Option<&core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>> {
        Some(&self.peers.get(peer_idx)?.keyexpr_table)
    }

    /// What the walk of a frame the member in row `peer_idx` sent asks of each record before it is
    /// lent: the member's declarations absorbed as it sent them, then the member's namespace, if
    /// the session strips one.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn member_ingress(&self, peer_idx: usize) -> Option<MemberIngress<'_>> {
        let slot = self.peers.get(peer_idx)?;
        Some(MemberIngress {
            aliases: &slot.keyexpr_table,
            subs: &slot.remote_subs,
            #[cfg(feature = "routing-namespace")]
            namespace: self.namespace_scope(peer_idx),
        })
    }

    /// The session-level FSM state (§3.1 lifecycle observability).
    pub fn session_state(&self) -> SessionFsmMulticastState {
        self.session.get_current_state()
    }

    /// R2859 (§5.23 `adminspace-core`) — the live members of the group, one per
    /// occupied slot, as this peer table holds them: the wz mirror of upstream's
    /// `get_peers()`, which a node's adminspace walks to list each multicast peer
    /// in `sessions[]` (`zenoh/src/net/runtime/adminspace.rs` @
    /// `for mcast_transport in transport_mgr.get_transports_multicast().await {`).
    ///
    /// Read off the table, not rebuilt from the arrival and departure events.
    /// A JOIN from a known address under a new zid is a new peer taking the
    /// slot, and the dispatcher answers it `Refreshed`, which announces nothing,
    /// so a view kept from the events would go on naming the peer that left.
    /// Upstream reads its own table for the same answer
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `pub(super) fn get_peers(&self) -> Vec<TransportPeer> {`).
    ///
    /// Allocation-free, like the table: a host collects it into whatever it
    /// keeps.
    pub fn members(&self) -> impl Iterator<Item = PeerFacts> + '_ {
        self.peers.iter().filter_map(PeerSlot::as_member)
    }

    /// The zid of the member at row `row`, read with nothing else of its row, for each member
    /// [`Self::members`] lists: `None` past the table's last row, `Some(None)` for a row no member
    /// holds. Rows run from 0 with no gap, so a
    /// reader walks them by index until the first `None`, with no iterator of the table's own
    /// shape compiled into it.
    pub fn member_zid_at(&self, row: usize) -> Option<Option<&SessionZid>> {
        self.peers.get(row).map(PeerSlot::member_zid)
    }

    /// The member at row `row` as [`Self::members`] lists it; `None` for a row no member holds
    /// and past the table's last row ([`Self::rows`]).
    pub fn member_at(&self, row: usize) -> Option<PeerFacts> {
        self.peers.get(row).and_then(PeerSlot::as_member)
    }

    /// The told column of row `row` ([`MemberRow::Told`]); `None` past the table's last row.
    pub fn told_at(&self, row: usize) -> Option<&W::Told> {
        self.peers.get(row).map(|peer| &peer.told)
    }

    /// How many rows the table has now: its fixed rows and those grown past them.
    pub fn rows(&self) -> usize {
        self.peers.len()
    }

    /// The row of the member that sends from `src`; `None` where none stands there.
    pub fn row_of(&self, src: SocketAddr) -> Option<usize> {
        self.find_by_src(src)
    }

    /// Whether a JOIN of `terms` from `src` says that a reliable message of the member there was
    /// lost: the number it sends next is past one this node did not hear. Asked before the JOIN is
    /// met, which moves the member's numbers to those it states.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-join",
        feature = "codec-frame",
        feature = "codec-close"
    ))]
    pub(crate) fn join_shows_loss(&self, src: SocketAddr, terms: &JoinTerms) -> bool {
        let (JoinTerms::Agreed {
            baseline,
            qos_next_sns,
        }
        | JoinTerms::OfMember {
            baseline,
            qos_next_sns,
        }) = terms
        else {
            return false;
        };
        let member = self.find_by_src(src).and_then(|row| self.peers.get(row));
        let next = next_reliable(baseline, qos_next_sns.as_ref());
        member.is_some_and(|member| member.rx.gates().lost_before(next))
    }

    /// How many numbers of the member's channels `heard` says were sent and never reached this node:
    /// those its seed passes over, which no frame after it shows. None under zenoh's rule, whose
    /// JOIN seeds nothing, so the next frame shows them; none of a member that began again, whose
    /// numbers say nothing of those before; none of another node at the address. One whose reliable
    /// channel rests states the number it stated before, which is back of none heard: it went on.
    ///
    /// The JOIN a member let go of is back by seeds its channels under either rule. Of the numbers it
    /// passes over those of the frames that arrived meanwhile are no loss
    /// ([`Self::turned_away_head`]): the lost are the expected less the received, as a receiver of
    /// RTP counts them (RFC 3550, 6.4.1). None of one not known to go on from there
    /// (`PeerSlot::life_from`), and none where another node took its row.
    ///
    /// Asked before the JOIN is met, and told where it is taken.
    #[cfg(wz_group_counts_loss)]
    pub(crate) fn frames_missed_by(&self, heard: &HeardJoin) -> u32 {
        let (JoinTerms::Agreed {
            baseline,
            qos_next_sns,
        }
        | JoinTerms::OfMember {
            baseline,
            qos_next_sns,
        }) = &heard.terms
        else {
            return 0;
        };
        let next = next_reliable(baseline, qos_next_sns.as_ref());
        // One further on than a life is known to go passed over what lies between, or is of another.
        let anew = |member: &PeerSlot<W>| {
            member.rx.gates().numbers_anew(next)
                && member.life(baseline.sn_res, next) == MemberLife::Unknown
        };
        let member = (self.find_by_src(heard.src))
            .and_then(|row| self.peers.get(row))
            .filter(|member| member.member_zid() == Some(&heard.zid));
        let (row, turned_away) = match member {
            Some(member) if heard.judges_rejoin || anew(member) => return 0,
            Some(member) => (member, 0),
            None => {
                let back = self.peers.iter().find(|row| {
                    !row.stands()
                        && row.rx.zid() == Some(&heard.zid)
                        && row.life_from(heard.src, baseline.sn_res, next) != MemberLife::Unknown
                });
                let Some(row) = back else {
                    return 0;
                };
                (row, row.rx.turned_away())
            }
        };
        let passed = row.rx.gates().passed_over(
            sn::mask_from_res(baseline.sn_res),
            crate::sn::MulticastRxPair {
                reliable: sn::from_wire(baseline.next_sn_reliable),
                best_effort: sn::from_wire(baseline.next_sn_best_effort),
            },
            qos_next_sns.as_ref(),
        );
        passed.saturating_sub(turned_away)
    }

    /// What each row of the table holds of its member, standing or gone, and what of its node's debt:
    /// what a test over this crate tells one state of a group from another by.
    #[cfg(feature = "test-doors")]
    pub fn rows_read(&self) -> impl Iterator<Item = RowRead> + '_ {
        self.peers.iter().map(|peer| {
            let gates = peer.rx.gates();
            let none = NodeDebt::free();
            let debt = if peer.stands() {
                self.debt_of(peer)
            } else {
                none.shows_as(peer.standing.shown());
                &none
            };
            let admits = |sn: &u64| {
                let sn = sn::from_wire(*sn);
                gates.admits(crate::qos::Priority::DEFAULT, true, sn)
            };
            RowRead {
                src: peer.src,
                zid: peer.rx.zid().copied(),
                step: debt.at(),
                why: debt.why(),
                beats: debt.beats.load(Ordering::Relaxed),
                stated: peer.rx.noted().stated().into(),
                next: (0..=u8::MAX.into()).find(admits).filter(|_| peer.stands()),
                taken: !debt.is_free(),
                #[cfg(feature = "liveliness-subscriber")]
                tokens: debt.histories.load(Ordering::Relaxed),
                waits: peer.stands() && (debt.owed() || debt.at() == NodeDebt::LOST),
                doubted: debt.is_doubted(),
                last: peer.stands() && (!debt.many || peer.standing.is(Standing::LAST)),
            }
        })
    }

    /// The word of the last ask, that of the asks made by the lease, and how many members no row
    /// remembers left: read with [`Self::rows_read`].
    #[cfg(feature = "test-doors")]
    pub fn asked_read(&self) -> (u8, u8, u16) {
        let again = self.owes_join.again.holds();
        (
            self.owes_join.next.asked.load(Ordering::Relaxed),
            again,
            self.forgotten,
        )
    }

    /// The row of the first other address past row `after` the node in row `row` stands at: `None`
    /// for one that stands at one address, as nearly every one does.
    // Out of line: every word about a node at two addresses is read by this one walk of the rows.
    #[inline(never)]
    pub fn row_beside(&self, row: usize, after: Option<usize>) -> Option<usize> {
        let peer = self.standing_at(row)?;
        if !self.debt_of(peer).many {
            return None;
        }
        let zid = peer.rx.zid()?;
        let next = |&at: &usize| at != row && after.is_none_or(|after| at > after);
        self.addresses_of(zid).find(next)
    }

    /// The node that stands at row `row` was met there last of its addresses.
    fn met_last(&self, row: usize) {
        let peer = self.standing_at(row).filter(|peer| self.debt_of(peer).many);
        let Some((peer, zid)) = peer.and_then(|peer| Some((peer, peer.rx.zid()?))) else {
            return;
        };
        for other in self.addresses_of(zid).filter_map(|at| self.peers.get(at)) {
            other.standing.has_no(Standing::LAST);
        }
        peer.standing.has(Standing::LAST);
    }

    /// Whether what the member at row `row` says is of the life its node is in, as far as the addresses
    /// tell: the node stands at this one alone, or was met here last. Nothing on the wire says of a word
    /// from another whether that life said it, or one before whose word came late.
    #[cold]
    pub fn is_met_last(&self, row: usize) -> bool {
        self.standing_at(row)
            .is_none_or(|peer| !self.debt_of(peer).many || peer.standing.is(Standing::LAST))
    }

    /// The rows of the addresses the node `zid` stands at.
    fn addresses_of<'a>(&'a self, zid: &'a SessionZid) -> impl Iterator<Item = usize> + 'a {
        let stands = move |peer: &PeerSlot<W>| peer.stands() && peer.rx.zid() == Some(zid);
        let rows = self.peers.iter().enumerate();
        rows.filter_map(move |(at, peer)| stands(peer).then_some(at))
    }

    /// Whether the node that stands at row `row` was heard no more at its address that ended last once it
    /// was met at another: it moved, or began again there, and does not stand at both. Read as the end
    /// of the address is told.
    #[cold]
    pub fn moved_to(&self, row: usize) -> bool {
        self.debt_at(row)
            .is_some_and(|debt| debt.is(NodeDebt::MOVED))
    }

    /// Of the addresses of the node that stands at row `row`, the row of the one it was heard at longest
    /// ago: a step that comes past the leases of several lets them go in that order, as each step in
    /// time would, and what the node declared ends at the last, where it may be back.
    fn first_to_lapse(&self, row: usize) -> usize {
        let peer = self.standing_at(row);
        let zid = peer
            .filter(|peer| self.debt_of(peer).many)
            .and_then(|peer| peer.rx.zid());
        let heard = |&at: &usize| {
            let due_ms = self.peers.get(at).and_then(|peer| peer.rx.lapse_due_ms());
            (due_ms, self.is_met_last(at))
        };
        zid.and_then(|zid| self.addresses_of(zid).min_by_key(heard))
            .unwrap_or(row)
    }

    /// The row of the address the node `zid` goes on at with what it declared at one that ended: the
    /// one it was heard at last. `None` where it stands nowhere.
    #[cold]
    pub fn heir_of(&self, zid: &SessionZid) -> Option<usize> {
        let heard_ms = |&at: &usize| self.peers.get(at).and_then(|peer| peer.rx.lapse_due_ms());
        self.addresses_of(zid).max_by_key(heard_ms)
    }

    /// The least lease a member that stood at the last whole walk of the leases stated, `None`
    /// where none did: what a group whose keep-alive divides the least lease of the group reads
    /// with its own (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
    /// `static _z_zint_t _z_get_minimum_lease(_z_transport_peer_multicast_slist_t *peers, _z_zint_t local_lease) {`).
    #[cfg(feature = "transport-keepalive")]
    pub fn least_member_lease_ms(&self) -> Option<u64> {
        (self.least_lease_ms != u64::MAX).then_some(self.least_lease_ms)
    }

    /// Number of pool slots currently holding a live peer (the
    /// `multicast_peer_table` occupancy gauge).
    pub fn active_peers(&self) -> usize {
        // The count is the rows a walk finds, and the members an index that counts holds.
        debug_assert_eq!(
            self.members as usize,
            self.by_src.members().unwrap_or_else(|| self
                .peers
                .iter()
                .filter(|p| p.stands())
                .count()),
            "the member count drifted from the rows"
        );
        self.members as usize
    }

    /// The per-peer FSM state for the peer with `zid`, or `None` if no slot
    /// holds it (test / observability helper — the app asks by protocol
    /// identity; the wire RX path attributes by [`peer_state_by_src`]).
    ///
    /// [`peer_state_by_src`]: MulticastDispatcher::peer_state_by_src
    pub fn peer_state(&self, zid: &[u8]) -> Option<MulticastPeerState> {
        self.peers
            .iter()
            .find(|p| p.stands() && p.matches_zid(zid))
            .map(|p| p.engine.get_current_state())
    }

    /// The per-peer FSM state for the peer at source address `src`, or
    /// `None` if no slot holds it (the address-keyed observability mirror of
    /// [`peer_state`](MulticastDispatcher::peer_state)).
    pub fn peer_state_by_src(&self, src: SocketAddr) -> Option<MulticastPeerState> {
        self.find_by_src(src)
            .and_then(|idx| self.peers.get(idx))
            .map(|peer| peer.engine.get_current_state())
    }

    /// The zids of the live on-group peers that announced `whatami=Router` — the
    /// I3b Designated-Router election candidate set the router-hat relays to its
    /// `RouterForwarder`. Router members ONLY: a Client/Peer publisher on the
    /// group is not a bridge candidate, so it never influences which router
    /// bridges the group <-> mesh. Owned `Vec<Vec<u8>>` (the peer table is
    /// bounded by `MAX_PEERS`) so the AP drive loop can snapshot-diff it across
    /// ticks and relay to the forwarder only on a real membership change.
    #[cfg(feature = "multicast-declarations")]
    pub fn router_member_zids(&self) -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        self.peers
            .iter()
            .filter(|p| p.stands() && p.rx.whatami() == Some(WhatAmI::Router))
            .filter_map(|p| p.rx.zid().map(|zid| zid.to_vec()))
            .collect()
    }

    /// §5.21 router-multicast-faces (sub plane, S1) — the DEDUPED union of every
    /// live peer's declared-subscription keyexprs
    /// (`remote_subs`): the group's aggregate subscriber
    /// interest the router-hat relays to its `RouterForwarder` to advertise into the
    /// unicast mesh (S2), so a mesh-side publisher routes a matching Put toward this
    /// router and it reaches the on-group subscriber (resolving the cross-router
    /// reachability limit (a)). whatami-AGNOSTIC — UNLIKE
    /// [`router_member_zids`](Self::router_member_zids), which filters to Router for
    /// the DR election: a Client/Peer subscriber's interest MUST be advertised too
    /// (the DR-candidate set and the subscriber set are different sets). Owned
    /// `Vec<String>` (bounded by `MAX_PEERS * MAX_SUBS_PER_PEER`) so the AP drive
    /// loop can snapshot-diff it across ticks and relay only real membership
    /// changes; the forwarder union-refcounts the aggregate (advertise on first,
    /// withdraw on last), so the returned set is DEDUPED (a keyexpr subscribed by
    /// several peers is one entry — its mesh advertisement is one bubble).
    #[cfg(feature = "multicast-declarations")]
    pub fn group_sub_keyexprs(&self) -> alloc::vec::Vec<alloc::string::String> {
        let mut set: hashbrown::HashSet<alloc::string::String> = hashbrown::HashSet::new();
        for p in self.peers.iter() {
            if !p.stands() {
                continue;
            }
            for ke in p.remote_subs.borrow().values() {
                set.insert(ke.clone());
            }
        }
        set.into_iter().collect()
    }

    /// Whether the session machine has entered Running (its `enter_running`
    /// duty) and not since been released: the gate every admission and the
    /// lease sweep read, and the one a drive loop runs while.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Bring the multicast session up: Idle -> LinkOpening, whose
    /// `open_multicast_link` the returned duties carry for the host to
    /// perform. A `create` outside Idle is a no-op and asks for nothing (the
    /// FSM has no `multicast.create` transition elsewhere).
    ///
    /// A dispatcher whose table cannot hold the cap its config states
    /// ([`Self::stated_cap_fits`]) asks for nothing either and stays Idle, so
    /// no drive loop runs a group under fewer members than its configuration
    /// says; a host that reports the refusal asks `stated_cap_fits` for it.
    pub fn create(&mut self) -> MulticastLinkDuties {
        if self.stated_cap_fits().is_err() {
            return MulticastLinkDuties {
                open: false,
                release: false,
            };
        }
        self.session
            .process_event(SessionFsmMulticastEvent::MulticastCreate);
        self.session_duties(false)
    }

    /// The host's link came up: LinkOpening -> Running, whose `enter_running`
    /// the dispatcher performs itself.
    pub fn notify_link_ready(&mut self) -> MulticastLinkDuties {
        self.session
            .process_event(SessionFsmMulticastEvent::LinkReady);
        self.session_duties(false)
    }

    /// The host's link dropped, or never came up: -> Stopped, from
    /// LinkOpening or Running (§3.1), whose `release_multicast_link` empties
    /// the peer table here and asks the host to close its link.
    pub fn notify_link_lost(&mut self) -> MulticastLinkDuties {
        self.session
            .process_event(SessionFsmMulticastEvent::LinkLost);
        self.session_duties(true)
    }

    /// End the session for a member's JOIN under `known-peer-mismatch = end-transport`: Running
    /// -> Stopped, as [`Self::stop`], every member released and none told, as zenoh deletes the
    /// transport whose reader failed (`io/zenoh-transport/src/multicast/transport.rs` @
    /// `let _ = self.manager.del_transport_multicast(&self.locator).await;`). The link release it
    /// asks is owed to the host that holds the link ([`Self::take_owed_duties`]).
    // Out of line: one JOIN in a group's life takes it.
    #[inline(never)]
    fn end_transport(&mut self) {
        let ended = self.stop();
        self.owed_release |= ended.release();
    }

    /// The link duties a session that ended in a receive owes its link's holder: the release of a
    /// session a member's JOIN ended ([`Self::meet_join`]), once; none otherwise. Owed only where
    /// [`MISMATCH_ENDS_TRANSPORT`] holds, so a holder asks only there.
    pub fn take_owed_duties(&mut self) -> MulticastLinkDuties {
        MulticastLinkDuties {
            open: false,
            release: core::mem::take(&mut self.owed_release),
        }
    }

    /// Tear the multicast session down: Running -> Stopped (§3.3 — no close
    /// handshake), whose `release_multicast_link` empties the peer table here
    /// and asks the host to close its link.
    pub fn stop(&mut self) -> MulticastLinkDuties {
        self.session
            .process_event(SessionFsmMulticastEvent::MulticastStop);
        self.session_duties(false)
    }

    /// Perform what the session machine's duty bodies recorded during the
    /// event just processed, and return the link duties that are the host's.
    ///
    /// The release frees every row a member stands in, by the body a departure frees one by
    /// ([`PeerSlot::leave`]): the peers belonged to the session being released, and a departure
    /// is a Close's or a lease's, so none is reported for them. None of them said it goes, so each
    /// is remembered by its address, and by what it showed of what it reads, as one its lease let go
    /// of is ([`Self::depart`]): it returns when the group's next session meets it
    /// ([`Self::takes_back`]), in the life it was in where it numbers on from there. Where the link was
    /// `lost`, and so is laid again, a grown row that remembers one stays for it; the grown rows of a
    /// session that is stopped go, and whom they remembered is met again as one no row remembers.
    // Out of line: each of the four lifecycle calls inlined a copy, and a step and a join hold
    // two of them each.
    #[inline(never)]
    fn session_duties(&mut self, lost: bool) -> MulticastLinkDuties {
        let duties = self.session.policy().actions().duties.take();
        if duties.has(SessionBinding::ENTER_RUNNING) {
            self.running = true;
        }
        let release = duties.has(SessionBinding::RELEASE_LINK);
        if release {
            self.running = false;
            for row in 0..self.peers.len() {
                let Some(peer) = self.standing_at(row) else {
                    continue;
                };
                let shown = self.debt_of(peer).shown();
                let stood_at = peer.src.map_or(0, source_hash);
                if let Some(peer) = self.peers.get_mut(row) {
                    // A departure owed is dropped: the release is the one fact the host is told.
                    let _ = peer.leave(Some(stood_at));
                    peer.standing = Standing::left(shown);
                }
            }
            for peer in self.peers.iter_mut() {
                peer.debt = NodeDebt::free();
            }
            // While a row's told column keeps it, every row stays, as the change it keeps is told by
            // that row.
            let grown = self.peers.iter().skip(MAX_PEERS);
            let remember = grown.filter(|peer| peer.rx.zid().is_some()).count();
            let told = self.peers.iter().any(|peer| peer.told.holds());
            if !told && (remember == 0 || !lost) {
                let named = u16::try_from(remember).unwrap_or(u16::MAX);
                self.forgotten = self.forgotten.saturating_add(named);
                self.peers.shed_grown();
            }
            self.by_src.cleared();
            self.members = 0;
            self.besides = 0;
            #[cfg(feature = "group-key-form")]
            self.naming.moved();
        }
        MulticastLinkDuties {
            open: duties.has(SessionBinding::OPEN_LINK),
            release,
        }
    }

    /// Meet a JOIN the receive read from source address `src` (§3.1 RxDispatch), whatever it comes
    /// to: one body for every JOIN, the member's row looked up once, by its address.
    ///
    /// The caller has judged the JOIN's terms (`crate::multicast_join::judge_join`) and filtered
    /// the node's own zid. The member is keyed by `src` (the zenoh-pico multicast model,
    /// `_z_find_peer_entry(addr)`): a JOIN of agreed terms from a NEW address admits a member (Free
    /// -> Discovered -> Active), records its zid and stores its baselines (the peer machine's §3.2
    /// `init_rx_seq` duty, with the R311ks per-member lease window); one from a KNOWN address
    /// refreshes its lease and RE-stores the baselines (zenoh-pico re-copies
    /// `_sn_rx_sns` AND `_lease` from every JOIN, multicast/rx.c:453-456 — the announcer's
    /// advertisement is authoritative). Another node's JOIN at a member's address, whatever it
    /// advertises, says the member left it: the member is let go
    /// (`MulticastPeerLostReason::Replaced`) and the node is met as one from an address no member
    /// holds. zenoh-pico reads no id there and goes on with the member's entry
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_z_conduit_sn_list_copy(&entry->_sn_rx_sns, &msg->_next_sn);`), so what the one that left
    /// declared stands for the other. Either way the member's protocol PATCH level is the one
    /// this JOIN announced, `min(CURRENT_PATCH, announced)` (R2417, the private `PeerSlot::patch`
    /// field), so a member announcing a level this build does not implement is read at the level
    /// this build does.
    ///
    /// Under zenoh's rule ([`HeardJoin::judges_rejoin`]) three judgements come first and differ:
    /// another node's JOIN from a member's address is one the group's `known-peer-mismatch` meets;
    /// a JOIN from an address no member holds meets the cap before its terms are read
    /// and is counted in [`Self::join_refusals`] when the table already holds as many members as it
    /// may (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`, ahead of
    /// `if join.version != self.manager.config.version {`); and a member's later JOIN is read
    /// against the one that admitted it and takes nothing from it
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `|| join.ext_qos.is_some() != peer.is_qos()`):
    /// one that states the member's role and lease and offers conduits per priority as it did is a
    /// message heard from the member, any other is refused and counted
    /// ([`Self::incompatible_joins`]) and is one the member can no longer be read by. Its
    /// sequence numbers are left
    /// where the member's frames moved them: a JOIN is sent apart from the frames, so one that
    /// arrives late states numbers behind them.
    ///
    /// A JOIN of refused terms is counted in [`Self::incompatible_joins`] and is one the member at
    /// its address can no longer be read by where the caller's rule says so (`JoinTerms::Refused`).
    /// The group's `known-peer-mismatch` meets such a member: `forget-peer` lets it go, and the
    /// JOIN admits nothing but a replacing node; `end-transport` ends the session
    /// ([`JoinRefuse::EndedTransport`]). Whichever member is let go, at most one a JOIN, `on_evict` is handed its row and what the row keeps of its messages
    /// before the row can be issued again, and its departure is answered in [`JoinMet::left`].
    #[inline]
    pub fn meet_join(
        &mut self,
        join: HeardJoin,
        on_evict: impl FnMut(usize, &mut W::Chains),
    ) -> JoinMet {
        self.meet_join_seated(join, on_evict, || true)
    }

    /// [`Self::meet_join`] for a host that keeps something beside each row: a row grown past the
    /// table's rows is first asked of `room`, which answers whether the host has room for what it
    /// keeps beside it, and a JOIN it has none for is refused as one the table has no row for.
    // Out of line: inlined into the receive's walk, it cost that walk more than the bodies it
    // replaced cost apart.
    #[inline(never)]
    pub fn meet_join_seated(
        &mut self,
        join: HeardJoin,
        mut on_evict: impl FnMut(usize, &mut W::Chains),
        room: impl FnOnce() -> bool,
    ) -> JoinMet {
        let HeardJoin {
            zid,
            src,
            terms,
            judges_rejoin,
            begins,
            #[cfg(feature = "reassembly")]
            patch,
            now_ms,
        } = join;
        debug_assert!(
            ZENOH_JOIN_RULE_BUILT || !judges_rejoin,
            "zenoh's rule stated in a build without it"
        );
        let judges_rejoin = ZENOH_JOIN_RULE_BUILT && judges_rejoin;
        self.owes_join.next.hears(0);
        let mut found = self.find_by_src(src);
        let (agreed, admits) = match terms {
            JoinTerms::Agreed {
                baseline,
                qos_next_sns,
            } => (Some((baseline, qos_next_sns)), true),
            JoinTerms::OfMember {
                baseline,
                qos_next_sns,
            } => (Some((baseline, qos_next_sns)), false),
            JoinTerms::Refused { .. } => (None, false),
        };
        // The member at the JOIN's address the JOIN says can no longer be read as it was admitted,
        // and why: another node's JOIN at its address, which the member has left whatever the rule,
        // terms the node does not share where the rule says they end the member, or under zenoh's
        // rule another role, lease or offer than the admission's. At most one, so one site meets it
        // and its row's release is written once.
        let ends_by_terms = !judges_rejoin && matches!(terms, JoinTerms::Refused { lets_go: true });
        let mismatch = found.and_then(|idx| {
            let peer = self.peers.get(idx)?;
            if !ends_by_terms && peer.rx.zid().is_some_and(|held| *held != zid) {
                return Some((idx, MulticastPeerLostReason::Replaced));
            }
            let changed = match (terms, agreed) {
                (JoinTerms::Refused { lets_go }, _) => lets_go,
                (_, Some((baseline, qos_next_sns))) if judges_rejoin => {
                    #[cfg(feature = "transport-qos")]
                    let same_offer = peer.offered_qos == qos_next_sns.is_some();
                    // A build of one conduit reads no offer, at the admission or here.
                    #[cfg(not(feature = "transport-qos"))]
                    let same_offer = qos_next_sns.is_none();
                    !(same_offer
                        && peer.rx.whatami() == Some(baseline.whatami)
                        && peer.rx.lease_ms() == Some(baseline.lease_ms))
                }
                _ => false,
            };
            // A session that begins at the address on other terms is another life of the node, and
            // shares them or not as a node met there does.
            let why = if begins {
                MulticastPeerLostReason::Replaced
            } else {
                MulticastPeerLostReason::CapabilitiesChanged
            };
            changed.then_some((idx, why))
        });
        let mut left = None;
        if let Some((idx, reason)) = mismatch {
            let replaced = reason == MulticastPeerLostReason::Replaced;
            if !replaced {
                self.note_incompatible_join();
            }
            // Another node's id is terms the member is read by under zenoh's rule alone, and none where the
            // member said that it is over.
            if (judges_rejoin && !begins || !replaced)
                && self.config.known_peer_mismatch.get()
                    == crate::policy::KnownPeerMismatch::EndTransport
            {
                self.end_transport();
                return JoinMet {
                    left: None,
                    outcome: JoinOutcome::Refused(JoinRefuse::EndedTransport),
                };
            }
            left = self.let_go_row(idx, reason, &mut on_evict);
            if begins {
                // It goes on in no life before, and is told gone as by its own Close.
                if let Some(peer) = self.peers.get(idx) {
                    peer.rx.gates().clear();
                }
                if let Some(lost) = &mut left {
                    lost.reason = MulticastPeerLostReason::Closed;
                }
            }
            if !replaced {
                return JoinMet {
                    left,
                    outcome: JoinOutcome::Refused(JoinRefuse::TermsChanged),
                };
            }
            found = None;
        }
        // A full table hears a node at the address it was met at last, and so does one that holds as
        // many of it as it may: the one it was heard from least lately makes room.
        let crowded = || !self.has_room() || self.addresses_of(&zid).count() >= ADDRESSES_OF_A_NODE;
        if found.is_none() && left.is_none() && self.running && admits && crowded() {
            let due_ms = |&at: &usize| self.peers.get(at).and_then(|peer| peer.rx.lapse_due_ms());
            if let Some(idx) = self.addresses_of(&zid).min_by_key(due_ms) {
                left = self.let_go_row(idx, MulticastPeerLostReason::Replaced, &mut on_evict);
            }
        }
        // A replaced member left `found` empty, so this lets go no second one.
        if judges_rejoin && found.is_none() && self.running && !self.has_room() {
            self.count_refusal();
            return JoinMet {
                left,
                outcome: JoinOutcome::Refused(JoinRefuse::PeerTableFull),
            };
        }
        // Terms a member's JOIN is heard by admit no node at an address no member holds.
        let Some((baseline, qos_next_sns)) = agreed.filter(|_| admits || found.is_some()) else {
            self.note_incompatible_join();
            return JoinMet {
                left,
                outcome: JoinOutcome::Refused(JoinRefuse::Unshared),
            };
        };
        if !self.running {
            return JoinMet {
                left,
                outcome: JoinOutcome::SessionNotRunning,
            };
        }
        // What a session begins with states its numbers for good, whatever the rule reads of a member's
        // later JOINs.
        let judges_rejoin = judges_rejoin && !begins;
        let (idx, outcome) = match found {
            Some(idx) => {
                // The row the index found is one of the table's.
                let Some(peer) = self.peers.get(idx) else {
                    return JoinMet {
                        left,
                        outcome: JoinOutcome::Refreshed,
                    };
                };
                let debt = self.debt_of(peer);
                // Its JOIN states the next number it sends: one it sent and this node did not hear is
                // told so with nothing after it, the last of what it said lost.
                let sent = next_reliable(&baseline, qos_next_sns.as_ref());
                let life = peer.life(baseline.sn_res, sent);
                if peer.rx.gates().lost_before(sent) {
                    #[cfg(feature = "group-key-form")]
                    peer.list().missed();
                    peer.standing.has_no(Standing::WHOLE);
                    debt.lost();
                    if life == MemberLife::Unknown {
                        debt.leapt();
                    }
                }
                // One not known to go on may have opened its transport anew, and takes nothing of this
                // session before its JOIN. Under zenoh's rule no JOIN restates the numbers, so none
                // back of those heard is told from one that came late.
                let numbers_anew = peer.rx.gates().numbers_anew(sent);
                let opened_anew = if judges_rejoin {
                    numbers_anew
                } else {
                    life == MemberLife::Unknown
                };
                if !numbers_anew && !opened_anew && peer.standing.settles() {
                    self.owes_join.again.is_over();
                }
                // Half a beat ahead too: zenoh-pico's JOINs come two beats apart, so one is due just as
                // the beat after an ask by the lease is over.
                let half_ms = self.config.lease_ms / (2 * NodeDebt::PAUSE_OF_LEASE);
                let counts = now_ms.saturating_add(half_ms) >= self.asks_from_ms;
                if counts {
                    debt.join();
                }
                // An ask behind a JOIN that has yet to leave is for all it lost by then.
                let asks = counts && debt.asks() && !self.owes_join.again.is_first();
                let began_again = opened_anew && !judges_rejoin;
                // What its old life said ends with that life's lease at the latest.
                let life_ends_ms = peer.rx.lapse_due_ms().filter(|_| began_again);
                if began_again {
                    let doubted = peer.states_again(sent);
                    debt.began_again(doubted);
                    peer.standing.opens(sent == 0);
                    #[cfg(feature = "group-key-form")]
                    {
                        peer.list().begins(sent == 0, qos_next_sns.is_some());
                        self.naming.moved();
                    }
                }
                let paused = pause_after(now_ms, &self.config);
                if asks {
                    let beats = self.owes_join.again.beats();
                    // One whose time to answer is under way or over has no more of it for what it lost since.
                    if debt.left() == 0 && !debt.is(NodeDebt::OVER) {
                        let under_way = self.under_way(now_ms, paused);
                        self.begins(debt, NodeDebt::BEATS.saturating_add(under_way), false);
                    }
                    self.wants_ask();
                    if !beats {
                        self.asks_from_ms = paused;
                    }
                }
                if began_again {
                    self.owes_join.next.hears(NextAsk::ANEW);
                    self.asks_from_ms = self.asks_from_ms.max(paused);
                }
                if opened_anew {
                    self.owes_join.owe(now_ms, true);
                }
                if let Some(ends_ms) = life_ends_ms {
                    let ends_ms = self
                        .peers
                        .get(idx)
                        .map_or(ends_ms, |peer| peer.standing.former_ends(now_ms, ends_ms));
                    self.first_lapse_ms = self.first_lapse_ms.min(ends_ms);
                    let beat_ms = self.config.lease_ms / NodeDebt::PAUSE_OF_LEASE;
                    let beats = ends_ms.saturating_sub(now_ms).checked_div(beat_ms);
                    let beats = beats.unwrap_or(1).clamp(1, NodeDebt::PAUSE_OF_LEASE) as u8;
                    if let Some(debt) = self.debt_at(idx) {
                        self.begins(debt, beats, true);
                    }
                    self.met_last(idx);
                }
                let Some(peer) = self.peers.get_mut(idx) else {
                    return JoinMet {
                        left,
                        outcome: JoinOutcome::Refreshed,
                    };
                };
                // Under zenoh's rule a member's JOIN of its admission's terms is a message heard
                // from it, and seeds nothing.
                if judges_rejoin {
                    peer.rx.heard(now_ms);
                    return JoinMet {
                        left,
                        outcome: JoinOutcome::Refreshed,
                    };
                }
                // Known address: a Join is just another inbound message (§3.2
                // "Active: any msg refresh last_seen"). The FSM stays Active;
                // the baselines re-store from the fresh advertisement.
                peer.rx.heard(now_ms);
                // The role from this JOIN: both the member view and the DR candidate set
                // (§5.21 I3b) must see it.
                peer.rx
                    .admit(zid, baseline.whatami, baseline.lease_ms, now_ms);
                // The re-seed is the Router's refresh, not `init_rx_seq`: the machine
                // states that duty for a peer entering Discovered, and an Active
                // peer's JOIN is another inbound message the machine does not see
                // (Active has no self-transition; last_seen is refreshed the same
                // way). What it re-stores is the announcer's own advertisement, which
                // zenoh-pico re-copies at every JOIN, so a peer that restarted its SN
                // streams is believed rather than refused until its lease runs out.
                peer.seed_from_join(baseline, qos_next_sns);
                // A JOIN may restate a shorter lease.
                self.hold_lapse(baseline.lease_ms, now_ms);
                (idx, JoinOutcome::Refreshed)
            }
            None => {
                let has_room = self.has_room();
                let sent = next_reliable(&baseline, qos_next_sns.as_ref());
                // Where its node stands already: when the address it was heard at last lapses, and
                // whether the JOIN states what the node sent before it was heard there.
                let stands = (self.addresses_of(&zid))
                    .filter_map(|at| self.peers.get(at))
                    .filter_map(|peer| Some((peer.rx.lapse_due_ms()?, peer)))
                    .max_by_key(|(due_ms, _)| *due_ms)
                    .map(|(due_ms, peer)| {
                        let anew = peer.life(baseline.sn_res, sent) == MemberLife::Unknown;
                        (due_ms, peer.standing.debt, anew)
                    });
                let beside = stands.is_some();
                let back = if has_room && !beside {
                    self.takes_back(&zid, (src, baseline.sn_res, sent))
                } else {
                    None
                };
                let returned = back.is_some();
                let Back { own, shown } = back.unwrap_or_default();
                let (own, lost) = own.unzip();
                let stood = self.stood_before(now_ms);
                let asks = self.owes_join.next.asked.load(Ordering::Relaxed) != 0;
                let opening = self.ask_step() == ASK_OPENING;
                // zenoh-pico counts from 0 (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
                // `initial_sn_tx & !_z_sn_modulo_mask(Z_SN_RESOLUTION)`, whose `!` leaves no bit), as
                // this crate does; zenoh from any number
                // (`io/zenoh-transport/src/multicast/establishment.rs` @
                // `reliable: prng.gen_range(0..=max),`), each priority's stated apart.
                let by_priority = qos_next_sns
                    .filter(|_| cfg!(feature = "transport-qos"))
                    .and_then(|sns| sns.iter().map(|next| sn::to_wire(next.reliable)).max());
                let next = by_priority.unwrap_or(0).max(baseline.next_sn_reliable);
                let missed = next != 0;
                let owes = match (returned, asks) {
                    (true, _) => Owes::Returned {
                        goes_on: own.is_some(),
                        gapped: lost.unwrap_or(missed),
                    },
                    (false, true) if stood => Owes::Stood { missed, opening },
                    (false, true) if missed => Owes::Missed,
                    _ => Owes::Nothing,
                };
                // One whose life goes on is met in its own row, which what it declared is held under.
                let row = match own {
                    Some(own) => Some(own),
                    None if has_room => self.free_row(now_ms, room),
                    None => None,
                };
                // A free row is one of the table's, so its slot is there.
                let Some((idx, remembers)) =
                    row.and_then(|idx| Some((idx, self.peers.get(idx)?.rx.zid().is_some())))
                else {
                    self.count_refusal();
                    return JoinMet {
                        left,
                        outcome: JoinOutcome::Refused(JoinRefuse::PeerTableFull),
                    };
                };
                if remembers {
                    self.forgotten = self.forgotten.saturating_add(1);
                }
                #[cfg(feature = "group-key-form")]
                let bands = qos_next_sns.is_some();
                let debt = match stands {
                    Some((_, debt, _)) => debt,
                    None => self.free_debt(idx),
                };
                if let Some(peer) = self.peers.get_mut(idx) {
                    if remembers {
                        peer.rx.clear();
                    }
                    peer.admit(src, zid, baseline, qos_next_sns, now_ms);
                    #[cfg(feature = "group-key-form")]
                    peer.list().begins(!missed, bands);
                    peer.standing = match stands {
                        Some((ends_ms, ..)) => Standing::beside(debt, now_ms, ends_ms),
                        None => Standing::first(debt),
                    };
                    peer.standing.opens(!missed);
                }
                if let Some(row) = self.peers.get_mut(usize::from(debt)) {
                    if let Some((_, _, anew)) = stands {
                        row.debt.many = true;
                        row.debt.moved(missed);
                        // The life it is met in there is the one it was, but where the JOIN says else.
                        if anew || !missed {
                            row.debt.shows_as(0);
                        }
                    } else {
                        row.debt = NodeDebt::new(owes);
                        // One that sent nothing yet counts from 0, whatever it did before.
                        row.debt.shows_as(shown.filter(|_| missed).unwrap_or(0));
                        // They asked it as this session did, before it was met.
                        #[cfg(feature = "liveliness-subscriber")]
                        if let Owes::Stood {
                            missed: true,
                            opening: true,
                        } = owes
                        {
                            let asked = self.owes_join.next.asked.load(Ordering::Relaxed);
                            let asks = asked >> ASK_HISTORIES & NodeDebt::HISTORIES;
                            row.debt.histories_asked(asks);
                        }
                    }
                }
                if own.is_some() {
                    self.owes_join.next.hears(NextAsk::RESUMED);
                } else if remembers {
                    self.owes_join.next.hears(NextAsk::TOOK_OVER);
                }
                self.met_last(idx);
                if let Some(debt) = self.debt_at(idx) {
                    let asks = debt.asks();
                    let beats = self.owes_join.again.beats();
                    let owed = debt.owed();
                    let paused = pause_after(now_ms, &self.config);
                    let under_way = if asks {
                        0
                    } else {
                        self.under_way(now_ms, paused)
                    };
                    if owed {
                        self.begins(debt, NodeDebt::BEATS.saturating_add(under_way), false);
                    }
                    // Where nothing was asked now, the beats of this one's time are counted from here.
                    if asks || (owed && !beats) {
                        self.asks_from_ms = self.asks_from_ms.max(paused);
                    }
                    if asks {
                        self.wants_ask();
                    }
                }
                self.owes_join.met_any();
                self.by_src.admitted(src, idx);
                self.peers.relink(|peer| peer.src.map(source_hash));
                self.members = self.members.saturating_add(1);
                self.besides = (self.besides).saturating_add(u16::from(stands.is_some()));
                #[cfg(feature = "group-key-form")]
                self.naming.moved();
                if !self.owes_join.answered_by(next, now_ms) {
                    // One met at an address no member stood at is new there, whatever its id: a
                    // socket opened anew heard no JOIN sent before it. Only one that took another's
                    // address opens again where it was.
                    // One let go to make room stood at another address, and says nothing of this one.
                    self.owes_join.owe(now_ms, mismatch.is_some());
                }
                self.hold_lapse(baseline.lease_ms, now_ms);
                (idx, JoinOutcome::Admitted)
            }
        };
        #[cfg(feature = "reassembly")]
        if let Some(peer) = self.peers.get(idx) {
            peer.rx.read_chains_at(crate::extpatch::negotiate_patch(
                crate::extpatch::CURRENT_PATCH,
                patch,
            ));
        }
        #[cfg(not(feature = "reassembly"))]
        let _ = idx;
        JoinMet { left, outcome }
    }

    /// Let the member in row `idx` go for `reason`, its row and what the row keeps of its messages
    /// handed to `on_evict` first, so its next member cannot go on with them:
    /// the departure it answers ([`Self::depart`]).
    fn let_go_row(
        &mut self,
        idx: usize,
        reason: MulticastPeerLostReason,
        on_evict: impl FnOnce(usize, &mut W::Chains),
    ) -> Option<MulticastPeerLost> {
        if let Some(chains) = self.member_chains_mut(idx) {
            on_evict(idx, chains);
        }
        self.depart(idx, reason)
    }

    /// A member was admitted or restated its lease, `lease_ms`, by a JOIN heard at `now_ms`: the
    /// first lapse comes down to its own where that is earlier,
    /// so a member is let go its own lease after it was last heard and no later,
    /// however long the group's own lease or the wait for the walk due before it. The group's
    /// least lease is at most its from now on, as the next walk of the members may be a lease away.
    // The JOIN's own words and not its row's, read back: each of the two that call it holds them.
    fn hold_lapse(&mut self, lease_ms: u64, now_ms: u64) {
        #[cfg(feature = "transport-keepalive")]
        {
            self.least_lease_ms = self.least_lease_ms.min(lease_ms);
        }
        let lapse_ms = crate::dues::deadline_after(now_ms, lease_ms);
        self.first_lapse_ms = self.first_lapse_ms.min(lapse_ms);
    }

    /// The instant no member lapses before, `u64::MAX` where none will: the one due a host holds
    /// for its members' leases, at which it walks them ([`Self::sweep_one`]). The walk answers the
    /// first lapse of the members it leaves, a member admitted or restating its lease since brings
    /// it down to its own, and one heard since lapses later than it, which the next walk finds.
    /// 0 before a session's first walk.
    pub const fn first_lapse_ms(&self) -> u64 {
        self.first_lapse_ms
    }

    /// Renew the table for the next session of its group, `config`'s: the session's machine
    /// built anew and its counts read from nothing, while the rows stay, so a host's group keeps
    /// one member table across its joins as zenoh-pico's multicast transport keeps its peer list.
    /// A session still running is stopped first, which lets each member that stands go; the link
    /// that stop asks to close is the caller's, which lets it go with the session.
    pub fn renew(&mut self, config: MulticastConfig) {
        if self.running {
            let _ = self.stop();
        }
        let Self {
            session,
            peers: _,
            by_src: _,
            last_row: _,
            members,
            config: held,
            running,
            owed_release,
            owes_join,
            stood_until_ms,
            asks_from_ms,
            forgotten: _,
            besides: _,
            join_refusals,
            incompatible_joins,
            seated: _,
            unanswered,
            #[cfg(feature = "routing-namespace")]
            namespace,
            #[cfg(feature = "multicast-ingress-gate")]
            ingress_gate,
            #[cfg(feature = "group-key-form")]
            key_list,
            #[cfg(feature = "group-key-form")]
            naming,
            first_lapse_ms,
            #[cfg(feature = "transport-keepalive")]
            least_lease_ms,
        } = self;
        debug_assert_eq!(*members, 0, "a stopped session holds no member that stands");
        let at: *mut SessionFsmMulticastMachine<SessionBinding> = session;
        // SAFETY: `at` is the dispatcher's whole machine, which nothing else borrows now: it is
        // dropped once and a whole machine is written in its place before it is read again, and
        // nothing between the two can unwind (`new_in_place` builds from constants).
        unsafe {
            core::ptr::drop_in_place(at);
            SessionFsmMulticastMachine::new_in_place(
                &mut *at.cast::<MaybeUninit<SessionFsmMulticastMachine<SessionBinding>>>(),
                SessionFsmMulticastPolicy::new_with_checked_session_id(
                    MULTICAST_SESSION_ID,
                    SessionBinding::default(),
                ),
            );
            // W3C SCXML 3.3: enter the initial `Idle` leaf.
            (*at).initialize().unwrap_or_else(|never| match never {});
        }
        *held = config;
        *running = false;
        *owed_release = false;
        *owes_join = JoinDebt::none();
        *unanswered = Unanswered::none();
        *stood_until_ms = 0;
        *asks_from_ms = 0;
        *join_refusals = 0;
        *incompatible_joins = 0;
        #[cfg(feature = "routing-namespace")]
        {
            *namespace = None;
        }
        #[cfg(feature = "group-key-form")]
        {
            *key_list = None;
            *naming = GroupNaming::new();
        }
        #[cfg(feature = "multicast-ingress-gate")]
        {
            *ingress_gate = None;
        }
        *first_lapse_ms = 0;
        #[cfg(feature = "transport-keepalive")]
        {
            *least_lease_ms = u64::MAX;
        }
    }

    /// How many JOINs this dispatcher turned away because its table already held as many members
    /// as it may ([`Self::member_cap`]). A refresh of a member already in the table is not counted,
    /// nor is a JOIN refused for what it advertises.
    pub const fn join_refusals(&self) -> u32 {
        self.join_refusals
    }

    /// How many members the table may hold at once, as its config says of a table of its rows
    /// that grows as it does ([`MulticastConfig::member_cap`]); a cap beyond its rows in a table
    /// that does not grow is refused by [`Self::stated_cap_fits`] and [`Self::create`] does not
    /// bring it up.
    pub fn member_cap(&self) -> usize {
        self.config.member_cap::<Grow>(MAX_PEERS)
    }

    /// Whether this table can hold the cap its config states: `Err` when the config asks for more
    /// members than the table has fixed rows and the table does not grow, which no host can honour
    /// by any means but a larger build. A config that states no cap, or a table that grows, fits.
    pub fn stated_cap_fits(&self) -> Result<(), MaxSessionsBeyondTable> {
        self.config.cap_fits::<Grow>(MAX_PEERS)
    }

    /// Whether the node `zid`, about to be admitted, is a member let go of while it may have
    /// stood: one a row remembers, which remembers it no more, or, of those no row remembers any
    /// more ([`Self::forgotten`]), one in its place. At most one admission for each such loss. The JOIN
    /// from `src` that states `sent` next on the ring of `sn_res` says whether it goes on in the life it
    /// had there ([`PeerSlot::life_from`]).
    /// Something it said is not held there where a number of it was not heard, or where it stood at more
    /// addresses than that as this session left them all.
    fn takes_back(
        &mut self,
        zid: &SessionZid,
        (src, sn_res, sent): (SocketAddr, u8, sn::Sn),
    ) -> Option<Back> {
        let mut back: Option<Back> = None;
        for (at, row) in self.peers.iter_mut().enumerate() {
            if row.stands() || row.rx.zid() != Some(zid) {
                continue;
            }
            let beside = back.is_some();
            let Back { own, shown } = back.unwrap_or_default();
            let life = row.life_from(src, sn_res, sent);
            let goes_on = life != MemberLife::Unknown;
            let here = (goes_on && row.is_free()).then_some((at, life == MemberLife::SameMissed));
            let own = own.or(here);
            let shown = shown.or(goes_on.then(|| row.standing.shown()));
            let own = own.map(|(at, lost)| (at, lost || beside));
            back = Some(Back { own, shown });
            row.rx.clear();
        }
        if back.is_none() && self.forgotten != 0 {
            self.forgotten = self.forgotten.saturating_sub(1);
            back = Some(Back::default());
        }
        back
    }

    /// Whether a member met at `now_ms` is held to have stood in the group before this session joined:
    /// one met within the group's lease of the JOIN the session opened with, in which a member that
    /// stands says one or is let go of. A node that joined within it as well is told of as one that
    /// stood: its tokens to none that asked for no history.
    fn stood_before(&mut self, now_ms: u64) -> bool {
        self.stands_from(now_ms);
        if self.forgotten == 0 && self.peers.iter().all(|peer| peer.rx.zid().is_none()) {
            // Its JOIN is an answer to the ask made as this session joined, or as near to it.
            self.asks_from_ms = pause_after(now_ms, &self.config);
        }
        now_ms <= self.stood_until_ms
    }

    /// The session stands in its group from `now_ms` on at the latest.
    fn stands_from(&mut self, now_ms: u64) {
        if self.stood_until_ms == 0 {
            self.stood_until_ms = crate::dues::deadline_after(now_ms, self.config.lease_ms);
        }
    }

    /// Whether what the member at row `row` says in answer to an Interest is news to every row:
    /// what this node did not hear as it was said, or was told gone. `false` for a member that stood
    /// before this session joined, for one nothing was lost of, and for a row no member holds.
    pub fn news_at(&self, row: usize) -> bool {
        self.debt_at(row).is_some_and(NodeDebt::news)
    }

    /// Whether the member at row `row` had been let go of while it may have stood, and was met
    /// again: what it declared went with its loss, and it, which knows of no loss, says none of it
    /// again of itself. `false` for a row no member holds.
    pub fn returned_at(&self, row: usize) -> bool {
        self.debt_at(row).is_some_and(NodeDebt::returned)
    }

    /// Whether the JOIN heard last is the first word of a member that began again at its address: it
    /// declares nothing of what it said there before until it says it again.
    pub fn began_anew(&self) -> bool {
        self.owes_join.next.heard(NextAsk::ANEW)
    }

    /// Whether the JOIN heard last admitted a member in the life it was let go of in: it numbers on
    /// from what it was heard to send, at the address it stood at. It took back nothing of what it
    /// declared that this node heard, and so holds what its loss told gone until it says otherwise.
    pub fn goes_on(&self) -> bool {
        self.owes_join.next.heard(NextAsk::RESUMED)
    }

    /// Whether the JOIN heard last admitted a member in the row that remembered another, which no row
    /// remembers any more: should that one come back, nothing says that it goes on in the life it was
    /// let go of in, so what its loss told gone is not told alive.
    pub fn took_over(&self) -> bool {
        self.owes_join.next.heard(NextAsk::TOOK_OVER)
    }

    /// Whether the group is to be asked for what its members declared, which the host is told as it is
    /// due ([`Self::takes_ask`]): what one of them declared is owed (`NodeDebt`), and was not heard
    /// to its end since the last ask.
    pub fn asks_returned(&self) -> bool {
        self.owes_join.next.is(NextAsk::WANTED | NextAsk::SET)
    }

    /// The group is to be asked for what a member declared ([`Self::asks_returned`]).
    pub fn wants_ask(&self) {
        self.owes_join.next.wants(0);
    }

    /// Whether the ask the host is told to make ([`Self::takes_ask`]) is for frames of no member: behind a
    /// JOIN of the session's, which their node may not have heard either.
    pub fn asks_unmet(&self) -> bool {
        self.owes_join.holds(JoinDebt::UNMET_ASKS)
    }

    /// A frame came from an address no member holds: of a node whose JOIN this one lost, which goes on
    /// saying what nobody reads until its next, an interval on. Any Interest has zenoh-pico say its JOIN
    /// first (`vendor/zenoh-pico/src/session/interest.c` @
    /// `// Push a join in case it's a new node`), so the group is asked where no member is met soon
    /// ([`Self::takes_ask`]), behind a JOIN ([`Self::asks_unmet`]). Nothing tells such a node from one the
    /// group refuses or from an address made up, so one ask is for all of them, further from the last at
    /// each ([`JoinDebt::unmet_pause_ms`]), and none where the table has no row for it.
    #[cold]
    fn note_unmet(&self) {
        if !self.owes_join.holds(JoinDebt::UNMET | JoinDebt::UNMET_ASKS) {
            let owes = &self.owes_join.owes;
            owes.store(
                owes.load(Ordering::Relaxed) | JoinDebt::UNMET,
                Ordering::Relaxed,
            );
        }
    }

    /// Another member asked the group at `now_ms` for what this session would ask: whether the ask is
    /// taken as this session's own, whose answers end what the members owe it as theirs do
    /// ([`Self::note_asked`]). Where one is wanted, or the last is long enough ago that a beat of the
    /// lease has the next made soon: an ask whose answers are on their way is not given up for it, nor
    /// is one that is to end what another's could not ([`Self::note_answered`]). One that is
    /// not for `tokens` is none of this session's where it owes some ([`Self::owes_tokens`]), and none is
    /// where a member's numbers go unread by a loss ([`Self::asks_keyexprs`]): its answer may have begun
    /// ahead of the ask as this session heard it, with a declaration it lost.
    pub fn takes_anothers(&self, now_ms: u64, tokens: bool) -> bool {
        let lease_ms = self.config.lease_ms;
        // A node no member is at says its JOIN to all of them, whichever asks it.
        if self.owes_join.holds(JoinDebt::UNMET) {
            self.owes_join.unmet_asked(false);
            self.owes_join.next.unset_unwanted();
            if !self.owes() {
                self.owes_join.next.makes(now_ms, lease_ms);
            }
        }
        let half_ms = lease_ms / (2 * NodeDebt::PAUSE_OF_LEASE);
        let soon = now_ms.saturating_add(half_ms) >= self.asks_from_ms;
        let own = self.owes_join.next.is(NextAsk::OWN);
        let takes = !own
            && self.owes()
            && (soon || self.asks_returned())
            && (tokens || !self.owes_tokens())
            && !self.asks_keyexprs();
        if takes {
            self.owes_join.next.makes(now_ms, lease_ms);
        }
        takes
    }

    /// Whether an ask of what the members declared is for the tokens that stand too: a member ended no
    /// answer to a subscriber's ask for those ([`Self::note_history_asked`]), which this one is made in
    /// the stead of, or goes on in the life it was let go of in and answered no ask to say again what it
    /// may have said of its tokens meanwhile. One of another life says its own as it opens.
    pub fn owes_tokens(&self) -> bool {
        self.peers.iter().any(|peer| peer.debt.owes_tokens())
    }

    /// The first row from `from` on of a member that stands and whose tokens `act` is due of.
    #[cold]
    pub fn next_due(&self, from: usize, act: TokenAct) -> Option<usize> {
        let due = |peer: &PeerSlot<W>| match act {
            TokenAct::TellAgain => self.debt_of(peer).is_held_back(),
            TokenAct::TakeBack => peer.standing.takes(Standing::SETTLED),
            TokenAct::EndFormer => {
                peer.standing.takes_over() || self.debt_of(peer).is(NodeDebt::OVER)
            }
        };
        let mut rows = self.peers.iter().enumerate().skip(from);
        rows.find_map(|(row, peer)| (peer.stands() && due(peer)).then_some(row))
    }

    /// Whether the member at row `row` may have taken back what it is held to declare where this node
    /// did not hear, and is owed the answer that says so.
    pub fn may_have_said_at(&self, row: usize) -> bool {
        self.debt_at(row).is_some_and(NodeDebt::may_have_said)
    }

    /// Whether an ask of what the members declared that is not for the tokens that stand has one ahead
    /// of it for them to say their tokens again (`crate::interest_build::TOKENS_AGAIN`): one of them may
    /// have declared a token, or taken one back, where this node did not hear, owes those that stand
    /// ([`Self::owes_tokens`]), or came back after its loss, whichever number it states. No node leaves
    /// the group for this one.
    pub fn asks_tokens_again(&self) -> bool {
        self.peers.iter().any(|peer| peer.debt.says_again())
    }

    /// Whether that ask is to have one for the tokens that stand beside it: one of those members may have
    /// said something of its tokens unheard at the address it was met at last. One whose JOIN there
    /// states that it had sent nothing begins, and says its own as it opens: while each thing it said
    /// since was heard, none is (`Standing::WHOLE`). Asked for all the same, those of two nodes of zenoh-pico under one id,
    /// which each counts from one, would have a third open its transport anew
    /// (`vendor/zenoh-pico/src/session/liveliness.c` @
    /// `ret = _z_keyexpr_equals(pkeyexpr, &ke) ? _Z_RES_OK : _Z_ERR_KEYEXPR_NOT_MATCH;`), and be met as
    /// one that begins again, without end.
    pub fn asks_tokens_that_stand(&self) -> bool {
        let whole = |at| {
            let peer = self.standing_at(at).filter(|_| self.is_met_last(at));
            peer.is_some_and(|peer| peer.standing.is(Standing::WHOLE))
        };
        self.peers.iter().any(|peer| {
            let zid = peer.rx.zid().filter(|_| peer.stands());
            self.debt_of(peer).says_again()
                && zid.is_some_and(|zid| !self.addresses_of(zid).any(whole))
        })
    }

    /// Whether what the loss of the member at row `row` told gone may be over, as only an answer of its
    /// tokens says.
    pub fn gapped_at(&self, row: usize) -> bool {
        self.debt_at(row).is_some_and(NodeDebt::is_gapped)
    }

    /// Whether the last ask was for the members' tokens too.
    pub fn asked_tokens(&self) -> bool {
        self.owes_join.next.asked.load(Ordering::Relaxed) & ASK_TOKENS != 0
    }

    /// Whether the group was asked and told no end of it yet ([`Self::note_ask_ended`]).
    pub fn asking(&self) -> bool {
        matches!(self.ask_step(), ASKING | ASK_OPENING)
    }

    /// What became of the last ask: 0 where there was none.
    fn ask_step(&self) -> u8 {
        self.owes_join.next.asked.load(Ordering::Relaxed) & ASK_STEP
    }

    /// Whether the last ask is answered by every member it waits for, and its end is not told: the
    /// host tells it ([`Self::note_ask_ended`]).
    pub fn ends_ask(&self) -> bool {
        self.asking() && !self.owes() && !self.asks_unmet()
    }

    /// The group was told the end of the last ask.
    pub fn note_ask_ended(&self) {
        self.owes_join
            .next
            .asked
            .store(ASK_ENDED, Ordering::Relaxed);
    }

    /// Whether the session owes the group a JOIN that leaves at once, which the caller sends: a
    /// member was met, never before or long after the last answer (`JoinDebt`).
    pub fn take_owed_join(&self) -> bool {
        let owed = self.owes_join.is(JoinDebt::NOW);
        if owed {
            self.owes_join.owes(JoinDebt::NONE);
        }
        owed
    }

    /// Whether a member was met since the last such ask that drops what this session sends until a
    /// JOIN of it, which a holder that takes one ahead of its own sends marks: `Some(true)` where it
    /// takes it ahead of the next, however lately the last left, `Some(false)` where no member waits for
    /// it but an ask, which it keeps apart ([`JOIN_APART_MS`]).
    pub fn tells_owed_join(&self) -> Option<bool> {
        let owes = &self.owes_join.owes;
        let held = owes.load(Ordering::Relaxed);
        (held & JoinDebt::UNTOLD != 0).then(|| {
            owes.store(held & !JoinDebt::UNTOLD, Ordering::Relaxed);
            held & JoinDebt::MET != 0
        })
    }

    /// When the JOIN the session owes the group leaves, on its step's clock, or, where it owes none
    /// ([`Self::owes_join`]), the next ask by the lease, which takes none ahead
    /// ([`Self::note_ask_due`]): 0 at once, `u64::MAX` for neither.
    pub fn join_due_ms(&self) -> u64 {
        join_due_ms(&self.owes_join, self.asks_from_ms, self.config.lease_ms)
    }

    /// Whether the session owes the group a JOIN.
    pub fn owes_join(&self) -> bool {
        !self.owes_join.is(JoinDebt::NONE)
    }

    /// The member at row `row` is yet to be told what stands of this session's declarations of
    /// `kinds`, the bits of `crate::interest_build::InterestKinds`: it is met in a life that heard
    /// none of them.
    #[cfg(feature = "interest-answer")]
    pub fn owe_kinds(&self, row: usize, kinds: u8) {
        if let Some(peer) = self.standing_at(row) {
            peer.untold().owe(kinds);
        }
    }

    /// The member at row `row` asked for this session's declarations of `kinds` itself, so its answer
    /// tells it those ([`Self::owe_kinds`]).
    #[cfg(feature = "interest-answer")]
    pub fn owe_kinds_no_more(&self, row: usize, kinds: u8) {
        if let Some(peer) = self.standing_at(row) {
            peer.untold().owe_no_more(kinds);
        }
    }

    /// The kinds some member is yet to be told ([`Self::owe_kinds`]), which the caller tells the group
    /// from here on: `None` within [`JOIN_AGAIN_MS`] of the last JOIN that answered a member, in which
    /// that member may ask for them itself. One a JOIN is still owed drops what it is told, so while
    /// one is owed the members owe on, to be told again behind it.
    #[cfg(feature = "interest-answer")]
    pub fn take_owed_kinds(&self, now_ms: u64) -> Option<u8> {
        if now_ms < self.owes_join.from_ms {
            return None;
        }
        let kinds = self.owed_kinds();
        if self.owes_join.is(JoinDebt::NONE) {
            for peer in self.peers.iter() {
                peer.untold().owe_no_more(kinds);
            }
        }
        Some(kinds)
    }

    /// The kinds some member is yet to be told ([`Self::owe_kinds`]), left owed.
    #[cfg(feature = "interest-answer")]
    pub fn owed_kinds(&self) -> u8 {
        let standing = self.peers.iter().filter(|peer| peer.stands());
        standing.fold(0, |kinds, peer| kinds | peer.untold().owes())
    }

    /// The session's JOIN left by `now_ms`, and whether to every member met by now (`to_all`), or
    /// one was met since that may not have heard it.
    pub fn note_joined(&mut self, now_ms: u64, to_all: bool) {
        self.stands_from(now_ms);
        self.owes_join.left(now_ms, to_all);
        self.note_ask_due(now_ms);
    }

    /// Have the group asked again where the lease has it so by `now_ms` ([`Self::takes_ask`]), with no
    /// JOIN ahead of the ask but the one a first ask waits for.
    pub fn note_ask_due(&mut self, now_ms: u64) {
        let lease_ms = self.config.lease_ms;
        let due_ms = self.owes_join.again.due_ms(self.asks_from_ms, lease_ms);
        if self.owes_join.again.left() == 0 {
            return;
        }
        if !self.waits() {
            self.owes_join.again.ends();
            return;
        }
        #[cfg(feature = "liveliness-subscriber")]
        let first = self.owes_join.again.is_first();
        let Some((beats, asks)) = self.owes_join.again.joined(now_ms, due_ms) else {
            return;
        };
        let mut over = false;
        if beats != 0 {
            for peer in self.peers.iter() {
                over |= peer.debt.passes(beats);
            }
        }
        if over {
            self.owes_join.again.is_over();
        }
        if asks {
            self.asks_from_ms = pause_after(now_ms, &self.config);
            self.wants_ask();
        }
        // A subscriber's ask may be what was lost. None went out ahead of the first.
        #[cfg(feature = "liveliness-subscriber")]
        if asks && !first {
            for peer in self.peers.iter() {
                peer.debt.asked_in_vain();
            }
        }
    }

    /// The node of `debt` has `beats` beats of the lease to answer in, from the ask made for it on,
    /// and is asked at them until it did, behind a JOIN of its own at first where no ask went out for
    /// it yet (`ahead`).
    fn begins(&self, debt: &NodeDebt, beats: u8, ahead: bool) {
        debt.begins(beats);
        if ahead {
            self.owes_join.owe_ahead_of_ask(beats);
        } else {
            self.owes_join.again.asks(beats, false);
        }
    }

    /// How many beats more a node asked at `now_ms` has than its own, asked with another at beats that
    /// are under way: part of that one's, or of the second of two, is over. `paused_ms` is one beat on.
    fn under_way(&self, now_ms: u64, paused_ms: u64) -> u8 {
        if !self.owes_join.again.beats() || self.asks_from_ms >= paused_ms {
            0
        } else if now_ms <= self.asks_from_ms {
            1
        } else {
            2
        }
    }

    /// Whether a node that stands is still waited for to say what it declares.
    fn owes(&self) -> bool {
        self.peers.iter().any(|peer| peer.debt.owed())
    }

    /// Whether one is waited for so, or to answer the ask of a subscriber.
    fn waits(&self) -> bool {
        self.peers.iter().any(|peer| peer.debt.waits())
    }

    /// `asks` liveliness subscribers of this session asked the group by `now_ms`, each by an Interest
    /// of its own, for the tokens that stand. The group may lose one, or an answer: a node that ends
    /// none of them ([`Self::note_history_answered`]) by the next beat of the lease is asked for its
    /// tokens with the ask that beat makes.
    pub fn note_history_asked(&mut self, now_ms: u64, asks: u8) {
        #[cfg(feature = "liveliness-subscriber")]
        self.histories_asked(now_ms, asks);
        #[cfg(not(feature = "liveliness-subscriber"))]
        let _ = (now_ms, asks);
    }

    #[cfg(feature = "liveliness-subscriber")]
    #[cold]
    fn histories_asked(&mut self, now_ms: u64, asks: u8) {
        if self.ask_step() == ASK_OPENING {
            let asked = self.owes_join.next.asked.get_mut();
            let asks = (*asked >> ASK_HISTORIES & NodeDebt::HISTORIES).saturating_add(asks);
            let beside = *asked & (ASK_KEYEXPRS | ASK_KEYS_BESIDE) | ASK_OPENING;
            *asked = beside | asks.min(NodeDebt::HISTORIES) << ASK_HISTORIES;
        }
        let paused = pause_after(now_ms, &self.config);
        let under_way = self.under_way(now_ms, paused);
        let beats = self.owes_join.again.beats();
        for peer in self.peers.iter().filter(|peer| !peer.debt.is_free()) {
            let debt = &peer.debt;
            debt.histories_asked(asks);
            // One that owes more is asked by the beats of that.
            if !debt.owed() && debt.left() == 0 {
                self.begins(debt, NodeDebt::BEATS.saturating_add(under_way), false);
            }
        }
        if !beats && self.waits() {
            // Those that owed more already may be asked leases apart by now, too late for this.
            self.owes_join.again.asks(NodeDebt::BEATS, false);
            self.asks_from_ms = self.asks_from_ms.max(paused);
        }
    }

    /// The member at row `row` ended its answer to the ask of a subscriber
    /// ([`Self::note_history_asked`]).
    pub fn note_history_answered(&self, row: usize) {
        #[cfg(feature = "liveliness-subscriber")]
        if let Some(debt) = self.debt_at(row) {
            debt.history_answered();
            self.ends_beats_of_none();
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        let _ = row;
    }

    /// The asks by the lease end where no node is waited for.
    #[cold]
    #[inline(never)]
    fn ends_beats_of_none(&self) {
        if self.asks_by_lease() && !self.waits() {
            self.owes_join.again.ends();
        }
    }

    /// Whether the group is to be asked at `now_ms`, or what was asked for let
    /// go of ([`Self::takes_overdue`]): told once. `own` is the session's id, by which each member
    /// draws a time of its own (`NextAsk`).
    pub fn takes_ask(&mut self, now_ms: u64, own: &SessionZid) -> bool {
        const EITHER: u8 = NextAsk::WANTED | NextAsk::SET;
        self.owes_join.rests_unmet(now_ms, self.config.lease_ms);
        self.owes_join.next.rests(now_ms, self.config.lease_ms);
        let unmet = self.owes_join.holds(JoinDebt::UNMET) && self.takes_unmet(now_ms);
        if !unmet && !self.owes_join.next.is(EITHER) {
            return self.owes_join.again.tells();
        }
        let wanted = self.owes_join.next.is(NextAsk::WANTED) && self.owes();
        if !unmet && !wanted {
            self.owes_join.next.has(EITHER | NextAsk::OWN, false);
            return self.owes_join.again.tells();
        }
        let lease_ms = self.config.lease_ms;
        if !self.owes_join.next.is(NextAsk::SET) {
            let beat_ms = lease_ms / NodeDebt::PAUSE_OF_LEASE;
            let next = &self.owes_join.next;
            let last_ms = next.at_ms(now_ms, lease_ms).min(now_ms);
            let mut from_ms = last_ms.saturating_add(NextAsk::pause_ms(next.made(), beat_ms));
            if !wanted {
                // A node that heard a JOIN of this session answers by its own within that.
                from_ms = from_ms.max(now_ms.saturating_add(JOIN_APART_MS));
            }
            let most_ms = NextAsk::apart_ms(self.members as usize, beat_ms);
            let drawn = crate::text_hash::hash_apart(now_ms, own.as_slice());
            let apart_ms = drawn % core::num::NonZeroU64::MIN.saturating_add(most_ms);
            next.set_at(from_ms.max(now_ms).saturating_add(apart_ms), lease_ms);
            next.has(NextAsk::SET, true);
            // What the due is read near by ([`NextAsk::at_ms`]); no beat counts from it.
            if !self.owes_join.again.beats() {
                self.asks_from_ms = self.asks_from_ms.max(now_ms);
            }
        }
        let due_ms = self.owes_join.next.at_ms(now_ms, lease_ms);
        // Behind the JOIN the first waits for, or the member it is of would drop it.
        if now_ms >= due_ms && !self.owes_join.again.is_first() {
            self.owes_join.next.makes(now_ms, lease_ms);
            self.owes_join.again.is_made();
            if unmet {
                self.owes_join.unmet_asked(true);
            }
        }
        self.owes_join.again.tells()
    }

    /// Whether frames of no member have the group asked from `now_ms` on: where the table has a row for
    /// their node, and the pause after the last ask is over but for the while its JOIN is waited for.
    #[cold]
    fn takes_unmet(&mut self, now_ms: u64) -> bool {
        if self.owes_join.opening_ms == 0 || !self.has_room() {
            self.owes_join.unmet_over();
            return false;
        }
        let soon = now_ms >= (self.owes_join).unmet_from_ms(now_ms, self.config.lease_ms);
        if !soon && self.owes_join.again.left() == 0 {
            // What the time of the last ask is read near by ([`join_due_ms`]).
            self.asks_from_ms = self.asks_from_ms.max(now_ms);
        }
        soon || self.owes_join.next.is(NextAsk::SET)
    }

    /// A get is asked of the group at `now_ms`, which each node that stands answers, if by its end alone:
    /// whether a JOIN of this session's goes ahead of it, as a node said nothing at any of its addresses
    /// since one was asked. Such a node may have opened again at an address no member is at, with its own
    /// JOIN lost. It reads nothing of a session it heard no JOIN of
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_Z_INFO("Dropping _Z_FRAME from unknown peer");`), and until its next says nothing that would have
    /// it asked who it is ([`Self::note_unmet`]): an interval of this session's is how long each get
    /// would go unheard. What it answers is how a neighbour is known to be reached (RFC 4861, 7.3), and the
    /// lease alone tells one that is gone from it, so the JOINs of one silence go twice as far apart each
    /// time.
    #[inline]
    pub fn asks_members(&self, now_ms: u64) -> bool {
        self.unanswered
            .is_late(now_ms)
            .is_some_and(|asked_ms| self.asks_past(asked_ms, now_ms))
    }

    /// [`Self::asks_members`] of a get late enough behind the one asked at `asked_ms`.
    #[cold]
    #[inline(never)]
    fn asks_past(&self, asked_ms: u32, now_ms: u64) -> bool {
        let heard = |peer: &PeerSlot<W>| {
            let since_ms = peer.rx.heard_at().wrapping_sub(asked_ms);
            since_ms <= u32::MAX >> 1
        };
        // By the node: the address one left stands for its lease.
        let node_heard = |peer: &PeerSlot<W>| {
            let zid = peer.rx.zid();
            zid.is_some_and(|zid| {
                let mut rows = self.addresses_of(zid);
                rows.any(|at| self.peers.get(at).is_some_and(heard))
            })
        };
        let silent = |peer: &PeerSlot<W>| peer.stands() && !heard(peer) && !node_heard(peer);
        if self.peers.iter().any(silent) {
            return self.unanswered.joins();
        }
        self.unanswered.asked(now_ms);
        false
    }

    /// How many nodes stand beside this session, each one at however many addresses: a node says one end
    /// of an answer, and what the rows count ([`Self::active_peers`]) is of each address.
    pub fn members_met(&self) -> usize {
        self.members.saturating_sub(u32::from(self.besides)) as usize
    }

    /// Whether a node asked for what it declares had till now to answer ([`TokenAct::EndFormer`]):
    /// `None` where none had, and else whether the group is to be asked now as well. Told once.
    pub fn takes_overdue(&self) -> Option<bool> {
        self.owes_join.again.ends_beats()
    }

    /// Whether a node is asked again by the lease, and not at its JOINs alone.
    pub fn asks_by_lease(&self) -> bool {
        self.owes_join.again.left() != 0
    }

    /// The node that stands at row `row`, which it was not met at last ([`Self::is_met_last`]), took back a
    /// token it had said there. Its next JOIN there that goes on settles that the word was of the life it is
    /// in ([`TokenAct::TakeBack`]); nothing does where the address ends first, or a life begins there anew.
    #[cold]
    pub fn note_doubt(&self, row: usize) {
        if let Some(peer) = self.standing_at(row) {
            peer.standing.has(Standing::DOUBTS);
        }
    }

    /// Whether the member at row `row` may have gone on where it is read as one that began again
    /// ([`Self::began_anew`]).
    pub fn doubted_at(&self, row: usize) -> bool {
        self.debt_at(row).is_some_and(NodeDebt::is_doubted)
    }

    /// The link had no room for the JOIN [`Self::take_owed_join`] owed: it is owed still, to the
    /// session's next step.
    pub fn owe_join(&self) {
        self.owes_join.owes(JoinDebt::NOW);
    }

    /// The host asked the group for what its members declared: what is lost of a member from here
    /// on is what its answer may miss. `tokens` is whether it was asked for the tokens that stand too
    /// ([`Self::owes_tokens`]).
    pub fn note_asked(&self, tokens: bool) {
        let opening = self.owes_join.next.asked.load(Ordering::Relaxed) == 0 && self.members == 0;
        let step = if opening { ASK_OPENING } else { ASKING };
        let next = &self.owes_join.next;
        next.has(NextAsk::WANTED | NextAsk::SET, false);
        self.owes_join.unmet_over();
        let beside = if tokens { ASK_TOKENS } else { 0 };
        self.owes_join
            .next
            .asked
            .store(step | beside, Ordering::Relaxed);
        let mut holed = false;
        for peer in self.peers.iter().filter(|peer| !peer.debt.is_free()) {
            holed |= peer.debt.at() == NodeDebt::HOLED;
            if peer.debt.asked(tokens) {
                self.begins(&peer.debt, NodeDebt::BEATS, false);
            }
        }
        // What was lost since the last ask is asked for by this one alone, where the next may be
        // leases away. The time each has to answer goes on as it was.
        if holed && !self.owes_join.again.beats() {
            self.owes_join.again.asks(NodeDebt::BEATS, false);
        }
    }

    /// The last ask ([`Self::note_asked`]) had one ahead of it for the members' tokens
    /// ([`Self::asks_tokens_again`]).
    pub fn note_tokens_asked(&self) {
        for peer in self.peers.iter().filter(|peer| !peer.debt.is_free()) {
            peer.debt.tokens_asked();
        }
    }

    /// Whether the next ask of what the members declared is for the keys they number whatever else they
    /// are asked: what a member says by the numbers of the session's list goes unread since a loss, until
    /// it is heard to say them all (`PeerList::is_doubted`).
    pub fn asks_keyexprs(&self) -> bool {
        #[cfg(wz_hears_lists)]
        let asks = self.key_list.is_some()
            && (self.peers.iter()).any(|peer| peer.stands() && peer.list().is_doubted());
        #[cfg(not(wz_hears_lists))]
        let asks = false;
        asks
    }

    /// Whether the ask for the members' tokens ahead of it is to be for those keys too
    /// (`crate::group_ask::KeyedAsk::kinds`), and made whatever this session hears of their tokens, as the
    /// one some nodes end their answer to alone: something was dropped that a member said by such a number,
    /// and it gave no answer to an ask for its keys alone or something of it was lost (`PeerList::is_mute`).
    /// One that nothing was lost of is not to bring it on: two nodes of
    /// zenoh-pico that answer with a token by one id have a third open its transport anew
    /// ([`Self::asks_tokens_that_stand`]).
    pub fn asks_keys_beside_tokens(&self) -> bool {
        #[cfg(wz_hears_lists)]
        let asks = self.key_list.is_some()
            && (self.peers.iter()).any(|peer| peer.stands() && peer.list().is_mute());
        #[cfg(not(wz_hears_lists))]
        let asks = false;
        asks
    }

    /// The last ask ([`Self::note_asked`]), of this session's own, had one ahead of it for the keys the
    /// members number, and the one for their tokens was for those too (`beside`) or not: what a member
    /// says by the end of its answer to either is all of them ([`Self::note_keys_told`]).
    pub fn note_keyexprs_asked(&self, beside: bool) {
        #[cfg(feature = "group-key-form")]
        for peer in self.peers.iter() {
            peer.list().asked();
        }
        let asks = ASK_KEYEXPRS | if beside { ASK_KEYS_BESIDE } else { 0 };
        let asked = &self.owes_join.next.asked;
        asked.store(asked.load(Ordering::Relaxed) | asks, Ordering::Relaxed);
    }

    /// Whether the keys the members number were asked for ahead of the last ask, and then whether by the
    /// one for their tokens too ([`Self::note_keyexprs_asked`]).
    #[cfg(feature = "group-key-form")]
    pub fn asked_keyexprs(&self) -> Option<bool> {
        let asked = self.owes_join.next.asked.load(Ordering::Relaxed);
        (asked & ASK_KEYEXPRS != 0).then_some(asked & ASK_KEYS_BESIDE != 0)
    }

    /// The member at row `row` ended its answer to that one.
    pub fn note_tokens_told(&self, row: usize) {
        if let Some(debt) = self.debt_at(row) {
            debt.tokens_told();
        }
    }

    /// The member at row `row` said a token in answer to an ask in the form this session's own have, on a
    /// key named by a number declared ahead of it: it says those it holds as it is asked so, for as long
    /// as the life it is in goes on ([`Self::told_tokens`]). One said unasked, or in answer to an ask of
    /// any other form, shows nothing: a node that names its keys by a list says its own to one that names
    /// no key, and ends its answer to this one with none.
    pub fn note_said_in_answer(&self, row: usize) {
        #[cfg(feature = "liveliness-subscriber")]
        if let Some(debt) = self.debt_at(row) {
            debt.set_word(0, NodeDebt::SAYS);
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        let _ = row;
    }

    /// Which of its tokens the end of the answer of the member at row `row` to the last ask is the end
    /// of: every one where it ended its answer to the ask to say them again, which only a node that says
    /// them reads, and those on the key they were asked for on where it showed that it says them as it is
    /// asked. Of any other member none is, whose tokens are held as they were heard: its answer ends
    /// alike whether it holds one or took it back.
    pub fn told_tokens(&self, row: usize) -> TokensTold {
        self.debt_at(row)
            .map_or(TokensTold::Unknown, |debt| self.tokens_told_of(debt))
    }

    /// [`Self::told_tokens`] of the member whose node's debt is `debt`.
    fn tokens_told_of(&self, debt: &NodeDebt) -> TokensTold {
        if debt.told_tokens() {
            TokensTold::Every
        } else if self.asked_tokens() && debt.says_tokens() {
            TokensTold::Asked
        } else {
            TokensTold::Unknown
        }
    }

    /// Whether what the member at row `row` declares unasked it may say in answer to an ask for its
    /// tokens, whose answer it has yet to end: this session's own ([`Self::note_tokens_asked`]), or, of
    /// one that returned and still owes what it declares, one made before it was met again, which it
    /// read all the same.
    pub fn says_tokens_again(&self, row: usize) -> bool {
        self.debt_at(row).is_some_and(|debt| {
            #[cfg(feature = "liveliness-subscriber")]
            let asked = debt.has_word(NodeDebt::ASKED);
            #[cfg(not(feature = "liveliness-subscriber"))]
            let asked = false;
            asked || (debt.owed() && debt.returned())
        })
    }

    /// The member at row `row` ended its answer to the last ask ([`Self::note_asked`]): nothing it
    /// declared is owed any more, where nothing of its reliable channel was lost since the ask, nor
    /// the ask for its tokens or the answer to it. Whether the answer was so the whole of the
    /// subscribers and queryables it declares, and of its tokens where it said those too
    /// ([`Self::told_tokens`]): one it did not say in it, it declares no more.
    ///
    /// `left` is given where the last ask was another member's ([`Self::takes_anothers`]), whose answer may
    /// have begun ahead of this session's hearing the ask, so what it left out may stand yet: where `left`,
    /// whether it left out any of what was asked for that the member is held to declare, it ends nothing,
    /// and this session asks next by itself.
    pub fn note_answered(&self, row: usize, left: Option<impl FnOnce() -> bool>) -> bool {
        let Some(peer) = self.standing_at(row) else {
            return false;
        };
        let debt = self.debt_of(peer);
        let told = self.tokens_told_of(debt) != TokensTold::Unknown;
        let whole = debt.answered((self.asked_tokens(), told), || {
            let lost = debt.lost_tokens();
            left.map_or(lost, |left| {
                let left = lost || left();
                if left {
                    self.owes_join.next.wants(NextAsk::OWN);
                }
                left
            })
        });
        if whole {
            self.lives_answered(peer, debt);
            self.ends_beats_of_none();
        }
        whole
    }

    /// The member at row `row` ended its answer to an ask of this session's for the keys the members
    /// number, and so said each it numbers, at each address its node stands at. Whether its numbers are
    /// read from here on where they were not.
    #[cfg(feature = "group-key-form")]
    pub fn note_keys_told(&self, row: usize) -> bool {
        let Some(slot) = self
            .standing_at(row)
            .filter(|slot| slot.list().is_doubted())
        else {
            return false;
        };
        slot.list().heard_whole();
        let told = !slot.list().is_doubted();
        // The keys are the node's, wherever it answers: one that numbers none itself does at no address.
        if let Some(zid) = slot.rx.zid().filter(|_| told && self.debt_of(slot).many) {
            let others = self.addresses_of(zid).filter_map(|at| self.peers.get(at));
            others.for_each(|peer| peer.list().heard_whole());
        }
        told
    }

    /// The node of the member that stands in `peer`, whose debt is `debt`, was heard to its end: what it
    /// said in a life before, at any of its addresses, is over by that, and not where it may be the life it
    /// is in ([`Self::doubted_at`]).
    fn lives_answered(&self, peer: &PeerSlot<W>, debt: &NodeDebt) {
        if debt.is_doubted() {
            return;
        }
        peer.standing.former_answered();
        if let Some(zid) = peer.rx.zid().filter(|_| debt.many) {
            for peer in self.addresses_of(zid).filter_map(|at| self.peers.get(at)) {
                peer.standing.former_answered();
            }
        }
    }

    /// The member at row `row` declared something by the number of a key this node did not hear it
    /// say: a declaration this node does not hold whole of it, asked for from the member's next JOIN
    /// on as one lost with its datagram is, and no whole answer where it is of one.
    // No loss: a member that stood before this session joined said the key before it, and what it
    // answers stood as well.
    #[cold]
    pub fn note_unread(&self, row: usize) {
        // One whose numbers go unread is asked for its keys ([`Self::note_dropped`]), and says this behind
        // them.
        #[cfg(wz_hears_lists)]
        let doubted = |peer: &PeerSlot<W>| self.key_list.is_some() && peer.list().is_doubted();
        #[cfg(not(wz_hears_lists))]
        let doubted = |_: &PeerSlot<W>| false;
        if let Some(peer) = self.standing_at(row).filter(|peer| !doubted(peer)) {
            peer.standing.has_no(Standing::WHOLE);
            self.debt_of(peer).unheard();
        }
    }

    /// What the member at row `row` said by the number of a key it is not known to have said was dropped.
    /// One whose numbers go unread for want of what shows whose they are is asked for its keys now, where
    /// it owes no answer already, for which it is asked again as any that owes one. The log is told, once
    /// in the member's life, of one that says no list, as nothing it is sent tells its deployment why it
    /// goes unheard.
    #[cfg(feature = "group-key-form")]
    #[cold]
    pub fn note_dropped(&self, row: usize) {
        let Some(slot) = self.standing_at(row) else {
            return;
        };
        let first = slot.list().drops_number();
        let debt = self.debt_of(slot);
        if self.key_list.is_some() && slot.list().is_doubted() && !debt.owed() {
            debt.unheard();
            debt.join();
            self.begins(debt, NodeDebt::BEATS, false);
            self.wants_ask();
        }
        if let Some(src) = slot.src.filter(|_| first) {
            crate::diag_warn!(
                "group member {src}: node {} sends by a number it names a key by in this node's list \
                 or in its own, and nothing it said shows which: what it sends so is dropped and \
                 counted until it answers with the keys it numbers. A node that holds this node's list \
                 is read all along where zext/key-ids/holders states it (told once)",
                crate::diag::PeerId(slot.rx.zid().map(SessionZid::as_slice))
            );
        }
    }

    /// The member at row `row` holds from now on what its node said at an address that ended
    /// ([`Self::heir_of`]): it is asked for behind the JOIN this owes ([`Self::join_due_ms`]), and not
    /// at the next of the member's, which may be a lease away, as what the node no longer says is told
    /// gone by the answer alone.
    #[cold]
    pub fn note_handed_on(&self, row: usize) {
        if let Some(debt) = self.debt_at(row) {
            debt.handed_on();
            self.begins(debt, NodeDebt::BEATS, true);
        }
    }

    /// What the node of the member at row `row` declared is held no more as it said it, and is owed
    /// where it is not in the time it has to answer already: it declared a token by the id of another
    /// it held, and so numbers them anew, or named what it said elsewhere at an address that is not its
    /// last ([`Self::is_met_last`]). Whether it is asked for as [`Self::note_handed_on`] says.
    #[cold]
    pub fn note_owed(&self, row: usize) -> bool {
        let owes = self
            .debt_at(row)
            .is_some_and(|debt| !debt.owed() || debt.left() == 0);
        if owes {
            self.note_handed_on(row);
        }
        owes
    }

    /// What the node of the member that stands in `peer` owes, whichever of its addresses it is.
    fn debt_of<'a>(&'a self, peer: &'a PeerSlot<W>) -> &'a NodeDebt {
        // The row is one of the table's; its own is read only so nothing panics.
        let row = self.peers.get(usize::from(peer.standing.debt));
        &row.unwrap_or(peer).debt
    }

    /// The row that holds the debt of a node about to be met first in the free row `own`: the first of
    /// no node. There is one: each node that stands has one row's, and none stands in `own`. So it is a
    /// row no further than the nodes that stand, however many rows their addresses took
    /// ([`Self::node_tag`]).
    fn free_debt(&self, own: usize) -> u16 {
        let free = self.peers.iter().position(|peer| peer.debt.is_free());
        u16::try_from(free.unwrap_or(own)).unwrap_or(u16::MAX)
    }

    /// The tag of the node that stands at row `row`, which no other that stands has: one for all the
    /// addresses it stands at, for as long as it stands at any, and no more than the nodes that stand. What
    /// a node owes whichever of them it speaks from is kept by it (`crate::get_legs::OwedLegs`). The tag
    /// its records are handed under ([`Self::sender_at`]) is its address's.
    pub fn node_tag(&self, row: usize) -> Option<u64> {
        let peer = self.standing_at(row)?;
        Some(u64::from(peer.standing.debt).saturating_add(1))
    }

    /// What the node of the member that stands at row `row` owes.
    fn debt_at(&self, row: usize) -> Option<&NodeDebt> {
        self.standing_at(row).map(|peer| self.debt_of(peer))
    }

    /// The row `row`, where a member stands in it.
    fn standing_at(&self, row: usize) -> Option<&PeerSlot<W>> {
        self.peers.get(row).filter(|peer| peer.stands())
    }

    /// A free row for a new member at `now_ms`: the first free one that remembers no other, else the
    /// first that keeps the one it remembers no more (`PeerCommon::is_kept`), else a row added past the
    /// last, else the first free one: what the member it remembers let go of is told alive again by its
    /// row alone, with the JOIN it is back by.
    fn free_row(&mut self, now_ms: u64, room: impl FnOnce() -> bool) -> Option<usize> {
        let keeps = |row: &PeerSlot<W>| match row.rx.zid() {
            None => 0,
            Some(_) if !row.rx.is_kept(now_ms) => 1,
            Some(_) => 2,
        };
        let rows = self.peers.iter().enumerate();
        let free = rows
            .filter(|(_, row)| row.is_free())
            .map(|(idx, row)| (keeps(row), idx))
            .min();
        match free {
            Some((0 | 1, idx)) => Some(idx),
            Some((_, idx)) if self.peers.len() >= self.member_cap() => Some(idx),
            _ => self.added_row(room).or(free.map(|(_, idx)| idx)),
        }
    }

    /// A row added past the last of a table that grows, once `room` answers that the host has room for
    /// what it keeps beside a row past the most this table grew to. `None` in a table that does not
    /// grow, or where the host has no room.
    fn added_row(&mut self, room: impl FnOnce() -> bool) -> Option<usize> {
        if Grow::GROWS {
            let grown = self.peers.len().saturating_sub(MAX_PEERS);
            if grown >= usize::from(self.seated) {
                if !room() {
                    return None;
                }
                self.seated = self.seated.saturating_add(1);
            }
        }
        // SAFETY: `PeerSlot::init_in` writes a whole slot into the cell it is given.
        unsafe {
            self.peers.grow_with(|cell| {
                PeerSlot::init_in(cell);
            })
        }
    }

    /// How many JOINs the node's rule refused for what they advertise: another protocol version,
    /// resolution or batch size, or a QoS offer the rule refuses
    /// (`crate::multicast_join::judge_join`; that module needs `storage-profile`), or a member's
    /// that changes its terms under zenoh's rule ([`HeardJoin::judges_rejoin`]).
    pub const fn incompatible_joins(&self) -> u32 {
        self.incompatible_joins
    }

    /// Count one JOIN the node's rule refused (see [`Self::incompatible_joins`]).
    pub fn note_incompatible_join(&mut self) {
        self.incompatible_joins = self.incompatible_joins.saturating_add(1);
    }

    /// [`Self::meet_join`] of a JOIN of agreed terms under zenoh-pico's rule that carries no
    /// extension: no per-priority QoS advertisement and no PATCH level. What a host that reads
    /// the extension chain itself, and the tests, admit a member by; the receive
    /// ([`crate::multicast_rx`]) meets every JOIN whole.
    pub fn ingest_join(
        &mut self,
        zid: SessionZid,
        src: SocketAddr,
        baseline: JoinBaseline,
        now_ms: u64,
    ) -> JoinOutcome {
        let join = HeardJoin {
            zid,
            src,
            terms: JoinTerms::Agreed {
                baseline,
                qos_next_sns: None,
            },
            judges_rejoin: false,
            begins: false,
            #[cfg(feature = "reassembly")]
            patch: crate::extpatch::NO_PATCH,
            now_ms,
        };
        self.meet_join(join, |_, _| {}).outcome
    }

    /// R2417 — whether the peer in slot `peer_idx` negotiated the Fragment
    /// chain-boundary markers (zenoh `PatchType::has_fragmentation_markers`,
    /// pico `_Z_PATCH_HAS_FRAGMENT_MARKERS`).
    ///
    /// `false` for a free slot and for every peer that announced no level, so
    /// the marker rules stay OFF unless a beacon turned them on — the direction
    /// that cannot refuse a legitimate chain.
    #[cfg(feature = "reassembly")]
    pub fn peer_honours_fragment_markers(&self, peer_idx: usize) -> bool {
        self.peers
            .get(peer_idx)
            .is_some_and(|p| p.rx.honours_fragment_markers())
    }

    /// Judge the head of a `Frame` or a `Fragment` from the member at source address `src`, at
    /// `now_ms`, by the gate a link's head passes ([`crate::peer_row::PeerCommon::admit_head`]), on
    /// the member's conduit and channel (§3.1 `Frame -> per-peer RxDispatch`, the §2.3 half-window
    /// rule). A frame and a fragment ride one ring of numbers, and an admitted head moves its
    /// channel's baseline to its number. The member is heard before it is judged, as pico marks
    /// the peer received before its SN check: a stale head from a known address is liveness all
    /// the same.
    pub fn admit_member_head(
        &self,
        src: SocketAddr,
        head: crate::peer_row::RxHead,
        now_ms: u64,
    ) -> HeadIngest {
        self.admit_head_of(self.find_by_src(src), head, now_ms)
    }

    /// [`Self::admit_member_head`] for a walk that looked the member up already: `row` its row,
    /// `None` for an address no member holds.
    pub(crate) fn admit_head_of(
        &self,
        row: Option<usize>,
        head: crate::peer_row::RxHead,
        now_ms: u64,
    ) -> HeadIngest {
        if !self.running {
            return HeadIngest::SessionNotRunning;
        }
        let Some((peer_idx, slot)) = row.and_then(|idx| Some((idx, self.peers.get(idx)?))) else {
            self.note_unmet();
            return HeadIngest::UnknownPeer;
        };
        slot.rx.heard(now_ms);
        let verdict = slot.rx.admit_head(head);
        if head.reliable && matches!(verdict, sn::RxAdmit::Gap { .. }) {
            self.debt_of(slot).lost();
            slot.standing.has_no(Standing::WHOLE);
            #[cfg(feature = "group-key-form")]
            slot.list().missed();
        } else if head.reliable && self.debt_of(slot).is_doubted() {
            self.note_number_again(peer_idx, slot, verdict, now_ms);
        }
        HeadIngest::Judged {
            peer_idx,
            sn_mask: slot.rx.gates().ring(),
            verdict,
        }
    }

    /// A frame of the member in row `row` was judged `verdict` since a JOIN there stated what the one
    /// before it did, as the first word of a life begun again does and one come late
    /// ([`NodeDebt::DOUBTED`]). In its turn behind that JOIN, it has a number heard of the node before,
    /// and none says a number twice in one life: it began again, and what it said before ends as the
    /// lease of that life does. One that goes on is heard past what the JOIN stated. Of a node that
    /// numbers each priority apart nothing says that this one's was heard before.
    #[cold]
    fn note_number_again(&self, row: usize, slot: &PeerSlot<W>, verdict: sn::RxAdmit, now_ms: u64) {
        #[cfg(feature = "transport-qos")]
        let apart = slot.offered_qos;
        #[cfg(not(feature = "transport-qos"))]
        let apart = false;
        let began = matches!(verdict, sn::RxAdmit::Accept)
            && slot.standing.is(Standing::WHOLE)
            && !slot.standing.is(Standing::BESIDE)
            && self.is_met_last(row);
        if !began || apart {
            return;
        }
        self.debt_of(slot).has(NodeDebt::DOUBTED, false);
        // The end of that lease, or of the time the node had to answer, was let by as the doubt stood:
        // one that owes an answer and has no beat left for it had all of them.
        let debt = self.debt_of(slot);
        if (slot.standing.former_ms(now_ms)).is_some_and(|ends_ms| now_ms >= ends_ms)
            || (debt.owed() && debt.left() == 0)
        {
            self.former_over(slot);
        }
    }

    /// The life the node of `slot` was in before at its address is over, which the host is told
    /// ([`TokenAct::EndFormer`]).
    fn former_over(&self, slot: &PeerSlot<W>) {
        slot.standing.former_over();
        self.owes_join.again.is_over();
    }

    /// The last number the member in row `idx` said on the reliable channel of `priority`, or the one
    /// before the first its JOIN said comes next: `None` for a row no member holds.
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn last_heard(&self, idx: usize, priority: crate::qos::Priority) -> Option<sn::Sn> {
        self.standing_at(idx)?.rx.gates().last(priority)
    }

    /// The pool-slot index of the live peer at source address `src` — the
    /// multicast reassembly chain key ([`multicast_chain_key`]). `None` if
    /// no live peer is keyed there. The index is stable for the peer's
    /// lifetime; the caller aborts the slot's chains at eviction
    /// ([`close_by_src`] / [`drop_by_src_evicting`] / [`sweep_with`]) so a
    /// recycled index can never continue a dead peer's chain.
    ///
    /// [`close_by_src`]: MulticastDispatcher::close_by_src
    /// [`drop_by_src_evicting`]: MulticastDispatcher::drop_by_src_evicting
    /// [`sweep_with`]: MulticastDispatcher::sweep_with
    pub fn peer_index_by_src(&self, src: SocketAddr) -> Option<usize> {
        self.find_by_src(src)
    }

    /// What row `idx` keeps of its member's messages ([`MemberRow::Chains`]), to change: `None` past
    /// the rows. The group's read stages a fragment in it, and gives its buffers back to the arena
    /// they are claimed of before the row is freed.
    pub fn member_chains_mut(&mut self, idx: usize) -> Option<&mut W::Chains> {
        self.peers.get_mut(idx).map(|peer| &mut peer.chains)
    }

    /// R2848 — the zid the live peer at source address `src` announced in the
    /// JOIN that admitted it, or `None` if no live peer is keyed there. The
    /// identity a received network message is counted under: the wire names
    /// the sender only by its address.
    pub fn peer_zid_by_src(&self, src: SocketAddr) -> Option<&[u8]> {
        self.peer_zid(self.find_by_src(src)?)
            .map(SessionZid::as_slice)
    }

    /// The zid the live peer in row `peer_idx` announced ([`Self::peer_zid_by_src`]), for a
    /// walk that found the row already.
    // One body: each place that names a member inlined the read of its row.
    #[inline(never)]
    pub(crate) fn peer_zid(&self, peer_idx: usize) -> Option<&SessionZid> {
        self.peers.get(peer_idx)?.rx.zid()
    }

    /// Refresh a live peer's lease on any non-Join inbound message attributed
    /// by source address (§3.1 RxDispatch Frame / Fragment / KeepAlive / OAM,
    /// which carry NO zid on the wire). Returns `true` if a live peer was at
    /// `src`. The FSM is not driven (last_seen is Router-side state); the
    /// peer stays Active.
    pub fn refresh_by_src(&self, src: SocketAddr, now_ms: u64) -> bool {
        match self.find_by_src(src).and_then(|idx| self.peers.get(idx)) {
            Some(peer) => {
                peer.rx.heard(now_ms);
                true
            }
            None => false,
        }
    }

    /// Ingest an explicit Close from the peer at `src` (§3.2 -> Expired; the
    /// Close carries no zid, so it is attributed by source address). Drives
    /// the peer `peer.lost` (`emit_peer_lost`) + recycle and frees the slot.
    /// Returns `true` if a live peer was at `src`.
    pub fn close_by_src(&mut self, src: SocketAddr) -> bool {
        self.close_by_src_with(src, |_| {})
    }

    /// R311y784 — [`close_by_src`](MulticastDispatcher::close_by_src) with a
    /// departure observer, the announced-departure twin of
    /// [`sweep_with`](MulticastDispatcher::sweep_with)'s inferred one.
    ///
    /// `on_lost` is where the peer machine's `emit_peer_lost` duty hands the
    /// departure, before the slot recycles: once the zid is cleared there is no
    /// peer left to name. It does not fire when no live peer is at `src` — an
    /// unattributable Close (a stale datagram, a peer never admitted) must not
    /// manufacture a departure event, and with no peer there is no machine to
    /// enter Expired.
    pub fn close_by_src_with(
        &mut self,
        src: SocketAddr,
        on_lost: impl FnOnce(MulticastPeerLost),
    ) -> bool {
        self.drop_by_src_with(src, MulticastPeerLostReason::Closed, on_lost)
    }

    /// R2379 — drop the peer at `src` for a NAMED reason: the general form
    /// [`close_by_src_with`](MulticastDispatcher::close_by_src_with) is the
    /// announced-departure special case of.
    ///
    /// A reason PARAMETER rather than a second eviction entry point, which is
    /// the shape R2333 settled on this same file: the departure mechanics
    /// (handed up by the peer machine's `emit_peer_lost` while the zid still
    /// exists, and only for a live peer so an unattributable datagram cannot
    /// manufacture a departure) are invariant across causes, and a copy per
    /// cause is what lets the two drift.
    pub fn drop_by_src_with(
        &mut self,
        src: SocketAddr,
        reason: MulticastPeerLostReason,
        on_lost: impl FnOnce(MulticastPeerLost),
    ) -> bool {
        self.drop_by_src_evicting(src, reason, |_, _| {}, on_lost)
    }

    /// [`drop_by_src_with`](MulticastDispatcher::drop_by_src_with) with the
    /// peer's pool-slot index handed to `on_evict` before the slot recycles,
    /// as [`sweep_with`](MulticastDispatcher::sweep_with) hands it for an
    /// expired peer: the reassembly-running host aborts that index's chains
    /// there, so the next peer given the index cannot continue them.
    pub fn drop_by_src_evicting(
        &mut self,
        src: SocketAddr,
        reason: MulticastPeerLostReason,
        on_evict: impl FnOnce(usize, &mut W::Chains),
        on_lost: impl FnOnce(MulticastPeerLost),
    ) -> bool {
        match self.find_by_src(src) {
            Some(idx) => {
                if let Some(lost) = self.let_go_row(idx, reason, on_evict) {
                    on_lost(lost);
                }
                true
            }
            None => false,
        }
    }

    /// Let the member in row `idx` go for `reason`: its address leaves the index, its machine is
    /// left Free and it is counted out. One body for
    /// a Close, a JOIN whose terms changed and a lease that ran out, out of line as a departure
    /// is never a sample's path. The caller has aborted the row's chains, and tells the departure
    /// this answers: `None` for a row no member holds, or whose machine owes none.
    #[inline(never)]
    fn depart(&mut self, idx: usize, reason: MulticastPeerLostReason) -> Option<MulticastPeerLost> {
        let sender = self.sender_at(idx);
        let peer = self.peers.get(idx)?;
        let addr = peer.src;
        let zid = peer.rx.zid().copied();
        let src = addr.map_or(0, source_hash);
        let due_ms = peer.rx.lapse_due_ms().unwrap_or(u64::MAX);
        let row = usize::from(peer.standing.debt);
        let debt = self.debt_of(peer);
        let shown = debt.shown();
        let (beside, many) = zid.filter(|_| debt.many).map_or((None, false), |zid| {
            let mut others = self.addresses_of(&zid).filter(|at| *at != idx);
            (others.next(), others.next().is_some())
        });
        if let Some(addr) = addr {
            self.by_src.left(&addr);
        }
        // One that did not say it goes may still stand: a stretch of its datagrams was lost, its
        // terms changed, or another node took the address it left.
        let said = matches!(reason, MulticastPeerLostReason::Closed);
        let stood_at = (!said && beside.is_none()).then_some(src);
        let peer = self.peers.get_mut(idx)?;
        let lost = peer.evict(reason, sender, stood_at);
        peer.standing = Standing::left(if stood_at.is_some() { shown } else { 0 });
        self.members = self.members.saturating_sub(1);
        #[cfg(feature = "group-key-form")]
        self.naming.moved();
        let Some(beside) = beside else {
            // It was the last address of its node, which owes nothing any more.
            if let Some(row) = self.peers.get_mut(row) {
                row.debt = NodeDebt::free();
            }
            return lost;
        };
        self.besides = self.besides.saturating_sub(1);
        let moved = zid.is_some_and(|zid| {
            let mut rows = self.addresses_of(&zid).filter_map(|at| self.peers.get(at));
            rows.any(|peer| {
                let others = peer.standing.others_ms(due_ms);
                others.is_some_and(|ends_ms| due_ms <= ends_ms)
            })
        });
        if let Some(peer) = self.peers.get(beside).filter(|_| !many) {
            peer.standing.alone();
        }
        if let Some(row) = self.peers.get_mut(row) {
            row.debt.many = many;
            row.debt.has(NodeDebt::MOVED, moved);
        }
        lost
    }

    /// Evict every live peer whose hold window
    /// (`last_seen + advertised lease`)
    /// has wholly elapsed at `now_ms`, counted from the end of the
    /// millisecond `last_seen` names, driving `peer.lost` (`emit_peer_lost`) +
    /// recycle into only those slots (a recycled slot is Free and cannot
    /// fire a stale lease). R311ks — each peer is held per ITS OWN
    /// JOIN-advertised lease (zenoh-pico evicts against `peer->_lease`,
    /// multicast/lease.c:124). Returns
    /// the number of peers expired (§3.1 PeerSweep).
    pub fn sweep(&mut self, now_ms: u64) -> usize {
        self.sweep_with(now_ms, |_| {}, |_| {})
    }

    /// [`sweep`](MulticastDispatcher::sweep) with two eviction observers, one
    /// per consumer, both called for each expired peer before its slot is
    /// recycled.
    ///
    /// `on_evict` gets the peer's pool-slot index: this node's private slot
    /// key, valid only until the slot recycles. The reassembly-running host
    /// aborts the evicted peer's in-progress chains there (pico's per-entry
    /// dbufs die with the peer entry; the wz chains are keyed by slot index, so
    /// they must be aborted before the index can be re-issued to a new peer).
    /// It is called by the Router itself, ahead of the eviction, so the chain
    /// abort does not depend on any duty of the peer machine.
    ///
    /// `on_lost` gets the peer's [`MulticastPeerLost`] departure, its wire
    /// identity and the inferred reason: what an observer can act on and what
    /// both upstreams hand up. It is where the peer machine's `emit_peer_lost`
    /// duty hands the departure as the peer enters Expired.
    ///
    /// What a table keeps of a member's messages in its own row ([`MemberRow::Chains`]) is not
    /// handed here: such a table is swept by [`Self::sweep_one`], whose observer is given it.
    ///
    /// A session that is not running sweeps nothing (see [`Self::is_running`]).
    pub fn sweep_with(
        &mut self,
        now_ms: u64,
        mut on_evict: impl FnMut(usize),
        mut on_lost: impl FnMut(MulticastPeerLost),
    ) -> usize {
        let mut expired = 0usize;
        let mut walk = LapseWalk::new();
        let mut evicted = |at: usize, _: &mut W::Chains| on_evict(at);
        while let Some(departed) = self.sweep_one(now_ms, &mut walk, &mut evicted) {
            if let Some(lost) = departed {
                on_lost(lost);
            }
            expired = expired.saturating_add(1);
        }
        expired
    }

    /// The next member past the rows `walk` read whose lease lapsed at `now_ms`, let go of as
    /// [`Self::sweep_with`] lets each go, its row and what the row keeps of its messages handed to
    /// `on_evict` first: `Some` of the departure it answers (`None` inside for a machine that owes none), and `None` once no row past them
    /// lapsed, or the session is not running. A walk made before the first lapse
    /// ([`Self::first_lapse_ms`]) reads no member. One made at it keeps the first lapse of the
    /// members it passes that stand and holds it as the next once it has read every row: a member's
    /// lease is a peer's, judged at the instant it was last heard plus the lease it is held to
    /// (`PeerCommon::lapse_due_ms`), as a link's is. One member a call, so a host that tells each
    /// departure while the table is not held lets each go apart.
    ///
    /// Each member is judged at its own lapse: a group holds
    /// no judgment of its own, so a member quiet for its lease is let go then, never later than
    /// zenoh-pico's lease task, which judges every member at once each least lease of the group
    /// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
    /// `return _z_fut_fn_result_wake_up_after(min_lease);`), lets one go after up to two of its own.
    pub fn sweep_one(
        &mut self,
        now_ms: u64,
        walk: &mut LapseWalk,
        on_evict: &mut impl FnMut(usize, &mut W::Chains),
    ) -> Option<Option<MulticastPeerLost>> {
        // A session that is not running holds no member for the walk to find.
        // It moves on only once a walk has passed every row, so each call of one walk reads the same.
        if now_ms < self.first_lapse_ms {
            return None;
        }
        while let Some(slot) = self.peers.get(walk.at) {
            let at = walk.at;
            walk.at = at.wrapping_add(1);
            // A free row holds no member, and so no lease to judge.
            let Some(due_ms) = slot.rx.lapse_due_ms().filter(|_| slot.stands()) else {
                continue;
            };
            if now_ms >= due_ms {
                let first = self.first_to_lapse(at);
                if first != at {
                    // The row itself is read again behind it.
                    walk.at = at;
                }
                return Some(self.let_go_row(
                    first,
                    MulticastPeerLostReason::LeaseExpired,
                    &mut *on_evict,
                ));
            }
            walk.first_lapse_ms = walk.first_lapse_ms.min(due_ms);
            // The lease of a life that is over ends as a member's does, and not by the beats of the asks:
            // one lost, or an answer, puts it off by nothing.
            if let Some(ends_ms) = slot.standing.former_ms(now_ms) {
                if now_ms < ends_ms {
                    walk.first_lapse_ms = walk.first_lapse_ms.min(ends_ms);
                } else if !self.debt_of(slot).is_doubted() {
                    self.former_over(slot);
                }
            }
            #[cfg(feature = "transport-keepalive")]
            {
                let lease_ms = slot.rx.lease_ms().unwrap_or_default();
                walk.least_lease_ms = walk.least_lease_ms.min(lease_ms);
            }
        }
        #[cfg(feature = "transport-keepalive")]
        {
            self.least_lease_ms = walk.least_lease_ms;
        }
        self.first_lapse_ms = walk.first_lapse_ms;
        None
    }

    /// What a start marker on a member's fragment past a gap does to the message under way, as
    /// the session's `fragment-first-after-gap` says.
    #[cfg(all(
        feature = "reassembly",
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close"
    ))]
    pub(crate) fn first_after_gap(&self) -> crate::reassembly_dispatch::FirstAfterGap {
        crate::reassembly_dispatch::FirstAfterGap::of_policy(self.config.first_after_gap.get())
    }

    /// The row of the member at `src`: by the index of a table that grows, by a scan of the fixed
    /// rows of one that does not, and by the links of its spare rows.
    // One body: the scan compares an address of either family against every row, and each of the
    // receive's handlers that names a member by its source inlined a copy of it.
    #[inline(never)]
    fn find_by_src(&self, src: SocketAddr) -> Option<usize> {
        #[cfg(all(
            test,
            feature = "reassembly",
            feature = "codec-push",
            feature = "rx-push",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        member_lookups::count();
        let last = usize::try_from(self.last_row.load(Ordering::Relaxed)).unwrap_or(usize::MAX);
        if self
            .peers
            .get(last)
            .is_some_and(|peer| peer.matches_src(src))
        {
            return Some(last);
        }
        let found = match self.by_src.lookup(&src) {
            // A row the index names is the member's only where that row holds the address: one
            // that holds another's is read as no member's, so no datagram moves another member's
            // gates or lease, and a JOIN from the address is admitted afresh, which writes the
            // index anew.
            Some(found) => found.filter(|&idx| {
                self.peers
                    .get(idx)
                    .is_some_and(|peer| peer.matches_src(src))
            }),
            None => self
                .peers
                .find(|| source_hash(src), |peer| peer.matches_src(src)),
        };
        if let Some(idx) = found {
            self.last_row.store(idx as u64, Ordering::Relaxed);
        }
        found
    }
}

/// The rows of a table of spare ones ([`TableGrowth::SPARE`]) whose members' messages rejoin beside
/// one another whatever channels each numbers its fragments on: the members of a table laid out
/// whole. More of them rejoin where each is in one channel.
#[cfg(feature = "reassembly")]
pub const SPARE_ROWS_REJOINING: usize = 32;

/// What a member that sends from `src` is found under in a table's links (`PeerRows::find`): the words
/// of its address and its port added, so nodes numbered one after another, and programs of one node
/// on ports of their own, each fall apart.
fn source_hash(src: SocketAddr) -> u32 {
    let host = match src.ip() {
        core::net::IpAddr::V4(ip) => u32::from(ip),
        core::net::IpAddr::V6(ip) => ip.segments().chunks(2).fold(0u32, |sum, words| {
            let word = words
                .iter()
                .fold(0u32, |word, half| (word << 16) | u32::from(*half));
            sum.wrapping_add(word)
        }),
    };
    host.wrapping_add(u32::from(src.port()))
}

/// How many times this thread looked a member's row up by its address
/// ([`MulticastDispatcher::find_by_src`]): what a test holds the walk of a datagram to.
#[cfg(all(
    test,
    feature = "reassembly",
    feature = "codec-push",
    feature = "rx-push",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub(crate) mod member_lookups {
    std::thread_local! {
        static MADE: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// One more.
    pub(super) fn count() {
        MADE.with(|made| made.set(made.get() + 1));
    }

    /// Those made since the last take.
    pub(crate) fn take() -> usize {
        MADE.with(core::cell::Cell::take)
    }
}

/// The multicast reassembly chain key for the peer in pool slot
/// `peer_idx`. Multicast peers are keyed by SOURCE ADDRESS, not zid (the
/// same zid can be live at two addresses — two distinct peers, two
/// distinct fragment streams), and a `SocketAddr` does not fit the
/// reassembly chain key's fixed buffer (IPv6 + port = 18 bytes > 16) —
/// the slot index is the compact per-peer identity instead. It is unique
/// among live peers; eviction aborts the slot's chains
/// ([`MulticastDispatcher::sweep_with`] / the host's close hook) before
/// the index is re-issued, so a recycled index can never continue a dead
/// peer's chain. (Keying by the wire zid would let a peer at another
/// address graft fragments into a victim's chain — the zid is
/// attacker-chosen wire data; the source address is the transport
/// identity, exactly pico's per-`_remote_addr` dbuf.)
#[cfg(feature = "reassembly")]
pub fn multicast_chain_key(peer_idx: usize) -> [u8; 4] {
    (peer_idx as u32).to_le_bytes()
}

/// A `Fragment` a group member sent, as its head decodes it: who sent it, its channel and
/// sequence number, whether more of its chain follows, its QoS band, its chain-boundary
/// markers and its payload.
#[cfg(all(
    feature = "reassembly",
    any(feature = "alloc", feature = "storage-profile")
))]
#[derive(Clone, Copy, Debug)]
pub struct GroupFragment<'a> {
    /// The member that sent it.
    pub src: SocketAddr,
    /// Whether it rode the reliable channel.
    pub reliable: bool,
    /// Its sequence number on that channel.
    pub sn: u64,
    /// Whether more fragments of its chain follow.
    pub more: bool,
    /// The QoS band it rode, `Priority::DEFAULT` for a member without QoS.
    pub priority: crate::qos::Priority,
    /// The chain-boundary markers its ext chain carries.
    pub markers: crate::extfragment::FragmentMarkers,
    /// Its payload.
    pub payload: &'a [u8],
}

/// Ingest one `Fragment` a group member sent: the
/// pipeline of zenoh-pico's `_z_multicast_handle_fragment_inner` (the per-peer, per-channel SN gate, the abort of the channel's chain on an
/// out-of-order fragment, the chain staged under the slot-index key with the peer's
/// negotiated markers armed), with the completed chain READ IN THE SLOT its fragments
/// were staged into and handed over record by record, as a `Frame`'s payload is:
/// ARCHITECTURE section 9.3, the one copy a reassembled message costs is the staging
/// of its fragments. Each Push, Request and Response record is lent as
/// [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace), the
/// control kinds likewise (a member's declarations scoped by the member, whose column the record
/// walk is handed),
/// and a chain that carries no record is reported as an empty frame, as an empty `Frame` is.
///
/// A completed chain whose records do not decode is dropped after the records before
/// it were handed over, as the frame walk drops a payload (a multicast peer has no
/// session to tell: the datagram stays unanswered). A build with `transport-stats` counts each
/// record lent against the member that sent it, by the class read off the record.
///
/// A fragment whose reliable channel jumped forward is staged as the next one is, its member
/// kept: `reliable-gap-reconnect` reopens a unicast link, and a group has none to reopen.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) fn ingest_multicast_fragment_in_place<
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    F,
    Grow: TableGrowth,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    fragment: GroupFragment<'_>,
    now_ms: u64,
    mut on_event: crate::group_hold::Held<'_, F>,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))] counted: &mut dyn FnMut(
        &[u8],
        &crate::network_message::RecordClass<'_>,
    ),
) where
    F: crate::driver_loop::EventSink + ?Sized,
{
    let GroupFragment {
        src,
        reliable,
        sn,
        priority,
        ..
    } = fragment;
    let head = crate::peer_row::RxHead {
        priority,
        reliable,
        sn,
    };
    let judged = dispatcher
        .get(on_event.hold())
        .admit_member_head(src, head, now_ms);
    let (peer_idx, sn_mask, missing) = match judged {
        // Dropped alone: the message under way on its channel is as it was.
        HeadIngest::Judged {
            verdict: crate::sn::RxAdmit::Stale,
            ..
        } => return,
        HeadIngest::Judged {
            peer_idx,
            sn_mask,
            verdict,
        } => (
            peer_idx,
            sn_mask,
            match verdict {
                crate::sn::RxAdmit::Gap { missing } => missing,
                _ => 0,
            },
        ),
        HeadIngest::UnknownPeer | HeadIngest::SessionNotRunning => {
            // Its own, and the one before it that its sender left out where it carries nothing.
            #[cfg(wz_group_counts_loss)]
            let numbers = u32::from(fragment.payload.is_empty()).saturating_add(1);
            #[cfg(wz_group_counts_loss)]
            if dispatcher
                .get(on_event.hold())
                .turned_away_head(judged, src, head, numbers)
            {
                on_event.event(crate::driver_loop::IterationEvent::FrameTurnedAway);
            }
            // Its first fragment says what it answers (`multicast_rx::tell_unmet_answers`).
            if crate::session_tables::MAY_TELL_CUT
                && judged == HeadIngest::UnknownPeer
                && fragment.markers.first
            {
                if let Some(answered) = crate::network_message::reply_to(fragment.payload) {
                    on_event.event(crate::driver_loop::IterationEvent::AnswerUnread(answered));
                }
            }
            return;
        }
    };
    // A fragment that carries nothing one number on is how its sender says it dropped the rest of a
    // message for want of room and left the number out, as on a link (`drive::refuse_frame`).
    #[cfg(wz_group_counts_loss)]
    if missing > u32::from(fragment.payload.is_empty()) {
        on_event.miss_frames(missing);
    }
    if crate::session_tables::MAY_TELL_CUT && reliable && missing != 0 {
        let table = dispatcher.get(on_event.hold());
        let (member, sender) = (table.peer_zid(peer_idx).copied(), table.sender_at(peer_idx));
        on_event.miss_answers(member, sender);
    }
    let (honours_markers, first_after_gap) = {
        let table = dispatcher.get(on_event.hold());
        (
            table.peer_honours_fragment_markers(peer_idx),
            table.first_after_gap(),
        )
    };
    // Staged before what the walk of a completed chain keeps of the member's row is read: the
    // row's own buffers are written through the table held alone.
    let Some(chains) = dispatcher
        .exclusive(on_event.hold())
        .member_chains_mut(peer_idx)
    else {
        return;
    };
    let staged = reasm.stage(
        chains,
        MemberFragment {
            member: peer_idx,
            honours_markers,
            missing,
            first_after_gap,
            sn_mask,
            fragment,
        },
    );
    // The member the chain is from, copied out of the peer table: it is named to the observer
    // ahead of the records, as the owned form names it ahead of its `Poll`.
    let member = dispatcher.get(on_event.hold()).peer_zid(peer_idx).copied();
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    let sender = dispatcher
        .get(on_event.hold())
        .member_sender(peer_idx, reliable);
    // A completed chain that does not decode ends its walk where it fails, and nothing more is
    // owed to the sender of a datagram on a group: the error is not reported. A member's chain is
    // read whole, so no record buffer is kept for it across fragments.
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut count = |record: &crate::network_message::RecordClass<'_>| {
        if let Some(member) = &member {
            counted(member.as_slice(), record);
        }
    };
    let face = crate::driver_loop::ChainFace::new(
        dispatcher.get(on_event.hold()).chain_rules(),
        member,
        false,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut count,
    );
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    let face = face.with_member(sender);
    // SAFETY: the walk of the chain's records holds the sink's lock again after each record one of
    // these is asked of, and once the chain is walked (`walk_rejoined`), before they are let go of.
    #[cfg(any(
        feature = "routing-namespace",
        feature = "multicast-declarations",
        feature = "multicast-ingress-gate",
        wz_hears_lists
    ))]
    let rows = unsafe { dispatcher.across_records() };
    // What a whole message of a member shows of its keys is heard first, as a `Frame`'s records are.
    #[cfg(wz_hears_lists)]
    let lacks = core::cell::Cell::new(false);
    #[cfg(wz_hears_lists)]
    let look = |record: &crate::driver_loop::InPlaceRecord<'_, '_>| {
        lacks.set(lacks.get() | rows.hear_shown(peer_idx, record));
        true
    };
    #[cfg(wz_hears_lists)]
    let awaits = reliable && rows.awaits_shown(peer_idx);
    #[cfg(wz_hears_lists)]
    let face = face.with_hears(awaits.then_some((&look as &crate::driver_loop::Look<'_>, &lacks)));
    // The member's declarations and namespace, and its aliases, ask of each record of the chain as
    // of a `Frame`'s.
    #[cfg(feature = "multicast-declarations")]
    let mut ingress = rows.member_ingress(peer_idx);
    #[cfg(feature = "multicast-declarations")]
    let face = match ingress.as_mut() {
        Some(ingress) => face.with_admission(ingress),
        None => face,
    }
    .with_aliases(rows.member_aliases(peer_idx));
    // The member's namespace strips each record of the chain, as a `Frame`'s.
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let mut namespace = rows.namespace_scope(peer_idx);
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let face = match namespace.as_deref_mut() {
        Some(ingress) => face.with_admission(ingress),
        None => face,
    };
    let on_event = on_event.lend();
    // The records of a completed chain are asked of the gate as a `Frame`'s are.
    #[cfg(feature = "multicast-ingress-gate")]
    let mut gated = GatedSink::new(rows.ingress_gate(), on_event);
    #[cfg(feature = "multicast-ingress-gate")]
    let on_event = &mut gated;
    reasm.hand(staged, now_ms, face, on_event);
}

/// Abort both of a peer slot's reassembly chains (reliable + best-effort)
/// at eviction — the host's hook for [`MulticastDispatcher::sweep_with`] /
/// the Close arm, fired BEFORE the slot recycles. zenoh-pico parity: the
/// per-entry defragmentation buffers die with the peer entry; the wz
/// chains are keyed by slot index ([`multicast_chain_key`]), so they must
/// be aborted before the index can be re-issued to a new peer.
#[cfg(feature = "reassembly")]
pub fn abort_peer_chains<const SLOTS: usize, const CAP: usize, S, P>(
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    peer_idx: usize,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
{
    let key = multicast_chain_key(peer_idx);
    // R311y227 — a qos peer can hold an in-flight chain on ANY priority conduit,
    // so abort every `(priority, reliable)` chain before the slot recycles (else
    // a recycled index inherits a dead qos peer's non-DEFAULT chain). A non-qos
    // peer only ever fills the DEFAULT conduit, so the extra aborts are no-ops;
    // without `transport-qos` there is only the DEFAULT conduit to clear.
    #[cfg(feature = "transport-qos")]
    for i in 0..crate::qos::Priority::NUM as u8 {
        let p = crate::qos::Priority::from_wire(i);
        reasm.abort_channel(&key, p, true);
        reasm.abort_channel(&key, p, false);
    }
    #[cfg(not(feature = "transport-qos"))]
    {
        reasm.abort_channel(&key, crate::qos::Priority::DEFAULT, true);
        reasm.abort_channel(&key, crate::qos::Priority::DEFAULT, false);
    }
}

/// One fragment a group member sent, as the members' chains read it once the member's gate
/// admitted its head: the member's row, whether the member marks its chains, how many numbers the
/// gate found missing before the fragment on its channel, what the group says of a start marker
/// behind them, the mask of the member's sequence-number ring, and the fragment.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemberFragment<'a> {
    pub(crate) member: usize,
    pub(crate) honours_markers: bool,
    pub(crate) missing: u32,
    pub(crate) first_after_gap: crate::reassembly_dispatch::FirstAfterGap,
    pub(crate) sn_mask: sn::Sn,
    pub(crate) fragment: GroupFragment<'a>,
}

// Each row holds its member's buffers, where the table's rows keep them; a table that adds rows
// past its fixed ones claims as many more as the group admits members, which the session's stated
// pool bounds. A buffer is as long as the longest message, so a table of spare rows claims the buffers
// of the first members of them that rejoin at once, whichever they are.
#[cfg(feature = "reassembly")]
impl<const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow> crate::chain_staging::ChainClaims
    for MulticastDispatcher<MAX_PEERS, Grow, W>
{
    const AT_ONCE: Option<usize> = if Grow::GROWS && W::Chains::CHAINS > 0 {
        None
    } else if Grow::SPARE < SPARE_ROWS_REJOINING {
        MAX_PEERS
            .saturating_add(Grow::SPARE)
            .checked_mul(W::Chains::CHAINS)
    } else {
        MAX_PEERS
            .saturating_add(SPARE_ROWS_REJOINING)
            .checked_mul(W::Chains::CHAINS)
    };
}

/// Where a group's members' fragments rejoin, keyed by each member's row of the member table: the
/// face's reassembly Router (`ReassemblyDispatcher`), its chains keyed by
/// [`multicast_chain_key`], or a member's own buffers, one for each channel, which lie in its
/// row of that table (`crate::face_rejoin::MemberRejoin`), as zenoh-pico's member entries hold
/// theirs. `X` is what the table's rows keep ([`MemberRow::Chains`]): each call that reads or
/// changes a member's chains is handed its row's. A row's chains are let go of before the row is
/// given to another member.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) trait MemberChains<X> {
    /// A fragment read into its member's chains ([`Self::stage`]), for [`Self::hand`].
    type Staged<'f>;
    /// The member at `member` leaves: every chain of its row is let go of.
    fn let_go(&mut self, member: usize, chains: &mut X);
    /// End the chains past their deadline at `now_ms`, each told `on_event`; nothing where a
    /// chain has no deadline.
    fn sweep_deadlines<F: FnMut(crate::driver_loop::IterationEvent<'_, '_>)>(
        &mut self,
        now_ms: u64,
        on_event: &mut F,
    );
    /// Read `fragment` into what its member's row keeps, nothing handed out yet. What keeps its
    /// chains itself reads nothing here: it stages and walks a fragment in one pass
    /// ([`Self::hand`]).
    fn stage<'f>(&mut self, chains: &mut X, fragment: MemberFragment<'f>) -> Self::Staged<'f>;
    /// Where the fragment `staged` completes its member's message, walk the message's records
    /// into `sink` with what `face` says, then tell `sink` the chain it ended besides its own,
    /// a message that did not decode where `face` reports it, and its own drop, in that order.
    fn hand<F: crate::driver_loop::EventSink + ?Sized>(
        &mut self,
        staged: Self::Staged<'_>,
        now_ms: u64,
        face: crate::driver_loop::ChainFace<'_>,
        sink: &mut F,
    );
    /// What is kept of the nodes whose JOINs were not heard yet, `None` where nothing is; with
    /// `borrow`, in a chain buffer borrowed for it where there is none, `None` where none can be. The
    /// Router lends none.
    #[cfg(wz_keeps_unmet)]
    fn unmet(&mut self, _borrow: bool) -> Option<crate::unmet::Unmet<'_>> {
        None
    }
    /// Give the place [`Self::unmet`] borrowed back where nothing is left in it.
    #[cfg(wz_keeps_unmet)]
    fn settle_unmet(&mut self) {}
}

#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
impl<X, const SLOTS: usize, const CAP: usize, S, P> MemberChains<X>
    for ReassemblyDispatcher<SLOTS, CAP, S, P>
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
{
    type Staged<'f> = MemberFragment<'f>;

    fn let_go(&mut self, member: usize, _: &mut X) {
        abort_peer_chains(self, member);
    }

    fn sweep_deadlines<F: FnMut(crate::driver_loop::IterationEvent<'_, '_>)>(
        &mut self,
        now_ms: u64,
        on_event: &mut F,
    ) {
        crate::reassembly_dispatch::sweep_reporting(self, now_ms, on_event);
    }

    fn stage<'f>(&mut self, _: &mut X, fragment: MemberFragment<'f>) -> MemberFragment<'f> {
        fragment
    }

    fn hand<F: crate::driver_loop::EventSink + ?Sized>(
        &mut self,
        fragment: MemberFragment<'_>,
        now_ms: u64,
        face: crate::driver_loop::ChainFace<'_>,
        sink: &mut F,
    ) {
        // The Router judges a continuation against its chain's last, as zenoh's defragmentation
        // does, and a start marker past a gap as its own config says, which its host built of the
        // same session's policy.
        let MemberFragment {
            member,
            honours_markers,
            sn_mask,
            fragment:
                GroupFragment {
                    reliable,
                    sn,
                    more,
                    priority,
                    markers,
                    payload,
                    ..
                },
            ..
        } = fragment;
        let key = multicast_chain_key(member);
        self.set_fragmentation_markers(honours_markers);
        let fragment = ReassemblyFragment {
            peer_key: &key,
            reliable,
            sn,
            more: u8::from(more),
            payload,
            priority,
            markers,
        };
        let plan = self.plan(&fragment);
        crate::driver_loop::rejoin_fragment(self, fragment, plan, sn_mask, now_ms, face, sink);
    }
}

/// A fragment staged into the kind of chains its session chose ([`MemberChains::stage`] of
/// `ChosenChains`).
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) enum ChosenStaged<R, O> {
    /// Into the Router of the group's face.
    Router(R),
    /// Into the member's own buffers.
    Own(O),
}

// The choice is made at each call and not before the walk, so a build that carries both kinds holds
// one walk of a member's datagram.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
impl<X, R: MemberChains<X>, O: MemberChains<X>> MemberChains<X>
    for crate::group_step::ChosenChains<'_, R, O>
{
    type Staged<'f> = ChosenStaged<R::Staged<'f>, O::Staged<'f>>;

    fn let_go(&mut self, member: usize, chains: &mut X) {
        match self {
            Self::Router(router) => router.let_go(member, chains),
            Self::Own(own) => own.let_go(member, chains),
        }
    }

    fn sweep_deadlines<F: FnMut(crate::driver_loop::IterationEvent<'_, '_>)>(
        &mut self,
        now_ms: u64,
        on_event: &mut F,
    ) {
        match self {
            Self::Router(router) => MemberChains::<X>::sweep_deadlines(*router, now_ms, on_event),
            Self::Own(own) => MemberChains::<X>::sweep_deadlines(*own, now_ms, on_event),
        }
    }

    fn stage<'f>(&mut self, chains: &mut X, fragment: MemberFragment<'f>) -> Self::Staged<'f> {
        match self {
            Self::Router(router) => ChosenStaged::Router(router.stage(chains, fragment)),
            Self::Own(own) => ChosenStaged::Own(own.stage(chains, fragment)),
        }
    }

    fn hand<F: crate::driver_loop::EventSink + ?Sized>(
        &mut self,
        staged: Self::Staged<'_>,
        now_ms: u64,
        face: crate::driver_loop::ChainFace<'_>,
        sink: &mut F,
    ) {
        match (self, staged) {
            (Self::Router(router), ChosenStaged::Router(staged)) => {
                MemberChains::<X>::hand(*router, staged, now_ms, face, sink)
            }
            (Self::Own(own), ChosenStaged::Own(staged)) => {
                MemberChains::<X>::hand(*own, staged, now_ms, face, sink)
            }
            // A session keeps the kind it chose, so what one kind staged is handed by it.
            _ => {}
        }
    }

    #[cfg(wz_keeps_unmet)]
    fn unmet(&mut self, borrow: bool) -> Option<crate::unmet::Unmet<'_>> {
        match self {
            Self::Router(_) => None,
            Self::Own(own) => own.unmet(borrow),
        }
    }

    #[cfg(wz_keeps_unmet)]
    fn settle_unmet(&mut self) {
        if let Self::Own(own) = self {
            own.settle_unmet();
        }
    }
}

// No deadline of a chain: a member's partial message waits for its next fragment, or for its gate to
// clear it, as zenoh-pico's does. What waits for a JOIN has one.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
impl<const SLOTS: usize, const CAP: usize, S> MemberChains<crate::face_rejoin::PeerRejoin<S::Chain>>
    for crate::face_rejoin::MemberRejoin<SLOTS, CAP, S>
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
{
    // The channel the fragment came on, its sequence number there and its priority, which the walk
    // of the message reads, and what the row's buffers read.
    type Staged<'f> = (
        (bool, u64, crate::qos::Priority),
        crate::face_rejoin::FragmentRead<S::Chain>,
    );

    fn let_go(&mut self, _member: usize, chains: &mut crate::face_rejoin::PeerRejoin<S::Chain>) {
        crate::face_rejoin::MemberRejoin::let_go(self, chains);
    }

    fn sweep_deadlines<F: FnMut(crate::driver_loop::IterationEvent<'_, '_>)>(
        &mut self,
        _now_ms: u64,
        _on_event: &mut F,
    ) {
        #[cfg(wz_keeps_unmet)]
        self.outlive_unmet(_now_ms);
    }

    fn stage<'f>(
        &mut self,
        chains: &mut crate::face_rejoin::PeerRejoin<S::Chain>,
        fragment: MemberFragment<'f>,
    ) -> Self::Staged<'f> {
        let MemberFragment {
            honours_markers,
            missing,
            first_after_gap,
            sn_mask,
            fragment:
                GroupFragment {
                    reliable,
                    sn,
                    more,
                    priority,
                    markers,
                    payload,
                    ..
                },
            ..
        } = fragment;
        let number = sn::from_wire(sn) & sn_mask;
        let read = self.read(
            chains,
            crate::face_rejoin::FaceFragment {
                reliable,
                follows: missing == 0,
                sn: number,
                after: sn::last_before(sn_mask, number, missing),
                more,
                priority,
                markers: honours_markers.then_some(markers),
                first_after_gap,
                payload,
            },
        );
        ((reliable, sn, priority), read)
    }

    fn hand<F: crate::driver_loop::EventSink + ?Sized>(
        &mut self,
        (channel, read): Self::Staged<'_>,
        _now_ms: u64,
        face: crate::driver_loop::ChainFace<'_>,
        sink: &mut F,
    ) {
        use crate::driver_loop::ReassemblyDropReason;
        use crate::face_rejoin::Rejoin;
        let mut dropped_by_decode = None;
        let (source, sender) = (face.source(), face.sender());
        let rejoined = crate::face_rejoin::MemberRejoin::hand(self, read, |chain| {
            dropped_by_decode = crate::driver_loop::walk_rejoined(chain, channel, face, &mut *sink);
        });
        // A first fragment that finds no buffer drops its message, reported as the Router reports
        // a chain refused for want of one; what it cleared is reported before it.
        let (ended, dropped) = match rejoined.rejoin {
            Rejoin::NoBuffer => (rejoined.dropped, Some(ReassemblyDropReason::PoolExhausted)),
            Rejoin::Dropped => (None, rejoined.dropped),
            Rejoin::Staged | Rejoin::Handed => (rejoined.dropped, None),
        };
        if let Some(ended) = ended {
            sink.event(crate::driver_loop::IterationEvent::ReassemblyDropped(ended));
        }
        if let Some(parse_err) = dropped_by_decode {
            sink.event(crate::driver_loop::IterationEvent::Poll(
                &crate::driver_loop::DriverLoopOutcome::ParseError(parse_err),
            ));
        }
        // What a message no buffer was found for answers is not read, so it is lost as one unheard.
        let told = match rejoined.told() {
            Some(told) => Some(told),
            None if crate::session_tables::MAY_TELL_CUT
                && channel.0
                && rejoined.rejoin == Rejoin::NoBuffer =>
            {
                Some(crate::driver_loop::IterationEvent::AnswersMissed(sender))
            }
            None => None,
        };
        if let Some(told) = told {
            // Named first: no record of the message was handed, which names its member.
            if let Some(member) = source {
                sink.event(crate::driver_loop::IterationEvent::MulticastSource(member));
            }
            sink.event(told);
        }
        if let Some(dropped) = dropped {
            sink.event(crate::driver_loop::IterationEvent::ReassemblyDropped(
                dropped,
            ));
        }
    }

    #[cfg(wz_keeps_unmet)]
    fn unmet(&mut self, borrow: bool) -> Option<crate::unmet::Unmet<'_>> {
        if borrow {
            self.borrow_unmet()
        } else {
            crate::face_rejoin::MemberRejoin::unmet(self)
        }
    }

    #[cfg(wz_keeps_unmet)]
    fn settle_unmet(&mut self) {
        crate::face_rejoin::MemberRejoin::settle_unmet(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sn::RxAdmit;

    /// The head of a frame of the DEFAULT conduit numbered `sn` on `reliable`'s channel.
    fn frame_head(reliable: bool, sn: u64) -> crate::peer_row::RxHead {
        crate::peer_row::RxHead {
            priority: crate::qos::Priority::DEFAULT,
            reliable,
            sn,
        }
    }
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    const ZID_A: SessionZid = SessionZid::from_array([0xAA; 16]);
    const ZID_B: SessionZid = SessionZid::from_array([0xBB; 16]);
    const ZID_C: SessionZid = SessionZid::from_array([0xCC; 16]);

    // Distinct peer source addresses (the addr-keyed peer table's primary
    // key); the port distinguishes them on a shared loopback host.
    const SRC_A: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 1);
    const SRC_B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 2);
    const SRC_C: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 3);

    /// The last ask was this session's own ([`MulticastDispatcher::note_answered`]).
    const OWN: Option<fn() -> bool> = None;

    const NO_LINK_DUTY: MulticastLinkDuties = MulticastLinkDuties {
        open: false,
        release: false,
    };
    const OPEN_LINK: MulticastLinkDuties = MulticastLinkDuties {
        open: true,
        release: false,
    };
    const RELEASE_LINK: MulticastLinkDuties = MulticastLinkDuties {
        open: false,
        release: true,
    };

    fn running_dispatcher<const N: usize>(lease_ms: u64) -> MulticastDispatcher<N> {
        running_with::<N>(MulticastConfig::new(lease_ms))
    }

    fn running_with<const N: usize>(config: MulticastConfig) -> MulticastDispatcher<N> {
        running_table::<N, FixedTable>(config, NoKeys)
    }

    /// A running dispatcher of `N` fixed rows that grows past them to the cap `config` states.
    #[cfg(feature = "alloc")]
    fn running_growing<const N: usize>(
        config: MulticastConfig,
    ) -> MulticastDispatcher<N, GrowingTable> {
        running_table::<N, GrowingTable>(config, crate::table_hasher::TableHasher::from_seeds(1, 2))
    }

    fn running_table<const N: usize, Grow: TableGrowth>(
        config: MulticastConfig,
        index_keys: Grow::IndexKeys,
    ) -> MulticastDispatcher<N, Grow> {
        let mut d = MulticastDispatcher::<N, Grow>::new_keyed(config, index_keys);
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Running);
        d
    }

    /// A group's index of its members hashes the addresses they send from under the keys the
    /// session drew for it, a dispatcher's own and one built in its place alike, and under no seed
    /// of the process's: two sessions given one pair of keys hash a member alike. Turned red by an
    /// index made with a hasher of its own (`RowIndex::empty` ignoring its keys), or a place that
    /// builds its table with keys other than those it was made with.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_member_index_hashes_under_the_keys_the_session_drew() {
        use core::hash::BuildHasher;
        let keys = crate::table_hasher::TableHasher::from_seeds(0x5eed_0001, 0x5eed_0002);
        let member = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7)), 7447);
        let one = running_table::<2, GrowingTable>(MulticastConfig::new(5_000), keys.clone());
        let other = running_table::<2, GrowingTable>(MulticastConfig::new(5_000), keys.clone());
        assert_eq!(one.by_src.hasher().hash_one(member), keys.hash_one(member));
        assert_eq!(
            one.by_src.hasher().hash_one(member),
            other.by_src.hasher().hash_one(member)
        );

        let mut slot = MaybeUninit::<TablePlace<2, GrowingTable>>::uninit();
        let place = TablePlace::init_in_keyed(&mut slot, keys.clone());
        // SAFETY: nothing else reaches the place, and the handle is the only one while it is used.
        let mut table = unsafe { place.prepare(MulticastConfig::new(5_000)) };
        // SAFETY: nothing else reaches the table, and nothing is handed out.
        let built = table.exclusive(unsafe { Hold::assume() });
        assert_eq!(
            built.by_src.hasher().hash_one(member),
            keys.hash_one(member)
        );
        // SAFETY: the place was made in `slot` above and is dropped once.
        unsafe { slot.assume_init_drop() };
    }

    /// Whether a member's numbers are read by the session's list follows what the last JOIN of the
    /// member said, and is said beside its tag, which stays the row's: the same list is read, whether the
    /// session names its own keys by it or not, another is not, nor is one that says none in a life met
    /// late where no form of the group vouches for it, and one that was heard say nothing yet is not, the next member of its row among them. The
    /// CONTROL is the group with no list, whose tags carry no mark. Turned red by a row that keeps what its last member said
    /// (`PeerSlot::leave`), or by a member read before it said (`Said::Unheard`).
    #[cfg(all(feature = "group-key-form", feature = "alloc", wz_group_frames))]
    #[test]
    fn a_member_is_read_by_the_list_only_as_its_last_join_says() {
        use crate::shared_key_ids::{GroupForms, GroupList, KeyIds};
        use crate::wire_id::{sender_tag, HOLDS_NO_LIST};
        let ids = KeyIds::new([(1, "lab/listed")]).expect("a valid list");
        let digest = ids.digest().expect("a list that says itself");
        for names in [false, true] {
            let mut d = running_with::<2>(MulticastConfig::new(5_000).scoping_members());
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            let row = d.peer_index_by_src(SRC_A).expect("A's row");
            let marked = |d: &MulticastDispatcher<2>| {
                let sender = d.member_sender(row, true).expect("members kept apart");
                assert_eq!(sender_tag(sender), d.sender_at(row), "the row's own tag");
                sender & HOLDS_NO_LIST != 0
            };
            d.hear_list(SRC_A, Some(digest));
            assert!(!marked(&d), "CONTROL: a group of no list marks nobody");
            let forms = GroupForms {
                names,
                vouched: names,
            };
            d.set_key_list(Some(GroupList::new(ids.clone(), forms)));
            assert!(marked(&d), "it said nothing since the list came");
            for (told, reads) in [
                (Some(digest), true),
                (Some(digest ^ 1), false),
                // Nothing it said since is known to be the first of its life: the form alone vouches.
                (None, names),
                (Some(digest), true),
            ] {
                d.hear_list(SRC_A, told);
                assert_eq!(!marked(&d), reads, "{told:?}");
                let shares = told == Some(digest) || (told.is_none() && names);
                assert_eq!(d.shares_list(row), shares, "{told:?}");
                assert_eq!(d.holds_another_list(row), told == Some(digest ^ 1));
            }
            d.hear_list(SRC_B, Some(digest));
            assert!(!marked(&d), "what a stranger says is no member's");
            assert!(d.close_by_src(SRC_A));
            assert_eq!(
                d.ingest_join(ZID_B, SRC_B, sn0(), 10),
                JoinOutcome::Admitted
            );
            assert_eq!(d.peer_index_by_src(SRC_B), Some(row), "CONTROL: A's row");
            assert!(marked(&d), "B has not said a list");
        }
    }

    /// A member whose first message was lost is read by the session's list again once it ended an answer to
    /// this session's own ask for the keys it numbers, and not by one that says a number of its own. What it
    /// declares is told by its answer to the ask behind that. The CONTROLs are an answer to that one alone,
    /// one something was lost of, one to an ask made before the member was met, and another member's ask,
    /// which is not taken. Turned red by any of them that settles the member (`PeerList::heard_whole`,
    /// `MulticastDispatcher::takes_anothers`, `MulticastDispatcher::note_answered`), or by the tokens asked
    /// for before the keys alone were (`MulticastDispatcher::asks_keys_beside_tokens`).
    #[cfg(wz_hears_lists)]
    #[test]
    fn a_member_doubted_by_a_loss_is_settled_by_an_answer_with_its_keys() {
        use crate::peer_list::Evidence;
        use crate::shared_key_ids::{GroupForms, GroupList, KeyIds};
        use crate::wire_id::HOLDS_NO_LIST;
        let ids = KeyIds::new([(1, "lab/listed")]).expect("a valid list");
        let forms = GroupForms {
            names: false,
            vouched: false,
        };
        let reads_at = |d: &MulticastDispatcher<2>, row| {
            d.member_sender(row, true).expect("members kept apart") & HOLDS_NO_LIST == 0
        };
        let reads = |d: &MulticastDispatcher<2>| reads_at(d, 0);
        let loses = |d: &MulticastDispatcher<2>, src, sn| {
            let heard = d.admit_member_head(src, frame_head(true, sn), 1);
            assert!(matches!(heard.verdict(), Some(RxAdmit::Gap { .. })));
        };
        let doubted = || {
            let mut d = running_with::<2>(MulticastConfig::new(5_000).scoping_members());
            d.set_key_list(Some(GroupList::new(ids.clone(), forms)));
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            d.hear_list(SRC_A, None);
            assert!(reads(&d) && !d.asks_keyexprs(), "CONTROL: nothing lost");
            loses(&d, SRC_A, 1);
            assert!(!reads(&d) && d.asks_keyexprs());
            d
        };
        let d = doubted();
        d.wants_ask();
        assert!(!d.takes_anothers(100_000, true), "it may have begun before");
        d.note_asked(false);
        assert!(
            d.note_answered(0, OWN),
            "CONTROL: what it declares is whole"
        );
        assert!(!reads(&d) && d.asks_keyexprs(), "it was asked for no key");
        assert_eq!(d.asked_keyexprs(), None);

        let d = doubted();
        d.note_asked(false);
        d.note_keyexprs_asked(false);
        assert_eq!(d.asked_keyexprs(), Some(false));
        loses(&d, SRC_A, 3);
        assert!(!d.note_keys_told(0) && !d.note_answered(0, OWN));
        assert!(!reads(&d), "its answer may have begun with a key");
        d.note_asked(false);
        d.note_keyexprs_asked(false);
        assert!(d.note_keys_told(0) && reads(&d) && !d.asks_keyexprs());
        assert!(d.note_answered(0, OWN), "the ask behind it says the rest");

        let d = doubted();
        assert!(!d.asks_keys_beside_tokens(), "nothing it named is owed");
        d.note_dropped(0);
        d.note_unread(0);
        assert!(d.asks_returned() && d.asks_keys_beside_tokens());
        d.note_asked(false);
        d.note_keyexprs_asked(true);
        assert_eq!(d.asked_keyexprs(), Some(true));
        d.note_dropped(0);
        assert!(!d.asks_returned(), "it is asked already");
        assert!(d.note_keys_told(0) && reads(&d));
        assert!(!d.note_keys_told(0), "once");
        assert!(d.note_answered(0, OWN));

        // One met late that nothing was lost of is asked for its keys alone first.
        let mut d = running_with::<2>(MulticastConfig::new(5_000).scoping_members());
        d.set_key_list(Some(GroupList::new(ids.clone(), forms)));
        let late = JoinBaseline {
            next_sn_reliable: 40,
            ..sn0()
        };
        assert_eq!(d.ingest_join(ZID_A, SRC_A, late, 0), JoinOutcome::Admitted);
        d.hear_list(SRC_A, None);
        d.note_dropped(0);
        assert!(d.asks_keyexprs() && !d.asks_keys_beside_tokens());
        d.note_asked(false);
        d.note_keyexprs_asked(false);
        assert!(d.asks_keys_beside_tokens(), "it is yet to answer");
        assert!(d.note_keys_told(0));
        assert!(!d.asks_keyexprs() && !d.asks_keys_beside_tokens());

        for beside in [false, true] {
            let d = doubted();
            d.note_asked(false);
            d.note_keyexprs_asked(beside);
            assert!(d.note_answered(0, OWN));
            assert!(!reads(&d), "the ask behind it names no key");
        }

        let mut d = doubted();
        d.note_asked(false);
        d.note_keyexprs_asked(true);
        let met = d.ingest_join(ZID_B, SRC_B, sn0(), 0);
        assert_eq!(met, JoinOutcome::Admitted);
        d.hear_list(SRC_B, None);
        loses(&d, SRC_B, 1);
        assert!(
            !d.note_keys_told(1) && !reads_at(&d, 1),
            "met since the ask"
        );
        assert!(d.note_keys_told(0) && reads(&d), "CONTROL");

        let d = doubted();
        d.note_asked(false);
        d.note_keyexprs_asked(false);
        let row = d.peers.get(0).expect("its row");
        row.list().hears(Evidence::Declared);
        assert!(d.note_answered(0, OWN), "it says what it declares");
        assert!(!reads(&d) && !d.asks_keyexprs(), "for its life");
    }

    /// A member the deployment states to hold the session's list is held to and read by it from its first
    /// JOIN on, whether or not the session names the group's keys by it, and again in a row it takes
    /// later; one of a list of its own is neither. The CONTROL is the member beside it, of which
    /// nothing is stated. Turned red by a statement taken from another member's zid, or kept for the
    /// next member of a row.
    #[cfg(all(feature = "group-key-form", feature = "alloc", wz_group_frames))]
    #[test]
    fn a_member_stated_to_hold_the_list_is_met_as_one_that_does() {
        use crate::shared_key_ids::{GroupForms, GroupList, KeyIds, ListHolders};
        let ids = KeyIds::new([(1, "lab/listed")]).expect("a valid list");
        let holders = ListHolders::new(alloc::vec![u128::from_le_bytes(ZID_A.to_padded())])
            .expect("the heap has room");
        for names in [false, true] {
            let mut d = running_with::<2>(MulticastConfig::new(5_000).scoping_members());
            let forms = GroupForms {
                names,
                vouched: false,
            };
            d.set_key_list(Some(
                GroupList::new(ids.clone(), forms).held_by(holders.clone()),
            ));
            for (zid, src, stated) in [(ZID_A, SRC_A, true), (ZID_B, SRC_B, false)] {
                assert_eq!(d.ingest_join(zid, src, sn0(), 0), JoinOutcome::Admitted);
                let row = d.peer_index_by_src(src).expect("its row");
                assert_eq!(
                    d.hear_list(src, None),
                    names && !stated,
                    "in full from here on"
                );
                assert_eq!(d.shares_list(row), stated);
                assert!(d.hear_list(src, Some(7)) == names && d.holds_another_list(row));
                assert!(!d.shares_list(row), "it says another");
            }
            assert!(d.close_by_src(SRC_A));
            let next = SessionZid::from_array([0xCC; 16]);
            assert_eq!(d.ingest_join(next, SRC_A, sn0(), 9), JoinOutcome::Admitted);
            assert_eq!(d.hear_list(SRC_A, None), names, "the row is another's now");
        }
    }

    /// What the members are yet to be told is taken as one set, and not within the spread behind the
    /// JOIN that answered one; what one asked for itself is out of its own share alone, and the row of
    /// one that left owes its next member nothing. While a JOIN is owed it is taken and owed on. Its
    /// place beside the list a member said leaves that as it was. Turned red by a take that waits for
    /// nothing, that forgets the members a JOIN is owed (`MulticastDispatcher::take_owed_kinds`), or by
    /// a row that keeps what its last member was owed (`PeerSlot::leave`).
    #[cfg(feature = "interest-answer")]
    #[test]
    fn what_the_members_are_yet_to_be_told_is_taken_at_once() {
        use crate::interest_build::InterestKinds;
        let (subscribers, queryables, tokens) = (
            InterestKinds::SUBSCRIBERS.bits(),
            InterestKinds::QUERYABLES.bits(),
            InterestKinds::TOKENS.bits(),
        );
        let mut d = running_with::<2>(MulticastConfig::new(5_000));
        assert_eq!(d.take_owed_kinds(0), Some(0), "nobody is met");
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        let row = |d: &MulticastDispatcher<2>, src| d.row_of(src).expect("a member's row");
        let (a, b) = (row(&d, SRC_A), row(&d, SRC_B));
        d.owe_kinds(a, subscribers | queryables | tokens);
        d.owe_kinds(b, subscribers | queryables);
        d.owe_kinds(2, tokens);
        d.owe_kinds_no_more(a, queryables | tokens);
        #[cfg(feature = "group-key-form")]
        assert!(
            !d.shares_list(a) && !d.holds_another_list(a),
            "no list was said"
        );
        assert!(d.join_due_ms() != u64::MAX, "CONTROL: a JOIN is owed");
        for _ in 0..2 {
            let owed = d.take_owed_kinds(JOIN_AGAIN_MS);
            assert_eq!(owed, Some(subscribers | queryables), "owed on");
        }
        d.note_joined(100, true);
        let from_ms = 100 + JOIN_AGAIN_MS;
        assert_eq!(d.take_owed_kinds(from_ms - 1), None, "one may ask yet");
        assert_eq!(d.owed_kinds(), subscribers | queryables, "left owed");
        d.owe_kinds_no_more(b, queryables);
        assert_eq!(d.take_owed_kinds(from_ms), Some(subscribers));
        assert_eq!(d.take_owed_kinds(from_ms), Some(0), "told");
        d.owe_kinds(a, tokens);
        assert!(d.close_by_src(SRC_A));
        let met = d.ingest_join(ZID_C, SRC_C, sn0(), from_ms);
        assert_eq!(met, JoinOutcome::Admitted);
        assert_eq!(row(&d, SRC_C), a, "CONTROL: A's row");
        let past_ms = from_ms + JOIN_AGAIN_MS;
        assert_eq!(d.take_owed_kinds(past_ms), Some(0), "A is gone");
    }

    /// A row the index names for an address is read as the member's only where the row holds
    /// that address: a datagram from an address the index names another member's row for is read
    /// from no member, and the member in that row keeps its gate. The CONTROL is that member's own
    /// frame, read on its row. Turned red by a lookup that takes the index's row unchecked
    /// (`MulticastDispatcher::find_by_src`), under which the datagram moved A's gate.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_index_that_names_another_members_row_reads_the_datagram_from_no_member() {
        use crate::table_growth::RowIndex;
        let mut d = running_growing::<2>(MulticastConfig::new(5_000));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let a_row = d.peer_index_by_src(SRC_A).expect("A's row");
        d.by_src.admitted(SRC_C, a_row);
        assert!(
            matches!(
                d.admit_member_head(SRC_C, frame_head(true, 40), 10),
                HeadIngest::UnknownPeer
            ),
            "C's datagram is read from no member"
        );
        assert!(
            matches!(
                d.admit_member_head(SRC_A, frame_head(true, 0), 20),
                HeadIngest::Judged {
                    peer_idx,
                    verdict: RxAdmit::Accept,
                    ..
                } if peer_idx == a_row
            ),
            "CONTROL: A's frame, on A's row, its gate where A left it"
        );
    }

    /// A fresh announcer's JOIN baseline (`next_sn` 0 on both channels at
    /// the wz unicast-default 28-bit resolution) — the membership tests
    /// only need SOME valid baseline. The advertised lease equals the
    /// fixture config cap (5_000), so `min()` leaves the pre-R311ks sweep
    /// arithmetic untouched for these tests.
    fn sn0() -> JoinBaseline {
        JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        }
    }

    /// A JOIN of agreed terms from `src` announcing `zid` and stating `baseline`, of zenoh's rule
    /// where `zenoh`, heard at `now_ms`, with no extension.
    fn heard(
        zid: SessionZid,
        src: SocketAddr,
        baseline: JoinBaseline,
        zenoh: bool,
        now_ms: u64,
    ) -> HeardJoin {
        HeardJoin {
            zid,
            src,
            terms: JoinTerms::Agreed {
                baseline,
                qos_next_sns: None,
            },
            judges_rejoin: zenoh,
            begins: false,
            #[cfg(feature = "reassembly")]
            patch: crate::extpatch::NO_PATCH,
            now_ms,
        }
    }

    /// A JOIN of zenoh-pico's rule from `src` announcing `zid` and the PATCH level `patch`.
    #[cfg(feature = "reassembly")]
    fn announce<const N: usize>(
        d: &mut MulticastDispatcher<N>,
        zid: SessionZid,
        src: SocketAddr,
        patch: u8,
    ) -> JoinOutcome {
        let join = HeardJoin {
            patch,
            ..heard(zid, src, sn0(), false, 0)
        };
        d.meet_join(join, |_, _| {}).outcome
    }

    /// Another node's JOIN from a member's address lets the member go as replaced, its row handed
    /// over first, and admits the new node there, whichever rule judges it, and one of terms the
    /// node does not share, which the rule keeps a member by, lets it go and admits none; a JOIN
    /// from an address no member holds is an admission and no incompatible JOIN, and the member's
    /// own refreshes it. Turned red by another zid's JOIN read as the member's rejoin, or by a
    /// replaced member whose row is not handed over.
    #[test]
    fn another_nodes_join_at_a_members_address_replaces_it() {
        for zenohs in [false, true] {
            // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
            if zenohs && !ZENOH_JOIN_RULE_BUILT {
                continue;
            }
            let mut d = running_dispatcher::<4>(5_000);
            let first = d.meet_join(heard(ZID_A, SRC_A, sn0(), zenohs, 0), |_, _| {});
            assert_eq!(first.outcome, JoinOutcome::Admitted);
            let own = d.meet_join(heard(ZID_A, SRC_A, sn0(), zenohs, 0), |_, _| {
                panic!("CONTROL: the member's own JOIN lets none go")
            });
            assert_eq!(own.outcome, JoinOutcome::Refreshed);
            let row = d.peer_index_by_src(SRC_A);
            let mut evicted = None;
            let met = d.meet_join(heard(ZID_B, SRC_A, sn0(), zenohs, 1), |idx, _| {
                evicted = Some(idx);
            });
            assert_eq!(evicted, row, "the replaced member's row is handed over");
            assert_eq!(
                met.left.map(|lost| lost.reason),
                Some(MulticastPeerLostReason::Replaced)
            );
            assert_eq!(met.outcome, JoinOutcome::Admitted);
            assert_eq!(d.peer_zid_by_src(SRC_A), Some(ZID_B.as_slice()));
            let other = d.meet_join(heard(ZID_C, SRC_B, sn0(), zenohs, 2), |_, _| {});
            assert_eq!(other.outcome, JoinOutcome::Admitted);
            assert_eq!(d.incompatible_joins(), 0);
            assert_eq!(d.active_peers(), 2);
        }

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let unshared = HeardJoin {
            terms: JoinTerms::Refused { lets_go: false },
            ..heard(ZID_B, SRC_A, sn0(), false, 1)
        };
        let met = d.meet_join(unshared, |_, _| {});
        assert_eq!(
            met.left.map(|lost| lost.reason),
            Some(MulticastPeerLostReason::Replaced)
        );
        assert_eq!(met.outcome, JoinOutcome::Refused(JoinRefuse::Unshared));
        assert_eq!(d.active_peers(), 0);
    }

    /// A JOIN of terms the node does not share is counted, admits nothing, and lets the member at
    /// its address go only where the caller's rule says so, its row handed over first; from an
    /// address no member holds it lets nothing go. Turned red by a refused JOIN that admits or
    /// refreshes, one not counted, or one that lets go a member the rule keeps.
    #[test]
    fn a_join_of_unshared_terms_lets_its_member_go_only_where_the_rule_says() {
        let refused = |lets_go: bool, src: SocketAddr, now_ms: u64| HeardJoin {
            terms: JoinTerms::Refused { lets_go },
            ..heard(ZID_A, src, sn0(), false, now_ms)
        };
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let row = d.peer_index_by_src(SRC_A);
        let kept = d.meet_join(refused(false, SRC_A, 1), |_, _| {
            panic!("the rule keeps the member")
        });
        assert_eq!(
            kept,
            JoinMet {
                left: None,
                outcome: JoinOutcome::Refused(JoinRefuse::Unshared)
            }
        );
        assert_eq!(d.active_peers(), 1);
        let mut evicted = None;
        let gone = d.meet_join(refused(true, SRC_A, 2), |idx, _| evicted = Some(idx));
        assert_eq!(evicted, row);
        assert_eq!(
            gone.left.map(|lost| lost.reason),
            Some(MulticastPeerLostReason::CapabilitiesChanged)
        );
        assert_eq!(gone.outcome, JoinOutcome::Refused(JoinRefuse::TermsChanged));
        assert_eq!(d.active_peers(), 0);
        let none = d.meet_join(refused(true, SRC_B, 3), |_, _| {
            panic!("no member stands at the address")
        });
        assert_eq!(none.left, None);
        assert_eq!(d.active_peers(), 0);
        assert_eq!(d.incompatible_joins(), 3);
    }

    /// What the session is handed when the member at `src` sends `messages` in one admitted frame,
    /// lent as the group's receive lends them (`multicast_rx::lend_member_records`, through the
    /// member's scope, declarations, aliases and namespace and the host's gate): each record's
    /// kind, and the key it reaches the session under (`id:suffix` for one that names an id).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            feature = "routing-namespace",
            feature = "multicast-ingress-gate",
            feature = "multicast-declarations"
        )
    ))]
    fn lent_from<const N: usize>(
        d: &mut MulticastDispatcher<N>,
        src: SocketAddr,
        messages: &[crate::network_message::NetworkMessage],
    ) -> std::vec::Vec<(
        crate::driver_loop::RecordKind,
        Option<alloc::string::String>,
    )> {
        use crate::driver_loop::IterationEvent;
        use crate::judged::{JudgedFacts, JudgedKey};
        let batch = crate::driver_loop::test_batch(messages);
        let mut lent = std::vec::Vec::new();
        let peer_idx = d.peer_index_by_src(src);
        crate::multicast_rx::lend_member_records(
            &mut TableRef::of(d),
            peer_idx,
            &batch,
            (true, 0, crate::qos::Priority::DEFAULT),
            false,
            crate::group_hold::Held::of(&mut |event: IterationEvent<'_, '_>| {
                let IterationEvent::InPlace(record) = event else {
                    return;
                };
                let facts = JudgedFacts::of_record(&record);
                #[cfg(feature = "multicast-declarations")]
                let facts = match record.literal_key() {
                    Some(literal) => facts.with_literal_key(literal),
                    None => facts,
                };
                let key = match facts.key() {
                    Some(JudgedKey::Wire { id: 0, suffix, .. }) => suffix.map(Into::into),
                    Some(JudgedKey::Wire { id, suffix, .. }) => {
                        Some(alloc::format!("{id}:{}", suffix.unwrap_or_default()))
                    }
                    #[cfg(feature = "codec-declare")]
                    Some(JudgedKey::Retracted { id, suffix, .. }) => {
                        Some(alloc::format!("{id}:{suffix}"))
                    }
                    None => None,
                };
                lent.push((record.kind(), key));
            }),
            &(),
        )
        .expect("the batch walks");
        lent
    }

    /// R2859 — the member view is the peer TABLE: who holds a slot, under the
    /// zid and role its latest JOIN announced, keyed by the address its
    /// datagrams come from.
    ///
    /// In the middle step a JOIN from a known address under a NEW zid takes the
    /// address: the view names the second member, with its role, and the first
    /// no more. The last step is the lease sweep, after which the member is gone.
    #[test]
    fn members_report_the_table_through_a_zid_change_and_a_lease_evict() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.members().count(), 0, "an empty table has no member");

        assert_eq!(
            d.ingest_join([0xA1].into(), SRC_A, sn0_whatami(WhatAmI::Client), 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.ingest_join([0xB2, 0xB3].into(), SRC_B, sn0_whatami(WhatAmI::Router), 0),
            JoinOutcome::Admitted
        );
        // Compared as iterators, with no collection: the view is allocation-free
        // and this test runs on the no-alloc build too.
        assert!(d.members().eq([
            PeerFacts {
                zid: SessionZid::from_array([0xA1]),
                addr: SRC_A,
                whatami: WhatAmI::Client,
            },
            PeerFacts {
                zid: SessionZid::from_array([0xB2, 0xB3]),
                addr: SRC_B,
                whatami: WhatAmI::Router,
            },
        ]));

        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!(
            d.ingest_join([0xC4].into(), SRC_A, sn0_whatami(WhatAmI::Peer), 1_000),
            JoinOutcome::Admitted,
            "a new zid at a known address is another member"
        );
        assert!(d.members().filter(|m| m.addr == SRC_A).eq([PeerFacts {
            zid: SessionZid::from_array([0xC4]),
            addr: SRC_A,
            whatami: WhatAmI::Peer,
        }]));

        // B was last heard at 0, A at 1_000; a sweep past B's lease only.
        assert_eq!(d.sweep(5_500), 1);
        assert!(d
            .members()
            .map(|m| m.zid)
            .eq([SessionZid::from_array([0xC4])]));
    }

    /// A walk of the rows by index (`member_zid_at`) reads the zids of the members the table lists,
    /// in their order: none of an empty table, each JOIN's once admitted, the new zid of a known
    /// address once it took the slot, and past a row a member left; it ends past the last row.
    /// Turned red by a zid read for a row `members` passes over, one other than its member's
    /// (`PeerSlot::member_zid`), or a walk that ends at a free row or reads another row.
    #[test]
    fn member_zids_name_the_members_in_their_order() {
        let mut d = running_dispatcher::<4>(5_000);
        let by_row = |d: &MulticastDispatcher<4>| {
            let mut ids = std::vec::Vec::new();
            let mut row = 0;
            while let Some(id) = d.member_zid_at(row) {
                ids.extend(id.copied());
                row += 1;
            }
            (ids, row)
        };
        let same = |d: &MulticastDispatcher<4>| {
            by_row(d)
                .0
                .iter()
                .copied()
                .eq(d.members().map(|member| member.zid))
        };
        assert!(by_row(&d).0.is_empty(), "an empty table lists none");
        let (a, b, c): (SessionZid, SessionZid, SessionZid) =
            ([0xA1].into(), [0xB2, 0xB3].into(), [0xC4].into());
        let _ = d.ingest_join(a, SRC_A, sn0_whatami(WhatAmI::Client), 0);
        let _ = d.ingest_join(b, SRC_B, sn0_whatami(WhatAmI::Router), 0);
        assert_eq!(by_row(&d).0, [a, b], "each JOIN's");
        assert!(same(&d));
        let _ = d.sweep(0);
        let _ = d.ingest_join(c, SRC_A, sn0_whatami(WhatAmI::Peer), 1_000);
        assert_eq!(
            by_row(&d).0,
            [b, c],
            "the new zid at A, past the row that remembers the one it replaced"
        );
        assert!(same(&d), "CONTROL: the members' own");
        // B was last heard at 0, A at 1_000: B's row is freed and the walk reads past it.
        assert_eq!(d.sweep(5_500), 1);
        let (ids, rows) = by_row(&d);
        assert_eq!(ids, [c], "the member left, past B's free row");
        assert!(rows >= 2, "the walk reached past the freed row: {rows}");
        assert!(same(&d));
    }

    /// The session lifecycle walks Idle -> LinkOpening -> Running ->
    /// Stopped (§3.1; no Closing state, §3.3).
    #[test]
    fn session_lifecycle_idle_to_running_to_stopped() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(d.session_state(), SessionFsmMulticastState::Idle);
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.session_state(), SessionFsmMulticastState::LinkOpening);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Running);
        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Stopped);
    }

    /// Each session duty is performed by the call whose event ran it, and only
    /// by that call: `create` asks the host to open the link and nothing else,
    /// `link.ready` asks nothing of the link and starts admitting, the release
    /// asks the host to close the link and stops admitting, and a lifecycle
    /// event the machine has no transition for runs no duty at all.
    #[test]
    fn link_duties_follow_the_session_machine() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(!d.is_running(), "an Idle session admits nothing");
        assert_eq!(
            d.stop(),
            NO_LINK_DUTY,
            "Idle has no multicast.stop transition, so nothing is released"
        );

        let created = d.create();
        assert!(created.open(), "LinkOpening entry asks for the link");
        assert!(!created.release());
        assert!(!d.is_running(), "a link being opened admits nothing yet");
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::SessionNotRunning
        );
        assert_eq!(d.create(), NO_LINK_DUTY, "a second create opens nothing");

        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert!(d.is_running(), "enter_running starts the admissions");
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        let released = d.notify_link_lost();
        assert!(
            released.release(),
            "Stopped entry asks for the link's close"
        );
        assert!(!released.open());
        assert!(!d.is_running(), "a released session admits nothing");
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 0),
            JoinOutcome::SessionNotRunning
        );
        assert_eq!(d.sweep(u64::MAX), 0, "and sweeps nothing");
        assert_eq!(
            d.notify_link_lost(),
            NO_LINK_DUTY,
            "Stopped is final: a second loss releases nothing twice"
        );
    }

    /// A told column that keeps its row while its mark is set.
    struct HeldMark(core::cell::Cell<bool>);

    impl MemberTold for HeldMark {
        const EMPTY: Self = Self(core::cell::Cell::new(false));

        fn holds(&self) -> bool {
            self.0.get()
        }
    }

    /// A row whose told column is a [`HeldMark`].
    type MarkedRow = crate::member_row::RowWithChains<core::cell::Cell<u64>, (), HeldMark>;

    /// A row whose member went is given to no new member while its told column keeps it, and to
    /// the next one once it lets it go; a table whose every row stands or is kept refuses the
    /// JOIN. Turned red by a free row read off the member alone (`PeerSlot::is_free`).
    #[test]
    fn a_row_its_told_column_keeps_is_given_to_no_new_member() {
        let mut d =
            MulticastDispatcher::<2, FixedTable, MarkedRow>::new(MulticastConfig::new(5_000));
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.row_of(SRC_A), Some(0));
        d.told_at(0).expect("the first row").0.set(true);
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!(d.sweep(5_500), 1, "the member's lease ran out");
        assert!(d.member_at(0).is_none(), "no member stands in the row");

        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 5_500),
            JoinOutcome::Admitted
        );
        assert_eq!(d.row_of(SRC_B), Some(1), "past the row kept");
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 5_500),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );

        d.told_at(0).expect("the first row").0.set(false);
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 5_500),
            JoinOutcome::Admitted
        );
        assert_eq!(d.row_of(SRC_C), Some(0), "the row let go of is taken");
        let member = d.member_at(0).expect("the third stands");
        assert_eq!((member.zid, member.addr), (ZID_C, SRC_C));
        assert!(d.member_at(2).is_none(), "past the last row");
        assert!(d.told_at(2).is_none(), "past the last row");
    }

    /// A session's release keeps the rows grown past the fixed ones while a told column keeps one
    /// of them, so the change it keeps is told by its row. Turned red by a release that sheds the
    /// grown rows whatever their told columns hold (`MulticastDispatcher::session_duties`).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_release_keeps_the_grown_rows_while_a_told_column_keeps_one() {
        let mut d = MulticastDispatcher::<1, GrowingTable, MarkedRow>::new_keyed(
            MulticastConfig::new(5_000).with_max_sessions(Some(4)),
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        );
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.rows(), 2, "CONTROL: the second member's row is grown");
        d.told_at(1).expect("the grown row").0.set(true);
        assert!(d.stop().release());
        assert_eq!(d.rows(), 2, "the grown row is kept");
        assert!(d.member_at(1).is_none(), "and no member stands in it");
    }

    /// A row grown past the most the table grew to is asked of the host's room first: a fixed row
    /// asks nothing, a host with no room has the JOIN refused with no row grown, and a row grown
    /// again after the grown ones were let go of asks nothing, the host's room for it kept. Turned
    /// red by a growth that asks no room (`MulticastDispatcher::free_row`), one that asks it for a
    /// fixed row, or one that asks it again for a row it had room for.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_row_grown_past_the_most_the_table_grew_to_asks_the_host_for_room() {
        let config = MulticastConfig::new(5_000).with_max_sessions(Some(4));
        let mut d = MulticastDispatcher::<1, GrowingTable, MarkedRow>::new_keyed(
            config,
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        );
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        let asked = core::cell::Cell::new(0);
        let room = |granted: bool| {
            let asked = &asked;
            move || {
                asked.set(asked.get() + 1);
                granted
            }
        };
        let join = |d: &mut MulticastDispatcher<1, GrowingTable, MarkedRow>, zid, src, granted| {
            d.meet_join_seated(heard(zid, src, sn0(), false, 0), |_, _| {}, room(granted))
                .outcome
        };
        assert_eq!(join(&mut d, ZID_A, SRC_A, true), JoinOutcome::Admitted);
        assert_eq!(asked.get(), 0, "the fixed row asks no room");
        assert_eq!(
            join(&mut d, ZID_B, SRC_B, false),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!((asked.get(), d.rows()), (1, 1), "no room, no row");
        assert_eq!(join(&mut d, ZID_B, SRC_B, true), JoinOutcome::Admitted);
        assert_eq!((asked.get(), d.rows()), (2, 2), "the grown row had room");

        assert!(d.stop().release());
        assert_eq!(d.rows(), 1, "CONTROL: the grown row was let go of");
        d.renew(config);
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert_eq!(join(&mut d, ZID_A, SRC_A, true), JoinOutcome::Admitted);
        assert_eq!(join(&mut d, ZID_B, SRC_B, false), JoinOutcome::Admitted);
        assert_eq!(
            (asked.get(), d.rows()),
            (2, 2),
            "a row grown again asks nothing: its room was kept"
        );
    }

    /// A member's departure held untold keeps its row, so the next member's JOIN grows a row past
    /// it, the host's queue of the changes held untold taking room for that row first; every
    /// change is then told in the order it was held, from the cells the queue's seats name. The
    /// queue's own seats are the one fixed row's two. Turned red by a JOIN refused for the row the
    /// departure keeps, by a queue left too short for the grown row's arrival (a fault of the full
    /// queue), or by a change told out of the order held.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[test]
    fn a_join_past_a_departure_untold_grows_a_row_and_the_queue_beside_it() {
        use crate::face_plane::{FacePlane, MemberChanges, Seat, SeatCells, UntoldChange};
        use crate::plane_lock::StdLocks;
        type ToldRow = crate::member_row::RowWithChains<core::cell::Cell<u64>, (), MemberChanges>;
        let mut seats = [MaybeUninit::<Seat>::uninit(); crate::face_plane::SEATS_PER_CELL];
        // SAFETY: the box's place is valid for writes of the plane, which stays there; the seats
        // are reached through the plane alone and outlive it.
        let plane = crate::plane_lock::boxed_at(|at| unsafe {
            FacePlane::<StdLocks>::init_at(
                at,
                &crate::limits::SessionLimits::BUILD,
                SeatCells::lent(core::ptr::NonNull::from(&mut seats[..])),
            )
        });
        let mut d = MulticastDispatcher::<1, GrowingTable, ToldRow>::new_keyed(
            MulticastConfig::new(5_000).with_max_sessions(Some(4)),
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        );
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        let seat = |row: usize| Seat::new(u32::try_from(row).unwrap());
        let facts = |zid, addr| PeerFacts {
            zid,
            addr,
            whatami: WhatAmI::Peer,
        };

        let met = d.meet_join_seated(
            heard(ZID_A, SRC_A, sn0(), false, 0),
            |_, _| {},
            || plane.room_for(1),
        );
        assert_eq!(met.outcome, JoinOutcome::Admitted);
        let row_a = d.row_of(SRC_A).expect("the first member's row");
        d.told_at(row_a)
            .unwrap()
            .came(facts(ZID_A, SRC_A), &*plane, seat(row_a));
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!(d.sweep(5_500), 1, "the first member's lease ran out");
        d.told_at(row_a).unwrap().went(&*plane, seat(row_a));

        let met = d.meet_join_seated(
            heard(ZID_B, SRC_B, sn0(), false, 5_500),
            |_, _| {},
            || plane.room_for(1),
        );
        assert_eq!(
            met.outcome,
            JoinOutcome::Admitted,
            "a row grown past the kept one"
        );
        let row_b = d.row_of(SRC_B).expect("the second member's row");
        assert_eq!((row_a, row_b), (0, 1));
        d.told_at(row_b)
            .unwrap()
            .came(facts(ZID_B, SRC_B), &*plane, seat(row_b));

        let mut told = alloc::vec::Vec::new();
        while let Some(at) = plane.next_seat() {
            let row = usize::try_from(at.number()).unwrap();
            let (change, member) = d.told_at(row).unwrap().take_first().unwrap();
            told.push((matches!(change, UntoldChange::Came(_)), member.zid));
        }
        assert_eq!(told, [(true, ZID_A), (false, ZID_A), (true, ZID_B)]);
        drop(plane);
    }

    /// A link loss during LinkOpening goes straight to Stopped (§3.1), and
    /// the link the open was asked for is released.
    #[test]
    fn link_lost_during_opening_goes_stopped() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_lost(), RELEASE_LINK);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Stopped);
    }

    /// A link loss while Running goes to Stopped (§3.1).
    #[test]
    fn link_lost_while_running_goes_stopped() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.notify_link_lost(), RELEASE_LINK);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Stopped);
    }

    /// Stopping a running session clears the peer table (§3.1
    /// release_multicast_link "clear the peer table").
    #[test]
    fn stop_clears_peer_table() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        d.ingest_join(ZID_B, SRC_B, sn0(), 0);
        assert_eq!(d.active_peers(), 2);
        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Stopped);
        assert_eq!(d.active_peers(), 0);
    }

    /// A link loss while Running clears the peer table too (the peers
    /// belonged to the now-dead session, §3.1).
    #[test]
    fn link_lost_clears_peer_table() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.notify_link_lost(), RELEASE_LINK);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Stopped);
        assert_eq!(d.active_peers(), 0);
    }

    /// The member count a group's step reads with no walk follows every way a member comes and
    /// goes: a Join admits one, a refresh adds none, a Close and a lease's end each take one, a
    /// freed row is taken again, and a stop takes all; each reading is the rows a walk finds.
    /// Turned red by a departure that leaves the count (`drop_by_src_evicting`, `sweep_with`), an
    /// admission that does not raise it (`meet_join`) or a stop that does not clear it.
    #[test]
    fn the_member_count_follows_every_admission_and_departure() {
        let walked = |d: &MulticastDispatcher<4>| d.members().count();
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        d.ingest_join(ZID_B, SRC_B, sn0(), 0);
        d.ingest_join(ZID_C, SRC_C, sn0(), 0);
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!((d.active_peers(), walked(&d)), (3, 3));
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 1_000),
            JoinOutcome::Refreshed
        );
        assert_eq!(d.active_peers(), 3, "a refresh is no new member");

        assert!(d.close_by_src(SRC_B));
        assert_eq!((d.active_peers(), walked(&d)), (2, 2), "a Close");
        // `c` was last heard at 0 and `a` at 1_000: the sweep is past `c`'s lease only.
        assert_eq!(d.sweep(5_500), 1);
        assert_eq!((d.active_peers(), walked(&d)), (1, 1), "a lease's end");

        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 5_500),
            JoinOutcome::Admitted
        );
        assert_eq!((d.active_peers(), walked(&d)), (2, 2), "a freed row taken");

        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!((d.active_peers(), walked(&d)), (0, 0), "a stop");
    }

    /// A validated first Join admits the peer to Active (§3.2). The peer is
    /// queryable by both its zid (protocol identity) and its src (addr key).
    #[test]
    fn join_admits_peer_to_active() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_state(&ZID_A), Some(MulticastPeerState::Active));
        assert_eq!(d.peer_state_by_src(SRC_A), Some(MulticastPeerState::Active));
        assert_eq!(d.peer_state(&ZID_B), None);
        assert_eq!(d.peer_state_by_src(SRC_B), None);
    }

    /// A member is found by its zid as a zid, with the trailing zeros it was announced with and
    /// without them, and bytes that are no zid find none. Turned red by a held zid compared with
    /// the asked bytes as they are written.
    #[test]
    fn a_member_is_found_by_every_spelling_of_its_zid() {
        let mut d = running_dispatcher::<4>(5_000);
        let zid = SessionZid::from_array([0x61, 0x62, 0]);
        assert_eq!(d.ingest_join(zid, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        for asked in [&[0x61, 0x62][..], &[0x61, 0x62, 0], &[0x61, 0x62, 0, 0]] {
            assert_eq!(d.peer_state(asked), Some(MulticastPeerState::Active));
        }
        for asked in [&[][..], &[0], &[0x61], &[0x61, 0x62, 0x63]] {
            assert_eq!(d.peer_state(asked), None);
        }
    }

    /// R311y107 §5.21 routing-namespace — the per-PEER ingress proof: the
    /// stateful blocked-id correlation is isolated per sender, so one peer's
    /// out-of-namespace declare cannot eat another peer's same-id undeclare.
    /// This is WHY the decorator is per peer (in the `PeerSlot`), not one per
    /// session: wz applies the strip on RAW per-sender wire ids with no router
    /// to de-collide them, so a single per-session ingress would mis-correlate
    /// (the faithfulness gap the design panel surfaced — zenoh's per-session
    /// `ENamespace` is safe only because its router de-aliases peer ids first).
    /// Concrete: peer A multicasts an out-of-namespace `DeclareSubscriber id=3`
    /// (dropped + blocked in A's ingress); peer B multicasts an
    /// `UndeclareSubscriber id=3` (B's own id-space, no namespace) — per-peer
    /// state keeps B's undeclare; a single per-session ingress would consume A's
    /// block and wrongly drop it.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn namespace_ingress_is_per_peer() {
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);

        // Peer A's out-of-namespace DeclareSubscriber id=3 -> dropped + blocked
        // in A's per-peer ingress.
        assert!(
            lent_from(&mut d, SRC_A, &[ns_decl_sub("other/x", 3)]).is_empty(),
            "A's out-of-namespace declare is dropped"
        );

        // Peer B's UndeclareSubscriber id=3 -> KEPT (B's per-peer ingress has no
        // block for id 3). A single per-session ingress would wrongly drop it.
        assert_eq!(
            lent_from(&mut d, SRC_B, &[ns_undecl_sub(3)]).len(),
            1,
            "B's undeclare survives — per-peer ingress isolation"
        );
    }

    /// R311y107 §5.21 routing-namespace — the member's ingress is a pass-through when no
    /// namespace is installed (the off path): even an out-of-namespace keyexpr survives
    /// unstripped.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-push",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn namespace_ingress_noop_when_unset() {
        use crate::network_message::NetworkMessage;
        use alloc::boxed::Box;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let push = NetworkMessage::Push(Box::new(
            crate::push_build::build_push_literal("other/x", b"v").unwrap(),
        ));
        assert_eq!(
            lent_from(&mut d, SRC_A, &[push]),
            [(crate::driver_loop::RecordKind::Push, Some("other/x".into()))],
            "no namespace installed -> no strip, no drop"
        );
    }

    /// An installed ingress gate hands none of the records it refuses and keeps the rest in
    /// order; with no gate, or once it is removed, every record is handed.
    #[cfg(all(
        feature = "multicast-ingress-gate",
        feature = "codec-push",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn ingress_gate_drops_the_refused_messages_and_keeps_the_rest_in_order() {
        use crate::network_message::NetworkMessage;
        use alloc::boxed::Box;

        let push = |key: &str| {
            NetworkMessage::Push(Box::new(
                crate::push_build::build_push_literal(key, b"v").unwrap(),
            ))
        };
        let keys = |d: &mut MulticastDispatcher<4>,
                    sent: &[&str]|
         -> std::vec::Vec<alloc::string::String> {
            let messages: std::vec::Vec<NetworkMessage> = sent.iter().copied().map(push).collect();
            lent_from(d, SRC_A, &messages)
                .into_iter()
                .filter_map(|(_, key)| key)
                .collect()
        };

        let mut d = running_dispatcher::<4>(5_000);

        // No gate installed: nothing is dropped.
        assert_eq!(
            keys(&mut d, &["a/1", "secret/2", "a/3"]),
            ["a/1", "secret/2", "a/3"]
        );

        // A gate that refuses `secret/**` removes that one and keeps the order of the others.
        d.set_ingress_gate(Some(Box::new(|facts: &crate::judged::JudgedFacts<'_>| {
            !matches!(
                facts.key(),
                Some(crate::judged::JudgedKey::Wire { suffix: Some(key), .. })
                    if key.starts_with("secret/")
            )
        })));
        assert_eq!(keys(&mut d, &["a/1", "secret/2", "a/3"]), ["a/1", "a/3"]);

        // Removing the gate restores the pass-through.
        d.set_ingress_gate(None);
        assert_eq!(keys(&mut d, &["secret/2"]), ["secret/2"]);
    }

    /// R311y107 §5.21 routing-namespace — the per-peer ingress state is CLEARED
    /// when a slot recycles (`evict()` resets `namespace_ingress` to `None`), so a
    /// new peer admitted into a recycled slot starts with empty blocked-id state.
    /// This GUARDS the load-bearing reset the per-peer design depends on: drop the
    /// reset and a recycled slot index inherits a dead peer's `blocked_*` set,
    /// silently dropping a fresh peer's valid same-id undeclare.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn namespace_ingress_cleared_on_slot_recycle() {
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Peer A blocks id=3 (an out-of-namespace DeclareSubscriber) in its ingress.
        assert!(lent_from(&mut d, SRC_A, &[ns_decl_sub("other/x", 3)]).is_empty());

        // Evict A (Close) -> the slot recycles, namespace_ingress reset to None.
        assert!(d.close_by_src(SRC_A));
        // A NEW peer reuses the recycled (lowest-free) slot — peer A's old slot.
        assert_eq!(d.ingest_join(ZID_C, SRC_C, sn0(), 0), JoinOutcome::Admitted);

        // The new peer's UndeclareSubscriber id=3 must SURVIVE: the recycled slot
        // carries no inherited block from the dead peer A. (A stale, un-reset
        // ingress would consume A's block and wrongly drop this -> len 0.)
        assert_eq!(
            lent_from(&mut d, SRC_C, &[ns_undecl_sub(3)]).len(),
            1,
            "recycled slot has no inherited block -> the new peer's undeclare survives"
        );
    }

    /// R311y107b — one out-of-namespace DeclareSubscriber `id` (blocks `id` in the per-peer
    /// ingress when stripped against a namespace it does not match).
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn ns_decl_sub(keyexpr: &str, id: u64) -> crate::network_message::NetworkMessage {
        crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(fx::stamped(
            fx::declare(fx::decl_subscriber(id, 0, Some(keyexpr))),
        )))
    }

    /// R311y107b — one id-only UndeclareSubscriber `id` (dropped iff `id` is still blocked in
    /// the per-peer ingress).
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn ns_undecl_sub(id: u64) -> crate::network_message::NetworkMessage {
        crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(fx::stamped(
            fx::declare(fx::undecl_subscriber(id)),
        )))
    }

    /// R311y107b §5.21 routing-namespace — a re-JOIN to a KNOWN address with a
    /// DIFFERENT zid (a new peer reusing the slot before the old peer's lease
    /// expired) clears the per-peer namespace correlation, so the new peer does
    /// not inherit the dead peer's blocked-ids. Without it the new peer's same-id undeclare is wrongly dropped.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn namespace_ingress_reset_on_rejoin_with_new_zid() {
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Old peer A blocks id=3 (an out-of-namespace declare).
        assert!(lent_from(&mut d, SRC_A, &[ns_decl_sub("other/x", 3)]).is_empty());
        // A NEW peer (DIFFERENT zid) re-JOINs the SAME address before A's lease
        // expired -> A's row is let go of, its namespace_ingress with it.
        assert_eq!(d.ingest_join(ZID_B, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // The new peer's UndeclareSubscriber id=3 must SURVIVE (no inherited block).
        assert_eq!(
            lent_from(&mut d, SRC_A, &[ns_undecl_sub(3)]).len(),
            1,
            "new-zid re-JOIN clears the dead peer's block -> the undeclare survives"
        );
    }

    /// R311y107b §5.21 routing-namespace — a SAME-zid re-JOIN (the periodic JOIN
    /// beacon of a LIVE peer) KEEPS the correlation, so a legitimate in-flight
    /// block is NOT discarded — the inverse bug an UNCONDITIONAL wipe would cause
    /// (leaking a phantom undeclare). The reset is conditional on a zid change.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn namespace_ingress_kept_on_rejoin_same_zid() {
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            crate::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert!(lent_from(&mut d, SRC_A, &[ns_decl_sub("other/x", 3)]).is_empty());
        // The SAME peer (same zid) re-JOINs (periodic beacon) -> correlation kept.
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::Refreshed
        );
        // The live peer's own UndeclareSubscriber id=3 is STILL correlated + dropped
        // (its block is legitimately in-flight; an unconditional wipe would leak it).
        assert!(
            lent_from(&mut d, SRC_A, &[ns_undecl_sub(3)]).is_empty(),
            "same-zid re-JOIN keeps the live block -> the undeclare is still dropped"
        );
    }

    /// A Join before the session is Running is refused (no peer admitted).
    #[test]
    fn join_refused_when_session_not_running() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        // Idle: not running.
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::SessionNotRunning
        );
        // LinkOpening: still not running.
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::SessionNotRunning
        );
        assert_eq!(d.active_peers(), 0);
    }

    /// A repeat Join from a known address refreshes its lease, not a new slot.
    #[test]
    fn duplicate_join_refreshes() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 100),
            JoinOutcome::Refreshed
        );
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_state(&ZID_A), Some(MulticastPeerState::Active));
    }

    /// The peer table is keyed by ADDRESS: the SAME zid from two distinct
    /// source addresses is two distinct peers (the zenoh-pico
    /// `_z_find_peer_entry(addr)` model — addr is the transport identity).
    #[test]
    fn same_zid_distinct_src_are_two_peers() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_A, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.active_peers(), 2);
    }

    /// The peer table is a bounded pool: a Join is refused once every slot
    /// holds a live peer (the §3.2 max_sessions cap).
    #[test]
    fn join_refused_when_peer_table_full() {
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.join_refusals(), 0, "two admissions turn nobody away");
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!(d.active_peers(), 2);
        // The turned-away peer beacons again, and a member's own beacon is a refresh: only the
        // first kind is a refusal.
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 1),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 1),
            JoinOutcome::Refreshed
        );
        assert_eq!(d.join_refusals(), 2);
    }

    /// A source address of its own per member, for the tables that hold more than three.
    #[cfg(feature = "alloc")]
    fn member_src(n: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 100 + n)
    }

    /// A stated cap below the table's rows is the bound: the member past it is refused and
    /// counted, a member's own beacon is still a refresh, and a departure makes room again.
    #[test]
    fn a_stated_cap_below_the_rows_refuses_the_member_past_it() {
        let mut d = running_with::<4>(MulticastConfig::new(5_000).with_max_sessions(Some(2)));
        assert_eq!(d.member_cap(), 2);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull),
            "two free rows are left, and the cap is reached"
        );
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 1),
            JoinOutcome::Refreshed
        );
        assert_eq!((d.active_peers(), d.join_refusals()), (2, 1));
        assert!(d.close_by_src(SRC_A));
        assert_eq!(d.ingest_join(ZID_C, SRC_C, sn0(), 2), JoinOutcome::Admitted);
    }

    /// Each member is let go a lease after it was last heard: A and B, admitted at 1 s with a 5 s
    /// lease, and B heard at 3 s, A at 6.001 s and B at 8.001 s. The CONTROL is the walk a millisecond before each due, which lets nobody
    /// go. Turned red by a member let go a lease after a judgment of the group's, or kept by a
    /// receipt before it.
    #[test]
    fn each_member_is_let_go_a_lease_after_it_was_last_heard() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 1_000),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 1_000),
            JoinOutcome::Admitted
        );
        assert!(
            d.sweep_one(1_000, &mut LapseWalk::new(), &mut |_, _| {})
                .is_none(),
            "the admissions' walk lets no member go"
        );
        assert!(d.refresh_by_src(SRC_B, 3_000), "B heard later");
        assert!(
            d.sweep_one(6_000, &mut LapseWalk::new(), &mut |_, _| {})
                .is_none(),
            "CONTROL: no member is let go before the first due"
        );
        assert_eq!(d.first_lapse_ms(), 6_001, "A's due");
        let mut walk = LapseWalk::new();
        let lost = d.sweep_one(6_001, &mut walk, &mut |_, _| {});
        assert!(
            matches!(lost, Some(Some(ref lost)) if lost.peer.as_slice() == ZID_A.as_slice()),
            "A, heard nothing since it was admitted, is let go"
        );
        assert!(
            d.sweep_one(6_001, &mut walk, &mut |_, _| {}).is_none(),
            "B, heard since, is kept"
        );
        assert_eq!(d.first_lapse_ms(), 8_001, "B's due");
        assert!(
            d.sweep_one(8_001, &mut LapseWalk::new(), &mut |_, _| {})
                .is_some(),
            "B, heard nothing since, is let go"
        );
        assert_eq!(d.active_peers(), 0);
    }

    /// Members of different leases are each let go their own lease after they were last heard,
    /// and not together: of A, held to 2 s, and B, to 8 s, admitted at 0 with A heard at 1 s, A is
    /// let go at 3.001 s and B at 8.001 s, and C, admitted alone at 20 s, is due 5 s later. Turned
    /// red by judgments of the group's own made the least lease apart.
    #[test]
    fn members_of_different_leases_are_each_let_go_at_their_own() {
        let mut d = running_dispatcher::<4>(10_000);
        for (zid, src, lease_ms) in [(ZID_A, SRC_A, 2_000), (ZID_B, SRC_B, 8_000)] {
            let baseline = JoinBaseline { lease_ms, ..sn0() };
            assert_eq!(d.ingest_join(zid, src, baseline, 0), JoinOutcome::Admitted);
        }
        let (mut a_gone, mut b_gone) = (None, None);
        for now_ms in 0..=9_000 {
            if now_ms == 1_000 {
                assert!(d.refresh_by_src(SRC_A, now_ms), "A heard later");
            }
            d.sweep_with(
                now_ms,
                |_| {},
                |lost| {
                    if lost.peer.as_slice() == ZID_A.as_slice() {
                        a_gone = Some(now_ms);
                    } else {
                        b_gone = Some(now_ms);
                    }
                },
            );
        }
        assert_eq!((a_gone, b_gone), (Some(3_001), Some(8_001)));
        assert_eq!(d.active_peers(), 0);
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 20_000),
            JoinOutcome::Admitted
        );
        let mut walk = LapseWalk::new();
        assert!(d.sweep_one(20_000, &mut walk, &mut |_, _| {}).is_none());
        assert_eq!(d.first_lapse_ms(), 25_001, "C's due");
    }

    /// A member that joins after the group's walk with a lease shorter than the time to the next
    /// due brings the due down to its own lapse, and is let go a lease after it was last heard:
    /// B, held to 3 s and admitted at 5 s beside A, held to 9 s, is let go at 8.001 s, and a frame it sends after is read from no member. The
    /// CONTROL is A, heard at 7 s, which stands. Turned red by an admission that leaves the due
    /// where the walk before it put it (`MulticastDispatcher::hold_lapse`), under which B stood
    /// and its frame was read until a judgment of the group's.
    #[test]
    fn a_member_that_joins_after_a_walk_is_let_go_at_its_own_lease() {
        let mut d = running_dispatcher::<4>(10_000);
        let held_to = |lease_ms| JoinBaseline { lease_ms, ..sn0() };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, held_to(9_000), 0),
            JoinOutcome::Admitted
        );
        assert_eq!(d.sweep(0), 0, "the admission's walk");
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, held_to(3_000), 5_000),
            JoinOutcome::Admitted
        );
        assert_eq!(d.first_lapse_ms(), 8_001, "B's lapse");
        assert!(d.refresh_by_src(SRC_A, 7_000), "A heard later");
        assert_eq!(d.sweep(8_000), 0, "B was heard within its lease");
        assert_eq!(d.sweep(8_001), 1, "B");
        assert_eq!(
            d.peer_state(&ZID_A),
            Some(MulticastPeerState::Active),
            "CONTROL"
        );
        assert_eq!(d.first_lapse_ms(), 16_001, "A's lapse");
        assert!(
            matches!(
                d.admit_member_head(SRC_B, frame_head(true, 0), 8_002),
                HeadIngest::UnknownPeer
            ),
            "a frame of B after its lapse is read from no member"
        );
    }

    /// One walk at the members' lease due lets go of the member whose lease lapsed and reads the
    /// first lapse of those left, as a link's lease is judged at the instant its peer was last heard
    /// plus the lease: a member heard since lapses later, and the walk's due is its. The CONTROL is the walk before any lapse,
    /// which lets no member go and reads the first lapse of all. Turned red by a walk that keeps no
    /// due of the members it passes, or judges a member before its own lapse
    /// (`MulticastDispatcher::sweep_one`).
    #[test]
    fn one_walk_at_the_lease_due_lets_the_lapsed_go_and_reads_the_next_lapse() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert!(d.refresh_by_src(SRC_B, 3_000), "B heard later");
        // The first due, and the due the walk at 5_001 reads.
        let (first_due, next_due) = (5_001, 8_001);
        let mut walk = LapseWalk::new();
        assert!(
            d.sweep_one(4_000, &mut walk, &mut |_, _| {}).is_none(),
            "CONTROL: nothing lapsed"
        );
        assert_eq!(d.first_lapse_ms(), first_due, "the first due of all");
        let mut walk = LapseWalk::new();
        let mut evicted = std::vec::Vec::new();
        let lost = d.sweep_one(5_001, &mut walk, &mut |at, _| evicted.push(at));
        assert!(matches!(lost, Some(Some(ref lost)) if lost.peer.as_slice() == ZID_A.as_slice()));
        assert!(d
            .sweep_one(5_001, &mut walk, &mut |at, _| evicted.push(at))
            .is_none());
        assert_eq!(evicted.len(), 1, "A's row alone handed over");
        assert_eq!(d.first_lapse_ms(), next_due, "B, heard later, lapses next");
        assert_eq!(d.active_peers(), 1);
    }

    /// The table holds the one due its members share: a member admitted brings it down to its own
    /// lapse, as does one that restates a shorter lease, while a receipt and a longer lease leave
    /// it, and the walk made at it raises it to the first lapse of the members it left. A renewed
    /// table's is 0, read by its session's first walk. CONTROL: no member, no lapse. Turned red by
    /// an admission or a restatement not brought to it (`MulticastDispatcher::hold_lapse`), by one
    /// that raises it, or by a walk that leaves it where it came (`MulticastDispatcher::sweep_one`).
    #[test]
    fn the_table_holds_the_first_lapse_of_its_members() {
        let config = || MulticastConfig::new(10_000);
        let held_to = |lease_ms| JoinBaseline { lease_ms, ..sn0() };
        let mut d = running_with::<4>(config());
        assert_eq!(d.first_lapse_ms(), 0, "to be read by the first walk");
        assert_eq!(d.sweep(0), 0);
        assert_eq!(d.first_lapse_ms(), u64::MAX, "CONTROL: no member");

        d.ingest_join(ZID_A, SRC_A, held_to(8_000), 100);
        assert_eq!(d.first_lapse_ms(), 8_101, "A's");
        d.ingest_join(ZID_B, SRC_B, held_to(2_000), 200);
        assert_eq!(d.first_lapse_ms(), 2_201, "B's, the earlier");
        assert!(d.refresh_by_src(SRC_B, 1_000), "B heard later");
        assert_eq!(d.first_lapse_ms(), 2_201, "a receipt writes nothing");
        assert_eq!(d.sweep(2_201), 0, "B was heard since");
        assert_eq!(d.first_lapse_ms(), 3_001, "B's, as it was last heard");

        d.ingest_join(ZID_B, SRC_B, held_to(9_000), 2_300);
        assert_eq!(d.first_lapse_ms(), 3_001, "a longer lease leaves it");
        d.ingest_join(ZID_A, SRC_A, held_to(400), 2_400);
        assert_eq!(d.first_lapse_ms(), 2_801, "a shorter one brings it down");
        assert_eq!(d.sweep(2_801), 1, "A");
        assert_eq!(d.first_lapse_ms(), 11_301, "B's");

        d.renew(config());
        assert_eq!(d.first_lapse_ms(), 0, "the next session's to read");
    }

    /// A member that states no lease is let go the millisecond after it was last heard, and not in
    /// the one it was heard in. The CONTROL is that later walk, which lets it go. Turned red by a
    /// walk that takes a lease of nothing for one that lapsed (`MulticastDispatcher::sweep_one`).
    #[test]
    fn a_member_that_states_no_lease_is_kept_by_the_millisecond_it_was_heard_in() {
        let mut d = running_dispatcher::<4>(10_000);
        let none = JoinBaseline {
            lease_ms: 0,
            ..sn0()
        };
        assert_eq!(d.ingest_join(ZID_A, SRC_A, none, 10), JoinOutcome::Admitted);
        assert_eq!(d.sweep(10), 0, "heard at its admission");
        assert_eq!(d.first_lapse_ms(), 11);
        assert_eq!(d.sweep(11), 1, "CONTROL: not heard since");
    }

    /// A cap of none is a cap upstream takes: no member is admitted, and each Join is counted.
    #[test]
    fn a_stated_cap_of_none_admits_no_member() {
        let mut d = running_with::<4>(MulticastConfig::new(5_000).with_max_sessions(Some(0)));
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!((d.active_peers(), d.join_refusals()), (0, 1));
    }

    /// A table that does not grow cannot hold a cap above its rows, and says so by the key's
    /// name; a cap it holds, or none stated, fits.
    #[test]
    fn a_table_that_does_not_grow_refuses_a_stated_cap_above_its_rows() {
        let mut over =
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).with_max_sessions(Some(5)));
        let refusal = over
            .stated_cap_fits()
            .expect_err("five members of four rows");
        assert_eq!(refusal, MaxSessionsBeyondTable { stated: 5, rows: 4 });
        let text = std::format!("{refusal}");
        assert!(text.contains("transport/multicast/max_sessions"), "{text}");
        assert_eq!(
            over.create(),
            NO_LINK_DUTY,
            "the session is not brought up, so no link is asked for"
        );
        assert_eq!(over.session_state(), SessionFsmMulticastState::Idle);

        let mut at =
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).with_max_sessions(Some(4)));
        assert_eq!(at.stated_cap_fits(), Ok(()));
        assert_eq!(at.create(), OPEN_LINK, "a cap the rows hold opens");
        let none = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(none.stated_cap_fits(), Ok(()));
        assert_eq!(none.member_cap(), 4);
    }

    /// A config's cap on a table's members is read the same by the table and by what is kept
    /// beside it, one for each member: the fixed rows with no cap stated, a stated cap held to the
    /// rows by a table that does not grow and as it is by one that grows. Turned red by a cap that
    /// reads past the rows of a table that cannot add any, or a growing table held to its rows.
    #[test]
    fn a_configs_member_cap_reads_the_tables_growth() {
        let unstated = MulticastConfig::new(5_000);
        assert_eq!(unstated.member_cap::<FixedTable>(4), 4);
        let stated = unstated.with_max_sessions(Some(9));
        assert_eq!(stated.member_cap::<FixedTable>(4), 4);
        assert_eq!(
            stated
                .with_max_sessions(Some(3))
                .member_cap::<FixedTable>(4),
            3
        );
        #[cfg(feature = "alloc")]
        {
            assert_eq!(unstated.member_cap::<GrowingTable>(4), 4);
            assert_eq!(stated.member_cap::<GrowingTable>(4), 9);
        }
    }

    /// A config's cap is judged by the rows and the growth of the table alone, the same for a host
    /// that judges a group before it joins it as for the table built from the config. Turned red
    /// by a judgment that refuses a growing table, lets a fixed one hold more than its rows,
    /// refuses a cap at its rows, or names another count than the config's and the table's.
    #[test]
    fn a_configs_cap_is_judged_as_the_table_built_from_it_judges_it() {
        let config = |cap| MulticastConfig::new(5_000).with_max_sessions(cap);
        assert_eq!(
            config(Some(5)).cap_fits::<FixedTable>(4),
            Err(MaxSessionsBeyondTable { stated: 5, rows: 4 })
        );
        assert_eq!(config(Some(4)).cap_fits::<FixedTable>(4), Ok(()));
        assert_eq!(config(None).cap_fits::<FixedTable>(4), Ok(()));
        for cap in [None, Some(3), Some(4), Some(5)] {
            assert_eq!(
                config(cap).cap_fits::<FixedTable>(4),
                MulticastDispatcher::<4>::new(config(cap)).stated_cap_fits(),
                "{cap:?}"
            );
        }
        #[cfg(feature = "alloc")]
        assert_eq!(config(Some(1_000)).cap_fits::<GrowingTable>(4), Ok(()));
    }

    /// zenoh's order: a Join from an address no member holds meets the cap before its terms are
    /// read, and is counted as a refusal; a member's Join, or any Join while the session is not
    /// running, is not turned away there.
    #[test]
    fn a_new_member_is_turned_away_at_the_cap_before_its_terms() {
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        if !ZENOH_JOIN_RULE_BUILT {
            return;
        }
        let mut d =
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).with_max_sessions(Some(1)));
        let refused = |zid: SessionZid, src: SocketAddr| HeardJoin {
            terms: JoinTerms::Refused { lets_go: false },
            ..heard(zid, src, sn0(), true, 0)
        };
        assert_eq!(
            d.meet_join(refused(ZID_A, SRC_A), |_, _| {}).outcome,
            JoinOutcome::Refused(JoinRefuse::Unshared),
            "an Idle session turns nothing away at the cap"
        );
        assert_eq!(d.join_refusals(), 0);
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        let join = |now_ms| heard(ZID_A, SRC_A, sn0(), true, now_ms);
        assert_eq!(
            d.meet_join(join(0), |_, _| {}).outcome,
            JoinOutcome::Admitted,
            "an empty table has room"
        );
        assert_eq!(
            d.meet_join(join(1), |_, _| {}).outcome,
            JoinOutcome::Refreshed,
            "a member's beacon is a refresh"
        );
        assert_eq!(
            d.meet_join(refused(ZID_B, SRC_B), |_, _| {}).outcome,
            JoinOutcome::Refused(JoinRefuse::PeerTableFull),
            "the table holds its one member, whatever the JOIN advertises"
        );
        assert_eq!(d.join_refusals(), 1);
        assert_eq!(
            d.incompatible_joins(),
            1,
            "the JOIN turned away at the cap was not read for its terms"
        );
        assert_eq!(d.active_peers(), 1);
    }

    /// A table of spare rows admits as many members as it lays rows out for with no cap stated, turns
    /// away and counts the one past them, finds each by the address it sends from, and gives the row of
    /// one that left to the next. Turned red by a cap that reads the fixed rows alone, or by a member
    /// admitted without its rows being linked.
    #[test]
    fn a_table_of_spare_rows_holds_every_row_and_turns_the_next_member_away() {
        use crate::table_growth::SpareTable;
        const ROWS: u8 = 40;
        let src = |n: u8| SocketAddr::from(([10, 0, 0, n], 7447));
        let mut d =
            running_table::<0, SpareTable<{ ROWS as usize }>>(MulticastConfig::new(5_000), NoKeys);
        assert_eq!((d.member_cap(), d.rows()), (usize::from(ROWS), 0));
        let join = |d: &mut MulticastDispatcher<0, _>, n: u8| {
            d.ingest_join([0x10 + n].into(), src(n), sn0(), 0)
        };
        for n in 0..ROWS {
            assert_eq!(join(&mut d, n), JoinOutcome::Admitted, "member {n}");
        }
        for n in 0..ROWS {
            assert_eq!(d.peer_index_by_src(src(n)), Some(usize::from(n)));
        }
        let turned_away = JoinOutcome::Refused(JoinRefuse::PeerTableFull);
        assert_eq!(join(&mut d, ROWS), turned_away);
        assert_eq!(
            (d.join_refusals(), d.peer_index_by_src(src(ROWS))),
            (1, None)
        );
        assert!(d.close_by_src(src(7)));
        assert_eq!(d.peer_index_by_src(src(7)), None);
        assert_eq!(join(&mut d, ROWS), JoinOutcome::Admitted);
        assert_eq!(
            d.peer_index_by_src(src(ROWS)),
            Some(7),
            "the row given back"
        );
        assert_eq!(d.peer_index_by_src(src(8)), Some(8));
        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!(d.rows(), 0, "no row outlives the link");
    }

    /// A cap stated past the spare rows is refused by the table's rows, and one of as many holds.
    #[test]
    fn a_stated_cap_is_judged_by_the_spare_rows_too() {
        use crate::table_growth::SpareTable;
        let stated = |cap| {
            MulticastConfig::new(5_000)
                .with_max_sessions(Some(cap))
                .cap_fits::<SpareTable<3>>(1)
        };
        assert_eq!(stated(4), Ok(()));
        let refused = MaxSessionsBeyondTable { stated: 5, rows: 4 };
        assert_eq!(stated(5), Err(refused));
    }

    /// Making a table of spare rows writes none of them, so a row no member took is an address alone
    /// in pages the system gives as they are written. Turned red by a table that makes its rows with
    /// it.
    #[test]
    fn a_table_of_spare_rows_is_made_with_none_of_them_written() {
        use crate::table_growth::SpareTable;
        type Table = MulticastDispatcher<0, SpareTable<64>>;
        const UNWRITTEN: u8 = 0xA5;
        let mut place = MaybeUninit::<Table>::uninit();
        let at = place.as_mut_ptr().cast::<u8>();
        // SAFETY: `at` is the first byte of a place of this many bytes.
        unsafe { at.write_bytes(UNWRITTEN, core::mem::size_of::<Table>()) };
        let table = Table::new_in_place(&mut place, MulticastConfig::new(5_000));
        assert_eq!(table.rows(), 0);
        let at = core::ptr::from_mut(table).cast::<u8>();
        let unwritten = (0..core::mem::size_of::<Table>())
            // SAFETY: a byte of the place, each written above.
            .filter(|byte| unsafe { at.add(*byte).read() } == UNWRITTEN)
            .count();
        // SAFETY: `new_in_place` made the table, which nothing reads after.
        unsafe { place.assume_init_drop() };
        let rows = 64 * core::mem::size_of::<PeerSlot<core::cell::Cell<u64>>>();
        assert!(unwritten >= rows, "{unwritten} bytes of {rows} of rows");
    }

    /// The buffers a table claims at once are one for each channel of each member it lays out whole,
    /// and of the first members of a table of spare rows that rejoin at once.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_table_of_spare_rows_claims_the_buffers_of_the_members_that_rejoin_at_once() {
        use crate::chain_staging::ChainClaims;
        use crate::table_growth::SpareTable;

        /// A row that claims two buffers.
        struct Two;
        impl crate::member_row::MemberColumn for Two {
            const EMPTY: Self = Self;
            const CHAINS: usize = 2;
        }
        type TwoRow = crate::member_row::RowWithChains<core::cell::Cell<u64>, Two>;
        const fn claims<const N: usize, Grow: TableGrowth>() -> Option<usize> {
            <MulticastDispatcher<N, Grow, TwoRow> as ChainClaims>::AT_ONCE
        }
        let channels = 2;
        assert_eq!(claims::<40, FixedTable>(), Some(40 * channels));
        assert_eq!(claims::<0, SpareTable<20>>(), Some(20 * channels));
        let at_once = Some(SPARE_ROWS_REJOINING * channels);
        assert_eq!(claims::<0, SpareTable<32>>(), at_once);
        assert_eq!(claims::<0, SpareTable<1000>>(), at_once);
    }

    /// Nodes numbered one after another, and programs of one node on ports of their own, are found
    /// under hashes of their own.
    #[test]
    fn the_nodes_of_a_group_hash_apart() {
        let hash = |ip: [u8; 4], port| source_hash(SocketAddr::from((ip, port)));
        assert_eq!(
            hash([10, 0, 1, 0], 7447).wrapping_sub(hash([10, 0, 0, 255], 7447)),
            1
        );
        assert_eq!(
            hash([10, 0, 0, 1], 7448).wrapping_sub(hash([10, 0, 0, 1], 7447)),
            1
        );
        let v6 = |last: u16| {
            let ip = core::net::Ipv6Addr::new(0xfe80, 0, 0, 0, 1, 2, 3, last);
            source_hash(SocketAddr::from((ip, 7447)))
        };
        assert_eq!(v6(0x100).wrapping_sub(v6(0xff)), 1);
    }

    /// A table that grows takes members past its fixed rows up to the stated cap, refuses the one
    /// past it, reuses a freed grown row under its index, and lets the grown rows go with the
    /// link.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_growing_table_admits_past_its_rows_to_the_stated_cap() {
        let mut d = running_growing::<1>(MulticastConfig::new(5_000).with_max_sessions(Some(3)));
        assert_eq!(d.member_cap(), 3);
        assert_eq!(d.stated_cap_fits(), Ok(()));
        for n in 0..3u8 {
            assert_eq!(
                d.ingest_join([0x10 + n].into(), member_src(u16::from(n)), sn0(), 0),
                JoinOutcome::Admitted,
                "member {n} of a cap of three on one row"
            );
        }
        assert_eq!(d.active_peers(), 3);
        assert_eq!(
            d.peer_index_by_src(member_src(2)),
            Some(2),
            "the second grown row"
        );
        assert_eq!(
            d.ingest_join([0x13].into(), member_src(3), sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!(d.join_refusals(), 1);

        assert!(d.close_by_src(member_src(1)));
        assert_eq!(
            d.ingest_join([0x13].into(), member_src(3), sn0(), 1),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.peer_index_by_src(member_src(3)),
            Some(1),
            "the freed grown row is reused, not a new one added"
        );
        assert_eq!(d.peer_state(&[0x13]), Some(MulticastPeerState::Active));

        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!(d.active_peers(), 0);
        assert_eq!(d.peers.len(), 1, "the grown rows went with the link");
    }

    /// A table that may grow holds no more than its rows while no cap is stated: it grows only
    /// to a cap a configuration asked for.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_growing_table_with_no_stated_cap_holds_its_rows() {
        let mut d = running_growing::<2>(MulticastConfig::new(5_000));
        assert_eq!(d.member_cap(), 2);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!(d.peers.len(), 2, "no row was added");
    }

    /// Each place a row changes hands moves the index of a grown table with it, named one by one:
    /// an admission enters the member, a Close and a lease expiry take it out, a freed row taken by
    /// another member answers for that member only, and the reset with the link empties it.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_src_index_follows_each_place_a_row_changes_hands() {
        let mut d = running_growing::<1>(MulticastConfig::new(5_000).with_max_sessions(Some(4)));
        let (a, b, c) = (member_src(0), member_src(1), member_src(2));
        assert_eq!(
            d.ingest_join([1].into(), a, sn0(), 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.ingest_join([2].into(), b, sn0(), 0),
            JoinOutcome::Admitted
        );
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!(d.by_src.lookup(&a), Some(Some(0)), "admission, fixed row");
        assert_eq!(d.by_src.lookup(&b), Some(Some(1)), "admission, grown row");

        assert!(d.close_by_src(a));
        assert_eq!(d.by_src.lookup(&a), Some(None), "a Close");
        assert_eq!(
            d.ingest_join([3].into(), c, sn0(), 1_000),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.by_src.lookup(&c),
            Some(Some(0)),
            "the freed row, under its new member"
        );

        // `b` was last heard at 0 and `c` at 1_000; the sweep is past `b`'s lease only.
        assert_eq!(d.sweep(5_500), 1);
        assert_eq!(d.by_src.lookup(&b), Some(None), "a lease expiry");
        assert_eq!(d.by_src.members(), Some(1));
        assert_eq!(d.active_peers(), 1);

        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!(d.by_src.lookup(&c), Some(None), "the reset with the link");
        assert_eq!(d.by_src.members(), Some(0));
    }

    /// A table that does not grow keeps no index, on a build with an allocator too: it finds its
    /// members by a scan of its rows and allocates nothing for them. It is the table a dispatcher
    /// is when its host names no growth.
    #[test]
    fn a_table_that_does_not_grow_keeps_no_index() {
        assert_eq!(
            core::any::TypeId::of::<MulticastDispatcher<4>>(),
            core::any::TypeId::of::<MulticastDispatcher<4, FixedTable>>(),
            "the default is the table that does not grow"
        );
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            d.by_src.lookup(&SRC_A),
            None,
            "no index: the rows are scanned"
        );
        assert_eq!(d.by_src.members(), None);
        assert_eq!(d.peer_index_by_src(SRC_A), Some(0));
        assert_eq!(d.active_peers(), 1);
    }

    /// The index of a grown table answers, after every step, what a scan of its rows answers, and
    /// counts as many members as the rows hold: through admissions into fixed and grown rows,
    /// refreshes, Closes, lease expiries, refusals at the cap and the reset with the link. The
    /// steps come from a generator of fixed seed, so a failure replays.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_grown_tables_index_answers_as_a_scan_through_any_sequence() {
        answers_as_a_scan(|| {
            running_growing::<2>(MulticastConfig::new(5_000).with_max_sessions(Some(6)))
        });
    }

    /// The links of a table of spare rows answer as [`answers_as_a_scan`] has them, beside fixed rows
    /// and alone. Turned red by a member admitted, let go of or given another's row whose links are
    /// left as they were.
    #[test]
    fn a_spare_tables_links_answer_as_a_scan_through_any_sequence() {
        use crate::table_growth::SpareTable;
        let config = || MulticastConfig::new(5_000);
        answers_as_a_scan(|| running_table::<0, SpareTable<6>>(config(), NoKeys));
        answers_as_a_scan(|| running_table::<2, SpareTable<4>>(config(), NoKeys));
    }

    /// A member found by its address in a table `make` runs is, after each of any steps, the one a
    /// scan of the rows finds, and the table counts the members that stand.
    fn answers_as_a_scan<const N: usize, Grow: TableGrowth>(
        make: impl Fn() -> MulticastDispatcher<N, Grow>,
    ) {
        let pool: [SocketAddr; 10] =
            core::array::from_fn(|n| SocketAddr::from(([127, 0, 0, 1], 100 + n as u16)));
        let mut seed: u64 = 0x5eed_0fab_cd01;
        let mut draw = |bound: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % bound
        };
        for round in 0..8 {
            let mut d = make();
            let mut now = 0u64;
            for step in 0..200 {
                let k = draw(pool.len() as u64) as usize;
                match draw(4) {
                    0 | 1 => {
                        let _ = d.ingest_join([k as u8 + 1].into(), pool[k], sn0(), now);
                    }
                    2 => {
                        let _ = d.close_by_src(pool[k]);
                    }
                    _ => {
                        now += draw(4_000);
                        let _ = d.sweep(now);
                    }
                }
                for src in pool {
                    assert_eq!(
                        d.find_by_src(src),
                        d.peers.iter().position(|peer| peer.matches_src(src)),
                        "round {round} step {step}: {src}"
                    );
                }
                assert_eq!(
                    d.active_peers(),
                    d.peers.iter().filter(|p| !p.is_free()).count(),
                    "round {round} step {step}: the count"
                );
            }
            assert_eq!(d.stop(), RELEASE_LINK);
            for src in pool {
                assert_eq!(
                    d.find_by_src(src),
                    None,
                    "round {round}: {src} after the reset"
                );
            }
            assert_eq!(d.active_peers(), 0);
        }
    }

    /// An explicit Close from a peer's address evicts it and frees the slot
    /// (§3.2 -> Expired -> recycle).
    #[test]
    fn close_by_src_evicts_peer() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert!(d.close_by_src(SRC_A));
        assert_eq!(d.active_peers(), 0);
        assert_eq!(d.peer_state(&ZID_A), None);
    }

    /// Closing an unknown address is a no-op returning `false`.
    #[test]
    fn close_unknown_src_returns_false() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert!(!d.close_by_src(SRC_B));
        assert_eq!(d.active_peers(), 1);
    }

    /// The lease sweep evicts only peers past their lease; a recently-seen
    /// peer survives (§3.1 PeerSweep).
    #[test]
    fn sweep_expires_peers_past_lease_only() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.sweep(0), 0, "the admission's walk");
        d.ingest_join(ZID_B, SRC_B, sn0(), 4_000);
        // At 6_000 A's lease has passed and B's has not.
        assert_eq!(d.sweep(6_000), 1);
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_state(&ZID_B), Some(MulticastPeerState::Active));
        // By 11_000 B's has too, under either rule.
        assert_eq!(d.sweep(11_000), 1);
        assert_eq!(d.active_peers(), 0);
    }

    /// R311ks — each peer is held for the lease ITS OWN JOIN advertised
    /// (zenoh-pico `entry->_lease`, multicast/rx.c:393; evicted against
    /// it, lease.c:124): two peers admitted at the same instant expire at
    /// different deadlines.
    #[test]
    fn sweep_holds_each_peer_per_its_advertised_lease() {
        // The cap above both.
        let mut d = running_dispatcher::<4>(10_000);
        d.ingest_join(
            ZID_A,
            SRC_A,
            JoinBaseline {
                lease_ms: 2_000,
                ..sn0()
            },
            0,
        );
        d.ingest_join(
            ZID_B,
            SRC_B,
            JoinBaseline {
                lease_ms: 8_000,
                ..sn0()
            },
            0,
        );
        // t=3_000: A (window 2_000) expires, B (window 8_000) survives.
        assert_eq!(d.sweep(3_000), 1);
        assert_eq!(d.peer_state(&ZID_A), None);
        assert_eq!(d.peer_state(&ZID_B), Some(MulticastPeerState::Active));
        // t=8_001: B's own window has passed since the end of the millisecond it was heard in.
        assert_eq!(d.sweep(8_000), 0);
        assert_eq!(d.sweep(8_001), 1);
        assert_eq!(d.active_peers(), 0);
    }

    /// A member is held for the lease its Join advertised, past the group's own; one that
    /// advertised the longest a wire can say is not let go by a sweep. Turned red by a walk that
    /// bounds a member by the group's lease, or a lapse whose sum wraps.
    #[test]
    fn a_member_is_held_for_the_lease_its_join_said() {
        let mut d = running_dispatcher::<4>(5_000);
        let of = |lease_ms| JoinBaseline { lease_ms, ..sn0() };
        d.ingest_join(ZID_A, SRC_A, of(8_000), 0);
        d.ingest_join(ZID_B, SRC_B, of(u64::MAX), 0);
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!(d.sweep(8_000), 0, "held for its own lease");
        assert_eq!(d.sweep(8_001), 1, "and let go once it passed");
        assert_eq!(d.peer_state(&ZID_A), None);
        assert_eq!(d.sweep(u64::MAX / 2), 0);
        assert_eq!(d.peer_state(&ZID_B), Some(MulticastPeerState::Active));
    }

    /// R311ks — a re-JOIN re-stores the advertised lease (zenoh-pico
    /// re-copies `_lease` on every JOIN, multicast/rx.c:456): the fresh
    /// advertisement governs the next deadline.
    #[test]
    fn rejoin_updates_advertised_lease() {
        let mut d = running_dispatcher::<4>(10_000);
        d.ingest_join(
            ZID_A,
            SRC_A,
            JoinBaseline {
                lease_ms: 2_000,
                ..sn0()
            },
            0,
        );
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        // Re-JOIN at t=1_000 advertising a longer lease.
        assert_eq!(
            d.ingest_join(
                ZID_A,
                SRC_A,
                JoinBaseline {
                    lease_ms: 8_000,
                    ..sn0()
                },
                1_000
            ),
            JoinOutcome::Refreshed
        );
        // Old window would have expired at 3_001; the new one holds through 9_000.
        let (held, lost) = (9_000, 9_001);
        assert_eq!(d.sweep_with(4_000, |_| {}, |_| {}), 0);
        assert_eq!(d.sweep_with(held, |_| {}, |_| {}), 0);
        assert_eq!(d.sweep_with(lost, |_| {}, |_| {}), 1);
    }

    /// The least lease of the members that stand is the one each stated, whatever the group's
    /// own, read by the walk the leases are judged by, and a member that went counts no more
    /// from the next walk on. A member's is read as it is admitted too, the next walk being a lapse
    /// that may be a lease away. CONTROL: none before
    /// a member stood. Turned red by a walk that caps the leases, keeps the greatest, counts a
    /// departed member's, or keeps no reading (`MulticastDispatcher::sweep_one`), or by an
    /// admission not read between two judgments (`MulticastDispatcher::hold_lapse`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn the_least_member_lease_is_the_least_a_standing_member_stated() {
        let stated = |lease_ms| JoinBaseline { lease_ms, ..sn0() };
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.sweep(0), 0);
        assert_eq!(d.least_member_lease_ms(), None, "CONTROL: no member stood");
        d.ingest_join(ZID_B, SRC_B, stated(8_000), 1);
        d.ingest_join(ZID_A, SRC_A, stated(2_000), 1);
        assert_eq!(d.sweep(1), 0);
        assert_eq!(d.least_member_lease_ms(), Some(2_000));
        assert_eq!(d.sweep_with(20_000, |_| {}, |_| {}), 2, "both let go");
        assert_eq!(d.least_member_lease_ms(), None, "no member stands");
        d.ingest_join(ZID_B, SRC_B, stated(8_000), 20_000);
        assert_eq!(d.sweep(20_000), 0);
        assert_eq!(d.least_member_lease_ms(), Some(8_000));
    }

    /// A peer heard anywhere in the millisecond a reading names is held a whole lease after the
    /// latest instant of that millisecond: no sweep evicts it at a reading that can be less than a
    /// lease after it was heard. Turned red by a sweep that counts the window from the reading
    /// itself, which evicts at `last_seen + window`.
    #[test]
    fn sweep_never_evicts_before_the_lease_has_passed_since_the_peer_was_heard() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 2_000);
        assert_eq!(d.sweep(2_000), 0, "the admission's walk");
        // The reading 7_000 is made from 7.000 ms on; the peer may have been heard at 2.999, which
        // the rule that counts from the receipt holds it for.
        let (held, lost) = (7_000, 7_001);
        assert_eq!(d.sweep(held), 0);
        assert_eq!(d.peer_state(&ZID_A), Some(MulticastPeerState::Active));
        assert_eq!(d.sweep(lost), 1, "the next reading is past the whole lease");
    }

    /// A src-attributed refresh (Frame / KeepAlive) extends a peer's lease so
    /// a later sweep does not evict it.
    #[test]
    fn refresh_by_src_extends_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // deadline 5_000
        assert!(d.refresh_by_src(SRC_A, 4_000)); // deadline now 9_000
                                                 // Sweep at t=6_000: A survives because of the refresh.
        assert_eq!(d.sweep(6_000), 0);
        assert_eq!(d.peer_state(&ZID_A), Some(MulticastPeerState::Active));
    }

    /// Refreshing an unknown address returns `false`.
    #[test]
    fn refresh_unknown_src_returns_false() {
        let d = running_dispatcher::<4>(5_000);
        assert!(!d.refresh_by_src(SRC_A, 0));
    }

    /// After a peer expires, its slot is reusable for a new peer (the
    /// bounded pool recycles, mirroring the reassembly slot).
    #[test]
    fn slot_reuse_after_expiry() {
        // One slot: admit A, close it, then B reuses the slot.
        let mut d = running_dispatcher::<1>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Full while A is live.
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert!(d.close_by_src(SRC_A));
        // Slot freed -> B is admitted into the reclaimed slot.
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 100),
            JoinOutcome::Admitted
        );
        assert_eq!(d.peer_state(&ZID_B), Some(MulticastPeerState::Active));
        assert_eq!(d.peer_state(&ZID_A), None);
    }

    /// A burst of one member's datagrams, then another's, resolves each datagram to its own row
    /// by the row the last one came from, and a row that member left is not taken for it: a Close
    /// frees row 0 and another member takes it while the hint still names it, and the first
    /// member's next datagram finds no row. Turned red by a hint that answers its row without the
    /// address compare in `find_by_src`, or by one that is not written there.
    #[test]
    fn a_burst_of_one_member_then_another_resolves_each_datagram_to_its_own_row() {
        let row = |d: &MulticastDispatcher<4>, src: SocketAddr, sn: u64| match d.admit_member_head(
            src,
            frame_head(true, sn),
            10,
        ) {
            HeadIngest::Judged { peer_idx, .. } => Some(peer_idx),
            HeadIngest::UnknownPeer | HeadIngest::SessionNotRunning => None,
        };
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);

        for (src, sn, at) in [
            (SRC_A, 0, 0),
            (SRC_A, 1, 0),
            (SRC_B, 0, 1),
            (SRC_B, 1, 1),
            (SRC_A, 2, 0),
        ] {
            assert_eq!(row(&d, src, sn), Some(at), "{src} sn {sn}");
            assert_eq!(d.last_row.get(), at as u64, "the hint follows {src}");
        }

        assert!(d.close_by_src(SRC_A));
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 20),
            JoinOutcome::Admitted
        );
        assert_eq!(d.last_row.get(), 0, "the hint still names the row C took");
        assert_eq!(row(&d, SRC_A, 3), None, "a member that left has no row");
        assert_eq!(row(&d, SRC_C, 0), Some(0));

        assert_eq!(row(&d, SRC_B, 2), Some(1));
        assert!(d.close_by_src(SRC_B));
        assert_eq!(d.last_row.get(), 1, "the hint names the freed row");
        assert_eq!(row(&d, SRC_B, 3), None, "a freed row is not the hint's");
        assert_eq!(d.peer_index_by_src(SRC_B), None);
    }

    /// A released link frees each row a member stood in by the body a departure frees one by,
    /// its machine reused and back at `Free`, so the table renewed for the next session admits
    /// at those rows afresh: a new member at a former member's address is held under its own zid,
    /// its gates seeded from its own JOIN and no patch level carried over. Turned red by a release
    /// that leaves a row's machine where it was (`PeerSlot::leave`'s events), its columns
    /// (`PeerCommon::clear`), or a standing row unfreed (`session_duties`).
    #[test]
    fn a_released_link_frees_each_row_for_the_next_sessions_members() {
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        for sn in 0..4 {
            assert_eq!(
                d.admit_member_head(SRC_A, frame_head(true, sn), 0)
                    .verdict(),
                Some(RxAdmit::Accept)
            );
        }
        #[cfg(feature = "reassembly")]
        {
            let patched = announce(&mut d, ZID_A, SRC_A, crate::extpatch::CURRENT_PATCH);
            assert_eq!(patched, JoinOutcome::Refreshed);
            assert!(d.peer_honours_fragment_markers(0));
        }

        d.renew(MulticastConfig::new(5_000));
        assert_eq!(d.active_peers(), 0);
        for peer in d.peers.iter() {
            assert!(peer.is_free());
            assert_eq!(peer.engine.get_current_state(), MulticastPeerState::Free);
            assert!(peer.take_duties().is_empty(), "no duty is left owed");
        }

        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        let at_100 = JoinBaseline {
            next_sn_reliable: 100,
            next_sn_best_effort: 100,
            ..sn0()
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_B, at_100, 0),
            JoinOutcome::Admitted
        );
        assert_eq!(d.peer_index_by_src(SRC_B), Some(0));
        assert_eq!(d.peer_state_by_src(SRC_B), Some(MulticastPeerState::Active));
        assert_eq!(d.peer_zid_by_src(SRC_B), Some(&[0xAA; 16][..]));
        assert_eq!(
            d.admit_member_head(SRC_B, frame_head(true, 100), 0)
                .verdict(),
            Some(RxAdmit::Accept)
        );
        #[cfg(feature = "reassembly")]
        assert!(!d.peer_honours_fragment_markers(0));
        assert_eq!(d.ingest_join(ZID_C, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.peer_index_by_src(SRC_A), Some(1));
    }

    /// The members a session held as its link was let go of are known as they are met by the
    /// group's next session, those of rows added past the fixed ones too, and a member that had
    /// closed is not: an added row stays for the one it remembers, and goes with a release that finds it
    /// remembering none. The CONTROL is the first session's admissions. Turned red by a release that
    /// remembers nobody (`MulticastDispatcher::session_duties`), that sheds a row that does as its link
    /// is lost, or keeps one as it is stopped.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_members_of_a_released_link_return_in_the_next_session() {
        let config = || MulticastConfig::new(5_000).with_max_sessions(Some(3));
        let mut d = running_growing::<1>(config());
        let returned = |d: &mut MulticastDispatcher<1, GrowingTable>, zid, src| {
            assert_eq!(d.ingest_join(zid, src, sn0(), 0), JoinOutcome::Admitted);
            d.returned_at(d.row_of(src).expect("the member stands"))
        };
        let next_session = |d: &mut MulticastDispatcher<1, GrowingTable>, rows| {
            assert_eq!(d.notify_link_lost(), RELEASE_LINK);
            assert_eq!(d.peers.len(), rows, "the rows that remember one");
            d.renew(config());
            assert_eq!(d.create(), OPEN_LINK);
            assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        };
        assert!(!returned(&mut d, ZID_A, SRC_A), "CONTROL: met first");
        assert!(!returned(&mut d, ZID_B, SRC_B), "CONTROL: met first");
        next_session(&mut d, 2);
        assert!(returned(&mut d, ZID_A, SRC_A), "of the fixed row");
        assert!(returned(&mut d, ZID_B, SRC_B), "of a grown row");
        assert!(d.goes_on(), "in the life it was in");
        assert!(d.close_by_src_with(SRC_B, |_| {}));
        next_session(&mut d, 1);
        assert!(returned(&mut d, ZID_A, SRC_A), "again");
        assert!(!returned(&mut d, ZID_B, SRC_B), "it had said that it goes");
        assert_eq!(d.stop(), RELEASE_LINK);
        assert_eq!(d.peers.len(), 1, "no added row outlives a session stopped");
        d.renew(config());
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert!(returned(&mut d, ZID_B, SRC_B), "known by the count alone");
        assert!(!d.goes_on(), "and in no life it was in");
    }

    /// A member that stood as its session's link was let go of goes on in its life where the group's
    /// next session meets it at its address, numbering on: what its loss told gone is there again, and
    /// may be over only where it numbers past one this node did not hear. Met elsewhere nothing says
    /// that it goes on. It is asked for its tokens in each case. The CONTROL is what the first session
    /// heard of it. Turned red by a release that remembers its members at no address
    /// (`MulticastDispatcher::session_duties`).
    #[test]
    fn a_member_of_a_released_link_goes_on_in_its_life() {
        for (src, next, goes_on, lost) in [
            (SRC_A, 1, true, false),
            (SRC_A, 3, true, true),
            (SRC_B, 1, false, true),
        ] {
            let case = alloc::format!("at {src}, numbering on from {next}");
            let mut d = running_dispatcher::<2>(5_000);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            assert!(!d.goes_on(), "CONTROL: met first");
            let heard = d.admit_member_head(SRC_A, frame_head(true, 0), 1);
            assert_eq!(heard.verdict(), Some(RxAdmit::Accept));
            assert_eq!(d.notify_link_lost(), RELEASE_LINK);
            d.renew(MulticastConfig::new(5_000));
            assert_eq!(d.create(), OPEN_LINK);
            assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
            let states = JoinBaseline {
                next_sn_reliable: next,
                ..sn0()
            };
            assert_eq!(d.ingest_join(ZID_A, src, states, 2), JoinOutcome::Admitted);
            assert_eq!(d.goes_on(), goes_on, "{case}");
            let row = d.row_of(src).expect("the member stands");
            assert_eq!(d.may_have_said_at(row), lost, "{case}");
            assert!(d.asks_tokens_again(), "{case}");
        }
    }

    /// A node that may have said something of its tokens unheard is asked to say its own again, and the
    /// group for those that stand beside it, but where a JOIN stated that it had sent nothing and each
    /// frame since was heard: at one address more, or begun again at the one it had. Once one is lost,
    /// what it said is owed as any member's. Turned red by an ask for the tokens that stand at each node met
    /// (`MulticastDispatcher::asks_tokens_that_stand`).
    #[test]
    fn a_node_that_begins_is_asked_for_no_token_that_stands() {
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        for (src, next, stand) in [
            (SRC_B, 0, false),
            (SRC_B, 3, true),
            (SRC_A, 0, false),
            (SRC_A, 9, true),
        ] {
            let case = alloc::format!("at {src}, stating {next}");
            let mut d = running_dispatcher::<2>(5_000);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, at(0), 0), JoinOutcome::Admitted);
            for sent in 0..3 {
                let judged = d.admit_member_head(SRC_A, frame_head(true, sent), 1);
                assert_eq!(judged.verdict(), Some(RxAdmit::Accept), "{case}");
            }
            d.ingest_join(ZID_A, SRC_A, at(3), 2);
            assert!(!d.asks_tokens_again(), "CONTROL: heard whole, {case}");
            d.ingest_join(ZID_A, src, at(next), 3);
            assert!(d.asks_tokens_again(), "CONTROL: {case}");
            assert_eq!(d.asks_tokens_that_stand(), stand, "{case}");
            d.admit_member_head(src, frame_head(true, next), 4);
            d.ingest_join(ZID_A, src, at(next + 1), 5);
            assert_eq!(d.asks_tokens_that_stand(), stand, "heard since, {case}");
            d.ingest_join(ZID_A, src, at(next + 2), 6);
            assert!(d.asks_tokens_that_stand(), "one of them lost, {case}");
        }
    }

    /// What a member that came back says of its tokens unasked may be its answer to an ask made before
    /// it was met again, which this session did not count it among: it is said again until the answer to
    /// what it owes ends. The CONTROL is a member met first, whose own are news. Turned red by an ask
    /// that is known of those alone that stood as it was made
    /// (`MulticastDispatcher::says_tokens_again`).
    #[test]
    fn a_returned_member_says_its_tokens_again_until_its_answer_ends() {
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert!(!d.says_tokens_again(0), "CONTROL: met first");
        assert_eq!(d.sweep(100_000), 1, "its lease ran out");
        let met = d.ingest_join(ZID_A, SRC_A, sn0(), 100_000);
        assert_eq!(met, JoinOutcome::Admitted);
        let row = d.row_of(SRC_A).expect("the member stands");
        assert!(d.returned_at(row) && d.says_tokens_again(row));
        d.note_asked(false);
        assert!(d.says_tokens_again(row), "it has yet to answer");
        assert!(d.note_answered(row, OWN), "CONTROL: the whole of it");
        assert!(!d.says_tokens_again(row), "its answer is over");
    }

    /// A member let go of at its lease is known as it is met again, at whatever row and address,
    /// and once for each loss: a JOIN after its Close, or a node never held, returns no one. The
    /// CONTROL is the first admission. Turned red by a departure that remembers nothing
    /// (`PeerSlot::evict`), by one that remembers a member its Close took, or by a mark left on
    /// the row for the member after it.
    #[test]
    fn a_member_let_go_at_its_lease_is_known_as_it_returns_and_one_that_closed_is_not() {
        let mut d = running_dispatcher::<2>(5_000);
        let returned = |d: &MulticastDispatcher<2>, src| {
            d.returned_at(d.row_of(src).expect("the member stands"))
        };
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert!(!returned(&d, SRC_A), "CONTROL: met for the first time");
        assert_eq!(d.sweep(100_000), 1, "its lease ran out");
        assert!(!d.returned_at(0), "no member holds the row");
        assert_eq!(
            d.ingest_join(ZID_B, SRC_A, sn0(), 100_000),
            JoinOutcome::Admitted
        );
        assert!(!returned(&d, SRC_A), "another node at its address");
        assert_eq!(
            d.ingest_join(ZID_A, SRC_B, sn0(), 100_000),
            JoinOutcome::Admitted
        );
        assert!(returned(&d, SRC_B), "the member, at another address");
        assert!(d.close_by_src_with(SRC_B, |_| {}));
        assert_eq!(
            d.ingest_join(ZID_A, SRC_B, sn0(), 100_000),
            JoinOutcome::Admitted
        );
        assert!(!returned(&d, SRC_B), "it had said that it goes");
    }

    /// When `d` asks its group from `now_ms` on for `ms`, by the lease and at the JOINs its member at
    /// [`SRC_A`] says each second, `next` being the number they state: each ask made as it is due.
    fn asks_for(
        d: &mut MulticastDispatcher<2>,
        now_ms: &mut u64,
        ms: u64,
        next: u64,
    ) -> alloc::vec::Vec<u64> {
        let states = JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let mut asked = alloc::vec::Vec::new();
        for at in *now_ms + 1..=*now_ms + ms {
            if at % 1_000 == 0 {
                let met = d.ingest_join(ZID_A, SRC_A, states, at);
                assert_eq!(met, JoinOutcome::Refreshed);
            }
            if at >= d.join_due_ms() {
                d.note_joined(at, true);
            }
            if d.takes_ask(at, &ZID_B) && d.takes_overdue().unwrap_or(true) {
                d.note_asked(d.owes_tokens());
                asked.push(at - *now_ms);
            }
        }
        *now_ms += ms;
        asked
    }

    /// A session of whose members something is lost on and on asks them ever further apart, up to a beat
    /// of the lease, and one that lost nothing for a while asks at once again. Turned red by an ask at
    /// each loss (`NextAsk::pause_ms`), or by a pause that never ends (`NextAsk::rests`).
    #[test]
    fn a_group_is_asked_ever_further_apart_while_its_members_lose() {
        const LEASE_MS: u64 = 8_000;
        let mut d = running_dispatcher::<2>(LEASE_MS);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.sweep(100_000), 1, "its lease ran out");
        d.ingest_join(ZID_A, SRC_A, sn0(), 100_000);
        let mut asked = alloc::vec::Vec::new();
        for now_ms in 100_000..104_000 {
            d.wants_ask();
            if d.takes_ask(now_ms, &ZID_B) {
                d.note_asked(false);
                asked.push(now_ms);
            }
        }
        let apart: alloc::vec::Vec<u64> = asked.windows(2).map(|two| two[1] - two[0]).collect();
        assert_eq!(asked[0], 100_000, "the first at once");
        assert_eq!(apart, [62, 125, 250, 500, 1_000, 1_000, 1_000]);
        d.note_asked(false);
        for now_ms in 104_000..107_000 {
            assert!(!d.takes_ask(now_ms, &ZID_B), "CONTROL: none is wanted");
        }
        d.wants_ask();
        assert!(d.takes_ask(107_000, &ZID_B), "at once again");
    }

    /// A node that ended no answer to the ask of a subscriber for the tokens that stand is asked for
    /// them at the next beat of the lease, one met behind the ask made as the session joined too, and
    /// what it says then is no news. The CONTROLs are the nodes that ended each: asked no more. More
    /// asks than are told apart are held unanswered. Turned red by an ask nobody waits for
    /// (`NodeDebt::histories_asked`), by an answer that ends them all or none
    /// (`NodeDebt::history_answered`), by the asks a node is met behind left out (`JoinDebt::asked`),
    /// by an ask made again for no token (`NodeDebt::owes_tokens`), or by an answer read as news
    /// (`NodeDebt::asked_in_vain`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn a_node_that_ended_no_subscribers_ask_is_asked_at_the_next_beat() {
        const LEASE_MS: u64 = 8_000;
        for (stands, asks, ended) in [false, true].into_iter().flat_map(|stands| {
            [(1, 0), (1, 1), (2, 1), (2, 2), (3, 3), (9, 9)]
                .map(|(asks, ended)| (stands, asks, ended))
        }) {
            let case = alloc::format!("stands {stands}, {ended} of {asks}");
            let said = JoinBaseline {
                next_sn_reliable: 3,
                ..sn0()
            };
            let mut d = running_dispatcher::<2>(LEASE_MS);
            d.note_asked(false);
            if stands {
                d.ingest_join(ZID_A, SRC_A, said, 0);
                assert!(d.note_answered(0, OWN), "CONTROL: {case}");
                assert!(d.ends_ask(), "CONTROL: {case}");
                d.note_ask_ended();
                d.note_history_asked(0, asks);
            } else {
                d.note_history_asked(0, asks);
                assert!(!d.asked_tokens(), "none of the group's ask, {case}");
                d.ingest_join(ZID_A, SRC_A, said, 0);
                assert!(d.note_answered(0, OWN), "CONTROL: {case}");
            }
            for _ in 0..ended {
                d.note_history_answered(0);
            }
            assert!(!d.owes_tokens(), "not before the beat, {case}");
            let mut now_ms = 0;
            let asked = asks_for(&mut d, &mut now_ms, 2 * LEASE_MS / 8 - 1, 3);
            let again = asks != ended || asks > NodeDebt::HISTORIES - 1;
            assert_eq!(asked.len(), usize::from(again), "{asked:?}, {case}");
            assert_eq!(d.owes_tokens(), again, "till it is answered, {case}");
            assert!(!d.news_at(0), "{case}");
            assert_eq!(d.note_answered(0, OWN), again, "{case}");
            assert!(!d.owes_tokens(), "{case}");
            let more = asks_for(&mut d, &mut now_ms, 4 * LEASE_MS, 3);
            assert!(more.is_empty(), "{more:?}, {case}");
        }
    }

    /// The ask of another member is taken as this session's own where one is wanted, whose answer ends
    /// what is owed, and not where nothing is owed. An answer to an ask made ahead of the loss ends
    /// nothing. Turned red by one taken where nothing is owed
    /// (`MulticastDispatcher::takes_anothers`), or by an old answer read as whole
    /// (`NodeDebt::answered`).
    #[test]
    fn another_members_ask_is_taken_where_one_is_wanted() {
        let mut d = running_dispatcher::<2>(8_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert!(!d.takes_anothers(0, false), "nothing is owed");
        assert_eq!(d.sweep(100_000), 1, "its lease ran out");
        d.ingest_join(ZID_A, SRC_A, sn0(), 100_000);
        assert!(!d.note_answered(0, OWN), "of an ask made ahead of it");
        assert!(d.asks_returned() && !d.owes_tokens());
        assert!(d.takes_anothers(100_001, false));
        d.note_asked(false);
        assert!(!d.asks_returned(), "none of its own");
        assert!(!d.takes_ask(100_002, &ZID_B));
        assert!(d.note_answered(0, OWN), "CONTROL: the whole of it");
        assert!(
            !d.takes_anothers(100_003, false),
            "nothing is owed any more"
        );
    }

    /// An answer to another member's ask that left something out, which the member may have said ahead
    /// of the ask's hearing, ends nothing: the session's own ask leaves next, however often the others
    /// ask, and its answer ends what is owed. The CONTROLs are the same answer that left nothing out,
    /// which ends it, and another's ask taken anew after the session's own. Turned red by one that ends
    /// what is owed (`NodeDebt::answered`), or by another's ask taken in the place of the session's own
    /// (`MulticastDispatcher::takes_anothers`).
    #[test]
    fn anothers_answer_that_left_something_out_has_the_session_ask_by_itself() {
        for left in [false, true] {
            let mut d = running_dispatcher::<2>(8_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            assert_eq!(d.sweep(100_000), 1, "its lease ran out");
            d.ingest_join(ZID_A, SRC_A, sn0(), 100_000);
            assert!(d.takes_anothers(100_001, false), "CONTROL: wanted");
            d.note_asked(false);
            assert_eq!(d.note_answered(0, Some(|| left)), !left);
            assert_eq!(d.asks_returned(), left);
            if !left {
                assert!(
                    !d.takes_anothers(200_000, false),
                    "nothing is owed any more"
                );
                continue;
            }
            assert!(!d.takes_anothers(200_000, false), "its own is next");
            let mut now_ms = 200_000;
            while !d.takes_ask(now_ms, &ZID_B) {
                now_ms += 1;
                assert!(now_ms < 202_000, "within a beat of the lease or two");
            }
            d.note_asked(false);
            assert!(
                d.takes_anothers(now_ms + 8_000, false),
                "CONTROL: owed still"
            );
            d.note_asked(false);
            assert!(d.note_answered(0, OWN), "the whole of it");
        }
    }

    /// The asks of a session's group are named by whose they are, one after another by ids one after
    /// another, and no id an entity is numbered by is read as one. Turned red by a name with no part of
    /// the session's id (`group_ask_id`).
    #[test]
    fn an_ask_of_the_group_says_whose_it_is() {
        let [ours, theirs] = [ZID_A, ZID_B].map(|zid| group_ask_id(&zid, 5));
        assert_ne!(group_asker(ours.into()), None);
        assert_ne!(group_asker(ours.into()), group_asker(theirs.into()));
        assert_eq!(group_ask_id(&ZID_A, 6), ours + 1);
        let keys = [5, 6].map(|nth| keys_ask_id(group_ask_id(&ZID_A, nth)));
        assert!(keys
            .iter()
            .all(|keys| group_asker((*keys).into()).is_none()));
        assert!(
            keys[0] != keys[1] && keys[0] != keys_ask_id(theirs),
            "apart"
        );
        let entity = crate::wire_id::RequestNames::entities_from(ZID_A.as_slice(), 0);
        assert_eq!(group_asker(entity.into()), None, "an entity's");
        assert_eq!(group_asker(u64::MAX), None, "of no width an ask has");
    }

    /// A get goes behind a JOIN of the session's where a node that stands said nothing since one was asked
    /// 200 ms before or more, and the next only where twice as long went by, up to seven of them: however
    /// often it asks. A node heard since at any address it stands at is waited for no more, and one that
    /// ended never is. The CONTROL is that a get alone, and gets each answered, go behind none. Turned red
    /// by a silence read of each address (`MulticastDispatcher::asks_past`), or by a get that moves the
    /// time of the one unanswered on (`Unanswered::asked`).
    #[test]
    fn a_get_goes_behind_a_join_where_a_node_left_one_unanswered() {
        const LEASE_MS: u64 = 100_000;
        let mut d = running_dispatcher::<3>(LEASE_MS);
        for (zid, src) in [(ZID_A, SRC_A), (ZID_B, SRC_B)] {
            assert_eq!(d.ingest_join(zid, src, sn0(), 0), JoinOutcome::Admitted);
        }
        let heard = |d: &MulticastDispatcher<3>, src, now_ms| {
            let _ = d.admit_member_head(src, frame_head(true, 0), now_ms);
        };
        // Each answered by both.
        for now_ms in (1_000..5_000).step_by(50) {
            assert!(!d.asks_members(now_ms), "CONTROL: {now_ms}");
            heard(&d, SRC_A, now_ms + 1);
            heard(&d, SRC_B, now_ms + 1);
        }
        // From here on the second answers none.
        let mut behind = alloc::vec::Vec::new();
        for now_ms in (10_000..50_000).step_by(50) {
            if d.asks_members(now_ms) {
                behind.push(now_ms - 10_000);
            }
            heard(&d, SRC_A, now_ms + 1);
        }
        assert_eq!(behind, [200, 400, 800, 1_600, 3_200, 6_400, 12_800]);
        // It answers again, and then at another address alone.
        heard(&d, SRC_B, 50_000);
        assert!(!d.asks_members(50_000));
        assert_eq!(
            d.ingest_join(ZID_B, SRC_C, sn0(), 50_001),
            JoinOutcome::Admitted
        );
        for now_ms in (50_000..52_000).step_by(50) {
            assert!(!d.asks_members(now_ms), "at its other address: {now_ms}");
            heard(&d, SRC_A, now_ms + 1);
            heard(&d, SRC_C, now_ms + 1);
        }
        // Both are silent, and then both are over.
        assert!(!d.asks_members(53_000), "both answered those before");
        assert!(d.asks_members(53_200), "CONTROL: neither answers");
        d.sweep(2 * LEASE_MS);
        assert_eq!(d.active_peers(), 0, "CONTROL");
        for now_ms in [200_000, 201_000, 202_000] {
            assert!(!d.asks_members(now_ms), "no node stands");
        }
    }

    /// What a member that returned declared is asked for by the group's lease, and then
    /// [`ASK_APART_MS`] or a lease apart, twice that and four times it for as long as it stands, until
    /// its answer was heard to its end with nothing lost on its reliable channel since the ask; a hole
    /// in the other channel holds no declaration. The CONTROL is the ask at the return. Turned red by
    /// an answer with a hole taken as whole (`admit_head_of`), by a hole of before the ask held against it (`note_asked`), by an
    /// ask at each JOIN, or by a last one (`AskAgain::APART`).
    #[test]
    fn a_returned_member_is_asked_by_the_lease_until_its_whole_answer_was_heard() {
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert!(!d.asks_returned(), "one met for the first time");
        assert_eq!(d.sweep(100_000), 1, "its lease ran out");
        assert!(!d.asks_returned(), "no member stands there");
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 100_000),
            JoinOutcome::Admitted
        );
        assert!(d.asks_returned(), "CONTROL: asked at its return");
        d.note_asked(false);
        let mut now_ms = 100_000;
        // In eighths of the lease from the return on.
        let asked: alloc::vec::Vec<u64> = asks_for(&mut d, &mut now_ms, 50 * 5_000, 0)
            .iter()
            .map(|at| at / (5_000 / 8))
            .collect();
        let four_leases_apart = (63..50 * 8).step_by(4 * 8);
        let expected: alloc::vec::Vec<u64> = [1, 3, 5, 7, 15, 31]
            .into_iter()
            .chain(four_leases_apart)
            .collect();
        assert_eq!(asked, expected, "with no last one");
        assert!(!d.ends_ask(), "its answer is waited for on and on");

        assert!(!d.takes_ask(now_ms + 2_000, &ZID_B), "none is wanted");
        now_ms += 100_000;
        assert_eq!(d.sweep(now_ms), 1, "it is lost again");
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), now_ms),
            JoinOutcome::Admitted
        );
        let heard = |d: &MulticastDispatcher<2>, reliable, sn| {
            d.admit_member_head(SRC_A, frame_head(reliable, sn), 100_000)
                .verdict()
        };
        let gap = Some(RxAdmit::Gap { missing: 1 });
        d.note_asked(false);
        assert_eq!(heard(&d, true, 1), gap, "a frame before it was lost");
        assert!(!d.note_answered(0, OWN), "no whole answer");
        let again = asks_for(&mut d, &mut now_ms, 5_000 / 8 + 2, 2);
        assert_eq!(again.len(), 1, "asked for once more, a beat later");
        assert!(!d.ends_ask(), "its answer is waited for");
        assert_eq!(heard(&d, false, 1), gap, "none of the reliable ones");
        assert_eq!(heard(&d, true, 2), Some(RxAdmit::Accept));
        assert!(d.note_answered(0, OWN), "the whole of it");
        let more = asks_for(&mut d, &mut now_ms, 256_000, 3);
        assert!(more.is_empty(), "and heard whole then: {more:?}");
        assert!(d.ends_ask(), "the ask is to be ended");
        d.note_ask_ended();
        assert!(!d.ends_ask() && !d.asking(), "once");
        assert!(d.returned_at(0), "it stays the one that returned");
    }

    /// Frames of no member have the group asked as the time to answer a JOIN is over, and from there on a
    /// part of the lease apart, then a lease, however many the addresses: as soon again where a member was
    /// met meanwhile, or none came for two leases. Another member's ask is counted for this one's, and a
    /// table with no row left asks nothing. What a member declared is asked for when it is wanted,
    /// whatever time was drawn for those. The CONTROL is that without such a frame nothing is asked. Turned red by an ask each time a frame came (`JoinDebt::unmet_pause_ms`), by one that
    /// goes unmade as no member owes an answer (`MulticastDispatcher::takes_ask`), or by a time drawn for
    /// them that a wanted ask waits for (`NextAsk::wants`).
    #[test]
    fn frames_of_no_member_have_the_group_asked_further_apart_each_time() {
        const LEASE_MS: u64 = 8_000;
        /// When the group is asked from `from_ms` to `until_ms`, a frame coming all the while from one
        /// of `addresses`, or none.
        fn asked(
            d: &mut MulticastDispatcher<3>,
            (from_ms, until_ms): (u64, u64),
            addresses: &[SocketAddr],
        ) -> alloc::vec::Vec<u64> {
            let mut asked = alloc::vec::Vec::new();
            for (nth, now_ms) in (from_ms..until_ms).step_by(10).enumerate() {
                if let Some(at) = nth.checked_rem(addresses.len()) {
                    let judged = d.admit_member_head(addresses[at], frame_head(true, 0), now_ms);
                    assert_eq!(judged, HeadIngest::UnknownPeer);
                }
                if d.takes_ask(now_ms, &ZID_B) {
                    assert!(d.asks_unmet() && !d.ends_ask(), "it is yet to be made");
                    d.note_asked(false);
                    assert!(!d.asks_unmet() && d.ends_ask(), "no member owes an answer");
                    d.note_ask_ended();
                    asked.push(now_ms);
                }
            }
            asked
        }
        let d = || {
            let mut d = running_dispatcher::<3>(LEASE_MS);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            d.note_joined(0, true);
            d
        };
        let all = (100_000, 100_000 + 4 * LEASE_MS);
        assert_eq!(asked(&mut d(), all, &[]), [0; 0], "CONTROL");
        let apart = [100_100, 100_350, 102_350, 110_350, 118_350, 126_350];
        assert_eq!(asked(&mut d(), all, &[SRC_C]), apart);
        assert_eq!(asked(&mut d(), all, &[SRC_C, SRC_B]), apart, "of two");

        // One that is met has the next asked for at once, and so have two leases without one.
        let mut met = d();
        asked(&mut met, (100_000, 103_000), &[SRC_C]);
        met.ingest_join(ZID_C, SRC_C, sn0(), 103_000);
        met.note_joined(103_000, true);
        // Another stands, so the ask is drawn a little apart.
        let soon = asked(&mut met, (103_000, 103_200), &[SRC_B]);
        assert!(matches!(soon[..], [103_100..=103_110]), "met: {soon:?}");
        let mut rests = d();
        asked(&mut rests, (100_000, 103_000), &[SRC_C]);
        asked(&mut rests, (103_000, 119_000), &[]);
        let soon = (119_000, 119_200);
        assert_eq!(asked(&mut rests, soon, &[SRC_C]), [119_100], "rested");

        // Another member's ask is this one's.
        let mut others = d();
        assert_eq!(asked(&mut others, (100_000, 100_100), &[SRC_C]), [0; 0]);
        assert!(
            !others.takes_anothers(100_095, true),
            "it ends nothing owed"
        );
        let next = (100_100, 102_000);
        assert_eq!(asked(&mut others, next, &[SRC_C]), [100_350], "another's");

        // What a member declared waits for no time drawn for those.
        let mut wanted = d();
        asked(&mut wanted, (100_000, 103_000), &[SRC_C]);
        let lost = JoinBaseline {
            next_sn_reliable: 4,
            ..sn0()
        };
        wanted.ingest_join(ZID_A, SRC_A, lost, 103_000);
        assert!(wanted.asks_returned(), "CONTROL: it lost what came before");
        assert!(wanted.join_due_ms() <= 103_000, "at once");

        let mut full = running_dispatcher::<1>(LEASE_MS);
        full.ingest_join(ZID_A, SRC_A, sn0(), 0);
        full.note_joined(0, true);
        full.admit_member_head(SRC_C, frame_head(true, 0), 100_000);
        for now_ms in (100_000..101_000).step_by(10) {
            assert!(!full.takes_ask(now_ms, &ZID_B), "no row for it");
        }
    }

    /// A member that ends no answer, asked four leases apart by now, is asked by the beats of a lease
    /// again as another is met that had spoken before, as something of its own is lost, as it begins
    /// again, and as a subscriber of this session asks for the tokens that stand. The CONTROL is the
    /// member of whom nothing is new. Turned red by asks that stay as far apart as they were
    /// (`AskAgain::asks`, `MulticastDispatcher::histories_asked`), or by ones that go no further
    /// apart than a lease (`AskAgain::joined`).
    #[test]
    fn a_silent_member_is_asked_by_the_beats_again_where_something_is_new() {
        const LEASE_MS: u64 = 8_000;
        const BEAT_MS: u64 = LEASE_MS / 8;
        const SAID: u64 = 5;
        type Event = fn(&mut MulticastDispatcher<2>, u64);
        fn said() -> JoinBaseline {
            JoinBaseline {
                next_sn_reliable: SAID,
                ..sn0()
            }
        }
        let nothing: Event = |_, _| {};
        let another: Event = |d, now_ms| {
            let met = d.ingest_join(ZID_C, SRC_C, said(), now_ms);
            assert_eq!(met, JoinOutcome::Admitted);
        };
        #[cfg(feature = "liveliness-subscriber")]
        let subscriber: Event = |d, now_ms| d.note_history_asked(now_ms, 1);
        // What happens, and the number the member's JOINs state from there on.
        for (case, event, states, again) in [
            ("CONTROL: nothing", nothing, SAID, false),
            ("another is met", another, SAID, true),
            ("something is lost", nothing, SAID + 4, true),
            ("it begins again", nothing, 1, true),
            #[cfg(feature = "liveliness-subscriber")]
            ("a subscriber asks", subscriber, SAID, true),
        ] {
            let mut d = running_dispatcher::<2>(LEASE_MS);
            d.ingest_join(ZID_A, SRC_A, said(), 0);
            assert_eq!(d.sweep(100_000), 1, "its lease ran out");
            let mut now_ms = 100_000;
            d.ingest_join(ZID_A, SRC_A, said(), now_ms);
            assert!(d.asks_returned(), "asked at its return, {case}");
            d.note_asked(false);
            let asked: alloc::vec::Vec<u64> = asks_for(&mut d, &mut now_ms, 70 * BEAT_MS, SAID)
                .iter()
                .map(|at| at / BEAT_MS)
                .collect();
            assert_eq!(asked, [1, 3, 5, 7, 15, 31, 63], "{case}");
            event(&mut d, now_ms);
            let more = asks_for(&mut d, &mut now_ms, LEASE_MS, states);
            // One that begins again has the beats its life before had left to answer in.
            assert_eq!(more.len() >= 3, again, "{more:?}, {case}");
            assert!(again || more.is_empty(), "{more:?}, {case}");
        }
    }

    /// What was lost of a member since it was asked, which its answer to that ask brings none of, is
    /// asked for at the first of its JOINs a beat later, whenever the next ask by the lease is, and
    /// that one leaves as it was to, the time it has to answer no longer for it. The CONTROL is the
    /// member that lost nothing. Turned red by an ask that waits for the lease (`NodeDebt::join`), or by
    /// one that has the lease's begin again (`MulticastDispatcher::meet_join_seated`).
    #[test]
    fn what_is_lost_of_a_member_since_it_was_asked_is_asked_for_at_its_next_join() {
        // A JOIN comes each second, so one is heard between the first two asks by the lease.
        const LEASE_MS: u64 = 6_000;
        let by_the_lease = [1, 3, 5, 7, 15].as_slice();
        for (lost, expected) in [(false, by_the_lease), (true, &[1, 2, 3, 5, 7, 15])] {
            let mut d = running_dispatcher::<2>(LEASE_MS);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            d.sweep(100_000);
            let mut now_ms = 100_000;
            d.ingest_join(ZID_A, SRC_A, sn0(), now_ms);
            assert!(d.asks_returned());
            d.note_asked(false);
            let mut asked = asks_for(&mut d, &mut now_ms, 1_500, 0);
            let states = u64::from(lost);
            asked.extend(
                asks_for(&mut d, &mut now_ms, 14_000, states)
                    .iter()
                    .map(|at| at + 1_500),
            );
            asked.iter_mut().for_each(|at| *at /= LEASE_MS / 8);
            assert_eq!(asked, expected, "in eighths of the lease, {lost}");
        }
    }

    /// A member met again goes on in the life it was let go of in where it stands at the address it did
    /// and numbers on from what was heard of it, however much of it was lost since, and is met in its
    /// own row then: not one that numbers from before it, that stands elsewhere, or that said it
    /// goes. The CONTROL is the row each other takes, the first that is free. Turned red by a life told
    /// by the id alone (`PeerSlot::life_from`), or by the first free row for each
    /// (`MulticastDispatcher::takes_back`).
    #[test]
    fn a_member_met_again_goes_on_where_it_numbers_on_from_what_it_was_heard_to_send() {
        let next = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        for (src, sent, closes, goes_on) in [
            (SRC_A, 6, false, true),
            (SRC_A, 60, false, true),
            (SRC_A, 5, false, false),
            (SRC_A, 0, false, false),
            (SRC_C, 6, false, false),
            (SRC_A, 6, true, false),
        ] {
            let mut d = running_dispatcher::<4>(5_000);
            for (zid, at) in [(ZID_B, SRC_B), (ZID_A, SRC_A)] {
                let met = d.ingest_join(zid, at, next(5), 0);
                assert_eq!(met, JoinOutcome::Admitted);
                assert!(!d.goes_on(), "met for the first time");
            }
            d.admit_member_head(SRC_A, frame_head(true, 5), 0);
            assert!(d.close_by_src(SRC_B), "the first row is free");
            if closes {
                assert!(d.close_by_src(SRC_A));
            } else {
                assert_eq!(d.sweep(100_000), 1);
            }
            let met = d.ingest_join(ZID_A, src, next(sent), 100_000);
            assert_eq!(met, JoinOutcome::Admitted);
            assert_eq!(d.goes_on(), goes_on, "{src} {sent} {closes}");
            let row = usize::from(goes_on);
            assert_eq!(d.row_of(src), Some(row), "{src} {sent} {closes}");
        }
    }

    /// A member never met before is owed a JOIN at once, however lately the session's last left; one
    /// met again is owed one once that is [`JOIN_AGAIN_MS`] old; and none is owed one whose JOIN
    /// answers the one the session opened with, which a member that sent before said so soon; the
    /// holder is told of each. One that says its JOIN again is owed none, and one that opens its
    /// transport anew is. Turned red by a JOIN owed later to one never met, or at once to one met
    /// again (`JoinDebt::owe`), by an answer answered (`JoinDebt::answered_by`), or by a member
    /// told of once alone (`MulticastDispatcher::tells_owed_join`).
    #[test]
    fn a_member_met_is_owed_a_join_at_once_and_one_met_again_once_the_last_is_old_enough() {
        let next = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let mut d = running_dispatcher::<4>(60_000);
        d.note_joined(1_000, true);
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, next(3), 1_010),
            JoinOutcome::Admitted
        );
        assert_eq!(d.tells_owed_join(), None, "it answers the first");
        assert_eq!(d.join_due_ms(), u64::MAX);
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, next(0), 1_011),
            JoinOutcome::Admitted
        );
        assert_eq!(d.tells_owed_join(), Some(true));
        assert_eq!(d.tells_owed_join(), None, "once");
        assert_eq!(d.join_due_ms(), 0);
        assert!(d.take_owed_join());
        assert_eq!(d.join_due_ms(), u64::MAX, "taken");

        // It opens again where it was: heard once, then its numbers anew.
        let heard = d.admit_member_head(SRC_B, frame_head(true, 0), 1_012);
        assert_eq!(heard.verdict(), Some(RxAdmit::Accept));
        d.ingest_join(ZID_B, SRC_B, next(0), 1_012);
        assert_eq!(d.tells_owed_join(), Some(true), "a message takes it ahead");
        assert!(!d.take_owed_join(), "not yet");
        assert_eq!(d.join_due_ms(), 1_011 + JOIN_AGAIN_MS, "met again");
        d.note_joined(1_014, false);
        assert_eq!(d.join_due_ms(), 1_014 + 2 * JOIN_AGAIN_MS, "one met since");
        d.note_joined(1_024, true);
        assert_eq!(d.join_due_ms(), 0, "it is to be asked");
        d.note_asked(false);
        assert!(!d.owes_join() && d.join_due_ms() > 8_000, "an ask's alone");

        let again = d.ingest_join(ZID_B, SRC_B, next(0), 3_000);
        assert_eq!(again, JoinOutcome::Refreshed);
        assert!(!d.owes_join() && d.join_due_ms() > 8_000, "said again");
        let heard = d.admit_member_head(SRC_B, frame_head(true, 0), 3_000);
        assert_eq!(heard.verdict(), Some(RxAdmit::Accept));
        let anew = d.ingest_join(ZID_B, SRC_B, next(0), 3_010);
        assert_eq!(anew, JoinOutcome::Refreshed);
        assert_eq!(d.join_due_ms(), 0, "opened anew, long after the last");
        d.note_joined(3_010, false);
        assert_eq!(d.join_due_ms(), 0, "what is owed at once stays so");
        d.note_joined(3_010, true);
        let moved = d.ingest_join(ZID_B, SRC_C, next(0), 3_011);
        assert_eq!(moved, JoinOutcome::Admitted);
        assert_eq!(d.join_due_ms(), 0, "its id known, at a new address");
    }

    /// Nodes that open again and again at one address, under the id they had or another each time, or
    /// at two addresses under one id, are answered by JOINs twice as far apart at each, up to
    /// [`JOIN_APART_MS`], and a node never met before is answered at once beside them. After a while
    /// without an answer the next leaves at once, as does one behind a beacon, which holds none
    /// back; and what the session says takes each ahead, however lately the last left. Turned red by an
    /// interval that stays (`JoinDebt::widen`), one that stays wide (`JoinDebt::rest`), one that
    /// holds a new node back (`JoinDebt::owe`), or one no message takes ahead
    /// (`MulticastDispatcher::tells_owed_join`).
    #[test]
    fn nodes_that_open_again_and_again_are_answered_further_and_further_apart() {
        for renamed in [false, true] {
            let mut d = running_dispatcher::<4>(60_000);
            let mut now_ms = 10_000;
            d.note_joined(now_ms, true);
            let mut id = 1;
            let mut opens = |d: &mut MulticastDispatcher<4>, now_ms| {
                if renamed {
                    id = id % 100 + 1;
                }
                let zid = SessionZid::from_array([id; 16]);
                d.ingest_join(zid, SRC_A, sn0(), now_ms);
                d.admit_member_head(SRC_A, frame_head(true, 0), now_ms);
            };
            opens(&mut d, now_ms);
            assert_eq!(d.join_due_ms(), 0, "CONTROL: never met before");
            d.note_joined(now_ms, true);
            opens(&mut d, now_ms);
            let mut apart = std::vec::Vec::new();
            for _ in 0..7 {
                assert_eq!(d.tells_owed_join(), Some(true), "a put takes each ahead");
                let due_ms = d.join_due_ms();
                apart.push(due_ms - now_ms);
                now_ms = due_ms;
                d.note_joined(now_ms, true);
                opens(&mut d, now_ms);
            }
            assert_eq!(apart, [5, 10, 20, 40, 80, 100, 100], "{renamed}");
            assert_eq!(d.tells_owed_join(), Some(true), "a put takes it ahead");

            d.ingest_join(ZID_B, SRC_B, sn0(), now_ms + 1);
            assert_eq!(d.join_due_ms(), 0, "one never met");
            assert_eq!(d.tells_owed_join(), Some(true));
            opens(&mut d, now_ms + 2);
            assert_eq!(d.join_due_ms(), 0, "as soon beside it");
            now_ms += 2;
            d.note_joined(now_ms, true);

            opens(&mut d, now_ms);
            assert_eq!(d.join_due_ms(), now_ms + JOIN_APART_MS, "the storm goes on");
            d.note_joined(now_ms + JOIN_APART_MS, true);
            now_ms += 4 * JOIN_APART_MS;
            d.note_joined(now_ms, true);
            opens(&mut d, now_ms);
            assert_eq!(d.join_due_ms(), 0, "past the storm, right behind a beacon");
        }
    }

    /// A node of a group as its holder drives it: it says a JOIN at once where one is owed at once, at its
    /// time, and ahead of what it says where a member waits for one.
    struct Driven<const N: usize> {
        d: MulticastDispatcher<N>,
        zid: SessionZid,
        src: SocketAddr,
        /// The next number it sends.
        next: u64,
        /// Whether a member that was met waits for a JOIN.
        waits: bool,
        /// How many JOINs left for such a member, and how many more for an ask alone.
        joins: usize,
        asks: usize,
    }

    /// What a node says to the group: its JOIN or a frame, by its next number.
    #[derive(Clone, Copy)]
    struct Said {
        zid: SessionZid,
        src: SocketAddr,
        next: u64,
        joins: bool,
    }

    impl<const N: usize> Driven<N> {
        fn opens(node: u8, port: u16) -> Self {
            Self {
                d: running_dispatcher::<N>(10_000),
                zid: SessionZid::from_array([node; 16]),
                src: SocketAddr::from(([10, 0, 0, node], port)),
                next: 0,
                waits: false,
                joins: 0,
                asks: 0,
            }
        }

        fn says(&mut self, joins: bool) -> Said {
            let (zid, src, next) = (self.zid, self.src, self.next);
            self.next += u64::from(!joins);
            Said {
                zid,
                src,
                next,
                joins,
            }
        }

        fn says_join(&mut self, now_ms: u64) -> Said {
            if core::mem::take(&mut self.waits) {
                self.joins += 1;
            } else {
                self.asks += 1;
            }
            self.d.note_joined(now_ms, true);
            self.says(true)
        }

        /// The JOIN it says ahead of a message.
        fn ahead(&mut self, now_ms: u64) -> Option<Said> {
            self.waits.then(|| self.says_join(now_ms))
        }

        /// The JOIN it says at its time.
        fn due(&mut self, now_ms: u64) -> Option<Said> {
            let due = self.d.owes_join() && now_ms >= self.d.join_due_ms();
            due.then(|| self.says_join(now_ms))
        }

        /// The JOIN it answers `said` with at once.
        fn hears(&mut self, said: Said, now_ms: u64) -> Option<Said> {
            if !said.joins {
                self.d
                    .admit_member_head(said.src, frame_head(true, said.next), now_ms);
                return None;
            }
            let states = JoinBaseline {
                next_sn_reliable: said.next,
                next_sn_best_effort: said.next,
                lease_ms: 10_000,
                ..sn0()
            };
            self.d.ingest_join(said.zid, said.src, states, now_ms);
            self.waits |= self.d.tells_owed_join() == Some(true);
            self.d.take_owed_join().then(|| self.says_join(now_ms))
        }
    }

    /// Two nodes that open anew, at their address or at another, speak, beacon, and lose or overtake
    /// each other's words in every way of five such steps say no JOIN without end to each other: each
    /// JOIN on its way, or a member waits for, has three at the most come of it, as a life of a node
    /// meets one of the other's once. The longest is of a JOIN of a life that is over, whose answer the
    /// life since hears of a node it knows nothing of, and answers, which the other hears of a life it
    /// knows nothing of, and answers.
    /// The CONTROL is that some way has them answer. Turned red by a JOIN owed to a member known
    /// already (`MulticastDispatcher::meet_join_seated`).
    #[test]
    fn two_nodes_answer_no_join_of_each_other_without_end() {
        const STEPS: u32 = 5;
        /// Each of both: open at the address, or at another, speak, beacon; then of the words on their
        /// way: the first comes, is lost, or is overtaken by the one behind it.
        const DOES: usize = 11;
        let mut answered = 0;
        for way in 0..DOES.pow(STEPS) {
            let mut nodes = [Driven::<4>::opens(1, 1), Driven::<4>::opens(2, 1)];
            let mut words = std::collections::VecDeque::new();
            let mut now_ms = 1_000;
            for (at, node) in nodes.iter_mut().enumerate() {
                words.push_back((1 - at, node.says_join(now_ms)));
            }
            let comes = |nodes: &mut [Driven<4>; 2],
                         words: &mut std::collections::VecDeque<(usize, Said)>,
                         now_ms| {
                if let Some((to, said)) = words.pop_front() {
                    let answer = nodes[to].hears(said, now_ms);
                    words.extend(answer.map(|said| (1 - to, said)));
                }
            };
            while !words.is_empty() {
                comes(&mut nodes, &mut words, now_ms);
            }
            let mut rest = way;
            for _ in 0..STEPS {
                now_ms += 1;
                let (does, at) = (rest % DOES, rest % DOES % 2);
                rest /= DOES;
                match does {
                    0..4 => {
                        let port = nodes[at].src.port();
                        let port = if does < 2 { port } else { port + 1 };
                        let node = u8::try_from(at + 1).expect("one of two");
                        nodes[at] = Driven::opens(node, port);
                        let said = nodes[at].says_join(now_ms);
                        words.push_back((1 - at, said));
                    }
                    4..6 => {
                        let ahead = nodes[at].ahead(now_ms);
                        words.extend(ahead.map(|said| (1 - at, said)));
                        let said = nodes[at].says(false);
                        words.push_back((1 - at, said));
                    }
                    6..8 => {
                        let said = nodes[at].says_join(now_ms);
                        words.push_back((1 - at, said));
                    }
                    8 => comes(&mut nodes, &mut words, now_ms),
                    9 => drop(words.pop_front()),
                    _ if words.len() > 1 => words.swap(0, 1),
                    _ => {}
                }
            }
            let said = |nodes: &[Driven<4>; 2]| nodes[0].joins + nodes[1].joins;
            let before = said(&nodes);
            let waits = nodes.iter().filter(|node| node.waits).count();
            let on_their_way = words.iter().filter(|(_, said)| said.joins).count();
            let mut last_ms = now_ms;
            // Twice the time the widest of the debts waits.
            for _ in 0..2 * JOIN_APART_MS {
                let before = said(&nodes);
                let mut turns = 0;
                while !words.is_empty() {
                    comes(&mut nodes, &mut words, now_ms);
                    turns += 1;
                    assert!(turns < 64, "way {way}");
                }
                now_ms += 1;
                for (at, node) in nodes.iter_mut().enumerate() {
                    words.extend(node.due(now_ms).map(|said| (1 - at, said)));
                }
                if said(&nodes) != before {
                    last_ms = now_ms;
                }
            }
            let answers = said(&nodes) - before;
            assert!(
                answers <= 3 * (on_their_way + waits),
                "way {way}: {answers}"
            );
            assert!(
                now_ms - last_ms > JOIN_APART_MS / 2 && words.is_empty(),
                "way {way}: the last a while before the end"
            );
            assert!(!nodes.iter().any(|node| node.waits), "way {way}");
            answered += answers;
        }
        assert!(answered > 0, "CONTROL");
    }

    /// The JOINs of a group beside nodes that each open anew fifty times a second, at another address
    /// each time: a member answers each at once while it has one of [`JOIN_SOON_MOST`] left, one
    /// given back each [`JOIN_SOON_BACK_MS`], so past them it says no more than that rate beside one
    /// an interval of [`JOIN_APART_MS`] and one for each message, and never more than there were
    /// openings. The CONTROL is that they answer at all. Turned red by one at once for each opening
    /// with no bound (`JoinDebt::owe`), or by a member that answers the JOIN of another it knows
    /// (`MulticastDispatcher::meet_join_seated`). Its counts are read with `--nocapture`.
    #[test]
    fn a_group_beside_nodes_that_open_all_the_while_says_few_joins() {
        const LASTS_MS: u64 = 3_000;
        const OPENS_MS: u64 = 20;
        for count in [8, 32, 100u8] {
            for openers in [1, 4u8] {
                for says_ms in [None, Some(100), Some(10)] {
                    let mut nodes: std::vec::Vec<_> = (1..=count)
                        .map(|node| std::boxed::Box::new(Driven::<128>::opens(node, 1)))
                        .collect();
                    let mut now_ms = 1_000;
                    let mut words: std::vec::Vec<(usize, Said)> = std::vec::Vec::new();
                    let carry = |nodes: &mut std::vec::Vec<std::boxed::Box<Driven<128>>>,
                                 words: &mut std::vec::Vec<(usize, Said)>,
                                 now_ms| {
                        while let Some((from, said)) = words.pop() {
                            for at in (0..nodes.len()).filter(|at| *at != from) {
                                let answer = nodes[at].hears(said, now_ms);
                                words.extend(answer.map(|said| (at, said)));
                            }
                        }
                    };
                    for at in 0..nodes.len() {
                        words.push((at, nodes[at].says_join(now_ms)));
                        carry(&mut nodes, &mut words, now_ms);
                    }
                    now_ms += 1_000;
                    let before: usize = nodes.iter().map(|node| node.joins).sum();
                    for ms in 0..LASTS_MS {
                        now_ms += 1;
                        for opener in 0..openers {
                            if ms % OPENS_MS != u64::from(opener) * OPENS_MS / u64::from(openers) {
                                continue;
                            }
                            let port = 2 + u16::try_from(ms / OPENS_MS).expect("a few");
                            let said = Driven::<4>::opens(200 + opener, port).says(true);
                            words.push((usize::MAX, said));
                        }
                        carry(&mut nodes, &mut words, now_ms);
                        for (at, node) in nodes.iter_mut().enumerate() {
                            words.extend(node.due(now_ms).map(|said| (at, said)));
                            let says = says_ms.is_some_and(|says_ms| {
                                ms % says_ms == u64::try_from(at).expect("few") % says_ms
                            });
                            if says {
                                words.extend(node.ahead(now_ms).map(|said| (at, said)));
                                // Read by none here: what is counted is the JOINs.
                                let _ = node.says(false);
                            }
                        }
                        carry(&mut nodes, &mut words, now_ms);
                    }
                    let joins = nodes.iter().map(|node| node.joins).sum::<usize>() - before;
                    let openings = usize::from(openers) * (LASTS_MS / OPENS_MS) as usize;
                    let each = joins.div_ceil(nodes.len());
                    std::println!(
                        "{count} members, {openers} that open, a message each {says_ms:?} ms: \
                         {joins} JOINs in {LASTS_MS} ms, {each} each, of {openings} openings"
                    );
                    let apart = (LASTS_MS / JOIN_APART_MS) as usize + 7;
                    let messages = says_ms.map_or(0, |says_ms| (LASTS_MS / says_ms) as usize);
                    let at_once = usize::from(JOIN_SOON_MOST)
                        + (LASTS_MS / u64::from(JOIN_SOON_BACK_MS)) as usize;
                    assert!(
                        each <= openings.min(at_once + apart + messages),
                        "{count} {openers} {says_ms:?}"
                    );
                    assert!(each >= apart / 2, "CONTROL: {each}");
                }
            }
        }
    }

    /// Nodes never met before that come without end, as programs started anew under another id and port
    /// do, are answered at once up to [`JOIN_SOON_MOST`] JOINs in a row, and past them as one met
    /// again is. The CONTROL is each of those. Turned red by a count that does not run
    /// (`JoinDebt::owe`).
    #[test]
    fn new_nodes_without_end_are_answered_further_apart_past_a_number_of_them() {
        let mut d = running_dispatcher::<4>(60_000);
        let mut now_ms = 10_000;
        d.note_joined(now_ms, true);
        let meets = |d: &mut MulticastDispatcher<4>, nth: u8, now_ms: u64| {
            let src = SocketAddr::from(([10, 0, 0, 9], 9_000 + u16::from(nth)));
            let met = d.ingest_join(SessionZid::from_array([nth; 16]), src, sn0(), now_ms);
            assert_eq!(met, JoinOutcome::Admitted);
            let due_ms = d.join_due_ms().max(now_ms);
            d.note_joined(due_ms, true);
            assert!(d.close_by_src(src));
            due_ms
        };
        for nth in 1..=JOIN_SOON_MOST {
            assert_eq!(meets(&mut d, nth, now_ms), now_ms, "CONTROL: {nth}");
        }
        let apart: std::vec::Vec<u64> = (1..=6)
            .map(|more| {
                let due_ms = meets(&mut d, JOIN_SOON_MOST + more, now_ms);
                let apart = due_ms - now_ms;
                now_ms = due_ms;
                apart
            })
            .collect();
        assert_eq!(apart, [5, 10, 20, 40, 80, 100]);
    }

    /// A node that opens its socket again and again under one id, each time at a port no member stood
    /// at, as zenoh-pico does some fifty times a second, is answered at once each time, far past
    /// [`JOIN_SOON_MOST`] openings. Those before stand as it opens, as they do for their leases, up to
    /// [`ADDRESSES_OF_A_NODE`], past which the one heard least lately makes room, which holds this one
    /// back no more. Turned red by such a node held back as one that opens again
    /// where it was (`MulticastDispatcher::meet_join_seated`), or by a budget none is given back to
    /// (`JoinDebt::give_back`).
    #[test]
    fn a_node_known_by_its_id_is_answered_at_once_at_each_new_address() {
        let mut d = running_dispatcher::<{ 2 * ADDRESSES_OF_A_NODE }>(60_000);
        let mut now_ms = 10_000;
        d.note_joined(now_ms, true);
        let at = |nth: u16| SocketAddr::from(([10, 0, 0, 9], 9_000 + nth));
        for nth in 0..400_u16 {
            now_ms += [19, 11, 31, 10, 22][usize::from(nth % 5)];
            let met = d.ingest_join(ZID_A, at(nth), sn0(), now_ms);
            assert_eq!(met, JoinOutcome::Admitted, "{nth}");
            assert_eq!(d.join_due_ms(), 0, "opening {nth}");
            d.note_joined(now_ms, true);
        }
        assert_eq!(
            d.active_peers(),
            ADDRESSES_OF_A_NODE,
            "CONTROL: its addresses"
        );
    }

    /// One node that opens again where it was, again and again, widens the one debt the session
    /// keeps for all of them; another that opens its socket again meanwhile, at a new port under its
    /// id, is answered at once all the same, and so is the first once it does. The CONTROL is the
    /// wait the debt is at. Turned red by a node at a new address held to that wait
    /// (`JoinDebt::owe`).
    #[test]
    fn a_node_at_a_new_address_is_answered_at_once_beside_one_opening_again_where_it_was() {
        let mut d = running_dispatcher::<8>(60_000);
        let mut now_ms = 10_000;
        d.note_joined(now_ms, true);
        d.ingest_join(ZID_B, SRC_B, sn0(), now_ms);
        d.note_joined(now_ms, true);
        let opens = |d: &mut MulticastDispatcher<8>, now_ms| {
            d.ingest_join(ZID_A, SRC_A, sn0(), now_ms);
            d.admit_member_head(SRC_A, frame_head(true, 0), now_ms);
        };
        opens(&mut d, now_ms);
        for _ in 0..6 {
            d.note_joined(d.join_due_ms().max(now_ms), true);
            now_ms += 20;
            opens(&mut d, now_ms);
        }
        assert!(d.join_due_ms() > now_ms, "CONTROL: it waits");
        d.ingest_join(ZID_B, SRC_C, sn0(), now_ms);
        assert_eq!(d.join_due_ms(), 0, "the second node, moved");
        d.note_joined(now_ms, true);
        let moved = SocketAddr::from(([10, 0, 0, 9], 9_999));
        d.ingest_join(ZID_A, moved, sn0(), now_ms + 1);
        assert_eq!(d.join_due_ms(), 0, "the first, moved");
    }

    /// Nodes never met before that come every millisecond, each under its own id and port, have no
    /// more JOINs than [`JOIN_SOON_MOST`] and one each [`JOIN_SOON_BACK_MS`] past them, beside the few
    /// of the widening interval. The CONTROL is that each is admitted and the count goes on. Turned red
    /// by a budget given back for less than that long, or by none kept.
    #[test]
    fn new_nodes_that_come_without_end_have_no_more_joins_than_the_rate_allows() {
        const LASTS_MS: u64 = 3_000;
        let mut d = running_dispatcher::<4>(60_000);
        let start_ms = 10_000;
        d.note_joined(start_ms, true);
        let mut joins = 0;
        for nth in 0..LASTS_MS as u16 {
            let now_ms = start_ms + 1 + u64::from(nth);
            let src = SocketAddr::from(([10, 0, 1, 1], 1_000 + nth));
            let mut id = [0x5A; 16];
            id[..2].copy_from_slice(&nth.to_le_bytes());
            let met = d.ingest_join(SessionZid::from_array(id), src, sn0(), now_ms);
            assert_eq!(met, JoinOutcome::Admitted, "{nth}");
            if d.join_due_ms() <= now_ms {
                d.note_joined(now_ms, true);
                joins += 1;
            }
            assert!(d.close_by_src(src));
        }
        let most = u64::from(JOIN_SOON_MOST);
        let refilled = LASTS_MS / u64::from(JOIN_SOON_BACK_MS);
        assert!(
            (most + refilled - most / 2..=most + refilled + LASTS_MS / JOIN_APART_MS)
                .contains(&joins),
            "{joins} JOINs"
        );
    }

    /// A member that begins again at its address, which its JOIN says by a number no higher than its
    /// JOIN before it stated and heard already, is asked for what it declares behind the JOIN it is
    /// owed, and not for its tokens, and at no JOIN of its own. The CONTROLs are JOINs that go on from
    /// what was heard, over the end of the ring too, and one that arrives behind a frame it was sent
    /// ahead of, none of which owes anything. Said once more, that last one states no more than the
    /// JOIN before it, behind what was heard: a member that goes on states the next number by then.
    /// Turned red by a JOIN read by what was heard alone (`PeerSlot::life`), or by an ask at the very
    /// JOIN (`NodeDebt::began_again`).
    #[test]
    fn a_member_that_begins_again_at_its_address_is_asked_what_it_declares() {
        const RING: u64 = 0x7F;
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            sn_res: 0,
            ..sn0()
        };
        for (first, heard, next, again, restated) in [
            (0, 3, 0, true, true),
            (5, 2, 5, true, true),
            (RING - 1, 4, RING - 1, true, true),
            (40, 3, 7, true, true),
            (0, 3, 3, false, false),
            (RING - 1, 4, 2, false, false),
            (0, 0, 0, false, false),
            (0, 3, 2, false, true),
            (RING - 1, 4, 1, false, true),
        ] {
            let case = alloc::format!("{first} and {heard} more, then {next}");
            let mut d = running_dispatcher::<2>(5_000);
            let met = d.ingest_join(ZID_A, SRC_A, at(first), 0);
            assert_eq!(met, JoinOutcome::Admitted);
            for sent in 0..heard {
                let head = frame_head(true, (first + sent) & RING);
                let judged = d.admit_member_head(SRC_A, head, 10).verdict();
                assert_eq!(judged, Some(RxAdmit::Accept), "{case}");
            }
            d.note_asked(false);
            let mut join = |next, now| {
                let met = d.ingest_join(ZID_A, SRC_A, at(next), now);
                assert_eq!(met, JoinOutcome::Refreshed);
                (d.asks_returned(), !d.ends_ask(), d.owes_tokens())
            };
            assert_eq!(join(next, 1_000), (false, again, false), "{case}");
            assert_eq!(
                join(next, 1_001),
                (false, restated, false),
                "met again, {case}"
            );
            assert_eq!(join(next, 3_000), (false, restated, false), "{case}");
            d.note_asked(false);
            assert_eq!(d.note_answered(0, OWN), restated, "{case}");
            assert!(!d.owes_tokens(), "{case}");
        }
    }

    /// A JOIN that comes behind the frames it was sent ahead of, however many, asks nothing of its
    /// member, owes it no JOIN and moves none of its numbers back: the frame after them is the next.
    /// Turned red by the numbers of such a JOIN seeded back (`PeerSlot::seed_from_join`).
    #[test]
    fn a_join_behind_the_frames_it_was_sent_ahead_of_moves_no_number_back() {
        for behind in [1, 2, 5] {
            let mut d = running_dispatcher::<2>(5_000);
            let join = |d: &mut MulticastDispatcher<2>, next, now| {
                let baseline = JoinBaseline {
                    next_sn_reliable: next,
                    next_sn_best_effort: next,
                    ..sn0()
                };
                d.ingest_join(ZID_A, SRC_A, baseline, now);
                (d.asks_returned(), d.take_owed_join())
            };
            assert_eq!(join(&mut d, 0, 0), (false, true), "it is met");
            d.note_joined(0, true);
            let mut sent = 0;
            for beat in 1..8 {
                for _ in 0..behind + 3 {
                    for reliable in [true, false] {
                        let head = frame_head(reliable, sent);
                        let judged = d.admit_member_head(SRC_A, head, beat * 1_000).verdict();
                        assert_eq!(judged, Some(RxAdmit::Accept), "{sent}, {behind} behind");
                    }
                    sent += 1;
                }
                let met = join(&mut d, sent - behind, beat * 1_000);
                assert_eq!(met, (false, false), "{sent}, {behind} behind");
            }
        }
    }

    /// A member whose JOIN states the number it sent last, as one that is sending may, is asked
    /// nothing at any of its JOINs and owed no JOIN for them, under either rule of a known member's
    /// JOIN. The CONTROL loses a number between. Turned red by such a JOIN read as a number back
    /// (`member_life`, `RxConduitWords::numbers_anew`), or by the number after it read as a loss
    /// (`RxConduitWords::seed_join`).
    #[test]
    fn a_member_that_states_the_number_it_sent_last_is_asked_nothing() {
        for (judges_rejoin, lost) in [(false, false), (false, true), (true, false)] {
            if judges_rejoin && !ZENOH_JOIN_RULE_BUILT {
                continue;
            }
            let mut d = running_dispatcher::<2>(5_000);
            let join = |d: &mut MulticastDispatcher<2>, next, now| {
                let baseline = JoinBaseline {
                    next_sn_reliable: next,
                    next_sn_best_effort: next,
                    ..sn0()
                };
                let join = heard(ZID_A, SRC_A, baseline, judges_rejoin, now);
                let _ = d.meet_join(join, |_, _| {});
                (d.asks_returned(), d.take_owed_join())
            };
            assert_eq!(join(&mut d, 550, 0), (false, true), "it is met");
            d.note_joined(0, true);
            for beat in 1..8 {
                let sent = 549 + 2 * beat;
                for (number, reliable) in [(1, true), (1, false), (0, true), (0, false)] {
                    let head = frame_head(reliable, sent - number);
                    let judged = d.admit_member_head(SRC_A, head, beat * 1_000).verdict();
                    assert_eq!(judged, Some(RxAdmit::Accept), "{sent} {judges_rejoin}");
                }
                let now = beat * 1_000;
                assert_eq!(join(&mut d, sent, now), (false, false), "{sent}");
                // Under zenoh's rule no JOIN restates the numbers, so one said twice is no other.
                if judges_rejoin {
                    assert_eq!(join(&mut d, sent, now + 900), (false, false), "{sent}");
                }
            }
            if lost {
                d.admit_member_head(SRC_A, frame_head(true, 565), 9_000);
                assert_eq!(join(&mut d, 565, 10_000), (true, false), "CONTROL");
            }
        }
    }

    /// The tokens of a member that stood before the session joined are asked for again where it is met
    /// behind a later ask, by a JOIN that states that it had sent something: what it answered by then
    /// was read by none. They are news to no subscriber that asked for no history. The CONTROLs are one
    /// that had sent nothing, and one met ahead of any later ask, whose answer is yet to come. Turned
    /// red by one of whom the ask says nothing of its tokens (`NodeDebt::new`).
    #[test]
    fn a_member_that_stood_met_behind_a_later_ask_is_asked_for_its_tokens() {
        for (sent, later) in [(20, true), (0, true), (20, false)] {
            let case = alloc::format!("sent {sent}, a later ask {later}");
            let mut d = running_dispatcher::<2>(8_000);
            d.note_asked(true);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            if later {
                d.note_asked(true);
            }
            assert!(!d.asks_tokens_again(), "CONTROL: {case}");
            let stands = JoinBaseline {
                next_sn_reliable: sent,
                ..sn0()
            };
            assert_eq!(
                d.ingest_join(ZID_B, SRC_B, stands, 5_000),
                JoinOutcome::Admitted
            );
            let row = d.row_of(SRC_B).expect("the member stands");
            let asks = sent != 0 && later;
            assert_eq!(d.may_have_said_at(row), asks, "{case}");
            assert_eq!(d.asks_tokens_again(), asks, "{case}");
            assert_eq!(d.asks_tokens_that_stand(), asks, "{case}");
            assert!(!d.news_at(row), "{case}");
        }
    }

    /// Tokens are asked for again of a member that may have said one of them unheard: one met again
    /// whose JOIN states a number past the next after the last heard of it, one of another life that
    /// had sent something by then, one met past the lease the session joined in by a JOIN that says as
    /// much, and one a number was lost of before it answered; and of one met again whose JOIN states
    /// that very number, which one begun again states too after as many datagrams. Those that stand are
    /// asked for of the first alone, once its answer showed that it reads no such ask, till it ended
    /// the next: it goes on in its life, by a number no further on than a silence bears. The CONTROLs
    /// are one that stood as the session joined, and one met late or begun again that had sent nothing.
    /// Turned red by a return read with no look at its number (`PeerSlot::life_from`), by a number near
    /// anywhere in its half of the ring (`member_life`), by another life asked for what
    /// stands (`NodeDebt::is_unread`), or by tokens asked for again of each member an answer is owed of
    /// (`NodeDebt::says_again`).
    #[test]
    fn tokens_are_asked_for_again_where_a_member_may_have_said_one_unheard() {
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        for sent in [0, 2] {
            let mut d = running_dispatcher::<2>(5_000);
            d.note_asked(false);
            let _ = d.ingest_join(ZID_A, SRC_A, at(sent), 0);
            assert!(!d.asks_tokens_again(), "CONTROL: it stood, sent {sent}");
            let _ = d.ingest_join(ZID_B, SRC_B, at(sent), 6_000);
            let row = d.row_of(SRC_B).expect("the member stands");
            assert_eq!(d.news_at(row), sent != 0, "sent {sent}");
            assert_eq!(d.asks_tokens_again(), sent != 0, "met late, sent {sent}");
            assert!(!d.owes_tokens(), "sent {sent}");
        }
        for (first, heard, back, owes, goes_on) in [
            (0, 3, 3, false, true),
            (0, 3, 4, true, true),
            (0, 0, 0, false, true),
            (0, 0, 1, true, true),
            (7, 2, 9, false, true),
            (7, 2, 0, false, false),
            (7, 2, 10, true, true),
            (7, 2, 8 + (1 << 16), true, true),
            (7, 2, 9 + (1 << 16), true, false),
            (7, 2, 100_000_000, true, false),
            (7, 2, 200_000_000, true, false),
        ] {
            let case = alloc::format!("{first} and {heard} heard, then {back}");
            let mut d = running_dispatcher::<2>(5_000);
            assert_eq!(
                d.ingest_join(ZID_A, SRC_A, at(first), 0),
                JoinOutcome::Admitted
            );
            for sent in 0..heard {
                let head = frame_head(true, first + sent);
                let judged = d.admit_member_head(SRC_A, head, 10).verdict();
                assert_eq!(judged, Some(RxAdmit::Accept), "{case}");
            }
            assert_eq!(d.sweep(100_000), 1, "its lease ran out");
            assert_eq!(
                d.ingest_join(ZID_A, SRC_A, at(back), 100_000),
                JoinOutcome::Admitted
            );
            assert_eq!(d.goes_on(), goes_on, "{case}");
            let row = d.row_of(SRC_A).expect("the member stands");
            assert!(d.asks_returned() && d.returned_at(row), "{case}");
            let asks = owes || goes_on;
            let again = (d.asks_tokens_again(), d.gapped_at(row));
            assert_eq!(again, (asks, owes), "{case}");
            assert!(!d.owes_tokens(), "{case}");
            d.note_asked(false);
            if asks {
                d.note_tokens_asked();
            }
            assert!(!d.asked_tokens(), "{case}");
            assert_eq!(
                d.asks_tokens_again(),
                asks,
                "asked again till answered, {case}"
            );
            if owes && goes_on && cfg!(feature = "liveliness-subscriber") {
                assert!(!d.note_answered(row, OWN), "it reads no such ask, {case}");
                assert!(d.owes_tokens(), "{case}");
                d.note_asked(true);
            }
            assert!(d.note_answered(row, OWN), "{case}");
            let owed = (d.asks_tokens_again(), d.owes_tokens());
            assert_eq!(owed, (false, false), "answered, {case}");
        }
        let mut d = running_dispatcher::<2>(5_000);
        let _ = d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.sweep(100_000), 1);
        let _ = d.ingest_join(ZID_A, SRC_A, sn0(), 100_000);
        assert!(!d.may_have_said_at(0), "CONTROL: nothing of it was lost");
        d.note_unread(0);
        assert!(d.may_have_said_at(0), "lost before it answered");
    }

    /// The answer to the ask for a member's tokens is what its end says it is: of a member that ended
    /// it the answer to the ask behind it is one of its tokens too, and of one that ended none, as a
    /// member that reads no such ask, it is not the whole, and the next is for the tokens that stand,
    /// whether or not a beat of the lease came ahead of that answer. One that ended such an answer once
    /// reads the ask: where it ends none again, the ask or its answer was lost, and the whole of what
    /// is owed is not said, to another member's ask either. What it declares is read as said again from
    /// the ask on to the end of the answer behind it alone. The CONTROLs are the ends of asks made
    /// without one for tokens. Turned red by a member that ends none read as one that lost it
    /// (`NodeDebt::lost_tokens`), by one that reads the ask forgotten with the next
    /// (`NodeDebt::asked`), by the beat that leaves the last ask's answer the whole
    /// (`NodeDebt::asked_in_vain`), or by an end of no ask noted (`NodeDebt::tokens_told`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn a_members_tokens_are_answered_for_by_the_end_of_their_own_ask() {
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, at(0), 0), JoinOutcome::Admitted);
        let (sent, now) = (core::cell::Cell::new(0), core::cell::Cell::new(0));
        // One number more of it is lost, and the group asked at its JOIN that says so.
        let asks_again = |d: &mut MulticastDispatcher<2>| {
            sent.set(sent.get() + 1);
            now.set(now.get() + 1_000);
            let met = d.ingest_join(ZID_A, SRC_A, at(sent.get()), now.get());
            assert_eq!(met, JoinOutcome::Refreshed);
            assert!(d.asks_returned() && d.asks_tokens_again(), "CONTROL: lost");
            d.note_asked(false);
            assert!(!d.says_tokens_again(0), "CONTROL: for none of its tokens");
            d.note_tokens_told(0);
            assert_eq!(d.told_tokens(0), TokensTold::Unknown, "of no ask");
            d.note_tokens_asked();
            assert!(d.says_tokens_again(0));
            assert_eq!(d.told_tokens(0), TokensTold::Unknown);
        };

        for beat in [false, true] {
            asks_again(&mut d);
            if beat {
                // Its answer comes behind the beat that has it asked again.
                d.peers[0].debt.asked_in_vain();
            }
            assert!(!d.note_answered(0, OWN), "it reads no such ask, {beat}");
            assert_eq!(d.told_tokens(0), TokensTold::Unknown, "{beat}");
            assert!(d.owes_tokens(), "{beat}");
            assert!(!d.says_tokens_again(0), "its answer is over, {beat}");
            d.note_asked(true);
            assert!(
                d.note_answered(0, OWN),
                "the whole of it, as it stands, {beat}"
            );
            assert!(!d.asks_tokens_again() && !d.owes_tokens(), "{beat}");
        }

        asks_again(&mut d);
        d.note_tokens_told(0);
        assert_eq!(d.told_tokens(0), TokensTold::Every);
        assert!(!d.says_tokens_again(0));
        assert!(d.note_answered(0, OWN), "the whole of it");
        assert_eq!(d.told_tokens(0), TokensTold::Every);
        assert!(!d.asks_tokens_again());

        for anothers in [false, true] {
            asks_again(&mut d);
            let whole = if anothers {
                d.note_answered(0, Some(|| false))
            } else {
                d.note_answered(0, OWN)
            };
            assert!(!whole, "it reads the ask, anothers {anothers}");
            assert!(d.asks_tokens_again());
            assert_eq!(d.told_tokens(0), TokensTold::Unknown);
            d.note_asked(false);
            d.note_tokens_asked();
            d.note_tokens_told(0);
            assert!(d.note_answered(0, OWN), "CONTROL: anothers {anothers}");
        }
        d.note_tokens_told(1);
        assert_eq!(d.told_tokens(1), TokensTold::Unknown, "none stands there");
    }

    /// The end of a member's answer to an ask for tokens is that of its own once it said one in answer to
    /// an ask, on the key asked for, and past a loss it goes on after; of one that never did it says
    /// nothing, whatever number it was met by; and it is that of every one where it ended its answer to the
    /// ask only a node that says them reads, which shows as much for the asks after it. Begun again, it is
    /// to show it anew. The CONTROLs are the answer to an ask for none, and a row no member stands in.
    /// Turned red by an end read alike of every member (`MulticastDispatcher::told_tokens`), by what one
    /// showed forgotten with its lease or kept for another life (`NodeDebt::shows_as`), or by the end of
    /// that ask taken for none (`NodeDebt::tokens_told`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn the_end_of_an_answer_is_that_of_the_tokens_of_a_member_that_says_them() {
        use TokensTold::{Asked, Every, Unknown};
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let told = |d: &MulticastDispatcher<2>, row| {
            d.note_asked(false);
            assert_ne!(d.told_tokens(row), Asked, "CONTROL: asked for none");
            d.note_asked(true);
            d.told_tokens(row)
        };
        for (first, by_end) in [(0, false), (7, false), (0, true), (7, true)] {
            let case = alloc::format!("met at {first}, by an end {by_end}");
            let mut d = running_dispatcher::<2>(5_000);
            let _ = d.ingest_join(ZID_A, SRC_A, at(first), 0);
            let _ = d.ingest_join(ZID_B, SRC_B, at(first), 0);
            let [says, silent] = [SRC_A, SRC_B].map(|src| d.row_of(src).expect("it stands"));
            assert_eq!(told(&d, says), Unknown, "{case}");
            if by_end {
                d.note_tokens_asked();
                d.note_tokens_told(says);
                assert_eq!(d.told_tokens(says), Every, "{case}");
            } else {
                d.note_said_in_answer(says);
            }
            assert_eq!(told(&d, says), Asked, "{case}");
            assert_eq!(told(&d, silent), Unknown, "{case}: the other");
            assert_eq!(d.sweep(100_000), 2, "their leases ran out");
            assert_eq!(told(&d, says), Unknown, "CONTROL: {case}: none stands");
            let _ = d.ingest_join(ZID_A, SRC_A, at(first + 1), 100_000);
            let _ = d.ingest_join(ZID_B, SRC_B, at(first + 1), 100_000);
            let back = [SRC_A, SRC_B].map(|src| d.row_of(src));
            assert_eq!(back, [Some(says), Some(silent)], "CONTROL: {case}");
            assert_eq!(told(&d, says), Asked, "{case}: it goes on");
            assert_eq!(told(&d, silent), Unknown, "{case}: the other goes on");
            let _ = d.ingest_join(ZID_A, SRC_A, at(first + 5), 101_000);
            let _ = d.ingest_join(ZID_A, SRC_A, at(0), 102_000);
            assert!(d.began_anew(), "CONTROL: {case}: another life");
            assert_eq!(told(&d, says), Unknown, "{case}: another life");
        }
    }

    /// Of a node at two addresses whose leases both ran out before the session's next step, the one it
    /// was heard at last is let go of last, whichever row it is in: the node is back there in its life.
    /// The CONTROL is the same with a step between the two. Turned red by addresses let go of in the
    /// order of their rows (`MulticastDispatcher::first_to_lapse`).
    #[test]
    fn a_nodes_addresses_lapse_in_the_order_it_was_heard_at_them() {
        for (last, beside, late) in [
            (SRC_A, SRC_B, true),
            (SRC_B, SRC_A, true),
            (SRC_A, SRC_B, false),
        ] {
            let case = alloc::format!("last at {last}, late {late}");
            let mut d = running_dispatcher::<2>(5_000);
            let _ = d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let _ = d.ingest_join(ZID_A, SRC_B, sn0(), 0);
            for (src, at_ms) in [(beside, 10), (last, 1_000)] {
                let heard = d.admit_member_head(src, frame_head(true, 0), at_ms);
                assert_eq!(heard.verdict(), Some(RxAdmit::Accept), "{case}");
            }
            if !late {
                assert_eq!(d.sweep(5_500), 1, "CONTROL: the first of the two");
                assert!(d.row_of(last).is_some(), "CONTROL");
            }
            assert_eq!(d.sweep(100_000), if late { 2 } else { 1 }, "{case}");
            let states = JoinBaseline {
                next_sn_reliable: 1,
                ..sn0()
            };
            let _ = d.ingest_join(ZID_A, last, states, 100_000);
            assert!(d.goes_on(), "{case}");
        }
    }

    /// A member met again at the address it stood at, by a number near the last heard of it on either
    /// side, is known to say its tokens as it is asked where it showed so before, though nothing says that
    /// it is in the life it was let go of in: a JOIN come late states a number behind. The CONTROLs are one
    /// met far from there, one that begins at 0, one met at another address, and one that showed nothing.
    /// Turned red by what it showed forgotten there, or read of any number (`PeerSlot::life_from`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn a_member_met_again_is_read_as_it_showed() {
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        for (showed, src, states, says) in [
            (true, SRC_A, 2, true),
            (true, SRC_A, 3, true),
            (true, SRC_A, 4, true),
            (true, SRC_A, 0, false),
            (true, SRC_A, 1 << 20, false),
            (true, SRC_B, 2, false),
            (false, SRC_A, 4, false),
        ] {
            let case = alloc::format!("showed {showed}, again at {states} from {src}");
            let mut d = running_dispatcher::<2>(5_000);
            let _ = d.ingest_join(ZID_A, SRC_A, at(0), 0);
            for sn in 0..=3 {
                let heard = d.admit_member_head(SRC_A, frame_head(true, sn), 1);
                assert_eq!(heard.verdict(), Some(RxAdmit::Accept));
            }
            if showed {
                d.note_said_in_answer(0);
            }
            assert_eq!(d.sweep(100_000), 1, "its lease ran out");
            let _ = d.ingest_join(ZID_A, src, at(states), 100_000);
            d.note_asked(true);
            let row = d.row_of(src).expect("it stands");
            let told = d.told_tokens(row) == TokensTold::Asked;
            assert_eq!(told, says, "{case}");
        }
    }

    /// A member met again in the life it was let go of in is held back from what its loss told gone where
    /// it sent what was not heard, till it answers, whether or not it is known to: the answer to an ask
    /// may be lost however often. The CONTROLs are one that sent nothing, and one of another life. Turned
    /// red by a member held back whatever its JOIN states, or by one known to answer that is not
    /// (`NodeDebt::is_held_back`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn a_member_met_again_is_held_back_by_what_was_not_heard_of_it() {
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        // Whether it answered the ask to say its tokens again, or said one in answer to any.
        for (states, (knows, says), held) in [
            (3, (false, false), false),
            (5, (false, false), true),
            (5, (true, false), true),
            (5, (false, true), true),
            (0, (false, false), false),
        ] {
            let case = alloc::format!("at {states}, knows {knows}, says {says}");
            let mut d = running_dispatcher::<2>(5_000);
            let _ = d.ingest_join(ZID_A, SRC_A, at(0), 0);
            let _ = d.ingest_join(ZID_A, SRC_A, at(3), 1_000);
            assert_eq!(
                d.next_due(0, TokenAct::TellAgain),
                None,
                "CONTROL: it stands, {case}"
            );
            assert!(d.may_have_said_at(0), "CONTROL: a loss, {case}");
            if says {
                d.note_said_in_answer(0);
            }
            if knows {
                d.note_asked(false);
                d.note_tokens_asked();
                d.note_tokens_told(0);
                assert!(d.note_answered(0, OWN), "CONTROL: {case}");
                assert!(!d.may_have_said_at(0), "answered, {case}");
            }
            assert_eq!(d.sweep(100_000), 1, "CONTROL: its lease ran out, {case}");
            assert_eq!(
                d.next_due(0, TokenAct::TellAgain),
                None,
                "none stands, {case}"
            );
            let _ = d.ingest_join(ZID_A, SRC_A, at(states), 100_000);
            assert_eq!(
                d.next_due(0, TokenAct::TellAgain),
                held.then_some(0),
                "{case}"
            );
            assert_eq!(d.next_due(1, TokenAct::TellAgain), None, "past it, {case}");
            if held {
                d.note_asked(false);
                d.note_tokens_asked();
                d.note_tokens_told(0);
                assert!(d.note_answered(0, OWN), "CONTROL: {case}");
                assert_eq!(
                    d.next_due(0, TokenAct::TellAgain),
                    None,
                    "it answered, {case}"
                );
            }
        }
    }

    /// The group is asked for the tokens that stand where a number of a member that stands was lost and it
    /// answers no ask to say them again, but not where the JOIN that says so is further on than a silence
    /// bears: another life of the member may count from there. The CONTROL is the ask to say them again. Turned
    /// red by a JOIN of any number read as the same life's (`PeerSlot::life`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn a_member_that_leaps_ahead_is_asked_for_no_token_that_stands() {
        for (states, leaps) in [(10, false), (100_000, true)] {
            let mut d = running_dispatcher::<2>(5_000);
            let _ = d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let sent = JoinBaseline {
                next_sn_reliable: states,
                ..sn0()
            };
            let _ = d.ingest_join(ZID_A, SRC_A, sent, 1_000);
            assert!(d.asks_tokens_again(), "CONTROL: {states}");
            d.note_asked(false);
            d.note_tokens_asked();
            assert_eq!(d.note_answered(0, OWN), leaps, "{states}");
            assert_eq!(d.owes_tokens(), !leaps, "{states}");
        }
    }

    /// What a life that is over said ends with that life's lease wherever the asks stand, begun again
    /// however late in it, and is let go of once: the walk of the leases tells it, and is due then. The
    /// CONTROLs are the millisecond before, and one that ended its answer, whose life before is over by
    /// that. Turned red by that end counted in beats of the asks (`Standing::former_ends`).
    #[test]
    fn a_life_that_is_over_ends_with_its_lease() {
        const HEARD_MS: u64 = 1_000;
        for (again_ms, answers) in [(1_100, false), (5_990, false), (5_990, true)] {
            let case = alloc::format!("again at {again_ms}, answers {answers}");
            let mut d = running_dispatcher::<2>(5_000);
            let at = |next| JoinBaseline {
                next_sn_reliable: next,
                ..sn0()
            };
            let _ = d.ingest_join(ZID_A, SRC_A, at(5), HEARD_MS);
            d.note_joined(HEARD_MS, true);
            let _ = d.ingest_join(ZID_A, SRC_A, at(0), again_ms);
            let lease_ms = sn0().lease_ms;
            let ends_ms = HEARD_MS + lease_ms + 1;
            assert!(d.first_lapse_ms() <= ends_ms, "{case}");
            if answers {
                d.note_asked(false);
                assert!(d.note_answered(0, OWN), "CONTROL: {case}");
            }
            assert_eq!(d.sweep(ends_ms - 1), 0, "it goes on, {case}");
            assert_eq!(d.next_due(0, TokenAct::EndFormer), None, "CONTROL: {case}");
            assert_eq!(d.sweep(ends_ms + 1), 0, "it goes on, {case}");
            let over = (!answers).then_some(0);
            assert_eq!(d.next_due(0, TokenAct::EndFormer), over, "{case}");
            assert_eq!(d.takes_overdue().is_some(), !answers, "{case}");
            assert_eq!(d.takes_overdue(), None, "told once, {case}");
        }
    }

    /// A JOIN that states its next numbers by priority, as a node of zenoh's rules with QoS does over a
    /// next number of 0, says so of what was sent before it by any of them. The CONTROL is one whose
    /// numbers are all the first. Turned red by the JOIN's own number read alone
    /// (`meet_join_seated`).
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_join_that_numbers_by_priority_says_what_was_sent_before_it() {
        for sent in [0, 9] {
            let mut d = running_dispatcher::<2>(5_000);
            d.note_asked(false);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            let mut sns = [crate::sn::MulticastRxPair::default(); crate::qos::Priority::NUM];
            sns[3].reliable = sn::from_wire(sent);
            let join = HeardJoin {
                terms: JoinTerms::Agreed {
                    baseline: sn0(),
                    qos_next_sns: Some(sns),
                },
                ..heard(ZID_B, SRC_B, sn0(), false, 6_000)
            };
            let met = d.meet_join(join, |_, _| {});
            assert_eq!(met.outcome, JoinOutcome::Admitted);
            assert_eq!(d.asks_returned(), sent != 0, "sent {sent}");
        }
    }

    /// The answer to an ask that is for the tokens too is whole at its one end, and what a loss after
    /// the ask left out keeps them owed. An end of an ask made before the member returned ends nothing.
    /// The CONTROL is the answer with nothing lost. Turned red by a member asked for its tokens no
    /// more once it was (`NodeDebt::may_have_said`).
    #[test]
    fn an_answer_is_whole_with_the_end_of_each_ask_for_tokens() {
        let gapped = JoinBaseline {
            next_sn_reliable: 5,
            ..sn0()
        };
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.sweep(100_000), 1);
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, gapped, 100_000),
            JoinOutcome::Admitted
        );
        assert!(!d.note_answered(0, OWN), "of an ask made ahead of it");
        d.note_asked(true);
        assert!(d.asking() && d.asked_tokens());
        d.note_unread(0);
        assert!(!d.note_answered(0, OWN), "something of it was lost");
        assert!(d.asks_tokens_again(), "by a member that answers");
        d.note_asked(true);
        assert!(d.note_answered(0, OWN), "CONTROL: the whole of it");
        assert!(!d.asks_tokens_again());
        d.note_ask_ended();
        assert!(!d.asking() && !d.asked_tokens());
    }

    /// A member that stands is asked for what it declares from its next JOIN on once a number of its
    /// reliable channel was lost, which a later frame says or the JOIN that states the next number
    /// alone; what it says in answer is news, and it is no member that returned. An ask made for
    /// another counts for it. The CONTROLs are a JOIN of the number heard and a hole in the other
    /// channel, neither of which asks. Turned red by a JOIN read without a look at its number
    /// (`meet_join_seated`), or by a loss read of a member an answer is owed of alone
    /// (`NodeDebt::lost`).
    #[test]
    fn a_member_a_number_was_lost_of_is_asked_from_its_next_join_on() {
        let at = |reliable| JoinBaseline {
            next_sn_reliable: reliable,
            ..sn0()
        };
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, at(0), 0), JoinOutcome::Admitted);
        let heard = |d: &MulticastDispatcher<2>, reliable, sn| {
            d.admit_member_head(SRC_A, frame_head(reliable, sn), 0)
                .verdict()
        };
        let now = core::cell::Cell::new(0);
        let join = |d: &mut MulticastDispatcher<2>, next| {
            now.set(now.get() + 1_000);
            assert_eq!(
                d.ingest_join(ZID_A, SRC_A, at(next), now.get()),
                JoinOutcome::Refreshed
            );
            d.asks_returned()
        };
        let gap = Some(RxAdmit::Gap { missing: 1 });
        assert_eq!(heard(&d, true, 0), Some(RxAdmit::Accept));
        assert_eq!(heard(&d, false, 1), gap);
        assert!(!join(&mut d, 1), "CONTROL: nothing of it is missing");
        assert!(!d.news_at(0));
        assert_eq!(heard(&d, true, 2), gap);
        assert!(!d.asks_returned(), "at its next JOIN");
        assert!(join(&mut d, 3), "a frame says so");
        assert!(d.news_at(0) && !d.returned_at(0));
        d.note_asked(false);
        assert_eq!(heard(&d, true, 3), Some(RxAdmit::Accept));
        assert!(d.note_answered(0, OWN));
        assert!(!join(&mut d, 4));
        assert!(join(&mut d, 5), "the JOIN alone says so");
        d.note_asked(false);
        assert!(d.note_answered(0, OWN));
        assert_eq!(heard(&d, true, 6), gap);
        d.note_asked(false);
        assert!(!join(&mut d, 7), "asked with another");
        assert!(d.note_answered(0, OWN));
    }

    /// A declaration by the number of a key nobody said is one lost: a member nothing is owed of is
    /// asked at its next JOIN, and an answer that holds one is not the whole of what is owed. The
    /// CONTROL is the same answer with none. Turned red by a declaration read past
    /// (`MulticastDispatcher::note_unread`).
    #[test]
    fn a_member_that_names_an_unknown_number_is_asked_again() {
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let join = |d: &mut MulticastDispatcher<2>, at| {
            assert_eq!(
                d.ingest_join(ZID_A, SRC_A, sn0(), at),
                JoinOutcome::Refreshed
            );
            d.asks_returned()
        };
        assert!(!join(&mut d, 1_000), "CONTROL: nothing is owed");
        d.note_unread(0);
        assert!(join(&mut d, 2_000));
        d.note_asked(false);
        d.note_unread(0);
        assert!(!d.note_answered(0, OWN), "no whole answer");
        d.note_asked(false);
        assert!(d.note_answered(0, OWN), "CONTROL: a whole one");
        d.note_unread(1);
        assert!(!join(&mut d, 10_000), "no member stands in that row");
    }

    /// A member met within the group's lease of the first, by a session that asked its group as it
    /// joined, is held to have stood before it: what it declared is owed and is no news, and it is
    /// asked again by the lease alone where it did not answer. The CONTROLs are the same member
    /// of a session that asked nothing, and one that comes after the lease. Turned red by a member
    /// met first owed nothing (`stood_before`).
    #[test]
    fn a_member_that_stood_before_the_session_joined_is_owed_an_answer() {
        let met = |asked: bool, at: u64| {
            let mut d = running_dispatcher::<2>(5_000);
            if asked {
                d.note_asked(false);
            }
            assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 1), JoinOutcome::Admitted);
            assert_eq!(d.note_answered(0, OWN), asked, "CONTROL: that one's");
            assert_eq!(
                d.ingest_join(ZID_A, SRC_A, sn0(), at),
                JoinOutcome::Admitted
            );
            let row = d.row_of(SRC_A).expect("the member stands");
            assert!(!d.asks_returned(), "none as it is met");
            assert!(!d.news_at(row) && !d.returned_at(row));
            let mut now_ms = at;
            let soon = asks_for(&mut d, &mut now_ms, 500, 0);
            assert!(soon.is_empty(), "its answer may be on its way");
            !asks_for(&mut d, &mut now_ms, 1_000, 0).is_empty()
        };
        assert!(met(true, 2));
        assert!(!met(false, 2), "CONTROL: nothing was asked");
        assert!(!met(true, 100_000), "CONTROL: it came later");
    }

    /// What a member that stood before the session joined answers is news once a number of it was
    /// lost, before it answered or after an answer with a hole in it, and it is asked once for it, at
    /// its next JOIN, as nothing the asks before it are answered with brings it. The CONTROLs are nothing lost, and a declaration by the number
    /// of a key it said before the session joined, which is none lost. Turned red by a loss that
    /// leaves what it answers a history's (`NodeDebt::lost`), or by a number unknown read as a loss
    /// (`MulticastDispatcher::note_unread`).
    #[test]
    fn what_a_member_that_stood_lost_is_news() {
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Then {
            Nothing,
            Unread,
            Lost,
            LostInAnswer,
        }
        let run = |then: Then| {
            let mut d = running_dispatcher::<2>(5_000);
            d.note_asked(false);
            let mut next = 1;
            let mut join = |d: &mut MulticastDispatcher<2>, at, lost: bool| {
                next += u64::from(lost);
                let says = JoinBaseline {
                    next_sn_reliable: next,
                    ..sn0()
                };
                let _ = d.ingest_join(ZID_A, SRC_A, says, at);
                d.asks_returned()
            };
            assert!(!join(&mut d, 0, false));
            match then {
                Then::Nothing => {}
                Then::Unread => d.note_unread(0),
                Then::Lost => {
                    let _ = join(&mut d, 1, true);
                }
                Then::LostInAnswer => {
                    d.note_unread(0);
                    assert!(!d.note_answered(0, OWN));
                    assert!(!d.news_at(0), "CONTROL");
                    let _ = join(&mut d, 1, true);
                }
            }
            let news = d.news_at(0);
            let mut asks = 0;
            for beat in 1..=30_u64 {
                if join(&mut d, beat * 1_000, false) {
                    d.note_asked(false);
                    asks += 1;
                }
            }
            (news, asks)
        };
        let stood = run(Then::Nothing);
        assert_eq!(stood, (false, 0), "CONTROL: no news, asked by the lease");
        for (then, told) in [
            (Then::Unread, false),
            (Then::Lost, true),
            (Then::LostInAnswer, true),
        ] {
            assert_eq!(run(then), (told, 1), "{then:?}");
        }
    }

    /// A node met at another address while it stands at one is a member at each: what it declares is
    /// asked for as it is met there, and its tokens never. The address it left lapses at its own lease, and what it declared there goes on at the
    /// other, where it is asked for again, also of a node that said there all it declares: it may have
    /// said a token at the first since. That ask goes behind a JOIN owed for it alone, soon after the
    /// last, and an answer to one made before it ends nothing. The CONTROL is a node met at one
    /// address, whose going leaves no heir. Turned red by what goes on nowhere
    /// (`MulticastDispatcher::heir_of`), by what went over asked for at the member's next JOIN
    /// (`MulticastDispatcher::note_handed_on`).
    #[test]
    fn what_a_node_declared_goes_on_at_the_address_it_has_yet_to_answer_at() {
        let lease_ms = sn0().lease_ms;
        for answers in [true, false] {
            let mut d = running_dispatcher::<3>(lease_ms);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            assert_eq!(d.row_beside(0, None), None, "CONTROL");
            assert!(!d.asks_returned(), "CONTROL: it stands at one address");
            let zid = *d.member_zid_at(0).flatten().expect("the member's zid");
            assert_eq!(d.heir_of(&zid), Some(0), "CONTROL: its one address");
            let met = d.ingest_join(ZID_A, SRC_B, sn0(), lease_ms);
            assert_eq!(met, JoinOutcome::Admitted);
            assert_eq!(
                (d.row_beside(0, None), d.row_beside(1, None)),
                (Some(1), Some(0))
            );
            assert!(d.asks_returned() && !d.owes_tokens());
            d.note_asked(false);
            if answers {
                assert!(d.note_answered(1, OWN));
            }
            assert_eq!(d.sweep(lease_ms + 1), 1, "at its own lease");
            assert_eq!((d.row_of(SRC_A), d.row_of(SRC_B)), (None, Some(1)));
            assert_eq!(d.heir_of(&zid), Some(1));
            assert_eq!(d.join_due_ms(), 0, "CONTROL: one is owed as it is met");
            assert!(d.take_owed_join());
            d.note_joined(lease_ms, true);
            assert!(!d.owes_join(), "CONTROL: none is owed");
            d.note_handed_on(1);
            let soon = d.join_due_ms() <= lease_ms + JOIN_APART_MS;
            assert!(soon, "not at its next");
            assert_eq!(
                d.tells_owed_join(),
                Some(false),
                "an ask alone waits for it"
            );
            assert!(!d.note_answered(1, OWN), "of an ask ahead of it");
            assert!(!d.note_owed(1), "asked for already");
            d.note_asked(false);
            assert!(d.note_answered(1, OWN), "of the ask made for it");
            assert!(d.note_owed(1) && !d.owes_tokens());
            assert_eq!(d.sweep(4 * lease_ms), 1, "CONTROL: its last address");
            assert_eq!(d.heir_of(&zid), None, "CONTROL: it stands nowhere");
        }
    }

    /// An address that ends was left where its node was heard there no more once it was met at another:
    /// not where it was heard at both, nor where the one it was met at last ends first. Turned red by a
    /// node heard at both taken for one that moved, or the other way round
    /// (`MulticastDispatcher::moved_to`).
    #[test]
    fn a_node_moved_where_the_address_that_ends_was_quiet_since_the_other() {
        let lease_ms = sn0().lease_ms;
        let met_ms = lease_ms / 2;
        for (again, ends, moved) in [
            (None, SRC_A, true),
            (Some(SRC_A), SRC_A, false),
            (Some(SRC_A), SRC_B, false),
        ] {
            let mut d = running_dispatcher::<3>(lease_ms);
            let _ = d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let _ = d.ingest_join(ZID_A, SRC_B, sn0(), met_ms);
            assert_eq!(d.next_due(0, TokenAct::EndFormer), None, "CONTROL");
            if let Some(src) = again {
                let _ = d.ingest_join(ZID_A, src, sn0(), met_ms + 100);
            }
            let stays = if ends == SRC_A { SRC_B } else { SRC_A };
            let _ = d.ingest_join(ZID_A, stays, sn0(), lease_ms - 1);
            assert_eq!(d.sweep(met_ms + lease_ms + 101), 1, "{again:?} {ends}");
            let row = d.row_of(stays).expect("it stands there");
            assert_eq!(d.row_of(ends), None, "CONTROL: {again:?} {ends}");
            assert_eq!(d.moved_to(row), moved, "{again:?} {ends}");
        }
    }

    /// A node's debt is one, whichever of its addresses ends: the row that held it may go, and another
    /// node take that row, and it is what the node owed at the address it has left, paid there once.
    /// The CONTROL is the debt before, and what the other node owes, which is its own. It is tagged by that
    /// debt at each of them, and no other node is. Turned red by a debt that ends with its row
    /// (`MulticastDispatcher::depart`), or that the next member of the row finds or takes with it
    /// (`MulticastDispatcher::free_debt`).
    #[test]
    fn a_nodes_debt_goes_on_at_the_address_it_has_left() {
        let lease_ms = sn0().lease_ms;
        let mut d = running_dispatcher::<3>(lease_ms);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let met = d.ingest_join(ZID_A, SRC_B, sn0(), lease_ms);
        assert_eq!(met, JoinOutcome::Admitted);
        let first = d.row_of(SRC_A).expect("it stands at the first");
        let second = d.row_of(SRC_B).expect("it stands at the second");
        let tag = d.node_tag(first);
        assert!(tag.is_some() && d.node_tag(second) == tag, "one for both");
        d.note_asked(false);
        let owed = |d: &MulticastDispatcher<3>| !d.ends_ask();
        assert!(owed(&d), "CONTROL: it is asked");
        assert_eq!(d.sweep(lease_ms + 1), 1, "the first address ends");
        assert!(owed(&d), "it is waited for still");
        // Every row was a member's once, so the next takes the one that ended.
        let mut taken = false;
        for (zid, src) in [(ZID_B, SRC_A), (ZID_C, SRC_C)] {
            assert_eq!(
                d.ingest_join(zid, src, sn0(), lease_ms + 2),
                JoinOutcome::Admitted
            );
            taken |= d.row_of(src) == Some(first);
        }
        assert!(taken, "another node stands in the row that held it");
        assert!(owed(&d), "CONTROL: the others owe nothing");
        assert_eq!(d.node_tag(second), tag, "its tag is its own still");
        for src in [SRC_A, SRC_C] {
            let other = d.row_of(src).and_then(|row| d.node_tag(row));
            assert!(other.is_some() && other != tag, "{src}: no other has it");
        }
        let in_its_row = [SRC_A, SRC_C].map(|src| (d.row_of(src) == Some(first)).then_some(src));
        for src in in_its_row.into_iter().flatten() {
            assert!(d.close_by_src(src), "it says it goes");
        }
        assert!(owed(&d), "what it owed was its own");
        assert!(d.note_answered(second, OWN), "it is paid");
        assert!(!owed(&d));
    }

    /// The life that is over at one address of a node ends what it said there, and leaves what the node
    /// said at another. The CONTROLs are the millisecond before, and the end told once. Turned red by
    /// the end of a life held of the node and not of its address (`Standing::former`).
    #[test]
    fn a_life_that_is_over_at_an_address_ends_there_alone() {
        const HEARD_MS: u64 = 100;
        let mut d = running_dispatcher::<3>(5_000);
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let _ = d.ingest_join(ZID_A, SRC_A, at(5), 0);
        let _ = d.ingest_join(ZID_A, SRC_B, at(5), HEARD_MS);
        let again = d.row_of(SRC_B).expect("it stands at the second");
        let _ = d.ingest_join(ZID_A, SRC_B, at(0), 1_000);
        assert!(d.began_anew(), "CONTROL: it began again there");
        for (src, next) in [(SRC_A, 5), (SRC_B, 0)] {
            assert_eq!(
                d.ingest_join(ZID_A, src, at(next), 3_000),
                JoinOutcome::Refreshed
            );
        }
        let ends_ms = HEARD_MS + sn0().lease_ms + 1;
        assert_eq!(d.sweep(ends_ms - 1), 0, "CONTROL: both stand");
        assert_eq!(d.next_due(0, TokenAct::EndFormer), None, "CONTROL");
        assert_eq!(d.sweep(ends_ms + 1), 0, "CONTROL: both stand");
        assert_eq!(d.next_due(0, TokenAct::EndFormer), Some(again));
        assert_eq!(d.next_due(0, TokenAct::EndFormer), None, "told once");
    }

    /// What a node showed of what it reads stands of it at every address, as the life it is in is one,
    /// until it is met in another: one that numbers from 0, or from before what was heard of it. The
    /// CONTROLs are nodes that showed nothing. Turned red by each address read as one met first, or by a
    /// life that is another's taken for it (`MulticastDispatcher::meet_join_seated`).
    #[cfg(feature = "liveliness-subscriber")]
    #[test]
    fn what_a_node_showed_it_reads_stands_at_each_of_its_addresses() {
        for (first, showed, second, says) in [
            (0, true, 7, true),
            (7, true, 9, true),
            (7, true, 3, false),
            (7, true, 0, false),
            (0, false, 7, false),
            (7, false, 9, false),
        ] {
            let case = alloc::format!("{first}, {showed}, {second}");
            let mut d = running_dispatcher::<3>(5_000);
            let at = |next| JoinBaseline {
                next_sn_reliable: next,
                ..sn0()
            };
            let _ = d.ingest_join(ZID_A, SRC_A, at(first), 0);
            if showed {
                d.note_said_in_answer(0);
            }
            let met = d.ingest_join(ZID_A, SRC_B, at(second), 100);
            assert_eq!(met, JoinOutcome::Admitted, "{case}");
            d.note_asked(true);
            let told = [SRC_A, SRC_B].map(|src| {
                let row = d.row_of(src).expect("it stands there");
                d.told_tokens(row) == TokensTold::Asked
            });
            assert_eq!(told, [says; 2], "{case}");
        }
    }

    /// A node that stands at more than one address is met once, whichever of them ends first, and every
    /// one with the session. The CONTROL is another node. Turned red by a node counted by its addresses,
    /// or by one uncounted as one of them ends (`MulticastDispatcher::members_met`).
    #[test]
    fn a_node_at_more_than_one_address_is_met_once() {
        let lease_ms = sn0().lease_ms;
        let mut d = running_dispatcher::<4>(lease_ms);
        let counts = |d: &MulticastDispatcher<4>| (d.active_peers(), d.members_met());
        for (at_ms, zid, src, met) in [
            (0, ZID_A, SRC_A, (1, 1)),
            (1_000, ZID_A, SRC_B, (2, 1)),
            (2_000, ZID_A, SRC_C, (3, 1)),
        ] {
            let outcome = d.ingest_join(zid, src, sn0(), at_ms);
            assert_eq!(outcome, JoinOutcome::Admitted);
            assert_eq!(counts(&d), met);
        }
        assert_eq!(d.sweep(lease_ms + 1), 1, "the first ends");
        assert_eq!(counts(&d), (2, 1));
        let other = d.ingest_join(ZID_B, SRC_A, sn0(), lease_ms + 2);
        assert_eq!(other, JoinOutcome::Admitted, "CONTROL");
        assert_eq!(counts(&d), (3, 2));
        assert_eq!(d.sweep(lease_ms + 1_001), 1, "the second ends");
        assert_eq!(counts(&d), (2, 2));
        assert_eq!(d.sweep(lease_ms + 2_001), 1, "and the last");
        assert_eq!(counts(&d), (1, 1));
    }

    /// The group is asked for the tokens of a member it lost whatever another node of it was heard to say,
    /// one let go of too: nobody, one met at 0 or past it, one that began again since, one that said
    /// Close, and one that no row remembers. The ask is of the one form no node leaves for
    /// (`crate::group_ask`), so whose it is alone counts. The CONTROL is the member back past a number
    /// that was lost. Turned red by an ask held back for what another node showed
    /// (`MulticastDispatcher::asks_tokens_again`).
    #[test]
    fn tokens_are_asked_for_where_no_node_known_may_leave_for_it() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Beside {
            Nobody,
            MetAtZero,
            MetPastIt,
            BeganAgain,
            Closed,
            Forgotten,
        }
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        for released in [true, false] {
            for beside in [
                Beside::Nobody,
                Beside::MetAtZero,
                Beside::MetPastIt,
                Beside::BeganAgain,
                Beside::Closed,
                Beside::Forgotten,
            ] {
                let case = alloc::format!("{beside:?}, by its link {released}");
                let mut d = running_dispatcher::<2>(5_000);
                let join = |d: &mut MulticastDispatcher<2>, zid, src, next, now_ms| {
                    let _ = d.ingest_join(zid, src, at(next), now_ms);
                    d.row_of(src).expect("it stands")
                };
                let _ = join(&mut d, ZID_A, SRC_A, 5, 0);
                if beside != Beside::Nobody {
                    let first = if beside == Beside::MetAtZero { 0 } else { 5 };
                    let _ = join(&mut d, ZID_B, SRC_B, first, 0);
                }
                if beside == Beside::BeganAgain {
                    let _ = join(&mut d, ZID_B, SRC_B, 2, 1);
                    assert!(d.began_anew(), "CONTROL: {case}");
                }
                if beside == Beside::Closed {
                    assert!(d.close_by_src_with(SRC_B, |_| {}));
                }
                if beside == Beside::Forgotten {
                    assert_eq!(d.sweep(100_000), 2);
                    let _ = join(&mut d, ZID_C, SRC_C, 0, 100_000);
                    let _ = join(&mut d, ZID_A, SRC_A, 5, 100_000);
                }
                let now_ms = 200_000;
                if released {
                    link_ends_and_comes_up(&mut d);
                } else {
                    assert!(d.sweep(now_ms) >= 1, "{case}");
                }
                let row = join(&mut d, ZID_A, SRC_A, 9, now_ms);
                assert!(d.returned_at(row) && d.gapped_at(row), "CONTROL: {case}");
                assert!(d.asks_tokens_again(), "{case}");
                let _ = join(&mut d, ZID_B, SRC_B, 5, now_ms);
                assert!(d.asks_tokens_again(), "the other met again, {case}");
            }
        }
    }

    /// No node holds back an ask for the tokens of a member that was lost: one whose lease had run out by
    /// the time the member was heard last, and one heard within its lease of that, which may stand there
    /// yet, whichever of the two states the longer lease, and whether or not a third is lost with them or
    /// another takes the row of the one that left. So too once the node is met again and is lost with the
    /// member once more. The CONTROL is the member met again behind a loss. Turned red by an ask held
    /// back for a node that is not met again (`MulticastDispatcher::asks_tokens_again`).
    #[test]
    fn a_node_that_left_before_a_loss_holds_back_no_ask() {
        const LONG: u64 = 10_000;
        const SHORT: u64 = 1_000;
        let at = |next, lease_ms| JoinBaseline {
            next_sn_reliable: next,
            lease_ms,
            ..sn0()
        };
        // The node is heard at 0 alone. Its lease, when the member is heard last and its lease, and when
        // a third is.
        for (lease, heard_ms, its_lease, third) in [
            (LONG, 30_000, LONG, None),
            (LONG, 9_000, LONG, None),
            (LONG, 10_000, LONG, None),
            (LONG, 10_001, LONG, None),
            (SHORT, 900, LONG, None),
            (SHORT, 1_001, LONG, None),
            (LONG, 5_000, SHORT, None),
            (LONG, 12_000, SHORT, None),
            (LONG, 9_000, LONG, Some(12_000)),
            (LONG, 9_000, LONG, Some(9_500)),
            (LONG, 30_000, LONG, Some(30_000)),
        ] {
            for released in [true, false] {
                let case = alloc::format!(
                    "lease {lease}, heard {heard_ms} of {its_lease}, third {third:?}, \
                     by its link {released}"
                );
                let mut d = running_dispatcher::<3>(5_000);
                let _ = d.ingest_join(ZID_B, SRC_B, at(5, lease), 0);
                let _ = d.ingest_join(ZID_A, SRC_A, at(5, its_lease), 0);
                if third.is_some() {
                    let _ = d.ingest_join(ZID_C, SRC_C, at(5, LONG), 0);
                }
                let last_ms = third.map_or(heard_ms, |third_ms| heard_ms.max(third_ms));
                let end_ms = if released {
                    last_ms
                } else {
                    last_ms + LONG + 1
                };
                for now_ms in 1..=end_ms {
                    if now_ms <= heard_ms {
                        assert!(d.refresh_by_src(SRC_A, now_ms), "{case}");
                    }
                    if third.is_some_and(|third_ms| now_ms <= third_ms) {
                        assert!(d.refresh_by_src(SRC_C, now_ms), "{case}");
                    }
                    let _ = d.sweep(now_ms);
                }
                if released {
                    link_ends_and_comes_up(&mut d);
                }
                assert_eq!(d.active_peers(), 0, "CONTROL: {case}");
                let _ = d.ingest_join(ZID_A, SRC_A, at(9, its_lease), end_ms);
                let row = d.row_of(SRC_A).expect("it stands");
                assert!(d.returned_at(row) && d.gapped_at(row), "CONTROL: {case}");
                assert!(d.asks_tokens_again(), "{case}");

                // Met again, it is one of the group's as it was, and is lost with the member once more.
                let _ = d.ingest_join(ZID_B, SRC_B, at(9, LONG), end_ms);
                assert!(d.asks_tokens_again(), "met again, {case}");
                let end_ms = end_ms + LONG + 1;
                let _ = d.sweep(end_ms);
                assert_eq!(d.active_peers(), 0, "CONTROL: {case}");
                let _ = d.ingest_join(ZID_A, SRC_A, at(20, its_lease), end_ms);
                let row = d.row_of(SRC_A).expect("it stands");
                assert!(d.returned_at(row) && d.gapped_at(row), "CONTROL: {case}");
                assert!(d.asks_tokens_again(), "lost with the member, {case}");
            }
        }

        let mut d = running_dispatcher::<2>(5_000);
        let _ = d.ingest_join(ZID_B, SRC_B, at(5, SHORT), 0);
        let _ = d.ingest_join(ZID_A, SRC_A, at(5, LONG), 0);
        assert_eq!(d.sweep(SHORT + 1), 1, "CONTROL: the node left");
        assert!(d.refresh_by_src(SRC_A, 2 * SHORT));
        link_ends_and_comes_up(&mut d);
        let _ = d.ingest_join(ZID_C, SRC_C, at(5, LONG), 2 * SHORT);
        assert_eq!(d.row_of(SRC_C), Some(0), "CONTROL: in the row of the node");
        let _ = d.ingest_join(ZID_A, SRC_A, at(9, LONG), 2 * SHORT);
        assert!(d.asks_tokens_again(), "beside a node whose row was taken");
    }

    /// The session's own link ends and comes up again, as a host's network that went and is back.
    fn link_ends_and_comes_up<const N: usize>(d: &mut MulticastDispatcher<N>) {
        assert_eq!(d.notify_link_lost(), RELEASE_LINK);
        d.renew(MulticastConfig::new(5_000));
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
    }

    /// The end of this session's own link ends no life of a member its lease let go of before it: the
    /// member goes on from where it was heard, the numbers it sent meanwhile are a gap, and the group is
    /// asked for its tokens, as with the link up throughout, which is the CONTROL. So too of one no row
    /// remembers, forgotten before that end or after it. Turned red by that end read as one of the
    /// member's life (`MulticastDispatcher::session_duties`).
    #[test]
    fn the_end_of_the_own_link_ends_a_member_its_lease_let_go_of_before() {
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        for ends in [false, true] {
            for next in [5, 9] {
                let case = alloc::format!("the link ends {ends}, next {next}");
                let mut d = running_dispatcher::<2>(5_000);
                let _ = d.ingest_join(ZID_A, SRC_A, at(5), 0);
                assert_eq!(d.sweep(5_001), 1, "CONTROL: {case}");
                if ends {
                    link_ends_and_comes_up(&mut d);
                }
                let _ = d.ingest_join(ZID_A, SRC_A, at(next), 6_000);
                assert!(d.returned_at(0), "CONTROL: {case}");
                assert!(d.goes_on(), "{case}");
                assert_eq!(d.gapped_at(0), next != 5, "{case}");
                assert!(d.asks_tokens_again(), "{case}");
            }
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Ends {
            Never,
            BeforeItsRowIsTaken,
            AfterIt,
        }
        for ends in [Ends::Never, Ends::BeforeItsRowIsTaken, Ends::AfterIt] {
            let mut d = running_dispatcher::<2>(5_000);
            let _ = d.ingest_join(ZID_A, SRC_A, at(5), 0);
            let _ = d.ingest_join(ZID_B, SRC_B, at(5), 0);
            assert_eq!(d.sweep(5_001), 2, "CONTROL: {ends:?}");
            if ends == Ends::BeforeItsRowIsTaken {
                link_ends_and_comes_up(&mut d);
            }
            let _ = d.ingest_join(ZID_C, SRC_C, at(0), 6_000);
            assert_eq!(d.row_of(SRC_C), Some(0), "CONTROL: {ends:?}");
            if ends == Ends::AfterIt {
                link_ends_and_comes_up(&mut d);
            }
            let _ = d.ingest_join(ZID_A, SRC_A, at(9), 6_000);
            let row = d.row_of(SRC_A).expect("it stands");
            assert!(d.returned_at(row) && d.gapped_at(row), "CONTROL: {ends:?}");
            assert!(d.asks_tokens_again(), "{ends:?}");
        }
    }

    /// A node that opens its transport anew again and again within a lease, at a port of its own each time,
    /// holds so many rows of its group and no more: the address it was heard at least lately goes, one it
    /// speaks at all along stands, and a node met past them is tagged as the second that stands. Turned red
    /// by each address held to its lease's end (`MulticastDispatcher::meet_join_seated`), or by a node
    /// tagged by the row of its address (`MulticastDispatcher::free_debt`).
    #[test]
    fn a_node_that_opens_anew_again_and_again_holds_a_few_rows() {
        const ROWS: usize = 4 * ADDRESSES_OF_A_NODE;
        let mut d = running_dispatcher::<ROWS>(sn0().lease_ms);
        let at = |nth: usize| SocketAddr::new(SRC_A.ip(), 40_100 + nth as u16);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        for nth in 0..ROWS {
            let now_ms = nth as u64;
            let speaks = d.ingest_join(ZID_A, SRC_A, sn0(), now_ms);
            assert_eq!(speaks, JoinOutcome::Refreshed, "{nth}");
            let met = d.ingest_join(ZID_A, at(nth), sn0(), now_ms);
            assert_eq!(met, JoinOutcome::Admitted, "{nth}");
            let held = (nth + 2).min(ADDRESSES_OF_A_NODE);
            assert_eq!((d.active_peers(), d.members_met()), (held, 1), "{nth}");
        }
        let stands = |src| d.row_of(src).is_some();
        let last = ROWS + 1 - ADDRESSES_OF_A_NODE;
        assert!((0..ROWS).all(|nth| stands(at(nth)) == (nth >= last)));
        assert!(stands(SRC_A), "heard all along");
        let met = d.ingest_join(ZID_B, SRC_B, sn0(), ROWS as u64);
        assert_eq!(met, JoinOutcome::Admitted);
        let tags =
            [SRC_A, at(last), SRC_B].map(|src| d.row_of(src).and_then(|row| d.node_tag(row)));
        assert_eq!(tags, [1, 1, 2].map(Some));
    }

    /// A node is asked for its other addresses only while it stands at one, however many it was met at
    /// and whichever end first. The CONTROL is one met at one alone. Turned red by a mark left once the
    /// others ended, or taken off while one stands (`NodeDebt::many`).
    #[test]
    fn a_node_whose_other_addresses_ended_stands_beside_none() {
        let lease_ms = sn0().lease_ms;
        let mut d = running_dispatcher::<3>(lease_ms);
        let beside = |d: &MulticastDispatcher<3>, src| {
            let row = d.row_of(src).expect("it stands there");
            d.row_beside(row, None)
        };
        let meets = |d: &mut MulticastDispatcher<3>, src, now_ms| {
            assert_eq!(
                d.ingest_join(ZID_A, src, sn0(), now_ms),
                JoinOutcome::Admitted
            );
        };
        meets(&mut d, SRC_A, 0);
        assert_eq!(beside(&d, SRC_A), None, "CONTROL");
        meets(&mut d, SRC_B, 1_000);
        meets(&mut d, SRC_C, 2_000);
        assert_eq!(d.sweep(lease_ms + 1), 1, "the first ends");
        assert_eq!(beside(&d, SRC_C), d.row_of(SRC_B));
        assert_eq!(beside(&d, SRC_B), d.row_of(SRC_C));
        assert_eq!(d.sweep(lease_ms + 1_001), 1, "the second ends");
        assert_eq!(beside(&d, SRC_C), None);
        meets(&mut d, SRC_A, lease_ms + 1_002);
        assert_eq!(beside(&d, SRC_C), d.row_of(SRC_A), "met at one more");
    }

    /// What a node took back at an address it was not met at last is settled by the next JOIN it says there
    /// that goes on, told once: by none of another address, nor by one that begins another life there, nor
    /// where the address ended. The CONTROL is a JOIN with nothing in doubt. Turned red by a doubt a JOIN
    /// elsewhere settles, or one a new life keeps (`Standing::former_ends`).
    #[test]
    fn what_a_node_took_back_at_an_address_is_settled_by_its_next_join_there() {
        let lease_ms = sn0().lease_ms;
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let stands = || {
            let mut d = running_dispatcher::<2>(lease_ms);
            let _ = d.ingest_join(ZID_A, SRC_A, at(0), 0);
            let _ = d.ingest_join(ZID_A, SRC_A, at(4), 100);
            let _ = d.ingest_join(ZID_A, SRC_B, at(0), 1_000);
            let first = d.row_of(SRC_A).expect("it stands there");
            let _ = d.ingest_join(ZID_A, SRC_A, at(4), 1_100);
            let told = (d.next_due(0, TokenAct::TakeBack), d.takes_overdue());
            assert_eq!(told, (None, None), "CONTROL");
            d.note_doubt(first);
            (d, first)
        };
        let (mut d, first) = stands();
        let _ = d.ingest_join(ZID_A, SRC_B, at(0), 1_200);
        let told = (d.next_due(0, TokenAct::TakeBack), d.takes_overdue());
        assert_eq!(told, (None, None), "at the other");
        let _ = d.ingest_join(ZID_A, SRC_A, at(4), 1_300);
        assert!(d.takes_overdue().is_some(), "the host is told");
        assert_eq!(d.next_due(0, TokenAct::TakeBack), Some(first));
        assert_eq!(d.next_due(0, TokenAct::TakeBack), None, "told once");
        let _ = d.ingest_join(ZID_A, SRC_A, at(4), 1_400);
        assert_eq!(
            d.next_due(0, TokenAct::TakeBack),
            None,
            "nothing is in doubt"
        );
        let (mut d, _) = stands();
        for next in [0, 1] {
            let _ = d.ingest_join(ZID_A, SRC_A, at(next), 1_200);
            assert_eq!(
                d.next_due(0, TokenAct::TakeBack),
                None,
                "another life, {next}"
            );
        }
        let (mut d, _) = stands();
        let _ = d.ingest_join(ZID_A, SRC_B, at(0), lease_ms);
        assert_eq!(d.sweep(lease_ms + 1_101), 1, "the first ends");
        let _ = d.ingest_join(ZID_A, SRC_A, at(4), lease_ms + 1_200);
        assert_eq!(d.next_due(0, TokenAct::TakeBack), None, "it was let go of");
    }

    /// What a node says is of the life it is in at the address it was met at last, or began again at since,
    /// and at none of the others; at whichever it stands at alone. Where that one ended first and more than
    /// one is left, none is. The CONTROL is one address. Turned red by a mark left at the address before
    /// (`MulticastDispatcher::met_last`), or by a JOIN of the life it is in that moves it.
    #[test]
    fn a_node_is_in_the_life_it_was_met_in_last() {
        let lease_ms = sn0().lease_ms;
        let mut d = running_dispatcher::<3>(lease_ms);
        let at = |next| JoinBaseline {
            next_sn_reliable: next,
            ..sn0()
        };
        let last = |d: &MulticastDispatcher<3>| {
            [SRC_A, SRC_B, SRC_C].map(|src| d.row_of(src).is_some_and(|row| d.is_met_last(row)))
        };
        let _ = d.ingest_join(ZID_A, SRC_A, at(0), 0);
        assert_eq!(last(&d), [true, false, false], "CONTROL");
        let _ = d.ingest_join(ZID_A, SRC_A, at(4), 100);
        let _ = d.ingest_join(ZID_A, SRC_B, at(0), 1_000);
        assert_eq!(last(&d), [false, true, false]);
        let _ = d.ingest_join(ZID_A, SRC_A, at(4), 1_100);
        assert_eq!(last(&d), [false, true, false], "it goes on at the first");
        let _ = d.ingest_join(ZID_A, SRC_A, at(0), 1_200);
        assert_eq!(last(&d), [true, false, false], "it began again there");
        let _ = d.ingest_join(ZID_A, SRC_C, at(0), 2_000);
        assert_eq!(last(&d), [false, false, true]);
        assert!(d.close_by_src_with(SRC_C, |_| {}));
        assert_eq!(last(&d), [false; 3], "the last of three ended");
        assert!(d.close_by_src_with(SRC_A, |_| {}));
        assert_eq!(last(&d), [false, true, false], "it stands at one");
    }

    /// What a node said at an address that ended is asked for again by the lease where no answer ends it,
    /// each ask behind a JOIN of its own, and is over a lease after the first; one answered is asked no
    /// more. Of a life begun again at its address it is over with the lease of the life before, but not
    /// where its JOIN states what the one before it did, as one that came late does, until the node
    /// begins again by one that states less. The CONTROLs are no ask between two of them, and the end
    /// told once. Turned red by an ask made once (`AskAgain::joined`), by one that goes on once
    /// answered (`MulticastDispatcher::note_answered`), or by a doubt kept or none held
    /// (`NodeDebt::is_doubted`).
    #[test]
    fn what_no_answer_ends_is_asked_again_by_the_lease_and_ends_with_it() {
        use alloc::vec::Vec;
        const LEASE_MS: u64 = 8_000;
        // What the JOINs of the life before state, ahead of the one that begins it again.
        let asked_at = |before: &[u32], answers_at: Option<usize>| {
            let mut d = running_dispatcher::<2>(LEASE_MS);
            let terms = |next_sn_reliable| JoinBaseline {
                next_sn_reliable,
                lease_ms: LEASE_MS,
                ..sn0()
            };
            let met = d.ingest_join(ZID_A, SRC_A, terms(0), 0);
            assert_eq!(met, JoinOutcome::Admitted);
            d.note_joined(0, true);
            let from = if let Some(last) = before.last() {
                let head = frame_head(true, 0);
                let _ = d.admit_member_head(SRC_A, head, 0);
                for &next in &before[1..] {
                    d.ingest_join(ZID_A, SRC_A, terms(next.into()), 0);
                }
                let met = d.ingest_join(ZID_A, SRC_A, terms(0), 5_000);
                assert_eq!(met, JoinOutcome::Refreshed);
                assert!(d.began_anew(), "CONTROL: after {last}");
                5_000
            } else {
                d.note_handed_on(0);
                0
            };
            let mut asks = Vec::new();
            for now_ms in from..from + 2 * LEASE_MS {
                if now_ms >= d.join_due_ms() {
                    d.note_joined(now_ms, true);
                    let told = d.takes_ask(now_ms, &ZID_B);
                    if let Some(asks_too) = d.takes_overdue() {
                        assert!(told, "CONTROL: told of it");
                        // The life begun again twice left the beats of its first time to run.
                        assert_eq!(asks_too, before.len() == 3, "{before:?}, {asks:?}");
                        let ends = before.last() != Some(&0);
                        assert_eq!(d.next_due(0, TokenAct::EndFormer), Some(0), "{before:?}");
                        assert_eq!(d.doubted_at(0), !ends);
                        return (asks, Some(now_ms - from));
                    }
                    assert!(told, "the first goes behind the JOIN it is owed");
                    d.note_asked(false);
                    asks.push(now_ms - from);
                    if answers_at == Some(asks.len()) {
                        assert!(d.note_answered(0, OWN));
                    }
                }
            }
            (asks, None)
        };
        let (asks, over) = asked_at(&[], None);
        let first = *asks.first().expect("it is asked");
        assert!(first <= JOIN_APART_MS, "{first}");
        // In eighths of the lease.
        let beats = |at: u64| (at - first) / (LEASE_MS / 8);
        let apart: Vec<_> = asks.iter().map(|at| beats(*at)).collect();
        assert_eq!(
            (apart, over.map(beats)),
            (Vec::from([0, 1, 3, 5, 7]), Some(8))
        );
        assert_eq!(asked_at(&[], Some(2)).0.len(), 2);
        assert_eq!(asked_at(&[], Some(2)).1, None, "answered");
        assert!(asked_at(&[0, 0, 1], None).1.is_some(), "a doubt is over");
        for before in [&[0][..], &[0, 1]] {
            let (asks, over) = asked_at(before, None);
            assert_eq!(asks.len(), 2, "{before:?}: {asks:?}");
            let by_then = over.is_some_and(|over| over <= 3_000 + JOIN_APART_MS);
            assert!(by_then, "{before:?}: {over:?}");
        }
    }

    /// A JOIN that states what the one before it did leaves it open whether the node began again, until a
    /// frame says which: one of the number stated was heard of it before, so it did, and one past that
    /// says no more than the JOIN. The CONTROL is the doubt ahead of the frame. Turned red by a doubt no
    /// frame ends, or by any that does (`MulticastDispatcher::note_number_again`).
    #[test]
    fn a_number_said_again_behind_a_join_shows_a_life_begun_again() {
        for (sn, doubted) in [(0, false), (1, true)] {
            let mut d = running_dispatcher::<2>(8_000);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            let _ = d.admit_member_head(SRC_A, frame_head(true, 0), 0);
            assert!(!d.doubted_at(0), "CONTROL: one JOIN");
            d.ingest_join(ZID_A, SRC_A, sn0(), 1_000);
            assert!(d.doubted_at(0), "CONTROL: ahead of the frame {sn}");
            let _ = d.admit_member_head(SRC_A, frame_head(true, sn), 1_000);
            assert_eq!(d.doubted_at(0), doubted, "the frame {sn}");
            let _ = d.admit_member_head(SRC_A, frame_head(true, sn + 1), 1_000);
            assert_eq!(d.doubted_at(0), doubted, "behind the frame {sn}");
        }
    }

    /// What the life before said ends with that life's lease where a frame shows the new one ahead of
    /// that end, and at the frame where it comes behind it. The CONTROL is nothing ended while the
    /// doubt stands. Turned red by an end read once, as the doubt stands
    /// (`MulticastDispatcher::note_number_again`).
    #[test]
    fn a_life_shown_to_be_over_late_ends_at_once() {
        const LEASE_MS: u64 = 8_000;
        for shown_ms in [2_000, LEASE_MS + 2_000] {
            let mut d = running_dispatcher::<2>(LEASE_MS);
            let terms = JoinBaseline {
                lease_ms: LEASE_MS,
                ..sn0()
            };
            let keep_alive = |d: &MulticastDispatcher<2>, now_ms| {
                let _ = d.admit_member_head(SRC_A, frame_head(false, now_ms), now_ms);
            };
            assert_eq!(d.ingest_join(ZID_A, SRC_A, terms, 0), JoinOutcome::Admitted);
            let _ = d.admit_member_head(SRC_A, frame_head(true, 0), 0);
            d.ingest_join(ZID_A, SRC_A, terms, 1_000);
            let mut over_ms = None;
            for now_ms in (1_000..2 * LEASE_MS).step_by(500) {
                if now_ms == shown_ms {
                    let _ = d.admit_member_head(SRC_A, frame_head(true, 0), now_ms);
                }
                keep_alive(&d, now_ms);
                assert_eq!(d.sweep_with(now_ms, |_| {}, |_| {}), 0, "it stands");
                let over =
                    d.takes_overdue().is_some() && d.next_due(0, TokenAct::EndFormer) == Some(0);
                if over && !d.doubted_at(0) {
                    over_ms = over_ms.or(Some(now_ms));
                }
            }
            // The first step past the lease's end.
            let ends_ms = shown_ms.max(LEASE_MS + 500);
            assert_eq!(over_ms, Some(ends_ms), "shown at {shown_ms}");
        }
    }

    /// What the life before said ends at the frame that shows it over where the time the node had to
    /// answer is over by then too, however many beats ago and however long that life's lease is. The
    /// beats of another node, which began again since, go on past that time. The CONTROLs are the time
    /// of each over as the doubts stand, and nothing told ahead of the frame. Turned red by the end of
    /// that time read of its last beat alone (`MulticastDispatcher::note_number_again`).
    #[test]
    fn a_life_shown_to_be_over_past_the_time_to_answer_ends_at_once() {
        const LEASE_MS: u64 = 8_000;
        let mut d = running_dispatcher::<2>(LEASE_MS);
        let terms = JoinBaseline {
            lease_ms: 1_000_000,
            ..sn0()
        };
        let (mut overs, mut told) = ([usize::MAX; 2], 0);
        for now_ms in (0..6 * LEASE_MS).step_by(500) {
            for (zid, src, at_ms) in [(ZID_A, SRC_A, 0), (ZID_B, SRC_B, 2 * LEASE_MS)] {
                if now_ms == at_ms {
                    assert_eq!(
                        d.ingest_join(zid, src, terms, now_ms),
                        JoinOutcome::Admitted
                    );
                    let _ = d.admit_member_head(src, frame_head(true, 0), now_ms);
                } else if now_ms == at_ms + 1_000 {
                    d.ingest_join(zid, src, terms, now_ms);
                }
            }
            d.note_joined(now_ms, true);
            if d.takes_overdue().is_some() {
                let row = d
                    .next_due(0, TokenAct::EndFormer)
                    .expect("the row it is over at");
                assert!(d.doubted_at(row), "CONTROL: at {now_ms}");
                overs[told] = row;
                told += 1;
            }
        }
        let rows = [SRC_A, SRC_B].map(|src| d.row_of(src).expect("it stands"));
        assert_eq!(overs, rows, "CONTROL: the time of each is over, once");
        assert_eq!(d.takes_overdue(), None, "CONTROL: ahead of the frame");
        let _ = d.admit_member_head(SRC_A, frame_head(true, 0), 6 * LEASE_MS);
        assert!(!d.doubted_at(rows[0]), "the frame shows it");
        assert!(d.takes_overdue().is_some(), "the host is told");
        assert_eq!(d.next_due(0, TokenAct::EndFormer), Some(rows[0]));
    }

    /// A full table hears a node at the address it was met at last, the one it was heard from least
    /// lately making room. The CONTROL is another node, turned away. Turned red by a node turned
    /// away while its old address stands (`MulticastDispatcher::meet_join_seated`).
    #[test]
    fn a_full_table_hears_a_node_at_its_last_address() {
        let mut d = running_dispatcher::<3>(5_000);
        for (zid, src) in [(ZID_A, SRC_A), (ZID_A, SRC_B), (ZID_B, SRC_C)] {
            assert_eq!(d.ingest_join(zid, src, sn0(), 0), JoinOutcome::Admitted);
        }
        let new = SocketAddr::new(SRC_A.ip(), SRC_A.port() + 9);
        let full = JoinOutcome::Refused(JoinRefuse::PeerTableFull);
        assert_eq!(d.ingest_join(ZID_C, new, sn0(), 1), full, "CONTROL");
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 1),
            JoinOutcome::Refreshed
        );
        assert_eq!(d.ingest_join(ZID_A, new, sn0(), 2), JoinOutcome::Admitted);
        assert_eq!(
            [SRC_A, SRC_B, new].map(|src| d.row_of(src).is_some()),
            [true, false, true]
        );
    }

    /// A member that returns to find its row taken by another node is known too, by the count of
    /// those no row remembers, spent once. The CONTROL is the node that took the row, met for the
    /// first time. Turned red by a row taken without the count (`meet_join`), by a count one
    /// admission does not spend (`takes_back`), or by a row taken with no word of whom it remembered
    /// (`NextAsk::TOOK_OVER`).
    #[test]
    fn a_member_whose_row_another_took_is_known_as_it_returns_once() {
        let mut d = running_dispatcher::<2>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.sweep(100_000), 2, "both leases ran out");
        let admitted = |d: &mut MulticastDispatcher<2>, zid, src, took_over| {
            assert_eq!(
                d.ingest_join(zid, src, sn0(), 100_000),
                JoinOutcome::Admitted
            );
            assert_eq!(d.took_over(), took_over, "{src}");
            assert!(!d.goes_on() && !d.began_anew(), "{src}");
            d.returned_at(d.row_of(src).expect("the member stands"))
        };
        assert!(
            !admitted(&mut d, ZID_C, SRC_C, true),
            "CONTROL: a node never held, in the row that remembered the first"
        );
        assert!(
            admitted(&mut d, ZID_A, SRC_A, true),
            "the first, remembered by no row"
        );
        assert!(d.close_by_src_with(SRC_C, |_| {}));
        assert!(
            admitted(&mut d, ZID_B, SRC_B, false),
            "the second, whose row the first took"
        );
        assert!(d.close_by_src_with(SRC_B, |_| {}));
        assert!(
            !admitted(&mut d, ZID_C, SRC_C, false),
            "and each loss is spent once"
        );
    }

    /// The row that remembers a member let go of is not taken for another node while the member may be
    /// back and the table may add a row: it goes on in the life it was let go of in. Past six of its
    /// leases, or in a table that holds as many rows as it may, the row is taken, and the member
    /// comes back to none. Turned red by a row that remembers one taken ahead of one added
    /// (`MulticastDispatcher::free_row`), by one kept for ever, or by rows added past the cap.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_row_is_kept_for_the_member_it_remembers_while_the_table_may_add_one() {
        for (cap, met_ms, kept) in [(2, 7_000, true), (2, 30_000, false), (1, 7_000, false)] {
            let case = alloc::format!("{cap} rows, another met at {met_ms} ms");
            let config = MulticastConfig::new(5_000).with_max_sessions(Some(cap));
            let mut d = running_growing::<1>(config);
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            let heard = d.admit_member_head(SRC_A, frame_head(true, 0), 0);
            assert_eq!(heard.verdict(), Some(RxAdmit::Accept));
            assert_eq!(d.sweep(6_000), 1, "its lease ran out");
            assert_eq!(
                d.ingest_join(ZID_B, SRC_B, sn0(), met_ms),
                JoinOutcome::Admitted
            );
            assert_eq!(d.took_over(), !kept, "{case}");
            assert_eq!(d.peers.len(), 1 + usize::from(kept), "{case}");
            assert!(d.close_by_src_with(SRC_B, |_| {}));
            let states = JoinBaseline {
                next_sn_reliable: 1,
                ..sn0()
            };
            assert_eq!(
                d.ingest_join(ZID_A, SRC_A, states, met_ms),
                JoinOutcome::Admitted
            );
            assert_eq!(d.goes_on(), kept, "{case}");
        }
    }

    // ── A1a — per-peer Frame SN admission (§3.1 Frame -> per-peer
    //    RxDispatch; zenoh-pico _z_multicast_handle_frame parity) ──

    /// A frame from an address that never JOINed is dropped (zenoh-pico
    /// "Dropping _Z_FRAME from unknown peer").
    #[test]
    fn frame_from_unknown_peer_is_dropped() {
        let d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0),
            HeadIngest::UnknownPeer
        );
    }

    /// A frame while the session is not Running is not admitted (mirror
    /// of the JOIN guard).
    #[test]
    fn frame_refused_when_session_not_running() {
        let d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0),
            HeadIngest::SessionNotRunning
        );
    }

    /// The first frame at exactly the JOIN-advertised `next_sn` is
    /// admitted (the §3.2 `init_rx_seq` decrement-seed contract), and the
    /// SN gate then walks forward: a duplicate of the same SN is stale.
    #[test]
    fn first_frame_at_advertised_next_sn_is_admitted() {
        let mut d = running_dispatcher::<4>(5_000);
        let baseline = JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 42,
            next_sn_best_effort: 7,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 42), 10)
                .verdict(),
            Some(RxAdmit::Accept)
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 42), 20)
                .verdict(),
            Some(RxAdmit::Stale),
            "duplicate SN must be stale"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 43), 30)
                .verdict(),
            Some(RxAdmit::Accept)
        );
    }

    /// The reliable and best-effort channels gate independently (two
    /// last-seen baselines per peer, zenoh-pico `_sn_rx_sns` plain pair).
    #[test]
    fn frame_sn_channels_are_independent() {
        let mut d = running_dispatcher::<4>(5_000);
        let baseline = JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 10,
            next_sn_best_effort: 100,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        d.ingest_join(ZID_A, SRC_A, baseline, 0);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 10), 1)
                .verdict(),
            Some(RxAdmit::Accept)
        );
        // The best-effort channel still expects 100 — the reliable advance
        // did not touch it.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(false, 10), 2)
                .verdict(),
            Some(RxAdmit::Stale)
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(false, 100), 3)
                .verdict(),
            Some(RxAdmit::Accept)
        );
    }

    /// A stale (backward / replayed) frame is dropped but STILL refreshes
    /// the peer's lease — pico marks `_received = true` before its SN
    /// gate, so liveness is independent of data validity.
    #[test]
    fn out_of_order_frame_still_refreshes_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.sweep(0), 0, "the admission's walk");
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 100)
                .verdict(),
            Some(RxAdmit::Accept)
        );
        assert_eq!(d.sweep_with(5_000, |_| {}, |_| {}), 0);
        // The replay of SN 0: payload dropped, lease refreshed. The receipt before it alone would
        // have lost the member by `held`.
        let (replayed, held, lost) = (4_900, 5_200, 10_000);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), replayed)
                .verdict(),
            Some(RxAdmit::Stale)
        );
        assert_eq!(d.sweep(held), 0, "stale frame is still liveness");
        assert_eq!(d.sweep(lost), 1, "lease from the replay then lapses");
    }

    /// An admitted frame refreshes the peer's lease (any inbound message
    /// is liveness, §3.2 Active).
    #[test]
    fn admitted_frame_refreshes_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // deadline 5_000
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 4_000)
                .verdict(),
            Some(RxAdmit::Accept)
        ); // deadline now 9_000
        assert_eq!(d.sweep(6_000), 0);
        assert_eq!(d.peer_state(&ZID_A), Some(MulticastPeerState::Active));
    }

    /// A frame past the half-window is ambiguous-stale and dropped; one
    /// inside the window (a sender that skipped SNs) is admitted.
    #[test]
    fn frame_sn_half_window_rule() {
        let mut d = running_dispatcher::<4>(5_000);
        // 7-bit ring (mask 0x7F, half = 63) keeps the vectors readable.
        let baseline = JoinBaseline {
            sn_res: 0x00,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        d.ingest_join(ZID_A, SRC_A, baseline, 0);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 1).verdict(),
            Some(RxAdmit::Accept)
        );
        // Distance 64 > half(63): dropped.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 64), 2)
                .verdict(),
            Some(RxAdmit::Stale)
        );
        // Distance 63 = half: admitted (gap-tolerant within the window), 62 numbers missing, a
        // jump of the reliable channel.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 63), 3)
                .verdict(),
            Some(RxAdmit::Gap { missing: 62 })
        );
        // Wrap across the ring seam: 63 -> 1 is distance 66.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 1), 4).verdict(),
            Some(RxAdmit::Stale)
        );
    }

    /// A member at number 5, and its JOIN that states 1 next: what a JOIN that came late does.
    fn member_past_its_join() -> (MulticastDispatcher<4>, JoinBaseline) {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert!(d
            .admit_member_head(SRC_A, frame_head(true, 5), 1)
            .verdict()
            .is_some_and(|verdict| verdict != RxAdmit::Stale));
        let late = JoinBaseline {
            next_sn_reliable: 1,
            ..sn0()
        };
        (d, late)
    }

    /// Under zenoh-pico's rule a known member's JOIN re-seeds its numbers, so a frame they precede
    /// is admitted whatever was admitted before it: at the JOIN where the member states no more than
    /// at the one before, and at the next one that states less than was heard where it may have come
    /// late. Turned red by a refresh that leaves the baseline, under which a pico member that
    /// restarted its numbers stays unread for a lease, or by a JOIN read late whatever the one before
    /// it said (`PeerSlot::stated`).
    #[test]
    fn a_members_join_reseeds_its_numbers_under_picos_rule() {
        let (mut d, late) = member_past_its_join();
        let anew = JoinBaseline {
            next_sn_reliable: 3,
            ..late
        };
        for (join, sent, admitted) in [
            (late, 1, RxAdmit::Stale),
            (anew, 3, RxAdmit::Accept),
            (sn0(), 0, RxAdmit::Accept),
        ] {
            assert_eq!(d.ingest_join(ZID_A, SRC_A, join, 2), JoinOutcome::Refreshed);
            let judged = d.admit_member_head(SRC_A, frame_head(true, sent), 3);
            assert_eq!(judged.verdict(), Some(admitted), "{sent}");
        }
    }

    /// Under zenoh's rule a known member's JOIN is a message heard from it and moves no number:
    /// what it has admitted stays stale, and the JOIN alone keeps the member past a lease. Turned
    /// red by a JOIN that seeds the gate, or by one that is not heard.
    #[test]
    fn a_members_join_is_heard_and_moves_no_number_under_zenohs_rule() {
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        if !ZENOH_JOIN_RULE_BUILT {
            return;
        }
        let (mut d, late) = member_past_its_join();
        assert_eq!(
            d.meet_join(heard(ZID_A, SRC_A, late, true, 4_000), |_, _| {}),
            JoinMet {
                left: None,
                outcome: JoinOutcome::Refreshed
            }
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 1), 4_001)
                .verdict(),
            Some(RxAdmit::Stale)
        );
        let (mut d, late) = member_past_its_join();
        assert_eq!(d.sweep_with(5_000, |_| {}, |_| {}), 0);
        let heard_late = d.meet_join(heard(ZID_A, SRC_A, late, true, 6_000), |_, _| {});
        assert_eq!(heard_late.outcome, JoinOutcome::Refreshed);
        assert_eq!(d.sweep_with(10_500, |_| {}, |_| {}), 0, "heard at 6,000");
        assert_eq!(
            d.sweep_with(15_500, |_| {}, |_| {}),
            1,
            "CONTROL: the lease still runs"
        );
    }

    /// zenoh's rule is in a build only where its domain of `group-join-rule` holds it: a session
    /// of zenoh's own snapshot judges by zenoh-pico's rule in a build of that rule alone, so the
    /// code of zenoh's is reached by no session there. Turned red by a constant that reads another
    /// value's place, or a snapshot that reaches a rule the domain leaves out.
    #[test]
    fn a_build_judges_zenohs_rule_only_where_its_domain_holds_it() {
        use crate::policy::{GroupJoinRule, Original, SessionPolicy};
        use crate::policy_binding::PolicyValue;
        assert_eq!(
            ZENOH_JOIN_RULE_BUILT,
            GroupJoinRule::DOMAIN.contains(GroupJoinRule::Zenoh)
        );
        let zenohs = SessionPolicy::of_original(Original::Zenoh).group_join_rule();
        let expected = if ZENOH_JOIN_RULE_BUILT {
            GroupJoinRule::Zenoh
        } else {
            GroupJoinRule::Pico
        };
        assert_eq!(zenohs, expected);
        assert_eq!(
            SessionPolicy::of_original(Original::ZenohPico).group_join_rule(),
            GroupJoinRule::Pico
        );
    }

    /// The group's `known-peer-mismatch`, each value the build's domain holds: a leg of the
    /// non-default tests builds the domain of both (`WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_*`).
    mod known_peer_mismatch {
        use super::*;

        /// A read ends the session only in a build whose domain holds `end-transport`. Turned red
        /// by a constant that reads another value's place in the domain.
        #[test]
        fn a_read_ends_the_session_only_where_the_domain_holds_end_transport() {
            use crate::policy::KnownPeerMismatch;
            use crate::policy_binding::PolicyValue;
            assert_eq!(
                MISMATCH_ENDS_TRANSPORT,
                KnownPeerMismatch::DOMAIN.contains(KnownPeerMismatch::EndTransport)
            );
        }

        /// A running table under `known-peer-mismatch` = `mismatch`, holding the member at `SRC_A`
        /// admitted by a JOIN of `sn0()` at 0; `None` where the build's domain leaves the value out
        /// (a build that serves one upstream alone holds that upstream's value alone).
        fn member_under(
            mismatch: crate::policy::KnownPeerMismatch,
        ) -> Option<MulticastDispatcher<4>> {
            use crate::policy_binding::PolicyValue;
            if !crate::policy::KnownPeerMismatch::DOMAIN.contains(mismatch) {
                return None;
            }
            let mut d = running_with::<4>(MulticastConfig {
                known_peer_mismatch: crate::policy_binding::Bound::select(mismatch)
                    .expect("inside the domain"),
                ..MulticastConfig::new(5_000)
            });
            assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
            Some(d)
        }

        /// A member's JOIN of another lease is one it can no longer be read by under zenoh's rule:
        /// counted, and met by the group's `known-peer-mismatch`. `forget-peer` lets the member go,
        /// told as `CapabilitiesChanged`, and the group runs on; `end-transport` ends the session,
        /// every member released and none told, its link's release owed once. Each value the build's
        /// domain holds is read. Turned red by a changed JOIN that keeps the member, by an end that
        /// tells a departure or owes no release, or by a forget that ends the session.
        #[test]
        fn meets_a_members_changed_join_under_zenohs_rule() {
            use crate::policy::KnownPeerMismatch;
            // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
            if !ZENOH_JOIN_RULE_BUILT {
                return;
            }
            let changed = JoinBaseline {
                lease_ms: 4_999,
                ..sn0()
            };
            let mut read = 0;
            if let Some(mut d) = member_under(KnownPeerMismatch::ForgetPeer) {
                read += 1;
                let row = d.peer_index_by_src(SRC_A);
                let mut evicted = None;
                let met = d.meet_join(heard(ZID_A, SRC_A, changed, true, 1), |idx, _| {
                    evicted = Some(idx)
                });
                assert_eq!(evicted, row, "the member's row is handed over first");
                assert_eq!(
                    met.left.map(|lost| lost.reason),
                    Some(MulticastPeerLostReason::CapabilitiesChanged)
                );
                assert_eq!(met.outcome, JoinOutcome::Refused(JoinRefuse::TermsChanged));
                assert_eq!(d.active_peers(), 0);
                assert_eq!(d.incompatible_joins(), 1);
                assert!(d.is_running(), "the group runs on");
                assert_eq!(d.take_owed_duties(), NO_LINK_DUTY);
            }
            if let Some(mut d) = member_under(KnownPeerMismatch::EndTransport) {
                read += 1;
                let met = d.meet_join(heard(ZID_A, SRC_A, changed, true, 1), |_, _| {
                    panic!("an ended session tells no member's departure")
                });
                assert_eq!(
                    met,
                    JoinMet {
                        left: None,
                        outcome: JoinOutcome::Refused(JoinRefuse::EndedTransport)
                    }
                );
                assert_eq!(d.incompatible_joins(), 1);
                assert!(!d.is_running(), "the session ended");
                assert_eq!(d.active_peers(), 0, "every member released");
                assert_eq!(d.take_owed_duties(), RELEASE_LINK);
                assert_eq!(d.take_owed_duties(), NO_LINK_DUTY, "owed once");
            }
            assert!(read >= 1, "the build's domain holds a value");
        }

        /// Under zenoh's rule another node's JOIN at a member's address ends the session under
        /// `end-transport`, as zenoh's reader fails on a JOIN of another id
        /// (`io/zenoh-transport/src/multicast/rx.rs` @ `|| join.zid != peer.zid`), and admits that
        /// node in the member's place under `forget-peer`. Neither is counted incompatible. Each value
        /// the build's domain holds is read. Turned red by a replacement that survives
        /// `end-transport`.
        #[test]
        fn meets_another_nodes_join_at_a_members_address() {
            use crate::policy::KnownPeerMismatch;
            // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
            if !ZENOH_JOIN_RULE_BUILT {
                return;
            }
            let mut read = 0;
            if let Some(mut d) = member_under(KnownPeerMismatch::EndTransport) {
                read += 1;
                let met = d.meet_join(heard(ZID_B, SRC_A, sn0(), true, 1), |_, _| {
                    panic!("an ended session tells no member's departure")
                });
                assert_eq!(
                    met.outcome,
                    JoinOutcome::Refused(JoinRefuse::EndedTransport)
                );
                assert!(!d.is_running());
                assert_eq!(d.incompatible_joins(), 0);
            }
            // A session that begins at the address says that the member is over: it ended by its own word.
            if let Some(mut d) = member_under(KnownPeerMismatch::EndTransport) {
                let begins = HeardJoin {
                    begins: true,
                    ..heard(ZID_B, SRC_A, sn0(), true, 1)
                };
                let met = d.meet_join(begins, |_, _| {});
                assert_eq!(
                    met.left.map(|lost| lost.reason),
                    Some(MulticastPeerLostReason::Closed)
                );
                assert_eq!(met.outcome, JoinOutcome::Admitted);
                assert!(d.is_running());
            }
            if let Some(mut d) = member_under(KnownPeerMismatch::ForgetPeer) {
                read += 1;
                let met = d.meet_join(heard(ZID_B, SRC_A, sn0(), true, 1), |_, _| {});
                assert_eq!(
                    met.left.map(|lost| lost.reason),
                    Some(MulticastPeerLostReason::Replaced)
                );
                assert_eq!(met.outcome, JoinOutcome::Admitted);
                assert_eq!(d.peer_zid_by_src(SRC_A), Some(ZID_B.as_slice()));
                assert_eq!(d.incompatible_joins(), 0);
            }
            assert!(read >= 1, "the build's domain holds a value");
        }

        /// A JOIN of terms the node does not share, which the rule says its member can no longer be
        /// read by, ends the session under `end-transport` whichever rule judged it, and lets the
        /// member go under `forget-peer`. Each value the build's domain holds is read. Turned red by
        /// a refused JOIN that lets its member go under `end-transport`.
        #[test]
        fn meets_a_join_of_unshared_terms() {
            use crate::policy::KnownPeerMismatch;
            let refused = HeardJoin {
                terms: JoinTerms::Refused { lets_go: true },
                ..heard(ZID_A, SRC_A, sn0(), false, 1)
            };
            let mut read = 0;
            if let Some(mut d) = member_under(KnownPeerMismatch::EndTransport) {
                read += 1;
                let met = d.meet_join(refused, |_, _| {
                    panic!("an ended session tells no member's departure")
                });
                assert_eq!(
                    met.outcome,
                    JoinOutcome::Refused(JoinRefuse::EndedTransport)
                );
                assert!(!d.is_running());
                assert_eq!(d.take_owed_duties(), RELEASE_LINK);
            }
            if let Some(mut d) = member_under(KnownPeerMismatch::ForgetPeer) {
                read += 1;
                let met = d.meet_join(refused, |_, _| {});
                assert_eq!(
                    met.left.map(|lost| lost.reason),
                    Some(MulticastPeerLostReason::CapabilitiesChanged)
                );
                assert_eq!(met.outcome, JoinOutcome::Refused(JoinRefuse::TermsChanged));
                assert!(d.is_running());
            }
            assert!(read >= 1, "the build's domain holds a value");
        }
    }

    /// Terms a member's JOIN is heard by (`JoinTerms::OfMember`): the member's JOIN is heard,
    /// and a JOIN of them from an address no member holds is refused and counted, as zenoh reads
    /// a batch size at a node's admission alone. Turned red by a member's JOIN of another batch
    /// size that is refused, or a new node admitted by one.
    #[test]
    fn a_join_of_another_batch_size_is_heard_from_a_member_and_admits_no_node() {
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        if !ZENOH_JOIN_RULE_BUILT {
            return;
        }
        let of_member = |zid: SessionZid, src: SocketAddr, now_ms: u64| HeardJoin {
            terms: JoinTerms::OfMember {
                baseline: sn0(),
                qos_next_sns: None,
            },
            ..heard(zid, src, sn0(), true, now_ms)
        };
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let met = d.meet_join(of_member(ZID_A, SRC_A, 1), |_, _| {
            panic!("the member is heard")
        });
        assert_eq!(met.outcome, JoinOutcome::Refreshed);
        assert!(d.is_running());
        let met = d.meet_join(of_member(ZID_B, SRC_B, 2), |_, _| {
            panic!("no member stands at the address")
        });
        assert_eq!(met.outcome, JoinOutcome::Refused(JoinRefuse::Unshared));
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.incompatible_joins(), 1);
    }

    /// A forward jump on the reliable channel is named as such, for a frame
    /// and a fragment alike (one gate judges both heads), and moves the
    /// baseline as an admitted head does; a jump on the best-effort channel
    /// is admitted alike. Turned red by a gate that folds a jump into
    /// `Accept`, or by a baseline left behind the jumping head.
    #[test]
    fn a_reliable_jump_is_named_and_a_best_effort_one_is_admitted() {
        let mut d = running_dispatcher::<4>(5_000);
        let baseline = JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 10,
            next_sn_best_effort: 100,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        let accepted = d.admit_member_head(SRC_A, frame_head(true, 10), 1);
        assert_eq!(
            accepted.verdict(),
            Some(RxAdmit::Accept),
            "CONTROL: no jump"
        );
        let jumped = d.admit_member_head(SRC_A, frame_head(true, 14), 2);
        assert_eq!(jumped.verdict(), Some(RxAdmit::Gap { missing: 3 }));
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 15), 3)
                .verdict(),
            Some(RxAdmit::Accept),
            "the jumping frame is the new baseline"
        );
        let best_effort = d.admit_member_head(SRC_A, frame_head(false, 105), 4);
        assert_eq!(
            best_effort.verdict(),
            Some(RxAdmit::Gap { missing: 5 }),
            "a best-effort jump is admitted"
        );
        let peer_idx = d.peer_index_by_src(SRC_A).expect("admitted");
        let fragment = d.admit_member_head(SRC_A, frame_head(true, 18), 5);
        assert_eq!(
            fragment,
            HeadIngest::Judged {
                peer_idx,
                sn_mask: sn::mask_from_res(0x02),
                verdict: RxAdmit::Gap { missing: 2 },
            }
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(false, 106), 6)
                .verdict(),
            Some(RxAdmit::Accept),
            "the best-effort jump is that channel's new baseline"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 19), 7)
                .verdict(),
            Some(RxAdmit::Accept),
            "the jumping fragment is the new baseline"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 19), 8)
                .verdict(),
            Some(RxAdmit::Stale),
            "a stale head is no gap"
        );
    }

    // ── multicast Fragment SN gate (zenoh-pico
    //    _z_multicast_handle_fragment_inner channel-gate parity) ──

    /// A fragment from an address that never JOINed is dropped (pico
    /// "Dropping Z_FRAGMENT from unknown peer").
    #[test]
    fn fragment_from_unknown_peer_is_dropped() {
        let d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0),
            HeadIngest::UnknownPeer
        );
    }

    /// A fragment while the session is not Running is not admitted.
    #[test]
    fn fragment_refused_when_session_not_running() {
        let d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0),
            HeadIngest::SessionNotRunning
        );
    }

    /// Fragments ride the SAME per-channel SN ring as data frames (pico
    /// gates both through `_z_sn_precedes` over one `_sn_rx_sns` tracker):
    /// an admitted fragment advances the channel baseline, a replay of its
    /// SN is out of order, and a following data frame continues the ring
    /// the fragment advanced.
    #[test]
    fn fragment_gate_shares_the_frame_sn_ring() {
        let mut d = running_dispatcher::<4>(5_000);
        let baseline = JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 42,
            next_sn_best_effort: 0,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        let admitted = d.admit_member_head(SRC_A, frame_head(true, 42), 10);
        assert!(
            matches!(admitted, HeadIngest::Judged { sn_mask, verdict: RxAdmit::Accept, .. }
                if sn_mask == sn::mask_from_res(0x02)),
            "first fragment at the advertised next_sn is admitted with the peer ring mask"
        );
        assert!(
            matches!(
                d.admit_member_head(SRC_A, frame_head(true, 42), 20),
                HeadIngest::Judged {
                    verdict: RxAdmit::Stale,
                    ..
                }
            ),
            "duplicate fragment SN must be stale"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 43), 30)
                .verdict(),
            Some(RxAdmit::Accept),
            "a data frame continues the ring the fragment advanced"
        );
    }

    /// A dispatcher built over an atomic word, as a host whose links keep their gates in one
    /// names it, judges a member as one over a cell does: its frames and fragments on the ring its
    /// JOIN states, a duplicate out of order, and its re-JOIN re-seeding the gate. Turned red by a
    /// member's gate judged on another ring than its JOIN's (the fragment's mask, the seam), or by a
    /// re-JOIN that leaves the baseline the frames moved.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_dispatcher_over_an_atomic_word_judges_its_members_as_over_a_cell() {
        let mut d = MulticastDispatcher::<4, FixedTable, core::sync::atomic::AtomicU64>::new(
            MulticastConfig::new(5_000),
        );
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        let baseline = JoinBaseline {
            sn_res: 0x00,
            next_sn_reliable: 0x7F,
            next_sn_best_effort: 0,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0x7F), 10)
                .verdict(),
            Some(RxAdmit::Accept)
        );
        assert!(
            matches!(
                d.admit_member_head(SRC_A, frame_head(true, 0), 20),
                HeadIngest::Judged { sn_mask, verdict: RxAdmit::Accept, .. } if sn_mask == sn::mask_from_res(0x00)
            ),
            "the fragment past the seam of the JOIN's ring, under that ring"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 30)
                .verdict(),
            Some(RxAdmit::Stale),
            "a duplicate is stale"
        );
        let rejoin = JoinBaseline {
            next_sn_reliable: 0x7F,
            ..baseline
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, rejoin, 40),
            JoinOutcome::Refreshed
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0x7F), 50)
                .verdict(),
            Some(RxAdmit::Accept),
            "the re-JOIN's seed makes a frame heard before the next one"
        );
    }

    /// A stale fragment is dropped but STILL refreshes the peer's lease
    /// (pico `_received = true` precedes the SN gate — liveness is
    /// independent of data validity, same as the frame gate).
    #[test]
    fn out_of_order_fragment_still_refreshes_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert_eq!(d.sweep(0), 0, "the admission's walk");
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 100),
            HeadIngest::Judged {
                verdict: RxAdmit::Accept,
                ..
            }
        ));
        assert_eq!(d.sweep_with(5_000, |_| {}, |_| {}), 0);
        // The replay: dropped, lease refreshed. The receipt before it alone would have lost the
        // member by `held`.
        let (replayed, held, lost) = (4_900, 5_200, 10_000);
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(true, 0), replayed),
            HeadIngest::Judged {
                verdict: RxAdmit::Stale,
                ..
            }
        ));
        assert_eq!(d.sweep(held), 0, "stale fragment is still liveness");
        assert_eq!(d.sweep(lost), 1, "lease from the replay then lapses");
    }

    /// The reliable and best-effort fragment gates are independent
    /// channels (two baselines per peer, like the frame gate).
    #[test]
    fn fragment_sn_channels_are_independent() {
        let mut d = running_dispatcher::<4>(5_000);
        let baseline = JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 10,
            next_sn_best_effort: 100,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        d.ingest_join(ZID_A, SRC_A, baseline, 0);
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(true, 10), 1),
            HeadIngest::Judged {
                verdict: RxAdmit::Accept,
                ..
            }
        ));
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(false, 10), 2),
            HeadIngest::Judged {
                verdict: RxAdmit::Stale,
                ..
            }
        ));
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(false, 100), 3),
            HeadIngest::Judged {
                verdict: RxAdmit::Accept,
                ..
            }
        ));
    }

    /// `sweep_with` reports each expired peer's pool-slot index BEFORE the
    /// slot recycles — the hook the reassembly host aborts evicted peers'
    /// chains on (a recycled index must never continue a dead peer's
    /// chain).
    ///
    /// It pins BOTH observers, because they answer different questions and
    /// only one of them is reportable to an application: the index is a
    /// private slot key, the departure is the peer's wire identity, handed up
    /// by the peer machine's `emit_peer_lost`.
    #[test]
    fn sweep_with_reports_evicted_slot_indices() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // slot 0
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        d.ingest_join(ZID_B, SRC_B, sn0(), 4_000); // slot 1
        let mut evicted = std::vec::Vec::new();
        let mut departed = std::vec::Vec::new();
        assert_eq!(
            d.sweep_with(6_000, |idx| evicted.push(idx), |lost| departed.push(lost)),
            1
        );
        assert_eq!(evicted, [0], "only the lapsed peer's slot is reported");
        assert_eq!(d.peer_index_by_src(SRC_B), Some(1));
        assert_eq!(d.peer_index_by_src(SRC_A), None, "evicted slot is freed");
        // The departure names A, not B, and calls it an INFERENCE. Asserted at
        // this layer and not only at the drive loops because this is where the
        // read-before-`evict()` ordering lives: reading after would report an
        // empty zid, and the loops could not tell the difference.
        assert_eq!(departed.len(), 1);
        assert_eq!(departed[0].peer.as_slice(), ZID_A.as_slice());
        assert_eq!(
            departed[0].reason,
            MulticastPeerLostReason::LeaseExpired,
            "a lapsed lease is silence, not an announcement",
        );
    }

    /// A peer dropped by address hands its slot index to the eviction observer
    /// while the slot is still its own, with the departure beside it; an
    /// address that holds no peer reports neither.
    #[test]
    fn drop_by_src_evicting_reports_the_dropped_slot_index() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // slot 0
        d.ingest_join(ZID_B, SRC_B, sn0(), 0); // slot 1
        let mut evicted = std::vec::Vec::new();
        let mut departed = std::vec::Vec::new();
        assert!(d.drop_by_src_evicting(
            SRC_B,
            MulticastPeerLostReason::CapabilitiesChanged,
            |idx, _| evicted.push(idx),
            |lost| departed.push(lost),
        ));
        assert_eq!(evicted, [1], "B's slot, reported before it was freed");
        assert_eq!(d.peer_index_by_src(SRC_B), None);
        assert_eq!(d.peer_index_by_src(SRC_A), Some(0));
        assert_eq!(departed.len(), 1);
        assert_eq!(departed[0].peer.as_slice(), ZID_B.as_slice());
        assert_eq!(
            departed[0].reason,
            MulticastPeerLostReason::CapabilitiesChanged
        );

        assert!(!d.drop_by_src_evicting(
            SRC_B,
            MulticastPeerLostReason::CapabilitiesChanged,
            |idx, _| evicted.push(idx),
            |lost| departed.push(lost),
        ));
        assert_eq!(evicted, [1], "no peer at the address, no index");
        assert_eq!(departed.len(), 1);
    }

    /// R311y784 — the announced-departure twin: an explicit Close reports the
    /// peer with the OTHER reason, and an unattributable Close reports nothing.
    ///
    /// The second half is the one worth having. A stale datagram from an
    /// address that holds no peer must not manufacture a departure event; a
    /// naive implementation that fired the observer next to the `bool` return
    /// would invent one for every Close that missed.
    #[test]
    fn close_by_src_with_reports_only_an_attributable_departure() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);

        let mut departed = std::vec::Vec::new();
        assert!(d.close_by_src_with(SRC_A, |lost| departed.push(lost)));
        assert_eq!(departed.len(), 1);
        assert_eq!(departed[0].peer.as_slice(), ZID_A.as_slice());
        assert_eq!(
            departed[0].reason,
            MulticastPeerLostReason::Closed,
            "the peer said so; that is not an inference",
        );

        // Same address, now free: a second Close is unattributable.
        let mut again = std::vec::Vec::new();
        assert!(!d.close_by_src_with(SRC_A, |lost| again.push(lost)));
        assert!(
            again.is_empty(),
            "a Close from an address holding no peer must not invent a departure",
        );
    }

    /// The three ways a member leaves (a Close, a dropped address, a lease that ran out) are one
    /// departure: its row is free for the next member, its address names no row, it is counted
    /// out, and it is told once under its own reason.
    #[test]
    fn every_way_a_member_leaves_frees_its_row_and_counts_it_out() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // slot 0
        d.ingest_join(ZID_B, SRC_B, sn0(), 0); // slot 1
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        assert_eq!(d.active_peers(), 2);
        let mut departed = std::vec::Vec::new();

        assert!(d.close_by_src_with(SRC_A, |lost| departed.push(lost)));
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_index_by_src(SRC_A), None);
        d.ingest_join(ZID_C, SRC_C, sn0(), 1_000);
        assert_eq!(
            d.peer_index_by_src(SRC_C),
            Some(0),
            "the row a Close freed is the next member's"
        );

        assert!(d.drop_by_src_evicting(
            SRC_B,
            MulticastPeerLostReason::CapabilitiesChanged,
            |_, _| {},
            |lost| departed.push(lost),
        ));
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_index_by_src(SRC_B), None);

        // C was heard at 1_000 under a lease of 5_000.
        assert_eq!(d.sweep_with(10_000, |_| {}, |lost| departed.push(lost)), 1);
        assert_eq!(d.active_peers(), 0);
        assert_eq!(d.peer_index_by_src(SRC_C), None);

        let told: std::vec::Vec<_> = departed
            .iter()
            .map(|lost| (lost.peer.as_slice().to_vec(), lost.reason))
            .collect();
        assert_eq!(
            told,
            [
                (ZID_A.as_slice().to_vec(), MulticastPeerLostReason::Closed),
                (
                    ZID_B.as_slice().to_vec(),
                    MulticastPeerLostReason::CapabilitiesChanged
                ),
                (
                    ZID_C.as_slice().to_vec(),
                    MulticastPeerLostReason::LeaseExpired
                ),
            ]
        );
    }

    // ── the group's fragment ingest — the shared multicast fragment-RX
    //    pipeline (SN gate -> chain key -> reassembly -> the chain walked lent) ──

    #[cfg(all(
        feature = "reassembly",
        feature = "codec-push",
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close"
    ))]
    mod fragment_pipeline {
        use super::*;
        use crate::driver_loop::{
            DriverLoopOutcome, EventSink, InPlaceRecord, IterationEvent, ReassemblyDropReason,
            RecordKind,
        };
        use crate::frame_encode::encode_frame_with_push;
        use crate::inbound::{parse_inbound, InboundFrame};
        use crate::push_build::build_push_literal;
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};
        use std::vec::Vec;

        /// The serialized NetworkMessage batch a data frame would carry —
        /// the bytes TX-side fragmentation splits. Built through the
        /// production encoders (push -> frame -> parse back the payload)
        /// so the fixture cannot drift from the wire shape.
        fn push_batch_bytes(keyexpr: &str, payload: &[u8]) -> Vec<u8> {
            let push = build_push_literal(keyexpr, payload).expect("push fixture");
            let frame = encode_frame_with_push(0, push, true);
            let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&frame) else {
                panic!("frame fixture must parse");
            };
            payload.into_vec()
        }

        fn reasm() -> ReassemblyDispatcher<4, 4096> {
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000))
        }

        /// A DEFAULT-band fragment that carries no chain-boundary markers.
        fn frag(
            src: SocketAddr,
            reliable: bool,
            sn: u64,
            more: bool,
            payload: &[u8],
        ) -> GroupFragment<'_> {
            GroupFragment {
                src,
                reliable,
                sn,
                more,
                priority: crate::qos::Priority::DEFAULT,
                markers: crate::extfragment::FragmentMarkers::NONE,
                payload,
            }
        }

        /// The group's fragment ingest, as its receive runs it: the chain a fragment completes is
        /// walked where it was staged and its records lent to `on_event`.
        fn ingest_multicast_fragment<
            const MAX_PEERS: usize,
            M: MemberChains<W::Chains>,
            F,
            Grow: TableGrowth,
            W: MemberRow,
        >(
            dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
            reasm: &mut M,
            fragment: GroupFragment<'_>,
            now_ms: u64,
            on_event: &mut F,
        ) where
            F: EventSink + ?Sized,
        {
            ingest_multicast_fragment_in_place(
                &mut TableRef::of(dispatcher),
                reasm,
                fragment,
                now_ms,
                crate::group_hold::Held::of(on_event),
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                &mut |_: &[u8], _: &crate::network_message::RecordClass<'_>| {},
            );
        }

        /// What the pipeline handed: each completed chain as its frame's reliability, SN and
        /// record count (a chain's records end at `end_records`, an empty chain is an empty
        /// frame), and each drop reason.
        #[derive(Default)]
        struct Captured {
            payloads: Vec<(bool, u64, usize)>,
            drops: Vec<ReassemblyDropReason>,
            overlong: Vec<crate::network_message::Answered>,
            /// The members whose answers came in part, and what each answers.
            coming: Vec<(Option<SessionZid>, crate::network_message::Answered)>,
            /// The members whose answers may have been lost, and the last one named.
            missed: Vec<Option<SessionZid>>,
            named: Option<SessionZid>,
            open: Option<(bool, u64, usize)>,
        }

        impl EventSink for Captured {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                match event {
                    IterationEvent::Poll(DriverLoopOutcome::FramePayload {
                        reliable, sn, ..
                    }) => self.payloads.push((*reliable, *sn, 0)),
                    IterationEvent::ReassemblyDropped(reason) => self.drops.push(reason),
                    IterationEvent::AnswerOverlong(answered) => self.overlong.push(answered),
                    IterationEvent::AnswerComes(answered) => {
                        self.coming.push((self.named, answered))
                    }
                    IterationEvent::AnswersMissed(_) => self.missed.push(self.named),
                    IterationEvent::MulticastSource(member) => self.named = Some(member),
                    _ => {}
                }
            }

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                let (_, _, records) = self.open.get_or_insert((record.reliable(), record.sn(), 0));
                *records += 1;
            }

            fn end_records(&mut self) {
                if let Some(chain) = self.open.take() {
                    self.payloads.push(chain);
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        /// A row that holds its member's buffers, heap ones.
        #[cfg(feature = "alloc")]
        type OwnRow = crate::member_row::RowWithChains<
            core::cell::Cell<u64>,
            crate::face_rejoin::PeerRejoin<crate::chain_staging::HeapChain<4096>>,
        >;

        /// What the members of a table of [`OwnRow`]s claim their buffers of, four at most.
        #[cfg(feature = "alloc")]
        type OwnChains =
            crate::face_rejoin::MemberRejoin<4, 4096, crate::chain_staging::HeapStaging<4, 4096>>;

        #[cfg(feature = "alloc")]
        fn own_chains() -> OwnChains {
            OwnChains::new(crate::chain_staging::BuildsOwnStorage::new())
        }

        #[cfg(feature = "alloc")]
        fn claims_left(chains: &OwnChains) -> usize {
            crate::chain_staging::ChainStaging::available(chains.staging())
        }

        /// A running table of one fixed row that grows to four, each holding its member's buffers,
        /// with the members at `SRC_A` (the fixed row) and `SRC_B` (the first grown one).
        #[cfg(feature = "alloc")]
        fn two_own_members() -> MulticastDispatcher<1, GrowingTable, OwnRow> {
            let mut d = MulticastDispatcher::<1, GrowingTable, OwnRow>::new_keyed(
                MulticastConfig::new(5_000).with_max_sessions(Some(4)),
                crate::table_hasher::TableHasher::from_seeds(1, 2),
            );
            assert_eq!(d.create(), OPEN_LINK);
            assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            d.ingest_join(ZID_B, SRC_B, sn0(), 0);
            assert_eq!(
                d.peers.len(),
                2,
                "CONTROL: the second member's row is grown"
            );
            d
        }

        /// Members whose fragments interleave on the same sequence numbers each rejoin in their own
        /// row of the table, a grown one as a fixed one: the row that admitted a member is the one
        /// its message is staged in, so a table that grows needs no second one to grow with it.
        /// Turned red by a fragment staged in another member's row, or dropped for a grown one
        /// (`member_chains_mut`).
        #[cfg(feature = "alloc")]
        #[test]
        fn each_member_rejoins_its_message_in_its_row_of_the_table() {
            let mut d = two_own_members();
            let mut chains = own_chains();
            let batch = push_batch_bytes("demo/mc", b"in-the-members-row");
            let (head, tail) = batch.split_at(batch.len() / 2);
            let mut cap = Captured::default();
            for src in [SRC_A, SRC_B] {
                ingest_multicast_fragment(
                    &mut d,
                    &mut chains,
                    frag(src, true, 0, true, head),
                    0,
                    &mut cap,
                );
            }
            assert_eq!(claims_left(&chains), 2, "a buffer for each member");
            for src in [SRC_A, SRC_B] {
                ingest_multicast_fragment(
                    &mut d,
                    &mut chains,
                    frag(src, true, 1, false, tail),
                    1,
                    &mut cap,
                );
            }
            assert_eq!(cap.payloads, [(true, 1, 1), (true, 1, 1)]);
            assert!(cap.drops.is_empty());
            assert_eq!(claims_left(&chains), 4);
        }

        /// A member's reply names the request it answers with its first part, and past the group's bound
        /// ahead of the drop, as a link's does, and the member first, whose answer a get of one node
        /// waits for. The CONTROL is
        /// its Push past the bound, which names none. Turned red by a member's drop that hands nothing
        /// of what it answered, or not whose it was (`MemberChains::hand`).
        #[cfg(all(feature = "alloc", feature = "codec-response"))]
        #[test]
        fn a_members_reply_past_the_bound_names_its_request() {
            use crate::network_message::Answered;
            use wz_codecs::wire_const::{N_MID_PUSH, N_MID_RESPONSE};
            let mut d = two_own_members();
            let mut chains = own_chains();
            chains.bound_messages(8);
            let mut cap = Captured::default();
            // The id is a variable-length integer: 300 is the two bytes after the header.
            let reply: &[u8] = &[N_MID_RESPONSE, 0xac, 0x02, 0];
            for (at, head) in [&[N_MID_PUSH, 0, 0, 0], reply].into_iter().enumerate() {
                let sn = 2 * at as u64;
                for (sn, more, part) in [(sn, true, head), (sn + 1, false, &[0; 8])] {
                    ingest_multicast_fragment(
                        &mut d,
                        &mut chains,
                        frag(SRC_B, true, sn, more, part),
                        0,
                        &mut cap,
                    );
                }
                assert_eq!(cap.drops.len(), at + 1);
            }
            assert_eq!(cap.drops, [ReassemblyDropReason::CapacityOverflow; 2]);
            let told = usize::from(crate::session_tables::MAY_TELL_CUT);
            let request = Answered::Request(300);
            assert_eq!(cap.coming[..], [(Some(ZID_B), request)][..told]);
            assert_eq!(cap.overlong[..], [request][..told]);
            assert_eq!(cap.named, [ZID_B].into_iter().take(told).next());
        }

        /// A member's message that finds no buffer free is told as one that may have carried an
        /// answer, its member named, and not where it came best-effort, as no answer does unless it is
        /// asked to. Turned red by a drop for want of a buffer that the log alone is told of
        /// (`MemberChains::hand`).
        #[cfg(feature = "alloc")]
        #[test]
        fn a_members_message_no_buffer_is_free_for_may_have_answered() {
            let mut d = two_own_members();
            let mut chains = crate::face_rejoin::MemberRejoin::<
                1,
                4096,
                crate::chain_staging::HeapStaging<1, 4096>,
            >::new(crate::chain_staging::BuildsOwnStorage::new());
            let mut cap = Captured::default();
            for (src, reliable) in [(SRC_A, true), (SRC_B, false), (SRC_B, true)] {
                assert!(cap.missed.is_empty(), "a buffer free, or best-effort");
                ingest_multicast_fragment(
                    &mut d,
                    &mut chains,
                    frag(src, reliable, 0, true, b"ab"),
                    0,
                    &mut cap,
                );
            }
            assert_eq!(cap.drops, [ReassemblyDropReason::PoolExhausted; 2]);
            let told = usize::from(crate::session_tables::MAY_TELL_CUT);
            assert_eq!(cap.missed[..], [Some(ZID_B)][..told]);
        }

        /// A frame a member sends between two fragments of its message on their channel ends the
        /// message, and the message after the frame is read whole. The CONTROL is the test above,
        /// whose fragments follow each other. Turned red by a member's fragment judged against the
        /// last number of its channel alone, which joins the two parts across the frame.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_members_frame_between_two_fragments_ends_its_message() {
            let mut d = two_own_members();
            let mut chains = own_chains();
            let batch = push_batch_bytes("demo/mc", b"in-the-members-row");
            let (head, tail) = batch.split_at(batch.len() / 2);
            let mut cap = Captured::default();
            ingest_multicast_fragment(
                &mut d,
                &mut chains,
                frag(SRC_A, true, 0, true, head),
                0,
                &mut cap,
            );
            let frame = crate::peer_row::RxHead {
                priority: crate::qos::Priority::DEFAULT,
                reliable: true,
                sn: 1,
            };
            assert!(
                matches!(
                    d.admit_member_head(SRC_A, frame, 0),
                    HeadIngest::Judged {
                        verdict: RxAdmit::Accept,
                        ..
                    }
                ),
                "CONTROL: the frame is the next on the channel"
            );
            for (sn, more, part) in [(2, true, head), (3, false, tail)] {
                ingest_multicast_fragment(
                    &mut d,
                    &mut chains,
                    frag(SRC_A, true, sn, more, part),
                    0,
                    &mut cap,
                );
            }
            assert_eq!(cap.payloads, [(true, 3, 1)], "the message after the frame");
            assert_eq!(cap.drops, [ReassemblyDropReason::OutOfOrder]);
            assert_eq!(claims_left(&chains), 4, "no buffer is kept");
        }

        /// A member let go of at its lease gives its row's buffers back, and a session that ends
        /// empties every row that holds one, the grown ones with their rows: what the rows held
        /// may be claimed again once the chains are told (`MemberRejoin::let_go_every`). Turned red
        /// by a sweep that does not hand the row's buffers (`sweep_one`), by a release that leaves
        /// one in a row (`PeerSlot::leave`), or by a `let_go_every` that leaves one counted.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_rows_buffers_go_with_its_member_and_with_its_session() {
            let part = |src| frag(src, true, 0, true, b"part");
            let mut d = two_own_members();
            let mut chains = own_chains();
            let mut cap = Captured::default();
            ingest_multicast_fragment(&mut d, &mut chains, part(SRC_A), 0, &mut cap);
            assert_eq!(d.sweep(0), 0, "the admissions' walk");
            ingest_multicast_fragment(&mut d, &mut chains, part(SRC_B), 3_000, &mut cap);
            assert_eq!(claims_left(&chains), 2, "CONTROL: each holds a buffer");
            let mut walk = LapseWalk::new();
            let lapsed = d.sweep_one(5_001, &mut walk, &mut |_, bufs| chains.let_go(bufs));
            assert!(lapsed.is_some(), "the first member's lease passed");
            assert_eq!(claims_left(&chains), 3, "its buffer is given back");

            d.ingest_join(ZID_A, SRC_A, sn0(), 5_001);
            ingest_multicast_fragment(&mut d, &mut chains, part(SRC_A), 5_001, &mut cap);
            assert_eq!(
                claims_left(&chains),
                2,
                "CONTROL: it came back and holds one"
            );
            assert!(d.stop().release());
            assert_eq!(d.peers.len(), 1, "the grown row went with the session");
            assert!(d
                .member_chains_mut(0)
                .is_some_and(|bufs| !bufs.holds(true, crate::qos::Priority::DEFAULT)));
            chains.let_go_every();
            assert_eq!(claims_left(&chains), 4);
        }

        /// A table states what its rows claim: a buffer for each channel of each member where the
        /// rows hold them, no bound where it grows, and none where its members' chains lie elsewhere. Turned
        /// red by a claim that does not read the row's type (`ChainClaims`).
        #[test]
        fn a_table_claims_what_its_rows_hold() {
            use crate::chain_staging::{ChainClaims, HeapChain};
            type Row = crate::member_row::RowWithChains<
                core::cell::Cell<u64>,
                crate::face_rejoin::PeerRejoin<HeapChain<4096>>,
            >;
            assert_eq!(
                <MulticastDispatcher<3, FixedTable, Row> as ChainClaims>::AT_ONCE,
                Some(3 * crate::sn::PEER_CHANNELS)
            );
            assert_eq!(<MulticastDispatcher<3> as ChainClaims>::AT_ONCE, Some(0));
            #[cfg(feature = "alloc")]
            {
                assert_eq!(
                    <MulticastDispatcher<3, GrowingTable, Row> as ChainClaims>::AT_ONCE,
                    None
                );
                assert_eq!(
                    <MulticastDispatcher<3, GrowingTable> as ChainClaims>::AT_ONCE,
                    Some(0)
                );
            }
        }

        /// A two-fragment chain over multicast reassembles and re-enters
        /// the frame-payload decode: the observer sees ONE FramePayload
        /// carrying the Push batch, and the channel ring advanced across
        /// both fragment SNs (a following frame continues it).
        #[test]
        fn two_fragment_chain_delivers_frame_payload() {
            let mut d = running_dispatcher::<4>(5_000);
            let baseline = JoinBaseline {
                sn_res: 0x02,
                next_sn_reliable: 5,
                next_sn_best_effort: 0,
                lease_ms: 5_000,
                whatami: WhatAmI::Peer,
            };
            d.ingest_join(ZID_A, SRC_A, baseline, 0);
            let mut r = reasm();

            let batch = push_batch_bytes("demo/mc", b"reassembled-over-multicast");
            let (head, tail) = batch.split_at(batch.len() / 2);

            let mut cap = Captured::default();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 5, true, head),
                    0,
                    &mut *on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 6, false, tail),
                    1,
                    &mut *on_event,
                );
            }
            assert_eq!(
                cap.payloads,
                [(true, 6, 1)],
                "exactly one reassembled FramePayload (1-message Push batch, final-fragment SN)"
            );
            assert!(cap.drops.is_empty());
            assert_eq!(r.active_chains(), 0, "slot reclaimed after completion");
            assert_eq!(
                d.admit_member_head(SRC_A, frame_head(true, 7), 2).verdict(),
                Some(RxAdmit::Accept),
                "the channel ring advanced across both fragment SNs"
            );
        }

        /// R2417 — the negotiation itself: what a beacon ANNOUNCES and what the
        /// slot STORES are related by `min(CURRENT, announced)`, and the three
        /// cases that differ are all here.
        ///
        /// The above-CURRENT case is the one worth pinning: a peer announcing a
        /// level this build does not implement must be read at the level this
        /// build DOES, not at its own — zenoh's
        /// `min(PatchType::CURRENT, join.ext_patch)` and pico's
        /// `msg->_patch < _Z_CURRENT_PATCH ? msg->_patch : _Z_CURRENT_PATCH`
        /// are that clamp, and a store-what-you-heard implementation passes
        /// every other case in this test.
        #[test]
        fn a_joins_patch_level_is_stored_as_the_negotiated_minimum() {
            let mut d = running_dispatcher::<4>(5_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            d.ingest_join(ZID_B, SRC_B, sn0(), 0);
            let a = d.peer_index_by_src(SRC_A).expect("A admitted");
            let b = d.peer_index_by_src(SRC_B).expect("B admitted");

            assert!(
                !d.peer_honours_fragment_markers(a),
                "a peer that has announced nothing yet is patch-0: the rules \
                 stay off until a beacon turns them on"
            );

            announce(&mut d, ZID_A, SRC_A, crate::extpatch::CURRENT_PATCH);
            assert!(d.peer_honours_fragment_markers(a));

            announce(&mut d, ZID_B, SRC_B, crate::extpatch::NO_PATCH);
            assert!(
                !d.peer_honours_fragment_markers(b),
                "an explicit patch-0 announcement is not the same as silence \
                 for the peer, but it is the same for the rules"
            );

            // Above this build's level: clamped DOWN, and the marker rules are
            // still on because CURRENT carries them.
            announce(&mut d, ZID_B, SRC_B, crate::extpatch::CURRENT_PATCH + 7);
            assert!(
                d.peer_honours_fragment_markers(b),
                "an announcement above CURRENT is read AT current, whose rules carry the markers"
            );

            // A recycled slot must not inherit the level: the direction that
            // matters is DOWN, since a stale patch-1 refuses a patch-0 peer's
            // whole chain for a marker it never promised.
            d.close_by_src(SRC_A);
            assert!(
                !d.peer_honours_fragment_markers(a),
                "eviction clears the negotiated level with the slot"
            );

            // A later JOIN that announces no level reads its member at none: every JOIN restates it.
            announce(&mut d, ZID_B, SRC_B, crate::extpatch::NO_PATCH);
            assert!(!d.peer_honours_fragment_markers(b));
        }

        /// R2417 — THE DISCRIMINATOR: the same marker-less chain start is
        /// REFUSED from a peer that announced the markers and ADMITTED from one
        /// that did not, and a marked chain start from the announcing peer is
        /// admitted.
        ///
        /// ## Why this shape and not three separate cases
        ///
        /// Everything is held equal except the thing under test. Both peers are
        /// on the SAME dispatcher and the SAME reassembly Router, run through
        /// the SAME entry point with the SAME bytes, the same SN and the same
        /// clock; the ONLY difference is the level their beacon announced. A
        /// per-peer gate is exactly the claim that this difference decides the
        /// outcome, so a test that varied the fixture too could not make it.
        ///
        /// Before this round the multicast path passed
        /// `FragmentMarkers::NONE` unconditionally and armed nothing, so all
        /// three legs below were the SAME leg: every chain was read
        /// marker-less. That is why leg 1 is a REFUSAL — it is the behaviour
        /// this transport did not have, in the direction both references have
        /// it (zenoh `multicast/rx.rs` @ "First fragment received without start
        /// marker", pico `multicast/rx.c` @ the
        /// `_Z_PATCH_HAS_FRAGMENT_MARKERS` block).
        #[test]
        fn the_marker_rules_run_only_for_the_peer_that_announced_them() {
            let mut d = running_dispatcher::<4>(5_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            d.ingest_join(ZID_B, SRC_B, sn0(), 0);
            announce(&mut d, ZID_A, SRC_A, crate::extpatch::CURRENT_PATCH);
            announce(&mut d, ZID_B, SRC_B, crate::extpatch::NO_PATCH);

            let batch = push_batch_bytes("demo/mc", b"per-peer-marker-gate");
            let (head, tail) = batch.split_at(batch.len() / 2);
            let none = crate::extfragment::FragmentMarkers::NONE;
            let first = crate::extfragment::FragmentMarkers {
                first: true,
                dropped: false,
            };

            // Leg 1 — the announcing peer, marker-less chain start: refused.
            let mut cap = Captured::default();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut reasm(),
                    GroupFragment {
                        src: SRC_A,
                        reliable: true,
                        sn: 0,
                        more: true,
                        priority: crate::qos::Priority::DEFAULT,
                        markers: none,
                        payload: head,
                    },
                    0,
                    &mut *on_event,
                );
            }
            assert_eq!(
                cap.drops,
                [ReassemblyDropReason::MissingStartMarker],
                "a patch-1 peer's chain must start with the 0x2 First marker"
            );
            assert!(cap.payloads.is_empty());

            // Leg 2 — the SAME peer, the SAME bytes, WITH the marker: admitted,
            // and the chain completes on its tail. This leg is what pins the
            // markers being threaded at all: with the pre-round hard-coded
            // `NONE` the arming above would refuse this too.
            //
            // The SNs continue from leg 1 rather than repeating it: the per-peer
            // SN gate runs BEFORE the reassembly rules and admitted SN 0 there,
            // so re-sending it would be refused as out-of-order by the gate and
            // this leg would pass or fail for the wrong reason.
            let mut cap = Captured::default();
            let mut r = reasm();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    GroupFragment {
                        src: SRC_A,
                        reliable: true,
                        sn: 1,
                        more: true,
                        priority: crate::qos::Priority::DEFAULT,
                        markers: first,
                        payload: head,
                    },
                    0,
                    &mut *on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    GroupFragment {
                        src: SRC_A,
                        reliable: true,
                        sn: 2,
                        more: false,
                        priority: crate::qos::Priority::DEFAULT,
                        markers: none,
                        payload: tail,
                    },
                    1,
                    &mut *on_event,
                );
            }
            assert_eq!(
                cap.payloads,
                [(true, 2, 1)],
                "the marked chain reassembles: one FramePayload at the final \
                 fragment's SN"
            );
            assert!(cap.drops.is_empty());

            // Leg 3 — the OTHER peer, the same marker-less start: admitted, and
            // its chain completes. This is the leg a session-global gate gets
            // wrong: arming the rules for the group would refuse this peer's
            // whole chain for a promise it never made.
            let mut cap = Captured::default();
            let mut r = reasm();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    GroupFragment {
                        src: SRC_B,
                        reliable: true,
                        sn: 0,
                        more: true,
                        priority: crate::qos::Priority::DEFAULT,
                        markers: none,
                        payload: head,
                    },
                    0,
                    &mut *on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    GroupFragment {
                        src: SRC_B,
                        reliable: true,
                        sn: 1,
                        more: false,
                        priority: crate::qos::Priority::DEFAULT,
                        markers: none,
                        payload: tail,
                    },
                    1,
                    &mut *on_event,
                );
            }
            assert_eq!(
                cap.payloads,
                [(true, 1, 1)],
                "a patch-0 peer's marker-less chain still reassembles"
            );
            assert!(cap.drops.is_empty());
        }

        /// The reassembled bytes decode as the original Push network
        /// message (content check, not just counts).
        #[test]
        fn reassembled_payload_is_the_push_batch() {
            let mut d = running_dispatcher::<4>(5_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let mut r = reasm();
            let batch = push_batch_bytes("demo/mc", b"content-pin");
            let (head, tail) = batch.split_at(3);

            let mut saw_push = false;
            {
                let mut on_event = |event: IterationEvent<'_, '_>| {
                    if let IterationEvent::InPlace(record) = event {
                        assert_eq!(record.kind(), RecordKind::Push);
                        saw_push = true;
                    }
                };
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, head),
                    0,
                    &mut on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 1, false, tail),
                    1,
                    &mut on_event,
                );
            }
            assert!(saw_push, "the reassembled batch decodes as the Push");
        }

        /// A non-consecutive continuation (gap inside the half-window:
        /// passes the channel gate, fails the chain gate) aborts the chain
        /// and surfaces ReassemblyDropped(OutOfOrder).
        #[test]
        fn gap_continuation_aborts_chain_with_drop_event() {
            let mut d = running_dispatcher::<4>(5_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let mut r = reasm();
            let mut cap = Captured::default();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"head"),
                    0,
                    &mut *on_event,
                );
                // SN jumps 0 -> 2 (admitted by the half-window channel gate,
                // non-consecutive for the chain).
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 2, false, b"tail"),
                    1,
                    &mut *on_event,
                );
            }
            assert!(cap.payloads.is_empty(), "aborted chain must not deliver");
            assert_eq!(cap.drops, [ReassemblyDropReason::OutOfOrder]);
            assert_eq!(r.active_chains(), 0);
        }

        /// A fragment whose number is behind its channel's is dropped alone, unreported, and the
        /// chain under way there stands, so the fragment that follows it in order completes the
        /// message, as zenoh leaves the buffer
        /// (`io/zenoh-transport/src/multicast/rx.rs` @
        /// `if !self.verify_sn("Fragment", sn, &mut guard)? {`). Turned red by a stale fragment that
        /// ends its channel's chain (`ingest_multicast_fragment_in_place`).
        #[test]
        fn a_stale_fragment_leaves_its_channels_chain() {
            let mut d = running_dispatcher::<4>(5_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let mut r = reasm();
            let mut cap = Captured::default();
            let batch = push_batch_bytes("demo/mc", b"told-in-two");
            let (head, tail) = batch.split_at(batch.len() / 2);
            for (sn, more, part, chains) in
                [(0, true, head, 1), (0, true, head, 1), (1, false, tail, 0)]
            {
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, sn, more, part),
                    0,
                    &mut cap,
                );
                assert_eq!(r.active_chains(), chains, "after {sn}, more: {more}");
            }
            // The message whole is one record.
            assert_eq!(cap.payloads.iter().filter(|p| p.2 == 1).count(), 1);
            assert_eq!((cap.payloads.len(), cap.drops.len()), (1, 0));
        }

        /// A fragment from an address that never JOINed opens no chain and
        /// fans no event.
        #[test]
        fn unknown_peer_fragment_opens_no_chain() {
            let mut d = running_dispatcher::<4>(5_000);
            let mut r = reasm();
            let mut cap = Captured::default();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"x"),
                    0,
                    &mut *on_event,
                );
            }
            assert_eq!(r.active_chains(), 0);
            assert!(cap.payloads.is_empty() && cap.drops.is_empty());
        }

        /// Two peers' chains are independent: the slot-index chain key
        /// separates same-channel chains from different source addresses
        /// (the same-zid-two-addresses hazard the zid key would collide).
        #[test]
        fn chains_are_keyed_per_peer_slot() {
            let mut d = running_dispatcher::<4>(5_000);
            // SAME zid at two addresses — two peers, two chains.
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            d.ingest_join(ZID_A, SRC_B, sn0(), 0);
            let mut r = reasm();
            let mut cap = Captured::default();
            {
                let on_event = &mut cap;
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"a"),
                    0,
                    &mut *on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_B, true, 0, true, b"b"),
                    0,
                    &mut *on_event,
                );
            }
            assert_eq!(r.active_chains(), 2, "one chain per peer slot");
            assert!(cap.drops.is_empty(), "no cross-peer chain interference");
        }
    }

    /// §5.21 router-multicast-faces (I3a) — a peer's `DeclKexpr` populates its
    /// per-peer alias table so a subsequent id-only `Push` reaches the session carrying the
    /// declared literal. Lifts the I1 literal-only restriction, per peer.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn declared_alias_resolves_inbound_push_to_literal() {
        use crate::driver_loop::RecordKind;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use alloc::boxed::Box;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Peer A declares id 5 -> "demo/keyexpr", then publishes an id-only Push(5).
        let lent = lent_from(
            &mut d,
            SRC_A,
            &[
                NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(fx::decl_kexpr(
                    5,
                    "demo/keyexpr",
                ))))),
                NetworkMessage::Push(Box::new(build_push_aliased(5, None, b"payload").unwrap())),
            ],
        );
        assert_eq!(
            lent.get(1),
            Some(&(RecordKind::Push, Some("demo/keyexpr".into()))),
            "the declared alias gives the id-only Push its literal key",
        );
    }

    /// §5.21 router-multicast-faces (I3a) — an id-only `Push` with NO prior
    /// `DeclKexpr` from that peer reaches the session as the id it named, with no literal:
    /// aliasing lifts the restriction ONLY for genuinely-declared ids.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn undeclared_alias_stays_unresolved() {
        use crate::driver_loop::RecordKind;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use alloc::boxed::Box;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            lent_from(
                &mut d,
                SRC_A,
                &[NetworkMessage::Push(Box::new(
                    build_push_aliased(7, None, b"payload").unwrap(),
                ))],
            ),
            [(RecordKind::Push, Some("7:".into()))],
            "an undeclared alias stays id-only",
        );
    }

    /// Open-debt item 913 — two members that declare one keyexpr id for two keys each name their
    /// own key: a queryable a member declares, a query it sends and an interest it restricts on
    /// its id reach the session as its literal, not as whatever the other member declared under
    /// that id last.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-request",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn each_member_names_its_own_key_by_a_shared_id() {
        use crate::interest_build::{build_interest_exact, InterestKinds};
        use crate::network_message::NetworkMessage;
        #[cfg(feature = "request-query")]
        use crate::request_build::build_request_query;
        use alloc::boxed::Box;
        use alloc::string::{String, ToString};
        use alloc::vec;
        use alloc::vec::Vec;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        let mut named = |src, key: &str| -> Vec<Option<String>> {
            let mut messages = vec![
                NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(fx::decl_kexpr(2, key))))),
                NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(fx::decl_queryable(
                    3, 2, None,
                ))))),
            ];
            // A Request is made only where its Query is: a build that writes none has no owned
            // Request to hand the dispatcher.
            #[cfg(feature = "request-query")]
            messages.push(NetworkMessage::Request(Box::new(
                build_request_query(
                    1,
                    crate::wire_key::WireKey::from_parts(2, None).expect("a key"),
                )
                .unwrap(),
            )));
            messages.push(NetworkMessage::Interest(
                build_interest_exact(4, InterestKinds::QUERYABLES, true, false, Some((2, None)))
                    .unwrap(),
            ));
            lent_from(&mut d, src, &messages)
                .into_iter()
                .skip(1)
                .map(|(_, key)| key)
                .collect()
        };
        // Each reaches the session as a literal, readable with no alias table at all: the
        // queryable, the Request where the build makes one, and the Interest.
        let named_after_the_alias = if cfg!(feature = "request-query") {
            3
        } else {
            2
        };
        let own = |key: &str| vec![Some(key.to_string()); named_after_the_alias];
        assert_eq!(named(SRC_A, "test/A"), own("test/A"));
        assert_eq!(named(SRC_B, "test/B"), own("test/B"));
    }

    /// §5.21 router-multicast-faces (I3a) — evicting a peer (Close / lease)
    /// clears its alias table, so a recycled slot never resolves a new peer's
    /// id-only `Push` against a dead peer's declaration (wz reclaims where zenoh
    /// leaks the mcast_faces shell).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn evict_clears_peer_aliases() {
        use crate::driver_loop::RecordKind;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use alloc::boxed::Box;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Peer A declares id 5, then departs (Close -> evict).
        let _ = lent_from(
            &mut d,
            SRC_A,
            &[NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(
                fx::decl_kexpr(5, "demo/keyexpr"),
            ))))],
        );
        assert!(d.close_by_src(SRC_A), "peer A must evict");

        // Peer A rejoins the recycled slot and publishes the SAME id 5 — with no
        // fresh DeclKexpr it must NOT resolve against the dead declaration.
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            lent_from(
                &mut d,
                SRC_A,
                &[NetworkMessage::Push(Box::new(
                    build_push_aliased(5, None, b"payload").unwrap(),
                ))],
            ),
            [(RecordKind::Push, Some("5:".into()))],
            "the recycled slot must NOT inherit peer A's id-5 alias",
        );
    }

    /// §5.21 router-multicast-faces (I3a) — the per-peer alias table is capped:
    /// an unauthenticated multicast peer cannot flood distinct-id DeclKexpr to
    /// exhaust memory. Growth past the cap is rejected while an in-cap alias
    /// keeps resolving (the table stays usable + drainable).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn per_peer_alias_table_is_capped() {
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use alloc::boxed::Box;
        use alloc::{format, vec};

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Fill the cap with distinct-id DeclKexpr (ids 1..=MAX_ALIASES_PER_PEER).
        let mut fill = vec![];
        for id in 1..=MAX_ALIASES_PER_PEER as crate::wire_id::ExprId {
            fill.push(NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(
                fx::decl_kexpr(id.into(), &format!("demo/{id}")),
            )))));
        }
        let _ = lent_from(&mut d, SRC_A, &fill);

        // One id PAST the cap (new growth) + Pushes for the over-cap id and an
        // in-cap id. Growth is rejected; the in-cap alias still resolves.
        let over = MAX_ALIASES_PER_PEER as crate::wire_id::ExprId + 1;
        let lent = lent_from(
            &mut d,
            SRC_A,
            &[
                NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(fx::decl_kexpr(
                    over.into(),
                    "demo/overflow",
                ))))),
                NetworkMessage::Push(Box::new(build_push_aliased(over, None, b"x").unwrap())),
                NetworkMessage::Push(Box::new(build_push_aliased(1, None, b"x").unwrap())),
            ],
        );
        let keys: vec::Vec<_> = lent.into_iter().skip(1).map(|(_, key)| key).collect();
        assert_eq!(
            keys,
            [Some(format!("{over}:")), Some("demo/1".into())],
            "an alias past the per-peer cap is refused; an in-cap one still resolves",
        );
    }

    // ---- §5.21 router-multicast-faces (sub plane, S1) — per-peer sub ingest ----

    /// A member's declarations absorbed where they lie (`MulticastDispatcher::absorb_declared_view`)
    /// fill and empty its tables: an alias, a subscription named through it (held as its
    /// literal), and that subscription's retraction. Turned red by a lent absorb that resolves by
    /// another rule, skips the alias, or keeps a retracted subscription.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn a_members_declarations_absorbed_lent_fill_and_empty_its_tables() {
        use alloc::string::ToString;
        use wz_codecs::lent::{
            DeclKexpr, DeclSubscriber, Declare, DeclareVariant, UndeclSubscriber, Wireexpr,
            WireexprLocal, WireexprVariant,
        };

        let key = |id, suffix: &'static str| Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id,
                suffix_len: Some(suffix.len() as _).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap()).into(),
            }),
        };
        let alias = Declare {
            body: DeclareVariant::CodecZenohDeclKexpr(DeclKexpr {
                id: 5,
                keyexpr: key(0, "grp/k"),
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec();
        let subscribe = Declare {
            body: DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriber {
                id: 9,
                keyexpr: key(5, "/a"),
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec();
        let retract = Declare {
            body: DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber {
                id: 9,
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec();

        let mut lent = running_dispatcher::<4>(5_000);
        assert_eq!(
            lent.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::Admitted
        );
        let read_lent = |d: &MulticastDispatcher<4>, wire: &[u8]| {
            let view = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(wire),
            )
            .expect("it decodes");
            d.absorb_declared_view(SRC_A, &view.body);
        };

        for wire in [&alias, &subscribe] {
            read_lent(&lent, wire);
        }
        assert_eq!(
            lent.group_sub_keyexprs(),
            ["grp/k/a".to_string()],
            "the subscription is held as the literal its alias names"
        );
        read_lent(&lent, &retract);
        assert!(
            lent.group_sub_keyexprs().is_empty(),
            "retracted where it lies too"
        );
    }

    /// A JOIN baseline carrying an explicit `whatami` (the sub-plane tests need a
    /// Client-role peer to prove the sub union is whatami-agnostic, and the
    /// member view reports the role in every build).
    fn sn0_whatami(w: WhatAmI) -> JoinBaseline {
        JoinBaseline {
            whatami: w,
            ..sn0()
        }
    }

    /// A literal `DeclareSubscriber(id, ke)` network message.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn decl_sub_literal(id: u64, ke: &str) -> crate::network_message::NetworkMessage {
        crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(fx::stamped(
            fx::declare(fx::decl_subscriber(id, 0, Some(ke))),
        )))
    }

    /// An ALIASED `DeclareSubscriber(id)` whose keyexpr references the declared
    /// alias `alias_id` (Sender/Local mapping) with an optional trailing suffix.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn decl_sub_aliased(
        id: u64,
        alias_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> crate::network_message::NetworkMessage {
        crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(fx::stamped(
            fx::declare(fx::decl_subscriber(id, alias_id, suffix)),
        )))
    }

    /// An id-only `UndeclareSubscriber(id)` (wz undeclare bodies carry no keyexpr).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn undecl_sub(id: u64) -> crate::network_message::NetworkMessage {
        crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(fx::stamped(
            fx::declare(fx::undecl_subscriber(id)),
        )))
    }

    /// Drive a message batch through the member's ingress as the group's receive lends a frame
    /// (alias absorb, then the subscription ingest), attributed to `src`.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn drive_batch<const N: usize>(
        d: &mut MulticastDispatcher<N>,
        src: SocketAddr,
        msgs: alloc::vec::Vec<crate::network_message::NetworkMessage>,
    ) {
        let _ = lent_from(d, src, &msgs);
    }

    /// A literal `DeclareSubscriber` is recorded in the peer's remote-sub table and
    /// surfaces in the group aggregate.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_ingest_records_literal_sub() {
        use alloc::string::ToString;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        drive_batch(&mut d, SRC_A, alloc::vec![decl_sub_literal(3, "demo/data")]);
        assert_eq!(d.group_sub_keyexprs(), alloc::vec!["demo/data".to_string()]);
    }

    /// An ALIASED `DeclareSubscriber` resolves against the peer's `keyexpr_table`
    /// (populated by the prior alias pass in the same batch) and is stored as its
    /// literal — proving the ordering (sub ingest AFTER alias absorb).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_ingest_resolves_alias() {
        use alloc::boxed::Box;
        use alloc::string::ToString;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // DeclKexpr 7 -> "demo/data", then a sub aliased on id 7 (no suffix).
        drive_batch(
            &mut d,
            SRC_A,
            alloc::vec![
                crate::network_message::NetworkMessage::Declare(Box::new(fx::stamped(
                    fx::declare(fx::decl_kexpr(7, "demo/data"))
                ),)),
                decl_sub_aliased(3, 7, None),
            ],
        );
        assert_eq!(
            d.group_sub_keyexprs(),
            alloc::vec!["demo/data".to_string()],
            "an aliased sub must be stored as its resolved literal",
        );
    }

    /// An id-only `UndeclareSubscriber` removes the correlated sub (the wz undeclare
    /// carries no keyexpr, so the id keying is load-bearing).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_undeclare_removes() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        drive_batch(&mut d, SRC_A, alloc::vec![decl_sub_literal(3, "demo/data")]);
        assert_eq!(d.group_sub_keyexprs().len(), 1);
        drive_batch(&mut d, SRC_A, alloc::vec![undecl_sub(3)]);
        assert!(
            d.group_sub_keyexprs().is_empty(),
            "an id-only undeclare must remove the correlated sub",
        );
    }

    /// Evicting a peer drops its subs from the aggregate, and a recycled slot never
    /// inherits a dead peer's subscriptions (the derive-not-store withdraw path —
    /// wz reclaims where zenoh leaks the mcast_faces shell).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_evict_clears_and_recycles() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        drive_batch(&mut d, SRC_A, alloc::vec![decl_sub_literal(3, "demo/data")]);
        assert_eq!(d.group_sub_keyexprs().len(), 1);
        assert!(d.close_by_src(SRC_A), "peer A must evict");
        assert!(
            d.group_sub_keyexprs().is_empty(),
            "evict drops the peer's subs from the aggregate",
        );
        // A new peer takes the recycled slot and declares nothing — it must not
        // inherit peer A's sub.
        assert_eq!(d.ingest_join(ZID_B, SRC_A, sn0(), 1), JoinOutcome::Admitted);
        assert!(
            d.group_sub_keyexprs().is_empty(),
            "a recycled slot inherits no dead peer's subscription",
        );
    }

    /// §5.21 router-multicast-faces (IMPL-review C-1/C-2) — a NEW peer reusing the SAME src with a
    /// DIFFERENT zid (before the old peer's lease expires) must not inherit the dead
    /// peer's group subscriptions (a phantom mesh advertisement that never withdraws)
    /// NOR its keyexpr aliases (a mis-resolution / group blackhole).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_in_place_rejoin_with_new_zid_drops_dead_peer_declarations() {
        use alloc::boxed::Box;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Peer Z_A declares alias id 7 -> "demo/aliased" AND subscribes "demo/data".
        drive_batch(
            &mut d,
            SRC_A,
            alloc::vec![
                crate::network_message::NetworkMessage::Declare(Box::new(fx::stamped(
                    fx::declare(fx::decl_kexpr(7, "demo/aliased"))
                ),)),
                decl_sub_literal(3, "demo/data"),
            ],
        );
        assert_eq!(d.group_sub_keyexprs().len(), 1);

        // Peer Z_B JOINs from the SAME src (a DIFFERENT zid). It must not inherit Z_A's
        // per-peer declaration state.
        assert_eq!(d.ingest_join(ZID_B, SRC_A, sn0(), 1), JoinOutcome::Admitted);
        assert!(
            d.group_sub_keyexprs().is_empty(),
            "the recycled slot must not advertise the dead peer's subscription (C-1)"
        );
        // Z_A's alias id 7 must NOT resolve for Z_B: an id-7 aliased sub is now
        // unresolvable (empty table) -> dropped, not mis-resolved to "demo/aliased".
        drive_batch(&mut d, SRC_A, alloc::vec![decl_sub_aliased(9, 7, None)]);
        assert!(
            d.group_sub_keyexprs().is_empty(),
            "the dead peer's alias id 7 must not resolve for the recycled peer (C-2)"
        );
    }

    /// The sub union is whatami-AGNOSTIC: a Client-role peer's sub is advertised
    /// even though it is NOT a Designated-Router candidate — the DR-candidate set
    /// (`router_member_zids`, Router-only) and the subscriber set are different.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_union_is_whatami_agnostic() {
        use alloc::string::ToString;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0_whatami(WhatAmI::Client), 0),
            JoinOutcome::Admitted
        );
        drive_batch(&mut d, SRC_A, alloc::vec![decl_sub_literal(3, "demo/data")]);
        assert_eq!(
            d.group_sub_keyexprs(),
            alloc::vec!["demo/data".to_string()],
            "a Client subscriber's sub is advertised (whatami-agnostic)",
        );
        assert!(
            d.router_member_zids().is_empty(),
            "a Client peer is NOT a DR candidate — the two sets differ",
        );
    }

    /// Two peers subscribing the SAME keyexpr collapse to ONE aggregate entry (the
    /// forwarder union-refcounts, so the relayed set is deduped).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_union_dedups_across_peers() {
        use alloc::string::ToString;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        drive_batch(
            &mut d,
            SRC_A,
            alloc::vec![decl_sub_literal(3, "demo/shared")],
        );
        drive_batch(
            &mut d,
            SRC_B,
            alloc::vec![decl_sub_literal(9, "demo/shared")],
        );
        assert_eq!(
            d.group_sub_keyexprs(),
            alloc::vec!["demo/shared".to_string()],
            "the same keyexpr from two peers is one aggregate bubble",
        );
    }

    /// The per-peer sub table is capped: an unauthenticated peer cannot flood
    /// distinct-id `DeclSubscriber` to exhaust memory; removals still flow.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_table_is_capped() {
        use alloc::format;
        use alloc::string::ToString;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let mut fill = alloc::vec![];
        for id in 1..=MAX_SUBS_PER_PEER as u64 {
            fill.push(decl_sub_literal(id, &format!("demo/{id}")));
        }
        drive_batch(&mut d, SRC_A, fill);
        assert_eq!(d.group_sub_keyexprs().len(), MAX_SUBS_PER_PEER);
        // One id past the cap is rejected (new growth).
        drive_batch(
            &mut d,
            SRC_A,
            alloc::vec![decl_sub_literal(
                MAX_SUBS_PER_PEER as u64 + 1,
                "demo/overflow"
            )],
        );
        assert_eq!(
            d.group_sub_keyexprs().len(),
            MAX_SUBS_PER_PEER,
            "an over-cap sub is rejected",
        );
        assert!(
            !d.group_sub_keyexprs()
                .contains(&"demo/overflow".to_string()),
            "the over-cap keyexpr is not stored",
        );
        // A removal still flows even at the cap (the table stays drainable).
        drive_batch(&mut d, SRC_A, alloc::vec![undecl_sub(1)]);
        assert_eq!(
            d.group_sub_keyexprs().len(),
            MAX_SUBS_PER_PEER - 1,
            "a removal flows at the cap",
        );
    }

    /// A sub declared on an alias the peer NEVER declared resolves to `None` and is
    /// DROPPED (never stored / advertised) — mirroring the literal-only Push drop.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn mcast_sub_unresolvable_alias_dropped() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Alias id 9 was never declared via DeclKexpr -> unresolvable -> dropped.
        drive_batch(&mut d, SRC_A, alloc::vec![decl_sub_aliased(3, 9, None)]);
        assert!(
            d.group_sub_keyexprs().is_empty(),
            "an unresolvable aliased sub is dropped, not stored id-only",
        );
    }

    /// The records of each member of a group that keeps them apart come under a tag of the
    /// member's own, and its departure names the tag, by which the observer finds what it
    /// declared; the member that stays keeps its own. A group that keeps none apart tags none.
    /// Turned red by one tag for two members, or a departure that names another's (`depart`'s
    /// `sender_at(idx)`).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_members_departure_names_the_tag_its_records_came_under() {
        let config = MulticastConfig::new(5_000)
            .with_max_sessions(Some(2))
            .scoping_members();
        assert_eq!(
            config.max_sessions,
            Some(2),
            "the builders keep each other's fields"
        );
        let mut d = running_with::<2>(config);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        d.ingest_join(ZID_B, SRC_B, sn0(), 0);
        let tag = |d: &MulticastDispatcher<2>, src| {
            d.peer_index_by_src(src)
                .and_then(|row| d.member_sender(row, true))
        };
        let (first, second) = (tag(&d, SRC_A), tag(&d, SRC_B));
        assert!(first.is_some_and(|tag| tag != 0), "0 is no member's tag");
        assert_ne!(first, second, "a tag each");
        let mut lost = None;
        assert!(d.close_by_src_with(SRC_A, |gone| lost = Some(gone.sender)));
        assert_eq!(lost, first, "the departure names the tag");
        assert_eq!(tag(&d, SRC_A), None, "no member, no tag");
        assert_eq!(tag(&d, SRC_B), second, "the one that stays");

        let mut plain = running_with::<2>(MulticastConfig::new(5_000));
        plain.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert!(
            plain.peer_index_by_src(SRC_A).is_some(),
            "CONTROL: a member"
        );
        assert_eq!(tag(&plain, SRC_A), None);
        assert!(plain.close_by_src_with(SRC_A, |gone| lost = Some(gone.sender)));
        assert_eq!(lost, Some(0), "its members are not kept apart");
    }

    /// A group's config is its parameters' lease and member cap, with its members kept apart as
    /// its host asks: the one config both engines build a group's dispatcher from.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_groups_config_is_its_lease_its_cap_and_the_scoping_asked() {
        let policy = crate::policy::SessionPolicy::defaults();
        let params = crate::multicast_params::MulticastParams {
            whatami: crate::WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([0x61, 0x62]),
            lease_ms: 7_000,
            join_interval_ms: 250,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &policy,
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: Some(9),
            policy,
            limits: crate::limits::SessionLimits::BUILD,
        };
        for scope in [false, true] {
            let config = MulticastConfig::of_group(&params, scope);
            assert_eq!(config.lease_ms, 7_000);
            assert_eq!(config.max_sessions, Some(9));
            assert_eq!(config.scope_members, scope);
        }
    }
}
