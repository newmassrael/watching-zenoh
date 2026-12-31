//
// Copyright (c) 2024 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/mod.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). Only the modules of the
// slices that have landed are declared here.

/// The number an entity declared on a session is known by.
pub(crate) type Id = u32;

// The session's own part of the admin space, over the transports and links of the unstable API.
#[cfg(feature = "unstable")]
pub(crate) mod admin;
// The runtime's part, `@/<zid>/<whatami>/**`, which upstream's runtime starts whatever the
// features: a build with an engine to open a session on starts it.
#[cfg(wz_engine)]
pub(crate) mod runtime_admin;
// The chunks of the admin space's keys, which the root exposes with `internal` as upstream's does.
#[cfg(any(feature = "internal", feature = "unstable"))]
pub(crate) mod admin_keys;

// R3706: `SampleBuilder::qos` and the timestamp instrumentation trait are used by the builders of a
// reply and of the timestamp stack, which are slices Z3 and Z6b of docs/zenoh-api-on-the-engine.md.
#[allow(dead_code)]
pub(crate) mod builders;
pub(crate) mod bytes;
// R3681: the token's users, the builders of `get` that take it, are slice Z3 of
// docs/zenoh-api-on-the-engine.md; until they land the helpers upstream calls from there are unused.
#[allow(dead_code)]
pub(crate) mod cancellation;
// What the peers of a session's links declare and retract, wz's own door.
#[cfg(feature = "declaration-watch")]
pub(crate) mod declaration_watch;
// The lifecycle queries a session's node hosts, wz's own door.
#[cfg(feature = "session-lifecycle")]
pub(crate) mod session_lifecycle;
// R3688: the notifier's user, `Session::config`, is slice Z1 of docs/zenoh-api-on-the-engine.md;
// until it lands a build without `unstable`, which exports the notifier, holds it unused.
#[allow(dead_code)]
pub(crate) mod config;
pub(crate) mod encoding;
// R3699: the builder of `get` is slice Z3 of docs/zenoh-api-on-the-engine.md; until it lands the
// helpers upstream calls from there (`set_on_drop`, `call_with_message`, and `CallbackParameter`
// outside `internal`) are unused. The builder of `declare_subscriber` has used the rest since Z2c.
#[allow(dead_code)]
pub(crate) mod handlers;
pub(crate) mod info;
pub(crate) mod liveliness;
pub(crate) mod matching;
#[cfg(feature = "app-transport")]
pub(crate) mod program_transport;
pub(crate) mod publisher;
pub(crate) mod querier;
pub(crate) mod query;
pub(crate) mod queryable;
// The simulated world the tests of the cooperative engine open their sessions in, over the
// program's transport, on the program's time and turned by their drivers.
#[cfg(all(
    any(test, feature = "test-support"),
    feature = "app-transport",
    feature = "program-driver",
    feature = "time-base"
))]
pub(crate) mod sim_world;
// R3706: the sample's remaining user, the reply, is slice Z3; until it lands the constructor from a
// frame (`from_push`) has no caller.
#[allow(dead_code)]
pub(crate) mod sample;
// R3702: the session declares and undeclares a key since slice Z2a, and the builders of a
// publication and a subscription use what a key puts on the wire since Z2b and Z2c; `to_wire_local`
// is used by the builder of `get`, slice Z3, so until then it has no caller.
#[allow(dead_code)]
pub(crate) mod key_expr;
// The watch of the receive runtime, whose workers call the callbacks of the cooperative engine's
// sessions on a POSIX host.
#[cfg(all(unix, feature = "engine-coop"))]
pub(crate) mod receive_watch;
pub(crate) mod scouting;
#[cfg(feature = "shared-memory")]
pub(crate) mod shm;
// R3702: the selector's users, the builders of `get` and the querier, are slice Z3.
#[allow(dead_code)]
pub(crate) mod selector;
// The plugins a node runs, which a change of their configuration is put to.
#[cfg(feature = "plugins")]
pub(crate) mod plugins;
// What a plugin states of itself and of the plugins it runs.
#[cfg(feature = "plugins")]
pub(crate) mod plugin_control;
// The plugins a node loads from a library its configuration names.
#[cfg(feature = "plugin-dynamic-loading")]
pub(crate) mod library_plugin;
#[cfg(feature = "plugin-dynamic-loading")]
pub(crate) mod loader;
// A started node several sessions share, which `zenoh::internal::runtime` hands out.
#[cfg(feature = "internal")]
pub(crate) mod runtime;
pub(crate) mod session;
pub(crate) mod subscriber;
#[cfg(feature = "time-base")]
pub(crate) mod time_base;
// R3706: the instrumentation of a frame at a node (`push_ts_interception`) is slice Z6b.
#[cfg(feature = "unstable")]
#[allow(dead_code)]
pub(crate) mod timestamp_stack;
