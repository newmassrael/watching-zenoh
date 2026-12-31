// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's closed key set as its open resolved its `key-set` policy: the catalogue the ABI
//! holds for it once it is prepared (`Prepared::hold_key_set`) is the gate every local declaration
//! is asked of from there on, a closed session holding none admits no key, and an open one admits
//! every key whatever it holds. The keys are synthetic.

use wz_capi_port::{DeclareRefusal, OwnPrefix, PortCallbacks, Refusal, SubscriberSink};
use wz_session_core::key_catalogue::{EntityId, EntityKind, EntityRow, KeyCatalogue, KeyId};
use wz_session_core::key_gate::Refusal as KeyRefusal;
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{KeySet, SessionPolicy};
use wz_session_core::session_tables::own_key::{KeyStated, RowAsk};
use wz_session_core::session_tables::{ListenerAsk, Plane};
use wz_session_core::sink::SampleRef;

use super::sim::{SetClock, Sim, SimEngine, SimLinks};
use crate::engine::BuiltCallback;
use crate::EngineHold;
use crate::{OpenKeyIds, OpenUntil, Prepared, Session};

// Two keys, "lab/ks/out" and "lab/ks/pub", sorted by bytes ('o' before 'p'): a publisher on the
// second, and no entity on the first, a key of the set all the same.
const TEXT: &str = "lab/ks/outlab/ks/pub";
const ENDS: [u32; 2] = [10, 20];
const ENTITIES: [EntityRow; 1] =
    [EntityRow::new(EntityKind::Publisher, KeyId::new(1)).on_link_set(3)];
// A key's cells are publisher, subscriber, queryable, querier, token; the publisher selects
// key 1 alone.
const OFFSETS: [u32; 11] = [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1];
const MEMBERS: [EntityId; 1] = [EntityId::new(0)];
const CATALOGUE: KeyCatalogue<'static> =
    match KeyCatalogue::try_new(TEXT, &ENDS, &OFFSETS, &MEMBERS, &ENTITIES) {
        Ok(table) => table,
        Err(_) => panic!("the test catalogue is a table"),
    };

/// A session of `sim` under `key_set`, prepared and holding `held`, its engine not made.
fn prepared(
    sim: &Sim,
    key_set: KeySet,
    held: Option<KeyCatalogue<'static>>,
) -> Prepared<SimLinks, SetClock> {
    prepared_from(sim, sim.config(), key_set, held)
}

/// [`prepared`], of what `config` states.
fn prepared_from(
    sim: &Sim,
    config: super::Stated,
    key_set: KeySet,
    held: Option<KeyCatalogue<'static>>,
) -> Prepared<SimLinks, SetClock> {
    use crate::open_source::OpenSource;
    let mut policy: SessionPolicy = crate::engine::resolve_policy(&config);
    policy
        .select_key_set(key_set)
        .expect("a host build allows both values");
    let storage = crate::arena::OpenStorage {
        memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
        plan: crate::arena::PlanFrom::config(),
    };
    config
        .open_with(|input| {
            Session::prepare_at(
                crate::MadeLinks(sim.links()),
                sim.clock(),
                sim.entropy(),
                input.written_at(&mut core::mem::MaybeUninit::uninit()),
                &policy,
                OpenKeyIds::none(),
                storage,
            )
        })
        .map(|mut prepared| {
            if let Some(catalogue) = held {
                prepared.hold_key_set(catalogue);
            }
            prepared
        })
        .expect("the session is prepared")
}

/// [`prepared`], its engine made and its links taken as far as its first dial: nothing of a peer is
/// needed to ask its gate.
fn opened(
    sim: &Sim,
    key_set: KeySet,
    held: Option<KeyCatalogue<'static>>,
) -> EngineHold<SimEngine> {
    let engine = prepared(sim, key_set, held).build().engine;
    Session::open_assembled_until(engine, OpenUntil::DialBegun).expect("the session opens")
}

/// What `declare` answers a declaration of `kind`, handed what it states of its key and of its row.
fn declared_by<T>(
    kind: EntityKind,
    declare: impl FnOnce(
        KeyStated,
        RowAsk<'static, '_, BuiltCallback<PortCallbacks>>,
    ) -> Result<T, DeclareRefusal>,
) -> Result<(), Refusal> {
    let declared = if kind == EntityKind::Subscriber {
        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        let mut order = Some(ListenerAsk::subscriber(Locality::Any, sink));
        let ask = RowAsk::Listener(&mut order);
        declare(super::own_key(OwnPrefix::Whole, None), ask)
    } else {
        let plane = if kind == EntityKind::Querier {
            Plane::Queryables {
                complete_required: false,
            }
        } else {
            Plane::Subscribers
        };
        let mut ask = super::publisher_ask(super::levels_to(Locality::Remote), false);
        ask.plane = plane;
        declare(super::filter_key(None), RowAsk::WriteFilter(&mut ask))
    };
    declared.map(drop).map_err(crate::engine::declined)
}

