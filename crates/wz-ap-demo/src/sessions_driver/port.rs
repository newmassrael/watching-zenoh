// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session a driver role plays on, as far as two engines carry it the same way.
//!
//! The tokio engine's session (`TokioSession`) plays every role. The zenoh API's session over the
//! cooperative engine (`engine-coop`, `--coop-engine` beside a document flag) plays the roles
//! written over [`DriverSession`] alone: one body for both engines, instantiated once for each
//! (`super::Plays`). A role that reaches past the trait into the tokio session's own surface
//! (a querier, a buffered subscriber, liveliness, a group, the advanced entities, scouting) is
//! played by the tokio engine only, and a document that asks it of the cooperative one is refused
//! by key path (`crate::sessions::BuildCapabilities`).

use std::any::Any;

use wz::runtime_tokio::query_sink::AnswerParts;
use wz::runtime_tokio::reply_sink::ReplyKind;
use wz::runtime_tokio::sample::SampleKind;
use wz::runtime_tokio::session::{
    PublishOptions, QueryOptions, QueryableOptions, SubscribeOptions, TokioSession,
};
use wz::runtime_tokio::Reliability;

use super::{Ctx, Play, RoleDef};

/// The functions of a role written over [`DriverSession`] alone, `Plays` that play it on
/// every engine the build carries: `both_engines!(run)` for a generic
/// `async fn run<S>(ctx: Ctx<S>)`.
macro_rules! both_engines {
    ($run:path) => {{
        fn on_tokio(ctx: $crate::sessions_driver::Ctx) -> $crate::sessions_driver::Play {
            Box::pin($run(ctx))
        }
        #[cfg(feature = "engine-coop")]
        fn on_coop(
            ctx: $crate::sessions_driver::Ctx<$crate::sessions_driver::CoopSession>,
        ) -> $crate::sessions_driver::Play {
            Box::pin($run(ctx))
        }
        $crate::sessions_driver::Plays {
            tokio: on_tokio,
            #[cfg(feature = "engine-coop")]
            coop: Some(on_coop),
        }
    }};
}
pub(crate) use both_engines;

/// The zenoh API's session, which the cooperative engine runs in a build with `engine-coop`.
#[cfg(feature = "engine-coop")]
pub(crate) type CoopSession = wz::zenoh_family::zenoh::Session;

/// A sample or a reply as a role prints or forwards it.
pub(crate) struct Seen<'a> {
    pub(crate) key: &'a str,
    pub(crate) kind: SeenKind,
    pub(crate) payload: &'a [u8],
}

/// What a sample or a reply carries. Its `Debug` is the word a role's line prints, the one the
/// tokio engine's kinds have always printed, so a line reads the same on either engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeenKind {
    Put,
    Del,
    /// A reply that carries an error.
    Err,
}

/// What a declaration hands back: the role keeps it for as long as it is to stand.
pub(crate) type Held = Box<dyn Any>;

