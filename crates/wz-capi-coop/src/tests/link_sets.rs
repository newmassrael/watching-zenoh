// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An entity, a publish or a get limited to a set of links (policy `entity-link-restriction`):
//! carried out where the build keeps sets (`link-sets`) and the session's policy admits one, each
//! face numbered by how it came to be (a dialled face by its connect row's slot, a port's faces by
//! the port's row's), so a put, a declaration, its replay to a face that comes up again and a get reach
//! the faces of the set alone; refused by name on a session whose policy is off, and in a build
//! without the feature, with nothing made. A retry of a publish, the all-or-none form and a
//! query's one node are refused by name in every build, the engine carrying none of them out.

#[cfg(feature = "push")]
use wz_capi_port::FanoutError;
#[cfg(feature = "link-sets")]
use wz_capi_port::SessionApi;
use wz_capi_port::{Refusal, StatementNotHonoured, SubscriberSink, WireKey};
#[cfg(feature = "push")]
use wz_session_core::admission_retry::AdmissionRetry;
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::locality::Locality;
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

#[cfg(feature = "link-sets")]
use super::sim::IpEngine;
use super::sim::{each_seed, Sim};
use super::CatchAll;
#[cfg(feature = "link-sets")]
use wz_capi_port::PeerLists;

fn one_link() -> LinkRestriction {
    LinkRestriction::only([AWAY]).expect("one slot")
}

/// The slot of a session's first connect row, the one its dial role reached.
#[cfg(feature = "link-sets")]
const DIALLED: u8 = wz_session_core::link_restriction::DIAL_SLOTS.start;

/// The slot of the first port of a session's listen list: no link of a session that listens on
/// none.
const AWAY: u8 = wz_session_core::link_restriction::LISTENER_SLOTS.start;

/// The set of the slots `slots` names.
#[cfg(feature = "link-sets")]
pub(super) fn slots<const N: usize>(slots: [u8; N]) -> LinkRestriction {
    LinkRestriction::only(slots).expect("slots in range")
}

/// The policies of a build's defaults, with `entity-link-restriction` on: what a session that
/// honours a set is opened under.
#[cfg(feature = "link-sets")]
pub(super) fn sets_policy() -> wz_session_core::policy::SessionPolicy {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_entity_link_restriction(wz_session_core::policy::EntityLinkRestriction::On)
        .expect("the test build's domain holds every value");
    policy
}

/// The session's entity id of the subscriber declared on `key` limited to `links`: the id the
/// router records its declaration and its retraction under.
#[cfg(feature = "link-sets")]
fn subscriber_on(
    engine: &wz_capi_port::PortEngine,
    key: &str,
    links: LinkRestriction,
) -> (wz_capi_port::EntityRow, u64) {
    let declared = engine
        .declare_entity_on_link_set(
            key,
            WireKey::literal(),
            links,
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber on its set");
    let id = engine
        .entity_id_of(declared.id)
        .expect("a declared subscriber has an id");
    (declared.id, u64::from(id))
}

/// A session of the simulated world under [`sets_policy`]: its one face is the dial role's, slot 0.
/// A lost link is dialled again soon, and an attempt made while no router is there gives way soon.
#[cfg(feature = "link-sets")]
fn open_on_sets(sim: &Sim) -> crate::EngineHold<IpEngine> {
    sim.open_ip_under(
        sim.config().with(|config| crate::CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }),
        sets_policy(),
    )
}

/// A subscriber on a set is declared to the dial role's face only when the set names slot 0, and
/// so is it in the replay the face is told when its link comes up again; its retraction is told
/// only where its declaration was. The CONTROL is the subscriber on every link, declared, replayed
/// and retracted on the face. Turned red by a declaration, a replay or a retraction that the one
/// writer of what a face is owed tells a face its set does not admit (`OwedWalk`'s face).
#[cfg(feature = "link-sets")]
#[test]
fn a_subscriber_on_a_set_is_declared_replayed_and_retracted_on_the_faces_of_its_set() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let (away, _) = subscriber_on(&*engine, "demo/sets/away", slots([AWAY]));
        let (_, dialled) = subscriber_on(&*engine, "demo/sets/dialled", slots([DIALLED]));
        let (every_row, every) = subscriber_on(&*engine, "demo/sets/every", LinkRestriction::Any);
        sim.reads_until(
            &engine,
            "the router to see the subscriber on every link",
            || router.seen(|s| s.subscribers.contains(&every)),
        );
        assert_eq!(
            router.seen(|s| s.subscribers.clone()),
            vec![dialled, every],
            "the subscriber on a port's slot is not declared to the dial role's face"
        );

        router.send(super::Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(
            &engine,
            10,
            "the replay to tell the subscriber on every link",
            || router.seen(|s| s.subscribers.contains(&every)),
        );
        assert_eq!(
            router.seen(|s| s.subscribers.clone()),
            vec![dialled, every],
            "the replay to the face that came up again tells the rows of its slot alone"
        );

        {
            engine.undeclare_entity(away);
            engine.undeclare_entity(every_row);
            sim.reads_until(
                &engine,
                "the router to see the retraction of every link's",
                || router.seen(|s| s.undeclared_subscribers.contains(&every)),
            );
            assert_eq!(
                router.seen(|s| s.undeclared_subscribers.clone()),
                vec![every],
                "the subscriber the face was never told of is not retracted on it"
            );
        }
    });
}

/// A key expression declared on a set is told to the dial role's face only when the set names slot
/// 0, apart from the same key declared on every link, which is a declaration of its own under its
/// own id; its retraction is told only where its declaration was. On a session whose policy is
/// off the set is refused by name and nothing is declared. The CONTROL is the key declared on
/// every link, declared and retracted on the face. Turned red by a declaration that keeps no set
/// (`declare_keyexpr_on`, `acquire_keyexpr_on`), a set taken for every link by the key alone, or
/// a retraction told to a face its set does not admit (`retract_keyexpr`).
#[cfg(feature = "link-sets")]
#[test]
fn a_key_on_a_set_is_declared_and_retracted_on_the_faces_of_its_set() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let away = engine
            .acquire_keyexpr_on("demo/keys/away", slots([AWAY]))
            .expect("declared on its set");
        let here = engine
            .acquire_keyexpr_on("demo/keys/every", slots([DIALLED]))
            .expect("declared on its set");
        let every = engine
            .acquire_keyexpr("demo/keys/every")
            .expect("declared on every link");
        assert_ne!(
            crate::tests::held_mapping(&here),
            crate::tests::held_mapping(&every),
            "a key on a set is a declaration apart from the same key on every link"
        );
        let (here_id, every_id) = (
            u64::from(crate::tests::held_mapping(&here)),
            u64::from(crate::tests::held_mapping(&every)),
        );
        sim.reads_until(
            &engine,
            "the router to see the key declared on every link",
            || router.seen(|s| s.keyexprs.contains(&every_id)),
        );
        assert_eq!(
            router.seen(|s| s.keyexprs.clone()),
            vec![here_id, every_id],
            "the key on a port's slot is not declared to the dial role's face"
        );
        {
            let away_id = u64::from(crate::tests::held_mapping(&away));
            away.release(&*engine);
            every.release(&*engine);
            sim.reads_until(
                &engine,
                "the router to see the retraction of every link's",
                || router.seen(|s| s.undeclared_keyexprs.contains(&every_id)),
            );
            assert_eq!(
                router.seen(|s| s.undeclared_keyexprs.clone()),
                vec![every_id],
                "the key the face was never told of is not retracted on it"
            );
            assert!(!router.seen(|s| s.keyexprs.contains(&away_id)));
        }
        here.release(&*engine);
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let refusing = sim.open_ip(sim.config());
        assert_eq!(
            refusing.acquire_keyexpr_on("demo/keys/off", slots([DIALLED])),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links)),
            "a session whose policy is off refuses the set by name"
        );
    });
}

/// A declaration request that states a set reaches the engine's declaration on that set: on a
/// session whose policy admits a set, the subscriber on a port's slot is not declared to the dial role's
/// face and the one on slot 0 is, after it; on a session whose policy is off the request is refused
/// by name at its key's declaration on the set, before anything is declared or told. Turned red by
/// a request whose set is dropped on the way (`Session::declare_row` asking the
/// declaration of every link).
#[cfg(feature = "link-sets")]
#[test]
fn a_declaration_request_carries_its_set_to_the_engine() {
    use wz_capi_port::DeclareRefusal;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        subscribe_whole(&engine, "demo/req/away", slots([AWAY])).expect("declared on its set");
        let (here, _) = subscribe_whole(&engine, "demo/req/here", slots([DIALLED]))
            .expect("declared on its set");
        let here = u64::from(
            engine
                .entity_id_of(here)
                .expect("a declared subscriber has an id"),
        );
        sim.reads_until(
            &engine,
            "the router to see the subscriber on slot 0",
            || router.seen(|s| s.subscribers.contains(&here)),
        );
        assert_eq!(
            router.seen(|s| s.subscribers.clone()),
            vec![here],
            "the subscriber on a port's slot is not declared to the dial role's face"
        );
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let refusing = sim.open_ip(sim.config());
        assert!(
            matches!(
                subscribe_whole(&refusing, "demo/req/off", slots([DIALLED])),
                Err(DeclareRefusal::Key(Refusal::NotHonoured(
                    StatementNotHonoured::Links
                )))
            ),
            "a session whose policy is off refuses the set by name"
        );
    });
}

/// A key past the session's bound is refused at the key before anything a set or a table says,
/// as it was when the key was measured before the session was taken: on a session whose policy
/// is off and on one whose policy admits the set with its subscriber table full, and on a session
/// that closed. The CONTROL is a key within the bound, refused by the set, the table and the close.
/// Turned red by a key measured after the set's, the table's or the close's refusal
/// (`KeyStated::refused`, `SessionTables::judge_key`).
#[cfg(feature = "link-sets")]
#[test]
fn a_key_past_the_bound_is_refused_at_the_key_before_a_set_a_table_or_a_close() {
    use super::entity_tables::{lowered, open_under};
    use wz_capi_port::{DeclareRefusal, SessionDrive};
    use wz_session_core::limit_binding::Quota;

    let limits = || {
        lowered(|l| {
            l.select_max_keyexpr_bytes(Quota::at_most(8))?;
            l.select_max_subscriptions(Quota::at_most(1))
        })
    };
    let subscribe_dialled = |engine: &super::sim::SimEngine, keyexpr| {
        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        let mut order = Some(wz_session_core::session_tables::ListenerAsk::subscriber(
            Locality::Any,
            sink,
        ));
        engine.declare_row(
            keyexpr,
            super::own_key(wz_capi_port::OwnPrefix::Whole, None),
            slots([DIALLED]).into(),
            wz_session_core::session_tables::own_key::RowAsk::Listener(&mut order),
        )
    };
    let (long, short) = ("demo/k/too/long", "demo/k");
    let too_long = Some(DeclareRefusal::Key(Refusal::KeyTooLong));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let off = open_under(&sim, limits());
        assert_eq!(subscribe_dialled(&off, long).err(), too_long);
        assert_eq!(
            subscribe_dialled(&off, short).err(),
            Some(DeclareRefusal::Key(Refusal::NotHonoured(
                StatementNotHonoured::Links
            ))),
            "CONTROL: the set refused"
        );
        SessionDrive::close(&*off);
        assert_eq!(subscribe_dialled(&off, long).err(), too_long);
        assert_eq!(
            subscribe_dialled(&off, short).err(),
            Some(DeclareRefusal::Key(Refusal::Closed)),
            "CONTROL: the close refused"
        );
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let on = sim.open_ip_under(sim.config().under(limits()), sets_policy());
        subscribe_whole(&on, "demo/a", slots([DIALLED])).expect("the one subscriber on its set");
        assert_eq!(subscribe_whole(&on, long, slots([DIALLED])).err(), too_long);
        assert!(
            matches!(
                subscribe_whole(&on, short, slots([DIALLED])),
                Err(DeclareRefusal::Entity(_))
            ),
            "CONTROL: the full table refused"
        );
    });
}

/// A publisher's set is kept by its write filter's record and every write of it goes by it: once the
/// router declares a subscriber, which opens both filters, the publisher limited to a port's slot sends
/// the dial role's face nothing and the one limited to slot 0, which writes after it, reaches the
/// router. The router counts the Pushes it is sent and not the samples it hears: a publisher's key
/// is declared on its set alone, so a Push that left it names an id the router resolves to no key.
/// On a session whose policy is off the request is refused by name and nothing is left
/// declared. Each write states options, which a publisher whose filter keeps no plain way needs to
/// be sent at all. Turned red by a request whose set is dropped on
/// the way (`Session::declare_row`), a record that keeps none
/// (`SessionTables::declare_entity_on`) or a write that does not read it (`statements::of_put`).
#[cfg(all(feature = "push", feature = "link-sets"))]
#[test]
fn a_publishers_set_is_kept_by_its_filter_and_every_write_goes_by_it() {
    use super::Command;
    use wz_capi_port::DeclareRefusal;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let away = publisher_on_set(&engine, "demo/pub/away", slots([AWAY]))
            .expect("declared on its set")
            .0;
        let here = publisher_on_set(&engine, "demo/pub/here", slots([DIALLED]))
            .expect("declared on its set")
            .0;
        router.send(Command::DeclareSubscriber(7, "demo/pub/**"));
        sim.reads_until(
            &engine,
            "the router's subscriber to open both filters",
            || !engine.write_filter_active(away) && !engine.write_filter_active(here),
        );
        let options = PublishOptions::put();
        let _ = engine.publish_filtered(
            away,
            b"away",
            wz_capi_port::FilteredWrite::Options(&options),
        );
        let _ = engine.publish_filtered(
            here,
            b"here",
            wz_capi_port::FilteredWrite::Options(&options),
        );
        sim.reads_until(
            &engine,
            "the publisher on slot 0 to reach the router",
            || router.seen(|s| s.samples.iter().any(|(_, v)| v == b"here")),
        );
        assert_eq!(
            router.seen(|s| s.push_keys.len()),
            1,
            "the publisher on a port's slot sends the dial role's face nothing"
        );
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let refusing = sim.open_ip(sim.config());
        assert!(
            matches!(
                publisher_on_set(&refusing, "demo/pub/off", slots([DIALLED])),
                Err(DeclareRefusal::Key(Refusal::NotHonoured(
                    StatementNotHonoured::Links
                )))
            ),
            "a session whose policy is off refuses the set by name, at the key's declaration"
        );
    });
}

