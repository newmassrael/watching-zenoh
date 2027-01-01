// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! # wz-capi-pico — §5.27 api-compat-pico
//!
//! A zenoh-pico-compatible C ABI (`z_*` / `zp_*` `#[no_mangle] extern "C"`
//! symbols) over the wz cooperative session engine (`wz-capi-coop`), so a zenoh-pico
//! C program can link the wz cdylib as a binary drop-in. This is the reverse
//! of the `*-sys` crates (which bind TO a C library); this crate EXPORTS one.
//!
//! The binary-drop-in design is sound: pico defines the owned-type operations
//! as EXTERN symbols in `api.c` (not `static inline`), so these `#[no_mangle]`
//! exports replace them at link time, and idiomatic pico code touches the
//! owned structs only through those ops. The ABI is VALIDATED end-to-end
//! wz-to-wz over loopback TCP (`tests/it/files/listener_multipeer.rs`); interop against a separately-compiled
//! zenoh-pico binary is deferred to a cc round-trip test (a follow-up round).
//!
//! ## The session model
//!
//! A pico session is a PEER SET, not a single link: a `connect` session holds
//! one peer (the router it dialed), a `listen` session accepts multiple
//! concurrent inbound peers. wz's unicast `Session` is one peer by
//! construction, so the C handle here is a REGISTRY of per-face wz sessions
//! plus the C-declared subscription SSOT replayed onto each face (the `faces`
//! module). `z_open(listen)` therefore returns as soon as the endpoint is
//! bound, with zero peers and no error, exactly as pico's does. (One named
//! divergence: pico caps a listener at 10 peers and refuses the 11th; wz holds
//! unbounded — see the `faces` module doc.)
//!
//! ## Surface
//!
//! A complete core session + pub/sub slice:
//! - **config**: `z_config_default`, `zp_config_insert` (connect/listen keys
//!   pick the dial vs accept role).
//! - **session**: `z_open` / `z_close`, the 7-function session ownership
//!   family, and the `zp_*_task` shims (wz's drive loop already reads/leases).
//! - **keyexpr**: `z_view_keyexpr_from_str` + the view family +
//!   `z_keyexpr_as_view_string`.
//! - **bytes**: `z_bytes_copy_from_buf` / `_from_str`, `z_bytes_to_slice` /
//!   `_to_string`, slice/string accessors + ownership.
//! - **publisher**: `z_declare_publisher` / `z_publisher_put` /
//!   `z_undeclare_publisher`, plus session-level `z_put`.
//! - **subscriber**: `z_closure_sample`, `z_declare_subscriber` /
//!   `z_undeclare_subscriber`, `z_sample_keyexpr` / `z_sample_payload`.
//!
//! The exported symbols share the pico struct layouts for every type Round 1
//! exercises (see [`abi`]); a program compiled against this crate's own header
//! (`include/wz_capi_pico.h`) is self-consistent. Follow-up rounds add
//! get/queryable, liveliness, scouting, attachments, and the full
//! `Z_FEATURE`-dependent binary size-match audit for publisher/subscriber.
//!
//! The design and grounding are recorded in the round ledger; the async-drive
//! bridge (the crux — wz has no self-driving session) lives in [`session`].
//!
//! ## Where it builds
//!
//! `no_std` with `alloc` outside its tests, on a host (`os-host`) and on an MCU (`os-zephyr`), so
//! that the pico C ABI is one crate on both (`docs/upstream-parity.md` section 5a): a C library has
//! no `std` form (`docs/size/win-budget/std-heap.md`, S1). What the ABI layer asks of an operating
//! system beyond `alloc` (a mutex, a condition variable, the calling thread's identity) is the
//! engine port's `os`, made of the host's own calls; what the platform exports hand to the system
//! is the host layer of this build (`os`), which reads the PEM files of a `tls/` link too.
//!
//! This crate is an rlib, so a Rust program or test links it beside `std`. What a program without
//! `std` needs in its place (the host's heap as the global allocator, a panic that aborts) is
//! defined by the C library's artifact, `wz-capi-pico-lib`, through [`c_library_runtime!`].

#![cfg_attr(not(test), no_std)]
// pico's C type names are snake_case (`z_owned_session_t`,
// `z_closure_sample_callback_t`); reproducing the ABI names verbatim is the
// point, so the camel-case convention does not apply to this crate's surface.
#![allow(non_camel_case_types)]
// Every exported symbol is an `unsafe extern "C"` boundary with the SAME
// safety contract — the zenoh-pico C ABI: pointer arguments must be either
// null or valid, non-aliased pointers to the pico-typed objects the caller
// owns (an owned struct the caller allocated, or a value this library
// produced), matching the semantics of the pico function of the same name.
// Restating that per-function `# Safety` section across ~60 ABI thunks adds
// no information, so the clippy lint is allowed crate-wide; the per-function
// doc records how each maps to its pico counterpart.
#![allow(clippy::missing_safety_doc)]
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

#[cfg(test)]
use wz_test_panics as _;

extern crate alloc;

/// What `std`'s prelude gave every module and `alloc` does not: brought in by the modules that
/// use it, so a build without `std` reads the same source. A build's features decide which of
/// these it names, so one that names none of an item is not an error.
#[allow(unused_imports)]
mod prelude {
    pub(crate) use alloc::borrow::ToOwned;
    pub(crate) use alloc::boxed::Box;
    pub(crate) use alloc::format;
    pub(crate) use alloc::string::{String, ToString};
    pub(crate) use alloc::vec;
    pub(crate) use alloc::vec::Vec;
    // The operations of the session's engine, which a build of one engine reaches as its own
    // type rather than as a trait object.
    pub(crate) use wz_capi_port::SessionApi as _;
    pub(crate) use wz_capi_port::SessionApi as _;
}

/// What the C library's artifact (`wz-capi-pico-lib`) defines in `std`'s place, named by
/// [`c_library_runtime!`]: the host's heap, the report a panic writes and the abort it ends in,
/// which are the runtime crate's, shared with the library of the additional doors
/// (`wz-cdylib-runtime`, docs/capi-pico-additional-library.md).
#[cfg(feature = "os-host")]
#[doc(hidden)]
pub use wz_cdylib_runtime as c_runtime;

/// The items a program without `std` needs from its last Rust crate: the global allocator over the
/// host's heap, a panic handler that aborts the process (a debug build writes the panic's report
/// first), and on a
/// POSIX host the personality routine the prebuilt `core` names: the runtime crate's macro of
/// this name, under the path the library's last crate (`wz-capi-pico-lib`, a pinning repository's
/// own) names it by, so that crate depends on this one alone. Expanded once, in a build that does
/// not unwind, never in this rlib, so a Rust program or test that links this crate keeps `std`'s
/// own.
#[cfg(all(feature = "os-host", not(feature = "host-std")))]
#[macro_export]
macro_rules! c_library_runtime {
    () => {
        $crate::c_runtime::c_library_runtime!(at_unload = $crate::unload::let_go_at_unload);
    };
}

/// The items a program without `std` needs from its last Rust crate: none in a build without
/// `os-host`, where the tokio engine's library links `std`, which defines every one of them (a
/// second panic handler or C runtime beside its own is refused at the link), and a Zephyr image's
/// C seams and board define them; nor in a host build with `std` (`host-std`), whose allocator,
/// panic handler and C runtime are `std`'s.
#[cfg(any(not(feature = "os-host"), feature = "host-std"))]
#[macro_export]
macro_rules! c_library_runtime {
    () => {};
}

// A host library with `std` links it whatever else it links, so its runtime is there for the
// macro above to leave out.
#[cfg(feature = "host-std")]
extern crate std;

// A session runs on an engine (`docs/capi-pico-on-coop-engine.md`, decision D4), so a build
// that names neither has no `z_open` to give; it is refused here, by name, rather than by the
// unresolved crates of the engine the open would have reached.
#[cfg(not(any(feature = "os-host", feature = "os-zephyr", feature = "os-lwip")))]
compile_error!(
    "wz-capi-pico: a build needs a system to run its sessions on: `os-host` for a POSIX or a \
     Windows host, `os-zephyr` for a Zephyr image, `os-lwip` for a FreeRTOS image over lwIP"
);

