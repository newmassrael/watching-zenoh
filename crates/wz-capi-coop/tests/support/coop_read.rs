// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine behind the C ABI (`wz-capi-coop`), opened over a link the harness
//! holds and read as a C program reads it (`SessionDrive::read`, zenoh-pico's `zp_read`): a far
//! end answers its dial's handshake, a subscriber and a queryable are declared on every key, and
//! every unit the fuzzer writes reaches the engine afterwards as a datagram from that peer. The
//! engine's read steps its session over the receive in place, the delivery lane that hands
//! samples to the subscriber's callback, and the queryable's answers.
//!
//! Input: one byte of arguments, then the units (`wz_host_test_support::fed_input::units`).
//!
//! | byte | argument |
//! |------|----------|
//! | 0    | the milliseconds the clock moves between two units |
//!
//! Held beside not crashing:
//!
//! - the handshake the harness answers opens the engine to the far end, so every input reaches
//!   an open session (a failure here is the harness's, and every input shows it);
//! - every sample handed to the subscriber names a key;
//! - the live heap grows by less than `GROWTH_LIMIT` while the engine reads the input.
//!
//! One body for two callers: the engine's own test (`tests/fuzz_coop_read.rs`), which runs the
//! inputs that once failed, and the fuzz target `coop_read`, which reads this file. The open over
//! the fed link ([`open`]) has a third, `tests/no_declare.rs`, which keeps what the session sends.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use wz_capi_coop::arena::{
    admitted_faces, admitted_handshakes, AllocatorMemory, AnyMemory, OpenStorage, PlanFrom,
};
use wz_capi_coop::open_source::{Counted, OpenInput, RowText};
use wz_capi_coop::{CoopConfig, EngineHold, OpenAsks, OpenKeyIds, Session};
use wz_capi_port::{
    ListenerAsk, PeerLists, QblId, QueryRow, QueryableSink, SessionDrive, SubscriberSink, WireKey,
};
use wz_host_test_support::fed_input::{
    advance_ms, now_us, reset_clock, units, Window, GROWTH_LIMIT,
};
use wz_runtime_coop::session_drive::{
    AfterUnit, BodyPlace, HeapBody, HeldUnit, Locator, SessionDatagramLink, SessionLinks,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{SessionPolicy, SnResolution};
use wz_session_core::query_sink::QueryRef;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_init_params::{KeepAliveConf, LinkRxConf, TxQueueConf};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::WhatAmI;
use wz_session_wire_fixtures::opening::{handshake_replies, BATCH};

/// The reads the engine is given once the last unit is in, for what it holds back.
const TAIL_READS: usize = 4;

/// The time the harness moves (`wz_host_test_support::fed_input::now_us`).
#[derive(Clone, Copy)]
pub struct Clock;

impl ClockSource for Clock {
    fn now_us(&self) -> u64 {
        now_us()
    }
}

/// A board's entropy, made deterministic so an input is one path.
pub struct Counting(u8);

impl EntropySource for Counting {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        for slot in buf.iter_mut() {
            self.0 = self.0.wrapping_add(1);
            *slot = self.0;
        }
        Ok(())
    }
}

impl wz_session_core::entropy::EntropyHolding for Counting {}

/// The datagrams the far end has sent and the engine not yet read.
pub type Queue = Rc<RefCell<VecDeque<Vec<u8>>>>;

/// What is told each unit the session sends the far end.
pub type Sent = Rc<dyn Fn(&[u8])>;

/// The engine over the harness's link and clock, with the callbacks a C program's are.
pub type Engine = Session<Links, Clock>;

/// The network the engine opens its links on: every dial reaches the one far end, whose
/// datagrams are the harness's queue; nothing listens.
pub struct Links(Queue, Sent);

/// The fed link as its session reads it: a reference on the link its sink owns, read behind the
/// table of the session's link, as the engine's form holds a link.
type FedPump =
    wz_runtime_coop::ip_link::OwnedLink<dyn SessionDatagramLink, wz_capi_coop::LinkCount>;

