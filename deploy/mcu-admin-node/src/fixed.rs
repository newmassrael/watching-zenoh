// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The admin node on the fixed-memory profile (fixed-memory step S9c): the node of
//! `main.rs` with every table it holds in a `static` this file declares, built over the
//! slot profile's pieces, with no allocator and no `extern crate alloc` in the image.
//!
//! | what | where | bound |
//! | --- | --- | --- |
//! | sessions, dialled and accepted | `Statics::sessions`, `pumps`, the runtime's task table | `SESSIONS` |
//! | sockets | `Statics::sockets`: one cell per session and one for the listener | `SESSIONS + 1` |
//! | frame buffers | `Statics::frames`: one per session | `SESSIONS` |
//! | the listener's lanes | `Statics::listener` | `LANES` |
//! | the observer, with the admin queryable and the config subscriber | `Statics::app` | the registries' own capacities |
//! | the interface | `ETH0`, a cell of the Ethernet pool | one |
//! | the endpoints the node dials, the sessions it reports | the connect manager, `Statics::status` | `caps::MAX_STATIC_CONNECT`, `SESSIONS` |
//!
//! What the image still asks the heap for is the session tier's: the declarations the
//! node sends and receives are built and decoded as owned messages, which is the codec
//! owned mirrors' step. The image does not link yet, for that reason, and the S8 gate
//! says which crates carry it.

use core::cell::RefCell;
use core::net::{IpAddr, Ipv4Addr};

use wz::link_lwip::ethernet::{EthernetIf, EthernetPool, Ipv4Config};
use wz::link_lwip::rx_sockets::{SessionRxPool, SESSION_RX_SLOT_SIZE};
use wz::link_lwip::LwipLink;
use wz::runtime_coop::ip_stack::IpStack;
use wz::runtime_coop::link_body::LinkBody;
use wz::runtime_coop::session_drive::{pump_task_cell_bytes, DriverPump, PumpSlots};
use wz::runtime_coop::session_runtime::SessionHandle;
use wz::runtime_coop::stream_link::NoDial;
use wz::runtime_coop::{CoopLocalSet, CoopRuntime, CoopTime, RuntimeCell};
use wz::session_lwip::admin_fixed::{
    host_admin_queryable_fixed_with_open, AdminHost, AdminSinks, FixedNodeIdentity, FixedNodeStatus,
};
use wz::session_lwip::admin_host::{host_connect_writes_fixed, ConnectControl};
use wz::session_lwip::app_layer::{NoReplies, SlotApp, SlotDispatch};
use wz::session_lwip::connect_manager::{ControlledOpener, PeerStore};
use wz::session_lwip::listener::SessionListener;
use wz::session_lwip::session_host::SessionHost;
use wz::session_lwip::slot_node::{EventsOf, SessionFactory, SlotAdminNode};
use wz::session_lwip::LwipLinks;
use wz_eth_mac_lan9118::{Lan9118, MPS2_BASE};
use wz_session_core::byte_cells::ByteCells;
use wz_session_core::entropy::EntropySource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams};
use wz_session_core::session_slot::SessionSlots;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::slot_observer::{ObserverCell, Requesters};
use wz_session_core::text_out::FixedText;
use wz_session_core::zid_hex::write_zenoh_hex;
use wz_session_core::WhatAmI;

use crate::{
    fail, resolve_limits, resolve_policy, ClockSeededXorshift, SystickClockRef, ADDRESS,
    GLOBAL_CLOCK, LISTEN_PORT, ZID,
};

/// Sessions the node holds at most, dialled and accepted together: the process's
/// `max_sessions`.
const SESSIONS: usize = 2;
/// Peers that may be admitted at once on the listening socket.
const LANES: usize = 1;
/// The runtime's task table: a pump task per session and no other task. A session holds its task's
/// cell until its handles are let go, which is the moment its slot is freed, so a node never holds
/// more cells than sessions (`session_pool_exhaustion` fills a node's tables to exactly its sessions
/// and readmits a peer into the cell a closed session freed).
const TASKS: usize = SESSIONS;
/// Bytes of one task cell: what the task of a session is, as the compiler lays it out for this
/// image's types (the pump's handle and the application layer's state, the layer being most of it:
/// about 4.9 KB, its requesters 4.8 KB of them), and not a figure written beside it. A layer that
/// grows grows the cell, and the cell is never one the spawn refuses. (The cell was 12,288 bytes
/// while the task was an `async fn`, which holds a by-value argument twice.)
const TASK_BYTES: usize = pump_task_cell_bytes::<
    SystickClockRef,
    DriverPump<LinkBody>,
    LinkBody,
    EventsOf<<Factory as SessionFactory<SystickClockRef, LinkBody>>::Events>,
