// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A scout run to the end of its budget on the caller's thread ([`scout_once`]), over sockets the
//! test holds and a clock that only their waits move: what arrives while the scout waits is read
//! and handed over then, and the time it ran is read from that clock, never from the wall's.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::vec::Vec;

use wz_session_core::policy::SessionPolicy;
use wz_session_core::scout_responder::{hello_datagram, ResponderIdentity};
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
    /// What of it the opening of a socket takes.
    static OPEN_TAKES_US: Cell<u64> = const { Cell::new(0) };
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
    fn open(_ask: &ScoutAsk, _sockets: &AskSockets<'_>) -> Result<Self, LinkOpenError> {
        NOW_US.with(|now| now.set(now.get() + OPEN_TAKES_US.with(Cell::get)));
        let opened = OPENS.with(Cell::get).then(|| {
            LIVE.with(|live| live.set(live.get() + 1));
            Self
        });
        opened.ok_or(LinkOpenError::NoMemory)
    }

    fn send(&mut self, _scout: &[u8]) -> bool {
        SENT.with(|sent| sent.set(sent.get() + 1));
        true
    }

    fn drain(&mut self, buffer: &mut [u8], taker: &mut Taker<'_>) {
        while let Some(datagram) = INBOX.with(|inbox| inbox.borrow_mut().pop_front()) {
            let len = datagram.len().min(buffer.len());
            buffer[..len].copy_from_slice(&datagram[..len]);
            let read = if len < datagram.len() {
                ReadDatagram::Cut(&buffer[..len])
            } else {
                ReadDatagram::Whole(&buffer[..len])
            };
            if !taker.take(read) {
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
    OPEN_TAKES_US.with(|takes| takes.set(0));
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

/// A scout of the whole `budget_ms` over the test's sockets, each datagram read into the first 64 of
/// its bytes, `on_node` told the zid of each Hello handed over: why no socket opened, where none did.
fn scout_telling(budget_ms: u64, mut on_node: impl FnMut(u8)) -> Result<(), LinkOpenError> {
    let ask = ScoutAsk::under(
        (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7446),
        0b011,
        None,
        budget_ms,
        &SessionPolicy::defaults(),
    );
    let sockets = AskSockets {
        interface: None,
        of_locator: OfLocator::NO,
        ttl: None,
        loopback: MulticastLoopback::OsDefault,
    };
    let mut bytes = [0u8; 80];
    scout_once::<Held>(&Clock, &ask, &sockets, &mut bytes, 64, |hello, past| {
        assert_eq!(hello.bytes().len() + past.len(), 80, "the rest is lent");
        let read = hello
            .read_each(0, &mut |_| true)
            .expect("a Hello taken reads");
        assert_eq!(read.locators, 1);
        on_node(read.zid[0]);
        // The bytes past the Hello are the reader's to write.
        past.fill(0xA5);
    })
}

/// How many Hellos a scout of `budget_ms` handed over.
fn scout(budget_ms: u64) -> usize {
    let mut told = 0;
    let _ = scout_telling(budget_ms, |_| told += 1);
    told
}

/// A scout hands each Hello over as it is read, in the order they arrive and at the time they do,
/// and a node that answers twice twice, as both upstreams tell it. Turned red by a scout that
/// keeps its Hellos to the end of its window, hands them over in another order, or leaves a
/// repeated answer out.
#[test]
fn a_scout_hands_each_hello_over_as_it_arrives() {
    reset();
    for (at_ms, zid) in [(4, 0x11), (10, 0x22), (12, 0x11)] {
        answer_at(at_ms, zid);
    }
    let mut told = Vec::new();
    let ran = scout_telling(20, |zid| told.push((now_ms(), zid)));
    assert_eq!(ran, Ok(()));
    assert_eq!(told, [(4, 0x11), (10, 0x22), (12, 0x11)]);
    assert!(now_ms() >= 20, "ran to its budget: {} ms", now_ms());
}

/// A scout tells of every node that answers, however many answer at once: their Hellos together are
/// many times the bytes it reads into. Turned red by a bound on the Hellos of a window, or on the
/// bytes they take together.
#[test]
fn a_scout_tells_of_every_node_that_answers_at_once() {
    const NODES: u8 = 200;
    reset();
    for zid in 1..=NODES {
        answer_at(4, zid);
    }
    let mut told = Vec::new();
    assert_eq!(scout_telling(20, |zid| told.push(zid)), Ok(()));
    assert_eq!(told, (1..=NODES).collect::<Vec<u8>>());
}

/// What a callback takes is the window's own time and loses no answer: a callback that outlasts the
/// budget is still told of the nodes that had answered by then, and the scout ends after the last.
/// Turned red by a clock read between one waiting Hello and the next.
#[test]
fn a_slow_callback_loses_no_hello_that_was_waiting() {
    reset();
    for zid in [0x11, 0x22, 0x33] {
        answer_at(4, zid);
    }
    let mut told = Vec::new();
    let ran = scout_telling(20, |zid| {
        told.push(zid);
        NOW_US.with(|now| now.set(now.get() + 100_000));
    });
    assert_eq!(ran, Ok(()));
    assert_eq!(told, [0x11, 0x22, 0x33]);
    assert!(now_ms() < 310, "and no wait after it: {} ms", now_ms());
}

/// A Hello longer than the bytes a scout reads a datagram into is handed to nobody, and the one
/// behind it is. Turned red by a scout that hands over a Hello cut short, or ends at one.
#[test]
fn a_hello_longer_than_the_bytes_is_passed_over() {
    reset();
    let longer = "tcp/".to_owned() + &"a".repeat(80) + ":7447";
    let identity =
        ResponderIdentity::try_new(WhatAmI::Router, std::vec![0x11; 4], std::vec![longer])
            .expect("a zid of four bytes is a node's");
    let hello = hello_datagram(&identity).expect("a zid of four bytes fits the Hello");
    assert!(hello.len() > 64);
    ARRIVING.with(|arriving| arriving.borrow_mut().push_back((4, hello)));
    answer_at(4, 0x22);
    let mut told = Vec::new();
    assert_eq!(scout_telling(20, |zid| told.push(zid)), Ok(()));
    assert_eq!(told, [0x22]);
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

/// A scout whose sockets do not open finds nobody at once and answers why they did not: nothing
/// sent, nothing waited for. The CONTROL is the same scout with a socket, which waits. Turned red by
/// a scout that waits out its budget with no socket, sends with none, or answers another reason.
#[test]
fn a_scout_whose_sockets_do_not_open_finds_nobody_at_once() {
    reset();
    OPENS.with(|opens| opens.set(false));
    answer_at(4, 0x11);
    assert_eq!(
        scout_telling(20, |zid| panic!("{zid} answered nobody")),
        Err(LinkOpenError::NoMemory)
    );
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

/// A scout's budget runs from its Scout: a node that answers within it is told of though the sockets
/// took longer than the whole of it to open. The CONTROL is the answer past the budget, which is told
/// to nobody. Turned red by a budget counted from before the sockets opened.
#[test]
fn a_scouts_budget_is_counted_from_its_scout() {
    const OPENING_MS: u64 = 30;
    for (after_ms, told) in [(18, 1), (24, 0)] {
        reset();
        OPEN_TAKES_US.with(|takes| takes.set(OPENING_MS * 1000));
        answer_at(OPENING_MS + after_ms, 0x11);
        assert_eq!(scout(20), told, "answered {after_ms} ms after the Scout");
        assert_eq!(now_ms(), OPENING_MS + 20, "it ran its whole budget");
    }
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
