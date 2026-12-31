// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What the pico C ABI does when memory runs out, and how much memory its traffic takes.
//!
//! Two instruments, both over the program's own transport (an in-memory pipe, no socket), on the
//! engine the build has, and both run by Layer S, never by a default `cargo test` (every test is
//! `#[ignore]`d):
//!
//! * **A failed allocation at every point of a call.** For `z_open`, `z_declare_subscriber`,
//!   `z_declare_queryable`, `z_declare_publisher`, `z_put` and `z_get`: a run with no failure
//!   counts the allocations the process makes while the call runs (N), and then for every n from
//!   1 until a run makes fewer than n, a run of its own whose n-th allocation fails. Each run is a
//!   process of its own (this executable, started again on one test with the point in its
//!   environment), because a failed allocation may end the process, and a process must be judged
//!   from outside then. A run ends in one of three ways: the call returned (its code, and once the
//!   sessions are closed whether every closure was dropped, both transports were let go and no
//!   block made while the call ran is still live); the process ended in Rust's
//!   allocation-failure handler (it aborts, with its message on stderr); or anything else (a
//!   signal, a failed assertion, a run that did not end in time), which fails every build.
//! * **The allocations of traffic between open sessions.** Once both sessions are open and
//!   their routes are made, puts (and gets) are counted: how many allocations the process made
//!   for them and how many bytes those asked for. The count is a process of its own too.
//!
//! What a call leaves behind is the blocks made while it ran that are still live once the
//! sessions are closed and the process has settled, followed by address
//! (`pipe_pair::window_blocks_live`): the run with no failure leaves none, and neither may a run
//! whose call met its failure. A call that returns after its failure answers a named allocation
//! error (`NAMED_ALLOCATION_ERRORS`); a `z_open` whose failure fell on the listening session
//! answers what zenoh-pico's open answers for that side's end of the handshake, and only where the
//! pipe saw that end (`listening_sides_code`). A count of every block the process holds would
//! also take in what the process makes once for its life outside the call (the runtime's threads, a lock table grown
//! to their number, a timer's task that ends at its next wake), which moves from run to run.
//!
//! What a build is held to depends on its memory, which `MEMORY_TAKEN_AT_OPEN` states. A build
//! that answers a failed allocation of its open with a named error leaves nothing behind there,
//! which is asserted; one whose open takes its memory from the heap ends the process in the
//! handler, and the sweep measures and prints that. A call after the open allocates nothing, the
//! session having taken its memory at `z_open`, and neither does traffic between open sessions,
//! which is asserted. The run of such a call also counts what opening its sessions allocated,
//! which must be more than none: the counter sees the heap, so the call's 0 is a reading.
//!
//! The allocator and the two sessions over the pipe are `support/pipe_pair.rs`'s, which the
//! no-heap measurement (`no_heap_after_open.rs`) shares; the allocator is installed below as this
//! executable's own (`#[global_allocator]`), which is why the file is an executable of its own.

use wz_test_panics as _;

use std::ffi::{CStr, CString};
use std::fmt::Write as _;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_capi_pico::result::{
    Z_ERR_MESSAGE_UNEXPECTED, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_ERR_TRANSPORT_RX_DURATION_EXPIRED,
    Z_ERR_TRANSPORT_RX_FAILED,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_declare_publisher, z_open,
    z_owned_config_t, z_owned_publisher_t, z_owned_queryable_t, z_owned_session_t,
    z_owned_subscriber_t, z_publisher_move, z_queryable_move, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_subscriber_move, z_undeclare_publisher,
    z_undeclare_queryable, z_undeclare_subscriber, z_view_keyexpr_loan, zp_config_insert, ZResult,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::kept_port::KeptPort;

#[path = "support/pipe_pair.rs"]
mod pipe_pair;

use pipe_pair::{
    close_window, config_over, count_panics, declare_queryable, declare_subscriber, get,
    name_this_thread, open_window, payload, place_name, put, query_closure, reply_closure,
    sample_closure, trace_window, view, wait_for, window_blocks_live, window_blocks_unfollowed,
    window_trace, Injecting, ListeningAnswer, Pair, Point, Seen, ANSWERED_GET_TIMEOUT_MS, DATA_KEY,
    DECLARED_KEY, GET_TIMEOUT_MS, PANICS, WAIT_BOUND,
};

/// Whether this build answers every failed allocation with a named error and leaves nothing
/// behind, its open included. Both engines of this crate take what an open reserves from the heap,
/// where a failed allocation ends the process in Rust's allocation-failure handler, so the sweep
/// of `z_open` measures and prints that and asserts what holds of every build. A fixed-memory
/// build sets this from its feature.
const MEMORY_TAKEN_AT_OPEN: bool = false;

/// The codes a call may answer a failed allocation with: pico's own for it
/// (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`).
const NAMED_ALLOCATION_ERRORS: [ZResult; 1] = [Z_ERR_SYSTEM_OUT_OF_MEMORY];

/// The code a dialler's `z_open` answers when its failure fell on the listening session, by what
/// the pipe saw that side do, as zenoh-pico's open answers the same end of its handshake: a Close
/// where its answer should come (a listener that refused the link, its own allocation having
/// failed) is a message out of step, the link let go first is a read that failed, and a dial it
/// took and never answered is a read past its deadline. `None` when the listening side did none
/// of these, so a failure of the caller's own still answers a named allocation error.
fn listening_sides_code(answer: ListeningAnswer) -> Option<ZResult> {
    if answer.closed {
        Some(Z_ERR_MESSAGE_UNEXPECTED)
    } else if answer.let_go {
        Some(Z_ERR_TRANSPORT_RX_FAILED)
    } else if answer.asked && !answer.answered {
        Some(Z_ERR_TRANSPORT_RX_DURATION_EXPIRED)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------
// The allocator, counting every call and failing one on request (`support/pipe_pair.rs`).

#[global_allocator]
static ALLOCATOR: Injecting = Injecting;

/// How long the blocks a call made may take to be let go of once its sessions are closed: a
/// session's keepalive task ends at its next wake, within one lease (10 s by default).
const SETTLE_BOUND: Duration = Duration::from_secs(10);

/// The blocks of the last window still live once the process settled: `kept` as soon as no more
/// are, or the fewest seen within `longest`. A thread or a task that is ending lets go of what it held
/// as it ends, so a single reading taken at once would count it.
fn settled_window_blocks(longest: Duration, kept: u64) -> u64 {
    let start = Instant::now();
    let mut lowest = window_blocks_live();
    while lowest > kept && start.elapsed() < longest {
        std::thread::sleep(Duration::from_millis(20));
        lowest = lowest.min(window_blocks_live());
    }
    lowest
}

// ---------------------------------------------------------------------------------------------
// The calls a failed allocation is put into.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Open,
    /// `z_open` over the host's own sockets, the first of its process.
    OpenHost(HostOpen),
    DeclareSubscriber,
    DeclareQueryable,
    DeclarePublisher,
    Put,
    Get,
}

/// How the session of [`Call::OpenHost`] reaches its peers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostWay {
    ListenTcp,
    /// To a session that listens in the same process, opened before the call.
    DialTcp,
    ListenUdp,
    Group,
    /// Of the pre-shared key its endpoint states.
    ListenTls,
}

/// What the config of a [`HostOpen`] states besides its endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stated {
    Nothing,
    /// A dictionary of key ids, and a path of the endpoint whose links a receive, a lease and a
    /// dispatch task of its own turn.
    Links,
    /// The end-to-end protection of what the node sends and of what it receives and supervises.
    Protection,
}

/// An open over the host's own sockets: what the pipe of the other calls stands in for, the host's
/// readiness sets and the pool of threads its links are read on, is made in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HostOpen {
    way: HostWay,
    stated: Stated,
}

impl HostOpen {
    const ALL: [Self; 11] = {
        const fn of(way: HostWay, stated: Stated) -> HostOpen {
            HostOpen { way, stated }
        }
        [
            of(HostWay::ListenTcp, Stated::Nothing),
            of(HostWay::ListenTcp, Stated::Links),
            of(HostWay::ListenTcp, Stated::Protection),
            of(HostWay::DialTcp, Stated::Nothing),
            of(HostWay::DialTcp, Stated::Links),
            of(HostWay::DialTcp, Stated::Protection),
            of(HostWay::ListenUdp, Stated::Nothing),
            of(HostWay::ListenUdp, Stated::Links),
            of(HostWay::Group, Stated::Nothing),
            of(HostWay::Group, Stated::Links),
            of(HostWay::ListenTls, Stated::Nothing),
        ]
    };

