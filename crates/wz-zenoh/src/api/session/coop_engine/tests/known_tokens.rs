// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokens a session knows without a subscriber that asked for them, on the cooperative engine.
//! The nodes meet in the simulated world (`crate::api::sim_world`).

use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::{Node, World};

/// A peer that dials a router and another peer, both of which know a token of one key, hears its
/// end only once neither holds it: a subscriber without history is told nothing of the tokens it
/// finds, and still counts them. Turned red by a peer that keeps the token of one of its faces
/// alone, and tells the end of that one.
#[test]
fn a_token_two_faces_know_ends_with_the_last_of_them() {
    let world = World::new();
    let opened = |named: &str, mode: &str, listens: Option<u16>, dials: &[u16]| -> Node {
        let locators = |ns: &[u16]| {
            ns.iter()
                .map(|&n| format!("{:?}", World::locator(n)))
                .collect::<Vec<_>>()
                .join(",")
        };
        world.opened(
            &format!(
                r#"{{ mode: "{mode}", listen: {{ endpoints: [{}] }}, connect: {{ endpoints: [{}] }} }}"#,
                locators(listens.as_slice()),
                locators(dials)
            ),
            named,
        )
    };
    let _router = opened("the router", "router", Some(0), &[]);
    let near = opened("the near peer", "peer", Some(1), &[0]);
    let near = near
        .liveliness()
        .declare_token("two/faces")
        .wait()
        .map(|token| (token, near))
        .expect("the near token stands");
    world.turns_to_rest();
    let far = opened("the far peer", "peer", None, &[0]);
    let far_token = far
        .liveliness()
        .declare_token("two/faces")
        .wait()
        .expect("the far token stands");
    world.turns_to_rest();
    let hearer = opened("the hearer", "peer", None, &[0, 1]);
    world.turns_to_rest();
    let (told, tokens) = heard();
    let _subscriber = hearer
        .liveliness()
        .declare_subscriber("two/faces")
        .callback(told)
        .wait()
        .expect("the liveliness subscriber stands");
    world.turns_to_rest();
    assert_eq!(tokens.try_iter().count(), 0, "no history was asked for");

    let (near_token, _near) = near;
    near_token
        .undeclare()
        .wait()
        .expect("the near token is undeclared");
    world.turns_to_rest();
    assert_eq!(
        tokens.try_iter().collect::<Vec<_>>(),
        Vec::<String>::new(),
        "the far token stands still"
    );

    far_token
        .undeclare()
        .wait()
        .expect("the far token is undeclared");
    world.turns_to_rest();
    assert_eq!(tokens.try_iter().collect::<Vec<_>>(), ["two/faces Delete "]);
}
