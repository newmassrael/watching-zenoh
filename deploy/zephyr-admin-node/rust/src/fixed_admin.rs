// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The admin node of the Zephyr image over Zephyr's own sockets on the fixed-memory profile
//! (`fixed-admin`, `CONFIG_WZ_FIXED_MEMORY` with a peer role on `CONFIG_WZ_NET_BACKEND_ZEPHYR_SOCKETS`):
//! the node of `wz_session_mcu::slot_admin::AcceptingAdminNode` with every table it holds in a
//! `static` this file declares, and no allocator.
//!
//! | what | where | bound |
//! | --- | --- | --- |
//! | sessions, accepted and dialled | `STORAGE.sessions`, `pumps`, the runtime's task table | [`SESSIONS`] |
//! | the link's receive buffer, the frame being sent | `STORAGE.rx`, `STORAGE.tx`, claimed by the session's driver | [`RX`], [`TX`] bytes |
//! | the two rings of each secure stream | `STORAGE.rings`, claimed by the stream | [`RINGS`] cells |
//! | the observer, with the admin queryable and the config subscriber | [`install_observer`]'s `APP` | the registries' own capacities |
//! | the commanders of each verb | [`COMMANDERS`], read from the build when it compiles | [`MAX_COMMANDERS`] a verb |
//! | the counter of each commander of a sealed command | [`SEAL`], sized from the lists when the image is built | a slot per zid the lists name |
//! | the host, the factory and the node | `STORAGE.run`, built once | [`RUN`] bytes, from the types' sizes |
//!
//! # What it takes, and from whom
//!
//! The node listens on `tls/` ([`TLS_PORT`]) and on nothing else: a zid is proven only by a secure
//! channel (decision D1 of `docs/session-lifecycle-intent.md`), and the authority over the four
//! lifecycle verbs is a function of the zid the link proved (decision D12). A peer that opens a
//! session over the channel is that peer's zid, and the verbs it asks are answered for it only if
//! the build listed it for them (`CONFIG_WZ_COMMANDERS_OPEN`, `_CLOSE`, `_RESET`, `_STATUS`, each a
//! comma-separated list of lowercase hex zids): a verb with no list is commanded by nobody. There
//! is no pipe on this image, so the lists are the whole authority, and an image built with none
//! binds the verbs for no one.
//!
//! A verb may also arrive as a command sealed by a listed commander's key, in the query's attachment
//! (decision D17): it is decided for the commander whose key signed it, whatever link carried it,
//! once [`SEAL`] verified it with the channel library's ES256 and found it fresh. Every query that
//! reaches the verbs and carries an attachment is read by that verifier (decision D25), and every
//! reply to a command whose signature verified is sealed with the key of the node's identity, the
//! one its secure channel proves, and bound to the command (decision D21).
//!
//! # What this build is
//!
//! The Rust image has no allocator: it declares none (`zephyr_image_no_heap!`), and the session tier
//! is the slot profile's. The kernel's own heap (the network stack's and the POSIX layer's) is
//! `CONFIG_HEAP_MEM_POOL_SIZE`'s. The channel's arena is `CONFIG_MBEDTLS_HEAP_SIZE`'s, and the packet
//! and buffer pools a TLS server's first flight needs are the image's to state
//! (`overlays/qemu_admin_fixed_tls.conf` says why).

use core::cell::{Cell, RefCell};
use core::net::IpAddr;

