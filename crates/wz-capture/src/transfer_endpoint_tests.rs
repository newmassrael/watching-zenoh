// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two endpoints of one transfer protocol on a link, and a capture of that link read back by the
//! ledger ([`crate::transfer_ledger`]): what the capture says of each transfer is what the two
//! endpoints said of it. The link is a loopback of the test's: every sample one end puts is seen
//! by the capture as it travelled and handed to the other end, with no time but the test's.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use wz_app_frame::transfer_endpoint::{
    Admission, End, Endpoint, Event, Failure, Node, Offer, Options, Outcome, PlaceSlot, Receiver,
    Refusal, Storage,
};

use crate::payload::formats::{FormatMap, TransferBinding};
use crate::transfer_ledger::{At, Side, Sighting, State, Transfer, TransferLedger};
use crate::transfer_part::EndedAs;
use crate::transfer_protocol::{OfferResult, Role, To, TransferProtocol};

/// Control messages on one key and pieces on another, each put to its receiver.
const PROTOCOL: &str = concat!(
    r#"{"name":"asked","transfer":{"layouts":{"#,
    r#""control":{"record":[{"name":"op","bytes":1},{"name":"id","bytes":2},"#,
    r#"{"name":"by","bytes":2},{"name":"for","bytes":2},{"name":"about","bytes":2},"#,
    r#"{"name":"bytes","bytes":4},{"name":"word","bytes":1},{"name":"ms","bytes":2}]},"#,
    r#""chunk":{"record":[{"name":"id","bytes":2},{"name":"at","bytes":2},"#,
    r#"{"name":"end","bytes":1}]}},"#,
    r#""channels":{"control":{"layout":"control","classes":{"#,
    r#""offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""target":"about","total":"bytes","lease_ms":"ms"}},"#,
    r#""answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""result":"word","retry_ms":"ms"}},"#,
    r#""end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for","moved":"bytes"}},"#,
    r#""end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""result":"word","moved":"bytes"}},"#,
    r#""abort":{"when":{"op":5},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""reason":"word"}},"#,
    r#""abort_answer":{"when":{"op":6},"roles":{"id":"id","sender":"by","receiver":"for"}}}},"#,
    r#""pieces":{"layout":"chunk","to":"node","classes":{"#,
    r#""piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},"#,
    r#""pieces":{"size":"first","order":"strict"},"id":{"lsb":0,"width":4},"#,
    r#""results":{"accepted":1,"busy":2,"no_room":3},"reasons":{"broken":7,"lease":8},"#,
    r#""target":{"keys":"keys-x"},"total_max":1024}}"#
);

/// The table its targets are read by.
const KEYS: &str = r#"{"name":"keys-x","keys":{"5":"demo/pose"}}"#;

/// The keys its two channels are put on.
const CONTROL: &str = "demo/xfer/control";
const PIECES: &str = "demo/xfer/pieces";

/// The number the message every test sends is announced by.
const TARGET: u64 = 5;

/// The node known by `number`.
fn node(number: u64) -> Node {
    Node::from(number) + 0x1000
}

/// A message of `len` bytes, no two of which 251 apart or less are alike.
fn whole(len: usize) -> &'static [u8] {
    (0..len).map(|n| (n % 251) as u8).collect::<Vec<_>>().leak()
}

/// One end of the link.
struct Peer {
    number: u64,
    endpoint: Endpoint<'static, 'static>,
    /// What it says of the next offers, in order; it takes the rest.
    admissions: vec::IntoIter<Admission>,
    events: Vec<Event>,
    received: Vec<Vec<u8>>,
}

/// Two ends of one link, the capture of it, and the ledger it is read into.
struct Loopback {
    now: u64,
    /// The low end, known by 1, which sends; and the high end, known by 2, which receives.
    peers: [Peer; 2],
    /// The key of each channel, by its place in the protocol's list, with what binds it.
    channels: Vec<(&'static str, TransferBinding)>,
    ledger: TransferLedger,
    /// How many samples the capture saw.
    seen: u64,
}

impl Loopback {
    fn new() -> Self {
        Self::of(PROTOCOL)
    }