/// What the session answers a local declaration of `kind` on `key`, which its gate is asked of.
fn asked(engine: &SimEngine, key: &'static str, kind: EntityKind) -> Result<(), Refusal> {
    declared_by(kind, |stated, ask| {
        engine.declare_row(key, stated, EntityLinks::ANY, ask)
    })
}

/// A closed session that holds a catalogue admits a declaration in a role the catalogue declares
/// on its key, refuses a key outside it as outside and a role it does not declare as that role,
/// and keeps the first catalogue it was handed. Turned red by an open that installs no gate
/// (`Prepared::hold_key_set`), a gate over the build's policy in place of the session's, or a
/// second catalogue that replaces the first.
#[test]
fn a_closed_session_asks_the_catalogue_it_held_before_its_open() {
    let sim = Sim::new(1);
    let engine = opened(&sim, KeySet::Closed, Some(CATALOGUE));
    assert_eq!(asked(&engine, "lab/ks/pub", EntityKind::Publisher), Ok(()));
    assert_eq!(
        asked(&engine, "lab/ks/out", EntityKind::Publisher),
        Err(Refusal::KeyRoleUndeclared),
        "a key of the set no entity is declared on"
    );
    assert_eq!(
        asked(&engine, "lab/ks/other", EntityKind::Subscriber),
        Err(Refusal::KeyOutsideSet)
    );
    assert_eq!(
        asked(&engine, "lab/ks/pub", EntityKind::Subscriber),
        Err(Refusal::KeyRoleUndeclared)
    );
}

/// A closed session handed no catalogue admits no key, and an open one admits every key, the
/// catalogue it holds asked of nothing. Turned red by a closed gate with no catalogue read as
/// open, or an open policy that installs the catalogue it holds.
#[test]
fn a_closed_session_with_no_catalogue_admits_nothing_and_an_open_one_everything() {
    let sim = Sim::new(2);
    let closed = opened(&sim, KeySet::Closed, None);
    assert_eq!(
        asked(&closed, "lab/ks/pub", EntityKind::Publisher),
        Err(Refusal::KeyOutsideSet)
    );
    let open = opened(&sim, KeySet::Open, Some(CATALOGUE));
    assert_eq!(asked(&open, "lab/ks/out", EntityKind::Subscriber), Ok(()));
    #[cfg(feature = "query")]
    assert_eq!(asked(&open, "lab/ks/pub", EntityKind::Querier), Ok(()));
}

/// The number an entity's row names its set of links by is read off the one catalogue the session
/// holds, whatever its `key-set` policy resolved to: the row's of exactly that kind and key, none
/// for a kind or a key no row is of, for a session that holds no catalogue and for one that is
/// closed. Turned red by a number read off a row of another kind or key, or by one read only
/// where the gate is closed (`Session::named_link_set`).
#[test]
fn an_entitys_link_set_is_read_off_the_catalogue_the_session_holds() {
    let sim = Sim::new(3);
    for key_set in [KeySet::Closed, KeySet::Open] {
        let engine = opened(&sim, key_set, Some(CATALOGUE));
        let of = |kind, key| engine.named_link_set(kind, key);
        assert_eq!(of(EntityKind::Publisher, "lab/ks/pub"), Some(3));
        assert_eq!(of(EntityKind::Subscriber, "lab/ks/pub"), None);
        assert_eq!(of(EntityKind::Publisher, "lab/ks/out"), None);
        assert_eq!(of(EntityKind::Publisher, "lab/ks/other"), None);
        Session::close(&engine);
        assert_eq!(
            engine.named_link_set(EntityKind::Publisher, "lab/ks/pub"),
            None
        );
    }
    let none = opened(&sim, KeySet::Closed, None);
    assert_eq!(
        none.named_link_set(EntityKind::Publisher, "lab/ks/pub"),
        None
    );
}

/// A session whose engine is still to be made answers the same number of the same rows, so an
/// entity declared as the session is opened takes the set one declared after takes. Turned red by a
/// prepared session's number read off a row of another kind or key, or off a catalogue only a made
/// engine holds (`Session::named_link_set_prepared`).
#[test]
fn a_prepared_session_reads_an_entitys_link_set_as_the_made_one_does() {
    let sim = Sim::new(4);
    let asked = [
        (EntityKind::Publisher, "lab/ks/pub"),
        (EntityKind::Subscriber, "lab/ks/pub"),
        (EntityKind::Publisher, "lab/ks/out"),
    ];
    for (held, named) in [
        (Some(CATALOGUE), [Some(3), None, None]),
        (None, [None, None, None]),
    ] {
        let session = prepared(&sim, KeySet::Closed, held);
        // SAFETY: the holder is read through by nothing until the engine is made.
        let engine = unsafe { session.first_holder() };
        // SAFETY: the holder of a session prepared and not made, which nothing else reaches.
        let before = asked
            .map(|(kind, key)| unsafe { SimEngine::named_link_set_prepared(&engine, kind, key) });
        // SAFETY: what this session answered, handed once.
        unsafe { session.build_held(&engine) };
        assert_eq!(before, named, "as the session was opened");
        assert_eq!(
            asked.map(|(kind, key)| engine.named_link_set(kind, key)),
            named,
            "CONTROL: of the made session"
        );
    }
}

