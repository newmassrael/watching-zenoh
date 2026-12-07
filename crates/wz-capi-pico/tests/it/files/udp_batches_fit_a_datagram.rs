// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that batches over a unicast `udp/` link sends each batch as one datagram of UDP's
//! link MTU at most, whatever batch size the two sessions negotiate, as zenoh-pico's does
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `uint16_t mtu = (zl->_mtu < param->_batch_size) ? zl->_mtu : param->_batch_size;`), and its
//! link carries every put of a burst and the put after it.
//!
//! A listening session and a dialling one are joined through a UDP relay in this test, which
//! records the length of every datagram the dialling session sends. The dialling session opens
//! a batching window and puts a burst of samples, more bytes than the largest batch, then
//! closes the window and puts one more. Every sample reaches the listening session's subscriber,
//! no datagram is longer than `UDP_LINK_MTU`, and the largest is within one message of it, so
//! the burst filled its datagrams (the control: a window that sent each put alone would pass the
//! length check with nothing batched).
//!
//! A build that states zenoh-pico's host batch size (`WZ_LIMIT_PICO_UNICAST_BATCH_BYTES=65535`,
//! the release library's) is where a batch sized to the negotiated batch alone failed: a full
//! batch of these samples is longer than the 65,507 bytes an IPv4 socket sends, the refused send
//! ended the link's writer, and the burst went nowhere. Under the build's default of 2,048 the
//! same sessions sent datagrams near 2,048 bytes, which the length check refuses.

#![cfg(all(feature = "link-udp", feature = "udp-listen"))]

use std::ffi::{c_void, CStr, CString};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_len, z_bytes_move, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_congestion_control_t, z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_bytes_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put, z_put_options_default,
    z_put_options_t, z_sample_payload, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_batch_start, zp_batch_stop, zp_config_insert,
    ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;
use wz_session_core::link::UDP_LINK_MTU;

const KEY: &CStr = c"udp/batch/burst";
/// The payload of the samples counted. On this key a message of it is 65 bytes, so a batch of
/// 65,535 holds 1,008 of them, 65,520 bytes, and with its frame's head of two to six bytes is
/// past the 65,507 an IPv4 socket sends whatever its sequence number: the case of a batch sized
/// to the negotiated batch alone. The length check holds a message of any size.
const SAMPLE: usize = 43;
/// The payload of the puts that find the route before the burst, which are not counted.
const PROBE: usize = 5;
/// The puts of the burst: about 80 kB of 64-byte samples, more than the largest batch a session
/// negotiates, and well inside what a socket's receive buffer queues on the loopback.
const BURST: usize = 1200;
/// How far below the MTU the largest datagram of the burst may stay: a batch leaves when the next
/// message does not fit, so what it leaves unused is less than one message.
const ONE_MESSAGE_AT_MOST: usize = 128;
/// How long the sessions are given to open, find the route and carry the burst.
const BOUND: Duration = Duration::from_secs(20);
/// zenoh-pico's `Z_CONGESTION_CONTROL_BLOCK`: a put waits for the link rather than being dropped
/// while another task sends, so every sample counted was one the link was asked to carry.
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// What the listening session's subscriber heard: the probes and the samples, told apart by
/// their length.
#[derive(Default)]
struct Heard {
    probes: AtomicUsize,
    samples: AtomicUsize,
}

/// A relay on a port of its own between the dialling session and the listening one: what comes
/// from the listener goes to the last sender that is not the listener, and what comes from any
/// other sender goes to the listener, its length recorded.
struct Relay {
    port: u16,
    sent: Arc<Mutex<Vec<usize>>>,
    returned: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    fn start(listener: SocketAddr) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").expect("the relay's socket");
        let port = socket.local_addr().expect("the relay's port").port();
        socket
            .set_read_timeout(Some(Duration::from_millis(10)))
            .expect("a relay that can stop");
        let sent = Arc::new(Mutex::new(Vec::new()));
        let returned = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let sent = sent.clone();
            let returned = returned.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 65_536];
                let mut dialler: Option<SocketAddr> = None;
                while !stop.load(Ordering::SeqCst) {
                    let Ok((len, from)) = socket.recv_from(&mut buf) else {
                        continue;
                    };
                    if from == listener {
                        if let Some(dialler) = dialler {
                            returned.fetch_add(1, Ordering::SeqCst);
                            let _ = socket.send_to(&buf[..len], dialler);
                        }
                    } else {
                        dialler = Some(from);
                        sent.lock().unwrap().push(len);
                        let _ = socket.send_to(&buf[..len], listener);
                    }
                }
            })
        };
        Self {
            port,
            sent,
            returned,
            stop,
            thread: Some(thread),
        }
    }

    /// The length of every datagram the dialling session sent, in order.
    fn sent(&self) -> Vec<usize> {
        self.sent.lock().unwrap().clone()
    }

    /// How many datagrams of the listening session it passed back to the dialling one.
    fn returned(&self) -> usize {
        self.returned.load(Ordering::SeqCst)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

unsafe extern "C" fn count_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Heard);
    if z_bytes_len(z_sample_payload(sample)) == SAMPLE {
        heard.samples.fetch_add(1, Ordering::SeqCst);
    } else {
        heard.probes.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn release_counter(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Heard));
}

