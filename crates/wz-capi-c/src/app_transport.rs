// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_transport_*` and `wz_capi_c_config_set_transport`: a transport the program supplies. A
//! program with a network stack of its own gives the session that stack in place of the system's
//! sockets: a `send` the session calls with bytes, and calls the program makes when bytes arrive
//! or a link changes state.
//!
//! A door wz has and zenoh-c has not, so each carries the `wz_capi_c_` prefix and is declared in
//! `wz_capi_c.h`, not in upstream's header. The pico ABI's `zext_transport_*` doors are the same
//! transport under that ABI's names, with the same numbers and the same table: the object is the
//! session core's (`wz_session_core::app_transport`), the port that turns the program's function
//! pointers into the calls the engine makes is the one both C ABIs share
//! (`wz_capi_coop::program_port`), and the links over it are the cooperative engine's
//! (`wz_capi_coop::app_link`). This file is this ABI's names, result codes and ownership around
//! them.
//!
//! # Who owns the transport
//!
//! The program makes the transport (`wz_capi_c_transport_new_in`) and holds it, and the calls it
//! makes name it. Not the config: a config that dials makes `z_open` wait for the handshake, whose
//! bytes the program hands in through `wz_capi_c_transport_received` from its own thread WHILE
//! `z_open` runs, so the program needs the object before the session exists and apart from the
//! config, which `z_open` consumes. `wz_capi_c_config_set_transport` gives a config a reference to
//! it; the session opened from that config holds one for as long as it has a link; the program's
//! own goes when it drops it. The program's `drop(context)` runs once, when the last of them goes.
//! The transport lies in storage the program gives, which is the program's again once the last of
//! them went.
//!
//! # Handles
//!
//! The session names every link: `open` is handed the handle of the link it opens, which is in
//! the transport's table before `open` is called, so a program that reports the link up from its
//! own thread before `open` returns finds it. A stream the program accepts on a listener is named
//! by `wz_capi_c_transport_accepted`, which returns its handle. A handle is never reused.

use std::ffi::{c_char, c_void, CStr};

use wz_capi_coop::program_port::{self, PortCalls};
use wz_capi_port::lent::Lent;
use wz_session_core::app_link_table::{AppLinkKind, DatagramFacts, DatagramMeta, InboundRefusal};
use wz_session_core::app_transport::{AppTransport, TransportHold};
use wz_session_core::link::{LinkCause, LinkCauseKind};

use crate::abi::z_loaned_config_t;
use crate::config::config_state;
use crate::ffi::{guard_val, guarded, told_into};
use crate::result::{
    ZResult, WZ_CAPI_C_E_FULL, WZ_CAPI_C_E_LINK_CLOSED, WZ_CAPI_C_E_LINK_FULL,
    WZ_CAPI_C_E_LINK_KIND, WZ_CAPI_C_E_LINK_NOT_OPEN, WZ_CAPI_C_E_LINK_UNKNOWN,
    WZ_CAPI_C_E_UNSUPPORTED, Z_EINVAL, Z_ENULL, Z_OK,
};
use crate::sized_in::{none_set, read_in};

/// A link of a transport the program supplies. 0 never names one.
pub type wz_capi_c_link_t = u64;

/// What kind of link `open` is asked for.
pub type wz_capi_c_link_kind_t = u8;
/// A byte stream the session dials (a `tcp/` connect locator).
pub const WZ_CAPI_C_LINK_STREAM_DIAL: wz_capi_c_link_kind_t = AppLinkKind::StreamDial as u8;
/// A stream listener (a `tcp/` listen locator).
pub const WZ_CAPI_C_LINK_STREAM_LISTEN: wz_capi_c_link_kind_t = AppLinkKind::StreamListen as u8;
/// A unicast datagram link (a `udp/` connect locator).
pub const WZ_CAPI_C_LINK_DATAGRAM: wz_capi_c_link_kind_t = AppLinkKind::Datagram as u8;
/// A multicast group (a `udp/` listen locator with `#iface=`).
pub const WZ_CAPI_C_LINK_GROUP: wz_capi_c_link_kind_t = AppLinkKind::Group as u8;
/// A datagram listener (a `udp/` listen locator naming no interface): the program accepts each
/// source that sends to it with `wz_capi_c_transport_accepted`.
pub const WZ_CAPI_C_LINK_DATAGRAM_LISTEN: wz_capi_c_link_kind_t = AppLinkKind::DatagramListen as u8;

/// What the program's `open` and `send` answer.
pub type wz_capi_c_link_result_t = i8;
/// Done: the link is up, or the send took `*written` bytes.
pub const WZ_CAPI_C_LINK_OK: wz_capi_c_link_result_t = program_port::LINK_OK;
/// Not now: the open is under way, or the send took nothing and `writable` follows.
pub const WZ_CAPI_C_LINK_WOULD_BLOCK: wz_capi_c_link_result_t = program_port::LINK_WOULD_BLOCK;
/// The link is closed.
pub const WZ_CAPI_C_LINK_CLOSED: wz_capi_c_link_result_t = program_port::LINK_CLOSED;
/// The open or the send failed.
pub const WZ_CAPI_C_LINK_FAILED: wz_capi_c_link_result_t = program_port::LINK_FAILED;

/// What the program tells the session of a link that stands; its end is
/// `wz_capi_c_transport_closed`'s.
pub type wz_capi_c_link_event_t = u8;
/// The link the session asked to open is up.
pub const WZ_CAPI_C_LINK_EVENT_CONNECTED: wz_capi_c_link_event_t = program_port::EVENT_CONNECTED;
/// A link whose send would block takes bytes again.
pub const WZ_CAPI_C_LINK_EVENT_WRITABLE: wz_capi_c_link_event_t = program_port::EVENT_WRITABLE;

