// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The declaration listener driven through the C doors (`zext_declare_declaration_listener`,
//! `zext_declaration_listener_drop`): two peers, one that listens and watches and one that
//! dials it and declares.
//!
//! What is held: each watch is told the declaration of its own kind of entity with the key and
//! the declaring peer's zenoh id (with `remote-declaration-watch`; an unknown peer without it),
//! and the undeclaration under the same id; with `declarations-synced-event` each watch is told
//! once per establishment that the peer has sent what it held, and never without it; a dropped
//! watch has run the program's drop and is told nothing more; a refused or closed watch runs the
//! program's drop on its own.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "queryable",
    feature = "liveliness",
    any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ),
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::closures::{
    zext_closure_declaration_event, zext_closure_declaration_event_move,
    zext_owned_closure_declaration_event_t,
};
use wz_capi_pico::decl_watch::{
    zext_declaration_event_t, zext_declaration_listener_drop, zext_declaration_listener_move,
    zext_declaration_listener_options_default, zext_declaration_listener_options_t,
    zext_declare_declaration_listener, zext_owned_declaration_listener_t,
    ZEXT_DECLARATION_DECLARED, ZEXT_DECLARATION_PHASE_INITIAL, ZEXT_DECLARATION_PHASE_LIVE,
    ZEXT_DECLARATION_SYNCED, ZEXT_DECLARATION_UNDECLARED,
};
use wz_capi_pico::entity_kind::{
    zext_entity_kind_t, ZEXT_ENTITY_LIVELINESS_TOKEN, ZEXT_ENTITY_QUERIER, ZEXT_ENTITY_QUERYABLE,
    ZEXT_ENTITY_SUBSCRIBER,
};
use wz_capi_pico::liveliness::{
    z_liveliness_declare_token, z_liveliness_token_move, z_liveliness_undeclare_token,
    z_owned_liveliness_token_t,
};
use wz_capi_pico::result::{ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::zid::z_info_zid;
use wz_capi_pico::{
    z_closure_query, z_closure_query_move, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_declare_queryable, z_declare_subscriber,
    z_loaned_query_t, z_loaned_sample_t, z_owned_config_t, z_owned_queryable_t, z_owned_session_t,
    z_owned_subscriber_t, z_queryable_move, z_session_loan, z_subscriber_move,
    z_undeclare_queryable, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// One event as the callback read it, copied out of the call.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    kind: u8,
    entity: u8,
    id: u64,
    key: Option<String>,
    zid_len: u8,
    zid: [u8; 16],
    phase: u8,
}

/// What a watch's callback and drop write into.
#[derive(Clone, Default)]
struct Log {
    seen: Arc<Mutex<Vec<Seen>>>,
    drops: Arc<AtomicUsize>,
}

impl Log {
    fn events(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn of_kind(&self, kind: u8) -> Vec<Seen> {
        self.events()
            .into_iter()
            .filter(|e| e.kind == kind)
            .collect()
    }

    /// The declaration of `key`, once one has been told.
    fn declared(&self, key: &str) -> Option<Seen> {
        self.of_kind(ZEXT_DECLARATION_DECLARED)
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
    }

    fn undeclared(&self, id: u64) -> Option<Seen> {
        self.of_kind(ZEXT_DECLARATION_UNDECLARED)
            .into_iter()
            .find(|e| e.id == id)
    }

    fn drops(&self) -> usize {
        self.drops.load(Ordering::SeqCst)
    }
}

unsafe extern "C" fn on_event(
    event: *const wz_capi_pico::closures::zext_declaration_event_t,
    context: *mut c_void,
) {
    let log = &*(context as *const Log);
    let event = &*event.cast::<zext_declaration_event_t>();
    // The library states the bytes it filled, which a program built later reads fields under.
    assert_eq!(
        event.struct_size,
        std::mem::size_of::<zext_declaration_event_t>()
    );
    let key = if event.keyexpr.is_null() {
        None
    } else {
        let bytes = std::slice::from_raw_parts(event.keyexpr.cast::<u8>(), event.keyexpr_len);
        Some(String::from_utf8_lossy(bytes).into_owned())
    };
    log.seen.lock().unwrap().push(Seen {
        kind: event.kind,
        entity: event.entity,
        id: event.id,
        key,
        zid_len: event.zid_len,
        zid: event.zid,
        phase: event.phase,
    });
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    let log = Box::from_raw(context as *mut Log);
    log.drops.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}
unsafe extern "C" fn on_query(_query: *const z_loaned_query_t, _context: *mut c_void) {}

/// A context the doors take: the log's handles, boxed for `on_drop` to free.
fn context_of(log: &Log) -> *mut c_void {
    Box::into_raw(Box::new(log.clone())).cast::<c_void>()
}

/// The closure a listener of `log`'s is handed, built through its door as a program builds it.
unsafe fn closure_of(log: &Log) -> zext_owned_closure_declaration_event_t {
    let mut closure: zext_owned_closure_declaration_event_t = std::mem::zeroed();
    assert_eq!(
        zext_closure_declaration_event(
            &mut closure,
            Some(on_event),
            Some(on_drop),
            context_of(log)
        ),
        Z_OK
    );
    closure
}

/// Declare a listener of `entity` on `session` into a fresh handle, narrowed by `options` when
/// given, and the code the door answered.
unsafe fn declared_with(
    session: &z_owned_session_t,
    entity: zext_entity_kind_t,
    options: *const zext_declaration_listener_options_t,
    log: &Log,
) -> (zext_owned_declaration_listener_t, i8) {
    let mut closure = closure_of(log);
    let mut listener: zext_owned_declaration_listener_t = std::mem::zeroed();
    let rc = zext_declare_declaration_listener(
        z_session_loan(session),
        &mut listener,
        entity,
        zext_closure_declaration_event_move(&mut closure),
        options,
    );
    assert!(closure.call.is_none(), "the door took the closure");
    (listener, rc)
}

/// Declare a listener of `entity` on `session` into a fresh handle, and the code the door
/// answered.
unsafe fn watch(
    session: &z_owned_session_t,
    entity: zext_entity_kind_t,
    log: &Log,
) -> (zext_owned_declaration_listener_t, i8) {
    declared_with(session, entity, std::ptr::null(), log)
}

/// Declare a listener of `entity` on `session` narrowed to `key`, through its options.
unsafe fn watch_on(
    session: &z_owned_session_t,
    entity: zext_entity_kind_t,
    key: &CStr,
    log: &Log,
) -> (zext_owned_declaration_listener_t, i8) {
    let view = keyexpr(key);
    let mut options: zext_declaration_listener_options_t = std::mem::zeroed();
    options.struct_size = std::mem::size_of::<zext_declaration_listener_options_t>();
    zext_declaration_listener_options_default(&mut options);
    options.keyexpr = z_view_keyexpr_loan(&view);
    declared_with(session, entity, &options, log)
}

/// Drop the listener `handle`, as a program drops it.
unsafe fn drop_listener(handle: &mut zext_owned_declaration_listener_t) {
    zext_declaration_listener_drop(zext_declaration_listener_move(handle));
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// The watching session of `world`, which listens on the streams.
unsafe fn open_watcher(world: &World, streams: &Arc<Streams>) -> Node {
    streams.open_listening(world, &mut config())
}

/// A peer of `world` that dials the watcher and listens on `port` of the streams, so that it
/// ends what it replays to the watcher with the end of its initial declarations: zenoh-pico's peer
/// pushes nothing to its first transport, which a peer that only dials has
/// (`InitialFinal::BESIDE_THE_FIRST_TRANSPORT`), and ends its push to any other peer so.
unsafe fn open_declarer(world: &World, streams: &Arc<Streams>, port: u16) -> Node {
    let mut cfg = config();
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            c"peer".as_ptr()
        ),
        Z_OK
    );
    let own = Streams::at(port);
    streams
        .open_with(
            world,
            &mut cfg,
            &[
                (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
                (Z_CONFIG_LISTEN_KEY, own.as_c_str()),
            ],
        )
        .expect("the declarer opens")
}

unsafe fn keyexpr(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    view
}

/// The three entities a peer declares, one of each kind a watch is of.
struct Declared {
    subscriber: z_owned_subscriber_t,
    queryable: z_owned_queryable_t,
    token: z_owned_liveliness_token_t,
}

unsafe fn declare_all(session: &z_owned_session_t) -> Declared {
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    let mut sample_closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut sample_closure,
            Some(on_sample),
            None,
            std::ptr::null_mut()
        ),
        Z_OK
    );
    let sub_key = keyexpr(c"demo/watch/sub");
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&sub_key),
            z_closure_sample_move(&mut sample_closure),
            std::ptr::null(),
        ),
        Z_OK
    );

    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    let mut query_closure = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut query_closure,
            Some(on_query),
            None,
            std::ptr::null_mut()
        ),
        Z_OK
    );
    let qbl_key = keyexpr(c"demo/watch/qbl");
    assert_eq!(
        z_declare_queryable(
            z_session_loan(session),
            &mut queryable,
            z_view_keyexpr_loan(&qbl_key),
            z_closure_query_move(&mut query_closure),
            std::ptr::null(),
        ),
        Z_OK
    );

    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    let tok_key = keyexpr(c"demo/watch/tok");
    assert_eq!(
        z_liveliness_declare_token(
            z_session_loan(session),
            &mut token,
            z_view_keyexpr_loan(&tok_key),
            std::ptr::null(),
        ),
        Z_OK
    );
    Declared {
        subscriber,
        queryable,
        token,
    }
}

