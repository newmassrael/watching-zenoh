// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![cfg(feature = "switchboard")]

//! R311gi gc-2c — switchboard inject integration.
//!
//! A wire-inbound `Push` drives a domain-event injection into a REAL SCE
//! `Engine` through the `wz-statechart-bridge` `EngineInjector` + the
//! `ApplicationLayerObserver` switchboard fan-out. This exercises the full
//! AP path with the production types end to end —
//!   wire Push -> resolve_wireexpr -> EngineInjector -> Engine::raise_external_by_name
//! — rather than the `RecordingInjector` the wz-session-core unit tests use.
//!
//! The session FSM policy stands in for an application statechart here:
//! gc-2c proves the bridge + fan-out mechanics; the purpose-built app
//! SCXML machine (and the live wz-ap-demo wiring, where the app's own
//! on_event closure constructs the `EngineInjector` over its app engine,
//! R311gj) arrives with the gc-3 generator.

use std::sync::Arc;

use sce_rust_runtime::Engine;
use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprVariant};
use wz_codecs::push::PushOwnedVariant;
use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::{TokioRuntime, TokioTime};
use wz_runtime_tokio::session_fsm_unicast::SessionFsmUnicastPolicy;
use wz_runtime_tokio::session_glue::{
    new_session_actions, BoxedLinkDriver, IterationEvent, NetworkMessage, OsEntropy,
    SessionActionsBinding,
};
use wz_runtime_tokio_test_support::{fixture_session_init_params, NoopOutboundDriver};
use wz_session_core::wire::{PushOwned, WireStorage};
use wz_statechart_bridge::EngineInjector;

/// Build a wire-inbound Put Push carrying a literal keyexpr (id=0 ⇒
/// resolve_wireexpr returns the suffix verbatim, no peer-table lookup).
fn put_push(keyexpr: &str, payload: &[u8]) -> PushOwned {
    let mut push = Push {
        keyexpr: Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(keyexpr.len() as u64).into(),
                suffix: Some(wz_codecs::Text::try_from(keyexpr).unwrap()).into(),
            }),
        },
        ..Push::default()
    }
    .try_into_owned_in::<WireStorage>()
    .unwrap();
    if let PushOwnedVariant::CodecZenohMsgPut(ref mut put) = push.body {
        *put = wz_session_core::put_payload::inline(payload).unwrap();
    }
    push
}

/// The bytes of a frame that carries `push`, as the peer sends it.
fn frame_event(push: PushOwned) -> Vec<u8> {
    NetworkMessage::Push(Box::new(push))
        .encode_to_vec()
        .expect("a put encodes")
}

/// The switchboard's injections of the frame `frame`, its record lent as the receive lends it.
fn switch(
    observer: &ApplicationLayerObserver,
    frame: &[u8],
    injector: &mut dyn wz_session_core::switchboard::EventInjector,
) -> usize {
    let mut fired = 0usize;
    wz_session_core::driver_loop::lend_batch(
        wz_session_core::ext_admit::ChainRules::BUILD,
        frame,
        true,
        0,
        wz_session_core::qos::Priority::DEFAULT,
        &mut |event: IterationEvent<'_, '_>| {
            fired += observer.dispatch_switchboard(event, &mut *injector);
        },
    )
    .expect("the frame walks");
    fired
}

/// The table engine over the session policy, built here rather than by `new_session_engine`:
/// the bridge's `EngineInjector` takes an `Engine`, and the session machine that factory builds
/// is the compiled form, which has no `raise_external_by_name`. The policy only stands in for an
/// application chart here, so it is built with the constructor that says so.
fn fresh_engine() -> Engine<SessionFsmUnicastPolicy<SessionActionsBinding>> {
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let actions = new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let binding = SessionActionsBinding::<TokioRuntime, TokioTime>::new(actions, OsEntropy);
    let mut engine = Engine::new(
        SessionFsmUnicastPolicy::new_simulated_with_checked_session_id(
            sce_rust_runtime::session_id!("session-unicast"),
            binding,
        ),
    );
    engine.initialize().unwrap_or_else(|never| match never {});
    engine
}

#[test]
fn wire_push_injects_domain_event_into_real_engine() {
    let mut engine = fresh_engine();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register("home/livingroom/temp", "temp_update")
    });

    let outcome = frame_event(put_push("home/livingroom/temp", b"22.0"));
    let mut injector = EngineInjector::new(&mut engine);
    let fired = switch(&observer, &outcome, &mut injector);

    // One mapped keyexpr matched -> exactly one inject() -> one
    // Engine::raise_external_by_name call on the real engine.
    assert_eq!(fired, 1);
}

#[test]
fn wire_push_on_unmapped_keyexpr_injects_nothing() {
    let mut engine = fresh_engine();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register("home/livingroom/temp", "temp_update")
    });

    let outcome = frame_event(put_push("home/kitchen/humidity", b"55"));
    let mut injector = EngineInjector::new(&mut engine);
    let fired = switch(&observer, &outcome, &mut injector);

    assert_eq!(fired, 0);
}
