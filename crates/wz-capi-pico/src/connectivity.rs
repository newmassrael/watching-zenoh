// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The CONNECTIVITY plane — which peers a session is connected to, over which
//! links, and being told when that changes (pico `Z_FEATURE_CONNECTIVITY`).
//!
//! A C program asks two questions through this plane and gets two answers:
//! `z_info_transports` / `z_info_links` enumerate what is connected NOW, and
//! `z_declare_transport_events_listener` / `z_declare_link_events_listener` are
//! told when a peer arrives or leaves. A transport is a peer; a link is the
//! connection to it.
//!
//! ## The types are VALUES, and that decides the design
//!
//! Every type here is `_Z_OWNED_TYPE_VALUE`: `z_owned_transport_t` is
//! `{ _z_info_transport_t _val; }`, its loaned form is the value itself, and a
//! callback is handed a pointer to a struct on pico's own stack
//! (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
//! `typedef struct _z_info_link_t {`). So the structs below mirror the reference
//! layout field for field — `pico_abi_option_layout` pins every size and offset
//! against the reference headers — and a callback is handed a pointer to a value
//! this module builds on ITS stack. There is no handle, no registry lookup and
//! nothing for a loan to dangle from; a link's two strings are the only owned
//! memory, and they are released by the functions that pico releases them in.
//!
//! ## One hub per session, because the ORDER is pico's
//!
//! pico dispatches a peer's arrival as a transport `PUT` and then a link `PUT`,
//! and its departure as a link `DELETE` and then a transport `DELETE`
//! (`vendor/zenoh-pico/src/api/connectivity.c` @
//! `void _z_connectivity_peer_disconnected(_z_session_t *session, const _z_connectivity_peer_event_data_t *peer,`).
//! A program with both listeners — which is what upstream's own `z_info.c` is —
//! sees that order in its output. The face registry hands each watcher the same
//! event in the order they were registered, so one watcher per LISTENER would
//! make the order the order they were declared in, and the departure would
//! reach the transport listener first. One watcher per SESSION (`Connectivity`,
//! registered once at the open) dispatches in pico's order.
//!
//! ## What a link reports is what PICO's link of that kind reports
//!
//! `z_link_mtu`, `z_link_is_streamed` and `z_link_is_reliable` are read off the
//! link object in pico, which fixes them per link TYPE and not per connection
//! (`vendor/zenoh-pico/src/link/unicast/tcp.c` @ `zl->_cap._flow = Z_LINK_CAP_FLOW_STREAM;`).
//! The registry reports a negotiated batch size instead, which for a pico peer
//! is 2048 and for a TCP link is not what pico says its MTU is. `pico_link_properties`
//! carries pico's five links; a link kind pico does not have (QUIC, unixpipe,
//! vsock, unix-domain sockets, reliable UDP) keeps the registry's answers,
//! since there is no reference to follow.
//!
//! ## Two things pico says in a way that cannot be reproduced, and what is done
//!
//! - `is_qos` and `is_shm` are hard-coded `false` in pico
//!   (`vendor/zenoh-pico/src/api/api.c` @ `void _z_info_transport_from_peer(`): pico
//!   negotiates neither on unicast, and this ABI offers neither either.
//! - `z_link_group`, `z_link_auth_identifier`, `z_link_interfaces`,
//!   `z_link_priorities` and `z_link_reliability` are stubs in pico (empty
//!   string, empty array, `false`). They are the same here, for the same reason
//!   the reference gives: there is nothing behind them.
//!
//! ## Undeclaring waits for the callback, as pico does
//!
//! `z_undeclare_*_events_listener` returns only once no callback of that listener
//! is running and its `drop(context)` has run (pico waits on a sync group).
//! Each listener keeps its closure behind a mutex that every call holds, so the
//! undeclaring thread takes the closure out under it. A callback that undeclares
//! its own listener does not wait for itself: the call it is made from is on its
//! own thread, so the listener is marked retired, nothing calls it after, and its
//! `drop(context)` runs as that call returns.
//!
//! A listener declared with `history` is told the peers first, on the calling thread, before
//! the declare returns, and then each change after them, once. It is registered in the engine's
//! span in which no change is taken out to be told (`wz_capi_port::SessionApi::begin_face_history`), which
//! answers the number of the first change it is owed: its history is the faces as the changes
//! numbered below it left them (`wz_capi_port::SessionApi::announced_face_link_at`), and the hub tells it a
//! change only when the change's number is at its start or past it. Until the history ends nothing
//! is handed out, so the faces it reads are one state while it is read with no lock of the engine
//! held; the faces go on changing meanwhile, and their changes wait in their places. That is the
//! sequence pico's listener sees; where pico calls a history under its peer lock, a callback here
//! runs with none held, so it may read the connection list.
//!
//! ## What carries a change to the hub
//!
//! pico calls its listeners from the task that saw the peer come or go. Here a face changes under
//! the engine's lock and the hub is called outside it, so each place of the faces holds its
//! arrival and its departure untold until the hand-out tells them, in the order the face table
//! made them (`wz_session_core::face_plane::Untold`). Nothing is lost on the way, so the hub keeps
//! nothing of what it told and reconciles nothing: it tells each row as it is handed it. A face
//! that came and went inside one pass, its place changing a third time before the hand-out, is
//! told neither, which a hand-out after every step that changes a face keeps from happening.

use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use wz_platform::os::{mutex_in, CalledGuard, Mutex};

use wz_session_core::bounded::PlacedRows;
use wz_session_core::face::{FaceEventKind, FaceLinkRow, LinkTexts, NumberedRow};
use wz_session_core::limit_binding::Quota;
use wz_session_core::limits::SessionLimits;
use wz_session_core::text_out::{SliceText, TextOut};

use crate::abi::z_owned_string_t;
use crate::bytes::{store_owned_string, NoRoom};
use crate::entity_handle::BlockWord;
use crate::ffi::{catch, guarded, CClosure};
use crate::link_properties::pico_link_properties;
use crate::option_defaults::{write_defaults, Defaults};
use crate::pubsub::{
    z_closure_drop_callback_t, z_sample_kind_t, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::session::{
    engine_held, engine_ref, session_handle, z_loaned_session_t, Engine, PicoSessionHandle,
};
use crate::string_array::z_owned_string_array_t;
use crate::whatami::z_whatami_t;
use crate::zid::z_id_t;

// ===========================================================================
// the values
// ===========================================================================

/// pico `z_loaned_transport_t` = `_z_info_transport_t` (24 B, 4-aligned
/// measured): the peer's zid, its role as a `z_whatami_t` bitmask, and three
/// flags.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_loaned_transport_t {
    pub zid: z_id_t,
    pub whatami: z_whatami_t,
    pub is_qos: bool,
    pub is_multicast: bool,
    pub is_shm: bool,
}

/// Owned transport (pico `z_owned_transport_t`): the value itself.
#[repr(C)]
pub struct z_owned_transport_t {
    pub(crate) _val: z_loaned_transport_t,
}

/// Moved transport (pico `z_moved_transport_t`).
#[repr(C)]
pub struct z_moved_transport_t {
    pub(crate) _this: z_owned_transport_t,
}

/// pico's `_z_string_t` (32 B measured): a length, a start, and the deleter and
/// context pico frees it with. Here the start is a block of the text's length that the
/// text owns (`crate::object::take`) and the last two words are unused, so the size is
/// the reference's and the ownership is Rust's; a null start is the null string.
#[repr(C)]
pub struct ConnText {
    len: usize,
    start: *const u8,
    _deleter: usize,
    _context: usize,
}

// SAFETY: the start is either null or the sole owner of its block, so moving the value
// moves the block with it.
unsafe impl Send for ConnText {}

impl ConnText {
    const NULL: Self = Self {
        len: 0,
        start: core::ptr::null(),
        _deleter: 0,
        _context: 0,
    };

    /// The empty text, which is not the null one: its block is of no bytes, taken from no heap.
    const EMPTY: Self = Self::owning(NonNull::dangling(), 0);

    /// A copy of `bytes` in a block of its own, or [`NoRoom`] when the heap refuses it.
    fn new(bytes: &[u8]) -> Result<Self, NoRoom> {
        let at = core::alloc::Layout::array::<u8>(bytes.len())
            .ok()
            .and_then(crate::object::take)
            .ok_or(NoRoom)?;
        // SAFETY: a new block of `bytes.len()` bytes, this call's alone and apart from `bytes`.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), at.as_ptr(), bytes.len()) };
        Ok(Self::owning(at, bytes.len()))
    }

    /// The text `write` writes, in an allocation of its own of the text's length: a link's end
    /// written once, where it is handed out, from the facts its row holds. Written on the stack,
    /// and past the build's locator bound (a unix socket path, or an IPv6 end with its scope under
    /// a bound shorter than the longest) again, into an allocation of the length the first write
    /// counted, through the same sink, so nothing grows and no second sink is linked. [`NoRoom`]
    /// when the heap refuses the text's block.
    fn written(write: impl Fn(&mut SliceText<'_>)) -> Result<Self, NoRoom> {
        let mut inline = [0u8; wz_session_core::caps::MAX_LOCATOR_LEN];
        let mut text = SliceText::new(&mut inline);
        write(&mut text);
        let needed = match text.finish() {
            Ok(held) => return Self::new(held.as_bytes()),
            Err(overflow) => overflow.needed,
        };
        let at = core::alloc::Layout::array::<u8>(needed)
            .ok()
            .and_then(crate::object::take_zeroed)
            .ok_or(NoRoom)?;
        // SAFETY: a new block of `needed` bytes, this call's alone, each of them zero.
        let exact = unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), needed) };
        let mut text = SliceText::new(exact);
        write(&mut text);
        // The writer writes the same facts again, so the text fills the block it counted.
        debug_assert_eq!(text.finish().map(str::len), Ok(needed));
        Ok(Self::owning(at, needed))
    }

    /// The text of the `len` bytes at `at`, which it owns from here.
    const fn owning(at: NonNull<u8>, len: usize) -> Self {
        Self {
            len,
            start: at.as_ptr().cast_const(),
            _deleter: 0,
            _context: 0,
        }
    }

    fn is_null(&self) -> bool {
        self.start.is_null()
    }

    fn as_bytes(&self) -> &[u8] {
        if self.start.is_null() {
            &[]
        } else {
            // SAFETY: a non-null start owns `len` bytes (see `new`).
            unsafe { core::slice::from_raw_parts(self.start, self.len) }
        }
    }

    /// A copy of this text with a block of its own, the null text's being null; [`NoRoom`] when
    /// the heap refuses the block.
    fn duplicate(&self) -> Result<Self, NoRoom> {
        if self.is_null() {
            Ok(Self::NULL)
        } else {
            Self::new(self.as_bytes())
        }
    }

    /// Release the allocation and become the null string.
    ///
    /// # Safety
    /// Not while another copy of this value is still in use: `duplicate` makes
    /// an independent one, a bitwise copy does not.
    unsafe fn release(&mut self) {
        if let Some(at) = NonNull::new(self.start.cast_mut()) {
            // SAFETY: the caller's: the block this text took at its length, given back once.
            unsafe {
                crate::object::give(
                    at,
                    core::alloc::Layout::from_size_align_unchecked(self.len, 1),
                );
            }
        }
        *self = Self::NULL;
    }
}

/// pico `z_loaned_link_t` = `_z_info_link_t` (88 B, 8-aligned measured).
#[repr(C)]
pub struct z_loaned_link_t {
    pub zid: z_id_t,
    pub src: ConnText,
    pub dst: ConnText,
    pub mtu: u16,
    pub is_streamed: bool,
    pub is_reliable: bool,
}

/// Owned link (pico `z_owned_link_t`): the value itself.
#[repr(C)]
pub struct z_owned_link_t {
    pub(crate) _val: z_loaned_link_t,
}

/// Moved link (pico `z_moved_link_t`).
#[repr(C)]
pub struct z_moved_link_t {
    pub(crate) _this: z_owned_link_t,
}

/// pico `z_loaned_transport_event_t` = `_z_info_transport_event_t` (28 B).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_loaned_transport_event_t {
    pub kind: z_sample_kind_t,
    pub transport: z_loaned_transport_t,
}

/// Owned transport event (pico `z_owned_transport_event_t`).
#[repr(C)]
pub struct z_owned_transport_event_t {
    pub(crate) _val: z_loaned_transport_event_t,
}

/// Moved transport event (pico `z_moved_transport_event_t`).
#[repr(C)]
pub struct z_moved_transport_event_t {
    pub(crate) _this: z_owned_transport_event_t,
}

/// pico `z_loaned_link_event_t` = `_z_info_link_event_t` (96 B, 8-aligned).
#[repr(C)]
pub struct z_loaned_link_event_t {
    pub kind: z_sample_kind_t,
    pub link: z_loaned_link_t,
}

/// Owned link event (pico `z_owned_link_event_t`).
#[repr(C)]
pub struct z_owned_link_event_t {
    pub(crate) _val: z_loaned_link_event_t,
}

/// Moved link event (pico `z_moved_link_event_t`).
#[repr(C)]
pub struct z_moved_link_event_t {
    pub(crate) _this: z_owned_link_event_t,
}

/// What this module asks of every one of the four values: be null, say whether it holds a peer,
/// and release what it owns. The exports read the same facts as data instead (`ValueFacts`),
/// and `every_value_null_is_all_zero_bits` holds the two to one null.
pub(crate) trait ConnValue: Sized {
    /// `_z_info_*_null`.
    fn null() -> Self;
    /// `_z_info_*_check`: the zid is set.
    fn is_set(&self) -> bool;
    /// `_z_info_*_clear`: release what the value owns and become null.
    ///
    /// # Safety
    /// Not while a bitwise copy of the value is still in use.
    unsafe fn clear(&mut self);
}

fn zid_is_set(zid: &z_id_t) -> bool {
    !crate::zid::id_is_zero(zid.id)
}

impl ConnValue for z_loaned_transport_t {
    fn null() -> Self {
        Self {
            zid: z_id_t::empty(),
            whatami: 0,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
        }
    }
    fn is_set(&self) -> bool {
        zid_is_set(&self.zid)
    }
    unsafe fn clear(&mut self) {
        *self = Self::null();
    }
}

impl ConnValue for z_loaned_link_t {
    fn null() -> Self {
        Self {
            zid: z_id_t::empty(),
            src: ConnText::NULL,
            dst: ConnText::NULL,
            mtu: 0,
            is_streamed: false,
            is_reliable: false,
        }
    }
    fn is_set(&self) -> bool {
        zid_is_set(&self.zid)
    }
    unsafe fn clear(&mut self) {
        self.src.release();
        self.dst.release();
        *self = Self::null();
    }
}

impl ConnValue for z_loaned_transport_event_t {
    fn null() -> Self {
        Self {
            kind: Z_SAMPLE_KIND_PUT,
            transport: z_loaned_transport_t::null(),
        }
    }
    fn is_set(&self) -> bool {
        self.transport.is_set()
    }
    unsafe fn clear(&mut self) {
        *self = Self::null();
    }
}

impl ConnValue for z_loaned_link_event_t {
    fn null() -> Self {
        Self {
            kind: Z_SAMPLE_KIND_PUT,
            link: z_loaned_link_t::null(),
        }
    }
    fn is_set(&self) -> bool {
        self.link.is_set()
    }
    unsafe fn clear(&mut self) {
        self.link.clear();
        self.kind = Z_SAMPLE_KIND_PUT;
    }
}

/// A link value living on this module's own stack: released when it goes.
struct HeldLink(z_loaned_link_t);

impl Drop for HeldLink {
    fn drop(&mut self) {
        // SAFETY: the value is this guard's alone; a callback that took the
        // strings out did so through `take_from_loaned`, which nulled them.
        unsafe { self.0.clear() };
    }
}

// ===========================================================================
// the peers a session reports
// ===========================================================================

const WHATAMI_ROUTER: z_whatami_t = 1;
const WHATAMI_PEER: z_whatami_t = 2;
const WHATAMI_CLIENT: z_whatami_t = 4;

/// The INIT wire role (`0` router, `1` peer, `2` client) as pico's bitmask
/// (`1 << role`); an unknown role is `0`, pico's "other".
fn pico_whatami(wire: u8) -> z_whatami_t {
    match wire {
        0 => WHATAMI_ROUTER,
        1 => WHATAMI_PEER,
        2 => WHATAMI_CLIENT,
        _ => 0,
    }
}

/// The transport pico reports of the peer `zid` in the wire role `whatami`.
fn pico_transport(zid: [u8; 16], whatami: u8, is_multicast: bool) -> z_loaned_transport_t {
    z_loaned_transport_t {
        zid: z_id_t { id: zid },
        whatami: pico_whatami(whatami),
        // Hard-coded `false` in pico, which negotiates neither on unicast.
        is_qos: false,
        is_multicast,
        is_shm: false,
    }
}

/// Every transport and link pico reports, a row at a time: each unicast face, then each member of
/// each group the session joined, which pico lists as a multicast transport of its own
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `z_result_t z_info_transports(const z_loaned_session_t *zs, z_moved_closure_transport_t *callback) {`).
/// No lock of the session is held between two rows, so a program's callback runs between them:
/// each is handed with the texts it names copied out of the session's.
fn rows(engine: &Engine) -> impl Iterator<Item = (FaceLinkRow, LinkTexts)> + '_ {
    let mut at = 0;
    core::iter::from_fn(move || {
        let row = wz_capi_port::SessionApi::face_link_at(engine, at)?;
        // No engine holds a row at `usize::MAX`, so the walk ends there.
        at = at.saturating_add(1);
        Some(row)
    })
}

/// The transport pico reports for the face of `row`.
fn transport_of_row(row: &FaceLinkRow) -> z_loaned_transport_t {
    pico_transport(row.zid, row.whatami, row.is_multicast)
}

/// Write into `out` the text pico's `_z_endpoint_to_string` makes of a group endpoint: the
/// locator without its metadata, then the config keys pico's link for the scheme knows
/// (`wz_session_core::endpoint::Scheme::pico_config_keys`), in its own order and joined by `;`, with NO separator
/// between the two (`vendor/zenoh-pico/src/link/endpoint.c` @
/// `memcpy(curr_dst, config, config_len);`), so `udp/224.0.0.224:7447#iface=lo` reads back as
/// `udp/224.0.0.224:7447iface=lo`.
///
/// pico reads the config up to the first key it does not know and keeps the last value of
/// a key given twice (`vendor/zenoh-pico/src/protocol/config.c` @
/// `z_result_t _z_str_intmap_from_strn(`), and declares no locator metadata key, so the
/// text keeps what pico kept.
///
/// A group is a UDP or a raweth one, so a scheme pico reads no config of is read with no key, and
/// a config pico would have refused (a pair with no `=`) is written as none.
fn write_group_text(endpoint: &str, out: &mut SliceText<'_>) {
    use crate::endpoint::PieceSink;
    let view = wz_session_core::endpoint::read_endpoint(endpoint);
    let read = view.link_config(view.scheme.pico_config_keys().unwrap_or(&[]));
    if read.is_malformed() {
        out.push_str(read.locator);
        return;
    }
    // pico writes no separator between the locator and the config.
    read.text("").write(&mut PieceSink::Lent(out));
}

/// The link pico reports for one link of an established face.
///
/// A group member's link starts at the endpoint its group was joined by, as pico labels it
/// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `entry->common._link_src = _z_endpoint_to_string(&ztm->_common._link->_endpoint);`),
/// written as pico writes an endpoint ([`write_group_text`]) from the endpoint the member's row
/// names ([`FaceLinkRow::group`]): the one the session's open joined, copied out of the session's
/// list of groups with the row (`texts`), so the session keeps no text of it beside the list. Its other fields are those of the
/// group's own link, which pico reads off the transport
/// (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `*mtu = transport->_link->_mtu;`):
/// a raweth group's link is a 1514-byte frame (`vendor/zenoh-pico/src/transport/raweth/link.c`
/// @ `static uint16_t _z_get_link_mtu_raweth(void) { return _ZP_MAX_ETH_FRAME_SIZE; }`),
/// unreliable and unstreamed, and its member has no `dst`: pico labels a member by the address
/// its receive gave, which it renders only as an IPv4 or IPv6 address with a port
/// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `} else if (remote_addr->len == 16 + sizeof(uint16_t)) {`), and a raweth receive gives four
/// bytes of the source MAC (`vendor/zenoh-pico/src/link/transport/udp/raweth_unix.c` @
/// `addr->len = sizeof(ETH_ALEN);`). MEASURED against the real library: `dst=` and `mtu=1514`.
///
/// Each end is written here, once, into the string handed out, from the facts the row holds of
/// it and the texts handed with it ([`FaceLinkRow::write_src`], [`FaceLinkRow::write_dst`]).
/// [`NoRoom`] when the heap refuses either end's block, with neither end kept, as pico's link
/// keeps neither (`vendor/zenoh-pico/src/api/api.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_string_copy(&link->_dst, &peer->_link_dst), _z_string_clear(&link->_src));`).
fn link_of_row(row: &FaceLinkRow, texts: &LinkTexts) -> Result<z_loaned_link_t, NoRoom> {
    let group = row.group_endpoint(texts);
    let raweth = group.is_some_and(|endpoint| endpoint.starts_with("reth/"));
    let (mtu, is_streamed, is_reliable) = if raweth {
        (1514, false, false)
    } else {
        pico_link_properties(row.kind, row.mtu)
    };
    // Both ends through one writer, so the sink's two passes are compiled once for the link.
    let end = |src: bool| {
        ConnText::written(|text| match group {
            Some(endpoint) if src => write_group_text(endpoint, text),
            _ if src => row.write_src(texts, text),
            _ => row.write_dst(texts, text),
        })
    };
    let mut src = end(true)?;
    let dst = if raweth {
        ConnText::EMPTY
    } else {
        match end(false) {
            Ok(dst) => dst,
            Err(no_room) => {
                // SAFETY: the text was made here and no copy of it is in use.
                unsafe { src.release() };
                return Err(no_room);
            }
        }
    };
    Ok(z_loaned_link_t {
        zid: z_id_t { id: row.zid },
        src,
        dst,
        mtu,
        is_streamed,
        is_reliable,
    })
}

/// What `engine` says of the link `link` reports, read as the link stands now: the facts beside
/// the row whose link, written as `z_info_links` writes it, has `link`'s peer and both its ends.
/// `None` when no link of the session is it: gone since the program was handed it, or a value
/// whose ends the program took. [`NoRoom`] when the heap refuses the block a row's end is written
/// into to compare it, as `z_info_links` answers a link it has no room for.
#[cfg(feature = "link-facts")]
pub(crate) fn facts_of_link(
    engine: &Engine,
    link: &z_loaned_link_t,
) -> Result<Option<wz_capi_port::LinkFacts>, NoRoom> {
    let mut at = 0;
    while let Some((row, texts, facts)) = wz_capi_port::SessionApi::face_link_facts_at(engine, at) {
        // No engine holds a row at `usize::MAX`, so the walk ends there.
        at = at.saturating_add(1);
        if row_is_link(&row, &texts, link)? {
            return Ok(Some(facts));
        }
    }
    Ok(None)
}

/// Whether the link of `row`, written as `z_info_links` writes it, is `link`: the same peer and
/// both ends the same text. [`NoRoom`] when the heap refuses the block an end is written into.
#[cfg(feature = "link-facts")]
fn row_is_link(
    row: &FaceLinkRow,
    texts: &LinkTexts,
    link: &z_loaned_link_t,
) -> Result<bool, NoRoom> {
    if row.zid != link.zid.id {
        return Ok(false);
    }
    let written = HeldLink(link_of_row(row, texts)?);
    Ok(written.0.src.as_bytes() == link.src.as_bytes()
        && written.0.dst.as_bytes() == link.dst.as_bytes())
}

/// Hand `each` what `engine` says of each of its links, a row at a time, in `z_info_links`'s
/// order.
#[cfg(feature = "link-facts")]
pub(crate) fn each_link_facts(engine: &Engine, mut each: impl FnMut(wz_capi_port::LinkFacts)) {
    let mut at = 0;
    while let Some((_, _, facts)) = wz_capi_port::SessionApi::face_link_facts_at(engine, at) {
        at = at.saturating_add(1);
        each(facts);
    }
}

// ===========================================================================
// the listeners
// ===========================================================================

/// pico's closure callback shape: `void call(<loaned>*, void *context)`.
pub type Callback<T> = Option<unsafe extern "C" fn(*mut T, *mut c_void)>;

/// The two planes of a session's listeners, which name the rows of the hub's one table: the
/// transport events listeners (`MAX_TRANSPORT_EVENTS_LISTENERS`) and the link events listeners
/// (`MAX_LINK_EVENTS_LISTENERS`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ListenerPlane {
    Transports,
    Links,
}

/// The form a listener's callback is handed its events in: pico's, or, for a link listener
/// declared through wz's door, wz's link event, pico's event and why its link left beside it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EventShape {
    Pico,
    #[cfg(feature = "link-event-cause")]
    WithCause,
}

/// An event a listener is told, naming the plane it is of, each as that plane's C callback reads
/// it.
enum ConnEvent {
    /// A transport came (`PUT`) or left.
    Transport(z_loaned_transport_event_t),
    /// A link came (`PUT`) or left, and why it left, unstated for one that came: what a listener
    /// declared through wz's door is told beside pico's event (`zext_loaned_link_event_with_cause_t`).
    Link(
        z_loaned_link_event_t,
        #[cfg_attr(not(feature = "link-event-cause"), allow(dead_code))]
        wz_session_core::link::LinkCause,
    ),
}