// The library's log is handed to the program through the one logger of the process, which the
// session core installs by comparing and swapping a pointer; a target without that has none.
#[cfg(all(feature = "log-sink", not(target_has_atomic = "ptr")))]
compile_error!(
    "wz-capi-pico: `log-sink` installs the process's one logger, which needs a target that \
     compares and swaps a pointer"
);

// The cooperative engine's `reth/` groups run over the host's raw packet sockets
// (`wz-runtime-posix`'s `raweth`), which it opens on Linux, where pico has the transport; another
// host, and a Zephyr image, which has no raw packet socket, are refused by name rather than by the
// missing opener of `src/coop_host.rs`.
#[cfg(all(
    feature = "raweth-transport",
    any(
        all(feature = "os-host", not(target_os = "linux")),
        all(feature = "os-zephyr", not(feature = "os-host"))
    )
))]
compile_error!(
    "wz-capi-pico: `raweth-transport` on the cooperative engine opens the host's raw packet \
     sockets, which `wz-runtime-posix` opens on Linux only, and a Zephyr image has no raw packet \
     socket in src/coop_host.rs: drop the feature from this library, or give that file the \
     target's sockets"
);
// The cooperative engine's QUIC connections are the host's (`wz-link-quic` over its UDP sockets,
// linking `std`), so a Zephyr image is refused them by name rather than by the missing opener of
// `src/coop_host.rs`, and a host's library takes them only where it says it is one with `std`:
// without that a build that pulls `std` in would meet the library's own runtime at the link.
#[cfg(all(feature = "transport-link-quic", feature = "os-zephyr"))]
compile_error!(
    "wz-capi-pico: `transport-link-quic` on the cooperative engine runs the host's QUIC \
     connections, which link `std`, and a Zephyr image has none in src/coop_host.rs: drop the \
     feature from this library"
);
#[cfg(all(
    feature = "transport-link-quic",
    feature = "os-host",
    not(feature = "host-std")
))]
compile_error!(
    "wz-capi-pico: `transport-link-quic` on the cooperative engine links `std`, and this host \
     library is one without it, which no packaged library may become: name `host-std` beside it \
     to build a library with `std`, or drop the feature"
);
// The cooperative engine's serial lines are the host's, composed as every ABI composes them
// (`wz-capi-coop`'s `serial-host`), which refuses by name a host whose lines `wz-runtime-posix`
// does not open. A Zephyr image, whose UARTs no module opens yet, is refused here by name rather
// than by the missing opener of `src/coop_host.rs`.
#[cfg(all(
    feature = "transport-link-serial",
    feature = "os-zephyr",
    not(feature = "os-host")
))]
compile_error!(
    "wz-capi-pico: `transport-link-serial` on the cooperative engine opens the host's serial \
     lines, and a Zephyr image has no serial line in src/coop_host.rs: drop the feature from this \
     library, or give that file the target's serial lines"
);
// `link-tls` is the tls/ link zenoh-pico's `Z_FEATURE_LINK_TLS` names, and carries no code of its
// own: a secure channel provides it. A build that names it with none would have the switch on and
// no link behind it, so it is refused by name.
#[cfg(all(
    feature = "link-tls",
    not(any(feature = "tls-mbedtls", feature = "transport-link-tls"))
))]
compile_error!(
    "wz-capi-pico: `link-tls` is the tls/ link a secure channel provides, and this build names \
     none: add `tls-mbedtls` (Mbed TLS) or `transport-link-tls` (rustls), or drop `link-tls`"
);
// The policies over a TLS link's certificate material are read only where a tls/ or quic/ link
// is: a build that names them with neither would let a document select a value nothing reads.
#[cfg(all(
    any(feature = "tls-material-at-link", feature = "tls-empty-roots-refused"),
    not(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))
))]
compile_error!(
    "wz-capi-pico: `tls-material-at-link` and `tls-empty-roots-refused` are what a TLS link \
     provides, and this build names none: add `tls-mbedtls`, `transport-link-tls` or \
     `transport-link-quic`, or drop them"
);
// A library has one tls/ link: two secure channels would each claim the scheme.
#[cfg(all(feature = "transport-link-tls", feature = "tls-mbedtls"))]
compile_error!(
    "wz-capi-pico: `transport-link-tls` (rustls) and `tls-mbedtls` (Mbed TLS) each provide the \
     tls/ link, and a library has one: name one of them"
);
// rustls holds a chain's dates to the host's wall clock (`wz-tls-rustls`'s `WALL_CLOCK`), which a
// Zephyr image does not name: refused by name rather than by the missing clock. Mbed TLS is the
// image's secure channel (`tls-mbedtls`).
#[cfg(all(
    feature = "transport-link-tls",
    feature = "os-zephyr",
    not(feature = "os-host")
))]
compile_error!(
    "wz-capi-pico: `transport-link-tls` on the cooperative engine is rustls over the host's \
     wall clock, which a Zephyr image does not have: build the image's tls/ link with \
     `tls-mbedtls`"
);
// The cooperative engine's unixpipe links are the host's named FIFOs, composed as every ABI
// composes them (`wz-capi-coop`'s `unixpipe-host`), which refuses by name a Unix host whose FIFOs
// `wz-runtime-posix` does not open. A Zephyr image has none, and is refused here by name rather
// than by the missing opener of `src/coop_host.rs`. A host with no named FIFO at all (Windows) is
// not refused: there the feature is inert, as upstream's unixpipe link compiles nothing off Unix
// (`io/zenoh-links/zenoh-link-unixpipe/src/lib.rs` @ `#[cfg(unix)]`), so a `unixpipe/` endpoint is
// a scheme the build has no link for.
#[cfg(all(
    feature = "transport-link-unixpipe",
    feature = "os-zephyr",
    not(feature = "os-host")
))]
compile_error!(
    "wz-capi-pico: `transport-link-unixpipe` on the cooperative engine opens the host's named \
     FIFOs, and a Zephyr image has no named FIFO in src/coop_host.rs: drop the feature from this \
     library, or give that file the target's FIFOs"
);
// The cooperative engine's WebSocket links run over the host's TCP (`wz-runtime-posix`'s `ws`,
// on a POSIX host and on Windows); a Zephyr image has no opener in `src/coop_host.rs` yet and is
// refused by name rather than by the missing opener.
#[cfg(all(
    feature = "transport-link-ws",
    feature = "os-zephyr",
    not(feature = "os-host")
))]
compile_error!(
    "wz-capi-pico: `transport-link-ws` on the cooperative engine opens WebSocket links over the \
     host's TCP, and a Zephyr image has no WebSocket link in src/coop_host.rs: drop the feature \
     from this library, or give that file the target's opener"
);

// A library is one of zenoh-pico's two threading arms.
#[cfg(all(feature = "single-thread", feature = "multi-thread"))]
compile_error!(
    "wz-capi-pico: `single-thread` and `multi-thread` each name the threading arm the library is \
     the drop-in for; a build names one (the default features name `multi-thread`, so build the \
     single-threaded arm with `--no-default-features`)"
);

// The single-threaded arm's program steps the engine itself, and an engine that runs a read task is
// built without the steps it would make. Any crate of the graph turns that engine on (the zenoh
// crate on the cooperative engine does), so the engine's own build says which it is.
#[cfg(all(wz_engine_threads, not(feature = "multi-thread")))]
compile_error!(
    "wz-capi-pico: the cooperative engine of this build runs a read task (`wz-capi-coop`'s \
     `threads`, which another crate of the graph may turn on), and this library is the \
     single-threaded arm, whose program steps the engine itself: build it with `multi-thread`"
);

// A library is for one system: `os-host` a POSIX host's or Windows', `os-zephyr` a Zephyr
// image's, `os-lwip` a FreeRTOS image's over lwIP.
#[cfg(any(
    all(feature = "os-host", feature = "os-zephyr"),
    all(feature = "os-lwip", any(feature = "os-host", feature = "os-zephyr"))
))]
compile_error!(
    "wz-capi-pico: `os-host`, `os-zephyr` and `os-lwip` each name the system the library is \
     for; a build names one"
);

// lwIP's raw API under `NO_SYS` is called from one context, so an lwIP image's library is the arm
// of one thread: a read task would call into lwIP beside the program.
#[cfg(all(feature = "os-lwip", feature = "multi-thread"))]
compile_error!(
    "wz-capi-pico: `os-lwip` runs lwIP's raw API in one context (`NO_SYS=1`), so the library is \
     the arm of one thread: build it with `single-thread` and `--no-default-features`"
);

