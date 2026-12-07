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
//! Lines: `started what=<list> group=<ip>:<port>` (`[<ipv6>]:<port>` for an IPv6
//! group), then one `hello zid=<hex> whatami=<role> locators=<a;b>` per Hello
//! (`none` when the node advertised no locator) and `done hellos=<n>` once the
//! window ends.

#[cfg(feature = "scouting-active")]
use std::net::{IpAddr, SocketAddr};

use wz::runtime_tokio::config::scout_multicast_socket;

#[cfg(feature = "scouting-active")]
use wz::runtime_tokio::link_interfaces::{
    first_ipv4_of_interface_named, scouting_interface_addresses,
};
#[cfg(feature = "scouting-active")]
use wz::runtime_tokio::runtime_impl::TokioTime;
#[cfg(feature = "scouting-active")]
use wz::runtime_tokio::scouting_fanout::{
    asks_on_the_wildcard, bind_scout_sockets, scout_interface_addresses, ScoutFanOut,
};
#[cfg(feature = "scouting-active")]
use wz::runtime_tokio::scouting_glue::{
    drive_window, HelloList, HelloRecord, ScoutOutcome, ScoutParams, ScoutWindow, ScoutedHello,
};
#[cfg(feature = "scouting-active")]
use wz::runtime_tokio::UdpDriver;

#[cfg(feature = "scouting-active")]
use crate::args::ScoutSocketArgs;
#[cfg(feature = "scouting-active")]
use crate::sessions_driver::Say;
use crate::sessions_driver::{Args, Ctx, KeyDef, KeyKind, Play, RoleDef};

/// How long the window collects Hellos when the document names no `timeout_ms`.
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 3_000;

/// The roles a Scout asks for when the document names no `what`: what a client
/// looks for (zenoh's `scouting/multicast/autoconnect.client`).
#[cfg(feature = "scouting-active")]
const DEFAULT_WHAT: &str = "router,peer";

/// How often the window's new Hellos are looked for while it runs. It also paces
/// the window's own deadline check, so it bounds how late `done` can be.
#[cfg(feature = "scouting-active")]
const TICK_MS: u64 = 50;

/// The roles a Scout can ask for and the bit each takes in its `what` mask
/// (`WhatAmIMatcher`: router 0b001, peer 0b010, client 0b100).
const ROLE_BITS: [(&str, u8); 3] = [("router", 0b001), ("peer", 0b010), ("client", 0b100)];

const WHAT_EXPECTED: &str = "expected a comma-separated list of router, peer or client";