    /// Whether the build opens it.
    fn is_built(self) -> bool {
        (match self.way {
            HostWay::ListenTcp | HostWay::DialTcp => true,
            HostWay::ListenUdp => cfg!(all(feature = "link-udp", feature = "udp-listen")),
            HostWay::Group => cfg!(feature = "multicast-transport"),
            HostWay::ListenTls => cfg!(feature = "link-tls-psk"),
        }) && match self.stated {
            Stated::Nothing => true,
            Stated::Links => cfg!(feature = "link-tasks"),
            Stated::Protection => cfg!(feature = "config-e2e"),
        }
    }

    fn name(self) -> &'static str {
        match (self.way, self.stated) {
            (HostWay::ListenTcp, Stated::Nothing) => "z_open/listen-tcp",
            (HostWay::ListenTcp, Stated::Links) => "z_open/listen-tcp/stated",
            (HostWay::ListenTcp, Stated::Protection) => "z_open/listen-tcp/protected",
            (HostWay::DialTcp, Stated::Nothing) => "z_open/dial-tcp",
            (HostWay::DialTcp, Stated::Links) => "z_open/dial-tcp/stated",
            (HostWay::DialTcp, Stated::Protection) => "z_open/dial-tcp/protected",
            (HostWay::ListenUdp, Stated::Nothing) => "z_open/listen-udp",
            (HostWay::ListenUdp, Stated::Links) => "z_open/listen-udp/stated",
            (HostWay::ListenUdp, Stated::Protection) => "z_open/listen-udp/protected",
            (HostWay::Group, Stated::Nothing) => "z_open/group",
            (HostWay::Group, Stated::Links) => "z_open/group/stated",
            (HostWay::Group, Stated::Protection) => "z_open/group/protected",
            (HostWay::ListenTls, Stated::Nothing) => "z_open/listen-tls",
            (HostWay::ListenTls, Stated::Links) => "z_open/listen-tls/stated",
            (HostWay::ListenTls, Stated::Protection) => "z_open/listen-tls/protected",
        }
    }

    /// The config of the open, its endpoint at `port` of the loopback, one the kernel picks for 0. A
    /// group is told the number in its address: a port no kernel hands out, which any number of groups
    /// bind, and members no other process of the sweep is heard by.
    #[cfg(feature = "link-tcp")]
    unsafe fn config(self, port: u16) -> z_owned_config_t {
        let [high, low] = port.to_be_bytes();
        let (key, endpoint) = match self.way {
            HostWay::ListenTcp => (Z_CONFIG_LISTEN_KEY, format!("tcp/127.0.0.1:{port}")),
            HostWay::DialTcp => (Z_CONFIG_CONNECT_KEY, format!("tcp/127.0.0.1:{port}")),
            HostWay::ListenUdp => (Z_CONFIG_LISTEN_KEY, format!("udp/127.0.0.1:{port}")),
            HostWay::Group => (
                Z_CONFIG_LISTEN_KEY,
                format!("udp/239.231.{high}.{low}:7491#iface=lo"),
            ),
            HostWay::ListenTls => (
                Z_CONFIG_LISTEN_KEY,
                format!(
                    "tls/127.0.0.1:{port}#psk=000102030405060708090a0b0c0d0e0f;psk_identity=node"
                ),
            ),
        };
        let endpoint = CString::new(endpoint).expect("a locator holds no NUL");
        let mode = if self.way == HostWay::DialTcp {
            c"client"
        } else {
            c"peer"
        };
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in [(Z_CONFIG_MODE_KEY, mode), (key, endpoint.as_c_str())] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr()),
                Z_OK
            );
        }
        match self.stated {
            Stated::Nothing => {}
            Stated::Links => state_all(&mut cfg, &endpoint),
            Stated::Protection => state_protection(&mut cfg),
        }
        cfg
    }
}

/// State a dictionary of key ids in `cfg`, and a path of `endpoint` that asks every task a path
/// may have.
#[cfg(all(feature = "link-tcp", feature = "link-tasks"))]
unsafe fn state_all(cfg: &mut z_owned_config_t, endpoint: &CStr) {
    use wz_capi_pico::link_settings::{zext_config_set_path, zext_path_tasks_t};
    #[cfg(feature = "shared-key-ids")]
    {
        let (ids, keys) = ([1u16, 2], [c"rig/a".as_ptr(), c"rig/b".as_ptr()]);
        assert_eq!(
            wz_capi_pico::key_ids::zext_config_set_key_ids(
                z_config_loan_mut(cfg),
                ids.as_ptr(),
                keys.as_ptr(),
                ids.len(),
            ),
            Z_OK
        );
    }
    // A path's receive task reads beside the session's own.
    #[cfg(feature = "concurrent-reads")]
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(cfg),
            c"concurrent-reads".as_ptr(),
            c"on".as_ptr(),
        ),
        Z_OK
    );
    let mut tasks: zext_path_tasks_t = std::mem::zeroed();
    tasks.struct_size = size_of::<zext_path_tasks_t>();
    tasks.receive = 1;
    tasks.lease_apart = 1;
    tasks.dispatch_bytes = if cfg!(feature = "link-dispatch") {
        64 * 1024
    } else {
        0
    };
    let endpoints = [endpoint.as_ptr()];
    assert_eq!(
        zext_config_set_path(
            z_config_loan_mut(cfg),
            c"pair".as_ptr(),
            endpoints.as_ptr(),
            endpoints.len(),
            std::ptr::null(),
            &tasks,
        ),
        Z_OK
    );
}

/// No build without paths asks it (`HostOpen::is_built`).
#[cfg(all(feature = "link-tcp", not(feature = "link-tasks")))]
unsafe fn state_all(_cfg: &mut z_owned_config_t, _endpoint: &CStr) {}

/// State in `cfg` a catalog of two protected messages, one the node sends and one it receives and
/// supervises, so its open makes every table a protected node has.
#[cfg(all(feature = "link-tcp", feature = "config-e2e"))]
unsafe fn state_protection(cfg: &mut z_owned_config_t) {
    let document = c"{ zext: { e2e: { node: 'here', catalog: {
        nodes: [{name: 'here'}, {name: 'there'}],
        e2e_profiles: {
          ev: {name: 'ev',
               fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1},
                        {name: 'length', bytes: 1}],
               crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false,
                     refout: false, xorout: '0x00', cover: ['counter', 'length', '@payload']},
               length: {field: 'length', counts: 'frame'},
               counter: {field: 'counter', max_gap: 2, timeout_ms: 50},
               frame: {max_bytes: 16}},
        },
        messages: [
          {key_expr: 'demo/e2e/sent', id: 1, publishers: ['here'], subscribers: ['there'],
           protection: {profile: 'ev', values: {}}},
          {key_expr: 'demo/e2e/heard', id: 2, publishers: ['there'], subscribers: ['here'],
           period_ms: 1000, protection: {profile: 'ev', values: {}}, supervision: {factor: 3}},
        ],
    } } } }";
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_apply_document(
            z_config_loan_mut(cfg),
            document.as_ptr()
        ),
        Z_OK
    );
}

/// No build without the member asks it (`HostOpen::is_built`).
#[cfg(all(feature = "link-tcp", not(feature = "config-e2e")))]
unsafe fn state_protection(_cfg: &mut z_owned_config_t) {}

impl Call {
    const ALL: [Call; 6] = [
        Call::Open,
        Call::DeclareSubscriber,
        Call::DeclareQueryable,
        Call::DeclarePublisher,
        Call::Put,
        Call::Get,
    ];

    /// Whether the call runs on a session already open, so takes what the open reserved.
    fn after_open(self) -> bool {
        !matches!(self, Call::Open | Call::OpenHost(_))
    }

    /// Whether no failed allocation of the call may end the process, in a heap build too: the open
    /// of a node whose messages are protected, whose program is told that memory ran out.
    fn answers_every_refusal(self) -> bool {
        matches!(self, Call::OpenHost(open) if open.stated == Stated::Protection)
    }