// An lwIP image's links are lwIP's UDP socket and TCP dial (`src/coop_host.rs`); the links over a
// host's raw packet sockets, QUIC, ttys, rustls over the host's wall clock, named FIFOs and
// WebSocket are a host's, and are refused here by name rather than by the missing opener.
#[cfg(all(
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    ),
    any(
        feature = "raweth-transport",
        feature = "transport-link-quic",
        feature = "transport-link-serial",
        feature = "transport-link-tls",
        feature = "transport-link-unixpipe",
        feature = "transport-link-ws"
    )
))]
compile_error!(
    "wz-capi-pico: an lwIP image (`os-lwip`) has lwIP's UDP socket and TCP dial in \
     src/coop_host.rs, and raw Ethernet, QUIC, serial, rustls, unixpipe and WebSocket links are a \
     host's: drop them from this library"
);

// A scout asks by a socket bound in no stack (`wz-capi-coop`'s `scout_datagram`), and lwIP's
// socket is bound in its one stack (`wz_link_lwip::links::LwipLinks`), so an lwIP image has no
// scout yet; and its links in `src/coop_host.rs` listen on nothing, so it has no `peer`.
#[cfg(all(
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    ),
    any(feature = "scout", feature = "scout-mcu", feature = "peer")
))]
compile_error!(
    "wz-capi-pico: an lwIP image (`os-lwip`) has no scout and no listener in src/coop_host.rs: \
     drop `scout`, `scout-mcu` and `peer` (which `multicast-transport` brings) from this library"
);

// And the host it names is one whose layer this crate has: a POSIX host, or Windows on an MSVC
// target, whose C runtime the library links (`wz-cdylib-runtime`, `wz-msvc-runtime`); a GNU Windows target's
// runtime and unwinder are others, which no build has linked.
#[cfg(all(feature = "os-host", not(any(unix, all(windows, target_env = "msvc")))))]
compile_error!(
    "wz-capi-pico: `os-host` is the library for a POSIX host, or for Windows built for an MSVC \
     target (`x86_64-pc-windows-msvc` or `i686-pc-windows-msvc`)"
);

// The doors of the additional features hold their state behind a host's lock, and supervision
// polls on a host's thread: `wz-host-sync`'s beside `os-host`. A build without it has no lock for
// them, and is refused here by name.
#[cfg(all(
    not(feature = "os-host"),
    any(
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "e2e-supervision",
        feature = "instance-key",
        feature = "message-catalog",
        feature = "replay-cache",
        feature = "transfer-endpoint"
    )
))]
compile_error!(
    "wz-capi-pico: the doors of the additional features need a host's lock and threads: `os-host`"
);

// wz's own doors of the observation plane, the time base, the segment sender and the admin space
// keep process-wide state under a host's lock and read its clocks (`wz-host-sync`): the host's own
// calls beside `os-host`. An image has none, and is refused by name.
#[cfg(all(
    not(feature = "os-host"),
    any(
        feature = "clock-source",
        feature = "event-ring",
        feature = "supervision",
        feature = "resource-snapshot",
        feature = "segment-sender",
        feature = "time-base",
        feature = "admin-space"
    )
))]
compile_error!(
    "wz-capi-pico: the observation doors, `time-base`, `segment-sender` and `admin-space` need a \
     host's lock and clock: `os-host`"
);

// The advanced publisher and subscriber lock their cache and state and stamp from the wall clock:
// a host's, beside `os-host`. An image has none.
#[cfg(all(feature = "advanced", not(feature = "os-host")))]
compile_error!("wz-capi-pico: `advanced` needs a host's lock and wall clock: `os-host`");

// `scout` asks each interface of a host by a socket of its own (`wz-runtime-posix`), which a Zephyr
// image has none of. Beside `os-zephyr` alone it is refused by name, rather than by the host's
// paths the image lacks.
#[cfg(all(feature = "os-zephyr", feature = "scout", not(feature = "os-host")))]
compile_error!(
    "wz-capi-pico: `scout` opens a host's multicast sockets, and a Zephyr image has none: an image \
     scouts with `scout-mcu`"
);

// `peer` listens on a host's sockets and `multicast-transport`, which brings it, joins a group on
// them; the links of a Zephyr image (`wz-runtime-zephyr`) dial and listen on nothing.
#[cfg(all(feature = "os-zephyr", feature = "peer", not(feature = "os-host")))]
compile_error!(
    "wz-capi-pico: `peer`, which `multicast-transport` brings, listens on a host's sockets, and \
     the links of a Zephyr image only dial"
);