>();
/// Timers the runtime holds: the handshake and lease deadlines of the sessions.
const TIMERS: usize = 4;

/// The table of session slots this image places: one type for the assertion below, the
/// size constant and the probe.
type Slots = SessionSlots<
    CoopRuntime<SystickClockRef, LinkBody>,
    CoopTime<SystickClockRef>,
    LinkBody,
    ClockSeededXorshift,
    SESSIONS,
>;
/// The bytes ONE typed session slot takes in this image, as the compiler lays it out for
/// the target the image is built for.
const SLOT_BYTES: usize = Slots::slot_bytes();

/// The measured size of one typed session slot, as the SIZE of a symbol: build the image
/// with `--features slot-bytes-probe` and `nm -S` prints it. A number only the compiler
/// knows has no other way out of a build for another architecture, and a symbol's size
/// is a value every `nm` prints. `scripts/lib/session_slot_bytes.py` builds it, reads it
/// and holds the committed `deploy/session_slot_bytes.json` equal to it. Off by default:
/// the array is the slot's size again in RAM, which a shipped image must not spend.
#[cfg(feature = "slot-bytes-probe")]
#[unsafe(no_mangle)]
#[used]
pub static WZ_SESSION_SLOT_BYTES: [u8; SLOT_BYTES] = [0; SLOT_BYTES];

/// The measured RAM of one record of the monitor's decisions at the rows this build keeps
/// (`CONFIG_WZ_DECISION_ROWS`, decision D24 of `docs/session-lifecycle-intent.md`), as the SIZE of
/// a symbol, read and held beside the slot by the same script and off by default for the same
/// reason.
#[cfg(feature = "slot-bytes-probe")]
#[unsafe(no_mangle)]
#[used]
pub static WZ_DECISION_RING_BYTES: [u8; DECISION_RING_BYTES] = [0; DECISION_RING_BYTES];

/// One record of the monitor's decisions, as the compiler lays it out for the target.
#[cfg(feature = "slot-bytes-probe")]
const DECISION_RING_BYTES: usize = {
    use wz::session_lwip::decision_log::{DecisionLog, DECISION_ROWS};
    core::mem::size_of::<DecisionLog<DECISION_ROWS>>()
};

// The tables above are held under the numbers the deploy file states for the machine
// (`session_pool`): the sessions fit the generated table, the runtime's tables fit the
// task and timer ceilings, and ONE typed session slot, as the compiler lays it out for
// the target, fits the generated slot ceiling. A deploy file that lowers a number, or an
// image that outgrows one, is a build failure that names the line.
const _: () = {
    use wz_session_core::caps::{MAX_TASKS, MAX_TIMERS};
    use wz_session_core::session_slot_pool_mcu::{SLOT_COUNT, SLOT_SIZE};
    assert!(
        SESSIONS <= SLOT_COUNT,
        "SESSIONS exceeds the generated session table"
    );
    assert!(
        TASKS <= MAX_TASKS,
        "TASKS exceeds the deploy file's max_tasks"
    );
    assert!(
        TIMERS <= MAX_TIMERS,
        "TIMERS exceeds the deploy file's max_timers"
    );
    assert!(
        SLOT_BYTES <= SLOT_SIZE,
        "one typed session slot exceeds the generated slot ceiling"
    );
};
/// The node's locator, as the identity reports it.
const LOCATOR: &str = "udp/10.0.2.15:7447";

type Host =
    SessionHost<SystickClockRef, &'static LwipLink, ClockSeededXorshift, SESSIONS, SESSIONS>;
type Node<'a> =
    SlotAdminNode<'a, SystickClockRef, &'static LwipLink, Factory, SESSIONS, SESSIONS, LANES>;

