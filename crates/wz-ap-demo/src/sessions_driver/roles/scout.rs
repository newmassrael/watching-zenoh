// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `scout`: ask the scouting group who is there and print every answer, dialling
//! nobody.
//!
//! The one-shot `--scout` mode resolves ONE locator and opens a session at it.
//! This role only observes: it sends one Scout for the roles `what` names, keeps
//! the window open for `timeout_ms`, and says one line per Hello that came back,
//! so a harness can see which nodes of a network answer and as what.
//!
//! `address`, `interface` and `ttl` are zenoh's `scouting/multicast/address`,
//! `interface` and `ttl`, with the meaning and the spelling they have in a
//! session's `scouting.multicast` block (`sessions_scouting`).
//!
//! ```text
//! { role: "scout", what: "router,peer", address: "224.0.0.224:7446",
//!   interface: "eth0", ttl: 1, timeout_ms: 3000 }
//! ```
//!
//! Written over the session port, so both engines play it: the tokio engine asks by its own
//! scouting window and the cooperative one by the zenoh API's `scout`
//! (`crate::sessions_driver::survey`). It needs `scouting-active` on either.
//!
//! Lines: `started what=<list> group=<ip>:<port>` (`[<ipv6>]:<port>` for an IPv6
//! group), then one `hello zid=<hex> whatami=<role> locators=<a;b>` per Hello
//! (`none` when the node advertised no locator) and `done hellos=<n>` once the
//! window ends.

#[cfg(feature = "scouting-active")]
use std::net::SocketAddr;
#[cfg(feature = "scouting-active")]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "scouting-active")]
use std::sync::Arc;

use wz::runtime_tokio::config::scout_multicast_socket;

#[cfg(feature = "scouting-active")]
use crate::args::ScoutSocketArgs;
use crate::sessions_driver::port::both_engines;
#[cfg(feature = "scouting-active")]
use crate::sessions_driver::survey::{SurveyAsk, Surveyed};
use crate::sessions_driver::{Args, Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

/// How long the window collects Hellos when the document names no `timeout_ms`.
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 3_000;

/// The roles a Scout asks for when the document names no `what`: what a client
/// looks for (zenoh's `scouting/multicast/autoconnect.client`).
#[cfg(feature = "scouting-active")]
const DEFAULT_WHAT: &str = "router,peer";

/// The roles a Scout can ask for and the bit each takes in its `what` mask
/// (`WhatAmIMatcher`: router 0b001, peer 0b010, client 0b100).
const ROLE_BITS: [(&str, u8); 3] = [("router", 0b001), ("peer", 0b010), ("client", 0b100)];

const WHAT_EXPECTED: &str = "expected a comma-separated list of router, peer or client";

pub(crate) static ROLE: RoleDef = RoleDef::gated_played_by(
    "scout",
    &[
        KeyDef::optional("what", KeyKind::Text),
        KeyDef::optional("address", KeyKind::Text),
        KeyDef::optional("interface", KeyKind::Text),
        KeyDef::optional("ttl", KeyKind::Count),
        KeyDef::defaulted("timeout_ms", KeyKind::Millis, DEFAULT_TIMEOUT_MS),
    ],
    "scouting-active",
    cfg!(feature = "scouting-active"),
    both_engines!(run),
)
.checked(check);

/// The Scout's `what` mask for a comma-separated list of roles, or why the list
/// is refused. An empty word is refused too: `router,,peer` is a typo, and a
/// Scout that silently asked for fewer roles finds fewer nodes with nothing to
/// say why.
fn what_mask(list: &str) -> Result<u8, String> {
    let mut mask = 0u8;
    for word in list.split(',') {
        let word = word.trim();
        match ROLE_BITS.iter().find(|(name, _)| *name == word) {
            Some((_, bit)) => mask |= *bit,
            None if word.is_empty() => return Err(format!("an empty word; {WHAT_EXPECTED}")),
            None => return Err(format!("`{word}` is not a role; {WHAT_EXPECTED}")),
        }
    }
    Ok(mask)
}

/// The roles of a `what` mask in a fixed order, comma-separated.
#[cfg(feature = "scouting-active")]
fn what_list(mask: u8) -> String {
    ROLE_BITS
        .iter()
        .filter(|(_, bit)| mask & *bit != 0)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(",")
}

/// The rules beyond a key's kind. The three socket keys are judged as the
/// session's `scouting.multicast` block and `--scout-addr` judge them, so one
/// spelling means one thing wherever it is written.
fn check(args: &Args) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(list) = args.text("what") {
        if let Err(why) = what_mask(list) {
            out.push(("what", why));
        }
    }
    if let Some(address) = args.text("address") {
        if scout_multicast_socket(Some(address)).is_err() {
            out.push((
                "address",
                "must be an <ip>:<port> socket, e.g. 224.0.0.224:7446".to_string(),
            ));
        }
    }
    if args.text("interface").is_some_and(str::is_empty) {
        out.push((
            "interface",
            "must be an interface name or address; leave the key out for `auto`".to_string(),
        ));
    }
    if args.int("ttl").is_some_and(|n| u32::try_from(n).is_err()) {
        out.push(("ttl", "must be a positive hop count".to_string()));
    }
    out
}