use wz::runtime_zephyr::glue::{log, log_args, stack_usage, yield_us};
use wz::runtime_zephyr::net::await_board_ip;
use wz::runtime_zephyr::stack::StackWatch;
use wz::runtime_zephyr::stream::{ZephyrTcpDial, ZephyrTcpListener, ZephyrTcpSocket};
use wz::runtime_zephyr::{ZephyrClock, ZephyrEntropy};
use wz_runtime_coop::ip_stack::IpTlsAcceptor;
use wz_runtime_coop::session_drive::{pump_task_cell_bytes, PumpSlots, SlotStack};
use wz_runtime_coop::session_runtime::SessionHandle;
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime, RuntimeCell};
use wz_session_core::byte_cells::ByteCells;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::entropy::EntropySource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locator_directory::DirectoryZid;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams};
use wz_session_core::session_slot::SessionSlots;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::slot_observer::{ObserverCell, Requesters};
use wz_session_core::text_out::{FixedText, TextOut};
use wz_session_core::zid_hex::write_zenoh_hex;
use wz_session_core::WhatAmI;
use wz_session_mcu::admin_fixed::{
    distinct_commander_list, distinct_commanders, host_admin_queryable_fixed_with_open, AdminHost,
    AdminSinks, FixedNodeIdentity, FixedNodeStatus, FixedSeal, InBandVerbs, SealStartRefused,
};
use wz_session_mcu::admin_host::{host_connect_writes_fixed, ConnectControl};
use wz_session_mcu::app_layer::{NoReplies, SlotApp, SlotDispatch};
use wz_session_mcu::connect_manager::{CommanderList, Commanders, PeerStore, StoreNode};
use wz_session_mcu::run_arena::{run_bytes_needed, RunArena};
use wz_session_mcu::slot_admin::{AcceptingAdminNode, NodeRefused};
use wz_session_mcu::slot_dial::{EventsOf, SessionFactory};
use wz_session_mcu::slot_host::SessionHost;
use wz_tls_mbedtls::channel::Identity;
use wz_tls_mbedtls::es256::{random_echo, PsaEs256, PsaSigner};
use wz_tls_mbedtls::stream::{AcceptBudget, TlsDial, TlsListener, RING_CELL_BYTES};

use crate::fixed_tls::{self, Stack};
use crate::{resolve_limits, resolve_policy, BATCH_SIZE, IDLE_SLEEP_US, STACK_CHECK_MS, TICK_HZ};

/// The port the node accepts secure channels on.
pub const TLS_PORT: u16 = 7448;
/// Sessions the node holds at most, accepted and dialled together.
pub const SESSIONS: usize = 2;
/// Sessions a peer opened to the node that it holds at once: any of its sessions may be one. A node
/// commanded in band holds the commander's session while a passive intent (decision D10) waits for
/// the session its peer opens, so with a table of one the peer's session would be closed at the door.
const ACCEPTS: usize = SESSIONS;
/// Connections that may queue on the port before the node takes them off it.
const BACKLOG: u8 = 2;
/// The runtime's task table: a pump task per session and no other task. A session holds its task's
/// cell until its handles are let go, which is the moment its slot is freed, so a node never holds
/// more cells than sessions (`session_pool_exhaustion` fills a node's tables to exactly its sessions
/// and readmits a peer into the cell a closed session freed).
const TASKS: usize = SESSIONS;
/// Bytes of one task cell: what the task of a session is, as the compiler lays it out for this
/// image's types, and not a figure written beside it. With the limits this node does not use stated
/// as zero (`overlays/qemu_admin_fixed_tls.conf`) the application layer is small (its requesters,
/// the registries of pending queries, are 4.8 KB where the limits are not zero), and a layer that
/// grows grows the cell, which is never one the spawn refuses.
const TASK_BYTES: usize = pump_task_cell_bytes::<
    Clock,
    <Stack as SlotStack>::Pump,
    Driver,
    EventsOf<<Factory as SessionFactory<Clock, Driver>>::Events>,