/// A publisher on a set names its key and asks its filter's Interest only through the faces of
/// its set: limited to a port's slot, the dial role's face is told neither the declaration of its key nor
/// its Interest, nor the Interest's end when it goes; limited to slot 0 it is told all three (the
/// CONTROL). Each step is fenced by a subscriber on every link declared after it, which the router
/// sees only after what was sent before it on the one link. Turned red by a key step that declares
/// on every link (`Session::declare_row`), a filter's row that keeps no set from its
/// declaration (`SessionTables::declare_entity_on`), a `links_of` that answers every link for it
/// (`Replays::announce`), or an Interest's end told to every face (`Declarations::undo`).
#[cfg(feature = "link-sets")]
#[test]
fn a_publisher_on_a_set_names_its_key_and_asks_its_interest_on_its_set_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let fence = |key: &str| {
            let (_, id) = subscriber_on(&*engine, key, LinkRestriction::Any);
            sim.reads_until(&engine, "the router to see the fence", || {
                router.seen(|s| s.subscribers.contains(&id))
            });
        };
        fence("demo/fence/0");
        let before = router.seen(|s| s.interests);

        let away =
            publisher_on_set(&engine, "demo/pub/away", slots([AWAY])).expect("declared on its set");
        fence("demo/fence/1");
        let away_key = declared_id(&engine, "demo/pub/away");
        assert_eq!(
            super::lent_id(away.1),
            0,
            "the program is lent the key of a publisher on a set as its text alone"
        );
        assert_ne!(
            away_key, 0,
            "the publisher's key is a declaration of its own"
        );
        assert!(
            !router.seen(|s| s.keyexprs.contains(&away_key)),
            "the key of the publisher on a port's slot is not declared to the dial role's face"
        );
        assert_eq!(
            router.seen(|s| s.interests),
            before,
            "nor is its Interest asked of it"
        );

        let here = publisher_on_set(&engine, "demo/pub/here", slots([DIALLED]))
            .expect("declared on its set");
        fence("demo/fence/2");
        let here_key = declared_id(&engine, "demo/pub/here");
        assert_ne!(
            here_key, 0,
            "CONTROL: the publisher's key is a declaration of its own"
        );
        assert!(
            router.seen(|s| s.keyexprs.contains(&here_key)),
            "CONTROL: the key of the publisher on slot 0 is declared to the dial role's face"
        );
        assert_eq!(
            router.seen(|s| s.interests),
            before + 1,
            "CONTROL: and its Interest is asked of it"
        );

        {
            engine.undeclare_write_filter(away.0);
            engine.undeclare_write_filter(here.0);
            fence("demo/fence/3");
            assert_eq!(
                router.seen(|s| s.interests),
                before + 2,
                "the end of an Interest is told only where the Interest was asked"
            );
        }
    });
}

/// The id of the session's declaration of `key`, `0` for none: read off the session's tables, as
/// a row on a set lends its key as the text alone (`admit_key`), the program being free to name
/// it on a link the set leaves out.
#[cfg(feature = "link-sets")]
fn declared_id(engine: &IpEngine, key: &str) -> u64 {
    engine
        .keyexpr_declarations()
        .into_iter()
        .find(|(_, declared)| declared == key)
        .map_or(0, |(id, _)| u64::from(id))
}

/// Declare a client's publisher on `keyexpr`, limited to `links`: its write filter's name and
/// where its row lends its key.
#[cfg(feature = "link-sets")]
fn publisher_on_set(
    engine: &IpEngine,
    keyexpr: &str,
    links: LinkRestriction,
) -> Result<(wz_capi_port::FilterId, Loan), wz_capi_port::DeclareRefusal> {
    publisher_to(engine, keyexpr, links, Locality::Remote)
}

/// [`publisher_on_set`] of a publisher whose writes go to `destination`.
#[cfg(feature = "link-sets")]
fn publisher_to(
    engine: &IpEngine,
    keyexpr: &str,
    links: LinkRestriction,
    destination: Locality,
) -> Result<(wz_capi_port::FilterId, Loan), wz_capi_port::DeclareRefusal> {
    let mut ask = super::publisher_ask(super::levels_to(destination), false);
    let ask = wz_session_core::session_tables::own_key::RowAsk::WriteFilter(&mut ask);
    engine
        .declare_row(keyexpr, super::filter_key(None), links.into(), ask)
        .map(|(row, loan)| (row.row_id(), loan))
}

/// Where a row lends the key of its entity.
#[cfg(feature = "link-sets")]
type Loan = core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>;

/// Declare a subscriber on the whole of `keyexpr`, limited to `links`.
#[cfg(feature = "link-sets")]
fn subscribe_whole(
    engine: &IpEngine,
    keyexpr: &str,
    links: LinkRestriction,
) -> Result<(wz_capi_port::EntityRow, Loan), wz_capi_port::DeclareRefusal> {
    let mut order = Some(wz_session_core::session_tables::ListenerAsk::subscriber(
        Locality::Any,
        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
    ));
    engine.declare_row(
        keyexpr,
        super::own_key(wz_capi_port::OwnPrefix::Whole, None),
        links.into(),
        wz_session_core::session_tables::own_key::RowAsk::Listener(&mut order),
    )
}

/// The set an entity and a write filter's entity were declared on is read back off its row: the
/// subscriber on a port's slot reads that set, the subscriber on no set reads every link (the CONTROL),
/// the publisher on slots 0 and 1 reads both, and a retracted row reads none. Turned red by a read
/// that answers the port's provided `None` (`entity_link_set`, `write_filter_link_set`), one that
/// reads a set other than the row's, or one that reads a set off a row that stands no more.
#[cfg(feature = "set-reads")]
#[test]
fn an_entitys_set_is_read_back_off_its_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let (limited, _) = subscriber_on(&*engine, "demo/reads/limited", slots([AWAY]));
        let (every, _) = subscriber_on(&*engine, "demo/reads/every", LinkRestriction::Any);
        assert_eq!(engine.entity_link_set(limited), Some(slots([AWAY])));
        assert_eq!(
            engine.entity_link_set(every),
            Some(LinkRestriction::Any),
            "CONTROL: a subscriber declared on no set reads every link"
        );
        let publisher = publisher_on_set(&engine, "demo/reads/pub", slots([DIALLED, AWAY]))
            .expect("declared on its set")
            .0;
        assert_eq!(
            engine.write_filter_link_set(publisher),
            Some(slots([DIALLED, AWAY]))
        );
        {
            engine.undeclare_entity(limited);
            assert_eq!(
                engine.entity_link_set(limited),
                None,
                "a retracted subscriber reads no set"
            );
            engine.undeclare_write_filter(publisher);
            assert_eq!(
                engine.write_filter_link_set(publisher),
                None,
                "nor does a retracted publisher"
            );
        }
    });
}

/// A build that keeps sets and reads none back answers no set for an entity or a write filter, as
/// the port provides, though the session carries both sets. Turned red by a read of a row's set
/// compiled into a build without `set-reads`.
#[cfg(all(feature = "link-sets", not(feature = "set-reads")))]
#[test]
fn a_build_without_set_reads_reads_no_set_back() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let (limited, _) = subscriber_on(&*engine, "demo/reads/limited", slots([AWAY]));
        let publisher = publisher_on_set(&engine, "demo/reads/pub", slots([DIALLED]))
            .expect("declared on its set")
            .0;
        assert_eq!(SessionApi::entity_link_set(&*engine, limited), None);
        assert_eq!(SessionApi::write_filter_link_set(&*engine, publisher), None);
    });
}

/// A write filter is answered link by link: once the router declares a subscriber on the dial
/// role's face (slot 0), both publishers' filters count that face as declaring what they count,
/// and a write goes to it only from the publisher whose set names slot 0; neither names a link no
/// slot numbers. The CONTROL is the answer before the router declares anything, which counts no
/// face. A filter the session holds no more is answered with none. Turned red by an answer that
/// reads no set (`Reach::face` of the row's links), no peer's declaration
/// (`FilterMatch::declared_on`), or the port's provided `None`.
#[cfg(feature = "filter-links")]
#[test]
fn a_write_filter_is_answered_link_by_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use super::Command;
        use wz_capi_port::FilterLinks;

        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let away = publisher_on_set(&engine, "demo/pub/away", slots([AWAY]))
            .expect("declared on its set")
            .0;
        let here = publisher_on_set(&engine, "demo/pub/here", slots([DIALLED]))
            .expect("declared on its set")
            .0;
        assert_eq!(
            engine.write_filter_links(here).map(|links| links.matching),
            Some(0),
            "CONTROL: no face declared what the filter counts"
        );
        router.send(Command::DeclareSubscriber(7, "demo/pub/**"));
        sim.reads_until(
            &engine,
            "the router's subscriber to open both filters",
            || !engine.write_filter_active(away) && !engine.write_filter_active(here),
        );
        assert_eq!(
            engine.write_filter_links(here),
            Some(FilterLinks {
                matching: 1,
                routed: 1,
                ..FilterLinks::default()
            }),
            "the dial role's face declared a match, and a write of slot 0 goes to it"
        );
        assert_eq!(
            engine.write_filter_links(away),
            Some(FilterLinks {
                matching: 1,
                ..FilterLinks::default()
            }),
            "the face declared a match, and a write of a port's slot does not go to it"
        );
        {
            engine.undeclare_write_filter(here);
            assert_eq!(
                engine.write_filter_links(here),
                None,
                "a filter the session holds no more"
            );
        }
    });
}

/// A write filter that counts no peer, of an entity that sends to its own session alone, names no
/// link as declaring what it counts, whatever the face's peer declared, and stays shut. The
/// CONTROL is the publisher for the peers beside it, which names the dial role's face. Turned red
/// by an answer that reads the faces' declarations whatever the filter counts
/// (`filter_links_in`).
#[cfg(all(
    feature = "filter-links",
    any(feature = "local-subscriber", feature = "local-queryable")
))]
#[test]
fn a_filter_that_counts_no_peer_names_no_link_as_matching() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use super::Command;

        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let for_peers = publisher_on_set(&engine, "demo/own/peers", slots([DIALLED]))
            .expect("declared on its set")
            .0;
        let own = publisher_to(
            &engine,
            "demo/own/alone",
            slots([DIALLED]),
            Locality::SessionLocal,
        )
        .expect("declared on its set")
        .0;
        router.send(Command::DeclareSubscriber(7, "demo/own/**"));
        sim.reads_until(
            &engine,
            "the router's subscriber to open the filter that counts it",
            || !engine.write_filter_active(for_peers),
        );
        assert_eq!(
            engine
                .write_filter_links(for_peers)
                .map(|links| links.matching),
            Some(1),
            "CONTROL: the dial role's face declared a match"
        );
        assert_eq!(
            engine.write_filter_links(own).map(|links| links.matching),
            Some(0),
            "a filter that counts no peer names no face"
        );
        assert!(engine.write_filter_active(own));
    });
}

/// A build that numbers its links and answers no filter link by link answers none, as the port
/// provides, though the filter stands. Turned red by an answer compiled into a build without
/// `filter-links`.
#[cfg(all(feature = "link-sets", not(feature = "filter-links")))]
#[test]
fn a_build_without_filter_links_answers_no_filter_by_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let publisher = publisher_on_set(&engine, "demo/pub/here", slots([DIALLED]))
            .expect("declared on its set")
            .0;
        assert_eq!(SessionApi::write_filter_links(&*engine, publisher), None);
    });
}

/// A publish on a set goes to the dial role's face only when the set names slot 0. The CONTROL is
/// the publish on every link, which reaches the router after the one on a port's slot was sent, so the
/// one on a port's slot would have reached it first. Turned red by a fan-out that reads no set
/// (`FaceWires::up_wires_on`, `Session::faces_reached`).
#[cfg(all(feature = "push", feature = "link-sets"))]
#[test]
fn a_publish_on_a_set_goes_to_the_dial_roles_face_only_when_its_slot_is_named() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let remote = || PublishOptions::put().with_locality(Locality::Remote);
        for (links, payload) in [
            (slots([AWAY]), &b"away"[..]),
            (slots([DIALLED, AWAY]), &b"dialled"[..]),
            (LinkRestriction::Any, &b"every"[..]),
        ] {
            engine
                .publish_on_wire_all(
                    "demo/sets/p",
                    &WireKey::literal(),
                    payload,
                    &remote().with_links(links),
                )
                .expect("a session whose policy admits a set publishes on it");
        }
        sim.reads_until(
            &engine,
            "the router to receive the publish on every link",
            || router.seen(|s| s.samples.iter().any(|(_, v)| v == b"every")),
        );
        assert_eq!(
            router.seen(|s| s.samples.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()),
            vec![b"dialled".to_vec(), b"every".to_vec()]
        );
    });
}

/// Of two endpoints of one connect list, each dialled as a peer of its own, a publish on the
/// second row's slot reaches the second node alone and one on the first row's the first alone. The
/// CONTROL is the publish on every link, which reaches both after the two on a row's slot were
/// sent, so either would have reached the other node first. Turned red by one slot for every
/// dialled face, or a face named by the dial role over the row its link reached (`bring_up_with`).
#[cfg(all(feature = "push", feature = "link-sets", feature = "listen"))]
#[test]
fn a_publish_on_one_connect_rows_slot_reaches_that_endpoint_alone() {
    use super::sim::STAND_IN_AT;
    use wz_session_core::link_restriction::LinkSlot;
    let second_at = core::net::SocketAddr::new(
        core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    let row = |r| LinkSlot::dial(r).expect("a connect row of the build").get();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::Held);
        let second = sim.stand_in_as(second_at, 0xc5, CatchAll::Held);
        let engine = sim.open_under(
            sim.config()
                .with(|config| crate::CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial(vec![
                    format!("udp/{STAND_IN_AT}"),
                    format!("udp/{second_at}"),
                ]),
            sets_policy(),
        );
        assert_eq!(
            engine.faces_up(),
            2,
            "seed {seed:#x}: a face up to each endpoint"
        );
        let remote = || PublishOptions::put().with_locality(Locality::Remote);
        for (links, payload) in [
            (slots([row(1)]), &b"second"[..]),
            (slots([row(0)]), &b"first"[..]),
            (LinkRestriction::Any, &b"every"[..]),
        ] {
            engine
                .publish_on_wire_all(
                    "demo/rows/p",
                    &WireKey::literal(),
                    payload,
                    &remote().with_links(links),
                )
                .expect("a session whose policy admits a set publishes on it");
        }
        let heard = |node: &super::sim::StandIn| {
            node.seen(|s| s.samples.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>())
        };
        sim.reads_until(
            &engine,
            "both nodes to receive the publish on every link",
            || {
                heard(&first).contains(&b"every".to_vec())
                    && heard(&second).contains(&b"every".to_vec())
            },
        );
        assert_eq!(
            heard(&first),
            vec![b"first".to_vec(), b"every".to_vec()],
            "seed {seed:#x}"
        );
        assert_eq!(
            heard(&second),
            vec![b"second".to_vec(), b"every".to_vec()],
            "seed {seed:#x}"
        );
    });
}

