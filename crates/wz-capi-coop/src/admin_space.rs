// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime admin space a session of this engine answers, as upstream's runtime answers it
//! when its configuration enables it (`zenoh/src/net/runtime/mod.rs` @
//! `let start_admin_space = *config.adminspace.enabled();`): one queryable on
//! `@/<zid>/<whatami>/**`, declared incomplete (`zenoh/src/net/runtime/adminspace.rs` @
//! `.declare_queryable(&queryable_key, QueryableInfoType::DEFAULT, Some(&info))`), whose answer is
//! nothing but the final when the read permission is off (@ `if !query_handler.permissions.read`).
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
    AdminAnswerCtx, AdminAnswerOutcome, AdminLink, AdminMulticastPeer, AdminPlugin, AdminRouterCtx,
    AdminSession,
};
use wz_capi_port::{EngineCallbacks, QueryRow, SessionApi};
use wz_session_core::face::FaceSnapshot;
use wz_session_core::query_sink::{QueryRef, ReplyError};
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

use crate::{ClockSource, CoopLinks, Session};

#[cfg(feature = "open-plan")]
pub mod config;
pub(crate) mod entities;

/// Whether the space's queryable is declared complete: not, as upstream's runtime declares it.
pub const COMPLETE: bool = wz_admin::adminspace::ADMIN_QUERYABLE_COMPLETE;

/// The region a peer's hat holds its graph for, as upstream's `Region` displays it
/// (`commons/zenoh-protocol/src/core/region.rs` @ `Region::North => write!(f, "north"),`).
const NORTH: &str = "north";

/// What a session's configuration states of its space when a query is answered: whether the space
/// answers at all, the metadata and the document its answers report, and the plugins the session
/// hosts, which the root lists and whose own legs are answered under `plugins/` and
/// `status/plugins/`. The open states it once ([`AdminSpace::new`]); a host whose configuration
/// the space's own `config/**` writes change states it at each query
/// ([`AdminSpace::answer_stated`]), as upstream's runtime reads the configuration there
/// (`zenoh/src/net/runtime/adminspace.rs` @ `if !query_handler.permissions.read`).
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
}

impl AdminSpace {
    /// The admin space of the session `zid` opened as `whatami`, reporting `version`, under the
    /// read permission `read`, with the `metadata` and the document the open stated as JSON.
    pub fn new(
        zid: [u8; 16],
        whatami: WhatAmI,
        version: impl Into<String>,
        read: bool,
        metadata_json: impl Into<String>,
        config_json: impl Into<String>,
    ) -> Self {
        Self {
            zid_hex: zid_to_zenoh_hex(&zid),
            whatami,
            version: version.into(),
            read,
            metadata_json: metadata_json.into(),
            config_json: config_json.into(),
        }
    }