impl ConnEvent {
    /// The plane whose listeners are told the event.
    fn plane(&self) -> ListenerPlane {
        match self {
            Self::Transport(_) => ListenerPlane::Transports,
            Self::Link(..) => ListenerPlane::Links,
        }
    }

    /// The event as its plane's callback is handed it, for the length of one call.
    fn as_loaned(&mut self) -> *mut c_void {
        match self {
            Self::Transport(event) => core::ptr::from_mut(event).cast(),
            Self::Link(event, _) => core::ptr::from_mut(event).cast(),
        }
    }

    /// Release what the event owns and leave it null.
    ///
    /// # Safety
    /// Not while a bitwise copy of the event is still in use.
    unsafe fn clear(&mut self) {
        // SAFETY: the caller's.
        unsafe {
            match self {
                Self::Transport(event) => event.clear(),
                Self::Link(event, _) => event.clear(),
            }
        }
    }
}

/// A listener's C callback as its delivery holds it: the event's type is left out, as the plane
/// the delivery is of names it, and the delivery hands the callback that plane's events alone
/// ([`Delivery::call`]).
type EventCall = Callback<c_void>;

/// A transport events listener's C callback as its delivery holds it.
fn erase_transport_call(call: Callback<z_loaned_transport_event_t>) -> EventCall {
    call.map(|call| {
        // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
        // types are passed alike, so the function is called as it was written to be.
        unsafe {
            core::mem::transmute::<
                unsafe extern "C" fn(*mut z_loaned_transport_event_t, *mut c_void),
                unsafe extern "C" fn(*mut c_void, *mut c_void),
            >(call)
        }
    })
}

/// A link events listener's C callback as its delivery holds it.
fn erase_link_call(call: Callback<z_loaned_link_event_t>) -> EventCall {
    call.map(|call| {
        // SAFETY: as `erase_transport_call`'s.
        unsafe {
            core::mem::transmute::<
                unsafe extern "C" fn(*mut z_loaned_link_event_t, *mut c_void),
                unsafe extern "C" fn(*mut c_void, *mut c_void),
            >(call)
        }
    })
}

/// wz's link listener's callback as its delivery holds it.
#[cfg(feature = "link-event-cause")]
fn erase_zext_link_call(
    call: crate::closures::zext_closure_link_event_with_cause_callback_t,
) -> EventCall {
    call.map(|call| {
        // SAFETY: as `erase_transport_call`'s: the two differ in the pointee of the first
        // argument alone.
        unsafe {
            core::mem::transmute::<
                unsafe extern "C" fn(
                    *const crate::closures::zext_loaned_link_event_with_cause_t,
                    *mut c_void,
                ),
                unsafe extern "C" fn(*mut c_void, *mut c_void),
            >(call)
        }
    })
}

/// One declared listener's way to its closure.
///
/// `gate` holds the closure and is held for the length of every call, so the
/// thread that undeclares can take the closure out under it and know nothing is
/// running.
pub(crate) struct Delivery {
    /// The plane whose events the closure reads.
    plane: ListenerPlane,
    /// The form the closure reads them in.
    #[cfg_attr(not(feature = "link-event-cause"), allow(dead_code))]
    shape: EventShape,
    gate: Mutex<Option<CClosure<EventCall>>>,
    /// The word of the thread calling the closure now (`wz_platform::os::current_word`), `0`
    /// while none does: written by the caller under `gate`, read by an undeclare, which must not
    /// wait on `gate` when the call that holds it is its own thread's.
    calling: AtomicUsize,
    /// The listener was undeclared from inside its own call: that call lets go of the closure
    /// as it returns.
    retired: AtomicBool,
}

/// `mutex`, held until the guard drops, the take and the release each a call of the host lock's
/// one body: the hub's locks are taken at a declaration, a face's event and an undeclaration, never
/// at a sample, and at many sites.
fn lock<T>(mutex: &Mutex<T>) -> CalledGuard<'_, T> {
    mutex.lock_called()
}

impl Delivery {
    /// A delivery of `plane`'s events to `closure`, made in `place`, where it stays: its lock is
    /// made there ([`mutex_in`]).
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; the delivery is not
    /// moved from it until it is dropped there. `closure`'s function reads `plane`'s events.
    unsafe fn write_in(
        place: NonNull<Self>,
        plane: ListenerPlane,
        shape: EventShape,
        closure: CClosure<EventCall>,
    ) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // it is inside the place, and the lock is made there.
        unsafe {
            addr_of_mut!((*at).plane).write(plane);
            addr_of_mut!((*at).shape).write(shape);
            mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).gate)), |gate| {
                gate.write(Some(closure))
            });
            addr_of_mut!((*at).calling).write(AtomicUsize::new(0));
            addr_of_mut!((*at).retired).write(AtomicBool::new(false));
        }
    }

    /// Call the closure with `event`, then release the event. A listener that
    /// has been undeclared has no closure and the event is just released, as is an event of a
    /// plane the closure does not read. A closure whose listener was undeclared from inside this
    /// call is let go of as it returns, with the gate no longer held, so its `drop(context)`
    /// may reach the session.
    fn call(&self, mut event: ConnEvent) {
        let retired = {
            let mut gate = lock(&self.gate);
            if let Some(closure) = gate.as_ref() {
                if let Some(call) = closure.call.filter(|_| event.plane() == self.plane) {
                    let context = closure.context.0;
                    // A listener of wz's door is lent wz's link event, which holds pico's for the
                    // call and hands it back after (`crate::link_cause::Lent`).
                    #[cfg(feature = "link-event-cause")]
                    let mut lent = None;
                    #[cfg(feature = "link-event-cause")]
                    let lends = self.shape == EventShape::WithCause;
                    #[cfg(feature = "link-event-cause")]
                    let loaned = match &mut event {
                        ConnEvent::Link(link, cause) if lends => {
                            crate::link_cause::Lent::lend(&mut lent, link, *cause)
                        }
                        other => other.as_loaned(),
                    };
                    #[cfg(not(feature = "link-event-cause"))]
                    let loaned = event.as_loaned();
                    self.calling
                        .store(wz_platform::os::current_word(), Ordering::Relaxed);
                    // A panic unwinding out of the C callback across this
                    // `extern "C"` boundary is UB and would tear down the drive
                    // thread.
                    // SAFETY: the function reads this delivery's plane's events (`write_in`),
                    // and `loaned` is one of them, standing for the call.
                    let _ = catch(|| unsafe { call(loaned, context) });
                    self.calling.store(0, Ordering::Relaxed);
                    #[cfg(feature = "link-event-cause")]
                    if let (Some(lent), ConnEvent::Link(link, _)) = (lent, &mut event) {
                        lent.give_back(link);
                    }
                }
            }
            if self.retired.load(Ordering::Relaxed) {
                gate.take()
            } else {
                None
            }
        };
        drop(retired);
        // SAFETY: the event is this frame's alone; a callback that kept the
        // peer took it out through `take_from_loaned`, which nulled it.
        unsafe { event.clear() };
    }

    /// Take the closure out, once nothing is running it, and run its
    /// `drop(context)` here. Idempotent. Asked from inside the closure's own call, which holds
    /// the gate on this thread, it marks the listener retired instead, and that call lets the
    /// closure go as it returns: waiting for it here would wait on this thread itself. Only
    /// this thread writes its own word into `calling`, so reading it there means the call is
    /// this thread's.
    // Out of line: each undeclaration and drop of a listener inlined the check of the caller.
    #[inline(never)]
    fn retire(&self) {
        if self.calling.load(Ordering::Relaxed) == wz_platform::os::current_word() {
            self.retired.store(true, Ordering::Relaxed);
        } else {
            let closure = lock(&self.gate).take();
            drop(closure);
        }
    }
}

impl Drop for Delivery {
    fn drop(&mut self) {
        self.retire();
    }
}

/// What a listener's row of its hub keeps, which the hub calls: its delivery, of its plane, and
/// the transport a link listener is filtered to, if any.
pub(crate) struct Listener {
    delivery: Delivery,
    /// `(zid, is_multicast)` — pico's transport filter matches on exactly these
    /// two (`vendor/zenoh-pico/src/api/api.c` @
    /// `bool _z_info_transport_filter_match(`). `None` for a transport listener.
    filter: Option<([u8; 16], bool)>,
}

impl Listener {
    /// A listener of `plane`'s events delivered to `closure` in `shape`, filtered to `filter`,
    /// made at `at`, where it stays: its delivery's lock is made there.
    ///
    /// # Safety
    /// `at` is valid for writes of a listener, aligned for it and holds none; the listener is not
    /// moved from it until it is dropped there. `closure`'s function reads `plane`'s events.
    unsafe fn write_in(
        at: NonNull<Self>,
        plane: ListenerPlane,
        shape: EventShape,
        filter: Option<([u8; 16], bool)>,
        closure: CClosure<EventCall>,
    ) {
        let at = at.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as it
        // is inside the place, the delivery's lock made where it stays.
        unsafe {
            Delivery::write_in(
                NonNull::new_unchecked(addr_of_mut!((*at).delivery)),
                plane,
                shape,
                closure,
            );
            addr_of_mut!((*at).filter).write(filter);
        }
    }

    /// Whether the listener is told of a change of `row`: unless it is filtered to another
    /// transport.
    fn wants(&self, row: &FaceLinkRow) -> bool {
        self.filter
            .is_none_or(|(zid, multicast)| zid == row.zid && multicast == row.is_multicast)
    }

    /// Whether the listener is told of `row` as it stands: a transport listener by its face's
    /// first row, a link listener by each row it wants.
    fn hears(&self, row: &FaceLinkRow) -> bool {
        match self.delivery.plane {
            ListenerPlane::Transports => row.link == 0,
            ListenerPlane::Links => self.wants(row),
        }
    }
}

/// What an owned listener's C block holds, of either plane: a count of its session's engine,
/// first, so the block's first word is never null while the listener stands and a block of zero
/// bits is null, and the listener's id on the hub that engine keeps (`Connectivity::of`), which
/// its release takes off the hub. No place of the session's is taken for the listener: what the
/// hub calls lies in the hub's row of it.
#[repr(C)]
pub(crate) struct ListenerHandle {
    engine: crate::session::EngineHold,
    id: BlockWord,
}

impl ListenerHandle {
    /// The id of the listener on its hub.
    fn id(&self) -> u64 {
        self.id.get()
    }
}

#[cfg(all(test, feature = "link-event-cause"))]
mod cause_tests {
    use super::*;
    use crate::closures::zext_loaned_link_event_with_cause_t;
    use crate::link_cause::{
        zext_internal_link_event_with_cause_check, zext_link_cause_t, zext_link_event_get_cause,
        zext_link_event_get_event, zext_link_event_with_cause_clone,
        zext_link_event_with_cause_drop, zext_link_event_with_cause_loan,
        zext_link_event_with_cause_move, zext_owned_link_event_with_cause_t,
    };
    use wz_session_core::link::{LinkCause, LinkCauseKind};

    /// What a callback saw of each event it was lent: pico's kind, the cause the door read, and a
    /// clone of the event it kept past the call.
    #[derive(Default)]
    struct Seen {
        kinds: Vec<z_sample_kind_t>,
        causes: Vec<zext_link_cause_t>,
        kept: Vec<zext_owned_link_event_with_cause_t>,
    }

    /// The cause `event` holds, read by the door.
    ///
    /// # Safety
    /// `event` is a loaned event of this library.
    unsafe fn cause_of(event: *const zext_loaned_link_event_with_cause_t) -> zext_link_cause_t {
        let mut cause = zext_link_cause_t::of(LinkCause::new(LinkCauseKind::Other, -1));
        assert_eq!(zext_link_event_get_cause(event, &mut cause), Z_OK);
        cause
    }

    unsafe extern "C" fn on_event(
        event: *const zext_loaned_link_event_with_cause_t,
        context: *mut c_void,
    ) {
        let seen = &mut *context.cast::<Seen>();
        seen.kinds
            .push(z_link_event_kind(zext_link_event_get_event(event)));
        seen.causes.push(cause_of(event));
        let mut kept = zext_owned_link_event_with_cause_t {
            _handle: NonNull::<c_void>::dangling().as_ptr(),
        };
        assert_eq!(zext_link_event_with_cause_clone(&mut kept, event), Z_OK);
        seen.kept.push(kept);
    }

    unsafe extern "C" fn on_pico_event(event: *mut z_loaned_link_event_t, context: *mut c_void) {
        let seen = &mut *context.cast::<Seen>();
        seen.kinds.push(z_link_event_kind(event));
        assert_eq!((*event).link.src.as_bytes(), b"tcp/192.0.2.1:7447");
    }

    fn link_event(kind: z_sample_kind_t) -> z_loaned_link_event_t {
        z_loaned_link_event_t {
            kind,
            link: z_loaned_link_t {
                zid: z_id_t { id: [7; 16] },
                src: ConnText::new(b"tcp/192.0.2.1:7447").expect("the test's heap"),
                dst: ConnText::new(b"tcp/192.0.2.2:7447").expect("the test's heap"),
                mtu: 1500,
                is_streamed: true,
                is_reliable: true,
            },
        }
    }

    /// Each of `events` delivered, in order, to a link listener of `shape` whose callback is
    /// `call`: what it saw.
    fn delivered(shape: EventShape, call: EventCall, events: Vec<ConnEvent>) -> Seen {
        let mut seen = Seen::default();
        let mut place = core::mem::MaybeUninit::<Delivery>::uninit();
        let at = NonNull::new(place.as_mut_ptr()).expect("a local place");
        let closure = CClosure::uncounted(core::ptr::from_mut(&mut seen).cast(), call, None);
        // SAFETY: the place is this frame's, holds no delivery, and is not moved until the
        // delivery is dropped there below; the callback reads the plane's events in `shape`.
        unsafe { Delivery::write_in(at, ListenerPlane::Links, shape, closure) };
        for event in events {
            // SAFETY: written just above.
            unsafe { at.as_ref() }.call(event);
        }
        // SAFETY: as above; dropped once, here.
        unsafe { core::ptr::drop_in_place(at.as_ptr()) };
        seen
    }

    /// A listener of wz's door is lent wz's event: pico's event and the cause beside it,
    /// unstated for a link that came; a clone owns its texts and its cause past the call, and its
    /// drop releases them and leaves it null. Turned red by a cause the delivery does not lend, a
    /// clone that shares the lent event's texts, or a drop that leaves the handle set.
    #[test]
    fn a_listener_of_wzs_door_is_lent_the_cause_beside_picos_event() {
        let reset = LinkCause::new(LinkCauseKind::Reset, 104);
        let mut seen = delivered(
            EventShape::WithCause,
            erase_zext_link_call(Some(on_event)),
            vec![
                ConnEvent::Link(link_event(Z_SAMPLE_KIND_PUT), LinkCause::UNSTATED),
                ConnEvent::Link(link_event(Z_SAMPLE_KIND_DELETE), reset),
            ],
        );
        assert_eq!(seen.kinds, [Z_SAMPLE_KIND_PUT, Z_SAMPLE_KIND_DELETE]);
        assert_eq!(
            seen.causes,
            [
                zext_link_cause_t::of(LinkCause::UNSTATED),
                zext_link_cause_t::of(reset)
            ]
        );
        // SAFETY: each clone is the test's own, whole, and dropped once.
        unsafe {
            let kept = &mut seen.kept[1];
            assert!(zext_internal_link_event_with_cause_check(kept));
            let loaned = zext_link_event_with_cause_loan(kept);
            assert_eq!(
                cause_of(loaned),
                zext_link_cause_t::of(reset),
                "the clone's cause"
            );
            assert_eq!(
                (*zext_link_event_get_event(loaned)).link.src.as_bytes(),
                b"tcp/192.0.2.1:7447",
                "the clone's text is its own: the lent event's was released after the call"
            );
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(kept));
            assert!(kept._handle.is_null(), "the drop leaves the event null");
            assert!(!zext_internal_link_event_with_cause_check(kept));
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(kept));
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(&mut seen.kept[0]));
        }
    }

    /// pico's listener is handed pico's event as it is, whatever the cause. Turned red by a
    /// delivery that lends wz's event to a listener of pico's door.
    #[test]
    fn a_listener_of_picos_door_is_handed_picos_event() {
        let seen = delivered(
            EventShape::Pico,
            erase_link_call(Some(on_pico_event)),
            vec![ConnEvent::Link(
                link_event(Z_SAMPLE_KIND_DELETE),
                LinkCause::new(LinkCauseKind::Timeout, 0),
            )],
        );
        assert_eq!(seen.kinds, [Z_SAMPLE_KIND_DELETE]);
        assert!(seen.kept.is_empty());
    }

    /// Each door refuses NULL, writing nothing but the clone's null destination, and the cause's
    /// door refuses a struct short of its size untouched. Turned red by a door that reads through
    /// NULL, a clone that leaves a refused destination as it was, or a cause read past a short
    /// struct.
    #[test]
    fn the_doors_refuse_null_and_a_short_cause() {
        let mut seen = delivered(
            EventShape::WithCause,
            erase_zext_link_call(Some(on_event)),
            vec![ConnEvent::Link(
                link_event(Z_SAMPLE_KIND_DELETE),
                LinkCause::new(LinkCauseKind::Refused, 111),
            )],
        );
        let kept = &mut seen.kept[0];
        let mut out = zext_link_cause_t::of(LinkCause::UNSTATED);
        let mut refused = zext_owned_link_event_with_cause_t {
            _handle: NonNull::<c_void>::dangling().as_ptr(),
        };
        // SAFETY: every pointer is null or a live value of this frame.
        unsafe {
            let event = zext_link_event_with_cause_loan(kept);
            assert_eq!(
                zext_link_event_get_cause(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                out,
                zext_link_cause_t::of(LinkCause::UNSTATED),
                "nothing written"
            );
            assert_eq!(
                zext_link_event_get_cause(event, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_event_with_cause_clone(core::ptr::null_mut(), event),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_event_with_cause_clone(&mut refused, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(refused._handle.is_null(), "a refused clone leaves dst null");
            crate::sized::a_short_struct_is_refused_untouched::<zext_link_cause_t, _>(
                |short| zext_link_event_get_cause(event, short),
                Z_EINVAL,
            );
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(kept));
        }
    }

    /// An event's clone the heap has no room for answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and
    /// leaves `dst` null, the event cloned from as it was; with room, the clone holds the cause.
    /// Turned red by a clone that takes its block through an entry whose refusal ends the
    /// program (the test binary aborts), or one that answers the refusal and leaves `dst` as the
    /// caller wrote it.
    #[test]
    fn a_full_heap_refuses_an_events_clone_and_leaves_dst_null() {
        let mut seen = delivered(
            EventShape::WithCause,
            erase_zext_link_call(Some(on_event)),
            vec![ConnEvent::Link(
                link_event(Z_SAMPLE_KIND_PUT),
                LinkCause::new(LinkCauseKind::Timeout, 110),
            )],
        );
        let kept = &mut seen.kept[0];
        let mut refused_copy = zext_owned_link_event_with_cause_t {
            _handle: NonNull::<c_void>::dangling().as_ptr(),
        };
        let mut copy = zext_owned_link_event_with_cause_t {
            _handle: core::ptr::null_mut(),
        };
        // SAFETY: every pointer is a live value of this frame; each event is dropped once.
        unsafe {
            let event = zext_link_event_with_cause_loan(kept);
            assert_eq!(
                crate::test_heap::refused(|| zext_link_event_with_cause_clone(
                    &mut refused_copy,
                    event
                )),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(
                refused_copy._handle.is_null(),
                "a refused clone leaves dst null"
            );
            assert_eq!(
                cause_of(event),
                zext_link_cause_t::of(LinkCause::new(LinkCauseKind::Timeout, 110))
            );
            assert_eq!(zext_link_event_with_cause_clone(&mut copy, event), Z_OK);
            assert_eq!(
                cause_of(zext_link_event_with_cause_loan(&copy)),
                zext_link_cause_t::of(LinkCause::new(LinkCauseKind::Timeout, 110))
            );
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(&mut copy));
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(kept));
        }
    }
}

/// Where a hub's row stands with the listener made in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// No listener: the row is free, and its listener's storage holds none.
    Free,
    /// A listener the hub tells, of `plane`, named `id`.
    Told { id: u64, plane: ListenerPlane },
    /// Taken off the hub, its closure being let go of by the thread that took it, which marks it
    /// [`Self::Left`] once that is done.
    Leaving,
    /// Taken off the hub and its closure let go of: the listener is ended where it lies as the
    /// last call that reached it returns.
    Left,
}

/// A row of a hub's listeners: where it stands, the number of the first change of the faces its
/// listener is told, and the calls of its listener made out of the hub's lock that have not
/// returned. The listener itself lies in the hub's storage of the row ([`Connectivity::kept`]).
struct ListenerRow {
    standing: Standing,
    /// The number the engine started the listener at (`wz_capi_port::SessionApi::begin_face_history`): the
    /// changes numbered below it were taken out before the listener was registered, so its
    /// history holds what they did and it is told none of them.
    since: u64,
    calls: usize,
}

impl ListenerRow {
    const FREE: Self = Self {
        standing: Standing::Free,
        since: 0,
        calls: 0,
    };

    /// Whether the row holds a listener of `plane` the hub tells.
    fn tells(&self, plane: ListenerPlane) -> bool {
        matches!(self.standing, Standing::Told { plane: of, .. } if of == plane)
    }
}

/// The storage of a hub's rows: one for each listener the build's limits of the two planes admit
/// together. A session makes as many of them as its own limits admit (`Table::write_in`).
const ROWS: usize = wz_session_core::caps::MAX_TRANSPORT_EVENTS_LISTENERS
    + wz_session_core::caps::MAX_LINK_EVENTS_LISTENERS;

type ListenerRows = PlacedRows<ListenerRow, ROWS>;

/// A hub's listeners: one table of rows, each naming the plane of the listener that holds it, the
/// most listeners of each plane its session holds, and the id the next listener of either plane is
/// given.
struct Table {
    rows: ListenerRows,
    /// The session's `MAX_TRANSPORT_EVENTS_LISTENERS`, as its limits state it, at most the
    /// build's.
    transports: Quota,
    /// The session's `MAX_LINK_EVENTS_LISTENERS`, as its limits state it, at most the build's.
    links: Quota,
    last_id: u64,
}

impl Table {
    /// The table of a session that holds at most `transports` transport listeners and `links`
    /// link listeners, made in `place` and lent back: a row made for each, as many as the build's
    /// storage holds, and no listener.
    fn write_in(
        place: &mut core::mem::MaybeUninit<Self>,
        transports: Quota,
        links: Quota,
    ) -> &mut Self {
        let at = place.as_mut_ptr();
        // SAFETY: `at` is valid for writes of a table, borrowed through `place`; each field is
        // written once through a pointer to it, the rows whole once `init_at` has made them, so the
        // table is whole when it is lent back.
        let table = unsafe {
            ListenerRows::init_at(NonNull::new_unchecked(addr_of_mut!((*at).rows)));
            addr_of_mut!((*at).transports).write(transports);
            addr_of_mut!((*at).links).write(links);
            addr_of_mut!((*at).last_id).write(0);
            place.assume_init_mut()
        };
        let rows = rows_of(transports).saturating_add(rows_of(links));
        table.rows.make_with(rows, |_| ListenerRow::FREE);
        table
    }

    /// The most listeners of `plane` the session holds.
    fn limit(&self, plane: ListenerPlane) -> Quota {
        match plane {
            ListenerPlane::Transports => self.transports,
            ListenerPlane::Links => self.links,
        }
    }

    /// How many listeners of `plane` the hub tells.
    fn told(&self, plane: ListenerPlane) -> usize {
        self.rows.iter().filter(|row| row.tells(plane)).count()
    }

    /// The index of a free row, while the listeners of `plane` are below its limit.
    fn free_row(&self, plane: ListenerPlane) -> Option<usize> {
        if !self.limit(plane).admits(self.told(plane).saturating_add(1)) {
            return None;
        }
        self.rows
            .iter()
            .position(|row| row.standing == Standing::Free)
    }
}

/// The rows a plane of `quota` listeners takes: as many as the quota, or every row where it states
/// no bound.
fn rows_of(quota: Quota) -> usize {
    quota.most().unwrap_or(usize::MAX)
}

/// The storage of the listener of one row of a hub: written as the row is taken, read by the
/// calls the row counts, and ended where it lies as the row goes free, each under the hub's lock
/// or while the row counts the reader.
struct KeptListener(UnsafeCell<MaybeUninit<Listener>>);

// SAFETY: a row's listener is written and ended only under the hub's lock with no call of it
// counted, and is otherwise reached only through `&`, its delivery behind its own lock.
unsafe impl Sync for KeptListener {}

/// A call of the listener of a row of a hub, made out of the hub's lock: the row counts it, so
/// its listener stands until it is dropped, which ends the listener if its row was taken off the
/// hub meanwhile.
struct Call<'h> {
    hub: &'h Connectivity,
    at: usize,
}

impl Call<'_> {
    /// The listener called.
    fn listener(&self) -> &Listener {
        // SAFETY: the row counts this call, so its listener is whole and is not ended until the
        // call is dropped.
        unsafe { &*self.hub.kept(self.at) }
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.hub.let_go(self.at, LetGo::Returned);
    }
}

