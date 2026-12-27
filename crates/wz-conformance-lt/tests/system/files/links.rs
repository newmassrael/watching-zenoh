// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the links tell of the sockets they are over: a tap that keeps nothing, and an upper tester
//! that is dialled or is not there.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use sce_rust_runtime::json::Value;
use sce_rust_runtime::test::{Crossing, Message, SystemAdapter};
use socket2::SockRef;
use wz_conformance_lt::adapter::{AdapterControl, Asked, Environment, LinkEnd, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::fault::{Ended, Fault, HostError, Opening, Unmade, Unsent};
use wz_conformance_lt::pixit::{ComponentEnd, TestLinkPixit};
use wz_conformance_lt::stream_link::{Closed, Heard, LinkEvent, Split, BESIDE_ITS_OCTETS};
use wz_conformance_lt::tap::{Direction, Tap, TappedLink};
use wz_host_test_support::refusing_port;
use wz_host_test_support::stall::until;

use crate::world::{batch, environment, linked, listening, octets, rest, Full, Kept, KEY};

/// The refusal of [`Full`].
fn full() -> HostError {
    HostError {
        kind: io::ErrorKind::StorageFull,
        text: "full".to_string(),
    }
}

#[test]
fn a_tap_that_refuses_octets_is_heard_and_the_link_goes_on() {
    let (mut link, heard, mut peer) = linked(Arc::new(Full), &Cancel::default());
    let message = batch(&[1]);
    assert_eq!(link.write(&message, None), Ok(0..=0));
    let mut written = vec![0u8; message.len()];
    peer.read_exact(&mut written).expect("the write");
    assert_eq!(written, message);
    let said = until("the refusal", || heard.try_recv().ok());
    assert_eq!(said, Heard::Untapped(KEY, full()));
}

/// The run asks for nothing after the send, so only the adapter's end hears the refusal.
#[test]
fn a_tap_that_refuses_the_last_octets_is_a_fault_once_the_adapter_is_gone() {
    let (_implementation, address) = listening();
    let mut adapter = LiveAdapter::new(environment(Some(Arc::new(Full))));
    let end = LinkEnd::Dial {
        to: address,
        from: None,
    };
    adapter
        .link("link", end, "StreamBatch", None)
        .expect("the link");
    adapter.send("link", &octets("StreamBatch", &batch(&[1])), 0);
    let faults = adapter.faults();
    drop(adapter);
    assert_eq!(
        *faults.lock().unwrap(),
        [Fault::Untapped {
            port: "link".to_string(),
            error: full(),
        }]
    );
}

/// A tap that keeps nothing, and says so only once it is let.
struct FullWhenLet {
    asked: AtomicBool,
    lets: Mutex<Receiver<()>>,
}

impl Tap for FullWhenLet {
    fn octets(
        &self,
        link: &TappedLink,
        direction: Direction,
        at: Duration,
        octets: &[u8],
    ) -> io::Result<()> {
        self.asked.store(true, Ordering::SeqCst);
        let lets = self.lets.lock().expect("a tap that did not panic");
        lets.recv().expect("the test lets it");
        Full.octets(link, direction, at, octets)
    }
}

/// The tap refuses what the link read while the adapter goes: it is let once the adapter has shut
/// the link, after which nothing but the adapter's last look hears it.
#[test]
fn a_refusal_that_comes_as_the_adapter_goes_is_a_fault() {
    let (implementation, address) = listening();
    let (let_go, lets) = mpsc::channel();
    let tap = Arc::new(FullWhenLet {
        asked: AtomicBool::new(false),
        lets: Mutex::new(lets),
    });
    let mut adapter = LiveAdapter::new(environment(Some(tap.clone())));
    adapter
        .dial_tmp("ut", address, "TmpUpper", 8)
        .expect("the channel");
    let (mut peer, _) = implementation.accept().expect("the dial");
    peer.write_all(&[0]).expect("the first octet of a length");
    until("the read of it", || tap.asked.load(Ordering::SeqCst));
    let faults = adapter.faults();
    let going = thread::spawn(move || drop(adapter));
    assert_eq!(rest(&mut peer), []);
    let_go.send(()).expect("the tap waits");
    until("the end of the adapter", || going.is_finished());
    going.join().expect("the adapter goes");
    let refused = Fault::Untapped {
        port: "ut".to_string(),
        error: full(),
    };
    assert_eq!(*faults.lock().unwrap(), [refused]);
}

/// The port of a channel that was not made is free: a second dial is refused by the address, not
/// by a port the adapter holds.
#[test]
fn an_upper_tester_that_does_not_listen_is_told_from_a_link() {
    let gone = refusing_port();
    let mut adapter = LiveAdapter::new(environment(None));
    for _ in 0..2 {
        let refused = adapter
            .dial_tmp("ut", gone.addr(), "TmpUpper", 8)
            .expect_err("nothing listens");
        assert_eq!(refused.what, Opening::UpperTester);
        assert!(
            matches!(refused.why, Unmade::Undialled { to, from: None, .. } if to == gone.addr()),
            "{refused:?}"
        );
    }
}

#[test]
fn the_channel_to_the_upper_tester_is_dialled() {
    let (upper, address) = listening();
    let mut adapter = LiveAdapter::new(environment(None));
    adapter
        .dial_tmp("ut", address, "TmpUpper", 8)
        .expect("the channel");
    let (mut peer, _) = upper.accept().expect("the dial");
    adapter.send("ut", &octets("TmpLower", &[0xa1]), 0);
    drop(adapter);
    assert_eq!(rest(&mut peer), [0, 0, 0, 1, 0xa1]);
}

/// How many octets `peer` writes, over and over those of `message`, before its host takes no more.
fn fills(peer: &mut TcpStream, message: &[u8]) -> usize {
    /// More than any host holds for one connection.
    const PAST_ANY: usize = 1 << 30;
    peer.set_nonblocking(true).expect("a stream that is asked");
    let mut written = 0;
    while written < PAST_ANY {
        match peer.write(&message[written % message.len()..]) {
            Ok(taken) => written += taken,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                peer.set_nonblocking(false).expect("a stream that waits");
                return written;
            }
            Err(error) => panic!("the write failed: {error}"),
        }
    }
    panic!("a line nobody reads took {written} octets");
}

