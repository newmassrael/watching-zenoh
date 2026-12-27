// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's closed key set as its open resolved its `key-set` policy: the catalogue the ABI
//! holds for it before the open (`Prepared::hold_key_set`) is the gate a local declaration is
//! asked of once the open has installed it, a closed session holding none admits no key, and an
//! open one admits every key whatever it holds. The keys are synthetic.

use wz_capi_port::{OwnPrefix, Refusal, SubscriberSink};
use wz_session_core::key_catalogue::{EntityId, EntityKind, EntityRow, KeyCatalogue, KeyId};
use wz_session_core::key_gate::Refusal as KeyRefusal;
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{KeySet, SessionPolicy};
use wz_session_core::session_tables::own_key::{Asking, RowAsk};
use wz_session_core::session_tables::{ListenerAsk, Plane};
use wz_session_core::sink::SampleRef;

use super::sim::{Sim, SimEngine};
use crate::EngineHold;
use crate::{OpenKeyIds, OpenUntil, Session};

// Two keys, "lab/ks/out" and "lab/ks/pub", sorted by bytes ('o' before 'p'): a publisher on the
// second, and no entity on the first, a key of the set all the same.
const TEXT: &str = "lab/ks/outlab/ks/pub";
const ENDS: [u16; 2] = [10, 20];
const ENTITIES: [EntityRow; 1] =
    [EntityRow::new(EntityKind::Publisher, KeyId::new(1)).on_link_set(3)];
// A key's cells are publisher, subscriber, queryable, querier, token; the publisher selects
// key 1 alone.
const OFFSETS: [u16; 11] = [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1];
const MEMBERS: [EntityId; 1] = [EntityId::new(0)];
const CATALOGUE: KeyCatalogue<'static> =
    match KeyCatalogue::try_new(TEXT, &ENDS, &OFFSETS, &MEMBERS, &ENTITIES) {
        Ok(table) => table,
        Err(_) => panic!("the test catalogue is a table"),
    };

/// A session of `sim` under `key_set`, holding `held` before its open, taken as far as its
/// first dial: nothing of a peer is needed to ask its gate.
fn opened(
    sim: &Sim,
    key_set: KeySet,
    held: Option<KeyCatalogue<'static>>,
) -> EngineHold<SimEngine> {
    opened_after(sim, key_set, held, |_| ())
}

/// [`opened`], with `before` handed the session's first holder before its engine is made.
fn opened_after(
    sim: &Sim,
    key_set: KeySet,
    held: Option<KeyCatalogue<'static>>,
    before: impl FnOnce(&EngineHold<SimEngine>),
) -> EngineHold<SimEngine> {
    use crate::open_source::OpenSource;
    let config = sim.config();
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
            // SAFETY: the holder is read through by `before` alone, as a prepared session's is, until
            // the engine is made.
            let engine = unsafe { prepared.first_holder() };
            before(&engine);
            // SAFETY: what this session answered, handed once, by the one thread that has it.
            unsafe { prepared.build_held(&engine) };
            engine
        })
        .and_then(|engine| Session::open_assembled_until(engine, OpenUntil::DialBegun))
        .expect("the session opens")
}

/// What the session answers a local declaration of `kind` on `key`, which its gate is asked of.
fn asked(engine: &SimEngine, key: &str, kind: EntityKind) -> Result<(), Refusal> {
    let every = EntityLinks::ANY;
    let declared = if kind == EntityKind::Subscriber {
        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        let mut order = Some(ListenerAsk::subscriber(Locality::Any, sink));
        let ask = RowAsk::Listener(&mut order);
        engine.declare_row(key, super::own_key(OwnPrefix::Whole, None), every, ask)
    } else {
        let plane = if kind == EntityKind::Querier {
            Plane::Queryables {
                complete_required: false,
            }
        } else {
            Plane::Subscribers
        };
        let ask = RowAsk::WriteFilter {
            plane,
            word: super::levels_to(Locality::Remote).to_bits(),
            timeout_ms: 0,
            node: None,
            aggregate: true,
            asks: Asking::Always,
            schema: None,
            plain: false,
        };
        engine.declare_row(key, super::filter_key(None), every, ask)
    };
    declared.map(|_| ()).map_err(crate::engine::declined)
}

/// A closed session that holds a catalogue admits a declaration in a role the catalogue declares
/// on its key, refuses a key outside it as outside and a role it does not declare as that role,
/// and keeps the first catalogue it was handed. Turned red by an open that installs no gate
/// (`Declarations::install_key_gates`), a gate over the build's policy in place of the session's, or a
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
        let mut before = [Some(u8::MAX); 3];
        let engine = opened_after(&sim, KeySet::Closed, held, |prepared| {
            // SAFETY: the holder of a session prepared and not made, which nothing else reaches.
            before = asked.map(|(kind, key)| unsafe {
                SimEngine::named_link_set_prepared(prepared, kind, key)
            });
        });
        assert_eq!(before, named, "as the session was opened");
        assert_eq!(
            asked.map(|(kind, key)| engine.named_link_set(kind, key)),
            named,
            "CONTROL: of the made session"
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
