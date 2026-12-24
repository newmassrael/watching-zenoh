//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one, a module of this crate's `session.rs`: the recorder the span
// tests of either engine share, which was this crate's `session.rs` until one carrier served both
// engines.

//! What the engine and the facade record of a session opened in a span, read by the span tests of
//! either engine: one subscriber for the process, which every such test of a test binary shares.

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use crate::api::config::Config;

/// One thing recorded for a node of a span test: an upstream `demux` span the engine opened, the
/// `close session` event or the event a test's callback emits, the node's `zid`, and the names
/// of the spans it was opened or emitted in, innermost first.
pub(super) struct Seen {
    what: &'static str,
    zid: String,
    within: Vec<&'static str>,
}

pub(super) type Recorded = std::sync::Arc<std::sync::Mutex<Vec<Seen>>>;

/// The ids of the nodes the span tests open start with this; the recorder keeps what those nodes
/// record alone, so the other tests of the process, which open spans of their own once a
/// subscriber is installed, neither grow it nor read into it.
const SPAN_TEST_IDS: &str = "5ba7c";

/// What `close session` is recorded as.
pub(super) const CLOSE_SESSION: &str = "close session";

/// What a span test's callback emits each time it is called.
const CALLED_BACK: &str = "called back";

/// Records the `demux` spans, the `close session` events and the callbacks' events of the span
/// tests' nodes.
struct Recorder(Recorded);

impl Recorder {
    fn keep(&self, what: &'static str, fields: Fields, within: Vec<&'static str>) {
        if fields.zid.starts_with(SPAN_TEST_IDS) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Seen {
                    what,
                    zid: fields.zid,
                    within,
                });
        }
    }
}

impl<S> tracing_subscriber::layer::Layer<S> for Recorder
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        id: &tracing::span::Id,
        ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        if attrs.metadata().name() != "demux" {
            return;
        }
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        let within = ctx
            .span(id)
            .map(|span| span.scope().skip(1).map(|outer| outer.name()).collect())
            .unwrap_or_default();
        self.keep("demux", fields, within);
    }

    fn on_event(&self, event: &tracing::Event<'_>, ctx: tracing_subscriber::layer::Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let what = match fields.message.as_str() {
            CLOSE_SESSION => CLOSE_SESSION,
            CALLED_BACK => CALLED_BACK,
            _ => return,
        };
        let within = ctx
            .event_scope(event)
            .map(|scope| scope.map(|span| span.name()).collect())
            .unwrap_or_default();
        self.keep(what, fields, within);
    }
}

/// The `zid` and the message of a span or an event, as they print.
#[derive(Default)]
struct Fields {
    zid: String,
    message: String,
}

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        match field.name() {
            "zid" => self.zid = format!("{value:?}"),
            "message" => self.message = format!("{value:?}"),
            _ => {}
        }
    }
}

/// The recorder, installed for the process the first time it is asked for: the spans are opened
/// on the engine's threads, which a subscriber set on the test's own thread would not reach. A
/// process whose global subscriber is someone else's cannot answer.
pub(super) fn installed_recorder() -> Recorded {
    use tracing_subscriber::layer::SubscriberExt;

    static RECORDED: std::sync::OnceLock<Recorded> = std::sync::OnceLock::new();
    RECORDED
        .get_or_init(|| {
            let recorded = Recorded::default();
            tracing::subscriber::set_global_default(
                tracing_subscriber::registry().with(Recorder(recorded.clone())),
            )
            .expect("no other global subscriber in this test binary");
            recorded
        })
        .clone()
}

/// For each thing `what` the node `zid` recorded, whether a span named `span` was among those it
/// was recorded in.
pub(super) fn recorded_within(recorded: &Recorded, what: &str, zid: &str, span: &str) -> Vec<bool> {
    recorded
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|seen| seen.what == what && seen.zid == zid)
        .map(|seen| seen.within.contains(&span))
        .collect()
}

