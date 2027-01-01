// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use super::*;
use crate::transfer_message::Numbers;
use crate::transfer_protocol::{AbortReason, TransferProtocol};

/// Control messages on a key, pieces to each receiver in their turn, and a count of 16 ids.
const ASKED: &str = r#"{"name":"asked","transfer":{
    "layouts":{
        "control":{"record":[
            {"name":"op","bytes":1},{"name":"id","bytes":2},{"name":"by","bytes":2},
            {"name":"for","bytes":2},{"name":"about","bytes":2},{"name":"bytes","bytes":4},
            {"name":"word","bytes":1},{"name":"ms","bytes":2}]},
        "chunk":{"record":[
            {"name":"id","bytes":2},{"name":"at","bytes":2},{"name":"end","bytes":1}]}},
    "channels":{
        "control":{"layout":"control","classes":{
            "offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for",
                "target":"about","total":"bytes","lease_ms":"ms"}},
            "answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word","retry_ms":"ms"}},
            "end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for",
                "moved":"bytes"}},
            "end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word","moved":"bytes"}},
            "abort":{"when":{"op":5},"roles":{"id":"id","sender":"by","receiver":"for",
                "reason":"word"}},
            "abort_answer":{"when":{"op":6},"roles":{"id":"id","sender":"by",
                "receiver":"for"}}}},
        "pieces":{"layout":"chunk","to":"node","classes":{
            "piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},
    "pieces":{"size":"first","order":"strict"},
    "id":{"lsb":0,"width":4},
    "results":{"accepted":1,"busy":2,"no_room":3,"not_held":9},
    "reasons":{"broken":7,"lease":8},
    "target":{"keys":"keys-a"},
    "total_max":1024}}"#;

/// Pieces that say everything themselves, on a key.
const TOLD: &str = r#"{"name":"told","transfer":{
    "layouts":{"chunk":{"record":[
        {"name":"id","bytes":2},{"name":"by","bytes":2},{"name":"at","bytes":2},
        {"name":"bytes","bytes":2}]}},
    "channels":{"pieces":{"layout":"chunk","classes":{
        "piece":{"roles":{"id":"id","sender":"by","offset":"at","total":"bytes"}}}}},
    "total_max":1024}}"#;

/// Pieces that say their message's length and no place: each stands after the ones before it.
const ARRIVING: &str = r#"{"name":"arriving","transfer":{
    "layouts":{"chunk":{"record":[
        {"name":"id","bytes":2},{"name":"by","bytes":2},{"name":"bytes","bytes":2}]}},
    "channels":{"pieces":{"layout":"chunk","classes":{
        "piece":{"roles":{"id":"id","sender":"by","total":"bytes"}}}}},
    "pieces":{"order":"arrival"},
    "total_max":1024}}"#;

/// A transfer at a time, whose messages state no id.
const ALONE: &str = r#"{"name":"alone","transfer":{
    "layouts":{
        "control":{"record":[{"name":"op","bytes":1},{"name":"bytes","bytes":2}]},
        "chunk":{"record":[{"name":"at","bytes":2}]}},
    "channels":{
        "control":{"layout":"control","classes":{
            "offer":{"when":{"op":1},"roles":{"total":"bytes"}},
            "answer":{"when":{"op":2},"roles":{"result":"bytes"}},
            "end":{"when":{"op":3}},
            "end_answer":{"when":{"op":4},"roles":{"result":"bytes"}}}},
        "pieces":{"layout":"chunk","classes":{"piece":{"roles":{"offset":"at"}}}}},
    "results":{"accepted":1,"busy":2},
    "total_max":1024}}"#;

/// Control messages and pieces that say the version of the protocol they are written in, and the
/// key of the instance of their message.
const VERSIONED: &str = r#"{"name":"versioned","transfer":{
    "layouts":{
        "control":{"record":[
            {"name":"op","bytes":1},{"name":"ver","bytes":1},{"name":"id","bytes":2},
            {"name":"by","bytes":2},{"name":"for","bytes":2},{"name":"about","bytes":2},
            {"name":"key","bytes":2},{"name":"bytes","bytes":4},{"name":"word","bytes":1}]},
        "chunk":{"record":[
            {"name":"ver","bytes":1},{"name":"id","bytes":2},{"name":"by","bytes":2},
            {"name":"at","bytes":2},{"name":"end","bytes":1}]}},
    "channels":{
        "control":{"layout":"control","classes":{
            "offer":{"when":{"op":1},"roles":{"version":"ver","id":"id","sender":"by",
                "receiver":"for","target":"about","key":"key","total":"bytes"}},
            "answer":{"when":{"op":2},"roles":{"version":"ver","id":"id","sender":"by",
                "receiver":"for","key":"key","result":"word"}},
            "abort":{"when":{"op":5},"roles":{"version":"ver","id":"id","sender":"by",
                "receiver":"for","reason":"word"}}}},
        "pieces":{"layout":"chunk","to":"node","classes":{
            "piece":{"roles":{"version":"ver","id":"id","sender":"by","index":"at",
                "last":"end"}}}}},
    "pieces":{"size":"first"},
    "results":{"accepted":1,"no_room":3},
    "reasons":{"broken":7,"version":9},
    "target":{"keys":"keys-a"},
    "version":1}}"#;

/// No id: every message says which message it moves, and under which key.
const KEYED: &str = r#"{"name":"keyed","transfer":{
    "layouts":{
        "control":{"record":[
            {"name":"op","bytes":1},{"name":"about","bytes":2},{"name":"key","bytes":2},
            {"name":"bytes","bytes":2}]},
        "chunk":{"record":[
            {"name":"about","bytes":2},{"name":"key","bytes":2},{"name":"at","bytes":2}]}},
    "channels":{
        "control":{"layout":"control","classes":{
            "offer":{"when":{"op":1},"roles":{"target":"about","key":"key","total":"bytes"}},
            "answer":{"when":{"op":2},"roles":{"target":"about","key":"key","result":"bytes"}},
            "end":{"when":{"op":3},"roles":{"target":"about","key":"key"}},
            "end_answer":{"when":{"op":4},"roles":{"target":"about","key":"key",
                "result":"bytes"}}}},
        "pieces":{"layout":"chunk","classes":{
            "piece":{"roles":{"target":"about","key":"key","offset":"at"}}}}},
    "results":{"accepted":1,"busy":2},
    "target":{"keys":"keys-a"}}}"#;

fn plan(text: &str) -> TransferPlan<'static> {
    Box::leak(Box::new(TransferProtocol::parse(text).expect("a protocol"))).plan()
}

/// An endpoint with `messages` to send at once and `places` of `place_bytes` to receive in.
fn endpoint(
    plan: TransferPlan<'static>,
    options: Options,
    messages: usize,
    (places, place_bytes): (usize, usize),
) -> Endpoint<'static, 'static> {
    let storage = Storage {
        messages: (0..messages).map(|_| None).collect::<Vec<_>>().leak(),
        receivers: (0..messages * 4).map(|_| None).collect::<Vec<_>>().leak(),
        last_words: (0..messages * 4).map(|_| None).collect::<Vec<_>>().leak(),
        listeners: no_listeners(messages * 4).leak(),
        places: no_places(places).leak(),
        room: vec![0; places * place_bytes].leak(),
    };
    Endpoint::new(plan, options, storage).expect("an endpoint")
}

/// `count` slots of no listener.
fn no_listeners(count: usize) -> Vec<ListenerSlot> {
    (0..count).map(|_| ListenerSlot::default()).collect()
}

/// `count` places of no transfer.
fn no_places(count: usize) -> Vec<PlaceSlot> {
    (0..count).map(|_| PlaceSlot::default()).collect()
}

/// What the endpoints of a test are made with: each the first of its node, whose ids no former
/// endpoint used.
fn options(me: u64) -> Options {
    Options {
        me,
        piece_bytes: 10,
        continues: true,
        ..Options::default()
    }
}

/// A message of `len` bytes, no two of which 251 apart or less are alike.
fn whole(len: usize) -> &'static [u8] {
    (0..len).map(|n| (n % 251) as u8).collect::<Vec<_>>().leak()
}

/// The node known by `number`.
fn node(number: u64) -> Node {
    Node::from(number) + 0x1000
}

fn receivers(numbers: &[u64]) -> Vec<Receiver> {
    let receiver = |number: &u64| Receiver {
        number: *number,
        node: Some(node(*number)),
    };
    numbers.iter().map(receiver).collect()
}

/// The receiver known by `number`, whose node the program does not know.
fn unknown(number: u64) -> [Receiver; 1] {
    [Receiver { number, node: None }]
}

/// A node of a net.
struct Member {
    number: u64,
    endpoint: Endpoint<'static, 'static>,
    /// What it says of the next offers; it takes the rest.
    admissions: Vec<Admission>,
    /// What it says of the next messages it judges, `None` nothing; it keeps the rest.
    verdicts: Vec<Option<Verdict>>,
    /// Whether it keeps what it receives until it is told to give it back.
    keeps: bool,
    events: Vec<Event>,
    received: Vec<Vec<u8>>,
}

/// Nodes on one key expression, each put reaching the others at once.
struct Net {
    now: u64,
    members: Vec<Member>,
    /// How many puts of a class from a node are to be lost, and after how many more.
    lost: Vec<(u64, Class, usize, usize)>,
    /// The puts: who, what, and the id it states.
    log: Vec<(u64, Class, u64)>,
    /// The classes of puts to a receiver, by its number, that the session does not take.
    stuck: Vec<(u64, Class)>,
}

impl Net {
    fn new(endpoints: Vec<Endpoint<'static, 'static>>) -> Self {
        let member = |endpoint: Endpoint<'static, 'static>| Member {
            number: endpoint.options.me,
            endpoint,
            admissions: Vec::new(),
            verdicts: Vec::new(),
            keeps: false,
            events: Vec::new(),
            received: Vec::new(),
        };
        Self {
            now: 0,
            members: endpoints.into_iter().map(member).collect(),
            lost: Vec::new(),
            log: Vec::new(),
            stuck: Vec::new(),
        }
    }

    /// A sender of `text`'s protocol, known by 1, and receivers known by 2 and on.
    fn of(text: &str, receivers: u64) -> Self {
        let plan = plan(text);
        let sender = endpoint(plan, options(1), 2, (0, 0));
        // Its receivers judge what is offered as `admissions` says, and what they receive whole as
        // `verdicts` says.
        let judges = |number| Options {
            decides: true,
            judges: true,
            ..options(number)
        };
        let takes = |number| endpoint(plan, judges(number), 0, (1, 200));
        let rest = (2..2 + receivers).map(takes);
        Self::new(core::iter::once(sender).chain(rest).collect())
    }

    fn member(&mut self, number: u64) -> &mut Member {
        let mut members = self.members.iter_mut();
        members.find(|m| m.number == number).expect("a member")
    }

    fn send(&mut self, len: usize, to: &[u64]) -> u32 {
        let sender = &mut self.members[0].endpoint;
        sender
            .send(whole(len), 5, None, &receivers(to))
            .expect("sent")
    }

    /// Whether a put of `class` from `from` is lost.
    fn loses(&mut self, from: u64, class: Class) -> bool {
        for (who, what, after, count) in &mut self.lost {
            if (*who, *what) != (from, class) || *count == 0 {
                continue;
            }
            if *after > 0 {
                *after -= 1;
                continue;
            }
            *count -= 1;
            return true;
        }
        false
    }

    /// Put one sample of the member at `at`, when it has one.
    fn step(&mut self, at: usize) -> bool {
        let mut out = [0; 1400];
        let Some(put) = self.members[at].endpoint.pending(&mut out) else {
            return false;
        };
        let (class, channel, to, bytes) = (put.class, put.channel, put.node, put.bytes.to_vec());
        let to = to.filter(|_| put.to == To::Node);
        let from = self.members[at].number;
        let read = transfer_message::read(&self.members[at].endpoint.plan, channel, &bytes);
        let message = read.expect("a message");
        let (id, named) = (message.role(Role::Id), message.role(Role::Receiver));
        let held = |(number, what): &(u64, Class)| {
            *what == class && (to == Some(node(*number)) || named == Some(*number))
        };
        let outcome = match self.stuck.iter().any(held) {
            true => Outcome::Later,
            false => Outcome::Sent,
        };
        self.members[at].endpoint.settle(outcome, self.now);
        if outcome == Outcome::Later {
            return true;
        }
        self.log.push((from, class, id.unwrap_or(0)));
        if self.loses(from, class) {
            return true;
        }
        for (n, member) in self.members.iter_mut().enumerate() {
            if n == at || to.is_some_and(|to| to != node(member.number)) {
                continue;
            }
            let from = Some(node(from));
            let read = member.endpoint.receive(channel, &bytes, from, self.now);
            assert_eq!(read, Ok(()));
        }
        true
    }

    /// Ask every member what came of its messages.
    fn listen(&mut self) {
        for member in &mut self.members {
            while let Some(event) = member.endpoint.next_event() {
                if let Event::Offered {
                    place, asks: true, ..
                } = event
                {
                    let admission = match member.admissions.is_empty() {
                        true => Admission::Take,
                        false => member.admissions.remove(0),
                    };
                    assert!(member.endpoint.admit(place, admission, self.now));
                    // Judged here: what a member keeps is what came of its transfers.
                    continue;
                }
                if let Event::Received { place, asks, .. } = event {
                    let verdict = match (asks, member.verdicts.is_empty()) {
                        (true, false) => member.verdicts.remove(0),
                        _ => Some(Verdict::Keep),
                    };
                    if let (true, Some(verdict)) = (asks, verdict) {
                        let judged = member.endpoint.judge(place, verdict, self.now);
                        assert_eq!(judged, Ok(()));
                    }
                    // What it rejects, or has not judged, is not what it received.
                    if verdict == Some(Verdict::Keep) {
                        let bytes = member.endpoint.whole(place).expect("a message");
                        member.received.push(bytes.to_vec());
                        if !member.keeps {
                            assert!(member.endpoint.give_back(place, self.now));
                        }
                    }
                }
                member.events.push(event);
            }
        }
    }

    /// Put everything there is to put now.
    fn settle(&mut self) {
        loop {
            let puts = (0..self.members.len()).filter(|at| self.step(*at)).count();
            self.listen();
            if puts == 0 {
                break;
            }
        }
    }

    /// Poll every member now, and put what there is to put.
    fn drive(&mut self) {
        for member in &mut self.members {
            member.endpoint.poll(self.now);
        }
        self.settle();
    }

    /// Let `ms` go by.
    fn run(&mut self, ms: u64) {
        /// More polls at one time than what is due there takes.
        const POLLS: u32 = 64;
        let end = self.now + ms;
        self.settle();
        let mut polls = 0;
        loop {
            let due = self.members.iter().filter_map(|m| m.endpoint.next_due_ms());
            let Some(due) = due.min().filter(|due| *due <= end) else {
                break;
            };
            polls = if due > self.now { 0 } else { polls + 1 };
            assert!(
                polls < POLLS,
                "due at {due} without end: a program that polls when it is due spins at {}",
                self.now
            );
            self.now = self.now.max(due);
            for member in &mut self.members {
                member.endpoint.poll(self.now);
            }
            self.settle();
        }
        self.now = end;
    }

    /// The ids of the puts of `class`.
    fn ids(&self, class: Class) -> Vec<u64> {
        let of = |(_, what, id): &(u64, Class, u64)| (*what == class).then_some(*id);
        self.log.iter().filter_map(of).collect()
    }

    /// How each receiver came out, by its number, and what it last said.
    fn ends(&self) -> Vec<(u64, End, Option<u64>)> {
        let end = |event: &Event| match event {
            Event::ReceiverEnded {
                receiver,
                end,
                result,
                ..
            } => Some((*receiver, *end, *result)),
            _ => None,
        };
        self.members[0].events.iter().filter_map(end).collect()
    }

    fn is_over(&self) -> bool {
        let last = self.members[0].events.last();
        matches!(last, Some(Event::Over { .. }))
    }

    /// Why the messages `number` was receiving failed, and the reason said.
    fn failures(&mut self, number: u64) -> Vec<(Failure, Option<u64>)> {
        let failure = |event: &Event| match event {
            Event::Failed { why, reason, .. } => Some((*why, *reason)),
            _ => None,
        };
        self.member(number)
            .events
            .iter()
            .filter_map(failure)
            .collect()
    }
}

#[test]
fn a_message_reaches_each_of_its_receivers() {
    let mut net = Net::of(ASKED, 2);
    net.send(95, &[2, 3]);
    net.settle();
    assert_eq!(net.now, 0);
    for number in [2, 3] {
        assert_eq!(net.member(number).received, [whole(95)]);
    }
    let ok = Some(1);
    assert_eq!(net.ends(), [(2, End::Released, ok), (3, End::Released, ok)]);
    assert!(net.is_over());
    let count = |class| net.ids(class).len();
    assert_eq!(count(Class::Offer), 2);
    assert_eq!(count(Class::Piece), 20);
    assert_eq!(count(Class::End), 2);
    assert_eq!(count(Class::Abort), 0);
    let Some(Event::Received { offer, .. }) = net.members[1].events.first() else {
        panic!("a message");
    };
    let wanted = Offer {
        id: 1,
        sender: Some(1),
        target: Some(5),
        key: None,
        total: Some(95),
    };
    assert_eq!(*offer, wanted);
}

#[test]
fn one_piece_and_whole_pieces_are_messages_too() {
    for len in [1, 9, 10, 11, 200] {
        let mut net = Net::of(ASKED, 1);
        net.send(len, &[2]);
        net.settle();
        assert_eq!(net.member(2).received, [whole(len)]);
        assert_eq!(net.ids(Class::Piece).len(), len.div_ceil(10));
        assert!(net.is_over());
    }
}

/// While no receiver has taken the message, a busy one is asked again under the same id.
#[test]
fn a_busy_receiver_is_asked_again_in_the_same_transfer() {
    let mut net = Net::of(ASKED, 1);
    net.member(2).admissions = vec![Admission::Refuse(Refusal::Busy); 3];
    net.send(30, &[2]);
    net.run(50);
    assert_eq!(net.ids(Class::Offer), [1]);
    net.run(250);
    assert_eq!(net.ids(Class::Offer), [1, 1, 1, 1], "every 100 ms");
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);

    let mut net = Net::of(ASKED, 1);
    net.member(2).admissions = vec![Admission::Refuse(Refusal::Busy); 4];
    net.send(30, &[2]);
    net.run(10_000);
    assert_eq!(
        net.ids(Class::Offer),
        [1, 1, 1, 1],
        "the last of three retries"
    );
    assert_eq!(net.ends(), [(2, End::Refused, Some(2))]);
    assert!(net.is_over());
}

/// The time a busy receiver asks for is kept to what the sender's program allows.
#[test]
fn a_busy_receivers_time_is_kept_within_bounds() {
    for (asks, wanted) in [(0, 100), (250, 250), (60_000, 1000)] {
        let mut net = Net::of(ASKED, 1);
        net.member(2).admissions = vec![Admission::Refuse(Refusal::Busy)];
        net.member(2).endpoint.options.retry_min_ms = asks;
        net.send(30, &[2]);
        net.settle();
        assert_eq!(net.members[0].endpoint.next_due_ms(), Some(wanted));
    }
}

/// Once another has taken the message, a busy receiver waits for that transfer and for its time,
/// and gets a transfer of its own. Turned red by one offered as soon as the other's transfer is
/// over (`transfer.next` of Deferred to Offering in `transfer_peer.scxml`).
#[test]
fn a_busy_receiver_gets_the_next_transfer_once_another_moves() {
    let mut net = Net::of(ASKED, 3);
    net.member(3).admissions = vec![Admission::Refuse(Refusal::Busy)];
    net.member(4).admissions = vec![Admission::Refuse(Refusal::NoRoom { room: 0 })];
    net.send(30, &[2, 3, 4]);
    net.run(99);
    assert_eq!(net.member(2).received.len(), 1, "the other's is over");
    assert_eq!(net.ids(Class::Offer), [1, 1, 1], "its time is not");
    assert_eq!(net.members[0].endpoint.next_due_ms(), Some(100));
    net.run(1);
    assert_eq!(net.ids(Class::Offer), [1, 1, 1, 2]);
    assert_eq!(net.ids(Class::Piece), [1, 1, 1, 2, 2, 2]);
    assert_eq!(
        net.ends(),
        [
            (4, End::Refused, Some(3)),
            (2, End::Released, Some(1)),
            (3, End::Released, Some(1))
        ]
    );
    assert_eq!(net.member(2).received.len(), 1);
    assert_eq!(net.member(3).received, [whole(30)]);
    assert!(net.member(4).received.is_empty());
    assert!(net.is_over());
}

/// Busy receivers deferred together are each asked when the time each named is over, in the one
/// transfer that follows; and one whose time was over before the other's transfer was is asked as
/// soon as that is. Turned red by a time forgotten or counted anew as the transfer moves on
/// (`drive`'s keeping of `due`), or by a receiver offered with another whose time came first.
#[test]
fn each_deferred_receiver_is_asked_when_its_own_time_is_over() {
    let offered = |net: &Net| net.ids(Class::Offer);
    let mut net = Net::of(ASKED, 3);
    for (number, asks) in [(3, 150), (4, 250)] {
        net.member(number).admissions = vec![Admission::Refuse(Refusal::Busy)];
        net.member(number).endpoint.options.retry_min_ms = asks;
    }
    net.send(30, &[2, 3, 4]);
    net.run(149);
    assert_eq!(offered(&net), [1, 1, 1], "neither time is over");
    net.run(1);
    assert_eq!(offered(&net), [1, 1, 1, 2], "the first's is");
    net.run(99);
    assert_eq!(offered(&net), [1, 1, 1, 2]);
    net.run(1);
    assert_eq!(offered(&net).len(), 5, "the second's is");
    for number in [2, 3, 4] {
        assert_eq!(net.member(number).received, [whole(30)], "{number}");
    }
    assert!(net.is_over());

    // The other's transfer outlasts the time.
    let mut net = Net::of(ASKED, 2);
    net.member(3).admissions = vec![Admission::Refuse(Refusal::Busy)];
    net.send(30, &[2, 3]);
    net.stuck = vec![(2, Class::End)];
    net.run(300);
    assert_eq!(offered(&net), [1, 1], "the other's is not over");
    net.stuck.clear();
    net.drive();
    net.drive();
    assert_eq!(offered(&net), [1, 1, 2]);
    assert_eq!(net.member(3).received, [whole(30)]);
    assert!(net.is_over());
}

#[test]
fn what_is_lost_is_said_again() {
    for (from, class) in [
        (1, Class::Offer),
        (2, Class::Answer),
        (1, Class::End),
        (2, Class::EndAnswer),
    ] {
        let mut net = Net::of(ASKED, 1);
        net.lost = vec![(from, class, 0, 2)];
        net.send(30, &[2]);
        net.run(2500);
        assert_eq!(net.ends(), [(2, End::Released, Some(1))], "{class:?}");
        assert_eq!(net.member(2).received, [whole(30)], "{class:?}");
        assert_eq!(net.member(2).events.len(), 1, "{class:?}");
        assert!(net.is_over());
    }
}

#[test]
fn what_is_lost_every_time_is_given_up() {
    for (from, class, end, received) in [
        (1, Class::Offer, End::Unanswered, 0),
        (2, Class::Answer, End::Unanswered, 0),
        (1, Class::End, End::Unconfirmed, 1),
        (2, Class::EndAnswer, End::Unconfirmed, 1),
    ] {
        let mut net = Net::of(ASKED, 1);
        net.lost = vec![(from, class, 0, usize::MAX)];
        net.send(30, &[2]);
        net.run(2999);
        assert!(net.ends().is_empty(), "{class:?}");
        net.run(1);
        assert_eq!(net.ends().first().map(|e| e.1), Some(end), "{class:?}");
        assert_eq!(net.ids(class).len(), 3, "{class:?}");
        assert_eq!(net.member(2).received.len(), received, "{class:?}");
        assert!(net.is_over());
    }
}

