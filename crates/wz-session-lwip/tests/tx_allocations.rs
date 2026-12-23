// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one OUTBOUND message costs the heap on the MCU session, counted
//! (fixed-memory step S4, ARCHITECTURE section 9.1).
//!
//! A real session pair over the host lwIP loopback, an initiator and an
//! acceptor, each over a socket whose driver LENDS the slot it reserves for its
//! link, out of which the send copies the datagram into the pbuf lwIP sends. The
//! messages a session sends, each run on its own under a counting
//! `#[global_allocator]`:
//!
//! - the four handshake messages, InitSyn, InitAck, OpenSyn and OpenAck, each
//!   sent by the FSM action that sends it (`SessionFsmUnicastActions`), on a
//!   session prepared the way the handshake prepares it, so what the window sees
//!   is the encode and the send and nothing of the receive that led up to it;
//! - a Close, from both of the senders that emit one;
//! - a KeepAlive;
//! - a Put, steady state, at several payload sizes.
//!
//! With `tx-lend-only` (the MCU profile's: every frame is encoded into a slot the
//! link lends) every one of them must cost the heap NOTHING. Without it (the
//! profile every packaged image and the AP run today) each must cost it
//! something, and that half is the instrument's own control: a count that read
//! zero on the path that is known to build a vector would prove nothing about
//! the path that is meant not to. A KeepAlive and a Close cost the heap nothing
//! on either profile: the one is a constant byte, and the other is written on
//! the stack and copied in behind what the link holds
//! (`SessionLinkActions::send_close_bytes`).
//!
//! Either way the bytes that reach the peer are the bytes the heap encoder
//! writes for the same message (`encode_init_with_role`, `encode_open_with_role`,
//! `encode_close`): the lend changes where the frame is written and nothing on
//! the wire.
//!
//! With `tx-lend-only` the refusal is witnessed too. A send for which the link
//! lends no slot (the driver's one slot out) or that is past the link's
//! budget with no fragmentation to cut it up in is an explicit
//! `LinkRefused(NoTxSlot | Oversize)`, counted in `tx_refusals()`, with nothing
//! on the wire, nothing allocated, and no slot lost: the next send finds one.
//!
//! The count is ATTRIBUTED to the measurement's own thread, as the AP datagram
//! suites attribute theirs (`datagram_rx_pool_allocations`): a measurement owns
//! a tally, its thread works for it, and an allocation counts only when the
//! thread that makes it works for a measurement whose window is open. libtest
//! starts, reports and fails tests on threads of its own, and none of those
//! works for a measurement, so none can move a number. lwIP is process-global,
//! so every test holds the harness's lock for its whole body
//! (`lwip_test_link`'s guard, which is also this binary's SERIAL lock), runtime
//! start included. The two controls at the end pin both halves of the
//! attribution.
//!
//! Host-test level: no board runs it, and the stack depth of the lent encode is
//! not measured here.

// Not on the `session-slot` profile, whose sessions are made in a slot and not
// through the `Rc` seams this file builds them with: `session_slot_allocations`
// counts that profile's, send path included.
#![cfg(not(feature = "session-slot"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use wz_link_lwip::LwipLink;
use wz_runtime_coop::session_drive::{Locator, SessionDatagramLink, SessionLinks};
use wz_runtime_coop::{ClockSource, CoopRuntime, CoopTime};
use wz_session_core::close_reason::CloseReason;
use wz_session_core::ext_chain_role::ExtChainRole;
use wz_session_core::handshake_encode::{encode_close, encode_keep_alive};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::policy::EstablishmentFailure;
use wz_session_core::session_actions::SessionActionsBinding;
use wz_session_core::session_fsm_unicast::SessionFsmUnicastActions;
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_core::WhatAmI;
use wz_session_lwip::{lwip_ip_links, session_actions, LwipIpLinks, LwipLinkParts, LwipLinks};

/// Counts the allocations of the measurement the allocating thread works for.
struct CountingAllocator;

/// One measurement's count: whether its window is open, and what its threads
/// allocated while it was.
struct Tally {
    open: AtomicBool,
    allocations: AtomicUsize,
}

thread_local! {
    /// The measurement this thread works for, if any. `const` initialisation of
    /// a destructor-free type, so reading it from inside `alloc` cannot itself
    /// allocate.
    static OWNER: Cell<Option<&'static Tally>> = const { Cell::new(None) };
}

