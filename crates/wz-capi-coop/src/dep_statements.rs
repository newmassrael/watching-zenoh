// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What this crate does with each statement a dependency's build script makes of what it built
//! (`links`): the cfg it writes the item under, if it writes one from the statement alone, and the
//! feature of this crate that asks the dependency for it. The build script compiles this file; the
//! crate compiles it only for its tests.
//!
//! Cargo unifies a dependency's features across the graph, so a statement can say `1` because
//! another crate of the graph turned the feature on, and the cfg written from it follows. That is
//! right only where nothing of this crate needs the item ([`Asker::Nobody`]). Where a feature of
//! this crate needs it, the feature hands the dependency's feature on itself, and a build in which
//! the feature is on while the dependency states it did not build the item is refused
//! ([`refusal`]): no build of the engine rests on another crate turning a dependency's feature on.
//! A statement of the router core, of the runtime or of the open plan with no row here is refused
//! too, so each one they make is read or declined by name.

/// The features of this crate that ask a dependency for what a statement states.
#[derive(Clone, Copy)]
pub(crate) enum Asker {
    /// The features' `CARGO_FEATURE_*` variables: where any of them is set, that feature hands the
    /// dependency the feature the statement is of.
    Feature(&'static [&'static str]),
    /// No feature: the engine writes the item where the dependency declares it and reads it nowhere
    /// else.
    Nobody,
}

/// One statement of a dependency and what this crate does with it.
pub(crate) struct Statement {
    /// The variable Cargo hands it in (`DEP_<LINKS>_<KEY>`, `1` built, `0` not).
    pub(crate) var: &'static str,
    /// The cfg the item is written under where the statement says `1`, for a statement the build
    /// script reads alone; `None` where it writes no cfg from it, or one by a rule that reads more.
    pub(crate) cfg: Option<&'static str>,
    pub(crate) asked_by: Asker,
}

/// The prefix of every statement of the router core (`links = "wz_router_core"`).
pub(crate) const ROUTER_CORE: &str = "DEP_WZ_ROUTER_CORE_";

/// The prefix of every statement of the open plan (`links = "wz_open_plan"`).
pub(crate) const OPEN_PLAN: &str = "DEP_WZ_OPEN_PLAN_";

/// The prefix of every statement of the runtime (`links = "wz_runtime_coop"`).
pub(crate) const RUNTIME_COOP: &str = "DEP_WZ_RUNTIME_COOP_";

/// The dependencies each of whose statements has a row.
const READ_WHOLE: [&str; 3] = [ROUTER_CORE, OPEN_PLAN, RUNTIME_COOP];

/// The session core's statement of whether it answers a peer's Interest (`1` it does).
pub(crate) const INTEREST_ANSWER: &str = "DEP_WZ_SESSION_CORE_INTEREST_ANSWER";

/// The session core's statement of whether it keeps a peer's Interest to answer what is declared
/// later (`1` it does).
pub(crate) const INTEREST_FUTURE: &str = "DEP_WZ_SESSION_CORE_INTEREST_FUTURE";

/// The session core's statement of whether a link's walk hands the engine the records it knows by
/// their bytes (`1` it does): where it does not, no run of Pushes is ever kept.
pub(crate) const WALK_REPEATS: &str = "DEP_WZ_SESSION_CORE_WALK_REPEATS";

/// The runtime's statement of whether a link may be left owing its stack the rest of what it was
/// handed (`1` it may): where it may not, nothing counts, tells or waits for a write owed.
pub(crate) const LINK_OWES: &str = "DEP_WZ_RUNTIME_COOP_LINK_OWES";

/// Every session of the engine batches, fragments, keeps its lease, reads Close and carries Put,
/// Delete and a Put's time, whatever the build names, so a router of the engine routes them.
const ROUTES: Asker = Asker::Feature(&["CARGO_FEATURE_ROUTER"]);

