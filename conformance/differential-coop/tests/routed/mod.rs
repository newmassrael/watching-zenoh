// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two nodes through a router on the cooperative engine, the scenario `zenoh_routed` runs with
//! clients and `zenoh_routed_peers` with peers: a router of upstream's crate (`up_zenoh`) or of
//! wz's on the cooperative engine (`wz_zenoh`), and two nodes of either crate that dial it, in one
//! process on the loopback. For each
//! router and each pair, what the two nodes hand each other through it is compared with what they
//! hand each other through an upstream router between two upstream nodes:
//!
//! * the router is the one router each node counts, and a peer counts the other peer;
//! * a put reaches the other's subscriber, each way;
//! * the value of a get reaches the other's queryable and its reply reaches the get, each way;
//! * a liveliness token one node holds is told to the other's liveliness subscriber and to the
//!   router's, found by the other's liveliness get, and told gone once it is undeclared.
//!
//! Each step waits for what the one before it did to arrive, and each get for its final, so no
//! line is of how fast the host is. A liveliness get of an upstream node is read past its final
//! ([`answered`]), which may overtake the reply.
//!
//! The nodes find nobody by multicast scouting. Two clients reach each other only through the
//! router; two peers, as zenoh's default has it, learn where the other listens from the router's
//! gossip and dial each other, since a router between peers of the default `routing/peer/mode`
//! forwards nothing from one to the other.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use wz_family_differential_coop::{
    config, found, free_endpoint, get_lines, next_told, node, open, put_line, Crate, Node, CRATES,
    WAIT,
};

node!(up, up_zenoh);
node!(wz, wz_zenoh);

/// The routers the matrix opens: upstream's and wz's on the cooperative engine. The wz router's
/// four combinations are the completion row of the step T8 of the tokio engine's exit: "the
/// routed differential's four combinations with a wz router, of clients and of peers, give the
/// lines two upstream nodes give through an upstream router" (`docs/design/tokio-engine-exit.md`,
/// section 3.9, row 1).
const ROUTERS: [Crate; 2] = [Crate::Up, Crate::Wz];

/// What `node` counts, read until it is `counted` or [`WAIT`] is over: two peers that dial each
/// other at once hold two links until one of them closes.
fn counts(node: &dyn Node, counted: &str) -> String {
    let read = || format!("{} routers and {} peers", node.routers(), node.peers());
    let deadline = Instant::now() + WAIT;
    let mut seen = read();
    while seen != counted && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        seen = read();
    }
    seen
}

/// What a liveliness get `asked` made finds, `finds` being what it was handed up to its final and
/// `told` the watcher of the same node, which was told of the token already.
///
/// An upstream node that knows the token answers its own get and asks the router as well. It
/// gathers its answer under a lock and hands it over once the lock is released
/// (`zenoh/src/net/routing/dispatcher/face.rs` @
/// `self.interest(msg, &mut |p, m| declares.push((p.clone(), m)));`), so the final the router's
/// reply brings on another thread may come first. The session then takes the answer for a token
/// it is told of (`zenoh/src/api/session.rs` @
/// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id) {`), and its watcher is told of it
/// once more: that is where the answer is read. A node of wz's hands it to the get.
fn answered(asked: Crate, finds: String, told: &Receiver<String>) -> String {
    if asked == Crate::Wz || finds != "nothing" {
        return finds;
    }
    match next_told(told, WAIT).strip_prefix("put ") {
        Some(key) => key.to_owned(),
        None => finds,
    }
}

/// A router of `router` and two nodes of `mode`, of `first` and `second`, that dial it: what
/// each node counts, `counted` once its links are up, and what the two hand each other through
/// the router.
fn routed(
    router: Crate,
    first: Crate,
    second: Crate,
    mode: &str,
    counted: &str,
    tag: &str,
) -> Vec<String> {
    let endpoint = free_endpoint(23_000);
    let mut routing = match open(
        router,
        up::open,
        wz::open,
        &config("router", &[&endpoint], &[]),
    ) {
        Ok(routing) => routing,
        Err(_) => return vec!["the router did not open".to_owned()],
    };
    // A peer listens on an endpoint of its own, where the other dials it once gossip tells it.
    let dial = |of: Crate| {
        let own = (mode == "peer").then(|| free_endpoint(23_000));
        let listen: Vec<&str> = own.iter().map(String::as_str).collect();
        open(of, up::open, wz::open, &config(mode, &listen, &[&endpoint]))
    };
    let (mut one, mut other) = match (dial(first), dial(second)) {
        (Ok(one), Ok(other)) => (one, other),
        _ => {
            routing.close();
            return vec![format!("a {mode} that dials the router did not open")];
        }
    };
    let key = |what: &str| format!("diff/coop/routed/{tag}/{what}");
    let mut out = Vec::new();
    for (name, node) in [("first", &one), ("second", &other)] {
        out.push(format!("the {name} counts {}", counts(&**node, counted)));
    }
    out.push(format!(
        "the first's put, to the second: {}",
        put_line(&*one, &mut *other, &key("there"))
    ));
    out.push(format!(
        "the second's put, to the first: {}",
        put_line(&*other, &mut *one, &key("back"))
    ));
    let [value, reply] = get_lines(&*one, &mut *other, &key("asked-there"));
    out.push(format!("the first's get, its value to the second: {value}"));
    out.push(format!("the first's get, the second's reply: {reply}"));
    let [value, reply] = get_lines(&*other, &mut *one, &key("asked-back"));
    out.push(format!("the second's get, its value to the first: {value}"));
    out.push(format!("the second's get, the first's reply: {reply}"));

    let token = key("token");
    let said = |line: String| line.replace(&token, "the token");
    let told = other.watch_liveliness(&token);
    one.declare_token(&token);
    out.push(said(format!(
        "the first's token declared, the second told: {}",
        next_told(&told, WAIT)
    )));
    // Asked after the second was told, so nothing the router's own session asks tells it.
    let at_router = routing.watch_liveliness(&token);
    out.push(said(format!(
        "the first's token declared, the router told: {}",
        next_told(&at_router, WAIT)
    )));
    out.push(said(format!(
        "the first's token declared, the second's get finds: {}",
        answered(second, found(other.liveliness_get(&token)), &told)
    )));
    one.undeclare_token();
    out.push(said(format!(
        "the first's token undeclared, the second told: {}",
        next_told(&told, WAIT)
    )));
    out.push(said(format!(
        "the first's token undeclared, the router told: {}",
        next_told(&at_router, WAIT)
    )));
    out.push(said(format!(
        "the first's token undeclared, the second's get finds: {}",
        found(other.liveliness_get(&token))
    )));
    one.close();
    other.close();
    routing.close();
    out
}

