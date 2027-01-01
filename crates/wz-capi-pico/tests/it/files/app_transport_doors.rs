// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The doors of a transport the program supplies (`zext_transport_*`), driven as a C program
//! drives them: two sessions in one process, one listening and one dialling, joined by an
//! in-memory transport this test implements and nothing else. No socket is opened.
//!
//! The test's transport hands every byte one side sends to the other side's
//! `zext_transport_received`, from inside `send`, and injects the answers a stack under load
//! gives: some sends take half of what they are offered, some would block and are reported
//! writable from another thread a moment later. The sessions see none of it: the handshake
//! completes, a put reaches the subscriber, the sequence arrives whole and in order, a query gets
//! its reply. Cutting the pipe closes both ends, and the dialling session (pico re-opens a lost
//! client session by default) dials again over the transport and is served again.
//!
//! Every test runs under the model checker (`wz_host_sync::model`): the sessions' read tasks, the
//! program's own threads that report a link a moment later and the test's thread are the model's,
//! and so is the clock every wait here reads, which moves only when every thread waits. A wait is
//! a span of the model's time, the same in every run on every host, and an interleaving that
//! breaks a session is a run of the search that fails, with the choices that led to it. The
//! sessions' scenarios are searched by runs that PCT's priorities draw from one seed; the
//! scenarios whose subject is the threads around one door, under every schedule with at most two
//! preemptions.
//!
//! A build of one thread (`single-thread`) has neither the read tasks that answer a dial here while
//! `z_open` waits for them nor a thread for the program's transport to tell from. The sessions of a
//! pair are stepped in turn there, over a stream and over datagrams, by
//! `drive_mode::one_thread_world_tests`.

#![cfg(feature = "link-tcp")]
#![cfg(feature = "link-udp")]
#![cfg(all(
    feature = "app-transport",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "multi-thread",
    feature = "model"
))]

use core::time::Duration;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_host_sync::model::{self, Sampled, Search};
use wz_host_sync::Thread;
use wz_host_test_support::program_storage::ProgramStorage;

#[cfg(feature = "multicast-transport")]
use crate::group_peers::{members, pico_join};
use crate::program_transports::ProgramTransports;
use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_datagram_meta_t, zext_internal_transport_check,
    zext_link_kind_t, zext_link_result_t, zext_link_t, zext_loaned_transport_t,
    zext_owned_transport_t, zext_transport_accepted, zext_transport_closed, zext_transport_event,
    zext_transport_loan, zext_transport_new_in, zext_transport_received,
    zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_DATAGRAM,
    ZEXT_LINK_DATAGRAM_LISTEN, ZEXT_LINK_EVENT_CONNECTED, ZEXT_LINK_EVENT_WRITABLE,
    ZEXT_LINK_GROUP, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL, ZEXT_LINK_STREAM_LISTEN,
    ZEXT_LINK_WOULD_BLOCK,
};
#[cfg(feature = "app-transport-lend")]
use wz_capi_pico::receive_place::{
    zext_receive_place_t, zext_transport_receive_commit, zext_transport_receive_lend,
};
use wz_capi_pico::result::{
    ZEXT_ERR_LINK_UNKNOWN, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_query,
    z_closure_query_move, z_closure_reply, z_closure_reply_move, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_drop, z_config_loan_mut, z_config_move,
    z_declare_queryable, z_declare_subscriber, z_get, z_get_options_default, z_get_options_t,
    z_loaned_bytes_t, z_loaned_query_t, z_loaned_reply_t, z_loaned_sample_t, z_open,
    z_owned_config_t, z_owned_queryable_t, z_owned_session_t, z_owned_slice_t,
    z_owned_subscriber_t, z_put, z_query_keyexpr, z_query_reply, z_queryable_move,
    z_queryable_options_default, z_queryable_options_t, z_reply_is_ok, z_reply_ok,
    z_sample_payload, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_subscriber_move,
    z_undeclare_queryable, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_ERR_NULL, Z_OK,
};

/// The search of a scenario of sessions: runs drawn by PCT's priorities from one seed, each the
/// same on every host. Every timer of every read task fires in such a run, so even the schedules
/// without a preemption are more than a bounded walk can make.
const SESSIONS: Search = Search {
    preemptions: 0,
    runs: model::RUNS,
    stuck: model::STUCK,
    bounded: false,
    sampled: Some(Sampled {
        seed: 0xa77a_d002,
        runs: 40,
        depth: 3,
    }),
};

/// The search of a scenario whose subject is the threads around one door of the transport: every
/// schedule that switches away from a thread that could go on at most twice.
const DOORS: Search = Search {
    preemptions: 2,
    runs: model::RUNS,
    stuck: model::STUCK,
    bounded: true,
    sampled: None,
};

/// The locators the sessions name. Synthetic: no socket is opened for any.
const LISTEN: &str = "tcp/192.0.2.100:7447";
const ACCEPTED_REMOTE: &str = "tcp/192.0.2.200:41000";
const DATAGRAM_LISTEN: &str = "udp/192.0.2.100:7447";
const DATAGRAM_REMOTE: &str = "udp/192.0.2.200:41000";
const GROUP: &str = "udp/239.1.2.3:7447#iface=lan7";

/// The address each member of a group sends from, which the other is told with each datagram.
fn member_source(side: Side) -> &'static CStr {
    match side {
        Side::Listening => c"udp/192.0.2.1:7447",
        Side::Dialling => c"udp/192.0.2.2:7447",
    }
}

