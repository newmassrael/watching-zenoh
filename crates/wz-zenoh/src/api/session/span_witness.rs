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
//! either engine, of this crate's and of the system layer's (`tests/system/files/spans.rs`): one
//! subscriber for the process, which every such test of a test binary shares.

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
pub(super) const CALLED_BACK: &str = "called back";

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