/// A session asks its gate of what is declared into it while it is prepared, and once its engine is
/// made with its links not opened yet, as it does once they are: a key of the set in the role the set
/// declares, one in a role it does not, a key outside it, and a session that holds no set. Turned red
/// by tables given the session's gate as its links are opened, which take each declaration before.
#[test]
fn a_prepared_session_asks_its_gate_as_an_opened_one_does() {
    let asks = [
        ("lab/ks/pub", EntityKind::Publisher),
        ("lab/ks/out", EntityKind::Publisher),
        ("lab/ks/other", EntityKind::Subscriber),
        ("lab/ks/pub", EntityKind::Subscriber),
    ];
    let sessions = [
        (KeySet::Closed, Some(CATALOGUE)),
        (KeySet::Closed, None),
        (KeySet::Open, Some(CATALOGUE)),
    ];
    for (at, (key_set, held)) in sessions.into_iter().enumerate() {
        let sim = Sim::new(3);
        let open = opened(&sim, key_set, held);
        let answers = asks.map(|(key, kind)| asked(&open, key, kind));
        drop(open);

        let sim = Sim::new(3);
        let session = prepared(&sim, key_set, held);
        // SAFETY: the holder is read through by nothing until the engine is made.
        let engine = unsafe { session.first_holder() };
        let before = asks.map(|(key, kind)| {
            declared_by(kind, |stated, ask| {
                // SAFETY: the session is prepared, its engine not made, and nothing else reaches it.
                unsafe {
                    let rules = SimEngine::prepared_rules(&engine);
                    SimEngine::declare_prepared(&engine, rules, key, stated, EntityLinks::ANY, ask)
                }
            })
        });
        // SAFETY: what this session answered, handed once.
        unsafe { session.build_held(&engine) };
        assert_eq!(before, answers, "session {at}: before its engine is made");
        assert_eq!(
            asks.map(|(key, kind)| asked(&engine, key, kind)),
            answers,
            "session {at}: before its links are opened"
        );
    }
}

/// A refusal crosses the port as one byte in a build with the closed key set as in one without it
/// (`docs/c-abi-architecture.md`, P10): the gate's reasons for a local declaration are causes of
/// that byte beside the statement a call makes, and a reason of a peer, of a key of the set, reads
/// as the role. Turned red by a cause that carries the gate's reason as a field, which a second
/// cause with a field beside `NotHonoured` holds in a byte of its own.
#[test]
fn a_refusal_is_one_byte_with_the_closed_key_set() {
    assert_eq!(core::mem::size_of::<Refusal>(), 1);
    assert_eq!(
        Refusal::from(KeyRefusal::OutsideSet),
        Refusal::KeyOutsideSet
    );
    assert_eq!(
        Refusal::from(KeyRefusal::RoleNotDeclared(EntityKind::Querier)),
        Refusal::KeyRoleUndeclared
    );
    assert_eq!(
        Refusal::from(KeyRefusal::PeerUnknown),
        Refusal::KeyRoleUndeclared
    );
}

/// The filter of a publisher on a key of the set stays closed over a peer whose declarations are all
/// on keys outside it, however many, and opens for one on its key: a closed session keeps no row for
/// a key outside its set, so a table of one place still has it. The CONTROL is the same peer on an
/// open session, whose second declaration finds the place taken and is a match for want of knowing.
/// Turned red by a peer's declaration its session's gate is not asked of.
#[test]
fn a_peers_declaration_outside_the_set_takes_no_place() {
    use super::{CatchAll, Command};
    use wz_session_core::limit_binding::Quota;
    let mut limits = wz_session_core::limits::SessionLimits::defaults();
    // A build whose domain is one value states no lower quota.
    if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
        return;
    }
    super::sim::each_seed(|seed| {
        for (key_set, outside_opens) in [(KeySet::Open, true), (KeySet::Closed, false)] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let mut config = sim.config();
            config.limits = limits;
            let engine = prepared_from(&sim, config, key_set, Some(CATALOGUE))
                .build()
                .engine;
            let engine: EngineHold<SimEngine> =
                Session::open_assembled_until(engine, OpenUntil::LinkUp).expect("it opens");
            super::sim::opened_on(&engine, super::sim::SESSION_HOST);
            let filter = super::plain_put::filter_named(
                &*engine,
                "lab/ks/pub",
                &wz_capi_port::WireKey::literal(),
            );
            router.send(Command::DeclareSubscriber(1, "lab/ks/other"));
            router.send(Command::DeclareSubscriber(2, "lab/ks/more"));
            sim.rest(&engine);
            let opened = !engine.write_filter_active(filter);
            assert_eq!(opened, outside_opens, "{key_set:?}: keys outside the set");
            router.send(Command::DeclareSubscriber(3, "lab/ks/pub"));
            sim.rest(&engine);
            assert!(!engine.write_filter_active(filter), "{key_set:?}: its key");
        }
    });
}
