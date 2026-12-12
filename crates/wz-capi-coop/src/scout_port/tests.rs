// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A scout run to the end of its budget on the caller's thread ([`scout_once`]), over sockets the
//! test holds and a clock that only their waits move: what arrives while the scout waits is read,
//! and the time it ran is read from that clock, never from the wall's.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::vec::Vec;

use wz_session_core::policy::SessionPolicy;
use wz_session_core::scout_responder::{hello_datagram, ResponderIdentity};
use wz_session_core::scouting_host::hello_table::HelloTable;
use wz_session_core::WhatAmI;

use super::*;

std::thread_local! {
    /// Whether the next open finds a socket.
    static OPENS: Cell<bool> = const { Cell::new(true) };
    /// The sockets open now.
    static LIVE: Cell<usize> = const { Cell::new(0) };
    /// The Scouts sent.
    static SENT: Cell<usize> = const { Cell::new(0) };
    /// The waits made on the sockets.
    static WAITS: Cell<usize> = const { Cell::new(0) };
    /// The thread's clock, in microseconds, which each wait moves by its whole length.
    static NOW_US: Cell<u64> = const { Cell::new(0) };
    /// What arrives on the open socket, each once the clock reads its millisecond.
    static ARRIVING: RefCell<VecDeque<(u64, Vec<u8>)>> = const { RefCell::new(VecDeque::new()) };
    /// What the open socket has to read.
    static INBOX: RefCell<VecDeque<Vec<u8>>> = const { RefCell::new(VecDeque::new()) };
    /// From which millisecond the open socket's read has failed.
    static LOST_AT_MS: Cell<u64> = const { Cell::new(u64::MAX) };
}

fn now_ms() -> u64 {
    NOW_US.with(Cell::get) / 1000
}

/// The test's socket, whose state is its thread's.
struct Held;

impl LookupSockets for Held {
    fn open(_ask: &ScoutAsk, _sockets: &AskSockets<'_>) -> Option<Self> {
        OPENS.with(Cell::get).then(|| {
            LIVE.with(|live| live.set(live.get() + 1));
            Self
        })
    }

