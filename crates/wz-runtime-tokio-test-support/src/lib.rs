// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Test-only fixtures + helpers for `wz-runtime-tokio`.
//!
//! R71 entry — replaces the `_test_support` Cargo feature that
//! previously gated these helpers inside the production crate. The
//! sibling-crate boundary is the encapsulation contract: production
//! consumers of `wz-runtime-tokio` cannot reach `fixture_session_init_params`
//! / `install_session_actions_for_test` / `dispatch_script` without
//! explicitly adding `wz-runtime-tokio-test-support` as a dev-dep,
//! and `wz-runtime-tokio`'s own production compile units no longer
//! carry the test-only code paths at all.
//!
//! R311il entry — the engine-free session FSM migration retired the Lua
//! test helpers (`install_session_actions_for_test` / `dispatch_script`)
//! and the `sce-rust-lua` dependency. Tests build the engine-free engine
//! directly via `wz_runtime_tokio::session_glue::new_session_engine`
//! (`SessionFsmUnicastPolicy<SessionActionsBinding>`); this crate retains
//! the fixtures and link drivers that the integration tests consume.
//!
//! The session fixtures are behind the default `sessions` feature, as they build on the tokio
//! engine. The port pickers (`free_port`, `refusing_port`) and the TLS fixtures (`tls-fixtures`)
//! name no engine: they live in `wz-host-test-support`, re-exported here, and a test build that
//! must not link the tokio engine takes that crate instead of this one.

#[cfg(test)]
use wz_test_panics as _;

#[cfg(feature = "multicast")]
pub mod multicast_bus;
#[cfg(feature = "sessions")]
mod sessions;
#[cfg(feature = "sessions")]
pub use sessions::*;

pub use wz_host_test_support::*;
