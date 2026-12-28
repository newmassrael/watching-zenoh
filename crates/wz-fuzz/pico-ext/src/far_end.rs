// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of the library and the far end of its one link, for the targets whose doors take a
//! session: the session dials over a transport the program supplies (`zext_transport_*`), opened
//! with the entities a target declares into it (`zext_open`), driven by the program
//! (`zext_config_set_drive`, stepped with `zext_session_step`) and timed by a time base whose time
//! only the target moves (`zext_time_base_*`), so one input takes one path every run.
//!
//! The far end answers each dial's handshake from inside the program's `send`, as a stack that
//! delivers at once does (the InitAck and the OpenAck of `wz_session_wire_fixtures::opening`, the
//! OpenAck announcing a lease of [`LEASE_MS`] so the link outlives the time the target moves short
//! of it), and every byte a target writes reaches the session through `zext_transport_received`, the door a
//! program hands its link's bytes to: a network message inside a Frame the far end numbers in turn
//! ([`FarEnd::message`]), or a transport message as it is ([`FarEnd::raw`]).
//!
//! What the far end holds whatever the input: the handshake opens the session (a failure is the
//! harness's, and every input shows it); every call of the program's answers a code its
//! documentation states; every link the session opens on the program ends there exactly once,
//! closed on it by the session or ended by the program (`zext_transport_failed`), and one the
//! program ended is never closed on it (`NoCloseOnGone` in `docs/formal/app-transport`); no call
//! reaches the program after its `drop(context)`, and that drop runs once, once the session and the
//! program let the transport go.

use std::collections::HashSet;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wz_capi_pico::app_transport::*;
use wz_capi_pico::config_policy::zext_config_set_policy;
use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use wz_capi_pico::link_cause::zext_link_cause_t;
use wz_capi_pico::open_declared::{
    zext_close, zext_close_options_t, zext_declaration_t, zext_open, zext_open_options_t,
    ZEXT_CLOSE_CONTINUE, ZEXT_CLOSE_PENDING_END, ZEXT_OPEN_START_NOW,
};
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_LINK_CLOSED, ZEXT_ERR_LINK_FULL, ZEXT_ERR_LINK_UNKNOWN, ZEXT_ERR_UNSUPPORTED,
    Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SESSION_CLOSED, Z_OK,
};
use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::time_base::*;
use wz_capi_pico::zid::z_id_t;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_loaned_session_t, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_CONNECT_KEY,
};
use wz_session_wire_fixtures::opening::{handshake_replies, BATCH};
use wz_session_wire_fixtures::FIXTURE_LISTENER_ZID;

use crate::stated;

/// The far end's locator. Synthetic: no socket is opened for it.
const AT: &CStr = c"tcp/192.0.2.100:7447";

/// The lease the far end's OpenAck announces, in milliseconds.
pub const LEASE_MS: u64 = 10_000;

/// Where the program's time starts, in nanoseconds: far enough from zero that no deadline
/// computed back from it wraps.
const START_NS: u64 = 1_000_000_000;

/// How long the program's drop is waited for once everything let the transport go.
const DROP_WAIT: Duration = Duration::from_secs(10);

/// The header byte of a reliable Frame and of a best-effort one (`Frame`, id 0x05, its R flag
/// 0x20), as zenoh writes them.
const FRAME_RELIABLE: u8 = 0x25;
const FRAME_BEST_EFFORT: u8 = 0x05;

/// The far end's node, as `z_id_t` holds it: the fixture's four bytes, the rest zero.
pub fn far_zid() -> z_id_t {
    let mut id = [0u8; 16];
    id[..FIXTURE_LISTENER_ZID.len()].copy_from_slice(&FIXTURE_LISTENER_ZID);
    z_id_t { id }
}