/// Why the row of a listener is let go of ([`Connectivity::let_go`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LetGo {
    /// A call of the listener out of the hub's lock returned.
    Returned,
    /// The listener, taken off the hub, had its closure let go of.
    Retired,
}

/// The event of `plane` that tells `row` came (`PUT`) or left, as `kind` says: its face's
/// transport, or its link, its ends written from the row and `texts`. `None` for a link whose
/// ends the heap has no room for, which is not told, as pico tells no link it could not fill
/// (`vendor/zenoh-pico/src/api/connectivity.c` @
/// `if (_z_connectivity_link_fill(&link_event.link, peer, mtu, is_streamed, is_reliable) == _Z_RES_OK) {`).
// Out of line: the transport's and the link's events each inlined the event's making.
#[inline(never)]
fn event_of_row(
    plane: ListenerPlane,
    kind: z_sample_kind_t,
    row: &FaceLinkRow,
    texts: &LinkTexts,
) -> Option<ConnEvent> {
    Some(match plane {
        ListenerPlane::Transports => ConnEvent::Transport(z_loaned_transport_event_t {
            kind,
            transport: transport_of_row(row),
        }),
        ListenerPlane::Links => ConnEvent::Link(
            z_loaned_link_event_t {
                kind,
                link: link_of_row(row, texts).ok()?,
            },
            // A link that left tells why; one that came tells nothing.
            if kind == Z_SAMPLE_KIND_DELETE {
                row.cause
            } else {
                wz_session_core::link::LinkCause::UNSTATED
            },
        ),
    })
}

/// The transport and link listeners of ONE session, and the watcher that feeds them; see the
/// module doc for why there is one.
pub(crate) struct Connectivity {
    listeners: Mutex<Table>,
    /// The listener of each row of the table, by the row's index.
    kept: [KeptListener; ROWS],
}

impl Connectivity {
    /// A session's hub with no listener, kept by `engine` for its life
    /// (`wz_capi_port::SessionApi::keep_abi_value`), with its locks made where it lies: one holder and no
    /// count, every reach of it borrowing it through an engine it holds, and of each plane as many
    /// listeners as `limits`, the session's, state. `None` when the engine keeps no such value, or
    /// keeps one already.
    pub(crate) fn keep_in<'e>(
        engine: &'e crate::session::EngineHold,
        limits: &SessionLimits,
    ) -> Option<&'e Self> {
        // SAFETY: the hub is made whole at the place below before this returns, and `drop_hub`
        // drops it where it lies.
        let place = unsafe {
            wz_capi_port::SessionApi::keep_abi_value(
                crate::session::EngineHold::as_ref(engine),
                core::alloc::Layout::new::<Self>(),
                drop_hub,
            )
        }?
        .cast::<Self>();
        // SAFETY: the place is the engine's, valid and aligned for one hub, holding none, never
        // moved while the engine stands.
        unsafe { Self::init_at(place, limits) };
        // SAFETY: made just above; it stands while the engine `engine` holds does.
        Some(unsafe { place.as_ref() })
    }

    /// A hub with no listener made at `at`, its lock made where it stays, holding of each plane
    /// as many listeners as `limits` state.
    ///
    /// # Safety
    /// `at` is valid for writes of a hub and aligned for it, holds none, and is not moved while
    /// the hub stands.
    unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits) {
        let at = at.as_ptr();
        // The rows are sized by the build's listeners of each plane, so a plane holds no more than
        // those, which a session whose limits a heap build leaves unbounded would pass.
        let (transports, links) = (
            limits
                .max_transport_events_listeners()
                .tighter(Quota::at_most(
                    wz_session_core::caps::MAX_TRANSPORT_EVENTS_LISTENERS,
                )),
            limits.max_link_events_listeners().tighter(Quota::at_most(
                wz_session_core::caps::MAX_LINK_EVENTS_LISTENERS,
            )),
        );
        // SAFETY: the caller's: the lock is made once through a pointer to it, not null as it is
        // inside the place, and its table is made where it stays.
        unsafe {
            mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).listeners)),
                |table| Table::write_in(table, transports, links),
            );
        }
        // The storage of the rows' listeners holds none until a row is taken (`Self::admit`).
    }

    /// The hub `engine` keeps for this ABI ([`Self::keep_in`]), borrowed while it is held.
    pub(crate) fn of(engine: &crate::session::EngineHold) -> Option<&Self> {
        let at = wz_capi_port::SessionApi::abi_value(crate::session::EngineHold::as_ref(engine))?;
        // SAFETY: the one value this ABI keeps in its sessions' engines is their hub (`keep_in`),
        // which stands while the engine `engine` holds does.
        Some(unsafe { at.cast::<Self>().as_ref() })
    }

    /// Where the listener of the row at `at` lies.
    fn kept(&self, at: usize) -> *mut Listener {
        self.kept[at].0.get().cast::<Listener>()
    }

    /// The listener of `plane` owed change `change` of the first row from `at` on that holds
    /// one, counted as called in its row, with `at` moved past its row; `None` past the last row.
    /// A listener started past the change (`ListenerRow::since`) is not owed it: its history held
    /// what it did. The table's lock is let go of before this returns, so a call made with the
    /// listener does not wait on it.
    fn next_listener(&self, plane: ListenerPlane, change: u64, at: &mut usize) -> Option<Call<'_>> {
        let mut table = lock(&self.listeners);
        while let Some(row) = table.rows.get_mut(*at) {
            let here = *at;
            *at = here.saturating_add(1);
            if row.tells(plane) && row.since <= change {
                row.calls = row.calls.saturating_add(1);
                return Some(Call {
                    hub: self,
                    at: here,
                });
            }
        }
        None
    }

    /// The row at `at` let go of as `why` says: a call of its listener returned, or its listener,
    /// taken off the hub, had its closure let go of and is marked left. The last of the two, once
    /// no call reaches the listener, ends it where it lies and frees the row.
    // Out of line: a call's return and an undeclaration end a listener by this one body.
    #[inline(never)]
    fn let_go(&self, at: usize, why: LetGo) {
        let mut table = lock(&self.listeners);
        let Some(row) = table.rows.get_mut(at) else {
            return;
        };
        match why {
            LetGo::Returned => row.calls = row.calls.saturating_sub(1),
            LetGo::Retired => row.standing = Standing::Left,
        }
        if row.calls == 0 && row.standing == Standing::Left {
            row.standing = Standing::Free;
            // SAFETY: the row was the listener's, which no call reaches now and none can reach
            // again while the lock held here is held.
            unsafe { end_listener(self.kept(at)) };
        }
    }

    /// The row of listener `id` among those the hub tells, or of any of them for `None`, marked
    /// leaving; `None` when it names none.
    // Out of line: an undeclaration and the end of the session take a row by this one body.
    #[inline(never)]
    fn take(&self, id: Option<u64>) -> Option<usize> {
        let mut table = lock(&self.listeners);
        let at = table.rows.iter().position(|row| {
            matches!(row.standing, Standing::Told { id: of, .. } if id.is_none_or(|want| want == of))
        })?;
        table.rows[at].standing = Standing::Leaving;
        Some(at)
    }

    /// Let go of the listener of the row at `at`, which [`Self::take`] marked leaving: its
    /// closure, once no call is running it, and then the listener itself, at once when no call
    /// reaches it or as the last returns.
    fn retire(&self, at: usize) {
        // A closure's `drop(context)` may reach the session, whose lock is then taken again.
        debug_assert!(
            !wz_platform::sync::SessionHeld::any_here(),
            "a connectivity listener is let go of under a session's lock"
        );
        // SAFETY: a leaving row's listener is ended only once this marks it left below.
        unsafe { &*self.kept(at) }.delivery.retire();
        self.let_go(at, LetGo::Retired);
    }

    /// Make the listener of `plane` delivering to `closure` in `shape`, filtered to `filter`, in a
    /// free row, owed the changes numbered `since` and past: its id, and a call of it counted in
    /// its row, which keeps it standing for its history. The closure back when every row of the
    /// plane is held: called in the engine's span that starts the listener, this lets nothing go,
    /// as a closure's `drop(context)` may reach the session.
    fn admit(
        &self,
        plane: ListenerPlane,
        shape: EventShape,
        filter: Option<([u8; 16], bool)>,
        closure: CClosure<EventCall>,
        since: u64,
    ) -> Result<(u64, Call<'_>), CClosure<EventCall>> {
        let mut table = lock(&self.listeners);
        let Some(at) = table.free_row(plane) else {
            return Err(closure);
        };
        // SAFETY: a free row's storage holds no listener and nothing reaches it; the door erased a
        // callback of `plane`.
        unsafe {
            Listener::write_in(
                NonNull::new_unchecked(self.kept(at)),
                plane,
                shape,
                filter,
                closure,
            );
        }
        let id = table.last_id.wrapping_add(1);
        table.last_id = id;
        table.rows[at] = ListenerRow {
            standing: Standing::Told { id, plane },
            since,
            calls: 1,
        };
        Ok((id, Call { hub: self, at }))
    }

    /// A row of a face that arrived or left: tell every listener, in pico's order.
    ///
    /// Arrival is the transport, at the face's first row, then each link; departure is each
    /// link, then the transport, at the face's last row. A face with no link is told by one row,
    /// which is its transport alone.
    pub(crate) fn on_face_row(&self, kind: FaceEventKind, told: &NumberedRow) {
        let row = &told.row;
        let has_link = row.links > 0;
        match kind {
            FaceEventKind::Up => {
                if row.link == 0 {
                    self.fan(ListenerPlane::Transports, Z_SAMPLE_KIND_PUT, told);
                }
                if has_link {
                    self.fan(ListenerPlane::Links, Z_SAMPLE_KIND_PUT, told);
                }
            }
            FaceEventKind::Down => {
                if has_link {
                    self.fan(ListenerPlane::Links, Z_SAMPLE_KIND_DELETE, told);
                }
                if row.is_last_of_face() {
                    self.fan(ListenerPlane::Transports, Z_SAMPLE_KIND_DELETE, told);
                }
            }
        }
    }

    /// Tell each listener of `plane` owed the change `told` is of that its row came or left, as
    /// `kind` says: a transport listener its face's transport, a link listener its link when it is
    /// filtered to none or to its transport.
    fn fan(&self, plane: ListenerPlane, kind: z_sample_kind_t, told: &NumberedRow) {
        let row = &told.row;
        let mut at = 0;
        while let Some(call) = self.next_listener(plane, told.at, &mut at) {
            let listener = call.listener();
            if listener.wants(row) {
                if let Some(event) = event_of_row(plane, kind, row, &told.texts) {
                    listener.delivery.call(event);
                }
            }
        }
    }

    /// Declare a listener of `plane` on the hub of `engine`'s session, telling it the faces as
    /// they were announced first when `history` is set; `filter` narrows a link listener to one
    /// transport. Its id, which its handle's release takes off the hub ([`release_listener`]).
    /// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when every row of the plane is held (the session's
    /// `MAX_TRANSPORT_EVENTS_LISTENERS` or `MAX_LINK_EVENTS_LISTENERS`); the closure is let go of
    /// then, which runs its `drop(context)`.
    ///
    /// The listener is put in the hub in the engine's span in which no change is taken out
    /// (`wz_capi_port::SessionApi::begin_face_history`), starting at the number the engine answers there:
    /// it is told each change numbered at it and past, and its history is the faces as the
    /// changes below it left them, so no change is missed or told twice. Until the history ends
    /// the engine hands nothing out, so the faces read stay one state while each row is told with
    /// no lock of the engine held. A listener without a history is started the same way, so it is
    /// owed exactly the changes taken after it.
    fn declare(
        hub: &Self,
        engine: &crate::session::EngineHold,
        plane: ListenerPlane,
        shape: EventShape,
        history: bool,
        filter: Option<([u8; 16], bool)>,
        closure: CClosure<EventCall>,
    ) -> Result<u64, ZResult> {
        let engine = crate::session::EngineHold::as_ref(engine);
        let mut closure = Some(closure);
        let mut admitted = None;
        wz_capi_port::SessionApi::begin_face_history(engine, &mut |since: u64| {
            admitted = closure
                .take()
                .map(|closure| hub.admit(plane, shape, filter, closure, since));
        });
        if let Some(Ok((_, call))) = admitted.as_ref().filter(|_| history) {
            let listener = call.listener();
            let mut at = 0;
            while let Some((row, texts)) =
                wz_capi_port::SessionApi::announced_face_link_at(engine, at)
            {
                // No engine holds a row at `usize::MAX`, so the walk ends there.
                at = at.saturating_add(1);
                if listener.hears(&row) {
                    if let Some(event) = event_of_row(plane, Z_SAMPLE_KIND_PUT, &row, &texts) {
                        listener.delivery.call(event);
                    }
                }
            }
        }
        wz_capi_port::SessionApi::end_face_history(engine);
        // A closure no row took is let go of here, past the engine's span.
        match admitted {
            Some(Ok((id, _))) => Ok(id),
            _ => Err(Z_ERR_SYSTEM_OUT_OF_MEMORY),
        }
    }

    /// Take listener `id`, of either plane, off the hub and let go of it; nothing when no listener
    /// has that id.
    fn undeclare(&self, id: u64) {
        if let Some(at) = self.take(Some(id)) {
            self.retire(at);
        }
    }

    /// Let go of every listener, which releases their C contexts.
    pub(crate) fn shutdown(&self) {
        while let Some(at) = self.take(None) {
            self.retire(at);
        }
    }
}

// The listeners left in the hub's rows as its engine goes, a background listener's of a session
// never closed among them, are ended where they lie, which lets their closures go.
impl Drop for Connectivity {
    fn drop(&mut self) {
        let Self { listeners, kept } = self;
        for (row, kept) in listeners.get_mut().rows.iter().zip(kept.iter()) {
            if row.standing != Standing::Free {
                // SAFETY: a row not free holds its listener, which nothing reaches as the hub goes.
                unsafe { end_listener(kept.0.get().cast::<Listener>()) };
            }
        }
    }
}

/// The listener at `kept` ended where it lies: its delivery's drop, which lets go of a closure
/// still in its gate, and then the gate's lock's.
///
/// # Safety
/// `kept` holds a whole listener, ended once, here, which nothing reaches after.
// Out of line: a row's last let-go and the hub's own end each end a listener by this one body.
#[inline(never)]
unsafe fn end_listener(kept: *mut Listener) {
    // SAFETY: the caller's.
    unsafe { core::ptr::drop_in_place(kept) };
}

/// The hub an engine kept ([`Connectivity::keep_in`]) dropped where it lies, as the engine goes.
///
/// # Safety
/// `place` holds a hub `keep_in` made, dropped once, here, which nothing reaches after.
unsafe fn drop_hub(place: NonNull<u8>) {
    // SAFETY: the caller's.
    unsafe { core::ptr::drop_in_place(place.cast::<Connectivity>().as_ptr()) };
}

// ===========================================================================
// closures
// ===========================================================================

/// Generates one pico closure family — `z_owned_closure_<x>_t` and its loaned
/// and moved forms, the constructor, and the eight functions around them.
///
/// pico defines all four connectivity families with ONE macro
/// (`_Z_OWNED_FUNCTIONS_CLOSURE_IMPL`), and the layout is the ABI: `z_closure`
/// in C11 is a macro that writes `{ context, call, drop }` straight into the
/// struct, so a family that differed from its siblings would be a silent memory
/// corruption and not a link error. One definition here for the same reason.
macro_rules! closure_family {
    (
        arg: $arg:ty,
        owned: $owned:ident, loaned: $loaned:ident, moved: $moved:ident,
        ctor: $ctor:ident, call: $call:ident, drop: $drop:ident, loan: $loan:ident,
        mv: $mv:ident, take: $take:ident, check: $check:ident, null: $null:ident $(,)?
    ) => {
        /// Owned closure (24 B measured): `{ context, call, drop }`.
        #[repr(C)]
        pub struct $owned {
            pub(crate) context: *mut c_void,
            pub(crate) call: Callback<$arg>,
            pub(crate) drop: z_closure_drop_callback_t,
        }

        /// Loaned closure, same layout.
        #[repr(C)]
        pub struct $loaned {
            pub(crate) context: *mut c_void,
            pub(crate) call: Callback<$arg>,
            pub(crate) drop: z_closure_drop_callback_t,
        }

        /// Moved closure.
        #[repr(C)]
        pub struct $moved {
            pub(crate) _this: $owned,
        }

        impl $owned {
            fn null_value() -> Self {
                Self {
                    context: core::ptr::null_mut(),
                    call: None,
                    drop: None,
                }
            }
        }

        $crate::abi::impl_closure_doors!(
            $owned,
            $loaned,
            $moved,
            Callback<$arg>,
            *mut $arg,
            $ctor,
            $call,
            $null,
            $check,
            $loan,
            $mv
        );

        /// Release a closure: run its `drop(context)` once and null it.
        #[no_mangle]
        pub unsafe extern "C" fn $drop(closure: *mut $moved) {
            let _ = $crate::abi::closure_drop(closure.cast());
        }

        /// Take a moved closure, nulling the source so its `drop` runs once.
        #[no_mangle]
        pub unsafe extern "C" fn $take(closure: *mut $owned, src: *mut $moved) {
            $crate::abi::obj_move(closure.cast(), src.cast(), &$crate::abi::CLOSURE);
        }
    };
}

closure_family! {
    arg: z_loaned_transport_t,
    owned: z_owned_closure_transport_t, loaned: z_loaned_closure_transport_t,
    moved: z_moved_closure_transport_t,
    ctor: z_closure_transport, call: z_closure_transport_call,
    drop: z_closure_transport_drop, loan: z_closure_transport_loan,
    mv: z_closure_transport_move, take: z_closure_transport_take,
    check: z_internal_closure_transport_check, null: z_internal_closure_transport_null,
}

closure_family! {
    arg: z_loaned_link_t,
    owned: z_owned_closure_link_t, loaned: z_loaned_closure_link_t,
    moved: z_moved_closure_link_t,
    ctor: z_closure_link, call: z_closure_link_call,
    drop: z_closure_link_drop, loan: z_closure_link_loan,
    mv: z_closure_link_move, take: z_closure_link_take,
    check: z_internal_closure_link_check, null: z_internal_closure_link_null,
}

closure_family! {
    arg: z_loaned_transport_event_t,
    owned: z_owned_closure_transport_event_t, loaned: z_loaned_closure_transport_event_t,
    moved: z_moved_closure_transport_event_t,
    ctor: z_closure_transport_event, call: z_closure_transport_event_call,
    drop: z_closure_transport_event_drop, loan: z_closure_transport_event_loan,
    mv: z_closure_transport_event_move, take: z_closure_transport_event_take,
    check: z_internal_closure_transport_event_check,
    null: z_internal_closure_transport_event_null,
}

closure_family! {
    arg: z_loaned_link_event_t,
    owned: z_owned_closure_link_event_t, loaned: z_loaned_closure_link_event_t,
    moved: z_moved_closure_link_event_t,
    ctor: z_closure_link_event, call: z_closure_link_event_call,
    drop: z_closure_link_event_drop, loan: z_closure_link_event_loan,
    mv: z_closure_link_event_move, take: z_closure_link_event_take,
    check: z_internal_closure_link_event_check,
    null: z_internal_closure_link_event_null,
}

/// Adopt a moved closure's parts and null the source: from here the returned
/// value owns the `drop(context)`.
///
/// # Safety
/// `callback` must be valid; `read` must project its fields.
unsafe fn adopt<T, O>(
    callback: *mut T,
    read: impl FnOnce(&mut T) -> (*mut c_void, Callback<O>, z_closure_drop_callback_t),
    clear: impl FnOnce(&mut T),
) -> CClosure<Callback<O>> {
    let (context, call, drop) = read(&mut *callback);
    clear(&mut *callback);
    CClosure::uncounted(context, call, drop)
}

// ===========================================================================
// the value families
// ===========================================================================

/// What the bodies the four value families share read of one value type. Every value's null is
/// all zero bits (`every_value_null_is_all_zero_bits`), so the types differ in their size, where
/// the peer's zid lies, and where a link's two texts lie, and in nothing the doors do: each export
/// is a call into one body with its type's facts, where each type had a copy of every body.
struct ValueFacts {
    /// The bytes of the value.
    size: u16,
    /// Where the peer's zid lies in the value.
    zid_at: u16,
    /// Where the link's `src` lies in the value, its `dst` right after it; `None` for a value
    /// that owns no text.
    texts_at: Option<u16>,
}

impl ValueFacts {
    /// The facts of a value of `size` bytes whose zid lies at `zid_at` and whose link's texts, if
    /// it holds a link, lie from `texts_at`. A value larger than a `u16` counts does not compile,
    /// because the facts are a static's value.
    const fn of(size: usize, zid_at: usize, texts_at: Option<usize>) -> Self {
        assert!(size <= u16::MAX as usize, "a value's size fits its facts");
        assert!(
            matches!(
                zid_at.checked_add(core::mem::size_of::<z_id_t>()),
                Some(end) if end <= size
            ),
            "the zid lies within the value"
        );
        let texts_at = match texts_at {
            Some(at) => {
                let texts_end = match LINK_TEXTS.checked_mul(core::mem::size_of::<ConnText>()) {
                    Some(len) => at.checked_add(len),
                    None => None,
                };
                assert!(
                    matches!(texts_end, Some(end) if end <= size),
                    "the texts lie within the value"
                );
                Some(at as u16)
            }
            None => None,
        };
        Self {
            size: size as u16,
            zid_at: zid_at as u16,
            texts_at,
        }
    }
}

/// How many texts a link owns: its `src` and its `dst`, one right after the other.
const LINK_TEXTS: usize = 2;

/// Where a field `inner` bytes into a part that lies `outer` bytes into a value lies in the
/// value. Its callers are statics' and consts' values, so an overflow is a build that does not
/// compile, as the facts' own bounds are.
const fn nested_at(outer: usize, inner: usize) -> usize {
    let at = outer.checked_add(inner);
    assert!(at.is_some(), "a nested field's offset fits a usize");
    // The assert has refused the overflow, so this arm is never taken.
    match at {
        Some(at) => at,
        None => usize::MAX,
    }
}

const _: () = assert!(
    core::mem::offset_of!(z_loaned_link_t, dst)
        == nested_at(
            core::mem::offset_of!(z_loaned_link_t, src),
            core::mem::size_of::<ConnText>()
        ),
    "a link's dst lies right after its src"
);

static TRANSPORT: ValueFacts = ValueFacts::of(
    core::mem::size_of::<z_loaned_transport_t>(),
    core::mem::offset_of!(z_loaned_transport_t, zid),
    None,
);

static LINK: ValueFacts = ValueFacts::of(
    core::mem::size_of::<z_loaned_link_t>(),
    core::mem::offset_of!(z_loaned_link_t, zid),
    Some(core::mem::offset_of!(z_loaned_link_t, src)),
);

static TRANSPORT_EVENT: ValueFacts = ValueFacts::of(
    core::mem::size_of::<z_loaned_transport_event_t>(),
    nested_at(
        core::mem::offset_of!(z_loaned_transport_event_t, transport),
        core::mem::offset_of!(z_loaned_transport_t, zid),
    ),
    None,
);

static LINK_EVENT: ValueFacts = ValueFacts::of(
    core::mem::size_of::<z_loaned_link_event_t>(),
    nested_at(
        core::mem::offset_of!(z_loaned_link_event_t, link),
        core::mem::offset_of!(z_loaned_link_t, zid),
    ),
    Some(nested_at(
        core::mem::offset_of!(z_loaned_link_event_t, link),
        core::mem::offset_of!(z_loaned_link_t, src),
    )),
);

// The bodies take the facts last: an export's own arguments then stay in the registers they
// arrived in, and the export is the facts' address and a jump.

/// Null the value at `obj` (pico `z_internal_*_null`); a null pointer is left alone.
///
/// # Safety
/// `obj` is null or points at a value of the type `facts` describes.
#[inline(never)]
unsafe fn value_null(obj: *mut u8, facts: &ValueFacts) {
    if !obj.is_null() {
        core::ptr::write_bytes(obj, 0, usize::from(facts.size));
    }
}

/// Whether the value at `obj` holds a peer (pico `z_internal_*_check`): its zid is set.
///
/// # Safety
/// `obj` is null or points at a value of the type `facts` describes.
#[inline(never)]
unsafe fn value_check(obj: *const u8, facts: &ValueFacts) -> bool {
    !obj.is_null() && zid_is_set(&*obj.add(usize::from(facts.zid_at)).cast::<z_id_t>())
}

/// Move the value at `src` into `obj` and leave `src` null (pico `z_*_take` and
/// `z_*_take_from_loaned`). What `obj` held is not released, as pico's take does not; either
/// pointer null takes nothing and answers `Z_ERR_NULL`.
///
/// # Safety
/// Each pointer is null or points at a value of the type `facts` describes.
#[inline(never)]
unsafe fn value_take(obj: *mut u8, src: *mut u8, facts: &ValueFacts) -> ZResult {
    if obj.is_null() || src.is_null() {
        return Z_ERR_NULL;
    }
    crate::abi::take_block(obj, src, usize::from(facts.size));
    Z_OK
}

