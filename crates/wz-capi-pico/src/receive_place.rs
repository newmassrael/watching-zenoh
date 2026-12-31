// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_transport_receive_lend` and `zext_transport_receive_commit`: the place the program's
//! stack receives a stream's next bytes into, which is where the session reads them. A stack that
//! is handed its buffer ahead (an overlapped receive, a receive posted early) then pays no copy.
//!
//! A loan is the transport's table's (`HeldTable::lend_place`): one of a link at a time, ended by
//! its commit and by nothing else. A place handed to the program keeps one hold of the transport
//! (`TransportHold`), which a commit passes on to the next place and the last commit lets go of,
//! so the program may drop its own hold with a receive still out.

use core::ffi::c_void;
use core::mem::size_of;

use wz_session_core::app_link_table::LentPlace;
use wz_session_core::app_transport::{AppTransport, TransportHold};

use crate::app_transport::{refusal_code, transport_of, zext_link_t, zext_loaned_transport_t};
use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::sized::{Out, SizedOut};
use crate::sized_in::{read_in, SizedIn};

/// A place of the session's that the program's stack receives into. `struct_size` is the program's
/// `sizeof` of the struct (`crate::sized`). `data` and `len` are where the stack writes and the
/// most it may write there, NULL and 0 where no place is lent. `link` is the link the bytes are for,
/// the one the place was lent on, which a commit reads. `_transport` and `_loan` are the
/// library's.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_receive_place_t {
    pub struct_size: usize,
    pub data: *mut u8,
    pub len: usize,
    pub _transport: *mut c_void,
    pub link: zext_link_t,
    pub _loan: u64,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the place that names none.
unsafe impl SizedIn for zext_receive_place_t {
    const BASE: usize = size_of::<zext_receive_place_t>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_receive_place_t {
    const BASE: usize = size_of::<zext_receive_place_t>();
}

impl zext_receive_place_t {
    /// The place `lent` on `link`, whose hold of the transport is the word `hold`.
    fn of(lent: LentPlace, link: zext_link_t, hold: *mut c_void) -> Self {
        Self {
            struct_size: 0,
            data: lent.at.as_ptr(),
            len: lent.len,
            _transport: hold,
            link,
            _loan: lent.loan,
        }
    }

    /// No place, `link` kept for the lend that follows a drained.
    fn none(link: zext_link_t) -> Self {
        Self {
            struct_size: 0,
            data: core::ptr::null_mut(),
            len: 0,
            _transport: core::ptr::null_mut(),
            link,
            _loan: 0,
        }
    }
}

/// Lend the place the next bytes of `link` are received into: `place` names it, and holds the
/// transport until the commit that is answered with no next place. Nothing is written on a refusal.
/// No call of the program's is made.
///
/// Z_OK; Z_ERR_NULL for a NULL transport or place; Z_EINVAL for a `struct_size` short of the
/// struct, or while a place of the link is lent; ZEXT_ERR_LINK_FULL where none is free,
/// the program's `drained` following once one has; ZEXT_ERR_LINK_UNKNOWN, ZEXT_ERR_LINK_NOT_OPEN and
/// ZEXT_ERR_LINK_CLOSED as `zext_transport_received` answers them; ZEXT_ERR_LINK_KIND for a link
/// that is no stream.
///
/// # Safety
/// `transport` is null or a loan of a live transport; `place` is null or holds `struct_size`
/// writable bytes and names no loan that is out.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_receive_lend(
    transport: *const zext_loaned_transport_t,
    link: zext_link_t,
    place: *mut zext_receive_place_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(place) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(lender) = transport_of(transport) else {
            return Z_ERR_NULL;
        };
        match lender.lend_place(link) {
            Ok(lent) => {
                let hold = TransportHold::clone(&TransportHold::lent((*transport).handle));
                out.put(&zext_receive_place_t::of(lent, link, hold.into_raw()));
                Z_OK
            }
            Err(refusal) => refusal_code(refusal),
        }
    })
}

