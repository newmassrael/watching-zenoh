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
//!   string, empty array, `false`). In the pico preset they are the same here.
//!   With `link-accessors` (off by default) each answers what the link said:
//!   `z_link_interfaces` the NICs its stack named as it came up,
//!   `z_link_auth_identifier` the common name of the certificate its TLS or QUIC
//!   peer presented and `z_link_priorities` the band its handshake settled, each
//!   asked back of the session by where the link's row names them while that link
//!   stands, and nothing once it went or another link took its place;
//!   `z_link_group` a member's group; `z_link_reliability` a unicast link's. The
//!   link value keeps no block for them, only the words its texts leave unused
//!   (`LinkReach`).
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

    /// The two words the text leaves unused, pico's deleter and its context: where a link keeps
    /// what reaches the session it was read from (`LinkReach`), no part of the text's block.
    #[cfg(feature = "link-accessors")]
    fn words(&self) -> [usize; 2] {
        [self._deleter, self._context]
    }

    /// This text with `words` in its two unused words.
    #[cfg(feature = "link-accessors")]
    fn with_words(self, [deleter, context]: [usize; 2]) -> Self {
        Self {
            _deleter: deleter,
            _context: context,
            ..self
        }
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

/// The place word of a group member's link, which names no face of the session: a member is a peer
/// its group's face holds, and what a program reads of it is its value's own.
#[cfg(feature = "link-accessors")]
const MEMBER_PLACE: usize = usize::MAX;

/// What a link value keeps of where it was read (`link-accessors`), in the two words each of its
/// texts leaves unused, so the value holds no block and no count beyond zenoh-pico's link: in its
/// `src`'s, the engine of the session that handed it out (`EngineHandle::at`); in its `dst`'s,
/// where that engine keeps what the link said as it came up (`FaceLinkRow::said`), or, for a
/// member of a group, the member's place word and no generation. A clone copies it, a drop lets
/// nothing go for it, and the null link's names no engine and no link.
#[cfg(feature = "link-accessors")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LinkReach {
    engine: wz_capi_port::cancellation::EngineAt,
    said: wz_session_core::face::SaidAt,
}

#[cfg(feature = "link-accessors")]
impl LinkReach {
    /// Where the link of `row` was read: of the engine `engine` reaches.
    fn of_row(engine: &crate::session::EngineHandle, row: &FaceLinkRow) -> Self {
        let said = if row.group.is_some() {
            wz_session_core::face::SaidAt {
                place: MEMBER_PLACE,
                generation: 0,
            }
        } else {
            row.said
        };
        Self {
            engine: engine.at(),
            said,
        }
    }

    /// What `link` keeps of where it was read.
    fn of(link: &z_loaned_link_t) -> Self {
        let [row, generation] = link.src.words();
        let [place, said] = link.dst.words();
        Self {
            engine: wz_capi_port::cancellation::EngineAt {
                // Exposed as the word was written (`Self::kept_in`), or the null link's zero.
                row: core::ptr::with_exposed_provenance(row),
                // Written from a `u32` (`Self::kept_in`), so the word holds no more.
                generation: generation as u32,
            },
            said: wz_session_core::face::SaidAt {
                place,
                generation: said,
            },
        }
    }

    /// `link`, keeping this.
    fn kept_in(self, link: z_loaned_link_t) -> z_loaned_link_t {
        z_loaned_link_t {
            src: link
                .src
                // The word is the C struct's, an integer, so the pointer it is read back as
                // (`Self::of`) has to be exposed here.
                .with_words([
                    self.engine.row.expose_provenance(),
                    self.engine.generation as usize,
                ]),
            dst: link.dst.with_words([self.said.place, self.said.generation]),
            ..link
        }
    }

    /// Whether the link is a member of a group.
    fn is_member(&self) -> bool {
        self.said.generation == 0 && self.said.place == MEMBER_PLACE
    }

    /// The NICs the link sits on, as its stack named them when it came up, asked back of the
    /// session that handed the link out while that link stands: an array of them, empty where the
    /// stack named none. The null array, as zenoh-pico's stub answers, where the stack could not
    /// say, for a member of a group, once the link went or another link came up at its place, once
    /// the session closed, and when the heap refuses the array.
    fn interfaces(&self) -> z_owned_string_array_t {
        // SAFETY: what a link keeps was written from a handle of this process's engines
        // (`Self::of_row`), or is the null link's zero, which names no engine.
        let handle = unsafe { crate::session::EngineHandle::at_row(self.engine) };
        handle
            .upgrade()
            .and_then(|engine| {
                engine.with_said_link(self.said, |said| {
                    said.interfaces.map(|names| {
                        z_owned_string_array_t::of_copies(
                            names.len(),
                            names.iter().map(str::as_bytes),
                        )
                    })
                })
            })
            .flatten()
            .unwrap_or_else(z_owned_string_array_t::null_value)
    }

    /// The first and the last of the priorities the link serves, each its number on the wire, as
    /// its handshake settled them, asked back of the session that handed the link out while that
    /// link stands. `None` for a link whose session negotiated no QoS, which is every link of a
    /// session of the zenoh-pico door, whose config states no QoS mode, for a member of a group,
    /// once the link went or another link came up at its place, and once the session closed.
    fn priorities(&self) -> Option<(u8, u8)> {
        // SAFETY: what a link keeps was written from a handle of this process's engines
        // (`Self::of_row`), or is the null link's zero, which names no engine.
        let handle = unsafe { crate::session::EngineHandle::at_row(self.engine) };
        handle
            .upgrade()
            .and_then(|engine| engine.with_said_link(self.said, |said| said.priorities))
            .flatten()
    }

