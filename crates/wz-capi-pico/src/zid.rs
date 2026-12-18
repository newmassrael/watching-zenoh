// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The IDENTITY plane — `z_id_t`, the zid closure family, and the three
//! `z_info_*` exports upstream's `z_info.c` is built on.
//!
//! ## Why this closes a program rather than a symbol
//!
//! Measured against wz's cdylib, `z_info.c` was missing exactly five exports:
//! `z_info_zid`, `z_info_routers_zid`, `z_info_peers_zid`, `z_id_to_string` and
//! `z_closure_zid_move`. Everything else it calls already linked. Note what is
//! NOT in that list: `z_closure_zid` itself, because pico's `z_closure(...)` is a
//! pure preprocessor macro that assigns straight into `(closure)->_val`
//! (`api/macros.h:602-620`) — so the STRUCT LAYOUT is the ABI here, and a
//! field-order slip would be a silent memory corruption rather than a link
//! error. `closure_zid_abi_matches_pico` pins it.
//!
//! `Z_FEATURE_CONNECTIVITY` is 0 in the CMake-generated config these programs
//! compile against, so `z_info.c`'s whole transport/link-introspection half is
//! preprocessed out. That is why the program costs five symbols and not thirty,
//! and it is read off the GENERATED header rather than off a cmake flag — the
//! R311y466 trap.
//!
//! ## The peers / routers split is made HERE, at the ABI boundary
//!
//! The engine hands over every node the session is connected to, and this module
//! splits them by the SESSION's own role, as pico does: a client's nodes are its
//! routers and a peer's its peers, whatever role each node announced in its
//! handshake. Keeping the split here leaves `wz-capi-core` free of pico's rule.
//!
//! ## Rendering: LITTLE-ENDIAN hex, which is not the obvious choice
//!
//! `z_id_to_string` emits 32 lowercase hex characters with the BYTE ORDER
//! REVERSED: `_z_string_convert_bytes_le` fills the output back-to-front
//! (`src/collections/string.c:103-119`). A big-endian rendering would look
//! entirely plausible and would disagree with every id a pico program prints, so
//! this is pinned against the real `libzenohpico.so` rather than against a
//! table this crate wrote for itself — see `tests/zid_against_pico_oracle.rs`.

use core::ffi::c_void;

use crate::abi::z_owned_string_t;
use crate::bytes::store_owned_string;
use crate::pubsub::z_closure_drop_callback_t;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{session_handle, z_loaned_session_t};

/// pico's `ZENOH_ID_SIZE` (`protocol/core.h:59-62`).
pub const Z_ID_SIZE: usize = 16;

/// pico `z_id_t` = `_z_id_t` = `{ uint8_t id[16] }`, 16 B measured.
///
/// Crosses the boundary BY VALUE (`z_info_zid` returns one, `_z_id_len` takes
/// one), so its size and its lack of padding are both load-bearing.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_id_t {
    pub id: [u8; Z_ID_SIZE],
}

impl z_id_t {
    /// The all-zero id pico treats as "unset" (`_z_id_check` compares against
    /// `empty_id`).
    pub(crate) fn empty() -> Self {
        Self {
            id: [0u8; Z_ID_SIZE],
        }
    }

    /// Build from a wire zid, which may be SHORTER than 16 bytes: zenoh
    /// transmits a zid with its trailing zeros stripped, so a peer's recorded id
    /// is left-aligned and zero-padded back out here. Longer input is truncated
    /// rather than rejected — a 17-byte zid cannot reach a `z_id_t` at all, and
    /// dropping the peer from the enumeration would hide a real face.
    pub(crate) fn from_wire(bytes: &[u8]) -> Self {
        let mut id = [0u8; Z_ID_SIZE];
        let kept = bytes.get(..Z_ID_SIZE).unwrap_or(bytes);
        if let Some(to) = id.get_mut(..kept.len()) {
            to.copy_from_slice(kept);
        }
        Self { id }
    }
}

