// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! # wz-capi-pico — §5.27 api-compat-pico
//!
//! A zenoh-pico-compatible C ABI (`z_*` / `zp_*` `#[no_mangle] extern "C"`
//! symbols) wrapping the wz AP `wz::runtime_tokio` `Session`, so a zenoh-pico
//! C program can link the wz cdylib as a binary drop-in. This is the reverse
//! of the `*-sys` crates (which bind TO a C library); this crate EXPORTS one.
//!
//! The binary-drop-in design is sound: pico defines the owned-type operations
//! as EXTERN symbols in `api.c` (not `static inline`), so these `#[no_mangle]`
//! exports replace them at link time, and idiomatic pico code touches the
//! owned structs only through those ops. The ABI is VALIDATED end-to-end
//! wz-to-wz over loopback TCP (`tests/pubsub_roundtrip.rs`,
//! `tests/listener_multipeer.rs`); interop against a separately-compiled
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
//! no `std` form (`docs/win-budget/std-heap.md`, S1). What the ABI layer asks of an operating
//! system beyond `alloc` (a mutex, a condition variable, the calling thread's identity) is the
//! engine port's `os`, made of the host's own calls; what the platform exports hand to the system
//! is the host layer of this build (`os`), which reads the PEM files of a `tls/` link too. Only
//! the tokio engine (`engine-tokio`) links `std`.
//!
//! This crate is an rlib, so a Rust program or test links it beside `std`. What a program without
//! `std` needs in its place (the host's heap as the global allocator, a panic that aborts) is
//! defined by the C library's artifact, `wz-capi-pico-lib`, through [`c_library_runtime!`].

#![cfg_attr(not(any(test, feature = "engine-tokio")), no_std)]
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
    pub(crate) use wz_capi_port::SessionEngine as _;
}

/// What the C library's artifact (`wz-capi-pico-lib`) defines in `std`'s place, named by
/// [`c_library_runtime!`]: the host's heap, the report a panic writes and the abort it ends in.
#[cfg(feature = "os-host")]
#[doc(hidden)]
pub mod c_runtime {
    pub use crate::os::{abort, panicked, Heap};
}

/// The items a program without `std` needs from its last Rust crate: none in a build without
/// `os-host` (the macro of that build is `src/os/no_std_host.rs`'s, beside the heap it names),
/// nor in a host build with `std` (`host-std`), whose allocator, panic handler and C runtime are
/// `std`'s.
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
#[cfg(not(any(feature = "engine-tokio", feature = "os-host", feature = "os-zephyr")))]
compile_error!(
    "wz-capi-pico: a build needs an engine to run its sessions: `engine-tokio` for the session \
     on its own thread and runtime, `os-host` for the one the program steps on a POSIX or a \
     Windows host, `os-zephyr` for that one in a Zephyr image"
);

