// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2678 (`session-close-ingress`) — a rail message closes a RUNNING session.
//!
//! The whole point of this witness is the SEAM, not either end of it. Both ends
//! already worked and were witnessed separately: `switchboard_inject.rs` proves
//! a matched keyexpr reaches an `EventInjector`, and `session_fsm_full_path.rs`
//! proves `SessionClose` takes Established to Closing. What had never existed is
//! a path BETWEEN them, because the keyexpr matcher and the FSM engine live in
//! two ownership domains that are never in scope together — the matcher runs
//! under the observer lock on the `Session` handle, which does not hold the
//! engine, and the engine is moved into the drive loop and borrowed there for
//! its whole life.
//!
//! So this drives the join: register a row, put a wire Push on it, let the
//! ingress stage a request on the shared bundle, let the drive-loop comparator
//! drain it, and observe the session ACTUALLY CLOSING. An assertion on the
//! request alone would pass with the raiser deleted, which is why the state is
//! what is asserted.
//!
//! R2713 (residual (a)) — AND THE VERB IS NOW GOVERNED, which is a SECOND join
//! and was missing for the same reason the first one was. Both of ITS ends were
//! also already true and witnessed apart: `session_ingress_acl_e2e.rs` proves a
//! policy drops a governed message from a batch, and the arm below proves a
//! matched row closes a running session. Neither said the close verb is subject
//! to a policy at all.
//!
//! So the refusing arms drive that join, and each is paired with an admitting
//! authority on the SAME frame through the SAME path — a refusal on this port is
//! observable only as the absence of an effect, so "nothing happened" has to be
//! told apart from "nothing arrived".
//!
//! Gated at file scope on the two features whose symbols it names.

#![cfg(all(feature = "session-close-ingress", feature = "switchboard"))]

use std::sync::Arc;

use std::cell::RefCell;
use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprVariant};
use wz_codecs::push::PushOwnedVariant;
use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent, SessionFsmUnicastMachine, SessionFsmUnicastPolicy,
    SessionFsmUnicastState,
};
use wz_runtime_tokio::session_glue::LinkSendOutcome;
use wz_runtime_tokio::session_glue::{
    new_session_actions, new_session_engine, place_next_link, BoxedLinkDriver, IterationEvent,
    NetworkMessage, SessionActionsBinding, SessionLinkActions,
};
use wz_runtime_tokio::Reliability;
use wz_runtime_tokio_test_support::{fixture_session_init_params, NoopOutboundDriver};
use wz_session_core::credential_identity::zid_from_spki_der;
use wz_session_core::link::LinkSubject;
use wz_session_core::wire::{PushOwned, WireStorage};

use wz_session_core::drive::{
    check_requested_close, LifecycleKey, SessionLifecycleInjector, SessionOpener,
};
use wz_session_core::lifecycle_monitor::{
    CommanderGrant, HeapGrants, LogRecord, Monitor, Policy, VerbSet,
};
use wz_session_core::lifecycle_node::Verb;

/// The grants of a node whose commander is the peer this witness's session proved
/// ([`COMMANDER_SPKI`]'s zid): the close and open verbs, narrowed to `key` when one is given.
fn commander_grants(key: Option<String>) -> HeapGrants {
    HeapGrants::new(vec![CommanderGrant {
        commander: zid_from_spki_der(COMMANDER_SPKI),
        verbs: VerbSet::NONE.with(Verb::Close).with(Verb::Open),
        key,
    }])
    .expect("one grant")
}

/// Grants the commanding peer every lifecycle command. The ANTI-VACUITY control
/// for every refusing arm below: "the session did not close" proves nothing on
/// its own, because the frame passes a resolver and a matcher that could each
/// swallow it, so each refusal is paired with this one running the SAME frame
/// through the SAME path. It grants the open verb too, so the open arms do not
/// pass for want of a grant.
fn admit_all() -> HeapGrants {
    commander_grants(None)
}

/// Grants nothing: the monitor refuses every commander, as a host whose policy
/// governs the whole rail.
fn deny_all() -> HeapGrants {
    HeapGrants::default()
}