pub mod abi;
mod owned_rule;
// The registry of the doors of every owned type, which the test of the one rule after a move walks.
#[cfg(test)]
mod owned_rows;
#[cfg(test)]
mod zext_headers;
// The doors of the additional features (end-to-end protection, instance keys, the replay cache, the
// message catalog) are a layer over this core that names it only through its C
// ABI and the extension interface (`ext_interface`). The default build links them into this library.
// The same sources also build as two: this crate compiled with `--cfg wz_additional_apart` is the
// core alone, and `wz-capi-pico-ext` compiles the doors' files again as a library of its own that
// imports the core through C (`docs/capi-pico-additional-library.md`); each door module below is
// left out of the core alone.
//
// Which version of the extension interface the doors were built against, asked of them and compared
// with the core's: a wz door (`zext.h`) in a build with any of those capabilities, one of the
// doors.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
#[cfg(not(wz_additional_apart))]
pub mod additional;
#[cfg(feature = "admin-space")]
pub mod admin_space;
#[cfg(feature = "advanced")]
pub mod advanced;
#[cfg(feature = "advanced")]
mod advanced_block;
// What the advanced doors answer a refused call, beside the plain doors, in the simulated world.
#[cfg(all(
    test,
    feature = "advanced",
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod advanced_refusals;
// What the doors that take a loaned entity answer once it is undeclared or dropped, on the sessions
// of the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod vacated_entities;
// What ends a declaration made in the background, on the sessions of the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod background_entities;
// The history doors: an advanced publisher's cache in bytes the program lends
// (`advanced-lent-storage`), and a clock one session's history stamps are read from (`zext.h`).
#[cfg(feature = "advanced")]
pub mod history_storage;
// A transport the program supplies, in place of the system's sockets: wz doors (`zext.h`) of the
// unstable surface, over the links of the program's stack of whichever engine the build has.
#[cfg(feature = "app-transport")]
pub mod app_transport;
// The place the program's stack receives a stream's bytes into, lent by the session that reads
// them there (`zext.h`).
#[cfg(feature = "app-transport-lend")]
pub mod receive_place;
// The local binding of a group link read for the program's stack: a wz door (`zext.h`) of the
// program's transport.
pub mod bytes;
#[cfg(feature = "app-transport")]
pub mod group_binding;
// The width of pico's C enums in the structs a C program allocates, read from the target's C ABI.
pub mod c_enum;
// Whether this library was built with a capability, asked by its stable id: a wz door (`zext.h`)
// in a build with `capability-query`, which the MCU presets leave out.
#[cfg(feature = "capability-query")]
pub mod capability;
// The conformance digest of this build (decision C15), handed out by `zext_library_get_conformance_digest`:
// a wz door (`zext.h`) in a build with `conformance-digest`, which the zenoh-pico preset leaves out,
// and read by an open table, which names the build that made it.
#[cfg(any(feature = "conformance-digest", feature = "open-table"))]
pub mod conformance;
// What the cooperative engine is given by the system the build runs on.
mod coop_host;
pub mod revision;
// Which library a program runs on (`zext_library_get_version_info`), in every build, and with
// `capability-query` whether it was built with a capability (`zext_capability_present`).
pub mod version_info;
// pico implements the token only with both the unstable API and the query plane: its
// `vendor/zenoh-pico/src/api/api.c` @ `_Z_OWNED_FUNCTIONS_RC_IMPL(cancellation_token)` sits
// inside `#ifdef Z_FEATURE_UNSTABLE_API` and `#if Z_FEATURE_QUERY == 1`.
#[cfg(all(feature = "unstable-api", feature = "query"))]
pub mod cancellation;
pub mod codec;
pub mod config;
// What the doors beside the numbered keys state in tables of a config's own.
#[cfg(any(
    feature = "key-wire-forms",
    feature = "link-settings",
    feature = "session-groups"
))]
mod config_beside;
// The policies a config states for its session, from code and from a zenoh document: wz doors
// (`zext.h`) in a build with `config-policy`, which the zenoh-pico preset leaves out; without
// them the open runs a session under the build's policies and limits.
pub mod config_policy;
// `zext/e2e` of a config's document and the table a session opened from it runs: the session's
// own state, so the core's in either form of the library.
#[cfg(feature = "config-e2e")]
pub mod config_e2e;
// The members of a zenoh document other than `zext` that a config takes, each to a numbered key:
// read by the document doors of `config_policy`, in a build with `config-document`.
#[cfg(feature = "config-document")]
mod config_members;
// The limits a config states for its session through a numbered key (`zext.h`): a session opens
// its tables at a few and a program that holds more names them before the open. The key's number
// is in every build; only one with `config-limits` reads it, and one without opens at the bound.
pub mod config_limits;
// The bytes an open of a config takes and the limits that refuse it, asked without opening: a wz
// door (`zext.h`) over the open's own path.
#[cfg(feature = "config-plan")]
pub mod config_plan;
#[cfg(feature = "connectivity")]
pub mod connectivity;
// The clock a program registers and the standing it reports: wz doors (`zext.h`) of the unstable
// surface (the clock of the observation plane).
#[cfg(feature = "clock-source")]
pub mod clock_source;
// The closures the wz doors take (`zext/handles.h`), one per event a door tells a program of again
// and again, in a build with the capability of a door that takes one.
#[cfg(any(
    feature = "supervision",
    feature = "e2e-supervision",
    feature = "replay-cache",
    feature = "transfer-receiver",
    feature = "link-event-cause",
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
pub mod closures;
// What the peers of a session declare and retract, told to C: wz doors (`zext.h`) in a build with
// either capability that reads them (the declaration watch).
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
pub mod decl_watch;
// What an open of a config would ask of the operating system: a wz door (`zext.h`) of the
// unstable surface (docs/target-build-contract.md T9), in a build with `device-requires`.
#[cfg(feature = "device-requires")]
pub mod device_requires;
// End-to-end protection of an application's payload: what the sending and the receiving doors
// share, and the instance keys' and the message payloads' doors with them, in a build with any of
// the four capabilities.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload",
    feature = "transfer-endpoint"
))]
#[cfg(not(wz_additional_apart))]
mod e2e;
// The receiving judge of end-to-end protected frames: wz doors (`zext.h`) of the unstable
// surface.
#[cfg(feature = "e2e-receiver")]
#[cfg(not(wz_additional_apart))]
pub mod e2e_receiver;
// The sending side of end-to-end protection: wz doors (`zext.h`) of the unstable surface.
#[cfg(feature = "e2e-sender")]
#[cfg(not(wz_additional_apart))]
pub mod e2e_sender;
// `zext_session_redeclare`: tell a session's peers what it holds again.
#[cfg(feature = "redeclare")]
pub mod redeclare;
// The node's event log, written and read from C: wz doors (`zext.h`) of the unstable surface
// (the event ring of the observation plane).
pub mod encoding;
// An encoding read as its id, its text and its schema, in place: a wz door (`zext.h`) of the
// unstable surface.
#[cfg(feature = "encoding-parts")]
pub mod encoding_parts;
// A write and a publisher's declaration with what wz adds to their twins in one options struct
// (`zext_put`, `zext_delete`, `zext_publisher_put`, `zext_publisher_delete`,
// `zext_declare_publisher`): wz doors (`zext.h`) of the unstable surface; the statements every
// write's body takes are here in every build.
pub mod publication;
// A live publisher's settings, read and changed, and its declared encoding read as its parts: wz
// doors (`zext.h`) of the unstable surface.
#[cfg(feature = "publisher-settings")]
pub mod publisher_settings;
// What a live publisher's writes that state none of their own carry, changed and read: wz doors
// (`zext.h`) of the unstable surface.
#[cfg(feature = "publisher-metadata")]
pub mod publisher_metadata;
// What a live publisher's settings have it send that its handle has no bits for: its metadata, or
// the retry its settings give it.
#[cfg(wz_publisher_record)]
mod publisher_record;
// zenoh-pico's reading of an endpoint's text, for the cooperative engine's open and the link a
// group is reported by.
mod endpoint;
pub mod entity;
mod entity_handle;
#[cfg(feature = "event-ring")]
pub mod event_log;
// What the doors of the additional features (end-to-end protection, reception supervision, instance
// keys, the replay cache, the message catalog) ask of the core beyond the pico ABI: wz doors
// (`zext.h`) of a versioned interface, in a build with any of those capabilities. Those doors
// name the core through the pico ABI and this module only, and the core names none of them
// (`scripts/lib/layer_direction_gate.py`).
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
pub mod ext_interface;
// The version of that interface, compiled into the library of the doors too.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
mod interface_version;
// The node's supervisor, driven from C: wz doors (`zext.h`) of the unstable surface
// (the supervision deadline of the observation plane).
mod door;
// The set of links a door hands the body it shares with its upstream twin.
mod door_links;
mod ffi;
#[cfg(feature = "query")]
pub mod get;
// A get with what wz adds to its twin in one options struct (`zext_get`, `zext_liveliness_get`):
// wz doors (`zext.h`); what the twins' one body is handed beside, in every build with the query
// plane.
#[cfg(feature = "query")]
pub mod get_end;
// What became of each send of a get or a write, link by link, in an array the program owns (the
// report of `zext_get`'s options and of a write's).
#[cfg(any(
    feature = "query",
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub mod link_report;
// The node a get is addressed to by its zenoh id (`zext_get`'s destination), refused while the
// session's `targeted-query` policy is off.
#[cfg(feature = "query")]
mod get_to_peer;
// How a session gossips: the policy the document's `scouting/gossip` keys resolve to at the open,
// which the cooperative engine runs.
#[cfg(feature = "gossip")]
mod gossip;
pub mod handlers;
// The pico internals the unstable arm's headers call from code clang emits into every program
// that includes them (`_z_pending_query_cancellation_data_clear`).
#[cfg(feature = "unstable-api")]
pub mod header_internals;
// The hello and the hello closure a program owns, in every build: zenoh-pico defines both families
// whatever `Z_FEATURE_SCOUTING` is.
pub mod hello;
// The loaned query, the query closure and the readers of a query, and the loaned reply, the reply
// closure and the owned error, in every build: zenoh-pico defines them whatever `Z_FEATURE_QUERY`
// and `Z_FEATURE_QUERYABLE` are.
pub mod lent_query;
pub mod lent_reply;
// The instance of a message a sample is, read from fields of its payload: wz doors (`zext.h`)
// of the unstable surface.
#[cfg(feature = "instance-key")]
#[cfg(not(wz_additional_apart))]
pub mod instance_key;
// The kind of an entity a session declares, one family for every wz door (`zext.h`) that names
// one; constants alone, in every build.
pub mod entity_kind;
// The key ids every node of a deployment shares: a wz door (`zext.h`) of the unstable surface
// with the capability, and in every build the open's judgement of the key-wire form.
pub mod key_ids;
// The closed key set a program states for its sessions: a wz door (`zext.h`) of the unstable
// surface.
#[cfg(feature = "key-set-closed")]
pub mod key_set;
pub mod keyexpr;
mod last_timestamp;
// Memory a program lends through a door, named `crate::lent` so a door compiled into the doors'
// library too reads it by one path; that library compiles the same file for itself. Named where a
// door that borrows the program's memory is built.
#[cfg(any(
    feature = "advanced-lent-storage",
    feature = "app-transport",
    feature = "e2e-supervision",
    feature = "entropy-source",
    feature = "memory-provider",
    feature = "object-pool-region",
    feature = "placed-channels",
    feature = "scout",
    feature = "scout-mcu",
    feature = "time-base",
    all(
        not(wz_additional_apart),
        any(
            feature = "instance-key",
            feature = "message-payload",
            feature = "replay-cache",
            feature = "transfer-receiver"
        )
    )
))]
pub(crate) use wz_capi_port::lent;
#[cfg(any(
    feature = "app-transport",
    feature = "link-event-cause",
    feature = "call-cause"
))]
pub mod link_cause;
// Why the last call that failed on a thread failed: a record each thread has of its own, which a
// kernel gives an image no place for.
// A wz door (`zext.h`) of the unstable surface reads it.
#[cfg(feature = "call-cause")]
pub mod call_cause;
// What came of one endpoint of a session, tried and not up among them: a wz door (`zext.h`) of the
// unstable surface, of the same table of causes.
#[cfg(feature = "call-cause")]
pub mod session_endpoint;
#[cfg(all(
    feature = "call-cause",
    feature = "multi-thread",
    not(any(unix, windows))
))]
compile_error!(
    "`call-cause` keeps a record for each thread, which this target gives a library no place for: \
     build it without `multi-thread`, or leave `call-cause` out"
);
// Which end opened each link of a session and whether its declarations are synced: wz doors
// (`zext.h`) of the unstable surface, read beside pico's link through the session.
#[cfg(feature = "link-facts")]
pub mod link_facts;
// What a session counted since it opened, read with no callback: a wz door (`zext.h`) of the
// unstable surface.
#[cfg(feature = "session-counts")]
pub mod session_counts;
// A wait for what a session was given to send, and what was lost of it: a wz door (`zext.h`) of the
// unstable surface.
#[cfg(feature = "send-wait")]
pub mod send_wait;
// Where a session is in its life, read with no callback: a wz door (`zext.h`) of the unstable
// surface.
#[cfg(feature = "session-state")]
pub mod session_state;
// The library's own log handed to a sink the program sets: wz doors (`zext.h`) of the unstable
// surface, the one sink the process installs under the session core's diagnostics.
#[cfg(any(feature = "connectivity", feature = "admin-space"))]
mod link_properties;
#[cfg(feature = "log-sink")]
pub mod log_sink;
// What one link is opened with apart from the session's: a wz door (`zext.h`) of the unstable
// surface.
#[cfg(feature = "link-settings")]
pub mod link_settings;
// What a program reads of its session's links: wz doors (`zext.h`) of the unstable surface, each
// family a capability of its own (a write filter link by link, an entity's or a key's set).
#[cfg(any(
    feature = "matching-links",
    feature = "link-set-reads",
    feature = "keyexpr-on-links"
))]
pub mod link_reads;
// An entity limited to a set of links: wz doors (`zext.h`) of the unstable surface, refused
// while the session's `entity-link-restriction` policy is off.
#[cfg(feature = "switch-doors")]
pub mod link_sets;
#[cfg(any(
    feature = "switch-doors",
    feature = "token-state",
    feature = "matching-links",
    feature = "publication-options",
    feature = "publish-retry",
    feature = "publisher-metadata",
    all(
        feature = "query",
        any(feature = "get-options", feature = "get-to-peer")
    )
))]
mod link_slots;
// The table of a config that gives an entity declared with no set of links its set.
#[cfg(feature = "entity-link-table")]
pub mod link_table;
// The table of a config that gives a node, by its zid, a slot of links its own.
#[cfg(feature = "liveliness")]
pub mod liveliness;
pub mod locality;
pub mod matching;
mod object;
// What an open of a config takes, asked of the open's own path for the doors that answer it.
#[cfg(wz_open_measured)]
mod open_measure;
// What an open is for: the session it opens, or the measure of one.
mod open_purpose;
#[cfg(feature = "peer-slots")]
pub mod peer_slots;
// A deployment's message catalog, read from one JSON5 declaration: wz doors (`zext.h`) of the
// unstable surface, over the reader of `wz-app-frame`.
#[cfg(feature = "message-catalog")]
#[cfg(not(wz_additional_apart))]
pub mod message_catalog;
// A catalog message's payload set and read field by field under the program's `.proto` files:
// wz doors (`zext.h`) of the unstable surface, over the message payload of `wz-app-frame`.
#[cfg(feature = "message-payload")]
#[cfg(not(wz_additional_apart))]
pub mod message_payload;
// Where the memory of one area of the library comes from: a wz door (`zext.h`) of the unstable
// surface.
#[cfg(feature = "memory-provider")]
pub mod memory_provider;
// The doors through which a program reserves the process pools itself and reads them: wz doors
// (`zext.h`) of the unstable surface.
#[cfg(feature = "object-pool")]
pub mod object_pool;
// The node at the far end of the link each sample, query and reply came over: wz doors
// (`zext.h`).
#[cfg(feature = "link-peer")]
pub mod link_peer;
// The id of the REQUEST a query came in: a wz door (`zext.h`).
#[cfg(all(feature = "query-request-id", feature = "queryable"))]
pub mod request_id;
// A standing subscriber's and queryable's settings, read and changed in place: wz doors
// (`zext.h`).
#[cfg(feature = "entity-settings")]
pub mod entity_settings;
// A session opened with its declarations and closed with them: wz doors (`zext.h`).
#[cfg(feature = "open-declared")]
pub mod open_declared;
// A session opened from constant bytes that state its config: wz doors (`zext.h`).
#[cfg(feature = "open-table")]
pub mod open_table;
// Where an object a program holds outside a session is placed and let go: a slot of the process
// pools where the build has them, the heap's otherwise.
mod object_slot;
// The one writer of every options struct's defaults, and the rows the doors hand it.
mod option_defaults;
mod option_fields;
mod os;
// Channels for samples, queries and replies laid out over memory the program hands over, with a
// receive that waits until a deadline: wz doors (`zext.h`).
#[cfg(feature = "placed-channels")]
pub mod placed_channel;
pub mod platform;
// The places of the objects a program holds that no session holds for it, reserved once for the
// process.
mod process_pool;
// One `.proto` file as a program hands it over (`zext_proto_file_t`, `zext.h`), for the doors
// that read a schema from its text: the instance keys' and the message payloads', in a build that
// links the text reader.
#[cfg(all(
    feature = "proto-text",
    any(feature = "instance-key", feature = "message-payload")
))]
#[cfg(not(wz_additional_apart))]
pub mod proto_file;
// What a config asks its session to be protected by and no session does, which its open refuses.
mod protections;
// A write's bounded retry for links with no room, the `retry` of a write door's options, refused
// while the session's `publisher-admission-retry` policy is off.
#[cfg(feature = "publish-retry")]
mod publish_retry;
pub mod pubsub;
pub mod qos;
#[cfg(feature = "query")]
pub mod querier;
#[cfg(feature = "queryable")]
pub mod query;
// Of the doors compiled into this library alone, which line up the queries they keep.
#[cfg(all(feature = "replay-cache", not(wz_additional_apart)))]
mod query_line;
// The replay cache, the publisher's ring and answer and the subscriber's asking and order: wz
// doors (`zext.h`) of the unstable surface, over the models of `wz-session-core`.
#[cfg(test)]
mod heap_refusal_tests;
mod refusal;
// A listener held by two clients and a dialling peer under a load of large payloads and gets, in
// one process over TCP, each link's end read from the records of a logger of the test's own.
#[cfg(all(
    test,
    feature = "link-tcp",
    feature = "peer",
    feature = "multi-thread",
    feature = "query",
    feature = "queryable",
    feature = "log-sink"
))]
mod link_stability_tests;
// The slot a wz door writes the reason of its refusal in. The segment sender's in the core alone,
// and the doors' too where they are linked in.
#[cfg(any(
    feature = "segment-sender",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "message-payload",
            feature = "transfer-endpoint"
        )
    )
))]
mod refusal_slot;
// The puts of a message sent in pieces, for the doors that cut one.
#[cfg(any(
    feature = "segment-sender",
    all(
        any(feature = "replay-cache", feature = "transfer-sender"),
        not(wz_additional_apart)
    )
))]
mod piece_put;
#[cfg(feature = "replay-cache")]
#[cfg(not(wz_additional_apart))]
pub mod replay_publisher;
#[cfg(feature = "replay-cache")]
#[cfg(not(wz_additional_apart))]
pub mod replay_subscriber;
// What a get states of its query beside its key, in every build: zenoh-pico defines the
// constructors of each value whatever `Z_FEATURE_QUERY` is.
pub mod query_values;
pub mod reply_keyexpr;
pub mod result;
// The kinds the codes are the numbers of, the port's: named at the crate's root, where the result
// module reads them in this library and in the additional one that compiles the same file.
use wz_capi_port::result_kind;
// The miss an advanced subscriber tells of and the miss closure, in every build: zenoh-pico defines
// the closure whatever `Z_FEATURE_ADVANCED_SUBSCRIPTION` is.
pub mod sample_miss;
#[cfg(any(feature = "scout", feature = "scout-mcu"))]
pub mod scout;
#[cfg(test)]
mod test_heap;
// The sending side of a declared segment profile: wz doors (`zext.h`) of the unstable surface,
// over the piece writer the zenoh-c ABI's doors of the same capability write with.
#[cfg(feature = "segment-sender")]
pub mod segment_sender;
pub mod serde;
pub mod session;
// The callbacks the cooperative engine's rows hold of the program, typed by this ABI.
mod callbacks;
mod session_ext;
// The value of this ABI's a session keeps, which an entity reaches through its engine.
mod session_value;
// One session in several groups, each a row of the config: wz doors (`zext.h`) of the unstable
// surface.
#[cfg(feature = "session-groups")]
pub mod session_groups;
// The place a session's handle lies in, and whether it still holds the handle.
mod session_place;
// The places this ABI keeps in each session's region: its handle's and its objects'.
mod session_places;
// The most memory a session holds, computed from the limits it opened under: wz doors
// (`zext.h`) of the unstable surface, over the session core's rows.
#[cfg(feature = "session-memory")]
pub mod session_memory;
// The rows of a session's queryables kept for history caches: a wz door (`zext.h`) of the
// unstable surface, over the session's tables.
#[cfg(feature = "queryable")]
pub mod history_queryables;
// A session's arena over memory the program hands over: wz doors (`zext.h`) of the unstable
// surface, over the cooperative engine's arena.
#[cfg(feature = "object-pool-region")]
pub mod session_region;
// How the session a config opens is driven, and the drive thread of one the application drives:
// a wz door (`zext.h`) beside the step, in either threading arm. The multi-threaded arm keeps the
// session's drive (its config's choice) whether or not the door is built.
#[cfg(any(feature = "multi-thread", feature = "config-drive"))]
pub mod drive_mode;
// One step of a session the program runs on its own cycle: a wz door (`zext.h`) in either
// threading arm, opened without the read task in the multi-threaded one.
#[cfg(feature = "session-step")]
pub mod session_step;
// The tasks of a session, run on threads the program makes: wz doors (`zext.h`) of the
// multi-threaded arm, beside the step.
#[cfg(all(feature = "session-step", feature = "multi-thread"))]
pub mod session_task;
// The attributes of the threads the library starts for a session's tasks, stated by the program
// task by task: a wz door (`zext.h`) beside the session task doors.
#[cfg(feature = "task-attributes")]
pub mod task_attributes;
// A hold of every link's transmit admission kept across the program's calls: a test door of wz
// (`zext_testing.h`), exported only by a build with the test doors, which no package build has.
#[cfg(feature = "testing-doors")]
pub mod transmit_hold;
// The simulated world behind this ABI: sessions over a transport the program supplies, stepped
// from the test's thread, for the tests of a listener's faces (`connectivity::history_tests`).
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
// The one-thread arm's tests (`drive_mode::one_thread_world_tests`) step a world's nodes and use
// little else of it; the faults, dials and closes are of tests that need the other arm.
#[cfg_attr(not(feature = "multi-thread"), allow(dead_code))]
mod sim_world;
// The simulated world as a function written against the C ABI alone reaches it: by the symbols
// `zext_internal_sim_world_*`, of the test build alone.
#[cfg(all(
    test,
    not(wz_additional_apart),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base",
    feature = "config-policy",
    any(
        all(
            feature = "multi-thread",
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer"
        ),
        all(
            feature = "segment-sender",
            feature = "transfer-sender",
            feature = "replay-cache",
            feature = "link-facts",
            feature = "config-limits"
        )
    )
))]
mod sim_world_surface;
// A scouting group of a test's own, which a window and an open's lookup ask in place of the host's
// sockets, and the scouts and the scouting opens over it.
#[cfg(all(test, any(feature = "scout", feature = "scout-mcu")))]
#[cfg_attr(not(feature = "time-base"), allow(dead_code))]
mod scout_world;
// The time a test's sessions and scouts run on, as the program's time base.
#[cfg(all(test, feature = "time-base"))]
#[cfg_attr(not(any(feature = "scout", feature = "scout-mcu")), allow(dead_code))]
mod world_time;
// The answers of the library's caches to a peer that stops reading, over the simulated world.
#[cfg(all(
    test,
    not(wz_additional_apart),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base",
    feature = "config-policy",
    feature = "advanced",
    feature = "query",
    feature = "replay-cache"
))]
mod cache_answer_world;
// Sessions of the simulated world whose stream the program's stack loses, and the dial again.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
// The one-thread arm leaves out the tests of a write's plan, and with them what they alone call.
#[cfg_attr(not(feature = "multi-thread"), allow(dead_code))]
mod redial_world;
// What a session told to stamp its writes is heard with, in the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base",
    any(
        feature = "config-limits",
        feature = "config-policy",
        feature = "entropy-source",
        feature = "link-tasks"
    )
))]
mod stamped_writes;
// A session of the simulated world whose own lease is shorter than its peer's keep-alive period,
// held for the peer's lease.
#[cfg(all(
    test,
    feature = "config-limits",
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod link_lease_world;
// Writes of a client of the simulated world whose one link fails their send, or was told closed
// before them: each answers the failed send.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base",
    feature = "query"
))]
mod send_failure_world;
// The storage of a door as short by a byte, for the tests of the doors that lay an object in one.
#[cfg(test)]
#[path = "../tests/support/short_storage.rs"]
mod short_storage;
// Why a call of a session of the simulated world failed: a limit, a state, a key, a link lost.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base",
    feature = "query",
    feature = "queryable",
    feature = "liveliness",
    feature = "call-cause"
))]
mod call_cause_world;
// The functions of a session a program of the simulated world calls from inside its own
// transport's send: none waits there for the send to return.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base",
    feature = "query"
))]
mod program_call_world;
// Gets cancelled from inside their session's own calls, every call on the thread that steps the
// world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base",
    feature = "query",
    feature = "queryable",
    feature = "liveliness-get"
))]
mod cancel_inside_world;
// A judge's verdict as C reads it, with its writer: the receiving doors' and, for the verdict a
// session's judge gave a received sample, the core's.
#[cfg(any(
    feature = "config-e2e",
    all(not(wz_additional_apart), feature = "e2e-receiver")
))]
pub mod e2e_verdict;
// What a machine of the additional features reads of the core through the extension interface:
// the runtime's rows and the program's time base as a clock. The stream supervisor's in the core
// alone, and the doors' too where they are linked in.
#[cfg(any(
    feature = "e2e-supervision",
    all(
        not(wz_additional_apart),
        any(
            feature = "message-catalog",
            feature = "replay-cache",
            feature = "transfer-receiver",
            feature = "e2e-sender-demux",
            feature = "instance-key",
            all(
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer",
                feature = "connectivity"
            )
        )
    )
))]
mod door_reads;
// The structs the doors write into memory the program sized: each starts with its size. Every
// build has one such door, `zext_library_get_version_info`.
mod sized;
// The base of each of them and of those read (`sized_in`): the port's table, which the library of the
// additional features compiles from its file, so a door names it by one path in both.
use wz_capi_port::struct_bases;
// The structs the doors read from memory the program sized: each starts with its size. Which
// features have such a door is the build script's to say (`READS_SIZED`).
#[cfg(any(
    feature = "publish-retry",
    wz_reads_sized,
    all(not(wz_additional_apart), wz_additional_reads_sized)
))]
mod sized_in;
// The options structs of the doors: the defaults written into one the program sized.
#[cfg(any(
    feature = "advanced-lent-storage",
    feature = "placed-channels",
    feature = "link-settings",
    feature = "session-groups",
    feature = "segment-sender",
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors",
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event",
    feature = "publication-options",
    feature = "publish-retry",
    feature = "publisher-metadata",
    feature = "open-declared",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-payload",
            feature = "replay-cache",
            feature = "transfer-endpoint"
        )
    )
))]
mod sized_options;
#[cfg(feature = "resource-snapshot")]
pub mod snapshot;
// Reception supervision per stream: wz doors (`zext.h`) of the unstable surface, over the
// supervisor of `wz-session-core`. The core's own in both forms: a session runs the supervisor its
// config states, and the message catalog's door adds its rows through the C door.
#[cfg(feature = "e2e-supervision")]
pub mod stream_supervision;
pub mod string_array;
#[cfg(feature = "supervision")]
pub mod supervision;
// pico's multi-threaded arm's host surface: mutex, condvar and task.
#[cfg(feature = "multi-thread")]
pub mod sync;
// An entropy source the program supplies, which every random draw of a session reads in place of
// the system's generator: wz doors (`zext.h`) of the unstable surface.
#[cfg(feature = "entropy-source")]
pub mod entropy;
// A time base the program supplies, which the timers of a session run on in place of the system's
// clock: wz doors (`zext.h`) of the unstable surface, over the time base of `wz-node-time`, for
// whichever engine the build has.
#[cfg(feature = "time-base")]
pub mod time_base;
// Where a liveliness token stands with the peers of its links: a wz door (`zext.h`) of the
// unstable surface, a family of its own apart from the doors that state a set.
#[cfg(feature = "token-state")]
pub mod token_state;
// The names of a setting no reader reads, told to the library's log.
#[cfg(feature = "log-sink")]
mod told_names;
// What a config states and the session it opens does not read, told as it opens.
#[cfg(feature = "log-sink")]
mod unread_settings;
// The memory the TLS library's arena lies in, which the program may place before the library
// starts: wz doors (`zext.h`) of the unstable surface, over `wz-capi-coop`'s `tls`.
#[cfg(feature = "tls-mbedtls")]
pub mod tls_memory;
// A node that sends and receives messages larger than a sample by a transfer protocol the program
// describes: wz doors (`zext.h`) of the unstable surface, over the endpoint of `wz-app-frame`.
#[cfg(feature = "transfer-endpoint")]
#[cfg(not(wz_additional_apart))]
pub mod transfer_endpoint;
// The joining of a message larger than one frame from its protected segments: wz doors (`zext.h`)
// of the unstable surface, over the reassembly of `wz-app-frame`.
#[cfg(feature = "transfer-receiver")]
#[cfg(not(wz_additional_apart))]
pub mod transfer_receiver;
// The cutting of a message larger than one frame into protected segments: wz doors (`zext.h`) of
// the unstable surface, over the transfer sender of `wz-app-frame`.
#[cfg(feature = "transfer-sender")]
#[cfg(not(wz_additional_apart))]
pub mod transfer_sender;
// zenoh-pico's TLS keys, of the session and of a `tls/` locator, read into a session's material.
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "device-requires"
))]
mod tls_config;
// What the library gives back as a program unloads it on Windows (`c_library_runtime!`).
#[cfg(all(any(windows, test), feature = "os-host"))]
#[doc(hidden)]
pub mod unload;
pub mod whatami;
mod write_filter;
pub mod zid;

