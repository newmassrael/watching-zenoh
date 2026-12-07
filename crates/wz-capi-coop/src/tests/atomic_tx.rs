// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish that states the all-or-none form (policy `multi-route-atomic-tx`), on a build that
//! carries it out (`atomic-tx`): sent under its face's promise on a session whose policy admits
//! it, refused by name with nothing sent on one whose policy is off. The order of the asking, the
//! sending and the giving back is `engine::atomic`'s, tested there without a link.
//!
//! The router is the world's stand-in (`tests::sim`), under each seed of its list.

use wz_capi_port::{FanoutError, StatementNotHonoured, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, Sim};
use super::CatchAll;

/// The policies of a build's defaults, with `multi-route-atomic-tx` on.
fn atomic_policy() -> wz_session_core::policy::SessionPolicy {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
        .expect("the test build's domain holds every value");
    policy
}

/// On a session whose policy admits the form, an all-or-none publish reaches the router's face;
/// the same publish on a session whose policy is off is refused by name and reaches no face, and
/// the plain publish after it is the one the second router sees. Turned red by an engine that
/// still refuses the form, by a publish of the form sent to no face though its one face had room,
/// or by a refusal that reads the build and not the session's policy.
#[test]
fn an_all_or_none_publish_reaches_the_face_of_a_session_that_admits_it() {
    let atomic = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_atomic_tx();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_under(sim.config(), atomic_policy());
        assert_eq!(
            engine.publish_on_wire_all("demo/atomic/a", &WireKey::literal(), b"all", &atomic),
            Ok(0),
            "the session admits the form"
        );
        sim.turns_until("the router to receive the publish", || {
            router.seen(|s| s.samples.iter().any(|(_, v)| v == b"all"))
        });
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let refusing = sim.stand_in(CatchAll::Held);
        let off = sim.open(sim.config());
        assert_eq!(
            off.publish_on_wire_all("demo/atomic/b", &WireKey::literal(), b"refused", &atomic),
            Err(FanoutError::NotHonoured(StatementNotHonoured::AtomicTx))
        );
        off.publish_on_wire_all(
            "demo/atomic/b",
            &WireKey::literal(),
            b"plain",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a publish that states nothing is sent");
        sim.turns_until("the second router to receive the plain put", || {
            refusing.seen(|s| s.samples.iter().any(|(_, v)| v == b"plain"))
        });
        assert_eq!(
            refusing.seen(|s| s.samples.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()),
            vec![b"plain".to_vec()],
            "the refused publish went out on no link"
        );
    });
}
