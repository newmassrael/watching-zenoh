// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! wz-session-core — runtime-agnostic Session + SessionLinkActions
//! + helper surface.
//!
//! R311di-1 lands the empty crate skeleton; the production surface
//! moves in incrementally from `wz-runtime-tokio::{session,
//! session_glue, observer, declare, pubsub, query, reply, sample,
//! locality, keyexpr_canon}` over subsequent sub-rounds (R311di-2+).
//! See `crates/wz-session-core/Cargo.toml` for the per-crate
//! rationale and the `wz-runtime-tokio` retained boundary (Lua
//! bindings + `SessionLinkActions::new` concrete TokioRuntime
//! constructor stay in the AP crate).

#![no_std]
#![cfg_attr(not(feature = "alloc"), allow(unused_extern_crates))]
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

// Decision D2 of docs/session-lifecycle-intent.md: a lifecycle verb is accepted
// only from a peer whose key a secure channel proved, so a build with no such
// channel has no peer it could accept one from. It fails here, closed, rather
// than carrying a destructive verb that every caller is refused.
#[cfg(all(feature = "session-close-ingress", not(feature = "secure-channel")))]
compile_error!(
    "wz-session-core: `session-close-ingress` (the session lifecycle verbs) needs \
     `secure-channel`, a link that proves its peer's key inside a protected channel \
     (decision D2 of docs/session-lifecycle-intent.md). On AP enable \
     `transport-link-tls` or `transport-link-quic`; on the fixed-memory profile the \
     channel is `wz-tls-mbedtls`, which states `secure-channel` itself."
);

// `resource-snapshot` spaces the received messages with `interval_meter`, whose counts are 64-bit
// atomics: a target with none needs the `no_std` feature to bring `portable-atomic`. Refused here,
// naming the cause, rather than as a missing module in `session_actions`.
#[cfg(all(
    feature = "resource-snapshot",
    not(any(target_has_atomic = "64", feature = "no_std"))
))]
compile_error!(
    "wz-session-core: `resource-snapshot` counts message intervals in 64-bit atomics. This \
     target has none, so enable `no_std` as well, which brings `portable-atomic`."
);

// `storage-profile` compiles the session tier's modules, whose items are made of one of the
// two profiles' storage; with neither, they name types no profile defines and the build fails
// deep inside them. A feature that needs the tier (`peer-row-pools`, `egress-qos-overwrite`,
// a dependent's verbs) names `storage-profile` and leaves the profile to the image, so a build
// that chose none is refused here, by name.
#[cfg(all(
    feature = "storage-profile",
    not(any(feature = "alloc", feature = "session-slot"))
))]
compile_error!(
    "wz-session-core: `storage-profile` (asked for by a feature that needs the session tier) \
     selects no storage profile by itself. Enable `alloc` for the heap profile or \
     `session-slot` for the per-session slot profile."
);

// The `alloc` crate is linked by the heap profile (`alloc`) and by nothing else. The
// per-session slot profile (`session-slot` without `alloc`) compiles the session
// machinery against fixed storage and links NO allocator: a `Vec`, a `String` or a
// `Box` named by code that profile compiles is refused here, by the compiler, and is
// not left for the image's link to find. A unit test links std (below), so the test build of
// that profile has the allocator anyway and its tests name `alloc` as every other build's do;
// the library of that profile is the build without `test`, which still refuses it (Layer G and
// the no-default-features clippy of this crate build exactly that).
#[cfg(any(feature = "alloc", test))]
extern crate alloc;

// R311ds — host-run unit tests use std (Arc + Mutex capture cells for
// the `Box<dyn FnMut + Send>` callback fan-out tests). The production
// artifact stays strictly `#![no_std]`: `#[cfg(test)]` code is never
// compiled into it (and the Layer G MCU cross-compile, which excludes
// test code, independently proves the no_std footing). Mirrors the
// established wz-codecs sibling-crate convention
// (`wz-codecs/src/lib.rs` `#[cfg(test)] extern crate std;`).
//
// R311y205 (transport-multilink IMPL-2b-iii) — the AP-only `transport-multilink`
// feature ALSO links std: the aggregation link set is a
// `std::sync::Mutex<Vec<R::Shared<LinkState>>>` (session_actions.rs). Unlike the
// runtime `R::Mutex<T>` GAT — whose `where T: Send` naming-bound is unprovable
// for the opaque `R::Shared<_>` element in generic-`R` code — `std::sync::Mutex<T>`
// carries no naming-bound, so the field is well-formed for every `R` while
// still being `Send + Sync` on the only runtime that ever enables this feature
// (the std `TokioRuntime`; `R::Shared = Arc`). The feature is rsa-gated (std) and
// AP-only, so it is NEVER built on a bare-metal target — every MCU / default
// build stays strictly `#![no_std]`, and the Layer G cross-compile (feature-off)
// proves it.
//
// R3124 — and `rx-shared-bytes`, for the same reason and with the same bound: it is enabled
// by the std `TokioRuntime` crate alone (`wz-runtime-tokio/Cargo.toml`), and a payload of
// several slices that stay apart (`link.rs` @ `struct SlicedStorage {`) joins them once, the
// first time a reader asks for one run, behind a `std::sync::OnceLock`.
//
// And in a debug build wherever a panic unwinds (`panic = "unwind"`), which only `std`'s unwinder
// does: an arrival dropped as a panic unwinds asks `std` whether one is before its debug assertion,
// so as not to panic a second time (`reply_stage.rs` @
// `impl<F: RequestFinals + ?Sized> Drop for Arrival<'_, F> {`). A release build asserts nothing,
// and an image that aborts on panic unwinds nothing: neither links `std` for it.
#[cfg(any(
    test,
    all(debug_assertions, panic = "unwind"),
    feature = "transport-multilink",
    feature = "rx-shared-bytes"
))]
extern crate std;

// The declarations a peer sends, built apart from the session's writer so that a test holds the
// writer to a second source, under the short name every test reads them by.
#[cfg(test)]
extern crate wz_session_core_test_support as fx;

// R311y211 (reconnect×multilink coherence slice-1) — the y205
// `transport-multilink` × `session-reconnect` `compile_error!` XOR is REMOVED.
// The single real hazard it guarded — `reset_for_reopen` (gated
// `session-reconnect`, session_actions.rs) zeroing the SHARED `SessionCore`
// `rx_sn` / `outbound_frame_sn`, which in a live aggregate would corrupt the
// surviving link's per-channel SN gate — is now a RUNTIME invariant inside
// `reset_for_reopen`: when `transport-multilink` is also compiled the shared-
// core reset is skipped while `live_link_count() > 0` (a survivor must keep
// its SN mid-stream). The coherent whole-collapse is a fresh-core rebuild (the
// accept loop drops the aggregate at `remaining == 0`, so the next dial is a
// fresh primary), and a partial loss survives via `del_link`, not a reset — so
// the two features compose. See `SessionLinkActions::reset_for_reopen`.

// R311lt — re-export the wz-codecs transport-MID constants so runtime crates
// that drive a loop's raw-byte MID classification (the AP `multicast_glue`
// loop, the MCU `wz-session-lwip::multicast_drive` loop) reach them through the
// session SSOT instead of taking a direct `wz-codecs` dependency.
pub use wz_codecs::wire_const;

// The package this build links in the slot's place, or the slot's own build of none, is one this
// face takes (docs/design/package-extension-points.md, section 6): a crate that reads the slot asks
// it for itself, since a build may reach this one and no other that does.
const _: () = wz_package_face::accept::<wz_package_slot::Selected>();

/// The face a package implements, as the crates that build on this one name it: a test of theirs
/// states a package of its own through it.
pub use wz_package_face as package_face;

// The node role type owned by the codec layer, re-exported here because the
// `SessionInitParams` / `MulticastParams` `whatami` fields are now this type —
// callers of those param bundles name the role from this crate's surface.
pub use wz_codecs::whatami::WhatAmI;

// The session core's diagnostics, compiled in with the `log` feature and out without it
// (`diag_error!`, `diag_warn!`, `diag_info!`, `diag_debug!`).
pub mod diag;

// The messages of a peer a session drops and goes on, and how often its log says so.
pub mod dropped;

// R221 — zenoh keyexpr structural canonicalization mirror.
//
// R311gb (Track 2 no-alloc gating) — un-gated from `alloc`: the
// canon core (`canonize_keyexpr` +
// the per-chunk state machine) now backs its two output buffers onto
// `bounded::BoundedString` / `bounded::BoundedVec`, so registry
// pattern canonicalization exists on the MCU no-heap profile.
pub mod keyexpr_canon;

// The keyexpr wildcard matcher (`keyexpr_matches`, `keyexpr_intersects`, `keyexpr_includes`),
// a crate of its own beneath this one: it reads no build configuration, so a crate that needs
// keys alone compiles it without this crate, whose policies and limits come from the build's
// environment. Its storage backing is this crate's profile (`bounded::ENFORCES_CAPACITY`).
pub use wz_keyexpr_match as keyexpr_match;

// Ungated keyexpr non-wild-prefix SSOT (the `NonWildKeyExpr` newtype +
// `strip_nonwild_prefix`, the wz port
// of zenoh `keyexpr::strip_nonwild_prefix`). The shared chunk-walk core behind
// §5.24 storage strip-prefix (`storage_strip_prefix`) and §5.21
// routing-namespace (`namespace`); both consumer features select
// `keyexpr-prefix` so the core compiles exactly where a consumer needs it.
// The borrowed core (`NonWildKeyExpr` + `strip_nonwild_prefix`) is no-alloc;
// the owned `OwnedNonWildKeyExpr` namespace value is `alloc`-gated.
#[cfg(feature = "keyexpr-prefix")]
pub mod keyexpr_prefix;

// §5.21 routing-namespace — the per-participant keyexpr namespace prefix/strip
// decorator (`namespace::apply_egress` + the stateful
// `namespace::NamespaceIngress`), the wz mirror of zenoh's
// `net/routing/namespace.rs` `Namespace` / `ENamespace` `Primitives` pair.
#[cfg(feature = "routing-namespace")]
pub mod namespace;

// What the walk of a frame read in place asks of each record before it is lent: a namespace's
// strip and a group member's declarations.
#[cfg(all(
    feature = "codec-frame",
    any(feature = "routing-namespace", feature = "multicast-declarations")
))]
pub mod lent_ingress;

// Capacity-generic backing store (`BoundedVec<T, N>`) for the
// application-layer registries: `alloc::Vec` on the AP profile,
// `heapless::Vec<T, N>` on the MCU no-heap profile (§2.3 / §2.4).
// Unconditional — the type exists in every profile so registry code
// names one backing-agnostic container regardless of the `alloc`
// feature. First step of the session-core no-alloc gating: provides
// the seam the 25 currently alloc-gated modules migrate onto.
pub mod bounded;
// A value held by a count of its holders, whose making a full heap refuses.
#[cfg(feature = "alloc")]
pub use wz_heap::kept;

// The key arena of a session: one span of its arena that the rows of its tables keep their keys
// in, each row a [`key_arena::KeyRef`] of a few words rather than a buffer of the longest key.
// Unconditional, like [`bounded`].
pub mod key_arena;

// The hash a text is placed by, one body for every table of texts.
mod text_hash;

// The hash a reply refused is known by as it is made again.
#[cfg(feature = "storage-profile")]
mod sip_hash;

// The key an object outside the session's lock keeps (a block of the key arena, or a copy of its
// own), and the one door an engine offers it for holding, sharing and letting go of a block.
#[cfg(feature = "alloc")]
pub mod held_key;

// The column of the on-use storage policy ([`bounded::OnUse`]): a sequence's rows taken from the
// allocator at its first value, all at once. Gated on `alloc`, whose allocator it takes them from.
#[cfg(feature = "alloc")]
pub mod on_use;

// The unit tests' allocator, which refuses every allocation of a thread that asks it to: how a
// test reaches the arm a table of the on-use policy takes when the allocator refuses its rows.
// Built where that policy is.
#[cfg(all(test, feature = "alloc"))]
mod test_heap;

// The pools of rows the faces of a session share: a slab of rows of one kind lent from the
// session's arena once, each table that keeps its rows there a list of the rows it holds
// ([`row_pool::PooledRows`]). Unconditional, like [`bounded`], whose lent policy keeps a peer's
// tables in them in a build with `peer-row-pools`; a build without it links none of it.
pub mod row_pool;

// The atomics of the modules whose words threads share with no lock held: the target's, or the
// model checker's in a build with `model`, so its searches reach them.
mod atomic;

// The callback a row of the session's tables owns, a C closure's three values or a Rust closure,
// and the latch its calls are counted on, so a row is let go of after its last call (P11).
// Unconditional, like [`slot_map`]: on a target with no atomic read-modify-write the latch is a
// count the tables' lock guards.
pub mod row_callback;

// Fixed-capacity slot maps: rows named by generation-checked handles, pinned while a call of
// what they own runs, kept as the storage policy keeps a table. Unconditional, like [`bounded`];
// a build that holds no slot map links none of it.
pub mod slot_map;

// The session's one table set (`docs/c-abi-l3-tables.md`): its key expression declarations,
// entities, Interests, write filters, matching listeners and pending gets, each in one row of one
// [`slot_map::SlotMap`]. Unconditional, like [`slot_map`]; no engine drives it yet, so no build
// links it.
pub mod session_tables;

// The tables a test makes of the policy its build gives a session's own.
#[cfg(test)]
mod built_tables;

// A list of a few values that takes nothing of the heap while it is short.
#[cfg(feature = "alloc")]
pub mod few;
// The write filters' verdicts and plain ways, a word a row, read by a put that finds its session
// held with nothing of the session taken. Unconditional, like [`session_tables`]; its plain ways
// are the `alloc` profile's, as a filter's row keeps one there alone.
pub mod filter_verdicts;

// The session's state as its layer holds it, apart from the links and the engine that drives
// them: the tables of what it declared and asked, in the engine's own types where its parts are
// the engine's. Unconditional, like [`session_tables`]: it is a value and needs no feature.
pub mod session_state;

// One value placed in a span of a session's arena, owned by one owner and reached by handles that
// count nothing: what a session keeps in its arena that its tasks and its engine reach alike.
// Unconditional, like [`bounded`].
pub mod placed;

// A place a value the session owns is lent in for the length of a step, to the tasks an executor
// polls with nothing but their context: the reassembly Router of a unicast receive and an
// engine's tables. Gated on `alloc`: the place is shared by the tasks that look in it.
#[cfg(feature = "alloc")]
pub mod step_lend;

// Byte storage an image declares and a link borrows (`ByteCells`, `ByteBuf`): the buffers of a
// link stay in the image's `.bss` and the link holds a claim on them, so the link is a few words
// and moving it moves no bytes. Unconditional, like [`bounded`]: it needs no feature.
pub mod byte_cells;

// `try_update` on portable-atomic's words, for the modules that take one where the core has none
// (`counter` on a core without compare-and-swap); the 64-bit word of `atomic64` has its own.
// Documented in its own `//!`.
#[cfg(not(target_has_atomic = "ptr"))]
mod atomic_update;

// Witnesses: counts that rise and are read from any thread, each an atomic with `Relaxed` ordering.
// The router's and the serialization codec's. Unconditional: it allocates nothing.
pub mod counter;

// A byte string in one slice or in several its holder walks: what a reply's payload, attachment
// and schema are on their way out. Unconditional, as `chunks` is: it allocates nothing.
pub mod byte_run;

// A borrowed callback as two words, with no vtable (`thin_fn_mut!`). Unconditional: it allocates
// nothing and declares no type until a crate names a signature.
pub mod thin_call;

// The chunk an advanced publisher's cache keeps a sample in: what the session's plan sizes the
// caches' table by and what a cache writes, one layout for both. Unconditional, as `chunks` is.
pub mod cache_arena;
// The places of the advanced entities in a session's block, and what of them is committed.
pub mod held_place;

// R311gb (Track 2 no-alloc gating) — deploy-declared capacity
// constants: the SSOT for the bounded backing sizes (`N`) the
// registries pin onto [`bounded::BoundedVec`] / [`bounded::BoundedString`].
// Unconditional (plain `usize` consts). A registry field binds a
// const directly (`BoundedVec<_, { caps::MAX_X }>`) — no `const N`
// type parameter, since one machine per sidecar (§2.1) means no
// per-instance capacity divergence. See the module docs for the
// const-vs-type-parameter rationale.
pub mod caps;

// The policies of a build: behaviour beyond upstream's, each a typed field of
// [`policy::SessionPolicy`] whose default is upstream's behaviour unless the
// build states otherwise. Unconditional, no_std and no_alloc, like [`caps`].
pub mod policy;

// A table of names kept as one text and the end of each name in it, made as the build compiles:
// the policies' names and the keys a link reads. Unconditional, like `policy`.
mod joined_names;

// Where a policy's or a limit's value is decided: the build's domain of each policy, the value
// selected inside it, and the declaration's words for scope, stage, mutability and what a peer
// sees. Unconditional, no_std and no_alloc, like `policy`. Documented from inside.
pub mod policy_binding;

// Where the ids of a table lie in its text, made when the build is compiled, and the one search
// of any table by an id. Unconditional, no_std and no_alloc, like `policy_binding`. Documented
// from inside.
pub mod id_order;

// The value of a limit (a quota, or a parameter's integer), the values of it a build allows, and
// the types that carry it to the stage that selects it. Unconditional, no_std and no_alloc, like
// `policy_binding`. Documented from inside.
pub mod limit_binding;

// The limits a stage after the build may decide: one type per limit and the snapshots
// `SessionLimits` and `RuntimeLimits` that hold one value of each, generated from the
// declaration. Unconditional, no_std and no_alloc, like `policy`. Documented from inside: an
// outer doc here joins the module's own and rustdoc resolves its links from the crate root.
pub mod limits;

// What a runtime's limits give the machines a process holds apart from any session (its
// supervisor, its reception supervisors, its message catalogs), each lent under the build's value.
// Unconditional, no_std and no_alloc, like `limits`; the one snapshot a process holds of them is
// `process-runtime`'s, under the platform's lock. Documented from inside.
pub mod process_limits;

// The open stage of the policies: a document's statements composed in layers over a base into one
// snapshot and the origin of each value, or every refusal found. The core is no_std and no_alloc;
// the reader of a JSON5 tree needs `alloc`. Documented from inside.
pub mod policy_document;

// What a config states of its session's policies, held as the snapshot an open reads and composed as
// each layer states it. Unconditional, no_std and no_alloc, like `policy_document`; documented from
// inside.
pub mod stated_policies;

// The profiles a build holds beside those the declaration states (an original's, and those the
// build declares from a file outside the tree) and the checks the build makes of them when it is
// compiled. Unconditional, no_std and no_alloc, like `policy`. Documented from inside.
pub mod profile_table;

// The reader of the file of profiles a build declares, which the build script runs; compiled into
// the crate for its tests alone.
#[cfg(test)]
mod profile_rows;

// The names a build's environment states policies and limits by and none has, which the build script
// refuses; compiled into the crate for its tests alone.
#[cfg(test)]
mod stated_names;

// The `zext/limits` members every door that reads a document is held to, and what each kind of
// creator resolves each one to: support for the tests of the doors, which live in other crates.
// Needs `alloc`. Documented from inside.
#[cfg(feature = "alloc")]
#[doc(hidden)]
pub mod limit_corpus;

// How fast the fragments of one message leave a datagram link: the rule of the
// `datagram-fragment-pacing` policy, over a clock the engine hands it. Unconditional, no_std
// and no_alloc.
pub mod fragment_pacing;

// A bound on how many of one kind of resource a session holds live at once
// (a querier is one): [`quota::Quota`], a counting semaphore that never waits and does no
// synchronisation, so each runtime composes it with its own `Mutex`. Its bound is a limit's
// quota ([`limit_binding::Quota`]), whose no bound is upstream's behaviour. Unconditional,
// no_std and no_alloc.
pub mod quota;