/// Each watch is told its own kind of entity as the peer declares and retracts it, named by the
/// peer that declared it, and the end of the peer's initial declarations once per establishment.
#[test]
fn a_watch_hears_its_kind_declared_and_undeclared_by_the_peer_that_declared_it() {
    let _program = crate::programs::admit();
    let synced_built = cfg!(feature = "declarations-synced-event");
    let peer_built = cfg!(feature = "remote-declaration-watch");
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, each closed or dropped before the test ends;
    // every context is a box `on_drop` frees once.
    unsafe {
        let watcher = open_watcher(&world, &streams);
        let logs = [Log::default(), Log::default(), Log::default()];
        let kinds = [
            (ZEXT_ENTITY_SUBSCRIBER, "demo/watch/sub"),
            (ZEXT_ENTITY_QUERYABLE, "demo/watch/qbl"),
            (ZEXT_ENTITY_LIVELINESS_TOKEN, "demo/watch/tok"),
        ];
        let mut watches = Vec::new();
        for ((entity, _), log) in kinds.iter().zip(&logs) {
            let (handle, rc) = watch(&watcher, *entity, log);
            assert_eq!(rc, Z_OK, "the watch of entity {entity} is declared");
            watches.push(handle);
        }

        // The peer dials after the watches are declared, so each hears it from its first message.
        let declarer = open_declarer(&world, &streams, 7448);
        let declarer_zid = z_info_zid(z_session_loan(&*declarer)).id;
        if synced_built {
            for log in &logs {
                world.until(
                    "each watch is told the peer's initial declarations are final",
                    || !log.of_kind(ZEXT_DECLARATION_SYNCED).is_empty(),
                );
            }
        }

        let mut declared = declare_all(&declarer);
        for ((entity, key), log) in kinds.iter().zip(&logs) {
            world.until(
                &format!("the watch of {key} is told its declaration"),
                || log.declared(key).is_some(),
            );
            let seen = log.declared(key).unwrap();
            assert_eq!(seen.entity, *entity, "the record says what the watch is of");
            assert!(seen.key.as_deref().is_some_and(|k| k == *key));
            assert_eq!(
                seen.phase, ZEXT_DECLARATION_PHASE_LIVE,
                "declared after the watch"
            );
            if peer_built {
                assert!(seen.zid_len > 0, "the peer is named: {seen:?}");
                assert_eq!(
                    seen.zid, declarer_zid,
                    "by the zenoh id of the session that declared"
                );
            } else {
                assert_eq!(
                    seen.zid_len, 0,
                    "without the capability the peer is not named"
                );
                assert_eq!(seen.zid, [0u8; 16]);
            }
        }
        // Every kind has been told to its own watch by now, so a watch told another kind's
        // declaration would show it here.
        for ((entity, key), log) in kinds.iter().zip(&logs) {
            for (_, other) in kinds.iter().filter(|(e, _)| e != entity) {
                assert!(
                    log.declared(other).is_none(),
                    "the watch of {key} was told of {other}"
                );
            }
        }

        z_undeclare_subscriber(z_subscriber_move(&mut declared.subscriber));
        z_undeclare_queryable(z_queryable_move(&mut declared.queryable));
        z_liveliness_undeclare_token(z_liveliness_token_move(&mut declared.token));
        for ((entity, key), log) in kinds.iter().zip(&logs) {
            let id = log.declared(key).unwrap().id;
            world.until(
                &format!("the watch of {key} is told its undeclaration"),
                || log.undeclared(id).is_some(),
            );
            let seen = log.undeclared(id).unwrap();
            // The peer's table of its subscribers and queryables names the key a retraction's
            // declaration was made on; the session keeps no table of a peer's tokens.
            let named = (*entity != ZEXT_ENTITY_LIVELINESS_TOKEN).then(|| (*key).to_owned());
            assert_eq!(seen.key, named, "the key it was declared on, where known");
            assert_eq!(seen.phase, ZEXT_DECLARATION_PHASE_LIVE);
            if peer_built {
                assert_eq!(seen.zid, declarer_zid);
            } else {
                assert_eq!(seen.zid_len, 0);
            }
        }

        // A second establishment: the first peer leaves and another dials. With the capability
        // each watch is told the end of its initial declarations once more, named by the new
        // peer; without it, never.
        world.close(declarer);
        let second = open_declarer(&world, &streams, 7449);
        let second_zid = z_info_zid(z_session_loan(&*second)).id;
        if synced_built {
            for log in &logs {
                world.until(
                    "each watch is told the second peer's declarations are final",
                    || log.of_kind(ZEXT_DECLARATION_SYNCED).len() >= 2,
                );
            }
            // Settle: a third would come only from a repeated final, which is not told.
            world.for_ms(300);
            for log in &logs {
                let synced = log.of_kind(ZEXT_DECLARATION_SYNCED);
                assert_eq!(synced.len(), 2, "once per establishment: {synced:?}");
                assert!(synced.iter().all(|e| e.id == 0 && e.key.is_none()));
                if peer_built {
                    assert_eq!(synced[0].zid, declarer_zid);
                    assert_eq!(synced[1].zid, second_zid);
                }
            }
        } else {
            world.for_ms(300);
            for log in &logs {
                assert!(
                    log.of_kind(ZEXT_DECLARATION_SYNCED).is_empty(),
                    "a build without declarations-synced-event tells no sync"
                );
            }
        }

        // Dropped, a watch has run the program's drop once by the time the call returns, and is
        // told nothing of what the peer declares after.
        for (handle, log) in watches.iter_mut().zip(&logs) {
            assert_eq!(log.drops(), 0);
            drop_listener(handle);
            assert_eq!(log.drops(), 1, "the drop ran before the door returned");
            drop_listener(handle);
            assert_eq!(
                log.drops(),
                1,
                "a dropped watch is empty and drops nothing again"
            );
        }
        let told = logs
            .iter()
            .map(|log| log.events().len())
            .collect::<Vec<_>>();
        let mut after = declare_all(&second);
        world.for_ms(500);
        assert_eq!(
            logs.iter()
                .map(|log| log.events().len())
                .collect::<Vec<_>>(),
            told,
            "a dropped watch is told nothing"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut after.subscriber));
        z_undeclare_queryable(z_queryable_move(&mut after.queryable));
        z_liveliness_undeclare_token(z_liveliness_token_move(&mut after.token));
        world.close(second);
        world.close(watcher);
    }
}