/// What a program that knows only where a datagram came from states of it.
fn datagram_from(source: &CStr) -> zext_datagram_meta_t {
    zext_datagram_meta_t {
        struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
        source: source.as_ptr(),
        destination: core::ptr::null(),
        iface: core::ptr::null(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    Listening,
    Dialling,
}

impl Side {
    fn index(self) -> usize {
        match self {
            Side::Listening => 0,
            Side::Dialling => 1,
        }
    }

    fn other(self) -> Self {
        match self {
            Side::Listening => Side::Dialling,
            Side::Dialling => Side::Listening,
        }
    }
}

/// The in-memory pipe between the two transports, and what it saw.
#[derive(Default)]
struct Pipe {
    /// Each side's owned transport, by `Side::index`.
    transports: ProgramTransports,
    /// The listening side's listener link.
    listener: AtomicU64,
    /// Each open link and the link at the other end of it.
    peers: Mutex<HashMap<(Side, u64), u64>>,
    dials: AtomicUsize,
    dialler_sends: AtomicUsize,
    partials: AtomicUsize,
    blocks: AtomicUsize,
    closes: AtomicUsize,
    drops: AtomicUsize,
    /// A send that found its pair gone.
    orphan_sends: AtomicUsize,
    /// Set while a test cuts a pair and then tells each end how it went: a send that finds its
    /// pair gone would block meanwhile, as a stack's does that has not heard its peer went, so no
    /// send's answer ends a link before the test has said how it ended.
    holding: AtomicBool,
    /// Set while the pipe refuses new dials.
    refusing: AtomicBool,
    /// Whether the dialling side's stream sends are answered partly and with would-blocks.
    faults: AtomicBool,
    /// The links that carry datagrams, which are handed over whole with their source.
    datagrams: Mutex<HashSet<(Side, u64)>>,
    /// Each side's group link, when it joined one.
    groups: Mutex<HashMap<Side, u64>>,
    /// How many times the transport told a side a link was read down.
    drained: AtomicUsize,
    /// What a side's transport answered each hand-over it did not take (`zext_transport_received`).
    refusals: Mutex<Vec<ZResult>>,
    /// The threads that tell a transport of a link a moment after the call that began it (a dial
    /// up, a stream writable again), which reach the transport through its slot.
    later_threads: Mutex<Vec<Thread>>,
    /// The places a stream's bytes are received into, where the pipe's stack receives so.
    #[cfg(feature = "app-transport-lend")]
    lent: lent::Places,
}

impl Pipe {
    /// Run `f` with a loan of `side`'s transport, counted inside it until `f` returns: a null
    /// loan, which every call refuses by name, once the program dropped it.
    fn through<R>(&self, side: Side, f: impl FnOnce(*const zext_loaned_transport_t) -> R) -> R {
        self.transports.call(side.index(), f)
    }

    /// Run `tell` on a thread of its own a moment from now, as a program's own thread reports a
    /// link's state after the call that asked has answered.
    fn later(self: &Arc<Self>, tell: impl FnOnce(&Pipe) + Send + 'static) {
        let pipe = Arc::clone(self);
        let tell: Box<dyn FnOnce(&Pipe) + Send> = Box::new(tell);
        let thread = wz_host_sync::spawn_fn(move || {
            wz_host_sync::sleep_ms(2);
            tell(&pipe);
        })
        .expect("a thread of the program's");
        self.later_threads.lock().unwrap().push(thread);
    }

    /// Wait for every thread [`Self::later`] started, so that what they told is told before a
    /// transport goes. An event such a thread tells can make the session send again, and that
    /// send can start another thread, so the set is taken until it stays empty.
    fn settle(&self) {
        loop {
            let threads = std::mem::take(&mut *self.later_threads.lock().unwrap());
            if threads.is_empty() {
                return;
            }
            for thread in threads {
                thread.join();
            }
        }
    }

    fn peer_of(&self, side: Side, link: u64) -> Option<u64> {
        self.peers.lock().unwrap().get(&(side, link)).copied()
    }

    /// Whether `code`, what a side's transport answered a hand-over, is `Z_OK`; any other answer
    /// is kept for the message of a failure ([`Self::summary`]).
    fn took(&self, code: ZResult) -> bool {
        if code != Z_OK {
            self.refusals.lock().unwrap().push(code);
        }
        code == Z_OK
    }

    /// What the pipe saw, for the message of a failure: a link lost and dialled again, or bytes
    /// a side refused, is what turns a sequence short or a get unanswered.
    fn summary(&self) -> String {
        format!(
            "the pipe saw {} dials, {} closes, {} sends with no pair, {} partial sends, \
             {} would-blocks, {} drained calls, refused hand-overs {:?}",
            self.dials.load(Ordering::SeqCst),
            self.closes.load(Ordering::SeqCst),
            self.orphan_sends.load(Ordering::SeqCst),
            self.partials.load(Ordering::SeqCst),
            self.blocks.load(Ordering::SeqCst),
            self.drained.load(Ordering::SeqCst),
            self.refusals.lock().unwrap().as_slice(),
        )
    }
}

struct SideCtx {
    pipe: Arc<Pipe>,
    side: Side,
    /// Where the side's transport lies, given back with this in the transport's `drop`.
    _place: ProgramStorage,
}

unsafe fn ctx<'a>(context: *mut c_void) -> &'a SideCtx {
    &*(context as *const SideCtx)
}

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    let locator = CStr::from_ptr(locator).to_str().unwrap_or("");
    match (ctx.side, kind) {
        (Side::Listening, ZEXT_LINK_STREAM_LISTEN) if locator == LISTEN => {
            pipe.listener.store(link, Ordering::SeqCst);
            ZEXT_LINK_OK
        }
        (Side::Listening, ZEXT_LINK_DATAGRAM_LISTEN) if locator == DATAGRAM_LISTEN => {
            pipe.listener.store(link, Ordering::SeqCst);
            ZEXT_LINK_OK
        }
        // Each member joins the group; the pipe hands a member's datagrams to the other.
        (side, ZEXT_LINK_GROUP) if locator == GROUP => {
            pipe.groups.lock().unwrap().insert(side, link);
            pipe.datagrams.lock().unwrap().insert((side, link));
            ZEXT_LINK_OK
        }
        (Side::Dialling, ZEXT_LINK_STREAM_DIAL) if locator == LISTEN => {
            if pipe.refusing.load(Ordering::SeqCst) {
                return ZEXT_LINK_CLOSED;
            }
            if !accept_and_pair(pipe, link, ACCEPTED_REMOTE, false) {
                return ZEXT_LINK_CLOSED;
            }
            // Reported up from the program's own thread, after open has answered.
            pipe.later(move |pipe| {
                let _ = pipe.through(Side::Dialling, |transport| {
                    zext_transport_event(transport, link, ZEXT_LINK_EVENT_CONNECTED)
                });
            });
            ZEXT_LINK_WOULD_BLOCK
        }
        // A datagram link is up at once: there is no connection to make.
        (Side::Dialling, ZEXT_LINK_DATAGRAM) if locator == DATAGRAM_LISTEN => {
            if accept_and_pair(pipe, link, DATAGRAM_REMOTE, true) {
                ZEXT_LINK_OK
            } else {
                ZEXT_LINK_CLOSED
            }
        }
        _ => ZEXT_LINK_CLOSED,
    }
}

/// The listening program accepts the dialled `link` on its listener, under `remote`, and the two
/// links are paired before the dial is answered, so neither side sends into nothing.
unsafe fn accept_and_pair(pipe: &Arc<Pipe>, link: u64, remote: &str, datagram: bool) -> bool {
    pipe.dials.fetch_add(1, Ordering::SeqCst);
    let mut accepted: zext_link_t = 0;
    let listener = pipe.listener.load(Ordering::SeqCst);
    let remote = CString::new(remote).unwrap();
    if pipe.through(Side::Listening, |transport| {
        zext_transport_accepted(transport, listener, remote.as_ptr(), &mut accepted)
    }) != Z_OK
    {
        return false;
    }
    if datagram {
        let mut datagrams = pipe.datagrams.lock().unwrap();
        datagrams.insert((Side::Dialling, link));
        datagrams.insert((Side::Listening, accepted));
    }
    let mut peers = pipe.peers.lock().unwrap();
    peers.insert((Side::Dialling, link), accepted);
    peers.insert((Side::Listening, accepted), link);
    true
}

unsafe extern "C" fn on_send(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    // A group member's datagram goes to the other member, with this member's address.
    let member = {
        let groups = pipe.groups.lock().unwrap();
        (groups.get(&ctx.side) == Some(&link)).then(|| groups.get(&ctx.side.other()).copied())
    };
    if let Some(other) = member {
        if let Some(other) = other {
            let meta = datagram_from(member_source(ctx.side));
            pipe.took(pipe.through(ctx.side.other(), |transport| {
                zext_transport_received(transport, other, data, len, &meta)
            }));
        }
        *written = len;
        return ZEXT_LINK_OK;
    }
    let Some(peer) = pipe.peer_of(ctx.side, link) else {
        pipe.orphan_sends.fetch_add(1, Ordering::SeqCst);
        if pipe.holding.load(Ordering::SeqCst) {
            return ZEXT_LINK_WOULD_BLOCK;
        }
        return ZEXT_LINK_CLOSED;
    };
    // A datagram is handed over whole, with the address the other side knows this one by.
    if pipe.datagrams.lock().unwrap().contains(&(ctx.side, link)) {
        let source = match ctx.side {
            Side::Dialling => CString::new(DATAGRAM_REMOTE).unwrap(),
            Side::Listening => CString::new(DATAGRAM_LISTEN).unwrap(),
        };
        let meta = datagram_from(&source);
        if !pipe.took(pipe.through(ctx.side.other(), |transport| {
            zext_transport_received(transport, peer, data, len, &meta)
        })) {
            return ZEXT_LINK_CLOSED;
        }
        *written = len;
        return ZEXT_LINK_OK;
    }
    let mut take = len;
    if ctx.side == Side::Dialling && pipe.faults.load(Ordering::SeqCst) {
        let n = pipe.dialler_sends.fetch_add(1, Ordering::SeqCst);
        if n % 7 == 3 {
            pipe.blocks.fetch_add(1, Ordering::SeqCst);
            pipe.later(move |pipe| {
                let _ = pipe.through(Side::Dialling, |transport| {
                    zext_transport_event(transport, link, ZEXT_LINK_EVENT_WRITABLE)
                });
            });
            return ZEXT_LINK_WOULD_BLOCK;
        }
        if n % 5 == 1 && len > 1 {
            pipe.partials.fetch_add(1, Ordering::SeqCst);
            take = len / 2;
        }
    }
    let bytes = std::slice::from_raw_parts(data, take);
    #[cfg(feature = "app-transport-lend")]
    if pipe.lent.lending() {
        return match pipe.receive_into_a_place(ctx.side.other(), peer, bytes) {
            Ok(taken) => {
                *written = taken;
                ZEXT_LINK_OK
            }
            Err(answer) => answer,
        };
    }
    if !pipe.took(pipe.through(ctx.side.other(), |transport| {
        zext_transport_received(
            transport,
            peer,
            bytes.as_ptr(),
            bytes.len(),
            std::ptr::null(),
        )
    })) {
        return ZEXT_LINK_CLOSED;
    }
    *written = take;
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(context: *mut c_void, link: zext_link_t) {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    pipe.closes.fetch_add(1, Ordering::SeqCst);
    #[cfg(feature = "app-transport-lend")]
    pipe.lent.closed(ctx.side, link);
    // A member that closes its group link has left the group.
    {
        let mut groups = pipe.groups.lock().unwrap();
        if groups.get(&ctx.side) == Some(&link) {
            groups.remove(&ctx.side);
        }
    }
    let peer = {
        let mut peers = pipe.peers.lock().unwrap();
        let peer = peers.remove(&(ctx.side, link));
        if let Some(peer) = peer {
            peers.remove(&(ctx.side.other(), peer));
        }
        peer
    };
    // The other end hears the close, from inside this close.
    if let Some(peer) = peer {
        let _ = pipe.through(ctx.side.other(), |transport| {
            zext_transport_closed(transport, peer, core::ptr::null())
        });
        // No close of a link whose end the program told need come, so its place goes back here.
        #[cfg(feature = "app-transport-lend")]
        pipe.lent.closed(ctx.side.other(), peer);
    }
}

unsafe extern "C" fn on_drained(context: *mut c_void, link: zext_link_t) {
    let ctx = ctx(context);
    ctx.pipe.drained.fetch_add(1, Ordering::SeqCst);
    // The end that found no place to receive into sends again.
    if let Some(peer) = ctx.pipe.peer_of(ctx.side, link) {
        let _ = ctx.pipe.through(ctx.side.other(), |transport| {
            zext_transport_event(transport, peer, ZEXT_LINK_EVENT_WRITABLE)
        });
    }
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    let ctx = Box::from_raw(context as *mut SideCtx);
    ctx.pipe.drops.fetch_add(1, Ordering::SeqCst);
}

/// A transport of `side` over the pipe, owned at a stable address.
fn make_transport(pipe: &Arc<Pipe>, side: Side) -> *mut zext_owned_transport_t {
    let place = ProgramStorage::of(zext_transport_storage_size);
    let storage = (place.at(), place.bytes());
    let context = Box::into_raw(Box::new(SideCtx {
        pipe: Arc::clone(pipe),
        side,
        _place: place,
    })) as *mut c_void;
    let calls = zext_transport_t {
        struct_size: core::mem::size_of::<zext_transport_t>(),
        context,
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: Some(on_drained),
        drop: Some(on_drop),
        datagram_facts: 0,
        reserved: [0; core::mem::size_of::<usize>() - 4],
    };
    let owned = pipe.transports.make(side.index(), &calls, storage);
    assert!(unsafe { zext_internal_transport_check(owned) });
    owned
}

/// Release the program's reference to `side`'s transport and free its slot, once the program's
/// threads have ended and no call is inside the transport (`ProgramTransports::drop_transport`).
fn drop_transport(pipe: &Pipe, side: Side) {
    pipe.settle();
    assert!(
        pipe.transports.drop_transport(side.index()),
        "the {side:?} transport was made and is dropped once"
    );
}

/// A config with `key` set to `locator`, carrying `transport`.
fn config_over(key: u8, locator: &str, transport: *mut zext_owned_transport_t) -> z_owned_config_t {
    let locator = CString::new(locator).unwrap();
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, locator.as_ptr()),
            Z_OK
        );
        assert_eq!(
            zext_config_set_transport(z_config_loan_mut(&mut cfg), zext_transport_loan(transport)),
            Z_OK
        );
        cfg
    }
}

/// `duration` in nanoseconds, the unit of the model's clock (`model::now_ns`).
fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

/// Wait until `done`, for at most `within` of the model's time.
fn wait_until(what: &str, within: Duration, done: impl Fn() -> bool) {
    wait_until_told(what, within, done, || None);
}

/// [`wait_until`], whose failure also says what `detail` reads at the deadline.
fn wait_until_told(
    what: &str,
    within: Duration,
    done: impl Fn() -> bool,
    detail: impl Fn() -> Option<String>,
) {
    let deadline = model::now_ns().saturating_add(nanos(within));
    while !done() {
        if model::now_ns() >= deadline {
            match detail() {
                Some(detail) => panic!("timed out waiting for {what}: {detail}"),
                None => panic!("timed out waiting for {what}"),
            }
        }
        wz_host_sync::sleep_ms(10);
    }
}

/// A gate one thread opens and others wait at, on the host's lock and condition variable through
/// `wz-host-sync`, so a run of the model checker sees a thread at the gate as waiting.
struct Gate {
    open: wz_host_sync::Mutex<bool>,
    opened: wz_host_sync::Condvar,
}

impl Gate {
    fn new() -> Self {
        Self {
            open: wz_host_sync::Mutex::new(false),
            opened: wz_host_sync::Condvar::new(),
        }
    }

    fn open(&self) {
        *self.open.lock() = true;
        self.opened.notify_all();
    }

    fn wait(&self) {
        let mut open = self.open.lock();
        while !*open {
            open = self.opened.wait(open);
        }
    }
}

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

/// What the listening side's subscriber was handed, in order.
#[derive(Default)]
struct Heard {
    payloads: Mutex<Vec<Vec<u8>>>,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*(context as *const Heard);
    let payload = bytes_of(z_sample_payload(sample));
    heard.payloads.lock().unwrap().push(payload);
}

unsafe extern "C" fn on_sample_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const Heard));
}