>();
/// Timers the runtime holds: the handshake and lease deadlines of the sessions.
const TIMERS: usize = 4;
/// Extra bytes a link's receive buffer holds beyond one batch.
const RX_SLACK: usize = 64;
/// The receive buffer of a session's driver, and the storage its frames are encoded into.
const RX: usize = BATCH_SIZE as usize + RX_SLACK;
const TX: usize = BATCH_SIZE as usize;
/// The secure channel's streams at once, each holding a cell of the ring table: one for each
/// session, accepted or dialled, and the one handshake the listener runs before its session is.
const RINGS: usize = SESSIONS + 1;
/// The longest the listener lets one inbound handshake take, in milliseconds: a software P-256
/// handshake takes about a second and a half per role on the kit (Round 3495).
const ACCEPT_TIMEOUT_MS: u64 = 20_000;
/// The version the node reports.
const VERSION: &str = "wz-zephyr-admin-node";
/// How long the node waits for the board to have an address.
const ADDRESS_WAIT_MS: u32 = 30_000;
/// The widest locator text, of either family the node's address may be:
/// `tls/[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535`, 62 bytes.
const LOCATOR_BYTES: usize = 62;
/// The most commanders one verb lists.
pub const MAX_COMMANDERS: usize = 4;
/// The longest console line that says which accepted sessions are established: the prefix, and for
/// each session a separator, the zid in at most 32 hex digits and ` not verified`.
const ACCEPTED_LINE_BYTES: usize = 32 + ACCEPTS * (2 + 32 + 13);

type Clock = ZephyrClock<TICK_HZ>;
type Driver = <Stack as SlotStack>::Driver;
type Host = SessionHost<Clock, Stack, ZephyrEntropy, SESSIONS, SESSIONS>;
type Acceptor = IpTlsAcceptor<
    TlsListener<ZephyrTcpListener>,
    wz::runtime_zephyr::net::ZephyrUdpSocket,
    ZephyrTcpSocket,
>;
type Node = AcceptingAdminNode<
    'static,
    Clock,
    Stack,
    Stack,
    Factory,
    Acceptor,
    SESSIONS,
    SESSIONS,
    ACCEPTS,
>;

/// The bytes of the arena the host, the factory and the node are built in: the sizes of the three,
/// so that a node that grows is a number that follows and not a start that fails.
const RUN: usize = run_bytes_needed(&[
    (core::mem::size_of::<Host>(), core::mem::align_of::<Host>()),
    (
        core::mem::size_of::<RefCell<Factory>>(),
        core::mem::align_of::<RefCell<Factory>>(),
    ),
    (
        core::mem::size_of::<NodeCell>(),
        core::mem::align_of::<NodeCell>(),
    ),
]);

/// The node as it is built in the arena: made there whole, or the reason it could not be.
type NodeCell = Result<Node, NodeRefused>;

type Slots =
    SessionSlots<CoopRuntime<Clock, Driver>, CoopTime<Clock>, Driver, ZephyrEntropy, SESSIONS>;
/// The bytes ONE typed session slot takes in this image, as the compiler lays it out for the target.
const SLOT_BYTES: usize = Slots::slot_bytes();

// The tables are held under the numbers the deploy file states for the machine (`session_pool`): the
// sessions fit the generated table, the runtime's tables fit the task and timer ceilings, and ONE
// typed session slot fits the generated slot ceiling. A deploy file that lowers a number, or an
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

/// The bytes of a cookie-signing key.
const SIGNING_KEY_BYTES: usize = 32;

/// The node's big tables, in one `static` whose initial value is ALL ZERO BYTES, so the linker places
/// it in `.bss`: one non-zero byte anywhere in a `static` moves all of it. What starts non-zero is in
/// [`Control`] and [`OPEN`], which are small.
struct Statics {
    runtime: RuntimeCell<Clock, TASKS, TASK_BYTES, TIMERS>,
    sessions: Slots,
    pumps: PumpSlots<Clock, <Stack as SlotStack>::Pump, SESSIONS, Driver>,
    /// The receive buffers the links claim, one batch long each.
    rx: ByteCells<RX, SESSIONS>,
    /// The buffers the links' frames are encoded into, one batch long each.
    tx: ByteCells<TX, SESSIONS>,
    /// The two rings of each secure stream, out of the stream so that a link moves into its slot
    /// without them.
    rings: ByteCells<RING_CELL_BYTES, RINGS>,
    /// The machines of what the node holds by its zid or dials, some 10 KB: here, with the other
    /// tables, and not on the stack of the thread that runs the node.
    peers: PeerStore,
    /// The host, the factory and the node, built once.
    run: RunArena<RUN>,
}