/// A peer that only dials the watcher, so that its one link is its first transport, stating
/// `initial-final-every-peer-link` at `every` where it is `Some`.
#[cfg(feature = "declarations-synced-event")]
unsafe fn open_dialling_peer(world: &World, streams: &Arc<Streams>, every: Option<&CStr>) -> Node {
    let mut cfg = config();
    if let Some(value) = every {
        state_initial_final(&mut cfg, value);
    }
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            c"peer".as_ptr()
        ),
        Z_OK
    );
    streams
        .open_with(world, &mut cfg, &[(Z_CONFIG_CONNECT_KEY, Streams::LOCATOR)])
        .expect("the dialling peer opens")
}

/// States `initial-final-every-peer-link` at `value` in `cfg`, which the build admits.
#[cfg(all(
    feature = "declarations-synced-event",
    feature = "config-policy",
    feature = "initial-final-every-peer-link"
))]
unsafe fn state_initial_final(cfg: &mut z_owned_config_t, value: &CStr) {
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(cfg),
            c"initial-final-every-peer-link".as_ptr(),
            value.as_ptr(),
        ),
        Z_OK,
        "initial-final-every-peer-link = {value:?}"
    );
}

/// A build that cannot state the policy states nothing.
#[cfg(all(
    feature = "declarations-synced-event",
    not(all(feature = "config-policy", feature = "initial-final-every-peer-link"))
))]
unsafe fn state_initial_final(_cfg: &mut z_owned_config_t, value: &CStr) {
    panic!("a build without the policy's code or the API layer states no {value:?}");
}

