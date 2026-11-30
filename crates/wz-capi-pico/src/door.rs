// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that declare an entity of a session, as rows of one body.
//!
//! zenoh-pico's declaration doors each take the closure, read the options or their defaults and
//! call the session's one declare of the kind (`vendor/zenoh-pico/src/api/api.c` @
//! `_z_closure_sample_t closure = callback->_this._val;`), and its background door is the owned
//! door with no out-parameter (`@ return z_declare_subscriber(zs, NULL, keyexpr, callback, options);`).
//! Here the moves every such door makes are one body, [`declare`], and a door is a
//! [`DeclareRow`]: whether a closure is moved in, the bytes of the owned block, the kind's one
//! function, and for a background door the release of its place. The kind's function takes the
//! door's five values as they came (in registers, with no record of them written for it) and keeps
//! what differs from kind to kind: what it consumes first, how a closed session meets it, the
//! place's type and fill, the options it reads and the declaration it asks of the session.

use core::ffi::c_void;

use crate::abi::z_loaned_keyexpr_t;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::z_loaned_session_t;

/// A kind's declaration: what the door was handed moved in and consumed on every path, the session
/// and the key read and judged, the kind's place taken and filled, the entity declared. Answers
/// the place, declared, or the code of the refusal, with nothing left held. Its last value says
/// whether the door keeps no handle.
pub(crate) type DeclareKind = unsafe fn(
    *const z_loaned_session_t,
    *const z_loaned_keyexpr_t,
    *mut c_void,
    *const c_void,
    bool,
) -> Result<*mut c_void, ZResult>;

/// A kind that keeps no place: its declaration answers the entity's handle, its session's engine
/// and its row ([`crate::entity_handle::EntityHandle`]), which the door writes into the owned
/// block, or none for a background door, whose row keeps the closure and lets it go itself. Its
/// last value says whether the door keeps no handle.
pub(crate) type DeclareEntity =
    unsafe fn(
        *const z_loaned_session_t,
        *const z_loaned_keyexpr_t,
        *mut c_void,
        *const c_void,
        bool,
    ) -> Result<Option<crate::entity_handle::EntityHandle>, ZResult>;

/// How a kind's declaration hands the door what its owned block holds.
pub(crate) enum Declare {
    /// A place of the session's arena, written as the block's handle; for a background door let
    /// go of by the release the row names once declared.
    Place(DeclareKind, Option<unsafe fn(*mut c_void)>),
    /// An entity's handle, written whole as the block ([`DeclareEntity`]).
    Entity(DeclareEntity),
}

/// One door that declares an entity: its row of the one body [`declare`].
pub(crate) struct DeclareRow {
    /// Whether the door moves a closure in, which it refuses when null.
    pub(crate) takes_closure: bool,
    /// The bytes of the owned block the door writes the handle into; none is written for a
    /// background door.
    pub(crate) out_bytes: u16,
    /// The kind's declaration.
    pub(crate) declare: Declare,
    /// Whether the door keeps no handle: it is handed no block.
    pub(crate) background: bool,
}

