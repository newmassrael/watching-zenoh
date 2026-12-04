// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The scouting window driven through whole windows, one after another, as a host pumps it: each
//! window is opened, answered by one Hello and closed by its timeout. The rounds run in one
//! function that is never inlined, so a profiler can charge the window's work to it and divide by
//! the rounds.

use alloc::string::String;
use alloc::vec;

use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

use super::hello_list::HelloList;
use super::window::ScoutWindow;
use super::{ScoutParams, SCOUTING_TIMEOUT_DEFAULT_MS, SCOUTING_WHAT_DEFAULT};
use crate::scout_responder::{hello_datagram, ResponderIdentity};
use crate::scouting::ScoutingState;

/// How many windows the machine is driven through.
const ROUNDS: u32 = 100;

/// The locator the answering peer advertises.
const PEER_LOCATOR: &str = "tcp/192.0.2.7:7447";

/// `rounds` windows on `window`, each opened, answered by `hello` and closed by its timeout,
/// recorded in `hellos`: the machine's state asserted after every event it takes and the
/// actions' counts after every window.
#[inline(never)]
fn scout_rounds(window: &mut ScoutWindow, hellos: &mut HelloList, hello: &[u8], rounds: u32) {
    let budget_ms = window.params().timeout_ms;
    let mut now_ms = 0;
    for round in 1..=rounds {
        let scout = window.open();
        assert_eq!(
            window.state(),
            ScoutingState::Sending,
            "round {round}: the window opens"
        );
        assert_eq!(
            scout.and_then(|frame| frame.first().map(|h| h & 0x1f)),
            Some(wire_const::S_MID_SCOUT),
            "round {round}: the window stages a Scout"
        );
        window.sent(now_ms, true);
        assert_eq!(
            window.state(),
            ScoutingState::AwaitingHello,
            "round {round}: the Scout went out"
        );
        window.datagram(hellos, hello);
        assert_eq!(
            window.state(),
            ScoutingState::AwaitingHello,
            "round {round}: a survey window stays open past its Hello"
        );
        now_ms += budget_ms;
        window.tick(now_ms);
        assert_eq!(
            window.state(),
            ScoutingState::Idle,
            "round {round}: the timeout closes the window"
        );
        let trace = window.trace();
        assert_eq!(
            (
                trace.scout_emit,
                trace.record_hello,
                trace.scout_timeout,
                trace.tx_failed
            ),
            (round, round, round, 0),
            "round {round}: one Scout, one Hello and one timeout a window"
        );
    }
}

/// A hundred survey windows on one window value, each opened, answered by one Hello and closed by
/// its timeout: every window ends in `Idle`, and the record holds the peer's Hello once a window.
/// Turned red by a machine that leaves `AwaitingHello` on a survey window's Hello, that does not
/// close a window on its timeout, or that does not reopen from `Idle`.
#[test]
fn a_hundred_windows_each_take_one_hello_and_close_on_their_timeout() {
    let mut window = ScoutWindow::new(ScoutParams {
        what: SCOUTING_WHAT_DEFAULT,
        zid: None,
        timeout_ms: SCOUTING_TIMEOUT_DEFAULT_MS,
        exit_on_first: false,
    });
    let mut hellos = HelloList::new();
    let peer = ResponderIdentity::try_new(
        WhatAmI::Router,
        vec![0x5A, 0x01],
        vec![String::from(PEER_LOCATOR)],
    )
    .expect("a zid a Hello holds");
    let hello = hello_datagram(&peer).expect("the peer's Hello encodes");

    scout_rounds(&mut window, &mut hellos, &hello, ROUNDS);

    assert_eq!(hellos.hellos().len(), ROUNDS as usize);
    assert!(hellos.hellos().iter().all(|h| h.locators == [PEER_LOCATOR]));
    assert_eq!(hellos.discovered_locator(), Some(PEER_LOCATOR));
}