/// The program's `open(context, link, kind, locator)`; `locator` is NUL-terminated and valid for
/// the call.
pub type wz_capi_c_transport_open_fn = program_port::OpenFn;
/// The program's `send(context, link, data, len, written)`; `data` is valid for the call only.
pub type wz_capi_c_transport_send_fn = program_port::SendFn;
/// The program's `close(context, link)`.
pub type wz_capi_c_transport_close_fn = program_port::LinkFn;
/// The program's `drained(context, link)`: `link`, which refused bytes with
/// `WZ_CAPI_C_E_LINK_FULL`, has been read down and takes bytes again.
pub type wz_capi_c_transport_drained_fn = program_port::LinkFn;
/// The program's `drop(context)`, run once when the transport is gone.
pub type wz_capi_c_transport_drop_fn = program_port::DropFn;

/// The facts the program hands with every group datagram (`wz_capi_c_transport_t::datagram_facts`).
pub type wz_capi_c_datagram_facts_t = u32;
/// Each group datagram is handed with the address it was sent to
/// (`wz_capi_c_datagram_meta_t::destination`).
pub const WZ_CAPI_C_DATAGRAM_FACT_DESTINATION: wz_capi_c_datagram_facts_t =
    DatagramFacts::DESTINATION.bits();
/// Each group datagram is handed with the interface it arrived on
/// (`wz_capi_c_datagram_meta_t::iface`).
pub const WZ_CAPI_C_DATAGRAM_FACT_INTERFACE: wz_capi_c_datagram_facts_t =
    DatagramFacts::INTERFACE.bits();

/// The calls the program supplies. `open`, `send` and `close` are required; `drained` and `drop`
/// may be NULL. `struct_size` is the program's `sizeof` of the struct (`crate::sized_in`).
/// `datagram_facts` is what the program hands with every group datagram
/// (`WZ_CAPI_C_DATAGRAM_FACT_*`), 0 for nothing beside its source. `reserved` holds the bytes a
/// 64-bit target would leave as padding after it, none on a 32-bit one, so every byte of the table is
/// a member: zero, and a table that sets it is refused.
#[repr(C)]
pub struct wz_capi_c_transport_t {
    pub struct_size: usize,
    pub context: *mut c_void,
    pub open: Option<wz_capi_c_transport_open_fn>,
    pub send: Option<wz_capi_c_transport_send_fn>,
    pub close: Option<wz_capi_c_transport_close_fn>,
    pub drained: Option<wz_capi_c_transport_drained_fn>,
    pub drop: Option<wz_capi_c_transport_drop_fn>,
    pub datagram_facts: wz_capi_c_datagram_facts_t,
    pub reserved: [u8; core::mem::size_of::<usize>() - 4],
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a null
// context, a NULL call, no fact).
crate::sized_in::sized_in!(unsafe wz_capi_c_transport_t, reserved: [reserved]);

/// What the program hands with one datagram (`wz_capi_c_transport_received_meta`): the locator it
/// came from, the address it was sent to and the interface it arrived on, each NUL-terminated or
/// NULL. `struct_size` is the program's `sizeof` of the struct (`crate::sized_in`).
#[repr(C)]
pub struct wz_capi_c_datagram_meta_t {
    pub struct_size: usize,
    pub source: *const c_char,
    pub destination: *const c_char,
    pub iface: *const c_char,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a NULL
// string).
crate::sized_in::sized_in!(unsafe wz_capi_c_datagram_meta_t);

/// The kind of a link's cause (`WZ_CAPI_C_LINK_CAUSE_*`), the numbers of the one table every engine
/// reads a socket's failure through (`wz_session_core::link::LinkCauseKind`).
pub type wz_capi_c_link_cause_kind_t = u8;
/// No cause told.
pub const WZ_CAPI_C_LINK_CAUSE_UNSTATED: wz_capi_c_link_cause_kind_t = 0;
/// The far end refused the connection.
pub const WZ_CAPI_C_LINK_CAUSE_REFUSED: wz_capi_c_link_cause_kind_t = 1;
/// The connection was reset or aborted.
pub const WZ_CAPI_C_LINK_CAUSE_RESET: wz_capi_c_link_cause_kind_t = 2;
/// The link timed out.
pub const WZ_CAPI_C_LINK_CAUSE_TIMEOUT: wz_capi_c_link_cause_kind_t = 3;
/// The network or the host was not reachable.
pub const WZ_CAPI_C_LINK_CAUSE_UNREACHABLE: wz_capi_c_link_cause_kind_t = 4;
/// The peer ended the link in order.
pub const WZ_CAPI_C_LINK_CAUSE_CLOSED_BY_PEER: wz_capi_c_link_cause_kind_t = 5;
/// The host name stands for no address, or the build has no resolver.
pub const WZ_CAPI_C_LINK_CAUSE_NAME_NOT_FOUND: wz_capi_c_link_cause_kind_t = 11;
/// The secure channel was not agreed: a certificate, a name or a key one side did not take. Or it
/// failed on a link that stood, its peer's certificate running out among such ends.
pub const WZ_CAPI_C_LINK_CAUSE_SECURE: wz_capi_c_link_cause_kind_t = 12;
/// The host gave no socket, port or memory for the link, or another socket holds its port, or the
/// link of a group joined did not open.
pub const WZ_CAPI_C_LINK_CAUSE_NO_SOCKET: wz_capi_c_link_cause_kind_t = 17;
/// Another failure; its number says which.
pub const WZ_CAPI_C_LINK_CAUSE_OTHER: wz_capi_c_link_cause_kind_t = 255;

/// Why a link went, as the program states it of a link it ends (`wz_capi_c_transport_closed`),
/// sized by the program (`crate::sized_in`). 16 bytes on a 64-bit target, 12 on a 32-bit one.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct wz_capi_c_link_cause_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The stack's own number (`errno`, a Winsock code, the program's own); 0 for none.
    pub native: i32,
    /// A `WZ_CAPI_C_LINK_CAUSE_*` kind.
    pub kind: wz_capi_c_link_cause_kind_t,
    /// Zero.
    pub reserved: [u8; 3],
}

impl wz_capi_c_link_cause_t {
    /// The cause the struct states; `None` for a kind the program's stack states of no link
    /// (`LinkCauseKind::stated`).
    fn cause(&self) -> Option<LinkCause> {
        LinkCauseKind::stated(self.kind).map(|kind| LinkCause::new(kind, self.native))
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are an unstated cause.
crate::sized_in::sized_in!(unsafe wz_capi_c_link_cause_t, reserved: [reserved]);

/// An owned transport: the handle in its one word, null for the gravestone. wz-own, so there is
/// no upstream size to pad to.
#[repr(C)]
pub struct wz_capi_c_owned_transport_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned transport: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct wz_capi_c_loaned_transport_t {
    pub(crate) handle: *mut c_void,
}

/// A moved transport.
#[repr(C)]
pub struct wz_capi_c_moved_transport_t {
    pub(crate) _this: wz_capi_c_owned_transport_t,
}

crate::abi::owned_type!(handle wz_capi_c_owned_transport_t, wz_capi_c_moved_transport_t);

impl wz_capi_c_owned_transport_t {
    fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
        }
    }
}

/// The program's transport as a config holds it: by reference, and printed by name alone, as the
/// program's object it is.
#[derive(Clone)]
pub(crate) struct HeldTransport(pub(crate) TransportHold);

impl core::fmt::Debug for HeldTransport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("HeldTransport")
    }
}