/// The body of every door that declares an entity. An owned door with a null out-parameter, and a
/// door that moves a closure in with none, are refused before anything is taken, the closure still
/// the caller's; then the owned block is nulled, as pico nulls it before it declares
/// (`querier->_val = _z_querier_null();`); then the row's kind declares, and the place it answers
/// is written into the owned block as its handle, or let go of by a background door. A refused
/// declaration leaves the block null.
///
/// Out of line in a build that declares many kinds (a query, a queryable or a liveliness plane
/// adds four to eight rows), where one body serves every door. A build of the subscriber and the
/// publisher alone has three rows, and there the body is inlined at each door, where the row is a
/// constant: its fields fold and its kind is called directly with the door's values.
///
/// # Safety
/// `zs` and `keyexpr` are null or live loans; `out` is null or a writable owned block of
/// `row.out_bytes` whose first word is its handle; `callback` is null or a valid moved closure of
/// the row's kind; `options` is null or valid options of the row's kind.
#[cfg_attr(
    any(feature = "query", feature = "queryable", feature = "liveliness"),
    inline(never)
)]
#[cfg_attr(
    not(any(feature = "query", feature = "queryable", feature = "liveliness")),
    inline(always)
)]
pub(crate) unsafe fn declare(
    row: &DeclareRow,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
) -> ZResult {
    if !row.background && out.is_null() {
        return Z_ERR_NULL;
    }
    if row.takes_closure && callback.is_null() {
        return Z_ERR_NULL;
    }
    if !row.background {
        // SAFETY: the caller's: `out` is a writable block of `out_bytes`.
        unsafe { core::ptr::write_bytes(out.cast::<u8>(), 0, usize::from(row.out_bytes)) };
    }
    match row.declare {
        Declare::Place(kind, let_go) => {
            // SAFETY: the caller's, which the row's kind relies on.
            let state = match unsafe { kind(zs, keyexpr, callback, options, row.background) } {
                Ok(state) => state,
                Err(code) => return code,
            };
            match let_go.filter(|_| row.background) {
                // SAFETY: the place the kind answered, declared, which its owner lets go of once,
                // here.
                Some(let_go) => unsafe { let_go(state) },
                // SAFETY: the caller's: `out` is a writable block whose first word is the handle.
                None => unsafe { out.cast::<*mut c_void>().write(state) },
            }
        }
        Declare::Entity(kind) => {
            // SAFETY: the caller's, which the row's kind relies on.
            match unsafe { kind(zs, keyexpr, callback, options, row.background) } {
                // SAFETY: the caller's: `out` is a writable block at least as large as a handle
                // (`TypeFacts::of_entity` holds every entity kind's block to it).
                Ok(Some(handle)) => unsafe {
                    out.cast::<crate::entity_handle::EntityHandle>()
                        .write(handle)
                },
                Ok(None) => {}
                Err(code) => return code,
            }
        }
    }
    Z_OK
}

