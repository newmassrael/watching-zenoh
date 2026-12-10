// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `advanced_subscribe`: hold an advanced subscriber on `key`, printing each
//! sample and each miss it reports.
//!
//! `history` and `history_age_ms` make the join ask the publishers' caches for
//! what they kept (the newest `history` samples, none older than the age);
//! `recovery` arms retransmission, and `periodic_ms` is the period of the
//! `periodic` kind. A subscriber that names no history asks for none: the
//! one-shot `--advanced-subscribe` asks for the whole cache even then, which a
//! document that wants no history must be able to decline.
//!
//! Written over the session port, so both engines play it: the tokio engine's own advanced
//! subscriber, and zenoh-ext's on the cooperative one (`crate::sessions_driver::port`). It needs
//! the demo feature `advanced` on either, as `--advanced-subscribe` does.

use crate::sessions_driver::port::both_engines;
#[cfg(feature = "advanced")]
use crate::sessions_driver::port::Seen;
use crate::sessions_driver::{Args, Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

/// The ceiling on `periodic_ms`, one hour, as on the one-shot
/// `--advanced-recovery-periodic`: a period no run will reach reports the
/// trigger as armed while it never fires.
pub(crate) const PERIODIC_MAX_MS: u64 = 3_600_000;

pub(crate) static ROLE: RoleDef = RoleDef::gated_played_by(
    "advanced_subscribe",
    &[
        KeyDef::required("key", KeyKind::Keyexpr),
        KeyDef::optional("history", KeyKind::Count),
        KeyDef::optional("history_age_ms", KeyKind::Millis),
        KeyDef::optional(
            "recovery",
            KeyKind::Word(&["samples", "periodic", "heartbeat"]),
        ),
        KeyDef::optional("periodic_ms", KeyKind::Millis),
    ],
    "advanced",
    cfg!(feature = "advanced"),
    both_engines!(run),
)
.checked(check);

/// `periodic_ms` is the period of the periodic re-ask and means nothing for any
/// other recovery, so it is required with `recovery: "periodic"` and refused
/// without it, rather than ignored.
fn check(args: &Args) -> Vec<(&'static str, String)> {
    let mut refused = Vec::new();
    match (args.text("recovery"), args.int("periodic_ms")) {
        (Some("periodic"), None) => refused.push((
            "periodic_ms",
            "required when recovery is periodic: the period of the re-ask, in milliseconds"
                .to_string(),
        )),
        (Some("periodic"), Some(ms)) if ms > PERIODIC_MAX_MS => refused.push((
            "periodic_ms",
            format!(
                "{ms} ms exceeds the {PERIODIC_MAX_MS} ms ceiling; a period no run will reach \
                 reports the trigger as armed while it never fires"
            ),
        )),
        (Some("periodic"), Some(_)) | (_, None) => {}
        (_, Some(_)) => refused.push((
            "periodic_ms",
            "only meaningful when recovery is periodic".to_string(),
        )),
    }
    refused
}

/// The trigger of the recovery the document words.
#[cfg(feature = "advanced")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// Retransmission of what a gap in the numbers says is missing, and no trigger beside it.
    Samples,
    /// The same, and a re-ask every `period_ms`.
    Periodic { period_ms: u64 },
    /// The same, and a re-ask on each publisher's beacon.
    Heartbeat,
}

/// What the subscriber is asked for, read once from the role's keys and handed to either engine.
#[cfg(feature = "advanced")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SubscriberAsk {
    /// How many samples of history, at most, a source is asked for.
    pub(crate) history: Option<u64>,
    /// How old a sample of history may be, at most.
    pub(crate) history_age_ms: Option<u64>,
    pub(crate) recovery: Option<Recovery>,
}

