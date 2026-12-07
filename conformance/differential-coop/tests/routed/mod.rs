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
//! * a liveliness token one node holds is told to the other's liveliness subscriber, found by
//!   its liveliness get, and told gone once it is undeclared.
//!
//! The nodes find nobody by multicast scouting. Two clients reach each other only through the
//! router; two peers, as zenoh's default has it, learn where the other listens from the router's
//! gossip and dial each other, since a router between peers of the default `routing/peer/mode`
//! forwards nothing from one to the other.

use wz_family_differential_coop::{
    config, found, free_endpoint, get_lines, next_told, node, open, put_line, within, Crate,
    CRATES, LIVELINESS_GET, WAIT,
};

node!(up, up_zenoh);
node!(wz, wz_zenoh);

/// The routers the matrix opens. A wz router is the step T8 of the tokio engine's exit, whose
/// completion row this matrix judges: "the routed differential's four combinations with a wz
/// router, of clients and of peers, give the lines two upstream nodes give through an upstream
/// router" (`docs/design/tokio-engine-exit.md`, section 3.9, row 1). Until T8 lands the
/// cooperative engine refuses the router role, so the matrix runs the upstream router alone and
/// [`routed`] still builds a wz router when it is named; T8 adds `Crate::Wz` here.
const ROUTERS: [Crate; 1] = [Crate::Up];

/// A router of `router` and two nodes of `mode`, of `first` and `second`, that dial it: what
/// each node counts, and what the two hand each other through the router.
fn routed(router: Crate, first: Crate, second: Crate, mode: &str, tag: &str) -> Vec<String> {
    let endpoint = free_endpoint(23_000);
    let routing = match open(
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
    within(WAIT, || one.routers() > 0 && other.routers() > 0);
    if mode == "peer" {
        within(WAIT, || one.peers() > 0 && other.peers() > 0);
    }
    let key = |what: &str| format!("diff/coop/routed/{tag}/{what}");
    let mut out = Vec::new();
    for (name, node) in [("first", &one), ("second", &other)] {
        out.push(format!(
            "the {name} counts {} routers and {} peers",
            node.routers(),
            node.peers()
        ));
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
    out.push(said(format!(
        "the first's token declared, the second's get finds: {}",
        found(other.liveliness_get(&token))
    )));
    one.undeclare_token();
    out.push(said(format!(
        "the first's token undeclared, the second told: {}",
        next_told(&told, WAIT)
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
const ROUTED: [&str; 10] = [
    "the first's put, to the second: handed over",
    "the second's put, to the first: handed over",
    "the first's get, its value to the second: handed over",
    "the first's get, the second's reply: handed over",
    "the second's get, its value to the first: handed over",
    "the second's get, the first's reply: handed over",
    "the first's token declared, the second told: put the token",
    "the first's token declared, the second's get finds: the token",
    "the first's token undeclared, the second told: delete the token",
    "the first's token undeclared, the second's get finds: nothing",
];

/// Every router of [`ROUTERS`] and pair of nodes of `mode`, each node counting `counted`, held
/// to two upstream nodes through an upstream router; every one that differs is named with its
/// transcript, and the test fails once all are run.
pub fn held_to_upstream(mode: &str, counted: &str) {
    let reference = routed(
        Crate::Up,
        Crate::Up,
        Crate::Up,
        mode,
        &format!("{mode}-up-up-up"),
    );
    let expected: Vec<String> = ["first", "second"]
        .iter()
        .map(|name| format!("the {name} counts {counted}"))
        .chain(ROUTED.iter().map(|line| (*line).to_owned()))
        .collect();
    assert_eq!(
        reference, expected,
        "two upstream {mode}s through an upstream router (the liveliness get is given {LIVELINESS_GET:?})"
    );
    let mut differ = Vec::new();
    let mut compared = 0;
    for router in ROUTERS {
        for first in CRATES {
            for second in CRATES {
                if (router, first, second) == (Crate::Up, Crate::Up, Crate::Up) {
                    continue;
                }
                compared += 1;
                let tag = format!("{mode}-{router:?}-{first:?}-{second:?}").to_lowercase();
                let seen = routed(router, first, second, mode, &tag);
                if seen != reference {
                    differ.push(format!(
                        "router {router:?}, first {first:?}, second {second:?}: {seen:#?}"
                    ));
                }
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} of {compared} differ from two upstream {mode}s through an upstream router:\n{}",
        differ.len(),
        differ.join("\n")
    );
}