    fn name(self) -> &'static str {
        match self {
            Call::Open => "z_open",
            Call::OpenHost(open) => open.name(),
            Call::DeclareSubscriber => "z_declare_subscriber",
            Call::DeclareQueryable => "z_declare_queryable",
            Call::DeclarePublisher => "z_declare_publisher",
            Call::Put => "z_put",
            Call::Get => "z_get",
        }
    }

    /// The test that sweeps this call, which each of its runs is started as.
    fn test_name(self) -> &'static str {
        match self {
            Call::Open => "z_open_meets_a_failed_allocation_at_every_point_of_its_call",
            Call::OpenHost(_) => {
                "z_open_over_the_hosts_sockets_meets_a_failed_allocation_at_every_point"
            }
            Call::DeclareSubscriber => {
                "z_declare_subscriber_meets_a_failed_allocation_at_every_point_of_its_call"
            }
            Call::DeclareQueryable => {
                "z_declare_queryable_meets_a_failed_allocation_at_every_point_of_its_call"
            }
            Call::DeclarePublisher => {
                "z_declare_publisher_meets_a_failed_allocation_at_every_point_of_its_call"
            }
            Call::Put => "z_put_meets_a_failed_allocation_at_every_point_of_its_call",
            Call::Get => "z_get_meets_a_failed_allocation_at_every_point_of_its_call",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain(HostOpen::ALL.map(Self::OpenHost))
            .find(|call| call.name() == name)
    }
}

/// The variable that starts a run: `<call>:<point>`, the point `<thread>.<nth>` of the allocation
/// that fails, the thread by its name (`pipe_pair::Point`), or 0 for the run with no failure.
const RUN_VARIABLE: &str = "WZ_ALLOC_FAULT_RUN";
/// Set beside `RUN_VARIABLE`, the run writes the stack of its failing allocation to stderr.
const SITE_VARIABLE: &str = "WZ_ALLOC_FAULT_SITE";
/// Set beside `RUN_VARIABLE`, the run prints which thread made each allocation of its call, and
/// its bytes, in the order counted (`TRACE_PREFIX`).
const TRACE_VARIABLE: &str = "WZ_ALLOC_FAULT_TRACE";
/// The line a traced run prints its call's allocations on, a word for each thread that made any:
/// `<name>:<bytes>/<bytes>/...`, its allocations in its own order, by the name it held
/// (`CALLING_THREAD` for the calling thread's).
const TRACE_PREFIX: &str = "allocation-fault-trace:";
/// Set beside `RUN_VARIABLE` for an open over the host's sockets: how many blocks the run with no
/// failure left live, which the process keeps for its life from its first open.
const KEPT_VARIABLE: &str = "WZ_ALLOC_FAULT_KEPT";
/// Set for the test of a call in place of its sweep: `<call>:<point>:<times>`, the run of
/// `point` made `times` times, each traced, and every run held to one verdict and to one
/// order of the allocations of the thread the point names, up to it (`repeat`).
const REPEAT_VARIABLE: &str = "WZ_ALLOC_FAULT_REPEAT";
/// The name a run gives the thread it calls the library on, apart from every name of a thread the
/// library starts.
const CALLING_THREAD: &str = "calling";
/// The line a run prints its verdict on.
const VERDICT_PREFIX: &str = "allocation-fault-run:";
/// The prefix of the line a run writes to stderr as it passes each part of its run, so a run that
/// does not end within `RUN_BOUND` says in the sweep's verdict which part it did not end.
const PART_PREFIX: &str = "allocation-fault-part:";

/// Write that the run passed `part`, outside every window.
fn passed(part: &str) {
    eprintln!("{PART_PREFIX} {part}");
}

/// What Rust's allocation-failure handler writes before it aborts the process.
fn ended_in_the_allocation_failure_handler(stderr: &str) -> bool {
    stderr
        .lines()
        .any(|line| line.contains("memory allocation of ") && line.contains(" bytes failed"))
}

/// The code a run that aborted exits with: what a shell gives an abort.
#[cfg(unix)]
const ABORT_EXIT: libc::c_int = 134;

/// End the process at once when it aborts, with `ABORT_EXIT`: the handler's abort would otherwise
/// leave a core dump for every one of a sweep's thousands of runs. The handler calls `_exit` and
/// nothing else, which is async-signal-safe.
#[cfg(unix)]
fn end_at_once_on_abort() {
    extern "C" fn on_abort(_signal: libc::c_int) {
        // SAFETY: `_exit` is async-signal-safe and ends the process without running anything.
        unsafe { libc::_exit(ABORT_EXIT) }
    }
    // The handler's address, through a function pointer: a function item is not cast to an
    // integer directly.
    let handler: extern "C" fn(libc::c_int) = on_abort;
    // SAFETY: the handler calls one async-signal-safe function.
    unsafe { libc::signal(libc::SIGABRT, handler as libc::sighandler_t) };
}

#[cfg(not(unix))]
fn end_at_once_on_abort() {}

/// One run of `call` whose allocation at `point` fails (none for `None`), in this process: the
/// sessions the call needs, the call in the window, what it made undone, everything closed, and
/// the verdict printed for the process that started this one.
#[cfg(feature = "link-tcp")]
fn run_once(call: Call, point: Option<Point>) {
    count_panics();
    end_at_once_on_abort();
    name_this_thread(CALLING_THREAD);
    pipe_pair::name_failed_allocation(std::env::var_os(SITE_VARIABLE).is_some());
    trace_window(std::env::var_os(TRACE_VARIABLE).is_some());
    if let Call::OpenHost(open) = call {
        run_host_open(open, point);
        return;
    }
    unsafe {
        // For z_open, a pair opened and closed first: what the process makes once for its life at
        // a session's first dial (the runtime's threads for it, a lock table grown to their
        // number) is then made outside the window, which follows the open's own blocks.
        if call == Call::Open {
            let (balanced, dropped) = Pair::open(true).close();
            assert!(balanced && dropped, "the pair opened first closes whole");
            passed("the pair opened first closed");
        }
        // What opening the sessions allocates, the reading that shows the counter sees the heap
        // where the call is held to no allocation.
        open_window(None);
        let mut pair = Pair::open(call != Call::Open);
        let opened = close_window().allocations;
        passed("the sessions opened");
        let counts = Arc::clone(&pair.counts);
        let mut answer = ListeningAnswer::default();
        let (rc, seen) = match call {
            Call::OpenHost(_) => unreachable!("`run_host_open` runs it"),
            Call::Open => {
                let mut cfg = config_over(Z_CONFIG_CONNECT_KEY, pair.dialling_transport);
                let mut session: z_owned_session_t = std::mem::zeroed();
                open_window(point.as_ref());
                let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
                let seen = close_window();
                // Read as the open returned: what the listening side did after it is no part of
                // the code the open answered.
                answer = pair.pipe.listening_answer();
                if rc == Z_OK {
                    pair.dialler = Some(session);
                }
                (rc, seen)
            }
            Call::DeclareSubscriber => {
                let mut closure = sample_closure(&counts);
                let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                open_window(point.as_ref());
                let rc =
                    declare_subscriber(pair.dialler(), DECLARED_KEY, &mut closure, &mut subscriber);
                let seen = close_window();
                if rc == Z_OK {
                    z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                }
                (rc, seen)
            }
            Call::DeclareQueryable => {
                let mut closure = query_closure(&counts);
                let mut queryable: z_owned_queryable_t = std::mem::zeroed();
                open_window(point.as_ref());
                let rc =
                    declare_queryable(pair.dialler(), DECLARED_KEY, &mut closure, &mut queryable);
                let seen = close_window();
                if rc == Z_OK {
                    z_undeclare_queryable(z_queryable_move(&mut queryable));
                }
                (rc, seen)
            }
            Call::DeclarePublisher => {
                let ke = view(DATA_KEY);
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                open_window(point.as_ref());
                let rc = z_declare_publisher(
                    z_session_loan(pair.dialler()),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                );
                let seen = close_window();
                if rc == Z_OK {
                    z_undeclare_publisher(z_publisher_move(&mut publisher));
                }
                (rc, seen)
            }
            Call::Put => {
                let mut bytes = payload();
                open_window(point.as_ref());
                let rc = put(pair.dialler(), &mut bytes);
                (rc, close_window())
            }
            Call::Get => {
                let over = counts.gets_over.load(Ordering::SeqCst);
                let mut closure = reply_closure(&counts);
                open_window(point.as_ref());
                let rc = get(pair.dialler(), &mut closure, GET_TIMEOUT_MS);
                let seen = close_window();
                // Taken or refused, the get ends: its closure's drop comes once either way.
                let _ = wait_for(WAIT_BOUND, || {
                    counts.gets_over.load(Ordering::SeqCst) > over
                });
                (rc, seen)
            }
        };
        if std::env::var_os(TRACE_VARIABLE).is_some() {
            let mut threads: Vec<(u32, Vec<String>)> = Vec::new();
            for allocation in window_trace() {
                let at = match threads
                    .iter()
                    .position(|(place, _)| *place == allocation.place)
                {
                    Some(at) => at,
                    None => {
                        threads.push((allocation.place, Vec::new()));
                        threads.len() - 1
                    }
                };
                threads[at].1.push(allocation.bytes.to_string());
            }
            let mut words: Vec<String> = threads
                .iter()
                .map(|(place, sizes)| {
                    format!("{}:{}", word_of(&place_name(*place)), sizes.join("/"))
                })
                .collect();
            words.sort();
            println!("{TRACE_PREFIX} {}", words.join(" "));
        }
        passed(&format!("the call returned {rc}"));
        let (balanced, dropped) = pair.close();
        passed("the sessions closed");
        let closed = (balanced, dropped);
        say_verdict(rc, point.as_ref(), &seen, opened, 0, closed, answer);
    }
}