    /// The key the space's queryable is declared on: `@/<zid>/<whatami>/**`.
    pub fn queryable_key(&self) -> String {
        admin_queryable_key(&self.zid_hex, self.whatami.to_str())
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

    /// Answer `query`, the call of the space's queryable on the row `row`, with every document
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
        let Read {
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
        SessionApi::answer_query(engine, row, query.keyexpr, &mut |out| {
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

    /// What the space answers beside the root's own facts, read off `engine` at one query: a node
    /// answers from its router's tables, as the tokio engine's node does, except the members of
    /// its groups, which the router holds no face of; a session with no router from its faces.
    fn read<L, C, Abi>(&self, engine: &Session<L, C, Abi>) -> Read
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let (sessions, multicast_peers) = admin_rows(engine.admin_faces());
        #[cfg(feature = "router")]
        if let Some(facts) = engine.router_admin_facts(self.whatami == WhatAmI::Router) {
            // A client's hat holds no graph and no plane it answers for, even beside a router.
            let node = self.whatami != WhatAmI::Client;
            return Read {
                sessions: facts.sessions,
                multicast_peers,
                declarations: facts.declarations,
                linkstate: if node { facts.linkstate } else { Vec::new() },
                successors: facts.successors,
                limits: if node { facts.limits } else { Vec::new() },
            };
        }
        Read {
            sessions,
            multicast_peers,
            declarations: engine.admin_declarations(&self.zid_hex),
            linkstate: self.linkstate(SessionApi::linkstate_regions(engine)),
            successors: Vec::new(),
            // A session with no router holds no tables, so no plane to report.
            limits: Vec::new(),
        }
    }

    /// The graphs the space answers `linkstate` for, of the `regions` the engine holds one of: a
    /// client's hat holds none, and a peer's that holds none answers an empty graph.
    fn linkstate(&self, regions: Vec<(String, String)>) -> Vec<(String, String)> {
        match self.whatami {
            WhatAmI::Client => Vec::new(),
            _ if regions.is_empty() => alloc::vec![(String::from(NORTH), String::from("graph {}"))],
            _ => regions,
        }
    }
}

/// What the space answers beside the root's own facts at one query ([`AdminSpace::read`]).
struct Read {
    sessions: Vec<AdminSession>,
    multicast_peers: Vec<AdminMulticastPeer>,
    declarations: Vec<wz_admin::adminspace::AdminDeclaration>,
    linkstate: Vec<(String, String)>,
    successors: Vec<(String, String, String)>,
    limits: Vec<wz_admin::adminspace::AdminTableLimit>,
}

/// The `sessions` of the root document: a row for each face of a link, with the region the
/// engine placed its peer in, and a row for each member of a group the session joined, after
/// them, as upstream lists its unicast transports and then each multicast transport's peers
/// (`zenoh/src/net/runtime/adminspace.rs` @ `let transport_multicast_peer_to_json =`).
fn admin_rows(
    faces: Vec<(FaceSnapshot, Option<String>)>,
) -> (Vec<AdminSession>, Vec<AdminMulticastPeer>) {
    let mut sessions = Vec::new();
    let mut members = Vec::new();
    for (face, region) in faces {
        let peer_zid_hex = zid_to_zenoh_hex(&face.zid);
        let role = WhatAmI::from_wire(face.whatami).map(WhatAmI::to_str);
        let links = face
            .links
            .iter()
            .map(|link| AdminLink {
                src: link.src.clone(),
                dst: link.dst.clone(),
            })
            .collect();
        if face.is_multicast {
            // A Join of no role the protocol defines admits no member, so a member always has one.
            let Some(role) = role else { continue };
            members.push(AdminMulticastPeer {
                peer_zid_hex,
                whatami: String::from(role),
                group: face
                    .links
                    .first()
                    .and_then(|link| link.group.as_ref())
                    .map(|group| group.locator.clone()),
                links,
            });
        } else {
            sessions.push(AdminSession {
                peer_zid_hex,
                whatami: role.map(String::from),
                links,
                shm: face.is_shm,
                // A weight is a router graph's, which no session of this engine holds.
                weight: None,
                region,
            });
        }
    }
    (sessions, members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::face::LinkSnapshot;

    fn space(whatami: WhatAmI) -> AdminSpace {
        AdminSpace::new([0x11; 16], whatami, "v", true, "null", "{}")
    }

    /// The space's key is upstream's, its zid in zenoh's hex form and its role's name. Turned red
    /// by a key under another role or a zid spelled otherwise.
    #[test]
    fn the_spaces_key_is_the_sessions_zid_and_role() {
        assert_eq!(
            space(WhatAmI::Peer).queryable_key(),
            alloc::format!("@/{}/peer/**", "11".repeat(16))
        );
        assert_eq!(
            space(WhatAmI::Client).queryable_key(),
            alloc::format!("@/{}/client/**", "11".repeat(16))
        );
    }

    /// A client answers no graph, a peer without one an empty graph, and a peer with one its
    /// graph. Turned red by a client given a graph or a peer left without one.
    #[test]
    fn a_peer_answers_a_graph_and_a_client_none() {
        let held = alloc::vec![(String::from(NORTH), String::from("graph { 0 }"))];
        assert!(space(WhatAmI::Client).linkstate(held.clone()).is_empty());
        assert_eq!(space(WhatAmI::Peer).linkstate(held.clone()), held);
        assert_eq!(
            space(WhatAmI::Peer).linkstate(Vec::new()),
            alloc::vec![(String::from(NORTH), String::from("graph {}"))]
        );
    }

    /// The space answers under what the open stated of it until a host states otherwise. Turned
    /// red by a statement that drops the read permission or reports another document.
    #[test]
    fn the_space_answers_under_what_its_open_stated() {
        let space = AdminSpace::new([0x11; 16], WhatAmI::Peer, "v", false, "{\"a\":1}", "{}");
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

    /// A face of a link is a session row with its region, and a member of a group a member row
    /// with its group. Turned red by a member listed as a session or a region left out.
    #[test]
    fn faces_are_sessions_and_members_are_a_groups() {
        let link = LinkSnapshot::unicast("tcp/127.0.0.1:1", "tcp/127.0.0.1:2", None, 512);
        let unicast = FaceSnapshot {
            zid: [0x22; 16],
            whatami: WhatAmI::Peer.to_wire(),
            is_qos: true,
            is_multicast: false,
            is_shm: false,
            links: alloc::vec![link.clone()],
            closed_whole: false,
        };
        let member = FaceSnapshot {
            is_multicast: true,
            whatami: WhatAmI::Client.to_wire(),
            ..unicast.clone()
        };
        let (sessions, members) = admin_rows(alloc::vec![
            (unicast, Some(String::from("north"))),
            (member, None),
        ]);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].peer_zid_hex, "22".repeat(16));
        assert_eq!(sessions[0].whatami.as_deref(), Some("peer"));
        assert_eq!(sessions[0].region.as_deref(), Some("north"));
        assert_eq!(sessions[0].links[0].dst, "tcp/127.0.0.1:2");
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].whatami, "client");
        assert_eq!(members[0].group, None);
    }
}
