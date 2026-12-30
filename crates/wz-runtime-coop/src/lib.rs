// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]
// Total functions in release code (docs/c-abi-architecture.md, P6): no panic is reachable from
// input. A module not yet converted is allowed by name with its row of the totality debt register
// (section 7 of that document), which scripts/lib/totality_debt_gate.py holds to these attributes.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]

//! wz-runtime-coop: the cooperative runtime of the MCU profile and of the C ABI's cooperative
//! engine, the sibling of `wz-runtime-tokio` for the runtime-services contract. Generic code over
//! `R: wz_runtime_core::Runtime, T: wz_runtime_core::TimeSource` composes against it as it does
//! against the AP runtime. The crate is `#![no_std]` in every form.
//!
//! ## What each feature compiles
//!
//! The parts a feature compiles are named here as code and not linked, since a link to an item
//! the documented build leaves out does not resolve; each module's own documentation says what it
//! does.
//!
//! - Always: the critical sections ([`cs`]), the lock aliases over them ([`sync`]) and the seam a
//!   multicast group session asks of its network stack ([`group_transport`]). This is the whole
//!   crate a build that names none of the features below has.
//! - `runtime`: the runtime itself, present over one of two forms of its tables. `alloc` is the
//!   heap form, `session-slot` the static one an image declares; `runtime` with neither is
//!   refused by a `compile_error!`. It compiles the task pool (`executor`), the handle of a
//!   spawned task (`join_handle`), the `!Send` view of the pool (`local`), the clock seam and
//!   the time source over it (`time`), the deadline-keyed timer queue (`timer`) and the
//!   `Runtime` implementation (`runtime_impl`), re-exported here as `CoopRuntime`,
//!   `CoopJoinHandle`, `CoopLocalSet`, `CoopTime` and `ClockSource`. A pass of the runtime
//!   (`CoopRuntime::run_until_idle`) wakes the timers whose deadline passed before it polls the
//!   ready tasks, so it is idle when no task is ready and no deadline passed, and a deploy loop
//!   may sleep until the next interrupt between passes. On a target without the atomic operations
//!   a shared count needs (Cortex-M0+), the runtime's atomics are emulated over the critical
//!   sections (`atomic`, `portable-atomic`).
//! - `session-unicast` (with `runtime`): the session tier over this runtime: the
//!   `SessionRuntime` binding (`session_runtime`), the unicast drive loop (`session_drive`), the
//!   datagram and stream links written once for every stack with BSD-style sockets (`udp_link`,
//!   `stream_link`, `ip_stack`, `link_storage`) and the reader of an endpoint's text
//!   (`locator_text`). The faces, the transport and the dial of the heap profile's engine
//!   (`faces`, `transport`, `dial`) need `alloc` and leave `session-slot` out.
//! - `reassembly`: the reassembly of fragmented messages (`reassembly_rx`, over the pool the SCE
//!   document states, `reassembly_pool_mcu`), which takes its clock from the caller and so needs
//!   no runtime.
//! - `scouting-static` and `switchboard`: the session core's static scouting and switchboard
//!   ingress, re-exported so an image reaches them through its runtime crate.

#[cfg(test)]
use wz_test_panics as _;

// Fixed-memory step S9c -- under `session-slot` the crate does not link `alloc` at
// all, so a use that creeps back into the slot profile is a compile error and not a
// silent allocation (the rule `wz-link-lwip` keeps under `static-link-storage`). The
// tests keep it: their clocks, links and sinks are host code.
#[cfg(any(
    all(feature = "alloc", not(feature = "session-slot")),
    all(test, feature = "alloc")
))]
extern crate alloc;

// The runtime is present over the heap forms (`alloc`) or over the static forms
// (`session-slot`); with neither there is no executor to be present.
#[cfg(all(
    feature = "runtime",
    not(feature = "alloc"),
    not(feature = "session-slot")
))]
compile_error!(
    "wz-runtime-coop: `runtime` (and `session-unicast`, which implies it) needs a form of the \
     task pool: `alloc` for the heap form, `session-slot` for the static one"
);

pub mod cs;
pub mod sync;
// The lockset check of a debug build on `std`'s thread-locals over the values a runtime lends with
// no lock of their own. Documented in its own `//!`.
#[cfg(all(debug_assertions, feature = "std"))]
mod lockset;

