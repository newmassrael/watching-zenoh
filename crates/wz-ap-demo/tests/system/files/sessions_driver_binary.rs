// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `driver` key of a `--sessions` session reaches the process: `--driver-vocabulary` prints the
//! roles a document may name, and a driver is judged by them, by key path, before anything starts.
//!
//! What a role does on its session is asked of its code, two sessions meeting in memory, in
//! `sessions_driver/meeting_tests.rs`. The documents dial an address that refuses, so a run that
//! wrongly started one would end by itself as well.

use wz_runtime_tokio_test_support::{refusing_port, RefusingPort};

use crate::program::{run, Dir, Ran};

/// The document of one client session whose driver holds `roles`.
fn driven(dir: &Dir, dead: &RefusingPort, name: &str, roles: &str) -> String {
    dir.write(
        name,
        &format!(
            r#"{{ sessions: [ {{ name: "out", mode: "client", transport: "unicast",
                               connect: {{ endpoints: ["tcp/{}"] }},
                               driver: [ {roles} ] }} ] }}"#,
            dead.addr()
        ),
    )
}

/// The check of a document of `roles` exits 2, names each of `refusals` by the document's path, and
/// starts nothing.
fn is_refused(roles: &str, refusals: &[&str]) {
    let (dir, dead) = (Dir::new(), refusing_port());
    let doc = driven(&dir, &dead, "refused.json5", roles);
    let Ran { code, stderr, .. } = run(&["--check-sessions", &doc]);
    assert_eq!(code, Some(2), "{stderr}");
    for refusal in refusals {
        assert!(
            stderr.contains(&format!("--check-sessions {doc}: {refusal}")),
            "missing {refusal:?}\n{stderr}"
        );
    }
    assert!(!stderr.contains("wz-ap-demo session "), "{stderr}");
}