// A library has one engine (`docs/c-abi-engine-and-memory.md`, E1 and E3). The cooperative forms
// read and send only what the session lends (`wz-session-core`'s `rx-lent-only` and
// `wz-capi-coop`'s `tx-lend-only`, which they select), and the tokio engine refuses to be built beside those, so a build that names
// both is refused here by name. A capability only the tokio engine runs selects it, and is named
// on its own, so the program is told which feature to drop rather than which engine it pulled in.
// Gossip is the cooperative engine's (decision Q7): the tokio engine's library would link it and
// never start it, so that build is refused it by name.
#[cfg(all(
    feature = "gossip",
    not(any(feature = "os-host", feature = "os-zephyr"))
))]
compile_error!(
    "wz-capi-pico: `gossip` runs on the cooperative engine, \
     and this build names none (`os-host` or `os-zephyr`): drop it from the tokio engine's \
     library, or build the cooperative one"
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
     library is one without it, which no release library may become: name `host-std` beside it \
     to build a library with `std`, or drop the feature"
);
// The cooperative engine's serial lines are the host's ttys (`wz-runtime-posix`'s `serial`), which
// it opens on Linux and Android; a host without them, and a Zephyr image, whose UARTs no module
// opens yet, are refused by name rather than by the missing opener of `src/coop_host.rs`.
#[cfg(all(
    feature = "transport-link-serial",
    any(
        all(
            feature = "os-host",
            not(any(target_os = "linux", target_os = "android"))
        ),
        all(feature = "os-zephyr", not(feature = "os-host"))
    )
))]
compile_error!(
    "wz-capi-pico: `transport-link-serial` on the cooperative engine opens the host's ttys, \
     which `wz-runtime-posix` opens on Linux and Android only, and a Zephyr image has no serial \
     line in src/coop_host.rs: drop the feature from this library, or give that file the \
     target's serial lines"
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
     none: add `tls-mbedtls` (Mbed TLS, the cooperative engine) or `transport-link-tls` \
     (rustls, either engine), or drop `link-tls`"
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
// The cooperative engine's unixpipe links are the host's named FIFOs (`wz-runtime-posix`'s
// `unixpipe`), which it opens on Linux and Android. Another Unix host has named FIFOs no module
// opens yet, and a Zephyr image has none: both are refused by name rather than by the missing
// opener of `src/coop_host.rs`. A host with no named FIFO at all (Windows) is not refused: there
// the feature is inert, as upstream's unixpipe link compiles nothing off Unix
// (`io/zenoh-links/zenoh-link-unixpipe/src/lib.rs` @ `#[cfg(unix)]`) and the tokio engine's is
// built on Unix alone, so a `unixpipe/` endpoint is a scheme the build has no link for.
#[cfg(all(
    feature = "transport-link-unixpipe",
    any(
        all(
            feature = "os-host",
            unix,
            not(any(target_os = "linux", target_os = "android"))
        ),
        all(feature = "os-zephyr", not(feature = "os-host"))
    )
))]
compile_error!(
    "wz-capi-pico: `transport-link-unixpipe` on the cooperative engine opens the host's named \
     FIFOs, which `wz-runtime-posix` opens on Linux and Android only, and a Zephyr image has no \
     named FIFO in src/coop_host.rs: drop the feature from this library, or give that file the \
     target's FIFOs"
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
#[cfg(all(
    feature = "engine-tokio",
    any(feature = "os-host", feature = "os-zephyr")
))]
compile_error!(
    "wz-capi-pico: a library has one engine, and this build names `engine-tokio` beside a \
     cooperative one (`os-host` or `os-zephyr`): the default \
     features name `os-host`, so build the tokio engine's library with \
     `--no-default-features` and `engine-tokio` with its features (`wz_config.py \
     --build-cargo-args tokio` prints them), or the cooperative one without the tokio engine"
);

// A library is one of zenoh-pico's two threading arms, and a library of one thread starts no
// thread, where the tokio engine runs its sessions on threads of its own.
#[cfg(all(feature = "single-thread", feature = "multi-thread"))]
compile_error!(
    "wz-capi-pico: `single-thread` and `multi-thread` each name the threading arm the library is \
     the drop-in for; a build names one (the default features name `multi-thread`, so build the \
     single-threaded arm with `--no-default-features`)"
);
#[cfg(all(feature = "single-thread", feature = "engine-tokio"))]
compile_error!(
    "wz-capi-pico: `single-thread` is a library of one thread, and the tokio engine runs its \
     sessions on threads of its own: build the single-threaded arm on the cooperative engine \
     (`os-host` or `os-zephyr`)"
);

// A library is for one system: `os-host` a POSIX host's or Windows', `os-zephyr` a Zephyr
// image's.
#[cfg(all(feature = "os-host", feature = "os-zephyr"))]
compile_error!(
    "wz-capi-pico: `os-host` and `os-zephyr` each name the system the library is for; a build \
     names one"
);

// And the host it names is one whose layer this crate has: a POSIX host, or Windows on an MSVC
// target, whose C runtime the library links (`src/os/no_std_host.rs`); a GNU Windows target's
// runtime and unwinder are others, which no build has linked.
#[cfg(all(feature = "os-host", not(any(unix, all(windows, target_env = "msvc")))))]
compile_error!(
    "wz-capi-pico: `os-host` is the library for a POSIX host, or for Windows built for an MSVC \
     target (`x86_64-pc-windows-msvc` or `i686-pc-windows-msvc`)"
);

