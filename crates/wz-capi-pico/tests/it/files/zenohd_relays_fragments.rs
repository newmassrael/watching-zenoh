// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two clients of the C ABI exchange puts through a real zenohd at the pinned version over the
//! loopback, each subscribed to the other's key: [`PUTS`] puts a side, that block for room, whose
//! payloads cycle through [`SIZES`], the largest past one batch, so zenohd rejoins each message
//! its client sent in fragments and fragments it again, in batches and with chain markers of its
//! own, towards the other client. Each side must be handed every put of the other, whole, in
//! the order it was made.
//!
//! A put that blocks reaches its subscriber once whatever its size, as zenoh-pico's client
//! receives it (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `static z_result_t _z_unicast_handle_fragment_inner(`) and zenohd forwards it
//! (`io/zenoh-transport/src/common/pipeline.rs` @ `// Fragment the whole message`).
//!
//! The largest size is the cell's 70,000 bytes where the build rejoins a message that long
//! (`PICO_FRAG_MAX_BYTES`, as the host library's profile states it), and a message just within
//! the build's bound otherwise, which is fragmented all the same at the default build's batch.
//!
//! zenohd's sender spends one sequence number past the last fragment of every message it
//! fragments, which it never sends (`io/zenoh-transport/src/common/pipeline.rs` @
//! `fragment.sn = tch.sn.get();`): the frame after the chain is one number past the next. A
//! client whose `reliable-gap-reconnect` ends a link at a jump of its reliable channel must not
//! take that number for a frame lost, or it ends its link to zenohd after each long message and
//! loses what zenohd had queued for it; the run is made under that policy as well as under
//! upstream's.
//!
//! The run is of the host's sockets, threads and clock and of a zenohd process: zenohd's
//! batching and its pace are the subject. A deadline is a stall guard only. Where the zenohd fixture
//! is not made, a run names its router in `WZ_ZENOHD_BIN` and asks for the tests with `--ignored`, as
//! the C ABI job of the Platform workflow does on Windows.
#![cfg(feature = "link-tcp")]
#![cfg(all(feature = "os-host", feature = "multi-thread"))]

use std::ffi::{c_void, CStr, CString};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_congestion_control_t, z_declare_subscriber, z_loaned_bytes_t, z_loaned_sample_t, z_open,
    z_owned_bytes_t, z_owned_config_t, z_owned_session_t, z_owned_slice_t, z_owned_subscriber_t,
    z_put, z_put_options_default, z_put_options_t, z_sample_payload, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_slice_data, z_slice_drop, z_slice_len,
    z_slice_loan, z_slice_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, ZResult, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The puts each side makes.
const PUTS: usize = 200;

/// The largest message the build rejoins less what a message holds beside its payload.
const WITHIN_BOUND: usize = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 256;

/// The largest payload of the cycle: the cell's, where the build rejoins it.
const LARGEST: usize = if WITHIN_BOUND >= 70_000 {
    70_000
} else {
    WITHIN_BOUND
};

/// The payload sizes, in turn.
const SIZES: [usize; 4] = [16, 200, 1400, LARGEST];

/// pico's congestion control that waits for room.
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// How long zenohd gets to accept TCP.
const ROUTER_UP: Duration = Duration::from_secs(30);

/// How long the run may go with no put handed to a subscriber before it is a stall.
const STALL: Duration = Duration::from_secs(60);

/// The probe a side puts until the other is handed one: zenohd holds the other's subscriber.
const PROBE: u8 = 0xFF;

/// Kills zenohd on drop, so a failed run leaves no router on the port.
struct Router(Child);

impl Drop for Router {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A zenohd on `port` of the loopback, once it accepts.
fn router(port: u16) -> Router {
    let child = Command::new(wz_codegen_build::zenohd_binary())
        .arg("-l")
        .arg(format!("tcp/127.0.0.1:{port}"))
        .arg("--no-multicast-scouting")
        .arg("--rest-http-port")
        .arg("none")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("zenohd spawns");
    let mut router = Router(child);
    let deadline = Instant::now() + ROUTER_UP;
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        if let Ok(Some(status)) = router.0.try_wait() {
            panic!("zenohd exited before it accepted on {port}: {status}");
        }
        assert!(Instant::now() < deadline, "zenohd did not accept on {port}");
        std::thread::sleep(Duration::from_millis(20));
    }
    router
}