// Re-export the ABI types and every exported function at the crate root so the
// Round-1 gate test (and any Rust consumer of the rlib) can reach them by a
// stable path; the `#[no_mangle]` symbols are exported for C linkage
// regardless.
pub use abi::{
    z_loaned_bytes_t, z_loaned_config_t, z_loaned_keyexpr_t, z_loaned_slice_t, z_loaned_string_t,
    z_moved_bytes_t, z_moved_config_t, z_moved_slice_t, z_moved_string_t, z_owned_bytes_t,
    z_owned_config_t, z_owned_slice_t, z_owned_string_t, z_view_keyexpr_t, z_view_string_t,
};
pub use bytes::*;
pub use config::*;
pub use encoding::*;
#[cfg(feature = "query")]
pub use get::*;
pub use keyexpr::*;
pub use pubsub::*;
pub use qos::*;
#[cfg(feature = "query")]
pub use querier::*;
#[cfg(feature = "queryable")]
pub use query::*;
pub use reply_keyexpr::*;
pub use result::{ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_OK};
pub use serde::*;
pub use session::*;

// Compile-time byte-compat guard: turn the "byte-match" size claims (see
// [`abi`]) into an enforced gate, so a future field/padding drift fails the
// build instead of silently diverging from zenoh-pico's LP64 layouts.
//
// Every number pinned this way in the crate is a measurement of pico's header on a 64-bit host,
// so each such block holds on a 64-bit target only. The types are `repr(C)` over pointer-sized
// words, as pico's are, and follow a 32-bit core by construction; what a 32-bit image's program
// allocates is pinned by that image against pico's own header as it compiles it
// (`csrc/pico_layout_pins.c`, which the tests of `layout_pins` below hold to these declarations),
// and a 32-bit host's the same way: the Windows package's test compiles that file against the
// package's own headers with the compiler of each width it carries
// (`scripts/lib/pico_windows_package.py`).
// The package this build links in the slot's place, or the slot's own build of none, is one this
// face takes: a package's crate written against another face stops the build here, with the reason
// (docs/design/package-extension-points.md, section 6).
const _: () = wz_package_face::accept::<wz_package_slot::Selected>();

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::size_of;
    assert!(size_of::<session::z_owned_session_t>() == 16);
    assert!(size_of::<session::z_loaned_session_t>() == 16);
    assert!(size_of::<abi::z_owned_config_t>() == 32);
    assert!(size_of::<abi::z_owned_bytes_t>() == 32);
    assert!(size_of::<abi::z_owned_slice_t>() == 32);
    assert!(size_of::<abi::z_owned_string_t>() == 32);
    assert!(size_of::<abi::z_view_keyexpr_t>() == 48);
    assert!(size_of::<abi::z_view_string_t>() == 32);
    assert!(size_of::<pubsub::z_owned_closure_sample_t>() == 24);
};