/// A session that dials both of its connect rows and declares a publisher on the slot of row `row`,
/// whose bare put goes the plain way: the session and the publisher's write filter. `opener`, the
/// node whose link the test leaves up, declares the subscriber that opens the filter, so it stays
/// open whatever becomes of the other link; the filter counts every face, whatever the set. A lost
/// link is dialled again soon.
#[cfg(all(feature = "push", feature = "link-sets", feature = "listen"))]
fn publisher_on_a_row(
    sim: &Sim,
    row: u8,
    opener: &super::sim::StandIn,
) -> (crate::EngineHold<IpEngine>, wz_capi_port::FilterId) {
    publisher_on_a_row_under(sim, row, opener, sets_policy())
}

/// [`publisher_on_a_row`] of a session under `policy`, which honours a set.
#[cfg(all(feature = "push", feature = "link-sets", feature = "listen"))]
fn publisher_on_a_row_under(
    sim: &Sim,
    row: u8,
    opener: &super::sim::StandIn,
    policy: wz_session_core::policy::SessionPolicy,
) -> (crate::EngineHold<IpEngine>, wz_capi_port::FilterId) {
    use super::sim::STAND_IN_AT;
    use wz_session_core::link_restriction::LinkSlot;
    let engine = sim.open_ip_under(
        sim.config()
            .with(|config| crate::CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial(vec![
                format!("udp/{STAND_IN_AT}"),
                format!("udp/{SECOND_AT}"),
            ]),
        policy,
    );
    assert_eq!(engine.faces_up(), 2, "a face up to each endpoint");
    let slot = LinkSlot::dial(row.into())
        .expect("a connect row of the build")
        .get();
    let filter = plain_publisher_on_set(&engine, "demo/pub/p", slots([slot]));
    // On the filter's own key, as a router answers an aggregated Interest: of a node that answers
    // Interests a wider key opens no filter that asked so (`aggregate-filter-match = equals`).
    opener.send(super::Command::DeclareSubscriber(7, "demo/pub/p"));
    sim.reads_until(
        &engine,
        "the opener's subscriber to open the filter",
        || !engine.write_filter_active(filter),
    );
    // What else the nodes tell is read, so nothing a kept put stands on moves under the puts.
    sim.rest(&engine);
    (engine, filter)
}

/// Where the node behind a session's second connect row accepts.
#[cfg(all(feature = "push", feature = "link-sets", feature = "listen"))]
const SECOND_AT: core::net::SocketAddr = core::net::SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, 3)),
    7447,
);

/// Declare a publisher on `keyexpr`, limited to `links`, whose bare put goes the plain way.
#[cfg(all(feature = "push", feature = "link-sets"))]
fn plain_publisher_on_set(
    engine: &IpEngine,
    keyexpr: &str,
    links: LinkRestriction,
) -> wz_capi_port::FilterId {
    let mut ask = super::publisher_ask(super::levels_to(Locality::Remote), true);
    let ask = wz_session_core::session_tables::own_key::RowAsk::WriteFilter(&mut ask);
    engine
        .declare_row(keyexpr, super::filter_key(None), links.into(), ask)
        .expect("declared on its set")
        .0
        .row_id()
}

/// A bare put of `payload` by the publisher of `filter`, as its door makes it.
#[cfg(all(feature = "push", feature = "link-sets"))]
fn bare_put(
    engine: &IpEngine,
    filter: wz_capi_port::FilterId,
    payload: &[u8],
) -> wz_capi_port::FilteredPut {
    let facts = super::facts_of(super::levels_to(Locality::Remote));
    super::DoorPut::put_as_door(
        engine,
        filter,
        payload,
        wz_capi_port::FilteredWrite::Bare(facts, wz_session_core::publish_options::WriteOwn::NONE),
    )
}

/// The payloads `node` received, in the order they came.
#[cfg(all(feature = "push", feature = "link-sets"))]
fn payloads(node: &super::sim::StandIn) -> Vec<Vec<u8>> {
    node.seen(|s| s.samples.iter().map(|(_, v)| v.clone()).collect())
}

/// The bare puts of a publisher limited to a set go to the faces of the set alone, the ones after
/// the first too, which a build that keeps a put with the faces its take reached sends from that
/// kept put. A build that keeps the plan on the publisher's row, which names no face, plans none.
/// The CONTROL is the publish on every link after them, which reaches the first node too, so a put
/// that went to it would have come before. Turned red by a decision that plans no put of a
/// publisher on a set (`Session::decide_put`), by one that plans it on the row, or by a kept put
/// sent to a face its take did not reach (`Session::put_prepared`).
#[cfg(all(feature = "push", feature = "link-sets", feature = "listen"))]
#[test]
fn the_bare_puts_of_a_publisher_on_a_set_are_kept_for_the_faces_of_its_set() {
    use wz_capi_port::FilteredPut;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::Held);
        let second = sim.stand_in_as(SECOND_AT, 0xc5, CatchAll::Held);
        let (engine, filter) = publisher_on_a_row(&sim, 1, &first);
        #[cfg(wz_prepared_puts)]
        let ready = super::plain_put::prepared(&engine);
        for _ in 0..4 {
            assert_eq!(bare_put(&engine, filter, b"set"), FilteredPut::Sent(Ok(0)));
        }
        #[cfg(wz_prepared_puts)]
        assert_eq!(
            super::plain_put::prepared(&engine) - ready,
            3,
            "each put after the first is sent as the take of the first kept it"
        );
        assert_eq!(
            engine.plan_state(filter).1,
            cfg!(wz_prepared_puts),
            "a plan stands only where it names the faces it is for"
        );
        engine
            .publish_on_wire_all(
                "demo/pub/every",
                &WireKey::literal(),
                b"every",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a publish on every link");
        let every = b"every".to_vec();
        sim.reads_until(&engine, "both nodes to receive the last publish", || {
            payloads(&first).contains(&every) && payloads(&second).contains(&every)
        });
        assert_eq!(payloads(&first), vec![every.clone()], "seed {seed:#x}");
        let mut set = vec![b"set".to_vec(); 4];
        set.push(every);
        assert_eq!(payloads(&second), set, "seed {seed:#x}");
    });
}

/// The bare puts of a publisher limited to a set are kept under `on-use` once the set's own link was
/// told their key, whatever the other link, which no put of it goes to, was told. The CONTROL is
/// that other link, told no key expression. Turned red by a plan that asks a link the put does not
/// reach (`Session::keep_plan`).
#[cfg(all(
    wz_prepared_puts,
    feature = "link-sets",
    feature = "listen",
    feature = "keyexpr-declare-on-use"
))]
#[test]
fn a_put_on_a_set_is_kept_past_a_link_outside_it_that_was_told_no_key() {
    use wz_capi_port::FilteredPut;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::Held);
        let second = sim.stand_in_as(SECOND_AT, 0xc5, CatchAll::Held);
        let mut policy = sets_policy();
        policy
            .select_key_wire_form(wz_session_core::policy::KeyWireForm::OnUse)
            .expect("the test build's domain holds every value");
        let (engine, filter) = publisher_on_a_row_under(&sim, 1, &first, policy);
        for _ in 0..2 {
            assert_eq!(bare_put(&engine, filter, b"set"), FilteredPut::Sent(Ok(0)));
        }
        assert!(engine.prepared_stands(filter), "kept once the key was told");
        sim.reads_until(&engine, "the set's node to receive the puts", || {
            payloads(&second).len() == 2
        });
        let keys_told = |node: &super::sim::StandIn| node.seen(|s| s.keyexprs.len());
        assert_eq!((keys_told(&first), keys_told(&second)), (0, 1));
    });
}

/// A put kept for a publisher's set is forgotten as a link of the set goes: the put after it is
/// decided anew, reaches no face and is answered as a put on a set of no face is, and once the
/// link is up again the puts reach it, the ones after the first from the plan. The CONTROL is the
/// kept put that stands before the link goes. Turned red by a change of a link that leaves the
/// kept put (`Declarations::write_verdicts_at`) or by a take that keeps a put for the faces of an
/// earlier one.
#[cfg(all(wz_prepared_puts, feature = "link-sets", feature = "listen"))]
#[test]
fn a_put_kept_for_a_set_is_forgotten_as_a_link_of_the_set_goes_and_comes() {
    use wz_capi_port::FilteredPut;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::Held);
        // A peer, whose subscriber stands though the set's Interest never asked it: a router says
        // what it is asked for alone.
        let peer = wz_session_core::WhatAmI::Peer;
        let second = sim.stand_in_announcing(SECOND_AT, 0xc5, peer, CatchAll::Held);
        let (engine, filter) = publisher_on_a_row(&sim, 0, &second);
        let put = |payload: &[u8]| {
            assert_eq!(bare_put(&engine, filter, payload), FilteredPut::Sent(Ok(0)));
        };
        put(b"before");
        assert!(
            engine.prepared_stands(filter),
            "CONTROL: the put is kept while the link stands"
        );
        first.send(super::Command::Close);
        drop(first);
        sim.reads_until(&engine, "the first link to be lost", || {
            engine.faces_up() == 1
        });
        assert!(
            !engine.prepared_stands(filter),
            "seed {seed:#x}: the kept put went with the link it was for"
        );
        put(b"away");

        let first = sim.stand_in(CatchAll::Held);
        sim.steps_with_time(&engine, 10, "the first link to come up again", || {
            engine.faces_up() == 2
        });
        sim.rest(&engine);
        let ready = super::plain_put::prepared(&engine);
        for _ in 0..3 {
            put(b"again");
        }
        assert_eq!(
            super::plain_put::prepared(&engine) - ready,
            2,
            "seed {seed:#x}: the first put after the link came up is decided anew"
        );
        sim.reads_until(&engine, "the first node to receive them", || {
            payloads(&first).len() == 3
        });
        assert_eq!(
            payloads(&first),
            vec![b"again".to_vec(); 3],
            "seed {seed:#x}"
        );
        assert!(
            payloads(&second).is_empty(),
            "seed {seed:#x}: the second node is not of the set"
        );
    });
}

/// The bare puts of a publisher limited to a set reach no node whose link comes up outside it: the
/// first after it came up is decided anew, and it and the ones sent from the plan after it reach the
/// set's node alone. The CONTROL is the publish on every link after them, the one publish the node
/// outside the set receives. Turned red by a kept put that names a face by where it stood, or by a
/// link that comes up and is put among the faces of a kept put.
#[cfg(all(wz_prepared_puts, feature = "link-sets", feature = "listen"))]
#[test]
fn a_put_kept_for_a_set_reaches_no_link_that_comes_up_outside_it() {
    use wz_capi_port::FilteredPut;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::Held);
        let second = sim.stand_in_as(SECOND_AT, 0xc5, CatchAll::Held);
        let (engine, filter) = publisher_on_a_row(&sim, 1, &second);
        assert_eq!(bare_put(&engine, filter, b"set"), FilteredPut::Sent(Ok(0)));
        first.send(super::Command::Close);
        drop(first);
        sim.reads_until(&engine, "the link outside the set to be lost", || {
            engine.faces_up() == 1
        });
        assert_eq!(bare_put(&engine, filter, b"set"), FilteredPut::Sent(Ok(0)));

        let first = sim.stand_in(CatchAll::Held);
        sim.steps_with_time(
            &engine,
            10,
            "the link outside the set to come up again",
            || engine.faces_up() == 2,
        );
        sim.rest(&engine);
        let ready = super::plain_put::prepared(&engine);
        for _ in 0..3 {
            assert_eq!(bare_put(&engine, filter, b"set"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            super::plain_put::prepared(&engine) - ready,
            2,
            "seed {seed:#x}: the first put after the link came up is decided anew"
        );
        engine
            .publish_on_wire_all(
                "demo/pub/p",
                &wz_capi_port::WireKey::literal(),
                b"every",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a session with links publishes");
        sim.reads_until(&engine, "both nodes to receive the last publish", || {
            [&first, &second]
                .iter()
                .all(|node| payloads(node).iter().any(|sample| sample == b"every"))
        });
        assert_eq!(payloads(&first), vec![b"every".to_vec()], "seed {seed:#x}");
        let mut set = vec![b"set".to_vec(); 5];
        set.push(b"every".to_vec());
        assert_eq!(payloads(&second), set, "seed {seed:#x}");
    });
}

/// A bare put of a publisher whose set names no face the session holds is answered as the same put
/// with options is, however many came before it, and reaches no node. The CONTROL is the publish on
/// every link after them, the one publish the router receives. Turned red by a kept put that reads
/// a set of no face as every face, or by one answered otherwise than the put its take decided.
#[cfg(all(feature = "push", feature = "link-sets"))]
#[test]
fn a_bare_put_on_a_set_of_no_face_reaches_nobody_and_is_answered_as_any_put_is() {
    use wz_capi_port::{FilteredPut, FilteredWrite};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let filter = plain_publisher_on_set(&engine, "demo/pub/away", slots([AWAY]));
        router.send(super::Command::DeclareSubscriber(7, "demo/pub/**"));
        sim.reads_until(
            &engine,
            "the router's subscriber to open the filter",
            || !engine.write_filter_active(filter),
        );
        sim.rest(&engine);
        let options = PublishOptions::put().with_locality(Locality::Remote);
        let stated = engine.publish_filtered(filter, b"away", FilteredWrite::Options(&options));
        assert_eq!(stated, FilteredPut::Sent(Ok(0)));
        for _ in 0..3 {
            assert_eq!(bare_put(&engine, filter, b"away"), stated, "seed {seed:#x}");
        }
        engine
            .publish_on_wire_all("demo/pub/every", &WireKey::literal(), b"every", &options)
            .expect("a publish on every link");
        sim.reads_until(&engine, "the router to receive the last publish", || {
            !payloads(&router).is_empty()
        });
        assert_eq!(payloads(&router), vec![b"every".to_vec()], "seed {seed:#x}");
    });
}