/// What a side's subscriber was handed: each put's index, in order, and the puts that were not
/// whole.
#[derive(Default)]
struct Heard {
    probes: Mutex<usize>,
    puts: Mutex<Vec<usize>>,
    torn: Mutex<Vec<(usize, usize)>>,
}

impl Heard {
    fn probes(&self) -> usize {
        *self
            .probes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn puts(&self) -> Vec<usize> {
        self.puts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn torn(&self) -> Vec<(usize, usize)> {
        self.torn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// The payload of put `index`: its index, then its low byte up to its size.
fn payload(index: usize) -> Vec<u8> {
    let size = SIZES[index % SIZES.len()];
    let mut bytes = vec![index as u8; size];
    bytes[..4].copy_from_slice(&u32::try_from(index).unwrap().to_le_bytes());
    bytes
}

/// The index of a whole put's payload, or the index and length of a torn one.
fn read_put(bytes: &[u8]) -> Result<usize, (usize, usize)> {
    let index = bytes.get(..4).map_or(usize::MAX, |head| {
        u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize
    });
    if index < PUTS && bytes == payload(index).as_slice() {
        Ok(index)
    } else {
        Err((index, bytes.len()))
    }
}

/// The bytes of `payload`; none for one that cannot be read.
unsafe fn bytes_of(payload: *const z_loaned_bytes_t) -> Vec<u8> {
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if payload.is_null() || z_bytes_to_slice(payload, &mut slice) != Z_OK {
        return Vec::new();
    }
    let loaned = z_slice_loan(&slice);
    let data = z_slice_data(loaned);
    let out = if data.is_null() {
        Vec::new()
    } else {
        std::slice::from_raw_parts(data, z_slice_len(loaned)).to_vec()
    };
    z_slice_drop(z_slice_move(&mut slice));
    out
}

unsafe extern "C" fn heard_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*(context as *const Heard);
    let bytes = bytes_of(z_sample_payload(sample));
    if bytes == [PROBE] {
        *heard
            .probes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        return;
    }
    match read_put(&bytes) {
        Ok(index) => heard
            .puts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(index),
        Err(torn) => heard
            .torn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(torn),
    }
}

unsafe extern "C" fn heard_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const Heard));
}

/// The key side `side` puts on.
fn key_of(side: usize) -> CString {
    CString::new(format!("wz/zenohd-fragments/{side}")).unwrap()
}

/// One client of the run, subscribed to the other side's key.
struct Side {
    session: z_owned_session_t,
    subscriber: z_owned_subscriber_t,
    heard: Arc<Heard>,
}

// SAFETY: the ABI's handles may be used from any thread of a multi-threaded build, as
// zenoh-pico's are; each is let go of once, after the threads that put have ended.
unsafe impl Send for Side {}
// SAFETY: as `Send`.
unsafe impl Sync for Side {}

unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    ke
}

/// Client `side` of zenohd on `port`, its `reliable-gap-reconnect` stated as `gap` where one is.
unsafe fn side(side: usize, port: u16, gap: Option<&CStr>) -> Side {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    for (key, value) in [
        (Z_CONFIG_MODE_KEY, c"client"),
        (Z_CONFIG_CONNECT_KEY, &endpoint),
    ] {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr()),
            Z_OK
        );
    }
    if let Some(gap) = gap {
        state_reliable_gap_reconnect(&mut cfg, gap);
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "client {side} opens to zenohd"
    );
    let heard = Arc::new(Heard::default());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(heard_sample),
            Some(heard_drop),
            Arc::into_raw(Arc::clone(&heard)) as *mut c_void,
        ),
        Z_OK
    );
    let other = key_of(side ^ 1);
    let ke = view(&other);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(&session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    Side {
        session,
        subscriber,
        heard,
    }
}

/// A put of `payload` on `key` that blocks for room.
unsafe fn put(session: &z_owned_session_t, key: &CStr, payload: &[u8]) -> ZResult {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
        Z_OK
    );
    let ke = view(key);
    let mut opts: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut opts);
    opts.congestion_control = CONGESTION_BLOCK;
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut bytes),
        &opts,
    )
}

/// States `gap` as the session's `reliable-gap-reconnect` in `config`.
#[cfg(feature = "config-policy")]
unsafe fn state_reliable_gap_reconnect(config: &mut z_owned_config_t, gap: &CStr) {
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(config),
            c"reliable-gap-reconnect".as_ptr(),
            gap.as_ptr(),
        ),
        Z_OK,
        "a host build selects {gap:?} of reliable-gap-reconnect"
    );
}

