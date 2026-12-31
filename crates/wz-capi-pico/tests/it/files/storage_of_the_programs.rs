// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! When the storage a program's time base, entropy source and transport lie in is the program's
//! again (STORAGE OF THE PROGRAM'S in `zext.h`): once its own handle went and the last holder's call
//! returned, for each thing that may hold one, whether the table has a drop or not.
//!
//! So does the storage a program lends a session's arena, a history or an object of the end-to-end
//! functions, from an address no alignment is asked of.
//!
//! Each object lies in pages of its own, closed as soon as the storage is the program's: a read or a
//! write of the library's past that ends the test process. With a drop the pages are closed inside
//! it, and the test counts it; without one the program closes them once the calls the header names
//! have returned, which is all such a program has to go by.

#![cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp"
))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
    zext_transport_new_in, zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED,
    ZEXT_LINK_OK,
};
use wz_capi_pico::entropy::{
    zext_config_set_entropy, zext_entropy_drop, zext_entropy_loan, zext_entropy_move,
    zext_entropy_new_in, zext_entropy_storage_size, zext_entropy_t, zext_owned_entropy_t,
};
#[cfg(any(
    feature = "advanced-lent-storage",
    feature = "e2e-supervision",
    feature = "replay-cache"
))]
use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::time_base::{
    zext_config_set_time_base, zext_loaned_time_base_t, zext_owned_time_base_t,
    zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new_in,
    zext_time_base_storage_size, zext_time_base_t,
};
use wz_capi_pico::{
    z_close, z_config_clone, z_config_default, z_config_drop, z_config_loan, z_config_loan_mut,
    z_config_move, z_open, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan_mut,
    z_session_move, zp_config_insert, ZResult, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::program_storage::{ProgramStorage, SizeCall};

/// zenoh-pico's `Z_CONFIG_MULTICAST_SCOUTING_KEY`
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MULTICAST_SCOUTING_KEY 0x45`).
const MULTICAST_SCOUTING_KEY: u8 = 0x45;

/// Where a session listens over the program's transport, and the port that transport refuses.
const LISTEN: &CStr = c"tcp/192.0.2.1:7447";
const REFUSED: &CStr = c"tcp/192.0.2.1:7448";

/// Whether the program's tables have a drop: each test runs once of either.
const TOLD: [bool; 2] = [true, false];

/// One object's storage and what became of it; the context of its table, so it outlives the object.
struct Lent {
    storage: ProgramStorage,
    told: bool,
    /// How many times the storage became the program's, and on which thread last.
    back: AtomicUsize,
    by: Mutex<Option<ThreadId>>,
    told_so: Condvar,
}

impl Lent {
    fn new(size: SizeCall, told: bool) -> Self {
        Self {
            storage: ProgramStorage::closed_when_taken_back(size),
            told,
            back: AtomicUsize::new(0),
            by: Mutex::new(None),
            told_so: Condvar::new(),
        }
    }

    fn context(&self) -> *mut c_void {
        core::ptr::from_ref(self).cast_mut().cast()
    }

    /// The table's drop, where the program has one.
    fn drop_call(&self) -> Option<unsafe extern "C" fn(*mut c_void)> {
        self.told.then_some(dropped)
    }

    /// The program takes its storage back, whose pages are closed from here on.
    ///
    /// # Safety
    /// No object lies in the storage any more.
    unsafe fn goes_back(&self) {
        // SAFETY: the caller's.
        unsafe { self.storage.take_back() };
        self.back.fetch_add(1, Ordering::SeqCst);
        *self.by.lock().unwrap() = Some(std::thread::current().id());
        self.told_so.notify_all();
    }

    /// The thread the storage went back on, waited for until it did.
    #[cfg(feature = "multi-thread")]
    fn went_back(&self) -> ThreadId {
        let mut by = self.by.lock().unwrap();
        loop {
            match *by {
                Some(thread) => return thread,
                None => by = self.told_so.wait(by).unwrap(),
            }
        }
    }

    fn backs(&self) -> usize {
        self.back.load(Ordering::SeqCst)
    }
}

/// The table's drop: the storage is the program's from here on, so it closes it at once.
unsafe extern "C" fn dropped(context: *mut c_void) {
    // SAFETY: the object's `Lent`, which outlives it; the library says the storage is free.
    unsafe { (*context.cast_const().cast::<Lent>()).goes_back() };
}

/// The object's `Lent`, for a call the library makes of its table: none comes once the storage went
/// back, or the process ends here.
unsafe fn called(context: *mut c_void) {
    // SAFETY: as in `dropped`.
    let lent = unsafe { &*context.cast_const().cast::<Lent>() };
    assert_eq!(lent.backs(), 0, "a call of a table that was let go of");
}

unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the table's context.
    unsafe { called(context) };
    1_000_000_000
}

unsafe extern "C" fn fill(context: *mut c_void, buf: *mut u8, len: usize) -> ZResult {
    static DRAWN: AtomicU64 = AtomicU64::new(1);
    // SAFETY: the table's context, and `len` bytes at `buf` for the call.
    unsafe {
        called(context);
        for at in 0..len {
            // Each draw differs, so no two sessions of the process share a name.
            let drawn = DRAWN.fetch_add(1, Ordering::Relaxed);
            buf.add(at)
                .write((drawn.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8);
        }
    }
    Z_OK
}

/// The listener the program's transport was asked for last: the lent-place test accepts a stream on
/// it, inside its program's permit and on its own `Supplied`.
static LISTENERS: Mutex<Vec<(usize, zext_link_t)>> = Mutex::new(Vec::new());

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    _kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    // SAFETY: the table's context, and a C string valid for the call.
    let locator = unsafe {
        called(context);
        CStr::from_ptr(locator)
    };
    if locator == REFUSED {
        return ZEXT_LINK_CLOSED;
    }
    LISTENERS.lock().unwrap().push((context as usize, link));
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_send(
    context: *mut c_void,
    _link: zext_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the table's context and the session's out-parameter.
    unsafe {
        called(context);
        *written = len;
    }
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(context: *mut c_void, _link: zext_link_t) {
    // SAFETY: the table's context.
    unsafe { called(context) };
}

/// A program's time base, entropy source and transport, each in storage of its own, and the
/// program's own handles of them.
struct Supplied {
    /// The storages of the time base, the entropy source and the transport, in that order.
    lent: [Lent; 3],
    time_base: zext_owned_time_base_t,
    source: zext_owned_entropy_t,
    transport: zext_owned_transport_t,
}

impl Supplied {
    /// The three objects, boxed as their tables' contexts point into them.
    fn new(told: bool) -> Box<Self> {
        // SAFETY: a zeroed handle is the gravestone, which each door overwrites; each table is
        // copied, and its storage and context stand until the box goes.
        unsafe {
            let mut this = Box::new(Self {
                lent: [
                    Lent::new(zext_time_base_storage_size, told),
                    Lent::new(zext_entropy_storage_size, told),
                    Lent::new(zext_transport_storage_size, told),
                ],
                time_base: core::mem::zeroed(),
                source: core::mem::zeroed(),
                transport: core::mem::zeroed(),
            });
            let Self {
                lent: [time, source, links],
                ..
            } = &*this;
            let time_calls = zext_time_base_t {
                struct_size: size_of::<zext_time_base_t>(),
                context: time.context(),
                now_ns: Some(now_ns),
                drop: time.drop_call(),
            };
            let source_calls = zext_entropy_t {
                struct_size: size_of::<zext_entropy_t>(),
                context: source.context(),
                fill: Some(fill),
                drop: source.drop_call(),
            };
            let link_calls = zext_transport_t {
                struct_size: size_of::<zext_transport_t>(),
                context: links.context(),
                open: Some(on_open),
                send: Some(on_send),
                close: Some(on_close),
                drained: None,
                drop: links.drop_call(),
                datagram_facts: 0,
                reserved: 0,
            };
            let [time, source, links] =
                [time, source, links].map(|lent| (lent.storage.at(), lent.storage.bytes()));
            assert_eq!(
                zext_time_base_new_in(&mut this.time_base, time.0, time.1, &time_calls),
                Z_OK
            );
            assert_eq!(
                zext_entropy_new_in(&mut this.source, source.0, source.1, &source_calls),
                Z_OK
            );
            assert_eq!(
                zext_transport_new_in(&mut this.transport, links.0, links.1, &link_calls),
                Z_OK
            );
            this
        }
    }

    /// The loan of the time base, for what is handed one beside a config.
    fn time(&self) -> *const zext_loaned_time_base_t {
        // SAFETY: this program's own handle, live until `let_go`.
        unsafe { zext_time_base_loan(&self.time_base) }
    }

    /// The config of a peer that listens at `locator` and scouts for nobody, given the three objects.
    fn config(&self, locator: &CStr) -> z_owned_config_t {
        let mut config = self.config_on_the_host(locator);
        // SAFETY: a config of this frame and a live handle.
        let given = unsafe {
            zext_config_set_transport(
                z_config_loan_mut(&mut config),
                zext_transport_loan(&self.transport),
            )
        };
        assert_eq!(given, Z_OK);
        config
    }

    /// The config of a peer that listens at `locator` of the host's own links, given the time base and
    /// the entropy source.
    fn config_on_the_host(&self, locator: &CStr) -> z_owned_config_t {
        let mut config = listening(locator);
        // SAFETY: a config of this frame and live handles.
        unsafe {
            let loaned = z_config_loan_mut(&mut config);
            assert_eq!(zext_config_set_time_base(loaned, self.time()), Z_OK);
            assert_eq!(
                zext_config_set_entropy(loaned, zext_entropy_loan(&self.source)),
                Z_OK
            );
        }
        config
    }

    /// A session opened from [`Self::config`].
    fn session(&self) -> z_owned_session_t {
        opened(self.config(LISTEN)).expect("a listener over the program's transport opens")
    }

    /// The program's own handles go.
    fn let_go(&mut self) {
        // SAFETY: each handle dropped once.
        unsafe {
            zext_time_base_drop(zext_time_base_move(&mut self.time_base));
            zext_entropy_drop(zext_entropy_move(&mut self.source));
            zext_transport_drop(zext_transport_move(&mut self.transport));
        }
    }

    /// Of a program that is told, exactly the objects `held` names are held still.
    fn are_held(&self, held: [bool; 3], when: &str) {
        for (at, (lent, held)) in self.lent.iter().zip(held).enumerate() {
            let back = usize::from(lent.told && !held);
            assert_eq!(lent.backs(), back, "object {at}, {when}");
        }
    }

    /// Every storage is the program's: it was told so once, by this thread and so inside the call
    /// that let go last, or it takes it now, having no drop to be told by.
    fn are_free(&self) {
        for (at, lent) in self.lent.iter().enumerate() {
            if lent.told {
                assert_eq!(lent.backs(), 1, "object {at}: its drop, once");
                assert_eq!(
                    *lent.by.lock().unwrap(),
                    Some(std::thread::current().id()),
                    "object {at}: on the thread that let go last"
                );
            } else {
                // SAFETY: the calls the header names returned, which is what the test asks.
                unsafe { lent.goes_back() };
            }
        }
    }
}

/// The config of a peer that listens at `locator` and scouts for nobody.
fn listening(locator: &CStr) -> z_owned_config_t {
    // SAFETY: a config of this frame, written by its door before it is read.
    unsafe {
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in [
            (Z_CONFIG_MODE_KEY, c"peer"),
            (MULTICAST_SCOUTING_KEY, c"false"),
            (Z_CONFIG_LISTEN_KEY, locator),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, value.as_ptr()),
                Z_OK
            );
        }
        config
    }
}

/// The session `config` opens, or what the open answered.
fn opened(mut config: z_owned_config_t) -> Result<z_owned_session_t, ZResult> {
    // SAFETY: a config the open takes and a session of this frame.
    unsafe {
        let mut session: z_owned_session_t = core::mem::zeroed();
        match z_open(&mut session, z_config_move(&mut config), core::ptr::null()) {
            Z_OK => Ok(session),
            refused => Err(refused),
        }
    }
}

/// A port of the loopback the test keeps, and its locator.
#[cfg(any(
    feature = "multi-thread",
    all(feature = "session-step", feature = "config-drive")
))]
fn on_the_loopback() -> (wz_host_test_support::kept_port::KeptPort, std::ffi::CString) {
    let port = wz_host_test_support::kept_port::KeptPort::take();
    let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", port.port()));
    (port, locator.expect("a locator of no NUL"))
}

fn drop_config(mut config: z_owned_config_t) {
    // SAFETY: a config of this frame, dropped once.
    unsafe { z_config_drop(z_config_move(&mut config)) };
}

fn drop_session(mut session: z_owned_session_t) {
    // SAFETY: a session of this frame, dropped once.
    unsafe { z_session_drop(z_session_move(&mut session)) };
}

/// A config holds what it was given until it goes, and so does its clone. Turned red by a config or
/// a clone that takes no hold of its own, or one that keeps it past its drop.
#[test]
fn a_config_and_its_clone_hold_what_they_were_given() {
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let config = supplied.config(LISTEN);
        // SAFETY: a live config and a slot of this frame.
        let clone = unsafe {
            let mut clone: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_clone(&mut clone, z_config_loan(&config)), Z_OK);
            clone
        };
        supplied.let_go();
        supplied.are_held([true; 3], "by the config and its clone");
        drop_config(config);
        supplied.are_held([true; 3], "by the clone");
        drop_config(clone);
        supplied.are_free();
    }
}

/// An open that is refused leaves nothing held: its config went with it. Turned red by a failed open
/// that keeps the session it had begun.
#[test]
fn a_refused_open_leaves_nothing_held() {
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let config = supplied.config(REFUSED);
        supplied.let_go();
        supplied.are_held([true; 3], "by the config");
        assert!(opened(config).is_err(), "the listener is refused");
        supplied.are_free();
    }
}

/// A session holds the three until its drop returned: `z_close` ends no hold of the time base, and
/// the drop, called outside every callback, leaves none. Turned red by a thread of the session's
/// that reads the time or a link's close made after the drop returned.
#[test]
fn a_session_holds_them_until_its_drop() {
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut session = supplied.session();
        supplied.let_go();
        supplied.are_held([true; 3], "by the session");
        // SAFETY: a live session.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        let [time, ..] = &supplied.lent;
        assert_eq!(time.backs(), 0, "a closed session holds on");
        drop_session(session);
        supplied.are_free();
    }
}

/// A close that is refused leaves the session holding all three, and the drop after it leaves none,
/// whatever the program keeps of the session's: its publisher, its subscriber, its queryable and the
/// query the close was refused for, each let go of after the storages went back. Turned red by a
/// refused close that lets go, or an entity's handle that holds what its session ran on.
#[cfg(all(
    feature = "open-declared",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable",
    feature = "config-policy"
))]
#[test]
fn a_refused_close_and_what_outlives_the_session_keep_no_storage() {
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::open_declared::{
        zext_close, zext_close_options_default, zext_close_options_t, ZEXT_CLOSE_PENDING_REFUSE,
    };
    use wz_capi_pico::result::ZEXT_ERR_CLOSE_PENDING;
    use wz_capi_pico::{
        z_closure_query, z_closure_query_move, z_closure_reply, z_closure_reply_move,
        z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_queryable,
        z_declare_subscriber, z_get, z_internal_query_check, z_loaned_query_t, z_loaned_reply_t,
        z_loaned_sample_t, z_owned_publisher_t, z_owned_query_t, z_owned_queryable_t,
        z_owned_subscriber_t, z_publisher_drop, z_publisher_move, z_query_clone, z_query_drop,
        z_query_move, z_queryable_drop, z_queryable_move, z_session_loan, z_subscriber_drop,
        z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    };
    unsafe extern "C" fn on_sample(_: *const z_loaned_sample_t, _: *mut c_void) {}
    unsafe extern "C" fn on_reply(_: *mut z_loaned_reply_t, _: *mut c_void) {}
    unsafe extern "C" fn keep(query: *const z_loaned_query_t, kept: *mut c_void) {
        // SAFETY: the query of the call, and the test's slot, which outlives the queryable.
        assert_eq!(unsafe { z_query_clone(kept.cast(), query) }, Z_OK);
    }
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut config = supplied.config(LISTEN);
        // SAFETY: every pointer is to a live value of this frame, of the kind its door names, and
        // each closure is moved once.
        unsafe {
            assert_eq!(
                zext_config_set_policy(
                    z_config_loan_mut(&mut config),
                    c"local-queryable".as_ptr(),
                    c"on".as_ptr()
                ),
                Z_OK
            );
            let mut session = opened(config).expect("the session opens");
            let loan = z_session_loan(&session);
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/storage/kept".as_ptr()),
                Z_OK
            );
            let key = z_view_keyexpr_loan(&key);
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loan, &mut publisher, key, core::ptr::null()),
                Z_OK
            );
            let mut hears = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut hears, Some(on_sample), None, core::ptr::null_mut()),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    loan,
                    &mut subscriber,
                    key,
                    z_closure_sample_move(&mut hears),
                    core::ptr::null()
                ),
                Z_OK
            );
            let mut kept: z_owned_query_t = core::mem::zeroed();
            let mut answers = core::mem::zeroed();
            assert_eq!(
                z_closure_query(
                    &mut answers,
                    Some(keep),
                    None,
                    core::ptr::from_mut(&mut kept).cast()
                ),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    loan,
                    &mut queryable,
                    key,
                    z_closure_query_move(&mut answers),
                    core::ptr::null()
                ),
                Z_OK
            );
            let mut replies = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut replies, Some(on_reply), None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_get(
                    loan,
                    key,
                    core::ptr::null(),
                    z_closure_reply_move(&mut replies),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
            assert!(z_internal_query_check(&kept), "CONTROL: a query is kept");

            supplied.let_go();
            let mut ext: zext_close_options_t = core::mem::zeroed();
            ext.struct_size = size_of::<zext_close_options_t>();
            zext_close_options_default(&mut ext);
            ext.pending = ZEXT_CLOSE_PENDING_REFUSE;
            assert_eq!(
                zext_close(z_session_loan_mut(&mut session), core::ptr::null(), &ext),
                ZEXT_ERR_CLOSE_PENDING
            );
            supplied.are_held([true; 3], "by the session whose close was refused");
            drop_session(session);
            supplied.are_free();

            z_query_drop(z_query_move(&mut kept));
            z_queryable_drop(z_queryable_move(&mut queryable));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_publisher_drop(z_publisher_move(&mut publisher));
        }
    }
}

/// A session dropped inside a callback of its own, on a thread of the library's, holds what it ran on
/// until that thread left the session, which tells the program by the tables' drops alone, on that
/// thread. Turned red by a drop there that lets go at once, under the thread that reads by it, or
/// one that never lets go.
#[cfg(feature = "multi-thread")]
#[test]
fn a_session_dropped_in_its_own_callback_holds_them_until_its_thread_left() {
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_subscriber, z_loaned_sample_t, z_owned_bytes_t, z_owned_subscriber_t, z_put,
        z_session_loan, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, Z_CONFIG_CONNECT_KEY,
    };
    /// How often the other session puts until it is heard, in milliseconds.
    const AGAIN_MS: u64 = 10;
    struct Ends {
        session: Mutex<Option<z_owned_session_t>>,
        supplied: *const Supplied,
        /// How often each storage went back by the end of the drop in the callback.
        inside: Mutex<Option<[usize; 3]>>,
        ran: Condvar,
    }
    unsafe extern "C" fn end(_: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the test's own, which outlives the subscriber.
        let ends = unsafe { &*context.cast_const().cast::<Ends>() };
        let Some(session) = ends.session.lock().unwrap().take() else {
            return;
        };
        drop_session(session);
        // SAFETY: as above; the storages are the test's until it saw all three go back.
        let backs = unsafe { &(*ends.supplied).lent }
            .each_ref()
            .map(Lent::backs);
        *ends.inside.lock().unwrap() = Some(backs);
        ends.ran.notify_all();
    }
    let _program = crate::programs::admit();
    let (port, locator) = on_the_loopback();
    let mut supplied = Supplied::new(true);
    // SAFETY: every pointer is to a live value of this frame, of the kind its door names.
    unsafe {
        let session = opened(supplied.config_on_the_host(&locator)).expect("the listener opens");
        let mut dials: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut dials), Z_OK);
        for (key, value) in [
            (MULTICAST_SCOUTING_KEY, c"false"),
            (Z_CONFIG_CONNECT_KEY, locator.as_c_str()),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut dials), key, value.as_ptr()),
                Z_OK
            );
        }
        let other = opened(dials).expect("the dialler opens");
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/storage/ends".as_ptr()),
            Z_OK
        );
        let ends = Ends {
            session: Mutex::new(None),
            supplied: &*supplied,
            inside: Mutex::new(None),
            ran: Condvar::new(),
        };
        let mut hears = core::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut hears,
                Some(end),
                None,
                core::ptr::from_ref(&ends).cast_mut().cast()
            ),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut hears),
                core::ptr::null()
            ),
            Z_OK
        );
        *ends.session.lock().unwrap() = Some(session);
        supplied.let_go();
        let mut inside = ends.inside.lock().unwrap();
        while inside.is_none() {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"end".as_ptr()), Z_OK);
            // A put after the listener's end finds no peer, and says so or not.
            let _ = z_put(
                z_session_loan(&other),
                z_view_keyexpr_loan(&key),
                z_bytes_move(&mut payload),
                core::ptr::null(),
            );
            let again = std::time::Duration::from_millis(AGAIN_MS);
            inside = ends.ran.wait_timeout(inside, again).unwrap().0;
        }
        let [time, source, _] = inside.expect("the callback ran");
        drop(inside);
        assert_eq!([time, source], [0, 0], "held by the thread in the callback");
        let here = std::thread::current().id();
        let [time, source, _] = &supplied.lent;
        assert_ne!(time.went_back(), here, "told on the session's thread");
        assert_ne!(source.went_back(), here, "told on the session's thread");
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        drop_session(other);
    }
    drop(port);
}

/// A place lent of a transport holds it past its session and the program's own handle, until the
/// commit that hands back none. Turned red by a loan that holds no transport, or a commit that
/// keeps it.
#[cfg(feature = "app-transport-lend")]
#[test]
fn a_lent_place_holds_its_transport_until_the_last_commit() {
    use wz_capi_pico::app_transport::zext_transport_accepted;
    use wz_capi_pico::receive_place::{
        zext_receive_place_t, zext_transport_receive_commit, zext_transport_receive_lend,
    };
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let session = supplied.session();
        let [.., links] = &supplied.lent;
        let context = links.context() as usize;
        let listener = LISTENERS
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(of, _)| *of == context)
            .expect("the session listens over the transport")
            .1;
        // SAFETY: a live transport, and a place and a link of this frame.
        unsafe {
            let transport = zext_transport_loan(&supplied.transport);
            let mut link: zext_link_t = 0;
            assert_eq!(
                zext_transport_accepted(
                    transport,
                    listener,
                    c"tcp/192.0.2.2:41000".as_ptr(),
                    &mut link
                ),
                Z_OK
            );
            let mut place: zext_receive_place_t = core::mem::zeroed();
            place.struct_size = size_of::<zext_receive_place_t>();
            assert_eq!(
                zext_transport_receive_lend(transport, link, &mut place),
                Z_OK
            );
            supplied.let_go();
            drop_session(session);
            supplied.are_held([false, false, true], "by the place");
            assert_eq!(zext_transport_receive_commit(&mut place, 0), Z_OK);
            assert!(place.data.is_null(), "no place is handed back");
        }
        supplied.are_free();
    }
}

/// A session's region starts at any address, takes the session in exactly what an open asked of it
/// there and refuses a byte less, and is the program's once the session's drop returned, though
/// `z_close` did before. Turned red by a region that asks an alignment, a length that hangs on the
/// address, or an arena reached after its session's drop.
#[cfg(feature = "object-pool-region")]
#[test]
fn a_sessions_region_starts_anywhere_and_is_free_after_its_drop() {
    use wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    use wz_capi_pico::session_region::{
        zext_config_set_session_region, zext_session_region_get_state, zext_session_region_state_t,
        ZEXT_SESSION_REGION_ALIGN, ZEXT_SESSION_REGION_HEAD_BYTES,
    };
    /// The bytes of the region: too few for a session, then what an open asked.
    static BYTES: AtomicUsize = AtomicUsize::new(4096);
    unsafe extern "C" fn bytes(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { out.write(BYTES.load(Ordering::SeqCst)) };
        Z_OK
    }
    fn state(region: &ProgramStorage) -> zext_session_region_state_t {
        let mut state = zext_session_region_state_t {
            struct_size: size_of::<zext_session_region_state_t>(),
            ..Default::default()
        };
        // SAFETY: a region a config was handed.
        let read = unsafe { zext_session_region_get_state(region.at(), &mut state) };
        assert_eq!(read, Z_OK);
        state
    }
    /// The session `supplied` opens over the first `len` bytes of `region`, whose head is zero.
    fn over(
        supplied: &Supplied,
        region: &ProgramStorage,
        len: usize,
    ) -> Result<z_owned_session_t, ZResult> {
        let mut config = supplied.config(LISTEN);
        // SAFETY: a config of this frame and `len` bytes of the test's.
        let named = unsafe {
            zext_config_set_session_region(z_config_loan_mut(&mut config), region.at(), len)
        };
        assert_eq!(named, Z_OK);
        opened(config)
    }
    fn zeroed(from: usize) -> ProgramStorage {
        let region = ProgramStorage::closed_from(bytes, from);
        let start = region.at().cast::<u8>();
        let skipped = start.align_offset(ZEXT_SESSION_REGION_ALIGN);
        // SAFETY: a region's head lies in it.
        unsafe {
            start
                .add(skipped)
                .write_bytes(0, ZEXT_SESSION_REGION_HEAD_BYTES)
        };
        region
    }
    let _program = crate::programs::admit();
    let supplied = Supplied::new(true);
    let short = zeroed(1);
    let refused = over(&supplied, &short, short.bytes()).err();
    assert_eq!(refused, Some(Z_ERR_SYSTEM_OUT_OF_MEMORY));
    let asked = state(&short).asked_bytes;
    BYTES.store(asked, Ordering::SeqCst);
    for from in [1, 8] {
        let region = zeroed(from);
        let refused = over(&supplied, &region, asked - 1).err();
        assert_eq!(refused, Some(Z_ERR_SYSTEM_OUT_OF_MEMORY), "from {from}");
        assert_eq!(state(&region).asked_bytes, asked, "from {from}");
        let mut session = over(&supplied, &region, asked).expect("what an open asked holds it");
        assert_eq!(state(&region).held_bytes, asked, "from {from}");
        // SAFETY: a live session.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        assert_eq!(
            state(&region).held_bytes,
            asked,
            "a closed session holds on"
        );
        drop_session(session);
        assert_eq!(state(&region).held_bytes, 0, "from {from}");
        // SAFETY: nothing lies in the region.
        unsafe { region.take_back() };
    }
}

/// Bytes lent a history start at any address, hold a sample in what the size call answers there,
/// and are the program's from the call of its release on: during the publisher's or the subscriber's
/// undeclare, and before the refusal of a byte fewer returned. Turned red by a history that asks an
/// alignment, or that reaches the bytes it gave back.
#[cfg(feature = "advanced-lent-storage")]
#[test]
fn a_historys_bytes_start_anywhere_and_are_free_from_their_release() {
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_subscriber_move,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use wz_capi_pico::history_storage::{
        zext_advanced_publisher_options_t, zext_advanced_subscriber_options_t,
        zext_advanced_subscriber_storage_size, zext_declare_advanced_publisher,
        zext_declare_advanced_subscriber, zext_history_storage_size, zext_history_storage_t,
        ZEXT_HISTORY_EVICT_OLDEST,
    };
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_loaned_sample_t, z_owned_bytes_t, z_session_loan, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t,
    };
    use wz_host_test_support::program_storage::lies_in_what_it_was_told;
    unsafe extern "C" fn published(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_history_storage_size(1, 0, out) }
    }
    unsafe extern "C" fn held_back(out: *mut usize) -> ZResult {
        // SAFETY: as above.
        unsafe { zext_advanced_subscriber_storage_size(1, 0, out) }
    }
    unsafe extern "C" fn released(_: *mut c_void, context: *mut c_void) {
        // SAFETY: the test's count, which outlives the history.
        unsafe { (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }
    unsafe extern "C" fn hears(_: *const z_loaned_sample_t, _: *mut c_void) {}
    let _program = crate::programs::admit();
    let supplied = Supplied::new(true);
    let session = supplied.session();
    let releases = AtomicUsize::new(0);
    let lent = |bytes, len| zext_history_storage_t {
        bytes,
        len,
        release: Some(released),
        release_context: core::ptr::from_ref(&releases).cast_mut().cast(),
        overflow: ZEXT_HISTORY_EVICT_OLDEST,
        reserved: [0; 7],
    };
    // SAFETY: a live session, values of this frame, and lent bytes that stand until their release.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        let named = z_view_keyexpr_from_str(&mut key, c"demo/storage/history".as_ptr());
        assert_eq!(named, Z_OK);
        lies_in_what_it_was_told(published, Z_EINVAL, |bytes, len| {
            releases.store(0, Ordering::SeqCst);
            let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.cache.is_enabled = true;
            let ext = zext_advanced_publisher_options_t {
                storage: lent(bytes, len),
                ..zext_advanced_publisher_options_t::DEFAULT
            };
            let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
            let declared = zext_declare_advanced_publisher(
                z_session_loan(&session),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
                &ext,
            );
            if declared == Z_OK {
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"".as_ptr()), Z_OK);
                let put = ze_advanced_publisher_put(
                    ze_advanced_publisher_loan(&publisher),
                    z_bytes_move(&mut payload),
                    core::ptr::null_mut(),
                );
                assert_eq!(put, Z_OK);
                assert_eq!(releases.load(Ordering::SeqCst), 0, "held while declared");
                let undeclared =
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
                assert_eq!(undeclared, Z_OK);
            }
            assert_eq!(releases.load(Ordering::SeqCst), 1, "answered {declared}");
            declared
        });
        lies_in_what_it_was_told(held_back, Z_EINVAL, |bytes, len| {
            releases.store(0, Ordering::SeqCst);
            let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            let ext = zext_advanced_subscriber_options_t {
                storage: lent(bytes, len),
                ..zext_advanced_subscriber_options_t::DEFAULT
            };
            let mut closure = core::mem::zeroed();
            let none = core::ptr::null_mut();
            assert_eq!(
                z_closure_sample(&mut closure, Some(hears), None, none),
                Z_OK
            );
            let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
            let declared = zext_declare_advanced_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                &mut options,
                &ext,
            );
            if declared == Z_OK {
                assert_eq!(releases.load(Ordering::SeqCst), 0, "held while declared");
                let undeclared =
                    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
                assert_eq!(undeclared, Z_OK);
            }
            assert_eq!(releases.load(Ordering::SeqCst), 1, "answered {declared}");
            declared
        });
    }
    drop_session(session);
}

/// A replay cache starts at any address, keeps its frames there, and gives the program's bytes back at
/// its drop. Turned red by a cache that reads its storage after its drop or writes past it, or one
/// that takes a byte fewer than it said.
#[cfg(feature = "replay-cache")]
#[test]
fn a_replay_caches_bytes_start_anywhere_and_are_free_after_its_drop() {
    use wz_capi_pico::replay_publisher::{
        zext_owned_replay_publisher_t, zext_replay_publisher_drop, zext_replay_publisher_loan,
        zext_replay_publisher_move, zext_replay_publisher_new_in, zext_replay_publisher_record,
        zext_replay_publisher_storage_size, zext_replay_shape_t,
    };
    use wz_capi_pico::{
        z_declare_publisher, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
        z_session_loan, z_undeclare_publisher, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t,
    };
    use wz_host_test_support::program_storage::lies_in_what_it_was_told;
    const SHAPE: zext_replay_shape_t = zext_replay_shape_t {
        struct_size: core::mem::size_of::<zext_replay_shape_t>(),
        frame_max: 5,
        depth: 2,
        instances: 1,
    };
    unsafe extern "C" fn cached(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_replay_publisher_storage_size(&SHAPE, out) }
    }
    let _program = crate::programs::admit();
    let supplied = Supplied::new(true);
    let session = supplied.session();
    // SAFETY: a live session, values of this frame, and a cache dropped before each call answers.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        let named = z_view_keyexpr_from_str(&mut key, c"demo/storage/cache".as_ptr());
        assert_eq!(named, Z_OK);
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        let on = z_session_loan(&session);
        let key = z_view_keyexpr_loan(&key);
        let declared = z_declare_publisher(on, &mut publisher, key, core::ptr::null());
        assert_eq!(declared, Z_OK);
        lies_in_what_it_was_told(cached, Z_EINVAL, |bytes, len| {
            let mut cache: zext_owned_replay_publisher_t = core::mem::zeroed();
            let made = zext_replay_publisher_new_in(
                &mut cache,
                bytes,
                len,
                on,
                z_publisher_loan(&publisher),
                &SHAPE,
                core::ptr::null_mut(),
            );
            if made != Z_OK {
                return made;
            }
            for at in 0..3 {
                let loan = zext_replay_publisher_loan(&cache);
                let recorded = zext_replay_publisher_record(loan, 0, at, b"frame".as_ptr(), 5);
                assert_eq!(recorded, Z_OK);
            }
            zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
            made
        });
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
    }
    drop_session(session);
}

/// The storage of a supervisor of two streams and cells of eight bytes.
#[cfg(feature = "e2e-supervision")]
unsafe extern "C" fn two_streams(out: *mut usize) -> ZResult {
    // SAFETY: the storage's own count.
    unsafe { wz_capi_pico::stream_supervision::zext_stream_supervisor_storage_size(2, 8, out) }
}

/// A supervisor's table starts at any address, holds each of its streams and what the last of them
/// carried, and is the program's again from the supervisor's drop. Turned red by rows laid at the
/// address given, a cell past the storage, or a supervisor that reads its table after its drop.
#[cfg(feature = "e2e-supervision")]
#[test]
fn a_supervisors_table_starts_anywhere_and_is_free_after_its_drop() {
    use wz_capi_pico::stream_supervision::{
        zext_owned_stream_supervisor_t, zext_stream_supervisor_add, zext_stream_supervisor_drop,
        zext_stream_supervisor_loan, zext_stream_supervisor_loan_mut, zext_stream_supervisor_move,
        zext_stream_supervisor_new_in, zext_stream_supervisor_poll,
        zext_stream_supervisor_received,
    };
    use wz_host_test_support::program_storage::lies_in_what_it_was_told;
    let _program = crate::programs::admit();
    // SAFETY: the supervisor is dropped before each call answers.
    unsafe {
        lies_in_what_it_was_told(two_streams, Z_EINVAL, |bytes, len| {
            let mut supervisor: zext_owned_stream_supervisor_t = core::mem::zeroed();
            let library = core::ptr::null();
            let made = zext_stream_supervisor_new_in(&mut supervisor, bytes, len, 2, 8, 0, library);
            if made != Z_OK {
                return made;
            }
            for sender in 0..2 {
                let mut stream = u32::MAX;
                let setup = zext_stream_supervisor_loan_mut(&mut supervisor);
                let added = zext_stream_supervisor_add(setup, 1_000, 2, sender, true, &mut stream);
                assert_eq!((added, stream), (Z_OK, sender));
                let payload = [0xC3u8; 8];
                assert_eq!(
                    zext_stream_supervisor_received(setup, stream, payload.as_ptr(), 8),
                    Z_OK
                );
            }
            let mut lost = usize::MAX;
            assert_eq!(
                zext_stream_supervisor_poll(zext_stream_supervisor_loan(&supervisor), &mut lost),
                Z_OK
            );
            assert_eq!(lost, 0);
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut supervisor));
            made
        });
    }
}

/// A stream supervisor holds the time base it judges by until its drop. Turned red by a supervisor
/// that borrows it, or keeps it.
#[cfg(feature = "e2e-supervision")]
#[test]
fn a_stream_supervisor_holds_its_time_base_until_its_drop() {
    use wz_capi_pico::stream_supervision::{
        zext_owned_stream_supervisor_t, zext_stream_supervisor_drop, zext_stream_supervisor_loan,
        zext_stream_supervisor_move, zext_stream_supervisor_new_in, zext_stream_supervisor_poll,
    };
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let table = ProgramStorage::of(two_streams);
        // SAFETY: a storage of this frame, which outlives the supervisor.
        unsafe {
            let mut supervisor: zext_owned_stream_supervisor_t = core::mem::zeroed();
            assert_eq!(
                zext_stream_supervisor_new_in(
                    &mut supervisor,
                    table.at(),
                    table.bytes(),
                    2,
                    8,
                    0,
                    supplied.time().cast(),
                ),
                Z_OK
            );
            supplied.let_go();
            supplied.are_held([true, false, false], "by the supervisor");
            let mut lost = 0;
            assert_eq!(
                zext_stream_supervisor_poll(zext_stream_supervisor_loan(&supervisor), &mut lost),
                Z_OK
            );
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut supervisor));
        }
        supplied.are_free();
    }
}

/// A transfer receiver holds the time base it judges silence by until its drop. Turned red by a
/// receiver that borrows it, or keeps it.
#[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
#[test]
fn a_transfer_receiver_holds_its_time_base_until_its_drop() {
    use wz_capi_pico::transfer_receiver::{
        zext_transfer_receiver_drop, zext_transfer_receiver_loan, zext_transfer_receiver_move,
        zext_transfer_receiver_poll,
    };
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut storage = Vec::new();
        // SAFETY: a storage of this frame, which outlives the receiver.
        unsafe {
            let mut receiver =
                super::transfer_doors::receiver_on(&mut storage, supplied.time().cast());
            supplied.let_go();
            supplied.are_held([true, false, false], "by the receiver");
            let mut ended = 0;
            assert_eq!(
                zext_transfer_receiver_poll(zext_transfer_receiver_loan(&receiver), &mut ended),
                Z_OK
            );
            zext_transfer_receiver_drop(zext_transfer_receiver_move(&mut receiver));
        }
        supplied.are_free();
    }
}

/// A transfer endpoint bound with a time base holds it until its drop, whatever its session runs on.
/// Turned red by a binding that borrows it, or one kept past its endpoint.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
#[test]
fn a_bound_transfer_endpoint_holds_its_time_base_until_its_drop() {
    use wz_capi_pico::transfer_endpoint::{
        zext_owned_transfer_endpoint_t, zext_transfer_endpoint_bind, zext_transfer_endpoint_drive,
        zext_transfer_endpoint_drop, zext_transfer_endpoint_loan, zext_transfer_endpoint_move,
        zext_transfer_endpoint_new_in, zext_transfer_endpoint_options_t,
        zext_transfer_endpoint_shape_t,
    };
    use wz_capi_pico::z_session_loan;
    /// A protocol of pieces alone, put to the one key of its channel.
    const PROTOCOL: &CStr = cr#"{"name":"streamed","transfer":{
        "layouts":{"part":{"record":[{"name":"id","bytes":1},
            {"name":"bytes","bytes":4},{"name":"from","bytes":4}]}},
        "channels":{"parts":{"layout":"part","classes":{
            "piece":{"roles":{"id":"id","total":"bytes","offset":"from"}}}}}}}"#;
    const PLACE_BYTES: usize = 256;
    /// The header's `zext_transfer_binding_options_t`, which the crate names in its C ABI alone.
    #[repr(C)]
    struct Binding {
        struct_size: usize,
        #[cfg(target_pointer_width = "32")]
        reserved_size: u32,
        time_base: *const zext_loaned_time_base_t,
    }
    let _program = crate::programs::admit();
    // The session's own objects, which outlive it.
    let mut under = Supplied::new(true);
    let session = under.session();
    under.let_go();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut storage = [0u8; PLACE_BYTES];
        // SAFETY: a storage of this frame, which outlives the endpoint, and a live session.
        unsafe {
            let shape = zext_transfer_endpoint_shape_t {
                messages: 1,
                receivers: 1,
                places: 1,
                place_bytes: PLACE_BYTES,
                ..zext_transfer_endpoint_shape_t::default()
            };
            let options = zext_transfer_endpoint_options_t {
                me: 7,
                piece_bytes: 64,
                continues: 1,
                ..zext_transfer_endpoint_options_t::default()
            };
            let mut endpoint: zext_owned_transfer_endpoint_t = core::mem::zeroed();
            assert_eq!(
                zext_transfer_endpoint_new_in(
                    &mut endpoint,
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape,
                    PROTOCOL.as_ptr(),
                    &options,
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            let binding = Binding {
                struct_size: size_of::<Binding>(),
                #[cfg(target_pointer_width = "32")]
                reserved_size: 0,
                time_base: supplied.time(),
            };
            let keys = [c"demo/storage/stream".as_ptr()];
            assert_eq!(
                zext_transfer_endpoint_bind(
                    zext_transfer_endpoint_loan(&endpoint),
                    z_session_loan(&session),
                    keys.as_ptr(),
                    keys.len(),
                    core::ptr::from_ref(&binding).cast(),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            supplied.let_go();
            supplied.are_held([true, false, false], "by the binding");
            assert_eq!(
                zext_transfer_endpoint_drive(
                    zext_transfer_endpoint_loan(&endpoint),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
            zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut endpoint));
        }
        supplied.are_free();
    }
    drop_session(session);
    under.are_free();
}

/// Replay subscribers of two publishers, on a session that holds back what comes before the first
/// answer.
#[cfg(all(
    feature = "replay-cache",
    feature = "e2e-receiver",
    feature = "config-policy"
))]
mod replaying {
    use super::*;
    use wz_capi_pico::closures::{
        zext_closure_replay_sample, zext_closure_replay_sample_move,
        zext_owned_closure_replay_sample_t, zext_replay_sample_t as SampleEvent,
    };
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::e2e_receiver::{
        zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
        zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
    };
    use wz_capi_pico::replay_subscriber::{
        zext_owned_replay_subscriber_t, zext_replay_subscriber_drop, zext_replay_subscriber_loan,
        zext_replay_subscriber_move, zext_replay_subscriber_new_in,
        zext_replay_subscriber_options_default, zext_replay_subscriber_options_t,
        zext_replay_subscriber_poll, zext_replay_subscriber_storage_size,
    };
    use wz_capi_pico::result::{Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE};
    use wz_capi_pico::{
        z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    };
    use wz_host_test_support::program_storage::{lies_in_what_it_was_told, ProgramStorage};

    const PROFILE: &CStr = cr#"{
      "name": "replay-storage",
      "fields": [{"name": "crc", "bytes": 4}, {"name": "counter", "bytes": 2},
                 {"name": "length", "bytes": 2}],
      "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
              "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
              "cover": ["counter", "length", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 60000}
    }"#;

    unsafe extern "C" fn on_sample(_: *const SampleEvent, _: *mut c_void) {}

    /// The options of every subscriber here, by the library's own clock.
    fn options() -> zext_replay_subscriber_options_t {
        // SAFETY: a struct of this frame, all zero but its size.
        unsafe {
            let mut options: zext_replay_subscriber_options_t = core::mem::zeroed();
            options.struct_size = size_of::<zext_replay_subscriber_options_t>();
            zext_replay_subscriber_options_default(&mut options);
            options.slot_count = 2;
            options.held_count = 2;
            options.held_cell = 16;
            options.depth = 4;
            options.progress_ms = 100;
            options.round_ms = 1000;
            options
        }
    }

    unsafe extern "C" fn subscribed(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_replay_subscriber_storage_size(&options(), out) }
    }

    /// The session, on `under`'s objects.
    fn session(under: &mut Supplied) -> z_owned_session_t {
        let mut config = under.config(LISTEN);
        for (policy, value) in [
            (c"targeted-query", c"on"),
            (c"replay-reply-shape", c"frame-per-sample"),
            (c"replay-live-before-answer", c"hold-back"),
        ] {
            // SAFETY: a config of this frame.
            let stated = unsafe {
                zext_config_set_policy(
                    z_config_loan_mut(&mut config),
                    policy.as_ptr(),
                    value.as_ptr(),
                )
            };
            // A build that carries one value of a policy names no other.
            assert!(
                stated == Z_OK || stated == Z_ERR_CONFIG_INVALID_VALUE,
                "{policy:?}: {stated}"
            );
        }
        opened(config).expect("the session opens")
    }

    /// The subscriber made in the `len` bytes at `bytes`, which hold it until it is dropped, or the
    /// code of its refusal.
    unsafe fn made(
        session: &z_owned_session_t,
        (bytes, len): (*mut c_void, usize),
        options: &zext_replay_subscriber_options_t,
    ) -> Result<zext_owned_replay_subscriber_t, ZResult> {
        // SAFETY: every pointer is to a live value of this frame, and the storage is the caller's.
        unsafe {
            let mut judging: zext_e2e_receiver_options_t = core::mem::zeroed();
            judging.struct_size = size_of::<zext_e2e_receiver_options_t>();
            zext_e2e_receiver_options_default(&mut judging);
            judging.streams = 1;
            let mut judge: zext_owned_e2e_receiver_t = core::mem::zeroed();
            let none = core::ptr::null_mut();
            assert_eq!(
                zext_e2e_receiver_new(
                    &mut judge,
                    PROFILE.as_ptr(),
                    core::ptr::null(),
                    &judging,
                    none,
                ),
                Z_OK
            );
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/storage/replay".as_ptr()),
                Z_OK
            );
            let mut hears: zext_owned_closure_replay_sample_t = core::mem::zeroed();
            let none = core::ptr::null_mut();
            assert_eq!(
                zext_closure_replay_sample(&mut hears, Some(on_sample), None, none),
                Z_OK
            );
            let mut subscriber: zext_owned_replay_subscriber_t = core::mem::zeroed();
            let answer = zext_replay_subscriber_new_in(
                &mut subscriber,
                bytes,
                len,
                z_session_loan(session),
                z_view_keyexpr_loan(&key),
                c"/ask".as_ptr(),
                zext_e2e_receiver_move(&mut judge),
                zext_closure_replay_sample_move(&mut hears),
                options,
            );
            if answer == Z_OK {
                Ok(subscriber)
            } else {
                Err(answer)
            }
        }
    }

    fn read_and_drop(mut subscriber: zext_owned_replay_subscriber_t) {
        // SAFETY: a live subscriber, dropped once.
        unsafe {
            assert_eq!(
                zext_replay_subscriber_poll(zext_replay_subscriber_loan(&subscriber)),
                Z_OK
            );
            zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut subscriber));
        }
    }

    /// A replay subscriber starts at any address, keeps its publishers and what it holds back there,
    /// and gives the program's bytes back at its drop. Turned red by a subscriber that reads its
    /// storage after its drop or writes past it, or one that takes a byte fewer than it said.
    #[test]
    fn a_replay_subscribers_bytes_start_anywhere_and_are_free_after_its_drop() {
        let _program = crate::programs::admit();
        let mut under = Supplied::new(true);
        let session = session(&mut under);
        under.let_go();
        let lay = |bytes, len| {
            // SAFETY: the subscriber is dropped before this answers.
            match unsafe { made(&session, (bytes, len), &options()) } {
                Ok(subscriber) => {
                    read_and_drop(subscriber);
                    Z_OK
                }
                Err(code) => code,
            }
        };
        // SAFETY: nothing lies in the storage once `lay` answered.
        unsafe { lies_in_what_it_was_told(subscribed, Z_EINVAL, lay) };
        drop_session(session);
        under.are_free();
    }

    /// A replay subscriber holds the time base its rounds run on until its drop, whatever its session
    /// runs on. Turned red by a subscriber that borrows it, or keeps it.
    #[test]
    fn a_replay_subscriber_holds_its_time_base_until_its_drop() {
        let _program = crate::programs::admit();
        // The session's own objects, which outlive it.
        let mut under = Supplied::new(true);
        let session = session(&mut under);
        under.let_go();
        for told in TOLD {
            let mut supplied = Supplied::new(told);
            let storage = ProgramStorage::of(subscribed);
            let mut options = options();
            options.time_base = supplied.time().cast();
            // SAFETY: the storage outlives the subscriber.
            let subscriber =
                unsafe { made(&session, (storage.at(), storage.bytes()), &options) }.expect("made");
            supplied.let_go();
            supplied.are_held([true, false, false], "by the subscriber");
            read_and_drop(subscriber);
            supplied.are_free();
        }
        drop_session(session);
        under.are_free();
    }
}

/// A program of one thread that drops a session while another is open, the peer of its link: the
/// dropped session stands, holding what it ran on, as nothing has read that peer to its end, and lets
/// go by the drop of the last session at the latest. Turned red by a session that stands past the
/// program's last one; the CONTROL by one that lets go at its drop.
#[cfg(all(
    feature = "single-thread",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn a_session_dropped_beside_another_lets_go_by_the_last_sessions_drop() {
    use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
    use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
    use wz_capi_pico::{z_session_loan, Z_CONFIG_CONNECT_KEY};
    /// The most steps of both sessions until their link is up, each of which waits for input.
    const STEPS: usize = 256;
    const STEP_MS: u32 = 10;
    /// Whether a link of `session` is up after a step of it.
    unsafe fn up_after_a_step(session: &z_owned_session_t) -> bool {
        let mut report = zext_session_step_report_t::default();
        // SAFETY: a live session, on its drive thread, and a report of this frame.
        let stepped = unsafe { zext_session_step(z_session_loan(session), STEP_MS, &mut report) };
        assert_eq!(stepped, Z_OK);
        report.faces_up > 0
    }
    let _program = crate::programs::admit();
    for told in TOLD {
        let (port, locator) = on_the_loopback();
        let mut supplied = Supplied::new(told);
        let mut config = supplied.config_on_the_host(&locator);
        // SAFETY: configs of this frame and live sessions.
        unsafe {
            assert_eq!(
                zext_config_set_drive(z_config_loan_mut(&mut config), ZEXT_DRIVE_APPLICATION),
                Z_OK
            );
            let first = opened(config).expect("the listener opens");
            supplied.let_go();
            let mut dials: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut dials), Z_OK);
            let loaned = z_config_loan_mut(&mut dials);
            for (key, value) in [
                (MULTICAST_SCOUTING_KEY, c"false"),
                (Z_CONFIG_CONNECT_KEY, locator.as_c_str()),
            ] {
                assert_eq!(zp_config_insert(loaned, key, value.as_ptr()), Z_OK);
            }
            // Its open begins the dial and leaves the rest to the steps, as this thread steps its
            // peer too.
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
            let second = opened(dials).expect("the dialler opens");
            let up = (0..STEPS).any(|_| {
                let listener = up_after_a_step(&first);
                up_after_a_step(&second) && listener
            });
            assert!(up, "the link came up in {STEPS} steps");
            drop_session(first);
            supplied.are_held([true, true, false], "CONTROL: by the session that stands");
            drop_session(second);
        }
        supplied.are_free();
        drop(port);
    }
}

/// A table's drop may give the storage to another object at once: the time base made there is a live
/// one, read through its own table, and told of in its turn. Turned red by a drop called before the
/// library is done with the storage, which would write over the object just made.
#[test]
fn a_drop_may_give_its_storage_to_another_object() {
    struct Again {
        storage: ProgramStorage,
        next: Mutex<Option<zext_owned_time_base_t>>,
        drops: AtomicUsize,
    }
    unsafe extern "C" fn reads(_: *mut c_void) -> u64 {
        7
    }
    unsafe extern "C" fn again(context: *mut c_void) {
        // SAFETY: the test's own, which outlives both objects.
        let this = unsafe { &*context.cast_const().cast::<Again>() };
        if this.drops.fetch_add(1, Ordering::SeqCst) == 0 {
            *this.next.lock().unwrap() = Some(laid(this));
        }
    }
    fn laid(this: &Again) -> zext_owned_time_base_t {
        let calls = zext_time_base_t {
            struct_size: size_of::<zext_time_base_t>(),
            context: core::ptr::from_ref(this).cast_mut().cast(),
            now_ns: Some(reads),
            drop: Some(again),
        };
        // SAFETY: a zeroed handle is the gravestone; the storage holds no object now.
        unsafe {
            let mut made: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_time_base_new_in(&mut made, this.storage.at(), this.storage.bytes(), &calls),
                Z_OK
            );
            made
        }
    }
    let _program = crate::programs::admit();
    let this = Again {
        storage: ProgramStorage::of(zext_time_base_storage_size),
        next: Mutex::new(None),
        drops: AtomicUsize::new(0),
    };
    let mut first = laid(&this);
    // SAFETY: handles of this frame, each dropped once, and a config of this frame.
    unsafe {
        zext_time_base_drop(zext_time_base_move(&mut first));
        assert_eq!(this.drops.load(Ordering::SeqCst), 1);
        let mut second = this.next.lock().unwrap().take().expect("laid in the drop");
        let mut config = listening(LISTEN);
        assert_eq!(
            zext_config_set_time_base(z_config_loan_mut(&mut config), zext_time_base_loan(&second)),
            Z_OK
        );
        zext_time_base_drop(zext_time_base_move(&mut second));
        assert_eq!(this.drops.load(Ordering::SeqCst), 1, "the config holds it");
        drop_config(config);
        assert_eq!(this.drops.load(Ordering::SeqCst), 2);
    }
}