pub(crate) static ROLE: RoleDef = RoleDef::gated(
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
    play,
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

#[cfg(feature = "scouting-active")]
fn play(ctx: Ctx) -> Play {
    Box::pin(run(ctx))
}

#[cfg(not(feature = "scouting-active"))]
fn play(_ctx: Ctx) -> Play {
    Box::pin(async {})
}

/// The addresses a window asks by, each an ask socket pinned to it, and whether it asks on the
/// family wildcard as well. A document that names `interface` asks by each address it names
/// (`lookup` reading a name) and never by the wildcard, as zenoh's scout binds one socket for
/// each interface its config names (`zenoh/src/api/scouting.rs` @
/// `.filter_map(|iface| Runtime::bind_ucast_port(iface, multicast_ttl).ok())`): an unpinned
/// socket leaves by the kernel's choice of interface, where a node heard on the named one alone
/// never hears the Scout. One that names none asks by what `walk` finds, and by the wildcard
/// where the walk could not be made or found nothing and `wildcard_ask`
/// ([`asks_on_the_wildcard`]).
#[cfg(feature = "scouting-active")]
fn asked_by(
    interface: Option<&str>,
    lookup: impl Fn(&str) -> Option<IpAddr>,
    walk: impl FnOnce() -> Option<Vec<IpAddr>>,
    wildcard_ask: bool,
) -> (Vec<IpAddr>, bool) {
    match interface {
        Some(text) => (scouting_interface_addresses(text, lookup), false),
        None => {
            let walked = walk();
            let wildcard = asks_on_the_wildcard(walked.as_deref(), wildcard_ask);
            (walked.unwrap_or_default(), wildcard)
        }
    }
}

/// The sockets of one window: the Scout leaves by every multicast-capable
/// interface, or by each the document names, and each Hello comes back to the
/// socket its Scout left from, as in zenoh (one unicast socket per interface) and
/// in the survey of the C ABI ([`asked_by`]).
///
/// A window left with no ask socket asks on one pinned as the document says. That
/// socket is never the group socket: a Hello is unicast to the asker's source
/// port, and a source port shared with another scouting node on the host (the
/// responder binds the group port too) would hand the Hello to whichever socket
/// the kernel picks. The group socket only listens.
#[cfg(feature = "scouting-active")]
async fn bind_window(group: SocketAddr, socket: &ScoutSocketArgs) -> Result<ScoutFanOut, String> {
    let (group_ip, port) = (group.ip(), group.port());
    // The snapshot of a sessions document's node, which has no `zext` member: every socket of the
    // window is opened under it.
    let policy = crate::args::resolve_policy();
    let (locals, wildcard) = asked_by(
        socket.interface.as_deref(),
        first_ipv4_of_interface_named,
        scout_interface_addresses,
        policy.scout_wildcard_ask(),
    );
    let (mut ask, refused) =
        bind_scout_sockets(group_ip, port, &locals, socket.ttl, &policy, wildcard).await;
    if ask.is_empty() {
        let one = UdpDriver::bind_multicast_tx(group_ip, port, socket.as_socket_config(&policy))
            .await
            .map_err(|e| format!("could not open a scouting socket: {e}"))?;
        ask.push(one);
    }
    let listening =
        UdpDriver::bind_scouting_group(group_ip, port, socket.as_socket_config(&policy))
            .await
            .ok();
    ScoutFanOut::over_optional(listening, ask, refused)
        .map(|(driver, _shape)| driver)
        .ok_or_else(|| "no socket to scout with".to_string())
}

/// One Hello as a line.
#[cfg(feature = "scouting-active")]
fn hello_line(hello: &ScoutedHello) -> String {
    let locators = if hello.locators.is_empty() {
        "none".to_string()
    } else {
        hello.locators.join(";")
    };
    format!(
        "hello zid={} whatami={} locators={locators}",
        wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&hello.zid),
        hello.whatami.map_or("unknown", |w| w.to_str()),
    )
}

/// The record of the role's window: every Hello it takes, each said as the window takes it, so
/// a harness waiting on a line sees each Hello when it came and not at the window's end.
#[cfg(feature = "scouting-active")]
struct Reporting<'s> {
    hellos: HelloList,
    say: &'s Say,
    said: usize,
}

#[cfg(feature = "scouting-active")]
impl HelloRecord for Reporting<'_> {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.hellos.stage(bytes, exit_on_first)
    }

    fn commit(&mut self) {
        self.hellos.commit();
        for hello in self.hellos.hellos().iter().skip(self.said) {
            self.say.line(&hello_line(hello));
            self.said += 1;
        }
    }
}