/// The open of `open` whose allocation at `point` fails (none for `None`), the first of this
/// process: nothing the library makes once for the process is made before it. The open after it is
/// refused nothing and must open, so what a refused open left of the process's own is whole.
#[cfg(feature = "link-tcp")]
fn run_host_open(open: HostOpen, point: Option<Point>) {
    // A port kept of TCP is any process's to bind of UDP, and nothing here dials a datagram's: the
    // kernel picks that one as the open binds it.
    let kept_port = (open.way != HostWay::ListenUdp).then(KeptPort::take);
    let port = kept_port.as_ref().map_or(0, KeptPort::port);
    // What the run with no failure left: what the process keeps for its life from its first open.
    let kept = std::env::var(KEPT_VARIABLE).map_or(0, |kept| {
        kept.parse()
            .unwrap_or_else(|_| panic!("{KEPT_VARIABLE}={kept:?} is not a number"))
    });
    unsafe {
        let mut listener = (open.way == HostWay::DialTcp).then(|| {
            let listens = HostOpen {
                way: HostWay::ListenTcp,
                stated: Stated::Nothing,
            };
            let mut cfg = listens.config(port);
            let mut session: z_owned_session_t = std::mem::zeroed();
            let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
            assert_eq!(rc, Z_OK, "the session the dial reaches opens");
            session
        });
        let opens = |point: Option<Option<&Point>>| {
            let mut cfg = open.config(port);
            let mut session: z_owned_session_t = std::mem::zeroed();
            if let Some(point) = point {
                open_window(point);
            }
            let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
            let seen = point.map(|_| close_window());
            if rc == Z_OK {
                close_session(&mut session);
            }
            (rc, seen)
        };
        let (rc, seen) = opens(Some(point.as_ref()));
        let seen = seen.expect("the window was opened");
        passed(&format!("the call returned {rc}"));
        let (again, _) = opens(None);
        assert_eq!(again, Z_OK, "the open after one that answered {rc} opens");
        if let Some(listener) = &mut listener {
            close_session(listener);
        }
        passed("the sessions closed");
        let answer = ListeningAnswer::default();
        say_verdict(rc, point.as_ref(), &seen, 0, kept, (true, true), answer);
    }
}

/// Close `session` and drop it.
#[cfg(feature = "link-tcp")]
unsafe fn close_session(session: &mut z_owned_session_t) {
    assert_eq!(
        z_close(z_session_loan_mut(session), std::ptr::null()),
        Z_OK,
        "an open session closes"
    );
    z_session_drop(z_session_move(session));
}

/// Print the verdict of the run whose allocation at `point` failed, its sessions closed, for the
/// process that started it (`parse_verdict`): the call's code, what its window saw, what opening the
/// sessions before it allocated, what is left of it past the `kept` the process holds for its life,
/// whether every closure and every transport was let go, and the listening side's answer.
#[cfg(feature = "link-tcp")]
fn say_verdict(
    rc: ZResult,
    point: Option<&Point>,
    seen: &Seen,
    opened: u64,
    kept: u64,
    (balanced, dropped): (bool, bool),
    answer: ListeningAnswer,
) {
    // The blocks made in the call that are still live, read where they are judged: a run whose call
    // returned after its failure, and the run with no failure.
    let left = if seen.fired || point.is_none() {
        settled_window_blocks(SETTLE_BOUND, kept)
    } else {
        kept
    };
    let places: Vec<String> = seen
        .places
        .iter()
        .map(|(name, made)| format!("{}:{made}", word_of(name)))
        .collect();
    let shared: Vec<String> = seen.shared.iter().map(|name| word_of(name)).collect();
    let list = |words: &[String]| {
        if words.is_empty() {
            "none".to_owned()
        } else {
            words.join(",")
        }
    };
    println!(
        "{VERDICT_PREFIX} fired={} rc={rc} allocations={} places={} shared={} \
         opened={opened} left={left} unfollowed={} balanced={} dropped={} panics={} answer={}",
        u8::from(seen.fired),
        seen.allocations,
        list(&places),
        list(&shared),
        window_blocks_unfollowed(),
        u8::from(balanced),
        u8::from(dropped),
        PANICS.load(Ordering::SeqCst),
        answer_word(answer),
    );
}

/// What one run printed.
#[derive(Clone, Debug)]
struct Verdict {
    fired: bool,
    rc: ZResult,
    allocations: u64,
    /// The allocations of each thread that made any, by its name.
    places: Vec<(String, u64)>,
    /// The names more than one thread that allocated held.
    shared: Vec<String>,
    /// What opening the run's sessions allocated.
    opened: u64,
    /// The blocks made in the call still live once everything was closed and the process settled.
    left: u64,
    /// The blocks made in the call the allocator could not follow.
    unfollowed: u64,
    balanced: bool,
    dropped: bool,
    panics: usize,
    /// What the listening side did with the dial of a `z_open` run; nothing for another call.
    answer: ListeningAnswer,
}

/// `ListeningAnswer` as a run prints it: one digit for each fact, in the order of its fields.
fn answer_word(answer: ListeningAnswer) -> String {
    [answer.asked, answer.answered, answer.closed, answer.let_go]
        .iter()
        .map(|&fact| if fact { '1' } else { '0' })
        .collect()
}

fn parse_answer(word: &str) -> Option<ListeningAnswer> {
    let facts: Vec<bool> = word.chars().map(|c| c == '1').collect();
    match facts[..] {
        [asked, answered, closed, let_go] => Some(ListeningAnswer {
            asked,
            answered,
            closed,
            let_go,
        }),
        _ => None,
    }
}

/// A thread's name as a run's lines print it, one word: a blank, a comma, a colon or an equals
/// sign, which part the line, each written as `_`. A name with any of them is one no point
/// written from the line names, as no name of the library's has one.
fn word_of(name: &str) -> String {
    name.replace([' ', ',', ':', '='], "_")
}

/// `<name>:<allocations>` for each thread, by commas, or `none`.
fn parse_places(word: &str) -> Option<Vec<(String, u64)>> {
    if word == "none" {
        return Some(Vec::new());
    }
    word.split(',')
        .map(|pair| {
            let (name, made) = pair.rsplit_once(':')?;
            Some((name.to_owned(), made.parse().ok()?))
        })
        .collect()
}

/// Names by commas, or `none`.
fn parse_names(word: &str) -> Vec<String> {
    if word == "none" {
        return Vec::new();
    }
    word.split(',').map(str::to_owned).collect()
}

/// A point as `RUN_VARIABLE` and `REPEAT_VARIABLE` write it: `<thread>.<nth>`, or 0 for none.
#[cfg(feature = "link-tcp")]
fn parse_point(word: &str) -> Option<Option<Point>> {
    if word == "0" {
        return Some(None);
    }
    let (thread, nth) = word.rsplit_once('.')?;
    let point = Point {
        thread: thread.to_owned(),
        nth: nth.parse().ok()?,
    };
    (!point.thread.is_empty() && point.nth != 0).then_some(Some(point))
}

/// A point as `parse_point` reads it.
fn point_word(point: Option<&Point>) -> String {
    point.map_or_else(|| "0".to_owned(), Point::to_string)
}

fn parse_verdict(stdout: &str) -> Option<Verdict> {
    let line = verdict_line(stdout, VERDICT_PREFIX)?;
    Some(Verdict {
        fired: field(line, "fired")? == "1",
        rc: field(line, "rc")?.parse().ok()?,
        allocations: field(line, "allocations")?.parse().ok()?,
        places: parse_places(field(line, "places")?)?,
        shared: parse_names(field(line, "shared")?),
        opened: field(line, "opened")?.parse().ok()?,
        left: field(line, "left")?.parse().ok()?,
        unfollowed: field(line, "unfollowed")?.parse().ok()?,
        balanced: field(line, "balanced")? == "1",
        dropped: field(line, "dropped")? == "1",
        panics: field(line, "panics")?.parse().ok()?,
        answer: parse_answer(field(line, "answer")?)?,
    })
}