/// Records the targets it was asked to open, so an arm can assert WHICH peer
/// reached the node-scoped collaborator rather than merely that something did.
#[derive(Default)]
struct RecordingOpener {
    asked: RefCell<Vec<String>>,
    accept: bool,
}

impl SessionOpener for RecordingOpener {
    fn request_open(&self, key: &LifecycleKey<'_>) -> bool {
        self.asked.borrow_mut().push(key.peer_zid.to_string());
        self.accept
    }
}

/// Grants the commanding peer closes and opens on ONE TARGET and nothing else:
/// a grant narrowed to the key expression that names that target. This is the
/// policy that makes the witness say something the two blanket ones cannot:
/// that the decision is taken on the ARRIVING key rather than on the row's
/// pattern or the event name.
fn admit_only(target: &str) -> HeapGrants {
    commander_grants(Some(format!("@/*/*/session/*/{target}")))
}

/// The monitor of a node granted as `policy` states, its decisions written to
/// the process's log.
fn monitor(policy: &dyn Policy) -> Monitor<'_> {
    Monitor::new(policy, &LogRecord)
}

/// The admin keyexpr this witness maps to the close verb. WHICH key is the
/// TEST's choice — a deployment picks its own, which is why wz carries no default
/// row — but its SHAPE is not: R2718 made
/// `@/<zid>/<whatami>/session/<verb>/<peer-zid>` a parsed grammar, and the
/// injector refuses a key that is not one.
///
/// ⚠ This constant used to read `@/wz/session/close`, five chunks, which was
/// never the grammar at all — it matched because the switchboard PATTERN
/// matched and nothing ever read the key. That it had to change here is the
/// enforcement working, not a cost of it.
const CLOSE_KEYEXPR: &str = "@/node-a/peer/session/close/peer-b";

/// The target `CLOSE_KEYEXPR` names, spelled once so an arm can assert on the
/// authority's view of it rather than on the whole string.
const CLOSE_TARGET: &str = "peer-b";

/// The event name as the SCXML document spells it. Written here ONCE and
/// checked against the machine's own mapping by
/// `session_close_ingress_reads_the_name_off_the_machine` below, so this literal
/// cannot drift away from the document without a test saying so.
const CLOSE_EVENT: &str = "session.close";

/// R2720 — the OPEN half's key and event.
///
/// The event is the session machine's own `outbound.start`, which is what
/// "bring up a session to this peer" concretely means: a fresh machine reaching
/// Init and being activated as the initiator. It is NOT raised on the session
/// this injector holds — on a running machine that trigger is unreachable — and
/// the injector routes it to the node-scoped opener for exactly that reason.
const OPEN_KEYEXPR: &str = "@/node-a/peer/session/open/peer-b";
const OPEN_EVENT: &str = "outbound.start";

/// Build a wire-inbound Put Push carrying a literal keyexpr (id=0 => the
/// resolver returns the suffix verbatim, no peer-table lookup).
fn put_push(keyexpr: &str) -> PushOwned {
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
        *put = wz_session_core::put_payload::inline(b"").unwrap();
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

/// The `SubjectPublicKeyInfo` this witness's commanding peer "holds". Any bytes
/// do: what the session checks is that the zid it hashes to is the zid the peer
/// claimed, and `credential_identity`'s own tests pin the hash.
const COMMANDER_SPKI: &[u8] = b"the commanding peer's SubjectPublicKeyInfo";

/// A link whose peer presented a certificate with [`COMMANDER_SPKI`]'s key: the
/// state a TLS link reports after its handshake (`tls_pipeline` fills the same
/// field from the leaf). Inert otherwise, as `NoopOutboundDriver` is.
struct CertifiedDriver {
    subject: LinkSubject,
}

impl BoxedLinkDriver for CertifiedDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
    fn link_subject(&self) -> Option<&LinkSubject> {
        Some(&self.subject)
    }
}