/// What two upstream nodes hand each other through an upstream router, after the two lines of
/// what each counts: the reference every router and pair is held to.
const ROUTED: [&str; 12] = [
    "the first's put, to the second: handed over",
    "the second's put, to the first: handed over",
    "the first's get, its value to the second: handed over",
    "the first's get, the second's reply: handed over",
    "the second's get, its value to the first: handed over",
    "the second's get, the first's reply: handed over",
    "the first's token declared, the second told: put the token",
    "the first's token declared, the router told: put the token",
    "the first's token declared, the second's get finds: the token",
    "the first's token undeclared, the second told: delete the token",
    "the first's token undeclared, the router told: delete the token",
    "the first's token undeclared, the second's get finds: nothing",
];

/// Each line of `seen` that is not the one `reference` holds in its place, with that one.
fn differing(seen: &[String], reference: &[String]) -> Vec<String> {
    seen.iter()
        .enumerate()
        .filter(|(at, line)| reference.get(*at) != Some(line))
        .map(|(at, line)| {
            let there = reference.get(at).map_or("no such line", String::as_str);
            format!("{line:?} where upstream's says {there:?}")
        })
        .collect()
}

/// The CONTROL is a transcript that differs nowhere. Turned red by a line that agrees named as one
/// that differs, or one that differs left out (`differing`'s filter).
#[test]
fn only_the_lines_that_differ_are_named_each_with_upstreams() {
    let lines = |of: &[&str]| -> Vec<String> { of.iter().map(|line| (*line).to_owned()).collect() };
    let reference = lines(&["a put: handed over", "a get finds: nothing"]);
    assert_eq!(differing(&reference, &reference), lines(&[]), "CONTROL");
    let seen = lines(&["a put: handed over", "a get finds: the token", "more"]);
    assert_eq!(
        differing(&seen, &reference),
        lines(&[
            r#""a get finds: the token" where upstream's says "a get finds: nothing""#,
            r#""more" where upstream's says "no such line""#,
        ])
    );
}

/// The CONTROLs are a get that found the token, and one whose watcher is told nothing more. Turned
/// red by an answer after the final read for a node of wz's, or not read for an upstream node.
#[test]
fn an_answer_after_the_final_is_read_for_an_upstream_node_alone() {
    let seen = |asked: Crate, finds: &str, late: Option<&str>| {
        let (sender, told) = std::sync::mpsc::channel();
        if let Some(late) = late {
            sender.send(late.to_owned()).expect("the receiver stands");
        }
        drop(sender);
        answered(asked, finds.to_owned(), &told)
    };
    assert_eq!(seen(Crate::Up, "nothing", Some("put a")), "a");
    assert_eq!(seen(Crate::Wz, "nothing", Some("put a")), "nothing");
    assert_eq!(seen(Crate::Up, "nothing", Some("delete a")), "nothing");
    assert_eq!(seen(Crate::Up, "a", None), "a", "CONTROL");
    assert_eq!(seen(Crate::Up, "nothing", None), "nothing", "CONTROL");
}

/// Every router of [`ROUTERS`] and pair of nodes of `mode`, each node counting `counted`, held
/// to two upstream nodes through an upstream router. The test fails once all are run: the first
/// line of what it says names every one that differs and the lines that do, and the transcript of
/// each follows.
pub fn held_to_upstream(mode: &str, counted: &str) {
    let reference = routed(
        Crate::Up,
        Crate::Up,
        Crate::Up,
        mode,
        counted,
        &format!("{mode}-up-up-up"),
    );
    let expected: Vec<String> = ["first", "second"]
        .iter()
        .map(|name| format!("the {name} counts {counted}"))
        .chain(ROUTED.iter().map(|line| (*line).to_owned()))
        .collect();
    assert_eq!(
        reference, expected,
        "two upstream {mode}s through an upstream router"
    );
    let (mut differ, mut transcripts) = (Vec::new(), Vec::new());
    let mut compared = 0;
    for router in ROUTERS {
        for first in CRATES {
            for second in CRATES {
                if (router, first, second) == (Crate::Up, Crate::Up, Crate::Up) {
                    continue;
                }
                compared += 1;
                let tag = format!("{mode}-{router:?}-{first:?}-{second:?}").to_lowercase();
                let seen = routed(router, first, second, mode, counted, &tag);
                if seen != reference {
                    let of = format!("router {router:?}, first {first:?}, second {second:?}");
                    let lines = differing(&seen, &reference).join(", ");
                    differ.push(format!("{of}: {lines}"));
                    transcripts.push(format!("{of}: {seen:#?}"));
                }
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} of {compared} differ from two upstream {mode}s through an upstream router: {}\n{}",
        differ.len(),
        differ.join("; "),
        transcripts.join("\n")
    );
}