/// Everything the node declares, in one `static`.
struct Statics {
    runtime: RuntimeCell<SystickClockRef, TASKS, TASK_BYTES, TIMERS>,
    sessions: Slots,
    pumps: PumpSlots<SystickClockRef, DriverPump<LinkBody>, SESSIONS, LinkBody>,
    /// A cell for each session the node dials, and one for the listener's socket.
    sockets: SessionRxPool<{ SESSIONS + 1 }>,
    /// A frame buffer for each session the node holds, dialled or accepted.
    frames: ByteCells<SESSION_RX_SLOT_SIZE, SESSIONS>,
    listener: SessionListener<LANES>,
    status: FixedNodeStatus<SESSIONS>,
    /// Writes are PERMITTED on this node: upstream's default is to refuse, and the node
    /// opts in, because being reconfigured is what it is for.
    control: ConnectControl,
    /// The machines of what the node dials, some 10 KB: here, with the other tables, and not on
    /// the stack of the loop.
    peers: PeerStore,
    admin: AdminHost<1024>,
    app: SlotApp<Sinks>,
}

/// The registrations the node's observer holds, all closed types: the config-write
/// subscriber and the admin queryable.
type Sinks = AdminSinks<1024, SESSIONS, ControlledOpener>;

// SAFETY: the profile's rule, stated on the type: the node is driven by one cooperative
// loop on one core, which is the only thing that reaches these tables; each member is
// `Sync` by the same rule.
unsafe impl Sync for Statics {}

impl Statics {
    const fn new() -> Self {
        Self {
            runtime: RuntimeCell::new(),
            sessions: SessionSlots::new(),
            pumps: PumpSlots::new(),
            sockets: SessionRxPool::new(),
            frames: ByteCells::new(),
            listener: SessionListener::new(),
            status: FixedNodeStatus::new(true),
            control: ConnectControl::new(true),
            peers: PeerStore::new(),
            admin: AdminHost::new(),
            app: SlotApp::new(),
        }
    }
}

static NODE: Statics = Statics::new();

/// The receive table of the node's stack: its links read each datagram where lwIP queued it and
/// claim none.
static NO_RX: ByteCells<0, 0> = ByteCells::new();
/// What answers `GET @/<zid>/peer/session/open/<peer-zid>`: the node's opener of the nodes it holds
/// by their zid, under the node's write permit. A `static` of its own, because it holds
/// references and so does not start as zero bytes, which is what keeps [`Statics`] in `.bss`.
/// With `MAX_PEER_NODES` at its default of zero the node has no room for one, and the query
/// answers `refused` for that, by name.
static OPEN: ControlledOpener = ControlledOpener::new(&NODE.peers, &NODE.control);
/// The Ethernet interface's cell: the MAC and its frame buffer.
static ETH0: EthernetPool<Lan9118, 1> = EthernetPool::new();

/// What the node makes its sessions from: the entropy, the parameters and the
/// application layer (the process-wide observer, with the node's own admin surface
/// registered on it).
struct Factory {
    key: [u8; 32],
    observer: &'static ObserverCell<Sinks>,
    /// The snapshot every session is made with.
    policy: SessionPolicy,
    /// The limits every session is made with, which the peer tables of its slot are held to.
    limits: SessionLimits,
}

impl SessionFactory<SystickClockRef, LinkBody> for Factory {
    type Entropy = ClockSeededXorshift;
    type Events = SlotDispatch<SystickClockRef, NoReplies, NoReplies, Sinks, LinkBody>;

    fn entropy(&mut self) -> ClockSeededXorshift {
        ClockSeededXorshift::seeded()
    }

    /// zenoh 1.x's handshake shape, with a batch the MCU's 1536-byte receive slot holds
    /// whole.
    fn params(&mut self) -> SessionInitParams {
        SessionInitParams {
            whatami: WhatAmI::Peer,
            zid: SessionZid::from_array(ZID),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1500,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: cookie_bytes([]),
            region: None,
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &self.policy,
                &self.limits,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: self.policy,
            limits: self.limits,
            key_gate: wz_session_core::session_init_params::OutboundKeyGate::of_policy(
                &self.policy,
            ),
            cookie_signing_key: SigningKey::from_slice(&self.key)
                .expect("32-byte key")
                .into(),
        }
    }

    fn events(&mut self, handle: &SessionHandle<SystickClockRef, LinkBody>) -> Self::Events {
        SlotDispatch::new(self.observer, handle.clone(), Requesters::new())
    }
}

