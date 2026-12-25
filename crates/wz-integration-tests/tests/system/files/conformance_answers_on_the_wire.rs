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

use std::collections::BTreeMap;
use std::io::ErrorKind;

use wz_conformance_suite::upper::{pics_of, UpperTester as Tester, UpperTesterFile};
use wz_conformance_suite::{configured_by_default, resolve, AnswerKind, PicsAnswer, Suite};
use wz_conformance_ut::executor::text;
use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode as Mode;
use wz_host_test_support::stall::until;
use wz_integration_tests::stated_on_the_wire::{read_batch, read_stream, Stated};
use wz_integration_tests::wire_tap::{tap_proxy, Side};

use super::upper_tester::{a_group, open, Node, UpperTester};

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

/// Every library with answers states on the wire the values it answers with.
// wz-proves: none -- grades the PICS answers of every library, upstream's and wz's, against its own messages
#[test]
#[ignore = "builds every upper tester with answers, above upstream's libraries too; run by run-ci Layer C1cc"]
fn every_library_states_on_the_wire_what_its_pics_answers() {
    let suite = Suite::committed().expect("the suite");
    let defaults = configured_by_default().expect("the values upstream takes unconfigured");
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let mut apart = Vec::new();
    let mut held = 0;
    for tester in &file.testers {
        let Some(answers) = pics_of(&suite, tester).expect("answers to the proforma") else {
            continue;
        };
        let answers = resolve(&suite.pics, &answers, &defaults).expect("a value for each");
        let mut stated: BTreeMap<_, _> = stated_by(tester);
        for item in &suite.pics.items {
            if item.answer != AnswerKind::Value {
                continue;
            }
            let id = item.id.as_str();
            let PicsAnswer::Value(answer) = &answers[id] else {
                panic!("{}: {id} has no value", tester.id);
            };
            if item.stated_in.is_empty() {
                println!("{} | {id} | {answer} | read from the source", tester.id);
            }
            for message in &item.stated_in {
                let said = stated.remove(&(id, message.as_str()));
                let said = said.as_deref().unwrap_or("nothing");
                let line = format!("{} | {id} | {answer} | {message}: {said}", tester.id);
                println!("{line}");
                if said != answer {
                    apart.push(line);
                }
            }
        }
        assert!(stated.is_empty(), "no item names a message of: {stated:?}");
        held += 1;
    }
    assert_eq!(held, 7, "the upper testers with answers");
    assert!(
        apart.is_empty(),
        "answered otherwise than stated:\n{}",
        apart.join("\n")
    );
}
