// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bridge as a plugin of the node its session runs on, upstream's `zenoh-plugin-rest` as its
//! node reports it (`plugins/zenoh-plugin-rest/src/lib.rs` @ `impl RunningPluginTrait for RunningPlugin`).
//!
//! Upstream's plugins manager starts the REST plugin, whose start binds the HTTP server, and the
//! node's admin space then lists it under `@/<zid>/<whatami>/plugins/rest` and answers
//! `status/plugins/rest/**` with what the plugin answers (`adminspace_getter`). Here the program
//! that serves the bridge is what starts it: while [`serve_on`](crate::serve_on) accepts, under
//! `adminspace-plugins-handlers`, the bridge is the started plugin [`PLUGIN_ID`] of its session's
//! node (`Session::start_plugin`), and it is stopped when the accept loop returns, on its error path
//! as on its cancellation, so the node reports the bridge exactly while something accepts.
//!
//! A node holds one plugin of a name, as upstream's does, so a second bridge served on the same
//! node takes the name, and the end of either takes it away.

/// The plugin id this bridge reports itself under, zenoh's own `RestPlugin::DEFAULT_NAME`
/// (`plugins/zenoh-plugin-rest/src/lib.rs` @ `const DEFAULT_NAME: &'static str = "rest";`), so a
/// client that reads a zenoh node's `plugins/**` and a wz node's finds the bridge under the same
/// key.
pub const PLUGIN_ID: &str = "rest";

#[cfg(feature = "adminspace-plugins-handlers")]
pub(crate) use started::Started;

#[cfg(feature = "adminspace-plugins-handlers")]
mod started {
    use std::net::SocketAddr;

    use zenoh::internal::plugins::{PluginControl, Response, RunningPluginTrait};
    use zenoh::key_expr::{keyexpr, KeyExpr};
    use zenoh::Session;

    use super::PLUGIN_ID;

    /// The bridge's version, its crate's, as upstream's REST plugin states its own
    /// (`plugins/zenoh-plugin-rest/src/lib.rs` @
    /// `const PLUGIN_VERSION: &'static str = plugin_version!();`, which is `env!("CARGO_PKG_VERSION")`).
    pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// The bridge's long version, as upstream's REST plugin states its own
    /// (`plugins/zenoh-plugin-rest/src/lib.rs` @
    /// `const PLUGIN_LONG_VERSION: &'static str = plugin_long_version!();`): `v` and
    /// `git describe --always --dirty=-modified` of the crate's tree, or `v` and the crate's version
    /// when the build has no git, as the build script asks it. It is also upstream's `GIT_VERSION`,
    /// which its `version` leaf answers: the same macro with the same arguments
    /// (`plugins/zenoh-plugin-rest/src/lib.rs` @
    /// `const GIT_VERSION: &str = git_version::git_version!(prefix = "v", cargo_prefix = "v");`).
    pub(super) const LONG_VERSION: &str = env!("WZ_PLUGIN_LONG_VERSION");

    /// The bridge started on its session's node, stopped there when this is dropped. The accept
    /// loop holds it, so the plugin is the node's exactly while the loop runs.
    pub(crate) struct Started {
        session: Session,
    }

    impl Started {
        /// Start the bridge accepting on `addr` as the plugin [`PLUGIN_ID`] of `session`'s node.
        pub(crate) fn on(session: &Session, addr: SocketAddr) -> Self {
            session.start_plugin(PLUGIN_ID, Box::new(RestPlugin { addr }));
            Self {
                session: session.clone(),
            }
        }
    }

    impl Drop for Started {
        fn drop(&mut self) {
            self.session.stop_plugin(PLUGIN_ID);
        }
    }

    /// What the node asks of the started bridge. It holds no session: the node holds it.
    pub(super) struct RestPlugin {
        /// The address the listener is bound to.
        pub(super) addr: SocketAddr,
    }

