// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `sce_link_runtime_tokio` — Tokio + mio epoll runtime for the
//! watching-zenoh AP linux target.
//!
//! Phase Z entry (R51). The trait surface here matches
//! `docs/runtime-crate-tokio.md` §2.1 minimum: open / send / close /
//! poll_event. Trust-class gating, io_uring opt-in, and pool-slot Rx
//! borrows are deferred to later rounds; the R51-R52 scope is the
//! 4-method baseline + a TCP impl + the R52 echo demo (publisher /
//! subscriber tokio tasks on loopback).
//!
//! R54 entry. The R29 session_fsm.scxml script-action placeholders
//! are wired to `LinkDriver` through `session_glue::SessionLinkActions`
//! plus Lua-engine `register_global_function` registrations. The
//! generated state machine emit lives at `pub mod session_fsm_unicast`
//! and is composed via `session_glue::install_session_actions` for
//! every native dispatch from `<script>...</script>` action bodies.

// R311cb — TCP/UDP imports are wire-up-gated. cfg-off elides the
// tokio::net dependency at the driver-construction site (the tokio
// dep stays unconditional because session_glue.rs uses tokio::time +
// tokio::sync regardless of which link kind is enabled).
use std::io;
#[cfg(any(feature = "transport-link-tcp", feature = "transport-link-udp"))]
use std::net::SocketAddr;
#[cfg(feature = "transport-link-tcp")]
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(feature = "transport-link-tcp")]
use tokio::net::TcpStream;
#[cfg(feature = "transport-link-udp")]
use tokio::net::UdpSocket;
#[cfg(feature = "transport-link-tcp")]
use wz_codecs::stream_envelope::StreamEnvelope;

// The AP runtime keeps growable collections. Every registration it makes returns
// its refusal on every backing, so a fixed backing would panic nowhere here;
// what `wz-session-core/bounded-heapless` (the MCU builds' fixed backing) would
// do to a build graph that unified it into this crate is hold every AP table to
// the capacity an MCU image is compiled with, a bound no AP configuration states
// and no AP caller expects. The AP's bounds are the quotas its creator states.
// Refused here, at build time, with the reason.
const _: () = assert!(
    !wz_session_core::bounded::ENFORCES_CAPACITY,
    "wz-runtime-tokio needs the growable bounded backing; \
     `wz-session-core/bounded-heapless` (the MCU fixed backing) was unified into an AP build"
);

// And the cooperative C library's lend-only selectors. The AP's links lend a slot when their pool
// has one and otherwise the session builds the frame on the heap, so a dry pool costs a copy and
// never a message (`tx-lend-only` would make it a counted refusal); a record the lent form cannot
// carry (a shared-memory sample, an instrumented message) is delivered through its owned projection
// (`rx-lent-only` would refuse it); and this node's own aliases are read back from the link they
// were declared through (`session-keeps-keyexprs` compiles that table out). A build graph that
// unified one of them into this crate would drop messages or leave keys unresolved where nothing in
// the AP's own configuration shows it. Refused while the macros expand and not by a constant: a
// selector compiles out names this crate reads, and a constant's assertion is evaluated only once
// they resolve, so the build would stop on an unresolved import that names no selector.
wz_session_core::heap_fallback_profile!("wz-runtime-tokio");

// And for the session itself (fixed-memory step S5). A `session-slot` build holds a
// session in a slot of a static table: its handle is a counted reference to the
// slot, its sink a reference to the driver the slot holds, its parameters and
// extension chains arrays. The AP builds sessions with `Arc`s and growable
// vectors, shares a kernel between links (multilink), and opens them per
// connection without a table to take them from, so a build graph that unified the
// selector into this crate would not compile its sessions, or would refuse the
// ones it could. Refused while the macros expand and not by a constant: such a
// build fails its type check, and a constant's assertion is evaluated after it.
wz_session_core::heap_session_profile!("wz-runtime-tokio";);

// R311mk — `session_glue` is the unicast handshake driver (it names the
// `SessionFsmUnicast{Policy,Event}` types + drives `session_actions` /
// `session_timeouts` / `drive`, all `session-unicast`-gated in
// wz-session-core), so it is gated on `transport-unicast`. Previously it
// compiled unconditionally and a `transport-multicast`-only build (no
// `transport-unicast`) failed on its unicast imports — the facade
// composability gap this round closes. The shared reassembly-pool wiring it
// used to host moved to the always-available `crate::reassembly` SSOT; the
// multicast transport drive loop (`multicast_glue`) is independent of this
// module (it dispatches into the shared `ApplicationLayerObserver` directly,
// not through the unicast `SessionLinkActions`).
/// One line of what a PEER tells its faces, written by the face registry of the C ABI core
/// (`wz-capi-core`), which has no logger of its own: the same observation as the router's
/// `route_event!`
/// (target `wz::routing`, a root tracing event where `tracing-spans` is built, a `log` record
/// elsewhere), so the sender of a declaration reads in the run log of upstream's regions tests
/// beside the router's lines. A peer keeps no other trace of the declarations it sends, and a
/// registration that a late peer did not count (scenario 7) cannot be assigned to a sender or a
/// receiver without it. The caller formats lazily (`format_args!`), so a run that does not log at
/// debug level pays a level check.
pub fn route_trace(line: core::fmt::Arguments<'_>) {
    #[cfg(feature = "tracing-spans")]
    tracing::debug!(
        target: "wz::routing",
        parent: Option::<tracing::Id>::None,
        "{}",
        line
    );
    #[cfg(not(feature = "tracing-spans"))]
    log::debug!(target: "wz::routing", "{}", line);
}

/// Whether a `wz::routing` line ([`route_trace`]) is written now: what a caller asks before it
/// gathers what only such a line reads.
pub fn route_tracing() -> bool {
    #[cfg(feature = "tracing-spans")]
    {
        tracing::enabled!(target: "wz::routing", tracing::Level::DEBUG)
    }
    #[cfg(not(feature = "tracing-spans"))]
    {
        log::log_enabled!(target: "wz::routing", log::Level::Debug)
    }
}

/// A data message's timestamp as a `wz::routing` line names it, at the path the C ABI core reads
/// it by.
pub use wz_session_core::sample::TimestampText;

// R311y453 — live NIC-name resolution for the §5.16 `interfaces` subject axis.
// Gated on `link-interfaces`, which owns the `libc` dependency the `getifaddrs`
// call needs; all three `access-*` knobs pull it.
#[cfg(feature = "link-interfaces")]
pub mod link_interfaces;

// The owned declaration builders this engine still sends by, until its exit removes them.
#[cfg(feature = "codec-declare")]
pub mod owned_declare;

#[cfg(feature = "transport-unicast")]
pub mod session_glue;

// A face whose link its own thread reads, stepped through the session's unicast transport as the
// cooperative engine steps the session of a link: the drive of a blocking link without the
// `select!` of `session_glue`'s loop.
#[cfg(feature = "transport-unicast")]
pub mod face_pump;

// The spans of upstream's routing code, opened by the sinks a session installs on the
// registries of what its link declared (see the module's own doc).
#[cfg(all(
    feature = "tracing-spans",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
pub(crate) mod session_spans;

// The backstop that keeps KEEPALIVE flowing while the drive loop is blocked in
// an application callback — the AP realisation of the session FSM's
// `start_keepalive_worker` action.
#[cfg(all(feature = "transport-unicast", feature = "transport-keepalive"))]
pub(crate) mod keepalive_pacer;

// What one keepalive emission costs on this host, timed where it is paid: the figure the capacity
// bound is calibrated with (see the module's own doc).
#[cfg(all(feature = "transport-unicast", feature = "transport-keepalive"))]
pub(crate) mod emission_cost;

/// The median cost of one keepalive emission of this process, measured; `None` until enough
/// emissions were timed.
#[cfg(all(feature = "transport-unicast", feature = "transport-keepalive"))]
pub use emission_cost::{
    calibrate_with_probe, keepalive_emission_cost_floor_ns, keepalive_emission_cost_median_ns,
};

/// The longest a keepalive timer of this process was served after its time: what the
/// lease depends on, read where it is made (see the function's own doc).
#[cfg(all(feature = "transport-unicast", feature = "transport-keepalive"))]
pub use keepalive_pacer::{
    keepalive_timer_lateness, keepalive_timer_lateness_max_ms,
    keepalive_timer_lateness_since_last_read, KeepaliveLateness,
};

/// SCE-generated AP reassembly buffer-pool config. The emit comes from
/// `sources/network/reassembly_pool_ap.scxml` (an `sce:kind="buffer-pool"`
/// document, the SSOT). R311y22b: COMMITTED at
/// `out/wz-runtime-tokio/reassembly_pool_ap.rs` and `include!`-ed from there
/// (regenerated by the `xtask` codegen SSOT + the Layer B2 regen-diff gate, so
/// no build script generates it); compiled only under the `reassembly`
/// feature via the `#[cfg]` on the wrapping module below.
///
/// R311in — exposes the spec-anchored pool constants the host
/// `ReassemblyDispatcher` consumes: `SLOT_COUNT` / `SLOT_SIZE` (the
/// dispatcher const generics) and `PER_PEER_QUOTA` /
/// `REASSEMBLY_TIMEOUT_MS` (the `ReassemblyConfig` runtime knobs). This
/// replaces the formerly hand-transcribed `4 / 4096 / 2 / 500` constants
/// in `session_glue.rs`; the values now have a single SCE-owned source
/// (see the scxml header). The xtask strips the file-head
/// `#![...]` inner attributes and the trailing SCE-pool-API
/// `generated_tests` module; the lint allows are restored here as outer
/// attributes on the wrapping module. SCE's §5.E DMA slot-pool API in the
/// emit (`Slot<S>` / the pool struct) is unused by the AP host (the
/// dispatcher owns its own strict-in-order staging) and is dead code.
#[cfg(feature = "reassembly")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod reassembly_pool_ap {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-runtime-tokio",
        "/reassembly_pool_ap.rs"
    ));
}

/// R2739 — `sources/network/session_rx_pool_ap.scxml`, the AP host's LINK-RX
/// slot table, emitted beside the reassembly pool above and included the same
/// way.
///
/// The two are different granularities and that is the point of having both.
/// A reassembly chain accumulates a FRAGMENT PAYLOAD keyed by peer and SN,
/// which is knowable only after a frame has been decoded; a link read lands a
/// FRAME, a batch whose chain is not yet known. The MCU tier has had that
/// separation since its own pools were emitted (`session_rx_pool_mcu` beside
/// `reassembly_pool_mcu`); on the AP tier the link-RX half existed only as an
/// inline `deploy/ap_mcu_pair.yaml` declaration nothing could consume.
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_rx_pool_ap {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-runtime-tokio",
        "/session_rx_pool_ap.rs"
    ));
}

// R311mk — shared AP reassembly-pool wiring: the `reassembly::TokioReassembly`
// Router type + `reassembly::reassembly_config`, hoisted out of
// `session_glue` (the unicast handshake driver) so a `transport-multicast`-only
// build reaches the pool config without `transport-unicast`. Transport-agnostic
// SSOT — both the unicast and multicast drive loops run a pool instance over
// the same SCE-sourced AP dims/knobs. Gated on `reassembly` (the dims come from
// `reassembly_pool_ap`).
#[cfg(feature = "reassembly")]
pub mod reassembly;

// R311y589 — `runtime-zero-copy`: the pooled reassembly arena, and the FIRST
// consumer of an `sce:kind="buffer-pool"` emit's lifecycle FSM (the constants
// beside it have been read since R311in; the `Slot<S>` API had zero callers).
#[cfg(feature = "runtime-zero-copy")]
pub mod zero_copy;

// R2739 — the AP LINK-RX slot table behind the shared `RxSlots` seam.
//
// Gated on the same feature as [`zero_copy`] deliberately: both are consumers
// of an `sce:kind="buffer-pool"` emit's lifecycle FSM, and a build that wants
// pooled receive wants them together. A narrower gate of its own would be a
// feature nothing selects.
#[cfg(feature = "runtime-zero-copy")]
pub mod link_rx_pool;

// R2742 — the link-RX table above as [`frame_arena::FrameArena`], which is
// what makes a production link's bytes land IN a slot.
//
// Both features, spelled literally, because the module needs both halves and a
// build may carry either alone: [`link_rx_pool`] is `runtime-zero-copy` (the
// pool) and [`frame_arena`] is `transport-link-tcp` (the framing read whose
// destination this is).
#[cfg(all(feature = "runtime-zero-copy", feature = "transport-link-tcp"))]
pub mod link_rx_arena;

/// R3255 — `sources/network/session_rx_pool_ap_small.scxml`, the small class a
/// UDP link's datagrams are received into (the large class is the node's
/// link-RX table, [`session_rx_pool_ap`]). Gated like its one consumer.
#[cfg(all(feature = "runtime-zero-copy", feature = "transport-link-udp"))]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_rx_pool_ap_small {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-runtime-tokio",
        "/session_rx_pool_ap_small.rs"
    ));
}

// R3255 — a UDP link's datagrams received INTO a slot of the node's receive
// pool and handed to the session as that slot. No `///` here: rustdoc would
// merge it with the module's `//!` block and resolve the result in this outer
// scope (see `link_rx_window`).
#[cfg(all(feature = "runtime-zero-copy", feature = "transport-link-udp"))]
pub mod link_rx_datagram;

/// R3239 — `sources/network/session_tx_pool_ap.scxml`, the AP link's TRANSMIT
/// slot table (the stream links' one class, and a datagram link's large one):
/// one instance per link, owned by that link's writer queue, so an outbound
/// frame lives in a slot from the lend to the end of the write. Gated like its
/// consumer, the writer queue (every link that has one owns a pool under the
/// feature).
#[cfg(all(
    feature = "runtime-zero-copy",
    any(
        feature = "transport-multicast",
        feature = "transport-link-tcp",
        feature = "transport-link-tls",
        feature = "transport-link-udp",
        feature = "transport-link-serial",
        feature = "transport-link-ws",
        all(feature = "transport-link-unixsock", unix),
        feature = "transport-link-vsock",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "transport-link-quic-datagram",
    )
))]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_tx_pool_ap {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-runtime-tokio",
        "/session_tx_pool_ap.rs"
    ));
}

/// R3240 — `sources/network/session_tx_pool_ap_small.scxml`, a DATAGRAM link's
/// small transmit class, sized for the datagrams the sessions send. Gated like
/// the table above.
#[cfg(all(
    feature = "runtime-zero-copy",
    any(
        feature = "transport-multicast",
        feature = "transport-link-tcp",
        feature = "transport-link-tls",
        feature = "transport-link-udp",
        feature = "transport-link-serial",
        feature = "transport-link-ws",
        all(feature = "transport-link-unixsock", unix),
        feature = "transport-link-vsock",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "transport-link-quic-datagram",
    )
))]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_tx_pool_ap_small {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-runtime-tokio",
        "/session_tx_pool_ap_small.rs"
    ));
}

// R3239 — the transmit tables above with their lifecycle walked by edge and
// counted. No `///` here: rustdoc would merge it with the module's `//!` block
// and resolve the result in this outer scope (see `link_rx_window`).
#[cfg(all(
    feature = "runtime-zero-copy",
    any(
        feature = "transport-multicast",
        feature = "transport-link-tcp",
        feature = "transport-link-tls",
        feature = "transport-link-udp",
        feature = "transport-link-serial",
        feature = "transport-link-ws",
        all(feature = "transport-link-unixsock", unix),
        feature = "transport-link-vsock",
        feature = "transport-link-unixpipe",
        feature = "transport-link-quic",
        feature = "transport-link-quic-datagram",
    )
))]
pub mod link_tx_pool;

// R311y589 — `runtime-tokio-uring`: ARCHITECTURE §9.5 row 3. A pool registered
// with the kernel as fixed buffers so `IORING_OP_READ_FIXED` writes a link's
// bytes straight into a slot.
//
// R2746 — that pool is now the LINK-RX table rather than the reassembly one,
// which is why this gate gained `transport-link-tcp`: the table it registers
// is `link_rx_arena`'s, and a frame is what a socket read lands. The
// implication was deliberately NOT put on the feature itself — Layer C1br's
// `--no-default-features --features runtime-tokio-uring` build is the tree's
// only `reassembly`-without-transport build, and giving the feature a link
// would have taken that away.
//
// R2973 — and on Linux, because io_uring IS Linux and upstream's `uring` says
// so: its whole implementation is one module under `target_os = "linux"`
// (`commons/zenoh-uring/src/lib.rs` @ `mod linux;`), so on any other host the
// feature is inert and every link reads through tokio. wz named the feature
// alone, and a macOS or Windows build that enabled it did not compile at all
// (54 errors, the `io-uring` crate itself). Every site that names the feature
// now names the host beside it; `platform_surface_matrix.py` holds that.
#[cfg(all(
    feature = "runtime-tokio-uring",
    feature = "transport-link-tcp",
    target_os = "linux"
))]
pub mod uring;

// R2748 — the TASK that drives [`uring`]'s fixed-buffer read, and the node
// scope its ring lives at. Gated exactly like the adapter it drives: the
// reactor registers [`link_rx_arena`]'s table and hands out `LinkEvent`s, so it
// needs everything that module needs and nothing more -- including the host
// (R2973).
//
// ⚠ NO `///` HERE, DELIBERATELY — see [`link_rx_window`]'s declaration for the
// finding: rustdoc merges a declaration doc with the module's `//!` block and
// resolves the result in the OUTER scope, where the module's own items are not
// in scope, and the doc-link budget counts every link that then fails.
#[cfg(all(
    feature = "runtime-tokio-uring",
    feature = "transport-link-tcp",
    target_os = "linux"
))]
pub mod uring_reactor;

// Crate-local fixtures for this crate's OWN unit tests (recording driver
// + actions builders). Kept in-crate — NOT in the test-support sibling —
// so unit tests receive this crate's version of `SessionLinkActions`
// (the dev-dependency cycle would otherwise hand them a second copy that
// `Session::new` rejects). See the module docs.
#[cfg(test)]
mod test_fixtures;

// R311il — the `script_bind` module (the generic Lua `bind_unit` /
// `bind_guard` binders) was retired with the engine-free session FSM
// migration: scouting dropped it at R311ik and the session FSM was its
// last consumer, so no SCXML in the workspace is Lua-bound any more.

/// R221 — zenoh keyexpr canonicalization mirror. Mirrors the
/// structural-only canonicalization performed by zenoh-pico's
/// `_z_keyexpr_canonize` so wz-side subscriber / queryable
/// registrations store the canonical form a peer would emit on the
/// wire. See `keyexpr_canon` module doc comment for the scope (no
/// lowercase / no NFC — pure structural) and the call-site wiring.
// R311di-2 — keyexpr_canon moved to wz-session-core; re-export keeps
// `crate::keyexpr_canon::*` callsites verbatim across the wz-runtime-tokio
// surface (query.rs / pubsub.rs / session.rs / session_glue.rs).
//
// R311fd — the re-export is UNCONDITIONAL (was `#[cfg(feature =
// "keyexpr-canon")]` per R311cf's intent to gate the canonicalization
// mirror). That gate became inconsistent and broke composability: the
// R311o type-ungating cascade made `OutboundKeyexprError` unconditional
// (it is wrapped by the always-present `LivelinessAliasError::Invalid
// Keyexpr` variant, and `session.rs` imports it unconditionally), so the
// keyexpr_canon *types* are foundational by signature-stability. The
// backing module is also always present: wz-runtime-tokio enables
// `wz-session-core/alloc` unconditionally (Cargo.toml — tokio is AP-only,
// always-alloc), and wz-session-core gates `keyexpr_canon` on `alloc`.
// So a build that turned `keyexpr-canon` OFF had a phantom-gated re-export
// while the module + unconditional consumers were still present — every
// such subset failed to compile (carry #3: udp-off / keyexpr-canon-off
// coherent subsets). Making the re-export unconditional aligns the gate
// with reality. `keyexpr-canon` is therefore a FOUNDATIONAL feature, not
// an excludable atomic; the Cargo feature is retained as a no-op
// compatibility marker (see the manifests). Genuine exclusion is
// impossible without reverting R311o's signature-stability ungating.
pub use wz_session_core::keyexpr_canon;

/// R311y833 — the requester-side reply-keyexpr contract, re-exported on the
/// `keyexpr_canon` precedent below. `ReplyRegistry::register` REQUIRES a
/// [`reply_acceptance::ReplyAcceptance`], and AP consumers reach that method
/// without depending on `wz-session-core` (wz-ap-demo is one), so a required
/// parameter whose type they cannot name would not be a reachable API.
pub use wz_session_core::reply_acceptance;

/// R2303 (open-debt item 636) — the JSON5 READER, on the same precedent.
///
/// `zenoh_config::ZenohNodeConfig::from_json5` already parses through it, but
/// only ever hands back a `ZenohNodeConfig`. The C ABI's config doors need the
/// DOCUMENT itself — a `zc_config_from_str` has to place every key a caller
/// wrote, including the ones zenoh's own schema does not name — and a consumer
/// that cannot name `Json5Value` would have to carry a second parser to do it.
/// One reader is the whole reason this module exists (`json5`'s own header),
/// and a second copy in `wz-capi-c` is exactly what the re-export prevents.
pub use wz_session_core::json5;

/// The stats registry and its `stats/filters` key list, on the same precedent: a
/// node host hands the key list to its sessions
/// (`SessionLinkActions::set_stats_key_filters`, `node_stats::NodeStats`) and
/// reaches them without depending on `wz-session-core`.
pub use wz_session_core::stats_registry;

/// Open-debt item 751 — the south partition type, on the same precedent: a
/// router host hands one to
/// `router_forward::RouterForwarder::with_south_partition`, and wz-ap-demo
/// reaches that method without depending on `wz-session-core`, so it has to be
/// able to name the value it passes.
pub use wz_session_core::region_partition;

// R311y294 — the keyexpr MATCHING SSOT, re-exported on the `keyexpr_canon`
// precedent above (unconditional: the module is alloc-gated in wz-session-core
// and this crate is always-alloc). An AP consumer that must answer "does key A
// intersect pattern B?" has to reach the ONE implementation rather than
// re-deriving it — string equality against a pattern is the wildcard-blackhole
// anti-pattern, and a second matcher is a second place for it to drift. First
// external consumer: wz-capi-pico's `z_query_reply`, which enforces zenoh's
// `reply ⊆ query` contract the way zenoh-pico does
// (`_z_declared_keyexpr_intersects`, `~/zenoh-pico/src/net/primitives.c:438`).
/// The `_time` selector in wall-clock time (zenoh-util `TimeRange`). Unconditional: it is the base
/// `zenoh` crate's own selector parameter, read by the advanced cache and by the C ABI's
/// publication cache alike, and neither can be the one that owns it. The grammar, resolution and
/// membership test are `wz_session_core::time_range`; the wall-clock reading of them lives in
/// `wz-ext-pubsub`, which no runtime owns, and is re-exported at the path it has always had.
pub use wz_ext_pubsub::time_range;
pub use wz_session_core::keyexpr_match;
/// R311y369 — re-exported for the `--namespace` demo affordance
/// (`OwnedNonWildKeyExpr`). The `keyexpr_prefix` module is `keyexpr-prefix`-gated
/// in wz-session-core, which `routing-namespace` pulls in, so the re-export
/// carries the same gate (an ungated re-export fails to resolve in a build
/// without `routing-namespace`).
#[cfg(feature = "routing-namespace")]
pub use wz_session_core::keyexpr_prefix;
/// A session's namespace with the keys its ingress hashes under, which a session is made in:
/// re-exported under the same gate, so a caller draws it of the runtime's source
/// (`session_glue::OsEntropy`) by the runtime's own path.
#[cfg(feature = "routing-namespace")]
pub use wz_session_core::namespace::Namespace;

/// R223 — zenoh-style locality filter for subscribers and queryables.
/// Mirrors zenoh-pico's `z_locality_t` enum and the
/// `_z_locality_allows_local` / `_z_locality_allows_remote` helpers
/// so applications can register subscriptions that fire only on
/// session-local samples, only on remote samples, or both
/// (default). See `locality` module doc for the dispatch invariant
/// and the surface-vs-dispatch distinction.
// R311di-3 — locality moved to wz-session-core; re-export keeps every
// `crate::locality::*` callsite (pubsub.rs / query.rs / session.rs)
// verbatim across the wz-runtime-tokio surface.
pub use wz_session_core::locality;

/// R311pk — the locator parse seam (`parse_any_locator` + the `AnyLocator`
/// sum type its scheme-dispatch produces). Re-exported so a facade consumer
/// (wz-ap-demo's `establish_link`) can turn a `--connect ws/...` argument
/// into the typed locator that `session_open::dial_locator` dials — the
/// same parse path `ws_e2e.rs` exercises in-process. Ungated (the locator
/// leaves parse-always regardless of which transport BACKEND is compiled),
/// so naming it never depends on a `transport-link-*` feature.
pub use wz_session_core::locator;

/// The group endpoint reader every engine opens a multicast group from, for a facade consumer
/// that joins a group named by an endpoint (wz-ap-demo's `--multicast-locator`).
pub use wz_session_core::group_locator;

/// What an open of a configuration asks of the operating system (docs/target-build-contract.md
/// T9), for the readers of a configuration this runtime runs: the zenoh-c open plan and the demo's
/// sessions document.
pub use wz_session_core::facilities;

/// For how many sessions a node's control work fits the CPU it was promised: the
/// [`CapacityContract`](capacity::CapacityContract) an operator declares and the
/// bounds it yields. Re-exported so a facade consumer (wz-ap-demo's `--cpu-share`)
/// names `wz::runtime_tokio::capacity::CapacityContract` to hand to
/// [`config::WzConfig::with_capacity_contract`]. Ungated: integers only.
pub use wz_session_core::capacity;

/// R311y220 — the QoS `Priority` band value type (and `CongestionControl`).
/// Re-exported so a facade consumer (wz-ap-demo's `--express-high` / `--low`
/// prioritized publish) names `wz::runtime_tokio::qos::Priority` to drive
/// `RouterForwarder::publish_qos` — the same value type
/// `accept_loop`'s per-link band assignment already uses internally. Ungated: the
/// module is an unconditional `pub mod qos` in wz-session-core (DEFAULT priority is
/// used on every build), and a `pub use` never warns unused.
pub use wz_session_core::qos;

/// The policies of a build (behaviour beyond upstream, each defaulting to upstream's), so a
/// caller names the value it wants, for example `policy::MulticastLoopback::On` in
/// `McastSocketConfig::loopback`. Ungated, like the re-exports above.
pub use wz_session_core::policy;
#[cfg(any(
    feature = "scouting-active",
    feature = "scouting-responder",
    feature = "transport-multicast"
))]
use wz_session_core::policy::MulticastLoopback;

/// The open stage of the policies: the snapshot a document's `zext` member resolves over the build
/// defaults, where each of its values came from, and why a document is refused. Re-exported so a
/// creator that holds a read configuration names `policy_document::Resolved` through the facade.
/// Ungated, like `policy`.
pub use wz_session_core::policy_document;

/// The limits a stage after the build may decide, as snapshots, so a creator names the
/// `limits::SessionLimits` it hands its sessions through the facade. Ungated, like `policy`.
pub use wz_session_core::limits;

/// session-extqos (R311y506) — the `init::ext::QoSLink` establishment codec:
/// [`extqos::QosLinkState`] (the priority band + reliability a link declares),
/// its z64 packing, and [`extqos::QosLinkError`], which
/// `session_open::OpenError::QosLinkRejected` carries. Re-exported so an AP
/// caller can BUILD the metadata it stages through
/// `SessionOffer::with_qos_link` without depending on wz-session-core directly.
#[cfg(feature = "session-extqos")]
pub use wz_session_core::extqos;

/// R222 / R225 — application-layer `Sample` type for subscriber callbacks.
/// Mirrors zenoh-pico's `_z_sample_t` projection. R222 introduced the
/// three load-bearing fields (`keyexpr` / `kind` / `payload`); R225
/// extends the parity surface with `timestamp` / `encoding` / `qos` /
/// `attachment` / `source_info` / `reliability` so subscribers no longer
/// need to dig into `Push.extensions` to inspect Sample metadata. See
/// the `sample` module doc for the wire-decode origin of each field
/// and the `#[non_exhaustive]` future-additive contract.
// R311di-4 — sample moved to wz-session-core; re-export keeps every
// `crate::sample::*` callsite (pubsub.rs / session.rs / session_glue.rs)
// verbatim across the wz-runtime-tokio surface.
pub use wz_session_core::sample;

/// The timestamp stack a message may carry (extension `0x7`): the bytes of its body, which the
/// nodes it crosses add their interceptions to. Re-exported for the top crate, which records on it
/// at the node that sends and the node that receives a message. The module and its types are the
/// session core's with `pubsub-ts-stack`, which is also what has the engine read and write a stack
/// on the wire.
#[cfg(feature = "pubsub-ts-stack")]
pub use wz_session_core::ts_stack;

/// R311y481 — attachment wire helpers: the `ze_serializer` kv-sequence
/// SERIALIZER / parser pair (`serialize_kv_attachment` /
/// `parse_kv_attachment`) plus the ext encode/decode.
///
/// Re-exported for the same reason `sample` above is: an AP consumer that
/// attaches structured metadata needs the kv-sequence SSOT, and the alternative
/// is every consumer hand-rolling the leading sequence count. That count is
/// exactly what a foreign decoder reads FIRST
/// (`ze_deserializer_deserialize_sequence_length`), so a second encoder is a
/// second place for it to drift — and a drifted count makes a foreign peer print
/// nothing at all rather than fail loudly.
///
/// The first consumer is `wz-ap-demo --query-attachment`, which depends on the
/// `wz` facade alone and so has no path to `wz_session_core::attachment`.
///
/// Gated on this crate's own `attachment-bytes`, which mirrors the module's
/// session-core gate (`all(alloc, attachment-bytes)`; wz-runtime-tokio always
/// enables session-core's `alloc`). This is the FIRST `attachment-bytes` cfg
/// site in this crate, and standing it up is what exposed the missing
/// `pubsub-attachment` / `query-attachment` → `attachment-bytes` edges the
/// Cargo.toml row now documents.
#[cfg(feature = "attachment-bytes")]
pub use wz_session_core::attachment;

/// The sample-delivery seam: the `SampleRef` record, the `SampleSink` DIP trait and the
/// `alloc` `BoxedSink` closure adapter. Re-exported so AP consumers name
/// `crate::sink::SampleRef` in the `declare_subscriber` closure, which is handed a
/// `&SampleRef<'_>`.
pub use wz_session_core::sink;

/// The query-dispatch seam: the `QueryRef` record a handler reads the query
/// from, the `ReplyOut` outbound emit contract, the `QuerySink` DIP trait,
/// and the `alloc` `BoxedQuerySink` closure adapter. Re-exported so AP
/// consumers name `crate::query_sink::{QueryRef, ReplyOut}` in the
/// `declare_queryable` closure, which is handed a `&QueryRef<'_>` and a
/// `&mut dyn ReplyOut`.
pub use wz_session_core::query_sink;

/// The session lifecycle as a QUERY: close a session and be answered with a
/// verdict, and ask which lifecycle verbs a node has. Re-exported so a host that
/// binds the `session-close-ingress` seam names it beside `query_sink`; the
/// directory over this runtime's face tables is
/// `router_forward::RouterSessionDirectory`.
#[cfg(feature = "session-close-ingress")]
pub use wz_session_core::lifecycle_query;

// The grants a node's declaration states, read when the node starts: the heap profile's policy
// of the lifecycle verbs, from the same rows the fixed profile compiles (decision D16).
#[cfg(feature = "session-close-ingress")]
pub mod node_declaration;

// The verifier of the sealed lifecycle commands a node is sent (decision D17): its zid, ES256 by
// `ring` and the echo of this start, for every commander its declaration grants a verb to.
#[cfg(feature = "session-close-ingress")]
pub mod lifecycle_seal;

/// The seed of a lifecycle node's table of reset generations
/// ([`lifecycle_query::LifecycleQueries::new`]), drawn from OS-backed entropy: sixteen bytes from
/// `getrandom`, the source this runtime draws its handshake nonces and signing keys from, so a
/// peer cannot choose zids that crowd one chain of that table. A sandbox without entropy sees
/// the typed error rather than a fixed seed.
#[cfg(feature = "session-close-ingress")]
pub fn lifecycle_reset_seed_from_os_entropy() -> Result<lifecycle_query::MapSeed, getrandom::Error>
{
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes)?;
    Ok(lifecycle_query::MapSeed::new(bytes))
}

/// R311gb-3c — reply-delivery seam (`ReplyKind`, the `ReplyRef` record,
/// the `ReplySink` DIP trait and the `alloc` `BoxedReplySink`
/// closure adapter). Re-exported so AP consumers name
/// `crate::reply_sink::ReplyRef` in the z_get `on_reply` closure (the
/// registry hands the handler a `&ReplyRef<'_>` rather than the
/// owned `&InboundReply`).
pub use wz_session_core::reply_sink;