    fn send(&mut self, _scout: &[u8]) -> bool {
        SENT.with(|sent| sent.set(sent.get() + 1));
        true
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(ReadDatagram<'_>) -> bool) {
        while let Some(datagram) = INBOX.with(|inbox| inbox.borrow_mut().pop_front()) {
            let len = datagram.len().min(buffer.len());
            buffer[..len].copy_from_slice(&datagram[..len]);
            let read = if len < datagram.len() {
                ReadDatagram::Cut(&buffer[..len])
            } else {
                ReadDatagram::Whole(&buffer[..len])
            };
            if !on_datagram(read) {
                break;
            }
        }
    }

    fn gone(&self) -> bool {
        now_ms() >= LOST_AT_MS.with(Cell::get)
    }

    /// The whole wait passes, and what arrived by its end is there to read.
    fn wait(&mut self, ms: u32) {
        WAITS.with(|waits| waits.set(waits.get() + 1));
        NOW_US.with(|now| now.set(now.get() + u64::from(ms) * 1000));
        let now = now_ms();
        ARRIVING.with(|arriving| {
            let mut arriving = arriving.borrow_mut();
            while arriving.front().is_some_and(|(at_ms, _)| *at_ms <= now) {
                if let Some((_, datagram)) = arriving.pop_front() {
                    INBOX.with(|inbox| inbox.borrow_mut().push_back(datagram));
                }
            }
        });
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        LIVE.with(|live| live.set(live.get() - 1));
    }
}

/// The thread's clock.
struct Clock;

impl ClockSource for Clock {
    fn now_us(&self) -> u64 {
        NOW_US.with(Cell::get)
    }
}

/// A fresh thread's state, the next open finding a socket and nothing arriving.
fn reset() {
    OPENS.with(|opens| opens.set(true));
    LIVE.with(|live| live.set(0));
    SENT.with(|sent| sent.set(0));
    WAITS.with(|waits| waits.set(0));
    NOW_US.with(|now| now.set(0));
    ARRIVING.with(|arriving| arriving.borrow_mut().clear());
    INBOX.with(|inbox| inbox.borrow_mut().clear());
    LOST_AT_MS.with(|lost| lost.set(u64::MAX));
}

/// A Hello from a router that is the node `zid` (four bytes of it), arriving at `at_ms`.
fn answer_at(at_ms: u64, zid: u8) {
    let identity = ResponderIdentity::try_new(
        WhatAmI::Router,
        std::vec![zid; 4],
        std::vec!["tcp/10.0.0.1:7447".into()],
    )
    .expect("a zid of four bytes is a node's");
    let hello = hello_datagram(&identity).expect("a zid of four bytes fits the Hello");
    ARRIVING.with(|arriving| arriving.borrow_mut().push_back((at_ms, hello)));
}

/// A scout of the whole `budget_ms` over the test's sockets, recording in a table each datagram
/// is read into: the Hellos its window took.
fn scout(budget_ms: u64) -> usize {
    let ask = ScoutAsk::under(
        (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7446),
        0b011,
        None,
        budget_ms,
        &SessionPolicy::defaults(),
    );
    let sockets = AskSockets {
        interface: None,
        ttl: None,
        loopback: MulticastLoopback::OsDefault,
    };
    let mut bytes = [0u8; 1024];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    scout_once::<Held>(&Clock, &ask, &sockets, &mut table);
    table.len() + table.refused()
}

/// A scout on the caller's thread sends one Scout, waits on its sockets and reads each Hello that
/// arrives while it waits, every one within its budget, runs to the end of that budget whatever
/// it found, and lets its socket go. Turned red by a scout that ends at its first Hello (a window
/// that exits on the first), takes a Hello that arrived after its budget, ends before its budget
/// with Hellos in hand, reads only before its first wait, or keeps its socket.
#[test]
fn a_scout_reads_what_arrives_while_it_waits_to_the_end_of_its_budget() {
    reset();
    answer_at(4, 0x11);
    answer_at(10, 0x22);
    answer_at(25, 0x33);
    assert_eq!(scout(20), 2, "the two Hellos within the budget");
    assert_eq!(
        SENT.with(Cell::get),
        1,
        "one Scout: a window of the whole budget"
    );
    assert!(now_ms() >= 20, "ran to its budget: {} ms", now_ms());
    assert!(now_ms() < 25, "and no further: {} ms", now_ms());
    assert_eq!(LIVE.with(Cell::get), 0, "the socket is let go of");
}

/// A scout whose sockets do not open finds nobody at once: nothing sent, nothing waited for. The
/// CONTROL is the same scout with a socket, which waits. Turned red by a scout that waits out its
/// budget with no socket, or sends with none.
#[test]
fn a_scout_whose_sockets_do_not_open_finds_nobody_at_once() {
    reset();
    OPENS.with(|opens| opens.set(false));
    answer_at(4, 0x11);
    assert_eq!(scout(20), 0);
    assert_eq!((SENT.with(Cell::get), WAITS.with(Cell::get)), (0, 0));
    assert_eq!(NOW_US.with(Cell::get), 0, "no time passed");

    reset();
    assert_eq!(scout(20), 0, "CONTROL: nobody answers");
    assert!(
        WAITS.with(Cell::get) > 0,
        "CONTROL: a scout with a socket waits"
    );
    assert_eq!(LIVE.with(Cell::get), 0);
}

/// A scout whose sockets are lost ends at the read that finds them gone, before its budget, with
/// the socket let go of. Turned red by a scout that waits on sockets it has lost.
#[test]
fn a_scout_whose_sockets_are_lost_ends_at_that_read() {
    reset();
    LOST_AT_MS.with(|lost| lost.set(6));
    assert_eq!(scout(1000), 0);
    assert!(now_ms() < 10, "ended at the loss: {} ms", now_ms());
    assert_eq!(LIVE.with(Cell::get), 0);
}