/// A session standing in `Established` — the only state whose document carries
/// a `session.close` transition, so a witness that stopped at `Init` would
/// assert nothing about closing — whose peer is VERIFIED (decision D1 of
/// `docs/session-lifecycle-intent.md`): its certificate's key names the zid it
/// claimed, which is what a lifecycle verb now requires before anything else.
///
/// The claimed zid is written into the slot the INIT exchange writes, because
/// the engine walk below raises events and parses no INIT body. The exchange
/// that fills it is witnessed by the session's own handshake tests; what this
/// file witnesses starts where both facts are in place.
fn established_session() -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let zid = zid_from_spki_der(COMMANDER_SPKI);
    let driver = CertifiedDriver {
        subject: LinkSubject::UNKNOWN.with_cert_credential_zid(Some(zid)),
    };
    let (actions, engine) = established_session_over(Arc::new(driver));
    actions.fact_remote_peer_zid(|slot| {
        *slot = Some(
            wz_session_core::session_zid::SessionZid::new(&zid)
                .expect("a 1 to 16 byte zid, not all zero"),
        );
    });
    assert!(
        actions.peer_identity_verified(),
        "the fixture's premise: the commanding peer is verified"
    );
    (actions, engine)
}

/// The same `Established` session over a link with no certificate, claiming
/// the same zid: nothing proved it.
fn established_unverified_session() -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let (actions, engine) = established_session_over(Arc::new(NoopOutboundDriver::default()));
    let zid = zid_from_spki_der(COMMANDER_SPKI);
    actions.fact_remote_peer_zid(|slot| {
        *slot = Some(
            wz_session_core::session_zid::SessionZid::new(&zid)
                .expect("a 1 to 16 byte zid, not all zero"),
        );
    });
    assert!(!actions.peer_identity_verified());
    (actions, engine)
}

fn established_session_over(
    outbound: Arc<dyn BoxedLinkDriver + Send + Sync>,
) -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let actions = new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    engine.process_event(SessionFsmUnicastEvent::OutboundStart);
    engine.process_event(SessionFsmUnicastEvent::LinkOpened);
    engine.process_event(SessionFsmUnicastEvent::InitAckReceived);
    engine.process_event(SessionFsmUnicastEvent::OpenAckReceived);
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the walk to Established is this witness's premise, not its claim"
    );
    (actions, engine)
}

#[test]
fn session_close_ingress_closes_a_running_session() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });

    // Nothing has asked yet, and the comparator says so rather than raising.
    assert!(
        !check_requested_close(
            &actions,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ),
        "an unasked session must not be closed by the drain"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );

    // The rail message arrives. The ingress cannot reach the engine, so all it
    // can do is stage the request.
    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };
    assert_eq!(fired, 1, "the mapped row matched exactly once");
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the ingress must not have touched the machine -- it has no engine"
    );

    // The drive loop owns the engine and is what raises.
    assert!(check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Closing,
        "the session actually closed -- the effect, not the request, is the claim"
    );

    // Take-once: the same standing request must not close a second session's
    // worth of work on the next iteration.
    assert!(
        !check_requested_close(
            &actions,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ),
        "the request was consumed by the first drain"
    );
}

/// D2 — the same frame, row and admitting authority as the arm above, from a
/// peer that only CLAIMS the zid. Nothing is staged, so nothing closes, and the
/// authority is never consulted: it would be judging a zid anyone can claim.
/// Paired with the arm above, which differs only in the certificate.
#[test]
fn a_lifecycle_command_from_an_unverified_peer_is_refused() {
    let (actions, mut engine) = established_unverified_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });
    let opener = RecordingOpener {
        accept: true,
        ..RecordingOpener::default()
    };
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(OPEN_KEYEXPR, OPEN_EVENT)
    });

    let admit = admit_all();
    for keyexpr in [CLOSE_KEYEXPR, OPEN_KEYEXPR] {
        let outcome = frame_event(put_push(keyexpr));
        let fired = {
            let mut injector =
                SessionLifecycleInjector::new(&actions, monitor(&admit), Some(&opener));
            switch(&observer, &outcome, &mut injector)
        };
        assert_eq!(fired, 0, "{keyexpr}: a refused command is not an injection");
    }
    assert!(
        !check_requested_close(
            &actions,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ),
        "no close was staged"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
    assert!(
        opener.asked.borrow().is_empty(),
        "no open reached the opener"
    );
}