/// What follows `prefix` on the line of `stdout` that carries it. libtest may have written the
/// test's name on that line before it.
fn verdict_line<'a>(stdout: &'a str, prefix: &str) -> Option<&'a str> {
    stdout
        .lines()
        .find_map(|line| line.find(prefix).map(|at| &line[at + prefix.len()..]))
}

/// The value of `name=value` among the words of `line`.
fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split_whitespace()
        .find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
}

/// How a run ended.
#[derive(Debug)]
enum Outcome {
    /// The call returned, and the run printed what it saw.
    Returned(Verdict),
    /// The process ended in Rust's allocation-failure handler.
    EndedInTheHandler,
    /// Any other end: a signal, a failed assertion of the run's own, no verdict, no end in time.
    Broken(String),
}

/// How long one run may take: two sessions over memory, one call, everything closed.
const RUN_BOUND: Duration = Duration::from_secs(60);

fn drain(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

#[cfg(unix)]
fn signal_of(status: &ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(status)
}

#[cfg(not(unix))]
fn signal_of(_status: &ExitStatus) -> Option<i32> {
    None
}

/// The last lines of `text`, for a report, or the first lines of a sanitizer's report where `text`
/// holds one: what it found and the stack that reached it stand at its head, the shadow map at its
/// tail.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let shown = match lines.iter().position(|line| line.contains("==ERROR: ")) {
        Some(at) => &lines[at..lines.len().min(at + 40)],
        None => &lines[lines.len().saturating_sub(12)..],
    };
    shown.join("\n    ")
}

/// A report's text is the end of what a child said, and the head of a sanitizer's report where it
/// wrote one. Turned red by a report cut to its shadow map.
#[test]
fn a_childs_report_is_shown_from_where_it_says_what_it_found() {
    let said: Vec<String> = (0..30).map(|line| format!("line {line}")).collect();
    assert_eq!(
        tail(&said.join("\n")).lines().next(),
        Some("line 18"),
        "CONTROL: the last lines of any other text"
    );
    let shadow: String = (0..60).map(|row| format!("\n  shadow row {row}")).collect();
    let shown = tail(&format!(
        "running 1 test\n==7==ERROR: AddressSanitizer: heap-use-after-free\n    \
         #0 in the_function_that_read_it{shadow}"
    ));
    assert!(shown.starts_with("==7==ERROR: "), "{shown}");
    assert!(shown.contains("the_function_that_read_it"), "{shown}");
    assert!(!shown.contains("shadow row 59"), "{shown}");
}

/// How a process this test started ended, read from outside.
struct Ended {
    /// `None` when it did not end within `RUN_BOUND` and was killed.
    status: Option<ExitStatus>,
    stdout: String,
    stderr: String,
}

