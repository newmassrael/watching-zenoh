// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The publisher's host against the scripted engine the subscriber's host is tested on: the
//! entities and the order they are declared and retracted in, what a refusal retracts, and the
//! beacon's job.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use wz_node_time::node_clock::NodeHlc;

use super::super::{
    heartbeat_payload, AdvancedPublisherError, AdvancedPublisherOptions, AdvancedPutOptions,
    MissDetectionConfig, PublisherBlock, PublisherPlan, Sequencing,
};
use super::PublisherEntities;
use crate::advanced_cache::CacheConfig;
use crate::advanced_subscriber::host::tests::{engine, Script, ZID};

/// What a declaration on the scripted engine hands back.
type Declared = (
    PublisherBlock,
    PublisherEntities<Arc<wz_capi_port::PortEngine>>,
);

/// A plan on `demo/data` of the scripted session, which stamps.
fn plan(options: AdvancedPublisherOptions) -> PublisherPlan {
    PublisherPlan::check("demo/data", options, ZID.into(), true).expect("the plan is admitted")
}

/// What a host names a refused entity in its own words.
fn refused(entity: &'static str) -> AdvancedPublisherError {
    AdvancedPublisherError::Plane { entity, code: -1 }
}

/// A publisher that asks for every entity: a cache, its token and a beacon every 500 ms.
fn every_entity() -> AdvancedPublisherOptions {
    AdvancedPublisherOptions {
        sequencing: Sequencing::SequenceNumber,
        cache: Some(CacheConfig::default()),
        publisher_detection: true,
        sample_miss_detection: MissDetectionConfig::default().heartbeat(Duration::from_millis(500)),
        ..AdvancedPublisherOptions::default()
    }
}

/// Declare `plan` beside the plain publisher of entity id 7, which writes through filter 7.
fn declare(script: &Arc<Script>, plan: PublisherPlan) -> Declared {
    PublisherEntities::declare(&engine(script), plan, 7, Some(7), refused)
        .expect("the engine hosts them")
}

/// The cache's queryable on `adv`, as the script records it: kept for history, incomplete.
fn queryable_on(adv: &str) -> String {
    format!("declare queryable {adv} (history true, complete false)")
}

/// The queryable, the token and the beacon's job go up in that order on the `@adv` key, and come
/// down token, job, queryable. Turned red by a host that declares out of the reference library's
/// order, declares the queryable complete or for no history, or retracts in another order.
#[test]
fn the_entities_go_up_in_the_reference_order_and_down_in_its_retraction_order() {
    let script = Script::new(1);
    let plan = plan(every_entity());
    let adv = plan.adv_keyexpr(7);
    assert!(adv.starts_with("demo/data/@adv/pub/"), "{adv}");
    let (_block, entities) = declare(&script, plan);
    assert_eq!(
        script.events(),
        [
            queryable_on(&adv),
            format!("declare token {adv}"),
            "start ticker 500".to_owned(),
        ]
    );
    drop(entities);
    assert_eq!(
        script.events()[3..],
        [
            "retract token".to_owned(),
            "stop ticker".to_owned(),
            format!("retract {adv}"),
        ]
    );
}

/// Each reply of the cache, a put's and a delete's, names the session and the cache's queryable by
/// the id it was declared under. CONTROL: the cache answers both samples. Turned red by a cache
/// answered without naming the queryable the engine hands the call (`wz_capi_port::answer_as`),
/// or naming the publisher's entity id.
#[test]
fn every_reply_of_the_cache_names_its_queryable() {
    let script = Script::new(1);
    let mut options = every_entity();
    options.cache = Some(CacheConfig {
        max_samples: 2,
        ..CacheConfig::default()
    });
    let (block, _entities) = declare(&script, plan(options));
    let hlc = NodeHlc::disabled();
    block
        .put_with(hlc.view(), b"v", AdvancedPutOptions::default(), |_, _| {
            Ok(1)
        })
        .expect("the put is sent");
    block
        .delete(hlc.view(), |_, _| Ok(1))
        .expect("the delete is sent");
    let (queryable, named) = script.ask(0, "demo/data");
    assert_ne!(queryable, 7, "the queryable is an entity of its own");
    let replier = Some((ZID.to_vec(), queryable));
    assert_eq!(named, [replier.clone(), replier]);
}