/// One allocation, counted against the allocating thread's measurement when
/// that measurement's window is open.
fn count_one() {
    if let Some(tally) = OWNER.with(Cell::get) {
        if tally.open.load(Ordering::SeqCst) {
            tally.allocations.fetch_add(1, Ordering::SeqCst);
        }
    }
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a read
// of a thread-local without a destructor and an atomic bump, neither of which
// allocates or unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_one();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_one();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_one();
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// A measurement owned by the test thread that made it, with a tally of its own.
struct Measurement {
    tally: &'static Tally,
}

impl Measurement {
    /// The calling thread works for the new measurement until it drops. The tally
    /// is leaked, a few bytes per test, so a thread that outlives the
    /// measurement and still reads it never reads freed memory.
    fn new() -> Self {
        let tally: &'static Tally = Box::leak(Box::new(Tally {
            open: AtomicBool::new(false),
            allocations: AtomicUsize::new(0),
        }));
        OWNER.with(|owner| owner.set(Some(tally)));
        Self { tally }
    }

    /// Run `f` and return its result with the allocations this measurement's
    /// threads made while it ran.
    fn count<R>(&self, f: impl FnOnce() -> R) -> (R, usize) {
        let before = self.tally.allocations.load(Ordering::SeqCst);
        self.tally.open.store(true, Ordering::SeqCst);
        let out = f();
        self.tally.open.store(false, Ordering::SeqCst);
        (out, self.tally.allocations.load(Ordering::SeqCst) - before)
    }
}

impl Drop for Measurement {
    fn drop(&mut self) {
        OWNER.with(|owner| owner.set(None));
    }
}

/// A clock that never moves: no deadline fires, so a send does only what it is
/// asked.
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

fn params(zid: u8) -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: [zid; 4].into(),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 1024,
        lease_ms: 10_000,
        keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
        initial_sn: 0,
        cookie: vec![],
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: wz_session_core::signing_key::SigningKey::new(vec![7u8; 32])
            .expect("key")
            .into(),
        region: None,
    }
}

type Binding = SessionActionsBinding<CoopRuntime<Frozen>, CoopTime<Frozen>>;

/// One end of a session: its actions bundle, and its link, which it owns: the pump that reads
/// what the other end sent and the hold that keeps the socket driver the actions send through.
struct Side {
    actions: wz_runtime_coop::session_runtime::SessionHandle<Frozen>,
    link: LwipLinkParts<Frozen>,
    /// The session's entropy, which the handshake binding this end's machine is driven
    /// through draws from.
    entropy: wz_runtime_coop::session_runtime::SessionEntropy,
}

impl Side {
    /// The socket driver the actions send through, which the refusal tests take every slot from:
    /// reached through the actions' gate, as each of their sends reaches it.
    #[cfg(feature = "tx-lend-only")]
    fn sink(&self) -> &dyn wz_session_core::link::BoxedLinkDriver {
        self.actions
            .link
            .tx
            .hold()
            .expect("the side holds its link")
    }

    /// The FSM's own action methods over this end's bundle, which is how a
    /// handshake message is sent.
    fn fsm(&self) -> Binding {
        Binding::new(self.actions.clone(), self.entropy.clone())
    }

    /// Every datagram that has reached this end, in order. Pumps lwIP's input
    /// path first, as the drive loop does each turn.
    fn received(&self) -> Vec<Vec<u8>> {
        let pump = self.link.pump();
        pump.service();
        let mut out = Vec::new();
        while pump.recv_with(&mut |bytes| out.push(bytes.to_vec())) {}
        out
    }

    /// The one datagram that reached this end.
    fn one(&self) -> Vec<u8> {
        let mut all = self.received();
        assert_eq!(all.len(), 1, "exactly one datagram reached this end");
        all.pop().expect("one")
    }
}

/// The links the test opens: lwIP's heap links over sockets bound by `LwipLinks::new` by
/// default, and with `static-link-storage` over a leaked pool, since a test is host code and
/// may allocate where a firmware declares a `static` pool. The counts below read the send
/// path, which the pool does not touch.
fn new_links(link: Rc<LwipLink>) -> LwipIpLinks {
    #[cfg(not(feature = "static-link-storage"))]
    let net = LwipLinks::new(link);
    #[cfg(feature = "static-link-storage")]
    let net = LwipLinks::new(link, wz_link_lwip::test_bind::session_sockets());
    lwip_ip_links(net)
}