/// The check of a document of `roles` exits 0 and runs none of them.
fn is_accepted(roles: &str) {
    let (dir, dead) = (Dir::new(), refusing_port());
    let doc = driven(&dir, &dead, "accepted.json5", roles);
    let Ran { code, stderr, .. } = run(&["--check-sessions", &doc]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(!stderr.contains("DRIVER"), "{stderr}");
}

/// `--driver-vocabulary` prints the table the rules read, so a harness that writes a driver asks
/// this build what it may write.
#[test]
fn the_driver_vocabulary_is_the_role_table() {
    let Ran { code, stdout, .. } = run(&["--driver-vocabulary"]);
    assert_eq!(code, Some(0));
    for needle in [
        "\"schema\":1",
        "\"role\":\"publish\"",
        "\"name\":\"rate_per_s\",\"kind\":\"decimal\"",
        "\"name\":\"fill\",\"kind\":{\"word\":[\"zero\",\"counter\",\"seeded\"]}",
        "\"role\":\"replay\"",
        "\"name\":\"max_gap_ms\",\"kind\":\"integer-or-null\",\"required\":false,\"default\":10000",
        "\"every_role\":[{\"name\":\"after_ms\"",
    ] {
        assert!(stdout.contains(needle), "{needle} is not in\n{stdout}");
    }
}

/// A word that is no role, a stream without its pace and a key of another role are each refused by
/// their key path.
#[test]
fn a_refused_driver_starts_nothing_and_names_its_key() {
    is_refused(
        r#"{ role: "teleport", key: "demo/t" },
           { role: "publish", key: "demo/p", payload: "x" },
           { role: "delete", key: "demo/u", payload: "x" }"#,
        &[
            "sessions[0].driver[0].role: required: publish, put, delete, subscribe, get, answer, \
             query, scout, advanced_publish, advanced_subscribe, liveliness_token, \
             liveliness_subscribe, liveliness_get, pull, group_member, group_view, forward or \
             replay",
            "sessions[0].driver[1].period_ms: give exactly one of period_ms and rate_per_s",
            "sessions[0].driver[2].payload: not a key of the `delete` role",
        ],
    );
}

/// A well-formed driver is accepted, and the verdict runs none of it.
#[test]
fn a_well_formed_driver_is_accepted_by_the_check() {
    is_accepted(r#"{ role: "put", key: "demo/p", payload: "x" }"#);
}

/// The keys that bind an advanced subscriber's recovery are refused by path where they do not go
/// together, and accepted when whole.
#[cfg(feature = "advanced")]
#[test]
fn the_recovery_keys_are_refused_by_path_and_accepted_when_whole() {
    is_refused(
        r#"{ role: "advanced_subscribe", key: "demo/a", recovery: "periodic" },
           { role: "advanced_subscribe", key: "demo/a", recovery: "samples", periodic_ms: 100 },
           { role: "advanced_subscribe", key: "demo/a", periodic_ms: 100 },
           { role: "advanced_subscribe", key: "demo/a", recovery: "periodic",
             periodic_ms: 3600001 },
           { role: "advanced_publish", key: "demo/a", payload: "x", period_ms: 10, history: 3 }"#,
        &[
            "sessions[0].driver[0].periodic_ms: required when recovery is periodic: the period \
             of the re-ask, in milliseconds",
            "sessions[0].driver[1].periodic_ms: only meaningful when recovery is periodic",
            "sessions[0].driver[2].periodic_ms: only meaningful when recovery is periodic",
            "sessions[0].driver[3].periodic_ms: 3600001 ms exceeds the 3600000 ms ceiling; a \
             period no run will reach reports the trigger as armed while it never fires",
            "sessions[0].driver[4].history: not a key of the `advanced_publish` role",
        ],
    );
    is_accepted(
        r#"{ role: "advanced_subscribe", key: "demo/a", history: 2, history_age_ms: 500,
             recovery: "periodic", periodic_ms: 250 },
           { role: "advanced_publish", key: "demo/a", payload: "x", period_ms: 10, cache: 4,
             heartbeat_ms: 100 }"#,
    );
}

/// A wait with nothing to wait for is refused at the wait's own key.
#[cfg(feature = "group")]
#[test]
fn a_timeout_without_a_size_is_refused_naming_its_key() {
    is_refused(
        r#"{ role: "group_view", group: "drv/g", timeout_ms: 500 }"#,
        &["sessions[0].driver[0].timeout_ms: is the wait for `size`"],
    );
}

/// `--coop-engine` judges a document for the cooperative engine: a `pull` and a `tcp` listener on
/// port 0 are not refused, a link that engine does not carry in this build is, and the same
/// document without the word is accepted. The zenoh crate carries `udp` on the cooperative engine
/// where the build joins groups (`transport-multicast`), which accepts the document, and nowhere
/// else; the tokio engine's `transport-link-udp` is on in both.
#[cfg(feature = "engine-coop")]
#[test]
fn the_cooperative_judgement_refuses_by_key_path() {
    let dir = Dir::new();
    let doc = dir.write(
        "doc.json5",
        r#"{ sessions: [
            { name: "inbound", mode: "peer", transport: "unicast",
              listen: { endpoints: ["tcp/127.0.0.1:0"] },
              driver: [ { role: "pull", key: "d/p", period_ms: 10 } ] },
            { name: "datagrams", mode: "peer", transport: "unicast",
              listen: { endpoints: ["udp/127.0.0.1:0"] } } ] }"#,
    );
    let coop = run(&["--check-sessions", &doc, "--coop-engine"]);
    let carried = cfg!(feature = "transport-multicast");
    let code = if carried { 0 } else { 2 };
    assert_eq!(coop.code, Some(code), "{}", coop.stderr);
    assert_eq!(
        coop.stderr
            .contains("sessions[1].listen.endpoints[0]: `udp` is not a link this build carries"),
        !carried,
        "{}",
        coop.stderr
    );
    assert!(!coop.stderr.contains("sessions[0]"), "{}", coop.stderr);
    let tokio = run(&["--check-sessions", &doc]);
    assert_eq!(tokio.code, Some(0), "{}", tokio.stderr);
}
