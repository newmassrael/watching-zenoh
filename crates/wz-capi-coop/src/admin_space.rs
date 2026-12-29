// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime admin space a session of this engine answers, as upstream's runtime answers it
//! when its configuration enables it (`zenoh/src/net/runtime/mod.rs` @
//! `let start_admin_space = *config.adminspace.enabled();`): one queryable on
//! `@/<zid>/<whatami>/**`, declared incomplete (`zenoh/src/net/runtime/adminspace.rs` @
//! `ext_info: QueryableInfoType::DEFAULT,`), whose answer is
//! nothing but the final when the read permission is off
//! (@ `if !conf.adminspace.permissions().read {`).
//!
//! The documents are `wz_admin`'s, read here off the session as it stands at each query:
//!
//! | key under `@/<zid>/<whatami>/` | document | where it is read |
//! |---|---|---|
//! | (the root) | `zid`, `version`, `metadata`, `locators`, `sessions`, `plugins` | the faces the session stands on, or its router's, and the ports it listens on |
//! | `metrics` | the build's information, and where the build counts (`transport-stats`) and the session keeps the registry (`SessionStats::registry`), every transport's counts | the registry of the session's transports (`Session::stats_registry`), which each link that comes up opens and each lost one closes |
//! | `linkstate/<region>` | each graph the node holds; a peer's, `graph {}` without gossip; none for a client | the router's tables, or the session's gossip |
//! | `route/successor/**`, `zext/limits/<plane>` | a router's successor routes, each plane of a node's tables | the router's tables |
//! | `config` | the document the session was opened with, as its `config/**` writes changed it | the open, then each write the configuration permits (`config`) |
//! | `subscriber`, `queryable`, `token`, `publisher`, `querier` | the nodes each entity is sourced from | the router's tables, or the session's own entities and its faces' peers' (`entities`) |
//!
//! With `resource-snapshot` the space answers one document more, under wz's own root and through a
//! queryable of its own: `zext/@/<zid>/snapshot` (`snapshot`), under the same read permission.
//!
//! A client's hat holds no graph, so a client answers no `linkstate` leg, as upstream's
//! (@ `.filter(|(_, hat)| hat.mode().is_peer() || hat.mode().is_router())`); a peer's hat
//! without gossip answers `graph {}` (`zenoh/src/net/routing/hat/peer/mod.rs` @
//! `.unwrap_or_else(|| "graph {}".to_string())`). The plugins are the ones the session states it
//! hosts at each query ([`AdminStated`]), listed where `wz-admin` is built with its plugin legs
//! and `null` where it is not, as upstream's root is without its `plugins` feature. A node, the
//! session with a router (`router`), answers from the router's tables by the assembly the tokio
//! engine's node answers from (`wz_router_core::router_forward::RouterAdminViews::facts`), so the
//! two answer the same bytes. The members of a group are left out of the entity legs: what they
//! declared is held by the group, which the legs do not read yet.

use alloc::string::String;
use alloc::vec::Vec;

use wz_admin::adminspace::{
    admin_queryable_key, answer_admin_query, answer_router_admin_query, denied_read_diagnostic,
    AdminAnswerCtx, AdminAnswerOutcome, AdminPlugin, AdminReading, AdminRouterCtx,
};
use wz_capi_port::{EngineCallbacks, QueryRow, SessionApi};
use wz_session_core::query_sink::{QueryRef, ReplyError};
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

use crate::{ClockSource, CoopLinks, Session};

#[cfg(feature = "open-plan")]
pub mod config;
pub(crate) mod entities;
#[cfg(feature = "resource-snapshot")]
mod snapshot;

/// How many queryables a session's space is answered through ([`AdminSpace::queryables`]).
const QUERYABLES: usize = 1 + cfg!(feature = "resource-snapshot") as usize;

/// What a session's configuration states of its space when a query is answered: whether the space
/// answers at all, the metadata and the document its answers report, and the plugins the session
/// hosts, which the root lists and whose own legs are answered under `plugins/` and
/// `status/plugins/`. The open states it once ([`AdminSpace::new`]); a host whose configuration
/// the space's own `config/**` writes change states it at each query
/// ([`AdminSpace::answer_stated`]), as upstream's runtime reads the configuration there
/// (`zenoh/src/net/runtime/adminspace.rs` @ `if !conf.adminspace.permissions().read {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdminStated<'a> {
    /// `adminspace/permissions/read`: whether a query is answered with anything but the final.
    pub read: bool,
    /// The `metadata` the root document reports, as JSON.
    pub metadata_json: &'a str,
    /// The document the `config` leg reports, as JSON.
    pub config_json: &'a str,
    /// The plugins the session hosts, none for a session that hosts none.
    pub plugins: &'a [AdminPlugin],
}

/// One session's admin space: who the session is and what its open stated of the space.
#[derive(Clone, Debug)]
pub struct AdminSpace {
    zid_hex: String,
    whatami: WhatAmI,
    version: String,
    read: bool,
    metadata_json: String,
    config_json: String,
    #[cfg(feature = "resource-snapshot")]
    snapshot: snapshot::NodeSnapshot,
}

