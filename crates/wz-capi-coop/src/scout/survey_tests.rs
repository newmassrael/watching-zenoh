// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A survey over a host the test scripts: the script's clock moves only when the survey waits for
//! a datagram or rests between windows, so when each Scout leaves, each rest, each Hello lent and
//! the survey's end are read off the script's clock, with no socket, no thread and no wall clock.

use core::cell::Cell;
use core::net::{IpAddr, Ipv4Addr};

use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};

use super::*;

/// The roles the scripted surveys ask for: routers and peers.
const WHAT: u8 = 0x03;

/// A host whose clock moves only by the survey's own waits and rests.
struct Script {
    now_us: u64,
    /// Whether it has sockets to ask on: a host with none is gone, and its survey only rests.
    sockets: bool,
    /// Whether a Scout it is asked to send leaves.
    sends: bool,
    /// When each Scout was asked of it, on its clock.
    scouts: Vec<u64>,
    /// Each rest it was asked for, in milliseconds.
    rests: Vec<u32>,
    /// The datagrams that arrive, each at an instant of its clock, handed once.
    arriving: Vec<(u64, Vec<u8>)>,
    /// The instant of its clock each datagram was handed to the survey.
    handed: Vec<u64>,
}

impl Script {
    fn new(sockets: bool) -> Self {
        Self {
            now_us: 0,
            sockets,
            sends: true,
            scouts: Vec::new(),
            rests: Vec::new(),
            arriving: Vec::new(),
            handed: Vec::new(),
        }
    }
}

impl ScoutIo for Script {
    fn send(&mut self, _scout: &[u8]) -> bool {
        self.scouts.push(self.now_us);
        self.sends
    }

    fn drain(&mut self, _buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool {
        let now = self.now_us;
        let (due, later): (Vec<_>, Vec<_>) =
            self.arriving.drain(..).partition(|(at, _)| *at <= now);
        self.arriving = later;
        for (_, datagram) in &due {
            self.handed.push(now);
            on_datagram(datagram);
        }
        !due.is_empty()
    }

    fn gone(&self) -> bool {
        !self.sockets
    }

    fn wait(&mut self, ms: u32) {
        self.now_us += u64::from(ms) * 1_000;
    }

    fn now_us(&self) -> u64 {
        self.now_us
    }
}

impl SurveyIo for Script {
    fn rest(&mut self, ms: u32) {
        self.rests.push(ms);
        self.now_us += u64::from(ms) * 1_000;
    }
}

/// A survey of the roles [`WHAT`] names for `budget_ms`.
fn ask(budget_ms: u64) -> ScoutAsk {
    ScoutAsk {
        group: IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)),
        port: 7446,
        what: WHAT,
        zid: None,
        budget_ms,
        on_group: false,
        rx_verdicts: false,
        chains: ScoutingExtRule::Refuse,
        chain_rules: ChainRules::PICO,
        wildcard: false,
        multicast_interfaces: false,
    }
}

/// A Hello datagram of `whatami` naming `zid` and one locator, as the wire spells it.
fn hello(whatami: u8, zid: u8) -> Vec<u8> {
    const S_MID_HELLO: u8 = 0x02;
    const L_FLAG: u8 = 0x20;
    let locator = b"tcp/10.0.0.2:7447";
    let mut bytes = vec![S_MID_HELLO | L_FLAG, 0x09, (whatami & 0x03) | (3 << 4)];
    bytes.extend_from_slice(&[zid; 4]);
    bytes.push(1);
    bytes.push(u8::try_from(locator.len()).expect("a short locator"));
    bytes.extend_from_slice(locator);
    bytes
}

/// A survey asks at the start of each window, each window twice the last, and ends at its budget,
/// every instant read off its host's clock: Scouts at 0, one period and three periods in, and the
/// end at the budget, the clock moved by the windows' own waits alone. Turned red by a survey whose
/// windows or end are timed by any clock but its host's.
#[test]
fn a_survey_times_its_windows_and_its_end_on_its_hosts_clock() {
    let period_us = SCOUT_INITIAL_PERIOD_MS * 1_000;
    let budget_ms = 3 * SCOUT_INITIAL_PERIOD_MS + 500;
    let mut script = Script::new(true);
    let mut lent = 0usize;
    survey_over(&mut script, ask(budget_ms), &mut [0u8; 64], |_| {
        lent += 1;
        true
    });
    assert_eq!(script.scouts, [0, period_us, 3 * period_us]);
    assert_eq!(
        script.now_us,
        budget_ms * 1_000,
        "the survey ends at its budget"
    );
    assert!(
        script.rests.is_empty(),
        "a window that ran its period owes no rest"
    );
    assert_eq!(lent, 0, "nobody answered");
}

