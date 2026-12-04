// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A running wz router serves its capacity report (`docs/router-data-plane-scaling.md`
//! section 7.4) at `zext/@/<zid>/capacity`, outside upstream's admin space, behind the same
//! admin read permit.
//!
//! ## The properties
//!
//! - **It is served, and it is the node's own state.** A wz session GETs the key and the one
//!   reply is the JSON the report writes: the share the router was told, the limit the model
//!   derives from it and what set it, the sessions the router holds.
//! - **It does not move upstream's answers.** A GET for the router's admin root is answered
//!   from keys under `@/` and none of them is the report's, and a wildcard GET that stands for
//!   the whole admin space does not reach the report: the extension root is outside it.
//! - **It is gated like every admin leg.** With the read permit denied the same GET gets the
//!   terminating Final alone.
//!
//! Both ends are wz, so this file links no foreign implementation and carries no cross-impl
//! marker. The router is built with `adminspace-read`, which is what makes the permit the
//! flag's value and not a constant `true`; without it the denial below would fail and not pass
//! vacuously.

use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, read_captured, spawn_on_ephemeral_port,
    wait_for_substring, wz_ap_demo_binary, wz_e2e_admin_probe_binary, ChildGuard,
};
use wz_session_core::wz_root::{DOCUMENT_SPACE, WZ_EXTENSION_ROOT};

/// How long the probe's whole script may take; it bounds each step itself.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);

/// A router with `args`, and the key its capacity report is hosted at, scraped from the line the
/// router logs at registration (which is independent of the read permit).
fn spawn_router(label: &str, args: &[&str]) -> (ChildGuard, std::fs::File, u16, String, String) {
    let stderr = tempfile::tempfile().expect("tempfile for the router's stderr");
    let (router, mut log, port) = spawn_on_ephemeral_port(
        &wz_ap_demo_binary(),
        args,
        "router-hat: listening on 127.0.0.1:",
        label,
        stderr,
    );
    let captured = wait_for_substring(
        &mut log,
        "capacity report hosted at ",
        Duration::from_secs(10),
    )
    .unwrap_or_else(|c| panic!("{label} never hosted its capacity report within 10s\n{c}"));
    let key = captured
        .lines()
        .find_map(|l| l.split_once("capacity report hosted at "))
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .map(str::to_string)
        .unwrap_or_else(|| panic!("{label} log had no scrapeable capacity key"));
    let zid = key
        .strip_prefix(DOCUMENT_SPACE)
        .and_then(|r| r.strip_prefix('/'))
        .and_then(|r| r.strip_suffix("/capacity"))
        .map(str::to_string)
        .unwrap_or_else(|| panic!("`{key}` is not {DOCUMENT_SPACE}/<zid>/capacity"));
    (router, log, port, key, zid)
}

/// Run the probe against `port` with `gets` in order on one session; its transcript.
fn probe(router: &mut ChildGuard, log: &mut std::fs::File, port: u16, gets: &[&str]) -> String {
    let p_stderr = tempfile::tempfile().expect("tempfile for the probe's stderr");
    let p_writer = p_stderr.try_clone().expect("dup the probe's stderr handle");
    let mut p_reader = p_stderr;
    let addr = format!("127.0.0.1:{port}");
    let mut args = vec!["--connect".to_string(), addr];
    for g in gets {
        args.push("--get".into());
        args.push((*g).to_string());
    }
    let mut child = ChildGuard::wrap(
        "wz-e2e-admin-probe",
        Command::new(wz_e2e_admin_probe_binary())
            .args(&args)
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::from(p_writer))
            .spawn()
            .expect("spawn wz-e2e-admin-probe"),
    );
    let done = format!("SCRIPT COMPLETE steps={}", gets.len());
    let out = match wait_for_substring(&mut p_reader, &done, SCRIPT_TIMEOUT) {
        Ok(c) => c,
        Err(c) => {
            let host = read_captured(log);
            let _ = child.child_mut().kill();
            let _ = router.child_mut().kill();
            panic!("the probe never finished\n--- probe ---\n{c}\n--- router ---\n{host}");
        }
    };
    let _ = child.child_mut().kill();
    let _ = child.child_mut().wait();
    out
}

fn stop(mut router: ChildGuard) {
    let _ = router.child_mut().kill();
    let _ = router.child_mut().wait();
}

/// The keys the probe saw replies under for step `n`.
fn reply_keys(out: &str, n: usize) -> Vec<String> {
    let marker = format!("STEP {n} GET reply #");
    out.lines()
        .filter(|l| l.contains(&marker))
        .filter_map(|l| l.split_once("keyexpr='"))
        .filter_map(|(_, rest)| rest.split('\'').next())
        .map(str::to_string)
        .collect()
}