/// An acceptor on `port` and an initiator dialling it.
fn pair(link: &Rc<LwipLink>, port: u16) -> (Side, Side) {
    let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
    let links = new_links(link.clone());

    // Each side owns its link; no window below opens one, so how a link is held moves no count.
    let (_key, link) = session_actions(
        links.open_acceptor(port).expect("bind the acceptor"),
        params(0xa1),
        CoopTime::new(&runtime),
    )
    .expect("the heap has room");
    let acceptor = Side {
        actions: link.actions().clone(),
        link,
        entropy: wz_runtime_coop::session_runtime::SessionEntropy::try_new(Counting(1))
            .expect("the heap has room"),
    };

    let (_key, link) = session_actions(
        links
            .open_initiator(Locator::udp(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                port,
            ))))
            .expect("open the initiator"),
        params(0xb1),
        CoopTime::new(&runtime),
    )
    .expect("the heap has room");
    let initiator = Side {
        actions: link.actions().clone(),
        link,
        entropy: wz_runtime_coop::session_runtime::SessionEntropy::try_new(Counting(2))
            .expect("the heap has room"),
    };
    (acceptor, initiator)
}

/// [`pair`], with the acceptor's link bound to the initiator: the initiator's
/// `InitSyn` has reached it, which is how an acceptor learns its peer. Until
/// then nothing the initiator sends is the acceptor's session's, and nothing the
/// acceptor sends has anywhere to go.
fn bound_pair(link: &Rc<LwipLink>, port: u16) -> (Side, Side) {
    let (acceptor, initiator) = pair(link, port);
    initiator.fsm().send_init_syn();
    assert!(
        wz_session_core::datagram_peer::is_init_syn(&acceptor.one()),
        "the InitSyn binds the acceptor"
    );
    (acceptor, initiator)
}

/// [`bound_pair`], with the initiator established, which is where a data message leaves
/// from: a session lets a Push, a Request or a ResponseFinal through only once its link is
/// established, and refuses one before as `TransportUnavailable`. The initiator enters it
/// through the door the machine's `Established` entry takes
/// (`SessionLinkActions::enter_established`), which also settles its send limits from what
/// it negotiated: its own batch, since it has read no InitAck.
fn established_pair(link: &Rc<LwipLink>, port: u16) -> (Side, Side) {
    let (acceptor, initiator) = bound_pair(link, port);
    initiator.actions.enter_established();
    (acceptor, initiator)
}

/// What every message of a test costs the heap, kept so a test reports ALL of
/// them and not only the first that is wrong: what a message that goes through
/// the heap costs, and what one that goes through a lent slot must, which is
/// nothing. The expectation is the profile's, and each half is the other's
/// control.
#[derive(Default)]
struct Costs {
    wrong: Vec<String>,
}

impl Costs {
    fn check(&mut self, what: &str, allocations: usize) {
        println!("{what}: {allocations} allocation(s)");
        #[cfg(feature = "tx-lend-only")]
        if allocations != 0 {
            self.wrong.push(format!(
                "{what}: {allocations} allocation(s); a lend-only send is encoded into \
                 the slot the link lends and costs the heap nothing"
            ));
        }
        #[cfg(not(feature = "tx-lend-only"))]
        if allocations == 0 {
            self.wrong.push(format!(
                "{what}: 0 allocations; the heap profile builds this message in a \
                 vector, so a zero here means the instrument cannot see it, and a \
                 zero on the lend-only profile would mean nothing"
            ));
        }
    }

    fn finish(self) {
        assert!(self.wrong.is_empty(), "{:#?}", self.wrong);
    }
}