#[test]
fn session_close_ingress_leaves_an_unmapped_message_alone() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });

    let outcome = frame_event(put_push("@/node-a/peer/session/something-else/peer-b"));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    // ANTI-VACUITY: if the matcher matched everything, the test above would
    // pass for the wrong reason and this one would fail.
    assert_eq!(fired, 0, "an unmapped keyexpr matches no row");
    assert!(!check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "a session nobody asked about keeps running"
    );
}

/// R2714 residual (b) — THE DOCUMENT REACHES THE EFFECT. One `wz-switchboard.yaml`
/// model, applied to a registry by the mapping that lives on the registry, and a
/// wire Push on the declared key closes the session.
///
/// This is the join residual (b) is about. `apply_spec` is witnessed in
/// `wz-session-core` to map a `lifecycle` row to the command shape, and the arms
/// above witness that a command row closes a session. Neither says a DOCUMENT
/// closes one — and the acceptance is "no host binds a row by hand", which is a
/// statement about the whole path or about nothing.
///
/// ⚠ The row is NOT registered here. Every keyexpr this test names comes out of
/// the model, so a mapping that dropped the lifecycle section would fail here
/// rather than be quietly compensated by a hand registration.
#[test]
fn session_close_ingress_closes_from_a_switchboard_document() {
    use wz_switchboard_schema::{LifecycleBinding, SwitchboardSpec};

    const DECLARED: &str = "@/node-a/peer/session/close/peer-a";

    let (actions, mut engine) = established_session();
    let spec = SwitchboardSpec {
        machine: "sensor_monitor".to_string(),
        bindings: Vec::new(),
        lifecycle: vec![LifecycleBinding {
            keyexpr: DECLARED.to_string(),
            event: CLOSE_EVENT.to_string(),
        }],
        session: None,
    };

    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| app_half.switchboard.apply_spec(&spec));
    assert_eq!(
        observer.read_app(|app_half| app_half.switchboard.len()),
        1,
        "the document's one row is the registry's one row"
    );

    let outcome = frame_event(put_push(DECLARED));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 1, "the declared key fired the declared verb");
    assert!(check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Closing,
        "a document closed a running session -- the effect, not the registration"
    );
}

/// And the same document is still subject to the authority. A declaration says
/// WHICH key the verb answers on; it does not say who may use it, and a round
/// that let the document imply consent would have undone R2713 through the back
/// door.
#[test]
fn a_documented_row_is_still_refused_by_the_authority() {
    use wz_switchboard_schema::{LifecycleBinding, SwitchboardSpec};

    const DECLARED: &str = "@/node-a/peer/session/close/peer-a";

    let (actions, mut engine) = established_session();
    let spec = SwitchboardSpec {
        machine: "sensor_monitor".to_string(),
        bindings: Vec::new(),
        lifecycle: vec![LifecycleBinding {
            keyexpr: DECLARED.to_string(),
            event: CLOSE_EVENT.to_string(),
        }],
        session: None,
    };

    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| app_half.switchboard.apply_spec(&spec));
    // The row IS there. Without this, "nothing happened" would also be what a
    // mapping that dropped the lifecycle section produces, and this arm would
    // pass for the opposite of its reason.
    assert_eq!(
        observer.read_app(|app_half| app_half.switchboard.len()),
        1,
        "the document registered its row; the refusal below is the authority's"
    );

    let outcome = frame_event(put_push(DECLARED));
    let deny = deny_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&deny), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0, "declared is not the same as permitted");
    assert!(!check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// R2718 — A MATCHED ROW IS NOT A LIFECYCLE KEY. A row's pattern can be a
/// wildcard, so matching says the key is in the row's shape, never that it is in
/// the GRAMMAR's. An authority handed a key it cannot parse would be answering
/// about a target it never read, so the injector refuses first.
///
/// ⚠ The policy here GRANTS EVERYTHING to the commander, which is what makes this
/// arm about the grammar: with `admit_all` bound, the only thing that can stop the
/// close is the key's shape.
#[test]
fn session_close_ingress_refuses_a_key_that_is_not_the_grammar() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    // A wildcard row wide enough to match keys of any shape under `@`.
    observer.with_app(|app_half| app_half.switchboard.register_command("@/**", CLOSE_EVENT));

    // Five chunks, not six — the shape every test in this file used before the
    // grammar was parsed, and the shape a deployment could reach for by analogy.
    let outcome = frame_event(put_push("@/wz/session/close/peer-b"));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0, "a key outside the grammar carries out nothing");
    assert!(!check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );

    // ANTI-VACUITY: the SAME row and the SAME authority close a session when the
    // key IS the grammar, so the refusal above is the shape's and not the row's.
    let (actions, mut engine) = established_session();
    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };
    assert_eq!(fired, 1);
    assert!(check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closing);
}

