// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Three peers that each listen and each dial the other two, opened at one moment, declare a key
//! expression and put on it. Every dial a node makes to another passes a relay of its own, which
//! counts the connections it carries and the bytes each carried, so the dials are read where they
//! cross the network and not where the session says it made them.
//!
//! A peer dials each endpoint its config states until a dial of it is answered, and again only
//! once the link that dial made is lost: zenoh's peer connector dials a configured endpoint until
//! a transport opens over it (`zenoh/src/net/runtime/orchestrator.rs` @
//! `async fn peers_connector_retry(`), a link to a node it already holds joining that transport
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`), and
//! zenoh-pico's peer marks a connect locator done once it was added
//! (`vendor/zenoh-pico/src/transport/manager.c` @ `peer->_state = _Z_PENDING_PEER_STATE_DONE;`).
//! So each node makes one connection to each other node, however the dials cross.

use std::ffi::{CStr, CString};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_config_default, z_config_loan_mut,
    z_config_move, z_open, z_owned_config_t, z_owned_session_t, z_put, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_SESSION_ZID_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The nodes' zids, in the order of their ports.
const ZIDS: [&str; 3] = [
    "11000000-0000-0000-0000-000000000000",
    "55000000-0000-0000-0000-000000000000",
    "99000000-0000-0000-0000-000000000000",
];

/// How long the nodes run once open: past several of the second a session waits before it dials
/// a lost endpoint again.
const RUN: Duration = Duration::from_millis(4_000);

/// The bytes one connection a relay carried took each way: from the dialler, and back to it.
type Carried = (usize, usize);

/// A relay of one node's dials to another node's port: every connection it takes is joined to a
/// connection of its own to the port, and what each carried is recorded once both ends are done.
struct Relay {
    port: u16,
    carried: Arc<Mutex<Vec<Arc<Mutex<Carried>>>>>,
    stop: Arc<AtomicBool>,
    accepting: Option<JoinHandle<Vec<JoinHandle<()>>>>,
}

impl Relay {
    /// A relay to `127.0.0.1:{to}`, which may not listen yet: a connection taken before it does
    /// is joined to it once it listens, as a connect that is answered late.
    fn to(to: u16) -> Self {
        Self::on(0, to, Upstream::Waits)
    }

    /// [`Self::to`], taking connections on `127.0.0.1:{port}`, any free port where `port` is 0,
    /// joining each to the node as `upstream` says.
    fn on(port: u16, to: u16, upstream: Upstream) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("the relay's port");
        let port = listener.local_addr().expect("its address").port();
        listener
            .set_nonblocking(true)
            .expect("a port that waits for nothing");
        let carried: Arc<Mutex<Vec<Arc<Mutex<Carried>>>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let accepting = {
            let (carried, stop) = (carried.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut pumps = Vec::new();
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((dialler, _)) => {
                            let count = Arc::new(Mutex::new((0, 0)));
                            carried.lock().unwrap().push(count.clone());
                            pumps.extend(join(dialler, to, upstream.clone(), count));
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(e) => panic!("the relay's port: {e}"),
                    }
                }
                pumps
            })
        };
        Self {
            port,
            carried,
            stop,
            accepting: Some(accepting),
        }
    }

    /// What each connection carried, in the order the relay took them, once it stopped.
    fn stop(mut self) -> Vec<Carried> {
        self.stop.store(true, Ordering::Release);
        let pumps = self
            .accepting
            .take()
            .expect("stopped once")
            .join()
            .expect("the relay's thread");
        for pump in pumps {
            pump.join().expect("a pump");
        }
        let carried = self.carried.lock().unwrap();
        carried.iter().map(|count| *count.lock().unwrap()).collect()
    }
}

/// How a relay joins a connection it took to the node's port.
#[derive(Clone)]
enum Upstream {
    /// Dial the port until it listens, for a while: the dialler's connect is answered late.
    Waits,
    /// Dial the port once, and let the dialler go with nothing sent where it refuses: the dialler
    /// reads its connect made and the stream ended at once, as through a recording relay in front
    /// of a node that does not listen yet. Until `listens` is set the node is taken not to.
    Once { listens: Arc<AtomicBool> },
    /// Dial the port until it listens, carry the dialler's bytes to the node and the node's first
    /// answer back after `hold`, then end both streams with nothing more carried: the dialler reads
    /// its `InitAck` and then the stream ended, as from a node that answers a dial of a node it
    /// holds already and closes it before its `OpenSyn`.
    AnswerThenCut { hold: Duration },
}

/// Join `dialler` to a connection to `127.0.0.1:{to}`, made as `upstream` says, and pump each way
/// until either end is done, counting into `count`. A port that refuses the relay's dial refuses
/// the dialler, which is let go of.
fn join(
    dialler: TcpStream,
    to: u16,
    upstream: Upstream,
    count: Arc<Mutex<Carried>>,
) -> Vec<JoinHandle<()>> {
    dialler.set_nonblocking(false).expect("a blocking stream");
    let cut_after = match upstream {
        Upstream::AnswerThenCut { hold } => Some(hold),
        _ => None,
    };
    let wait = match upstream {
        Upstream::Waits | Upstream::AnswerThenCut { .. } => Duration::from_secs(5),
        Upstream::Once { listens } if listens.load(Ordering::Acquire) => Duration::ZERO,
        Upstream::Once { .. } => return Vec::new(),
    };
    let until = Instant::now() + wait;
    let node = loop {
        match TcpStream::connect(("127.0.0.1", to)) {
            Ok(node) => break node,
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => return Vec::new(),
        }
    };
    let pump = |mut from: TcpStream, mut into: TcpStream, out: bool, count: Arc<Mutex<Carried>>| {
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match from.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        {
                            let mut count = count.lock().unwrap();
                            if out {
                                count.0 += n;
                            } else {
                                count.1 += n;
                            }
                        }
                        if into.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = into.shutdown(Shutdown::Both);
            let _ = from.shutdown(Shutdown::Both);
        })
    };
    let out = pump(
        dialler.try_clone().expect("the dialler's end"),
        node.try_clone().expect("the node's end"),
        true,
        count.clone(),
    );
    let Some(hold) = cut_after else {
        return vec![out, pump(node, dialler, false, count)];
    };
    let back = std::thread::spawn(move || {
        let (mut node, mut dialler) = (node, dialler);
        let mut buf = [0u8; 4096];
        if let Ok(n @ 1..) = node.read(&mut buf) {
            std::thread::sleep(hold);
            if dialler.write_all(&buf[..n]).is_ok() {
                count.lock().unwrap().1 += n;
            }
        }
        let _ = dialler.shutdown(Shutdown::Both);
        let _ = node.shutdown(Shutdown::Both);
    });
    vec![out, back]
}

/// A session that listens on `listen`, dials each of `connect` and opens on `zid`, dialling
/// an endpoint that refuses again for `retry_ms` where one is named.
unsafe fn open(
    listen: u16,
    connect: &[u16],
    zid: &str,
    retry_ms: Option<&CStr>,
) -> z_owned_session_t {
    open_under(listen, connect, zid, retry_ms, &[])
}

/// [`open`], the session's config stating each of `policies` at its value.
unsafe fn open_under(
    listen: u16,
    connect: &[u16],
    zid: &str,
    retry_ms: Option<&CStr>,
    policies: &[(&CStr, &CStr)],
) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    #[cfg(feature = "config-policy")]
    for (policy, value) in policies {
        assert_eq!(
            crate::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut cfg),
                policy.as_ptr(),
                value.as_ptr()
            ),
            Z_OK,
            "the build's domain of {policy:?} holds {value:?}"
        );
    }
    #[cfg(not(feature = "config-policy"))]
    assert!(policies.is_empty(), "a build that states no policy");
    if let Some(retry_ms) = retry_ms {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_TIMEOUT_KEY,
                retry_ms.as_ptr()
            ),
            Z_OK
        );
    }
    let zid = CString::new(zid).unwrap();
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_SESSION_ZID_KEY,
            zid.as_ptr()
        ),
        Z_OK
    );
    let listen = CString::new(format!("tcp/127.0.0.1:{listen}")).unwrap();
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            listen.as_ptr()
        ),
        Z_OK
    );
    for port in connect {
        let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_KEY,
                endpoint.as_ptr()
            ),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    assert_eq!(rc, Z_OK, "the peer opens");
    session
}

/// A put on `demo/three` of `session`.
unsafe fn put(session: &z_owned_session_t) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_view_keyexpr_from_str(&mut ke, c"demo/three".as_ptr()),
        Z_OK
    );
    let mut buf = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut buf, c"payload".as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut buf),
            std::ptr::null(),
        ),
        Z_OK
    );
}

/// The three nodes opened at one moment, run for [`RUN`] putting each 100 ms, and closed: what
/// each connection from node `i` to node `j` carried, at `[i][j]` (none on the diagonal). The
/// relays take no connection once the run is over, so a node that dials one closed before it is
/// not counted.
fn three_peers() -> Vec<Vec<Vec<Carried>>> {
    let ports: Vec<u16> = (0..3).map(|_| free_port()).collect();
    let relays: Vec<Vec<Option<Relay>>> = (0..3)
        .map(|from| {
            (0..3)
                .map(|to| (from != to).then(|| Relay::to(ports[to])))
                .collect()
        })
        .collect();
    let start = Arc::new(Barrier::new(3));
    let (ran, close) = (Arc::new(Barrier::new(4)), Arc::new(Barrier::new(4)));
    let nodes: Vec<JoinHandle<()>> = (0..3)
        .map(|at| {
            let listen = ports[at];
            let connect: Vec<u16> = relays[at]
                .iter()
                .flatten()
                .map(|relay| relay.port)
                .collect();
            let (start, ran, close) = (start.clone(), ran.clone(), close.clone());
            std::thread::spawn(move || unsafe {
                start.wait();
                let mut session = open(listen, &connect, ZIDS[at], None);
                let until = Instant::now() + RUN;
                while Instant::now() < until {
                    put(&session);
                    std::thread::sleep(Duration::from_millis(100));
                }
                ran.wait();
                close.wait();
                z_close(z_session_loan_mut(&mut session), std::ptr::null());
                z_session_drop(z_session_move(&mut session));
            })
        })
        .collect();
    ran.wait();
    for relay in relays.iter().flatten().flatten() {
        relay.stop.store(true, Ordering::Release);
    }
    close.wait();
    for node in nodes {
        node.join().expect("a node's thread");
    }
    relays
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|relay| relay.map(Relay::stop).unwrap_or_default())
                .collect()
        })
        .collect()
}

/// Each node makes one connection to each other node, whichever of the crossing dials completes
/// first. Turned red by a dial of a stated endpoint made again while the link its first dial made
/// stands, or after a link to its node came up another way.
#[test]
fn three_peers_that_dial_each_other_at_once_dial_each_node_once() {
    let carried = three_peers();
    assert!(
        carried
            .iter()
            .enumerate()
            .all(|(from, row)| row.iter().enumerate().all(|(to, links)| {
                if from == to {
                    links.is_empty()
                } else {
                    links.len() == 1
                }
            })),
        "connections from by to, the bytes each carried out and back: {carried:?}"
    );
}

/// How long a node dials an endpoint that refuses again, as the program this stands for states it.
const RETRY_MS: &CStr = c"10000";

/// The first node opens while the other two do not listen yet, and dials their endpoints again
/// while its retry lasts; the other two open, dial it and are held by it, and only then do they
/// listen where it dials. Its dials pass relays that `upstream` says how they answer: a relay that
/// only starts taking connections then (`Upstream::Waits`), so the first dials are refused, or
/// one that takes each from the start and ends it unanswered until then (`Upstream::Once`). What
/// each connection the first node made to the second and to the third carried, in that order.
fn first_dials_unanswered(upstream: Upstream) -> [Vec<Carried>; 2] {
    let ports: Vec<u16> = (0..3).map(|_| free_port()).collect();
    let relayed = [free_port(), free_port()];
    let relay = |at: usize| Relay::on(relayed[at], ports[at + 1], upstream.clone());
    let (ran, close) = (Arc::new(Barrier::new(4)), Arc::new(Barrier::new(4)));
    let node = |at: usize, connect: Vec<u16>, ran: Arc<Barrier>, close: Arc<Barrier>| {
        let listen = ports[at];
        std::thread::spawn(move || unsafe {
            let mut session = open(listen, &connect, ZIDS[at], Some(RETRY_MS));
            let until = Instant::now() + RUN;
            while Instant::now() < until {
                put(&session);
                std::thread::sleep(Duration::from_millis(10));
            }
            ran.wait();
            close.wait();
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        })
    };
    let early = match &upstream {
        Upstream::Once { .. } => Some([relay(0), relay(1)]),
        Upstream::Waits | Upstream::AnswerThenCut { .. } => None,
    };
    let first = node(0, relayed.to_vec(), ran.clone(), close.clone());
    std::thread::sleep(Duration::from_millis(200));
    // Their dials pass relays too, as every connection of the program this stands for does.
    let back = [Relay::to(ports[0]), Relay::to(ports[0])];
    let second = node(1, vec![back[0].port, ports[2]], ran.clone(), close.clone());
    let third = node(2, vec![back[1].port, ports[1]], ran.clone(), close.clone());
    std::thread::sleep(Duration::from_millis(500));
    let relays = early.unwrap_or_else(|| [relay(0), relay(1)]);
    if let Upstream::Once { listens } = &upstream {
        listens.store(true, Ordering::Release);
    }
    ran.wait();
    for relay in relays.iter().chain(&back) {
        relay.stop.store(true, Ordering::Release);
    }
    close.wait();
    for node in [first, second, third] {
        node.join().expect("a node's thread");
    }
    for relay in back {
        relay.stop();
    }
    relays.map(Relay::stop)
}

/// A node whose first dials were refused dials each endpoint again until a dial of it is
/// answered, and that once: the nodes behind them are held by the links they dialled to it by
/// then, and the dial answered joins them or is cut, but the endpoint is not dialled again.
/// Turned red by a dial of an endpoint made again after a dial of it was answered, the node
/// behind it held.
#[test]
fn a_peer_whose_first_dials_were_refused_dials_each_endpoint_once_answered() {
    let carried = first_dials_unanswered(Upstream::Waits);
    assert!(
        carried.iter().all(|links| links.len() == 1),
        "the first node's connections to the second and the third, the bytes each carried out \
         and back: {carried:?}"
    );
}

/// A node whose first dials were made and ended unanswered dials each endpoint again until a
/// dial of it is answered, and not after: the dial answered reaches a node held by the link it
/// dialled to the first, and is joined to that session or cut, so the endpoint has its answer.
/// Turned red by a dial of an endpoint made after a dial of it was answered (the node's `InitAck`
/// carried back), or by two dials of it answered.
#[test]
fn a_peer_whose_first_dials_ended_unanswered_dials_no_endpoint_past_its_answer() {
    let carried = first_dials_unanswered(Upstream::Once {
        listens: Arc::default(),
    });
    assert!(
        carried.iter().all(|links| {
            let answered = links.iter().filter(|(_, back)| *back > 0).count();
            answered == 1 && links.last().is_some_and(|(_, back)| *back > 0)
        }),
        "the first node's connections to the second and the third, the bytes each carried out \
         and back: {carried:?}"
    );
}

/// How long the other two run on once the first closed: past several of the second a session waits
/// before it dials a lost endpoint again, so a dial the first made while it closed, or after, is
/// taken by its relay.
const AFTER_CLOSE: Duration = Duration::from_millis(2_500);

/// The three nodes opened at one moment and run for [`RUN`] putting each 100 ms; then the first
/// closes while the other two run on for [`AFTER_CLOSE`], and close after it. What each
/// connection from node `i` to node `j` carried, at `[i][j]`, and how many connections each other
/// node had made to the first when its close began. Every relay takes connections until the last
/// node closed, so a dial the first makes while it closes is counted.
fn first_closes_first() -> (Vec<Vec<Vec<Carried>>>, [usize; 2]) {
    let ports: Vec<u16> = (0..3).map(|_| free_port()).collect();
    let relays: Vec<Vec<Option<Relay>>> = (0..3)
        .map(|from| {
            (0..3)
                .map(|to| (from != to).then(|| Relay::to(ports[to])))
                .collect()
        })
        .collect();
    let start = Arc::new(Barrier::new(3));
    let (ran, closed) = (Arc::new(Barrier::new(4)), Arc::new(Barrier::new(3)));
    let nodes: Vec<JoinHandle<()>> = (0..3)
        .map(|at| {
            let listen = ports[at];
            let connect: Vec<u16> = relays[at]
                .iter()
                .flatten()
                .map(|relay| relay.port)
                .collect();
            let (start, ran, closed) = (start.clone(), ran.clone(), closed.clone());
            std::thread::spawn(move || unsafe {
                start.wait();
                let mut session = open(listen, &connect, ZIDS[at], None);
                let until = Instant::now() + RUN;
                while Instant::now() < until {
                    put(&session);
                    std::thread::sleep(Duration::from_millis(100));
                }
                ran.wait();
                if at == 0 {
                    z_close(z_session_loan_mut(&mut session), std::ptr::null());
                    z_session_drop(z_session_move(&mut session));
                    closed.wait();
                } else {
                    closed.wait();
                    let until = Instant::now() + AFTER_CLOSE;
                    while Instant::now() < until {
                        put(&session);
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    z_close(z_session_loan_mut(&mut session), std::ptr::null());
                    z_session_drop(z_session_move(&mut session));
                }
            })
        })
        .collect();
    ran.wait();
    let before_close = [1, 2].map(|at| {
        relays[at][0]
            .as_ref()
            .map_or(0, |relay| relay.carried.lock().unwrap().len())
    });
    for node in nodes {
        node.join().expect("a node's thread");
    }
    let carried = relays
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|relay| relay.map(Relay::stop).unwrap_or_default())
                .collect()
        })
        .collect();
    (carried, before_close)
}

/// Three peers that dial one another at once, the first of which closes while the other two run
/// on: the first makes one connection to each other node, before its close as after it, and each
/// of them one to it until it closes, so it holds as many links as nodes that dialled it and nodes
/// it dialled, as zenoh's runtime ends its connectors before it closes a transport
/// (`zenoh/src/net/runtime/mod.rs` @ `self.task_controller.terminate_all_async().await;`) and
/// zenoh-pico's close stops the tasks that add its peers first
/// (`vendor/zenoh-pico/src/session/utils.c` @ `_Z_RETURN_IF_ERR(_z_runtime_stop(&zn->_runtime));`).
/// The others dial it again once it is gone, a node they lost. Turned red by a dial the closing
/// node begins as its links end, or by an endpoint dialled again while its node is held.
#[test]
fn a_peer_that_closes_first_dials_no_node_again() {
    let (carried, before_close) = first_closes_first();
    assert!(
        carried[0][1].len() == 1 && carried[0][2].len() == 1,
        "the first node's connections to the second and the third, the bytes each carried out and \
         back: {:?} and {:?}",
        carried[0][1],
        carried[0][2]
    );
    assert_eq!(
        before_close,
        [1, 1],
        "the second's and the third's connections to the first before it closed: {carried:?}"
    );
}

/// How long a node's answer to the first node's dial is held before it reaches it: past the links
/// the other two dial to it coming up, so the answer reaches a node the first holds already.
const ANSWER_HOLD: Duration = Duration::from_millis(400);

/// The second and the third open first and dial the first, which opens after them and dials, by
/// relays that carry the answer and then cut (`Upstream::AnswerThenCut`), two more nodes that
/// listen only and answer under the second's and the third's zids: each dial of the first is
/// answered by a node it holds already and cut before its `OpenSyn`. All run for [`RUN`], then the
/// first closes while the others run on for [`AFTER_CLOSE`]. What each connection the first made to
/// the second's and the third's zid carried, in that order, and the connections the second and the
/// third made to the first before it closed.
fn answered_then_cut() -> ([Vec<Carried>; 2], [usize; 2]) {
    let ports: Vec<u16> = (0..5).map(|_| free_port()).collect();
    let (ran, closed) = (Arc::new(Barrier::new(4)), Arc::new(Barrier::new(5)));
    let back = [Relay::to(ports[0]), Relay::to(ports[0])];
    let node = |at: usize,
                zid: &'static str,
                connect: Vec<u16>,
                first: bool,
                ran: Option<Arc<Barrier>>| {
        let (listen, closed) = (ports[at], closed.clone());
        std::thread::spawn(move || unsafe {
            // The first dials until answered, as the program this stands for states it.
            let mut session = open(listen, &connect, zid, first.then_some(RETRY_MS));
            if let Some(ran) = ran {
                let until = Instant::now() + RUN;
                while Instant::now() < until {
                    put(&session);
                    std::thread::sleep(Duration::from_millis(100));
                }
                ran.wait();
            }
            if !first {
                closed.wait();
                std::thread::sleep(AFTER_CLOSE);
            }
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
            if first {
                closed.wait();
            }
        })
    };
    // The nodes that answer the first's dials under the second's and the third's zids.
    let answering = [
        node(3, ZIDS[1], Vec::new(), false, None),
        node(4, ZIDS[2], Vec::new(), false, None),
    ];
    let second = node(1, ZIDS[1], vec![back[0].port], false, Some(ran.clone()));
    let third = node(2, ZIDS[2], vec![back[1].port], false, Some(ran.clone()));
    std::thread::sleep(Duration::from_millis(200));
    let cut =
        [3, 4].map(|at| Relay::on(0, ports[at], Upstream::AnswerThenCut { hold: ANSWER_HOLD }));
    let first = node(
        0,
        ZIDS[0],
        cut.iter().map(|relay| relay.port).collect(),
        true,
        Some(ran.clone()),
    );
    ran.wait();
    let before_close = back
        .each_ref()
        .map(|relay| relay.carried.lock().unwrap().len());
    for node in [first, second, third] {
        node.join().expect("a node's thread");
    }
    for node in answering {
        node.join().expect("an answering node's thread");
    }
    for relay in back {
        relay.stop();
    }
    (cut.map(Relay::stop), before_close)
}

/// A node whose dials are each answered by a node it holds already and cut before its `OpenSyn`
/// dials each endpoint that once, for its whole life and its close: the endpoint has had its
/// answer, a session with that node standing, as zenoh-pico's peer marks a connect locator done
/// once it was added (`vendor/zenoh-pico/src/transport/manager.c` @
/// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`), and its close begins no dial. It holds the two
/// links the others dialled to it. Turned red by a cut handshake at a held node read as an end and
/// dialled again, or a dial begun while the node closes.
#[test]
fn a_peer_whose_dials_are_answered_and_cut_at_held_nodes_dials_each_once() {
    let (carried, before_close) = answered_then_cut();
    assert!(
        carried.iter().all(|links| links.len() == 1),
        "the first node's connections to the second's and the third's zid, the bytes each carried \
         out and back: {carried:?}"
    );
    assert_eq!(
        before_close,
        [1, 1],
        "the second's and the third's connections to the first before it closed"
    );
}