/// The four handshake messages, each sent by the FSM action that sends it.
///
/// The session each one is sent from is prepared the way the handshake prepares
/// it, through the decoder's own entry (`handle_inbound`) and nothing else: the
/// acceptor is told the initiator's InitSyn before its InitAck is sent, and the
/// initiator the InitAck before its OpenSyn. What a window then holds is the
/// encode and the send, and not the receive that led to them, which is a cost
/// the receive path owns.
#[test]
fn every_handshake_message_is_encoded_without_the_heap() {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    let (acceptor, initiator) = pair(&link, 7611);
    let m = Measurement::new();
    let mut costs = Costs::default();

    // InitSyn, the initiator's.
    let ((), n) = m.count(|| initiator.fsm().send_init_syn());
    costs.check("InitSyn", n);
    let init_syn = acceptor.one();
    assert_eq!(
        init_syn,
        initiator
            .actions
            .encode_init_with_role(false, None, ExtChainRole::InitSyn)
            .expect("the heap encoder"),
        "the InitSyn on the wire is the one the heap encoder writes"
    );

    // InitAck, the acceptor's, once it has been told the InitSyn.
    acceptor.actions.admit_init(
        &acceptor
            .actions
            .handle_inbound(&init_syn)
            .expect("the acceptor reads the InitSyn")
            .control_facts(),
    );
    let ((), n) = m.count(|| acceptor.fsm().send_init_ack_with_cookie());
    costs.check("InitAck (cookie minted)", n);
    let init_ack = initiator.one();
    let cookie = match parse_inbound(&init_ack).expect("an InitAck") {
        InboundFrame::Init {
            is_ack: true, body, ..
        } => body
            .cookie
            .as_option()
            .expect("the acceptor minted a cookie")
            .as_slice()
            .to_vec(),
        _ => panic!("the acceptor sent something other than an InitAck"),
    };
    assert_eq!(
        init_ack,
        acceptor
            .actions
            .encode_init_with_role(true, Some(&cookie), ExtChainRole::InitAck)
            .expect("the heap encoder"),
        "the InitAck on the wire is the one the heap encoder writes for the cookie it carries"
    );

    // OpenSyn, the initiator's, once it has read the InitAck (which is where it
    // learns the cookie it echoes and the peer's zid its ring origin derives from).
    initiator.actions.admit_init(
        &initiator
            .actions
            .handle_inbound(&init_ack)
            .expect("the initiator reads the InitAck")
            .control_facts(),
    );
    let ((), n) = m.count(|| initiator.fsm().send_open_syn());
    costs.check("OpenSyn (cookie echoed)", n);
    let open_syn = acceptor.one();
    assert_eq!(
        open_syn,
        initiator
            .actions
            .encode_open_with_role(false, Some(&cookie), ExtChainRole::OpenSyn)
            .expect("the heap encoder"),
        "the OpenSyn on the wire is the one the heap encoder writes"
    );

    // OpenAck, the acceptor's. Its identity of the peer is the InitSyn's, told
    // again, as the OpenSyn's admission restores it from the cookie.
    acceptor.actions.admit_init(
        &acceptor
            .actions
            .handle_inbound(&init_syn)
            .expect("the acceptor reads the InitSyn again")
            .control_facts(),
    );
    let ((), n) = m.count(|| acceptor.fsm().send_open_ack());
    costs.check("OpenAck", n);
    let open_ack = initiator.one();
    assert_eq!(
        open_ack,
        acceptor
            .actions
            .encode_open_with_role(true, None, ExtChainRole::OpenAck)
            .expect("the heap encoder"),
        "the OpenAck on the wire is the one the heap encoder writes"
    );
    costs.finish();
}

