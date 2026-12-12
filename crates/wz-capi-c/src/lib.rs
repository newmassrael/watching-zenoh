// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` — a zenoh-c-compatible C ABI over the wz AP session.
//!
//! ## What "drop-in" means here, and how it is checked
//!
//! A program written for zenoh-c, compiled against UPSTREAM's unmodified
//! `zenoh.h`, links this cdylib and runs. Nothing in this crate ships a header;
//! zenoh-c's is cbindgen OUTPUT, so it IS the ABI, and a wz-authored header would
//! make the claim untestable by construction. (Its sibling `wz-capi-pico` shipped
//! its own header in R1 and deferred the exact layout match — a route this crate
//! deliberately does not take.)
//!
//! Two things are therefore checked by artifacts wz does not own:
//!
//! - the C compiler and linker, against upstream's header and an upstream
//!   PROGRAM;
//! - the real `libzenohc.so`, as a REFERENCE arm — the same binary, linked
//!   against upstream's implementation, must behave the same.
//!
//! The reference arm is what this crate has and its sibling does not. Upstream's
//! examples establish that the program is REPRESENTATIVE (it calls what a real
//! program calls, not what wz happens to export); the reference arm establishes
//! that wz's answers are EQUIVALENT, which linking alone cannot show.
//!
//! ## Slice 1
//!
//! The scope is an upstream PROGRAM, not a symbol list: `examples/z_put.c` links
//! and runs. The 12 symbols it needs were measured with `nm -u`, and that
//! distinction earned its keep immediately — a list drafted by hand beforehand
//! had four symbols zenoh-c never calls and was missing three it does, including
//! [`zc_init_log_from_env_or`](log::zc_init_log_from_env_or), which nothing about
//! implementing a put would suggest.
//!
//! Of the 29 upstream examples, 22 compile against this installation's header
//! (the other 7 need `Z_FEATURE_SHARED_MEMORY` / unstable APIs the installed
//! `libzenohc.so` was not built with — a property of the oracle build, not of
//! wz), and their union is 156 distinct symbols. This slice implements the
//! smallest complete one. The lane REPORTS the ratio every run, so partial
//! coverage stays visible rather than implied.
//!
//! ## The session model is shared, not copied
//!
//! Everything below the ABI — the face registry, the declaration SSOT replayed
//! per face, the drive thread and its race-free close — is
//! `wz_capi_core`, the same code the zenoh-pico ABI runs on. Two
//! ABIs, one model; see that crate's docs for why duplicating it was the worse
//! option.

// zenoh-c's type names are snake_case (`z_sample_kind_t`,
// `z_closure_sample_callback_t`); reproducing the ABI names VERBATIM is the
// whole claim of this crate, so the camel-case convention does not apply to its
// surface. Its sibling `wz-capi-pico` carries the same allow for the same
// reason. Until R311y500 the crate compiled without it by accident — every
// snake_case name it had came out of `define_opaque!`, and the lint does not
// fire on macro-generated identifiers — so this is not a relaxation of what was
// being enforced.
#![allow(non_camel_case_types)]