/// pico `z_closure_zid_callback_t`: `void call(const z_id_t*, void*)`.
pub type z_closure_zid_callback_t = Option<unsafe extern "C" fn(*const z_id_t, *mut c_void)>;

/// Owned zid closure (pico `z_owned_closure_zid_t`, 24 B measured).
///
/// The field ORDER is `{ context, call, drop }`
/// (`api/types.h:771-775`) and is written DIRECTLY by pico's `z_closure` macro,
/// which never calls into this library. So unlike every other closure here, a
/// wrong order is not caught by a signature mismatch — only by the size/offset
/// pin in this module's tests.
#[repr(C)]
pub struct z_owned_closure_zid_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_zid_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned zid closure, same layout.
#[repr(C)]
pub struct z_loaned_closure_zid_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_zid_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved zid closure (pico `z_moved_closure_zid_t`).
#[repr(C)]
pub struct z_moved_closure_zid_t {
    pub(crate) _this: z_owned_closure_zid_t,
}

impl z_owned_closure_zid_t {
    #[inline]
    fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

// --- closure ownership family ----------------------------------------------

crate::abi::impl_closure_doors!(
    z_owned_closure_zid_t,
    z_loaned_closure_zid_t,
    z_moved_closure_zid_t,
    z_closure_zid_callback_t,
    *const z_id_t,
    z_closure_zid,
    z_closure_zid_call,
    z_internal_closure_zid_null,
    z_internal_closure_zid_check,
    z_closure_zid_loan,
    z_closure_zid_move
);

/// Take a moved zid closure (pico `z_closure_zid_take`), nulling the source so
/// its `drop` runs exactly once.
#[no_mangle]
pub unsafe extern "C" fn z_closure_zid_take(
    closure: *mut z_owned_closure_zid_t,
    src: *mut z_moved_closure_zid_t,
) -> ZResult {
    crate::abi::owned_row!(
        take z_owned_closure_zid_t, z_closure_zid_take, facts || crate::abi::CLOSURE
    );
    if closure.is_null() || src.is_null() {
        return Z_ERR_NULL;
    }
    crate::abi::obj_move(closure.cast(), src.cast(), crate::abi::CLOSURE);
    Z_OK
}

/// Release a zid closure (pico `z_closure_zid_drop`), running its
/// `drop(context)` once.
#[no_mangle]
pub unsafe extern "C" fn z_closure_zid_drop(closure: *mut z_moved_closure_zid_t) -> ZResult {
    crate::abi::owned_row!(
        drop z_owned_closure_zid_t, z_closure_zid_drop, facts || crate::abi::CLOSURE
    );
    crate::abi::closure_drop(closure.cast())
}

// --- z_info_* --------------------------------------------------------------

/// This session's own zid (pico `z_info_zid`).
///
/// Returns the 16 bytes the session put on the wire in its INIT — the same id a
/// peer records for it, by construction: `SessionState` holds the single
/// `fresh_zid()` the open minted, and the INIT was built from it.
///
/// pico returns an id BY VALUE and has no error channel here, so an invalid
/// handle yields the empty id (which is exactly what `_z_id_check` reports as
/// unset) rather than a crash.
#[no_mangle]
pub unsafe extern "C" fn z_info_zid(zs: *const z_loaned_session_t) -> z_id_t {
    match session_handle(zs) {
        Some(handle) => z_id_t {
            id: handle.drive.zid(),
        },
        None => z_id_t::empty(),
    }
}

/// Invoke `callback` once per router the session is connected to (pico `z_info_routers_zid`):
/// in client mode every node it holds a link to, the one it dialed, whatever role that node
/// announced, and in any other mode none, as zenoh-pico lists a client's transport as its router
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (_Z_RC_IN_VAL(zs)->_mode != Z_WHATAMI_CLIENT) {`).
#[no_mangle]
pub unsafe extern "C" fn z_info_routers_zid(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_zid_t,
) -> ZResult {
    enumerate_peers(zs, callback, Listed::Routers)
}

/// Invoke `callback` once per peer the session is connected to (pico `z_info_peers_zid`): in
/// peer mode every node it holds a link to and every member of the groups it joined, whatever
/// role each announced, and in client mode none
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (_Z_RC_IN_VAL(zs)->_mode != Z_WHATAMI_PEER) {`).
#[no_mangle]
pub unsafe extern "C" fn z_info_peers_zid(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_zid_t,
) -> ZResult {
    enumerate_peers(zs, callback, Listed::Peers)
}

/// Which of the session's two lists of the nodes it is connected to a call asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Listed {
    /// `z_info_routers_zid`.
    Routers,
    /// `z_info_peers_zid`.
    Peers,
}