#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features router-hat-router,adminspace-router-linkstate,adminspace-read + wz-e2e-admin-probe); Layer E7g runs via --ignored"]
fn wz_router_hat_serves_its_capacity_report_beside_upstreams_admin_space() {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);
    let (mut router, mut log, port, key, zid) = spawn_router(
        "router-hat told 1.32% of a core",
        &[
            "--router-hat",
            "127.0.0.1:0",
            "--max-sessions",
            "5000",
            "--cpu-share",
            "1.32",
        ],
    );
    let admin_root = format!("@/{zid}/router/**");
    let document_space = format!("{DOCUMENT_SPACE}/**");
    let whole_root = format!("{WZ_EXTENSION_ROOT}/**");
    let out = probe(
        &mut router,
        &mut log,
        port,
        &[&key, &document_space, &admin_root, "@/**", &whole_root],
    );
    stop(router);

    // 1 and 2: the report is served, to its own key and to a wildcard over the root's `@` space.
    // The wildcard also reaches the node's other report under the same root (the resource
    // snapshot, which the lane's demo build carries), so step 2 holds the report among the node's
    // own keys rather than alone, as the snapshot's own test holds it.
    assert_eq!(
        reply_keys(&out, 1),
        vec![key.clone()],
        "step 1: one reply, under the report's key\n--- probe ---\n{out}"
    );
    let own_root = format!("{DOCUMENT_SPACE}/{zid}/");
    let wildcard = reply_keys(&out, 2);
    assert!(
        wildcard.contains(&key) && wildcard.iter().all(|k| k.starts_with(&own_root)),
        "step 2: the report is among the replies, all under the node's own root: {wildcard:?}\n\
         --- probe ---\n{out}"
    );
    let body = out
        .lines()
        .find_map(|l| l.split_once("STEP 1 BODY #1 ").map(|(_, rest)| rest))
        .unwrap_or_else(|| panic!("no body in step 1\n--- probe ---\n{out}"));
    for fact in [
        "\"schema_version\":1,",
        "\"share_ppm\":13200,",
        "\"configured_max_sessions\":5000,",
        "\"limiter\":\"liveness\",",
        "\"sessions_held\":1,",
        "\"lease_ms\":10000,",
        "\"lease_at_risk\":false,",
        // A router holds back nothing for a face that reads, and says so in numbers and not in
        // nulls: it is a router, which is what a null would say it is not. The pool is its
        // default budget.
        "\"shed_over_capacity\":0,",
        "\"egress_held\":0,",
        "\"egress_held_bytes\":0,",
        "\"egress_pool_bytes\":67108864,",
        "\"egress_released\":0,",
        "\"egress_abandoned\":0,",
        "\"egress_destinations_closed\":0,",
        "\"egress_gated_faces\":0}",
    ] {
        assert!(body.contains(fact), "the report lacks {fact}\n{body}");
    }

    // The limit is the recorded model's (1100 sessions at 1.32% of a core and a 10 s lease), tightened
    // by the emission cost the router measured on its own host: it can fall while the router runs and
    // never rises above the recorded one (`ControlModel::calibrated`). So it is not one number across
    // hosts: 1100 on a host whose floor is under the recorded cost's room, 902 on a hosted runner whose
    // floor is 5.5 us. What the report must hold is the relation, read off its own floor: the floor
    // only falls as the router runs, so the limit is at least what the floor the report names gives,
    // and at most the recorded one.
    {
        use wz_session_core::capacity::{liveness_bound, RECORDED_HOST_MODEL};
        let number_after = |key: &str| -> Option<u64> {
            let at = body.find(key)? + key.len();
            let digits: String = body[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        };
        let limit = number_after("\"limit\":").expect("the report states a limit");
        let floor = number_after("\"emission_floor_ns\":");
        let at_most = liveness_bound(13_200, 10_000, RECORDED_HOST_MODEL);
        let at_least = liveness_bound(13_200, 10_000, RECORDED_HOST_MODEL.calibrated(floor));
        assert_eq!(
            at_most, 1100,
            "the recorded model's limit for this contract"
        );
        assert!(
            (at_least..=at_most).contains(&limit),
            "the limit {limit} is not between {at_least} (the floor {floor:?} the report names) and \
             {at_most} (the recorded model)\n{body}"
        );
    }

    // 3 and 4: upstream's admin space is answered from keys under `@/` and never from the report's;
    // the whole-space wildcard does not reach the extension root.
    for n in [3, 4] {
        let keys = reply_keys(&out, n);
        assert!(
            !keys.is_empty(),
            "step {n}: the admin space answers\n--- probe ---\n{out}"
        );
        assert!(
            keys.iter().all(|k| k.starts_with("@/")),
            "step {n}: every upstream admin reply is keyed under `@/`: {keys:?}"
        );
        assert!(
            !keys.contains(&key),
            "step {n}: the capacity report is not part of upstream's admin space"
        );
    }

    // 5: the root's `**` does not stand for the verbatim `@` chunk, as `**` does not stand for
    // upstream's.
    assert!(
        reply_keys(&out, 5).is_empty(),
        "a wildcard does not reach into the verbatim `@` space\n--- probe ---\n{out}"
    );
}

#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features router-hat-router,adminspace-router-linkstate,adminspace-read + wz-e2e-admin-probe); Layer E7g runs via --ignored"]
fn wz_router_hat_answers_no_capacity_report_when_admin_read_is_denied() {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);
    let (mut router, mut log, port, key, _zid) = spawn_router(
        "router-hat with the admin read permit denied",
        &["--router-hat", "127.0.0.1:0", "--no-admin-read"],
    );
    // The permit is the flag's value only with `adminspace-read` built in; say so before
    // trusting an absence.
    if let Err(c) = wait_for_substring(
        &mut log,
        "router-hat: adminspace read permit = false",
        Duration::from_secs(5),
    ) {
        stop(router);
        panic!("the read permit must be denied under --no-admin-read + adminspace-read\n{c}");
    }
    let out = probe(&mut router, &mut log, port, &[&key]);
    stop(router);
    assert!(
        out.contains(&format!("STEP 1 GET '{key}' FINAL replies=0")),
        "a denied read answers with the terminating Final alone\n--- probe ---\n{out}"
    );
}