/// The receive into `place` ended with its first `len` bytes: the loan ends, and `place` is the
/// next one of the link, or names none. Every answer to a loan that is out ends it. No call of the
/// program's is made but its `drop(context)`, where the loan's hold of the transport was the last.
///
/// Z_OK, with `data` NULL where none is free, the program's `drained` following once one
/// has; Z_OK with `data` NULL and no `drained` for a `len` of 0, whatever became of the link and
/// its session: the place is given back. Z_ERR_NULL for a NULL place or one whose `data` is NULL;
/// Z_EINVAL for a `struct_size` short of the struct, a place whose loan ended before, a `link` that
/// is not the one lent on, or a `len` past the place, which fails the link; ZEXT_ERR_LINK_CLOSED for
/// a link closing or closed and ZEXT_ERR_LINK_UNKNOWN for one whose close returned, its bytes not
/// taken.
///
/// # Safety
/// `place` is null or a place `zext_transport_receive_lend` or this function wrote, its `link`
/// alone written since, or one whose `data` is NULL; the stack writes to it no more.
#[no_mangle]
pub unsafe extern "C" fn zext_transport_receive_commit(
    place: *mut zext_receive_place_t,
    len: usize,
) -> ZResult {
    guarded(|| {
        let ended = match read_in(place) {
            Ok(ended) => ended,
            Err(code) => return code,
        };
        let out = match Out::of(place) {
            Ok(out) => out,
            Err(code) => return code,
        };
        if ended.data.is_null() {
            return Z_ERR_NULL;
        }
        let hold = ended._transport;
        if hold.is_null() {
            return Z_EINVAL;
        }
        let transport: &AppTransport = TransportHold::value_of(hold);
        let Some(answer) = transport.commit_place(ended.link, ended._loan, len) else {
            return Z_EINVAL;
        };
        let (next, code) = match answer {
            Ok(next) => (next, Z_OK),
            Err(refusal) => (None, refusal_code(refusal)),
        };
        if let Some(next) = next {
            out.put(&zext_receive_place_t::of(next, ended.link, hold));
            return code;
        }
        out.put(&zext_receive_place_t::none(ended.link));
        // Last: where no other hold stands the program's drop runs here, and may free the memory
        // the place lies in.
        drop(TransportHold::from_raw(hold));
        code
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_transport::{
        zext_link_kind_t, zext_link_result_t, zext_owned_transport_t, zext_transport_drop,
        zext_transport_event, zext_transport_loan, zext_transport_move, zext_transport_new_in,
        zext_transport_received, zext_transport_storage_size, zext_transport_t,
        ZEXT_LINK_EVENT_CLOSED, ZEXT_LINK_FAILED, ZEXT_LINK_OK,
    };
    use crate::result::{
        ZEXT_ERR_LINK_CLOSED, ZEXT_ERR_LINK_FULL, ZEXT_ERR_LINK_KIND, ZEXT_ERR_LINK_UNKNOWN,
    };
    use core::cell::{Cell, RefCell};
    use core::ffi::c_char;
    use wz_host_test_support::program_storage::ProgramStorage;
    use wz_session_core::app_link_table::{AppLinkKind, StreamHold};
    use wz_session_core::limit_binding::Quota;

    /// What the program's calls saw, and what it does inside them.
    #[derive(Default)]
    struct Program {
        closes: Cell<usize>,
        drained: Cell<usize>,
        drops: Cell<usize>,
        /// Set while the test is inside a commit, and the calls of the program's that came then.
        committing: Cell<bool>,
        within_a_commit: Cell<usize>,
        /// The place the program gives back inside its next close, as a stack that cancels a receive
        /// there does, and what that answered.
        in_close: RefCell<Option<zext_receive_place_t>>,
        gave_back: Cell<Option<ZResult>>,
        /// The transport the program asks for a place inside its next drained, and the place it
        /// has after it received one byte there.
        asks_in_drained: Cell<Option<*const zext_loaned_transport_t>>,
        asked: RefCell<Option<zext_receive_place_t>>,
    }

    impl Program {
        fn called(&self, count: &Cell<usize>) {
            count.set(count.get() + 1);
            if self.committing.get() {
                self.within_a_commit.set(self.within_a_commit.get() + 1);
            }
        }
    }

    unsafe fn program<'a>(context: *mut c_void) -> &'a Program {
        // SAFETY: the test's program, alive for the test.
        unsafe { &*context.cast::<Program>() }
    }

    unsafe extern "C" fn on_open(
        _context: *mut c_void,
        _link: zext_link_t,
        _kind: zext_link_kind_t,
        _locator: *const c_char,
    ) -> zext_link_result_t {
        ZEXT_LINK_OK
    }

    unsafe extern "C" fn on_send(
        _context: *mut c_void,
        _link: zext_link_t,
        _data: *const u8,
        _len: usize,
        _written: *mut usize,
    ) -> zext_link_result_t {
        ZEXT_LINK_FAILED
    }

    unsafe extern "C" fn on_close(context: *mut c_void, _link: zext_link_t) {
        // SAFETY: as `program`.
        let program = unsafe { program(context) };
        program.called(&program.closes);
        if let Some(mut place) = program.in_close.take() {
            // SAFETY: a place lent to the test, whose stack writes there no more.
            let code = unsafe { zext_transport_receive_commit(&mut place, 0) };
            assert!(place.data.is_null());
            program.gave_back.set(Some(code));
        }
    }

    unsafe extern "C" fn on_drained(context: *mut c_void, link: zext_link_t) {
        // SAFETY: as `program`.
        let program = unsafe { program(context) };
        program.called(&program.drained);
        if let Some(transport) = program.asks_in_drained.take() {
            let mut place = unnamed();
            // SAFETY: a live transport of the test's and a place of this call's.
            unsafe {
                assert_eq!(
                    zext_transport_receive_lend(transport, link, &mut place),
                    Z_OK
                );
                place.data.write(b'!');
                assert_eq!(zext_transport_receive_commit(&mut place, 1), Z_OK);
            }
            program.asked.replace(Some(place));
        }
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        // SAFETY: as `program`.
        let program = unsafe { program(context) };
        program.drops.set(program.drops.get() + 1);
    }

    /// A place as a program declares one, which names none.
    fn unnamed() -> zext_receive_place_t {
        zext_receive_place_t {
            struct_size: size_of::<zext_receive_place_t>(),
            ..zext_receive_place_t::none(0)
        }
    }

    /// A transport over `program`, with one hold: the program's own.
    fn transport(program: &Program) -> zext_owned_transport_t {
        let calls = zext_transport_t {
            struct_size: size_of::<zext_transport_t>(),
            context: core::ptr::from_ref(program).cast_mut().cast(),
            open: Some(on_open),
            send: Some(on_send),
            close: Some(on_close),
            drained: Some(on_drained),
            drop: Some(on_drop),
            datagram_facts: 0,
            reserved: 0,
        };
        let mut this = zext_owned_transport_t {
            handle: core::ptr::null_mut(),
        };
        let storage = ProgramStorage::leaked(zext_transport_storage_size);
        // SAFETY: `this` is writable, the storage the test's own, `calls` a whole table.
        assert_eq!(
            unsafe { zext_transport_new_in(&mut this, storage.at(), storage.bytes(), &calls) },
            Z_OK
        );
        this
    }

    fn loan(this: &zext_owned_transport_t) -> *const zext_loaned_transport_t {
        // SAFETY: a live slot.
        unsafe { zext_transport_loan(this) }
    }

    /// The session's side of the transport `this` holds.
    fn session(this: &zext_owned_transport_t) -> &AppTransport {
        // SAFETY: `this` holds the transport for as long as it is borrowed.
        unsafe { transport_of(loan(this)) }.expect("a live transport")
    }

    fn let_go(this: &mut zext_owned_transport_t) {
        // SAFETY: a live slot of the test's.
        unsafe { zext_transport_drop(zext_transport_move(this)) };
    }

    /// A link of `kind` that queues 16 bytes.
    fn open(this: &zext_owned_transport_t, kind: AppLinkKind) -> zext_link_t {
        session(this).begin_open(kind, "tcp/192.0.2.8:7447", Quota::at_most(16))
    }

    fn lend(this: &zext_owned_transport_t, link: zext_link_t) -> zext_receive_place_t {
        let mut place = unnamed();
        // SAFETY: a live transport and a place of the test's.
        let code = unsafe { zext_transport_receive_lend(loan(this), link, &mut place) };
        assert_eq!(code, Z_OK);
        place
    }

    /// End the loan of `place` with `bytes` written there by the stack.
    fn commit(program: &Program, place: &mut zext_receive_place_t, bytes: &[u8]) -> ZResult {
        assert!(bytes.len() <= place.len);
        program.committing.set(true);
        // SAFETY: the place is lent to the test, for at least as many bytes.
        let code = unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), place.data, bytes.len());
            zext_transport_receive_commit(place, bytes.len())
        };
        program.committing.set(false);
        code
    }

    /// Read what lies in one piece on `link` where it lies, as the session does.
    fn read(this: &zext_owned_transport_t, link: zext_link_t) -> (*mut u8, Vec<u8>) {
        let session = session(this);
        let StreamHold::Bytes { at, len } = session.with(|table| table.hold_stream(link, None))
        else {
            return (core::ptr::null_mut(), Vec::new());
        };
        // SAFETY: the run is held for this reader until it lets go of it.
        let bytes = unsafe { core::slice::from_raw_parts(at.as_ptr(), len) }.to_vec();
        let effects = session.with(|table| table.let_go_stream(link, len).0);
        session.perform(link, effects);
        (at.as_ptr(), bytes)
    }

    /// What the stack received is read where it wrote it, and each commit hands the next place
    /// back. One that finds no place says so, and the program is told once one is free, not from
    /// inside the commit; from inside its `drained` it asks, receives and commits. Turned red by a
    /// commit that copies, one that calls the program, or a `drained` made under a lock a lend
    /// takes.
    #[test]
    fn bytes_are_read_where_the_stack_wrote_them_and_drained_asks_again() {
        let program = Program::default();
        let mut this = transport(&program);
        let link = open(&this, AppLinkKind::StreamDial);
        let mut place = lend(&this, link);
        let first = place.data;
        assert_eq!((place.len, place.link), (16, link));
        assert_eq!(commit(&program, &mut place, b"abc"), Z_OK);
        assert_eq!(place.struct_size, size_of::<zext_receive_place_t>());
        assert_eq!(place.data, first.wrapping_add(3), "behind what is held");
        assert_eq!(commit(&program, &mut place, b"defghijklmnop"), Z_OK);
        assert_eq!(
            place,
            zext_receive_place_t {
                struct_size: size_of::<zext_receive_place_t>(),
                ..zext_receive_place_t::none(link)
            },
            "none is free"
        );
        assert_eq!(program.drained.get(), 0);
        program.asks_in_drained.set(Some(loan(&this)));
        assert_eq!(read(&this, link), (first, b"abcdefghijklmnop".to_vec()));
        assert_eq!(program.drained.get(), 1);
        let mut asked = program.asked.take().expect("lent inside drained");
        assert_eq!(read(&this, link), (first, b"!".to_vec()));
        assert_eq!(commit(&program, &mut asked, b""), Z_OK);
        assert_eq!(program.within_a_commit.get(), 0);
        let_go(&mut this);
        assert_eq!(program.drops.get(), 1, "no hold of a loan is left");
    }

    /// A place outlives its link, the session's close of it and the program's own hold of the
    /// transport. Given back then it answers `Z_OK` with no next place, and no `drained` follows;
    /// the transport goes, and the program's drop runs once, with the last place. Bytes for a link
    /// that ended are not taken, and the answer says how far it ended. Turned red by a commit of
    /// nothing refused for a link that ended, a loan that holds no transport, and one whose hold is
    /// let go of twice or never.
    #[test]
    fn a_place_outlives_its_link_and_the_programs_own_hold() {
        for (closed_by_the_program, let_go_by_the_session, bytes, answer) in [
            (true, false, &b""[..], Z_OK),
            (true, false, &b"late"[..], ZEXT_ERR_LINK_CLOSED),
            (false, true, &b""[..], Z_OK),
            (false, true, &b"late"[..], ZEXT_ERR_LINK_UNKNOWN),
            (true, true, &b""[..], Z_OK),
            (true, true, &b"late"[..], ZEXT_ERR_LINK_UNKNOWN),
        ] {
            let program = Program::default();
            let mut this = transport(&program);
            let link = open(&this, AppLinkKind::StreamDial);
            let mut place = lend(&this, link);
            if closed_by_the_program {
                // SAFETY: a live transport.
                let code =
                    unsafe { zext_transport_event(loan(&this), link, ZEXT_LINK_EVENT_CLOSED) };
                assert_eq!(code, Z_OK);
            }
            if let_go_by_the_session {
                session(&this).release(link);
            }
            let_go(&mut this);
            assert_eq!(program.drops.get(), 0, "the place holds it");
            assert_eq!(commit(&program, &mut place, bytes), answer);
            assert!(place.data.is_null() && place._transport.is_null());
            assert_eq!((program.drops.get(), program.drained.get()), (1, 0));
            // SAFETY: a place that names none.
            let again = unsafe { zext_transport_receive_commit(&mut place, 0) };
            assert_eq!(again, Z_ERR_NULL);
        }
    }

    /// A program that cancels its receive inside its close gives the place back there: the call
    /// is answered, and the link goes with its close as one with no loan does. Turned red by a
    /// commit that waits on a lock its caller holds, or a row kept past its last loan.
    #[test]
    fn a_place_is_given_back_from_inside_the_programs_close() {
        let program = Program::default();
        let mut this = transport(&program);
        let link = open(&this, AppLinkKind::StreamDial);
        program.in_close.replace(Some(lend(&this, link)));
        session(&this).release(link);
        assert_eq!(program.closes.get(), 1);
        assert_eq!(program.gave_back.get(), Some(Z_OK));
        assert_eq!(session(&this).link_count(), 0);
        let_go(&mut this);
        assert_eq!(program.drops.get(), 1);
    }

    /// Each refusal answers its code; a refused lend writes nothing, and a refused commit of a loan
    /// that is out ends it. Turned red by a refusal let through, by a loan left out for good, and by
    /// a hold let go of for a loan that ended before.
    #[test]
    fn what_is_refused_answers_its_code() {
        let program = Program::default();
        let mut this = transport(&program);
        let link = open(&this, AppLinkKind::StreamDial);
        let other = open(&this, AppLinkKind::StreamDial);
        let listener = open(&this, AppLinkKind::StreamListen);
        let datagram = open(&this, AppLinkKind::Datagram);
        let ask = |transport: *const zext_loaned_transport_t, link: zext_link_t| {
            let mut place = unnamed();
            // SAFETY: a live transport or null, and a place of the test's.
            let code = unsafe { zext_transport_receive_lend(transport, link, &mut place) };
            assert_eq!(place, unnamed(), "nothing is written on a refusal");
            code
        };
        assert_eq!(ask(core::ptr::null(), link), Z_ERR_NULL);
        assert_eq!(ask(loan(&this), 0), ZEXT_ERR_LINK_UNKNOWN);
        assert_eq!(ask(loan(&this), listener), ZEXT_ERR_LINK_KIND);
        assert_eq!(ask(loan(&this), datagram), ZEXT_ERR_LINK_KIND);
        // SAFETY: a live transport and null places.
        unsafe {
            let none = core::ptr::null_mut();
            assert_eq!(
                zext_transport_receive_lend(loan(&this), link, none),
                Z_ERR_NULL
            );
            assert_eq!(zext_transport_receive_commit(none, 0), Z_ERR_NULL);
        }

        let mut place = lend(&this, link);
        assert_eq!(ask(loan(&this), link), Z_EINVAL, "one at a time");
        // SAFETY: a live transport and a byte of the test's.
        let beside = unsafe {
            zext_transport_received(loan(&this), link, b"x".as_ptr(), 1, core::ptr::null())
        };
        assert_eq!(beside, Z_EINVAL, "the call that copies, beside a loan");
        let mut ended = place;
        place.link = other;
        assert_eq!(commit(&program, &mut place, b"x"), Z_EINVAL);
        assert!(place.data.is_null());
        assert_eq!(commit(&program, &mut ended, b"x"), Z_EINVAL, "ended before");

        let mut place = lend(&this, link);
        assert_eq!(commit(&program, &mut place, b"12345678"), Z_OK);
        assert_eq!(commit(&program, &mut place, b"12345678"), Z_OK);
        assert_eq!(ask(loan(&this), link), ZEXT_ERR_LINK_FULL);

        let mut place = lend(&this, other);
        let past = place.len + 1;
        // SAFETY: a place lent to the test; the count is the stack's word alone.
        let code = unsafe { zext_transport_receive_commit(&mut place, past) };
        assert_eq!(code, Z_EINVAL);
        assert!(place.data.is_null());
        assert_eq!(
            ask(loan(&this), other),
            ZEXT_ERR_LINK_CLOSED,
            "it failed the link"
        );
        assert_eq!(program.within_a_commit.get(), 0);
        let_go(&mut this);
        assert_eq!(program.drops.get(), 1, "each loan let go of its hold once");
    }

    /// The place is judged by the program's `struct_size`: a short one is refused with nothing
    /// written, and a longer one is read no further than its size says. Turned red by a door that
    /// reads or writes the struct whatever its size.
    #[test]
    fn the_place_is_read_and_written_no_further_than_its_size() {
        let program = Program::default();
        let mut this = transport(&program);
        let link = open(&this, AppLinkKind::StreamDial);
        crate::sized::a_short_struct_is_refused_untouched::<zext_receive_place_t, _>(
            // SAFETY: a live transport, and the check's struct of at least its size.
            |at| unsafe { zext_transport_receive_lend(loan(&this), link, at) },
            Z_EINVAL,
        );
        crate::sized_in::the_size_rule_holds(&unnamed(), Z_ERR_NULL, |at| {
            // SAFETY: `at` holds its `struct_size` bytes, and names no place, so none is written.
            unsafe { zext_transport_receive_commit(at.cast_mut(), 0) }
        });
        let_go(&mut this);
    }

    /// Every byte of the place is a member on a target of either pointer width. Turned red by a
    /// member that leaves a hole, which a later one could not take without moving the others.
    #[test]
    fn the_place_has_no_padding_on_either_pointer_width() {
        use core::mem::offset_of;
        assert_eq!(offset_of!(zext_receive_place_t, data), size_of::<usize>());
        assert_eq!(
            offset_of!(zext_receive_place_t, link),
            4 * size_of::<usize>()
        );
        assert_eq!(
            size_of::<zext_receive_place_t>(),
            4 * size_of::<usize>() + 2 * size_of::<u64>()
        );
    }
}