/// A peer that only dials, whose one link is its first transport and which states
/// `initial-final-every-peer-link` at `every` (nothing for `None`), ends what it tells the watcher
/// of its declarations with the end of its initial declarations where `told`, so the watch is told
/// once that the peer has sent what it held; under zenoh-pico's rule it pushes nothing to its first
/// transport and the watch is told no sync. The CONTROL is the peer's subscriber, declared once the
/// sync was told where it is owed, told the watch after it.
#[cfg(feature = "declarations-synced-event")]
unsafe fn dialler_ends_its_initial_declarations(every: Option<&CStr>, told: bool) {
    let world = World::new();
    let streams = Streams::new();
    let watcher = open_watcher(&world, &streams);
    let log = Log::default();
    let (mut handle, rc) = watch(&watcher, ZEXT_ENTITY_SUBSCRIBER, &log);
    assert_eq!(rc, Z_OK);
    let dialler = open_dialling_peer(&world, &streams, every);
    world.until("the dialler's link is up", || world.faces_up(&dialler) == 1);
    if told {
        world.until(
            "the watch is told the dialling peer's initial declarations are final",
            || !log.of_kind(ZEXT_DECLARATION_SYNCED).is_empty(),
        );
    }
    let mut declared = declare_all(&dialler);
    world.until(
        "CONTROL: the watch is told the dialler's subscriber",
        || log.declared("demo/watch/sub").is_some(),
    );
    world.for_ms(300);
    assert_eq!(
        log.of_kind(ZEXT_DECLARATION_SYNCED).len(),
        usize::from(told),
        "a sync over the dialler's first transport only under zenoh's rule"
    );

    z_undeclare_subscriber(z_subscriber_move(&mut declared.subscriber));
    z_undeclare_queryable(z_queryable_move(&mut declared.queryable));
    z_liveliness_undeclare_token(z_liveliness_token_move(&mut declared.token));
    drop_listener(&mut handle);
    world.close(dialler);
    world.close(watcher);
}

