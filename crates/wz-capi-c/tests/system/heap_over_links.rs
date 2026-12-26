// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a put over a link of the host allocates once its session is open, by the kind of the link,
//! and what a task and a scout of the host allocate.
//!
//! What a session allocates for its operations is read in the simulated world
//! (`src/heap_after_open.rs`), whose links are none of the host's; here a link's own reader and
//! writer are the subject.
//!
//! An executable of its own, beside the crate's one of the tests of the host. The sessions run on
//! threads of their own, so a reading counts the whole process through its one global allocator, and
//! a session that another test of the same process holds open would be counted with it. The two
//! tests here hold [`ALONE`] for the same reason.
#![cfg(all(feature = "os-host", feature = "peer"))]

use wz_test_panics as _;

use std::ffi::{c_void, CStr, CString};
use std::io::Write as _;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, PoisonError};

use wz_capi_c::abi::*;
use wz_capi_c::bytes::*;
use wz_capi_c::config::*;
use wz_capi_c::keyexpr::*;
use wz_capi_c::publisher::*;
use wz_capi_c::put::*;
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::*;
use wz_capi_c::sub::*;
use wz_capi_c::task::*;
use wz_host_test_support::heap_count::{uncounted, CountedHeap, Families, Whose};
use wz_host_test_support::localhost_cert_key_pem;
use wz_host_test_support::stall::until;

#[global_allocator]
static HEAP: CountedHeap = CountedHeap;

/// Held by the test that counts.
static ALONE: Mutex<()> = Mutex::new(());

const DATA: &CStr = c"noheap/data";
const SMALL: &[u8] = b"12345678";

/// Entries of a config: each a key and its JSON5 value.
type Entries = [(&'static str, String)];

static HEARD: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn hear(_: *const z_loaned_sample_t, _: *mut c_void) {
    HEARD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn end_at_once(_: *mut c_void) -> *mut c_void {
    null_mut()
}

/// The moved form of an owned value: the same address.
fn mv<Owned, Moved>(owned: &mut Owned) -> *mut Moved {
    (owned as *mut Owned).cast()
}

#[track_caller]
fn ok(rc: i8) {
    assert_eq!(rc, Z_OK, "the door takes its call");
}

unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    ok(z_view_keyexpr_from_str(&mut view, key.as_ptr()));
    view
}

/// A session in `mode` that looks for nobody, listening at `listen` or dialling `connect`, with the
/// entries `given`.
unsafe fn open(
    mode: &str,
    listen: Option<&str>,
    connect: Option<&str>,
    given: &Entries,
) -> z_owned_session_t {
    let mut entries = vec![
        ("scouting/multicast/enabled", "false".to_owned()),
        ("mode", format!("{mode:?}")),
    ];
    // The one that dials listens nowhere, a peer's default being a port of every address.
    entries.push(("listen/endpoints", format!("{:?}", listen.as_slice())));
    entries.extend(connect.map(|at| ("connect/endpoints", format!("[{at:?}]"))));
    entries.extend_from_slice(given);
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    ok(z_config_default(&mut cfg));
    for (key, value) in &entries {
        let key = CString::new(*key).expect("a key with no NUL");
        let value = CString::new(value.as_str()).expect("a value with no NUL");
        ok(zc_config_insert_json5(
            z_config_loan_mut(&mut cfg),
            key.as_ptr(),
            value.as_ptr(),
        ));
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    ok(z_open(&mut session, mv(&mut cfg), null()));
    session
}

unsafe fn close(mut session: z_owned_session_t) {
    ok(z_close(z_session_loan_mut(&mut session), null_mut()));
    z_session_drop(mv(&mut session));
}

/// `at` as `listener` is reached there: its port 0 the one the host gave it.
unsafe fn reached(listener: &z_owned_session_t, at: &str) -> String {
    let Some((address, facts)) = at.split_once(":0") else {
        return at.to_owned();
    };
    let locators = info_locators(z_session_loan(listener)).expect("a session");
    let port = locators
        .iter()
        .filter_map(|locator| locator.rsplit_once(':'))
        .map(|(_, port)| port.split(|c: char| !c.is_ascii_digit()).next())
        .find_map(|port| port?.parse::<u16>().ok())
        .unwrap_or_else(|| panic!("the port {at} was given: {locators:?}"));
    assert_ne!(port, 0, "the port the host gave");
    format!("{address}:{port}{facts}")
}

unsafe fn subscribe(session: &z_owned_session_t) -> z_owned_subscriber_t {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(hear), None, null_mut());
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    ok(z_declare_subscriber(
        z_session_loan(session),
        &mut subscriber,
        z_view_keyexpr_loan(&view(DATA)),
        mv(&mut closure),
        null_mut(),
    ));
    subscriber
}

/// Put from `session`, a payload that is not counted, delivered whatever the link holds.
unsafe fn put(session: &z_owned_session_t) {
    let mut bytes = uncounted(|| {
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        ok(z_bytes_copy_from_buf(
            &mut bytes,
            SMALL.as_ptr(),
            SMALL.len(),
        ));
        bytes
    });
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    ok(z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&view(DATA)),
        mv(&mut bytes),
        &mut options,
    ));
}

/// The kinds of link, each read over a session pair of its own.
struct Links(Families);

