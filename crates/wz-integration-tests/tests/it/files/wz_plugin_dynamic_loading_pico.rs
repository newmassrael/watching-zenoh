// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.22 `plugin-dynamic-loading` — the node of the cooperative storage host
//! (`--coop-engine --storage-host`) loads a plugin of a library its `plugins`
//! section names, as upstream's runtime loads the plugins its configuration
//! names, and a real zenoh-pico reads it out of the admin space beside the
//! storage manager the node composes.
//!
//! ## The discriminator
//!
//! `AdminPlugin::path` carries `"__static_lib__"` for a plugin linked into the
//! program, the path upstream's plugins manager reports of a statically linked
//! plugin, which has no library file. A plugin loaded from a library reports the
//! FILE IT WAS LOADED FROM. So the witness is one GET, two records, one carrying
//! `"__static_lib__"` and the other the path of the library this test built,
//! which a node that faked the load would have to fabricate.
//!
//! ## What each leg claims
//!
//! - **leg 1** — `plugin-dynamic-loading` and `plugin-manager`. The library's
//!   path and the `Started` state can only come from a real load whose library
//!   the node kept and reported.
//! - **leg 2** — the CONTROL that makes leg 1 mean something: handed a real,
//!   loadable shared object that is not a wz plugin, the node refuses it at its
//!   entry, stays up, and reports it declared.
//! - **leg 3** — the section changed over the wire starts, refuses an edit of,
//!   and stops a library plugin.
//!
//! ## Why every fn name begins `wz_plugin`
//!
//! Layer E runs a CATCH-ALL `--ignored` sweep over this crate against the
//! DEFAULT demo binary, and `--skip` matches the TEST FUNCTION name. A test that
//! needs a non-default binary must be excludable by its own name.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::bounded::BoundedChild as _;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, read_captured, wait_for_substring, wz_ap_demo_binary,
    zenoh_pico_cli_binary, ChildGuard, PortReservation,
};

/// The example plugin's library the node is asked to load, the test fixture of that name. Nothing
/// links it, so what it is built from is in no dep-info: its sources and its build script's are
/// declared beside it.
fn example_plugin_so() -> PathBuf {
    wz_codegen_build::data_dir("crates/wz-plugin-example");
    wz_codegen_build::data_dir("crates/wz-plugin-abi");
    wz_codegen_build::data_dir("crates/wz-library-abi");
    wz_codegen_build::data_dir("crates/wz-cdylib-build");
    wz_codegen_build::ensure_fixture("wz-plugin-example")
}

/// That library as the absolute path the node reports it loaded from.
fn the_built_example() -> PathBuf {
    example_plugin_so()
        .canonicalize()
        .expect("the fixture's library exists")
}

/// A `plugins` section naming the plugin `id` by the library at `path`.
fn section_naming(id: &str, path: &Path) -> String {
    format!(
        "{{ {id}: {{ __path__: {:?} }} }}",
        path.display().to_string()
    )
}

/// The node's log and the lines it wrote until it was ready.
struct Host {
    child: ChildGuard,
    log: std::fs::File,
    ready: String,
    root: String,
    addr: String,
}

impl Host {
    fn stop(&mut self) {
        let _ = self.child.child_mut().kill();
        let _ = self.child.child_mut().wait_bounded();
    }

    /// Wait for the node's own line, or fail with its log.
    fn says(&mut self, line: &str, step: &str) {
        if let Err(c) = wait_for_substring(&mut self.log, line, Duration::from_secs(15)) {
            self.stop();
            panic!("{step}: the node never said `{line}` within 15s\n--- host ---\n{c}");
        }
    }

    /// pico's records under the node's `plugins` key, or fail with both logs.
    fn plugins(&mut self) -> String {
        pico_get_plugins(&self.root, &self.addr).unwrap_or_else(|c| {
            let h = read_captured(&mut self.log);
            panic!(
                "pico z_get never saw the terminating Final\n--- z_get ---\n{c}\n--- host ---\n{h}"
            )
        })
    }
}