/// R311gb-3d — declare-event observer seam: the `DeclView` accessor
/// contract, the `DeclSink` / `UndeclSink` DIP traits, and the `alloc`
/// `BoxedDeclSink` / `BoxedUndeclSink` closure adapters. Re-exported so AP
/// consumers name `crate::decl_sink::DeclView` in the
/// `on_subscriber_declared` / `on_queryable_declared` / `on_token_declared`
/// closures (the registries now hand the observer a `&dyn DeclView`
/// rather than the owned `(&DeclXOwned, &str)`; the undeclare observer
/// gets the bare `id`).
pub use wz_session_core::decl_sink;

/// R311y45 (§5.23 Phase 2b) — the admin-space `local_data` / config / metrics
/// helpers + the Session-independent `answer_admin_query` SSOT. Re-exported (under
/// `adminspace-core`) so a routing-peer host names
/// `crate::adminspace::answer_admin_query` for its forwarder-hosted admin
/// queryable, the same answerer `Session::declare_adminspace` uses.
#[cfg(feature = "adminspace-core")]
pub use wz_admin::adminspace;

/// R311y237 (§5.23 `adminspace-plugins-handlers`) — the wz-native plugin registry:
/// the compiled-in composable subsystems THIS binary carries, as
/// [`adminspace::AdminPlugin`] entries the admin `plugins/**` + `status/plugins/**`
/// legs (+ the local_data `plugins` field) reply from. wz has NO dlopen
/// plugin-manager (the §5.22 plugin family is reserved) — a wz "plugin" is a
/// cargo-feature/subsystem with a zenoh-plugin analogue, so the registry is built
/// from `cfg!(feature = ..)`, NOT enumerated off a `PluginsManager`. Reported state
/// is `Loaded` (compiled into the binary); a host that actually instantiates the
/// subsystem at runtime would report `Started` (which additionally surfaces it in
/// the local_data `plugins` field, faithful to zenoh's `started_plugins_iter`).
/// Reports `storage_manager` (the wz mirror of `zenoh-plugin-storage-manager`) under
/// `storage-backend` and `rest` (the wz mirror of `zenoh-plugin-rest`) under
/// `rest-http-bridge`.
///
/// Each states the version and the long version upstream reports of a statically linked
/// plugin (`plugins/zenoh-plugin-trait/src/manager/static_plugin.rs` @
/// `Some(P::PLUGIN_VERSION)` and `Some(P::PLUGIN_LONG_VERSION)`): its crate's version
/// (`plugin_version!()`) and `v` with the tree's git description, or with that version where
/// the build has no git (`plugin_long_version!()`). Every crate of this workspace takes the
/// workspace's version and a git description is the tree's, so this crate's two are the ones
/// the bridge's crate states as well, as the plugin of its session's node (`wz_rest::admin`).
#[cfg(feature = "adminspace-plugins-handlers")]
pub fn compiled_plugins() -> Vec<wz_admin::adminspace::AdminPlugin> {
    use wz_admin::adminspace::{AdminPlugin, AdminPluginState};

    compiled_plugin_ids()
        .into_iter()
        .map(|id| {
            AdminPlugin::wz_static(id, id, Some(PLUGIN_VERSION), AdminPluginState::Loaded)
                .with_long_version(PLUGIN_LONG_VERSION)
        })
        .collect()
}

/// The version a compiled-in subsystem states, its crate's (`plugin_version!()`), in its
/// record and in the leaves it reports of itself.
#[cfg(feature = "adminspace-plugins-handlers")]
pub(crate) const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The long version a compiled-in subsystem states, which the build script asks of git
/// (`wz_codegen_build::emit_plugin_long_version`).
#[cfg(feature = "adminspace-plugins-handlers")]
const PLUGIN_LONG_VERSION: &str = env!("WZ_PLUGIN_LONG_VERSION");

/// The ids of every compiled-in subsystem with a zenoh-plugin analogue, in registry
/// order — the ONE place the registry's membership is decided, which both
/// [`compiled_plugins`] and [`compiled_plugins_dyn`] read.
///
/// `cfg!` rather than a `#[cfg]` ladder on purpose. The ladder this replaced was
/// already 2 arms for 1 subsystem and would have been 4 for 2, because each
/// subsystem's presence is INDEPENDENT of the others' — and the arms are where a
/// registry stops agreeing with the features it claims to reflect. As one
/// expression the membership is visible whole, and a test can assert it against
/// `cfg!` without enumerating a combination.
///
/// A wz "plugin" is a cargo-feature/subsystem, so this list IS the registry: an
/// empty one (the admin surface compiled, no subsystem) is valid and means what it
/// says. `rest` is spelled here and as `wz_rest::admin::PLUGIN_ID` there, because
/// `wz-rest` sits ABOVE this crate and cannot be named from it; both are upstream's
/// `RestPlugin::DEFAULT_NAME` (`plugins/zenoh-plugin-rest/src/lib.rs` @
/// `const DEFAULT_NAME: &'static str = "rest";`).
#[cfg(feature = "adminspace-plugins-handlers")]
fn compiled_plugin_ids() -> Vec<&'static str> {
    let mut ids = Vec::new();
    if cfg!(feature = "storage-backend") {
        ids.push("storage_manager");
    }
    if cfg!(feature = "rest-http-bridge") {
        ids.push("rest");
    }
    ids
}

/// R311y239 (`adminspace-config-hotreload`) — the DYNAMIC plugin-registry BUILDER:
/// the config-hotreload counterpart of [`compiled_plugins`], reporting `storage_manager`
/// as `Started` when a storage is LIVE (`storage_started`, i.e.
/// `RuntimeStorageManager::is_empty() == false`) and `Loaded` otherwise. The
/// [`crate::adminspace::answer_admin_query`] SEAM already replies whatever
/// `&[AdminPlugin]` slice its caller passes, so a host that OWNS a storage manager
/// builds its slice with THIS (feeding its live state) and a `storage-add` then flips
/// `storage_manager` Loaded→Started in the y237 plugins admin surface (local_data
/// `plugins` object + the Started-only `status/plugins` legs).
///
/// WIRING STATUS: WIRED. The `--storage-host` demo mode (`runner.rs`
/// `run_storage_host`) owns a `RuntimeStorageManager` and builds its admin slice with
/// THIS, feeding `!manager.is_empty()`; Layer E6h drives the resulting Loaded ->
/// Started -> Loaded flip with a foreign zenoh-pico client. The library Session host
/// (`session/mod.rs`) and the routing-peer / router-hat demo hosts hold no storage
/// manager, so they still — correctly — pass the STATIC [`compiled_plugins`] slice.
///
/// (This note said "no SHIPPING admin host calls this yet" long after the storage
/// host landed. R311y828 corrected it while wiring the status sub-tree through the
/// same host; a stale "not wired" note reopens finished work exactly as the
/// `Volume::create_storage` one did.)
#[cfg(feature = "adminspace-config-hotreload")]
pub fn compiled_plugins_dyn(storage_started: bool) -> Vec<wz_admin::adminspace::AdminPlugin> {
    use wz_admin::adminspace::AdminPluginState;

    // The SAME membership [`compiled_plugins`] reports, with the one subsystem this
    // builder is told about promoted. `rest` is not promoted here and must not be:
    // whether the bridge is accepting is a fact only the bridge holds, and it reports
    // it as a started plugin of the Rust API's node (`wz_rest::admin`), not to this
    // registry. Adding a second bool here would ask the host to keep a flag in step
    // with something it does not own.
    let mut plugins = compiled_plugins();
    if storage_started {
        if let Some(sm) = plugins.iter_mut().find(|p| p.id == "storage_manager") {
            sm.state = AdminPluginState::Started;
        }
    }
    plugins
}

#[cfg(all(test, feature = "adminspace-plugins-handlers"))]
mod compiled_plugins_tests {
    use super::compiled_plugins;
    use wz_admin::adminspace::{AdminPluginState, WZ_STATIC_PLUGIN_PATH};

    /// What THIS compilation's features say the registry must hold — read from
    /// `cfg!` HERE rather than from the function under test, so the two can
    /// disagree and the test is the disagreement.
    ///
    /// It restates `compiled_plugin_ids`, and deliberately: a cfg-derived list
    /// has nothing else to be checked against, and what the restatement buys is
    /// that dropping a gate (reporting a subsystem the build does not carry)
    /// fails the arm where that feature is OFF. CI compiles both states
    /// (run-ci Layer C1am for `storage-backend`), so the pair pins the gating
    /// even though each compilation asserts only its own membership.
    fn expected_ids() -> Vec<&'static str> {
        let mut ids = Vec::new();
        if cfg!(feature = "storage-backend") {
            ids.push("storage_manager");
        }
        if cfg!(feature = "rest-http-bridge") {
            ids.push("rest");
        }
        ids
    }

    #[test]
    fn compiled_plugins_reflects_the_compiled_subsystem_cfgs() {
        let plugins = compiled_plugins();
        let ids: Vec<&str> = plugins.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            expected_ids(),
            "the registry IS the compiled subsystem set, in registry order"
        );
        for p in &plugins {
            assert_eq!(p.name, p.id, "wz uses one string for id and name");
            // Upstream's static plugin states its crate's version and long version
            // (`static_plugin.rs` @ `Some(P::PLUGIN_VERSION)`, `Some(P::PLUGIN_LONG_VERSION)`),
            // not the node's.
            assert_eq!(
                p.version.as_deref(),
                Some(env!("CARGO_PKG_VERSION")),
                "{}",
                p.id
            );
            assert_eq!(
                p.long_version.as_deref(),
                Some(env!("WZ_PLUGIN_LONG_VERSION")),
                "{}",
                p.id
            );
            assert!(
                env!("WZ_PLUGIN_LONG_VERSION").starts_with('v'),
                "{}",
                env!("WZ_PLUGIN_LONG_VERSION")
            );
            assert_eq!(
                p.path, WZ_STATIC_PLUGIN_PATH,
                "{} is compiled in, not a dlopen .so",
                p.id
            );
            assert_eq!(
                p.state,
                AdminPluginState::Loaded,
                "{}: compiled in is not running",
                p.id
            );
            assert!(
                p.status_leaves.is_empty(),
                "{}: a sub-tree belongs to the live host that owns the subsystem",
                p.id
            );
        }
    }

    // The DYNAMIC builder promotes the ONE subsystem it is told about and leaves
    // every other member alone. `rest` in particular must stay `Loaded` here: its
    // running state is the bridge's to report (`wz_rest::admin`), and a builder
    // that guessed it would be reporting a port nobody is listening on.
    #[cfg(feature = "adminspace-config-hotreload")]
    #[test]
    fn compiled_plugins_dyn_promotes_only_the_storage_manager() {
        let plugins = super::compiled_plugins_dyn(true);
        let ids: Vec<&str> = plugins.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, expected_ids(), "promotion does not change membership");
        for p in &plugins {
            let expected = if p.id == "storage_manager" {
                AdminPluginState::Started
            } else {
                AdminPluginState::Loaded
            };
            assert_eq!(p.state, expected, "{}", p.id);
        }
    }
}

/// R311y68 (§5.25) — the Zenoh Serialization Format codec
/// (`z_serialize` / `z_deserialize`), re-exported under
/// `ext-pubsub-serde-codec` so an AP consumer serializes typed payloads
/// (and the advanced pub/sub miss-detection heartbeat) without
/// depending on `wz-session-core` directly.
#[cfg(feature = "ext-pubsub-serde-codec")]
pub use wz_session_core::serde_codec;

/// R311y52 (§5.23 `adminspace-write`) — resolve the effective config-WRITE permit
/// from the embedder's [`adminspace::AdminSpacePermissions`]. This is the
/// library-resident write-side mirror of the `adminspace-read` GET gate's per-call
/// `let read = permissions.read` idiom (`Session::declare_adminspace_with_permissions`,
/// `session/mod.rs`). It returns `permissions.write` (default `false` — zenoh's
/// `PermissionsConf` asymmetry, lib.rs:893), and a config-write host feeds that
/// bool to [`adminspace::parse_admin_config_write`] (the feature-independent
/// gate+decode SSOT).
///
/// R2822 — THE GATE IS THE VALUE IN EVERY BUILD, NOT A CFG. Until this round the
/// function also existed with `adminspace-write` compiled out and then returned
/// `true`, so any build that hosted a config-write subscriber without the feature
/// — `--storage-host` in every build, the router host under
/// `router-connect-reconcile` / `router-config-mutate`, and Layer E6h's
/// `adminspace-config-hotreload` binary — applied every remote config write
/// whatever `adminspace/permissions/write` said. Upstream has no such build: its
/// `send_push` reads `permissions().write` unconditionally (adminspace.rs:400).
/// So the cfg now decides whether the WRITE SURFACE exists, and this function
/// exists only where it does: a host that subscribes to `config/**` is compiled
/// under `adminspace-write`, and every feature that needs one requires it.
#[cfg(feature = "adminspace-write")]
pub fn admin_write_permit(permissions: &adminspace::AdminSpacePermissions) -> bool {
    permissions.write
}

/// Whether a write of this node's configuration that arrived on `keyexpr` may be applied, as the
/// node's reference monitor decides it (decision D16 of `docs/session-lifecycle-intent.md`): a
/// `Configure` of that key, asked by nobody shown over the admin space (a write arrives as a
/// sample, which proves no writer), judged against the write permission of `permissions`, which
/// grants the verb to anyone ([`admin_write_permit`]). The decision is written to the process's
/// log before it is answered.
///
/// Every host of the config-write surface asks this once per write and hands what it answers to
/// [`adminspace::parse_admin_config_write`], so no host judges a write apart from the monitor.
#[cfg(feature = "adminspace-write")]
pub fn admin_write_permitted(
    keyexpr: &str,
    permissions: &adminspace::AdminSpacePermissions,
) -> bool {
    use wz_session_core::lifecycle_monitor::{Asker, LogRecord, Monitor, Request, WritePermission};
    let policy = WritePermission(admin_write_permit(permissions));
    Monitor::new(&policy, &LogRecord)
        .decide(true, &Request::configure(Asker::admin_write(keyexpr)))
        .permits()
}

/// R2658 (§5.23 `adminspace-write`) — resolve the config-key VOCABULARY the
/// config-write decoder classifies against, the twin of [`admin_write_permit`]
/// and for the same reason.
///
/// `adminspace::parse_admin_config_write` decides whether a sub-key names one of
/// wz's five action verbs or a config PATH. It owns the verb list and takes the
/// config list as an `is_config_key` parameter, because the registry lives in
/// THIS crate and `wz-session-core` cannot depend on it. This is the resolver
/// that answers from whatever registry the build actually carries:
/// [`config::accepts_config_key`] under `zenoh-config`, and "nothing" without
/// it — a build with no config-key list has no config vocabulary, and the
/// honest answer for such a host is that a config path is a name it does not
/// know.
///
/// ⚠ THE CFG LIVES HERE AND NOWHERE ELSE, which is the whole point. Three hosts
/// in this tree subscribe to the config-write keyexpr, and `admin_write_permit`
/// exists because the `adminspace-write` gate written three times is three
/// chances to gate differently; a vocabulary written three times is three
/// chances to classify differently, and the failure is quieter — a host that
/// picked the narrow list would answer `UnknownKey` for keys its neighbour
/// writes.
#[cfg(feature = "adminspace-core")]
pub fn admin_write_knows_config_key(path: &str) -> bool {
    #[cfg(feature = "zenoh-config")]
    {
        config::accepts_config_key(path)
    }
    #[cfg(not(feature = "zenoh-config"))]
    {
        let _ = path;
        false
    }
}

#[cfg(all(test, feature = "adminspace-write"))]
mod admin_write_permit_tests {
    use super::admin_write_permit;
    use super::adminspace::AdminSpacePermissions;

    #[test]
    fn permit_resolves_per_gate() {
        let granted = AdminSpacePermissions {
            read: true,
            write: true,
        };
        let denied = AdminSpacePermissions {
            read: true,
            write: false,
        };
        // The resolver reads permissions.write, and nothing else decides it.
        assert!(admin_write_permit(&granted));
        assert!(!admin_write_permit(&denied));
        // R2822 — and an embedder that says nothing is refused: the default is
        // upstream's `PermissionsConf`, `write: false`. This is the case the
        // compiled-out `true` used to answer the other way.
        assert!(!admin_write_permit(&AdminSpacePermissions::default()));
    }
}

/// R2658 — THE JOIN, in the one crate that can see both halves.
///
/// `wz-session-core` owns the config-write decoder and its five action verbs;
/// this crate owns the config-key registry. The decoder's own tests supply a
/// STUB vocabulary — they have no choice, the registry is a crate away — so
/// everything they prove is about the decoder's shape and nothing about the
/// list it will actually be handed. That is the exact "both ends true, the join
/// unverified" shape this tree has paid for repeatedly, so the join gets its own
/// fixture here, driving the REAL decoder with the REAL resolver.
// A config write is a `Configure` the monitor decides against the write permission alone:
// permitted with it on and refused with it off, whatever the read permission. Red if
// `admin_write_permitted` answered anything but the monitor's decision on the write permission.
#[cfg(all(test, feature = "adminspace-write"))]
mod admin_write_monitor_tests {
    use super::admin_write_permitted;
    use wz_admin::adminspace::AdminSpacePermissions;

    #[test]
    fn a_config_write_is_permitted_by_the_write_permission_alone() {
        let key = "@/a1b2/peer/config/connect/endpoints";
        for read in [false, true] {
            assert!(!admin_write_permitted(
                key,
                &AdminSpacePermissions { read, write: false }
            ));
            assert!(admin_write_permitted(
                key,
                &AdminSpacePermissions { read, write: true }
            ));
        }
    }
}

#[cfg(all(test, feature = "adminspace-core", feature = "zenoh-config"))]
mod admin_write_vocabulary_tests {
    use super::admin_write_knows_config_key;
    use wz_admin::adminspace::{
        parse_admin_config_write, AdminConfigWrite, AdminConfigWriteBody, AdminConfigWriteOutcome,
        AdminConfigWriteSpace, ADMIN_CONFIG_WRITE_ACTIONS,
    };

    fn decode(subkey: &str) -> AdminConfigWriteOutcome {
        let space = AdminConfigWriteSpace::new("a1b2", "peer");
        parse_admin_config_write(
            &space,
            &space.key_for(subkey),
            AdminConfigWriteBody::Put(b"x"),
            true,
            &admin_write_knows_config_key,
        )
    }

    #[test]
    fn the_real_vocabulary_routes_config_paths_and_keeps_the_typo_diagnosis() {
        // (A) A SINGLE-SEGMENT key the registry carries is a config write. This
        // is the defect R2658 closed: the decoder used to ask whether the name
        // carried a `/`, so this one answered `UnknownKey` on a node that can
        // apply it.
        for key in ["downsampling", "low_pass_filter"] {
            assert!(
                admin_write_knows_config_key(key),
                "{key} must be in the real vocabulary"
            );
            assert_eq!(
                decode(key),
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                    key: String::from(key),
                    value: String::from("x"),
                })
            );
        }

        // The MEMBER form of the same key, which R2657 made writable. The
        // resolver has to answer for it too — `zenoh_config::wz_accepts` alone
        // is a LEAF-PATH predicate and says no.
        assert_eq!(
            decode("downsampling/id=my_rule"),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                key: String::from("downsampling/id=my_rule"),
                value: String::from("x"),
            })
        );

        // R2644's middle case: a key upstream carries and wz deliberately
        // IGNORES still decodes as a config write, so the runtime answers
        // `NotHonoured` for it BY NAME. A predicate narrowed to "honoured"
        // would collapse this into "never heard of it" a crate earlier.
        //
        // R2795 — held over the WHOLE set rather than one named member. This
        // used to assert the case with the literal `plugins`, which was a member
        // of that set when it was written. R2788 honoured `plugins` and moved it
        // OUT, so the literal went on asserting "unhonoured" about a key that no
        // longer was, and hosted Layer C1bn redded on it (runs 35689782333,
        // 35691370231). The subject was never `plugins`; it was the set. Reading
        // the set means honouring a key moves it out of this test's population
        // instead of breaking it, and an EMPTY set fails here rather than
        // leaving the middle case unwitnessed.
        let unhonoured = crate::zenoh_config::UNHONOURED_UPSTREAM_CONFIG_KEYS;
        assert!(
            !unhonoured.is_empty(),
            "the middle case needs at least one upstream key wz ignores; an empty \
             set would leave it asserted about nothing"
        );
        for &key in unhonoured {
            assert!(
                !crate::zenoh_config::honours_config_key(key),
                "`{key}` is listed as unhonoured but wz honours it -- honouring a \
                 key is a MOVE out of `UNHONOURED_UPSTREAM_CONFIG_KEYS`"
            );
            assert_eq!(
                decode(key),
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                    key: String::from(key),
                    value: String::from("x"),
                }),
                "`{key}` is carried upstream and ignored here, so a write to it must \
                 decode as a config write the runtime can refuse by name"
            );
        }

        // (B) A TYPO of one of wz's verbs is in NEITHER vocabulary and keeps the
        // diagnosis R2644 pinned it for.
        assert_eq!(
            decode("acl-denyy"),
            AdminConfigWriteOutcome::UnknownKey(String::from("acl-denyy"))
        );
    }

    #[test]
    fn the_two_vocabularies_are_disjoint_over_the_real_list() {
        // The measured premise the decoder's arm order rests on. Nothing wz owns
        // may be a name the registry claims — otherwise the const guard would be
        // masking a real collision rather than covering an elided arm.
        for action in ADMIN_CONFIG_WRITE_ACTIONS {
            assert!(
                !admin_write_knows_config_key(action),
                "'{action}' is a name wz owns and must not also be a config key"
            );
        }
    }
}

/// R311y276 (§5.23 `adminspace-read`) — resolve the effective admin GET permit
/// from the embedder's [`adminspace::AdminSpacePermissions`]. The read-side mirror
/// of [`admin_write_permit`]: under the `adminspace-read` cfg it returns
/// `permissions.read` (zenoh `permissions.read`, `adminspace.rs:457-467` —
/// `read=false` answers nothing, the querier gets only the terminating Final);
/// with the gate compiled out it returns `true` (the gate elided — the permissive
/// zenoh `PermissionsConf` read default). A GET host feeds the resolved bool to
/// [`adminspace::AdminAnswerCtx::read`], which [`adminspace::answer_admin_query`]
/// consults at its top (`if !ctx.read { return }`) — "the gate is the value, not a
/// cfg" once past this resolver, exactly as the write side does. Every admin GET
/// host resolves its permit HERE: the forwarder-hosted `--config-queryable` demo
/// host and, since the live-permit round, the Session queryable itself
/// (`Session::declare_adminspace_with_permissions_source`, which used to inline its
/// own copy of the `#[cfg]`). One cfg site, so "the gate compiled out means
/// permissive" is decided in exactly one place.
#[cfg(feature = "adminspace-core")]
pub fn admin_read_permit(permissions: &adminspace::AdminSpacePermissions) -> bool {
    #[cfg(feature = "adminspace-read")]
    {
        permissions.read
    }
    #[cfg(not(feature = "adminspace-read"))]
    {
        let _ = permissions;
        true
    }
}

#[cfg(all(test, feature = "adminspace-core"))]
mod admin_read_permit_tests {
    use super::admin_read_permit;
    use super::adminspace::AdminSpacePermissions;

    #[test]
    fn permit_resolves_per_gate() {
        let granted = AdminSpacePermissions {
            read: true,
            write: false,
        };
        let denied = AdminSpacePermissions {
            read: false,
            write: false,
        };
        #[cfg(feature = "adminspace-read")]
        {
            // Gated: the resolver reads permissions.read (--no-admin-read -> false).
            assert!(admin_read_permit(&granted));
            assert!(!admin_read_permit(&denied));
        }
        #[cfg(not(feature = "adminspace-read"))]
        {
            // Gate elided: the value is ignored, always permit (record served).
            assert!(admin_read_permit(&granted));
            assert!(admin_read_permit(&denied));
        }
    }
}

/// The zenoh-hex zid rendering (`zid_to_zenoh_hex`) — re-exported so a consumer
/// builds admin keyexprs (`@/<zid>/<whatami>/...`) without depending on
/// `wz-session-core` directly.
pub use wz_session_core::zid_hex;

// R98 — application-layer subscriber registry. Routes decoded
// `NetworkMessage::Push` records to user-registered callbacks
// filtered by literal keyexpr. See `pubsub::SubscriberRegistry`
// doc comment for the scope and threading contract.
//
// R311h — pubsub module stays always-on at the wz-runtime-tokio
// level (wire-side `codec-push` gating elides session_glue.rs's
// Push surface; pubsub.rs requires the `wz_codecs::push::Push`
// type unconditionally because dispatch_push / SampleKind
// projection / Subscriber RAII reference it directly). The
// `wz-codecs/codec-push` Cargo dep stays in the wz-runtime-tokio
// base feature set so the Push module is always compiled.
// Consumer-module gating cascade (Subscriber / declare_subscriber*
// / publish* on codec-push) is deferred to R311m for atomic
// per-cascade footprint per `feedback_signature_stability`
// MEMORY anchor's architectural deferral carve-out.
pub mod pubsub;

// R121j-5b — application-layer queryable registry. Q-side mirror of
// `pubsub::SubscriberRegistry`: routes inbound
// `NetworkMessage::Request` records (Query body arm) to user-
// registered `on_query` callbacks, which emit Reply / Err records
// via a `query::QueryResponder` borrow. The runtime wiring that
// turns the accumulated `Vec<QueryReply>` into outbound Response
// frames lands in R121j-5c. See `query` module doc comment for the
// scope, threading, and Responder lifetime contract.
//
// R311r — module is type-ungated. The `QueryableRegistry` struct,
// the `QueryResponder` internal type, the `QueryReply` accumulator
// enum, and the supporting types are always defined regardless of
// the `query-queryable` feature so that the model-B query seam
// contracts (`query_sink::QueryRef` / `query_sink::ReplyOut`)
// and the type-ungated `Session::declare_queryable{_aliased}`
// Result-form signatures compile unconditionally. The wire-emit
// terminal step (`QueryReply::into_response`) remains cfg-gated on
// `codec-response` — the dispatch / loopback / staging paths stage
// `QueryReply` records into a `Vec` without needing `codec-response`,
// so the module body compiles cleanly under any consumer-feature
// subset.
pub mod query;

// R311y39 — the typed `config::WzConfig` runtime config SSOT (§5.23):
// read-at-open handshake mirror + the live interceptor/access-control
// subset, re-applied to the forwarder under `config-mutate-runtime`.
pub mod config;

// R2786 — the `plugins` section of a node's config and upstream's two runtime
// writes to it (a merging insert and a walking remove), each checked by the
// running plugin's validator and announced to the notification plane through
// [`plugins_config::PluginsSink`].
#[cfg(feature = "adminspace-config-hotreload")]
pub mod plugins_config;

// `aggregation/{subscribers,publishers}`: the key expressions a session
// declares its subscribers and publishers under, one declaration per aggregate.
// Held in every build; a build without `keyexpr-includes` refuses a non-empty
// list, having no inclusion test to apply it with.
pub use wz_open_plan::declaration_aggregation;

// `plugins_loading/search_dirs`: the directories a plugin named without a
// `__path__` is searched for in, and the file name it is searched for by. Plain
// data and file-system reads, so the config reader holds it in every build.
pub use wz_open_plan::plugin_search_dirs;

// R311y786 — the connection-retry SCHEDULE (zenoh's `ConnectionRetryPeriod`):
// one transcription of the grow-then-clamp arithmetic, shared by the client
// reconnect supervisor and the router peer auto-reconnect so the two cannot
// drift. The two substrates keep DIFFERENT defaults (pico's constant vs
// zenoh's exponential) because their parity sources differ.
pub mod retry_period;

// R2159 (open-debt item 229) — the connection-retry LIFECYCLE, which is the
// half [`retry_period`] deliberately excludes: zenoh's
// `{connect,listen}.timeout_ms` (how long the phase gets) and
// `.exit_on_failure` (what the host does when it runs out). The schedule says
// how to wait; this says when to stop waiting and whether that ends the
// process.
pub mod startup_phase;

// R311y579 (G8) — the OTHER direction of the same seam: emit the stringly
// JSON5 config a STOCK zenoh node reads, and validate a topology before
// starting one. `WzConfig` is how wz is configured; this is how wz configures
// the zenoh next to it.
#[cfg(feature = "zenoh-config")]
pub use wz_open_plan::zenoh_config;
// The reader's tests that need this runtime (the scheme census, the mapping from `WzConfig`, the
// pubkey loader).
#[cfg(all(test, feature = "zenoh-config"))]
mod zenoh_config_runtime_tests;

// The verdicts of [`zenoh_config`] as FIELDS (a variant name, a
// message, an endpoint, and the node and config key each defect points at)
// for a reader that attaches a reason to the field it is about and so cannot
// take it as a sentence.
#[cfg(feature = "zenoh-config")]
pub use wz_open_plan::zenoh_config_finding;

/// R311y579 (G9) — the raweth (L2) link's TRANSPORT: an `AF_PACKET` socket and
/// the `RawEthIo` seam that lets the framing above it be driven without
/// `CAP_NET_RAW`. Framing SSOT is [`wz_session_core::raweth_link`].
/// Linux-only, like pico's own raweth.
///
/// Round 1998 (item 470) moved the code to `wz-packet-socket` and left this
/// name pointing at it. A re-export rather than a deletion because the path is
/// public API and neither module ever needed this crate — see that crate's
/// docs for why a mandatory `tokio` was the whole cost.
#[cfg(all(feature = "transport-link-raweth", target_os = "linux"))]
pub use wz_packet_socket::raweth_socket;

/// The raweth framing and the `reth/` endpoint it is configured by, for a host that opens a
/// raweth group (open-debt item 911).
#[cfg(feature = "transport-link-raweth")]
pub use wz_session_core::raweth_link;

/// R311y594 (B1) — the LIVE capture source: an `AF_PACKET` tap feeding the
/// same [`wz_capture::Dissection`] a pcap file does, with the KERNEL's
/// timestamp as the observer's clock. Linux-only, and privileged — see the
/// module docs for what it deliberately is not.
///
/// Round 1998 (item 470): re-exported from `wz-packet-socket`, on the argument
/// above.
#[cfg(all(feature = "live-capture", target_os = "linux"))]
pub use wz_packet_socket::live_capture;

// R121k-2 — application-layer remote-declaration registries. Route
// decoded `Declare(Decl*|Undecl*)` records to user-registered
// callbacks. This round lands `RemoteSubscriberRegistry`
// (DeclSubscriber + UndeclSubscriber); R121k-3 adds
// `RemoteQueryableRegistry`, R121k-4 adds `LivelinessRegistry`. The
// dispatch wiring that fans inbound `Declare` envelopes through all
// three lands in R121k-5. See `declare` module doc comment for the
// scope and callback contract.
pub mod declare;

// R121j-6 — application-layer reply registry. Z_get-side mirror of
// [`query::QueryableRegistry`]: routes inbound
// `NetworkMessage::Response(Reply|Err)` and
// `NetworkMessage::ResponseFinal` records to per-rid callbacks
// registered by `z_get`-side callers. Pending entries auto-
// unregister on `ResponseFinal` (zenoh-pico "exactly one Final
// terminates the chain" semantics). See `reply` module doc comment
// for scope, callback shape, and threading.
//
// R311s — module is type-ungated. The `ReplyRegistry` struct, the
// `InboundReply` projection, the `ReplyHandle` opaque, and the
// supporting types are always defined so the type-ungated
// `Session::query` / `Querier` surface compiles unconditionally; the
// wire-dispatch / wire-emit terminal steps inside reply.rs stay
// cfg-gated on the corresponding codec features (codec-response /
// codec-response-final) so feature-OFF builds elide them naturally.
pub mod reply;

// R121k-7 — application-layer observer bundle. Combines the six
// per-domain registries (subscribers, queryables, remote_subscribers,
// remote_queryables, liveliness, replies) plus the queryable side's
// pending-reply / pending-final staging buffers into one cohesive
// struct so production callers drive the whole dispatch graph with
// a single [`observer::ApplicationLayerObserver::dispatch`] call per
// [`session_glue::IterationEvent`]. See `observer` module doc
// comment for the rationale, dispatch flow, and what is NOT in
// scope.
pub mod observer;