/// A publish is handed a leg on the faces its own take reached, whatever a take after it reached
/// before its walk: a publish on a set of no face the session holds is handed none, though the
/// next take, of a publish on every link, reached the dial role's face. The CONTROL is that next
/// take's walk, which hands the dial role's face its leg. Turned red by a walk that reads which
/// faces a take reached off a word of the face's row, which the later take wrote
/// (`Session::faces_reached`, `DirectFace::reached_by`).
#[cfg(all(feature = "link-sets", wz_face_places))]
#[test]
fn a_publish_is_handed_the_faces_its_own_take_reached_whatever_a_later_one_reached() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let away = engine.faces_reached_on(slots([AWAY]));
        let every = engine.faces_reached_on(LinkRestriction::Any);
        assert_eq!(
            engine.legs_of_take(&every),
            1,
            "CONTROL: the take on every link reached the dial role's face"
        );
        assert_eq!(
            engine.legs_of_take(&away),
            0,
            "the take on a port's slot reached no face, and its walk hands out no leg"
        );
    });
}

/// A get on a set asks the dial role's face only when the set names slot 0: on a set of no face
/// the session holds it asks nobody. The CONTROL is the get on slot 0, asked of the router. Turned
/// red by a walk of the faces that reads no set (`FaceWires::up_wires_on`).
#[cfg(all(feature = "link-sets", feature = "query"))]
#[test]
fn a_get_on_a_set_asks_the_dial_roles_face_only_when_its_slot_is_named() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;

        let router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let ask = |links: LinkRestriction| {
            engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/sets/q",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(super::get::remote_get().with_links(links).ask()),
                ),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            )
        };
        assert_eq!(
            ask(slots([AWAY])),
            Ok(0),
            "no face of a port's slot is asked"
        );
        assert_eq!(
            ask(slots([DIALLED])),
            Ok(1),
            "CONTROL: the dial role's face is asked"
        );
        sim.reads_until(&engine, "the router to see the one query", || {
            router.seen(|s| s.queries) == 1
        });
    });
}

/// The faces up are read off the face table once for the gets of a session whose links do not
/// change, whatever set of links each states: the first get, on a set of no face the session holds,
/// reads them and asks nobody, and the gets after it, on the dial role's slot and on every link,
/// find them kept, read none again and ask that face. The CONTROL is the first get's one read.
/// Turned red by a get on a set that walks the face table (`Session::faces_reached`), and by a take
/// that keeps the faces its own reach took in place of the faces up.
#[cfg(all(feature = "link-sets", wz_request_after_take))]
#[test]
fn a_get_on_a_set_reads_the_kept_faces_and_walks_no_face_table() {
    use core::sync::atomic::Ordering::Relaxed;
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::ReplyRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let ask = |links: LinkRestriction| {
            let before = engine.takes.faces_up_reads.load(Relaxed);
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/sets/q",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(super::get::remote_get().with_links(links).ask()),
                ),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            (issued, engine.takes.faces_up_reads.load(Relaxed) - before)
        };
        assert_eq!(
            ask(slots([AWAY])),
            (Ok(0), 1),
            "CONTROL: the first get reads the faces up (seed {seed:#x})"
        );
        assert_eq!(
            ask(slots([DIALLED])),
            (Ok(1), 0),
            "a get on a set asks a face of the kept ones (seed {seed:#x})"
        );
        assert_eq!(
            ask(slots([DIALLED])),
            (Ok(1), 0),
            "and so does the get after it (seed {seed:#x})"
        );
        assert_eq!(
            ask(LinkRestriction::Any),
            (Ok(1), 0),
            "and one on every link (seed {seed:#x})"
        );
    });
}

/// A querier's get goes out on the set its filter's row keeps, the get itself stating none:
/// through a filter declared on a port's slot it asks no face, through one declared on slot 0 the
/// dial role's. The CONTROL is the same get of the session, asked of the router. Turned red by a
/// get through a filter that goes by the links its query states (`Session::issue_order`).
#[cfg(all(feature = "link-sets", feature = "query"))]
#[test]
fn a_queriers_get_goes_on_the_set_its_filters_row_keeps() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::{FilterId, FilterOrder, FilterPlane, ReplyCallback};
        use wz_session_core::link_restriction::EntityLinks;
        use wz_session_core::reply_sink::ReplyRef;

        let router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let filter_on = |links: LinkRestriction| {
            engine
                .declare_write_filter_on_links(
                    FilterOrder {
                        plane: FilterPlane::Queryables {
                            complete_required: false,
                        },
                        keyexpr: "demo/sets/q",
                        wire: &WireKey::literal(),
                        ask: None,
                        destination: Locality::Remote,
                        schema: None,
                    },
                    EntityLinks::of(links),
                )
                .expect("a session that honours a set declares the filter")
                .id
        };
        let ask = |filter: Option<FilterId>| {
            engine.issue_get(
                &wz_capi_port::GetOrder {
                    filter,
                    ..wz_capi_port::GetOrder::plain(
                        "demo/sets/q",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(super::get::remote_get().ask()),
                    )
                },
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            )
        };
        let away = filter_on(slots([AWAY]));
        let dialled = filter_on(slots([DIALLED]));
        assert_eq!(ask(Some(away)), Ok(0), "no face of a port's slot is asked");
        assert_eq!(ask(Some(dialled)), Ok(1), "the dial role's face is asked");
        assert_eq!(
            ask(None),
            Ok(1),
            "CONTROL: a get of the session asks the router"
        );
        sim.reads_until(&engine, "the router to see both queries", || {
            router.seen(|s| s.queries) == 2
        });
    });
}

/// A session opened with `entity-link-restriction` on carries a set where one with it off refuses
/// it (`a_limited_subscriber_is_refused_by_name_and_declares_nothing`), and still refuses a retry,
/// its `publisher-admission-retry` off, and the all-or-none form by name. Turned red by a refusal that reads the build alone and not the
/// session's policy (`Session::refuses_links`).
#[cfg(all(feature = "push", feature = "link-sets"))]
#[test]
fn a_session_whose_policy_admits_a_set_carries_it_and_refuses_the_rest() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = open_on_sets(&sim);
        let remote = || PublishOptions::put().with_locality(Locality::Remote);
        assert!(
            engine
                .declare_entity_on_link_set(
                    "demo/sets/**",
                    WireKey::literal(),
                    one_link(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .is_ok(),
            "a set is carried"
        );
        let retry = AdmissionRetry::new(2, 5_000).expect("a further pass");
        for (stated, named) in [
            (
                remote().with_links(one_link()).with_admission_retry(retry),
                StatementNotHonoured::AdmissionRetry,
            ),
            (remote().with_atomic_tx(), StatementNotHonoured::AtomicTx),
        ] {
            assert_eq!(
                engine.publish_on_wire_all("demo/sets/a", &WireKey::literal(), b"stated", &stated),
                Err(FanoutError::NotHonoured(named))
            );
        }
    });
}