// A position in the sequence of declarations a node owes a peer: [`replay_cursor::ReplayCursor`],
// the part of paced declaration sync (`declaration-sync-pacing`) that every host shares.
// It holds no list, clock or heap and does no I/O, so a host with no allocator uses it as it is.
// Unconditional, no_std and no_alloc.
pub mod replay_cursor;

// The bookkeeping of a bounded lane between the receive path and the task that runs a
// subscriber's callbacks: [`delivery_lane::DeliveryLane`]. It counts events, bytes and callbacks
// against three bounds and says where a sample's bytes go; the bytes are the host's. It reads no
// clock, starts no task and allocates nothing, so every host uses the one set of rules.
// Unconditional, no_std and no_alloc.
pub mod delivery_lane;

// The closed key set (`key-set-closed`). These three modules are documented from inside
// (their own `//!`), not here: a module's outer and inner docs are one text that rustdoc resolves
// from the parent, which left the links of the inner text to the module's own items unresolved.
//
// `key_catalogue`: the read-only table, every key an image handles numbered. `key_allowance`: which
// keys each declared peer may use. Both are under the `key-set-closed` feature. `key_gate`: what a
// closed key set refuses and counts; one module with two files, `key_gate.rs` with the feature
// and `key_gate_open.rs` (an open gate of no size) without it, at the same path either way.
#[cfg(feature = "key-set-closed")]
pub mod key_catalogue;

#[cfg(feature = "key-set-closed")]
pub mod key_allowance;

#[cfg_attr(not(feature = "key-set-closed"), path = "key_gate_open.rs")]
pub mod key_gate;

// What a reader keeps of a text it read, for a holder of the process to know the text by.
#[cfg(feature = "process-runtime")]
pub mod kept_text;

// How each link names its keys (`key-wire-forms`) and the key ids every node of a deployment shares
// (`shared-key-ids`), documented from inside for the reason the closed key set's modules are.
#[cfg(feature = "key-wire-forms")]
pub mod shared_key_ids;

// Key ids compiled into the build (`static-key-ids`): a table of read-only data a key and an id are
// found in by one probe, with no allocator.
#[cfg(feature = "static-key-ids")]
pub mod static_key_ids;

// What one link of a session is opened with apart from the session's (`link-settings`).
#[cfg(feature = "link-settings")]
pub mod link_settings;

// The pace of a paced declaration replay: `ReplayPacing`, the burst and the interval between
// turns, and the pace a session's snapshot states through the `declaration-sync-pacing` policy.
// A value and not a clock, so the heap runtime and the slot node hold the same type.
// Unconditional, no_std and no_alloc. Documented from inside, as `limits` is.
pub mod replay_pacing;

// Who sees a sample's timestamp: the `entity-timestamp-opt-in` policy's shared half, what an
// entity that states nothing gets from its session ([`timestamp_visibility::exposed_by`]), and
// the entity's own option ([`timestamp_visibility::ExposeTimestamp`]). Unconditional, no_std
// and no_alloc.
pub mod timestamp_visibility;

// Fixed-memory step S9b — where hand-written text goes: the [`text_out::TextOut`]
// seam the admin writers emit through, `String` on the growable profile and
// [`text_out::FixedText`] (inline bytes that refuse and count what does not fit,
// never cut short in silence) on the fixed one. Unconditional, like [`bounded`].
pub mod text_out;

// The one reader of address text: a socket address of either family, a port and a bare
// address, each as `core::net`'s `FromStr` reads it, for every reader of a locator, a scouting
// group and an interface's address. Unconditional, no_std and no_alloc.
pub mod address_text;
// The one reader of a decimal integer's text, of every width, over the digits `address_text`
// reads. Unconditional, no_std and no_alloc.
pub mod integer_text;

// Fixed-memory step S9a — the id-keyed tables a PEER writes (its keyexpr
// aliases, the subscribers, queryables and tokens it declares to us), as ONE
// container over two backings: the `hashbrown` map the AP always held, and
// [`id_map::FixedIdMap`] (inline rows, a full table is a counted refusal) on
// the fixed backing ([`bounded::ENFORCES_CAPACITY`]). Unconditional, like
// [`bounded`], so the registries name one backing-agnostic table.
pub mod id_map;

// What a fixed pool says of itself, the same way for every pool (`pool-monitor`): its capacity,
// the entries it holds, the most it has held and the entries it refused
// ([`pool_gauge::PoolStat`]), and the mark that is the only thing a pool stores for it
// ([`pool_gauge::HighWater`], zero-sized without the feature). Unconditional, like [`bounded`],
// so every pool names one type.
pub mod pool_gauge;

// Frame boundaries over bytes that already arrived, for every length-prefixed stream link
// ([`stream_window::RxWindow`]): the host's reader and a node's reader run the same machine.
// Unconditional, no_std and no_alloc; the `Vec` carry exists with the `alloc` feature.
pub mod stream_window;

// W3 bounded owned-mirror adapters (`owned_bytes` / `owned_string`) for
// the builders that copy caller data into SCE's no-alloc bounded codec
// owned fields (SCE pin 7a94d084a). Public so the AP runtime
// (`wz-runtime-tokio` `session_glue`) hand-assembling the same `*Owned`
// wire mirrors reuses the single SSOT adapter rather than duplicating the
// bound/error mapping.
pub mod codec_owned;

// The storage profile the owned parts of a transport message are held at
// (the heap with an allocator, the node's deployment without one), named in
// one place for every transport module. Unconditional, like the extension
// modules that name it.
pub mod transport_profile;

// R311gb (Track 2) — shared `RegisterError` taxonomy for the bounded
// application-layer registries (the SSOT for "a registration was
// rejected at declared capacity"); replaces the per-registry error
// enums the R311hd..hg fan-out minted.
pub mod registry_error;

// Why a declaration of the session's own was refused, at which step, from the tables that refuse it
// to the C ABI that answers its code: the port names it here.
pub mod declare_refusal;

// R311gb — sample-delivery seam (the `SampleRef` record +
// `SampleSink` DIP trait + the `alloc`-only `BoxedSink` closure
// adapter). Unconditional — the traits exist in every profile so
// the subscriber registry dispatches through one backing-agnostic seam
// (model B: AP stores `BoxedSink` heap closures, MCU stores a
// consumer-supplied closed `enum` of codegen'd Worker/statechart sinks,
// §2.4 static-first dynamic-opt-in). The registry generic-over-`C:
// SampleSink` rewrite landed (R311gb-2b); statechart injection is NOT a
// `SampleSink` but a port-threading inbound adapter (see `switchboard`,
// R311gh).
pub mod sink;

// The verdict an end-to-end receiving judge gives a frame: a value the application frame's judge
// writes and a sample's record carries.
pub mod frame_verdict;

// The callbacks an ABI hands its session, typed by the ABI: what a row of the session's tables
// holds of the program.
pub mod callbacks;

// The two rules a due is counted by: a deadline's, and a tick's that repeats.
pub mod dues;

// The periodic jobs of a session as its state holds them: the rows an engine with no task of its
// own runs as the session is stepped.
pub mod periodic_jobs;

// A set of places in a table, one bit each: the rows a key's delivery plan reaches, handed out
// in the order a walk of the table hands them.
pub mod match_set;

// R311gh — the switchboard: a zenoh-keyexpr -> SCXML-domain-event inbound
// adapter (`EventInjector` DIP port over the SCE engine's
// `raise_external_by_name` ingress + the AP dynamic `SwitchboardRegistry`).
// The Anti-Corruption-Layer translation point: wz owns zenoh keyexpr
// demux, then injects a *domain* event into the statechart so the SCXML
// core stays decoupled from the vendor wire naming. Unlike a
// `sink::SampleSink` the registry *threads* the `switchboard::EventInjector`
// port through `dispatch` rather than storing an engine handle, so the
// AP dynamic table and the MCU generated static `match` share one ingress
// shape (R311gh gc-2 structure ratify, ledger Round 311gh; supersedes the
// gc-1 `StatechartSink`-as-`SampleSink` adapter). The `EventInjector`
// trait is unconditional + no-`alloc`; `SwitchboardRegistry` is
// `alloc`-gated (AP dynamic). The engine-bridge `EventInjector` impl
// (`wz-statechart-bridge`) and the build-time `external_ingress_events`
// cross-check land in later sub-rounds (gc-2b / gc-3).
pub mod switchboard;

// R311gb-3 — query-dispatch seam (`QueryRef` inbound record
// + `ReplyOut` outbound emit contract + `QuerySink` DIP trait + the
// `alloc`-only `BoxedQuerySink` closure adapter). The request/response
// sibling of `sink`: unconditional so the queryable registry can
// dispatch a matched inbound query through one backing-agnostic seam
// (model B: AP stores `BoxedQuerySink` heap closures, MCU stores a
// consumer-supplied closed `enum`, §2.4 static-first dynamic-opt-in).
// The queryable model-B seam: the registry is generic over its sink `C`
// (R311gb-3b), the reply accumulator `query::QueryResponder` impls
// `ReplyOut` directly, and the dispatch hands the query's record and that
// responder to the sink as its own type (`QuerySinkOf`), which every
// `QuerySink` takes as a trait object (R311gb-3b-cleanup retired the prior
// `QueryEvent`/`ReplyEmitter` wrapper module).
pub mod query_sink;

// R311gb-3c — reply-delivery seam (`ReplyKind` discriminant + the
// `ReplyRef` record + `ReplySink` DIP trait with `on_reply` / `on_final`
// + the `alloc`-only `BoxedReplySink` closure adapter). The response-plane
// sibling of `sink`: unconditional so the reply registry can route a
// pending z_get's inbound replies through one backing-agnostic seam
// (model B: AP stores `BoxedReplySink` heap closures, MCU stores a
// consumer-supplied closed `enum`, §2.4 static-first dynamic-opt-in).
pub mod reply_sink;

// R311gb-3d — declare-event delivery seam (`DeclView` accessor contract
// + `DeclSink` / `UndeclSink` DIP traits + the `alloc`-only
// `BoxedDeclSink` / `BoxedUndeclSink` closure adapters). The
// control-plane sibling of `sink`: unconditional so the peer-
// declaration observer registries (subscriber / queryable /
// liveliness-token) fan inbound `Declare(DeclX|UndeclX)` records through
// one backing-agnostic seam (model B: AP stores `BoxedDeclSink` heap
// closures, MCU stores consumer-supplied closed `enum`s). One shared
// `DeclView` since the three peer-declaration wire records are field-
// identical `(id, keyexpr)`; the matching undeclaration is a bare `u64`
// scalar. First step of the declare model-B migration; the registry
// generic-over-sink rewrites land in the apply sub-rounds.
pub mod decl_sink;

// What a declaration watch is told and the key it is narrowed to: one vocabulary for every ABI
// that hands a program the peers' declarations.
pub mod decl_watch;

// The set of a program's listeners declared on one entity of a C ABI, each removed by the id it
// was given, called with the set unlocked.
#[cfg(feature = "listener-sets")]
pub mod listener_set;

// The queries an engine whose runtime holds a kept query as a value of its own keeps past their
// callbacks, each under a row of its own whose turn moves as it is let go of.
#[cfg(feature = "held-slab")]
pub mod held_slab;

// A periodic job as an engine that runs it in a task or a thread of its own holds it, and the one
// body of its stop.
#[cfg(feature = "held-tick")]
pub mod held_tick;

// R311y442 — the zenoh SELECTOR-PARAMETER dialect (`;` list separator, `=`
// field separator, the bare `_anyke` reply-keyexpr flag) as ONE definition for
// every wz crate that reads or writes a selector. It lives here rather than
// beside a consumer because a per-consumer copy is what let the `@adv` cache and
// the `@adv` subscriber drift to `&` together while agreeing with each other,
// and what left the same bug live in the REST bridge one crate away.
pub mod selector_params;

// Text cut at its ASCII separators by their bytes, for the readers of the wire's text grammars:
// no character searcher of `str` and no panic for a cut off a character's boundary.
pub mod ascii_split;

// The `@adv` chunks of an advanced entity's own keys, and the key such a key is made of.
pub mod advanced_key;

// The grammar of the `_time` selector parameter, its resolution against "now" and its
// membership test: the one reading wz-zenoh-util's upstream-shaped `TimeRange` and
// wz-ext-pubsub's cache filter both go through. No clock here; the caller names its instant type.
pub mod time_range;

// R311y833 — the requester-side reply-keyexpr contract
// ([`reply_acceptance::ReplyKeyExpr`] + the acceptance policy a pending z_get
// registers with). zenoh states it as a GUARANTEE of `get()` itself and both
// upstreams enforce it in their reply dispatchers; wz enforced it only inside
// the C ABI shim, so the native `Session::query` delivered replies keyed
// outside the query. Lives here, beside [`selector_params`], because the
// opt-out travels as the bare `_anyke` selector parameter — one value read by
// the responder and by the requester's own gate.
pub mod reply_acceptance;

// R223 — zenoh-style locality filter (no_std + no_alloc; pure enum + helpers).
// Mirrors zenoh-pico's `z_locality_t` and `_z_locality_allows_{local,remote}`.
// Available unconditionally because the type carries no allocations.
pub mod locality;

// Which links an entity may use (policy `entity-link-restriction`): the value an entity
// declares beside its locality, and the set an engine with several links checks it against.
// no_std + no_alloc clean (one machine word); unconditional. The module documents itself from
// inside, so its links resolve against its own items.
pub mod link_restriction;
// What came of each endpoint of a session (`call-cause`): how often it was tried and why the last
// try came to no link, a row for each of the slots its links are named by.
#[cfg(feature = "call-cause")]
pub mod endpoint_tries;

// Addressing a query to one node by its identity (policy `targeted-query`): the value's rules
// and the refusal a build without the policy gives. no_std + no_alloc clean; unconditional.
pub mod peer_target;

// The caller's report of what became of each send of one get, link by link. no_std + no_alloc
// clean; under `link-report`, which upstream has no counterpart of.
#[cfg(feature = "link-report")]
pub mod link_report;

// A gate on each link an entity's live traffic crosses, closed until the history that link owes
// the entity is in. no_std + no_alloc clean; under `link-history-gate`, which upstream has no
// counterpart of.
#[cfg(feature = "link-history-gate")]
pub mod link_gate;

// Offering a publish again when no link had room (policy `publisher-admission-retry`): the
// value a publish states and the refusal a build without the policy gives. no_std + no_alloc
// clean; unconditional.
pub mod admission_retry;

// Delivering a publish to all of the links it reaches or to none (policy
// `multi-route-atomic-tx`): the decision over the links' reservations and the refusal a build
// without the policy gives. no_std + no_alloc clean; unconditional.
pub mod atomic_tx;

// Reliability hint shared by LinkDriver outbound + Sample inbound.
// no_std + no_alloc clean (pure enum + helper); unconditional.
pub mod reliability;

// R311y819 — the §2.5 RNG plugin-tier PORT: the shape a profile's entropy
// source has, so the per-handshake cookie / challenge nonces are drawn at
// construction on the MCU profile too and not left as deploy constants.
// Round 11 put RNG in the plugin tier for implementation multiplicity, so the
// no_std core declares the seam rather than naming a source. Pure no_std +
// no_alloc (one trait, one payload-free error); unconditional.
pub mod entropy;

// A value whose storage the program gives, shared by holds counted beside it: what a source of the
// program's (its entropy, its transport) lies in, so making one takes no memory of the library's.
// Gated on the target's atomics, which its count is.
#[cfg(target_has_atomic = "ptr")]
pub mod program_storage;

// R2914 — the time-since-epoch PORT ([`epoch::EpochSource`]): the seam a
// profile plugs its wall clock into, beside the entropy port above and for
// the same reason -- the source is the board's, the shape is the core's. Pure
// no_std + no_alloc; unconditional.
pub mod epoch;

// A ring of fixed-size event records with one producer and any number of readers (the event
// records of the observation plane). Unconditional: a build that instantiates no ring carries no
// code of it, and it uses 32-bit atomics only, so a Cortex-M0 builds it.
//
// These three modules carry their documentation in their own `//!` and none here: rustdoc
// resolves the links of a module's inner documentation in the module's PARENT when the
// declaration also carries outer documentation, and every link in them is written for the module.
pub mod event_ring;

// The Hybrid Logical Clock arithmetic over the `epoch` port. The word is 64 bits, so the module
// exists where the target has a 64-bit atomic or the `no_std` profile takes the word of
// `atomic64` (the same split `session_actions` makes); a bare cross-compile of the crate for a
// core with neither (`thumbv7em`, `thumbv6m`) does not carry it.
#[cfg(any(target_has_atomic = "64", feature = "no_std"))]
pub mod hlc;

// Whether a span of ticks has passed over a counter that wraps at 2^32: the comparison a
// supervision deadline and the resource sampler's period both ask. Pure and unconditional.
pub mod wrapping_ticks;

// Whether a value is recorded for an instance in storage of a bounded value per instance: the
// rule the instance keyer's last values and the replay cache's rings share. Pure and
// unconditional, so the keyer reaches it whatever features are on.
pub mod instance_admission;

// What a publication cache does with a sample its session published: the rule the Rust API's
// zenoh-ext cache and the C API's share. Pure and unconditional, as `wrapping_ticks`.
pub mod publication_cache_store;

// The bit each capability has in a snapshot's `features` word, as the declaration assigns it
// (`deploy/wz-config.toml`, `observation_bit`): made by the build script (`wz-decl-build`) into
// the output directory and named in `resource_snapshot::feature_bits`. A bit is assigned once and
// never moved or reused. The file also holds `built_feature_bits!`, the word of the instruments
// the crate that expands it was built with. The macro comes from an `include!`, so this crate names
// it by its textual scope (`#[macro_use]`, declared before the modules that expand it): a path
// `crate::built_feature_bits!` to a macro another macro made is refused (rust-lang/rust#52234).
#[macro_use]
mod feature_bits_generated {
    include!(concat!(env!("OUT_DIR"), "/feature_bits_generated.rs"));
}

// A struct written field by field where it is kept, so no frame holds a copy of the whole value:
// the session's kernel and a transport table's rows are made so. Named by its textual scope
// (`#[macro_use]`, declared before the modules that expand it), as the macro above is, and by its
// path where an engine makes a value in a place of this crate's (`placed::ValuePlace::write_with`).
#[macro_use]
mod write_fields;

// A sampled view of a running node (the observation plane's resources): a fixed-layout, versioned
// snapshot, a message-interval histogram, and the sampler that takes one on a period. Pure and
// unconditional, in the way of `event_ring`: a build that instantiates no sampler carries no code of
// it. Documented in its own `//!`; see the note at `event_ring`.
pub mod resource_snapshot;

// The message counter of a receive path that runs on several threads: the same rules as
// `resource_snapshot::MessageStats`, in atomics. Its counts and its latest-message word are 64 bits,
// so it exists where the target has a 64-bit atomic or the `no_std` profile takes the word of
// `atomic64`, as `hlc` does. Documented in its own `//!`.
#[cfg(any(target_has_atomic = "64", feature = "no_std"))]
pub mod interval_meter;

// A1a — modular sequence-number arithmetic (zenoh-pico
// `transport/utils.c` mirror): the `seq_num_res` ring masks + the
// half-window `precedes` ordering every RX SN gate shares. First
// consumer is the multicast data plane's per-peer Frame admission.
// Pure no_std + no_alloc; unconditional.
pub mod sn;

// R311gb-2 — `SampleKind` discriminant (Put/Del), hoisted out of the
// `alloc`-gated `sample` module so the no-alloc `sink::SampleRef`
// record can name it on every profile. Pure `Copy` enum;
// unconditional. `sample` re-exports it for path compatibility.
pub mod sample_kind;

// R311ec — QoS packed-byte value types (`Priority` +
// `CongestionControl`): the two enum components of the zenoh-pico qos
// packed byte not already covered by `reliability`. Pure no_std +
// no_alloc (const wire helpers); unconditional. First DP3 leaf lifted
// from `wz-runtime-tokio::session_glue` toward the runtime-agnostic
// Session/actions split.
pub mod qos;

