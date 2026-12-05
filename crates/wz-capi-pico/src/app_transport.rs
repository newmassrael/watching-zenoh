// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_transport_*`: a transport the program supplies. A program with a network stack of its
//! own gives the session that stack in place of the system's sockets: a `send` the session calls
//! with bytes, and calls the program makes when bytes arrive or a link changes state.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `app-transport` capability implies `unstable-api`.
//!
//! The transport object is engine-neutral (`wz_session_core::app_transport`), its table held
//! under the port's lock, and the links over it are the engine's: the tokio engine's
//! (`wz_runtime_tokio::app_link`) or the cooperative engine's (`wz_runtime_coop::app_link`),
//! whichever the build has. This file is the pico ABI's names, result codes and ownership around
//! them, and the port that turns the program's function pointers into the calls the engine makes.
//!
//! # Who owns the transport
//!
//! The program makes the transport (`zext_transport_new`) and holds it, and the calls it makes
//! name it. Not the config: a config that dials makes `z_open` wait for the handshake, whose bytes
//! the program hands in through `zext_transport_received` from its own thread WHILE `z_open`
//! runs, so the program needs the object before the session exists and apart from the config,
//! which `z_open` consumes. `zext_config_set_transport` gives a config a reference to it; the
//! session opened from that config holds one for as long as it has a link; the program's own
//! drops when it drops it. The program's `drop(context)` runs once, when the last of them goes.
//!
//! # Handles
//!
//! The session names every link: `open` is handed the handle of the link it opens, which is in
//! the transport's table before `open` is called, so a program that reports the link up from its
//! own thread before `open` returns finds it. A stream the program accepts on a listener is named
//! by `zext_transport_accepted`, which returns its handle. A handle is never reused.

use alloc::sync::Arc;
use core::ffi::{c_char, c_void, CStr};

use wz_session_core::app_link_table::AppLinkTable;
use wz_session_core::app_link_table::{
    AppLinkKind, InboundRefusal, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, LockedCall, TableLock};

use crate::abi::z_loaned_config_t;
use crate::config::ConfigState;
use crate::ffi::{guard_val, guarded};
use crate::prelude::Box;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};

/// A link of a transport the program supplies. 0 never names one.
pub type zext_link_t = u64;

/// What kind of link `open` is asked for.
pub type zext_link_kind_t = u8;
/// A byte stream the session dials (a `tcp/` connect locator).
pub const ZEXT_LINK_STREAM_DIAL: zext_link_kind_t = AppLinkKind::StreamDial as u8;
/// A stream listener (a `tcp/` listen locator).
pub const ZEXT_LINK_STREAM_LISTEN: zext_link_kind_t = AppLinkKind::StreamListen as u8;
/// A unicast datagram link (a `udp/` connect locator).
pub const ZEXT_LINK_DATAGRAM: zext_link_kind_t = AppLinkKind::Datagram as u8;
/// A multicast group (a `udp/` listen locator with `#iface=`).
pub const ZEXT_LINK_GROUP: zext_link_kind_t = AppLinkKind::Group as u8;
/// A datagram listener (a `udp/` listen locator naming no interface): the program accepts each
/// source that sends to it with `zext_transport_accepted`.
pub const ZEXT_LINK_DATAGRAM_LISTEN: zext_link_kind_t = AppLinkKind::DatagramListen as u8;

/// What the program's `open` and `send` answer.
pub type zext_link_result_t = i8;
/// Done: the link is up, or the send took `*written` bytes.
pub const ZEXT_LINK_OK: zext_link_result_t = 0;
/// Not now: the open is under way, or the send took nothing and `writable` follows.
pub const ZEXT_LINK_WOULD_BLOCK: zext_link_result_t = 1;
/// The link is closed.
pub const ZEXT_LINK_CLOSED: zext_link_result_t = 2;
/// The open or the send failed.
pub const ZEXT_LINK_FAILED: zext_link_result_t = 3;

/// What the program tells the session of a link.
pub type zext_link_event_t = u8;
/// The link the session asked to open is up.
pub const ZEXT_LINK_EVENT_CONNECTED: zext_link_event_t = 0;
/// The link is gone, or its open failed.
pub const ZEXT_LINK_EVENT_CLOSED: zext_link_event_t = 1;
/// A link whose send would block takes bytes again.
pub const ZEXT_LINK_EVENT_WRITABLE: zext_link_event_t = 2;

