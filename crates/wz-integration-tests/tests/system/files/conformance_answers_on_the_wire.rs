// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a library states on the wire as a session of it opens, and the longest message it rejoins,
//! held to its answers to the conformance suite's PICS proforma.
//!
//! The answers are read from sources. Those whose item names the messages that state the value
//! (`stated_in`) are held here to the Init and the Open of a session each upper tester dials over a
//! stream, and to the Join of one it opens on a group. These sessions are opened with no size and no
//! lease, so a value read from the configuration is the one taken when nothing is configured. A value
//! no message states and nothing shows of a library is printed as read from the source, which is all
//! that is said of it here.
//!
//! The batch size of an Init is the one such value a link lowers, so it is held to be no more than
//! the answer, and what holds the number is the other library: each of wz's states, message by
//! message, what upstream's library of the same API states over a link of the same kind.
//!
//! The one item something else shows of every library (`shown_by`) is the longest message it rejoins
//! from fragments, T-FRAG-MAX: a message of that length is delivered and one a byte longer is not. A
//! library that is configured with the limit is told a short one as its session opens, since the one
//! it takes unconfigured is past any payload the test management protocol carries; a library whose
//! build fixes the limit is held to its answer. Both lengths are read off the fragments the node
//! sent.

use std::io::ErrorKind;

use wz_conformance_suite::upper::{pics_of, UpperTester as Tester, UpperTesterFile};
use wz_conformance_suite::{configured_by_default, resolve, AnswerKind, PicsAnswer, Suite};
use wz_conformance_ut::executor::text;
use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode as Mode;
use wz_host_test_support::stall::until;
use wz_integration_tests::sent_in_fragments::lengths_of;
use wz_integration_tests::stated_on_the_wire::{read_batch, read_stream, Allowed, Stated};
use wz_integration_tests::two_libraries::lines_agree;
use wz_integration_tests::wire_tap::{tap_proxy, Recording, Side};
use zenoh::qos::CongestionControl;
use zenoh::Wait;

use super::upper_tester::{a_group, open, open_rejoining, subscriber_of, Node, UpperTester};

/// The item whose configured value the link a session is on may lower.
const LOWERED_BY_THE_LINK: &str = "T-BATCH-UNICAST";

/// The item that asks for the longest message rejoined from fragments.
const REJOINED: &str = "T-FRAG-MAX";

/// The limit a library that is configured with one is told: under every payload bound of the test
/// management protocol, over [`BATCH`].
const TOLD: usize = 2000;

/// The batch of the node that sends the messages, so that it sends each in fragments.
const BATCH: u16 = 512;

/// A relay in front of `node`: the locator to dial, and what each side sent.
fn tapped(node: &Node) -> (String, Recording) {
    let port = node
        .at
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok());
    let (port, sent) = tap_proxy(port.expect("a locator that ends in a port"));
    (format!("tcp/127.0.0.1:{port}"), sent)
}

/// The bytes `side` has sent.
fn stream_of(sent: &Recording, side: Side) -> Vec<u8> {
    let sent = sent.lock().expect("the relay's recording");
    let of_side = sent.iter().filter(|(of, _)| *of == side);
    of_side.flat_map(|(_, bytes)| bytes.clone()).collect()
}