// The doors of the additional features hold their state behind a host's lock, and supervision
// polls on a host's thread: `wz-host-sync`'s beside `os-host`, or `std`'s beside `engine-tokio`. A
// build with neither has no lock for them, and is refused here by
// name.
#[cfg(all(
    not(feature = "engine-tokio"),
    not(feature = "os-host"),
    any(
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "e2e-supervision",
        feature = "instance-key",
        feature = "message-catalog",
        feature = "replay-cache"
    )
))]
compile_error!(
    "wz-capi-pico: the doors of the additional features need a host's lock and threads: `os-host`, \
     or `engine-tokio`"
);

// wz's own doors of the observation plane, the time base, the segment sender and the admin space
// keep process-wide state under a host's lock and read its clocks (`wz-host-sync`): the host's own
// calls beside `os-host`, or `std`'s beside `engine-tokio`. An image has neither, and is refused by name.
#[cfg(all(
    not(feature = "engine-tokio"),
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
     host's lock and clock: `os-host`, or `engine-tokio`"
);

// The advanced publisher and subscriber lock their cache and state and stamp from the wall clock:
// a host's, beside `os-host` or `engine-tokio`. An image has neither.
#[cfg(all(
    feature = "advanced",
    not(feature = "engine-tokio"),
    not(feature = "os-host")
))]
compile_error!(
    "wz-capi-pico: `advanced` needs a host's lock and wall clock: `os-host`, or \
     `engine-tokio`"
);

// `scout` asks each interface of a host by a socket of its own, and `multicast-transport` joins a
// group on a host's sockets (`wz-runtime-posix`), which a Zephyr image has none of; `peer` and
// `multicast-transport` bring `scout`. Beside `os-zephyr` alone it is refused by name, rather than
// by the host's paths the image lacks.
#[cfg(all(
    feature = "os-zephyr",
    feature = "scout",
    not(any(feature = "engine-tokio", feature = "os-host"))
))]
compile_error!(
    "wz-capi-pico: `scout`, which `peer` and `multicast-transport` bring, opens a host's \
     multicast sockets, and a Zephyr image has none: an image scouts with `scout-mcu`"
);

// `scout-mcu` is the cooperative engine's window over one datagram socket; the tokio engine scouts
// on the host's sockets, which is `scout`.
#[cfg(all(
    feature = "scout-mcu",
    feature = "engine-tokio",
    not(feature = "scout")
))]
compile_error!(
    "wz-capi-pico: the tokio engine scouts on the host's sockets: a build with it names `scout`, \
     and `scout-mcu` is the cooperative engine's window over one datagram socket"
);