/// The node's firmware: the same boot and loop as the growable one, over the statics
/// above.
pub fn run() -> ! {
    GLOBAL_CLOCK.init();

    let link = LwipLink::init_static();
    // SAFETY: MPS2_BASE is the LAN9118 on every mps2 machine but an500, and nothing
    // else in this firmware drives it.
    let mut nic = unsafe { Lan9118::new(MPS2_BASE) };
    if let Err(e) = nic.init() {
        cortex_m_semihosting::hprintln!("admin-node: LAN9118 {:?}", e);
        fail("no Ethernet controller");
    }
    let mut ethernet = match EthernetIf::add_in(
        link,
        nic,
        Ipv4Config {
            address: ADDRESS,
            netmask: [255, 255, 255, 0],
            gateway: [10, 0, 2, 2],
        },
        &ETH0,
    ) {
        Ok(ethernet) => ethernet,
        Err(_) => fail("lwIP refused the Ethernet interface"),
    };

    let mut key = [0u8; 32];
    let _ = ClockSeededXorshift::seeded().try_fill_bytes(&mut key);

    let Some(runtime) = NODE.runtime.start::<LinkBody>(SystickClockRef) else {
        fail("the runtime was started twice");
    };
    let local = CoopLocalSet::new(&runtime);

    // The zid in the zenoh hex form, in fixed text.
    let mut zid_text: FixedText<33> = FixedText::new();
    write_zenoh_hex(&ZID, &mut zid_text);
    let zid_hex = zid_text.prefix();

    // The application's registrations, on the observer every session of the node
    // dispatches to: the config-write subscriber and the admin queryable. A node whose
    // registrations were refused is not started, rather than started deaf.
    //
    // The observer is built in `NODE.app`, where it stays, and registered on there: it is
    // 16 KB, and a value of it passed through the install is four copies of it in this
    // function's frame.
    let identity = match FixedNodeIdentity::new(zid_hex, "peer", "wz-mcu-admin-node", &[LOCATOR]) {
        Ok(identity) => identity,
        Err(_) => fail("the node's identity does not fit"),
    };
    let limits = resolve_limits();
    let installed = NODE.app.install_with(|observer| {
        observer.limit_to(&limits);
        if host_connect_writes_fixed(
            &mut observer.tables.subscribers,
            zid_hex,
            "peer",
            &NODE.control,
        )
        .is_err()
        {
            fail("the config subscriber was refused");
        }
        if host_admin_queryable_fixed_with_open(
            &mut observer.tables.queryables,
            identity,
            &NODE.status,
            &NODE.admin,
            Some(&NODE.control),
            Some(&NODE.control),
            &OPEN,
        )
        .is_err()
        {
            fail("the admin queryable was refused");
        }
    });
    let Ok((observer, ())) = installed else {
        fail("the observer was installed twice");
    };

    let host: Host = SessionHost::new(
        CoopLocalSet::new(&runtime),
        &NODE.sessions,
        &NODE.pumps,
        IpStack::in_net(
            LwipLinks::new(link, &NODE.sockets),
            IpAddr::V4(Ipv4Addr::from(ADDRESS)),
            &NO_RX,
            &NODE.frames,
            NoDial,
        ),
    );
    let factory = RefCell::new(Factory {
        key,
        observer,
        policy: resolve_policy(),
        limits,
    });
    let node = Node::new(
        &host,
        &factory,
        &NODE.listener,
        &NODE.control,
        &NODE.peers,
        &NODE.status,
        zid_hex,
        "peer",
        LISTEN_PORT,
        SessionTimeouts::from_build(),
    );
    let mut node = match node {
        Ok(node) => node,
        Err(_) => fail("the node's admin keys do not fit"),
    };
    cortex_m_semihosting::hprintln!("admin-node: listening on {} as {}", LOCATOR, zid_hex);

    let mut reported = 0;
    let mut generation = None;
    loop {
        local.run_until_idle();
        ethernet.poll();
        link.check_timeouts();
        node.tick(GLOBAL_CLOCK.now_us() / 1000);

        let (written, endpoints) = NODE.control.endpoints();
        if generation != Some(written) {
            generation = Some(written);
            cortex_m_semihosting::hprintln!("admin-node: connect/endpoints = {:?}", endpoints);
        }
        let sessions = NODE.status.session_count();
        if sessions != reported {
            reported = sessions;
            cortex_m_semihosting::hprintln!("admin-node: {} session(s)", reported);
        }
    }
}
