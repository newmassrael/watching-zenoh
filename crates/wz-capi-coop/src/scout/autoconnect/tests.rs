// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The autoconnect's dial of a node it found, over a host the test scripts: the script's clock
//! moves only when the dial rests, and the node comes up at an instant of that clock, so how long a
//! dial waits and which locator reaches the node are read off it, with no socket, no thread and no
//! wall clock.

use core::cell::{Cell, RefCell};

use wz_session_core::scouting_host::decode_scouted_hello;

use super::*;

/// A session and a clock the test scripts: the locators it takes a dial to, each with how long
/// after its dial its peer comes up (`None`: never), and every other refused.
struct Dials {
    now_us: Cell<u64>,
    takes: Vec<(&'static str, Option<u64>)>,
    /// Whether the session reaches the node before any dial.
    reached_before: bool,
    /// The instant of the clock the node comes up, once a dial that brings it up is made.
    up_at_us: Cell<Option<u64>>,
    /// When each dial that brings the node up ends, by its number.
    ends_at_us: RefCell<Vec<(u64, u64)>>,
    /// Each dial asked, with the instant it was asked at.
    dialled: RefCell<Vec<(String, u64)>>,
    /// The node each dial was asked for, in the order of `dialled`.
    nodes: RefCell<Vec<Option<NodeZid>>>,
    /// The locators a link is wanted at once the node is reached: none in a session that holds one
    /// link to a peer.
    beside: Vec<&'static str>,
}

impl Dials {
    fn new(takes: Vec<(&'static str, Option<u64>)>) -> Self {
        Self {
            now_us: Cell::new(0),
            takes,
            reached_before: false,
            up_at_us: Cell::new(None),
            ends_at_us: RefCell::new(Vec::new()),
            dialled: RefCell::new(Vec::new()),
            nodes: RefCell::new(Vec::new()),
            beside: Vec::new(),
        }
    }

    fn dialled(&self) -> Vec<(String, u64)> {
        self.dialled.borrow().clone()
    }
}

impl DialHost for Dials {
    fn attach(&self, locator: &str, node: Option<NodeZid>) -> Option<u64> {
        let now = self.now_us.get();
        self.dialled.borrow_mut().push((locator.to_owned(), now));
        self.nodes.borrow_mut().push(node);
        let at = self.takes.iter().position(|(taken, _)| *taken == locator)?;
        if let Some(after) = self.takes[at].1 {
            let up = now + after;
            self.ends_at_us.borrow_mut().push((at as u64, up));
            let first = self.up_at_us.get().is_none_or(|at| up < at);
            if first {
                self.up_at_us.set(Some(up));
            }
        }
        Some(at as u64)
    }

    fn under_way(&self, dial: u64) -> bool {
        let ends = self.ends_at_us.borrow();
        let end = ends.iter().find(|(of, _)| *of == dial);
        end.is_none_or(|(_, at)| self.now_us.get() < *at)
    }

    fn wants(&self, zid: &[u8], locator: &str) -> bool {
        !self.reaches(zid) || self.beside.contains(&locator)
    }

    fn reaches(&self, _zid: &[u8]) -> bool {
        self.reached_before
            || self
                .up_at_us
                .get()
                .is_some_and(|at| self.now_us.get() >= at)
    }

    fn now_us(&self) -> u64 {
        self.now_us.get()
    }