/// The sessions of the simulated world that state sets: a node listening on two ports and the
/// peers behind them, a node that dials and listens, the gets they ask.
#[cfg(all(
    feature = "link-sets",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod world {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{ReplyCallback, SubscriberSink, WireKey};
    use wz_session_core::link_restriction::{LinkRestriction, PeerSlotError, PeerSlotRow};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::reply_sink::ReplyRef;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::get::remote_get;
    use super::super::listen::world_client;
    #[cfg(feature = "push")]
    use super::super::listen::{host, world_listening};
    use super::super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
    use super::super::{client_config, config_zid};
    use super::{sets_policy, slots};
    use crate::CoopConfig;

    /// What each sample heard holds, in the order heard.
    type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

    /// The slots of a node's ports, the port in row `n` of its list the `n`-th.
    const PORTS: core::ops::Range<u8> = wz_session_core::link_restriction::LISTENER_SLOTS;

    /// Two slots a node's table of peers gives, past every slot the build numbers a link by.
    const PEER_A: u8 = wz_session_core::link_restriction::LINK_SLOTS - 1;
    const PEER_B: u8 = wz_session_core::link_restriction::LINK_SLOTS - 2;

    /// A subscriber on `key` of `session`, limited to `links`, and what it has heard.
    fn hearing_on(session: &wz_capi_port::PortEngine, key: &str, links: LinkRestriction) -> Heard {
        let heard = Heard::default();
        let into = heard.clone();
        session
            .declare_entity_on_link_set(
                key,
                WireKey::literal(),
                links,
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the session declares the subscriber on its set");
        heard
    }

    /// What `heard` holds now.
    fn heard(heard: &Heard) -> Vec<Vec<u8>> {
        heard.lock().unwrap().clone()
    }

    /// A node of the world on `at` under [`sets_policy`], dialling `endpoints` and listening on
    /// `ports` ports of `tcp/` the world's stack picks, handed to the world, with the endpoints it
    /// is bound to in the order of its list: the faces the port in row `n` takes are slot `n + 1`.
    fn node(
        sim: &Sim,
        at: std::net::IpAddr,
        zid: u8,
        endpoints: Vec<String>,
        ports: usize,
    ) -> (HandedSession, Vec<String>) {
        node_naming(sim, at, zid, endpoints, ports, &[])
    }

    /// [`node`], handed `peers` as its table of peers before any face comes up.
    fn node_naming(
        sim: &Sim,
        at: std::net::IpAddr,
        zid: u8,
        endpoints: Vec<String>,
        ports: usize,
        peers: &'static [PeerSlotRow],
    ) -> (HandedSession, Vec<String>) {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                peer_slots: Some(crate::SessionPeerSlots(peers)),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
            .dial(endpoints)
            .listen((0..ports).map(|_| format!("tcp/{at}:0")));
        let engine = sim
            .open_ip_keyed(at, config, sets_policy(), crate::OpenKeyIds::none())
            .expect("the session opens");
        let bound = crate::tests::listened(&engine);
        assert_eq!(bound.len(), ports, "each port of the list is bound");
        (sim.hand(engine), bound)
    }

    /// `peer` puts `payload` on `key` limited to `links`, remote only.
    fn put_on(peer: &wz_capi_port::PortEngine, key: &str, payload: &[u8], links: LinkRestriction) {
        peer.publish_on_wire_all(
            key,
            &WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_links(links),
        )
        .expect("a put the links carry");
    }

    /// A publish limited to the slot of a node's second port reaches the peer that port took and
    /// not the one its first port took. The CONTROL is the publish on every link, sent after it,
    /// which both peers hear: the first peer would have heard the limited one before it. Run
    /// under each seed of `SEEDS`. Turned red by a fan-out that reads no set, or a face numbered by
    /// its place among the faces rather than by its port's row (`link_sets::taken`).
    #[test]
    #[cfg(feature = "push")]
    fn a_publish_on_one_ports_slot_reaches_the_peer_behind_that_port_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, ports) = node(&sim, SESSION_HOST, 0xa1, Vec::new(), 2);
            let first = world_client(&sim, &ports[0], 3, 0xc1);
            let second = world_client(&sim, &ports[1], 4, 0xc2);
            sim.turns_until("the node to hold both faces", || listener.faces_up() == 2);
            let heard_first = hearing_on(&*first, "demo/w/**", LinkRestriction::Any);
            let heard_second = hearing_on(&*second, "demo/w/**", LinkRestriction::Any);
            sim.turns_to_rest();
            put_on(&*listener, "demo/w/p", b"second", slots([PORTS.start + 1]));
            put_on(&*listener, "demo/w/p", b"every", LinkRestriction::Any);
            sim.turns_until("both peers to hear the publish on every link", || {
                heard(&heard_first).len() == 1 && heard(&heard_second).len() == 2
            });
            sim.turns_to_rest();
            assert_eq!(heard(&heard_first), [b"every".to_vec()]);
            assert_eq!(
                heard(&heard_second),
                [b"second".to_vec(), b"every".to_vec()]
            );
        });
    }

    /// The row that gives the node of `config_zid(byte)` the slot `slot`, leaked for the session.
    fn named(byte: u8, slot: u8) -> &'static [PeerSlotRow] {
        let mut row = PeerSlotRow {
            zid_len: 4,
            slot,
            ..PeerSlotRow::default()
        };
        row.zid[..4].copy_from_slice(&[byte; 4]);
        Box::leak(Box::new([row]))
    }

    /// Two peers one port of a node took, one of them named by the node's table of peers: a
    /// subscriber limited to the named peer's slot hears that peer and not the other, and one
    /// limited to the port's slot hears both, which is the CONTROL. Run under each seed of
    /// `SEEDS`. Turned red by a face not named by its peer as it comes up (`bring_up_with`), or
    /// an admission that reads the slot of the face's making alone (`RowLinks::admits`).
    #[test]
    #[cfg(feature = "push")]
    fn a_subscriber_on_a_peers_slot_hears_that_peer_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, ports) =
                node_naming(&sim, SESSION_HOST, 0xa1, Vec::new(), 1, named(0xc1, PEER_A));
            let first = world_client(&sim, &ports[0], 3, 0xc1);
            let second = world_client(&sim, &ports[0], 4, 0xc2);
            sim.turns_until("the node to hold both faces", || listener.faces_up() == 2);
            let peer = hearing_on(&*listener, "demo/n/**", slots([PEER_A]));
            let port = hearing_on(&*listener, "demo/n/**", slots([PORTS.start]));
            sim.turns_to_rest();
            put_on(&*first, "demo/n/x", b"named", LinkRestriction::Any);
            put_on(&*second, "demo/n/x", b"other", LinkRestriction::Any);
            sim.turns_until("the subscriber on the port's slot to hear both", || {
                heard(&port).len() == 2
            });
            sim.turns_to_rest();
            assert_eq!(heard(&peer), [b"named".to_vec()]);
        });
    }

    /// An open whose table of peers gives a slot the session numbers a link of its own by is
    /// refused, and one that names a node twice: the slot of the one port, the same node by two
    /// rows. A slot past the ports is the CONTROL, and so is the first connect row's of a session
    /// that dials none. Turned red by a judge that misses the session's own numbering, or by an open
    /// that reads no table.
    #[test]
    fn a_table_naming_a_slot_of_the_session_or_a_node_twice_is_refused() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let refused = |peers: &'static [PeerSlotRow]| {
                let config = client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        peer_slots: Some(crate::SessionPeerSlots(peers)),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa2),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{SESSION_HOST}:0")]);
                sim.open_ip_keyed(
                    SESSION_HOST,
                    config,
                    sets_policy(),
                    crate::OpenKeyIds::none(),
                )
                .err()
            };
            assert_eq!(
                refused(named(0xc1, PORTS.start)),
                Some(crate::OpenError::PeerSlots(PeerSlotError::SlotTaken(
                    PORTS.start
                )))
            );
            let twice: &'static [PeerSlotRow] =
                Box::leak(Box::new([named(0xc1, PEER_A)[0], named(0xc1, PEER_B)[0]]));
            assert_eq!(
                refused(twice),
                Some(crate::OpenError::PeerSlots(PeerSlotError::ZidTwice))
            );
            assert_eq!(
                refused(named(0xc1, PORTS.start + 1)),
                None,
                "CONTROL: past the port"
            );
            assert_eq!(
                refused(named(0xc1, super::DIALLED)),
                None,
                "a session that dials no row numbers no connect row"
            );
        });
    }

    /// A subscriber limited to the dial role's slot hears what the node it dialled publishes and
    /// not what the peer its port took publishes. The CONTROL is the subscriber on every link,
    /// which hears both. Run under each seed of `SEEDS`. Turned red by a receive that hands a
    /// row a sample from a face its set does not admit (`PinnedFanOut::through`).
    #[test]
    #[cfg(feature = "push")]
    fn a_subscriber_on_the_dialled_slot_hears_that_link_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (dialled, dialled_at) = world_listening(&sim, |_| {});
            let (node, ports) = node(&sim, host(5), 0xa5, vec![dialled_at], 1);
            let taker = world_client(&sim, &ports[0], 6, 0xc6);
            sim.turns_until(
                "the node to hold its dialled face and the one it took",
                || node.faces_up() == 2,
            );
            let limited = hearing_on(&*node, "demo/d/**", slots([super::DIALLED]));
            let every = hearing_on(&*node, "demo/d/**", LinkRestriction::Any);
            sim.turns_to_rest();
            put_on(&*dialled, "demo/d/x", b"dialled", LinkRestriction::Any);
            put_on(&*taker, "demo/d/x", b"taken", LinkRestriction::Any);
            sim.turns_until("the subscriber on every link to hear both", || {
                heard(&every).len() == 2
            });
            sim.turns_to_rest();
            assert_eq!(heard(&limited), [b"dialled".to_vec()]);
        });
    }

    /// A get limited to the slot of a node's first port asks the peer that port took alone: one
    /// leg, and that peer's answer alone. The CONTROL is the same get on every link, two legs
    /// and both answers. Run under each seed of `SEEDS`. Turned red by a walk of the faces that
    /// reads no set (`FaceWires::up_wires_on`).
    #[test]
    fn a_get_on_one_ports_slot_asks_the_peer_behind_that_port_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, ports) = node(&sim, SESSION_HOST, 0xa1, Vec::new(), 2);
            let first = world_client(&sim, &ports[0], 3, 0xc1);
            let second = world_client(&sim, &ports[1], 4, 0xc2);
            sim.turns_until("the node to hold both faces", || listener.faces_up() == 2);
            for (peer, key, text) in [
                (&first, "demo/q/first", &b"a-first"[..]),
                (&second, "demo/q/second", &b"a-second"[..]),
            ] {
                peer.declare_entity_on_wire(
                    "demo/q/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(peer.holder(), move |_query, out| {
                            out.send(wz_session_core::query_sink::AnswerParts::keyed(key, text))
                                .expect("a reply on a key under the query's");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            }
            sim.turns_to_rest();
            let ask = |links: LinkRestriction| {
                let replies = Arc::new(Mutex::new(Vec::<String>::new()));
                let ended = Arc::new(Mutex::new(false));
                struct End(Arc<Mutex<bool>>);
                impl Drop for End {
                    fn drop(&mut self) {
                        *self.0.lock().unwrap() = true;
                    }
                }
                let end = End(ended.clone());
                let into = replies.clone();
                let issued = listener.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        "demo/q/*",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(remote_get().with_links(links).ask()),
                    ),
                    None,
                    ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                        let _held = &end;
                        into.lock().unwrap().push(view.keyexpr.to_owned());
                    }),
                );
                sim.turns_until("the get to end", || *ended.lock().unwrap());
                let mut answers = replies.lock().unwrap().clone();
                answers.sort();
                (issued, answers)
            };
            assert_eq!(
                ask(slots([PORTS.start])),
                (Ok(1), vec!["demo/q/first".to_owned()]),
                "one leg, to the peer the first port took"
            );
            assert_eq!(
                ask(LinkRestriction::Any),
                (
                    Ok(2),
                    vec!["demo/q/first".to_owned(), "demo/q/second".to_owned()]
                ),
                "CONTROL: a leg for each face"
            );
        });
    }
    /// A subscriber on `session`'s `key` whose set is read by the rule `links` states, and what it
    /// has heard.
    #[cfg(feature = "entity-link-rules")]
    fn hearing_by(
        session: &wz_capi_port::PortEngine,
        key: &str,
        links: wz_session_core::link_restriction::EntityLinks,
    ) -> Heard {
        let heard = Heard::default();
        let into = heard.clone();
        session
            .declare_entity_on_links(
                key,
                WireKey::literal(),
                links,
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the session declares the subscriber by its rule");
        heard
    }

    /// The rule of `bits`, for a subscriber.
    #[cfg(feature = "entity-link-rules")]
    fn rule(bits: u8) -> wz_session_core::link_restriction::LinkRule {
        wz_session_core::link_restriction::LinkRule::of_bits(bits, true).expect("a rule")
    }

    /// What `heard` holds now, in byte order: peers heard through several faces arrive in no
    /// order the test fixes.
    #[cfg(feature = "entity-link-rules")]
    fn heard_sorted(heard: &Heard) -> Vec<Vec<u8>> {
        let mut heard = self::heard(heard);
        heard.sort();
        heard
    }

    /// The table of a node of two ports: the peer `0xc1` is `PEER_A` and `0xc3` `PEER_B`.
    #[cfg(feature = "entity-link-rules")]
    fn two_named() -> &'static [PeerSlotRow] {
        Box::leak(Box::new([named(0xc1, PEER_A)[0], named(0xc3, PEER_B)[0]]))
    }

    /// Three peers: `0xc1` (`PEER_A`) and `0xc2` (no row) on the first port, and `0xc3`
    /// (`PEER_B`) on the second. Under the two conditions a set of the first port and `PEER_B`
    /// hears the unregistered peer on that port alone, one of the port and `PEER_A` that keeps
    /// registered peers alone hears `0xc1` alone, and one of the port and no peer hears both
    /// peers of the port. The CONTROL is the set of the first port and `PEER_B` with no rule,
    /// which hears all three, each by one of its names. Run under each seed of `SEEDS`. Turned red
    /// by a face of a node no row names left unnamed (`link_sets::named_by_peer`), the two axes not
    /// split at the declaration (`EngineHalf::entity_links`), or either arm of
    /// `RowLinks::admits_both`.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_rule_of_two_conditions_hears_the_chosen_and_unregistered_peers_of_its_links() {
        use wz_session_core::link_restriction::{EntityLinks, LinkRule};
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, ports) =
                node_naming(&sim, SESSION_HOST, 0xa1, Vec::new(), 2, two_named());
            let first = world_client(&sim, &ports[0], 3, 0xc1);
            let second = world_client(&sim, &ports[0], 4, 0xc2);
            let third = world_client(&sim, &ports[1], 5, 0xc3);
            sim.turns_until("the node to hold three faces", || listener.faces_up() == 3);
            let both = LinkRule::PATH_AND_PEERS;
            let either = hearing_on(&*listener, "demo/r/**", slots([PORTS.start, PEER_B]));
            let chosen = hearing_by(
                &*listener,
                "demo/r/**",
                EntityLinks::ruled(slots([PORTS.start, PEER_B]), rule(both)),
            );
            let registered = hearing_by(
                &*listener,
                "demo/r/**",
                EntityLinks::ruled(
                    slots([PORTS.start, PEER_A]),
                    rule(both | LinkRule::REGISTERED_ONLY),
                ),
            );
            let open = hearing_by(
                &*listener,
                "demo/r/**",
                EntityLinks::ruled(slots([PORTS.start]), rule(both)),
            );
            sim.turns_to_rest();
            put_on(&*first, "demo/r/x", b"c1", LinkRestriction::Any);
            put_on(&*second, "demo/r/x", b"c2", LinkRestriction::Any);
            put_on(&*third, "demo/r/x", b"c3", LinkRestriction::Any);
            sim.turns_until("the subscriber with no rule to hear all three", || {
                heard(&either).len() == 3
            });
            sim.turns_to_rest();
            assert_eq!(heard(&chosen), [b"c2".to_vec()], "the unregistered peer");
            assert_eq!(heard(&registered), [b"c1".to_vec()], "the chosen peer");
            assert_eq!(heard_sorted(&open), [b"c1".to_vec(), b"c2".to_vec()]);
        });
    }

    /// The peers of [`a_rule_of_two_conditions_hears_the_chosen_and_unregistered_peers_of_its_links`],
    /// each with a queryable on a key of its own: a get on the first port and `PEER_B` under the two
    /// conditions asks the unregistered peer of that port alone, one leg and its answer. The
    /// CONTROL is the same get with no rule, a leg for each face. Run under each seed of `SEEDS`.
    /// Turned red by a get that reads its set with no rule (`Session::ruled_legs`).
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_get_by_a_rule_of_two_conditions_asks_the_faces_it_admits() {
        use wz_session_core::link_restriction::LinkRule;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, ports) =
                node_naming(&sim, SESSION_HOST, 0xa1, Vec::new(), 2, two_named());
            let first = world_client(&sim, &ports[0], 3, 0xc1);
            let second = world_client(&sim, &ports[0], 4, 0xc2);
            let third = world_client(&sim, &ports[1], 5, 0xc3);
            sim.turns_until("the node to hold three faces", || listener.faces_up() == 3);
            for (peer, key) in [
                (&first, "demo/g/c1"),
                (&second, "demo/g/c2"),
                (&third, "demo/g/c3"),
            ] {
                peer.declare_entity_on_wire(
                    "demo/g/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(peer.holder(), move |_query, out| {
                            out.send(wz_session_core::query_sink::AnswerParts::keyed(key, b"a"))
                                .expect("a reply on a key under the query's");
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
            }
            sim.turns_to_rest();
            let ask = |rule: LinkRule| {
                let replies = Arc::new(Mutex::new(Vec::<String>::new()));
                let ended = Arc::new(Mutex::new(false));
                struct End(Arc<Mutex<bool>>);
                impl Drop for End {
                    fn drop(&mut self) {
                        *self.0.lock().unwrap() = true;
                    }
                }
                let end = End(ended.clone());
                let into = replies.clone();
                let query = remote_get()
                    .with_links(slots([PORTS.start, PEER_B]))
                    .with_link_rule(rule);
                let issued = listener.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        "demo/g/*",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(query.ask()),
                    ),
                    None,
                    ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                        let _held = &end;
                        into.lock().unwrap().push(view.keyexpr.to_owned());
                    }),
                );
                sim.turns_until("the get to end", || *ended.lock().unwrap());
                let mut answers = replies.lock().unwrap().clone();
                answers.sort();
                (issued, answers)
            };
            assert_eq!(
                ask(LinkRule::of_bits(LinkRule::PATH_AND_PEERS, false).expect("a rule")),
                (Ok(1), vec!["demo/g/c2".to_owned()]),
                "one leg, to the unregistered peer of the first port"
            );
            assert_eq!(
                ask(LinkRule::EITHER),
                (
                    Ok(3),
                    vec![
                        "demo/g/c1".to_owned(),
                        "demo/g/c2".to_owned(),
                        "demo/g/c3".to_owned()
                    ]
                ),
                "CONTROL: with no rule, a leg for each face"
            );
        });
    }
}

/// A liveliness subscriber whose set is read by a rule is refused by name on a session that honours
/// sets, and the router is asked nothing for it; the CONTROL is its set with no rule, whose Interest
/// alone the router sees. Turned red by a rule let through to its row
/// (`RowAsk::refuses_rule_of`), or an Interest sent before the refusal.
#[cfg(all(feature = "entity-link-rules", feature = "liveliness"))]
#[test]
fn a_liveliness_subscriber_by_a_rule_is_refused_by_name_and_asks_nothing() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::link_restriction::{EntityLinks, LinkRule};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let before = router.seen(|s| s.interests);
        let declared = |links: EntityLinks| {
            engine
                .declare_entity_on_links(
                    "demo/alive/**",
                    WireKey::literal(),
                    links,
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(
                        false,
                        LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                    ),
                )
                .map(|declared| declared.id)
        };
        let both = LinkRule::PATH_AND_PEERS;
        for bits in [both, both | LinkRule::REGISTERED_ONLY, LinkRule::HEAR_ALL] {
            let rule = LinkRule::of_bits(bits, true).expect("a rule");
            assert_eq!(
                declared(EntityLinks::ruled(slots([DIALLED]), rule)).err(),
                Some(Refusal::NotHonoured(StatementNotHonoured::Links)),
                "{rule:?}"
            );
        }
        let plain = declared(EntityLinks::of(slots([DIALLED])));
        assert!(plain.is_ok(), "CONTROL: its set with no rule: {plain:?}");
        // Told after every Interest above over the one link: once seen, so were they.
        let (_, fence) = subscriber_on(&*engine, "demo/fence", LinkRestriction::Any);
        sim.reads_until(&engine, "the router to see the fence", || {
            router.seen(|s| s.subscribers.contains(&fence))
        });
        assert_eq!(
            router.seen(|s| s.interests),
            before + 1,
            "the refused ones asked nothing"
        );
    });
}

