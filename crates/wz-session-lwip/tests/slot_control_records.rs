// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the CONTROL records of a frame cost the heap on the per-session slot
//! profile, counted (fixed-memory step S9d, the codec layer's owned mirrors).
//!
//! `session_slot_allocations` counts a session from its slot to its close with a
//! Put, a KeepAlive and a Close in it. Those are the records the receive path of
//! that profile has read where the frame lies since step S3. This file counts the
//! other kinds of network message a peer puts in a frame, which that file never
//! sends, each in a frame of its own so that a cost belongs to one kind:
//!
//! - a `DeclKexpr` (a keyexpr alias), a `DeclSubscriber` and the `UndeclSubscriber`
//!   that withdraws it, a `DeclFinal`;
//! - an `Interest` that asks for subscribers, and the `Interest` that cancels it;
//! - a `ResponseFinal` (the end of a reply stream nobody here is waiting for);
//! - an `Oam`, which nothing reads, and a message of a kind this build has no decoder for.
//!
//! Before the slot profile lent them they were each decoded into an owned message:
//! a boxed `DeclareOwned` whose lists and text are heap containers, a batch `Vec`
//! to hold it and, when the frame carried an extension chain, a `Vec` of the
//! chain's own entries. Each of those windows must now cost the heap NOTHING, and
//! each record must still do what it did: the alias must resolve a later message,
//! the subscriber declaration must reach the application's observer, the interest
//! must be answered, and the one frame that carries a record this build must refuse
//! (a mandatory extension nobody implements) must end the walk with the error.
//!
//! The count is attributed to the measurement's own thread (`support/alloc_count`),
//! and only the acceptor's ONE drive iteration that reads the frame is counted:
//! the initiator's send, which builds an owned message to encode, is outside the
//! window, as the frame the test builds is.
//!
//! Host-test level: no board runs it, and the stack the lent record takes is not
//! measured here.

// Not on the slot profile WITH `reassembly`: there `SessionPump::try_new` does not
// exist, because the pump's staging table must lie in a cell of the pump table
// (`PumpSlots::claim`), and this file builds its pumps with `try_new`. The slot profile
// without `reassembly` is this file's and is built and run by the C1m leg that
// names it; clippy builds the other, which is why the gate is here and not at the
// use. With `alloc`: the application layer here is the heap profile's
// (`app_layer::dispatch_to`), and the slot profile built with no allocator is
// `slot_frames_without_alloc`'s.
#![cfg(all(
    feature = "alloc",
    feature = "session-slot",
    not(feature = "reassembly"),
    feature = "session-unicast-open",
    feature = "session-unicast-accept",
    feature = "declare-subscriber",
    feature = "codec-response-final"
))]

use wz_test_panics as _;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_codecs::wire_const;
use wz_link_lwip::LwipLink;
use wz_runtime_coop::session_drive::{DriverPump, SessionDriveConfig, SessionPump, SessionRole};
use wz_runtime_coop::session_runtime::{new_session_in_slot, SessionEntropy, SessionHandle};
use wz_runtime_coop::{ClockSource, CoopRuntime, CoopTime};
use wz_session_core::decl_sink::{BoxedDeclSink, BoxedUndeclSink, DeclView};
use wz_session_core::driver_loop::{DriverOutcome, IterationEvent};
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::observer::ApplicationLayerObserver;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams};
use wz_session_core::session_slot::{SessionSlots, SlotDriver};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::WhatAmI;
use wz_session_lwip::app_layer;
use wz_session_lwip::datagram::{LwipBody, LwipIpStack, LwipPump};

#[path = "support/alloc_count.rs"]
mod alloc_count;
use alloc_count::Measurement;
#[path = "support/lwip_link.rs"]
mod lwip_link;

#[global_allocator]
static GLOBAL: alloc_count::CountingAllocator = alloc_count::CountingAllocator;

