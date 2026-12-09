// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A transport a program supplies, as every ABI over this engine makes it: a C program's function
//! pointers as the port the engine's links call ([`ProgramCalls`],
//! `wz_session_core::app_transport::AppPort`), or a Rust program's port itself
//! ([`transport_over`]), and its table held under the platform's lock.
//!
//! Each C ABI names the calls and their answers in its own vocabulary (the pico ABI's
//! `zext_transport_*`, the zenoh-c ABI's `wz_capi_c_transport_*`), with the same numbers, and
//! hands the calls here, so the two ABIs hold one behaviour for what the program answers and how
//! a locator is handed to it. What each ABI keeps is its names, its result codes and the
//! ownership of the handle it gives the program.

use alloc::boxed::Box;
use core::ffi::{c_char, c_void};

use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, DatagramFacts, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, LockedCall, TableLock};

/// The program's `open(context, link, kind, locator)`; `locator` is NUL-terminated and valid for
/// the call.
pub type OpenFn = unsafe extern "C" fn(*mut c_void, u64, u8, *const c_char) -> i8;

/// The program's `send(context, link, data, len, written)`; `data` is valid for the call only.
pub type SendFn = unsafe extern "C" fn(*mut c_void, u64, *const u8, usize, *mut usize) -> i8;

/// The program's `close(context, link)` and `drained(context, link)`.
pub type LinkFn = unsafe extern "C" fn(*mut c_void, u64);

/// The program's `drop(context)`, run once when the transport is gone.
pub type DropFn = unsafe extern "C" fn(*mut c_void);

/// The program's open or send is done: the link is up, or the send took `*written` bytes.
pub const LINK_OK: i8 = 0;
/// Not now: the open is under way, or the send took nothing and `writable` follows.
pub const LINK_WOULD_BLOCK: i8 = 1;
/// The link is closed.
pub const LINK_CLOSED: i8 = 2;
/// The open or the send failed.
pub const LINK_FAILED: i8 = 3;

/// The program says the link the session asked to open is up.
pub const EVENT_CONNECTED: u8 = 0;
/// The program says the link is gone, or its open failed.
pub const EVENT_CLOSED: u8 = 1;
/// The program says a link whose send would block takes bytes again.
pub const EVENT_WRITABLE: u8 = 2;

/// The calls the program supplied, the required ones present.
pub struct ProgramCalls {
    pub context: *mut c_void,
    pub open: OpenFn,
    pub send: SendFn,
    pub close: LinkFn,
    pub drained: Option<LinkFn>,
    pub drop: Option<DropFn>,
}

// SAFETY: the context and the function pointers are the program's, and each ABI's header states
// the threading contract by which the program promises its calls may be made from the session's
// threads.
unsafe impl Send for ProgramCalls {}
// SAFETY: as above; the calls hold no state of their own, so a shared reference adds nothing.
unsafe impl Sync for ProgramCalls {}

/// A transport over the program's `calls`, whose group datagrams each carry `facts`, naming the
/// calling thread by `thread` where the ABI has such a reader: a session the application drives
/// binds the transport to its drive thread by it (`AppTransport::bind_drive`), and a transport made
/// without one calls the program from any thread.
pub fn transport(
    calls: ProgramCalls,
    facts: DatagramFacts,
    thread: Option<fn() -> usize>,
) -> AppTransport {
    transport_over(Box::new(calls), facts, thread)
}

/// [`transport`] over `port`, the calls of a program written against the port itself rather
/// than through C: the Rust ABI's, under the same lock and table as a C program's, so every ABI
/// holds one behaviour for the program's transport.
pub fn transport_over(
    port: Box<dyn AppPort>,
    facts: DatagramFacts,
    thread: Option<fn() -> usize>,
) -> AppTransport {
    let mut table = AppLinkTable::new();
    table.state_datagram_facts(facts);
    let transport = AppTransport::new(
        Box::new(PortLock(wz_platform::sync::Lock::new(table))),
        port,
    );
    match thread {
        Some(thread) => transport.with_thread_reader(thread),
        None => transport,
    }
}

/// What the program says of a link, by its number; `None` for a number that names no event.
pub fn event_of(event: u8) -> Option<ProgramEvent> {
    match event {
        EVENT_CONNECTED => Some(ProgramEvent::Connected),
        EVENT_CLOSED => Some(ProgramEvent::Closed),
        EVENT_WRITABLE => Some(ProgramEvent::Writable),
        _ => None,
    }
}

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

impl AppPort for ProgramCalls {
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

impl Drop for ProgramCalls {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: the program's drop, once, after the last call of the others.
            unsafe { drop(self.context) }
        }
    }
}

/// The lock a transport's table is held under: the platform's, a host's mutex or an image's
/// critical section, whichever the build has, so the same transport serves either.
struct PortLock(wz_platform::sync::Lock<AppLinkTable>);

impl TableLock for PortLock {
    fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
        self.0.with(f)
    }
}

