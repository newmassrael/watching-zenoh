// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A lookup over sockets the test holds: what it sends, what it reads, and whether its sockets are
//! open, read on the test's thread.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::ptr::NonNull;

use wz_runtime_coop::udp_link::ReadDatagram;
use wz_runtime_coop::ClockSource;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::scout_responder::{hello_datagram, ResponderIdentity};
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::WhatAmI;

use super::*;

std::thread_local! {
    /// Whether the next open finds a socket.
    static OPENS: Cell<bool> = const { Cell::new(true) };
    /// The sockets open now.
    static LIVE: Cell<usize> = const { Cell::new(0) };
    /// Whether a Scout handed to the socket is sent.
    static SENDS: Cell<bool> = const { Cell::new(true) };
    /// The Scouts handed to the socket.
    static SENT: Cell<usize> = const { Cell::new(0) };
    /// The last Scout sent.
    static LAST_SCOUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// What the open sockets have to read.
    static INBOX: RefCell<VecDeque<Vec<u8>>> = const { RefCell::new(VecDeque::new()) };
    /// Whether the open socket's read has failed.
    static LOST: Cell<bool> = const { Cell::new(false) };
    /// The clock a look begins by, in microseconds.
    static NOW_US: Cell<u64> = const { Cell::new(0) };
    /// What of it the opening of a socket takes.
    static OPEN_TAKES_US: Cell<u64> = const { Cell::new(0) };
}

/// The thread's clock.
struct Clock;

impl ClockSource for Clock {
    fn now_us(&self) -> u64 {
        NOW_US.with(Cell::get)
    }
}

/// The test's socket, whose state is its thread's, aligned as a `u64` of the target is, which is as
/// much as a look's place gives a socket (`place_of`), so that a place can be aligned short of it.
struct Held([u64; 0]);

impl LookupSockets for Held {
    fn open(_ask: &ScoutAsk, _sockets: &AskSockets<'_>) -> Result<Self, LinkOpenError> {
        NOW_US.with(|now| now.set(now.get() + OPEN_TAKES_US.with(Cell::get)));
        let opened = OPENS.with(Cell::get).then(|| {
            LIVE.with(|live| live.set(live.get() + 1));
            Self([])
        });
        opened.ok_or(LinkOpenError::Refused)
    }

    fn send(&mut self, scout: &[u8]) -> bool {
        SENT.with(|sent| sent.set(sent.get() + 1));
        LAST_SCOUT.with(|last| *last.borrow_mut() = scout.to_vec());
        SENDS.with(Cell::get)
    }

    fn drain(&mut self, buffer: &mut [u8], taker: &mut crate::scout_port::Taker<'_>) {
        while let Some(datagram) = INBOX.with(|inbox| inbox.borrow_mut().pop_front()) {
            // One longer than the buffer is handed on as the head of it the buffer takes.
            let read = match buffer.get_mut(..datagram.len()) {
                Some(room) => {
                    room.copy_from_slice(&datagram);
                    ReadDatagram::Whole(room)
                }
                None => {
                    let head = datagram.get(..buffer.len()).unwrap_or_default();
                    buffer.copy_from_slice(head);
                    ReadDatagram::Cut(buffer)
                }
            };
            if !taker.take(read) {
                break;
            }
        }
    }

    fn gone(&self) -> bool {
        LOST.with(Cell::get)
    }

    // A look is stepped by the session's read, which waits: the lookup never calls it.
    fn wait(&mut self, _ms: u32) {}
}

impl Drop for Held {
    fn drop(&mut self) {
        LIVE.with(|live| live.set(live.get() - 1));
    }
}

const PORT: LookupPort = LookupPort::of::<Held>();

/// The bytes of a cell of a table a look of the test's port takes its place from.
const CELL_BYTES: usize = cell_holding(lookup_place_of::<Held>());