// R228 — application-level `session::Session` bundle. Owns an
// outbound `session_glue::SessionLinkActions` handle plus a
// shared `observer::ApplicationLayerObserver` reference so a
// single `session::Session::publish` call routes through both the
// wire-side codec and the in-process subscriber loopback per
// `session::PublishOptions::allowed_destination`. Mirrors
// zenoh-pico's `_z_session_t`. R228 scope: literal-keyexpr Put +
// Del. Aliased publish + full Sample metadata are R229+ carries.
//
// R311mk — gated on `transport-unicast`: the `session::Session` handle
// owns a `session_glue::SessionLinkActions` bundle (the unicast action
// machinery), so it is the unicast-session API surface. A
// `transport-multicast`-only build drives multicast through
// `multicast_glue::drive_multicast_session` over a shared
// `observer::ApplicationLayerObserver` instead of a `Session` handle.
// Unifying multicast under the `Session` handle (the zenoh-cpp
// transport-agnostic-session shape) is a separate north-star cascade.
//
// R311mn (Level B, B2) — gate loosened from `transport-unicast` to
// `any(transport-unicast, transport-multicast)`: the module now also
// compiles in a multicast-ONLY build, where `Session` exposes only the
// transport-agnostic surface (observer / clock / drain_deferred_fires /
// zid) plus the `Session::new_multicast` constructor. The full unicast
// publish / query / declare surface inside the module stays
// `transport-unicast`-gated (it names `session_glue` types); the
// `session_glue` module itself remains `transport-unicast`.
#[cfg(any(feature = "transport-unicast", feature = "transport-multicast"))]
pub mod session;

// The RSA identity a node's document names (`keypair_from_config`), decoded into the key
// the pubkey method is built with. The method and its shared accepted-key set are
// `wz-auth`'s (`wz_auth::pubkey`); this is where the document's reader and that crate
// meet in this runtime. Gated on `access-extauth-pubkey`.
#[cfg(feature = "access-extauth-pubkey")]
pub mod extauth_pubkey_identity;

// R2567 — the SHARED usrpwd credential store (`UsrPwdStore`), the wz analogue
// of zenoh's `RwLock<AuthUsrPwd>`. It carries runtime `add_user` / `del_user`
// and the `user:password` dictionary-file load, both of which need `std` (a
// lock and a filesystem) and so cannot live in the `no_std` session kernel —
// which keeps the `CredentialSource` seam and the pure parser instead. Gated
// on `access-extauth-usrpwd`.
#[cfg(feature = "access-extauth-usrpwd")]
pub mod extauth_usrpwd_store;

// R311y205 (transport-multilink IMPL-1) — the AP-side ephemeral-RSA glue for
// the §5.1 multi-link aggregation feature: the process-wide ephemeral RSA-512
// keypair (`multilink::multilink_keypair`) + the open / accept
// `wz_session_core::extmultilink::MultiLinkDispatch`
// constructors. Injects the concrete (std-only) `PubKeyMethod` into the
// rsa-free session-kernel 0x4 dispatch — the wz analogue of zenoh's
// `MultiLink::make`. Gated on `transport-multilink` (which forwards
// `access-extauth-pubkey`). Not yet wired into the live establishment path
// (IMPL-2).
#[cfg(feature = "transport-multilink")]
pub mod multilink;

// R311y — per-runtime synchronization primitive aliases (`Mutex<T>`,
// `RwLock<T>`) implementing the R311w option (a) decision lock on
// §5.P Mutex/RwLock shape. The tokio profile binds the aliases to
// `std::sync::*`; a future `wz-runtime-embassy::sync` module will
// re-bind the same names to `embassy_sync::*` so cross-runtime call
// sites can switch via cfg gate without renaming. See the module
// doc-comment for the per-runtime alias rationale and the R311z+
// migration roadmap.
pub mod sync;

// R252 — AP-profile concrete impls of the
// `wz_runtime_core::Runtime` and `wz_runtime_core::TimeSource`
// trait contracts authored in R251. `runtime_impl::TokioRuntime`
// spawns tasks via `tokio::task::spawn` and wraps the returned
// `tokio::task::JoinHandle` into a `runtime_impl::TokioJoinHandle`
// that satisfies the trait's `Future<Output = Result<T,
// RuntimeError>>` shape by mapping `tokio::task::JoinError` to
// `wz_runtime_core::RuntimeError::JoinFailed`.
// `runtime_impl::TokioTime` samples a monotonic
// `tokio::time::Instant` for `now_monotonic_ms` and yields via
// `tokio::time::sleep(Duration)` for the async sleep contract. R252
// lands the impl but leaves the 111 std/tokio call sites unchanged;
// R253+ migrate them leaf-first, with `Session` last per the
// §5.P "leaf crates first" guidance.
pub mod runtime_impl;

// Subsystem runtime partitioning — five isolated tokio runtimes (`app`,
// `acc`, `tx`, `rx`, `net`), each with its own worker and blocking-thread
// counts, mirroring zenoh 1.5.0's `zenoh-runtime`.
// [`runtime_impl::TokioRuntime`] spawns onto whichever runtime is ambient, so
// a saturated receive path also starves the transmit path;
// [`runtime_pool::PartitionedRuntime`] is the same
// [`wz_runtime_core::Runtime`] trait bound to one named subsystem instead.
// [`runtime_pool::WzRuntime::block_in_place`] carries the sync-over-async
// bridge's fail-fast guards. Tuning goes through
// [`runtime_pool::RUNTIME_ENV`].
pub mod runtime_pool;

// A job that runs every period on the `net` runtime: the one loop of the advanced publisher's
// heartbeat beacon and of the periodic jobs a C ABI starts on its engine.
pub mod periodic;

// Whether the node's long-running loops still turn: each turns a heartbeat, and one watcher
// thread outside every runtime reports a loop that stopped, with its step, its owner's probe and
// the process's threads.
pub mod liveness;

/// R311il — the engine-free unicast session FSM (the
/// `SessionFsmUnicastState` / `SessionFsmUnicastEvent` enums, the
/// `SessionFsmUnicastActions` host trait, and `SessionFsmUnicastPolicy<A>`)
/// now lives in [`wz_session_core::session_fsm_unicast`] (committed under
/// `out/wz-session-core/` via the `xtask` codegen SSOT (R311y22b), gated
/// `session-unicast`, mirroring the reassembly and scouting FSMs). This crate re-exports it
/// under the same `session_fsm_unicast` module path so every
/// `crate::session_fsm_unicast::…` and
/// `wz_runtime_tokio::session_fsm_unicast::…` callsite is unchanged. The
/// host side ([`session_glue::SessionActionsBinding`] impl plus the drive
/// loop) owns every session deadline and the §2.7 admission guards.
///
/// R311cb — `transport-unicast` is FOUNDATIONAL: it gates this re-export
/// and the entire `session_glue` (which names the `SessionFsmUnicast`
/// event/policy types). cfg-off is intentionally not buildable until
/// transport-multicast (reserved) introduces an alternate FSM; default-on
/// keeps the AP path compiling and gives the future multicast cascade a
/// single edit point.
///
/// R311ml — the R311cb "cfg-off is intentionally not buildable" clause is
/// SUPERSEDED. R311mk structurally decoupled transport-multicast from
/// transport-unicast, so a transport-multicast-only build (transport-unicast
/// OFF) now compiles and drives multicast via
/// [`multicast_glue::drive_multicast_session`] — it simply never names the
/// unicast FSM. `transport-unicast` still gates this re-export + `session_glue`
/// because they name the `SessionFsmUnicast` types, but it is no longer
/// FOUNDATIONAL-as-in-unconditional: transport-multicast is an
/// independently-composable catalog atom (guarded by Layer C4e). Unifying
/// multicast under the [`session::Session`] handle (so a multicast-only build
/// also yields a `Session`, not just the standalone drive loop) is the Level B
/// north-star cascade.
#[cfg(feature = "transport-unicast")]
pub use wz_session_core::session_fsm_unicast;

// R311ik — scouting FSM <-> multicast-link glue (active mode),
// engine-free. The SCE-generated FSM (the `ScoutingActions` trait,
// `ScoutingPolicy<A>`, and the state/event enums) now lives in
// `wz_session_core::scouting` (the FSM was lifted out of this crate into
// the runtime-agnostic core; R311y22b committed it under
// `out/wz-session-core/` via the `xtask` SSOT, mirroring the reassembly
// slot FSM). This module is the host side: the `ScoutingActions` trait
// impl that stages Scout/Hello bytes + the async scout->hello drive loop
// that owns the scout deadline. No Lua engine is involved.
#[cfg(feature = "scouting-active")]
pub mod scouting_glue;

// R2611 — the ASK side of that window, over every multicast-capable interface
// instead of the one the kernel's default route picks. Gated on
// `scouting-active` ALONE, and not additionally on `link-interfaces`, because
// the addresses are a PARAMETER: enumeration is the caller's (it needs libc,
// which an embedded scouting profile must not pay for), exactly as the
// responder half takes its `locals` rather than resolving them.
#[cfg(feature = "scouting-active")]
pub mod scouting_fanout;

// R311y846 — the ANSWERING half of multicast scouting: the socket loop that
// replies to a Scout with this node's Hello. Gated separately from
// `scouting-active` on purpose rather than folded into it: the two are opposite
// directions and a node genuinely wants one without the other. A wz peer that is
// told its endpoints still has to be FINDABLE by the stock zenoh peers around it
// (responder, no initiator); an embedded node that discovers a router and never
// needs to be discovered itself is the reverse. Folding them would also make the
// responder drag in `sce-rust-runtime`, which it has no use for — the decision it
// makes has no states (see `wz_session_core::scout_responder`).
#[cfg(feature = "scouting-responder")]
pub mod scouting_responder;

// R2141 (open-debt item 223) — the DIALLING half of multicast scouting: scout the
// group and open a session to each responder the `scouting/multicast/autoconnect`
// policy admits. zenoh's `Runtime::autoconnect_all`, which wz had no counterpart
// for; `scouting_glue` resolves ONE locator for a one-shot session and
// `scouting_responder` answers without dialling, so neither of them is this.
//
// Gated on `scouting-active` (it scouts), `routing-accept` (it posts a
// `DialIntent`, a type the accept loop owns) and the routing-graph crate (it
// reads the `AutoConnect` policy out of it), which `routing-peer` pulls and so
// does `zenoh-config`. A build with the first and neither of the others could
// scout but would have nowhere to send an intent, so composing it there would be
// the half-a-pair shape.
//
// R3070 -- `zenoh-config` joined `routing-peer` as a way to have the graph crate,
// because a host that is not the peer mesh loop drains the intents too: the C ABI
// dials what its session finds, face by face, on its own drive task. It stated
// `routing-peer` as the only owner of the intent before it had a second one, and
// the module needs nothing of that feature but the dependency it brings.
#[cfg(all(
    feature = "scouting-active",
    feature = "routing-accept",
    any(feature = "routing-peer", feature = "zenoh-config")
))]
pub mod scouting_autoconnect;

// R3074 -- the gossip plane: how two peers that each hold a link to a third come to dial each
// other, over the graph crate's single-hop gossip and nothing of the routing mesh around it.
// Its own feature, and not `routing-peer`, because a host that only wants to be introduced
// should not carry the data and query plane that feature pulls; the dials it posts are the
// `routing-accept` module's `DialIntent`s, which the same feature names.
#[cfg(feature = "routing-gossip")]
pub mod gossip_plane;

// R2570 — the MULTI-PEER arm of static mode: a static deploy brought up as a
// whole peer face set rather than as one session. pico dispatches a static
// deploy on the node's mode and gives a PEER every configured locator (the
// `_z_add_peers` tail of `_z_open_locators_peer`); wz's entire `scouting-static`
// runtime surface was the single-session opener, which is pico's CLIENT arm, so
// a peer-mode deploy naming three locators held one and dropped two.
//
// Gated on `scouting-static` (it reads the deploy) AND `routing-peer` (it feeds
// the mesh face loop, which IS wz's multi-peer transport) — the same pairing
// `scouting_autoconnect` carries, for the same reason: a build with the first
// and not the second could resolve a deploy and would have nowhere to hold it.
#[cfg(all(feature = "scouting-static", feature = "routing-peer"))]
pub mod scouting_static;

// Round C — multicast transport drive loop (the AP host loop that drives
// the `wz-session-core` `MulticastDispatcher` over a UDP-multicast link:
// periodic JOIN beacon, RX classify -> dispatch, lease sweep). Gated on
// `transport-multicast` (the §5.1 atom forwarding to `session-multicast`).
#[cfg(feature = "transport-multicast")]
pub mod multicast_glue;

// R2937 — a multicast group's transmission pipeline as its producers push onto
// it, and the drive loop's side of one attached link. A plain comment, not an
// outer doc: the module documents itself with `//!`, and an outer doc here
// would make rustdoc resolve that inner doc's links from the crate root.
#[cfg(feature = "transport-multicast")]
pub mod multicast_pipeline;

// Open-debt item 911 — a multicast group over raw Ethernet, the link zenoh-pico's raweth
// transport runs on, as a group face drives it. Linux-only, as pico's raweth is.
#[cfg(all(
    feature = "transport-link-raweth",
    feature = "transport-multicast",
    target_os = "linux"
))]
pub mod raweth_group;

// R311di-4 — Reliability moved to wz-session-core::reliability; the
// re-export keeps every `wz_runtime_tokio::Reliability` external
// callsite (9 caller files across tests / wz-integration-tests /
// wz-ap-demo) verbatim across the migration.
pub use wz_session_core::reliability::Reliability;

// R311di-5 — TxFrame / RxFrame / LinkEvent / LostCause moved to
// wz-session-core::link; tokio-specific LinkDriver trait + driver
// impls (TcpDriver / UdpDriver) stay in this crate. Re-exports keep
// every external callsite (`wz_runtime_tokio::{TxFrame, RxFrame,
// LinkEvent, LostCause}`) verbatim across the migration.
pub use wz_session_core::link::{
    LinkEvent, LostCause, RxBytes, RxFrame, RxStorage, ShmChunkView, TxFrame,
};

/// What a link ended by `error` lost its link for: the host's number the error carries, read by
/// the one table both engines read a socket's failure through (`wz_link_cause`); for an error that
/// carries none, the kind `std` names it by where that kind is one of the table's, and otherwise a
/// failure with no number. Built where its callers are: a TCP link's framed poll and a face pump's
/// link, and a UDP link's driver and pipeline (a link over the program's transport is a TCP one).
#[cfg(any(feature = "transport-link-tcp", feature = "transport-link-udp"))]
pub(crate) fn lost_of_io(error: &std::io::Error) -> LostCause {
    // The end of a link over the program's transport, told as the cause its end was decided by.
    #[cfg(feature = "transport-link-app")]
    if let Some(end) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<crate::app_link::LinkEnd>())
    {
        return end.0;
    }
    if let Some(code) = error.raw_os_error() {
        return LostCause::OsError(code);
    }
    let cause = wz_link_cause::LinkCause::of_io_error(error);
    match cause.kind {
        wz_link_cause::LinkCauseKind::Other | wz_link_cause::LinkCauseKind::Unstated => {
            LostCause::OsError(0)
        }
        _ => LostCause::Stated(cause),
    }
}

#[cfg(all(
    test,
    any(
        all(
            feature = "transport-unicast",
            feature = "transport-link-tcp",
            any(unix, windows)
        ),
        feature = "transport-link-app"
    )
))]
mod lost_of_io_tests {
    use super::{lost_of_io, LostCause};
    use std::io::{Error, ErrorKind};
    use wz_link_cause::{LinkCause, LinkCauseKind};

    /// A socket's failure keeps the host's number it carries; one with none keeps the kind `std`
    /// names, when the table has that kind, and is a failure with no number otherwise. Turned red by
    /// a number dropped, or a kind read as another.
    #[test]
    fn an_io_error_is_kept_by_its_number_or_its_kind() {
        assert_eq!(
            lost_of_io(&Error::from_raw_os_error(104)),
            LostCause::OsError(104)
        );
        assert_eq!(
            lost_of_io(&Error::from(ErrorKind::ConnectionReset)),
            LostCause::Stated(LinkCause::new(LinkCauseKind::Reset, 0))
        );
        assert_eq!(
            lost_of_io(&Error::from(ErrorKind::UnexpectedEof)),
            LostCause::Stated(LinkCause::new(LinkCauseKind::ClosedByPeer, 0))
        );
        assert_eq!(
            lost_of_io(&Error::other("no number")),
            LostCause::OsError(0)
        );
    }
}

// R311et — canonical split-link session-open transport pipeline. Lifts the
// read/write-split + writer-task idiom (originally `wz-ap-demo`'s
// `link_driver.rs`) into the library so the production session-open path
// has a single home, parameterised by transport.
//
// The session FSM needs the link in two shapes at once — an async
// `&mut LinkDriver` for the inbound poll loop
// (`session_glue::drive_session_until_terminal`) and a sync
// `Arc<dyn BoxedLinkDriver>` for the outbound `send_blocking` fired from
// Lua script-action handlers. A single `TcpStream` cannot satisfy both, so
// this module splits it into an `link_pipeline::TcpReadDriver` (owns the
// read half) plus an `stream_link::StreamWriteDriver` (a non-blocking
// channel enqueue) drained by a dedicated `stream_link::writer_task`.
// The channel decouples the sync-action / async-runtime boundary WITHOUT
// `Handle::block_on` (the `session_glue::TokioLinkDriverAdapter` path
// carries a documented current-thread-runtime deadlock hazard and has
// never driven a full bidirectional session); this split is the model the
// production AP path actually uses.
//
// R311oa — the transport-NEUTRAL byte-stream machinery (the read/write
// drivers + the StreamEnvelope `writer_task`) lives once in
// `stream_link`; `link_pipeline` (TCP) and `tls_pipeline` (TLS) carry
// only their dial/split and instantiate the shared drivers, so a TLS link
// frames identically to a TCP link with no duplicated impl.
//
// R311y519 — the outbound writer's lifecycle (the sealable queue + the handle
// that seals it), shared by EVERY pipeline that spawns a writer task. Gated on
// the union of those pipelines' own keys rather than on `transport-link-tcp`,
// for the same reason `iface_bind` above is: a udp-only or serial-only build
// spawns a writer and must still reach the seal, and tcp is not implied by
// either. Each arm is named explicitly instead of relying on the tls->tcp /
// quic-datagram->quic implications, so a change to those does not silently
// remove a pipeline's queue.
//
// R2929 — and `transport-multicast`: the multicast drive loop writes through a
// transmit task over these lanes, and that module builds without any link key
// (the join-only transport subset).
#[cfg(any(
    feature = "transport-multicast",
    feature = "transport-link-tcp",
    feature = "transport-link-tls",
    feature = "transport-link-udp",
    feature = "transport-link-serial",
    feature = "transport-link-ws",
    all(feature = "transport-link-unixsock", unix),
    feature = "transport-link-vsock",
    feature = "transport-link-unixpipe",
    feature = "transport-link-quic",
    feature = "transport-link-quic-datagram",
))]
pub mod writer_queue;

#[cfg(feature = "transport-link-tcp")]
pub mod stream_link;

// R2750 — the question `stream_link` bounds its reader parameter on: "can a
// ring read my bytes, and through which descriptor". Gated exactly like that
// one consumer, which is also the module that makes the answer load-bearing.
//
// ⚠ NO `///` HERE, DELIBERATELY — see [`link_rx_window`]'s declaration for the
// finding: rustdoc merges a declaration doc with the module's `//!` block and
// resolves the result in the OUTER scope, where the module's own items are not
// in scope, and the doc-link budget counts every link that then fails.
#[cfg(feature = "transport-link-tcp")]
pub mod link_ring_fd;

// R2740 — the buffer SOURCE `poll_framed` fills, upstream's `recv_batch`
// `buff: C` parameter. Gated exactly like its one consumer: the framing state
// machine and its `ReadState` are `transport-link-tcp`, and an arena with no
// reachable filler is a type nobody selects.
#[cfg(feature = "transport-link-tcp")]
pub mod frame_arena;

// R2747 — frame boundaries over bytes a reader did NOT size, which is the one
// thing `poll_framed` cannot express and the one thing a registered-slot read
// needs. Gated like the framing loop it is the counterpart to.
//
// ⚠ NO `///` HERE, DELIBERATELY. rustdoc MERGES a module's declaration doc
// with its `//!` block and resolves the result in the OUTER scope, where the
// module's own items are not in scope — `frame_arena` and `link_rx_arena` each
// carry that finding, and each pays for it by spelling every link in full. A
// declaration with no doc leaves the `//!` resolving in its own scope, so the
// module documents itself in one place with short links.
#[cfg(feature = "transport-link-tcp")]
pub mod link_rx_window;

#[cfg(feature = "transport-link-tcp")]
pub mod link_pipeline;

// R2590 — the `iface` / `bind` / `dscp` socket options of a link, resolved per
// scheme and side the way each upstream link reads them, and applied to the
// socket before it binds or connects. Gated like `iface_bind`, whose device
// syscall it calls, on the union of the link backends that build a socket.
#[cfg(any(
    feature = "transport-link-tcp",
    feature = "transport-link-udp",
    feature = "transport-link-quic",
    feature = "transport-link-ws"
))]
pub mod link_socket;

// R311y236 — the `#iface=` SO_BINDTODEVICE honor helper. Lives at the crate
// root (NOT the `transport-link-tcp`-gated `link_pipeline`) because
// `udp_pipeline` + `quic_pipeline` also call it and do NOT imply tcp — a
// udp-only / multicast-udp build would otherwise fail to find `link_pipeline`
// (the R311y236 push caught this: Layer C1v / C4e E0433). Gated on the union of
// its caller backends — tcp/udp/quic use `bind_socket_to_device`; tcp/ws use
// `connect_tcp_bound` (`transport-link-ws` does NOT pull tcp, unlike tls, so ws
// must reach the connect helper without the tcp `link_pipeline`); tls implies
// tcp, quic-datagram implies quic. So it is never dead-code when no link builds.
#[cfg(any(
    feature = "transport-link-tcp",
    feature = "transport-link-udp",
    feature = "transport-link-quic",
    feature = "transport-link-ws"
))]
pub(crate) mod iface_bind {
    use std::io;

    /// Bind a socket to a named NIC (`SO_BINDTODEVICE`), the honor half of the
    /// `#iface=<name>` locator config ([`wz_session_core::locator`]).
    ///
    /// Three arms: (1) `locator-iface` + Linux/Android performs the real
    /// `SO_BINDTODEVICE` (via the feature-pulled `socket2`); (2) `locator-iface`
    /// off-platform warns (the syscall is Linux/Android-only, mirroring
    /// zenoh-util's non-Linux stub); (3) without the `locator-iface` feature the
    /// bind is not compiled in, so a parsed `#iface=` warns rather than silently
    /// connecting unbound. The PARSE of `#iface=` is always-on (foundational);
    /// only the honor is the gated atom.
    #[cfg(all(
        feature = "locator-iface",
        any(target_os = "linux", target_os = "android")
    ))]
    pub(crate) fn bind_socket_to_device<S: std::os::fd::AsFd>(
        sock: &S,
        iface: &str,
    ) -> io::Result<()> {
        socket2::SockRef::from(sock).bind_device(Some(iface.as_bytes()))
    }

    /// `locator-iface` on, off-platform: `SO_BINDTODEVICE` is Linux/Android-only,
    /// so warn and connect unbound (zenoh-util's non-Linux stub warns too).
    #[cfg(all(
        feature = "locator-iface",
        not(any(target_os = "linux", target_os = "android"))
    ))]
    pub(crate) fn bind_socket_to_device<S>(_sock: &S, iface: &str) -> io::Result<()> {
        log::warn!("wz: locator #iface={iface} ignored (SO_BINDTODEVICE is Linux/Android-only)");
        Ok(())
    }

    /// Without the `locator-iface` feature the honor is not built (no `socket2`
    /// dep); a parsed `#iface=` warns so it is never a silent
    /// configured-but-unbound trap. Enable `locator-iface` to honour it.
    #[cfg(not(feature = "locator-iface"))]
    pub(crate) fn bind_socket_to_device<S>(_sock: &S, iface: &str) -> io::Result<()> {
        log::warn!("wz: locator #iface={iface} ignored (build without the locator-iface feature)");
        Ok(())
    }

    /// R311y236 — the shared TCP-connect primitive behind
    /// [`crate::link_pipeline::dial_tcp`] / [`crate::tls_pipeline::dial_tls`] /
    /// [`crate::ws_pipeline::dial_ws`]: a plain [`tokio::net::TcpStream::connect`]
    /// when no `#iface=` bind is requested, else a `TcpSocket` whose device is set
    /// BEFORE connect (SO_BINDTODEVICE steers the SYN's egress route, so it must
    /// precede the connect — the reason a bound dial cannot use the socket-less
    /// `TcpStream::connect`). Lives here (not in the `transport-link-tcp`-gated
    /// `link_pipeline`) because `ws_pipeline` reaches it WITHOUT pulling tcp;
    /// gated on its callers (tcp / tls->tcp / ws) so it is not dead in a
    /// udp/quic-only build. Uses tokio's `TcpStream`/`TcpSocket` (never
    /// feature-gated — only the `link_pipeline` MODULE is).
    /// R2355 — the tuning is applied INSIDE this primitive rather than by each
    /// caller. It used to be the caller's own step, and two of the four callers
    /// never took it ([`crate::ws_pipeline::dial_ws`],
    /// [`crate::tls_pipeline::dial_tls`]); an SSOT a caller has to remember is
    /// not one. Every TCP-backed wz dial now leaves this function tuned by
    /// construction, so a fifth link family over TCP cannot reintroduce the gap
    /// by omission.
    ///
    /// R2590 — the whole [`crate::link_socket::LinkSocket`] is applied here, not
    /// only the device: the DSCP before connect, and a dial `bind` as the local
    /// address, refused when its family differs from the peer's with upstream's
    /// words (`io/zenoh-link-commons/src/tcp.rs`
    /// @ `"Protocols must match: Cannot bind to IPv6 {local} and connect to IPv4 {dest}",`).
    /// The socket is always built explicitly now; the socket-less
    /// `TcpStream::connect` arm is gone, so every dial takes the one path
    /// upstream's `TcpSocketConfig::new_link` takes.
    #[cfg(any(feature = "transport-link-tcp", feature = "transport-link-ws"))]
    pub(crate) async fn connect_tcp_bound(
        addr: std::net::SocketAddr,
        link_socket: &crate::link_socket::LinkSocket<'_>,
    ) -> io::Result<tokio::net::TcpStream> {
        use std::net::SocketAddr;
        use tokio::net::TcpSocket;
        let socket = match addr {
            SocketAddr::V4(_) => TcpSocket::new_v4()?,
            SocketAddr::V6(_) => TcpSocket::new_v6()?,
        };
        link_socket.configure_stream(&socket, addr)?;
        if let Some(local) = link_socket.bind() {
            let mismatch = match (local, addr) {
                (SocketAddr::V6(_), SocketAddr::V4(_)) => Some(("IPv6", "IPv4")),
                (SocketAddr::V4(_), SocketAddr::V6(_)) => Some(("IPv4", "IPv6")),
                _ => None,
            };
            if let Some((local_family, peer_family)) = mismatch {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "Protocols must match: Cannot bind to {local_family} {local} and connect to {peer_family} {addr}"
                    ),
                ));
            }
            socket.bind(local)?;
        }
        let stream = socket.connect(addr).await?;
        configure_tcp_stream(&stream);
        Ok(stream)
    }

    /// Apply zenoh's per-link TCP socket tuning to a freshly connected /
    /// accepted stream: `TCP_NODELAY` on — disable Nagle so every wz frame
    /// ships at once, the low-latency posture zenoh sets on every TCP-backed
    /// link. Upstream applies it inside each link family's SHARED dial+accept
    /// constructor, which is why all three families have it:
    /// `io/zenoh-links/zenoh-link-tcp/src/unicast.rs`
    /// @ `socket.set_nodelay(true)`,
    /// `io/zenoh-links/zenoh-link-tls/src/unicast.rs`
    /// @ `tcp_stream.set_nodelay(true)`,
    /// `io/zenoh-links/zenoh-link-ws/src/unicast.rs`
    /// @ `get_stream(&socket).set_nodelay(true)`.
    ///
    /// R2355 — these are the REPO paths, not the `zenoh-link-*-<version>/src/..`
    /// registry ones this round first wrote. The citation gate's population is
    /// rooted at the pin's top-level directories, so a registry-layout path
    /// matches no root and lands in NO bucket: not anchored, not line, not bare,
    /// not even a root-less candidate. The claims were true either way; they
    /// were graded by nothing, which is the same shape that once hid
    /// twenty-four `zenoh-ext/..` citations.
    ///
    /// R2355 — this MOVED here from the `transport-link-tcp`-gated
    /// `link_pipeline`, for exactly the reason [`connect_tcp_bound`] already
    /// lived here: `transport-link-ws` does NOT pull tcp, so a tuning function
    /// only the tcp module could name is a tuning function ws could not take.
    /// Its callers were `dial_tcp` / `dial_tcp_host` and
    /// [`crate::link_pipeline::accept_tcp_on`], which made the ACCEPT side
    /// uniform across tcp/ws/tls (all three accept through `accept_tcp_on`)
    /// while the DIAL side was not: `dial_ws` and `dial_tls` reach TCP through
    /// [`connect_tcp_bound`] and neither applied it, so a wz ws or tls DIALER
    /// ran with Nagle ON where zenoh runs with it off — visible as added
    /// latency on small frames, and invisible to every test, since a link with
    /// Nagle on still carries every byte.
    ///
    /// Best-effort, matching zenoh (which `tracing::warn!`s and continues): a
    /// nodelay-set failure is logged and the link proceeds — Nagle-on is a
    /// latency degradation, not a correctness failure. The warning is the one
    /// log this otherwise-quiet primitive emits, and only on the abnormal path.
    ///
    /// `SO_LINGER` is DELIBERATELY NOT set, diverging from zenoh's
    /// `set_linger(10s)`: `tokio::net::TcpStream::set_linger` is deprecated
    /// because SO_LINGER makes `close()` BLOCK the worker thread on drop — a
    /// footgun in an async runtime. zenoh's synchronous socket layer can afford
    /// it; wz on tokio must not blindly mirror it. The graceful-close intent
    /// (drain tail bytes before teardown) is already served at the application
    /// layer by wz-ap-demo's R292 teardown chain (writer drain + Close frame),
    /// and a normal non-linger close still lets the kernel background-deliver
    /// queued bytes, so nothing is lost — only the thread-blocking drop is
    /// avoided.
    ///
    /// Distinct from R311pz's reverted `SO_REUSEADDR`: tokio's `TcpStream` does
    /// NOT set nodelay by default, so this closes a REAL behavioral parity gap
    /// — and a non-vacuous one (a unit reads `nodelay()` back and distinguishes
    /// set-from-unset precisely because tokio's default is off).
    #[cfg(any(feature = "transport-link-tcp", feature = "transport-link-ws"))]
    pub(crate) fn configure_tcp_stream(stream: &tokio::net::TcpStream) {
        if let Err(e) = stream.set_nodelay(true) {
            log::warn!("wz tcp: set_nodelay(true) failed (Nagle stays on): {e}");
        }
    }
}

// R311ez — datagram sibling of `link_pipeline` (UDP). A UDP socket is
// not split into owned read/write halves; the one socket is shared via
// `Arc` to back the inbound `udp_pipeline::UdpReadDriver` and the
// outbound `udp_pipeline::udp_writer_task`. `dial_udp` binds an
// ephemeral local socket; `wire_udp_socket` shares it into the
// read-driver / write-driver / writer-task triple the session FSM
// consumes. One datagram is exactly one wire message (no length-prefix
// envelope — UDP preserves boundaries).
#[cfg(feature = "transport-link-udp")]
pub mod udp_pipeline;

// The `datagram-fragment-pacing` policy at the writers of the two datagram links it paces: the
// UDP unicast writer and the multicast transmit task.
#[cfg(any(feature = "transport-link-udp", feature = "transport-multicast"))]
pub mod datagram_pacing;

// R311nv — host tty backend for the SERIAL link (the 2nd layer of the
// R311nt 2-layer split; the transport-agnostic framing/handshake logic is
// `wz_session_core::serial_link`). `dial_serial`/`accept_serial` open the
// tty (`tokio_serial`) + drive the link handshake; `wire_serial_stream`
// splits the connected stream into the read/write-driver + writer-task
// triple the session FSM consumes, COBS-framing each payload via the R311ns
// serial codec. Gated `transport-link-serial` only — the drivers compile
// standalone; the `session_open` DialedLink::Serial integration rides the
// `transport-link-tcp`-gated session-open module as an additive serial arm.
#[cfg(feature = "transport-link-serial")]
pub mod serial_pipeline;

// R311oa — TLS-over-TCP backend for the TLS link. `dial_tls`/`accept_tls`
// run the rustls client/server handshake; `wire_tls_stream` splits the
// secured stream into the read/write-driver + writer-task triple the session
// FSM consumes, reusing the TCP pipeline's `StreamEnvelope` framing
// (`link_pipeline::writer_task` + `poll_framed`) — a TLS link frames
// identically to TCP, differing only in the stream type. Gated
// `transport-link-tls` (which forwards `transport-link-tcp`); the
// `session_open` DialedLink::Tls integration rides the
// `transport-link-tcp`-gated session-open module as an additive TLS arm,
// exactly like serial.
#[cfg(feature = "transport-link-tls")]
pub mod tls_pipeline;