/// The program's `open(context, link, kind, locator)`; `locator` is NUL-terminated and valid for
/// the call.
pub type zext_transport_open_fn = unsafe extern "C" fn(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t;

/// The program's `send(context, link, data, len, written)`; `data` is valid for the call only.
pub type zext_transport_send_fn = unsafe extern "C" fn(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t;

/// The program's `close(context, link)`.
pub type zext_transport_close_fn = unsafe extern "C" fn(context: *mut c_void, link: zext_link_t);

/// The program's `drained(context, link)`: `link`, which refused bytes with
/// `ZEXT_ERR_LINK_FULL`, has been read down and takes bytes again.
pub type zext_transport_drained_fn = unsafe extern "C" fn(context: *mut c_void, link: zext_link_t);

/// The program's `drop(context)`, run once when the transport is gone.
pub type zext_transport_drop_fn = unsafe extern "C" fn(context: *mut c_void);

/// The calls the program supplies. `open`, `send` and `close` are required; `drained` and `drop`
/// may be NULL. `struct_size` is the program's `sizeof` of the struct (`crate::sized`): a call
/// added later lies past the base, and a program's table that ends before it has it as NULL.
#[repr(C)]
pub struct zext_transport_t {
    pub struct_size: usize,
    pub context: *mut c_void,
    pub open: Option<zext_transport_open_fn>,
    pub send: Option<zext_transport_send_fn>,
    pub close: Option<zext_transport_close_fn>,
    pub drained: Option<zext_transport_drained_fn>,
    pub drop: Option<zext_transport_drop_fn>,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a null
// context, a NULL call).
unsafe impl crate::sized_in::SizedIn for zext_transport_t {
    /// The table up to its last required call, `close`: `drained` and `drop` may be absent.
    const BASE: usize = core::mem::offset_of!(zext_transport_t, drained);
}

/// An owned transport: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_transport_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned transport: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_transport_t {
    pub(crate) handle: *mut c_void,
}

/// A moved transport (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_transport_t {
    pub(crate) _this: zext_owned_transport_t,
}

impl zext_owned_transport_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }
}

/// The program's calls, as the engine's port. The program's own `drop(context)` runs when this
/// does, which is when the last reference to the transport goes.
struct ProgramPort {
    context: *mut c_void,
    open: zext_transport_open_fn,
    send: zext_transport_send_fn,
    close: zext_transport_close_fn,
    drained: Option<zext_transport_drained_fn>,
    drop: Option<zext_transport_drop_fn>,
}

// SAFETY: the context and the function pointers are the program's, and the header's threading
// contract is the program's promise that its calls may be made from the session's threads.
unsafe impl Send for ProgramPort {}
// SAFETY: as above; the port holds no state of its own, so a shared reference adds nothing.
unsafe impl Sync for ProgramPort {}

/// The bytes of [`CLocator`]: the longest locator a port is handed for a link of any kind
/// (`AppLinkKind::LONGEST_LOCATOR`, a group's endpoint where it is the longer), and the NUL after
/// them.
const C_LOCATOR_ROW: usize = AppLinkKind::LONGEST_LOCATOR + 1;

/// A locator as the C string the program's open reads, held in a row of the caller's stack, so
/// naming a link to the program takes nothing of the heap.
struct CLocator([u8; C_LOCATOR_ROW]);

impl CLocator {
    /// `locator` and the NUL after it, or `None` for one the program could not read whole: with
    /// a NUL of its own, or too long to leave the row its NUL.
    fn new(locator: &str) -> Option<Self> {
        let bytes = locator.as_bytes();
        if bytes.len() >= C_LOCATOR_ROW || bytes.contains(&0) {
            return None;
        }
        let mut row = [0u8; C_LOCATOR_ROW];
        row.get_mut(..bytes.len())?.copy_from_slice(bytes);
        Some(Self(row))
    }

    /// The C string, valid while `self` is.
    fn as_ptr(&self) -> *const c_char {
        self.0.as_ptr().cast()
    }
}

impl AppPort for ProgramPort {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        let Some(text) = CLocator::new(locator) else {
            return ProgramOpen::Refused;
        };
        // SAFETY: the program's open, with its own context and a string valid for the call.
        let answer = unsafe { (self.open)(self.context, link, kind as u8, text.as_ptr()) };
        open_answer(answer)
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let mut written = 0usize;
        // SAFETY: the program's send, with its own context and bytes valid for the call.
        let answer = unsafe {
            (self.send)(
                self.context,
                link,
                bytes.as_ptr(),
                bytes.len(),
                &mut written,
            )
        };
        send_answer(answer, written)
    }

    fn close(&self, link: LinkHandle) {
        // SAFETY: the program's close, with its own context.
        unsafe { (self.close)(self.context, link) }
    }

    fn drained(&self, link: LinkHandle) {
        if let Some(drained) = self.drained {
            // SAFETY: the program's drained, with its own context.
            unsafe { drained(self.context, link) }
        }
    }
}