/// A subscriber on a port's slot that hears every link is not declared to the dial role's face, slot 0,
/// which its set does not name, and hears what the router pushes through it; the same set with no
/// rule is not declared there either and hears it not (the CONTROL), and the subscriber on every
/// link is declared and hears it, the fence of both. Turned red by a receive that reads
/// `RowLinks::admits` for a row that hears every link (`row_reaches_asked`), or a declaration
/// that reads `RowLinks::hears`.
#[cfg(feature = "entity-link-rules")]
#[test]
fn a_subscriber_that_hears_every_link_is_declared_to_its_set_alone() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_session_core::link_restriction::{EntityLinks, LinkRule};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        let counted = |links: EntityLinks| {
            let heard = Arc::new(AtomicUsize::new(0));
            let into = heard.clone();
            let declared = engine
                .declare_entity_on_links(
                    "demo/hear/**",
                    WireKey::literal(),
                    links,
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            into.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the session declares the subscriber by its rule");
            let id = engine
                .entity_id_of(declared.id)
                .expect("a declared subscriber has an id");
            (heard, u64::from(id))
        };
        let rule = LinkRule::of_bits(LinkRule::HEAR_ALL, true).expect("a subscriber's rule");
        let (all, _) = counted(EntityLinks::ruled(slots([AWAY]), rule));
        let (plain, _) = counted(EntityLinks::of(slots([AWAY])));
        let (every, every_id) = counted(EntityLinks::ANY);
        sim.reads_until(
            &engine,
            "the router to see the subscriber on every link",
            || router.seen(|s| s.subscribers.contains(&every_id)),
        );
        assert_eq!(
            router.seen(|s| s.subscribers.clone()),
            vec![every_id],
            "neither subscriber on a port's slot is declared to the dial role's face"
        );
        router.send(super::Command::Push("demo/hear/x", b"p"));
        sim.reads_until(
            &engine,
            "the subscriber on every link to hear the push",
            || every.load(Ordering::SeqCst) == 1,
        );
        assert_eq!(all.load(Ordering::SeqCst), 1, "it hears every link");
        assert_eq!(
            plain.load(Ordering::SeqCst),
            0,
            "CONTROL: the same set with no rule hears it not"
        );
    });
}

/// A session of the simulated world that listens on two ports under [`sets_policy`], stepped by the
/// test or handed to the world, which turns it as a read task of its own would.
#[cfg(all(feature = "link-sets", feature = "push", feature = "listen"))]
enum TwoPorts {
    Stepped(crate::EngineHold<IpEngine>),
    Handed(super::sim::HandedSession),
}

#[cfg(all(feature = "link-sets", feature = "push", feature = "listen"))]
impl TwoPorts {
    /// Where the port of row `row` listens.
    fn port(row: u16) -> core::net::SocketAddr {
        core::net::SocketAddr::new(super::sim::SESSION_HOST, 7450 + row)
    }

    fn open(sim: &Sim, handed: bool) -> Self {
        let engine = sim.open_ip_under(
            super::client_config()
                .with(|config| crate::CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .listen(vec![
                    format!("tcp/{}", Self::port(0)),
                    format!("tcp/{}", Self::port(1)),
                ]),
            sets_policy(),
        );
        if handed {
            Self::Handed(sim.hand(engine))
        } else {
            Self::Stepped(engine)
        }
    }

    fn engine(&self) -> &IpEngine {
        match self {
            Self::Stepped(engine) => engine,
            Self::Handed(engine) => engine,
        }
    }

    fn until(&self, sim: &Sim, what: &str, done: impl FnMut() -> bool) {
        match self {
            Self::Stepped(engine) => sim.steps_until(engine, 0, what, done),
            Self::Handed(_) => sim.turns_until(what, done),
        }
    }

    fn rest(&self, sim: &Sim) {
        match self {
            Self::Stepped(engine) => sim.rest(engine),
            Self::Handed(_) => sim.turns_to_rest(),
        }
    }

    /// The node `zid`, on a host of its own, which dials the port of row `row`, its link up.
    fn node(&self, sim: &Sim, row: u16, zid: u8) -> super::sim::StandIn {
        let up = self.engine().faces_up();
        let host = core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, zid));
        let node =
            sim.tcp_stand_in_dialling(host, Self::port(row), zid, wz_session_core::WhatAmI::Peer);
        self.until(sim, "the node's link", || {
            self.engine().faces_up() == up + 1
        });
        node
    }

    /// A subscriber on `key` that states `links`: its row, the id its declaration names and
    /// what it has heard.
    fn hearing(
        &self,
        key: &str,
        links: wz_session_core::link_restriction::EntityLinks,
    ) -> (
        wz_capi_port::EntityRow,
        u64,
        std::sync::Arc<wz_host_sync::Mutex<Vec<Vec<u8>>>>,
    ) {
        let heard = std::sync::Arc::new(wz_host_sync::Mutex::new(Vec::new()));
        let into = heard.clone();
        let row = self
            .engine()
            .declare_entity_on_links(
                key,
                WireKey::literal(),
                links,
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the session declares the subscriber")
            .id;
        let id = self
            .engine()
            .entity_id_of(row)
            .expect("a declared subscriber has an id");
        (row, u64::from(id), heard)
    }
}

/// Two subscribers on one key, each on the port of its own link: each is declared to the node
/// behind its port alone and hears that node alone, and the first's retraction, told to the first
/// node alone, leaves the second declared and hearing. Turned red by a declaration shared by the
/// entities of a key whatever their sets, or a receive that reads the set of one for both.
#[cfg(all(feature = "link-sets", feature = "push", feature = "listen"))]
#[test]
fn two_subscribers_on_one_key_stand_each_on_its_own_link() {
    each_seed(|seed| {
        for handed in [false, true] {
            let what = format!("seed {seed:#x}, handed {handed}");
            let sim = Sim::new(seed);
            let session = TwoPorts::open(&sim, handed);
            let nodes = [session.node(&sim, 0, 0x21), session.node(&sim, 1, 0x22)];
            let on = |slot| session.hearing("demo/one", slots([slot]).into());
            let (first, first_id, first_heard) = on(AWAY);
            let (_, second_id, second_heard) = on(AWAY + 1);
            session.rest(&sim);
            let told = |node: &super::sim::StandIn| node.seen(|s| s.subscribers.clone());
            assert_eq!(told(&nodes[0]), [first_id], "{what}");
            assert_eq!(told(&nodes[1]), [second_id], "{what}");
            nodes[0].push("demo/one", b"a");
            nodes[1].push("demo/one", b"b");
            session.rest(&sim);
            assert_eq!(*first_heard.lock(), [b"a"], "{what}");
            assert_eq!(*second_heard.lock(), [b"b"], "{what}");
            session.engine().undeclare_entity(first);
            nodes[0].push("demo/one", b"a");
            nodes[1].push("demo/one", b"b");
            session.rest(&sim);
            let gone = |node: &super::sim::StandIn| node.seen(|s| s.undeclared_subscribers.clone());
            assert_eq!(gone(&nodes[0]), [first_id], "{what}");
            assert!(gone(&nodes[1]).is_empty(), "{what}: the second stands");
            assert_eq!(*first_heard.lock(), [b"a"], "{what}: retracted");
            assert_eq!(*second_heard.lock(), [b"b", b"b"], "{what}");
        }
    });
}

/// A subscriber that states every link is declared to each link that comes up after it and hears
/// it, whatever set a table names for it: the port its table's set names and the one it does not.
/// The CONTROL is the subscriber that states nothing, which takes the table's set and stands on
/// the port of the set alone. Turned red by an `EntityLinks::with_set` that reads no rule, or a
/// row that keeps the rule's bit as a mark of its own (`RowLinks::ruled`).
#[cfg(all(feature = "entity-link-rules", feature = "push", feature = "listen"))]
#[test]
fn a_subscriber_on_every_link_stands_on_the_links_that_come_later() {
    use wz_session_core::link_restriction::{EntityLinks, LinkRule};
    each_seed(|seed| {
        for handed in [false, true] {
            let what = format!("seed {seed:#x}, handed {handed}");
            let sim = Sim::new(seed);
            let session = TwoPorts::open(&sim, handed);
            let rule = LinkRule::of_bits(LinkRule::EVERY_LINK, false).expect("a rule");
            let named = slots([AWAY]);
            let every = EntityLinks::ruled(LinkRestriction::Any, rule).with_set(named);
            let (_, every_id, every_heard) = session.hearing("demo/late", every);
            let (_, set_id, set_heard) =
                session.hearing("demo/late", EntityLinks::ANY.with_set(named));
            let outside = session.node(&sim, 1, 0x22);
            let inside = session.node(&sim, 0, 0x21);
            session.rest(&sim);
            assert_eq!(
                outside.seen(|s| s.subscribers.clone()),
                [every_id],
                "{what}: the port the set does not name"
            );
            let mut told = inside.seen(|s| s.subscribers.clone());
            told.sort_unstable();
            let mut both = [every_id, set_id];
            both.sort_unstable();
            assert_eq!(told, both, "{what}: the port the set names");
            outside.push("demo/late", b"out");
            session.rest(&sim);
            inside.push("demo/late", b"in");
            session.rest(&sim);
            assert_eq!(
                *every_heard.lock(),
                [b"out".to_vec(), b"in".to_vec()],
                "{what}"
            );
            assert_eq!(*set_heard.lock(), [b"in"], "CONTROL: {what}");
        }
    });
}

/// The all-or-none form and a stated retry are carried by a build that takes faces on its ports
/// whichever form its locks take: its faces' send places apart (where the face's locks are made,
/// a build that joins a peer's second link to its face among them), or the session's lock their
/// one place (an image without the faces' locks, a build they are withheld from, a build of one
/// thread). Turned red by a build script that ties either to the faces' places apart
/// (`wz_face_places`).
#[test]
fn a_listening_build_carries_the_all_or_none_form_and_a_retry_in_either_form_of_its_locks() {
    assert_eq!(
        crate::CARRIES_ATOMIC_TX,
        cfg!(all(feature = "atomic-tx", feature = "listen"))
    );
    assert_eq!(
        crate::CARRIES_ADMISSION_RETRY,
        cfg!(all(feature = "admission-retry", feature = "listen"))
    );
}

/// A publish that states a set of links on a session whose policy is off, a retry or the
/// all-or-none form is refused by name and sends nothing; the same publish stating none of them
/// reaches the router, and is the only one that does.
#[test]
#[cfg(feature = "push")]
fn a_stated_publish_is_refused_by_name_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());

        let remote = || PublishOptions::put().with_locality(Locality::Remote);
        let retry = AdmissionRetry::new(2, 5_000).expect("a further pass");
        for (stated, named) in [
            (remote().with_links(one_link()), StatementNotHonoured::Links),
            (
                remote().with_admission_retry(retry),
                StatementNotHonoured::AdmissionRetry,
            ),
            (remote().with_atomic_tx(), StatementNotHonoured::AtomicTx),
        ] {
            assert_eq!(
                engine.publish_on_wire_all("demo/links/a", &WireKey::literal(), b"stated", &stated),
                Err(FanoutError::NotHonoured(named))
            );
        }
        engine
            .publish_on_wire_all(
                "demo/links/a",
                &WireKey::literal(),
                b"plain",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a publish that states no set is sent");
        sim.reads_until(&engine, "the router to receive the plain put", || {
            router.seen(|s| s.samples.iter().any(|(_, v)| v == b"plain"))
        });
        assert_eq!(
            router.seen(|s| s.samples.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()),
            vec![b"plain".to_vec()],
            "the limited publish went out on no link"
        );
    });
}

/// A subscriber limited to a link on a session whose policy is off is refused by name and nothing
/// is declared; the same one stating no set is declared to the router.
#[test]
fn a_limited_subscriber_is_refused_by_name_and_declares_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let sink = || SubscriberSink::shared(|_: &SampleRef<'_>| {});

        let declares_before = router.seen(|s| s.declares);
        assert_eq!(
            engine.declare_entity_on_link_set(
                "demo/links/**",
                WireKey::literal(),
                one_link(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink(),)
            ),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links))
        );
        let taken = engine.declare_entity_on_link_set(
            "demo/links/**",
            WireKey::literal(),
            LinkRestriction::Any,
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink()),
        );
        assert!(taken.is_ok(), "no set is never refused: {taken:?}");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
    });
}

/// A get limited to a link on a session whose policy is off, or addressed to one node where the
/// build asks no get of one node, is refused by that statement, and its callback is never called.
/// A build with `get-to-peer` asks a get addressed to a node, and a target is a zid by its type,
/// so there only the set is refused.
#[cfg(feature = "query")]
#[test]
fn a_stated_get_is_refused_by_name_and_asks_no_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::ReplyCallback;
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::reply_sink::ReplyRef;

        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());

        let addressed = (!cfg!(feature = "get-to-peer")).then(|| {
            (
                QueryOptions::default().with_target_peer([0xc3]),
                StatementNotHonoured::TargetPeer,
            )
        });
        let called = std::sync::Arc::new(core::sync::atomic::AtomicUsize::new(0));
        for (stated, named) in core::iter::once((
            QueryOptions::default().with_links(one_link()),
            StatementNotHonoured::Links,
        ))
        .chain(addressed)
        {
            assert_eq!(
                engine.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        "demo/links/q",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(stated.ask())
                    ),
                    None,
                    {
                        let into = std::sync::Arc::clone(&called);
                        ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                            into.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                        })
                    }
                ),
                Err(Refusal::NotHonoured(named))
            );
        }
        // The same set stated by the order rather than by the query's own options.
        let every = QueryOptions::default();
        let wire = WireKey::literal();
        let order = wz_capi_port::GetOrder {
            links: one_link(),
            ..wz_capi_port::GetOrder::plain(
                "demo/links/q",
                &wire,
                wz_capi_port::GetOf::Query(every.ask()),
            )
        };
        let into = std::sync::Arc::clone(&called);
        assert_eq!(
            engine.issue_get(
                &order,
                None,
                ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                    into.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                })
            ),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links)),
            "the order's own set"
        );
        assert_eq!(
            called.load(core::sync::atomic::Ordering::SeqCst),
            0,
            "no reply reached a get that states something"
        );
        assert_eq!(
            std::sync::Arc::strong_count(&called),
            1,
            "each refused get let its callback go in the call"
        );
    });
}

