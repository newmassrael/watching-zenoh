// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The storage host (`--storage-host <listen>`) on the zenoh API over the cooperative engine, which
//! `--coop-engine` asks in place of the tokio one (`runner::run_storage_host`) in a build with
//! `engine-coop`.
//!
//! One session is the node: a peer listening on `<listen>`, whose document enables its admin space
//! under the permits the flags state, with the storage manager started on it as a plugin
//! (`wz::storage_host::plugin::StorageManagerPlugin`), as upstream's router hosts its storage
//! manager. A storage intent a client writes to the node's admin space (`storage-add` and the
//! others) is written by the admin space as the manager's document it leaves, which the manager
//! applies. A storage it adds without naming a volume is placed where `--storage-host-dir` says
//! (`Session::place_unnamed_storages`): on the filesystem volume rooted there, each storage in the
//! directory of its name, or on the in-memory volume without the flag.
//!
//! The node keeps every storage on its one session, so a client that writes a sample and one that
//! reads it later reach the same storage with nothing to bind again between them, as the tokio host
//! needs (`RuntimeStorageManager::rebind_all`).
//!
//! A plugin of a library the `--plugins` section names is loaded and started by the node itself,
//! as upstream's runtime loads the plugins its configuration names, in a build with
//! `plugin-dynamic-loading`; `--cfg <key>:<value>`, zenohd's own flag, writes the node's
//! `plugins_loading` keys and any other key of its document.
//!
//! What the arguments ask that this host does not carry is refused by its flag before the session
//! opens ([`CoopStorageHost::refused`]), with what states the same on this host where something
//! does.

use std::io;
use std::time::Duration;

use wz::ext::storage_host::UnnamedStorageVolume;
use wz::runtime_tokio::json5::{self, Json5Value};
use wz::storage_host::manager::HostedStorageManager;
use wz::storage_host::plugin::StorageManagerPlugin;
use wz::storage_host::volumes::volume_build::build_declared_volume;
use wz::zenoh_family::zenoh;
use zenoh::sample::SampleKind;
use zenoh::{Config, Session, Wait};

use crate::args::{SessionAdminSpec, TransportTuning};
use crate::coop_demo::{
    admin_members, json_list, json_text, listening_lines, locator_of, tokio_engine_refusal,
    tuning_is_carried, tuning_members, TUNING_NOT_CARRIED,
};

/// The plugin this host starts, beside the plugins of a library the node loads itself.
const STORAGE_MANAGER: &str = "storage_manager";

/// The id of the filesystem volume `--storage-host-dir` roots, the tokio host's.
const DIR_VOLUME: &str = "fs";

/// How often the host reads which storages its manager holds.
const WATCH_PERIOD: Duration = Duration::from_millis(100);

/// The flags of the tokio storage host this one has no part for, each with what states the same on
/// this host. The storage manager's document is upstream's, so what the tokio host takes as a flag
/// is a member of the document here.
pub(crate) const UNCARRIED_FLAGS: [(&str, &str); 4] = [
    (
        "--storage-gc-period-ms",
        "state each storage's `garbage_collection/period` (seconds) in --plugins, \
         `storage_manager/storages/<name>/garbage_collection/period`",
    ),
    (
        "--storage-gc-lifespan-ms",
        "state each storage's `garbage_collection/lifespan` (seconds) in --plugins, \
         `storage_manager/storages/<name>/garbage_collection/lifespan`",
    ),
    (
        "--storage-volume",
        "declare the volume with the libraries it loads from in --plugins, \
         `storage_manager/volumes/<id>/__path__`",
    ),
    (
        "--storage-volume-config",
        "state the volume's configuration beside its `__path__` in --plugins, \
         `storage_manager/volumes/<id>`",
    ),
];