/// What a queryable whose closure carries it was asked, and each call of its answer that did not
/// answer `Z_OK`, by the call's name: a reply that never left is told apart from a query that never
/// came.
#[derive(Default)]
struct Served {
    asked: AtomicUsize,
    failures: Mutex<Vec<(&'static str, ZResult)>>,
}

/// Answer the query with one reply. The context is null or a `Served` it records into.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let served = (context as *const Served).as_ref();
    if let Some(served) = served {
        served.asked.fetch_add(1, Ordering::SeqCst);
    }
    let failed = |call: &'static str, code: ZResult| {
        if let Some(served) = served {
            served.failures.lock().unwrap().push((call, code));
        }
    };
    let mut payload = std::mem::zeroed();
    let code = z_bytes_copy_from_str(&mut payload, c"answer-over-the-pipe".as_ptr());
    if code != Z_OK {
        failed("z_bytes_copy_from_str", code);
        return;
    }
    let code = z_query_reply(
        query,
        z_query_keyexpr(query),
        z_bytes_move(&mut payload),
        std::ptr::null(),
    );
    if code != Z_OK {
        failed("z_query_reply", code);
    }
}

unsafe extern "C" fn on_query_drop(context: *mut c_void) {
    if !context.is_null() {
        drop(Arc::from_raw(context as *const Served));
    }
}

#[derive(Default)]
struct Replies {
    payloads: Mutex<Vec<Vec<u8>>>,
    /// The replies that were not ok.
    errors: AtomicUsize,
    done: AtomicBool,
    /// When the get's closure was dropped, which is the get's end, on the model's clock in
    /// nanoseconds; written before `done`.
    ended_at: Mutex<Option<u64>>,
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let replies = &*(context as *const Replies);
    if z_reply_is_ok(reply) {
        let payload = bytes_of(z_sample_payload(z_reply_ok(reply)));
        replies.payloads.lock().unwrap().push(payload);
    } else {
        replies.errors.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_reply_drop(context: *mut c_void) {
    let replies = Arc::from_raw(context as *const Replies);
    *replies.ended_at.lock().unwrap() = Some(model::now_ns());
    replies.done.store(true, Ordering::SeqCst);
}

/// Put `payload` on `key` of `session`: what `z_put` answered.
unsafe fn put(session: &z_owned_session_t, key: &CStr, payload: &str) -> ZResult {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let text = CString::new(payload).unwrap();
    let mut bytes = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, text.as_ptr()), Z_OK);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    )
}

/// Put `probe` on `key` until the subscriber has heard one, as the declaration of a subscriber
/// takes a moment to reach the putting session. A put refused meanwhile (a link not up yet, or
/// lost and dialled again) is put again, and the count of those is told if none ever arrives.
unsafe fn converge(session: &z_owned_session_t, key: &CStr, heard: &Heard, probe: &str) {
    let deadline = model::now_ns().saturating_add(nanos(Duration::from_secs(15)));
    let (mut refused, mut last) = (0usize, Z_OK);
    loop {
        let code = put(session, key, probe);
        if code != Z_OK {
            refused += 1;
            last = code;
        }
        wz_host_sync::sleep_ms(20);
        if heard
            .payloads
            .lock()
            .unwrap()
            .iter()
            .any(|payload| payload == probe.as_bytes())
        {
            return;
        }
        assert!(
            model::now_ns() < deadline,
            "the probe {probe:?} never arrived; z_put refused {refused} of its puts, the last with {last}"
        );
    }
}

#[test]
fn two_sessions_joined_by_the_programs_transport_carry_a_put_a_sequence_and_a_query() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        let pipe = Arc::new(Pipe::default());
        pipe.faults.store(true, Ordering::SeqCst);
        let listening = make_transport(&pipe, Side::Listening);
        let dialling = make_transport(&pipe, Side::Dialling);

        unsafe {
            // The listening session: its open is its listener's, which the program answers up.
            let mut listener: z_owned_session_t = std::mem::zeroed();
            let mut cfg = config_over(Z_CONFIG_LISTEN_KEY, LISTEN, listening);
            assert_eq!(
                z_open(&mut listener, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK
            );
            assert_ne!(
                pipe.listener.load(Ordering::SeqCst),
                0,
                "the listener was opened"
            );

            let heard = Arc::new(Heard::default());
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(on_sample),
                    Some(on_sample_drop),
                    Arc::into_raw(Arc::clone(&heard)) as *mut c_void,
                ),
                Z_OK
            );
            let mut sub_ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut sub_ke, c"demo/pipe/**".as_ptr()),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&listener),
                    &mut subscriber,
                    z_view_keyexpr_loan(&sub_ke),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );

            let served = Arc::new(Served::default());
            let mut query_closure = std::mem::zeroed();
            assert_eq!(
                z_closure_query(
                    &mut query_closure,
                    Some(on_query),
                    Some(on_query_drop),
                    Arc::into_raw(Arc::clone(&served)) as *mut c_void,
                ),
                Z_OK
            );
            let mut qbl_ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut qbl_ke, c"demo/ask".as_ptr()),
                Z_OK
            );
            let mut opts: z_queryable_options_t = std::mem::zeroed();
            z_queryable_options_default(&mut opts);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&qbl_ke),
                    z_closure_query_move(&mut query_closure),
                    &opts,
                ),
                Z_OK
            );

            // The dialling session: z_open runs the whole handshake over the pipe, through the
            // partial sends and the would-blocks the pipe injects from the first byte on.
            let mut dialler: z_owned_session_t = std::mem::zeroed();
            let mut cfg = config_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling);
            assert_eq!(
                z_open(&mut dialler, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "the dial over the program's transport opens"
            );
            assert_eq!(pipe.dials.load(Ordering::SeqCst), 1);

            // A put reaches the subscriber.
            converge(&dialler, c"demo/pipe/probe", &heard, "probe");

            // A sequence arrives whole and in order, through the injected faults.
            heard.payloads.lock().unwrap().clear();
            let sequence: Vec<String> = (0..40).map(|n| format!("seq-{n:03}")).collect();
            for (n, item) in sequence.iter().enumerate() {
                assert_eq!(
                    put(&dialler, c"demo/pipe/seq", item),
                    Z_OK,
                    "z_put of item {n} of the sequence; {}",
                    pipe.summary()
                );
            }
            let arrived = || {
                heard
                    .payloads
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|payload| payload.starts_with(b"seq-"))
                    .count()
            };
            wait_until_told(
                "the whole sequence",
                Duration::from_secs(15),
                || arrived() >= sequence.len(),
                || {
                    Some(format!(
                        "{} of {} items arrived; {}",
                        arrived(),
                        sequence.len(),
                        pipe.summary()
                    ))
                },
            );
            let got: Vec<Vec<u8>> = heard
                .payloads
                .lock()
                .unwrap()
                .iter()
                .filter(|payload| payload.starts_with(b"seq-"))
                .cloned()
                .collect();
            let sent: Vec<Vec<u8>> = sequence
                .iter()
                .map(|item| item.as_bytes().to_vec())
                .collect();
            assert_eq!(got, sent, "every put arrives once, in order");
            assert!(
                pipe.partials.load(Ordering::SeqCst) > 0,
                "partial sends were injected"
            );
            assert!(
                pipe.blocks.load(Ordering::SeqCst) > 0,
                "would-blocks were injected"
            );

            // A query gets its reply.
            let replies = Arc::new(Replies::default());
            let mut reply_closure = std::mem::zeroed();
            assert_eq!(
                z_closure_reply(
                    &mut reply_closure,
                    Some(on_reply),
                    Some(on_reply_drop),
                    Arc::into_raw(Arc::clone(&replies)) as *mut c_void,
                ),
                Z_OK
            );
            let mut get_ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut get_ke, c"demo/ask".as_ptr()),
                Z_OK
            );
            let mut get_opts: z_get_options_t = std::mem::zeroed();
            z_get_options_default(&mut get_opts);
            get_opts.timeout_ms = 5000;
            let asked = model::now_ns();
            assert_eq!(
                z_get(
                    z_session_loan(&dialler),
                    z_view_keyexpr_loan(&get_ke),
                    std::ptr::null(),
                    z_closure_reply_move(&mut reply_closure),
                    &mut get_opts,
                ),
                Z_OK
            );
            wait_until_told(
                "the get to complete",
                Duration::from_secs(10),
                || replies.done.load(Ordering::SeqCst),
                || {
                    Some(format!(
                        "the queryable was asked {} times; {}",
                        served.asked.load(Ordering::SeqCst),
                        pipe.summary()
                    ))
                },
            );
            // A get that ended well before its deadline reached no queryable, or was answered with a
            // Final alone; one that ended at it lost its request or its answer on the way.
            let took = replies
                .ended_at
                .lock()
                .unwrap()
                .expect("the end is stamped before it is told");
            let took = Duration::from_nanos(took.saturating_sub(asked));
            let failures = served.failures.lock().unwrap().clone();
            assert!(
            failures.is_empty(),
            "every call of the queryable's answer returned Z_OK: {failures:?}; the get ended after \
             {took:?}; {}",
            pipe.summary()
        );
            assert_eq!(
                served.asked.load(Ordering::SeqCst),
                1,
                "the query reached the queryable once; the get ended after {took:?}; {}",
                pipe.summary()
            );
            assert_eq!(
                replies.payloads.lock().unwrap().as_slice(),
                [b"answer-over-the-pipe".to_vec()],
                "the query got its one reply; {} error replies; the get ended after {took:?}; {}",
                replies.errors.load(Ordering::SeqCst),
                pipe.summary()
            );

            // Cutting the pipe closes both ends; the dialling session dials again over the
            // transport, and a put reaches the subscriber over the new link.
            let cut: Vec<((Side, u64), u64)> = pipe.peers.lock().unwrap().drain().collect();
            for ((side, link), _) in &cut {
                let _ = pipe.through(*side, |transport| {
                    zext_transport_closed(transport, *link, core::ptr::null())
                });
            }
            wait_until(
                "the dialling session to dial again",
                Duration::from_secs(15),
                || pipe.dials.load(Ordering::SeqCst) >= 2,
            );
            heard.payloads.lock().unwrap().clear();
            converge(&dialler, c"demo/pipe/probe", &heard, "after-the-cut");

            // Teardown. Every link the sessions held is closed on the program, and once the
            // sessions and the program's own references are gone, each transport's drop runs once.
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            z_undeclare_queryable(z_queryable_move(&mut queryable));
            z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
            z_session_drop(z_session_move(&mut dialler));
            z_close(z_session_loan_mut(&mut listener), std::ptr::null());
            z_session_drop(z_session_move(&mut listener));
        }
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        wait_until("both transports to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 2
        });
        assert!(
            pipe.closes.load(Ordering::SeqCst) > 0,
            "the sessions closed their links"
        );
    });
}