/// Spawn the cooperative storage host with the `plugins` section `section`, returning it once its
/// admin space is up.
fn spawn_plugin_host(section: Option<&str>, extra_args: &[&str], role: &str) -> Host {
    let port_res = PortReservation::pick();
    let addr = format!("127.0.0.1:{}", port_res.port());

    let stderr = tempfile::tempfile().expect("tempfile for host stderr");
    let writer = stderr.try_clone().expect("dup host stderr handle");
    let mut log = stderr;

    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);
    let mut cmd = Command::new(&demo);
    cmd.args(["--coop-engine", "--storage-host"]).arg(&addr);
    if let Some(section) = section {
        cmd.arg("--plugins").arg(section);
    }
    cmd.args(extra_args);
    cmd.env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::from(writer));

    let mut child = ChildGuard::wrap(
        format!("wz-ap-demo --coop-engine --storage-host ({role})"),
        cmd.spawn().expect("spawn wz-ap-demo storage host"),
    );

    // The build check runs before any wire wait: the demo prints its banner ahead of every mode
    // branch, so a binary without the features fails here naming them.
    let banner = match wait_for_substring(&mut log, "BUILD FEATURES = [", Duration::from_secs(5)) {
        Ok(c) => c,
        Err(c) => {
            let _ = child.child_mut().kill();
            let _ = child.child_mut().wait_bounded();
            panic!(
                "the wz-ap-demo ({role}) never printed its BUILD FEATURES line\n--- host ---\n{c}"
            );
        }
    };
    let line = banner
        .lines()
        .find(|l| l.contains("BUILD FEATURES = ["))
        .expect("the banner line was just matched");
    for feature in ["plugin-dynamic-loading", "engine-coop"] {
        assert!(
            line.split([' ', '[', ']']).any(|word| word == feature),
            "the wz-ap-demo ({role}) was built WITHOUT `{feature}`, so its node loads no \
             plugin of a library. Build it with `--features \
             engine-coop,plugin-dynamic-loading,zenoh-config`.\n{line}"
        );
    }

    let tail = match wait_for_substring(
        &mut log,
        "adminspace config GET at ",
        Duration::from_secs(15),
    ) {
        Ok(c) => c,
        Err(c) => {
            let _ = child.child_mut().kill();
            let _ = child.child_mut().wait_bounded();
            panic!("the storage host ({role}) never registered its admin space\n--- host ---\n{banner}{c}");
        }
    };
    let ready = format!("{banner}{tail}");
    let root = ready
        .lines()
        .find_map(|l| l.split_once("adminspace config GET at "))
        .map(|(_, rest)| rest.trim().to_string())
        .and_then(|k| k.strip_suffix("/config").map(str::to_owned))
        .unwrap_or_else(|| panic!("no scrapeable admin root\n--- host ---\n{ready}"));

    drop(port_res);
    Host {
        child,
        log,
        ready,
        root,
        addr,
    }
}

/// pico's `z_get` over the plugins subtree, captured to the terminating Final.
fn pico_get_plugins(root: &str, addr: &str) -> Result<String, String> {
    let z_get = zenoh_pico_cli_binary("z_get");
    let stdout = tempfile::tempfile().expect("tempfile for z_get stdout");
    let writer = stdout.try_clone().expect("dup z_get stdout handle");
    let mut reader = stdout;

    let mut child = ChildGuard::wrap(
        "z_get client (zenoh-pico)",
        Command::new("stdbuf")
            .args(["-oL", "-eL"])
            .arg(&z_get)
            .args([
                "-k",
                &format!("{root}/plugins/**"),
                "-e",
                &format!("tcp/{addr}"),
                "-m",
                "client",
            ])
            .stdout(Stdio::from(writer))
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn z_get via stdbuf"),
    );
    let done = wait_for_substring(
        &mut reader,
        "Received query final notification",
        Duration::from_secs(15),
    );
    let _ = child.child_mut().kill();
    let _ = child.child_mut().wait_bounded();
    done
}

/// The record pico decoded at `<root>/plugins/<id>`, if any.
fn record<'a>(out: &'a str, root: &str, id: &str) -> Option<&'a str> {
    out.lines()
        .find(|l| l.contains(&format!("('{root}/plugins/{id}':")))
}

/// The absolute path of the C library this test program runs on: a real, loadable shared object
/// that is not a wz plugin, named as a document names a library.
fn the_c_library() -> PathBuf {
    let maps = std::fs::read_to_string("/proc/self/maps").expect("read this program's mappings");
    maps.lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .find(|path| {
            Path::new(path)
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("libc.so"))
        })
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("this program maps no C library\n{maps}"))
}

