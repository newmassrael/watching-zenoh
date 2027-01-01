// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a session cuts and joins what it sends, read off the frames its link is handed: the budget
//! of a frame, by what both sides advertise and by how the link carries each class, and the frame
//! a batch window keeps open for each conduit.

use alloc::vec::Vec;

use super::params;
use super::recorded_sends::{established, handshaking_over, Recorded, RecordingLink};
use crate::inbound::{parse_inbound, InboundFrame};
use crate::network_message::parse_frame_payload;
use crate::peer_init_caps::PeerInitCaps;
use crate::qos::Priority;
use crate::reliability::Reliability;

/// A session over `link` whose own batch is unstated, established with a peer that advertised
/// `batch_size`, or with one not heard from.
fn with_peer_batch(link: RecordingLink, batch_size: Option<u16>) -> Recorded {
    let mut params = params();
    params.batch_size = 0;
    let (actions, link) = handshaking_over(link, params);
    actions.set_peer_init_caps(batch_size.map(|batch_size| PeerInitCaps {
        seq_num_res: 2,
        req_id_res: 2,
        batch_size,
    }));
    actions.enter_established();
    (actions, link)
}

/// A frame's number, its conduit's priority and how many messages it holds.
fn read(frame: &[u8]) -> (u64, Priority, usize) {
    let InboundFrame::Frame {
        sn,
        priority,
        payload,
        ..
    } = parse_inbound(frame).expect("a frame reads")
    else {
        panic!("no Frame: {frame:02x?}");
    };
    let messages = parse_frame_payload(&payload).expect("its messages read");
    (sn, priority, messages.len())
}

/// A batch size this side leaves unset, a configured 0, and one its peer states none of are no
/// bound: the budget is the wire's ceiling and not nothing. Turned red by either read as a bound.
#[test]
fn a_batch_left_unset_bounds_nothing_on_either_side() {
    let (actions, _link) = with_peer_batch(RecordingLink::default(), None);
    assert_eq!(actions.negotiated_batch_mtu(), usize::from(u16::MAX));
    actions.set_peer_init_caps(Some(PeerInitCaps::from_init_body(None)));
    assert_eq!(actions.negotiated_batch_mtu(), usize::from(u16::MAX));
}

/// The peer's batch cuts a put this side would send whole. Turned red by a budget read off this
/// side's own advertisement alone.
#[test]
fn a_peers_smaller_batch_cuts_a_put() {
    const PEER: u16 = 64;
    let sent = |batch_size| {
        let (actions, link) = with_peer_batch(RecordingLink::default(), batch_size);
        actions
            .send_push_literal("home/bulk", &[0x5A; 200], true)
            .expect("sent");
        link.frames()
    };
    assert_eq!(sent(None).len(), 1, "CONTROL: one frame holds it");
    let cut = sent(Some(PEER));
    assert!(cut.len() > 1);
    for (frame, _, _) in &cut {
        assert!(frame.len() <= usize::from(PEER));
    }
}

/// The longest frame of `class` that puts of lengths about `BATCH` leave, each put's frames of
/// that class alone.
fn longest(session: &Recorded, class: Reliability) -> usize {
    let (actions, link) = session;
    let before = link.count();
    for size in BATCH / 4..=BATCH {
        actions
            .send_push_literal(
                "home/bulk",
                &alloc::vec![0x5A; size],
                class == Reliability::Reliable,
            )
            .expect("sent");
    }
    link.frames()[before..]
        .iter()
        .map(|(frame, carried, _)| {
            assert_eq!(*carried, class);
            frame.len()
        })
        .max()
        .expect("frames left")
}

/// The batch the peer of a link that writes lengths advertises.
const BATCH: usize = 128;

/// A stream's batch holds its length and its frame together, as zenoh and zenoh-pico size it to
/// write and to read, so the longest frame leaves the length its room and no more. Turned red by
/// a frame that fills the batch, which the peer drops, or by a budget short of it.
#[test]
fn a_streams_frame_leaves_its_batch_the_room_of_the_length() {
    let session = with_peer_batch(RecordingLink::streamed(None), Some(BATCH as u16));
    let length = crate::link::STREAM_BATCH_LENGTH_BYTES;
    assert_eq!(session.0.negotiated_batch_mtu(), BATCH);
    assert_eq!(session.0.batch_envelope_bytes(), length);
    for class in [Reliability::Reliable, Reliability::BestEffort] {
        assert_eq!(longest(&session, class), BATCH - length, "{class:?}");
    }
}

/// On a link that carries best-effort frames on datagrams beside its stream, a best-effort frame
/// fills the datagram with no length in front and a reliable one the stream's batch. Turned red by
/// one budget for both classes.
#[test]
fn a_datagram_beside_a_stream_bounds_the_best_effort_frames_alone() {
    const COMPANION: usize = 60;
    let link = RecordingLink::streamed(Some(COMPANION));
    let session = with_peer_batch(link, Some(BATCH as u16));
    let length = crate::link::STREAM_BATCH_LENGTH_BYTES;
    for (class, budget, envelope) in [
        (Reliability::Reliable, BATCH - length, length),
        (Reliability::BestEffort, COMPANION, 0),
    ] {
        let limits = session.0.negotiated_tx_limits_for(class);
        assert_eq!(limits.map(|(budget, _)| budget), Some(budget), "{class:?}");
        assert_eq!(session.0.batch_envelope_bytes_for(class), envelope);
        assert_eq!(longest(&session, class), budget, "{class:?}");
    }
}