/// The authority reads the TARGET, and this arm pins that the chunk it reads is
/// the one the grammar puts it in — `CLOSE_KEYEXPR`'s last chunk, not its whole
/// text.
#[test]
fn session_close_ingress_hands_the_authority_the_parsed_target() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });

    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    // Scoped to the TARGET chunk alone. An authority still comparing whole
    // keyexprs would refuse this, because `CLOSE_TARGET` is not `CLOSE_KEYEXPR`.
    let only = admit_only(CLOSE_TARGET);
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&only), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 1, "the target chunk is what the authority was given");
    assert!(check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closing);
}

/// R2720 residual (c) — THE OPEN VERB REACHES THE NODE, NOT THIS SESSION. The
/// injector holds one session's bundle, and `open` is about a session that does
/// not exist; the arm asserts WHICH peer reached the opener, so a router that
/// passed the wrong chunk would fail here rather than merely "something opened".
#[test]
fn session_open_ingress_asks_the_opener_for_the_named_peer() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(OPEN_KEYEXPR, OPEN_EVENT)
    });

    let outcome = frame_event(put_push(OPEN_KEYEXPR));
    let admit = admit_all();
    let opener = RecordingOpener {
        accept: true,
        ..Default::default()
    };
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), Some(&opener));
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 1, "an accepted open request is an injection");
    assert_eq!(
        opener.asked.borrow().as_slice(),
        ["peer-b"],
        "the opener was asked for the key's target, once"
    );
    // ⛔ AND THIS SESSION IS UNTOUCHED. `open` must not stage a close, and must
    // not move the machine the injector happens to be holding.
    assert!(
        !check_requested_close(
            &actions,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ),
        "an open must not stage a close on the session it passed through"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// ⛔ NO OPENER MEANS REFUSED, NOT SILENT. A profile that drives one session
/// with its role fixed at construction has no session manager to bind, and this
/// arm pins that such a host answers the verb with a refusal rather than by
/// quietly doing nothing.
///
/// ⚠ The authority ADMITS, so the only thing that can stop it is the absent
/// capability — and the arm is paired with the one above, which is the same
/// frame, the same row and the same authority WITH an opener bound.
#[test]
fn session_open_ingress_refuses_when_no_opener_is_bound() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(OPEN_KEYEXPR, OPEN_EVENT)
    });

    let outcome = frame_event(put_push(OPEN_KEYEXPR));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0, "a host with no opener carries out nothing");
    assert!(!check_requested_close(
        &actions,
        &mut engine,
        &mut wz_session_core::driver_loop::Unread
    ));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// Default deny (decision D16): a policy that grants nothing refuses the open as
/// it refuses the close, and a refused open never reaches the opener.
#[test]
fn an_authority_that_never_heard_of_open_refuses_it() {
    let (actions, _engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(OPEN_KEYEXPR, OPEN_EVENT)
    });

    let outcome = frame_event(put_push(OPEN_KEYEXPR));
    let deny = deny_all();
    let opener = RecordingOpener {
        accept: true,
        ..Default::default()
    };
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&deny), Some(&opener));
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0, "silence is refusal, not consent");
    assert!(
        opener.asked.borrow().is_empty(),
        "a refused open never reaches the opener at all"
    );
}

