// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The spans of upstream's routing code, opened where wz does the same step.
//!
//! Upstream's `zenoh` opens `demux{zid, src}` round the handling of each message a face sends
//! (`zenoh/src/net/primitives/demux.rs` @ `tracing::debug_span!(`, `zid` being the node's own),
//! and `register_subscriber{self, res}` / `register_queryable{self, res}` round the registration
//! of a declaration in the hat of the face's region, each with the one event that
//! `#[tracing::instrument(.., ret)]` makes when the function returns
//! (`zenoh/src/net/routing/hat/broker/pubsub.rs` @ `fn register_subscriber(`). Its own test of its
//! regions counts those events by the node's zid and the hat's region name
//! (`zenoh/tests/regions/main.rs` @ `pub mod predicates_ext`): how many times a node's north hat
//! registered a subscriber or a queryable for a key. That is a count of upstream's steps and not an
//! observable of the API, and it is met only by a routing that takes the same steps and says so
//! the same way.
//!
//! The spans are written here once for every engine: the router opens them round what it
//! registers, and a session that is no node opens the same ones round what its link declares
//! ([`session_registered`], or [`demux`] and [`registered_north`] where the two are opened at
//! two steps), as upstream's client and peer hats register in their north region.
//!
//! Without the `tracing-spans` feature every function here is empty, and a build pays nothing.
//! With it, a span is opened only where `tracing` has a subscriber that wants the level, as upstream
//! opens `demux` (`tracing::enabled!(tracing::Level::DEBUG).then(..)`).

use core::fmt::Display;

#[cfg(feature = "router")]
use wz_session_core::wire_id::RequestId;

use crate::face::FaceId;

/// A span that is open until this drops: nothing without the feature, or where `tracing` wants
/// no span of that level.
pub struct Held {
    #[cfg(feature = "tracing-spans")]
    span: Option<tracing::span::EnteredSpan>,
}

impl Held {
    /// The registration returned `registered`: the one event upstream's `ret` makes inside the
    /// span. A second event inside it would be counted as a second registration.
    #[cfg_attr(not(feature = "tracing-spans"), inline(always))]
    pub fn returned(&self, registered: bool) {
        #[cfg(feature = "tracing-spans")]
        if self.span.is_some() {
            tracing::debug!(r#return = registered);
        }
        #[cfg(not(feature = "tracing-spans"))]
        let _ = registered;
    }
}

/// The handling of one message of face `src` by the node `zid`.
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub fn demux(zid: impl Display, src: FaceId) -> Held {
    #[cfg(feature = "tracing-spans")]
    let span = tracing::enabled!(tracing::Level::DEBUG)
        .then(|| tracing::debug_span!("demux", zid = %zid, src = src.0).entered());
    #[cfg(not(feature = "tracing-spans"))]
    let _ = (zid, src);
    Held {
        #[cfg(feature = "tracing-spans")]
        span,
    }
}

/// The registration of a subscriber of `keyexpr` in the hat of `region`.
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub fn register_subscriber(region: impl Display, keyexpr: &str) -> Held {
    #[cfg(feature = "tracing-spans")]
    let span = tracing::enabled!(tracing::Level::DEBUG).then(|| {
        tracing::debug_span!("register_subscriber", self = %region, res = %keyexpr).entered()
    });
    #[cfg(not(feature = "tracing-spans"))]
    let _ = (region, keyexpr);
    Held {
        #[cfg(feature = "tracing-spans")]
        span,
    }
}

/// The registration of a queryable of `keyexpr` in the hat of `region`.
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub fn register_queryable(region: impl Display, keyexpr: &str) -> Held {
    #[cfg(feature = "tracing-spans")]
    let span = tracing::enabled!(tracing::Level::DEBUG).then(|| {
        tracing::debug_span!("register_queryable", self = %region, res = %keyexpr).entered()
    });
    #[cfg(not(feature = "tracing-spans"))]
    let _ = (region, keyexpr);
    Held {
        #[cfg(feature = "tracing-spans")]
        span,
    }
}

/// A session that is no node registered a subscriber of `keyexpr`, or a queryable when
/// `queryable`, that its link declared: the registration in its north hat and its one event, inside
/// the `demux` its caller opened. `self` is recorded as the router records a region, through
/// `Display`: upstream's test reads it as a debug object, which a plain `&str` field is not.
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub fn registered_north(queryable: bool, keyexpr: &str) {
    let span = if queryable {
        register_queryable("north", keyexpr)
    } else {
        register_subscriber("north", keyexpr)
    };
    span.returned(true);
}

/// [`registered_north`] inside the `demux` of the node `zid`, for a caller that opens the two at
/// one step. The face is none of the node's, as a session has no face table: `src` is 0.
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub fn session_registered(zid: impl Display, queryable: bool, keyexpr: &str) {
    let _demux = demux(zid, FaceId(0));
    registered_north(queryable, keyexpr);
}

/// The node `zid` took query `rid` of face `src` to route: upstream's event at the same step
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `"{}:{} Route query for res {}{}",`), with the
/// face and the query id as fields, so that a reader can time a query through the node.
#[cfg(feature = "router")]
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub(crate) fn query_routed(zid: impl Display, src: FaceId, rid: RequestId) {
    #[cfg(feature = "tracing-spans")]
    tracing::debug!(zid = %zid, src = src.0, rid, "route query");
    #[cfg(not(feature = "tracing-spans"))]
    let _ = (zid, src, rid);
}