impl wz_capi_coop::LinksEntropy for Links {
    type Source = Counting;
}

impl SessionLinks<wz_capi_coop::LinkCount> for Links {
    type Body = HeapBody<wz_capi_coop::LinkCount>;

    type Pump = FedPump;

    type Dial = wz_runtime_coop::session_drive::Dialled<Self::Body, wz_capi_coop::LinkCount>;

    // The fed links join no group and listen on no port.
    type Group = wz_runtime_coop::group_transport::NoGroup;

    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Body, wz_capi_coop::LinkCount>;

    // The fed link names no handle a thread outside it could wait on.
    type Waits = wz_runtime_coop::session_drive::NoWaits;

    fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
        wz_runtime_coop::group_transport::GroupsApart::ByNothing
    }

    fn waits(&self) -> Self::Waits {
        wz_runtime_coop::session_drive::NoWaits
    }

    fn open_acceptor_in(
        &self,
        _port: u16,
        _: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }

    fn open_initiator_in(
        &self,
        _to: Locator,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        // The harness's own cell: the engine's are of the table its open lends a stack that asks
        // cells of it, which this one does not.
        let whole = wz_runtime_coop::link_cells::CellRc::<_, wz_capi_coop::LinkCount>::try_on_heap(
            Fed(self.0.clone(), self.1.clone()),
        )
        .ok_or(LinkOpenError::NoMemory)?;
        // Made just now, the cell has the one handle: its owner is the session's sink.
        HeapBody::write_opened(
            place,
            wz_runtime_coop::ip_link::owned_behind_tables(whole)
                .map_err(|_| LinkOpenError::Exhausted)?,
        )
    }
}

/// The one link: what the session sends is told to its caller and goes nowhere, and what it reads is
/// the far end's datagrams, in order.
struct Fed(Queue, Sent);

impl BoxedLinkDriver for Fed {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        (self.1)(bytes);
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

impl SessionDatagramLink for Fed {
    fn service(&self) {}

    fn next_unit(&self) -> Option<HeldUnit> {
        let queue = self.0.borrow();
        // SAFETY: a queued datagram's bytes lie on the heap, moved and written by none, until
        // `unit_over` takes it off the queue.
        queue
            .front()
            .map(|datagram| unsafe { HeldUnit::at(datagram, 0) })
    }

    fn unit_over(&self, _unit: HeldUnit, after: AfterUnit) -> bool {
        let kept = after == AfterUnit::Keep;
        if !kept {
            self.0.borrow_mut().pop_front();
        }
        kept
    }
}

/// The lease each end states, in milliseconds: the longest input that moves the clock at every unit
/// may still pass it, and most do not.
const LEASE_MS: u32 = 10_000;

/// The far end the client dials.
const FAR_END: &str = "udp/127.0.0.1:7447";

/// A client that dials the far end ([`FAR_END`], handed with the config) and waits for nothing:
/// no listener, no redial, no idle wait, so a read returns as soon as its link has nothing more.
fn config() -> (CoopConfig, OpenAsks) {
    (
        CoopConfig {
            persistence: wz_capi_coop::OpenPersistence::default(),
            whatami: WhatAmI::Client,
            batch_size: BATCH,
            lease_ms: LEASE_MS.into(),
            keep_alive: KeepAliveConf::PICO,
            sn_resolution: SnResolution::default(),
            link_rx: LinkRxConf::default(),
            tx_queue: TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &SessionLimits::defaults(),
            ),
            timeouts: SessionTimeouts::spec_defaults(),
            open_timeout_ms: 5_000,
            redial_ms: None,
            reconnect: wz_capi_coop::Reconnect::AT_ONCE,
            dial_from: wz_capi_coop::DialFrom::Listed,
            idle_wait_ms: 0,
            listen: Counted::default(),
            accept_pending: admitted_handshakes(&SessionLimits::defaults())
                .expect("the build admits its own value"),
            listen_shares: Default::default(),
            max_faces: admitted_faces(&SessionLimits::defaults())
                .expect("the build admits its own value"),
            groups: 0,
            initial_final: wz_capi_coop::InitialFinal::NO_LINK,
            reply_keys: Default::default(),
            wire_dialect: Default::default(),
            liveliness_to_self: None,
            interest_timeout: None,
            gossip: None,
            node: None,
            node_at_south: None,
            transport_mode: None,
            lease_beside_read: None,
            region: None,
            traffic_policy: None,
            shared_memory: None,
            peer_slots: None,
            stats: None,
        },
        OpenAsks {
            endpoints: Counted::default(),
            dial_set: wz_capi_coop::DialSet::FirstAnswering,
            zid: Some(SessionZid::from_array([0xb1; 4])),
            owned_address: None,
            clock_moves: None,
            node_clock: None,
            process_rows: wz_session_core::process_limits::ProcessRows::BUILD,
            namespace: None,
            compression: None,
            usrpwd: None,
            pubkey: None,
            handshake_offer: None,
            max_links: None,
            scout_answer: None,
            sample_judge: None,
        },
    )
}