/// The place a port's own calls name is the one its sockets' type lays out at build time, which a
/// region of a build reserves. Turned red by a call that answers another layout.
#[test]
fn a_ports_calls_name_the_place_of_its_sockets() {
    assert_eq!(lookup_place(PORT), lookup_place_of::<Held>());
    let held = SOCKETS_AT + core::mem::size_of::<Option<Held>>();
    assert!(
        lookup_place(PORT).size() >= held,
        "the sockets past the look"
    );
}

/// The memory of a table of one such cell, aligned as an arena's spans are.
#[repr(C, align(16))]
struct Place([u8; LentByteCells::head_bytes(1) + CELL_BYTES]);

impl Place {
    const FREE: Self = Self([0; LentByteCells::head_bytes(1) + CELL_BYTES]);
}

/// A fresh thread's state, the next open finding a socket.
fn reset() {
    OPENS.with(|opens| opens.set(true));
    LIVE.with(|live| live.set(0));
    SENDS.with(|sends| sends.set(true));
    SENT.with(|sent| sent.set(0));
    INBOX.with(|inbox| inbox.borrow_mut().clear());
    LOST.with(|lost| lost.set(false));
    NOW_US.with(|now| now.set(0));
    OPEN_TAKES_US.with(|takes| takes.set(0));
}

fn live() -> usize {
    LIVE.with(Cell::get)
}

fn sent() -> usize {
    SENT.with(Cell::get)
}

/// A Hello from a router that is the node `zid` (four bytes of it) naming `locator`, waiting on
/// the open socket.
fn answer(zid: u8, locator: &str) {
    let identity = ResponderIdentity::try_new(
        WhatAmI::Router,
        std::vec![zid; 4],
        std::vec![locator.into()],
    )
    .expect("a zid of four bytes is a node's");
    let hello = hello_datagram(&identity).expect("a zid of four bytes fits the Hello");
    INBOX.with(|inbox| inbox.borrow_mut().push_back(hello));
}

/// A look for a router or a peer with a budget of `budget_ms`, asking again within it where
/// `asks_again`.
fn ask(budget_ms: u64, asks_again: bool) -> LookAsk {
    LookAsk {
        port: PORT,
        scout: ScoutAsk::under(
            (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7446),
            0b011,
            None,
            budget_ms,
            &SessionPolicy::defaults(),
        ),
        sockets: LookSockets {
            interface: None,
            of_locator: crate::scout_port::OfLocator::NO,
            ttl: None,
            loopback: MulticastLoopback::OsDefault,
        },
        names_session: false,
        asks_again,
        after_loss: false,
        dials: LookAsk::dials_under(&wz_session_core::limits::RuntimeLimits::BUILD),
    }
}

/// The table in `place`, as a session's arena lends its links' transmit slots.
fn cells(place: &mut Place) -> LentByteCells<LinkCellFlag> {
    let at = NonNull::from(&mut place.0).cast::<u8>();
    // SAFETY: the place is zero and of the table's head and its one cell, and outlives the table
    // and what it lends in each test, which reaches it by the table alone.
    unsafe { LentByteCells::over(at, CELL_BYTES, 1) }
}

/// A lookup whose looks take the cell of `place`.
fn lookup(place: &mut Place) -> Lookup {
    Lookup::new(PORT, cells(place)).expect("the cell holds a look")
}

/// The sixteen-byte zid of the node `zid` (four bytes of it).
fn node(zid: u8) -> NodeZid {
    let mut node = [0u8; 16];
    node[..4].fill(zid);
    node
}

/// A look takes the first node that answers, writes where it answered, and lets its socket go:
/// the socket is open only while it looks. The CONTROL is the step before the Hello, which waits
/// with the socket open. Turned red by a look that keeps its socket past its answer (`end` left
/// out of `write_rows`), or one that takes a later Hello over the first.
#[test]
fn a_look_takes_the_first_node_that_answers_and_lets_its_socket_go() {
    reset();
    let ask = ask(1000, false);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    assert_eq!(live(), 0, "no socket is open before a look");
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!((live(), sent()), (1, 1), "one socket, one Scout");
    assert_eq!(lookup.step(1_000), LookStep::Waiting, "CONTROL");
    assert_eq!(
        live(),
        1,
        "CONTROL: the socket is open while the look waits"
    );

    answer(0x11, "tcp/10.0.0.1:7447");
    answer(0x22, "tcp/10.0.0.2:7447");
    assert_eq!(lookup.step(2_000), LookStep::Found);
    let mut rows = Vec::new();
    assert_eq!(
        lookup.write_rows(|text| {
            rows.push(std::string::String::from(text));
            true
        }),
        1
    );
    assert_eq!(rows, ["tcp/10.0.0.1:7447"]);
    assert_eq!(live(), 0, "the socket is let go of once the answer is read");
    assert_eq!(lookup.found(), Some(node(0x11)));
    assert_eq!(lookup.step(3_000), LookStep::Idle);
}