/// Copy the value at `src` into `obj`, a link's texts into blocks of their own (pico
/// `z_*_clone`); either pointer null copies nothing and answers `Z_ERR_NULL`. A text the heap
/// has no room for answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and leaves `obj` null, holding no
/// text, where pico's copy keeps neither text (`vendor/zenoh-pico/src/api/api.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_string_copy(&dst->_dst, &src->_dst), _z_string_clear(&dst->_src));`).
///
/// # Safety
/// `src` is null or points at a live value of the type `facts` describes, and `obj` is null or
/// points at writable room for one, whose old contents are not released.
#[inline(never)]
unsafe fn value_clone(obj: *mut u8, src: *const u8, facts: &ValueFacts) -> ZResult {
    if obj.is_null() || src.is_null() {
        return Z_ERR_NULL;
    }
    core::ptr::copy(src, obj, usize::from(facts.size));
    if let Some(at) = facts.texts_at {
        // The bitwise copy shares the source's texts; each is replaced by a copy of its own,
        // and `ConnText` has no drop, so the shared one is not let go.
        let texts = obj.add(usize::from(at)).cast::<ConnText>();
        for k in 0..LINK_TEXTS {
            let text = texts.add(k);
            match (*text).duplicate() {
                Ok(copy) => text.write(copy),
                Err(no_room) => {
                    // The texts before this one are the copy's own; this one and those after it
                    // still name the source's, which are not the copy's to let go.
                    for made in 0..k {
                        (*texts.add(made)).release();
                    }
                    core::ptr::write_bytes(obj, 0, usize::from(facts.size));
                    return no_room.code();
                }
            }
        }
    }
    Z_OK
}

/// Release what the value at `obj` owns, a link's texts, and leave it null (pico `z_*_drop`);
/// a null pointer is left alone.
///
/// # Safety
/// `obj` is null or points at a value of the type `facts` describes, of which no bitwise copy
/// is still in use.
#[inline(never)]
unsafe fn value_drop(obj: *mut u8, facts: &ValueFacts) {
    if obj.is_null() {
        return;
    }
    if let Some(at) = facts.texts_at {
        let texts = obj.add(usize::from(at)).cast::<ConnText>();
        for k in 0..LINK_TEXTS {
            (*texts.add(k)).release();
        }
    }
    core::ptr::write_bytes(obj, 0, usize::from(facts.size));
}

/// Generates the nine exports pico's `_Z_OWNED_FUNCTIONS_VALUE_IMPL` makes for a
/// value type, each a call into the body every value type shares, with `$facts`.
macro_rules! value_family {
    (
        owned: $owned:ident, loaned: $loaned:ident, moved: $moved:ident,
        facts: $facts:ident,
        null: $null:ident, check: $check:ident, loan: $loan:ident, loan_mut: $loan_mut:ident,
        mv: $mv:ident, take: $take:ident, take_from_loaned: $tfl:ident,
        clone: $clone:ident, drop: $drop:ident $(,)?
    ) => {
        /// Null an owned value.
        #[no_mangle]
        pub unsafe extern "C" fn $null(obj: *mut $owned) {
            value_null(obj.cast(), &$facts);
        }

        /// Whether an owned value holds a peer.
        #[no_mangle]
        pub unsafe extern "C" fn $check(obj: *const $owned) -> bool {
            value_check(obj.cast(), &$facts)
        }

        // The owned value is its loaned value at offset 0, so a loan is the owned pointer
        // itself, as zenoh-pico's `&obj->_val` is: nothing is read through it, so a null
        // needs no test and comes back null.
        const _: () = assert!(core::mem::offset_of!($owned, _val) == 0);

        /// Borrow an owned value — the value itself.
        #[no_mangle]
        pub unsafe extern "C" fn $loan(obj: *const $owned) -> *const $loaned {
            obj.cast()
        }

        /// Borrow an owned value mutably.
        #[no_mangle]
        pub unsafe extern "C" fn $loan_mut(obj: *mut $owned) -> *mut $loaned {
            obj.cast()
        }

        /// Move-cast an owned value.
        #[no_mangle]
        pub unsafe extern "C" fn $mv(obj: *mut $owned) -> *mut $moved {
            obj as *mut $moved
        }

        /// Take a moved value, nulling the source.
        #[no_mangle]
        pub unsafe extern "C" fn $take(obj: *mut $owned, src: *mut $moved) {
            let _ = value_take(obj.cast(), src.cast(), &$facts);
        }

        /// Move a loaned value into an owned one, nulling the source.
        #[no_mangle]
        pub unsafe extern "C" fn $tfl(obj: *mut $owned, src: *mut $loaned) -> ZResult {
            value_take(obj.cast(), src.cast(), &$facts)
        }

        /// Copy a loaned value into an owned one.
        #[no_mangle]
        pub unsafe extern "C" fn $clone(obj: *mut $owned, src: *const $loaned) -> ZResult {
            value_clone(obj.cast(), src.cast(), &$facts)
        }

        /// Release a moved value.
        #[no_mangle]
        pub unsafe extern "C" fn $drop(obj: *mut $moved) {
            value_drop(obj.cast(), &$facts);
        }
    };
}

// pico's loaned type IS the value, so each loaned name below is an alias.
value_family! {
    owned: z_owned_transport_t, loaned: z_loaned_transport_t,
    moved: z_moved_transport_t, facts: TRANSPORT,
    null: z_internal_transport_null, check: z_internal_transport_check,
    loan: z_transport_loan, loan_mut: z_transport_loan_mut,
    mv: z_transport_move, take: z_transport_take, take_from_loaned: z_transport_take_from_loaned,
    clone: z_transport_clone, drop: z_transport_drop,
}

value_family! {
    owned: z_owned_link_t, loaned: z_loaned_link_t,
    moved: z_moved_link_t, facts: LINK,
    null: z_internal_link_null, check: z_internal_link_check,
    loan: z_link_loan, loan_mut: z_link_loan_mut,
    mv: z_link_move, take: z_link_take, take_from_loaned: z_link_take_from_loaned,
    clone: z_link_clone, drop: z_link_drop,
}

value_family! {
    owned: z_owned_transport_event_t,
    loaned: z_loaned_transport_event_t, moved: z_moved_transport_event_t, facts: TRANSPORT_EVENT,
    null: z_internal_transport_event_null, check: z_internal_transport_event_check,
    loan: z_transport_event_loan, loan_mut: z_transport_event_loan_mut,
    mv: z_transport_event_move, take: z_transport_event_take,
    take_from_loaned: z_transport_event_take_from_loaned,
    clone: z_transport_event_clone, drop: z_transport_event_drop,
}

value_family! {
    owned: z_owned_link_event_t,
    loaned: z_loaned_link_event_t, moved: z_moved_link_event_t, facts: LINK_EVENT,
    null: z_internal_link_event_null, check: z_internal_link_event_check,
    loan: z_link_event_loan, loan_mut: z_link_event_loan_mut,
    mv: z_link_event_move, take: z_link_event_take,
    take_from_loaned: z_link_event_take_from_loaned,
    clone: z_link_event_clone, drop: z_link_event_drop,
}

// ===========================================================================
// accessors
// ===========================================================================

/// The peer's zid (pico `z_transport_zid`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_zid(transport: *const z_loaned_transport_t) -> z_id_t {
    if transport.is_null() {
        return z_id_t::empty();
    }
    (*transport).zid
}

/// The peer's role as a `z_whatami_t` bitmask (pico `z_transport_whatami`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_whatami(
    transport: *const z_loaned_transport_t,
) -> z_whatami_t {
    if transport.is_null() {
        return 0;
    }
    (*transport).whatami
}

/// Whether QoS was negotiated (pico `z_transport_is_qos`; always `false`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_is_qos(transport: *const z_loaned_transport_t) -> bool {
    !transport.is_null() && (*transport).is_qos
}

/// Whether the transport is multicast (pico `z_transport_is_multicast`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_is_multicast(transport: *const z_loaned_transport_t) -> bool {
    !transport.is_null() && (*transport).is_multicast
}

/// Whether shared memory was negotiated (pico `z_transport_is_shm`; always
/// `false`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_is_shm(transport: *const z_loaned_transport_t) -> bool {
    !transport.is_null() && (*transport).is_shm
}

/// The peer's zid (pico `z_link_zid`).
#[no_mangle]
pub unsafe extern "C" fn z_link_zid(link: *const z_loaned_link_t) -> z_id_t {
    if link.is_null() {
        return z_id_t::empty();
    }
    (*link).zid
}

/// Copy a link string into an owned string; the null string stays null.
unsafe fn copy_text(text: &ConnText, out: *mut z_owned_string_t) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    *out = z_owned_string_t::null_value();
    if text.is_null() {
        return Z_OK;
    }
    store_owned_string(out, text.as_bytes())
}

/// This end's locator (pico `z_link_src`).
#[no_mangle]
pub unsafe extern "C" fn z_link_src(
    link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) -> ZResult {
    if link.is_null() {
        return Z_ERR_NULL;
    }
    copy_text(&(*link).src, str_out)
}

/// The peer end's locator (pico `z_link_dst`).
#[no_mangle]
pub unsafe extern "C" fn z_link_dst(
    link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) -> ZResult {
    if link.is_null() {
        return Z_ERR_NULL;
    }
    copy_text(&(*link).dst, str_out)
}

/// The link's MTU (pico `z_link_mtu`).
#[no_mangle]
pub unsafe extern "C" fn z_link_mtu(link: *const z_loaned_link_t) -> u16 {
    if link.is_null() {
        return 0;
    }
    (*link).mtu
}

/// Whether the link carries a byte stream (pico `z_link_is_streamed`).
#[no_mangle]
pub unsafe extern "C" fn z_link_is_streamed(link: *const z_loaned_link_t) -> bool {
    !link.is_null() && (*link).is_streamed
}

/// Whether the link delivers reliably (pico `z_link_is_reliable`).
#[no_mangle]
pub unsafe extern "C" fn z_link_is_reliable(link: *const z_loaned_link_t) -> bool {
    !link.is_null() && (*link).is_reliable
}

/// The link's multicast group (pico `z_link_group`): the null string, as pico's
/// stub answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_group(
    _link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) {
    if !str_out.is_null() {
        *str_out = z_owned_string_t::null_value();
    }
}

/// The link's authenticated identity (pico `z_link_auth_identifier`): the null
/// string, as pico's stub answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_auth_identifier(
    _link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) {
    if !str_out.is_null() {
        *str_out = z_owned_string_t::null_value();
    }
}

/// The network interfaces the link uses (pico `z_link_interfaces`): the null
/// array, as pico's stub answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_interfaces(
    _link: *const z_loaned_link_t,
    interfaces_out: *mut z_owned_string_array_t,
) {
    if !interfaces_out.is_null() {
        *interfaces_out = z_owned_string_array_t::null_value();
    }
}

/// The link's priority range (pico `z_link_priorities`): `false`, as pico's
/// stub answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_priorities(
    _link: *const z_loaned_link_t,
    _min_out: *mut u8,
    _max_out: *mut u8,
) -> bool {
    false
}

/// The link's reliability (pico `z_link_reliability`): `false`, as pico's stub
/// answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_reliability(
    _link: *const z_loaned_link_t,
    _reliability_out: *mut c_int,
) -> bool {
    false
}

/// The event's kind (pico `z_transport_event_kind`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_kind(
    event: *const z_loaned_transport_event_t,
) -> z_sample_kind_t {
    if event.is_null() {
        return Z_SAMPLE_KIND_PUT;
    }
    (*event).kind
}

/// The transport inside an event (pico `z_transport_event_transport`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_transport(
    event: *const z_loaned_transport_event_t,
) -> *const z_loaned_transport_t {
    if event.is_null() {
        return core::ptr::null();
    }
    &(*event).transport
}

/// The transport inside an event, mutably (pico
/// `z_transport_event_transport_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_transport_mut(
    event: *mut z_loaned_transport_event_t,
) -> *mut z_loaned_transport_t {
    if event.is_null() {
        return core::ptr::null_mut();
    }
    &mut (*event).transport
}

/// The event's kind (pico `z_link_event_kind`).
#[no_mangle]
pub unsafe extern "C" fn z_link_event_kind(event: *const z_loaned_link_event_t) -> z_sample_kind_t {
    if event.is_null() {
        return Z_SAMPLE_KIND_PUT;
    }
    (*event).kind
}

/// The link inside an event (pico `z_link_event_link`).
#[no_mangle]
pub unsafe extern "C" fn z_link_event_link(
    event: *const z_loaned_link_event_t,
) -> *const z_loaned_link_t {
    if event.is_null() {
        return core::ptr::null();
    }
    &(*event).link
}

/// The link inside an event, mutably (pico `z_link_event_link_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_link_event_link_mut(
    event: *mut z_loaned_link_event_t,
) -> *mut z_loaned_link_t {
    if event.is_null() {
        return core::ptr::null_mut();
    }
    &mut (*event).link
}

// ===========================================================================
// enumeration
// ===========================================================================

/// The hub of the session behind `zs`, if it is a live session this ABI opened.
unsafe fn hub_of<'a>(
    zs: *const z_loaned_session_t,
) -> Option<(&'a PicoSessionHandle, &'a Connectivity)> {
    let handle = session_handle(zs)?;
    Some((handle, Connectivity::of(engine_held(handle))?))
}

/// Call `closure` once per connected transport (pico `z_info_transports`).
///
/// The closure is consumed on every path, as pico's is.
#[no_mangle]
pub unsafe extern "C" fn z_info_transports(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_transport_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        let closure: CClosure<Callback<z_loaned_transport_t>> = adopt(
            callback,
            |c| (c._this.context, c._this.call, c._this.drop),
            |c| c._this = z_owned_closure_transport_t::null_value(),
        );
        let Some(handle) = session_handle(zs) else {
            return Z_ERR_NULL;
        };
        for (row, _) in rows(engine_ref(handle)).filter(|(row, _)| row.link == 0) {
            let mut transport = transport_of_row(&row);
            if let Some(call) = closure.call {
                call(&mut transport, closure.context.0);
            }
        }
        Z_OK
    })
}

/// Options of `z_info_links` (pico `z_info_links_options_t`, 8 B): the
/// transport to restrict the links to, which the call takes ownership of.
#[repr(C)]
pub struct z_info_links_options_t {
    pub transport: *mut z_moved_transport_t,
}

/// The defaults [`z_info_links_options_default`] writes: every transport's links.
static INFO_LINKS_DEFAULTS: Defaults = Defaults::of::<z_info_links_options_t>(&[]);

/// Default `z_info_links` options (pico `z_info_links_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_info_links_options_default(options: *mut z_info_links_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &INFO_LINKS_DEFAULTS) };
}

/// Take the transport filter out of an options' moved transport, releasing the
/// transport either way; `Err` when it was handed over empty.
unsafe fn take_filter(transport: *mut z_moved_transport_t) -> Result<Option<([u8; 16], bool)>, ()> {
    if transport.is_null() {
        return Ok(None);
    }
    let value = &mut (*transport)._this._val;
    let filter = if value.is_set() {
        Ok(Some((value.zid.id, value.is_multicast)))
    } else {
        Err(())
    };
    value.clear();
    filter
}

/// Call `closure` once per connected link (pico `z_info_links`), optionally
/// restricted to one transport.
///
/// The closure and the transport filter are consumed on every path.
#[no_mangle]
pub unsafe extern "C" fn z_info_links(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_link_t,
    options: *mut z_info_links_options_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        let closure: CClosure<Callback<z_loaned_link_t>> = adopt(
            callback,
            |c| (c._this.context, c._this.call, c._this.drop),
            |c| c._this = z_owned_closure_link_t::null_value(),
        );
        let transport = if options.is_null() {
            core::ptr::null_mut()
        } else {
            (*options).transport
        };
        let filter = match take_filter(transport) {
            Ok(filter) => filter,
            Err(()) => return Z_EINVAL,
        };
        let Some(handle) = session_handle(zs) else {
            return Z_ERR_NULL;
        };
        for (row, texts) in rows(engine_ref(handle)) {
            if let Some((zid, multicast)) = filter {
                if zid != row.zid || multicast != row.is_multicast {
                    continue;
                }
            }
            // A link the heap has no room for ends the walk with pico's code, as pico's walk ends
            // (`vendor/zenoh-pico/src/api/api.c` @
            // `ret = _z_info_link_make(&info_link, &peer->common, transport_common);`).
            let link = match link_of_row(&row, &texts) {
                Ok(link) => link,
                Err(no_room) => return no_room.code(),
            };
            let mut held = HeldLink(link);
            if let Some(call) = closure.call {
                call(&mut held.0, closure.context.0);
            }
        }
        Z_OK
    })
}

// ===========================================================================
// listeners
// ===========================================================================

/// Options of the transport listener (pico
/// `z_transport_events_listener_options_t`, 1 B).
#[repr(C)]
pub struct z_transport_events_listener_options_t {
    /// Replay the current transports as `PUT` events first.
    pub history: bool,
}

/// Options of the link listener (pico `z_link_events_listener_options_t`, 16 B).
#[repr(C)]
pub struct z_link_events_listener_options_t {
    /// Replay the current links as `PUT` events first.
    pub history: bool,
    /// Restrict the listener to one transport; the call takes ownership of it.
    pub transport: *mut z_moved_transport_t,
}

/// The defaults [`z_transport_events_listener_options_default`] writes: no history.
static TRANSPORT_EVENTS_DEFAULTS: Defaults =
    Defaults::of::<z_transport_events_listener_options_t>(&[]);

/// Default transport listener options (pico
/// `z_transport_events_listener_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_transport_events_listener_options_default(
    options: *mut z_transport_events_listener_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &TRANSPORT_EVENTS_DEFAULTS) };
}

/// The defaults [`z_link_events_listener_options_default`] writes: no history, every transport.
static LINK_EVENTS_DEFAULTS: Defaults = Defaults::of::<z_link_events_listener_options_t>(&[]);

/// Default link listener options (pico `z_link_events_listener_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_link_events_listener_options_default(
    options: *mut z_link_events_listener_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), &LINK_EVENTS_DEFAULTS) };
}

#[cfg(test)]
mod option_default_tests {
    use super::*;
    use crate::option_defaults::defaulted;

    /// Each connectivity door's default is written by its own row through the one writer: no
    /// history and no transport, every byte zero. Turned red by a default door that writes its
    /// struct itself or by another door's row.
    #[test]
    fn each_connectivity_default_is_written_by_its_row() {
        let zero = |bytes: std::vec::Vec<u8>| bytes.iter().all(|byte| *byte == 0);
        // SAFETY: each door fills a struct of its own type.
        unsafe {
            assert!(zero(defaulted(&INFO_LINKS_DEFAULTS, |at| {
                z_info_links_options_default(at.cast());
            })));
            assert!(zero(defaulted(&TRANSPORT_EVENTS_DEFAULTS, |at| {
                z_transport_events_listener_options_default(at.cast());
            })));
            assert!(zero(defaulted(&LINK_EVENTS_DEFAULTS, |at| {
                z_link_events_listener_options_default(at.cast());
            })));
        }
    }
}

/// Undeclare the listener of either plane whose handle is in the owned block at `block`: taken
/// off the hub its engine keeps, its closure let go of once no call is running it (which runs its
/// `drop(context)`), and then the block's count of the engine given back. A listener the end of
/// its session let go of already is no longer on the hub, and nothing is let go of twice.
///
/// # Safety
/// `block` is a listener's owned block holding a live handle, let go of once, here.
unsafe fn release_listener(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: the block holds a live handle, read out once and not used after.
    let handle = unsafe { block.cast::<ListenerHandle>().read() };
    if let Some(hub) = Connectivity::of(&handle.engine) {
        hub.undeclare(handle.id());
    }
    Z_OK
}

/// Generates the handle functions of one listener family: the owned, loaned and
/// moved forms and the six exports around them.
macro_rules! listener_family {
    (
        owned: $owned:ident, loaned: $loaned:ident, moved: $moved:ident,
        null: $null:ident, check: $check:ident, loan: $loan:ident, loan_mut: $loan_mut:ident,
        mv: $mv:ident, take: $take:ident $(,)?
    ) => {
        /// Owned listener (40 B measured): our handle (`ListenerHandle`) from slot 0, zero
        /// padding to the reference size.
        #[repr(C)]
        pub struct $owned {
            pub(crate) handle: *mut c_void,
            pub(crate) _pad: [*mut c_void; 4],
        }

        /// Loaned listener, same layout.
        #[repr(C)]
        pub struct $loaned {
            pub(crate) handle: *mut c_void,
            pub(crate) _pad: [*mut c_void; 4],
        }

        /// Moved listener.
        #[repr(C)]
        pub struct $moved {
            pub(crate) _this: $owned,
        }

        const _: () = assert!(
            core::mem::size_of::<ListenerHandle>() <= core::mem::size_of::<$owned>()
                && core::mem::align_of::<ListenerHandle>() <= core::mem::align_of::<$owned>(),
            "a listener's block holds its handle"
        );

        crate::abi::impl_type_facts!($owned, block release_listener);

        /// Null an owned listener.
        #[no_mangle]
        pub unsafe extern "C" fn $null(listener: *mut $owned) {
            crate::abi::obj_null(listener.cast(), <$owned>::facts());
        }

        /// Whether an owned listener is declared.
        #[no_mangle]
        pub unsafe extern "C" fn $check(listener: *const $owned) -> bool {
            crate::abi::obj_check(listener.cast())
        }

        /// Borrow an owned listener.
        #[no_mangle]
        pub unsafe extern "C" fn $loan(listener: *const $owned) -> *const $loaned {
            listener as *const $loaned
        }

        /// Borrow an owned listener mutably.
        #[no_mangle]
        pub unsafe extern "C" fn $loan_mut(listener: *mut $owned) -> *mut $loaned {
            listener as *mut $loaned
        }

        /// Move-cast an owned listener.
        #[no_mangle]
        pub unsafe extern "C" fn $mv(listener: *mut $owned) -> *mut $moved {
            listener as *mut $moved
        }

        /// Take a moved listener, nulling the source.
        #[no_mangle]
        pub unsafe extern "C" fn $take(listener: *mut $owned, src: *mut $moved) {
            crate::abi::obj_move(listener.cast(), src.cast(), <$owned>::facts());
        }
    };
}

listener_family! {
    owned: z_owned_transport_events_listener_t, loaned: z_loaned_transport_events_listener_t,
    moved: z_moved_transport_events_listener_t,
    null: z_internal_transport_events_listener_null,
    check: z_internal_transport_events_listener_check,
    loan: z_transport_events_listener_loan, loan_mut: z_transport_events_listener_loan_mut,
    mv: z_transport_events_listener_move, take: z_transport_events_listener_take,
}

listener_family! {
    owned: z_owned_link_events_listener_t, loaned: z_loaned_link_events_listener_t,
    moved: z_moved_link_events_listener_t,
    null: z_internal_link_events_listener_null,
    check: z_internal_link_events_listener_check,
    loan: z_link_events_listener_loan, loan_mut: z_link_events_listener_loan_mut,
    mv: z_link_events_listener_move, take: z_link_events_listener_take,
}

/// Declare a transport listener (pico `z_declare_transport_events_listener`): a row of the one
/// declaration body (`crate::door::declare`).
///
/// A null or closed session refuses with `_Z_ERR_SESSION_CLOSED`. As pico does,
/// a NULL session is refused BEFORE the closure is taken, so the caller still
/// owns it; a session that is closed is refused after. A session that holds as
/// many listeners as its `MAX_TRANSPORT_EVENTS_LISTENERS` admits refuses with
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the closure released.
#[no_mangle]
pub unsafe extern "C" fn z_declare_transport_events_listener(
    zs: *const z_loaned_session_t,
    listener: *mut z_owned_transport_events_listener_t,
    callback: *mut z_moved_closure_transport_event_t,
    options: *const z_transport_events_listener_options_t,
) -> ZResult {
    crate::door::declare(
        &TRANSPORT_LISTENER,
        zs,
        listener.cast(),
        core::ptr::null(),
        callback.cast(),
        options.cast(),
    )
}

/// Declare a transport listener with no handle (pico
/// `z_declare_background_transport_events_listener`): it lives as long as the
/// session.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_transport_events_listener(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_transport_event_t,
    options: *const z_transport_events_listener_options_t,
) -> ZResult {
    crate::door::declare(
        &BACKGROUND_TRANSPORT_LISTENER,
        zs,
        core::ptr::null_mut(),
        core::ptr::null(),
        callback.cast(),
        options.cast(),
    )
}

/// Declare a link listener (pico `z_declare_link_events_listener`): a row of the one declaration
/// body (`crate::door::declare`).
///
/// The moved transport in the options is consumed on every path. A transport it
/// holds nothing in refuses with `_Z_ERR_INVALID`, after the closure has been
/// taken and released. A session that holds as many link listeners as its
/// `MAX_LINK_EVENTS_LISTENERS` admits refuses with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`,
/// the closure released.
#[no_mangle]
pub unsafe extern "C" fn z_declare_link_events_listener(
    zs: *const z_loaned_session_t,
    listener: *mut z_owned_link_events_listener_t,
    callback: *mut z_moved_closure_link_event_t,
    options: *mut z_link_events_listener_options_t,
) -> ZResult {
    crate::door::declare(
        &LINK_LISTENER,
        zs,
        listener.cast(),
        core::ptr::null(),
        callback.cast(),
        options.cast_const().cast(),
    )
}