#[cfg(feature = "scouting-active")]
async fn run(ctx: Ctx) {
    let what = ctx.args().text("what").unwrap_or(DEFAULT_WHAT);
    let mask = match what_mask(what) {
        Ok(mask) => mask,
        Err(why) => {
            ctx.say.line(&format!("refused what={what}: {why}"));
            return;
        }
    };
    // The address was read by the same reader when the document was checked (`check`), so a
    // refusal here is a document that was not checked, and it is said rather than scouted past.
    let address = match ctx
        .args()
        .text("address")
        .map(|a| scout_multicast_socket(Some(a)))
    {
        None => None,
        Some(Ok(group)) => Some(group),
        Some(Err(text)) => {
            ctx.say.line(&format!(
                "refused address={text}: not an <ip>:<port> socket"
            ));
            return;
        }
    };
    let socket = ScoutSocketArgs {
        address,
        interface: ctx.args().text("interface").map(str::to_string),
        ttl: ctx.int("ttl").and_then(|n| u32::try_from(n).ok()),
    };
    let group = socket.socket();
    let mut driver = match bind_window(group, &socket).await {
        Ok(driver) => driver,
        Err(why) => {
            ctx.say.line(&format!("refused group={group}: {why}"));
            return;
        }
    };
    let mut window = ScoutWindow::new(ScoutParams {
        what: mask,
        zid: Some(ctx.session.zid()),
        timeout_ms: ctx.int("timeout_ms").unwrap_or(DEFAULT_TIMEOUT_MS),
        // The survey arm: every node of the window is reported, not the first.
        exit_on_first: false,
    });
    let clock = TokioTime::new();
    ctx.say
        .line(&format!("started what={} group={group}", what_list(mask)));
    let mut record = Reporting {
        hellos: HelloList::new(),
        say: &ctx.say,
        said: 0,
    };
    let outcome = drive_window(&mut driver, &mut window, &mut record, &clock, None, TICK_MS).await;
    if let Some(ScoutOutcome::LinkLost(cause)) = outcome {
        ctx.say.line(&format!("lost the scouting link: {cause:?}"));
    }
    ctx.say.line(&format!("done hellos={}", record.said));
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

    /// A document that names `interface` asks by each address it names, a name read by the
    /// lookup and one that finds nothing left out, and never by the unpinned wildcard, whatever
    /// the walk would find and whatever the wildcard policy says: the Scout leaves by the named
    /// interface, where a node heard on it alone answers. The CONTROL is a document that names
    /// none, which asks by what the walk found, and by the wildcard where the build cannot walk.
    /// Turned red by a named interface read as a walk the build could not make
    /// (`asks_on_the_wildcard(None, _)`), which binds one socket the kernel routes.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn a_named_interface_asks_by_its_addresses_and_never_by_the_wildcard() {
        let lo = IpAddr::from([127, 0, 0, 1]);
        let eth = IpAddr::from([192, 0, 2, 7]);
        let lookup = |name: &str| (name == "eth9").then_some(eth);
        let walk_finds_eth = || Some(vec![eth]);
        for wildcard_ask in [false, true] {
            assert_eq!(
                asked_by(Some("127.0.0.1"), lookup, walk_finds_eth, wildcard_ask),
                (vec![lo], false),
                "an address literal, policy {wildcard_ask}"
            );
            assert_eq!(
                asked_by(Some("127.0.0.1, eth9"), lookup, || None, wildcard_ask),
                (vec![lo, eth], false),
                "a list, a name read by the lookup, policy {wildcard_ask}"
            );
            assert_eq!(
                asked_by(Some("no-such-interface"), lookup, || None, wildcard_ask),
                (Vec::new(), false),
                "a name that finds nothing asks by nothing, policy {wildcard_ask}"
            );
        }
        assert_eq!(
            asked_by(None, lookup, walk_finds_eth, false),
            (vec![eth], false),
            "CONTROL: none named asks by the walk"
        );
        assert_eq!(
            asked_by(None, lookup, || None, false),
            (Vec::new(), true),
            "CONTROL: a build that cannot walk asks by the wildcard"
        );
    }

    /// A Hello says its zid in zenoh's printed form and its locators joined by
    /// `;`, `none` when it advertised none, and `unknown` for a role no bit names.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn a_hello_is_one_line() {
        let hello = ScoutedHello {
            version: 9,
            whatami: None,
            zid: [0x01, 0xdd].into(),
            locators: vec!["tcp/192.0.2.1:7447".into(), "udp/192.0.2.1:7447".into()],
        };
        assert_eq!(
            hello_line(&hello),
            "hello zid=dd01 whatami=unknown locators=tcp/192.0.2.1:7447;udp/192.0.2.1:7447"
        );
        let bare = ScoutedHello {
            locators: Vec::new(),
            ..hello
        };
        assert_eq!(
            hello_line(&bare),
            "hello zid=dd01 whatami=unknown locators=none"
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

    /// Each Hello is said once, when the window takes it, and not when it is only staged.
    /// Turned red by a record that says a Hello twice, or before the window took it.
    #[cfg(feature = "scouting-active")]
    #[test]
    fn each_hello_is_said_once_as_the_window_takes_it() {
        let say = Say {
            name: "a".to_string(),
            word: "scout",
        };
        let mut record = Reporting {
            hellos: HelloList::new(),
            say: &say,
            said: 0,
        };
        // [S_MID_HELLO][version][cbyte: peer, a zid of one byte][zid]
        assert!(record.stage(&[0x02, 0x09, 0x01, 0x11], false));
        record.commit();
        assert_eq!(record.said, 1, "said when it was taken");
        assert!(record.stage(&[0x02, 0x09, 0x01, 0x22], false));
        assert_eq!(record.said, 1, "a staged Hello is not said");
        record.commit();
        assert_eq!(record.said, 2);
    }
}
