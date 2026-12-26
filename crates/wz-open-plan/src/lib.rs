// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader of a node's configuration document, with no runtime in it.
//!
//! * `zenoh_config` (with `zenoh-config`): zenoh's JSON5 document read into wz's typed form,
//!   the keys wz honours, and the document emitted for a stock zenoh node.
//! * `zenoh_config_finding` (with `zenoh-config`): the reader's verdicts as fields.
//! * `declaration_aggregation`, `plugin_search_dirs`: two sections of the document, held in
//!   every build.
//! * `auth_statement`, `secret_text`: the authentication the document states, as data, its
//!   credentials never printed; `usrpwd_file` (with `access-extauth-usrpwd`) reads the usrpwd
//!   dictionary file it names.
//! * `policy_statement`: the traffic policy the document states, as data, compiled into the rules
//!   of `interceptor_rules` (the router core's, each kind with its `access-*` feature) and, with
//!   `interceptors`, into the router core's interceptor configuration.
//! * `accept_bounds`, `configured_zid`: what an accept is given and the identity a session is
//!   opened on, as values every engine holds.
//! * `face_links`: how many links to one peer a face of this build holds, judged at every door
//!   a count comes in by.
//! * `session_defaults` (with `session-defaults`): what a session applies itself above its
//!   links, compiled once from the document.
//! * `gossip_policy`, `scouting_plan` (with `zenoh-config`): how a node gossips and scouts, as
//!   its document states it.
//! * `pubkey_identity` (with `access-extauth-pubkey`): the RSA identity the document names, read
//!   and checked as `rsa` checks it, held as its PKCS#1 DER.
//! * `node_defaults`, `startup_phase`, `pubkey_pem`: what the document states where it names
//!   nothing, the budget and the failure policy of a startup phase, and the pubkey identity's
//!   four keys.
//! * `node_role`: the role a forwarding node runs as.
//! * `node_declaration`, `lifecycle_seal` (with `session-close-ingress`): who may command a node's
//!   sessions, as its declaration states it, and the verifier of the commands sealed to it.
//! * `open_plan`, `open_facilities` (with `open-plan`): what a document means for an open,
//!   read for what the opening engine carries, refused by the key that asks what it does not, and
//!   what a run of it asks of the operating system.
//!
//! The tokio runtime re-exports these modules at the paths it has always had
//! (docs/design/tokio-engine-exit.md, step T1a).

#[cfg(test)]
use wz_test_panics as _;

pub mod accept_bounds;
pub mod auth_statement;
pub mod configured_zid;
pub mod declaration_aggregation;
pub mod face_links;
// The rules are the router core's, where their enforcers are; the reader names them here.
pub use wz_router_core::interceptor_rules;
pub mod node_defaults;
pub mod node_role;
// What a host of the lifecycle queries reads when it starts: the grants its declaration states and
// the verifier of the sealed commands it is sent.
#[cfg(feature = "session-close-ingress")]
pub mod lifecycle_seal;
#[cfg(feature = "session-close-ingress")]
pub mod node_declaration;
#[cfg(feature = "open-plan")]
pub mod open_facilities;
#[cfg(feature = "open-plan")]
pub mod open_plan;
pub mod plugin_search_dirs;
pub mod policy_statement;
#[cfg(feature = "access-extauth-pubkey")]
pub mod pubkey_identity;
pub mod pubkey_pem;
pub mod secret_text;
#[cfg(feature = "session-defaults")]
pub mod session_defaults;
pub mod startup_phase;
#[cfg(feature = "access-extauth-usrpwd")]
pub mod usrpwd_file;

#[cfg(feature = "zenoh-config")]
pub mod gossip_policy;
#[cfg(feature = "zenoh-config")]
pub mod scouting_plan;
#[cfg(feature = "zenoh-config")]
pub mod zenoh_config;
#[cfg(feature = "zenoh-config")]
pub mod zenoh_config_finding;