#[test]
fn an_open_over_the_transport_refuses_what_it_does_not_carry_by_name() {
    let _program = crate::programs::admit();
    model::check_with(DOORS, || {
        let pipe = Arc::new(Pipe::default());
        let transport = make_transport(&pipe, Side::Dialling);
        for (key, locator, code) in [
            (
                Z_CONFIG_CONNECT_KEY,
                "tls/192.0.2.100:7447",
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
            (
                Z_CONFIG_CONNECT_KEY,
                "serial//dev/ttyQ9",
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
            (
                Z_CONFIG_LISTEN_KEY,
                "quic/192.0.2.100:7447",
                Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            ),
        ] {
            let mut cfg = config_over(key, locator, transport);
            let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
            let rc = unsafe { z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) };
            assert_eq!(rc, code, "{locator}");
        }
        // A config with no locator would scout on the system's sockets.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zext_config_set_transport(
                    z_config_loan_mut(&mut cfg),
                    zext_transport_loan(transport)
                ),
                Z_OK
            );
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                ZEXT_ERR_UNSUPPORTED
            );
        }
        assert_eq!(pipe.dials.load(Ordering::SeqCst), 0, "nothing was opened");
        drop_transport(&pipe, Side::Dialling);
        assert_eq!(
            pipe.drops.load(Ordering::SeqCst),
            1,
            "the last reference ran drop once"
        );
    });
}

#[test]
fn a_dial_the_program_refuses_fails_the_open_and_leaves_no_link() {
    let _program = crate::programs::admit();
    model::check_with(DOORS, || {
        let pipe = Arc::new(Pipe::default());
        pipe.refusing.store(true, Ordering::SeqCst);
        let transport = make_transport(&pipe, Side::Dialling);
        let mut cfg = config_over(Z_CONFIG_CONNECT_KEY, LISTEN, transport);
        let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
        let rc = unsafe { z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) };
        assert!(rc < 0, "a refused dial fails the open: {rc}");
        assert_eq!(
            pipe.closes.load(Ordering::SeqCst),
            0,
            "a refused link is not closed again"
        );
        drop_transport(&pipe, Side::Dialling);
        wait_until("the transport to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 1
        });
    });
}

/// The program drops its transport while one of its own threads is about to tell an event
/// through it: the drop waits for that thread, whose event is refused by name, and a loan taken
/// after the drop is null rather than the freed slot.
#[test]
fn a_transport_the_program_drops_waits_for_the_events_its_threads_still_tell() {
    let _program = crate::programs::admit();
    model::check_with(DOORS, || {
        let pipe = Arc::new(Pipe::default());
        make_transport(&pipe, Side::Dialling);
        let told = Arc::new(Mutex::new(Vec::new()));
        let teller = Arc::clone(&told);
        pipe.later(move |pipe| {
            // A link closed since is refused by name; the event is then moot.
            let code = pipe.through(Side::Dialling, |transport| unsafe {
                zext_transport_event(transport, 42, ZEXT_LINK_EVENT_CONNECTED)
            });
            teller.lock().unwrap().push(code);
        });
        drop_transport(&pipe, Side::Dialling);
        assert_eq!(
            told.lock().unwrap().as_slice(),
            [ZEXT_ERR_LINK_UNKNOWN],
            "the thread told its event before the transport went"
        );
        assert!(
            pipe.later_threads.lock().unwrap().is_empty(),
            "no thread is left"
        );
        assert!(
            pipe.through(Side::Dialling, |transport| transport.is_null()),
            "a dropped transport lends nothing"
        );
        wait_until("the transport to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 1
        });
    });
}

/// A call still inside the transport when the program drops it, as a session's thread is when
/// it tells the other end of a close: the drop takes the transport out at once, so a call that
/// starts meanwhile finds none, and waits for the call inside to end before it frees anything.
#[test]
fn a_transport_drop_waits_for_the_call_still_inside_it() {
    let _program = crate::programs::admit();
    model::check_with(DOORS, || {
        let pipe = Arc::new(Pipe::default());
        make_transport(&pipe, Side::Dialling);
        let (entered, released) = (Arc::new(Gate::new()), Arc::new(Gate::new()));
        let answered = Arc::new(Mutex::new(None));
        let caller = {
            let (pipe, entered, released, answered) = (
                Arc::clone(&pipe),
                Arc::clone(&entered),
                Arc::clone(&released),
                Arc::clone(&answered),
            );
            wz_host_sync::spawn_fn(move || {
                let code = pipe.through(Side::Dialling, |transport| {
                    entered.open();
                    released.wait();
                    unsafe { zext_transport_event(transport, 42, ZEXT_LINK_EVENT_CONNECTED) }
                });
                *answered.lock().unwrap() = Some(code);
            })
            .expect("a thread of the program's")
        };
        entered.wait();
        let dropped = Arc::new(AtomicBool::new(false));
        let dropper = {
            let (pipe, dropped) = (Arc::clone(&pipe), Arc::clone(&dropped));
            wz_host_sync::spawn_fn(move || {
                drop_transport(&pipe, Side::Dialling);
                dropped.store(true, Ordering::SeqCst);
            })
            .expect("a thread of the program's")
        };
        wait_until(
            "the drop to take the transport out",
            Duration::from_secs(10),
            || pipe.through(Side::Dialling, |transport| transport.is_null()),
        );
        // The model's clock moves these 50 ms only once every thread waits: the drop's on the
        // call inside, the caller's at its gate.
        wz_host_sync::sleep_ms(50);
        assert!(
            !dropped.load(Ordering::SeqCst),
            "the drop waits for the call inside the transport"
        );
        assert_eq!(
            pipe.drops.load(Ordering::SeqCst),
            0,
            "nothing was released yet"
        );
        released.open();
        caller.join();
        assert_eq!(
            *answered.lock().unwrap(),
            Some(ZEXT_ERR_LINK_UNKNOWN),
            "the call inside ran on a live transport"
        );
        dropper.join();
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(
            pipe.through(Side::Dialling, |transport| unsafe {
                zext_transport_event(transport, 42, ZEXT_LINK_EVENT_CONNECTED)
            }),
            Z_ERR_NULL,
            "a call after the drop is refused by name"
        );
        wait_until("the transport to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 1
        });
    });
}

#[test]
fn the_programs_calls_are_refused_by_name() {
    let _program = crate::programs::admit();
    model::check_with(DOORS, || {
        let pipe = Arc::new(Pipe::default());
        let transport = make_transport(&pipe, Side::Listening);
        unsafe {
            let loan = zext_transport_loan(transport);
            assert_eq!(
                zext_transport_received(loan, 42, b"x".as_ptr(), 1, std::ptr::null()),
                ZEXT_ERR_LINK_UNKNOWN
            );
            assert_eq!(
                zext_transport_received(loan, 42, std::ptr::null(), 1, std::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(zext_transport_event(loan, 42, 9), Z_EINVAL);
            assert_eq!(
                zext_transport_event(loan, 42, ZEXT_LINK_EVENT_CONNECTED),
                ZEXT_ERR_LINK_UNKNOWN
            );
            let mut out: zext_link_t = 7;
            assert_eq!(
                zext_transport_accepted(loan, 42, c"tcp/192.0.2.1:1".as_ptr(), &mut out),
                ZEXT_ERR_LINK_UNKNOWN
            );
            assert_eq!(out, 0, "no handle on an error");
            assert_eq!(
                zext_transport_accepted(loan, 42, std::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_transport_received(std::ptr::null(), 1, std::ptr::null(), 0, std::ptr::null()),
                Z_ERR_NULL
            );
            // A transport without its required calls is not made.
            let calls = zext_transport_t {
                struct_size: core::mem::size_of::<zext_transport_t>(),
                context: std::ptr::null_mut(),
                open: Some(on_open),
                send: None,
                close: Some(on_close),
                drained: None,
                drop: None,
                datagram_facts: 0,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            };
            let mut owned: zext_owned_transport_t = std::mem::zeroed();
            let storage = ProgramStorage::leaked(zext_transport_storage_size);
            assert_eq!(
                zext_transport_new_in(&mut owned, storage.at(), storage.bytes(), &calls),
                Z_ERR_NULL
            );
            assert!(!zext_internal_transport_check(&owned));
            // A config given the transport holds it past the program's own reference.
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zext_config_set_transport(z_config_loan_mut(&mut cfg), loan),
                Z_OK
            );
            drop_transport(&pipe, Side::Listening);
            assert_eq!(
                pipe.drops.load(Ordering::SeqCst),
                0,
                "the config still holds it"
            );
            z_config_drop(z_config_move(&mut cfg));
            assert_eq!(
                pipe.drops.load(Ordering::SeqCst),
                1,
                "drop ran with the last reference"
            );
        }
    });
}

/// Declare a subscriber on `key` of `session`, which records what it is handed.
unsafe fn subscribe(session: &z_owned_session_t, key: &CStr) -> (Arc<Heard>, z_owned_subscriber_t) {
    let heard = Arc::new(Heard::default());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(on_sample),
            Some(on_sample_drop),
            Arc::into_raw(Arc::clone(&heard)) as *mut c_void,
        ),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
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
    (heard, subscriber)
}

/// Declare a queryable on `key` of `session` that answers every query with one reply.
unsafe fn serve(session: &z_owned_session_t, key: &CStr) -> z_owned_queryable_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(on_query),
            Some(on_query_drop),
            std::ptr::null_mut()
        ),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut opts: z_queryable_options_t = std::mem::zeroed();
    z_queryable_options_default(&mut opts);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(session),
            &mut queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            &opts,
        ),
        Z_OK
    );
    queryable
}

/// Ask `key` of `session` until a reply comes, or the bound runs out: the queryable's declaration
/// takes a moment to reach the asking session. The replies of the get that was answered.
unsafe fn ask(session: &z_owned_session_t, key: &CStr) -> Vec<Vec<u8>> {
    let deadline = model::now_ns().saturating_add(nanos(Duration::from_secs(15)));
    loop {
        let replies = Arc::new(Replies::default());
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_reply),
                Some(on_reply_drop),
                Arc::into_raw(Arc::clone(&replies)) as *mut c_void,
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut opts: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut opts);
        opts.timeout_ms = 1000;
        assert_eq!(
            z_get(
                z_session_loan(session),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                &mut opts,
            ),
            Z_OK
        );
        wait_until("the get to complete", Duration::from_secs(5), || {
            replies.done.load(Ordering::SeqCst)
        });
        let got = replies.payloads.lock().unwrap().clone();
        if !got.is_empty() {
            return got;
        }
        assert!(model::now_ns() < deadline, "no get was ever answered");
        // A get that found no target completed at once; the next is asked after a pause.
        wz_host_sync::sleep_ms(200);
    }
}

unsafe extern "C" fn on_peer(_id: *const wz_capi_pico::zid::z_id_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// Wait until `session` knows a node, as `z_info_peers_zid` and `z_info_routers_zid` list them.
/// A group member knows another only from the other's JOIN,
/// which zenoh-pico sends every `Z_JOIN_INTERVAL` (2500 ms) and not in answer to a new member's
/// own, and a get asked while no peer is known completes at once with no reply
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `if (remaining_finals == 0) {`). A client of a
/// pair knows its node from its open, so this returns at once there.
unsafe fn wait_for_peer(session: &z_owned_session_t) {
    use wz_capi_pico::zid::{
        z_closure_zid, z_closure_zid_move, z_info_peers_zid, z_info_routers_zid,
    };
    let peers = AtomicUsize::new(0);
    wait_until(
        "the asking session to know a peer",
        Duration::from_secs(10),
        || {
            peers.store(0, Ordering::SeqCst);
            for list in [z_info_peers_zid, z_info_routers_zid] {
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_zid(
                        &mut closure,
                        Some(on_peer),
                        None,
                        &peers as *const AtomicUsize as *mut c_void,
                    ),
                    Z_OK
                );
                let _ = list(z_session_loan(session), z_closure_zid_move(&mut closure));
            }
            peers.load(Ordering::SeqCst) > 0
        },
    );
}