    /// Writes into `out` the common name of the end certificate the link's peer presented, as its
    /// TLS or QUIC stack read it when the link came up, asked back of the session that handed the
    /// link out while that link stands. `out` is left at the null string, as zenoh-pico's stub
    /// answers, for a link that carries no certificate or whose peer presented none or one whose
    /// subject names none, for a member of a group, once the link went or another link came up at
    /// its place, once the session closed, and when the heap refuses the copy.
    ///
    /// # Safety
    ///
    /// `out` points at a string the caller may write, holding the null string.
    unsafe fn write_auth_identifier(&self, out: *mut z_owned_string_t) {
        // SAFETY: what a link keeps was written from a handle of this process's engines
        // (`Self::of_row`), or is the null link's zero, which names no engine.
        let handle = unsafe { crate::session::EngineHandle::at_row(self.engine) };
        if let Some(engine) = handle.upgrade() {
            // A refused copy leaves the null string, a call with no result's answer.
            let _ = engine.with_said_link(self.said, |said| {
                said.cert_common_name
                    // SAFETY: `out` is the caller's to write (this function's contract).
                    .map(|name| unsafe { store_owned_string(out, name.as_bytes()) })
            });
        }
    }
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

#[cfg(feature = "link-accessors")]
impl ConnEvent {
    /// This event, a link's keeping where it was read: of `engine`, from `row` (`LinkReach`).
    fn reached(self, engine: &crate::session::EngineHandle, row: &FaceLinkRow) -> Self {
        match self {
            Self::Link(event, cause) => Self::Link(
                z_loaned_link_event_t {
                    link: LinkReach::of_row(engine, row).kept_in(event.link),
                    ..event
                },
                cause,
            ),
            transport => transport,
        }
    }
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

/// How the rows of a hub are shared between its two planes: `TRANSPORTS` rows the transport
/// listeners' and `LINKS` the link listeners', each plane held to its own share whatever its
/// session's limits leave unbounded.
struct PlaneShares<const TRANSPORTS: usize, const LINKS: usize>;

impl<const TRANSPORTS: usize, const LINKS: usize> PlaneShares<TRANSPORTS, LINKS> {
    /// The rows of both shares.
    const ROWS: usize = TRANSPORTS + LINKS;

    /// The share of `plane`.
    const fn of(plane: ListenerPlane) -> usize {
        match plane {
            ListenerPlane::Transports => TRANSPORTS,
            ListenerPlane::Links => LINKS,
        }
    }
}

/// The shares of a hub's rows: the build's listeners of each plane.
type HubShares = PlaneShares<
    { wz_session_core::caps::MAX_TRANSPORT_EVENTS_LISTENERS },
    { wz_session_core::caps::MAX_LINK_EVENTS_LISTENERS },
>;

/// The storage of a hub's rows: both planes' shares ([`HubShares`]). A session makes as many of
/// them as its own limits admit (`Table::write_in`).
type ListenerRows = PlacedRows<ListenerRow, { HubShares::ROWS }>;

/// The rows of a hub ([`ListenerRows`]).
const ROWS: usize = ListenerRows::ROWS;

/// A hub's listeners: one table of rows, each naming the plane of the listener that holds it, the
/// most listeners of each plane its session holds, and the id the next listener of either plane is
/// given.
struct Table {
    rows: ListenerRows,
    /// The session's `MAX_TRANSPORT_EVENTS_LISTENERS`, as its limits state it, at most the
    /// plane's share of the rows.
    transports: Quota,
    /// The session's `MAX_LINK_EVENTS_LISTENERS`, as its limits state it, at most the plane's
    /// share of the rows.
    links: Quota,
    last_id: u64,
}

impl Table {
    /// The table of a session that holds at most `transports` transport listeners and `links`
    /// link listeners, each within its plane's share of the rows, made in `place` and lent back: a
    /// row made for each, and no listener.
    fn write_in(
        place: &mut core::mem::MaybeUninit<Self>,
        transports: Quota,
        links: Quota,
    ) -> &mut Self {
        let transports =
            transports.tighter(Quota::at_most(HubShares::of(ListenerPlane::Transports)));
        let links = links.tighter(Quota::at_most(HubShares::of(ListenerPlane::Links)));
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

impl KeptListener {
    /// Where the listener lies.
    fn listener(&self) -> *mut Listener {
        self.0.get().cast::<Listener>()
    }
}

/// A call of the listener of a row of a hub, made out of the hub's lock: the row counts it, so
/// its listener stands until it is dropped, which ends the listener if its row was taken off the
/// hub meanwhile.
struct Call<'h> {
    hub: &'h Connectivity,
    at: usize,
    /// The storage of the row's listener.
    kept: &'h KeptListener,
}

impl Call<'_> {
    /// The listener called.
    fn listener(&self) -> &Listener {
        // SAFETY: the row counts this call, so its listener is whole and is not ended until the
        // call is dropped.
        unsafe { &*self.kept.listener() }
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
    /// The engine that keeps the hub, which each link it tells keeps (`LinkReach`): a handle,
    /// which keeps nothing of the engine standing.
    #[cfg(feature = "link-accessors")]
    engine: crate::session::EngineHandle,
}

impl Connectivity {
    /// A session's hub with no listener made at `place`, in the value `engine`'s session keeps for
    /// this ABI (`crate::session_value::SessionValue::keep_in`), with its locks made
    /// where it lies: one holder and no count, every reach of it borrowing it through an engine it
    /// holds, and of each plane as many listeners as `limits`, the session's, state.
    ///
    /// # Safety
    /// As [`Self::init_at`]'s, of `place`.
    pub(crate) unsafe fn make_at(
        place: NonNull<Self>,
        engine: &crate::session::EngineHold,
        limits: &SessionLimits,
    ) {
        // SAFETY: the caller's.
        unsafe { Self::init_at(place, limits) };
        // SAFETY: the caller's; the field is written once, before the hub is read.
        #[cfg(feature = "link-accessors")]
        unsafe {
            addr_of_mut!((*place.as_ptr()).engine)
                .write(crate::session::EngineHold::downgrade(engine));
        }
        #[cfg(not(feature = "link-accessors"))]
        let _ = engine;
    }

