// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The window pumped by its one loop over a scripted host: what it sends, when it ends, what it
//! records and what it counts, with no socket and no clock but the script's.

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

use super::super::hello_list::HelloList;
use super::super::hello_wire;
use super::*;

use wz_codecs::wire_const;

/// A host of the test's: each drain hands on the next round of datagrams it was given, a wait
/// moves its clock on by one millisecond, and it has no socket once the rounds it was told to
/// last are read.
struct Script {
    send_ok: bool,
    sent: Vec<Vec<u8>>,
    rounds: VecDeque<Vec<Vec<u8>>>,
    now_us: u64,
    /// Whether a wait moves the clock.
    clock_runs: bool,
    /// How many drains it reads before its sockets are gone; `None` for never.
    gone_after: Option<usize>,
    drains: usize,
}

impl Script {
    fn new(rounds: Vec<Vec<Vec<u8>>>) -> Self {
        Self {
            send_ok: true,
            sent: Vec::new(),
            rounds: rounds.into(),
            now_us: 1_500,
            clock_runs: true,
            gone_after: None,
            drains: 0,
        }
    }
}

impl ScoutIo for Script {
    fn send(&mut self, scout: &[u8]) -> bool {
        self.sent.push(scout.to_vec());
        self.send_ok
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool {
        self.drains += 1;
        let round = self.rounds.pop_front().unwrap_or_default();
        for datagram in &round {
            let len = datagram.len().min(buffer.len());
            buffer[..len].copy_from_slice(&datagram[..len]);
            on_datagram(&buffer[..len]);
        }
        !round.is_empty()
    }

    fn gone(&self) -> bool {
        self.gone_after.is_some_and(|after| self.drains >= after)
    }

    fn wait(&mut self, _ms: u32) {
        if self.clock_runs {
            self.now_us += 1_000;
        }
    }

    fn now_us(&self) -> u64 {
        self.now_us
    }
}

fn params(timeout_ms: u64, exit_on_first: bool) -> ScoutParams {
    ScoutParams {
        what: 0x03,
        zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
        timeout_ms,
        exit_on_first,
    }
}

/// Run a window of `params` over `io`, recording in a list.
fn run(params: ScoutParams, io: &mut Script) -> (ScoutWindow, HelloList) {
    let mut window = ScoutWindow::new(params);
    let mut list = HelloList::new();
    window.run(io, &mut list, &mut [0u8; 256]);
    (window, list)
}

fn zids(list: &HelloList) -> Vec<u8> {
    list.hellos().iter().map(|hello| hello.zid[0]).collect()
}

/// A window ends its budget after its Scout was sent, and no millisecond before, and says when.
/// Turned red by an end counted from another time than the send's, or one its tick does not keep.
#[test]
fn a_window_ends_its_budget_after_its_scout_was_sent() {
    let mut window = ScoutWindow::new(params(1_000, false));
    assert!(window.open().is_some(), "CONTROL: the Scout it opens with");
    window.sent(7, true);
    assert_eq!(window.ends_ms(), 1_007);
    window.tick(1_006);
    assert!(!window.resolved(), "a millisecond is left");
    window.tick(1_007);
    assert!(window.resolved());
}

/// The Scout states `what`, the protocol's version and the asker's zid with its length, and one
/// naming no asker carries no zid. Turned red by a Scout encoded from other parameters than the
/// window's.
#[test]
fn the_scout_states_what_and_the_asker() {
    let scout = ScoutWindow::new(params(1_000, false))
        .open()
        .expect("a window opens with a Scout");
    let cbyte = 0x03 | 0x08 | ((4 - 1) << 4);
    assert_eq!(
        scout.as_slice(),
        [
            wire_const::S_MID_SCOUT,
            wire_const::PROTOCOL_VERSION,
            cbyte,
            0xAA,
            0xBB,
            0xCC,
            0xDD
        ]
    );
    let nobody = ScoutWindow::new(ScoutParams {
        zid: None,
        ..params(1_000, false)
    })
    .open()
    .expect("a window opens with a Scout");
    assert_eq!(
        nobody.as_slice(),
        [wire_const::S_MID_SCOUT, wire_const::PROTOCOL_VERSION, 0x03]
    );
    // The longest zid fills the datagram to its last byte, which the frame's length counts.
    let longest = ScoutWindow::new(ScoutParams {
        zid: Some([0x5A; 16].into()),
        ..params(1_000, false)
    })
    .open()
    .expect("a window opens with a Scout");
    let mut expected = vec![
        wire_const::S_MID_SCOUT,
        wire_const::PROTOCOL_VERSION,
        0x03 | 0x08 | ((16 - 1) << 4),
    ];
    expected.extend_from_slice(&[0x5A; 16]);
    assert_eq!(longest.as_slice(), expected.as_slice());
    assert_eq!(longest.as_slice().len(), super::super::SCOUT_DATAGRAM_BYTES);
}

/// A survey sends one Scout, records every answer in arrival order and stays open for its whole
/// budget, counted from its start read rounded up to the millisecond: started at 1.5 ms on a
/// budget of 10 ms, it ends at the first tick of 12 ms. Turned red by a start read rounded down,
/// which ends it at 11 ms, or by a survey that ends at its first answer.
#[test]
fn a_survey_records_every_answer_for_its_whole_budget() {
    let mut io = Script::new(vec![vec![
        hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]),
        hello_wire(1, &[0x22], &["tcp/10.0.0.2:7447", "udp/10.0.0.2:7447"]),
    ]]);
    let (window, list) = run(params(10, false), &mut io);
    assert!(window.resolved());
    assert_eq!(zids(&list), [0x11, 0x22]);
    assert_eq!(
        list.hellos()[1].locators,
        ["tcp/10.0.0.2:7447", "udp/10.0.0.2:7447"]
    );
    assert_eq!(list.discovered_locator(), Some("tcp/10.0.0.1:7447"));
    assert_eq!(io.sent.len(), 1, "one Scout for the window");
    assert_eq!(
        io.now_us, 12_500,
        "the window ended at its budget from a start rounded up"
    );
    let trace = window.trace();
    assert_eq!(
        (
            trace.scout_emit,
            trace.record_hello,
            trace.scout_timeout,
            trace.tx_failed
        ),
        (1, 2, 1, 0)
    );
    let kept: Vec<u8> = list
        .into_hellos()
        .iter()
        .map(|hello| hello.zid[0])
        .collect();
    assert_eq!(kept, [0x11, 0x22], "the record hands over what it holds");
}

