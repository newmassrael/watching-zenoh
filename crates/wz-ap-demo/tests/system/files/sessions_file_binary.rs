// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `--sessions <file>` reaches the process: the flag stands alone, a document that cannot be read is
//! refused by its path, every session of one that is read runs in ONE process, and a signal closes
//! each of them.
//!
//! A document the rules refuse, by the sentences `--check-sessions` gives, is
//! `check_sessions_binary.rs`'s; what the sessions of a document do together is asked of the run's
//! code in `sessions_run.rs` and `sessions_driver/meeting_tests.rs`.

use wz_runtime_tokio_test_support::refusing_port;

use crate::program::{run, Dir, Ran};

/// `--sessions` takes nothing beside it but the engine's flag, which the refusal names, so no
/// existing flag changes meaning under it.
#[test]
fn the_flag_stands_alone() {
    let dir = Dir::new();
    let dead = refusing_port();
    let doc = dir.write(
        "one.json5",
        &format!(
            r#"{{ sessions: [ {{ name: "a", mode: "client", transport: "unicast",
                               connect: {{ endpoints: ["tcp/{}"] }} }} ] }}"#,
            dead.addr()
        ),
    );
    let Ran { code, stderr, .. } = run(&["--sessions", &doc, "--key", "demo/**"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("takes no other argument but --coop-engine (also given: --key demo/**)"),
        "{stderr}"
    );
}

/// A document that cannot be read is a refused command line, by its path.
#[test]
fn an_unreadable_file_is_refused_by_its_path() {
    let missing = Dir::new().path("absent.json5");
    let Ran { code, stderr, .. } = run(&["--sessions", &missing]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains(&format!("--sessions: cannot read {missing}")),
        "{stderr}"
    );
}

/// A session that never opens is one that failed: it says so under its own name, the run says every
/// session ended, and the process exits 1.
#[test]
fn a_run_with_a_session_that_never_opened_says_so_and_exits_one() {
    let dir = Dir::new();
    let dead = refusing_port();
    let doc = dir.write(
        "nowhere.json5",
        &format!(
            r#"{{ sessions: [ {{ name: "nowhere", mode: "client", transport: "unicast",
                               connect: {{ endpoints: ["tcp/{}"] }} }} ] }}"#,
            dead.addr()
        ),
    );
    let Ran { code, stderr, .. } = run(&["--sessions", &doc]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("wz-ap-demo session nowhere: failed: no endpoint opened"),
        "{stderr}"
    );
}

/// How many lines of `text` are `line`.
fn times(text: &str, line: &str) -> usize {
    text.lines().filter(|said| *said == line).count()
}

/// Two sessions of one document are open at once, and a request to stop (a signal, and on Windows
/// the process's named event) closes each, once, before it exits with success.
#[test]
fn a_signal_closes_every_session_of_the_process() {
    use crate::met::Met;
    use crate::program::{Demo, Taken};
    use wz::runtime_tokio::session_glue::WhatAmI;

    let (dir, first, second) = (Dir::new(), Taken::new(), Taken::new());
    let doc = dir.write(
        "two.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "first", mode: "client", transport: "unicast", zid: "bb01",
                   connect: {{ endpoints: ["{}"] }} }},
                {{ name: "second", mode: "client", transport: "unicast", zid: "bb02",
                   connect: {{ endpoints: ["{}"] }} }} ] }}"#,
            first.locator(),
            second.locator()
        ),
    );
    let mut run = Demo::new(&["--sessions", &doc]).start();
    let links = [
        run.owes("the first session's dial", || first.dialled()),
        run.owes("the second session's dial", || second.dialled()),
    ];
    let open = links.map(|link| {
        Met::taken_in(link, WhatAmI::Peer).unwrap_or_else(|why| panic!("it opens: {why:?}"))
    });
    run.tell_to_stop();
    let Ran { code, stderr, .. } = run.ended();
    // The test's halves are its own to end: the run closed its own before it exited.
    open.into_iter().for_each(Met::part);
    assert_eq!(code, Some(0), "{stderr}");
    for line in [
        "wz-ap-demo session first: closed",
        "wz-ap-demo session second: closed",
        "wz-ap-demo sessions: all 2 session(s) ended",
    ] {
        assert_eq!(times(&stderr, line), 1, "{line:?}\n{stderr}");
    }
}

/// A session that listens holds as many sessions as its document says, takes another in once one of
/// them has gone, and closes the ones it holds, and itself, at a signal.
#[cfg(all(unix, feature = "unixsock"))]
#[test]
fn a_listening_session_takes_another_in_once_one_has_gone() {
    use crate::met::Met;
    use crate::program::Demo;

    let dir = Dir::new();
    let socket = dir.path("inbound");
    let doc = dir.write(
        "inbound.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "inbound", mode: "peer", transport: "unicast", zid: "bb03",
                   listen: {{ endpoints: ["unixsock-stream/{socket}"] }},
                   accept: {{ max_sessions: 2 }} }} ] }}"#
        ),
    );
    let mut run = Demo::new(&["--sessions", &doc]).start();
    let mut dial = |zid| {
        let link = run.owes("a listener on the socket", || {
            std::os::unix::net::UnixStream::connect(&socket).ok()
        });
        Met::opened_over(link, zid)
    };
    let (gone, stays) = (dial(0xc1), dial(0xc2));
    drop(gone);
    let late = dial(0xc3);
    run.tell_to_stop();
    let Ran { code, stderr, .. } = run.ended();
    drop((stays, late));
    assert_eq!(code, Some(0), "{stderr}");
    for line in [
        "wz-ap-demo session inbound: accepted c1",
        "wz-ap-demo session inbound: accepted c2 closed",
        "wz-ap-demo session inbound: accepted c3 closed",
        "wz-ap-demo session inbound: closed",
        "wz-ap-demo sessions: all 1 session(s) ended",
    ] {
        assert_eq!(times(&stderr, line), 1, "{line:?}\n{stderr}");
    }
    assert!(
        !stderr.contains("accepted c1 closed"),
        "it had ended\n{stderr}"
    );
}