/// The `zid` of each thing recorded, in the order it was recorded: what a test that found nothing of
/// its node says it found instead.
pub(super) fn recorded_nodes(recorded: &Recorded) -> Vec<String> {
    recorded
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|seen| seen.zid.clone())
        .collect()
}

/// `tracing-instrument` carries the span an open is called in onto the threads the session's
/// engine runs it on, whichever engine the build selects, and the span a close is called in onto
/// the thread the facade closes it on. A peer opened inside `opener` dials a peer opened inside
/// `first` and subscribes; the other peer puts until the subscriber's callback, which the engine calls
/// on a thread of its own, has emitted an event, and each such event is inside `opener` exactly
/// when the feature is on. Without it, which is the same test in a build without the feature, none
/// is, because the opener's span was never entered on that thread. A third peer, opened in no span,
/// is called back in none, though the first of them was opened in one. The dialler is then closed
/// inside `closer`, and upstream's `close session` event is inside `closer` exactly when the
/// feature is on.
#[test]
fn a_session_opened_in_a_span_calls_back_and_closes_in_it_exactly_when_the_feature_is_on() {
    let recorded = installed_recorder();
    let port = wz_host_test_support::free_port();
    let opened = |config: String| {
        crate::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
            .wait()
            .expect("opens")
    };
    let listener = tracing::info_span!("first").in_scope(|| {
        opened(format!(
            r#"{{ id: "5ba7c3", mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
    });
    let opener = tracing::info_span!("opener");
    assert!(opener.id().is_some(), "the recorder gives spans ids");
    let dialling = |id: &str| {
        opened(format!(
            r#"{{ id: "{id}", mode: "peer", listen: {{ endpoints: [] }},
                  connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
    };
    let dialler = opener.in_scope(|| dialling("5ba7c4"));
    let outside = dialling("5ba7c5");
    let (zid, outside_zid) = (dialler.zid().to_string(), outside.zid().to_string());
    let subscribed = |session: &crate::Session, zid: String| {
        session
            .declare_subscriber("caller/span/called")
            .callback(move |_| tracing::info!(zid = %zid, "{CALLED_BACK}"))
            .wait()
            .expect("declares")
    };
    let subscriber = subscribed(&dialler, zid.clone());
    let _outside_subscriber = subscribed(&outside, outside_zid.clone());
    let within = |span: &str| recorded_within(&recorded, CALLED_BACK, &outside_zid, span);
    let deadline = Instant::now() + Duration::from_secs(10);
    let called: Vec<bool> = loop {
        listener
            .put("caller/span/called", "v")
            .wait()
            .expect("puts");
        let called = recorded_within(&recorded, CALLED_BACK, &zid, "opener");
        if !(called.is_empty() || within("first").is_empty()) || Instant::now() > deadline {
            break called;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let nodes = recorded_nodes(&recorded);
    assert!(
        !called.is_empty(),
        "the dialler's subscriber was called on no sample of the listener's; nodes seen: {nodes:?}"
    );
    let carried = cfg!(feature = "tracing-instrument");
    assert!(
        called.iter().all(|inside| *inside == carried),
        "each call of the dialler's callback runs in the span the dialler was opened in exactly \
         when the feature is on ({carried}): {called:?}"
    );
    let outside_called = [within("first"), within("opener")].concat();
    assert!(
        !outside_called.is_empty() && !outside_called.contains(&true),
        "the callback of the peer opened in no span is called, in no other's: {outside_called:?}"
    );
    drop(subscriber);
    let closer = tracing::info_span!("closer");
    {
        let _inside = closer.enter();
        dialler.close().wait().expect("closes");
    }
    let closes = recorded_within(&recorded, CLOSE_SESSION, &zid, "closer");
    assert_eq!(
        closes,
        [carried],
        "the one close of the dialler is recorded inside the span its close was called in exactly \
         when the feature is on ({carried})"
    );
    listener.close().wait().expect("closes");
}