/// A window, open from its start to its stop.
mod window {
    use super::*;
    #[cfg(feature = "transport-qos")]
    use crate::session_actions::bundle_tests::recorded_sends::holds;
    use crate::session_actions::bundle_tests::{PlainRuntime, StillClock};

    type TestActions = crate::session_actions::SessionLinkActions<PlainRuntime, StillClock>;

    /// A session whose window is open, of a conduit for each priority where `qos`.
    fn opened(qos: bool) -> Recorded {
        let (actions, link) = established(params());
        #[cfg(feature = "transport-qos")]
        if qos {
            assert!(actions.set_qos_offer(true));
        }
        #[cfg(not(feature = "transport-qos"))]
        assert!(!qos, "the build has one conduit");
        actions.batch_start().expect("started");
        (actions, link)
    }

    /// Puts made in the window leave in one frame: the first put's own frame with the messages of
    /// the others behind it, numbered once, and counted on their conduit until it leaves. After the
    /// stop a put leaves alone. Turned red by a message that takes a number of its own, by a frame
    /// of other bytes than the puts sent apart, or by a stop that leaves the window open.
    #[test]
    fn its_puts_leave_in_one_frame_of_the_bytes_they_have_apart() {
        let put = |session: &Recorded, value: u8| {
            session
                .0
                .send_push_literal("home/batch", &[value; 3], true)
                .expect("sent");
        };
        let apart = established(params());
        let session = opened(false);
        for value in 0..3 {
            put(&apart, value);
            put(&session, value);
        }
        let (actions, link) = &session;
        assert_eq!(link.count(), 0, "the window holds them");
        assert_eq!(actions.batch_staged_messages(Priority::DEFAULT), 3);
        actions.batch_flush().expect("flushed");
        assert_eq!(actions.batch_staged_messages(Priority::DEFAULT), 0);
        let apart = apart.1.frames();
        assert_eq!(apart.len(), 3, "CONTROL: each a frame");
        // Behind the first, each without its header and its one byte of number.
        let joined = [&apart[0].0[..], &apart[1].0[2..], &apart[2].0[2..]].concat();
        assert_eq!(link.frames()[0].0, joined);

        put(&session, 3);
        assert_eq!(link.count(), 1, "the flush left the window open");
        actions.batch_stop().expect("stopped");
        assert_eq!(link.count(), 2);
        put(&session, 4);
        let read: Vec<_> = link
            .frames()
            .iter()
            .map(|(frame, _, _)| super::read(frame))
            .collect();
        assert_eq!(
            read,
            [
                (0, Priority::DEFAULT, 3),
                (1, Priority::DEFAULT, 1),
                (2, Priority::DEFAULT, 1)
            ]
        );
    }

    /// An express put joins the open frame and sends it at once. Turned red by an express put that
    /// waits, or that leaves in a frame of its own.
    #[test]
    fn an_express_put_sends_the_frame_it_joins() {
        let (actions, link) = opened(false);
        actions
            .send_push_literal("home/batch", b"plain", true)
            .expect("sent");
        assert_eq!(link.count(), 0, "CONTROL: a put waits");
        let express = crate::metadata::PushMetadata {
            qos: Some(crate::sample::QosLevel::from_raw(1 << 4)),
            ..Default::default()
        };
        actions
            .send_push_with_meta_literal("home/batch", b"urgent", true, &express)
            .expect("sent");
        assert_eq!(link.count(), 1);
        assert_eq!(read(&link.frames()[0].0).2, 2);
    }