    /// The link of the endpoints of `protocol`, a protocol called `asked` of two channels.
    fn of(protocol: &str) -> Self {
        let declarations = alloc::format!(
            "#asked={protocol}\n#keys-x={KEYS}\n{CONTROL}=asked@control\n{PIECES}=asked@pieces"
        );
        let mut map = FormatMap::new();
        map.declare_all(&declarations).expect("declared");
        let binding = |key: &str| map.transfer_for(key).expect("a rule").binding.clone();
        let mut channels = vec![(CONTROL, binding(CONTROL)), (PIECES, binding(PIECES))];
        channels.sort_by_key(|(_, binding)| binding.channel);
        assert_eq!(
            channels.iter().map(|(_, b)| b.channel).collect::<Vec<_>>(),
            [0, 1]
        );
        // The endpoints run the protocol the capture reads them by, read once.
        let protocol: &'static Arc<TransferProtocol> =
            Box::leak(Box::new(Arc::clone(&channels[0].1.protocol)));
        let plan = protocol.plan();
        let peer = |number, messages, places: usize| {
            let storage = Storage {
                messages: (0..messages).map(|_| None).collect::<Vec<_>>().leak(),
                receivers: (0..messages).map(|_| None).collect::<Vec<_>>().leak(),
                last_words: (0..messages).map(|_| None).collect::<Vec<_>>().leak(),
                listeners: &mut [],
                places: (0..places)
                    .map(|_| PlaceSlot::default())
                    .collect::<Vec<_>>()
                    .leak(),
                room: vec![0; places * 200].leak(),
            };
            // The program judges what is offered, as `admissions` says.
            let options = Options {
                me: number,
                piece_bytes: 10,
                decides: true,
                continues: true,
                ..Options::default()
            };
            Peer {
                number,
                endpoint: Endpoint::new(plan, options, storage).expect("an endpoint"),
                admissions: Vec::new().into_iter(),
                events: Vec::new(),
                received: Vec::new(),
            }
        };
        Self {
            now: 0,
            peers: [peer(1, 1, 0), peer(2, 0, 1)],
            channels,
            ledger: TransferLedger::new(),
            seen: 0,
        }
    }

    /// Send `len` bytes from the low end to the high one.
    fn send(&mut self, len: usize) -> u32 {
        let to = [Receiver {
            number: 2,
            node: Some(node(2)),
        }];
        let sender = &mut self.peers[0].endpoint;
        sender.send(whole(len), TARGET, None, &to).expect("sent")
    }

    /// Put one sample of the end at `at`, when it has one: the capture sees it, and the other end
    /// is handed it where it is put to that end.
    fn step(&mut self, at: usize) -> bool {
        let mut out = [0; 256];
        let Some(put) = self.peers[at].endpoint.pending(&mut out) else {
            return false;
        };
        let (channel, bytes) = (put.channel, put.bytes.to_vec());
        let to = put.node.filter(|_| put.to == To::Node);
        self.peers[at].endpoint.settle(Outcome::Sent, self.now);
        self.seen += 1;
        let (keyexpr, binding) = &self.channels[channel];
        let sighting = Sighting {
            list: 0,
            from_low: at == 0,
            keyexpr,
            payload: &bytes,
            round_trip_ns: None,
            at: At {
                produced: self.seen,
                record: 0,
                packet: None,
                observed_at_ns: Some(self.now * 1_000_000),
            },
        };
        let told = self.ledger.receive(binding, &sighting).expect("read");
        assert_eq!(told.fault, None, "{:?}", told.class);
        let from = Some(node(self.peers[at].number));
        let Peer {
            number, endpoint, ..
        } = &mut self.peers[1 - at];
        if to.is_some_and(|to| to != node(*number)) {
            return true;
        }
        let read = endpoint.receive(channel, &bytes, from, self.now);
        assert_eq!(read, Ok(()));
        true
    }

    /// Ask each end what came of its messages; what one receives is given back at once.
    fn listen(&mut self) {
        for peer in &mut self.peers {
            while let Some(event) = peer.endpoint.next_event() {
                if let Event::Offered {
                    place, asks: true, ..
                } = event
                {
                    let admission = peer.admissions.next().unwrap_or(Admission::Take);
                    assert!(peer.endpoint.admit(place, admission, self.now));
                }
                if let Event::Received { place, .. } = event {
                    let bytes = peer.endpoint.whole(place).expect("a message");
                    peer.received.push(bytes.to_vec());
                    assert!(peer.endpoint.give_back(place, self.now));
                }
                peer.events.push(event);
            }
        }
    }

    /// Put everything there is to put now.
    fn settle(&mut self) {
        loop {
            let puts = (0..2).filter(|at| self.step(*at)).count();
            self.listen();
            if puts == 0 {
                break;
            }
        }
    }

    /// Let `ms` go by.
    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        self.settle();
        loop {
            let due = self.peers.iter().filter_map(|p| p.endpoint.next_due_ms());
            let Some(due) = due.min().filter(|due| *due <= end) else {
                break;
            };
            self.now = self.now.max(due);
            for peer in &mut self.peers {
                peer.endpoint.poll(self.now);
            }
            self.settle();
        }
        self.now = end;
    }