/// The lock a transport's table is held under: the port's, a host's mutex or an image's critical
/// section, whichever the build has, so the same transport serves either engine.
struct PortLock(wz_platform::sync::Lock<AppLinkTable>);

impl TableLock for PortLock {
    fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
        self.0.with(f)
    }
}

impl Drop for ProgramPort {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: the program's drop, once, after the last call of the others.
            unsafe { drop(self.context) }
        }
    }
}

/// What an `open` answer means. Any value but the four is a failure.
fn open_answer(answer: zext_link_result_t) -> ProgramOpen {
    match answer {
        ZEXT_LINK_OK => ProgramOpen::Up,
        ZEXT_LINK_WOULD_BLOCK => ProgramOpen::Pending,
        _ => ProgramOpen::Refused,
    }
}

/// What a `send` answer means. Any value but the four is a failure; the table refuses a count
/// past what was offered.
fn send_answer(answer: zext_link_result_t, written: usize) -> ProgramSend {
    match answer {
        ZEXT_LINK_OK => ProgramSend::Wrote(written),
        ZEXT_LINK_WOULD_BLOCK => ProgramSend::WouldBlock,
        ZEXT_LINK_CLOSED => ProgramSend::Closed,
        _ => ProgramSend::Failed,
    }
}

/// What a refused call of the program's returns.
fn refusal_code(refusal: InboundRefusal) -> ZResult {
    match refusal {
        InboundRefusal::NoSuchLink => crate::result::ZEXT_ERR_LINK_UNKNOWN,
        InboundRefusal::NotOpen => crate::result::ZEXT_ERR_LINK_NOT_OPEN,
        InboundRefusal::Closed => crate::result::ZEXT_ERR_LINK_CLOSED,
        InboundRefusal::WrongKind => crate::result::ZEXT_ERR_LINK_KIND,
        InboundRefusal::Full => crate::result::ZEXT_ERR_LINK_FULL,
        // A group's datagram must name the member it came from.
        InboundRefusal::NoSource => Z_ERR_NULL,
        // No storage of the link could hold it: handed in again it is refused again.
        InboundRefusal::TooLarge => Z_EINVAL,
    }
}

/// The transport behind a loan, or `None` for a null loan or a gravestone.
///
/// # Safety
/// `this_` is null or a loan of a live owned transport.
pub(crate) unsafe fn transport_of<'a>(
    this_: *const zext_loaned_transport_t,
) -> Option<&'a AppTransport> {
    if this_.is_null() || (*this_).handle.is_null() {
        return None;
    }
    Some(&*((*this_).handle as *const AppTransport))
}

/// A transport over the program's calls in `transport`, which is copied no further than its
/// `struct_size` (`crate::sized_in::read_in`). `this_` holds the gravestone on every error.
///
/// Z_OK; Z_ERR_NULL for a NULL `this_` or `transport`, or a NULL `open`, `send` or `close`;
/// Z_EINVAL for a `struct_size` short of `close`; ZEXT_ERR_UNSUPPORTED for one past this build's
/// table with a call set this build does not have.
///
/// # Safety
/// `this_` is writable; `transport` is null or holds `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_new(
    this_: *mut zext_owned_transport_t,
    transport: *const zext_transport_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_transport_t::null_value();
        let calls = match crate::sized_in::read_in(transport) {
            Ok(calls) => calls,
            Err(code) => return code,
        };
        let (Some(open), Some(send), Some(close)) = (calls.open, calls.send, calls.close) else {
            return Z_ERR_NULL;
        };
        let port = ProgramPort {
            context: calls.context,
            open,
            send,
            close,
            drained: calls.drained,
            drop: calls.drop,
        };
        let transport = AppTransport::new(
            Box::new(PortLock(wz_platform::sync::Lock::new(AppLinkTable::new()))),
            Box::new(port),
        );
        // A session the application drives binds the transport to its drive thread, which the
        // transport names by the calling thread's word: the cooperative engine's sessions alone.
        #[cfg(all(feature = "multi-thread", not(feature = "engine-tokio")))]
        let transport = transport.with_thread_reader(wz_platform::os::current_word);
        let transport = Arc::new(transport);
        *this_ = zext_owned_transport_t {
            handle: Arc::into_raw(transport) as *mut c_void,
        };
        Z_OK
    })
}

