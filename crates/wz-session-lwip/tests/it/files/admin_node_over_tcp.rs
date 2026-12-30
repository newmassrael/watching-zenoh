// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The engine's admin node over `tcp/` on lwIP (`tcp` feature): two nodes of the fixed-memory
//! profile, each `wz_session_mcu::slot_admin::AcceptingAdminNode` over the stack of lwIP's streams,
//! one told by a config write to hold a session with the other, which listens.
//!
//! The node is the one the Zephyr secure-channel admin node is: it takes the host, a binder, an
//! acceptor of the links a peer opened and the factory, so a node of `tcp/` links needs no node code
//! of its own. What this holds is that it fits the stack: B's connect manager dials A's `tcp/`
//! endpoint through the stack's dial, A's acceptor takes the connection, both ends establish, the
//! admin space is declared on each, each reports the other, and the session's rows name the links
//! as `tcp/`.
//!
//! Host-test level: no board runs it. lwIP is process-global: the test holds the harness's lock for
//! its whole body.

// The engine's admin node over `tcp/` on lwIP: two nodes, one told by a config write to hold a
// session with the other, which listens. The node is `wz_session_mcu::slot_admin::AcceptingAdminNode`
// over the stack of lwIP's streams; it needs the admin surface on both halves beside the selector.
#![cfg(all(
    feature = "session-unicast-open",
    feature = "session-unicast-accept",
    feature = "pubsub-put",
    feature = "codec-close",
    feature = "session-slot",
    feature = "adminspace-fixed",
    feature = "adminspace-write",
    feature = "tcp"
))]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(feature = "adminspace-core")]
use wz_admin::adminspace::SessionAdminRow;
use wz_link_lwip::tcp::LwipTcpListener;
#[cfg(feature = "static-link-storage")]
use wz_link_lwip::tcp::TcpSocketPool;
use wz_link_lwip::LwipLink;
use wz_runtime_coop::ip_stack::IpAcceptor;
use wz_runtime_coop::session_drive::{pump_task_cell_bytes, PumpSlots, SlotStack};
use wz_runtime_coop::session_runtime::SessionHandle;
use wz_runtime_coop::stream_link::NoStream;
use wz_runtime_coop::udp_link::NoDatagram;
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime, RuntimeCell};
use wz_session_core::byte_cells::ByteCells;
use wz_session_core::driver_loop::{InPlaceRecord, IterationEvent, RecordKind};
use wz_session_core::qos::CongestionControl;
use wz_session_core::query_parts::{GetParts, QueryParts};
use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams};
use wz_session_core::session_slot::SessionSlots;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::slot_observer::{ObserverCell, Requesters};
use wz_session_core::wire_key::WireKey;
use wz_session_core::WhatAmI;
use wz_session_lwip::stream::{LwipTcpDial, LwipTcpListen, LwipTcpStack};
use wz_session_mcu::admin_fixed::{
    host_admin_queryable_fixed, AdminHost, AdminSinks, FixedNodeIdentity, FixedNodeStatus,
};
use wz_session_mcu::admin_host::{host_connect_writes_fixed, ConfigWriteBody, ConnectControl};
use wz_session_mcu::app_layer::{NoReplies, SessionEvents, SlotApp, SlotDispatch};
use wz_session_mcu::connect_manager::{PeerStore, SlotState};
use wz_session_mcu::slot_admin::AcceptingAdminNode;
use wz_session_mcu::slot_dial::{EventsOf, SessionFactory};
use wz_session_mcu::slot_host::SessionHost;

thread_local! {
    /// The time of a test's nodes, in milliseconds.
    static NOW_MS: Cell<u64> = const { Cell::new(0) };
}

/// A clock that moves only where a test moves it ([`NOW_MS`]): in one that does not no deadline
/// fires, so a dial nobody answers waits its period for ever and the sessions do only what the other
/// end asks of them.
#[derive(Clone, Default)]
struct Frozen;
impl ClockSource for Frozen {
    fn now_us(&self) -> u64 {
        NOW_MS.get() * 1_000
    }
}