/// A look of one window that nobody answers ends at its budget with no node and its socket let
/// go of, its deadline the budget's end. Turned red by a look that ends before its budget, or one
/// that keeps its socket past its end.
#[test]
fn a_look_nobody_answers_ends_at_its_budget() {
    reset();
    let ask = ask(50, false);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.until_us(), Some(50_000));
    assert_eq!(lookup.step(49_000), LookStep::Waiting);
    assert_eq!(lookup.step(50_000), LookStep::NoneFound);
    assert_eq!((live(), sent()), (0, 1), "one Scout, its socket let go of");
    assert_eq!(lookup.until_us(), None);
    assert_eq!(lookup.found(), None);
}

/// A look's budget runs from its first Scout: sockets that took longer to open than the whole of it
/// leave the node all of it to answer in. The CONTROL is the look whose sockets open at once. Turned
/// red by a budget counted from before the sockets opened, whose look ends at its first step.
#[test]
fn a_looks_budget_is_counted_from_its_scout() {
    for opening_us in [0, 70_000] {
        reset();
        OPEN_TAKES_US.with(|takes| takes.set(opening_us));
        let ask = ask(50, false);
        let mut place = Place::FREE;
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, None, &Clock));
        assert_eq!(lookup.until_us(), Some(opening_us + 50_000));
        assert_eq!(lookup.step(opening_us + 49_000), LookStep::Waiting);
        answer(0x11, "tcp/10.0.0.1:7447");
        assert_eq!(lookup.step(opening_us + 49_500), LookStep::Found);
    }
}

/// A look that ends with no node says whether one was asked: the CONTROL is the look whose Scout
/// left, which nobody answered. No socket that opens, no cell to open one in, and a Scout no socket
/// sent each asked nobody. Turned red by either told as the other.
#[test]
fn a_look_that_asked_nobody_does_not_say_that_nobody_answered() {
    reset();
    let ask = ask(50, false);
    let mut place = Place::FREE;
    let cells = cells(&mut place);
    let mut lookup = Lookup::new(PORT, cells).expect("the cell holds a look");
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.step(50_000), LookStep::NoneFound);
    assert_eq!(lookup.why_none(), Refusal::NoNodeFound, "CONTROL");

    SENDS.with(|sends| sends.set(false));
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(
        lookup.step(1_000),
        LookStep::NoneFound,
        "nothing to wait for"
    );
    assert_eq!(lookup.why_none(), Refusal::ScoutNotSent, "no Scout left");
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.give_up(), Some(Refusal::ScoutNotSent));
    SENDS.with(|sends| sends.set(true));

    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.give_up(), Some(Refusal::NoNodeFound), "CONTROL");
    OPENS.with(|opens| opens.set(false));
    assert!(!lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.why_none(), Refusal::ScoutNotSent, "no socket opened");
    OPENS.with(|opens| opens.set(true));

    let _link = cells.claim().expect("the cell is free");
    assert!(!lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.why_none(), Refusal::ScoutNotSent, "no cell is left");
}