/// A session opened on `locator` under `key` over `transport`.
unsafe fn open_over(
    key: u8,
    locator: &str,
    transport: *mut zext_owned_transport_t,
) -> z_owned_session_t {
    let mut session: z_owned_session_t = std::mem::zeroed();
    let mut cfg = config_over(key, locator, transport);
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "{locator} opens over the program's transport"
    );
    session
}

unsafe fn close(mut session: z_owned_session_t) {
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

/// A put and a get between `listener` and `dialler`: the subscriber and the queryable on the
/// listening side, the put and the get from the dialling side.
unsafe fn put_and_get(listener: &z_owned_session_t, dialler: &z_owned_session_t) {
    let (heard, mut subscriber) = subscribe(listener, c"demo/pipe/**");
    let mut queryable = serve(listener, c"demo/ask");
    converge(dialler, c"demo/pipe/probe", &heard, "probe");
    wait_for_peer(dialler);
    assert_eq!(
        ask(dialler, c"demo/ask"),
        [b"answer-over-the-pipe".to_vec()],
        "the query got its one reply"
    );
    z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
    z_undeclare_queryable(z_queryable_move(&mut queryable));
}

/// A client session opens over the program's transport and carries a put and a get, on the
/// engine the build has: the test of a cooperative-engine build as much as of a tokio one.
#[test]
fn a_client_session_opens_over_the_programs_transport_on_the_builds_engine() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        let pipe = Arc::new(Pipe::default());
        let listening = make_transport(&pipe, Side::Listening);
        let dialling = make_transport(&pipe, Side::Dialling);
        unsafe {
            let listener = open_over(Z_CONFIG_LISTEN_KEY, LISTEN, listening);
            let dialler = open_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling);
            assert_eq!(pipe.dials.load(Ordering::SeqCst), 1);
            put_and_get(&listener, &dialler);
            close(dialler);
            close(listener);
        }
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        wait_until("both transports to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 2
        });
    });
}

/// One get of `key` on `session`, which the queryable there answers once: the time from the
/// call to the drop of the get's closure, which is the get's end.
unsafe fn timed_get(session: &z_owned_session_t, key: &CStr) -> Duration {
    let replies = Arc::new(Replies::default());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            Arc::into_raw(Arc::clone(&replies)) as *mut c_void,
        ),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut opts: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut opts);
    opts.timeout_ms = 5000;
    let asked = model::now_ns();
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut opts,
        ),
        Z_OK
    );
    wait_until("the get to end", Duration::from_secs(10), || {
        replies.done.load(Ordering::SeqCst)
    });
    assert_eq!(
        replies.payloads.lock().unwrap().as_slice(),
        [b"answer-over-the-pipe".to_vec()],
        "each get is answered"
    );
    let ended = replies
        .ended_at
        .lock()
        .unwrap()
        .expect("the end is stamped before it is told");
    Duration::from_nanos(ended.saturating_sub(asked))
}

/// A get between two open sessions over the program's transport ends within a few milliseconds of
/// the model's time, on the engine the build has: the request, the reply and the Final are each
/// written by the thread that makes them and wake the read task at the other end at once, as
/// zenoh-pico sends a query's replies and its final from the call that answers it
/// (`vendor/zenoh-pico/src/session/queryable.c` @ `z_result_t _z_trigger_queryables(`). Each of
/// `GETS` gets is timed from the call to the drop of the get's closure on the model's clock, which
/// moves only when every thread waits for a time: no host holds one up, so every get is held to
/// the bound and not a median. A read task that waits for its link with the session held makes the
/// asking thread wait for the session turn after turn, and each get then takes hundreds of
/// milliseconds of that clock.
#[test]
fn a_get_between_two_open_sessions_over_the_programs_transport_ends_at_once() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        const GETS: usize = 5;
        let pipe = Arc::new(Pipe::default());
        let listening = make_transport(&pipe, Side::Listening);
        let dialling = make_transport(&pipe, Side::Dialling);
        unsafe {
            let listener = open_over(Z_CONFIG_LISTEN_KEY, LISTEN, listening);
            let dialler = open_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling);
            let mut queryable = serve(&listener, c"demo/ask");
            wait_for_peer(&dialler);
            // The route made: a get is answered before any is timed.
            assert_eq!(
                ask(&dialler, c"demo/ask"),
                [b"answer-over-the-pipe".to_vec()]
            );
            let took: Vec<Duration> = (0..GETS)
                .map(|_| timed_get(&dialler, c"demo/ask"))
                .collect();
            assert!(
                took.iter().all(|took| *took < Duration::from_millis(20)),
                "every get ends within 20 ms of the model's time: {took:?}"
            );
            z_undeclare_queryable(z_queryable_move(&mut queryable));
            close(dialler);
            close(listener);
        }
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        wait_until("both transports to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 2
        });
    });
}

/// A datagram pair: the listening session listens for datagrams, the program accepts the
/// dialling session's source on it, and each datagram crosses the pipe whole with its source.
/// Both engines carry it: the tokio engine with its udp link, the cooperative one in every build.
#[test]
fn a_datagram_pair_carries_a_put_and_a_get() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        let pipe = Arc::new(Pipe::default());
        let listening = make_transport(&pipe, Side::Listening);
        let dialling = make_transport(&pipe, Side::Dialling);
        unsafe {
            let listener = open_over(Z_CONFIG_LISTEN_KEY, DATAGRAM_LISTEN, listening);
            let dialler = open_over(Z_CONFIG_CONNECT_KEY, DATAGRAM_LISTEN, dialling);
            assert_eq!(pipe.dials.load(Ordering::SeqCst), 1);
            assert_eq!(
                pipe.datagrams.lock().unwrap().len(),
                2,
                "both ends of the pair are datagram links"
            );
            put_and_get(&listener, &dialler);
            close(dialler);
            close(listener);
        }
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        wait_until("both transports to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 2
        });
    });
}

/// A two-member group: each session joins the group over its program's transport, the pipe hands
/// each member's datagrams to the other with the member's address, and a put and a get cross the
/// group. Closing a session leaves the group, which its program hears as the link's close.
#[cfg(feature = "multicast-transport")]
#[test]
fn a_two_member_group_carries_a_put_and_a_get() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        let pipe = Arc::new(Pipe::default());
        let first = make_transport(&pipe, Side::Listening);
        let second = make_transport(&pipe, Side::Dialling);
        unsafe {
            let one = open_over(Z_CONFIG_LISTEN_KEY, GROUP, first);
            let two = open_over(Z_CONFIG_LISTEN_KEY, GROUP, second);
            assert_eq!(pipe.groups.lock().unwrap().len(), 2, "both members joined");
            put_and_get(&one, &two);
            close(two);
            wait_until(
                "the second member to leave",
                Duration::from_secs(10),
                || !pipe.groups.lock().unwrap().contains_key(&Side::Dialling),
            );
            close(one);
        }
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        wait_until("both transports to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 2
        });
    });
}

/// The members `session`, which joined the group over `pipe`'s listening side, knows once the
/// program has handed it zenoh-pico's Join of each of `joins` (a peer's zid, the batch its build
/// states and the address it sends from), on one link and in that order, and the last of them is
/// a member: the Joins are read in the order they arrive, so the earlier ones were judged by then.
/// Each Join states the sequence number resolution the session's does.
#[cfg(feature = "multicast-transport")]
unsafe fn members_after_joins(
    pipe: &Pipe,
    session: &z_owned_session_t,
    joins: &[([u8; 16], u16, &CStr)],
) -> Vec<Vec<u8>> {
    let sn_res = wz_session_core::policy::SessionPolicy::from_build().sn_resolution() as u8;
    let link = *pipe
        .groups
        .lock()
        .unwrap()
        .get(&Side::Listening)
        .expect("the session joined the group");
    for &(zid, batch, source) in joins {
        let join = pico_join(zid, batch, sn_res);
        let meta = datagram_from(source);
        assert_eq!(
            pipe.through(Side::Listening, |transport| {
                zext_transport_received(transport, link, join.as_ptr(), join.len(), &meta)
            }),
            Z_OK,
            "the transport takes the Join of a peer built at {batch}"
        );
    }
    wait_until(
        "the last peer handed to be a member",
        Duration::from_secs(10),
        || !members(session).is_empty(),
    );
    members(session)
}

/// The peers of a group test: the one whose Join is refused and the one whose Join is admitted,
/// each from an address of its own.
#[cfg(feature = "multicast-transport")]
const REFUSED_PEER: ([u8; 16], &CStr) = ([0x5a; 16], c"udp/192.0.2.3:7447");
#[cfg(feature = "multicast-transport")]
const ADMITTED_PEER: ([u8; 16], &CStr) = ([0xa5; 16], c"udp/192.0.2.4:7447");

/// A group member admits zenoh-pico's Join of the batch its session states and refuses one of
/// another, as zenoh-pico does (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)) {`): the session joins a group over the
/// program's transport with nothing stated, so at zenoh-pico's CMake default (2048, or the build's
/// capacity where that is less), and the program hands it the Join of a peer built at another
/// batch, then that of a peer built at the session's. A session at 2048 is handed, as the other,
/// the Join of a peer built by zenoh-pico's `make` (8192), which states no batch and is read as the
/// protocol's (`vendor/zenoh-pico/src/protocol/codec/transport.c` @
/// `msg->_batch_size = _Z_DEFAULT_MULTICAST_BATCH_SIZE;`). Turned red by a judge that admits a Join
/// whose batch is not the session's (both are members), one that reads a Join with no S flag as
/// stating the session's batch, or a session that opens at the build's capacity (a release's 8192)
/// rather than zenoh-pico's CMake default.
#[cfg(feature = "multicast-transport")]
#[test]
fn a_group_member_admits_a_pico_join_of_its_batch_and_refuses_one_of_another() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        let own = u16::try_from(
            wz_session_core::limits::SessionLimits::BUILD.pico_multicast_batch_bytes(),
        )
        .expect("the group batch fits the two bytes a Join states it in");
        assert_eq!(
            usize::from(own),
            wz_session_core::limit_binding::opening_value(
                2048,
                wz_session_core::caps::PICO_MULTICAST_BATCH_BYTES
            ),
            "a session that states nothing opens at zenoh-pico's CMake default under the capacity"
        );
        let other = if own == 8192 { 2048 } else { 8192 };
        let pipe = Arc::new(Pipe::default());
        let transport = make_transport(&pipe, Side::Listening);
        unsafe {
            let session = open_over(Z_CONFIG_LISTEN_KEY, GROUP, transport);
            let (refused, refused_from) = REFUSED_PEER;
            let (admitted, admitted_from) = ADMITTED_PEER;
            assert_eq!(
                members_after_joins(
                    &pipe,
                    &session,
                    &[
                        (refused, other, refused_from),
                        (admitted, own, admitted_from)
                    ],
                ),
                [admitted.to_vec()],
                "the peer built at {own} is a member and the one built at {other} is not"
            );
            close(session);
        }
        drop_transport(&pipe, Side::Listening);
        wait_until("the transport to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 1
        });
    });
}