/// A build without the feature refuses the role by key path before anything plays it.
#[cfg(not(feature = "scouting-active"))]
async fn run<S: DriverSession>(_ctx: Ctx<S>) {}

/// The survey a document's keys ask for, or the role's line for the key that names none.
///
/// The keys were read by the same readers when the document was checked (`check`), so a refusal
/// here is a document that was not checked, and it is said rather than scouted past.
#[cfg(feature = "scouting-active")]
fn ask_of(args: &Args) -> Result<SurveyAsk, String> {
    let what = args.text("what").unwrap_or(DEFAULT_WHAT);
    let mask = what_mask(what).map_err(|why| format!("refused what={what}: {why}"))?;
    let address = args
        .text("address")
        .map(|address| scout_multicast_socket(Some(address)))
        .transpose()
        .map_err(|text| format!("refused address={text}: not an <ip>:<port> socket"))?;
    Ok(SurveyAsk {
        what: mask,
        socket: ScoutSocketArgs {
            address,
            interface: args.text("interface").map(str::to_string),
            ttl: args.int("ttl").and_then(|n| u32::try_from(n).ok()),
        },
        timeout_ms: args.int("timeout_ms").unwrap_or(DEFAULT_TIMEOUT_MS),
    })
}

/// What the role says once its survey of `group` is over, having heard `hellos` nodes.
#[cfg(feature = "scouting-active")]
fn closing(group: SocketAddr, surveyed: Result<Surveyed, String>, hellos: usize) -> Vec<String> {
    let lost = match surveyed {
        Err(why) => return vec![format!("refused group={group}: {why}")],
        Ok(Surveyed::Lost(cause)) => Some(format!("lost the scouting link: {cause}")),
        Ok(Surveyed::Closed) => None,
    };
    lost.into_iter()
        .chain([format!("done hellos={hellos}")])
        .collect()
}