// R311y435 — the handshake-negotiated capability SET (`SessionOffer`) plus the
// EXCLUSIVE `TransportMode` choice. zenoh keeps qos and lowlatency as two
// independent bools and bails at manager build when both are set
// (`unicast/manager.rs:264`); wz encodes the same rule as one three-state field
// so the conflict is unrepresentable rather than merely rejected. Pure no_std +
// no_alloc value types; unconditional (the per-mode cargo features gate what
// `SessionLinkActions::apply_offer` can STAGE, not what the caller can NAME).
pub mod transport_mode;

// What a link's InitSyn offers beyond the session's configuration (`HandshakeOffer`) and what
// its handshake settled with the peer (`NegotiatedAxes`), each as one value. Pure no_std +
// no_alloc value types; unconditional, as `transport_mode` is: the reader of a link's actions
// is gated with the actions.
pub mod handshake_axes;

// The most bytes one handshake message takes, the least a link's buffers hold whatever batch the
// session advertises. Unconditional constants, read by every engine that sizes a link's buffers.
pub mod handshake_bound;

// A handshake message longer than a link's buffer read through, the extensions the session does
// not run passed over as they arrive. Unconditional with the bound it reads by: it reads header
// bytes alone, and every engine whose links take a peer's handshake reaches it.
pub mod handshake_sieve;

// R311ed — session `CloseReason` discriminator (byte-valued enum whose
// discriminants are upstream's close-reason wire values; the session FSM's
// four close-reason mutators set four of them). Pure no_std
// + no_alloc; unconditional. Second DP3 leaf lifted from
// `wz-runtime-tokio::session_glue`; the Close codec encode stays in the
// tokio crate next to the rest of the Close path.
pub mod close_reason;

// What a session asks a peer ahead of a link's Close (`close-confirm`). Unconditional: a runtime's
// link names the question's type in every build, and one that asks none has no value of it.
pub mod close_confirm;

// R311ee — per-role ext-chain dispatch discriminator (`ExtChainRole`,
// a four-variant `Copy` enum for the InitSyn/InitAck/OpenSyn/OpenAck
// negotiation frames). Pure no_std + no_alloc; unconditional. DP3 leaf
// lifted from `wz-runtime-tokio::session_glue`; the per-role slot
// storage + encoder read path stay in the tokio crate (they hold an
// `R::Mutex`).
pub mod ext_chain_role;

// R311ef — script-action dispatch trace counters (`ActionTrace`, a bag
// of `u32` counters, all `Copy`). Pure no_std + no_alloc; the type is
// unconditional, while the live `R::Mutex<ActionTrace>` slot on the session
// and its `trace_snapshot` accessor exist only with `action-trace`.
pub mod action_trace;

// R311ep — scouting script-action dispatch trace counters (`ScoutTrace`,
// four `u32` counters). Pure no_std + no_alloc; unconditional. The
// scouting-side sibling of `action_trace`; the live counts are the
// scouting window's (`scouting_host::window`).
pub mod scout_trace;

// R311ep — per-deploy active-scouting parameters (`ScoutParams`:
// version / what / zid). Pure owned value type; alloc-gated (Vec zid).
// The scouting-side sibling of [`session_init_params`]; drives the
// active-mode Scout frame emit (docs/scouting-fsm.md §2.4.1).
#[cfg(feature = "alloc")]
pub mod scout_params;

// Round C — per-deploy multicast-transport JOIN parameters
// (`MulticastParams`: version / whatami / zid / lease / join cadence).
// Pure owned value type; alloc-gated (Vec zid), like `scout_params`. The
// inputs the AP multicast drive loop (`wz-runtime-tokio::multicast_glue`)
// packs into each periodic JOIN beacon (session-fsm §3.1/§3.2). The `zid` is
// [`session_init_params::SessionBytes`]: a `Vec` on the heap profile and an array
// on the per-session slot profile, so the module compiles on either (fixed-memory
// step S9e).
#[cfg(feature = "storage-profile")]
pub mod multicast_params;

// R311eq — static scouting mode: `ScoutingMode` discriminator +
// `synth_static_locators` (host-side locator synthesis from
// `deploy.connect[]`, docs/scouting-fsm.md §2.4.3). Pure alloc value
// transform, NOT gated on `scouting-active` — static mode is the FSM
// bypass path used when the active FSM is compiled out.
//
// R311if — gated on `scouting-static` so a deploy that does not use
// `scouting.mode: static` elides the module entirely (§2.4.3 reason #2
// codegen-elision). The two scouting modes are independent toggles:
// `scouting-active` (the multicast FSM in wz-runtime-tokio) and
// `scouting-static` (this host synthesis).
//
// R311ih — no longer requires `alloc`: the synth builds onto the bounded
// seam (`scout_static::StaticLocators`) so it composes on the no-alloc
// MCU profile. The `alloc`-only surface (the `ScoutingMode` deploy-string
// parser) is gated per-item inside the module.
#[cfg(feature = "scouting-static")]
pub mod scout_static;

// R311er — mode-agnostic locator parsing (`proto/addr:port` ->
// `ParsedLocator{Proto, SocketAddr}`, docs/scouting-fsm.md §1.2). The
// single seam both scouting modes' locator strings (active discovered +
// static synth) flow through before a link dial. Pure core::net + alloc;
// distinct from wz-codecs::locator (the wire codec).
#[cfg(feature = "alloc")]
pub mod locator;
// The part of the locator grammar that needs no heap: the span split every leaf shares and the
// serial leaf, read and written, for the heap profile's leaf above and an engine without a heap.
pub mod locator_grammar;
// An endpoint's text read once into views of it and the tag of its scheme, for every reader of an
// endpoint.
pub mod endpoint;
// The endpoint a session joins a multicast group by, read once into fields of fixed size, for
// every engine that opens group sockets.
pub mod group_locator;
// Why a session's transport refused an endpoint, a link or the open. Documented in its own `//!`.
pub mod transport_refusal;
// What an open of a configuration asks of the operating system, for every reader of one
// (docs/target-build-contract.md T9). Pure alloc over the locator parse above.
#[cfg(feature = "alloc")]
pub mod facilities;

// R311nt — transport-agnostic SERIAL-link framing, handshake, and
// locator logic (the `Z_FEATURE_LINK_SERIAL` upper protocol). Mirrors
// zenoh-pico serial_protocol.c + protocol/codec/serial.c, holding NO
// I/O so it compiles on both the AP (tty) and MCU (UART HAL) profiles.
// Consumes the R311ns serial framing codecs (serial_envelope / cobs /
// crc32). Gated on `transport-link-serial` (forwards `codec-serial`).
#[cfg(feature = "transport-link-serial")]
pub mod serial_link;

// R311y579 (G9) — the raweth (L2) link's FRAMING SSOT: the 16 / 20-byte
// Ethernet header zenoh-pico's raweth transport puts a batch inside, its
// source-MAC allow-list, and the `reth/` locator. Pure data, `no_std`, no
// heap but the owned-frame helpers (`alloc`); the AF_PACKET socket that carries it lives in `wz-packet-socket`
// (Round 1998 moved it out of wz-runtime-tokio, which never drove it and
// charged every consumer a mandatory `tokio` to reach it).
#[cfg(feature = "transport-link-raweth")]
pub mod raweth_link;

// The RFC 6455 pieces of a WebSocket link with no heap and no I/O: the opening handshake, its
// accept value, the frame header, the mask and the mask keys. The engine with no heap reads and
// writes its `ws/` links with these. Gated on `transport-link-ws`.
#[cfg(feature = "transport-link-ws")]
pub mod ws_link;

// R311eg — peer-advertised InitSyn capability snapshot (`PeerInitCaps`,
// three integer fields + a `from_init_body` decoder). Pure no_std +
// no_alloc; unconditional AND feature-independent (R311kl removed the
// R311cb `transport-batching` gate over the batch_size honoring —
// negotiation is core transport, pico parity). DP3 leaf lifted from
// `wz-runtime-tokio::session_glue` (the live
// `R::Mutex<Option<PeerInitCaps>>` slot stays in the tokio crate).
pub mod peer_init_caps;

// R311ei — anti-amplification cookie signing key (`SigningKey` +
// `SigningKeyTooShort`) + the HMAC-SHA256 cookie primitive
// (`generate_cookie_hmac_sha256`). Pure crypto/value construction, HMAC
// over the SHA-256 a key is made with; alloc-gated (the key is
// `Zeroizing<Vec<u8>>`). DP3 leaf lifted from
// `wz-runtime-tokio::session_glue`; the OS-entropy constructor stays
// AP-only as a free fn in the tokio crate (getrandom has no MCU
// backend, and the orphan rule forbids a cross-crate inherent method).
#[cfg(feature = "storage-profile")]
pub mod signing_key;

// R2760 — the accept cookie that CARRIES the acceptor's state, so the
// acceptor need not remember it between InitAck and OpenSyn.
//
// Gated with [`signing_key`] and for its reason: the cookie is a `Vec<u8>`
// authenticated by that module's `SigningKey`, so the two share a footing.
// And with `accept-cookie`, the stateless acceptor that alone mints and reads
// one: a build without it holds every accept itself and links no cookie codec.
#[cfg(all(feature = "storage-profile", feature = "accept-cookie"))]
pub mod accept_cookie;

// R2762 — the per-extension ACCEPT STATE seam the cookie is meant to carry.
//
// Deliberately NOT gated with `accept_cookie` above, and the difference is
// the point: that module authenticates a `Vec<u8>` and needs an allocator,
// while this one writes through `SceSink` and reads through `SceCursor`, so
// it is expressible on the no-alloc Inline profile — the profile where the
// cookie's declared capacity is hard rather than advisory.
pub mod accept_state;

// The zid a credential's public key names, and whether a claimed zid is it
// (decision D1 of `docs/session-lifecycle-intent.md`). Ungated for the reason
// [`accept_state`] is: the rule allocates nothing, the MCU profile shares it,
// and the `sha2` it hashes with is already a dependency of every build.
pub mod credential_identity;

// What a unicast link takes by where it stands: the one table of its step and the message that
// came (the `handshake-stray-message` policy among its inputs). Ungated: a pure judgement on
// values.
pub mod link_step;
// Whether a transport spoke in its keep-alive tick, a link's and a group's alike, and the one rule
// that ends the tick. Ungated: a pure judgement on values.
pub mod transmitted;
// A session's own zid as a value that is one to sixteen bytes by construction.
// Ungated for the reason [`credential_identity`] is: it allocates nothing, and
// the fixed-memory profile keeps the same value in the session's storage.
pub mod session_zid;
// The zid a node derives from its address and listener ports under the `zid-derivation`
// policy's `address-ports` value. Ungated: pure arithmetic on values, no allocation.
pub mod zid_derivation;

// The rule an identity's two files are provisioned by (make both, keep both, refuse half), and
// the words a maker refuses with: shared by a declared node's `--make-identity` and the C
// library's identity door. Ungated for the reason [`credential_identity`] is.
pub mod identity_provision;

// Which of two links to one node a session keeps: the first up, and of two that went opposite
// ways the one the lower zid dialled, which both ends read alike (`docs/capi-pico-on-coop-engine.md`,
// step L5). The rule is ungated (it reads two zids and two directions and allocates nothing); the
// table that asks it while a link is being established (`LinkBook`, `LinkRegistry`) is the heap
// profile's, and is the one table both the tokio runtime's nodes and the cooperative engine use.
pub mod link_admission;

// A zid's candidate locators as soft state, each confirmed by a source and
// expiring unless confirmed again (decision D3 of
// `docs/session-lifecycle-intent.md`). Ungated: a fixed number of rows and no
// allocator, so the fixed-memory profile holds the same table.
pub mod locator_directory;

// R311ej — per-deploy session handshake parameters (`SessionInitParams`:
// version / whatami / zid / resolutions / lease / cookie + signing
// key). Pure owned value type; alloc-gated (Vec zid/cookie + SigningKey).
// DP3 leaf lifted from `wz-runtime-tokio::session_glue`; unblocked by
// R311ei moving SigningKey here. No codec coupling — drives the session
// FSM identically on the tokio (AP) and lwIP (MCU) runtimes.
#[cfg(feature = "storage-profile")]
pub mod session_init_params;

// Where a session's policies and limits lie, and how its links hold them.
#[cfg(feature = "storage-profile")]
pub mod session_settings;

// Link-layer value types (TxFrame / RxFrame / LinkEvent / LostCause).
// RxFrame carries `Vec<u8>` so the module is alloc-gated. The
// LinkDriver trait + concrete TcpDriver/UdpDriver impls remain in
// wz-runtime-tokio because they are tokio-specific.
#[cfg(feature = "storage-profile")]
pub mod link;

// What a session reports of the peers it holds: a snapshot of each established face and its
// links, and the event a watcher is told when one comes up or goes down. Read off the
// session's own actions, so no engine owns the model.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub mod face;

// The watchers of a session's faces and the events queued for them ([`face`]), under a lock the
// engine names ([`plane_lock`]). Gated as [`face`] is.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub mod face_plane;

// A program's listeners of the faces, each a row of the face plane ([`face_plane`]) holding its
// closure behind the row's gate, under the platform's lock (`wz-platform`). Named by a C ABI with
// listeners of transports and links, on a target that has the face plane; the feature brings
// `alloc`, which the plane is gated by too.
#[cfg(feature = "face-listener-rows")]
pub mod face_listener_rows;

// The lock a plane of the session keeps its state under, named by the engine. Unconditional: it
// is a trait and needs no feature.
pub mod plane_lock;

// The legs of a session's gets still pending on its faces, and the faces' tables they are
// registered in, as the session's state ends them. Unconditional: its rows are a bounded table.
pub mod pending_get;

// The legs of the gets a session holds pending, one relation keyed by face: which of a face's
// peer's answers names which get of the session's tables. Unconditional: its rows are a bounded
// table.
pub mod get_legs;

// The session half of a face's row: its number, the life of its link and the columns of what its
// peer wrote and what the session asked of it, written where the row lies. Gated as the peer's
// tables ([`peer_tables`]) and the life ([`link_life`]) are.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod face_row;

// When a face asks its peer again for what it declares, after its link may have lost a declaration.
// Gated as the row that keeps it ([`face_row`]) is.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod reask;
// The session's table of faces: a place for each face it may hold, its row and what its watchers
// are still to be told, and the kind of face each place holds, the places laid out by a store of
// the session's form (arena spans, a region's array).
pub mod face_table;
// One peer's row: everything the session keeps of one face and its link in one value of the
// table of faces, and the part of a peer a link's and a group's member keep alike, identity,
// channel gates, the lease and the patch level of its chains. The row is gated as the life of the
// link ([`link_life`]) is; the common part is not: it allocates nothing and reads only ungated
// modules.
pub mod peer_row;
// What each peer has shown of the list of keys its node names keys by (`shared-key-ids`), and
// whether a group is named them by number from it (`group-key-form`). no_std and no_alloc.
#[cfg(feature = "shared-key-ids")]
pub mod peer_list;

// What a subscriber's machine, walked as a column of its row, hands on after the session's lock.
pub mod column_out;

// The identity of one entity of a session: allocates nothing, so ungated, and a sample's source
// and a column's hole name it in every build (`sample::EntityGlobalId` re-exports it).
pub mod entity_global_id;

// The calls the rows of the session's tables are made through, as the engine names them, and the
// drops under way of the rows the session took out of them. Its calls end on other threads than
// the one that began them, so it is gated as [`face`] is.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub mod round;

// The answering end of the session's queries: the Finals its queryables still owe, held by link
// generation and request id, the generation each query belongs to, and the calls a get of the
// session's own hands its queryables. Gated as [`round`] is, whose calls it holds.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub mod query_plane;

// The rows of the queries a session answers, one each from its Request's arrival until its Final
// leaves, and the answers of those a program keeps. No allocator: a table of the policy the
// engine names, so every engine holds its queries in the same rows. Gated as the stages are.
#[cfg(feature = "storage-profile")]
pub mod query_rows;

// What a program runs once the answer to a query is over, in its own memory.
#[cfg(feature = "replay-cache")]
pub mod after_answer;

// The replies a session made and could not send yet for want of room on their links. Gated as what
// their writer says of them is (`session_actions::WrittenReply`).
#[cfg(all(
    feature = "storage-profile",
    feature = "session-unicast",
    feature = "codec-response"
))]
pub mod unsent_replies;

// R3011 (open-debt item 850) — the receive-side storage profile: a decoded
// message whose byte fields are ranges of the frame it was decoded from, built
// on SCE's origin seam (`try_into_owned_in_origin`). AP-only for the reason
// `RxBytes`' lent arm is: `Arc` needs pointer-width atomics.
#[cfg(feature = "rx-shared-bytes")]
pub mod rx_profile;

// R2928 — a pushed message's congestion outcome and deadline, shared by the
// unicast session and the multicast transmission pipeline. Alloc-gated with
// the two modules it reads ([`link`] and [`session_init_params`]).
#[cfg(feature = "storage-profile")]
pub mod tx_deadline;

// Inbound-parse error surface + ext-chain depth ceiling. Precursor
// for the NetworkMessage / DriverLoopOutcome dispatch cluster.
// no_std clean (core::fmt + core::error::Error); unconditional.
pub mod parse_error;

// SSOT for the zenoh `iext` extension-header vocabulary (the spec-frozen
// encoding-marker bits + the id-field accessor). Unconditional — these are
// protocol constants shared by every ext codec; `ext_nodeid` (codec-gated)
// re-exports from here so a gated-out consumer (the session-extauth auth
// dispatch / codec) reaches them without re-deriving the bits. `pub` like the
// sibling `wz_codecs::wire_const` wire vocabulary, so the spec constants are
// not dead-code-flagged in feature configs that use only a subset.
pub mod ext_header;

// The per-carrier extension NAME table — what an id means in the chain it was
// read from. UNCONDITIONAL for the reason [`ext_header`] is: it reads only
// header bytes, so an observer build that implements none of these
// capabilities still names them.
pub mod ext_name;

// R311y630 (§14.1) — the MANDATORY-extension admission rule: which decoded
// extension chains a conforming PARTICIPANT must refuse, as distinct from
// which ones a decoder can read.
//
// UNCONDITIONAL for the same reason [`ext_header`] is, and one more: the rule
// reads only extension HEADER bytes, so it needs neither a codec feature nor
// the `alloc` storage profile, and every consumer — the participant seam, the
// passive analyzer, the driving oracle — reaches one copy of it.
pub mod ext_admit;

// The rules of an extension chain's admission zenoh-pico's reader does not have (contract switch
// C33): a timestamp stack read, a zid held to an id, a suffix to UTF-8, a schema to 255 bytes and
// the bytes a body's fields leave over refused. [`ext_admit`] asks them where each fact is read; a build without `ext-body-rules`, as the zenoh-pico preset
// builds this crate, compiles none of them.
#[cfg(feature = "ext-body-rules")]
mod ext_body_rules;

// Which links did not take a write and why, kept for the thread that made it (`call-cause`) in the
// platform's words of a thread, which an image with threads of a kernel's has none of.
#[cfg(feature = "call-cause")]
pub mod write_failure;

// The widths of a key expression's scope and a request's id, zenoh's `ExprId`
// and `RequestId`. Unconditional: every build that names either holds it at
// the width the wire carries.
pub mod wire_id;

// Where a table numbers the entities it declares: a count of its own, or one it shares with the
// other tables of its session or of its node. Unconditional: every build with a table holds one.
pub mod entity_ids;

// The key expression a network message names, as the wire carries it, with no value for the id
// `0` and no text. Unconditional: the builders of every message that names a key take it.
pub mod wire_key;

// A key a session sends as one value: its whole text and the wire form that names it, made
// together so they agree. Unconditional, as [`wire_key`] is.
pub mod named_key;

// The identity of a unicast datagram link: the one remote end it carries a
// session with, fixed once known, and the `InitSyn` header test that binds an
// accepting link. Every stack's datagram driver admits what it takes through
// it, so the rule is decided once.
//
// UNCONDITIONAL for [`ext_admit`]'s reason: it reads one header byte and an
// address, so it needs neither a codec feature nor the `alloc` storage profile.
pub mod datagram_peer;

