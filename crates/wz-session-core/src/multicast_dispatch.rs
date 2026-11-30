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
//! cannot see a stale lease). R311ks — the window is PER PEER: each peer
//! is held for the lease ITS OWN JOIN advertised (zenoh-pico stores
//! `entry->_lease = msg->_lease`, multicast/rx.c:393/456, and logs the
//! eviction against it, lease.c:124), capped by the local
//! [`MulticastConfig::lease_ms`] bound — the deadline-model equivalent of
//! pico's received-flag sweep, whose group-min cadence bounds every
//! peer's hold regardless of what it advertised (without the cap one
//! absurd advertisement would pin a bounded pool slot forever). Mirrors
//! the reassembly Router's deadline split: value = wire advertisement +
//! local cap, transition = statechart, clock = runtime.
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

// The observer event surface is alloc-gated (FramePayload carries Vec),
// so the full ingest pipeline gates on alloc too; the chain-key + eviction
// helpers below need only the dispatcher and stay reassembly-only (the
// no-alloc MCU composition keeps them).
#[cfg(all(feature = "reassembly", feature = "alloc"))]
use crate::driver_loop::{reassembled_chain_outcome, DriverLoopOutcome};
// The event surface and the drop reason of the owned ingest; the in-place ingest of a build
// with no allocator, or of one that lends a group's records, tells them through the one
// fragment stage (`driver_loop::rejoin_fragment`).
#[cfg(all(feature = "reassembly", feature = "alloc", feature = "storage-profile"))]
use crate::driver_loop::{IterationEvent, ReassemblyDropReason};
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
use crate::multicast_peer_lost::{MulticastPeerId, MulticastPeerLost, MulticastPeerLostReason};
#[cfg(feature = "alloc")]
pub use crate::multicast_peer_rows::GrowingTable;
pub use crate::multicast_peer_rows::{FixedTable, TableGrowth};
use crate::multicast_peer_rows::{PeerRows, RowIndex};
#[cfg(all(feature = "reassembly", feature = "storage-profile"))]
use crate::reassembly_dispatch::Fragment as ReassemblyFragment;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::ReassemblyDispatcher;
use crate::runtime_cell::WordCell;
use crate::session_fsm_multicast::{
    SessionFsmMulticastActions, SessionFsmMulticastEvent, SessionFsmMulticastMachine,
    SessionFsmMulticastPolicy, SessionFsmMulticastState,
};
use crate::sn;
use core::mem::MaybeUninit;
use core::net::SocketAddr;
use core::ptr::addr_of_mut;
use sce_rust_runtime::helpers::session_id::SessionId;

/// The ids the multicast machines are built under (SCE ADR 0045: the host gives a machine its
/// id, and the generated constructor refuses a text that is not an XML Nmtoken). Constants, so
/// that refusal is never met.
const MULTICAST_PEER_SESSION_ID: SessionId = sce_rust_runtime::session_id!("wz-multicast-peer");
const MULTICAST_SESSION_ID: SessionId = sce_rust_runtime::session_id!("wz-session-multicast");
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
use crate::namespace::NamespaceIngress;

use crate::session_zid::SessionZid;
// A member's arrival and departure held for the session's watchers of its faces, in its row.
#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
use crate::face::FaceEventKind;
#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
use crate::face_plane::{Announced, PlaceReports, Untold, UntoldChange};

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
    /// The local MAXIMUM hold window in milliseconds (R311ks). A peer is
    /// held for the lease its own JOIN advertised
    /// ([`JoinBaseline::lease_ms`], §3.1 "evict PeerTable entries with
    /// last_seen > lease"), but never longer than this bound:
    /// [`MulticastDispatcher::sweep`] evicts a peer whose
    /// `last_seen + min(advertised, lease_ms)` has elapsed. The cap is
    /// the deadline-model equivalent of zenoh-pico's group-min sweep
    /// cadence (lease.c `_z_get_minimum_lease(peers, local_lease)`) —
    /// it keeps the bounded peer pool drainable when a peer advertises
    /// an absurd lease. The §3.1 sweep CADENCE is `lease/3` — a
    /// host-loop concern (how often `sweep` is called), not a Router field.
    pub lease_ms: u64,
    /// `transport/multicast/max_sessions`: how many members the group's table may hold at once,
    /// or `None` when the host states no cap, as zenoh-pico states none. zenoh ignores the Join of
    /// a new member while its table holds this many
    /// (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`).
    /// See [`MulticastDispatcher::member_cap`] for what a table makes of it, which depends on
    /// whether the table grows ([`TableGrowth`]).
    pub max_sessions: Option<usize>,
    /// Whether the dispatcher keeps each member's declarations apart from the moment it is built,
    /// as `MulticastDispatcher::scope_member_declarations` does for one already built: a host
    /// whose dispatcher is built where its task keeps it (`new_in_place`) states it here, before
    /// the dispatcher exists. A build without `alloc` and `codec-declare` has no member
    /// declarations to keep apart, and nothing reads it there.
    pub scope_members: bool,
}

impl MulticastConfig {
    /// Construct an explicit config. See the field docs for the no-`Default`
    /// rationale. No cap is stated, so a table holds as many members as it has fixed rows, and
    /// the members' declarations are not kept apart.
    pub const fn new(lease_ms: u64) -> Self {
        Self {
            lease_ms,
            max_sessions: None,
            scope_members: false,
        }
    }

    /// This config with `max_sessions` as its cap on the group's members ([`Self::max_sessions`]).
    pub const fn with_max_sessions(self, max_sessions: Option<usize>) -> Self {
        Self {
            max_sessions,
            ..self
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
    /// `min(this, MulticastConfig::lease_ms)` after each inbound
    /// message (R311ks; zenoh-pico `entry->_lease = msg->_lease`,
    /// multicast/rx.c:393/456).
    pub lease_ms: u64,
    /// The announcer's node role, from the JOIN's whatami wire field. `None` if
    /// the wire code is unrecognized. Stored per slot, where the member view
    /// ([`MulticastDispatcher::members`]) reports it and the Designated-Router
    /// election (`router_member_zids`, §5.21 I3b) filters on it.
    ///
    /// R2859 — UNGATED. It used to exist only under `multicast-declarations`,
    /// because the election was the first thing to read it. Upstream's peer
    /// record carries the role in every build
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `whatami: p.whatami,`),
    /// and the admin `sessions[]` row it feeds is owed wherever a group is.
    pub whatami: Option<WhatAmI>,
}

/// R2859 — one live member of the group, as [`MulticastDispatcher::members`]
/// reports it: the three facts upstream's multicast `TransportPeer` gives a
/// node's adminspace (`io/zenoh-transport/src/multicast/transport.rs` @
/// `pub(super) fn get_peers(&self) -> Vec<TransportPeer> {`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MulticastMember {
    /// The zid the member's JOIN announced.
    pub peer: MulticastPeerId,
    /// The role its latest JOIN announced, `None` for a wire code this node
    /// does not recognize.
    pub whatami: Option<WhatAmI>,
    /// The address its datagrams come from, which is how the table keys it.
    /// Upstream records the same address as the member's locator and reports
    /// it as the `dst` of the member's one link.
    pub locator: SocketAddr,
}

/// Outcome of one [`MulticastDispatcher::ingest_frame_by_src`] admission
/// (§3.1 `Frame -> per-peer RxDispatch`, the §2.3 SN gate applied
/// per-peer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameIngest {
    /// The frame SN strictly follows the peer's last-seen SN on its
    /// channel; the baseline advanced and the peer's lease refreshed.
    /// The caller delivers the frame payload to the application layer.
    Admitted,
    /// The frame SN is stale / duplicated / outside the half-window
    /// (zenoh-pico "message dropped because it is out of order"). The
    /// payload must be dropped. The peer's lease WAS refreshed — pico
    /// marks `_received = true` before its SN gate, so even an
    /// out-of-order frame proves the peer is alive (liveness is
    /// independent of data validity).
    OutOfOrder,
    /// No live peer is keyed at the source address (zenoh-pico "Dropping
    /// _Z_FRAME from unknown peer" — a peer must JOIN before its data is
    /// admitted).
    UnknownPeer,
    /// The session FSM is not in `Running` (mirror of
    /// [`JoinOutcome::SessionNotRunning`]).
    SessionNotRunning,
}

/// Outcome of one [`MulticastDispatcher::ingest_fragment_by_src`] admission
/// (§3.1 `Fragment -> per-peer RxDispatch`; zenoh-pico
/// `_z_multicast_handle_fragment_inner`'s channel SN gate). The fragment
/// SN rides the SAME per-channel ring the data frames mint from — pico
/// gates fragments with the identical `_z_sn_precedes` check and advances
/// the identical `_sn_rx_sns` tracker — so this is the fragment twin of
/// [`FrameIngest`], extended with what the reassembly Router needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FragmentIngest {
    /// The fragment SN passed the peer's per-channel half-window gate; the
    /// baseline advanced and the lease refreshed. `peer_idx` is the peer's
    /// pool-slot index — the multicast reassembly chain key
    /// ([`multicast_chain_key`]; unique among live peers, and eviction
    /// aborts the slot's chains before the index can be recycled).
    /// `sn_mask` is the peer's JOIN-advertised SN ring mask, which the
    /// reassembly continuation gate compares at.
    Admitted {
        peer_idx: usize,
        sn_mask: crate::sn::Sn,
    },
    /// The fragment SN is stale / duplicated / outside the half-window.
    /// The fragment must be dropped AND the channel's in-progress
    /// reassembly chain aborted (pico clears the channel dbuf + state on
    /// an out-of-order fragment, multicast/rx.c). The lease WAS refreshed
    /// (liveness before validity, as [`FrameIngest::OutOfOrder`]).
    OutOfOrder { peer_idx: usize },
    /// No live peer is keyed at the source address (pico "Dropping
    /// Z_FRAGMENT from unknown peer").
    UnknownPeer,
    /// The session FSM is not in `Running`.
    SessionNotRunning,
}

/// Outcome of one [`MulticastDispatcher::ingest_join`] call.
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
    /// The Join was refused before slot allocation.
    Refused(JoinRefuse),
    /// The session FSM is not in `Running`, so no peer may be admitted (the
    /// host must `create` + `notify_link_ready` first).
    SessionNotRunning,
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
/// admitted peer from its JOIN in [`MulticastDispatcher::ingest_join_qos`],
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

/// One peer-table slot: the engine-free per-peer FSM plus the Router-owned
/// membership state (peer ZID + last_seen). `zid` is `Some` while the slot
/// holds a live peer (FSM != Free) and `None` when the slot is free.
struct PeerSlot<W: WordCell> {
    engine: MulticastPeerMachine<PeerBinding>,
    /// Open-debt item 913 — the declarations this member handed the session's observer, while
    /// the dispatcher keeps members apart ([`MulticastDispatcher::scope_member_declarations`]).
    /// `None` for a free slot and on a dispatcher that does not.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    member: core::cell::RefCell<Option<crate::multicast_member_scope::MemberDeclarations>>,
    /// The peer's transport SOURCE ADDRESS — the slot's primary key. `Some`
    /// while allocated, `None` when Free. Multicast Frame / KeepAlive /
    /// Close carry no zid on the wire, so the peer is FOUND by its datagram
    /// source address (the zenoh-pico multicast model:
    /// `_z_find_peer_entry(addr)`, peer keyed by `_remote_addr`).
    src: Option<SocketAddr>,
    /// The member's receive row, the one a link keeps for its one peer
    /// (`crate::peer_rx::PeerRx`): its zid and role from its JOIN, its inbound gates on the ring
    /// its JOIN states (zenoh-pico `entry->_sn_res = _z_sn_max(msg->_seq_num_res)`), seeded one
    /// before the JOIN-advertised `next_sn` (§3.2 `init_rx_seq`) and moved by each admitted
    /// frame, the patch level its chains are read under, and when it was last heard against the
    /// lease its JOIN advertised (zenoh-pico `entry->_lease = msg->_lease`,
    /// multicast/rx.c:393/456). Holds a peer iff `src.is_some()`.
    rx: crate::peer_rx::PeerRx<W>,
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
    /// In a cell, as the member's declarations are, so the walk of a lent frame reads it through
    /// the table it holds shared while it hands records out.
    #[cfg(feature = "routing-namespace")]
    namespace_ingress: core::cell::RefCell<Option<NamespaceIngress>>,
    /// §5.21 router-multicast-faces (I3a) — this peer's `id -> literal` keyexpr
    /// alias table, populated from the `DeclKexpr` declarations it sends over
    /// the group and read to resolve its aliased `Push`es to literal BEFORE the
    /// observer fan ([`MulticastDispatcher::apply_declared_aliases`]). PER-PEER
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
    /// group ([`MulticastDispatcher::apply_declared_subscriptions`]) and unioned by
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
    /// The member's place in the order of the dispatcher's admissions, which its members are read
    /// in ([`MulticastDispatcher::members_in_arrival`]); a gone member's row keeps it.
    admitted: u32,
    /// Whether the row is kept for a member that went while a change of it is untold to the
    /// watchers of the session's faces: no member is admitted to it until the change is told, so
    /// the watchers lose none of a member's changes.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    gone: core::cell::Cell<bool>,
    /// The member's arrival and departure the watchers are not told yet ([`MemberWatch`]), taken
    /// out through a shared borrow of the table ([`MulticastDispatcher::take_untold`]).
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    untold: core::cell::Cell<Untold<MulticastMember>>,
}