/// A deterministic stand-in for a board's TRNG.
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

/// Sessions a node holds at most (dialled and accepted), and the accepted ones among them.
const N: usize = 2;
const ACCEPTED: usize = 1;
/// The runtime's task table: a pump task per session, and nothing else runs as a task (a cell
/// stays in use until the session's last handle drops, which is when its slot is freed).
const TASKS: usize = N;
/// The receive buffer of a connection: the port's window is four segments of 536 bytes.
const RX: usize = 4_096;

type LinkRef = &'static LwipLink;
type Stack = LwipTcpStack<LinkRef, RX, N>;
type Driver = <Stack as SlotStack>::Driver;
type Pump = <Stack as SlotStack>::Pump;
type Rt = CoopRuntime<Frozen, Driver>;
type Slots<const S: usize> = SessionSlots<Rt, CoopTime<Frozen>, Driver, Counting, S>;
type Pumps<const P: usize> = PumpSlots<Frozen, Pump, P, Driver>;
type Host<const S: usize> = SessionHost<Frozen, Stack, Counting, S, S>;
type Acceptor = IpAcceptor<LwipTcpListen<LinkRef, RX, 1, ACCEPTED>, NoDatagram, NoStream>;

/// The cells a node's connections are made in: a pool with `static-link-storage` (a node's real
/// profile), nothing on the heap profile, where lwIP's connections are made on the heap.
#[cfg(feature = "static-link-storage")]
type Cells<const C: usize> = TcpSocketPool<RX, C>;
#[cfg(not(feature = "static-link-storage"))]
type Cells<const C: usize> = ();

const fn cells<const C: usize>() -> Cells<C> {
    #[cfg(feature = "static-link-storage")]
    {
        TcpSocketPool::new()
    }
    #[cfg(not(feature = "static-link-storage"))]
    {}
}

/// A node's dial over `link`, its connections made in `cells`.
fn dial(link: LinkRef, cells: &'static Cells<N>) -> LwipTcpDial<LinkRef, RX, N> {
    #[cfg(feature = "static-link-storage")]
    {
        LwipTcpDial::new(link, cells)
    }
    #[cfg(not(feature = "static-link-storage"))]
    {
        let _: &() = cells;
        LwipTcpDial::new(link)
    }
}

/// `listener` listening on `port`, the connections it takes made in `cells`.
fn listen(
    listener: &'static LwipTcpListener<RX, 1, ACCEPTED>,
    port: u16,
    cells: &'static Cells<ACCEPTED>,
) -> Result<(), wz_link_lwip::tcp::TcpError> {
    #[cfg(feature = "static-link-storage")]
    {
        listener.listen_in(port, cells)
    }
    #[cfg(not(feature = "static-link-storage"))]
    {
        let _: &() = cells;
        listener.listen(port)
    }
}
type Node<const S: usize> =
    AcceptingAdminNode<'static, Frozen, Stack, Stack, Factory<S>, Acceptor, S, S, ACCEPTED>;
type Sinks<const S: usize> = AdminSinks<1024, S>;
/// Bytes of one task cell: what the task of a session is, as the compiler lays it out for this
/// file's types (the pump's handle and the application layer's state), and not a figure written
/// beside it.
const TASK_BYTES: usize = pump_task_cell_bytes::<
    Frozen,
    Pump,
    Driver,
    EventsOf<<Factory<N> as SessionFactory<Frozen, Driver>>::Events>,
>();