/// Each statement this crate reads: of the router core, which items of the router's face and engine
/// it declares (`src/engine/router_role.rs`) and which axes of the sessions it routes between it was
/// built for; of the runtime, which items of a face's session and of the transport's state the
/// engine implements and writes; of the session core, the Interests it answers and keeps; of the
/// open plan, which capabilities' keys the reader of a document reads.
pub(crate) const STATEMENTS: [Statement; 53] = [
    // A face's session reads what its link counted, and its parts keep that count, where the
    // runtime asks it of them: another crate of the graph can ask the runtime for it while this
    // crate's `resource-snapshot` is off (`src/engine/direct.rs`, `KernelCount`).
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_RESOURCE_SNAPSHOT",
        cfg: Some("wz_runtime_resource_snapshot"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_RESOURCE_SNAPSHOT"]),
    },
    // A link's count reads the link's transport counters where the runtime keeps each link's
    // totals past its life, which another crate of the graph can ask of it while this crate's
    // `session-counts` is off (`src/engine/direct.rs`, `KernelCount`).
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_LIFETIME_COUNTS",
        cfg: Some("wz_runtime_lifetime_counts"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_SESSION_COUNTS"]),
    },
    // The transport's state holds the session's multilink key and its shared-memory segment where
    // the runtime builds them; the open writes each, `None` where this crate makes none.
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_TRANSPORT_MULTILINK",
        cfg: Some("wz_runtime_transport_multilink"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_MULTILINK"]),
    },
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_TRANSPORT_SHM",
        cfg: Some("wz_runtime_transport_shm"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_SHM"]),
    },
    // The engine's datagram sockets are its tests' and the scouting socket's, and name the waits
    // of every form of the runtime they are built over.
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_HEAP_WAITS",
        cfg: None,
        asked_by: Asker::Nobody,
    },
    // A face's row owns the word its links count their promises of room in and lends it to each
    // link it places, where the runtime's links promise room (`src/engine/direct.rs`,
    // `DirectFace::promises`): another crate of the graph can turn the runtime's on while this
    // crate's features that promise are off, and a row lends it then too.
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_ROOM_PROMISES",
        cfg: Some("wz_runtime_room_promises"),
        asked_by: Asker::Nobody,
    },
    // The faces count the writes their links are left owing, and the reader and a client's flush
    // wait for them, where a link of the runtime may owe one: another crate of the graph can turn
    // that on (a `ws/` link keeps the rest of a frame) while this crate's features that ask for it
    // are off.
    Statement {
        var: LINK_OWES,
        cfg: Some("wz_runtime_link_owes"),
        asked_by: Asker::Feature(&[
            "CARGO_FEATURE_READER_NEVER_WAITS",
            "CARGO_FEATURE_APP_TRANSPORT",
        ]),
    },
    // The session's reader asks a link its stack's own timer before it waits, where a link of the
    // runtime keeps one: under the send lock, where the faces share it.
    Statement {
        var: "DEP_WZ_RUNTIME_COOP_LINK_STEPS",
        cfg: Some("wz_runtime_link_steps"),
        asked_by: Asker::Nobody,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_STATS",
        cfg: Some("wz_router_transport_stats"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_STATS"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_RESOURCE_SNAPSHOT",
        cfg: Some("wz_router_resource_snapshot"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_RESOURCE_SNAPSHOT"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_SHM",
        cfg: Some("wz_router_transport_shm"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_SHM"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_SESSION_EXTSHM",
        cfg: Some("wz_router_session_extshm"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_SHM"]),
    },
    // Stated from the session core's lifecycle verbs, which the crate that names a secure
    // channel turns on; a face is their target where the router routes them.
    Statement {
        var: "DEP_WZ_ROUTER_CORE_SESSION_CLOSE_INGRESS",
        cfg: Some("wz_router_close_ingress"),
        asked_by: Asker::Nobody,
    },
    // A node's admin space answers from the router's tables: each face's row, the declarations,
    // the routes, the limits and the graphs.
    Statement {
        var: "DEP_WZ_ROUTER_CORE_ADMINSPACE_CORE",
        cfg: Some("wz_router_adminspace"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_ADMIN_SPACE"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_ADMINSPACE_INTROSPECTION_HANDLERS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ADMIN_SPACE"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_ADMINSPACE_ROUTER_LINKSTATE",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ADMIN_SPACE"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_SHARED_KEY_IDS",
        cfg: Some("wz_router_shared_key_ids"),
        asked_by: Asker::Feature(&["CARGO_FEATURE_SHARED_KEY_IDS"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_FRAGMENTATION",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_BATCHING",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_KEEPALIVE",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_QOS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_QOS"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TRANSPORT_MULTILINK",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_MULTILINK"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_CODEC_CLOSE",
        cfg: None,
        asked_by: ROUTES,
    },
    // A router relays the end-marker of every query it routes, whoever asked.
    Statement {
        var: "DEP_WZ_ROUTER_CORE_CODEC_RESPONSE_FINAL",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_PUBSUB_PUT",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_PUBSUB_DELETE",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_PUBSUB_TIMESTAMP",
        cfg: None,
        asked_by: ROUTES,
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_PUBSUB_TS_STACK",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_PUBSUB_TS_STACK"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_TIME_HLC",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TIMESTAMPING"]),
    },
    Statement {
        var: "DEP_WZ_ROUTER_CORE_ROUTING_NAMESPACE",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ROUTING_NAMESPACE"]),
    },
    // The engine's runtime authenticates each link before the router is given its face; the
    // router's own authentication is for an engine whose router accepts its links itself.
    Statement {
        var: "DEP_WZ_ROUTER_CORE_SESSION_EXTAUTH",
        cfg: None,
        asked_by: Asker::Nobody,
    },
    Statement {
        var: INTEREST_ANSWER,
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_INTEREST_ANSWER"]),
    },
    Statement {
        var: INTEREST_FUTURE,
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_INTEREST_FUTURE"]),
    },
    // Read by the rule of the runs of Pushes, which asks more of the build than the statement, and
    // written as a cfg of this crate for that rule's test to read. `push-runs` asks for no feature of
    // the core: a core that counts each record hands no run, and the engine keeps none then.
    Statement {
        var: WALK_REPEATS,
        cfg: Some("wz_core_walk_repeats"),
        asked_by: Asker::Nobody,
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ACCESS_ACL",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_INTERCEPTORS"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ACCESS_DOWNSAMPLING",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ACCESS_DOWNSAMPLING"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ACCESS_EXTAUTH_PUBKEY",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_AUTH_PUBKEY"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ACCESS_EXTAUTH_USRPWD",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_AUTH_USRPWD"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ACCESS_QOS_OVERWRITE",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ACCESS_QOS_OVERWRITE"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ACCESS_QUOTA",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ACCESS_QUOTA"]),
    },
    // The engine loads no plugin library and takes no configuration through its admin space.
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ADMINSPACE_CONFIG_HOTRELOAD",
        cfg: None,
        asked_by: Asker::Nobody,
    },
    // A helper of the tokio runtime's tests; nothing of the engine calls it.
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ADMINSPACE_CORE",
        cfg: None,
        asked_by: Asker::Nobody,
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_INTERCEPTORS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_INTERCEPTORS"]),
    },
    // The engine loads no plugin library.
    Statement {
        var: "DEP_WZ_OPEN_PLAN_PLUGIN_DYNAMIC_LOADING",
        cfg: None,
        asked_by: Asker::Nobody,
    },
    // A node's south partition, which the router places its remotes by.
    Statement {
        var: "DEP_WZ_OPEN_PLAN_ROUTING_ROUTER_HAT",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_ROUTER"]),
    },
    // Only the tokio runtime's links read with no pool of their own; the engine is handed the
    // pool the reader reads (`CoopConfig::link_rx`).
    Statement {
        var: "DEP_WZ_OPEN_PLAN_RUNTIME_ZERO_COPY",
        cfg: None,
        asked_by: Asker::Nobody,
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_SHARED_KEY_IDS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_SHARED_KEY_IDS"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_TRANSPORT_LINK_QUIC",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_QUIC"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_TRANSPORT_LINK_TLS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TLS_RUSTLS", "CARGO_FEATURE_TLS_MBEDTLS"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_TRANSPORT_LINK_UNIXPIPE",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_UNIXPIPE_HOST"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_TRANSPORT_MULTILINK",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_MULTILINK"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_TRANSPORT_QOS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_QOS"]),
    },
    Statement {
        var: "DEP_WZ_OPEN_PLAN_TRANSPORT_STATS",
        cfg: None,
        asked_by: Asker::Feature(&["CARGO_FEATURE_TRANSPORT_STATS"]),
    },
];