// R311og — PEM cert/key material loader for the TLS link. Where
// `tls_pipeline` runs the handshake over a rustls config, this module BUILDS
// that config from the on-disk PEM an application supplies — the production
// answer to "where do the certs come from" (the e2e tests' `rcgen` fixture is
// test-only). `client_config_from_pem` / `server_config_from_pem` parse a PEM
// cert chain + private key (+ optional CA bundle) into the rustls
// `tls_pipeline`-ready `ClientConfig` / `ServerConfig`; the optional
// client-auth / client-CA arguments are the mTLS knob (the client presents a
// cert, the server requires + verifies one), and the client builder's
// `ServerNameVerification` argument is the verify-name knob (require the cert
// SAN to match the dialed name, or accept any CA-chained name). Mirrors
// zenoh-rust `zenoh-link-tls/src/utils.rs` and pico's TLS `session_cfg` cert
// keys (`ROOT_CA_CERTIFICATE` / `CONNECT_CERTIFICATE` / `LISTEN_CERTIFICATE` /
// `ENABLE_MTLS` / `VERIFY_NAME_ON_CONNECT`). Gated `transport-link-tls` OR
// `transport-link-quic` (R311xk — the QUIC link reuses the SAME PEM loaders +
// rustls 0.23 stack; `quic_config` builds its TLS-1.3 + ALPN config on top
// of these loaders).
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
pub mod tls_config;

// R311y578 (G10) — TLS / QUIC session-key export in the NSS key-log format,
// the mechanism that lets wz WITNESS its own encrypted transport rather than
// only assert that the handshake completed (the standing R311y534 debt).
// Off unless the `transport-link-tls-keylog` feature is selected AND
// `SSLKEYLOGFILE` names a destination — both, never either.
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
pub mod tls_keylog;

// R311ob — WebSocket-over-TCP backend for the WS link. The DATAGRAM-flow
// sibling of [`udp_pipeline`], NOT of TCP/TLS: zenoh-pico classes `ws` as
// `Z_LINK_CAP_FLOW_DATAGRAM`, so each batch rides one WebSocket BINARY
// message with no length prefix (the message boundary delimits the frame).
// `dial_ws`/`accept_ws` run the RFC6455 handshake ([`tokio_tungstenite`]);
// `wire_ws_stream` splits the TCP connection into the read driver (which
// reads through tungstenite) and the writer task (which writes the frames the
// write driver built in place, R3264). Reuses neither `stream_link` (no
// StreamEnvelope) nor a codec; the WS protocol layer IS the framing. Gated
// `transport-link-ws`; the `session_open` DialedLink::Ws
// integration rides the `transport-link-tcp`-gated session-open module as an
// additive WS arm, like udp (and — no cert — dials from a `ws/...` locator).
#[cfg(feature = "transport-link-ws")]
pub mod ws_pipeline;

// R311xi — Unix-domain-stream backend for the unixsock link. The local-IPC
// STREAM sibling of `link_pipeline` (TCP), NOT a datagram transport: a unix
// socket is a reliable byte stream (zenoh's `unixsock_stream` link,
// `is_streamed = true`, MTU 65535), so it REUSES `stream_link`'s StreamEnvelope
// framing UNCHANGED — `dial_unixsock`/`bind_unixsock`/`accept_unixsock_on` over
// `tokio::net::UnixStream`/`UnixListener`, `wire_unixsock_stream` splitting the
// owned halves (`into_split`, like TCP). No new codec, no new dep (tokio's
// `net` feature carries the unix types on Unix). Gated `transport-link-unixsock`
// (which forwards `transport-link-tcp` for the shared `stream_link` SSOT); the
// `session_open` DialedLink::Unixsock integration rides the
// `transport-link-tcp`-gated session-open module as an additive arm, like
// serial/tls. A `unixsock-stream/...` locator dials from the locator like
// every other transport (no cert config needed).
//
// R2973 — and gated on `unix` beside the feature, as upstream's link is: its
// implementation module (`io/zenoh-links/zenoh-link-unixsock_stream/src/lib.rs`
// @ `mod unicast;`) is declared under `target_family = "unix"`, so the crate
// builds everywhere and serves `unixsock-stream/` only on a Unix. Without it a Windows build that named the
// feature did not compile at all — twelve errors, measured against the
// `x86_64-pc-windows-gnu` target — where upstream's simply has no such link.
// Every other gate on this feature carries the same `unix` term, so the
// scheme reads as unsupported on Windows instead.
#[cfg(all(feature = "transport-link-unixsock", unix))]
pub mod unixsock_pipeline;

// Links over a transport the program supplies: the port the session calls, the table behind a
// lock, and the stream halves the shared stream pipeline frames over. Documented in its own
// `//!`; see the note at `link_ring_fd`.
#[cfg(feature = "transport-link-app")]
pub mod app_link;

// R311xj — AF_VSOCK backend for the vsock link (VM<->host / VM<->VM). The
// STREAM sibling of `link_pipeline` (TCP) / `unixsock_pipeline`: vsock is a
// reliable byte stream (zenoh's vsock link, `is_streamed = true`, MTU
// `BatchSize::MAX`), so it REUSES `stream_link`'s StreamEnvelope framing
// UNCHANGED — `dial_vsock`/`bind_vsock`/`accept_vsock_on` over a
// `tokio_vsock::VsockStream`/`VsockListener`, `wire_vsock_stream` splitting via
// `tokio::io::split` (the TLS pattern — VsockStream has no owned-half split).
// No new codec. Gated `transport-link-vsock` (forwards `transport-link-tcp` for
// the shared `stream_link` SSOT) AND `target_os = "linux"` (AF_VSOCK is
// Linux-only, via the optional `tokio-vsock` dep — the same platform gate
// zenoh-link-vsock carries). The `vsock/<CID>:<PORT>` locator PARSE is
// platform-independent + ungated in `wz-session-core`; only this dial/accept
// backend is gated. The `session_open` DialedLink::Vsock integration rides the
// `transport-link-tcp`-gated session-open module additively, like tls/unixsock.
#[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
pub mod vsock_pipeline;

// R311y10 — host Unix named-pipe (FIFO) backend. The same-host FIFO sibling of
// `unixsock_pipeline` (AF_UNIX stream): zenoh's `zenoh-link-unixpipe` carries
// a batch over a PAIR of named FIFOs (uplink + downlink), distinct from the
// AF_UNIX socket. wz uses tokio's NATIVE FIFO support (`tokio::net::unix::pipe`
// — `Sender` is `AsyncWrite`, `Receiver` is `AsyncRead`), so a FIFO link reuses
// the shared `stream_link` StreamEnvelope drivers UNCHANGED (a FIFO is a byte
// stream), needing only a one-call `libc::mkfifo` — no `unix_named_pipe` crate,
// no `advisory-lock`, no `AsyncFd` dance. Gated `transport-link-unixpipe`
// (forwards `transport-link-tcp` for the shared `stream_link` SSOT) AND
// `unix`, the host family upstream serves the link on (item 851: this gate was
// `target_os = "linux"` while tokio's `read_write` knob was the only reason, and
// the `O_RDWR` open the knob makes is now made through `std`). The
// `unixpipe/...` locator PARSE is platform-independent + ungated in
// `wz-session-core`; only this dial/accept backend is gated.
#[cfg(all(feature = "transport-link-unixpipe", unix))]
pub mod unixpipe_pipeline;

// R311xk — TLS-1.3 + ALPN-`hq-29` rustls config builders for the QUIC link.
// QUIC mandates TLS 1.3, so its rustls config differs from the TLS link's two
// ways (TLS-1.3-only, ALPN `hq-29`); everything else (PEM loaders, `ring`
// provider, rustls 0.23 stack) is shared with `tls_config`. Gated
// `transport-link-quic`.
#[cfg(feature = "transport-link-quic")]
pub mod quic_config;

// What a node that forwards a message holds while it routes it: the chunks of its
// shared-memory slices. The relay is the router core's, held under this engine's locks as the
// router's engine (`router_forward::router_engine`), so it is built with that router; the
// buffers, the reader and the auth segment it is built on are `wz_shm_host`'s, the one
// shared-memory system of the process both engines use.
#[cfg(all(feature = "transport-shm", feature = "routing-router-hat"))]
pub mod shm_relay;

// The session's use of the shared-memory handoff of a link, over this engine's runtime.
#[cfg(all(test, unix, feature = "session-extshm"))]
mod shm_link_handoff_tests;

// R311xk — host QUIC backend. The STREAM sibling of `tls_pipeline`: zenoh
// carries a batch over ONE bidirectional QUIC stream (uni rejected, bidi=1)
// with the SAME StreamEnvelope length-prefix as TCP/TLS (`is_streamed = true`,
// MTU `BatchSize::MAX`), so it REUSES `stream_link`'s drivers UNCHANGED — a
// `quinn::RecvStream` is `AsyncRead`, a `SendStream` is `AsyncWrite`, and they
// are ALREADY a split pair (no `into_split`/`tokio::io::split`). The endpoint +
// connection ride into the read driver as a keep-alive (QUIC's stream
// references its connection references the endpoint driver). Gated
// `transport-link-quic` (forwards `transport-link-tcp` for the shared
// `stream_link` SSOT, pulls `quinn` + the tls rustls cert stack). Cert config
// is threaded via `DialConfig.quic` (the tls pattern); the `session_open`
// DialedLink::Quic arm rides the `transport-link-tcp`-gated session-open module
// additively, like tls.
#[cfg(feature = "transport-link-quic")]
pub mod quic_pipeline;

// R311y8 — host QUIC unreliable-DATAGRAM backend (RFC9221). The DATAGRAM
// sibling of `quic_pipeline`: zenoh ships `zenoh-link-quic_datagram` beside
// `zenoh-link-quic`, sharing the TLS config but carrying each batch as ONE
// QUIC datagram (`send_datagram`/`read_datagram`, `rel=0`) instead of over a
// bidi stream — the datagram boundary is the framing, so it reuses the UDP
// read/write driver shape (shared `Connection` handle, one datagram = one
// frame), NOT the StreamEnvelope drivers. Gated `transport-link-quic-datagram`,
// which IMPLIES `transport-link-quic` (reuses `quic_config` + the quinn/rustls
// stack); the only new surface is the datagram path + the per-datagram MTU. The
// `session_open` DialedLink::QuicDatagram arm reuses `DialConfig.quic` (same
// cert), like tls/quic.
#[cfg(feature = "transport-link-quic-datagram")]
pub mod quic_datagram_pipeline;

// R2798 — the plaintext QUIC session under reliable UDP: the rustls session
// with every packet and header key replaced by a no-op, so the handshake
// negotiates and the wire carries the bytes as written. PRIVATE to the crate,
// and reachable only through [`udp_reliable_pipeline`], so no encrypted link
// can be configured into it. Gated `transport-link-udp-reliable`.
#[cfg(feature = "transport-link-udp-reliable")]
mod quic_plaintext;

// R2798 — reliable UDP (`udp/...?rel=1`): upstream's
// `LinkUnicastUdpVariant::Reliable`, which is the QUIC stream link under the
// crate-private `quic_plaintext` session. It adds dial and listen primitives that hand
// [`quic_pipeline`]'s seams the plaintext crypto; accept and the stream
// drivers are the QUIC link's. Gated `transport-link-udp-reliable`.
#[cfg(feature = "transport-link-udp-reliable")]
pub mod udp_reliable_pipeline;

// R311eu — mode-agnostic session-open orchestration over the R311et
// `link_pipeline`. `dial_locator` dispatches an `AnyLocator`'s scheme
// to a raw transport (R311nv: TCP/UDP/serial); `connect_and_open_session`
// dials, splits into the pipeline, wires the Initiator FSM, and drives the
// handshake to Established. Gated on `transport-unicast` too because it
// drives the `session_fsm_unicast` FSM.
#[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
pub mod session_open;

/// The link schemes THIS BUILD can bind and dial — the always-compiled way to
/// ask `session_open::COMPILED_IN_LINK_SCHEMES`, which lives behind the same
/// gate as the arms it is derived from.
///
/// R2070 (open-debt item 487) — a caller that judges a config does not
/// necessarily carry the session-open module (`zenoh_config` is gated on
/// `zenoh-config`, which composes no transport), and the honest answer
/// for a build without it is EMPTY: with no `dial_locator` and no
/// `bind_locator` there is no scheme it can open, not even tcp. The two arms
/// repeat the module's own gate on purpose — that is what makes the repeat
/// safe, because a predicate that drifted from the `pub mod` line above would
/// name a module that is not there and fail to compile rather than answer
/// wrongly.
pub fn compiled_in_link_schemes() -> &'static [&'static str] {
    #[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
    {
        session_open::COMPILED_IN_LINK_SCHEMES
    }
    #[cfg(not(all(feature = "transport-link-tcp", feature = "transport-unicast")))]
    {
        &[]
    }
}

/// R311xt — §5.18 time: the [`FallbackStamp`](timestamp_source::FallbackStamp)
/// timestamp-source seam (`time-timestamp-source`, FOUNDATIONAL) plus the
/// optional Hybrid Logical Clock source (`time-hlc`, active). Consumed by
/// [`storage_service`] to stamp un-timestamped captured samples — wz's only
/// auto-stamp site today — so the module is gated on `storage-backend`.
// R311y69 — `timestamp_source` (the §5.18 FallbackStamp seam) gained a
// second consumer: `ext-pubsub-advanced-publisher` stamps every cached
// put through it. R311y98 — a third: the `ext-pubsub-advanced-cache`
// `_time` age filter reads `wall_clock_ntp64()` at query time to resolve
// `now(-age)`. The gate keys on `ext-pubsub-advanced-cache` (which
// `ext-pubsub-advanced-publisher` implies), so the module compiles for any
// of the three consumers (storage-backend OR the advanced cache/publisher).
// R311y450 — a fourth consumer arrived from the OTHER direction: `node_clock`
// reads `wall_clock_ntp64` as the node HLC's physical clock. `time-hlc` already
// implies `storage-backend`, so the gate below covered it transitively; naming
// `time-hlc` explicitly makes the module's availability independent of a feature
// implication a later Cargo.toml edit could drop (the C1ah lane's split into two
// legs exists for exactly that fragility).
#[cfg(any(
    feature = "storage-backend",
    feature = "ext-pubsub-advanced-cache",
    feature = "time-hlc",
    feature = "timestamp-wall-clock"
))]
// The source and the stamper live in `wz-node-time`, which no runtime owns, and are re-exported
// at the path they have always had.
pub use wz_node_time::timestamp_source;

/// R311y450 — §5.18 time: the NODE-scoped HLC ([`node_clock::NodeHlc`]) and its
/// per-role enablement map, wz's mirror of zenoh's `Option<Arc<HLC>>` on the
/// Runtime (`zenoh/src/net/runtime/mod.rs:147`). UNCONDITIONAL: `NodeHlc` is
/// zero-sized without `time-hlc`, so the storage stamper and both forwarders hold
/// one with no cfg at the field or at any constructor — the alternative pushes the
/// feature split into six call sites. It lives in `wz-node-time` and is re-exported here at the
/// path it has always had.
pub use wz_node_time::node_clock;

// The time base a program supplies, which a `runtime_impl::TokioTime` made over it reads and
// waits on in place of tokio's clock. It lives in `wz-node-time`, beside the node's other times,
// and is re-exported for the ABI model above this crate, which opens a session on it.
#[cfg(feature = "program-time")]
pub use wz_node_time::time_base;

// R311uy — the storage service DRIVER (§5.11 storage, atom 3/4): the AP
// tokio binding for the runtime-agnostic storage kernel. A
// `storage_service::StorageService` declares a capture `Subscriber`
// and a complete `Queryable` on a storage keyexpr and drives the
// `wz_storage::storage_state::StorageState` gate (Put / Delete
// capture -> newer-wins; query -> per-key reply). Gated on
// `storage-backend` (which forwards the kernel + `query-queryable`), so a
// profile without storage never compiles the driver.
#[cfg(feature = "storage-backend")]
pub mod storage_service;

// R311y69 — `ext-pubsub-advanced-cache` (§5.25): the publisher-side
// sample ring + the `@adv` queryable answering `_sn` / `_max` recovery
// and history selectors from it.
#[cfg(feature = "ext-pubsub-advanced-cache")]
pub mod advanced_cache;

/// R311y92 (review S1) — the `@adv` key-expr namespace SSOT: the consts +
/// builders shared by the advanced publisher (constructs the `@adv/pub/.../_`
/// KE) and the advanced subscriber (matches it with the recovery / history /
/// heartbeat GETs + the beacon parser), so the namespace has one source of truth.
///
/// It is `wz-ext-pubsub`'s, and the publisher composite that constructs the key
/// is too, so this runtime reads it for the one consumer left in it, the advanced
/// subscriber. R2818 — gated on a consumer's feature, not on a producer's: a
/// `-subscriber` build without recovery referenced a module it had configured out
/// (hosted C1bn, runs 35881424541 and 35886694647). `-recovery` implies
/// `-subscriber`, so naming the subscriber covers it.
#[cfg(feature = "ext-pubsub-advanced-subscriber")]
pub(crate) use wz_ext_pubsub::advanced_ke;

// R311y69 — `ext-pubsub-advanced-publisher` (§5.25): a publisher that
// stamps a per-sample `SourceInfo` sequence number, retains samples in an
// [`advanced_cache::AdvancedCache`], and announces itself with an `@adv`
// liveliness token.
#[cfg(feature = "ext-pubsub-advanced-publisher")]
pub mod advanced_publisher;

// R311y70 — `ext-pubsub-advanced-subscriber` (§5.25): the per-source
// ordering / de-duplication subscriber consuming the `SourceInfo`
// sequence numbers the advanced publisher stamps.
#[cfg(feature = "ext-pubsub-advanced-subscriber")]
pub mod advanced_subscriber;

// R311y97 — `ext-pubsub-group-membership` (§5.25): the live [`group::Group`]
// + its membership tasks (keep-alive beacon, watchdog lease-sweep) over the
// no_std data + bincode wire codec in
// [`wz_session_core::group_membership`]. The wz mirror of zenoh-ext
// `group.rs`; INDEPENDENT of the advanced-pubsub `@adv` family (its own wire
// + the `zenoh/ext/net/group/...` KE namespace).
#[cfg(feature = "ext-pubsub-group-membership")]
pub mod group;

// Round 311vm — the storage-replication DRIVER, digest publisher half
// (§5.11 storage, replication 6/N): the tokio binding that periodically
// publishes this storage's replication
// `wz_storage::storage_replication::Digest` on
// `@-digest/<zid>/<config-fp>` so peer replicas can detect divergence. It
// shares the live `storage_service::StorageService` state (the digest
// reflects the actual stored data), and the spawned publish loop is
// RAII-bound (dropping the `storage_replication_service::DigestPublisher`
// aborts it). Gated on `storage-replication` (implies storage-backend).
#[cfg(feature = "storage-replication")]
pub mod storage_replication_service;

// Round 311 A8c-2a — the storage-aligner DRIVER, ANSWER half (§5.11 storage,
// aligner): the tokio binding that declares a `session::Queryable`
// on this replica's aligner keyexpr (`@zid/<zid>/<config-fp>/aligner`) and
// answers a peer's
// `wz_storage::storage_aligner::AlignmentQuery` with
// the entries it needs to converge. The decode / answer / emit core delegates
// to the no_std kernel
// (`wz_storage::storage_state::StorageState::answer_alignment_query`);
// this module reads the query attachment, locks the shared
// `storage_service::StorageService` state, and emits each response on the
// reply seam. The queryable is RAII-bound (dropping the
// `storage_aligner_service::AlignerService` undeclares it). Gated on
// `storage-aligner` (implies storage-replication).
#[cfg(feature = "storage-aligner")]
pub mod storage_aligner_service;

/// R311y277 — re-export the storage VOLUME registry types (the
/// [`storage_volume::Volume`] trait + the in-memory [`storage_volume::MemoryVolume`])
/// so a consumer hosting a [`storage_manager_service::RuntimeStorageManager`] can
/// register a volume (`register_volume("mem", Box::new(MemoryVolume))`) via the
/// stable `wz::runtime_tokio::*` surface, without a direct wz-session-core dep. Gated
/// with the storage_volume module's own `storage-backend` SSOT gate in wz-session-core
/// (the demo's `--storage-host` mode is the first such consumer).
#[cfg(feature = "storage-backend")]
pub use wz_storage::storage_volume;

// R311y62 — the storage MANAGER DRIVER (§5.24): the AP tokio binding that
// hosts N live `storage_service::StorageService`s over a volume registry.
// A `storage_manager_service::RuntimeStorageManager` reuses the kernel
// volume registry of `wz_storage::storage_manager` for volume
// registration + backend creation, then declares one live StorageService per
// `wz_storage::storage_config::StorageConfig` and holds
// it by name — the live-service counterpart of the sync kernel manager (which
// holds bare backends). Dropping the manager undeclares every hosted storage
// (each StorageService's RAII Drop). Gated on `storage-mgr-multi-storage-host`
// (which pulls wz-storage for the kernel manager and `storage-backend` for the
// service).
#[cfg(feature = "storage-mgr-multi-storage-host")]
pub mod storage_manager_service;

// R311wt slice 4 — the storage garbage-collection DRIVER (§5.24
// `storage-mgr-garbage-collection`): the tokio timer binding that periodically
// sweeps stale wildcard-update registry entries out of a storage. A
// `storage_gc_service::GarbageCollector` spawns a loop that, every
// `config.garbage_collection.period`, locks the shared
// `storage_service::StorageService` state and calls the kernel
// `wz_storage::storage_state::StorageState::collect_garbage`
// with a wall-clock cutoff. Caller-driven + RAII-bound (dropping the collector
// aborts the loop), mirroring `storage_replication_service::DigestPublisher`.
// Gated on `storage-mgr-garbage-collection` (which pulls the kernel sweep +
// `storage-backend` for the shared state).
#[cfg(feature = "storage-mgr-garbage-collection")]
pub mod storage_gc_service;

// R311qa — the multi-peer accept loop: the `routing-router` / `routing-peer`
// foundation. Binds once and holds N concurrent peer faces (bind -> accept
// loop -> per-face open + drive), the increment zenoh's role-agnostic
// `accept_task` provides over the one-shot `session_open` accept. No
// forwarding yet (that is the sibling `routing-routes` atom). Gated on the
// `routing-accept` feature (which pulls `transport-link-tcp` + `transport-unicast`
// + `futures-util`) — a selectable atom both role features compose, not an
// always-on module, so a profile that selects neither role never compiles it
// (nor pays for `futures-util`).
#[cfg(feature = "routing-accept")]
pub mod accept_loop;
// Collision resolution for the accept loop's one face per remote zid: which of two links to one
// node is kept, and when the winner is admitted. A pure state machine, tested without a runtime.
#[cfg(feature = "routing-accept")]
mod link_collision;
// A node's links to each remote node while their handshakes run and after: the admission that
// decides a second link to a held node before it carries anything
// ([`wz_session_core::link_admission::LinkAdmission`]).
#[cfg(feature = "routing-accept")]
pub mod link_registry;

// What an accepting node gives an inbound link before its handshake is complete (upstream's
// `accept_timeout` and `accept_pending`): plain configuration data the open plan reads
// (`wz-open-plan`), so it is not behind `routing-accept` with the loop that reads it.
pub use wz_open_plan::accept_bounds;
// How many links to one peer a face of the build holds, judged where a count is stated: the same
// judgement the open plan refuses a document by.
pub use wz_open_plan::face_links;
// Decision D5 of `docs/session-lifecycle-intent.md` — the peers a face loop is
// told to hold, a node by its zid or a configured endpoint by its locator,
// each driven by its connection machine: a planner that performs the
// machine's duties against the loop's directory, the configured endpoints and
// the retry schedule, and hands the loop the dials, waits and drops to take.
// Gated as the configured connect list is, on the peer loop that dials it:
// upstream retries a configured endpoint for every mode
// (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn peer_connector_retry(`),
// so the re-dial is part of connecting and not of the router's reconcile.
#[cfg(feature = "routing-peer")]
pub mod loop_peers;
// Decision D6 of `docs/session-lifecycle-intent.md` — the board a face loop
// publishes its peer machines' states to, and the lifecycle status query reads.
// Gated as the accept loop that carries it is.
#[cfg(feature = "routing-accept")]
pub mod peer_board;
// R2864 (open-debt item 751) — the pin's region-keyed routing structure
// (`RegionMap`, the `Auto` region set, the hat per region), ported before any
// forwarder routes on it. Gated on `routing-accept`, the lowest routing atom,
// because every node kind builds regions in the pin. The router core's
// (docs/design/t5-router-on-coop.md, step R1), named here at its old path.
#[cfg(feature = "routing-accept")]
pub use wz_router_core::routing_region;

// R2844 — the stats registry of a node, recorded by whatever drives its
// sessions (the face loop, the storage host) where a transport opens and
// closes. Built for a node with either transport plane (R2852); its unicast
// half is gated as the session actions it records from are.
#[cfg(any(feature = "transport-unicast", feature = "transport-multicast"))]
pub mod node_stats;

// The hosted platform's half of the resource snapshot (the observation plane's sampled snapshot):
// what the operating system answers and the task that takes a snapshot on the period. Documented
// in its own `//!`.
#[cfg(feature = "resource-snapshot")]
pub mod resource_snapshot_host;

// The link-state route cores the region-hat forwarder is built from (the data and
// query routes over a `wz_routing_graph` net and its interest tables, the query
// return synthesis, the graph handle). Crate-private: nothing outside the crate
// names a route core. Gated on `routing-router-hat`, the forwarder these cores have
// no caller without.
#[cfg(feature = "routing-router-hat")]
pub(crate) mod linkstate_routes;

// The types a deploy states its routing policy and configuration in: node identity
// and role, the autoconnect policy, the configured link weights and the interceptor
// configuration. Gated on `routing-router-hat`, the forwarder a deploy hands them to.
#[cfg(feature = "routing-router-hat")]
pub mod routing_policy;

// R2721 — the AP binding for the lifecycle grammar's `open` verb: resolve the
// key's target through the link-state directory and ask the face loop to dial
// what that node advertised.
//
// Gated on the INTERSECTION of the four things it joins, because it has no
// parts of its own: the port (`session-close-ingress`), the directory
// (`routing-peer`, which pulls `wz-routing-graph`), the connect-set channel
// (`routing-accept` for the types and `router-connect-reconcile` for the
// `Add` variant), and the locator parse (`transport-link-tcp` +
// `transport-unicast`, which gate `session_open`). A build missing any one of
// them cannot open by zid and says so through the `None` opener instead.
#[cfg(all(
    feature = "session-close-ingress",
    feature = "routing-peer",
    feature = "routing-accept",
    feature = "router-connect-reconcile",
    feature = "transport-link-tcp",
    feature = "transport-unicast"
))]
pub mod session_lifecycle_open;

// Who is on the other end of a client session's link, as the §5.16 enforcer reads it. A router's
// faces read the same through the router core (`wz_router_core::face`).
#[cfg(feature = "access-acl")]
pub(crate) mod peer_identity;

// R311y108 — §5.21 router-hat slice 1a: the DUAL-mesh router forwarder. A 4th
// `accept_loop::FaceForwarder` (`RouterForwarder`) that ports
// zenoh `hat/router`'s two link-state graphs — `routers_net` (Router-tier
// faces) + `linkstatepeers_net` (Peer-tier faces) — distinct from the
// single-net forwarder it was built on (retired at item 751 step 7c-2). Slice 1a
// is the topology-STATE half: dual-net register/deregister/OAM-ingest with a
// TIER-SCOPED flood (the two graphs never cross-inject). The dual-tier Declare
// INGEST, the cross-tier bubble, route-compute, and master-election are later
// slices. Gated on `routing-router-hat` (which pulls `routing-peer`).
#[cfg(feature = "routing-router-hat")]
pub mod router_forward;

// The loop a router that declared its CPU share closes on the lateness of its keepalive timers:
// it closes the newest sessions when they are late and puts a ceiling on admission where it cut.
#[cfg(all(
    feature = "routing-router-hat",
    feature = "transport-unicast",
    feature = "transport-keepalive"
))]
pub mod capacity_control;

// R311tt — the §5.16 access-control interceptor SEAM: the composable
// message-admission chain (`interceptor::InterceptorChain`) the ACL,
// downsampling, and low-pass enforcers plug into, plus the ACL enforcer
// adapter (`interceptor::access_control::AclInterceptor`). The wz mirror of
// zenoh `net/routing/interceptor/{mod.rs,access_control.rs}`. The seam +
// adapter reference the codec `NetworkMessage` types, so they live in this
// runtime crate and consume the pure `wz_access_control` policy engine (zenoh's
// `authorization.rs`), kept message-type-free in its own crate. Each concrete
// enforcer is an independent §5.16 knob (`access-acl` / `access-downsampling` /
// `access-quota`) so a build composes exactly the admission filters it needs —
// none of them is access control disabled.
//
// R2702 — the seam compiles for a build that enables ANY of those knobs, where
// it used to be gated on `routing-peer` alone. That gate read as "the forwarder
// it gates is routing", and it was true of the CONSUMER rather than of the
// seam: after `interceptor::keyexpr` moved here, nothing under `interceptor/`
// names a routing type. Upstream installs its interceptors with no mode branch
// — they are a sibling field of the per-mode routing state, not something a
// mode selects (`zenoh/src/net/routing/dispatcher/tables.rs` @ `interceptors: interceptor_factories(config)?`)
// — and `access-acl`'s residual named this gate as the reason wz could not.
// `routing-peer` stays in the list because a routing build installs chains on
// its forwarders whether or not it enables a knob: the forwarder fields are
// unconditional and name the chain type. The chain itself is the router core's
// (`wz_router_core::interceptor`, docs/design/tokio-engine-exit.md step T1 (c)):
// this module names it at its old path and holds the document's compile.
#[cfg(any(
    feature = "routing-peer",
    feature = "access-acl",
    feature = "access-downsampling",
    feature = "access-quota"
))]
pub mod interceptor;

/// The time every interceptor context of this engine answers
/// ([`interceptor::InterceptorContext::now`]): one monotonic origin for the whole
/// process, so a chain called through a face, a held route, a group and a client
/// session measures a rate on one clock. Built only with a context that reads it.
#[cfg(any(feature = "routing-router-hat", feature = "access-acl"))]
pub(crate) fn interceptor_now() -> core::time::Duration {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(std::time::Instant::now).elapsed()
}

// P4 linkstate-peer routing (step c3c-3 atom2) — the peer interest table
// `linkstate_interest::LinkstatepeerInterest`: which peers are interested in
// which key expression. ONE generic type the forwarder instantiates per
// interest plane (subscriptions, queryables). zenoh keeps this OFF the topology
// `Network` (it hangs on the routing `Resource`), so wz mirrors that separation
// — the graph is `wz_routing_graph`, these interest sets are the HAT-analogue
// state the forwarder owns. Drives the declaration-filtered data route (atom4)
// / query route by feeding the interested-peer set to `directions_toward`.
// Gated on `routing-peer`.
#[cfg(feature = "routing-peer")]
// Lifted into `wz-router-core` (docs/design/tokio-engine-exit.md, step T1 (b)).
pub use wz_router_core::linkstate_interest;

// R2908 — `route_cache::RouteCache`: the per-(source, keyexpr) route both
// mesh forwarders compute once and reuse until a table it was read from
// changes, upstream's `Routes<T>` on the routing `Resource`. Gated on
// `routing-peer`, with the tables it caches over. The router core's
// (docs/design/t5-router-on-coop.md, step R2), over this engine's locks.
#[cfg(feature = "routing-peer")]
pub mod route_cache {
    //! The router core's route memo ([`wz_router_core::route_cache`]) over this engine's locks
    //! ([`PlainLocks`](crate::sync::PlainLocks)), at the path it had in this crate.

    pub use wz_router_core::route_cache::RouteInputs;

    /// The route memo of a version of the router's tables, its locks this engine's.
    pub type RouteCache<T, S = wz_routing_graph::Zid> =
        wz_router_core::route_cache::RouteCache<T, S, crate::sync::PlainLocks>;
}

// FUTURE-mode subscriber-interest store (R311y146) —
// `future_interest::FutureInterestStore`: which CLIENT faces declared a FUTURE
// (`f()`) subscriber `Interest`, and which `DeclareSubscriber`s wz has pushed back
// to them. The FUTURE half of the interest handshake (the CURRENT half is the
// forwarder `respond_to_interest` dump): a matching subscriber learned LATER is
// proactively pushed so a pub-before-sub publisher's write-filter deactivates.
// zenoh's per-`FaceState` `remote_interests` + `face_hat.local_subs`, bundled per
// face; both forwarders own one. Gated on `routing-peer`.
#[cfg(feature = "routing-peer")]
// Lifted into `wz-router-core` (docs/design/tokio-engine-exit.md, step T1 (b)).
pub use wz_router_core::future_interest;

