// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `advanced_publish`: declare an advanced publisher on `key` and put a stream
//! through it (`super::super::stream`: the same keys and the same schedule as
//! `publish`), keeping the last `cache` samples for a subscriber that joins late.
//!
//! The publisher is held after the last put, finite run or not: the cache is the
//! thing a late subscriber asks, so dropping it when the puts end would retract
//! exactly what the role exists to offer.
//!
//! Written over the session port, so both engines play it: the tokio engine's own advanced
//! publisher, and zenoh-ext's on the cooperative one (`crate::sessions_driver::port`). It needs
//! the demo feature `advanced` on either, as `--advanced-publish` does.

use crate::sessions_driver::port::both_engines;
#[cfg(feature = "advanced")]
use crate::sessions_driver::port::DriverPublisher;
use crate::sessions_driver::stream::{self, stream_keys};
#[cfg(feature = "advanced")]
use crate::sessions_driver::Args;
use crate::sessions_driver::{Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

/// How many samples the publisher keeps when the document names none: the
/// runtime's own default depth, which is also upstream's.
pub(crate) const DEFAULT_CACHE: u64 = 1;

pub(crate) static ROLE: RoleDef = RoleDef::gated_played_by(
    "advanced_publish",
    stream_keys!(
        KeyDef::defaulted("cache", KeyKind::Count, DEFAULT_CACHE),
        KeyDef::optional("heartbeat_ms", KeyKind::Millis),
    ),
    "advanced",
    cfg!(feature = "advanced"),
    both_engines!(run),
)
.checked(stream::check);

/// What the publisher is asked for, read once from the role's keys and handed to either engine:
/// a cache `cache` samples deep, and the last-number beacon every `heartbeat_ms` when one is
/// asked for.
#[cfg(feature = "advanced")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PublisherAsk {
    pub(crate) cache: u64,
    pub(crate) heartbeat_ms: Option<u64>,
}

#[cfg(feature = "advanced")]
impl PublisherAsk {
    /// The ask the role's keys make, the cache's default applied.
    pub(crate) fn of(args: &Args) -> Self {
        PublisherAsk {
            cache: args.int("cache").unwrap_or(DEFAULT_CACHE),
            heartbeat_ms: args.int("heartbeat_ms"),
        }
    }
}

/// The line that says what was declared, the same on either engine.
#[cfg(feature = "advanced")]
fn declared_line(key: &str, ask: PublisherAsk) -> String {
    format!(
        "declared key={key} cache={} heartbeat_ms={}",
        ask.cache,
        ask.heartbeat_ms
            .map_or_else(|| "none".to_string(), |ms| ms.to_string())
    )
}

#[cfg(not(feature = "advanced"))]
async fn run<S: DriverSession>(_ctx: Ctx<S>) {}