// For how many sessions a node's control work fits the CPU it was promised: the
// liveness bound (the keepalives of `N` sessions fit the declared share), the
// service bound (the loop returns to a face within a declared wait), and the
// effective `max_sessions` as the smaller of those and the configured one.
//
// UNCONDITIONAL for [`datagram_peer`]'s reason: integers only, no codec feature
// and no `alloc`, so every profile computes the same number from the same inputs.
pub mod capacity;

// SSOT for the transport-message extension CHAIN codec (the Z-flag-gated
// `ExtEntry` list). Shared by `handshake_encode` (outbound), `inbound`
// (inbound), and `auth_dispatch` (the Z_EXT_AUTH inner method chain).
//
// The union of `codec-*` gates this once carried — grown twice (R311y605
// JOIN, R311y607 SCOUT and HELLO, each found only by a feature-SUBSET build)
// — collapsed when `parse_inbound` gained its UNCONDITIONAL arm:
// transport OAM (`T_MID_OAM`) needs no generated body codec, only this chain
// decoder and a VLE read, so every `alloc` build now has a consumer and there
// is no longer a list to grow. `alloc` is the real dependency and always was:
// the decoder returns an owned `Vec` of entries.
#[cfg(feature = "storage-profile")]
mod ext_chain;

// The rule `build.rs` sets the cfg `wz_ext_chains` by, compiled here for its tests.
#[cfg(test)]
mod ext_chains_cfg;

// The axes the writers' exhaustive tests walk, whole natively and one value of each width under
// Miri.
#[cfg(all(
    test,
    feature = "alloc",
    any(
        feature = "codec-push",
        all(feature = "storage-profile", feature = "codec-request")
    )
))]
mod test_axes;

// Lease-deadline check outcome (R77 helper surface). no_std +
// no_alloc clean (pure enum); unconditional.
pub mod lease;

// R311y605 — the JOIN datagram DECODE, gated on `codec-join` alone.
//
// Hoisted out of [`multicast_join`] (which needs `session-multicast` for its
// encode + validate halves) when a second, non-participant consumer arrived:
// the passive observer's [`inbound::parse_inbound`], which reported every JOIN
// as `Unknown { mid: 0x07 }`. Re-exported from [`multicast_join`], so that
// module remains the JOIN wire SSOT for a participant reader.
#[cfg(feature = "codec-join")]
pub mod join_decode;

// R311y607 — the SCOUTING message namespace, which is NOT the transport one.
//
// `S_MID_SCOUT` and `T_MID_INIT` are both `0x01`; `S_MID_HELLO` and
// `T_MID_OPEN` are both `0x02`. Only the link that carried the bytes settles
// which namespace applies, so a decoder handed the wrong one MISREADS rather
// than failing — the observer read every multicast SCOUT as a confident
// `InboundFrame::Init`. This module is the other dispatch, kept unreachable
// from `inbound`'s so neither can silently absorb the other's MIDs.
//
// `alloc`-gated for the owned bodies + ext chain, like `inbound`; the two
// body codecs are gated individually so a HELLO-only reader carries one.
//
// R311y608 — named `scouting_message` and not `scouting`, after pico's own
// `_z_scouting_message_t` / `_z_scouting_message_decode`. `scouting` was
// already taken by the SCE-generated active-scouting STATE MACHINE below, and
// the two are different things one word apart: this is the wire decode, that
// is the FSM that drives a scout. R311y607 took the shorter name and the
// collision was invisible to every build it ran — the two modules sit behind
// disjoint features (`codec-scout`/`codec-hello` vs `scouting-active`), so
// only a build enabling BOTH sees them at once, and hosted Layer C1bf
// (`wz-runtime-tokio --all-features`) was the first that did.
#[cfg(all(
    feature = "alloc",
    any(feature = "codec-scout", feature = "codec-hello")
))]
pub mod scouting_message;

// R311y846 — the scouting RESPONDER decision: one datagram in, at most one
// Hello out. The half of multicast scouting that makes wz DISCOVERABLE, which
// no wz mode carried — active / passive / static (§1.4) are all initiator
// paths, so a stock zenoh peer running its default
// `scouting/multicast/listen: true` had to be told wz's endpoint instead of
// finding it.
//
// Needs BOTH codecs, unlike `scouting_message`, which decodes whichever it
// has: the responder reads a Scout and writes a Hello, so a build with one
// half has no responder to offer rather than a partial one.
#[cfg(all(feature = "alloc", feature = "codec-scout", feature = "codec-hello"))]
pub mod scout_responder;

// R2334 — the INITIATOR's counterpart to [`scout_responder`]: why a datagram
// that reached a scouting window advanced nothing.
//
// Gated identically, and for the identical reason — it reads a Scout (to tell
// our own looped-back question from a stranger's) and is consulted by the loop
// that is waiting for a Hello, so a build with one codec has no verdict to
// give rather than half of one.
#[cfg(all(feature = "alloc", feature = "codec-scout", feature = "codec-hello"))]
pub mod scout_initiator;

// The active-scouting window as a value a host pumps (no socket, no executor). Its documentation
// is the module's own `//!`: a `///` here beside it makes rustdoc read the module's links in this
// scope, where its items are not named.
#[cfg(all(
    feature = "scouting-active",
    feature = "alloc",
    feature = "codec-scout",
    feature = "codec-hello",
    target_has_atomic = "ptr"
))]
pub mod scouting_host;

// R311ky — deferred callback firing (the F-6 structural fix): the
// staging queue + per-listener take-call-restore cell that let
// decl/matching/data callbacks run OUTSIDE the session observer mutex.
// Pure Session-tier infra — its only consumer is wz-runtime-tokio (the
// AP runtime), which enables `deferred-fire` unconditionally on its
// wz-session-core dependency.
//
// R311me — gated on `deferred-fire` ALONE. `alloc::sync::Arc` needs
// `target_has_atomic = "ptr"` (absent on ARMv6-M), and `deferred-fire`
// implies `alloc`, so making it the sole gate keeps the module off
// every profile that does not run the AP deferral machinery. Before
// R311me the gate also fired on the decl-sink / data-plane features
// (`session-matching` / `declare-subscriber` / `declare-queryable` /
// `liveliness-token` / `liveliness-subscriber` / `query-reply`), a
// pre-R311lh artifact: those arms were how the AP Session-tier deferred
// listeners (R311lb/lc/lg) reached the module before R311lh introduced
// the explicit `deferred-fire` consumer feature. No wz-session-core
// code instantiates a deferred type under those arms (only doc-links),
// so post-R311lh they were dead weight — and one of them,
// `liveliness-token`, dragged `alloc::sync::Arc` into the Arc-free MCU
// multicast profile (the single-task loop drives registries inline and
// stages its liveliness / queryable replies through the Rc-backed
// `MulticastReplyQueue`, never the deferred seam), breaking the
// thumbv6m M0 liveliness cross-build. Collapsing the gate restores that
// M0 inline-fire reach with no AP change (wz-runtime-tokio still
// enables `deferred-fire`).
#[cfg(feature = "deferred-fire")]
pub mod deferred_fire;

// Query-side enums (ConsolidationMode + QueryTarget) shared by the
// Request(Query) builder and the application-layer query API.
// no_std + no_alloc clean (pure value types with wire_byte helpers).
pub mod query_mode;

// The few acts zenoh and zenoh-pico write apart on the wire, and the dialect a session writes
// them in, which the ABI it is opened through states. Pure value type, no_std + no_alloc clean.
pub mod wire_dialect;

// Wire-encode-time metadata bundles (PushMetadata + QueryMetadata)
// routed from session API through the codec layer. Uses Sample +
// query_mode types; alloc-gated due to `Vec<u8>` attachment slots.
#[cfg(feature = "alloc")]
pub mod metadata;

// Why a declaration was not sent.
#[cfg(feature = "storage-profile")]
pub mod send_declare_error;

// W3 — typed reject for the non-DECLARE outbound wire-emit actions
// (push / request / interest). Alloc-free (only wraps `CodecError`),
// so ungated — usable from the no-alloc MCU surface too.
pub mod send_wire_error;

// R222 / R225 — application-layer `Sample` type for subscriber callbacks.
// Mirrors zenoh-pico's `_z_sample_t` projection. Carries alloc-bound
// fields (`Vec<u8>` payload, `String` keyexpr) so gated on the `alloc`
// feature. Re-exported from wz-runtime-tokio for `crate::sample::*`
// callsite compatibility.
#[cfg(feature = "storage-profile")]
pub mod sample;

// Who sent a message and which of theirs it is: what a sample, a query and a reply name
// their source by (`sample::SourceInfo` re-exports it).
#[cfg(feature = "storage-profile")]
pub mod source_info;

// What tells one publication from every other of its key.
#[cfg(feature = "storage-profile")]
pub mod message_name;

// An [`sample::EncodingHint`] from an encoding label and back, under each upstream library's
// rule for the wire id (see the module's own header).
#[cfg(feature = "alloc")]
pub mod encoding_hint;

// What one publish asks for, independent of the engine that sends it (`PublishOptions`, the
// plain-put facts, the typed refusal). Moved down from `wz-runtime-tokio`, which re-exports it,
// so a C ABI over the cooperative engine describes a publish without that engine.
#[cfg(feature = "alloc")]
pub mod publish_options;

// The droppable publishes a session that holds its faces under one lock keeps for the faces they
// were not dropped on, in rows of its region. Gated on `alloc`, as the options it keeps are.
#[cfg(feature = "alloc")]
pub mod handed;

// What a publish sent under promises keeps of its faces: each face's promise and what its egress
// gate answered, at the face's place. Gated as the set of faces it names them by is, and as the
// session it sends over, whose word a gate is asked by (`EgressAsk`).
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
pub mod promises;

// What one query asks for, independent of the runtime that sends it (`QueryOptions`, the
// default timeout, the consolidation a requester transmits and applies). Moved down from
// `wz-runtime-tokio`, which re-exports it, so a session on any runtime asks with one set of
// rules.
#[cfg(feature = "alloc")]
pub mod query_options;

// How a declaration names its key on the wire: the key a retraction names, and the form of a
// matching Interest. Moved down from `wz-runtime-tokio`, which re-exports both, so a C ABI over
// the cooperative engine hands them to an engine without naming that one. Unconditional, as
// [`session_tables`] is: their rows keep the key a retraction names; the Interest's form, which
// keeps text of its own, comes with `session-matching`, and so with `alloc`.
pub mod declare_form;

// §5.19 — predefined Encoding constants + the MIME id<->str table, the wz mirror
// of zenoh's high-level Encoding API (the convenience layer the encoding-* atoms
// name, on top of the active `pubsub-encoding` wire field). FOUNDATIONAL
// (always-on, no cfg toggle — encoding identity is a data value, not a
// composable code path). Gated on `alloc` (it builds the `String`-bearing
// `sample::EncodingHint`).
#[cfg(feature = "storage-profile")]
pub mod encoding;

// zid <-> zenoh `ZenohId` Display hex — the SSOT recipe for rendering a
// length-trimmed wire zid as the string zenoh prints (and parsing it back).
// FOUNDATIONAL (always-on under `alloc`); `storage_replication` re-exports it,
// and the admin space (§5.23) reads it without the storage gate. Gated on
// `alloc` (it builds a `String`).
#[cfg(feature = "storage-profile")]
pub mod zid_hex;

// R311y50 — the SSOT JSON string-literal escaper shared by the hand-rolled
// (no `serde_json`) admin / config JSON emitters (`adminspace`, `config`, the C
// library's admin space). It needs no allocator, so no cfg gates it: every emitter reaches it.
pub mod json;

// The start of a long text, cut at a character: what a reader shows of a value longer than it was
// asked for. Unconditional, because it needs nothing.
pub mod utf8_prefix;

// One document, two encodings: the structured writer (`doc_out::DocOut`) a
// dissection document is written through, with a JSON and a CBOR encoding
// behind it that are the same document (RFC 8949 §6.2). Gated on `alloc` and
// not on `dissect`: the capture layer writes documents that need no walker
// (the census, the frame-check documents, the envelope every document opens
// with) through it too, in builds that have no walker. A comment and not an
// outer `///` doc: a module with both has its inner `//!` doc's links resolved
// from this scope, where `DocOut`, `JsonOut`, `CborOut` and `cbor` are not.
#[cfg(feature = "alloc")]
pub mod doc_out;

// R311y842 — the READ direction of [`json`]: a hand-rolled JSON5 reader, so
// the stock zenoh config an operator already holds is an INPUT to wz rather
// than only ever an output of it. `alloc`-only, same as its emit twin.
#[cfg(feature = "alloc")]
pub mod json5;

// The walk of the objects and lists a document's reader knows, over the same grammar and with no
// tree, and the one reader of a list of rows.
#[cfg(feature = "alloc")]
pub mod json5_rows;

// R2824 — the grammar of `json5` with no allocator: the scans both the tree
// builder and the no-heap readers walk, so there is one JSON5 in this crate.
// Unconditional, because it needs nothing.
pub mod json5_lex;

// R2830 — the connection-retry schedule (zenoh's `ConnectionRetryConf`),
// moved from wz-runtime-tokio so the MCU connection manager re-dials on the
// same arithmetic the AP's re-dial substrates use. Unconditional: it needs
// nothing but `core`.
pub mod retry_period;

// The list of endpoints a node holds sessions with, with no allocator. Filled by upstream's
// `connect/endpoints` config write (the wz-admin crate's `admin_connect`, whose
// `adminspace-write` turns this feature on) or by a firmware that dials a router it was built to
// know; nothing in it is the admin space's, so it has a feature of its own.
#[cfg(feature = "connect-endpoints")]
pub mod connect_endpoints;

// §5.23 — the admin space of a node is the wz-admin crate's since the server-layer split (steps 6
// and 7): the `@/<zid>/<whatami>/**` keys and the `local_data` view (`adminspace`), the buffers
// an admin reply is built in (`admin_reply`), the config-space membership (`admin_config_space`)
// and the `connect/endpoints` config write (`admin_connect`), under the features of the same
// names there. This crate keeps what those modules read and never names the crate above it.

// The keys wz puts on the wire that upstream does not, under the one root of wz's interfaces.
// Documented in its own `//!`; a plain comment here for the reason noted at `event_ring`. Not
// behind `alloc`: an admin space with no heap names the surface leg from here too.
pub mod wz_root;

// Shared slice-based VLE decoder (the `SceCursor::read_vle_u64` borrowed-slice
// twin) — the SSOT for parsing a varint out of an already-buffered ext body.
// `pub` for the `read_zbuf` / `write_zbuf` "one zenoh ZBuf" framing primitive,
// consumed across the crate boundary by the AP-only pubkey auth method (the
// VLE u64 helpers stay `pub(crate)`); the rest is crate-internal.
#[cfg(feature = "storage-profile")]
pub mod vle;

// R311y68 — `ext-pubsub-serde-codec` (§5.25): the Zenoh Serialization
// Format codec (`z_serialize` / `z_deserialize`), the leaf prerequisite
// for the advanced pub/sub miss-detection heartbeat. Reuses the
// [`vle`] VLE SSOT for its `VarInt` length prefix. The `= ["alloc"]`
// feature implies `alloc`, so the gate subsumes the allocator need.
#[cfg(feature = "ext-pubsub-serde-codec")]
pub mod serde_codec;

// The serialization format's rules over any storage (a `Sink` written, a `Source` read): the bytes
// of a number, a `VarInt` and a `bool` by the SCE documents, which `serde_codec` writes into a
// `Vec<u8>`, zenoh-ext into `ZBytes`, each C ABI's serializer into its writer and an image without
// an allocator into storage it lends. In every build: every C ABI serializes, held to the process's
// quota here.
pub mod serde_format;

// R74 / R311di-11 — `NetworkMessage` application-layer envelope batch
// + `parse_frame_payload` dispatcher. Uses `Box<Request>` etc. so
// gated on `alloc`. Body variants (Request / Push / Response /
// ResponseFinal / Declare) are individually `codec-*`-gated per the
// 3-stage feature-forwarding chain. The `Oam`, `Interest`, and
// `Unknown` variants stay unconditional. Re-exported from
// wz-runtime-tokio at `crate::session_glue::NetworkMessage` for
// callsite compatibility with the query / declare / tests modules.
#[cfg(feature = "storage-profile")]
pub mod network_message;

// The facts of one message an interceptor chain judges, read off a record the receive lent or
// off a message held whole: the one input of a policy, whichever side of the session asks it.
#[cfg(feature = "alloc")]
pub mod judged;

// R3011 (open-debt item 850) — the data-plane owned wire types
// (`PushOwned`, `RequestOwned`, `ResponseOwned` and their bodies) spelled at
// the storage profile a receive path hands up, under the short names the
// generated types have.
#[cfg(feature = "storage-profile")]
pub mod wire;

// R76 / R83 / R311di-12 — `DriverLoopOutcome` + `IterationEvent`
// driver-loop observer surface.
// Runtime-agnostic; the wz-runtime-tokio side keeps the concrete
// `poll_and_dispatch_one` + `drive_session_until_terminal` loop
// machinery that constructs these values.
#[cfg(feature = "storage-profile")]
pub mod driver_loop;

// R311y784 / R311y787 — the multicast departure observer surface
// (`MulticastPeerLost` / `MulticastPeerLostReason`).
// Authored inside [`driver_loop`] and moved out of it: the types are
// allocation-free, but their PRODUCER is `multicast_dispatch`, which
// compiles on the no-alloc MCU profile where the alloc-gated `driver_loop`
// does not exist — so the observer surface is UNGATED and `driver_loop`
// re-exports it for the alloc-side consumers.
//
// (`multicast_dispatch` is a code span, not an intra-doc link: it is
// `session-multicast`-gated and absent from the default-feature rustdoc run
// Layer C1bz measures.)
pub mod multicast_peer_lost;

// Inbound transport-frame decode SSOT (`parse_inbound` + `InboundFrame`)
// and the FSM-event projection
// (`inbound_to_fsm_event`). Hoisted from `wz-runtime-tokio::session_glue`
// so both runtime profiles (tokio AP + lwIP MCU) decode through one
// source — the MCU `#![no_std]` profile cannot depend on the tokio crate.
// `InboundFrame` carries owned `Vec` buffers, so alloc-gated like
// `network_message` / `driver_loop`; the no-alloc borrowed-decode variant
// is a deferred follow-up. `inbound_to_fsm_event` is additionally gated on
// `session-unicast` (it names the generated FSM event enum).
#[cfg(feature = "storage-profile")]
pub mod inbound;

// The flags a data send reads before any lock: a link's [`send_gate::SendGate`] and a
// session's [`send_gate::Latch`] for a close ordered for congestion. Unconditional, no_std and
// no_alloc: a gate is an `AtomicBool`, which every target the crate builds for loads and
// stores, and a latch is the runtime's flag ([`runtime_cell::FlagCell`]).
pub mod send_gate;

// The flags and words a session's holders write without a lock, as an atomic or as a cell,
// whichever the runtime's concurrency asks for. Unconditional, no_std and no_alloc.
pub mod runtime_cell;

// The 64-bit atomic word of every target, the core's or one critical section an access where the
// target has none. Unconditional, no_std and no_alloc. Documented in its own `//!`.
pub mod atomic64;

// A face's link held by value in its row, the generational handle every other holder keeps on it,
// and the row whose resolves count their holds where the holders share no lock. Unconditional,
// no_std and no_alloc, as the words it is made of are.
pub mod row_link;

// The counts, which only rise, that a put's plan is checked against under the lock.
// Unconditional, no_std and no_alloc.
pub mod rising_count;

// The bodies of the proposed transport machine's two seams, over the interfaces SCE generates
// from their documents, each proved by `sce-codegen formal seams`
// (docs/formal/transport/seams.json). No runtime path calls them yet. Unconditional, no_std and
// no_alloc.
pub mod seams;