// P4 linkstate-peer routing (query-routing atom 3) — the pending-query return
// table `linkstate_pending::PendingQueries`: the per-outbound-face `out qid
// -> (inbound face, inbound rid)` map that routes a routed Query's `Response` /
// `ResponseFinal` BACK to the querier across the mesh (the reverse of the
// forward hop, reconstructed from this state, not the topology tree). The wz
// analogue of zenoh's per-`FaceState` `pending_queries`. Gated on
// `routing-peer`.
#[cfg(feature = "routing-peer")]
// Lifted into `wz-router-core` (docs/design/tokio-engine-exit.md, step T1 (b)).
pub use wz_router_core::linkstate_pending;

// R311y512 — §5.21 `routing-interest-pending-gc`: the PENDING-CURRENT-INTEREST
// table `interest_broker::PendingCurrentInterests` a p2p_peer-shaped broker
// keeps while a downstream CLIENT's CURRENT interest is propagated upstream,
// plus the GC that abandons a silent upstream and finalizes the client anyway.
// The interest twin of `linkstate_pending` (which is the QUERY return table):
// both exist so a downstream solicitation terminates even when the node it was
// forwarded to never answers. zenoh
// `dispatcher/interests.rs` (`PendingCurrentInterest` /
// `finalize_pending_interest` / `CurrentInterestCleanup`) driven from
// `zenoh/src/net/routing/hat/peer/interests.rs` @ `fn route_interest`. Gated on
// `routing-interest-pending-gc`, which pulls the forwarder that owns the table.
#[cfg(feature = "routing-interest-pending-gc")]
// Lifted into `wz-router-core` (docs/design/tokio-engine-exit.md, step T1 (b)).
pub use wz_router_core::interest_broker;

// A4b (session-reconnect) — the re-dial + re-handshake supervisor over
// `session_open`: `open_session_with_reconnect` opens the actions bundle
// over the first link, and `ReconnectingSession::drive` places each
// re-dialed link in the bundle's row and re-runs the open loop + declaration replay whenever the steady-state loop
// terminates without the caller's stop signal. zenoh-pico
// `Z_FEATURE_AUTO_RECONNECT` (`_z_client_reopen_task_fn`) parity. Gated
// like `session_open` (it re-runs that module's open loop) plus the
// `session-reconnect` state tier it drives.
#[cfg(all(
    feature = "session-reconnect",
    feature = "transport-link-tcp",
    feature = "transport-unicast"
))]
pub mod reconnect;

// R2376 — the RE-SCOUTING reopen plan (`session-reconnect`), pico's
// `_z_open` scout branch under `_z_client_reopen_task_fn`. Gated like
// [`reconnect`] plus `scouting-active`: the plan drives a real scouting
// cycle, so a build without the scouting FSM has no way to express it.
#[cfg(all(
    feature = "session-reconnect",
    feature = "transport-link-tcp",
    feature = "transport-unicast",
    feature = "scouting-active"
))]
pub mod reconnect_scout;

/// The 4-method `LinkDriver` trait. Matches
/// docs/runtime-crate-tokio.md §2.1. Trust-class flavored variants
/// (untrusted / session_arming / established_session) deferred to
/// later rounds; this baseline assumes established_session
/// (the trust class where all four methods are present).
#[allow(async_fn_in_trait)] // R51: simple trait; refine to Send bounds later
pub trait LinkDriver {
    async fn open(&mut self) -> io::Result<()>;
    async fn send(&mut self, frame: &TxFrame<'_>, reliability: Reliability) -> io::Result<()>;
    async fn close(&mut self) -> io::Result<()>;
    async fn poll_event(&mut self) -> LinkEvent;
}

/// Minimal TCP driver. Reads/writes length-prefixed frames on a
/// single TcpStream using the Zenoh streamed-link wire envelope:
/// **2-byte little-endian length** + payload bytes. This matches
/// zenoh-pico's `_z_link_send_t_msg` /
/// `_z_link_recv_t_msg_cap_flow_stream` (`Z_LINK_CAP_FLOW_STREAM`
/// branch) at zenoh-pico/src/transport/common/{tx,rx}.c with
/// `_Z_MSG_LEN_ENC_SIZE = 2` (zenoh-pico/include/zenoh-pico/
/// protocol/definitions/core.h:32), and bounds the per-frame
/// payload to 65535 bytes which is also the upstream
/// `Z_BATCH_UNICAST_SIZE` ceiling.
///
/// R121h: the wire envelope is now expressed by
/// `sources/codecs/stream_envelope.scxml` (SCE codec_kind) and
/// rendered into `wz_codecs::stream_envelope::StreamEnvelope`. The
/// driver invokes the generated encoder on `send` and the generated
/// decoder on `poll_event` so the codec catalog is the single
/// source of truth for the on-wire shape. The 2-byte prefix read
/// at the start of `poll_event` is unavoidable until SCE exposes a
/// codec-level `MIN_FRAME_BYTES` associated constant (the wire
/// shape needs a length to size the second `read_exact`, and the
/// codec's `decode` requires the full frame in the cursor before
/// it can run). The duplication is bounded to a 2-byte `[u8; 2]`
/// length sniff; the structural decode runs through the codec.
#[cfg(feature = "transport-link-tcp")]
pub struct TcpDriver {
    stream: Option<TcpStream>,
    /// R265 — partial-read state machine for the cancel-safe
    /// poll_event implementation. Carries the in-flight length
    /// prefix or payload bytes across `tokio::select!` cancellations
    /// of `poll_event`, so the next iteration resumes from the
    /// last byte offset rather than re-syncing from a mid-frame
    /// socket cursor. See [`ReadState`] for the state graph.
    read_state: ReadState<frame_arena::LinkFrame>,
    /// R2740 — this link's RX buffers, upstream's per-link pool.
    ///
    /// A FIELD rather than a temporary at the call, because that is what makes
    /// it recycle: an arena built per `poll_event` would hand out a fresh
    /// allocation every frame and be indistinguishable from the `vec![]` this
    /// replaced. Upstream's lives for the whole rx task
    /// (`io/zenoh-transport/src/unicast/universal/link.rs`
    /// @ `async fn rx_task_non_uring(`), which is this driver's own lifetime.
    ///
    /// R2742 — WHICH arena is [`frame_arena::LinkArena`]'s to say, not this
    /// driver's. Under `runtime-zero-copy` it is a handle on the node's
    /// link-RX slot table, so the field is still per link while the STORAGE
    /// behind it is shared; the paragraph above is about where the handle
    /// lives, which is unchanged.
    arena: frame_arena::LinkArena,
}

/// R265 — cancel-safe partial-read state for [`TcpDriver::poll_event`]
/// (the same shape is mirrored on `wz-ap-demo`'s `InboundReadDriver`).
///
/// Background. The `tokio::io::AsyncReadExt::read_exact` future loops
/// internally over `.read()` calls; if its outer future is dropped
/// (e.g. by `tokio::select!` losing the race) any bytes already
/// consumed from the socket are discarded. For a length-prefixed
/// envelope (2 byte length, N byte payload) that means the next
/// poll re-reads from the socket cursor at an offset that no longer
/// aligns with a frame boundary, and the decoder mis-interprets
/// payload bytes as the next frame's length. R264 fixture surfaced
/// this when a sub-second sweep cadence inside `drive_session_until_-
/// terminal` race-cancelled `poll_and_dispatch_one` 10x/s.
///
/// Fix shape. The state machine keeps the partial-read buffers in
/// `&mut self`, and the only `.await` point per state transition is
/// a single `.read()` syscall. `AsyncReadExt::read` is documented as
/// cancel-safe (no bytes consumed if the future is dropped before
/// completion), so dropping `poll_event` mid-state leaves the
/// captured offset / buffer intact for the next invocation.
///
/// R2740 — GENERIC OVER THE FRAME BUFFER, because a frame's storage is now the
/// caller's choice ([`frame_arena::FrameArena`]) rather than a `Vec` the loop
/// conjures. The default keeps every reader that does not care writing
/// `ReadState` unchanged; a reader with a recycling arena names
/// `ReadState<RecycledBuf>` and the state graph below is identical.
#[cfg(feature = "transport-link-tcp")]
pub(crate) enum ReadState<B = Vec<u8>> {
    /// No partial read in flight and nothing read ahead. The next `poll_event`
    /// reads a frame's first bytes into a `Lead`, whose WIDTH of prefix (2-byte
    /// u16 universal / 4-byte u32 lowlatency) is fixed from the link's lowlatency
    /// flag when the bytes are taken.
    Idle,
    /// Bytes already read from the stream, not yet taken as frames: the lead of
    /// the frame to read next, which a read ahead brought in beside the frame
    /// before it. Taken before the stream is read again. Boxed: it is the rare state, and the
    /// 500 bytes it holds would otherwise be in every link's read state.
    IdleWith { lead: Box<Lead> },
    /// Length prefix partially read. `prefix[..offset]` holds the bytes consumed
    /// so far; `offset < width` (`width` is 2 or 4). Once `offset == width`, the
    /// prefix is decoded and the state transitions to `Payload` with a sized
    /// buffer.
    Length {
        prefix: [u8; 4],
        offset: usize,
        width: usize,
    },
    /// Payload partially read into `frame[..offset]`; `frame` includes the
    /// `prefix_width`-byte length prefix at `frame[..prefix_width]` so the u16
    /// codec decode at frame-complete operates on the wire-shape bytes verbatim
    /// (the 4-byte u32 lowlatency path takes the payload tail directly).
    /// `offset < frame.len()` while reading; `offset == frame.len()` means the
    /// frame is complete and the state machine emits a `LinkEvent::Rx` +
    /// transitions back to `Idle` on the next iteration.
    Payload {
        frame: B,
        offset: usize,
        prefix_width: usize,
    },
}

/// How many bytes one read of a frame's start takes from the stream.
///
/// A frame was read as its length prefix, then its payload, then (the next frame's prefix)
/// a read that found nothing: three system calls for one small frame, where a peer that
/// sends a request and waits for the reply pays every one of them in its round trip. One
/// read of this many bytes takes the whole of a frame this small, and the stream's
/// readiness is cleared by the short read (tokio takes a read that fills less than its
/// buffer to have drained the socket), so the next call waits without a system call.
///
/// A frame larger than this takes its first bytes here and the rest by a read straight
/// into its own buffer, as before, with one read fewer. The bytes of a following frame
/// that the read brought in wait in `ReadState::IdleWith`.
#[cfg(feature = "transport-link-tcp")]
const LEAD_BYTES: usize = 512;

/// Bytes read from a stream that belong to the frames not yet taken, from `start` to `end`.
#[cfg(feature = "transport-link-tcp")]
pub(crate) struct Lead {
    bytes: [u8; LEAD_BYTES],
    start: usize,
    end: usize,
}

#[cfg(feature = "transport-link-tcp")]
impl Lead {
    fn empty() -> Self {
        Self {
            bytes: [0; LEAD_BYTES],
            start: 0,
            end: 0,
        }
    }

    fn len(&self) -> usize {
        self.end - self.start
    }

    fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// The next `n` bytes, which are taken: `n` is at most `len`.
    fn take(&mut self, n: usize) -> &[u8] {
        let from = self.start;
        self.start += n;
        &self.bytes[from..from + n]
    }
}

/// The bytes a stream's read took that no frame was handed for yet, from the start of the next
/// frame, its prefix included: what a reader that takes the stream over reads first.
#[cfg(all(feature = "transport-link-tcp", unix))]
impl<B: AsRef<[u8]>> ReadState<B> {
    pub(crate) fn held(&self) -> &[u8] {
        match self {
            Self::Idle => &[],
            Self::IdleWith { lead } => &lead.bytes[lead.start..lead.end],
            Self::Length { prefix, offset, .. } => &prefix[..*offset],
            Self::Payload { frame, offset, .. } => &frame.as_ref()[..*offset],
        }
    }
}

#[cfg(all(test, feature = "transport-link-tcp", unix))]
mod read_state_held_tests {
    use super::{Lead, ReadState};

    /// Each state hands over what it read and no frame took: nothing at rest, the lead's
    /// unread bytes, the prefix read so far, and a frame's bytes up to where its read stopped,
    /// prefix included. Red on a state that hands bytes a frame already took (the lead's
    /// `start`) or past where its read stopped (the payload's `offset`).
    #[test]
    fn a_read_state_holds_what_no_frame_was_handed_for() {
        assert!(ReadState::<Vec<u8>>::Idle.held().is_empty());
        let mut lead = Lead::empty();
        lead.bytes[..5].copy_from_slice(&[9, 9, 2, 0, 7]);
        lead.start = 2;
        lead.end = 5;
        let with = ReadState::<Vec<u8>>::IdleWith {
            lead: Box::new(lead),
        };
        assert_eq!(with.held(), &[2, 0, 7]);
        let length = ReadState::<Vec<u8>>::Length {
            prefix: [3, 0, 0, 0],
            offset: 1,
            width: 2,
        };
        assert_eq!(length.held(), &[3]);
        let payload = ReadState::Payload {
            frame: vec![3, 0, 1, 2, 0],
            offset: 4,
            prefix_width: 2,
        };
        assert_eq!(payload.held(), &[3, 0, 1, 2]);
    }
}

/// Written out rather than derived: `#[derive(Default)]` on a generic enum
/// bounds the parameter `B: Default`, and a recycled buffer has no default —
/// it can only come from the arena that owns it. The default state is `Idle`
/// for every buffer type, so the bound would buy nothing and cost the one impl
/// that matters.
#[cfg(feature = "transport-link-tcp")]
impl<B> Default for ReadState<B> {
    fn default() -> Self {
        ReadState::Idle
    }
}

/// R311et — shared cancel-safe framing read used by both [`TcpDriver`]
/// (the unified acceptor/adapter-path driver) and
/// [`link_pipeline::TcpReadDriver`] (the split read half on the production
/// session-open path). Reads one length-prefixed [`StreamEnvelope`] frame
/// from `src`, advancing `read_state` across `tokio::select!` cancellations
/// (each `.await` is a single cancel-safe `.read()` syscall), and returns
/// the codec-decoded payload as [`LinkEvent::Rx`] — or [`LinkEvent::Lost`]
/// on EOF / IO / codec error, resetting `read_state` to `Idle` so a retry
/// path does not inherit a partial buffer.
///
/// Extracted from the pre-R311et `TcpDriver::poll_event` body verbatim so
/// the framing state machine has a single home. `wz-ap-demo`'s duplicated
/// `InboundReadDriver` copy retires when the demo consumes `link_pipeline`
/// (R311ev).
///
/// R2288 (open-debt item 610) — WHERE THE CODEC OWNS THE WIRE SHAPE, AND WHERE
/// THIS FUNCTION DOES. This comment used to claim the read half was
/// "codec-routed (the `StreamEnvelope` decode is the single source of truth,
/// not a hand-rolled prefix strip)". Measured, the opposite was true in both
/// halves of that sentence: this loop reads the length prefix by hand
/// (`u16::from_le_bytes`) because a stream cannot be framed without doing so
/// first, and the `StreamEnvelope::decode` that followed re-read that same
/// number off the buffer this loop had just sized from it, returning a payload
/// byte-identical to the frame tail. It adjudicated nothing, and its `Err` arm
/// could not fire.
///
/// The codec is still the single source of truth for the shape -- on the WRITE
/// side, where it is the thing that emits the bytes ([`TcpDriver::send`] and
/// [`stream_link::StreamWriteDriver::send_blocking`] both encode through it).
/// What binds this reader to that writer is a test rather than a dead runtime
/// arm: `the_writers_codec_frames_what_this_reader_unframes` feeds this
/// function exactly what the codec encodes, so a codegen change to the prefix
/// width or endianness reds a lane instead of silently desynchronising the two
/// halves.
///
/// Every `LinkEvent::Lost` this function can return carries a `REACHED-BY:`
/// marker naming the test that fires it, and
/// `scripts/lib/framing_refusal_reachability_gate.py` derives the population
/// from this body rather than from a list -- an unmarked refusal is RED, which
/// is what item 610 was: an arm nobody could reach and nobody was measuring.
///
/// R2740 — THE DESTINATION IS THE CALLER'S, not this loop's. `arena` is
/// upstream's `recv_batch(buff: C, ..)` parameter
/// (`io/zenoh-transport/src/unicast/link.rs` @ `pub async fn recv_batch<C, T>(`),
/// whose four call sites are a
/// fresh allocation for the handshake and a recycling pool for the production
/// rx task. Until this parameter existed the loop ran `vec![0u8; ..]` inline,
/// which is why `runtime-tokio-uring`'s adapter had no route into a production
/// read: a buffer the kernel has REGISTERED cannot be one this loop invented.
/// R2750 — THE LENGTH-PREFIX WIDTH A STREAM LINK FRAMES WITH, in one place.
///
/// A negotiated + Established `transport-lowlatency` link frames with a 4-byte
/// LE u32 prefix (zenoh `io/zenoh-transport/src/unicast/lowlatency/link.rs`
/// @ `u32::from_le_bytes(length)`); every other frame — the universal path and
/// the handshake of a lowlatency link alike — keeps the 2-byte u16 prefix.
///
/// Extracted because it now has TWO callers and had been a literal in one of
/// them: [`poll_framed`] fixes the width at frame start, and the ring body's
/// dispatch fixes it at `attach` (`crate::uring_reactor::UringReactor::attach`
/// takes the width once and does not re-read the flag per completion). Two
/// bodies that disagreed about how wide a prefix is would make a link mean
/// different things depending on which read it was given — the same reason
/// R2747 made the prefix DECODE one function rather than two copies of an
/// endianness rule.
#[cfg(feature = "transport-link-tcp")]
pub(crate) fn prefix_width(lowlatency: bool) -> usize {
    // The rule is `wz_session_core::stream_window`'s, which a node's reader of a stream keeps too.
    wz_session_core::stream_window::prefix_width(lowlatency)
}

#[cfg(feature = "transport-link-tcp")]
pub(crate) async fn poll_framed<S, A>(
    read_state: &mut ReadState<A::Buf>,
    src: &mut S,
    lowlatency: bool,
    arena: &mut A,
) -> LinkEvent
where
    S: tokio::io::AsyncRead + Unpin,
    A: frame_arena::FrameArena,
{
    // What a frame that came whole out of a read ahead left behind: the bytes of the frames
    // after it. Set and used in one call with no await between (the frame completes the
    // moment it is built), so it is never lost to a cancellation.
    let mut left_over: Option<Box<Lead>> = None;
    loop {
        match read_state {
            ReadState::Idle | ReadState::IdleWith { .. } => {
                // The start of the next frame: what an earlier read brought beyond the frame
                // before it, or else one read for it, its prefix and the payload behind it
                // when the frame is small (see `LEAD_BYTES`). Only the read awaits, and
                // nothing has been taken out of the state when it does, so a cancellation
                // loses nothing; what it returns is used at once, with no await after it.
                let mut lead = match std::mem::replace(read_state, ReadState::Idle) {
                    ReadState::IdleWith { lead } => *lead,
                    _ => {
                        let mut lead = Lead::empty();
                        match src.read(&mut lead.bytes[..]).await {
                            Ok(0) => {
                                // REACHED-BY: a_stream_that_ends_before_the_prefix_loses_the_link (PeerClosed)
                                return LinkEvent::Lost {
                                    cause: LostCause::PeerClosed,
                                };
                            }
                            Ok(n) => lead.end = n,
                            Err(error) => {
                                // REACHED-BY: an_io_error_reading_the_prefix_loses_the_link (OsError)
                                return LinkEvent::Lost {
                                    cause: crate::lost_of_io(&error),
                                };
                            }
                        }
                        lead
                    }
                };
                // The width is fixed HERE, at frame start, so a flag flip
                // between frames never splits a prefix mid-read. Which width
                // that is, is `prefix_width`'s to say.
                let w = prefix_width(lowlatency);
                let mut prefix = [0u8; 4];
                if lead.len() < w {
                    // The prefix is cut by the end of what was read: the rest of it is the
                    // next read, which the `Length` state makes.
                    let have = lead.len();
                    prefix[..have].copy_from_slice(lead.take(have));
                    *read_state = ReadState::Length {
                        prefix,
                        offset: have,
                        width: w,
                    };
                    continue;
                }
                prefix[..w].copy_from_slice(lead.take(w));
                // R2747 — the decode is [`link_rx_window::decode_prefix`], as in the
                // `Length` arm below, where the bound on it is argued.
                let payload_len = link_rx_window::decode_prefix(&prefix, w);
                if payload_len > u16::MAX as usize {
                    // REACHED-BY: lowlatency_rx_rejects_oversize_u32_prefix (PeerClosed)
                    return LinkEvent::Lost {
                        cause: LostCause::PeerClosed,
                    };
                }
                let mut frame = arena.take(w + payload_len);
                frame.as_mut()[..w].copy_from_slice(&prefix[..w]);
                // As much of the payload as the read brought: all of it for a small frame,
                // and then the frame is complete without another read.
                let have = lead.len().min(payload_len);
                frame.as_mut()[w..w + have].copy_from_slice(lead.take(have));
                if !lead.is_empty() {
                    left_over = Some(Box::new(lead));
                }
                *read_state = ReadState::Payload {
                    frame,
                    offset: w + have,
                    prefix_width: w,
                };
            }
            ReadState::Length {
                prefix,
                offset,
                width,
            } => match src.read(&mut prefix[*offset..*width]).await {
                Ok(0) => {
                    *read_state = ReadState::Idle;
                    // REACHED-BY: a_stream_that_ends_inside_the_prefix_loses_the_link (PeerClosed)
                    return LinkEvent::Lost {
                        cause: LostCause::PeerClosed,
                    };
                }
                Ok(n) => {
                    *offset += n;
                    if *offset == *width {
                        let w = *width;
                        // R2747 — the decode is [`link_rx_window::decode_prefix`],
                        // shared with the fixed-buffer read body rather than
                        // written twice. Two readers that decoded this number in
                        // two places would be two places for a width or an
                        // endianness to drift, and a link would then mean
                        // different things depending on which body read it.
                        let payload_len = link_rx_window::decode_prefix(prefix, w);
                        // transport-lowlatency — the 4-byte prefix is an untrusted
                        // u32; bound it before allocating, exactly as zenoh's
                        // read_with_link rejects an over-max batch ("Batch len is
                        // invalid. Received {n} but negotiated max len is {len}").
                        // The u16 path is inherently capped by its type; the u32
                        // path must not allocate an attacker-chosen ~4 GiB. A legit
                        // lowlatency frame rides the negotiated batch (<= u16::MAX,
                        // matching send_blocking's outbound u16::MAX cap), so this
                        // never rejects a well-formed peer.
                        if payload_len > u16::MAX as usize {
                            *read_state = ReadState::Idle;
                            // REACHED-BY: lowlatency_rx_rejects_oversize_u32_prefix (PeerClosed)
                            return LinkEvent::Lost {
                                cause: LostCause::PeerClosed,
                            };
                        }
                        // R2740 — the storage comes from the ARENA. A recycled
                        // buffer arrives holding the PREVIOUS frame's bytes,
                        // which is sound here and not by luck: `[..w]` is
                        // overwritten by the prefix on the next line and
                        // `[w..]` is filled by reads that only complete when
                        // `offset == frame.len()`, so every byte of the frame
                        // is written before anything reads it.
                        let mut frame = arena.take(w + payload_len);
                        frame.as_mut()[..w].copy_from_slice(&prefix[..w]);
                        *read_state = ReadState::Payload {
                            frame,
                            offset: w,
                            prefix_width: w,
                        };
                    }
                }
                Err(error) => {
                    *read_state = ReadState::Idle;
                    // REACHED-BY: an_io_error_inside_the_prefix_loses_the_link (OsError)
                    return LinkEvent::Lost {
                        cause: crate::lost_of_io(&error),
                    };
                }
            },
            ReadState::Payload {
                frame,
                offset,
                prefix_width,
            } => {
                if *offset == frame.as_ref().len() {
                    // Frame complete. R2740 — the buffer is READ IN PLACE and
                    // the state reset then drops it, which is what sends a
                    // recycled one home; the pre-R2740 `std::mem::take(frame)`
                    // is not available because an arena buffer has no default
                    // to leave behind. The reset still happens on every exit
                    // from this arm, which is the property that code had.
                    let w = *prefix_width;
                    let bytes = frame.as_ref();
                    // R2288 (open-debt item 610) — THE PAYLOAD IS THE FRAME TAIL,
                    // AT BOTH PREFIX WIDTHS. Until this round the 2-byte arm
                    // re-decoded the completed frame through
                    // `StreamEnvelope::decode` and mapped its `Err` to
                    // `Lost { PeerClosed }`, which read as "wz refuses a malformed
                    // batch here". MEASURED, it refused nothing:
                    //
                    //   * `env.payload` came back BYTE-IDENTICAL to `&bytes[2..]`,
                    //     because the length the codec re-reads is the length this
                    //     loop just wrote into `bytes[..2]` and sized the buffer
                    //     from. Two reads of one number always agree.
                    //   * so the `Err` arm had no path to being true, and a guard
                    //     that cannot fire documents a check nobody performs --
                    //     R2268's dead guard, in another file.
                    //
                    // The other repair item 610 offered -- keep the arm and make
                    // it reachable by handing the codec a PARTIAL buffer so it
                    // adjudicates the length mismatch -- was measured and is NOT
                    // available: `decode` indexes `raw[2..2 + payload_len]` after
                    // checking only `remaining() >= 2`, so a short frame PANICS
                    // instead of returning `NeedMoreBytes`. A framing layer cannot
                    // ask it that question.
                    //
                    // ⚠ THIS IS NOT "malformed input can no longer lose the link",
                    // which would diverge from upstream: zenoh answers a batch it
                    // cannot decode with `zerror!("{}: decoding error")`, and the
                    // `?` on it ends the rx task (`unicast/universal/rx.rs`). It is
                    // that the refusal lives ONE LAYER UP, where the bytes mean
                    // something -- `parse_inbound` -> `InboundParseError` is wz's
                    // counterpart to upstream's `batch.decode()`, and it is fatal
                    // there for the same reason. What THIS layer owns is FRAMING,
                    // and a completed frame is by construction well framed; its
                    // only failures are running out of bytes and the OS, both of
                    // which still return `Lost`.
                    //
                    // The wire shape stays codec-owned where a codec can own it:
                    // `TcpDriver::send` and `StreamWriteDriver::send_blocking` both
                    // ENCODE through `StreamEnvelope`, and
                    // `the_writers_codec_frames_what_this_reader_unframes` pins the
                    // two halves together -- so a codegen change to the prefix
                    // width or endianness reds a test instead of silently
                    // desynchronising them. That is a live contract; the deleted
                    // arm was not one.
                    let payload = &bytes[w..];
                    // R2271 (open-debt item 577) — A ZERO-LENGTH BATCH IS A BATCH
                    // OF NO MESSAGES, and reading it means doing nothing. Passing
                    // the empty payload up made the parser meet it as
                    // `InboundParseError::Empty` and the link go
                    // `LinkLost(PeerClosed)`: one harmless malformed batch from a
                    // peer ended the session.
                    //
                    // MEASURED against both implementations this one replaces,
                    // because "whose defect is it" is not the question -- "must a
                    // receiver survive it" is:
                    //
                    //   * zenoh (Rust) reads a batch with `while !batch.is_empty()`
                    //     (`zenoh-transport`, `unicast/universal/rx.rs`),
                    //     `while reader.can_read()` on the lowlatency path, and
                    //     `while !batch.is_empty()` again for multicast. An empty
                    //     batch runs the body zero times and returns `Ok(())`.
                    //   * zenoh-pico reads one with `while (_z_zbuf_len(&zbuf) > 0)`
                    //     (`src/transport/unicast/read.c`,
                    //     `_z_unicast_process_messages`, which is what the
                    //     steady-state read task calls). Zero iterations,
                    //     `_Z_RES_OK`, session kept.
                    //
                    // Both survive; only this did not. Skipping back to the next
                    // frame is the same sentence as their `while`, and it loses
                    // nothing: no transport message is zero bytes long, so an
                    // empty payload can only mean "no messages".
                    //
                    // ⚠ NOT a busy loop. Every pass through `Idle` reaches an
                    // awaited `src.read()`, so an endless stream of empty batches
                    // costs one syscall each and stays cancel-safe -- exactly what
                    // it costs the two implementations above.
                    //
                    // R2971 — THE FRAME IS ITS BUFFER. Until this round the
                    // payload was copied out (`payload.to_vec()`) so the state
                    // reset could send the buffer home, which is the residual
                    // `docs/runtime-crate-tokio.md` §2.3 named: upstream has no
                    // counterpart to that copy, because its `ZSlice` is an owned
                    // handle over the same allocation rather than a second one.
                    // Now the buffer leaves the state machine WITH the frame,
                    // as the range after its prefix, and goes home when the
                    // last range of it drops — a recycled slot free in its ring,
                    // a pool slot to the node's table. An empty batch still
                    // reads as no messages and its buffer goes home at once.
                    let empty = payload.is_empty();
                    let ReadState::Payload { frame, .. } =
                        std::mem::replace(read_state, ReadState::Idle)
                    else {
                        unreachable!("this arm matched `ReadState::Payload`");
                    };
                    // What the read ahead brought beyond this frame is the lead of the next
                    // one, whether this frame is returned or skipped as empty.
                    if let Some(lead) = left_over.take() {
                        *read_state = ReadState::IdleWith { lead };
                    }
                    if empty {
                        continue;
                    }
                    // R3037 -- THE COMPLETION EDGE. The read returned the last
                    // byte of the frame, so what filled the buffer is finished
                    // and everything downstream of here only reads: the arena
                    // says so in its own lifecycle as it hands the frame up,
                    // as the range after its prefix (R2971).
                    let end = frame.as_ref().len();
                    let bytes = arena
                        .hand_up(frame, w..end)
                        .expect("a frame's payload is a range of that frame");
                    return LinkEvent::Rx(RxFrame::new(bytes));
                }
                match src.read(&mut frame.as_mut()[*offset..]).await {
                    Ok(0) => {
                        *read_state = ReadState::Idle;
                        // REACHED-BY: a_frame_truncated_mid_payload_loses_the_link (PeerClosed)
                        return LinkEvent::Lost {
                            cause: LostCause::PeerClosed,
                        };
                    }
                    Ok(n) => {
                        *offset += n;
                    }
                    Err(error) => {
                        *read_state = ReadState::Idle;
                        // REACHED-BY: an_io_error_reading_the_payload_loses_the_link (OsError)
                        return LinkEvent::Lost {
                            cause: crate::lost_of_io(&error),
                        };
                    }
                }
            }
        }
    }
}

#[cfg(feature = "transport-link-tcp")]
impl TcpDriver {
    /// Wrap an already-open TcpStream (acceptor side). The
    /// `open()` method is a no-op for this constructor.
    ///
    /// This driver carries no session parameters, so its RX pool is upstream's
    /// default `transport/link/rx/buffer_size`; a link opened through
    /// `session_open` pools the size its session reads instead. No session shapes
    /// this driver at Established either, so its pool is settled here with the widest
    /// batch, which every frame a link can carry fits.
    pub fn from_stream(stream: TcpStream) -> Self {
        let arena = frame_arena::link_arena(wz_session_core::session_init_params::RX_BUFFER_SIZE);
        frame_arena::link_arena_settler(&arena).settle(u16::MAX as usize);
        Self {
            stream: Some(stream),
            read_state: ReadState::Idle,
            arena,
        }
    }