// R311bb — Arc + AtomicBool/U64 polyfill via portable-atomic{,-util}
// for thumbv6m (Cortex-M0+). Crate-private: call sites import via
// `crate::atomic::Arc` etc. so the polyfill swap stays a single-cfg
// rewrite rather than per-file conditional imports.
// Under `model` the module is the model checker's atomics, by one declaration of one name.
#[cfg(feature = "runtime")]
#[cfg_attr(feature = "model", path = "atomic_model.rs")]
pub(crate) mod atomic;

// One task pool and one timer queue for every profile: tables of cells and of entries, in a
// `static` the image declares (`session-slot`), reserved when the runtime is made, or grown on
// demand (the heap profile). The handles, the local set and the wakers are references to the task
// cells (see the `executor` module doc).
#[cfg(feature = "runtime")]
pub mod executor;
// The count the heap forms share the runtime's state and its task table by, wherever the memory
// holding them came from (the heap, or a span of a session's arena).
#[cfg(feature = "runtime")]
pub mod join_handle;
// The layouts a `const fn` reckons, on the workspace's oldest compiler.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
mod const_layout;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use wz_heap::kept;
// The closed sessions of a program of one thread, read out by its other sessions.
#[cfg(all(
    feature = "alloc",
    feature = "session-unicast",
    not(feature = "session-slot")
))]
pub mod reading_out;
// The `!Send` view of the task pool: the same table, through a set that is itself `!Send` —
// see the module doc.
#[cfg(feature = "runtime")]
pub mod local;
#[cfg(feature = "runtime")]
pub mod runtime_impl;
#[cfg(all(test, feature = "session-slot"))]
mod static_tests;
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod table_tests;
#[cfg(feature = "runtime")]
pub mod time;
#[cfg(feature = "runtime")]
pub mod timer;
#[cfg(feature = "runtime")]
mod yield_now;

#[cfg(feature = "runtime")]
pub use join_handle::CoopJoinHandle;
#[cfg(feature = "runtime")]
pub use local::{CoopLocalJoinHandle, CoopLocalSet};
#[cfg(feature = "runtime")]
pub use runtime_impl::CoopRuntime;
#[cfg(feature = "session-slot")]
pub use runtime_impl::RuntimeCell;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use runtime_impl::{RuntimePlace, RuntimeRows};
#[cfg(feature = "runtime")]
pub use time::{ClockSource, CoopTime};
#[cfg(feature = "runtime")]
pub use yield_now::{yield_now, YieldNow};

// Stage 4a — session-tier `SessionRuntime` binding (the per-profile
// `BoxedLinkDriver` link-sink storage) for the MCU profile. Gated on
// `session-unicast` (which pulls wz-session-core + implies `alloc`, so
// `CoopRuntime` / `CoopTime` are present). The MCU mirror of the AP-side
// `impl SessionRuntime for TokioRuntime` in `wz_runtime_tokio`; lands the
// type-check that `SessionLinkActions<CoopRuntime<C>, CoopTime<C>>`
// composes before the sync drive-loop consumer (`session_drive`) wires it
// to live lwIP sockets.
#[cfg(feature = "session-unicast")]
pub mod session_runtime;

// R2915 — the cooperative unicast session drive loop, generic over the
// network stack through `session_drive::SessionDatagramLink`. It moved here
// from `wz-session-lwip`, where it was typed on lwIP, so that a profile whose
// network stack is not lwIP (Zephyr's own sockets) drives the same loop.
#[cfg(feature = "session-unicast")]
pub mod session_drive;
// When a reader looks for input rather than leave it to its next wait. Documented in its own `//!`.
#[cfg(feature = "session-unicast")]
pub mod look_gate;

// The user-password authentication a session's links run in their handshake, built for each link
// by its side. Documented in its own `//!`. The heap profile's, as the transport that holds it is:
// under `session-slot` the crate links no `alloc`.
#[cfg(all(
    any(feature = "auth-usrpwd", feature = "auth-pubkey"),
    not(feature = "session-slot")
))]
pub mod auth;