// A link's row its session owns by value, the generation its sends resolve moved by a
// replacement, for a runtime whose senders share no lock of the session's. Unconditional, no_std
// and no_alloc.
pub mod owned_row;

// The word a link's lease and keep-alive due lies in, lent by the table of links that outlives
// it. Unconditional, no_std and no_alloc.
pub mod due_word;

// The word a link's promises of room are counted in, owned by the row that holds the link and lent
// to it, so a permit outlives the link it was promised on. no_alloc.
#[cfg(all(
    feature = "storage-profile",
    feature = "room-promises",
    target_has_atomic = "ptr"
))]
pub mod promise_word;

// What is left of a session's close, lent to the links whose sends wait in their calls. no_alloc.
#[cfg(all(target_has_atomic = "32", target_has_atomic = "ptr"))]
pub mod close_time;

// The read half of a face's row: when the face is next due, and the marks a walk of many rows
// reads, each a word written by its fact's one holder and read with no lock. Unconditional,
// no_std and no_alloc.
pub mod face_read;

// A session's timers: the entries of its dues and the one bound its reads wait for in their
// place. Unconditional, no_std and no_alloc.
pub mod session_timers;

// The outbound frame buffer seam (ARCHITECTURE section 9.1): [`tx_buf::Layout`]
// is what every outbound encoder writes to, laid over the bytes of a record or a
// slot ([`tx_buf::over_slice`]) or appended to a vector (`tx_buf::over_vec`). No
// allocation and no runtime, so it is unconditional; only the vector form
// needs `alloc`.
pub mod tx_buf;

// A slot a link lent for one outbound frame, as a [`tx_buf::TxBuf`]: the
// session half of `BoxedLinkDriver::tx_lend` (ARCHITECTURE section
// 9.1, "the codec writes directly into a pool slot"). It allocates nothing
// itself (it is a pointer into memory the link owns) and is gated with
// `link`, the module that defines the link driver trait it borrows.
#[cfg(feature = "storage-profile")]
pub mod tx_lease;

// The transmit ring of one link (docs/design/link-tx-ring.md): records a session reserves, writes
// in place and commits, and its link writes to the wire. No allocation; gated with `link`, whose
// count of the lends a session holds at once bounds its records.
#[cfg(feature = "storage-profile")]
pub mod tx_ring;

// The send lanes of a session (docs/design/link-send-lane.md): what waits for each link or group, in
// records laid in chunks of one store and written by one writer at a time.
#[cfg(feature = "storage-profile")]
pub mod send_lane;

// Outbound `T_MID_FRAME` envelope encoders (`encode_frame_envelope` +
// the `encode_frame_with_*` family) hoisted from
// `wz-runtime-tokio::session_glue` so the session action layer shares
// one outbound encode SSOT across the tokio (AP) and lwIP (MCU)
// profiles. Owned `Vec` output, so alloc-gated like `inbound` /
// `network_message`.
#[cfg(feature = "storage-profile")]
pub mod frame_encode;

// Outbound transport-handshake / close / keepalive frame encoders
// (`encode_init` / `encode_open` / `encode_close` /
// `encode_keep_alive`) hoisted from
// `wz-runtime-tokio::session_glue` so the session action layer shares
// one transport-message encode SSOT across the tokio (AP) and lwIP
// (MCU) profiles. Owned `Vec` output, so alloc-gated like
// `frame_encode`; additionally gated on at least one t_msg emitter
// feature so the module is absent (rather than empty) under a
// data-plane-only subset (R311kx adds `transport-keepalive` to the
// union — its `encode_keep_alive` is a const 1-byte header, no codec
// body).
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "transport-keepalive"
    )
))]
pub mod handshake_encode;

// The handshake's transport messages as `handshake_encode` writes them and
// `inbound` reads them, against the documents that state each whole message.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-keep-alive",
    feature = "transport-keepalive"
))]
mod transport_message_parity;

// The scouting messages as `scout_responder` writes them and
// `scouting_message` reads them, against the documents that state each
// whole message.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-scout",
    feature = "codec-hello"
))]
mod scouting_message_parity;

// The Frame and Fragment headers as `frame_encode` writes them and `inbound`
// reads them, against the documents that state each header.
#[cfg(all(
    test,
    feature = "transport-qos",
    feature = "reassembly",
    feature = "codec-fragment"
))]
mod transport_header_parity;

// Item 895 — transport messages written from EXPLICIT fields (every semantic
// field set by the caller, every derived byte computed here) and the stream
// prefix a link puts in front of them. The session TX path's
// `handshake_encode` / `frame_encode` decide things a session decides; this is
// the same wire for a caller that decides everything itself. Behind its own
// feature because it selects the writers' codecs as a set.
#[cfg(feature = "transport-compose")]
pub mod transport_compose;

// R311y816 — the Open-body `initial_sn` derivation (zenoh `compute_sn`),
// the ring origin an OpenSyn / OpenAck announces and the TX counter is
// seeded from. Gated on `codec-open-body` alone: it is the Open body's own
// field, it needs no allocator, and the `sha3` dependency rides the same
// feature so a profile without the Open body (the multicast-only MCU
// artifact the Layer Q footprint gate measures) links no Keccak.
#[cfg(feature = "codec-open-body")]
pub mod initial_sn;

// Outbound pub/sub `Push` network-message builders (`build_push_*` +
// the `_with_meta` family) hoisted from
// `wz-runtime-tokio::session_glue` so both runtime profiles share one
// Push-builder SSOT. Owned `Vec` output (alloc-gated) and `codec-push`
// gated — the whole module is dead under a subset that does not compose
// the pub/sub data plane.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub mod push_build;

// A Push a router received, encoded once for its fan-out to leaf sessions: the extensions and
// body every session shares, behind the key expression of the form each is sent. Owned `Vec`
// output (alloc-gated) and `codec-push` gated, as `push_build` is. A plain comment, not an
// outer doc: the module documents itself, and rustdoc would resolve its own links from here.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub mod encoded_push;

// A literal-keyexpr `Put` as the codec's BORROWED `Push` over the caller's own text
// and bytes: what a send with no allocator encodes where the heap profile builds
// `push_build::build_push_literal`'s owned message. One composition for the unicast
// lend-only send and the multicast no-allocator TX. `codec-push` gated.
#[cfg(feature = "codec-push")]
pub mod lent_push;

// The payload of a Put body and the one rule that picks between its two wire
// layouts (a length and bytes, or the slices a shared-memory Put carries).
// `MsgPutOwned` holds the chain and the payload as one of two arms; every site
// that builds or reads a Put's payload or chain goes through here. Gated
// on either Put-carrying codec: a Push body and a Reply body both hold one.
// R3044 -- and on the Query's, whose value is the same list of slices after the
// same marker and is read by the same walk (`collect_slices`).
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-request"
    )
))]
pub mod put_payload;

// Shared codec-agnostic `Wireexpr` constructors (`literal_wireexpr`) — the
// SSOT a forwarder normalizes an aliased keyexpr through before it crosses a
// link without the inbound alias table (c3c-3 B1). Relocated out of
// `push_build` so the Request forward path reuses it without the Push codec;
// `alloc`-gated only (owned-string output).
#[cfg(feature = "storage-profile")]
pub mod wireexpr_build;

// Shared `ext_nodeid` routing-context chain codec (P4 routing) — the SSOT
// for the `zextz64!(0x3, true)` NodeId extension Push and Declare both carry,
// plus the per-entry chain `Z`-bit normalisation. `push_routing_context` /
// `declare_routing_context` / `request_routing_context` / `push_build`
// delegate here instead of each re-implementing the chain edits (R311ru
// consolidation of the prior triplication).
//
// R311y801 — gated on `alloc` ALONE. It used to additionally require one of
// `codec-push` / `codec-declare` / `codec-request` / `codec-response`, which
// named its callers rather than its needs: every type this module touches
// (`ExtEntryOwned`, `ExtZint`, [`ext_header`]) is ungated. The narrower gate
// became wrong when `interest_build` — which carries NO codec gate, mirroring
// the ungated `frame_encode::encode_frame_with_interest` — started stamping
// the `ext_qos` chain, so an `alloc`-only build reached a chain edit that did
// not exist. Widening costs nothing: the items are `pub`, so no configuration
// gains a dead-code finding.
#[cfg(feature = "storage-profile")]
pub mod ext_nodeid;

// A list a message holds, kept within its bound as a type: how this crate reads, makes and edits
// one.
#[cfg(feature = "storage-profile")]
pub mod held_list;

// The timestamp stack a Push, a Request or a Response may carry (extension `0x7`): the bytes of
// its body, and its place in a chain of extensions. What a node records in it, and with what
// clock, is the host's.
#[cfg(feature = "pubsub-ts-stack")]
pub mod ts_stack;

// The number a put carries where its session sends it both on a link and to a group, and what a
// session that hears a node both ways keeps of the numbers it heard.
#[cfg(feature = "group-link-once")]
pub mod way_number;

// QueryableInfo (`complete` / `distance`) extension on a DeclareQueryable
// (P4 routing, QueryTarget::BestMatching) — `read_queryable_info` /
// `set_queryable_info` over the body's ext chain, a thin projection of the
// shared [`ext_nodeid`] z64-chain SSOT. Gated on `storage-profile` +
// `codec-declare` (the carrier codec); the two functions over the owned chain
// need `alloc`, the packing and the borrowed read do not.
#[cfg(all(feature = "storage-profile", feature = "codec-declare"))]
pub mod queryable_info;

// Push routing-context source `node_id` (P4 routing, linkstate port step
// c3c-1): `read_push_source` / `set_push_source` over the Push `ext_nodeid`
// extension — the data-plane forward seam naming the spanning-tree root a
// linkstate-peer floods a message along. `codec-push` gated (the data plane
// the routing context rides) and owned `Vec` output (alloc-gated).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub mod push_routing_context;

// The Push a router routes, lent where its frame lies or held whole, and the facts a route reads
// off either form.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub mod routed_push;

// OAM carrier for the linkstate-peer topology exchange (P4 routing,
// linkstate port step c1): `build_linkstate_oam` wraps a `LinkStateList`
// as an `OAM_LINKSTATE` network message, `try_parse_linkstate_oam`
// extracts one back. `codec-linkstate` gated (AP/full-node routing,
// absent from the MCU footprint); owned `Vec` output (alloc-gated).
#[cfg(all(feature = "alloc", feature = "codec-linkstate"))]
pub mod linkstate_oam;

// Declare routing-context source `node_id` (P4 routing, linkstate port step
// c3c-3 atom3a): `read_declare_source` / `set_declare_source` over the
// Declare `ext_nodeid` extension — the control-plane forward seam naming the
// spanning-tree root a linkstate-peer floods a SOURCED subscription
// declaration along (the Declare twin of `push_routing_context`).
// `codec-declare` gated (the declaration carrier the routing context rides)
// and owned `Vec` output (alloc-gated).
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
pub mod declare_routing_context;

// Declare `ext_keyexpr` extension (P4 routing, c3c-3 debt A1 — subscription
// lifecycle): `build_ext_keyexpr` / `read_ext_keyexpr` over the
// `_z_decl_ext_keyexpr` keyexpr extension a SOURCED `UndeclareSubscriber`
// carries — the keyexpr IS the sourced-subscription identity (`id == 0`), so a
// transit linkstate peer resolves which interest to withdraw from this ext.
// `codec-declare` gated; the builders and readers over the owned chain are
// alloc-gated, the layout constants and the borrowed resolve are not.
#[cfg(all(feature = "storage-profile", feature = "codec-declare"))]
pub mod declare_ext_keyexpr;

// Declare `ext_qos` extension (R311y801): `QOS_DECLARE` /
// `read_declare_qos` / `set_declare_qos` over the `zextz64!(0x1, false)` QoS
// extension zenoh stamps on the Declare ENVELOPE — `Priority::Control` plus
// `CongestionControl::Block`, the class that keeps a declaration out of the
// drop-on-congestion band. Every Declare envelope a stamped session writes carries it; the
// module owns the value, the header byte and the omit-on-DEFAULT rule.
// `alloc`-gated only — the Interest arm rides the SAME extension (upstream's
// Interest codec compares against `declare::ext::QoSType`), and
// `wz_codecs::interest` carries no codec feature gate; the `DeclareOwned`-typed
// items inside are `codec-declare`-gated individually.
#[cfg(feature = "storage-profile")]
pub mod declare_ext_qos;

// Outbound INTEREST network-message builders
// (`build_interest_liveliness_subscriber` / `_get` / `build_interest_final`)
// hoisted from `wz-runtime-tokio::session_glue`. `InterestOwned` output, so
// alloc-gated; the builders carry no codec feature gate (mirroring the
// ungated `frame_encode::encode_frame_with_interest`).
#[cfg(feature = "storage-profile")]
pub mod interest_build;

// Outbound RESPONSE-FINAL network-message builder
// (`build_response_final`). Separate from `response_build` because
// `codec-response-final` is an independent feature from `codec-response`.
#[cfg(all(feature = "alloc", feature = "codec-response-final"))]
pub mod response_final_build;

// Fixed-memory step S9d -- the control messages written from the caller's own
// text, ready to encode into the slot a link lends: every declaration by its one
// writer (`LentDeclaration`), and an `Interest` and a `ResponseFinal` by theirs
// (`LentInterest`, `ResponseFinalOf`), where `interest_build` and `response_final_build` make
// the owned mirror and encode that. The module's tests hold a declaration to a
// peer's and to zenoh-pico's bytes, and the rest to their builders. The Declare
// family is `codec-declare`-gated and the `ResponseFinal` writer
// `codec-response-final`-gated.
#[cfg(feature = "storage-profile")]
pub mod lent_control;

// Fixed-memory step S9e -- a reply a queryable made, written as the codec's
// BORROWED `Response` from the parts it was described by ([`reply_stage::ReplyParts`]),
// where `QueryReply::into_response` makes the owned mirror (a copy of every field,
// twice) and encodes that. Byte-equal to it, which the module's tests hold for every
// combination the parts can describe; a node with no allocator ([`slot_observer`])
// writes each reply through it where it is made.
#[cfg(all(feature = "storage-profile", feature = "codec-response"))]
pub mod lent_response;

// The one buffer an outbound message is written over: a window of the record it is sent from, a
// closure in turn, or a count. [`tx_buf`] exports it, so a writer of another crate names it there.
mod lent_layout;

// A `get` written into the slot its link lends from its borrowed description
// ([`query_parts::GetParts`]), with nothing allocated. Byte-equal to the owned builder, which
// the module's tests hold for every combination its description can state.
#[cfg(all(feature = "storage-profile", feature = "request-query"))]
pub mod lent_request;

// What a `get` asks, every field borrowed: the one description a query is written from on a
// link, read from a program's options or from a session API's metadata.
#[cfg(feature = "storage-profile")]
pub mod query_parts;

// R310.5a / R311di-13 — `resolve_wireexpr` peer-keyexpr-table
// lookup shared across the four remote-declaration registries.
// Pure HashMap + Wireexpr projection; alloc-gated (returns
// `Option<String>`).
#[cfg(feature = "storage-profile")]
pub mod wireexpr_resolve;

// The key expressions a session declared, by the id it gave each: the session's own id space,
// kept once, by the link that declares them or by the session for all its links.
#[cfg(feature = "storage-profile")]
pub mod declared_keyexprs;

// R311di-14+ — application-layer remote-declaration registries
// (liveliness / subscriber / queryable / liveliness_subscriber).
//
// R311gb (Track 2 no-alloc gating) — un-gated from `alloc`: each
// registry's control plane (the `BoundedVec` observer lists +
// `on_*_declared_sink` installers + the no-heap fire entries
// `dispatch_declared_borrowed` / `dispatch_undeclared`) compiles on the
// MCU no-heap profile. The wire-dispatch entry points
// (`dispatch_declare` / `dispatch_messages` consuming owned
// `DeclareOwnedVariant` / `NetworkMessage`) and the peer-`declared`
// membership table (`HashMap` + `has_matching`) stay
// `all(codec-declare, alloc)` / `alloc`-gated per sub-module. The
// `local_token` declarer-side responder + `liveliness_sample` /
// `liveliness_subscriber` keep their `alloc` gates pending their own
// Track 2 sub-round.
pub mod declare;

// R311du — application-layer local subscriber registry
// (`SubscriberRegistry` + `SubscriptionId`): the keyexpr callbacks the
// application registers so an inbound `Push` fires them. The dispatch
// arms gate on `codec-push` (they consume wz-codecs `Push` records).
// Runtime-agnostic (`FnMut + Send`, no async), so the same registry
// serves the tokio (AP) and lwIP (MCU) runtimes.
//
// R311gb (Track 2 no-alloc gating) — un-gated from `alloc`: the
// control plane (the `BoundedVec` subscriber table + `BoundedString`
// patterns + `register` / `unregister` / matching) compiles on the
// MCU no-heap profile. The wire-dispatch surface (`dispatch_push` /
// `dispatch` / `local_publish` / `absorb_declare` consuming owned
// `PushOwned` / `NetworkMessage` / `Sample`, plus the
// `peer_keyexpr_table` / `own_zid` wire-state fields) stays
// `alloc`-gated per the Track 2 borrow boundary — the no-heap fire
// path (borrowed `SampleRef` dispatch) lands in a later sub-round.
pub mod pubsub;

// R311ek — shared `source_info` extension-body encoder
// (`encode_source_info_ext_body` + the `pub(crate)` VLE primitive it
// shares with `response_build`'s responder encoder). Alloc-only, no
// codec-feature gate: the encoder is consumed by both the `codec-push`
// body-extension path and the `codec-response` responder path, so it
// must be reachable in a `codec-push`-only subset. Relocated out of the
// `codec-response`-gated `response_build` module to close the
// arbitrary-composition gap (north-star mechanism ①).
#[cfg(feature = "alloc")]
pub mod source_info_ext;

// SSOT for the attachment extension wire shape. Gated on the
// `attachment-bytes` catalog primitive that the `pubsub-attachment` /
// `query-attachment` consumer features select; owns the one encode /
// decode pair the Push / Query × encode / decode sites previously each
// re-derived. Sibling of `source_info_ext`. A build without a heap holds the
// reader of an attachment where its frame lies; the rest is the heap's.
#[cfg(feature = "attachment-bytes")]
pub mod attachment;

// SSOT for the Query body VALUE extension wire shape (the querier's attached
// `payload` + `encoding`, the "Q_B / Q_E" wire codec slots). Gated on the
// `query-value` catalog primitive that the querier `RequestQueryBuilder::
// query_value` (encode) and the queryable `query::extract_query_value`
// (decode) select; owns the one encode / decode pair for the
// `(0x3, ENC_ZBUF, ExtZbuf body = encoding || payload)` value ext. Sibling of
// `source_info_ext` (0x01) and `attachment` (0x05) — the three Query body exts.
#[cfg(all(feature = "alloc", feature = "query-value", feature = "request-query"))]
pub mod query_value_ext;

// SSOT for the Z_EXT_AUTH establishment extension wire shape. Gated on the
// `session-extauth` catalog primitive (AP-only — zenoh-pico has no auth);
// owns the one encode / decode pair for the `(0x3, ENC_ZBUF, ExtZbuf body)`
// auth ext on the Init / Open carrier. Sibling of `attachment` (same ExtZbuf
// shape, distinct carrier + ext id space). The method-agnostic dispatch and
// the concrete methods (usrpwd / pubkey) are follow-on atoms consuming it.
#[cfg(feature = "session-extauth")]
pub mod extauth;