// SAFETY: the profile's rule, stated on the type: the node is driven by one cooperative loop on one
// thread, which is the only thing that reaches these tables; each member is `Sync` by the same rule.
unsafe impl Sync for Statics {}

impl Statics {
    const fn new() -> Self {
        Self {
            runtime: RuntimeCell::new(),
            sessions: SessionSlots::new(),
            pumps: PumpSlots::new(),
            rx: ByteCells::new(),
            tx: ByteCells::new(),
            rings: ByteCells::new(),
            peers: PeerStore::new(),
            run: RunArena::new(),
        }
    }
}

static STORAGE: Statics = Statics::new();

/// What the node starts with and which is not zero: the counters and the write permit. Writes are
/// PERMITTED on this node: upstream's default is to refuse, and the node opts in, because being
/// reconfigured is what it is for.
struct Control {
    status: FixedNodeStatus<SESSIONS>,
    control: ConnectControl,
}

// SAFETY: the profile's rule: one cooperative loop on one thread reaches it.
unsafe impl Sync for Control {}

static CONTROL: Control = Control {
    status: FixedNodeStatus::new(true),
    control: ConnectControl::new(true),
};
static ADMIN: AdminHost<1024> = AdminHost::new();

/// The text of a build's commander list, or the empty list when the build states none.
macro_rules! commanders_of {
    ($name:literal) => {
        CommanderList::<MAX_COMMANDERS>::parse(match option_env!($name) {
            Some(text) => text,
            None => "",
        })
    };
}

/// The zids that may command each verb, read from the build when the image is compiled
/// (`CONFIG_WZ_COMMANDERS_*`): a text that is not a list of lowercase hex zids, or names more than
/// [`MAX_COMMANDERS`], stops the build. A verb with no list is commanded by nobody. Constants, so
/// the verifier of sealed commands is sized from them when the image is built; the node's policy
/// borrows the statics.
const OPEN_COMMANDERS: CommanderList<MAX_COMMANDERS> = commanders_of!("WZ_COMMANDERS_OPEN");
const CLOSE_COMMANDERS: CommanderList<MAX_COMMANDERS> = commanders_of!("WZ_COMMANDERS_CLOSE");
const RESET_COMMANDERS: CommanderList<MAX_COMMANDERS> = commanders_of!("WZ_COMMANDERS_RESET");
const STATUS_COMMANDERS: CommanderList<MAX_COMMANDERS> = commanders_of!("WZ_COMMANDERS_STATUS");
static OPEN_LIST: CommanderList<MAX_COMMANDERS> = OPEN_COMMANDERS;
static CLOSE_LIST: CommanderList<MAX_COMMANDERS> = CLOSE_COMMANDERS;
static RESET_LIST: CommanderList<MAX_COMMANDERS> = RESET_COMMANDERS;
static STATUS_LIST: CommanderList<MAX_COMMANDERS> = STATUS_COMMANDERS;

/// The four lists, one per verb, as the commanders of sealed commands are counted from them.
macro_rules! commander_lists {
    () => {
        [
            OPEN_COMMANDERS.as_slice(),
            CLOSE_COMMANDERS.as_slice(),
            RESET_COMMANDERS.as_slice(),
            STATUS_COMMANDERS.as_slice(),
        ]
    };
}

/// How many commanders the node keeps a counter for, for their sealed commands: every zid the
/// lists name, each once, so the window has a slot for each and for no other key (decision D19).
const SEALED_COMMANDERS: usize = distinct_commanders(&commander_lists!());

/// The one peer the build knows where to find (`CONFIG_WZ_PEER_NODE_ZID` and `_LOCATOR`): declared to
/// the node's directory at start as a permanent hint, so an `open` for that zid has a locator to dial
/// for it. Empty when the build states none.
static PEER_ZID: CommanderList<1> = CommanderList::parse(match option_env!("WZ_PEER_NODE_ZID") {
    Some(text) => text,
    None => "",
});
const PEER_LOCATOR: &str = match option_env!("WZ_PEER_NODE_LOCATOR") {
    Some(text) => text,
    None => "",
};