/// `value` as zenoh's variable-length integer.
pub fn vle(mut value: u64, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7F) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// What the far end answers a dial's handshake with: the InitAck, and an OpenAck announcing
/// [`LEASE_MS`] and an initial sequence number of 0.
fn handshake() -> Vec<Vec<u8>> {
    let [init_ack, open_ack] = handshake_replies();
    let mut ack = vec![open_ack[0]];
    vle(LEASE_MS, &mut ack);
    ack.push(0);
    vec![init_ack, ack]
}

/// The far end the program's stack reaches, and what the session asked of the program.
struct Far {
    /// The program's own transport, for the calls made from inside its `send`.
    transport: AtomicUsize,
    /// The link the session dialled last.
    link: AtomicU64,
    /// The replies the far end still owes the link it was dialled on last, in order.
    replies: Mutex<Vec<Vec<u8>>>,
    opens: AtomicUsize,
    /// How each link the session dialled ended on the program, each close recorded before it
    /// returns.
    links: Mutex<LinkLedger>,
    drops: AtomicUsize,
    dropped: AtomicBool,
}

impl Far {
    fn loan(&self) -> *const zext_loaned_transport_t {
        // SAFETY: the address of the program's owned transport, which outlives every call.
        unsafe {
            zext_transport_loan(
                self.transport.load(Ordering::SeqCst) as *const zext_owned_transport_t
            )
        }
    }

    fn called(&self, what: &str) {
        assert!(
            !self.dropped.load(Ordering::SeqCst),
            "the program's {what} was called after its drop"
        );
    }

    fn ledger(&self) -> std::sync::MutexGuard<'_, LinkLedger> {
        self.links.lock().expect("the links' ledger")
    }
}

/// The links the session dialled on the program, and how each ended there: closed by the session
/// (the program's `close`) or ended by the program (`zext_transport_failed` answered `Z_OK`). The
/// transport lets a link the program ended go without a close, and closes every other link it
/// lets go once, so each link dialled ends in exactly one of the two ways.
#[derive(Default)]
struct LinkLedger {
    opened: Vec<zext_link_t>,
    closed: HashSet<zext_link_t>,
    gone: HashSet<zext_link_t>,
}

impl LinkLedger {
    fn opened(&mut self, link: zext_link_t) {
        self.opened.push(link);
    }

    fn closed(&mut self, link: zext_link_t) {
        assert!(
            !self.gone.contains(&link),
            "the session closed link {link} on the program after the program ended it"
        );
        assert!(
            self.closed.insert(link),
            "the session closed link {link} on the program twice"
        );
    }

    fn gone(&mut self, link: zext_link_t) {
        assert!(
            !self.closed.contains(&link),
            "the program ended link {link} after its close, and the transport took it"
        );
        self.gone.insert(link);
    }

    /// Whether `link` has ended on the program, so a call naming it may meet a handle the
    /// transport no longer holds.
    fn ended(&self, link: zext_link_t) -> bool {
        self.closed.contains(&link) || self.gone.contains(&link)
    }

    /// Hold every link dialled to having ended once, and every close to a link dialled.
    fn settled(&self) {
        for link in &self.opened {
            assert!(
                self.ended(*link),
                "link {link} the session dialled was neither closed on the program nor ended by it"
            );
        }
        for link in &self.closed {
            assert!(
                self.opened.contains(link),
                "the session closed link {link}, which it never dialled, on the program"
            );
        }
    }
}

/// The far end behind a context.
///
/// # Safety
/// `context` is the `Far` a [`FarEnd`] gave the transport, alive until its drop has run.
unsafe fn far<'a>(context: *mut c_void) -> &'a Far {
    &*(context as *const Far)
}

