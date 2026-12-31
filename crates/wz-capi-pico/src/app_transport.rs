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
//! under the port's lock, and the links over it are the cooperative engine's
//! (`wz_runtime_coop::app_link`), the one engine that carries a program's transport. This file is the pico ABI's names, result codes and ownership around
//! them; the port that turns the program's function pointers into the calls the engine makes is
//! the one every C ABI over the cooperative engine shares (`wz_capi_coop::program_port`).
//!
//! # Who owns the transport
//!
//! The program makes the transport (`zext_transport_new_in`) and holds it, and the calls it makes
//! name it. Not the config: a config that dials makes `z_open` wait for the handshake, whose bytes
//! the program hands in through `zext_transport_received` from its own thread WHILE `z_open`
//! runs, so the program needs the object before the session exists and apart from the config,
//! which `z_open` consumes. `zext_config_set_transport` gives a config a reference to it; the
//! session opened from that config holds one for as long as it has a link; the program's own
//! drops when it drops it. The program's `drop(context)` runs once, when the last of them goes.
//! The transport lies in storage the program gives, as long as `zext_transport_storage_size` says,
//! which is the program's again once that drop ran.
//!
//! # Handles
//!
//! The session names every link: `open` is handed the handle of the link it opens, which is in
//! the transport's table before `open` is called, so a program that reports the link up from its
//! own thread before `open` returns finds it. A stream the program accepts on a listener is named
//! by `zext_transport_accepted`, which returns its handle. A handle is never reused.

use core::ffi::{c_char, c_void, CStr};
use core::hint::cold_path;

use wz_capi_coop::program_port::{self, PortCalls};
use wz_session_core::app_link_table::{AppLinkKind, DatagramFacts, DatagramMeta, InboundRefusal};
use wz_session_core::app_transport::{AppTransport, TransportHold};

use crate::abi::z_loaned_config_t;
use crate::config::stating;
use crate::ffi::{guard_val, guarded, size_into};
use crate::lent::Lent;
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
pub const ZEXT_LINK_OK: zext_link_result_t = program_port::LINK_OK;
/// Not now: the open is under way, or the send took nothing and `writable` follows.
pub const ZEXT_LINK_WOULD_BLOCK: zext_link_result_t = program_port::LINK_WOULD_BLOCK;
/// The link is closed.
pub const ZEXT_LINK_CLOSED: zext_link_result_t = program_port::LINK_CLOSED;
/// The open or the send failed.
pub const ZEXT_LINK_FAILED: zext_link_result_t = program_port::LINK_FAILED;

/// What the program tells the session of a link.
pub type zext_link_event_t = u8;
/// The link the session asked to open is up.
pub const ZEXT_LINK_EVENT_CONNECTED: zext_link_event_t = program_port::EVENT_CONNECTED;
/// The link is gone, or its open failed.
pub const ZEXT_LINK_EVENT_CLOSED: zext_link_event_t = program_port::EVENT_CLOSED;
/// A link whose send would block takes bytes again.
pub const ZEXT_LINK_EVENT_WRITABLE: zext_link_event_t = program_port::EVENT_WRITABLE;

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

/// The facts the program hands with every group datagram (`zext_transport_t::datagram_facts`).
pub type zext_datagram_facts_t = u32;
/// Each group datagram is handed with the address it was sent to
/// (`zext_datagram_meta_t::destination`).
pub const ZEXT_DATAGRAM_FACT_DESTINATION: zext_datagram_facts_t = DatagramFacts::DESTINATION.bits();
/// Each group datagram is handed with the interface it arrived on
/// (`zext_datagram_meta_t::iface`).
pub const ZEXT_DATAGRAM_FACT_INTERFACE: zext_datagram_facts_t = DatagramFacts::INTERFACE.bits();