/// What a session whose own role is `mode` names in `list`. The session's own role decides, not
/// the role a node announced: a client's links are its routers and a peer's links and group
/// members its peers, and a session names nothing in the other list. A client names no group
/// member, as a zenoh-pico client lists only a unicast transport.
fn names(mode: wz_session_core::WhatAmI, list: Listed) -> Names {
    use wz_session_core::WhatAmI;
    match (mode, list) {
        (WhatAmI::Client, Listed::Routers) => Names::Links,
        (WhatAmI::Peer, Listed::Peers) => Names::LinksAndMembers,
        _ => Names::Nothing,
    }
}

/// The nodes one of a session's two lists names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Names {
    /// None: the list is another role's.
    Nothing,
    /// The established links.
    Links,
    /// The established links, then the members of the groups the session joined.
    LinksAndMembers,
}

/// The zid `node` is named under when a list names `names`, or `None` when it is not.
fn named_zid(
    names: Names,
    node: wz_capi_port::KnownNode,
) -> Option<wz_session_core::session_zid::SessionZid> {
    use wz_capi_port::KnownNode;
    match (names, node) {
        (Names::Nothing, _) | (Names::Links, KnownNode::GroupMember(_)) => None,
        (_, KnownNode::Peer(peer)) => Some(peer.zid),
        (Names::LinksAndMembers, KnownNode::GroupMember(zid)) => Some(zid),
    }
}

/// The shared body of the two enumerations, so the closure-consumption contract
/// cannot drift between them.
///
/// The moved closure is consumed on EVERY path including the failure ones —
/// pico's ownership transfer is unconditional once the call is made, so an early
/// return that skipped the release would leak the caller's context. `z_info.c`
/// depends on exactly this: it builds a closure, moves it into
/// `z_info_routers_zid`, and then reuses the variable.
unsafe fn enumerate_peers(
    zs: *const z_loaned_session_t,
    callback: *mut z_moved_closure_zid_t,
    list: Listed,
) -> ZResult {
    crate::ffi::guarded(|| {
        if callback.is_null() {
            return Z_ERR_NULL;
        }
        let taken = core::mem::replace(&mut (*callback)._this, z_owned_closure_zid_t::null_value());
        // From here every return path must release `taken`, so the body runs
        // inside a closure and the release is unconditional below.
        let rc = (|| {
            let state = match session_handle(zs) {
                Some(s) => s,
                None => return Z_ERR_NULL,
            };
            let call = match taken.call {
                Some(call) => call,
                // A closure with no callback is not an error in pico; there is
                // simply nothing to invoke.
                None => return Z_OK,
            };
            let names = names(state.ext.mode, list);
            if names == Names::Nothing {
                return Z_OK;
            }
            let engine = crate::session::engine_ref(state);
            // Each identity is copied out of the session before the callback runs, so no C
            // callback runs under the session's lock and the list is never held whole. The
            // established peers come first, then the members of the groups the session joined.
            wz_capi_port::each_known_node(engine, |node| {
                if let Some(zid) = named_zid(names, node) {
                    let id = z_id_t::from_wire(&zid);
                    call(&id, taken.context);
                }
            });
            Z_OK
        })();
        if let Some(dropfn) = taken.drop {
            dropfn(taken.context);
        }
        rc
    })
}

