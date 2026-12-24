// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A connection of the bridge on a stream the test holds, its session a node of the simulated
//! world and what answers it another. The socket and the accept loop are `tests/system`'s.

use std::cell::RefCell;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
use tokio::runtime::{Builder, Runtime};

use wz_host_test_support::seeds::each_seed;
use zenoh::bytes::Encoding;
use zenoh::sample::SampleKind;
use zenoh::test_support::World;
use zenoh::time::{Timestamp, TimestampId, NTP64};
use zenoh::{Session, Wait};

use super::*;

/// What a stream between the bridge and its client holds unread.
const STREAM_BYTES: usize = 64 * 1024;

/// A clock for the bridge's timers that stands still.
fn still_clock() -> Runtime {
    Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("a runtime of the test's thread")
}

/// What `work` comes to, looked at before each turn of `world`.
fn turned<F: Future>(world: &World, clock: &Runtime, what: &str, work: F) -> F::Output {
    let work = pin!(work);
    let work = RefCell::new(work);
    let came = RefCell::new(None);
    world.turns_until(what, || {
        let look = poll_fn(|cx| Poll::Ready(work.borrow_mut().as_mut().poll(cx)));
        match clock.block_on(look) {
            Poll::Ready(output) => *came.borrow_mut() = Some(output),
            Poll::Pending => return false,
        }
        true
    });
    came.into_inner().expect("the turns ended with it")
}

/// The status and the body a client reads that sends `request` on a connection of its own to the
/// bridge of `session`, the connection read to its end.
fn answered(world: &World, clock: &Runtime, session: &Session, request: &str) -> (u16, String) {
    let (mut client, bridge) = duplex(STREAM_BYTES);
    let asking = async {
        client.write_all(request.as_bytes()).await.expect("asks");
        let mut raw = String::new();
        client.read_to_string(&mut raw).await.expect("reads");
        raw
    };
    let serving = handle_connection(session.clone(), bridge);
    let raw = turned(world, clock, "the bridge's answer", async {
        tokio::join!(asking, serving).0
    });
    let (head, body) = raw.split_once("\r\n\r\n").expect("a response's head");
    let status = head.split(' ').nth(1).and_then(|code| code.parse().ok());
    (status.expect("a status code"), body.to_owned())
}

/// Turned red by a write that is answered and never put, or put as another kind, without its body,
/// or without the encoding its Content-Type names.
#[test]
fn a_put_and_a_delete_reach_another_node() {
    each_seed(|seed| {
        let (world, clock) = (World::seeded(seed), still_clock());
        let [far, own] = world.two_peers(["", ""]);
        let heard = far.declare_subscriber("demo/data").wait().expect("hears");
        world.turns_to_rest();
        for request in [
            "PUT /demo/data HTTP/1.1\r\nHost: x\r\nContent-Type: text/plain\r\n\
             Content-Length: 5\r\n\r\nhello",
            "DELETE /demo/data HTTP/1.1\r\nHost: x\r\n\r\n",
        ] {
            let answer = answered(&world, &clock, &own, request);
            assert_eq!(answer, (200, String::new()), "{request}");
        }
        world.turns_to_rest();
        let mut samples = Vec::new();
        while let Some(sample) = heard.try_recv().expect("the subscriber is open") {
            samples.push((
                sample.kind(),
                sample.payload().to_bytes().into_owned(),
                sample.encoding().clone(),
            ));
        }
        assert_eq!(
            samples,
            [
                (SampleKind::Put, b"hello".to_vec(), Encoding::TEXT_PLAIN),
                (SampleKind::Delete, Vec::new(), Encoding::default()),
            ]
        );
    });
}