/// What the library of `tester` states as it opens a session over a stream and one on a group.
fn stated_by(tester: &Tester) -> Stated {
    let mut upper = UpperTester::of(tester);
    let node = Node::listening("tcp");
    let (at, sent) = tapped(&node);
    upper.made(open(Mode::Client, Some(text(&at)), None));
    let mut stated = until("the Init and the Open", || {
        let stated = read_stream(&stream_of(&sent, Side::FromDialer));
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

/// Which of three messages the library of `tester` rejoined, whose limit `limit` is, told as its
/// session opens where `told`: one as long as the limit, one a byte longer, and one as long as the
/// limit again, which shows that the second was lost and not late. Each by the length its fragments
/// had, and whether it was delivered.
fn rejoined_by(tester: &Tester, limit: usize, told: bool) -> Vec<(usize, bool)> {
    let mut upper = UpperTester::of(tester);
    let node = Node::of_batches("tcp", BATCH);
    let (at, sent) = tapped(&node);
    let session = upper.made(match told {
        true => open_rejoining(&at, limit as u64),
        false => open(Mode::Client, Some(text(&at)), None),
    });
    let subscriber = upper.made(subscriber_of(session, "node/fragments", None));
    upper.settled(session);
    let put = |fill: u8, payload: usize| {
        let put = node.session.put("node/fragments", vec![fill; payload]);
        let put = put.congestion_control(CongestionControl::Block);
        put.wait().expect("a put of the node");
    };

    // What a message has beside its payload, whose length every payload here is written in as many
    // bytes as.
    let payload = 2 * usize::from(BATCH);
    put(0, payload);
    assert_eq!(upper.sample(subscriber).payload.as_slice().len(), payload);
    let [length] = lengths_of(&stream_of(&sent, Side::FromListener))[..] else {
        panic!("one message is sent in fragments");
    };
    let fits = limit - (length - payload);

    let sizes = [fits, fits + 1, fits];
    (1..).zip(sizes).for_each(|(fill, size)| put(fill, size));
    let mut delivered = Vec::new();
    while delivered.last() != Some(&3) {
        let sample = upper.sample(subscriber);
        let carried = sample.payload.as_slice();
        let fill = carried[0];
        assert_eq!(carried, vec![fill; sizes[usize::from(fill) - 1]]);
        delivered.push(fill);
    }
    upper.end();
    // The relay records what it carries before it carries it.
    let lengths = lengths_of(&stream_of(&sent, Side::FromListener));
    let sent = (1..).zip(lengths[1..].iter().copied());
    sent.map(|(fill, length)| (length, delivered.contains(&fill)))
        .collect()
}

/// Holds what was seen of each of wz's libraries to what was seen of upstream's library of the same
/// API, the one whose upper tester answers as the same kinds.
fn wz_does_as_upstream(all: &[(&Tester, Vec<String>)]) {
    let (of_wz, upstream): (Vec<_>, Vec<_>) = all
        .iter()
        .partition(|(tester, _)| tester.implementation == "wz");
    for (wz, seen) in &of_wz {
        let same: Vec<_> = upstream
            .iter()
            .filter(|(other, _)| other.reads == wz.reads)
            .collect();
        let [(other, seen_there)] = same.as_slice() else {
            panic!("{} has {} originals", wz.id, same.len());
        };
        println!("{} beside {}", wz.id, other.id);
        let here: Vec<&str> = seen.iter().map(String::as_str).collect();
        let there: Vec<&str> = seen_there.iter().map(String::as_str).collect();
        lines_agree(&here, &there);
    }
    assert_eq!(of_wz.len(), 3, "wz's libraries");
}

/// Every library with answers states on the wire the values it answers with.
// wz-proves: none -- grades the PICS answers of every library, upstream's and wz's, against its own messages
#[test]
#[ignore = "builds every upper tester with answers, above upstream's libraries too; run by run-ci Layer C1ut"]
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
            let shown = item.shown_by.is_some()
                && item
                    .shown_of
                    .as_ref()
                    .is_none_or(|one| *one == tester.implementation);
            if item.stated_in.is_empty() && !shown {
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
        let lines = stated.iter();
        let lines = lines.map(|((item, message), said)| format!("{item} | {message}: {said}"));
        all.push((tester, lines.collect()));
    }
    assert_eq!(all.len(), 7, "the upper testers with answers");
    assert!(
        apart.is_empty(),
        "answered otherwise than stated:\n{}",
        apart.join("\n")
    );
    wz_does_as_upstream(&all);
}

/// Every library with answers rejoins a message as long as its limit and loses one a byte longer.
// wz-proves: none -- grades the PICS answers of every library, upstream's and wz's, against what each delivers
#[test]
#[ignore = "builds every upper tester with answers, above upstream's libraries too; run by run-ci Layer C1ut"]
fn every_library_rejoins_a_message_as_long_as_its_limit_and_no_longer() {
    let suite = Suite::committed().expect("the suite");
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let shown = suite.pics.items.iter();
    let shown = shown.filter(|item| item.shown_by.is_some() && item.shown_of.is_none());
    let shown: Vec<&str> = shown.map(|item| item.id.as_str()).collect();
    assert_eq!(
        shown,
        [REJOINED],
        "the items something shows of every library"
    );
    let mut all = Vec::new();
    let mut apart = Vec::new();
    for tester in &file.testers {
        let Some(answers) = pics_of(&suite, tester).expect("answers to the proforma") else {
            continue;
        };
        let (limit, told) = match &answers[REJOINED] {
            PicsAnswer::Configured(_) => (TOLD, true),
            PicsAnswer::Value(value) => (value.parse().expect("a length in digits"), false),
            other => panic!("{}: {REJOINED} is answered {other:?}", tester.id),
        };
        let whose = if told { "told" } else { "of its build" };
        let line = |(length, delivered): (usize, bool)| {
            let ended = if delivered { "delivered" } else { "lost" };
            format!("{REJOINED} | {limit}, {whose} | {length}: {ended}")
        };
        let owed = [(limit, true), (limit + 1, false), (limit, true)].map(line);
        let seen: Vec<String> = rejoined_by(tester, limit, told)
            .into_iter()
            .map(line)
            .collect();
        for line in &seen {
            println!("{} | {line}", tester.id);
        }
        if seen != owed {
            apart.push(format!("{}: {seen:?}, not {owed:?}", tester.id));
        }
        all.push((tester, seen));
    }
    assert_eq!(all.len(), 7, "the upper testers with answers");
    assert!(
        apart.is_empty(),
        "rejoined otherwise:\n{}",
        apart.join("\n")
    );
    wz_does_as_upstream(&all);
}