/// The calls the program supplies. `open`, `send` and `close` are required; `drained` and `drop`
/// may be NULL. `struct_size` is the program's `sizeof` of the struct (`crate::sized`): a call
/// added later lies past the base, and a program's table that ends before it has it as NULL.
/// `datagram_facts`, past the base, is what the program hands with every group datagram
/// (`ZEXT_DATAGRAM_FACT_*`), 0 in a table that ends before it. `reserved` holds the bytes a 64-bit
/// target would leave as padding after it, so every byte of the table is a member: zero, and a
/// table that sets it is refused.
#[repr(C)]
pub struct zext_transport_t {
    pub struct_size: usize,
    pub context: *mut c_void,
    pub open: Option<zext_transport_open_fn>,
    pub send: Option<zext_transport_send_fn>,
    pub close: Option<zext_transport_close_fn>,
    pub drained: Option<zext_transport_drained_fn>,
    pub drop: Option<zext_transport_drop_fn>,
    pub datagram_facts: zext_datagram_facts_t,
    pub reserved: u32,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a null
// context, a NULL call, no fact).
unsafe impl crate::sized_in::SizedIn for zext_transport_t {
    /// The table up to its last required call, `close`: `drained` and `drop` may be absent.
    const BASE: usize = core::mem::offset_of!(zext_transport_t, drained);
}

/// What the program hands with one datagram (`zext_transport_received_meta`): the locator it came
/// from, the address it was sent to and the interface it arrived on, each NUL-terminated or NULL.
/// `struct_size` is the program's `sizeof` of the struct (`crate::sized`): `destination` and
/// `iface` lie past the base and read as NULL in a struct that ends before them. Not `interface`,
/// which a Windows SDK header defines as a macro, so no C program could name the member.
#[repr(C)]
pub struct zext_datagram_meta_t {
    pub struct_size: usize,
    pub source: *const c_char,
    pub destination: *const c_char,
    pub iface: *const c_char,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a NULL
// string).
unsafe impl crate::sized_in::SizedIn for zext_datagram_meta_t {
    /// The struct up to `source`, which a group's datagram requires.
    const BASE: usize = core::mem::offset_of!(zext_datagram_meta_t, destination);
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

/// What a refused call of the program's returns.
pub(crate) fn refusal_code(refusal: InboundRefusal) -> ZResult {
    match refusal {
        InboundRefusal::NoSuchLink => crate::result::ZEXT_ERR_LINK_UNKNOWN,
        InboundRefusal::NotOpen => crate::result::ZEXT_ERR_LINK_NOT_OPEN,
        InboundRefusal::Closed => crate::result::ZEXT_ERR_LINK_CLOSED,
        InboundRefusal::WrongKind => crate::result::ZEXT_ERR_LINK_KIND,
        InboundRefusal::Full => crate::result::ZEXT_ERR_LINK_FULL,
        // A group's datagram must name the member it came from.
        InboundRefusal::NoSource => Z_ERR_NULL,
        // A group's datagram came without a fact the program's table says each one carries.
        InboundRefusal::FactMissing => Z_EINVAL,
        // No storage of the link could hold it: handed in again it is refused again.
        InboundRefusal::TooLarge => Z_EINVAL,
        // The call does not fit the loan of the link's place.
        InboundRefusal::Lent => Z_EINVAL,
        // The session holds a link in every row it took for its links: zenoh-pico's answer to
        // storage it cannot take.
        InboundRefusal::NoRoom => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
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
    // The handle's hold stands while the loan is used.
    Some(TransportHold::value_of((*this_).handle))
}

/// The bytes of storage a transport takes, written to `out`: as many wherever the storage starts.
///
/// Z_OK; Z_ERR_NULL for a NULL `out`.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_storage_size(out: *mut usize) -> ZResult {
    // SAFETY: the caller's.
    guarded(|| unsafe { size_into(out, Ok(Some(Lent::told(TransportHold::LAYOUT)))) })
}

/// A transport over the program's calls in `transport`, which is copied no further than its
/// `struct_size` (`crate::sized_in::read_in`), lying in the `len` bytes at `storage`. `this_` holds
/// the gravestone on every error, and the storage is then untouched.
///
/// Z_OK; Z_ERR_NULL for a NULL `this_`, `storage` or `transport`, or a NULL `open`, `send` or
/// `close`;
/// Z_EINVAL for a `struct_size` short of `close`, or a `len` short of what
/// `zext_transport_storage_size` says;
/// ZEXT_ERR_UNSUPPORTED for a `datagram_facts` bit no `ZEXT_DATAGRAM_FACT_*` names, for a
/// `reserved` that is not 0, or for a `struct_size` past this build's
/// table with a call set this build does not have.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes, and stays where it is and is
/// used for nothing else until the transport's `drop(context)` ran; `transport` is null or holds
/// `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_new_in(
    this_: *mut zext_owned_transport_t,
    storage: *mut c_void,
    len: usize,
    transport: *const zext_transport_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_transport_t::null_value();
        if storage.is_null() {
            return Z_ERR_NULL;
        }
        let calls = match crate::sized_in::read_in(transport) {
            Ok(calls) => calls,
            Err(code) => return code,
        };
        let (Some(open), Some(send), Some(close)) = (calls.open, calls.send, calls.close) else {
            return Z_ERR_NULL;
        };
        // A later library may give the member a meaning; this one has none to give it.
        if calls.reserved != 0 {
            return crate::result::ZEXT_ERR_UNSUPPORTED;
        }
        let Some(facts) = DatagramFacts::from_bits(calls.datagram_facts) else {
            return crate::result::ZEXT_ERR_UNSUPPORTED;
        };
        // Judged before the calls are taken, whose drop is the program's.
        let Some(at) = Lent::lay_in(storage, len, TransportHold::LAYOUT) else {
            return crate::ffi::short_storage(Lent::told(TransportHold::LAYOUT), len);
        };
        let calls =
            PortCalls::of_program(calls.context, open, send, close, calls.drained, calls.drop);
        // The links of a session the application drives are called for on its drive thread, which
        // the transport names by the calling thread's word: the cooperative engine's sessions
        // alone. The single-threaded arm names it only where a session may be driven so.
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        let thread: Option<fn() -> usize> = Some(crate::drive_mode::calling_word);
        #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
        let thread = None;
        let transport = program_port::transport(calls, facts, thread);
        *this_ = zext_owned_transport_t {
            handle: TransportHold::place_at(at, transport).into_raw(),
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
    stating(config, |state| {
        if transport.is_null() || (*transport).handle.is_null() {
            return Err(Z_ERR_NULL);
        }
        // One more reference, for the config: the program's own stays its own.
        let shared = TransportHold::clone(&TransportHold::lent((*transport).handle));
        state.transport = Some(shared);
        Ok(())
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
            cold_path();
            return Z_ERR_NULL;
        };
        let bytes: &[u8] = if len == 0 {
            &[]
        } else if data.is_null() {
            cold_path();
            return Z_ERR_NULL;
        } else {
            core::slice::from_raw_parts(data, len)
        };
        let source = if source.is_null() {
            None
        } else {
            match CStr::from_ptr(source).to_str() {
                Ok(text) => Some(text),
                Err(_) => {
                    cold_path();
                    return Z_EINVAL;
                }
            }
        };
        match transport.received(link, bytes, source) {
            Ok(()) => Z_OK,
            Err(refusal) => {
                cold_path();
                refusal_code(refusal)
            }
        }
    })
}

/// `zext_transport_received` with what the program hands with the datagram in `meta` (read no
/// further than its `struct_size`): the locator it came from, the address it was sent to and the
/// interface it arrived on. On a group link a datagram with a destination goes to every open group
/// link of the transport that keeps it (its group's or a `#join=` group's
/// `udp/<address>:<port>`, in its canonical text), on the interface it arrived on where both name
/// one, whichever group link it is handed on; one that no open group link keeps is dropped and
/// the call answers Z_OK. On any other link the destination and interface are not read.
///
/// Z_OK; Z_ERR_NULL for a NULL transport or meta, NULL data with a length, or a group datagram
/// with no source; Z_EINVAL for a `struct_size` short of `source`, a string that is not UTF-8,
/// a group datagram without a fact the transport's `datagram_facts` states, or more than a link
/// could ever hold at once; ZEXT_ERR_UNSUPPORTED for a longer struct with a byte set past this
/// build's; and the codes of `zext_transport_received` for the link it is handed on, or, with a
/// destination, for a link that keeps it (ZEXT_ERR_LINK_FULL: nothing was taken by any).
///
/// # Safety
/// `transport` is null or a loan of a live transport; `data` is null or `len` readable bytes;
/// `meta` is null or holds `struct_size` readable bytes, each string of it null or a C string.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_received_meta(
    transport: *const zext_loaned_transport_t,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    meta: *const zext_datagram_meta_t,
) -> ZResult {
    guarded(|| {
        let Some(transport) = transport_of(transport) else {
            return Z_ERR_NULL;
        };
        let meta = match crate::sized_in::read_in(meta) {
            Ok(meta) => meta,
            Err(code) => return code,
        };
        let bytes: &[u8] = if len == 0 {
            &[]
        } else if data.is_null() {
            return Z_ERR_NULL;
        } else {
            core::slice::from_raw_parts(data, len)
        };
        let (Ok(source), Ok(destination), Ok(interface)) = (
            text_of(meta.source),
            text_of(meta.destination),
            text_of(meta.iface),
        ) else {
            return Z_EINVAL;
        };
        let meta = DatagramMeta {
            source,
            destination,
            interface,
        };
        match transport.received_meta(link, bytes, meta) {
            Ok(()) => Z_OK,
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The text of a C string the program hands, `None` for NULL; refused when it is not UTF-8.
///
/// # Safety
/// `text` is null or a C string, alive for `'a`.
unsafe fn text_of<'a>(text: *const c_char) -> Result<Option<&'a str>, core::str::Utf8Error> {
    if text.is_null() {
        return Ok(None);
    }
    CStr::from_ptr(text).to_str().map(Some)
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
        let Some(event) = program_port::event_of(event) else {
            return Z_EINVAL;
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
/// struct or a kind no `ZEXT_LINK_CAUSE_*` names; ZEXT_ERR_UNSUPPORTED for a reserved byte set, and
/// for a longer struct with a byte set past this build's; ZEXT_ERR_LINK_UNKNOWN for a link the transport does not hold;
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
        if cause.reserved != [0; 3] {
            return crate::result::ZEXT_ERR_UNSUPPORTED;
        }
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
    crate::abi::owned_row!(drop zext_owned_transport_t, zext_transport_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_transport_t>::facts());
}

/// Let go of the transport a live handle holds, its share of it.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_transport(handle: *mut c_void) {
    drop(TransportHold::from_raw(handle));
}

crate::abi::impl_type_facts!(
    zext_owned_transport_t,
    Some(free_transport as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transport_null(this_: *mut zext_owned_transport_t) {
    crate::abi::owned_row!(null zext_owned_transport_t, zext_internal_transport_null);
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
    crate::abi::owned_row!(check zext_owned_transport_t, zext_internal_transport_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

/// Whether a transport carries `locator` on this engine, a listen one where `listen` holds: an open
/// over the program's transport refuses one it does not as an unknown scheme. No link of a program's
/// is of another scheme (`tls/`, `serial/`, ...) or of a locator with no address, and a build
/// carries none of a kind it has no link of, as over the system's sockets: a `udp/` dial or listen
/// without pico's unicast UDP link (`link-udp`), a group without the multicast transport.
pub(crate) fn carries(locator: &str, listen: bool) -> bool {
    use wz_session_core::endpoint::{read_endpoint, Scheme};
    let read = read_endpoint(locator);
    if read.address.is_empty() {
        return false;
    }
    match read.scheme {
        Scheme::Tcp => true,
        // A `udp/` listen that names an interface is a group, one that names none a datagram
        // listener, asked only of a build that carries one of the two alone.
        Scheme::Udp if DATAGRAMS_CARRIED != GROUPS_CARRIED => {
            let group = listen
                && read
                    .config
                    .split(';')
                    .any(|pair| pair.starts_with("iface="));
            group == GROUPS_CARRIED
        }
        Scheme::Udp => DATAGRAMS_CARRIED,
        _ => false,
    }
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
    use crate::result::ZEXT_ERR_UNSUPPORTED;
    use crate::short_storage::lies_in_what_it_was_told;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_test_support::program_storage::ProgramStorage;
    use wz_session_core::app_link_table::ProgramEvent;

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

    /// Storage of the test's own, which nothing else is given.
    fn storage() -> &'static ProgramStorage {
        ProgramStorage::leaked(zext_transport_storage_size)
    }

    /// The transport over `calls` in a storage of its own, made in `this`, or the refusal's code.
    ///
    /// # Safety
    /// `this` is writable and `calls` holds its `struct_size` bytes.
    unsafe fn made(this: *mut zext_owned_transport_t, calls: *const zext_transport_t) -> ZResult {
        let storage = storage();
        // SAFETY: the caller's, and a storage nothing else is given.
        unsafe { zext_transport_new_in(this, storage.at(), storage.bytes(), calls) }
    }

    /// The transport lies in the storage the program gives, and a config's reference and the
    /// program's own hold it there until the last goes, when the program's drop runs once; a NULL
    /// storage is refused with `Z_ERR_NULL`, the slot left the gravestone and nothing of the
    /// program's called. Turned red by a transport made anywhere but the storage, or by a door that
    /// takes a NULL storage.
    #[test]
    fn a_transport_lies_in_the_programs_storage_and_a_null_one_is_refused() {
        let drops = AtomicUsize::new(0);
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: &drops as *const AtomicUsize as *mut c_void,
            open: Some(refuse_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: Some(count_drop),
            datagram_facts: 0,
            reserved: 0,
        };
        let mut this = zext_owned_transport_t {
            handle: core::ptr::NonNull::dangling().as_ptr(),
        };
        // SAFETY: `this` is writable and `calls` a whole table; the storage is null.
        let code =
            unsafe { zext_transport_new_in(&mut this, core::ptr::null_mut(), usize::MAX, &calls) };
        assert_eq!(code, Z_ERR_NULL);
        // SAFETY: `this` is a live slot.
        assert!(!unsafe { zext_internal_transport_check(&this) });
        let storage = storage();
        // SAFETY: as above, the storage the test's own.
        assert_eq!(
            unsafe { zext_transport_new_in(&mut this, storage.at(), storage.bytes(), &calls) },
            Z_OK
        );
        let bytes = storage.at() as usize..storage.at() as usize + storage.bytes();
        assert!(
            bytes.contains(&(this.handle as usize)),
            "the transport lies in the storage"
        );
        let mut config = crate::abi::z_owned_config_t::null_value();
        // SAFETY: a writable local.
        assert_eq!(
            unsafe { crate::config::z_config_default(&mut config) },
            Z_OK
        );
        // SAFETY: a live config and a loan of the live transport.
        let set = unsafe {
            zext_config_set_transport(
                crate::config::z_config_loan_mut(&mut config),
                zext_transport_loan(&this),
            )
        };
        assert_eq!(set, Z_OK);
        // SAFETY: the test's transport, dropped once.
        unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
        assert_eq!(drops.load(Ordering::SeqCst), 0, "the config holds it");
        // SAFETY: the test's config, dropped once.
        unsafe { crate::config::z_config_drop(crate::config::z_config_move(&mut config)) };
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the last reference let it go"
        );
    }

    /// A transport lies in as many bytes as the size call says wherever they start, and in one fewer
    /// from nowhere: `Z_EINVAL`, the slot left the gravestone, nothing written of the storage and
    /// nothing of the program's called. Turned red by a size that leaves out what the alignment may
    /// skip, or by a door that calls the program's drop for a transport it did not make.
    #[test]
    fn a_transport_lies_in_the_storage_it_was_told_wherever_it_starts() {
        let drops = AtomicUsize::new(0);
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: &drops as *const AtomicUsize as *mut c_void,
            open: Some(refuse_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: Some(count_drop),
            datagram_facts: 0,
            reserved: 0,
        };
        let mut taken = 0;
        let lay = |at: *mut c_void, len: usize| {
            let mut this = zext_owned_transport_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            // SAFETY: a slot of the test's, a storage of `len` bytes and a whole table.
            unsafe {
                let code = zext_transport_new_in(&mut this, at, len, &calls);
                assert_eq!(zext_internal_transport_check(&this), code == Z_OK);
                assert_eq!(drops.load(Ordering::SeqCst), taken);
                taken += usize::from(code == Z_OK);
                zext_transport_drop(zext_transport_move(&mut this));
                assert_eq!(drops.load(Ordering::SeqCst), taken);
                code
            }
        };
        // SAFETY: `lay` dropped the one hold of the transport it made.
        unsafe { lies_in_what_it_was_told(zext_transport_storage_size, lay) };
        assert_ne!(taken, 0, "CONTROL: a transport was made");
        // SAFETY: a null count is refused.
        assert_eq!(
            unsafe { zext_transport_storage_size(core::ptr::null_mut()) },
            Z_ERR_NULL
        );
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
            datagram_facts: 0,
            reserved: 0,
        };
        let mut taken = 0;
        crate::sized_in::the_size_rule_holds(&full, Z_OK, |at| {
            let mut this = zext_owned_transport_t::null_value();
            // SAFETY: `this` is writable and `at` holds its `struct_size` bytes.
            let code = unsafe { made(&mut this, at) };
            // SAFETY: `this` is a live slot.
            let live = unsafe { zext_internal_transport_check(&this) };
            assert_eq!(live, code == Z_OK);
            if live {
                taken += 1;
                // SAFETY: a live transport, dropped once.
                unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
            }
            code
        });
        assert_eq!(taken, 3, "the whole, the base and the zero-tailed tables");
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

    /// A link the program says failed is closed with the cause it said; a cause of no kind or with a reserved byte set, a null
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
            datagram_facts: 0,
            reserved: 0,
        };
        let mut this = zext_owned_transport_t::null_value();
        // SAFETY: `this` is writable and `calls` a whole table.
        assert_eq!(unsafe { made(&mut this, &calls) }, Z_OK);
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
        let reserved = zext_link_cause_t {
            reserved: [0, 0, 1],
            ..cause
        };
        // SAFETY: a live transport; each cause is a whole struct or null.
        unsafe {
            assert_eq!(zext_transport_failed(loan, link, &no_kind), Z_EINVAL);
            assert_eq!(
                zext_transport_failed(loan, link, &reserved),
                ZEXT_ERR_UNSUPPORTED
            );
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

    /// Every byte of the table is a member, on a target of either pointer width: `reserved` takes
    /// the four bytes after `datagram_facts` that a 64-bit target leaves as padding, so the table
    /// is 64 bytes there and 36 on a 32-bit one. Turned red by a member that leaves a hole, or by a
    /// table that ends at `datagram_facts`.
    #[test]
    fn the_transport_table_has_no_padding_on_either_pointer_width() {
        let facts = core::mem::offset_of!(zext_transport_t, datagram_facts);
        let reserved = core::mem::offset_of!(zext_transport_t, reserved);
        assert_eq!(
            reserved,
            facts + core::mem::size_of::<zext_datagram_facts_t>()
        );
        assert_eq!(
            core::mem::size_of::<zext_transport_t>(),
            reserved + core::mem::size_of::<u32>()
        );
        let expected = if cfg!(target_pointer_width = "64") {
            64
        } else {
            36
        };
        assert_eq!(core::mem::size_of::<zext_transport_t>(), expected);
    }

    /// A table whose `reserved` is not 0 is refused with `ZEXT_ERR_UNSUPPORTED` and leaves the
    /// gravestone, as a set byte past this build's table is; the same table with it 0 is taken.
    /// Turned red by a door that does not read the member.
    #[test]
    fn a_table_that_sets_reserved_is_refused() {
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: core::ptr::null_mut(),
            open: Some(refuse_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: None,
            datagram_facts: 0,
            reserved: 1,
        };
        let mut this = zext_owned_transport_t::null_value();
        // SAFETY: `this` is writable and `calls` a whole table.
        let code = unsafe { made(&mut this, &calls) };
        assert_eq!(code, ZEXT_ERR_UNSUPPORTED);
        // SAFETY: `this` is a live slot.
        assert!(!unsafe { zext_internal_transport_check(&this) });
        let taken = zext_transport_t {
            reserved: 0,
            ..calls
        };
        // SAFETY: as above.
        assert_eq!(unsafe { made(&mut this, &taken) }, Z_OK);
        // SAFETY: the test's transport, dropped once.
        unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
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
        assert_eq!(refusal_code(InboundRefusal::FactMissing), Z_EINVAL);
        assert_eq!(
            refusal_code(InboundRefusal::NoSuchLink),
            crate::result::ZEXT_ERR_LINK_UNKNOWN
        );
        assert_eq!(
            refusal_code(InboundRefusal::NoRoom),
            crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
    }

    /// A locator is judged by its scheme, by whether it names an address, and a `udp/` listen by
    /// whether it names an interface, dialled and listened on alike. Turned red by a scheme the
    /// transport has no link of taken, or a group told from a datagram listener by its address.
    #[test]
    fn the_transport_carries_the_links_the_build_has_a_kind_for() {
        for listen in [false, true] {
            assert!(carries("tcp/192.0.2.8:7447", listen));
            for none in ["tls/192.0.2.8:7447", "serial/ttyS0", "tcp/", "tcp", ""] {
                assert!(!carries(none, listen), "{none:?}");
            }
            assert_eq!(carries("udp/192.0.2.8:7447", listen), DATAGRAMS_CARRIED);
        }
        for (group, listen, carried) in [
            ("udp/239.4.5.6:7447#iface=lan7", true, GROUPS_CARRIED),
            ("udp/239.4.5.6:7447#tout=5;iface=lan7", true, GROUPS_CARRIED),
            ("udp/239.4.5.6:7447#iface=lan7", false, DATAGRAMS_CARRIED),
            ("udp/239.4.5.6:7447#tout=5", true, DATAGRAMS_CARRIED),
        ] {
            assert_eq!(carries(group, listen), carried, "{group} {listen}");
        }
    }

    /// The cooperative engine dials `udp/` and listens on it over the program's transport in a
    /// build with the UDP link, so neither is refused before the open.
    #[cfg(feature = "link-udp")]
    #[test]
    fn the_cooperative_engine_carries_a_udp_dial_and_a_udp_listen() {
        assert!(carries("udp/192.0.2.8:7447", false));
        assert!(carries("udp/192.0.2.8:7447", true));
    }

    /// A transport whose program accepts every open and states `facts`, and its loan; the
    /// caller drops it with `zext_transport_drop`.
    fn transport_stating(facts: zext_datagram_facts_t) -> (ZResult, zext_owned_transport_t) {
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: core::ptr::null_mut(),
            open: Some(accept_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: None,
            datagram_facts: facts,
            reserved: 0,
        };
        let mut this = zext_owned_transport_t::null_value();
        // SAFETY: `this` is writable and `calls` a whole table.
        let code = unsafe { made(&mut this, &calls) };
        (code, this)
    }

    /// A group link over `transport` for `locator`, up at once.
    fn group_over(transport: &AppTransport, locator: &str) -> zext_link_t {
        use wz_session_core::limit_binding::Quota;
        transport.begin_open(AppLinkKind::Group, locator, Quota::at_most(1 << 12))
    }

    /// The next datagram queued on `link`, its bytes alone, or `None` for none.
    fn next_bytes(transport: &AppTransport, link: zext_link_t) -> Option<alloc::vec::Vec<u8>> {
        use wz_session_core::app_link_table::DatagramRead;
        match transport
            .with(|table| table.read_datagram(link, None, |datagram| datagram.to_received()))
        {
            DatagramRead::Datagram(received) => Some(received.bytes),
            _ => None,
        }
    }

    /// The numbers a C program states its facts and reads the code by are the header's.
    #[test]
    fn the_fact_and_code_numbers_are_the_headers() {
        assert_eq!(ZEXT_DATAGRAM_FACT_DESTINATION, 1);
        assert_eq!(ZEXT_DATAGRAM_FACT_INTERFACE, 2);
        assert_eq!(crate::result::ZEXT_ERR_GROUP_DESTINATION_UNKNOWN, -31);
    }

    /// The facts a table states reach its transport, a table that ends before them states none,
    /// and a bit no fact names is refused, leaving the gravestone. Turned red by facts left on the
    /// table unread, or an unknown bit taken.
    #[test]
    fn the_tables_facts_are_the_transports() {
        for (facts, stated) in [
            (0, DatagramFacts::default()),
            (ZEXT_DATAGRAM_FACT_DESTINATION, DatagramFacts::DESTINATION),
            (
                ZEXT_DATAGRAM_FACT_DESTINATION | ZEXT_DATAGRAM_FACT_INTERFACE,
                DatagramFacts::from_bits(3).expect("both"),
            ),
        ] {
            let (code, mut this) = transport_stating(facts);
            assert_eq!(code, Z_OK);
            // SAFETY: `this` is a live transport for the test.
            let transport = unsafe { transport_of(zext_transport_loan(&this)) }.expect("live");
            assert_eq!(transport.datagram_facts(), stated);
            // SAFETY: the test's transport, dropped once.
            unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
        }
        let (code, this) = transport_stating(4);
        assert_eq!(
            code,
            crate::result::ZEXT_ERR_UNSUPPORTED,
            "a fact this build does not read"
        );
        // SAFETY: `this` is a slot the door wrote.
        assert!(!unsafe { zext_internal_transport_check(&this) });
    }

    /// Over a transport that states the destination, a datagram handed on one group's link with
    /// another group's destination reaches that group's link alone; one with none is refused
    /// through either door; one for no group, one in a text other than the canonical and one for a
    /// group whose link is closing are dropped and counted, answered Z_OK. Turned red by a door
    /// that drops the destination, queues on the link it was handed on, or maps the missing fact
    /// to another code.
    #[test]
    fn a_group_datagram_goes_to_the_link_its_destination_names() {
        let (code, mut this) = transport_stating(ZEXT_DATAGRAM_FACT_DESTINATION);
        assert_eq!(code, Z_OK);
        // SAFETY: `this` is a live transport for the test.
        let loan = unsafe { zext_transport_loan(&this) };
        // SAFETY: as above.
        let transport = unsafe { transport_of(loan) }.expect("live");
        let g1 = group_over(transport, "udp/239.10.0.1:7452#iface=lo");
        let g2 = group_over(transport, "udp/239.7.7.2:7452#iface=lo");
        let v6 = group_over(transport, "udp/[ff02::7:2]:7452#iface=lo");
        let hand = |link, destination: Option<&core::ffi::CStr>| {
            let meta = zext_datagram_meta_t {
                struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
                source: c"udp/192.0.2.9:7000".as_ptr(),
                destination: destination.map_or(core::ptr::null(), core::ffi::CStr::as_ptr),
                iface: core::ptr::null(),
            };
            // SAFETY: a live loan, two readable bytes and a whole meta whose strings live.
            unsafe { zext_transport_received_meta(loan, link, b"hi".as_ptr(), 2, &meta) }
        };
        assert_eq!(hand(g1, Some(c"udp/239.7.7.2:7452")), Z_OK);
        assert_eq!(next_bytes(transport, g2), Some(b"hi".to_vec()));
        assert_eq!(
            next_bytes(transport, g1),
            None,
            "nothing on the link it was handed on"
        );
        assert_eq!(hand(g1, Some(c"udp/[ff02::7:2]:7452")), Z_OK);
        assert_eq!(
            next_bytes(transport, v6),
            Some(b"hi".to_vec()),
            "CONTROL: IPv6's text"
        );
        assert_eq!(
            transport.take_datagrams_for_no_link(),
            0,
            "CONTROL: nothing dropped"
        );

        assert_eq!(hand(g1, None), Z_EINVAL, "the stated fact is missing");
        // SAFETY: a live loan, readable bytes and a C string.
        let plain = unsafe {
            zext_transport_received(loan, g1, b"hi".as_ptr(), 2, c"udp/192.0.2.9:7000".as_ptr())
        };
        assert_eq!(
            plain, Z_EINVAL,
            "the door with no destination is refused alike"
        );
        for elsewhere in [
            c"udp/239.10.0.3:7452",
            c"udp/239.007.7.2:7452",
            c"udp/[FF02::7:2]:7452",
        ] {
            assert_eq!(hand(g1, Some(elsewhere)), Z_OK);
        }
        assert_eq!(transport.take_datagrams_for_no_link(), 3);
        let _ = transport.event(g2, ProgramEvent::Closed);
        assert_eq!(hand(g1, Some(c"udp/239.7.7.2:7452")), Z_OK);
        assert_eq!(
            transport.take_datagrams_for_no_link(),
            1,
            "a closing link is no target"
        );
        assert_eq!(next_bytes(transport, g1), None);
        // SAFETY: the test's transport, dropped once.
        unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
    }

    /// The meta is read no further than its `struct_size`: a struct that ends after `source` is
    /// a datagram of the link it is handed on, its destination absent; NULL meta, a size short of
    /// `source` and a byte set past this build's struct are refused, and a string that is not
    /// UTF-8 is refused. Turned red by a door that reads the destination past the program's size.
    #[test]
    fn the_datagram_meta_is_read_no_further_than_its_size() {
        let (code, mut this) = transport_stating(0);
        assert_eq!(code, Z_OK);
        // SAFETY: `this` is a live transport for the test.
        let loan = unsafe { zext_transport_loan(&this) };
        // SAFETY: as above.
        let transport = unsafe { transport_of(loan) }.expect("live");
        let own = group_over(transport, "udp/239.10.0.1:7452#iface=lo");
        let other = group_over(transport, "udp/239.10.0.2:7452#iface=lo");
        let full = zext_datagram_meta_t {
            struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
            source: c"udp/192.0.2.9:7000".as_ptr(),
            destination: core::ptr::null(),
            iface: core::ptr::null(),
        };
        crate::sized_in::the_size_rule_holds(&full, Z_OK, |at| {
            // SAFETY: a live loan, readable bytes and `at` holding its `struct_size` bytes.
            unsafe { zext_transport_received_meta(loan, own, b"x".as_ptr(), 1, at) }
        });
        assert_eq!(
            next_bytes(transport, own),
            Some(b"x".to_vec()),
            "its own link's"
        );
        assert_eq!(next_bytes(transport, other), None);
        // SAFETY: a live loan and readable bytes; NULL is the case the door handles itself.
        let null =
            unsafe { zext_transport_received_meta(loan, own, b"x".as_ptr(), 1, core::ptr::null()) };
        assert_eq!(null, Z_ERR_NULL);
        let not_text = [0xFFu8, 0];
        let meta = zext_datagram_meta_t {
            destination: not_text.as_ptr().cast(),
            ..full
        };
        // SAFETY: a live loan, readable bytes and a whole meta whose strings live.
        let code = unsafe { zext_transport_received_meta(loan, own, b"x".as_ptr(), 1, &meta) };
        assert_eq!(code, Z_EINVAL);
        // SAFETY: the test's transport, dropped once.
        unsafe { zext_transport_drop(zext_transport_move(&mut this)) };
    }

    /// Two sessions whose program carries one multicast group between them, each over a transport
    /// of its own: what one sends on the group is handed in on the other's link.
    #[cfg(all(feature = "peer", feature = "multicast-transport"))]
    mod group_port {
        use super::*;
        use crate::abi::z_moved_bytes_t;
        use crate::config::Z_CONFIG_LISTEN_KEY;
        use crate::session::{engine_held, session_handle};
        use crate::{
            z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
            z_config_move, z_declare_subscriber, z_open, z_open_options_default, z_open_options_t,
            z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t,
            z_owned_subscriber_t, z_put, z_session_drop, z_session_loan, z_session_move,
            z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
            z_view_keyexpr_t, zp_config_insert,
        };
        use alloc::sync::Arc;
        use core::ffi::CStr;
        use std::sync::Mutex;

        /// The group on a port the config names, and on one it leaves to the program's stack.
        const NAMED: &CStr = c"udp/239.1.2.3:7447#iface=wire0";
        const UNNAMED: &CStr = c"udp/239.1.2.3:0#iface=wire0";

        /// How a config names the group its session joins.
        #[derive(Clone, Copy, Debug)]
        enum By {
            /// The locator it listens on.
            Listen,
            /// A group row of its own.
            #[cfg(feature = "session-groups")]
            Row,
        }

        /// The program's stack: the transport of each of the two nodes and its link of the group.
        #[derive(Default)]
        struct Wire {
            ends: Mutex<[Option<(usize, zext_link_t)>; 2]>,
            /// The transports' own statement of what every group datagram is handed in with.
            facts: zext_datagram_facts_t,
            /// How many datagrams the nodes' stacks took.
            sent: AtomicUsize,
        }

        /// What a node's transport is called with.
        struct Side {
            wire: Arc<Wire>,
            node: usize,
            /// The program's reference to the node's transport, as an address.
            transport: usize,
        }

        unsafe extern "C" fn join(
            context: *mut c_void,
            link: zext_link_t,
            kind: zext_link_kind_t,
            _locator: *const c_char,
        ) -> zext_link_result_t {
            // SAFETY: the node's side, which stands for the test.
            let side = unsafe { &*context.cast::<Side>() };
            assert_eq!(kind, ZEXT_LINK_GROUP);
            side.wire.ends.lock().unwrap()[side.node] = Some((side.transport, link));
            ZEXT_LINK_OK
        }

        unsafe extern "C" fn send(
            context: *mut c_void,
            _link: zext_link_t,
            data: *const u8,
            len: usize,
            written: *mut usize,
        ) -> zext_link_result_t {
            // SAFETY: as in `join`.
            let side = unsafe { &*context.cast::<Side>() };
            let far = side.wire.ends.lock().unwrap()[1 - side.node];
            let stated = side.wire.facts & ZEXT_DATAGRAM_FACT_DESTINATION != 0;
            if let Some((transport, link)) = far {
                let meta = zext_datagram_meta_t {
                    struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
                    source: [c"udp/192.0.2.1:40001", c"udp/192.0.2.2:40002"][side.node].as_ptr(),
                    // The port the stack gave the group, whichever the config named.
                    destination: if stated {
                        c"udp/239.1.2.3:7447".as_ptr()
                    } else {
                        core::ptr::null()
                    },
                    iface: core::ptr::null(),
                };
                // SAFETY: the far node's transport, which stands for the test, and `len` bytes at
                // `data` valid for the call.
                let taken = unsafe {
                    let loan = zext_transport_loan(transport as *const zext_owned_transport_t);
                    zext_transport_received_meta(loan, link, data, len, &meta)
                };
                assert_eq!(taken, Z_OK, "the far node's link takes the datagram");
            }
            side.wire.sent.fetch_add(1, Ordering::SeqCst);
            // SAFETY: the session's out-parameter for the call.
            unsafe { *written = len };
            ZEXT_LINK_OK
        }

        unsafe extern "C" fn leave(context: *mut c_void, _link: zext_link_t) {
            // SAFETY: as in `join`.
            let side = unsafe { &*context.cast::<Side>() };
            side.wire.ends.lock().unwrap()[side.node] = None;
        }

        unsafe extern "C" fn heard(_: *const crate::z_loaned_sample_t, context: *mut c_void) {
            // SAFETY: the test's counter, alive for the test.
            unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }

        /// The transport of `node` on `wire`, which stands for the test process.
        fn transport_on(wire: &Arc<Wire>, node: usize) -> *mut zext_owned_transport_t {
            let this = Box::into_raw(Box::new(zext_owned_transport_t::null_value()));
            let side = Box::into_raw(Box::new(Side {
                wire: Arc::clone(wire),
                node,
                transport: this as usize,
            }));
            let calls = zext_transport_t {
                struct_size: core::mem::size_of::<zext_transport_t>(),
                context: side.cast(),
                open: Some(join),
                send: Some(send),
                close: Some(leave),
                drained: None,
                drop: None,
                datagram_facts: wire.facts,
                reserved: 0,
            };
            // SAFETY: a writable slot, a storage nothing else is given and a whole table.
            assert_eq!(unsafe { made(this, &calls) }, Z_OK);
            this
        }

        /// A peer's session that joins the group `locator` names over `transport` and does nothing
        /// but at its steps, or what its open answered.
        fn joined(
            transport: *const zext_owned_transport_t,
            by: By,
            locator: &CStr,
        ) -> Result<z_owned_session_t, ZResult> {
            joined_as(transport, by, locator, |_| {})
        }

        /// [`joined`], its config told more by `state`.
        fn joined_as(
            transport: *const zext_owned_transport_t,
            by: By,
            locator: &CStr,
            state: impl FnOnce(*mut z_loaned_config_t),
        ) -> Result<z_owned_session_t, ZResult> {
            // SAFETY: every pointer is to a live value of this frame or the test's transport, and
            // the open consumes the config.
            unsafe {
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                let stated = z_config_loan_mut(&mut config);
                let code = match by {
                    By::Listen => zp_config_insert(stated, Z_CONFIG_LISTEN_KEY, locator.as_ptr()),
                    #[cfg(feature = "session-groups")]
                    By::Row => {
                        let mode = crate::config::Z_CONFIG_MODE_KEY;
                        assert_eq!(zp_config_insert(stated, mode, c"peer".as_ptr()), Z_OK);
                        crate::session_groups::zext_config_group(
                            stated,
                            core::ptr::null(),
                            locator.as_ptr(),
                            core::ptr::null(),
                        )
                    }
                };
                assert_eq!(code, Z_OK, "the config takes the group");
                let loan = zext_transport_loan(transport);
                assert_eq!(zext_config_set_transport(stated, loan), Z_OK);
                state(stated);
                let mut options: z_open_options_t = core::mem::zeroed();
                z_open_options_default(&mut options);
                #[cfg(feature = "multi-thread")]
                {
                    options.auto_start_read_task = false;
                }
                let mut session: z_owned_session_t = core::mem::zeroed();
                match z_open(&mut session, z_config_move(&mut config), &options) {
                    Z_OK => Ok(session),
                    code => Err(code),
                }
            }
        }

        /// One step of `session`, waiting for nothing.
        fn step(session: &z_owned_session_t) {
            // SAFETY: the test's open session.
            let handle = unsafe { session_handle(z_session_loan(session)) };
            let handle = handle.expect("the session is open");
            assert_eq!(engine_held(handle).step_once(0), Ok(()));
        }

        /// What `session` answers a put on the key the tests speak on.
        fn put(session: &z_owned_session_t) -> ZResult {
            // SAFETY: every pointer is to a live value of this frame or the test's open session, and
            // the put consumes the payload.
            unsafe {
                let mut key: z_view_keyexpr_t = core::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
                let mut payload = z_moved_bytes_t {
                    _this: z_owned_bytes_t::null_value(),
                };
                let bytes = &mut payload._this;
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_buf(bytes, b"v".as_ptr(), 1),
                    Z_OK
                );
                z_put(
                    z_session_loan(session),
                    z_view_keyexpr_loan(&key),
                    &mut payload,
                    core::ptr::null(),
                )
            }
        }

        /// Whether two nodes that join the group `locator` names over transports stating `facts`
        /// open, and how many samples of one put on the second the first hears.
        fn spoken(facts: zext_datagram_facts_t, by: By, locator: &CStr) -> Result<usize, ZResult> {
            let wire = Arc::new(Wire {
                facts,
                ..Wire::default()
            });
            let transports = [0, 1].map(|node| transport_on(&wire, node));
            let first = joined(transports[0], by, locator)?;
            let second = joined(transports[1], by, locator)?;
            let mut nodes = [first, second];
            let count = AtomicUsize::new(0);
            // SAFETY: every pointer is to a live value of this frame; the subscriber goes before its
            // counter and the sessions, each dropped once.
            unsafe {
                let mut key: z_view_keyexpr_t = core::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                let context = core::ptr::from_ref(&count).cast_mut().cast();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(heard), None, context),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&nodes[0]),
                        &mut subscriber,
                        z_view_keyexpr_loan(&key),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                for _ in 0..4 {
                    nodes.iter().for_each(step);
                }
                assert_eq!(put(&nodes[1]), Z_OK);
                for _ in 0..4 {
                    nodes.iter().for_each(step);
                }
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                for node in &mut nodes {
                    z_session_drop(z_session_move(node));
                }
            }
            for transport in transports {
                // SAFETY: the program's own reference, dropped once.
                unsafe { zext_transport_drop(zext_transport_move(transport)) };
            }
            Ok(count.into_inner())
        }

        /// A group whose port a config leaves to the program's stack is joined over the program's
        /// transport and carries what its members say, whether the transport states the destination of
        /// each datagram or not, and whichever way the config names the group. CONTROL: the same on
        /// the port named.
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
        )]
        fn a_group_on_port_0_is_joined_and_carries_over_the_programs_transport() {
            let ways = [
                By::Listen,
                #[cfg(feature = "session-groups")]
                By::Row,
            ];
            let both = ZEXT_DATAGRAM_FACT_DESTINATION;
            for by in ways {
                for facts in [0, both] {
                    let case = format!("{by:?}, facts {facts}");
                    assert_eq!(spoken(facts, by, NAMED), Ok(1), "CONTROL: {case}");
                    assert_eq!(spoken(facts, by, UNNAMED), Ok(1), "{case}");
                }
            }
        }

        /// A put on a session whose one group's link its program told closed is answered as its
        /// `send-without-link` says: `Z_OK` under `accept`, and the failed send zenoh-pico's put
        /// answers (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`)
        /// under `refuse` and in a session that states none. CONTROL: the put before the loss is
        /// handed to the program's stack, and none after it is. Turned red by a lost group that tells
        /// its loss whatever the session states.
        #[cfg(feature = "config-policy")]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
        )]
        fn a_put_on_a_lost_group_is_answered_as_the_session_states() {
            use crate::result::Z_ERR_TRANSPORT_TX_FAILED;

            for (stated, told) in [
                (None, Z_ERR_TRANSPORT_TX_FAILED),
                (Some(c"refuse"), Z_ERR_TRANSPORT_TX_FAILED),
                (Some(c"accept"), Z_OK),
            ] {
                let wire = Arc::new(Wire::default());
                let transport = transport_on(&wire, 0);
                let mut member = joined_as(transport, By::Listen, NAMED, |config| {
                    let Some(value) = stated else {
                        return;
                    };
                    // SAFETY: the open's own config and two C strings.
                    let kept = unsafe {
                        crate::config_policy::zext_config_set_policy(
                            config,
                            c"send-without-link".as_ptr(),
                            value.as_ptr(),
                        )
                    };
                    assert_eq!(kept, Z_OK, "a test build's domain holds {value:?}");
                })
                .expect("the member joins");
                for _ in 0..4 {
                    step(&member);
                }
                let sent = || wire.sent.load(Ordering::SeqCst);
                let before = sent();
                assert_eq!(put(&member), Z_OK, "CONTROL: {stated:?}");
                assert_eq!(sent(), before + 1, "CONTROL: the group took the put");
                let (_, link) = wire.ends.lock().unwrap()[0].expect("the member joined");
                // SAFETY: the test's live transport.
                let lost = unsafe {
                    zext_transport_event(
                        zext_transport_loan(transport),
                        link,
                        ZEXT_LINK_EVENT_CLOSED,
                    )
                };
                assert_eq!(lost, Z_OK, "the transport takes the loss");
                for _ in 0..2 {
                    assert_eq!(put(&member), told, "{stated:?}");
                }
                assert_eq!(sent(), before + 1, "CONTROL: nothing left");
                // SAFETY: the session and the program's own reference, each dropped once.
                unsafe {
                    z_session_drop(z_session_move(&mut member));
                    zext_transport_drop(zext_transport_move(transport));
                }
            }
        }

        /// A session over a group is stepped by `zext_session_step` in either threading arm: no step
        /// answers that a read task runs, none having been started, a step of 0 waits for nothing, and
        /// one of a bound waits, until its bound or the program's word that its time moved on, which
        /// comes here at each read of the time. Where the library has it, zp_spin_once waits as well.
        /// How long each waits is the engine's
        /// (`world_group::told_step` of its tests). Turned red by a bound the door does not hand on.
        #[cfg(all(feature = "session-step", feature = "time-base"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the open reads the host's entropy, which the interpreter does not have"
        )]
        fn a_step_of_a_group_waits_only_where_it_is_told_a_time() {
            use crate::session_step::zext_session_step;
            use crate::world_time::WorldTime;
            use wz_host_test_support::still_clock::StillClock;

            let time = WorldTime::of(StillClock::of_this_thread(usize::MAX, 1));
            let wire = Arc::new(Wire::default());
            let transport = transport_on(&wire, 0);
            let mut member = joined_as(transport, By::Listen, NAMED, |config| {
                // SAFETY: the open's own config, and a time base that outlives the session.
                let kept =
                    unsafe { crate::time_base::zext_config_set_time_base(config, time.loan()) };
                assert_eq!(kept, Z_OK);
            })
            .expect("the member joins");
            // SAFETY: the test's open session, here and in each call below.
            let session = unsafe { z_session_loan(&member) };
            let took_ms = |call: &dyn Fn()| {
                let began_ms = time.now_ms();
                call();
                time.now_ms() - began_ms
            };
            let [none, some @ ..] = [0, 5, 60].map(|told_ms| {
                took_ms(&|| {
                    let stepped =
                        unsafe { zext_session_step(session, told_ms, core::ptr::null_mut()) };
                    assert_eq!(stepped, Z_OK, "told {told_ms} ms");
                })
            });
            for waited in some {
                assert!(waited > none, "a step waits: {waited} ms beside {none}");
            }
            #[cfg(not(feature = "multi-thread"))]
            {
                let spun = took_ms(&|| {
                    unsafe { crate::session::zp_spin_once(session) };
                });
                assert!(spun > none, "a spin waits: {spun} ms beside {none}");
            }
            // SAFETY: the session and the program's own reference, each dropped once.
            unsafe {
                z_session_drop(z_session_move(&mut member));
                zext_transport_drop(zext_transport_move(transport));
            }
            time.end();
        }
    }
}