/// A look whose sockets are lost after its Scout left says so, whether a step of it finds them lost
/// or it is given up first, and not that nobody answered: the CONTROL is the look that keeps its
/// socket. One whose Scout no socket sent asked nobody, whatever became of the socket. Turned red
/// by a look that says of its sockets only whether they sent.
#[test]
fn a_look_whose_sockets_are_lost_does_not_say_that_nobody_answered() {
    for (sends, lost, why) in [
        (true, false, Refusal::NoNodeFound),
        (true, true, Refusal::ScoutSocketsLost),
        (false, true, Refusal::ScoutNotSent),
    ] {
        reset();
        SENDS.with(|on| on.set(sends));
        let ask = ask(50, false);
        let mut place = Place::FREE;
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, None, &Clock));
        LOST.with(|on| on.set(lost));
        assert_eq!(lookup.step(50_000), LookStep::NoneFound);
        assert_eq!(lookup.why_none(), why, "sends {sends}, lost {lost}");
        LOST.with(|on| on.set(false));

        assert!(lookup.begin(&ask, None, &Clock));
        LOST.with(|on| on.set(lost));
        assert_eq!(lookup.give_up(), Some(why), "sends {sends}, lost {lost}");
    }
}

/// A look that asks again asked a node once any of its Scouts left, though the first did not. Turned
/// red by a look judged by its first Scout alone.
#[cfg(feature = "scout-survey")]
#[test]
fn a_look_whose_later_scout_left_asked_a_node() {
    reset();
    let ask = ask(3000, true);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    SENDS.with(|sends| sends.set(false));
    assert!(lookup.begin(&ask, None, &Clock));
    SENDS.with(|sends| sends.set(true));
    assert_eq!(lookup.step(1_000_000), LookStep::Waiting);
    assert_eq!(sent(), 2, "CONTROL: the second window's Scout");
    assert_eq!(lookup.step(3_000_000), LookStep::NoneFound);
    assert_eq!(lookup.why_none(), Refusal::NoNodeFound);
}

/// A look that asks again sends a Scout at the start of each window, each twice the last, until
/// its budget ends; one that does not sends one (the CONTROL), and is every look of a build without
/// `scout-survey`. Turned red by a look that asks again where it was told not to, or ends at its
/// first window where it was told to ask again.
#[test]
fn a_look_that_asks_again_scouts_each_window_until_its_budget() {
    let asks: &[(bool, usize)] = if cfg!(feature = "scout-survey") {
        &[(false, 1), (true, 2)]
    } else {
        &[(false, 1)]
    };
    for &(asks_again, scouts) in asks {
        reset();
        let ask = ask(3000, asks_again);
        let mut place = Place::FREE;
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, None, &Clock));
        assert_eq!(lookup.step(1_000_000), LookStep::Waiting);
        assert_eq!(lookup.step(2_999_000), LookStep::Waiting);
        assert_eq!(lookup.step(3_000_000), LookStep::NoneFound);
        assert_eq!(sent(), scouts, "asks again: {asks_again}");
        assert_eq!(live(), 0);
    }
}

/// Each window of a look that asks again runs its whole period, wherever in a millisecond the step
/// that opened it came: the Scout after the second leaves no earlier than two periods past it. The
/// CONTROL is the read a millisecond later, which sends it. Turned red by a window begun at the
/// clock's reading cut to its millisecond (`Scouting::asks_again`).
#[cfg(feature = "scout-survey")]
#[test]
fn a_later_window_runs_its_whole_period_wherever_in_a_millisecond_it_opened() {
    for place_us in [1, 500, 999] {
        reset();
        let ask = ask(7000, true);
        let mut place = Place::FREE;
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, None, &Clock));
        let opened_us = 1_000_000 + place_us;
        assert_eq!(lookup.step(opened_us), LookStep::Waiting);
        assert_eq!(sent(), 2, "the second window's Scout");
        let ends_us = opened_us + 2_000_000;
        assert_eq!(lookup.step(ends_us - 1), LookStep::Waiting);
        assert_eq!(sent(), 2, "opened {place_us} us in: a microsecond short");
        assert_eq!(lookup.step(ends_us + 1_000), LookStep::Waiting);
        assert_eq!(sent(), 3, "CONTROL");
    }
}

