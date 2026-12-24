// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The policy a node's config states is enforced on the paths a program uses, in both directions,
//! and the same traffic with no policy is delivered. Each leg has its CONTROL, the identical
//! traffic between nodes with no policy, since a denied sample that never arrived proves nothing
//! of a network whose samples never arrive.
//!
//! The nodes are sessions of this library that meet in the simulated world (`crate::sim_world`):
//! what is sent is counted once the world rests, when everything that was going to arrive has, so
//! a count is exact and nothing waits on the host's clock.
//!
//! Two sending paths are driven, because they are different code: `z_put` on the session, and a
//! put on a declared publisher. A policy that holds on one and not the other is the bypass this
//! module looks for. What a policy does to declarations, to queries and to one user of several is
//! in the modules below.

use super::pair::{met, subscriber_of, undeclare_subscriber, Entries, Sender, Via, BOTH_PATHS};
use super::*;
use std::sync::atomic::Ordering::SeqCst;

#[cfg(feature = "liveliness")]
mod declarations;
#[cfg(all(feature = "query", feature = "queryable"))]
mod queries;
#[cfg(feature = "auth_usrpwd")]
mod subjects;

/// A key the policy under test governs, and one it does not.
const GOVERNED: &str = "denied/data";
const FREE: &str = "allowed/data";
/// The keys of each kind.
const ALL_GOVERNED: &str = "denied/**";
const ALL_FREE: &str = "allowed/**";

/// A policy denying `message` on the governed keys in `flow`, for the subject `subject` states,
/// and allowing the rest.
fn denying(message: &str, flow: &str, subject: &str) -> Vec<(&'static str, String)> {
    vec![
        ("access_control/enabled", "true".to_owned()),
        ("access_control/default_permission", "\"allow\"".to_owned()),
        (
            "access_control/rules",
            format!(
                r#"[{{ id: "deny_governed", key_exprs: ["{ALL_GOVERNED}"],
                      messages: ["{message}"], flows: ["{flow}"], permission: "deny" }}]"#
            ),
        ),
        (
            "access_control/subjects",
            format!(r#"[{{ id: "governed", {subject} }}]"#),
        ),
        (
            "access_control/policies",
            r#"[{ rules: ["deny_governed"], subjects: ["governed"] }]"#.to_owned(),
        ),
    ]
}

/// How many samples a listener's two subscribers were handed.
#[derive(Debug, PartialEq, Eq)]
struct Arrived {
    governed: usize,
    free: usize,
}

/// What a listener's subscribers of the governed and of the free keys are handed of what a client
/// sends by `via`: `burst` puts of `len` bytes on the governed key, then one on the free key.
fn arrivals(
    at_listener: &Entries,
    at_client: &Entries,
    via: Via,
    burst: usize,
    len: usize,
) -> Arrived {
    let (world, listener, client) = met(at_listener, at_client);
    let at_governed: &'static Heard = Box::leak(Box::default());
    let at_free: &'static Heard = Box::leak(Box::default());
    let subscribers = [
        subscriber_of(&listener, ALL_GOVERNED, at_governed),
        subscriber_of(&listener, ALL_FREE, at_free),
    ];
    world.turns_to_rest();
    let governed = Sender::new(&client, via, GOVERNED);
    let free = Sender::new(&client, via, FREE);
    world.turns_to_rest();
    for _ in 0..burst {
        governed.put(len);
        world.turns_to_rest();
    }
    free.put(1);
    world.turns_to_rest();
    let arrived = Arrived {
        governed: at_governed.samples.load(SeqCst),
        free: at_free.samples.load(SeqCst),
    };
    governed.end();
    free.end();
    for subscriber in subscribers {
        undeclare_subscriber(subscriber);
    }
    world.end([client, listener]);
    arrived
}

/// The CONTROL of this module: with no policy every put arrives, by either path. Turned red by a
/// put, or a publisher's put, that reaches no link.
#[test]
fn control_without_a_policy_every_put_arrives_on_both_paths() {
    for via in BOTH_PATHS {
        assert_eq!(
            arrivals(&[], &[], via, 5, 7),
            Arrived {
                governed: 5,
                free: 1
            },
            "{via:?}"
        );
    }
}

/// A put the listener's ingress rules deny is handed to no subscriber of its. Turned red by an open
/// that leaves the document's access control out of the engine's config.
#[test]
fn an_ingress_deny_rule_drops_the_governed_put_before_the_subscriber_on_both_paths() {
    let policy = denying("put", "ingress", "");
    for via in BOTH_PATHS {
        assert_eq!(
            arrivals(&policy, &[], via, 5, 7),
            Arrived {
                governed: 0,
                free: 1
            },
            "{via:?}"
        );
    }
}