/// A unit as a stream link carries it: behind its two-byte little-endian length.
fn framed(unit: &[u8]) -> Vec<u8> {
    let len = u16::try_from(unit.len()).expect("a unit fits a stream's length");
    let mut out = len.to_le_bytes().to_vec();
    out.extend_from_slice(unit);
    out
}

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    _locator: *const c_char,
) -> zext_link_result_t {
    let far = far(context);
    far.called("open");
    if kind != ZEXT_LINK_STREAM_DIAL {
        return ZEXT_LINK_FAILED;
    }
    far.opens.fetch_add(1, Ordering::SeqCst);
    far.ledger().opened(link);
    far.link.store(link, Ordering::SeqCst);
    *far.replies.lock().expect("the replies' lock") = handshake();
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_send(
    context: *mut c_void,
    link: zext_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    let far = far(context);
    far.called("send");
    *written = len;
    if link != far.link.load(Ordering::SeqCst) {
        return ZEXT_LINK_OK;
    }
    let reply = {
        let mut replies = far.replies.lock().expect("the replies' lock");
        (!replies.is_empty()).then(|| replies.remove(0))
    };
    if let Some(reply) = reply {
        let bytes = framed(&reply);
        let rc = zext_transport_received(
            far.loan(),
            link,
            bytes.as_ptr(),
            bytes.len(),
            core::ptr::null(),
        );
        stated(
            "transport_received (the far end's handshake)",
            rc,
            &[Z_OK, ZEXT_ERR_LINK_CLOSED, ZEXT_ERR_LINK_UNKNOWN],
        );
    }
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(context: *mut c_void, link: zext_link_t) {
    let far = far(context);
    far.called("close");
    far.ledger().closed(link);
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    let far = far(context);
    far.called("drop");
    far.drops.fetch_add(1, Ordering::SeqCst);
    far.dropped.store(true, Ordering::SeqCst);
}

/// The program's time, as the context of its time base.
struct Clock {
    now_ns: AtomicU64,
    /// The time base's drop ran: nothing reads the time any more, and its storage may be given to
    /// another time base.
    let_go: AtomicBool,
}

unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    (*(context as *const Clock)).now_ns.load(Ordering::SeqCst)
}

unsafe extern "C" fn on_time_drop(context: *mut c_void) {
    (*(context as *const Clock))
        .let_go
        .store(true, Ordering::SeqCst);
}

/// The storages of time bases whose drop ran. A time base's storage is never freed and may be given
/// to another time base once that drop ran (`zext_time_base_storage_t`), so a far end takes one of
/// these before it makes one, and an input leaves nothing behind that the next does not take.
struct Storages(Mutex<Vec<&'static zext_time_base_storage_t>>);

static STORAGES: Storages = Storages(Mutex::new(Vec::new()));

impl Storages {
    fn take(&self) -> &'static zext_time_base_storage_t {
        let free = self.0.lock().expect("the time bases' storages").pop();
        free.unwrap_or_else(|| Box::leak(Box::new(zext_time_base_storage_t::new())))
    }

    /// Give back `storage`, whose time base's drop has run.
    fn give(&self, storage: &'static zext_time_base_storage_t) {
        self.0
            .lock()
            .expect("the time bases' storages")
            .push(storage);
    }
}

/// A session of the library dialled over the program's transport, and the far end of its link.
pub struct FarEnd {
    far: Box<Far>,
    transport: Box<zext_owned_transport_t>,
    /// Where the transport lies: freed by [`Self::close`] once the transport's drop ran, and
    /// left to the process by a far end never closed, whose session may still hold it.
    transport_storage: *mut zext_transport_storage_t,
    time: Box<Clock>,
    time_base: zext_owned_time_base_t,
    /// Where the time base lies: given to [`STORAGES`] by [`Self::close`] once the time base's
    /// drop ran, and to no other time base by a far end never closed.
    time_base_storage: &'static zext_time_base_storage_t,
    session: Box<z_owned_session_t>,
    /// The sequence number of the next Frame, and the dial it numbers the Frames of.
    sn: u64,
    numbered: usize,
    /// Whether a step answered that the session is closed.
    closed: bool,
    /// Whether the last step left a link up.
    link_up: bool,
}

impl FarEnd {
    /// Open the session with `declarations` declared into it before its link is dialled, and
    /// each of `policies` (a policy's id and a value's) stated for it where the build's domain
    /// holds that value: one it leaves out keeps the build's, so the doors the policy admits are
    /// driven to their refusal instead. The declarations' handles are written as
    /// `zext_open` writes them.
    ///
    /// # Safety
    /// `declarations` is as `zext_open` reads it, each handle and closure live.
    pub unsafe fn open(
        declarations: &mut [zext_declaration_t],
        policies: &[(&CStr, &CStr)],
    ) -> Self {
        let far = Box::new(Far {
            transport: AtomicUsize::new(0),
            link: AtomicU64::new(0),
            replies: Mutex::new(Vec::new()),
            opens: AtomicUsize::new(0),
            links: Mutex::new(LinkLedger::default()),
            drops: AtomicUsize::new(0),
            dropped: AtomicBool::new(false),
        });
        let context = &*far as *const Far as *mut c_void;
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context,
            open: Some(on_open),
            send: Some(on_send),
            close: Some(on_close),
            drained: None,
            drop: Some(on_drop),
            datagram_facts: 0,
            reserved: 0,
        };
        let mut transport: Box<zext_owned_transport_t> = Box::new(core::mem::zeroed());
        let transport_storage = Box::into_raw(Box::new(zext_transport_storage_t::new()));
        assert_eq!(
            zext_transport_new(&mut *transport, transport_storage, &calls),
            Z_OK,
            "transport_new"
        );
        far.transport.store(
            &*transport as *const zext_owned_transport_t as usize,
            Ordering::SeqCst,
        );

        let time = Box::new(Clock {
            now_ns: AtomicU64::new(START_NS),
            let_go: AtomicBool::new(false),
        });
        let time_base_storage = STORAGES.take();
        let mut time_base: zext_owned_time_base_t = core::mem::zeroed();
        let clock = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: &*time as *const Clock as *mut c_void,
            now_ns: Some(now_ns),
            drop: Some(on_time_drop),
        };
        assert_eq!(
            zext_time_base_new(
                &mut time_base,
                core::ptr::from_ref(time_base_storage).cast_mut(),
                &clock
            ),
            Z_OK,
            "time_base_new"
        );

        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK, "z_config_default");
        let loaned = z_config_loan_mut(&mut config);
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_CONNECT_KEY, AT.as_ptr()),
            Z_OK
        );
        assert_eq!(
            zext_config_set_transport(loaned, zext_transport_loan(&*transport)),
            Z_OK,
            "config_set_transport"
        );
        assert_eq!(
            zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION),
            Z_OK,
            "config_set_drive"
        );
        for (policy, value) in policies {
            let rc = zext_config_set_policy(loaned, policy.as_ptr(), value.as_ptr());
            stated("config_set_policy", rc, &[Z_OK, Z_ERR_CONFIG_INVALID_VALUE]);
        }
        assert_eq!(
            zext_config_set_time_base(loaned, zext_time_base_loan(&time_base)),
            Z_OK,
            "config_set_time_base"
        );
        let mut session: Box<z_owned_session_t> = Box::new(core::mem::zeroed());
        let ext = zext_open_options_t {
            struct_size: core::mem::size_of::<zext_open_options_t>(),
            declarations: if declarations.is_empty() {
                core::ptr::null_mut()
            } else {
                declarations.as_mut_ptr()
            },
            count: declarations.len(),
            start: ZEXT_OPEN_START_NOW,
            reserved_start: 0,
        };
        let rc = zext_open(
            &mut *session,
            z_config_move(&mut config),
            core::ptr::null(),
            &ext,
        );
        assert_eq!(
            rc, Z_OK,
            "the far end's handshake does not open the session: the harness is wrong"
        );
        let numbered = far.opens.load(Ordering::SeqCst);
        Self {
            far,
            transport,
            transport_storage,
            time,
            time_base,
            time_base_storage,
            session,
            sn: 1,
            numbered,
            closed: false,
            link_up: false,
        }
    }

    /// The session, loaned.
    pub fn session(&self) -> *const z_loaned_session_t {
        // SAFETY: the session is live until `close`.
        unsafe { z_session_loan(&*self.session) }
    }

    /// Whether a step has answered that the session is closed.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Whether a link the session dialled has ended, closed by it or by the program: a later send
    /// may then find no link, or one whose handshake has not ended.
    pub fn link_ended(&self) -> bool {
        let links = self.far.ledger();
        links.opened.iter().any(|link| links.ended(*link))
    }

    /// Whether a link is up, as the last [`Self::step`] reported (`faces_up`). The open only begins
    /// the dial, so none is before the steps that complete the handshake, and a link comes up, or is
    /// lost, in a step alone.
    pub fn link_up(&self) -> bool {
        self.link_up
    }

    /// The program's time, in milliseconds.
    pub fn now_ms(&self) -> u64 {
        self.time().load(Ordering::SeqCst) / 1_000_000
    }

    /// The time the session is timed by, for a door that reads a clock of its own.
    pub fn time(&self) -> &AtomicU64 {
        &self.time.now_ns
    }

    /// A loan of the time base the session is timed by, for a door that reads the same time.
    pub fn time_base(&self) -> *const zext_loaned_time_base_t {
        // SAFETY: the time base is live while the far end is.
        unsafe { zext_time_base_loan(&self.time_base) }
    }

    /// Hand the session `body` as the network messages of one Frame, numbered after the last
    /// one of the same link, and step it.
    pub fn message(&mut self, body: &[u8], reliable: bool) {
        let opens = self.far.opens.load(Ordering::SeqCst);
        if opens != self.numbered {
            self.numbered = opens;
            self.sn = 1;
        }
        let mut unit = vec![if reliable {
            FRAME_RELIABLE
        } else {
            FRAME_BEST_EFFORT
        }];
        vle(self.sn, &mut unit);
        self.sn += 1;
        let room = usize::from(BATCH).saturating_sub(unit.len());
        unit.extend_from_slice(&body[..body.len().min(room)]);
        self.raw(&unit);
    }

    /// Hand the session `unit` as one transport message, as it is, and step it.
    pub fn raw(&mut self, unit: &[u8]) {
        let unit = &unit[..unit.len().min(usize::from(u16::MAX))];
        let bytes = framed(unit);
        self.hand_in(&bytes);
        self.step();
    }

    /// Step the session once, with nothing waited for.
    pub fn step(&mut self) {
        // SAFETY: the report is plain words, for which zero is a value.
        let mut report: zext_session_step_report_t = unsafe { core::mem::zeroed() };
        report.struct_size = core::mem::size_of::<zext_session_step_report_t>();
        // SAFETY: the session is live, this is its drive thread and the report is writable for its
        // size.
        let rc = unsafe { zext_session_step(self.session(), 0, &mut report) };
        stated("session_step", rc, &[Z_OK, Z_ERR_SESSION_CLOSED]);
        self.link_up = rc == Z_OK && report.faces_up > 0;
        if rc == Z_ERR_SESSION_CLOSED {
            self.closed = true;
        }
    }

    /// Tell the session the link it dialled last failed, for `cause` (read no further than its
    /// `struct_size`), and step it: a link the call ended (`Z_OK`) the session lets go without
    /// closing it on the program, and a dialled session dials again on its schedule, which the far
    /// end answers as it answered the first dial. The program's call's answer.
    pub fn fail(&mut self, cause: &zext_link_cause_t) -> ZResult {
        let link = self.far.link.load(Ordering::SeqCst);
        // SAFETY: the program's live transport; `cause` is readable for its `struct_size`.
        let rc = unsafe { zext_transport_failed(self.far.loan(), link, cause) };
        stated(
            "transport_failed",
            rc,
            &[
                Z_OK,
                Z_EINVAL,
                ZEXT_ERR_UNSUPPORTED,
                ZEXT_ERR_LINK_CLOSED,
                ZEXT_ERR_LINK_UNKNOWN,
            ],
        );
        match rc {
            Z_OK => self.far.ledger().gone(link),
            ZEXT_ERR_LINK_UNKNOWN => assert!(
                self.far.ledger().ended(link),
                "transport_failed: link {link} is unknown and has not ended on the program"
            ),
            _ => {}
        }
        self.step();
        rc
    }

    /// Move the program's time on by `ms`, tell the time base, and step the session.
    pub fn advance(&mut self, ms: u64) {
        self.time()
            .fetch_add(ms.saturating_mul(1_000_000), Ordering::SeqCst);
        // SAFETY: a live time base.
        let rc = unsafe { zext_time_base_advanced(zext_time_base_loan(&self.time_base)) };
        assert_eq!(rc, Z_OK, "time_base_advanced");
        self.step();
    }

    /// Hand `bytes` in on the link the session dialled last; a full link is stepped down a few
    /// times, a link the session has closed takes nothing more, and bytes past the link's bound
    /// are handed in halves.
    fn hand_in(&mut self, bytes: &[u8]) {
        let link = self.far.link.load(Ordering::SeqCst);
        for _ in 0..8 {
            // SAFETY: the program's live transport; `bytes` is readable for the call.
            let rc = unsafe {
                zext_transport_received(
                    self.far.loan(),
                    link,
                    bytes.as_ptr(),
                    bytes.len(),
                    core::ptr::null(),
                )
            };
            stated(
                "transport_received",
                rc,
                &[
                    Z_OK,
                    Z_EINVAL,
                    ZEXT_ERR_LINK_FULL,
                    ZEXT_ERR_LINK_CLOSED,
                    ZEXT_ERR_LINK_UNKNOWN,
                ],
            );
            match rc {
                Z_OK => return,
                ZEXT_ERR_LINK_FULL => self.step(),
                Z_EINVAL if bytes.len() > 1 => {
                    let (front, back) = bytes.split_at(bytes.len() / 2);
                    self.hand_in(front);
                    self.hand_in(back);
                    return;
                }
                Z_EINVAL => {
                    panic!("transport_received: one byte is more than link {link} can hold")
                }
                ZEXT_ERR_LINK_UNKNOWN => {
                    assert!(
                        self.far.ledger().ended(link),
                        "transport_received: link {link} is unknown and has not ended on the program"
                    );
                    return;
                }
                _ => return,
            }
        }
    }

    /// Close the session with its declarations undeclared, let the transport and the time base
    /// go, and hold the far end to what it promises.
    ///
    /// # Safety
    /// `declarations` is the array the session was opened with, as `zext_close` reads it.
    pub unsafe fn close(mut self, declarations: &mut [zext_declaration_t]) {
        let ext = zext_close_options_t {
            struct_size: core::mem::size_of::<zext_close_options_t>(),
            declarations: if declarations.is_empty() {
                core::ptr::null_mut()
            } else {
                declarations.as_mut_ptr()
            },
            count: declarations.len(),
            on_failure: ZEXT_CLOSE_CONTINUE,
            pending: ZEXT_CLOSE_PENDING_END,
            timeout_ms: 0,
            reserved_timeout: 0,
        };
        let rc = zext_close(
            z_session_loan_mut(&mut *self.session),
            core::ptr::null(),
            &ext,
        );
        stated("close", rc, &[Z_OK, Z_ERR_SESSION_CLOSED]);
        z_session_drop(z_session_move(&mut *self.session));
        zext_transport_drop(zext_transport_move(&mut *self.transport));
        zext_time_base_drop(zext_time_base_move(&mut self.time_base));
        let deadline = Instant::now() + DROP_WAIT;
        loop {
            let transport_let_go = self.far.drops.load(Ordering::SeqCst) != 0;
            let time_let_go = self.time.let_go.load(Ordering::SeqCst);
            if transport_let_go && time_let_go {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "a drop of the program's never ran: the transport's ran {transport_let_go}, the \
                 time base's ran {time_let_go}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            self.far.drops.load(Ordering::SeqCst),
            1,
            "the program's drop ran more than once"
        );
        // The transport's drop ran: its storage is the program's again.
        drop(Box::from_raw(self.transport_storage));
        STORAGES.give(self.time_base_storage);
        self.far.ledger().settled();
    }
}