/// A clock that never moves: no deadline fires, so a session does only what the
/// other end asks of it.
#[derive(Clone, Default)]
struct Frozen;
impl ClockSource for Frozen {
    fn now_us(&self) -> u64 {
        0
    }
}

/// A deterministic stand-in for a board's TRNG (the acceptor mints a cookie).
struct Counting(u8);
impl wz_session_core::entropy::EntropySource for Counting {
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        for b in buf {
            self.0 = self.0.wrapping_add(1);
            *b = self.0;
        }
        Ok(())
    }
}

/// A session's link: lwIP's socket in the one link body every slot stack opens.
type Body = LwipBody<Rc<LwipLink>>;
type Rt = CoopRuntime<Frozen, Body>;
type Pump = SessionPump<Frozen, LwipPump<Rc<LwipLink>>, Body>;
type Handle = SessionHandle<Frozen, Body>;
type Slots = SessionSlots<Rt, CoopTime<Frozen>, Body, Counting, 2>;
static SESSIONS: Slots = SessionSlots::new();

fn params(zid: u8) -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::from_array([zid; 4]),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 1024,
        lease_ms: 10_000,
        keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
        initial_sn: 0,
        cookie: cookie_bytes([]),
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: SigningKey::from_slice(&[7u8; 32]).expect("key").into(),
        region: None,
    }
}

/// What the acceptor's application layer was told, in counters (a recording that
/// stored a keyexpr would allocate inside the window it is measuring).
#[derive(Default)]
struct Told {
    declared: AtomicUsize,
    declared_id: AtomicUsize,
    undeclared: AtomicUsize,
    undeclared_id: AtomicUsize,
}

/// One end: the bundle, its pump, the application layer's callback, and what that
/// layer was told. The initiator also keeps the driver it sends raw datagrams
/// through.
struct End {
    actions: Handle,
    pump: Pump,
    on_event: Box<dyn FnMut(IterationEvent<'_, '_>)>,
    observer: Rc<RefCell<ApplicationLayerObserver>>,
    told: Arc<Told>,
    sender: SlotDriver<Body>,
}

impl End {
    /// One drive iteration; the session must not have ended.
    fn step(&mut self) {
        assert!(
            self.pump.step(&mut self.on_event).is_none(),
            "the session ended on a turn"
        );
    }
}

fn config(role: SessionRole) -> SessionDriveConfig {
    SessionDriveConfig {
        timeouts: SessionTimeouts::spec_defaults(),
        role,
        max_iters: None,
    }
}

/// One end's state, in a slot: the link the stack writes there, the entropy source, the
/// bundle, and the pump's hold on the link the loop reads. Nothing here is on the heap.
fn create(
    stack: &LwipIpStack<Rc<LwipLink>>,
    runtime: &Rt,
    end: lwip_link::End<Rc<LwipLink>>,
    zid: u8,
) -> (
    Handle,
    SessionEntropy,
    LwipPump<Rc<LwipLink>>,
    SlotDriver<Body>,
) {
    let Ok(claim) = SESSIONS.claim_with(|out| end.body_in(stack, out), Counting(zid)) else {
        panic!("a slot is free and the frame table has a buffer");
    };
    let sender = claim.driver_handle();
    let pump_link = DriverPump(claim.driver_handle(), None);
    let (actions, entropy) = new_session_in_slot(claim, || params(zid), CoopTime::new(runtime));
    (actions, entropy, pump_link, sender)
}

/// The `on_event` an end's pump is driven with.
type OnEvent = Box<dyn FnMut(IterationEvent<'_, '_>)>;