/// Everything one node declares, as an image would in its statics.
struct Statics<const S: usize> {
    runtime: RuntimeCell<Frozen, TASKS, TASK_BYTES, 4>,
    sessions: Slots<S>,
    pumps: Pumps<S>,
    /// The byte tables a link takes its buffers from: a receive buffer holds a batch with its
    /// length, a frame buffer the same.
    rx: ByteCells<2_050, S>,
    tx: ByteCells<2_050, S>,
    listener: LwipTcpListener<RX, 1, ACCEPTED>,
    /// The cells of the connections the node dials and of the ones its listener takes.
    dial_cells: Cells<N>,
    accept_cells: Cells<ACCEPTED>,
    status: FixedNodeStatus<S>,
    control: ConnectControl,
    peers: PeerStore,
    admin: AdminHost<1024>,
    app: SlotApp<Sinks<S>>,
    heard: Heard,
}

/// The answers a node's peers sent it, over every session it held.
struct Heard {
    replies: AtomicU32,
    finals: AtomicU32,
}

impl Heard {
    const fn new() -> Self {
        Self {
            replies: AtomicU32::new(0),
            finals: AtomicU32::new(0),
        }
    }

    fn replies(&self) -> u32 {
        self.replies.load(Ordering::Relaxed)
    }

    fn finals(&self) -> u32 {
        self.finals.load(Ordering::Relaxed)
    }
}

impl<const S: usize> Statics<S> {
    const fn new() -> Self {
        Self {
            runtime: RuntimeCell::new(),
            sessions: SessionSlots::new(),
            pumps: PumpSlots::new(),
            rx: ByteCells::new(),
            tx: ByteCells::new(),
            listener: LwipTcpListener::new(),
            dial_cells: cells::<N>(),
            accept_cells: cells::<ACCEPTED>(),
            status: FixedNodeStatus::new(true),
            control: ConnectControl::new(true),
            peers: PeerStore::new(),
            admin: AdminHost::new(),
            app: SlotApp::new(),
            heard: Heard::new(),
        }
    }
}

/// The lease each node states.
const LEASE_MS: u64 = 10_000;

fn params(zid: u8) -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::from_array([zid; 4]),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 1024,
        lease_ms: LEASE_MS,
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

/// What the node makes its sessions from: the entropy, the parameters and the application layer
/// (the process-wide observer, with the node's own admin surface registered on it).
struct Factory<const S: usize> {
    zid: u8,
    observer: &'static ObserverCell<Sinks<S>>,
    heard: &'static Heard,
}

/// The node's application layer, which counts the answers its session is sent.
struct Counted<const S: usize> {
    layer: SlotDispatch<Frozen, NoReplies, NoReplies, Sinks<S>, Driver>,
    heard: &'static Heard,
}

impl<const S: usize> SessionEvents for Counted<S> {
    fn on_event(&mut self, event: IterationEvent<'_, '_>) {
        self.layer.on_event(event);
    }

    fn on_record(&mut self, record: InPlaceRecord<'_, '_>) {
        let count = match record.kind() {
            RecordKind::Response => Some(&self.heard.replies),
            RecordKind::ResponseFinal => Some(&self.heard.finals),
            _ => None,
        };
        if let Some(count) = count {
            count.fetch_add(1, Ordering::Relaxed);
        }
        self.layer.on_record(record);
    }

    fn leaves_request(&mut self, wire: usize) -> bool {
        self.layer.leaves_request(wire)
    }
}

impl<const S: usize> SessionFactory<Frozen, Driver> for Factory<S> {
    type Entropy = Counting;
    type Events = Counted<S>;

    fn entropy(&mut self) -> Counting {
        Counting(self.zid)
    }

    fn params(&mut self) -> SessionInitParams {
        params(self.zid)
    }

    fn events(&mut self, handle: &SessionHandle<Frozen, Driver>) -> Self::Events {
        Counted {
            layer: SlotDispatch::new(self.observer, handle.clone(), Requesters::new()),
            heard: self.heard,
        }
    }
}

/// A node, built from its statics, with its runtime and the keys it answers under.
struct Rig<const S: usize> {
    local: CoopLocalSet<Frozen>,
    node: Node<S>,
    s: &'static Statics<S>,
    zid_hex: String,
    config_key: String,
}