pub mod abi;
// The doors of the additional features (end-to-end protection, stream supervision, instance keys, the
// replay cache, the message catalog) are a layer over this core that names it only through its C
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
    feature = "replay-cache"
))]
#[cfg(not(wz_additional_apart))]
pub mod additional;
#[cfg(feature = "admin-space")]
pub mod admin_space;
#[cfg(feature = "advanced")]
pub mod advanced;
#[cfg(feature = "advanced")]
mod advanced_block;
// The history doors: an advanced publisher's cache in bytes the program lends, and a clock one
// session's history stamps are read from (`zext.h`).
#[cfg(feature = "advanced")]
pub mod history_storage;
// A transport the program supplies, in place of the system's sockets: wz doors (`zext.h`) of the
// unstable surface, over the links of the program's stack of whichever engine the build has.
#[cfg(feature = "app-transport")]
pub mod app_transport;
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
// The conformance digest of this build (decision C15), handed out by `zext_conformance_digest`:
// a wz door (`zext.h`) in a build with `conformance-digest`, which the zenoh-pico preset leaves out.
#[cfg(feature = "conformance-digest")]
pub mod conformance;
// What the cooperative engine is given by the system the build runs on (the tokio engine brings
// its own runtime's).
#[cfg(not(feature = "engine-tokio"))]
mod coop_host;
pub mod revision;
// Which library a program runs on (`zext_version_info`), in every build, and with
// `capability-query` whether it was built with a capability (`zext_capability_present`).
pub mod version_info;
// pico implements the token only with both the unstable API and the query plane: its
// `vendor/zenoh-pico/src/api/api.c` @ `_Z_OWNED_FUNCTIONS_RC_IMPL(cancellation_token)` sits
// inside `#ifdef Z_FEATURE_UNSTABLE_API` and `#if Z_FEATURE_QUERY == 1`.
#[cfg(all(feature = "unstable-api", feature = "query"))]
pub mod cancellation;
pub mod codec;
pub mod config;
// The policies a config states for its session, from code and from a zenoh document: wz doors
// (`zext.h`) in a build with `config-policy`, which the zenoh-pico preset leaves out; without
// them the open runs a session under the build's policies and limits.
pub mod config_policy;
// The limits a config states for its session through a numbered key (`zext.h`): a session opens
// its tables at a few and a program that holds more names them before the open. The key's number
// is in every build; only one with `config-limits` reads it, and one without opens at the bound.
pub mod config_limits;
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
    feature = "message-payload"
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
// zenoh-pico's reading of an endpoint's text, for the cooperative engine's open and the link a
// group is reported by.
#[cfg(any(not(feature = "engine-tokio"), feature = "connectivity"))]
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
    feature = "replay-cache"
))]
pub mod ext_interface;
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
// The record a told get of the program's keeps in its place on the tokio engine; the cooperative
// engine's row of a get is all of it.
#[cfg(all(feature = "query", feature = "engine-tokio"))]
mod get_row;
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
#[cfg(any(feature = "app-transport", feature = "link-event-cause"))]
pub mod link_cause;
// Which end opened each link of a session and whether its declarations are synced: wz doors
// (`zext.h`) of the unstable surface, read beside pico's link through the session.
#[cfg(feature = "link-facts")]
pub mod link_facts;
#[cfg(any(feature = "connectivity", feature = "admin-space"))]
mod link_properties;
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
    all(
        feature = "query",
        any(feature = "get-options", feature = "get-to-peer")
    )
))]
mod link_slots;
// The table of a config that gives an entity declared with no set of links its set.
#[cfg(feature = "entity-link-table")]
pub mod link_table;
#[cfg(feature = "liveliness")]
pub mod liveliness;
pub mod locality;
pub mod matching;
mod object;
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
// The doors through which a program reserves the process pools itself and reads them: wz doors
// (`zext.h`) of the unstable surface.
#[cfg(feature = "object-pool")]
pub mod object_pool;
// The node at the far end of the link each sample, query and reply came over: wz doors
// (`zext.h`).
#[cfg(feature = "link-peer")]
pub mod link_peer;
// A session opened with its declarations and closed with them: wz doors (`zext.h`).
#[cfg(feature = "open-declared")]
pub mod open_declared;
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
// process: in every library without the tokio engine, and in one with it that has their doors.
#[cfg(wz_process_pools)]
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
// The replay cache, the publisher's ring and answer and the subscriber's asking and order: wz
// doors (`zext.h`) of the unstable surface, over the models of `wz-session-core`.
#[cfg(test)]
mod heap_refusal_tests;
mod refusal;
#[cfg(feature = "replay-cache")]
#[cfg(not(wz_additional_apart))]
pub mod replay_publisher;
#[cfg(feature = "replay-cache")]
#[cfg(not(wz_additional_apart))]
pub mod replay_subscriber;
#[cfg(any(feature = "query", feature = "queryable"))]
pub mod reply_keyexpr;
pub mod result;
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
#[cfg(not(feature = "engine-tokio"))]
mod callbacks;
mod session_ext;
// The place a session's handle lies in, and what stays in it once the handle is let go of.
mod session_place;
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
// a wz door (`zext.h`) of the multi-threaded arm, beside the step.
#[cfg(feature = "multi-thread")]
pub mod drive_mode;
// One step of a session the program runs on its own cycle, opened without its read task: a wz
// door (`zext.h`) of the multi-threaded arm, whose read task otherwise steps the session and
// needs none of it.
#[cfg(feature = "session-step")]
pub mod session_step;
// The tasks of a session, run on threads the program makes: wz doors (`zext.h`) of the
// multi-threaded arm, beside the step.
#[cfg(feature = "session-step")]
pub mod session_task;
// A hold of every link's transmit admission kept across the program's calls: a test door of wz
// (`zext_testing.h`), exported only by a build with the test doors, which no release has.
#[cfg(feature = "testing-doors")]
pub mod transmit_hold;
// The simulated world behind this ABI: sessions over a transport the program supplies, stepped
// from the test's thread, for the tests of a listener's faces (`connectivity::history_tests`).
#[cfg(all(
    test,
    not(feature = "engine-tokio"),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity"
))]
mod sim_world;
// The structs the doors write into memory the program sized: each starts with its size. Every
// build has one such door, `zext_version_info`.
mod sized;
// The structs the doors read from memory the program sized: each starts with its size.
#[cfg(any(
    feature = "advanced",
    feature = "app-transport",
    feature = "publication-options",
    feature = "publisher-settings",
    feature = "key-set-closed",
    feature = "link-event-cause",
    feature = "placed-channels",
    feature = "link-settings",
    feature = "time-base",
    feature = "segment-sender",
    feature = "publish-retry",
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors",
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event",
    feature = "open-declared",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-payload",
            feature = "replay-cache"
        )
    )
))]
mod sized_in;
// The options structs of the doors: the defaults written into one the program sized.
#[cfg(any(
    feature = "advanced",
    feature = "placed-channels",
    feature = "link-settings",
    feature = "segment-sender",
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors",
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event",
    feature = "publication-options",
    feature = "publish-retry",
    feature = "open-declared",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-payload",
            feature = "replay-cache"
        )
    )
))]
mod sized_options;
#[cfg(feature = "resource-snapshot")]
pub mod snapshot;
// Reception supervision per stream: wz doors (`zext.h`) of the unstable surface, over the
// supervisor of `wz-session-core`.
#[cfg(feature = "e2e-supervision")]
#[cfg(not(wz_additional_apart))]
pub mod stream_supervision;
pub mod string_array;
#[cfg(feature = "supervision")]
pub mod supervision;
// pico's multi-threaded arm's host surface: mutex, condvar and task.
#[cfg(feature = "multi-thread")]
pub mod sync;
// A time base the program supplies, which the timers of a session run on in place of the system's
// clock: wz doors (`zext.h`) of the unstable surface, over the time base of `wz-node-time`, for
// whichever engine the build has.
#[cfg(feature = "time-base")]
pub mod time_base;
// Where a liveliness token stands with the peers of its links: a wz door (`zext.h`) of the
// unstable surface, a family of its own apart from the doors that state a set.
#[cfg(feature = "token-state")]
pub mod token_state;
// The memory the TLS library's arena lies in, which the program may place before the library
// starts: wz doors (`zext.h`) of the unstable surface, over `wz-capi-coop`'s `tls`.
#[cfg(feature = "tls-mbedtls")]
pub mod tls_memory;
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
    feature = "engine-tokio",
    feature = "tls-mbedtls",
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "device-requires"
))]
mod tls_config;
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
#[cfg(any(feature = "query", feature = "queryable"))]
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
// package's own headers with the compiler of each width it ships
// (`scripts/lib/pico_windows_package.py`).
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
            == if cfg!(feature = "local-queryable") {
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
            "z_owned_closure_query_t" => size_of::<crate::query::z_owned_closure_query_t>(),
            "z_owned_queryable_t" => size_of::<crate::query::z_owned_queryable_t>(),
            "z_owned_querier_t" => size_of::<crate::querier::z_owned_querier_t>(),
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
        for (name, words) in pins("WZ_PIN_WORDS(") {
            let words: usize = words.trim().parse().expect("a pin states a count of words");
            let bytes = rust_bytes(name.trim()).unwrap_or_else(|| panic!("{name} names no type"));
            assert_eq!(bytes % WORD, 0, "{name} is a whole number of words");
            assert_eq!(bytes / WORD, words, "{name}");
            checked += 1;
        }
        assert_eq!(checked, 10, "every pin of the file was read");
    }

    #[test]
    fn an_element_pinned_by_its_handle_holds_the_handle_first() {
        let named: Vec<&str> = pins("WZ_PIN_HANDLE(").map(|(name, _)| name).collect();
        assert_eq!(named, ["z_owned_sample_t", "z_owned_query_t"]);
        assert_eq!(offset_of!(crate::pubsub::z_owned_sample_t, handle), 0);
        assert_eq!(offset_of!(crate::query::z_owned_query_t, handle), 0);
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
        feature = "replay-cache"
    )
))]
mod additional_view_tests;