/// A Close and a KeepAlive.
///
/// The Close is sent by both of its senders: the public one a host calls to end
/// a session, and the FSM's own `Closing` action, which on this link that reached
/// no session writes one only where `establishment-failure` is
/// `close-with-reason`. A KeepAlive is a one-byte constant array, and a Close is
/// written on the stack and copied in behind what the link holds
/// (`SessionLinkActions::send_close_bytes`): neither costs the heap anything on
/// either profile. Turned red by a Close that builds its frame on the heap.
#[test]
fn a_close_and_a_keep_alive_are_sent_without_the_heap() {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    let (acceptor, initiator) = bound_pair(&link, 7612);
    let m = Measurement::new();

    // The acceptor's link is bound to the initiator, so it has a peer to
    // answer. A KeepAlive from the initiator first, which is the control.
    let (_, n) = m.count(|| {
        initiator
            .actions
            .send_keep_alive(&mut wz_session_core::driver_loop::Unread)
    });
    println!("KeepAlive: {n} allocation(s)");
    assert_eq!(
        n, 0,
        "a keep-alive is a constant byte and costs no allocation"
    );
    assert_eq!(acceptor.one(), encode_keep_alive().to_vec());

    let ((), n) = m.count(|| {
        acceptor
            .actions
            .send_close_with_reason(CloseReason::Generic)
    });
    assert_eq!(
        n, 0,
        "a Close is written on the stack and costs no allocation"
    );
    // The S flag is DERIVED: a session that has not reached Established closes
    // its LINK only (S clear), which is what these two sessions are.
    assert_eq!(
        initiator.one(),
        encode_close(CloseReason::Generic as u8, false).to_vec(),
        "the Close on the wire is the one the heap encoder writes"
    );

    // The reason staged on this link, or the wire's default when none is.
    let staged = acceptor.actions.close_reason().unwrap_or_default() as u8;
    let ((), n) = m.count(|| acceptor.fsm().send_close_frame_with_reason());
    // The acceptor reached no session, so what its Closing action tells the peer is the
    // session's `establishment-failure`: its Close, or the link's end alone, which writes and
    // allocates nothing on either profile.
    match acceptor.actions.params.policy.establishment_failure() {
        EstablishmentFailure::CloseWithReason => {
            assert_eq!(
                n, 0,
                "the Closing action's Close is written on the stack and costs no allocation"
            );
            assert_eq!(
                initiator.one(),
                encode_close(staged, false).to_vec(),
                "the FSM's Close on the wire is the one the heap encoder writes"
            );
        }
        EstablishmentFailure::Fin => {
            assert_eq!(
                n, 0,
                "a link ended with nothing on the wire allocates nothing"
            );
            assert!(
                initiator.received().is_empty(),
                "a link that reached no session is ended with no Close under `fin`"
            );
        }
    }
}

const KEY: &str = "tx/put";

/// The payload of the `i`th Put: bytes no other Put shares.
fn payload_of(i: usize, len: usize) -> Vec<u8> {
    (0..len).map(|b| (i * 31 + b) as u8).collect()
}

/// The (keyexpr suffix, payload) of the one Put a received datagram carries.
fn put_of(datagram: &[u8]) -> (String, Vec<u8>, u64) {
    let InboundFrame::Frame { payload, sn, .. } = parse_inbound(datagram).expect("a Frame") else {
        panic!("a Put leaves as a Frame");
    };
    let messages = parse_frame_payload(&payload).expect("the Frame decodes");
    assert_eq!(messages.len(), 1, "one Put to the Frame");
    let NetworkMessage::Push(push) = &messages[0] else {
        panic!("a Push");
    };
    let wz_codecs::push::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
        panic!("a Put");
    };
    let (id, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(&push.keyexpr.body);
    assert_eq!(id, 0, "a literal keyexpr");
    (
        String::from(suffix.expect("a keyexpr")),
        wz_session_core::put_payload::inline_bytes(put)
            .expect("an inline payload")
            .to_vec(),
        sn,
    )
}

/// A Put, steady state, at several sizes: the frame is encoded into the slot the
/// link lends and costs the heap nothing; every Put arrives at the peer with its
/// keyexpr, its payload, and the next sequence number.
#[test]
fn a_put_is_sent_without_the_heap_at_every_size() {
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    let (acceptor, initiator) = established_pair(&link, 7613);
    let m = Measurement::new();
    let mut costs = Costs::default();

    // The same send, once, before anything is measured: whatever a first use
    // initialises is not what a steady state costs.
    initiator
        .actions
        .send_push_literal(KEY, b"warm", true)
        .expect("the warm-up Put");
    let (_, _, first_sn) = put_of(&acceptor.one());

    for (i, len) in [1usize, 8, 64, 512].into_iter().enumerate() {
        let payload = payload_of(i, len);
        let (sent, n) = m.count(|| initiator.actions.send_push_literal(KEY, &payload, true));
        sent.expect("the Put leaves");
        costs.check(&format!("Put of {len} bytes"), n);
        let (key, got, sn) = put_of(&acceptor.one());
        assert_eq!(key, KEY, "the keyexpr");
        assert_eq!(got, payload, "the payload");
        assert_eq!(sn, first_sn + 1 + i as u64, "the next sequence number");
    }
    costs.finish();
}