/// The message of the next arrival in `heard`, waited for.
fn message(heard: &Receiver<Heard>) -> Vec<u8> {
    match until("a message", || heard.try_recv().ok()) {
        Heard::Link(arrival) => match arrival.event {
            LinkEvent::Message { octets, .. } => octets,
            other => panic!("{other:?} is no message"),
        },
        other => panic!("{other:?} is no arrival"),
    }
}

/// The peer writes until its host takes no more, which a link that is read never comes to, and of
/// it the held link has heard no more than the message its reader waited for as the hold began.
/// All of it is heard once the hold ends.
#[test]
fn a_held_link_fills_and_is_heard_whole_once_its_hold_ends() {
    let (link, heard, mut peer) = linked(Arc::new(Kept::default()), &Cancel::default());
    link.hold(true);
    let one = batch(&[7; 5000]);
    let written = fills(&mut peer, &one);
    let early = heard.try_iter().count();
    assert!(early <= 1, "{early} messages of a held link");
    link.hold(false);
    let left = one.len() - written % one.len();
    peer.write_all(&one[one.len() - left..]).expect("the rest");
    for at in early..(written + left) / one.len() {
        assert_eq!(message(&heard), one, "message {at}");
    }
}

/// The implementation sends more than the run is handed of a link. It never finds the link full, and
/// the fault is no fault until the run has taken what came before it, so a verdict reached on that
/// stands however far ahead of the run the implementation is. Turned red by a link that stops
/// reading at its bound, and by one that says at once that it is past it.
#[test]
fn a_link_past_its_most_is_read_on_and_is_a_fault_in_its_place() {
    /// More than the hosts of both ends hold for a connection nobody reads.
    const FLOOD: usize = 64 << 20;
    let handed = [batch(&[1]), batch(&[2])];
    let most = handed.concat().len() + 2 * BESIDE_ITS_OCTETS;
    let (listener, address) = listening();
    let mut adapter = LiveAdapter::new(Environment {
        most,
        ..environment(None)
    });
    let end = LinkEnd::Dial {
        to: address,
        from: None,
    };
    adapter
        .link("link", end, "StreamBatch", None)
        .expect("the link");
    adapter.send("link", &octets("StreamBatch", &batch(&[0])), 0);
    let (mut peer, _) = listener.accept().expect("the dial");
    peer.write_all(&handed.concat()).expect("two batches");
    peer.set_nonblocking(true).expect("a stream that is asked");
    // As much as a look may write, since the wait sleeps between two looks.
    let one = batch(&[7; 5000]).repeat(200);
    let mut written = 0;
    until("the lower tester's reading of the flood", || {
        match peer.write(&one[written % one.len()..]) {
            Ok(taken) => written += taken,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => panic!("the write failed: {error}"),
        }
        written >= FLOOD
    });

    let faults = adapter.faults();
    assert_eq!(*faults.lock().unwrap(), [], "nothing is taken yet");
    let mut taken = Vec::new();
    until("the fault", || {
        taken.extend(adapter.take_inputs_due(1));
        !faults.lock().unwrap().is_empty()
    });
    let taken: Vec<_> = taken
        .into_iter()
        .map(|(_, crossing)| match crossing {
            Crossing::Octets { octets, .. } => octets,
            other => panic!("{other:?} is no octets"),
        })
        .collect();
    assert_eq!(taken, handed);
    let over = Fault::Ended {
        port: "link".to_string(),
        how: Ended::Overrun { most },
    };
    assert_eq!(*faults.lock().unwrap(), [over]);
}