    /// The one transfer the capture holds.
    fn transfer(&self) -> &Transfer {
        let mut kept = self.ledger.transfers();
        let transfer = kept.next().expect("a transfer");
        assert!(kept.next().is_none(), "one transfer");
        transfer
    }

    /// What the sender was told of its receiver, known by 2.
    fn ended(&self, message: u32) -> (End, Option<u64>) {
        let events = &self.peers[0].events;
        let over = Event::Over { message };
        assert_eq!(events.last(), Some(&over), "{events:?}");
        let ends = events.iter().filter_map(|event| match *event {
            Event::ReceiverEnded {
                message: of,
                receiver: 2,
                end,
                result,
                ..
            } if of == message => Some((end, result)),
            _ => None,
        });
        let ends: Vec<_> = ends.collect();
        assert_eq!(ends.len(), 1, "{events:?}");
        ends[0]
    }

    /// The offers the receiver was told of: one for each message it received or lost.
    fn offers(&self) -> Vec<Offer> {
        let offer = |event: &Event| match *event {
            Event::Received { offer, .. } | Event::Failed { offer, .. } => Some(offer),
            _ => None,
        };
        self.peers[1].events.iter().filter_map(offer).collect()
    }

    /// The protocol's value of the result it names `name`.
    fn result(&self, name: &str) -> u64 {
        let protocol = &self.channels[0].1.protocol;
        let result = OfferResult::of_word(name).expect("a result");
        protocol.results()[result as usize].expect("named")
    }
}

/// The offer of the capture's transfer agrees with the receiver's, and the receiver it names is
/// the one the sender named.
fn agrees(transfer: &Transfer, offer: &Offer) {
    let said = transfer.offer.as_ref().expect("an offer");
    assert_eq!(transfer.id, Some(offer.id));
    assert_eq!(said.role(Role::Sender), offer.sender);
    assert_eq!(said.role(Role::Target), offer.target);
    assert_eq!(said.role(Role::Total), offer.total);
    assert_eq!(offer.sender, Some(1));
    assert_eq!(offer.target, Some(TARGET));
    let numbers: Vec<_> = transfer.receivers.iter().map(|r| r.number).collect();
    assert_eq!(numbers, [Some(2)]);
}

/// What the capture says the one receiver's part came to, and how often it was opened again.
fn part(transfer: &Transfer) -> (EndedAs, u64) {
    let part = transfer.receivers[0].part();
    (part.ended_as(), part.reopened())
}

#[test]
fn a_message_received_and_released_is_one_transfer_released() {
    let mut link = Loopback::new();
    let message = link.send(45);
    link.run(10_000);
    assert_eq!(link.peers[1].received, [whole(45)]);
    let (end, result) = link.ended(message);
    assert_eq!(end, End::Released);

    let offers = link.offers();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].total, Some(45));
    let transfer = link.transfer();
    agrees(transfer, &offers[0]);
    assert_eq!(transfer.state(), State::Released);
    let receiver = &transfer.receivers[0];
    let answer = receiver.answer.as_ref().expect("an answer");
    assert_eq!(answer.role(Role::Result), Some(link.result("accepted")));
    assert_eq!(answer.times, 1);
    assert_eq!(part(transfer), (EndedAs::Released, 0));
    let released = receiver.end_answer.as_ref().expect("an answer to the end");
    assert_eq!(released.role(Role::Result), result);
    let end_said = transfer.end.as_ref().expect("an end");
    assert_eq!(end_said.role(Role::Moved), Some(45));
    assert_eq!(transfer.pieces.seen, 5);
    assert_eq!(transfer.pieces.bytes, 45);
    assert_eq!(transfer.pieces.repeated, 0);
    assert_eq!(transfer.pieces.faulty, 0);
    assert!(transfer.pieces.missing.is_empty());
    let made = transfer.whole.as_ref().expect("the message");
    assert_eq!(made.bytes, 45);
    assert_eq!(made.target, Some(TARGET));
    assert_eq!(made.key, Ok(String::from("demo/pose")));
    assert!(receiver.abort.is_none() && transfer.abort.is_none());
}