// SSOT for the Z_EXT_LOWLATENCY establishment ext (`transport-lowlatency`) —
// the wz mirror of zenoh `init::ext::LowLatency` / `open::ext::LowLatency`
// (`zextunit!(0x5,false)`). The codec layer (the `0x5` unit ext + the peer-offer
// projector); the per-session `is_lowlatency` runtime state, the offer/`&=`
// negotiation, and the lean no-Frame tx / rx data path live in `session_actions`
// / `drive`.
// R311xr — SSOT for the zero-payload UNIT capability-ext mechanism (encode +
// presence-detect) shared by the lowlatency / compression / shm establishment
// negotiations; each per-capability module keeps its named id + wrapper and
// delegates the identical mechanism here.
// R311y578 — `reassembly` / `transport-fragmentation` joined the gate: the
// Fragment chain-boundary markers ([`extfragment`], ids `0x2` / `0x3`) are
// unit exts in the Fragment message's own id space and share the identical
// encode + identity-detect mechanism, so they delegate here rather than
// re-deriving the third copy of it.
#[cfg(any(
    feature = "transport-lowlatency",
    feature = "session-extcompression",
    feature = "transport-shm",
    feature = "transport-qos",
    feature = "reassembly",
    feature = "transport-fragmentation"
))]
pub mod unit_ext;

// R311y578 — SSOT for the `T_MID_FRAGMENT` message's OWN ext id space: the
// `0x2 First` chain-start marker and the `0x3 Drop` chain-abandon marker
// (zenoh `fragment::ext::{First,Drop}`). The TX emit has carried `First`
// since R311y206; this module is where the RX INTERPRETATION reads both,
// and where the reassembly Router's chain-boundary rules anchor.
#[cfg(any(feature = "reassembly", feature = "transport-fragmentation"))]
pub mod extfragment;

// A version-bearing message of another protocol version, as far as the layout
// this reader shares with it reads (an Init, a Join, a Scout or a Hello the
// observer refuses as a foreign version). A comment and not an outer `///` doc,
// so the module's own `//!` doc resolves its links in its own scope.
#[cfg(feature = "alloc")]
pub mod foreign_version;

// R311y578 (G2) — the PASSIVE session-context tracker: the observer-side
// counterpart to `session_actions`'s participant state. Folds BOTH sides'
// Init offers (a participant computes only its own half), tracks the phase
// that decides when the stream reframes to the lowlatency 4-byte prefix, and
// de-frames each direction's byte stream into decoded transport messages.
// No I/O: capture ingest is a layer above.
#[cfg(all(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-frame"
))]
pub mod passive;

// R311y752 (carry N12) — the container decoded messages are held in, moved down
// from `wz-capture::messages`. Gated exactly as `passive` above, because that is
// where `PassiveFrame` comes from and this module is a list of them plus the
// discard receipt and census that share its privacy boundary.
//
// DELIBERATELY UNDOCUMENTED ON THIS LINE, and the reason is R311y724's: an outer
// `///` on a `mod` declaration is concatenated with the module's own `//!` docs
// and the merged block then resolves its intra-doc links in THIS scope, so every
// link the module makes to its own items reds under C1bz's zero broken-link
// budget. The module's note is in its own file.
#[cfg(all(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-frame"
))]
pub mod passive_messages;

// Open-debt item 924 — the chunked log the message lists and the capture
// layer's TCP run map are both kept in. Undocumented on this line for the
// reason the module above gives; its note is in its own file.
#[cfg(feature = "alloc")]
pub mod chunk_log;

// Open-debt item 924, D10 — the log of rows of 64-bit columns, kept by frame of
// reference, that the TCP run map and the message lists' entries are held in.
// Undocumented on this line for the reason the module above gives.
#[cfg(feature = "alloc")]
pub mod column_log;

// Open-debt item 924, step 5 — an ordered map in sorted chunks whose every byte is
// counted. Undocumented on this line for the reason above.
#[cfg(feature = "alloc")]
pub mod sorted_chunks;

// An ordered map and set in one sorted `Vec`, for the small tables of the library's crates.
// Undocumented on this line for the reason above.
#[cfg(feature = "alloc")]
pub mod sorted_vec;

// Open-debt item 924, step 5 — the arithmetic a holder's memory report shares.
// Undocumented on this line for the reason the module above gives.
#[cfg(feature = "alloc")]
pub mod heap_account;

// The earliest instant a front-trimmed list holds, kept as its rows come and go,
// which the message lists and a capture's scouting lists keep. Undocumented on
// this line for the reason the module above gives.
#[cfg(feature = "alloc")]
pub mod oldest_instant;

// Open-debt item 924 — the unit log a message list reads its datagrams' bytes
// from, and a capture's scouting list its messages'. Gated as that list is.
#[cfg(all(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-frame"
))]
pub mod byte_log;

// A unit's bytes with its bodies let go, for the message list that keeps rows
// past its holder's byte ceiling. Gated as that list is.
#[cfg(all(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-frame"
))]
mod unit_skeleton;

// R311y579 (G3 + G6-serde) — the LEAF-SCALAR field walker: a dissection that
// reports, per scalar, the byte span it was decoded from, in a wz-owned view
// model that can carry `serde` derives the codegen'd mirrors cannot. Gated on
// `dissect`, which selects the whole codec-* MID space on purpose: an observer
// reads every message it sees and encodes none.
#[cfg(feature = "dissect")]
pub mod dissect;

// The same messages read from their first bytes, for a reader that shows the
// start of a large payload and must not pay for its end.
#[cfg(feature = "dissect")]
pub mod unit_front;

// The field tree as a selector's path sees it, and the declared shape of every
// tree [`dissect`] can produce.
#[cfg(feature = "dissect")]
pub mod dissect_schema;

// A reproducible source of message-shaped bytes, for the property tests that
// walk every shape the dissection can produce.
#[cfg(feature = "dissect")]
pub mod wire_noise;

// R311y585 (A4) — the OBSERVER's per-direction key-expression tables.
//
// A participant keeps one table per link (the peer's ids) because the other
// number space is its own. An observer has neither and must rebuild both,
// then pick between them with the wire expression's `M` bit. Gated with the
// dissect surface, whose consumers are the ones that need a path rather than
// a number.
#[cfg(all(feature = "dissect", feature = "codec-declare"))]
pub mod passive_keyexpr;

// R311y578 — SSOT for the `0x7` PATCH establishment ext: the protocol patch
// LEVEL wz announces (R121f1) and, newly, the peer's half plus the `min()`
// negotiation over it. The negotiated level is the sole gate on the
// `extfragment` chain-boundary rules (zenoh
// `PatchType::has_fragmentation_markers`), so reading it is a precondition
// for honouring the markers without refusing every patch-0 peer's chains.
pub mod extpatch;

// What an Init ext chain OFFERS for QoS, read the way upstream reads it: the
// unit `QoS`, the z64 `QoSLink` and the `QoSLink` body that says "no QoS". It
// is the one question a session's `qos` is the `&=` of. UNGATED, unlike
// `extqos`, which sends and negotiates: the passive observer folds both Inits
// of a handshake in a build that selects no QoS feature, and `extqos` reads
// through this module so that the two cannot disagree.
pub mod extqos_offer;

// SSOT for the `0x8` REGION-NAME establishment ext — a node's region
// identity, announced on Init and read off the peer's. The pin GREW this
// extension (it is absent from the 1.5.0 establishment `ext/` tree), and
// zenoh is its only reference: zenoh-pico has no region identity at all.
pub mod extregion;

// The `0xF` KEY-TABLE establishment ext, wz's own: the digest of the key ids the build was made
// with, announced on Init and read off the peer's, which decides per link whether a key of the
// table is named by its id there (`static-key-ids`); and the `0xE` DICTIONARY one, of the key-id
// dictionary a session was opened with (`shared-key-ids`).
#[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
pub mod extkeytable;

// The `0xC` LINK-TAG establishment ext, wz's own, on the four messages of a datagram link's
// handshake and on its Close: by it neither end is ended by a late Close of another session of the
// same addresses (`datagram-close-tag`).
#[cfg(all(feature = "storage-profile", feature = "datagram-close-tag"))]
pub mod link_tag;

// How several divide a store of a fixed size, a floor to each and the rest lent: the chunks of a session's
// send lanes, and the windows a receiver gives its senders.
#[cfg(any(feature = "storage-profile", feature = "receiver-credit"))]
pub mod lent_share;

// How far each receiver of a link or a group lets its sender write, as the sender counts it and as
// the receiver gives it, and the `0xD` extension the two say it by (`receiver-credit`).
#[cfg(feature = "receiver-credit")]
pub mod receiver_ledger;

// SSOT for the `0x7` REMOTE-BOUND ext on the OPEN messages and for the region
// a unicast session lands in — `sessions[].region` in `local_data`. Added by
// the pin with its gateway plane; zenoh is its only reference.
pub mod extbound;

// Which region a remote lands in when a node partitions its south into
// subregions by rule: the pin's `compute_region_of` with its filters, whole.
// [`extbound::region_and_bound_of`] is the same question for a node on the
// `auto` preset. Pure and not yet called on a live session.
#[cfg(feature = "storage-profile")]
pub mod region_partition;

#[cfg(feature = "transport-lowlatency")]
pub mod extlowlatency;

// SSOT for the Z_EXT_QOS establishment ext (`transport-qos`) — the wz mirror
// of zenoh `init::ext::QoS` (`zextunit!(0x1,false)`). The codec layer (the 0x1
// unit ext + the peer-offer projector that also tolerates the z64 `QoSLink`
// form a priority-configured zenohd sends); the per-session `is_qos` state, the
// `&=` negotiation, the per-priority SN conduits, and the Frame ext_qos wire
// live in `session_actions` / `drive` / `inbound` / `frame_encode`.
//
// Under `session-extqos` (R311y506) the module also owns the z64 `QoSLink`
// half — the packed priority-range + reliability body and the DIRECTIONAL
// containment that negotiates it (acceptor: subset; initiator: superset).
#[cfg(feature = "transport-qos")]
pub mod extqos;

// SSOT for the transport-level batch COMPRESSION wrap (`transport-compression`)
// — the wz mirror of zenoh's per-batch lz4 codec (batch.rs). `compress_batch` /
// `decompress_batch` wrap the `[BatchHeader][payload]` the link layer length-
// frames, applied at the `send_wire` / `dispatch_datagram` seams.
#[cfg(feature = "transport-compression")]
pub mod compression;

// R311y9 — per-session transport byte/message counters (`transport-stats`) —
// the wz mirror of zenoh's `zenoh-transport` `stats` feature. Additive
// instrumentation counting wire bytes + messages at the `send_wire` (TX) /
// `dispatch_datagram` (RX) seams, with a public snapshot accessor. Off by
// default; the adminspace consumer stays P4.
// R311y810 — the MODULE is unconditional; only the counting half
// (`stats::TransportStats`, the atomics and the `inc_*` seams) is gated.
// `stats::TransportStatsReport` is a four-integer snapshot with no
// feature-dependent behaviour, and a consumer that carries one in a struct
// field must be able to name the type in EVERY feature combination — the same
// reason `locator::AnyLocator`'s `Serial` / `Unixsock` variants are
// unconditional while their backends are gated. Gating the type instead is how
// a cfg-gated pub struct field appears, which is the C1bf hazard class.
// (Code spans, not links: the counting half is gated and this doc is read in
// the default-feature rustdoc Layer C1bz measures.)
pub mod stats;

// R2821 — the pin's node-wide stats REGISTRY: transports and links as
// partitions of labelled families, collected and written as the OpenMetrics
// document a zenoh node built with `stats` serves on its admin metrics key.
// Pure data and encoding (`alloc` only, time supplied by the caller), so the
// runtime owns where it lives and how it is shared.
#[cfg(feature = "alloc")]
pub mod stats_registry;

// SSOT for the Z_EXT_COMPRESSION establishment ext (`session-extcompression`) —
// the wz mirror of zenoh `init::ext::Compression` (`zextunit!(0x6,false)`). The
// codec layer (the 0x6 unit ext + the peer-offer projector); the per-session
// `is_compression` state, the `&=` negotiation, and the lz4 data path live in
// `session_actions` / `drive` / `compression`.
#[cfg(feature = "session-extcompression")]
pub mod extcompression;

// SSOT for the scoped same-host SHM descriptor + the Put-body `ext_shm` 0x2
// marker + the [`extshm::ShmResolver`] no_std/std seam (`transport-shm`) — the
// wz mirror of zenoh's zero-copy SHM payload (a descriptor on the wire + an
// mmap'd segment off /dev/shm). The std POSIX segment lives in
// `wz-runtime-tokio::shm_provider` behind the resolver trait.
#[cfg(feature = "transport-shm")]
pub mod extshm;

// What a reader of an extension chain asks of one entry (identifier, encoding,
// the bytes of a plain ZBuf body), implemented by the generic entry and by the
// Query's own, so the attachment, source-info and value helpers shared across
// messages read either (R3044).
pub mod ext_view;

// The method-agnostic Z_EXT_AUTH dispatch kernel — the wz mirror of zenoh
// `establishment/ext/auth/mod.rs` (`AuthFsm`'s OpenFsm + AcceptFsm). Mux/demux
// of per-method sub-exts (keyed by method id) into / out of the auth ext
// across the four establishment stages, consuming the `extauth` outer codec +
// the `ext_chain` inner chain. Method state rides `&mut self` on the existing
// messages (no new FSM state, OQ-W10/W2). Concrete methods (usrpwd / pubkey) +
// the live handshake wiring are follow-on atoms.
#[cfg(feature = "session-extauth")]
pub mod auth_dispatch;

// The usrpwd dictionary's text read into the table a responder looks a user up in: the parse
// alone, without the method's hashing, so a reader of a node's document refuses a bad one
// without linking the method (`wz-auth` re-exports it).
#[cfg(feature = "session-extauth")]
pub mod usrpwd_dictionary;

// SSOT for the Z_EXT_MULTILINK establishment ext (`transport-multilink`) — the
// wz mirror of zenoh `establishment/ext/multilink.rs`. The 0x4 ext is UN-wrapped
// (NOT muxed through `auth_dispatch`): the single-method
// `extmultilink::MultiLinkDispatch` drives ONE `AuthMethod` (the ephemeral
// pubkey handshake, injected rsa-free from wz-runtime-tokio) across the four
// establishment stages and maps each `AuthSubExt` DIRECTLY to a 0x4
// `ExtEntryOwned` via the shared `auth_dispatch::AuthSubExt::into_ext_entry`
// SSOT (zenoh's `.transmute()`, id 0x1 -> 0x4, NO inner method-id frame). Gated
// on `transport-multilink` (which forwards `session-extauth`); the aggregation
// core (`MultiLinkSink` + the add-link decision) is a follow-on atom.
#[cfg(feature = "transport-multilink")]
pub mod extmultilink;

// The auth methods that plug into `auth_dispatch` (usrpwd, the wz mirror of zenoh's user and
// password method) are the server layer's, in the `wz-auth` crate, which is built on this one;
// nothing here names it (`scripts/lib/layer_direction_gate.py`).

// R311dv — Response-builder cluster (`build_response_{reply,err}_*`
// + `ResponseReplyBuilder` / `ResponseErrBuilder`): pure value
// construction of a `Response(Reply|Err)` wire record from a
// request_id + keyexpr + payload. Lifted from
// `wz-runtime-tokio::session_glue`; gated on `codec-response` because
// without the Response codec there is no wire frame to build. The
// precursor that lets `query.rs` (with its `codec-response`-gated
// `QueryReply::into_response`) migrate into wz-session-core.
#[cfg(all(feature = "alloc", feature = "codec-response"))]
pub mod response_build;

// R311eh — Request-builder cluster (`build_request_query` + the five
// `build_request_query_with_*` layered variants + `RequestQueryBuilder`
// + the two size-bound consts): pure value construction of a
// `Request(Query)` wire record from a request_id + keyexpr + Query/
// Request-layer settings. Lifted from `wz-runtime-tokio::session_glue`;
// the mirror of the `response_build` move. Gated on
// `all(alloc, codec-request)` — the builders allocate owned codec
// buffers; a Query's builders are further gated on `request-query`.
#[cfg(all(feature = "alloc", feature = "codec-request"))]
pub mod request_build;

// Request routing-context source `node_id` (P4 routing, query-routing atom
// 2a): `read_request_source` / `set_request_source` over the Request
// `ext_nodeid` extension — the seam naming the spanning-tree root a
// linkstate-peer relays a ROUTED Query (`Request`) along, toward the matching
// queryables (the Request twin of `push_routing_context` /
// `declare_routing_context`). `codec-request` gated (the Query carrier the
// routing context rides); the functions over the owned Request are alloc-gated, the
// borrowed read of the target is not.
#[cfg(all(feature = "storage-profile", feature = "codec-request"))]
pub mod request_routing_context;

// R311dx — application-layer queryable registry (`QueryableRegistry`
// + `QueryReply` / `ReplyBody` / `QueryResponder` / `QueryableId`):
// routes inbound `Request(Query)` records to user-registered on_query
// sinks (R311gb-3b: the `QuerySink` seam), accumulating Reply / Err
// records into a caller-owned `Vec<QueryReply>`. Lifted from
// `wz-runtime-tokio::query`.
//
// R311gb (Track 2 no-alloc gating) — un-gated from `alloc`: the
// control plane (the `BoundedVec` queryable table + `BoundedString`
// patterns + `register_sink` / `unregister` / matching) compiles on
// the MCU no-heap profile, with the borrowed no-heap fire entry
// (`dispatch_borrowed` via the `QueryRef` / `ReplyOut` seam). The
// reply-accumulator surface (`QueryReply` / `ReplyBody` /
// `QueryResponder`, all holding owned `String` / `Vec<u8>`) is
// `alloc`-gated, and the wire-dispatch entry points (`dispatch_request`
// / `local_query` / `fire_matching_queryables` / `dispatch_messages` /
// `extract_query_attachment`) gate on `all(codec-request, alloc)` (the
// `Request` / `Query` codec_group consumes owned records into the
// `alloc` accumulator), with `QueryReply::into_response` /
// `response_final_for` further behind `codec-response` /
// `codec-response-final`. Runtime-agnostic (`FnMut + Send`, no async).
pub mod query;

// How a queryable's reply is described and where it goes: the borrowed parts every
// responder builds, the one seam it writes them through, the payload bound a reply
// is held to, and the `ResponseFinal` each query owes after its replies, where a
// reply or a request that does not fit is refused and counted.
#[cfg(feature = "storage-profile")]
pub mod reply_stage;

// Where the answering of a query stands on a session of the slot profile, whose link holds the query
// until it has room for the rest of its answers. Its rules are tested in every build.
#[cfg(any(wz_requests_stay, all(test, feature = "storage-profile")))]
mod answer_place;

// A reply handed on as its queryable makes it, held to the session's payload bound and to no
// count of rows: what a callback that runs with no lock of the session held answers through.
#[cfg(feature = "storage-profile")]
pub mod reply_pass;

// What a consolidating get holds back, and the one rule it holds by: the owned replies of one get
// on the heap, or the rows of the session's one table of held replies, with no allocation.
#[cfg(feature = "storage-profile")]
pub mod reply_hold;

// The line the links wait in whose reads stopped for want of room in a session: who has what comes
// free, and who is told.
#[cfg(feature = "storage-profile")]
pub mod answer_line;

// Fixed-memory step S9a — every table a PEER writes, or that is owed to one
// peer, for ONE session: its keyexpr aliases, the declarations it made to us, its
// interests and what is staged back, the replies and `Final`s its queries owe.
// The per-session half of what the observer used to hold process-wide; the
// session slot owns one under `session-slot`.
#[cfg(feature = "storage-profile")]
pub mod peer_tables;

// A peer's table lent with its owner's one key handle: what a caller outside the crate reaches a
// table's rows through, so none lends a table another owner's handle.
pub mod table_view;

// The storage plane is the server layer's, in the wz-storage crate (server-layer split,
// steps 2 to 4 and 9): the config data model (`storage_config`), the backend seam, the
// service gate, the volume, the history backend, the strip-prefix transforms, replication
// and the aligner, the storage manager, and the reader of its `plugins.storage_manager`
// document with the diff between two of them. The admin space's storage-add arm reads the
// config there, through the wz-admin crate's `adminspace-config-hotreload`.

// R311y104 — the NTP64 timestamp-word SSOT (`ntp64::Ntp64`): the
// `(unix_secs << 32) | fraction` layout uhlc / zenoh `Timestamp` carry, with
// the `2^32` fraction-per-second magnitude defined once. A pure-core helper
// (always compiled) the storage-replication classification, the AP wall-clock
// source, and the advanced-cache `_time` resolver all build on, so the
// magnitude is no longer stated four ways.
pub mod ntp64;