/// What a refused call of the program's returns.
fn refusal_code(refusal: InboundRefusal) -> ZResult {
    match refusal {
        InboundRefusal::NoSuchLink => WZ_CAPI_C_E_LINK_UNKNOWN,
        InboundRefusal::NotOpen => WZ_CAPI_C_E_LINK_NOT_OPEN,
        InboundRefusal::Closed => WZ_CAPI_C_E_LINK_CLOSED,
        InboundRefusal::WrongKind => WZ_CAPI_C_E_LINK_KIND,
        InboundRefusal::Full => WZ_CAPI_C_E_LINK_FULL,
        // A group's datagram must name the member it came from.
        InboundRefusal::NoSource => Z_ENULL,
        // A group's datagram came without a fact the program's table says each one carries.
        InboundRefusal::FactMissing => Z_EINVAL,
        // No storage of the link could hold it: handed in again it is refused again.
        InboundRefusal::TooLarge => Z_EINVAL,
        // The call does not fit the loan of the link's place.
        InboundRefusal::Lent => Z_EINVAL,
        // Every row the session took for its links holds one: room again once one closes.
        InboundRefusal::NoRoom => WZ_CAPI_C_E_FULL,
    }
}

/// The transport behind a loan, or `None` for a null loan or a gravestone.
///
/// # Safety
/// `this_` is null or a loan of a live owned transport.
pub(crate) unsafe fn transport_of<'a>(
    this_: *const wz_capi_c_loaned_transport_t,
) -> Option<&'a AppTransport> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live hold this crate made in `wz_capi_c_transport_new_in`, which stands while the
    // loan is used.
    Some(unsafe { TransportHold::value_of(handle) })
}

/// The bytes of storage a transport takes, written to `out`: as many wherever the storage starts.
///
/// `Z_OK`; `Z_ENULL` for a NULL `out`.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_storage_size(out: *mut usize) -> ZResult {
    // SAFETY: the caller's.
    guarded(|| unsafe { told_into(out, TransportHold::LAYOUT) })
}

/// A transport over the program's calls in `transport`, which is copied no further than its
/// `struct_size` (`crate::sized_in`), lying in the `len` bytes at `storage`. `this_` holds the
/// gravestone on every error, and the storage is then untouched.
///
/// `Z_OK`; `Z_ENULL` for a NULL `this_`, `storage` or `transport`, or a NULL `open`, `send` or
/// `close`;
/// `Z_EINVAL` for a `struct_size` short of the base, a `datagram_facts` bit no
/// `WZ_CAPI_C_DATAGRAM_FACT_*` names, or a `len` short of what `wz_capi_c_transport_storage_size`
/// says; `WZ_CAPI_C_E_UNSUPPORTED` for a `reserved` that is not 0, or
/// for a table past this build's with a call set this build does not have.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes, and stays where it is and is
/// used for nothing else until the last hold of the transport went; `transport` is null or holds
/// `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_new_in(
    this_: *mut wz_capi_c_owned_transport_t,
    storage: *mut c_void,
    len: usize,
    transport: *const wz_capi_c_transport_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_transport_t::null_value() };
        if storage.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above.
        let calls = match unsafe { read_in(transport) } {
            Ok(calls) => calls,
            Err(code) => return code,
        };
        let (Some(open), Some(send), Some(close)) = (calls.open, calls.send, calls.close) else {
            return Z_ENULL;
        };
        // A later library may give the bytes a meaning; this one has none to give them.
        if let Err(code) = none_set(&calls.reserved) {
            return code;
        }
        let Some(facts) = DatagramFacts::from_bits(calls.datagram_facts) else {
            return Z_EINVAL;
        };
        // Judged before the calls are taken, whose drop is the program's.
        // SAFETY: the caller's contract on `storage` and `len`.
        let Some(at) = (unsafe { Lent::lay_in(storage, len, TransportHold::LAYOUT) }) else {
            return Z_EINVAL;
        };
        let calls =
            PortCalls::of_program(calls.context, open, send, close, calls.drained, calls.drop);
        // The links of a session the application drives are called for on its drive thread, which
        // the transport names by the calling thread's word.
        let made = program_port::transport(calls, facts, Some(wz_capi_coop::calling_thread));
        // SAFETY: the caller's contract: the place lies in the storage, the program's to give.
        unsafe {
            *this_ = wz_capi_c_owned_transport_t {
                handle: TransportHold::place_at(at, made).into_raw(),
            }
        };
        Z_OK
    })
}