/// Why `args` give `--cfg` to a run that does not read it: the node of the cooperative storage
/// host (`coop_engine` and `--storage-host`) is the one the demo opens from a document it writes
/// before the open, and every other run would leave the key unwritten.
pub(crate) fn cfg_refusal(args: &[String], coop_engine: bool) -> Option<String> {
    let given = args.iter().any(|arg| arg == "--cfg");
    let read = coop_engine && args.iter().any(|arg| arg == "--storage-host");
    (given && !read).then(|| {
        String::from(
            "--cfg writes a key of the node the --coop-engine --storage-host opens, and no other              run reads it",
        )
    })
}

/// The flags of `args` this host has no part for ([`UNCARRIED_FLAGS`]), in the table's order.
pub(crate) fn uncarried_flags(args: &[String]) -> Vec<&'static str> {
    UNCARRIED_FLAGS
        .iter()
        .map(|(flag, _)| *flag)
        .filter(|flag| args.iter().any(|arg| arg == flag))
        .collect()
}

/// What the storage host was asked, as `main` read it from the arguments.
pub(crate) struct CoopStorageHost {
    /// The endpoint the node listens on.
    pub(crate) listen: String,
    /// `--storage-host-dir`: the root of the filesystem volume a storage added without a volume
    /// is placed on.
    pub(crate) storage_dir: Option<String>,
    /// The admin space the node hosts: its permits and its metadata.
    pub(crate) admin: SessionAdminSpec,
    /// `--plugins`: the configuration's `plugins` section, as JSON5 text.
    pub(crate) plugins: Option<String>,
    /// `--cfg <key>:<value>`, repeated: keys of the node's document, written over the host's own
    /// in argv order, as zenohd writes them over its file.
    pub(crate) cfg: Vec<String>,
    /// `--batch-size`, `--lease-ms` and the rest of the transport's tuning.
    pub(crate) tuning: TransportTuning,
    /// Whether `--aggregation-subscribers` or `--aggregation-publishers` was given.
    pub(crate) aggregation: bool,
    /// The flags of the tokio host the arguments gave ([`uncarried_flags`]).
    pub(crate) uncarried: Vec<&'static str>,
}

impl CoopStorageHost {
    /// Why the arguments ask what this host does not carry, one line a flag, with what states the
    /// same here where something does; empty when it carries all of them.
    pub(crate) fn refused(&self) -> Vec<String> {
        let mut refused: Vec<String> = self
            .uncarried
            .iter()
            .map(|flag| {
                let instead = UNCARRIED_FLAGS
                    .iter()
                    .find(|(known, _)| known == flag)
                    .map_or("", |(_, instead)| instead);
                format!("{flag} ({instead})")
            })
            .collect();
        if self.aggregation {
            refused.push(String::from(
                "--aggregation-subscribers/--aggregation-publishers (a storage declares its own \
                 subscriber and queryable on the node's session)",
            ));
        }
        if !tuning_is_carried(&self.tuning) {
            refused.push(String::from(TUNING_NOT_CARRIED));
        }
        if self.storage_dir.is_some() && !cfg!(feature = "storage-backend-filesystem") {
            refused.push(String::from(
                "--storage-host-dir (this build carries no filesystem volume; build with \
                 `storage-backend-filesystem`)",
            ));
        }
        refused
    }

