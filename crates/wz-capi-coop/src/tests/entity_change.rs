// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A standing subscriber's or queryable's origin and completeness changed in place
//! (`entity-change`): what the router is told of the change, under the id the entity was declared
//! with, and what the session reads back.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router is
//! the world's stand-in, and what it was told is read once the session rests (`Sim::rest`).

use wz_capi_port::{
    ChangeRefusal, EntityOrder, EntitySettings, SessionApi, SessionDrive, SettingsChange,
    SubscriberSink, WireKey,
};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim};
use super::{CatchAll, Command};

/// A subscriber's origin changed while it stands: moved to its session's traffic alone, the router
/// is told its retraction under its id, the subscriber standing and read back with the new
/// origin; moved back, its declaration again under the same id. A completeness is refused of a
/// subscriber, a change of one undeclared as undeclared and one of a closed session as closed.
/// CONTROL: the declaration the router read first. Turned red by a change that tells the router
/// nothing (`Session::change_entity` dropping the `ToldChange`), one told under another id, or a
/// completeness written into a subscriber.
#[test]
fn a_subscriber_changed_off_and_on_a_peers_traffic_is_retracted_and_declared_under_its_id() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let before = router.seen(|s| s.subscriber_changes.len());
        let declared = engine
            .declare_entity_on_wire(
                "demo/changed",
                WireKey::literal(),
                None,
                EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&engine);
        let told = router.seen(|s| s.subscriber_changes[before..].to_vec());
        assert!(
            matches!(told.as_slice(), [(true, _)]),
            "CONTROL: the router is told the declaration: {told:?} (seed {seed:#x})"
        );
        let id = told[0].1;
        let origin = |origin| SettingsChange {
            origin: Some(origin),
            ..SettingsChange::default()
        };
        let change = |change| SessionApi::change_entity(&*engine, declared.id, change);
        assert_eq!(
            change(origin(Locality::SessionLocal)),
            Ok(()),
            "seed {seed:#x}"
        );
        assert_eq!(
            SessionApi::entity_settings(&*engine, declared.id),
            Ok(EntitySettings {
                origin: Locality::SessionLocal,
                complete: false,
            }),
            "read back with its new origin (seed {seed:#x})"
        );
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.subscriber_changes[before + 1..].to_vec()),
            [(false, id)],
            "retracted under its id (seed {seed:#x})"
        );
        assert_eq!(change(origin(Locality::Any)), Ok(()), "seed {seed:#x}");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.subscriber_changes[before + 2..].to_vec()),
            [(true, id)],
            "declared again under its id (seed {seed:#x})"
        );
        let complete = SettingsChange {
            complete: Some(true),
            ..SettingsChange::default()
        };
        assert_eq!(
            change(complete),
            Err(ChangeRefusal::NotOfKind),
            "seed {seed:#x}"
        );
        engine.undeclare_entity(declared.id);
        assert_eq!(
            change(origin(Locality::Remote)),
            Err(ChangeRefusal::Undeclared),
            "seed {seed:#x}"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link's end to end the session", || {
            SessionDrive::is_closed(&*engine)
        });
        assert_eq!(
            change(origin(Locality::Remote)),
            Err(ChangeRefusal::Closed),
            "seed {seed:#x}"
        );
    });
}

/// A queryable's completeness changed while it stands is told to the router by its declaration
/// again under its id, and read back changed. CONTROL: the declaration the router read first.
/// Turned red by a changed completeness the router is not told again, or one told under another
/// id.
#[cfg(feature = "queryable")]
#[test]
fn a_queryables_changed_completeness_is_declared_again_under_its_id() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let before = router.seen(|s| s.queryables.len());
        let declared = engine
            .declare_entity_on_wire(
                "demo/completes",
                WireKey::literal(),
                None,
                EntityOrder::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(|_, _, _| {}),
                ),
            )
            .expect("the session declares the queryable");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.queryables.len()),
            before + 1,
            "CONTROL: the router is told the declaration (seed {seed:#x})"
        );
        let complete = SettingsChange {
            complete: Some(true),
            ..SettingsChange::default()
        };
        assert_eq!(
            SessionApi::change_entity(&*engine, declared.id, complete),
            Ok(()),
            "seed {seed:#x}"
        );
        assert_eq!(
            SessionApi::entity_settings(&*engine, declared.id),
            Ok(EntitySettings {
                origin: Locality::Any,
                complete: true,
            }),
            "read back complete (seed {seed:#x})"
        );
        sim.rest(&engine);
        let told = router.seen(|s| s.queryables[before..].to_vec());
        assert_eq!(
            told.len(),
            2,
            "the router is told the declaration again (seed {seed:#x})"
        );
        assert_eq!(
            told[0], told[1],
            "told again under the id it was declared with (seed {seed:#x})"
        );
    });
}