/// The policies a node is run under: the build's, and with its links admitted where the build
/// carries the admission and a config that states it.
fn admissions() -> Vec<&'static [(&'static CStr, &'static CStr)]> {
    vec![
        &[],
        #[cfg(all(feature = "link-admission", feature = "config-policy"))]
        &[(c"link-admission", c"on")],
    ]
}

/// The first node opens while the other two do not listen yet and dials the third's endpoint, then
/// the second's, again while its retry lasts; the two open, dial it and are held by it, and only
/// then listen where it dials, so its dials reach nodes it holds. All run for [`RUN`] under
/// `policies`; then the node at `lost`, the second or the third, closes while the other two run
/// on for [`AFTER_CLOSE`]. How many connections the first made to the second and to the third
/// before that node closed, and how many once the other two had run on.
fn one_closes(policies: &'static [(&'static CStr, &'static CStr)], lost: usize) -> [[usize; 2]; 2] {
    let ports: Vec<u16> = (0..3).map(|_| free_port()).collect();
    let relayed = [free_port(), free_port()];
    // Every node and the test: all ran, and the test read the connections made so far.
    let (ran, read) = (Arc::new(Barrier::new(4)), Arc::new(Barrier::new(4)));
    // The two left and the test: they ran on, and the test read the connections again.
    let (watched, counted) = (Arc::new(Barrier::new(3)), Arc::new(Barrier::new(3)));
    let node = |at: usize, connect: Vec<u16>, retry: Option<&'static CStr>| {
        let listen = ports[at];
        let (ran, read) = (ran.clone(), read.clone());
        let (watched, counted) = (watched.clone(), counted.clone());
        std::thread::spawn(move || unsafe {
            let mut session = open_under(listen, &connect, ZIDS[at], retry, policies);
            let until = Instant::now() + RUN;
            while Instant::now() < until {
                put(&session);
                std::thread::sleep(Duration::from_millis(100));
            }
            ran.wait();
            read.wait();
            if at == lost {
                z_close(z_session_loan_mut(&mut session), std::ptr::null());
                z_session_drop(z_session_move(&mut session));
                return;
            }
            let until = Instant::now() + AFTER_CLOSE;
            while Instant::now() < until {
                put(&session);
                std::thread::sleep(Duration::from_millis(100));
            }
            watched.wait();
            counted.wait();
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        })
    };
    // The first dials the third's endpoint first, as the program this stands for lists them.
    let first = node(0, vec![relayed[1], relayed[0]], Some(RETRY_MS));
    std::thread::sleep(Duration::from_millis(200));
    // Their dials pass relays too, as every connection of the program this stands for does.
    let back = [Relay::to(ports[0]), Relay::to(ports[0])];
    let second = node(1, vec![back[0].port], None);
    let third = node(2, vec![back[1].port], None);
    std::thread::sleep(Duration::from_millis(500));
    // Each joined to its node once, so a dial of a node that closed ends at once, as a dial the
    // node's port refuses.
    let relays = [0, 1].map(|at| {
        let listens = Arc::new(AtomicBool::new(true));
        Relay::on(relayed[at], ports[at + 1], Upstream::Once { listens })
    });
    let made = || {
        relays
            .each_ref()
            .map(|relay| relay.carried.lock().unwrap().len())
    };
    ran.wait();
    let before = made();
    read.wait();
    watched.wait();
    let after = made();
    counted.wait();
    for node in [first, second, third] {
        node.join().expect("a node's thread");
    }
    for relay in back.into_iter().chain(relays) {
        relay.stop();
    }
    [before, after]
}