#[cfg(test)]
mod tests {
    use super::{FarEnd, LinkLedger, Storages};
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// A storage given back is the next one taken, and one still taken is given to nobody else.
    #[test]
    fn a_storage_is_taken_again_once_given_back_and_not_before() {
        let storages = Storages(Mutex::new(Vec::new()));
        let first = storages.take();
        let second = storages.take();
        assert!(!core::ptr::eq(first, second), "one storage taken twice");
        storages.give(first);
        assert!(core::ptr::eq(storages.take(), first));
    }

    /// The far ends of one input after another lie their time bases in the storage the one before
    /// gave back. Another test of this process may take one meanwhile, so the count is held below
    /// one storage a far end and not at one. Turned red by a close that keeps the storage.
    #[test]
    fn far_ends_closed_in_turn_share_a_time_bases_storage() {
        const OPENED: usize = 8;
        let mut lay_in = HashSet::new();
        for _ in 0..OPENED {
            // SAFETY: no declarations, at the open and at the close.
            unsafe {
                let far = FarEnd::open(&mut [], &[]);
                lay_in.insert(core::ptr::from_ref(far.time_base_storage).addr());
                far.close(&mut []);
            }
        }
        assert!(
            lay_in.len() < OPENED,
            "{OPENED} far ends in turn made {} storages",
            lay_in.len()
        );
    }