/// The application layer of the acceptor: an observer with a declaration observer
/// that counts what the peer declared and undeclared.
fn application(actions: &Handle) -> (OnEvent, Rc<RefCell<ApplicationLayerObserver>>, Arc<Told>) {
    let told = Arc::new(Told::default());
    let observer = Rc::new(RefCell::new(ApplicationLayerObserver::new()));
    {
        let mut observer = observer.borrow_mut();
        let seen = told.clone();
        observer.with_app(|app_half| {
            app_half
                .remote_subscribers
                .on_subscriber_declared_sink(BoxedDeclSink::new(move |decl: &dyn DeclView| {
                    seen.declared.fetch_add(1, Ordering::SeqCst);
                    seen.declared_id.store(decl.id() as usize, Ordering::SeqCst);
                }))
                .expect("install the declaration observer")
        });
        let seen = told.clone();
        observer.with_app(|app_half| {
            app_half
                .remote_subscribers
                .on_subscriber_undeclared_sink(BoxedUndeclSink::new(move |id: u64| {
                    seen.undeclared.fetch_add(1, Ordering::SeqCst);
                    seen.undeclared_id.store(id as usize, Ordering::SeqCst);
                }))
                .expect("install the undeclaration observer")
        });
    }
    (
        Box::new(app_layer::dispatch_to(observer.clone(), actions.clone())),
        observer,
        told,
    )
}

/// Both ends established over the loopback, each driven by its own pump.
fn establish(link: &Rc<LwipLink>, runtime: &Rt, port: u16) -> (End, End) {
    let stack = lwip_link::stack(link);
    let (acceptor_end, initiator_end) = lwip_link::pair(link, port);
    let (a_actions, a_entropy, a_link, a_sender) = create(&stack, runtime, acceptor_end, 0xa1);
    let (i_actions, i_entropy, i_link, i_sender) = create(&stack, runtime, initiator_end, 0xb1);
    let (a_on_event, a_observer, a_told) = application(&a_actions);
    let (i_on_event, i_observer, i_told) = application(&i_actions);
    let mut acceptor = End {
        pump: SessionPump::try_new(
            runtime.clone(),
            a_link,
            a_actions.clone(),
            a_entropy,
            config(SessionRole::Acceptor),
        )
        .expect("the heap has room"),
        actions: a_actions,
        on_event: a_on_event,
        observer: a_observer,
        told: a_told,
        sender: a_sender,
    };
    let mut initiator = End {
        pump: SessionPump::try_new(
            runtime.clone(),
            i_link,
            i_actions.clone(),
            i_entropy,
            config(SessionRole::Initiator),
        )
        .expect("the heap has room"),
        actions: i_actions,
        on_event: i_on_event,
        observer: i_observer,
        told: i_told,
        sender: i_sender,
    };
    for _ in 0..64 {
        initiator.step();
        acceptor.step();
        if acceptor.actions.is_established() && initiator.actions.is_established() {
            break;
        }
    }
    assert!(
        acceptor.actions.is_established() && initiator.actions.is_established(),
        "the pair established over the loopback"
    );
    // A turn each way settles whatever the last handshake turn left in flight.
    for _ in 0..4 {
        initiator.step();
        acceptor.step();
    }
    (acceptor, initiator)
}

/// A reliable Frame at `sn` carrying `payload`, with `chain` as its own extension
/// chain (the Z flag set when there is one): the header, the SN as a VLE (seven
/// bits a byte, low first, the top bit saying another follows), the chain, the
/// payload.
fn frame_wire(sn: u64, chain: &[u8], payload: &[u8]) -> Vec<u8> {
    let z = if chain.is_empty() {
        0
    } else {
        wire_const::FLAG_T_Z
    };
    let mut wire = vec![wire_const::T_MID_FRAME | wire_const::FLAG_T_FRAME_R | z];
    let mut rest = sn;
    while rest >= 0x80 {
        wire.push((rest as u8 & 0x7f) | 0x80);
        rest >>= 7;
    }
    wire.push(rest as u8);
    wire.extend_from_slice(chain);
    wire.extend_from_slice(payload);
    wire
}

/// The kinds of record this file sends, as the bytes of one network message.
mod record {
    use wz_codecs::wire_const;
    use wz_session_core::interest_build::{build_interest_final, build_interest_subscribers};
    use wz_session_core::response_final_build::build_response_final;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::wire_id::{ExprId, RequestId};