// A session runs on an engine (docs/design/tokio-engine-exit.md, T3), so a build that names
// neither has no `z_open` to give; it is refused here, by name, rather than by the unresolved
// crates of the engine the doors would have reached.
#[cfg(not(any(feature = "engine-tokio", feature = "os-host")))]
compile_error!(
    "wz-capi-c: a build needs an engine to run its sessions: `engine-tokio` for the session on \
     its own threads and runtime, `os-host` for the one the program's calls step on its host"
);
// A library has one engine (docs/c-abi-engine-and-memory.md, E1 and E3).
#[cfg(all(feature = "engine-tokio", feature = "os-host"))]
compile_error!(
    "wz-capi-c: a build has one engine, and this one names both `engine-tokio` and `os-host`"
);
// The tokio engine is the router node's until the router's swap (docs/design/tokio-engine-exit.md,
// T6): a client or a peer runs on the cooperative engine, as `deploy/wz-config.toml`'s `[engine]`
// chooses it, so a tokio build without the node is one nothing ships.
#[cfg(all(feature = "engine-tokio", not(feature = "router-node")))]
compile_error!(
    "wz-capi-c: `engine-tokio` runs the router node (`router-node`) alone; a client or a peer \
     runs on the cooperative engine (`os-host`)"
);
// The cooperative engine's `serial/` links open the host's serial lines, which `wz-runtime-posix`
// opens as ttys on Linux, Android and macOS and as COM ports on Windows
// (`wz_capi_coop::host_serial`); on another host of that crate (QNX Neutrino, which it has no
// line opener for) the build is refused by name rather than by the missing opener of
// `src/session/coop_engine.rs`.
#[cfg(all(
    feature = "transport_serial",
    feature = "os-host",
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))
))]
compile_error!(
    "wz-capi-c: `transport_serial` on the cooperative engine (`os-host`) opens the host's serial \
     lines, which `wz-runtime-posix` opens on Linux, Android, macOS and Windows only: drop the \
     feature from this library, or build the tokio engine's"
);
// Its `unixpipe/` links open the host's named FIFOs, on Linux, Android and macOS
// (`wz_capi_coop::host_unixpipe`). Another Unix host is refused by name; on a host with no named
// FIFO (Windows) the feature is inert, as upstream's unixpipe link is
// (`io/zenoh-links/zenoh-link-unixpipe/src/lib.rs` @ `#[cfg(unix)]`).
#[cfg(all(
    feature = "transport_unixpipe",
    feature = "os-host",
    unix,
    not(any(target_os = "linux", target_os = "android", target_os = "macos"))
))]
compile_error!(
    "wz-capi-c: `transport_unixpipe` on the cooperative engine (`os-host`) opens the host's \
     named FIFOs, which `wz-runtime-posix` opens on Linux, Android and macOS only: drop the \
     feature from this library, or build the tokio engine's"
);
// The policies over a TLS link's certificate material are read only where a tls/ or quic/ link
// is: a build that names them with neither would let a document select a value nothing reads.
#[cfg(all(
    any(feature = "tls-material-at-link", feature = "tls-empty-roots-refused"),
    not(any(feature = "transport_tls", feature = "transport_quic"))
))]
compile_error!(
    "wz-capi-c: `tls-material-at-link` and `tls-empty-roots-refused` are what a TLS link \
     provides, and this build names none: add `transport_tls` or `transport_quic`, or drop them"
);

// The program's transport, the application's drive and its step run on the cooperative engine
// alone: the tokio engine's runtime holds its sockets and threads to itself, so a build of either
// door set on it is refused here, by name, rather than by doors it would carry out otherwise than
// they state (`deploy/wz-config.toml`, `coop_only_abis`).
#[cfg(all(feature = "app-transport", feature = "engine-tokio"))]
compile_error!(
    "wz-capi-c: `app-transport` opens sessions over the program's transport on the cooperative \
     engine (`os-host`) alone; the tokio engine (`engine-tokio`) does not carry it"
);
#[cfg(all(feature = "reassembly-router", feature = "engine-tokio"))]
compile_error!(
    "wz-capi-c: `reassembly-router` chooses the cooperative engine's (`os-host`) reassembly stage; \
     the tokio engine (`engine-tokio`) rejoins its links' messages in a Router of its own"
);
#[cfg(all(feature = "config-drive", feature = "engine-tokio"))]
compile_error!(
    "wz-capi-c: `config-drive` lets the application drive a session on the cooperative engine \
     (`os-host`) alone; the tokio engine (`engine-tokio`) drives its sessions on its runtime"
);
#[cfg(all(feature = "session-step", feature = "engine-tokio"))]
compile_error!(
    "wz-capi-c: `session-step` steps a session on the cooperative engine (`os-host`) alone; the \
     tokio engine (`engine-tokio`) runs its sessions on threads of its own, with no step to make"
);