    fn rest(&self, ms: u32) {
        self.now_us.set(self.now_us.get() + u64::from(ms) * 1_000);
    }
}

/// A peer's Hello naming `locators`, through the decode the survey reads it with.
fn hello(locators: &[&str]) -> ScoutedHello {
    const S_MID_HELLO: u8 = 0x02;
    const L_FLAG: u8 = 0x20;
    let header = S_MID_HELLO | if locators.is_empty() { 0 } else { L_FLAG };
    let mut bytes = vec![header, 0x09, 1 | (3 << 4)];
    bytes.extend_from_slice(&[0x5A; 4]);
    if !locators.is_empty() {
        bytes.push(u8::try_from(locators.len()).expect("a few locators"));
        for locator in locators {
            bytes.push(u8::try_from(locator.len()).expect("a short locator"));
            bytes.extend_from_slice(locator.as_bytes());
        }
    }
    decode_scouted_hello(&bytes).expect("the test's own Hello decodes")
}

/// Never stop.
fn going() -> bool {
    false
}

/// A dial whose node does not come up is waited for its open wait on the host's clock, then the
/// next locator is dialled, and the node reached through it is reached at the instant it comes up:
/// the first dial at 0, the second at the open wait, the end 30 ms after it. Turned red by a wait
/// counted on any clock but the host's.
#[test]
fn a_dial_waits_its_open_wait_on_the_hosts_clock_then_dials_the_next_locator() {
    let dials = Dials::new(vec![
        ("tcp/10.0.0.1:7447", None),
        ("tcp/10.0.0.2:7447", Some(30_000)),
    ]);
    let reached = connect(
        &dials,
        &hello(&["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]),
        Duration::from_millis(50),
        &going,
    );
    assert!(reached, "the second locator reaches the node");
    assert_eq!(
        dials.dialled(),
        [
            ("tcp/10.0.0.1:7447".to_owned(), 0),
            ("tcp/10.0.0.2:7447".to_owned(), 50_000)
        ]
    );
    assert_eq!(dials.now_us(), 80_000, "reached at the look it came up at");
}

/// Each locator of a node is dialled for that node, its zid in the sixteen-byte form, so a link
/// another node answers at brings up no face. Turned red by a dial made for no node, as the
/// autoconnect's were, or for a zid read otherwise than the wire's.
#[test]
fn each_dial_is_made_for_the_node_that_answered() {
    let dials = Dials::new(vec![
        ("tcp/10.0.0.1:7447", None),
        ("tcp/10.0.0.2:7447", Some(0)),
    ]);
    assert!(connect(
        &dials,
        &hello(&["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]),
        Duration::from_millis(5),
        &going,
    ));
    let mut node = [0u8; 16];
    node[..4].copy_from_slice(&[0x5A; 4]);
    assert_eq!(*dials.nodes.borrow(), [Some(node), Some(node)]);
}

/// A dial the session refuses is passed over with no wait, and a node that comes up at its dial is
/// reached with no rest. Turned red by a wait after a refused dial.
#[test]
fn a_refused_dial_is_passed_over_at_once() {
    let dials = Dials::new(vec![("tcp/10.0.0.2:7447", Some(0))]);
    let reached = connect(
        &dials,
        &hello(&["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]),
        Duration::from_millis(50),
        &going,
    );
    assert!(reached);
    assert_eq!(
        dials.dialled(),
        [
            ("tcp/10.0.0.1:7447".to_owned(), 0),
            ("tcp/10.0.0.2:7447".to_owned(), 0)
        ]
    );
    assert_eq!(dials.now_us(), 0, "no rest");
}

/// The walk goes on past the locator the node is reached at to each one after it a link is wanted
/// at, one dial after the other ended, and answers the node reached though the last came to
/// nothing. The CONTROL is the same Hello in a session that wants no link beside the first. Turned
/// red by a walk that ends as the node is reached, or one that dials a locator no link is wanted at.
#[test]
fn a_walk_goes_on_to_each_locator_a_link_is_wanted_at() {
    let [one, two, three, four] = [
        "tcp/10.0.0.1:7447?prio=0-3",
        "tcp/10.0.0.2:7447?prio=0-3",
        "tcp/10.0.0.1:7448?prio=4-7",
        "tcp/10.0.0.1:7449?rel=0",
    ];
    let walked = |beside: Vec<&'static str>| {
        let mut dials = Dials::new(vec![
            (one, Some(20_000)),
            (two, Some(0)),
            (three, Some(10_000)),
            (four, None),
        ]);
        dials.beside = beside;
        let told = hello(&[one, two, three, four]);
        assert!(connect(&dials, &told, Duration::from_millis(50), &going));
        dials.dialled()
    };
    assert_eq!(walked(Vec::new()), [(one.to_owned(), 0)], "CONTROL");
    assert_eq!(
        walked(vec![three, four]),
        [
            (one.to_owned(), 0),
            (three.to_owned(), 20_000),
            (four.to_owned(), 30_000)
        ]
    );
}

/// A node the caller's policy refuses is not dialled and counts as none reached, though its
/// locator would bring it up at once. The CONTROL is the same Hello admitted, which is dialled and
/// reached. Turned red by a dial made before the policy is asked, or whatever it answers.
#[test]
fn a_node_the_policy_refuses_is_not_dialled() {
    let found = |admits: bool| {
        let dials = Dials::new(vec![("tcp/10.0.0.1:7447", Some(0))]);
        let reached = connect_admitted(
            &dials,
            &hello(&["tcp/10.0.0.1:7447"]),
            &|hello: &ScoutedHello| {
                assert_eq!(hello.zid.as_slice(), [0x5A; 4], "asked of the node found");
                admits
            },
            Duration::from_millis(50),
            &going,
        );
        (reached, dials.dialled().len())
    };
    assert_eq!(found(false), (false, 0), "refused: no dial, none reached");
    assert_eq!(found(true), (true, 1), "CONTROL: admitted");
}

/// A node the session reaches already is dialled no more, and a Hello with no locator is no dial
/// and no node reached. Turned red by a dial of a node the session holds.
#[test]
fn a_node_reached_or_named_nowhere_is_not_dialled() {
    let mut dials = Dials::new(vec![("tcp/10.0.0.1:7447", Some(0))]);
    dials.reached_before = true;
    assert!(connect(
        &dials,
        &hello(&["tcp/10.0.0.1:7447"]),
        Duration::from_millis(50),
        &going
    ));
    assert!(dials.dialled().is_empty(), "the node is held already");

    let dials = Dials::new(Vec::new());
    assert!(!connect(
        &dials,
        &hello(&[]),
        Duration::from_millis(50),
        &going
    ));
    assert!(dials.dialled().is_empty(), "no locator, no dial");
}

/// A stop ends the wait for a dial at the look that finds it, a rest of [`DIAL_LOOK_MS`] between
/// two looks, however long the open wait. Turned red by a wait that does not look at the stop.
#[test]
fn a_stop_ends_the_wait_for_a_dial_at_its_look() {
    let dials = Dials::new(vec![("tcp/10.0.0.1:7447", None)]);
    let looks = Cell::new(0usize);
    let stop = || {
        looks.set(looks.get() + 1);
        looks.get() >= 3
    };
    let reached = connect(
        &dials,
        &hello(&["tcp/10.0.0.1:7447"]),
        Duration::from_secs(3_600),
        &stop,
    );
    assert!(!reached);
    assert_eq!(looks.get(), 3);
    assert_eq!(dials.now_us(), 2 * u64::from(DIAL_LOOK_MS) * 1_000);
}
