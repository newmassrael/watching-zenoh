// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A transport a program supplies, as every ABI over this engine makes it: a C program's function
//! pointers as the port the engine's links call (`wz_session_core::app_transport::PortCalls`), or a Rust program's port made the same calls
//! ([`transport_over`]), and its table held under the platform's lock.
//!
//! Each C ABI names the calls and their answers in its own vocabulary (the pico ABI's
//! `zext_transport_*`, the zenoh-c ABI's `wz_capi_c_transport_*`), with the same numbers, and
//! hands the calls here, so the two ABIs hold one behaviour for what the program answers and how
//! a locator is handed to it. What each ABI keeps is its names, its result codes and the
//! ownership of the handle it gives the program.

use wz_session_core::app_link_table::{AppLinkTable, DatagramFacts, ProgramEvent};
use wz_session_core::app_transport::{AppPort, AppTransport, TransportHold};
pub use wz_session_core::app_transport::{
    DropFn, LinkFn, OpenFn, PortCalls, SendFn, LINK_CLOSED, LINK_FAILED, LINK_OK, LINK_WOULD_BLOCK,
};

/// The program says the link the session asked to open is up.
pub const EVENT_CONNECTED: u8 = 0;
/// The program says the link is gone, or its open failed.
pub const EVENT_CLOSED: u8 = 1;
/// The program says a link whose send would block takes bytes again.
pub const EVENT_WRITABLE: u8 = 2;

/// A transport over the program's `calls`, whose group datagrams each carry `facts`, naming the
/// calling thread by `thread` where the ABI has such a reader: a session the application drives
/// has the program called for its links on its drive thread alone by it
/// (`SessionTransport::driven_on`), and a transport made without one calls the program from any thread. The door places it in the program's storage.
pub fn transport(
    calls: PortCalls,
    facts: DatagramFacts,
    thread: Option<fn() -> usize>,
) -> AppTransport {
    let transport = AppTransport::new(table_of(facts), calls);
    match thread {
        Some(thread) => transport.with_thread_reader(thread),
        None => transport,
    }
}

/// [`transport`] over `port`, a program written against the port itself rather than through C:
/// the Rust ABI's, whose port is called through the calls a C program's are, under the same lock
/// and table, so every ABI holds one behaviour for the program's transport. The port and the
/// transport lie in one block of the heap, let go of with the last hold.
pub fn transport_over<P: AppPort + 'static>(
    port: P,
    facts: DatagramFacts,
    thread: Option<fn() -> usize>,
) -> TransportHold {
    AppTransport::over_port(table_of(facts), port, thread)
}

/// A table whose group datagrams each carry `facts`.
fn table_of(facts: DatagramFacts) -> AppLinkTable {
    let mut table = AppLinkTable::new();
    table.state_datagram_facts(facts);
    table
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::{c_char, c_void};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::app_link_table::{AppLinkKind, LinkHandle, ProgramOpen, ProgramSend};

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
        let calls = |drop: Option<DropFn>| {
            PortCalls::of_program(
                core::ptr::from_ref(&drops).cast_mut().cast(),
                refuse_open,
                refuse_send,
                ignore,
                None,
                drop,
            )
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
        let made = transport_over(TakingPort, DatagramFacts::DESTINATION, None);
        assert_eq!(made.datagram_facts(), DatagramFacts::DESTINATION);
        let queue = wz_session_core::limit_binding::Quota::at_most(64);
        let link = made.begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447", queue);
        assert_eq!(
            made.with(|table| table.poll_open(link, None)),
            wz_session_core::app_link_table::OpenProgress::Open
        );
        assert_eq!(
            made.send_once(link, b"abc"),
            wz_session_core::app_transport::Sent::Took(3)
        );
    }
}