fn hex_of(zid: u8) -> String {
    // An id of equal bytes, none of them below 0x10, reads the same from either end.
    format!("{zid:02x}").repeat(4)
}

fn rig<const S: usize>(s: &'static Statics<S>, link: LinkRef, zid: u8, port: u16) -> Rig<S> {
    let zid_hex = hex_of(zid);
    let runtime: Rt = s.runtime.start(Frozen).expect("the runtime starts once");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");

    // The application's registrations, on the observer every session of the node dispatches to.
    let locator = format!("tcp/127.0.0.1:{port}");
    let identity = FixedNodeIdentity::new(&zid_hex, "peer", "wz-test", &[locator.as_str()])
        .expect("the identity fits");
    let (observer, ()) = s
        .app
        .install_with(|observer| {
            host_connect_writes_fixed(
                &mut observer.tables.subscribers,
                &zid_hex,
                "peer",
                &s.control,
            )
            .expect("the config subscriber is registered");
            host_admin_queryable_fixed(
                &mut observer.tables.queryables,
                identity,
                &s.status,
                &s.admin,
                Some(&s.control),
                Some(&s.control),
            )
            .expect("the admin queryable is registered");
        })
        .expect("the observer is installed once");

    listen(&s.listener, port, &s.accept_cells).expect("the node listens");
    let stack = Stack::new(
        std::net::IpAddr::from([127, 0, 0, 1]),
        &s.rx,
        &s.tx,
        dial(link, &s.dial_cells),
    );
    let acceptor = stack.acceptor(LwipTcpListen::new(link, &s.listener));
    let host: &'static Host<S> = Box::leak(Box::new(SessionHost::new(
        CoopLocalSet::try_new(&runtime).expect("the heap has room"),
        &s.sessions,
        &s.pumps,
        stack.clone(),
    )));
    let factory: &'static RefCell<Factory<S>> = Box::leak(Box::new(RefCell::new(Factory {
        zid,
        observer,
        heard: &s.heard,
    })));
    let node = AcceptingAdminNode::new(
        host,
        stack,
        acceptor,
        factory,
        &s.control,
        &s.peers,
        &s.status,
        &zid_hex,
        "peer",
        SessionTimeouts::spec_defaults(),
    )
    .expect("the node's keys fit");
    Rig {
        local,
        node,
        s,
        config_key: format!("@/{zid_hex}/peer/config/connect/endpoints"),
        zid_hex,
    }
}

impl<const S: usize> Rig<S> {
    /// One turn: every task runs once, then the node ticks.
    fn turn(&mut self) {
        self.local.run_until_idle();
        self.node.tick(NOW_MS.get());
    }

    /// Tell this node, as a config write would, to hold sessions with `endpoints`.
    fn write_endpoints(&self, endpoints: &str) {
        self.s.control.apply(
            &self.zid_hex,
            "peer",
            &self.config_key,
            ConfigWriteBody::Put(endpoints.as_bytes()),
        );
    }

    /// Ask `key` of the node this one dialled, `count` times at once.
    fn ask(&self, key: &str, count: usize) {
        self.ask_under(CongestionControl::Drop, key, count);
    }

    /// [`Self::ask`] of queries whose answers their link treats as `congestion` says where it has no
    /// room.
    fn ask_under(&self, congestion: CongestionControl, key: &str, count: usize) {
        let query = QueryParts {
            qos: QueryParts::PLAIN.qos.with_congestion(congestion),
            ..QueryParts::PLAIN
        };
        self.node.core().for_each_dialled(|_, session| {
            for _ in 0..count {
                let actions = session.actions();
                let asked = actions.send_get_parts(GetParts {
                    rid: actions.alloc_next_request_id(),
                    key: WireKey::literal(key).expect("a key"),
                    query: &query,
                });
                assert_eq!(asked, Ok(()), "the link takes the query");
            }
        });
    }