/// The opener's own `false` is carried through: the request was permitted and
/// the node could not take it, which is a different fact from a refusal and
/// must not read as an injection.
#[test]
fn an_opener_that_declines_is_not_counted_as_an_injection() {
    let (actions, _engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(OPEN_KEYEXPR, OPEN_EVENT)
    });

    let outcome = frame_event(put_push(OPEN_KEYEXPR));
    let admit = admit_all();
    let opener = RecordingOpener {
        accept: false,
        ..Default::default()
    };
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), Some(&opener));
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0);
    // ANTI-VACUITY: it WAS asked — the zero above is the opener's answer, not a
    // path that never reached it.
    assert_eq!(opener.asked.borrow().as_slice(), ["peer-b"]);
}

/// R2713 residual (a) — THE JOIN. Both ends were already witnessed: a policy
/// drops a governed message from a batch (`session_ingress_acl_e2e.rs`), and a
/// matched row closes a running session (the arm at the top of this file).
/// Neither says the verb is GOVERNED, and that is the claim this makes: the
/// same frame, the same loop, the same row, and an authority that refuses.
#[test]
fn session_close_ingress_refuses_a_close_the_authority_denies() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });

    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let deny = deny_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&deny), None);
        switch(&observer, &outcome, &mut injector)
    };

    // A refusal is observable ONLY as nothing having happened -- this port
    // answers nothing by design -- so the count and the state are the two
    // places it has to show, and both are asserted.
    assert_eq!(fired, 0, "a refused command is not an injection");
    assert!(
        !check_requested_close(
            &actions,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ),
        "a refused close must not even STAGE a request"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the session a policy refused to close is still running"
    );
}

/// ⛔ THE FAIL-CLOSED ARM. A close registered as a SIGNAL row reaches the
/// injector through the name-only shape, which carries no keyexpr -- so the
/// injector cannot know which session is named and cannot ask whether it may be
/// closed. It must decline, EVEN WITH AN ADMITTING AUTHORITY, because what it
/// would be admitting is unknown.
///
/// This is the arm that names the residual's defect directly: R2678 closed the
/// session from the signal path, so the verb was reachable through a name
/// alone. Reverting that one method body turns this arm red.
#[test]
fn session_close_ingress_cannot_be_reached_through_the_signal_path() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    // `register`, not `register_command` -- the misregistration this guards.
    observer.with_app(|app_half| app_half.switchboard.register(CLOSE_KEYEXPR, CLOSE_EVENT));

    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    // The row MATCHED -- a signal row always counts -- so the count is not the
    // claim here and asserting it alone would pass with the gate removed.
    assert_eq!(fired, 1, "the row matched; this arm is not about matching");
    assert!(
        !check_requested_close(
            &actions,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ),
        "a close that could not be authorised must not be carried out"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the state is the claim: nothing closed"
    );
}

/// The verdict is taken on the ARRIVING keyexpr, which is why the grammar puts
/// the target there. One authority, two keys, opposite answers, and the row's
/// pattern is a wildcard covering both -- so neither the pattern nor the event
/// name can be what decided.
#[test]
fn session_close_ingress_judges_the_arriving_keyexpr_not_the_row() {
    const TARGET: &str = "@/node-a/peer/session/close/peer-a";
    const SIBLING: &str = "@/node-a/peer/session/close/peer-b";

    for (keyexpr, expect_closed) in [(TARGET, true), (SIBLING, false)] {
        let (actions, mut engine) = established_session();
        let mut observer = ApplicationLayerObserver::new();
        observer.with_app(|app_half| {
            app_half
                .switchboard
                .register_command("@/node-a/peer/session/close/*", CLOSE_EVENT)
        });

        let outcome = frame_event(put_push(keyexpr));
        // R2718 — the authority is scoped to the TARGET chunk, so this arm now
        // says the verdict follows `peer_zid` rather than the whole string.
        let only = admit_only("peer-a");
        let fired = {
            let mut injector = SessionLifecycleInjector::new(&actions, monitor(&only), None);
            switch(&observer, &outcome, &mut injector)
        };

        assert_eq!(
            fired,
            usize::from(expect_closed),
            "one wildcard row, two keys: {keyexpr} should fire={expect_closed}"
        );
        assert_eq!(
            check_requested_close(
                &actions,
                &mut engine,
                &mut wz_session_core::driver_loop::Unread
            ),
            expect_closed,
            "the staged request must follow the key, not the row"
        );
        assert_eq!(
            engine.get_current_state(),
            if expect_closed {
                SessionFsmUnicastState::Closing
            } else {
                SessionFsmUnicastState::Established
            },
            "and the STATE is what the claim rests on for {keyexpr}"
        );
    }
}