#[cfg(feature = "advanced")]
async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let key = ctx.text("key");
    let ask = PublisherAsk::of(ctx.args());
    let publisher = match ctx.session.advanced_publisher(&key, ask) {
        Ok(publisher) => publisher,
        Err(e) => {
            ctx.say.line(&format!("refused key={key}: {e}"));
            return;
        }
    };
    ctx.say.line(&declared_line(&key, ask));
    stream::run(&ctx, &key, |bytes| match publisher.put(bytes) {
        Ok(()) => ctx
            .say
            .line(&format!("sent key={key} bytes={}", bytes.len())),
        Err(e) => ctx.say.line(&format!("refused key={key}: {e}")),
    })
    .await;
    ctx.hold().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{read_sessions_document, BuildCapabilities, SessionsPlan};
    use crate::sessions_driver::{all_words, Args, DriverEntry, Value};

    const HEAD: &str = r#"{ sessions: [ { name: "a", mode: "client", transport: "unicast",
        connect: { endpoints: ["tcp/127.0.0.1:7447"] }, driver: [ ROLE ] } ] }"#;

    fn read(role: &str) -> Result<SessionsPlan, Vec<String>> {
        read_sessions_document(&HEAD.replace("ROLE", role))
            .map_err(|refusals| refusals.into_iter().map(|r| r.to_string()).collect())
    }

    fn entry(role: &str) -> DriverEntry {
        read(role)
            .expect("the document is accepted")
            .sessions
            .remove(0)
            .driver
            .remove(0)
    }

    #[test]
    fn the_role_is_available_exactly_when_the_feature_is_built() {
        assert_eq!(ROLE.word, "advanced_publish");
        assert_eq!(ROLE.feature, Some("advanced"));
        assert_eq!(ROLE.available, cfg!(feature = "advanced"));
    }

    /// The keys are read as written, the cache depth defaults to one and the
    /// optional ones are absent when the document leaves them out.
    #[test]
    fn the_keys_are_read_and_the_cache_defaults_to_one() {
        assert_eq!(
            entry(r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20 }"#),
            DriverEntry {
                word: "advanced_publish",
                after_ms: 0,
                args: Args::of(&[
                    ("key", Value::Text("d/a".into())),
                    ("payload", Value::Text("x".into())),
                    ("period_ms", Value::Int(20)),
                    ("cache", Value::Int(DEFAULT_CACHE)),
                ]),
            }
        );
        assert_eq!(
            entry(
                r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20,
                    count: 4, cache: 3, heartbeat_ms: 250, after_ms: 9 }"#
            ),
            DriverEntry {
                word: "advanced_publish",
                after_ms: 9,
                args: Args::of(&[
                    ("key", Value::Text("d/a".into())),
                    ("payload", Value::Text("x".into())),
                    ("period_ms", Value::Int(20)),
                    ("count", Value::Int(4)),
                    ("cache", Value::Int(3)),
                    ("heartbeat_ms", Value::Int(250)),
                ]),
            }
        );
    }

    /// A missing key, a key of another role and a wrong kind are each refused at
    /// their own key path.
    #[test]
    fn a_missing_foreign_or_ill_typed_key_is_refused_by_path() {
        let at = "sessions[0].driver[0]";
        assert_eq!(
            read(r#"{ role: "advanced_publish", key: "d/a", period_ms: 20 }"#).map(|_| ()),
            Err(vec![format!(
                "{at}.payload: give exactly one of payload, payload_hex and payload_bytes"
            )])
        );
        assert_eq!(
            read(r#"{ role: "advanced_publish", payload: "x", period_ms: 20 }"#).map(|_| ()),
            Err(vec![format!(
                "{at}.key: required, a keyexpr with no whitespace"
            )])
        );
        assert_eq!(
            read(r#"{ role: "advanced_publish", key: "d/a", payload: "x" }"#).map(|_| ()),
            Err(vec![format!(
                "{at}.period_ms: give exactly one of period_ms and rate_per_s"
            )])
        );
        assert_eq!(
            read(
                r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20,
                    history: 3 }"#
            )
            .map(|_| ()),
            Err(vec![format!(
                "{at}.history: not a key of the `advanced_publish` role"
            )])
        );
        assert_eq!(
            read(
                r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20,
                    cache: 0, heartbeat_ms: "soon" }"#
            )
            .map(|_| ()),
            Err(vec![
                format!("{at}.cache: must be a positive integer"),
                format!("{at}.heartbeat_ms: must be a positive integer"),
            ])
        );
    }

    /// A build without the feature refuses the role by key path, naming the
    /// feature, rather than skipping it.
    #[test]
    fn a_build_without_the_feature_refuses_the_role_by_path() {
        let plan = read(r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20 }"#)
            .expect("the rules accept it");
        let caps = BuildCapabilities {
            multicast: true,
            iface: true,
            scouting_responder: true,
            access_multicast: true,
            driver_roles: all_words()
                .into_iter()
                .filter(|w| *w != "advanced_publish")
                .collect(),
            schemes: vec!["tcp"],
            coop_engine: false,
        };
        let refused: Vec<String> = plan
            .build_refusals(&caps)
            .into_iter()
            .map(|r| r.to_string())
            .collect();
        assert_eq!(
            refused,
            vec![
                "sessions[0].driver[0].role: the `advanced_publish` role needs the `advanced` \
                 build feature (build: cargo build -p wz-ap-demo --features advanced)"
            ]
        );
    }

    /// The keys are read into one ask, which both engines are handed: the cache's default when
    /// the document names none, the beacon only when it names a period. Turned red by a key read
    /// into the other, or the default lost.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_keys_are_read_into_one_ask() {
        let bare =
            entry(r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20 }"#);
        assert_eq!(
            PublisherAsk::of(&bare.args),
            PublisherAsk {
                cache: DEFAULT_CACHE,
                heartbeat_ms: None
            }
        );
        let full = entry(
            r#"{ role: "advanced_publish", key: "d/a", payload: "x", period_ms: 20, cache: 3,
                heartbeat_ms: 250 }"#,
        );
        assert_eq!(
            PublisherAsk::of(&full.args),
            PublisherAsk {
                cache: 3,
                heartbeat_ms: Some(250)
            }
        );
    }

    /// The declared line names the depth and the beacon, `none` for a beacon not asked for.
    /// Turned red by a line that drops either or spells an absent beacon otherwise.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_declared_line_names_the_cache_and_the_beacon() {
        assert_eq!(
            declared_line(
                "d/a",
                PublisherAsk {
                    cache: 3,
                    heartbeat_ms: None
                }
            ),
            "declared key=d/a cache=3 heartbeat_ms=none"
        );
        assert_eq!(
            declared_line(
                "d/a",
                PublisherAsk {
                    cache: 1,
                    heartbeat_ms: Some(250)
                }
            ),
            "declared key=d/a cache=1 heartbeat_ms=250"
        );
    }
}