/// A dialling peer that states nothing of the policy opens at zenoh-pico's `off` in every build,
/// the capability's too, and tells its first transport no end of its initial declarations. Turned
/// red by the rule following the build and not the session (`initial_final` in `src/session.rs`).
#[cfg(feature = "declarations-synced-event")]
#[test]
fn a_peer_that_only_dials_and_states_nothing_tells_its_first_transport_no_final() {
    let _program = crate::programs::admit();
    // SAFETY: as the tests above.
    unsafe { dialler_ends_its_initial_declarations(None, false) };
}

/// In a build with the capability, a dialling peer that states the policy `on` tells its first
/// transport the end of its initial declarations, while one of the same build at `off` tells none:
/// the rule is the session's. Turned red by a policy the API layer refuses, or a rule read from the
/// build (`initial_final` in `src/session.rs`).
#[cfg(all(
    feature = "declarations-synced-event",
    feature = "config-policy",
    feature = "initial-final-every-peer-link"
))]
#[test]
fn each_dialling_peer_of_one_build_ends_its_initial_declarations_as_its_policy_says() {
    let _program = crate::programs::admit();
    // SAFETY: as the tests above.
    unsafe {
        dialler_ends_its_initial_declarations(Some(c"on"), true);
        dialler_ends_its_initial_declarations(Some(c"off"), false);
    }
}

