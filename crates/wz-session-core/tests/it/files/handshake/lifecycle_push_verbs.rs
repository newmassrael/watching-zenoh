// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lifecycle verbs as messages: a sample on the key of a verb, matched by a row of the
//! switchboard, is judged by the node's policy for the peer that sent it and closes the running
//! session, or asks the node's opener for one. The matcher runs over the shared session and holds
//! no engine, so the close is a request the holder of the engine raises: what each test asserts is
//! the state the session is in, and not the request alone.

use std::cell::RefCell;
use std::sync::Arc;

use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprVariant};
use wz_codecs::push::PushOwnedVariant;
use wz_session_core::credential_identity::zid_from_spki_der;
use wz_session_core::drive::{
    check_requested_close, LifecycleKey, SessionLifecycleInjector, SessionOpener,
};
use wz_session_core::driver_loop::{IterationEvent, Unread};
use wz_session_core::lifecycle_monitor::{
    CommanderGrant, HeapGrants, LogRecord, Monitor, Policy, VerbSet,
};
use wz_session_core::lifecycle_node::Verb;
use wz_session_core::link::{BoxedLinkDriver, CloseWait, LinkSendOutcome, LinkSubject};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::observer::ApplicationLayerObserver;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_actions::SessionActionsBinding;
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent, SessionFsmUnicastPolicy, SessionFsmUnicastState,
};
use wz_session_core::wire::{PushOwned, WireStorage};

use super::world::{
    drive_to_established, fixture_session_init_params, new_session, LifecycleRecordingDriver,
    SessionLinkActions, SetClock, TestEngine, TestRuntime,
};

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

/// Grants the commanding peer every lifecycle command. Each refusal below is paired with this one
/// over the same frame and the same path, which tells a refusal from a frame that never arrived.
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

/// Grants the commanding peer closes and opens on one target alone: a grant narrowed to the key
/// expression that names it.
fn admit_only(target: &str) -> HeapGrants {
    commander_grants(Some(format!("@/*/*/session/*/{target}")))
}

/// The monitor of a node granted as `policy` states, its decisions written to
/// the process's log.
fn monitor(policy: &dyn Policy) -> Monitor<'_> {
    Monitor::new(policy, &LogRecord)
}

/// The key the close verb answers on: which key is the deployment's to choose, its shape is the
/// grammar's, `@/<zid>/<whatami>/session/<verb>/<peer-zid>`.
const CLOSE_KEYEXPR: &str = "@/node-a/peer/session/close/peer-b";

/// The target [`CLOSE_KEYEXPR`] names.
const CLOSE_TARGET: &str = "peer-b";

/// The event as the machine's document spells it, held to the machine's own mapping by
/// [`the_verbs_name_is_the_machines_own`].
const CLOSE_EVENT: &str = "session.close";

/// The open verb's key, and its event: the machine's own `outbound.start`, which brings a fresh
/// session up. On a running session it has no transition, so the injector routes it to the node's
/// opener and raises nothing.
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
/// field from the leaf). Inert otherwise.
struct CertifiedDriver {
    subject: LinkSubject,
}

impl BoxedLinkDriver for CertifiedDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: CloseWait) {}
    fn link_subject(&self) -> Option<&LinkSubject> {
        Some(&self.subject)
    }
}

/// An established session whose peer is verified (decision D1 of `docs/session-lifecycle-intent.md`):
/// the key of its certificate names the zid it claimed, which a lifecycle verb requires before
/// anything else. The claimed zid is written where the INIT exchange writes it, the walk below
/// reading no INIT.
fn established_session() -> (Arc<SessionLinkActions>, TestEngine) {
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
fn established_unverified_session() -> (Arc<SessionLinkActions>, TestEngine) {
    let (actions, engine) = established_session_over(Arc::new(LifecycleRecordingDriver::default()));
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
) -> (Arc<SessionLinkActions>, TestEngine) {
    let (actions, mut engine) = new_session(outbound, fixture_session_init_params());
    drive_to_established(&mut engine);
    (actions, engine)
}

/// A message on the key of the close verb closes the running session: the injection stages the
/// request on the session, which holds no engine, and the holder of the engine raises it at its
/// next turn, once.
#[test]
fn a_message_on_the_close_key_closes_the_running_session() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });

    assert!(
        !check_requested_close(&actions, &mut engine, &mut Unread),
        "an unasked session must not be closed by the drain"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );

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

    assert!(check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Closing,
        "the session actually closed -- the effect, not the request, is the claim"
    );

    assert!(
        !check_requested_close(&actions, &mut engine, &mut Unread),
        "the request was consumed by the first drain"
    );
}

/// The same frame, row and grant from a peer that only claims the zid: nothing is staged, and the
/// opener is not reached (decision D2). A grant would be judging a zid anyone can claim.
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
        !check_requested_close(&actions, &mut engine, &mut Unread),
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

/// CONTROL: a message on a key no row maps closes nothing.
#[test]
fn a_message_on_an_unmapped_key_closes_nothing() {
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

    assert_eq!(fired, 0, "an unmapped keyexpr matches no row");
    assert!(!check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "a session nobody asked about keeps running"
    );
}

/// A row a switchboard document declares closes the session as one bound by hand does: every key
/// here comes out of the document's model, so a mapping that drops its lifecycle rows fails.
#[test]
fn a_declared_row_closes_the_running_session() {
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
    assert!(check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Closing,
        "a document closed a running session -- the effect, not the registration"
    );
}