/// A token the engine refuses refuses the publisher by the host's words for it, and the queryable
/// that stood is retracted. Turned red by a refusal that leaves the queryable standing, or names
/// another entity.
#[test]
fn a_refused_token_names_the_entity_and_retracts_the_queryable() {
    let script = Script::new(1);
    script.tokens_refused.store(true, Ordering::SeqCst);
    let plan = plan(every_entity());
    let adv = plan.adv_keyexpr(7);
    let Err(error) = PublisherEntities::declare(&engine(&script), plan, 7, Some(7), refused) else {
        panic!("a refused token refuses the publisher");
    };
    assert!(
        matches!(
            error,
            AdvancedPublisherError::Plane {
                entity: "liveliness token",
                code: -1
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        script.events(),
        [queryable_on(&adv), format!("retract {adv}")]
    );
}

/// A publisher that asks for no cache, no detection and no beacon declares nothing on the engine
/// and retracts nothing. Turned red by a host that declares an entity the plan did not ask for.
#[test]
fn a_publisher_that_asks_for_nothing_declares_nothing() {
    let script = Script::new(1);
    let (block, entities) = declare(
        &script,
        plan(AdvancedPublisherOptions {
            sequencing: Sequencing::None,
            cache: None,
            publisher_detection: false,
            ..AdvancedPublisherOptions::default()
        }),
    );
    assert!(script.events().is_empty(), "{:?}", script.events());
    assert!(block.cache().is_none());
    drop(entities);
    assert!(script.events().is_empty(), "{:?}", script.events());
}

/// The beacon's job says nothing before a first sample, then the last number on the `@adv` key,
/// and stops with the publisher. Turned red by a beacon sent on another key or with another
/// payload, or a job that outlives the publisher.
#[test]
fn the_beacon_says_the_last_number_on_the_adv_key_until_the_publisher_goes() {
    let script = Script::new(1);
    let plan = plan(AdvancedPublisherOptions {
        cache: None,
        publisher_detection: false,
        ..every_entity()
    });
    let adv = plan.adv_keyexpr(7);
    let (block, entities) = declare(&script, plan);
    assert_eq!(script.events(), ["start ticker 500"]);
    assert!(script.tick(0), "the job goes on while the publisher stands");
    assert_eq!(script.events().len(), 1, "no beacon before a first sample");
    block
        .put_with(
            NodeHlc::disabled().view(),
            b"v",
            AdvancedPutOptions::default(),
            |_, _| Ok(1),
        )
        .expect("the put is sent");
    assert!(script.tick(0));
    let payload = heartbeat_payload(1).expect("the first sample took a number");
    assert_eq!(
        script.events()[1],
        format!("publish {adv} {:?}", &payload[..])
    );
    drop(entities);
    assert_eq!(script.events()[2], "stop ticker");
    assert!(!script.tick(0), "a stopped job runs no more");
    assert_eq!(script.events().len(), 3);
}

/// An engine that runs no periodic job still hosts the publisher, which sends no beacon. Turned red
/// by a host that refuses the publisher when its beacon cannot start.
#[test]
fn an_engine_that_runs_no_job_hosts_the_publisher_without_a_beacon() {
    let script = Script::new(1);
    script.no_tickers.store(true, Ordering::SeqCst);
    let plan = plan(every_entity());
    let adv = plan.adv_keyexpr(7);
    let (_block, entities) = declare(&script, plan);
    assert_eq!(
        script.events(),
        [queryable_on(&adv), format!("declare token {adv}")]
    );
    drop(entities);
    assert_eq!(
        script.events()[2..],
        ["retract token".to_owned(), format!("retract {adv}")]
    );
}

/// The gate of each link that comes up after the declaration (`link-history-gate`): refused
/// without a cache before anything is declared, refused by an engine that keeps no such gate with
/// what stood retracted, and not stated for a plain publisher that writes to no link.
#[cfg(feature = "link-history-gate")]
mod link_gates {
    use core::num::NonZeroU32;

    use wz_capi_port::{Refusal, StatementNotHonoured};

    use super::*;

    /// The longest a new link waits for the cache.
    fn wait() -> NonZeroU32 {
        NonZeroU32::new(500).expect("not zero")
    }

    /// A gate asked of a publisher with no cache is refused by the plan, so no host declares
    /// anything for it. Turned red by the cache check of `PublisherPlan::check` missing.
    #[test]
    fn a_link_gate_without_a_cache_is_refused_before_anything_is_declared() {
        let options = AdvancedPublisherOptions {
            cache: None,
            ..every_entity()
        }
        .with_link_history(wait());
        let Err(error) = PublisherPlan::check("demo/data", options, ZID.into(), true) else {
            panic!("a gate with no cache is refused");
        };
        assert!(
            matches!(error, AdvancedPublisherError::LinkGateWithoutCache),
            "{error:?}"
        );
        // CONTROL: the same options with the cache are admitted.
        let admitted = PublisherPlan::check(
            "demo/data",
            every_entity().with_link_history(wait()),
            ZID.into(),
            true,
        );
        assert!(admitted.is_ok(), "a gate beside a cache is admitted");
    }

    /// The scripted engine keeps no gate, as the port's provided answer says: the publisher is
    /// refused by that statement, and the cache's queryable that stood is retracted before the
    /// token is declared. Turned red by a host that does not state the gate
    /// (`gate_write_filter_links` not called) or drops its refusal.
    #[test]
    fn a_link_gate_the_engine_keeps_none_of_refuses_the_publisher_and_retracts_the_queryable() {
        let script = Script::new(1);
        let plan = plan(every_entity().with_link_history(wait()));
        let adv = plan.adv_keyexpr(7);
        let Err(error) = PublisherEntities::declare(&engine(&script), plan, 7, Some(7), refused)
        else {
            panic!("an engine that keeps no gate refuses the publisher");
        };
        assert!(
            matches!(
                error,
                AdvancedPublisherError::LinkGate(Refusal::NotHonoured(
                    StatementNotHonoured::LinkHistory
                ))
            ),
            "{error:?}"
        );
        assert_eq!(
            script.events(),
            [queryable_on(&adv), format!("retract {adv}")]
        );
    }

    /// A plain publisher that writes to no link has no link to gate: its entities are declared
    /// and no gate is stated, which the scripted engine would refuse. Turned red by a gate stated
    /// without the publisher's filter.
    #[test]
    fn a_publisher_that_writes_to_no_link_states_no_gate() {
        let script = Script::new(1);
        let plan = plan(every_entity().with_link_history(wait()));
        let adv = plan.adv_keyexpr(7);
        let declared = PublisherEntities::declare(&engine(&script), plan, 7, None, refused);
        assert!(declared.is_ok(), "nothing is gated, so nothing is refused");
        assert_eq!(
            script.events()[..2],
            [queryable_on(&adv), format!("declare token {adv}")]
        );
    }
}