/// In a build without the capability the policy's domain is `off` alone: a statement of `on` is
/// refused. Turned red by a domain that admits `on` where the build carries no code for it.
#[cfg(all(
    feature = "config-policy",
    not(feature = "initial-final-every-peer-link")
))]
#[test]
fn a_build_without_the_capability_refuses_a_session_that_tells_every_link_its_final() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, let go of here.
    unsafe {
        let mut cfg = config();
        assert_eq!(
            wz_capi_pico::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut cfg),
                c"initial-final-every-peer-link".as_ptr(),
                c"on".as_ptr(),
            ),
            wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE
        );
        wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
    }
}

/// A watch of subscribers or queryables declared after the peer's declarations arrived is told
/// them first, as declarations of the peer that holds them, each once, and then the peer's
/// retraction of the same id: the order a watch declared before the link would have heard.
#[test]
fn a_watch_declared_after_the_peer_declared_is_told_what_the_peer_holds_first() {
    let _program = crate::programs::admit();
    let peer_built = cfg!(feature = "remote-declaration-watch");
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let watcher = open_watcher(&world, &streams);
        // The witness: a watch declared before the link, which says when the declarations have
        // arrived, so the watches declared after are declared after them.
        let witness = Log::default();
        let (mut witness_watch, rc) = watch(&watcher, ZEXT_ENTITY_QUERYABLE, &witness);
        assert_eq!(rc, Z_OK);
        let declarer = open_declarer(&world, &streams, 7450);
        let declarer_zid = z_info_zid(z_session_loan(&*declarer)).id;
        let mut declared = declare_all(&declarer);
        world.until("the witness hears the queryable", || {
            witness.declared("demo/watch/qbl").is_some()
        });
        // The subscriber travels the same link ahead of the queryable, so it has arrived too.

        let late = [
            (ZEXT_ENTITY_SUBSCRIBER, "demo/watch/sub", Log::default()),
            (ZEXT_ENTITY_QUERYABLE, "demo/watch/qbl", Log::default()),
        ];
        let mut watches = Vec::new();
        for (entity, _, log) in &late {
            let (handle, rc) = watch(&watcher, *entity, log);
            assert_eq!(rc, Z_OK);
            watches.push(handle);
        }
        for (entity, key, log) in &late {
            world.until(&format!("the late watch of {key} is told it"), || {
                log.declared(key).is_some()
            });
            let seen = log.declared(key).unwrap();
            assert_eq!(seen.entity, *entity);
            assert_eq!(
                seen.phase, ZEXT_DECLARATION_PHASE_INITIAL,
                "held by the peer when the watch came"
            );
            if peer_built {
                assert_eq!(seen.zid, declarer_zid, "named by the peer that holds it");
            }
        }
        let held_id = late[1].2.declared("demo/watch/qbl").unwrap().id;
        assert_eq!(
            held_id,
            witness.declared("demo/watch/qbl").unwrap().id,
            "the id the peer declared it under, as the live watch heard it"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut declared.subscriber));
        z_undeclare_queryable(z_queryable_move(&mut declared.queryable));
        z_liveliness_undeclare_token(z_liveliness_token_move(&mut declared.token));
        for (_, key, log) in &late {
            let id = log.declared(key).unwrap().id;
            world.until(
                &format!("the late watch of {key} is told its retraction"),
                || log.undeclared(id).is_some(),
            );
            let events = log.events();
            let at_declared = events
                .iter()
                .position(|e| e.kind == ZEXT_DECLARATION_DECLARED && e.id == id);
            let at_undeclared = events
                .iter()
                .position(|e| e.kind == ZEXT_DECLARATION_UNDECLARED && e.id == id);
            assert!(
                at_declared < at_undeclared,
                "held first, then live: {events:?}"
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e.kind == ZEXT_DECLARATION_DECLARED && e.id == id)
                    .count(),
                1,
                "told once"
            );
        }

        for handle in &mut watches {
            drop_listener(handle);
        }
        drop_listener(&mut witness_watch);
        world.close(declarer);
        world.close(watcher);
    }
}