/// In the last millisecond of its budget a look sends no Scout, which would have no time to be
/// answered in, and ends at the budget. The CONTROL is the Scouts sent before. Turned red by a
/// window of no length opened there.
#[cfg(feature = "scout-survey")]
#[test]
fn the_last_millisecond_of_a_budget_opens_no_window() {
    reset();
    let ask = ask(1001, true);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(sent(), 1, "CONTROL");
    assert_eq!(lookup.step(1_000_500), LookStep::Waiting);
    assert_eq!(sent(), 1, "half a millisecond is left");
    assert_eq!(lookup.step(1_001_000), LookStep::NoneFound);
    assert_eq!((live(), sent()), (0, 1));
}

/// What arrives in a window whose Scout could not be sent is no answer to the Scout of the next
/// one, however many datagrams it is: a Hello names no Scout it answers, so each is read and let go
/// before the next window opens. The CONTROL is the Hello that arrives after that Scout, which the
/// look takes. Turned red by a step that reads one datagram of such a window and leaves the rest.
#[cfg(feature = "scout-survey")]
#[test]
fn what_arrives_before_a_scout_is_sent_is_no_answer_to_it() {
    reset();
    let ask = ask(3000, true);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    SENDS.with(|sends| sends.set(false));
    assert!(lookup.begin(&ask, None, &Clock));
    answer(0x11, "tcp/10.0.0.1:7447");
    answer(0x22, "tcp/10.0.0.2:7447");
    assert_eq!(lookup.step(1_000), LookStep::Waiting);

    SENDS.with(|sends| sends.set(true));
    assert_eq!(lookup.step(1_000_000), LookStep::Waiting);
    assert_eq!(sent(), 2, "the next window's Scout");
    assert_eq!(lookup.step(1_001_000), LookStep::Waiting, "no answer to it");

    answer(0x33, "tcp/10.0.0.3:7447");
    assert_eq!(lookup.step(1_002_000), LookStep::Found, "CONTROL");
    assert_eq!(lookup.write_rows(|_| true), 1);
    assert_eq!(lookup.found(), Some(node(0x33)));
}

/// A look whose socket does not open ends at once with no node; one whose socket is lost while it
/// looks ends at that read. Turned red by a look that waits on no socket.
#[test]
fn a_look_with_no_socket_ends_with_no_node() {
    reset();
    let ask = ask(1000, cfg!(feature = "scout-survey"));
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    OPENS.with(|opens| opens.set(false));
    assert!(!lookup.begin(&ask, None, &Clock), "no socket opens");
    assert_eq!(lookup.step(1_000), LookStep::Idle);

    OPENS.with(|opens| opens.set(true));
    assert!(lookup.begin(&ask, None, &Clock), "CONTROL: a socket opens");
    LOST.with(|lost| lost.set(true));
    assert_eq!(lookup.step(1_000), LookStep::NoneFound);
    assert_eq!(live(), 0);
}

/// A look given up lets its socket go, and a lookup dropped mid-look does too. Turned red by a
/// give-up or a drop that leaves its socket open.
#[test]
fn a_look_given_up_or_dropped_lets_its_socket_go() {
    reset();
    let ask = ask(1000, false);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    assert_eq!(lookup.give_up(), None, "no look is under way");
    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.give_up(), Some(Refusal::NoNodeFound));
    assert_eq!(live(), 0);
    assert_eq!(lookup.step(1_000), LookStep::Idle);
    assert!(lookup.begin(&ask, None, &Clock));
    drop(lookup);
    assert_eq!(live(), 0, "the drop let the socket go");
}

/// Each locator a node answered with is written as a stated endpoint's row is, past a key its link
/// does not read. Turned red by a found locator cut at such a key.
#[test]
fn a_found_locator_is_read_as_the_stated_endpoints_are() {
    reset();
    let ask = ask(1000, false);
    let mut place = Place::FREE;
    let mut lookup = lookup(&mut place);
    assert!(lookup.begin(&ask, None, &Clock));
    answer(0x11, "tcp/10.0.0.1:7447#other=lo");
    assert_eq!(lookup.step(1_000), LookStep::Found);
    let mut rows = Vec::new();
    lookup.write_rows(|text| {
        rows.push(String::from(text));
        true
    });
    assert_eq!(rows, ["tcp/10.0.0.1:7447#other=lo"]);
}