    /// R311es — dial an outbound TCP connection to `addr` and wrap the
    /// resulting stream (Initiator side). This is the dial half of the
    /// scouting locator seam: a [`wz_session_core::locator::ParsedLocator`]
    /// with `proto = Tcp` carries the numeric `addr` this constructor
    /// connects to, mirroring `from_stream` for the acceptor side.
    ///
    /// `open()` is a no-op afterwards because the stream is already
    /// connected — same post-condition as `from_stream`. Connect-timeout
    /// / retry tuning is the caller's concern (compose a
    /// `tokio::time::timeout` around this); the kernel default applies
    /// otherwise, matching `wz-ap-demo`'s `establish_link` (runner.rs).
    ///
    /// R311et — the actual socket dial routes through the single raw-dial
    /// primitive [`link_pipeline::dial_tcp`], so this unified-driver
    /// constructor and the split session-open pipeline
    /// ([`link_pipeline::wire_tcp_stream`]) share one connect path. The
    /// mode-agnostic `dial_locator(AnyLocator)` dispatcher (R311eu)
    /// dispatches a numeric `Proto::Tcp` endpoint to `dial_tcp` and then splits the
    /// stream for the FSM, rather than burying the stream inside this
    /// driver — hence the raw-dial seam lives in `link_pipeline`.
    pub async fn connect(addr: SocketAddr) -> io::Result<Self> {
        // R311y236 — the driver-level connect takes a bare addr (no locator, so
        // no `#iface=`); pass no socket options (R2590: `LinkSocket::NONE`).
        Ok(Self::from_stream(
            link_pipeline::dial_tcp(addr, &link_socket::LinkSocket::NONE).await?,
        ))
    }
}

#[cfg(feature = "transport-link-tcp")]
impl LinkDriver for TcpDriver {
    async fn open(&mut self) -> io::Result<()> {
        // R51 baseline: caller passes an already-open stream via
        // from_stream. Outbound dial flow (TcpStream::connect) lands
        // when the session FSM Initiator path is wired.
        if self.stream.is_some() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "TcpDriver::open requires from_stream constructor",
            ))
        }
    }

    async fn send(&mut self, frame: &TxFrame<'_>, _reliability: Reliability) -> io::Result<()> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no stream"))?;
        let payload_len: u16 = frame
            .bytes
            .len()
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame > 65535 bytes"))?;
        // Borrowed zero-copy view over the in-scope frame buffer — the
        // SCE borrowed codec encodes directly from `frame.bytes` with
        // no owned copy (the envelope lives only until `encode_to_vec`).
        let envelope = StreamEnvelope {
            payload_len,
            payload: wz_codecs::Bytes::try_from(frame.bytes)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame > 65535 bytes"))?,
        };
        let wire = envelope.encode_to_vec();
        stream.write_all(&wire).await?;
        stream.flush().await?;
        Ok(())
    }

    async fn close(&mut self) -> io::Result<()> {
        if let Some(mut s) = self.stream.take() {
            s.shutdown().await?;
        }
        Ok(())
    }

    async fn poll_event(&mut self) -> LinkEvent {
        // R311et — the cancel-safe framing state machine lives in the
        // shared [`poll_framed`] free fn so the split read half
        // ([`link_pipeline::TcpReadDriver`]) decodes identical wire
        // bytes. The `stream.is_none()` (closed) guard stays here because
        // it is `TcpDriver`-specific (the split read half always owns its
        // `OwnedReadHalf`).
        match self.stream.as_mut() {
            // TcpDriver is the unified acceptor/adapter driver; the lowlatency
            // open helpers wire via `wire_dialed_link_with_rx` -> `StreamReadDriver`, not
            // this path, so it always reads the universal 2-byte prefix.
            Some(stream) => {
                // R2740 — this driver's OWN per-link arena, which is where
                // upstream keeps one: `rx_task_non_uring` builds its pool from
                // the link's mtu and the config's rx buffer size, so a read
                // half owning its buffers is the shape rather than a shortcut.
                poll_framed(&mut self.read_state, stream, false, &mut self.arena).await
            }
            None => LinkEvent::Lost {
                cause: LostCause::PeerClosed,
            },
        }
    }
}

/// UDP datagram driver. R51 baseline assumes one peer; each
/// `send()` writes one datagram, each `poll_event()` receives one
/// datagram. No framing prefix — UDP preserves message boundaries.
/// Honors `Reliability::BestEffort` (the natural UDP semantic) and
/// silently drops the hint on `Reliability::Reliable` (the session
/// FSM's responsibility — UDP cannot enforce reliability at the
/// link layer).
#[cfg(feature = "transport-link-udp")]
pub struct UdpDriver {
    /// R2929 — shared (`Arc`) so a multicast link's send half can leave the
    /// driver for a transmit task of its own ([`Self::group_sender`]).
    socket: Option<std::sync::Arc<UdpSocket>>,
    /// R2850 — the socket every send leaves from, when it is not `socket`.
    /// `Some` only for [`Self::bind_multicast_link`]: upstream's multicast link
    /// reads the group on one socket and writes from another, and a member's
    /// locator is the address it writes from. `None` everywhere else, where
    /// the one socket does both.
    send_socket: Option<std::sync::Arc<UdpSocket>>,
    /// The address `send_socket` sends from, read once at the bind: a datagram the joined socket
    /// reads from it is this member's own, come back while the loopback is on, and the link
    /// drops it (`wz_session_core::group_locator::sent_by_own`). `None` where there is no
    /// send socket of its own.
    own_source: Option<SocketAddr>,
    /// How many datagrams of `own_source` the link has read past
    /// ([`Self::own_datagrams_read_past`]).
    own_read_past: u64,
    /// How many datagrams sent to no group of this group link's it has read past
    /// ([`Self::foreign_datagrams`]). Counted as each is read past, by the receive future, which
    /// a cancelled poll drops: an atomic since that future must be `Send` and only reads the link.
    foreign_read_past: core::sync::atomic::AtomicU64,
    peer: Option<SocketAddr>,
    /// Open-debt item 902 — what the send halves taken from this driver
    /// ([`Self::group_sender`]) trip when a write fails, and what
    /// [`LinkDriver::poll_event`] reports as the link's loss.
    write_latch: udp_pipeline::DatagramWriteLatch,
    /// A wildcard-bound group socket's reading of each datagram's destination, and the datagrams
    /// it keeps by it (a group link's, and a scouting socket's on Windows, which binds no group):
    /// another group's on the same port, or one sent to an address of the host, is dropped and
    /// counted ([`Self::foreign_datagrams`]). `None` for every other driver, a scouting socket
    /// bound to its group, and a host that tells no destination.
    #[cfg(all(
        any(
            feature = "scouting-active",
            feature = "scouting-responder",
            feature = "transport-multicast"
        ),
        any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            windows
        )
    ))]
    told: Option<(
        wz_host_net::dgram_dest::Receiver,
        wz_host_net::dgram_dest::Destinations,
    )>,
}

/// R2929 — the send half of a [`UdpDriver`]: the socket its datagrams leave
/// from and the address they go to. A multicast link hands it to its transmit
/// task, as upstream's multicast link writes from a TX task of its own while
/// its RX task reads (`io/zenoh-transport/src/multicast/link.rs` @ `let handle = zenoh_runtime::ZRuntime::TX.spawn(async move {`).
#[cfg(feature = "transport-link-udp")]
#[derive(Clone)]
pub struct UdpGroupSender {
    socket: std::sync::Arc<UdpSocket>,
    peer: SocketAddr,
    /// Item 902 — shared with the driver this was taken from.
    fault: udp_pipeline::DatagramWriteFault,
}

#[cfg(feature = "transport-link-udp")]
impl UdpGroupSender {
    /// Write one datagram. A write the kernel refuses is also the link's loss:
    /// the driver this was taken from reports it from its next
    /// [`LinkDriver::poll_event`], where upstream's multicast TX task ends the
    /// transport at the same error.
    pub async fn send(&self, datagram: &[u8]) -> io::Result<()> {
        if let Err(e) = self.socket.send_to(datagram, self.peer).await {
            self.fault.trip(&e);
            return Err(e);
        }
        Ok(())
    }
}

#[cfg(feature = "transport-link-udp")]
impl UdpDriver {
    /// Wrap a bound UdpSocket + the remote peer the driver
    /// `send()` targets. R51 baseline: caller establishes the
    /// (socket, peer) pair externally; future rounds add an
    /// outbound-discovery + scout-driven peer-selection path.
    pub fn from_socket(socket: UdpSocket, peer: SocketAddr) -> Self {
        Self {
            socket: Some(std::sync::Arc::new(socket)),
            send_socket: None,
            own_source: None,
            own_read_past: 0,
            foreign_read_past: core::sync::atomic::AtomicU64::new(0),
            peer: Some(peer),
            write_latch: Default::default(),
            #[cfg(all(
                any(
                    feature = "scouting-active",
                    feature = "scouting-responder",
                    feature = "transport-multicast"
                ),
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    windows
                )
            ))]
            told: None,
        }
    }

    /// The socket a datagram leaves from: the send socket when this driver
    /// has one, the one socket otherwise.
    fn sending_socket(&self) -> io::Result<&std::sync::Arc<UdpSocket>> {
        self.send_socket
            .as_ref()
            .or(self.socket.as_ref())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no socket"))
    }

    /// R2929 — this driver's send half: the socket its datagrams leave from and
    /// the peer they go to, which for a multicast link is the group. Sending
    /// through it is sending through this driver; closing the driver does not
    /// close a sender already taken, which ends with its last clone.
    pub fn group_sender(&self) -> io::Result<UdpGroupSender> {
        let peer = self
            .peer
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no peer address"))?;
        Ok(UdpGroupSender {
            socket: self.sending_socket()?.clone(),
            peer,
            fault: self.write_latch.fault(),
        })
    }

    /// What [`Self::group_sender`] sends through, for a thread that writes one datagram of its
    /// own without waiting ([`writer_queue::InlineWrite`]): a duplicate of the sending socket,
    /// addressed to the same peer. `None` when this driver has no peer or socket, or the socket
    /// cannot be duplicated. Only a group writes this way, so a build without
    /// `transport-multicast` has no reader of it.
    #[cfg(all(unix, feature = "transport-multicast"))]
    pub(crate) fn group_inline_socket(
        &self,
    ) -> Option<std::sync::Arc<dyn writer_queue::InlineWrite>> {
        udp_pipeline::udp_inline_socket(self.sending_socket().ok()?, self.peer?)
    }

    /// R2850 (open-debt item 821) — a multicast LINK in upstream's shape: the
    /// group is read on a joined socket ([`Self::bind_multicast`]) and every
    /// datagram is written from a separate send socket
    /// ([`Self::bind_multicast_tx`]), as zenoh's UDP multicast link reads on
    /// its `mcast_sock` and writes from its unicast socket
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.unicast_socket`).
    ///
    /// Why two, when [`Self::bind_multicast`] alone can do both: the send half
    /// honours `#bind=` (R2791), and a socket bound to a unicast address cannot
    /// receive the group, so one socket cannot honour both the membership and
    /// the source address a deploy asked for. And a group member is ONE source
    /// address: everything this driver sends — beacons and data alike — leaves
    /// from the send socket, which is what makes a face built on it one member
    /// to a peer that keys members by locator.
    ///
    /// `cfg` configures both halves as their own constructors do: the joined
    /// half takes the memberships (`iface`, `joins`), the send half the egress
    /// interface, `bind`, the hop limit and the DSCP mark.
    #[cfg(feature = "transport-multicast")]
    pub async fn bind_multicast_link(
        group: impl Into<std::net::IpAddr>,
        port: u16,
        cfg: McastSocketConfig<'_>,
    ) -> io::Result<Self> {
        let group: std::net::IpAddr = group.into();
        let read = Self::bind_multicast(group, port, cfg).await?;
        // A group named with port 0 is given its port by the system, by the bind of the joined
        // half: the other half sends to it and the group is addressed by it, as upstream's
        // multicast link reads the port of its bound socket
        // (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
        // `We may have bind to port 0, so we need to retrieve the actual port`).
        let port = match (port, read.socket.as_ref()) {
            (0, Some(socket)) => socket.local_addr()?.port(),
            _ => port,
        };
        let write = Self::bind_multicast_tx_at(group, port, cfg, true).await?;
        let mut peer = read.peer;
        if let Some(peer) = peer.as_mut() {
            peer.set_port(port);
        }
        Ok(Self {
            socket: read.socket,
            own_source: write
                .socket
                .as_ref()
                .and_then(|socket| socket.local_addr().ok()),
            own_read_past: 0,
            foreign_read_past: core::sync::atomic::AtomicU64::new(0),
            send_socket: write.socket,
            peer,
            write_latch: Default::default(),
            #[cfg(all(
                any(
                    feature = "scouting-active",
                    feature = "scouting-responder",
                    feature = "transport-multicast"
                ),
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    windows
                )
            ))]
            told: read.told,
        })
    }

    /// The port a multicast link on `group` takes: `port`, or, for port 0, the one the system gives
    /// the joined half, which is what [`Self::bind_multicast_link`] addresses the group by. A node
    /// that reports the locator of its group asks this first and binds the link at the port it
    /// got, so the locator it reports is the one every later join (a face re-joins on link loss)
    /// uses, and a member that dials it reaches the group (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    /// `We may have bind to port 0, so we need to retrieve the actual port`).
    #[cfg(feature = "transport-multicast")]
    pub async fn multicast_link_port(
        group: impl Into<std::net::IpAddr>,
        port: u16,
        cfg: McastSocketConfig<'_>,
    ) -> io::Result<u16> {
        if port != 0 {
            return Ok(port);
        }
        let read = Self::bind_multicast(group, 0, cfg).await?;
        match read.socket.as_ref() {
            Some(socket) => Ok(socket.local_addr()?.port()),
            None => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the multicast link has no socket to read the port of",
            )),
        }
    }

    /// R311es — bind an ephemeral local UDP socket and target `peer`
    /// for unicast `send()` (Initiator side). This is the UDP dial half
    /// of the scouting locator seam: a
    /// [`wz_session_core::locator::ParsedLocator`] with `proto = Udp`
    /// carries the numeric `peer` this constructor targets, mirroring
    /// [`TcpDriver::connect`] for the datagram transport.
    ///
    /// Distinct from `bind_multicast`, which joins a scouting group;
    /// this dials a single already-discovered unicast peer. The local
    /// bind address family mirrors `peer` so an IPv6 locator binds an
    /// IPv6 socket (a v4-bound socket cannot reach a v6 peer).
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: a scouting datagram socket, not a link.
    // Upstream's scouting orchestrator binds its sockets without reading any
    // link locator option (it carries no `dscp` or `bind` read at all), so the
    // options seam has nothing to apply here.
    pub async fn connect(peer: SocketAddr) -> io::Result<Self> {
        let bind_addr: SocketAddr = match peer {
            SocketAddr::V4(_) => (std::net::Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        let socket = UdpSocket::bind(bind_addr).await?;
        Ok(Self::from_socket(socket, peer))
    }

    /// R311en — bind a UDP socket on a multicast group and join it,
    /// returning a driver whose `send()` multicasts to the group. This
    /// is the scouting link transport (docs/scouting-fsm.md §1.2): the
    /// default zenoh scout group is `224.0.0.224:7446`
    /// (`Z_CONFIG_MULTICAST_LOCATOR_DEFAULT`).
    ///
    /// The four setup steps must stay consistent, which is why they are
    /// folded into one constructor rather than left to the caller as
    /// `from_socket` does:
    ///   1. SO_REUSEADDR + SO_REUSEPORT before bind — a multicast group
    ///      port is inherently multi-listener: every zenoh peer on the
    ///      host binds the SAME `0.0.0.0:port` to receive the group.
    ///      Without both reuse options the second binder fails with
    ///      `EADDRINUSE`, so co-locating a wz multicast receiver with a
    ///      foreign zenoh-pico peer (the `pico -> wz` dial-in) is
    ///      impossible.
    ///   2. bind the family's wildcard (`0.0.0.0:port` or `[::]:port`) — a
    ///      socket bound to a unicast address cannot receive datagrams
    ///      addressed to the group.
    ///   3. join the group (`join_multicast_v4` on `INADDR_ANY`, or
    ///      `join_multicast_v6` on index 0, unless `#iface=` pins one) —
    ///      without the join the kernel drops group datagrams even with the
    ///      matching bind port.
    ///   4. enable multicast loopback — let a same-host peer (and the
    ///      loopback smoke test) observe the traffic; off by default on some
    ///      platforms.
    ///
    /// `peer` is set to `group:port` so `LinkDriver::send` writes the
    /// Scout datagram to the group.
    ///
    /// R311no — the reuse options require a pre-bind setsockopt, which
    /// `tokio::net::UdpSocket` does not expose (it only adopts an already
    /// bound std socket), so the socket is built through `socket2`
    /// (Socket -> `std::net::UdpSocket` -> tokio `from_std`). This
    /// matches zenoh-pico, which sets SO_REUSEADDR + SO_REUSEPORT
    /// unconditionally on its multicast listener before binding
    /// `0.0.0.0:port`
    /// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c`
    /// :180 / :185 / :196). The earlier single-receiver scouting design
    /// deliberately avoided socket2; the `pico -> wz` multicast interop
    /// requirement is exactly the multi-listener case that decision
    /// anticipated, so socket2 now enters as a feature-gated production
    /// dep (scouting-active / transport-multicast).
    // Round C — generalised from `scouting-active`-only to also serve the
    // multicast TRANSPORT (`transport-multicast`): the bind + join + loop
    // setup is identical for the scout group and the multicast session
    // group (zenoh shares the `224.0.0.224:7446` locator for both). The
    // caller passes the group, so the same constructor builds the scout
    // driver and the multicast session driver.
    // R311y454 — `iface` is the `#iface=<name>` MULTICAST honor, the third and
    // last residual of the `locator-iface` atom. It pins BOTH directions on this
    // one socket, because this one socket does both: `imr_interface` on the join
    // (which interface's membership is installed) and `IP_MULTICAST_IF` (which
    // interface egress leaves by), the pair zenoh splits across its `mcast_sock`
    // (`multicast.rs:315-322`) and `ucast_sock` (`:264-282`). `None` keeps the
    // pre-R311y454 behaviour byte for byte.
    //
    // What `imr_interface` is NOT: a source filter. It selects the interface whose
    // membership is installed; it does not narrow which senders are accepted.
    // `INADDR_ANY` does not mean "every interface" either — the kernel resolves it
    // to exactly one via the routing table. So this change is implicit -> explicit,
    // not one -> many.
    //
    // R2584 — the group became `impl Into<IpAddr>`, and the constructor lost its
    // `_v4` suffix with it. It was typed `Ipv4Addr`, so no caller could even
    // express an IPv6 group, and the v6 multicast plane was absent by signature
    // rather than by omission. Upstream builds both families in one function
    // (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `IpAddr::V6(_) => Domain::IPV6,`).
    // The per-family differences live in `wz_host_net::multicast`'s plan, so the socket's
    // steps are written once. A v4 caller passes an `Ipv4Addr` unchanged.
    #[cfg(any(
        feature = "scouting-active",
        feature = "scouting-responder",
        feature = "transport-multicast"
    ))]
    pub async fn bind_multicast(
        group: impl Into<std::net::IpAddr>,
        port: u16,
        cfg: McastSocketConfig<'_>,
    ) -> io::Result<Self> {
        Self::bind_multicast_at(group.into(), port, cfg, RxBind::Wildcard).await
    }

    /// R3126 -- the socket a node SCOUTS and ANSWERS on: [`Self::bind_multicast`] bound to the
    /// GROUP ADDRESS and not to the family wildcard, as upstream's scouting socket is on unix
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `sockaddr.ip()`, "See UNIX Network
    /// Programmping p.212").
    ///
    /// The two differ in what they take. A socket bound to the group receives only datagrams
    /// addressed to it, and the kernel refuses to bind an IPv6 link-local group (`ff02::`,
    /// `ff12::`) that carries no scope id, so a node configured on one fails its open, as the
    /// real library's does. A multicast LINK ([`Self::bind_multicast`]) binds the wildcard on
    /// purpose, as upstream's `mcast_sock` does, and is unchanged.
    ///
    /// Windows binds no multicast address, so there the socket binds its family's wildcard and
    /// reads each datagram with its destination, keeping those sent to its group alone: what a
    /// socket bound to the group is handed on every other host.
    #[cfg(any(feature = "scouting-active", feature = "scouting-responder"))]
    pub async fn bind_scouting_group(
        group: impl Into<std::net::IpAddr>,
        port: u16,
        cfg: McastSocketConfig<'_>,
    ) -> io::Result<Self> {
        Self::bind_multicast_at(group.into(), port, cfg, RxBind::Group).await
    }

    #[cfg(any(
        feature = "scouting-active",
        feature = "scouting-responder",
        feature = "transport-multicast"
    ))]
    async fn bind_multicast_at(
        group: std::net::IpAddr,
        port: u16,
        cfg: McastSocketConfig<'_>,
        rx_bind: RxBind,
    ) -> io::Result<Self> {
        // The socket, with its memberships and options, is `wz_host_net::multicast`'s: the same
        // policy builds it for every runtime. REUSEADDR + REUSEPORT must be set before the
        // bind, and tokio's UdpSocket exposes no pre-bind setsockopt hook, so the socket is
        // built through socket2 there and adopted by tokio here.
        let bound = wz_host_net::multicast::bind_joined(group, port, &cfg.neutral(), rx_bind)?;
        let socket = UdpSocket::from_std(bound.socket.into())?;
        // R2791 — `#dscp=`. This socket SENDS as well as receives, which is the same reason the
        // hop limit is set on it: upstream marks whichever socket carries its egress, and here
        // that is this one. The `#bind=` half is deliberately NOT read -- a socket bound to a
        // unicast address cannot receive the group, so the wildcard bind is load-bearing,
        // exactly as it is for upstream's `mcast_sock`.
        if let Some(dscp) = cfg.dscp {
            crate::link_socket::apply_dscp(&socket, bound.peer, dscp)?;
        }
        Ok(Self {
            socket: Some(std::sync::Arc::new(socket)),
            send_socket: None,
            own_source: None,
            own_read_past: 0,
            foreign_read_past: core::sync::atomic::AtomicU64::new(0),
            peer: Some(bound.peer),
            write_latch: Default::default(),
            #[cfg(all(
                any(
                    feature = "scouting-active",
                    feature = "scouting-responder",
                    feature = "transport-multicast"
                ),
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    windows
                )
            ))]
            told: bound.told,
        })
    }

    /// R311y454 — a SEND-ONLY multicast driver: an ephemeral local socket whose
    /// egress interface is pinned by `#iface=`, writing to `group:port`.
    ///
    /// This is the wz counterpart of zenoh's `ucast_sock` — the separate unicast
    /// socket its multicast link sends from (`zenoh-link-udp/src/multicast.rs:264-290`),
    /// distinct from the wildcard-bound `mcast_sock` it joins and reads on
    /// (`:293-322`). wz already had that split at a higher level: the router's
    /// egress spawns an ephemeral sender (`crate::multicast_glue`) while its
    /// ingress uses [`Self::bind_multicast`]. What the egress half lacked was
    /// the interface pin, which is why it needs a constructor rather than a bare
    /// `UdpSocket::bind` — there is now a setsockopt between the bind and the
    /// driver, and one SSOT is better than the same three lines at each sender.
    ///
    /// No join: a sender needs no group membership. `IP_MULTICAST_LOOP` is set only
    /// as the `multicast-loopback` policy says (`McastSocketConfig::loopback`); under
    /// its default, `os-default`, nothing is set, which is upstream's behaviour
    /// (upstream sets `IP_MULTICAST_LOOP` nowhere). wz's same-host tests name `on`, which
    /// is what lets a node on the same host hear another's traffic wherever the operating
    /// system's own setting would not; the ZID self-echo gate is what keeps a node from
    /// admitting its own JOIN.
    #[cfg(any(
        feature = "scouting-active",
        feature = "scouting-responder",
        feature = "transport-multicast"
    ))]
    pub async fn bind_multicast_tx(
        group: impl Into<std::net::IpAddr>,
        port: u16,
        cfg: McastSocketConfig<'_>,
    ) -> io::Result<Self> {
        Self::bind_multicast_tx_at(group.into(), port, cfg, false).await
    }

    /// [`Self::bind_multicast_tx`], with `link` saying the socket is the send half
    /// of a multicast LINK. R3335 -- only a link pins its unpinned egress to
    /// upstream's chosen interface (the `ucast_sock` of upstream's link calls
    /// `set_multicast_if_v4` on its filled local address); the scouting senders
    /// that share this constructor are not links and keep the kernel's choice.
    #[cfg(any(
        feature = "scouting-active",
        feature = "scouting-responder",
        feature = "transport-multicast"
    ))]
    async fn bind_multicast_tx_at(
        group: std::net::IpAddr,
        port: u16,
        cfg: McastSocketConfig<'_>,
        link: bool,
    ) -> io::Result<Self> {
        // R311y832 — `extra_joins` is deliberately not read: a sender installs no membership, so
        // a `#join=` it would never use must not refuse it either. The socket is
        // `wz_host_net::multicast`'s, as the joined one is.
        let bound = wz_host_net::multicast::bind_sender(group, port, &cfg.neutral(), link)?;
        let socket = UdpSocket::from_std(bound.socket.into())?;
        // R2791 — `#dscp=`, on the SEND-only half, which is the half upstream marks. Applied
        // after adoption because the option is settable at any time, unlike the pre-bind
        // `SO_REUSE*` of the joined socket.
        if let Some(dscp) = cfg.dscp {
            crate::link_socket::apply_dscp(&socket, bound.peer, dscp)?;
        }
        Ok(Self {
            socket: Some(std::sync::Arc::new(socket)),
            send_socket: None,
            own_source: None,
            own_read_past: 0,
            foreign_read_past: core::sync::atomic::AtomicU64::new(0),
            peer: Some(bound.peer),
            write_latch: Default::default(),
            #[cfg(all(
                any(
                    feature = "scouting-active",
                    feature = "scouting-responder",
                    feature = "transport-multicast"
                ),
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    windows
                )
            ))]
            told: None,
        })
    }

    /// R2219 — bind a UNICAST socket on `local`, ephemeral port, with no link
    /// peer: one of the sockets a scouting Hello may be elected to leave from
    /// (`ucast_sockets`, zenoh `net/runtime/orchestrator.rs:1112`).
    ///
    /// `peer` is deliberately `None`, which is not an omission. This socket has
    /// no link partner — its destination is a different asker on every datagram
    /// and arrives with the datagram — so it is reached through
    /// [`Self::send_datagram_to`] and never through [`LinkDriver::send`]. Giving
    /// it a peer it never sends to would make [`LinkDriver::open`] succeed on a
    /// driver that is not a link.
    ///
    /// The bind is on a CONCRETE address, never the wildcard: the whole point of
    /// the socket is that its source address is the one the elected interface
    /// carries, and a `0.0.0.0` bind hands that choice back to the routing table.
    ///
    /// Upstream's `bind_ucast_port` additionally sets the multicast TTL on these
    /// sockets (`orchestrator.rs:746`), and that is NOT mirrored, because there
    /// it is load-bearing for a second job this socket does not have: upstream
    /// SENDS its own Scouts to the group from the same sockets it answers from
    /// (`Runtime::scout`, `:292-303` passing one `sockets` to both halves). wz
    /// keeps the two apart — the asking half sends from
    /// [`Self::bind_multicast_tx`], which does set the TTL. A hop limit on a
    /// socket that only ever unicasts is a setting with no reader.
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: a scouting reply socket with no link
    // partner. Upstream's scouting orchestrator reads no link locator option
    // when it binds this socket, so the options seam has nothing to apply here.
    #[cfg(feature = "scouting-responder")]
    pub async fn bind_reply_unicast(local: std::net::IpAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind(SocketAddr::from((local, 0))).await?;
        Ok(Self {
            socket: Some(std::sync::Arc::new(socket)),
            send_socket: None,
            own_source: None,
            own_read_past: 0,
            foreign_read_past: core::sync::atomic::AtomicU64::new(0),
            peer: None,
            write_latch: Default::default(),
            #[cfg(all(
                any(
                    feature = "scouting-active",
                    feature = "scouting-responder",
                    feature = "transport-multicast"
                ),
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    windows
                )
            ))]
            told: None,
        })
    }

    /// Receive one datagram off `socket`, with its source.
    ///
    /// R3255 — under `runtime-zero-copy` the datagram is received INTO a slot
    /// of the node's receive pool (the RFC 5.E lifecycle this read used to
    /// defer to "production tuning") and the session is handed that slot, with
    /// the datagram's source.
    #[cfg(feature = "runtime-zero-copy")]
    async fn receive_datagram(socket: &UdpSocket) -> io::Result<RxFrame> {
        crate::link_rx_datagram::recv_frame(socket).await
    }

    /// Receive one datagram off a group link's `socket` with where it was sent, past every one
    /// sent to no group of the link's, which `told`'s destinations do not keep: a host may hand a
    /// link on a port another group shares that group's datagrams too; each read past is counted
    /// in `foreign` as it is, so a poll cancelled while it waits for the next loses no count.
    #[cfg(all(
        any(
            feature = "scouting-active",
            feature = "scouting-responder",
            feature = "transport-multicast"
        ),
        any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            windows
        )
    ))]
    async fn receive_told(
        socket: &UdpSocket,
        told: &(
            wz_host_net::dgram_dest::Receiver,
            wz_host_net::dgram_dest::Destinations,
        ),
        foreign: &core::sync::atomic::AtomicU64,
    ) -> io::Result<RxFrame> {
        let (receiver, keeps) = told;
        let raw = Self::raw_socket(socket);
        let mut buf = vec![0u8; 65507];
        loop {
            let arrival = socket
                .async_io(tokio::io::Interest::READABLE, || {
                    match receiver.recv(raw, &mut buf, false) {
                        Ok(Some(arrival)) => Ok(arrival),
                        Ok(None) => Err(io::ErrorKind::WouldBlock.into()),
                        Err(code) => Err(io::Error::from_raw_os_error(code)),
                    }
                })
                .await?;
            if keeps.keeps(&arrival) {
                buf.truncate(arrival.len);
                return Ok(RxFrame::with_src(buf, arrival.from));
            }
            foreign.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
    }

    /// `socket` as the host names it, for the reading of each datagram's destination.
    #[cfg(all(
        any(
            feature = "scouting-active",
            feature = "scouting-responder",
            feature = "transport-multicast"
        ),
        unix,
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    fn raw_socket(socket: &UdpSocket) -> wz_host_net::dgram_dest::RawSocket {
        use std::os::fd::AsRawFd;
        socket.as_raw_fd()
    }

    /// `socket` as the host names it, for the reading of each datagram's destination.
    #[cfg(all(
        any(
            feature = "scouting-active",
            feature = "scouting-responder",
            feature = "transport-multicast"
        ),
        windows
    ))]
    fn raw_socket(socket: &UdpSocket) -> wz_host_net::dgram_dest::RawSocket {
        use std::os::windows::io::AsRawSocket;
        // A `SOCKET` is the handle's own value.
        socket.as_raw_socket() as wz_host_net::dgram_dest::RawSocket
    }

    /// How many datagrams this group link read past as sent to no group of its own: 0 on any
    /// other driver.
    pub fn foreign_datagrams(&self) -> u64 {
        self.foreign_read_past
            .load(core::sync::atomic::Ordering::Relaxed)
    }

    /// Whether this build's group links keep the datagrams sent to their own group alone, by the
    /// destination the host tells with each: what lets a session join several groups on one port.
    #[cfg(feature = "transport-multicast")]
    pub const GROUP_LINKS_TELL_DESTINATION: bool = wz_host_net::dgram_dest::GIVES_DESTINATION;

    /// Receive one datagram off `socket`, with its source. Single datagram size
    /// cap = 65507 bytes (max UDP payload). R51 baseline allocates per-recv.
    #[cfg(not(feature = "runtime-zero-copy"))]
    async fn receive_datagram(socket: &UdpSocket) -> io::Result<RxFrame> {
        let mut buf = vec![0u8; 65507];
        socket.recv_from(&mut buf).await.map(|(n, src)| {
            buf.truncate(n);
            RxFrame::with_src(buf, src)
        })
    }

    /// R311y846 — write one datagram to an address OTHER than the driver's
    /// `peer`.
    ///
    /// [`LinkDriver::send`] targets `self.peer`, which for a multicast driver
    /// is the GROUP — correct for a Scout and wrong for the Hello that answers
    /// one. Upstream replies unicast to the asker
    /// (`socket.send_to(wbuf.as_slice(), peer)`, zenoh
    /// `net/runtime/orchestrator.rs:1168`) and it has to: a scouting node reads
    /// replies on the ephemeral unicast socket it sent FROM, so a Hello
    /// multicast to the group is not delivered where the asker is listening.
    ///
    /// Deliberately NOT a `LinkDriver` method. That trait's contract is a link
    /// with one peer; a per-datagram destination is the shared-medium seam, the
    /// send-side mirror of [`wz_session_core::link::RxFrame::src`].
    pub async fn send_datagram_to(&self, bytes: &[u8], dst: SocketAddr) -> io::Result<()> {
        self.sending_socket()?.send_to(bytes, dst).await?;
        Ok(())
    }

    /// R3071 -- also join `group` on the interface that holds `iface`, on this driver's own
    /// socket.
    ///
    /// [`Self::bind_multicast`] installs ONE membership, on the interface the kernel resolves
    /// `INADDR_ANY` to, and says in its own comment that it is "not one -> many". A node that
    /// answers Scouts has to hear them on every interface it is reachable by: upstream binds
    /// its scouting socket once and joins the group on each interface it was configured with
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `socket.join_multicast_v4(&addr, iface_addr)`), so a neighbour on the second NIC of a
    /// multi-homed host finds it. A membership the kernel refuses (the interface went away, it
    /// is already joined) is the caller's to count, and not a reason to stop joining the others.
    pub fn join_multicast_v4_on(
        &self,
        group: std::net::Ipv4Addr,
        iface: std::net::Ipv4Addr,
    ) -> io::Result<()> {
        self.socket
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no socket"))?
            .join_multicast_v4(group, iface)
    }

    /// The address this driver's socket is bound to.
    ///
    /// For a group-joined receiver that is `0.0.0.0:<group port>` — a wildcard,
    /// which is why it is NOT a self-echo discriminator on its own (see gate 3
    /// in `wz_session_core::scout_responder`, deliberately unlinked: that module
    /// is behind the two scouting CODEC features and an intra-doc link to it
    /// does not resolve in the default rustdoc). It is here so a caller can
    /// REPORT which socket answered, which is what an operator checks when a
    /// node is not being found.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no socket"))?
            .local_addr()
    }

    /// R2852 — the address this driver's datagrams LEAVE from: the send socket's
    /// when it has one (`Self::bind_multicast_link`, `transport-multicast`-gated
    /// and so a code span here), the one socket's
    /// otherwise. For a multicast link this is its source locator, the one
    /// upstream labels the link with
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `unicast_locator: socket_addr_to_udp_locator(&unicast_addr),`),
    /// where [`Self::local_addr`] is the joined socket's wildcard.
    pub fn source_addr(&self) -> io::Result<SocketAddr> {
        self.sending_socket()?.local_addr()
    }

    /// Whether `frame` is one this driver's send socket sent: from its address, its port and,
    /// for IPv6, its scope. Only a multicast link (`Self::bind_multicast_link`) has a send
    /// socket of its own to tell.
    fn sent_this(&self, frame: &RxFrame) -> bool {
        matches!(
            (self.own_source, frame.src),
            (Some(own), Some(from)) if wz_session_core::group_locator::sent_by_own(own, from)
        )
    }

    /// How many datagrams this link's own send socket sent it has read past since it was bound:
    /// what the system looped back to the joined socket, which the session never sees. The first
    /// is also said in the log, once for the link, so a lab knows the loopback reached the link
    /// and the link kept it from the session. Zero on a driver with no send socket of its own.
    pub fn own_datagrams_read_past(&self) -> u64 {
        self.own_read_past
    }

    /// R2852 — the address [`LinkDriver::send`] writes to: for a multicast
    /// driver, the group and its port. `None` for a driver with no link peer
    /// (`Self::bind_reply_unicast`).
    pub fn peer_addr(&self) -> Option<SocketAddr> {
        self.peer
    }

    /// R2611 — the egress interface the KERNEL holds for this socket, read back
    /// from `IP_MULTICAST_IF`.
    ///
    /// A pin is a setsockopt, and a setsockopt that returned `Ok` is not yet
    /// evidence: the value the kernel kept is. This is the same instrument
    /// R2584 used to witness the v6 pin from `/proc` and from
    /// `IPV6_MULTICAST_IF`, and it is what lets a scouting fan-out be graded on
    /// a host with ONE network interface — the pin is decidable per socket,
    /// where delivery needs a second NIC to discriminate.
    ///
    /// `0.0.0.0` is the kernel's "unpinned", so a caller can tell a socket that
    /// leaves by the default route from one that was pinned to an address.
    #[cfg(all(feature = "locator-iface", feature = "transport-link-udp"))]
    pub fn multicast_egress_v4(&self) -> io::Result<std::net::Ipv4Addr> {
        // The pin that matters is the one on the socket datagrams leave from.
        socket2::SockRef::from(self.sending_socket()?).multicast_if_v4()
    }
}