/// The node's in-band verbs: the store its connect manager holds the nodes in, judged by the lists
/// above, and the verifier of the sealed commands a query may carry ([`SEAL`], handed over at
/// start). A `static` of its own, because it holds references and so does not start as zero bytes,
/// which is what keeps [`Storage`] in `.bss`. With `CONFIG_WZ_LIMIT_MAX_PEER_NODES` at its default
/// of zero the node has no room to hold a peer, and `open` answers `refused` for that, by name.
static OPEN: InBandVerbs<StoreNode<Commanders>> = InBandVerbs::new(StoreNode::new(
    &STORAGE.peers,
    Commanders {
        open: OPEN_LIST.as_slice(),
        close: CLOSE_LIST.as_slice(),
        reset: RESET_LIST.as_slice(),
        status: STATUS_LIST.as_slice(),
    },
));

/// The sealed commands the verbs may be asked with (decisions D17 and D21): ES256 by the secure
/// channel's library, a slot for each commander the lists name (decision D19), started with the
/// node's zid, the key of its identity, which seals the replies, and the echo of this start.
static SEAL: FixedSeal<PsaEs256, PsaSigner<'static>, SEALED_COMMANDERS> =
    FixedSeal::new(PsaEs256, distinct_commander_list(&commander_lists!()));