    /// `value` as the protocol's variable-length integer, onto `wire`.
    fn vle(wire: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            wire.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
        wire.push(value as u8);
    }

    /// A `Declare` as zenoh writes it around `body`: the envelope's header with the flag of its
    /// extension chain, the one `ext_qos` of a declaration (id 1 in a z64, priority Control and
    /// congestion control Block: `0x08`), then the declaration.
    fn declare_bytes(body: &[u8]) -> Vec<u8> {
        let mut wire = vec![wire_const::N_MID_DECLARE | 0x80, 0x21, 0x08];
        wire.extend_from_slice(body);
        wire
    }

    /// The bytes of an owned `Interest`.
    fn interest_bytes(
        interest: &wz_session_core::transport_profile::owned::InterestOwned,
    ) -> Vec<u8> {
        interest
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec()
    }

    /// The key `suffix` after the keyexpr id `mapping` (0 for a literal key), as a declaration
    /// names it: the id, the suffix's length, the suffix.
    fn key(body: &mut Vec<u8>, mapping: ExprId, suffix: &str) {
        vle(body, u64::from(mapping));
        vle(body, suffix.len() as u64);
        body.extend_from_slice(suffix.as_bytes());
    }

    /// A `DeclKexpr` binding `id` to `suffix`: its header carries `N`, the key's suffix.
    pub fn alias(id: ExprId, suffix: &str) -> Vec<u8> {
        let mut body = vec![wire_const::D_MID_KEXPR | wire_const::FLAG_D_N];
        vle(&mut body, u64::from(id));
        key(&mut body, 0, suffix);
        declare_bytes(&body)
    }

    /// A `DeclSubscriber` of `id` on the literal `suffix`.
    pub fn subscriber(id: u64, suffix: &str) -> Vec<u8> {
        subscriber_on_alias(id, 0, suffix)
    }

    /// A `DeclSubscriber` of `id` on `suffix` under the alias `mapping`: its header carries
    /// `N`, the key's suffix, and `M` (`0x40`), a key of the sender's own table.
    pub fn subscriber_on_alias(id: u64, mapping: ExprId, suffix: &str) -> Vec<u8> {
        let mut body = vec![wire_const::D_MID_SUBSCRIBER | wire_const::FLAG_D_N | 0x40];
        vle(&mut body, id);
        key(&mut body, mapping, suffix);
        declare_bytes(&body)
    }

    /// An `UndeclSubscriber` of `id`.
    pub fn undeclare_subscriber(id: u64) -> Vec<u8> {
        let mut body = vec![wire_const::D_MID_UNDECL_SUBSCRIBER];
        vle(&mut body, id);
        declare_bytes(&body)
    }

    /// A `DeclFinal`.
    pub fn declare_final() -> Vec<u8> {
        declare_bytes(&[wire_const::D_MID_FINAL])
    }

    /// A subscriber `Interest` on the literal `suffix`, for the current
    /// subscribers, the future ones, or both.
    pub fn interest_subscribers(id: u64, suffix: &str, current: bool, future: bool) -> Vec<u8> {
        interest_bytes(
            &build_interest_subscribers(id, current, future, 0, Some(suffix)).expect("an Interest"),
        )
    }

    /// The `Interest` that cancels `id`.
    pub fn interest_final(id: u64) -> Vec<u8> {
        interest_bytes(&build_interest_final(id))
    }

    /// A `ResponseFinal` of request `rid`.
    pub fn response_final(rid: RequestId) -> Vec<u8> {
        fn bytes(done: &wz_session_core::transport_profile::owned::ResponseFinalOwned) -> Vec<u8> {
            done.try_as_borrowed()
                .expect("a borrowed view")
                .encode_to_vec()
        }
        bytes(&build_response_final(rid, QosLevel::default()))
    }

    /// An Oam of id `id` with the UNIT body.
    pub fn oam(id: u64) -> Vec<u8> {
        use wz_codecs::lent::Oam;
        Oam {
            id,
            ..Oam::default()
        }
        .encode_to_vec()
    }