/// A declared row states which key the verb answers on, and not who may use it: a policy that grants
/// nothing refuses it. CONTROL: the row is registered.
#[test]
fn a_declared_row_is_still_judged_by_the_policy() {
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
        "the document registered its row; the refusal below is the authority's"
    );

    let outcome = frame_event(put_push(DECLARED));
    let deny = deny_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&deny), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0, "declared is not the same as permitted");
    assert!(!check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// A key a wide row matches but the grammar does not read closes nothing, whatever the policy
/// grants: a policy handed it would judge a target it never read. CONTROL: the same row and grants
/// close the session on a key of the grammar.
#[test]
fn a_key_outside_the_grammar_closes_nothing() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| app_half.switchboard.register_command("@/**", CLOSE_EVENT));

    // Five chunks, one short of the grammar.
    let outcome = frame_event(put_push("@/wz/session/close/peer-b"));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 0, "a key outside the grammar carries out nothing");
    assert!(!check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );

    let (actions, mut engine) = established_session();
    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };
    assert_eq!(fired, 1);
    assert!(check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closing);
}

/// The policy is asked about the key's target, its last chunk: a grant of that target alone admits
/// the close.
#[test]
fn a_grant_of_the_target_alone_admits_its_close() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| {
        app_half
            .switchboard
            .register_command(CLOSE_KEYEXPR, CLOSE_EVENT)
    });

    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let only = admit_only(CLOSE_TARGET);
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&only), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 1, "the target chunk is what the authority was given");
    assert!(check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closing);
}

/// The open verb reaches the node's opener with the peer the key names, and stages nothing on the
/// session it passed through: it is about a session that does not exist.
#[test]
fn the_open_verb_asks_the_opener_for_the_named_peer() {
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
    assert!(
        !check_requested_close(&actions, &mut engine, &mut Unread),
        "an open must not stage a close on the session it passed through"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// A node with no opener refuses the verb: the same frame, row and grants as the test above, which
/// binds one.
#[test]
fn the_open_verb_is_refused_where_no_opener_is_bound() {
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
    assert!(!check_requested_close(&actions, &mut engine, &mut Unread));
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// Default deny (decision D16): a policy that grants nothing refuses the open as
/// it refuses the close, and a refused open never reaches the opener.
#[test]
fn a_policy_that_grants_nothing_refuses_the_open() {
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

/// An opener that cannot take the request is no injection, though it was asked.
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
    assert_eq!(opener.asked.borrow().as_slice(), ["peer-b"]);
}

/// The same frame and row under a policy that grants nothing: no injection, no request staged, and
/// the session runs on. The port answers nothing, so its refusal is read as these.
#[test]
fn a_policy_that_grants_nothing_refuses_the_close() {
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

    assert_eq!(fired, 0, "a refused command is not an injection");
    assert!(
        !check_requested_close(&actions, &mut engine, &mut Unread),
        "a refused close must not even STAGE a request"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the session a policy refused to close is still running"
    );
}

/// A close bound as a signal row reaches the injector by its name alone, with no key to say which
/// session is meant: it is declined whatever the policy grants.
#[test]
fn a_close_bound_as_a_signal_closes_nothing() {
    let (actions, mut engine) = established_session();
    let mut observer = ApplicationLayerObserver::new();
    observer.with_app(|app_half| app_half.switchboard.register(CLOSE_KEYEXPR, CLOSE_EVENT));

    let outcome = frame_event(put_push(CLOSE_KEYEXPR));
    let admit = admit_all();
    let fired = {
        let mut injector = SessionLifecycleInjector::new(&actions, monitor(&admit), None);
        switch(&observer, &outcome, &mut injector)
    };

    assert_eq!(fired, 1, "the row matched; this arm is not about matching");
    assert!(
        !check_requested_close(&actions, &mut engine, &mut Unread),
        "a close that could not be authorised must not be carried out"
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the state is the claim: nothing closed"
    );
}

/// The verdict is taken on the key that arrived: one grant and one wide row, and two keys judged
/// apart.
#[test]
fn the_policy_judges_the_key_that_arrived() {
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
            check_requested_close(&actions, &mut engine, &mut Unread),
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

/// Two requests before a turn are one, and a turn takes it.
#[test]
fn a_close_request_is_taken_once() {
    let (actions, _engine) = established_session();

    assert!(!actions.take_requested_close());

    actions.request_close();
    actions.request_close();
    assert!(actions.take_requested_close(), "the request was standing");
    assert!(!actions.take_requested_close(), "and taking it consumed it");
}

/// The injector asks the machine what a name means: the name the tests bind is the document's own,
/// and one the document does not hold means nothing.
#[test]
fn the_verbs_name_is_the_machines_own() {
    use sce_rust_runtime::StatePolicy;
    type P = SessionFsmUnicastPolicy<SessionActionsBinding<TestRuntime, SetClock>>;

    assert_eq!(
        <P as StatePolicy>::get_event_from_name(CLOSE_EVENT),
        Some(SessionFsmUnicastEvent::SessionClose),
        "the document's own mapping is the only definition of this name"
    );

    assert_eq!(
        <P as StatePolicy>::get_event_from_name("session.close.please"),
        None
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

    actions.vacate_link();
    let next: Arc<dyn BoxedLinkDriver + Send + Sync> =
        Arc::new(LifecycleRecordingDriver::default());
    assert!(
        actions.link.tx.place().try_replace(next).is_ok(),
        "no send holds the certified link"
    );
    actions.link_placed();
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