fn is_end(heard: Heard) -> bool {
    match heard {
        Heard::Link(arrival) => matches!(arrival.event, LinkEvent::Closed { .. }),
        _ => false,
    }
}

/// A tap that keeps the ends of links it is told, or refuses each.
#[derive(Default)]
struct Ends {
    kept: Mutex<Vec<(String, Closed)>>,
    refuses: bool,
}

impl Tap for Ends {
    fn octets(
        &self,
        _link: &TappedLink,
        _direction: Direction,
        _at: Duration,
        _octets: &[u8],
    ) -> io::Result<()> {
        Ok(())
    }

    fn ended(&self, link: &TappedLink, _at: Duration, how: Closed) -> io::Result<()> {
        if self.refuses {
            return Err(io::Error::new(io::ErrorKind::StorageFull, "full"));
        }
        let mut kept = self.kept.lock().expect("a tap that did not panic");
        kept.push((link.port.clone(), how));
        Ok(())
    }
}

#[test]
fn a_tap_is_told_how_the_implementation_ended_its_link() {
    for how in [Closed::Eof, Closed::Reset] {
        let ends = Arc::new(Ends::default());
        let tap = Arc::clone(&ends) as Arc<dyn Tap>;
        let (_link, heard, peer) = linked(tap, &Cancel::default());
        if how == Closed::Reset {
            let reset = SockRef::from(&peer).set_linger(Some(Duration::ZERO));
            reset.expect("a peer that resets");
        }
        drop(peer);
        until("the end of the link", || heard.try_iter().any(is_end));
        let kept = ends.kept.lock().expect("a tap that did not panic");
        assert_eq!(*kept, [("link".to_string(), how)]);
    }
}

/// The drop of the link waits for its reader, which then has told all it tells.
#[test]
fn a_tap_is_told_of_no_end_the_lower_tester_made() {
    for cancels in [true, false] {
        let ends = Arc::new(Ends::default());
        let cancel = Cancel::default();
        let (link, _heard, _peer) = linked(Arc::clone(&ends) as Arc<dyn Tap>, &cancel);
        if cancels {
            cancel.cancel();
        }
        drop(link);
        let kept = ends.kept.lock().expect("a tap that did not panic");
        assert_eq!(*kept, [], "by a cancel: {cancels}");
    }
}

#[test]
fn a_tap_that_refuses_an_end_is_heard() {
    let ends = Ends {
        refuses: true,
        ..Ends::default()
    };
    let (_link, heard, peer) = linked(Arc::new(ends), &Cancel::default());
    drop(peer);
    let said = until("the refusal", || heard.try_recv().ok());
    assert_eq!(said, Heard::Untapped(KEY, full()));
}

/// Each of the two ends a hold with a reader inside it, whose link is then gone.
#[test]
fn a_held_link_ends_by_a_cancel_and_by_its_drop() {
    for cancels in [true, false] {
        let cancel = Cancel::default();
        let (link, heard, mut peer) = linked(Arc::new(Kept::default()), &cancel);
        link.hold(true);
        // The message the reader may wait for already, after which it is held.
        peer.write_all(&batch(&[1])).expect("a batch");
        if cancels {
            cancel.cancel();
            until("the end of the link", || heard.try_iter().any(is_end));
        }
        let going = thread::spawn(move || drop(link));
        until("the end of the reader", || going.is_finished());
        going.join().expect("the link goes");
    }
}