/// The bytes of an owned block of type `T`, as a row states them.
pub(crate) const fn out_bytes<T>() -> u16 {
    let size = core::mem::size_of::<T>();
    assert!(
        size >= core::mem::size_of::<*mut c_void>() && size <= u16::MAX as usize,
        "an owned block holds its handle and its size fits a row"
    );
    size as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// The place a kind answers, which the tests never read through.
    const PLACE: usize = 0x5150;

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static BACKGROUND: AtomicUsize = AtomicUsize::new(0);

    /// A kind that counts it was asked, notes whether the door keeps no handle, and answers
    /// `PLACE`, or refuses for a null session.
    unsafe fn placing_kind(
        zs: *const z_loaned_session_t,
        _keyexpr: *const z_loaned_keyexpr_t,
        _callback: *mut c_void,
        _options: *const c_void,
        background: bool,
    ) -> Result<*mut c_void, ZResult> {
        ASKED.fetch_add(1, Ordering::SeqCst);
        BACKGROUND.store(usize::from(background), Ordering::SeqCst);
        if zs.is_null() {
            return Err(crate::result::Z_ERR_GENERIC);
        }
        Ok(PLACE as *mut c_void)
    }

    static LET_GO: AtomicUsize = AtomicUsize::new(0);

    unsafe fn record_let_go(state: *mut c_void) {
        LET_GO.store(state as usize, Ordering::SeqCst);
    }

    /// A stand-in for a live session: the kinds of these tests read only whether it is null.
    const SESSION: *const z_loaned_session_t = 0x10 as *const z_loaned_session_t;

    const OWNED: DeclareRow = DeclareRow {
        takes_closure: true,
        out_bytes: out_bytes::<[usize; 3]>(),
        declare: Declare::Place(placing_kind, None),
        background: false,
    };

    /// An owned door with no out-parameter, and a door that moves a closure in with none, are
    /// refused before the kind is asked. Turned red by a body that asks the kind first.
    #[test]
    fn a_door_refused_for_its_arguments_asks_no_kind() {
        let asked = ASKED.load(Ordering::SeqCst);
        let mut out = [0xAAusize; 4];
        // SAFETY: no pointer is read but for null.
        let (no_out, no_closure) = unsafe {
            (
                declare(
                    &OWNED,
                    SESSION,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    0x20 as *mut c_void,
                    core::ptr::null(),
                ),
                declare(
                    &OWNED,
                    SESSION,
                    out.as_mut_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                ),
            )
        };
        assert_eq!((no_out, no_closure), (Z_ERR_NULL, Z_ERR_NULL));
        assert_eq!(ASKED.load(Ordering::SeqCst), asked, "no kind asked");
        assert_eq!(
            out, [0xAAusize; 4],
            "a door refused for its arguments writes nothing"
        );
    }

    /// An owned door nulls its block, then writes the place its kind answered as the handle; a
    /// kind's refusal leaves the block null. Turned red by a body that writes the handle without
    /// nulling the block (the `0xAA` words stay), writes past it, or leaves a refused block as it
    /// was.
    #[test]
    fn an_owned_declaration_nulls_its_block_then_writes_its_handle() {
        let mut out = [0xAAusize; 4];
        // SAFETY: a live block of this frame; the kind reads no pointer.
        let rc = unsafe {
            declare(
                &OWNED,
                SESSION,
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                0x20 as *mut c_void,
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(
            BACKGROUND.load(Ordering::SeqCst),
            0,
            "an owned door keeps a handle"
        );
        assert_eq!(
            out,
            [PLACE, 0, 0, 0xAA],
            "the handle, the block nulled, nothing past it"
        );

        let mut out = [0xAAusize; 4];
        // SAFETY: as above; the kind refuses a null session.
        let rc = unsafe {
            declare(
                &OWNED,
                core::ptr::null(),
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                0x20 as *mut c_void,
                core::ptr::null(),
            )
        };
        assert_eq!(rc, crate::result::Z_ERR_GENERIC);
        assert_eq!(
            out,
            [0, 0, 0, 0xAA],
            "a refused declaration leaves its block null"
        );
    }

    /// A background door tells its kind it keeps no handle, lets go of the place the kind
    /// answered, and writes no handle. Turned red by a body that writes the handle for a background
    /// row (it writes through null) or skips the release (the recorded place stays 0).
    #[test]
    fn a_background_declaration_lets_its_place_go() {
        let row = DeclareRow {
            takes_closure: false,
            out_bytes: out_bytes::<[usize; 4]>(),
            declare: Declare::Place(placing_kind, Some(record_let_go)),
            background: true,
        };
        LET_GO.store(0, Ordering::SeqCst);
        // SAFETY: no out-parameter; the kind reads no pointer.
        let rc = unsafe {
            declare(
                &row,
                SESSION,
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(BACKGROUND.load(Ordering::SeqCst), 1);
        assert_eq!(LET_GO.load(Ordering::SeqCst), PLACE);
    }

    /// An entity kind that answers no handle, for a background door, or refuses, for a null
    /// session.
    unsafe fn handle_less_kind(
        zs: *const z_loaned_session_t,
        _keyexpr: *const z_loaned_keyexpr_t,
        _callback: *mut c_void,
        _options: *const c_void,
        background: bool,
    ) -> Result<Option<crate::entity_handle::EntityHandle>, ZResult> {
        if zs.is_null() {
            return Err(crate::result::Z_ERR_GENERIC);
        }
        assert!(background, "only the background door is asked here");
        Ok(None)
    }

    /// A door of an entity kind leaves its owned block null when the kind refuses, and a
    /// background one writes nothing where it was handed no block. Turned red by a body that
    /// writes a handle for a refusal or for a background door.
    #[test]
    fn an_entity_kind_writes_no_handle_it_was_not_answered() {
        let owned = DeclareRow {
            takes_closure: false,
            out_bytes: out_bytes::<[usize; 3]>(),
            declare: Declare::Entity(handle_less_kind),
            background: false,
        };
        let mut out = [0xAAusize; 4];
        // SAFETY: a live block of this frame; the kind refuses a null session.
        let rc = unsafe {
            declare(
                &owned,
                core::ptr::null(),
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, crate::result::Z_ERR_GENERIC);
        assert_eq!(
            out,
            [0, 0, 0, 0xAA],
            "a refused declaration leaves its block null"
        );

        let background = DeclareRow {
            takes_closure: false,
            out_bytes: out_bytes::<[usize; 3]>(),
            declare: Declare::Entity(handle_less_kind),
            background: true,
        };
        // SAFETY: no block; the kind reads no pointer.
        let rc = unsafe {
            declare(
                &background,
                SESSION,
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK, "a background door keeps no handle");
    }
}
