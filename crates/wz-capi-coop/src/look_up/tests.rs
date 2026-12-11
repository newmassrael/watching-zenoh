// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A lookup over sockets the test holds: what it sends, what it reads, and whether its sockets are
//! open, read on the test's thread.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::ptr::NonNull;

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
    /// The last Scout sent.
    static LAST_SCOUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// What the open sockets have to read.
    static INBOX: RefCell<VecDeque<Vec<u8>>> = const { RefCell::new(VecDeque::new()) };
    /// Whether the open socket's read has failed.
    static LOST: Cell<bool> = const { Cell::new(false) };
}

/// The test's socket, whose state is its thread's, aligned as a socket's handle is, so that a
/// place can be aligned short of it.
#[repr(align(8))]
struct Held;

impl LookupSockets for Held {
    fn open(_ask: &ScoutAsk, _sockets: &AskSockets<'_>) -> Option<Self> {
        OPENS.with(Cell::get).then(|| {
            LIVE.with(|live| live.set(live.get() + 1));
            Self
        })
    }

    fn send(&mut self, scout: &[u8]) -> bool {
        SENT.with(|sent| sent.set(sent.get() + 1));
        LAST_SCOUT.with(|last| *last.borrow_mut() = scout.to_vec());
        true
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8]) -> bool) {
        while let Some(datagram) = INBOX.with(|inbox| inbox.borrow_mut().pop_front()) {
            // One longer than the buffer is handed to nobody.
            let Some(room) = buffer.get_mut(..datagram.len()) else {
                continue;
            };
            room.copy_from_slice(&datagram);
            if !on_datagram(room) {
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

static PORT: LookupPort = LookupPort::of::<Held>();

/// The bytes of a place of the test's port and one more, so a place can start one byte in.
const PLACE_BYTES: usize = lookup_place(&LookupPort::of::<Held>()).size() + 1;

/// The place a lookup's sockets and record lie in, aligned for any of them.
#[repr(C, align(16))]
struct Place([u8; PLACE_BYTES]);

/// A fresh thread's state, the next open finding a socket.
fn reset() {
    OPENS.with(|opens| opens.set(true));
    LIVE.with(|live| live.set(0));
    SENT.with(|sent| sent.set(0));
    INBOX.with(|inbox| inbox.borrow_mut().clear());
    LOST.with(|lost| lost.set(false));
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
        port: &PORT,
        scout: ScoutAsk::under(
            (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7446),
            0b011,
            None,
            budget_ms,
            &SessionPolicy::defaults(),
        ),
        sockets: LookSockets {
            interface: None,
            ttl: None,
            loopback: MulticastLoopback::OsDefault,
        },
        names_session: false,
        asks_again,
        after_loss: false,
        dials: LookAsk::dials_under(&wz_session_core::limits::RuntimeLimits::BUILD),
    }
}

/// A lookup over `place`.
fn lookup(place: &mut Place) -> Lookup {
    let at = NonNull::from(&mut place.0).cast::<u8>();
    // SAFETY: the place outlives the lookup in each test, which reaches it alone.
    let (at, record) =
        unsafe { Lookup::placed(&PORT, at, place.0.len()) }.expect("the place holds them");
    Lookup::over(at, record)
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
/// out of `Found`), or one that takes a later Hello over the first.
#[test]
fn a_look_takes_the_first_node_that_answers_and_lets_its_socket_go() {
    reset();
    let ask = ask(1000, false);
    let mut place = Place([0; PLACE_BYTES]);
    let mut lookup = lookup(&mut place);
    assert_eq!(live(), 0, "no socket is open before a look");
    assert!(lookup.begin(&ask, None, 0));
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
    assert_eq!(live(), 0, "the socket is let go of once a node answers");
    let mut rows = Vec::new();
    assert_eq!(
        lookup.write_rows(|text| {
            rows.push(std::string::String::from(text));
            true
        }),
        1
    );
    assert_eq!(rows, ["tcp/10.0.0.1:7447"]);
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
    let mut place = Place([0; PLACE_BYTES]);
    let mut lookup = lookup(&mut place);
    assert!(lookup.begin(&ask, None, 0));
    assert_eq!(lookup.until_us(), Some(50_000));
    assert_eq!(lookup.step(49_000), LookStep::Waiting);
    assert_eq!(lookup.step(50_000), LookStep::NoneFound);
    assert_eq!((live(), sent()), (0, 1), "one Scout, its socket let go of");
    assert_eq!(lookup.until_us(), None);
    assert_eq!(lookup.found(), None);
}

/// A look that asks again sends a Scout at the start of each window, each twice the last, until
/// its budget ends; one that does not sends one (the CONTROL). Turned red by a look that asks
/// again where it was told not to, or ends at its first window where it was told to ask again.
#[test]
fn a_look_that_asks_again_scouts_each_window_until_its_budget() {
    for (asks_again, scouts) in [(false, 1), (true, 2)] {
        reset();
        let ask = ask(3000, asks_again);
        let mut place = Place([0; PLACE_BYTES]);
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, None, 0));
        assert_eq!(lookup.step(1_000_000), LookStep::Waiting);
        assert_eq!(lookup.step(2_999_000), LookStep::Waiting);
        assert_eq!(lookup.step(3_000_000), LookStep::NoneFound);
        assert_eq!(sent(), scouts, "asks again: {asks_again}");
        assert_eq!(live(), 0);
    }
}

/// A look whose socket does not open ends at once with no node; one whose socket is lost while it
/// looks ends at that read. Turned red by a look that waits on no socket.
#[test]
fn a_look_with_no_socket_ends_with_no_node() {
    reset();
    let ask = ask(1000, true);
    let mut place = Place([0; PLACE_BYTES]);
    let mut lookup = lookup(&mut place);
    OPENS.with(|opens| opens.set(false));
    assert!(!lookup.begin(&ask, None, 0), "no socket opens");
    assert_eq!(lookup.step(1_000), LookStep::Idle);

    OPENS.with(|opens| opens.set(true));
    assert!(lookup.begin(&ask, None, 0), "CONTROL: a socket opens");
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
    let mut place = Place([0; PLACE_BYTES]);
    let mut lookup = lookup(&mut place);
    assert!(!lookup.give_up(), "no look is under way");
    assert!(lookup.begin(&ask, None, 0));
    assert!(lookup.give_up());
    assert_eq!(live(), 0);
    assert_eq!(lookup.step(1_000), LookStep::Idle);
    assert!(lookup.begin(&ask, None, 0));
    drop(lookup);
    assert_eq!(live(), 0, "the drop let the socket go");
}

/// Each locator a node answered with is written as the ABI's reading of its endpoints reads it, and
/// as written where it was told no reading (the CONTROL). Turned red by a found locator written as
/// the Hello carried it whatever the ABI reads.
#[test]
fn a_found_locator_is_read_as_the_abis_endpoints_are() {
    fn up_to_hash<'t>(text: &'t str, _kept: &'t mut LocatorText) -> &'t str {
        text.split('#').next().unwrap_or(text)
    }
    let rows = |reading: Option<EndpointReading>| {
        reset();
        let ask = ask(1000, false);
        let mut place = Place([0; PLACE_BYTES]);
        let mut lookup = lookup(&mut place);
        if let Some(reading) = reading {
            lookup.read_found_by(reading);
        }
        assert!(lookup.begin(&ask, None, 0));
        answer(0x11, "tcp/10.0.0.1:7447#iface=lo");
        assert_eq!(lookup.step(1_000), LookStep::Found);
        let mut rows = Vec::new();
        lookup.write_rows(|text| {
            rows.push(String::from(text));
            true
        });
        rows
    };
    assert_eq!(rows(None), ["tcp/10.0.0.1:7447#iface=lo"], "CONTROL");
    assert_eq!(rows(Some(up_to_hash)), ["tcp/10.0.0.1:7447"]);
}

/// Each Scout of a look names the zid it is begun with, as zenoh-pico's lookup names its session's,
/// and one begun with none names none (the CONTROL). Turned red by a window that names the ask's
/// zid over the one the look was begun with.
#[test]
fn a_looks_scouts_name_the_zid_it_was_begun_with() {
    let scout_names = |asker: Option<SessionZid>| {
        reset();
        let ask = ask(1000, false);
        let mut place = Place([0; PLACE_BYTES]);
        let mut lookup = lookup(&mut place);
        assert!(lookup.begin(&ask, asker, 0));
        let scout = LAST_SCOUT.with(|last| last.borrow().clone());
        scout.windows(4).any(|bytes| bytes == [0x5a; 4])
    };
    assert!(!scout_names(None), "CONTROL: a Scout that names no zid");
    assert!(scout_names(Some(SessionZid::from([0x5a; 4]))));
}

/// A place too small for the port's sockets, or aligned short of them, is refused, and a
/// lookup's place too small for its sockets and its record ([`lookup_place`]) or aligned short
/// of them is refused as well. Turned red by a place taken whatever its size or its alignment.
#[test]
fn a_place_short_of_the_sockets_is_refused() {
    let mut place = Place([0; PLACE_BYTES]);
    let base = NonNull::from(&mut place.0).cast::<u8>();
    let size = PORT.layout().size();
    let whole = lookup_place(&PORT).size();
    // SAFETY: each place is of the bytes named, within `place`.
    unsafe {
        assert!(PortPlace::new(&PORT, base, size - 1).is_none());
        assert!(PortPlace::new(&PORT, base.add(1), size).is_none());
        assert!(PortPlace::new(&PORT, base, size).is_some(), "CONTROL");
        assert!(Lookup::placed(&PORT, base, whole - 1).is_none());
        assert!(Lookup::placed(&PORT, base.add(1), whole).is_none());
        assert!(Lookup::placed(&PORT, base, whole).is_some(), "CONTROL");
    }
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
    use wz_session_core::scouting_host::hello_table::FIRST_HELLO_BYTES;
    assert!(
        core::mem::size_of::<Lookup>() < FIRST_HELLO_BYTES,
        "the lookup holds no buffer of a Hello's bytes"
    );
    let held = core::mem::size_of::<Option<Held>>() + core::mem::size_of::<FirstHello>();
    let place = lookup_place(&PORT).size();
    assert!(place >= held, "the place holds the sockets and the record");
    assert!(
        place < held + FIRST_HELLO_BYTES,
        "the place holds no buffer beside the record"
    );
}