pub mod abi;
// WHERE each footprint in `abi` comes from, as data rather than as a comment.
// Separate module because the two answer different questions and rot at
// different rates: `abi` is the layout, this is its provenance, and only the
// latter is checked against upstream's own declaration of the correspondence.
pub mod abi_origin;
// The conformance digest of this build (decision C15), handed out by
// `wz_capi_c_conformance_digest`.
pub mod conformance;
// The `ze_advanced_*` plane is `#if defined(Z_FEATURE_UNSTABLE_API)` in
// upstream's header, so it exists on the unstable arms and nowhere else. The
// `cfg` mirrors upstream's `#if` rather than exporting symbols a program
// compiled against the no-unstable header could never name — and it is what
// makes the layout table's unstable half measurable, since on that arm there is
// no upstream size to compare against.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
pub mod advanced;
// The hosts of an advanced publisher on a C session and on a node: private, because what they
// serve is `advanced`'s one entry point.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
mod advanced_plane;
pub mod bytes;
// R2257 — MEASURED, not assumed: upstream's `nounstable` build defines no
// `z_cancellation_token_*` symbol at all, so exporting this family
// unconditionally puts wz ABOVE the reference on that arm and
// `wz_exports_nothing_the_reference_does_not` reds with nine extras. The plane
// is UNSTABLE-gated upstream and is gated the same way here.
// R2257 — MEASURED, not assumed: upstream's `nounstable` build defines no
// `z_cancellation_token_*` symbol at all, so exporting this family
// unconditionally puts wz ABOVE the reference on that arm and
// `wz_exports_nothing_the_reference_does_not` reds with nine extras. The plane
// is UNSTABLE-gated upstream and is gated the same way here.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub mod cancellation;
// The configuration doors read a document with no engine in them (`wz-open-plan`), so every build
// has them, whichever engine its sessions run on.
pub mod config;
// R2300 (open-debt item 631) — EMITTING a stock-zenoh config and JUDGING one.
// A wz-own surface rather than a drop-in one, so it carries no
// `zenoh-c-no-unstable-api` gate: upstream has no validator at all, and gating
// wz's own doors on an upstream capability flag would key them to a question
// about zenoh-c that has no bearing on whether they work. It is wz's own
// capability instead (`config-verdict`, on by default): the emitter and the
// validators are reached through these doors alone, so a build that names its
// features, a client above all, leaves them out.
#[cfg(feature = "config-verdict")]
pub mod config_verdict;
// The same verdicts as ROWS (variant, node, key path, endpoint) read
// column by column from an owned handle, for a caller that attaches a reason to
// the config field it is about. Gated as `config_verdict` is.
#[cfg(feature = "config-verdict")]
pub mod config_verdict_rows;
// What a config's access control decides for a list of messages, with the rule that decided each.
// It reads the config as the verdict doors do and answers refusals in their rows, so it needs both
// `config-verdict` and the access control's compile (`interceptors`).
#[cfg(all(feature = "config-verdict", feature = "interceptors"))]
pub mod acl_verdict;
// The four sets of doors of the observation plane, under wz's own `wz_capi_c_` prefix: wz has
// them and zenoh-c has not, so they carry no upstream gate (`zenoh-c-no-unstable-api` is a
// question about zenoh-c), and each has a feature of its own that is off, as the reference build
// is. What they do is `wz-capi-port`'s; these are the names and the result codes of this ABI.
#[cfg(feature = "clock-source")]
pub mod clock_source;
pub mod encoding;
#[cfg(feature = "event-ring")]
pub mod event_log;
// `z_entity_global_id_t`, which the advanced plane and the plain entities (publisher, subscriber,
// queryable, querier, source info) all report: unstable upstream, and not the advanced plane's.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub mod entity;
// The SENDING side of an end-to-end protected message: an owned sender that
// keeps the message's counter and writes it into every frame it builds. A wz-own
// surface like `config_verdict`, so not gated by the upstream axes for the same reason: upstream
// has nothing of the kind to be a drop-in for. It has a switch of its own, on by default, because
// it is the one door set that links the frame writer of `wz-capture`.
#[cfg(feature = "e2e-sender")]
pub mod e2e_sender;
// R2259 (open-debt item 593) — the LINK and TRANSPORT event planes. Gated for
// the reason `cancellation` above is, and measured the same way: upstream's
// `nounstable` and `nounstable-shm` oracles define ZERO of these ninety-two
// symbols, so exporting them unconditionally would put wz above its reference.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub mod events;
mod ffi;
#[cfg(feature = "query")]
pub mod get;
mod loan_at;
// The tables of the doors that hand a name to C, each of which is a non-default capability.
#[cfg(any(
    feature = "layout-doors",
    feature = "config-verdict",
    feature = "config-surface"
))]
mod nul_names;
// R2932 — zenoh-ext's group membership, under wz's own `wz_capi_c_` prefix
// (upstream zenoh-c has no group surface to be a drop-in for; the module doc
// states the naming rule). On the unstable arm only, because zenoh-ext's
// `Group` is `#[zenoh_macros::unstable]` upstream, which is the arm every
// `ze_` door this crate exports sits behind.
#[cfg(all(feature = "group", not(feature = "zenoh-c-no-unstable-api")))]
pub mod group;
pub mod handlers;
pub mod keyexpr;
// A node's lifecycle verbs from a client: the key a verb is asked by and the answer read back. A
// wz-own door upstream has no counterpart of, so it is a capability that is off by default, as the
// observation plane is (`lifecycle-doors`): a build that names it pays for it, and no other does.
#[cfg(feature = "lifecycle-doors")]
pub mod lifecycle;
// The layout report: this build's footprint of each zenoh-c type it lays out, with its name, for the
// gates that hold the types to upstream's. A wz-own door upstream has no counterpart of, so it is a
// capability that is off by default, as `lifecycle-doors` is (`layout-doors`).
#[cfg(feature = "layout-doors")]
pub mod layout;
// The config surface: which keys of a stock zenoh config this build honours, and what it does with
// one asked by name, for the tools that classify a document or compare two builds. A wz-own door
// upstream has no counterpart of, so it is a capability that is off by default, as `layout-doors`
// is (`config-surface`).
#[cfg(feature = "config-surface")]
pub mod config_surface;
// The SENDING side of a declared segment profile: one message cut into the pieces the profile's
// header describes, put on a publisher or handed to a callback. A wz-own door upstream has no
// counterpart of, so it is a capability that is off by default, as `lifecycle-doors` is.
#[cfg(feature = "segment-sender")]
pub mod segment_sender;
// A subscriber whose callback runs off the receive path, behind a bounded delivery lane. A wz-own
// door upstream has no counterpart of, so it is a capability that is off by default, as
// `segment-sender` is.
#[cfg(feature = "rx-callback-offload")]
pub mod offload;
// The identity a client presents over TLS, made on the computer it runs on by the contract of a
// declared node's `--make-identity`. A wz-own door, behind `identity-make` (the maker links a
// certificate writer a TLS build given its identity does not need); unix only, which the module
// states of itself, since the key is its owner's alone by its file mode.
#[cfg(feature = "identity-make")]
pub mod identity;
// What one message may weigh, asked before it is sent. A wz-own door like
// `config_verdict`, so under no capability for the same reason: upstream reports no limit. Each
// engine's session answers it.
pub mod limits;
#[cfg(feature = "liveliness")]
pub mod liveliness;
pub mod log;
pub mod matching;
pub mod platform;
pub mod publisher;
pub mod put;
#[cfg(feature = "query")]
pub mod querier;
#[cfg(feature = "queryable")]
pub mod query;
#[cfg(feature = "resource-snapshot")]
pub mod snapshot;
#[cfg(feature = "supervision")]
pub mod supervision;
// The rule the answering end of a query applies to the key of a reply before it queues one; the
// requesting end is the engine's row of the get.
#[cfg(feature = "queryable")]
pub(crate) mod reply_keyexpr;
pub mod result;
pub mod sample;
#[cfg(feature = "scout")]
pub mod scout;
pub mod serde;
pub mod session;
// The SHM provider / buffer plane is
// `#if (defined(Z_FEATURE_SHARED_MEMORY) && defined(Z_FEATURE_UNSTABLE_API))`
// upstream, so it carries the same two-feature gate. On any other arm its
// symbols would name types no header declares.
// The merge `zenoh_ext`'s querying subscriber makes between its queries' replies and
// the live samples that arrive meanwhile. Carries the same gate, for the same reason.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    not(feature = "zenoh-c-no-unstable-api")
))]
mod fetching;
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub mod shm;
pub mod slice;
// R311y563 — the zenoh-c `source_info` owned family (§5.27): the
// `z_owned_source_info_t` / loaned / moved trio plus its seven functions, and
// what the six option structs' `source_info` fields were waiting on.
//
// UNSTABLE-gated, because upstream gates every one of them: the option fields
// sit behind `#if defined(Z_FEATURE_UNSTABLE_API)` and so do
// `z_source_info_new` / `_id` / `_sn` / `_loan` / `_drop` /
// `z_internal_source_info_*` / `z_sample_source_info`
// (`zenoh_commons.h:4410, 5189-5223`). The y536 rule — a symbol's cfg is the
// OR of every arm that uses it — read forwards: every user here is gated, so
// the module is.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub mod source_info;
// What a call states beyond the zenoh-c options (links, retry, all-or-none, a target node), as the
// carriers the bodies shared by the `z_*` functions and the `switch_doors` doors take. Under no capability:
// the `z_*` functions pass the carrier that states nothing.
pub(crate) mod statement;
pub mod string;
pub mod string_array;
pub mod sub;
// The wz-only statements the zenoh-c option structs have no field for, as `wz_capi_c_*_ext` doors:
// the links an entity may use, a publish's retry and all-or-none form, a query's target node. A
// wz-own door set upstream has no counterpart of, off by default (`switch-doors`).
#[cfg(feature = "switch-doors")]
pub mod switch_doors;
pub mod sync;
// R311y568 — the THREAD family (`z_owned_task_t` and its four operations), the
// last of upstream's C-shaped concurrency helpers this crate did not export.
// Its mutex and condvar siblings are [`crate::sync`].
pub mod task;
// A time base the program supplies, which the timers of a session opened from a config naming it
// run on (`wz_capi_c_time_base_*`). A wz-own door set upstream has no counterpart of, off by
// default.
#[cfg(feature = "time-base")]
pub mod time_base;
pub mod timestamp;
// A transport the program supplies in place of the system's sockets (`wz_capi_c_transport_*`,
// `wz_capi_c_config_transport`), the pico ABI's `zext_transport_*` under this ABI's names. A
// wz-own door set upstream has no counterpart of, off by default.
#[cfg(feature = "app-transport")]
pub mod app_transport;
// How a session is driven, by its read task or by the application on the thread that opened it
// (`wz_capi_c_config_drive`), the pico ABI's `zext_config_set_drive`. wz's own, off by default.
#[cfg(feature = "config-drive")]
pub mod drive_mode;
// One step of a session on the program's thread (`wz_capi_c_session_step`), the pico ABI's
// `zext_session_step`. wz's own, off by default.
#[cfg(feature = "session-step")]
pub mod session_step;
// The simulated world of the unit tests: sessions over a transport the program supplies, driven by
// the application and stepped from the test's thread. A build without `peer` has no listener for
// its turns to step a session to: its tests open a session alone and read the open's refusal.
#[cfg_attr(not(feature = "peer"), allow(dead_code))]
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "config-drive",
    feature = "session-step"
))]
mod sim_world;
// The program's own size of a struct it hands a door or has one fill.
#[cfg(any(feature = "app-transport", feature = "session-step"))]
mod sized;
// R311y573 — zenoh-ext's DEPRECATED standalone families
// (`ze_publication_cache` / `ze_querying_subscriber`). Upstream declares BOTH
// behind `#if defined(Z_FEATURE_UNSTABLE_API)` (`zenoh_commons.h:6083,6101,
// 6120,6350-6371,6400-6435,6727-6737`) and a build without that axis exports
// neither, so this module carries the same gate. Without it wz would OVER-export 18
// symbols on the no-unstable arm — the direction R311y570's reverse census
// exists to catch, and the y536 rule read forwards: every user of the option
// structs' unstable fields is gated, so the module is.
// Both are made of this crate's own doors, so they are built on either engine.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub mod zenoh_ext;
pub mod zid;