/// Each Scout of a look names the zid it is begun with, as zenoh-pico's lookup names its session's,
/// and one begun with none names none (the CONTROL). Turned red by a window that names the ask's
/// zid over the one the look was begun with.
#[test]
fn a_looks_scouts_name_the_zid_it_was_begun_with() {
    let scout_names = |asker: Option<SessionZid>| {
        reset();
        let ask = ask(1000, false);
        let mut place = Place::FREE;
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, asker, &Clock));
        let scout = LAST_SCOUT.with(|last| last.borrow().clone());
        scout.windows(4).any(|bytes| bytes == [0x5a; 4])
    };
    assert!(!scout_names(None), "CONTROL: a Scout that names no zid");
    assert!(scout_names(Some(SessionZid::from([0x5a; 4]))));
}

/// A look lies in a cell wherever it starts, from the first of its bytes aligned for the place. The
/// CONTROL is where the cell starts. Turned red by a look refused a cell that starts unaligned, or
/// one that writes its place where the cell starts.
#[test]
fn a_look_lies_in_a_cell_that_starts_unaligned() {
    reset();
    let place = lookup_place(PORT);
    let bytes = cell_holding(place);
    let head = LentByteCells::head_bytes(2);
    let mut room = std::vec![0u128; (head + 2 * bytes).div_ceil(core::mem::size_of::<u128>())];
    let at = NonNull::new(room.as_mut_ptr().cast::<u8>()).expect("the room");
    // SAFETY: the room is zero and of the table's head and its two cells, and outlives the table
    // and what it lends.
    let cells: LentByteCells<LinkCellFlag> = unsafe { LentByteCells::over(at, bytes, 2) };
    let first = cells.claim().expect("the first cell");
    let second = cells.claim().expect("the second cell");
    assert_ne!(
        second.raw().0.align_offset(place.align()),
        0,
        "CONTROL: the cell the look is left starts unaligned"
    );
    drop(second);
    let mut lookup = Lookup::new(PORT, cells).expect("the cell holds a look");
    assert!(lookup.begin(&ask(50, false), None, &Clock));
    assert!(cells.claim().is_none(), "the look holds the second cell");
    assert_eq!(lookup.give_up(), Some(Refusal::NoNodeFound));
    drop(first);
}

/// A lookup is made only over a table whose cells are long enough for a look, and not over one of
/// no cell. Turned red by a lookup made whatever its room holds, which would look and find none.
#[test]
fn a_lookup_over_cells_too_short_for_a_look_is_not_made() {
    let mut place = Place::FREE;
    let at = NonNull::from(&mut place.0).cast::<u8>();
    let whole = cell_holding(lookup_place(PORT));
    let made = |bytes: usize| {
        // SAFETY: the place is of the table's head and a cell of `bytes`, and outlives it.
        let cells = unsafe { LentByteCells::over(at, bytes, 1) };
        Lookup::new(PORT, cells).is_some()
    };
    assert!(!made(whole - 1));
    assert!(made(whole), "CONTROL");
    assert!(Lookup::new(PORT, LentByteCells::none()).is_none());
}