/// A ResponseFinal that names a QoS other than the default, the one a queryable sends when the
/// query asked for one: it carries an `ext_qos` extension, which both profiles write from its two
/// numbers into the slot the link lends, with no owned chain, so it costs the heap nothing in
/// either, as a KeepAlive does, and leaves as a lent slot. On the wire it is the ResponseFinal
/// the heap builder makes: the request id and the QoS.
#[cfg(feature = "codec-response-final")]
#[test]
fn a_response_final_with_its_qos_is_sent_without_the_heap() {
    use wz_session_core::declare_ext_qos::{read_response_final_qos, QOS_DECLARE};
    use wz_session_core::sample::QosLevel;

    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    let (acceptor, initiator) = established_pair(&link, 7616);
    let m = Measurement::new();

    assert_ne!(QOS_DECLARE, QosLevel::DEFAULT, "a QoS that is carried");
    let before = initiator.actions.frame_lend_counts();
    let ((), n) = m.count(|| initiator.actions.send_response_final(7, QOS_DECLARE));
    println!("ResponseFinal with its QoS: {n} allocation(s)");
    assert_eq!(n, 0, "a ResponseFinal is written into the lent slot");
    let after = initiator.actions.frame_lend_counts();
    assert_eq!(
        after.slot_frames,
        before.slot_frames + 1,
        "the ResponseFinal left as the slot the link lent"
    );
    assert_eq!(
        after.heap_frames, before.heap_frames,
        "and no frame of it was built on the heap"
    );
    let InboundFrame::Frame { payload, .. } = parse_inbound(&acceptor.one()).expect("a Frame")
    else {
        panic!("a ResponseFinal leaves as a Frame");
    };
    let messages = parse_frame_payload(&payload).expect("the Frame decodes");
    assert_eq!(messages.len(), 1, "one ResponseFinal to the Frame");
    let NetworkMessage::ResponseFinal(response_final) = &messages[0] else {
        panic!("a ResponseFinal");
    };
    assert_eq!(response_final.request_id, 7, "the request it ends");
    assert_eq!(
        read_response_final_qos(response_final),
        QOS_DECLARE,
        "the QoS it was sent with"
    );
}