/// Start this executable again on the test `test_name` alone, with `request` in `RUN_VARIABLE`
/// and each of `more` in its environment, and wait for it to end.
///
/// The handler prints no backtrace, which would only slow thousands of runs.
fn run_child(test_name: &str, request: &str, more: &[(&str, &str)]) -> Ended {
    let exe = std::env::current_exe().expect("the test executable has a path");
    let mut child = Command::new(exe)
        .args([
            test_name,
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(RUN_VARIABLE, request)
        .envs(more.iter().copied())
        .env("RUST_BACKTRACE", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("a run starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + RUN_BOUND;
    let status = loop {
        match child.try_wait().expect("a run can be waited on") {
            Some(status) => break Some(status),
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    Ended {
        status,
        stdout: stdout.join().expect("the run's stdout is read"),
        stderr: stderr.join().expect("the run's stderr is read"),
    }
}

/// Whether `status` is the end of a process that aborted: the code its abort handler exits with,
/// or the signal itself.
#[cfg(unix)]
fn ended_by_abort(status: &ExitStatus) -> bool {
    status.code() == Some(ABORT_EXIT) || signal_of(status) == Some(libc::SIGABRT)
}

#[cfg(not(unix))]
fn ended_by_abort(status: &ExitStatus) -> bool {
    !status.success()
}

/// How a run of a sweep ended.
fn outcome(ended: Ended) -> Outcome {
    let Ended {
        status,
        stdout,
        stderr,
    } = ended;
    match status {
        None => Outcome::Broken(format!(
            "did not end within {RUN_BOUND:?}; stderr:\n    {}",
            tail(&stderr)
        )),
        Some(status) if status.success() => match parse_verdict(&stdout) {
            Some(verdict) => Outcome::Returned(verdict),
            None => Outcome::Broken(format!(
                "ended without its verdict; stdout:\n    {}",
                tail(&stdout)
            )),
        },
        Some(status)
            if ended_by_abort(&status) && ended_in_the_allocation_failure_handler(&stderr) =>
        {
            Outcome::EndedInTheHandler
        }
        Some(status) => Outcome::Broken(format!(
            "ended with {status} (signal {:?}); stderr:\n    {}",
            signal_of(&status),
            tail(&stderr)
        )),
    }
}

/// How many runs go at once: `WZ_ALLOC_FAULT_JOBS`, or the machine's parallelism.
fn jobs() -> usize {
    match std::env::var("WZ_ALLOC_FAULT_JOBS") {
        Ok(text) => text
            .trim()
            .parse::<usize>()
            .unwrap_or_else(|_| panic!("WZ_ALLOC_FAULT_JOBS={text:?} is not a number"))
            .clamp(1, 64),
        Err(_) => std::thread::available_parallelism().map_or(4, usize::from),
    }
}

/// What the runs of a sweep came to.
#[derive(Default)]
struct Tally {
    /// The blocks the run with no failure left, which the process keeps for its life.
    kept: u64,
    in_the_handler: usize,
    /// Where the allocations that ended a run in the handler were asked for (`ending_site`), and
    /// the points that ended there.
    ending_sites: std::collections::BTreeMap<String, Vec<String>>,
    /// Where the allocations a call was refused and returned `Z_OK` without were asked for.
    absorbed_sites: std::collections::BTreeMap<String, Vec<String>>,
    named_errors: usize,
    /// Runs whose open answered the code of the listening side's end of the handshake.
    the_listeners_end: usize,
    absorbed: usize,
    not_reached: usize,
    failures: Vec<String>,
}

impl Tally {
    /// Judge the run of `point`.
    fn judge(&mut self, call: Call, point: &Point, outcome: Outcome) {
        let mut broke = Vec::new();
        match outcome {
            Outcome::Broken(why) => broke.push(why),
            Outcome::EndedInTheHandler if MEMORY_TAKEN_AT_OPEN || call.answers_every_refusal() => {
                broke.push("the process ended in the allocation-failure handler".to_owned());
            }
            Outcome::EndedInTheHandler => {
                self.in_the_handler += 1;
                self.ending_sites
                    .entry(ending_site(call, point))
                    .or_default()
                    .push(point.to_string());
            }
            Outcome::Returned(verdict) => {
                if !verdict.shared.is_empty() {
                    broke.push(format!(
                        "threads of one name allocated in the call ({}): a point of that name \
                         is no one allocation",
                        verdict.shared.join(", ")
                    ));
                }
                if verdict.panics != 0 {
                    broke.push(format!("{} panic(s)", verdict.panics));
                }
                if !verdict.balanced {
                    broke.push("a closure the library was handed was not dropped".to_owned());
                }
                if !verdict.dropped {
                    broke.push("a transport was not let go".to_owned());
                }
                if verdict.unfollowed != 0 {
                    broke.push(format!(
                        "{} block(s) of the call were not followed",
                        verdict.unfollowed
                    ));
                }
                if !verdict.fired {
                    if verdict.rc != Z_OK {
                        broke.push(format!(
                            "with no allocation failed the call returned {}",
                            verdict.rc
                        ));
                    }
                    self.not_reached += 1;
                } else {
                    let listeners = listening_sides_code(verdict.answer);
                    let the_listeners = verdict.rc != Z_OK && Some(verdict.rc) == listeners;
                    if verdict.rc != Z_OK
                        && !NAMED_ALLOCATION_ERRORS.contains(&verdict.rc)
                        && !the_listeners
                    {
                        broke.push(format!(
                            "returned {}, not a named allocation error \
                             ({NAMED_ALLOCATION_ERRORS:?}) nor the code of what the listening \
                             side did ({listeners:?} for {:?})",
                            verdict.rc, verdict.answer
                        ));
                    }
                    if verdict.left > self.kept {
                        broke.push(format!(
                            "left {} block(s) made in the call live once closed, {} with no \
                             failure",
                            verdict.left, self.kept
                        ));
                    }
                    if verdict.rc == Z_OK {
                        self.absorbed_sites
                            .entry(ending_site(call, point))
                            .or_default()
                            .push(point.to_string());
                        self.absorbed += 1;
                    } else if the_listeners {
                        self.the_listeners_end += 1;
                    } else {
                        self.named_errors += 1;
                    }
                }
            }
        }
        for why in broke {
            self.failures
                .push(format!("{} at {point}: {why}", call.name()));
        }
    }
}

/// How many times more a run whose call left blocks live is run. A block a failure leaves is
/// left at every run of its point; a buffer a runtime thread keeps for its life and grows to a
/// new high (a worker's list of deferred wakes) is grown in one run and not in the next, and the
/// thread was made at the open, before the window.
const LEFT_RERUNS: usize = 2;

/// The run of `call` whose allocation at `point` fails, a process of its own with `variables`.
fn run_at(call: Call, point: Option<&Point>, variables: &[(&str, &str)]) -> Ended {
    let request = format!("{}:{}", call.name(), point_word(point));
    run_child(call.test_name(), &request, variables)
}

/// What the run of `call` at `point` came to, `kept` blocks its process's own.
fn run_point(call: Call, point: Option<&Point>, kept: u64) -> Outcome {
    outcome(run_at(call, point, &[(KEPT_VARIABLE, &kept.to_string())]))
}

/// The library's frames under the allocation of `call` at `point`, innermost first: what the run of the same point writes with `SITE_VARIABLE` set.
fn ending_site(call: Call, point: &Point) -> String {
    /// How many of the library's frames tell a site from the next that calls the same helper.
    const FRAMES: usize = 4;
    // No wait for what the call left: the run is read for its site alone.
    let unread = u64::MAX.to_string();
    let variables = [(SITE_VARIABLE, "1"), (KEPT_VARIABLE, unread.as_str())];
    let ended = run_at(call, Some(point), &variables);
    let frames: Vec<&str> = ended
        .stderr
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("at "))
        .filter_map(|at| at.find("crates/wz-").map(|from| &at[from..]))
        .filter(|at| !at.contains("/tests/"))
        .take(FRAMES)
        .collect();
    if frames.is_empty() {
        "no frame of the library's".to_owned()
    } else {
        frames.join(" < ")
    }
}

/// The run of `call` at `point`, held to the fewest blocks of its call it left: a run that returned
/// with more live than `kept` is run again, up to `LEFT_RERUNS` times, and a rerun that met
/// its failure as the first did gives its count when lower. Everything else of the first run
/// stands as it was.
fn fewest_left(call: Call, point: Option<&Point>, kept: u64) -> Outcome {
    let outcome = run_point(call, point, kept);
    let Outcome::Returned(mut verdict) = outcome else {
        return outcome;
    };
    for _ in 0..LEFT_RERUNS {
        if verdict.left <= kept {
            break;
        }
        if let Outcome::Returned(again) = run_point(call, point, kept) {
            if again.fired == verdict.fired {
                verdict.left = verdict.left.min(again.left);
            }
        }
    }
    Outcome::Returned(verdict)
}

/// The run of one point of `call`, `<call>:<point>:<times>` as `REPEAT_VARIABLE` states it,
/// made `times` times, each traced: every run is held to one verdict, read as the sweep judges it
/// (the call's code, and the code the listening side's end calls for), and to one order of the
/// allocations of the thread the point names, up to the point: the same allocation failed in
/// each. What else the runs saw is printed before they are judged.
#[cfg(feature = "link-tcp")]
fn repeat(call: Call, request: &str) {
    let mut parts = request.split(':');
    let (Some(name), Some(point), Some(times), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        panic!("{REPEAT_VARIABLE}={request:?} is not <call>:<point>:<times>");
    };
    assert_eq!(
        Call::from_name(name),
        Some(call),
        "{REPEAT_VARIABLE}={request:?} names another call than {}",
        call.name()
    );
    let point = parse_point(point).unwrap_or_else(|| {
        panic!("{REPEAT_VARIABLE}={request:?}: the point is not <thread>.<nth> nor 0")
    });
    let times: usize = times
        .parse()
        .unwrap_or_else(|_| panic!("{REPEAT_VARIABLE}={request:?}: the times are not a number"));
    let request = format!("{}:{}", call.name(), point_word(point.as_ref()));
    let mut verdicts = std::collections::BTreeMap::<String, usize>::new();
    let mut orders = std::collections::BTreeMap::<String, usize>::new();
    let mut answers = std::collections::BTreeMap::<String, usize>::new();
    // A whole trace of the first run of each order, to read what moved where it differs.
    let mut samples = std::collections::BTreeMap::<String, String>::new();
    let mut left = times;
    while left > 0 {
        let batch = left.min(jobs());
        left -= batch;
        let runs: Vec<JoinHandle<Ended>> = (0..batch)
            .map(|_| {
                let request = request.clone();
                std::thread::spawn(move || {
                    run_child(call.test_name(), &request, &[(TRACE_VARIABLE, "1")])
                })
            })
            .collect();
        for run in runs {
            let ended = run.join().expect("a run's reader ends");
            let trace = verdict_line(&ended.stdout, TRACE_PREFIX)
                .unwrap_or_default()
                .to_owned();
            let order = match &point {
                Some(point) => thread_order(&trace, point),
                None => "none failed".to_owned(),
            };
            let verdict = match outcome(ended) {
                Outcome::Returned(verdict) => {
                    *answers.entry(answer_word(verdict.answer)).or_default() += 1;
                    format!(
                        "fired={} rc={} the listening side's code={:?}",
                        u8::from(verdict.fired),
                        verdict.rc,
                        listening_sides_code(verdict.answer)
                    )
                }
                Outcome::EndedInTheHandler => "the allocation-failure handler".to_owned(),
                Outcome::Broken(why) => {
                    format!("broken: {}", why.lines().next().unwrap_or_default())
                }
            };
            *verdicts.entry(verdict).or_default() += 1;
            *orders.entry(order.clone()).or_default() += 1;
            samples.entry(order).or_insert(trace);
        }
    }
    eprintln!("{request} made {times} times:");
    for (verdict, count) in &verdicts {
        eprintln!("  {count} run(s): {verdict}");
    }
    for (answer, count) in &answers {
        eprintln!("  {count} run(s) read the listening side's answer {answer}");
    }
    for (order, count) in &orders {
        eprintln!("  {count} run(s) failed, in their thread's order: {order}");
        if orders.len() > 1 {
            eprintln!("    one run's whole trace: {}", samples[order]);
        }
    }
    assert_eq!(
        verdicts.len(),
        1,
        "{request}: the runs came to more than one verdict"
    );
    assert_eq!(
        orders.len(),
        1,
        "{request}: the runs failed different allocations"
    );
}

/// The allocations of the thread `point.thread` in `trace` (`TRACE_PREFIX`), up to `point.nth`:
/// its name and the bytes of each, the last the one that failed.
#[cfg(feature = "link-tcp")]
fn thread_order(trace: &str, point: &Point) -> String {
    let prefix = format!("{}:", word_of(&point.thread));
    trace
        .split_whitespace()
        .find_map(|word| word.strip_prefix(&prefix))
        .map_or_else(
            || "no allocation of that thread".to_owned(),
            |sizes| {
                let sizes: Vec<&str> = sizes
                    .split('/')
                    .take(usize::try_from(point.nth).unwrap_or(usize::MAX))
                    .collect();
                format!("{}: {}", point.thread, sizes.join("/"))
            },
        )
}

/// The test of `call`: a run of this process started by the sweep, or the sweep.
#[cfg(feature = "link-tcp")]
fn sweep(call: Call) {
    if let Ok(request) = std::env::var(RUN_VARIABLE) {
        let (name, point) = request
            .split_once(':')
            .unwrap_or_else(|| panic!("{RUN_VARIABLE}={request:?} is not <call>:<point>"));
        let started_as = Call::from_name(name)
            .unwrap_or_else(|| panic!("{RUN_VARIABLE}={request:?} names no call"));
        assert_eq!(
            started_as.test_name(),
            call.test_name(),
            "a run of {name} was started as the test of {call:?}"
        );
        let call = started_as;
        let point = parse_point(point).unwrap_or_else(|| {
            panic!("{RUN_VARIABLE}={request:?}: the point is not <thread>.<nth> nor 0")
        });
        run_once(call, point);
        return;
    }
    if let Ok(request) = std::env::var(REPEAT_VARIABLE) {
        repeat(call, &request);
        return;
    }

    let host = matches!(call, Call::OpenHost(_));
    // What the first open of a process leaves is what the process keeps, so no rerun is asked for
    // a lower count.
    let first = if host {
        run_point(call, None, 0)
    } else {
        fewest_left(call, None, 0)
    };
    let reference = match first {
        Outcome::Returned(verdict) => verdict,
        other => panic!(
            "{}: the run with no failure did not return: {other:?}",
            call.name()
        ),
    };
    assert!(
        !reference.fired && reference.rc == Z_OK,
        "{}: with no failure the call returns Z_OK: {reference:?}",
        call.name()
    );
    assert!(
        reference.balanced && reference.dropped && reference.panics == 0,
        "{}: the run with no failure leaves every closure and transport dropped and no panic: \
         {reference:?}",
        call.name()
    );
    assert!(
        reference.shared.is_empty(),
        "{}: in the run with no failure no two threads that allocated hold one name, so a point \
         names one allocation: {reference:?}",
        call.name()
    );
    assert!(
        (host || reference.left == 0) && reference.unfollowed == 0,
        "{}: the run with no failure leaves no block made in the call live once closed: \
         {reference:?}",
        call.name()
    );
    if call.after_open() {
        assert!(
            reference.opened > 0,
            "{}: opening the sessions allocated nothing, so the counter sees nothing and the \
             call's count is no reading",
            call.name()
        );
        assert_eq!(
            reference.allocations,
            0,
            "{}: the session took the call's memory at the open, and the call allocates none",
            call.name()
        );
        eprintln!(
            "{}: no allocation in the call ({} in opening its sessions), so no point \
             of it to fail",
            call.name(),
            reference.opened
        );
        return;
    }
    if !MEMORY_TAKEN_AT_OPEN {
        assert!(
            reference.allocations > 0,
            "{}: a heap build allocates in the call, and a count of 0 means the counter sees \
             nothing",
            call.name()
        );
    }

    // Each thread's points apart, by its name, every one the run with no failure reached and on
    // past it until a run's thread makes fewer allocations than its point: a failure earlier in a
    // thread may end it sooner, or move it to a path that allocates more.
    let jobs = jobs();
    let kept = reference.left;
    let mut tally = Tally {
        kept,
        ..Tally::default()
    };
    let mut swept = Vec::new();
    for (thread, reach) in &reference.places {
        let reach = *reach;
        let last = reach + reach.max(256);
        let mut next = 1u64;
        let mut end = None;
        while end.is_none() {
            assert!(
                next <= last,
                "{}: a run still met its failing allocation at {thread}.{last}, past the {reach} \
                 the thread made in the run with no failure",
                call.name()
            );
            let points: Vec<Point> = (next..=last)
                .take(jobs)
                .map(|nth| Point {
                    thread: thread.clone(),
                    nth,
                })
                .collect();
            next += points.len() as u64;
            let runs: Vec<(Point, JoinHandle<Outcome>)> = points
                .into_iter()
                .map(|point| {
                    let ran = point.clone();
                    let run = std::thread::spawn(move || fewest_left(call, Some(&ran), kept));
                    (point, run)
                })
                .collect();
            for (point, run) in runs {
                let outcome = run.join().expect("a run's reader ends");
                let ended_here = matches!(&outcome, Outcome::Returned(verdict) if !verdict.fired);
                tally.judge(call, &point, outcome);
                // The points of a batch come in order, so the first that ends is the least.
                if ended_here && point.nth > reach && end.is_none() {
                    end = Some(point.nth);
                }
            }
        }
        let end = end.expect("the loop ends on an end");
        let whose = if thread == CALLING_THREAD {
            " (the calling thread)"
        } else {
            ""
        };
        swept.push(format!(
            "thread {thread}{whose}: {reach} allocation(s), points 1 to {}, the first no run \
             reached {end}",
            next - 1
        ));
    }

    let mut report = String::new();
    let _ = write!(
        report,
        "{}: {} allocation(s) in the call with none failed, {} left once closed; {}; runs: \
         ended in the allocation-failure handler {}, returned a named error {}, returned the \
         code of the listening side's end {}, returned Z_OK {}, not reached {}",
        call.name(),
        reference.allocations,
        reference.left,
        swept.join("; "),
        tally.in_the_handler,
        tally.named_errors,
        tally.the_listeners_end,
        tally.absorbed,
        tally.not_reached,
    );
    eprintln!("{report}");
    for (site, points) in &tally.ending_sites {
        eprintln!("  ended by {} point(s) at {site}", points.len());
    }
    for (site, points) in &tally.absorbed_sites {
        eprintln!("  opened without {} at {site}", points.join(", "));
    }
    assert!(
        tally.failures.is_empty(),
        "{} run(s) of {} broke the contract:\n  {}",
        tally.failures.len(),
        call.name(),
        tally.failures.join("\n  ")
    );
}

// ---------------------------------------------------------------------------------------------
// The left-behind reading.

/// A point is a thread's name and its own count: the second allocation of the thread named
/// `first` fails though another thread's three come between its first and its second, and each
/// thread's allocations are counted under its own name. Turned red by a point read on the
/// window's count, or a count kept for the window and not for each thread.
#[test]
#[ignore = "the reading the sweeps judge by; Layer S runs via --ignored"]
fn a_point_fails_its_threads_own_allocation_whatever_another_thread_allocates_first() {
    let layout = std::alloc::Layout::from_size_align(48, 8).expect("a layout");
    let start = Arc::new(std::sync::Barrier::new(2));
    let done = Arc::new(std::sync::Barrier::new(2));
    let (beside_start, beside_done) = (Arc::clone(&start), Arc::clone(&done));
    let beside = std::thread::Builder::new()
        .name("beside".to_owned())
        .spawn(move || {
            beside_start.wait();
            // An array, so nothing but the three is allocated.
            let blocks: [*mut u8; 3] =
                std::array::from_fn(|_| unsafe { std::alloc::alloc(layout) });
            beside_done.wait();
            let made = blocks.iter().filter(|block| !block.is_null()).count();
            for block in blocks.into_iter().filter(|block| !block.is_null()) {
                unsafe { std::alloc::dealloc(block, layout) };
            }
            made
        })
        .expect("the other thread starts");
    name_this_thread("first");

    open_window(Some(&Point {
        thread: "first".to_owned(),
        nth: 2,
    }));
    let first = unsafe { std::alloc::alloc(layout) };
    // The other thread's three come between this thread's first and second, and move no point of
    // this thread's.
    start.wait();
    done.wait();
    let second = unsafe { std::alloc::alloc(layout) };
    let third = unsafe { std::alloc::alloc(layout) };
    let seen = close_window();
    let beside_made = beside.join().expect("the other thread ends");
    for block in [first, third].into_iter().filter(|block| !block.is_null()) {
        unsafe { std::alloc::dealloc(block, layout) };
    }

    assert!(
        !first.is_null(),
        "this thread's first allocation is not the point"
    );
    assert!(
        second.is_null(),
        "this thread's second allocation is the point and fails"
    );
    assert!(
        !third.is_null(),
        "one allocation fails, not every one after it"
    );
    assert!(seen.fired, "the window reached its point");
    assert_eq!(beside_made, 3, "no allocation of the other thread fails");
    assert_eq!(
        seen.places,
        [("beside".to_owned(), 3), ("first".to_owned(), 3)],
        "each thread's allocations are counted under its own name"
    );
    assert!(seen.shared.is_empty(), "two names, none shared");
}

/// Two threads that hold one name and allocate in one window are named shared, whichever takes
/// its place first, and a point of that name is then no one allocation; the CONTROL is a thread
/// of another name, which is not. Turned red by a window that reads no name, or one that reads
/// the name of the first thread to take a place and not the second's.
#[test]
#[ignore = "the reading the sweeps judge by; Layer S runs via --ignored"]
fn threads_of_one_name_that_allocate_in_one_window_are_named_shared() {
    let layout = std::alloc::Layout::from_size_align(48, 8).expect("a layout");
    // Every thread past its start before the window opens, so each allocates its one block alone.
    let ready = Arc::new(std::sync::Barrier::new(4));
    let go = Arc::new(std::sync::Barrier::new(4));
    let named = |name: &str| {
        let (ready, go) = (Arc::clone(&ready), Arc::clone(&go));
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                ready.wait();
                go.wait();
                unsafe { std::alloc::alloc(layout) as usize }
            })
            .expect("a thread starts")
    };
    let threads = [named("twin"), named("twin"), named("other")];
    ready.wait();
    open_window(None);
    go.wait();
    let blocks = threads.map(|thread| thread.join().expect("a thread ends"));
    let seen = close_window();
    for block in blocks.into_iter().filter(|&block| block != 0) {
        unsafe { std::alloc::dealloc(block as *mut u8, layout) };
    }

    assert_eq!(seen.shared, ["twin"], "the name two threads held");
    assert!(
        seen.places.contains(&("other".to_owned(), 1)),
        "CONTROL: the thread of its own name is counted under it: {:?}",
        seen.places
    );
}

#[test]
#[ignore = "the reading the sweeps judge by; Layer S runs via --ignored"]
fn the_left_behind_reading_counts_the_blocks_a_window_made_and_kept() {
    let before = std::hint::black_box(Box::new([0u8; 48]));
    open_window(None);
    let kept = std::hint::black_box(Box::new([1u8; 48]));
    drop(std::hint::black_box(Box::new([2u8; 48])));
    drop(before);
    let mut grown: Vec<u8> = std::hint::black_box(Vec::with_capacity(8));
    let seen = close_window();
    // Moved by a reallocation after the window closed, the block is still the window's.
    grown.reserve(4096);
    assert!(
        seen.allocations >= 3,
        "the window counted its three blocks: {}",
        seen.allocations
    );
    assert_eq!(
        window_blocks_live(),
        2,
        "the kept block and the grown one are live, the one let go of and the one made before \
         the window are not"
    );
    drop(grown);
    assert_eq!(
        window_blocks_live(),
        1,
        "the grown block was let go of where it moved"
    );
    drop(kept);
    assert_eq!(
        window_blocks_live(),
        0,
        "every block of the window was let go of"
    );
    assert_eq!(
        window_blocks_unfollowed(),
        0,
        "the table followed every block"
    );
}

// ---------------------------------------------------------------------------------------------
// Traffic between open sessions.

/// How many messages are exchanged before the count, so that what the library makes on the first
/// exchanges (a route, a buffer grown to its size) is made, and how many are counted.
const WARM_UP: usize = 20;
const COUNTED: usize = 200;

#[derive(Clone, Copy, Debug)]
enum Traffic {
    Puts,
    Gets,
}

/// One message of `traffic` from the dialler, waited for to its end.
unsafe fn exchange(pair: &Pair, traffic: Traffic) {
    match traffic {
        Traffic::Puts => {
            let heard = pair.counts.heard.load(Ordering::SeqCst);
            let mut bytes = payload();
            assert_eq!(put(pair.dialler(), &mut bytes), Z_OK, "a put is taken");
            assert!(
                wait_for(WAIT_BOUND, || pair.counts.heard.load(Ordering::SeqCst)
                    > heard),
                "a put did not cross within {WAIT_BOUND:?}"
            );
        }
        Traffic::Gets => {
            let replies = pair.counts.replies.load(Ordering::SeqCst);
            let over = pair.counts.gets_over.load(Ordering::SeqCst);
            let mut closure = reply_closure(&pair.counts);
            assert_eq!(
                get(pair.dialler(), &mut closure, ANSWERED_GET_TIMEOUT_MS),
                Z_OK,
                "a get is taken"
            );
            assert!(
                wait_for(WAIT_BOUND, || pair.counts.gets_over.load(Ordering::SeqCst)
                    > over),
                "a get did not end within {WAIT_BOUND:?}"
            );
            assert!(
                pair.counts.replies.load(Ordering::SeqCst) > replies,
                "a get between open sessions is answered"
            );
        }
    }
}

/// The line a traffic run prints its count on.
const TRAFFIC_PREFIX: &str = "traffic-count:";

impl Traffic {
    fn name(self) -> &'static str {
        match self {
            Traffic::Puts => "puts",
            Traffic::Gets => "gets",
        }
    }

    /// The test that counts this traffic, which its run is started as.
    fn test_name(self) -> &'static str {
        match self {
            Traffic::Puts => "puts_between_open_sessions_are_counted_for_their_allocations",
            Traffic::Gets => "gets_between_open_sessions_are_counted_for_their_allocations",
        }
    }
}

/// The run of `traffic`, in a process of its own as every run of this file is (`run_child`):
/// the pair opened, the warm-up, the counted messages, everything closed, the count printed.
fn measure_traffic(traffic: Traffic) {
    count_panics();
    let seen = unsafe {
        let pair = Pair::open(true);
        for _ in 0..WARM_UP {
            exchange(&pair, traffic);
        }
        std::thread::sleep(Duration::from_millis(200));
        open_window(None);
        for _ in 0..COUNTED {
            exchange(&pair, traffic);
        }
        let seen = close_window();
        let (balanced, dropped) = pair.close();
        assert!(balanced, "every closure the library was handed is dropped");
        assert!(dropped, "both transports are let go");
        seen
    };
    assert_eq!(PANICS.load(Ordering::SeqCst), 0, "a thread panicked");
    println!(
        "{TRAFFIC_PREFIX} allocations={} bytes={}",
        seen.allocations, seen.bytes
    );
}

/// The test of `traffic`: its run, started by the test, or the test.
fn count_traffic(traffic: Traffic) {
    if let Ok(request) = std::env::var(RUN_VARIABLE) {
        assert_eq!(
            request,
            traffic.name(),
            "a run of {request} was started as the test of {traffic:?}"
        );
        measure_traffic(traffic);
        return;
    }

    let ended = run_child(traffic.test_name(), traffic.name(), &[]);
    let counted = match ended.status {
        Some(status) if status.success() => verdict_line(&ended.stdout, TRAFFIC_PREFIX),
        _ => None,
    };
    let Some(line) = counted else {
        panic!(
            "the {traffic:?} run did not end with its count ({:?}); stdout:\n    {}\nstderr:\n    {}",
            ended.status,
            tail(&ended.stdout),
            tail(&ended.stderr)
        );
    };
    let number = |name: &str| -> u64 {
        field(line, name)
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("the {traffic:?} count has no {name}: {line:?}"))
    };
    let allocations = number("allocations");
    let bytes = number("bytes");
    eprintln!(
        "{traffic:?} between open sessions: {allocations} allocation(s) of {bytes} \
         bytes for {COUNTED} messages, {:.1} a message",
        allocations as f64 / COUNTED as f64,
    );
    assert_eq!(
        allocations, 0,
        "{traffic:?} between open sessions allocate nothing once the open took the memory"
    );
}