    /// A link the program ended and a link the session closed each settle, the way a dial, its
    /// failure and the dial after it end. Turned red by a ledger that holds every link dialled to a
    /// close, as the transport's contract does not.
    #[test]
    fn a_link_closed_and_a_link_the_program_ended_each_settle() {
        let mut ledger = LinkLedger::default();
        ledger.opened(1);
        ledger.gone(1);
        ledger.opened(2);
        ledger.closed(2);
        assert!(ledger.ended(1) && ledger.ended(2));
        ledger.settled();
    }

    #[test]
    #[should_panic(expected = "after the program ended it")]
    fn a_close_of_a_link_the_program_ended_is_refused() {
        let mut ledger = LinkLedger::default();
        ledger.opened(1);
        ledger.gone(1);
        ledger.closed(1);
    }

    #[test]
    #[should_panic(expected = "twice")]
    fn a_second_close_is_refused() {
        let mut ledger = LinkLedger::default();
        ledger.opened(1);
        ledger.closed(1);
        ledger.closed(1);
    }

    #[test]
    #[should_panic(expected = "after its close")]
    fn an_end_the_transport_took_after_the_close_is_refused() {
        let mut ledger = LinkLedger::default();
        ledger.opened(1);
        ledger.closed(1);
        ledger.gone(1);
    }

    #[test]
    #[should_panic(expected = "neither closed on the program nor ended by it")]
    fn a_link_dialled_and_never_ended_is_refused() {
        let mut ledger = LinkLedger::default();
        ledger.opened(1);
        ledger.opened(2);
        ledger.closed(2);
        assert!(!ledger.ended(1));
        ledger.settled();
    }

    #[test]
    #[should_panic(expected = "which it never dialled")]
    fn a_close_of_a_link_never_dialled_is_refused() {
        let mut ledger = LinkLedger::default();
        ledger.closed(7);
        ledger.settled();
    }
}