/// A session whose config states the group batch zenoh-pico's `make` and a zenohd build a group at
/// (`PICO_MULTICAST_BATCH_BYTES=8192`, `ZEXT_CONFIG_LIMITS_KEY`) joins such a group: it admits the
/// Join of a peer built by `make`, which states no batch and is read as the protocol's 8192
/// (`vendor/zenoh-pico/src/protocol/codec/transport.c` @
/// `msg->_batch_size = _Z_DEFAULT_MULTICAST_BATCH_SIZE;`), and refuses one built at zenoh-pico's
/// CMake default, which a session that states nothing admits instead
/// (`a_group_member_admits_a_pico_join_of_its_batch_and_refuses_one_of_another`). A build whose
/// capacity is under 8192 refuses the statement when the config takes it. Turned red by a ceiling of
/// what a session opens with, which refuses the statement in a build of capacity 8192 (the
/// release's), or a Join that keeps the opening's batch whatever the config states.
#[cfg(all(feature = "multicast-transport", feature = "config-limits"))]
#[test]
fn a_session_stated_at_the_groups_batch_up_to_the_capacity_joins_that_group() {
    let _program = crate::programs::admit();
    model::check_with(SESSIONS, || {
        use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
        let statement = c"PICO_MULTICAST_BATCH_BYTES=8192";
        let pipe = Arc::new(Pipe::default());
        let transport = make_transport(&pipe, Side::Listening);
        unsafe {
            let mut cfg = config_over(Z_CONFIG_LISTEN_KEY, GROUP, transport);
            let taken = zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                statement.as_ptr(),
            );
            if wz_session_core::caps::PICO_MULTICAST_BATCH_BYTES < 8192 {
                assert_ne!(
                    taken, Z_OK,
                    "a statement past the build's capacity is refused"
                );
                z_config_drop(z_config_move(&mut cfg));
            } else {
                assert_eq!(
                    taken, Z_OK,
                    "a statement up to the build's capacity is taken"
                );
                let mut session: z_owned_session_t = std::mem::zeroed();
                assert_eq!(
                    z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                    Z_OK,
                    "the session opens at the stated group batch"
                );
                let (refused, refused_from) = REFUSED_PEER;
                let (admitted, admitted_from) = ADMITTED_PEER;
                assert_eq!(
                members_after_joins(
                    &pipe,
                    &session,
                    &[
                        (refused, 2048, refused_from),
                        (admitted, 8192, admitted_from)
                    ],
                ),
                [admitted.to_vec()],
                "the peer built by make is a member and the one built at the CMake default is not"
            );
                close(session);
            }
        }
        drop_transport(&pipe, Side::Listening);
        wait_until("the transport to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 1
        });
    });
}

/// The answer a session gives a peer's liveliness Interest, over the program's transport: the
/// listening session holds a token, the dialling one asks which tokens are alive on its key and is
/// answered with it, and with none on a key no token is on; once the token is dropped, the same
/// question is answered with none. The listener reads the answer from the tokens its tables hold,
/// with no second record of them, so a session that answered from an empty record turns the first
/// assertion red.
///
/// Only a session that answers a peer's Interest on a unicast face has the case: the tokio engine,
/// and the cooperative one built with `interest-answer` and its policy on. Without it the
/// cooperative engine answers none, as zenoh-pico's unicast session answers none, which the library's facts name
/// (`BEYOND_PRESET_INTEREST_ANSWER`, `src/revision.rs`).
#[cfg(all(feature = "liveliness-get", feature = "interest-answer"))]
mod living {
    use super::*;
    use wz_capi_pico::liveliness::{
        z_liveliness_declare_token, z_liveliness_get, z_liveliness_get_options_default,
        z_liveliness_get_options_t, z_liveliness_token_drop, z_liveliness_token_move,
        z_owned_liveliness_token_t,
    };
    use wz_capi_pico::{
        z_keyexpr_as_view_string, z_owned_closure_reply_t, z_sample_keyexpr, z_string_data,
        z_string_len, z_view_string_loan, z_view_string_t,
    };

    /// What a snapshot's closure saw: the key of each token (`err` for an error reply), and
    /// whether the closure has been dropped.
    #[derive(Default)]
    struct Alive {
        keys: Vec<String>,
        done: bool,
    }

    unsafe extern "C" fn on_token(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
        let alive = &*(ctx as *const Mutex<Alive>);
        if !z_reply_is_ok(reply) {
            alive.lock().unwrap().keys.push("err".to_owned());
            return;
        }
        let mut view: z_view_string_t = std::mem::zeroed();
        assert_eq!(
            z_keyexpr_as_view_string(z_sample_keyexpr(z_reply_ok(reply)), &mut view),
            Z_OK
        );
        let string = z_view_string_loan(&view);
        let bytes =
            std::slice::from_raw_parts(z_string_data(string) as *const u8, z_string_len(string));
        alive
            .lock()
            .unwrap()
            .keys
            .push(String::from_utf8_lossy(bytes).into_owned());
    }

    unsafe extern "C" fn on_done(ctx: *mut c_void) {
        let alive = Arc::from_raw(ctx as *const Mutex<Alive>);
        alive.lock().unwrap().done = true;
    }

    /// Ask `session` which tokens are alive on `key` and wait until the snapshot has ended: their
    /// keys, sorted.
    unsafe fn alive_on(session: &z_owned_session_t, key: &CStr) -> Vec<String> {
        let alive = Arc::new(Mutex::new(Alive::default()));
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_token),
                Some(on_done),
                Arc::into_raw(alive.clone()) as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut options: z_liveliness_get_options_t = std::mem::zeroed();
        assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
        assert_eq!(
            z_liveliness_get(
                z_session_loan(session),
                z_view_keyexpr_loan(&ke),
                z_closure_reply_move(&mut closure),
                &mut options,
            ),
            Z_OK
        );
        wait_until("the snapshot to end", Duration::from_secs(10), || {
            alive.lock().unwrap().done
        });
        let mut keys = std::mem::take(&mut alive.lock().unwrap().keys);
        keys.sort();
        keys
    }

    /// The listener on `transport`, answering a peer's Interest. The cooperative engine answers
    /// one only under the session's `interest-answer` policy, which upstream leaves off; a build
    /// without the policy doors states it in its environment (`WZ_POLICY_INTEREST_ANSWER=on`).
    unsafe fn open_answering(transport: *mut zext_owned_transport_t) -> z_owned_session_t {
        let mut cfg = config_over(Z_CONFIG_LISTEN_KEY, LISTEN, transport);
        #[cfg(all(feature = "config-policy", feature = "interest-answer"))]
        assert_eq!(
            wz_capi_pico::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut cfg),
                c"interest-answer".as_ptr(),
                c"on".as_ptr()
            ),
            Z_OK,
            "the listener answers a peer's Interest"
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "{LISTEN} opens over the program's transport"
        );
        session
    }

    #[test]
    fn a_peers_liveliness_interest_is_answered_with_the_listeners_token() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            let pipe = Arc::new(Pipe::default());
            let listening = make_transport(&pipe, Side::Listening);
            let dialling = make_transport(&pipe, Side::Dialling);
            unsafe {
                let listener = open_answering(listening);
                let dialler = open_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling);
                wait_for_peer(&dialler);
                let mut ke: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(
                    z_view_keyexpr_from_str(&mut ke, c"demo/alive/one".as_ptr()),
                    Z_OK
                );
                let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                assert_eq!(
                    z_liveliness_declare_token(
                        z_session_loan(&listener),
                        &mut token,
                        z_view_keyexpr_loan(&ke),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                assert_eq!(
                    alive_on(&dialler, c"demo/alive/**"),
                    ["demo/alive/one"],
                    "the listener's token answers the Interest"
                );
                assert_eq!(
                    alive_on(&dialler, c"demo/nobody/**"),
                    Vec::<String>::new(),
                    "CONTROL: a key no token is on is answered with the DeclFinal alone"
                );
                z_liveliness_token_drop(z_liveliness_token_move(&mut token));
                assert_eq!(
                    alive_on(&dialler, c"demo/alive/**"),
                    Vec::<String>::new(),
                    "a token dropped answers no more"
                );
                close(dialler);
                close(listener);
            }
            drop_transport(&pipe, Side::Dialling);
            drop_transport(&pipe, Side::Listening);
            wait_until("both transports to drop", Duration::from_secs(10), || {
                pipe.drops.load(Ordering::SeqCst) == 2
            });
        });
    }
}

/// Why a link went, through the program's transport: the program fails one end of a link with a
/// cause (`zext_transport_closed`) and closes the other end with no cause, and each session's
/// link events listener of wz's door (`zext_declare_link_events_listener`) reads, in its
/// `DELETE`, the cause its link went for (`zext_link_event_get_cause`).
#[cfg(feature = "link-event-cause")]
mod link_cause {
    use super::*;
    use wz_capi_pico::closures::{
        zext_closure_link_event_with_cause, zext_closure_link_event_with_cause_move,
        zext_loaned_link_event_with_cause_t, zext_owned_closure_link_event_with_cause_t,
    };
    use wz_capi_pico::connectivity::{
        z_link_event_kind, z_link_events_listener_move, z_owned_link_events_listener_t,
        z_undeclare_link_events_listener, zext_declare_link_events_listener,
    };
    #[cfg(not(feature = "call-cause"))]
    use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_OTHER;
    #[cfg(all(feature = "app-transport-lend", feature = "call-cause"))]
    use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_OVERREAD;
    use wz_capi_pico::link_cause::{
        zext_link_cause_t, zext_link_event_get_cause, zext_link_event_get_event,
        ZEXT_LINK_CAUSE_CLOSED_BY_PEER, ZEXT_LINK_CAUSE_RESET, ZEXT_LINK_CAUSE_UNSTATED,
    };
    use wz_capi_pico::{z_sample_kind_t, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT};

    /// What a listener read of each link event: its kind, and the cause's kind and number.
    type Told = Mutex<Vec<(z_sample_kind_t, u8, i32)>>;