/// The session opened from `config` uses `transport` for every link its `connect` and `listen`
/// locators name. A second call replaces the first. The config holds a reference: the program may
/// drop its own transport after this.
///
/// `Z_OK`; `Z_ENULL` for a NULL config, a NULL transport or a gravestone.
///
/// # Safety
/// `config` is null or a loaned config; `transport` is null or a loan of a live transport.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_set_transport(
    config: *mut z_loaned_config_t,
    transport: *const wz_capi_c_loaned_transport_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { config_state(config) }) else {
            return Z_ENULL;
        };
        // SAFETY: as above.
        if unsafe { transport_of(transport) }.is_none() {
            return Z_ENULL;
        }
        // One more reference, for the config: the program's own stays its own.
        // SAFETY: `transport_of` found a live handle, a hold of this crate's.
        let lent = unsafe { TransportHold::lent((*transport).handle) };
        let shared = TransportHold::clone(&lent);
        state.transport = Some(HeldTransport(shared));
        Z_OK
    })
}

/// The bytes `data` and `len` name, the empty slice for no length.
///
/// # Safety
/// `data` is null or `len` readable bytes, alive for `'a`.
unsafe fn bytes_of<'a>(data: *const u8, len: usize) -> Result<&'a [u8], ZResult> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(Z_ENULL);
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { core::slice::from_raw_parts(data, len) })
}

/// The text of a C string the program hands, `None` for NULL; refused when it is not UTF-8.
///
/// # Safety
/// `text` is null or a C string, alive for `'a`.
unsafe fn text_of<'a>(text: *const c_char) -> Result<Option<&'a str>, core::str::Utf8Error> {
    if text.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's contract.
    unsafe { CStr::from_ptr(text) }.to_str().map(Some)
}

