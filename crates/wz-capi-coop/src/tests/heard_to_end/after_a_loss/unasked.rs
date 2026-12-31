// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A build without `lost-declarations-asked`: a key whose number the link lost stays lost while the link
//! stands, as in zenoh-pico.

use wz_session_core::network_message::NetworkMessage;

use super::by_a_number::{asked, by_number, dialled_a_silent, hears, passes, says, taken, NUMBER};
use super::*;

/// A value by a number the peer never said the key of is dropped, each time and whatever the session
/// does at a gap: the peer is asked for nothing, however long it goes on, its link stands, and the key
/// is heard once the peer says it. Turned red by an ask of a build that mends no loss
/// (`sn::LOST_DECLARATIONS_ARE_MENDED`).
#[test]
fn a_key_whose_number_was_lost_is_asked_for_by_no_one() {
    each_seed(|seed| {
        for gap in [
            ReliableGapReconnect::Off,
            ReliableGapReconnect::UntilDeclarationsSynced,
        ] {
            let what = format!("{gap:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (engine, peer) = dialled_a_silent(&sim, gap, WhatAmI::Peer);
            let heard = hears(&engine);
            sim.rest(&engine);
            for _ in 0..8 {
                says(&sim, &engine, &peer, by_number("push"));
                passes(&sim, &engine, ROUTER_LEASE_MS / 2);
            }
            assert_eq!(taken(&heard), [], "{what}");
            assert_eq!(asked(&peer, NUMBER), 0, "{what}");
            assert_eq!(engine.faces_up(), 1, "{what}");
            peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A session asked for the key of a number it told its peer none of does not say that it stands for
/// none, which is the answer of a build that mends, and its link stands. Turned red by an answer of a
/// build that mends no loss (`replay::answer_key`).
#[test]
fn an_ask_for_the_key_of_a_number_has_no_answer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, peer) = dialled_a_silent(&sim, ReliableGapReconnect::Off, WhatAmI::Peer);
        let before = peer.seen(|seen| seen.declaration_order.len());
        let ask = wz_session_core::interest_build::build_interest_in_key(9, NUMBER);
        let ask = NetworkMessage::Interest(ask.expect("an ask of a few bytes"));
        says(&sim, &engine, &peer, ask);
        let said = peer.seen(|seen| seen.declaration_order[before..].to_vec());
        assert!(
            !said.iter().any(|said| said.ends_with("keyexpr")),
            "{said:?} (seed {seed:#x})"
        );
        assert_eq!(engine.faces_up(), 1, "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}
