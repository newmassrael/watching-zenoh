// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that declare an entity of a session, as rows of one body.
//!
//! zenoh-pico's declaration doors each take the closure, read the options or their defaults and
//! call the session's one declare of the kind (`vendor/zenoh-pico/src/api/api.c` @
//! `_z_closure_sample_t closure = callback->_this._val;`), and its background door is the owned
//! door with no out-parameter (`@ return z_declare_subscriber(zs, NULL, keyexpr, callback, options);`).
//! Here the moves every such door makes are one body, [`declare`], and a door is a
//! [`DeclareRow`]: whether a closure is moved in, how a closed session is met, the bytes of the
//! owned block, the kind's one function, and for a background door the release of its place. The
//! kind's function keeps only what differs from kind to kind: the place's type and fill, the
//! options it reads and the declaration it asks of the session.

use core::ffi::c_void;

use crate::abi::z_loaned_keyexpr_t;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{z_loaned_session_t, OnClosed, PicoSessionHandle};

/// What a door's row hands its kind's function: the session and the key [`declare`] read, the
/// caller's key, closure and options as the door was handed them, and whether the door keeps no
/// handle.
pub(crate) struct Declaring<'a> {
    /// The loaned session the door was handed, for a kind whose background form holds its count.
    pub(crate) zs: *const z_loaned_session_t,
    /// The session's handle, read and judged open as the row says.
    pub(crate) handle: &'a PicoSessionHandle,
    /// The key as the outbound gate admitted it.
    pub(crate) ke: &'a str,
    /// The caller's key, whose declaration a kind may share.
    pub(crate) keyexpr: *const z_loaned_keyexpr_t,
    /// The moved closure of a row that takes one, not null; consumed by the kind's function on
    /// every path.
    pub(crate) callback: *mut c_void,
    /// The caller's options, null for their defaults.
    pub(crate) options: *const c_void,
    /// Whether the door keeps no handle: the kind's place is let go of once declared.
    pub(crate) background: bool,
}

/// One door that declares an entity: its row of the one body [`declare`].
pub(crate) struct DeclareRow {
    /// Whether the door moves a closure in, which it refuses when null.
    pub(crate) takes_closure: bool,
    /// What a refusal before the kind's function consumes of what the door was handed: the moved
    /// closure ([`drop_closure`]), the options' moved parts, or nothing (`nothing_moved`).
    pub(crate) refused: unsafe fn(*mut c_void, *const c_void),
    /// What the door does with a session that is closed.
    pub(crate) on_closed: OnClosed,
    /// The bytes of the owned block the door writes the handle into; none is written for a
    /// background door.
    pub(crate) out_bytes: u16,
    /// The kind's declaration: its place taken and filled, the closure consumed, the entity
    /// declared. Answers the place, declared, or the code of the refusal, with nothing left held.
    pub(crate) declare: unsafe fn(&Declaring<'_>) -> Result<*mut c_void, ZResult>,
    /// For a background door, the release of the kind's place once declared, the row keeping the
    /// closure; `None` for a door that hands the place back as its handle.
    pub(crate) background: Option<unsafe fn(*mut c_void)>,
}

/// The body of every door that declares an entity. An owned door with a null out-parameter, and a
/// door that moves a closure in with none, are refused before anything is taken, the closure still
/// the caller's; then the owned block is nulled, as pico nulls it before it declares
/// (`querier->_val = _z_querier_null();`); then the session and the key are read
/// (`crate::session::declaration_prologue`), a refusal there consuming what the row says was
/// moved in (pico's consume-on-every-path contract); then the row's kind declares, and the place it
/// answers is written into the owned block as its handle, or let go of by a background door. A
/// refused declaration leaves the block null.
///
/// Out of line in a build that declares many kinds (a query, a queryable or a liveliness plane
/// adds four to eight rows), where one body serves every door. A build of the subscriber and the
/// publisher alone has three rows, and there the body is inlined at each door, where the row is a
/// constant: its fields fold and its kind is called directly, so the client keeps the shape it had
/// with no row read at run time.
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
    if row.background.is_none() && out.is_null() {
        return Z_ERR_NULL;
    }
    if row.takes_closure && callback.is_null() {
        return Z_ERR_NULL;
    }
    if row.background.is_none() {
        // SAFETY: the caller's: `out` is a writable block of `out_bytes`.
        unsafe { core::ptr::write_bytes(out.cast::<u8>(), 0, usize::from(row.out_bytes)) };
    }
    let (handle, ke) = match crate::session::declaration_prologue(zs, keyexpr, row.on_closed) {
        Ok(read) => read,
        Err(code) => {
            // SAFETY: the caller's: what was moved in is of the row's kind.
            unsafe { (row.refused)(callback, options) };
            return code;
        }
    };
    let call = Declaring {
        zs,
        handle,
        ke,
        keyexpr,
        callback,
        options,
        background: row.background.is_some(),
    };
    // SAFETY: the caller's, which the row's kind relies on.
    let state = match unsafe { (row.declare)(&call) } {
        Ok(state) => state,
        Err(code) => return code,
    };
    match row.background {
        // SAFETY: the place the kind answered, declared, which its owner lets go of once, here.
        Some(let_go) => unsafe { let_go(state) },
        // SAFETY: the caller's: `out` is a writable block whose first word is the handle.
        None => unsafe { out.cast::<*mut c_void>().write(state) },
    }
    Z_OK
}