    unsafe extern "C" fn on_link_event(
        event: *const zext_loaned_link_event_with_cause_t,
        context: *mut c_void,
    ) {
        let told = &*(context as *const Told);
        let mut cause = zext_link_cause_t {
            struct_size: core::mem::size_of::<zext_link_cause_t>(),
            kind: 0xEE,
            reserved: [0; 3],
            native: -1,
        };
        assert_eq!(zext_link_event_get_cause(event, &mut cause), Z_OK);
        let kind = z_link_event_kind(zext_link_event_get_event(event));
        told.lock().unwrap().push((kind, cause.kind, cause.native));
    }

    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Arc::from_raw(context as *const Told));
    }

    /// wz's link listener on `session`: what it is told, and its handle.
    unsafe fn listen_links(
        session: &z_owned_session_t,
    ) -> (Arc<Told>, z_owned_link_events_listener_t) {
        let told = Arc::new(Told::default());
        let mut callback: zext_owned_closure_link_event_with_cause_t = std::mem::zeroed();
        assert_eq!(
            zext_closure_link_event_with_cause(
                &mut callback,
                Some(on_link_event),
                Some(release),
                Arc::into_raw(Arc::clone(&told)) as *mut c_void,
            ),
            Z_OK
        );
        let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
        assert_eq!(
            zext_declare_link_events_listener(
                z_session_loan(session),
                &mut listener,
                zext_closure_link_event_with_cause_move(&mut callback),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        (told, listener)
    }

    /// The first `DELETE` a listener read: the cause's kind and number.
    fn first_delete(told: &Told) -> Option<(u8, i32)> {
        told.lock()
            .unwrap()
            .iter()
            .find(|(kind, _, _)| *kind == Z_SAMPLE_KIND_DELETE)
            .map(|&(_, cause, native)| (cause, native))
    }

    /// How the program ends the link's listening end.
    #[derive(Clone, Copy, PartialEq)]
    enum FarEnd {
        /// Closed, with nothing of a frame before it.
        Closed,
        /// Closed behind the first bytes of a frame.
        InsideAFrame,
        /// Left standing, behind a frame of no message the protocol has.
        NoMessage,
        /// More bytes said received than the place it was lent holds.
        #[cfg(feature = "app-transport-lend")]
        PastThePlace,
    }

    impl FarEnd {
        /// The kind of the cause its session's listener is told.
        fn told(self) -> u8 {
            match self {
                Self::Closed => ZEXT_LINK_CAUSE_CLOSED_BY_PEER,
                #[cfg(feature = "call-cause")]
                Self::InsideAFrame => wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_MID_FRAME,
                #[cfg(not(feature = "call-cause"))]
                Self::InsideAFrame => ZEXT_LINK_CAUSE_CLOSED_BY_PEER,
                #[cfg(feature = "call-cause")]
                Self::NoMessage => wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_PROTOCOL,
                #[cfg(not(feature = "call-cause"))]
                Self::NoMessage => ZEXT_LINK_CAUSE_OTHER,
                #[cfg(all(feature = "app-transport-lend", feature = "call-cause"))]
                Self::PastThePlace => ZEXT_LINK_CAUSE_OVERREAD,
                #[cfg(all(feature = "app-transport-lend", not(feature = "call-cause")))]
                Self::PastThePlace => ZEXT_LINK_CAUSE_OTHER,
            }
        }
    }

    /// End `peer`, the listening end the pipe carries no more, as `far` says.
    unsafe fn end_the_far_end(pipe: &Pipe, peer: zext_link_t, far: FarEnd) {
        #[cfg(feature = "app-transport-lend")]
        if far == FarEnd::PastThePlace {
            let mut place = lent::NONE;
            let lent = pipe.through(Side::Listening, |transport| {
                zext_transport_receive_lend(transport, peer, &mut place)
            });
            assert_eq!(lent, Z_OK);
            let past = place.len + 1;
            assert_eq!(zext_transport_receive_commit(&mut place, past), Z_EINVAL);
            return;
        }
        let bytes: &[u8] = match far {
            // The length of a batch of five bytes, and one of them.
            FarEnd::InsideAFrame => &[5, 0, 1],
            // A batch of one byte, whose id no transport message has.
            FarEnd::NoMessage => &[1, 0, 0x1F],
            _ => &[],
        };
        if !bytes.is_empty() {
            let received = pipe.through(Side::Listening, |transport| {
                zext_transport_received(
                    transport,
                    peer,
                    bytes.as_ptr(),
                    bytes.len(),
                    std::ptr::null(),
                )
            });
            assert_eq!(received, Z_OK);
        }
        if far == FarEnd::NoMessage {
            // The session ends the link itself.
            return;
        }
        let closed = pipe.through(Side::Listening, |transport| {
            zext_transport_closed(transport, peer, core::ptr::null())
        });
        assert_eq!(closed, Z_OK);
    }

    /// A stream pair: the end the program failed is told the cause it said, number and all; the
    /// far end, which the program closed with no cause, is told the peer closed it; a link that
    /// came is told no cause. Turned red by a cause the session does not keep to its link's end,
    /// or a door that reads anything but the event.
    #[test]
    fn each_end_of_a_failed_stream_is_told_why_it_went() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            each_end_is_told_why_it_went(LISTEN, FarEnd::Closed);
        });
    }

    /// A stream the program closed behind part of a frame is told as ended inside it, in a build
    /// with `call-cause`, and as the peer's close else. Turned red by the statement of the program's
    /// stack told as it was made where the link held part of a unit (`LostCause::inside`).
    #[test]
    fn a_stream_closed_inside_a_frame_is_told_apart_from_one_closed_between_two() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            each_end_is_told_why_it_went(LISTEN, FarEnd::InsideAFrame);
        });
    }

    /// A stream whose peer sent a message the protocol has none of is ended by the session, told as
    /// that in a build with `call-cause`, and as another failure else. Turned red by the end of an
    /// open session told by a kind that names no act of the peer's (`drive::end_cause_of`).
    #[test]
    fn a_stream_ended_over_what_its_peer_sent_is_told_as_that() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            each_end_is_told_why_it_went(LISTEN, FarEnd::NoMessage);
        });
    }

    /// A stack that says it received more than the place it was lent holds ends the link for that,
    /// in a build with `call-cause`, and as another failure else. Turned red by a commit past its
    /// place that ends the link with no kind of its own.
    #[cfg(feature = "app-transport-lend")]
    #[test]
    fn a_receive_past_its_place_is_told_as_the_stacks_own_fault() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            each_end_is_told_why_it_went(LISTEN, FarEnd::PastThePlace);
        });
    }

    /// The same for a datagram pair, which ends by the same rule as a stream. Turned red by a
    /// datagram link that waits for its lease when the program ended it.
    #[test]
    fn each_end_of_a_failed_datagram_link_is_told_why_it_went() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            each_end_is_told_why_it_went(DATAGRAM_LISTEN, FarEnd::Closed);
        });
    }

    /// The caller holds its program's permit.
    fn each_end_is_told_why_it_went(locator: &str, far: FarEnd) {
        let pipe = Arc::new(Pipe::default());
        let listening = make_transport(&pipe, Side::Listening);
        let dialling = make_transport(&pipe, Side::Dialling);
        unsafe {
            let listener = open_over(Z_CONFIG_LISTEN_KEY, locator, listening);
            let dialler = open_over(Z_CONFIG_CONNECT_KEY, locator, dialling);
            wait_for_peer(&dialler);
            let (dialler_told, mut dialler_links) = listen_links(&dialler);
            let (listener_told, mut listener_links) = listen_links(&listener);
            pipe.holding.store(true, Ordering::SeqCst);
            let (link, peer) = {
                let mut peers = pipe.peers.lock().unwrap();
                let (&(_, link), &peer) = peers
                    .iter()
                    .find(|((side, _), _)| *side == Side::Dialling)
                    .expect("the dialler's link is paired");
                peers.remove(&(Side::Dialling, link));
                peers.remove(&(Side::Listening, peer));
                (link, peer)
            };
            let cause = zext_link_cause_t {
                struct_size: core::mem::size_of::<zext_link_cause_t>(),
                kind: ZEXT_LINK_CAUSE_RESET,
                reserved: [0; 3],
                native: 104,
            };
            assert_eq!(
                pipe.through(Side::Dialling, |transport| {
                    zext_transport_closed(transport, link, &cause)
                }),
                Z_OK
            );
            end_the_far_end(&pipe, peer, far);
            pipe.holding.store(false, Ordering::SeqCst);
            wait_until_told(
                "both ends to be told their link went",
                Duration::from_secs(10),
                || first_delete(&dialler_told).is_some() && first_delete(&listener_told).is_some(),
                || Some(pipe.summary()),
            );
            assert_eq!(
                first_delete(&dialler_told),
                Some((ZEXT_LINK_CAUSE_RESET, 104)),
                "the end the program failed: the cause it said"
            );
            assert_eq!(
                first_delete(&listener_told),
                Some((far.told(), 0)),
                "the far end: as the program ended it"
            );
            for told in [&dialler_told, &listener_told] {
                assert!(
                    told.lock()
                        .unwrap()
                        .iter()
                        .filter(|(kind, _, _)| *kind == Z_SAMPLE_KIND_PUT)
                        .all(|&(_, cause, native)| (cause, native) == (ZEXT_LINK_CAUSE_UNSTATED, 0)),
                    "a link that came is told no cause"
                );
            }
            assert_eq!(
                z_undeclare_link_events_listener(z_link_events_listener_move(&mut dialler_links)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_link_events_listener(z_link_events_listener_move(&mut listener_links)),
                Z_OK
            );
            close(dialler);
            close(listener);
        }
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        wait_until("both transports to drop", Duration::from_secs(10), || {
            pipe.drops.load(Ordering::SeqCst) == 2
        });
    }
}

/// A session that dials over the program's transport on a time base the program supplies, whose
/// time stands still through the open: the program waits in `z_open` and cannot move its time
/// meanwhile, while its own thread reports the dial up a moment after the open asked it.
#[cfg(feature = "time-base")]
mod time_base {
    use super::*;
    use wz_capi_pico::time_base::{
        zext_config_set_time_base, zext_owned_time_base_t, zext_time_base_drop,
        zext_time_base_loan, zext_time_base_move, zext_time_base_new_in,
        zext_time_base_storage_size, zext_time_base_t,
    };

    /// How long the dialling open is given on the model's clock: the dial is reported up 2 ms
    /// after it is asked (`Pipe::later`), and the handshake runs over the pipe with no wait.
    const OPEN_BOUND: Duration = Duration::from_secs(10);