/// A lookup ends at its first Hello: the next one, read in the same round after the window ended,
/// is neither recorded nor counted. Turned red by a window that takes a datagram after it
/// resolved, or a lookup that does not end at its first answer.
#[test]
fn a_lookup_ends_at_its_first_answer() {
    let mut io = Script::new(vec![vec![
        hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]),
        hello_wire(0, &[0x22], &["tcp/10.0.0.2:7447"]),
    ]]);
    let (window, list) = run(params(5_000, true), &mut io);
    assert!(window.resolved());
    assert_eq!(zids(&list), [0x11]);
    assert_eq!(window.ignored_counts().total(), 0);
    assert_eq!(io.drains, 1, "the window ended in its first round of reads");
}

/// A Scout that leaves by no socket ends the window at once, with no read and nothing recorded.
/// Turned red by a window that waits for its budget after a failed send.
#[test]
fn a_failed_send_ends_the_window_at_once() {
    let mut io = Script::new(vec![vec![hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"])]]);
    io.send_ok = false;
    let (window, list) = run(params(5_000, false), &mut io);
    assert!(window.resolved());
    assert_eq!(window.trace().tx_failed, 1);
    assert_eq!(io.drains, 0);
    assert!(list.hellos().is_empty());
}

/// A host with no socket has no window: no Scout is encoded or sent. Turned red by a window that
/// opens with nothing to send it by.
#[test]
fn a_host_with_no_socket_has_no_window() {
    let mut io = Script::new(Vec::new());
    io.gone_after = Some(0);
    let (window, _list) = run(params(5_000, false), &mut io);
    assert!(io.sent.is_empty());
    assert_eq!(window.trace().scout_emit, 0);
}

/// A window whose last socket is let go of ends with what it read, on a clock that never moves, so
/// a window that went on to its budget would never end. Turned red by a loop that does not read
/// `gone`.
#[test]
fn a_window_whose_sockets_are_gone_ends_with_what_it_has() {
    let mut io = Script::new(vec![vec![hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"])]]);
    io.clock_runs = false;
    io.gone_after = Some(1);
    let (window, list) = run(params(5_000, false), &mut io);
    assert_eq!(
        window.state(),
        ScoutingState::AwaitingHello,
        "ended by the host, not the machine"
    );
    assert_eq!(zids(&list), [0x11]);
}

/// What is no answer is counted, once each, and the window goes on: its own Scout looped back, a
/// Hello that does not decode, and, for a lookup, a Hello with no address, which a survey records.
/// Turned red by a datagram that is neither recorded nor counted, or counted twice.
#[test]
fn what_is_no_answer_is_counted_and_the_window_goes_on() {
    let own = ScoutWindow::new(params(1, true))
        .open()
        .expect("a window opens with a Scout")
        .to_vec();
    let locatorless = hello_wire(0, &[0x33], &[]);
    let mut io = Script::new(vec![vec![
        own,
        vec![wire_const::S_MID_HELLO, 0x09],
        locatorless.clone(),
        hello_wire(0, &[0x44], &["tcp/10.0.0.4:7447"]),
    ]]);
    let (window, list) = run(params(5_000, true), &mut io);
    assert_eq!(zids(&list), [0x44]);
    assert_eq!(window.ignored_counts().total(), 3);
    #[cfg(feature = "scout-rx-verdicts")]
    {
        let counts = window.ignored_counts();
        assert_eq!(
            (
                counts.self_echo,
                counts.undecodable,
                counts.locatorless_hello
            ),
            (1, 1, 1)
        );
        assert_eq!(
            list.ignored(),
            [
                ScoutRxIgnored::SelfEcho,
                ScoutRxIgnored::Undecodable,
                ScoutRxIgnored::LocatorlessHello
            ]
        );
    }

    let mut survey = Script::new(vec![vec![locatorless]]);
    let (window, list) = run(params(3, false), &mut survey);
    assert_eq!(
        zids(&list),
        [0x33],
        "a survey records a peer with no address"
    );
    assert_eq!(list.discovered_locator(), None, "and it is no dial target");
    assert_eq!(window.ignored_counts().total(), 0);
}

/// A datagram longer than the buffer it was read into is no answer, counted once whatever it names,
/// and the window goes on to the next. Turned red by a cut Hello left uncounted, or one that ends a
/// lookup.
#[test]
fn a_datagram_read_cut_short_is_counted_and_the_window_goes_on() {
    let hello = hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]);
    let mut window = ScoutWindow::new(params(1_000, true));
    let _ = window.open();
    window.sent(0, true);
    window.cut(&hello[..hello.len() - 4]);
    window.cut(&[wire_const::S_MID_SCOUT; 8]);
    assert_eq!(window.ignored_counts().total(), 2);
    assert!(!window.resolved(), "a cut Hello ends no lookup");
    let mut list = HelloList::new();
    window.datagram(&mut list, &hello);
    assert!(window.resolved() && zids(&list) == [0x11], "CONTROL");
}

/// A window told to read no verdict (its session's `scout-rx-verdicts` policy off) counts what is
/// no answer in one count, as zenoh-pico names one error, and hands its record no verdict; the
/// total is the same. Turned red by a window that classifies a datagram whatever it was told.
#[cfg(feature = "scout-rx-verdicts")]
#[test]
fn a_window_told_to_read_no_verdict_counts_what_is_no_answer_in_one_count() {
    let own = ScoutWindow::new(params(1, true))
        .open()
        .expect("a window opens with a Scout")
        .to_vec();
    let mut io = Script::new(vec![vec![
        own,
        vec![wire_const::S_MID_HELLO, 0x09],
        hello_wire(0, &[0x44], &["tcp/10.0.0.4:7447"]),
    ]]);
    let mut window = ScoutWindow::new(params(5_000, true));
    window.read_verdicts(false);
    let mut list = HelloList::new();
    window.run(&mut io, &mut list, &mut [0u8; 256]);
    assert_eq!(zids(&list), [0x44]);
    let counts = window.ignored_counts();
    assert_eq!(counts.total(), 2);
    assert_eq!((counts.self_echo, counts.undecodable), (0, 0));
    assert!(list.ignored().is_empty(), "no verdict reaches the record");
}

/// A Hello the machine takes is committed to the record in the call that hands it over, and one
/// handed to a window that is not waiting for one is staged and not committed. Turned red by a
/// commit that does not follow the machine's action.
#[test]
fn a_hello_is_recorded_only_when_the_machine_takes_it() {
    let hello = hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]);
    let mut window = ScoutWindow::new(params(1_000, false));
    let mut list = HelloList::new();
    window.datagram(&mut list, &hello);
    assert!(
        list.hellos().is_empty(),
        "a window not yet open takes nothing"
    );
    assert!(window.open().is_some());
    window.sent(0, true);
    window.datagram(&mut list, &hello);
    assert_eq!(zids(&list), [0x11]);
    window.tick(999);
    assert!(!window.resolved(), "CONTROL: open inside its budget");
    window.tick(1_000);
    assert!(window.resolved());
    window.datagram(&mut list, &hello);
    assert_eq!(zids(&list), [0x11], "a window that ended takes nothing");
}