/// The program hands in `len` bytes that arrived on `link`, and in `meta` (read no further than its
/// `struct_size`) what it knows of the datagram they are: the locator it came from, the address it
/// was sent to and the interface it arrived on. NULL states none of them, as a stream has none. The
/// bytes are copied before this returns. On a group link a datagram with a destination goes to every
/// open group link of the transport that keeps it, on the interface it arrived on where both name
/// one, whichever group link it is handed on; one that no open group link keeps is dropped and the
/// call answers `Z_OK`. On any other link the destination and interface are not read.
///
/// `Z_OK`; `Z_ENULL` for a NULL transport, NULL data with a length, or a group datagram with no
/// source; `Z_EINVAL` for a `struct_size` short of `source`, a string that is not UTF-8, a group
/// datagram without a fact the transport's `datagram_facts` states, or more than a link could ever
/// hold at once (more bytes than its bound, a datagram past 65,535 bytes, a locator past 254);
/// `WZ_CAPI_C_E_UNSUPPORTED` for a longer struct with a byte set past this build's;
/// `WZ_CAPI_C_E_LINK_UNKNOWN` for a link the transport does not hold; `WZ_CAPI_C_E_LINK_NOT_OPEN`
/// before the link is up; `WZ_CAPI_C_E_LINK_CLOSED` once it is closing or closed and still held;
/// `WZ_CAPI_C_E_LINK_KIND` for a listener; `WZ_CAPI_C_E_LINK_FULL` when a link that keeps the bytes
/// cannot take them now, nothing taken by any.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `data` is null or `len` readable bytes;
/// `meta` is null or holds `struct_size` readable bytes, each string of it null or a C string.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_received(
    transport: *const wz_capi_c_loaned_transport_t,
    link: wz_capi_c_link_t,
    data: *const u8,
    len: usize,
    meta: *const wz_capi_c_datagram_meta_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(transport) = (unsafe { transport_of(transport) }) else {
            return Z_ENULL;
        };
        // SAFETY: as above.
        let bytes = match unsafe { bytes_of(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        let meta = if meta.is_null() {
            DatagramMeta::default()
        } else {
            // SAFETY: as above.
            match unsafe { meta_of(meta) } {
                Ok(meta) => meta,
                Err(code) => return code,
            }
        };
        match transport.received_meta(link, bytes, meta) {
            Ok(()) => Z_OK,
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// What the struct at `meta` states of a datagram; else the code of what it cannot be read for.
///
/// # Safety
/// `meta` holds `struct_size` readable bytes, each string of it null or a C string, alive for `'a`.
unsafe fn meta_of<'a>(meta: *const wz_capi_c_datagram_meta_t) -> Result<DatagramMeta<'a>, ZResult> {
    // SAFETY: the caller's contract.
    let meta = unsafe { read_in(meta) }?;
    // SAFETY: as above.
    let texts = unsafe {
        (
            text_of(meta.source),
            text_of(meta.destination),
            text_of(meta.iface),
        )
    };
    let (Ok(source), Ok(destination), Ok(interface)) = texts else {
        return Err(Z_EINVAL);
    };
    Ok(DatagramMeta {
        source,
        destination,
        interface,
    })
}

/// The program says `event` happened to `link`.
///
/// `Z_OK`; `Z_ENULL` for a NULL transport; `Z_EINVAL` for another event;
/// `WZ_CAPI_C_E_LINK_UNKNOWN` for a link the transport does not hold; `WZ_CAPI_C_E_LINK_CLOSED`
/// for a link already closed and still held.
///
/// # Safety
/// `transport` is null or a loan of a live transport.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_event(
    transport: *const wz_capi_c_loaned_transport_t,
    link: wz_capi_c_link_t,
    event: wz_capi_c_link_event_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(transport) = (unsafe { transport_of(transport) }) else {
            return Z_ENULL;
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

/// The program says `link` is gone, or its open failed, and why: `cause` (read no further than its
/// `struct_size`), which the session tells of the link's end; NULL for a link its peer closed. The
/// bytes the session has not read are still read first.
///
/// `Z_OK`; `Z_ENULL` for a NULL transport; `Z_EINVAL` for a `struct_size` short of the
/// base or a kind no `WZ_CAPI_C_LINK_CAUSE_*` names; `WZ_CAPI_C_E_UNSUPPORTED` for a
/// reserved byte set, and for a longer struct with a byte set past this build's;
/// `WZ_CAPI_C_E_LINK_UNKNOWN` for a link the transport does not hold; `WZ_CAPI_C_E_LINK_CLOSED` for a link already closed and still held, whose cause
/// is not taken.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `cause` is null or holds `struct_size`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_closed(
    transport: *const wz_capi_c_loaned_transport_t,
    link: wz_capi_c_link_t,
    cause: *const wz_capi_c_link_cause_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(transport) = (unsafe { transport_of(transport) }) else {
            return Z_ENULL;
        };
        let cause = if cause.is_null() {
            None
        } else {
            // SAFETY: as above.
            let cause = match unsafe { read_in(cause) } {
                Ok(cause) => cause,
                Err(code) => return code,
            };
            if cause.reserved != [0; 3] {
                return WZ_CAPI_C_E_UNSUPPORTED;
            }
            let Some(cause) = cause.cause() else {
                return Z_EINVAL;
            };
            Some(cause)
        };
        match transport.closed(link, cause) {
            Ok(()) => Z_OK,
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The program accepted a stream on `listener`, whose remote end it names `remote` (a locator,
/// NUL-terminated); `out_link` receives the handle of the new link, which the program uses for the
/// stream from here on.
///
/// `Z_OK`; `Z_ENULL` for a NULL transport, remote or out_link; `Z_EINVAL` for a remote that is
/// not UTF-8; `WZ_CAPI_C_E_LINK_UNKNOWN` for a listener the transport does not hold;
/// `WZ_CAPI_C_E_LINK_NOT_OPEN` before it is listening; `WZ_CAPI_C_E_LINK_CLOSED` once it is
/// closing or closed; `WZ_CAPI_C_E_LINK_KIND` for a link that is not a listener. `*out_link` is 0
/// on every error.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `remote` is null or a C string; `out_link`
/// is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_accepted(
    transport: *const wz_capi_c_loaned_transport_t,
    listener: wz_capi_c_link_t,
    remote: *const c_char,
    out_link: *mut wz_capi_c_link_t,
) -> ZResult {
    guarded(|| {
        if out_link.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *out_link = 0 };
        // SAFETY: as above.
        let Some(transport) = (unsafe { transport_of(transport) }) else {
            return Z_ENULL;
        };
        // SAFETY: as above.
        let remote = match unsafe { text_of(remote) } {
            Ok(Some(remote)) => remote,
            Ok(None) => return Z_ENULL,
            Err(_) => return Z_EINVAL,
        };
        match transport.accepted(listener, remote) {
            Ok(link) => {
                // SAFETY: as above.
                unsafe { *out_link = link };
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
pub unsafe extern "C" fn wz_capi_c_transport_loan(
    this_: *const wz_capi_c_owned_transport_t,
) -> *const wz_capi_c_loaned_transport_t {
    this_.cast::<wz_capi_c_loaned_transport_t>()
}

/// The moved form of a transport, for `wz_capi_c_transport_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned transport.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_move(
    this_: *mut wz_capi_c_owned_transport_t,
) -> *mut wz_capi_c_moved_transport_t {
    this_.cast::<wz_capi_c_moved_transport_t>()
}

/// Release the program's reference and leave the gravestone. The configs and sessions that hold
/// the transport keep it; the program's `drop(context)` runs when the last of them goes. A second
/// drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved transport.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transport_drop(this_: *mut wz_capi_c_moved_transport_t) {
    crate::abi::owned_row!(
        drop wz_capi_c_owned_transport_t,
        wz_capi_c_moved_transport_t,
        wz_capi_c_internal_transport_null,
        wz_capi_c_internal_transport_check,
        wz_capi_c_transport_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle keeps a hold in its word.
        unsafe { crate::abi::retire(this_, |v| drop(TransportHold::from_raw(v.handle))) };
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_transport_null(
    this_: *mut wz_capi_c_owned_transport_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_transport_t::null_value() };
    }
}

/// Whether the slot holds a transport.
///
/// # Safety
/// `this_` is null or an owned transport.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_transport_check(
    this_: *const wz_capi_c_owned_transport_t,
) -> bool {
    // SAFETY: the caller's contract.
    guard_val(false, || {
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Why an open over the program's transport would be refused before any link is opened, or
/// `None` when every locator it names is one the transport carries on this engine.
///
/// An open that scouts (`scouts`) would ask on the system's sockets, which the transport replaces,
/// and so would one with neither a connect nor a listen locator: each is refused as a capability
/// the transport lacks (`WZ_CAPI_C_E_UNSUPPORTED`). A locator no kind carries (`tls/`,
/// `serial/`, ...) is refused as a setting the open cannot honour (`Z_EINVAL`), and so is one of a
/// kind this build carries no link of, as the same locator over the system's sockets is: a `udp/`
/// dial or listen without the udp link (`link-udp`), a group without the multicast transport.
pub(crate) fn refused_open<'a>(
    connect: impl IntoIterator<Item = &'a str>,
    listen: impl IntoIterator<Item = &'a str>,
    scouts: bool,
) -> Option<ZResult> {
    use wz_session_core::app_link_table::kind_for_locator;
    let dialled = connect.into_iter().map(|locator| (locator, false));
    let listened = listen.into_iter().map(|locator| (locator, true));
    let mut named = dialled.chain(listened).peekable();
    if scouts || named.peek().is_none() {
        return Some(WZ_CAPI_C_E_UNSUPPORTED);
    }
    for (locator, is_listen) in named {
        let carried = match kind_for_locator(locator, is_listen) {
            None => false,
            Some(
                AppLinkKind::StreamDial | AppLinkKind::StreamListen | AppLinkKind::StreamAccepted,
            ) => true,
            Some(
                AppLinkKind::Datagram | AppLinkKind::DatagramListen | AppLinkKind::DatagramAccepted,
            ) => cfg!(feature = "link-udp"),
            Some(AppLinkKind::Group) => cfg!(feature = "multicast-transport"),
        };
        if !carried {
            return Some(Z_EINVAL);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wz_host_test_support::program_storage::{lies_in_what_it_was_told_or, ProgramStorage};

    /// A link refused for a session whose every row holds one answers the code of a table that
    /// is full, apart from a link's queue that is. Turned red by a map that reads the two alike.
    #[test]
    fn a_link_refused_for_no_row_answers_full() {
        assert_eq!(refusal_code(InboundRefusal::NoRoom), WZ_CAPI_C_E_FULL);
        assert_ne!(
            refusal_code(InboundRefusal::NoRoom),
            refusal_code(InboundRefusal::Full)
        );
    }

    unsafe extern "C" fn refuse_open(
        _context: *mut c_void,
        _link: wz_capi_c_link_t,
        _kind: wz_capi_c_link_kind_t,
        _locator: *const c_char,
    ) -> wz_capi_c_link_result_t {
        WZ_CAPI_C_LINK_FAILED
    }

    unsafe extern "C" fn refuse_send(
        _context: *mut c_void,
        _link: wz_capi_c_link_t,
        _data: *const u8,
        _len: usize,
        _written: *mut usize,
    ) -> wz_capi_c_link_result_t {
        WZ_CAPI_C_LINK_FAILED
    }

    unsafe extern "C" fn ignore_close(_context: *mut c_void, _link: wz_capi_c_link_t) {}

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the test's counter, alive for the test.
        unsafe { &*(context as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
    }

    fn table(drops: &AtomicUsize) -> wz_capi_c_transport_t {
        wz_capi_c_transport_t {
            struct_size: core::mem::size_of::<wz_capi_c_transport_t>(),
            context: core::ptr::from_ref(drops).cast_mut().cast(),
            open: Some(refuse_open),
            send: Some(refuse_send),
            close: Some(ignore_close),
            drained: None,
            drop: Some(count_drop),
            datagram_facts: 0,
            reserved: Default::default(),
        }
    }

    /// Storage of the test's own, which nothing else is given.
    fn storage() -> &'static ProgramStorage {
        ProgramStorage::leaked(wz_capi_c_transport_storage_size)
    }

    /// `wz_capi_c_transport_new_in` in all of `storage`.
    ///
    /// # Safety
    /// As the door's.
    unsafe fn laid(
        this_: *mut wz_capi_c_owned_transport_t,
        storage: &ProgramStorage,
        calls: *const wz_capi_c_transport_t,
    ) -> ZResult {
        // SAFETY: the caller's.
        unsafe { wz_capi_c_transport_new_in(this_, storage.at(), storage.bytes(), calls) }
    }

    /// A transport is laid in as many bytes as the size call answers wherever they start, whatever
    /// they hold, and a byte fewer is refused with the slot left the gravestone and nothing of the
    /// program's called. Turned red by a size that forgets the alignment, by a door that takes the
    /// storage for aligned, or by one that writes before it judges.
    #[test]
    fn a_transport_lies_in_the_storage_it_was_told_wherever_it_starts() {
        let drops = AtomicUsize::new(0);
        let (mut made, mut refused) = (0, 0);
        let lay = |storage: *mut c_void, len: usize| {
            // SAFETY: `len` bytes at `storage`, the table of this frame, and a live transport
            // dropped once.
            unsafe {
                let mut slot: wz_capi_c_owned_transport_t = core::mem::zeroed();
                slot.handle = std::ptr::dangling_mut::<c_void>();
                let code = wz_capi_c_transport_new_in(&mut slot, storage, len, &table(&drops));
                if code != Z_OK {
                    assert!(!wz_capi_c_internal_transport_check(&slot));
                    refused += 1;
                    return code;
                }
                let start = storage as usize;
                assert!((start..start + len).contains(&(slot.handle as usize)));
                wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut slot));
                made += 1;
                code
            }
        };
        // SAFETY: every transport made is dropped before the call returns.
        unsafe { lies_in_what_it_was_told_or(wz_capi_c_transport_storage_size, Z_EINVAL, lay) };
        assert_eq!((made, refused), (16, 16));
        assert_eq!(drops.load(Ordering::SeqCst), made);
        // SAFETY: a null count is the case under test.
        assert_eq!(
            unsafe { wz_capi_c_transport_storage_size(core::ptr::null_mut()) },
            Z_ENULL
        );
    }

    /// A transport made, handed to a config and dropped by the program: the program's drop runs
    /// once, when the config's reference goes too, and a second drop of the gravestone does
    /// nothing. Turned red by a drop run per reference, or a config that takes no reference.
    #[test]
    fn the_programs_drop_runs_once_when_the_last_reference_goes() {
        use crate::abi::z_owned_config_t;
        use crate::config::{z_config_default, z_config_drop, z_config_loan_mut};
        let drops = AtomicUsize::new(0);
        let calls = table(&drops);
        // SAFETY: a transport and a config of this frame, each dropped once.
        unsafe {
            let mut made: wz_capi_c_owned_transport_t = core::mem::zeroed();
            assert_eq!(laid(&mut made, storage(), &calls), Z_OK);
            assert!(wz_capi_c_internal_transport_check(&made));
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                wz_capi_c_config_set_transport(
                    z_config_loan_mut(&mut config),
                    wz_capi_c_transport_loan(&made)
                ),
                Z_OK
            );
            wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut made));
            assert!(!wz_capi_c_internal_transport_check(&made), "the gravestone");
            assert_eq!(drops.load(Ordering::SeqCst), 0, "the config holds it");
            wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut made));
            z_config_drop((&mut config as *mut z_owned_config_t).cast());
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    /// What the door refuses: a NULL slot or table, a required call absent, a set `reserved`, a
    /// fact no constant names, a table short of `close`, a longer one with a call this build lacks;
    /// each leaves the gravestone. Turned red by a check left out.
    #[test]
    fn the_transport_door_refuses_what_it_cannot_make() {
        let drops = AtomicUsize::new(0);
        let made = |calls: *const wz_capi_c_transport_t| {
            // SAFETY: a slot of this frame; `calls` is a table of its `struct_size` bytes.
            unsafe {
                let mut made: wz_capi_c_owned_transport_t = core::mem::zeroed();
                made.handle = std::ptr::dangling_mut::<c_void>();
                let code = laid(&mut made, storage(), calls);
                let gravestone = made.handle.is_null();
                wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut made));
                (code, gravestone)
            }
        };
        assert_eq!(
            made(&table(&drops)),
            (Z_OK, false),
            "CONTROL: a whole table is made"
        );
        // SAFETY: null slots and tables are the cases under test.
        unsafe {
            assert_eq!(
                laid(core::ptr::null_mut(), storage(), &table(&drops)),
                Z_ENULL
            );
            let mut slot: wz_capi_c_owned_transport_t = core::mem::zeroed();
            assert_eq!(laid(&mut slot, storage(), core::ptr::null()), Z_ENULL);
            slot.handle = std::ptr::dangling_mut::<c_void>();
            assert_eq!(
                wz_capi_c_transport_new_in(
                    &mut slot,
                    core::ptr::null_mut(),
                    storage().bytes(),
                    &table(&drops)
                ),
                Z_ENULL
            );
            assert!(
                slot.handle.is_null(),
                "a NULL storage leaves the gravestone"
            );
        }
        assert_eq!(
            made(&wz_capi_c_transport_t {
                open: None,
                ..table(&drops)
            }),
            (Z_ENULL, true)
        );
        assert_eq!(
            made(&wz_capi_c_transport_t {
                close: None,
                ..table(&drops)
            }),
            (Z_ENULL, true)
        );
        assert_eq!(
            made(&wz_capi_c_transport_t {
                datagram_facts: 4,
                ..table(&drops)
            }),
            (Z_EINVAL, true)
        );
        crate::sized_in::the_size_rule_holds::<wz_capi_c_transport_t>(&table(&drops), Z_OK, |at| {
            let (code, gravestone) = made(at);
            assert_eq!(gravestone, code != Z_OK);
            code
        });
    }

    /// The calls into a transport refuse a NULL transport, a link it does not hold, an event no
    /// number names, a cause no kind names, and a NULL out-link, each with its code. Turned red by
    /// a refusal mapped to another code.
    #[test]
    fn the_calls_of_the_program_answer_their_codes() {
        let drops = AtomicUsize::new(0);
        let calls = table(&drops);
        // SAFETY: a transport of this frame, dropped once; null is a case each door handles.
        unsafe {
            let mut made: wz_capi_c_owned_transport_t = core::mem::zeroed();
            assert_eq!(laid(&mut made, storage(), &calls), Z_OK);
            let loan = wz_capi_c_transport_loan(&made);
            let byte = [7u8];
            assert_eq!(
                wz_capi_c_transport_received(
                    core::ptr::null(),
                    1,
                    byte.as_ptr(),
                    1,
                    core::ptr::null()
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_transport_received(loan, 99, byte.as_ptr(), 1, core::ptr::null()),
                WZ_CAPI_C_E_LINK_UNKNOWN
            );
            assert_eq!(
                wz_capi_c_transport_received(loan, 99, core::ptr::null(), 1, core::ptr::null()),
                Z_ENULL
            );
            let meta = wz_capi_c_datagram_meta_t {
                struct_size: core::mem::size_of::<wz_capi_c_datagram_meta_t>(),
                source: c"udp/192.0.2.9:7000".as_ptr(),
                destination: core::ptr::null(),
                iface: core::ptr::null(),
            };
            crate::sized_in::the_size_rule_holds::<wz_capi_c_datagram_meta_t>(
                &meta,
                WZ_CAPI_C_E_LINK_UNKNOWN,
                |meta| wz_capi_c_transport_received(loan, 99, byte.as_ptr(), 1, meta),
            );
            let not_text = [0xFFu8, 0];
            let unread = wz_capi_c_datagram_meta_t {
                source: not_text.as_ptr().cast(),
                ..meta
            };
            assert_eq!(
                wz_capi_c_transport_received(loan, 99, byte.as_ptr(), 1, &unread),
                Z_EINVAL
            );
            // 1 named a link's end, which is `wz_capi_c_transport_closed`'s to tell.
            for unnamed in [1, 9] {
                assert_eq!(wz_capi_c_transport_event(loan, 99, unnamed), Z_EINVAL);
            }
            assert_eq!(
                wz_capi_c_transport_event(loan, 99, WZ_CAPI_C_LINK_EVENT_CONNECTED),
                WZ_CAPI_C_E_LINK_UNKNOWN
            );
            let cause = |kind| wz_capi_c_link_cause_t {
                struct_size: core::mem::size_of::<wz_capi_c_link_cause_t>(),
                native: 0,
                kind,
                reserved: [0; 3],
            };
            assert_eq!(wz_capi_c_transport_closed(loan, 99, &cause(77)), Z_EINVAL);
            crate::sized_in::the_size_rule_holds::<wz_capi_c_link_cause_t>(
                &cause(WZ_CAPI_C_LINK_CAUSE_RESET),
                WZ_CAPI_C_E_LINK_UNKNOWN,
                |cause| wz_capi_c_transport_closed(loan, 99, cause),
            );
            assert_eq!(
                wz_capi_c_transport_closed(loan, 99, &cause(WZ_CAPI_C_LINK_CAUSE_RESET)),
                WZ_CAPI_C_E_LINK_UNKNOWN
            );
            // No cause is a link its peer closed, not a refusal of its own.
            assert_eq!(
                wz_capi_c_transport_closed(loan, 99, core::ptr::null()),
                WZ_CAPI_C_E_LINK_UNKNOWN
            );
            assert_eq!(
                wz_capi_c_transport_closed(core::ptr::null(), 99, core::ptr::null()),
                Z_ENULL
            );
            let mut link = 5;
            assert_eq!(
                wz_capi_c_transport_accepted(loan, 99, c"tcp/192.0.2.1:7447".as_ptr(), &mut link),
                WZ_CAPI_C_E_LINK_UNKNOWN
            );
            assert_eq!(link, 0, "the out-link is 0 on an error");
            assert_eq!(
                wz_capi_c_transport_accepted(loan, 99, core::ptr::null(), &mut link),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_transport_accepted(loan, 99, c"x".as_ptr(), core::ptr::null_mut()),
                Z_ENULL
            );
            wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut made));
        }
    }

    /// The numbers this ABI states are the pico ABI's and the table's: the kinds, the answers, the
    /// events, the facts and the causes. Turned red by a number that drifts from the one table.
    #[test]
    fn the_numbers_are_the_shared_tables() {
        assert_eq!(WZ_CAPI_C_LINK_STREAM_DIAL, 0);
        assert_eq!(WZ_CAPI_C_LINK_STREAM_LISTEN, 1);
        assert_eq!(WZ_CAPI_C_LINK_DATAGRAM, 2);
        assert_eq!(WZ_CAPI_C_LINK_GROUP, 3);
        assert_eq!(WZ_CAPI_C_LINK_DATAGRAM_LISTEN, 4);
        assert_eq!(
            [
                WZ_CAPI_C_LINK_OK,
                WZ_CAPI_C_LINK_WOULD_BLOCK,
                WZ_CAPI_C_LINK_CLOSED,
                WZ_CAPI_C_LINK_FAILED
            ],
            [0, 1, 2, 3]
        );
        assert_eq!(
            [
                WZ_CAPI_C_LINK_EVENT_CONNECTED,
                WZ_CAPI_C_LINK_EVENT_WRITABLE
            ],
            [0, 2]
        );
        assert_eq!(
            [
                WZ_CAPI_C_DATAGRAM_FACT_DESTINATION,
                WZ_CAPI_C_DATAGRAM_FACT_INTERFACE
            ],
            [1, 2]
        );
        for kind in [
            WZ_CAPI_C_LINK_CAUSE_UNSTATED,
            WZ_CAPI_C_LINK_CAUSE_REFUSED,
            WZ_CAPI_C_LINK_CAUSE_RESET,
            WZ_CAPI_C_LINK_CAUSE_TIMEOUT,
            WZ_CAPI_C_LINK_CAUSE_UNREACHABLE,
            WZ_CAPI_C_LINK_CAUSE_CLOSED_BY_PEER,
            WZ_CAPI_C_LINK_CAUSE_NAME_NOT_FOUND,
            WZ_CAPI_C_LINK_CAUSE_SECURE,
            WZ_CAPI_C_LINK_CAUSE_NO_SOCKET,
            WZ_CAPI_C_LINK_CAUSE_OTHER,
        ] {
            assert_eq!(
                LinkCauseKind::stated(kind).map(LinkCauseKind::code),
                Some(kind),
                "{kind}"
            );
        }
    }

    /// The table has no byte a C compiler pads on either pointer width, and its base is the whole of
    /// it. Turned red by a member moved, a tail left to padding, or a base short of the struct.
    #[test]
    fn the_transport_table_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        let word = size_of::<usize>();
        assert_eq!(offset_of!(wz_capi_c_transport_t, close), 4 * word);
        assert_eq!(
            crate::struct_bases::wz_capi_c_transport_t,
            size_of::<wz_capi_c_transport_t>()
        );
        assert_eq!(offset_of!(wz_capi_c_transport_t, datagram_facts), 7 * word);
        assert_eq!(size_of::<wz_capi_c_transport_t>(), 8 * word);
        assert_eq!(
            crate::struct_bases::wz_capi_c_datagram_meta_t,
            size_of::<wz_capi_c_datagram_meta_t>()
        );
        assert_eq!(offset_of!(wz_capi_c_link_cause_t, native), word);
        assert_eq!(size_of::<wz_capi_c_link_cause_t>(), word + 8);
    }

    /// An open over the transport is refused for what it does not carry: a scout, no locator, a
    /// scheme no kind carries, and taken for a `tcp/` dial and listen. Turned red by a scout let
    /// through onto the system's sockets.
    #[test]
    fn an_open_over_the_transport_is_refused_for_what_it_does_not_carry() {
        let dial = ["tcp/192.0.2.1:7447"];
        assert_eq!(refused_open(dial, [], false), None, "CONTROL: a tcp/ dial");
        assert_eq!(refused_open([], ["tcp/0.0.0.0:7447"], false), None);
        assert_eq!(refused_open(dial, [], true), Some(WZ_CAPI_C_E_UNSUPPORTED));
        assert_eq!(refused_open([], [], false), Some(WZ_CAPI_C_E_UNSUPPORTED));
        assert_eq!(
            refused_open(["tls/192.0.2.1:7447"], [], false),
            Some(Z_EINVAL)
        );
        assert_eq!(
            refused_open(["serial//dev/ttyS0"], [], false),
            Some(Z_EINVAL)
        );
    }
}