/// A session opened over the far end's handshake, which `queue` answers and then what is pushed on
/// it, each unit the session sends told to `sent`.
pub fn open(queue: &Queue, sent: Sent) -> EngineHold<Engine> {
    reset_clock();
    queue.borrow_mut().extend(handshake_replies(LEASE_MS));
    let (config, asks) = config();
    let opened = Engine::assemble(
        Links(queue.clone(), sent),
        Clock,
        Counting(0),
        OpenInput::of(
            config,
            asks,
            &mut core::mem::MaybeUninit::uninit(),
            &SessionLimits::defaults(),
            &[RowText::of(FAR_END)],
            &[],
        ),
        SessionPolicy::defaults(),
        OpenKeyIds::none(),
        OpenStorage {
            memory: AnyMemory::of(&AllocatorMemory),
            plan: PlanFrom::config(),
        },
    )
    .and_then(Engine::open_assembled);
    let engine = opened.unwrap_or_else(|refused| {
        panic!("the far end's handshake opens the engine, and the harness is wrong: {refused:?}")
    });
    assert!(
        !engine.peer_identities().is_empty(),
        "the open engine holds the far end as its peer"
    );
    engine
}

/// Run one input: a session opened over the far end's handshake, and what the input states read by
/// it.
pub fn read(data: &[u8]) {
    let (pace, stream) = match data.split_first() {
        Some((pace, stream)) => (u64::from(*pace), stream),
        None => (0, data),
    };
    let queue: Queue = Rc::default();
    let engine = open(&queue, Rc::new(|_: &[u8]| {}));
    let _ = engine.declare_entity_on_wire(
        "**",
        WireKey::literal(),
        None,
        ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(|sample: &SampleRef<'_>| {
                assert!(!sample.keyexpr.is_empty(), "a sample names its key");
            }),
        ),
    );
    let _ = engine.declare_entity_on_wire(
        "**",
        WireKey::literal(),
        None,
        ListenerAsk::queryable(
            Locality::Any,
            false,
            false,
            QueryableSink::shared(|_query: &QueryRef<'_>, _row: QueryRow, _queryable: QblId| {}),
        ),
    );

    let window = Window::open();
    for unit in units(stream) {
        queue.borrow_mut().push_back(unit.to_vec());
        advance_ms(pace);
        if SessionDrive::read(&*engine, false).is_err() {
            break;
        }
    }
    for _ in 0..TAIL_READS {
        if SessionDrive::read(&*engine, false).is_err() {
            break;
        }
    }
    assert!(
        window.peak_growth() < GROWTH_LIMIT,
        "the engine's heap grew by {} bytes reading {} bytes",
        window.peak_growth(),
        stream.len()
    );
}