    /// A hub with no listener made at `at`, its lock made where it stays, holding of each plane
    /// as many listeners as `limits` state.
    ///
    /// # Safety
    /// `at` is valid for writes of a hub and aligned for it, holds none, and is not moved while
    /// the hub stands.
    unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits) {
        let at = at.as_ptr();
        let (transports, links) = (
            limits.max_transport_events_listeners(),
            limits.max_link_events_listeners(),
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

    /// The hub `engine` keeps for this ABI, borrowed while it is held.
    pub(crate) fn of(engine: &crate::session::EngineHold) -> Option<&Self> {
        crate::session_value::SessionValue::of(engine).map(crate::session_value::SessionValue::hub)
    }

    /// The listener of `plane` owed change `change` of the first row from `at` on that holds
    /// one, counted as called in its row, with `at` moved past its row; `None` past the last row.
    /// A listener started past the change (`ListenerRow::since`) is not owed it: its history held
    /// what it did. The table's lock is let go of before this returns, so a call made with the
    /// listener does not wait on it.
    fn next_listener(&self, plane: ListenerPlane, change: u64, at: &mut usize) -> Option<Call<'_>> {
        let mut table = lock(&self.listeners);
        while let Some((row, kept)) = table.rows.get_mut(*at).zip(self.kept.get(*at)) {
            let here = *at;
            *at = here.saturating_add(1);
            if row.tells(plane) && row.since <= change {
                row.calls = row.calls.saturating_add(1);
                return Some(Call {
                    hub: self,
                    at: here,
                    kept,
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
        let Some((row, kept)) = table.rows.get_mut(at).zip(self.kept.get(at)) else {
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
            unsafe { end_listener(kept.listener()) };
        }
    }

    /// The row of listener `id` among those the hub tells, or of any of them for `None`, marked
    /// leaving; `None` when it names none.
    // Out of line: an undeclaration and the end of the session take a row by this one body.
    #[inline(never)]
    fn take(&self, id: Option<u64>) -> Option<usize> {
        let mut table = lock(&self.listeners);
        let (at, row) = table.rows.iter_mut().enumerate().find(|(_, row)| {
            matches!(row.standing, Standing::Told { id: of, .. } if id.is_none_or(|want| want == of))
        })?;
        row.standing = Standing::Leaving;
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
        if let Some(kept) = self.kept.get(at) {
            // SAFETY: a leaving row's listener is ended only once this marks it left below.
            unsafe { &*kept.listener() }.delivery.retire();
        }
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
        let id = table.last_id.wrapping_add(1);
        let Some(at) = table.free_row(plane) else {
            return Err(closure);
        };
        let Some((row, kept)) = table.rows.get_mut(at).zip(self.kept.get(at)) else {
            return Err(closure);
        };
        // SAFETY: a free row's storage holds no listener and nothing reaches it; the door erased a
        // callback of `plane`.
        unsafe {
            Listener::write_in(
                NonNull::new_unchecked(kept.listener()),
                plane,
                shape,
                filter,
                closure,
            );
        }
        *row = ListenerRow {
            standing: Standing::Told { id, plane },
            since,
            calls: 1,
        };
        table.last_id = id;
        Ok((
            id,
            Call {
                hub: self,
                at,
                kept,
            },
        ))
    }

    /// A row of a face that arrived or left: tell every listener, in pico's order.
    ///
    /// Arrival is the transport, at the face's first row, then each link; departure is each
    /// link, then the transport, at the face's last row. A face with no link is told by one row,
    /// which is its transport alone; a link that joined a face that stands, or left it, by its
    /// link's row alone.
    pub(crate) fn on_face_row(&self, kind: FaceEventKind, told: &NumberedRow) {
        let row = &told.row;
        let has_link = row.links > 0;
        // A link that joined a face that stands or left it is its link's event alone: its
        // transport neither came nor went.
        let of_face = kind.of_face();
        if kind.is_arrival() {
            if of_face && row.link == 0 {
                self.fan(ListenerPlane::Transports, Z_SAMPLE_KIND_PUT, told);
            }
            if has_link {
                self.fan(ListenerPlane::Links, Z_SAMPLE_KIND_PUT, told);
            }
        } else {
            if has_link {
                self.fan(ListenerPlane::Links, Z_SAMPLE_KIND_DELETE, told);
            }
            if of_face && row.is_last_of_face() {
                self.fan(ListenerPlane::Transports, Z_SAMPLE_KIND_DELETE, told);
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
                    #[cfg(feature = "link-accessors")]
                    let event = event.reached(&self.engine, row);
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
                        #[cfg(feature = "link-accessors")]
                        let event = event.reached(&hub.engine, &row);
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
        let Self {
            listeners, kept, ..
        } = self;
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
            $crate::abi::owned_row!(drop $owned, $drop, facts || $crate::abi::CLOSURE);
            let _ = $crate::abi::closure_drop(closure.cast());
        }

        /// Take a moved closure, nulling the source so its `drop` runs once.
        #[no_mangle]
        pub unsafe extern "C" fn $take(closure: *mut $owned, src: *mut $moved) {
            $crate::abi::owned_row!(take $owned, $take, facts || $crate::abi::CLOSURE);
            $crate::abi::obj_move(closure.cast(), src.cast(), $crate::abi::CLOSURE);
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

    /// The facts the gravestone test reads of the value: its bytes, live while any is set.
    #[cfg(test)]
    fn owned(&self) -> crate::abi::TypeFacts {
        crate::abi::TypeFacts::of_bytes(usize::from(self.size), None)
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
                // What the link keeps in the words its texts leave unused reaches the session and
                // owns nothing, so the copy keeps it as the source does.
                #[cfg(feature = "link-accessors")]
                Ok(copy) => text.write(copy.with_words((*text).words())),
                #[cfg(not(feature = "link-accessors"))]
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

/// Release what the value at `obj` owns, a link's texts, and leave it null (pico `z_*_drop`): the
/// rule's one body, which passes over a null pointer and the null value a move leaves, here once
/// for every value type, the texts' release read from the facts.
///
/// # Safety
/// `obj` is null or points at a value of the type `facts` describes, of which no bitwise copy
/// is still in use.
#[inline(never)]
unsafe fn value_drop(obj: *mut u8, facts: &ValueFacts) {
    let _ = crate::abi::retire_with(
        obj,
        Z_OK,
        usize::from(facts.size),
        crate::abi::Live::Bytes,
        |obj| {
            if let Some(at) = facts.texts_at {
                let texts = obj.add(usize::from(at)).cast::<ConnText>();
                for k in 0..LINK_TEXTS {
                    (*texts.add(k)).release();
                }
            }
            Z_OK
        },
    );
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
            crate::abi::owned_row!(take $owned, $take, facts || $facts.owned());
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
            crate::abi::owned_row!(drop $owned, $drop, facts || $facts.owned());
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

/// The link's multicast group (pico `z_link_group`). With `link-accessors`, a member's group,
/// written as pico writes the endpoint it was joined by (the member's `src`), and the null string
/// for a unicast link, which is of no group, and when the heap refuses the copy. Without it the
/// null string, as pico's stub answers. A null `str_out` is left alone.
#[no_mangle]
pub unsafe extern "C" fn z_link_group(
    link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) {
    if str_out.is_null() {
        return;
    }
    *str_out = z_owned_string_t::null_value();
    #[cfg(feature = "link-accessors")]
    if let Some(link) = link.as_ref() {
        if LinkReach::of(link).is_member() {
            // A refused copy leaves the null string written above, a call with no result's answer.
            let _ = copy_text(&link.src, str_out);
        }
    }
    #[cfg(not(feature = "link-accessors"))]
    let _ = link;
}

/// The link's authenticated identity (pico `z_link_auth_identifier`). With `link-accessors`, as
/// zenoh's `Link::auth_identifier` answers it (`zenoh/src/api/info.rs` @
/// `LinkAuthId::Tls(Some(s)) | LinkAuthId::Quic(Some(s)) => Some(s.clone()),`): the common name
/// of the end certificate the peer of a TLS or QUIC link presented, asked back of the session
/// while that link stands (`LinkReach::write_auth_identifier`); the null string for every other
/// link, once the link went and where nothing names one. Without it the null string, as pico's
/// stub answers. A null `str_out` is left alone.
#[no_mangle]
pub unsafe extern "C" fn z_link_auth_identifier(
    link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) {
    if str_out.is_null() {
        return;
    }
    *str_out = z_owned_string_t::null_value();
    #[cfg(feature = "link-accessors")]
    if let Some(link) = link.as_ref() {
        LinkReach::of(link).write_auth_identifier(str_out);
    }
    #[cfg(not(feature = "link-accessors"))]
    let _ = link;
}

/// The network interfaces the link uses (pico `z_link_interfaces`). With `link-accessors`, the
/// NICs the link's stack named for its own end as it came up, asked back of the session that
/// handed the link out while that link stands (`LinkReach::interfaces`); the null array once the
/// link went, or another link came up at its place, and where nothing names them. Without it the
/// null array, as pico's stub answers. A null `interfaces_out` is left alone.
#[no_mangle]
pub unsafe extern "C" fn z_link_interfaces(
    link: *const z_loaned_link_t,
    interfaces_out: *mut z_owned_string_array_t,
) {
    if interfaces_out.is_null() {
        return;
    }
    #[cfg(feature = "link-accessors")]
    let interfaces = link
        .as_ref()
        .map_or_else(z_owned_string_array_t::null_value, |link| {
            LinkReach::of(link).interfaces()
        });
    #[cfg(not(feature = "link-accessors"))]
    let interfaces = {
        let _ = link;
        z_owned_string_array_t::null_value()
    };
    *interfaces_out = interfaces;
}

/// The link's priority range (pico `z_link_priorities`). With `link-accessors`, the band the
/// link's handshake settled, as upstream's link reports it (`zenoh/src/api/info.rs` @
/// `let priorities = if is_qos {`), asked back of the session that handed the link out while
/// that link stands (`LinkReach::priorities`): its first and last priority, each its number on
/// the wire, written to `min_out` and `max_out` with `true`. `false`, nothing written, for a
/// link whose session negotiated no QoS, for a member of a group, once the link went, and for a
/// null link or a null out. Without it `false`, as pico's stub answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_priorities(
    link: *const z_loaned_link_t,
    min_out: *mut u8,
    max_out: *mut u8,
) -> bool {
    #[cfg(feature = "link-accessors")]
    if let Some(link) = link
        .as_ref()
        .filter(|_| !min_out.is_null() && !max_out.is_null())
    {
        if let Some((min, max)) = LinkReach::of(link).priorities() {
            *min_out = min;
            *max_out = max;
            return true;
        }
    }
    #[cfg(not(feature = "link-accessors"))]
    let _ = (link, min_out, max_out);
    false
}

/// The link's reliability (pico `z_link_reliability`). With `link-accessors`, a unicast link's,
/// as `z_link_is_reliable` reads it, written to `reliability_out` with `true`; `false`, nothing
/// written, for a member of a group, which states none of its own, a null link and a null
/// `reliability_out`. Without it `false`, as pico's stub answers.
#[no_mangle]
pub unsafe extern "C" fn z_link_reliability(
    link: *const z_loaned_link_t,
    reliability_out: *mut c_int,
) -> bool {
    #[cfg(feature = "link-accessors")]
    if let Some(link) = link.as_ref().filter(|_| !reliability_out.is_null()) {
        if zid_is_set(&link.zid) && !LinkReach::of(link).is_member() {
            let reliability = if link.is_reliable {
                crate::pubsub::Z_RELIABILITY_RELIABLE
            } else {
                crate::pubsub::Z_RELIABILITY_BEST_EFFORT
            };
            // Both values are small, and the C enum is an `int` wide.
            *reliability_out = reliability as c_int;
            return true;
        }
    }
    #[cfg(not(feature = "link-accessors"))]
    let _ = (link, reliability_out);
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
        #[cfg(feature = "link-accessors")]
        let engine = crate::session::EngineHold::downgrade(crate::session::engine_held(handle));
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
            #[cfg(feature = "link-accessors")]
            let link = LinkReach::of_row(&engine, &row).kept_in(link);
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
            crate::abi::owned_row!(take $owned, $take);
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
    _stated: crate::door::Stated,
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
    _stated: crate::door::Stated,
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
    _stated: crate::door::Stated,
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
    /// as the driver's ends write them, an end whose locator is of the longest length a link is
    /// admitted with whole too.
    ///
    /// # Control
    ///
    /// A door that writes the row's ends with another scheme, or writes none, reds the TCP
    /// link's assertion; one that holds a name of the bound in a shorter place reds the pipe's.
    #[test]
    fn a_links_ends_are_written_where_they_are_handed_out() {
        let local = core::net::SocketAddr::from(([10, 0, 0, 2], 40000));
        let peer = core::net::SocketAddr::from(([10, 0, 0, 1], 7447));
        let long = "p".repeat(wz_session_core::caps::MAX_LOCATOR_LEN - "unixpipe/".len());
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

    /// The text of a group whose endpoint is the longest a session joins one by is handed out
    /// whole. Turned red by a place that holds a group's endpoint in fewer bytes than its join
    /// takes.
    #[test]
    fn a_groups_text_of_the_bound_is_written_whole() {
        let keys = "udp/224.0.0.224:7447#iface=";
        let bound = wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN;
        let iface = "i".repeat(bound - keys.len());
        let joined = format!("{keys}{iface}");
        let (member, texts) = member_of(&joined);
        let held = HeldLink(link_of_row(&member, &texts).expect("the test's heap"));
        assert_eq!(
            held.0.src.as_bytes(),
            format!("udp/224.0.0.224:7447iface={iface}").as_bytes()
        );
        assert_eq!(held.0.dst.as_bytes(), b"udp/192.0.2.9:7447");
    }

    /// The longest endpoint a link is opened by is one its text holds whole, and one byte more is
    /// refused where it is opened, so no link stands with a text its readers cannot be told.
    /// Turned red by an open that takes a longer endpoint than a link's text holds, or by a place
    /// of a link's text shorter than the longest an open takes.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn an_endpoint_past_what_a_links_text_holds_is_refused_where_it_is_opened() {
        let bound = wz_session_core::caps::MAX_LOCATOR_LEN;
        let endpoint = |len: usize| format!("tcp/{}:9000", "h".repeat(len - "tcp/:9000".len()));
        let longest = endpoint(bound);
        assert_eq!(crate::endpoint::checked_endpoint(&longest), Ok(()));
        let (told, texts) = row(3, &longest);
        let held = HeldLink(link_of_row(&told, &texts).expect("the test's heap"));
        assert_eq!(held.0.src.as_bytes(), longest.as_bytes());
        assert_eq!(
            crate::endpoint::checked_endpoint(&endpoint(bound + 1)),
            Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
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

    /// The bytes of the string `write` writes, `None` for the null string; the string is dropped.
    ///
    /// # Safety
    /// `write` writes an owned string of this library, or the null one, through its argument.
    unsafe fn string_out(write: impl FnOnce(*mut z_owned_string_t)) -> Option<Vec<u8>> {
        use crate::bytes::{
            z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
            z_string_move,
        };
        let mut out = MaybeUninit::<z_owned_string_t>::uninit();
        write(out.as_mut_ptr());
        let mut out = out.assume_init();
        let bytes = z_internal_string_check(&out).then(|| {
            let loaned = z_string_loan(&out);
            let len = z_string_len(loaned);
            if len == 0 {
                Vec::new()
            } else {
                core::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), len).to_vec()
            }
        });
        z_string_drop(z_string_move(&mut out));
        bytes
    }

    /// The strings of the array `write` writes, `None` for the null array; the array is dropped.
    ///
    /// # Safety
    /// `write` writes an owned array of this library, or the null one, through its argument.
    unsafe fn array_out(write: impl FnOnce(*mut z_owned_string_array_t)) -> Option<Vec<Vec<u8>>> {
        use crate::bytes::{z_string_data, z_string_len};
        use crate::string_array::{
            z_internal_string_array_check, z_string_array_drop, z_string_array_get,
            z_string_array_len, z_string_array_loan, z_string_array_move,
        };
        let mut out = MaybeUninit::<z_owned_string_array_t>::uninit();
        write(out.as_mut_ptr());
        let mut out = out.assume_init();
        let strings = z_internal_string_array_check(&out).then(|| {
            let loaned = z_string_array_loan(&out);
            (0..z_string_array_len(loaned))
                .map(|k| {
                    let string = z_string_array_get(loaned, k);
                    let len = z_string_len(string);
                    if len == 0 {
                        Vec::new()
                    } else {
                        core::slice::from_raw_parts(z_string_data(string).cast::<u8>(), len)
                            .to_vec()
                    }
                })
                .collect()
        });
        z_string_array_drop(z_string_array_move(&mut out));
        strings
    }

    /// In the pico preset the five accessors zenoh-pico leaves as stubs answer as its stubs do, for
    /// a unicast link and a member's alike: the null string, the null array and `false`, nothing
    /// written. Turned red by an accessor that answers a fact without `link-accessors`.
    #[cfg(not(feature = "link-accessors"))]
    #[test]
    fn the_preset_answers_the_link_accessors_as_picos_stubs() {
        for (told, texts) in [
            row(3, "tcp/127.0.0.1:7447"),
            member_of("udp/224.0.0.224:7447"),
        ] {
            let held = HeldLink(link_of_row(&told, &texts).expect("the test's heap"));
            // SAFETY: the link is the test's, and every out a local.
            unsafe {
                assert_eq!(string_out(|out| z_link_group(&held.0, out)), None);
                assert_eq!(string_out(|out| z_link_auth_identifier(&held.0, out)), None);
                assert_eq!(array_out(|out| z_link_interfaces(&held.0, out)), None);
                let (mut min, mut max) = (7, 7);
                assert!(!z_link_priorities(&held.0, &mut min, &mut max));
                assert_eq!((min, max), (7, 7), "nothing written");
                let mut reliability: c_int = 7;
                assert!(!z_link_reliability(&held.0, &mut reliability));
                assert_eq!(reliability, 7, "nothing written");
            }
        }
    }

    /// `row`'s link as `z_info_links` hands it out of an engine that no session holds.
    #[cfg(feature = "link-accessors")]
    fn reached_link(row: &FaceLinkRow, texts: &LinkTexts) -> HeldLink {
        let link = link_of_row(row, texts).expect("the test's heap");
        HeldLink(LinkReach::of_row(&crate::session::EngineHandle::vacant(), row).kept_in(link))
    }

    /// A member's link names its group as pico writes the endpoint it was joined by, and states
    /// neither NICs nor a reliability of its own. Turned red by a member read as a unicast link
    /// (its group the null string, a reliability written), or by a group read from another text.
    #[cfg(feature = "link-accessors")]
    #[test]
    fn a_members_link_names_its_group_and_no_nic_or_reliability() {
        let (member, texts) = member_of("udp/224.0.0.224:7447#iface=lo");
        let held = reached_link(&member, &texts);
        // SAFETY: the link is the test's, and every out a local.
        unsafe {
            assert_eq!(
                string_out(|out| z_link_group(&held.0, out)).as_deref(),
                Some(&b"udp/224.0.0.224:7447iface=lo"[..])
            );
            assert_eq!(array_out(|out| z_link_interfaces(&held.0, out)), None);
            let mut reliability: c_int = 7;
            assert!(!z_link_reliability(&held.0, &mut reliability));
            assert_eq!(reliability, 7, "nothing written");
            assert_eq!(string_out(|out| z_link_auth_identifier(&held.0, out)), None);
            assert!(!z_link_priorities(&held.0, &mut 0, &mut 0));
        }
    }

    /// A unicast link is of no group and states its reliability as `z_link_is_reliable` reads it;
    /// what it keeps of where it was read is the row's, a clone keeps it and a drop leaves the null
    /// link's; a link of no session names no NIC. A null link and a null out answer nothing. Turned
    /// red by a clone that writes its texts' unused words anew (the clone then reaches nothing), by
    /// a reach read from other words than it was written to, or by a reliability not written.
    #[cfg(feature = "link-accessors")]
    #[test]
    fn a_unicast_link_states_its_reliability_and_a_clone_keeps_its_reach() {
        let (mut unicast, texts) = row(3, "tcp/127.0.0.1:7447");
        unicast.kind = Some(wz_session_core::link::LinkKind::Tcp);
        unicast.said = wz_session_core::face::SaidAt {
            place: 2,
            generation: 9,
        };
        let held = reached_link(&unicast, &texts);
        assert!(held.0.is_reliable, "CONTROL: a TCP link delivers reliably");
        assert_eq!(
            LinkReach::of(&held.0),
            LinkReach {
                engine: crate::session::EngineHandle::vacant().at(),
                said: unicast.said,
            }
        );
        // SAFETY: the links are the test's, and every out a local.
        unsafe {
            assert_eq!(
                string_out(|out| z_link_group(&held.0, out)),
                None,
                "a unicast link is of no group"
            );
            let mut reliability: c_int = 7;
            assert!(z_link_reliability(&held.0, &mut reliability));
            assert_eq!(reliability, crate::pubsub::Z_RELIABILITY_RELIABLE as c_int);
            assert_eq!(
                array_out(|out| z_link_interfaces(&held.0, out)),
                None,
                "a link of no session names no NIC"
            );
            let (mut min, mut max) = (9, 9);
            assert!(
                !z_link_priorities(&held.0, &mut min, &mut max),
                "a link of no session states no band"
            );
            assert_eq!((min, max), (9, 9), "nothing written");

            let mut copy = MaybeUninit::<z_owned_link_t>::uninit();
            assert_eq!(z_link_clone(copy.as_mut_ptr(), &held.0), Z_OK);
            let mut copy = copy.assume_init();
            assert_eq!(LinkReach::of(&copy._val), LinkReach::of(&held.0));
            z_link_drop(z_link_move(&mut copy));
            assert_eq!(
                LinkReach::of(&copy._val),
                LinkReach::of(&z_loaned_link_t::null())
            );

            let null = z_loaned_link_t::null();
            let mut reliability: c_int = 7;
            assert!(!z_link_reliability(&null, &mut reliability));
            assert!(!z_link_reliability(core::ptr::null(), &mut reliability));
            assert!(!z_link_reliability(&held.0, core::ptr::null_mut()));
            assert_eq!(reliability, 7, "nothing written");
            assert_eq!(
                array_out(|out| z_link_interfaces(core::ptr::null(), out)),
                None
            );
            assert_eq!(string_out(|out| z_link_group(core::ptr::null(), out)), None);
            assert!(!z_link_priorities(core::ptr::null(), &mut min, &mut max));
            assert!(!z_link_priorities(&held.0, core::ptr::null_mut(), &mut max));
            assert!(!z_link_priorities(&held.0, &mut min, core::ptr::null_mut()));
            z_link_interfaces(&held.0, core::ptr::null_mut());
            z_link_group(&held.0, core::ptr::null_mut());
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
            closed_whole: false,
            said: wz_session_core::face::SaidAt::NONE,
        };
        (row, texts)
    }
}

/// The rows of the listeners of a session of the cooperative engine, given back by their handles'
/// undeclarations and let go of as the session ends. A listener's closure may reach its session as
/// it is dropped, so one let go of under the session's lock fails the debug build's mark of a held
/// lock (`wz_platform::sync::SessionHeld`) at once instead of waiting on itself.
#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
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
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "time-base"
))]
mod history_tests {
    use super::*;
    use core::ptr::addr_of_mut;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex as StdMutex;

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

    /// A history link listener whose first call has another thread end the face it was told and
    /// turn the world until the listening session's faces show it gone, and waits for that
    /// thread's answer before it returns: the change is made while the history is read, by a
    /// thread that is not the declaring one.
    struct EndedElsewhere {
        heard: Heard,
        world: *const World,
        listening: *const z_owned_session_t,
        dialler: *mut Node,
        /// The face was gone from the faces that stand before the history went on; `false` when
        /// the other thread's turns ran out first.
        gone: AtomicBool,
    }

    /// The test's context, as the thread that ends the face reaches it.
    struct Elsewhere(*const EndedElsewhere);

    // SAFETY: the context and what it names stand until that thread has answered, which the call
    // that spawned it waits for, and each is reached through its own locks.
    unsafe impl Send for Elsewhere {}

    unsafe extern "C" fn ended_elsewhere(event: *mut z_loaned_link_event_t, context: *mut c_void) {
        // SAFETY: the context is the test's leaked `EndedElsewhere`, whose world and sessions
        // stand while its listener is declared; the event stands for the call.
        let (ending, event) = unsafe { (&*context.cast::<EndedElsewhere>(), &*event) };
        let first = ending.heard.events().is_empty();
        ending.heard.push(event.kind, event.link.zid.id);
        if !first {
            return;
        }
        let across = Elsewhere(core::ptr::from_ref(ending));
        let (answered, answer) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            let across = across;
            // SAFETY: the context stands until this thread answered.
            let ending = unsafe { &*across.0 };
            // SAFETY: the world and the sessions stand while the listener is declared, and the
            // dialler is reached by this thread alone until it answered.
            let (world, dialler, listening) =
                unsafe { (&*ending.world, &mut *ending.dialler, &*ending.listening) };
            let _ = world.close(dialler);
            answered
                .send(world.turn_until(|| standing(listening) == 0))
                .ok();
        });
        // No deadline: a change that waits for the history hangs here, which the lane's progress
        // limit ends, where a bound of the wall clock would fail a run whose host was only slow.
        let gone = answer.recv().unwrap_or(false);
        let _ = other.join();
        ending.gone.store(gone, Ordering::SeqCst);
    }

    /// A change another thread makes while a history is read is told after the history, the maker
    /// waiting for nothing: the listener hears the face come by its history, then go. Read once
    /// the transport listener declared first heard the departure, which it is told after the link
    /// listener. Turned red by a maker that waits for the history (the declare never returns), and
    /// by a hand-out that tells the change while the history is read, the departure before the
    /// arrival.
    #[test]
    fn a_change_another_thread_makes_while_a_history_is_read_is_told_after_it() {
        let counted: &'static Counted = leaked(Counted::default());
        let world = World::new();
        let session = world.listening();
        let counting = count_transports(&session, counted);
        let mut dialler = world.dialling();
        let zid = zid_of(&dialler);
        world.turns_until("the dialler's arrival to be handed out", || {
            counted.came() == 1
        });
        let ending = leaked(EndedElsewhere {
            heard: Heard::default(),
            world: core::ptr::from_ref(&*world),
            listening: session.place(),
            dialler: addr_of_mut!(dialler),
            gone: AtomicBool::new(false),
        });
        let listener = link_listener(&session, ended_elsewhere, context_of(ending), true);
        assert!(
            ending.gone.load(Ordering::SeqCst),
            "CONTROL: the face went on the other thread while the history was read"
        );
        world.turns_until("the departure to be handed out", || counted.went() == 1);
        assert_eq!(
            ending.heard.events(),
            [(Z_SAMPLE_KIND_PUT, zid), (Z_SAMPLE_KIND_DELETE, zid)],
            "the face's history, then its departure"
        );
        end(&world, counting, listener, [dialler, session]);
    }

    /// A link listener that, at the first arrival it is told, declares from inside that call a
    /// transport listener with a history on the same session.
    struct DeclaringInside {
        listening: *const z_owned_session_t,
        /// What the listener declared inside heard.
        heard: &'static Heard,
        declared: StdMutex<Option<z_owned_transport_events_listener_t>>,
    }

    unsafe extern "C" fn declaring_inside(event: *mut z_loaned_link_event_t, context: *mut c_void) {
        // SAFETY: the context is the test's leaked `DeclaringInside`, whose session stands while
        // its listener is declared; the event stands for the call.
        let (declaring, event) = unsafe { (&*context.cast::<DeclaringInside>(), &*event) };
        if event.kind != Z_SAMPLE_KIND_PUT {
            return;
        }
        let mut declared = declaring.declared.lock().expect("an unpoisoned lock");
        if declared.is_none() {
            *declared = Some(transport_listener(
                declaring.listening,
                heard_transport,
                context_of(declaring.heard),
                true,
            ));
        }
    }

    /// A listener declared from inside the call that tells a change is told the face of that
    /// change once, by its history, and then its departure: the change was taken out before the
    /// listener started, so its history holds it, and the hand-out under way does not tell it
    /// again. Read once the transport listener declared first heard the departure, which the one
    /// declared inside is told after, in the same hand-out. Turned red by a declare that waits on
    /// the hand-out it is called from (the call never returns), by a history that leaves out a
    /// change taken whose hand-out is still under way, and by a hand-out that tells that change
    /// to the new listener too.
    #[test]
    fn a_listener_declared_inside_a_call_is_told_each_face_once() {
        let heard: &'static Heard = leaked(Heard::default());
        let counted: &'static Counted = leaked(Counted::default());
        let world = World::new();
        let session = world.listening();
        let mut counting = count_transports(&session, counted);
        let declaring = leaked(DeclaringInside {
            listening: session.place(),
            heard,
            declared: StdMutex::new(None),
        });
        let outer = link_listener(&session, declaring_inside, context_of(declaring), false);
        let mut dialler = world.dialling();
        let zid = zid_of(&dialler);
        world.turns_until("the dialler's arrival to be handed out", || {
            counted.came() == 1
        });
        world.turns_until("the listener inside to be declared", || {
            declaring
                .declared
                .lock()
                .expect("an unpoisoned lock")
                .is_some()
        });
        assert_eq!(world.close(&mut dialler), Z_OK);
        world.turns_until("the departure to be handed out", || counted.went() == 1);
        assert_eq!(
            heard.events(),
            [(Z_SAMPLE_KIND_PUT, zid), (Z_SAMPLE_KIND_DELETE, zid)],
            "the face by the history alone, then its departure"
        );
        let inner = declaring
            .declared
            .lock()
            .expect("an unpoisoned lock")
            .take()
            .expect("the listener declared inside");
        // SAFETY: the handle the declare wrote, let go of once, here.
        unsafe {
            assert_eq!(
                z_undeclare_transport_events_listener(z_transport_events_listener_move(
                    &mut counting
                )),
                Z_OK
            );
        }
        end(&world, inner, outer, [dialler, session]);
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

    /// A history callback runs on the thread that declares, before the declare returns, with no
    /// lock of the engine held, so one that reads the session's list of transports completes and
    /// reads the face its history told. The declare runs on a thread of its own, whose identity the
    /// history must report, and the test waits for its answer with no deadline: a declare that
    /// waits on itself hangs the run, which the lane's progress limit ends, where a bound of the
    /// wall clock would fail a run whose host was only slow. Turned red by a history called under the engine's lock, whose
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
        let declaring_thread = std::thread::spawn(move || {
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
            .recv()
            .expect("the declaring thread answers before it ends");
        declaring_thread.join().expect("the declaring thread ends");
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

/// A hub's rows are shared between its planes by its storage's type.
#[cfg(test)]
mod share_tests {
    use super::*;

    /// A plane whose session's limits leave it unbounded, as a heap build's do, holds its own
    /// share of the rows and no more, the other plane's share left free for it. Turned red by a
    /// table that holds a plane to the rows of both shares.
    #[test]
    fn a_plane_is_held_to_its_share_of_the_rows() {
        let mut place = core::mem::MaybeUninit::<Table>::uninit();
        let table = Table::write_in(&mut place, Quota::UNBOUNDED, Quota::UNBOUNDED);
        let share = HubShares::of(ListenerPlane::Transports);
        assert_eq!(
            table.limit(ListenerPlane::Transports),
            Quota::at_most(share)
        );
        assert_eq!(
            table.limit(ListenerPlane::Links),
            Quota::at_most(HubShares::of(ListenerPlane::Links))
        );
        for id in 0..share {
            let at = table
                .free_row(ListenerPlane::Transports)
                .expect("a row of the transports' share");
            let row = table.rows.get_mut(at).expect("a free row is a row");
            *row = ListenerRow {
                standing: Standing::Told {
                    id: id as u64,
                    plane: ListenerPlane::Transports,
                },
                since: 0,
                calls: 0,
            };
        }
        assert_eq!(
            table.free_row(ListenerPlane::Transports),
            None,
            "past its share"
        );
        assert_eq!(
            table.free_row(ListenerPlane::Links).is_some(),
            HubShares::of(ListenerPlane::Links) > 0,
            "the other plane's share is its own"
        );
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

/// A link value handed out by `z_info_links` over the simulated world (`crate::sim_world`) reaches
/// the record of its link in the session that handed it out, while that link stands and no longer.
#[cfg(all(
    test,
    feature = "link-accessors",
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "time-base"
))]
mod accessor_tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    use crate::sim_world::{Node, World};
    use crate::z_session_loan;

    unsafe extern "C" fn keep_link(link: *mut z_loaned_link_t, context: *mut c_void) {
        // SAFETY: the context is the walk's `StdMutex`, standing for the walk, and the link the
        // walk's for the call, copied into a value of the test's own.
        unsafe {
            let kept = &*context.cast::<StdMutex<Vec<z_owned_link_t>>>();
            let mut copy = MaybeUninit::<z_owned_link_t>::uninit();
            assert_eq!(z_link_clone(copy.as_mut_ptr(), link), Z_OK);
            kept.lock()
                .expect("an unpoisoned lock")
                .push(copy.assume_init());
        }
    }

    /// A copy of each link `node`'s session hands out, read with `z_info_links` as a program does.
    fn links_of(node: &Node) -> Vec<z_owned_link_t> {
        let kept = StdMutex::new(Vec::new());
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites; its context
        // outlives the walk, which consumes it.
        unsafe {
            let mut closure: z_owned_closure_link_t = core::mem::zeroed();
            assert_eq!(
                z_closure_link(
                    &mut closure,
                    Some(keep_link),
                    None,
                    core::ptr::from_ref(&kept).cast_mut().cast()
                ),
                Z_OK
            );
            assert_eq!(
                z_info_links(
                    z_session_loan(node.place()),
                    z_closure_link_move(&mut closure),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
        }
        kept.into_inner().expect("an unpoisoned lock")
    }

    /// How many links `node`'s session hands out now.
    fn count_links(node: &Node) -> usize {
        let mut links = links_of(node);
        let count = links.len();
        for link in &mut links {
            // SAFETY: a copy of the test's own, dropped once.
            unsafe { z_link_drop(z_link_move(link)) };
        }
        count
    }

    /// Whether the session `link` was read from still keeps the record its value names.
    fn reaches_its_record(link: &z_owned_link_t) -> bool {
        let reach = LinkReach::of(&link._val);
        // SAFETY: the words were written by `z_info_links` from a handle of this process's engine.
        let handle = unsafe { crate::session::EngineHandle::at_row(reach.engine) };
        handle
            .upgrade()
            .and_then(|engine| engine.with_said_link(reach.said, |_| ()))
            .is_some()
    }

    /// The dialler's link value names the record of its link while the link stands, and nothing
    /// once the listener closed and the link went, the value itself unchanged; the world's links
    /// carry no certificate, so the link names no identity. Turned red by a value that keeps no
    /// reach of its session (the first read fails), by a record read past its link, or by an
    /// identity answered for a link whose peer presented no certificate.
    #[test]
    fn a_link_reaches_its_record_while_it_stands_and_nothing_once_it_went() {
        let world = World::new();
        let mut listener = world.listening();
        let dialler = world.dialling();
        world.turns_until("the dialler's link to stand", || count_links(&dialler) == 1);
        let mut kept = links_of(&dialler);
        assert_eq!(kept.len(), 1, "one link on the dialler");
        assert_ne!(
            LinkReach::of(&kept[0]._val).said.generation,
            0,
            "the value names its link's record"
        );
        assert!(reaches_its_record(&kept[0]), "the link stands");
        let mut name = MaybeUninit::<z_owned_string_t>::uninit();
        // SAFETY: a link of the test's own, and a string the call writes.
        let name = unsafe {
            z_link_auth_identifier(&kept[0]._val, name.as_mut_ptr());
            name.assume_init()
        };
        // SAFETY: the string the call wrote.
        let named = unsafe { crate::bytes::z_internal_string_check(&name) };
        assert!(
            !named,
            "a link that carries no certificate names no identity while it stands"
        );

        assert_eq!(world.close(&mut listener), Z_OK);
        world.turns_until("the dialler's link to go", || count_links(&dialler) == 0);
        assert!(!reaches_its_record(&kept[0]), "the link went");
        for link in &mut kept {
            // SAFETY: a copy of the test's own, dropped once.
            unsafe { z_link_drop(z_link_move(link)) };
        }
    }
}
