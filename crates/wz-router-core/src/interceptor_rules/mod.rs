// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rules a node's document states for the interceptors of its sessions, as values: what each
//! rule selects and what it does to what it selects, with no message reader and no runtime in
//! them. The enforcers that read a message against these rules are the router core's
//! (`interceptor`); the reader of a node's document compiles the document into these values and
//! names them at the path it has always had them (`wz_open_plan::interceptor_rules`), so the
//! reader depends on the core and never the other way.
//!
//! * `low_pass` (with `access-quota`): the per-key cap on a message's size.
//! * `downsampling` (with `access-downsampling`): the per-rule rate limit.
//! * `qos_overwrite` (with `access-qos-overwrite`): the rewrite of a message's QoS.
//!
//! [`InterceptorFlow`], the direction a rule applies in, is held in every build: a rule of any
//! kind names it, and so does the chain an engine builds from the rules.

#[cfg(feature = "access-downsampling")]
pub mod downsampling;
#[cfg(feature = "access-quota")]
pub mod low_pass;
#[cfg(feature = "access-qos-overwrite")]
pub mod qos_overwrite;

#[cfg(feature = "access-acl")]
use wz_access_control::AclFlow;

/// Which message flow a chain enforces — ingress (the inbound relay-admission
/// point) or egress (the outbound fan-out point). The SEAM-LOCAL flow
/// descriptor, kept free of the access-acl engine's `AclFlow` so a chain
/// builds for the downsampling / low-pass interceptors alone (access-acl
/// elided); it maps to `AclFlow` only where the ACL enforcer is constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterceptorFlow {
    /// Inbound messages arriving on a face (the relay-admission point).
    Ingress,
    /// Outbound messages leaving toward a face (the fan-out point).
    Egress,
}

impl InterceptorFlow {
    /// Both flows — the default a per-rule `flows` selector inherits when a
    /// deploy does not narrow it, mirroring zenoh's
    /// `flows.get_or_insert(nev![Ingress, Egress])`
    /// (`net/routing/interceptor/low_pass.rs:83-85`). R311y451.
    pub const ALL: [InterceptorFlow; 2] = [InterceptorFlow::Ingress, InterceptorFlow::Egress];

    /// R2650 — upstream's wire spelling, from its
    /// `commons/zenoh-config/src/lib.rs`
    /// @ `pub enum InterceptorFlow`, which a config document names on the
    /// `flows` axis of both interceptor keys.
    ///
    /// Exhaustive on purpose: a third direction would stop this COMPILING
    /// rather than quietly acquiring no spelling.
    pub fn as_str(&self) -> &'static str {
        match self {
            InterceptorFlow::Ingress => "ingress",
            InterceptorFlow::Egress => "egress",
        }
    }

    /// The flow upstream spells `text`, or `None` — derived from [`Self::ALL`]
    /// through [`Self::as_str`], so the inverse cannot drift from the table.
    pub fn from_upstream_str(text: &str) -> Option<InterceptorFlow> {
        InterceptorFlow::ALL
            .iter()
            .copied()
            .find(|f| f.as_str() == text)
    }
}

// Here and not beside the enforcer: `InterceptorFlow` is this crate's and `AclFlow` the access
// control crate's, so the conversion can only be written where one of the two is defined.
#[cfg(feature = "access-acl")]
impl From<InterceptorFlow> for AclFlow {
    fn from(flow: InterceptorFlow) -> Self {
        match flow {
            InterceptorFlow::Ingress => AclFlow::Ingress,
            InterceptorFlow::Egress => AclFlow::Egress,
        }
    }
}