/// The node `zid` sent face `dst` the final of its query `rid`: upstream's events at the same
/// step, for a query routed nowhere (`zenoh/src/net/routing/dispatcher/queries.rs` @
/// `"{}:{} Send final reply (no matching queryables or not master)",`) and for one whose last
/// branch ended (@ `"{}:{} Propagate final reply"`).
#[cfg(feature = "router")]
#[cfg_attr(not(feature = "tracing-spans"), inline(always))]
pub(crate) fn query_final(zid: impl Display, dst: FaceId, rid: RequestId) {
    #[cfg(feature = "tracing-spans")]
    tracing::debug!(zid = %zid, dst = dst.0, rid, "send final reply");
    #[cfg(not(feature = "tracing-spans"))]
    let _ = (zid, dst, rid);
}

#[cfg(all(test, feature = "tracing-spans"))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tracing::field::{Field, Visit};
    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    /// One event or span as a reader records it: its name or message, and its fields as text.
    type Told = (String, Vec<(String, String)>);

    /// A subscriber that records every span it is asked to open and every event, each event with
    /// the spans it was made in, outermost first.
    #[derive(Clone, Default)]
    struct Recorded(Arc<Mutex<Recording>>);

    #[derive(Default)]
    struct Recording {
        spans: Vec<Told>,
        entered: Vec<usize>,
        events: Vec<(Told, Vec<Told>)>,
    }

    #[derive(Default)]
    struct Fields {
        message: String,
        text: Vec<(String, String)>,
    }

    impl Visit for Fields {
        fn record_u64(&mut self, field: &Field, value: u64) {
            self.text.push((field.name().to_owned(), value.to_string()));
        }

        fn record_bool(&mut self, field: &Field, value: bool) {
            self.text.push((field.name().to_owned(), value.to_string()));
        }

        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.message = format!("{value:?}");
            } else {
                self.text
                    .push((field.name().to_owned(), format!("{value:?}")));
            }
        }
    }

    impl Subscriber for Recorded {
        fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, span: &Attributes<'_>) -> Id {
            let mut fields = Fields::default();
            span.record(&mut fields);
            let mut record = self.0.lock().expect("the record");
            record
                .spans
                .push((span.metadata().name().to_owned(), fields.text));
            Id::from_u64(record.spans.len() as u64)
        }

        fn record(&self, _span: &Id, _values: &Record<'_>) {}

        fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

        fn event(&self, event: &Event<'_>) {
            let mut fields = Fields::default();
            event.record(&mut fields);
            let mut record = self.0.lock().expect("the record");
            let within = record
                .entered
                .iter()
                .map(|at| record.spans[at - 1].clone())
                .collect();
            record.events.push(((fields.message, fields.text), within));
        }

        fn enter(&self, span: &Id) {
            let at = usize::try_from(span.into_u64()).expect("a span's place");
            self.0.lock().expect("the record").entered.push(at);
        }

        fn exit(&self, _span: &Id) {
            self.0.lock().expect("the record").entered.pop();
        }
    }

    /// The environment variable that tells a re-executed test binary which test it is the child
    /// of ([`in_child`]).
    const RECORDING_CHILD: &str = "WZ_ROUTING_SPANS_RECORDING_CHILD";

    /// Run `body`, the test `name` of this module, alone in a child process of this test binary.
    ///
    /// Whether a subscriber wants a callsite is cached per callsite for the whole process, and
    /// while the process has at most one live dispatcher, `tracing-core` works that out without a
    /// lock, from the registering thread's own dispatcher (`tracing-core` 0.1.36,
    /// `src/callsite.rs`, `Rebuilder::JustOne`): another test's thread that began to register one
    /// of these callsites before the recorder was made, and finished after, left "never" in the
    /// cache, and the event at it was not told (seen once each in an all-features and a workspace
    /// run, 2026-11-22). No step inside the process orders against a registration already under
    /// way, so the test takes the cache out of reach of every other test instead: in the child, no
    /// other thread registers anything.
    fn in_child(name: &str, body: fn()) {
        if std::env::var_os(RECORDING_CHILD).is_some() {
            body();
            return;
        }
        let exe = std::env::current_exe().expect("this test binary's own path");
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "--test-threads=1",
                "--nocapture",
                &format!("routing_spans::tests::{name}"),
            ])
            .env(RECORDING_CHILD, "1")
            .output()
            .expect("re-exec this test binary in child mode");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "the child that records the spans failed or ran no test ({}):\n{stdout}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The text of a recorded field list.
    fn told(fields: &[(&str, &str)]) -> Vec<(String, String)> {
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// A query the node routes and the final it sends are told with the face and the query id,
    /// which is what a reader matches the two by.
    #[cfg(feature = "router")]
    #[test]
    fn a_query_routed_and_its_final_are_told_with_their_face_and_id() {
        in_child(
            "a_query_routed_and_its_final_are_told_with_their_face_and_id",
            || {
                let recorded = Recorded::default();
                tracing::subscriber::with_default(recorded.clone(), || {
                    query_routed("4030201", FaceId(7), 41);
                    query_final("4030201", FaceId(7), 41);
                });
                let events: Vec<Told> = recorded
                    .0
                    .lock()
                    .expect("the record")
                    .events
                    .iter()
                    .map(|(event, _)| event.clone())
                    .collect();
                assert_eq!(
                    events,
                    [
                        (
                            "route query".to_owned(),
                            told(&[("zid", "4030201"), ("src", "7"), ("rid", "41")])
                        ),
                        (
                            "send final reply".to_owned(),
                            told(&[("zid", "4030201"), ("dst", "7"), ("rid", "41")])
                        ),
                    ]
                );
            },
        );
    }

    /// A session's registration of what its link declared is one event inside the two spans
    /// upstream's test of its regions counts by: `demux` of the node's zid, and the registration in
    /// the north hat of the declared key, of the kind declared. Red on a `session_registered` that
    /// opens no `demux`, that registers in another hat or under the other kind, or that makes no
    /// event or two.
    #[test]
    fn a_session_registers_in_its_north_hat_inside_its_demux() {
        in_child(
            "a_session_registers_in_its_north_hat_inside_its_demux",
            || {
                let recorded = Recorded::default();
                tracing::subscriber::with_default(recorded.clone(), || {
                    session_registered("4030201", false, "demo/a");
                    session_registered("4030201", true, "demo/b");
                });
                let within = |kind: &str, key: &str| {
                    vec![
                        (
                            "demux".to_owned(),
                            told(&[("zid", "4030201"), ("src", "0")]),
                        ),
                        (kind.to_owned(), told(&[("self", "north"), ("res", key)])),
                    ]
                };
                let returned = (String::new(), told(&[("return", "true")]));
                assert_eq!(
                    recorded.0.lock().expect("the record").events,
                    [
                        (returned.clone(), within("register_subscriber", "demo/a")),
                        (returned, within("register_queryable", "demo/b")),
                    ]
                );
            },
        );
    }
}