    /// The program's time in nanoseconds, which the library reads and nothing moves.
    unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
        (*(context as *const AtomicU64)).load(Ordering::SeqCst)
    }

    /// The dialling transport handed to the thread that opens over it.
    struct Dialling(*mut zext_owned_transport_t);

    // SAFETY: the transport is owned at a stable address by the pipe's slot until the test drops
    // it, which it does only once the thread that opens over it has ended.
    unsafe impl Send for Dialling {}

    /// The dialling session's open returns `Z_OK` within the bound of the model's clock, the
    /// program's time standing still at zero. Turned red by an open that asks its dial under way
    /// only at the pace of a dial's look on the session's clock, which a time that stands still
    /// never reaches: the open then never returns, and the test fails at the bound with the
    /// dialling thread left waiting.
    #[test]
    fn a_dial_the_program_reports_up_later_opens_while_its_time_stands_still() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            let pipe = Arc::new(Pipe::default());
            let listening = make_transport(&pipe, Side::Listening);
            let dialling = Dialling(make_transport(&pipe, Side::Dialling));
            let listener = unsafe { open_over(Z_CONFIG_LISTEN_KEY, LISTEN, listening) };

            // The dialling program on a thread of its own, which owns its time and its session, so an
            // open that never returns leaves nothing of the test's behind it.
            let opened = Arc::new(Mutex::new(None));
            let told = Arc::clone(&opened);
            let dialler = wz_host_sync::spawn_fn(move || {
                let dialling = dialling;
                let time = AtomicU64::new(0);
                let mut time_base: zext_owned_time_base_t = unsafe { std::mem::zeroed() };
                unsafe {
                    let calls = zext_time_base_t {
                        struct_size: core::mem::size_of::<zext_time_base_t>(),
                        context: &time as *const AtomicU64 as *mut c_void,
                        now_ns: Some(now_ns),
                        drop: None,
                    };
                    let storage = ProgramStorage::leaked(zext_time_base_storage_size);
                    assert_eq!(
                        zext_time_base_new_in(
                            &mut time_base,
                            storage.at(),
                            storage.bytes(),
                            &calls
                        ),
                        Z_OK
                    );
                    let mut cfg = config_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling.0);
                    assert_eq!(
                        zext_config_set_time_base(
                            z_config_loan_mut(&mut cfg),
                            zext_time_base_loan(&time_base)
                        ),
                        Z_OK
                    );
                    let mut session: z_owned_session_t = std::mem::zeroed();
                    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
                    *told.lock().unwrap() = Some(rc);
                    if rc == Z_OK {
                        close(session);
                    }
                    zext_time_base_drop(zext_time_base_move(&mut time_base));
                }
            })
            .expect("a thread of the dialling program's");

            wait_until_told(
                "the dialling open to return, the program's time standing still",
                OPEN_BOUND,
                || opened.lock().unwrap().is_some(),
                || Some(pipe.summary()),
            );
            let rc = opened.lock().unwrap().expect("the open answered");
            assert_eq!(rc, Z_OK, "the dialling open on the program's time base");
            dialler.join();
            unsafe { close(listener) };
            drop_transport(&pipe, Side::Dialling);
            drop_transport(&pipe, Side::Listening);
            wait_until("both transports to drop", Duration::from_secs(10), || {
                pipe.drops.load(Ordering::SeqCst) == 2
            });
        });
    }
}

/// A stack that receives a stream's bytes into the places its session lends, as one with
/// receives posted ahead does (`zext_transport_receive_lend`, `zext_transport_receive_commit`).
#[cfg(feature = "app-transport-lend")]
mod lent {
    use super::*;
    use wz_capi_pico::result::ZEXT_ERR_LINK_FULL;

    /// The places of the pipe's streams that no receive runs into now, by the link each is lent of.
    #[derive(Default)]
    pub(super) struct Places {
        lending: AtomicBool,
        /// Set where the stack's receive into a link's place ends after the program closed the
        /// link, not as it does.
        late: AtomicBool,
        /// How many receives the places took.
        received: AtomicUsize,
        posted: Mutex<Posted>,
    }

    #[derive(Default)]
    struct Posted {
        places: HashMap<(Side, u64), Place>,
        closed: HashSet<(Side, u64)>,
    }

    struct Place(zext_receive_place_t);

    // SAFETY: a place is the program's to receive into and to commit from any thread.
    unsafe impl Send for Place {}

    pub(super) const NONE: zext_receive_place_t = zext_receive_place_t {
        struct_size: core::mem::size_of::<zext_receive_place_t>(),
        data: std::ptr::null_mut(),
        len: 0,
        _transport: std::ptr::null_mut(),
        link: 0,
        _loan: 0,
    };

    /// Give `place` back with nothing received.
    fn give_back(mut place: zext_receive_place_t) {
        // SAFETY: a place lent and not committed since, which no receive runs into.
        let code = unsafe { zext_transport_receive_commit(&mut place, 0) };
        assert_eq!(
            code, Z_OK,
            "a place is given back whatever became of its link"
        );
        assert!(place.data.is_null(), "and no other is lent for it");
    }

    impl Places {
        pub(super) fn lending(&self) -> bool {
            self.lending.load(Ordering::SeqCst)
        }

        /// `link` of `side` ended, by the session's close or by the program's word: its place is
        /// given back there, but where the stack's receive ends later.
        pub(super) fn closed(&self, side: Side, link: u64) {
            let place = {
                let mut posted = self.posted.lock().unwrap();
                posted.closed.insert((side, link));
                if self.late.load(Ordering::SeqCst) {
                    None
                } else {
                    posted.places.remove(&(side, link))
                }
            };
            if let Some(Place(place)) = place {
                give_back(place);
            }
        }

        /// Keep `place`, the next of `link`, but give it back where the link closed meanwhile.
        fn post(&self, side: Side, link: u64, place: zext_receive_place_t) {
            let late = self.late.load(Ordering::SeqCst);
            let mut posted = self.posted.lock().unwrap();
            if posted.closed.contains(&(side, link)) && !late {
                drop(posted);
                give_back(place);
            } else {
                posted.places.insert((side, link), Place(place));
            }
        }
    }

    impl Pipe {
        /// Receive as much of `bytes` on `link` of `side` as the place lent of it holds: how many,
        /// or what the send that carried them answers.
        pub(super) fn receive_into_a_place(
            &self,
            side: Side,
            link: u64,
            bytes: &[u8],
        ) -> Result<usize, zext_link_result_t> {
            let kept = self
                .lent
                .posted
                .lock()
                .unwrap()
                .places
                .remove(&(side, link));
            let mut place = kept.map_or(NONE, |place| place.0);
            if place.data.is_null() {
                let code = self.through(side, |transport| {
                    // SAFETY: a transport the slot holds for the call, or null.
                    unsafe { zext_transport_receive_lend(transport, link, &mut place) }
                });
                match code {
                    Z_OK => {}
                    // The transport tells `drained` once a place is free.
                    ZEXT_ERR_LINK_FULL => return Err(ZEXT_LINK_WOULD_BLOCK),
                    refused => {
                        self.took(refused);
                        return Err(ZEXT_LINK_CLOSED);
                    }
                }
            }
            let taken = bytes.len().min(place.len);
            // SAFETY: the place is lent to this receive for `place.len` bytes.
            let code = unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), place.data, taken);
                zext_transport_receive_commit(&mut place, taken)
            };
            if !self.took(code) {
                return Err(ZEXT_LINK_CLOSED);
            }
            self.lent.received.fetch_add(1, Ordering::SeqCst);
            if !place.data.is_null() {
                self.lent.post(side, link, place);
            }
            Ok(taken)
        }
    }

    /// Two sessions whose streams are received into the places each lends: the handshake, a
    /// sequence cut by partial sends and would-blocks, and a get cross whole. Each place is given
    /// back from inside the program's close, and nothing holds a transport after its session.
    /// Turned red by a byte lost or doubled between two places, a session that does not wake for a
    /// commit, and a loan whose reference is let go of twice or never.
    #[test]
    fn a_sequence_and_a_get_are_received_into_the_places_the_sessions_lend() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            let pipe = Arc::new(Pipe::default());
            pipe.lent.lending.store(true, Ordering::SeqCst);
            pipe.faults.store(true, Ordering::SeqCst);
            let listening = make_transport(&pipe, Side::Listening);
            let dialling = make_transport(&pipe, Side::Dialling);
            unsafe {
                let listener = open_over(Z_CONFIG_LISTEN_KEY, LISTEN, listening);
                let dialler = open_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling);
                let (heard, mut subscriber) = subscribe(&listener, c"demo/pipe/**");
                converge(&dialler, c"demo/pipe/probe", &heard, "probe");
                heard.payloads.lock().unwrap().clear();
                let sequence: Vec<Vec<u8>> = (0..40)
                    .map(|n| format!("seq-{n:03}").into_bytes())
                    .collect();
                for item in &sequence {
                    let item = std::str::from_utf8(item).unwrap();
                    assert_eq!(put(&dialler, c"demo/pipe/seq", item), Z_OK);
                }
                let arrived = || -> Vec<Vec<u8>> {
                    let heard = heard.payloads.lock().unwrap();
                    let of_sequence = heard.iter().filter(|payload| payload.starts_with(b"seq-"));
                    of_sequence.cloned().collect()
                };
                wait_until_told(
                    "the whole sequence",
                    Duration::from_secs(15),
                    || arrived().len() >= sequence.len(),
                    || Some(pipe.summary()),
                );
                assert_eq!(arrived(), sequence, "every put arrives once, in order");
                z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                put_and_get(&listener, &dialler);
                close(dialler);
                close(listener);
            }
            assert!(
                pipe.lent.received.load(Ordering::SeqCst) > 40,
                "each put of the sequence was received into a place"
            );
            drop_transport(&pipe, Side::Dialling);
            drop_transport(&pipe, Side::Listening);
            wait_until("both transports to drop", Duration::from_secs(10), || {
                pipe.drops.load(Ordering::SeqCst) == 2
            });
        });
    }

    /// A stack whose receives end after both sessions closed and the program let its own
    /// references go: no close waits for them, the stack still writes each place whole, and each
    /// place given back lets its own transport go, whose drop runs once, in that commit. Turned red
    /// by a close that waits for a loan, a place freed under its receive, and a transport that
    /// does not outlive its last loan's commit.
    #[test]
    fn receives_that_end_after_the_sessions_and_the_references_give_each_transport_back() {
        let _program = crate::programs::admit();
        model::check_with(SESSIONS, || {
            let pipe = Arc::new(Pipe::default());
            pipe.lent.lending.store(true, Ordering::SeqCst);
            pipe.lent.late.store(true, Ordering::SeqCst);
            let listening = make_transport(&pipe, Side::Listening);
            let dialling = make_transport(&pipe, Side::Dialling);
            unsafe {
                let listener = open_over(Z_CONFIG_LISTEN_KEY, LISTEN, listening);
                let dialler = open_over(Z_CONFIG_CONNECT_KEY, LISTEN, dialling);
                put_and_get(&listener, &dialler);
                close(dialler);
                close(listener);
            }
            drop_transport(&pipe, Side::Dialling);
            drop_transport(&pipe, Side::Listening);
            let places = std::mem::take(&mut pipe.lent.posted.lock().unwrap().places);
            let sides: HashSet<Side> = places.keys().map(|(side, _)| *side).collect();
            assert_eq!((places.len(), sides.len()), (2, 2), "one of each end");
            assert_eq!(pipe.drops.load(Ordering::SeqCst), 0, "the places hold both");
            for (ended, (_, Place(place))) in places.into_iter().enumerate() {
                // SAFETY: the place is lent for `place.len` bytes until its commit.
                unsafe { std::ptr::write_bytes(place.data, 0xee, place.len) };
                give_back(place);
                assert_eq!(
                    pipe.drops.load(Ordering::SeqCst),
                    ended + 1,
                    "in the commit"
                );
            }
        });
    }
}