    /// A Push its sender calls express leaves at once by each way a session is handed one, though the
    /// QoS it is written with does not say it, as no QoS of a build without `pubsub-qos` does. Turned
    /// red by a send that reads the flag off the message alone: answered as sent, it waits for a flush.
    #[test]
    fn a_push_its_sender_calls_express_leaves_whatever_its_own_qos_says() {
        use crate::network_message::NetworkMessage;
        use crate::session_actions::SendAs;
        let push = || {
            crate::push_build::build_push_literal("home/batch", b"urgent").expect("a Push is built")
        };
        let message = || NetworkMessage::Push(alloc::boxed::Box::new(push()));
        type Way<'a> = &'a dyn Fn(&TestActions, bool);
        let plain: Way<'_> = &|actions, express| {
            let key = crate::named_key::NamedKey::literal("home/batch").expect("a key");
            let send = SendAs {
                reliable: true,
                express,
                priority: Priority::DEFAULT,
            };
            let sent = actions.send_plain_put_qos(key, b"urgent", None, send);
            assert_eq!(sent, Some(Ok(())));
        };
        let waiting: Way<'_> = &|actions, express| {
            actions
                .send_network_message_qos(message(), true, express, Priority::DEFAULT)
                .expect("sent");
        };
        let asked_once: Way<'_> = &|actions, express| {
            actions
                .try_send_network_message_qos(&message(), true, express, Priority::DEFAULT)
                .expect("sent");
        };
        let promised: Way<'_> = &|actions, express| {
            let room = actions
                .try_reserve_wire_room(true, Priority::DEFAULT)
                .expect("the session sends")
                .expect("the link has room");
            actions
                .send_network_message_reserved(message(), true, express, Priority::DEFAULT, room)
                .expect("sent");
        };
        for (way, send) in [plain, waiting, asked_once, promised]
            .into_iter()
            .enumerate()
        {
            let (actions, link) = opened(false);
            send(&actions, false);
            assert_eq!(link.count(), 0, "CONTROL: way {way} waits in the window");
            send(&actions, true);
            assert_eq!(link.count(), 1, "way {way}");
            assert_eq!(read(&link.frames()[0].0).2, 2, "way {way}");
        }
    }

    /// A put past the batch sends the open frame and then goes in fragments, so the order is the
    /// puts'. Turned red by fragments that overtake what was staged before them.
    #[test]
    fn a_put_past_the_batch_goes_in_fragments_behind_the_open_frame() {
        let mut params = params();
        params.batch_size = 64;
        let (actions, link) = established(params);
        actions.batch_start().expect("started");
        for size in [5, 200] {
            actions
                .send_push_literal("home/batch", &alloc::vec![0x5A; size], true)
                .expect("sent");
        }
        let kinds: Vec<_> = link
            .frames()
            .iter()
            .map(|(frame, _, _)| frame[0] & 0x1f)
            .collect();
        assert!(kinds.len() > 2);
        assert_eq!(kinds[0], wz_codecs::wire_const::T_MID_FRAME);
        assert!(kinds[1..]
            .iter()
            .all(|kind| *kind == wz_codecs::wire_const::T_MID_FRAGMENT));
    }

    /// A put of `value` at `priority`.
    #[cfg(feature = "transport-qos")]
    fn put_at(session: &Recorded, value: &[u8], priority: Priority) {
        session
            .0
            .send_push_literal_qos("home/batch", value, true, priority)
            .expect("sent");
    }

    /// Each priority's puts wait in a frame of their own, which another priority's put between them
    /// does not close, and the frames leave the most urgent first
    /// (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `while let Some(prio) = self.status.get_pending()`). A session of one conduit keeps
    /// them all in one frame, which names no priority. Turned red by frames that leave in the order
    /// they were opened, or by a put that closes another conduit's frame.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn each_priority_keeps_its_frame_and_the_most_urgent_leaves_first() {
        for qos in [true, false] {
            let session = opened(qos);
            for (value, priority) in [
                (b"background", Priority::Background),
                (b"data-first", Priority::Data),
                (b"real--time", Priority::RealTime),
                (b"data--next", Priority::Data),
            ] {
                put_at(&session, value, priority);
            }
            assert_eq!(session.1.count(), 0, "qos {qos}: none closes another's");
            session.0.batch_flush().expect("flushed");
            let frames = session.1.frames();
            let left: Vec<_> = frames
                .iter()
                .map(|(frame, _, _)| {
                    let (_, priority, messages) = read(frame);
                    (priority, messages)
                })
                .collect();
            if !qos {
                assert_eq!(left, [(Priority::DEFAULT, 4)]);
                continue;
            }
            assert_eq!(
                left,
                [
                    (Priority::RealTime, 1),
                    (Priority::Data, 2),
                    (Priority::Background, 1)
                ]
            );
            assert!(holds(&frames[0].0, b"real--time"));
            assert!(holds(&frames[1].0, b"data-first") && holds(&frames[1].0, b"data--next"));
            assert!(holds(&frames[2].0, b"background"));
        }
    }

    /// An express put sends the frames of its own priority and of the more urgent ones, the most
    /// urgent first, and leaves a less urgent one open: zenoh moves out the express message's own
    /// batch alone (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `if !self.batching || $msg.is_express()`), and here it may not overtake what is more urgent.
    /// Turned red by a drain of every conduit, or of the express put's alone.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn an_express_put_sends_no_frame_less_urgent_than_its_own() {
        let session = opened(true);
        put_at(&session, b"background", Priority::Background);
        put_at(&session, b"real--time", Priority::RealTime);
        let (actions, link) = &session;
        assert_eq!(link.count(), 0, "CONTROL: both wait");
        actions
            .send_plain_put_qos(
                crate::named_key::NamedKey::literal("home/batch").expect("a key"),
                b"express",
                None,
                crate::session_actions::SendAs {
                    reliable: true,
                    express: true,
                    priority: Priority::Data,
                },
            )
            .expect("a session of no namespace sends it plain")
            .expect("sent");
        let left: Vec<_> = link
            .frames()
            .iter()
            .map(|(frame, _, _)| read(frame).1)
            .collect();
        assert_eq!(left, [Priority::RealTime, Priority::Data]);
        assert_eq!(actions.batch_staged_messages(Priority::Background), 1);
        actions.batch_flush().expect("flushed");
        assert_eq!(read(&link.frames()[2].0).1, Priority::Background);
    }
}