    impl RestPlugin {
        /// Upstream's two leaves below `plugin_status_key`, measured on a `zenohd` carrying the
        /// plugin:
        ///
        /// ```text
        /// .../status/plugins/rest/version -> "v1.10.0"
        /// .../status/plugins/rest/port    -> {"__config__":null,"__path__":null,
        ///                                     "__plugin__":null,"__required__":true,
        ///                                     "http_port":"[::]:18099",
        ///                                     "max_block_thread_num":50,
        ///                                     "work_thread_num":2}
        /// ```
        ///
        /// `version` is the long version, a bare JSON string (`GIT_VERSION.into(),`); `port` is,
        /// despite its key, the plugin's whole configuration (`(&self.0).into()`). wz answers
        /// `http_port` alone, and the address the listener is bound to where upstream answers the
        /// configured one: upstream's expands a bare port to `[::]:<port>`, and a bridge asked for
        /// port 0 would answer `:0`. The thread counts size a runtime of upstream's plugin's own,
        /// which the bridge does not have, and the four `__` fields are a dlopen loader's; a
        /// `null` for them would claim a knob that is unset rather than absent.
        pub(super) fn leaves(&self, plugin_status_key: &str) -> [(String, serde_json::Value); 2] {
            [
                (
                    format!("{plugin_status_key}/version"),
                    serde_json::Value::from(LONG_VERSION),
                ),
                (
                    format!("{plugin_status_key}/port"),
                    serde_json::json!({ "http_port": self.addr.to_string() }),
                ),
            ]
        }
    }

    /// The bridge runs no plugin of its own and has nothing to report, as upstream's
    /// (`plugins/zenoh-plugin-rest/src/lib.rs` @ `impl PluginControl for RunningPlugin {}`).
    impl PluginControl for RestPlugin {}

    /// Upstream's REST plugin checks no change of its configuration, so the node refuses one while
    /// the bridge runs (the trait's `config_checker`), as upstream's refuses it.
    impl RunningPluginTrait for RestPlugin {
        fn plugin_version(&self) -> &'static str {
            VERSION
        }

        fn plugin_long_version(&self) -> &'static str {
            LONG_VERSION
        }

        /// The leaves the query reaches, as upstream's getter answers each leaf whose key
        /// intersects the query's.
        fn adminspace_getter<'a>(
            &'a self,
            key_expr: &'a KeyExpr<'a>,
            plugin_status_key: &str,
        ) -> zenoh::Result<Vec<Response>> {
            Ok(self
                .leaves(plugin_status_key)
                .into_iter()
                .filter(|(key, _)| keyexpr::new(key).is_ok_and(|key| key.intersects(key_expr)))
                .map(|(key, value)| Response::new(key, value))
                .collect())
        }
    }
}

#[cfg(all(test, feature = "adminspace-plugins-handlers"))]
mod tests {
    use zenoh::internal::plugins::RunningPluginTrait;
    use zenoh::key_expr::KeyExpr;

    use super::started::{RestPlugin, LONG_VERSION, VERSION};

    const STATUS: &str = "@/0102/peer/status/plugins/rest";

    fn plugin() -> RestPlugin {
        RestPlugin {
            addr: "127.0.0.1:47111".parse().expect("an address"),
        }
    }

    fn answered(query: &str) -> Vec<(String, String)> {
        let query = KeyExpr::try_from(query).expect("a key expression");
        plugin()
            .adminspace_getter(&query, STATUS)
            .expect("the getter answers")
            .into_iter()
            .map(|response| {
                (
                    response.key,
                    serde_json::Value::from(response.value).to_string(),
                )
            })
            .collect()
    }

    /// The two leaves carry upstream's keys, the long version as a bare string and the address
    /// the listener is bound to under `http_port`. Turned red by a `version` leaf of the short
    /// version, or a `port` body that is not the bound address.
    #[test]
    fn the_leaves_carry_upstreams_keys_and_the_bound_address() {
        assert_eq!(
            answered(&format!("{STATUS}/**")),
            [
                (format!("{STATUS}/version"), format!("\"{LONG_VERSION}\"")),
                (
                    format!("{STATUS}/port"),
                    r#"{"http_port":"127.0.0.1:47111"}"#.to_owned()
                ),
            ]
        );
        assert!(LONG_VERSION.starts_with('v'), "{LONG_VERSION}");
        assert_eq!(plugin().plugin_version(), env!("CARGO_PKG_VERSION"));
        assert_eq!(plugin().plugin_version(), VERSION);
        assert_eq!(plugin().plugin_long_version(), LONG_VERSION);
    }

    /// A query answers the leaves it reaches and no other, and a query of another plugin's part
    /// none. Turned red by a getter that drops the intersection filter.
    #[test]
    fn the_getter_answers_only_the_leaves_the_query_reaches() {
        let version = answered(&format!("{STATUS}/version"));
        assert_eq!(version.len(), 1, "{version:?}");
        assert_eq!(version[0].0, format!("{STATUS}/version"));
        let port = answered(&format!("{STATUS}/p$*"));
        assert_eq!(port.len(), 1, "{port:?}");
        assert_eq!(port[0].0, format!("{STATUS}/port"));
        assert!(answered("@/0102/peer/status/plugins/storage_manager/**").is_empty());
    }
}