#[test]
fn session_close_ingress_request_is_set_once_and_taken_once() {
    let (actions, _engine) = established_session();

    // Nothing standing to begin with.
    assert!(!actions.take_requested_close());

    // Two requests before a drain are ONE request: the slot records that
    // someone asked, not how many did, because a session closes once.
    actions.request_close();
    actions.request_close();
    assert!(actions.take_requested_close(), "the request was standing");
    assert!(
        !actions.take_requested_close(),
        "and taking it consumed it -- a slot that kept answering true would \
         make every later iteration redo the work"
    );
}

#[test]
fn session_close_ingress_reads_the_name_off_the_machine() {
    use sce_rust_runtime::StatePolicy;
    type P = SessionFsmUnicastPolicy<SessionActionsBinding>;

    // The seam carries NO literal of its own: the injector asks the generated
    // machine what a name means. This pins that the name this test registers is
    // the one the document declares, so a rename in the SCXML surfaces here
    // rather than as a row that silently stops matching.
    assert_eq!(
        <P as StatePolicy>::get_event_from_name(CLOSE_EVENT),
        Some(SessionFsmUnicastEvent::SessionClose),
        "the document's own mapping is the only definition of this name"
    );

    // And a name the document does not carry resolves to nothing, which is why
    // the injector can be handed any row without a second guard.
    assert_eq!(
        <P as StatePolicy>::get_event_from_name("session.close.please"),
        None
    );
}

/// A link that never delivers anything: the loop driving it parks until a
/// deadline, or until something wakes it.
struct SilentLink;