// ---------------------------------------------------------------------------------------------
// The tests.

#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_open_meets_a_failed_allocation_at_every_point_of_its_call() {
    sweep(Call::Open);
}

/// Every open the host's sockets are made in: a stream and a datagram listener, a dial, a group,
/// each plain and with all a config states of its links, and a listener and a dial of a node whose
/// messages are protected end to end. Each refused open answers a named error or ends in the
/// handler the sweep reports, leaves nothing past what a first open keeps, and the open after it
/// opens.
#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_open_over_the_hosts_sockets_meets_a_failed_allocation_at_every_point() {
    if std::env::var_os(RUN_VARIABLE).is_some() {
        sweep(Call::OpenHost(HostOpen::ALL[0]));
        return;
    }
    // Every open is swept before any is judged, so one run says what each does.
    let broke: Vec<&str> = HostOpen::ALL
        .into_iter()
        .filter(|open| open.is_built())
        .filter(|&open| std::panic::catch_unwind(|| sweep(Call::OpenHost(open))).is_err())
        .map(HostOpen::name)
        .collect();
    assert!(broke.is_empty(), "the contract is broken by {broke:?}");
}

#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_declare_subscriber_meets_a_failed_allocation_at_every_point_of_its_call() {
    sweep(Call::DeclareSubscriber);
}

#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_declare_queryable_meets_a_failed_allocation_at_every_point_of_its_call() {
    sweep(Call::DeclareQueryable);
}

#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_declare_publisher_meets_a_failed_allocation_at_every_point_of_its_call() {
    sweep(Call::DeclarePublisher);
}

#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_put_meets_a_failed_allocation_at_every_point_of_its_call() {
    sweep(Call::Put);
}

#[test]
#[ignore = "a run of a process per failing allocation; Layer S runs via --ignored"]
#[cfg(feature = "link-tcp")]
fn z_get_meets_a_failed_allocation_at_every_point_of_its_call() {
    sweep(Call::Get);
}

#[test]
#[ignore = "counts the allocations of traffic between open sessions; Layer S runs via --ignored"]
fn puts_between_open_sessions_are_counted_for_their_allocations() {
    count_traffic(Traffic::Puts);
}

#[test]
#[ignore = "counts the allocations of traffic between open sessions; Layer S runs via --ignored"]
fn gets_between_open_sessions_are_counted_for_their_allocations() {
    count_traffic(Traffic::Gets);
}