/// A put the sender's egress rules deny is sent to no one. Turned red by a sending path that does
/// not ask the rules.
#[test]
fn an_egress_deny_rule_keeps_the_governed_put_off_the_wire_on_both_paths() {
    let policy = denying("put", "egress", "");
    for via in BOTH_PATHS {
        assert_eq!(
            arrivals(&[], &policy, via, 5, 7),
            Arrived {
                governed: 0,
                free: 1
            },
            "{via:?}"
        );
    }
}

/// A size limit of `limit` bytes on the governed keys at ingress.
fn at_most(limit: usize) -> Vec<(&'static str, String)> {
    vec![(
        "low_pass_filter",
        format!(
            r#"[{{ messages: ["put"], key_exprs: ["{ALL_GOVERNED}"], flows: ["ingress"],
                  size_limit: {limit} }}]"#
        ),
    )]
}

/// A payload past the filter's limit is dropped and one within it is delivered, on a key the filter
/// names, so the CONTROL is the put within the limit on the same key. Turned red by an open that
/// leaves the filter out, or by a filter that drops whatever it governs.
#[test]
fn a_low_pass_filter_drops_a_payload_past_its_limit_on_both_paths() {
    let filter = at_most(16);
    for via in BOTH_PATHS {
        for (len, governed) in [(8, 3), (64, 0)] {
            assert_eq!(
                arrivals(&filter, &[], via, 3, len),
                Arrived { governed, free: 1 },
                "{via:?}: payloads of {len} bytes under a limit of 16"
            );
        }
    }
}

/// A put too big for one frame is fragmented, rejoined by the receiver, and turned into a message
/// in a different place from one that fits: the rules hold for it all the same, or a size limit
/// would be stepped around by exactly what it is for. The CONTROL is the same payload with no
/// policy, which arrives. Turned red by a rejoined message that is judged by no rule.
#[test]
fn a_put_too_big_for_one_frame_is_judged_like_one_that_fits_on_both_paths() {
    let batch = wz_session_core::limits::SessionLimits::defaults().pico_unicast_batch_bytes();
    let big = 2 * batch;
    for via in BOTH_PATHS {
        for (policy, governed, what) in [
            (Vec::new(), 2, "CONTROL: no policy"),
            (denying("put", "ingress", ""), 0, "the ingress rules"),
            (at_most(batch), 0, "the size limit"),
        ] {
            assert_eq!(
                arrivals(&policy, &[], via, 2, big),
                Arrived { governed, free: 1 },
                "{via:?}: {what}"
            );
        }
    }
}

/// A downsampling rule of one message a second lets one put of a burst made within one instant
/// through, and another once the second has passed. The time is the world's, which stands still
/// through the burst; the CONTROL is the burst with no rule. Turned red by an open that leaves the
/// rule out, one that times it by another clock than the session's, or a rule that drops for good.
#[cfg(feature = "time-base")]
#[test]
fn a_downsampling_rule_thins_a_burst_on_both_paths() {
    const BURST: usize = 40;
    let rule = [(
        "downsampling",
        format!(
            r#"[{{ messages: ["put"], flows: ["ingress"],
                  rules: [{{ key_expr: "{ALL_GOVERNED}", freq: 1.0 }}] }}]"#
        ),
    )];
    for via in BOTH_PATHS {
        for (policy, at_once, later) in [(&[][..], BURST, 1), (&rule[..], 1, 1)] {
            let (world, listener, client) = met(policy, &[]);
            let heard: &'static Heard = Box::leak(Box::default());
            let subscriber = subscriber_of(&listener, ALL_GOVERNED, heard);
            world.turns_to_rest();
            let governed = Sender::new(&client, via, GOVERNED);
            world.turns_to_rest();
            let began = world.now_ms();
            for _ in 0..BURST {
                governed.put(7);
                world.turns_to_rest();
            }
            assert_eq!(
                world.now_ms(),
                began,
                "the burst is made within one instant"
            );
            assert_eq!(
                heard.samples.swap(0, SeqCst),
                at_once,
                "{via:?}: of a burst of {BURST} under {policy:?}"
            );
            world.run_ms(2_000);
            governed.put(7);
            world.turns_to_rest();
            assert_eq!(
                heard.samples.load(SeqCst),
                later,
                "{via:?}: once the interval has passed under {policy:?}"
            );
            governed.end();
            undeclare_subscriber(subscriber);
            world.end([client, listener]);
        }
    }
}