/// A look holds its cell from its beginning until its answer is read or it ends with none: the
/// cell is free before it, after a look nobody answered, one given up, one no socket opened for,
/// one dropped, and after the answer's rows are written, which the link the walk dials next takes
/// the cell after. Turned red by a look that keeps its cell past any of those ends, or that gives
/// it back with its answer unread (the CONTROL).
#[test]
fn a_look_holds_its_cell_until_its_answer_is_read() {
    reset();
    let ask = ask(50, false);
    let mut place = Place::FREE;
    let cells = cells(&mut place);
    let mut lookup = Lookup::new(PORT, cells).expect("the cell holds a look");
    assert_eq!(cells.in_use(), 0, "no look has begun");

    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(cells.in_use(), 1);
    assert_eq!(lookup.step(50_000), LookStep::NoneFound);
    assert_eq!(cells.in_use(), 0, "nobody answered");

    assert!(lookup.begin(&ask, None, &Clock));
    assert_eq!(lookup.give_up(), Some(Refusal::NoNodeFound));
    assert_eq!(cells.in_use(), 0, "given up");

    OPENS.with(|opens| opens.set(false));
    assert!(!lookup.begin(&ask, None, &Clock));
    assert_eq!(cells.in_use(), 0, "no socket opened");
    OPENS.with(|opens| opens.set(true));

    assert!(lookup.begin(&ask, None, &Clock));
    answer(0x11, "tcp/10.0.0.1:7447");
    assert_eq!(lookup.step(1_000), LookStep::Found);
    assert_eq!(cells.in_use(), 1, "CONTROL: the answer is unread");
    assert_eq!(lookup.write_rows(|_| true), 1);
    assert_eq!(cells.in_use(), 0, "the answer is read");

    assert!(lookup.begin(&ask, None, &Clock));
    drop(lookup);
    assert_eq!(cells.in_use(), 0, "dropped");
}

/// A look that begins while every cell is lent ends at once with no node, opens no socket and
/// sends nothing; once the cell is given back the next looks (the CONTROL). Turned red by a look
/// that begins over a cell another holds.
#[test]
fn a_look_with_no_cell_left_ends_with_no_node() {
    reset();
    let ask = ask(50, false);
    let mut place = Place::FREE;
    let cells = cells(&mut place);
    let mut lookup = Lookup::new(PORT, cells).expect("the cell holds a look");
    let link = cells.claim().expect("the cell is free");
    assert!(!lookup.begin(&ask, None, &Clock));
    assert_eq!((live(), sent()), (0, 0));
    assert_eq!(lookup.step(1_000), LookStep::Idle);
    drop(link);
    assert!(lookup.begin(&ask, None, &Clock), "CONTROL: a cell is left");
}

/// A look dials the endpoints of the Hello it keeps, held to the endpoints the node's runtime
/// limits let it dial: the build's limits give the smaller of the two (the CONTROL), and a
/// statement of fewer endpoints holds the look to those. Turned red by a look sized by the
/// build's `MAX_STATIC_CONNECT` whatever its runtime limits state, or by the Hello's locators
/// alone.
#[test]
fn a_looks_dials_are_held_to_the_runtime_limits_static_connect() {
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::limits::RuntimeLimits;
    assert_eq!(
        LookAsk::dials_under(&RuntimeLimits::BUILD),
        caps::SCOUT_HELLO_LOCATORS.min(caps::MAX_STATIC_CONNECT),
        "CONTROL: the build's limits"
    );
    let mut limits = RuntimeLimits::BUILD;
    limits
        .select_max_static_connect(Quota::at_most(1))
        .expect("one endpoint is within the build's domain");
    assert_eq!(
        LookAsk::dials_under(&limits),
        1.min(caps::SCOUT_HELLO_LOCATORS)
    );
}

/// A lookup keeps the record each look reads into in its place, after its sockets, and not in
/// itself: a session keeps of a lookup it may never begin a few words and the look under way. The
/// record's bytes are the one buffer, so the place holds one Hello's and no second. Turned red by
/// a lookup that holds the record inline (its size past one Hello's bytes), a place laid out for
/// the sockets alone, or one with a buffer beside the record.
#[test]
fn a_lookups_record_lies_in_its_place_and_is_its_one_buffer() {
    use wz_session_core::scouting_host::held_hello::FIRST_HELLO_BYTES;
    assert!(
        core::mem::size_of::<Lookup>() < FIRST_HELLO_BYTES,
        "the lookup holds no buffer of a Hello's bytes"
    );
    let held = core::mem::size_of::<Option<Held>>() + core::mem::size_of::<FirstHello>();
    let place = lookup_place(PORT).size();
    assert!(place >= held, "the place holds the sockets and the record");
    assert!(
        place < held + FIRST_HELLO_BYTES,
        "the place holds no buffer beside the record"
    );
}
