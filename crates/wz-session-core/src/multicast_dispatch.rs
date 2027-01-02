// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Round A — the multicast Router (dispatcher) that drives the one
//! session-level [`session_fsm_multicast`](crate::session_fsm_multicast)
//! machine plus a bounded pool of the machines of its nodes
//! ([`group_member`](crate::group_member), the §3.2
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
//! - **Membership — the machine of a node.** Whether a node is there, and what is known of what it
//!   declared, is the [`crate::group_member`] statechart's, one machine a node (`nodes`). A member is
//!   keyed by its transport SOURCE ADDRESS (the
//!   zenoh-pico multicast model — Frame / KeepAlive / Close carry no zid on
//!   the wire, so they are attributed by `_z_find_peer_entry(addr)`); the
//!   `zid` from its JOIN names its node, which may stand at several. The Router
//!   pre-classifies (only a validated Join is admitted; a mismatch is
//!   dropped, §3.2) and owns last_seen and the numbers held at each address.
//!
//! ## Lease ownership (§3.1 PeerSweep)
//!
//! No machine arms a timer (codegen'd `--no-std`, `type Hal =
//! NoOpHal`, so a `<send delay>` is a dead element). The Router owns the
//! clock: each live peer carries `last_seen_ms`, refreshed on every inbound
//! message; [`MulticastDispatcher::sweep`] lets only the peers go
//! whose hold window has elapsed, and gives each node the times its machine
//! waits for. The window is PER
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
//! - A node's (`crate::member_duty::Duty`): what is of its rows (the numbers held at an address, the
//!   instant it was asked) the Router does, and what is of the lines it declared it hands to the
//!   session's observer ([`NodeDuties`]).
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

// R311y784 / R311y787 — the departure observer types. UNGATED here, unlike the
// reassembly imports above: every eviction reports one, so a build without
// `reassembly` still needs them. Named through `multicast_peer_lost`, which is
// where they live BECAUSE of this line: `driver_loop` is alloc-gated and this
// module is not, so the original import through it was an E0432 on the
// no-alloc MCU profile (run-ci Layer G.12).
use crate::duty_outbox::DutyOutbox;
use crate::face_table::PeerFacts;
use crate::group_hold::Hold;
use crate::member_duty::NodeDuties;
use crate::member_life::SaidLife;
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
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};

mod nodes;
pub use nodes::{count_it_came_by, AnswerEnd, HeadMet, Lapsed, TokenSaid};
use nodes::{Departs, Ear, Home, JoinEnds, NodeSeat};

// The bits [`Untold`] holds are set and cleared by a read-modify-write, which a core with no
// compare-and-swap (`thumbv6m`) has not, so its byte is portable-atomic's there.
#[cfg(all(feature = "interest-answer", target_has_atomic = "8"))]
use core::sync::atomic::AtomicU8 as SharedBits;
#[cfg(all(feature = "interest-answer", not(target_has_atomic = "8")))]
use portable_atomic::AtomicU8 as SharedBits;

#[cfg(feature = "group-key-form")]
use crate::peer_list::{GroupNaming, PeerList, Said, Shown};
use sce_rust_runtime::helpers::session_id::SessionId;

/// The id the session's machine is built under (SCE ADR 0045: the host gives a machine its id, and the
/// generated constructor refuses a text that is not an XML Nmtoken). A constant, so that refusal is
/// never met.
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
    /// than the 32 bits both upstreams number an entity in. Such a host asks the members for nothing, so
    /// no ask of them ever comes due in its table ([`MulticastDispatcher::takes_ask`]). A build without `alloc` and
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
    /// Whether what the group's nodes declared ends with the link the session lost to them, or as each
    /// node's lease is over (`token-end-on-link-loss`, `MulticastDispatcher::silent_ms`): the group's
    /// session's where the config is a group session's (`Self::of_group`), the build's for one built of
    /// the lease alone. Held in no byte where the build's domain is one value.
    pub token_end: crate::policy_binding::Bound<
        crate::policy::TokenEndOnLinkLoss,
        { <crate::policy::TokenEndOnLinkLoss as crate::policy_binding::PolicyValue>::HELD },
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
            token_end: crate::policy_binding::Bound::build_default(),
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
    /// ([`TableGrowth::GROWS`]), up to the members an id tells apart (`wire_id::MOST_MEMBERS`), and the lesser of it and those rows otherwise, which
    /// [`MulticastDispatcher::stated_cap_fits`] refuses rather than leave the table holding fewer
    /// than the configuration says. What a table kept beside the members, one for each of them,
    /// is bounded by too.
    pub fn member_cap<Grow: TableGrowth>(&self, fixed: usize) -> usize {
        let rows = fixed.saturating_add(Grow::SPARE);
        match self.max_sessions {
            None => rows,
            Some(stated) if Grow::GROWS => stated.min(crate::wire_id::MOST_MEMBERS),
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
            token_end: crate::policy_binding::Bound::inside(params.policy.token_end_on_link_loss()),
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
/// dropped, and no row is taken).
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
    /// The JOIN is of a life its node is known to have ended
    /// (`crate::member_life::MemberLife::Before`): it came late, and admits no one.
    Late,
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
    /// The head says something of the life its node is in, or that is in doubt: the node's machine is
    /// asked of it first ([`MulticastDispatcher::judge_head`]).
    Unsettled,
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
            Self::Unsettled | Self::UnknownPeer | Self::SessionNotRunning => None,
        }
    }

    /// Whether the head was admitted past numbers of its channel this node did not hear.
    fn skips(self) -> bool {
        matches!(self.verdict(), Some(sn::RxAdmit::Gap { .. }))
    }
}

/// What became of one JOIN ([`MulticastDispatcher::meet_join`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinOutcome {
    /// A validated Join admitted a member at an address none stood at.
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
    /// Whether the JOIN came behind the Close a session begins with, in its datagram: the door such a JOIN
    /// is met by says so (`MulticastDispatcher::meet_join_begun`).
    pub begins: bool,
    /// The protocol PATCH level the JOIN's extension chain announced
    /// (`crate::multicast_join::join_patch`), [`crate::extpatch::NO_PATCH`] where it carries none.
    #[cfg(feature = "reassembly")]
    pub patch: u8,
    /// What the JOIN says of the life its node is in (`crate::multicast_join::JoinLife`), `None` of one
    /// that says nothing of it.
    pub life: Option<SaidLife>,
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
    /// declared; `None` where it let none go.
    pub left: Option<MulticastPeerLost>,
    /// What the node of that member has its lines do for it, ahead of all below.
    pub gone: NodeDuties,
    /// The same of a node no row knows of any more, whose row the member met took.
    pub taken: NodeDuties,
    /// What became of the JOIN itself.
    pub outcome: JoinOutcome,
    /// What the JOIN is to its own node, behind its arrival.
    pub duties: NodeDuties,
}