// --- z_id_to_string --------------------------------------------------------

/// Render a zid as pico does (pico `z_id_to_string`): 32 lowercase hex
/// characters, BYTE ORDER REVERSED.
///
/// The reversal is `_z_string_convert_bytes_le` filling its buffer back-to-front
/// (`src/collections/string.c:103-119`), and it is the whole reason this has a
/// foreign-oracle test: a big-endian rendering is equally plausible to read and
/// would disagree with every id a pico program prints.
#[no_mangle]
pub unsafe extern "C" fn z_id_to_string(id: *const z_id_t, out: *mut z_owned_string_t) -> ZResult {
    crate::ffi::guarded(|| {
        if id.is_null() || out.is_null() {
            return Z_ERR_NULL;
        }
        store_owned_string(out, &zid_hex(&(*id).id))
    })
}

/// The 32 characters [`z_id_to_string`] renders `id` as. Shared with the admin
/// space, whose key expressions and documents spell every zid this way
/// (`vendor/zenoh-pico/src/api/admin_space.c` @ `_Z_RETURN_IF_ERR(z_id_to_string(zid, &zid_str));`).
pub(crate) fn zid_hex(id: &[u8; Z_ID_SIZE]) -> [u8; Z_ID_SIZE * 2] {
    // The bytes reversed, each high digit first, are the id read as a little-endian number written
    // most significant digit first: the core's one writer of hexadecimal digits writes them at the
    // end of the buffer, and the zeros before them are the buffer's own.
    let mut buf = [b'0'; Z_ID_SIZE * 2];
    wz_session_core::text_out::hexadecimal(u128::from_le_bytes(*id), &mut buf);
    buf
}

/// pico's internal `_z_id_len`: the id's length with trailing zero bytes
/// stripped (`src/protocol/core.c:35-45`). Taken BY VALUE, as pico declares it.
///
/// Exported because `z_scout.c` links it directly — an internal symbol that a
/// public example depends on, which is exactly the class of thing a
/// "public API only" export policy would miss.
#[no_mangle]
pub unsafe extern "C" fn _z_id_len(id: z_id_t) -> u8 {
    // At most the id's sixteen bytes, so the length fits a byte.
    id_len(id.id) as u8
}

/// Whether `id` is the id of zero bytes, which names no node: the sixteen bytes compared as one
/// number, rather than walked one by one.
pub(crate) fn id_is_zero(id: [u8; Z_ID_SIZE]) -> bool {
    u128::from_ne_bytes(id) == 0
}