    /// How many of the sessions a peer opened to this node, and how many this node dialled, are
    /// established.
    fn established(&self) -> (usize, usize) {
        let accepted = self
            .node
            .accepted()
            .filter(|session| session.actions().is_established())
            .count();
        let mut dialled = 0;
        self.node.core().for_each_dialled(|_, session| {
            dialled += usize::from(session.actions().is_established());
        });
        (accepted, dialled)
    }

    fn describe(&self) -> String {
        let mut states = Vec::new();
        self.node
            .core()
            .for_each_endpoint(|endpoint, state| states.push(format!("{endpoint} {state:?}")));
        format!(
            "established {:?}; endpoints {states:?}; slots in use {} refused {}; pump cells in use \
             {}; rx cells in use {}; listener waiting {} refused {}; control outcome {:?}",
            self.established(),
            self.s.sessions.in_use(),
            self.s.sessions.refused(),
            self.s.pumps.in_use(),
            self.s.rx.in_use(),
            self.s.listener.waiting(),
            self.s.listener.refused(),
            self.s.control.last_outcome(),
        )
    }
}

fn run<const A: usize, const B: usize>(
    a: &mut Rig<A>,
    b: &mut Rig<B>,
    what: &str,
    done: impl Fn(&Rig<A>, &Rig<B>) -> bool,
) {
    for _ in 0..400 {
        a.turn();
        b.turn();
        if done(a, b) {
            return;
        }
    }
    panic!(
        "{what}: not reached\nA: {}\nB: {}",
        a.describe(),
        b.describe()
    );
}

#[test]
fn a_written_tcp_endpoint_is_dialled_and_the_listening_node_accepts_it() {
    static A: Statics<N> = Statics::new();
    static B: Statics<N> = Statics::new();
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link: LinkRef = Box::leak(Box::new(link));
    let mut a = rig(&A, link, 0xa1, 47_801);
    let mut b = rig(&B, link, 0xb2, 47_802);

    // B is told to hold a session with A. Nothing else is said to either node.
    b.write_endpoints("[\"tcp/127.0.0.1:47801\"]");
    run(&mut a, &mut b, "B's session to A establishes", |a, b| {
        a.established() == (1, 0) && b.established() == (0, 1)
    });
    // The declarations of the admin space went out on each side, and each node reports the other.
    run(&mut a, &mut b, "each node reports the other", |a, b| {
        a.s.status.session_count() == 1 && b.s.status.session_count() == 1
    });

    let mut states = Vec::new();
    b.node.core().for_each_endpoint(|endpoint, state| {
        states.push((endpoint.to_string(), state));
    });
    assert_eq!(
        states,
        vec![("tcp/127.0.0.1:47801".to_string(), SlotState::Live)],
        "B holds one endpoint and a session is live for it"
    );
    assert_eq!(
        (A.sessions.in_use(), B.sessions.in_use()),
        (1, 1),
        "a slot for each end"
    );
    assert_eq!(
        (A.rx.in_use(), A.tx.in_use(), B.rx.in_use(), B.tx.in_use()),
        (1, 1, 1, 1),
        "each link took a receive buffer and a frame buffer from its node's tables"
    );
    assert_eq!(A.listener.refused(), 0);

    // THE ROW. The session A accepted names its link as `tcp/`, both ends.
    let session = a.node.accepted().next().expect("A holds B's session");
    #[cfg(not(feature = "adminspace-core"))]
    let _ = session;
    #[cfg(feature = "adminspace-core")]
    names_its_link(&**session.actions());
}