/// A liveliness token on a set is told to the dial role's face only when the set names slot 0, and so
/// is it in the replay to the face that comes up again; its retraction is told only where the token
/// was, and where it stands is read by the slot of each link its peer was told it on: none while no
/// face is up, and none of a token the set keeps off every face. A session that tells itself its own
/// tokens tells its subscriber each, whatever its set. The CONTROL is the token on every link, told,
/// replayed and retracted on the face. Turned red by a declaration, a replay or a retraction told to
/// a face its set does not admit (`OwedWalk`'s face), or a state that reads the face past the set
/// (`Session::token_state_in`).
#[cfg(all(feature = "link-sets", feature = "liveliness"))]
#[test]
fn a_token_on_a_set_is_told_replayed_and_retracted_on_the_faces_of_its_set() {
    use wz_capi_port::TokenState;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip_under(
            sim.config().with(|config| crate::CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                #[cfg(feature = "liveliness-to-self")]
                liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
                ..config
            }),
            sets_policy(),
        );
        let own = std::sync::Arc::new(wz_host_sync::Mutex::new(Vec::new()));
        let into = own.clone();
        engine
            .declare_entity_on_link_set(
                "demo/sets/**",
                WireKey::literal(),
                slots([AWAY]),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    wz_capi_port::LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        into.lock().push(sample.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the session declares the subscriber on its set");
        let token = |key: &str, links| {
            let row = engine
                .declare_entity_on_link_set(
                    key,
                    WireKey::literal(),
                    links,
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the session declares the token on its set")
                .id;
            let id = engine
                .entity_id_of(row)
                .expect("a declared token has an id");
            (row, (u64::from(id), key.to_owned()))
        };
        let (away, _) = token("demo/sets/away", slots([AWAY]));
        let (dialled_row, dialled) = token("demo/sets/dialled", slots([DIALLED]));
        let (every_row, every) = token("demo/sets/every", LinkRestriction::Any);
        let told = vec![dialled.clone(), every.clone()];
        sim.reads_until(
            &engine,
            "the router to hold the token on every link",
            || router.seen(|s| s.tokens.contains(&every)),
        );
        assert_eq!(
            router.seen(|s| s.tokens.clone()),
            told,
            "the token on a port's slot is not told to the dial role's face"
        );
        let on_the_face = Some(TokenState {
            told: 1 << DIALLED,
            ..TokenState::default()
        });
        let state = |row| engine.token_state(row);
        assert_eq!(state(dialled_row), on_the_face);
        assert_eq!(state(every_row), on_the_face);
        assert_eq!(state(away), Some(TokenState::default()), "told on no link");
        let own_told: &[&str] = if cfg!(feature = "liveliness-to-self") {
            &["demo/sets/away", "demo/sets/dialled", "demo/sets/every"]
        } else {
            &[]
        };
        assert_eq!(*own.lock(), own_told, "whatever the set of the token");

        router.send(super::Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        assert_eq!(
            state(every_row),
            Some(TokenState::default()),
            "no face is up"
        );
        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(
            &engine,
            10,
            "the replay to tell the token on every link",
            || router.seen(|s| s.tokens.contains(&every)),
        );
        assert_eq!(
            router.seen(|s| s.tokens.clone()),
            told,
            "the replay to the face that came up again tells the tokens of its slot alone"
        );

        engine.undeclare_entity(away);
        engine.undeclare_entity(every_row);
        sim.reads_until(
            &engine,
            "the router to see the retraction of every link's",
            || router.seen(|s| s.tokens == [dialled.clone()]),
        );
        assert_eq!(state(every_row), None, "a retracted token stands nowhere");
        let own_gone: &[&str] = if cfg!(feature = "liveliness-to-self") {
            &["demo/sets/away", "demo/sets/every"]
        } else {
            &[]
        };
        assert_eq!(own.lock()[own_told.len()..], *own_gone, "and its going");
        #[cfg(all(feature = "listen", feature = "interest-answer"))]
        assert_eq!(
            router.seen(|s| s.undeclared_tokens.clone()),
            [every.0],
            "the token the face was never told of is not retracted on it"
        );
    });
}

/// A liveliness subscriber on a set asks the dial role's face for its tokens only when the set names
/// slot 0, and so does its replay to the face that comes up again. The CONTROL is the subscriber on
/// every link, which asks after the others and is asked for again. Turned red by an Interest told to
/// a face its set does not admit (`OwedWalk`'s face), whose Interest the router is sent first.
#[cfg(all(feature = "link-sets", feature = "liveliness"))]
#[test]
fn a_liveliness_subscriber_on_a_set_asks_the_faces_of_its_set_alone() {
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        sim.rest(&engine);
        let before = router.seen(|s| s.interest_ids.clone());
        for (key, links) in [
            ("demo/live/away", slots([AWAY])),
            ("demo/live/dialled", slots([DIALLED])),
            ("demo/live/every", LinkRestriction::Any),
        ] {
            engine
                .declare_entity_on_link_set(
                    key,
                    WireKey::literal(),
                    links,
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(
                        false,
                        wz_capi_port::LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                    ),
                )
                .expect("the session declares the subscriber on its set");
        }
        sim.rest(&engine);
        let asked = router.seen(|s| s.interest_ids.clone());
        assert_eq!(
            asked.len(),
            before.len() + 2,
            "the subscriber on a port's slot asks the dial role's face nothing"
        );

        router.send(super::Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the replay to ask for every link's", || {
            router.seen(|s| s.interest_ids.len() >= asked.len())
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interest_ids.clone()),
            asked,
            "the face that came up again is asked for the subscribers of its slot alone"
        );
    });
}

/// A key two nodes say is told gone to each liveliness subscriber once, as the last of the nodes it
/// hears ends: to one of every link, and one of a set that names both nodes' links, as the second
/// ends, and to one limited to the link of the first as that ends, whatever the other link says.
/// The two nodes are behind links the session dialled to two endpoints, one it dialled and one it
/// took off its port, in both orders, two taken off one port, whose one slot either names, and two
/// taken off two ports; they end one after the other and in one step. The CONTROLs are the faces
/// up and the token of each node as it is said, told to the subscribers that hear its link. Turned
/// red by a loss that asks the links of the lost one's slot alone, one that asks every link whatever
/// the subscriber hears (`KeyHolders::reach`), or one that passes over a node whose retraction is
/// owed (`still_said`). Run under each seed of `SEEDS`, the clock standing still: no link ends by
/// a lease.
#[cfg(all(feature = "link-sets", feature = "liveliness", feature = "listen"))]
#[test]
fn a_key_two_nodes_say_goes_for_each_subscriber_with_the_last_link_it_hears() {
    use super::sim::{StandIn, SESSION_HOST, STAND_IN_AT};
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::declare::liveliness_sample::{
        LivelinessSample,
        LivelinessSampleKind::{self, Delete, Put},
    };
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::WhatAmI;

    const KEY: &str = "demo/links/node";
    /// The link a node is behind: the one to the endpoint of this row the session dials, or one
    /// this port of the session took.
    #[derive(Clone, Copy, Debug)]
    enum Behind {
        Dialled(usize),
        Taken(usize),
    }
    use Behind::{Dialled, Taken};
    type Told = std::sync::Arc<wz_host_sync::Mutex<Vec<LivelinessSampleKind>>>;
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    let second_at = SocketAddr::new(host(3), 7447);
    let port = |row: u16| SocketAddr::new(SESSION_HOST, 7450 + row);
    let slot_of = |behind: Behind| {
        match behind {
            Dialled(row) => LinkSlot::dial(row),
            Taken(row) => LinkSlot::listener(row),
        }
        .expect("a row of the build")
        .get()
    };
    let hearing = |engine: &wz_capi_port::PortEngine, links: LinkRestriction| -> Told {
        let told = Told::default();
        let into = told.clone();
        engine
            .declare_entity_on_link_set(
                KEY,
                WireKey::literal(),
                links,
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    wz_capi_port::LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        into.lock().push(sample.kind);
                    }),
                ),
            )
            .expect("the session declares the subscriber on its set");
        told
    };
    let taken = |told: &Told| core::mem::take(&mut *told.lock());
    each_seed(|seed| {
        for (first, second) in [
            (Dialled(0), Dialled(1)),
            (Dialled(0), Taken(0)),
            (Taken(0), Dialled(0)),
            (Taken(0), Taken(0)),
            (Taken(0), Taken(1)),
        ] {
            for together in [false, true] {
                let what = format!("seed {seed:#x}: {first:?}, {second:?}, together {together}");
                let sim = Sim::new(seed);
                let mut dialled = [
                    Some(sim.stand_in_as(STAND_IN_AT, 0xc4, CatchAll::None)),
                    Some(sim.stand_in_as(second_at, 0xc5, CatchAll::None)),
                ];
                let engine = sim.open_ip_under(
                    sim.config()
                        .with(|config| crate::CoopConfig {
                            whatami: WhatAmI::Peer,
                            redial_ms: core::num::NonZeroU64::new(50),
                            open_timeout_ms: 300,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            dial_set: crate::DialSet::Every,
                            ..asks
                        })
                        .dial(vec![
                            format!("udp/{STAND_IN_AT}"),
                            format!("udp/{second_at}"),
                        ])
                        .listen(vec![format!("tcp/{}", port(0)), format!("tcp/{}", port(1))]),
                    sets_policy(),
                );
                let mut up = 2;
                sim.steps_until(&engine, 0, "both endpoints' faces", || {
                    engine.faces_up() == up
                });
                let mut node = |behind: Behind, last: u8| -> StandIn {
                    match behind {
                        Dialled(row) => dialled[row].take().expect("one node a row"),
                        Taken(row) => {
                            let to = port(u16::try_from(row).unwrap());
                            let node =
                                sim.tcp_stand_in_dialling(host(last), to, last, WhatAmI::Peer);
                            up += 1;
                            sim.steps_until(&engine, 0, "the taken link's face", || {
                                engine.faces_up() == up
                            });
                            node
                        }
                    }
                };
                let nodes = [node(first, 0x21), node(second, 0x22)];
                sim.rest(&engine);
                assert_eq!(engine.faces_up(), up, "CONTROL: {what}: a face a link");
                let (one, other) = (slot_of(first), slot_of(second));
                let every = hearing(&*engine, LinkRestriction::Any);
                let both = hearing(&*engine, LinkRestriction::only([one, other]).unwrap());
                let ones = hearing(&*engine, slots([one]));
                sim.rest(&engine);
                let apart = one != other;
                for (nth, node) in nodes.iter().enumerate() {
                    node.send(super::Command::DeclareToken(4, KEY));
                    sim.rest(&engine);
                    let heard = if nth == 1 && apart { vec![] } else { vec![Put] };
                    assert_eq!(taken(&every), [Put], "CONTROL: {what}: token {nth}");
                    assert_eq!(taken(&both), [Put], "CONTROL: {what}: token {nth}");
                    assert_eq!(taken(&ones), heard, "CONTROL: {what}: token {nth}");
                }
                let [first_node, second_node] = &nodes;
                first_node.send(super::Command::Close);
                if !together {
                    sim.steps_until(&engine, 0, "the first link's end", || {
                        engine.faces_up() == up - 1
                    });
                    sim.rest(&engine);
                    assert_eq!(taken(&every), [], "{what}: the second node says it");
                    assert_eq!(taken(&both), [], "{what}: the second node says it");
                    let gone = if apart { vec![Delete] } else { vec![] };
                    assert_eq!(taken(&ones), gone, "{what}: by its own links");
                }
                second_node.send(super::Command::Close);
                sim.steps_until(&engine, 0, "both links' end", || {
                    engine.faces_up() == up - 2
                });
                sim.rest(&engine);
                assert_eq!(taken(&every), [Delete], "{what}: no link says it");
                assert_eq!(taken(&both), [Delete], "{what}: no link says it");
                let gone = if apart && !together {
                    vec![]
                } else {
                    vec![Delete]
                };
                assert_eq!(taken(&ones), gone, "{what}: by its own links, the last");
            }
        }
    });
}

/// A token one node says over two links to it, one the session dialled and one it took off its
/// port, is told alive once and gone once to each liveliness subscriber that hears either link,
/// whichever link brings the word first: a second link's word of it tells a subscriber of that link
/// alone, a history reads it once, the node's word that takes it back tells every subscriber of
/// either link at once, and what the other link brings of it then, its own word or its end, tells
/// none. A link that ends with the token said over the other tells the subscriber of that link
/// alone. The CONTROLs are the two faces up, a token under the same id on another key, told for
/// itself, and the token told again as the node declares it anew. Turned red by a word of one link
/// told with no look at the node's other link (`said_by_node`), a word that takes it back told to the
/// rows of its own link alone (`PinnedFanOut::along`), the row of the other link told gone as it goes
/// (`RowSaid::TAKEN_BACK`), or a history that reads each link's row (`read_before`). Run under each
/// seed of `SEEDS`, the clock standing still.
#[cfg(all(feature = "link-sets", feature = "liveliness", feature = "listen"))]
#[test]
fn a_token_a_node_says_over_two_links_is_told_alive_once_and_gone_once() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::Command::{Close, DeclareToken, UndeclareToken};
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::declare::liveliness_sample::{
        LivelinessSample,
        LivelinessSampleKind::{self, Delete, Put},
    };
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::WhatAmI;

    const KEY: &str = "demo/links/twice";
    const OTHER: &str = "demo/links/other";
    const NODE: u8 = 0x31;
    type Told = std::sync::Arc<wz_host_sync::Mutex<Vec<(LivelinessSampleKind, String)>>>;
    let port = SocketAddr::new(SESSION_HOST, 7450);
    let slot = |slot: Option<LinkSlot>| slot.expect("a row of the build").get();
    let of_link = [slot(LinkSlot::dial(0)), slot(LinkSlot::listener(0))];
    let hearing = |engine: &wz_capi_port::PortEngine, links: LinkRestriction, history| -> Told {
        let told = Told::default();
        let into = told.clone();
        engine
            .declare_entity_on_link_set(
                "demo/links/*",
                WireKey::literal(),
                links,
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    history,
                    wz_capi_port::LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        into.lock().push((sample.kind, sample.keyexpr.to_owned()));
                    }),
                ),
            )
            .expect("the session declares the subscriber on its set");
        told
    };
    let taken = |told: &Told| -> Vec<LivelinessSampleKind> {
        core::mem::take(&mut *told.lock())
            .into_iter()
            .map(|(kind, key)| {
                assert_eq!(key, KEY);
                kind
            })
            .collect()
    };
    each_seed(|seed| {
        for first in [0, 1] {
            for closes in [false, true] {
                let what = format!("seed {seed:#x}: link {first} first, closes {closes}");
                let sim = Sim::new(seed);
                let dialled = sim.stand_in_as(STAND_IN_AT, NODE, CatchAll::None);
                let engine = sim.open_ip_under(
                    sim.config()
                        .with(|config| crate::CoopConfig {
                            whatami: WhatAmI::Peer,
                            redial_ms: core::num::NonZeroU64::new(50),
                            open_timeout_ms: 300,
                            ..config
                        })
                        .listen(vec![format!("tcp/{port}")]),
                    sets_policy(),
                );
                let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
                let taken_off = sim.tcp_stand_in_dialling(host, port, NODE, WhatAmI::Router);
                sim.steps_until(&engine, 0, "CONTROL: a face for each link", || {
                    engine.faces_up() == 2
                });
                let links = [dialled, taken_off];
                let (one, other) = (&links[first], &links[1 - first]);
                let every = hearing(&*engine, LinkRestriction::Any, false);
                let both = hearing(&*engine, slots(of_link), false);
                let ones = hearing(&*engine, slots([of_link[first]]), false);
                let others = hearing(&*engine, slots([of_link[1 - first]]), false);
                sim.rest(&engine);
                let heard = |of: [&[LivelinessSampleKind]; 4], step: &str| {
                    for (at, (told, of)) in
                        [&every, &both, &ones, &others].iter().zip(of).enumerate()
                    {
                        assert_eq!(taken(told), of, "{what}: {step}: subscriber {at}");
                    }
                };

                one.send(DeclareToken(4, KEY));
                sim.rest(&engine);
                heard([&[Put], &[Put], &[Put], &[]], "the first word");
                other.send(DeclareToken(4, KEY));
                sim.rest(&engine);
                heard([&[], &[], &[], &[Put]], "the word over the other link");
                let late = hearing(&*engine, LinkRestriction::Any, true);
                let lates = hearing(&*engine, slots([of_link[1 - first]]), true);
                sim.rest(&engine);
                assert_eq!(taken(&late), [Put], "{what}: a history reads it once");
                assert_eq!(taken(&lates), [Put], "{what}: by the link it hears");

                if closes {
                    one.send(Close);
                    sim.steps_until(&engine, 0, "the first link's end", || {
                        engine.faces_up() == 1
                    });
                    sim.rest(&engine);
                    heard([&[], &[], &[Delete], &[]], "a link's end");
                    other.send(UndeclareToken(4));
                    sim.rest(&engine);
                    heard(
                        [&[Delete], &[Delete], &[], &[Delete]],
                        "taken back over the last",
                    );
                    continue;
                }
                one.send(UndeclareToken(4));
                sim.rest(&engine);
                let gone: &[LivelinessSampleKind] = &[Delete];
                heard([gone; 4], "taken back");
                assert_eq!(taken(&late), gone, "{what}: taken back");
                assert_eq!(taken(&lates), gone, "{what}: taken back");
                let after = hearing(&*engine, LinkRestriction::Any, true);
                sim.rest(&engine);
                assert_eq!(taken(&after), [], "{what}: no history of one taken back");
                one.send(DeclareToken(5, OTHER));
                sim.rest(&engine);
                for told in [&every, &both, &ones] {
                    let told = core::mem::take(&mut *told.lock());
                    assert_eq!(told, [(Put, OTHER.to_owned())], "CONTROL: {what}");
                }
                one.send(DeclareToken(4, KEY));
                sim.rest(&engine);
                heard([&[Put], &[Put], &[Put], &[]], "CONTROL: declared anew");
                other.send(UndeclareToken(4));
                sim.rest(&engine);
                heard([&[]; 4], "the other link's word of what was told");
                one.send(UndeclareToken(4));
                sim.rest(&engine);
                heard([gone, gone, gone, &[]], "taken back anew");
            }
        }
    });
}