/// A survey whose Scout cannot be sent rests on its host until its period ends before it asks
/// again, and one with no socket rests out its whole budget, each rest its host's. Turned red by a
/// rest made other than through the host: the script's clock would not move.
#[test]
fn a_survey_rests_between_windows_on_its_host() {
    let budget_ms = 3 * SCOUT_INITIAL_PERIOD_MS + 500;
    let initial = u32::try_from(SCOUT_INITIAL_PERIOD_MS).expect("a period in milliseconds");

    let mut refused = Script::new(true);
    refused.sends = false;
    survey_over(&mut refused, ask(budget_ms), &mut [0u8; 64], |_| true);
    assert_eq!(
        refused.scouts,
        [
            0,
            SCOUT_INITIAL_PERIOD_MS * 1_000,
            3 * SCOUT_INITIAL_PERIOD_MS * 1_000
        ],
        "the next Scout waits for the end of its period"
    );
    assert_eq!(refused.rests, [initial, 2 * initial, 500]);
    assert_eq!(refused.now_us, budget_ms * 1_000);

    let mut none = Script::new(false);
    survey_over(&mut none, ask(budget_ms), &mut [0u8; 64], |_| true);
    assert!(none.scouts.is_empty(), "no socket, no Scout");
    assert_eq!(none.rests, [initial, 2 * initial, 500]);
    assert_eq!(none.now_us, budget_ms * 1_000, "the budget rested out");
}

/// A survey for a session's life rests no longer than [`STOP_LOOK_MS`] at a time between windows,
/// and ends at the look that finds it stopped. Turned red by a rest past the look, or a rest that
/// does not look.
#[test]
fn a_survey_for_a_sessions_life_rests_no_longer_than_its_look() {
    let mut script = Script::new(false);
    let looks = Cell::new(0usize);
    let stop = || {
        looks.set(looks.get() + 1);
        looks.get() >= 4
    };
    survey_over_until::<true, _>(&mut script, ask(u64::MAX), &mut [0u8; 64], |_| true, &stop);
    assert_eq!(
        script.rests,
        [STOP_LOOK_MS, STOP_LOOK_MS],
        "a rest of a look at a time, none once a look found it stopped"
    );
    assert_eq!(script.now_us, 2 * u64::from(STOP_LOOK_MS) * 1_000);
}

/// A survey whose hand-off declines a Hello lends none after it, not even one its host handed in the
/// same round of reads, and ends there and then, its window's time and its budget left unspent.
/// Turned red by a record that goes on lending after the decline, or a window that waits on.
#[test]
fn a_survey_lends_nothing_after_its_hand_off_declines() {
    let mut script = Script::new(true);
    script.arriving = vec![(300_000, hello(1, 0x22)), (300_000, hello(1, 0x44))];
    let mut lent = Vec::new();
    survey_over(
        &mut script,
        ask(3 * SCOUT_INITIAL_PERIOD_MS),
        &mut [0u8; 256],
        |hello| {
            lent.push(hello.zid.as_slice()[0]);
            false
        },
    );
    assert_eq!(script.handed, [300_000; 2], "CONTROL: both were read");
    assert_eq!(lent, [0x22]);
    assert_eq!(script.scouts, [0], "no Scout after the decline");
    assert_eq!(script.now_us, 300_000, "the survey ended at the decline");
}

/// The survey reads each datagram at the instant of its host's clock it arrives, inside the window,
/// and lends a Hello of a role it asks for while the window is still open; one of a role it does
/// not ask for is not lent. Turned red by a window that reads its datagrams by another clock, or
/// lends a role it was not asked for.
#[test]
fn a_survey_reads_each_hello_when_its_host_hands_it() {
    let mut script = Script::new(true);
    script.arriving = vec![(300_000, hello(1, 0x22)), (400_000, hello(2, 0x33))];
    let mut lent = Vec::new();
    survey_over(
        &mut script,
        ask(SCOUT_INITIAL_PERIOD_MS),
        &mut [0u8; 256],
        |hello| {
            lent.push(hello.zid.as_slice()[0]);
            true
        },
    );
    assert_eq!(script.handed, [300_000, 400_000], "read as each arrives");
    assert_eq!(
        lent,
        [0x22],
        "the peer is lent, the client it was not asked for is not"
    );
    assert_eq!(script.scouts, [0], "one window, one Scout");
    assert_eq!(script.now_us, SCOUT_INITIAL_PERIOD_MS * 1_000);
}