// Three of the §5.22 atoms are each bound by their own damage, and each damage changes a
// DIFFERENT field of the record the real pico decodes:
//
//   `plugin-abi-compat` — `wz_library_abi::Entry::compatibility`. Forced to return MajorMismatch, the load
//   is refused and this leg reds with the plugin `Declared`, while the CONTROL leg below (which
//   expects a refusal) stays green.
//
//   `plugin-host-trait` — `PluginTable`, the table of names and calls. Reading `version` from the
//   `name` field reds only the version assertion: the pico decodes `"version":"wz_example"`.
//
//   `plugin-lifecycle` — Declared->Loaded->Started. Suppressing only the final transition reds
//   the state assertion alone: the pico decodes `"state":"Loaded"`.
//
// All are wz->pico: wz produces the admin record, a real zenoh-pico z_get decodes it.
// wz-proves: plugin-dynamic-loading wz->pico
// wz-proves: plugin-manager wz->pico
// wz-proves: plugin-abi-compat wz->pico
// wz-proves: plugin-host-trait wz->pico
// wz-proves: plugin-lifecycle wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features engine-coop,plugin-dynamic-loading,zenoh-config + wz-plugin-example cdylib + zenoh-pico z_get CLI); Layer C1bp runs via --ignored"]
fn wz_plugin_dlopened_is_read_by_a_real_pico_beside_the_static_one() {
    let so = the_built_example();
    let mut host = spawn_plugin_host(Some(&section_naming("wz_example", &so)), &[], "with-plugin");
    // The node loads the section's plugins as it opens, before its admin space is ready.
    assert!(
        host.ready
            .contains("Successfully started plugin wz_example"),
        "the node never started the plugin its section names\n--- host ---\n{}",
        host.ready
    );

    let out = host.plugins();
    host.stop();

    // The library's record: the path it was loaded from and a Started state.
    let dynamic = record(&out, &host.root, "wz_example").unwrap_or_else(|| {
        panic!(
            "pico decoded no record for the plugin at `{}/plugins/wz_example`\n--- z_get ---\n{out}",
            host.root
        )
    });
    assert!(
        dynamic.contains(&format!(r#""path":"{}""#, so.display())),
        "the record carries the path of the library this test built, a value the node could \
         only have because it loaded that file\n  got: {dynamic}"
    );
    assert!(
        dynamic.contains(r#""state":"Started""#) && dynamic.contains(r#""version":"0.1.0""#),
        "the plugin's own version and its Started state come back through the call table\n  \
         got: {dynamic}"
    );
    assert!(
        dynamic.contains(r#""long_version":"v"#),
        "the plugin's long version comes back through its table\n  got: {dynamic}"
    );

    // The storage manager in the SAME reply set: the contrast that makes the path a
    // discriminator rather than a string.
    let static_rec = record(&out, &host.root, "storage_manager").unwrap_or_else(|| {
        panic!("pico decoded no record for the storage manager\n--- z_get ---\n{out}")
    });
    assert!(
        static_rec.contains(r#""path":"__static_lib__""#),
        "the composed storage manager reports the static marker\n  got: {static_rec}"
    );
}

// wz-proves: none -- the CONTROL arm. Its subject is what the node does NOT do: handed a real,
// loadable shared object that is not a wz plugin, it refuses it at its entry, stays up, and
// reports it as DECLARED rather than loaded. Without it, leg 1 is equally consistent with a node
// that reports whatever path it was handed.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features engine-coop,plugin-dynamic-loading,zenoh-config + zenoh-pico z_get CLI); Layer C1bp runs via --ignored"]
fn wz_plugin_non_plugin_shared_object_is_refused_and_the_node_survives() {
    let not_a_plugin = the_c_library();
    let mut host = spawn_plugin_host(
        Some(&section_naming("libc", &not_a_plugin)),
        &[],
        "with-non-plugin",
    );
    assert!(
        host.ready.contains("exports no `wz_plugin_entry`"),
        "the node never refused the shared object at its entry: it either loaded a non-plugin \
         or said nothing\n--- host ---\n{}",
        host.ready
    );

    // The node is still serving: a node that aborted on a bad plugin fails here rather than at
    // the state assertion below, and the two are different defects.
    let out = host.plugins();
    host.stop();

    assert!(
        record(&out, &host.root, "storage_manager").is_some(),
        "the composed storage manager is still reported\n--- z_get ---\n{out}"
    );
    let refused = record(&out, &host.root, "libc").unwrap_or_else(|| {
        panic!("a refused shared object stays visible as a declaration\n--- z_get ---\n{out}")
    });
    assert!(
        refused.contains(r#""state":"Declared""#),
        "a refused shared object stays at `Declared`\n  got: {refused}"
    );
    for reached in [r#""state":"Loaded""#, r#""state":"Started""#] {
        assert!(
            !refused.contains(reached),
            "a non-plugin must never reach {reached}\n  got: {refused}"
        );
    }
}

/// A one-shot pico `z_put` of `value` at `key`: pico ENCODES the config write, the node's admin
/// space decodes it.
fn pico_put(key: &str, value: &str, addr: &str) {
    let mut child = ChildGuard::wrap(
        "z_put client (zenoh-pico)",
        Command::new(zenoh_pico_cli_binary("z_put"))
            .args([
                "-k",
                key,
                "-v",
                value,
                "-e",
                &format!("tcp/{addr}"),
                "-m",
                "client",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn z_put"),
    );
    let _ = child.child_mut().wait_bounded();
}

/// A delete of `key` from a wz client session: pico's command-line tools carry no delete, and
/// upstream writes no bare `plugins` key, so a plugin leaves the section by its own key's delete.
fn delete(key: &str, addr: &str) {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime for the client");
    runtime.block_on(async {
        let mut config = zenoh::Config::default();
        for (field, value) in [
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/enabled", String::from("false")),
            ("connect/endpoints", format!("[\"tcp/{addr}\"]")),
        ] {
            config.insert_json5(field, &value).expect("a client's key");
        }
        let session = zenoh::open(config).await.expect("a client of the node");
        session.delete(key).await.expect("the delete is sent");
        session.close().await.expect("the client closes");
    });
}

// The section, changed over the wire the way an operator changes a zenohd's: config writes
// below `@/<zid>/peer/config/plugins/`.
//
// 1. Before any write the section names no library, so no `wz_example` record exists while
//    `storage_manager` does — the CONTROL that the GET reaches the plugins leg at all.
// 2. A PUT of `wz_example/__path__` STARTS the plugin from that path: the record pico decodes
//    carries the path and `Started`.
// 3. A PUT BELOW the running plugin is refused with upstream's default checker's words, and the
//    plugin stays `Started`.
// 4. A DELETE of the plugin's key STOPS it: `Loaded`, not gone, because a library stays loaded.
//
// pico encodes the writes (pico->wz) and decodes every record (wz->pico).
// wz-proves: adminspace-config-hotreload pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features engine-coop,plugin-dynamic-loading,zenoh-config + wz-plugin-example cdylib + zenoh-pico z_get/z_put CLIs); Layer C1bp runs via --ignored"]
fn wz_plugin_config_write_starts_and_stops_a_library_plugin_via_pico() {
    let so = the_built_example();
    let mut host = spawn_plugin_host(None, &["--config-write-permit"], "plugins-section");

    // (1) nothing named yet; the storage manager is the control.
    let before = host.plugins();
    assert!(
        record(&before, &host.root, "storage_manager").is_some(),
        "CONTROL: the GET reaches the plugins leg\n--- z_get ---\n{before}"
    );
    assert!(
        record(&before, &host.root, "wz_example").is_none(),
        "no library runs before the section names one\n--- z_get ---\n{before}"
    );

    // (2) the section names it: the node starts it.
    let plugin = format!("{}/config/plugins/wz_example", host.root);
    pico_put(
        &format!("{plugin}/__path__"),
        &format!("{:?}", so.display().to_string()),
        &host.addr,
    );
    // The node's plugin lines are the zenoh family's, which writes upstream's own texts.
    // barrier-origin: zenohd "Successfully started plugin wz_example" -- `zenoh/src/api/loader.rs` @ `Successfully started plugin`
    host.says("Successfully started plugin wz_example", "start");
    let started = host.plugins();
    let rec = record(&started, &host.root, "wz_example").unwrap_or_else(|| {
        panic!("no record for the plugin the section started\n--- z_get ---\n{started}")
    });
    assert!(
        rec.contains(&format!(r#""path":"{}""#, so.display()))
            && rec.contains(r#""state":"Started""#),
        "started from the path the write named\n  got: {rec}"
    );

    // (3) an edit in place is refused by the running plugin.
    pico_put(&format!("{plugin}/refuse"), "true", &host.addr);
    // barrier-origin: zenohd "Runtime configuration change not supported" -- `zenoh/src/api/plugins.rs` @ `Runtime configuration change not supported`
    host.says(
        "Runtime configuration change not supported",
        "edit in place",
    );
    let refused = host.plugins();
    assert!(
        record(&refused, &host.root, "wz_example")
            .is_some_and(|r| r.contains(r#""state":"Started""#)),
        "a refused write changes nothing\n--- z_get ---\n{refused}"
    );

    // (4) the section drops it: the node stops it.
    delete(&plugin, &host.addr);
    // barrier-origin: zenohd "Running plugins: []" -- `zenoh/src/net/runtime/adminspace.rs` @ `Running plugins:`
    host.says("Running plugins: []", "stop");
    let stopped = host.plugins();
    host.stop();
    let rec = record(&stopped, &host.root, "wz_example")
        .unwrap_or_else(|| panic!("a stopped library stays visible\n--- z_get ---\n{stopped}"));
    assert!(
        rec.contains(r#""state":"Loaded""#),
        "stopped, and its library still loaded\n  got: {rec}"
    );
}
