// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The put door of a segment sender (`wz_capi_c_segment_sender_put`) on a publisher of a session,
//! whose own subscriber hears what it put. What the pieces of a message are, and that a reader
//! joins them, is the split door's (`tests/it/files/segment_sender_roundtrip.rs`): here the put
//! door puts the same pieces.

use super::pair::{
    alone, on_key, payload_in, publisher_of, undeclare_publisher, undeclare_subscriber,
};
use super::*;
use std::ffi::c_void;

use crate::abi::{
    z_loaned_sample_t, z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t,
};
use crate::publisher::z_publisher_loan;
use crate::result::ZResult;
use crate::segment_sender::{
    wz_capi_c_owned_segment_sender_t, wz_capi_c_segment_put_options_default,
    wz_capi_c_segment_put_options_t, wz_capi_c_segment_result_t, wz_capi_c_segment_sender_drop,
    wz_capi_c_segment_sender_loan, wz_capi_c_segment_sender_new, wz_capi_c_segment_sender_put,
    wz_capi_c_segment_sender_split, WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE,
};
use crate::timestamp::{z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t};

/// A made-up profile, unlike any deployed header: a fixed mark, a stream value, a transfer number,
/// and little-endian size and offset.
const PROFILE: &str = concat!(
    r#"{"name":"made-up","segments":{"fields":["#,
    r#"{"name":"mark","bytes":2,"equals":"0x6B1D"},"#,
    r#"{"name":"origin","bytes":2},"#,
    r#"{"name":"number","bytes":1},"#,
    r#"{"name":"size","bytes":3,"order":"little"},"#,
    r#"{"name":"at","bytes":3,"order":"little"}],"#,
    r#""stream":["origin"],"transfer":"number","total":"size","offset":"at","total_max":1048576}}"#
);