/// The session opened from `config` uses `transport` for every link its `connect` and `listen`
/// locators name. A second call replaces the first. The config holds a reference: the program may
/// drop its own transport after this.
///
/// Z_OK; Z_ERR_NULL for a NULL config, a NULL transport or a gravestone.
///
/// # Safety
/// `config` is null or a loaned config; `transport` is null or a loan of a live transport.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_transport(
    config: *mut z_loaned_config_t,
    transport: *const zext_loaned_transport_t,
) -> ZResult {
    guarded(|| {
        if config.is_null() || (*config).handle.is_null() {
            return Z_ERR_NULL;
        }
        if transport.is_null() || (*transport).handle.is_null() {
            return Z_ERR_NULL;
        }
        let raw = (*transport).handle as *const AppTransport;
        // One more reference, for the config: the program's own stays its own.
        Arc::increment_strong_count(raw);
        let shared = Arc::from_raw(raw);
        let state = &mut *((*config).handle as *mut ConfigState);
        state.transport = Some(shared);
        Z_OK
    })
}

/// The program hands in `len` bytes that arrived on `link`; `source` is the locator a datagram
/// came from, NUL-terminated, or NULL. The bytes are copied before this returns.
///
/// Z_OK; Z_ERR_NULL for a NULL transport, or NULL data with a length; Z_EINVAL for a source that
/// is not UTF-8, or for more than the link could ever hold at once (more bytes than its bound, a
/// datagram past 65,535 bytes, a locator past 254);
/// ZEXT_ERR_LINK_UNKNOWN for a link the transport does not hold (a handle it never gave, or a
/// link the session let go whose close on the program has returned);
/// ZEXT_ERR_LINK_NOT_OPEN before the link is up; ZEXT_ERR_LINK_CLOSED once it is closing or
/// closed and still held; ZEXT_ERR_LINK_KIND for a listener.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `data` is null or `len` readable bytes;
/// `source` is null or a C string.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_received(
    transport: *const zext_loaned_transport_t,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    source: *const c_char,
) -> ZResult {
    guarded(|| {
        let Some(transport) = transport_of(transport) else {
            return Z_ERR_NULL;
        };
        let bytes: &[u8] = if len == 0 {
            &[]
        } else if data.is_null() {
            return Z_ERR_NULL;
        } else {
            core::slice::from_raw_parts(data, len)
        };
        let source = if source.is_null() {
            None
        } else {
            match CStr::from_ptr(source).to_str() {
                Ok(text) => Some(text),
                Err(_) => return Z_EINVAL,
            }
        };
        match transport.received(link, bytes, source) {
            Ok(()) => Z_OK,
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The program says `event` happened to `link`.
///
/// Z_OK; Z_ERR_NULL for a NULL transport; Z_EINVAL for another event; ZEXT_ERR_LINK_UNKNOWN for
/// a link the transport does not hold (as `zext_transport_received` says);
/// ZEXT_ERR_LINK_CLOSED for a link already closed and still held.
///
/// # Safety
/// `transport` is null or a loan of a live transport.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_event(
    transport: *const zext_loaned_transport_t,
    link: zext_link_t,
    event: zext_link_event_t,
) -> ZResult {
    guarded(|| {
        let Some(transport) = transport_of(transport) else {
            return Z_ERR_NULL;
        };
        let event = match event {
            ZEXT_LINK_EVENT_CONNECTED => ProgramEvent::Connected,
            ZEXT_LINK_EVENT_CLOSED => ProgramEvent::Closed,
            ZEXT_LINK_EVENT_WRITABLE => ProgramEvent::Writable,
            _ => return Z_EINVAL,
        };
        match transport.event(link, event) {
            Ok(()) => Z_OK,
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The program says `link` failed, and why: `cause` (no further than its `struct_size`), which
/// the session tells of the link's end (a link events listener reads it with
/// `zext_link_event_get_cause`). The link is closed, as `zext_transport_event` with
/// `ZEXT_LINK_EVENT_CLOSED` closes it; the bytes the session has not read are still read first.
///
/// Z_OK; Z_ERR_NULL for a NULL transport or cause; Z_EINVAL for a `struct_size` short of the
/// struct or a kind no `ZEXT_LINK_CAUSE_*` names; ZEXT_ERR_UNSUPPORTED for a longer struct with
/// a byte set past this build's; ZEXT_ERR_LINK_UNKNOWN for a link the transport does not hold;
/// ZEXT_ERR_LINK_CLOSED for a link already closed and still held, whose cause is not taken.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `cause` is null or holds `struct_size`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_failed(
    transport: *const zext_loaned_transport_t,
    link: zext_link_t,
    cause: *const crate::link_cause::zext_link_cause_t,
) -> ZResult {
    guarded(|| {
        let Some(transport) = transport_of(transport) else {
            return Z_ERR_NULL;
        };
        let cause = match crate::sized_in::read_in(cause) {
            Ok(cause) => cause,
            Err(code) => return code,
        };
        let Some(cause) = cause.cause() else {
            return Z_EINVAL;
        };
        match transport.failed(link, cause) {
            Ok(()) => Z_OK,
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The program accepted a stream on `listener`, whose remote end it names `remote` (a locator,
/// NUL-terminated); `out_link` receives the handle of the new link, which the program uses for the
/// stream from here on.
///
/// Z_OK; Z_ERR_NULL for a NULL transport, remote or out_link; Z_EINVAL for a remote that is not
/// UTF-8; ZEXT_ERR_LINK_UNKNOWN for a listener the transport does not hold (as
/// `zext_transport_received` says);
/// ZEXT_ERR_LINK_NOT_OPEN before it is listening; ZEXT_ERR_LINK_CLOSED once it is closing or
/// closed; ZEXT_ERR_LINK_KIND for a link that is not a listener. `*out_link` is 0 on every
/// error.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `remote` is null or a C string; `out_link`
/// is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_accepted(
    transport: *const zext_loaned_transport_t,
    listener: zext_link_t,
    remote: *const c_char,
    out_link: *mut zext_link_t,
) -> ZResult {
    guarded(|| {
        if out_link.is_null() {
            return Z_ERR_NULL;
        }
        *out_link = 0;
        let Some(transport) = transport_of(transport) else {
            return Z_ERR_NULL;
        };
        if remote.is_null() {
            return Z_ERR_NULL;
        }
        let Ok(remote) = CStr::from_ptr(remote).to_str() else {
            return Z_EINVAL;
        };
        match transport.accepted(listener, remote) {
            Ok(link) => {
                *out_link = link;
                Z_OK
            }
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The loan of a transport: a cast.
///
/// # Safety
/// `this_` is null or an owned transport.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_loan(
    this_: *const zext_owned_transport_t,
) -> *const zext_loaned_transport_t {
    this_.cast::<zext_loaned_transport_t>()
}

/// The moved form of a transport, for `zext_transport_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned transport.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_move(
    this_: *mut zext_owned_transport_t,
) -> *mut zext_moved_transport_t {
    this_.cast::<zext_moved_transport_t>()
}

/// Release the program's reference and leave the gravestone. The configs and sessions that hold
/// the transport keep it; the program's `drop(context)` runs when the last of them goes. A second
/// drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved transport.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_drop(this_: *mut zext_moved_transport_t) {
    let _ = guarded(|| {
        if this_.is_null() {
            return Z_OK;
        }
        let handle = (*this_)._this.handle;
        (*this_)._this = zext_owned_transport_t::null_value();
        if !handle.is_null() {
            drop(Arc::from_raw(handle as *const AppTransport));
        }
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transport_null(this_: *mut zext_owned_transport_t) {
    if !this_.is_null() {
        *this_ = zext_owned_transport_t::null_value();
    }
}

/// Whether the slot holds a transport.
///
/// # Safety
/// `this_` is null or an owned transport.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transport_check(
    this_: *const zext_owned_transport_t,
) -> bool {
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

/// Why an open over the transport `config` names would be refused before any link is opened, or
/// `None` when every locator it names, each of its connect locators among them, is one the
/// transport carries on this engine.
///
/// A config with neither a connect nor a listen locator would scout on the system's sockets, which
/// the transport replaces, and is refused as a capability the engine lacks. A locator no kind
/// carries (`tls/`, `serial/`, ...) is refused as an unknown scheme, and so is one of a kind this
/// build carries no link of, as the same locator over the system's sockets is: a `udp/` dial or
/// listen without pico's unicast UDP link (`link-udp`), a group without the multicast transport.
pub(crate) fn refused_open<'a>(
    connect: impl IntoIterator<Item = &'a str>,
    listen: Option<&'a str>,
) -> Option<ZResult> {
    use wz_session_core::app_link_table::kind_for_locator;
    let mut connect = connect.into_iter().peekable();
    if connect.peek().is_none() && listen.is_none() {
        return Some(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    let dialled = connect.map(|locator| (locator, false));
    for (locator, is_listen) in dialled.chain(listen.map(|locator| (locator, true))) {
        let carried = match kind_for_locator(locator, is_listen) {
            None => false,
            Some(
                AppLinkKind::StreamDial | AppLinkKind::StreamListen | AppLinkKind::StreamAccepted,
            ) => true,
            Some(
                AppLinkKind::Datagram | AppLinkKind::DatagramListen | AppLinkKind::DatagramAccepted,
            ) => DATAGRAMS_CARRIED,
            Some(AppLinkKind::Group) => GROUPS_CARRIED,
        };
        if !carried {
            return Some(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
        }
    }
    None
}

/// Whether this build carries datagram links, dialled and listened for: a build with pico's unicast
/// UDP link (`link-udp`, `Z_FEATURE_LINK_UDP_UNICAST`), on either engine, as over the system's
/// sockets; the cooperative engine then accepts on a `udp/` listener each source the program tells
/// apart.
const DATAGRAMS_CARRIED: bool = cfg!(feature = "link-udp");

/// Whether this build joins groups: the multicast transport, either engine's.
const GROUPS_CARRIED: bool = cfg!(feature = "multicast-transport");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN};
    use core::sync::atomic::{AtomicUsize, Ordering};

    unsafe extern "C" fn refuse_open(
        _context: *mut c_void,
        _link: zext_link_t,
        _kind: zext_link_kind_t,
        _locator: *const c_char,
    ) -> zext_link_result_t {
        ZEXT_LINK_FAILED
    }

    unsafe extern "C" fn refuse_send(
        _context: *mut c_void,
        _link: zext_link_t,
        _data: *const u8,
        _len: usize,
        _written: *mut usize,
    ) -> zext_link_result_t {
        ZEXT_LINK_FAILED
    }

    unsafe extern "C" fn ignore_close(_context: *mut c_void, _link: zext_link_t) {}

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the test's counter, alive for the test.
        unsafe { &*(context as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
    }

    /// The locator the program's open reads is the locator's bytes and a NUL, held in place: one
    /// of the longest kind's bound, a group's endpoint of `MAX_GROUP_ENDPOINT_LEN` bytes, is read
    /// back whole (the CONTROL), and one a byte longer and one with a NUL of its own are refused.
    /// Turned red by a row a byte short or sized by a locator's bound alone (the control refused),
    /// a NUL left out (the read-back runs on) or the length check left out.
    #[test]
    fn the_locator_the_program_reads_is_held_in_place_to_the_bound() {
        use wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN;
        let head = "udp/239.7.7.7:7447#iface=lo;pad=";
        let at_bound = alloc::format!("{head}{}", "1".repeat(MAX_GROUP_ENDPOINT_LEN - head.len()));
        assert_eq!(at_bound.len(), MAX_GROUP_ENDPOINT_LEN);
        for locator in ["tcp/127.0.0.1:7447", at_bound.as_str()] {
            let held = CLocator::new(locator).expect("CONTROL: a locator within the bound is held");
            // SAFETY: the row holds a NUL within it, and lives past the read.
            let read = unsafe { CStr::from_ptr(held.as_ptr()) };
            assert_eq!(read.to_bytes(), locator.as_bytes());
        }
        assert!(CLocator::new(&alloc::format!("{at_bound}1")).is_none());
        assert!(CLocator::new("tcp/127.0.0.1:7447\0#iface=lo").is_none());
    }

    /// The program's table is read no further than its `struct_size`: this build's table whole, a
    /// table that ends after `close` in a buffer exactly that long (its `drop` then absent, so not
    /// run), a table longer than this build's with its tail zero, each made a transport; a size
    /// short of `close` and 0 refused with `Z_EINVAL`, a longer table with a byte set past this
    /// build's refused with `ZEXT_ERR_UNSUPPORTED`, each leaving the gravestone. Turned red by a
    /// door that reads the whole table whatever its size, or skips the tail's check.
    #[test]
    fn the_table_is_read_no_further_than_its_size() {
        let drops = AtomicUsize::new(0);
        let full = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: &drops as *const AtomicUsize as *mut c_void,
            open: Some(refuse_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: Some(count_drop),
        };
        let mut made = 0;
        crate::sized_in::the_size_rule_holds(&full, Z_OK, |at| {
            let mut this = zext_owned_transport_t::null_value();
            // SAFETY: `this` is writable and `at` holds its `struct_size` bytes.
            let code = unsafe { zext_transport_new(&mut this, at) };
            // SAFETY: `this` is a live slot.
            let live = unsafe { zext_internal_transport_check(&this) };
            assert_eq!(live, code == Z_OK);
            if live {
                made += 1;
                // SAFETY: a live transport, dropped once.
                unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
            }
            code
        });
        assert_eq!(made, 3, "the whole, the base and the zero-tailed tables");
        assert_eq!(
            drops.load(Ordering::SeqCst),
            2,
            "a table of the base has no drop to run"
        );
    }

    unsafe extern "C" fn accept_open(
        _context: *mut c_void,
        _link: zext_link_t,
        _kind: zext_link_kind_t,
        _locator: *const c_char,
    ) -> zext_link_result_t {
        ZEXT_LINK_OK
    }

    /// A link the program says failed is closed with the cause it said; a cause of no kind, a null
    /// cause or transport, a link the transport does not hold and one already closed are refused,
    /// each leaving the link as it was; the struct is read no further than its size. Turned red by
    /// a door that drops the cause, or closes a link before the cause is read.
    #[test]
    fn a_failed_link_is_closed_with_the_cause_the_program_said() {
        use crate::link_cause::{zext_link_cause_t, ZEXT_LINK_CAUSE_REFUSED};
        use crate::result::{ZEXT_ERR_LINK_CLOSED, ZEXT_ERR_LINK_UNKNOWN};
        use wz_session_core::app_link::AppLinkState;
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::link::{LinkCause, LinkCauseKind, LostCause};
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: core::ptr::null_mut(),
            open: Some(accept_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: None,
        };
        let mut this = zext_owned_transport_t::null_value();
        // SAFETY: `this` is writable and `calls` a whole table.
        assert_eq!(unsafe { zext_transport_new(&mut this, &calls) }, Z_OK);
        // SAFETY: `this` is a live transport for the test.
        let loan = unsafe { zext_transport_loan(&this) };
        // SAFETY: as above.
        let transport = unsafe { transport_of(loan) }.expect("a live transport");
        let open = || {
            transport.begin_open(
                AppLinkKind::StreamDial,
                "tcp/192.0.2.8:7447",
                Quota::at_most(1 << 12),
            )
        };
        let cause = zext_link_cause_t {
            struct_size: core::mem::size_of::<zext_link_cause_t>(),
            kind: ZEXT_LINK_CAUSE_REFUSED,
            reserved: [0; 3],
            native: 111,
        };
        let link = open();
        assert_eq!(
            transport.with(|table| table.state(link)),
            Some(AppLinkState::Open)
        );
        let no_kind = zext_link_cause_t { kind: 9, ..cause };
        // SAFETY: a live transport; each cause is a whole struct or null.
        unsafe {
            assert_eq!(zext_transport_failed(loan, link, &no_kind), Z_EINVAL);
            assert_eq!(
                zext_transport_failed(loan, link, core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_transport_failed(core::ptr::null(), link, &cause),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_transport_failed(loan, link.wrapping_add(1000), &cause),
                ZEXT_ERR_LINK_UNKNOWN
            );
        }
        assert_eq!(
            transport.with(|table| (table.state(link), table.end_cause(link))),
            (Some(AppLinkState::Open), None),
            "a refused call leaves the link as it was"
        );
        // SAFETY: as above.
        assert_eq!(unsafe { zext_transport_failed(loan, link, &cause) }, Z_OK);
        assert_eq!(
            transport.with(|table| (table.state(link), table.end_cause(link))),
            (
                Some(AppLinkState::Closed),
                Some(LostCause::Stated(LinkCause::new(
                    LinkCauseKind::Refused,
                    111
                )))
            )
        );
        // SAFETY: as above.
        assert_eq!(
            unsafe { zext_transport_failed(loan, link, &cause) },
            ZEXT_ERR_LINK_CLOSED
        );
        crate::sized_in::the_size_rule_holds(&cause, Z_OK, |at| {
            let link = open();
            // SAFETY: a live transport; `at` holds its `struct_size` bytes.
            unsafe { zext_transport_failed(loan, link, at) }
        });
        // SAFETY: the test's transport, dropped once.
        unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
    }

    /// The table's base ends after its last required call.
    #[test]
    fn the_tables_base_ends_after_close() {
        use crate::sized_in::SizedIn;
        assert_eq!(
            zext_transport_t::BASE,
            core::mem::offset_of!(zext_transport_t, close)
                + core::mem::size_of::<Option<zext_transport_close_fn>>()
        );
    }

    #[test]
    fn the_kind_numbers_are_the_tables() {
        assert_eq!(ZEXT_LINK_STREAM_DIAL, 0);
        assert_eq!(ZEXT_LINK_STREAM_LISTEN, 1);
        assert_eq!(ZEXT_LINK_DATAGRAM, 2);
        assert_eq!(ZEXT_LINK_GROUP, 3);
        assert_eq!(ZEXT_LINK_DATAGRAM_LISTEN, 4);
    }

    #[test]
    fn a_full_link_and_a_sourceless_group_datagram_answer_their_codes() {
        assert_eq!(
            refusal_code(InboundRefusal::Full),
            crate::result::ZEXT_ERR_LINK_FULL
        );
        assert_eq!(refusal_code(InboundRefusal::NoSource), Z_ERR_NULL);
        assert_eq!(refusal_code(InboundRefusal::TooLarge), Z_EINVAL);
        assert_eq!(
            refusal_code(InboundRefusal::NoSuchLink),
            crate::result::ZEXT_ERR_LINK_UNKNOWN
        );
    }

    #[test]
    fn an_open_answer_outside_the_four_is_a_refusal() {
        assert_eq!(open_answer(ZEXT_LINK_OK), ProgramOpen::Up);
        assert_eq!(open_answer(ZEXT_LINK_WOULD_BLOCK), ProgramOpen::Pending);
        for answer in [ZEXT_LINK_CLOSED, ZEXT_LINK_FAILED, 4, -1, i8::MIN] {
            assert_eq!(open_answer(answer), ProgramOpen::Refused, "{answer}");
        }
    }

    #[test]
    fn a_send_answer_maps_onto_what_the_session_does() {
        assert_eq!(send_answer(ZEXT_LINK_OK, 7), ProgramSend::Wrote(7));
        assert_eq!(
            send_answer(ZEXT_LINK_WOULD_BLOCK, 7),
            ProgramSend::WouldBlock
        );
        assert_eq!(send_answer(ZEXT_LINK_CLOSED, 0), ProgramSend::Closed);
        assert_eq!(send_answer(ZEXT_LINK_FAILED, 0), ProgramSend::Failed);
        assert_eq!(send_answer(9, 0), ProgramSend::Failed);
    }

    #[test]
    fn an_open_over_the_transport_is_refused_for_what_it_does_not_carry() {
        assert_eq!(refused_open(Some("tcp/192.0.2.8:7447"), None), None);
        assert_eq!(refused_open(None, Some("tcp/192.0.2.8:7447")), None);
        assert_eq!(
            refused_open(Some("tcp/192.0.2.8:7447"), Some("tcp/192.0.2.9:7447")),
            None
        );
        assert_eq!(refused_open(None, None), Some(ZEXT_ERR_UNSUPPORTED));
        assert_eq!(
            refused_open(Some("tls/192.0.2.8:7447"), None),
            Some(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        );
        // Each connect locator is judged, not the first alone.
        assert_eq!(
            refused_open(["tcp/192.0.2.8:7447", "tcp/192.0.2.9:7447"], None),
            None
        );
        assert_eq!(
            refused_open(["tcp/192.0.2.8:7447", "tls/192.0.2.9:7447"], None),
            Some(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)
        );
        let refused_unless =
            |carried: bool| (!carried).then_some(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
        assert_eq!(
            refused_open(None, Some("udp/192.0.2.8:7447")),
            refused_unless(DATAGRAMS_CARRIED)
        );
        assert_eq!(
            refused_open(Some("udp/192.0.2.8:7447"), None),
            refused_unless(DATAGRAMS_CARRIED)
        );
        assert_eq!(
            refused_open(None, Some("udp/239.4.5.6:7447#iface=lan7")),
            refused_unless(GROUPS_CARRIED)
        );
    }

    /// The cooperative engine dials `udp/` and listens on it over the program's transport in a
    /// build with the UDP link, so neither is refused before the open.
    #[cfg(all(not(feature = "engine-tokio"), feature = "link-udp"))]
    #[test]
    fn the_cooperative_engine_carries_a_udp_dial_and_a_udp_listen() {
        assert_eq!(refused_open(Some("udp/192.0.2.8:7447"), None), None);
        assert_eq!(refused_open(None, Some("udp/192.0.2.8:7447")), None);
        assert_eq!(
            refused_open(Some("udp/192.0.2.8:7447"), Some("udp/192.0.2.9:7447")),
            None
        );
    }
}