/// A node that holds the two others over the links they dialled to it, its own dials of them
/// answered, loses one of them as it closes, each in turn: it does not dial the endpoint of the
/// other, whose session stands, under the build's policies and with its links admitted, as
/// zenoh's runtime dials again only the endpoints of the session that closed
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `peers.retain(|p| endpoints.contains(p));`) and
/// zenoh-pico's peer dials no lost peer again (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `// Peer will be dropped thanks to the error`). The lost node's endpoint, dialled again, ends
/// at once, so a walk past it reaches the other's at once. Turned red by a dial woken by the loss
/// that walks on to the endpoint of a node the session holds.
///
/// Whether the lost node is dialled again is the build's: where the dial role stands by for a
/// node another link holds (an admission compiled in refuses its link there whatever the policy
/// says, and `crossing-links` `tie-by-zid` ends it), the node it stood by for is dialled again
/// once lost; where each link is a face of its own and a peer dials nothing again (`keep-each`
/// and `reconnect` `as-mode`), none is, as zenoh-pico's peer marks a connect locator done once
/// it was added (`vendor/zenoh-pico/src/transport/manager.c` @
/// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`).
#[test]
fn a_peer_that_loses_one_peer_dials_no_node_it_holds() {
    use wz_session_core::policy::{CrossingLinks, Reconnect};
    use wz_session_core::policy_binding::PolicyValue;
    let read: Vec<_> = admissions()
        .into_iter()
        .flat_map(|policies| [1, 2].map(|lost| (policies, lost, one_closes(policies, lost))))
        .collect();
    assert!(
        read.iter()
            .all(|(_, lost, [before, after])| after[2 - lost] == before[2 - lost]),
        "under each policy and each node lost, the first node's connections to the second and \
         the third before the loss and after: {read:?}"
    );
    let stands_by = cfg!(feature = "link-admission")
        || <CrossingLinks as PolicyValue>::DEFAULT == CrossingLinks::TieByZid;
    let peer_dials_none_again = matches!(
        <Reconnect as PolicyValue>::DEFAULT,
        Reconnect::AsMode | Reconnect::None
    );
    for policies in admissions() {
        let under = || read.iter().filter(move |(stated, ..)| *stated == policies);
        if stands_by {
            // CONTROL: the node whose endpoint the dial role stood by for is dialled again.
            assert!(
                under().any(|(_, lost, [before, after])| after[lost - 1] > before[lost - 1]),
                "{policies:?}: a lost node is dialled again: {read:?}"
            );
        } else if peer_dials_none_again {
            assert!(
                under().all(|(_, _, [before, after])| after == before),
                "{policies:?}: no node is dialled again, the lost one included: {read:?}"
            );
        }
    }
}