/// Why a build is refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal<'a> {
    /// `feature` is set and the dependency states, in `var`, that it did not build what the
    /// feature asks of it.
    Unbuilt {
        var: &'static str,
        feature: &'static str,
    },
    /// The router core, the runtime or the open plan states `var` and no row of [`STATEMENTS`]
    /// reads it.
    Unread { var: &'a str },
}

/// The first reason to refuse the build: `set` says whether a `CARGO_FEATURE_*` variable is set,
/// `stated` what a dependency states in a variable (`None` where the dependency is not in the
/// build), and `vars` names every variable of the build's environment.
pub(crate) fn refusal<'a>(
    set: impl Fn(&str) -> bool,
    stated: impl Fn(&str) -> Option<bool>,
    vars: impl IntoIterator<Item = &'a str>,
) -> Option<Refusal<'a>> {
    for statement in &STATEMENTS {
        let Asker::Feature(features) = statement.asked_by else {
            continue;
        };
        let Some(feature) = features.iter().copied().find(|feature| set(feature)) else {
            continue;
        };
        if stated(statement.var) == Some(false) {
            return Some(Refusal::Unbuilt {
                var: statement.var,
                feature,
            });
        }
    }
    vars.into_iter()
        .find(|var| {
            READ_WHOLE.iter().any(|prefix| var.starts_with(prefix))
                && !STATEMENTS.iter().any(|row| row.var == *var)
        })
        .map(|var| Refusal::Unread { var })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATS: &str = "DEP_WZ_ROUTER_CORE_TRANSPORT_STATS";
    const STATS_FEATURE: &str = "CARGO_FEATURE_TRANSPORT_STATS";

    fn only<'a>(on: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
        move |name| on.contains(&name)
    }

    fn stating<'a>(said: &'a [(&'a str, bool)]) -> impl Fn(&str) -> Option<bool> + 'a {
        move |var| {
            said.iter()
                .find(|(name, _)| *name == var)
                .map(|(_, built)| *built)
        }
    }

    #[test]
    fn a_feature_whose_dependency_built_what_it_asks_is_not_refused() {
        let refused = refusal(only(&[STATS_FEATURE]), stating(&[(STATS, true)]), [STATS]);
        assert_eq!(refused, None);
    }

    #[test]
    fn a_feature_whose_dependency_did_not_build_what_it_asks_is_refused() {
        let refused = refusal(only(&[STATS_FEATURE]), stating(&[(STATS, false)]), [STATS]);
        assert_eq!(
            refused,
            Some(Refusal::Unbuilt {
                var: STATS,
                feature: STATS_FEATURE,
            })
        );
    }

    #[test]
    fn a_feature_whose_dependency_is_not_in_the_build_is_not_refused() {
        let refused = refusal(only(&[STATS_FEATURE]), stating(&[]), []);
        assert_eq!(refused, None);
    }

    #[test]
    fn a_statement_whose_feature_is_off_is_read_whatever_it_says() {
        for built in [true, false] {
            let refused = refusal(only(&[]), stating(&[(STATS, built)]), [STATS]);
            assert_eq!(refused, None, "stated {built}");
        }
    }

    #[test]
    fn a_statement_nobody_asks_is_never_refused() {
        let nobody = |row: &&Statement| matches!(row.asked_by, Asker::Nobody);
        assert!(STATEMENTS.iter().any(|row| nobody(&row)));
        let unbuilt = |var: &str| {
            STATEMENTS
                .iter()
                .filter(nobody)
                .any(|row| row.var == var)
                .then_some(false)
        };
        let vars = STATEMENTS.iter().filter(nobody).map(|row| row.var);
        assert_eq!(refusal(|_| true, unbuilt, vars), None);
    }

    #[test]
    fn any_feature_of_a_row_asks_for_its_statement() {
        let tls = "DEP_WZ_OPEN_PLAN_TRANSPORT_LINK_TLS";
        let mbedtls = "CARGO_FEATURE_TLS_MBEDTLS";
        let refused = refusal(only(&[mbedtls]), stating(&[(tls, false)]), [tls]);
        assert_eq!(
            refused,
            Some(Refusal::Unbuilt {
                var: tls,
                feature: mbedtls,
            })
        );
        assert_eq!(
            refusal(only(&[mbedtls]), stating(&[(tls, true)]), [tls]),
            None
        );
    }

    #[test]
    fn a_router_core_statement_with_no_row_is_refused_and_another_crates_is_not() {
        let unread = "DEP_WZ_ROUTER_CORE_AN_ITEM_NOBODY_READS";
        let refused = refusal(only(&[]), stating(&[]), [STATS, unread]);
        assert_eq!(refused, Some(Refusal::Unread { var: unread }));
        let other = "DEP_WZ_SESSION_CORE_AN_ITEM_NOBODY_READS";
        assert_eq!(refusal(only(&[]), stating(&[]), [other]), None);
    }

    #[test]
    fn a_runtime_statement_with_no_row_is_refused() {
        let unread = "DEP_WZ_RUNTIME_COOP_AN_ITEM_NOBODY_READS";
        let refused = refusal(only(&[]), stating(&[]), [unread]);
        assert_eq!(refused, Some(Refusal::Unread { var: unread }));
    }

    #[test]
    fn a_runtime_that_did_not_build_the_counts_refuses_a_build_that_asks_them() {
        let counts = "DEP_WZ_RUNTIME_COOP_RESOURCE_SNAPSHOT";
        let feature = "CARGO_FEATURE_RESOURCE_SNAPSHOT";
        let refused = refusal(only(&[feature]), stating(&[(counts, false)]), [counts]);
        assert_eq!(
            refused,
            Some(Refusal::Unbuilt {
                var: counts,
                feature
            })
        );
        // Off here and built there: read, the engine writing what the runtime declares.
        assert_eq!(
            refusal(only(&[]), stating(&[(counts, true)]), [counts]),
            None
        );
    }

    #[test]
    fn an_open_plan_statement_with_no_row_is_refused() {
        let unread = "DEP_WZ_OPEN_PLAN_A_KEY_NOBODY_READS";
        let refused = refusal(only(&[]), stating(&[]), [unread]);
        assert_eq!(refused, Some(Refusal::Unread { var: unread }));
    }

    #[test]
    fn each_statement_has_one_row_and_each_cfg_is_named_for_its_dependency() {
        const SESSION_CORE: &str = "DEP_WZ_SESSION_CORE_";
        // The dependencies a row writes a cfg from, and the prefix of each such cfg.
        let cfg_of = [
            (ROUTER_CORE, "wz_router_"),
            (RUNTIME_COOP, "wz_runtime_"),
            (SESSION_CORE, "wz_core_"),
        ];
        for (at, row) in STATEMENTS.iter().enumerate() {
            assert!(
                STATEMENTS[at + 1..]
                    .iter()
                    .all(|later| later.var != row.var),
                "{} has two rows",
                row.var
            );
            if let Some(cfg) = row.cfg {
                let named = cfg_of
                    .iter()
                    .any(|(var, prefix)| row.var.starts_with(var) && cfg.starts_with(prefix));
                assert!(named, "{} writes {cfg}", row.var);
            }
            if let Asker::Feature(features) = row.asked_by {
                assert!(!features.is_empty(), "{}", row.var);
                for feature in features {
                    assert!(feature.starts_with("CARGO_FEATURE_"), "{feature}");
                }
            }
        }
    }
}