/// The refusal of a row that moves a closure in: the closure dropped, its C `drop(context)` run.
///
/// # Safety
/// `callback` is a valid moved closure, laid out as every closure is.
pub(crate) unsafe fn drop_closure(callback: *mut c_void, _options: *const c_void) {
    // SAFETY: the caller's.
    let _ = unsafe { crate::abi::closure_drop(callback.cast()) };
}

/// The refusal of a row that moves nothing in: the token's, and the rows of the tests on a session.
#[cfg(any(
    feature = "liveliness",
    all(test, not(feature = "engine-tokio"), feature = "peer")
))]
pub(crate) unsafe fn nothing_moved(_callback: *mut c_void, _options: *const c_void) {}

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
    use crate::abi::ClosureBlock;
    use core::sync::atomic::{AtomicUsize, Ordering};

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: every test hands a counter of its own as the context.
        unsafe { (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }

    /// A moved closure whose drop counts into `drops`; its call is never made.
    fn counted(drops: &AtomicUsize) -> ClosureBlock {
        ClosureBlock {
            context: core::ptr::from_ref(drops).cast_mut().cast::<c_void>(),
            call: count_drop as *const c_void,
            drop: Some(count_drop),
        }
    }

    static DECLARED: AtomicUsize = AtomicUsize::new(0);

    /// A kind that declares nothing and counts that it was asked.
    unsafe fn counting_kind(_: &Declaring<'_>) -> Result<*mut c_void, ZResult> {
        DECLARED.fetch_add(1, Ordering::SeqCst);
        Err(crate::result::Z_ERR_GENERIC)
    }

    const OWNED: DeclareRow = DeclareRow {
        takes_closure: true,
        refused: drop_closure,
        on_closed: OnClosed::Refuse,
        out_bytes: out_bytes::<[usize; 4]>(),
        declare: counting_kind,
        background: None,
    };

    /// A door refused for its session before its kind is asked drops the moved closure once, and
    /// leaves the caller's block null. Turned red by a refusal arm that returns before
    /// `closure_drop` (the count stays 0) or a body that asks the kind before the session is read.
    #[test]
    fn a_declaration_refused_before_its_session_drops_the_closure_once() {
        let drops = AtomicUsize::new(0);
        let mut closure = counted(&drops);
        let mut out = [0xAAusize; 4];
        let asked = DECLARED.load(Ordering::SeqCst);
        // SAFETY: a null session and key, a live block and closure of this frame.
        let rc = unsafe {
            declare(
                &OWNED,
                core::ptr::null(),
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::from_mut(&mut closure).cast(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure dropped once");
        assert!(closure.call.is_null() && closure.drop.is_none());
        assert_eq!(out, [0usize; 4], "a refused door leaves its block null");
        assert_eq!(DECLARED.load(Ordering::SeqCst), asked, "no kind asked");
    }

    /// An owned door with no out-parameter is refused before the closure is touched, and a door
    /// that moves a closure in with none is refused alike. Turned red by a body that reads the
    /// session first: its refusal drops the closure, and the count is 1.
    #[test]
    fn a_null_out_parameter_keeps_the_closure() {
        let drops = AtomicUsize::new(0);
        let mut closure = counted(&drops);
        // SAFETY: as above, the block null.
        let rc = unsafe {
            declare(
                &OWNED,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::from_mut(&mut closure).cast(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "the closure is the caller's"
        );
        assert!(closure.drop.is_some());

        let mut out = [0usize; 4];
        // SAFETY: as above, the closure null.
        let rc = unsafe {
            declare(
                &OWNED,
                core::ptr::null(),
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no closure");
    }

    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    mod on_a_session {
        use super::*;
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        /// The place a kind answers, which the tests never read through.
        const PLACE: usize = 0x5150;

        unsafe fn placing_kind(call: &Declaring<'_>) -> Result<*mut c_void, ZResult> {
            assert_eq!(call.ke, "demo/door", "the admitted key reaches the kind");
            Ok(PLACE as *mut c_void)
        }

        static LET_GO: AtomicUsize = AtomicUsize::new(0);

        unsafe fn record_let_go(state: *mut c_void) {
            LET_GO.store(state as usize, Ordering::SeqCst);
        }

        fn declare_on(row: &DeclareRow, out: *mut c_void) -> ZResult {
            let mut session = listening_on_loopback();
            let text = "demo/door";
            let key = z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len());
            // SAFETY: a live session and key of this frame; no closure moved in.
            let rc = unsafe {
                declare(
                    row,
                    z_session_loan(&session),
                    out,
                    &key,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                )
            };
            // SAFETY: the session is live and owned here, and given up by this call.
            unsafe { z_session_drop(z_session_move(&mut session)) };
            rc
        }

        /// An owned door writes the place its kind answered as the handle and zeroes the rest of
        /// the block. Turned red by a body that writes the handle without zeroing the block (the
        /// `0xAA` words stay) or writes it at another word.
        #[test]
        fn an_owned_declaration_writes_its_handle_and_zeroes_the_rest() {
            let row = DeclareRow {
                takes_closure: false,
                refused: nothing_moved,
                on_closed: OnClosed::Refuse,
                out_bytes: out_bytes::<[usize; 3]>(),
                declare: placing_kind,
                background: None,
            };
            let mut out = [0xAAusize; 4];
            assert_eq!(declare_on(&row, out.as_mut_ptr().cast()), Z_OK);
            assert_eq!(
                out,
                [PLACE, 0, 0, 0xAA],
                "the handle, the block zeroed, nothing past it"
            );
        }

        /// A background door lets go of the place its kind answered and writes no handle. Turned
        /// red by a body that writes the handle for a background row (it writes through null) or
        /// skips the release (the recorded place stays 0).
        #[test]
        fn a_background_declaration_lets_its_place_go() {
            let row = DeclareRow {
                takes_closure: false,
                refused: nothing_moved,
                on_closed: OnClosed::Refuse,
                out_bytes: out_bytes::<[usize; 4]>(),
                declare: placing_kind,
                background: Some(record_let_go),
            };
            LET_GO.store(0, Ordering::SeqCst);
            assert_eq!(declare_on(&row, core::ptr::null_mut()), Z_OK);
            assert_eq!(LET_GO.load(Ordering::SeqCst), PLACE);
        }
    }
}