/// Start verifying the sealed commands sent to the node whose identity is `identity`, sealing the
/// replies to them with its key, and hand both to the verbs before their queryable is registered. A
/// commander the node holds no counter for carries the echo drawn here, from the generator the
/// secure channel's library draws its keys from, so a command sealed before this start is not taken
/// again (RFC 8613, appendix B.1.2). A node whose identity is no P-256 key verifies nothing: it
/// could answer no command it took.
fn start_seal(identity: &'static Identity) -> Result<(), &'static core::ffi::CStr> {
    let key = PsaSigner::new(identity)
        .ok_or(c"wz: FAIL - the node's key cannot seal the replies to its sealed commands")?;
    let echo = random_echo()
        .ok_or(c"wz: FAIL - the node could not draw the echo of its sealed commands")?;
    match SEAL.start(identity.zid(), key, echo) {
        Ok(()) => {}
        Err(SealStartRefused::WrongNode) => {
            return Err(c"wz: FAIL - the key that seals the node's replies is not its zid's");
        }
        Err(SealStartRefused::Twice) => {
            return Err(c"wz: FAIL - the verifier of the sealed commands was started twice");
        }
    }
    if OPEN.verify_sealed_with(&SEAL) {
        Ok(())
    } else {
        Err(c"wz: FAIL - the verifier of the sealed commands was handed over twice")
    }
}

/// The registrations the node's observer holds, all closed types: the config-write subscriber and
/// the admin queryable, which binds the in-band verbs.
type Sinks = AdminSinks<1024, SESSIONS, InBandVerbs<StoreNode<Commanders>>>;

/// What the node makes its sessions from: the entropy, the parameters and the application layer (the
/// process-wide observer, with the node's own admin surface registered on it).
struct Factory {
    zid: [u8; CREDENTIAL_ZID_BYTES],
    key: [u8; SIGNING_KEY_BYTES],
    observer: &'static ObserverCell<Sinks>,
    /// The snapshot every session is made with.
    policy: SessionPolicy,
    /// The limits every session is made with, which the peer tables of its slot are held to.
    limits: SessionLimits,
}

impl SessionFactory<Clock, Driver> for Factory {
    type Entropy = ZephyrEntropy;
    type Events = SlotDispatch<Clock, NoReplies, NoReplies, Sinks, Driver>;

    fn entropy(&mut self) -> ZephyrEntropy {
        ZephyrEntropy
    }

    /// zenoh 1.x's handshake shape, with a batch the receive slot holds whole. A node that accepts
    /// presents itself as a peer.
    fn params(&mut self) -> SessionInitParams {
        SessionInitParams {
            whatami: WhatAmI::Peer,
            zid: SessionZid::from_array(self.zid),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: BATCH_SIZE,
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

    fn events(&mut self, handle: &SessionHandle<Clock, Driver>) -> Self::Events {
        SlotDispatch::new(self.observer, handle.clone(), Requesters::new())
    }
}

/// `tls/a.b.c.d:port` or `tls/[ipv6]:port` for `address`, in fixed text.
fn locator(address: IpAddr) -> FixedText<LOCATOR_BYTES> {
    let mut text = FixedText::new();
    text.push_str("tls/");
    text.push_socket_addr(core::net::SocketAddr::new(address, TLS_PORT));
    text
}

/// Milliseconds on the kernel's monotonic tick: the clock the listener's deadline reads.
fn clock_ms() -> u64 {
    Clock::default().now_us() / 1000
}

/// The established sessions peers opened to the node: the zid each one's INIT claims, and whether
/// the key of its link proved that zid. In the order the node holds them.
type Accepted = [Option<(DirectoryZid, bool)>; ACCEPTS];

/// The accepted sessions the console last said the node holds. A `static` and not a local of
/// `run`, whose frame is under every call the node makes.
struct AcceptedSaid(Cell<Accepted>);

// SAFETY: the profile's rule: one cooperative loop on one thread reaches it.
unsafe impl Sync for AcceptedSaid {}

static ACCEPTED_SAID: AcceptedSaid = AcceptedSaid(Cell::new([None; ACCEPTS]));

/// Say on the console which accepted sessions are established, each by the zid it claims and
/// whether its key proved that zid, when that set changed since the last line. A lane reads the last
/// such line as what the node holds: a session a peer opened under a claim its key does not prove is
/// held as `not verified`, and a session that ended is gone from the line.
#[inline(never)]
fn say_accepted(node: &Node) {
    let mut now: Accepted = [None; ACCEPTS];
    let established = node
        .accepted()
        .filter(|session| session.actions().is_established());
    for (row, session) in now.iter_mut().zip(established) {
        let actions = session.actions();
        *row = actions
            .peer_zid_array()
            .map(|zid| (zid, actions.peer_identity_verified()));
    }
    if now == ACCEPTED_SAID.0.get() {
        return;
    }
    ACCEPTED_SAID.0.set(now);
    let mut line: FixedText<ACCEPTED_LINE_BYTES> = FixedText::new();
    line.push_str("zephyr-admin-node: accepted");
    let mut separator = " ";
    for (zid, verified) in now.iter().flatten() {
        line.push_str(separator);
        write_zenoh_hex(zid, &mut line);
        line.push_str(if *verified {
            " verified"
        } else {
            " not verified"
        });
        separator = ", ";
    }
    if separator == " " {
        line.push_str(" none");
    }
    log_args(format_args!("{}", line.prefix()));
}

/// Build the observer in `APP`, where it stays, and register the node's own surface on it: the
/// config-write subscriber and the admin queryable binding the in-band verbs. The reason, as the
/// console line, when one is refused.
///
/// Its own function, not inlined into [`start`], for the stack: the temporaries of the registration
/// are as large as a few KB, and a frame that holds them is held for as long as the node runs.
#[inline(never)]
fn install_observer(
    zid_hex: &str,
    locators: &[&str],
    limits: SessionLimits,
) -> Result<&'static ObserverCell<Sinks>, &'static core::ffi::CStr> {
    static APP: SlotApp<Sinks> = SlotApp::new();
    let identity = FixedNodeIdentity::new(zid_hex, "peer", VERSION, locators)
        .map_err(|_| c"wz: FAIL - the node's identity does not fit its fixed fields")?;
    let installed = APP.install_with(|observer| {
        observer.limit_to(&limits);
        if host_connect_writes_fixed(
            &mut observer.tables.subscribers,
            zid_hex,
            "peer",
            &CONTROL.control,
        )
        .is_err()
        {
            return Err(c"wz: FAIL - the node's observer refused its config subscriber");
        }
        if host_admin_queryable_fixed_with_open(
            &mut observer.tables.queryables,
            identity,
            &CONTROL.status,
            &ADMIN,
            Some(&CONTROL.control),
            Some(&CONTROL.control),
            &OPEN,
        )
        .is_err()
        {
            return Err(c"wz: FAIL - the node's observer refused its admin queryable");
        }
        Ok(())
    });
    match installed {
        Ok((observer, Ok(()))) => Ok(observer),
        Ok((_, Err(why))) => Err(why),
        Err(_) => Err(c"wz: FAIL - the observer was installed twice"),
    }
}

/// The node, set up and not yet gone round: what [`run`]'s loop reads each pass.
struct Running {
    local: CoopLocalSet<Clock>,
    node: &'static mut Node,
}

/// Everything [`run`] does before the node's first round: the key, the address, the identity, the
/// listener and the node, set up. `Err` is the exit code of a node that could not start.
///
/// Out of line: [`run`] is the bottom of the main thread's stack for the node's whole life, so what
/// it holds is under every call the node makes, and the identity, the stack and the node's parts
/// are in this frame, which is gone before the first round.
#[inline(never)]
fn start() -> Result<Running, i32> {
    // The cookie-signing key is a secret, so it comes from the board's entropy source and a board
    // that cannot supply it stops the node: a predictable key is worse than no node.
    let mut key = [0u8; SIGNING_KEY_BYTES];
    if ZephyrEntropy.try_fill_bytes(&mut key).is_err() {
        log(c"wz: FAIL - the board's entropy source could not fill the signing key");
        return Err(2);
    }
    let Some(address) = await_board_ip(ADDRESS_WAIT_MS) else {
        log(c"wz: FAIL - the board's interface never got an address of its family");
        return Err(1);
    };
    // The node's zid is the one its key names (decision D1), and its certificate is printed for the
    // peer's operator to pin.
    let channel = match fixed_tls::identity(c"CN=wz-zephyr-admin") {
        Ok(channel) => channel,
        Err(why) => {
            log(why);
            return Err(2);
        }
    };
    channel.certificate_pem(log_args);
    let zid: DirectoryZid = channel.zid();
    // The verbs verify a sealed command from their first query on.
    if let Err(why) = start_seal(channel) {
        log(why);
        return Err(2);
    }

    let mut zid_text: FixedText<33> = FixedText::new();
    write_zenoh_hex(&zid, &mut zid_text);
    let own_locator = locator(address);
    let limits = resolve_limits();
    let observer = match install_observer(zid_text.prefix(), &[own_locator.prefix()], limits) {
        Ok(observer) => observer,
        Err(why) => {
            log(why);
            return Err(3);
        }
    };

    let Some(runtime) = STORAGE.runtime.start::<Driver>(Clock::default()) else {
        log(c"wz: FAIL - the runtime was started twice");
        return Err(3);
    };
    let local = CoopLocalSet::new(&runtime);
    let budget = AcceptBudget {
        clock: clock_ms,
        timeout_ms: ACCEPT_TIMEOUT_MS,
    };
    let policy = resolve_policy();
    let dial = ZephyrTcpDial::DEFAULT.keeping_alive(policy.tcp_keepalive());
    let stack = fixed_tls::accepting_stack(
        address,
        &STORAGE.rx,
        &STORAGE.tx,
        &STORAGE.rings,
        channel,
        budget,
        dial,
    );
    let Ok(port) = ZephyrTcpListener::listen_with(
        core::net::SocketAddr::from((address, TLS_PORT)),
        BACKLOG,
        policy.tcp_keepalive(),
    ) else {
        log(c"wz: FAIL - the node could not listen on its secure port");
        return Err(3);
    };
    let Ok(listener) = TlsDial::new(dial, channel)
        .with_accept(budget)
        .with_rings(&STORAGE.rings)
        .listener(port)
    else {
        log(c"wz: FAIL - the node's listener could not take secure channels");
        return Err(3);
    };
    let acceptor = stack.tls_acceptor(listener);

    let host = STORAGE
        .run
        .put(|| {
            SessionHost::new(
                CoopLocalSet::new(&runtime),
                &STORAGE.sessions,
                &STORAGE.pumps,
                stack,
            )
        })
        .ok_or_else(|| {
            log(c"wz: FAIL - the node's arena was used before");
            3
        })?;
    let host: &'static Host = host;
    let factory = STORAGE
        .run
        .put(|| {
            RefCell::new(Factory {
                zid,
                key,
                observer,
                policy,
                limits,
            })
        })
        .ok_or(3)?;
    let factory: &'static RefCell<Factory> = factory;
    // Made by the arena's call, where it is kept: a node made here and handed to the arena is a
    // value of this frame, and so of the frame beneath every dial the node's start makes.
    let node = STORAGE
        .run
        .put(|| {
            AcceptingAdminNode::new(
                host,
                stack,
                acceptor,
                factory,
                &CONTROL.control,
                &STORAGE.peers,
                &CONTROL.status,
                zid_text.prefix(),
                "peer",
                SessionTimeouts::from_build(),
            )
        })
        .ok_or(3)?;
    let Ok(node) = node else {
        log(c"wz: FAIL - the node's admin keys do not fit");
        return Err(3);
    };
    if let Some(peer) = PEER_ZID.as_slice().first() {
        let now_ms = Clock::default().now_us() / 1000;
        if node
            .core_mut()
            .declare_node(*peer, PEER_LOCATOR, now_ms)
            .is_err()
        {
            log(c"wz: FAIL - the peer the build names has no room in the node's directory");
            return Err(3);
        }
    }
    // The line a lane (or a person at the console) waits for: who the node claims to be and where it
    // takes secure channels.
    log_args(format_args!(
        "ZEPHYR-WZ-ADMIN READY {} {}",
        zid_text.prefix(),
        own_locator.prefix(),
    ));
    Ok(Running { local, node })
}

/// Assemble the node and run it. Returns only when it cannot start; the value is the reason, as a
/// nonzero code the C `main()` prints.
pub fn run() -> i32 {
    let running = match start() {
        Ok(running) => running,
        Err(code) => return code,
    };
    let clock = Clock::default();
    let mut reported = 0;
    // The node is the stack's only tenant, so its own reading of it is the one that counts: a line
    // when the peak grows, which a lane reads the last of.
    let mut stack = StackWatch::new();
    let mut next_stack_check_ms = 0u64;
    let mut arena_reported = 0usize;
    loop {
        running.local.run_until_idle();
        let now_ms = clock.now_us() / 1000;
        running.node.tick(now_ms);
        if now_ms >= next_stack_check_ms {
            next_stack_check_ms = now_ms + STACK_CHECK_MS;
            if let Some(usage) = stack.observe_peak(stack_usage()) {
                log_args(format_args!(
                    "stack: peak {} of {} bytes",
                    usage.peak(),
                    usage.size
                ));
            }
            // The channel's arena, read the same way: a line when its peak grows.
            if let Some((peak, size)) = fixed_tls::arena_peak_growth(&mut arena_reported) {
                log_args(format_args!("tls arena: peak {peak} of {size} bytes"));
            }
        }
        say_accepted(running.node);
        let sessions = CONTROL.status.session_count();
        if sessions != reported {
            reported = sessions;
            log_args(format_args!("zephyr-admin-node: {reported} session(s)"));
        }
        // The net stack's own threads, and the tick, need this thread's CPU: the sockets' stack is
        // run by the kernel, not polled from here, so every pass gives it a tick.
        yield_us(IDLE_SLEEP_US);
    }
}