// Round 311wa — the shared no_std bincode-1.3 wire primitives (the single
// LE-fixint cursor + length helpers + the multi-consumer widths) the wire
// codecs build on, so the bincode-1.3 framing contract lives in one place.
// Public under `wire-bincode`: two of its three consumers, the storage plane's
// replication digest and aligner, are above the core since the server-layer
// split and turn it on; the third, `ext-pubsub-group-membership`, implies it.
#[cfg(feature = "wire-bincode")]
pub mod wire_bincode;

// R311y97 — `ext-pubsub-group-membership` (§5.25): the no_std data model
// (`group_membership::Member` / `group_membership::MemberLiveliness` /
// `group_membership::GroupNetEvent`) + the bincode-1.3 wire codec for
// zenoh-ext's group-membership protocol. A faithful, byte-exact mirror of
// zenoh-ext `group.rs`'s `bincode::serialize` wire (the group event +
// per-member reply messages), hand-rolled on the shared
// `wire_bincode` cursor and pinned to the real `bincode` 1.3 by a
// `#[cfg(test)]` oracle. The live `Group` (`../wz_runtime_tokio/group`) +
// its background tasks are the AP-only tokio half. INDEPENDENT of the
// advanced-pubsub `@adv` family (its own wire + KE namespace).
#[cfg(feature = "ext-pubsub-group-membership")]
pub mod group_membership;
// What the hosts of a group share beside the wire: the keys, the ids that may join, the table of
// known members and what an event does to it (`group_view`).
#[cfg(feature = "ext-pubsub-group-membership")]
pub mod group_view;

// R311dy — application-layer reply registry (`ReplyRegistry` +
// `InboundReply` / `InboundReplyBody` / `ReplyHandle`): the z_get-side
// mirror of `query`, routing inbound `Response(Reply|Err)` +
// `ResponseFinal` records to per-rid sinks (R311gb-3c: the `ReplySink`
// seam). Lifted from `wz-runtime-tokio::reply`.
//
// R311gb (Track 2 no-alloc gating) — un-gated from `alloc`: the control
// plane (the `BoundedVec` pending table + `register_sink` / `unregister`
// + rid correlation + the no-heap fire entries `dispatch_borrowed`
// (on_reply with a `ReplyRef`) / `deliver_local_final` + the
// `fire_final_for` / `sweep_timed_out` remove-then-fire) compiles on the
// MCU no-heap profile. The owned retention form (`InboundReply` /
// `InboundReplyBody`, holding `String` / `Vec<u8>`) + the `From<QueryReply>`
// loopback bridge + `deliver_local_reply` are `alloc`-gated, and the wire
// dispatch (`dispatch_response` / `dispatch_messages`) gates on
// `all(codec-response, alloc)` (`dispatch_response_final` on
// `all(codec-response-final, alloc)`). Mirrors the `SubscriberRegistry`
// shape.
pub mod reply;

// R311dz-pre — `ResponseSink` IoC trait: the outbound-reply writer
// abstraction the application-layer observer's `dispatch_event_replying` /
// `dispatch` depend on, inverting their dependency on the concrete
// tokio `SessionLinkActions<R, T>` so the observer can migrate here
// without the tokio actions layer. `SessionLinkActions` impls it in
// wz-runtime-tokio. Alloc-gated (the `send_response` method takes a
// `wz_codecs::response::ResponseOwned`); the method set is empty in a
// build with neither response codec so the trait is always-nameable.
#[cfg(feature = "storage-profile")]
pub mod response_sink;

// The writer an answer to a peer's Interest is written into where it is made; re-exported by
// `response_sink`. Unconditional: an answer carries ids and keys alone, and every build that
// answers an Interest writes one, whatever its storage profile.
pub mod declare_reply_sink;

// What an observer's drain decided to send, held so that it is sent after the observer is let go
// (a send may wait for room on its link). Heap profile: the declarations are kept owned.
#[cfg(feature = "alloc")]
pub mod owed_replies;

// R311dz — application-layer observer bundle (`ApplicationLayerObserver`):
// combines the six per-domain registries (subscribers, queryables,
// remote_subscribers, remote_queryables, liveliness,
// liveliness_subscribers, replies) plus the queryable side's
// pending-reply / pending-final staging buffers into one cohesive
// struct so a production caller drives the whole dispatch graph with a
// single `observer::ApplicationLayerObserver::dispatch` call per
// `IterationEvent`. Migrated from `wz-runtime-tokio::observer`; the move
// was unblocked by R311dz-pre's `ResponseSink` IoC trait (the drain's
// only dependency on the tokio actions layer). R311ek — gated on
// `alloc` alone (was `all(alloc, codec-declare)`): the bundle holds the
// always-compiled `subscribers` (pub/sub) + `replies` registries, so a
// `codec-push`-only subset needs the observer to route Push samples —
// gating the whole bundle on `codec-declare` made pub/sub-only
// composition impossible. Every codec-coupled field
// (`queryables`/`remote_*`/`liveliness`/`liveliness_subscribers`) is now
// individually feature-gated, so the struct composes down to just the
// always-compiled registries when no declare/query codec is selected.
// Runtime-agnostic so the same bundle serves the tokio (AP) and lwIP
// (MCU) profiles.
#[cfg(feature = "alloc")]
pub mod observer;

// The rows a report of a session's memory is made of, and their sum: an engine hands its rows out
// in them, and a C ABI adds its own. Documented from inside.
pub mod session_memory;

// Fixed-memory step S9a — the observer of the fixed-memory profile: what the
// APPLICATION registers, once per process, with every table a peer writes taken
// out into the session slot ([`peer_tables`]) and the requester-side registries
// beside the session ([`slot_observer::Requesters`]). Its dispatch and drain take
// the session's tables as arguments, in the AP observer's order and by its rules.
// On either backing: the fixed one for a node with no allocator, and the heap's for an engine
// that holds several peers in one session (`tests/it/files/slot_observer_heap.rs`).
#[cfg(feature = "storage-profile")]
pub mod slot_observer;

/// SCE-generated reassembly slot state machine. The emit comes from
/// `sources/network/reassembly_slot.scxml`; R311y22b: COMMITTED at
/// `out/wz-session-core/reassembly_slot_sm.rs`, `include!`-ed from there
/// (regenerated by the `xtask` SSOT, no build script), compiled only under the
/// `reassembly` feature.
/// Exposes the `ReassemblySlotState` / `ReassemblySlotEvent` enums, the
/// `ReassemblySlotActions` host trait and the `ReassemblySlotPolicy<A>`
/// policy. Fully script-engine-free (no `IScriptEngine`): every effect is a
/// native `<sce:action>` trait call and no transition has a guard or an
/// event payload, so the module compiles `#![no_std]`. The xtask
/// strips the file-head `#![...]` inner attributes; the lint allows are
/// restored here as outer attributes on the wrapping module.
#[cfg(feature = "reassembly")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod reassembly_slot {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/reassembly_slot_sm.rs"
    ));
}

// R311im — the reassembly Router (dispatcher) that drives N
// `reassembly_slot` FSM instances: the stateful SN-consecutiveness
// classification, per-peer quota, staging buffers, and deadline sweep
// that the engine-free slot FSM cannot own. See the module docs for the
// division of labour with the slot FSM.
// R311y589 — the seam between the reassembly Router and the STORAGE its
// chains accumulate into (`chain_staging::ChainStaging`), plus the default
// on-demand-heap arena. Gated with the Router it serves: a build without
// `reassembly` has no chains to stage.
#[cfg(feature = "reassembly")]
pub mod chain_staging;

// R311y713 (§B7) — what a reassembly sweep gave up on, as a value.
//
// UNGATED, unlike the Router it describes: the verbs that return it
// (`PassiveSession::observe_at_counting` and friends) are ungated on the
// R311y655 rule that a caller must not have to know which features this
// binary carries, and a return type gated more narrowly than its function
// breaks precisely the feature arm between the two — measured, on
// `--features dissect` without `reassembly`.
pub mod chain_loss;

#[cfg(feature = "reassembly")]
pub mod reassembly_dispatch;

// A face's fragments rejoined in zenoh-pico's shape, one buffer for each reliability, where an
// engine names no reassembly Router. Gated with the drop reasons it reports, the driver loop's.
#[cfg(all(feature = "reassembly", feature = "storage-profile"))]
pub mod face_rejoin;

// What a group's nodes declared before their JOINs were heard, kept beside the members' buffers.
#[cfg(wz_keeps_unmet)]
pub(crate) mod unmet;

/// SCE-generated active scouting state machine (R311ik). The emit comes
/// from `sources/session/scouting.scxml`; R311y22b: COMMITTED at
/// `out/wz-session-core/scouting_sm.rs`, `include!`-ed from there (regenerated
/// by the `xtask` SSOT, no build script), compiled only under the
/// `scouting-active` feature.
/// Exposes the `ScoutingState` / `ScoutingEvent` enums, the
/// `ScoutingActions` host trait, and the `ScoutingPolicy<A>` policy.
/// Fully script-engine-free (no `IScriptEngine`) and self-timer-free (no
/// `<send delay>`): every effect is a native `<sce:action>` trait call
/// and the host drive loop (wz-runtime-tokio scouting_glue) owns the
/// scout deadline, so the module compiles `#![no_std]`. The xtask
/// strips the file-head `#![...]` inner attributes; the lint allows are
/// restored here as outer attributes on the wrapping module.
#[cfg(feature = "scouting-active")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod scouting {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/scouting_sm.rs"
    ));
}

/// SCE-generated unicast session state machine (R311il). The emit comes
/// from `sources/session/session_fsm_unicast.scxml`; R311y22b: COMMITTED at
/// `out/wz-session-core/session_fsm_unicast_sm.rs`, `include!`-ed from there
/// (regenerated by the `xtask` SSOT, no build script), compiled only under the
/// `session-unicast` feature. Exposes the `SessionFsmUnicastState` /
/// `SessionFsmUnicastEvent` enums, the `SessionFsmUnicastActions` host
/// trait, and the `SessionFsmUnicastPolicy<A>` policy. Fully
/// script-engine-free (no `IScriptEngine`) and self-timer-free (no
/// `<send delay>`): every effect is a no-arg native `<sce:action>` trait
/// call and the host drive loop (wz-runtime-tokio session_glue) owns
/// every session deadline + pre-classifies the accept guards, so the
/// module compiles `#![no_std]`. The xtask strips the file-head
/// `#![...]` inner attributes; the lint allows are restored here as outer
/// attributes on the wrapping module.
#[cfg(feature = "session-unicast")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod session_fsm_unicast {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/session_fsm_unicast_sm.rs"
    ));
}

// R311il — host-owned handshake deadline config (`SessionTimeouts`) +
// the runtime-agnostic state -> deadline comparator
// (`session_timeouts::handshake_deadline_for`) for the engine-free
// unicast session FSM. The engine-free FSM arms no `<send delay>`
// (NoOpHal); the host drive loop owns the clock and raises each timeout
// transition when its spec-sourced (§2.5) deadline elapses. Sibling of
// `lease` (the Established lease deadline); gated with
// `session_fsm_unicast` since the comparator names its state/event enums.
#[cfg(feature = "session-unicast")]
pub mod session_timeouts;

// chunk-5 — runtime-agnostic `SessionLinkActions` bundle + the
// `SessionActionsBinding` newtype carrying the engine-free
// [`session_fsm_unicast::SessionFsmUnicastActions`] trait impl (the 18
// `<sce:action>` native operations + the accept-side admission guards).
// Gated on `session-unicast` (the generated FSM trait the binding impls)
// + `alloc` (the bundle owns `Vec` / `HashMap` / `String` staging slots).
// The concrete `R = TokioRuntime` constructor (`new_session_actions`) and
// the `Engine`-bound `new_session_engine` factory stay AP-side in
// `wz-runtime-tokio::session_glue` (they name tokio / sce-rust-runtime types).
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod session_actions;

// What one transport transmits with, held apart from the session around it so that a unicast
// session and a multicast group hold the same state: the conduits, the frame numbers and what
// its emit counts. What only a unicast session reads of it is gated on `session-unicast` there.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
pub mod transport_tx;

// The facts of a link the session reads, copied from its driver where the link is placed: its
// frame bounds, its batch framing, its wire reports and the key its peer proved. Kept by the
// transmit half of a link (`transport_tx`), and gated as it is.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
pub mod link_facts;

// What a session's machine asks of its link, recorded by its action bodies and carried out by
// the link's holder after the step (`drive::step_session`). Gated as the action bundle is.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod link_intent;

// The class and band a link's handshake settled, which a send of an aggregated session chooses
// its link by (`transport_tx`).
#[cfg(all(
    feature = "storage-profile",
    feature = "session-unicast",
    feature = "transport-multilink"
))]
pub mod link_class;

// An owned network message a transport sends, and the one framing of each owned kind, which a
// link's owned sends and a group's share. Owned, so heap-gated, beside the transmit state
// (`transport_tx`) whose message it frames into.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
pub mod owned_send;

// The sends a sender's owner defers while it holds a lock of its own, kept in order: a unicast
// session's and a multicast group producer's. A plain comment, not an outer doc: the module
// documents itself with `//!`. The heap profile's, as the block-first hand-off is: a deferred
// send owns its message.
#[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
pub mod send_deferral;

// Fixed-memory step S5 — the per-session slot: storage of fixed size that holds
// one session (its link driver, its entropy source and the bundle that drives it)
// and frees it when the last handle goes. Only under the `session-slot`
// selector, which is the MCU profile's and never a library crate's.
#[cfg(all(feature = "session-unicast", feature = "session-slot"))]
pub mod session_slot;

// A4 (session-reconnect) — re-dial + re-handshake support types: the
// `reconnect::CachedDeclaration` declaration-cache entry (zenoh-pico
// `_z_session_t._declaration_cache` parity), the
// `reconnect::ReplayDeclarationsError` typed reject, and the reconnectable
// locator. Gated like `session_actions` (the cache types name
// `SendDeclareError` / `SendWireError`); the cache STORAGE on the actions bundle additionally gates on the
// `session-reconnect` feature — these types stay compiled so the
// signature-stable `replay_declarations` / `declaration_cache_snapshot`
// surface keeps its types across feature states (R311g1).
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
pub mod reconnect;

// What a session still waits for from its peer before its declarations are SYNCED, and the
// watch of the peer's own: the read of a lent Declare's final and progress, the watch's expiry
// and its deadline. Pure: it reads no clock. Gated like its callers (`session_actions`, `drive`),
// as both profiles read a peer's final; only the list of the node's own interests awaiting
// theirs (`DeclarationSync`) is made of the heap, and is the heap profile's.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod declaration_sync;

// Stage 3 — runtime-agnostic drive-loop dispatch core. `dispatch_datagram`
// (the receive of every unicast session, read where its link holds it, its fragments staged
// into the session's reassembly Router) so the lwIP MCU sync
// loop (Stage 4) and the tokio async loop share one dispatch SSOT. Gated like
// [`session_actions`] (it names the FSM engine + the action bundle).
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod drive;

// The walk of a datagram's transport messages and the read of each message's head: a link's
// receive (`drive`) and a group member's (`multicast_rx`'s walk of a kept datagram).
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(
        feature = "session-unicast",
        all(wz_group_frames, feature = "reassembly")
    )
))]
mod unit_walk;

// The unicast session's own timers (handshake, lease, keep-alive, the application layer's wake),
// which every drive loop asks when it may wait and tells the time. Gated like [`drive`], whose
// comparators it sequences.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod transport_timers;

// The receive half of a unicast session's transport, as one value: the reassembly Router and the
// record buffer of a receive in place (`rx-in-place`), which a driver hands bytes and the time. Gated like [`drive`], whose dispatch it sequences.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod unicast_rx;

// Where a session's unicast transport lies and how its driver, its machine's binding and its
// send reach it: by `&mut`, lent by its one owner. Gated like [`unicast_rx`].
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod transport_place;

// The unicast transport of the session over one link as one value: its receive and its timers,
// handed the link's datagrams and the time. Gated like [`unicast_rx`].
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub mod unicast_transport;

// The words of the session lifecycle that need no allocator: the open verdict, the
// refusals, the open key and the capability document. Unconditional, so a node of the
// fixed-memory profile answers an open in the words the heap profile does;
// `lifecycle_query` re-exports it.
pub mod lifecycle_wire;

// The lifecycle contract for every verb (decision D7): the request a transport reads
// (`lifecycle_node::Command`), the port a node answers it through
// (`lifecycle_node::LifecycleNode`) and the one function that decides it
// (`lifecycle_node::lifecycle_verdict`), written once for every transport and profile.
// Needs the status writer, so it is under `storage-profile`, which both profiles with a session
// tier select.
#[cfg(feature = "storage-profile")]
pub mod lifecycle_node;

// The reference monitor every lifecycle verb of both profiles is judged by (decision D16): one
// function over the request, a policy that is data, and the record of every decision. Gated with
// the contract it judges for.
#[cfg(feature = "storage-profile")]
pub mod lifecycle_monitor;
// Decision D17: a lifecycle query that carries a sealed command, read the same way at the in-band
// entry point of either profile. The verification itself is `sealed-commands`.
#[cfg(feature = "storage-profile")]
pub mod sealed_command;

// The lifecycle reset's table of generations (decision D6): the rule is the SCE algorithm
// `sources/algorithms/take_generation.scxml`, and each profile states the table's bound.
#[cfg(feature = "storage-profile")]
pub mod reset_generations;

// The table every transport of the lifecycle contract is held to (decision D7), for a test of
// this crate or an adapter in a sibling (`lifecycle-contract`, which the census leg turns on so
// that the crate's own adapter runs). No production build names it.
#[cfg(feature = "lifecycle-contract")]
pub mod lifecycle_contract;

// The session lifecycle as a QUERY: close a session and be answered with a
// verdict, and ask a node which lifecycle verbs it has. The verb is the one
// [`drive::SessionLifecycleInjector`] takes as a Push, with a reply path.
#[cfg(all(
    feature = "storage-profile",
    feature = "session-unicast",
    feature = "session-close-ingress",
    feature = "alloc"
))]
pub mod lifecycle_query;

/// SCE-generated multicast session-LEVEL state machine (Round A). The emit
/// comes from `sources/session/session_fsm_multicast.scxml`; R311y22b:
/// COMMITTED at `out/wz-session-core/session_fsm_multicast_sm.rs`, `include!`-ed
/// from there (regenerated by the `xtask` SSOT, no build script), compiled only
/// under the `session-multicast` feature. Exposes the `SessionFsmMulticastState` /
/// `SessionFsmMulticastEvent` enums, the `SessionFsmMulticastActions` host
/// trait, and the `SessionFsmMulticastPolicy<A>` policy. Engine-free (no
/// `IScriptEngine`) and self-timer-free (no `<send delay>`): the §3.1
/// lifecycle (Idle/LinkOpening/Running/Stopped) with the §3.1 parallel
/// Running concerns elided to a leaf owned by the [`multicast_dispatch`]
/// Router. Handshake-free (§3.3), so a different shape from
/// [`session_fsm_unicast`]. The xtask strips the file-head `#![...]`
/// inner attributes; the lint allows are restored here as outer attributes.
#[cfg(feature = "session-multicast")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod session_fsm_multicast {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/session_fsm_multicast_sm.rs"
    ));
}

/// SCE-generated multicast per-peer membership state machine (Round A). The
/// emit comes from `sources/session/multicast_peer.scxml`; R311y22b: COMMITTED
/// at `out/wz-session-core/multicast_peer_sm.rs`, `include!`-ed from there
/// (regenerated by the `xtask` SSOT, no build script), compiled only under the
/// `session-multicast` feature. Exposes the `MulticastPeerState` /
/// `MulticastPeerEvent` enums, the `MulticastPeerActions` host trait, and
/// the `MulticastPeerPolicy<A>` policy. Engine-free; the §3.2 membership
/// lifecycle (Free/Discovered/Active/Expired) driven one-instance-per-peer
/// by the [`multicast_dispatch`] Router — the same one-FSM-per-entity shape
/// [`reassembly_slot`] uses for fragment chains. The xtask strips
/// the file-head `#![...]` inner attributes; the lint allows are restored
/// here as outer attributes.
#[cfg(feature = "session-multicast")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod multicast_peer {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/multicast_peer_sm.rs"
    ));
}