#[cfg(feature = "transport-link-udp")]
impl LinkDriver for UdpDriver {
    async fn open(&mut self) -> io::Result<()> {
        if self.socket.is_some() && self.peer.is_some() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "UdpDriver::open requires from_socket constructor",
            ))
        }
    }

    async fn send(&mut self, frame: &TxFrame<'_>, _reliability: Reliability) -> io::Result<()> {
        // UDP link layer is best-effort by definition; Reliability
        // hint is the session FSM's concern (it may resend on the
        // RELIABLE channel via a sequence-number window). Here we
        // just write the datagram.
        let peer = self
            .peer
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no peer address"))?;
        self.sending_socket()?.send_to(frame.bytes, peer).await?;
        Ok(())
    }

    async fn close(&mut self) -> io::Result<()> {
        // UdpSocket has no kernel-level "close" handshake; dropping
        // the socket releases the FD. Set our handle to None so
        // subsequent calls report NotConnected.
        self.socket = None;
        self.send_socket = None;
        self.own_source = None;
        self.own_read_past = 0;
        self.peer = None;
        Ok(())
    }

    async fn poll_event(&mut self) -> LinkEvent {
        let socket = match self.socket.as_ref() {
            Some(s) => s,
            None => {
                return LinkEvent::Lost {
                    cause: LostCause::PeerClosed,
                }
            }
        };
        // A wildcard-bound group socket keeps the datagrams sent to its own groups alone, by their
        // destination.
        #[cfg(all(
            any(
                feature = "scouting-active",
                feature = "scouting-responder",
                feature = "transport-multicast"
            ),
            any(
                target_os = "linux",
                target_os = "android",
                target_os = "macos",
                windows
            )
        ))]
        let (told, foreign) = (self.told.as_ref(), &self.foreign_read_past);
        // Item 902 — a write the link's send half could not make is the link's
        // loss too. The latch is read FIRST (`biased`) and its error is the
        // same `Err` a failed receive is, so both reach the one arm below.
        let received = loop {
            let received = tokio::select! {
                biased;
                () = self.write_latch.tripped() => {
                    Err(io::Error::other("a write on this link failed"))
                }
                received = async {
                    #[cfg(all(any(feature = "scouting-active", feature = "scouting-responder", feature = "transport-multicast"), any(target_os = "linux", target_os = "android", target_os = "macos", windows)))]
                    if let Some(told) = told {
                        return Self::receive_told(socket, told, foreign).await;
                    }
                    Self::receive_datagram(socket).await
                } => received,
            };
            // What this member's send socket sent comes back on the joined socket while the
            // loopback is on, and is read past here, before the session reads or counts it.
            match &received {
                Ok(frame) if self.sent_this(frame) => {
                    self.own_read_past = self.own_read_past.saturating_add(1);
                    if let (1, Some(own)) = (self.own_read_past, self.own_source) {
                        log::info!("udp group link from {own}: reads past its own datagrams");
                    }
                }
                _ => break received,
            }
        };
        match received {
            // Carry the datagram source so a multicast consumer can
            // attribute Frame / KeepAlive / Close to a peer by address
            // (harmless for unicast, which ignores it).
            Ok(frame) => LinkEvent::Rx(frame),
            Err(error) => LinkEvent::Lost {
                cause: crate::lost_of_io(&error),
            },
        }
    }
}

#[cfg(all(test, feature = "transport-link-tcp"))]
mod poll_framed_lowlatency_tests {
    use super::*;
    use crate::frame_arena::{FrameArena, HeapArena, RecycledBuf, RecyclingArena, MAX_FRAME};

    /// R2740 — THE ARENA'S BUFFER IS WHERE THE FRAME LANDS, observed in the
    /// arena rather than in the payload.
    ///
    /// ⚠ THE OBVIOUS FORM OF THIS TEST CANNOT FAIL, and the first draft was
    /// it. Asserting that one buffer serves two frames — take a probe, compare
    /// addresses — passes just as well when `poll_framed` ignores its arena
    /// entirely and allocates: an untouched pool still hands back the same
    /// buffer every time, so a stable address is evidence of nothing. So is
    /// the payload: both destinations produce identical bytes, which is why
    /// every other test in this module is blind to the question.
    ///
    /// What discriminates is the ARENA'S OWN STORAGE AFTER THE FRAME. The pool
    /// is poisoned to `0xFF` before the loop sees it and holds exactly one
    /// buffer, so once a frame completes and is dropped — which since R2971 is
    /// what sends that buffer home — taking it back answers whether the loop
    /// wrote there:
    ///
    ///   * `[..2]` is the LENGTH PREFIX the loop copied in, which nothing else
    ///     in this test could have written;
    ///   * `[2..8]` is the payload the reader consumed from the stream;
    ///   * and the byte just past the frame is still `0xFF`, which says the
    ///     loop wrote the frame's extent and not a byte more — the property
    ///     that makes reuse SOUND rather than lucky, since `[..w]` is
    ///     overwritten by the prefix and `[w..]` by reads that only complete
    ///     at `offset == frame.len()`.
    ///
    /// The second frame is deliberately SHORTER than the first, so a leak of
    /// the first frame's tail would show up in its payload.
    #[tokio::test]
    async fn the_frame_lands_in_the_arenas_own_buffer() {
        let mut arena = RecyclingArena::new(1, MAX_FRAME);
        // Poison the population before the loop can touch it: take the single
        // buffer, fill it, and let the drop send it home.
        {
            let mut seed = arena.take(MAX_FRAME);
            seed.as_mut().fill(0xFF);
        }

        let mut wire: Vec<u8> = Vec::new();
        wire.extend_from_slice(&6u16.to_le_bytes());
        wire.extend_from_slice(b"ABCDEF");
        wire.extend_from_slice(&2u16.to_le_bytes());
        wire.extend_from_slice(b"gh");
        let mut src: &[u8] = &wire;

        let mut st: ReadState<RecycledBuf> = ReadState::Idle;

        let first = poll_framed(&mut st, &mut src, false, &mut arena).await;
        let LinkEvent::Rx(first) = first else {
            panic!("the first frame decodes, got {first:?}");
        };
        assert_eq!(first.bytes, b"ABCDEF", "the long frame reads back whole");
        // R2971 — the buffer goes home when the FRAME drops, not when the read
        // completes: the frame is the buffer now (see
        // `frame_arena`'s `a_completed_frame_holds_its_pooled_buffer_until_it_drops`).
        // So the storage is inspected after the frame is gone, which is when a
        // loop reusing it would next see it.
        drop(first);

        {
            let back = arena.take(MAX_FRAME);
            let storage = back.as_ref();
            assert_eq!(
                &storage[..8],
                b"\x06\x00ABCDEF",
                "the arena's own buffer holds the wire bytes -- an allocating \
                 loop would leave it poisoned"
            );
            assert_eq!(storage[8], 0xFF, "and only the frame's extent was written");
        }

        let second = poll_framed(&mut st, &mut src, false, &mut arena).await;
        let LinkEvent::Rx(second) = second else {
            panic!("the second frame decodes, got {second:?}");
        };
        assert_eq!(
            second.bytes, b"gh",
            "the short frame carries neither the poison nor the long frame's tail"
        );
    }

    /// transport-lowlatency — a 4-byte u32 length prefix over `u16::MAX` is
    /// rejected (`Lost`) BEFORE allocation, mirroring zenoh's over-max batch
    /// rejection ("Batch len is invalid"). Guards the lowlatency rx path against
    /// a hostile peer forcing wz to allocate an attacker-chosen buffer (the u16
    /// path is inherently capped by its type; the u32 path is not).
    #[tokio::test]
    async fn lowlatency_rx_rejects_oversize_u32_prefix() {
        // u32 LE 0x0001_0000 = 65536 = u16::MAX + 1.
        let bytes = [0x00u8, 0x00, 0x01, 0x00];
        let mut src: &[u8] = &bytes;
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, true, &mut HeapArena).await;
        // R2288 — the CAUSE is asserted, not just the refusal. `Lost { .. }`
        // was what this test checked until the reachability gate derived that
        // nothing tied it to the `PeerClosed` the site actually returns: a
        // wildcard passes equally well if the site is changed to `OsError`, and
        // the two causes exist to be told apart by a caller.
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::PeerClosed
                }
            ),
            "an over-max lowlatency prefix is refused as PeerClosed, got {ev:?}"
        );
    }

    /// R2271 (open-debt item 577) — a zero-length batch is SKIPPED, and the
    /// frame behind it still arrives.
    ///
    /// The measured failure: a genuine zenohd on its abandon path writes a
    /// zero-length batch instead of the `0x3 Drop` marker, wz met it as
    /// `InboundParseError::Empty`, and the link went `LinkLost(PeerClosed)`.
    /// One harmless malformed batch from a peer ended the session.
    ///
    /// ⛔ THE SECOND FRAME IS THE ASSERTION, not the absence of a `Lost`. A fix
    /// that skipped the empty batch and then lost its place in the stream would
    /// satisfy "no Lost" perfectly well by hanging or by returning garbage; only
    /// reading the NEXT frame correctly says the state machine resynchronised.
    /// The two frames are handed over in one buffer for the same reason -- a
    /// second `poll_framed` over a fresh slice would not test that at all.
    ///
    /// ⛔ AND THE CONTROL IS IN THE SAME TEST: a batch that is malformed while
    /// NOT being empty must still be `Lost`. Without it this reads equally well
    /// as "the codec-error arm was deleted", which would be a much worse
    /// change than the one item 577 asked for.
    #[tokio::test]
    async fn a_zero_length_batch_is_skipped_and_the_next_frame_still_arrives() {
        let real = StreamEnvelope {
            payload_len: 3,
            payload: wz_codecs::Bytes::try_from(&[0x01u8, 0x02, 0x03] as &[u8])
                .expect("a three-byte payload fits the u16 stream envelope"),
        }
        .encode_to_vec();

        // An empty batch is the two prefix bytes and nothing else.
        let mut wire = vec![0x00u8, 0x00];
        wire.extend_from_slice(&real);
        let mut src: &[u8] = &wire;
        let mut st = ReadState::Idle;
        match poll_framed(&mut st, &mut src, false, &mut HeapArena).await {
            LinkEvent::Rx(rx) => assert_eq!(rx.bytes, vec![0x01, 0x02, 0x03]),
            other => panic!("the empty batch must be skipped, not {other:?}"),
        }

        // ...and TWO of them in a row, because a fix that consumed one by
        // falling through would pass the leg above and fail here.
        let mut wire = vec![0x00u8, 0x00, 0x00, 0x00];
        wire.extend_from_slice(&real);
        let mut src: &[u8] = &wire;
        let mut st = ReadState::Idle;
        match poll_framed(&mut st, &mut src, false, &mut HeapArena).await {
            LinkEvent::Rx(rx) => assert_eq!(rx.bytes, vec![0x01, 0x02, 0x03]),
            other => panic!("two empty batches must both be skipped, not {other:?}"),
        }

        // transport-lowlatency carries the same shape behind a 4-byte prefix,
        // and upstream tolerates it there too (`while reader.can_read()`).
        let mut wire = vec![0x00u8, 0x00, 0x00, 0x00];
        wire.extend_from_slice(&[0x02, 0x00, 0x00, 0x00, 0xAA, 0xBB]);
        let mut src: &[u8] = &wire;
        let mut st = ReadState::Idle;
        match poll_framed(&mut st, &mut src, true, &mut HeapArena).await {
            LinkEvent::Rx(rx) => assert_eq!(rx.bytes, vec![0xAA, 0xBB]),
            other => panic!("an empty lowlatency batch must be skipped, not {other:?}"),
        }

        // THE CONTROL: a batch that ENDS EARLY is still fatal. Declared length
        // 3, one byte delivered, then EOF -> `Lost`. Without this the whole
        // test reads equally well as "the failure arms were deleted".
        //
        // ⚠ This is not the control that was written FIRST, and the difference
        // is a finding rather than a detail. The first attempt fed a "malformed
        // but non-empty" batch and expected the envelope decode to refuse it --
        // and it did not, because this call site always hands the codec
        // `2 + payload_len` bytes taken from those very two, so the two reads of
        // one number always agree. R2271 recorded the reason as "`decode` fails
        // on exactly one condition, fewer than two bytes remaining"; R2288
        // measured that and it is WRONG -- `decode` has four failure exits, and
        // on a SHORT frame it does not take any of them, it panics indexing
        // `raw[2..2 + payload_len]`. The conclusion R2271 drew from it survived
        // the correction: the arm had no path to being true. R2288 removed it
        // (item 610) and gave every surviving refusal a `REACHED-BY:` marker
        // plus the test named there. EOF is a reachable fatal case, so EOF is
        // the control here; the other four have tests of their own below.
        let wire = [0x03u8, 0x00, 0xAA];
        let mut src: &[u8] = &wire;
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(ev, LinkEvent::Lost { .. }),
            "a truncated batch must still lose the link, got {ev:?}"
        );
    }

    /// R2288 (open-debt item 610) — a reader that always fails, so the two
    /// `Err(_) => Lost { OsError }` refusals in [`poll_framed`] have an input
    /// that reaches them.
    ///
    /// Both were unmeasured before this round for the same reason item 610's
    /// arm was: nothing in the suite could produce an IO error from a `&[u8]`,
    /// which is what every other test here reads from. They differ from the
    /// dead arm in the way that matters -- the OS really can fail a read
    /// mid-frame, so the path exists and only the INPUT was missing.
    /// `failing_after` distinguishes the prefix site from the payload site:
    /// bytes flow until that many have been handed over, then every read errors.
    struct FailingReader {
        bytes: Vec<u8>,
        cursor: usize,
        failing_after: usize,
    }

    impl tokio::io::AsyncRead for FailingReader {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            if self.cursor >= self.failing_after {
                return std::task::Poll::Ready(Err(io::Error::other("injected read failure")));
            }
            let end = (self.cursor + buf.remaining())
                .min(self.failing_after)
                .min(self.bytes.len());
            let chunk = &self.bytes[self.cursor..end];
            buf.put_slice(chunk);
            self.cursor = end;
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// R2288 (item 610) — the `Ok(0)` refusal while reading the LENGTH PREFIX.
    /// A peer that closes between frames delivers zero bytes at frame start.
    #[tokio::test]
    async fn a_stream_that_ends_before_the_prefix_loses_the_link() {
        let mut src: &[u8] = &[];
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::PeerClosed
                }
            ),
            "EOF at frame start is PeerClosed, got {ev:?}"
        );
        assert!(
            matches!(st, ReadState::Idle),
            "the state machine must reset so a retry inherits no partial buffer"
        );
    }

    /// R2288 (item 610) — the `Err(_)` refusal while reading the LENGTH PREFIX,
    /// which is `OsError` rather than `PeerClosed`: the distinction is the whole
    /// point of having two causes, and nothing measured it until this round.
    #[tokio::test]
    async fn an_io_error_reading_the_prefix_loses_the_link() {
        let mut src = FailingReader {
            bytes: vec![0x02, 0x00],
            cursor: 0,
            failing_after: 0,
        };
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                }
            ),
            "a failed prefix read is OsError, not PeerClosed, got {ev:?}"
        );
    }

    /// R2288 (item 610) — the `Ok(0)` refusal MID-PAYLOAD. Distinct from the
    /// prefix site above: the length was accepted, the buffer allocated, and the
    /// peer then stopped short of filling it.
    #[tokio::test]
    async fn a_frame_truncated_mid_payload_loses_the_link() {
        // Declared 4 bytes of payload, two delivered, then EOF.
        let wire = [0x04u8, 0x00, 0xAA, 0xBB];
        let mut src: &[u8] = &wire;
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::PeerClosed
                }
            ),
            "a payload that ends early is PeerClosed, got {ev:?}"
        );
        assert!(
            matches!(st, ReadState::Idle),
            "a half-filled frame must not survive into the next read"
        );
    }

    /// R2288 (item 610) — the `Err(_)` refusal MID-PAYLOAD, the fifth and last
    /// way this function can refuse. `failing_after: 2` lets the whole prefix
    /// through and fails the read that would have filled the payload.
    #[tokio::test]
    async fn an_io_error_reading_the_payload_loses_the_link() {
        let mut src = FailingReader {
            bytes: vec![0x04, 0x00, 0xAA, 0xBB, 0xCC, 0xDD],
            cursor: 0,
            failing_after: 2,
        };
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                }
            ),
            "a failed payload read is OsError, got {ev:?}"
        );
    }

    /// A reader that hands over at most `max` bytes per read, so a prefix or a payload is
    /// cut wherever the test wants: the shape a stream has when the peer's writes arrive in
    /// pieces.
    struct Chunked {
        bytes: Vec<u8>,
        cursor: usize,
        max: usize,
    }

    impl tokio::io::AsyncRead for Chunked {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            let end = (self.cursor + buf.remaining().min(self.max)).min(self.bytes.len());
            let chunk = &self.bytes[self.cursor..end];
            buf.put_slice(chunk);
            self.cursor = end;
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// The `Ok(0)` refusal INSIDE the length prefix: one byte of a two-byte prefix, then
    /// EOF. The read of the start of a frame returns the byte, the prefix is cut by it, and
    /// the read that should complete it finds the stream closed.
    #[tokio::test]
    async fn a_stream_that_ends_inside_the_prefix_loses_the_link() {
        let mut src: &[u8] = &[0x05];
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::PeerClosed
                }
            ),
            "EOF inside the prefix is PeerClosed, got {ev:?}"
        );
        assert!(
            matches!(st, ReadState::Idle),
            "a half-read prefix must not survive into the next read"
        );
    }

    /// The `Err(_)` refusal INSIDE the length prefix: `failing_after: 1` gives one byte of
    /// the prefix and fails the read that would have given the other.
    #[tokio::test]
    async fn an_io_error_inside_the_prefix_loses_the_link() {
        let mut src = FailingReader {
            bytes: vec![0x02, 0x00, 0xAA, 0xBB],
            cursor: 0,
            failing_after: 1,
        };
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, false, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                }
            ),
            "a failed read inside the prefix is OsError, got {ev:?}"
        );
    }

    /// The u32 prefix of the lowlatency framing cut after its first byte, and over the
    /// bound once whole: refused before anything is allocated, on the path a prefix takes
    /// when it arrives in pieces as it does on the path where it arrives whole
    /// (`lowlatency_rx_rejects_oversize_u32_prefix`).
    #[tokio::test]
    async fn an_oversize_prefix_that_arrives_in_pieces_is_refused_too() {
        let mut src = Chunked {
            bytes: vec![0x00, 0x00, 0x01, 0x00],
            cursor: 0,
            max: 1,
        };
        let mut st = ReadState::Idle;
        let ev = poll_framed(&mut st, &mut src, true, &mut HeapArena).await;
        assert!(
            matches!(
                ev,
                LinkEvent::Lost {
                    cause: LostCause::PeerClosed
                }
            ),
            "an over-max prefix is PeerClosed however it arrives, got {ev:?}"
        );
    }

    /// The frames of one stream, small ones and an empty batch and one longer than a read
    /// ahead takes, wherever the stream is cut: whole in one read, and in pieces of one, two,
    /// three and seven bytes. Every cut must give the same payloads in the same order, and
    /// then the stream's end. This is the property the read ahead must keep: the bytes it
    /// takes beyond a frame are the next frame's, not lost and not repeated.
    #[tokio::test]
    async fn the_frames_of_a_stream_come_out_the_same_wherever_the_reads_cut_it() {
        // 0 is the empty batch, which is skipped; 600 is longer than `LEAD_BYTES`.
        let sizes = [1usize, 3, 0, 5, 600, 2, 511, 1, 510, 2];
        let mut wire = Vec::new();
        let mut expected: Vec<Vec<u8>> = Vec::new();
        for (i, size) in sizes.iter().enumerate() {
            let payload: Vec<u8> = (0..*size).map(|b| (b + i) as u8).collect();
            wire.extend_from_slice(&(*size as u16).to_le_bytes());
            wire.extend_from_slice(&payload);
            if *size > 0 {
                expected.push(payload);
            }
        }
        for max in [usize::MAX, 1, 2, 3, 7, 64, 513] {
            let mut src = Chunked {
                bytes: wire.clone(),
                cursor: 0,
                max,
            };
            let mut st = ReadState::Idle;
            let mut got: Vec<Vec<u8>> = Vec::new();
            loop {
                match poll_framed(&mut st, &mut src, false, &mut HeapArena).await {
                    LinkEvent::Rx(rx) => got.push(rx.bytes.to_vec()),
                    LinkEvent::Lost {
                        cause: LostCause::PeerClosed,
                    } => break,
                    other => panic!("max {max}: unexpected {other:?}"),
                }
            }
            assert_eq!(got, expected, "max {max}: the frames differ");
        }
    }

    /// R2288 (open-debt item 610) — THE CONTRACT THAT REPLACES THE DEAD ARM.
    ///
    /// [`poll_framed`] no longer routes the completed 2-byte frame back through
    /// `StreamEnvelope::decode`, because that decode re-read a number this loop
    /// had just written and could not disagree with it. What the codec still
    /// owns is the shape ITSELF, on the write side -- so the binding that keeps
    /// the two halves in step is this: whatever `StreamEnvelope::encode_to_vec`
    /// emits, this reader must unframe back to the same payload.
    ///
    /// ⛔ THE ASSERTION IS THE ROUND TRIP, not the byte layout. Pinning
    /// `wire[0..2]` to a hand-written little-endian pair would pass even if the
    /// reader were changed to read big-endian, since the test would then be
    /// checking the codec against a literal instead of against the reader. Two
    /// payload lengths whose LE and BE encodings differ (`0x0102`) are what make
    /// an endianness flip on either side fail here.
    #[tokio::test]
    async fn the_writers_codec_frames_what_this_reader_unframes() {
        for payload in [
            vec![0xAAu8],
            vec![0x01, 0x02, 0x03],
            // 258 bytes: payload_len 0x0102, whose LE and BE encodings differ,
            // so a width or endianness change on either half is visible here.
            vec![0x5A; 258],
        ] {
            let wire = StreamEnvelope {
                payload_len: payload.len() as u16,
                payload: wz_codecs::Bytes::try_from(payload.as_slice())
                    .expect("a payload of at most 258 bytes fits the u16 stream envelope"),
            }
            .encode_to_vec();
            let mut src: &[u8] = &wire;
            let mut st = ReadState::Idle;
            match poll_framed(&mut st, &mut src, false, &mut HeapArena).await {
                LinkEvent::Rx(rx) => assert_eq!(
                    rx.bytes, payload,
                    "the reader must unframe exactly what the codec framed"
                ),
                other => panic!("codec-framed wire must arrive as Rx, not {other:?}"),
            }
        }
    }
}

/// R311y832 — the three multicast knobs a UDP locator's `#`-config span can
/// carry, as one value rather than three parameters.
///
/// zenoh names them together in one module (`config::UDP_MULTICAST_IFACE` /
/// `_JOIN` / `_TTL`, `zenoh-link-udp/src/lib.rs:108-112`) and consumes them in
/// one function, so they travel together here too. The struct is also what
/// keeps the two constructors below from growing a fourth and fifth positional
/// argument — the R311y808 shape, where folding two parameters into one value
/// shortened the signature instead of lengthening it.
///
/// ⚠ R2791 — "them" was THREE keys and is five. The citation above names the
/// keys the udp crate DECLARES, which is not the set its multicast link READS:
/// that link also reads `bind` and `dscp`, declared a crate away in
/// `zenoh-link-commons`
/// (`io/zenoh-link-commons/src/lib.rs` @ `pub const BIND_SOCKET: &str = "bind";`)
/// and pulled off the endpoint config beside the three above
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `let bind_socket = config.get(BIND_SOCKET);`).
/// Deriving this surface from the declared list ALONE is what left wz's
/// multicast sockets applying neither key — the gap had no field to sit in, so
/// no caller could pass one and no reader could miss it.
///
/// [`Self::of_policy`] is the pre-R311y832 behaviour byte for byte: no interface pin, no
/// extra groups, and the OS hop limit, with the two link policies as the snapshot holds them.
#[derive(Debug, Clone, Copy)]
#[cfg(any(
    feature = "scouting-active",
    feature = "scouting-responder",
    feature = "transport-multicast"
))]
pub struct McastSocketConfig<'a> {
    /// `#iface=<name-or-ip>` (R311y454): which interface's membership is
    /// installed and which one egress leaves by.
    pub iface: Option<&'a str>,
    /// `#ttl=<n>`: the multicast hop limit. `None` leaves the OS default, which
    /// is 1 — one subnet.
    pub ttl: Option<u32>,
    /// `#join=<group>` groups, joined in addition to the locator's own group, each of its
    /// family.
    pub extra_joins: &'a [std::net::IpAddr],
    /// R2791 — `#bind=<host:port>` (zenoh `BIND_SOCKET`): the LOCAL address the
    /// SENDING socket binds, of the group's family. Read by the egress constructor only; the
    /// joined socket binds its family's wildcard or it cannot receive the group at
    /// all, which is the split upstream makes between the `ucast_sock` it binds
    /// here and the `mcast_sock` it does not.
    pub bind: Option<std::net::SocketAddr>,
    /// R2791 — `#dscp=<value>` (zenoh `DSCP`): written to `IP_TOS` /
    /// `IPV6_TCLASS` on whichever socket SENDS, keyed to the group's family as
    /// upstream keys it.
    pub dscp: Option<u32>,
    /// The `multicast-loopback` policy: whether `IP_MULTICAST_LOOP` is set on the sockets
    /// this config opens, and to what. Upstream's value is the operating system's setting,
    /// left alone.
    pub loopback: MulticastLoopback,
    /// The `multicast-link-requires-iface` policy: a multicast link whose locator chose no
    /// interface is refused. Scouting sockets are not links and do not read it; `false` is
    /// upstream's behaviour.
    pub link_requires_iface: bool,
}

#[cfg(any(
    feature = "scouting-active",
    feature = "scouting-responder",
    feature = "transport-multicast"
))]
impl McastSocketConfig<'_> {
    /// No socket key, and the two link policies as `policy`, the snapshot of the node that
    /// opens the socket, holds them.
    pub const fn of_policy(policy: &wz_session_core::policy::SessionPolicy) -> Self {
        Self {
            iface: None,
            ttl: None,
            extra_joins: &[],
            bind: None,
            dscp: None,
            loopback: policy.multicast_loopback(),
            link_requires_iface: policy.multicast_link_requires_iface(),
        }
    }
}

#[cfg(any(
    feature = "scouting-active",
    feature = "scouting-responder",
    feature = "transport-multicast"
))]
impl McastSocketConfig<'_> {
    /// The socket-facing config the neutral builder reads: every key but `#dscp=`, which is set
    /// on the tokio socket after it is adopted.
    ///
    /// R311y833 — gated on `transport-link-udp` as well as this impl's own
    /// `any(scouting-active, transport-multicast)`, because its callers are `UdpDriver`'s binds
    /// and `UdpDriver`'s whole impl block carries the udp gate. The union
    /// `wz-runtime-tokio-multicast-tests` forces — multicast ON, `transport-link-udp` OFF under
    /// `--no-default-features` — would leave this method compiled and uncalled, which Layer C1cf
    /// reads as dead code.
    #[cfg(feature = "transport-link-udp")]
    fn neutral(&self) -> wz_host_net::multicast::SocketConfig<'_> {
        wz_host_net::multicast::SocketConfig {
            iface: self.iface,
            ttl: self.ttl,
            extra_joins: self.extra_joins,
            bind: self.bind,
            loopback: match self.loopback {
                MulticastLoopback::OsDefault => wz_host_net::multicast::Loopback::OsDefault,
                MulticastLoopback::On => wz_host_net::multicast::Loopback::On,
                MulticastLoopback::Off => wz_host_net::multicast::Loopback::Off,
            },
            link_requires_iface: self.link_requires_iface,
        }
    }
}

#[cfg(all(
    feature = "transport-link-udp",
    any(
        feature = "scouting-active",
        feature = "scouting-responder",
        feature = "transport-multicast"
    )
))]
use wz_host_net::multicast::RxBind;

/// R311y832 — the owned form of [`McastSocketConfig`], for the seams that cross
/// a `tokio::spawn` and so cannot borrow. Same keys, same meaning; the
/// borrowed view is taken back with [`as_socket_config`](Self::as_socket_config)
/// at the socket.
///
/// The keys are the group endpoint as
/// [`parse_group_locator`](wz_session_core::group_locator::parse_group_locator) read it, the
/// reader every engine opens a group from, so this runtime refuses what the others refuse
/// (an endpoint past `MAX_GROUP_ENDPOINT_LEN`, a `join` or `bind` of the other family)
/// before any socket exists, and holds every key, `bind` and `dscp` among them.
#[derive(Debug, Clone)]
#[cfg(any(
    feature = "scouting-active",
    feature = "scouting-responder",
    feature = "transport-multicast"
))]
pub struct McastGroupOptions {
    /// The socket keys of the group's endpoint; `None` for a group no endpoint named, which
    /// states none.
    pub keys: Option<wz_session_core::group_locator::UdpGroup>,
    /// The `multicast-loopback` policy, as [`McastSocketConfig::loopback`].
    pub loopback: MulticastLoopback,
    /// The `multicast-link-requires-iface` policy, as
    /// [`McastSocketConfig::link_requires_iface`].
    pub link_requires_iface: bool,
}