    /// A Response, which this build has no decoder for.
    #[cfg(not(any(feature = "codec-response", feature = "query-queryable")))]
    pub(super) fn of_a_kind_not_read() -> Vec<u8> {
        vec![0x1B, 0x01, 0x02, 0x03]
    }
}

/// The cost of one acceptor iteration that reads `wire`, and the number of
/// iterations the session survived (a refused frame ends the session).
fn read(
    measure: &Measurement,
    acceptor: &mut End,
    initiator: &End,
    what: &str,
    wire: &[u8],
) -> usize {
    let sent = initiator.sender.send_blocking(wire, Reliability::Reliable);
    assert_eq!(
        sent,
        LinkSendOutcome::Sent,
        "{what}: the frame left the socket"
    );
    let (finished, allocations): (Option<DriverOutcome>, usize) =
        measure.count(what, || acceptor.pump.step(&mut acceptor.on_event));
    assert!(finished.is_none(), "{what}: the acceptor ended on the turn");
    println!("{what}: {allocations} allocation(s)");
    allocations
}

/// The initiator's next reliable transmit SN.
fn next_sn(initiator: &End) -> u64 {
    wz_session_core::sn::to_wire(initiator.actions.next_outbound_frame_sn(
        wz_session_core::qos::Priority::DEFAULT,
        true,
        initiator.actions.negotiated_sn_mask(),
    ))
}

/// The initiator's next best-effort transmit SN.
fn next_best_effort_sn(initiator: &End) -> u64 {
    wz_session_core::sn::to_wire(initiator.actions.next_outbound_frame_sn(
        wz_session_core::qos::Priority::DEFAULT,
        false,
        initiator.actions.negotiated_sn_mask(),
    ))
}

/// [`frame_wire`] on the best-effort channel: the same Frame with its `R` flag clear.
fn best_effort_frame_wire(sn: u64, payload: &[u8]) -> Vec<u8> {
    let mut wire = frame_wire(sn, &[], payload);
    wire[0] &= !wire_const::FLAG_T_FRAME_R;
    wire
}

/// One record in one frame, at the next SN, sent from the initiator and read by
/// one acceptor iteration. Returns that iteration's allocations.
fn one_record(
    measure: &Measurement,
    acceptor: &mut End,
    initiator: &End,
    sn: &Cell<u64>,
    what: &str,
    record: &[u8],
) -> usize {
    let at = sn.get();
    sn.set(at + 1);
    read(
        measure,
        acceptor,
        initiator,
        what,
        &frame_wire(at, &[], record),
    )
}

/// The most the session's reply sink may allocate to answer a CURRENT interest: the
/// drain of the staged answer, not the receive of the interest, and the one
/// allocation a frame of control records is allowed.
const ANSWER_BUILD_ALLOCATIONS: usize = 1;