/// The protocol's pieces stand in the order they arrive, and say no place of their own.
fn arriving() -> String {
    let in_turn = PROTOCOL.replace(r#""index":"at","last":"end""#, "");
    let in_turn = in_turn.replace(r#""id":"id",}"#, r#""id":"id"}"#);
    in_turn.replace(
        r#""pieces":{"size":"first","order":"strict"}"#,
        r#""pieces":{"order":"arrival"}"#,
    )
}

#[test]
fn pieces_in_arrival_order_are_one_transfer_joined_as_they_came() {
    let mut link = Loopback::of(&arriving());
    let message = link.send(45);
    link.run(10_000);
    assert_eq!(link.peers[1].received, [whole(45)]);
    assert_eq!(link.ended(message).0, End::Released);
    let offers = link.offers();
    assert_eq!(offers.len(), 1);
    let transfer = link.transfer();
    agrees(transfer, &offers[0]);
    assert_eq!(transfer.state(), State::Released);
    assert_eq!((transfer.pieces.seen, transfer.pieces.bytes), (5, 45));
    assert_eq!((transfer.pieces.repeated, transfer.pieces.faulty), (0, 0));
    let made = transfer.whole.as_ref().expect("the message");
    assert_eq!(made.bytes, 45);
    assert_eq!(made.key, Ok(String::from("demo/pose")));
}

#[test]
fn a_busy_receiver_asked_again_is_one_transfer_answered_twice() {
    let mut link = Loopback::new();
    link.peers[1].admissions = vec![Admission::Refuse(Refusal::Busy)].into_iter();
    let message = link.send(30);
    link.run(10_000);
    assert_eq!(link.peers[1].received, [whole(30)]);
    assert_eq!(link.ended(message).0, End::Released);

    // While no receiver has taken it, the sender asks again under the same id.
    let offers = link.offers();
    assert_eq!(offers.len(), 1);
    let transfer = link.transfer();
    agrees(transfer, &offers[0]);
    assert_eq!(transfer.offer.as_ref().map(|said| said.times), Some(2));
    let answer = transfer.receivers[0].answer.as_ref().expect("an answer");
    assert_eq!(answer.times, 2);
    assert_eq!(answer.role(Role::Result), Some(link.result("accepted")));
    assert_eq!(part(transfer), (EndedAs::Released, 1));
    assert_eq!(transfer.state(), State::Released);
    assert_eq!(transfer.pieces.bytes, 30);
}

#[test]
fn a_message_refused_is_a_transfer_refused_and_never_moved() {
    let mut link = Loopback::new();
    link.peers[1].admissions = vec![Admission::Refuse(Refusal::NoRoom { room: 0 })].into_iter();
    let message = link.send(30);
    link.run(10_000);
    assert!(link.peers[1].received.is_empty());
    let (end, result) = link.ended(message);
    assert_eq!(end, End::Refused);
    assert_eq!(result, Some(link.result("no_room")));

    let transfer = link.transfer();
    let answer = transfer.receivers[0].answer.as_ref().expect("an answer");
    assert_eq!(answer.role(Role::Result), result);
    assert_eq!(part(transfer), (EndedAs::Refused, 0));
    assert_eq!(transfer.state(), State::Offered);
    assert_eq!(transfer.pieces.seen, 0);
    assert!(transfer.whole.is_none() && transfer.end.is_none());
}

#[test]
fn a_message_its_sender_gives_up_is_a_transfer_aborted_by_its_sender() {
    let mut link = Loopback::new();
    let message = link.send(45);
    while link.ledger.transfers().all(|t| t.pieces.seen < 2) {
        let sent = link.step(0);
        let answered = link.step(1);
        assert!(sent || answered, "nothing to put");
        link.listen();
    }
    let broken = 7;
    assert!(link.peers[0].endpoint.cancel(message, broken));
    link.run(10_000);
    assert!(link.peers[1].received.is_empty());
    assert_eq!(link.ended(message).0, End::Cancelled);

    let failed = link.peers[1].events.iter().find_map(|event| match *event {
        Event::Failed {
            why, reason, bytes, ..
        } => Some((why, reason, bytes)),
        _ => None,
    });
    let (why, reason, bytes) = failed.expect("the receiver lost it");
    assert_eq!((why, reason), (Failure::Aborted, Some(broken)));

    let offers = link.offers();
    let transfer = link.transfer();
    agrees(transfer, &offers[0]);
    assert_eq!(transfer.state(), State::Aborted);
    assert_eq!(transfer.pieces.bytes, bytes);
    let receiver = &transfer.receivers[0];
    let given_up = receiver.abort.as_ref().expect("given up with its receiver");
    assert_eq!(given_up.by, Side::Sender);
    assert_eq!(part(transfer), (EndedAs::Aborted, 0));
    assert_eq!(given_up.said.role(Role::Reason), Some(broken));
    assert!(transfer.whole.is_none());
}