#[cfg(any(
    feature = "scouting-active",
    feature = "scouting-responder",
    feature = "transport-multicast"
))]
impl McastGroupOptions {
    /// No socket key, and the two link policies as `policy`, the snapshot of the node that
    /// joins the group, holds them ([`McastSocketConfig::of_policy`]).
    pub const fn of_policy(policy: &wz_session_core::policy::SessionPolicy) -> Self {
        Self {
            keys: None,
            loopback: policy.multicast_loopback(),
            link_requires_iface: policy.multicast_link_requires_iface(),
        }
    }

    /// Borrow this as the socket-facing config.
    pub fn as_socket_config(&self) -> McastSocketConfig<'_> {
        use wz_session_core::group_locator::UdpGroup;

        let keys = self.keys.as_ref();
        McastSocketConfig {
            iface: keys.and_then(UdpGroup::iface),
            ttl: keys.and_then(UdpGroup::ttl),
            extra_joins: keys.map(UdpGroup::joins).unwrap_or_default(),
            bind: keys.and_then(UdpGroup::bind),
            dscp: keys.and_then(UdpGroup::dscp),
            loopback: self.loopback,
            link_requires_iface: self.link_requires_iface,
        }
    }
}

/// R311y832 — the UDP multicast locator config surface
/// (zenoh `zenoh-link-udp/src/lib.rs:108-112`: `iface` / `join` / `ttl`).
#[cfg(all(test, feature = "transport-multicast", feature = "transport-link-udp"))]
mod udp_multicast_config_tests {
    use super::*;
    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

    /// A group and port nothing else on this host is expected to use, so two
    /// cases in one test binary do not collide on the membership.
    const GROUP: std::net::Ipv4Addr = std::net::Ipv4Addr::new(239, 255, 91, 32);

    /// On the wire: a link socket with no `#iface=` leaves by the interface the
    /// choice names, read back from the kernel -- the egress half. The
    /// expectation is derived the way the product derives it, from the live
    /// list, so a host whose first interface is anything at all passes only when
    /// the socket really took it.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn an_unpinned_link_socket_leaves_by_the_chosen_interface() {
        // The group is joined with no interface named, which takes a multicast route the host
        // need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(an_unpinned_link_socket_leaves_by_the_chosen_interface),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let d = UdpDriver::bind_multicast(GROUP, 0, defaults())
            .await
            .expect("bind the group");
        let sock = d.socket.as_ref().expect("bound");
        let egress = socket2::SockRef::from(&**sock)
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF");
        let expected = crate::link_interfaces::unicast_addresses_of_multicast_interfaces()
            .and_then(|ips| {
                ips.into_iter().find_map(|ip| match ip {
                    std::net::IpAddr::V4(a) if !a.is_loopback() => Some(a),
                    _ => None,
                })
            })
            .unwrap_or(std::net::Ipv4Addr::UNSPECIFIED);
        assert_eq!(egress, expected);
    }

    /// A datagram the link's own send socket sent comes back on the joined socket while the
    /// loopback is on, and the link reads past it to another member's in the same poll. The
    /// CONTROL is that member's datagram, taken with its source. Built over unicast loopback
    /// sockets, which run the same `poll_event`. Turned red by a link that hands the session its
    /// own datagram, or one that drops a member's from the same address on another port, and by
    /// a link that does not count the datagram it read past or counts the member's.
    #[tokio::test]
    async fn a_link_reads_past_what_its_own_send_socket_sent() {
        let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let read = UdpSocket::bind(loopback).await.expect("the joined half");
        let send = UdpSocket::bind(loopback).await.expect("the send half");
        let member = UdpSocket::bind(loopback).await.expect("a member's socket");
        let at = read.local_addr().expect("bound");
        let own = send.local_addr().expect("bound");
        send.send_to(b"own", at).await.expect("sent");
        member.send_to(b"member", at).await.expect("sent");
        let mut link = UdpDriver {
            socket: Some(std::sync::Arc::new(read)),
            send_socket: Some(std::sync::Arc::new(send)),
            own_source: Some(own),
            own_read_past: 0,
            foreign_read_past: core::sync::atomic::AtomicU64::new(0),
            peer: Some(at),
            write_latch: Default::default(),
            #[cfg(all(
                any(
                    feature = "scouting-active",
                    feature = "scouting-responder",
                    feature = "transport-multicast"
                ),
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    windows
                )
            ))]
            told: None,
        };
        assert_eq!(link.own_datagrams_read_past(), 0, "nothing read yet");
        match link.poll_event().await {
            LinkEvent::Rx(frame) => {
                assert_eq!(frame.src, Some(member.local_addr().expect("bound")));
                assert_eq!(&*frame.bytes, b"member");
            }
            _ => panic!("the member's datagram, past the link's own"),
        }
        assert_eq!(
            link.own_datagrams_read_past(),
            1,
            "the own datagram read past is counted, the member's is not"
        );
    }

    /// What a group link read whose joined socket the host also joined to another group on the
    /// same port, which every host honours, so the destination check meets a foreign datagram on
    /// every host. `judged`: the link as it opens, keeping its own group's datagrams by
    /// destination; otherwise the CONTROL, the link with its reading of destinations taken away.
    /// Returns whether it read its own group's datagram, the other's, and how many it dropped.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))]
    async fn foreign_membership_read(judged: bool, own: std::net::Ipv4Addr) -> (bool, bool, u64) {
        let other = std::net::Ipv4Addr::new(
            own.octets()[0],
            own.octets()[1],
            own.octets()[2],
            own.octets()[3].wrapping_add(1),
        );
        let iface = std::env::var("WZ_TEST_GROUP_IFACE").ok();
        let cfg = McastSocketConfig {
            iface: iface.as_deref(),
            loopback: MulticastLoopback::On,
            ..defaults()
        };
        let mut link = UdpDriver::bind_multicast_link(own, 0, cfg)
            .await
            .expect("the link joins its group");
        let joined = link
            .socket
            .as_ref()
            .expect("a link has a joined half")
            .clone();
        let port = joined.local_addr().expect("a bound socket").port();
        let on = iface
            .as_deref()
            .and_then(|iface| iface.parse::<std::net::Ipv4Addr>().ok())
            .unwrap_or(std::net::Ipv4Addr::UNSPECIFIED);
        joined
            .join_multicast_v4(other, on)
            .expect("the host joins the link's socket to the other group too");
        if !judged {
            link.told = None;
        }
        let sender = UdpDriver::bind_multicast_link(own, port, cfg)
            .await
            .expect("a third member");
        let send = sender
            .send_socket
            .as_ref()
            .expect("a link sends from a socket of its own");
        for (group, payload) in [(own, &b"to-own"[..]), (other, &b"to-other"[..])] {
            send.send_to(payload, (group, port)).await.expect("sent");
        }
        let (mut heard_own, mut heard_other) = (false, false);
        let window = tokio::time::Instant::now() + std::time::Duration::from_millis(500);
        while let Ok(event) = tokio::time::timeout_at(window, link.poll_event()).await {
            if let LinkEvent::Rx(frame) = event {
                heard_own |= &*frame.bytes == b"to-own";
                heard_other |= &*frame.bytes == b"to-other";
            }
        }
        (heard_own, heard_other, link.foreign_datagrams())
    }

    /// A group link whose joined socket also holds another group's membership on its port keeps
    /// its own group's datagram and drops the other's, counting it. Turned red by a link that
    /// reads a datagram whatever its destination.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))]
    #[tokio::test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    async fn a_link_drops_the_datagrams_of_a_group_its_socket_also_joined() {
        let read = foreign_membership_read(true, std::net::Ipv4Addr::new(239, 255, 91, 40)).await;
        println!("a link whose socket also joined another group, judged: {read:?}");
        assert!(read.0, "its own group: {read:?}");
        assert!(!read.1, "not the other group: {read:?}");
        assert!(read.2 >= 1, "the other group's datagram counted: {read:?}");
    }

    /// The CONTROL: the same socket with no destination read reads both groups, so the host did
    /// hand the link the other group's datagram. Turned red by a host that does not deliver a
    /// membership's datagrams, which would leave the judged test proving nothing.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))]
    #[tokio::test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    async fn a_link_unjudged_reads_a_group_its_socket_also_joined() {
        let read = foreign_membership_read(false, std::net::Ipv4Addr::new(239, 255, 91, 42)).await;
        println!("a link whose socket also joined another group, unjudged (CONTROL): {read:?}");
        assert!(
            read.0 && read.1,
            "CONTROL: both groups reach the socket: {read:?}"
        );
    }

    /// A link named with port 0 is given its port by the system, and the group is addressed by it:
    /// the driver writes to `group:port` of its bound socket, as the locator it lists says.
    #[tokio::test]
    async fn a_link_named_with_port_zero_is_addressed_by_the_port_it_was_given() {
        // The group is joined with no interface named, which takes a multicast route the host
        // need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_link_named_with_port_zero_is_addressed_by_the_port_it_was_given),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let link = UdpDriver::bind_multicast_link(GROUP, 0, defaults())
            .await
            .expect("bind the link");
        let bound = link
            .socket
            .as_ref()
            .expect("a link has a joined half")
            .local_addr()
            .expect("a bound socket");
        let peer = link.peer_addr().expect("a link has a destination");
        assert_ne!(bound.port(), 0);
        assert_eq!(peer.port(), bound.port());
        assert_eq!(peer.ip(), std::net::IpAddr::from(GROUP));
    }

    /// The snapshot's `multicast-link-requires-iface` value, or `None` where the build's domain
    /// leaves `value` out.
    /// The config of a node of the build defaults. These cases are about the socket keys; each
    /// case about a policy selects its own snapshot.
    /// No socket key, under the policies of the original this runtime's sessions stand in for:
    /// zenoh's, whose link opens on the host's interface where its locator names none
    /// (`multicast-link-requires-iface` off). The build's defaults are zenoh-pico's, which refuse
    /// such a link, and are read by the tests of the policy itself.
    fn defaults() -> McastSocketConfig<'static> {
        McastSocketConfig::of_policy(&crate::policy::SessionPolicy::of_original(
            crate::policy::Original::Zenoh,
        ))
    }

    fn requiring_iface(
        value: crate::policy::MulticastLinkRequiresIface,
    ) -> Option<crate::policy::SessionPolicy> {
        let mut policy = crate::policy::SessionPolicy::defaults();
        policy
            .select_multicast_link_requires_iface(value)
            .is_ok()
            .then_some(policy)
    }

    /// The config carries the value of the snapshot it was made from to the socket builder, and
    /// not the build's: each value the domain allows reaches `neutral` as it was selected.
    #[test]
    fn the_socket_builder_reads_the_snapshot_the_config_was_made_from() {
        use crate::policy::MulticastLinkRequiresIface as Requires;
        for (value, on) in [(Requires::On, true), (Requires::Off, false)] {
            let Some(policy) = requiring_iface(value) else {
                continue;
            };
            assert_eq!(
                McastSocketConfig::of_policy(&policy)
                    .neutral()
                    .link_requires_iface,
                on
            );
            assert_eq!(
                McastGroupOptions::of_policy(&policy)
                    .as_socket_config()
                    .neutral()
                    .link_requires_iface,
                on
            );
        }
    }

    /// A group endpoint's keys, as the group reader read them, reach the socket-facing config
    /// each in its field, and a group named by no endpoint states none of them.
    #[test]
    fn a_group_endpoints_keys_reach_the_socket_config() {
        use wz_session_core::group_locator::{parse_group_locator, GroupLocator, PairRule};

        let Ok(GroupLocator::Udp(group)) = parse_group_locator(
            "udp/239.255.91.32:0#iface=lo;ttl=4;join=239.255.91.33;bind=127.0.0.1:0;dscp=0x28",
            PairRule::OF_THE_BUILD,
        ) else {
            panic!("a udp group endpoint");
        };
        let options = McastGroupOptions {
            keys: Some(group),
            ..McastGroupOptions::of_policy(&crate::policy::SessionPolicy::defaults())
        };
        let cfg = options.as_socket_config();
        assert_eq!(cfg.iface, Some("lo"));
        assert_eq!(cfg.ttl, Some(4));
        assert_eq!(
            cfg.extra_joins,
            [std::net::IpAddr::V4(std::net::Ipv4Addr::new(
                239, 255, 91, 33
            ))]
        );
        assert_eq!(
            cfg.bind,
            Some(SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0)))
        );
        assert_eq!(cfg.dscp, Some(0x28));

        let none = McastGroupOptions::of_policy(&crate::policy::SessionPolicy::defaults());
        let cfg = none.as_socket_config();
        assert_eq!(
            (cfg.iface, cfg.ttl, cfg.bind, cfg.dscp),
            (None, None, None, None)
        );
        assert!(cfg.extra_joins.is_empty());
    }

    /// The `multicast-link-requires-iface` value a link's config carries reaches the link this
    /// runtime opens: a link whose config chose no interface is refused as invalid input when
    /// the snapshot states the policy, and opens as it always did when it does not. Each value
    /// the build's domain allows is run, so a host build runs both.
    #[tokio::test]
    async fn a_link_with_no_interface_is_refused_or_opened_as_the_snapshot_says() {
        // The group is joined with no interface named, which takes a multicast route the host
        // need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_link_with_no_interface_is_refused_or_opened_as_the_snapshot_says),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        use crate::policy::MulticastLinkRequiresIface as Requires;
        if let Some(on) = requiring_iface(Requires::On) {
            let opened =
                UdpDriver::bind_multicast_link(GROUP, 0, McastSocketConfig::of_policy(&on)).await;
            let err = opened
                .err()
                .expect("a link with no interface is refused when the snapshot states the policy");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
        }
        if let Some(off) = requiring_iface(Requires::Off) {
            UdpDriver::bind_multicast_link(GROUP, 0, McastSocketConfig::of_policy(&off))
                .await
                .expect("a link with no interface opens when the snapshot does not state it");
        }
    }

    /// A link whose config chose an interface opens in both builds, so the refusal above is the
    /// missing choice and not the policy refusing every link. The interface is an address of the
    /// host's own, read live.
    #[tokio::test]
    #[cfg(all(target_os = "linux", feature = "locator-iface"))]
    async fn a_link_that_chose_an_interface_opens_in_either_build() {
        let Some(own) = crate::link_interfaces::unicast_addresses_of_multicast_interfaces()
            .and_then(|ips| {
                ips.into_iter().find_map(|ip| match ip {
                    std::net::IpAddr::V4(a) if !a.is_loopback() => Some(a),
                    _ => None,
                })
            })
        else {
            eprintln!("no non-loopback IPv4 interface on this host: the case is not run");
            return;
        };
        let named = own.to_string();
        let link = UdpDriver::bind_multicast_link(
            GROUP,
            0,
            McastSocketConfig {
                iface: Some(&named),
                ..defaults()
            },
        )
        .await
        .expect("a link that named its interface is opened");
        let send = link.send_socket.as_ref().expect("a link has a send half");
        let egress = socket2::SockRef::from(&**send)
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF");
        assert_eq!(egress, own);
    }

    /// The same for the other half of a LINK: its send socket (upstream's
    /// `ucast_sock`) is the one every datagram leaves from, so it is the egress
    /// that matters. A plain scouting-style sender is not a link and keeps the
    /// kernel's choice.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn an_unpinned_links_send_socket_leaves_by_the_chosen_interface() {
        // The group is joined with no interface named, which takes a multicast route the host
        // need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(an_unpinned_links_send_socket_leaves_by_the_chosen_interface),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let link = UdpDriver::bind_multicast_link(GROUP, 0, defaults())
            .await
            .expect("bind the link");
        let send = link.send_socket.as_ref().expect("a link has a send half");
        let egress = socket2::SockRef::from(&**send)
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF");
        let expected = crate::link_interfaces::unicast_addresses_of_multicast_interfaces()
            .and_then(|ips| {
                ips.into_iter().find_map(|ip| match ip {
                    std::net::IpAddr::V4(a) if !a.is_loopback() => Some(a),
                    _ => None,
                })
            })
            .unwrap_or(std::net::Ipv4Addr::UNSPECIFIED);
        assert_eq!(egress, expected);

        let scout_like = UdpDriver::bind_multicast_tx(GROUP, 0, defaults())
            .await
            .expect("bind a plain sender");
        let plain = socket2::SockRef::from(&**scout_like.socket.as_ref().expect("bound"))
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF");
        assert_eq!(
            plain,
            std::net::Ipv4Addr::UNSPECIFIED,
            "a sender that is not a link is left to the kernel"
        );
    }

    #[tokio::test]
    async fn a_multicast_socket_leaves_the_local_subnet_only_when_asked() {
        // The group is joined with no interface named, which takes a multicast route the host
        // need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_multicast_socket_leaves_the_local_subnet_only_when_asked),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        // THE MEASUREMENT THIS ROUND STARTED FROM. A multicast datagram's reach
        // is its TTL, and the OS default is 1 — one subnet. zenoh exposes the
        // knob as the locator config key `ttl`
        // (`zenoh-link-udp/src/multicast.rs:355-374`, `set_multicast_ttl_v4` on
        // the sending socket); wz called `set_multicast_ttl_v4` NOWHERE, so no
        // wz deployment could reach past its own subnet by any route.
        let d = UdpDriver::bind_multicast(GROUP, 0, defaults())
            .await
            .expect("bind the group");
        let sock = d.socket.as_ref().expect("bound");
        assert_eq!(
            sock.multicast_ttl_v4().expect("read ttl"),
            1,
            "the default is the single-subnet one, which is why the knob has to exist"
        );

        let d = UdpDriver::bind_multicast(
            GROUP,
            0,
            McastSocketConfig {
                ttl: Some(8),
                ..defaults()
            },
        )
        .await
        .expect("bind the group with a ttl");
        let sock = d.socket.as_ref().expect("bound");
        assert_eq!(
            sock.multicast_ttl_v4().expect("read ttl"),
            8,
            "a requested ttl must reach the socket, or the config key is decoration"
        );
    }

    /// A scouting socket goes on past an IPv4 membership the kernel refuses, as
    /// upstream's does, and a multicast link does not.
    ///
    /// The refusal is made by asking for more memberships than one socket may hold: Linux
    /// refuses the ones past `net.ipv4.igmp_max_memberships` (20 by default) with `ENOBUFS`.
    /// It is a refusal of the same call a host with no default route meets with `ENODEV`
    /// when the join is made on `INADDR_ANY`, which is what the namespace leg
    /// (`pico_zscout_legs_hold_in_a_namespace_with_no_default_route_against_a_zenohd`) holds end to end.
    /// Before the skip a scout and a responder on such a host failed their whole bind, and
    /// the real pico and zenoh found routers where wz found none.
    ///
    /// Linux only, because the limit is: macOS grows a socket's membership table to 4095,
    /// so the premise would not be made there. The count is read from the host's own
    /// sysctl, so a tuned host is crowded past its limit too.
    #[tokio::test]
    #[cfg(all(
        target_os = "linux",
        any(feature = "scouting-active", feature = "scouting-responder")
    ))]
    async fn a_scouting_socket_goes_on_past_a_membership_the_kernel_refuses() {
        let limit: usize = std::fs::read_to_string("/proc/sys/net/ipv4/igmp_max_memberships")
            .expect("the host's IPv4 membership limit")
            .trim()
            .parse()
            .expect("the limit is a number");
        // The group itself and one more than the limit: past it by two.
        let first = u32::from(std::net::Ipv4Addr::new(239, 1, 0, 1));
        let extra: Vec<std::net::IpAddr> = (0..=limit)
            .map(|n| std::net::IpAddr::V4(std::net::Ipv4Addr::from(first + n as u32)))
            .collect();
        let crowded = || McastSocketConfig {
            extra_joins: &extra,
            ..defaults()
        };
        assert!(
            UdpDriver::bind_multicast(GROUP, 0, crowded())
                .await
                .is_err(),
            "the premise: the kernel refuses a membership past its limit, and a multicast \
             LINK keeps that refusal"
        );
        UdpDriver::bind_scouting_group(GROUP, 0, crowded())
            .await
            .expect("a scouting socket binds and joins what it can, as upstream's does");
    }

    #[tokio::test]
    async fn the_send_only_half_carries_the_hop_limit_too() {
        // zenoh sets the TTL on its `ucast_sock` — the SENDING socket
        // (`multicast.rs:363`). wz splits the roles the same way for the router
        // egress, so a hop limit that only reached the bidirectional
        // constructor would leave the one path that exists to send unbounded by
        // it.
        let d = UdpDriver::bind_multicast_tx(
            GROUP,
            7446,
            McastSocketConfig {
                ttl: Some(5),
                ..defaults()
            },
        )
        .await
        .expect("bind a sender");
        let sock = d.socket.as_ref().expect("bound");
        assert_eq!(sock.multicast_ttl_v4().expect("read ttl"), 5);
    }

    /// R2791 — the two keys a multicast link reads from `zenoh-link-commons`
    /// rather than from the udp crate's own `pub mod config`: `bind` on the
    /// sending socket, `dscp` on whichever socket sends
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `let bind_socket = config.get(BIND_SOCKET);`).
    ///
    /// Both properties are read back FROM THE KERNEL, and both are asserted in
    /// two arms: the value the socket carries when nothing asks, and the value
    /// it carries when something does. The unasked arm is what stops a key
    /// wired to a constant from passing; the asked arm is what reds when the
    /// wiring is removed. Reading the socket rather than the config is what
    /// makes this a witness at all -- the config round-trips whether or not it
    /// ever reaches a setsockopt, which is the state this round found.
    /// R2859 — a sender pinned by `#iface=` binds that interface's address, as
    /// upstream's fill does, so the link's `src` names the interface rather than
    /// the wildcard. Read back from the kernel. `lo` is the one interface every
    /// Linux runner has, and its address is fixed. Needs `locator-iface`: without
    /// it the key is ignored, and the sender takes the default fill instead.
    #[tokio::test]
    #[cfg(all(target_os = "linux", feature = "locator-iface"))]
    async fn an_iface_pinned_sender_binds_the_interfaces_address() {
        let d = UdpDriver::bind_multicast_tx(
            GROUP,
            7446,
            McastSocketConfig {
                iface: Some("lo"),
                ..defaults()
            },
        )
        .await
        .expect("bind a sender on lo");
        let local = d.source_addr().expect("addr");
        assert_eq!(
            local.ip(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        );
        assert_ne!(
            local.port(),
            0,
            "the port is still the kernel's ephemeral one"
        );
    }

    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn the_commons_socket_keys_reach_the_multicast_sockets() {
        // The group is joined with no interface named, which takes a multicast route the host
        // need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(the_commons_socket_keys_reach_the_multicast_sockets),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let d = UdpDriver::bind_multicast_tx(GROUP, 7446, defaults())
            .await
            .expect("bind a sender");
        let unasked = d
            .socket
            .as_ref()
            .expect("bound")
            .local_addr()
            .expect("addr");
        // R2859 — the unasked value is upstream's FILL, no longer the bare
        // wildcard: the first non-loopback v4 address of an interface that can
        // carry multicast, and the wildcard only on a host that has none. Either
        // way it is never the loopback address the asked arm below binds, so a
        // pinned `127.0.0.1` still cannot pass for it.
        let expected = crate::link_interfaces::unicast_addresses_of_multicast_interfaces()
            .and_then(|ips| ips.into_iter().find(|ip| ip.is_ipv4() && !ip.is_loopback()))
            .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
        assert_eq!(
            unasked.ip(),
            expected,
            "the fallback is upstream's interface fill, else the family wildcard"
        );
        assert!(!unasked.ip().is_loopback());

        let d = UdpDriver::bind_multicast_tx(
            GROUP,
            7446,
            McastSocketConfig {
                bind: Some(SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0))),
                ..defaults()
            },
        )
        .await
        .expect("bind a sender on a named local address");
        let asked = d
            .socket
            .as_ref()
            .expect("bound")
            .local_addr()
            .expect("addr");
        assert_eq!(
            asked.ip(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            "a requested bind must reach the socket, or the config key is decoration"
        );

        // Both constructors, because both SEND: the send-only half is the
        // router egress and the bidirectional half is the one the hop limit is
        // set on for the same reason. A witness over one of them would leave
        // the other free to drop the mark.
        for marked in [false, true] {
            let cfg = McastSocketConfig {
                dscp: marked.then_some(0x28),
                ..defaults()
            };
            let want = if marked { 0x28 } else { 0 };
            let tx = UdpDriver::bind_multicast_tx(GROUP, 7446, cfg)
                .await
                .expect("bind a sender");
            let tos = tx
                .socket
                .as_ref()
                .expect("bound")
                .tos_v4()
                .expect("read tos");
            assert_eq!(tos, want, "send-only half, marked={marked}");
            let both = UdpDriver::bind_multicast(GROUP, 0, cfg)
                .await
                .expect("bind the group");
            let tos = both
                .socket
                .as_ref()
                .expect("bound")
                .tos_v4()
                .expect("read tos");
            assert_eq!(tos, want, "bidirectional half, marked={marked}");
        }
    }

    /// R2791 — a `#bind=` of the other family is REFUSED, in upstream's own
    /// words
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `Protocols must match: Cannot bind to IPv6 {local} and join IPv4 {dest}`).
    ///
    /// The assertion is on the REASON, not on the refusal, and R2791 MEASURED
    /// why that is load-bearing rather than assuming it: with the family check
    /// deleted this constructor STILL fails, because the kernel refuses the
    /// mismatched bind itself with `Address family not supported by protocol
    /// (os error 97)`. A test reading only "it errored" would therefore have
    /// stayed GREEN over a deleted check. What the check buys is not the
    /// refusal but WHICH refusal: upstream's sentence names both addresses, so
    /// an operator is told which of the two to change, and it is raised before
    /// a socket is created rather than partway through building one.
    #[tokio::test]
    async fn a_bind_of_the_other_family_is_refused_by_name() {
        // `match` rather than `expect_err`: `UdpDriver` carries no `Debug`, and
        // deriving one on a production type to shorten a test is the tail
        // wagging the dog. The neighbouring refusal tests read the same way.
        let e = match UdpDriver::bind_multicast_tx(
            GROUP,
            7446,
            McastSocketConfig {
                bind: Some(SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 0))),
                ..defaults()
            },
        )
        .await
        {
            Ok(_) => panic!("an IPv6 bind cannot join an IPv4 group"),
            Err(e) => e,
        };
        assert!(
            e.to_string().contains("Protocols must match"),
            "refused for the family, not for something else: {e}"
        );
    }

    /// R2584 — an IPv6 group, for which no constructor existed: its sending
    /// socket is IPv6, it writes to the group, and `#ttl=` reaches it as the v6
    /// hop limit.
    ///
    /// Upstream only warns here and leaves the hop limit at 1, because std had
    /// no setter (see the plan in `wz_host_net::multicast`). The default-1 arm is what keeps this from
    /// passing when the setter is dropped: it is the value the socket has if
    /// nothing sets it.
    ///
    /// Needs only an IPv6 stack, not a v6-capable NIC. A sender joins no group,
    /// so no interface has to accept a membership.
    #[tokio::test]
    async fn an_ipv6_group_sends_from_an_ipv6_socket_with_the_requested_hop_limit() {
        const GROUP_V6: std::net::Ipv6Addr =
            std::net::Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e10);

        let d = UdpDriver::bind_multicast_tx(GROUP_V6, 7470, defaults())
            .await
            .expect("bind an IPv6 multicast sender");
        let sock = d.socket.as_ref().expect("bound");
        assert!(
            sock.local_addr().expect("local addr").is_ipv6(),
            "a v6 group must be sent from a v6 socket"
        );
        assert_eq!(d.peer, Some(SocketAddr::from((GROUP_V6, 7470))));
        assert_eq!(
            socket2::SockRef::from(sock)
                .multicast_hops_v6()
                .expect("read hops"),
            1,
            "the default is one link, so an honoured #ttl= has to be distinguishable from it"
        );

        let d = UdpDriver::bind_multicast_tx(
            GROUP_V6,
            7470,
            McastSocketConfig {
                ttl: Some(8),
                ..defaults()
            },
        )
        .await
        .expect("bind an IPv6 multicast sender with a hop limit");
        let sock = d.socket.as_ref().expect("bound");
        assert_eq!(
            socket2::SockRef::from(sock)
                .multicast_hops_v6()
                .expect("read hops"),
            8,
            "a requested hop limit must reach the v6 socket, or #ttl= is decoration for v6"
        );
    }

    /// R2584 — a v6 `#iface=` reaches the socket in BOTH places it has to: the
    /// membership is installed on that interface, and egress leaves by it.
    ///
    /// Delivery cannot show this on a host with one v6 multicast NIC, which is
    /// measured, not assumed: `an_ipv6_group_datagram_arrives_through_its_membership_and_only_through_it`
    /// stayed green with the pin DROPPED, because the kernel's own default sent
    /// and joined on the same interface the pin named. So this reads the kernel's
    /// own records instead. `/proc/net/igmp6` lists every v6 membership with the
    /// interface holding it, and `IPV6_MULTICAST_IF` reads back as an index.
    ///
    /// It pins to `lo` because `lo` is the one interface guaranteed NOT to be
    /// the kernel's default for `ff02::/16` (it has no `IFF_MULTICAST`, so no
    /// multicast route prefers it). A pin that did not take effect therefore shows
    /// up as a membership on some other interface and an egress index of 0.
    #[cfg(all(feature = "locator-iface", target_os = "linux"))]
    #[tokio::test]
    async fn a_v6_iface_pin_reaches_the_membership_and_the_egress() {
        const GROUP_V6: std::net::Ipv6Addr =
            std::net::Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e13);

        let lo_index: u32 = std::fs::read_to_string("/sys/class/net/lo/ifindex")
            .expect("sysfs names the loopback's index")
            .trim()
            .parse()
            .expect("a decimal index");
        let d = UdpDriver::bind_multicast(
            GROUP_V6,
            0,
            McastSocketConfig {
                iface: Some("lo"),
                ..defaults()
            },
        )
        .await
        .expect("join an IPv6 group pinned to lo");
        let sock = d.socket.as_ref().expect("bound");

        assert_eq!(
            socket2::SockRef::from(sock)
                .multicast_if_v6()
                .expect("read the egress index"),
            lo_index,
            "egress must leave by the pinned interface's index"
        );

        // The group as the kernel prints it: 32 lowercase hex digits, no colons.
        let needle: String = GROUP_V6
            .octets()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let table = std::fs::read_to_string("/proc/net/igmp6").expect("read /proc/net/igmp6");
        let holders: Vec<(u32, String)> = table
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let index = fields.next()?.parse().ok()?;
                let device = fields.next()?.to_string();
                (fields.next()? == needle).then_some((index, device))
            })
            .collect();
        assert_eq!(
            holders,
            vec![(lo_index, "lo".to_string())],
            "the membership for [{GROUP_V6}] must be held by the pinned interface and by \
             no other"
        );
    }

    /// R2584 — a `#join=` group of the other family is refused before any
    /// socket exists, in both directions. Upstream parses each `join` as the
    /// group's own address type, so a v4 join on a v6 locator is an error there too.
    #[tokio::test]
    async fn an_extra_join_of_the_other_family_is_refused_before_any_membership() {
        const GROUP_V6: std::net::Ipv6Addr =
            std::net::Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e11);
        let v4_join = [std::net::IpAddr::V4(std::net::Ipv4Addr::new(
            239, 255, 91, 33,
        ))];
        let v6_join = [std::net::IpAddr::V6(std::net::Ipv6Addr::new(
            0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e12,
        ))];

        for (group, joins, family) in [
            (std::net::IpAddr::V6(GROUP_V6), &v4_join, "IPv6"),
            (std::net::IpAddr::V4(GROUP), &v6_join, "IPv4"),
        ] {
            let e = match UdpDriver::bind_multicast(
                group,
                0,
                McastSocketConfig {
                    extra_joins: joins,
                    ..defaults()
                },
            )
            .await
            {
                Ok(_) => panic!("a {family} locator accepted #join={joins:?}"),
                Err(e) => e,
            };
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{e}");
            assert!(
                e.to_string()
                    .contains(&format!("not an {family} multicast group")),
                "the refusal names the locator's family: {e}"
            );
        }
    }

    #[tokio::test]
    async fn a_refused_extra_join_installs_no_membership_at_all() {
        // The refusal is BEFORE the first join, so a refused second group does
        // not leave the first installed and the caller believing it has both.
        let joins = [
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(239, 255, 91, 33)),
            std::net::IpAddr::V6(std::net::Ipv6Addr::new(
                0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e14,
            )),
        ];
        // `expect_err` would need `UdpDriver: Debug`, which it is not.
        let e = match UdpDriver::bind_multicast(
            GROUP,
            0,
            McastSocketConfig {
                extra_joins: &joins,
                ..defaults()
            },
        )
        .await
        {
            Ok(_) => panic!("a #join= of the other family was accepted"),
            Err(e) => e,
        };
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
        assert!(
            e.to_string().contains("ff02::7a7a:4e14"),
            "the message names the value: {e}"
        );
    }
}