/// A link of each end is dialled and not read, and the peer writes until its host takes no more.
#[cfg(target_os = "linux")]
#[test]
fn little_fills_a_narrow_link() {
    let [wide, narrow] = [ComponentEnd::Accepts, ComponentEnd::AcceptsNarrow].map(|end| {
        let pixit = TestLinkPixit {
            lt_locator: Some("tcp/127.0.0.1:0".to_string()),
            ..TestLinkPixit::default()
        };
        let Ok(LinkEnd::Accept(listener)) = LinkEnd::of_pixit(end, &pixit) else {
            panic!("{end:?} is a listener's");
        };
        let address = listener.local_addr().expect("its address");
        let mut peer = TcpStream::connect(address).expect("the dial");
        let _unread = listener.accept().expect("the dial is taken");
        fills(&mut peer, &[7; 4096])
    });
    assert!(4 * narrow < wide, "{narrow} octets of {wide}");
}

/// What a component asks on the control port of these tests.
struct Asks(Asked);

/// The crossing that asks `asked`.
fn asks(asked: Asked) -> Crossing {
    Crossing::Value(Message::new("ac.asks", Asks(asked), "AcAsks", |_| {
        Value::Null
    }))
}

fn control() -> Option<AdapterControl> {
    Some(AdapterControl {
        port: "ac".to_string(),
        link_closed: |_| panic!("the implementation of these tests ends no link"),
        asked_of: |message| message.value_as::<Asks>().map(|asks| asks.0),
    })
}

/// The reading of a link is held and let go of by its control port. A hold before the
/// implementation dialled is a fault.
#[test]
fn a_control_port_holds_the_reading_of_its_link() {
    let (listener, address) = listening();
    let mut adapter = LiveAdapter::new(environment(None));
    adapter
        .link("link", LinkEnd::Accept(listener), "StreamBatch", control())
        .expect("the link");
    adapter.send("ac", &asks(Asked::Hold(true)), 0);
    let faults = adapter.faults();
    let before = Fault::Unsent {
        port: "link".to_string(),
        why: Unsent::BeforeDial,
    };
    assert_eq!(*faults.lock().unwrap(), [before]);

    let mut peer = TcpStream::connect(address).expect("the dial");
    let one = batch(&[7; 5000]);
    peer.write_all(&one).expect("a batch");
    // What arrives after a send at 0 is an input of the instant after it.
    until("the first batch", || !adapter.take_inputs_due(1).is_empty());
    adapter.send("ac", &asks(Asked::Hold(true)), 0);
    fills(&mut peer, &one);
    let held = adapter.take_inputs_due(1).len();
    assert!(held <= 1, "{held} batches of a held link");
    adapter.send("ac", &asks(Asked::Hold(false)), 0);
    until("the batches after the hold", || {
        adapter.take_inputs_due(1).len() > 1
    });
    assert_eq!(faults.lock().unwrap().len(), 1, "no other fault");
}

/// The lower tester ends its link where a component asks: the implementation finds the end of the
/// stream after all it was sent, the run is told of what came before and of no end, and a later send
/// is a fault of the run's own.
#[test]
fn a_control_port_ends_its_link() {
    let (listener, address) = listening();
    let kept = Arc::new(Kept::default());
    let mut adapter = LiveAdapter::new(environment(Some(Arc::clone(&kept) as Arc<dyn Tap>)));
    let end = LinkEnd::Dial {
        to: address,
        from: None,
    };
    adapter
        .link("link", end, "StreamBatch", control())
        .expect("the link");
    let sent = batch(&[7]);
    adapter.send("link", &octets("StreamBatch", &sent), 0);
    let (mut peer, _) = listener.accept().expect("the dial");
    let came = batch(&[8, 9]);
    peer.write_all(&came).expect("a batch");
    until("the batch", || !adapter.take_inputs_due(1).is_empty());
    adapter.send("ac", &asks(Asked::Close), 0);
    assert_eq!(rest(&mut peer), sent);
    // The reader has gone with the link, so what it heard last is there to be taken.
    assert_eq!(adapter.take_inputs_due(1).len(), 0);
    let faults = adapter.faults();
    assert_eq!(*faults.lock().unwrap(), []);

    for asked in ["link", "ac"] {
        let again = match asked {
            "link" => octets("StreamBatch", &sent),
            _ => asks(Asked::Close),
        };
        adapter.send(asked, &again, 0);
    }
    let after = Fault::Unsent {
        port: "link".to_string(),
        why: Unsent::AfterOwnEnd,
    };
    assert_eq!(
        after.to_string(),
        "system port link: a send after the lower tester ended the link"
    );
    assert_eq!(*faults.lock().unwrap(), [after.clone(), after]);
    assert_eq!(
        kept.told(),
        [
            (Direction::ToImplementation, sent),
            (Direction::FromImplementation, came[..2].to_vec()),
            (Direction::FromImplementation, came[2..].to_vec()),
        ]
    );
}