/// A watch narrowed to a key is told the peer's subscriber on a key that intersects it and its
/// retraction, with the key; a watch narrowed to another key is told neither; a keyed watch of
/// tokens is refused, its drop run once. Turned red by the key not passed to the engine, or a
/// retraction a keyed watch is not told.
#[test]
fn a_watch_narrowed_to_a_key_is_told_what_intersects_it_alone() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the tests above.
    unsafe {
        let watcher = open_watcher(&world, &streams);
        let (on_key, elsewhere, token) = (Log::default(), Log::default(), Log::default());
        let (mut on_key_watch, rc) =
            watch_on(&watcher, ZEXT_ENTITY_SUBSCRIBER, c"demo/watch/*", &on_key);
        assert_eq!(rc, Z_OK);
        let (mut elsewhere_watch, rc) = watch_on(
            &watcher,
            ZEXT_ENTITY_SUBSCRIBER,
            c"demo/other/**",
            &elsewhere,
        );
        assert_eq!(rc, Z_OK);
        let (refused, rc) = watch_on(
            &watcher,
            ZEXT_ENTITY_LIVELINESS_TOKEN,
            c"demo/watch/*",
            &token,
        );
        assert_eq!(
            rc, ZEXT_ERR_UNSUPPORTED,
            "a token's retraction names no key"
        );
        assert!(refused._handle.is_null());
        assert_eq!(token.drops(), 1, "the refused watch's drop ran");

        let declarer = open_declarer(&world, &streams, 7451);
        let mut declared = declare_all(&declarer);
        world.until("the keyed watch is told the subscriber", || {
            on_key.declared("demo/watch/sub").is_some()
        });
        let id = on_key.declared("demo/watch/sub").unwrap().id;
        z_undeclare_subscriber(z_subscriber_move(&mut declared.subscriber));
        world.until("the keyed watch is told its retraction", || {
            on_key.undeclared(id).is_some()
        });
        assert_eq!(
            on_key.undeclared(id).unwrap().key.as_deref(),
            Some("demo/watch/sub")
        );
        world.for_ms(300);
        let told: Vec<Seen> = elsewhere
            .events()
            .into_iter()
            .filter(|e| e.kind != ZEXT_DECLARATION_SYNCED)
            .collect();
        assert!(told.is_empty(), "a watch of another key: {told:?}");

        z_undeclare_queryable(z_queryable_move(&mut declared.queryable));
        z_liveliness_undeclare_token(z_liveliness_token_move(&mut declared.token));
        drop_listener(&mut on_key_watch);
        drop_listener(&mut elsewhere_watch);
        world.close(declarer);
        world.close(watcher);
    }
}

/// A watch of no kind is refused before anything is held, a closed session refuses one, and a
/// watch the session's close released runs its drop at the close; each runs the program's drop
/// once.
#[test]
fn a_refused_watch_and_a_closed_session_run_the_programs_drop_once() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let mut session = open_watcher(&world, &streams);

        let refused = Log::default();
        let (handle, rc) = watch(&session, ZEXT_ENTITY_QUERIER, &refused);
        assert_eq!(rc, Z_EINVAL, "a kind no peer's declaration is told of");
        assert!(handle._handle.is_null(), "a refused watch is left empty");
        assert_eq!(
            refused.drops(),
            1,
            "and its context was dropped before the door returned"
        );

        let held = Log::default();
        let (mut live, rc) = watch(&session, ZEXT_ENTITY_SUBSCRIBER, &held);
        assert_eq!(rc, Z_OK);
        assert_eq!(held.drops(), 0, "a declared watch holds its context");

        world.close_keeping(&mut session);
        assert_eq!(held.drops(), 1, "the close let go of the watch's context");
        drop_listener(&mut live);
        assert_eq!(
            held.drops(),
            1,
            "and the drop after it has nothing left to drop"
        );

        let late = Log::default();
        let (_, rc) = watch(&session, ZEXT_ENTITY_LIVELINESS_TOKEN, &late);
        assert_eq!(rc, Z_ERR_SESSION_CLOSED, "a closed session takes no watch");
        assert_eq!(late.drops(), 1);

        World::release(session);
    }
}