impl JoinMet {
    const fn of(outcome: JoinOutcome) -> Self {
        Self {
            left: None,
            gone: NodeDuties::NONE,
            taken: NodeDuties::NONE,
            outcome,
            duties: NodeDuties::NONE,
        }
    }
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

/// A row of the table as a test over this crate reads it ([`MulticastDispatcher::rows_read`]).
#[cfg(feature = "test-doors")]
#[derive(Clone, Copy, Debug)]
pub struct RowRead {
    pub src: Option<SocketAddr>,
    /// The id of the node of the row's address, whether it stands there or did.
    pub zid: Option<SessionZid>,
    /// The row that node's machine lies in.
    pub home: u16,
    pub stands: bool,
    /// The node was met at this address last.
    pub last: bool,
    /// The node is a member.
    pub here: bool,
    /// The event of its time the node waits for, and how many asks of its beat were made.
    pub due: crate::group_member::GroupMemberDueEnum,
    pub asks: u8,
    /// The states its machine is in, a bit each by the number of the state.
    pub states: u16,
    /// Lines are held of a life of its that may be over.
    pub former: bool,
    /// The next number of its reliable channel the last JOIN from there stated.
    pub stated: u64,
    /// Of a node whose JOINs say the life it is in: the number of that one, the word of its changes
    /// heard, and the number of the one before; each 0 of one whose JOINs say none.
    pub life: (u32, u32, u32),
    /// The next number the row waits for on it, of the first byte's; `None` where no member stands.
    pub next: Option<u64>,
}

#[cfg(feature = "test-doors")]
impl RowRead {
    /// Whether the node's machine is in `state`.
    pub fn is_in(&self, state: crate::group_member::GroupMemberState) -> bool {
        self.states & 1 << state as u8 != 0
    }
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

/// The highest next number a JOIN states for a reliable channel of its node's: 0 of a node that sent
/// nothing yet. zenoh-pico counts from 0 (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
/// `initial_sn_tx & !_z_sn_modulo_mask(Z_SN_RESOLUTION)`, whose `!` leaves no bit), as this crate does;
/// zenoh from any number (`io/zenoh-transport/src/multicast/establishment.rs` @
/// `reliable: prng.gen_range(0..=max),`), each priority's stated apart.
fn highest_next(
    baseline: &JoinBaseline,
    qos_next_sns: Option<&[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
) -> u64 {
    let by_priority = qos_next_sns
        .filter(|_| cfg!(feature = "transport-qos"))
        .and_then(|sns| sns.iter().map(|next| sn::to_wire(next.reliable)).max());
    by_priority.unwrap_or(0).max(baseline.next_sn_reliable)
}

/// [`MulticastDispatcher::join_due_ms`] of a table of the debt `owes`, whose next ask is set for
/// `ask_ms`, or whose last was made then, and whose lease is `lease_ms`.
#[inline]
fn join_due_ms(owes: &JoinDebt, ask_ms: impl FnOnce() -> u64, lease_ms: u64) -> u64 {
    if !owes.is(JoinDebt::NONE) {
        owes.leaves_ms()
    } else if owes.next.is(NextAsk::SET) {
        ask_ms()
    } else if owes.next.is(NextAsk::WANTED) {
        0
    } else if owes.holds(JoinDebt::UNMET) {
        owes.unmet_from_ms(ask_ms(), lease_ms)
    } else {
        u64::MAX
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

/// How much longer an ask waits with each member past the second, in milliseconds: more than a datagram
/// takes to every member and its answer back, so the asks of members that want the same are not one
/// burst. As long after the JOIN a session opened with, those that stood have answered it, and one ask is
/// for them all.
const ASK_APART_OF_MEMBER_MS: u64 = 10;

/// How many beats a lease has: the longest pause between two asks of a group is one.
const BEATS_OF_LEASE: u64 = 8;

/// The asks a session makes its group, one for all that is due by then of its nodes, whatever has each
/// asked ([`crate::member_node::MemberNode`]): one leaves after a while drawn from the group's number
/// ([`Self::apart_ms`]), so that the members that want the same of one node do not ask it at one time;
/// not before those that stood as the session opened were met ([`JoinDebt::met_by_ms`]); and after a pause since the last, twice as long at each, up to a beat
/// ([`Self::pause_ms`]). A group whose sockets lose the answers would else ask the more, the more it
/// loses. When the one that is set leaves, or the last left, the table holds beside
/// (`MulticastDispatcher::ask_ms`).
struct NextAsk(AtomicU8);

impl NextAsk {
    /// A node is to be asked.
    const WANTED: u8 = 1;
    /// When it leaves is drawn.
    const SET: u8 = 1 << 1;
    /// A subscriber asked the group for the tokens that stand since the session joined.
    const HELD: u8 = 1 << 2;
    /// One made soon after another, in the bits of how many were.
    const MADE: u8 = 1 << 4;
    const MADES: u8 = 0b111 << 4;
    /// How many pauses there are before the longest, a beat.
    const PAUSES: u8 = 5;

    const fn none() -> Self {
        Self(AtomicU8::new(0))
    }

    fn is(&self, bits: u8) -> bool {
        self.0.load(Ordering::Relaxed) & bits != 0
    }

    fn has(&self, bits: u8, stand: bool) {
        let held = self.0.load(Ordering::Relaxed) & !bits;
        let bits = if stand { bits } else { 0 };
        self.0.store(held | bits, Ordering::Relaxed);
    }

    fn made(&self) -> u8 {
        (self.0.load(Ordering::Relaxed) & Self::MADES) / Self::MADE
    }

    /// How long after the last of `made` the next may leave, `beat_ms` being a beat of the lease.
    const fn pause_ms(made: u8, beat_ms: u64) -> u64 {
        match made {
            0 => 0,
            made if made < Self::PAUSES => beat_ms >> Self::PAUSES.saturating_sub(made),
            _ => beat_ms,
        }
    }

    /// The longest a drawn wait of an ask is, in a group of `members` beside this one: none
    /// where no third is there to ask.
    fn apart_ms(members: usize, beat_ms: u64) -> u64 {
        let others = members.saturating_sub(1) as u64;
        others.saturating_mul(ASK_APART_OF_MEMBER_MS).min(beat_ms)
    }

    /// The next leaves with no pause where the last was made more than two beats ago, `since_ms` before.
    fn rests(&self, since_ms: u64, beat_ms: u64) {
        if !self.is(Self::SET) && since_ms > beat_ms.saturating_mul(2) {
            self.has(Self::MADES, false);
        }
    }

    /// One is made.
    fn makes(&self) {
        let made = self.made().saturating_add(1).min(Self::PAUSES);
        self.has(Self::MADES | Self::SET | Self::WANTED, false);
        self.has(made.saturating_mul(Self::MADE), true);
    }

    /// An ask is wanted of a node: its time is drawn anew where the one drawn is of frames of no member
    /// alone ([`MulticastDispatcher::note_unmet`]), which waits longer.
    fn wants(&self) {
        self.unset_unwanted();
        self.has(Self::WANTED, true);
    }

    /// Let go of the time drawn for frames of no member alone, which hid when the last was made: the next
    /// waits for no pause after that one.
    fn unset_unwanted(&self) {
        if self.is(Self::SET) && !self.is(Self::WANTED) {
            self.has(Self::SET | Self::MADES, false);
        }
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
    /// Whether it is owed, and when: a word shared for writes.
    owes: AtomicU8,
    /// How long after the last answer one for members met again leaves.
    apart_ms: u8,
    /// How many more JOINs answer members never met before at once ([`JOIN_SOON_MOST`]).
    soon_left: u8,
    /// The asks of the group. They lie here for the room beside the debt's own bytes: apart they would
    /// take the member table a word further.
    next: NextAsk,
    /// [`JOIN_AGAIN_MS`] after the last JOIN that answered; 0 before that.
    from_ms: u64,
    /// When the JOIN this session opened with left: 0 before it did.
    opened_ms: u64,
}

// The debt's own bytes and the asks fill one word ahead of its two instants.
const _: () = assert!(
    core::mem::size_of::<JoinDebt>()
        == (4 + 2 * core::mem::size_of::<u64>()).next_multiple_of(core::mem::align_of::<u64>()),
    "the debt of a JOIN"
);

impl JoinDebt {
    const NONE: u8 = 0;
    /// It leaves at once.
    const NOW: u8 = 1;
    /// It leaves at [`Self::due_ms`]: every member it is owed to was met again.
    const LATER: u8 = 2;
    /// Beside either: the host is yet to be told of it ([`MulticastDispatcher::tells_owed_join`]).
    const UNTOLD: u8 = 4;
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

    /// Owe `what` of a JOIN from here on, whatever was owed. What the word holds beside it is left as it
    /// is, so no other body writes what is owed of one.
    fn owes(&self, what: u8) {
        let beside = self.owes.load(Ordering::Relaxed) & Self::UNMETS;
        self.owes.store(beside | what, Ordering::Relaxed);
    }

    fn holds(&self, bits: u8) -> bool {
        self.owes.load(Ordering::Relaxed) & bits != 0
    }

    /// A frame of no member came, or the ask made for such ones found no room to leave by.
    fn meets_unmet(&self) {
        let held = self.owes.load(Ordering::Relaxed) & !Self::UNMET_ASKS;
        self.owes.store(held | Self::UNMET, Ordering::Relaxed);
    }

    /// How long after the last ask of the group, whatever it was for, one for frames of no member may
    /// leave: a part of the lease longer at each, as the address may be one that is refused, or none
    /// that answers, and every member answers the ask; a lease in the end.
    fn unmet_pause_ms(&self, lease_ms: u64) -> u64 {
        match self.owes.load(Ordering::Relaxed) / Self::UNMET_MADE {
            0 => 0,
            1 => lease_ms / 32,
            2 => lease_ms / 4,
            _ => lease_ms,
        }
    }

    /// The next such ask leaves with no pause where the last of any was made two leases ago, `since_ms`
    /// before.
    fn rests_unmet(&self, since_ms: u64, lease_ms: u64) {
        const MADES: u8 = 3 * JoinDebt::UNMET_MADE;
        if self.holds(MADES) && !self.next.is(NextAsk::SET) && since_ms > lease_ms.saturating_mul(2)
        {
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

    /// From when on, the last ask having been made at `last_ms`, the time of the next such ask is drawn,
    /// the while a node's JOIN is waited for ahead of it. Not before the JOINs the session opens with are
    /// over, which tell its node as soon: a frame more between them, lost, has the next state more than the
    /// session was heard to say in a life before, and so taken for that life gone on.
    #[cold]
    #[inline(never)]
    fn unmet_from_ms(&self, last_ms: u64, lease_ms: u64) -> u64 {
        const OPENING_MS: u64 = 2 * JOIN_APART_MS + (JOIN_BEGUN_MS << JOINS_BEGUN);
        let pause_ms = self.unmet_pause_ms(lease_ms).saturating_sub(JOIN_APART_MS);
        let opened_ms = self.opened_ms.saturating_add(OPENING_MS);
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
            next: NextAsk::none(),
            from_ms: 0,
            opened_ms: 0,
        }
    }

    /// Whether the JOIN of a member met at `now_ms`, whose next number is `next`, says that the member
    /// heard the one this session opened with, and is owed none: it is met while those that stood
    /// answer that one, and it sent before, so it is no JOIN a node opens with. Told of the nodes
    /// that count from 0, as this crate's and zenoh-pico's do; zenoh's opens at any number, so one
    /// past the few a node sends as it opens tells nothing.
    fn answered_by(&self, next: u64, now_ms: u64) -> bool {
        const AS_IT_OPENS: u64 = 1_024;
        // One that stood answers no later than its own interval, and its JOIN takes a while more.
        let answers =
            self.opened_ms != 0 && now_ms < self.opened_ms.saturating_add(2 * JOIN_APART_MS);
        answers && (1..AS_IT_OPENS).contains(&next)
    }

    /// Whether a member met at `now_ms` may have been there before this session, by whose `lease_ms`
    /// each that was has said a JOIN.
    fn stood(&self, lease_ms: u64, now_ms: u64) -> bool {
        self.opened_ms == 0 || now_ms <= self.opened_ms.saturating_add(lease_ms)
    }

    /// By when the members that stood as this session opened answered its JOIN: 0 before it left.
    fn met_by_ms(&self) -> u64 {
        match self.opened_ms {
            0 => 0,
            opened_ms => opened_ms.saturating_add(ASK_APART_OF_MEMBER_MS),
        }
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
        self.owes(owes | Self::UNTOLD);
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
        if self.opened_ms == 0 {
            self.opened_ms = now_ms.max(1);
        }
    }
}

/// The bit of the ids a session asks its group under for what its members declared
/// ([`group_ask_id`]), which no entity id a session counts from one reaches: below it lie a part
/// drawn from the session's id and, in the low bits, the ask's own. The answers go to the whole group
/// under the ask's id alone, so a member tells those to its own ask by ids no two members give at once.
pub const GROUP_ASK: InterestId = 1 << 31;
const ASK_NTH_BITS: u32 = 11;
const ASK_NTH: InterestId = (1 << ASK_NTH_BITS) - 1;

/// The id of the `nth` ask the session `own` makes its group.
pub fn group_ask_id(own: &SessionZid, nth: InterestId) -> InterestId {
    let asker = crate::text_hash::hash_apart(0, own.as_slice()) as InterestId;
    GROUP_ASK | asker & !ASK_NTH | nth & ASK_NTH
}

/// Beside the same parts, in the place of [`GROUP_ASK`]: the bit of the id of an ask no member may take for
/// its own ([`untaken_ask_id`]). No entity id reaches it either.
const GROUP_ASK_UNTAKEN: InterestId = 1 << 30;

/// The id of the `nth` ask of the session `own` as no member takes it for its own: one for a part of what the
/// members declare, as for the keys they number or on a key of the session's own, or one this session
/// does not answer itself. So it is none of [`group_ask_id`]'s, as a session of an earlier release takes each
/// of those for an ask for all, and reads the end of an answer to it as that of all its sender declares. It
/// says whose it is all the same, as the group hears each answer under the ask's id alone.
pub fn untaken_ask_id(own: &SessionZid, nth: InterestId) -> InterestId {
    group_ask_id(own, nth) & !GROUP_ASK | GROUP_ASK_UNTAKEN
}

/// Whether the ask `id` of a session's own comes after its first: what it asked for before, and hears in
/// part. The first takes the ids a session counts as it opens, ahead of any its program declares.
pub const fn asks_again(id: u64) -> bool {
    /// Past the four of the first ask, wherever in them its flags put it.
    const PAST_FIRST: u64 = 7;
    is_group_ask(id) && id & ASK_NTH as u64 >= PAST_FIRST
}

/// Which of `slots` turns the session `own` says the next part of an answer in, the last having left as
/// its clock read `since`: the members one ask is answered by begin at once and hear nothing of each
/// other's answers, so each draws its turns apart, and others the next time, as the receivers of a loss
/// draw the time of what they say of it (Floyd, Jacobson, Liu, McCanne and Zhang, "A Reliable Multicast
/// Framework for Light-weight Sessions and Application Level Framing", IEEE/ACM ToN 5(6), 1997). Two
/// that kept one step would fill the same place of a receiver's queue each time.
pub fn answer_slot(own: &SessionZid, since: u16, slots: u16) -> u16 {
    let drawn = crate::text_hash::hash_apart(since.into(), own.as_slice()) as u16;
    drawn.checked_rem(slots).unwrap_or(0)
}

/// Whether `id` is of an ask a session made its group, by either of the two names.
pub const fn is_group_ask(id: u64) -> bool {
    id >> GROUP_ASK_UNTAKEN.trailing_zeros() != 0 && id >> InterestId::BITS == 0
}

/// How many asks the session's own count tells apart lie from the ask `first` to the ask `id` of the same
/// session, both of one name. `None` where they are not.
pub fn asks_since(first: InterestId, id: u64) -> Option<InterestId> {
    let id = InterestId::try_from(id).ok()?;
    (id & !ASK_NTH == first & !ASK_NTH).then_some(id.wrapping_sub(first) & ASK_NTH)
}

/// Which session made its group the ask `id`, as its ids say: `None` for an Interest that is no such
/// ask.
pub fn group_asker(id: u64) -> Option<InterestId> {
    let id = InterestId::try_from(id).ok()?;
    (id & GROUP_ASK != 0).then_some(id & !ASK_NTH)
}

/// What the table notes of the member in a row, where the row's id and role leave room for it
/// (`crate::peer_row::PeerCommon::noted`): a field of the row's own would take each of its rows a word
/// more.
#[derive(Default)]
struct MemberNotes {
    /// The next number of its reliable channel the member's JOIN heard last stated, or the last one
    /// heard by then where that JOIN came behind it: its low bits, which the member's ring is read in.
    /// Its bytes, which are aligned to none.
    stated: core::cell::Cell<[u8; 4]>,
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
        u32::from_ne_bytes(self.stated.get())
    }

    fn states(&self, sent: u32) {
        self.stated.set(sent.to_ne_bytes());
    }
}

/// One row of the peer table: an address a node of the group sends from, and the room of one node, of
/// whichever addresses (`nodes`). `src` is `Some` from the JOIN that admitted a member there until
/// nothing is held of the node at that address any more.
struct PeerSlot<W: MemberRow> {
    /// The peer's transport SOURCE ADDRESS — the slot's primary key. Multicast Frame / KeepAlive /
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
    /// `vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_z_conduit_sn_list_decrement(entry->_sn_res, &entry->_sn_rx_sns);`). Holds a peer iff `src.is_some()`, and all of this as it was heard last
    /// where the member stands there no more.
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
    /// The row whose seat the node of the address has, of a row of an address.
    home: Home,
    /// Whether a member stands at the address.
    ear: Ear,
    /// The room of a node.
    seat: NodeSeat,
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
    /// first strip for this peer and CLEARED on `Self::falls` so a recycled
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
    /// chains, namespace ingress). CLEARED on `Self::falls` so a recycled slot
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
    /// declaration is stored as its literal). CLEARED on `Self::falls` so a
    /// recycled slot never inherits a dead peer's subscriptions — wz reclaims where
    /// zenoh LEAKS the `mcast_faces` shell (`router.rs:239`, write-only Vec).
    #[cfg(feature = "multicast-declarations")]
    remote_subs: core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>,
}

impl<W: MemberRow> PeerSlot<W> {
    /// Build a free slot in `slot`, where the dispatcher keeps it, field by field: a value of it moved
    /// there would be a copy in the frame of each function the construction passes through.
    fn init_in(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let at = slot.as_mut_ptr();
        // Names every field of the slot with no `..`, so one added to the struct stops this from
        // compiling until it is named here, and whoever names it reads it against the writes below.
        let _fields_are_written = |free: &Self| {
            let Self {
                src: _,
                rx: _,
                chains: _,
                told: _,
                home: _,
                ear: _,
                seat: _,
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
        // SAFETY: `at` points at storage for one slot that holds no value, and every field of it is
        // written below; the list above names each of them. With all written the slot is whole, and
        // it is lent as such.
        unsafe {
            addr_of_mut!((*at).src).write(None);
            crate::peer_row::PeerCommon::write_at(addr_of_mut!((*at).rx), 0);
            addr_of_mut!((*at).chains).write(MemberColumn::EMPTY);
            addr_of_mut!((*at).told).write(MemberTold::EMPTY);
            addr_of_mut!((*at).home).write(Home::of(0));
            addr_of_mut!((*at).ear).write(Ear::Stands);
            addr_of_mut!((*at).seat).write(NodeSeat::free());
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
        }
    }

    /// The member's JOIN stated `next` for its reliable channel, and `lease_ms`.
    fn states(&mut self, next: sn::Sn, lease_ms: u64) {
        // One that came late says of the member what was heard of it by now, which its next is past.
        let gates = self.rx.gates();
        let late = !gates.admits(crate::qos::Priority::DEFAULT, true, next);
        let past = gates.last_reliable().filter(|_| late).unwrap_or(next);
        self.rx.noted().states(sn::to_wire(past) as u32);
        self.rx.hold_to(lease_ms);
    }

    /// The gates seeded from `baseline` and the pairs its JOIN states, going back as `begins` has it: each
    /// at one before the number stated, so the frame of exactly that number passes the half-window gate
    /// (§3.2 `init_rx_seq`), as zenoh-pico does at a member's admission and at each JOIN of its
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_z_conduit_sn_list_decrement(entry->_sn_res, &entry->_sn_rx_sns);`).
    fn reseed(
        &self,
        mask: sn::Sn,
        baseline: &JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        begins: sn::JoinBegins,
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
            self.rx.gates().seed_join_per_priority(mask, &pairs, begins);
            return;
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = qos_next_sns;
        self.rx.gates().seed_join(
            mask,
            sn::from_wire(baseline.next_sn_reliable),
            sn::from_wire(baseline.next_sn_best_effort),
            begins,
        );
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
        !self.stands() && !self.told.holds()
    }

    /// Whether a member stands in the row: it was admitted at its address and has not gone from there.
    fn stands(&self) -> bool {
        self.src.is_some() && self.ear == Ear::Stands
    }

    /// Whether the member that stands in the row can no longer be read by it, as a JOIN of `terms` from its
    /// address says: terms refused that the rule says end a member or, where the rule judges a JOIN against
    /// the admission (`judged`), another role, lease or offer than the admission's.
    fn ends_by(&self, terms: &JoinTerms, judged: bool) -> bool {
        let (baseline, qos_next_sns) = match terms {
            JoinTerms::Refused { lets_go } => return *lets_go && self.stands(),
            JoinTerms::Agreed {
                baseline,
                qos_next_sns,
            }
            | JoinTerms::OfMember {
                baseline,
                qos_next_sns,
            } => (baseline, qos_next_sns),
        };
        #[cfg(feature = "transport-qos")]
        let same_offer = self.offered_qos == qos_next_sns.is_some();
        // A build of one conduit reads no offer, at the admission or here.
        #[cfg(not(feature = "transport-qos"))]
        let same_offer = qos_next_sns.is_none();
        let same = same_offer
            && self.rx.whatami() == Some(baseline.whatami)
            && self.rx.is_held_to(baseline.lease_ms);
        judged && !same && self.stands()
    }

    /// The verdict of the row's gates on `head`, of the member in it, whose row `row` is.
    fn gated(&self, row: usize, head: crate::peer_row::RxHead) -> HeadIngest {
        HeadIngest::Judged {
            peer_idx: row,
            verdict: self.rx.admit_head(head),
            sn_mask: self.rx.gates().ring(),
        }
    }

    /// The zid of the member that holds the row, where [`Self::as_member`] names one: read alone,
    /// with nothing else of the row copied.
    fn member_zid(&self) -> Option<&SessionZid> {
        self.rx
            .zid()
            .filter(|_| self.rx.whatami().is_some() && self.stands())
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

    /// The member stands at the address of the row no more, as `ear` says: what the row held for the
    /// frames of a member that stands goes, and the numbers and the lease stay until the row is of
    /// another address ([`crate::peer_row::PeerCommon::clear`]).
    // Out of line: a departure and a release free a row by this one body, which each inlined.
    #[inline(never)]
    fn falls(&mut self, ear: Ear) {
        self.ear = ear;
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
    }
}

/// The multicast Router: one session-level FSM plus a pool of the machines of its nodes (the §3.2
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
    /// walks the rows. A node counts at each address it stands at. Half a word, which leaves the counts below
    /// the room beside it.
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
    /// When the ask that is set leaves, and where none is, when the last was made ([`NextAsk`]).
    ask_ms: W::Word,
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
    /// No member lapses and no time of a node comes before this ([`Self::first_lapse_ms`]): the one due
    /// they share, raised by the walk that reads them ([`Self::sweep_one`]) and brought down by a member
    /// admitted or restating its lease (`Self::hold_lapse`) and by each event a node is given. A receipt
    /// only moves a lapse later and writes nothing here: the walk made when this comes finds it. 0 until
    /// a session's first walk.
    first_lapse_ms: core::cell::Cell<u64>,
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
        // such are its atomic words and the ask's; the rest of it is written through `Self::exclusive` alone, which
        // borrows this handle mutably.
        unsafe {
            let at = self.at.as_ptr();
            let ask_ms = || (*at).ask_ms.load(Ordering::Relaxed);
            join_due_ms(&(*at).owes_join, ask_ms, (*at).config.lease_ms)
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

crate::thin_fn_mut! {
    /// What a departure hands its row and what the row keeps of its member's messages: one type for
    /// every caller, so the table's departures are one body whoever lets a member go.
    pub(crate) struct OnEvict<Chains>: FnMut(row: usize, chains: &mut Chains);
}

/// One walk of a group's members at their lease due ([`MulticastDispatcher::sweep_one`]): the row it
/// reads next, the first lapse of the members it passed that stand, and the least lease they
/// stated.
#[derive(Debug, Clone, Copy)]
pub struct LapseWalk {
    at: usize,
    /// The walk was begun: the due of the table is what its nodes had it be since.
    begun: bool,
    first_lapse_ms: u64,
    #[cfg(feature = "transport-keepalive")]
    least_lease_ms: u64,
}

impl LapseWalk {
    /// A walk from the first row, with no lapse read yet.
    pub const fn new() -> Self {
        Self {
            at: 0,
            begun: false,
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
                ask_ms: _,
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
            addr_of_mut!((*at).ask_ms).write(WordCell::new(0));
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
            addr_of_mut!((*at).first_lapse_ms).write(core::cell::Cell::new(0));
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
        let sender = self.config.scope_members.then(|| {
            // A word from an address the node was met at another since says so beside the tag.
            let elsewhere = u64::from(!self.is_met_last(peer_idx));
            let home = self.home_at(peer_idx) == Some(peer_idx);
            crate::wire_id::at_address(self.sender_at(peer_idx), peer_idx, home)
                | elsewhere.wrapping_mul(crate::wire_id::MET_ELSEWHERE_SINCE)
        });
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

    /// Whether `judged` is of the head `head` of a frame that came from the address `src`, which no member
    /// holds, and not one of a member or of a session that does not run: of a node whose first JOIN is
    /// still to come, as a member met it in the middle of what it says or its first JOIN was lost, one the
    /// table had no room for, or one let go of. Nothing tells the sender that it goes unheard. Of an
    /// address whose numbers the table holds yet the reliable ones are counted as its next JOIN passes over
    /// them ([`Self::frames_missed_by`]), and the others here, which that JOIN is then past. Of any other
    /// `numbers` of its channel are noted as not lost, for the JOIN of a node that moved there.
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
        match self.ear_at(src).and_then(|row| self.peers.get(row)) {
            Some(slot) => !head.reliable && slot.rx.admit_head(head) != sn::RxAdmit::Stale,
            None => {
                self.notes_stranger(source_hash(src), numbers);
                true
            }
        }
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
    /// The JOIN a member let go of is back by seeds its channels under either rule, as does the one it is
    /// met by at a new address, and one of a member that was heard further on at another address
    /// ([`Self::heard_beside`]). A node that counts by one run of numbers does so wherever it stands, so
    /// none that any of its addresses heard is missed, and none that came to a new one ahead of the JOIN
    /// ([`Self::turned_away_head`]): the lost are the expected less the received, as a receiver of RTP
    /// counts them (RFC 3550, 6.4.1). None of one not known to go on from there, and none where another
    /// node took its row.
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
        let ring = sn::mask_from_res(baseline.sn_res);
        let of = |row: &usize| {
            let slot = self.peers.get(*row);
            slot.is_some_and(|slot| slot.rx.zid() == Some(&heard.zid))
        };
        let here = self.ear_at(heard.src).filter(of);
        let states = (baseline, qos_next_sns.as_ref());
        let shown_by_the_next = heard.judges_rejoin
            && here.is_some_and(|row| {
                self.standing_at(row).is_some() && !self.heard_beside(row, states)
            });
        let known = here.or_else(|| self.met_last_at(&heard.zid));
        let Some(known) = known.filter(|row| {
            !shown_by_the_next && self.is_of_life((*row, here.is_some()), heard, next, ring)
        }) else {
            return 0;
        };
        let missed = self.missed_by_all(known, here, states);
        missed.saturating_sub(self.stranger_numbers(source_hash(heard.src)))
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
        // An index that counts holds the addresses no member stands at any more too.
        debug_assert!(
            self.by_src.members().map_or_else(
                || self.peers.iter().filter(|p| p.stands()).count() == self.members as usize,
                |known| known >= self.members as usize
            ),
            "the member count drifted from the rows"
        );
        self.members as usize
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
    /// -> Stopped, every member released and none told, as zenoh deletes the
    /// transport whose reader failed (`io/zenoh-transport/src/multicast/transport.rs` @
    /// `let _ = self.manager.del_transport_multicast(&self.locator).await;`). The link release it
    /// asks is owed to the host that holds the link ([`Self::take_owed_duties`]).
    // Out of line: one JOIN in a group's life takes it.
    #[inline(never)]
    fn end_transport(&mut self) {
        self.session
            .process_event(SessionFsmMulticastEvent::MulticastStop);
        // The program ended nothing: the host joins the group again, as after a link it lost.
        let ended = self.session_duties(true);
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
    /// The release has no member stand any more. Where the group's link was `lost`, and so is laid again,
    /// each is known by its row as it was heard last, and its node is what it was: that this session's
    /// link ended says nothing of it, or that each went at once, which the next walk tells
    /// (`token-end-on-link-loss`). A session that is stopped forgets them all, and its grown rows go.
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
            if lost {
                for slot in self.peers.iter_mut().filter(|slot| slot.stands()) {
                    slot.falls(Ear::Fell);
                }
                if self.ends_with_link() {
                    self.lapse_by(0);
                }
            } else {
                self.forget_nodes();
                // While a row's told column keeps it, every row stays, as the change it keeps is told by
                // that row.
                if !self.peers.iter().any(|slot| slot.told.holds()) {
                    self.peers.shed_grown();
                }
            }
            self.members = 0;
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
    /// `_z_find_peer_entry(addr)`): a JOIN of agreed terms from a NEW address admits a member and
    /// records its zid and its baselines (§3.2 `init_rx_seq`, with the R311ks per-member lease window); one from a KNOWN address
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
    /// sequence numbers are left where the member's frames moved them, unless it states one behind
    /// them and not past what its last JOIN stated: that one came late, or is of another life of the
    /// member's, and the next frame says which (`docs/group-token-knowledge.md`, rule 8).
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
    #[inline]
    pub fn meet_join_seated(
        &mut self,
        join: HeardJoin,
        on_evict: impl FnMut(usize, &mut W::Chains),
        room: impl FnOnce() -> bool,
    ) -> JoinMet {
        self.meet_join_behind(Lapsed::NONE, join, on_evict, room)
    }

    /// [`Self::meet_join_seated`] behind what the departure of what stood at the JOIN's address came to,
    /// `left`, which the answer carries.
    // Out of line: inlined into the receive's walk, it cost that walk more than the bodies it
    // replaced cost apart.
    #[inline(never)]
    fn meet_join_behind(
        &mut self,
        mut left: Lapsed,
        join: HeardJoin,
        mut on_evict: impl FnMut(usize, &mut W::Chains),
        room: impl FnOnce() -> bool,
    ) -> JoinMet {
        let HeardJoin {
            zid,
            src,
            terms,
            judges_rejoin,
            begins: _,
            #[cfg(feature = "reassembly")]
            patch,
            life: _,
            now_ms,
        } = join;
        debug_assert!(
            ZENOH_JOIN_RULE_BUILT || !judges_rejoin,
            "zenoh's rule stated in a build without it"
        );
        let judges_rejoin = ZENOH_JOIN_RULE_BUILT && judges_rejoin;
        // The row of the JOIN's address, whether its member stands there or did.
        let mut here = self.ear_at(src);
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
        // and its row's release is written once. One that stands there no more is let go of by the
        // first alone.
        let ends_by_terms = !judges_rejoin && matches!(terms, JoinTerms::Refused { lets_go: true });
        let mismatch = here.and_then(|idx| {
            let peer = self.peers.get(idx)?;
            if !ends_by_terms && peer.rx.zid().is_some_and(|held| *held != zid) {
                return Some((idx, MulticastPeerLostReason::Replaced));
            }
            peer.ends_by(&terms, judges_rejoin)
                .then_some((idx, MulticastPeerLostReason::CapabilitiesChanged))
        });
        let refused = |left: Lapsed, why| JoinMet {
            left: left.lost,
            gone: left.duties,
            ..JoinMet::of(JoinOutcome::Refused(why))
        };
        if let Some((idx, reason)) = mismatch {
            let replaced = reason == MulticastPeerLostReason::Replaced;
            let stands = self.standing_at(idx).is_some();
            if !replaced {
                self.note_incompatible_join();
            }
            // Another node's id is terms the member is read by under zenoh's rule alone.
            if (judges_rejoin || !replaced)
                && stands
                && self.config.known_peer_mismatch.get()
                    == crate::policy::KnownPeerMismatch::EndTransport
            {
                self.end_transport();
                return refused(left, JoinRefuse::EndedTransport);
            }
            let how = if replaced {
                Departs::Leaves
            } else {
                Departs::Falls
            };
            left = self.departs(idx, reason, how, now_ms, OnEvict::new(&mut on_evict));
            if !replaced {
                return refused(left, JoinRefuse::TermsChanged);
            }
            here = None;
        }
        // The next frame of one that stands there no more is of terms it can not be read by.
        if let (JoinTerms::Refused { lets_go: true }, Some(slot)) =
            (terms, here.and_then(|idx| self.peers.get_mut(idx)))
        {
            if !slot.stands() {
                slot.ear = Ear::Unshared;
            }
        }
        let found = here.filter(|idx| self.standing_at(*idx).is_some());
        // A full table hears a node at the address it is met at last, and so does one that holds as many of
        // it as it may: the one it was heard from least lately makes room. A JOIN ends one member, which its
        // caller tells: where it ended the one whose address it came from, the next finds the room.
        let comes = found.is_none() && self.running && admits;
        let crowded = comes && self.addresses_of(&zid) >= ADDRESSES_OF_A_NODE;
        let has_room = (found.is_some() || self.has_room()) && !crowded;
        let leaves = (comes && !has_room && left == Lapsed::NONE)
            .then(|| self.heard_first_at(&zid))
            .flatten();
        let ends = leaves.map_or(JoinEnds::Ended(left), JoinEnds::Oldest);
        let has_room = has_room || leaves.is_some();
        if judges_rejoin && self.running && !has_room {
            self.count_refusal();
            return refused(left, JoinRefuse::PeerTableFull);
        }
        // Terms a member's JOIN is heard by admit no node at an address no member holds.
        let Some((baseline, qos_next_sns)) = agreed.filter(|_| admits || found.is_some()) else {
            self.note_incompatible_join();
            return refused(left, JoinRefuse::Unshared);
        };
        if !self.running {
            return JoinMet {
                outcome: JoinOutcome::SessionNotRunning,
                ..refused(left, JoinRefuse::Unshared)
            };
        }
        if !has_room {
            self.count_refusal();
            return refused(left, JoinRefuse::PeerTableFull);
        }
        let met = self.meet_node(
            &join,
            (baseline, qos_next_sns),
            (here, ends),
            room,
            OnEvict::new(&mut on_evict),
        );
        #[cfg(feature = "reassembly")]
        if let Some(slot) = self
            .find_by_src(src)
            .filter(|_| matches!(met.outcome, JoinOutcome::Admitted | JoinOutcome::Refreshed))
            .and_then(|idx| self.peers.get(idx))
        {
            slot.rx.read_chains_at(crate::extpatch::negotiate_patch(
                crate::extpatch::CURRENT_PATCH,
                patch,
            ));
        }
        met
    }

    /// [`Self::meet_join_seated`] for a JOIN that came behind the Close a session begins with, in its
    /// datagram. What stood at its address is over, told gone as by its own Close whatever the group's
    /// `known-peer-mismatch` has a JOIN do to a member, unless it is of the node this JOIN is of and on its
    /// terms, whose life its own row judges: no session changes the terms it began with. The JOIN states its
    /// terms and its numbers anew, so it is judged against no admission.
    // Apart from the JOIN's own body, which every beacon of every member goes through: a session begins once.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-join",
        feature = "codec-frame",
        feature = "codec-close"
    ))]
    #[cold]
    #[inline(never)]
    pub(crate) fn meet_join_begun(
        &mut self,
        mut join: HeardJoin,
        mut on_evict: impl FnMut(usize, &mut W::Chains),
        room: impl FnOnce() -> bool,
    ) -> JoinMet {
        let judged = ZENOH_JOIN_RULE_BUILT && join.judges_rejoin;
        let over = self.ear_at(join.src).filter(|idx| {
            self.peers.get(*idx).is_some_and(|peer| {
                peer.rx.zid().is_some_and(|held| *held != join.zid)
                    || peer.ends_by(&join.terms, judged)
            })
        });
        let left = match over {
            Some(idx) => self.departs(
                idx,
                MulticastPeerLostReason::Closed,
                Departs::Leaves,
                join.now_ms,
                OnEvict::new(&mut on_evict),
            ),
            None => Lapsed::NONE,
        };
        join.judges_rejoin = false;
        join.begins = true;
        self.meet_join_behind(left, join, on_evict, room)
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
        self.lapse_by(lapse_ms);
    }

    /// The table is walked no later than at `due_ms`.
    fn lapse_by(&self, due_ms: u64) {
        let first_ms = self.first_lapse_ms.get();
        self.first_lapse_ms.set(first_ms.min(due_ms));
    }

    /// The instant no member lapses before and no time of a node comes, `u64::MAX` where none will: the
    /// one due a host holds for its members' leases, at which it walks them ([`Self::sweep_one`]). The walk answers the
    /// first lapse of the members it leaves, a member admitted or restating its lease since brings
    /// it down to its own, and one heard since lapses later than it, which the next walk finds.
    /// 0 before a session's first walk.
    pub fn first_lapse_ms(&self) -> u64 {
        self.first_lapse_ms.get()
    }

    /// Renew the table for the next session of its group, `config`'s: the session's machine
    /// built anew and its counts read from nothing, while the rows stay, so a host's group keeps
    /// one member table across its joins as zenoh-pico's multicast transport keeps its peer list.
    /// A session still running is stopped first, which forgets its members; the link that stop asks to
    /// close is the caller's, which lets it go with the session.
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
            ask_ms,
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
        ask_ms.store(0, Ordering::Relaxed);
        *unanswered = Unanswered::none();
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
        first_lapse_ms.set(0);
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
    /// JOIN of it, which a holder that takes one ahead of its own sends marks.
    pub fn tells_owed_join(&self) -> bool {
        let owes = &self.owes_join.owes;
        let held = owes.load(Ordering::Relaxed);
        owes.store(held & !JoinDebt::UNTOLD, Ordering::Relaxed);
        held & JoinDebt::UNTOLD != 0
    }

    /// When the JOIN the session owes the group leaves, on its step's clock, or, where it owes none
    /// ([`Self::owes_join`]), the next ask of the group ([`Self::takes_ask`]): 0 at once, `u64::MAX` for
    /// neither.
    pub fn join_due_ms(&self) -> u64 {
        let ask_ms = || self.ask_ms.load(Ordering::Relaxed);
        join_due_ms(&self.owes_join, ask_ms, self.config.lease_ms)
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
        self.owes_join.left(now_ms, to_all);
    }

    /// The link had no room for the JOIN [`Self::take_owed_join`] owed: it is owed still, to the
    /// session's next step.
    pub fn owe_join(&self) {
        self.owes_join.owes(JoinDebt::NOW);
    }

    /// The row `row`, where a member stands in it.
    fn standing_at(&self, row: usize) -> Option<&PeerSlot<W>> {
        self.peers.get(row).filter(|peer| peer.stands())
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
            life: None,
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
    /// ([`close_by_src`] / [`drop_by_src`] / [`sweep_with`]) so a
    /// recycled index can never continue a dead peer's chain.
    ///
    /// [`close_by_src`]: MulticastDispatcher::close_by_src
    /// [`drop_by_src`]: MulticastDispatcher::drop_by_src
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

    /// Let go of the member at source address `src` for `reason`, a Close it said
    /// ([`MulticastPeerLostReason::Closed`]) or what its host found: `None` where the table knows of no
    /// node there, so an unattributable datagram makes no departure. A member that said it goes is known
    /// there no more, and the node whose last address it was goes with it; of any other the address keeps
    /// the numbers held there, by which a word of it is read. The row and what it keeps of the member's
    /// messages are handed to `on_evict` first, so the next member of the row cannot go on with them.
    pub fn drop_by_src(
        &mut self,
        src: SocketAddr,
        reason: MulticastPeerLostReason,
        now_ms: u64,
        mut on_evict: impl FnMut(usize, &mut W::Chains),
    ) -> Option<Lapsed> {
        let idx = self.ear_at(src)?;
        let how = match reason {
            MulticastPeerLostReason::Closed | MulticastPeerLostReason::Replaced => Departs::Leaves,
            _ => Departs::Falls,
        };
        Some(self.departs(idx, reason, how, now_ms, OnEvict::new(&mut on_evict)))
    }

    /// Ingest an explicit Close from the peer at `src` (§3.2; the Close carries no zid, so it is
    /// attributed by source address), of a host that keeps nothing beside the member's row.
    pub fn close_by_src(&mut self, src: SocketAddr, now_ms: u64) -> Option<Lapsed> {
        self.drop_by_src(src, MulticastPeerLostReason::Closed, now_ms, |_, _| {})
    }

    /// Let every member go whose hold window
    /// (`last_seen + advertised lease`)
    /// has wholly elapsed at `now_ms`, counted from the end of the
    /// millisecond `last_seen` names. R311ks — each peer is held per ITS OWN
    /// JOIN-advertised lease (zenoh-pico evicts against `peer->_lease`,
    /// multicast/lease.c:124). Returns
    /// the number of members let go (§3.1 PeerSweep).
    pub fn sweep(&mut self, now_ms: u64) -> usize {
        self.sweep_with(now_ms, |_| {}, |_| {})
    }

    /// [`sweep`](MulticastDispatcher::sweep) with an observer of each row let go of, handed its index
    /// before the row can be another member's: the reassembly-running host aborts that member's chains
    /// there, as pico's per-entry dbufs die with the peer entry. `on_lapsed` is handed what each let go,
    /// and each time of a node that came ([`Self::sweep_one`]).
    ///
    /// What a table keeps of a member's messages in its own row ([`MemberRow::Chains`]) is not
    /// handed here: such a table is swept by [`Self::sweep_one`], whose observer is given it.
    ///
    /// A session that is not running holds no member for it to let go of (see [`Self::is_running`]).
    pub fn sweep_with(
        &mut self,
        now_ms: u64,
        mut on_evict: impl FnMut(usize),
        mut on_lapsed: impl FnMut(Lapsed),
    ) -> usize {
        let mut expired = 0usize;
        let mut walk = LapseWalk::new();
        let mut evicted = |at: usize, _: &mut W::Chains| on_evict(at);
        while let Some(lapsed) = self.sweep_one(now_ms, &mut walk, &mut evicted) {
            expired = expired.saturating_add(usize::from(lapsed.lost.is_some()));
            on_lapsed(lapsed);
        }
        expired
    }

    /// The next member past the rows `walk` read whose lease lapsed at `now_ms`, let go of, its row and
    /// what the row keeps of its messages handed to `on_evict` first, or the next time of a node that came
    /// by then: `None` once no row past them has either. A node's come whether the session runs or not, as
    /// what a node declared outlives a link of the group's by its lease. A walk made before the first lapse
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
    ) -> Option<Lapsed> {
        self.next_lapsed(now_ms, walk, OnEvict::new(on_evict))
    }

    // Out of line: one walk for every host's sweep.
    #[inline(never)]
    fn next_lapsed(
        &mut self,
        now_ms: u64,
        walk: &mut LapseWalk,
        on_evict: OnEvict<'_, W::Chains>,
    ) -> Option<Lapsed> {
        if !walk.begun {
            if now_ms < self.first_lapse_ms.get() {
                return None;
            }
            walk.begun = true;
            self.first_lapse_ms.set(u64::MAX);
        }
        while let Some(slot) = self.peers.get(walk.at) {
            let at = walk.at;
            // A row no member stands in has no lease to judge.
            let due_ms = slot.rx.lapse_due_ms().filter(|_| slot.stands());
            if due_ms.is_some_and(|due_ms| now_ms >= due_ms) {
                let reason = MulticastPeerLostReason::LeaseExpired;
                // Of the addresses of a node whose leases are over by now, the one that fell silent first
                // goes first: the node is left at the one it was heard at last.
                let at = self.fell_first(at);
                return Some(self.departs(at, reason, Departs::Falls, now_ms, on_evict));
            }
            if let Some(duties) = self.node_time(at, now_ms) {
                return Some(Lapsed { lost: None, duties });
            }
            for due_ms in [due_ms, self.node_due_ms(at, now_ms)].into_iter().flatten() {
                walk.first_lapse_ms = walk.first_lapse_ms.min(due_ms);
            }
            #[cfg(feature = "transport-keepalive")]
            if let Some(lease_ms) = slot.rx.lease_ms().filter(|_| slot.stands()) {
                walk.least_lease_ms = walk.least_lease_ms.min(lease_ms);
            }
            walk.at = at.wrapping_add(1);
        }
        #[cfg(feature = "transport-keepalive")]
        {
            self.least_lease_ms = walk.least_lease_ms;
        }
        self.lapse_by(walk.first_lapse_ms);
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

    /// The row of the member that stands at `src` ([`Self::ear_at`]).
    fn find_by_src(&self, src: SocketAddr) -> Option<usize> {
        self.ear_at(src)
            .filter(|row| self.standing_at(*row).is_some())
    }

    /// The row of the address `src`, whether its member stands there or did: by the index of a table that
    /// grows, by a scan of the fixed rows of one that does not, and by the links of its spare rows.
    // One body: the scan compares an address of either family against every row, and each of the
    // receive's handlers that names a member by its source inlined a copy of it.
    #[inline(never)]
    pub(crate) fn ear_at(&self, src: SocketAddr) -> Option<usize> {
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

/// Tell `on_event` what a node of the group has its lines do, where it has them do anything.
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) fn tell_duties<F>(on_event: &mut crate::group_hold::Held<'_, F>, duties: NodeDuties)
where
    F: crate::driver_loop::EventSink + ?Sized,
{
    if !duties.duties.is_none() {
        on_event.event(crate::driver_loop::IterationEvent::MulticastNodeDuties(
            duties,
        ));
    }
}

/// Tell `on_event` of a member that went, and what its node has its lines do.
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) fn tell_lapsed<F>(on_event: &mut crate::group_hold::Held<'_, F>, lapsed: Lapsed)
where
    F: crate::driver_loop::EventSink + ?Sized,
{
    if let Some(lost) = lapsed.lost {
        on_event.event(crate::driver_loop::IterationEvent::MulticastPeerLost(lost));
    }
    tell_duties(on_event, lapsed.duties);
}

/// Judge the head of a `Frame` or a `Fragment` from the address of row `row`, telling `on_event` what it
/// is to the node it came from: the one gate of a group's datagrams
/// ([`MulticastDispatcher::admit_member_head`]).
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) fn admit_head<const MAX_PEERS: usize, F, Grow: TableGrowth, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    row: Option<usize>,
    head: crate::peer_row::RxHead,
    now_ms: u64,
    on_event: &mut crate::group_hold::Held<'_, F>,
) -> HeadIngest
where
    F: crate::driver_loop::EventSink + ?Sized,
{
    let judged = dispatcher
        .get(on_event.hold())
        .admit_head_of(row, head, now_ms);
    if judged != HeadIngest::Unsettled {
        return judged;
    }
    let met = dispatcher
        .exclusive(on_event.hold())
        .judge_head(row, head, now_ms);
    if let Some(facts) = met.arrived {
        on_event.event(crate::driver_loop::IterationEvent::MulticastPeerArrived(
            facts,
        ));
    }
    tell_duties(on_event, met.duties);
    met.judged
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
    let row = dispatcher.get(on_event.hold()).ear_at(src);
    let judged = admit_head(dispatcher, row, head, now_ms, &mut on_event);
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
        HeadIngest::Unsettled | HeadIngest::UnknownPeer | HeadIngest::SessionNotRunning => {
            // Of one that carries nothing its sender left out the number ahead of it too (below).
            #[cfg(wz_group_counts_loss)]
            if dispatcher.get(on_event.hold()).turned_away_head(
                judged,
                src,
                head,
                u32::from(fragment.payload.is_empty()).saturating_add(1),
            ) {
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

    /// Two members that began an answer in one step go on in steps of their own, and in others the next
    /// time, none past those there are. Turned red by a draw that leaves the member or the time out.
    #[test]
    fn members_that_answer_at_once_go_on_apart() {
        const SLOTS: u16 = 4;
        const TIMES: u16 = 400;
        let own = |byte| SessionZid::from_array([byte; 16]);
        let (near, far) = (own(1), own(2));
        let mut met = 0;
        let mut drawn = [0_u16; SLOTS as usize];
        for since in 0..TIMES {
            let slot = answer_slot(&near, since, SLOTS);
            drawn[usize::from(slot)] += 1;
            met += u16::from(slot == answer_slot(&far, since, SLOTS));
        }
        assert!(met < TIMES / 2, "{met} of {TIMES} in one step");
        assert!(drawn.iter().all(|of| *of > TIMES / 10), "{drawn:?}");
        assert_eq!(answer_slot(&near, 7, 0), 0);
    }

    /// A session's first ask of its group is told from those after it by either name, and no Interest of a
    /// program's is one. Turned red by a count read past the id's own bits of it.
    #[test]
    fn an_ask_after_a_sessions_first_says_so() {
        let own = SessionZid::from_array([7; 16]);
        for name in [group_ask_id, untaken_ask_id] {
            for first in [1, 2, 3, 6] {
                assert!(!asks_again(name(&own, first).into()), "{first}");
            }
            for later in [7, 10, 11, 2_047] {
                assert!(asks_again(name(&own, later).into()), "{later}");
            }
        }
        assert!(!asks_again(700), "a program's");
    }

    /// The head of a frame of the DEFAULT conduit numbered `sn` on `reliable`'s channel.
    pub(super) fn frame_head(reliable: bool, sn: u64) -> crate::peer_row::RxHead {
        crate::peer_row::RxHead {
            priority: crate::qos::Priority::DEFAULT,
            reliable,
            sn,
        }
    }
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    pub(super) const ZID_A: SessionZid = SessionZid::from_array([0xAA; 16]);
    pub(super) const ZID_B: SessionZid = SessionZid::from_array([0xBB; 16]);
    pub(super) const ZID_C: SessionZid = SessionZid::from_array([0xCC; 16]);

    // Distinct peer source addresses (the addr-keyed peer table's primary
    // key); the port distinguishes them on a shared loopback host.
    pub(super) const SRC_A: SocketAddr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 1);
    pub(super) const SRC_B: SocketAddr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 2);
    pub(super) const SRC_C: SocketAddr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 3);

    pub(super) const NO_LINK_DUTY: MulticastLinkDuties = MulticastLinkDuties {
        open: false,
        release: false,
    };
    pub(super) const OPEN_LINK: MulticastLinkDuties = MulticastLinkDuties {
        open: true,
        release: false,
    };
    const RELEASE_LINK: MulticastLinkDuties = MulticastLinkDuties {
        open: false,
        release: true,
    };

    /// Whether a member of the id `zid` spells stands at any address.
    fn stands<const N: usize, Grow: TableGrowth>(
        d: &MulticastDispatcher<N, Grow>,
        zid: &[u8],
    ) -> bool {
        let asked = SessionZid::new(zid).ok();
        let mut members = d.peers.iter().filter_map(PeerSlot::member_zid);
        members.any(|member| Some(member) == asked.as_ref())
    }

    /// Whether a member that stood at `src` said at `now_ms` that it goes.
    fn closes<const N: usize, Grow: TableGrowth>(
        d: &mut MulticastDispatcher<N, Grow>,
        src: SocketAddr,
        now_ms: u64,
    ) -> bool {
        d.close_by_src(src, now_ms)
            .is_some_and(|gone| gone.lost.is_some())
    }

    fn running_dispatcher<const N: usize>(lease_ms: u64) -> MulticastDispatcher<N> {
        running_with::<N>(MulticastConfig::new(lease_ms))
    }

    pub(super) fn running_with<const N: usize>(config: MulticastConfig) -> MulticastDispatcher<N> {
        running_table::<N, FixedTable>(config, NoKeys)
    }

    /// A running dispatcher of `N` fixed rows that grows past them to the cap `config` states.
    #[cfg(feature = "alloc")]
    pub(super) fn running_growing<const N: usize>(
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
            assert!(closes(&mut d, SRC_A, 0));
            assert_eq!(
                d.ingest_join(ZID_B, SRC_B, sn0(), 10),
                JoinOutcome::Admitted
            );
            assert_eq!(d.peer_index_by_src(SRC_B), Some(row), "CONTROL: A's row");
            assert!(marked(&d), "B has not said a list");
        }
    }

    /// A member something was missed of is read by the session's list again once it ended an answer to the
    /// ask for the keys it numbers, and not one that says a number of its own. The CONTROLs are an answer
    /// that ends with no such ask, one something was missed of after the ask, and that of another member,
    /// met since. Turned red by any of them that settles the member (`PeerList::heard_whole`,
    /// `MulticastDispatcher::keys_told`).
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
        let loses = |d: &mut MulticastDispatcher<2>, src, sn| {
            let heard = d.admit_member_head(src, frame_head(true, sn), 1);
            assert!(matches!(heard.judged.verdict(), Some(RxAdmit::Gap { .. })));
        };
        let met = |from| {
            let mut d = running_with::<2>(MulticastConfig::new(5_000).scoping_members());
            d.set_key_list(Some(GroupList::new(ids.clone(), forms)));
            let first = JoinBaseline {
                next_sn_reliable: from,
                ..sn0()
            };
            assert_eq!(d.ingest_join(ZID_A, SRC_A, first, 0), JoinOutcome::Admitted);
            d.hear_list(SRC_A, None);
            d
        };
        let doubted = || {
            let mut d = met(0);
            assert!(reads(&d) && !d.asks_keys(), "CONTROL: nothing lost");
            loses(&mut d, SRC_A, 1);
            assert!(!reads(&d) && d.asks_keys());
            d
        };
        let mut d = doubted();
        d.keys_told(d.sender_at(0));
        assert!(!reads(&d) && d.asks_keys(), "it was asked for no key");

        d.keys_asked();
        loses(&mut d, SRC_A, 3);
        d.keys_told(d.sender_at(0));
        assert!(!reads(&d), "its answer may have begun with a key");
        d.keys_asked();
        d.keys_told(d.sender_at(0));
        assert!(reads(&d) && !d.asks_keys());

        // Every node is to end an answer once something of a member was dropped that was asked or lost.
        let d = doubted();
        assert!(!d.asks_keys_of_all(), "nothing it named is owed");
        d.number_unread(d.sender_at(0));
        assert!(d.asks_keys_of_all());
        d.keys_asked();
        assert!(d.asks_keys_of_all(), "it is yet to answer");
        d.keys_told(d.sender_at(0));
        assert!(reads(&d) && !d.asks_keys_of_all());
        let late = met(40);
        late.number_unread(late.sender_at(0));
        assert!(!reads(&late) && late.asks_keys() && !late.asks_keys_of_all());
        late.keys_asked();
        assert!(late.asks_keys_of_all(), "it is yet to answer");
        late.keys_told(late.sender_at(0));
        assert!(reads(&late) && !late.asks_keys() && !late.asks_keys_of_all());

        let mut d = doubted();
        d.keys_asked();
        let other = d.ingest_join(ZID_B, SRC_B, sn0(), 0);
        assert_eq!(other, JoinOutcome::Admitted);
        d.hear_list(SRC_B, None);
        loses(&mut d, SRC_B, 1);
        d.keys_told(d.sender_at(1));
        assert!(!reads_at(&d, 1) && !reads(&d), "met since the ask");
        d.keys_told(d.sender_at(0));
        assert!(reads(&d) && !reads_at(&d, 1), "CONTROL");

        let d = doubted();
        d.keys_asked();
        let row = d.peers.get(0).expect("its row");
        row.list().hears(Evidence::Declared);
        d.keys_told(d.sender_at(0));
        assert!(!reads(&d) && !d.asks_keys(), "for its life");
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
            assert!(closes(&mut d, SRC_A, 0));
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
        assert!(closes(&mut d, SRC_A, 0));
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
                d.admit_member_head(SRC_C, frame_head(true, 40), 10).judged,
                HeadIngest::UnknownPeer
            ),
            "C's datagram is read from no member"
        );
        assert!(
            matches!(
                d.admit_member_head(SRC_A, frame_head(true, 0), 20).judged,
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
    pub(super) fn sn0() -> JoinBaseline {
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
    pub(super) fn heard(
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
            life: None,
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
            JoinMet::of(JoinOutcome::Refused(JoinRefuse::Unshared))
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
        assert_eq!(by_row(&d).0, [c, b], "the new zid at A, in its row");
        assert!(same(&d), "CONTROL: the members' own");
        // B was last heard at 0, A at 1_000: no member stands in B's row, which the walk reads on past.
        assert_eq!(d.sweep(5_500), 1);
        let (ids, rows) = by_row(&d);
        assert_eq!(ids, [c], "the member left");
        assert!(rows >= 2, "the walk reached past the row of none: {rows}");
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
    pub(super) struct HeldMark(pub(super) core::cell::Cell<bool>);

    impl MemberTold for HeldMark {
        const EMPTY: Self = Self(core::cell::Cell::new(false));

        fn holds(&self) -> bool {
            self.0.get()
        }
    }

    /// A row whose told column is a [`HeldMark`].
    pub(super) type MarkedRow =
        crate::member_row::RowWithChains<core::cell::Cell<u64>, (), HeldMark>;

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
    /// Turned red by a departure that leaves the count (`MulticastDispatcher::departs`), an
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

        assert!(closes(&mut d, SRC_B, 0));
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
        assert!(stands(&d, &ZID_A));
        assert!(d.peer_index_by_src(SRC_A).is_some());
        assert!(!stands(&d, &ZID_B));
        assert_eq!(d.peer_index_by_src(SRC_B), None);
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
            assert!(stands(&d, asked));
        }
        for asked in [&[][..], &[0], &[0x61], &[0x61, 0x62, 0x63]] {
            assert!(!stands(&d, asked));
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
        assert!(closes(&mut d, SRC_A, 0));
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
        assert!(stands(&d, &ZID_A));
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
        assert!(closes(&mut d, SRC_A, 0));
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
            lost.and_then(|gone| gone.lost)
                .is_some_and(|lost| lost.peer == ZID_A),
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
                |gone| {
                    let Some(lost) = gone.lost else {
                        return;
                    };
                    if lost.peer == ZID_A {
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
    /// B, held to 3 s and admitted at 5 s beside A, held to 9 s, is let go at 8.001 s, and the next frame
    /// it sends has it a member again. The CONTROL is A, heard at 7 s, which stands. Turned red by an
    /// admission that leaves the due where the walk before it put it
    /// (`MulticastDispatcher::hold_lapse`), under which B stood until a judgment of the group's.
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
        assert!(stands(&d, &ZID_A), "CONTROL");
        assert!(!stands(&d, &ZID_B));
        assert_eq!(d.first_lapse_ms(), 16_001, "A's lapse");
        let back = d.admit_member_head(SRC_B, frame_head(true, 0), 8_002);
        assert_eq!(back.judged.verdict(), Some(RxAdmit::Accept));
        assert_eq!(back.arrived.map(|facts| facts.zid), Some(ZID_B));
        assert!(stands(&d, &ZID_B));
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
        assert!(lost
            .and_then(|gone| gone.lost)
            .is_some_and(|lost| lost.peer == ZID_A));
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
        assert!(closes(&mut d, src(7), 0));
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

        assert!(closes(&mut d, member_src(1), 0));
        assert_eq!(
            d.ingest_join([0x13].into(), member_src(3), sn0(), 1),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.peer_index_by_src(member_src(3)),
            Some(1),
            "the freed grown row is reused, not a new one added"
        );
        assert!(stands(&d, &[0x13]));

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
    /// an admission enters the address, a Close takes it out, a freed row taken by another member answers
    /// for that member only, a lease expiry leaves the address, at which its member may be heard again,
    /// until its row is taken, and the reset with the link empties it.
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

        assert!(closes(&mut d, a, 0));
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
        assert_eq!(d.by_src.lookup(&b), Some(Some(1)), "a lease expiry");
        assert_eq!(d.peer_index_by_src(b), None, "of a member no more");
        assert_eq!(d.by_src.members(), Some(2));
        assert_eq!(d.active_peers(), 1);
        for (n, row) in [(3, 2), (4, 3), (5, 1)] {
            let src = member_src(n);
            let admitted = d.ingest_join([n as u8 + 1].into(), src, sn0(), 5_500);
            assert_eq!(admitted, JoinOutcome::Admitted, "{n}");
            assert_eq!(d.by_src.lookup(&src), Some(Some(row)), "{n}");
        }
        assert_eq!(d.by_src.lookup(&b), Some(None), "its row taken");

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

    /// The row found by an address in a table `make` runs is, after each of any steps, the one a scan of
    /// the rows finds, as is the member found there, and the table counts the members that stand.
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
                        let _ = closes(&mut d, pool[k], 0);
                    }
                    _ => {
                        now += draw(4_000);
                        let _ = d.sweep(now);
                    }
                }
                for src in pool {
                    let row = d.peers.iter().position(|peer| peer.matches_src(src));
                    assert_eq!(d.ear_at(src), row, "round {round} step {step}: {src}");
                    let stands = |row: &usize| d.peers.get(*row).is_some_and(PeerSlot::stands);
                    let member = row.filter(stands);
                    assert_eq!(
                        d.find_by_src(src),
                        member,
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
        assert!(closes(&mut d, SRC_A, 0));
        assert_eq!(d.active_peers(), 0);
        assert!(!stands(&d, &ZID_A));
    }

    /// Closing an unknown address is a no-op returning `false`.
    #[test]
    fn close_unknown_src_returns_false() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        assert!(!closes(&mut d, SRC_B, 0));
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
        assert!(stands(&d, &ZID_B));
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
        assert!(!stands(&d, &ZID_A));
        assert!(stands(&d, &ZID_B));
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
        assert!(!stands(&d, &ZID_A));
        assert_eq!(d.sweep(u64::MAX / 2), 0);
        assert!(stands(&d, &ZID_B));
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
        assert!(stands(&d, &ZID_A));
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
        assert!(stands(&d, &ZID_A));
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
        assert!(closes(&mut d, SRC_A, 0));
        // Slot freed -> B is admitted into the reclaimed slot.
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 100),
            JoinOutcome::Admitted
        );
        assert!(stands(&d, &ZID_B));
        assert!(!stands(&d, &ZID_A));
    }

    /// A burst of one member's datagrams, then another's, resolves each datagram to its own row
    /// by the row the last one came from, and a row that member left is not taken for it: a Close
    /// frees row 0 and another member takes it while the hint still names it, and the first
    /// member's next datagram finds no row. Turned red by a hint that answers its row without the
    /// address compare in `find_by_src`, or by one that is not written there.
    #[test]
    fn a_burst_of_one_member_then_another_resolves_each_datagram_to_its_own_row() {
        let row = |d: &mut MulticastDispatcher<4>, src: SocketAddr, sn: u64| match d
            .admit_member_head(src, frame_head(true, sn), 10)
            .judged
        {
            HeadIngest::Judged { peer_idx, .. } => Some(peer_idx),
            HeadIngest::Unsettled | HeadIngest::UnknownPeer | HeadIngest::SessionNotRunning => None,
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
            assert_eq!(row(&mut d, src, sn), Some(at), "{src} sn {sn}");
            assert_eq!(d.last_row.get(), at as u64, "the hint follows {src}");
        }

        assert!(closes(&mut d, SRC_A, 0));
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 20),
            JoinOutcome::Admitted
        );
        assert_eq!(d.last_row.get(), 0, "the hint still names the row C took");
        assert_eq!(row(&mut d, SRC_A, 3), None, "a member that left has no row");
        assert_eq!(row(&mut d, SRC_C, 0), Some(0));

        assert_eq!(row(&mut d, SRC_B, 2), Some(1));
        assert!(closes(&mut d, SRC_B, 0));
        assert_eq!(d.last_row.get(), 1, "the hint names the freed row");
        assert_eq!(row(&mut d, SRC_B, 3), None, "a freed row is not the hint's");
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
                    .judged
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
            assert!(peer.src.is_none(), "of no address");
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
        assert!(d.peer_index_by_src(SRC_B).is_some());
        assert_eq!(d.peer_zid_by_src(SRC_B), Some(&[0xAA; 16][..]));
        assert_eq!(
            d.admit_member_head(SRC_B, frame_head(true, 100), 0)
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        );
        #[cfg(feature = "reassembly")]
        assert!(!d.peer_honours_fragment_markers(0));
        assert_eq!(d.ingest_join(ZID_C, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.peer_index_by_src(SRC_A), Some(1));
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
        let untaken = [5, 6].map(|nth| untaken_ask_id(&ZID_A, nth));
        for id in untaken {
            assert!(group_asker(id.into()).is_none() && is_group_ask(id.into()));
        }
        assert!(
            untaken[0] != untaken[1] && untaken[0] != untaken_ask_id(&ZID_B, 5),
            "apart"
        );
        assert!(is_group_ask(ours.into()));
        let entity = crate::wire_id::RequestNames::entities_from(ZID_A.as_slice(), 0);
        for id in [entity.into(), u64::MAX, 1 << 32] {
            assert!(
                group_asker(id).is_none() && !is_group_ask(id),
                "{id:#x}: an entity's, or of no width an ask has"
            );
        }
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
        let heard = |d: &mut MulticastDispatcher<3>, src, now_ms| {
            let _ = d.admit_member_head(src, frame_head(true, 0), now_ms);
        };
        // Each answered by both.
        for now_ms in (1_000..5_000).step_by(50) {
            assert!(!d.asks_members(now_ms), "CONTROL: {now_ms}");
            heard(&mut d, SRC_A, now_ms + 1);
            heard(&mut d, SRC_B, now_ms + 1);
        }
        // From here on the second answers none.
        let mut behind = alloc::vec::Vec::new();
        for now_ms in (10_000..50_000).step_by(50) {
            if d.asks_members(now_ms) {
                behind.push(now_ms - 10_000);
            }
            heard(&mut d, SRC_A, now_ms + 1);
        }
        assert_eq!(behind, [200, 400, 800, 1_600, 3_200, 6_400, 12_800]);
        // It answers again, and then at another address alone.
        heard(&mut d, SRC_B, 50_000);
        assert!(!d.asks_members(50_000));
        assert_eq!(
            d.ingest_join(ZID_B, SRC_C, sn0(), 50_001),
            JoinOutcome::Admitted
        );
        for now_ms in (50_000..52_000).step_by(50) {
            assert!(!d.asks_members(now_ms), "at its other address: {now_ms}");
            heard(&mut d, SRC_A, now_ms + 1);
            heard(&mut d, SRC_C, now_ms + 1);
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

    /// How far one ask of a session lies past another is counted over the end of its own count, and not at all
    /// between two sessions' or the two names. Turned red by ids told apart as they are
    /// (`asks_since`).
    #[test]
    fn the_asks_of_a_session_are_counted_over_the_end_of_its_count() {
        let first = untaken_ask_id(&ZID_A, ASK_NTH - 1);
        for (past, nth) in [(0, ASK_NTH - 1), (1, ASK_NTH), (2, ASK_NTH + 1)] {
            let id = untaken_ask_id(&ZID_A, nth);
            assert_eq!(asks_since(first, id.into()), Some(past), "{nth}");
        }
        for other in [
            untaken_ask_id(&ZID_B, ASK_NTH).into(),
            group_ask_id(&ZID_A, ASK_NTH).into(),
            u64::from(first) | 1 << 32,
        ] {
            assert_eq!(asks_since(first, other), None, "{other:#x}");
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
        assert!(!d.tells_owed_join(), "it answers the first");
        assert_eq!(d.join_due_ms(), u64::MAX);
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, next(0), 1_011),
            JoinOutcome::Admitted
        );
        assert!(d.tells_owed_join());
        assert!(!d.tells_owed_join(), "once");
        assert_eq!(d.join_due_ms(), 0);
        assert!(d.take_owed_join());
        assert_eq!(d.join_due_ms(), u64::MAX, "taken");

        // It opens again where it was: heard once, then its numbers anew.
        let heard = d.admit_member_head(SRC_B, frame_head(true, 0), 1_012);
        assert_eq!(heard.judged.verdict(), Some(RxAdmit::Accept));
        d.ingest_join(ZID_B, SRC_B, next(0), 1_012);
        assert!(d.tells_owed_join(), "a message takes it ahead");
        assert!(!d.take_owed_join(), "not yet");
        assert_eq!(d.join_due_ms(), 1_011 + JOIN_AGAIN_MS, "met again");
        d.note_joined(1_014, false);
        assert_eq!(d.join_due_ms(), 1_014 + 2 * JOIN_AGAIN_MS, "one met since");
        d.note_joined(1_024, true);
        assert!(!d.owes_join(), "to every one met");

        let again = d.ingest_join(ZID_B, SRC_B, next(0), 3_000);
        assert_eq!(again, JoinOutcome::Refreshed);
        assert!(!d.owes_join(), "said again");
        let heard = d
            .admit_member_head(SRC_B, frame_head(true, 0), 3_000)
            .judged;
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
                let _ = d
                    .admit_member_head(SRC_A, frame_head(true, 0), now_ms)
                    .judged;
            };
            opens(&mut d, now_ms);
            assert_eq!(d.join_due_ms(), 0, "CONTROL: never met before");
            d.note_joined(now_ms, true);
            opens(&mut d, now_ms);
            let mut apart = std::vec::Vec::new();
            for _ in 0..7 {
                assert!(d.tells_owed_join(), "a put takes each ahead");
                let due_ms = d.join_due_ms();
                apart.push(due_ms - now_ms);
                now_ms = due_ms;
                d.note_joined(now_ms, true);
                opens(&mut d, now_ms);
            }
            assert_eq!(apart, [5, 10, 20, 40, 80, 100, 100], "{renamed}");
            assert!(d.tells_owed_join(), "a put takes it ahead");

            d.ingest_join(ZID_B, SRC_B, sn0(), now_ms + 1);
            assert_eq!(d.join_due_ms(), 0, "one never met");
            assert!(d.tells_owed_join());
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
                let _ = self
                    .d
                    .admit_member_head(said.src, frame_head(true, said.next), now_ms)
                    .judged;
                return None;
            }
            let states = JoinBaseline {
                next_sn_reliable: said.next,
                next_sn_best_effort: said.next,
                lease_ms: 10_000,
                ..sn0()
            };
            self.d.ingest_join(said.zid, said.src, states, now_ms);
            self.waits |= self.d.tells_owed_join();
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
            assert!(closes(d, src, 0));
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
            let _ = d.admit_member_head(SRC_A, frame_head(true, 0), now_ms);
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
            assert!(closes(&mut d, src, now_ms));
        }
        let most = u64::from(JOIN_SOON_MOST);
        let refilled = LASTS_MS / u64::from(JOIN_SOON_BACK_MS);
        assert!(
            (most + refilled - most / 2..=most + refilled + LASTS_MS / JOIN_APART_MS)
                .contains(&joins),
            "{joins} JOINs"
        );
    }

    /// A JOIN that comes behind the frames it was sent ahead of, however many, asks nothing of its
    /// member, owes it no JOIN and moves none of its numbers back: the frame after them is the next.
    /// Turned red by the numbers of such a JOIN seeded back (`PeerSlot::reseed`).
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
                d.take_owed_join()
            };
            assert!(join(&mut d, 0, 0), "CONTROL: it is met");
            d.note_joined(0, true);
            let mut sent = 0;
            for beat in 1..8 {
                for _ in 0..behind + 3 {
                    for reliable in [true, false] {
                        let head = frame_head(reliable, sent);
                        let judged = d
                            .admit_member_head(SRC_A, head, beat * 1_000)
                            .judged
                            .verdict();
                        assert_eq!(judged, Some(RxAdmit::Accept), "{sent}, {behind} behind");
                    }
                    sent += 1;
                }
                let met = join(&mut d, sent - behind, beat * 1_000);
                assert!(!met, "{sent}, {behind} behind");
            }
        }
    }

    /// A frame from an address that never JOINed is dropped (zenoh-pico
    /// "Dropping _Z_FRAME from unknown peer").
    #[test]
    fn frame_from_unknown_peer_is_dropped() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0).judged,
            HeadIngest::UnknownPeer
        );
    }

    /// A frame while the session is not Running is not admitted (mirror
    /// of the JOIN guard).
    #[test]
    fn frame_refused_when_session_not_running() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0).judged,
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
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 42), 20)
                .judged
                .verdict(),
            Some(RxAdmit::Stale),
            "duplicate SN must be stale"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 43), 30)
                .judged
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
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        );
        // The best-effort channel still expects 100 — the reliable advance
        // did not touch it.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(false, 10), 2)
                .judged
                .verdict(),
            Some(RxAdmit::Stale)
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(false, 100), 3)
                .judged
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
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        );
        assert_eq!(d.sweep_with(5_000, |_| {}, |_| {}), 0);
        // The replay of SN 0: payload dropped, lease refreshed. The receipt before it alone would
        // have lost the member by `held`.
        let (replayed, held, lost) = (4_900, 5_200, 10_000);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), replayed)
                .judged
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
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        ); // deadline now 9_000
        assert_eq!(d.sweep(6_000), 0);
        assert!(stands(&d, &ZID_A));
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
            d.admit_member_head(SRC_A, frame_head(true, 0), 1)
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        );
        // Distance 64 > half(63): dropped.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 64), 2)
                .judged
                .verdict(),
            Some(RxAdmit::Stale)
        );
        // Distance 63 = half: admitted (gap-tolerant within the window), 62 numbers missing, a
        // jump of the reliable channel.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 63), 3)
                .judged
                .verdict(),
            Some(RxAdmit::Gap { missing: 62 })
        );
        // Wrap across the ring seam: 63 -> 1 is distance 66.
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 1), 4)
                .judged
                .verdict(),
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
            .judged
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
            let judged = d.admit_member_head(SRC_A, frame_head(true, sent), 3).judged;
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
            JoinMet::of(JoinOutcome::Refreshed)
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 1), 4_001)
                .judged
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
                    JoinMet::of(JoinOutcome::Refused(JoinRefuse::EndedTransport))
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

        /// A JOIN behind the Close a session begins with ends what stood at its address, told gone once as by
        /// its own Close: another node's member, and a member the JOIN's terms can no longer be read by, whose
        /// terms are counted and admit none. The group runs on under each `known-peer-mismatch`. The CONTROL is
        /// the member of the JOIN's own node, which goes on. Another node at the address is answered as one met
        /// again is, as where no Close came; the JOIN's own node on other terms is another life of it, where
        /// the rule reads the terms; and a row whose member fell is given up to another node alone. Turned red by
        /// a JOIN met as one behind no Close is, by a member of its node let go of for the Close, by one of its
        /// node kept on terms it does not state, or by a JOIN met as if nothing had stood there
        /// (`MulticastDispatcher::meet_join_begun`).
        #[cfg(all(
            feature = "storage-profile",
            feature = "codec-join",
            feature = "codec-frame",
            feature = "codec-close"
        ))]
        #[test]
        fn a_join_behind_the_first_close_ends_what_stood_there_and_no_session() {
            use crate::policy::KnownPeerMismatch;
            const CLOSED: Option<MulticastPeerLostReason> = Some(MulticastPeerLostReason::Closed);
            let unshared = JoinOutcome::Refused(JoinRefuse::Unshared);
            let states = |zid| heard(zid, SRC_A, sn0(), ZENOH_JOIN_RULE_BUILT, 1);
            let refused = |zid, lets_go| HeardJoin {
                terms: JoinTerms::Refused { lets_go },
                ..states(zid)
            };
            let cases = [
                (
                    "another node",
                    states(ZID_B),
                    CLOSED,
                    JoinOutcome::Admitted,
                    1,
                    0,
                ),
                (
                    "another's terms",
                    refused(ZID_B, false),
                    CLOSED,
                    unshared,
                    0,
                    1,
                ),
                ("its terms", refused(ZID_A, true), CLOSED, unshared, 0, 1),
                (
                    "CONTROL: its own",
                    states(ZID_A),
                    None,
                    JoinOutcome::Refreshed,
                    1,
                    0,
                ),
            ];
            let mut read = 0;
            for mismatch in [
                KnownPeerMismatch::EndTransport,
                KnownPeerMismatch::ForgetPeer,
            ] {
                for (case, join, left, outcome, stand, incompatible) in cases {
                    let Some(mut d) = member_under(mismatch) else {
                        continue;
                    };
                    read += 1;
                    let mut evicted = 0;
                    let met = d.meet_join_begun(join, |_, _| evicted += 1, || true);
                    assert_eq!(met.left.map(|lost| lost.reason), left, "{case}");
                    assert_eq!(met.outcome, outcome, "{case}");
                    assert_eq!(evicted, usize::from(left.is_some()), "{case}");
                    assert_eq!(d.active_peers(), stand, "{case}");
                    assert_eq!(d.incompatible_joins(), incompatible, "{case}");
                    assert!(d.is_running(), "{case}");
                }
            }
            assert!(read >= cases.len(), "the build's domain holds a value");
            let on_other_terms = JoinBaseline {
                lease_ms: 4_999,
                ..sn0()
            };
            for mismatch in [
                KnownPeerMismatch::EndTransport,
                KnownPeerMismatch::ForgetPeer,
            ] {
                if let Some(mut d) = member_under(mismatch).filter(|_| ZENOH_JOIN_RULE_BUILT) {
                    let join = heard(ZID_A, SRC_A, on_other_terms, true, 1);
                    let met = d.meet_join_begun(join, |_, _| {}, || true);
                    assert_eq!(
                        met.left.map(|lost| lost.reason),
                        CLOSED,
                        "its own, {mismatch:?}"
                    );
                    assert_eq!(met.outcome, JoinOutcome::Admitted, "{mismatch:?}");
                    assert!(d.is_running());
                }
            }
            for (zid, known) in [(ZID_B, false), (ZID_A, true)] {
                let mut d = running_dispatcher::<4>(5_000);
                let first = heard(ZID_A, SRC_A, sn0(), false, 0);
                assert_eq!(d.meet_join(first, |_, _| {}).outcome, JoinOutcome::Admitted);
                assert_eq!(d.sweep(60_000), 1, "CONTROL: its lease ran out");
                assert!(d.ear_at(SRC_A).is_some(), "CONTROL: its row is known");
                let join = HeardJoin {
                    now_ms: 60_001,
                    ..refused(zid, true)
                };
                let met = d.meet_join_begun(join, |_, _| panic!("none stands"), || true);
                assert_eq!((met.left, met.outcome), (None, unshared));
                assert_eq!(d.ear_at(SRC_A).is_some(), known, "a fallen row, {zid:?}");
            }
            let answers_at = |begun: bool| {
                let mut d = running_dispatcher::<4>(5_000);
                let first = heard(ZID_A, SRC_A, sn0(), false, 0);
                assert_eq!(d.meet_join(first, |_, _| {}).outcome, JoinOutcome::Admitted);
                assert!(
                    d.take_owed_join(),
                    "CONTROL: one never met is answered at once"
                );
                let join = heard(ZID_B, SRC_A, sn0(), false, 1);
                let met = if begun {
                    d.meet_join_begun(join, |_, _| {}, || true)
                } else {
                    d.meet_join(join, |_, _| {})
                };
                assert_eq!(met.outcome, JoinOutcome::Admitted);
                d.join_due_ms()
            };
            assert_eq!([true, false].map(answers_at), [JOIN_AGAIN_MS; 2]);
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
        let accepted = d.admit_member_head(SRC_A, frame_head(true, 10), 1).judged;
        assert_eq!(
            accepted.verdict(),
            Some(RxAdmit::Accept),
            "CONTROL: no jump"
        );
        let jumped = d.admit_member_head(SRC_A, frame_head(true, 14), 2).judged;
        assert_eq!(jumped.verdict(), Some(RxAdmit::Gap { missing: 3 }));
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 15), 3)
                .judged
                .verdict(),
            Some(RxAdmit::Accept),
            "the jumping frame is the new baseline"
        );
        let best_effort = d.admit_member_head(SRC_A, frame_head(false, 105), 4).judged;
        assert_eq!(
            best_effort.verdict(),
            Some(RxAdmit::Gap { missing: 5 }),
            "a best-effort jump is admitted"
        );
        let peer_idx = d.peer_index_by_src(SRC_A).expect("admitted");
        let fragment = d.admit_member_head(SRC_A, frame_head(true, 18), 5).judged;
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
                .judged
                .verdict(),
            Some(RxAdmit::Accept),
            "the best-effort jump is that channel's new baseline"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 19), 7)
                .judged
                .verdict(),
            Some(RxAdmit::Accept),
            "the jumping fragment is the new baseline"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 19), 8)
                .judged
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
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0).judged,
            HeadIngest::UnknownPeer
        );
    }

    /// A fragment while the session is not Running is not admitted.
    #[test]
    fn fragment_refused_when_session_not_running() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 0).judged,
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
        let admitted = d.admit_member_head(SRC_A, frame_head(true, 42), 10).judged;
        assert!(
            matches!(admitted, HeadIngest::Judged { sn_mask, verdict: RxAdmit::Accept, .. }
                if sn_mask == sn::mask_from_res(0x02)),
            "first fragment at the advertised next_sn is admitted with the peer ring mask"
        );
        assert!(
            matches!(
                d.admit_member_head(SRC_A, frame_head(true, 42), 20).judged,
                HeadIngest::Judged {
                    verdict: RxAdmit::Stale,
                    ..
                }
            ),
            "duplicate fragment SN must be stale"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 43), 30)
                .judged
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
                .judged
                .verdict(),
            Some(RxAdmit::Accept)
        );
        assert!(
            matches!(
                d.admit_member_head(SRC_A, frame_head(true, 0), 20).judged,
                HeadIngest::Judged { sn_mask, verdict: RxAdmit::Accept, .. } if sn_mask == sn::mask_from_res(0x00)
            ),
            "the fragment past the seam of the JOIN's ring, under that ring"
        );
        assert_eq!(
            d.admit_member_head(SRC_A, frame_head(true, 0), 30)
                .judged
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
                .judged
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
            d.admit_member_head(SRC_A, frame_head(true, 0), 100).judged,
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
            d.admit_member_head(SRC_A, frame_head(true, 0), replayed)
                .judged,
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
            d.admit_member_head(SRC_A, frame_head(true, 10), 1).judged,
            HeadIngest::Judged {
                verdict: RxAdmit::Accept,
                ..
            }
        ));
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(false, 10), 2).judged,
            HeadIngest::Judged {
                verdict: RxAdmit::Stale,
                ..
            }
        ));
        assert!(matches!(
            d.admit_member_head(SRC_A, frame_head(false, 100), 3).judged,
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
    /// by the member's departure (`MulticastDispatcher::departs`).
    #[test]
    fn sweep_with_reports_evicted_slot_indices() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // slot 0
        assert_eq!(d.sweep(0), 0, "the admissions' walk");
        d.ingest_join(ZID_B, SRC_B, sn0(), 4_000); // slot 1
        let mut evicted = std::vec::Vec::new();
        let mut departed = std::vec::Vec::new();
        assert_eq!(
            d.sweep_with(
                6_000,
                |idx| evicted.push(idx),
                |gone| departed.extend(gone.lost)
            ),
            1
        );
        assert_eq!(evicted, [0], "only the lapsed peer's slot is reported");
        assert_eq!(d.peer_index_by_src(SRC_B), Some(1));
        assert_eq!(d.peer_index_by_src(SRC_A), None, "evicted slot is freed");
        // The departure names A, not B, and calls it an INFERENCE. Asserted at
        // this layer and not only at the drive loops because this is where the
        // read-before-the-row-is-let-go ordering lives: reading after would report an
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
    /// while the slot is still its own, and is told once under the reason given; an address known to
    /// hold no peer any more tells none.
    #[test]
    fn a_member_dropped_by_its_address_hands_its_row_over_once() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // slot 0
        d.ingest_join(ZID_B, SRC_B, sn0(), 0); // slot 1
        let mut evicted = std::vec::Vec::new();
        let mut drops = || {
            let reason = MulticastPeerLostReason::CapabilitiesChanged;
            let gone = d.drop_by_src(SRC_B, reason, 0, |idx, _| evicted.push(idx));
            let told = gone.and_then(|gone| gone.lost);
            told.map(|lost| (lost.peer, lost.reason))
        };
        assert_eq!(
            drops(),
            Some((ZID_B, MulticastPeerLostReason::CapabilitiesChanged))
        );
        assert_eq!(drops(), None, "it stands there no more");
        assert_eq!(evicted, [1], "B's slot alone, and once");
        assert_eq!(d.peer_index_by_src(SRC_B), None);
        assert_eq!(d.peer_index_by_src(SRC_A), Some(0));
    }

    /// A Close tells the departure of the member at its address as one that was said, once; one from
    /// an address no node is known at is no departure. Turned red by a departure made up for a Close
    /// that names nobody (`MulticastDispatcher::drop_by_src`).
    #[test]
    fn a_close_tells_only_a_departure_of_a_member_it_names() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        let lost = d.close_by_src(SRC_A, 1).and_then(|gone| gone.lost);
        assert_eq!(
            lost.map(|lost| (lost.peer, lost.reason)),
            Some((ZID_A, MulticastPeerLostReason::Closed))
        );
        assert_eq!(d.close_by_src(SRC_A, 1), None, "nobody is known there");
        assert_eq!(d.close_by_src(SRC_B, 1), None, "nor there");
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

        departed.extend(d.close_by_src(SRC_A, 0).and_then(|gone| gone.lost));
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_index_by_src(SRC_A), None);
        d.ingest_join(ZID_C, SRC_C, sn0(), 1_000);
        assert_eq!(
            d.peer_index_by_src(SRC_C),
            Some(0),
            "the row a Close freed is the next member's"
        );

        let reason = MulticastPeerLostReason::CapabilitiesChanged;
        let gone = d.drop_by_src(SRC_B, reason, 1_000, |_, _| {});
        departed.extend(gone.and_then(|gone| gone.lost));
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_index_by_src(SRC_B), None);

        // C was heard at 1_000 under a lease of 5_000.
        assert_eq!(
            d.sweep_with(10_000, |_| {}, |gone| departed.extend(gone.lost)),
            1
        );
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
                    d.admit_member_head(SRC_A, frame, 0).judged,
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
                d.admit_member_head(SRC_A, frame_head(true, 7), 2)
                    .judged
                    .verdict(),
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
            closes(&mut d, SRC_A, 0);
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
        assert!(closes(&mut d, SRC_A, 0), "peer A must evict");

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
        assert!(closes(&mut d, SRC_A, 0), "peer A must evict");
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
        let mut lost = d
            .close_by_src(SRC_A, 0)
            .and_then(|gone| gone.lost)
            .map(|lost| lost.sender);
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
        lost = plain
            .close_by_src(SRC_A, 0)
            .and_then(|gone| gone.lost)
            .map(|lost| lost.sender);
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
