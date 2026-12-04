// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ABI-neutral session model every wz C ABI sits on.
//!
//! ## Why this crate exists
//!
//! wz exports more than one C ABI. §5.27 `api-compat-pico` is zenoh-pico's;
//! `api-compat-c` is zenoh-c's. They are genuinely different ABIs — different
//! entry symbols, different type footprints (pico's owned session is 16 bytes,
//! zenoh-c's is 8), different ownership macros — over ONE session model:
//!
//! - a REGISTRY of per-face wz sessions, because a C session is "one session, N
//!   peers" while a wz unicast `Session` is exactly one peer;
//! - a DECLARATION SSOT replayed onto each face as it comes up, which is what
//!   makes declare-before-peer work;
//! - one OS thread per session running a tokio runtime that drives the whole
//!   lifecycle, because a C `z_open` returns while the read/lease work must
//!   continue in the background.
//!
//! That model used to live inside `wz-capi-pico`. Adding the second ABI made it
//! a choice between duplicating the model and generalising it, and duplicating
//! would have copied exactly the parts that are hardest to get right: the
//! race-free close (the stop latch is set BEFORE the notify, because a `Notify`
//! permit is single-use and `notify_waiters` would drop the wakeup) and the
//! drop-outside-the-lock discipline (releasing the last closure reference runs a
//! C `drop(context)`, which is allowed to re-enter the session). A second copy
//! would have drifted, and no test in the second crate could have seen it.
//!
//! ## What was ABI-specific, and how it was inverted
//!
//! One thing: the registry stored the C closure TYPES and called
//! `make_*_callback` to turn them into wz callbacks. That pointed the dependency
//! upward — a neutral model reaching into one specific ABI's closure shape.
//!
//! It is inverted through the three factory aliases in [`faces`]
//! ([`SubscriberSink`](faces::SubscriberSink),
//! [`LivelinessSink`](faces::LivelinessSink),
//! [`QueryableSink`](faces::QueryableSink)): the shim hands in something that
//! MINTS a callback, and nothing here learns what it closes over. A factory
//! rather than a ready-made callback because a callback is needed once per FACE
//! — every declaration is replayed onto each new face.
//!
//! The C drop semantics are unchanged by that: the factory owns whatever the
//! shim captured, so the last factory released still runs the C
//! `drop(context)`, which is why every release stays outside the registry lock.
//!
//! ## What is NOT here
//!
//! Anything with a `z_` in its name. No owned/loaned/moved structs, no
//! `#[no_mangle]`, no result codes — [`drive::OpenError`] exists precisely
//! because both ABIs typedef `z_result_t` to `int8_t` and then disagree about
//! the values, so returning one ABI's constant from shared code would be a
//! wrong-code bug in the other.

/// The one cancellation token both C ABIs hand out: the port's (`wz_capi_port::cancellation`),
/// where every engine that issues a get registers with it. Re-exported under its old path.
pub use wz_capi_port::cancellation;
// The span of the code that opens or closes a session, carried across the engine's threads and
// onto its tasks; the facade crate carries it across its own close with it.
pub mod caller_span;
pub mod codec;
mod deliveries;
pub mod drive;
pub mod encoding_ids;
// Subscribers whose callbacks share one machine, held as a column of their row.
#[cfg(feature = "advanced")]
pub mod column;
pub mod fan_undo;
// The gets a session asked for itself, which its close joins.
mod live_gets;
pub mod pending_gets;
// A periodic job and the column that owns it, held together.
pub mod held_job;
// This engine as the port's `SessionEngine` (wz-capi-port): the face registry's own operations,
// reached by an ABI that names no engine.
mod engine_port;
pub use engine_port::CoreDrive;
pub mod faces;
pub mod gossip;
#[cfg(feature = "group")]
pub mod group;
mod handoff;
pub mod listeners;
pub mod node_auth;
pub mod node_policy;
// What a zenoh config document means for an open: needs the runtime's zenoh config reader.
#[cfg(feature = "open-plan")]
pub mod open_plan;
// What an open of that plan asks of the operating system (docs/target-build-contract.md T9). Asked
// by a door that judges a configuration without opening it, so it is that capability's.
#[cfg(all(feature = "open-plan", feature = "config-verdict"))]
pub mod open_facilities;
#[cfg(feature = "scout")]
pub mod scouting;
#[cfg(feature = "scout")]
pub mod scouting_node;
#[cfg(feature = "peer")]
pub mod scouting_responder;
// What a session applies itself above its links, compiled once from its configuration and read
// by every ABI that publishes through the session.
pub mod session_defaults;

/// The runtime this engine runs its sessions on, for an ABI's modules that reach past the port
/// (queries, liveliness, the advanced plane, ...): they name the runtime through the engine they
/// selected, so an ABI depends on its engines and never on a runtime of its own
/// (`docs/capi-pico-on-coop-engine.md`, decision D1).
pub use wz_runtime_tokio as runtime;