/// Declare a link listener with no handle (pico
/// `z_declare_background_link_events_listener`): it lives as long as the
/// session.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_link_events_listener(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_link_event_t,
    options: *mut z_link_events_listener_options_t,
) -> ZResult {
    crate::door::declare(
        &BACKGROUND_LINK_LISTENER,
        zs,
        core::ptr::null_mut(),
        core::ptr::null(),
        callback.cast(),
        options.cast_const().cast(),
    )
}

/// The transport listener door's row.
static TRANSPORT_LISTENER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_transport_events_listener_t>(),
    declare: crate::door::Declare::Written(declare_transport_listener_row),
    background: false,
};

/// The background transport listener door's row.
static BACKGROUND_TRANSPORT_LISTENER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_transport_events_listener_t>(),
    declare: crate::door::Declare::Written(declare_transport_listener_row),
    background: true,
};

/// wz's link listener door's row: pico's, its closure wz's closure of wz's link event.
#[cfg(feature = "link-event-cause")]
static ZEXT_LINK_LISTENER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_link_events_listener_t>(),
    declare: crate::door::Declare::Written(declare_zext_link_listener_row),
    background: false,
};

/// Declare a link listener that is lent wz's link event (`zext_loaned_link_event_with_cause_t`):
/// pico's event and why its link left, beside it. Its options, its rows
/// (`MAX_LINK_EVENTS_LISTENERS`), its order of events and its undeclaration
/// (`z_undeclare_link_events_listener`) are pico's link listener's; pico's listener keeps pico's
/// event as it is.
///
/// Z_OK; Z_ERR_NULL for a NULL `listener` or `callback`, the closure left the program's. Past
/// those the closure is moved in, the library's on every path: Z_EINVAL for an options transport
/// that holds nothing; `_Z_ERR_SESSION_CLOSED` for a NULL or closed session;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when every row of the plane is held; on each the listener is
/// left null and the closure's `drop` runs once.
///
/// # Safety
/// `zs` is null or a loaned session; `listener` is null or a writable owned listener;
/// `callback` is null or a moved closure; `options` is null or valid link listener options.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_link_events_listener(
    zs: *const z_loaned_session_t,
    listener: *mut z_owned_link_events_listener_t,
    callback: *mut crate::closures::zext_moved_closure_link_event_with_cause_t,
    options: *mut z_link_events_listener_options_t,
) -> ZResult {
    crate::door::declare(
        &ZEXT_LINK_LISTENER,
        zs,
        listener.cast(),
        core::ptr::null(),
        callback.cast(),
        options.cast_const().cast(),
    )
}

/// The link listener door's row.
static LINK_LISTENER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_link_events_listener_t>(),
    declare: crate::door::Declare::Written(declare_link_listener_row),
    background: false,
};

/// The background link listener door's row.
static BACKGROUND_LINK_LISTENER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_link_events_listener_t>(),
    declare: crate::door::Declare::Written(declare_link_listener_row),
    background: true,
};

/// Write the handle of listener `id` on the hub of `engine` into the owned block at `out`; none
/// into a background door's null `out`, whose listener stays on the hub until the end of its
/// session lets it go.
///
/// # Safety
/// `out` is null or a writable listener's owned block.
unsafe fn write_handle(out: *mut c_void, engine: &crate::session::EngineHold, id: u64) {
    if !out.is_null() {
        // SAFETY: the caller's: the block holds a handle (the assertion of each family).
        unsafe {
            out.cast::<ListenerHandle>().write(ListenerHandle {
                engine: crate::session::EngineHold::clone(engine),
                id: BlockWord::new(id),
            });
        }
    }
}

/// The transport listener's kind of the declaration body: a NULL session refused before the
/// closure is taken, as pico refuses it; the closure adopted; a closed session refused after; the
/// listener declared on the session's hub.
///
/// # Safety
/// As [`crate::door::declare`]'s, for a transport event closure and options.
unsafe fn declare_transport_listener_row(
    zs: *const z_loaned_session_t,
    _keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    out: *mut c_void,
    _links: crate::door_links::DoorLinks,
) -> Result<(), ZResult> {
    let Some((handle, hub)) = hub_of(zs) else {
        return Err(Z_ERR_SESSION_CLOSED);
    };
    let closure = adopt(
        callback.cast::<z_moved_closure_transport_event_t>(),
        |c| {
            let call = erase_transport_call(c._this.call);
            (c._this.context, call, c._this.drop)
        },
        |c| c._this = z_owned_closure_transport_event_t::null_value(),
    );
    if handle.drive.is_closed() {
        return Err(Z_ERR_SESSION_CLOSED);
    }
    let history = transport_listener_history(options.cast());
    let engine = engine_held(handle);
    let (plane, shape) = (ListenerPlane::Transports, EventShape::Pico);
    let id = Connectivity::declare(hub, engine, plane, shape, history, None, closure)?;
    // SAFETY: the caller's: `out` is null or a transport listener's owned block.
    unsafe { write_handle(out, engine, id) };
    Ok(())
}

/// Whether a transport listener's options ask for the transports already up first. NULL options
/// ask for what `z_transport_events_listener_options_default` writes. Typed, so the read is of
/// the options type and not of the type-erased row's pointer.
///
/// # Safety
/// `options` null or a transport listener's options.
unsafe fn transport_listener_history(
    options: *const z_transport_events_listener_options_t,
) -> bool {
    !options.is_null() && (*options).history
}

/// What a link listener's options ask for: the links already up first, and the moved transport
/// it hears alone (null: every transport). NULL options ask for what
/// `z_link_events_listener_options_default` writes. Typed, as `transport_listener_history`.
///
/// # Safety
/// `options` null or a link listener's options.
unsafe fn link_listener_asks(
    options: *const z_link_events_listener_options_t,
) -> (bool, *mut z_moved_transport_t) {
    if options.is_null() {
        (false, core::ptr::null_mut())
    } else {
        ((*options).history, (*options).transport)
    }
}

/// The link listener's kind of the declaration body: a NULL session refused before the closure is
/// taken; the closure adopted; the options' moved transport taken, one that holds nothing refused;
/// a closed session refused after; the listener declared on the session's hub.
///
/// # Safety
/// As [`crate::door::declare`]'s, for a link event closure and options.
unsafe fn declare_link_listener_row(
    zs: *const z_loaned_session_t,
    _keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    out: *mut c_void,
    _links: crate::door_links::DoorLinks,
) -> Result<(), ZResult> {
    let Some((handle, hub)) = hub_of(zs) else {
        return Err(Z_ERR_SESSION_CLOSED);
    };
    let closure = adopt(
        callback.cast::<z_moved_closure_link_event_t>(),
        |c| {
            let call = erase_link_call(c._this.call);
            (c._this.context, call, c._this.drop)
        },
        |c| c._this = z_owned_closure_link_event_t::null_value(),
    );
    let (history, transport) = link_listener_asks(options.cast());
    let filter = take_filter(transport).map_err(|()| Z_EINVAL)?;
    if handle.drive.is_closed() {
        return Err(Z_ERR_SESSION_CLOSED);
    }
    let engine = engine_held(handle);
    let (plane, shape) = (ListenerPlane::Links, EventShape::Pico);
    let id = Connectivity::declare(hub, engine, plane, shape, history, filter, closure)?;
    // SAFETY: the caller's: `out` is null or a link listener's owned block.
    unsafe { write_handle(out, engine, id) };
    Ok(())
}

/// wz's link listener's kind of the declaration body: the closure adopted first, so every refusal
/// after drops it; then a NULL session refused, the options' moved transport taken, one that holds
/// nothing refused, a closed session refused, and the listener declared on the session's hub,
/// lent wz's events.
///
/// # Safety
/// As [`crate::door::declare`]'s, for wz's link event closure and pico's link options.
#[cfg(feature = "link-event-cause")]
unsafe fn declare_zext_link_listener_row(
    zs: *const z_loaned_session_t,
    _keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    out: *mut c_void,
    _links: crate::door_links::DoorLinks,
) -> Result<(), ZResult> {
    let closure = adopt(
        callback.cast::<crate::closures::zext_moved_closure_link_event_with_cause_t>(),
        |c| {
            let call = erase_zext_link_call(c._this.call);
            (c._this.context, call, c._this.drop)
        },
        |c| crate::closures::zext_internal_closure_link_event_with_cause_null(&mut c._this),
    );
    let Some((handle, hub)) = hub_of(zs) else {
        return Err(Z_ERR_SESSION_CLOSED);
    };
    let (history, transport) = link_listener_asks(options.cast());
    let filter = take_filter(transport).map_err(|()| Z_EINVAL)?;
    if handle.drive.is_closed() {
        return Err(Z_ERR_SESSION_CLOSED);
    }
    let engine = engine_held(handle);
    let (plane, shape) = (ListenerPlane::Links, EventShape::WithCause);
    let id = Connectivity::declare(hub, engine, plane, shape, history, filter, closure)?;
    // SAFETY: the caller's: `out` is null or a link listener's owned block.
    unsafe { write_handle(out, engine, id) };
    Ok(())
}

crate::abi::retire_doors! {
    /// Undeclare a transport listener (pico `z_undeclare_transport_events_listener`): taken off
    /// its hub and its handle's count of the engine given back. Idempotent on a null pointer or a
    /// null handle, which it answers `Z_OK` as pico's does, asking nothing of its value
    /// (`vendor/zenoh-pico/src/api/connectivity.c` @
    /// `_z_session_rc_t session_rc = _z_session_weak_upgrade(&listener->_session);`).
    z_undeclare_transport_events_listener(
        z_moved_transport_events_listener_t => z_owned_transport_events_listener_t
    ) -> ZResult, vacant crate::result::Z_OK;
    /// Drop a transport listener (pico `z_transport_events_listener_drop`): its undeclaration.
    z_transport_events_listener_drop(
        z_moved_transport_events_listener_t => z_owned_transport_events_listener_t
    );
    /// Undeclare a link listener (pico `z_undeclare_link_events_listener`), a gravestone answered
    /// `Z_OK` as the transport listener's is.
    z_undeclare_link_events_listener(
        z_moved_link_events_listener_t => z_owned_link_events_listener_t
    ) -> ZResult, vacant crate::result::Z_OK;
    /// Drop a link listener (pico `z_link_events_listener_drop`): its undeclaration.
    z_link_events_listener_drop(z_moved_link_events_listener_t => z_owned_link_events_listener_t);
}

/// The hub's own behaviour, over the tokio engine's registry as the engine a listener is declared
/// on: the hub reads the faces through the port, and a registry with no face is an engine with
/// none to tell in a history.
/// Also the counting allocator of the library's test binary, which other modules' tests read
/// through `allocations`.
#[cfg(all(test, feature = "engine-tokio"))]
pub(crate) mod tests {
    use super::*;

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_capi_port::lodge::Strong;

    use std::sync::OnceLock;
    use wz_capi_core::faces::SharedSession;
    use wz_session_core::face::{FaceSnapshot, LinkSnapshot};
    use wz_session_core::link::LinkKind;

    use wz_capi_core::runtime::runtime_impl::TokioTime;

    /// What a test callback saw, in order, and how many times its context was
    /// released. Leaked, so a raw pointer to it can ride as the C `context`.
    #[derive(Default)]
    struct Log {
        seen: Mutex<Vec<String>>,
        released: AtomicUsize,
        /// A listener the transport callback undeclares, from inside its call.
        undeclare: OnceLock<(&'static Connectivity, u64)>,
    }

    fn log() -> &'static Log {
        Box::leak(Box::default())
    }

    fn ctx(log: &'static Log) -> *mut c_void {
        log as *const Log as *mut c_void
    }

    fn seen(log: &Log) -> Vec<String> {
        lock(&log.seen).clone()
    }