/// A receiver that took a transfer after its sender stopped waiting is told it is over.
#[test]
fn a_late_accept_is_turned_away() {
    let mut net = Net::of(ASKED, 2);
    net.lost = vec![(3, Class::Answer, 0, 3)];
    net.send(30, &[2, 3]);
    net.run(3000);
    assert_eq!(net.ends()[0], (3, End::Unanswered, None));
    assert_eq!(net.ends()[1].0, 2);
    // The answer lost last arrives.
    let given = [
        (Role::Id, 1),
        (Role::Sender, 1),
        (Role::Receiver, 3),
        (Role::Result, 1),
    ];
    let sender = &mut net.members[0].endpoint;
    let mut late = [0; 64];
    let len = transfer_message::write(&sender.plan, Class::Answer, &Numbers::of(&given), &mut late)
        .unwrap();
    let put = sender.receive(0, &late[..len], None, 3000);
    assert_eq!(put, Ok(()));
    net.settle();
    assert_eq!(net.ids(Class::Abort), [1]);
    assert_eq!(net.failures(3), [(Failure::Aborted, Some(0))]);
    assert_eq!(
        net.member(2).received.len(),
        1,
        "it is none of the other's business"
    );
    assert!(net.failures(2).is_empty());
}

/// An answer counts for the transfer, the sender and the receiver it names: one of another sender
/// is nothing, and one that takes what is not offered is turned away.
#[test]
fn an_answer_for_another_is_none() {
    let mut net = Net::of(ASKED, 1);
    net.lost = vec![(2, Class::Answer, 0, usize::MAX)];
    net.send(30, &[2]);
    net.settle();
    let sender = &mut net.members[0].endpoint;
    for (id, by, to, says) in [
        (9, 1, 2, Some(Class::Abort)),
        (1, 7, 2, None),
        (1, 1, 8, Some(Class::Abort)),
        (1, 1, 2, Some(Class::Piece)),
    ] {
        let given = [
            (Role::Id, id),
            (Role::Sender, by),
            (Role::Receiver, to),
            (Role::Result, 1),
        ];
        let mut bytes = [0; 64];
        let len = transfer_message::write(
            &sender.plan,
            Class::Answer,
            &Numbers::of(&given),
            &mut bytes,
        )
        .unwrap();
        let read = sender.receive(0, &bytes[..len], Some(node(2)), 0);
        assert_eq!(read, Ok(()));
        let said = sender.pending(&mut [0; 64]).map(|put| put.class);
        assert_eq!(said, says, "{id} {by} {to}");
        sender.settle(Outcome::Sent, 0);
    }
}

/// A piece missing of a message whose pieces come in their turn ends it at once.
#[test]
fn a_gap_ends_a_transfer_in_turn() {
    let mut net = Net::of(ASKED, 2);
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.send(60, &[2, 3]);
    net.settle();
    // The third piece put is the second of the first receiver.
    assert_eq!(net.failures(2), [(Failure::Broken, None)]);
    assert_eq!(net.member(3).received, [whole(60)]);
    assert_eq!(
        net.ends(),
        [(2, End::Aborted, Some(7)), (3, End::Released, Some(1))]
    );
    assert!(net.is_over());
}

/// Of a message whose pieces may come in any order, the end says whether one is missing, by the
/// result the protocol names `not_held`. Turned red by the end of a failed transfer answered with
/// any other result, which a description's order of its results would choose.
#[test]
fn a_gap_is_told_at_the_end_when_pieces_come_in_any_order() {
    let mut net = Net::of(&ASKED.replace("strict", "any"), 1);
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.send(60, &[2]);
    net.settle();
    assert_eq!(net.failures(2), [(Failure::Incomplete, None)]);
    assert_eq!(net.ends(), [(2, End::Refused, Some(9))]);

    // A protocol that names no `not_held` says nothing of that end, whatever else it names.
    let unnamed = edited(ASKED, &[(r#","not_held":9"#, ""), ("strict", "any")]);
    let mut net = Net::of(unnamed, 1);
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.send(60, &[2]);
    net.run(60_000);
    assert_eq!(net.failures(2), [(Failure::Incomplete, None)]);
    assert_eq!(net.ends(), [(2, End::Unconfirmed, Some(1))]);
}

#[test]
fn a_silent_transfer_is_over_after_its_lease() {
    let mut net = Net::of(ASKED, 1);
    net.members[0].endpoint.options.lease_ms = 700;
    net.lost = vec![
        (1, Class::Piece, 3, usize::MAX),
        (1, Class::End, 0, usize::MAX),
    ];
    net.send(60, &[2]);
    net.run(699);
    assert!(net.failures(2).is_empty());
    net.run(1);
    assert_eq!(net.failures(2), [(Failure::Lease, None)]);
    let Some(Event::Failed { bytes, .. }) = net.member(2).events.first() else {
        panic!("a failure");
    };
    assert_eq!(*bytes, 30);
    assert_eq!(
        net.ends(),
        [(2, End::Aborted, Some(8))],
        "its sender was told"
    );
}

#[test]
fn a_sender_gives_a_message_up() {
    let mut net = Net::of(ASKED, 2);
    let message = net.send(60, &[2, 3]);
    while net.ids(Class::Piece).len() < 4 {
        for at in 0..3 {
            net.step(at);
        }
        net.listen();
    }
    let sender = &mut net.members[0].endpoint;
    assert!(!sender.cancel(message + 1, 9));
    assert!(sender.cancel(message, 9));
    assert!(!sender.cancel(message, 9), "it is over");
    net.settle();
    for number in [2, 3] {
        assert_eq!(net.failures(number), [(Failure::Aborted, Some(9))]);
    }
    assert_eq!(
        net.ends(),
        [(2, End::Cancelled, Some(1)), (3, End::Cancelled, Some(1))]
    );
    assert!(net.is_over());
    let sender = &mut net.members[0].endpoint;
    assert!(!sender.cancel(message, 9), "it is called that no more");
}

#[test]
fn a_receiver_gives_a_message_up() {
    let mut net = Net::of(ASKED, 2);
    net.send(60, &[2, 3]);
    while net.ids(Class::Piece).len() < 4 {
        for at in 0..3 {
            net.step(at);
        }
        net.listen();
    }
    let receiver = &mut net.member(2).endpoint;
    assert!(!receiver.cancel_received(2, Some(1), 4, 0));
    assert!(receiver.cancel_received(1, Some(1), 4, 0));
    assert!(!receiver.cancel_received(1, Some(1), 4, 0));
    net.settle();
    assert_eq!(net.failures(2), [(Failure::Cancelled, None)]);
    assert_eq!(
        net.ends(),
        [(2, End::Aborted, Some(4)), (3, End::Released, Some(1))]
    );
    assert_eq!(net.member(3).received, [whole(60)]);
}

#[test]
fn a_receiver_no_link_reaches_is_gone() {
    let mut net = Net::of(ASKED, 2);
    net.send(60, &[2, 3]);
    while net.ids(Class::Piece).is_empty() {
        for at in 0..3 {
            net.step(at);
        }
        net.listen();
    }
    let sender = &mut net.members[0].endpoint;
    let mut out = [0; 64];
    let put = sender.pending(&mut out).expect("a piece");
    assert_eq!((put.class, put.node), (Class::Piece, Some(node(3))));
    sender.settle(Outcome::Unreachable, 0);
    net.settle();
    assert_eq!(
        net.ends(),
        [(3, End::Gone, Some(1)), (2, End::Released, Some(1))]
    );
    assert_eq!(net.member(2).received, [whole(60)]);
}

/// A failed transfer is remembered while it lingers: its sender, whose first end was answered and
/// lost, asks again after the program was told, and is answered `not_held` again rather than done.
/// Turned red by `failure.told` freeing the place at once, which a stranger's answer then confirms.
#[test]
fn a_failed_transfer_is_not_there_however_late_its_end_is_asked() {
    let any = edited(ASKED, &[("strict", "any")]);
    let mut net = Net::of(any, 1);
    net.lost = vec![(1, Class::Piece, 2, 1), (2, Class::EndAnswer, 0, 1)];
    net.send(60, &[2]);
    net.settle();
    assert_eq!(net.failures(2), [(Failure::Incomplete, None)]);
    assert!(net.ends().is_empty(), "its first answer was lost");
    net.run(10_000);
    assert_eq!(net.ids(Class::EndAnswer).len(), 2);
    assert_eq!(net.ends(), [(2, End::Refused, Some(9))]);
}

/// A sender that starts over under the id of a transfer that failed sends another message: its
/// endpoint keeps its quiet time, by when the place that remembered the failure stopped lingering,
/// and the message is taken as new, nothing of the first joined to it. Turned red by an endpoint
/// made again offering at once, which the place answers nothing for as a late offer.
#[test]
fn a_transfer_started_over_after_a_failure_is_another() {
    let any = edited(ASKED, &[("strict", "any")]);
    let mut net = Net::of(any, 1);
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.send(60, &[2]);
    net.settle();
    assert_eq!(net.failures(2), [(Failure::Incomplete, None)]);
    assert_eq!(net.ends(), [(2, End::Refused, Some(9))]);
    net.lost.clear();
    net.members[0].events.clear();
    let options = Options {
        continues: false,
        ..options(1)
    };
    net.members[0].endpoint = endpoint(plan(any), options, 2, (0, 0));
    net.send(50, &[2]);
    // The place stops lingering at 10 000, twice the lease after the failure; the quiet time
    // is over at 15 000.
    net.run(14_999);
    assert_eq!(net.ids(Class::Offer), [1]);
    net.run(1);
    assert_eq!(net.ids(Class::Offer), [1, 1]);
    assert_eq!(net.member(2).received, [whole(50)]);
    assert_eq!(net.failures(2), [(Failure::Incomplete, None)]);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

/// The one place of a receiver whose transfer failed takes the next message at once: it keeps the
/// failure's name, not its bytes. Turned red by `gives_way` in `receiving.rs` keeping a place
/// that remembers a message not held, which tells the next transfer the receiver is busy.
#[test]
fn a_place_that_remembers_a_failure_takes_the_next_message_at_once() {
    let any = edited(ASKED, &[("strict", "any")]);
    let mut net = Net::of(any, 1);
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.send(60, &[2]);
    net.settle();
    assert_eq!(net.ends(), [(2, End::Refused, Some(9))]);
    net.send(30, &[2]);
    net.settle();
    assert_eq!(net.now, 0);
    assert_eq!(net.member(2).received, [whole(30)]);
    assert_eq!(
        net.ends(),
        [(2, End::Refused, Some(9)), (2, End::Released, Some(1))]
    );
}

/// A place whose transfer failed is given to the next one and remembers the failure by its name:
/// a late end of it is answered `not_held` and a late offer of it starts nothing, until twice its
/// lease after the last word on it heard, when a stranger answers its end done. It remembers one
/// failure so: while it does, the place is not given away again, and the next transfer is told
/// the receiver is busy. Turned red by `former_heard` in `receiving.rs` not finding the name, or
/// not counting its time again from a word heard, or by `gives_way` giving such a place away.
#[test]
fn a_failed_transfer_is_remembered_by_its_name_once_its_place_is_another_s() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let from = Some(node(1));
    let end = |id: u64| {
        let given = [
            (Role::Id, id),
            (Role::Sender, 1),
            (Role::Receiver, 2),
            (Role::Moved, 30),
        ];
        said(&plan, Class::End, &given, &[])
    };
    let piece = |id: u64, index: u64| {
        let given = [
            (Role::Id, id),
            (Role::Index, index),
            (Role::Last, u64::from(index == 2)),
        ];
        let at = usize::try_from(index * 10).expect("an offset");
        said(&plan, Class::Piece, &given, &whole(30)[at..at + 10])
    };
    let said_back = |receiver: &mut Endpoint<'static, 'static>| {
        let answered = answers(&plan, receiver);
        let class_and_result = |put: &(Class, Option<u64>, Option<u64>)| (put.0, put.1);
        answered.iter().map(class_and_result).collect::<Vec<_>>()
    };
    // The first is offered, and its end comes before any piece: it fails, and the program is told.
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    assert_eq!(receiver.receive(0, &end(1), from, 0), Ok(()));
    let failed = [(Class::Answer, Some(1)), (Class::EndAnswer, Some(9))];
    assert_eq!(said_back(&mut receiver), failed);
    while receiver.next_event().is_some() {}
    // The next is taken at once into the one place, and received whole there.
    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 10), Ok(()));
    assert_eq!(said_back(&mut receiver), [(Class::Answer, Some(1))]);
    for index in 0..3 {
        assert_eq!(receiver.receive(1, &piece(2, index), from, 10), Ok(()));
    }
    assert_eq!(receiver.whole(0), Some(whole(30)));
    // The first is still known: its end is not there, and its offer, late, is not answered.
    assert_eq!(receiver.receive(0, &end(1), from, 4_000), Ok(()));
    assert_eq!(said_back(&mut receiver), [(Class::EndAnswer, Some(9))]);
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 4_000), Ok(()));
    assert_eq!(said_back(&mut receiver), []);
    assert!(receiver.give_back(0, 4_000));
    // REFUSED: the place remembers the failure, so it is not given to a third.
    assert_eq!(
        receiver.receive(0, &offered(&plan, 3), from, 13_999),
        Ok(())
    );
    assert_eq!(said_back(&mut receiver), [(Class::Answer, Some(2))]);
    // Twice the lease of 5000 after its last word, at 4000, the failure is forgotten: the place
    // is the third's, and the first's end is a stranger's, answered done.
    assert_eq!(
        receiver.receive(0, &offered(&plan, 3), from, 14_000),
        Ok(())
    );
    assert_eq!(said_back(&mut receiver), [(Class::Answer, Some(1))]);
    assert_eq!(receiver.receive(0, &end(1), from, 14_000), Ok(()));
    assert_eq!(said_back(&mut receiver), [(Class::EndAnswer, Some(1))]);
}