/// The reply's encoding selects how its value is shown, and its timestamp is shown as zenoh's, its
/// id's bytes from the last. Turned red by a rendering that loses either, or by one that shows a
/// browser anything but upstream's definition list.
#[test]
fn a_get_answers_what_another_node_replied() {
    each_seed(|seed| {
        let (world, clock) = (World::seeded(seed), still_clock());
        let [far, own] = world.two_peers(["", ""]);
        let _answers = far
            .declare_queryable("demo/query")
            .callback(|query| {
                let id = TimestampId::try_from(&[0x1a_u8, 0x2b, 0x3c][..]).expect("three bytes");
                query
                    .reply("demo/query", "a reply")
                    .encoding(Encoding::TEXT_PLAIN)
                    .timestamp(Timestamp::new(NTP64(7669276098242084704), id))
                    .wait()
                    .expect("replies");
            })
            .wait()
            .expect("answers");
        world.turns_to_rest();
        assert_eq!(
            answered(
                &world,
                &clock,
                &own,
                "GET /demo/query HTTP/1.1\r\nHost: x\r\n\r\n"
            ),
            (
                200,
                r#"[{"key":"demo/query","value":"a reply","encoding":"text/plain","timestamp":"7669276098242084704/3c2b1a"}]"#
                    .to_owned()
            )
        );
        assert_eq!(
            answered(
                &world,
                &clock,
                &own,
                "GET /demo/query HTTP/1.1\r\nHost: x\r\nAccept: text/html\r\n\r\n"
            ),
            (
                200,
                "<dl>\n<dt>demo/query</dt>\n<dd>a reply</dd>\n\n</dl>\n".to_owned()
            )
        );
    });
}

/// A GET's body is the query's value, under the encoding its Content-Type names, and one without a
/// body asks with no value. Turned red by a bridge that drops the body, or sends one it was not
/// given.
#[test]
fn a_gets_body_is_the_value_another_node_is_asked_with() {
    each_seed(|seed| {
        let (world, clock) = (World::seeded(seed), still_clock());
        let [far, own] = world.two_peers(["", ""]);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sees = Arc::clone(&seen);
        let _answers = far
            .declare_queryable("demo/query")
            .callback(move |query| {
                sees.lock().expect("no panic").push((
                    query.payload().map(|value| value.to_bytes().into_owned()),
                    query.encoding().cloned(),
                ));
            })
            .wait()
            .expect("answers");
        world.turns_to_rest();
        for request in [
            "GET /demo/query HTTP/1.1\r\nHost: x\r\n\r\n",
            "GET /demo/query HTTP/1.1\r\nHost: x\r\nContent-Type: text/plain\r\n\
             Content-Length: 5\r\n\r\nvalue",
        ] {
            let answer = answered(&world, &clock, &own, request);
            assert_eq!(answer, (200, "[]".to_owned()), "{request}");
        }
        assert_eq!(
            *seen.lock().expect("no panic"),
            [
                (None, None),
                (Some(b"value".to_vec()), Some(Encoding::TEXT_PLAIN))
            ]
        );
    });
}

/// A client that accepts an event stream is sent another node's samples as they come, until it
/// goes. Turned red by a stream that opens before its subscriber is declared, by an event that
/// loses the sample's encoding, or by a stream that outlives its client.
#[cfg(feature = "rest-sse-subscribe")]
#[test]
fn an_event_stream_carries_another_nodes_samples_until_its_client_goes() {
    each_seed(|seed| {
        let (world, clock) = (World::seeded(seed), still_clock());
        let [far, own] = world.two_peers(["", ""]);
        let (mut client, bridge) = duplex(STREAM_BYTES);
        let mut serving = pin!(handle_connection(own.clone(), bridge));

        let mut head = vec![0; sse::SSE_HEADERS.len()];
        turned(&world, &clock, "the stream's head", async {
            let asking = async {
                client
                    .write_all(
                        b"GET /demo/events HTTP/1.1\r\nHost: x\r\n\
                          Accept: text/event-stream\r\n\r\n",
                    )
                    .await
                    .expect("asks");
                client.read_exact(&mut head).await.expect("reads");
            };
            tokio::select! {
                () = asking => {}
                () = serving.as_mut() => panic!("the stream ended"),
            }
        });
        assert_eq!(head, sse::SSE_HEADERS);

        world.turns_to_rest();
        let put = || {
            far.put("demo/events", "an event")
                .encoding(Encoding::TEXT_PLAIN)
                .wait()
                .expect("puts");
        };
        put();
        let event = concat!(
            "event: PUT\ndata: ",
            r#"{"key":"demo/events","value":"an event","encoding":"text/plain","timestamp":null}"#,
            "\n\n"
        );
        let mut got = vec![0; event.len()];
        turned(&world, &clock, "the event", async {
            tokio::select! {
                read = client.read_exact(&mut got) => drop(read.expect("reads")),
                () = serving.as_mut() => panic!("the stream ended"),
            }
        });
        assert_eq!(String::from_utf8_lossy(&got), event);

        drop(client);
        put();
        turned(&world, &clock, "the stream's end", serving);
    });
}