// The links a session may hold to one peer, and the multilink extension each link's handshake
// runs when that is more than one. Documented in its own `//!`. The heap profile's, as `auth`.
#[cfg(all(feature = "transport-multilink", not(feature = "session-slot")))]
pub mod peer_links;

// An endpoint's text read into the locator a link opens towards, for every engine over this
// runtime that dials or listens. Documented in its own `//!`.
#[cfg(feature = "session-unicast")]
pub mod locator_text;

// The session's link over a serial line: the line a platform opens ([`serial_link::SerialOpen`],
// [`serial_link::SerialDevice`]) under the session core's serial framing.
#[cfg(feature = "serial")]
pub mod serial_link;

// The session's link over a WebSocket: the stream link under RFC 6455's framing
// ([`ws_link::WsFraming`]).
#[cfg(feature = "ws")]
pub mod ws_link;

// The session's link over a pair of named FIFOs on this host: the FIFOs a platform opens
// ([`unixpipe_link::FifoOpen`], [`unixpipe_link::Fifo`]) under the stream link's framing, and
// the stack that opens it beside another's ([`unixpipe_link::UnixpipeLinks`]).
#[cfg(all(feature = "unixpipe", not(feature = "session-slot")))]
pub mod unixpipe_link;

// The session's links over a connected socket of a family other than IP's, under the stream
// link's framing, and the stack that opens a family's beside another's
// ([`sock_stream_link::SockStreamLinks`]).
#[cfg(all(
    any(feature = "unixsock-stream", feature = "vsock"),
    not(feature = "session-slot")
))]
pub mod sock_stream_link;

// The session's link over a Unix-domain stream socket on this host: the sockets a platform
// connects and listens on ([`unixsock_link::UnixsockOpen`]), as a family of the links above
// ([`unixsock_link::UnixsockLinks`]).
#[cfg(all(feature = "unixsock-stream", not(feature = "session-slot")))]
pub mod unixsock_link;

// The session's link over a vsock socket: the sockets a platform connects and listens on
// ([`vsock_link::VsockOpen`]), as a family of the links above ([`vsock_link::VsockLinks`]).
#[cfg(all(feature = "vsock", not(feature = "session-slot")))]
pub mod vsock_link;

// The session's link over a QUIC connection: the connections a host makes
// ([`quic_link::QuicOpen`]) under the stream link's framing, each frame written where its priority
// goes, and the stack that opens it beside another's ([`quic_link::QuicLinks`]).
#[cfg(all(feature = "quic", not(feature = "session-slot")))]
pub mod quic_link;

// The sessions a host makes under a DTLS link (`dtls_open::DtlsOpen`), the one seam both forms
// open their `dtls/` links through.
#[cfg(feature = "dtls")]
pub mod dtls_open;

// The session's link over a DTLS session on the heap form: the datagram link, one record a
// datagram, and the stack that opens it beside another's (`dtls_link::DtlsLinks`).
#[cfg(all(
    feature = "dtls",
    feature = "udp-listen",
    not(feature = "session-slot")
))]
pub mod dtls_link;

// The same link on the slot form: a stack of the session host whose `dtls/` dials hold their
// sealed socket in the session's slot (`dtls_slot::DtlsStack`).
#[cfg(all(feature = "dtls", feature = "session-slot"))]
pub mod dtls_slot;

// The multicast groups over raw Ethernet on this engine: the device a platform opens on an
// interface ([`raweth_group::RawEthOpen`], [`raweth_group::RawEthDevice`]) under the session
// core's raweth link, and the joiner that opens it beside another's
// ([`raweth_group::RawethJoiner`]).
#[cfg(all(feature = "raweth", not(feature = "session-slot")))]
pub mod raweth_group;

/// The items given, compiled exactly where this crate declares the heap profile's link seams
/// (`alloc` without `session-slot`: `session_drive::LinkWaits`, and the `Waits` type and the
/// `input_wait` and `room_wait` methods of the socket traits), and nothing elsewhere.
///
/// A platform crate that implements those seams wraps its implementation in this, and not in a
/// `cfg` of its own features: features unify across the graph, so a platform crate built without
/// `session-slot` can meet this crate built with it, and an item gated on the platform's features
/// would then name a trait or a trait method this build does not have. The macro is defined by
/// this crate's own `cfg`, so the implementation is compiled exactly when the declaration is.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[macro_export]
macro_rules! with_heap_link_seams {
    // Tokens and not `item` fragments, so the items read again in the position the macro is
    // called in: an associated function of a trait implementation as well as a module item.
    ($($tokens:tt)*) => { $($tokens)* };
}