impl wz_runtime_tokio::LinkDriver for SilentLink {
    async fn open(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn send(
        &mut self,
        _frame: &wz_runtime_tokio::TxFrame<'_>,
        _reliability: wz_runtime_tokio::Reliability,
    ) -> std::io::Result<()> {
        Ok(())
    }
    async fn close(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn poll_event(&mut self) -> wz_runtime_tokio::LinkEvent {
        std::future::pending().await
    }
}

/// R2922 — the close request reaches a RUNNING drive loop.
///
/// Every other witness in this file stands in for the loop by calling
/// `check_requested_close` itself, and that is how the join between the
/// ingress and the loop went unmeasured: neither production loop called it,
/// so a rail close was staged and never raised on a live session. Here the
/// real `drive_session_until_terminal` runs an Established session over a link
/// that delivers nothing, so the loop is PARKED — its next wake is the
/// keepalive deadline, a quarter of the 10 s lease away. The request is made
/// from outside, the way the ingress makes it, and the Close frame must leave
/// with no deadline come due: the loop is woken by the request and raises it.
///
/// The runtime has one thread and its clock is paused (`start_paused`), so the
/// clock moves only once every task is idle: a sleep of the test returns once the
/// loop has parked, and the yields after the request move no clock at all, so
/// nothing but the request can bring the loop round to send the frame.
#[tokio::test(start_paused = true)]
async fn a_close_request_reaches_a_running_drive_loop() {
    use std::time::Duration;
    use wz_runtime_tokio::session_glue::drive_session_until_terminal;
    use wz_session_core::session_timeouts::SessionTimeouts;

    /// How many turns the test gives the woken loop to send the frame: a guard
    /// on a count, never on a clock.
    const WAKE_TURNS: usize = 64;

    let (actions, mut engine) = established_session();
    let loop_actions = actions.clone();
    let session = tokio::spawn(async move {
        let mut link = SilentLink;
        let clock = TokioTime::new();
        drive_session_until_terminal(
            &mut link,
            &loop_actions,
            &mut engine,
            None,
            &clock,
            &SessionTimeouts::spec_defaults(),
            |_| {},
        )
        .await
    });

    // Returns only once every task is idle: the loop has parked.
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(
        actions.trace_snapshot().send_close_frame_with_reason,
        0,
        "nothing has asked the session to close yet"
    );

    actions.request_close();
    for _ in 0..WAKE_TURNS {
        if actions.trace_snapshot().send_close_frame_with_reason > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let sent = actions.trace_snapshot().send_close_frame_with_reason;
    session.abort();
    assert!(
        sent > 0,
        "the running loop did not raise the close request: it was staged and \
         never reached the session"
    );
}

/// A reconnecting session is verified by the key its LIVE link's peer proved:
/// the key is copied where the link is placed, and the placement of a link that
/// proves nothing, a reconnect's, takes the verification away with the old link.
#[test]
fn a_reconnecting_session_is_verified_by_its_live_links_key() {
    let zid = zid_from_spki_der(COMMANDER_SPKI);
    let certified: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(CertifiedDriver {
        subject: LinkSubject::UNKNOWN.with_cert_credential_zid(Some(zid)),
    });
    let (actions, _engine) = established_session_over(certified);
    actions.fact_remote_peer_zid(|slot| {
        *slot = Some(
            wz_session_core::session_zid::SessionZid::new(&zid)
                .expect("a 1 to 16 byte zid, not all zero"),
        );
    });
    assert!(
        actions.peer_identity_verified(),
        "the live link's peer proved the key the claimed zid names"
    );

    let next: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    assert!(
        place_next_link(&actions, next).is_ok(),
        "no send holds the certified link"
    );
    assert!(
        !actions.peer_identity_verified(),
        "the new link proved nothing, and the old link's proof left with it"
    );
}

/// Decision D16 on the Push: the commander the session proved commands only the
/// verbs its grant lists, and the monitor records every decision with its subject,
/// verb, object and reason. Red if the injector judged the open by the close's
/// grant, or reached an effect without the record.
#[test]
fn a_commander_granted_close_alone_cannot_open_and_every_decision_is_recorded() {
    use wz_session_core::lifecycle_monitor::{
        Channel, Decided, Decision, DecisionRecord, Grounds, Refusal, Request, Subject,
    };
    #[derive(Default)]
    struct Kept(RefCell<Vec<Decided>>);
    impl DecisionRecord for Kept {
        fn record(&self, request: &Request<'_>, decision: Decision) {
            self.0.borrow_mut().push(Decided::of(request, decision));
        }
    }

    let (actions, _engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(OPEN_KEYEXPR, OPEN_EVENT);
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });
    let closer = HeapGrants::new(vec![CommanderGrant {
        commander: zid_from_spki_der(COMMANDER_SPKI),
        verbs: VerbSet::NONE.with(Verb::Close),
        key: None,
    }])
    .expect("one grant");
    let kept = Kept::default();
    let opener = RecordingOpener {
        accept: true,
        ..Default::default()
    };
    let open = frame_event(put_push(OPEN_KEYEXPR));
    let close = frame_event(put_push(CLOSE_KEYEXPR));
    let fired = {
        let mut injector =
            SessionLifecycleInjector::new(&actions, Monitor::new(&closer, &kept), Some(&opener));
        (
            switch(&observer, &open, &mut injector),
            switch(&observer, &close, &mut injector),
        )
    };

    assert_eq!(fired, (0, 1), "the open is refused and the close runs");
    assert!(opener.asked.borrow().is_empty());
    let commander = Subject::Verified(zid_from_spki_der(COMMANDER_SPKI));
    let rows: Vec<(Subject, Verb, Channel, Decision)> = kept
        .0
        .borrow()
        .iter()
        .map(|row| (row.subject, row.verb, row.channel, row.decision))
        .collect();
    assert_eq!(
        rows,
        [
            (
                commander,
                Verb::Open,
                Channel::Push,
                Decision::Deny(Refusal::NotListed)
            ),
            (
                commander,
                Verb::Close,
                Channel::Push,
                Decision::Permit(Grounds::Granted)
            ),
        ]
    );
}