/// A sender under [`PROFILE`] whose first transfer is number 1.
fn sender() -> wz_capi_c_owned_segment_sender_t {
    let (profile, values) = (
        CString::new(PROFILE).unwrap(),
        CString::new(r#"{"origin":513}"#).unwrap(),
    );
    // SAFETY: a zeroed handle is the null one, which the door overwrites; the texts stand for the
    // call, which may be asked for no refusal's text.
    unsafe {
        let mut sender: wz_capi_c_owned_segment_sender_t = std::mem::zeroed();
        assert_eq!(
            wz_capi_c_segment_sender_new(
                &mut sender,
                profile.as_ptr(),
                values.as_ptr(),
                1,
                WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE,
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        sender
    }
}

fn let_go(mut sender: wz_capi_c_owned_segment_sender_t) {
    // SAFETY: a sender the test made, moved in.
    unsafe {
        wz_capi_c_segment_sender_drop((&mut sender as *mut wz_capi_c_owned_segment_sender_t).cast())
    };
}

unsafe extern "C" fn collect(context: *mut c_void, piece: *const u8, len: usize) -> ZResult {
    // SAFETY: the context is the test's list, lent for the split; the piece is the door's.
    unsafe {
        (*context.cast::<Vec<Vec<u8>>>()).push(std::slice::from_raw_parts(piece, len).to_vec());
    }
    Z_OK
}

/// What a subscriber heard: each sample's payload, and the time of its timestamp.
type Pieces = std::sync::Mutex<Vec<(Vec<u8>, Option<u64>)>>;

unsafe extern "C" fn hear_piece(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a leaked `Pieces` of the test's; the sample is the door's, live for
    // this call, and so is the timestamp it lends.
    unsafe {
        let bytes = payload_in(sample);
        let stamp = crate::sample::z_sample_timestamp(sample);
        let time = (!stamp.is_null()).then(|| z_timestamp_ntp64_time(stamp));
        (*context.cast::<Pieces>())
            .lock()
            .unwrap()
            .push((bytes, time));
    }
}

/// A subscriber of `session` on `key` whose samples go to `heard`.
fn hearing(session: &z_owned_session_t, key: &str, heard: &'static Pieces) -> z_owned_subscriber_t {
    on_key(key, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear_piece),
                None,
                (heard as *const Pieces).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    })
}

/// The put door puts, in order, the pieces the split door hands on for the same message, each with
/// the timestamp the options gave. Turned red by a piece dropped, put twice or out of its order, or
/// one put with a timestamp of its own or none.
#[test]
fn the_put_door_puts_the_pieces_of_the_split_door_with_one_timestamp() {
    const KEY: &str = "wz/segment-sender/put";
    const CHUNK: usize = 700;
    let message: Vec<u8> = (0..3000).map(|i| (i * 13 + 5) as u8).collect();
    let mut pieces: Vec<Vec<u8>> = Vec::new();
    let splitting = sender();
    // SAFETY: the message and the list stand for the call, which hands `collect` the list back.
    let split = unsafe {
        wz_capi_c_segment_sender_split(
            wz_capi_c_segment_sender_loan(&splitting),
            message.as_ptr(),
            message.len(),
            CHUNK,
            Some(collect),
            (&mut pieces as *mut Vec<Vec<u8>>).cast(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!((split, pieces.len()), (Z_OK, 5), "CONTROL");
    let_go(splitting);

    let (world, session) = alone();
    let heard: &'static Pieces = Box::leak(Box::default());
    let subscriber = hearing(&session, KEY, heard);
    let publisher = publisher_of(&session, KEY);
    let putting = sender();
    // SAFETY: every handle is a local of the test's, live for the calls, as are the message, the
    // timestamp and the options that name it.
    let (stamp, result) = unsafe {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        assert_eq!(z_timestamp_new(&mut stamp, z_session_loan(&*session)), Z_OK);
        let mut options = wz_capi_c_segment_put_options_t {
            timestamp: &stamp,
            ..Default::default()
        };
        wz_capi_c_segment_put_options_default(&mut options);
        assert!(options.timestamp.is_null(), "the default stamps nothing");
        options.timestamp = &stamp;
        let mut result = wz_capi_c_segment_result_t::default();
        assert_eq!(
            wz_capi_c_segment_sender_put(
                wz_capi_c_segment_sender_loan(&putting),
                z_publisher_loan(&publisher),
                message.as_ptr(),
                message.len(),
                CHUNK,
                &options,
                &mut result,
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        (z_timestamp_ntp64_time(&stamp), result)
    };
    assert_eq!((result.transfer, result.pieces, result.sent), (1, 5, 5));
    world.turns_to_rest();
    let stamped: Vec<_> = pieces
        .into_iter()
        .map(|piece| (piece, Some(stamp)))
        .collect();
    assert_eq!(*heard.lock().unwrap(), stamped);
    let_go(putting);
    undeclare_publisher(publisher);
    undeclare_subscriber(subscriber);
    world.end([session]);
}

/// The put door reads its options no further than the program's struct, and a put whose options are
/// refused puts nothing and uses no number: the messages it takes are numbered one after another.
/// Turned red by options read as this build's struct whatever their size, or read once the message
/// was split.
#[test]
fn a_put_whose_options_are_refused_uses_no_number() {
    let (world, session) = alone();
    let publisher = publisher_of(&session, "wz/segment-sender/sized");
    let putting = sender();
    let mut last = 0;
    crate::sized_in::the_size_rule_holds(
        &wz_capi_c_segment_put_options_t::default(),
        Z_OK,
        |options| {
            let mut result = wz_capi_c_segment_result_t::default();
            // SAFETY: every handle is a local of the test's, live for the call, as is the message;
            // the options hold their `struct_size` bytes.
            let code = unsafe {
                wz_capi_c_segment_sender_put(
                    wz_capi_c_segment_sender_loan(&putting),
                    z_publisher_loan(&publisher),
                    [7_u8; 4].as_ptr(),
                    4,
                    4,
                    options,
                    &mut result,
                    std::ptr::null_mut(),
                )
            };
            if code == Z_OK {
                assert_eq!((result.transfer, result.sent), (last + 1, 1));
                last = result.transfer;
            } else {
                assert_eq!((result.transfer, result.sent), (0, 0), "nothing was put");
            }
            code
        },
    );
    assert_eq!(last, 3, "the whole, the base and the zero-tailed options");
    let_go(putting);
    undeclare_publisher(publisher);
    world.end([session]);
}

/// A message put in pieces to two peers, one of whose programs reads nothing: the other has every
/// piece, and the door answers, once every piece was put, that a peer missed one.
#[cfg(feature = "time-base")]
#[test]
fn a_piece_one_peer_missed_does_not_stop_the_message() {
    a_piece_one_reader_missed(&[("mode", "\"peer\""), ("listen/endpoints", "[]")]);
}

/// The same of two clients, to which the node's puts go by its router: turned red by a router that
/// keeps to itself what a face's link answered (`FaceRouter::publishing`), the door answering that
/// every piece reached both.
#[cfg(all(feature = "router-node", feature = "time-base"))]
#[test]
fn a_piece_one_client_missed_does_not_stop_the_message() {
    a_piece_one_reader_missed(&[("mode", "\"client\"")]);
}

/// Two sessions opened under `at_reader` that hear a node's message in pieces, one of which reads
/// nothing.
#[cfg(feature = "time-base")]
fn a_piece_one_reader_missed(at_reader: &[(&str, &str)]) {
    const KEY: &str = "wz/segment-sender/part";
    // More than a link holds of what its stream did not take, in every two pieces.
    const CHUNK: usize = 60_000;
    const PIECES: usize = 12;
    let message = vec![7_u8; PIECES * CHUNK];
    let world = crate::sim_world::World::timed_by_looks(1);
    let endpoint = format!("[\"{}\"]", crate::sim_world::World::locator(0));
    let node = world.opened(
        &[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
            (
                "transport/link/tx/queue/congestion_control/block/wait_before_close",
                "20000".to_owned(),
            ),
            (
                "zext",
                r#"{ policies: { "tx-expiry-keeps-session": "on" } }"#.to_owned(),
            ),
        ],
        "the node opens",
    );
    let readers = [0, 1].map(|_| {
        let mut entries = vec![("connect/endpoints", endpoint.clone())];
        entries.extend(
            at_reader
                .iter()
                .map(|&(key, value)| (key, value.to_owned())),
        );
        world.opened(&entries, "a reader opens")
    });
    world.turns_to_rest();
    let heard: [&'static Pieces; 2] = [Box::leak(Box::default()), Box::leak(Box::default())];
    let subscribers = [0, 1].map(|at| hearing(&readers[at], KEY, heard[at]));
    // SAFETY: a local the default assigns whole.
    let mut options = unsafe {
        let mut options = std::mem::MaybeUninit::uninit();
        crate::publisher::z_publisher_options_default(options.as_mut_ptr());
        options.assume_init()
    };
    options.congestion_control = crate::publisher::Z_CONGESTION_CONTROL_BLOCK;
    let publisher = super::pair::publisher_under(&node, KEY, &mut options);
    world.turns_to_rest();

    // The pieces are put with no turn between them, so the stream of the one that reads holds them.
    world.carries_all();
    world.stop_reading(&readers[0]);
    let putting = sender();
    let mut result = wz_capi_c_segment_result_t::default();
    // SAFETY: every handle is a local of the test's, live for the call, as are the message and the
    // result.
    let code = unsafe {
        wz_capi_c_segment_sender_put(
            wz_capi_c_segment_sender_loan(&putting),
            z_publisher_loan(&publisher),
            message.as_ptr(),
            message.len(),
            CHUNK,
            std::ptr::null(),
            &mut result,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(code, crate::result::Z_EGENERIC);
    assert_eq!((result.pieces, result.sent), (PIECES, PIECES));
    world.turns(PIECES);
    let [unread, read] = heard.map(|heard| heard.lock().unwrap().len());
    assert_eq!((unread, read), (0, PIECES), "one reads, one does not");
    let_go(putting);
    undeclare_publisher(publisher);
    for subscriber in subscribers {
        undeclare_subscriber(subscriber);
    }
    let [one, other] = readers;
    world.end([one, other, node]);
}

/// The first match of a publisher, told to the channel its context is the sender of.
#[cfg(feature = "time-base")]
unsafe extern "C" fn matched(
    status: *const crate::matching::z_matching_status_t,
    context: *mut c_void,
) {
    // SAFETY: the status is the door's for the call; the context is a leaked sender of the test's.
    unsafe {
        if (*status).matching {
            let _ = (*context.cast::<std::sync::mpsc::Sender<()>>()).send(());
        }
    }
}

/// A sample heard, told to the channel its context is the sender of.
#[cfg(feature = "time-base")]
unsafe extern "C" fn tell_heard(_: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a leaked sender of the test's.
    let _ = unsafe { (*context.cast::<std::sync::mpsc::Sender<()>>()).send(()) };
}

/// A message put in pieces by a session the library drives, whose puts wait for room, while the
/// program of one of two peers reads nothing: the put waits for that peer once, however many pieces
/// it misses, and the other peer has every one.
#[cfg(feature = "time-base")]
#[test]
fn a_message_in_pieces_waits_once_for_a_peer_that_reads_nothing() {
    use std::sync::mpsc::{channel, Receiver, Sender};
    const KEY: &str = "wz/segment-sender/once";
    // Whole within the reading peer's queue: the wide streams are for a world one thread turns.
    const CHUNK: usize = 60_000;
    const PIECES: usize = 4;
    /// How long a put waits for a link with no room.
    const WAIT_MS: u64 = 400;
    let told = || {
        let (sender, heard): (Sender<()>, Receiver<()>) = channel();
        (Box::into_raw(Box::new(sender)).cast::<c_void>(), heard)
    };
    let world = crate::sim_world::World::timed_by_looks(1);
    let endpoint = format!("[\"{}\"]", crate::sim_world::World::locator(0));
    let (code, node) = world.open_threaded(&[
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", endpoint.clone()),
        (
            "transport/link/tx/queue/congestion_control/block/wait_before_close",
            (WAIT_MS * 1_000).to_string(),
        ),
        (
            "zext",
            r#"{ policies: { "tx-expiry-keeps-session": "on" } }"#.to_owned(),
        ),
    ]);
    assert_eq!(code, Z_OK);
    let mut kept = Vec::new();
    let mut peers = Vec::new();
    let mut heard = Vec::new();
    for at in 0..2 {
        let (code, peer) = world.open_threaded(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", "[]".to_owned()),
            ("connect/endpoints", endpoint.clone()),
        ]);
        assert_eq!(code, Z_OK);
        // The node learns the peer's subscriptions in their order: that of the mark tells that it
        // has the one of the message.
        let mark = format!("{KEY}/mark/{at}");
        let marked = publisher_of(&node, &mark);
        let (context, learnt) = told();
        // SAFETY: the closure is a local handed on; its context is leaked.
        unsafe {
            let mut closure: crate::matching::z_owned_closure_matching_status_t =
                std::mem::zeroed();
            crate::matching::z_closure_matching_status(&mut closure, Some(matched), None, context);
            assert_eq!(
                crate::matching::z_publisher_declare_background_matching_listener(
                    z_publisher_loan(&marked),
                    std::ptr::from_mut(&mut closure).cast(),
                ),
                Z_OK
            );
        }
        let (context, pieces) = told();
        for key in [KEY, mark.as_str()] {
            kept.push(on_key(key, |ke| {
                // SAFETY: the closure and the subscriber are locals handed on; the context is
                // leaked.
                unsafe {
                    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
                    crate::sub::z_closure_sample(&mut closure, Some(tell_heard), None, context);
                    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                    assert_eq!(
                        crate::sub::z_declare_subscriber(
                            z_session_loan(&*peer),
                            &mut subscriber,
                            ke,
                            std::ptr::from_mut(&mut closure).cast::<z_moved_closure_sample_t>(),
                            std::ptr::null_mut(),
                        ),
                        Z_OK
                    );
                    subscriber
                }
            }));
        }
        assert!(learnt.recv().is_ok(), "the node learns the subscription");
        undeclare_publisher(marked);
        heard.push(pieces);
        peers.push(peer);
    }
    // SAFETY: a local the default assigns whole.
    let mut options = unsafe {
        let mut options = std::mem::MaybeUninit::uninit();
        crate::publisher::z_publisher_options_default(options.as_mut_ptr());
        options.assume_init()
    };
    options.congestion_control = crate::publisher::Z_CONGESTION_CONTROL_BLOCK;
    let publisher = super::pair::publisher_under(&node, KEY, &mut options);

    world.stop_reading(&peers[0]);
    let putting = sender();
    let message = vec![7_u8; PIECES * CHUNK];
    let mut result = wz_capi_c_segment_result_t::default();
    let from = world.now_ms();
    // SAFETY: every handle is a local of the test's, live for the call, as are the message and the
    // result.
    let code = unsafe {
        wz_capi_c_segment_sender_put(
            wz_capi_c_segment_sender_loan(&putting),
            z_publisher_loan(&publisher),
            message.as_ptr(),
            message.len(),
            CHUNK,
            std::ptr::null(),
            &mut result,
            std::ptr::null_mut(),
        )
    };
    let stood = world.now_ms() - from;
    assert_eq!(code, crate::result::Z_EGENERIC);
    assert_eq!((result.pieces, result.sent), (PIECES, PIECES));
    for at in 0..PIECES {
        assert!(heard[1].recv().is_ok(), "piece {at} is heard");
    }
    assert!(heard[0].try_recv().is_err(), "CONTROL: one peer reads none");
    assert!(stood >= WAIT_MS, "CONTROL: the put stood {stood} ms");
    assert!(stood < 2 * WAIT_MS, "the put stood {stood} ms");
    let_go(putting);
    undeclare_publisher(publisher);
    for subscriber in kept {
        undeclare_subscriber(subscriber);
    }
    peers.push(node);
    world.end(peers);
}