    /// The configuration the node opens with: a peer listening on its endpoint that scouts for
    /// nobody, its admin space, its tuning, the `plugins` section the arguments state and, with
    /// `--storage-host-dir`, the filesystem volume rooted there; then each `--cfg` key.
    pub(crate) fn config(&self) -> io::Result<Config> {
        let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidInput, message);
        let mut members: Vec<(&str, String)> = vec![
            ("mode", json_text("peer")),
            ("listen/endpoints", json_list(&[&locator_of(&self.listen)])),
            ("connect/endpoints", json_list(&[])),
            ("scouting/multicast/enabled", "false".to_owned()),
        ];
        members.extend(tuning_members(&self.tuning));
        members.extend(admin_members(Some(&self.admin)));
        if let Some(section) = &self.plugins {
            members.push((
                "plugins",
                plugins_section(section, self.storage_dir.is_some())?,
            ));
        }
        if let Some(dir) = &self.storage_dir {
            // The volume's id names its backend, upstream's filesystem backend's.
            members.push((
                "plugins/storage_manager/volumes/fs",
                format!("{{ root: {} }}", json_text(dir)),
            ));
        }
        let mut config = Config::default();
        for (key, value) in members {
            config
                .insert_json5(key, &value)
                .map_err(|e| invalid(format!("{key} = {value}: {e}")))?;
        }
        for pair in &self.cfg {
            let (key, value) = cfg_pair(pair)?;
            config
                .insert_json5(key, value)
                .map_err(|e| invalid(format!("--cfg {pair}: {e}")))?;
        }
        Ok(config)
    }

    /// Where the node places a storage added without a volume.
    fn placement(&self) -> UnnamedStorageVolume {
        match self.storage_dir {
            Some(_) => UnnamedStorageVolume::Filesystem(DIR_VOLUME.to_owned()),
            None => UnnamedStorageVolume::Memory,
        }
    }
}

/// One `--cfg` value as zenohd reads it, `<key>:<value>` split at the first colon with the key's
/// leading `/` dropped. Refused where zenohd panics, with no colon, and where it would take the
/// value as the whole configuration, with no key: this host writes the document it opens with.
fn cfg_pair(pair: &str) -> io::Result<(&str, &str)> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidInput, message);
    let Some((key, value)) = pair.split_once(':') else {
        return Err(invalid(format!(
            "--cfg accepts KEY:VALUE pairs. {pair} is not a valid KEY:VALUE pair."
        )));
    };
    let key = key.strip_prefix('/').unwrap_or(key);
    if key.is_empty() {
        return Err(invalid(format!(
            "--cfg {pair}: an empty KEY is the whole configuration, which this host writes itself;              name the keys"
        )));
    }
    Ok((key, value))
}

/// The `plugins` section `text` states, as the configuration takes it: refused where it
/// configures a plugin other than the storage manager in a build whose node loads no plugin of a
/// library, or, beside `--storage-host-dir` (`dir`), a volume of the id that flag roots.
fn plugins_section(text: &str, dir: bool) -> io::Result<String> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidInput, message);
    let section = json5::parse(text)
        .map_err(|e| invalid(format!("--plugins {text}: no JSON5 document: {e}")))?;
    let Json5Value::Object(members) = &section else {
        return Err(invalid(format!("--plugins {text}: no object of plugins")));
    };
    let loads_libraries = cfg!(feature = "plugin-dynamic-loading");
    let library = members.iter().find(|(name, _)| name != STORAGE_MANAGER);
    if let Some((other, _)) = library.filter(|_| !loads_libraries) {
        return Err(invalid(format!(
            "--plugins configures `{other}`, a plugin of a library, which this build does not \
             load (build with `plugin-dynamic-loading`); it starts `{STORAGE_MANAGER}`"
        )));
    }
    if dir
        && section
            .get(&format!("{STORAGE_MANAGER}/volumes/{DIR_VOLUME}"))
            .is_some()
    {
        return Err(invalid(format!(
            "--plugins declares the volume `{DIR_VOLUME}`, which --storage-host-dir roots; name \
             one of them"
        )));
    }
    Ok(section.to_json5_text())
}

/// The storages the storage manager's `storages` member `document` holds, each with the id of
/// the volume it is on, in the document's order; none for no document.
fn hosted_storages(document: Option<&str>) -> Vec<(String, String)> {
    let Some(Ok(Json5Value::Object(storages))) = document.map(json5::parse) else {
        return Vec::new();
    };
    storages
        .into_iter()
        .map(|(name, storage)| {
            // A volume is named by its id, or stated with its id and its parameters.
            let volume = match storage.get("volume") {
                Some(Json5Value::String(id)) => id.clone(),
                Some(stated) => match stated.get("id") {
                    Some(Json5Value::String(id)) => id.clone(),
                    _ => stated.to_json5_text(),
                },
                None => String::new(),
            };
            (name, volume)
        })
        .collect()
}

