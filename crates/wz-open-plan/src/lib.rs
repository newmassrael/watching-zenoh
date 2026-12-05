// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader of a node's configuration document, with no runtime in it.
//!
//! * `zenoh_config` (with `zenoh-config`): zenoh's JSON5 document read into wz's typed form,
//!   the keys wz honours, and the document emitted for a stock zenoh node.
//! * `zenoh_config_finding` (with `zenoh-config`): the reader's verdicts as fields.
//! * `declaration_aggregation`, `plugin_search_dirs`: two sections of the document, held in
//!   every build.
//! * `node_defaults`, `phase_budget`, `pubkey_pem`: what the document states where it names
//!   nothing, the budget of a startup phase, and the pubkey identity's four keys.
//!
//! The tokio runtime re-exports these modules at the paths it has always had
//! (docs/design/tokio-engine-exit.md, step T1a).

pub mod declaration_aggregation;
pub mod node_defaults;
pub mod phase_budget;
pub mod plugin_search_dirs;
pub mod pubkey_pem;

#[cfg(feature = "zenoh-config")]
pub mod zenoh_config;
#[cfg(feature = "zenoh-config")]
pub mod zenoh_config_finding;