/// A link that ends with a token its node took back over another link of it tells no subscriber: the
/// token was told gone as it was taken back. The CONTROL is the other token of the link, which goes
/// with it. Turned red by the end of a link that retracts a row its node took back
/// (`unbind_lowest`). Run under each seed of `SEEDS`, the clock standing still.
#[cfg(all(feature = "link-sets", feature = "liveliness", feature = "listen"))]
#[test]
fn a_link_that_ends_tells_nothing_of_a_token_its_node_took_back_over_another() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::Command::{Close, DeclareToken, UndeclareToken};
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::declare::liveliness_sample::{
        LivelinessSample,
        LivelinessSampleKind::{self, Delete, Put},
    };
    use wz_session_core::WhatAmI;

    const KEY: &str = "demo/links/back";
    const OWN: &str = "demo/links/own";
    const NODE: u8 = 0x32;
    let port = SocketAddr::new(SESSION_HOST, 7450);
    each_seed(|seed| {
        for first in [0, 1] {
            let what = format!("seed {seed:#x}: link {first} first");
            let sim = Sim::new(seed);
            let dialled = sim.stand_in_as(STAND_IN_AT, NODE, CatchAll::None);
            let engine = sim.open_ip_under(
                sim.config()
                    .with(|config| crate::CoopConfig {
                        whatami: WhatAmI::Peer,
                        redial_ms: core::num::NonZeroU64::new(50),
                        open_timeout_ms: 300,
                        ..config
                    })
                    .listen(vec![format!("tcp/{port}")]),
                sets_policy(),
            );
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
            let taken_off = sim.tcp_stand_in_dialling(host, port, NODE, WhatAmI::Router);
            sim.steps_until(&engine, 0, "CONTROL: a face for each link", || {
                engine.faces_up() == 2
            });
            let links = [dialled, taken_off];
            let (one, other) = (&links[first], &links[1 - first]);
            let told = std::sync::Arc::new(wz_host_sync::Mutex::new(Vec::new()));
            let into = told.clone();
            engine
                .declare_entity_on_link_set(
                    "demo/links/*",
                    WireKey::literal(),
                    LinkRestriction::Any,
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(
                        false,
                        wz_capi_port::LivelinessSink::shared(
                            move |sample: LivelinessSample<'_>| {
                                into.lock().push((sample.kind, sample.keyexpr.to_owned()));
                            },
                        ),
                    ),
                )
                .expect("the session declares the subscriber");
            let taken =
                || -> Vec<(LivelinessSampleKind, String)> { core::mem::take(&mut *told.lock()) };
            sim.rest(&engine);
            other.send(DeclareToken(4, KEY));
            other.send(DeclareToken(5, OWN));
            one.send(DeclareToken(4, KEY));
            sim.rest(&engine);
            let alive = [(Put, KEY.to_owned()), (Put, OWN.to_owned())];
            let mut heard = taken();
            heard.sort_by(|(_, a), (_, b)| a.cmp(b));
            assert_eq!(heard, alive, "CONTROL: {what}: each once");
            one.send(UndeclareToken(4));
            sim.rest(&engine);
            assert_eq!(taken(), [(Delete, KEY.to_owned())], "{what}: taken back");
            other.send(Close);
            sim.steps_until(&engine, 0, "the other link's end", || {
                engine.faces_up() == 1
            });
            sim.rest(&engine);
            assert_eq!(
                taken(),
                [(Delete, OWN.to_owned())],
                "CONTROL: {what}: its own alone"
            );
        }
    });
}

/// A liveliness subscriber limited to a peer's own slot is told that peer's key gone however the
/// peer goes: by its word, and with its link, dialled by the session or taken off its port; and one
/// limited to the slots of two peers that say one key is told it gone once, as both links end in
/// one step. The CONTROLs are the token of each peer as it is said, told to the subscribers of
/// its slot alone. Turned red by a peer's name taken off its link before the tokens the link lost
/// are told gone (`lose_face_link`). Run under each seed of `SEEDS`, the clock standing still.
#[cfg(all(feature = "link-sets", feature = "liveliness", feature = "listen"))]
#[test]
fn a_subscriber_on_a_peers_slot_is_told_the_peers_key_gone_with_its_link() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::declare::liveliness_sample::{
        LivelinessSample,
        LivelinessSampleKind::{self, Delete, Put},
    };
    use wz_session_core::link_restriction::{PeerSlotRow, LINK_SLOTS};
    use wz_session_core::WhatAmI;

    const KEY: &str = "demo/peers/node";
    const DIALLED_PEER: u8 = 0x21;
    const TAKEN_PEER: u8 = 0x22;
    const SLOT_OF_DIALLED: u8 = LINK_SLOTS - 1;
    const SLOT_OF_TAKEN: u8 = LINK_SLOTS - 2;
    type Told = std::sync::Arc<wz_host_sync::Mutex<Vec<LivelinessSampleKind>>>;
    let named = |byte: u8, slot: u8| {
        let mut row = PeerSlotRow {
            zid_len: 4,
            slot,
            ..PeerSlotRow::default()
        };
        row.zid[..4].copy_from_slice(&[byte; 4]);
        row
    };
    let rows: &'static [PeerSlotRow] = Box::leak(Box::new([
        named(DIALLED_PEER, SLOT_OF_DIALLED),
        named(TAKEN_PEER, SLOT_OF_TAKEN),
    ]));
    let port = SocketAddr::new(SESSION_HOST, 7450);
    let taken = |told: &Told| core::mem::take(&mut *told.lock());
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let dialled = sim.stand_in_as(STAND_IN_AT, DIALLED_PEER, CatchAll::None);
        let engine = sim.open_ip_under(
            sim.config()
                .with(|config| crate::CoopConfig {
                    whatami: WhatAmI::Peer,
                    peer_slots: Some(crate::SessionPeerSlots(rows)),
                    redial_ms: core::num::NonZeroU64::new(50),
                    open_timeout_ms: 300,
                    ..config
                })
                .dial(vec![format!("udp/{STAND_IN_AT}")])
                .listen(vec![format!("tcp/{port}")]),
            sets_policy(),
        );
        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
        let accepted = sim.tcp_stand_in_dialling(host, port, TAKEN_PEER, WhatAmI::Peer);
        sim.steps_until(&engine, 0, "both peers' faces", || engine.faces_up() == 2);
        sim.rest(&engine);
        let hearing = |links: LinkRestriction| -> Told {
            let told = Told::default();
            let into = told.clone();
            engine
                .declare_entity_on_link_set(
                    KEY,
                    WireKey::literal(),
                    links,
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(
                        false,
                        wz_capi_port::LivelinessSink::shared(
                            move |sample: LivelinessSample<'_>| {
                                into.lock().push(sample.kind);
                            },
                        ),
                    ),
                )
                .expect("the session declares the subscriber on its set");
            told
        };
        let of_dialled = hearing(slots([SLOT_OF_DIALLED]));
        let of_taken = hearing(slots([SLOT_OF_TAKEN]));
        let of_both = hearing(slots([SLOT_OF_DIALLED, SLOT_OF_TAKEN]));
        sim.rest(&engine);
        let heard = |what: &str, dialled: &[_], taken_off: &[_], both: &[_]| {
            assert_eq!(taken(&of_dialled), dialled, "seed {seed:#x}: {what}");
            assert_eq!(taken(&of_taken), taken_off, "seed {seed:#x}: {what}");
            assert_eq!(taken(&of_both), both, "seed {seed:#x}: {what}");
        };
        dialled.send(super::Command::DeclareToken(4, KEY));
        sim.rest(&engine);
        heard("CONTROL: the dialled peer's token", &[Put], &[], &[Put]);
        dialled.send(super::Command::UndeclareToken(4));
        sim.rest(&engine);
        heard("the dialled peer's word", &[Delete], &[], &[Delete]);
        dialled.send(super::Command::DeclareToken(5, KEY));
        sim.rest(&engine);
        heard("CONTROL: the token again", &[Put], &[], &[Put]);
        accepted.send(super::Command::DeclareToken(4, KEY));
        sim.rest(&engine);
        heard("CONTROL: the taken peer's token", &[], &[Put], &[Put]);
        dialled.send(super::Command::Close);
        accepted.send(super::Command::Close);
        sim.steps_until(&engine, 0, "both links' end", || engine.faces_up() == 0);
        sim.rest(&engine);
        heard("both links ended", &[Delete], &[Delete], &[Delete]);
    });
}

/// A liveliness get on a set asks the dial role's face only when the set names slot 0. The CONTROL
/// is the get on slot 0 and the one on every link, each asked of the router. Turned red by a walk
/// of the faces that reads no set (`FaceWires::up_wires_on`), or an order whose set is dropped.
#[cfg(all(feature = "link-sets", feature = "liveliness-get"))]
#[test]
fn a_liveliness_get_on_a_set_asks_the_dial_roles_face_only_when_its_slot_is_named() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_on_sets(&sim);
        sim.rest(&engine);
        let before = router.seen(|s| s.interests);
        let ask = |links: LinkRestriction| {
            engine.issue_get(
                &wz_capi_port::GetOrder {
                    links,
                    ..wz_capi_port::GetOrder::plain(
                        "demo/sets/**",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::tokens(0),
                    )
                },
                None,
                wz_capi_port::ReplyCallback::shared(
                    |_: &wz_session_core::reply_sink::ReplyRef<'_>| {},
                ),
            )
        };
        assert_eq!(
            ask(slots([AWAY])),
            Ok(0),
            "no face of a port's slot is asked"
        );
        assert_eq!(
            ask(slots([DIALLED])),
            Ok(1),
            "CONTROL: the dial role's face"
        );
        assert_eq!(ask(LinkRestriction::Any), Ok(1), "CONTROL: every link");
        sim.reads_until(&engine, "the router to be asked by the two gets", || {
            router.seen(|s| s.interests >= before + 2)
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.interests), before + 2);
    });
}

/// A liveliness token limited to a link on a session whose policy is off is refused by name; the
/// token stating no set is declared.
#[cfg(feature = "liveliness")]
#[test]
fn a_limited_liveliness_token_is_refused_by_name() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());

        assert_eq!(
            engine
                .declare_entity_on_link_set(
                    "demo/links/token",
                    WireKey::literal(),
                    one_link(),
                    None,
                    wz_capi_port::ListenerAsk::token(())
                )
                .map(|declared| declared.id),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links))
        );
        let taken = engine
            .declare_entity_on_link_set(
                "demo/links/token",
                WireKey::literal(),
                LinkRestriction::Any,
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .map(|declared| declared.id);
        assert!(taken.is_ok(), "no set is never refused: {taken:?}");
    });
}

/// A liveliness get limited to a link on a session whose policy is off is refused by name, and its
/// callback is never called.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_limited_liveliness_get_is_refused_by_name() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;

        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());

        let called = std::sync::Arc::new(core::sync::atomic::AtomicUsize::new(0));
        let into = std::sync::Arc::clone(&called);
        assert_eq!(
            engine.issue_get(
                &wz_capi_port::GetOrder {
                    links: one_link(),
                    ..wz_capi_port::GetOrder::plain(
                        "demo/links/**",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::tokens(0),
                    )
                },
                None,
                ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                    into.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                })
            ),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links))
        );
        assert_eq!(
            called.load(core::sync::atomic::Ordering::SeqCst),
            0,
            "no reply reached a limited liveliness get"
        );
    });
}
