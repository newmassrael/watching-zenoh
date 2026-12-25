// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a library states on the wire as a session of it opens, held to its answers to the
//! conformance suite's PICS proforma.
//!
//! The answers are read from sources. Those whose item names the messages that state the value
//! (`stated_in`) are held here to the Init and the Open of a session each upper tester dials over a
//! stream, and to the Join of one it opens on a group. The others no message states: they are printed
//! as read from the source, which is all this test says of them. No upper tester configures a size
//! or a lease, so a value read from the configuration is the one taken when nothing is configured.
//!
//! The batch size of an Init is the one such value a link lowers, so it is held to be no more than
//! the answer, and what holds the number is the other library: each of wz's states, message by
//! message, what upstream's library of the same API states over a link of the same kind.

use std::io::ErrorKind;

use wz_conformance_suite::upper::{pics_of, UpperTester as Tester, UpperTesterFile};
use wz_conformance_suite::{configured_by_default, resolve, AnswerKind, PicsAnswer, Suite};
use wz_conformance_ut::executor::text;
use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode as Mode;
use wz_host_test_support::stall::until;
use wz_integration_tests::stated_on_the_wire::{read_batch, read_stream, Allowed, Stated};
use wz_integration_tests::two_libraries::lines_agree;
use wz_integration_tests::wire_tap::{tap_proxy, Side};

use super::upper_tester::{a_group, open, Node, UpperTester};

/// The item whose configured value the link a session is on may lower.
const LOWERED_BY_THE_LINK: &str = "T-BATCH-UNICAST";

/// What the library of `tester` states as it opens a session over a stream and one on a group.
fn stated_by(tester: &Tester) -> Stated {
    let mut upper = UpperTester::of(tester);
    let node = Node::listening("tcp");
    let port = node
        .at
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok());
    let (port, sent) = tap_proxy(port.expect("a locator that ends in a port"));
    let at = format!("tcp/127.0.0.1:{port}");
    upper.made(open(Mode::Client, Some(text(&at)), None));
    let mut stated = until("the Init and the Open", || {
        let sent = sent.lock().expect("the relay's recording");
        let of_dialer = sent.iter().filter(|(side, _)| *side == Side::FromDialer);
        let stream: Vec<u8> = of_dialer.flat_map(|(_, bytes)| bytes.clone()).collect();
        let stated = read_stream(&stream);
        let opened = stated.contains_key(&("T-LEASE", "Open"));
        opened.then_some(stated)
    });

    let (member, group) = a_group();
    upper.made(open(Mode::Peer, None, Some(text(&group))));
    let mut datagram = vec![0; usize::from(u16::MAX)];
    until("the Join", || match member.recv(&mut datagram) {
        Ok(len) => {
            read_batch(&datagram[..len], &mut stated);
            stated.contains_key(&("T-LEASE", "Join"))
        }
        Err(why) if why.kind() == ErrorKind::WouldBlock => false,
        Err(why) => panic!("the group is not read: {why}"),
    });
    upper.end();
    stated
}

/// What `answer`, the answer to `id` with its configured value resolved to `value`, lets a session
/// state.
fn allowed(id: &str, answer: &PicsAnswer, value: &str) -> Allowed {
    match answer {
        PicsAnswer::Configured(_) if id == LOWERED_BY_THE_LINK => {
            Allowed::AtMost(value.parse().expect("a size in digits"))
        }
        _ => Allowed::Exactly(value.to_owned()),
    }
}

/// Holds what each of wz's libraries stated to what upstream's library of the same API did, the one
/// whose upper tester answers as the same kinds.
fn wz_states_what_upstream_does(all: &[(&Tester, Stated)]) {
    let lines = |stated: &Stated| -> Vec<String> {
        let each = stated.iter();
        each.map(|((item, message), said)| format!("{item} | {message}: {said}"))
            .collect()
    };
    let (of_wz, upstream): (Vec<_>, Vec<_>) = all
        .iter()
        .partition(|(tester, _)| tester.implementation == "wz");
    for (wz, stated) in &of_wz {
        let same: Vec<_> = upstream
            .iter()
            .filter(|(other, _)| other.reads == wz.reads)
            .collect();
        let [(other, stated_there)] = same.as_slice() else {
            panic!("{} has {} originals", wz.id, same.len());
        };
        println!("{} beside {}", wz.id, other.id);
        let (here, there) = (lines(stated), lines(stated_there));
        let here: Vec<&str> = here.iter().map(String::as_str).collect();
        let there: Vec<&str> = there.iter().map(String::as_str).collect();
        lines_agree(&here, &there);
    }
    assert_eq!(of_wz.len(), 3, "wz's libraries");
}

/// Every library with answers states on the wire the values it answers with.
// wz-proves: none -- grades the PICS answers of every library, upstream's and wz's, against its own messages
#[test]
#[ignore = "builds every upper tester with answers, above upstream's libraries too; run by run-ci Layer C1cc"]
fn every_library_states_on_the_wire_what_its_pics_answers() {
    let suite = Suite::committed().expect("the suite");
    let defaults = configured_by_default().expect("the values upstream takes unconfigured");
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let mut apart = Vec::new();
    let mut all = Vec::new();
    for tester in &file.testers {
        let Some(answers) = pics_of(&suite, tester).expect("answers to the proforma") else {
            continue;
        };
        let values = resolve(&suite.pics, &answers, &defaults).expect("a value for each");
        let stated = stated_by(tester);
        let mut unasked = stated.clone();
        for item in &suite.pics.items {
            if item.answer != AnswerKind::Value {
                continue;
            }
            let id = item.id.as_str();
            let PicsAnswer::Value(value) = &values[id] else {
                panic!("{}: {id} has no value", tester.id);
            };
            let answer = allowed(id, &answers[id], value);
            if item.stated_in.is_empty() {
                println!("{} | {id} | {value} | read from the source", tester.id);
            }
            for message in &item.stated_in {
                let said = unasked.remove(&(id, message.as_str()));
                let said = said.as_deref().unwrap_or("nothing");
                let line = format!("{} | {id} | {answer} | {message}: {said}", tester.id);
                println!("{line}");
                if !answer.takes(said) {
                    apart.push(line);
                }
            }
        }
        assert!(unasked.is_empty(), "no item asks for: {unasked:?}");
        all.push((tester, stated));
    }
    assert_eq!(all.len(), 7, "the upper testers with answers");
    assert!(
        apart.is_empty(),
        "answered otherwise than stated:\n{}",
        apart.join("\n")
    );
    wz_states_what_upstream_does(&all);
}