/// A session whose config states `endpoint` under `key` and nothing else, or the code
/// `z_open` refused it with.
unsafe fn open(key: u8, endpoint: &str) -> Result<z_owned_session_t, ZResult> {
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    let endpoint = CString::new(endpoint).expect("no NUL in an endpoint");
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut config), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    match z_open(&mut session, z_config_move(&mut config), std::ptr::null()) {
        Z_OK => Ok(session),
        code => Err(code),
    }
}

unsafe fn close(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null());
    z_session_drop(z_session_move(session));
}

unsafe fn put(session: &z_owned_session_t, len: usize) -> ZResult {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
    let bytes = vec![0x5Au8; len];
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut payload),
        &options,
    )
}

unsafe fn subscribe(session: &z_owned_session_t, heard: &Arc<Heard>) -> z_owned_subscriber_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(count_sample),
            Some(release_counter),
            Arc::into_raw(heard.clone()) as *mut c_void,
        ),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    subscriber
}

/// Waits until `done` holds, at most until `deadline`.
fn wait_until(deadline: Instant, done: impl Fn() -> bool) -> bool {
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

#[test]
fn a_batching_session_sends_datagrams_of_the_udp_mtu_and_keeps_its_link() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let mut listener = open(Z_CONFIG_LISTEN_KEY, &format!("udp/127.0.0.1:{port}"))
            .expect("the listening session opens");
        let heard = Arc::new(Heard::default());
        let mut subscriber = subscribe(&listener, &heard);
        let relay = Relay::start(SocketAddr::from(([127, 0, 0, 1], port)));
        let through = format!("udp/127.0.0.1:{}", relay.port);
        let deadline = Instant::now() + BOUND;
        // Each refused dial, its code and how long it took, so a dial that never opens says
        // whether the listener answered at all and how each attempt ended.
        let mut refused: Vec<(ZResult, Duration)> = Vec::new();
        let mut dialler = loop {
            let began = Instant::now();
            match open(Z_CONFIG_CONNECT_KEY, &through) {
                Ok(session) => break session,
                Err(code) => refused.push((code, began.elapsed())),
            }
            assert!(
                Instant::now() < deadline,
                "the dialling session never opened within {BOUND:?}: refused {refused:?}; the \
                 relay passed {} datagrams to the listener and {} back",
                relay.sent().len(),
                relay.returned()
            );
            std::thread::sleep(Duration::from_millis(100));
        };

        // The route first: a put before the subscriber's declaration arrived goes nowhere. The
        // probes are shorter than a sample, so none of them is counted as one.
        while heard.probes.load(Ordering::SeqCst) == 0 {
            assert!(
                Instant::now() < deadline,
                "no probe crossed the link within {BOUND:?}"
            );
            let _ = put(&dialler, PROBE);
            std::thread::sleep(Duration::from_millis(25));
        }

        let session = z_session_loan(&dialler);
        assert_eq!(zp_batch_start(session), Z_OK);
        for _ in 0..BURST {
            assert_eq!(put(&dialler, SAMPLE), Z_OK, "a put of the burst is taken");
        }
        assert_eq!(zp_batch_stop(session), Z_OK);
        assert_eq!(
            put(&dialler, SAMPLE),
            Z_OK,
            "the put after the burst is taken"
        );

        let delivered = wait_until(Instant::now() + BOUND, || {
            heard.samples.load(Ordering::SeqCst) > BURST
        });
        let sent = relay.sent();
        let largest = sent.iter().copied().max().unwrap_or(0);
        assert!(
            delivered,
            "the link carried {} of the {BURST} samples of the burst and the one after it; the \
             dialling session sent {} datagrams, the largest {largest} bytes",
            heard.samples.load(Ordering::SeqCst),
            sent.len()
        );
        let over: Vec<usize> = sent
            .iter()
            .copied()
            .filter(|&len| len > UDP_LINK_MTU)
            .collect();
        assert!(
            over.is_empty(),
            "datagrams longer than the UDP link MTU of {UDP_LINK_MTU} bytes: {over:?}"
        );
        assert!(
            largest + ONE_MESSAGE_AT_MOST >= UDP_LINK_MTU,
            "CONTROL: the burst filled no datagram near the MTU, its largest was {largest} of {} \
             datagrams",
            sent.len()
        );

        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        close(&mut dialler);
        close(&mut listener);
        drop(relay);
    }
}
