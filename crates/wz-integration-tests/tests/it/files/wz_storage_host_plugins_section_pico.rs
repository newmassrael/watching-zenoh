// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2787 (§5.23 `adminspace-config-hotreload`) — a stock zenoh-pico client
//! drives the storage manager's DECLARATIVE document on a wz `--storage-host`,
//! over the wire, the way an operator drives a zenohd's: by writing config keys
//! below `@/<zid>/peer/config/plugins/storage_manager/`.
//!
//! ## What each step witnesses
//!
//! 1. A PUT of one storage's declaration STARTS the plugin (the notification
//!    plane: the document appeared) and hosts the storage on the `memory`
//!    volume a started plugin always has — read back by the foreign client
//!    through the status sub-tree, and by writing to and reading from the
//!    storage itself.
//! 2. A PUT of ONE FIELD of that declaration is merged into the document, and
//!    the storage is re-created under the new key expression (the validator:
//!    old and new documents diffed, the difference applied).
//! 3. A PUT naming a volume nobody declared is REFUSED by the running plugin,
//!    and changes nothing: the storage from step 2 is still there, and the
//!    refused one never appears.
//! 4. A PUT emptying `storages` removes the storage (the diff's delete).
//! 5. A PUT of the whole section as `{}` STOPS the plugin.
//!
//! Every step is a PUT because the only foreign write client this tree
//! provisions is pico's `z_put`; upstream's DELETE of the same keys takes the
//! same route in wz (`WzConfig::remove_by_key_with`) and is witnessed below
//! the wire by the Rust API's
//! `a_started_plugin_is_put_each_write_of_its_configuration_through_the_admin_space`.
//!
//! ## Positive edges only
//!
//! Every wait is on a line that MUST appear: the host's own verdict for each
//! write (written, or refused), pico's `Received query final notification`.
//!
//! ## On both engines
//!
//! Each leg stands twice: on the tokio storage host and on the cooperative engine's
//! (`--coop-engine`), whose node is upstream's. That node starts the storage manager
//! as a plugin before it is ready and keeps it `Started`, and it writes no verdict
//! line for a write of its document: its host logs each storage that comes or goes,
//! and the rest is read where a client reads it, in the status sub-tree. A write that
//! refuses or that changes a storage in place leaves no line, so the cooperative form
//! reads it after a later write that does. The plugin is one the application started,
//! which a write of the `plugins` section does not stop (the zenoh crate brings only
//! the plugins of a library to the section), so step 5 is the tokio host's alone.
//!
//! ## Which binary this rides
//!
//! Layer E6h's SECOND build, `wz-ap-demo --features
//! adminspace-config-hotreload,zenoh-config`: the storage host applies a
//! config-key write only with `zenoh-config`, and the first build lacks it.
//! Cargo uplifts every feature variant of `wz-ap-demo` to one path, so this
//! test is only safe inside the lane that built it, after its first test.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::bounded::BoundedChild as _;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, read_captured, wait_for_substring,
    zenoh_pico_cli_binary, ChildGuard, DemoRun, PortReservation, COOP_ENGINE, COOP_RUN, TOKIO_RUN,
};

/// A one-shot pico `z_get` on `keyexpr`, captured up to its terminating Final.
fn pico_get_output(z_get: &Path, keyexpr: &str, addr: &str) -> String {
    let g_stdout = tempfile::tempfile().expect("tempfile for z_get stdout");
    let g_writer = g_stdout.try_clone().expect("dup z_get stdout handle");
    let mut g_reader = g_stdout;
    let mut g_child = ChildGuard::wrap(
        "z_get client (zenoh-pico)",
        Command::new("stdbuf")
            .args(["-oL", "-eL"])
            .arg(z_get)
            .args(["-k", keyexpr, "-e", &format!("tcp/{addr}"), "-m", "client"])
            .stdout(Stdio::from(g_writer))
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn z_get via stdbuf"),
    );
    let done = wait_for_substring(
        &mut g_reader,
        "Received query final notification",
        Duration::from_secs(15),
    );
    let _ = g_child.child_mut().kill();
    let _ = g_child.child_mut().wait_bounded();
    match done {
        Ok(c) => c,
        Err(c) => {
            panic!("pico z_get never saw the terminating Final within 15s\n--- z_get ---\n{c}")
        }
    }
}