/// SCE-generated machine of one member of a multicast group: whether its node is here, and what
/// this node knows of the tokens it declares, from
/// `sources/session/proposed/group_member.scxml`, COMMITTED at
/// `out/wz-session-core/group_member_sm.rs` and `include!`-ed from there.
#[cfg(feature = "session-multicast")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod group_member {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/group_member_sm.rs"
    ));
}

/// SCE-generated per-peer connection statechart (decision D5 of
/// `docs/session-lifecycle-intent.md`), from
/// `sources/session/peer_connection.scxml`, COMMITTED at
/// `out/wz-session-core/peer_connection_sm.rs` and `include!`-ed from there.
/// Exposes `PeerConnectionState` / `PeerConnectionEvent`, the
/// `PeerConnectionActions` host trait and the `PeerConnectionPolicy<A>`
/// policy, driven one instance per peer by [`peer_table`]. Engine-free and
/// allocation-free, so every profile that holds peers holds the same machine;
/// gated on `session-unicast`, since a peer is held by a unicast session and
/// that feature brings the SCE runtime in. The lint allows are restored as
/// outer attributes, as for the other generated machines.
#[cfg(feature = "session-unicast")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod peer_connection {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/peer_connection_sm.rs"
    ));
}

// The duties a generated machine's action bodies record for its host to
// perform after the event (the multicast machines and the peer connection
// machine). Gated on the features whose modules build such a machine.
#[cfg(any(
    feature = "session-unicast",
    feature = "session-multicast",
    feature = "clock-quality",
    feature = "supervision",
    feature = "e2e-supervision",
    feature = "app-link",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
pub mod duty_outbox;

/// SCE-generated clock-quality statechart (the observation plane's clock with a quality), from
/// `sources/session/clock_quality.scxml`, COMMITTED at
/// `out/wz-session-core/clock_quality_sm.rs` and `include!`-ed from there.
/// Exposes `ClockQualityState` / `ClockQualityEvent`, the `ClockQualityActions` host
/// trait and the `ClockQualityPolicy<A>` policy, driven by [`clock_standing`]. Its
/// `Holdover` and `FreeRunning` states exist only under `clock-source`
/// (`sce:requires`). Engine-free and allocation-free; gated on `clock-quality`, which
/// brings the SCE runtime in. The lint allows are restored as outer attributes, as
/// for the other generated machines.
#[cfg(feature = "clock-quality")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod clock_quality {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/clock_quality_sm.rs"
    ));
}

// How far the node may trust its clock: the `clock_quality` machine and the host that drives it.
// Gated as the machine is. Documented in its own `//!`; see the note at `event_ring`.
#[cfg(feature = "clock-quality")]
pub mod clock_standing;

/// SCE-generated supervision statechart (the observation plane's deadline an application feeds),
/// from `sources/session/supervision.scxml`, COMMITTED at `out/wz-session-core/supervision_sm.rs`
/// and `include!`-ed from there. Exposes `SupervisionState` / `SupervisionEvent`, the
/// `SupervisionActions` host trait and the `SupervisionPolicy<A>` policy, one machine per
/// checkpoint, driven by the supervisor. Engine-free and allocation-free; gated on `supervision`,
/// which brings the SCE runtime in. The lint allows are restored as outer attributes, as for the
/// other generated machines.
#[cfg(feature = "supervision")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod supervision {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/supervision_sm.rs"
    ));
}

// The supervisor: the checkpoints a node watches, each a `supervision` machine, and whether every
// one is healthy. Gated as the machine is. Documented in its own `//!`; see the note at
// `event_ring`.
#[cfg(feature = "supervision")]
pub mod supervisor;

/// SCE-generated stream activation statechart (reception supervision per stream: when a receiver
/// judges whether its periodic streams keep arriving), from
/// `sources/session/stream_activation.scxml`, COMMITTED at
/// `out/wz-session-core/stream_activation_sm.rs` and `include!`-ed from there. Exposes
/// `StreamActivationState` / `StreamActivationEvent`, the `StreamActivationActions` host trait and
/// the `StreamActivationPolicy<A>` policy, one machine per stream supervisor. Engine-free and
/// allocation-free; gated on `e2e-supervision`, which brings the SCE runtime in. The lint allows
/// are restored as outer attributes, as for the other generated machines.
#[cfg(feature = "e2e-supervision")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod stream_activation {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/stream_activation_sm.rs"
    ));
}

// The reception supervisor: the streams a receiver watches, the deadline of each, and the
// `stream_activation` machine that says when they are judged. Gated as the machine is.
// Documented in its own `//!`; see the note at `event_ring`.
#[cfg(feature = "e2e-supervision")]
pub mod stream_supervisor;

/// SCE-generated replay serving statechart (the replay cache's publisher: whether it answers a
/// query and so holds its message's sends), from `sources/session/replay_serving.scxml`, COMMITTED
/// at `out/wz-session-core/replay_serving_sm.rs` and `include!`-ed from there. Exposes
/// `ReplayServingState` / `ReplayServingEvent`, the `ReplayServingActions` host trait and the
/// `ReplayServingPolicy<A>` policy, one machine per publisher cache. Engine-free and
/// allocation-free; gated on `replay-cache`, which brings the SCE runtime in. The lint allows are
/// restored as outer attributes, as for the other generated machines.
#[cfg(feature = "replay-cache")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod replay_serving {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/replay_serving_sm.rs"
    ));
}

/// SCE-generated replay round statechart (the replay cache's subscriber: its asking of the
/// publishers for what they last sent), from `sources/session/replay_round.scxml`, COMMITTED at
/// `out/wz-session-core/replay_round_sm.rs` and `include!`-ed from there. Exposes
/// `ReplayRoundState` / `ReplayRoundEvent`, the `ReplayRoundActions` host trait and the
/// `ReplayRoundPolicy<A>` policy, one machine per replay subscriber. Engine-free and
/// allocation-free; gated on `replay-cache`, as the serving machine is.
#[cfg(feature = "replay-cache")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod replay_round {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/replay_round_sm.rs"
    ));
}

// The replay cache's publisher: the ring of the frames it sent per instance, the order an answer
// gives them in, the sends it holds while it answers, and the `replay_serving` machine that says
// when. Gated as the machine is. Documented in its own `//!`; see the note at `event_ring`.
#[cfg(feature = "replay-cache")]
pub mod replay_publisher;

// The replay cache's subscriber: the publishers it asks, the queries in flight, the two deadlines
// of a round, the live samples it holds back, and the `replay_round` machine that says when the
// round ends. Gated as the machine is. Documented in its own `//!`; see the note at `event_ring`.
#[cfg(feature = "replay-cache")]
pub mod replay_subscriber;

/// SCE-generated statechart of one receiver of a message sent over a transfer protocol, from
/// `sources/session/transfer_peer.scxml`, COMMITTED at `out/wz-session-core/transfer_peer_sm.rs`
/// and `include!`-ed from there. Exposes `TransferPeerState` / `TransferPeerEvent`, the
/// `TransferPeerActions` host trait and the `TransferPeerPolicy<A>` policy, driven by
/// [`transfer_procedure`]. Engine-free and allocation-free; gated on `transfer-endpoint`, which
/// brings the SCE runtime in. The lint allows are restored as outer attributes, as for the other
/// generated machines.
#[cfg(feature = "transfer-endpoint")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod transfer_peer {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/transfer_peer_sm.rs"
    ));
}

/// SCE-generated statechart of a message sent over a transfer protocol, from
/// `sources/session/transfer_sending.scxml`, COMMITTED at `out/wz-session-core/transfer_sending_sm.rs`
/// and `include!`-ed from there. Exposes `TransferSendingState` / `TransferSendingEvent`, the
/// `TransferSendingActions` host trait and the `TransferSendingPolicy<A>` policy, driven by
/// [`transfer_procedure`]. Engine-free and allocation-free; gated on `transfer-endpoint`, which
/// brings the SCE runtime in. The lint allows are restored as outer attributes, as for the other
/// generated machines.
#[cfg(feature = "transfer-endpoint")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod transfer_sending {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/transfer_sending_sm.rs"
    ));
}

/// SCE-generated statechart of a place a message received over a transfer protocol is joined in, from
/// `sources/session/transfer_receiving.scxml`, COMMITTED at `out/wz-session-core/transfer_receiving_sm.rs`
/// and `include!`-ed from there. Exposes `TransferReceivingState` / `TransferReceivingEvent`, the
/// `TransferReceivingActions` host trait and the `TransferReceivingPolicy<A>` policy, driven by
/// [`transfer_procedure`]. Engine-free and allocation-free; gated on `transfer-endpoint`, which
/// brings the SCE runtime in. The lint allows are restored as outer attributes, as for the other
/// generated machines.
#[cfg(feature = "transfer-endpoint")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod transfer_receiving {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/transfer_receiving_sm.rs"
    ));
}

// The three transfer machines as the endpoint of a transfer protocol drives them. Gated as they
// are. Documented in its own `//!`; see the note at `event_ring`.
#[cfg(feature = "transfer-endpoint")]
pub mod transfer_procedure;

/// SCE-generated lifecycle of one link over a transport the program supplies, from
/// `sources/session/app_link.scxml`, COMMITTED at `out/wz-session-core/app_link_sm.rs` and
/// `include!`-ed from there. Exposes `AppLinkState` / `AppLinkEvent`, the `AppLinkActions` host
/// trait and the `AppLinkPolicy<A>` policy, one machine per link, driven by [`app_link_table`].
/// Engine-free and allocation-free; gated on `app-link`, which brings the SCE runtime in. The
/// lint allows are restored as outer attributes, as for the other generated machines.
#[cfg(feature = "app-link")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod app_link {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/app_link_sm.rs"
    ));
}

// The links of one transport a program supplies, each an `app_link` machine with its queued bytes
// and its waiters. Gated as the machine is. Documented in its own `//!`; see the note at
// `event_ring`.
#[cfg(feature = "app-link")]
pub mod app_link_table;

// A transport the program supplies as every engine reads it: the program's calls, the table
// behind the lock the ABI gives it, and the calls the program makes into it. Gated as the table
// is. Documented in its own `//!`; see the note at `event_ring`.
#[cfg(feature = "app-link")]
pub mod app_transport;

// The peers a node is told to hold, each with its [`peer_connection`]
// machine, in a table of fixed capacity (decision D5). Gated as the machine
// is.
#[cfg(feature = "session-unicast")]
pub mod peer_table;

/// SCE-generated life of the one link of a session that holds one face, from
/// `sources/session/unicast_link.scxml`, COMMITTED at `out/wz-session-core/unicast_link_sm.rs` and
/// `include!`-ed from there. Exposes `UnicastLinkState` / `UnicastLinkEvent`, the
/// `UnicastLinkActions` host trait and the `UnicastLinkPolicy<A>` policy, driven by
/// [`link_life`]. Engine-free and allocation-free; gated on `session-unicast`, which brings the
/// SCE runtime in. The lint allows are restored as outer attributes, as for the other generated
/// machines.
#[cfg(feature = "session-unicast")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod unicast_link {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/unicast_link_sm.rs"
    ));
}

// The one link of a session that holds one face as a value with no I/O, with its
// [`unicast_link`] machine. Gated as the machine is.
#[cfg(feature = "session-unicast")]
pub mod link_life;

// What the port rows of a session's listen list share their budget of handshakes with: a row of
// the session's own, or of its listener entry under `listen-set`, which a build without it
// keeps no byte of.
pub mod listen_shares;

// The sending side of a session's faces as a value with no I/O: what a droppable publish behind
// a held session does, what each face is sent and what a probe of a face's room answers. Gated as
// the link's life is, the transport's other value a driver carries out.
#[cfg(feature = "session-unicast")]
pub mod face_send;

// The class of the machines a unicast client session runs, held against their generated tables.
#[cfg(all(test, feature = "session-unicast"))]
mod machine_class_tests;

// The host of the peer machines, written once for every profile (decision D5 of
// `docs/session-lifecycle-intent.md`): the bookkeeping of which face a dial
// opened, which peer each held face is held for and which retry timer is still its
// peer's, in fixed-capacity tables, with what differs between profiles answered
// through a port. Gated as `peer_table` is.
#[cfg(feature = "session-unicast")]
pub mod peer_planner;

// The peers a host was asked to hold by their zid, over the machines of `peer_planner`: the
// locators known of each, the waits between its dials and the names of the host's faces, the
// host's sessions reached through a port. Gated with the `open` that asks for them
// (`lifecycle_query`).
#[cfg(all(
    feature = "alloc",
    feature = "session-unicast",
    feature = "session-close-ingress"
))]
pub mod held_peers;

/// SCE-generated session-slot table config (Round 3278): how many sessions a
/// fixed-memory machine holds at once (`SLOT_COUNT`, MAX_SESSIONS) and the byte
/// ceiling of ONE session slot (`SLOT_SIZE`), so the RAM of every session of
/// the machine is `SLOT_COUNT * SLOT_SIZE`, one generated number. The emit
/// comes from `sources/network/session_slot_pool_mcu.scxml` (an
/// `sce:kind="buffer-pool"` document, the SSOT), COMMITTED at
/// `out/wz-session-core/session_slot_pool_mcu.rs` and `include!`-ed from there
/// (regenerated by the `xtask` codegen SSOT and the Layer B2 regen-diff gate).
///
/// Nothing in this crate reads the constants: the images that hold a slot table
/// do. The fixed-memory admin nodes assert at compile time that their session
/// count is within `SLOT_COUNT` and that one typed slot
/// (`SessionSlots::slot_bytes`) is within `SLOT_SIZE`, and
/// `crates/wz-session-core/tests/system/files/session_slot_pool_deploy.rs` holds the numbers
/// equal to the deploy file's. `SLOT_SIZE` stays a ceiling and is not the typed
/// slot's size: a session's socket queue and reassembly staging are static link
/// storage, not bytes of the slot. The emitted pool struct is not instantiated
/// anywhere (it would be a second copy of the bytes the typed slots take); only
/// its constants are the interface.
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod session_slot_pool_mcu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-session-core",
        "/session_slot_pool_mcu.rs"
    ));
}

// Round A — the multicast Router (dispatcher) that drives the one
// `session_fsm_multicast` session-level Engine plus a fixed bounded pool
// of `multicast_peer` per-peer Engines (the §3.2 `multicast_peer_table`).
// The handshake-free multicast sibling of `reassembly_dispatch`: it owns
// everything the engine-free FSMs cannot — the per-peer last_seen + lease
// arithmetic, the Join validation / classification, and the lease-sweep
// clock — and exposes a no-I/O `ingest_*` / `sweep` surface. The transport
// link socket + the host drive loop (the §3.1 JoinEmit / RxDispatch I/O)
// land in later rounds. Gated on `session-multicast` (it names the two
// generated FSM engines).
#[cfg(feature = "session-multicast")]
pub mod multicast_dispatch;

// Whether a member of that table goes on in the life it was heard in last.
#[cfg(feature = "session-multicast")]
mod member_life;

// The machine of a node of that table, and what it has the session do.
#[cfg(feature = "session-multicast")]
pub mod member_node;

// The names of what that machine has the session do. Ungated, as the events of the session's observer
// name them.
pub mod member_duty;

// What a session asks its group, written by one writer, and the number it asks for tokens by.
#[cfg(feature = "session-multicast")]
pub mod group_ask;

// The proof a reach of a group's member table asks for: that the lock the table is read and
// changed under is held.
#[cfg(feature = "session-multicast")]
pub mod group_hold;

// The rows of a multicast group's member table: fixed, and grown past them on a heap build whose
// host lets the table grow. Crate-private; the dispatcher's own storage.
#[cfg(feature = "session-multicast")]
mod multicast_peer_rows;

// Whether a table whose rows a remote peer adds (a group's members, a face's peers) grows past its
// fixed rows: types alone, so ungated, and an image that names no growth links nothing of it.
pub mod table_growth;

// What a row of a group's member table holds past the table's own columns: its member's gates and
// its member's chains. Types alone, so ungated, as the buffers a row may hold are.
pub mod member_row;

// The hasher of a session's tables whose keys a remote chooses, seeded from the session's entropy
// source and not the process's. Only an allocator holds a hashed table.
#[cfg(feature = "alloc")]
pub mod table_hasher;

// Open-debt item 913 — each multicast member's declarations kept apart for the session's
// observer: the walk of a group's records scopes their ids by member, and the observer walks what
// a member that left declared by the member's tag (`MemberRows`).
#[cfg(all(
    feature = "session-multicast",
    feature = "alloc",
    feature = "codec-declare",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub mod multicast_member_scope;

// R311kt — the multicast JOIN datagram surface (encode the periodic TX
// beacon, decode the RX classify view, validate the §3.2 rejection
// rules), hoisted from `wz-runtime-tokio::multicast_glue` so both
// runtime profiles share one JOIN wire SSOT (the multicast sibling of
// `handshake_encode`). Pure functions: codecs + `multicast_params` +
// `sn` only — the host drive loops own the socket + the clock.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "storage-profile"
))]
pub mod multicast_join;

// R311lv — the shared multicast RX classify + dispatch SSOT consumed by both
// the AP (`wz-runtime-tokio::multicast_glue`) and MCU
// (`wz-session-lwip::multicast_drive`) drive loops, so the §3.1 RxDispatch
// decision (transport MID -> `multicast_dispatch` method) has ONE home
// rather than a copy per loop. Pure orchestration over `multicast_dispatch`
// + `multicast_join` + the inbound / frame codecs; the loops own only the IO
// + clock + their reassembly Router (the divergent tail
// `multicast_rx::MulticastRxNext` hands back).
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub mod multicast_rx;

// The one step of a group's session, whatever holds it (the read that steps the group where it
// lies, an MCU image's task): its socket, what its holder sends and runs beside the session's
// messages, and its members' fragment chains are parameters of one body. Gated as
// [`multicast_rx`], whose walks it hands each datagram to.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub mod group_step;

// R2848 — the recording seam of a multicast transport's counts: what the
// shared RX dispatch ([`multicast_rx`]) and both drive loops report each
// datagram, transport message, network message and peer change into. `()`
// records nothing. Gated as its first consumer, [`multicast_rx`], is.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub mod multicast_stats;

// R311lx — what a multicast group's producers hand its transmit state: the pull seam's offer
// (an owned message, or a borrowed Put with no allocator) and the messages written from their
// parts, each handed on as the message a transport sends. The TX twin of `multicast_rx`; the
// loops own only the IO. The per-kind body codecs gate the writers.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-frame",
    feature = "storage-profile"
))]
pub mod multicast_tx;

// A transport's send place in zenoh-pico's `_wbuf` form: one batch, each conduit's next number
// and the datagram the socket refused, written once and sent from where it lies; a group's, and a
// link's conduit's. Its writes of a network message are gated inside by the messages it sends.
#[cfg(all(
    any(feature = "session-multicast", feature = "session-unicast"),
    feature = "storage-profile"
))]
pub mod send_place;

// R311md — the shared observer-drain reply sink SSOT
// (`multicast_reply_sink::MulticastReplySink<Q>` +
// `multicast_reply_sink::MulticastReplyEnqueue`). The
// "staged reply -> owned message" construction has ONE home, generic over the enqueue backing, so the AP and
// MCU multicast loops contribute only a backing rather than a duplicated
// `ResponseSink` / `DeclareReplySink` impl. The TX-staging sibling of
// `multicast_rx` / `multicast_tx`. Same gate as `multicast_tx`.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-frame",
    feature = "alloc"
))]
pub mod multicast_reply_sink;