#[cfg(feature = "advanced")]
impl SubscriberAsk {
    /// The ask the role's keys make. `check` has already seen to it that `periodic` comes with
    /// its period and that no other recovery does.
    pub(crate) fn of(args: &Args) -> Self {
        let recovery = match (args.text("recovery"), args.int("periodic_ms")) {
            (None, _) => None,
            (Some("periodic"), Some(period_ms)) => Some(Recovery::Periodic { period_ms }),
            (Some("heartbeat"), _) => Some(Recovery::Heartbeat),
            (Some(_), _) => Some(Recovery::Samples),
        };
        SubscriberAsk {
            history: args.int("history"),
            history_age_ms: args.int("history_age_ms"),
            recovery,
        }
    }
}

/// A number, or `none` for a key the document left out.
#[cfg(feature = "advanced")]
fn shown<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "none".to_string(), |v| v.to_string())
}

/// The line that says what was declared, the same on either engine. `heartbeat_channel_live` is
/// what the subscriber built, not what was asked: the tokio engine's drops the heartbeat channel
/// without a word when it cannot derive the key, and the request alone reads as armed.
#[cfg(feature = "advanced")]
fn declared_line(key: &str, ask: SubscriberAsk, heartbeat_channel_live: bool) -> String {
    let (recovery, periodic_ms) = match ask.recovery {
        None => (None, None),
        Some(Recovery::Samples) => (Some("samples"), None),
        Some(Recovery::Periodic { period_ms }) => (Some("periodic"), Some(period_ms)),
        Some(Recovery::Heartbeat) => (Some("heartbeat"), None),
    };
    format!(
        "declared key={key} history={} recovery={} history_age_ms={} periodic_ms={} \
         heartbeat_channel_live={heartbeat_channel_live}",
        shown(ask.history),
        shown(recovery),
        shown(ask.history_age_ms),
        shown(periodic_ms),
    )
}

#[cfg(not(feature = "advanced"))]
async fn run<S: DriverSession>(_ctx: Ctx<S>) {}