/// See the heap-profile form of this macro: no item, on a build with no heap profile's link seams.
#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
#[macro_export]
macro_rules! with_heap_link_seams {
    ($($tokens:tt)*) => {};
}

/// The items given, compiled exactly where `with_heap_link_seams!` compiles none: the other form
/// of an item a platform crate keeps in both, such as the type a socket holds for the heap
/// profile's waits and its form that holds nothing, for the same reason that macro is this crate's.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[macro_export]
macro_rules! without_heap_link_seams {
    ($($tokens:tt)*) => {};
}

/// See the heap-profile form of this macro: the items given, on a build with no heap profile's link
/// seams.
#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
#[macro_export]
macro_rules! without_heap_link_seams {
    ($($tokens:tt)*) => { $($tokens)* };
}

// Where an endpoint places the socket of its link and how it marks the link's packets, for every
// dial and listener over a platform's sockets. Documented in its own `//!`.
#[cfg(feature = "session-unicast")]
pub mod socket_place;

// The session's link over UDP datagrams, written once for every stack that has BSD-style sockets
// under a cooperative loop: a platform crate supplies the socket (`udp_link::DatagramSocket`),
// the driver and the slot profile's stack over it are here.
#[cfg(feature = "session-unicast")]
pub mod udp_link;

// The one socket a listener of the slot profile is bound to, read by the link of each peer it
// admitted through that peer's lane. Documented in its own `//!`.
#[cfg(feature = "session-slot")]
pub mod udp_lanes;

// The buffers a link takes when it opens, and the copying send and receive of every link of this
// crate: one for both links, the datagram link above and the stream link below.
#[cfg(feature = "session-unicast")]
pub mod link_storage;

// A platform's socket held by value beside the table of its type's calls: the one form of a socket
// a link is written over.
#[cfg(feature = "session-unicast")]
pub mod erased_socket;

// Which refused datagram send loses that datagram alone: the one table every stack's datagram
// socket reads its refusals against.
#[cfg(feature = "session-unicast")]
pub mod datagram_loss;

// The cells a session's links' drivers live in, each named by counted handles as an `Rc` would
// name it, lent from the session's arena: a link taken after the open takes no memory of the heap.
#[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
pub mod link_cells;

// The session's link over a byte stream (TCP), written once for every stack with BSD-style
// sockets under a cooperative loop, as the datagram link is: a platform supplies the socket
// (`stream_link::StreamSocket`), and the batch framing and the driver are here.
#[cfg(feature = "session-unicast")]
pub mod stream_link;

// The right to read a socket, which every read of one that is shared takes.
#[cfg(feature = "session-unicast")]
pub mod read_right;

// A secure channel as a stream over that link's stream, whatever library seals its records: the
// library supplies one session that moves its records through the stream below
// (`tls_stream::SealedChannel`), and the stream, the dial and the listener are here.
#[cfg(feature = "session-unicast")]
pub mod tls_stream;

// The session's link over one platform socket, whatever its protocol: a datagram socket's flow or
// a stream's, the one type a session names for a unicast link.
#[cfg(feature = "session-unicast")]
pub mod link_body;

// The two links above as one network stack: a dial names its protocol, and the stack opens that
// link, into the session slots on the slot profile (`IpStack`) and as the session shell's links on
// the heap profile (`IpLinks`).
#[cfg(feature = "session-unicast")]
pub mod ip_stack;

// The heap profile's links of that stack as one closed type, read as it or behind a table as the
// build closes the set of links or leaves it open. Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub mod ip_link;