#[cfg(feature = "scouting-active")]
async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let ask = match ask_of(ctx.args()) {
        Ok(ask) => ask,
        Err(refused) => {
            ctx.say.line(&refused);
            return;
        }
    };
    let group = ask.socket.socket();
    let heard = Arc::new(AtomicUsize::new(0));
    let (says, counted) = (ctx.say.clone(), Arc::clone(&heard));
    let surveyed = ctx
        .session
        .survey(
            &ask,
            || {
                ctx.say.line(&format!(
                    "started what={} group={group}",
                    what_list(ask.what)
                ));
            },
            move |hello| {
                says.line(&hello.line());
                counted.fetch_add(1, Ordering::Relaxed);
            },
        )
        .await;
    for line in closing(group, surveyed, heard.load(Ordering::Relaxed)) {
        ctx.say.line(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{read_sessions_document, BuildCapabilities};
    use crate::sessions_driver::{all_words, available_words, Value};

    fn with_role(role: &str) -> String {
        format!(
            r#"{{ sessions: [ {{ name: "a", mode: "client", transport: "unicast",
                connect: {{ endpoints: ["tcp/127.0.0.1:7447"] }}, driver: [ {role} ] }} ] }}"#
        )
    }

    fn refused(role: &str) -> Vec<String> {
        read_sessions_document(&with_role(role))
            .expect_err("refused")
            .iter()
            .map(|r| r.to_string())
            .collect()
    }

    fn args_of(role: &str) -> Args {
        let plan = read_sessions_document(&with_role(role)).expect("accepted");
        plan.sessions[0].driver[0].args.clone()
    }

    /// The keys read into what the document wrote; the window is the only key with
    /// a default.
    #[test]
    fn the_accepted_forms_read_into_their_keys() {
        assert_eq!(
            args_of(
                r#"{ role: "scout", what: "client,peer", address: "224.0.0.99:7000",
                    interface: "lo", ttl: 2, timeout_ms: 500 }"#
            ),
            Args::of(&[
                ("what", Value::Text("client,peer".into())),
                ("address", Value::Text("224.0.0.99:7000".into())),
                ("interface", Value::Text("lo".into())),
                ("ttl", Value::Int(2)),
                ("timeout_ms", Value::Int(500)),
            ])
        );
        assert_eq!(
            args_of(r#"{ role: "scout" }"#),
            Args::of(&[("timeout_ms", Value::Int(DEFAULT_TIMEOUT_MS))])
        );
    }

    /// Every word of `what` is a role, in any order and with any spacing; an
    /// unknown or empty word is refused, whatever else is in the list.
    #[test]
    fn what_is_a_list_of_roles() {
        assert_eq!(what_mask("router,peer"), Ok(0b011));
        assert_eq!(what_mask("client"), Ok(0b100));
        assert_eq!(what_mask(" peer , router,peer"), Ok(0b011));
        assert_eq!(what_mask("router,peer,client"), Ok(0b111));
        for (list, why) in [
            ("satellite", "`satellite` is not a role"),
            ("router,gateway", "`gateway` is not a role"),
            ("", "an empty word"),
            ("router,,peer", "an empty word"),
            ("peer,", "an empty word"),
        ] {
            assert_eq!(
                what_mask(list),
                Err(format!("{why}; {WHAT_EXPECTED}")),
                "{list:?}"
            );
        }
    }

    /// Each refusal names its key; a key the role does not take, and a key of
    /// another role, are refused as for every role.
    #[test]
    fn a_malformed_scout_is_refused_by_key() {
        assert_eq!(
            refused(r#"{ role: "scout", what: "router,satellite" }"#),
            vec![format!(
                "sessions[0].driver[0].what: `satellite` is not a role; {WHAT_EXPECTED}"
            )]
        );
        assert_eq!(
            refused(r#"{ role: "scout", what: "" }"#),
            vec![format!(
                "sessions[0].driver[0].what: an empty word; {WHAT_EXPECTED}"
            )]
        );
        assert_eq!(
            refused(r#"{ role: "scout", address: "224.0.0.224", interface: "", ttl: 4294967296 }"#),
            vec![
                "sessions[0].driver[0].address: must be an <ip>:<port> socket, e.g. \
                 224.0.0.224:7446"
                    .to_string(),
                "sessions[0].driver[0].interface: must be an interface name or address; \
                 leave the key out for `auto`"
                    .to_string(),
                "sessions[0].driver[0].ttl: must be a positive hop count".to_string(),
            ]
        );
        assert_eq!(
            refused(r#"{ role: "scout", what: 3, ttl: 0, timeout_ms: 0 }"#),
            vec![
                "sessions[0].driver[0].what: must be a string",
                "sessions[0].driver[0].ttl: must be a positive integer",
                "sessions[0].driver[0].timeout_ms: must be a positive integer",
            ]
        );
        assert_eq!(
            refused(r#"{ role: "scout", key: "d/q" }"#),
            vec!["sessions[0].driver[0].key: not a key of the `scout` role"]
        );
        assert_eq!(
            refused(r#"{ role: "get", key: "d/q", what: "peer" }"#),
            vec!["sessions[0].driver[0].what: not a key of the `get` role"]
        );
    }

    /// The `address` key is read by the config reader's own reading of
    /// `scouting/multicast/address`: a socket of either family is taken, and a zenoh-pico group
    /// locator or an unbracketed IPv6 address is refused by key, as `--scout-addr` and a
    /// session's `scouting` block refuse them.
    #[test]
    fn the_address_is_read_as_the_config_reader_reads_the_key() {
        assert_eq!(
            args_of(r#"{ role: "scout", address: "[ff05::231]:7511" }"#),
            Args::of(&[
                ("address", Value::Text("[ff05::231]:7511".into())),
                ("timeout_ms", Value::Int(DEFAULT_TIMEOUT_MS)),
            ])
        );
        for bad in ["udp/224.0.0.99:7000", "ff05::231:7511"] {
            assert_eq!(
                refused(&format!(r#"{{ role: "scout", address: "{bad}" }}"#)),
                vec![
                    "sessions[0].driver[0].address: must be an <ip>:<port> socket, e.g. \
                      224.0.0.224:7446"
                        .to_string()
                ],
                "{bad}"
            );
        }
    }

    /// The role is played exactly when the build has `scouting-active`; a build
    /// without it is refused at the role's own key and says which feature it needs.
    #[test]
    fn the_role_needs_the_scouting_active_build() {
        assert_eq!(ROLE.feature, Some("scouting-active"));
        assert_eq!(ROLE.available, cfg!(feature = "scouting-active"));
        assert_eq!(
            available_words().contains(&"scout"),
            cfg!(feature = "scouting-active")
        );
        let plan =
            read_sessions_document(&with_role(r#"{ role: "scout" }"#)).expect("passes the rules");
        let without = BuildCapabilities {
            multicast: true,
            iface: true,
            scouting_responder: true,
            access_multicast: true,
            driver_roles: all_words().into_iter().filter(|w| *w != "scout").collect(),
            schemes: vec!["tcp"],
            coop_engine: false,
        };
        let refusals: Vec<String> = plan
            .build_refusals(&without)
            .iter()
            .map(|r| r.to_string())
            .collect();
        assert_eq!(
            refusals,
            vec![
                "sessions[0].driver[0].role: the `scout` role needs the `scouting-active` \
                 build feature (build: cargo build -p wz-ap-demo --features scouting-active)"
            ]
        );
    }

    /// Every key of the role reaches its survey, and one it does not name is zenoh's own: the
    /// group, no pinned interface, no stated hop limit. Turned red by a key left out of the ask.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn the_survey_asks_what_the_keys_name() {
        let named = ask_of(&args_of(
            r#"{ role: "scout", what: "client,peer", address: "224.0.0.99:7000",
                interface: "lo", ttl: 2, timeout_ms: 500 }"#,
        ))
        .expect("a document that was checked");
        assert_eq!((named.what, named.timeout_ms), (0b110, 500));
        assert_eq!(named.socket.socket().to_string(), "224.0.0.99:7000");
        assert_eq!(named.socket.interface.as_deref(), Some("lo"));
        assert_eq!(named.socket.ttl, Some(2));

        let unnamed =
            ask_of(&args_of(r#"{ role: "scout" }"#)).expect("a document that was checked");
        assert_eq!(
            (unnamed.what, unnamed.timeout_ms),
            (0b011, DEFAULT_TIMEOUT_MS)
        );
        assert_eq!(unnamed.socket.socket().to_string(), "224.0.0.224:7446");
        assert_eq!((unnamed.socket.interface, unnamed.socket.ttl), (None, None));
    }

    /// Keys nobody checked are refused with the role's line and never scouted past.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn keys_that_were_not_checked_are_refused_by_the_role() {
        for (key, value, said) in [
            ("what", "satellite", "refused what=satellite: "),
            ("address", "somewhere", "refused address=somewhere: "),
        ] {
            let args = Args::of(&[(key, Value::Text(value.into()))]);
            let refused = ask_of(&args).err().expect("no such value");
            assert!(refused.starts_with(said), "{refused}");
        }
    }

    /// The role ends by saying how many it heard, after the loss of its link where there was one,
    /// and says why alone where it could not ask at all.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn the_role_ends_with_what_became_of_its_survey() {
        let ended = |surveyed| {
            let group = "224.0.0.224:7446".parse().expect("a socket");
            closing(group, surveyed, 2)
        };
        assert_eq!(ended(Ok(Surveyed::Closed)), ["done hellos=2"]);
        assert_eq!(
            ended(Ok(Surveyed::Lost("OsError(0)".into()))),
            ["lost the scouting link: OsError(0)", "done hellos=2"]
        );
        assert_eq!(
            ended(Err("no socket".into())),
            ["refused group=224.0.0.224:7446: no socket"]
        );
    }

    /// The echoed list is in a fixed order whatever order the document wrote.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn the_started_list_is_in_a_fixed_order() {
        assert_eq!(what_list(0b011), "router,peer");
        assert_eq!(what_list(0b111), "router,peer,client");
        assert_eq!(what_list(0b100), "client");
        assert_eq!(
            what_mask("client,router").map(what_list),
            Ok("router,client".to_string())
        );
    }
}