    fn kind_name(kind: z_sample_kind_t) -> &'static str {
        if kind == Z_SAMPLE_KIND_PUT {
            "PUT"
        } else {
            "DEL"
        }
    }

    unsafe extern "C" fn on_transport(
        event: *mut z_loaned_transport_event_t,
        context: *mut c_void,
    ) {
        let log = &*(context as *const Log);
        let event = &*event;
        lock(&log.seen).push(format!(
            "transport {} {}",
            kind_name(event.kind),
            event.transport.zid.id[0]
        ));
        if let Some((hub, id)) = log.undeclare.get() {
            hub.undeclare(*id);
        }
    }

    unsafe extern "C" fn on_link(event: *mut z_loaned_link_event_t, context: *mut c_void) {
        let log = &*(context as *const Log);
        let event = &*event;
        lock(&log.seen).push(format!(
            "link {} {}",
            kind_name(event.kind),
            String::from_utf8_lossy(event.link.src.as_bytes())
        ));
    }

    unsafe extern "C" fn released(context: *mut c_void) {
        (*(context as *const Log))
            .released
            .fetch_add(1, Ordering::SeqCst);
    }

    fn transport_closure(log: &'static Log) -> CClosure<EventCall> {
        CClosure::uncounted(
            ctx(log),
            erase_transport_call(Some(on_transport)),
            Some(released),
        )
    }

    /// A delivery to `log`'s transport closure, made in a box of its own with its lock made
    /// there, as a listener's is made in its hub's row.
    fn delivery_in_heap(log: &'static Log) -> Strong<Delivery> {
        let closure = transport_closure(log);
        let make = |place: NonNull<Delivery>| {
            // SAFETY: the place is the box's, valid for one delivery, holding none, never moved;
            // the closure reads transport events.
            unsafe {
                Delivery::write_in(place, ListenerPlane::Transports, EventShape::Pico, closure)
            }
        };
        // SAFETY: `make` makes the whole delivery in the place it is handed.
        unsafe { Strong::try_boxed_in(make) }.expect("the test's heap")
    }

    /// The hub `engine` keeps, as a session's open keeps it under the build's limits.
    fn kept_hub(engine: &crate::session::EngineHold) -> &Connectivity {
        Connectivity::keep_in(engine, &SessionLimits::BUILD).expect("the engine keeps the hub")
    }

    /// A transport listener of `hub`, as the door declares one: its handle.
    fn declare_transport(
        hub: &Connectivity,
        engine: &crate::session::EngineHold,
        history: bool,
        closure: CClosure<EventCall>,
    ) -> Result<ListenerHandle, ZResult> {
        let plane = ListenerPlane::Transports;
        let id =
            Connectivity::declare(hub, engine, plane, EventShape::Pico, history, None, closure)?;
        Ok(handle_of(engine, id))
    }

    /// A link listener of `hub`, filtered to the transport `filter` names, as the door declares one:
    /// its handle.
    fn declare_link(
        hub: &Connectivity,
        engine: &crate::session::EngineHold,
        history: bool,
        filter: Option<([u8; 16], bool)>,
        closure: CClosure<EventCall>,
    ) -> Result<ListenerHandle, ZResult> {
        let plane = ListenerPlane::Links;
        let id = Connectivity::declare(
            hub,
            engine,
            plane,
            EventShape::Pico,
            history,
            filter,
            closure,
        )?;
        Ok(handle_of(engine, id))
    }

    /// The handle of listener `id` on the hub `engine` keeps, as the door writes it.
    fn handle_of(engine: &crate::session::EngineHold, id: u64) -> ListenerHandle {
        ListenerHandle {
            engine: crate::session::EngineHold::clone(engine),
            id: BlockWord::new(id),
        }
    }

    /// How many of `hub`'s rows are free.
    fn free_rows(hub: &Connectivity) -> usize {
        lock(&hub.listeners)
            .rows
            .iter()
            .filter(|row| row.standing == Standing::Free)
            .count()
    }

    /// Let go of a listener's handle as the drop of its owned block does.
    fn release(handle: ListenerHandle) {
        let mut block = core::mem::ManuallyDrop::new(handle);
        // SAFETY: the block holds a live handle, read out once by the release and not used after.
        let released = unsafe { release_listener(core::ptr::addr_of_mut!(block).cast()) };
        assert_eq!(released, Z_OK);
    }

    fn link_closure(log: &'static Log) -> CClosure<EventCall> {
        CClosure::uncounted(ctx(log), erase_link_call(Some(on_link)), Some(released))
    }

    /// The transport event `kind` of the peer whose zid starts with `first`.
    fn event_of(kind: z_sample_kind_t, first: u8) -> ConnEvent {
        ConnEvent::Transport(z_loaned_transport_event_t {
            kind,
            transport: transport_with_zid(first),
        })
    }

    pub(crate) use crate::test_heap::allocations;

    fn transport_with_zid(first: u8) -> z_loaned_transport_t {
        let mut zid = [0u8; 16];
        zid[0] = first;
        z_loaned_transport_t {
            zid: z_id_t { id: zid },
            whatami: WHATAMI_PEER,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
        }
    }

    /// Tell `hub` of `face` as an engine tells it, a row at a time, as the change numbered `0`,
    /// which every listener of a registry that told no change is owed.
    fn tell(hub: &Connectivity, kind: FaceEventKind, face: &FaceSnapshot) {
        tell_numbered(hub, kind, face, 0);
    }

    /// Tell `hub` of `face` as the change numbered `at`.
    fn tell_numbered(hub: &Connectivity, kind: FaceEventKind, face: &FaceSnapshot, at: u64) {
        FaceLinkRow::each_of_snapshot(face, |row, texts| {
            hub.on_face_row(kind, &NumberedRow { at, row, texts })
        });
    }

    /// The transport pico reports for `face`, read off its first row as an event's is.
    fn transport_of(face: &FaceSnapshot) -> z_loaned_transport_t {
        transport_of_row(&FaceLinkRow::of_face_alone(face))
    }

    /// The link pico reports for `link` of the peer `zid`, read off its row as an event's is.
    fn link_of(zid: [u8; 16], link: &LinkSnapshot) -> z_loaned_link_t {
        let face = FaceSnapshot {
            zid,
            whatami: 1,
            is_qos: false,
            is_multicast: link.group.is_some(),
            is_shm: false,
            links: vec![link.clone()],
        };
        let (row, texts) = FaceLinkRow::of_snapshot(&face, 0).expect("the face's one link");
        link_of_row(&row, &texts).expect("the test's heap")
    }

    fn face(first: u8, multicast: bool, src: &str) -> FaceSnapshot {
        let mut zid = [0u8; 16];
        zid[0] = first;
        FaceSnapshot {
            zid,
            whatami: 1,
            is_qos: true,
            is_multicast: multicast,
            is_shm: true,
            links: vec![LinkSnapshot {
                cause: wz_session_core::link::LinkCause::UNSTATED,
                src: src.to_owned(),
                dst: "tcp/127.0.0.1:1".to_owned(),
                kind: Some(LinkKind::Tcp),
                interfaces: None,
                mtu: 2048,
                group: None,
                cert_common_name: None,
                priorities: None,
                reliable: None,
            }],
        }
    }

    fn shared() -> SharedSession {
        SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            wz_session_core::policy::SessionPolicy::defaults(),
        )
        .expect("test host entropy")
    }

    /// A group endpoint is written as pico writes one. MEASURED first: the real
    /// `z_info` printed `src=udp/224.0.0.225:7449iface=lo` for a group joined as
    /// `udp/224.0.0.225:7449#iface=lo`.
    #[test]
    fn a_group_endpoint_reads_as_pico_writes_it() {
        for (joined, pico) in [
            (
                "udp/224.0.0.224:7447#iface=lo",
                "udp/224.0.0.224:7447iface=lo",
            ),
            ("udp/224.0.0.224:7447", "udp/224.0.0.224:7447"),
            // pico's own key order, whatever the order given.
            (
                "udp/224.0.0.224:7447#join=224.0.0.9;iface=eth0",
                "udp/224.0.0.224:7447iface=eth0;join=224.0.0.9",
            ),
            // The last of a key given twice.
            (
                "udp/224.0.0.224:7447#iface=a;iface=b",
                "udp/224.0.0.224:7447iface=b",
            ),
            // Read up to the first key pico does not know.
            (
                "udp/224.0.0.224:7447#iface=lo;ttl=5;tout=1",
                "udp/224.0.0.224:7447iface=lo",
            ),
            // No locator metadata.
            (
                "udp/224.0.0.224:7447?rel=0#iface=lo",
                "udp/224.0.0.224:7447iface=lo",
            ),
            // A raweth endpoint keeps the raweth link's keys. MEASURED on the real library:
            // `src=reth/30:03:8c:c8:00:a2iface=lo;whitelist=30:03:8c:c8:00:a1,`.
            (
                "reth/30:03:8c:c8:00:a2#iface=lo;whitelist=30:03:8c:c8:00:a1,",
                "reth/30:03:8c:c8:00:a2iface=lo;whitelist=30:03:8c:c8:00:a1,",
            ),
            (
                "reth/30:03:8c:c8:00:a2#whitelist=30:03:8c:c8:00:a1,;mapping=a#aa:bb:cc:dd:ee:01#,;ethtype=72e0;iface=lo",
                "reth/30:03:8c:c8:00:a2iface=lo;ethtype=72e0;mapping=a#aa:bb:cc:dd:ee:01#,;whitelist=30:03:8c:c8:00:a1,",
            ),
        ] {
            let mut text = ConnText::written(|out| write_group_text(joined, out)).expect("the test's heap");
            assert_eq!(text.as_bytes(), pico.as_bytes(), "{joined}");
            // SAFETY: the text was made here and no copy of it is in use.
            unsafe { text.release() };
        }
    }

    /// A group member's link reads as pico's does: from the endpoint the session joined
    /// by, written as pico writes it, to the member's address, with the UDP multicast
    /// link's fixed properties. A unicast link keeps its own `src`.
    ///
    /// # Control
    ///
    /// Reading `src` off the snapshot whatever its group reds the first assert with the
    /// node's own locator.
    #[test]
    fn a_group_members_link_starts_at_the_joined_endpoint() {
        let member = LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "udp/127.0.0.1:40000".to_owned(),
            dst: "udp/127.0.0.1:40001".to_owned(),
            kind: Some(LinkKind::Udp),
            interfaces: None,
            mtu: 0,
            group: Some(wz_capi_core::faces::GroupLink {
                locator: "udp/224.0.0.224:7447".to_owned(),
                endpoint: "udp/224.0.0.224:7447#iface=lo".to_owned(),
            }),
            cert_common_name: None,
            priorities: None,
            reliable: None,
        };
        let held = HeldLink(link_of([7; 16], &member));
        assert_eq!(held.0.src.as_bytes(), b"udp/224.0.0.224:7447iface=lo");
        assert_eq!(held.0.dst.as_bytes(), b"udp/127.0.0.1:40001");
        assert_eq!(
            (held.0.mtu, held.0.is_streamed, held.0.is_reliable),
            (1450, false, false)
        );
        let unicast = face(7, false, "tcp/127.0.0.1:7447");
        let held = HeldLink(link_of(unicast.zid, &unicast.links[0]));
        assert_eq!(held.0.src.as_bytes(), b"tcp/127.0.0.1:7447");
    }

    /// A raweth group member's link reads as the real library's: from the joined endpoint
    /// with the raweth link's keys, to no `dst`, with the raweth link's 1514-byte frame.
    /// MEASURED on the real library (`pico_raweth_on_wz_capi.rs`).
    ///
    /// # Control
    ///
    /// The UDP group's member above keeps its `dst` and the UDP link's 1450.
    #[test]
    fn a_raweth_group_members_link_reads_as_pico_labels_it() {
        let member = LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "reth/30:03:8c:c8:00:a2".to_owned(),
            dst: "reth/30:03:8c:c8:00:a1".to_owned(),
            kind: None,
            interfaces: None,
            mtu: 0,
            group: Some(wz_capi_core::faces::GroupLink {
                locator: "reth/aa:bb:cc:dd:ee:ff".to_owned(),
                endpoint: "reth/30:03:8c:c8:00:a2#iface=lo;whitelist=30:03:8c:c8:00:a1,".to_owned(),
            }),
            cert_common_name: None,
            priorities: None,
            reliable: None,
        };
        let held = HeldLink(link_of([7; 16], &member));
        assert_eq!(
            held.0.src.as_bytes(),
            b"reth/30:03:8c:c8:00:a2iface=lo;whitelist=30:03:8c:c8:00:a1,"
        );
        assert_eq!(held.0.dst.as_bytes(), b"");
        assert_eq!(
            (held.0.mtu, held.0.is_streamed, held.0.is_reliable),
            (1514, false, false)
        );
    }

    /// Arrival is the transport and then its link; departure is the link and
    /// then the transport — pico's order, which a program holding both
    /// listeners sees in its output.
    ///
    /// # Control
    ///
    /// Dispatching a departure transport-first (the order a watcher per
    /// listener would give, since the transport listener is declared first) reds
    /// the last two lines.
    #[test]
    fn arrival_is_the_transport_then_the_link_and_departure_the_link_then_the_transport() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        // Declared transport FIRST, so a registry that hands each watcher the
        // event in declaration order would put the transport ahead on a
        // departure too.
        let transport =
            declare_transport(hub, &engine, false, transport_closure(log)).expect("a row is free");
        let link =
            declare_link(hub, &engine, false, None, link_closure(log)).expect("a row is free");

        let peer = face(7, false, "tcp/127.0.0.1:7447");
        tell(hub, FaceEventKind::Up, &peer);
        tell(hub, FaceEventKind::Down, &peer);
        assert_eq!(
            seen(log),
            [
                "transport PUT 7",
                "link PUT tcp/127.0.0.1:7447",
                "link DEL tcp/127.0.0.1:7447",
                "transport DEL 7",
            ]
        );
        release(transport);
        release(link);
    }

    /// A link listener bound to one transport hears that transport's links and
    /// nobody else's; the transport is identified by zid AND multicast flag, as
    /// pico's filter matches.
    ///
    /// # Control
    ///
    /// Matching on the zid alone reds the multicast leg.
    #[test]
    fn a_link_filter_matches_the_zid_and_the_multicast_flag() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let mut zid = [0u8; 16];
        zid[0] = 7;
        let link = declare_link(hub, &engine, false, Some((zid, false)), link_closure(log))
            .expect("a row is free");

        tell(hub, FaceEventKind::Up, &face(7, false, "tcp/a"));
        tell(hub, FaceEventKind::Up, &face(8, false, "tcp/other-zid"));
        tell(hub, FaceEventKind::Up, &face(7, true, "tcp/multicast"));
        assert_eq!(seen(log), ["link PUT tcp/a"]);
        release(link);
    }

    /// A listener is told the changes numbered at its start and past, and none before it: its
    /// history held what those did. Turned red by a hub that tells every listener every change,
    /// which tells the change numbered below the start too.
    #[test]
    fn a_listener_is_told_the_changes_numbered_from_its_start() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let object =
            declare_transport(hub, &engine, false, transport_closure(log)).expect("a row is free");
        for row in lock(&hub.listeners).rows.iter_mut() {
            row.since = 3;
        }
        tell_numbered(hub, FaceEventKind::Up, &face(2, false, "tcp/a"), 2);
        tell_numbered(hub, FaceEventKind::Up, &face(3, false, "tcp/b"), 3);
        tell_numbered(hub, FaceEventKind::Down, &face(3, false, "tcp/b"), 4);
        assert_eq!(seen(log), ["transport PUT 3", "transport DEL 3"]);
        release(object);
    }

    /// Ids are the hub's, not a plane's: undeclaring a link listener by its id takes no transport
    /// listener, though each is the first of its plane.
    ///
    /// # Control
    ///
    /// A table that numbers each plane's listeners apart gives both the id 1, and the undeclare
    /// of the link listener's takes the transport listener, which then hears nothing and reds the
    /// list.
    #[test]
    fn undeclaring_a_listener_takes_no_listener_of_the_other_plane() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let transport = declare_transport(hub, &engine, false, transport_closure(log))
            .expect("a transport row is free");
        let link =
            declare_link(hub, &engine, false, None, link_closure(log)).expect("a link row is free");
        let (transport_id, link_id) = (transport.id(), link.id());
        assert_ne!(transport_id, link_id, "the hub numbers its listeners once");
        hub.undeclare(link_id);
        tell(hub, FaceEventKind::Up, &face(5, false, "tcp/z"));
        assert_eq!(seen(log), ["transport PUT 5"]);
        release(transport);
        release(link);
        assert_eq!(log.released.load(Ordering::SeqCst), 2);
    }

    /// A delivery hands its closure the events of its own plane alone: a link event handed to a
    /// transport listener's delivery reaches no callback and is released, and the delivery goes on
    /// telling transport events.
    ///
    /// # Control
    ///
    /// A call that hands the closure whatever event it is given calls the transport callback with
    /// a link event, which logs a transport line and reds the first assertion.
    #[test]
    fn a_delivery_hands_its_closure_the_events_of_its_plane_alone() {
        let log = log();
        let delivery = delivery_in_heap(log);
        let peer = face(7, false, "tcp/127.0.0.1:7447");
        delivery.call(ConnEvent::Link(
            z_loaned_link_event_t {
                kind: Z_SAMPLE_KIND_PUT,
                link: link_of(peer.zid, &peer.links[0]),
            },
            wz_session_core::link::LinkCause::UNSTATED,
        ));
        assert!(
            seen(log).is_empty(),
            "a link event reaches no transport callback"
        );
        delivery.call(event_of(Z_SAMPLE_KIND_PUT, 3));
        assert_eq!(seen(log), ["transport PUT 3"]);
    }

    /// Undeclaring runs the closure's `drop(context)` exactly once, before it
    /// returns, and what arrives afterwards is silent.
    ///
    /// A dispatcher that copied the listener out of the set before the undeclare
    /// — which is what a face event in flight holds — is held across it, because
    /// that is the case that matters: the context is released by the undeclare
    /// and not whenever that copy goes, which is pico's wait on its sync group.
    ///
    /// # Control
    ///
    /// Leaving the closure in place on undeclare (releasing the listener only
    /// when the last copy goes) reds the release count.
    #[test]
    fn undeclaring_releases_the_context_once_and_silences_the_listener() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let object =
            declare_transport(hub, &engine, false, transport_closure(log)).expect("a row is free");
        let id = object.id();
        tell(hub, FaceEventKind::Up, &face(3, false, "tcp/x"));
        assert_eq!(log.released.load(Ordering::SeqCst), 0);

        let mut at = 0;
        let in_flight = hub.next_listener(ListenerPlane::Transports, 0, &mut at);
        assert!(in_flight.is_some(), "the dispatcher holds the listener");
        let free = free_rows(hub);
        hub.undeclare(id);
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "the context is released by the time undeclare returns"
        );
        assert_eq!(
            free_rows(hub),
            free,
            "the call in flight keeps the listener's row"
        );
        tell(hub, FaceEventKind::Down, &face(3, false, "tcp/x"));
        assert_eq!(
            seen(log),
            ["transport PUT 3"],
            "an undeclared listener hears nothing"
        );

        hub.undeclare(id);
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "a second undeclare is a no-op"
        );
        // The dispatcher's call returning releases nothing more: the closure was released. It
        // ends the listener and frees its row.
        drop(in_flight);
        assert_eq!(log.released.load(Ordering::SeqCst), 1);
        assert_eq!(
            free_rows(hub),
            free + 1,
            "the row is freed as the last call returns"
        );
        release(object);
        assert_eq!(log.released.load(Ordering::SeqCst), 1);
    }

    /// A callback that undeclares its own listener returns; the listener's `drop(context)` runs
    /// once, as that call returns, and the listener hears nothing after. The telling runs on a
    /// thread of its own so that a wait on itself is read as a failure, not a hung run.
    ///
    /// # Control
    ///
    /// An undeclare that takes the closure out under the gate its own call holds (retiring
    /// with no regard to the thread calling) never returns, which reds the first assertion.
    #[test]
    fn a_callback_that_undeclares_its_own_listener_returns() {
        /// The leaked hub, reached from the telling thread.
        struct Across(*const Connectivity);
        // SAFETY: the hub is leaked below, so it stands for every thread that reaches it, and
        // it is reached through its own locks.
        unsafe impl Send for Across {}
        impl Across {
            fn hub(&self) -> &Connectivity {
                // SAFETY: as `Across`'s `Send`.
                unsafe { &*self.0 }
            }
        }

        let held: Arc<Engine> = Arc::new(shared());
        let engine: &'static Arc<Engine> = Box::leak(Box::new(held));
        let hub: &'static Connectivity = kept_hub(engine);
        let log = log();
        let object =
            declare_transport(hub, engine, false, transport_closure(log)).expect("a row is free");
        let id = object.id();
        log.undeclare.set((hub, id)).ok();

        let across = Across(hub);
        let (returned, returns) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tell(across.hub(), FaceEventKind::Up, &face(3, false, "tcp/x"));
            returned.send(()).ok();
        });
        assert!(
            returns
                .recv_timeout(std::time::Duration::from_secs(10))
                .is_ok(),
            "a call that undeclares its own listener returns"
        );
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "the context is released once, as the call returned"
        );
        tell(hub, FaceEventKind::Down, &face(3, false, "tcp/x"));
        assert_eq!(
            seen(log),
            ["transport PUT 3"],
            "an undeclared listener hears nothing"
        );
        release(object);
        assert_eq!(log.released.load(Ordering::SeqCst), 1);
    }

    /// Shutting the hub down — a session ending — releases every listener's
    /// context, background ones included.
    #[test]
    fn shutting_the_hub_down_releases_every_context() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let transport =
            declare_transport(hub, &engine, false, transport_closure(log)).expect("a row is free");
        let link =
            declare_link(hub, &engine, false, None, link_closure(log)).expect("a row is free");
        hub.shutdown();
        assert_eq!(log.released.load(Ordering::SeqCst), 2);
        hub.shutdown();
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            2,
            "shutdown is idempotent"
        );
        // The handle let go of after the end finds its listener released already.
        release(transport);
        release(link);
        assert_eq!(log.released.load(Ordering::SeqCst), 2);
    }

    /// An engine keeps one hub, which every reach finds through it: a second keep is refused.
    /// Turned red by an engine that keeps a second value beside the first.
    #[test]
    fn an_engine_keeps_one_hub_and_refuses_a_second() {
        let engine: Arc<Engine> = Arc::new(shared());
        assert!(
            Connectivity::of(&engine).is_none(),
            "no hub before it is kept"
        );
        let kept =
            Connectivity::keep_in(&engine, &SessionLimits::BUILD).expect("CONTROL: the first keep");
        let reached = Connectivity::of(&engine).expect("the hub kept");
        assert!(core::ptr::eq(kept, reached), "the one hub");
        assert!(
            Connectivity::keep_in(&engine, &SessionLimits::BUILD).is_none(),
            "one hub to an engine"
        );
    }

    /// A listener whose handle outlives the session's own hold of the engine reaches the hub
    /// through the engine its handle holds: its release takes it off the hub and lets its closure
    /// go. Turned red by a handle that holds no engine of its own, or a release that takes
    /// nothing off the hub (the closure is then never released).
    #[test]
    fn a_listener_reaches_its_hub_through_the_engine_its_handle_holds() {
        let engine: Arc<Engine> = Arc::new(shared());
        let log = log();
        let transport =
            declare_transport(kept_hub(&engine), &engine, false, transport_closure(log))
                .expect("a row is free");
        drop(engine);
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            0,
            "CONTROL: the listener stands"
        );
        release(transport);
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "the release took the listener off the engine's hub"
        );
    }

    /// A hub that goes with its engine ends the listeners left in its rows where they lie, which
    /// lets their closures go: a background listener's, which no handle takes off the hub, and one
    /// whose handle was never let go of. Turned red by a hub whose drop leaves its rows' listeners
    /// as they are (`Connectivity`'s `Drop`), whose closures are then never released.
    #[test]
    fn a_hub_going_with_its_engine_lets_the_listeners_left_go() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        // Declared with no handle, as a background door declares: the engine's last count is
        // the test's.
        let pico = EventShape::Pico;
        let transports = ListenerPlane::Transports;
        Connectivity::declare(
            hub,
            &engine,
            transports,
            pico,
            false,
            None,
            transport_closure(log),
        )
        .expect("a row is free");
        let links = ListenerPlane::Links;
        Connectivity::declare(hub, &engine, links, pico, false, None, link_closure(log))
            .expect("a row is free");
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            0,
            "CONTROL: the listeners stand"
        );
        drop(engine);
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            2,
            "the hub's end let both closures go"
        );
    }

    /// A hub holds as many transport listeners as its rows, and one more is refused with
    /// nothing declared and its context released; a row given back is taken again. Turned red by
    /// a hub that admits a listener past its rows, or one whose undeclare leaves its row held.
    #[test]
    fn a_listener_past_the_hubs_rows_is_refused_and_released() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let rows = wz_session_core::caps::MAX_TRANSPORT_EVENTS_LISTENERS;
        let held: Vec<ListenerHandle> = (0..rows)
            .map(|_| {
                declare_transport(hub, &engine, false, transport_closure(log))
                    .expect("a row is free")
            })
            .collect();
        assert_eq!(
            declare_transport(hub, &engine, false, transport_closure(log)).err(),
            Some(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "the refused closure is released"
        );
        let mut held = held.into_iter();
        let first = held.next().expect("at least one row");
        release(first);
        let again = declare_transport(hub, &engine, false, transport_closure(log))
            .expect("the row given back is taken again");
        for object in held.chain([again]) {
            release(object);
        }
        assert_eq!(log.released.load(Ordering::SeqCst), rows + 2);
    }

    /// A hub holds as many link listeners as its rows, apart from its transport listeners', and
    /// one more is refused with nothing declared and its context released; an undeclared one
    /// hears nothing and its row is taken again. Turned red by a hub that admits a link listener
    /// past its rows, one that counts them against the transport listeners' rows, or one whose
    /// undeclare leaves its row held or its listener told.
    #[test]
    fn a_link_listener_past_the_hubs_rows_is_refused_and_released() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let transport = declare_transport(hub, &engine, false, transport_closure(log))
            .expect("a transport row is free");
        let rows = wz_session_core::caps::MAX_LINK_EVENTS_LISTENERS;
        let held: Vec<ListenerHandle> = (0..rows)
            .map(|_| {
                declare_link(hub, &engine, false, None, link_closure(log))
                    .expect("a link row is free")
            })
            .collect();
        assert_eq!(
            declare_link(hub, &engine, false, None, link_closure(log)).err(),
            Some(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "the refused closure is released"
        );
        let mut held = held.into_iter();
        let first = held.next().expect("at least one row");
        release(first);
        assert_eq!(log.released.load(Ordering::SeqCst), 2);
        tell(hub, FaceEventKind::Up, &face(4, false, "tcp/y"));
        assert_eq!(
            seen(log)
                .iter()
                .filter(|line| line.starts_with("link"))
                .count(),
            rows - 1,
            "the undeclared listener hears nothing"
        );
        let again = declare_link(hub, &engine, false, None, link_closure(log))
            .expect("the row given back is taken again");
        for object in held.chain([again]) {
            release(object);
        }
        release(transport);
        assert_eq!(log.released.load(Ordering::SeqCst), rows + 3);
    }

    /// A hub holds each plane's listeners to its session's limits, not the build's: under limits
    /// of one transport listener fewer than the build's, the last of the build's is refused with
    /// its context released, while a link listener is still admitted. Turned red by a hub that
    /// reads the build's `MAX_TRANSPORT_EVENTS_LISTENERS` in place of the session's
    /// (`Table::limit`), or that makes no row for a listener the session's limits admit
    /// (`Table::write_in`).
    #[test]
    fn a_hub_holds_a_plane_to_its_sessions_limit() {
        let engine: Arc<Engine> = Arc::new(shared());
        let rows = wz_session_core::caps::MAX_TRANSPORT_EVENTS_LISTENERS.saturating_sub(1);
        let mut limits = SessionLimits::BUILD;
        if limits
            .select_max_transport_events_listeners(Quota::at_most(rows))
            .is_err()
        {
            // A build that fixes `MAX_TRANSPORT_EVENTS_LISTENERS` states no other value.
            return;
        }
        let hub = Connectivity::keep_in(&engine, &limits).expect("the engine keeps the hub");
        let log = log();
        let held: Vec<ListenerHandle> = (0..rows)
            .map(|_| {
                declare_transport(hub, &engine, false, transport_closure(log))
                    .expect("a row the session's limits admit")
            })
            .collect();
        assert_eq!(
            declare_transport(hub, &engine, false, transport_closure(log)).err(),
            Some(Z_ERR_SYSTEM_OUT_OF_MEMORY),
            "one past the session's limit, below the build's"
        );
        assert_eq!(
            log.released.load(Ordering::SeqCst),
            1,
            "the refused closure is released"
        );
        let link = declare_link(hub, &engine, false, None, link_closure(log))
            .expect("the link plane keeps its own limit");
        for object in held.into_iter().chain([link]) {
            release(object);
        }
        assert_eq!(log.released.load(Ordering::SeqCst), rows + 2);
    }

    /// The hub's one table holds each plane's listeners to that plane's limit: with every
    /// transport listener it admits declared, one more transport listener is refused while a link
    /// listener is still admitted. Turned red by a table that admits a listener past its plane's
    /// limit because rows of the other plane are free, or that counts the transport listeners
    /// against the link listeners' limit.
    #[test]
    fn a_plane_full_of_listeners_leaves_the_other_its_rows() {
        let engine: Arc<Engine> = Arc::new(shared());
        let hub = kept_hub(&engine);
        let log = log();
        let rows = wz_session_core::caps::MAX_TRANSPORT_EVENTS_LISTENERS;
        let held: Vec<ListenerHandle> = (0..rows)
            .map(|_| {
                declare_transport(hub, &engine, false, transport_closure(log))
                    .expect("a transport row is free")
            })
            .collect();
        assert_eq!(
            declare_transport(hub, &engine, false, transport_closure(log)).err(),
            Some(Z_ERR_SYSTEM_OUT_OF_MEMORY),
            "a transport listener past its plane's limit"
        );
        let link = declare_link(hub, &engine, false, None, link_closure(log))
            .expect("the link plane keeps its rows");
        tell(hub, FaceEventKind::Up, &face(5, false, "tcp/z"));
        assert_eq!(
            seen(log)
                .iter()
                .filter(|line| line.starts_with("transport"))
                .count(),
            rows,
            "each transport listener held is told once"
        );
        assert_eq!(
            seen(log)
                .iter()
                .filter(|line| line.starts_with("link"))
                .count(),
            1,
            "the link listener is told once"
        );
        for object in held.into_iter().chain([link]) {
            release(object);
        }
        assert_eq!(log.released.load(Ordering::SeqCst), rows + 2);
    }

    /// The wire role becomes pico's bitmask, and an unknown role becomes
    /// pico's "other".
    #[test]
    fn the_wire_role_becomes_pico_bitmask() {
        assert_eq!(
            [
                pico_whatami(0),
                pico_whatami(1),
                pico_whatami(2),
                pico_whatami(3)
            ],
            [1, 2, 4, 0]
        );
    }

    /// pico's transport reports no QoS and no SHM whatever the face negotiated,
    /// and keeps the multicast flag.
    #[test]
    fn a_transport_reports_pico_hard_coded_flags() {
        let transport = transport_of(&face(4, true, "tcp/x"));
        assert!(!transport.is_qos && !transport.is_shm);
        assert!(transport.is_multicast);
        assert_eq!(transport.whatami, WHATAMI_PEER);
    }

    /// Copying a link copies its strings, releasing one copy leaves the other
    /// standing, and taking a link out of a loan nulls the loan.
    ///
    /// # Control
    ///
    /// A clone that shares the strings frees them twice and reds the readback
    /// (or the allocator).
    #[test]
    fn a_link_clone_is_independent_and_take_from_loaned_moves() {
        unsafe {
            let mut original = z_owned_link_t {
                _val: link_of(
                    [5; 16],
                    &LinkSnapshot {
                        cause: wz_session_core::link::LinkCause::UNSTATED,
                        src: "tcp/src".into(),
                        dst: "tcp/dst".into(),
                        kind: Some(LinkKind::Tcp),
                        interfaces: None,
                        mtu: 1,
                        group: None,
                        cert_common_name: None,
                        priorities: None,
                        reliable: None,
                    },
                ),
            };
            assert!(z_internal_link_check(&original));

            let mut copy = core::mem::MaybeUninit::<z_owned_link_t>::uninit();
            assert_eq!(
                z_link_clone(copy.as_mut_ptr(), z_link_loan(&original)),
                Z_OK
            );
            let mut copy = copy.assume_init();
            assert_ne!(
                copy._val.src.start, original._val.src.start,
                "the strings are copied"
            );

            z_link_drop(z_link_move(&mut original));
            assert!(
                !z_internal_link_check(&original),
                "dropping a link clears it in place"
            );
            // The original's strings are gone; the copy still reads.
            let mut text = z_owned_string_t::null_value();
            assert_eq!(z_link_src(z_link_loan(&copy), &mut text), Z_OK);
            assert_eq!(
                core::slice::from_raw_parts(
                    crate::bytes::z_string_data(crate::bytes::z_string_loan(&text)) as *const u8,
                    crate::bytes::z_string_len(crate::bytes::z_string_loan(&text)),
                ),
                b"tcp/src"
            );
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut text));

            // take_from_loaned moves: the destination holds it, the source is null.
            let mut moved = core::mem::MaybeUninit::<z_owned_link_t>::uninit();
            assert_eq!(
                z_link_take_from_loaned(moved.as_mut_ptr(), z_link_loan_mut(&mut copy)),
                Z_OK
            );
            let mut moved = moved.assume_init();
            assert!(z_internal_link_check(&moved));
            assert!(
                !z_internal_link_check(&copy),
                "the source of a move is null"
            );
            z_link_drop(z_link_move(&mut moved));
            assert!(!z_internal_link_check(&moved));
        }
    }

    /// Every value's null is all zero bits, which lets the families' bodies null a value by its
    /// size alone (`ValueFacts`), and each value's facts state its own size.
    ///
    /// # Control
    ///
    /// A `null()` that sets any field (an event's kind a delete, say) differs from the zeroed
    /// value and reds its comparison.
    #[test]
    fn every_value_null_is_all_zero_bits() {
        fn transport_fields(t: &z_loaned_transport_t) -> ([u8; 16], z_whatami_t, [bool; 3]) {
            (t.zid.id, t.whatami, [t.is_qos, t.is_multicast, t.is_shm])
        }
        fn link_fields(l: &z_loaned_link_t) -> ([u8; 16], [usize; 4], u16, [bool; 2]) {
            (
                l.zid.id,
                [
                    l.src.start as usize,
                    l.src.len,
                    l.dst.start as usize,
                    l.dst.len,
                ],
                l.mtu,
                [l.is_streamed, l.is_reliable],
            )
        }
        // SAFETY: every field of the four values is an integer, a bool or a raw pointer, for each
        // of which zero bits are a value.
        let (transport, link, transport_event, link_event) = unsafe {
            (
                core::mem::zeroed::<z_loaned_transport_t>(),
                core::mem::zeroed::<z_loaned_link_t>(),
                core::mem::zeroed::<z_loaned_transport_event_t>(),
                core::mem::zeroed::<z_loaned_link_event_t>(),
            )
        };
        assert_eq!(
            transport_fields(&transport),
            transport_fields(&z_loaned_transport_t::null())
        );
        assert_eq!(link_fields(&link), link_fields(&z_loaned_link_t::null()));
        let null_transport_event = z_loaned_transport_event_t::null();
        assert_eq!(transport_event.kind, null_transport_event.kind);
        assert_eq!(
            transport_fields(&transport_event.transport),
            transport_fields(&null_transport_event.transport)
        );
        let null_link_event = z_loaned_link_event_t::null();
        assert_eq!(link_event.kind, null_link_event.kind);
        assert_eq!(
            link_fields(&link_event.link),
            link_fields(&null_link_event.link)
        );

        assert_eq!(
            [
                TRANSPORT.size,
                LINK.size,
                TRANSPORT_EVENT.size,
                LINK_EVENT.size
            ]
            .map(usize::from),
            [
                core::mem::size_of::<z_loaned_transport_t>(),
                core::mem::size_of::<z_loaned_link_t>(),
                core::mem::size_of::<z_loaned_transport_event_t>(),
                core::mem::size_of::<z_loaned_link_event_t>(),
            ]
        );
    }

    /// Each value's check reads the zid where that value holds it: an event's lies inside the
    /// value the event carries, past the event's kind.
    ///
    /// # Control
    ///
    /// An event's facts that place its zid at the carried value's own offset read the kind, a
    /// delete, as a set zid, and the first check of each event reds.
    #[test]
    fn the_facts_find_each_values_zid() {
        let zid = z_id_t { id: [7; 16] };
        unsafe {
            let mut transport = z_owned_transport_t {
                _val: z_loaned_transport_t::null(),
            };
            transport._val.whatami = 4;
            assert!(!z_internal_transport_check(&transport));
            transport._val.zid = zid;
            assert!(z_internal_transport_check(&transport));

            let mut link = z_owned_link_t {
                _val: z_loaned_link_t::null(),
            };
            link._val.mtu = 1500;
            assert!(!z_internal_link_check(&link));
            link._val.zid = zid;
            assert!(z_internal_link_check(&link));

            let mut transport_event = z_owned_transport_event_t {
                _val: z_loaned_transport_event_t::null(),
            };
            transport_event._val.kind = Z_SAMPLE_KIND_DELETE;
            assert!(
                !z_internal_transport_event_check(&transport_event),
                "a kind is not a peer"
            );
            transport_event._val.transport.zid = zid;
            assert!(z_internal_transport_event_check(&transport_event));

            let mut link_event = z_owned_link_event_t {
                _val: z_loaned_link_event_t::null(),
            };
            link_event._val.kind = Z_SAMPLE_KIND_DELETE;
            assert!(
                !z_internal_link_event_check(&link_event),
                "a kind is not a peer"
            );
            link_event._val.link.zid = zid;
            assert!(z_internal_link_event_check(&link_event));

            assert!(!z_internal_link_event_check(core::ptr::null()));
        }
    }

    /// A link event's clone owns both of its link's texts, and dropping a link event releases
    /// them and leaves it null, its kind included.
    ///
    /// # Control
    ///
    /// Link event facts without the texts' offset copy the event bitwise: the copy shares the
    /// original's texts and the `assert_ne!` of their starts reds.
    #[test]
    fn a_link_event_clone_owns_its_texts_and_drop_releases_them() {
        unsafe {
            let mut original = z_owned_link_event_t {
                _val: z_loaned_link_event_t {
                    kind: Z_SAMPLE_KIND_DELETE,
                    link: link_of(
                        [9; 16],
                        &LinkSnapshot {
                            cause: wz_session_core::link::LinkCause::UNSTATED,
                            src: "tcp/a".into(),
                            dst: "tcp/b".into(),
                            kind: Some(LinkKind::Tcp),
                            interfaces: None,
                            mtu: 1,
                            group: None,
                            cert_common_name: None,
                            priorities: None,
                            reliable: None,
                        },
                    ),
                },
            };
            let mut copy = core::mem::MaybeUninit::<z_owned_link_event_t>::uninit();
            assert_eq!(
                z_link_event_clone(copy.as_mut_ptr(), z_link_event_loan(&original)),
                Z_OK
            );
            let mut copy = copy.assume_init();
            assert_eq!(copy._val.kind, Z_SAMPLE_KIND_DELETE);
            assert_eq!(copy._val.link.zid.id, [9; 16]);
            assert_ne!(
                copy._val.link.src.start, original._val.link.src.start,
                "the src is copied"
            );
            assert_ne!(
                copy._val.link.dst.start, original._val.link.dst.start,
                "the dst is copied"
            );

            z_link_event_drop(z_link_event_move(&mut original));
            assert!(original._val.link.src.is_null() && original._val.link.dst.is_null());
            assert!(!z_internal_link_event_check(&original));
            assert_eq!(original._val.kind, Z_SAMPLE_KIND_PUT);
            // The original's texts are gone; the copy's still read.
            assert_eq!(copy._val.link.src.as_bytes(), b"tcp/a");
            assert_eq!(copy._val.link.dst.as_bytes(), b"tcp/b");

            z_link_event_drop(z_link_event_move(&mut copy));
            assert!(copy._val.link.src.is_null() && copy._val.link.dst.is_null());
        }
    }

    /// A transport event's take moves the whole event and leaves the source null; a take or a
    /// clone handed a null pointer is refused and touches nothing.
    ///
    /// # Control
    ///
    /// Transport event facts of the transport's size move the event short of its last bytes:
    /// the taken event's multicast flag reads false and reds.
    #[test]
    fn a_transport_event_take_moves_and_nulls_the_source() {
        unsafe {
            let mut source = z_owned_transport_event_t {
                _val: z_loaned_transport_event_t {
                    kind: Z_SAMPLE_KIND_DELETE,
                    transport: transport_of(&face(3, true, "tcp/x")),
                },
            };
            let mut taken = z_owned_transport_event_t {
                _val: z_loaned_transport_event_t::null(),
            };
            z_transport_event_take(&mut taken, z_transport_event_move(&mut source));
            assert_eq!(taken._val.kind, Z_SAMPLE_KIND_DELETE);
            assert_eq!(taken._val.transport.zid.id[0], 3);
            assert!(taken._val.transport.is_multicast);
            assert!(!z_internal_transport_event_check(&source));
            assert_eq!(source._val.kind, Z_SAMPLE_KIND_PUT);
            assert!(!source._val.transport.is_multicast);

            assert_eq!(
                z_transport_event_take_from_loaned(
                    core::ptr::null_mut(),
                    z_transport_event_loan_mut(&mut taken)
                ),
                Z_ERR_NULL
            );
            assert!(
                z_internal_transport_event_check(&taken),
                "a refused take leaves its source"
            );
            assert_eq!(
                z_transport_event_clone(&mut source, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(
                !z_internal_transport_event_check(&source),
                "a refused clone writes nothing"
            );
        }
    }

    /// `z_link_group`, `z_link_auth_identifier`, `z_link_interfaces`,
    /// `z_link_priorities` and `z_link_reliability` are pico's stubs, and say
    /// nothing rather than something plausible.
    #[test]
    fn the_stub_accessors_say_nothing() {
        unsafe {
            let link = link_of(
                [1; 16],
                &LinkSnapshot {
                    cause: wz_session_core::link::LinkCause::UNSTATED,
                    src: "tcp/s".into(),
                    dst: "tcp/d".into(),
                    kind: Some(LinkKind::Tcp),
                    interfaces: Some(vec!["eth0".into()]),
                    mtu: 1,
                    group: None,
                    cert_common_name: None,
                    priorities: None,
                    reliable: None,
                },
            );
            let mut group = z_owned_string_t::null_value();
            z_link_group(&link, &mut group);
            assert!(group.handle.is_null());
            let mut auth = z_owned_string_t::null_value();
            z_link_auth_identifier(&link, &mut auth);
            assert!(auth.handle.is_null());
            let mut interfaces = z_owned_string_array_t::null_value();
            z_link_interfaces(&link, &mut interfaces);
            assert!(interfaces.handle.is_null());
            let (mut lo, mut hi, mut reliability) = (9u8, 9u8, 9 as c_int);
            assert!(!z_link_priorities(&link, &mut lo, &mut hi));
            assert!(!z_link_reliability(&link, &mut reliability));
            assert_eq!(
                (lo, hi, reliability),
                (9, 9, 9),
                "a false answer writes nothing"
            );
            let mut link = link;
            link.clear();
        }
    }

    /// The listener option defaults are pico's: no history, no transport.
    #[test]
    fn the_option_defaults_are_pico() {
        unsafe {
            let mut transport = z_transport_events_listener_options_t { history: true };
            z_transport_events_listener_options_default(&mut transport);
            assert!(!transport.history);
            let mut link = z_link_events_listener_options_t {
                history: true,
                transport: 1 as *mut z_moved_transport_t,
            };
            z_link_events_listener_options_default(&mut link);
            assert!(!link.history && link.transport.is_null());
            let mut info = z_info_links_options_t {
                transport: 1 as *mut z_moved_transport_t,
            };
            z_info_links_options_default(&mut info);
            assert!(info.transport.is_null());
        }
    }

    /// The four closure families are the same struct: building one writes
    /// `{ context, call, drop }`, taking one nulls the source so `drop` runs
    /// once, and dropping runs it and nulls.
    #[test]
    fn a_closure_takes_and_drops_once() {
        unsafe {
            let log = log();
            let mut closure = z_owned_closure_link_event_t {
                context: core::ptr::null_mut(),
                call: None,
                drop: None,
            };
            assert_eq!(
                z_closure_link_event(&mut closure, Some(on_link), Some(released), ctx(log)),
                Z_OK
            );
            assert!(z_internal_closure_link_event_check(&closure));

            let mut taken = core::mem::MaybeUninit::<z_owned_closure_link_event_t>::uninit();
            z_internal_closure_link_event_null(taken.as_mut_ptr());
            z_closure_link_event_take(taken.as_mut_ptr(), z_closure_link_event_move(&mut closure));
            assert!(
                !z_internal_closure_link_event_check(&closure),
                "the source is nulled"
            );

            let mut taken = taken.assume_init();
            z_closure_link_event_drop(z_closure_link_event_move(&mut taken) as *mut _);
            z_closure_link_event_drop(z_closure_link_event_move(&mut taken) as *mut _);
            assert_eq!(
                log.released.load(Ordering::SeqCst),
                1,
                "drop(context) ran once"
            );
        }
    }
}

/// The rows the hub keeps as it told its listeners they came, with any engine.
#[cfg(test)]
mod told_tests {
    use super::*;
    use crate::test_heap::refused;
    use wz_session_core::face::{EndNames, LentEnd, RowEnds};
    use wz_session_core::link::{LinkEnds, LinkKind};

    /// A value's loan is its owned pointer, as zenoh-pico's `&obj->_val` is: nothing is read
    /// through it, so a null comes back null.
    ///
    /// # Control
    ///
    /// A loan that hands back another address than the owned pointer reds the first assertion.
    #[test]
    fn a_values_loan_is_its_owned_pointer_and_a_null_comes_back_null() {
        unsafe {
            let mut link = z_owned_link_t {
                _val: z_loaned_link_t::null(),
            };
            let at: *mut z_owned_link_t = &mut link;
            assert_eq!(z_link_loan(at).cast::<u8>(), at.cast::<u8>().cast_const());
            assert_eq!(z_link_loan_mut(at).cast::<u8>(), at.cast::<u8>());
            assert!(z_link_loan(core::ptr::null()).is_null());
            assert!(z_link_loan_mut(core::ptr::null_mut()).is_null());
            assert!(z_transport_loan(core::ptr::null()).is_null());
            assert!(z_transport_loan_mut(core::ptr::null_mut()).is_null());
            assert!(z_transport_event_loan(core::ptr::null()).is_null());
            assert!(z_transport_event_loan_mut(core::ptr::null_mut()).is_null());
            assert!(z_link_event_loan(core::ptr::null()).is_null());
            assert!(z_link_event_loan_mut(core::ptr::null_mut()).is_null());
        }
    }

    /// A link's two ends are written into the strings handed out from the facts its row holds,
    /// as the driver's ends write them, an end past a row's bound whole too.
    ///
    /// # Control
    ///
    /// A door that writes the row's ends with another scheme, or writes none, reds the TCP
    /// link's assertion; one that writes into the row's bound alone cuts the long name and reds
    /// the pipe's.
    #[test]
    fn a_links_ends_are_written_where_they_are_handed_out() {
        let local = core::net::SocketAddr::from(([10, 0, 0, 2], 40000));
        let peer = core::net::SocketAddr::from(([10, 0, 0, 1], 7447));
        let long = "p".repeat(wz_session_core::caps::MAX_LOCATOR_LEN + 1);
        for lent in [
            LinkEnds::ip(LinkKind::Tcp, local, peer),
            LinkEnds::named(LinkKind::Unixpipe, "/tmp/a", &long),
        ] {
            let (mut told, _) = row(1, "");
            let mut names = EndNames::default();
            told.ends = names.keep(Some(lent));
            let (told, texts) = LinkTexts::copied(&told, &names);
            let held = HeldLink(link_of_row(&told, &texts).expect("the test's heap"));
            let (mut src, mut dst) = (String::new(), String::new());
            lent.write_src(&mut src);
            lent.write_dst(&mut dst);
            assert_eq!(
                (held.0.src.as_bytes(), held.0.dst.as_bytes()),
                (src.as_bytes(), dst.as_bytes()),
                "{lent:?}"
            );
        }
        let (mut told, _) = row(1, "");
        told.ends = RowEnds::Lent {
            kind: LinkKind::Tcp,
            src: LentEnd::Ip(local),
            dst: LentEnd::Ip(peer),
        };
        let held = HeldLink(link_of_row(&told, &LinkTexts::none()).expect("the test's heap"));
        assert_eq!(held.0.dst.as_bytes(), b"tcp/10.0.0.1:7447");
    }

    /// A row is the link a program names when its peer and both its written ends are the link's,
    /// and the heap's refusal of an end's block is told, not read as another link. The CONTROL is
    /// the same row, which the same link names once the heap has room. Turned red by a comparison
    /// that reads a refused end as no match (`row_is_link` answering `Ok(false)`), or that
    /// compares the peer alone.
    #[cfg(feature = "link-facts")]
    #[test]
    fn a_rows_link_is_its_peer_and_both_ends_and_a_full_heap_is_told() {
        let (unicast, texts) = row(3, "tcp/127.0.0.1:7447");
        let held = HeldLink(link_of_row(&unicast, &texts).expect("the test's heap"));
        assert_eq!(row_is_link(&unicast, &texts, &held.0), Ok(true), "CONTROL");
        let (moved, moved_texts) = row(3, "tcp/127.0.0.1:7448");
        assert_eq!(
            row_is_link(&moved, &moved_texts, &held.0),
            Ok(false),
            "the same peer at another end"
        );
        let (other, other_texts) = row(4, "tcp/127.0.0.1:7447");
        assert_eq!(
            row_is_link(&other, &other_texts, &held.0),
            Ok(false),
            "another peer at the same end"
        );
        assert_eq!(
            refused(|| row_is_link(&unicast, &texts, &held.0)),
            Err(NoRoom),
            "a full heap is told"
        );
    }

    /// An end's text is held whole at the bound, written on the stack, and past it, written again
    /// into an allocation of the length the first write counted. Turned red by a second write that
    /// cuts the text at the bound or holds it in an allocation of another length.
    #[test]
    fn an_end_at_or_past_the_bound_is_held_whole() {
        let bound = wz_session_core::caps::MAX_LOCATOR_LEN;
        for len in [0, bound, bound + 1, 2 * bound + 3] {
            let text = "x".repeat(len);
            let mut written =
                ConnText::written(|out| out.push_str(&text)).expect("the test's heap");
            assert_eq!(written.as_bytes(), text.as_bytes(), "{len}");
            // SAFETY: the text was made here and no copy of it is in use.
            unsafe { written.release() };
            assert!(written.is_null());
        }
    }

    /// A group member's link starts at the text pico writes of the endpoint its row counts, the one
    /// its group was joined by, and goes to the member's address; a unicast link starts at its own
    /// end.
    ///
    /// # Control
    ///
    /// A door that writes a member's `src` as the row writes it (the group's locator) reds the
    /// member's assertion; one that writes a group's text for a row of no group reds the unicast
    /// link's.
    #[test]
    fn a_members_link_starts_at_its_groups_text() {
        let joined = "udp/224.0.0.224:7447#iface=lo";
        let (member, texts) = member_of(joined);
        let held = HeldLink(link_of_row(&member, &texts).expect("the test's heap"));
        assert_eq!(
            (held.0.src.as_bytes(), held.0.dst.as_bytes()),
            (
                &b"udp/224.0.0.224:7447iface=lo"[..],
                &b"udp/192.0.2.9:7447"[..]
            )
        );
        let (unicast, texts) = row(3, "tcp/127.0.0.1:7447");
        let held = HeldLink(link_of_row(&unicast, &texts).expect("the test's heap"));
        assert_eq!(held.0.src.as_bytes(), b"tcp/127.0.0.1:7447");
    }

    /// A group's text longer than the bound of a locator is handed out whole: written on the stack
    /// and, past the bound, again at its length. Turned red by a group's text cut at the bound, or
    /// by a writer whose second pass writes other bytes than its first.
    #[test]
    fn a_groups_text_past_the_bound_is_written_whole() {
        let iface = "i".repeat(wz_session_core::caps::MAX_LOCATOR_LEN);
        let joined = format!("udp/224.0.0.224:7447#iface={iface}");
        let (member, texts) = member_of(&joined);
        let held = HeldLink(link_of_row(&member, &texts).expect("the test's heap"));
        assert_eq!(
            held.0.src.as_bytes(),
            format!("udp/224.0.0.224:7447iface={iface}").as_bytes()
        );
        assert_eq!(held.0.dst.as_bytes(), b"udp/192.0.2.9:7447");
    }

    /// A text, a link and a link's event the heap has no room for are refused as values: the text
    /// and the link answer [`NoRoom`] whether the text fits the stack's bound or not, and the link's
    /// event is not made, where a transport's, which holds no text, still is. The empty text takes
    /// no block, so a full heap makes it all the same.
    ///
    /// # Control
    ///
    /// A text written into a block whose refusal ends the program (`alloc::vec!`, `Box::from`)
    /// aborts the test binary; a link event made of a link whose ends were refused reds the
    /// `is_none` assertion.
    #[test]
    fn a_full_heap_refuses_a_links_texts_as_a_value() {
        let past = "p".repeat(wz_session_core::caps::MAX_LOCATOR_LEN + 1);
        assert!(refused(|| ConnText::written(|out| out.push_str("tcp/a"))).is_err());
        assert!(refused(|| ConnText::written(|out| out.push_str(&past))).is_err());
        assert!(refused(|| ConnText::new(b"tcp/a")).is_err());
        let mut empty = refused(|| ConnText::new(&[])).expect("no block asked for no bytes");
        assert!(!empty.is_null() && empty.as_bytes().is_empty());
        // SAFETY: the text was made here and no copy of it is in use.
        unsafe { empty.release() };
        let (told, texts) = row(1, "tcp/127.0.0.1:7447");
        assert!(refused(|| link_of_row(&told, &texts)).is_err());
        let link = refused(|| event_of_row(ListenerPlane::Links, Z_SAMPLE_KIND_PUT, &told, &texts));
        assert!(link.is_none());
        let transport =
            refused(|| event_of_row(ListenerPlane::Transports, Z_SAMPLE_KIND_PUT, &told, &texts));
        assert!(matches!(transport, Some(ConnEvent::Transport(_))));
    }

    /// A link's clone the heap has no room for answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and leaves
    /// the copy null, holding no text, and the link cloned from as it was; with room, the copy's
    /// texts are its own.
    ///
    /// # Control
    ///
    /// A clone whose texts are copied into blocks whose refusal ends the program aborts the test
    /// binary; one that answers the refusal but leaves the copy as the bitwise copy made it reds
    /// the null check, the copy holding the source's zid and texts.
    #[test]
    fn a_full_heap_refuses_a_links_clone_and_leaves_the_copy_null() {
        let (told, texts) = row(3, "tcp/127.0.0.1:7447");
        let mut original = z_owned_link_t {
            _val: link_of_row(&told, &texts).expect("the test's heap"),
        };
        // SAFETY: each value is the test's own, live while it is read, and dropped once.
        unsafe {
            let mut refused_copy = core::mem::MaybeUninit::<z_owned_link_t>::uninit();
            let cloned =
                refused(|| z_link_clone(refused_copy.as_mut_ptr(), z_link_loan(&original)));
            assert_eq!(cloned, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            let refused_copy = refused_copy.assume_init();
            assert!(!z_internal_link_check(&refused_copy));
            assert!(refused_copy._val.src.is_null() && refused_copy._val.dst.is_null());
            assert!(z_internal_link_check(&original));
            assert_eq!(original._val.src.as_bytes(), b"tcp/127.0.0.1:7447");

            let mut copy = core::mem::MaybeUninit::<z_owned_link_t>::uninit();
            assert_eq!(
                z_link_clone(copy.as_mut_ptr(), z_link_loan(&original)),
                Z_OK
            );
            let mut copy = copy.assume_init();
            assert_ne!(
                copy._val.src.start, original._val.src.start,
                "the src is copied"
            );
            assert_eq!(copy._val.src.as_bytes(), original._val.src.as_bytes());
            assert_eq!(copy._val.dst.as_bytes(), original._val.dst.as_bytes());
            z_link_drop(z_link_move(&mut copy));
            z_link_drop(z_link_move(&mut original));
        }
    }

    /// The row of a member at `192.0.2.9:7447` of the group joined by `joined`, with the texts it
    /// names: the group's endpoint.
    fn member_of(joined: &str) -> (FaceLinkRow, LinkTexts) {
        let (mut member, _) = row(2, "");
        let (_, group, texts) = LinkTexts::written("", "", Some(joined));
        member.is_multicast = true;
        member.ends = RowEnds::Member {
            at: core::net::SocketAddr::from(([192, 0, 2, 9], 7447)),
        };
        member.group = group;
        (member, texts)
    }

    /// The row of a peer whose zid starts with `n`'s bytes, from `src`, with the texts it names.
    fn row(n: usize, src: &str) -> (FaceLinkRow, LinkTexts) {
        let mut zid = [0u8; 16];
        zid[..8].copy_from_slice(&u64::try_from(n).expect("a small n").to_le_bytes());
        let (ends, group, texts) = LinkTexts::written(src, "tcp/127.0.0.1:1", None);
        let row = FaceLinkRow {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            zid,
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            link: 0,
            links: 1,
            ends,
            kind: None,
            mtu: 0,
            group,
        };
        (row, texts)
    }
}

/// The rows of the listeners of a session of the cooperative engine, given back by their handles'
/// undeclarations and let go of as the session ends. A listener's closure may reach its session as
/// it is dropped, so one let go of under the session's lock fails the debug build's mark of a held
/// lock (`wz_platform::sync::SessionHeld`) at once instead of waiting on itself.
#[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
mod session_row_tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use crate::session::{
        engine_held, listening_on_loopback, z_close, z_owned_session_t, z_session_drop,
        z_session_loan, z_session_loan_mut, z_session_move,
    };

    unsafe extern "C" fn on_event(_: *mut z_loaned_transport_event_t, _: *mut c_void) {}

    /// The hub of `engine`'s session.
    fn hub_of_engine(engine: &crate::session::EngineHold) -> &Connectivity {
        Connectivity::of(engine).expect("an open session keeps its hub")
    }

    /// How many rows of the hub of `engine`'s session are free.
    fn free_rows(engine: &crate::session::EngineHold) -> usize {
        lock(&hub_of_engine(engine).listeners)
            .rows
            .iter()
            .filter(|row| row.standing == Standing::Free)
            .count()
    }

    /// How many listeners of `plane` the hub of `engine`'s session tells.
    fn told(engine: &crate::session::EngineHold, plane: ListenerPlane) -> usize {
        lock(&hub_of_engine(engine).listeners).told(plane)
    }

    /// A closure that counts its drops in `drops`.
    fn counting(drops: &'static AtomicUsize) -> z_owned_closure_transport_event_t {
        unsafe extern "C" fn on_drop(context: *mut c_void) {
            // SAFETY: the context is the test's `'static` counter.
            unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites.
        let mut closure: z_owned_closure_transport_event_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure; the context outlives every listener.
        let made = unsafe {
            z_closure_transport_event(
                &mut closure,
                Some(on_event),
                Some(on_drop),
                core::ptr::from_ref(drops).cast_mut().cast(),
            )
        };
        assert_eq!(made, Z_OK);
        closure
    }

    /// Run `declare`, a declare of one transport listener on `engine`'s session, and check that it
    /// took one of the hub's rows.
    fn taking_a_row(engine: &crate::session::EngineHold, declare: impl FnOnce() -> ZResult) {
        let free = free_rows(engine);
        assert_eq!(declare(), Z_OK);
        assert_eq!(
            Some(free_rows(engine)),
            free.checked_sub(1),
            "the listener holds a row"
        );
    }

    /// A background listener on a session of `engine`'s, in a row of its hub.
    fn declare_background(
        session: &z_owned_session_t,
        engine: &crate::session::EngineHold,
        drops: &'static AtomicUsize,
    ) {
        let mut closure = counting(drops);
        taking_a_row(engine, || {
            // SAFETY: a live session and a local closure, consumed by the declare.
            unsafe {
                z_declare_background_transport_events_listener(
                    z_session_loan(session),
                    z_closure_transport_event_move(&mut closure),
                    core::ptr::null(),
                )
            }
        });
    }

    /// A listener with a handle on a session of `engine`'s, in a row of its hub: the handle.
    fn declare_handled(
        session: &z_owned_session_t,
        engine: &crate::session::EngineHold,
        drops: &'static AtomicUsize,
    ) -> z_owned_transport_events_listener_t {
        let mut closure = counting(drops);
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: z_owned_transport_events_listener_t = unsafe { core::mem::zeroed() };
        taking_a_row(engine, || {
            // SAFETY: a live session, a local handle and a local closure, consumed by the declare.
            unsafe {
                z_declare_transport_events_listener(
                    z_session_loan(session),
                    &mut listener,
                    z_closure_transport_event_move(&mut closure),
                    core::ptr::null(),
                )
            }
        });
        listener
    }

    /// The engine of the session `session` holds.
    fn engine_of_session(session: &z_owned_session_t) -> crate::session::EngineHold {
        // SAFETY: a live session of this frame's caller.
        let handle = unsafe { session_handle(z_session_loan(session)) };
        engine_held(handle.expect("an open session has its handle")).clone()
    }

    /// Closing a session lets go of its listeners' closures with no lock of the session held and
    /// frees their rows: a background listener's, and a handle's listener's, whose undeclare after
    /// the close finds it gone and lets nothing go twice. Each on a session of its own, as a
    /// session opens under the pico preset, whose `MAX_TRANSPORT_EVENTS_LISTENERS` admits one
    /// listener. Turned red, in a debug build, by a close that lets a listener go under the
    /// session's lock, and by one that leaves a row held.
    #[test]
    fn closing_a_session_lets_its_listeners_go_with_no_lock_held() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);

        let mut session = listening_on_loopback();
        let engine = engine_of_session(&session);
        let free = free_rows(&engine);
        declare_background(&session, &engine, &DROPS);
        // SAFETY: the session is live and owned here.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the close released the background listener's context"
        );
        assert_eq!(
            free_rows(&engine),
            free,
            "the close freed the background listener's row"
        );
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };

        let mut session = listening_on_loopback();
        let engine = engine_of_session(&session);
        let free = free_rows(&engine);
        let mut listener = declare_handled(&session, &engine, &DROPS);
        // SAFETY: the session is live and owned here.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            2,
            "the close released the handle's listener's context"
        );
        assert_eq!(free_rows(&engine), free, "the close freed the row");
        // SAFETY: the handle written by the declare above, let go of once.
        let undeclared = unsafe {
            z_undeclare_transport_events_listener(z_transport_events_listener_move(&mut listener))
        };
        assert_eq!(undeclared, Z_OK);
        assert!(listener.handle.is_null());
        assert_eq!(DROPS.load(Ordering::SeqCst), 2, "nothing is released twice");
        assert_eq!(free_rows(&engine), free);
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Dropping the session with no close lets go of its listener as the session goes, with no
    /// lock of the session held; a listener undeclared by its handle before frees its row for the
    /// next. Turned red, in a debug build, by a drop that lets a listener go under the session's
    /// lock, and by a handle whose undeclare leaves its row held (the background declare then
    /// finds no row).
    #[test]
    fn dropping_a_session_lets_its_listeners_go_with_no_lock_held() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        let mut session = listening_on_loopback();
        let engine = engine_of_session(&session);
        let free = free_rows(&engine);
        let mut listener = declare_handled(&session, &engine, &DROPS);
        // SAFETY: the handle written by the declare above, let go of once.
        let undeclared = unsafe {
            z_undeclare_transport_events_listener(z_transport_events_listener_move(&mut listener))
        };
        assert_eq!(undeclared, Z_OK);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the undeclare released its context"
        );
        assert_eq!(free_rows(&engine), free, "the undeclare freed its row");
        declare_background(&session, &engine, &DROPS);
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            2,
            "the session's end released the background listener's context"
        );
    }

    /// A session holds as many transport listeners as its limit admits, and one more is refused
    /// with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, nothing declared and its context released. Turned red
    /// by a declare that holds a listener past the session's limit, or keeps a refused closure.
    #[test]
    fn a_listener_past_the_sessions_limit_is_refused_and_released() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        let mut session = listening_on_loopback();
        let engine = engine_of_session(&session);
        let most = lock(&hub_of_engine(&engine).listeners)
            .limit(ListenerPlane::Transports)
            .most()
            .expect("a session's transport listeners are bounded");
        assert!(most > 0, "the session admits transport listeners");
        for _ in 0..most {
            declare_background(&session, &engine, &DROPS);
        }
        let mut closure = counting(&DROPS);
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: z_owned_transport_events_listener_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live session, a local handle and a local closure, consumed by the declare.
        let refused = unsafe {
            z_declare_transport_events_listener(
                z_session_loan(&session),
                &mut listener,
                z_closure_transport_event_move(&mut closure),
                core::ptr::null(),
            )
        };
        assert_eq!(refused, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(listener.handle.is_null(), "nothing is declared");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the refused closure is released"
        );
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        assert_eq!(
            Some(DROPS.load(Ordering::SeqCst)),
            most.checked_add(1),
            "the session's end released every background listener's context"
        );
    }

    /// A link events listener is told by a row of its session's hub, which its undeclare takes off
    /// the hub and frees. Turned red by a link listener's block whose drop releases nothing (its
    /// type's facts naming no release), or by an undeclare that leaves its row held.
    #[test]
    fn a_link_listeners_undeclare_frees_its_row() {
        unsafe extern "C" fn on_link_event(_: *mut z_loaned_link_event_t, _: *mut c_void) {}
        let mut session = listening_on_loopback();
        let engine = engine_of_session(&session);
        let (free, links) = (free_rows(&engine), told(&engine, ListenerPlane::Links));
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites.
        let mut closure: z_owned_closure_link_event_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure with no context.
        let made = unsafe {
            z_closure_link_event(
                &mut closure,
                Some(on_link_event),
                None,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(made, Z_OK);
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: z_owned_link_events_listener_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live session and a local closure, consumed by the declare.
        let declared = unsafe {
            z_declare_link_events_listener(
                z_session_loan(&session),
                &mut listener,
                z_closure_link_event_move(&mut closure),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(declared, Z_OK);
        assert_eq!(
            (free_rows(&engine), told(&engine, ListenerPlane::Links)),
            (free - 1, links + 1),
            "the listener holds a row, told as a link listener"
        );
        // SAFETY: the handle written by the declare above, let go of once.
        let undeclared =
            unsafe { z_undeclare_link_events_listener(z_link_events_listener_move(&mut listener)) };
        assert_eq!(undeclared, Z_OK);
        assert_eq!(
            (free_rows(&engine), told(&engine, ListenerPlane::Links)),
            (free, links),
            "the undeclare frees the row"
        );
        drop(engine);
        // SAFETY: the session is owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}

/// A listener's history against the changes of the faces held untold while it is declared, over
/// sessions of the cooperative engine in the simulated world behind this ABI (`crate::sim_world`):
/// a listening session and the client sessions that dial it, opened with `z_open` over the
/// program's transport and stepped by the world's turns from the test's thread. A history is the
/// faces as the changes taken out before the listener's start left them, read as one state, and
/// each change after it is told once; a history's callback may read the session. A test holds the
/// hand-out as another listener's history holds it (`wz_capi_port::SessionApi::begin_face_history`), which
/// is how a change stays untold for as long as the test needs. Each verdict is read once an event
/// proves the change it is about was handed out: a listener of the other plane, declared first and
/// told every change, is told a change after the listener under test (an arrival is the transport
/// then the link, a departure the link then the transport). A wait is a count of the world's
/// turns, never time; the one thread of a test's own is the declaring thread whose history reads
/// the session, which is that test's subject.
#[cfg(all(
    test,
    not(feature = "engine-tokio"),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive"
))]
mod history_tests {
    use super::*;
    use core::ptr::addr_of_mut;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    use crate::sim_world::{Node, World};
    use crate::zid::z_info_zid;
    use crate::{z_owned_session_t, z_session_loan};

    /// What a transport listener heard, in order: each event's kind and the peer it is of.
    #[derive(Default)]
    struct Heard(StdMutex<Vec<(z_sample_kind_t, [u8; 16])>>);

    impl Heard {
        fn events(&self) -> Vec<(z_sample_kind_t, [u8; 16])> {
            self.0.lock().expect("an unpoisoned lock").clone()
        }

        fn push(&self, kind: z_sample_kind_t, zid: [u8; 16]) {
            self.0.lock().expect("an unpoisoned lock").push((kind, zid));
        }
    }

    unsafe extern "C" fn heard_transport(
        event: *mut z_loaned_transport_event_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context is a `Heard` the test leaked, and the event stands for the call.
        let (heard, event) = unsafe { (&*context.cast::<Heard>(), &*event) };
        heard.push(event.kind, event.transport.zid.id);
    }

    unsafe extern "C" fn heard_link(event: *mut z_loaned_link_event_t, context: *mut c_void) {
        // SAFETY: the context is a `Heard` the test leaked, and the event stands for the call.
        let (heard, event) = unsafe { (&*context.cast::<Heard>(), &*event) };
        heard.push(event.kind, event.link.zid.id);
    }

    /// How many changes a listener of the other plane heard come and go: what proves a change was
    /// handed out.
    #[derive(Default)]
    struct Counted {
        came: AtomicUsize,
        went: AtomicUsize,
    }

    impl Counted {
        fn count(&self, kind: z_sample_kind_t) {
            let count = if kind == Z_SAMPLE_KIND_PUT {
                &self.came
            } else {
                &self.went
            };
            count.fetch_add(1, Ordering::SeqCst);
        }

        fn came(&self) -> usize {
            self.came.load(Ordering::SeqCst)
        }

        fn went(&self) -> usize {
            self.went.load(Ordering::SeqCst)
        }
    }

    unsafe extern "C" fn counted_link(event: *mut z_loaned_link_event_t, context: *mut c_void) {
        // SAFETY: the context is a `Counted` the test leaked, and the event stands for the call.
        let (counted, event) = unsafe { (&*context.cast::<Counted>(), &*event) };
        counted.count(event.kind);
    }

    unsafe extern "C" fn counted_transport(
        event: *mut z_loaned_transport_event_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context is a `Counted` the test leaked, and the event stands for the call.
        let (counted, event) = unsafe { (&*context.cast::<Counted>(), &*event) };
        counted.count(event.kind);
    }

    /// A value of the test's that stands for every call reaching it, as a closure's context.
    fn leaked<T: 'static>(value: T) -> &'static T {
        Box::leak(Box::new(value))
    }

    fn context_of<T>(value: &'static T) -> *mut c_void {
        core::ptr::from_ref(value).cast_mut().cast()
    }

    /// The engine `session` holds.
    fn engine_of(session: &z_owned_session_t) -> crate::session::EngineHold {
        // SAFETY: a live session of the caller's.
        let handle = unsafe { session_handle(z_session_loan(session)) };
        engine_held(handle.expect("an open session has its handle")).clone()
    }

    /// How many faces stand on `session`'s engine.
    fn standing(session: &z_owned_session_t) -> usize {
        wz_capi_port::SessionApi::face_snapshots(&*engine_of(session)).len()
    }

    fn zid_of(session: &z_owned_session_t) -> [u8; 16] {
        // SAFETY: a live session of the caller's.
        unsafe { z_info_zid(z_session_loan(session)) }.id
    }

    /// A link listener on `session` counting into `counted`, with no history: told every change
    /// handed out from its declare on.
    fn count_links(
        session: &z_owned_session_t,
        counted: &'static Counted,
    ) -> z_owned_link_events_listener_t {
        link_listener(session, counted_link, context_of(counted), false)
    }

    /// A transport listener on `session` counting into `counted`, with no history.
    fn count_transports(
        session: &z_owned_session_t,
        counted: &'static Counted,
    ) -> z_owned_transport_events_listener_t {
        transport_listener(
            core::ptr::from_ref(session),
            counted_transport,
            context_of(counted),
            false,
        )
    }

    /// A link listener on `session` calling `call` with `context`, its history first when
    /// `history` is set.
    fn link_listener(
        session: &z_owned_session_t,
        call: unsafe extern "C" fn(*mut z_loaned_link_event_t, *mut c_void),
        context: *mut c_void,
        history: bool,
    ) -> z_owned_link_events_listener_t {
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites.
        let mut closure: z_owned_closure_link_event_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure; the context outlives the listener.
        let made = unsafe { z_closure_link_event(&mut closure, Some(call), None, context) };
        assert_eq!(made, Z_OK);
        let mut options = z_link_events_listener_options_t {
            history,
            transport: core::ptr::null_mut(),
        };
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: z_owned_link_events_listener_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live session, a local handle, closure and options; the closure is consumed by
        // the declare.
        let declared = unsafe {
            z_declare_link_events_listener(
                z_session_loan(session),
                &mut listener,
                z_closure_link_event_move(&mut closure),
                &mut options,
            )
        };
        assert_eq!(declared, Z_OK);
        listener
    }

    /// A transport listener on `session` calling `call` with `context`, its history first when
    /// `history` is set.
    fn transport_listener(
        session: *const z_owned_session_t,
        call: unsafe extern "C" fn(*mut z_loaned_transport_event_t, *mut c_void),
        context: *mut c_void,
        history: bool,
    ) -> z_owned_transport_events_listener_t {
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites.
        let mut closure: z_owned_closure_transport_event_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure; the context outlives the listener.
        let made = unsafe { z_closure_transport_event(&mut closure, Some(call), None, context) };
        assert_eq!(made, Z_OK);
        let options = z_transport_events_listener_options_t { history };
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: z_owned_transport_events_listener_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live session of the caller's, a local handle, closure and options; the
        // closure is consumed by the declare.
        let declared = unsafe {
            z_declare_transport_events_listener(
                z_session_loan(&*session),
                &mut listener,
                z_closure_transport_event_move(&mut closure),
                &options,
            )
        };
        assert_eq!(declared, Z_OK);
        listener
    }

    /// Let go of the listeners, then of the sessions, the listening one last, and of the world.
    fn end(
        world: &World,
        mut transports: z_owned_transport_events_listener_t,
        mut links: z_owned_link_events_listener_t,
        sessions: impl IntoIterator<Item = Node>,
    ) {
        // SAFETY: the handles the declares wrote, each let go of once, here.
        unsafe {
            assert_eq!(
                z_undeclare_transport_events_listener(z_transport_events_listener_move(
                    &mut transports
                )),
                Z_OK
            );
            assert_eq!(
                z_undeclare_link_events_listener(z_link_events_listener_move(&mut links)),
                Z_OK
            );
        }
        world.end(sessions);
    }

    /// An arrival held untold while a listener is declared is told it once: its history, read as
    /// the changes taken out left the faces, holds no face whose arrival is still to be told, and
    /// the hand-out tells the arrival after. Read once the link listener declared first heard the
    /// arrival, which it is told after the transport listener. Turned red by a history read from
    /// the faces that stand, which tells the arrival and then hears it handed out too.
    #[test]
    fn an_arrival_held_untold_at_a_declare_is_told_once() {
        let heard: &'static Heard = leaked(Heard::default());
        let counted: &'static Counted = leaked(Counted::default());
        let world = World::new();
        let session = world.listening();
        let counting = count_links(&session, counted);
        let engine = engine_of(&session);
        wz_capi_port::SessionApi::begin_face_history(&*engine, &mut |_: u64| {});
        let dialler = world.dialling();
        world.turns_until("the dialler's face to stand", || standing(&session) == 1);
        assert_eq!(counted.came(), 0, "CONTROL: the arrival is held untold");
        let listener =
            transport_listener(session.place(), heard_transport, context_of(heard), true);
        wz_capi_port::SessionApi::end_face_history(&*engine);
        drop(engine);
        world.turns_until("the arrival to be handed out", || counted.came() == 1);
        assert_eq!(
            heard.events(),
            [(Z_SAMPLE_KIND_PUT, zid_of(&dialler))],
            "the arrival is told once"
        );
        end(&world, listener, counting, [dialler, session]);
    }

    /// A departure held untold while a listener is declared is told it after its history told the
    /// face came: the face was standing as the changes taken out announced it. Read once the
    /// transport listener declared first heard the departure, which it is told after the link
    /// listener. Turned red by a history read from the faces that stand, which no longer hold the
    /// face, so the listener is told a face left that it was never told came.
    #[test]
    fn a_departure_held_untold_at_a_declare_is_told_after_its_arrival() {
        let heard: &'static Heard = leaked(Heard::default());
        let counted: &'static Counted = leaked(Counted::default());
        let world = World::new();
        let session = world.listening();
        let counting = count_transports(&session, counted);
        let mut dialler = world.dialling();
        let zid = zid_of(&dialler);
        world.turns_until("the dialler's arrival to be handed out", || {
            counted.came() == 1
        });
        let engine = engine_of(&session);
        wz_capi_port::SessionApi::begin_face_history(&*engine, &mut |_: u64| {});
        assert_eq!(world.close(&mut dialler), Z_OK);
        world.turns_until("the dialler's face to go", || standing(&session) == 0);
        assert_eq!(counted.went(), 0, "CONTROL: the departure is held untold");
        let listener = link_listener(&session, heard_link, context_of(heard), true);
        wz_capi_port::SessionApi::end_face_history(&*engine);
        drop(engine);
        world.turns_until("the departure to be handed out", || counted.went() == 1);
        assert_eq!(
            heard.events(),
            [(Z_SAMPLE_KIND_PUT, zid), (Z_SAMPLE_KIND_DELETE, zid)],
            "the face's history, then its departure"
        );
        end(&world, counting, listener, [dialler, session]);
    }

    /// A history link listener that, at the first link its history tells, closes the other
    /// dialler's session and turns the world until the listening session's faces show it gone.
    struct ClosingTheOther {
        heard: Heard,
        world: *const World,
        listening: *const z_owned_session_t,
        /// Each dialler's zid and its session.
        diallers: [([u8; 16], *mut Node); 2],
        /// The other face was gone from the faces that stand before the history went on; `false`
        /// when the turns ran out first.
        gone: AtomicBool,
    }

    unsafe extern "C" fn closing_the_other(
        event: *mut z_loaned_link_event_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context is the test's leaked `ClosingTheOther`, whose world and sessions
        // stand while its listener is declared; the event stands for the call.
        let (closing, event) = unsafe { (&*context.cast::<ClosingTheOther>(), &*event) };
        let first = closing.heard.events().is_empty();
        closing.heard.push(event.kind, event.link.zid.id);
        if !first {
            return;
        }
        // SAFETY: the world stands while the listener is declared.
        let world = unsafe { &*closing.world };
        for (zid, dialler) in closing.diallers {
            if zid != event.link.zid.id {
                // SAFETY: a session of the test's, open, which the test reaches only after the
                // declare this call is made in returned.
                let _ = world.close(unsafe { &mut *dialler });
            }
        }
        // SAFETY: the listening session stands while its listener is declared.
        let listening = unsafe { &*closing.listening };
        // A panic here would be caught at the C call, so turns that run out are reported in
        // `gone`.
        let gone = world.turn_until(|| standing(listening) == 1);
        closing.gone.store(gone, Ordering::SeqCst);
    }

    /// A history is one state, the faces as the changes taken out before the listener's start left
    /// them, whatever changes while it is read: a face that goes after the history's first row is
    /// still told in the history, and its departure after it. Read once the transport listener
    /// declared first heard the departure, which it is told after the link listener. Turned red by
    /// a history that reads the faces that stand row by row, which misses the face gone between
    /// two rows and then tells its departure to no one, its arrival never told.
    #[test]
    fn a_history_is_one_state_whatever_changes_while_it_is_read() {
        let counted: &'static Counted = leaked(Counted::default());
        let world = World::new();
        let session = world.listening();
        let counting = count_transports(&session, counted);
        let mut first = world.dialling();
        let mut second = world.dialling();
        let zids = [zid_of(&first), zid_of(&second)];
        world.turns_until("both arrivals to be handed out", || counted.came() == 2);
        let closing = leaked(ClosingTheOther {
            heard: Heard::default(),
            world: core::ptr::from_ref(&*world),
            listening: session.place(),
            diallers: [
                (zids[0], addr_of_mut!(first)),
                (zids[1], addr_of_mut!(second)),
            ],
            gone: AtomicBool::new(false),
        });
        let listener = link_listener(&session, closing_the_other, context_of(closing), true);
        assert!(
            closing.gone.load(Ordering::SeqCst),
            "CONTROL: the other face went while the history was read (else the turns ran out)"
        );
        world.turns_until("the departure to be handed out", || counted.went() == 1);
        let events = closing.heard.events();
        let told_first = events.first().map(|(_, zid)| *zid);
        let other = zids
            .into_iter()
            .find(|zid| Some(*zid) != told_first)
            .expect("two diallers");
        assert_eq!(
            events,
            [
                (Z_SAMPLE_KIND_PUT, told_first.expect("a history")),
                (Z_SAMPLE_KIND_PUT, other),
                (Z_SAMPLE_KIND_DELETE, other),
            ],
            "both faces in the history, then the departure"
        );
        end(&world, counting, listener, [first, second, session]);
    }

    /// A history callback that reads the session's list of transports, and where it was called.
    struct ReadingTheList {
        listening: *const z_owned_session_t,
        /// For each call: how many transports the list held, and the thread that called.
        read: StdMutex<Vec<(usize, std::thread::ThreadId)>>,
    }

    unsafe extern "C" fn count_transport(_: *mut z_loaned_transport_t, context: *mut c_void) {
        // SAFETY: the context is the caller's count, standing for the call.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    unsafe extern "C" fn reading_the_list(
        _: *mut z_loaned_transport_event_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context is the test's leaked `ReadingTheList`, whose session stands while
        // its listener is declared.
        let reading = unsafe { &*context.cast::<ReadingTheList>() };
        let counted = AtomicUsize::new(0);
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites.
        let mut closure: z_owned_closure_transport_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure whose context, the count, outlives the call that consumes it.
        let made = unsafe {
            z_closure_transport(
                &mut closure,
                Some(count_transport),
                None,
                core::ptr::from_ref(&counted).cast_mut().cast(),
            )
        };
        // SAFETY: the session stands; the closure is consumed by the call.
        let listed = unsafe {
            z_info_transports(
                z_session_loan(&*reading.listening),
                z_closure_transport_move(&mut closure),
            )
        };
        if made == Z_OK && listed == Z_OK {
            reading
                .read
                .lock()
                .expect("an unpoisoned lock")
                .push((counted.load(Ordering::SeqCst), std::thread::current().id()));
        }
    }

    /// How long the test waits for the declaring thread's answer before it calls the run stalled:
    /// a guard against a hang, never a verdict.
    const STALL: Duration = Duration::from_secs(30);

    /// A history callback runs on the thread that declares, before the declare returns, with no
    /// lock of the engine held, so one that reads the session's list of transports completes and
    /// reads the face its history told. The declare runs on a thread of its own so that a wait on
    /// itself is reported, past [`STALL`], rather than hanging the run: a liveness property has
    /// no verdict but the guard. Turned red by a history called under the engine's lock, whose
    /// list read waits on that lock.
    #[test]
    fn a_history_callback_that_reads_the_transports_completes() {
        /// The test's session and context, reached from the declaring thread.
        struct Across(*const z_owned_session_t, *const ReadingTheList);
        // SAFETY: both stand until the declaring thread has answered, which the test waits for
        // before it lets either go, and each is reached through its own locks.
        unsafe impl Send for Across {}

        let counted: &'static Counted = leaked(Counted::default());
        let world = World::new();
        let session = world.listening();
        let mut counting = count_links(&session, counted);
        let dialler = world.dialling();
        world.turns_until("the dialler's arrival to be handed out", || {
            counted.came() == 1
        });
        let reading = leaked(ReadingTheList {
            listening: session.place(),
            read: StdMutex::new(Vec::new()),
        });
        let across = Across(session.place(), reading);
        let (answered, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let across = across;
            let mut listener =
                transport_listener(across.0, reading_the_list, across.1.cast_mut().cast(), true);
            // SAFETY: the context stands for the test's run.
            let calls = unsafe { &*across.1 }
                .read
                .lock()
                .expect("an unpoisoned lock")
                .len();
            // SAFETY: the handle the declare wrote, let go of once.
            let undeclared = unsafe {
                z_undeclare_transport_events_listener(z_transport_events_listener_move(
                    &mut listener,
                ))
            };
            answered
                .send((calls, undeclared, std::thread::current().id()))
                .ok();
        });
        let (calls, undeclared, declaring) = answers
            .recv_timeout(STALL)
            .expect("STALL: a declare whose history reads the transports returns");
        assert_eq!(calls, 1, "the history was told before the declare returned");
        assert_eq!(undeclared, Z_OK);
        assert_eq!(
            *reading.read.lock().expect("an unpoisoned lock"),
            [(1, declaring)],
            "the history read the one transport, on the declaring thread"
        );
        // SAFETY: the handle the declare wrote, let go of once, here.
        unsafe {
            assert_eq!(
                z_undeclare_link_events_listener(z_link_events_listener_move(&mut counting)),
                Z_OK
            );
        }
        world.end([dialler, session]);
    }
}

/// The listener doors are rows of the one declaration body, keyless.
#[cfg(test)]
mod listener_door_tests {
    use super::*;

    /// A listener's options are read for what they ask: NULL asks for no history and every
    /// transport, and a filled struct's `history` and moved transport reach the declaration.
    /// Turned red by a reader that drops `history` or the transport.
    #[test]
    fn a_listeners_options_are_read_for_what_they_ask() {
        // SAFETY: null options.
        assert!(!unsafe { transport_listener_history(core::ptr::null()) });
        let transport = z_transport_events_listener_options_t { history: true };
        // SAFETY: options of this frame.
        assert!(unsafe { transport_listener_history(&transport) });

        // SAFETY: null options.
        let (history, moved) = unsafe { link_listener_asks(core::ptr::null()) };
        assert!(!history);
        assert!(moved.is_null(), "NULL options hear every transport");
        let mut target = core::mem::MaybeUninit::<z_moved_transport_t>::uninit();
        let link = z_link_events_listener_options_t {
            history: true,
            transport: target.as_mut_ptr(),
        };
        // SAFETY: options of this frame; the transport is only named, never read.
        let (history, moved) = unsafe { link_listener_asks(&link) };
        assert!(history, "the caller's history flag is read");
        assert_eq!(
            moved,
            target.as_mut_ptr(),
            "the caller's transport is the one taken"
        );
    }

    static DROPS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn counted_drop(_context: *mut c_void) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// A NULL session refuses a listener with `_Z_ERR_SESSION_CLOSED` before its closure is taken,
    /// as pico does: the closure is still the caller's and its drop has not run, and the owned
    /// block is left null; a null closure is refused with `Z_ERR_NULL`. Turned red by a kind that
    /// adopts the closure before it reads the session (the caller's closure is nulled, and its
    /// drop runs).
    #[test]
    fn a_listener_on_no_session_leaves_the_closure_the_callers() {
        let before = DROPS.load(Ordering::SeqCst);
        let mut closure = z_moved_closure_transport_event_t {
            _this: z_owned_closure_transport_event_t {
                context: core::ptr::null_mut(),
                call: None,
                drop: Some(counted_drop),
            },
        };
        // SAFETY: a listener's null value is all zero bits; it is filled with stale words.
        let mut listener: z_owned_transport_events_listener_t = unsafe { core::mem::zeroed() };
        listener.handle = 0xAA as *mut c_void;
        // SAFETY: a null session; a live block and closure of this frame.
        let rc = unsafe {
            z_declare_transport_events_listener(
                core::ptr::null(),
                &mut listener,
                &mut closure,
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_SESSION_CLOSED);
        assert!(listener.handle.is_null(), "the owned block is left null");
        assert!(
            closure._this.drop.is_some(),
            "the closure is still the caller's"
        );
        assert_eq!(DROPS.load(Ordering::SeqCst), before);
        // SAFETY: a null session and closure.
        let rc = unsafe {
            z_declare_background_link_events_listener(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no closure");
    }

    /// Both listeners' undeclarations are one body, idempotent on a null pointer and a null
    /// handle. Turned red by a body that reads through a null moved listener.
    #[test]
    fn an_undeclared_null_listener_is_a_success() {
        // SAFETY: a listener's null value is all zero bits.
        let mut listener: z_moved_link_events_listener_t = unsafe { core::mem::zeroed() };
        // SAFETY: null pointers and a null listener.
        unsafe {
            assert_eq!(
                z_undeclare_link_events_listener(core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(z_undeclare_link_events_listener(&mut listener), Z_OK);
            assert_eq!(
                z_undeclare_transport_events_listener(core::ptr::null_mut()),
                Z_OK
            );
        }
    }
}