impl AdminSpace {
    /// The admin space of the session `zid` opened as `whatami`, reporting `version`, under the
    /// read permission `read`, with the `metadata` and the document the open stated as JSON.
    /// `limits` is the snapshot of the runtime limits the open resolved, whose period a build with
    /// the resource snapshot samples on.
    pub fn new(
        zid: [u8; 16],
        whatami: WhatAmI,
        version: impl Into<String>,
        read: bool,
        metadata_json: impl Into<String>,
        config_json: impl Into<String>,
        limits: &wz_session_core::limits::RuntimeLimits,
    ) -> Self {
        #[cfg(not(feature = "resource-snapshot"))]
        let _ = limits;
        Self {
            zid_hex: zid_to_zenoh_hex(&zid),
            whatami,
            version: version.into(),
            read,
            metadata_json: metadata_json.into(),
            config_json: config_json.into(),
            #[cfg(feature = "resource-snapshot")]
            snapshot: snapshot::NodeSnapshot::new(limits),
        }
    }

    /// The queryables the space is answered through, each the key it is declared on and whether it
    /// is declared complete, every query of each handed to [`AdminSpace::answer_stated`]:
    /// upstream's `@/<zid>/<whatami>/**`, incomplete as upstream's runtime declares it, and with
    /// `resource-snapshot` the one document at `zext/@/<zid>/snapshot`, which no other node holds.
    /// No key expression reaches both: a chunk `@` is matched by itself alone.
    pub fn queryables(&self) -> [(String, bool); QUERYABLES] {
        [
            (
                admin_queryable_key(&self.zid_hex, self.whatami.to_str()),
                wz_admin::adminspace::ADMIN_QUERYABLE_COMPLETE,
            ),
            #[cfg(feature = "resource-snapshot")]
            (wz_session_core::wz_root::snapshot_key(&self.zid_hex), true),
        ]
    }