impl<W: WordCell> PeerSlot<W> {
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
                #[cfg(all(feature = "alloc", feature = "codec-declare"))]
                    member: _,
                src: _,
                rx: _,
                #[cfg(feature = "routing-namespace")]
                    namespace_ingress: _,
                #[cfg(feature = "multicast-declarations")]
                    keyexpr_table: _,
                #[cfg(feature = "multicast-declarations")]
                    remote_subs: _,
                admitted: _,
                #[cfg(all(
                    feature = "face-departures",
                    feature = "alloc",
                    target_has_atomic = "ptr"
                ))]
                    gone: _,
                #[cfg(all(
                    feature = "face-departures",
                    feature = "alloc",
                    target_has_atomic = "ptr"
                ))]
                    untold: _,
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
            #[cfg(all(feature = "alloc", feature = "codec-declare"))]
            addr_of_mut!((*at).member).write(core::cell::RefCell::new(None));
            addr_of_mut!((*at).src).write(None);
            addr_of_mut!((*at).rx).write(crate::peer_rx::PeerRx::new(0));
            #[cfg(feature = "routing-namespace")]
            addr_of_mut!((*at).namespace_ingress).write(core::cell::RefCell::new(None));
            #[cfg(feature = "multicast-declarations")]
            addr_of_mut!((*at).keyexpr_table)
                .write(core::cell::RefCell::new(hashbrown::HashMap::new()));
            #[cfg(feature = "multicast-declarations")]
            addr_of_mut!((*at).remote_subs)
                .write(core::cell::RefCell::new(hashbrown::HashMap::new()));
            addr_of_mut!((*at).admitted).write(0);
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
            addr_of_mut!((*at).gone).write(core::cell::Cell::new(false));
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
            addr_of_mut!((*at).untold).write(core::cell::Cell::new(Untold::new()));
            &mut *at
        };
        // W3C SCXML 3.3: enter the initial `Free` leaf.
        peer.engine
            .initialize()
            .unwrap_or_else(|never| match never {});
        peer
    }

    /// Make this slot a free one again, in its own cell: what the link going down does to every
    /// peer. The slot was a value built whole and assigned over the old one; here the old one is
    /// dropped and the free one written where it stands, so no second slot (nor, for the whole
    /// table, an array of them) is held by the function that does it.
    fn reset_in_place(&mut self) {
        let cell = (self as *mut Self).cast::<MaybeUninit<Self>>();
        // SAFETY: `self` is a whole slot, so dropping it is sound, and the cell it stands in is
        // then storage that holds no value, which `init_in` fills with a whole one before it
        // returns. Nothing between the drop and the write can unwind: `init_in` builds from
        // constants and the empty collections, none of which can fail.
        unsafe {
            core::ptr::drop_in_place(self);
            Self::init_in(&mut *cell);
        }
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
        // R311y227 — a qos peer's JOIN `ext_qos` carries a DISTINCT next-SN pair
        // per priority, so seed each conduit from its OWN origin (NOT the
        // single-origin unicast seed — that would stale-drop a high-priority
        // stream whose SN sits far from the DEFAULT's). A non-qos peer (or a
        // non-`transport-qos` build, where `qos_next_sns` is always `None`) seeds
        // only the DEFAULT conduit from the base 2-channel `next_sn` — identical
        // to the pre-R311y227 2-SN seed.
        #[cfg(feature = "transport-qos")]
        if let Some(pairs) = qos_next_sns {
            self.rx.gates().seed_join_per_priority(mask, &pairs);
            self.rx.hold_to(baseline.lease_ms);
            return;
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = qos_next_sns;
        self.rx.gates().seed_join(
            mask,
            sn::from_wire(baseline.next_sn_reliable),
            sn::from_wire(baseline.next_sn_best_effort),
        );
        self.rx.hold_to(baseline.lease_ms);
    }

    /// Whether no member holds the row and none that went keeps it ([`Self::stands`]).
    fn is_free(&self) -> bool {
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        if self.gone.get() {
            return false;
        }
        self.src.is_none()
    }

    /// Whether a member holds the row: it was admitted and has not gone.
    fn stands(&self) -> bool {
        self.src.is_some()
    }

    /// Whether the row is kept for a member that went while a change of it is untold.
    fn held_gone(&self) -> bool {
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        if self.gone.get() {
            return true;
        }
        false
    }

    /// The member that holds the row, as the table reports it; `None` for a row no member holds.
    fn as_member(&self) -> Option<MulticastMember> {
        Some(MulticastMember {
            peer: MulticastPeerId::from_wire(self.rx.zid()?),
            whatami: self.rx.whatami(),
            locator: self.src?,
        })
    }

    /// Does this slot hold the given source address (the primary key)?
    fn matches_src(&self, src: SocketAddr) -> bool {
        self.src == Some(src)
    }

    /// Does this slot hold the given peer ZID (the protocol-identity index,
    /// used by [`MulticastDispatcher::peer_state`])?
    fn matches_zid(&self, zid: &[u8]) -> bool {
        self.rx.zid().is_some_and(|held| held.as_slice() == zid)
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
    fn admit(
        &mut self,
        src: SocketAddr,
        zid: SessionZid,
        baseline: JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        now_ms: u64,
    ) {
        self.src = Some(src);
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

    /// R311y784 — this slot's occupant as a departure record, what
    /// `emit_peer_lost` hands up.
    ///
    /// Read by [`Self::evict`] before it clears `zid`. A free slot (or one
    /// somehow holding no zid) reports an EMPTY peer id rather than panicking:
    /// every eviction is reached only through a liveness check, so an empty id
    /// here would mean the peer table's own `src.is_some() iff zid.is_some()`
    /// invariant had broken, and a departure event carrying an empty zid is a
    /// legible symptom where a panic in a sweep is not.
    fn departure(&self, reason: MulticastPeerLostReason) -> MulticastPeerLost {
        let peer = match self.rx.zid() {
            Some(zid) => MulticastPeerId::from_wire(zid),
            None => MulticastPeerId::from_wire(&[]),
        };
        MulticastPeerLost { peer, reason }
    }

    /// Drive `peer.lost` (-> Expired) then `peer.recycle` (-> Free) and clear
    /// the Router-side membership state for reuse. The caller has already
    /// established the peer should leave, and why (`reason`).
    ///
    /// The departure is read before anything is cleared, because once the zid is gone there is
    /// no peer left to name, and answered when `peer.lost` performed `emit_peer_lost`. The
    /// caller tells it: no observer is compiled into the slot's eviction, so every departure
    /// shares this one body.
    fn evict(&mut self, reason: MulticastPeerLostReason) -> Option<MulticastPeerLost> {
        let departure = self.departure(reason);
        self.engine.process_event(MulticastPeerEvent::PeerLost);
        let owed = self
            .take_duties()
            .has(PeerBinding::PEER_LOST)
            .then_some(departure);
        self.engine.process_event(MulticastPeerEvent::PeerRecycle);
        self.src = None;
        // The receive row goes back to holding no peer: its identity and role, its gates, its
        // lease and its negotiated patch level, so a recycled index can never read a new peer's
        // frames or fragment chains under a dead peer's gates or marker contract.
        self.rx.clear();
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
            self.keyexpr_table.get_mut().clear();
            // §5.21 router-multicast-faces (sub plane) — drop this peer's declared
            // subscriptions with the slot so a recycled index can never advertise a
            // dead peer's interest into the mesh, and the next `group_sub_keyexprs`
            // union no longer counts them (the derive-not-store withdraw path — the
            // forwarder union-refcount then withdraws a keyexpr no live peer holds).
            self.remote_subs.get_mut().clear();
        }
        owed
    }
}

#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
impl<W: WordCell> PeerSlot<W> {
    /// Hold the arrival of the member just admitted to the row untold, while anything watches.
    fn hold_arrival(&self, watch: Option<&MemberWatch>) {
        let Some(plane) = watch
            .map(MemberWatch::plane)
            .filter(|plane| plane.watches())
        else {
            return;
        };
        let mut untold = self.untold.get();
        plane.hold_came(&mut untold);
        self.untold.set(untold);
    }

    /// Hold the departure of `went`, the member that held the row, untold while anything watches
    /// or its arrival is untold still (a watcher told it came is told it went), and keep the row
    /// gone while it holds a change untold; a row that holds none is free.
    fn hold_departure(&self, watch: Option<&MemberWatch>, went: Option<MulticastMember>) {
        let mut untold = self.untold.get();
        let plane = watch
            .map(MemberWatch::plane)
            .filter(|plane| plane.watches() || !untold.is_empty());
        if let (Some(plane), Some(went)) = (plane, went) {
            plane.hold_went(&mut untold, went);
        }
        self.untold.set(untold);
        self.gone.set(!untold.is_empty());
    }

    /// What the row keeps across its reset when its member goes with the session's link: its
    /// admission and what is untold of it once its departure is held, or of the member that went
    /// before; `None` when the row holds nothing untold.
    fn departure_kept(
        &self,
        watch: Option<&MemberWatch>,
    ) -> Option<(u32, Untold<MulticastMember>)> {
        self.hold_departure(watch, self.as_member());
        if self.gone.get() {
            Some((self.admitted, self.untold.get()))
        } else {
            None
        }
    }

    /// Keep in the row, reset, what [`Self::departure_kept`] read of it before.
    fn keep_departure(&mut self, kept: Option<(u32, Untold<MulticastMember>)>) {
        if let Some((admitted, untold)) = kept {
            self.admitted = admitted;
            self.untold.set(untold);
            self.gone.set(true);
        }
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
    W: WordCell = core::cell::Cell<u64>,
> {
    session: SessionFsmMulticastMachine<SessionBinding>,
    peers: PeerRows<PeerSlot<W>, MAX_PEERS, Grow>,
    /// The row of each member by the address its datagrams come from, kept by a table that grows
    /// and an empty type in one that does not, which scans its few rows. Every datagram is
    /// attributed through [`Self::find_by_src`], so a grown table answers it without walking a
    /// thousand rows.
    by_src: Grow::Index<SocketAddr>,
    /// How many rows hold a member, kept as a member is admitted and as one leaves: a group's step
    /// asks it to know whether a sweep is due, and every Join asks it against the cap, so neither
    /// walks the rows.
    members: usize,
    config: MulticastConfig,
    /// Set by the session machine's `enter_running` duty and cleared by its
    /// `release_multicast_link`: whether peers, frames and fragments are
    /// admitted and leases swept.
    running: bool,
    /// How many JOINs found no free row in the peer table ([`JoinRefuse::PeerTableFull`]) since this
    /// dispatcher was built. A peer that is turned away announces itself again each join interval,
    /// so this counts beacons and not peers: it says the table is full, which nothing else does.
    join_refusals: u32,
    /// How many of [`Self::join_refusals`] the rows kept for untold departures made
    /// ([`MemberWatch`]): the members that stand alone were below the cap. A slow watcher of the
    /// faces holds those rows, so this says what it costs, which the total does not.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    join_refusals_held: u32,
    /// How many JOINs the node's rule refused for what they advertise
    /// ([`crate::multicast_join::judge_join`]) since this dispatcher was built: a member whose
    /// terms are not the node's is heard from no further, and this is what says so. Beacons, as
    /// [`Self::join_refusals`] counts them.
    incompatible_joins: u32,
    /// §5.21 routing-namespace — the per-session EGRESS prefix (the master
    /// namespace value). `None` until [`Self::set_namespace`] installs it at
    /// bring-up (mirrors the unicast `SessionLinkActions::set_namespace`
    /// config-at-bringup pattern). Read by the AP drive loop at its outbound
    /// chokepoint to namespace local-origin sends, and cloned to seed each
    /// peer's [`PeerSlot::namespace_ingress`] on its first inbound strip. The
    /// egress value + every per-peer ingress derive from THIS one value, so the
    /// egress/ingress prefix can never diverge.
    #[cfg(feature = "routing-namespace")]
    namespace: Option<OwnedNonWildKeyExpr>,
    /// The admission gate over every inbound batch, or `None` for a group that admits all. See
    /// [`Self::set_ingress_gate`].
    #[cfg(feature = "multicast-ingress-gate")]
    ingress_gate: Option<MulticastIngressGate>,
    /// Open-debt item 913 — the tags members are admitted under, while the dispatcher keeps
    /// their declarations apart ([`Self::scope_member_declarations`]); `None` while it does not.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    member_tags: Option<crate::multicast_member_scope::MemberTags>,
    /// The members that left holding declarations, kept whole until the host takes their
    /// undeclarations ([`Self::lend_member_retractions`]): each departure is one row moved here,
    /// and its undeclarations are read off it when they are handed.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    departed: alloc::vec::Vec<crate::multicast_member_scope::MemberDeclarations>,
    /// Whether a member was admitted, or restated its lease, since the host last asked
    /// ([`Self::take_lapse_rearm`]): the first lapse of a member (`Self::lapse_due_ms`) may have
    /// come earlier than the due the host holds. A receipt only moves a lapse later and sets
    /// nothing: the host finds it when its held due comes and the members are read again.
    lapse_rearmed: bool,
    /// The place the next member admitted takes in the order of the admissions
    /// ([`PeerSlot::admitted`]); kept across the sessions the table is renewed for
    /// ([`Self::renew`]), so a member that came later reads later than a gone one kept.
    admissions: u32,
    /// What the watchers of the session's faces are told of the members through, a member's
    /// changes held untold in its row; `None` for a host that tells none
    /// ([`Self::set_member_watch`]).
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    watch: Option<MemberWatch>,
}

/// The plane a group's host tells the watchers of the session's faces through, as its dispatcher
/// holds it ([`MulticastDispatcher::set_member_watch`]): a member admitted and a member gone are
/// each held untold in the member's row, which a gone member's departure keeps until it is told
/// ([`MulticastDispatcher::take_untold`]).
#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
#[derive(Clone, Copy)]
pub struct MemberWatch {
    plane: core::ptr::NonNull<dyn PlaceReports<MulticastMember>>,
}

// SAFETY: the plane is reached only where the dispatcher is, as `MemberWatch::of` binds its maker.
#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
unsafe impl Send for MemberWatch {}
// SAFETY: as `Send`.
#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
unsafe impl Sync for MemberWatch {}

#[cfg(all(
    feature = "face-departures",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
impl MemberWatch {
    /// The watch of `plane`.
    ///
    /// # Safety
    ///
    /// `plane` stays valid where it lies for as long as any dispatcher given this watch lives, and
    /// is reached through it only where that dispatcher is stepped and read, under the lock its
    /// host holds for both, so it is never reached from two threads at once.
    pub unsafe fn of<R: crate::face_plane::FaceReports + 'static>(plane: &R) -> Self {
        let plane: &(dyn PlaceReports<MulticastMember> + 'static) = plane;
        Self {
            plane: core::ptr::NonNull::from(plane),
        }
    }

    fn plane(&self) -> &dyn PlaceReports<MulticastMember> {
        // SAFETY: the plane outlives the dispatcher that holds the watch (`Self::of`).
        unsafe { self.plane.as_ref() }
    }
}

/// A group's member table as the walk of its datagrams holds it ([`crate::multicast_rx`]): read
/// through a shared reference while the walk hands its records out ([`Self::get`]), and changed
/// exclusively ([`Self::exclusive`]) only where no hand-out is under way. What the walk writes for
/// each record (a member's gates, the instant it was heard, its declarations, the marks of what is
/// untold of it) lies in cells, so the walk writes it through a shared reference too; what changes
/// the rows (a member admitted on its JOIN, a member let go, the table renewed) is made at a point
/// between two hand-outs, before the record that caused it is handed out. So a reader that reaches
/// the table while a record is handed out (its callback, or another thread under the session's lock
/// the hand-out let go of) holds a shared reference beside the walk's shared reference, never beside
/// an exclusive one.
pub struct TableRef<
    't,
    const MAX_PEERS: usize,
    Grow: TableGrowth = FixedTable,
    W: WordCell = core::cell::Cell<u64>,
> {
    at: core::ptr::NonNull<MulticastDispatcher<MAX_PEERS, Grow, W>>,
    held: core::marker::PhantomData<&'t MulticastDispatcher<MAX_PEERS, Grow, W>>,
}

impl<'t, const MAX_PEERS: usize, Grow: TableGrowth, W: WordCell> TableRef<'t, MAX_PEERS, Grow, W> {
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
    /// under, and let go of before that lock is; such a reference writes nothing but cells; and
    /// none is live while a reference [`Self::exclusive`] answered is used.
    pub unsafe fn at(table: core::ptr::NonNull<MulticastDispatcher<MAX_PEERS, Grow, W>>) -> Self {
        Self {
            at: table,
            held: core::marker::PhantomData,
        }
    }

    /// The table, shared: what the walk reads and writes each record through.
    #[inline(always)]
    pub fn get(&self) -> &MulticastDispatcher<MAX_PEERS, Grow, W> {
        // SAFETY: the table lies whole at `at` while the handle lives (`Self::of`, `Self::at`),
        // and an exclusive reference made through this handle borrows it mutably, so none is
        // live beside this one.
        unsafe { self.at.as_ref() }
    }

    /// The table, exclusively: what a change of its rows is made through.
    ///
    /// # Safety
    ///
    /// No hand-out of a record or an event is made while the reference answered is used, so no
    /// reader of the table reaches it then (`Self::at`).
    #[inline(always)]
    pub unsafe fn exclusive(&mut self) -> &mut MulticastDispatcher<MAX_PEERS, Grow, W> {
        // SAFETY: the handle is borrowed mutably, so no shared reference made through it is live,
        // and the caller makes no hand-out while it uses this one, which is when another holder
        // could read the table (`Self::at`).
        unsafe { &mut *self.at.as_ptr() }
    }
}

/// Where a group's member table lies for as long as the group does, across the sessions of its
/// joins: built at the first session ([`Self::prepare`]) and renewed for each after it, so a
/// member's departure untold outlives the session that held the member. Its holders reach it
/// through raw places of their own, the stepper of the group's session through a [`TableRef`]
/// ([`Self::handle`]) and its readers by shared references ([`Self::read`]), so no exclusive
/// reference a holder keeps covers the table while another reads it.
pub struct TablePlace<
    const MAX_PEERS: usize,
    Grow: TableGrowth = FixedTable,
    W: WordCell = core::cell::Cell<u64>,
> {
    built: core::cell::Cell<bool>,
    table: core::cell::UnsafeCell<MaybeUninit<MulticastDispatcher<MAX_PEERS, Grow, W>>>,
}

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: WordCell> Default
    for TablePlace<MAX_PEERS, Grow, W>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: WordCell> TablePlace<MAX_PEERS, Grow, W> {
    /// A place that holds no table yet, made in `slot`, where it stays: its table's room is left
    /// as it is, so a place of kilobytes is made with no copy of them in a frame.
    pub fn init_in(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one place; its flag is written here, and its table is a
        // `MaybeUninit`, whole whatever its bytes hold, so the place is whole once the flag is.
        unsafe {
            addr_of_mut!((*at).built).write(core::cell::Cell::new(false));
            &mut *at
        }
    }

    /// A place that holds no table yet.
    pub const fn new() -> Self {
        Self {
            built: core::cell::Cell::new(false),
            table: core::cell::UnsafeCell::new(MaybeUninit::uninit()),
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
            MulticastDispatcher::new_in_place(slot, config);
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

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: WordCell> Drop
    for TablePlace<MAX_PEERS, Grow, W>
{
    fn drop(&mut self) {
        if self.built.replace(false) {
            // SAFETY: the table was built (`built`), and is dropped once.
            unsafe { self.table.get_mut().assume_init_drop() };
        }
    }
}

/// One walk of a group's members at their lease due ([`MulticastDispatcher::sweep_one`]): the row it
/// reads next, and the first lapse of the members it passed that stand.
#[derive(Debug, Clone, Copy)]
pub struct LapseWalk {
    at: usize,
    next_due_ms: u64,
}

impl LapseWalk {
    /// A walk from the first row, with no lapse read yet.
    pub const fn new() -> Self {
        Self {
            at: 0,
            next_due_ms: u64::MAX,
        }
    }

    /// The first millisecond a member the walk passed, and left standing, lapses as it was last
    /// heard; `u64::MAX` for none: what the group holds as its lease due once the walk has read every
    /// row.
    pub const fn next_due_ms(&self) -> u64 {
        self.next_due_ms
    }
}

impl Default for LapseWalk {
    fn default() -> Self {
        Self::new()
    }
}

/// A new member's admission to a group's table ([`MulticastDispatcher::admission`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Admission {
    /// The members that stand and the rows held are below the cap.
    Admits,
    /// The members that stand are below the cap, and the rows held for untold departures fill
    /// it.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    Held,
    /// The members that stand fill the cap.
    Full,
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
/// alias table and subscription table (`aliases`, `subs`, cells of its row) by the rules and
/// bounds of the owned absorb (`MulticastDispatcher::apply_declared_aliases`,
/// `MulticastDispatcher::apply_declared_subscriptions`). A keyexpr that does not fit a composed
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
                None::<OwnSpace<'_, crate::bounded::Heap>>,
                &mut composed,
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
                    &mut composed,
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

    fn fragment(&mut self, fragment: crate::driver_loop::InPlaceFragment<'_>) {
        self.sink.fragment(fragment)
    }

    fn takes_another(&mut self) -> bool {
        self.sink.takes_another()
    }

    fn end_records(&mut self) {
        self.sink.end_records()
    }

    fn holds_datagram(&self) -> bool {
        self.sink.holds_datagram()
    }

    fn lend_rejoined(&mut self, message: &crate::byte_cells::KeptBytes) {
        self.sink.lend_rejoined(message)
    }

    fn end_rejoined(&mut self, message: crate::byte_cells::KeptBytes) {
        self.sink.end_rejoined(message)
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

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: WordCell>
    MulticastDispatcher<MAX_PEERS, Grow, W>
{
    /// Build a Router with an Idle session and `MAX_PEERS` free slots over
    /// `config`.
    pub fn new(config: MulticastConfig) -> Self {
        let mut slot = MaybeUninit::uninit();
        Self::new_in_place(&mut slot, config);
        // SAFETY: `new_in_place` wrote every field of the dispatcher.
        unsafe { slot.assume_init() }
    }

    /// [`Self::new`] built inside `slot`: the same dispatcher, written where it will live, so a
    /// caller that keeps it in a cell, a box or a task's state never holds all of it (the
    /// session's machine and `MAX_PEERS` slots, a kilobyte each and more) on its own stack. The
    /// slot may be uninitialised; whatever it held is not dropped.
    pub fn new_in_place(slot: &mut MaybeUninit<Self>, config: MulticastConfig) -> &mut Self {
        let at = slot.as_mut_ptr();
        // Names every field of the dispatcher, for the reason [`PeerSlot::init_in`] names its
        // slot's.
        let _fields_are_written = |dispatcher: &Self| {
            let Self {
                session: _,
                peers: _,
                by_src: _,
                members: _,
                config: _,
                running: _,
                join_refusals: _,
                #[cfg(all(
                    feature = "face-departures",
                    feature = "alloc",
                    target_has_atomic = "ptr"
                ))]
                    join_refusals_held: _,
                incompatible_joins: _,
                #[cfg(feature = "routing-namespace")]
                    namespace: _,
                #[cfg(feature = "multicast-ingress-gate")]
                    ingress_gate: _,
                #[cfg(all(feature = "alloc", feature = "codec-declare"))]
                    member_tags: _,
                #[cfg(all(feature = "alloc", feature = "codec-declare"))]
                    departed: _,
                lapse_rearmed: _,
                admissions: _,
                #[cfg(all(
                    feature = "face-departures",
                    feature = "alloc",
                    target_has_atomic = "ptr"
                ))]
                    watch: _,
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
            addr_of_mut!((*at).by_src)
                .write(<Grow::Index<SocketAddr> as RowIndex<SocketAddr>>::empty());
            addr_of_mut!((*at).members).write(0);
            addr_of_mut!((*at).config).write(config);
            addr_of_mut!((*at).running).write(false);
            addr_of_mut!((*at).join_refusals).write(0);
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
            addr_of_mut!((*at).join_refusals_held).write(0);
            addr_of_mut!((*at).incompatible_joins).write(0);
            #[cfg(feature = "routing-namespace")]
            addr_of_mut!((*at).namespace).write(None);
            #[cfg(feature = "multicast-ingress-gate")]
            addr_of_mut!((*at).ingress_gate).write(None);
            #[cfg(all(feature = "alloc", feature = "codec-declare"))]
            addr_of_mut!((*at).member_tags).write(
                config
                    .scope_members
                    .then(crate::multicast_member_scope::MemberTags::new),
            );
            #[cfg(all(feature = "alloc", feature = "codec-declare"))]
            addr_of_mut!((*at).departed).write(alloc::vec::Vec::new());
            addr_of_mut!((*at).lapse_rearmed).write(false);
            addr_of_mut!((*at).admissions).write(0);
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
            addr_of_mut!((*at).watch).write(None);
            &mut *at
        };
        // W3C SCXML 3.3: enter the initial `Idle` leaf.
        dispatcher
            .session
            .initialize()
            .unwrap_or_else(|never| match never {});
        dispatcher
    }
    /// Open-debt item 913 — keep each member's declarations apart for the session's observer
    /// (call on the owned dispatcher before the drive loop spins, as [`Self::set_namespace`]
    /// is): every subscriber, queryable and token id a member declares or retracts reaches the
    /// observer scoped by the member ([`Self::apply_member_scope`]), and when the member leaves
    /// or the link goes, an undeclaration of each it still holds is made
    /// ([`Self::lend_member_retractions`]). A host whose observer is one session's, as a C
    /// session's group face is, wants it: two zenoh-pico members number their entities alike,
    /// and zenoh-pico keys what a member declared by the member as well as the id
    /// (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_filter_target_t target = {.decl_id = msg->id, .peer = (uintptr_t)peer};`). A host
    /// that hands the ids on, as a router does to its other faces, must not: the scoped ids are
    /// wider than the 32 bits both upstreams number an entity in.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    pub fn scope_member_declarations(&mut self) {
        if self.member_tags.is_none() {
            self.member_tags = Some(crate::multicast_member_scope::MemberTags::new());
        }
    }

    /// Scope the declarations of the batch the member at `src` sent
    /// ([`Self::scope_member_declarations`]). A no-op on a dispatcher that does not keep members
    /// apart, or for an address no member holds.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    pub fn apply_member_scope(
        &self,
        src: SocketAddr,
        outcome: &mut crate::driver_loop::DriverLoopOutcome,
    ) {
        let crate::driver_loop::DriverLoopOutcome::FramePayload { messages, .. } = outcome else {
            return;
        };
        let Some(peer) = self.find_by_src(src).and_then(|idx| self.peers.get(idx)) else {
            return;
        };
        if let Some(member) = peer.member.borrow_mut().as_mut() {
            member.scope(messages);
        }
    }

    /// Hand `sink` the undeclarations of what the members that left since the last call held,
    /// each lent under its member's tag as the Declare a frame read in place carries, as the walk
    /// of a group's frame hands a member's records. A host that drives the group's link itself
    /// calls it where a member left (a Close, a lapsed lease, the link lost).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub fn lend_member_retractions<S: crate::driver_loop::EventSink + ?Sized>(
        &mut self,
        sink: &mut S,
    ) {
        while let Some(member) = self.take_departed() {
            for retraction in member.retracted() {
                let declare = retraction.lent();
                sink.record(
                    crate::driver_loop::InPlaceRecord::of_frame(
                        crate::driver_loop::RecordView::Declare(&declare),
                        true,
                        0,
                        crate::qos::Priority::DEFAULT,
                    )
                    .sent_by(retraction.sender()),
                );
            }
        }
    }

    /// Hold the undeclarations of what the member in slot `idx` declared, for
    /// [`Self::lend_member_retractions`]; the slot is about to be freed.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    fn retire_member(&mut self, idx: usize) {
        let departing = self
            .peers
            .get_mut(idx)
            .and_then(|peer| peer.member.get_mut().take());
        // A member that holds nothing is let go of with its row: it owes no undeclaration.
        if let Some(member) =
            departing.filter(crate::multicast_member_scope::MemberDeclarations::owes_retractions)
        {
            self.departed.push(member);
        }
    }

    /// The declarations of the member at `src`, by which a lent Declare it sent is scoped (the
    /// column `walk_lent_payload` is handed): `None` on a dispatcher that does not keep its
    /// members apart, or for an address no member holds.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn member_scope(
        &self,
        src: SocketAddr,
    ) -> Option<core::cell::RefMut<'_, crate::multicast_member_scope::MemberDeclarations>> {
        let idx = self.find_by_src(src)?;
        core::cell::RefMut::filter_map(self.peers.get(idx)?.member.borrow_mut(), Option::as_mut)
            .ok()
    }

    /// The declarations of the member that left first of those whose undeclarations are not handed
    /// yet, taken out: what a build whose group lends its records hands, each lent as the Declare a
    /// frame read in place carries, once the table is no longer held
    /// ([`Self::lend_member_retractions`] hands them all).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn take_departed(
        &mut self,
    ) -> Option<crate::multicast_member_scope::MemberDeclarations> {
        if self.departed.is_empty() {
            return None;
        }
        Some(self.departed.remove(0))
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

    /// Tell the watchers of the session's faces of the members through `watch`: each member
    /// admitted and each that goes is held untold in its row, and the row of one that went is
    /// kept, counted against the admission of the next ([`Self::member_cap`]), until its changes
    /// are told ([`Self::take_untold`]). `None`, the default, holds nothing.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    pub fn set_member_watch(&mut self, watch: Option<MemberWatch>) {
        self.watch = watch;
    }

    /// The rows kept for members that went whose changes are untold.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    fn departures_held(&self) -> usize {
        self.peers.iter().filter(|peer| peer.gone.get()).count()
    }

    /// The stamp of the first change of a member the rows hold untold.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    pub fn first_untold(&self) -> Option<u64> {
        self.peers
            .iter()
            .filter_map(|peer| peer.untold.get().first())
            .min()
    }

    /// The change of a member of the lowest stamp the rows hold untold, taken out, with the
    /// member it tells of: an arrival of the member its row holds, or of the one its departure,
    /// untold too, is of. A gone member's row that holds nothing more untold is free again.
    /// Taken through a shared borrow, as a reader of the table under its host's lock takes it.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    pub fn take_untold(&self) -> Option<(FaceEventKind, MulticastMember)> {
        let (_, peer) = self
            .peers
            .iter()
            .filter_map(|peer| Some((peer.untold.get().first()?, peer)))
            .min_by_key(|(at, _)| *at)?;
        let mut untold = peer.untold.get();
        let change = untold.take_first()?;
        peer.untold.set(untold);
        if untold.is_empty() {
            peer.gone.set(false);
        }
        match change {
            UntoldChange::Came(went) => {
                Some((FaceEventKind::Up, went.or_else(|| peer.as_member())?))
            }
            UntoldChange::Went(member) => Some((FaceEventKind::Down, member)),
        }
    }

    /// The member of the `at`-th row the watchers were last told stands, among the members of a
    /// known role, in the order the members came (`Untold::announced`): a row whose arrival is
    /// untold is not read, one whose departure alone is untold is read as the member it went as,
    /// and one that holds nothing untold as its member when it stands. Past the last, `None`,
    /// with `at` moved on by the rows read.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    pub fn announced_member(&self, at: &mut usize) -> Option<MulticastMember> {
        for peer in self.in_arrival(true) {
            let member = match peer.untold.get().announced() {
                Announced::Absent => continue,
                Announced::As(member) => *member,
                Announced::AsItStands => match peer.as_member() {
                    Some(member) => member,
                    None => continue,
                },
            };
            if member.whatami.is_none() {
                continue;
            }
            match at.checked_sub(1) {
                Some(rest) => *at = rest,
                None => return Some(member),
            }
        }
        None
    }

    /// Whether the table admits one more member: the members that stand, and the rows kept for
    /// members that went whose changes are untold, are fewer than [`Self::member_cap`]; and when
    /// not, whether the members that stand alone fill it.
    fn admission(&self) -> Admission {
        let standing = self.active_peers();
        let cap = self.member_cap();
        if standing >= cap {
            return Admission::Full;
        }
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        if standing.saturating_add(self.departures_held()) >= cap {
            return Admission::Held;
        }
        Admission::Admits
    }

    /// Count a JOIN turned away as `admission` judged it, apart when the rows held made it.
    fn count_refusal(&mut self, admission: Admission) {
        self.join_refusals = self.join_refusals.saturating_add(1);
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        if admission == Admission::Held {
            self.join_refusals_held = self.join_refusals_held.saturating_add(1);
        }
        #[cfg(not(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        )))]
        let _ = admission;
    }

    /// Drop from one owned inbound outcome the messages the installed gate refuses, in place and
    /// in order, BEFORE the observer fan. Only a `FramePayload` carries application messages; any
    /// other outcome passes. No gate installed is a no-op, so a host that never calls
    /// [`Self::set_ingress_gate`] is byte-identical to a build without the feature.
    #[cfg(feature = "multicast-ingress-gate")]
    pub fn apply_ingress_gate(&self, outcome: &mut crate::driver_loop::DriverLoopOutcome) {
        let Some(gate) = self.ingress_gate.as_ref() else {
            return;
        };
        if let crate::driver_loop::DriverLoopOutcome::FramePayload {
            messages, reliable, ..
        } = outcome
        {
            let reliable = *reliable;
            messages
                .retain(|message| gate(&crate::judged::JudgedFacts::of_message(message, reliable)));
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
    #[cfg(feature = "routing-namespace")]
    pub fn set_namespace(&mut self, namespace: OwnedNonWildKeyExpr) {
        self.namespace = Some(namespace);
    }

    /// §5.21 routing-namespace — the per-session egress prefix, read by the AP
    /// drive loop's outbound chokepoint to namespace local-origin sends. `None`
    /// when no namespace is installed (the off path: egress is a no-op).
    #[cfg(feature = "routing-namespace")]
    pub fn namespace(&self) -> Option<&OwnedNonWildKeyExpr> {
        self.namespace.as_ref()
    }

    /// §5.21 routing-namespace — apply the PER-PEER stateful ingress strip to one
    /// owned drive-loop outcome in place, BEFORE it is fanned to the observer.
    /// The multicast mirror of the unicast session's ingress over the records it
    /// walks (`session_actions::NamespaceAdmit`), but keyed per peer: the inbound batch came from ONE peer (`src`), so it strips
    /// with THAT peer's decorator (lazily seeded from the session namespace),
    /// keeping each sender's blocked-id / incomplete-alias correlation isolated.
    /// This method AND both call sites — the whole-Frame seam (`multicast_rx.rs`)
    /// and the reassembled-Fragment seam (`ingest_multicast_fragment`) — are
    /// `#[cfg(routing-namespace)]`, so a non-namespace build (INCLUDING the MCU
    /// `multicast_drive.rs` loop, which never enables the feature) compiles
    /// neither this method nor its calls: no namespace state, no call cost (full
    /// cfg-gating, matching the unicast twin `session_actions::NamespaceAdmit`). The `Some(ns) else return` early-out is the
    /// RUNTIME no-op for a feature-compiled session with NO namespace installed
    /// (`set_namespace` never called) — distinct from the feature-off case the
    /// cfg-gate handles. Only an `Admitted` Frame (or a completed fragment chain)
    /// reaches here, so a live peer slot matches `src`; a `src` with no matching
    /// slot passes through unstripped.
    #[cfg(feature = "routing-namespace")]
    pub fn apply_namespace_ingress(
        &mut self,
        src: SocketAddr,
        outcome: &mut crate::driver_loop::DriverLoopOutcome,
    ) {
        let Some(ns) = self.namespace.as_ref() else {
            return;
        };
        if let Some(peer) = self
            .find_by_src(src)
            .and_then(|idx| self.peers.get_mut(idx))
        {
            let ingress = peer
                .namespace_ingress
                .get_mut()
                .get_or_insert_with(|| NamespaceIngress::new(ns.clone()));
            crate::namespace::strip_outcome(ingress, outcome);
        }
    }

    /// The namespace ingress of the member at `src`, seeded from the session's namespace the first
    /// time, which the walk of a frame it sent asks of each record before it is lent: `None` on a
    /// dispatcher with no namespace, or for an address no member holds. Through the table held
    /// shared, as the member's scope is (`member_scope`).
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn namespace_scope(
        &self,
        src: SocketAddr,
    ) -> Option<core::cell::RefMut<'_, NamespaceIngress>> {
        let ns = self.namespace.as_ref()?;
        let idx = self.find_by_src(src)?;
        let ingress = self.peers.get(idx)?.namespace_ingress.borrow_mut();
        Some(core::cell::RefMut::map(ingress, |ingress| {
            ingress.get_or_insert_with(|| NamespaceIngress::new(ns.clone()))
        }))
    }

    /// §5.21 router-multicast-faces (I3a) — resolve this peer's inbound aliased
    /// keyexprs against its per-peer `id -> literal` declaration table, IN PLACE,
    /// BEFORE the batch is fanned to the observer. The keyexpr-alias twin of
    /// [`apply_namespace_ingress`](Self::apply_namespace_ingress): the inbound
    /// batch came from ONE peer (`src`), so a `DeclKexpr` / `UndeclKexpr` it
    /// carries mutates THAT peer's table (`absorb_keyexpr_into`, the shared
    /// unicast+multicast SSOT) and every `Push` in the batch has its (possibly
    /// id-only) keyexpr rewritten to the resolved literal — so the downstream
    /// router-ingress face (which holds NO per-peer alias table) routes an
    /// already-literal `Push`, exactly as the literal-only I1 plane required. An
    /// id-only `Push` whose alias this peer never declared resolves to `None` and
    /// is left untouched (the empty-table sentinel resolution then drops it,
    /// identical to I1). Declarations stay in the batch (the ingress fold ignores
    /// non-`Push` messages); only the `Push` keyexprs are rewritten.
    ///
    /// Feature-gated end to end (this method, the `PeerSlot` table field, and
    /// both call sites in `multicast_rx`) so a non-declarations build — INCLUDING
    /// the no-alloc MCU multicast loop, which never enables the feature —
    /// compiles neither the table nor this method: no per-peer alias state, no
    /// call cost. Only an already-admitted Frame (or a completed fragment chain)
    /// reaches here, so a live slot matches `src`; a `src` with no matching slot
    /// returns without touching the batch.
    #[cfg(feature = "multicast-declarations")]
    pub fn apply_declared_aliases(
        &mut self,
        src: SocketAddr,
        outcome: &mut crate::driver_loop::DriverLoopOutcome,
    ) {
        use crate::network_message::NetworkMessage;
        let crate::driver_loop::DriverLoopOutcome::FramePayload { messages, .. } = outcome else {
            return;
        };
        let Some(slot) = self
            .find_by_src(src)
            .and_then(|idx| self.peers.get_mut(idx))
        else {
            return;
        };
        let aliases = slot.keyexpr_table.get_mut();
        for msg in messages.iter_mut() {
            match msg {
                NetworkMessage::Declare(declare) => {
                    // Bound the per-peer alias table against an unauthenticated
                    // multicast peer flooding distinct-id DeclKexpr (memory
                    // exhaustion). Reject ONLY new growth past the cap — a removal
                    // (UndeclKexpr) or a re-declare of a known id never grows the
                    // table, so it always flows (a full table must stay drainable).
                    let grows_past_cap = aliases.len() >= MAX_ALIASES_PER_PEER
                        && matches!(
                            &declare.body,
                            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclKexpr(d)
                                if !aliases.contains_key(&crate::wire_id::declared_peer_key(d.id))
                        );
                    if !grows_past_cap {
                        crate::wireexpr_resolve::absorb_keyexpr_into(aliases, declare);
                    }
                    // Open-debt item 913 — an entity this member declares on a key it named
                    // by its own declaration reaches the session as the literal, as its Push
                    // does below: the session's observer holds one alias table for the whole
                    // group, where every member's ids would meet (two zenoh-pico members
                    // number their keyexprs from the same counter). Upstream's own
                    // `z_test_peer_multicast.c` at `Z_FEATURE_MULTICAST_DECLARATIONS=1` found
                    // it: each member's queryable and publisher keys are its own `2:`.
                    let table = &*aliases;
                    let named = match &mut declare.body {
                        wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                            Some((&mut d.keyexpr, &mut d.header))
                        }
                        wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclQueryable(d) => {
                            Some((&mut d.keyexpr, &mut d.header))
                        }
                        wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclToken(d) => {
                            Some((&mut d.keyexpr, &mut d.header))
                        }
                        _ => None,
                    };
                    if let Some((keyexpr, header)) = named {
                        if let Some(literal) =
                            crate::wireexpr_resolve::resolve_wireexpr(&keyexpr.body, table)
                        {
                            let _ = crate::wireexpr_build::set_literal_keyexpr_fields(
                                keyexpr, header, &literal,
                            );
                        }
                    }
                }
                // A member's query and its reply name the key as its Push does.
                #[cfg(feature = "codec-request")]
                NetworkMessage::Request(request) => {
                    if let Some(literal) =
                        crate::wireexpr_resolve::resolve_wireexpr(&request.keyexpr.body, &*aliases)
                    {
                        let _ =
                            crate::request_build::set_request_keyexpr_literal(request, &literal);
                    }
                }
                #[cfg(feature = "codec-response")]
                NetworkMessage::Response(response) => {
                    if let Some(literal) =
                        crate::wireexpr_resolve::resolve_wireexpr(&response.keyexpr.body, &*aliases)
                    {
                        let _ =
                            crate::response_build::set_response_keyexpr_literal(response, &literal);
                    }
                }
                // And an interest the member restricts to a key it declared.
                NetworkMessage::Interest(interest) => {
                    if let Some(body) =
                        crate::interest_build::interest_body_mut(&mut interest.header_c_or_f)
                    {
                        if let Some(keyexpr) = body.keyexpr.as_mut() {
                            if let Some(literal) =
                                crate::wireexpr_resolve::resolve_wireexpr(&keyexpr.body, &*aliases)
                            {
                                let _ = crate::wireexpr_build::set_literal_keyexpr_fields(
                                    keyexpr,
                                    &mut body.header,
                                    &literal,
                                );
                            }
                        }
                    }
                }
                NetworkMessage::Push(push) => {
                    if let Some(literal) =
                        crate::wireexpr_resolve::resolve_wireexpr(&push.keyexpr.body, &*aliases)
                    {
                        // Re-literalize the keyexpr AND the header's N
                        // (suffix-present, 0x20) bit IN SYNC. A pure-aliased Push
                        // carried the N bit CLEAR; rewriting only `keyexpr` to a
                        // suffix-bearing literal while leaving N clear forwards
                        // verbatim through `reliteralize_push`'s already-literal
                        // shortcut and drops the subscriber's decoder into an
                        // offset-shifted read. `set_push_keyexpr_literal` is the
                        // SSOT that sets both (the same the unicast forwarder uses
                        // on its literal egress). On a codec error the Push is left
                        // unchanged (id-only -> dropped by the sentinel resolution,
                        // as an undeclared alias would be).
                        let _ = crate::push_build::set_push_keyexpr_literal(push, &literal);
                    }
                }
                _ => {}
            }
        }
    }

    /// §5.21 router-multicast-faces (sub plane, S1) — ingest this peer's
    /// `DeclareSubscriber` / `UndeclareSubscriber` declarations from the batch into
    /// its per-peer `sub-id -> literal keyexpr` `remote_subs`
    /// table, per peer via `src`. The subscription twin of
    /// [`apply_declared_aliases`](Self::apply_declared_aliases): the inbound batch
    /// came from ONE peer, so a `DeclSubscriber` records THAT peer's interest and an
    /// id-only `UndeclSubscriber` (wz undeclare bodies carry no keyexpr) is
    /// correlated by id and removed. The sub keyexpr is resolved to LITERAL against
    /// this peer's `keyexpr_table` (populated by the prior `apply_declared_aliases`
    /// pass in the SAME batch), so an aliased id-only sub declaration is stored as
    /// its literal; an unresolvable alias (one the peer never declared) is DROPPED —
    /// mirroring the literal-only Push ingress (a keyexpr the router cannot resolve
    /// is one it could never match, and storing it would advertise a garbage keyexpr
    /// into the mesh at S2). READ-ONLY on the batch: unlike `apply_declared_aliases`
    /// (which rewrites Push keyexprs) this only POPULATES the per-peer table that
    /// [`group_sub_keyexprs`](Self::group_sub_keyexprs) unions for the mesh-advertise
    /// plane — the declarations stay in the batch untouched.
    ///
    /// ORDERING: runs AFTER `apply_declared_aliases` (which absorbs the batch's
    /// `DeclKexpr` into `keyexpr_table`, so an aliased sub resolves) and BEFORE
    /// `apply_namespace_ingress`. The alias table is namespace-INCLUSIVE (absorbed
    /// pre-strip), so resolving here keeps the stored keyexpr consistent with the
    /// table. In a routing-namespace build the stored keyexpr is therefore
    /// namespace-inclusive; de-namespacing the ingested sub for the combined
    /// routing-namespace x router-multicast-faces advertise is a NAMED follow-up
    /// (the sub plane's reachability + cross-impl target is the no-namespace case).
    ///
    /// Feature-gated end to end (this method, the `PeerSlot.remote_subs` field, and
    /// both call sites) so a non-declarations build — INCLUDING the no-alloc MCU
    /// multicast loop, which never enables the feature — compiles neither the table
    /// nor this method: no per-peer sub state, no call cost. A `src` with no live
    /// slot returns without touching state.
    #[cfg(feature = "multicast-declarations")]
    pub fn apply_declared_subscriptions(
        &mut self,
        src: SocketAddr,
        outcome: &crate::driver_loop::DriverLoopOutcome,
    ) {
        use crate::network_message::NetworkMessage;
        let crate::driver_loop::DriverLoopOutcome::FramePayload { messages, .. } = outcome else {
            return;
        };
        let Some(slot) = self
            .find_by_src(src)
            .and_then(|idx| self.peers.get_mut(idx))
        else {
            return;
        };
        let (aliases, subs) = (slot.keyexpr_table.get_mut(), slot.remote_subs.get_mut());
        for msg in messages.iter() {
            let NetworkMessage::Declare(declare) = msg else {
                continue;
            };
            match &declare.body {
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                    // Resolve the (possibly aliased) sub keyexpr against this peer's
                    // alias table. An id-only alias the peer never declared resolves
                    // to `None` -> DROP (an unresolvable keyexpr can never be
                    // matched; storing it would advertise garbage into the mesh).
                    let Some(literal) =
                        crate::wireexpr_resolve::resolve_wireexpr(&d.keyexpr.body, aliases)
                    else {
                        continue;
                    };
                    // Bound the per-peer sub table against an unauthenticated peer
                    // flooding distinct-id DeclSubscriber. Reject ONLY new growth
                    // past the cap; a re-declare of a known id (overwrite) or a
                    // removal never grows it, so a full table stays drainable (the
                    // `MAX_ALIASES_PER_PEER` idiom).
                    let grows_past_cap =
                        subs.len() >= MAX_SUBS_PER_PEER && !subs.contains_key(&d.id);
                    if !grows_past_cap {
                        subs.insert(d.id, literal);
                    }
                }
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => {
                    subs.remove(&u.id);
                }
                _ => {}
            }
        }
    }

    /// The lent twin of [`Self::apply_declared_aliases`]'s absorb and of
    /// [`Self::apply_declared_subscriptions`]: one declaration the member at `src` sent, read
    /// where its frame lies, absorbed into that member's alias table and subscription table by the
    /// same rules and bounds, through the table held shared while the walk hands records out (each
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

    /// The alias table of the member at `src`, which the walk of a record it sent reads the
    /// literal of a key it named through its own alias in (`LentWalk::with_aliases`).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn member_aliases(
        &self,
        src: SocketAddr,
    ) -> Option<&core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>> {
        let idx = self.find_by_src(src)?;
        Some(&self.peers.get(idx)?.keyexpr_table)
    }

    /// What the walk of a frame the member at `src` sent asks of each record before it is lent:
    /// the member's declarations absorbed as it sent them, then the member's namespace, if the
    /// session strips one. `None` for an address no member holds.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn member_ingress(&self, src: SocketAddr) -> Option<MemberIngress<'_>> {
        let idx = self.find_by_src(src)?;
        let slot = self.peers.get(idx)?;
        Some(MemberIngress {
            aliases: &slot.keyexpr_table,
            subs: &slot.remote_subs,
            #[cfg(feature = "routing-namespace")]
            namespace: self.namespace_scope(src),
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
    pub fn members(&self) -> impl Iterator<Item = MulticastMember> + '_ {
        self.peers.iter().filter_map(PeerSlot::as_member)
    }

    /// The members of the group in the order they were admitted, which no row's place in the
    /// table keeps (a row a member left is the next one's): what a host lists the group's members
    /// in, as the transports its session reports.
    pub fn members_in_arrival(&self) -> impl Iterator<Item = MulticastMember> + '_ {
        self.in_arrival(false).filter_map(PeerSlot::as_member)
    }

    /// The rows that hold a member, and with `with_gone` the rows kept for members that went
    /// ([`PeerSlot::held_gone`]), in the order their members were admitted
    /// ([`PeerSlot::admitted`]).
    fn in_arrival(&self, with_gone: bool) -> impl Iterator<Item = &PeerSlot<W>> + '_ {
        let mut last: Option<u32> = None;
        core::iter::from_fn(move || {
            let next = self.next_in_arrival(last, with_gone)?;
            last = Some(next.admitted);
            Some(next)
        })
    }

    /// The row of the least admission past `after` among the rows [`Self::in_arrival`] reads,
    /// `None` past the last. Out of line: inlined, every reader of the order held a copy of the
    /// walk.
    #[inline(never)]
    fn next_in_arrival(&self, after: Option<u32>, with_gone: bool) -> Option<&PeerSlot<W>> {
        let mut next: Option<&PeerSlot<W>> = None;
        for peer in self.peers.iter() {
            if (peer.stands() || (with_gone && peer.held_gone()))
                && after.is_none_or(|after| peer.admitted > after)
                && next.is_none_or(|first| peer.admitted < first.admitted)
            {
                next = Some(peer);
            }
        }
        next
    }

    /// Number of pool slots currently holding a live peer (the
    /// `multicast_peer_table` occupancy gauge).
    pub fn active_peers(&self) -> usize {
        // The count is the rows a walk finds, and the members an index that counts holds.
        debug_assert_eq!(
            self.members,
            self.by_src.members().unwrap_or_else(|| self
                .peers
                .iter()
                .filter(|p| p.stands())
                .count()),
            "the member count drifted from the rows"
        );
        self.members
    }

    /// The per-peer FSM state for the peer with `zid`, or `None` if no slot
    /// holds it (test / observability helper — the app asks by protocol
    /// identity; the wire RX path attributes by [`peer_state_by_src`]).
    ///
    /// [`peer_state_by_src`]: MulticastDispatcher::peer_state_by_src
    pub fn peer_state(&self, zid: &[u8]) -> Option<MulticastPeerState> {
        self.peers
            .iter()
            .find(|p| p.matches_zid(zid))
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
        self.session_duties()
    }

    /// The host's link came up: LinkOpening -> Running, whose `enter_running`
    /// the dispatcher performs itself.
    pub fn notify_link_ready(&mut self) -> MulticastLinkDuties {
        self.session
            .process_event(SessionFsmMulticastEvent::LinkReady);
        self.session_duties()
    }

    /// The host's link dropped, or never came up: -> Stopped, from
    /// LinkOpening or Running (§3.1), whose `release_multicast_link` empties
    /// the peer table here and asks the host to close its link.
    pub fn notify_link_lost(&mut self) -> MulticastLinkDuties {
        self.session
            .process_event(SessionFsmMulticastEvent::LinkLost);
        self.session_duties()
    }

    /// Tear the multicast session down: Running -> Stopped (§3.3 — no close
    /// handshake), whose `release_multicast_link` empties the peer table here
    /// and asks the host to close its link.
    pub fn stop(&mut self) -> MulticastLinkDuties {
        self.session
            .process_event(SessionFsmMulticastEvent::MulticastStop);
        self.session_duties()
    }

    /// Perform what the session machine's duty bodies recorded during the
    /// event just processed, and return the link duties that are the host's.
    ///
    /// The release resets the whole peer pool: the peers belonged to the
    /// session being released, and the machine states no per-peer departure
    /// for it (`peer.lost` is the Close and lease paths), so no peer's
    /// `emit_peer_lost` runs and no departure is reported.
    fn session_duties(&mut self) -> MulticastLinkDuties {
        let duties = self.session.policy().actions().duties.take();
        if duties.has(SessionBinding::ENTER_RUNNING) {
            self.running = true;
        }
        let release = duties.has(SessionBinding::RELEASE_LINK);
        if release {
            self.running = false;
            // Open-debt item 913 — the members go with the link, and what they declared with
            // them, as zenoh-pico drops a peer's targets when its connection drops.
            #[cfg(all(feature = "alloc", feature = "codec-declare"))]
            for idx in 0..self.peers.len() {
                self.retire_member(idx);
            }
            // No member is left to hold an index past the fixed rows, so the grown ones go
            // before the rest are made free.
            // A grown row is let go of whatever it holds untold: a table that keeps departures is
            // one of fixed rows.
            self.peers.shed_grown();
            self.by_src.cleared();
            self.members = 0;
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
            let watch = self.watch;
            for peer in self.peers.iter_mut() {
                // The members go with the link, each departure held for the watchers in its row
                // as a Close or a lapse holds it, and the row kept across its reset.
                #[cfg(all(
                    feature = "face-departures",
                    feature = "alloc",
                    target_has_atomic = "ptr"
                ))]
                let kept = peer.departure_kept(watch.as_ref());
                peer.reset_in_place();
                #[cfg(all(
                    feature = "face-departures",
                    feature = "alloc",
                    target_has_atomic = "ptr"
                ))]
                peer.keep_departure(kept);
            }
        }
        MulticastLinkDuties {
            open: duties.has(SessionBinding::OPEN_LINK),
            release,
        }
    }

    /// Ingest a validated inbound Join from the peer at source address `src`
    /// announcing zenoh id `zid` (§3.1 RxDispatch).
    ///
    /// The caller (the RX classifier) has already validated the Join
    /// (version / resolution / batch / qos, §3.2); a mismatch is dropped
    /// before this call (no transition). The peer is keyed by `src` (the
    /// zenoh-pico multicast model — `_z_find_peer_entry(addr)`): a Join from
    /// a NEW address admits a peer (Free -> Discovered -> Active), records
    /// its `zid`, and stores the advertised baselines from `baseline` (the
    /// peer machine's §3.2 `init_rx_seq` duty, with the R311ks per-peer lease
    /// window); a Join from a KNOWN address refreshes
    /// its lease, re-records the zid, and RE-stores the baselines
    /// (zenoh-pico re-copies `_sn_rx_sns` AND `_lease` from every JOIN,
    /// multicast/rx.c:453-456 — the announcer's advertisement is
    /// authoritative). `now_ms` is the runtime monotonic clock.
    pub fn ingest_join_qos(
        &mut self,
        zid: SessionZid,
        src: SocketAddr,
        baseline: JoinBaseline,
        qos_next_sns: Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        now_ms: u64,
    ) -> JoinOutcome {
        if !self.running {
            return JoinOutcome::SessionNotRunning;
        }
        if let Some(idx) = self.find_by_src(src) {
            // The row the index found is one of the table's.
            let Some(peer) = self.peers.get_mut(idx) else {
                return JoinOutcome::Refreshed;
            };
            // Known address: a Join is just another inbound message (§3.2
            // "Active: any msg refresh last_seen"). The FSM stays Active;
            // the baselines re-store from the fresh advertisement.
            peer.rx.heard(now_ms);
            // §5.21 routing-namespace — a re-JOIN from the SAME address but a
            // DIFFERENT zid is a NEW peer reusing the slot before the old peer's
            // lease expired: drop the dead peer's per-peer namespace correlation
            // state so the new peer cannot inherit its blocked-ids (the in-place
            // twin of the evict() reset, which covers only the lease/Close
            // recycle). It MUST be conditional on a zid CHANGE: a same-zid JOIN
            // (the periodic beacon from a live peer) keeps that peer's legitimate
            // in-flight correlation — an unconditional wipe would itself leak a
            // phantom undeclare (the inverse bug). Checked BEFORE the zid
            // overwrite below; `None` lazily re-seeds from the dispatcher
            // namespace on the next strip, like evict(). (R311y107b session-review
            // fix: SN state is JOIN-authoritative-reset by seed_from_join, so the
            // namespace correlation must follow the same identity-reset rule.)
            #[cfg(feature = "routing-namespace")]
            if !peer.matches_zid(&zid) {
                *peer.namespace_ingress.get_mut() = None;
            }
            // §5.21 router-multicast-faces — the SAME in-place recycle hazard for the
            // per-peer DECLARATION state (I3a keyexpr aliases + the S2 remote-sub
            // table): a re-JOIN from the SAME address with a DIFFERENT zid is a NEW
            // peer reusing the slot before the old peer's lease expired, so drop the
            // dead peer's aliases + subscriptions (the in-place twin of evict()'s
            // clear, which covers only the lease/Close recycle). Conditional on a zid
            // CHANGE, exactly like the namespace guard above (a same-zid beacon keeps
            // the live peer's legitimate declarations). WITHOUT this: the recycled
            // slot would resolve the new peer's aliased Pushes against the dead peer's
            // DeclKexpr table (mis-resolution / group blackhole), AND keep advertising
            // the dead peer's group subscription into the unicast mesh (a phantom
            // interest that never withdraws until the slot itself lease-evicts) — both
            // violating evict()'s "a recycled index can never inherit / advertise a
            // dead peer's ..." invariant on the in-place path (the keyexpr_table leak
            // predates S2 — the I3a R311y196 in-place gap — surfaced with remote_subs).
            #[cfg(feature = "multicast-declarations")]
            if !peer.matches_zid(&zid) {
                peer.keyexpr_table.get_mut().clear();
                peer.remote_subs.get_mut().clear();
            }
            // The zid and role from this JOIN: a same-slot zid reuse is a different peer, and
            // both the member view and the DR candidate set (§5.21 I3b) must see its role.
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
            self.lapse_rearmed = true;
            return JoinOutcome::Refreshed;
        }
        let admission = self.admission();
        let row = if admission == Admission::Admits {
            self.free_row()
        } else {
            None
        };
        // A free row is one of the table's, so its slot is there.
        let Some((idx, peer)) = row.and_then(|idx| Some((idx, self.peers.get_mut(idx)?))) else {
            self.count_refusal(admission);
            return JoinOutcome::Refused(JoinRefuse::PeerTableFull);
        };
        peer.admit(src, zid, baseline, qos_next_sns, now_ms);
        peer.admitted = self.admissions;
        self.admissions = self.admissions.wrapping_add(1);
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        peer.hold_arrival(self.watch.as_ref());
        #[cfg(all(feature = "alloc", feature = "codec-declare"))]
        if let Some(tags) = &mut self.member_tags {
            *peer.member.get_mut() = Some(tags.admit());
        }
        self.by_src.admitted(src, idx);
        self.members = self.members.saturating_add(1);
        self.lapse_rearmed = true;
        JoinOutcome::Admitted
    }

    /// Whether the lapse due a host holds may have come earlier since it last asked: a member was
    /// admitted or restated its lease. Asking clears it. The due itself is read by the walk that
    /// judges the leases at it ([`LapseWalk::next_due_ms`]).
    pub fn take_lapse_rearm(&mut self) -> bool {
        core::mem::take(&mut self.lapse_rearmed)
    }

    /// Renew the table for the next session of its group, `config`'s: the session's machine
    /// built anew and its counts read from nothing, while the rows stay, a gone member's with
    /// what its watchers are not told of it, and the order of the admissions goes on from where it
    /// stood, so a host's group keeps one member table across its joins as zenoh-pico's multicast
    /// transport keeps its peer list. A session still running is stopped first, which holds the
    /// departure of each member that stands; the link that stop asks to close is the caller's,
    /// which lets it go with the session.
    pub fn renew(&mut self, config: MulticastConfig) {
        if self.running {
            let _ = self.stop();
        }
        let Self {
            session,
            peers: _,
            by_src: _,
            members,
            config: held,
            running,
            join_refusals,
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
            join_refusals_held,
            incompatible_joins,
            #[cfg(feature = "routing-namespace")]
            namespace,
            #[cfg(feature = "multicast-ingress-gate")]
            ingress_gate,
            #[cfg(all(feature = "alloc", feature = "codec-declare"))]
            member_tags,
            #[cfg(all(feature = "alloc", feature = "codec-declare"))]
            departed,
            lapse_rearmed,
            admissions: _,
            #[cfg(all(
                feature = "face-departures",
                feature = "alloc",
                target_has_atomic = "ptr"
            ))]
                watch: _,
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
        *join_refusals = 0;
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        {
            *join_refusals_held = 0;
        }
        *incompatible_joins = 0;
        #[cfg(feature = "routing-namespace")]
        {
            *namespace = None;
        }
        #[cfg(feature = "multicast-ingress-gate")]
        {
            *ingress_gate = None;
        }
        #[cfg(all(feature = "alloc", feature = "codec-declare"))]
        {
            *member_tags = config
                .scope_members
                .then(crate::multicast_member_scope::MemberTags::new);
            departed.clear();
        }
        *lapse_rearmed = false;
    }

    /// How many JOINs this dispatcher turned away because its table already held as many members
    /// as it may ([`Self::member_cap`]). A refresh of a member already in the table is not counted,
    /// nor is a JOIN refused for what it advertises.
    pub const fn join_refusals(&self) -> u32 {
        self.join_refusals
    }

    /// How many of [`Self::join_refusals`] the rows kept for members whose changes are untold
    /// made ([`Self::set_member_watch`]): with the members that stand alone the table had room.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    pub const fn join_refusals_held(&self) -> u32 {
        self.join_refusals_held
    }

    /// How many members the table may hold at once. A config that states no cap
    /// ([`MulticastConfig::max_sessions`] `None`) leaves the fixed rows the bound, so a table grows
    /// only to a cap a configuration asked for. A stated cap is held as it is by a table that grows
    /// ([`TableGrowth::GROWS`]) and is the lesser of it and the fixed rows otherwise, which
    /// [`Self::stated_cap_fits`] refuses and [`Self::create`] does not bring up, rather than leave
    /// the table holding fewer than the configuration says.
    pub fn member_cap(&self) -> usize {
        let Some(stated) = self.config.max_sessions else {
            return MAX_PEERS;
        };
        if Grow::GROWS {
            stated
        } else {
            stated.min(MAX_PEERS)
        }
    }

    /// Whether this table can hold the cap its config states: `Err` when the config asks for more
    /// members than the table has fixed rows and the table does not grow, which no host can honour
    /// by any means but a larger build. A config that states no cap, or a table that grows, fits.
    pub fn stated_cap_fits(&self) -> Result<(), MaxSessionsBeyondTable> {
        let Some(stated) = self.config.max_sessions else {
            return Ok(());
        };
        if Grow::GROWS || stated <= MAX_PEERS {
            Ok(())
        } else {
            Err(MaxSessionsBeyondTable {
                stated,
                rows: MAX_PEERS,
            })
        }
    }

    /// zenoh's order of a Join's judgements: whether the Join from `src` is turned away before its
    /// terms are read, because no member holds `src` and the table already holds as many members as
    /// it may ([`Self::member_cap`]). zenoh asks this first and drops the Join whatever it
    /// advertises (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`, ahead of
    /// `if join.version != self.manager.config.version {`). A turned-away Join is counted in
    /// [`Self::join_refusals`], as [`Self::ingest_join_qos`] counts one; zenoh-pico reads the terms
    /// first, so its rule leaves the cap to that call alone. A session that is not running, or a
    /// Join from a member, is not turned away here.
    pub fn turn_away_at_capacity(&mut self, src: SocketAddr) -> bool {
        if !self.running || self.find_by_src(src).is_some() {
            return false;
        }
        let admission = self.admission();
        if admission == Admission::Admits {
            return false;
        }
        self.count_refusal(admission);
        true
    }

    /// A free row for a new member: the first free one, or, when there is none and the table
    /// grows, a row added past the last. `None` when every row of a table that does not grow is
    /// live.
    fn free_row(&mut self) -> Option<usize> {
        if let Some(idx) = self.peers.iter().position(PeerSlot::is_free) {
            return Some(idx);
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
    /// (`crate::multicast_join::judge_join`; that module needs `storage-profile`).
    pub const fn incompatible_joins(&self) -> u32 {
        self.incompatible_joins
    }

    /// Count one JOIN the node's rule refused (see [`Self::incompatible_joins`]).
    pub fn note_incompatible_join(&mut self) {
        self.incompatible_joins = self.incompatible_joins.saturating_add(1);
    }

    /// The DEFAULT-band `ingest_join` (no per-priority QoS advertisement) — the
    /// non-qos entry, delegating to [`Self::ingest_join_qos`] with `None`. The
    /// whole pre-R311y227 surface, the MCU non-qos loop, and the tests use this;
    /// only the qos RX classifier ([`crate::multicast_rx`]) parses a JOIN
    /// `ext_qos` and passes the decoded per-priority next-SNs to `ingest_join_qos`.
    pub fn ingest_join(
        &mut self,
        zid: SessionZid,
        src: SocketAddr,
        baseline: JoinBaseline,
        now_ms: u64,
    ) -> JoinOutcome {
        self.ingest_join_qos(zid, src, baseline, None, now_ms)
    }

    /// R2417 — negotiate and store the protocol PATCH level the peer at `src`
    /// announced on its JOIN (the private `PeerSlot::patch` field, whose own
    /// doc carries both references' citations for it).
    ///
    /// `announced` is the level read off the beacon's extension chain
    /// ([`crate::multicast_join::decode_join_patch`]); what is stored is
    /// `min(CURRENT_PATCH, announced)`, so a peer announcing a level this build
    /// does not implement is read at the level this build does.
    ///
    /// ## Why this is a SECOND call and not a `JoinBaseline` field
    ///
    /// [`JoinBaseline`] is built by
    /// `crate::multicast_join::judge_join` from the DECODED
    /// `Join`, and the SCXML Join codec has no extension awareness at all — the
    /// per-priority QoS advertisement rides `ingest_join_qos` as its own
    /// argument for that same reason (R311y227). The patch level follows the
    /// established seam rather than teaching the base-body validator to read a
    /// trailer it cannot see.
    ///
    /// A `src` with no admitted peer is a NO-OP, which is what makes the call
    /// order at the RX site safe: a JOIN that `judge_join` refused leaves no
    /// slot for this to write into.
    #[cfg(feature = "reassembly")]
    pub fn record_peer_patch(&self, src: SocketAddr, announced: u8) {
        if let Some(idx) = self.find_by_src(src) {
            if let Some(peer) = self.peers.get(idx) {
                peer.rx.read_chains_at(crate::extpatch::negotiate_patch(
                    crate::extpatch::CURRENT_PATCH,
                    announced,
                ));
            }
        }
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

    /// Admit one inbound data Frame from the peer at source address `src`
    /// against its per-channel SN gate (§3.1 `Frame -> per-peer RxDispatch`;
    /// the §2.3 half-window rule, zenoh-pico `_z_multicast_handle_frame`).
    ///
    /// On [`FrameIngest::Admitted`] the channel baseline advances to `sn`
    /// and the caller delivers the frame payload to the application layer.
    /// [`FrameIngest::OutOfOrder`] drops the payload but still refreshes
    /// the lease — pico sets `_received = true` BEFORE its SN gate
    /// (`_z_multicast_handle_frame`), so any frame from a known address is
    /// liveness even when its data is stale. An unknown peer (no JOIN yet)
    /// is not attributed at all.
    pub fn ingest_frame_by_src(
        &self,
        src: SocketAddr,
        reliable: bool,
        frame_sn: u64,
        now_ms: u64,
    ) -> FrameIngest {
        self.ingest_frame_by_src_qos(
            src,
            crate::qos::Priority::DEFAULT,
            reliable,
            frame_sn,
            now_ms,
        )
    }

    /// R311y227 — the priority-carrying twin of [`Self::ingest_frame_by_src`]: the
    /// frame is admitted against the peer's `(priority, channel)` conduit (the
    /// per-priority SN gate a qos peer's per-conduit streams need — zenoh
    /// `peer.priority_rx[priority]`, multicast/rx.rs). `priority` is the frame's
    /// decoded `ext_qos` band ([`crate::multicast_rx`]); DEFAULT (the wrapper's
    /// value, and every non-qos frame's decoded band) selects the single DEFAULT
    /// conduit, byte-identical to the pre-R311y227 2-channel gate. Under a
    /// non-`transport-qos` build `priority` is ignored (one conduit).
    pub fn ingest_frame_by_src_qos(
        &self,
        src: SocketAddr,
        priority: crate::qos::Priority,
        reliable: bool,
        frame_sn: u64,
        now_ms: u64,
    ) -> FrameIngest {
        if !self.running {
            return FrameIngest::SessionNotRunning;
        }
        let Some(idx) = self.find_by_src(src) else {
            return FrameIngest::UnknownPeer;
        };
        let Some(slot) = self.peers.get(idx) else {
            return FrameIngest::UnknownPeer;
        };
        // Liveness before validity (pico `_received = true` precedes the
        // SN gate): any frame from a known address refreshes the lease.
        slot.rx.heard(now_ms);
        if slot
            .rx
            .admit_frame(priority, reliable, sn::from_wire(frame_sn))
            == sn::RxAdmit::Stale
        {
            return FrameIngest::OutOfOrder;
        }
        FrameIngest::Admitted
    }

    /// Admit one inbound transport Fragment from the peer at source address
    /// `src` against its per-channel SN gate (zenoh-pico
    /// `_z_multicast_handle_fragment_inner`: fragments ride the same
    /// per-channel SN ring as data frames — the identical `_z_sn_precedes`
    /// gate advances the identical `_sn_rx_sns` tracker).
    ///
    /// On [`FragmentIngest::Admitted`] the channel baseline advances to
    /// `frame_sn` and the caller feeds the fragment to the reassembly
    /// Router under the returned chain key / ring mask (the chain-internal
    /// consecutiveness gate is the Router's, [`crate::sn::consecutive`] —
    /// pico's `_z_sn_consecutive` dbuf-drop twin). On
    /// [`FragmentIngest::OutOfOrder`] the caller must abort the channel's
    /// in-progress chain (pico clears the dbuf on the rejected channel).
    /// Lease semantics mirror [`ingest_frame_by_src`]: any fragment from a
    /// known address refreshes the lease before the gate.
    ///
    /// [`ingest_frame_by_src`]: MulticastDispatcher::ingest_frame_by_src
    pub fn ingest_fragment_by_src(
        &self,
        src: SocketAddr,
        reliable: bool,
        frame_sn: u64,
        now_ms: u64,
    ) -> FragmentIngest {
        self.ingest_fragment_by_src_qos(
            src,
            crate::qos::Priority::DEFAULT,
            reliable,
            frame_sn,
            now_ms,
        )
    }

    /// R311y227 — the priority-carrying twin of [`Self::ingest_fragment_by_src`]:
    /// a fragment rides the SAME per-`(priority, channel)` conduit SN ring as a
    /// data frame (zenoh-pico `_z_multicast_handle_fragment_inner`), so a qos
    /// peer's fragment chain gates on its own priority conduit. `priority` is the
    /// fragment's decoded `ext_qos`; DEFAULT selects the single DEFAULT conduit
    /// (byte-identical to the pre-R311y227 gate; the reassembly chain key already
    /// keys per priority via the decoded band the caller passes on).
    pub fn ingest_fragment_by_src_qos(
        &self,
        src: SocketAddr,
        priority: crate::qos::Priority,
        reliable: bool,
        frame_sn: u64,
        now_ms: u64,
    ) -> FragmentIngest {
        if !self.running {
            return FragmentIngest::SessionNotRunning;
        }
        let Some(idx) = self.find_by_src(src) else {
            return FragmentIngest::UnknownPeer;
        };
        let Some(slot) = self.peers.get(idx) else {
            return FragmentIngest::UnknownPeer;
        };
        // Liveness before validity (pico `_received = true` precedes the
        // SN gate): any fragment from a known address refreshes the lease.
        slot.rx.heard(now_ms);
        if slot
            .rx
            .admit_frame(priority, reliable, sn::from_wire(frame_sn))
            == sn::RxAdmit::Stale
        {
            return FragmentIngest::OutOfOrder { peer_idx: idx };
        }
        FragmentIngest::Admitted {
            peer_idx: idx,
            sn_mask: slot.rx.gates().ring(),
        }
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

    /// R2848 — the zid the live peer at source address `src` announced in the
    /// JOIN that admitted it, or `None` if no live peer is keyed there. The
    /// identity a received network message is counted under: the wire names
    /// the sender only by its address.
    pub fn peer_zid_by_src(&self, src: SocketAddr) -> Option<&[u8]> {
        let idx = self.find_by_src(src)?;
        self.peers.get(idx)?.rx.zid().map(|zid| zid.as_slice())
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
        self.drop_by_src_evicting(src, reason, |_| {}, on_lost)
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
        on_evict: impl FnOnce(usize),
        on_lost: impl FnOnce(MulticastPeerLost),
    ) -> bool {
        match self.find_by_src(src) {
            Some(idx) => {
                on_evict(idx);
                if let Some(lost) = self.depart(idx, reason) {
                    on_lost(lost);
                }
                true
            }
            None => false,
        }
    }

    /// Let the member in row `idx` go for `reason`: what it declared is held for its retraction,
    /// its address leaves the index, its machine is left Free and it is counted out. One body for
    /// a Close, a JOIN whose terms changed and a lease that ran out, out of line as a departure
    /// is never a sample's path. The caller has aborted the row's chains, and tells the departure
    /// this answers: `None` for a row no member holds, or whose machine owes none.
    #[inline(never)]
    fn depart(&mut self, idx: usize, reason: MulticastPeerLostReason) -> Option<MulticastPeerLost> {
        #[cfg(all(feature = "alloc", feature = "codec-declare"))]
        self.retire_member(idx);
        let peer = self.peers.get_mut(idx)?;
        // The address, and the member the watchers are told went, are read before the eviction
        // clears them.
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        let went = peer.as_member();
        if let Some(src) = peer.src {
            self.by_src.left(&src);
        }
        let lost = peer.evict(reason);
        #[cfg(all(
            feature = "face-departures",
            feature = "alloc",
            target_has_atomic = "ptr"
        ))]
        peer.hold_departure(self.watch.as_ref(), went);
        self.members = self.members.saturating_sub(1);
        lost
    }

    /// Evict every live peer whose hold window
    /// (`last_seen + min(advertised lease, MulticastConfig::lease_ms)`)
    /// has wholly elapsed at `now_ms`, counted from the end of the
    /// millisecond `last_seen` names, driving `peer.lost` (`emit_peer_lost`) +
    /// recycle into only those slots (a recycled slot is Free and cannot
    /// fire a stale lease). R311ks — each peer is held per ITS OWN
    /// JOIN-advertised lease (zenoh-pico evicts against `peer->_lease`,
    /// multicast/lease.c:124), capped by the local config bound. Returns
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
    /// A session that is not running sweeps nothing (see [`Self::is_running`]).
    pub fn sweep_with(
        &mut self,
        now_ms: u64,
        mut on_evict: impl FnMut(usize),
        mut on_lost: impl FnMut(MulticastPeerLost),
    ) -> usize {
        let mut expired = 0usize;
        let mut walk = LapseWalk::new();
        while let Some(departed) = self.sweep_one(now_ms, &mut walk, &mut on_evict) {
            if let Some(lost) = departed {
                on_lost(lost);
            }
            expired = expired.saturating_add(1);
        }
        expired
    }

    /// The next member past the rows `walk` read whose lease lapsed at `now_ms`, let go of as
    /// [`Self::sweep_with`] lets each go, its row handed to `on_evict` first: `Some` of the departure
    /// it answers (`None` inside for a machine that owes none), and `None` once no row past them
    /// lapsed, or the session is not running. Each member the walk passes that stands has its own
    /// lapse kept in `walk` ([`LapseWalk::next_due_ms`]), so the one walk that judges the leases at
    /// their due also reads the next: a member's lease is a peer's, judged at the instant it was
    /// last heard plus the lease it is held to (`PeerRx::lapse_due_ms`), as a link's is. One member
    /// a call, so a host that tells each departure while the table is not held lets each go apart.
    pub fn sweep_one(
        &mut self,
        now_ms: u64,
        walk: &mut LapseWalk,
        on_evict: &mut impl FnMut(usize),
    ) -> Option<Option<MulticastPeerLost>> {
        if !self.running {
            return None;
        }
        let cap = self.config.lease_ms;
        while let Some(slot) = self.peers.get(walk.at) {
            let at = walk.at;
            walk.at = at.saturating_add(1);
            let Some(due_ms) = slot.rx.lapse_due_ms(cap).filter(|_| slot.stands()) else {
                continue;
            };
            if now_ms >= due_ms {
                on_evict(at);
                return Some(self.depart(at, MulticastPeerLostReason::LeaseExpired));
            }
            walk.next_due_ms = walk.next_due_ms.min(due_ms);
        }
        None
    }

    /// The row of the member at `src`: by the index of a table that grows, and by a scan of the
    /// rows of one that does not.
    fn find_by_src(&self, src: SocketAddr) -> Option<usize> {
        if let Some(found) = self.by_src.lookup(&src) {
            if let Some(idx) = found {
                debug_assert!(
                    self.peers
                        .get(idx)
                        .is_some_and(|peer| peer.matches_src(src)),
                    "the index names row {idx} for a member that row does not hold"
                );
            }
            return found;
        }
        self.scan_by_src(src)
    }

    /// The row of the member at `src`, found by walking the rows.
    fn scan_by_src(&self, src: SocketAddr) -> Option<usize> {
        self.peers.iter().position(|p| p.matches_src(src))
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

/// Ingest one decoded multicast `T_MID_FRAGMENT`, shared by the AP drive
/// loop and a future MCU multicast loop (one ingest SSOT).
///
/// Pipeline (zenoh-pico `_z_multicast_handle_fragment_inner` parity):
/// per-peer per-channel SN gate ([`MulticastDispatcher::ingest_fragment_by_src`])
/// -> on out-of-order, abort the channel's chain (pico dbuf clear) -> on
/// admission, feed the reassembly Router under the slot-index chain key;
/// a completed chain re-enters the frame-payload decode
/// ([`reassembled_chain_outcome`]) and fans to `on_event` as a
/// [`DriverLoopOutcome::FramePayload`] `Poll` — the SAME event shape the
/// admitted-Frame arm fans, so one observer routes whole and reassembled
/// messages alike. A terminal non-completion ingest surfaces as
/// [`IterationEvent::ReassemblyDropped`]. An unknown-peer / not-running
/// fragment is dropped silently (pico logs and moves on). Alloc-gated
/// like the observer surface it fans into ([`crate::driver_loop`]).
/// The fragment ingest. A caller that does not read the fragment's QoS band or its ext chain
/// gives `Priority::DEFAULT` and [`FragmentMarkers::NONE`](crate::extfragment::FragmentMarkers::NONE);
/// only the qos RX classifier ([`crate::multicast_rx`]) passes the fragment's decoded band.
///
/// R2417 — an absent marker must read as "this fragment carried none" rather than as a
/// negotiation verdict — the peer's negotiated LEVEL is what decides whether the
/// rules run at all, and that comes from the peer table either way.
#[cfg(all(feature = "reassembly", feature = "alloc"))]
pub fn ingest_multicast_fragment<
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    F,
    Grow: TableGrowth,
    W: WordCell,
    P,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    fragment: GroupFragment<'_>,
    now_ms: u64,
    on_event: &mut F,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
{
    ingest_multicast_fragment_counted(
        &mut TableRef::of(dispatcher),
        reasm,
        fragment,
        now_ms,
        on_event,
        &mut |_: &[u8], _: &crate::network_message::NetworkMessage| {},
    )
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

/// R2848 — [`ingest_multicast_fragment`], also handing each network
/// message of a COMPLETED chain to `count`, with the zid of the peer that sent
/// it. The shared RX dispatch passes its stats recorder through here, so a
/// reassembled message is counted at the same point of the pipeline as a
/// whole Frame's: after the peer's aliases resolve it, before the namespace
/// strip can drop it (see [`count_received_network_messages`]).
#[cfg(all(feature = "reassembly", feature = "alloc"))]
pub(crate) fn ingest_multicast_fragment_counted<
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    F,
    C,
    Grow: TableGrowth,
    W: WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    fragment: GroupFragment<'_>,
    now_ms: u64,
    on_event: &mut F,
    count: &mut C,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
    C: FnMut(&[u8], &crate::network_message::NetworkMessage),
{
    let GroupFragment {
        src,
        reliable,
        sn,
        more,
        priority,
        markers,
        payload,
    } = fragment;
    // R311y227 — a qos peer's oversize frame fragments ride its per-`priority`
    // conduit SN ring (the SAME conduit the whole-frame gate uses); admit against
    // it, and key the reassembly chain by that priority (the Router already keys
    // per `(peer, reliable, priority)`) so two priorities' chains never collide.
    // DEFAULT for a non-qos fragment — byte-identical to the pre-R311y227 gate.
    let (peer_idx, sn_mask) = match dispatcher
        .get()
        .ingest_fragment_by_src_qos(src, priority, reliable, sn, now_ms)
    {
        FragmentIngest::Admitted { peer_idx, sn_mask } => (peer_idx, sn_mask),
        FragmentIngest::OutOfOrder { peer_idx } => {
            // The rejected channel's in-progress chain must never complete
            // from mixed generations (pico clears the dbuf + state on an
            // out-of-order fragment, multicast/rx.c). Abort the SAME
            // `(peer, priority, reliable)` chain the fragment rode.
            reasm.abort_channel(&multicast_chain_key(peer_idx), priority, reliable);
            return;
        }
        FragmentIngest::UnknownPeer | FragmentIngest::SessionNotRunning => return,
    };
    let key = multicast_chain_key(peer_idx);
    // R2417 — arm the chain-boundary rules from THIS PEER's negotiated patch
    // level before the fragment is classified, which is where a multicast plane
    // differs from a unicast one: `crate::drive` writes the settled SESSION
    // value because a unicast session has exactly one peer, while one multicast
    // group multiplexes senders at different levels, so the write is per
    // fragment and its source is the peer table
    // ([`MulticastDispatcher::peer_honours_fragment_markers`]). The observer's
    // own per-direction write (`crate::passive`) is the same shape.
    //
    // Both references gate the identical block on the identical per-peer value
    // (read at the 1.10.0 pin): zenoh
    // `io/zenoh-transport/src/multicast/rx.rs`
    // @ `if peer.patch.has_fragmentation_markers()`, and zenoh-pico
    // `src/transport/multicast/rx.c`
    // @ `_Z_PATCH_HAS_FRAGMENT_MARKERS(entry->common._patch)`.
    reasm.set_fragmentation_markers(dispatcher.get().peer_honours_fragment_markers(peer_idx));
    let mut completed: Option<DriverLoopOutcome> = None;
    // ARCHITECTURE section 9.3 -- lent out of the arena when it can be, as the
    // unicast completion is.
    let ingest_outcome = reasm.ingest_lending(
        ReassemblyFragment {
            peer_key: &key,
            reliable,
            sn,
            more: u8::from(more),
            payload,
            // R311y227 — the fragment's decoded band keys the reassembly chain per
            // `(peer, reliable, priority)`, so a qos peer's two-priority oversize
            // frames reassemble on independent chains. DEFAULT for a non-qos peer.
            priority,
            // R2417 — the `0x2 First` / `0x3 Drop` markers this fragment
            // carried, honoured iff the level armed above says its sender
            // promised them. This clause used to read "multicast carries NO
            // negotiated patch level: a multicast Join advertises no `0x7` ext
            // and there is no per-peer Init exchange to take a `min()` over",
            // and BOTH halves are false at the 1.10.0 pin: the JOIN carries the
            // extension by name in both references -- zenoh
            // `commons/zenoh-protocol/src/transport/join.rs`
            // @ `pub type Patch = zextz64!(0x7, false);` inside `join::ext`,
            // whose comment is "use the same id as Init", and zenoh-pico
            // `include/zenoh-pico/protocol/ext.h` @ `_Z_MSG_EXT_ID_JOIN_PATCH`
            // -- and the beacon IS the per-peer exchange the `min()` runs over.
            // The same clause said upstream's value "comes from the manager
            // config rather than a per-peer negotiation", which is false at the
            // same pin: it is a field of the per-peer record,
            // `io/zenoh-transport/src/multicast/transport.rs`
            // @ `patch: min(PatchType::CURRENT, join.ext_patch)`.
            markers,
        },
        sn_mask,
        now_ms,
        |chain| {
            // R311y227 — the reassembled outcome carries the chain's priority (the
            // same band the fragments rode), surfaced to the delivery outcome just
            // like the whole-frame path. DEFAULT for a non-qos chain.
            completed = Some(reassembled_chain_outcome(reliable, sn, priority, chain));
        },
    );
    // The chain this fragment ended besides its own (a `0x2 First` restart, or
    // an eviction from a full pool), reported before the fragment's own chain is
    // delivered, as it ended first.
    if let Some(displaced) = reasm.displaced_by_last_ingest() {
        on_event(IterationEvent::ReassemblyDropped(
            ReassemblyDropReason::from_displaced(displaced),
        ));
    }
    if let Some(o) = completed {
        // §5.21 router-multicast-faces (I3a) — resolve this peer's aliased Push
        // keyexprs on the REASSEMBLED batch too (per-peer via `src`), symmetric
        // with the whole-Frame seam in `multicast_rx::dispatch_multicast_inbound`
        // so a fragmented aliased push is not silently dropped for lack of
        // attribution. The table was populated by the peer's earlier whole-frame
        // DeclKexpr; here the completed chain carries only the resolvable Push.
        // Runs BEFORE the namespace strip (id-only -> literal, then prefix strip).
        #[cfg(feature = "multicast-declarations")]
        let o = {
            let mut o = o;
            // SAFETY: no hand-out is under way: the chain's records are handed after the table's
            // changes for them are made.
            let table = unsafe { dispatcher.exclusive() };
            table.apply_declared_aliases(src, &mut o);
            // §5.21 router-multicast-faces (sub plane, S1) — ingest a fragmented
            // DeclareSubscriber on the reassembled batch too, symmetric with the
            // whole-Frame seam, so a sub declaration split across fragments still
            // populates the peer's remote-sub table.
            table.apply_declared_subscriptions(src, &o);
            o
        };
        count_received_network_messages(dispatcher.get(), src, &o, count);
        // §5.21 routing-namespace — strip the REASSEMBLED batch (per-peer via
        // `src`) BEFORE the observer fan, symmetric with the whole-Frame seam in
        // `multicast_rx::dispatch_multicast_inbound`. The shadow keeps `o`
        // immutable on the off path (no `unused_mut`); the `ingest_fragment_by_src`
        // borrow already ended at the match above, so `dispatcher` re-borrows free.
        #[cfg(feature = "routing-namespace")]
        let o = {
            let mut o = o;
            // SAFETY: as for the aliases above.
            unsafe { dispatcher.exclusive() }.apply_namespace_ingress(src, &mut o);
            o
        };
        // The host's admission gate over the REASSEMBLED batch, symmetric with the whole-Frame
        // seam in `multicast_rx`: a message split across fragments is judged once, whole.
        #[cfg(feature = "multicast-ingress-gate")]
        let o = {
            let mut o = o;
            dispatcher.get().apply_ingress_gate(&mut o);
            o
        };
        // Open-debt item 913 — the reassembled batch's declarations scoped by member, as the
        // whole-Frame seam's are.
        #[cfg(feature = "codec-declare")]
        let o = {
            let mut o = o;
            dispatcher.get().apply_member_scope(src, &mut o);
            o
        };
        // Item 751 — name the member the reassembled data is from, as the
        // whole-Frame seam in `multicast_rx` does, so the `Poll` is not anonymous.
        if let Some(zid) = dispatcher.get().peer_zid_by_src(src) {
            on_event(IterationEvent::MulticastSource(MulticastPeerId::from_wire(
                zid,
            )));
        }
        on_event(IterationEvent::Poll(&o));
    }
    if let Some(reason) = ReassemblyDropReason::from_ingest(ingest_outcome) {
        on_event(IterationEvent::ReassemblyDropped(reason));
    }
}

/// [`ingest_multicast_fragment_counted`] for a build that lends a group's records: one with no
/// allocator, and a heap build whose every record is lent. The same
/// pipeline (the per-peer, per-channel SN gate, the abort of the channel's chain on an
/// out-of-order fragment, the chain staged under the slot-index key with the peer's
/// negotiated markers armed), with the completed chain READ IN THE SLOT its fragments
/// were staged into and handed over record by record, as a `Frame`'s payload is:
/// ARCHITECTURE section 9.3, the one copy a reassembled message costs is the staging
/// of its fragments. The owned form decodes the chain into an owned batch and fans it
/// as one `FramePayload`; this form has no owned batch to build, so each Push, Request
/// and Response record is lent as
/// [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace), the
/// control kinds likewise (a member's declarations scoped by the member, whose column the record
/// walk is handed),
/// and a chain that carries no record is reported as an empty frame, as an empty `Frame` is.
///
/// A completed chain whose records do not decode is dropped after the records before
/// it were handed over, as the frame walk drops a payload (a multicast peer has no
/// session to tell: the datagram stays unanswered). A build with `transport-stats` counts each
/// record lent against the member that sent it, by the class read off the record, as the owned
/// form counts each message of the chain.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close"
))]
pub(crate) fn ingest_multicast_fragment_in_place<
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    F,
    Grow: TableGrowth,
    W: WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    fragment: GroupFragment<'_>,
    now_ms: u64,
    on_event: &mut F,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))] counted: &mut dyn FnMut(
        &[u8],
        &crate::network_message::RecordClass<'_>,
    ),
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: crate::driver_loop::EventSink + ?Sized,
{
    let GroupFragment {
        src,
        reliable,
        sn,
        more,
        priority,
        markers,
        payload,
    } = fragment;
    let (peer_idx, sn_mask) = match dispatcher
        .get()
        .ingest_fragment_by_src_qos(src, priority, reliable, sn, now_ms)
    {
        FragmentIngest::Admitted { peer_idx, sn_mask } => (peer_idx, sn_mask),
        FragmentIngest::OutOfOrder { peer_idx } => {
            reasm.abort_channel(&multicast_chain_key(peer_idx), priority, reliable);
            return;
        }
        FragmentIngest::UnknownPeer | FragmentIngest::SessionNotRunning => return,
    };
    let key = multicast_chain_key(peer_idx);
    reasm.set_fragmentation_markers(dispatcher.get().peer_honours_fragment_markers(peer_idx));
    // The member the chain is from, copied out of the peer table before the ingest
    // takes the Router: it is named to the observer ahead of the records, as the
    // owned form names it ahead of its `Poll`.
    let member = dispatcher
        .get()
        .peer_zid_by_src(src)
        .map(MulticastPeerId::from_wire);
    #[cfg(all(feature = "alloc", feature = "codec-declare",))]
    let mut scope = dispatcher.get().member_scope(src);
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
        member,
        false,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut count,
    );
    #[cfg(all(feature = "alloc", feature = "codec-declare",))]
    let face = face.with_member(scope.as_deref_mut());
    // The member's declarations and namespace, and its aliases, ask of each record of the chain as
    // of a `Frame`'s.
    #[cfg(feature = "multicast-declarations")]
    let mut ingress = dispatcher.get().member_ingress(src);
    #[cfg(feature = "multicast-declarations")]
    let face = match ingress.as_mut() {
        Some(ingress) => face.with_admission(ingress),
        None => face,
    }
    .with_aliases(dispatcher.get().member_aliases(src));
    // The member's namespace strips each record of the chain, as a `Frame`'s.
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let mut namespace = dispatcher.get().namespace_scope(src);
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let face = match namespace.as_deref_mut() {
        Some(ingress) => face.with_admission(ingress),
        None => face,
    };
    // The records of a completed chain are asked of the gate as a `Frame`'s are.
    #[cfg(feature = "multicast-ingress-gate")]
    let mut gated = GatedSink::new(dispatcher.get().ingress_gate(), on_event);
    #[cfg(feature = "multicast-ingress-gate")]
    let on_event = &mut gated;
    crate::driver_loop::rejoin_fragment(
        reasm,
        ReassemblyFragment {
            peer_key: &key,
            reliable,
            sn,
            more: u8::from(more),
            payload,
            priority,
            markers,
        },
        sn_mask,
        now_ms,
        face,
        on_event,
    );
}