/// What a component joins reaches the implementation in one write, which each of its messages names,
/// and the next one leaves on its own again.
#[test]
fn a_control_port_joins_messages_into_one_write() {
    let (listener, address) = listening();
    let kept = Arc::new(Kept::default());
    let mut adapter = LiveAdapter::new(environment(Some(Arc::clone(&kept) as Arc<dyn Tap>)));
    let end = LinkEnd::Dial {
        to: address,
        from: None,
    };
    adapter
        .link("link", end, "StreamBatch", control())
        .expect("the link");
    let sent = [batch(&[1]), batch(&[2, 3]), batch(&[4]), batch(&[5])];
    adapter.send("ac", &asks(Asked::Join(2)), 0);
    adapter.send("link", &octets("StreamBatch", &sent[0]), 0);
    let (mut peer, _) = listener.accept().expect("the dial");
    adapter.send("link", &octets("StreamBatch", &sent[1]), 0);
    assert_eq!(kept.told(), [], "written before the last of them came");
    for message in &sent[2..] {
        adapter.send("link", &octets("StreamBatch", message), 0);
    }
    let writes = [sent[..3].concat(), sent[3].clone()];
    let told = writes
        .clone()
        .map(|write| (Direction::ToImplementation, write));
    assert_eq!(kept.told(), told);
    let crossed = adapter.crossings().lock().unwrap().clone();
    let named = crossed.iter().filter_map(|crossed| crossed.octets.as_ref());
    let named: Vec<(u64, u64)> = named.map(|span| (span.first, span.last)).collect();
    assert_eq!(named, [(0, 0), (0, 0), (0, 0), (1, 1)]);
    let faults = adapter.faults();
    drop(adapter);
    assert_eq!(rest(&mut peer), writes.concat());
    assert_eq!(*faults.lock().unwrap(), []);
}

/// A join of one message is a fault. While a message waits for others, a component may ask for
/// nothing that would lose it, and a run that ends then has not written it, which is a fault too
/// unless the run was cancelled.
#[test]
fn messages_that_wait_for_a_write_are_not_lost_unsaid() {
    let split = Split {
        first_octets: 1,
        gap: Duration::ZERO,
    };
    for cancels in [false, true] {
        let (listener, address) = listening();
        let cancel = Cancel::default();
        let mut placed = environment(None);
        placed.cancel = cancel.clone();
        let mut adapter = LiveAdapter::new(placed);
        let end = LinkEnd::Dial {
            to: address,
            from: None,
        };
        adapter
            .link("link", end, "StreamBatch", control())
            .expect("the link");
        let said = |faults: &[Fault]| faults.iter().map(Fault::to_string).collect::<Vec<_>>();
        let faults = adapter.faults();
        adapter.send("ac", &asks(Asked::Join(0)), 0);
        assert_eq!(
            said(&faults.lock().unwrap()),
            ["system port ac: a join of a message with none after it"]
        );
        // Nothing waits yet, so the last ask is what counts.
        adapter.send("ac", &asks(Asked::Split(split)), 0);
        adapter.send("ac", &asks(Asked::Join(1)), 0);
        adapter.send("link", &octets("StreamBatch", &batch(&[1])), 0);
        let (mut peer, _) = listener.accept().expect("the dial");
        for asked in [Asked::Split(split), Asked::Join(1), Asked::Close] {
            adapter.send("ac", &asks(asked), 0);
        }
        let waits =
            |port: &str| format!("system port {port}: messages still wait to leave as one write");
        assert_eq!(said(&faults.lock().unwrap()[1..]), vec![waits("ac"); 3]);
        adapter.send("ac", &asks(Asked::Hold(false)), 0);
        if cancels {
            cancel.cancel();
        }
        drop(adapter);
        let last = said(&faults.lock().unwrap()[4..]);
        assert_eq!(last, vec![waits("link"); usize::from(!cancels)]);
        assert_eq!(rest(&mut peer), []);
    }
}
