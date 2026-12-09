// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `transport/link/tx/queue/allocation/mode` and `transport/link/rx/buffer_size` do to the
//! heap of a process two peers of the zenoh-c preset run in, read by the blocks of a link's batch
//! the process takes: when a link makes the batches of its transmit queue, and how many receive
//! buffers it keeps (docs/design/link-buffer-supply.md). zenoh's rules, which the preset keeps:
//! an `init` queue makes one batch for each slot of each priority's queue when its link is made
//! and none after, a `lazy` one makes a lane's batch the first time the lane wants one
//! (`io/zenoh-transport/src/common/pipeline.rs` @
//! `None if self.batch_allocs < self.batch_config.0 => {`), and a link keeps
//! `rx_buffer_size / batch` receive buffers, at least one
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let mut n = rx_buffer_size / mtu;`).
//!
//! The process's allocator counts each block whose size lies in the window of the stated batch:
//! the batch, and the bytes a link keeps beside it in the batch's own block. Both peers run here,
//! the observed one dialling the other, and the other's document is the same in every run, so a
//! difference between two runs is the observed peer's alone. Every reading is a relation, between
//! two runs or two phases of one run, read at a quiet point.

#![cfg(all(feature = "os-host", feature = "peer", target_os = "linux"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t,
    z_moved_publisher_t, z_moved_session_t, z_moved_subscriber_t, z_owned_bytes_t,
    z_owned_closure_sample_t, z_owned_config_t, z_owned_publisher_t, z_owned_session_t,
    z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::z_bytes_copy_from_buf;
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::matching::{z_matching_status_t, z_publisher_get_matching_status};
use wz_capi_c::publisher::{
    z_declare_publisher, z_publisher_loan, z_publisher_put, z_undeclare_publisher,
};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut};
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber, z_undeclare_subscriber};
use wz_host_test_support::free_port;

/// The batch size every document states: neither a power of two nor near one, so no block of
/// another use of the allocator's falls in its window.
const STATED_BATCH: usize = 20_000;

/// The most bytes a link keeps beside a batch in the batch's own block (a stream frame's length).
const FRAMING: usize = 8;

/// How many samples a burst carries.
const BURST: usize = 4_000;

/// zenoh's widest batch, the unit the receive documents state `rx/buffer_size` in.
const WIDEST_BATCH: usize = 65_535;

/// The receive documents' `rx/buffer_size`, in widest batches: the smaller, and three times it.
const FEW_BUFFERS: usize = 2;
const MANY_BUFFERS: usize = 6;

/// The `data` queue the wider `init` document states, against zenoh's default of 2.
const WIDE_DATA_QUEUE: i64 = 6;

/// Whether the allocator counts the blocks it makes.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The blocks of the window made since the count was armed.
static MADE: AtomicI64 = AtomicI64::new(0);
/// The blocks of the window not yet freed, whenever they were made.
static LIVE: AtomicI64 = AtomicI64::new(0);

/// One test at a time: the counts are the process's.
static SERIAL: Mutex<()> = Mutex::new(());

/// Whether a block of `size` bytes is a batch's.
const fn in_window(size: usize) -> bool {
    size >= STATED_BATCH && size <= STATED_BATCH + FRAMING && !size.is_power_of_two()
}

struct Counting;

// SAFETY: every call is forwarded to the system allocator unchanged; the counts only observe the
// sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        made(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        made(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        freed(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        freed(layout.size());
        made(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn made(size: usize) {
    if in_window(size) {
        LIVE.fetch_add(1, Ordering::SeqCst);
        if ARMED.load(Ordering::SeqCst) {
            MADE.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn freed(size: usize) {
    if in_window(size) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The blocks of the window made since the count was armed, and live beyond those live then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Heap {
    made: i64,
    live: i64,
}

/// One run's heap at each of its phases: its link up, its entities matched, its burst crossed.
#[derive(Debug, Clone, Copy)]
struct Reading {
    open: Heap,
    declared: Heap,
    after: Heap,
}

/// Which end of the burst the observed peer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Puts,
    Receives,
}

/// A peer with scouting off, with `entries` stated over zenoh's default document.
unsafe fn open_with(entries: &[(&str, String)]) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let mut all: Vec<(&str, String)> = vec![
        ("mode", "\"peer\"".to_owned()),
        ("scouting/multicast/enabled", "false".to_owned()),
        ("transport/link/tx/batch_size", STATED_BATCH.to_string()),
    ];
    all.extend(entries.iter().cloned());
    for (key, value) in &all {
        let (key, value) = (
            CString::new(*key).unwrap(),
            CString::new(value.as_str()).unwrap(),
        );
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK,
            "{key:?} takes {value:?}"
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        ),
        Z_OK,
        "the peer opens"
    );
    session
}

unsafe fn close(mut session: z_owned_session_t) {
    let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
    z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// A subscriber on `key` of `session` that counts what it hears into `hits`.
unsafe fn subscribe(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    hits: &Arc<AtomicUsize>,
) -> z_owned_subscriber_t {
    let ctx = Arc::into_raw(hits.clone()) as *mut c_void;
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), Some(drop_hits), ctx);
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(key),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    sub
}

unsafe extern "C" fn drop_hits(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const AtomicUsize));
}

unsafe fn publish(session: &z_owned_session_t, key: &z_view_keyexpr_t) -> z_owned_publisher_t {
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(key),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    publisher
}

/// Wait until `done` holds, at most a minute.
fn wait_for(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what} within a minute");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A quiet point: what the sessions' tasks were doing has settled.
fn quiet() {
    std::thread::sleep(Duration::from_millis(500));
}

/// Put `BURST` samples on `publisher`.
unsafe fn burst(publisher: &z_owned_publisher_t) {
    for at in 0..BURST {
        let body = (at as u64).to_le_bytes();
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, body.as_ptr(), body.len()),
            Z_OK
        );
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(publisher),
                (&mut bytes as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
    }
}

unsafe fn matched(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status) == Z_OK
        && status.matching
}

/// The heap now.
fn heap(live_at_arm: i64) -> Heap {
    Heap {
        made: MADE.load(Ordering::SeqCst),
        live: LIVE.load(Ordering::SeqCst) - live_at_arm,
    }
}

/// Run the observed peer with `document` against a far peer of the same document every run, the
/// observed one putting the burst or hearing it, counting the window from before either opens.
fn observe(role: Role, document: &[(&str, String)]) -> Reading {
    let port = free_port();
    let endpoint = format!("[\"tcp/127.0.0.1:{port}\"]");
    let text = CString::new("supply/data").unwrap();
    // SAFETY: a zeroed view is this ABI's gravestone; `text` outlives the view, which is read
    // only in this function.
    let key = unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
        view
    };
    let hits = Arc::new(AtomicUsize::new(0));
    MADE.store(0, Ordering::SeqCst);
    let live_at_arm = LIVE.load(Ordering::SeqCst);
    ARMED.store(true, Ordering::SeqCst);
    // SAFETY: fresh configs, sessions and entities, each undeclared or closed once, below; the
    // closure's context is let go of by its drop.
    let reading = unsafe {
        let far = open_with(&[
            (
                "transport/link/tx/queue/allocation/mode",
                "\"init\"".to_owned(),
            ),
            ("listen/endpoints", endpoint.clone()),
        ]);
        let mut entries = document.to_vec();
        entries.push(("connect/endpoints", endpoint));
        let near = open_with(&entries);
        quiet();
        let open = heap(live_at_arm);
        let (from, to) = match role {
            Role::Puts => (&near, &far),
            Role::Receives => (&far, &near),
        };
        let mut sub = subscribe(to, &key, &hits);
        let mut publisher = publish(from, &key);
        wait_for("the publisher matches", || matched(&publisher));
        quiet();
        let declared = heap(live_at_arm);
        burst(&publisher);
        wait_for("the burst crosses whole", || {
            hits.load(Ordering::SeqCst) == BURST
        });
        quiet();
        let after = heap(live_at_arm);
        let _ = z_undeclare_publisher(
            (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
        );
        let _ = z_undeclare_subscriber(
            (&mut sub as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
        );
        close(near);
        close(far);
        Reading {
            open,
            declared,
            after,
        }
    };
    ARMED.store(false, Ordering::SeqCst);
    reading
}

/// An allocation document of `mode`, with `data` queue slots where stated.
fn allocation_document(mode: &str, data: Option<i64>) -> Vec<(&'static str, String)> {
    let mut document = vec![(
        "transport/link/tx/queue/allocation/mode",
        format!("\"{mode}\""),
    )];
    if let Some(data) = data {
        document.push(("transport/link/tx/queue/size/data", data.to_string()));
    }
    document
}

/// A session whose `transport/link/tx/queue/allocation/mode` is `init` makes its queue's batches
/// when its link is made, one for each slot of each priority's queue, and none after; one whose
/// mode is `lazy` makes fewer by then and a batch when the burst first wants its lane. Turned red
/// by a build whose links take their batches of the session's arena (the zenoh-c preset without
/// `wz-capi-coop/link-pipeline`), by a queue that makes no batch for a slot of its size
/// (`TxLanes::shape`), or by an `init` queue that makes one on traffic (`Book::free_for`).
#[test]
fn an_init_queue_makes_its_batches_at_the_open_and_a_lazy_one_on_traffic() {
    let _serial = SERIAL.lock().unwrap_or_else(|held| held.into_inner());
    let init = observe(Role::Puts, &allocation_document("init", None));
    let wide = observe(
        Role::Puts,
        &allocation_document("init", Some(WIDE_DATA_QUEUE)),
    );
    let lazy = observe(Role::Puts, &allocation_document("lazy", None));
    let readings = format!("init {init:?}\nwide {wide:?}\nlazy {lazy:?}");
    assert_eq!(
        wide.open.made - init.open.made,
        WIDE_DATA_QUEUE - 2,
        "a data queue four slots wider makes four more batches at the open:\n{readings}"
    );
    assert!(
        init.open.made > lazy.open.made,
        "an init queue has made more batches by the open than a lazy one:\n{readings}"
    );
    assert_eq!(
        init.after.made, init.open.made,
        "an init queue makes no batch after its open:\n{readings}"
    );
    assert!(
        lazy.after.made > lazy.declared.made,
        "a lazy queue makes a batch when the burst first wants its lane:\n{readings}"
    );
}

/// A session whose `transport/link/rx/buffer_size` is larger keeps more receive buffers on its
/// link, from its open and through a burst it hears: `rx_buffer_size / batch` of each size, so
/// three times the smaller size keeps 13 more of a batch of 20,000 bytes. Turned red by a build
/// whose links read into a buffer of the session's arena (the zenoh-c preset without
/// `wz-capi-coop/link-pipeline`), by a pool sized by another divisor than the negotiated batch
/// (`LinkRxConf::pool_shape`), or by a pool a link lets go of after a burst.
#[test]
fn a_larger_rx_buffer_size_keeps_more_receive_buffers() {
    let _serial = SERIAL.lock().unwrap_or_else(|held| held.into_inner());
    let document = |batches: usize| {
        let mut document = allocation_document("init", None);
        document.push((
            "transport/link/rx/buffer_size",
            (batches * WIDEST_BATCH).to_string(),
        ));
        document
    };
    let few = observe(Role::Receives, &document(FEW_BUFFERS));
    let many = observe(Role::Receives, &document(MANY_BUFFERS));
    let kept = |batches: usize| ((batches * WIDEST_BATCH) / STATED_BATCH).max(1) as i64;
    let more = kept(MANY_BUFFERS) - kept(FEW_BUFFERS);
    let readings = format!("few {few:?}\nmany {many:?}");
    assert_eq!(more, 13, "CONTROL: zenoh's arithmetic");
    assert_eq!(
        many.open.live - few.open.live,
        more,
        "kept at the open:\n{readings}"
    );
    assert_eq!(
        many.after.live - few.after.live,
        more,
        "kept through the burst:\n{readings}"
    );
}