/// A build without the policy doors states no policy; its tests name none.
#[cfg(not(feature = "config-policy"))]
unsafe fn state_reliable_gap_reconnect(_: &mut z_owned_config_t, gap: &CStr) {
    panic!("reliable-gap-reconnect {gap:?} is stated through the policy doors");
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "binary-dep e2e: the zenohd fixture is made on Linux alone; elsewhere WZ_ZENOHD_BIN names one"
)]
fn two_clients_through_zenohd_are_handed_every_put_of_every_size() {
    let _program = crate::programs::admit();
    exchange(None);
}

/// The run under the `reliable-gap-reconnect` that ends a link at a jump of its reliable channel
/// until the peer's declarations are settled, which a session of the cooperative engine never
/// reads as settled: the number zenohd's sender spends past each fragment chain is no jump.
#[cfg(feature = "config-policy")]
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "binary-dep e2e: the zenohd fixture is made on Linux alone; elsewhere WZ_ZENOHD_BIN names one"
)]
fn two_clients_through_zenohd_that_end_a_link_at_a_reliable_gap_are_handed_every_put() {
    let _program = crate::programs::admit();
    exchange(Some(c"until-declarations-synced"));
}

/// Two clients of a zenohd, `reliable-gap-reconnect` stated as `gap` where one is, each handed
/// every put of the other, whole and in order.
fn exchange(gap: Option<&CStr>) {
    let port = free_port();
    let _router = router(port);
    // SAFETY: every handle is made here and let go of once at the end.
    let sides: Arc<[Side; 2]> = Arc::new(unsafe { [side(0, port, gap), side(1, port, gap)] });

    // Each side puts its probe until the other is handed one: zenohd holds both subscribers.
    for from in 0..2 {
        let key = key_of(from);
        let deadline = Instant::now() + STALL;
        while sides[from ^ 1].heard.probes() == 0 {
            assert!(
                Instant::now() < deadline,
                "client {from} never reached the other"
            );
            // SAFETY: the session is open.
            assert_eq!(unsafe { put(&sides[from].session, &key, &[PROBE]) }, Z_OK);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    let putters: Vec<_> = (0..2)
        .map(|from| {
            let sides = Arc::clone(&sides);
            std::thread::spawn(move || {
                let key = key_of(from);
                (0..PUTS)
                    // SAFETY: the session is open until the putters have ended.
                    .map(|index| unsafe { put(&sides[from].session, &key, &payload(index)) })
                    .filter(|rc| *rc != Z_OK)
                    .count()
            })
        })
        .collect();
    let refused: Vec<usize> = putters
        .into_iter()
        .map(|putter| putter.join().expect("a putter"))
        .collect();

    let mut heard = [0, 0];
    let mut moved = Instant::now();
    while heard != [PUTS, PUTS] && moved.elapsed() < STALL {
        std::thread::sleep(Duration::from_millis(20));
        let now = [sides[0].heard.puts().len(), sides[1].heard.puts().len()];
        if now != heard {
            heard = now;
            moved = Instant::now();
        }
    }
    let expected: Vec<usize> = (0..PUTS).collect();
    for to in 0..2 {
        let from = to ^ 1;
        assert_eq!(
            refused[from], 0,
            "client {from}'s puts that block were refused"
        );
        assert_eq!(
            sides[to].heard.torn(),
            Vec::<(usize, usize)>::new(),
            "client {to} was handed puts of client {from} not whole (index, length)"
        );
        let puts = sides[to].heard.puts();
        let missing: Vec<usize> = expected
            .iter()
            .copied()
            .filter(|index| !puts.contains(index))
            .collect();
        assert_eq!(
            (
                puts.len(),
                missing
                    .iter()
                    .map(|i| SIZES[i % SIZES.len()])
                    .collect::<Vec<_>>()
            ),
            (PUTS, Vec::new()),
            "client {to} was handed {} of client {from}'s {PUTS} puts; the sizes of those it \
             was not (largest {LARGEST})",
            puts.len()
        );
        assert_eq!(
            puts, expected,
            "client {to} was handed client {from}'s puts in order"
        );
    }

    let Ok(mut sides) = Arc::try_unwrap(sides) else {
        panic!("the putters hold no side past their end");
    };
    for side in &mut sides {
        // SAFETY: each handle is let go of once, after every thread that used it ended.
        unsafe {
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut side.subscriber)),
                Z_OK
            );
            let _ = z_close(z_session_loan_mut(&mut side.session), std::ptr::null());
            z_session_drop(z_session_move(&mut side.session));
        }
    }
}