    /// What the open stated of the space, which [`AdminSpace::answer`] answers under.
    pub fn stated(&self) -> AdminStated<'_> {
        AdminStated {
            read: self.read,
            metadata_json: &self.metadata_json,
            config_json: &self.config_json,
            plugins: &[],
        }
    }

    /// Answer `query`, the call of one of the space's queryables on the row `row`, with every document
    /// whose key it intersects, read off `engine`, the session the queryable is declared on,
    /// under what the open stated of the space.
    pub fn answer<L, C, Abi>(
        &self,
        engine: &Session<L, C, Abi>,
        query: &QueryRef<'_>,
        row: QueryRow,
    ) -> Result<(), ReplyError>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        self.answer_stated(engine, query, row, self.stated())
    }

    /// Answer `query` as [`AdminSpace::answer`] does, under what `stated` says of the space at
    /// this query rather than what the open stated.
    pub fn answer_stated<L, C, Abi>(
        &self,
        engine: &Session<L, C, Abi>,
        query: &QueryRef<'_>,
        row: QueryRow,
        stated: AdminStated<'_>,
    ) -> Result<(), ReplyError>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        #[cfg(feature = "resource-snapshot")]
        if wz_admin::adminspace::key_intersects_query(
            query.keyexpr,
            &wz_session_core::wz_root::snapshot_key(&self.zid_hex),
        ) {
            return self.answer_snapshot(engine, query, row, stated.read);
        }
        let AdminReading {
            sessions,
            multicast_peers,
            declarations,
            linkstate,
            successors,
            limits,
        } = self.read(engine);
        let locators = SessionApi::listen_locators(engine);
        let whatami = self.whatami.to_str();
        // The registry of the session's transports, read at each query as a tokio node's is, and
        // named as the rest of the answer names the node.
        #[cfg(feature = "transport-stats")]
        let stats = engine
            .stats_registry()
            .map(|registry| registry.reported_as(&self.zid_hex, self.whatami, &self.version));
        let ctx = AdminAnswerCtx {
            zid_hex: &self.zid_hex,
            whatami,
            version: &self.version,
            locators: &locators,
            metadata_json: stated.metadata_json,
            read: stated.read,
            #[cfg(feature = "transport-stats")]
            stats: stats.as_ref(),
            // A build that counts nothing serves the build-info block alone, upstream's body
            // without its `stats` feature.
            #[cfg(not(feature = "transport-stats"))]
            stats: None,
            multicast_peers: &multicast_peers,
        };
        let router = AdminRouterCtx {
            zid_hex: &self.zid_hex,
            whatami,
            linkstate: &linkstate,
            successors: &successors,
            limits: &limits,
            read: stated.read,
        };
        wz_capi_port::answer_query(engine, row, query.keyexpr, &mut |out| {
            let outcome = answer_admin_query(
                query,
                out,
                &ctx,
                &sessions,
                &declarations,
                stated.plugins,
                stated.config_json,
            );
            if outcome == AdminAnswerOutcome::DeniedRead {
                wz_session_core::diag_warn!("{}", denied_read_diagnostic(query.keyexpr));
            }
            // A denial is the root's to report: the same permission refuses both.
            let _ = answer_router_admin_query(query, out, &router);
        })
    }

    /// Answer `query`, which reaches the snapshot's key, with the session's resource snapshot
    /// ([`snapshot`]), or with nothing where `read` does not permit it.
    #[cfg(feature = "resource-snapshot")]
    fn answer_snapshot<L, C, Abi>(
        &self,
        engine: &Session<L, C, Abi>,
        query: &QueryRef<'_>,
        row: QueryRow,
        read: bool,
    ) -> Result<(), ReplyError>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let mut document = read
            .then(|| {
                // The sampler compares instants on a counter that wraps at 32 bits.
                let now_us = SessionApi::now_ms(engine).wrapping_mul(1000) as u32;
                self.snapshot
                    .document_at(now_us, |load| load.read(), || engine.message_reading())
            })
            .flatten();
        wz_capi_port::answer_query(engine, row, query.keyexpr, &mut |out| {
            let outcome = wz_admin::adminspace::answer_snapshot_query(
                query,
                out,
                &self.zid_hex,
                read,
                || document.take(),
            );
            if outcome == AdminAnswerOutcome::DeniedRead {
                wz_session_core::diag_warn!("{}", denied_read_diagnostic(query.keyexpr));
            }
        })
    }

    /// What the space answers beside the root's own facts, read off `engine` at one query: a node
    /// answers from its router's tables, as the tokio engine's node does, except the members of
    /// its groups, which the router holds no face of; a session with no router from its faces.
    fn read<L, C, Abi>(&self, engine: &Session<L, C, Abi>) -> AdminReading
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let (sessions, multicast_peers) = AdminReading::rows_of_faces(engine.admin_faces());
        #[cfg(feature = "router")]
        if let Some(facts) = engine.router_admin_facts(self.whatami == WhatAmI::Router) {
            // A client's hat holds no graph and no plane it answers for, even beside a router.
            let node = self.whatami != WhatAmI::Client;
            return AdminReading {
                sessions: facts.sessions,
                multicast_peers,
                declarations: facts.declarations,
                linkstate: if node { facts.linkstate } else { Vec::new() },
                successors: facts.successors,
                limits: if node { facts.limits } else { Vec::new() },
            };
        }
        AdminReading {
            sessions,
            multicast_peers,
            declarations: engine.admin_declarations(&self.zid_hex),
            linkstate: AdminReading::linkstate_of(
                self.whatami,
                SessionApi::linkstate_regions(engine),
            ),
            successors: Vec::new(),
            // A session with no router holds no tables, so no plane to report.
            limits: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(whatami: WhatAmI) -> AdminSpace {
        AdminSpace::new(
            [0x11; 16],
            whatami,
            "v",
            true,
            "null",
            "{}",
            &wz_session_core::limits::RuntimeLimits::BUILD,
        )
    }

    /// The space's key is upstream's, its zid in zenoh's hex form and its role's name, declared
    /// incomplete. Turned red by a key under another role, a zid spelled otherwise, or a
    /// queryable declared complete.
    #[test]
    fn the_spaces_key_is_the_sessions_zid_and_role() {
        assert_eq!(
            space(WhatAmI::Peer).queryables()[0],
            (alloc::format!("@/{}/peer/**", "11".repeat(16)), false)
        );
        assert_eq!(
            space(WhatAmI::Client).queryables()[0],
            (alloc::format!("@/{}/client/**", "11".repeat(16)), false)
        );
    }

    /// The snapshot has a queryable of its own, complete, whose key no query reaches with one of
    /// the space's. Turned red by a key the space's holds, which would answer one query twice.
    #[cfg(feature = "resource-snapshot")]
    #[test]
    fn the_snapshot_has_a_queryable_apart_from_the_spaces() {
        let [(space, _), (snapshot, complete)] = space(WhatAmI::Peer).queryables();
        assert_eq!(
            snapshot,
            alloc::format!("zext/@/{}/snapshot", "11".repeat(16))
        );
        assert!(complete, "one node holds the document");
        for query in ["**", "*/**", "@/**", "zext/**", "zext/@/**", "@/*/*/**"] {
            let reaches = |key: &str| wz_admin::adminspace::key_intersects_query(query, key);
            assert!(!(reaches(&space) && reaches(&snapshot)), "{query}");
        }
    }

    /// The space answers under what the open stated of it until a host states otherwise. Turned
    /// red by a statement that drops the read permission or reports another document.
    #[test]
    fn the_space_answers_under_what_its_open_stated() {
        let space = AdminSpace::new(
            [0x11; 16],
            WhatAmI::Peer,
            "v",
            false,
            "{\"a\":1}",
            "{}",
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        assert_eq!(
            space.stated(),
            AdminStated {
                read: false,
                metadata_json: "{\"a\":1}",
                config_json: "{}",
                plugins: &[],
            }
        );
    }
}