// The answering end of a query. The closure families share `{ context, call, drop }`
// (`~/zenoh-pico/include/zenoh-pico/api/types.h:730-750`), so 24 B like
// closure_sample; `z_queryable_options_t` is `{ bool complete; }` in a
// default pico build (`Z_FEATURE_LOCAL_QUERYABLE` = 0) and gains a 4-byte
// `allowed_origin` with the switch.
#[cfg(all(feature = "queryable", target_pointer_width = "64"))]
const _: () = {
    use core::mem::size_of;
    assert!(size_of::<query::z_owned_closure_query_t>() == 24);
    assert!(
        size_of::<query::z_queryable_options_t>()
            == if cfg!(feature = "locality-options-query") {
                8
            } else {
                1
            }
    );
    assert!(size_of::<query::z_query_reply_err_options_t>() == 8);
    // The two whose layout is `Z_FEATURE_UNSTABLE_API`-conditional (a trailing
    // `z_source_info_t *source_info`, `api/types.h:334-336,359-361`) — so the
    // two most likely to drift.
    //
    // R311y562 — these were pinned at the flag-OFF layout (40 / 32) on the
    // reasoning that "the flag defaults OFF (`CMakeLists.txt:316` = 0)". That
    // reads the DEFAULT off the cmake source instead of the GENERATED config
    // the reference build actually produced, which is the R311y466 trap named
    // in `pubsub::z_put_options_t`'s own doc — and this file fell into it while
    // the file next door avoided it. `scripts/build-zenoh-pico-cli.sh:454,512`
    // configures the reference pico with `-DZ_FEATURE_UNSTABLE_API=ON`, and
    // `target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h` carries a
    // bare `#define Z_FEATURE_UNSTABLE_API` to prove it. So the drop-in's
    // programs compile against the flag-ON layout, which is what the put plane
    // (`z_put_options_t` = 56 B, with its `reliability` + `source_info` tail)
    // has modelled all along — the crate was pinning two different pico builds
    // at once, and only the reply half was pinned to the one nobody links.
    //
    // Measured against that header (`-DZENOH_LINUX -DZ_FEATURE_UNSTABLE_API`):
    // reply 48, reply_del 40 — each 8 B larger than the old pin, the trailing
    // `z_source_info_t*`. Both builds exist now: with `unstable-api` the
    // reference layout, without it upstream's default one (40 / 32), each the
    // layout of the header a program of that arm compiles against.
    if cfg!(feature = "unstable-api") {
        assert!(size_of::<query::z_query_reply_options_t>() == 48);
        assert!(size_of::<query::z_query_reply_del_options_t>() == 40);
    } else {
        assert!(size_of::<query::z_query_reply_options_t>() == 40);
        assert!(size_of::<query::z_query_reply_del_options_t>() == 32);
    }
};