/// R2848 — hand every network message of a delivered batch to `count`, with the
/// zid of the peer at `src` that sent it: the one point both the whole-Frame
/// fan (`multicast_rx`) and the reassembled-chain fan above count at.
///
/// It sits AFTER the peer's alias pass, so a message is classified by the
/// literal key expression its sender meant, and BEFORE the namespace strip,
/// because upstream counts at its transport's hand-up
/// (`io/zenoh-transport/src/multicast/rx.rs` @ `peer.stats.inc_network_message(`)
/// and applies a namespace in the session above it, so a message the strip
/// drops has still been received. A batch from an address no live peer holds
/// is not counted: the admission gates in front of every caller already
/// refuse one, and upstream dispatches only what arrives through a known peer.
///
/// Gated on its one caller's gate: the reassembled-chain ingest above, which decodes a chain owned.
#[cfg(all(feature = "alloc", feature = "reassembly"))]
pub(crate) fn count_received_network_messages<
    const MAX_PEERS: usize,
    C,
    Grow: TableGrowth,
    W: WordCell,
>(
    dispatcher: &MulticastDispatcher<MAX_PEERS, Grow, W>,
    src: SocketAddr,
    outcome: &crate::driver_loop::DriverLoopOutcome,
    count: &mut C,
) where
    C: FnMut(&[u8], &crate::network_message::NetworkMessage),
{
    let crate::driver_loop::DriverLoopOutcome::FramePayload { messages, .. } = outcome else {
        return;
    };
    let Some(zid) = dispatcher.peer_zid_by_src(src) else {
        return;
    };
    for msg in messages {
        count(zid, msg);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    const ZID_A: SessionZid = SessionZid::from_array([0xAA; 16]);
    const ZID_B: SessionZid = SessionZid::from_array([0xBB; 16]);
    const ZID_C: SessionZid = SessionZid::from_array([0xCC; 16]);

    // Distinct peer source addresses (the addr-keyed peer table's primary
    // key); the port distinguishes them on a shared loopback host.
    const SRC_A: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 1);
    const SRC_B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 2);
    const SRC_C: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 3);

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
        running_table::<N, FixedTable>(config)
    }

    /// A running dispatcher of `N` fixed rows that grows past them to the cap `config` states.
    #[cfg(feature = "alloc")]
    fn running_growing<const N: usize>(
        config: MulticastConfig,
    ) -> MulticastDispatcher<N, GrowingTable> {
        running_table::<N, GrowingTable>(config)
    }

    fn running_table<const N: usize, Grow: TableGrowth>(
        config: MulticastConfig,
    ) -> MulticastDispatcher<N, Grow> {
        let mut d = MulticastDispatcher::<N, Grow>::new(config);
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert_eq!(d.session_state(), SessionFsmMulticastState::Running);
        d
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
            whatami: None,
        }
    }

    /// R2859 — the member view is the peer TABLE: who holds a slot, under the
    /// zid and role its latest JOIN announced, keyed by the address its
    /// datagrams come from.
    ///
    /// The middle step is the reason the view reads the table rather than the
    /// arrival and departure events: a JOIN from a known address under a NEW
    /// zid answers `Refreshed` and announces nothing, yet the member at that
    /// address is now someone else. A view built from events would still name
    /// the first peer; this one names the second, with its role. The last step
    /// is the lease sweep, after which the member is gone.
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
            MulticastMember {
                peer: MulticastPeerId::from_wire(&[0xA1]),
                whatami: Some(WhatAmI::Client),
                locator: SRC_A,
            },
            MulticastMember {
                peer: MulticastPeerId::from_wire(&[0xB2, 0xB3]),
                whatami: Some(WhatAmI::Router),
                locator: SRC_B,
            },
        ]));

        assert_eq!(
            d.ingest_join([0xC4].into(), SRC_A, sn0_whatami(WhatAmI::Peer), 1_000),
            JoinOutcome::Refreshed,
            "a new zid at a known address takes the slot and announces nothing"
        );
        assert!(d
            .members()
            .filter(|m| m.locator == SRC_A)
            .eq([MulticastMember {
                peer: MulticastPeerId::from_wire(&[0xC4]),
                whatami: Some(WhatAmI::Peer),
                locator: SRC_A,
            }]));

        // B was last heard at 0, A at 1_000; a sweep past B's lease only.
        d.sweep(5_500);
        assert!(d
            .members()
            .map(|m| m.peer)
            .eq([MulticastPeerId::from_wire(&[0xC4])]));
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
    /// admission that does not raise it (`ingest_join_qos`) or a stop that does not clear it.
    #[test]
    fn the_member_count_follows_every_admission_and_departure() {
        let walked = |d: &MulticastDispatcher<4>| d.members().count();
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        d.ingest_join(ZID_B, SRC_B, sn0(), 0);
        d.ingest_join(ZID_C, SRC_C, sn0(), 0);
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
    #[cfg(all(feature = "routing-namespace", feature = "codec-declare"))]
    #[test]
    fn namespace_ingress_is_per_peer() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;
        use crate::network_message::NetworkMessage;
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use crate::wireexpr_build::literal_wireexpr;
        use alloc::boxed::Box;
        use alloc::vec;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(OwnedNonWildKeyExpr::new("myns").expect("valid namespace"));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);

        let frame = |msg| DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![msg],
            has_ext: false,
            extensions: vec![],
        };
        let decl_sub_other = NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: None,
            extensions: None,
            body: DV::CodecZenohDeclSubscriber(wz_codecs::decl_subscriber::DeclSubscriberOwned {
                header: 0,
                id: 3,
                keyexpr: literal_wireexpr("other/x").unwrap(),
                extensions: None,
            }),
        }));
        let undecl_sub = NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: None,
            extensions: None,
            body: DV::CodecZenohUndeclSubscriber(
                wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                    header: 0,
                    id: 3,
                    extensions: None,
                },
            ),
        }));

        // Peer A's out-of-namespace DeclareSubscriber id=3 -> dropped + blocked
        // in A's per-peer ingress.
        let mut a = frame(decl_sub_other);
        d.apply_namespace_ingress(SRC_A, &mut a);
        let DriverLoopOutcome::FramePayload { messages, .. } = &a else {
            panic!("framepayload")
        };
        assert!(
            messages.is_empty(),
            "A's out-of-namespace declare is dropped"
        );

        // Peer B's UndeclareSubscriber id=3 -> KEPT (B's per-peer ingress has no
        // block for id 3). A single per-session ingress would wrongly drop it.
        let mut b = frame(undecl_sub);
        d.apply_namespace_ingress(SRC_B, &mut b);
        let DriverLoopOutcome::FramePayload { messages, .. } = &b else {
            panic!("framepayload")
        };
        assert_eq!(
            messages.len(),
            1,
            "B's undeclare survives — per-peer ingress isolation"
        );
    }

    /// R311y107 §5.21 routing-namespace — `apply_namespace_ingress` is a
    /// pass-through when no namespace is installed (the off path): even an
    /// out-of-namespace keyexpr survives unstripped, so a non-namespaced
    /// multicast session is byte-for-byte the pre-R311y107 behaviour.
    #[cfg(all(feature = "routing-namespace", feature = "codec-push"))]
    #[test]
    fn namespace_ingress_noop_when_unset() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::network_message::NetworkMessage;
        use alloc::boxed::Box;
        use alloc::vec;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let mut o = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![NetworkMessage::Push(Box::new(
                crate::push_build::build_push_literal("other/x", b"v").unwrap(),
            ))],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_namespace_ingress(SRC_A, &mut o);
        let DriverLoopOutcome::FramePayload { messages, .. } = &o else {
            panic!("framepayload")
        };
        assert_eq!(
            messages.len(),
            1,
            "no namespace installed -> no strip, no drop"
        );
    }

    /// An installed ingress gate drops exactly the messages it refuses from an inbound batch,
    /// keeps the rest IN ORDER, and leaves an outcome that carries no application message
    /// alone.
    #[cfg(all(feature = "multicast-ingress-gate", feature = "codec-push"))]
    #[test]
    fn ingress_gate_drops_the_refused_messages_and_keeps_the_rest_in_order() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::network_message::NetworkMessage;
        use alloc::boxed::Box;
        use alloc::vec;

        let push = |key: &str| {
            NetworkMessage::Push(Box::new(
                crate::push_build::build_push_literal(key, b"v").unwrap(),
            ))
        };
        // A literal key: id 0 and the whole key as the suffix.
        fn key_of(m: &NetworkMessage) -> alloc::string::String {
            match m {
                NetworkMessage::Push(p) => crate::wireexpr_resolve::id_and_suffix(&p.keyexpr.body)
                    .1
                    .unwrap_or_default()
                    .into(),
                _ => alloc::string::String::new(),
            }
        }
        let keys = |o: &DriverLoopOutcome| -> alloc::vec::Vec<alloc::string::String> {
            let DriverLoopOutcome::FramePayload { messages, .. } = o else {
                panic!("a frame payload")
            };
            messages.iter().map(key_of).collect()
        };
        let frame = |messages| DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages,
            has_ext: false,
            extensions: vec![],
        };

        let mut d = running_dispatcher::<4>(5_000);

        // No gate installed: nothing is dropped.
        let mut open = frame(vec![push("a/1"), push("secret/2"), push("a/3")]);
        d.apply_ingress_gate(&mut open);
        assert_eq!(keys(&open), ["a/1", "secret/2", "a/3"]);

        // A gate that refuses `secret/**` removes that one and keeps the order of the others.
        d.set_ingress_gate(Some(Box::new(|facts: &crate::judged::JudgedFacts<'_>| {
            !matches!(
                facts.key(),
                Some(crate::judged::JudgedKey::Wire { suffix: Some(key), .. })
                    if key.starts_with("secret/")
            )
        })));
        let mut gated = frame(vec![push("a/1"), push("secret/2"), push("a/3")]);
        d.apply_ingress_gate(&mut gated);
        assert_eq!(keys(&gated), ["a/1", "a/3"]);

        // An outcome that is not a frame payload is not touched.
        let mut other = DriverLoopOutcome::SideEffectOnly;
        d.apply_ingress_gate(&mut other);
        assert!(matches!(other, DriverLoopOutcome::SideEffectOnly));

        // Removing the gate restores the pass-through.
        d.set_ingress_gate(None);
        let mut open_again = frame(vec![push("secret/2")]);
        d.apply_ingress_gate(&mut open_again);
        assert_eq!(keys(&open_again), ["secret/2"]);
    }

    /// R311y107 §5.21 routing-namespace — the per-peer ingress state is CLEARED
    /// when a slot recycles (`evict()` resets `namespace_ingress` to `None`), so a
    /// new peer admitted into a recycled slot starts with empty blocked-id state.
    /// This GUARDS the load-bearing reset the per-peer design depends on: drop the
    /// reset and a recycled slot index inherits a dead peer's `blocked_*` set,
    /// silently dropping a fresh peer's valid same-id undeclare.
    #[cfg(all(feature = "routing-namespace", feature = "codec-declare"))]
    #[test]
    fn namespace_ingress_cleared_on_slot_recycle() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;
        use crate::network_message::NetworkMessage;
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use crate::wireexpr_build::literal_wireexpr;
        use alloc::boxed::Box;
        use alloc::vec;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(OwnedNonWildKeyExpr::new("myns").expect("valid namespace"));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Peer A blocks id=3 (an out-of-namespace DeclareSubscriber) in its ingress.
        let mut a = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: None,
                extensions: None,
                body: DV::CodecZenohDeclSubscriber(
                    wz_codecs::decl_subscriber::DeclSubscriberOwned {
                        header: 0,
                        id: 3,
                        keyexpr: literal_wireexpr("other/x").unwrap(),
                        extensions: None,
                    },
                ),
            }))],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_namespace_ingress(SRC_A, &mut a);

        // Evict A (Close) -> the slot recycles, namespace_ingress reset to None.
        assert!(d.close_by_src(SRC_A));
        // A NEW peer reuses the recycled (lowest-free) slot — peer A's old slot.
        assert_eq!(d.ingest_join(ZID_C, SRC_C, sn0(), 0), JoinOutcome::Admitted);

        // The new peer's UndeclareSubscriber id=3 must SURVIVE: the recycled slot
        // carries no inherited block from the dead peer A. (A stale, un-reset
        // ingress would consume A's block and wrongly drop this -> len 0.)
        let mut c = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: None,
                extensions: None,
                body: DV::CodecZenohUndeclSubscriber(
                    wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                        header: 0,
                        id: 3,
                        extensions: None,
                    },
                ),
            }))],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_namespace_ingress(SRC_C, &mut c);
        let DriverLoopOutcome::FramePayload { messages, .. } = &c else {
            panic!("framepayload")
        };
        assert_eq!(
            messages.len(),
            1,
            "recycled slot has no inherited block -> the new peer's undeclare survives"
        );
    }

    /// R311y107b — a FramePayload carrying one out-of-namespace DeclareSubscriber
    /// `id` (blocks `id` in the per-peer ingress when stripped against a
    /// namespace it does not match).
    #[cfg(all(feature = "routing-namespace", feature = "codec-declare"))]
    fn ns_decl_sub_frame(keyexpr: &str, id: u64) -> crate::driver_loop::DriverLoopOutcome {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        use alloc::vec;
        crate::driver_loop::DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![crate::network_message::NetworkMessage::Declare(Box::new(
                DeclareOwned {
                    header: 0,
                    interest_id: None,
                    extensions: None,
                    body: DV::CodecZenohDeclSubscriber(
                        wz_codecs::decl_subscriber::DeclSubscriberOwned {
                            header: 0,
                            id,
                            keyexpr: crate::wireexpr_build::literal_wireexpr(keyexpr).unwrap(),
                            extensions: None,
                        },
                    ),
                },
            ))],
            has_ext: false,
            extensions: vec![],
        }
    }

    /// R311y107b — a FramePayload carrying one id-only UndeclareSubscriber `id`
    /// (dropped iff `id` is still blocked in the per-peer ingress).
    #[cfg(all(feature = "routing-namespace", feature = "codec-declare"))]
    fn ns_undecl_sub_frame(id: u64) -> crate::driver_loop::DriverLoopOutcome {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        use alloc::vec;
        crate::driver_loop::DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![crate::network_message::NetworkMessage::Declare(Box::new(
                DeclareOwned {
                    header: 0,
                    interest_id: None,
                    extensions: None,
                    body: DV::CodecZenohUndeclSubscriber(
                        wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                            header: 0,
                            id,
                            extensions: None,
                        },
                    ),
                },
            ))],
            has_ext: false,
            extensions: vec![],
        }
    }

    /// R311y107b §5.21 routing-namespace — a re-JOIN to a KNOWN address with a
    /// DIFFERENT zid (a new peer reusing the slot before the old peer's lease
    /// expired) clears the per-peer namespace correlation, so the new peer does
    /// not inherit the dead peer's blocked-ids — the IN-PLACE twin of the
    /// evict()-recycle reset (the lifecycle gap the R311y107 session review
    /// found: SN state is JOIN-reset by seed_from_join, the namespace correlation
    /// was not). Without it the new peer's same-id undeclare is wrongly dropped.
    #[cfg(all(feature = "routing-namespace", feature = "codec-declare"))]
    #[test]
    fn namespace_ingress_reset_on_rejoin_with_new_zid() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(OwnedNonWildKeyExpr::new("myns").expect("valid namespace"));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Old peer A blocks id=3 (an out-of-namespace declare).
        let mut a = ns_decl_sub_frame("other/x", 3);
        d.apply_namespace_ingress(SRC_A, &mut a);
        // A NEW peer (DIFFERENT zid) re-JOINs the SAME address before A's lease
        // expired -> the known-address branch must reset namespace_ingress.
        assert_eq!(
            d.ingest_join(ZID_B, SRC_A, sn0(), 0),
            JoinOutcome::Refreshed
        );
        // The new peer's UndeclareSubscriber id=3 must SURVIVE (no inherited block).
        let mut b = ns_undecl_sub_frame(3);
        d.apply_namespace_ingress(SRC_A, &mut b);
        let DriverLoopOutcome::FramePayload { messages, .. } = &b else {
            panic!("framepayload")
        };
        assert_eq!(
            messages.len(),
            1,
            "new-zid re-JOIN clears the dead peer's block -> the undeclare survives"
        );
    }

    /// R311y107b §5.21 routing-namespace — a SAME-zid re-JOIN (the periodic JOIN
    /// beacon of a LIVE peer) KEEPS the correlation, so a legitimate in-flight
    /// block is NOT discarded — the inverse bug an UNCONDITIONAL wipe would cause
    /// (leaking a phantom undeclare). The reset is conditional on a zid change.
    #[cfg(all(feature = "routing-namespace", feature = "codec-declare"))]
    #[test]
    fn namespace_ingress_kept_on_rejoin_same_zid() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;

        let mut d = running_dispatcher::<4>(5_000);
        d.set_namespace(OwnedNonWildKeyExpr::new("myns").expect("valid namespace"));
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let mut a = ns_decl_sub_frame("other/x", 3);
        d.apply_namespace_ingress(SRC_A, &mut a);
        // The SAME peer (same zid) re-JOINs (periodic beacon) -> correlation kept.
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::Refreshed
        );
        // The live peer's own UndeclareSubscriber id=3 is STILL correlated + dropped
        // (its block is legitimately in-flight; an unconditional wipe would leak it).
        let mut a2 = ns_undecl_sub_frame(3);
        d.apply_namespace_ingress(SRC_A, &mut a2);
        let DriverLoopOutcome::FramePayload { messages, .. } = &a2 else {
            panic!("framepayload")
        };
        assert_eq!(
            messages.len(),
            0,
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

    /// A row kept for a member that went counts against the cap: a new member is turned away, in
    /// either order of judgement, while it fills the cap, and admitted once its changes are told
    /// and the row is let go of; a member that stands is refreshed whatever the rows keep. Turned
    /// red by an admission that counts the members that stand alone (`Self::departures_held`).
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    #[test]
    fn the_rows_kept_for_departures_count_against_the_cap() {
        let plane = watched_plane();
        let mut d = running_with::<4>(MulticastConfig::new(5_000).with_max_sessions(Some(2)));
        // SAFETY: the plane outlives the dispatcher, which this thread alone steps and reads.
        d.set_member_watch(Some(unsafe { MemberWatch::of(&*plane) }));
        let src_x = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 9);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(
            d.ingest_join(SessionZid::from_array([0x99; 16]), src_x, sn0(), 0),
            JoinOutcome::Admitted
        );
        assert!(d.close_by_src(src_x));
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, sn0(), 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull),
            "one member and one row kept fill a cap of two"
        );
        assert!(
            d.turn_away_at_capacity(SRC_B),
            "turned away before its terms"
        );
        assert!(
            !d.turn_away_at_capacity(SRC_A),
            "a member is not turned away"
        );
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, sn0(), 1),
            JoinOutcome::Refreshed
        );
        assert_eq!(
            (d.join_refusals(), d.join_refusals_held()),
            (2, 2),
            "both turned away by the row kept"
        );
        while d.take_untold().is_some() {}
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 2), JoinOutcome::Admitted);
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 3),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!(
            (d.join_refusals(), d.join_refusals_held()),
            (3, 2),
            "a table its standing members fill is no refusal of a row kept"
        );
    }

    /// The members are read in the order they came, which no row's place keeps: a member that
    /// comes after one left takes the row that one left, first in the table and last in the
    /// order. The CONTROL is the table's own order, which reads it first. Turned red by a read in
    /// the table's order, or an admission that takes no place in the order (`PeerSlot::admitted`).
    #[test]
    fn the_members_are_read_in_the_order_they_came() {
        let mut d = running_dispatcher::<4>(5_000);
        for (zid, src) in [(ZID_A, SRC_A), (ZID_B, SRC_B), (ZID_C, SRC_C)] {
            assert_eq!(d.ingest_join(zid, src, sn0(), 0), JoinOutcome::Admitted);
        }
        assert!(d.close_by_src(SRC_A));
        let src_d = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 4);
        assert_eq!(
            d.ingest_join(SessionZid::from_array([0xDD; 16]), src_d, sn0(), 1),
            JoinOutcome::Admitted
        );
        let table: std::vec::Vec<SocketAddr> = d.members().map(|m| m.locator).collect();
        assert_eq!(
            table,
            [src_d, SRC_B, SRC_C],
            "CONTROL: the row A left is the first"
        );
        let came: std::vec::Vec<SocketAddr> = d.members_in_arrival().map(|m| m.locator).collect();
        assert_eq!(came, [SRC_B, SRC_C, src_d]);
    }

    /// The arrival cursor answers the row of the least admission past the one it is given, and none
    /// past the last: the one body every reader of the order calls. The CONTROL is the first read,
    /// from no admission. Turned red by a cursor that answers an admission at or before the one
    /// given, or the greatest past it (`MulticastDispatcher::next_in_arrival`).
    #[test]
    fn the_arrival_cursor_answers_the_least_admission_past_the_one_given() {
        let mut d = running_dispatcher::<4>(5_000);
        for (zid, src) in [(ZID_A, SRC_A), (ZID_B, SRC_B), (ZID_C, SRC_C)] {
            assert_eq!(d.ingest_join(zid, src, sn0(), 0), JoinOutcome::Admitted);
        }
        let (first, a) = d
            .next_in_arrival(None, false)
            .map(|peer| (peer.src, peer.admitted))
            .expect("CONTROL: a member came first");
        assert_eq!(first, Some(SRC_A), "CONTROL: A came first");
        assert_eq!(
            d.next_in_arrival(Some(a), false).and_then(|peer| peer.src),
            Some(SRC_B),
            "B came next, not C"
        );
        assert!(d.close_by_src(SRC_B));
        let (after, c) = d
            .next_in_arrival(Some(a), false)
            .map(|peer| (peer.src, peer.admitted))
            .expect("C stands past A");
        assert_eq!(after, Some(SRC_C), "B left, so C is next");
        assert!(
            d.next_in_arrival(Some(c), false).is_none(),
            "none past the last"
        );
    }

    /// A plane watched by a sink that does nothing: what makes a member's change worth holding.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    fn watched_plane(
    ) -> alloc::boxed::Box<crate::face_plane::FacePlane<crate::plane_lock::StdLocks>> {
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        let plane =
            crate::plane_lock::boxed_at(|at| unsafe { crate::face_plane::FacePlane::init_at(at) });
        let sink = crate::face::FaceRowSink::of_arc(alloc::sync::Arc::new(
            |_: FaceEventKind, _: &crate::face::NumberedRow| {},
        ));
        assert!(plane.watch(sink).is_ok());
        plane
    }

    /// A fresh announcer's JOIN of a known role, which a member's row is reported by.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    fn peer_join(whatami: WhatAmI) -> JoinBaseline {
        JoinBaseline {
            whatami: Some(whatami),
            ..sn0()
        }
    }

    /// A member that goes while it is watched keeps its row until its departure is told: the row
    /// is no other member's, the admission counts it as a row held, the watchers' history reads
    /// the member as it went, and once the departure is taken out the row is free for the next.
    /// The CONTROL is a table nothing watches, whose row is free at once. Turned red by an
    /// eviction that frees a row whose departure is untold (`PeerSlot::hold_departure`), an
    /// admission that does not count it (`Self::departures_held`), or a take that keeps the row.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    #[test]
    fn a_gone_members_row_is_kept_until_its_departure_is_told() {
        let config = MulticastConfig::new(5_000).with_max_sessions(Some(2));
        let mut control = running_with::<4>(config);
        assert_eq!(
            control.ingest_join(ZID_A, SRC_A, peer_join(WhatAmI::Peer), 0),
            JoinOutcome::Admitted
        );
        assert!(control.close_by_src(SRC_A));
        assert_eq!(control.first_untold(), None, "CONTROL: nothing watches");
        assert_eq!(
            control.ingest_join(ZID_B, SRC_B, sn0(), 1),
            JoinOutcome::Admitted
        );
        assert_eq!(
            control.ingest_join(ZID_C, SRC_C, sn0(), 1),
            JoinOutcome::Admitted
        );

        let plane = watched_plane();
        let mut d = running_with::<4>(config);
        // SAFETY: the plane outlives the dispatcher, which this thread alone steps and reads.
        d.set_member_watch(Some(unsafe { MemberWatch::of(&*plane) }));
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, peer_join(WhatAmI::Peer), 0),
            JoinOutcome::Admitted
        );
        let a = d.members().next().expect("A stands");
        assert_eq!(d.take_untold(), Some((FaceEventKind::Up, a)), "its arrival");
        assert!(d.close_by_src(SRC_A));
        assert_eq!(d.members().count(), 0, "A no longer stands");
        let mut at = 0;
        assert_eq!(d.announced_member(&mut at), Some(a), "announced as it went");
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 1), JoinOutcome::Admitted);
        assert_eq!(
            d.ingest_join(ZID_C, SRC_C, sn0(), 1),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull),
            "B and the row A keeps fill a cap of two"
        );
        assert_eq!(d.join_refusals_held(), 1);
        let b = d.members().next().expect("B stands");
        assert_eq!(
            d.take_untold(),
            Some((FaceEventKind::Down, a)),
            "A went first"
        );
        assert_eq!(d.take_untold(), Some((FaceEventKind::Up, b)));
        assert_eq!(d.take_untold(), None);
        assert_eq!(d.ingest_join(ZID_C, SRC_C, sn0(), 2), JoinOutcome::Admitted);
    }

    /// A table renewed for its group's next session keeps the departures its last session held:
    /// the members that stood when the session stopped are gone, each departure untold until it
    /// is taken, and a member of the next session reads after them. The CONTROL is the table
    /// before the stop, which holds no change untold. Turned red by a release that frees the rows
    /// of the members it lets go (`PeerSlot::departure_kept`), or a renewal that builds the rows
    /// anew (`MulticastDispatcher::renew`).
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    #[test]
    fn a_renewed_table_keeps_the_departures_its_last_session_held() {
        let plane = watched_plane();
        let mut d = running_dispatcher::<4>(5_000);
        // SAFETY: the plane outlives the dispatcher, which this thread alone steps and reads.
        d.set_member_watch(Some(unsafe { MemberWatch::of(&*plane) }));
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, peer_join(WhatAmI::Peer), 0),
            JoinOutcome::Admitted
        );
        let a = d.members().next().expect("A stands");
        assert_eq!(d.take_untold(), Some((FaceEventKind::Up, a)));
        assert_eq!(d.first_untold(), None, "CONTROL: everything told");

        assert_eq!(d.stop(), RELEASE_LINK);
        d.renew(MulticastConfig::new(5_000));
        assert!(!d.is_running());
        assert_eq!(d.create(), OPEN_LINK, "the renewed session comes up");
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert!(d.first_untold().is_some(), "A's departure is held");
        assert_eq!(
            d.ingest_join(ZID_B, SRC_B, peer_join(WhatAmI::Peer), 1),
            JoinOutcome::Admitted
        );
        let mut at = 1;
        assert_eq!(
            d.announced_member(&mut at),
            None,
            "only A was announced, and B's arrival is untold"
        );
        assert_eq!(d.take_untold(), Some((FaceEventKind::Down, a)));
        let b = d.members_in_arrival().next().expect("B stands");
        assert_eq!(d.take_untold(), Some((FaceEventKind::Up, b)));
        assert_eq!(d.members_in_arrival().count(), 1);
    }

    /// One walk at the members' lease due lets go of the member whose lease lapsed and reads the
    /// first lapse of those left, as a link's lease is judged at the instant its peer was last heard
    /// plus the lease: a member heard since lapses later, and the walk's due is its. The CONTROL is
    /// the walk before any lapse, which lets no member go and reads the first lapse of all. Turned
    /// red by a walk that keeps no due of the members it passes, or judges a member before its own
    /// lapse (`MulticastDispatcher::sweep_one`).
    #[test]
    fn one_walk_at_the_lease_due_lets_the_lapsed_go_and_reads_the_next_lapse() {
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        assert!(d.refresh_by_src(SRC_B, 3_000), "B heard later");
        let mut walk = LapseWalk::new();
        assert!(
            d.sweep_one(4_000, &mut walk, &mut |_| {}).is_none(),
            "CONTROL: nothing lapsed"
        );
        assert_eq!(
            walk.next_due_ms(),
            5_001,
            "A lapses first, a whole lease after it was heard"
        );
        let mut walk = LapseWalk::new();
        let mut evicted = std::vec::Vec::new();
        let lost = d.sweep_one(5_001, &mut walk, &mut |at| evicted.push(at));
        assert!(matches!(lost, Some(Some(ref lost)) if lost.peer.as_slice() == ZID_A.as_slice()));
        assert!(d
            .sweep_one(5_001, &mut walk, &mut |at| evicted.push(at))
            .is_none());
        assert_eq!(evicted.len(), 1, "A's row alone handed over");
        assert_eq!(walk.next_due_ms(), 8_001, "B, heard at 3,000, lapses next");
        assert_eq!(d.active_peers(), 1);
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

    /// zenoh's order: a Join from an address no member holds meets the cap before its terms are
    /// read, and is counted as a refusal; a member's Join, or any Join while the session is not
    /// running, is not turned away there.
    #[test]
    fn a_new_member_is_turned_away_at_the_cap_before_its_terms() {
        let mut d =
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).with_max_sessions(Some(1)));
        assert!(
            !d.turn_away_at_capacity(SRC_A),
            "an Idle session admits nothing to refuse"
        );
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        assert!(!d.turn_away_at_capacity(SRC_A), "an empty table has room");
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert!(
            !d.turn_away_at_capacity(SRC_A),
            "a member's beacon is a refresh"
        );
        assert!(
            d.turn_away_at_capacity(SRC_B),
            "the table holds its one member"
        );
        assert_eq!(d.join_refusals(), 1);
        assert_eq!(d.active_peers(), 1);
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
        let pool: [SocketAddr; 10] = core::array::from_fn(|n| member_src(n as u16));
        let mut seed: u64 = 0x5eed_0fab_cd01;
        let mut draw = |bound: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % bound
        };
        for round in 0..8 {
            let mut d =
                running_growing::<2>(MulticastConfig::new(5_000).with_max_sessions(Some(6)));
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
                        d.scan_by_src(src),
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
        // Peer A last seen at t=0 -> lease deadline 5_000.
        d.ingest_join(ZID_A, SRC_A, sn0(), 0);
        // Peer B last seen at t=4_000 -> lease deadline 9_000.
        d.ingest_join(ZID_B, SRC_B, sn0(), 4_000);
        // Sweep at t=6_000: only A (deadline 5_000) expires.
        assert_eq!(d.sweep(6_000), 1);
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_state(&ZID_B), Some(MulticastPeerState::Active));
        // Sweep at t=10_000: B (deadline 9_000) expires too.
        assert_eq!(d.sweep(10_000), 1);
        assert_eq!(d.active_peers(), 0);
    }

    /// R311ks — each peer is held for the lease ITS OWN JOIN advertised
    /// (zenoh-pico `entry->_lease`, multicast/rx.c:393; evicted against
    /// it, lease.c:124): two peers admitted at the same instant expire at
    /// different deadlines.
    #[test]
    fn sweep_holds_each_peer_per_its_advertised_lease() {
        let mut d = running_dispatcher::<4>(10_000); // cap above both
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

    /// R311ks — the local config bound caps the hold window: a peer
    /// advertising an absurd lease (u64::MAX) cannot pin its bounded
    /// pool slot past the cap (the deadline-model equivalent of pico's
    /// group-min sweep cadence).
    #[test]
    fn sweep_caps_advertised_lease_at_local_bound() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(
            ZID_A,
            SRC_A,
            JoinBaseline {
                lease_ms: u64::MAX,
                ..sn0()
            },
            0,
        );
        assert_eq!(d.sweep(5_000), 0, "inside the cap");
        assert_eq!(d.sweep(5_001), 1, "cap bounds the hold");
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
        assert_eq!(d.sweep(4_000), 0);
        assert_eq!(d.sweep(9_001), 1);
    }

    /// A peer heard anywhere in the millisecond a reading names is held a whole lease after the
    /// latest instant of that millisecond: no sweep evicts it at a reading that can be less than a
    /// lease after it was heard. Turned red by a sweep that counts the window from the reading
    /// itself, which evicts at `last_seen + window`.
    #[test]
    fn sweep_never_evicts_before_the_lease_has_passed_since_the_peer_was_heard() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 2_000);
        // The reading 7_000 is made from 7.000 ms on; the peer may have been heard at 2.999.
        assert_eq!(d.sweep(7_000), 0, "a reading of last_seen + lease is held");
        assert_eq!(d.peer_state(&ZID_A), Some(MulticastPeerState::Active));
        assert_eq!(
            d.sweep(7_001),
            1,
            "the next reading is past the whole lease"
        );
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

    // ── A1a — per-peer Frame SN admission (§3.1 Frame -> per-peer
    //    RxDispatch; zenoh-pico _z_multicast_handle_frame parity) ──

    /// A frame from an address that never JOINed is dropped (zenoh-pico
    /// "Dropping _Z_FRAME from unknown peer").
    #[test]
    fn frame_from_unknown_peer_is_dropped() {
        let d = running_dispatcher::<4>(5_000);
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 0),
            FrameIngest::UnknownPeer
        );
    }

    /// A frame while the session is not Running is not admitted (mirror
    /// of the JOIN guard).
    #[test]
    fn frame_refused_when_session_not_running() {
        let d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 0),
            FrameIngest::SessionNotRunning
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
            whatami: None,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 42, 10),
            FrameIngest::Admitted
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 42, 20),
            FrameIngest::OutOfOrder,
            "duplicate SN must be stale"
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 43, 30),
            FrameIngest::Admitted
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
            whatami: None,
        };
        d.ingest_join(ZID_A, SRC_A, baseline, 0);
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 10, 1),
            FrameIngest::Admitted
        );
        // The best-effort channel still expects 100 — the reliable advance
        // did not touch it.
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, false, 10, 2),
            FrameIngest::OutOfOrder
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, false, 100, 3),
            FrameIngest::Admitted
        );
    }

    /// A stale (backward / replayed) frame is dropped but STILL refreshes
    /// the peer's lease — pico marks `_received = true` before its SN
    /// gate, so liveness is independent of data validity.
    #[test]
    fn out_of_order_frame_still_refreshes_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // lease deadline 5_000
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 100),
            FrameIngest::Admitted
        );
        // Replay of SN 0 at t=4_900: payload dropped, lease refreshed
        // (deadline now 9_900).
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 4_900),
            FrameIngest::OutOfOrder
        );
        assert_eq!(d.sweep(5_200), 0, "stale frame is still liveness");
        assert_eq!(d.sweep(10_000), 1, "lease from the replay then lapses");
    }

    /// An admitted frame refreshes the peer's lease (any inbound message
    /// is liveness, §3.2 Active).
    #[test]
    fn admitted_frame_refreshes_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // deadline 5_000
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 4_000),
            FrameIngest::Admitted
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
            whatami: None,
        };
        d.ingest_join(ZID_A, SRC_A, baseline, 0);
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 1),
            FrameIngest::Admitted
        );
        // Distance 64 > half(63): dropped.
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 64, 2),
            FrameIngest::OutOfOrder
        );
        // Distance 63 = half: admitted (gap-tolerant within the window).
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 63, 3),
            FrameIngest::Admitted
        );
        // Wrap across the ring seam: 63 -> 1 is distance 66 (stale), but a
        // re-JOIN re-seeds the baseline and recovers the stream.
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 1, 4),
            FrameIngest::OutOfOrder
        );
        let rejoin = JoinBaseline {
            sn_res: 0x00,
            next_sn_reliable: 1,
            next_sn_best_effort: 0,
            lease_ms: 5_000,
            whatami: None,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, rejoin, 5),
            JoinOutcome::Refreshed
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 1, 6),
            FrameIngest::Admitted,
            "a refresh JOIN re-seeds the SN baseline (pico re-copies _sn_rx_sns)"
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
            d.ingest_fragment_by_src(SRC_A, true, 0, 0),
            FragmentIngest::UnknownPeer
        );
    }

    /// A fragment while the session is not Running is not admitted.
    #[test]
    fn fragment_refused_when_session_not_running() {
        let d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert_eq!(
            d.ingest_fragment_by_src(SRC_A, true, 0, 0),
            FragmentIngest::SessionNotRunning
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
            whatami: None,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        let admitted = d.ingest_fragment_by_src(SRC_A, true, 42, 10);
        assert!(
            matches!(admitted, FragmentIngest::Admitted { sn_mask, .. }
                if sn_mask == sn::mask_from_res(0x02)),
            "first fragment at the advertised next_sn is admitted with the peer ring mask"
        );
        assert!(
            matches!(
                d.ingest_fragment_by_src(SRC_A, true, 42, 20),
                FragmentIngest::OutOfOrder { .. }
            ),
            "duplicate fragment SN must be stale"
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 43, 30),
            FrameIngest::Admitted,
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
            whatami: None,
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, baseline, 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0x7F, 10),
            FrameIngest::Admitted
        );
        assert!(
            matches!(
                d.ingest_fragment_by_src(SRC_A, true, 0, 20),
                FragmentIngest::Admitted { sn_mask, .. } if sn_mask == sn::mask_from_res(0x00)
            ),
            "the fragment past the seam of the JOIN's ring, under that ring"
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 30),
            FrameIngest::OutOfOrder,
            "a duplicate is stale"
        );
        let rejoin = JoinBaseline {
            next_sn_reliable: 0,
            ..baseline
        };
        assert_eq!(
            d.ingest_join(ZID_A, SRC_A, rejoin, 40),
            JoinOutcome::Refreshed
        );
        assert_eq!(
            d.ingest_frame_by_src(SRC_A, true, 0, 50),
            FrameIngest::Admitted,
            "the re-JOIN's seed makes the refused frame the next one"
        );
    }

    /// A stale fragment is dropped but STILL refreshes the peer's lease
    /// (pico `_received = true` precedes the SN gate — liveness is
    /// independent of data validity, same as the frame gate).
    #[test]
    fn out_of_order_fragment_still_refreshes_lease() {
        let mut d = running_dispatcher::<4>(5_000);
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // lease deadline 5_000
        assert!(matches!(
            d.ingest_fragment_by_src(SRC_A, true, 0, 100),
            FragmentIngest::Admitted { .. }
        ));
        // Replay at t=4_900: dropped, lease refreshed (deadline 9_900).
        assert!(matches!(
            d.ingest_fragment_by_src(SRC_A, true, 0, 4_900),
            FragmentIngest::OutOfOrder { .. }
        ));
        assert_eq!(d.sweep(5_200), 0, "stale fragment is still liveness");
        assert_eq!(d.sweep(10_000), 1, "lease from the replay then lapses");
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
            whatami: None,
        };
        d.ingest_join(ZID_A, SRC_A, baseline, 0);
        assert!(matches!(
            d.ingest_fragment_by_src(SRC_A, true, 10, 1),
            FragmentIngest::Admitted { .. }
        ));
        assert!(matches!(
            d.ingest_fragment_by_src(SRC_A, false, 10, 2),
            FragmentIngest::OutOfOrder { .. }
        ));
        assert!(matches!(
            d.ingest_fragment_by_src(SRC_A, false, 100, 3),
            FragmentIngest::Admitted { .. }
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
        d.ingest_join(ZID_A, SRC_A, sn0(), 0); // slot 0, deadline 5_000
        d.ingest_join(ZID_B, SRC_B, sn0(), 4_000); // slot 1, deadline 9_000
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
            |idx| evicted.push(idx),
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
            |idx| evicted.push(idx),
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
            |_| {},
            |lost| departed.push(lost),
        ));
        assert_eq!(d.active_peers(), 1);
        assert_eq!(d.peer_index_by_src(SRC_B), None);

        // C was heard at 1_000 under a lease of 5_000.
        assert_eq!(d.sweep_with(6_001, |_| {}, |lost| departed.push(lost)), 1);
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

    // ── ingest_multicast_fragment — the shared multicast fragment-RX
    //    pipeline (SN gate -> chain key -> reassembly -> re-entry) ──

    #[cfg(all(feature = "reassembly", feature = "codec-push"))]
    mod fragment_pipeline {
        use super::*;
        use crate::driver_loop::{DriverLoopOutcome, IterationEvent, ReassemblyDropReason};
        use crate::frame_encode::encode_frame_with_push;
        use crate::inbound::{parse_inbound, InboundFrame};
        use crate::network_message::NetworkMessage;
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

        /// Events captured from the pipeline: completed FramePayload
        /// batches (cloned out of the borrow) + drop reasons.
        #[derive(Default)]
        struct Captured {
            payloads: Vec<(bool, u64, usize)>,
            drops: Vec<ReassemblyDropReason>,
        }

        fn capture(cap: &mut Captured) -> impl FnMut(IterationEvent<'_, '_>) + '_ {
            |event| match event {
                IterationEvent::Poll(DriverLoopOutcome::FramePayload {
                    reliable,
                    sn,
                    messages,
                    ..
                }) => cap.payloads.push((*reliable, *sn, messages.len())),
                IterationEvent::ReassemblyDropped(reason) => cap.drops.push(reason),
                _ => {}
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
                whatami: None,
            };
            d.ingest_join(ZID_A, SRC_A, baseline, 0);
            let mut r = reasm();

            let batch = push_batch_bytes("demo/mc", b"reassembled-over-multicast");
            let (head, tail) = batch.split_at(batch.len() / 2);

            let mut cap = Captured::default();
            {
                let mut on_event = capture(&mut cap);
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 5, true, head),
                    0,
                    &mut on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 6, false, tail),
                    1,
                    &mut on_event,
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
                d.ingest_frame_by_src(SRC_A, true, 7, 2),
                FrameIngest::Admitted,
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
        fn record_peer_patch_stores_the_negotiated_minimum() {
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

            d.record_peer_patch(SRC_A, crate::extpatch::CURRENT_PATCH);
            assert!(d.peer_honours_fragment_markers(a));

            d.record_peer_patch(SRC_B, crate::extpatch::NO_PATCH);
            assert!(
                !d.peer_honours_fragment_markers(b),
                "an explicit patch-0 announcement is not the same as silence \
                 for the peer, but it is the same for the rules"
            );

            // Above this build's level: clamped DOWN, and the marker rules are
            // still on because CURRENT carries them.
            d.record_peer_patch(SRC_B, crate::extpatch::CURRENT_PATCH + 7);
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

            // An address holding no peer is a no-op, which is what makes the
            // RX site's call order safe after a refused admission.
            d.record_peer_patch(SRC_C, crate::extpatch::CURRENT_PATCH);
            assert!(d.peer_index_by_src(SRC_C).is_none());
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
            d.record_peer_patch(SRC_A, crate::extpatch::CURRENT_PATCH);
            d.record_peer_patch(SRC_B, crate::extpatch::NO_PATCH);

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
                let mut on_event = capture(&mut cap);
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
                    &mut on_event,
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
                let mut on_event = capture(&mut cap);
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
                    &mut on_event,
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
                    &mut on_event,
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
                let mut on_event = capture(&mut cap);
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
                    &mut on_event,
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
                    &mut on_event,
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
                    if let IterationEvent::Poll(DriverLoopOutcome::FramePayload {
                        messages, ..
                    }) = event
                    {
                        assert!(matches!(&messages[0], NetworkMessage::Push(_)));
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
                let mut on_event = capture(&mut cap);
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"head"),
                    0,
                    &mut on_event,
                );
                // SN jumps 0 -> 2 (admitted by the half-window channel gate,
                // non-consecutive for the chain).
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 2, false, b"tail"),
                    1,
                    &mut on_event,
                );
            }
            assert!(cap.payloads.is_empty(), "aborted chain must not deliver");
            assert_eq!(cap.drops, [ReassemblyDropReason::OutOfOrder]);
            assert_eq!(r.active_chains(), 0);
        }

        /// A channel-gate rejection (stale / replayed fragment SN) aborts
        /// the channel's in-progress chain silently (pico clears the dbuf
        /// and logs; the fragment never reaches the Router).
        #[test]
        fn stale_fragment_aborts_channel_chain() {
            let mut d = running_dispatcher::<4>(5_000);
            d.ingest_join(ZID_A, SRC_A, sn0(), 0);
            let mut r = reasm();
            let mut cap = Captured::default();
            {
                let mut on_event = capture(&mut cap);
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"head"),
                    0,
                    &mut on_event,
                );
                assert_eq!(r.active_chains(), 1);
                // Replay of SN 0: channel-gate reject -> chain aborted.
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"head"),
                    1,
                    &mut on_event,
                );
            }
            assert_eq!(r.active_chains(), 0, "channel reject clears the chain");
            assert!(cap.payloads.is_empty() && cap.drops.is_empty());
        }

        /// A fragment from an address that never JOINed opens no chain and
        /// fans no event.
        #[test]
        fn unknown_peer_fragment_opens_no_chain() {
            let mut d = running_dispatcher::<4>(5_000);
            let mut r = reasm();
            let mut cap = Captured::default();
            {
                let mut on_event = capture(&mut cap);
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"x"),
                    0,
                    &mut on_event,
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
                let mut on_event = capture(&mut cap);
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_A, true, 0, true, b"a"),
                    0,
                    &mut on_event,
                );
                ingest_multicast_fragment(
                    &mut d,
                    &mut r,
                    frag(SRC_B, true, 0, true, b"b"),
                    0,
                    &mut on_event,
                );
            }
            assert_eq!(r.active_chains(), 2, "one chain per peer slot");
            assert!(cap.drops.is_empty(), "no cross-peer chain interference");
        }
    }

    /// §5.21 router-multicast-faces (I3a) — a peer's `DeclKexpr` populates its
    /// per-peer alias table so a subsequent id-only `Push` is rewritten to the
    /// declared literal BEFORE the fan; the downstream literal-only sentinel
    /// face then resolves it against an EMPTY table. Lifts the I1 literal-only
    /// restriction, per peer.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn declared_alias_resolves_inbound_push_to_literal() {
        use crate::declare_build::build_declare_kexpr;
        use crate::driver_loop::DriverLoopOutcome;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use crate::wireexpr_resolve::resolve_wireexpr;
        use alloc::boxed::Box;
        use alloc::string::{String, ToString};
        use alloc::vec;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Peer A declares id 5 -> "demo/keyexpr", then publishes an id-only Push(5).
        let mut outcome = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![
                NetworkMessage::Declare(Box::new(build_declare_kexpr(5, "demo/keyexpr").unwrap())),
                NetworkMessage::Push(Box::new(build_push_aliased(5, None, b"payload").unwrap())),
            ],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_declared_aliases(SRC_A, &mut outcome);

        let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
            unreachable!()
        };
        let NetworkMessage::Push(push) = &messages[1] else {
            panic!("expected the Push at index 1");
        };
        let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
        assert_eq!(
            resolve_wireexpr(&push.keyexpr.body, &empty),
            Some("demo/keyexpr".to_string()),
            "declared alias must rewrite the id-only Push to its literal keyexpr",
        );
        // The header N (suffix-present) bit MUST be set in sync with the now
        // suffix-bearing literal keyexpr — else `reliteralize_push`'s
        // already-literal shortcut forwards a malformed Push (N clear, suffix
        // present) that desyncs the subscriber's decoder.
        assert_ne!(
            push.header & 0x20,
            0,
            "re-literalized Push must carry the header N bit (keyexpr/header in sync)",
        );
    }

    /// §5.21 router-multicast-faces (I3a) — an id-only `Push` with NO prior
    /// `DeclKexpr` from that peer is left untouched (unresolvable against an
    /// empty table), exactly as the I1 literal-only plane dropped it: aliasing
    /// lifts the restriction ONLY for genuinely-declared ids.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn undeclared_alias_stays_unresolved() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use crate::wireexpr_resolve::resolve_wireexpr;
        use alloc::boxed::Box;
        use alloc::string::String;
        use alloc::vec;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        let mut outcome = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![NetworkMessage::Push(Box::new(
                build_push_aliased(7, None, b"payload").unwrap(),
            ))],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_declared_aliases(SRC_A, &mut outcome);

        let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
            unreachable!()
        };
        let NetworkMessage::Push(push) = &messages[0] else {
            panic!("expected a Push");
        };
        let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
        assert_eq!(
            resolve_wireexpr(&push.keyexpr.body, &empty),
            None,
            "an undeclared alias must stay id-only (dropped by the sentinel resolution, as in I1)",
        );
    }

    /// Open-debt item 913 — two members that declare one keyexpr id for two keys each name their
    /// own key: a queryable a member declares, a query it sends and an interest it restricts on
    /// its id reach the session as its literal, not as whatever the other member declared under
    /// that id last.
    #[cfg(all(feature = "multicast-declarations", feature = "codec-request"))]
    #[test]
    fn each_member_names_its_own_key_by_a_shared_id() {
        use crate::declare_build::{build_declare_kexpr, build_declare_queryable};
        use crate::driver_loop::DriverLoopOutcome;
        use crate::interest_build::{build_interest_exact, InterestKinds};
        use crate::network_message::NetworkMessage;
        use crate::request_build::build_request_query;
        use crate::wireexpr_resolve::resolve_wireexpr;
        use alloc::boxed::Box;
        use alloc::string::{String, ToString};
        use alloc::vec;
        use alloc::vec::Vec;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        assert_eq!(d.ingest_join(ZID_B, SRC_B, sn0(), 0), JoinOutcome::Admitted);
        let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
        let mut named = |src, key: &str| -> Vec<Option<String>> {
            let mut outcome = DriverLoopOutcome::FramePayload {
                priority: crate::qos::Priority::DEFAULT,
                reliable: true,
                sn: 0,
                messages: vec![
                    NetworkMessage::Declare(Box::new(build_declare_kexpr(2, key).unwrap())),
                    NetworkMessage::Declare(Box::new(build_declare_queryable(3, 2, None).unwrap())),
                    NetworkMessage::Request(Box::new(
                        build_request_query(
                            1,
                            crate::wire_key::WireKey::from_parts(2, None).expect("a key"),
                        )
                        .unwrap(),
                    )),
                    NetworkMessage::Interest(
                        build_interest_exact(
                            4,
                            InterestKinds::QUERYABLES,
                            true,
                            false,
                            Some((2, None)),
                        )
                        .unwrap(),
                    ),
                ],
                has_ext: false,
                extensions: vec![],
            };
            d.apply_declared_aliases(src, &mut outcome);
            let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
                unreachable!()
            };
            messages[1..]
                .iter()
                // Each arm resolves its own key: a request's key is held in the receive
                // profile's storage, which is not the heap storage a declaration's is under
                // every feature set.
                .map(|message| match message {
                    NetworkMessage::Declare(declare) => match &declare.body {
                        wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclQueryable(q) => {
                            resolve_wireexpr(&q.keyexpr.body, &empty)
                        }
                        _ => unreachable!(),
                    },
                    NetworkMessage::Request(request) => {
                        resolve_wireexpr(&request.keyexpr.body, &empty)
                    }
                    NetworkMessage::Interest(interest) => resolve_wireexpr(
                        &crate::interest_build::interest_body(&interest.header_c_or_f)
                            .and_then(|body| body.keyexpr.as_ref())
                            .expect("a restricted interest")
                            .body,
                        &empty,
                    ),
                    _ => unreachable!(),
                })
                .collect()
        };
        // Each reaches the session as a literal, readable with no alias table at all.
        let own = |key: &str| vec![Some(key.to_string()); 3];
        assert_eq!(named(SRC_A, "test/A"), own("test/A"));
        assert_eq!(named(SRC_B, "test/B"), own("test/B"));
    }

    /// §5.21 router-multicast-faces (I3a) — evicting a peer (Close / lease)
    /// clears its alias table, so a recycled slot never resolves a new peer's
    /// id-only `Push` against a dead peer's declaration (wz reclaims where zenoh
    /// leaks the mcast_faces shell).
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn evict_clears_peer_aliases() {
        use crate::declare_build::build_declare_kexpr;
        use crate::driver_loop::DriverLoopOutcome;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use crate::wireexpr_resolve::resolve_wireexpr;
        use alloc::boxed::Box;
        use alloc::string::String;
        use alloc::vec;

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Peer A declares id 5, then departs (Close -> evict).
        let mut decl = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![NetworkMessage::Declare(Box::new(
                build_declare_kexpr(5, "demo/keyexpr").unwrap(),
            ))],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_declared_aliases(SRC_A, &mut decl);
        assert!(d.close_by_src(SRC_A), "peer A must evict");

        // Peer A rejoins the recycled slot and publishes the SAME id 5 — with no
        // fresh DeclKexpr it must NOT resolve against the dead declaration.
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        let mut outcome = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: vec![NetworkMessage::Push(Box::new(
                build_push_aliased(5, None, b"payload").unwrap(),
            ))],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_declared_aliases(SRC_A, &mut outcome);

        let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
            unreachable!()
        };
        let NetworkMessage::Push(push) = &messages[0] else {
            panic!("expected a Push");
        };
        let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
        assert_eq!(
            resolve_wireexpr(&push.keyexpr.body, &empty),
            None,
            "the recycled slot must NOT inherit peer A's id-5 alias",
        );
    }

    /// §5.21 router-multicast-faces (I3a) — the per-peer alias table is capped:
    /// an unauthenticated multicast peer cannot flood distinct-id DeclKexpr to
    /// exhaust memory. Growth past the cap is rejected while an in-cap alias
    /// keeps resolving (the table stays usable + drainable).
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn per_peer_alias_table_is_capped() {
        use crate::declare_build::build_declare_kexpr;
        use crate::driver_loop::DriverLoopOutcome;
        use crate::network_message::NetworkMessage;
        use crate::push_build::build_push_aliased;
        use crate::wireexpr_resolve::resolve_wireexpr;
        use alloc::boxed::Box;
        use alloc::string::{String, ToString};
        use alloc::{format, vec};

        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);

        // Fill the cap with distinct-id DeclKexpr (ids 1..=MAX_ALIASES_PER_PEER).
        let mut fill = vec![];
        for id in 1..=MAX_ALIASES_PER_PEER as crate::wire_id::ExprId {
            fill.push(NetworkMessage::Declare(Box::new(
                build_declare_kexpr(id, &format!("demo/{id}")).unwrap(),
            )));
        }
        let mut b0 = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: fill,
            has_ext: false,
            extensions: vec![],
        };
        d.apply_declared_aliases(SRC_A, &mut b0);

        // One id PAST the cap (new growth) + Pushes for the over-cap id and an
        // in-cap id. Growth is rejected; the in-cap alias still resolves.
        let over = MAX_ALIASES_PER_PEER as crate::wire_id::ExprId + 1;
        let mut b1 = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 1,
            messages: vec![
                NetworkMessage::Declare(Box::new(
                    build_declare_kexpr(over, "demo/overflow").unwrap(),
                )),
                NetworkMessage::Push(Box::new(build_push_aliased(over, None, b"x").unwrap())),
                NetworkMessage::Push(Box::new(build_push_aliased(1, None, b"x").unwrap())),
            ],
            has_ext: false,
            extensions: vec![],
        };
        d.apply_declared_aliases(SRC_A, &mut b1);

        let DriverLoopOutcome::FramePayload { messages, .. } = &b1 else {
            unreachable!()
        };
        let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
        let NetworkMessage::Push(p_over) = &messages[1] else {
            panic!("expected the over-cap Push at index 1");
        };
        assert_eq!(
            resolve_wireexpr(&p_over.keyexpr.body, &empty),
            None,
            "an alias declared past the per-peer cap must be rejected (unresolved)",
        );
        let NetworkMessage::Push(p_in) = &messages[2] else {
            panic!("expected the in-cap Push at index 2");
        };
        assert_eq!(
            resolve_wireexpr(&p_in.keyexpr.body, &empty),
            Some("demo/1".to_string()),
            "an in-cap alias must still resolve after the cap is reached",
        );
    }

    // ---- §5.21 router-multicast-faces (sub plane, S1) — per-peer sub ingest ----

    /// A member's declarations absorbed where they lie (`MulticastDispatcher::absorb_declared_view`)
    /// leave its tables as the owned batch of the same bytes does: an alias, a subscription
    /// named through it, and that subscription's retraction. Turned red by a lent absorb that
    /// resolves by another rule, skips the alias, or keeps a retracted subscription.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn a_members_declarations_absorbed_lent_leave_its_tables_as_the_owned_batch_does() {
        use crate::driver_loop::DriverLoopOutcome;
        use alloc::string::ToString;
        use wz_codecs::lent::{
            DeclKexpr, DeclSubscriber, Declare, DeclareVariant, UndeclSubscriber, Wireexpr,
            WireexprLocal, WireexprVariant,
        };

        let key = |id, suffix: &'static str| Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id,
                suffix_len: Some(suffix.len() as _),
                suffix: Some(sce_forge_runtime::codec::Bounded::new(suffix).unwrap()),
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

        let mut owned = running_dispatcher::<4>(5_000);
        let mut lent = running_dispatcher::<4>(5_000);
        assert_eq!(
            owned.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::Admitted
        );
        assert_eq!(
            lent.ingest_join(ZID_A, SRC_A, sn0(), 0),
            JoinOutcome::Admitted
        );
        let read_owned = |d: &mut MulticastDispatcher<4>, wire: &[u8]| {
            let mut outcome = DriverLoopOutcome::FramePayload {
                priority: crate::qos::Priority::DEFAULT,
                reliable: true,
                sn: 0,
                messages: crate::network_message::parse_frame_payload(wire).expect("it decodes"),
                has_ext: false,
                extensions: alloc::vec![],
            };
            d.apply_declared_aliases(SRC_A, &mut outcome);
            d.apply_declared_subscriptions(SRC_A, &outcome);
        };
        let read_lent = |d: &MulticastDispatcher<4>, wire: &[u8]| {
            let view = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(wire),
            )
            .expect("it decodes");
            d.absorb_declared_view(SRC_A, &view.body);
        };

        for wire in [&alias, &subscribe] {
            read_owned(&mut owned, wire);
            read_lent(&lent, wire);
        }
        assert_eq!(
            owned.group_sub_keyexprs(),
            ["grp/k/a".to_string()],
            "CONTROL: the owned batch resolves the subscription through the alias"
        );
        assert_eq!(lent.group_sub_keyexprs(), owned.group_sub_keyexprs());
        read_owned(&mut owned, &retract);
        read_lent(&lent, &retract);
        assert!(owned.group_sub_keyexprs().is_empty(), "CONTROL: retracted");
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
            whatami: Some(w),
            ..sn0()
        }
    }

    /// A literal `DeclareSubscriber(id, ke)` network message.
    #[cfg(feature = "multicast-declarations")]
    fn decl_sub_literal(id: u64, ke: &str) -> crate::network_message::NetworkMessage {
        use crate::network_message::NetworkMessage;
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: None,
            extensions: None,
            body: DV::CodecZenohDeclSubscriber(wz_codecs::decl_subscriber::DeclSubscriberOwned {
                header: 0,
                id,
                keyexpr: crate::wireexpr_build::literal_wireexpr(ke).unwrap(),
                extensions: None,
            }),
        }))
    }

    /// An ALIASED `DeclareSubscriber(id)` whose keyexpr references the declared
    /// alias `alias_id` (Sender/Local mapping) with an optional trailing suffix.
    #[cfg(feature = "multicast-declarations")]
    fn decl_sub_aliased(
        id: u64,
        alias_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> crate::network_message::NetworkMessage {
        use crate::network_message::NetworkMessage;
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_local::WireexprLocalOwned;
        let keyexpr = WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: alias_id,
                suffix_len: suffix.map(|s| s.len() as u64),
                suffix: suffix.map(|s| crate::codec_owned::owned_string(s).unwrap()),
            }),
        };
        NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: None,
            extensions: None,
            body: DV::CodecZenohDeclSubscriber(wz_codecs::decl_subscriber::DeclSubscriberOwned {
                header: 0,
                id,
                keyexpr,
                extensions: None,
            }),
        }))
    }

    /// An id-only `UndeclareSubscriber(id)` (wz undeclare bodies carry no keyexpr).
    #[cfg(feature = "multicast-declarations")]
    fn undecl_sub(id: u64) -> crate::network_message::NetworkMessage {
        use crate::network_message::NetworkMessage;
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: None,
            extensions: None,
            body: DV::CodecZenohUndeclSubscriber(
                wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                    header: 0,
                    id,
                    extensions: None,
                },
            ),
        }))
    }

    /// Drive a message batch through the two ingress passes the RX seam runs (alias
    /// resolution then sub ingest), attributed to `src` — the whole-Frame seam
    /// mirror.
    #[cfg(feature = "multicast-declarations")]
    fn drive_batch<const N: usize>(
        d: &mut MulticastDispatcher<N>,
        src: SocketAddr,
        msgs: alloc::vec::Vec<crate::network_message::NetworkMessage>,
    ) {
        use crate::driver_loop::DriverLoopOutcome;
        let mut outcome = DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages: msgs,
            has_ext: false,
            extensions: alloc::vec![],
        };
        d.apply_declared_aliases(src, &mut outcome);
        d.apply_declared_subscriptions(src, &outcome);
    }

    /// A literal `DeclareSubscriber` is recorded in the peer's remote-sub table and
    /// surfaces in the group aggregate.
    #[cfg(feature = "multicast-declarations")]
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
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn mcast_sub_ingest_resolves_alias() {
        use crate::declare_build::build_declare_kexpr;
        use alloc::boxed::Box;
        use alloc::string::ToString;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // DeclKexpr 7 -> "demo/data", then a sub aliased on id 7 (no suffix).
        drive_batch(
            &mut d,
            SRC_A,
            alloc::vec![
                crate::network_message::NetworkMessage::Declare(Box::new(
                    build_declare_kexpr(7, "demo/data").unwrap(),
                )),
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
    #[cfg(feature = "multicast-declarations")]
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
    #[cfg(feature = "multicast-declarations")]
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

    /// §5.21 router-multicast-faces (IMPL-review C-1/C-2) — the IN-PLACE recycle the
    /// `evict()` clear does NOT cover: a NEW peer reusing the SAME src with a
    /// DIFFERENT zid (before the old peer's lease expires) must not inherit the dead
    /// peer's group subscriptions (a phantom mesh advertisement that never withdraws)
    /// NOR its keyexpr aliases (a mis-resolution / group blackhole). The multicast
    /// mirror of the namespace `namespace_ingress = None` in-place guard.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn mcast_in_place_rejoin_with_new_zid_drops_dead_peer_declarations() {
        use crate::declare_build::build_declare_kexpr;
        use alloc::boxed::Box;
        let mut d = running_dispatcher::<4>(5_000);
        assert_eq!(d.ingest_join(ZID_A, SRC_A, sn0(), 0), JoinOutcome::Admitted);
        // Peer Z_A declares alias id 7 -> "demo/aliased" AND subscribes "demo/data".
        drive_batch(
            &mut d,
            SRC_A,
            alloc::vec![
                crate::network_message::NetworkMessage::Declare(Box::new(
                    build_declare_kexpr(7, "demo/aliased").unwrap(),
                )),
                decl_sub_literal(3, "demo/data"),
            ],
        );
        assert_eq!(d.group_sub_keyexprs().len(), 1);

        // Peer Z_B re-JOINs the SAME src (a DIFFERENT zid, NO evict — the in-place
        // recycle). It must not inherit Z_A's per-peer declaration state.
        assert_eq!(
            d.ingest_join(ZID_B, SRC_A, sn0(), 1),
            JoinOutcome::Refreshed
        );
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
    #[cfg(feature = "multicast-declarations")]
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
    #[cfg(feature = "multicast-declarations")]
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
    #[cfg(feature = "multicast-declarations")]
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
    #[cfg(feature = "multicast-declarations")]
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

    /// A config that scopes members builds a dispatcher that keeps their declarations apart from
    /// the start, as one told so after it was built does; the plain config keeps none apart.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    #[test]
    fn a_config_that_scopes_members_builds_a_dispatcher_that_keeps_them_apart() {
        let plain = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(plain.member_tags.is_none());
        let scoped = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).scoping_members());
        assert!(scoped.member_tags.is_some());
        let mut told = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        told.scope_member_declarations();
        assert!(told.member_tags.is_some());
        assert!(
            MulticastConfig::new(5_000)
                .with_max_sessions(Some(3))
                .scoping_members()
                .scope_members,
            "the builders keep each other's fields"
        );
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
            join_rule: crate::multicast_params::GroupJoinRule::Pico,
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

    /// The undeclarations of what a member that left held are lent to the host, each a Declare
    /// under the member's tag, and taken once: a second call hands nothing. Turned red by a
    /// retraction handed under no tag, one handed owned, or a departed member kept after its
    /// retractions were lent.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_departed_members_retractions_are_lent_under_its_tag_once() {
        use crate::driver_loop::{IterationEvent, RecordKind};
        fn lend(d: &mut MulticastDispatcher<4>) -> std::vec::Vec<(RecordKind, u64)> {
            let mut lent = std::vec::Vec::new();
            d.lend_member_retractions(&mut |event: IterationEvent<'_, '_>| match event {
                IterationEvent::InPlace(record) => lent.push((record.kind(), record.sender())),
                IterationEvent::Poll(_) => panic!("a retraction is handed lent, not as a batch"),
                _ => {}
            });
            lent
        }
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut member = crate::multicast_member_scope::MemberTags::new().admit();
        let wire = crate::declare_build::build_declare_subscriber(2, 0, Some("demo/mc/a"))
            .expect("the subscriber builds")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("it decodes");
        assert!(
            member
                .scope_lent(&declare)
                .expect("within the member's bound")
                .is_some(),
            "the subscriber is scoped under the member"
        );
        let tag = member.tag();
        d.departed.push(member);
        assert_eq!(
            lend(&mut d),
            [(RecordKind::Declare, tag)],
            "its subscriber's undeclaration, under its tag"
        );
        assert!(lend(&mut d).is_empty(), "taken once");
    }
}