// The faces of a session as its driver holds them: each face's link and where it stands, the dials
// under way, the ports listened on, and the wait a read makes on all of them. Documented in its own
// `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot"),
    target_has_atomic = "ptr"
))]
pub mod faces;
// The rows of a session's faces in the blocks of its face table's span, each made at its first use
// and kept where it lies. Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot"),
    target_has_atomic = "ptr"
))]
pub mod once_rows;
// The pump's rows of a session's faces, one for each place of the face table. Documented in its
// own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot"),
    target_has_atomic = "ptr"
))]
pub mod pump_rows;
// The refusals of the transport of a session over those faces. Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot"),
    target_has_atomic = "ptr"
))]
pub mod transport;
// The one dial of an endpoint: its text read, a host name resolved, and the walk over the host's
// addresses. Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot"),
    target_has_atomic = "ptr"
))]
pub mod dial;

// The links above over a transport the program supplies: its streams, datagram links and groups
// as this engine's seams, and the session shell's links over them, so a session opens no socket
// of the system's. Documented in its own `//!`.
#[cfg(all(feature = "app-link", feature = "alloc", not(feature = "session-slot")))]
pub mod app_link;

// Two stacks as one, for a library that opens a session over either of them: the engine over
// them is one type and is built once. Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot"),
    target_has_atomic = "ptr"
))]
pub mod either_links;

// The gate table of a runtime's owned sessions (ruling g2). Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub mod gates;

// A session whose link one owner holds: the drive loop's spawn over a closed set whose links are
// owned by their sink, its actions sending through a gate beside them. Documented in its own `//!`.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub mod owned_session;
// The gates a program reads its held sessions through, in a table the runtime owns. Documented
// in its own `//!`.
#[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
pub mod held_gates;

// The multicast group session's seam to the network stack, the twin of
// `session_drive::SessionDatagramLink`. The trait carries no dependency and no
// allocator, so it is not feature-gated: a stack's crate names it to supply a
// group transport, and `wz-session-mcu`'s group drive loop is generic over it.
pub mod group_transport;

// R311ih — re-export the runtime-agnostic static-scouting synth so the
// MCU profile reaches it through its runtime crate, mirroring how the AP
// profile reaches wz-session-core items through wz-runtime-tokio. The
// synth is no-alloc-capable (bounded seam), so this is NOT alloc-gated —
// a no-alloc static-only MCU deploy gets the synthesis.
#[cfg(feature = "scouting-static")]
pub use wz_session_core::scout_static;

// R2572 — re-export the switchboard ingress so the MCU profile reaches §5.20
// through its runtime crate, the same facade -> runtime -> core route
// `scout_static` above takes. Without this the feature forward alone would
// close only half the atom's residual: `wz --features runtime-coop,switchboard`
// would activate the core gate, but an MCU consumer still could not NAME the
// port without depending on wz-session-core directly.
//
// The port is NOT alloc-gated, mirroring `scout_static`: `EventInjector` is
// unconditional in wz-session-core because the MCU generated static match
// (`out/mcu-noheap-probe/dispatch_switchboard.rs`) takes `&mut dyn
// EventInjector` and that dispatch is what a no-alloc deploy calls.
#[cfg(feature = "switchboard")]
pub use wz_session_core::switchboard::EventInjector;

// ⚠ `SwitchboardRegistry` / `SwitchboardEntry` are deliberately NOT re-exported
// here, and the reason was MEASURED rather than assumed. The first attempt wrote
// `#[cfg(all(feature = "switchboard", feature = "alloc"))]` over them and failed
// to compile: that `alloc` is THIS crate's feature (`wz-runtime-core/alloc` +
// portable-atomic), while the table is gated on wz-session-core's OWN `alloc`
// (`wz-session-core/src/switchboard.rs` @ `pub use alloc_impl::{SwitchboardEntry, SwitchboardRegistry};`),
// which this crate's `alloc` does not forward — two same-named features on
// opposite sides of one crate edge. The repair is NOT to add
// `wz-session-core/alloc` to the forward: that would impose alloc on the
// no-alloc profile this whole leg exists for.
//
// It is that the table does not belong on this edge. §5.20 splits the surface
// by profile — the AP DYNAMIC registry against the MCU GENERATED static match —
// and the MCU side reaches its dispatch through the port above. Re-exporting the
// AP table through the MCU runtime would advertise a surface this profile has no
// consumer for. An alloc-bearing MCU deploy that later wants the dynamic table
// should name it as its own feature forwarding `wz-session-core/alloc`, the way
// `session-unicast` already does, rather than have it ride in on `alloc`.