/// The row of `session`, which A accepted from B, names both ends of its link.
#[cfg(feature = "adminspace-core")]
fn names_its_link(session: &impl SessionAdminRow) {
    let (src, dst) = session
        .with_admin_session(|view| {
            let (src, dst) = view.links.link(0).expect("a link");
            (src.to_string(), dst.to_string())
        })
        .expect("an established session has a row");
    assert_eq!(src, "tcp/127.0.0.1:47801", "A's end is its listening port");
    assert!(
        dst.starts_with("tcp/127.0.0.1:"),
        "B's end is a port the stack picked: {dst}"
    );
}

/// The queries one read of a link brings a node are each answered whole, though their answers are
/// more than the link and its stream take at once: the node leaves the next query unread until its
/// link has room, and goes on from it. What one query is answered with says what eight are owed.
/// Turned red by a node that answers a query its link has no room for, whose replies and `Final`
/// are then lost.
#[test]
fn every_query_of_one_read_is_answered_whole_however_little_the_link_takes() {
    static A: Statics<N> = Statics::new();
    static B: Statics<N> = Statics::new();
    const ASKED: u32 = 8;
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link: LinkRef = Box::leak(Box::new(link));
    let mut a = rig(&A, link, 0xa3, 47_803);
    let mut b = rig(&B, link, 0xb4, 47_804);
    b.write_endpoints("[\"tcp/127.0.0.1:47803\"]");
    run(&mut a, &mut b, "each node reports the other", |a, b| {
        a.s.status.session_count() == 1 && b.s.status.session_count() == 1
    });

    let key = format!("@/{}/peer/**", a.zid_hex);
    b.ask(&key, 1);
    run(&mut a, &mut b, "one query is answered", |_, b| {
        b.s.heard.finals() == 1
    });
    let each = b.s.heard.replies();
    assert!(each > 0, "CONTROL: the admin space answers its own key");

    // An answer that may not be dropped is waited for as one that may, and closes nothing.
    let mut asked = 1;
    for congestion in [CongestionControl::Drop, CongestionControl::Block] {
        b.ask_under(congestion, &key, ASKED as usize);
        asked += ASKED;
        run(&mut a, &mut b, "every query of the read ends", |_, b| {
            b.s.heard.finals() == asked
        });
        assert_eq!(
            b.s.heard.replies(),
            each * asked,
            "every query has all its replies: {congestion:?}"
        );
    }
    assert_eq!(
        (a.established(), b.established()),
        ((1, 0), (0, 1)),
        "the session stands"
    );
}

/// A node whose peer reads nothing and sends nothing ends the session within two of its leases,
/// though it holds queries of that peer unread for want of room. CONTROL: it stands half a lease in.
/// Turned red by a lease that hears a peer whose input waits unread.
#[test]
fn a_peer_that_stops_with_its_queries_unread_ends_by_its_lease() {
    static A: Statics<N> = Statics::new();
    static B: Statics<N> = Statics::new();
    const ASKED: u32 = 8;
    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link: LinkRef = Box::leak(Box::new(link));
    let mut a = rig(&A, link, 0xa5, 47_805);
    let mut b = rig(&B, link, 0xb6, 47_806);
    b.write_endpoints("[\"tcp/127.0.0.1:47805\"]");
    run(&mut a, &mut b, "each node reports the other", |a, b| {
        a.s.status.session_count() == 1 && b.s.status.session_count() == 1
    });

    b.ask(&format!("@/{}/peer/**", a.zid_hex), ASKED as usize);
    // B runs no more. A's time moves in steps no longer than a keepalive's period.
    let mut run_a_for = |ms: u64| {
        for _ in 0..ms / 500 {
            NOW_MS.set(NOW_MS.get() + 500);
            a.turn();
        }
        a.established()
    };
    assert_eq!(run_a_for(LEASE_MS / 2), (1, 0), "CONTROL: A holds it");
    assert_eq!(run_a_for(2 * LEASE_MS), (0, 0), "A let it go");
    for _ in 0..50 {
        b.turn();
    }
    let answered = b.s.heard.finals();
    assert!(
        answered < ASKED,
        "CONTROL: A left some of B's queries unread"
    );
}