/// What a role written for both engines asks of its session.
pub(crate) trait DriverSession: Clone + 'static {
    /// Whether the session has a peer to play to: the tokio session is Established, the zenoh
    /// session reaches a router or a peer.
    fn is_established(&self) -> bool;

    /// One reliable put or delete on `key`.
    fn emit(&self, key: &str, kind: SampleKind, payload: &[u8]) -> Result<(), String>;

    /// A subscriber on `key` that hands each sample to `on_sample`.
    fn subscribe(
        &self,
        key: &str,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// A queryable on `key` that answers every query with `reply` under the query's key and
    /// then hands that key to `on_query`.
    fn answer(
        &self,
        key: &str,
        reply: Vec<u8>,
        on_query: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// One get on `key` that waits at most `timeout_ms`: each reply to `on_reply`, and
    /// `on_final` once, when the session says no reply follows.
    fn ask(
        &self,
        key: &str,
        timeout_ms: u64,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// The function that plays `def` on this engine, or `None` for a role it does not carry.
    fn play_of(def: &RoleDef) -> Option<fn(Ctx<Self>) -> Play>;
}

fn seen_kind(kind: SampleKind) -> SeenKind {
    match kind {
        SampleKind::Put => SeenKind::Put,
        SampleKind::Del => SeenKind::Del,
    }
}

impl DriverSession for TokioSession {
    fn is_established(&self) -> bool {
        self.actions().is_established()
    }

    fn emit(&self, key: &str, kind: SampleKind, payload: &[u8]) -> Result<(), String> {
        let mut options = PublishOptions::default().with_reliability(Reliability::Reliable);
        options.kind = kind;
        self.publish(key, payload, options)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn subscribe(
        &self,
        key: &str,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        self.declare_subscriber(key, SubscribeOptions::default(), move |sample| {
            on_sample(Seen {
                key: sample.keyexpr,
                kind: seen_kind(sample.kind),
                payload: sample.payload,
            });
        })
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn answer(
        &self,
        key: &str,
        reply: Vec<u8>,
        on_query: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        self.declare_queryable(key, QueryableOptions::default(), move |query, responder| {
            // A reply the session refuses is the asker's loss to see; the role says what it
            // answered either way, as it always has.
            let _ = responder.send(AnswerParts::put(reply.as_slice()));
            on_query(query.keyexpr);
        })
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn ask(
        &self,
        key: &str,
        timeout_ms: u64,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String> {
        let timeout = u32::try_from(timeout_ms).unwrap_or(u32::MAX);
        let mut on_final = Some(on_final);
        self.query(
            key,
            QueryOptions::default().with_timeout_ms(timeout),
            move |reply| {
                on_reply(Seen {
                    key: reply.keyexpr,
                    kind: match reply.kind {
                        ReplyKind::Put => SeenKind::Put,
                        ReplyKind::Del => SeenKind::Del,
                        ReplyKind::Err => SeenKind::Err,
                    },
                    payload: reply.payload,
                });
            },
            move |_rid| {
                if let Some(on_final) = on_final.take() {
                    on_final();
                }
            },
        )
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn play_of(def: &RoleDef) -> Option<fn(Ctx<Self>) -> Play> {
        Some(def.plays.tokio)
    }
}

/// Calls its function once, when it is let go: the zenoh API ends a get by letting its callback
/// go, once the get is answered in full or its time is up.
#[cfg(feature = "engine-coop")]
struct AtTheEnd<F: FnOnce()>(Option<F>);

#[cfg(feature = "engine-coop")]
impl<F: FnOnce()> Drop for AtTheEnd<F> {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}

#[cfg(feature = "engine-coop")]
fn coop_seen_kind(kind: wz::zenoh_family::zenoh::sample::SampleKind) -> SeenKind {
    use wz::zenoh_family::zenoh::sample::SampleKind;
    match kind {
        SampleKind::Put => SeenKind::Put,
        SampleKind::Delete => SeenKind::Del,
    }
}

#[cfg(feature = "engine-coop")]
impl DriverSession for CoopSession {
    fn is_established(&self) -> bool {
        use wz::zenoh_family::zenoh::Wait;
        self.info().routers_zid().wait().next().is_some()
            || self.info().peers_zid().wait().next().is_some()
    }

    fn emit(&self, key: &str, kind: SampleKind, payload: &[u8]) -> Result<(), String> {
        use wz::zenoh_family::zenoh::Wait;
        // The zenoh API's put is reliable unless it is told otherwise
        // (`zenoh-protocol` @ `pub const DEFAULT: Self = Self::Reliable;`).
        let emitted = match kind {
            SampleKind::Put => self.put(key, payload).wait(),
            SampleKind::Del => self.delete(key).wait(),
        };
        emitted.map_err(|e| e.to_string())
    }

    fn subscribe(
        &self,
        key: &str,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{sample::Sample, Wait};
        self.declare_subscriber(key.to_owned())
            .callback(move |sample: Sample| {
                let payload = sample.payload().to_bytes();
                on_sample(Seen {
                    key: sample.key_expr().as_str(),
                    kind: coop_seen_kind(sample.kind()),
                    payload: &payload,
                });
            })
            .wait()
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn answer(
        &self,
        key: &str,
        reply: Vec<u8>,
        on_query: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{query::Query, Wait};
        self.declare_queryable(key.to_owned())
            .callback(move |query: Query| {
                // As the tokio engine's role: the answer is said whether or not the reply went.
                let _ = query
                    .reply(query.key_expr().clone(), reply.as_slice())
                    .wait();
                on_query(query.key_expr().as_str());
            })
            .wait()
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn ask(
        &self,
        key: &str,
        timeout_ms: u64,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{query::Reply, Wait};
        let end = AtTheEnd(Some(on_final));
        self.get(key)
            .timeout(std::time::Duration::from_millis(timeout_ms))
            .callback(move |reply: Reply| {
                // The callback owns the end, so the end is said when the session lets it go.
                let _ = &end;
                match reply.result() {
                    Ok(sample) => {
                        let payload = sample.payload().to_bytes();
                        on_reply(Seen {
                            key: sample.key_expr().as_str(),
                            kind: coop_seen_kind(sample.kind()),
                            payload: &payload,
                        });
                    }
                    Err(error) => {
                        let payload = error.payload().to_bytes();
                        on_reply(Seen {
                            key: "",
                            kind: SeenKind::Err,
                            payload: &payload,
                        });
                    }
                }
            })
            .wait()
            .map(|()| Box::new(()) as Held)
            .map_err(|e| e.to_string())
    }

    fn play_of(def: &RoleDef) -> Option<fn(Ctx<Self>) -> Play> {
        def.plays.coop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line prints the words the tokio engine's kinds have always printed. Turned red by a
    /// kind mapped to the other, or by a `Debug` that differs from the tokio kind's.
    #[test]
    fn a_seen_kind_prints_as_the_tokio_kind_it_came_from() {
        for kind in [SampleKind::Put, SampleKind::Del] {
            assert_eq!(format!("{:?}", seen_kind(kind)), format!("{kind:?}"));
        }
        for kind in [ReplyKind::Put, ReplyKind::Del, ReplyKind::Err] {
            let seen = match kind {
                ReplyKind::Put => SeenKind::Put,
                ReplyKind::Del => SeenKind::Del,
                ReplyKind::Err => SeenKind::Err,
            };
            assert_eq!(format!("{seen:?}"), format!("{kind:?}"));
        }
    }

    /// The cooperative engine's delete prints as the tokio engine's does. Turned red by the
    /// zenoh API's own word (`Delete`) leaking into a line.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn the_cooperative_kinds_print_as_the_tokio_ones() {
        use wz::zenoh_family::zenoh::sample::SampleKind as Coop;
        assert_eq!(coop_seen_kind(Coop::Put), seen_kind(SampleKind::Put));
        assert_eq!(coop_seen_kind(Coop::Delete), seen_kind(SampleKind::Del));
    }
}