// The requesting end of a query.
#[cfg(all(feature = "query", target_pointer_width = "64"))]
const _: () = {
    use core::mem::size_of;
    // R3b get plane. `z_owned_closure_reply_t` is the same
    // `{ context, call, drop }` shape (`api/types.h:745-749`).
    assert!(size_of::<get::z_owned_closure_reply_t>() == 24);
    // `z_query_consolidation_t` wraps the mode enum in a struct
    // (`api/types.h:215-217`), so it is one `int`, not a bare enum.
    assert!(size_of::<get::z_query_consolidation_t>() == 4);
    // `z_get_options_t` (`api/types.h:479-497`) as the REFERENCE build declares
    // it — the layout most exposed to drift, because three of its fields are
    // feature-conditional: `allowed_destination` needs Z_FEATURE_LOCAL_QUERYABLE
    // (0 in the generated config, so ABSENT), `source_info` +
    // `cancellation_token` need Z_FEATURE_UNSTABLE_API (DEFINED there, so
    // PRESENT). LP64:
    //   payload@0 8 | encoding@8 8 | consolidation@16 4 | congestion@20 4 |
    //   priority@24 4 | is_express@28 1 (+3 pad) | target@32 4 (+4 pad) |
    //   timeout_ms@40 8 | attachment@48 8 | source_info@56 8 |
    //   cancellation_token@64 8 | accept_replies@72 4 (+4 tail pad) = 80.
    //
    // R311y562 — this pinned 64 (the unstable-OFF layout) and was wrong in a way
    // a size check alone cannot express: the two unstable fields sit BEFORE
    // `accept_replies`, so omitting them displaced that field from offset 72 to
    // 56 and wz read a caller's reply-keyexpr policy out of the low half of the
    // `source_info` pointer. See `get::z_get_options_t`. Without `unstable-api`
    // the pair is absent, as in upstream's default header: 64.
    assert!(
        size_of::<get::z_get_options_t>()
            == if cfg!(feature = "unstable-api") {
                80
            } else {
                64
            }
    );
    assert!(core::mem::align_of::<get::z_get_options_t>() == 8);
};