/// A protocol whose `not_held` names the value of another result answers the end of a failed
/// transfer with it, and its sender ends refused at once rather than ask until it gives up; in
/// either order of the results, and never with the value of `accepted`, which another result
/// shares neither. Turned red by `result_holding` in `transfer_protocol.rs` refusing a value
/// `not_held` shares, or letting `accepted` or two other results share one.
#[test]
fn a_result_not_held_may_name_the_value_of_another() {
    let shared = edited(
        ASKED,
        &[(r#""not_held":9"#, r#""not_held":3"#), ("strict", "any")],
    );
    let mut net = Net::of(shared, 1);
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.send(60, &[2]);
    net.settle();
    assert_eq!(net.failures(2), [(Failure::Incomplete, None)]);
    assert_eq!(net.ends(), [(2, End::Refused, Some(3))]);
    assert_eq!(net.now, 0, "it was not asked again");

    let parses = |edits: &[(&str, &str)]| TransferProtocol::parse(edited(ASKED, edits)).is_ok();
    let first = |value: &str| {
        let named: &'static str = format!(r#""not_held":{value},"accepted":1"#).leak();
        [(r#","not_held":9"#, ""), (r#""accepted":1"#, named)]
    };
    assert!(parses(&first("2")), "not_held before the busy it shares");
    assert!(parses(&[(r#""not_held":9"#, r#""not_held":2"#)]));
    assert!(!parses(&first("1")), "accepted after not_held");
    assert!(!parses(&[(r#""not_held":9"#, r#""not_held":1"#)]));
    assert!(!parses(&[(r#""no_room":3"#, r#""no_room":2"#)]));
}

/// A place that lingers counts its time again from each word of its transfer it hears: a sender
/// that still asks still finds it. Turned red by `heard` not moving the time a place lingers.
#[test]
fn a_place_lingers_from_the_last_word_of_its_transfer_heard() {
    let any = edited(ASKED, &[("strict", "any")]);
    let lingers = |answers_lost: bool| {
        let mut net = Net::of(any, 1);
        net.lost = vec![(1, Class::Piece, 2, 1)];
        if answers_lost {
            net.lost.push((2, Class::EndAnswer, 0, 1));
        }
        net.send(60, &[2]);
        net.run(1_500);
        net.member(2).endpoint.next_due_ms()
    };
    // Failed at 0, when the end was first asked: twice the lease of 5000 from then.
    assert_eq!(lingers(false), Some(10_000));
    // Asked again at 1000, the first answer lost.
    assert_eq!(lingers(true), Some(11_000));
}

/// A piece that comes after its transfer failed is late, whatever its place in the message: the
/// transfer was offered again (an answer the sender did not hear in time), its end came before its
/// pieces and found one missing, and the pieces then come whole. They are not joined: the sender
/// was told the message is not there, and it is not. Turned red by `begin_again` taking a place
/// that remembers a failure up again for a first piece.
#[test]
fn a_piece_after_its_transfer_failed_takes_nothing_up_again() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let from = Some(node(1));
    let mut answered = Vec::new();
    for _ in 0..2 {
        assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
        answered.extend(answers(&plan, &mut receiver));
    }
    let taken =
        |put: &(Class, Option<u64>, Option<u64>)| (put.0, put.1) == (Class::Answer, Some(1));
    assert_eq!(answered.len(), 2, "taken, and offered again: {answered:?}");
    assert!(answered.iter().all(taken), "{answered:?}");
    let end = said(
        &plan,
        Class::End,
        &[
            (Role::Id, 1),
            (Role::Sender, 1),
            (Role::Receiver, 2),
            (Role::Moved, 30),
        ],
        &[],
    );
    assert_eq!(receiver.receive(0, &end, from, 0), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [(Class::EndAnswer, Some(9), None)]
    );
    while receiver.next_event().is_some() {}
    for index in 0..3 {
        let given = [
            (Role::Id, 1),
            (Role::Index, index),
            (Role::Last, u64::from(index == 2)),
        ];
        let at = usize::try_from(index * 10).expect("an offset");
        let piece = said(&plan, Class::Piece, &given, &whole(30)[at..at + 10]);
        assert_eq!(receiver.receive(1, &piece, from, 0), Ok(()));
    }
    let received = |event: &Event| matches!(event, Event::Received { .. });
    assert!(!core::iter::from_fn(|| receiver.next_event()).any(|e| received(&e)));
    assert_eq!(receiver.whole(0), None);
    assert_eq!(receiver.receive(0, &end, from, 0), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [(Class::EndAnswer, Some(9), None)]
    );
}

/// An offer of a transfer that failed, heard while its place remembers the failure, is late: its
/// sender's endpoint keeps a quiet time before it uses the id again, by when the place has stopped
/// lingering. It starts nothing and is not answered, and the pieces after it join nothing. Turned
/// red by `offered_again` freeing a place that remembers a failure for an offer under its id.
#[test]
fn a_late_offer_of_a_failed_transfer_starts_nothing() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let from = Some(node(1));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    assert_eq!(answers(&plan, &mut receiver).len(), 1);
    let end = said(
        &plan,
        Class::End,
        &[
            (Role::Id, 1),
            (Role::Sender, 1),
            (Role::Receiver, 2),
            (Role::Moved, 30),
        ],
        &[],
    );
    assert_eq!(receiver.receive(0, &end, from, 0), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [(Class::EndAnswer, Some(9), None)]
    );
    while receiver.next_event().is_some() {}
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [],
        "the late offer is not answered"
    );
    for index in 0..3 {
        let given = [
            (Role::Id, 1),
            (Role::Index, index),
            (Role::Last, u64::from(index == 2)),
        ];
        let at = usize::try_from(index * 10).expect("an offset");
        let piece = said(&plan, Class::Piece, &given, &whole(30)[at..at + 10]);
        assert_eq!(receiver.receive(1, &piece, from, 0), Ok(()));
    }
    assert!(
        core::iter::from_fn(|| receiver.next_event()).all(|e| !matches!(e, Event::Received { .. }))
    );
    assert_eq!(receiver.whole(0), None);
    assert_eq!(receiver.receive(0, &end, from, 0), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [(Class::EndAnswer, Some(9), None)]
    );
}

/// A place lingers from the last word of its transfer heard, however late it came to linger: a
/// transfer failed when its lease ran out is remembered for twice the lease from its last piece,
/// within the quiet time of a sender made again. Turned red by `drive_place` counting a lingering
/// place's time from when it began to linger.
#[test]
fn a_transfer_failed_at_its_lease_lingers_from_its_last_word() {
    let any = edited(ASKED, &[("strict", "any")]);
    let mut net = Net::of(any, 1);
    net.lost = vec![(1, Class::Piece, 1, 10), (1, Class::End, 0, 10)];
    net.send(60, &[2]);
    net.run(6_000);
    assert_eq!(
        net.failures(2).len(),
        1,
        "failed when its lease of 5000 ran out"
    );
    // Its last piece was heard at 0: twice the lease from then, not from the failure at 5000.
    assert_eq!(net.member(2).endpoint.next_due_ms(), Some(10_000));
}

/// An end asked of a message a place holds, once its id was offered again, may be another
/// message's that overtook its first piece: a sender made again under the id, its quiet time over
/// while the program still holds the former one. It is not answered until a piece says which;
/// the first piece of the other renames the place, and its end is then not there. Turned red by
/// `asked_for_end` answering it as the message held.
#[test]
fn an_end_after_an_offer_again_of_a_message_held_waits_for_a_piece() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let from = Some(node(1));
    let piece = |index: u64| {
        let given = [
            (Role::Id, 1),
            (Role::Index, index),
            (Role::Last, u64::from(index == 2)),
        ];
        let at = usize::try_from(index * 10).expect("an offset");
        said(&plan, Class::Piece, &given, &whole(30)[at..at + 10])
    };
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    for index in 0..3 {
        assert_eq!(receiver.receive(1, &piece(index), from, 0), Ok(()));
    }
    assert_eq!(receiver.whole(0), Some(whole(30)));
    assert_eq!(answers(&plan, &mut receiver).len(), 1);
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 1), Ok(()));
    let answered = answers(&plan, &mut receiver);
    let taken = answered
        .iter()
        .map(|put| (put.0, put.1))
        .collect::<Vec<_>>();
    assert_eq!(
        taken,
        [(Class::Answer, Some(1))],
        "taken: the other's pieces may come"
    );
    let end = said(
        &plan,
        Class::End,
        &[
            (Role::Id, 1),
            (Role::Sender, 1),
            (Role::Receiver, 2),
            (Role::Moved, 30),
        ],
        &[],
    );
    assert_eq!(receiver.receive(0, &end, from, 2), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [],
        "not the held message's end for sure"
    );
    assert_eq!(receiver.receive(1, &piece(0), from, 3), Ok(()));
    assert_eq!(receiver.receive(0, &end, from, 4), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [(Class::EndAnswer, Some(9), None)]
    );
    assert_eq!(
        receiver.whole(0),
        Some(whole(30)),
        "the held message is still the program's"
    );

    // CONTROL: with no offer again, the end of the message held is answered there.
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    for index in 0..3 {
        assert_eq!(receiver.receive(1, &piece(index), from, 0), Ok(()));
    }
    assert_eq!(answers(&plan, &mut receiver).len(), 1);
    assert_eq!(receiver.receive(0, &end, from, 2), Ok(()));
    assert_eq!(
        answers(&plan, &mut receiver),
        [(Class::EndAnswer, Some(1), None)]
    );
}

/// A place that remembers a message there, given to another transfer, still knows an offer of
/// that message for a lease after its last word heard: one sent before its first piece and late
/// is passed over, rather than open the message again at another place and have its end answered
/// not there. Turned red by `offered` opening a place for such an offer.
#[test]
fn an_offer_of_a_message_whose_place_was_given_away_is_late_for_a_lease() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (2, 200));
    let from = Some(node(1));
    let piece = |id: u64, index: u64| {
        let given = [
            (Role::Id, id),
            (Role::Index, index),
            (Role::Last, u64::from(index == 2)),
        ];
        let at = usize::try_from(index * 10).expect("an offset");
        said(&plan, Class::Piece, &given, &whole(30)[at..at + 10])
    };
    let result = |receiver: &mut Endpoint<'static, 'static>| {
        let answered = answers(&plan, receiver);
        answered
            .iter()
            .map(|put| (put.0, put.1))
            .collect::<Vec<_>>()
    };
    for (at, id) in [(0, 2), (1, 3)] {
        assert_eq!(receiver.receive(0, &offered(&plan, id), from, 0), Ok(()));
        for index in 0..3 {
            assert_eq!(receiver.receive(1, &piece(id, index), from, 0), Ok(()));
        }
        assert!(receiver.give_back(at, 0));
    }
    assert_eq!(result(&mut receiver).len(), 2);
    // Another transfer takes the first place that remembers a message there.
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 10), Ok(()));
    assert_eq!(result(&mut receiver), [(Class::Answer, Some(1))]);
    // An offer of the first message, sent before its first piece, comes now.
    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 20), Ok(()));
    assert_eq!(result(&mut receiver), [], "late: passed over");
    let end = said(
        &plan,
        Class::End,
        &[
            (Role::Id, 2),
            (Role::Sender, 1),
            (Role::Receiver, 2),
            (Role::Moved, 30),
        ],
        &[],
    );
    assert_eq!(receiver.receive(0, &end, from, 30), Ok(()));
    assert_eq!(
        result(&mut receiver),
        [(Class::EndAnswer, Some(1))],
        "done, as it was"
    );

    // CONTROL: a lease after its last word heard, an offer under the id is another message's.
    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 5_000), Ok(()));
    assert_eq!(result(&mut receiver), [(Class::Answer, Some(1))]);
}

/// A question of a transfer a node holds no place for, or sends no more, is answered as done: the
/// end a receiver is asked, and an abort of either side; one for another node is answered by none.
/// An end under the name of a message a place holds, whose pieces it did not keep, is not done
/// (`a_message_under_an_id_used_before_is_another`).
/// Turned red by `asked_for_end` answering such an end refused, or `aborted` saying nothing to
/// a receiver that gives up a transfer its sender has let go of.
#[test]
fn a_transfer_no_side_holds_is_ended_as_done() {
    let (plan, mut receiver) = judging(1);
    let named = [(Role::Id, 9), (Role::Sender, 1), (Role::Receiver, 2)];
    let moved = [named[0], named[1], named[2], (Role::Moved, 30)];
    for (class, given) in [(Class::End, &moved[..]), (Class::Abort, &named[..])] {
        let asked = said(&plan, class, given, &[]);
        assert_eq!(receiver.receive(0, &asked, Some(node(1)), 0), Ok(()));
    }
    let done = [
        (Class::EndAnswer, Some(1), None),
        (Class::AbortAnswer, None, None),
    ];
    assert_eq!(answers(&plan, &mut receiver), done);
    assert!(receiver.next_event().is_none());

    let mut sender = endpoint(plan, options(1), 2, (0, 0));
    let given_up = [named[0], named[1], named[2], (Role::Reason, 7)];
    let abort = said(&plan, Class::Abort, &given_up, &[]);
    assert_eq!(sender.receive(0, &abort, Some(node(2)), 0), Ok(()));
    assert_eq!(
        answers(&plan, &mut sender),
        [(Class::AbortAnswer, None, None)]
    );
    assert!(sender.next_event().is_none());

    // CONTROL: of another sender, to another receiver, it is none of this node's.
    let other = [(Role::Id, 9), (Role::Sender, 7), (Role::Receiver, 8)];
    for class in [Class::End, Class::Abort] {
        let asked = said(&plan, class, &other, &[]);
        assert_eq!(sender.receive(0, &asked, Some(node(7)), 0), Ok(()));
        assert_eq!(receiver.receive(0, &asked, Some(node(7)), 0), Ok(()));
    }
    assert_eq!(answers(&plan, &mut sender), []);
    assert_eq!(answers(&plan, &mut receiver), []);
}

/// What was asked to be put and not settled is asked again.
#[test]
fn a_put_is_pending_until_it_is_settled() {
    let mut net = Net::of(ASKED, 1);
    net.send(60, &[2]);
    let sender = &mut net.members[0].endpoint;
    let first = sender.pending(&mut [0; 64]).map(|put| put.bytes.to_vec());
    assert_eq!(
        sender.pending(&mut [0; 64]).map(|put| put.bytes.to_vec()),
        first
    );
    sender.settle(Outcome::Sent, 0);
    assert_eq!(sender.pending(&mut [0; 64]), None);
    sender.settle(Outcome::Unreachable, 0);
    net.run(10_000);
    assert_eq!(
        net.ids(Class::Offer),
        [1],
        "the one that was lost is said again"
    );
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

#[test]
fn a_message_there_is_no_room_for_is_refused_or_waits() {
    // No place is as large: it can never be taken.
    let mut net = Net::of(every_result(ASKED), 1);
    net.send(201, &[2]);
    net.settle();
    assert_eq!(net.ends(), [(2, End::Refused, Some(5))]);

    // The one place holds a message the program has not given back.
    let mut net = Net::of(ASKED, 1);
    net.member(2).keeps = true;
    net.send(30, &[2]);
    net.settle();
    assert!(net.is_over());
    net.send(40, &[2]);
    net.run(150);
    assert_eq!(net.ids(Class::Offer), [1, 2, 2], "it was busy twice");
    let receiver = &mut net.member(2).endpoint;
    assert_eq!(receiver.whole(0), Some(whole(30)));
    assert!(receiver.give_back(0, 150));
    assert!(!receiver.give_back(0, 150));
    assert_eq!(receiver.whole(0), None);
    net.run(100);
    assert_eq!(net.member(2).received, [whole(30), whole(40)]);
    assert!(net.is_over());
}

/// A place that only answers for a transfer that is over gives way to another.
#[test]
fn a_place_that_lingers_takes_the_next_message() {
    let mut net = Net::of(ASKED, 1);
    for (n, id) in [1, 2, 3].into_iter().enumerate() {
        net.send(30 + n, &[2]);
        net.settle();
        assert_eq!(net.ids(Class::Offer).last(), Some(&id));
    }
    assert_eq!(net.now, 0);
    let wanted = [whole(30), whole(31), whole(32)];
    assert_eq!(net.member(2).received, wanted);
}

/// A sender that starts over uses ids it has used. Its message is another, and is never said to
/// have arrived because the first one did.
#[test]
fn a_message_under_an_id_used_before_is_another() {
    for (keeps, received, end) in [(false, 2, End::Released), (true, 1, End::Refused)] {
        let mut net = Net::of(ASKED, 1);
        net.member(2).keeps = keeps;
        net.send(30, &[2]);
        net.settle();
        net.members[0].events.clear();
        net.members[0].endpoint = endpoint(plan(ASKED), options(1), 2, (0, 0));
        net.send(30, &[2]);
        net.settle();
        assert_eq!(net.ids(Class::Offer), [1, 1]);
        assert_eq!(net.member(2).received.len(), received, "{end:?}");
        assert_eq!(net.ends().first().map(|e| e.1), Some(end));
    }
}

/// The place a sender's earlier message is kept in, renamed by the pieces of the message it sent
/// after starting over, still says that later one is not there once the earlier one is given
/// back, however late its end is asked. Turned red by `give_back` freeing a renamed place at once,
/// so that a stranger's answer says the later message is there.
#[test]
fn a_message_under_an_id_used_before_is_not_there_after_the_first_is_given_back() {
    let mut net = Net::of(ASKED, 1);
    net.member(2).keeps = true;
    net.send(30, &[2]);
    net.settle();
    net.members[0].events.clear();
    net.members[0].endpoint = endpoint(plan(ASKED), options(1), 2, (0, 0));
    net.lost = vec![(2, Class::EndAnswer, 0, 1)];
    net.send(30, &[2]);
    net.settle();
    assert!(net.ends().is_empty(), "its first answer was lost");
    let now = net.now;
    assert!(net.member(2).endpoint.give_back(0, now));
    net.run(10_000);
    assert_eq!(net.member(2).received.len(), 1);
    assert_eq!(net.ends(), [(2, End::Refused, Some(9))]);
}

/// So is one a sender starts over in the middle of.
#[test]
fn a_message_started_over_is_not_joined_to_what_came_before() {
    let mut net = Net::of(ASKED, 1);
    net.send(60, &[2]);
    while net.ids(Class::Piece).len() < 3 {
        net.step(0);
        net.step(1);
        net.listen();
    }
    net.members[0].endpoint = endpoint(plan(ASKED), options(1), 2, (0, 0));
    let other: &[u8] = vec![0xEE; 60].leak();
    let sender = &mut net.members[0].endpoint;
    sender.send(other, 5, None, &receivers(&[2])).expect("sent");
    net.settle();
    assert_eq!(net.member(2).received, [other]);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

/// An offer repeated after the first pieces, as one that overtook nothing but came late, does not
/// undo them.
#[test]
fn an_offer_that_comes_late_changes_nothing() {
    let mut net = Net::of(ASKED, 1);
    net.send(60, &[2]);
    let offer = net.members[0]
        .endpoint
        .pending(&mut [0; 64])
        .map(|put| put.bytes.to_vec());
    while net.ids(Class::Piece).len() < 3 {
        net.step(0);
        net.step(1);
        net.listen();
    }
    let receiver = &mut net.member(2).endpoint;
    let late = receiver.receive(0, &offer.expect("an offer"), None, 0);
    assert_eq!(late, Ok(()));
    net.settle();
    assert_eq!(net.member(2).received, [whole(60)]);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

#[test]
fn ids_count_round_and_keep_their_other_bits() {
    let plan = plan(ASKED);
    let sender = Options {
        id: 0x120,
        first: 15,
        ..options(1)
    };
    let sender = endpoint(plan, sender, 2, (0, 0));
    let receiver = endpoint(plan, options(2), 0, (2, 200));
    let mut net = Net::new(vec![sender, receiver]);
    net.send(30, &[2]);
    net.send(31, &[2]);
    net.settle();
    assert_eq!(net.ids(Class::Offer), [0x12F, 0x120]);
    assert_eq!(net.member(2).received.len(), 2);
}

#[test]
fn the_pieces_of_several_messages_take_turns() {
    let plan = plan(ASKED);
    let sender = endpoint(plan, options(1), 2, (0, 0));
    let receiver = endpoint(plan, options(2), 0, (2, 200));
    let mut net = Net::new(vec![sender, receiver]);
    net.send(40, &[2]);
    net.send(30, &[2]);
    net.settle();
    assert_eq!(net.ids(Class::Piece), [1, 2, 1, 2, 1, 2, 1]);
    let received = &mut net.member(2).received;
    received.sort();
    assert_eq!(*received, [whole(30), whole(40)]);
}

/// A protocol of pieces alone: whoever is on the key receives, and nothing is said back.
#[test]
fn pieces_that_say_everything_need_no_offer() {
    let plan = plan(TOLD);
    let both = |number| endpoint(plan, options(number), 1, (2, 200));
    let mut net = Net::new(vec![both(1), both(2), both(3)]);
    net.send(60, &[0]);
    let other = net
        .member(2)
        .endpoint
        .send(whole(50), 0, None, &receivers(&[0]));
    assert_eq!(other, Ok(0));
    net.lost = vec![(1, Class::Piece, 2, 1)];
    net.settle();
    assert_eq!(net.ends(), [(0, End::Sent, None)]);
    assert!(net.is_over());
    assert!(net.log.iter().all(|put| put.1 == Class::Piece));
    // Both senders' first id is 1: whose a piece is tells them apart.
    assert_eq!(net.member(1).received, [whole(50)]);
    assert_eq!(net.member(3).received, [whole(50)]);
    net.run(5000);
    assert_eq!(net.failures(2), [(Failure::Lease, None)]);
    assert_eq!(net.failures(3), [(Failure::Lease, None)]);
}

/// The pieces of a message whose order is free are joined where they stand.
#[test]
fn pieces_in_any_order_are_joined() {
    let plan = plan(TOLD);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let piece = |at: u64| {
        let given = [
            (Role::Id, 1),
            (Role::Sender, 1),
            (Role::Offset, at),
            (Role::Total, 40),
        ];
        let mut bytes = [0; 64];
        let len =
            transfer_message::write(&plan, Class::Piece, &Numbers::of(&given), &mut bytes).unwrap();
        let chunk = whole(40).get(at as usize..at as usize + 10).unwrap();
        [&bytes[..len], chunk].concat()
    };
    for at in [20, 0, 30, 10, 10] {
        assert_eq!(receiver.receive(0, &piece(at), None, 0), Ok(()));
    }
    assert_eq!(
        receiver.next_event(),
        None,
        "what came before the first piece is none of it"
    );
    assert_eq!(receiver.receive(0, &piece(20), None, 0), Ok(()));
    let offer = Offer {
        id: 1,
        sender: Some(1),
        target: None,
        key: None,
        total: Some(40),
    };
    let received = Event::Received {
        place: 0,
        offer,
        asks: false,
    };
    assert_eq!(receiver.next_event(), Some(received));
    assert_eq!(receiver.next_event(), None);
    assert_eq!(receiver.whole(0), Some(whole(40)));
}

/// Pieces in arrival order are joined as they come: the message is whole once the bytes that
/// arrived are as many as it has, and a piece that would pass its end ends the transfer.
#[test]
fn pieces_in_arrival_order_are_joined_as_they_come() {
    let plan = plan(ARRIVING);
    let options = Options {
        piece_bytes: 30,
        ..options(2)
    };
    let mut receiver = endpoint(plan, options, 0, (2, 200));
    let piece = |id: u64, total: u64, chunk: &[u8]| {
        let given = [(Role::Id, id), (Role::Sender, 1), (Role::Total, total)];
        said(&plan, Class::Piece, &given, chunk)
    };
    for at in [0, 15, 30] {
        let chunk = &whole(40)[at..(at + 15).min(40)];
        assert_eq!(receiver.receive(0, &piece(1, 40, chunk), None, 0), Ok(()));
    }
    let offer = |id| Offer {
        id,
        sender: Some(1),
        target: None,
        key: None,
        total: Some(40),
    };
    let Some(Event::Received {
        place,
        offer: of,
        asks: false,
    }) = receiver.next_event()
    else {
        panic!("a message received");
    };
    assert_eq!(of, offer(1));
    assert_eq!(receiver.whole(place), Some(whole(40)));
    assert!(receiver.give_back(place, 0));

    // 30 bytes, then 15 more of a message of 40: the last would pass its end.
    for chunk in [&whole(40)[..30], &whole(40)[..15]] {
        assert_eq!(receiver.receive(0, &piece(2, 40, chunk), None, 0), Ok(()));
    }
    let failed = Event::Failed {
        offer: offer(2),
        why: Failure::Broken,
        reason: None,
        bytes: 30,
    };
    assert_eq!(receiver.next_event(), Some(failed));
    assert_eq!(receiver.next_event(), None);

    // A message of exactly what arrived is whole with its last piece, however the pieces fall.
    for chunk in [&whole(20)[..1], &whole(20)[1..19], &whole(20)[19..]] {
        assert_eq!(receiver.receive(0, &piece(3, 20, chunk), None, 0), Ok(()));
    }
    let Some(Event::Received { place, .. }) = receiver.next_event() else {
        panic!("a message received");
    };
    assert_eq!(receiver.whole(place), Some(whole(20)));
}

/// [`ARRIVING`], the last piece saying so in place of the message's length.
fn arriving_to_a_last() -> TransferPlan<'static> {
    let text = ARRIVING
        .replace(
            r#"{"name":"bytes","bytes":2}"#,
            r#"{"name":"end","bytes":1}"#,
        )
        .replace(r#""total":"bytes""#, r#""last":"end""#);
    plan(&text)
}

/// A piece of the message `id` of node 1 under [`arriving_to_a_last`].
fn arriving(plan: &TransferPlan<'_>, id: u64, chunk: &[u8], last: bool) -> Vec<u8> {
    let given = [
        (Role::Id, id),
        (Role::Sender, 1),
        (Role::Last, u64::from(last)),
    ];
    said(plan, Class::Piece, &given, chunk)
}

/// What `receiver` tells of: the bytes of each message received, given back at `now_ms`, and why
/// each other failed.
fn told_of_messages(receiver: &mut Endpoint<'_, '_>, now_ms: u64) -> (Vec<Vec<u8>>, Vec<Failure>) {
    let (mut received, mut failed) = (Vec::new(), Vec::new());
    while let Some(event) = receiver.next_event() {
        match event {
            Event::Received { place, .. } => {
                received.push(receiver.whole(place).expect("its bytes").to_vec());
                assert!(receiver.give_back(place, now_ms));
            }
            Event::Failed { why, .. } => failed.push(why),
            other => panic!("{other:?}"),
        }
    }
    (received, failed)
}

/// The rest of a message that failed by its silence is no message, however long it goes on: every
/// piece under its name joins nothing up to the one that says it is the last, whether the program
/// has heard of the failure or not. The message after it under the same name is whole.
#[test]
fn the_rest_of_a_silent_message_is_not_taken_for_one() {
    let plan = arriving_to_a_last();
    for told_first in [true, false] {
        let mut receiver = endpoint(plan, options(2), 0, (1, 200));
        let lease_ms = receiver.options.lease_ms;
        let hear = |receiver: &mut Endpoint<'_, '_>, chunk: &[u8], last, now_ms| {
            let piece = arriving(&plan, 7, chunk, last);
            assert_eq!(receiver.receive(0, &piece, Some(node(1)), now_ms), Ok(()));
        };
        hear(&mut receiver, b"drive, ", false, 0);
        receiver.poll(lease_ms);
        let mut failed = Vec::new();
        if told_first {
            failed = told_of_messages(&mut receiver, lease_ms).1;
        }
        // Each less than the time the name stays after the one before it.
        let mut now_ms = lease_ms;
        for last in [false, false, true] {
            now_ms += lease_ms * 2 - 1;
            receiver.poll(now_ms);
            hear(&mut receiver, b"ready", last, now_ms);
        }
        let (received, more) = told_of_messages(&mut receiver, now_ms);
        failed.extend(more);
        // Once for the message, and where the program knew by then, once for what was passed over.
        let told = vec![Failure::Lease; 1 + usize::from(told_first)];
        assert_eq!((received, failed), (vec![], told));
        hear(&mut receiver, b"stop, ", false, now_ms);
        hear(&mut receiver, b"ready", true, now_ms);
        let (received, failed) = told_of_messages(&mut receiver, now_ms);
        assert_eq!((received, failed), (vec![b"stop, ready".to_vec()], vec![]));
    }
}

/// A message sent again under the name of one that failed before its last piece came cannot be told
/// from the rest of that one, and is passed over: the program is told of a failure when its last
/// piece is, though the message after it takes the place before the program asks.
#[test]
fn a_message_passed_over_under_a_failed_name_is_told_as_a_failure() {
    let plan = arriving_to_a_last();
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let lease_ms = receiver.options.lease_ms;
    let piece = arriving(&plan, 7, b"drive, ", false);
    assert_eq!(receiver.receive(0, &piece, None, 0), Ok(()));
    receiver.poll(lease_ms);
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(told, (vec![], vec![Failure::Lease]));
    for (chunk, last) in [(b"drive, ", false), (b"ready..", true), (b"stop...", true)] {
        let piece = arriving(&plan, 7, chunk, last);
        assert_eq!(receiver.receive(0, &piece, None, lease_ms), Ok(()));
    }
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(told, (vec![b"stop...".to_vec()], vec![Failure::Lease]));
    assert_eq!(told_of_messages(&mut receiver, lease_ms), (vec![], vec![]));
}

/// What follows a failed message, in every form of a message no offer opens: a whole message sent
/// again and again, under the same name or another, by the same node or another, is each time
/// received whole or told as a failure, and never received with another's bytes. The rest of the
/// failed one is received in no form that says which piece is the last or where each is.
#[test]
fn a_message_after_a_failed_one_is_received_or_told_failed() {
    const TEXT: &[u8; 12] = b"drive, ready";
    let forms = [
        (r#""id":"id","last":"last""#, "arrival", true),
        (r#""last":"last""#, "arrival", true),
        (r#""id":"id","total":"total""#, "arrival", false),
        (r#""total":"total""#, "arrival", false),
        (
            r#""id":"id","last":"last","total":"total""#,
            "arrival",
            true,
        ),
        (r#""id":"id","total":"total","offset":"from""#, "any", true),
        (r#""total":"total","offset":"from""#, "any", true),
    ];
    for (roles, order, is_told_apart) in forms {
        let plan = plan(&format!(
            r#"{{"name":"parts","transfer":{{"layouts":{{"part":{{"record":[
                {{"name":"id","bytes":1}},{{"name":"last","bytes":1}},
                {{"name":"total","bytes":1}},{{"name":"from","bytes":1}}]}}}},
            "channels":{{"parts":{{"layout":"part","classes":{{"piece":{{"roles":{{{roles}}}}}}}}}}},
            "pieces":{{"order":"{order}"}}}}}}"#
        ));
        for (places, id, from) in [
            (1, 7, 1),
            (2, 7, 1),
            (1, 7, 3),
            (2, 7, 3),
            (1, 8, 1),
            (2, 8, 3),
        ] {
            let scene = format!("{roles}, {places} places, then {id} of {from}");
            let hear =
                |receiver: &mut Endpoint<'_, '_>, (id, from), range: Range<usize>, now_ms| {
                    for (n, chunk) in TEXT.chunks(4).enumerate().take(range.end).skip(range.start) {
                        let given = [
                            (Role::Id, id),
                            (Role::Last, u64::from(n == 2)),
                            (Role::Total, 12),
                            (Role::Offset, n as u64 * 4),
                        ];
                        let piece = said(&plan, Class::Piece, &given, chunk);
                        let heard = receiver.receive(0, &piece, Some(node(from)), now_ms);
                        assert_eq!(heard, Ok(()), "{scene}");
                    }
                };
            let failed = || {
                let mut receiver = endpoint(plan, options(2), 0, (places, 200));
                let lease_ms = receiver.options.lease_ms;
                hear(&mut receiver, (7, 1), 0..2, 0);
                receiver.poll(lease_ms);
                let told = told_of_messages(&mut receiver, lease_ms);
                assert_eq!(told, (vec![], vec![Failure::Lease]), "{scene}");
                (receiver, lease_ms)
            };
            let (mut receiver, now_ms) = failed();
            for _ in 0..4 {
                hear(&mut receiver, (id, from), 0..3, now_ms);
                let (received, failed) = told_of_messages(&mut receiver, now_ms);
                assert!(received.iter().all(|whole| whole == TEXT), "{scene}");
                assert_eq!(received.len() + failed.len(), 1, "{scene}: {failed:?}");
            }
            if is_told_apart {
                let (mut receiver, now_ms) = failed();
                hear(&mut receiver, (7, 1), 2..3, now_ms);
                let (received, _) = told_of_messages(&mut receiver, now_ms);
                assert_eq!(received, Vec::<Vec<u8>>::new(), "{scene}");
            }
        }
    }
}

/// A sender made again under another node goes on with no message of the former's: its messages
/// under the failed name are whole from the first, whether another place is free or not, and what
/// the former still sends is of none of them.
#[test]
fn a_failed_name_keeps_no_other_nodes_message_out() {
    let plan = arriving_to_a_last();
    for (places, told_first) in [(1, true), (2, true), (2, false)] {
        let mut receiver = endpoint(plan, options(2), 0, (places, 200));
        let lease_ms = receiver.options.lease_ms;
        let hear = |receiver: &mut Endpoint<'_, '_>, from, chunk: &[u8], last, now_ms| {
            let given = [(Role::Id, 7), (Role::Last, u64::from(last))];
            let piece = said(&plan, Class::Piece, &given, chunk);
            let heard = receiver.receive(0, &piece, Some(node(from)), now_ms);
            assert_eq!(heard, Ok(()));
        };
        hear(&mut receiver, 1, b"drive, ", false, 0);
        receiver.poll(lease_ms);
        let mut failed = Vec::new();
        if told_first {
            failed = told_of_messages(&mut receiver, lease_ms).1;
        }
        let mut received = Vec::new();
        for text in [*b"stop, ready", *b"left, right"] {
            hear(&mut receiver, 3, &text[..6], false, lease_ms);
            hear(&mut receiver, 1, b"on, ", false, lease_ms);
            hear(&mut receiver, 3, &text[6..], true, lease_ms);
            let told = told_of_messages(&mut receiver, lease_ms);
            received.extend(told.0);
            failed.extend(told.1);
        }
        let whole = vec![b"stop, ready".to_vec(), b"left, right".to_vec()];
        let told = (received, failed);
        assert_eq!(told, (whole, vec![Failure::Lease]), "{places} {told_first}");
    }
}

/// A name whose message failed is let go of once nothing under it was heard for twice its lease
/// since: a message that never says its last piece keeps the next one out no longer.
#[test]
fn a_failed_name_no_piece_comes_under_is_let_go_of() {
    let plan = arriving_to_a_last();
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let lease_ms = receiver.options.lease_ms;
    let piece = arriving(&plan, 7, b"drive, ", false);
    assert_eq!(receiver.receive(0, &piece, None, 0), Ok(()));
    receiver.poll(lease_ms);
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(told, (vec![], vec![Failure::Lease]));
    // Twice its lease since it failed, which is a lease after it was last heard.
    receiver.poll(lease_ms * 3 - 1);
    assert_eq!(receiver.next_due_ms(), Some(lease_ms * 3));
    receiver.poll(lease_ms * 3);
    let piece = arriving(&plan, 7, b"stop", true);
    assert_eq!(receiver.receive(0, &piece, None, lease_ms * 3), Ok(()));
    let told = told_of_messages(&mut receiver, lease_ms * 3);
    assert_eq!(told, (vec![b"stop".to_vec()], vec![]));
}

/// A failed message whose place another message was given is told by its name: its rest opens
/// nothing there either.
#[test]
fn the_rest_of_a_message_whose_place_was_given_away_is_not_taken_for_one() {
    let plan = arriving_to_a_last();
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let lease_ms = receiver.options.lease_ms;
    let hear = |receiver: &mut Endpoint<'_, '_>, id, chunk: &[u8], last| {
        let piece = arriving(&plan, id, chunk, last);
        assert_eq!(receiver.receive(0, &piece, None, lease_ms), Ok(()));
    };
    let piece = arriving(&plan, 1, b"drive, ", false);
    assert_eq!(receiver.receive(0, &piece, None, 0), Ok(()));
    receiver.poll(lease_ms);
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(told, (vec![], vec![Failure::Lease]));
    for (id, text) in [(2, b"left"), (3, b"west")] {
        hear(&mut receiver, id, text, true);
        hear(&mut receiver, 1, b"on, ", false);
        let told = told_of_messages(&mut receiver, lease_ms);
        assert_eq!(told, (vec![text.to_vec()], vec![]), "message {id}");
    }
    hear(&mut receiver, 1, b"ready", true);
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(
        told,
        (vec![], vec![Failure::Lease]),
        "its rest was passed over"
    );
    hear(&mut receiver, 1, b"stop", true);
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(
        told,
        (vec![b"stop".to_vec()], vec![]),
        "the next of its name"
    );
}

/// A message whose first piece found the one place taken is passed over to its last piece, though
/// the place is given back in between, and keeps neither the next message under its name nor one
/// under another from it.
#[test]
fn a_message_begun_while_every_place_is_taken_is_passed_over_whole() {
    let plan = arriving_to_a_last();
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let hear = |receiver: &mut Endpoint<'_, '_>, id, chunk: &[u8], last| {
        let piece = arriving(&plan, id, chunk, last);
        assert_eq!(receiver.receive(0, &piece, None, 0), Ok(()));
    };
    // Of another name, and of the name of the message the place holds.
    for (held, passed) in [(1, 2), (3, 3)] {
        hear(&mut receiver, held, b"left", true);
        hear(&mut receiver, passed, b"drive, ", false);
        let told = told_of_messages(&mut receiver, 0);
        assert_eq!(told, (vec![b"left".to_vec()], vec![]));
        hear(&mut receiver, passed, b"on, ", false);
        hear(&mut receiver, 9, b"west", true);
        let told = told_of_messages(&mut receiver, 0);
        assert_eq!(told, (vec![b"west".to_vec()], vec![]), "another's");
        hear(&mut receiver, passed, b"ready", true);
        let told = told_of_messages(&mut receiver, 0);
        assert_eq!(told, (vec![], vec![Failure::Incomplete]), "passed over");
        hear(&mut receiver, passed, b"stop", true);
        let told = told_of_messages(&mut receiver, 0);
        assert_eq!(
            told,
            (vec![b"stop".to_vec()], vec![]),
            "the next of its name"
        );
    }
}

/// A receiver of one place that remembers two failed messages, 1 by its name alone and 2 by its
/// place's, each cut short after its first piece, and its lease; the time is twice that.
fn after_two_failures(plan: TransferPlan<'static>) -> (Endpoint<'static, 'static>, u64) {
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let lease_ms = receiver.options.lease_ms;
    for (id, now_ms) in [(1, 0), (2, lease_ms)] {
        hear_at(&plan, &mut receiver, now_ms, id, b"drive, ", false);
        receiver.poll(now_ms + lease_ms);
        let told = told_of_messages(&mut receiver, now_ms + lease_ms);
        assert_eq!(told, (vec![], vec![Failure::Lease]), "message {id}");
    }
    (receiver, lease_ms)
}

/// `receiver` hears a piece of [`arriving`] at `now_ms`.
fn hear_at(
    plan: &TransferPlan<'_>,
    receiver: &mut Endpoint<'_, '_>,
    now_ms: u64,
    id: u64,
    chunk: &[u8],
    last: bool,
) {
    let piece = arriving(plan, id, chunk, last);
    assert_eq!(receiver.receive(0, &piece, None, now_ms), Ok(()));
}

/// The message after more failures than the places remember is received whole: what is lost is the
/// name of the one that failed first, whose rest is still taken for no message.
#[test]
fn a_message_after_more_failures_than_places_is_received() {
    let plan = arriving_to_a_last();
    let (mut receiver, lease_ms) = after_two_failures(plan);
    let now_ms = lease_ms * 2;
    hear_at(&plan, &mut receiver, now_ms, 3, b"stop, ", false);
    hear_at(&plan, &mut receiver, now_ms, 3, b"ready", true);
    let told = told_of_messages(&mut receiver, now_ms);
    assert_eq!(told, (vec![b"stop, ready".to_vec()], vec![]));
    // The place still remembers the second, so nothing can keep the name of the first again.
    hear_at(&plan, &mut receiver, now_ms, 1, b"on, ", false);
    hear_at(&plan, &mut receiver, now_ms, 1, b"ready", true);
    let told = told_of_messages(&mut receiver, now_ms);
    assert_eq!(told, (vec![], vec![]));
    assert_eq!(receiver.messages_lost, 1);
}

/// Once a name is lost, what comes under no known name opens nothing until the rest under the lost
/// one can come no more, and the program is told of it once a place can keep its name. The message
/// after that is whole.
#[test]
fn an_unknown_name_opens_nothing_while_the_rest_of_a_lost_one_may_come() {
    let plan = arriving_to_a_last();
    let (mut receiver, lease_ms) = after_two_failures(plan);
    let hear = |receiver: &mut Endpoint<'_, '_>, now_ms, id, chunk: &[u8], last| {
        receiver.poll(now_ms);
        hear_at(&plan, receiver, now_ms, id, chunk, last);
        told_of_messages(receiver, now_ms)
    };
    let told = hear(&mut receiver, lease_ms * 2, 3, b"west", true);
    assert_eq!(told, (vec![b"west".to_vec()], vec![]));
    // The first failed at the lease, so its name was good for one more than this.
    let begun_ms = lease_ms * 3 - 1;
    let told = hear(&mut receiver, begun_ms, 4, b"drive, ", false);
    assert_eq!(told, (vec![], vec![]));
    // Twice the lease after that piece, whose message had its name lost too.
    let over_ms = begun_ms + lease_ms * 2;
    let told = hear(&mut receiver, over_ms - 1, 5, b"left", true);
    assert_eq!(told, (vec![], vec![Failure::Incomplete]));
    let told = hear(&mut receiver, over_ms, 6, b"stop", true);
    assert_eq!(told, (vec![b"stop".to_vec()], vec![]));
    assert_eq!(receiver.messages_lost, 0);
}

/// A lost name is good for as long as it would have been kept, and no longer.
#[test]
fn a_lost_name_holds_messages_up_no_longer_than_a_kept_one() {
    let plan = arriving_to_a_last();
    for (early_ms, whole) in [(1, vec![]), (0, vec![b"stop".to_vec()])] {
        let (mut receiver, lease_ms) = after_two_failures(plan);
        hear_at(&plan, &mut receiver, lease_ms * 2, 3, b"west", true);
        let told = told_of_messages(&mut receiver, lease_ms * 2);
        assert_eq!(told, (vec![b"west".to_vec()], vec![]));
        let now_ms = lease_ms * 3 - early_ms;
        receiver.poll(now_ms);
        hear_at(&plan, &mut receiver, now_ms, 4, b"stop", true);
        let (received, _) = told_of_messages(&mut receiver, now_ms);
        assert_eq!(received, whole, "{early_ms} ms before");
    }
}

/// A message no place takes is told as a failure though its first piece is its last, and one whose
/// name no place can keep either is received in no part: its last piece alone is no message.
#[test]
fn a_message_no_place_takes_is_told_or_counted() {
    let plan = arriving_to_a_last();
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    hear_at(&plan, &mut receiver, 0, 1, b"left", true);
    hear_at(&plan, &mut receiver, 0, 2, b"west", true);
    let told = told_of_messages(&mut receiver, 0);
    assert_eq!(told, (vec![b"left".to_vec()], vec![Failure::Incomplete]));

    hear_at(&plan, &mut receiver, 0, 1, b"left", true);
    hear_at(&plan, &mut receiver, 0, 2, b"drive, ", false);
    hear_at(&plan, &mut receiver, 0, 3, b"stop, ", false);
    let told = told_of_messages(&mut receiver, 0);
    assert_eq!(told, (vec![b"left".to_vec()], vec![]));
    hear_at(&plan, &mut receiver, 0, 3, b"now", true);
    assert_eq!(told_of_messages(&mut receiver, 0), (vec![], vec![]));
    assert_eq!(receiver.messages_lost, 1);
    hear_at(&plan, &mut receiver, 0, 2, b"ready", true);
    let told = told_of_messages(&mut receiver, 0);
    assert_eq!(told, (vec![], vec![Failure::Incomplete]));
}

/// Where a sender may ask the end of a failed message, no place gives the name of one up for the
/// next message: answered by a stranger, the end would say the message is there.
#[test]
fn a_failed_name_an_end_may_ask_for_is_not_lost_to_the_next_message() {
    let plan = plan(
        r#"{"name":"closing","transfer":{
        "layouts":{"part":{"record":[
            {"name":"op","bytes":1},{"name":"id","bytes":2},{"name":"by","bytes":2},
            {"name":"for","bytes":2},{"name":"word","bytes":1}]}},
        "channels":{"parts":{"layout":"part","classes":{
            "piece":{"when":{"op":1},"roles":{"id":"id","sender":"by","last":"word"}},
            "end":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for"}},
            "end_answer":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word"}}}}},
        "pieces":{"order":"arrival"},
        "results":{"accepted":1,"not_held":2}}}"#,
    );
    let (mut receiver, lease_ms) = after_two_failures(plan);
    let now_ms = lease_ms * 2;
    hear_at(&plan, &mut receiver, now_ms, 3, b"stop", true);
    let told = told_of_messages(&mut receiver, now_ms);
    assert_eq!((told, receiver.messages_lost), ((vec![], vec![]), 1));
    let end = about(&plan, Class::End, 1);
    assert_eq!(receiver.receive(0, &end, None, now_ms), Ok(()));
    let not_held = (Class::EndAnswer, 2);
    assert_eq!(answered(&plan, &mut receiver), [not_held]);
}

/// A message the program rejects was whole, so the next piece under its name is another's.
#[test]
fn the_message_after_a_rejected_one_is_whole() {
    let plan = arriving_to_a_last();
    let judges = Options {
        judges: true,
        ..options(2)
    };
    let mut receiver = endpoint(plan, judges, 0, (1, 200));
    let hear = |receiver: &mut Endpoint<'_, '_>, chunk: &[u8], last| {
        let piece = arriving(&plan, 7, chunk, last);
        assert_eq!(receiver.receive(0, &piece, None, 0), Ok(()));
    };
    hear(&mut receiver, b"left", true);
    let Some(Event::Received { place, .. }) = receiver.next_event() else {
        panic!("a message to judge");
    };
    assert!(receiver.judge(place, Verdict::Reject(0), 0).is_ok());
    assert_eq!(
        told_of_messages(&mut receiver, 0),
        (vec![], vec![Failure::Rejected])
    );
    hear(&mut receiver, b"stop, ", false);
    hear(&mut receiver, b"ready", true);
    let Some(Event::Received { place, .. }) = receiver.next_event() else {
        panic!("the next message");
    };
    assert_eq!(receiver.whole(place), Some(&b"stop, ready"[..]));
}

/// A sender that puts on after its receiver gave its transfer up is told so again, once for what
/// comes between two puts, by the place and by the name it is remembered under; one that asked the
/// end is told by the answer to that alone.
#[test]
fn a_piece_of_a_transfer_given_up_is_answered_with_an_abort() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let lease_ms = receiver.options.lease_ms;
    let hear = |receiver: &mut Endpoint<'_, '_>, channel, sample: &[u8]| {
        let heard = receiver.receive(channel, sample, Some(node(1)), lease_ms);
        assert_eq!(heard, Ok(()));
    };
    let late = |index| {
        let given = [(Role::Id, 1), (Role::Index, index), (Role::Last, 0)];
        said(&plan, Class::Piece, &given, &whole(30)[..10])
    };
    let offer = offered(&plan, 1);
    assert_eq!(receiver.receive(0, &offer, Some(node(1)), 0), Ok(()));
    receiver.poll(lease_ms);
    let puts = [(Class::Answer, 1), (Class::Abort, 0)];
    assert_eq!(answered(&plan, &mut receiver), puts);
    let told = told_of_messages(&mut receiver, lease_ms);
    assert_eq!(told, (vec![], vec![Failure::Lease]));
    for _ in 0..2 {
        hear(&mut receiver, 1, &late(1));
        hear(&mut receiver, 1, &late(2));
        assert_eq!(answered(&plan, &mut receiver), [(Class::Abort, 0)]);
    }
    hear(&mut receiver, 0, &offered(&plan, 2));
    assert_eq!(answered(&plan, &mut receiver), [(Class::Answer, 1)]);
    hear(&mut receiver, 1, &late(1));
    hear(&mut receiver, 1, &late(2));
    assert_eq!(answered(&plan, &mut receiver), [(Class::Abort, 0)]);
}

/// What a link makes of the `n`th put on it.
type Link = fn(usize) -> Outcome;

fn has_room(_: usize) -> Outcome {
    Outcome::Sent
}

/// A sender whose session has a link to each of some nodes, told what came of each put link by
/// link, and the nodes, each an endpoint that receives.
struct Fan {
    sender: Endpoint<'static, 'static>,
    /// Each node's number, its endpoint, its link, and how many puts the link was asked to take.
    nodes: Vec<(u64, Endpoint<'static, 'static>, Link, usize)>,
    /// Each put taken: whether it was to one node, and the node it reached.
    taken: Vec<(To, u64)>,
}

impl Fan {
    fn of(plan: TransferPlan<'static>, links: &[(u64, Link)]) -> Self {
        let mut fan = Self {
            sender: endpoint(plan, options(1), 1, (1, 200)),
            nodes: Vec::new(),
            taken: Vec::new(),
        };
        for (number, link) in links {
            fan.join(plan, *number, *link);
        }
        fan
    }

    fn join(&mut self, plan: TransferPlan<'static>, number: u64, link: Link) {
        let receiver = endpoint(plan, options(number), 0, (1, 200));
        self.nodes.push((number, receiver, link, 0));
    }

    /// One put of the sender, `false` when it owes none.
    fn put(&mut self, now_ms: u64) -> bool {
        let mut out = [0; 64];
        let Some(put) = self.sender.pending(&mut out) else {
            return false;
        };
        let (to, to_node, bytes) = (put.to, put.node, put.bytes);
        let mut came = Vec::new();
        for (number, receiver, link, puts) in &mut self.nodes {
            if to == To::Node && to_node != Some(node(*number)) {
                continue;
            }
            let outcome = link(*puts);
            *puts += 1;
            if outcome == Outcome::Sent {
                self.taken.push((to, *number));
                let _ = receiver.receive(put.channel, bytes, Some(node(1)), now_ms);
            }
            came.push((Some(node(*number)), outcome));
        }
        let of = |outcome| came.iter().any(|(_, link)| *link == outcome);
        let outcome = Outcome::of_put(of(Outcome::Sent), true, of(Outcome::Later));
        let links = &mut came.into_iter();
        self.sender.settle_links(outcome, links, now_ms);
        true
    }

    /// Drive the sender at `now_ms`: every put it owes.
    fn drive(&mut self, now_ms: u64) {
        self.sender.poll(now_ms);
        while self.put(now_ms) {}
    }

    /// Drive the sender every 100 ms until `until_ms`.
    fn run(&mut self, until_ms: u64) {
        for now_ms in (0..=until_ms).step_by(100) {
            self.drive(now_ms);
        }
    }

    /// How the receivers of its message ended.
    fn ends(&mut self) -> Vec<(u64, End)> {
        let mut ends = Vec::new();
        while let Some(event) = self.sender.next_event() {
            if let Event::ReceiverEnded { receiver, end, .. } = event {
                ends.push((receiver, end));
            }
        }
        ends
    }

    /// The message the node known by `number` was handed whole.
    fn handed(&mut self, number: u64) -> Option<Vec<u8>> {
        let mut nodes = self.nodes.iter_mut();
        let (_, receiver, ..) = nodes.find(|(of, ..)| *of == number)?;
        match receiver.next_event()? {
            Event::Received { place, .. } => receiver.whole(place).map(<[u8]>::to_vec),
            _ => None,
        }
    }
}

/// The receivers known by `numbers`, whose nodes the program does not know.
fn unknowns(numbers: &[u64]) -> Vec<Receiver> {
    numbers.iter().flat_map(|number| unknown(*number)).collect()
}

/// A piece put to the key that one link had no room for is put again to the node there alone, and
/// the next waits for it: each node has the message whole, whether a piece says its place or not.
/// Turned red by a put some links took read as one all of them did (`Endpoint::settle_links`).
#[test]
fn a_piece_a_link_had_no_room_for_is_put_again_to_its_node_alone() {
    let full: Link = |put| match put {
        1..=3 => Outcome::Later,
        _ => Outcome::Sent,
    };
    for plan in [plan(TOLD), plan(ARRIVING), arriving_to_a_last()] {
        let mut fan = Fan::of(plan, &[(2, full), (3, has_room)]);
        let sent = fan.sender.send(whole(40), 0, None, &unknowns(&[2, 3]));
        assert_eq!(sent, Ok(0));
        fan.drive(0);
        assert_eq!(fan.taken.len(), 3, "the next piece waits for the node");
        assert_eq!(fan.sender.next_due_ms(), Some(500), "it is given up then");
        assert_eq!(fan.ends(), []);
        fan.run(400);
        for number in [2, 3] {
            assert_eq!(fan.handed(number).as_deref(), Some(whole(40)), "{number}");
        }
        assert!(fan.taken.contains(&(To::Node, 2)));
        assert_eq!(fan.ends(), [(2, End::Sent), (3, End::Sent)]);
    }
}

/// A node that takes none of its puts for the stall time is given up, once for the message: it is
/// put none of the pieces that follow, the others have the message whole, and the sender is told
/// of the receiver there, or of each it did not name the node of. Turned red by the pieces that
/// follow put to the key (`Endpoint::address`), or by a loss not told (`Links::may_have_lost`).
#[test]
fn a_node_given_up_is_put_no_more_of_the_message_and_is_told_of() {
    let full: Link = |put| match put {
        0 => Outcome::Sent,
        _ => Outcome::Later,
    };
    // Its link has room again, once it was given up.
    let full_for_a_time: Link = |put| match put {
        1..=7 => Outcome::Later,
        _ => Outcome::Sent,
    };
    for plan in [plan(TOLD), arriving_to_a_last()] {
        for link in [full, full_for_a_time] {
            for (to, ends) in [
                (receivers(&[2, 3]), [(2, End::Stalled), (3, End::Sent)]),
                (unknowns(&[2, 3]), [(2, End::Stalled), (3, End::Stalled)]),
            ] {
                let mut fan = Fan::of(plan, &[(2, link), (3, has_room)]);
                assert_eq!(fan.sender.send(whole(40), 0, None, &to), Ok(0));
                fan.run(2_000);
                assert_eq!(fan.handed(2), None);
                assert_eq!(fan.handed(3).as_deref(), Some(whole(40)));
                let at_2 = fan.taken.iter().filter(|(_, number)| *number == 2);
                assert_eq!(at_2.count(), 1, "the first piece alone");
                assert_eq!(fan.ends(), ends);
            }
        }
    }
}

/// A node that comes on the key after the first piece is not put the last of pieces that say no
/// place, so it hands on no message without its beginning, and the others have theirs. Turned red
/// by a last piece put to the key (`Endpoint::address`).
#[test]
fn a_node_that_comes_after_the_first_piece_is_handed_no_message() {
    let plan = arriving_to_a_last();
    for before in 1..4 {
        let mut fan = Fan::of(plan, &[(2, has_room), (3, has_room)]);
        let sent = fan.sender.send(whole(40), 0, None, &unknowns(&[2, 3]));
        assert_eq!(sent, Ok(0));
        fan.sender.poll(0);
        for _ in 0..before {
            assert!(fan.put(0));
        }
        fan.join(plan, 4, has_room);
        fan.drive(0);
        assert_eq!(fan.handed(4), None, "after {before}");
        for number in [2, 3] {
            assert_eq!(fan.handed(number).as_deref(), Some(whole(40)), "{number}");
        }
        assert_eq!(fan.ends(), [(2, End::Sent), (3, End::Sent)]);
    }
}

/// A node whose link ends and comes up again between two pieces is put nothing more of the message,
/// and its receiver is gone. Turned red by `Endpoint::listeners_gone` left out.
#[test]
fn a_node_whose_link_comes_up_again_is_put_no_more_of_the_message() {
    let mut fan = Fan::of(arriving_to_a_last(), &[(2, has_room), (3, has_room)]);
    let sent = fan.sender.send(whole(40), 0, None, &receivers(&[2, 3]));
    assert_eq!(sent, Ok(0));
    fan.sender.poll(0);
    assert!(fan.put(0));
    assert!(fan.sender.node_gone(node(2), 0));
    fan.drive(0);
    let at_2 = fan.taken.iter().filter(|(_, number)| *number == 2);
    assert_eq!(at_2.count(), 1, "the first piece alone");
    assert_eq!(fan.handed(3).as_deref(), Some(whole(40)));
    assert_eq!(fan.ends(), [(2, End::Gone), (3, End::Sent)]);
}

/// A link no node is named of that had no room cannot be put to alone: of pieces that say no place
/// the named nodes alone are put the rest, and the sender is told. Turned red by such a link passed
/// over (`Links::unnamed_came_to`).
#[test]
fn a_link_of_no_named_node_that_missed_a_piece_is_told_of() {
    let mut sender = endpoint(arriving_to_a_last(), options(1), 1, (1, 200));
    assert_eq!(sender.send(whole(20), 0, None, &unknowns(&[2, 3])), Ok(0));
    sender.poll(0);
    let mut out = [0; 64];
    for unnamed in [Outcome::Later, Outcome::Unreachable] {
        let put = sender.pending(&mut out).expect("a piece");
        let to = (put.to, put.node);
        if unnamed == Outcome::Later {
            assert_eq!(to, (To::Key, None));
        } else {
            assert_eq!(to, (To::Node, Some(node(2))));
        }
        let mut links = [(Some(node(2)), Outcome::Sent), (None, unnamed)].into_iter();
        sender.settle_links(Outcome::Sent, &mut links, 0);
    }
    assert_eq!(sender.pending(&mut out), None);
    for receiver in [2, 3] {
        let told = sender.next_event();
        let stalled = |event: &Event| {
            matches!(event, Event::ReceiverEnded { receiver: of, end: End::Stalled, .. }
                if *of == receiver)
        };
        assert!(told.as_ref().is_some_and(stalled), "{told:?}");
    }
}

/// With no id, one transfer is under way at a time, and a message kept makes the next one wait.
#[test]
fn a_protocol_with_no_id_moves_one_message_at_a_time() {
    let mut net = Net::of(ALONE, 1);
    net.lost = vec![(2, Class::EndAnswer, 0, 1)];
    net.send(30, &[2]);
    let sender = &mut net.members[0].endpoint;
    assert_eq!(
        sender.send(whole(9), 0, None, &receivers(&[2])),
        Err(SendRefused::NoRoom)
    );
    net.run(1000);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
    net.member(2).keeps = true;
    for len in [31, 32] {
        net.send(len, &[2]);
        net.settle();
    }
    assert_eq!(net.member(2).received, [whole(30), whole(31)]);
    assert_eq!(net.ends().len(), 2, "the third waits");
    assert!(net.member(2).endpoint.give_back(0, 1000));
    net.run(100);
    assert_eq!(net.member(2).received[2..], [whole(32)]);
    assert_eq!(net.ends()[2], (2, End::Released, Some(1)));
}

#[test]
fn what_cannot_be_sent_is_refused() {
    let mut net = Net::of(ASKED, 1);
    let sender = &mut net.members[0].endpoint;
    let two = receivers(&[2]);
    for (bytes, to, why) in [
        (whole(0), &[2][..], SendRefused::Empty),
        (whole(1025), &[2], SendRefused::TooLarge),
        (whole(9), &[], SendRefused::NoReceiver),
        (whole(9), &[2, 3, 2], SendRefused::SameReceiver),
        (whole(9), &[2, 3, 4, 5, 6, 7, 8, 9, 10], SendRefused::NoRoom),
        (whole(9), &[2, 0x10000], SendRefused::Unwritable),
    ] {
        assert_eq!(sender.send(bytes, 5, None, &receivers(to)), Err(why));
        assert_eq!(sender.pending(&mut [0; 64]), None, "{why:?}");
    }
    assert_eq!(
        sender.send(whole(9), 0x10000, None, &two),
        Err(SendRefused::Unwritable)
    );
    for message in 0..2 {
        assert_eq!(sender.send(whole(9), 5, None, &two), Ok(message));
    }
    assert_eq!(
        sender.send(whole(9), 5, None, &two),
        Err(SendRefused::NoRoom)
    );
}

/// `text` with each `(from, to)` of `edits`, each `from` found once.
fn edited(text: &str, edits: &[(&str, &str)]) -> &'static str {
    let mut text = String::from(text);
    for (from, to) in edits {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text = text.replace(from, to);
    }
    text.leak()
}

/// [`ASKED`] whose offers propose how long a piece is, in a cell of `bytes`, and whose answers
/// say how long it is to be when `answered`.
fn asked_sized(bytes: u8, answered: bool) -> &'static str {
    let control = format!(r#"{{"name":"ms","bytes":2}},{{"name":"chunk","bytes":{bytes}}}]}}"#);
    let control: &'static str = control.leak();
    let offer = r#""lease_ms":"ms","piece_bytes":"chunk"}}"#;
    let answer = r#""retry_ms":"ms","piece_bytes":"chunk"}}"#;
    let mut edits = vec![
        (r#"{"name":"ms","bytes":2}]}"#, control),
        (r#""lease_ms":"ms"}}"#, offer),
    ];
    if answered {
        edits.push((r#""retry_ms":"ms"}}"#, answer));
    }
    edited(ASKED, &edits)
}

/// How many bytes a sample has at most of an endpoint of `text`'s protocol with `messages` to
/// send at once, as `piece_bytes` and `put_bytes` say.
fn sample_bytes(
    text: &'static str,
    messages: usize,
    piece_bytes: usize,
    put_bytes: usize,
) -> Result<usize, NewRefused> {
    let storage = Storage {
        messages: (0..messages).map(|_| None).collect::<Vec<_>>().leak(),
        receivers: Vec::new().leak(),
        last_words: Vec::new().leak(),
        listeners: &mut [],
        places: Vec::new().leak(),
        room: Vec::new().leak(),
    };
    let options = Options {
        piece_bytes,
        put_bytes,
        ..Options::default()
    };
    Endpoint::new(plan(text), options, storage).map(|endpoint| endpoint.sample_bytes())
}

/// An endpoint is made in place only of what `fit` found fit: a refusal writes nothing in the
/// storage it was lent, and the endpoint `new_in` makes of what was admitted is the one `new`
/// makes, its places laid out and its samples as long. Turned red by a judgment that writes the
/// storage before it has judged it, or a field `new_in` writes otherwise than `new` did.
#[test]
fn an_endpoint_is_made_in_place_only_of_what_was_judged_fit() {
    let mut messages: Vec<Option<MessageSlot<'_>>> = (0..1).map(|_| None).collect();
    let mut receivers: Vec<Option<ReceiverSlot>> = (0..4).map(|_| None).collect();
    let mut last_words: Vec<Option<LastWord>> = (0..4).map(|_| None).collect();
    let mut places = no_places(2);
    let mut room = vec![0u8; 64];
    // What an endpoint before these left in a place shows who lays the places out.
    let waiting = |places: &[PlaceSlot]| places.iter().filter_map(PlaceSlot::due_ms).count();
    let storage = Storage {
        messages: &mut messages,
        receivers: &mut receivers,
        last_words: &mut last_words,
        listeners: &mut [],
        places: &mut places,
        room: &mut room,
    };
    let decides = Options {
        decides: true,
        ..options(2)
    };
    let mut former = Endpoint::new(plan(ASKED), decides, storage).expect("fit");
    let said = offered(&former.plan, 1);
    let channel = former.plan.class(Class::Offer).expect("an offer").channel;
    former
        .receive(usize::from(channel), &said, Some(node(1)), 0)
        .expect("an offer");
    assert_eq!(waiting(&places), 1);
    let stalled = Options {
        stall_ms: 0,
        ..options(1)
    };
    let storage = Storage {
        messages: &mut messages,
        receivers: &mut receivers,
        last_words: &mut last_words,
        listeners: &mut [],
        places: &mut places,
        room: &mut room,
    };
    let refused = Endpoint::fit(plan(ASKED), stalled, storage).err();
    assert_eq!(refused, Some(NewRefused::StallMs));
    assert_eq!(waiting(&places), 1, "a refusal writes nothing");
    let storage = Storage {
        messages: &mut messages,
        receivers: &mut receivers,
        last_words: &mut last_words,
        listeners: &mut [],
        places: &mut places,
        room: &mut room,
    };
    let admitted = Endpoint::fit(plan(ASKED), options(1), storage).expect("fit");
    let mut place = MaybeUninit::uninit();
    let made = Endpoint::new_in(&mut place, admitted);
    let by_value = endpoint(plan(ASKED), options(1), 1, (2, 32));
    assert_eq!(made.sample_bytes(), by_value.sample_bytes());
    assert_eq!(made.place_bytes, 32);
    assert_eq!(waiting(&places), 0, "the places are laid out");
}

#[test]
fn an_endpoint_says_how_long_its_samples_are() {
    let sends = |messages, piece_bytes| sample_bytes(ASKED, messages, piece_bytes, 1400);
    assert_eq!(sends(1, 40), Ok(45));
    assert_eq!(sends(1, 4), Ok(16), "what is said is longer than a piece");
    assert_eq!(sends(0, 40), Ok(16), "what only receives puts no piece");
    assert_eq!(sends(0, 0), Ok(16));
    assert_eq!(sends(1, 0), Ok(1400), "a piece as long as a sample holds");
    let mut net = Net::of(ASKED, 1);
    net.send(30, &[2]);
    let sender = &mut net.members[0].endpoint;
    assert_eq!(sender.pending(&mut [0; 15]), None, "no room for one");
    assert!(sender.pending(&mut [0; 16]).is_some());
}

/// A piece is no longer than a sample of `put_bytes` holds after its header (5 bytes here), nor
/// than the protocol's cells can say; every message of the protocol fits such a sample. Turned
/// red by a bound left out of `piece_bytes` in `transfer_endpoint.rs`.
#[test]
fn the_size_of_a_piece_is_bounded_by_a_sample_and_the_protocol() {
    let made =
        |messages, piece_bytes, put_bytes| sample_bytes(ASKED, messages, piece_bytes, put_bytes);
    assert_eq!(made(1, 0, 100), Ok(100));
    assert_eq!(made(1, 95, 100), Ok(100));
    assert_eq!(made(1, 96, 100), Err(NewRefused::PieceBytes));
    assert_eq!(
        made(1, 0, 15),
        Err(NewRefused::PutBytes),
        "a control message takes 16"
    );
    assert_eq!(
        made(0, 0, 15),
        Err(NewRefused::PutBytes),
        "an answer is put too"
    );
    assert_eq!(
        made(1, 0, 5),
        Err(NewRefused::PutBytes),
        "no room past a header"
    );
    assert_eq!(made(1, 5000, 0), Ok(5005), "0 puts no bound");
    assert_eq!(made(1, 0, 0), Err(NewRefused::NoPieceBytes));
    assert_eq!(made(0, 0, 0), Ok(16));
    // A size the protocol states is the size, which the options may only repeat.
    let fixed = edited(ASKED, &[(r#""size":"first""#, r#""size":20"#)]);
    assert_eq!(sample_bytes(fixed, 1, 0, 1400), Ok(25));
    assert_eq!(sample_bytes(fixed, 1, 20, 1400), Ok(25));
    assert_eq!(
        sample_bytes(fixed, 1, 10, 1400),
        Err(NewRefused::PieceBytes)
    );
    assert_eq!(sample_bytes(fixed, 1, 0, 24), Err(NewRefused::PieceBytes));
    // An offer whose cell for it holds 255 at most proposes no more.
    let narrow = asked_sized(1, true);
    assert_eq!(sample_bytes(narrow, 1, 0, 1400), Ok(260));
    assert_eq!(
        sample_bytes(narrow, 1, 256, 1400),
        Err(NewRefused::PieceBytes)
    );
}

/// A net of a sender known by 1 whose pieces are `sends` bytes at most, and a receiver known by 2
/// that takes `takes` at most.
fn sized_net(text: &'static str, sends: usize, takes: usize) -> Net {
    let plan = plan(text);
    let sender = Options {
        piece_bytes: sends,
        ..options(1)
    };
    let receiver = Options {
        piece_bytes: takes,
        ..options(2)
    };
    let sender = endpoint(plan, sender, 2, (0, 0));
    Net::new(vec![sender, endpoint(plan, receiver, 0, (1, 200))])
}

/// The receiver answers the smaller of the size offered and its own, and the sender cuts its
/// pieces as answered. Turned red by `piece_bytes_for` in `receiving.rs` answering the offer's.
#[test]
fn the_receiver_answers_how_long_a_piece_is_and_the_sender_cuts_it_so() {
    let text = asked_sized(2, true);
    for (sends, takes, pieces) in [(30, 10, 6), (10, 30, 6), (30, 0, 2), (0, 30, 2)] {
        let mut net = sized_net(text, sends, takes);
        net.send(60, &[2]);
        net.settle();
        assert_eq!(net.member(2).received, [whole(60)], "{sends} {takes}");
        assert_eq!(net.ids(Class::Piece).len(), pieces, "{sends} {takes}");
        assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
    }
}

/// An offer of pieces longer than the receiver takes, whose answer cannot say a shorter size, is
/// refused; one no longer is taken. Turned red by `piece_bytes_for` taking any offer.
#[test]
fn an_offer_of_longer_pieces_than_can_be_answered_is_refused() {
    let text = every_result(asked_sized(2, false));
    let mut net = sized_net(text, 30, 10);
    net.send(60, &[2]);
    net.settle();
    assert!(net.member(2).received.is_empty());
    assert_eq!(net.ends(), [(2, End::Refused, Some(5))]);
    let mut net = sized_net(text, 10, 30);
    net.send(60, &[2]);
    net.settle();
    assert_eq!(net.member(2).received, [whole(60)]);
}

/// Where nothing is agreed on, a piece longer than the receiver takes breaks its transfer.
/// Turned red by the length check in `join` in `receiving.rs`.
#[test]
fn a_piece_longer_than_the_receiver_takes_breaks_its_transfer() {
    let mut net = sized_net(ASKED, 30, 10);
    net.send(60, &[2]);
    net.settle();
    assert!(net.member(2).received.is_empty());
    assert_eq!(net.failures(2), [(Failure::Broken, None)]);
    assert_eq!(net.ends(), [(2, End::Aborted, Some(7))]);
}

/// Pieces placed by their offset, of a size agreed on, are each as long as the first but the
/// last; with none agreed on, a short one stands where it says. Turned red by `cut` in
/// `receiving.rs` leaving the size agreed on out.
#[test]
fn pieces_of_a_size_agreed_on_are_as_long_as_the_first() {
    let sized = edited(
        KEYED,
        &[
            (
                r#"{"name":"bytes","bytes":2}]},"#,
                r#"{"name":"bytes","bytes":2},{"name":"chunk","bytes":2}]},"#,
            ),
            (
                r#""total":"bytes"}},"#,
                r#""total":"bytes","piece_bytes":"chunk"}},"#,
            ),
            (
                r#""op":2},"roles":{"target":"about","key":"key","result":"bytes"}}"#,
                r#""op":2},"roles":{"target":"about","key":"key","result":"bytes","piece_bytes":"chunk"}}"#,
            ),
        ],
    );
    for (text, broken) in [(sized, true), (KEYED, false)] {
        let plan = plan(text);
        let mut receiver = endpoint(plan, options(2), 0, (1, 200));
        let mut out = [0; 64];
        let offer = [
            (Role::Target, 5),
            (Role::Key, 0),
            (Role::Total, 30),
            (Role::PieceBytes, 10),
        ];
        let len = transfer_message::write(&plan, Class::Offer, &Numbers::of(&offer), &mut out)
            .expect("an offer");
        let read = receiver.receive(0, &out[..len], Some(node(1)), 0);
        assert_eq!(read, Ok(()));
        for (offset, chunk) in [(0, 10), (10, 6)] {
            let given = [(Role::Target, 5), (Role::Key, 0), (Role::Offset, offset)];
            let header =
                transfer_message::write(&plan, Class::Piece, &Numbers::of(&given), &mut out);
            let end = header.expect("a piece") + chunk;
            let read = receiver.receive(1, &out[..end], Some(node(1)), 0);
            assert_eq!(read, Ok(()));
        }
        let events = core::iter::from_fn(|| receiver.next_event());
        let failed = events
            .filter(|event| {
                matches!(
                    event,
                    Event::Failed {
                        why: Failure::Broken,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(failed, usize::from(broken), "{text}");
    }
}

#[test]
fn a_payload_that_is_no_message_is_said_so() {
    let mut net = Net::of(ASKED, 1);
    let receiver = &mut net.member(2).endpoint;
    let none = receiver.receive(0, &[9; 16], None, 0);
    assert_eq!(none, Err(NoMessage::NoClass));
    let none = receiver.receive(2, &[9; 16], None, 0);
    assert_eq!(none, Err(NoMessage::NoClass));
    assert_eq!(receiver.pending(&mut [0; 64]), None);
}

#[test]
fn every_word_is_its_own() {
    let ends = End::ALL.map(End::word);
    let failures = Failure::ALL.map(Failure::word);
    for words in [&ends[..], &failures] {
        for (n, word) in words.iter().enumerate() {
            assert!(!words[..n].contains(word), "{word}");
        }
    }
}

/// A link lost ends at once what was under way with the node it reached, on both sides, and
/// nothing else.
#[test]
fn a_lost_link_ends_every_transfer_with_its_node() {
    let mut net = Net::of(ASKED, 2);
    // The answers are lost: every transfer waits, the receivers' places open.
    net.lost = vec![(2, Class::Answer, 0, 1), (3, Class::Answer, 0, 1)];
    net.send(95, &[2, 3]);
    net.settle();
    assert!(net.ends().is_empty());
    let now = net.now;
    assert!(net.members[0].endpoint.node_gone(node(2), now));
    assert!(
        !net.members[0].endpoint.node_gone(node(2), now),
        "it is over already"
    );
    assert!(
        !net.members[0].endpoint.node_gone(node(9), now),
        "none was with it"
    );
    assert!(net.member(3).endpoint.node_gone(node(1), now));
    assert!(!net.member(2).endpoint.node_gone(node(9), now));
    net.listen();
    assert_eq!(net.ends(), [(2, End::Gone, None)]);
    assert!(!net.is_over(), "receiver 3 is still waited for");
    assert_eq!(net.failures(3), [(Failure::Gone, None)]);
    assert_eq!(net.failures(2), []);
}

/// The bytes of `class` that `given` says, in `plan`'s protocol, and `chunk` after them.
fn said(plan: &TransferPlan<'_>, class: Class, given: &[(Role, u64)], chunk: &[u8]) -> Vec<u8> {
    let mut out = [0; 64];
    let len =
        transfer_message::write(plan, class, &Numbers::of(given), &mut out).expect("a message");
    [&out[..len], chunk].concat()
}

/// A message of another version of the protocol is none of this one's: an offer is passed over, a
/// piece ends its transfer for the reason `broken`, and what is said back is of this node's
/// version.
#[test]
fn a_message_of_another_version_is_passed_over_or_ends_its_transfer() {
    let plan = plan(VERSIONED);
    assert_eq!(plan.version, Some(1));
    assert_eq!(plan.reason(AbortReason::Gone), None);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let from = Some(node(1));
    let offer = |version, id| {
        let given = [
            (Role::Version, version),
            (Role::Id, id),
            (Role::Sender, 1),
            (Role::Receiver, 2),
            (Role::Target, 5),
            (Role::Key, 4),
            (Role::Total, 20),
        ];
        said(&plan, Class::Offer, &given, &[])
    };
    let piece = |version, index| {
        let given = [
            (Role::Version, version),
            (Role::Id, 1),
            (Role::Sender, 1),
            (Role::Index, index),
            (Role::Last, 0),
        ];
        said(&plan, Class::Piece, &given, &whole(20)[..10])
    };
    let mut out = [0; 64];
    let mut next = |receiver: &mut Endpoint<'static, 'static>| {
        let put = receiver.pending(&mut out)?;
        let (channel, bytes) = (put.channel, put.bytes.to_vec());
        receiver.settle(Outcome::Sent, 0);
        let message = transfer_message::read(&plan, channel, &bytes).expect("a message");
        let role = |role| message.role(role);
        Some((
            message.class,
            role(Role::Version),
            role(Role::Result),
            role(Role::Reason),
        ))
    };

    assert_eq!(receiver.receive(0, &offer(2, 1), from, 0), Ok(()));
    assert_eq!(
        next(&mut receiver),
        None,
        "an offer of another version is passed over"
    );
    assert_eq!(receiver.next_event(), None, "nothing was taken");

    assert_eq!(receiver.receive(0, &offer(1, 1), from, 0), Ok(()));
    assert_eq!(
        next(&mut receiver),
        Some((Class::Answer, Some(1), Some(1), None))
    );
    assert_eq!(receiver.receive(1, &piece(1, 0), from, 0), Ok(()));
    assert_eq!(receiver.next_event(), None);
    assert_eq!(receiver.receive(1, &piece(2, 1), from, 0), Ok(()));
    let Some(Event::Failed {
        why,
        reason,
        offer,
        bytes,
    }) = receiver.next_event()
    else {
        panic!("a failure");
    };
    assert_eq!((why, reason, bytes), (Failure::Version, None, 10));
    assert_eq!((offer.target, offer.key), (Some(5), Some(4)));
    assert_eq!(
        next(&mut receiver),
        Some((Class::Abort, Some(1), None, Some(7)))
    );
    assert_eq!(next(&mut receiver), None);
}

/// With no id, messages of one target under two keys move at once, and the same one twice waits.
#[test]
fn transfers_are_told_apart_by_their_key() {
    let plan = plan(KEYED);
    assert_eq!(
        plan.total_max,
        64 * 1024 * 1024,
        "left out, it is the most there is"
    );
    assert!(plan.tells_apart(Role::Key) && plan.tells_apart(Role::Target));
    let sender = endpoint(plan, options(1), 3, (0, 0));
    let receiver = endpoint(plan, options(2), 0, (2, 200));
    let mut net = Net::new(vec![sender, receiver]);
    let two = receivers(&[2]);
    let sender = &mut net.members[0].endpoint;
    assert_eq!(sender.send(whole(9), 5, None, &two), Err(SendRefused::Key));
    assert_eq!(sender.send(whole(30), 5, Some(1), &two), Ok(0));
    assert_eq!(sender.send(whole(40), 5, Some(2), &two), Ok(1));
    assert_eq!(
        sender.send(whole(9), 5, Some(1), &two),
        Err(SendRefused::NoRoom),
        "the same message under the same key is under way"
    );
    assert_eq!(sender.send(whole(9), 6, Some(1), &two), Ok(2));
    // Two places: the third waits until one is given back.
    net.run(5000);
    let received = &mut net.member(2).received;
    received.sort();
    assert_eq!(*received, [whole(9), whole(30), whole(40)]);
    let keys = |event: &Event| match event {
        Event::Received { offer, .. } => Some((offer.target, offer.key)),
        _ => None,
    };
    let mut keys: Vec<_> = net.member(2).events.iter().filter_map(keys).collect();
    keys.sort();
    let wanted = [(Some(5), Some(1)), (Some(5), Some(2)), (Some(6), Some(1))];
    assert_eq!(keys, wanted);
    assert!(net.is_over());

    let mut asked = Net::of(ASKED, 1);
    let sender = &mut asked.members[0].endpoint;
    let refused = sender.send(whole(9), 5, Some(1), &two);
    assert_eq!(
        refused,
        Err(SendRefused::Key),
        "its messages have no place for a key"
    );
}

/// A receiver none of whose puts the session takes for `stall_ms` ends stalled, which the program
/// is told of at once, the other receiver of the message getting the rest of it; and it is told
/// that the message is given up once the session takes its puts again. Turned red by the
/// `PeerStalled` arm of `receiver_due` in `sending.rs`, by `owed_piece` putting to a
/// receiver that waits, by a last word let go of as it is not taken (`Endpoint::said`), or by
/// one with no time to be put again at (`Endpoint::hold_up`).
#[test]
fn a_receiver_none_of_whose_puts_is_taken_ends_stalled() {
    let mut net = Net::of(ASKED, 2);
    net.stuck = vec![(3, Class::Piece), (3, Class::Abort)];
    net.send(60, &[2, 3]);
    net.run(499);
    assert!(net.ends().is_empty());
    assert_eq!(net.members[0].endpoint.next_due_ms(), Some(500));
    net.run(1000);
    assert_eq!(
        net.ends(),
        [(3, End::Stalled, Some(1)), (2, End::Released, Some(1))]
    );
    assert_eq!(net.member(2).received, [whole(60)]);
    assert!(net.member(3).received.is_empty());
    assert!(net.is_over());
    assert_eq!(net.ids(Class::Abort).len(), 0, "the abort was not taken");
    net.stuck.clear();
    net.run(10);
    assert_eq!(net.ids(Class::Abort).len(), 1, "put once it is taken");
    net.drive();
    assert_eq!(net.ids(Class::Abort).len(), 1, "and once");
    assert!(net.is_over());
}

/// What the sender of `net` put from the `from`th put of the net on, puts alike in a row as one.
fn said_from(net: &Net, from: usize) -> Vec<(Class, u64)> {
    let mut said: Vec<_> = net.log[from..]
        .iter()
        .filter(|(who, ..)| *who == 1)
        .map(|&(_, class, id)| (class, id))
        .collect();
    said.dedup();
    said
}

/// A receiver whose last message was given up unheard hears of that before it is offered the next
/// one, which goes through once the session takes its puts, and stalls as any does while it takes
/// none. Turned red by an offer that goes ahead of the word (`Endpoint::last_word_put`), by a next
/// message that waits for it without an end, or by one that is given the id the word names.
#[test]
fn a_last_word_not_taken_goes_before_the_next_offer() {
    let mut net = Net::of(ASKED, 2);
    net.stuck = vec![(3, Class::Piece), (3, Class::Abort)];
    net.send(60, &[3]);
    net.run(600);
    assert_eq!(net.ends(), [(3, End::Stalled, Some(1))]);
    assert!(net.is_over());
    let former = net.ids(Class::Offer);
    let before = net.log.len();
    net.send(40, &[3]);
    net.drive();
    assert_eq!(said_from(&net, before), [], "nothing before the last word");
    net.run(1200);
    assert_eq!(net.ends()[1..], [(3, End::Stalled, None)], "none was taken");
    assert!(net.is_over());
    net.send(20, &[3]);
    net.stuck.clear();
    net.drive();
    net.run(1300);
    assert_eq!(net.member(3).received, [whole(20)]);
    assert_eq!(net.ends()[2..], [(3, End::Released, Some(1))]);
    let said = said_from(&net, before);
    assert_eq!(said[0], (Class::Abort, former[0]));
    assert_eq!(said[1].0, Class::Offer);
    assert_ne!(said[1].1, former[0]);
    let aborts = said.iter().filter(|(class, _)| *class == Class::Abort);
    assert_eq!(aborts.count(), 1, "the second message was never offered");
}

/// The word kept for a receiver ends with the link to its node, and one for a receiver at another
/// node does not hold its offers up. Turned red by `Endpoint::receivers_gone` leaving the word, or
/// by a word that is for every receiver (`LastWord::is_for`).
#[test]
fn a_last_word_not_taken_ends_with_its_link_and_holds_no_other_up() {
    let mut net = Net::of(ASKED, 2);
    net.stuck = vec![(3, Class::Piece), (3, Class::Abort)];
    net.send(60, &[3]);
    net.run(600);
    assert_eq!(net.ends(), [(3, End::Stalled, Some(1))]);
    net.send(40, &[2]);
    net.run(700);
    assert_eq!(net.member(2).received, [whole(40)]);
    assert_eq!(net.ends()[1..], [(2, End::Released, Some(1))]);
    let now = net.now;
    net.members[0].endpoint.node_gone(node(3), now);
    net.stuck.clear();
    net.drive();
    assert_eq!(net.ids(Class::Abort).len(), 0, "no link to say it on");
}

/// A put the session takes before `stall_ms` is over keeps its receiver. Turned red by
/// `Endpoint::poll` not letting a receiver that waits be put to again.
#[test]
fn a_receiver_whose_puts_are_taken_again_in_time_goes_on() {
    let mut net = Net::of(ASKED, 1);
    net.stuck = vec![(2, Class::Piece)];
    net.send(60, &[2]);
    net.run(450);
    net.stuck.clear();
    net.drive();
    net.run(1000);
    assert_eq!(net.member(2).received, [whole(60)]);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

/// An endpoint that would give up a receiver at once is refused.
#[test]
fn a_stall_of_no_time_is_refused() {
    let storage = Storage {
        messages: Vec::new().leak(),
        receivers: Vec::new().leak(),
        last_words: Vec::new().leak(),
        listeners: &mut [],
        places: Vec::new().leak(),
        room: Vec::new().leak(),
    };
    let options = Options {
        stall_ms: 0,
        ..Options::default()
    };
    let made = Endpoint::new(plan(ASKED), options, storage).map(|_| ());
    assert_eq!(made, Err(NewRefused::StallMs));
}

/// `text` whose results name every word of the table: `unsupported` 4, `invalid_size` 5 and
/// `invalid_parameter` 6 besides `accepted` 1, `busy` 2, `no_room` 3 and `not_held` 9.
fn every_result(text: &str) -> &'static str {
    edited(
        text,
        &[(
            r#""results":{"accepted":1,"busy":2,"no_room":3,"not_held":9}"#,
            r#""results":{"accepted":1,"busy":2,"no_room":3,"not_held":9,"unsupported":4,
                "invalid_size":5,"invalid_parameter":6}"#,
        )],
    )
}

/// The result and the room a receiver of `text`'s protocol, made as `options` says with a place of
/// `place_bytes`, answers an offer of `given` with where the program says `admission`; `None`
/// when it answers nothing.
fn answer_to(
    text: &'static str,
    options: Options,
    place_bytes: usize,
    given: &[(Role, u64)],
    admission: Admission,
) -> Option<(Option<u64>, Option<u64>)> {
    let plan = plan(text);
    let options = Options {
        decides: true,
        ..options
    };
    let mut receiver = endpoint(plan, options, 0, (1, place_bytes));
    let offer = said(&plan, Class::Offer, given, &[]);
    let read = receiver.receive(0, &offer, Some(node(1)), 0);
    assert_eq!(read, Ok(()));
    if let Some(Event::Offered { place, .. }) = receiver.next_event() {
        assert!(receiver.admit(place, admission, 0));
    }
    let mut out = [0; 64];
    let put = receiver.pending(&mut out)?;
    let (channel, bytes) = (put.channel, put.bytes.to_vec());
    let message = transfer_message::read(&plan, channel, &bytes).expect("a message");
    assert_eq!(message.class, Class::Answer);
    Some((message.role(Role::Result), message.role(Role::Room)))
}

/// An offer of `total` bytes from 1 to 2, of pieces of `piece_bytes` where that is some.
fn offer_of(total: u64, piece_bytes: Option<u64>) -> Vec<(Role, u64)> {
    let mut given = vec![
        (Role::Id, 1),
        (Role::Sender, 1),
        (Role::Receiver, 2),
        (Role::Target, 5),
        (Role::Total, total),
    ];
    given.extend(piece_bytes.map(|bytes| (Role::PieceBytes, bytes)));
    given
}

/// Each cause the program refuses an offer for is answered with its own result, `no_room` with
/// the room the program says, and a result the protocol does not name is not said at all. Turned
/// red by `offered` in `receiving.rs` answering one result for every cause.
#[test]
fn each_refusal_is_answered_with_the_result_of_its_cause() {
    let every = every_result(ASKED);
    let roomy = edited(
        every,
        &[(
            r#""retry_ms":"ms"}}"#,
            r#""retry_ms":"ms","room":"bytes"}}"#,
        )],
    );
    let offer = offer_of(30, None);
    let answer = |text, admission| answer_to(text, options(2), 200, &offer, admission);
    for (refusal, result, room) in [
        (Refusal::NoRoom { room: 77 }, 3, 77),
        (Refusal::Busy, 2, 200),
        (Refusal::Unsupported, 4, 200),
        (Refusal::InvalidSize, 5, 200),
        (Refusal::InvalidParameter, 6, 200),
    ] {
        let answered = answer(roomy, Admission::Refuse(refusal));
        assert_eq!(answered, Some((Some(result), Some(room))), "{refusal:?}");
        assert_eq!(plan(roomy).result_of(result), Some(refusal.result()));
    }
    let taken = answer(roomy, Admission::Take).map(|(result, _)| result);
    assert_eq!(taken, Some(Some(1)));
    let unnamed = answer(ASKED, Admission::Refuse(Refusal::Unsupported));
    assert_eq!(unnamed, None, "the protocol names no `unsupported`");
}

/// An endpoint of no places takes no message whatever is offered, so it answers `unsupported`,
/// which its sender ends on, and not `busy`, which has it ask again; CONTROL: one place takes it.
#[test]
fn an_endpoint_that_only_sends_refuses_what_it_is_offered_for_good() {
    let every = every_result(ASKED);
    let result = |places, given: &[(Role, u64)]| {
        let plan = plan(every);
        let mut receiver = endpoint(plan, options(2), 0, (places, 200));
        let offer = said(&plan, Class::Offer, given, &[]);
        assert_eq!(receiver.receive(0, &offer, Some(node(1)), 0), Ok(()));
        let mut out = [0; 64];
        let put = receiver.pending(&mut out)?;
        let (channel, bytes) = (put.channel, put.bytes.to_vec());
        let message = transfer_message::read(&plan, channel, &bytes).expect("a message");
        assert_eq!(message.class, Class::Answer);
        message.role(Role::Result)
    };
    for total in [0, 30, 201] {
        assert_eq!(result(0, &offer_of(total, None)), Some(4), "{total} bytes");
    }
    assert_eq!(result(1, &offer_of(30, None)), Some(1), "CONTROL");
}

/// What a receiver cannot take is refused for its cause before the program is asked: a message or
/// pieces of no bytes break the protocol; one longer than a place, in more pieces than an index
/// counts, or of longer pieces than the receiver takes where its answer cannot say a shorter size,
/// can never be taken. Turned red by a cause changed in `open`, `counts` or `piece_bytes_for` in
/// `receiving.rs`.
#[test]
fn what_cannot_be_taken_is_refused_for_its_cause() {
    let every = every_result(ASKED);
    let result = |text, options, place, given: &[(Role, u64)]| {
        let answered = answer_to(text, options, place, given, Admission::Take);
        answered.and_then(|(result, _)| result)
    };
    assert_eq!(result(every, options(2), 200, &offer_of(0, None)), Some(6));
    assert_eq!(
        result(every, options(2), 200, &offer_of(201, None)),
        Some(5)
    );
    assert_eq!(
        result(every, options(2), 200, &offer_of(200, None)),
        Some(1)
    );
    // Pieces of 2 bytes whose index counts to 255 at most: 512 bytes.
    let counted = edited(
        every,
        &[
            (r#""size":"first""#, r#""size":2"#),
            (r#"{"name":"at","bytes":2}"#, r#"{"name":"at","bytes":1}"#),
        ],
    );
    let any_size = Options {
        piece_bytes: 0,
        ..options(2)
    };
    assert_eq!(
        result(counted, any_size, 1000, &offer_of(512, None)),
        Some(1)
    );
    assert_eq!(
        result(counted, any_size, 1000, &offer_of(513, None)),
        Some(5)
    );
    // Offers that propose a size of a piece, answered or not.
    let answered = every_result(asked_sized(2, true));
    let unanswered = every_result(asked_sized(2, false));
    let sized = |bytes| offer_of(30, Some(bytes));
    assert_eq!(result(answered, options(2), 200, &sized(0)), Some(6));
    assert_eq!(
        result(answered, options(2), 200, &sized(30)),
        Some(1),
        "cut to 10"
    );
    assert_eq!(result(unanswered, options(2), 200, &sized(30)), Some(5));
    assert_eq!(result(unanswered, options(2), 200, &sized(10)), Some(1));
}

/// A receiver's end says the result of its answer: the cause of a refusal, `accepted` for one that
/// took the message, nothing for one that answered none. Turned red by `answered` in
/// `sending.rs` keeping no result word.
#[test]
fn a_receivers_end_says_the_result_of_its_answer() {
    let every = every_result(ASKED);
    let mut net = Net::of(every, 3);
    net.member(3).admissions = vec![Admission::Refuse(Refusal::Unsupported)];
    net.lost = vec![(4, Class::Answer, 0, usize::MAX)];
    net.send(30, &[2, 3, 4]);
    net.run(10_000);
    let answers = net.members[0]
        .events
        .iter()
        .filter_map(|event| match event {
            Event::ReceiverEnded {
                receiver,
                end,
                answer,
                ..
            } => Some((*receiver, *end, *answer)),
            _ => None,
        });
    let mut answers: Vec<_> = answers.collect();
    answers.sort_by_key(|(receiver, _, _)| *receiver);
    assert_eq!(
        answers,
        [
            (2, End::Released, Some(OfferResult::Accepted)),
            (3, End::Refused, Some(OfferResult::Unsupported)),
            (4, End::Unanswered, None),
        ]
    );
}

/// A receiver of ASKED's protocol, known by 2, whose program judges what is offered, with `places`
/// places of 200 bytes.
fn judging(places: usize) -> (TransferPlan<'static>, Endpoint<'static, 'static>) {
    let plan = plan(ASKED);
    let options = Options {
        decides: true,
        ..options(2)
    };
    (plan, endpoint(plan, options, 0, (places, 200)))
}

/// An offer of ASKED's protocol of the transfer `id` of 30 bytes, from 1 to 2.
fn offered(plan: &TransferPlan<'_>, id: u64) -> Vec<u8> {
    let given = [
        (Role::Id, id),
        (Role::Sender, 1),
        (Role::Receiver, 2),
        (Role::Target, 5),
        (Role::Total, 30),
    ];
    said(plan, Class::Offer, &given, &[])
}

/// What `endpoint` puts now: the class of each, its result and the time it says to ask again in.
fn answers(
    plan: &TransferPlan<'_>,
    endpoint: &mut Endpoint<'_, '_>,
) -> Vec<(Class, Option<u64>, Option<u64>)> {
    let mut out = [0; 1400];
    let mut put = Vec::new();
    while let Some(sample) = endpoint.pending(&mut out) {
        let (channel, bytes) = (sample.channel, sample.bytes.to_vec());
        endpoint.settle(Outcome::Sent, 0);
        let message = transfer_message::read(plan, channel, &bytes).expect("a message");
        let role = |role| message.role(role);
        put.push((message.class, role(Role::Result), role(Role::RetryMs)));
    }
    put
}

/// A message of ASKED's protocol of `class` about the transfer `id` from 1 to 2.
fn about(plan: &TransferPlan<'_>, class: Class, id: u64) -> Vec<u8> {
    let given = [(Role::Id, id), (Role::Sender, 1), (Role::Receiver, 2)];
    said(plan, class, &given, &[])
}

/// The classes and results of what `endpoint` puts now, each as often as it does.
fn answered(plan: &TransferPlan<'_>, endpoint: &mut Endpoint<'_, '_>) -> Vec<(Class, u64)> {
    let put = answers(plan, endpoint).into_iter();
    let mut put: Vec<_> = put
        .map(|(class, result, _)| (class, result.unwrap_or(0)))
        .collect();
    put.sort_unstable();
    put
}

/// `takes` of what `count` times `answer` and then `rest` times `other` say.
fn both(answer: (Class, u64), count: usize, other: (Class, u64), rest: usize) -> Vec<(Class, u64)> {
    [vec![answer; count], vec![other; rest]].concat()
}

/// However many offers come between two drives, each is answered: as many taken as there are places,
/// the rest told the receiver is busy, up to every id of the protocol. Turned red by the answers of
/// a fixed number of slots, whose ninth was dropped.
#[test]
fn every_offer_of_one_turn_is_answered() {
    for (offers, places) in [(9, 1), (10, 1), (10, 10), (16, 4), (16, 15), (16, 16)] {
        let plan = plan(ASKED);
        let mut receiver = endpoint(plan, options(2), 0, (places, 200));
        for id in 0..offers {
            let offer = offered(&plan, id);
            assert_eq!(receiver.receive(0, &offer, Some(node(1)), 0), Ok(()));
        }
        let busy = usize::try_from(offers).expect("a count") - places;
        let wanted = both((Class::Answer, 1), places, (Class::Answer, 2), busy);
        let put = answered(&plan, &mut receiver);
        assert_eq!(put, wanted, "{offers} offers, {places} places");
    }
}

/// Every transfer given up in one turn is said so to its sender, whoever gave it up: the program,
/// its silence, a piece that breaks the protocol, the sender itself; and so is each taken, refused
/// or kept by the program's word. Turned red as the offers' test is.
#[test]
fn every_word_of_one_turn_on_a_transfer_is_said() {
    let plan = plan(ASKED);
    let from = Some(node(1));
    let taken = |options| {
        let mut receiver = endpoint(plan, options, 0, (16, 200));
        for id in 0..16 {
            assert_eq!(receiver.receive(0, &offered(&plan, id), from, 0), Ok(()));
        }
        receiver
    };
    let mut receiver = taken(options(2));
    assert_eq!(answered(&plan, &mut receiver), [(Class::Answer, 1); 16]);
    for id in 0..16 {
        assert!(receiver.cancel_received(id, Some(1), 7, 0));
    }
    assert_eq!(answered(&plan, &mut receiver), [(Class::Abort, 0); 16]);

    let mut receiver = taken(options(2));
    assert_eq!(answered(&plan, &mut receiver).len(), 16);
    receiver.poll(5_000);
    assert_eq!(answered(&plan, &mut receiver), [(Class::Abort, 0); 16]);

    let mut receiver = taken(options(2));
    assert_eq!(answered(&plan, &mut receiver).len(), 16);
    for id in 0..16 {
        // The second piece, which the first is before.
        let given = [(Role::Id, id), (Role::Index, 1)];
        let piece = said(&plan, Class::Piece, &given, &[0; 10]);
        assert_eq!(receiver.receive(1, &piece, from, 0), Ok(()));
    }
    assert_eq!(answered(&plan, &mut receiver), [(Class::Abort, 0); 16]);

    let mut receiver = taken(options(2));
    for id in 0..16 {
        let abort = about(&plan, Class::Abort, id);
        assert_eq!(receiver.receive(0, &abort, from, 0), Ok(()));
    }
    let wanted = both((Class::Answer, 1), 16, (Class::AbortAnswer, 0), 16);
    assert_eq!(answered(&plan, &mut receiver), wanted);

    let decides = Options {
        decides: true,
        ..options(2)
    };
    let mut receiver = taken(decides);
    let mut refuse = false;
    while let Some(Event::Offered { place, .. }) = receiver.next_event() {
        let admission = match refuse {
            true => Admission::Refuse(Refusal::NoRoom { room: 1 }),
            false => Admission::Take,
        };
        refuse = !refuse;
        assert!(receiver.admit(place, admission, 0));
    }
    let wanted = both((Class::Answer, 1), 8, (Class::Answer, 3), 8);
    assert_eq!(answered(&plan, &mut receiver), wanted);
}

/// Of messages sent at once to one receiver, each end driven every `every` ms and the samples of a
/// turn handed over together, as many are received whole as there are places, and the sender of each
/// other one hears that the receiver is busy: none goes unanswered. Turned red as the offers' test
/// is, whose ninth answer is the one that takes the message where there is one place.
#[test]
fn messages_sent_at_once_are_received_or_told_the_receiver_is_busy() {
    for (messages, places, every) in [
        (9, 1, 1),
        (9, 1, 10),
        (9, 1, 50),
        (10, 1, 10),
        (10, 10, 1),
        (10, 10, 10),
        (10, 10, 50),
        (16, 9, 10),
    ] {
        let plan = plan(ASKED);
        let asks_once = Options {
            offers: 1,
            busy_retries: 0,
            ..options(1)
        };
        let mut sender = endpoint(plan, asks_once, messages, (0, 0));
        let mut receiver = endpoint(plan, options(2), 0, (places, 200));
        for _ in 0..messages {
            sender
                .send(whole(100), 5, None, &receivers(&[2]))
                .expect("sent");
        }
        let (mut ends, mut now) = (Vec::new(), 0);
        while ends.len() < messages {
            assert!(now < 20_000, "{messages}, {places}, {every}: {ends:?}");
            sender.poll(now);
            hand_over(&mut sender, &mut receiver, 1, now);
            receiver.poll(now);
            hand_over(&mut receiver, &mut sender, 2, now);
            while let Some(event) = receiver.next_event() {
                if let Event::Received { place, .. } = event {
                    assert_eq!(receiver.whole(place), Some(whole(100)));
                    assert!(receiver.give_back(place, now));
                }
            }
            while let Some(event) = sender.next_event() {
                if let Event::ReceiverEnded { end, answer, .. } = event {
                    ends.push((end, answer));
                }
            }
            now += every;
        }
        let of = |end, answer| ends.iter().filter(|e| **e == (end, Some(answer))).count();
        assert_eq!(
            (
                of(End::Released, OfferResult::Accepted),
                of(End::Refused, OfferResult::Busy)
            ),
            (places, messages - places),
            "{messages}, {places}, {every}: {ends:?}"
        );
    }
}

/// Everything `from`, the node known by `number`, puts now, handed to `to`.
fn hand_over(from: &mut Endpoint<'_, '_>, to: &mut Endpoint<'_, '_>, number: u64, now: u64) {
    let mut out = [0; 1400];
    while let Some(put) = from.pending(&mut out) {
        let read = to.receive(put.channel, put.bytes, Some(node(number)), now);
        assert_eq!(read, Ok(()));
        from.settle(Outcome::Sent, now);
    }
}

/// An answer the session had no room for is put again after the next poll, one a place owes and one
/// of no place alike, and once: it is not lost, and the endpoint says when to poll it for them.
/// Turned red by `settle` letting go of an answer whatever came of it.
#[test]
fn an_answer_the_session_had_no_room_for_is_put_again() {
    let plan = plan(ASKED);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    for id in [1, 2, 3] {
        assert_eq!(
            receiver.receive(0, &offered(&plan, id), Some(node(1)), 0),
            Ok(())
        );
    }
    let mut out = [0; 1400];
    for turn in 0..3 {
        receiver.poll(turn);
        let mut held_up = 0;
        while receiver.pending(&mut out).is_some() {
            receiver.settle(Outcome::Later, turn);
            held_up += 1;
        }
        assert_eq!(held_up, 3, "each is tried once a turn");
        assert_eq!(receiver.next_due_ms(), Some(turn + 10));
    }
    receiver.poll(3);
    let wanted = both((Class::Answer, 1), 1, (Class::Answer, 2), 2);
    assert_eq!(answered(&plan, &mut receiver), wanted);
    receiver.poll(4);
    assert_eq!(answered(&plan, &mut receiver), []);
}

/// The words a place owes are put in the order they came to be owed, the later of two answers to one
/// question alone, and one owed again while its put is on its way is put again. Turned red by an
/// answer kept for each time the end is asked for.
#[test]
fn the_words_of_a_place_are_said_in_their_order() {
    let plan = plan(ASKED);
    let from = Some(node(1));
    let classes = |receiver: &mut Endpoint<'_, '_>| {
        let put = answers(&plan, receiver).into_iter();
        put.map(|(class, ..)| class).collect::<Vec<_>>()
    };
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    assert!(receiver.cancel_received(1, Some(1), 7, 0));
    let end = about(&plan, Class::End, 1);
    for _ in 0..2 {
        assert_eq!(receiver.receive(0, &end, from, 0), Ok(()));
    }
    assert_eq!(
        classes(&mut receiver),
        [Class::Answer, Class::Abort, Class::EndAnswer]
    );

    let mut out = [0; 1400];
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    assert!(receiver.pending(&mut out).is_some());
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    receiver.settle(Outcome::Sent, 0);
    assert_eq!(classes(&mut receiver), [Class::Answer]);
    assert_eq!(classes(&mut receiver), []);
}

/// A place given to another transfer before the word it owed was put still has it said, of the
/// transfer it was of.
#[test]
fn a_place_taken_over_still_says_what_it_owed() {
    let (plan, mut receiver) = judging(1);
    let from = Some(node(1));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    let Some(Event::Offered { place, .. }) = receiver.next_event() else {
        panic!("an offer to judge");
    };
    let refused = Admission::Refuse(Refusal::NoRoom { room: 1 });
    assert!(receiver.admit(place, refused, 0));
    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 0), Ok(()));
    assert!(matches!(
        receiver.next_event(),
        Some(Event::Offered { offer, .. }) if offer.id == 2
    ));
    assert!(receiver.admit(place, Admission::Take, 0));
    let mut out = [0; 1400];
    let mut put = Vec::new();
    while let Some(sample) = receiver.pending(&mut out) {
        let message = transfer_message::read(&plan, sample.channel, sample.bytes);
        let message = message.expect("a message");
        put.push((message.role(Role::Id), message.role(Role::Result)));
        receiver.settle(Outcome::Sent, 0);
    }
    assert_eq!(put, [(Some(1), Some(3)), (Some(2), Some(1))]);
}

/// Offers that come faster than they are answered break no transfer a place names: its pieces and
/// its end are taken with no room left for an answer, and it is received whole and told so. Each
/// offer of the flood is told the receiver is busy, or counted as one that no answer was put to.
#[test]
fn a_flood_of_offers_breaks_no_transfer_a_place_names() {
    let plan = plan(edited(ASKED, &[(r#""width":4"#, r#""width":16"#)]));
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let hand = |receiver: &mut Endpoint<'_, '_>, channel, bytes: &[u8]| {
        let read = receiver.receive(channel, bytes, Some(node(1)), 0);
        assert_eq!(read, Ok(()));
    };
    hand(&mut receiver, 0, &offered(&plan, 1));
    assert_eq!(answered(&plan, &mut receiver), [(Class::Answer, 1)]);
    let mut offers = 0;
    let mut flood = |receiver: &mut Endpoint<'_, '_>| {
        for _ in 0..200 {
            offers += 1;
            hand(receiver, 0, &offered(&plan, 1 + offers));
        }
    };
    flood(&mut receiver);
    for (index, chunk) in whole(30).chunks(10).enumerate() {
        assert!(receiver.answers_full());
        let last = u64::from(index == 2);
        let given = [
            (Role::Id, 1),
            (Role::Index, index as u64),
            (Role::Last, last),
        ];
        hand(&mut receiver, 1, &said(&plan, Class::Piece, &given, chunk));
        flood(&mut receiver);
    }
    hand(&mut receiver, 0, &about(&plan, Class::End, 1));
    let Some(Event::Received { place, .. }) = receiver.next_event() else {
        panic!("the message, whole");
    };
    assert_eq!(receiver.whole(place), Some(whole(30)));
    assert!(
        receiver.answers_lost > 0,
        "more offers than there is room for"
    );
    let busy = offers as usize - receiver.answers_lost as usize;
    let wanted = both((Class::Answer, 2), busy, (Class::EndAnswer, 1), 1);
    assert_eq!(answered(&plan, &mut receiver), wanted);
}

/// More answers of no place than the endpoint has room for are none of them lost to a caller that
/// puts one at once each time there may be no room for the next. Turned red by `answers_full`
/// never saying so.
#[test]
fn answers_past_the_room_for_them_are_put_as_they_come() {
    let wide = edited(ASKED, &[(r#""width":4"#, r#""width":16"#)]);
    let plan = plan(wide);
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    let mut out = [0; 1400];
    let (mut put, mut at_once) = (Vec::new(), 0);
    let id_of = |sample: &Put<'_>| {
        let message = transfer_message::read(&plan, sample.channel, sample.bytes);
        message.expect("a message").role(Role::Id)
    };
    for id in 0..300 {
        assert_eq!(
            receiver.receive(0, &offered(&plan, id), Some(node(1)), 0),
            Ok(())
        );
        if receiver.answers_full() {
            // A put of the drive's on its way: it is not the one taken out.
            let first = receiver.pending(&mut out).map(|sample| id_of(&sample));
            let last = receiver.answer_now(&mut out).map(|sample| id_of(&sample));
            assert!(last.is_some() && last != first);
            put.extend(last);
            at_once += 1;
        }
        assert!(!receiver.answers_full());
    }
    assert!((1..300).contains(&at_once), "{at_once} of 300");
    assert_eq!(receiver.answers_lost, 0);
    while let Some(sample) = receiver.pending(&mut out) {
        put.push(id_of(&sample));
        receiver.settle(Outcome::Sent, 0);
    }
    assert_eq!(receiver.answer_now(&mut out).map(|put| put.class), None);
    put.sort_unstable();
    let every: Vec<_> = (0..300).map(Some).collect();
    assert_eq!(put, every);
}

/// A transfer offered where the program judges holds its place and is answered only once the
/// program says: the same offer again is not answered, another finds no place and is answered
/// busy, and what the program said is said once. Turned red by `open` in `receiving.rs` taking
/// what it should ask of the program, or by `admit` taking a word twice.
#[test]
fn a_transfer_offered_waits_for_the_programs_word() {
    let (plan, mut receiver) = judging(1);
    let from = Some(node(1));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    assert_eq!(answers(&plan, &mut receiver), [], "nothing until it says");
    let Some(Event::Offered {
        place,
        offer,
        asks: true,
    }) = receiver.next_event()
    else {
        panic!("an offer to judge");
    };
    assert_eq!(
        (offer.id, offer.sender, offer.total),
        (1, Some(1), Some(30))
    );
    assert_eq!(receiver.next_event(), None, "told once");

    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 100), Ok(()));
    assert_eq!(answers(&plan, &mut receiver), [], "the same offer again");
    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 100), Ok(()));
    let busy = (Class::Answer, Some(2), Some(100));
    assert_eq!(
        answers(&plan, &mut receiver),
        [busy],
        "no place for another"
    );

    assert!(
        !receiver.admit(place + 1, Admission::Take, 200),
        "no such place"
    );
    assert!(receiver.admit(place, Admission::Take, 200));
    let said = answers(&plan, &mut receiver);
    let said: Vec<_> = said
        .iter()
        .map(|(class, result, _)| (*class, *result))
        .collect();
    assert_eq!(said, [(Class::Answer, Some(1))]);
    assert!(!receiver.admit(place, Admission::Take, 200), "it has said");
    assert_eq!(receiver.next_due_ms(), Some(5200), "the transfer's lease");
}

/// A transfer the program does not judge in its time is answered busy, with the time to ask again
/// in, and its place is free: the offer made again is judged anew. Turned red by `place_due` in
/// `receiving.rs` leaving a place to a transfer no one judges.
#[test]
fn a_transfer_not_judged_in_time_is_answered_busy() {
    let (plan, mut receiver) = judging(1);
    let from = Some(node(1));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 1000), Ok(()));
    let Some(Event::Offered { place, .. }) = receiver.next_event() else {
        panic!("an offer to judge");
    };
    assert_eq!(receiver.next_due_ms(), Some(1500));
    receiver.poll(1499);
    assert_eq!(answers(&plan, &mut receiver), []);
    receiver.poll(1500);
    let busy = (Class::Answer, Some(2), Some(100));
    assert_eq!(answers(&plan, &mut receiver), [busy]);
    assert!(
        !receiver.admit(place, Admission::Take, 1500),
        "its time is over"
    );
    assert_eq!(receiver.next_due_ms(), None);

    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 1600), Ok(()));
    let again = receiver.next_event();
    assert!(matches!(again, Some(Event::Offered { asks: true, .. })));
    assert_eq!(receiver.next_due_ms(), Some(2100));
}

/// A transfer the program refuses is answered for its cause and its place is free for the next.
/// Turned red by `admit` leaving the place held after a refusal.
#[test]
fn a_transfer_the_program_refuses_frees_its_place() {
    let (plan, mut receiver) = judging(1);
    let from = Some(node(1));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    let Some(Event::Offered { place, .. }) = receiver.next_event() else {
        panic!("an offer to judge");
    };
    let refusal = Admission::Refuse(Refusal::NoRoom { room: 0 });
    assert!(receiver.admit(place, refusal, 0));
    let said = answers(&plan, &mut receiver);
    let said: Vec<_> = said
        .iter()
        .map(|(class, result, _)| (*class, *result))
        .collect();
    assert_eq!(said, [(Class::Answer, Some(3))]);
    assert!(!receiver.admit(place, Admission::Take, 0));
    assert_eq!(receiver.next_due_ms(), None);
    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 0), Ok(()));
    let next = receiver.next_event();
    assert!(matches!(next, Some(Event::Offered { asks: true, offer, .. }) if offer.id == 2));
}

/// A transfer whose sender gives it up, or no link reaches any more, while the program judges it
/// is over and its place free: the program's word on it is turned away. Turned red by
/// `senders_gone` in `receiving.rs` passing over a place the program judges.
#[test]
fn a_transfer_given_up_while_the_program_judges_frees_its_place() {
    let (plan, mut receiver) = judging(1);
    let from = Some(node(1));
    assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
    let given = [(Role::Id, 1), (Role::Sender, 1), (Role::Receiver, 2)];
    let abort = said(&plan, Class::Abort, &given, &[]);
    assert_eq!(receiver.receive(0, &abort, from, 10), Ok(()));
    let said = answers(&plan, &mut receiver);
    assert_eq!(said.first().map(|put| put.0), Some(Class::AbortAnswer));
    assert!(!receiver.admit(0, Admission::Take, 10));
    assert_eq!(receiver.next_event(), None, "nothing is left to judge");

    assert_eq!(receiver.receive(0, &offered(&plan, 2), from, 20), Ok(()));
    assert!(receiver.node_gone(node(1), 30));
    assert!(!receiver.admit(0, Admission::Take, 30));
    assert!(!receiver.node_gone(node(1), 40), "nothing is left with it");
}

/// Where the program judges what is offered it has some time to, and where it does not the time is
/// not read. Turned red by `Endpoint::new` taking a time of none.
#[test]
fn a_time_to_judge_of_none_is_refused() {
    let plan = plan(ASKED);
    let made = |decides, decide_ms| {
        let options = Options {
            decides,
            decide_ms,
            ..options(2)
        };
        let storage = Storage {
            messages: &mut [],
            receivers: &mut [],
            last_words: &mut [],
            listeners: &mut [],
            places: no_places(1).leak(),
            room: vec![0; 200].leak(),
        };
        Endpoint::new(plan, options, storage).err()
    };
    assert_eq!(made(true, 0), Some(NewRefused::DecideMs));
    assert_eq!(made(true, 1), None);
    assert_eq!(made(false, 0), None);
}

/// A sender that would ask the end of a transfer for longer than its lease is not made: a receiver
/// remembers a transfer for twice the lease, the one half for the asking. Turned red by
/// `Endpoint::new` taking an `end_ms` times `ends` past `lease_ms`.
#[test]
fn a_sender_that_asks_past_the_lease_is_refused() {
    let plan = plan(ASKED);
    let made = |end_ms, ends, lease_ms| {
        let options = Options {
            end_ms,
            ends,
            lease_ms,
            ..options(2)
        };
        let storage = Storage {
            messages: &mut [],
            receivers: &mut [],
            last_words: &mut [],
            listeners: &mut [],
            places: no_places(1).leak(),
            room: vec![0; 200].leak(),
        };
        Endpoint::new(plan, options, storage).err()
    };
    assert_eq!(made(1000, 3, 2999), Some(NewRefused::EndsPastLease));
    assert_eq!(made(1000, 3, 3000), None);
    assert_eq!(made(1000, 3, 0), None, "a lease of none bounds nothing");
    assert_eq!(made(u64::MAX, 2, 1), Some(NewRefused::EndsPastLease));
}

/// A receiver whose program is given longer than the lease to judge is not made: a word it holds
/// back for the program could outlast a sender's quiet time. Turned red by `Endpoint::new`
/// taking a `decide_ms` or a `judge_ms` past `lease_ms` where the program judges.
#[test]
fn a_time_to_judge_past_the_lease_is_refused() {
    let plan = plan(ASKED);
    let made = |decides, judges, judge_ms, lease_ms| {
        let options = Options {
            decides,
            decide_ms: judge_ms,
            judges,
            judge_ms,
            lease_ms,
            ..options(2)
        };
        let storage = Storage {
            messages: &mut [],
            receivers: &mut [],
            last_words: &mut [],
            listeners: &mut [],
            places: no_places(1).leak(),
            room: vec![0; 200].leak(),
        };
        Endpoint::new(plan, options, storage).err()
    };
    let past = Some(NewRefused::JudgingPastLease);
    assert_eq!(made(true, false, 5001, 5000), past);
    assert_eq!(made(false, true, 5001, 5000), past);
    assert_eq!(made(true, true, 5000, 5000), None);
    assert_eq!(made(false, false, 5001, 5000), None, "nothing is judged");
    assert_eq!(
        made(true, true, 5001, 0),
        None,
        "a lease of none bounds nothing"
    );
}

/// An endpoint made with ids that do not go on from a former one's puts nothing of what it sends
/// for three times the lease since it is first told the time, and then sends. Turned red by
/// `owed` putting a message in the quiet time.
#[test]
fn a_sender_made_again_keeps_its_quiet_time() {
    let mut net = Net::of(ASKED, 1);
    let options = Options {
        continues: false,
        ..options(1)
    };
    net.members[0].endpoint = endpoint(plan(ASKED), options, 2, (0, 0));
    net.send(30, &[2]);
    net.settle();
    assert!(
        net.ids(Class::Offer).is_empty(),
        "it was never told the time"
    );
    assert_eq!(
        net.members[0].endpoint.next_due_ms(),
        Some(0),
        "so it asks at once"
    );
    net.run(14_999);
    assert!(net.ids(Class::Offer).is_empty());
    assert_eq!(net.members[0].endpoint.next_due_ms(), Some(15_000));
    net.run(1);
    assert_eq!(net.ids(Class::Offer), [1]);
    assert_eq!(net.member(2).received, [whole(30)]);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

/// What an endpoint hears in its quiet time is not taken for an answer to what it sends: here the
/// answer to its former endpoint's offer under the same id, which would have sent its pieces to a
/// place opened for another. Turned red by `receive` taking an answer in the quiet time.
#[test]
fn a_word_on_a_former_endpoint_s_transfer_is_not_taken_in_the_quiet_time() {
    let mut net = Net::of(ASKED, 1);
    net.send(30, &[2]);
    assert!(net.step(0), "the former endpoint's offer");
    // Its receiver judges what is offered: it answers once told to take it.
    net.listen();
    let options = Options {
        continues: false,
        ..options(1)
    };
    net.members[0].endpoint = endpoint(plan(ASKED), options, 2, (0, 0));
    net.send(30, &[2]);
    assert!(net.step(1), "the answer to the former endpoint's offer");
    net.settle();
    assert!(net.ids(Class::Piece).is_empty(), "the answer was not taken");
    assert!(net.member(2).received.is_empty());
    net.run(16_000);
    assert_eq!(net.member(2).received, [whole(30)]);
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
}

/// A transfer of a protocol with no offer opens with its first piece: where the program judges
/// what is offered it is told of it, with nothing to answer, and it is received. Turned red by
/// `open` holding such a transfer for a word that can never be answered.
#[test]
fn a_transfer_with_no_offer_is_told_as_it_opens() {
    let plan = plan(TOLD);
    let piece = |at: u64| {
        let given = [
            (Role::Id, 1),
            (Role::Sender, 1),
            (Role::Offset, at),
            (Role::Total, 20),
        ];
        said(
            &plan,
            Class::Piece,
            &given,
            &whole(20)[at as usize..at as usize + 10],
        )
    };
    for decides in [true, false] {
        let options = Options {
            decides,
            ..options(2)
        };
        let mut receiver = endpoint(plan, options, 0, (1, 200));
        assert_eq!(receiver.receive(0, &piece(0), None, 0), Ok(()));
        let told = receiver.next_event();
        let offered = matches!(
            told,
            Some(Event::Offered {
                asks: false,
                place: 0,
                ..
            })
        );
        assert_eq!(offered, decides, "{told:?}");
        assert!(
            !receiver.admit(0, Admission::Take, 0),
            "there is nothing to say"
        );
        assert_eq!(receiver.receive(0, &piece(10), None, 0), Ok(()));
        let received = receiver.next_event();
        assert!(matches!(received, Some(Event::Received { place: 0, .. })));
        assert_eq!(receiver.whole(0), Some(whole(20)));
    }
}

/// Every duty the machine of a place asks for, in every state it reaches and for every event,
/// means something in the state it leaves the place in, by the host's table for that duty. Turned
/// red by a transition of `transfer_receiving.scxml` asking for a duty where its table in
/// `receiving.rs` says nothing.
#[test]
fn every_duty_of_a_place_means_something_where_it_is_asked() {
    use wz_session_core::transfer_procedure::{
        Receiving, ReceivingEvent as Re, ReceivingState as St,
    };
    let events = [
        Re::OfferTaken,
        Re::OfferAsked,
        Re::OfferRefused,
        Re::DecisionOver,
        Re::OfferRepeated,
        Re::PieceTaken,
        Re::MessageWhole,
        Re::MessageAsked,
        Re::MessageJudged,
        Re::MessageRejected,
        Re::JudgeOver,
        Re::PieceWrong,
        Re::EndAsked,
        Re::SenderAborted,
        Re::LeaseOver,
        Re::ReceiverCancelled,
        Re::MessageReturned,
        Re::LingerOver,
        Re::FailureTold,
    ];
    let means = |duty: u8, state: St| match duty {
        Receiving::ANSWER_OFFER => receiving::offer_word_of(state).is_some(),
        Receiving::COUNT_TIME => receiving::clock_of(state).is_some(),
        Receiving::TELL_PROGRAM => receiving::told_of(state).is_some(),
        Receiving::ANSWER_END => receiving::end_word_of(state).is_some(),
        Receiving::ANSWER_ABORT | Receiving::SEND_ABORT => true,
        _ => false,
    };
    // The shortest way to each state reached, from a free place.
    let mut ways: Vec<Vec<Re>> = vec![Vec::new()];
    let mut reached = vec![St::Free];
    let mut next = 0;
    while let Some(way) = ways.get(next).cloned() {
        next += 1;
        for event in events {
            let (mut place, _) = Receiving::new();
            for step in &way {
                place.drive(*step);
            }
            let asked = place.drive(event);
            let state = place.state();
            for duty in (0..8).map(|bit| 1u8 << bit).filter(|duty| asked.has(*duty)) {
                let after = (&way, event);
                assert!(
                    means(duty, state),
                    "{duty:#04x} in {state:?} after {after:?}"
                );
            }
            if !reached.contains(&state) {
                reached.push(state);
                ways.push(way.iter().copied().chain([event]).collect());
            }
        }
    }
    // A state with children is never the one the machine is in: it stands as its first child.
    assert_eq!(reached.len(), 9, "every state is reached: {reached:?}");
    let parents = [St::Held, St::Judging, St::Lingering];
    assert!(parents.iter().all(|parent| !reached.contains(parent)));
    let first = [
        (St::Held, St::Kept),
        (St::Judging, St::Quiet),
        (St::Lingering, St::Returned),
    ];
    for (parent, child) in first {
        assert_eq!(receiving::holding_of(parent), receiving::holding_of(child));
        assert_eq!(receiving::clock_of(parent), receiving::clock_of(child));
        assert_eq!(receiving::told_of(parent), receiving::told_of(child));
        assert_eq!(
            receiving::offer_word_of(parent),
            receiving::offer_word_of(child)
        );
        assert_eq!(
            receiving::end_word_of(parent),
            receiving::end_word_of(child)
        );
    }
}

/// A message a receiver judges is kept, and its sender told it is there, or given up and its
/// sender told the reason the program gave. Turned red by `judge` answering a rejection as a
/// message kept, or the end of a message judged answered before the program says.
#[test]
fn a_message_the_program_judges_is_kept_or_given_up_as_it_says() {
    let mut net = Net::of(ASKED, 2);
    net.member(3).verdicts = vec![Some(Verdict::Reject(7))];
    net.send(60, &[2, 3]);
    net.settle();
    assert_eq!(net.member(2).received, [whole(60)]);
    assert!(net.member(3).received.is_empty());
    assert_eq!(net.failures(2), []);
    assert_eq!(net.failures(3), [(Failure::Rejected, None)]);
    let mut ends = net.ends();
    ends.sort_by_key(|(receiver, ..)| *receiver);
    assert_eq!(
        ends,
        [(2, End::Released, Some(1)), (3, End::Aborted, Some(7))]
    );
}

/// A message the program says nothing of in its time is given up as a silent one is: its sender,
/// whose end was not answered while the program judged, is told the reason `lease`. Turned red by
/// a message held for a word that never comes, or its time stopped when its sender asks its end.
#[test]
fn a_message_not_judged_in_time_is_given_up_for_its_lease() {
    let mut net = Net::of(ASKED, 1);
    net.member(2).verdicts = vec![None];
    net.send(60, &[2]);
    net.settle();
    assert!(net.member(2).received.is_empty());
    assert_eq!(net.ends(), [], "not there while the program judges");
    net.run(10_000);
    assert_eq!(net.failures(2), [(Failure::Lease, None)]);
    assert_eq!(net.ends(), [(2, End::Aborted, Some(8))]);
}

/// A message is rejected for any value the protocol's abort holds, which its sender is told; where
/// the abort says no reason every value rejects it. Turned red by `judge` in `receiving.rs` giving
/// another value than the program's, or asking a place of an abort that has none.
#[test]
fn a_message_is_rejected_for_a_value_of_the_protocol_s_own() {
    let unsaid = edited(
        ASKED,
        &[
            (r#""reason":"word"}}"#, r#""moved":"bytes"}}"#),
            (r#""reasons":{"broken":7,"lease":8},"#, ""),
        ],
    );
    for (text, reason, told) in [(ASKED, 42, 42), (ASKED, 0, 0), (unsaid, 300, 1)] {
        let mut net = Net::of(text, 1);
        net.member(2).verdicts = vec![Some(Verdict::Reject(reason))];
        net.send(30, &[2]);
        net.settle();
        assert_eq!(net.failures(2), [(Failure::Rejected, None)]);
        assert_eq!(net.ends(), [(2, End::Aborted, Some(told))]);
    }
}

/// The program says once of a message it judges, and only with a reason an abort can say; the
/// message is lent while it judges and is not given back before. Turned red by `judge` taking a
/// reason no abort could say, or a second word.
#[test]
fn the_program_says_once_of_a_message_it_judges() {
    let mut net = Net::of(ASKED, 1);
    net.member(2).verdicts = vec![None];
    net.send(30, &[2]);
    net.settle();
    let asked = |event: &Event| match event {
        Event::Received {
            place, asks: true, ..
        } => Some(*place),
        _ => None,
    };
    let place = net.member(2).events.iter().find_map(asked).expect("asked");
    let now = net.now;
    let receiver = &mut net.member(2).endpoint;
    assert_eq!(receiver.whole(place).map(<[u8]>::len), Some(30));
    assert!(!receiver.give_back(place, now), "not before it is judged");
    let keep = Verdict::Keep;
    assert_eq!(
        receiver.judge(place + 1, keep, now),
        Err(Unjudged::NotJudging)
    );
    assert_eq!(receiver.reason(AbortReason::Broken), Some(7));
    assert_eq!(receiver.reason(AbortReason::Gone), None);
    let unsaid = Verdict::Reject(256);
    assert_eq!(
        receiver.judge(place, unsaid, now),
        Err(Unjudged::Unwritable)
    );
    assert_eq!(receiver.judge(place, keep, now), Ok(()));
    assert_eq!(receiver.judge(place, keep, now), Err(Unjudged::NotJudging));
    assert!(receiver.give_back(place, now));
    net.settle();
    assert_eq!(net.ends(), [(2, End::Released, Some(1))]);
    assert_eq!(
        net.member(2).events.iter().filter_map(asked).count(),
        1,
        "told once"
    );
}

/// Judging what is received with no time to do it is refused; with none judged the time is not
/// read. Turned red by `Endpoint::new` taking a `judge_ms` of 0.
#[test]
fn a_time_to_judge_a_message_of_none_is_refused() {
    let plan = plan(ASKED);
    let made = |judges, judge_ms| {
        let options = Options {
            judges,
            judge_ms,
            ..options(2)
        };
        let storage = Storage {
            messages: &mut [],
            receivers: &mut [],
            last_words: &mut [],
            listeners: &mut [],
            places: no_places(1).leak(),
            room: vec![0; 200].leak(),
        };
        Endpoint::new(plan, options, storage).err()
    };
    assert_eq!(made(true, 0), Some(NewRefused::JudgeMs));
    assert_eq!(made(true, 1), None);
    assert_eq!(made(false, 0), None);
}

/// A row is read by its place, and a place given back or past the table reads as empty. Turned red
/// by `Slots::held` or `held_mut` reading a place other than the one asked.
#[test]
fn a_place_past_the_table_reads_as_an_empty_one() {
    let mut table = [Some(7u8), None, Some(9)];
    assert_eq!(table.held(0), Some(&7));
    assert_eq!(table.held(1), None);
    assert_eq!(table.held(2), Some(&9));
    assert_eq!(table.held(3), None);
    if let Some(row) = table.held_mut(2) {
        *row = 10;
    }
    assert_eq!(table, [Some(7), None, Some(10)]);
    assert_eq!(table.held_mut(usize::MAX), None);
}

/// The parts read from a text are the protocol it describes and as many slots as asked for, which
/// an endpoint moves a message through; a text that is no protocol is refused as its reader refuses
/// it. Turned red by a count given to another table, or a plan of another protocol.
#[test]
fn an_endpoint_is_made_of_parts_read_from_a_text() {
    let mut parts = Parts::read(ASKED, 1, 2, 3).expect("a protocol");
    let mut room = [0u8; 3 * 8];
    let (plan, storage) = parts.lend(&mut room);
    let held = (
        storage.messages.len(),
        storage.receivers.len(),
        storage.places.len(),
        storage.room.len(),
    );
    assert_eq!(held, (1, 2, 3, 24));
    let mut endpoint = Endpoint::new(plan, options(7), storage).expect("an endpoint");
    let sent = endpoint.send(b"whole", 1, None, &receivers(&[8, 9]));
    assert_eq!(sent, Ok(0));
    let more = endpoint.send(b"whole", 2, None, &receivers(&[8]));
    assert_eq!(more, Err(SendRefused::NoRoom), "one message at once");
    parts.release();

    let refused = |text| Parts::read(text, 1, 1, 1).err();
    assert_eq!(refused("{}"), TransferProtocol::parse("{}").err());
    assert!(refused("{}").is_some());
}

/// [`ASKED`] whose answers to an abort say who gave the transfer up, and whose aborts say it when
/// `abort`.
fn initiating(abort: bool) -> &'static str {
    let mut edits = vec![(
        r#""abort_answer":{"when":{"op":6},"roles":{"#,
        r#""abort_answer":{"when":{"op":6},"roles":{"initiator":"about","#,
    )];
    if abort {
        edits.push((
            r#""reason":"word"}}"#,
            r#""reason":"word","initiator":"about"}}"#,
        ));
    }
    edited(ASKED, &edits)
}

/// Who gave a transfer up, as each answer to an abort that `endpoint` puts now says.
fn initiators(plan: &TransferPlan<'_>, endpoint: &mut Endpoint<'_, '_>) -> Vec<Option<u64>> {
    let mut out = [0; 1400];
    let mut said = Vec::new();
    while let Some(sample) = endpoint.pending(&mut out) {
        let (channel, bytes) = (sample.channel, sample.bytes.to_vec());
        endpoint.settle(Outcome::Sent, 0);
        let message = transfer_message::read(plan, channel, &bytes).expect("a message");
        if message.class == Class::AbortAnswer {
            said.push(message.role(Role::Initiator));
        }
    }
    said
}

/// The answer to an abort says who gave the transfer up as the abort did, whether the receiver
/// was receiving the transfer, was told it failed, holds it for the program to judge or never had
/// it; an abort that says no one is its sender's. Turned red by `reply` in `receiving.rs`
/// writing the answering node, or `sender_aborted` leaving the number of the abort out.
#[test]
fn an_answer_to_a_senders_abort_says_who_the_abort_said() {
    let initiating_abort = |initiator: Option<u64>, id: u64| {
        let mut given = vec![(Role::Id, id), (Role::Sender, 1), (Role::Receiver, 2)];
        given.extend(initiator.map(|number| (Role::Initiator, number)));
        given
    };
    let from = Some(node(1));
    for (states, initiator, wanted) in [(true, Some(1), 1), (true, Some(7), 7), (false, None, 1)] {
        let plan = plan(initiating(states));
        for decides in [false, true] {
            let options = Options {
                decides,
                ..options(2)
            };
            let mut receiver = endpoint(plan, options, 0, (1, 200));
            assert_eq!(receiver.receive(0, &offered(&plan, 1), from, 0), Ok(()));
            assert_eq!(initiators(&plan, &mut receiver), [], "nothing is given up");
            let abort = said(&plan, Class::Abort, &initiating_abort(initiator, 1), &[]);
            for _ in 0..2 {
                assert_eq!(receiver.receive(0, &abort, from, 10), Ok(()));
                assert_eq!(initiators(&plan, &mut receiver), [Some(wanted)]);
                while receiver.next_event().is_some() {}
            }
            let unknown = said(&plan, Class::Abort, &initiating_abort(initiator, 9), &[]);
            assert_eq!(receiver.receive(0, &unknown, from, 20), Ok(()));
            assert_eq!(initiators(&plan, &mut receiver), [Some(wanted)]);
        }
    }
}

/// The sender's answer to a receiver's abort says who the abort said, for a transfer it sends,
/// one that is over and one it never sent; an abort that says no one is the receiver's. Turned
/// red by `say_as_sender` in `sending.rs` leaving the number of the abort out.
#[test]
fn an_answer_to_a_receivers_abort_says_who_the_abort_said() {
    for (states, initiator, wanted) in [(true, Some(2), 2), (true, Some(7), 7), (false, None, 2)] {
        let plan = plan(initiating(states));
        let mut sender = endpoint(plan, options(1), 1, (0, 0));
        let sent = sender.send(whole(30), 5, None, &receivers(&[2]));
        assert_eq!(sent, Ok(0));
        for id in [1, 1, 9] {
            let mut given = vec![(Role::Id, id), (Role::Sender, 1), (Role::Receiver, 2)];
            given.extend(initiator.map(|number| (Role::Initiator, number)));
            let abort = said(&plan, Class::Abort, &given, &[]);
            assert_eq!(sender.receive(0, &abort, Some(node(2)), 0), Ok(()));
            assert_eq!(initiators(&plan, &mut sender), [Some(wanted)], "{id}");
            while sender.next_event().is_some() {}
        }
    }
}

/// Control messages of numbered fields on one key, told apart by the value of one field, whose id
/// is the sender's own in its upper half and counts in its lower; pieces with a fixed header, put
/// to one node.
const NUMBERED: &str = r#"{"name":"numbered","transfer":{
    "layouts":{
        "control":{"protobuf":[
            {"name":"kind","number":1},{"name":"id","number":2},{"name":"by","number":3},
            {"name":"for","number":4},{"name":"about","number":5},{"name":"bytes","number":6},
            {"name":"chunk","number":7},{"name":"word","number":8}]},
        "chunk":{"record":[
            {"name":"id","bytes":8},{"name":"at","bytes":4},
            {"name":"bits","bytes":1,"split":[{"name":"end","lsb":7,"width":1}]}]}},
    "channels":{
        "control":{"layout":"control","classes":{
            "offer":{"when":{"kind":1},"roles":{"id":"id","sender":"by","receiver":"for",
                "target":"about","total":"bytes","piece_bytes":"chunk"}},
            "answer":{"when":{"kind":2},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word","piece_bytes":"chunk"}},
            "end":{"when":{"kind":3},"roles":{"id":"id","sender":"by","receiver":"for",
                "moved":"bytes"}},
            "end_answer":{"when":{"kind":4},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word","moved":"bytes"}},
            "abort":{"when":{"kind":5},"roles":{"id":"id","sender":"by","receiver":"for",
                "reason":"word"}}}},
        "pieces":{"layout":"chunk","to":"node","classes":{
            "piece":{"roles":{"id":"id","index":"at","last":"bits.end"}}}}},
    "pieces":{"size":"first","order":"strict"},
    "id":{"lsb":0,"width":32},
    "results":{"accepted":1,"busy":2,"no_room":3,"not_held":9},
    "reasons":{"broken":7,"lease":8},
    "target":{"keys":"keys-a"},
    "total_max":65536}}"#;

/// The upper half of the ids a sender of [`NUMBERED`] gives its transfers.
const OWN: u64 = 7 << 32;

/// A sender of [`NUMBERED`], known by 1, of pieces of 1380 bytes.
fn numbered() -> Endpoint<'static, 'static> {
    let sender = Options {
        id: OWN,
        first: u64::from(u32::MAX),
        piece_bytes: 1380,
        ..options(1)
    };
    endpoint(plan(NUMBERED), sender, 2, (0, 0))
}

/// What the receiver known by 2 says to a sender of [`NUMBERED`]'s first transfer.
fn word(class: Class, says: u64, piece_bytes: u64) -> Vec<u8> {
    let given = [
        (Role::Id, OWN | u64::from(u32::MAX)),
        (Role::Sender, 1),
        (Role::Receiver, 2),
        (Role::Result, says),
        (Role::Reason, says),
        (Role::PieceBytes, piece_bytes),
    ];
    said(&plan(NUMBERED), class, &given, &[])
}

/// The next put of `sender`, sent at `now`: its class, the node it is put to and its length.
fn put_by(sender: &mut Endpoint<'_, '_>, now: u64) -> Option<(Class, Option<Node>, usize)> {
    let mut out = [0; 1400];
    let put = sender.pending(&mut out)?;
    let put = (put.class, put.node, put.bytes.len());
    sender.settle(Outcome::Sent, now);
    Some(put)
}

/// A message goes to a receiver whose node its sender does not know: the offer on the key reaches
/// whoever is known by the number, and its answer says where the pieces go. The ids count in their
/// lower half alone, past its end too, and an offer and an answer of one key are told apart by a
/// value. Turned red by a sender that does not learn the node (every piece is let go, the message
/// cancelled), by a count that carries into the sender's own bits, or by a `when` not read.
#[test]
fn a_receiver_whose_node_is_not_known_is_at_the_node_that_answers() {
    let receiver = endpoint(plan(NUMBERED), options(2), 0, (1, 4000));
    let other = endpoint(plan(NUMBERED), options(3), 0, (1, 4000));
    let mut net = Net::new(vec![numbered(), receiver, other]);
    for _ in 0..2 {
        let sent = net.members[0]
            .endpoint
            .send(whole(3000), 5, None, &unknown(2));
        assert!(sent.is_ok());
        net.settle();
        net.run(60_000);
    }
    assert_eq!(net.member(2).received, [whole(3000), whole(3000)]);
    assert!(net.member(3).events.is_empty(), "none was for it");
    let released = (2, End::Released, Some(1));
    assert_eq!(net.ends(), [released, released]);
    assert_eq!(
        net.ids(Class::Offer),
        [OWN | u64::from(u32::MAX), OWN],
        "the lower half counts, the upper stays"
    );
    assert_eq!(net.members[0].endpoint.other_answers(), 0);
}

/// A piece has the smaller of the size its receiver answered and the sender's own: an answer of
/// more than was offered changes nothing, and one of less is followed. Turned red by
/// `begin_pieces` taking the answer as it is, or the sender's own size.
#[test]
fn a_piece_is_no_longer_than_the_answer_nor_than_the_sender_s_own() {
    let header = 8 + 4 + 1;
    for (answered, sent) in [(1384, 1380), (1380, 1380), (1000, 1000), (0, 1380)] {
        let mut sender = numbered();
        sender.poll(0);
        let whole = whole(3000);
        assert_eq!(sender.send(whole, 5, None, &unknown(2)), Ok(0));
        let offer = put_by(&mut sender, 0).expect("the offer");
        assert_eq!((offer.0, offer.1), (Class::Offer, None));
        let answer = word(Class::Answer, 1, answered);
        assert_eq!(sender.receive(0, &answer, Some(node(2)), 0), Ok(()));
        assert_eq!(
            put_by(&mut sender, 0),
            Some((Class::Piece, Some(node(2)), header + sent)),
            "answered {answered}"
        );
    }
}

/// The first node to answer is the receiver's until the message is over, whatever it answers: what
/// another says under the number after is not taken, is told nothing and is counted. Turned red by
/// a word of another node that moves the transfer, or by a refusal that leaves the node open.
#[test]
fn the_first_node_to_answer_holds_the_receiver() {
    const BUSY: u64 = 2;
    const NO_ROOM: u64 = 3;
    for first in [1, BUSY, NO_ROOM] {
        let mut sender = numbered();
        sender.poll(0);
        assert_eq!(sender.send(whole(3000), 5, None, &unknown(2)), Ok(0));
        assert_eq!(put_by(&mut sender, 0).map(|put| put.0), Some(Class::Offer));
        let answer = word(Class::Answer, first, 0);
        assert_eq!(sender.receive(0, &answer, Some(node(2)), 0), Ok(()));
        for (n, class) in [Class::Answer, Class::EndAnswer, Class::Abort]
            .into_iter()
            .enumerate()
        {
            let other = word(class, 1, 0);
            assert_eq!(sender.receive(0, &other, Some(node(3)), 0), Ok(()));
            assert_eq!(sender.other_answers(), n as u64 + 1, "{first} {class:?}");
        }
        if first == NO_ROOM {
            assert_eq!(put_by(&mut sender, 0), None);
            let Some(Event::ReceiverEnded { end, result, .. }) = sender.next_event() else {
                panic!("an end");
            };
            assert_eq!((end, result), (End::Refused, Some(NO_ROOM)));
            continue;
        }
        if first == BUSY {
            assert_eq!(put_by(&mut sender, 0), None, "it is asked again later");
            let due = sender.next_due_ms().expect("asked again");
            sender.poll(due);
            let again = put_by(&mut sender, due).map(|put| put.0);
            assert_eq!(again, Some(Class::Offer));
            let other = word(Class::Answer, 1, 0);
            assert_eq!(sender.receive(0, &other, Some(node(3)), due), Ok(()));
            assert_eq!(put_by(&mut sender, due), None, "still another's");
            let answer = word(Class::Answer, 1, 0);
            assert_eq!(sender.receive(0, &answer, Some(node(2)), due), Ok(()));
        }
        let piece = put_by(&mut sender, 0).map(|put| (put.0, put.1));
        assert_eq!(piece, Some((Class::Piece, Some(node(2)))));
    }
}

/// A receiver whose node the program gave is taken at its word whatever node the word came from,
/// as one heard through a router does. Turned red by the first answer holding such a receiver.
#[test]
fn a_receiver_whose_node_is_given_is_not_learnt() {
    let mut sender = numbered();
    sender.poll(0);
    assert_eq!(sender.send(whole(3000), 5, None, &receivers(&[2])), Ok(0));
    assert!(put_by(&mut sender, 0).is_some());
    let answer = word(Class::Answer, 1, 0);
    assert_eq!(sender.receive(0, &answer, Some(node(9)), 0), Ok(()));
    let piece = put_by(&mut sender, 0).map(|put| (put.0, put.1));
    assert_eq!(piece, Some((Class::Piece, Some(node(2)))));
    assert_eq!(sender.other_answers(), 0);
}

/// An answer that takes the transfer and comes from no node known leaves nowhere to put the
/// pieces, so the receiver is gone; a link lost is a receiver's only once an answer said its node.
/// Turned red by an answer from nowhere that takes the transfer, or by `node_gone` ending a
/// receiver whose node is not known.
#[test]
fn a_receiver_whose_node_no_answer_says_is_gone() {
    let mut sender = numbered();
    sender.poll(0);
    assert_eq!(sender.send(whole(3000), 5, None, &unknown(2)), Ok(0));
    assert!(put_by(&mut sender, 0).is_some());
    assert!(!sender.node_gone(node(2), 0), "nothing says it is there");
    let answer = word(Class::Answer, 1, 0);
    assert_eq!(sender.receive(0, &answer, None, 0), Ok(()));
    let gone = |sender: &mut Endpoint<'_, '_>| match sender.next_event() {
        Some(Event::ReceiverEnded { end, .. }) => end == End::Gone,
        _ => false,
    };
    assert!(gone(&mut sender));

    let mut sender = numbered();
    sender.poll(0);
    assert_eq!(sender.send(whole(3000), 5, None, &unknown(2)), Ok(0));
    assert!(put_by(&mut sender, 0).is_some());
    assert_eq!(sender.receive(0, &answer, Some(node(2)), 0), Ok(()));
    assert!(sender.node_gone(node(2), 0), "its answer says it is");
    assert!(gone(&mut sender));
}

/// A receiver whose node is not known is refused by a protocol that puts to one before an answer
/// could say which: its offer goes to a node, or nothing answers it. One that puts all to keys
/// needs no node. Turned red by either half of `learns_nodes` left out, or by a refusal that does
/// not ask whether anything is put to a node.
#[test]
fn a_receiver_with_no_node_is_refused_where_none_would_be_learnt() {
    let offered = edited(
        ASKED,
        &[(
            r#""control":{"layout":"control","classes""#,
            r#""control":{"layout":"control","to":"node","classes""#,
        )],
    );
    let told = edited(
        TOLD,
        &[(
            r#""pieces":{"layout":"chunk","classes""#,
            r#""pieces":{"layout":"chunk","to":"node","classes""#,
        )],
    );
    for (text, sent) in [
        (offered, Err(SendRefused::Node)),
        (told, Err(SendRefused::Node)),
        (TOLD, Ok(0)),
        (ASKED, Ok(0)),
    ] {
        let mut sender = endpoint(plan(text), options(1), 1, (0, 0));
        assert_eq!(sender.send(whole(30), 5, None, &unknown(2)), sent, "{text}");
        let puts = sender.pending(&mut [0; 1400]).is_some();
        assert_eq!(puts, sent.is_ok(), "{text}");
    }
    let mut sender = endpoint(plan(offered), options(1), 1, (0, 0));
    assert_eq!(sender.send(whole(30), 5, None, &receivers(&[2])), Ok(0));
}

/// A message given up before its receiver's node is known has no node to tell so, where the
/// protocol puts that word to one: it is let go and the message is over. Turned red by a word put
/// to no node, or one that is owed for ever.
#[test]
fn a_message_given_up_before_an_answer_tells_no_node() {
    let apart = edited(
        ASKED,
        &[(
            "\"moved\":\"bytes\"}},\n            \"abort\"",
            "\"moved\":\"bytes\"}}}},\n        \"words\":{\"layout\":\"control\",\
             \"to\":\"node\",\"classes\":{\n            \"abort\"",
        )],
    );
    let mut sender = endpoint(plan(apart), options(1), 1, (0, 0));
    assert_eq!(sender.send(whole(30), 5, None, &unknown(2)), Ok(0));
    let offer = put_by(&mut sender, 0).map(|put| (put.0, put.1));
    assert_eq!(offer, Some((Class::Offer, None)));
    assert!(sender.cancel(0, 7));
    assert_eq!(told_of(&mut sender), (1, true));
    assert_eq!(put_by(&mut sender, 0), None);
}

/// How many receivers `sender` tells the end of, each given up, and whether its message is over,
/// with nothing asked of it but its events.
fn told_of(sender: &mut Endpoint<'_, '_>) -> (usize, bool) {
    let mut ended = 0;
    loop {
        match sender.next_event() {
            Some(Event::ReceiverEnded { end, .. }) => {
                assert_eq!(end, End::Cancelled);
                ended += 1;
            }
            Some(Event::Over { message: 0 }) => break (ended, true),
            None => break (ended, false),
            Some(other) => panic!("{other:?}"),
        }
    }
}

/// A message given up is over at once where none of its receivers is owed a word that can be put:
/// the protocol has no word for it, or its place holds no such reason. One that can be told is told
/// first (the CONTROL), so a sender dropped once its message is over left no receiver waiting.
/// Turned red by a word owed that cannot be written, which only a put asked for lets go
/// (`Endpoint::drive`), or by a message over with a word still to put.
#[test]
fn a_message_given_up_is_over_once_each_word_that_can_be_put_is() {
    for (text, reason, told) in [(TOLD, 7, false), (ASKED, 256, false), (ASKED, 7, true)] {
        let mut sender = endpoint(plan(text), options(1), 1, (0, 0));
        assert_eq!(sender.send(whole(30), 5, None, &receivers(&[2])), Ok(0));
        assert!(put_by(&mut sender, 0).is_some(), "given up under way");
        assert!(sender.cancel(0, reason));
        assert_eq!(told_of(&mut sender), (1, !told), "{reason}");
        let word = put_by(&mut sender, 0).map(|put| put.0);
        assert_eq!(word, told.then_some(Class::Abort));
        assert_eq!(told_of(&mut sender), (0, told), "{reason}");
    }
}

/// A receiver nothing was put to holds nothing of the message: one given up before its offer, or its
/// first piece where there is no offer, left, in the quiet time or not taken by the session, is over
/// at once and tells nobody. A put handed out and not settled may have left, so whom it was for is
/// told, once (the CONTROL). Turned red by a word owed to a receiver nothing was put to
/// (`Endpoint::holds_nothing`), or none owed to one whose put's outcome is not known.
#[test]
fn a_message_given_up_before_anything_was_put_tells_nobody() {
    // Pieces with no offer, and a word on them that names no receiver.
    let unasked = edited(
        TOLD,
        &[
            (
                "\"layouts\":{",
                "\"layouts\":{\"word\":{\"record\":[{\"name\":\"id\",\"bytes\":2},\
                 {\"name\":\"by\",\"bytes\":2},{\"name\":\"why\",\"bytes\":1}]},",
            ),
            (
                "\"channels\":{",
                "\"channels\":{\"words\":{\"layout\":\"word\",\"classes\":{\"abort\":{\"roles\":{\
                 \"id\":\"id\",\"sender\":\"by\",\"reason\":\"why\"}}}},",
            ),
        ],
    );
    let ways = [(true, false), (false, false), (false, true)];
    let cases = [ASKED, unasked]
        .into_iter()
        .flat_map(|text| ways.map(|(quiet, handed)| (text, quiet, handed)));
    for (text, quiet, handed) in cases {
        let first = Options {
            continues: !quiet,
            ..options(1)
        };
        let mut sender = endpoint(plan(text), first, 1, (0, 0));
        assert_eq!(sender.send(whole(30), 5, None, &receivers(&[2, 3])), Ok(0));
        let mut out = [0; 1400];
        assert_eq!(sender.pending(&mut out).is_some(), !quiet);
        if !handed {
            sender.settle(Outcome::Later, 0);
        }
        assert!(sender.cancel(0, 7));
        assert_eq!(told_of(&mut sender), (2, !handed), "{quiet}");
        if handed {
            sender.settle(Outcome::Sent, 0);
        }
        let word = put_by(&mut sender, 0).map(|put| (put.0, handed));
        assert_eq!(word, handed.then_some((Class::Abort, true)));
        assert_eq!(put_by(&mut sender, 0), None, "the other holds nothing");
        assert_eq!(told_of(&mut sender), (0, handed));
    }
}

/// Hand `to` the sample `from`, known by `number`, owes next, settled as sent.
fn hand(
    from: &mut Endpoint<'static, 'static>,
    to: &mut Endpoint<'static, 'static>,
    number: u64,
) -> Class {
    let mut out = [0; 64];
    let (class, channel, bytes) = {
        let put = from.pending(&mut out).expect("a sample");
        (put.class, put.channel, put.bytes.to_vec())
    };
    from.settle(Outcome::Sent, 0);
    assert_eq!(to.receive(channel, &bytes, Some(node(number)), 0), Ok(()));
    class
}

/// A caller that hands samples in from callbacks learns from `awaits_program` that its program is
/// to drive: an offer owes an answer, the answer owes pieces, a middle piece nothing, and the
/// last one a message to be told. Turned red by a sample to put, an event or an earlier time left
/// out of it.
#[test]
fn an_endpoint_says_when_a_sample_it_was_handed_asks_for_its_program() {
    let plan = plan(ASKED);
    let mut sender = endpoint(plan, options(1), 1, (0, 200));
    let mut receiver = endpoint(plan, options(2), 0, (1, 200));
    assert!(!receiver.awaits_program(u64::MAX), "nothing yet");
    sender
        .send(whole(30), 5, None, &receivers(&[2]))
        .expect("sent");

    assert_eq!(hand(&mut sender, &mut receiver, 1), Class::Offer);
    assert!(receiver.awaits_program(u64::MAX), "an answer is owed");
    let told = receiver.next_due_ms().expect("a lease");
    assert_eq!(hand(&mut receiver, &mut sender, 2), Class::Answer);
    assert!(!receiver.awaits_program(told), "the answer was put");
    assert!(
        receiver.awaits_program(told + 1),
        "a time before the one told"
    );
    assert!(sender.awaits_program(u64::MAX), "pieces are owed");

    assert_eq!(hand(&mut sender, &mut receiver, 1), Class::Piece);
    assert!(
        !receiver.awaits_program(told),
        "a middle piece asks for nothing"
    );
    assert_eq!(hand(&mut sender, &mut receiver, 1), Class::Piece);
    assert_eq!(hand(&mut sender, &mut receiver, 1), Class::Piece);
    assert!(receiver.awaits_program(told), "the message is to be told");
    assert!(matches!(
        receiver.next_event(),
        Some(Event::Received { .. })
    ));
}

/// A judging receiver's program is asked for by the offer it is to judge, and no longer once it
/// has read it; its word then owes an answer. Turned red by an event left out of
/// `awaits_program`.
#[test]
fn an_offer_to_judge_asks_for_the_program_until_it_is_read() {
    let plan = plan(ASKED);
    let mut sender = endpoint(plan, options(1), 1, (0, 200));
    let judging = Options {
        decides: true,
        ..options(2)
    };
    let mut receiver = endpoint(plan, judging, 0, (1, 200));
    sender
        .send(whole(30), 5, None, &receivers(&[2]))
        .expect("sent");
    assert_eq!(hand(&mut sender, &mut receiver, 1), Class::Offer);
    let told = receiver.next_due_ms().expect("its time to judge");
    assert!(receiver.awaits_program(told), "an offer to judge");
    let Some(Event::Offered { place, .. }) = receiver.next_event() else {
        panic!("an offer is told");
    };
    assert!(!receiver.awaits_program(told), "read, and not yet judged");
    assert!(receiver.admit(place, Admission::Take, 0));
    assert!(receiver.awaits_program(told), "its answer is owed");
}