/// What an `open` answer means. Any value but the four is a failure.
fn open_answer(answer: i8) -> ProgramOpen {
    match answer {
        LINK_OK => ProgramOpen::Up,
        LINK_WOULD_BLOCK => ProgramOpen::Pending,
        _ => ProgramOpen::Refused,
    }
}

/// What a `send` answer means. Any value but the four is a failure; the table refuses a count
/// past what was offered.
fn send_answer(answer: i8, written: usize) -> ProgramSend {
    match answer {
        LINK_OK => ProgramSend::Wrote(written),
        LINK_WOULD_BLOCK => ProgramSend::WouldBlock,
        LINK_CLOSED => ProgramSend::Closed,
        _ => ProgramSend::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::CStr;
    use core::sync::atomic::{AtomicUsize, Ordering};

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

    #[test]
    fn an_open_answer_outside_the_four_is_a_refusal() {
        assert_eq!(open_answer(LINK_OK), ProgramOpen::Up);
        assert_eq!(open_answer(LINK_WOULD_BLOCK), ProgramOpen::Pending);
        for answer in [LINK_CLOSED, LINK_FAILED, 4, -1, i8::MIN] {
            assert_eq!(open_answer(answer), ProgramOpen::Refused, "{answer}");
        }
    }

    #[test]
    fn a_send_answer_maps_onto_what_the_session_does() {
        assert_eq!(send_answer(LINK_OK, 7), ProgramSend::Wrote(7));
        assert_eq!(send_answer(LINK_WOULD_BLOCK, 7), ProgramSend::WouldBlock);
        assert_eq!(send_answer(LINK_CLOSED, 0), ProgramSend::Closed);
        assert_eq!(send_answer(LINK_FAILED, 0), ProgramSend::Failed);
        assert_eq!(send_answer(9, 0), ProgramSend::Failed);
    }

    /// Each event number names its event and no other number names one. Turned red by a number
    /// moved, which every C ABI's header states.
    #[test]
    fn each_event_number_names_its_event() {
        assert_eq!(event_of(EVENT_CONNECTED), Some(ProgramEvent::Connected));
        assert_eq!(event_of(EVENT_CLOSED), Some(ProgramEvent::Closed));
        assert_eq!(event_of(EVENT_WRITABLE), Some(ProgramEvent::Writable));
        for other in [3, 7, u8::MAX] {
            assert_eq!(event_of(other), None, "{other}");
        }
    }

    unsafe extern "C" fn refuse_open(_: *mut c_void, _: u64, _: u8, _: *const c_char) -> i8 {
        LINK_FAILED
    }

    unsafe extern "C" fn refuse_send(
        _: *mut c_void,
        _: u64,
        _: *const u8,
        _: usize,
        _: *mut usize,
    ) -> i8 {
        LINK_FAILED
    }

    unsafe extern "C" fn ignore(_: *mut c_void, _: u64) {}

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the test's counter, alive for the test.
        unsafe { &*(context as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
    }

    /// The program's drop runs once, when the transport made of its calls goes, and not before;
    /// calls with no drop are let go of silently. Turned red by a drop run per reference or never.
    #[test]
    fn the_programs_drop_runs_once_with_the_transport() {
        let drops = AtomicUsize::new(0);
        let calls = |drop: Option<DropFn>| ProgramCalls {
            context: core::ptr::from_ref(&drops).cast_mut().cast(),
            open: refuse_open,
            send: refuse_send,
            close: ignore,
            drained: None,
            drop,
        };
        let made = transport(calls(Some(count_drop)), DatagramFacts::default(), None);
        assert_eq!(drops.load(Ordering::SeqCst), 0, "held, not dropped");
        drop(made);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        drop(transport(calls(None), DatagramFacts::default(), None));
        assert_eq!(drops.load(Ordering::SeqCst), 1, "no drop, nothing run");
    }
    /// A program's port of its own: each open answered up, each send taken whole.
    struct TakingPort;

    impl AppPort for TakingPort {
        fn open(&self, _: LinkHandle, _: AppLinkKind, _: &str) -> ProgramOpen {
            ProgramOpen::Up
        }

        fn send(&self, _: LinkHandle, bytes: &[u8]) -> ProgramSend {
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, _: LinkHandle) {}
    }

    /// A transport over a Rust program's port calls that port, and holds the datagram facts it
    /// was made with, as one over a C program's calls does. Turned red by a transport that
    /// drops the port it was given for another, or the facts.
    #[test]
    fn a_transport_over_a_port_calls_that_port() {
        let made = transport_over(Box::new(TakingPort), DatagramFacts::DESTINATION, None);
        assert_eq!(made.datagram_facts(), DatagramFacts::DESTINATION);
        let answer = made.call(|port| port.open(1, AppLinkKind::StreamDial, "tcp/192.0.2.1:7447"));
        assert_eq!(answer, ProgramOpen::Up);
        assert_eq!(
            made.call(|port| port.send(1, b"abc")),
            ProgramSend::Wrote(3)
        );
    }
}