/// A frame of every control kind this file sends costs the heap nothing on the slot
/// profile, and each record does what it did.
#[test]
fn a_control_record_lent_in_place_costs_the_heap_nothing_and_does_its_work() {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    static RUNTIME: wz_runtime_coop::RuntimeCell<Frozen, 1, 64, 1> =
        wz_runtime_coop::RuntimeCell::new();
    let runtime = RUNTIME
        .start::<Body>(Frozen)
        .expect("the runtime is started once");
    let (mut acceptor, initiator) = establish(&link, &runtime, 7731);

    let measure = Measurement::new();
    let sn = Cell::new(next_sn(&initiator));
    let wrong: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let check = |what: &str, allocations: usize| {
        if allocations != 0 {
            wrong
                .borrow_mut()
                .push(format!("{what}: {allocations} allocation(s)"));
        }
    };

    // An alias, then a declaration NAMING the alias: the declaration reaches the
    // observer under the keyexpr the alias stands for, which it cannot do unless
    // the alias was absorbed.
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a DeclKexpr",
        &record::alias(5, "ctl/area"),
    );
    check("a DeclKexpr", n);
    assert_eq!(
        acceptor
            .observer
            .borrow()
            .face_ref()
            .subscribers
            .alias_count(),
        1,
        "the alias was bound"
    );

    let told = acceptor.told.clone();
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a DeclSubscriber on an alias",
        &record::subscriber_on_alias(9, 5, "/x"),
    );
    check("a DeclSubscriber on an alias", n);
    assert_eq!(
        (
            told.declared.load(Ordering::SeqCst),
            told.declared_id.load(Ordering::SeqCst)
        ),
        (1, 9),
        "(declarations the application was told of, the id of the last)"
    );

    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a literal DeclSubscriber",
        &record::subscriber(11, "ctl/lit"),
    );
    check("a literal DeclSubscriber", n);
    assert_eq!(
        told.declared.load(Ordering::SeqCst),
        2,
        "the second declaration"
    );

    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "an UndeclSubscriber",
        &record::undeclare_subscriber(9),
    );
    check("an UndeclSubscriber", n);
    assert_eq!(
        (
            told.undeclared.load(Ordering::SeqCst),
            told.undeclared_id.load(Ordering::SeqCst)
        ),
        (1, 9),
        "(withdrawals the application was told of, the id of the last)"
    );

    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a DeclFinal",
        &record::declare_final(),
    );
    check("a DeclFinal", n);

    // A FUTURE-only interest is kept and answers nothing, so its window is the
    // receive alone. The interest that also asks for the CURRENT subscribers is
    // answered with the terminating `Final` the session stages and sends in the same
    // turn; that answer is built by the session's reply sink as an owned `Declare`
    // (one allocation, `declare_envelope_extensions`), the drain of the staging and not the
    // receive, which is the interface the carry names. The receive of the same
    // record is what this file claims.
    let interests_before = acceptor
        .observer
        .borrow()
        .face_ref()
        .subscribers
        .interest_count();
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a future subscriber Interest",
        &record::interest_subscribers(21, "ctl/**", false, true),
    );
    check("a future subscriber Interest", n);
    assert_eq!(
        acceptor
            .observer
            .borrow()
            .face_ref()
            .subscribers
            .interest_count(),
        interests_before + 1,
        "the interest was kept"
    );
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "an Interest cancelling it",
        &record::interest_final(21),
    );
    check("an Interest cancelling it", n);
    assert_eq!(
        acceptor
            .observer
            .borrow()
            .face_ref()
            .subscribers
            .interest_count(),
        interests_before,
        "the interest was retired"
    );
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a current subscriber Interest",
        &record::interest_subscribers(22, "ctl/**", true, true),
    );
    if n > ANSWER_BUILD_ALLOCATIONS {
        wrong.borrow_mut().push(format!(
            "a current subscriber Interest: {n} allocation(s); the receive costs none and \
             the answer's owned build at most {ANSWER_BUILD_ALLOCATIONS}"
        ));
    }
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "an Interest cancelling that one",
        &record::interest_final(22),
    );
    check("an Interest cancelling that one", n);

    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a ResponseFinal",
        &record::response_final(77),
    );
    check("a ResponseFinal", n);
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "an Oam",
        &record::oam(3),
    );
    check("an Oam", n);
    #[cfg(not(any(feature = "codec-response", feature = "query-queryable")))]
    {
        let n = one_record(
            &measure,
            &mut acceptor,
            &initiator,
            &sn,
            "a message of a kind not read",
            &record::of_a_kind_not_read(),
        );
        check("a message of a kind not read", n);
    }

    // Several kinds in ONE frame, in wire order: the same costs, and each does its
    // work (the declaration is told, then withdrawn).
    let before = (
        told.declared.load(Ordering::SeqCst),
        told.undeclared.load(Ordering::SeqCst),
    );
    let mut batch = Vec::new();
    batch.extend_from_slice(&record::subscriber(31, "ctl/batch"));
    batch.extend_from_slice(&record::declare_final());
    batch.extend_from_slice(&record::undeclare_subscriber(31));
    batch.extend_from_slice(&record::oam(4));
    let n = one_record(
        &measure,
        &mut acceptor,
        &initiator,
        &sn,
        "a mixed frame",
        &batch,
    );
    check("a mixed frame", n);
    assert_eq!(
        (
            told.declared.load(Ordering::SeqCst) - before.0,
            told.undeclared.load(Ordering::SeqCst) - before.1
        ),
        (1, 1),
        "(declared, withdrawn) by one frame of four records"
    );

    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A frame that carries a transport extension chain of its own costs the heap