// The pins a 32-bit image compiles against pico's header (`csrc/pico_layout_pins.c`), held to the
// declarations they name: each count of words is the Rust type's size in words on this host, which
// is the same count on any word size because the types are `repr(C)` over words. The file pins
// types of both ends of a query, so the build that reads it back has both.
#[cfg(all(test, feature = "queryable", feature = "query"))]
mod layout_pins {
    use crate::prelude::Vec;
    use core::mem::{offset_of, size_of};

    const PINS: &str = include_str!("../csrc/pico_layout_pins.c");
    const WORD: usize = size_of::<*const ()>();

    /// The Rust type's size, by the C name a pin gives it.
    fn rust_bytes(name: &str) -> Option<usize> {
        Some(match name {
            "z_owned_session_t" => size_of::<crate::session::z_owned_session_t>(),
            "z_owned_config_t" => size_of::<crate::abi::z_owned_config_t>(),
            "z_owned_bytes_t" => size_of::<crate::abi::z_owned_bytes_t>(),
            "z_owned_string_t" => size_of::<crate::abi::z_owned_string_t>(),
            "z_view_keyexpr_t" => size_of::<crate::abi::z_view_keyexpr_t>(),
            "z_view_string_t" => size_of::<crate::abi::z_view_string_t>(),
            "z_owned_encoding_t" => size_of::<crate::encoding::z_owned_encoding_t>(),
            // What the layer writes of an owned sample is its cell; the block's padding is inert.
            "z_owned_sample_t" => size_of::<crate::pubsub::SampleCell>(),
            // Of a query and a reply, the handle and the word behind it.
            "z_owned_query_t" | "z_owned_reply_t" => {
                crate::handlers::channel_element_bytes(size_of::<crate::abi::Cell<()>>())
            }
            "z_owned_closure_query_t" => size_of::<crate::query::z_owned_closure_query_t>(),
            "z_owned_queryable_t" => size_of::<crate::query::z_owned_queryable_t>(),
            "z_owned_querier_t" => size_of::<crate::querier::z_owned_querier_t>(),
            #[cfg(feature = "advanced")]
            "ze_owned_advanced_publisher_t" => size_of::<crate::advanced::AdvPubBlock>(),
            #[cfg(feature = "advanced")]
            "ze_owned_advanced_subscriber_t" => size_of::<crate::advanced::AdvBlock<()>>(),
            _ => return None,
        })
    }

    /// The `(type, argument)` of every line of the file that opens with `pin`.
    fn pins(pin: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        PINS.lines().filter_map(move |line| {
            let rest = line.trim().strip_prefix(pin)?.strip_suffix(");")?;
            Some(rest.split_once(',').unwrap_or((rest, "")))
        })
    }

    #[test]
    fn every_pinned_count_is_the_rust_declarations_size_in_words() {
        let mut checked = 0;
        let mut unnamed = Vec::new();
        for (name, words) in pins("WZ_PIN_WORDS(") {
            let words: usize = words.trim().parse().expect("a pin states a count of words");
            let Some(bytes) = rust_bytes(name.trim()) else {
                unnamed.push(name.trim());
                continue;
            };
            assert_eq!(bytes % WORD, 0, "{name} is a whole number of words");
            assert_eq!(bytes / WORD, words, "{name}");
            checked += 1;
        }
        let advanced = [
            "ze_owned_advanced_publisher_t",
            "ze_owned_advanced_subscriber_t",
        ];
        let absent: &[&str] = if cfg!(feature = "advanced") {
            &[]
        } else {
            &advanced
        };
        assert_eq!(unnamed, absent, "the types this build does not declare");
        assert_eq!(
            checked + unnamed.len(),
            15,
            "every pin of the file was read"
        );
    }

    #[test]
    fn an_element_pinned_by_its_handle_holds_the_handle_first() {
        let named: Vec<&str> = pins("WZ_PIN_HANDLE(").map(|(name, _)| name).collect();
        assert_eq!(named, ["z_owned_reply_err_t"]);
        assert_eq!(offset_of!(crate::pubsub::z_owned_sample_t, handle), 0);
        assert_eq!(offset_of!(crate::query::z_owned_query_t, handle), 0);
        assert_eq!(offset_of!(crate::get::z_owned_reply_t, handle), 0);
        assert_eq!(
            offset_of!(crate::lent_reply::z_owned_reply_err_t, handle),
            0
        );
    }

    /// The one field pin: a sample's payload, which the layer writes into its cell where pico's
    /// header puts `_z_sample_t::payload`, in words from the cell's start.
    #[test]
    fn a_pinned_field_is_where_the_cell_holds_it() {
        let fields: Vec<(&str, &str)> = pins("WZ_PIN_FIELD(").collect();
        assert_eq!(fields, [("_z_sample_t", " payload, 6")]);
        let at = offset_of!(crate::pubsub::SampleCell, shape)
            + offset_of!(crate::pubsub::SampleShape, payload);
        assert_eq!(at, 6 * WORD);
        assert_eq!(
            offset_of!(crate::pubsub::z_owned_sample_t, shape)
                + offset_of!(crate::pubsub::SampleShape, payload),
            at
        );
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn an_element_block_is_picos_measured_size_on_a_64_bit_host() {
        assert_eq!(crate::abi::element_bytes(224), 224);
        assert_eq!(size_of::<crate::pubsub::z_owned_sample_t>(), 224);
        assert_eq!(size_of::<crate::query::z_owned_query_t>(), 16);
    }
}

// The additional library's view of this core (`wz-capi-pico-ext/src/core_view.rs`), held to the
// core's own declarations: the layout of each type it allocates or reads, the value of each
// constant and the signature of each function it imports.
#[cfg(all(
    test,
    any(
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "e2e-supervision",
        feature = "instance-key",
        feature = "message-catalog",
        feature = "replay-cache",
        feature = "transfer-endpoint"
    )
))]
mod additional_view_tests;