/// The pico-decoded reply body at `key`, if one came back.
fn pico_body_at(out: &str, key: &str) -> Option<String> {
    let marker = format!("('{key}': '");
    out.lines().find_map(|l| {
        let (_, rest) = l.split_once(&marker)?;
        rest.rsplit_once('\'').map(|(body, _)| body.to_string())
    })
}

/// A one-shot pico `z_put` of `value` at `key`.
fn pico_put(z_put: &Path, key: &str, value: &str, addr: &str) {
    let mut child = ChildGuard::wrap(
        "z_put client (zenoh-pico)",
        Command::new(z_put)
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

/// Wait for the host's verdict line, or fail naming the step.
///
/// The lines it is asked for end `written|deleted <origin> -- storage_manager
/// plugin running|not running`, where the origin (`over the wire`, `from
/// --plugins`) and `not running` are values with spaces in them, so the one
/// template that prints them is named rather than searched for.
// barrier-producer: crates/wz-ap-demo/src/runner.rs @ "plugins config key {key} {} {origin} — storage_manager plugin {}" for "plugins config key plugins/storage_manager/storages/demo written over the wire — storage_manager plugin running"
// barrier-producer: crates/wz-ap-demo/src/runner.rs @ "plugins config key {key} {} {origin} — storage_manager plugin {}" for "plugins config key plugins/storage_manager/storages/demo/key_expr written over the wire — storage_manager plugin running"
// barrier-producer: crates/wz-ap-demo/src/runner.rs @ "plugins config key {key} {} {origin} — storage_manager plugin {}" for "plugins config key plugins/storage_manager/storages written over the wire — storage_manager plugin running"
// barrier-producer: crates/wz-ap-demo/src/runner.rs @ "plugins config key {key} {} {origin} — storage_manager plugin {}" for "plugins config key plugins written over the wire — storage_manager plugin not running"
// barrier-producer: crates/wz-ap-demo/src/runner.rs @ "plugins config key {key} {} {origin} — storage_manager plugin {}" for "plugins config key plugins written from --plugins — storage_manager plugin running"
fn host_says(host: &mut ChildGuard, log: &mut std::fs::File, line: &str, step: &str) {
    if let Err(c) = wait_for_substring(log, line, Duration::from_secs(15)) {
        let _ = host.child_mut().kill();
        let _ = host.child_mut().wait_bounded();
        panic!("step {step}: the host never said `{line}` within 15s\n--- host ---\n{c}");
    }
}

/// Poll `<status>/**` with a fresh pico `z_get` until `seen` holds of its output, for up to
/// 15 s, and return that output: a write the cooperative node applies in place leaves no line in
/// its host's log, so it is observed where a client observes it.
fn status_until(
    z_get: &Path,
    status: &str,
    addr: &str,
    step: &str,
    seen: impl Fn(&str) -> bool,
) -> String {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let out = pico_get_output(z_get, &format!("{status}/**"), addr);
        if seen(&out) {
            return out;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "step {step}: the status sub-tree never showed the write within 15s\n--- z_get ---\n{out}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Start `run`'s storage host on `addr` with `extra` before `--storage-host`, and return it
/// with the reader of its log and what it logged up to its readiness line.
fn start_host(
    run: DemoRun,
    extra: &[&std::ffi::OsStr],
    addr: &str,
) -> (ChildGuard, std::fs::File, String) {
    let demo = (run.demo)();
    // The host must be the binary this lane just built: a stale one would refuse every
    // `plugins/...` write as a key it cannot apply, and the refusal would read as the step's
    // failure.
    assert_demo_binary_newer_than_sources(&demo);
    let h_stderr = tempfile::tempfile().expect("tempfile for storage-host stderr");
    let h_writer = h_stderr
        .try_clone()
        .expect("dup storage-host stderr handle");
    let mut h_reader = h_stderr;
    let mut host = ChildGuard::wrap(
        "wz-ap-demo --storage-host",
        run.command(&demo)
            .args(extra)
            .arg("--storage-host")
            .arg(addr)
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::from(h_writer))
            .spawn()
            .expect("spawn wz-ap-demo storage host"),
    );
    let ready = match wait_for_substring(
        &mut h_reader,
        "adminspace config GET at ",
        Duration::from_secs(5),
    ) {
        Ok(c) => c,
        Err(c) => {
            let _ = host.child_mut().kill();
            let _ = host.child_mut().wait_bounded();
            panic!("storage host never became ready within 5s\n--- host ---\n{c}");
        }
    };
    (host, h_reader, ready)
}

/// The admin root (`@/<zid>/peer`) a host's readiness line names.
fn admin_root(ready: &str) -> String {
    ready
        .lines()
        .find_map(|l| {
            l.split_once("adminspace config GET at ")
                .map(|(_, r)| r.trim().to_string())
        })
        .and_then(|k| k.strip_suffix("/config").map(str::to_string))
        .expect("storage host logged its admin config keyexpr")
}

// wz-proves: adminspace-config-hotreload pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features adminspace-config-hotreload,zenoh-config + zenoh-pico z_get/z_put CLIs); Layer E6h runs via --ignored"]
fn wz_storage_host_plugins_section_drives_the_storage_manager_via_pico() {
    the_section_drives_the_storage_manager(TOKIO_RUN);
}

/// The section's writes on the cooperative engine's storage host.
// The demo of this form is built without `adminspace-config-hotreload`, the feature the atom is:
// the writes reach the storage manager through the zenoh crate's configuration.
// wz-proves: none -- built without the atom's feature; the writes are the zenoh crate's configuration path
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features engine-coop,zenoh-config + zenoh-pico z_get/z_put CLIs); Layer E6h runs via --ignored"]
fn wz_storage_host_plugins_section_drives_the_storage_manager_via_pico_coop_engine() {
    the_section_drives_the_storage_manager(COOP_RUN);
}

/// The section's script on `run`'s storage host.
fn the_section_drives_the_storage_manager(run: DemoRun) {
    let coop = run.args.contains(&COOP_ENGINE);
    let z_get = zenoh_pico_cli_binary("z_get");
    let z_put = zenoh_pico_cli_binary("z_put");
    let port_res = PortReservation::pick();
    let addr = format!("127.0.0.1:{}", port_res.port());
    let permit = [std::ffi::OsStr::new("--config-write-permit")];
    let (mut host, mut h_reader, ready) = start_host(run, &permit, &addr);
    let root = admin_root(&ready);
    drop(port_res);

    let sm = format!("{root}/config/plugins/storage_manager");
    let status = format!("{root}/status/plugins/storage_manager");

    // ── (1) the document appears: the plugin starts and hosts the storage ──
    pico_put(
        &z_put,
        &format!("{sm}/storages/demo"),
        r#"{"key_expr":"demo/**","volume":"memory"}"#,
        &addr,
    );
    if coop {
        host_says(
            &mut host,
            &mut h_reader,
            "spawned live storage 'demo' — storage_manager Started",
            "1",
        );
    } else {
        host_says(
            &mut host,
            &mut h_reader,
            "plugins config key plugins/storage_manager/storages/demo written over the wire — \
             storage_manager plugin running",
            "1",
        );
    }
    let out = pico_get_output(&z_get, &format!("{status}/**"), &addr);
    assert_eq!(
        pico_body_at(&out, &format!("{status}/storages/demo")).as_deref(),
        Some(r#"{"key_expr":"demo/**","volume":"memory"}"#),
        "the declared storage is hosted as declared\n--- z_get ---\n{out}"
    );
    assert!(
        pico_body_at(&out, &format!("{status}/volumes/memory")).is_some(),
        "a started plugin has its `memory` volume\n--- z_get ---\n{out}"
    );
    // And it is a STORAGE, not only a status leaf: what a client writes under
    // its key expression is what a later client reads back.
    pico_put(&z_put, "demo/a", "stored-by-pico", &addr);
    let data = pico_get_output(&z_get, "demo/**", &addr);
    assert_eq!(
        pico_body_at(&data, "demo/a").as_deref(),
        Some("stored-by-pico"),
        "the declared storage captures and answers\n--- z_get ---\n{data}"
    );

    // ── (2) one FIELD of the declaration: merged, diffed, re-created ──
    pico_put(
        &z_put,
        &format!("{sm}/storages/demo/key_expr"),
        r#""demo/x/**""#,
        &addr,
    );
    let moved = r#"{"key_expr":"demo/x/**","volume":"memory"}"#;
    let out = if coop {
        status_until(&z_get, &status, &addr, "2", |out| {
            pico_body_at(out, &format!("{status}/storages/demo")).as_deref() == Some(moved)
        })
    } else {
        host_says(
            &mut host,
            &mut h_reader,
            "plugins config key plugins/storage_manager/storages/demo/key_expr written over the \
             wire — storage_manager plugin running",
            "2",
        );
        pico_get_output(&z_get, &format!("{status}/**"), &addr)
    };
    assert_eq!(
        pico_body_at(&out, &format!("{status}/storages/demo")).as_deref(),
        Some(moved),
        "the storage now owns the merged key expression\n--- z_get ---\n{out}"
    );

    // ── (3) a declaration the running plugin cannot apply: refused, nothing moves ──
    pico_put(
        &z_put,
        &format!("{sm}/storages/bad"),
        r#"{"key_expr":"bad/**","volume":"nope"}"#,
        &addr,
    );
    if coop {
        // The node says nothing of a write it refuses; a storage declared after it is applied
        // after it, so once that one is hosted the refusal is behind the listing below.
        pico_put(
            &z_put,
            &format!("{sm}/storages/after"),
            r#"{"key_expr":"after/**","volume":"memory"}"#,
            &addr,
        );
        host_says(
            &mut host,
            &mut h_reader,
            "spawned live storage 'after' — storage_manager Started",
            "3",
        );
    } else {
        host_says(
            &mut host,
            &mut h_reader,
            "plugins config key plugins/storage_manager/storages/bad refused, nothing changed",
            "3",
        );
    }
    let out = pico_get_output(&z_get, &format!("{status}/**"), &addr);
    assert_eq!(
        pico_body_at(&out, &format!("{status}/storages/bad")),
        None,
        "the refused storage never appears\n--- z_get ---\n{out}"
    );
    assert!(
        pico_body_at(&out, &format!("{status}/storages/demo")).is_some(),
        "and the refusal touched nothing that was there\n--- z_get ---\n{out}"
    );

    // ── (4) `storages` emptied: the diff deletes the storage ──
    pico_put(&z_put, &format!("{sm}/storages"), "{}", &addr);
    if coop {
        host_says(
            &mut host,
            &mut h_reader,
            "despawned 'demo' — storage_manager Loaded",
            "4",
        );
    } else {
        host_says(
            &mut host,
            &mut h_reader,
            "plugins config key plugins/storage_manager/storages written over the wire — \
             storage_manager plugin running",
            "4",
        );
    }
    let out = pico_get_output(&z_get, &format!("{root}/plugins/**"), &addr);
    // The tokio host reports `Loaded` while no storage is live; upstream's node, and the
    // cooperative one, report the plugin `Started` for as long as it runs.
    let idle = if coop {
        r#""state":"Started""#
    } else {
        r#""state":"Loaded""#
    };
    assert!(
        out.lines()
            .any(|l| l.contains(r#""id":"storage_manager""#) && l.contains(idle)),
        "no storage is live, so storage_manager reports {idle}\n--- z_get ---\n{out}"
    );
    assert_eq!(
        pico_body_at(
            &pico_get_output(&z_get, &format!("{status}/**"), &addr),
            &format!("{status}/storages/demo")
        ),
        None,
        "the emptied document hosts no storage"
    );

    // ── (5) the whole section emptied: the plugin stops ──
    if !coop {
        pico_put(&z_put, &format!("{root}/config/plugins"), "{}", &addr);
        host_says(
            &mut host,
            &mut h_reader,
            "plugins config key plugins written over the wire — storage_manager plugin not running",
            "5",
        );
    }

    let _ = host.child_mut().kill();
    let _ = host.child_mut().wait_bounded();
    let _ = read_captured(&mut h_reader);
}

/// R2788 — the STARTUP half: an operator's config file names a storage in its
/// `plugins` section, the storage host is started on that file with
/// `--config`, and a pico client finds the storage serving without having
/// written anything to the config at all.
///
/// The file's section reaches the host as `--plugins <section>` (the demo's
/// `--config` expansion). The tokio host applies it at the first accepted session,
/// since a storage is declared on a session, and the pico client's own session is
/// that first one; the cooperative node starts the storage before it is ready.
// wz-proves: adminspace-config-hotreload wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features adminspace-config-hotreload,zenoh-config + zenoh-pico z_get/z_put CLIs); Layer E6h runs via --ignored"]
fn wz_storage_host_plugins_section_from_a_config_file_serves_via_pico() {
    a_config_files_section_serves(TOKIO_RUN);
}

/// The file's section on the cooperative engine's storage host.
// wz-proves: none -- built without the atom's feature; the section is the zenoh crate's plugins path
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features engine-coop,zenoh-config + zenoh-pico z_get/z_put CLIs); Layer E6h runs via --ignored"]
fn wz_storage_host_plugins_section_from_a_config_file_serves_via_pico_coop_engine() {
    a_config_files_section_serves(COOP_RUN);
}

/// The startup script on `run`'s storage host.
fn a_config_files_section_serves(run: DemoRun) {
    use std::io::Write as _;

    let coop = run.args.contains(&COOP_ENGINE);
    let z_get = zenoh_pico_cli_binary("z_get");
    let z_put = zenoh_pico_cli_binary("z_put");
    let port_res = PortReservation::pick();
    let addr = format!("127.0.0.1:{}", port_res.port());

    // An operator's file, as a zenohd would be given it. `.json5` because the
    // demo dispatches on the extension the way zenohd does.
    let mut file = tempfile::Builder::new()
        .suffix(".json5")
        .tempfile()
        .expect("config tempfile");
    file.write_all(
        br#"{ plugins: { storage_manager: { storages: {
                boot: { key_expr: "boot/**", volume: "memory" } } } } }"#,
    )
    .expect("write config");
    file.flush().expect("flush config");

    let config = [std::ffi::OsStr::new("--config"), file.path().as_os_str()];
    let (mut host, mut h_reader, ready) = start_host(run, &config, &addr);
    let root = admin_root(&ready);
    drop(port_res);

    if coop {
        assert!(
            ready.contains("spawned live storage 'boot' — storage_manager Started"),
            "the node was ready before it hosted the file's storage\n--- host ---\n{ready}"
        );
        pico_put(&z_put, "boot/a", "stored-at-boot", &addr);
    } else {
        // The first session is this put's: the section is applied on it, and the
        // storage it starts captures the put that session carries.
        pico_put(&z_put, "boot/a", "stored-at-boot", &addr);
        host_says(
            &mut host,
            &mut h_reader,
            "plugins config key plugins written from --plugins — storage_manager plugin running",
            "startup",
        );
    }
    let status = format!("{root}/status/plugins/storage_manager");
    let out = pico_get_output(&z_get, &format!("{status}/**"), &addr);
    assert_eq!(
        pico_body_at(&out, &format!("{status}/storages/boot")).as_deref(),
        Some(r#"{"key_expr":"boot/**","volume":"memory"}"#),
        "the file's storage is hosted as the file declared it\n--- z_get ---\n{out}"
    );
    let data = pico_get_output(&z_get, "boot/**", &addr);
    // The host's whole log goes into the failure: this read came back empty once on a hosted
    // run and passed on the head before it, and the log is what says whether the put reached
    // the first session before the storage was started on it, or the second session was bound
    // after the query was answered.
    let host_log = read_captured(&mut h_reader);
    assert_eq!(
        pico_body_at(&data, "boot/a").as_deref(),
        Some("stored-at-boot"),
        "and it serves: the put the first session carried is read back\n--- z_get ---\n{data}\n--- host ---\n{host_log}"
    );

    let _ = host.child_mut().kill();
    let _ = host.child_mut().wait_bounded();
    let _ = read_captured(&mut h_reader);
}
