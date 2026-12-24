// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `--check-sessions <file>` reaches the BINARY: the verdict `--sessions` would
//! give on the same document, for the build that answers, and nothing started.
//!
//! # Why a process test
//!
//! The unit witnesses in `sessions.rs` judge a document, and they would all pass
//! if `main` never read the flag. The seam is argv -> exit status, and only
//! running the binary witnesses it. The cases below are the three answers the
//! flag gives (accepted 0, refused 2, unreadable 3), the one property that makes
//! it a check and not a start (a document that would listen exits at once and
//! prints no READY line), and that its refusals are the lines `--sessions` prints
//! for the same document, so a caller reads one vocabulary.
//!
//! The documents name a listener on an address the test holds and a dial that is refused, so a run
//! that wrongly started one of them would end by itself as well, with the lines the cases refuse.

use wz_runtime_tokio_test_support::{refusing_port, RefusingPort};

use crate::program::{run, Dir, Ran, Taken};

/// The documents of one test, and the addresses they name, held.
struct Documents {
    dir: Dir,
    listen: Taken,
    dial: RefusingPort,
}

impl Documents {
    fn new() -> Documents {
        Documents {
            dir: Dir::new(),
            listen: Taken::new(),
            dial: refusing_port(),
        }
    }

    /// The path of a document the rules accept: a listener and a client.
    fn accepted(&self) -> String {
        let (listen, dial) = (self.listen.locator(), self.dial.addr());
        self.dir.write(
            "ok.json5",
            &format!(
                r#"{{
                    zid: "a1b2c3d4",
                    sessions: [
                        {{ name: "inbound", mode: "peer", transport: "unicast", zid: "ee02",
                          listen: {{ endpoints: ["{listen}"] }} }},
                        {{ name: "to_router", mode: "client", transport: "unicast", zid: "ee01",
                          connect: {{ endpoints: ["tcp/{dial}"] }} }},
                    ],
                }}"#
            ),
        )
    }

    /// The path of the document the `--sessions` witness refuses: two sessions inheriting one zid,
    /// a per-session limit an AP cannot apply, and `auto` for an interface.
    fn refused(&self) -> String {
        let (listen, dial) = (self.listen.locator(), self.dial.addr());
        let group = dial.port();
        self.dir.write(
            "refused.json5",
            &format!(
                r#"{{
                    zid: "a1b2c3d4",
                    sessions: [
                        {{ name: "to_router", mode: "client", transport: "unicast",
                          connect: {{ endpoints: ["tcp/{dial}"] }}, limits: {{ tx_queue: 4 }} }},
                        {{ name: "listener", mode: "peer", transport: "unicast",
                          listen: {{ endpoints: ["{listen}"] }} }},
                        {{ name: "group", mode: "peer", transport: "multicast",
                          group: {{ endpoint: "udp/224.0.0.224:{group}#iface=auto" }} }},
                    ],
                }}"#
            ),
        )
    }
}

/// An accepted document exits 0 at once, says how many sessions it holds, and
/// starts none of them.
#[test]
fn an_accepted_document_exits_zero_and_starts_nothing() {
    let documents = Documents::new();
    let path = documents.accepted();
    let Ran { code, stderr, .. } = run(&["--check-sessions", &path]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(
        stderr.contains(&format!("--check-sessions {path}: accepted, 2 session(s)")),
        "{stderr}"
    );
    assert!(
        !stderr.contains("wz-ap-demo session ") && !stderr.contains("READY"),
        "an accepted document started a session\n{stderr}"
    );
}

/// A refused document exits 2 with every refusal by its key path, and they are
/// the sentences `--sessions` prints for the same document.
#[test]
fn a_refused_document_exits_two_with_the_sessions_sentences() {
    let documents = Documents::new();
    let path = documents.refused();
    let Ran { code, stderr, .. } = run(&["--check-sessions", &path]);
    assert_eq!(code, Some(2), "{stderr}");
    for key in [
        "sessions[0].limits: ",
        "sessions[1].zid: sessions[1] (`listener`) and sessions[0] (`to_router`)",
        "sessions[2].group.endpoint: `auto` is not a word",
    ] {
        assert!(
            stderr.contains(&format!("--check-sessions {path}: {key}")),
            "missing {key:?}\n{stderr}"
        );
    }
    // The control: `--sessions` refuses the same document with the same
    // sentences after its own flag name, so the two read as one vocabulary. A
    // refused document starts nothing there either, so this run exits at once.
    let started = run(&["--sessions", &path]);
    assert_eq!(started.code, Some(2), "{}", started.stderr);
    assert!(
        !started.stderr.contains("wz-ap-demo session "),
        "a refused document started a session\n{}",
        started.stderr
    );
    let sentences = |text: &str, flag: &str| -> Vec<String> {
        let marker = format!("{flag} {path}: ");
        text.lines()
            .filter_map(|l| l.split_once(&marker).map(|(_, rest)| rest.to_string()))
            .collect()
    };
    let checked = sentences(&stderr, "--check-sessions");
    assert_eq!(checked.len(), 3, "{stderr}");
    assert_eq!(checked, sentences(&started.stderr, "--sessions"));
}

/// `--device-requires` judges the document as `--check-sessions` does and, for an
/// accepted one, prints its requirement as one JSON line on stdout and starts
/// nothing: its listener and its dial are both required, with the
/// document the run reads.
#[test]
fn device_requires_answers_an_accepted_document_and_refuses_as_the_check() {
    let documents = Documents::new();
    let Ran {
        code,
        stdout,
        stderr,
    } = run(&["--device-requires", &documents.accepted()]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        stdout,
        "{\"requires\": [\"entropy\", \"filesystem\", \"sockets-tcp\", \"threads\"], \
         \"may_require\": [\"interface-list\", \"wall-clock\"], \"unknown\": []}\n"
    );
    assert!(
        !stderr.contains("wz-ap-demo session ") && !stderr.contains("READY"),
        "the answer started a session\n{stderr}"
    );
    let refused = documents.refused();
    let out = run(&["--device-requires", &refused]);
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.is_empty());
    assert!(out.stderr.contains(&format!(
        "--device-requires {refused}: sessions[0].limits: "
    )));
}

/// A file that cannot be read is a third answer, not a refusal of the document.
#[test]
fn an_unreadable_file_exits_three() {
    let missing = Dir::new().path("absent.json5");
    let Ran { code, stderr, .. } = run(&["--check-sessions", &missing]);
    assert_eq!(code, Some(3), "{stderr}");
    assert!(
        stderr.contains(&format!("--check-sessions: cannot read {missing}")),
        "{stderr}"
    );
}

/// The flag takes a file and nothing beside it but the engine's flag, which the refusal names, and
/// a command line carrying both document flags is refused rather than reading one of them.
#[test]
fn the_flag_stands_alone() {
    let documents = Documents::new();
    let path = documents.accepted();
    let Ran { code, stderr, .. } = run(&["--check-sessions", &path, "--key", "demo/**"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("takes no other argument but --coop-engine (also given: --key demo/**)"),
        "{stderr}"
    );
    let Ran { code, stderr, .. } = run(&["--check-sessions"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("--check-sessions needs a file"), "{stderr}");
    let Ran { code, stderr, .. } = run(&["--sessions", &path, "--check-sessions", &path]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("(also given: --check-sessions "),
        "{stderr}"
    );
}