/// A get that names a QoS other than the default, as a querier's options may: its `ext_qos` is
/// written from the query's borrowed description straight into the slot the link lends
/// (`send_get_parts`), with no owned Request and no extension chain, so it costs the heap nothing
/// in either profile and leaves as a lent slot. On the wire it is the Request the owned builder
/// makes: the request id, the key and the QoS.
#[cfg(feature = "query-queryable")]
#[test]
fn a_get_with_its_qos_is_sent_without_the_heap() {
    use wz_session_core::declare_ext_qos::{read_request_qos, QOS_DECLARE};
    use wz_session_core::query_parts::{GetParts, QueryParts};
    use wz_session_core::sample::QosLevel;
    use wz_session_core::wire_key::WireKey;

    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link = Rc::new(link);
    let (acceptor, initiator) = established_pair(&link, 7617);
    let m = Measurement::new();

    assert_ne!(QOS_DECLARE, QosLevel::DEFAULT, "a QoS that is carried");
    let parts = GetParts {
        rid: 9,
        key: WireKey::literal(KEY).expect("a literal key"),
        query: &QueryParts {
            qos: QOS_DECLARE,
            ..QueryParts::PLAIN
        },
    };
    let before = initiator.actions.frame_lend_counts();
    let (sent, n) = m.count(|| initiator.actions.send_get_parts(parts));
    println!("Get with its QoS: {n} allocation(s)");
    assert_eq!(sent, Ok(()), "the get is sent");
    assert_eq!(n, 0, "a get is written into the lent slot");
    let after = initiator.actions.frame_lend_counts();
    assert_eq!(
        after.slot_frames,
        before.slot_frames + 1,
        "the get left as the slot the link lent"
    );
    assert_eq!(
        after.heap_frames, before.heap_frames,
        "and no frame of it was built on the heap"
    );
    let InboundFrame::Frame { payload, .. } = parse_inbound(&acceptor.one()).expect("a Frame")
    else {
        panic!("a Request leaves as a Frame");
    };
    let messages = parse_frame_payload(&payload).expect("the Frame decodes");
    assert_eq!(messages.len(), 1, "one Request to the Frame");
    let NetworkMessage::Request(request) = &messages[0] else {
        panic!("a Request");
    };
    assert_eq!(request.rid, 9, "the request id its answers name");
    let (id, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(&request.keyexpr.body);
    assert_eq!((id, suffix), (0, Some(KEY)), "the literal key");
    assert_eq!(
        read_request_qos(request),
        QOS_DECLARE,
        "the QoS it was sent with"
    );
}

/// The instrument itself, both halves of its attribution.
///
/// A window counts an allocation the measurement's own thread makes, and one it
/// makes outside the window is not counted; an allocation another thread makes
/// while the window is open is not this measurement's and is not counted.
/// Without the first half every zero above would be a window that sees nothing;
/// without the second a test running beside this one could move a number.
#[test]
fn the_count_sees_its_own_thread_and_only_its_own_thread() {
    let (_serial, _link) = wz_link_lwip::lwip_test_link();
    let m = Measurement::new();

    let (kept, n) = m.count(|| std::hint::black_box(Vec::<u8>::with_capacity(64)));
    assert!(
        n >= 1,
        "an allocation in the window on the measuring thread is counted"
    );
    drop(kept);

    let outside = std::hint::black_box(Vec::<u8>::with_capacity(64));
    let ((), n) = m.count(|| ());
    assert_eq!(n, 0, "an empty window counts nothing");
    drop(outside);

    // The other thread is started, and its handles made, BEFORE the window opens
    // (spawning allocates on the spawning thread, which would be this
    // measurement's own); inside it, this thread only flips a flag and waits for
    // the other to say it allocated.
    let go = std::sync::Arc::new(AtomicBool::new(false));
    let done = std::sync::Arc::new(AtomicBool::new(false));
    let other = {
        let (go, done) = (go.clone(), done.clone());
        std::thread::spawn(move || {
            while !go.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            drop(std::hint::black_box(Vec::<u8>::with_capacity(64)));
            done.store(true, Ordering::SeqCst);
        })
    };
    let ((), n) = m.count(|| {
        go.store(true, Ordering::SeqCst);
        while !done.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
    });
    other.join().expect("the other thread");
    assert_eq!(
        n, 0,
        "an allocation another thread makes while the window is open is not this \
         measurement's"
    );
}

/// The refusal, which is the lend-only profile's answer to "the link lent no
/// slot": explicit, counted, with nothing on the wire, nothing allocated, and no
/// slot lost.
#[cfg(feature = "tx-lend-only")]
mod refusal {
    use super::*;

    use wz_session_core::link::LinkDropCause;
    use wz_session_core::qos::Priority;
    use wz_session_core::send_wire_error::SendWireError;
    use wz_session_core::transport_tx::TxRefusalCounts;

    /// Take every slot the link will lend, and hold them: the link has
    /// `LWIP_LINK_TX_SLOTS` (one, which lwIP copies out at the send), and it is exactly
    /// that full when the next ask is refused, which is the fill-to-N half of the
    /// exhaustion case R5 (the refusals counted below are its N+1).
    fn hold_every_slot(side: &Side) -> Vec<wz_session_core::link::TxLent> {
        let mut held = Vec::new();
        while let Some(lent) = side.sink().tx_lend(8, Priority::DEFAULT) {
            held.push(lent);
            assert!(
                held.len() <= wz_session_lwip::datagram::LWIP_LINK_TX_SLOTS,
                "the link lends a bounded number of slots"
            );
        }
        assert_eq!(
            held.len(),
            wz_session_lwip::datagram::LWIP_LINK_TX_SLOTS,
            "the link lends exactly the slots its stack gave it"
        );
        held
    }

    /// With every slot out, a Put, an InitSyn and a Close are each refused, and
    /// counted; with them given back the next Put leaves, and every slot can be
    /// taken again. The Close comes last: it closes the link's send gate as it is
    /// handed over, whether or not a slot took it, so nothing leaves behind it.
    #[test]
    fn a_send_for_which_no_slot_is_lent_is_refused_counted_and_loses_no_slot() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let link = Rc::new(link);
        let (acceptor, initiator) = established_pair(&link, 7614);
        let m = Measurement::new();
        assert_eq!(initiator.actions.tx_refusals(), TxRefusalCounts::default());

        let held = hold_every_slot(&initiator);

        let (sent, n) = m.count(|| initiator.actions.send_push_literal(KEY, b"refused", true));
        assert_eq!(
            sent,
            Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot)),
            "a Put with no slot to encode into is an explicit refusal"
        );
        assert_eq!(n, 0, "and the refusal allocates nothing");

        let ((), n) = m.count(|| initiator.fsm().send_init_syn());
        assert_eq!(n, 0, "a refused InitSyn allocates nothing");

        assert_eq!(
            initiator.actions.tx_refusals(),
            TxRefusalCounts {
                no_slot: 2,
                oversize: 0
            },
            "the two refusals are counted, by cause"
        );
        assert!(
            acceptor.received().is_empty(),
            "a refused send puts nothing on the wire"
        );

        for lent in held {
            initiator.sink().tx_slot_abort(lent.grant.slot);
        }
        let (sent, n) = m.count(|| initiator.actions.send_push_literal(KEY, b"leaves", true));
        sent.expect("with the slots given back the next Put leaves");
        assert_eq!(n, 0, "and costs the heap nothing");
        let (key, got, _) = put_of(&acceptor.one());
        assert_eq!((key.as_str(), got.as_slice()), (KEY, &b"leaves"[..]));
        assert_eq!(
            initiator.actions.tx_refusals().no_slot,
            2,
            "a send that found a slot is not counted as a refusal"
        );

        // Every slot comes back: the refusals and the Put that left lost none.
        let held = hold_every_slot(&initiator);
        let ((), n) = m.count(|| {
            initiator
                .actions
                .send_close_with_reason(CloseReason::Generic)
        });
        assert_eq!(n, 0, "a refused Close allocates nothing");
        assert_eq!(
            initiator.actions.tx_refusals().no_slot,
            3,
            "the refused Close is counted with the others"
        );
        assert!(
            acceptor.received().is_empty(),
            "a refused Close puts nothing on the wire"
        );
        for lent in held {
            initiator.sink().tx_slot_abort(lent.grant.slot);
        }
        assert_eq!(
            initiator.actions.send_push_literal(KEY, b"behind", true),
            Err(SendWireError::TransportUnavailable),
            "the Close closed the send gate, so no Put leaves behind it"
        );
        // A Close is tried once, as zenoh-pico's is (`_z_unicast_send_close` hands its one
        // flush's error back, and the lease's close drops it and clears the transport): one
        // refused is not sent again once the slots come back.
        assert!(
            acceptor.received().is_empty(),
            "a refused Close is not sent again later"
        );
    }

    /// A Put past the budget the session negotiated cannot be cut into a chain on
    /// a profile with no fragmentation, and is not sent whole on the heap either:
    /// it is refused as oversize, counted, and the slot it was lent is given
    /// back.
    #[cfg(not(feature = "transport-fragmentation"))]
    #[test]
    fn a_put_past_the_budget_is_refused_as_oversize_and_gives_its_slot_back() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let link = Rc::new(link);
        let (acceptor, initiator) = established_pair(&link, 7615);
        let m = Measurement::new();

        // The batch the pair negotiates is 1024 bytes, so a payload past it is
        // past the budget whatever else the frame carries.
        let payload = payload_of(0, 1500);
        let (sent, n) = m.count(|| initiator.actions.send_push_literal(KEY, &payload, true));
        assert_eq!(
            sent,
            Err(SendWireError::LinkRefused(LinkDropCause::Oversize)),
            "a Put past the budget, with nothing to cut it into, is refused as oversize"
        );
        assert_eq!(n, 0, "and the refusal allocates nothing");
        assert_eq!(
            initiator.actions.tx_refusals(),
            TxRefusalCounts {
                no_slot: 0,
                oversize: 1
            }
        );
        assert!(acceptor.received().is_empty(), "nothing reached the wire");

        // The slot that refusal took was given back: it is lent again.
        let held = hold_every_slot(&initiator);
        assert_eq!(
            held.len(),
            wz_session_lwip::datagram::LWIP_LINK_TX_SLOTS,
            "the refused send left every slot the link has"
        );
        for lent in held {
            initiator.sink().tx_slot_abort(lent.grant.slot);
        }
        initiator
            .actions
            .send_push_literal(KEY, b"fits", true)
            .expect("a Put that fits leaves");
        assert_eq!(put_of(&acceptor.one()).1, b"fits".to_vec());
    }
}