/// The length of the id `id` up to its last non-zero byte, as zenoh writes an id: 0 for the
/// id of zero bytes.
pub(crate) fn id_len(id: [u8; Z_ID_SIZE]) -> usize {
    // The bytes read as one little-endian number, whose leading zero bytes are the id's trailing
    // ones: a count of its leading zero bits rather than a walk over the sixteen bytes.
    let trailing_zeros = u128::from_le_bytes(id).leading_zeros() >> 3;
    Z_ID_SIZE.saturating_sub(trailing_zeros as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ABI a C program stack-allocates through pico's own header. The
    /// closure OFFSETS matter more here than anywhere else in this crate: pico's
    /// `z_closure` is a macro that writes the fields directly, so a wrong order
    /// corrupts memory instead of failing to link.
    ///
    /// The closure is three pointers, 24 B on a 64-bit host and a word each on any.
    #[test]
    fn closure_zid_abi_matches_pico() {
        let word = core::mem::size_of::<*mut c_void>();
        assert_eq!(core::mem::size_of::<z_id_t>(), 16);
        assert_eq!(core::mem::size_of::<z_owned_closure_zid_t>(), 3 * word);
        assert_eq!(core::mem::size_of::<z_moved_closure_zid_t>(), 3 * word);
        let closure = z_owned_closure_zid_t::null_value();
        let base = &closure as *const _ as usize;
        assert_eq!(&closure.context as *const _ as usize - base, 0);
        assert_eq!(&closure.call as *const _ as usize - base, word);
        assert_eq!(&closure.drop as *const _ as usize - base, 2 * word);
    }

    /// The id of zero bytes is the only zero one: a single non-zero byte anywhere, of any bit,
    /// makes an id that names a node.
    #[test]
    fn an_id_is_zero_only_when_every_byte_is() {
        assert!(id_is_zero([0u8; Z_ID_SIZE]));
        for at in 0..Z_ID_SIZE {
            for bit in [0x01u8, 0x80] {
                let mut id = [0u8; Z_ID_SIZE];
                id[at] = bit;
                assert!(!id_is_zero(id), "byte {at} set to {bit:#04x}");
            }
        }
    }

    /// `_z_id_len` strips TRAILING zeros only, and reports 0 for the empty id.
    #[test]
    fn id_len_strips_trailing_zeros() {
        unsafe {
            assert_eq!(_z_id_len(z_id_t::empty()), 0);
            let mut id = z_id_t::empty();
            id.id[0] = 1;
            assert_eq!(_z_id_len(id), 1);
            id.id[4] = 9;
            assert_eq!(_z_id_len(id), 5, "a zero INSIDE the id is not stripped");
            id.id[15] = 7;
            assert_eq!(_z_id_len(id), 16);

            // The last nonzero byte counts whichever of its bits is set.
            let mut id = z_id_t::empty();
            id.id[7] = 0x80;
            assert_eq!(_z_id_len(id), 8);
            id.id[7] = 0x01;
            assert_eq!(_z_id_len(id), 8);
        }
    }

    /// A zid renders as 32 lowercase hex characters, its bytes in reverse order and each byte's
    /// high digit first, as pico's `z_id_to_string` renders it.
    #[test]
    fn a_zid_renders_its_bytes_reversed_high_digit_first() {
        let mut id = [0u8; Z_ID_SIZE];
        for (at, byte) in id.iter_mut().enumerate() {
            *byte = at as u8 + 1;
        }
        id[0] = 0xAB;
        assert_eq!(
            zid_hex(&id).as_slice(),
            b"100f0e0d0c0b0a0908070605040302ab".as_slice()
        );
        assert_eq!(zid_hex(&[0; Z_ID_SIZE]), [b'0'; Z_ID_SIZE * 2]);
    }

    /// The digits stop at the id's last nonzero one: zero bytes at the end of the id are the
    /// leading zeros of the rendering, a zero byte inside it renders as two zeros, and an id with
    /// every bit set fills all thirty-two characters.
    #[test]
    fn a_zid_renders_its_zero_bytes_as_zero_digits_wherever_they_lie() {
        let mut id = [0u8; Z_ID_SIZE];
        id[0] = 0x0F;
        id[2] = 0xA0;
        assert_eq!(
            zid_hex(&id).as_slice(),
            b"00000000000000000000000000a0000f".as_slice()
        );
        id[15] = 0x10;
        assert_eq!(
            zid_hex(&id).as_slice(),
            b"10000000000000000000000000a0000f".as_slice()
        );
        assert_eq!(zid_hex(&[0xFF; Z_ID_SIZE]), [b'f'; Z_ID_SIZE * 2]);
    }

    /// The export hands the rendering back as an owned, NUL-terminated string, and refuses a null
    /// id or a null place for the string.
    #[test]
    fn z_id_to_string_hands_back_the_rendering_and_refuses_a_null() {
        let mut id = z_id_t::empty();
        id.id[0] = 0xAB;
        id.id[15] = 0x01;
        // SAFETY: live locals; the string is dropped by the ABI's own drop.
        unsafe {
            let mut out: z_owned_string_t = core::mem::zeroed();
            assert_eq!(z_id_to_string(&id, &mut out), Z_OK);
            let loaned = crate::bytes::z_string_loan(&out);
            let len = crate::bytes::z_string_len(loaned);
            let data = crate::bytes::z_string_data(loaned).cast::<u8>();
            assert_eq!(
                core::slice::from_raw_parts(data, len),
                b"010000000000000000000000000000ab".as_slice()
            );
            assert_eq!(*data.add(len), 0, "NUL-terminated");
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut out));

            assert_eq!(z_id_to_string(core::ptr::null(), &mut out), Z_ERR_NULL);
            assert_eq!(z_id_to_string(&id, core::ptr::null_mut()), Z_ERR_NULL);
        }
    }

    /// A short wire zid is zero-padded to 16, LEFT-aligned — zenoh strips
    /// trailing zeros on the wire, so re-padding must put them back at the end.
    #[test]
    fn a_short_wire_zid_pads_on_the_right() {
        let id = z_id_t::from_wire(&[0xAA, 0xBB]);
        assert_eq!(id.id[0], 0xAA);
        assert_eq!(id.id[1], 0xBB);
        assert!(id.id[2..].iter().all(|b| *b == 0));
    }

    /// A wire zid longer than an id keeps its first sixteen bytes.
    #[test]
    fn a_long_wire_zid_keeps_its_first_sixteen_bytes() {
        let wire: alloc::vec::Vec<u8> = (1..=17).collect();
        let id = z_id_t::from_wire(&wire);
        assert_eq!(id.id.as_slice(), &wire[..Z_ID_SIZE]);
    }

    /// A session lists the nodes it is connected to by its own role, as zenoh-pico does: a
    /// client's links are its routers whatever role each node announced, router, peer or client,
    /// and it lists no peer and no group member; a peer's links and group members are its peers,
    /// a router among them, and it lists no router. The CONTROL is a client's link to a router,
    /// which both rules list as a router. Turned red by a split read off the role a node announced
    /// (`named_zid` testing the peer's whatami), which lists a client's link to a peer as a peer,
    /// or by `names` mapping a client's routers list to nothing.
    #[test]
    fn a_session_lists_its_nodes_by_its_own_role() {
        use wz_capi_port::{KnownNode, PeerIdentity};
        use wz_session_core::session_zid::SessionZid;
        use wz_session_core::WhatAmI;
        let zid = SessionZid::new(&[0xc7]).expect("a zid");
        let member = SessionZid::new(&[0x5a]).expect("a zid");
        let linked = |whatami| KnownNode::Peer(PeerIdentity { zid, whatami });
        let (router, peer, client) = (linked(0), linked(1), linked(2));
        let group = KnownNode::GroupMember(member);
        let listed = |mode, list, node: &KnownNode| named_zid(names(mode, list), *node);
        assert_eq!(
            listed(WhatAmI::Client, Listed::Routers, &router),
            Some(zid),
            "CONTROL"
        );
        for node in [&peer, &client] {
            assert_eq!(listed(WhatAmI::Client, Listed::Routers, node), Some(zid));
        }
        for node in [&router, &peer, &client, &group] {
            assert_eq!(listed(WhatAmI::Client, Listed::Peers, node), None);
            assert_eq!(listed(WhatAmI::Peer, Listed::Routers, node), None);
            assert_eq!(listed(WhatAmI::Router, Listed::Routers, node), None);
            assert_eq!(listed(WhatAmI::Router, Listed::Peers, node), None);
        }
        assert_eq!(listed(WhatAmI::Client, Listed::Routers, &group), None);
        for node in [&router, &peer, &client] {
            assert_eq!(listed(WhatAmI::Peer, Listed::Peers, node), Some(zid));
        }
        assert_eq!(listed(WhatAmI::Peer, Listed::Peers, &group), Some(member));
    }
}