#[cfg(feature = "advanced")]
async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let key = ctx.text("key");
    let ask = SubscriberAsk::of(ctx.args());
    let on_sample = ctx.say.clone();
    let on_miss = ctx.say.clone();
    let miss_key = key.clone();
    let declared = ctx.session.advanced_subscriber(
        &key,
        ask,
        move |sample: Seen<'_>| {
            on_sample.line(&format!(
                "sample key={} kind={:?} bytes={}",
                sample.key,
                sample.kind,
                sample.payload.len()
            ));
        },
        move |missed| on_miss.line(&format!("miss key={miss_key} missed={missed}")),
    );
    match declared {
        Ok(subscriber) => {
            ctx.say
                .line(&declared_line(&key, ask, subscriber.heartbeat_channel_live));
            ctx.hold().await;
            drop(subscriber.held);
        }
        Err(e) => ctx.say.line(&format!("refused key={key}: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{read_sessions_document, BuildCapabilities, SessionsPlan};
    use crate::sessions_driver::{all_words, DriverEntry, Value};

    const HEAD: &str = r#"{ sessions: [ { name: "a", mode: "client", transport: "unicast",
        connect: { endpoints: ["tcp/127.0.0.1:7447"] }, driver: [ ROLE ] } ] }"#;

    fn read(role: &str) -> Result<SessionsPlan, Vec<String>> {
        read_sessions_document(&HEAD.replace("ROLE", role))
            .map_err(|refusals| refusals.into_iter().map(|r| r.to_string()).collect())
    }

    fn refused(role: &str) -> Vec<String> {
        read(role).expect_err("the document is refused")
    }

    fn entry(role: &str) -> DriverEntry {
        read(role)
            .expect("the document is accepted")
            .sessions
            .remove(0)
            .driver
            .remove(0)
    }

    const AT: &str = "sessions[0].driver[0]";

    #[test]
    fn the_role_is_available_exactly_when_the_feature_is_built() {
        assert_eq!(ROLE.word, "advanced_subscribe");
        assert_eq!(ROLE.feature, Some("advanced"));
        assert_eq!(ROLE.available, cfg!(feature = "advanced"));
    }

    /// Only the key is required; the rest is read as written and absent when the
    /// document leaves it out.
    #[test]
    fn the_keys_are_read_as_written() {
        assert_eq!(
            entry(r#"{ role: "advanced_subscribe", key: "d/**" }"#),
            DriverEntry {
                word: "advanced_subscribe",
                after_ms: 0,
                args: Args::of(&[("key", Value::Text("d/**".into()))]),
            }
        );
        assert_eq!(
            entry(
                r#"{ role: "advanced_subscribe", key: "d/a", history: 3, history_age_ms: 1500,
                    recovery: "periodic", periodic_ms: 200, after_ms: 40 }"#
            ),
            DriverEntry {
                word: "advanced_subscribe",
                after_ms: 40,
                args: Args::of(&[
                    ("key", Value::Text("d/a".into())),
                    ("history", Value::Int(3)),
                    ("history_age_ms", Value::Int(1500)),
                    ("recovery", Value::Text("periodic".into())),
                    ("periodic_ms", Value::Int(200)),
                ]),
            }
        );
        for word in ["samples", "heartbeat"] {
            let doc =
                format!(r#"{{ role: "advanced_subscribe", key: "d/a", recovery: "{word}" }}"#);
            assert_eq!(entry(&doc).args.text("recovery"), Some(word));
        }
    }

    /// A missing key, a key of another role and a wrong kind are each refused at
    /// their own key path.
    #[test]
    fn a_missing_foreign_or_ill_typed_key_is_refused_by_path() {
        assert_eq!(
            refused(r#"{ role: "advanced_subscribe", history: 3 }"#),
            vec![format!("{AT}.key: required, a keyexpr with no whitespace")]
        );
        assert_eq!(
            refused(r#"{ role: "advanced_subscribe", key: "d/a", cache: 3 }"#),
            vec![format!(
                "{AT}.cache: not a key of the `advanced_subscribe` role"
            )]
        );
        assert_eq!(
            refused(
                r#"{ role: "advanced_subscribe", key: "d/a", history: 0, history_age_ms: "old",
                    recovery: "always", periodic_ms: -5 }"#
            ),
            vec![
                format!("{AT}.history: must be a positive integer"),
                format!("{AT}.history_age_ms: must be a positive integer"),
                format!("{AT}.recovery: must be one of: samples, periodic, heartbeat"),
                format!("{AT}.periodic_ms: must be a positive integer"),
            ]
        );
    }

    /// `periodic_ms` is required with a periodic recovery and refused with any
    /// other, each at the key, and the one-shot ceiling holds.
    #[test]
    fn the_period_belongs_to_the_periodic_recovery_alone() {
        assert_eq!(
            refused(r#"{ role: "advanced_subscribe", key: "d/a", recovery: "periodic" }"#),
            vec![format!(
                "{AT}.periodic_ms: required when recovery is periodic: the period of the \
                 re-ask, in milliseconds"
            )]
        );
        let only_when_periodic =
            format!("{AT}.periodic_ms: only meaningful when recovery is periodic");
        for recovery in [r#"recovery: "samples","#, r#"recovery: "heartbeat","#, ""] {
            let doc = format!(
                r#"{{ role: "advanced_subscribe", key: "d/a", {recovery} periodic_ms: 100 }}"#
            );
            assert_eq!(refused(&doc), vec![only_when_periodic.clone()], "{doc}");
        }
        assert_eq!(
            refused(
                r#"{ role: "advanced_subscribe", key: "d/a", recovery: "periodic",
                    periodic_ms: 3600001 }"#
            ),
            vec![format!(
                "{AT}.periodic_ms: 3600001 ms exceeds the 3600000 ms ceiling; a period no run \
                 will reach reports the trigger as armed while it never fires"
            )]
        );
        let at_the_ceiling = entry(
            r#"{ role: "advanced_subscribe", key: "d/a", recovery: "periodic",
                periodic_ms: 3600000 }"#,
        );
        assert_eq!(
            at_the_ceiling.args.int("periodic_ms"),
            Some(PERIODIC_MAX_MS)
        );
    }

    /// The rule is a function of the keys alone, so it is held without a document.
    #[test]
    fn the_cross_key_rule_reads_the_recovery_and_the_period() {
        let args = |pairs: &[(&'static str, Value)]| Args::of(pairs);
        let word = |w: &str| Value::Text(w.to_string());
        assert!(check(&args(&[])).is_empty());
        assert!(check(&args(&[("recovery", word("samples"))])).is_empty());
        assert!(check(&args(&[
            ("recovery", word("periodic")),
            ("periodic_ms", Value::Int(1)),
        ]))
        .is_empty());
        let refusals = check(&args(&[("recovery", word("periodic"))]));
        assert_eq!(refusals.len(), 1);
        assert_eq!(refusals[0].0, "periodic_ms");
        let refusals = check(&args(&[("periodic_ms", Value::Int(1))]));
        assert_eq!(refusals.len(), 1);
        assert_eq!(refusals[0].0, "periodic_ms");
    }

    /// A build without the feature refuses the role by key path, naming the
    /// feature, rather than skipping it.
    #[test]
    fn a_build_without_the_feature_refuses_the_role_by_path() {
        let plan =
            read(r#"{ role: "advanced_subscribe", key: "d/a" }"#).expect("the rules accept it");
        let caps = BuildCapabilities {
            multicast: true,
            iface: true,
            scouting_responder: true,
            access_multicast: true,
            driver_roles: all_words()
                .into_iter()
                .filter(|w| *w != "advanced_subscribe")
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
                "sessions[0].driver[0].role: the `advanced_subscribe` role needs the `advanced` \
                 build feature (build: cargo build -p wz-ap-demo --features advanced)"
            ]
        );
    }

    /// The keys are read into one ask, which both engines are handed: no history and no recovery
    /// unless named, the period only with the periodic recovery. Turned red by a key read into
    /// another, or a word mapped to another trigger.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_keys_are_read_into_one_ask() {
        let ask = |role: &str| SubscriberAsk::of(&entry(role).args);
        assert_eq!(
            ask(r#"{ role: "advanced_subscribe", key: "d/a" }"#),
            SubscriberAsk {
                history: None,
                history_age_ms: None,
                recovery: None
            }
        );
        assert_eq!(
            ask(
                r#"{ role: "advanced_subscribe", key: "d/a", history: 3, history_age_ms: 1500,
                    recovery: "periodic", periodic_ms: 200 }"#
            ),
            SubscriberAsk {
                history: Some(3),
                history_age_ms: Some(1500),
                recovery: Some(Recovery::Periodic { period_ms: 200 })
            }
        );
        assert_eq!(
            ask(r#"{ role: "advanced_subscribe", key: "d/a", recovery: "samples" }"#).recovery,
            Some(Recovery::Samples)
        );
        assert_eq!(
            ask(r#"{ role: "advanced_subscribe", key: "d/a", recovery: "heartbeat" }"#).recovery,
            Some(Recovery::Heartbeat)
        );
    }

    #[cfg(feature = "advanced")]
    #[test]
    fn the_declared_line_names_what_was_asked_and_what_was_built() {
        let none = SubscriberAsk {
            history: None,
            history_age_ms: None,
            recovery: None,
        };
        assert_eq!(
            declared_line("d/a", none, false),
            "declared key=d/a history=none recovery=none history_age_ms=none periodic_ms=none \
             heartbeat_channel_live=false"
        );
        assert_eq!(
            declared_line(
                "d/a",
                SubscriberAsk {
                    history: Some(3),
                    history_age_ms: Some(1500),
                    recovery: Some(Recovery::Heartbeat)
                },
                true
            ),
            "declared key=d/a history=3 recovery=heartbeat history_age_ms=1500 \
             periodic_ms=none heartbeat_channel_live=true"
        );
        assert_eq!(
            declared_line(
                "d/a",
                SubscriberAsk {
                    recovery: Some(Recovery::Periodic { period_ms: 250 }),
                    ..none
                },
                false
            ),
            "declared key=d/a history=none recovery=periodic history_age_ms=none \
             periodic_ms=250 heartbeat_channel_live=false"
        );
    }
}