impl Links {
    /// A put from `sending` heard by `hearing`, read as `name`, held at none where `hold`; then the
    /// two closed.
    unsafe fn read(
        &mut self,
        hold: bool,
        name: &str,
        hearing: z_owned_session_t,
        sending: z_owned_session_t,
    ) {
        let mut subscriber = subscribe(&hearing);
        // The subscriber's declaration is on its way to the one that puts, which sends nothing
        // before it has come.
        let heard = HEARD.load(SeqCst);
        until(format!("the first put over {name}"), || {
            put(&sending);
            HEARD.load(SeqCst) > heard
        });
        let round = || {
            let heard = HEARD.load(SeqCst);
            put(&sending);
            until("a put to be heard", || HEARD.load(SeqCst) > heard);
        };
        if hold {
            self.0.held(name, round);
        } else {
            self.0.count(name, round);
        }
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
        close(sending);
        close(hearing);
    }

    /// The puts of a peer over the link it dialled to another that listens at `at`. Neither is south
    /// of the other, so neither becomes a node, whose router takes blocks for what it hands on.
    unsafe fn dialled(
        &mut self,
        hold: bool,
        name: &str,
        at: &str,
        hub: &Entries,
        dialler: &Entries,
    ) {
        if hold || self.0.wide() {
            let hub = open("peer", Some(at), None, hub);
            let dialler = open("peer", None, Some(&reached(&hub, at)), dialler);
            self.read(hold, name, hub, dialler);
        }
    }

    /// The puts of one member of a group, heard by another.
    #[cfg(feature = "multicast-transport")]
    unsafe fn group(&mut self) {
        let at = "udp/224.0.0.224:0#iface=127.0.0.1";
        let hearing = open("peer", Some(at), None, &[]);
        let sending = open("peer", Some(&reached(&hearing, at)), None, &[]);
        self.read(true, "link-group", hearing, sending);
    }

    /// A thread of the program's, which ends at once.
    unsafe fn task(&mut self) {
        self.0.count("task", || {
            let mut task: z_owned_task_t = std::mem::zeroed();
            ok(z_task_init(
                &mut task,
                null(),
                Some(end_at_once),
                null_mut(),
            ));
            ok(z_task_join(mv(&mut task)));
        });
    }

    /// A scout of its shortest time, which no node answers.
    #[cfg(feature = "scout")]
    unsafe fn scout(&mut self) {
        use wz_capi_c::scout::*;
        unsafe extern "C" fn told(_: *mut z_loaned_hello_t, _: *mut c_void) {}
        self.0.count("scout", || {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            ok(z_config_default(&mut cfg));
            let mut closure: z_owned_closure_hello_t = std::mem::zeroed();
            z_closure_hello(&mut closure, Some(told), None, null_mut());
            let mut options: z_scout_options_t = std::mem::zeroed();
            z_scout_options_default(&mut options);
            options.timeout_ms = 1;
            ok(z_scout(mv(&mut cfg), mv(&mut closure), &options));
        });
    }
}

fn file_of(text: &str) -> (tempfile::NamedTempFile, String) {
    let mut file = tempfile::NamedTempFile::new().expect("a temp file");
    file.write_all(text.as_bytes())
        .expect("the file is written");
    let path = format!("{:?}", file.path().to_str().expect("a utf-8 path"));
    (file, path)
}

/// A put over a stream, a datagram, a frame or a group of the host allocates nothing at either end once the
/// two are open. Turned red by a reader or a writer of one of these links that takes a block for what
/// it carries.
#[test]
fn a_put_over_a_link_allocates_nothing_after_open() {
    read(false);
}

/// The reading of every link, one line each.
#[test]
#[ignore = "reads the links that allocate too, for their figures; run with --nocapture"]
fn allocations_over_each_link_are_counted() {
    read(true);
}

fn read(wide: bool) {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut links = Links(Families::new(Whose::Process, wide));
    // SAFETY: every value is made by its door and dropped or closed once.
    unsafe {
        links.task();
        #[cfg(feature = "scout")]
        links.scout();
        links.dialled(true, "link-tcp", "tcp/127.0.0.1:0", &[], &[]);
        links.dialled(true, "link-udp", "udp/127.0.0.1:0", &[], &[]);
        #[cfg(feature = "transport_ws")]
        links.dialled(true, "link-ws", "ws/127.0.0.1:0", &[], &[]);
        #[cfg(all(unix, feature = "transport_unixsock-stream"))]
        {
            let dir = tempfile::tempdir().expect("a temp dir");
            let path = dir.path().join("hub.sock");
            let at = format!("unixsock-stream/{}", path.to_str().expect("a utf-8 path"));
            links.dialled(true, "link-unixsock", &at, &[], &[]);
        }
        let (cert, key) = localhost_cert_key_pem();
        let ((_cert, cert), (_key, key)) = (file_of(&cert), file_of(&key));
        let hub = [
            ("transport/link/tls/listen_certificate", cert.clone()),
            ("transport/link/tls/listen_private_key", key),
        ];
        let dialler = [("transport/link/tls/root_ca_certificate", cert)];
        // A build with neither link reads none.
        let secured: &[(&str, &str)] = &[
            #[cfg(feature = "transport_tls")]
            ("link-tls", "tls/localhost:0"),
            #[cfg(feature = "transport_quic")]
            ("link-quic", "quic/localhost:0"),
        ];
        for (name, at) in secured {
            links.dialled(false, name, at, &hub, &dialler);
        }
        #[cfg(feature = "multicast-transport")]
        links.group();
    }
    links.0.end();
}