/// nothing whatever kind of record is in it. The chain is owned only for a record
/// that is handed over OWNED, and on the slot profile no record is: before the
/// control kinds were lent, the first Declare, Interest or Oam of a chained frame
/// made the chain a `Vec` of owned entries.
#[test]
fn a_frame_chain_is_owned_by_no_record_of_the_slot_profile() {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    static RUNTIME: wz_runtime_coop::RuntimeCell<Frozen, 1, 64, 1> =
        wz_runtime_coop::RuntimeCell::new();
    let runtime = RUNTIME
        .start::<Body>(Frozen)
        .expect("the runtime is started once");
    let (mut acceptor, initiator) = establish(&link, &runtime, 7733);
    let measure = Measurement::new();
    // Ids 5 and 6, unit encoded, M clear; the first carries the chain flag.
    const CHAIN: [u8; 2] = [0x80 | 0x05, 0x06];
    let first = next_sn(&initiator);
    let mut costs: Vec<(&str, usize)> = Vec::new();
    let told = acceptor.told.clone();
    let before = told.declared.load(Ordering::SeqCst);
    for (at, (what, record)) in (first..).zip([
        ("a DeclSubscriber", record::subscriber(51, "chain/a")),
        ("an Oam", record::oam(9)),
        ("a ResponseFinal", record::response_final(3)),
        ("an Interest", record::interest_final(8)),
    ]) {
        let wire = frame_wire(at, &CHAIN, &record);
        costs.push((what, read(&measure, &mut acceptor, &initiator, what, &wire)));
    }
    assert_eq!(
        told.declared.load(Ordering::SeqCst) - before,
        1,
        "the declaration in a chained frame reached the application"
    );
    let wrong: Vec<String> = costs
        .iter()
        .filter(|(_, n)| *n != 0)
        .map(|(what, n)| format!("{what} in a chained frame: {n} allocation(s)"))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// One datagram of two Frames, the second behind its own header, as a sender puts a message of
/// the other reliability into the open batch. The walk of the first Frame's records ends at the
/// second header, and the second Frame is the next unit of the datagram. A Frame the SN gate
/// refuses is dropped with its records, and the Frame behind it is still read, as upstream drains
/// a refused Frame's reader and reads the batch on.
///
/// The datagram is read on where it lies, in the iteration that received it, on this build with an
/// allocator as on one with none (`slot_frames_without_alloc`): nothing of it is parked as a copy
/// for a later iteration, so the next step tells the application nothing more.
#[test]
fn a_datagram_of_two_frames_is_read_frame_by_frame() {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    static RUNTIME: wz_runtime_coop::RuntimeCell<Frozen, 1, 64, 1> =
        wz_runtime_coop::RuntimeCell::new();
    let runtime = RUNTIME
        .start::<Body>(Frozen)
        .expect("the runtime is started once");
    let (mut acceptor, initiator) = establish(&link, &runtime, 7734);
    let measure = Measurement::new();
    let told = acceptor.told.clone();
    let before = told.declared.load(Ordering::SeqCst);
    let declared = || {
        (
            told.declared.load(Ordering::SeqCst) - before,
            told.declared_id.load(Ordering::SeqCst),
        )
    };

    let reliable = next_sn(&initiator);
    let best_effort = next_best_effort_sn(&initiator);
    let mut wire = frame_wire(reliable, &[], &record::subscriber(61, "two/a"));
    wire.extend_from_slice(&best_effort_frame_wire(
        best_effort,
        &record::subscriber(62, "two/b"),
    ));
    let _ = read(
        &measure,
        &mut acceptor,
        &initiator,
        "a reliable and a best-effort Frame in one datagram",
        &wire,
    );
    assert_eq!(
        declared(),
        (2, 62),
        "(declarations told, the id of the last): each Frame's record, the reliable one first"
    );
    acceptor.step();
    assert_eq!(declared(), (2, 62), "nothing was parked for the next step");

    // The reliable Frame again, at the SN already read: a duplicate the gate refuses.
    let mut wire = frame_wire(reliable, &[], &record::subscriber(63, "two/c"));
    wire.extend_from_slice(&best_effort_frame_wire(
        next_best_effort_sn(&initiator),
        &record::subscriber(64, "two/d"),
    ));
    let _ = read(
        &measure,
        &mut acceptor,
        &initiator,
        "a best-effort Frame behind a refused one",
        &wire,
    );
    assert_eq!(
        declared(),
        (3, 64),
        "(declarations told, the id of the last): the refused Frame's record is not told, the \
         record of the Frame behind it is"
    );
    acceptor.step();
    assert_eq!(declared(), (3, 64), "nothing was parked for the next step");
}

/// The SEND side of the same records, measured and not claimed. A session sends a
/// control record by building an owned message (the declaration's record, `interest_build`,
/// `response_final_build`) and encoding it into the slot its link lends; the encode
/// is free, the owned message is what allocates (its extension chain is a heap
/// list). These are the counts of that build for the three records the slot profile
/// node sends, and each is an UPPER BOUND that the step which gives those senders a
/// borrowed builder lowers: the carry names the interface. A send that costs MORE
/// than its bound is a regression of the owned build and fails here.
#[test]
fn what_the_owned_builders_of_the_control_sends_cost_is_bounded() {
    /// `send_declare_subscriber`: the owned keyexpr suffix text, the owned
    /// envelope chain, and the keyexpr the session reconstructs for its
    /// reconnect cache.
    const DECLARE_SUBSCRIBER: usize = 3;
    /// `send_response_final`: the `ResponseFinalOwned`'s extension chain.
    const RESPONSE_FINAL: usize = 1;

    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    static RUNTIME: wz_runtime_coop::RuntimeCell<Frozen, 1, 64, 1> =
        wz_runtime_coop::RuntimeCell::new();
    let runtime = RUNTIME
        .start::<Body>(Frozen)
        .expect("the runtime is started once");
    let (mut acceptor, mut initiator) = establish(&link, &runtime, 7732);

    let measure = Measurement::new();
    let mut costs: Vec<(&str, usize, usize)> = Vec::new();

    let (sent, n) = measure.count("send_declare_subscriber", || {
        initiator.actions.send_declare_subscriber(
            41,
            wz_session_core::named_key::NamedKey::literal("tx/k").expect("a key"),
        )
    });
    sent.expect("the declaration leaves");
    costs.push(("send_declare_subscriber", n, DECLARE_SUBSCRIBER));
    acceptor.step();
    initiator.step();
    assert_eq!(
        acceptor.told.declared_id.load(Ordering::SeqCst),
        41,
        "the declaration reached the acceptor's application"
    );

    let ((), n) = measure.count("send_response_final", || {
        initiator
            .actions
            .send_response_final(7, wz_session_core::sample::QosLevel::default())
    });
    costs.push(("send_response_final", n, RESPONSE_FINAL));
    acceptor.step();

    let mut wrong = Vec::new();
    for (what, n, bound) in costs {
        println!("{what}: {n} allocation(s) (bound {bound})");
        if n > bound {
            wrong.push(format!("{what}: {n} allocation(s), bound {bound}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