/// The lines that tell a change of the hosted storages from `before` to `after`, the tokio
/// host's words: each storage that came, then each that went.
fn storage_lines(before: &[(String, String)], after: &[(String, String)]) -> Vec<String> {
    let state = if after.is_empty() {
        "Loaded"
    } else {
        "Started"
    };
    let came = after
        .iter()
        .filter(|hosted| !before.contains(hosted))
        .map(|(name, volume)| {
            format!(
                "wz-ap-demo storage-host: spawned live storage '{name}' — storage_manager Started \
                 (volume '{volume}')"
            )
        });
    let went = before
        .iter()
        .filter(|hosted| !after.contains(hosted))
        .map(|(name, _)| {
            format!("wz-ap-demo storage-host: despawned '{name}' — storage_manager {state}")
        });
    came.chain(went).collect()
}

/// The storages the node's storage manager holds now, read from its document: a write of the
/// document is applied by the manager before it lands (`StorageManagerPlugin`'s check), so what the
/// document holds is what the manager hosts.
fn hosted_now(session: &Session) -> Vec<(String, String)> {
    let document = session
        .config()
        .get(&format!("plugins/{STORAGE_MANAGER}/storages"))
        .ok();
    hosted_storages(document.as_deref())
}

/// Run the storage host `host` asks until the shutdown signal.
pub(crate) async fn run(host: CoopStorageHost) -> io::Result<()> {
    if let Some(why) = tokio_engine_refusal() {
        return Err(io::Error::new(io::ErrorKind::Unsupported, why));
    }
    let refused = host.refused();
    if !refused.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "the cooperative storage host does not carry {}",
                refused.join(", ")
            ),
        ));
    }
    let session = zenoh::open(host.config()?)
        .wait()
        .map_err(io::Error::other)?;
    session.place_unnamed_storages(host.placement());
    let root = format!("@/{}/peer", session.zid());
    log::info!(
        "wz-ap-demo storage-host: adminspace read permit = {}",
        host.admin.read
    );
    log::info!(
        "wz-ap-demo storage-host: adminspace write permit = {}",
        host.admin.write
    );
    if let Some(dir) = &host.storage_dir {
        log::info!(
            "wz-ap-demo storage-host: durable filesystem volume '{DIR_VOLUME}' rooted at {dir} \
             (hosted storages persist across a host restart)"
        );
    }
    // A client's session is its transport to the node: it is Established when the transport
    // opens and ended when it closes, after everything the client sent on it was dispatched.
    let _clients = session
        .info()
        .transport_events_listener()
        .callback(|event| {
            let zid = event.transport().zid();
            match event.kind() {
                SampleKind::Put => {
                    log::info!("wz-ap-demo storage-host: client session Established: {zid}")
                }
                SampleKind::Delete => {
                    log::info!("wz-ap-demo storage-host: client session ended: {zid}")
                }
            }
        })
        .wait()
        .map_err(io::Error::other)?;
    let failed = StorageManagerPlugin::start(&session, HostedStorageManager::new, |volume| {
        build_declared_volume(volume).map_err(|e| e.to_string())
    })
    .map_err(io::Error::other)?;
    for failure in failed {
        log::warn!("wz-ap-demo storage-host: {failure}");
    }
    let mut hosted = hosted_now(&session);
    for line in storage_lines(&[], &hosted) {
        log::info!("{line}");
    }
    let locators: Vec<String> = session
        .info()
        .locators()
        .wait()
        .iter()
        .map(ToString::to_string)
        .collect();
    for line in listening_lines(&locators, &host.listen) {
        log::info!("{line}");
    }
    log::info!(
        "wz-ap-demo storage-host: listening on {}; config WRITE at {root}/config/** on the \
         cooperative engine (storage-add/-del write the storage manager's document, which the \
         manager applies)",
        host.listen
    );
    // The readiness line a client reads the node's admin root from, once everything it could ask
    // is in place.
    log::info!("wz-ap-demo storage-host: adminspace config GET at {root}/config");

    let shutdown = crate::shutdown::shutdown_signal();
    tokio::pin!(shutdown);
    let mut watch = tokio::time::interval(WATCH_PERIOD);
    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => {
                log::info!("wz-ap-demo storage-host: graceful shutdown");
                break;
            }
            _ = watch.tick() => {
                let now = hosted_now(&session);
                for line in storage_lines(&hosted, &now) {
                    log::info!("{line}");
                }
                hosted = now;
            }
        }
    }
    session.close().wait().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> CoopStorageHost {
        CoopStorageHost {
            listen: String::from("127.0.0.1:7447"),
            storage_dir: None,
            admin: SessionAdminSpec {
                read: true,
                write: true,
                metadata: None,
            },
            plugins: None,
            cfg: Vec::new(),
            tuning: TransportTuning::default(),
            aggregation: false,
            uncarried: Vec::new(),
        }
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn read(config: &Config, key: &str) -> String {
        config
            .get_json(key)
            .unwrap_or_else(|e| panic!("{key}: {e}"))
    }

    /// The node is a peer that listens where it is told, scouts for nobody and hosts its admin
    /// space under the permits stated. Turned red by a configuration that leaves the admin space
    /// off, the write permit unstated, or the endpoint as the demo writes it.
    #[test]
    fn the_node_is_a_listening_peer_hosting_its_admin_space() {
        let config = host().config().expect("a configuration");
        assert_eq!(read(&config, "mode"), r#""peer""#);
        assert_eq!(
            read(&config, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7447"]"#
        );
        assert_eq!(read(&config, "scouting/multicast/enabled"), "false");
        assert_eq!(read(&config, "adminspace/enabled"), "true");
        assert_eq!(read(&config, "adminspace/permissions/write"), "true");
        assert_eq!(host().placement(), UnnamedStorageVolume::Memory);
    }

    /// `--storage-host-dir` declares the filesystem volume rooted there and places a storage added
    /// without a volume on it. Turned red by a volume declared under another id than the one the
    /// placement names, or a root left out.
    #[cfg(feature = "storage-backend-filesystem")]
    #[test]
    fn a_storage_dir_roots_the_volume_unnamed_storages_are_placed_on() {
        let host = CoopStorageHost {
            storage_dir: Some(String::from("/srv/store")),
            ..host()
        };
        assert_eq!(host.refused(), Vec::<String>::new());
        let config = host.config().expect("a configuration");
        let volume = read(&config, "plugins/storage_manager/volumes/fs");
        assert!(volume.contains(r#""root":"/srv/store""#), "{volume}");
        assert_eq!(
            host.placement(),
            UnnamedStorageVolume::Filesystem(String::from(DIR_VOLUME))
        );
    }

    /// A build without the filesystem volume refuses `--storage-host-dir` by its name rather
    /// than placing storages in memory. Turned red by a refusal that does not read the build.
    #[cfg(not(feature = "storage-backend-filesystem"))]
    #[test]
    fn a_storage_dir_is_refused_by_a_build_without_the_filesystem_volume() {
        let host = CoopStorageHost {
            storage_dir: Some(String::from("/srv/store")),
            ..host()
        };
        let refused = host.refused();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].starts_with("--storage-host-dir"), "{refused:?}");
    }

    /// The storage manager's member of `--plugins` is the node's document, a plugin of a library
    /// is the node's to load where the build loads one and refused by its name where it does not,
    /// and a section that declares the volume `--storage-host-dir` roots is refused by what it
    /// names. Turned red by a section passed through unread, or by a library plugin dropped from a
    /// build that loads it.
    #[test]
    fn the_plugins_section_configures_the_storage_manager_and_the_libraries() {
        let section = r#"{ storage_manager: { storages: { s: { key_expr: "demo/**", volume: "memory" } } } }"#;
        let config = CoopStorageHost {
            plugins: Some(section.to_owned()),
            ..host()
        }
        .config()
        .expect("a configuration");
        assert!(read(&config, "plugins/storage_manager/storages/s/key_expr").contains("demo/**"));

        let library = CoopStorageHost {
            plugins: Some(String::from(r#"{ wz_example: { __path__: "/lib/x.so" } }"#)),
            ..host()
        }
        .config();
        if cfg!(feature = "plugin-dynamic-loading") {
            let config = library.expect("the node loads the plugins of a library");
            assert_eq!(
                read(&config, "plugins/wz_example/__path__"),
                r#""/lib/x.so""#
            );
        } else {
            let refused = library.expect_err("a build that loads none refuses it");
            assert!(
                refused.to_string().contains("`wz_example`")
                    && refused.to_string().contains("plugin-dynamic-loading"),
                "{refused}"
            );
        }

        let clash = plugins_section(
            r#"{ storage_manager: { volumes: { fs: { backend: "fs" } } } }"#,
            true,
        )
        .expect_err("the volume the dir roots is refused");
        assert!(clash.to_string().contains("`fs`"), "{clash}");
        assert!(plugins_section(
            r#"{ storage_manager: { volumes: { fs: { backend: "fs" } } } }"#,
            false
        )
        .is_ok());
        assert!(plugins_section("[1]", false).is_err());
    }

    /// Each flag of the tokio host this one does not carry is refused by its name, with what
    /// states the same here, and so are the aggregates; a host asked none of them is refused
    /// nothing (the CONTROL). Turned red by a flag dropped from [`UNCARRIED_FLAGS`] or a refusal
    /// that names no replacement.
    #[test]
    fn a_flag_of_the_tokio_host_is_refused_by_name() {
        assert_eq!(host().refused(), Vec::<String>::new(), "CONTROL");
        let args = words(&[
            "--storage-host",
            "127.0.0.1:7447",
            "--storage-gc-period-ms",
            "10",
            "--storage-volume",
            "/lib/v.so",
            "--plugins",
            "{}",
        ]);
        let uncarried = uncarried_flags(&args);
        assert_eq!(uncarried, ["--storage-gc-period-ms", "--storage-volume"]);
        let refused = CoopStorageHost {
            uncarried,
            aggregation: true,
            ..host()
        }
        .refused();
        assert_eq!(refused.len(), 3, "{refused:?}");
        assert!(
            refused[0].contains("garbage_collection/period"),
            "{refused:?}"
        );
        assert!(refused[2].starts_with("--aggregation"), "{refused:?}");
        for (flag, instead) in UNCARRIED_FLAGS {
            assert_eq!(uncarried_flags(&words(&[flag])), [flag]);
            assert!(!instead.is_empty(), "{flag}");
        }
    }

    /// Each `--cfg` key is written into the node's document after the host's own, in argv order,
    /// so a later one wins, as zenohd writes its `--cfg` over its file; a leading `/` of the key is
    /// dropped. Turned red by a pair applied before the host's keys or not at all.
    #[test]
    fn a_cfg_pair_writes_its_key_over_the_hosts_own() {
        let config = CoopStorageHost {
            cfg: words(&[
                "plugins_loading/enabled:true",
                r#"/plugins_loading/search_dirs:["/opt/wz/plugins"]"#,
                "scouting/multicast/enabled:true",
                "scouting/multicast/enabled:false",
                r#"mode:"router""#,
            ]),
            ..host()
        }
        .config()
        .expect("a configuration");
        assert_eq!(read(&config, "plugins_loading/enabled"), "true");
        assert!(read(&config, "plugins_loading/search_dirs").contains("/opt/wz/plugins"));
        assert_eq!(read(&config, "scouting/multicast/enabled"), "false");
        assert_eq!(read(&config, "mode"), r#""router""#);
    }

    /// A `--cfg` value with no colon is refused in zenohd's words, one with no key is refused as the
    /// whole configuration this host writes itself, and one the configuration does not take is
    /// refused by the pair. Turned red by a pair that is dropped rather than refused.
    #[test]
    fn a_cfg_pair_that_names_no_key_is_refused() {
        let refused = |pair: &str| {
            CoopStorageHost {
                cfg: words(&[pair]),
                ..host()
            }
            .config()
            .expect_err(pair)
            .to_string()
        };
        assert!(
            refused("plugins_loading").contains("is not a valid KEY:VALUE pair"),
            "{}",
            refused("plugins_loading")
        );
        assert!(
            refused(":{}").contains("an empty KEY"),
            "{}",
            refused(":{}")
        );
        assert!(
            refused("/:{}").contains("an empty KEY"),
            "{}",
            refused("/:{}")
        );
        assert!(
            refused("plugins_loading/enabled:7").starts_with("--cfg plugins_loading/enabled:7"),
            "{}",
            refused("plugins_loading/enabled:7")
        );
    }

    /// `--cfg` is read by the cooperative storage host alone, and any other run that is given it
    /// is refused by the flag. Turned red by a run that takes the flag and leaves its key unwritten.
    #[test]
    fn a_cfg_pair_is_refused_by_a_run_that_does_not_read_it() {
        let storage_host = words(&["--storage-host", "127.0.0.1:7447", "--cfg", "a:1"]);
        assert_eq!(cfg_refusal(&storage_host, true), None, "CONTROL");
        assert!(cfg_refusal(&storage_host, false).is_some());
        assert!(cfg_refusal(
            &words(&["--listen", "127.0.0.1:7447", "--cfg", "a:1"]),
            true
        )
        .is_some());
        assert_eq!(
            cfg_refusal(&words(&["--storage-host", "127.0.0.1:7447"]), false),
            None
        );
    }

    /// The storages of a document are each named with the volume it is on, whether the volume is
    /// named or stated with its id; no document holds none. Turned red by a stated volume read as
    /// no id.
    #[test]
    fn the_hosted_storages_are_read_from_the_document() {
        assert_eq!(hosted_storages(None), Vec::new());
        assert_eq!(
            hosted_storages(Some(
                r#"{ "a": { "key_expr": "a/**", "volume": "memory" },
                     "b": { "key_expr": "b/**", "volume": { "id": "fs", "dir": "b" } } }"#
            )),
            [
                (String::from("a"), String::from("memory")),
                (String::from("b"), String::from("fs")),
            ]
        );
    }

    /// A storage that comes is told as spawned on its volume and one that goes as despawned, with
    /// the manager's state after it; an unchanged set tells nothing. Turned red by a change told
    /// twice or not at all.
    #[test]
    fn a_change_of_the_hosted_storages_is_told_once() {
        let a = (String::from("a"), String::from("fs"));
        let b = (String::from("b"), String::from("memory"));
        let both = [a.clone(), b.clone()];
        let only_a = std::slice::from_ref(&a);
        let only_b = std::slice::from_ref(&b);
        assert_eq!(storage_lines(only_a, only_a), Vec::<String>::new());
        assert_eq!(
            storage_lines(only_a, &both),
            [
                "wz-ap-demo storage-host: spawned live storage 'b' — storage_manager Started \
              (volume 'memory')"
            ]
        );
        assert_eq!(
            storage_lines(&both, only_b),
            ["wz-ap-demo storage-host: despawned 'a' — storage_manager Started"]
        );
        assert_eq!(
            storage_lines(only_b, &[]),
            ["wz-ap-demo storage-host: despawned 'b' — storage_manager Loaded"]
        );
    }
}