/// SCE-generated MCU reassembly buffer-pool config. The emit comes from
/// `sources/network/reassembly_pool_mcu.scxml` (an `sce:kind="buffer-pool"`
/// document, the SSOT). R311y22b: COMMITTED at
/// `out/wz-runtime-coop/reassembly_pool_mcu.rs` and `include!`-ed from there
/// (regenerated by the `xtask` codegen SSOT + the Layer B2 regen-diff gate, so
/// no build script generates it); compiled only under the `reassembly`
/// feature via the `#[cfg]` on the wrapping module below.
///
/// R311in carry\[3\] — the MCU sibling of `wz-runtime-tokio`'s
/// `reassembly_pool_ap`. Exposes the spec-anchored pool constants the
/// MCU [`reassembly_rx`] seam consumes: `SLOT_COUNT` / `SLOT_SIZE` (the
/// dispatcher const generics) and `PER_PEER_QUOTA` /
/// `REASSEMBLY_TIMEOUT_MS` (the `ReassemblyConfig` knobs). NOT
/// alloc-gated — the no-alloc MCU reassembly profile consumes these. The
/// xtask strips the file-head `#![...]` inner attributes and the
/// trailing SCE-pool-API `generated_tests` module; the lint allows are
/// restored here as outer attributes on the wrapping module. SCE's §5.E
/// DMA slot-pool API in the emit is unused by the dispatcher (which owns
/// its own inline staging) and is dead code.
#[cfg(feature = "reassembly")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod reassembly_pool_mcu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-runtime-coop",
        "/reassembly_pool_mcu.rs"
    ));
}

// R311in carry[3] — the live MCU reassembly seam: binds the engine-free
// ReassemblyDispatcher to the MCU machine's pool policy (from the
// buffer-pool SSOT above) and re-exports the driving types. No-alloc;
// the MCU main loop owns the dispatcher and feeds it decoded fragments.
#[cfg(feature = "reassembly")]
pub mod reassembly_rx;

// R2572 — the §5.20 MCU reach witness. This does NOT re-test the switchboard
// (wz-session-core owns that); it pins the one thing the atom's residual was
// about: that the ingress port is nameable THROUGH THIS CRATE, so an MCU
// consumer reaching `wz::runtime_coop::EventInjector` needs no direct
// wz-session-core dependency. Deleting the `pub use` above makes this module
// fail to resolve, which is the intended coupling -- the claim IS reachability,
// so a name that cannot be written is exactly the failure to catch.
//
// No `alloc`: the impl below is a bare struct with integer counters, so the
// witness holds on the same no-heap profile deploy/mcu-noheap-probe builds.
#[cfg(all(test, feature = "switchboard"))]
mod switchboard_reach_tests {
    use super::EventInjector;

    #[derive(Default)]
    struct CountingInjector {
        signals: u32,
        values: u32,
    }

    impl EventInjector for CountingInjector {
        fn inject(&mut self, _event_name: &str, _event_data: &str) {
            self.signals += 1;
        }

        fn inject_value(&mut self, _event_name: &str, _payload: &[u8]) -> bool {
            self.values += 1;
            true
        }
    }

    #[test]
    fn the_ingress_port_is_nameable_through_the_mcu_runtime_crate() {
        let mut inj = CountingInjector::default();
        // Drive both arms through the port as the generated dispatch does:
        // signal rows call `inject`, value rows call `inject_value`.
        inj.inject("reset", "");
        assert!(inj.inject_value("temp_reading", &[0x01, 0x02]));
        assert_eq!((inj.signals, inj.values), (1, 1));
    }

    #[test]
    fn the_value_arm_defaults_to_refusing_when_an_injector_does_not_override() {
        // The port's `inject_value` default returns false, which is what keeps
        // a signal-only injector from claiming a value binding it has not got.
        // Pinned here because the MCU generated dispatch relies on the
        // DISTINCTION between the two arms, not merely on the port existing.
        struct SignalOnly;
        impl EventInjector for SignalOnly {
            fn inject(&mut self, _event_name: &str, _event_data: &str) {}
        }
        assert!(!SignalOnly.inject_value("temp_reading", &[0x01]));
    }
}
