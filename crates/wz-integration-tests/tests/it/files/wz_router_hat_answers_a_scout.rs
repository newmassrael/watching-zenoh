// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2089 (open-debt item 222) — a wz `--router-hat` ANSWERS a Scout, and the
//! Hello it answers with says `router`.
//!
//! R311y846 built the responder and wired it into `run_peer` alone. That left
//! the mode a stock zenoh network actually looks for silent: a client's
//! `scouting/multicast/autoconnect` default is `["router"]`
//! (`DEFAULT_CONFIG.json5:172` in the pinned zenoh checkout), so the one role
//! every unconfigured client asks for was the one wz would never answer as. A
//! drop-in replacement that cannot be found in the role it is deployed as is not
//! a replacement.
//!
//! ## What is measured, and by what
//!
//! The scouter here is this test process: an ephemeral UDP socket that **never
//! joins the group**. That is load-bearing twice over. It makes the reply's
//! arrival a UNICAST proof (a Hello addressed to `GROUP:PORT` would not be
//! delivered to a socket with no membership — the argument
//! `scouting_responder_multicast.rs` states for the unit-level leg), and it
//! means nothing but wz's own `send_to(.., peer)` can produce the bytes this
//! test reads.
//!
//! Those bytes are then read by **this tree's dissector**,
//! [`wz_session_core::dissect::dissect_scouting_message`], and the assertion is
//! on the `whatami` field it walks out of the Hello's `cbyte`. Not on a log
//! line: the demo's `SCOUT RESPONDER listening ... as router` banner is what the
//! run-mode INTENDED, and the wire is what it DID. Those are different claims,
//! and R311y471's blind spot was exactly a place where only the first was ever
//! checked.
//!
//! ## Why the peer arm is in the SAME test
//!
//! `WhatAmI::Router`'s wire value is `0b00` (`whatami.rs:55`). An assertion that
//! reads zero out of a byte is the weakest shape an assertion can have — a field
//! that was never written reads zero too. So the control is not optional
//! decoration: the same scouter, the same code path, one node started as
//! `--peer` instead, must answer `0b01`. A responder that hardcoded either value
//! fails one of the two arms, and a `run_router_hat` with the spawn removed
//! fails the router arm while the peer arm stays green — which is the whole
//! point of keeping the two in one test rather than two files.
//!
//! ## R2091 (open-debt item 508) — the two CONFIG-FILE arms
//!
//! R2089 closed the run-mode half: a node TYPED as `--router-hat --scout-listen`
//! answers. What it left open is that no FILE could select that run-mode. An
//! operator replacing a zenohd runs `wz-ap-demo --config their.json5` and
//! nothing else, and `mode: "router"` expanded to `--router` — a different
//! run-mode, which announces `WhatAmI::Peer` (`demo_session_init_params`) and
//! hosts no responder. Measured on this tree before the fix, on a build carrying
//! `router-hat-router` and not `routing-router`: that invocation printed
//! `argv += ["--router", "tcp/127.0.0.1:0"]` and exited 2, while REPORTING
//! `scouting/multicast/listen` as APPLIED.
//!
//! So two more arms, started from ONE stock config file apiece and no other
//! argument. They carry their own control for the same reason the typed pair
//! does: the config-router's `0b00` is read beside a config-peer's `0b01`, so an
//! expansion that mapped every `mode` onto one run-mode fails one of them.
//!
//! Each node owns a DISTINCT group AND port. Distinct PORTS specifically,
//! because Linux `IP_MULTICAST_ALL` delivers to a wildcard-bound socket by port
//! regardless of which group the datagram carried (open-debt item 225 is the
//! probe that got this wrong once): two responders sharing a port would each
//! answer the other's Scout and neither arm would be measuring its own node.
//!
//! Opt-in (`#[ignore]`, run-ci Layer M): it spawns the demo binary and drives a
//! real multicast group, which is the pair Layer M owns. Needs the demo built
//! with `router-hat-router` + `scouting-responder` + `routing-peer` +
//! `zenoh-config` (that lane builds it).

use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_codecs::scout::Scout;
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, per_process_zid_hex, wait_for_capture_alive,
    wz_ap_demo_binary_with, ChildGuard,
};
use wz_session_core::dissect::{dissect_scouting_message, Field, FieldValue};

/// The `wz-ap-demo` features this file's node needs, the form of its test fixture it asks for.
const DEMO_FEATURES: &[&str] = &[
    "router-hat-router",
    "routing-peer",
    "scouting-responder",
    "zenoh-config",
];

/// Roles, API form — the bitmask a Scout's `what` carries
/// (`zenoh-codec` `scouting/scout.rs`).
const WHAT_ROUTER: u8 = 0b001;
const WHAT_PEER: u8 = 0b010;

const RESPONDER_NEEDLE: &str = "SCOUT RESPONDER listening on ";
const ADVERTISED_NEEDLE: &str = "ADVERTISED SELF LOCATOR ";

/// How one arm's node is told what to be — the whole independent variable.
///
/// R2091 (open-debt item 508) — a second spelling, because the two are DIFFERENT
/// claims. `Typed` is an operator who already knows wz's flags; `ConfigFile` is
/// one who has a zenoh deployment and a file, which is the population a
/// replacement is for. R2089 proved the first and left the second failing.
enum Start {
    /// The run-mode flag, with the scouting socket typed beside it.
    Typed(&'static str),
    /// ONE stock zenoh config file, `mode: "<this>"`, and no other argument.
    ConfigFile(&'static str),
    /// The one-shot `--connect` CLIENT, dialling this endpoint (an
    /// acceptor the test starts) with `--scout-listen` beside it. The genuine
    /// client answers Scout by default (`scouting/multicast/listen`), as role
    /// `client`, and with no locator because it listens on nothing.
    Client(&'static str),
    /// A `--sessions` document of one unicast session of this role (`client` or
    /// `peer`) carrying `scouting: { multicast: { listen: true, address } }`, and no
    /// other argument. The consumer's own route to a node that answers Scouts: a
    /// peer listens and advertises what it bound, a client dials the second
    /// acceptor (`SESSIONS_CLIENT_ACCEPTOR`) and advertises nothing.
    Sessions(&'static str),
    /// ONE stock zenoh CLIENT config file (`mode: "client"`, a connect list,
    /// `scouting/multicast/listen: true`) and no other argument: the document a
    /// stock client answers Scouts from, which a drop-in is handed as it is.
    ConfigClient,
}

/// The acceptor the config client arm dials.
const CONFIG_CLIENT_ACCEPTOR: &str = "tcp/127.0.0.1:17462";

/// The acceptor the sessions client arm dials: the first acceptor serves one
/// session, which the `--connect` client arm has by then used.
const SESSIONS_CLIENT_ACCEPTOR: &str = "tcp/127.0.0.1:17461";
/// What a `--sessions` node says once its responder is up. The sessions mode starts
/// no logger, so the line is its own (`SCOUT RESPONDER answering as <role>
/// advertising [<locators>]`) and not the log line the other run modes print.
const SESSIONS_BANNER: &str = "SCOUT RESPONDER answering as ";

/// What an asker names in a Scout's `what`: the client role has its own bit, and a
/// responder answers only a Scout that names the role it runs as
/// (`ScoutingResponder`'s gate), so the client arm cannot be asked with the
/// router/peer mask the other arms use.
const WHAT_CLIENT: u8 = 0b100;

/// The acceptor the client arm dials.
const CLIENT_ARM_ACCEPTOR: &str = "tcp/127.0.0.1:17460";
/// The keyexpr both ends of the client arm subscribe to, which is only the role
/// the demo insists each run has.
const CLIENT_ARM_KEY: &str = "wz/scout/client-arm";

/// One node under test: how it is started, where it answers, and what the wire
/// must say about it.
struct Arm {
    start: Start,
    /// What the failure messages call this arm.
    name: &'static str,
    group: Ipv4Addr,
    port: u16,
    zid_prefix: &'static str,
    /// The `whatami` the Hello must carry — the 2-bit HANDSHAKE form, which is
    /// what `walk_hello` reads out of `cbyte & 0x03`.
    expect_whatami: WhatAmI,
}

impl Arm {
    /// The roles this arm's Scout asks for.
    fn what(&self) -> u8 {
        match self.start {
            Start::Client(_) | Start::Sessions("client") | Start::ConfigClient => WHAT_CLIENT,
            _ => WHAT_ROUTER | WHAT_PEER,
        }
    }

    /// Whether the node has an address to advertise. A client does not: it
    /// listens on nothing, so its Hello carries no locator and it logs no
    /// advertised self locator.
    fn dialable(&self) -> bool {
        !matches!(
            self.start,
            Start::Client(_) | Start::Sessions("client") | Start::ConfigClient
        )
    }

    /// The text the node's output carries once it has chosen what to advertise.
    fn advertised_needle(&self) -> &'static str {
        match self.start {
            Start::Sessions(_) => SESSIONS_BANNER,
            _ => ADVERTISED_NEEDLE,
        }
    }

    /// The text the node's output carries once its responder is up.
    fn responder_needle(&self) -> &'static str {
        match self.start {
            Start::Sessions(_) => SESSIONS_BANNER,
            _ => RESPONDER_NEEDLE,
        }
    }

    /// The locator out of the line that follows `advertised_needle`. A sessions
    /// banner lists its locators in brackets and this arm holds one.
    fn advertised_locator(&self, line: &str) -> String {
        match self.start {
            Start::Sessions(_) => line.split('"').nth(1).unwrap_or_default().to_string(),
            _ => line.to_string(),
        }
    }

    /// The argv this arm starts the demo with, and the file it had to write to
    /// mean it.
    ///
    /// The config arms name the SAME group, port and zid the typed arms pass on
    /// the command line, through the upstream keys that carry them
    /// (`scouting/multicast/{listen,address}` and `id`). That is deliberate: a
    /// fixture that reached the socket some other way would prove the node
    /// answers and not that the FILE is what put it on that group.
    fn argv(&self, zid_hex: &str, dir: &std::path::Path) -> Vec<String> {
        match self.start {
            Start::ConfigClient => {
                let path = dir.join(format!("{}.json5", self.zid_prefix));
                std::fs::write(
                    &path,
                    format!(
                        r#"{{
  mode: "client",
  id: "{zid_hex}",
  connect: {{ endpoints: ["{CONFIG_CLIENT_ACCEPTOR}"] }},
  scouting: {{ multicast: {{ enabled: true, listen: true,
                           address: "{}:{}" }} }},
}}
"#,
                        self.group, self.port
                    ),
                )
                .unwrap_or_else(|e| panic!("{}: staging the config file: {e}", self.name));
                vec![String::from("--config"), path.display().to_string()]
            }
            Start::Sessions(mode) => {
                let path = dir.join(format!("{}.json5", self.zid_prefix));
                let link = if mode == "client" {
                    format!(r#"connect: {{ endpoints: ["{SESSIONS_CLIENT_ACCEPTOR}"] }}"#)
                } else {
                    String::from(r#"listen: { endpoints: ["tcp/127.0.0.1:0"] }"#)
                };
                std::fs::write(
                    &path,
                    format!(
                        r#"{{ sessions: [
  {{ name: "found", mode: "{mode}", transport: "unicast", zid: "{zid_hex}",
    {link},
    scouting: {{ multicast: {{ listen: true, address: "{}:{}" }} }} }},
] }}
"#,
                        self.group, self.port
                    ),
                )
                .unwrap_or_else(|e| panic!("{}: staging the sessions document: {e}", self.name));
                vec![String::from("--sessions"), path.display().to_string()]
            }
            Start::Client(acceptor) => [
                "--connect",
                acceptor,
                // The demo refuses a run with no role to play; a subscription is
                // the quietest one.
                "--key",
                CLIENT_ARM_KEY,
                "--scout-listen",
                "--scout-addr",
                &format!("{}:{}", self.group, self.port),
                "--zid",
                zid_hex,
            ]
            .iter()
            .map(|s| String::from(*s))
            .collect(),
            Start::Typed(flag) => [
                flag,
                "tcp/127.0.0.1:0",
                "--scout-listen",
                // The group is MOVED off zenoh's default on purpose. Two nodes
                // in one test cannot share the default socket, and a run of this
                // test must not answer the Scouts of a zenohd another lane is
                // driving on `224.0.0.224:7446`.
                "--scout-addr",
                &format!("{}:{}", self.group, self.port),
                // PER-PROCESS: a fixed zid shared with a leftover or a
                // concurrent copy of this test would let the wrong node's Hello
                // satisfy the zid assertion below.
                "--zid",
                zid_hex,
            ]
            .iter()
            .map(|s| String::from(*s))
            .collect(),
            Start::ConfigFile(mode) => {
                let path = dir.join(format!("{}.json5", self.zid_prefix));
                std::fs::write(
                    &path,
                    format!(
                        r#"{{
  // The two config arms differ in exactly this word, which is what makes each
  // one the other's control.
  //
  // R2091b (open-debt item 511) — and there is no `connect` list any more. It
  // was here because a lone `mode: "peer"` with only a listen endpoint used to
  // select the one-shot acceptor, which answers no Scouts; that was the defect
  // item 511 records, and closing it makes the peer arm below a WITNESS for it
  // rather than a workaround around it. The two documents are now identical
  // apart from the role, which is the strongest shape this pair can have.
  mode: "{mode}",
  id: "{zid_hex}",
  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
  scouting: {{ multicast: {{ enabled: true, listen: true,
                           address: "{}:{}" }} }},
}}
"#,
                        self.group, self.port
                    ),
                )
                .unwrap_or_else(|e| panic!("{}: staging the config file: {e}", self.name));
                vec![String::from("--config"), path.display().to_string()]
            }
        }
    }
}

/// What one arm's node actually DID: the bytes it answered with, plus the two
/// strings it said about itself on the way there.
///
/// The three travel together because the assertions cross-check them against
/// each other rather than reading each alone — the Hello has to carry the
/// locator this node's own advertise seam chose (`advertised`), and `banner` is
/// what the run-mode INTENDED, quoted back in the failure when the wire
/// disagrees with it. That pairing is the R311y471 shape this file exists to
/// catch, so it is a record with named fields and not a tuple.
struct Answer {
    hello: Vec<u8>,
    advertised: String,
    banner: String,
}

/// One arm's outcome: what it answered, or a DIAGNOSIS naming what it did
/// instead.
///
/// Named because it is collected for EVERY arm before any assertion runs (see
/// the loop below), so the type is written once at the collection site and once
/// at the reading site and the two must not drift.
type Verdict = Result<Answer, String>;

/// A Scout datagram in the shape both wz's own `scout_emit` and zenoh's
/// `Runtime::scout` put on the group: MID header, version, flags, no zid.
///
/// No zid because that is upstream's own shape (`orchestrator.rs` sends
/// `zid: None`), so this asker is indistinguishable from a stock one and the
/// responder's self-echo gate is not accidentally what is under test.
fn scout_datagram(what: u8) -> Vec<u8> {
    let mut scout = Scout::new();
    scout.version = 0x09;
    scout.set_what(what);
    let mut wire = vec![wire_const::S_MID_SCOUT];
    wire.extend_from_slice(&scout.encode_to_vec());
    wire
}

/// R2219 — the zid a datagram carries, hex, or `None` when it is not a Hello
/// this tree can read.
///
/// The same walk the assertions below use, so the datagram a run ACCEPTS and the
/// datagram it JUDGES are identified by one reader. A pre-filter with a reader
/// of its own would be a second opinion about what "this node's Hello" means.
fn hello_zid_hex(datagram: &[u8]) -> Option<String> {
    let walked = dissect_scouting_message(datagram, 0).ok()??;
    if walked.name != "Hello" {
        return None;
    }
    // Rendered as zenoh prints a `ZenohId`, which is the form `--zid`
    // and the config `id` are now read in. A per-byte hex of the wire bytes is
    // the reverse of that.
    // The tree types a `zid` as `Zid` now, so this reads the raw wire
    // bytes off that variant and renders them itself, with the same function the
    // document's `value` uses.
    match walked.find("zid").map(|f| &f.value) {
        Some(FieldValue::Zid(b)) => Some(wz_session_core::zid_hex::zid_to_zenoh_hex(b)),
        _ => None,
    }
}

/// Read one named field's `Bits` value out of a walked tree.
fn bits(field: &Field, name: &str) -> Option<u64> {
    match field.find(name).map(|f| &f.value) {
        Some(FieldValue::Bits(v)) => Some(*v),
        _ => None,
    }
}

/// Scout the group and return the first datagram that comes back, or a
/// DIAGNOSIS.
///
/// Re-scouts on each attempt because a lost datagram is a normal event on a
/// multicast group and nothing retransmits it — upstream's own scouter re-emits
/// on a backoff for the same reason. The child's liveness is checked on every
/// turn and its captured stderr is carried into the error, so a node that died
/// at startup reports as a corpse with its own message rather than as a
/// deadline: this tree asserted a wrong single cause ("never dialled") one round
/// ago by discarding exactly this.
fn scout_and_read_hello(
    scouter: &UdpSocket,
    arm: &Arm,
    zid_hex: &str,
    child: &mut Child,
    capture: &mut std::fs::File,
) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let datagram = scout_datagram(arm.what());
    let mut buf = vec![0u8; 2048];
    loop {
        // R2219 — BOTH exits are checked at the TOP, and moving them here is a
        // BUG FIX rather than a tidy-up. They used to sit after the `match`,
        // which the "not ours" arm below reaches by `continue` — so a datagram
        // that kept arriving and kept being skipped span this loop forever, past
        // the deadline and past a node that had died. That path was unreachable
        // while the skip condition could never be true, and the moment this
        // round made it reachable the loop hung instead of failing. A budget a
        // `continue` can step over is not a budget.
        //
        // The first iteration still runs: `deadline` is 15s away, and the child
        // was alive a moment ago at the banner wait.
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "the {} node exited before answering (status: {status})\n\
                 --- captured output ---\n{}",
                arm.name,
                wz_integration_tests::common::read_captured(capture)
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "no Hello from the {} node on {}:{} within the budget (process \
                 still alive)\n--- captured output ---\n{}",
                arm.name,
                arm.group,
                arm.port,
                wz_integration_tests::common::read_captured(capture)
            ));
        }
        scouter
            .send_to(&datagram, (arm.group, arm.port))
            .map_err(|e| format!("could not scout {}:{}: {e}", arm.group, arm.port))?;
        match scouter.recv_from(&mut buf) {
            Ok((n, _from)) => {
                let answer = buf[..n].to_vec();
                if hello_zid_hex(&answer).as_deref() != Some(zid_hex) {
                    // Not ours: another responder on this host answered a Scout
                    // we did not ask it. Skipped rather than accepted — a stray
                    // Hello standing in for the node under test is the failure
                    // shape this file's socket discipline exists to prevent.
                    //
                    // R2219 — this used to read `from.port() != arm.port`, i.e.
                    // "it came from the group socket". That stopped being true
                    // of a correct responder in this round: the Hello now leaves
                    // an ELECTED unicast socket on an ephemeral port
                    // (`get_best_match`, zenoh `orchestrator.rs:1113-1134`),
                    // which is what upstream has always done — `bind_ucast_port`
                    // binds port 0 (`:719`). So the source port identified the
                    // OLD divergence rather than this node, and the per-process
                    // zid this arm already pins is the discriminator that
                    // survives the fix AND is stronger: it names the PROCESS,
                    // not the socket — the whole per-process zid, so a
                    // concurrent copy of this test is refused too, which the
                    // port never could.
                    continue;
                }
                return Ok(answer);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("recv_from on the scouter failed: {e}")),
        }
    }
}

// Deliberately NOT a cross-impl claim: both the scouter and the answerer are
// this tree's code, so what this measures is that wz's ROUTER run-mode puts a
// role on the wire — not that a foreign stack agrees about it. The foreign half
// of the responder subsystem is `zenohd_scouts_wz_interop.rs`, which drives the
// PEER mode and is where a zenohd's own reading of a wz Hello is witnessed.
//
// So this file carries NO cross-impl claim marker, and its absence is the
// gate's own rule rather than an omission: invariant A4-3 refuses a foreign
// claim — the `none -- <reason>` spelling included — from a file that spawns
// and links no foreign implementation. Measured, not assumed: both spellings
// were tried this round and both were refused, in that order.
#[test]
#[ignore = "binary-dep e2e: needs \
            wz-ap-demo[+router-hat-router,scouting-responder,routing-peer,zenoh-config] \
            and a multicast route; runs via --ignored"]
fn a_wz_router_hat_answers_a_scout_with_a_hello_that_says_router() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_wz_router_hat_answers_a_scout_with_a_hello_that_says_router),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let demo = wz_ap_demo_binary_with(DEMO_FEATURES);
    // A demo built before this round has no `--scout-listen` on `--router-hat`
    // at all, so a stale binary does not weaken this proof — it reproduces the
    // exact red the test is written to detect, and sends the diagnosis hunting
    // in the responder for a defect that is in the build.
    assert_demo_binary_newer_than_sources(&demo);

    let staging = tempfile::tempdir().expect("a directory for the config arms' files");

    let arms = [
        Arm {
            start: Start::Typed("--router-hat"),
            name: "--router-hat",
            group: Ipv4Addr::new(224, 0, 0, 231),
            port: 17452,
            zid_prefix: "7201",
            expect_whatami: WhatAmI::Router,
        },
        // THE CONTROL. Same binary, same flag, same scouter, same socket
        // discipline; one word of argv different. See the module doc: without
        // it the router assertion is reading a zero.
        Arm {
            start: Start::Typed("--peer"),
            name: "--peer",
            group: Ipv4Addr::new(224, 0, 0, 232),
            port: 17453,
            zid_prefix: "7202",
            expect_whatami: WhatAmI::Peer,
        },
        // R2091 (open-debt item 508) — THE DROP-IN. One stock zenoh router
        // config and no other argument. This is the invocation an operator
        // performs, and before this round it selected `--router`: a run-mode
        // that announces the PEER role and hosts no responder.
        Arm {
            start: Start::ConfigFile("router"),
            name: "--config <mode: router>",
            group: Ipv4Addr::new(224, 0, 0, 233),
            port: 17454,
            zid_prefix: "7203",
            expect_whatami: WhatAmI::Router,
        },
        // Its control, by the same argument the typed pair makes: the config
        // path must not have been taught to answer `router` for everything.
        //
        // R2091b (open-debt item 511) — and this arm now carries a claim of its
        // own, because its document is a listen-only peer: that shape used to
        // select the one-shot acceptor and answer nothing at all, so a green
        // here is "a stock peer file is findable" and not only "the router arm
        // is not reading a constant".
        Arm {
            start: Start::ConfigFile("peer"),
            name: "--config <mode: peer>",
            group: Ipv4Addr::new(224, 0, 0, 234),
            port: 17455,
            zid_prefix: "7204",
            expect_whatami: WhatAmI::Peer,
        },
        // THE CLIENT. A `--connect` client with `--scout-listen`
        // answers a Scout that asks for clients, and the Hello says `client`.
        // Before this the client role had no responder at all, so a lab that
        // wrote `scouting/multicast/listen: true` on a client document got a
        // node nothing could find. Its control is the three arms above: the
        // same scouter, a different role word on the wire.
        Arm {
            start: Start::Client(CLIENT_ARM_ACCEPTOR),
            name: "--connect --scout-listen",
            group: Ipv4Addr::new(224, 0, 0, 235),
            port: 17456,
            zid_prefix: "7205",
            expect_whatami: WhatAmI::Client,
        },
        // THE DOCUMENT. The same two roles started from a `--sessions` document
        // whose session carries `scouting.multicast.listen`, which is how a
        // harness launches a bundle of peers. The document key is the only thing
        // that puts these nodes on the group, so a green here is "the key does
        // what zenoh's key does" and not only "the flag does".
        Arm {
            start: Start::Sessions("peer"),
            name: "--sessions <peer, scouting.multicast.listen>",
            group: Ipv4Addr::new(224, 0, 0, 236),
            port: 17457,
            zid_prefix: "7206",
            expect_whatami: WhatAmI::Peer,
        },
        Arm {
            start: Start::Sessions("client"),
            name: "--sessions <client, scouting.multicast.listen>",
            group: Ipv4Addr::new(224, 0, 0, 237),
            port: 17458,
            zid_prefix: "7207",
            expect_whatami: WhatAmI::Client,
        },
        // THE CLIENT FILE. The document a stock client answers Scouts from, with
        // no flag beside it: its `listen: true` must reach `--scout-listen`, or the
        // node comes up deaf to the network it replaces a member of.
        Arm {
            start: Start::ConfigClient,
            name: "--config <mode: client>",
            group: Ipv4Addr::new(224, 0, 0, 238),
            port: 17459,
            zid_prefix: "7208",
            expect_whatami: WhatAmI::Client,
        },
    ];

    // The config client arm's acceptor, for the reason the first one is held.
    let _config_acceptor = ChildGuard::wrap(
        "config client-arm acceptor",
        Command::new(&demo)
            .args(["--listen", CONFIG_CLIENT_ACCEPTOR, "--key", CLIENT_ARM_KEY])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("spawn the config client arm's acceptor: {e}")),
    );

    // The sessions client arm's acceptor, for the reason the first one is held.
    let _sessions_acceptor = ChildGuard::wrap(
        "sessions client-arm acceptor",
        Command::new(&demo)
            .args([
                "--listen",
                SESSIONS_CLIENT_ACCEPTOR,
                "--key",
                CLIENT_ARM_KEY,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("spawn the sessions client arm's acceptor: {e}")),
    );

    // The client arm needs something to dial: a plain wz acceptor, started once
    // and held for the whole test. It needs none of the scouting features.
    let _acceptor = ChildGuard::wrap(
        "client-arm acceptor",
        Command::new(&demo)
            .args(["--listen", CLIENT_ARM_ACCEPTOR, "--key", CLIENT_ARM_KEY])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("spawn the client arm's acceptor: {e}")),
    );

    let scouter = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .expect("bind an ephemeral scouter that never joins the group");
    scouter
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("a read timeout is what makes the liveness check reachable");

    // Every arm's verdict is collected BEFORE any assertion, so one arm's
    // failure still reports what the other did — "the router is silent" and
    // "nothing on this host can answer a Scout" are different diagnoses and the
    // second is not worth a round of hunting.
    let mut verdicts: Vec<(&Arm, Verdict)> = Vec::new();
    for arm in &arms {
        let zid_hex = per_process_zid_hex(arm.zid_prefix, 4);
        let capture = tempfile::tempfile().expect("tempfile for the node's stderr");
        let writer = capture.try_clone().expect("dup the stderr handle");
        let mut capture = capture;
        let args = arm.argv(&zid_hex, staging.path());
        let mut node = ChildGuard::wrap(
            arm.name,
            Command::new(&demo)
                .args(&args)
                .env("RUST_LOG", "info")
                .stdout(Stdio::null())
                .stderr(Stdio::from(writer))
                .spawn()
                .unwrap_or_else(|e| panic!("spawn {} {args:?}: {e}", demo.display())),
        );

        // Readiness in the order the node reaches it: the advertise decision
        // first (the locator the Hello will carry), then the group join. Both
        // through the liveness-aware wait, so a node that aborts on its argv is
        // reported as a corpse with its own message instead of costing the full
        // budget and then being guessed about.
        let advertised = if arm.dialable() {
            wait_for_capture_alive(
                node.child_mut(),
                &mut capture,
                Duration::from_secs(15),
                "the advertised self locator",
                |captured| {
                    captured
                        .split_once(arm.advertised_needle())
                        .map(|(_, rest)| {
                            arm.advertised_locator(rest.lines().next().unwrap_or("").trim())
                        })
                        .filter(|s| !s.is_empty())
                },
            )
        } else {
            // A client advertises nothing, so there is no locator line to wait
            // for; the banner below is its readiness.
            Ok(String::new())
        };
        let banner = advertised.as_ref().ok().and_then(|_| {
            wait_for_capture_alive(
                node.child_mut(),
                &mut capture,
                Duration::from_secs(15),
                "the scout responder banner",
                |captured| {
                    captured
                        .split_once(arm.responder_needle())
                        .map(|(_, rest)| rest.lines().next().unwrap_or("").trim().to_string())
                        .filter(|s| !s.is_empty())
                },
            )
            .ok()
        });

        let verdict: Verdict = match (advertised, banner) {
            (Ok(advertised), Some(banner)) => {
                scout_and_read_hello(&scouter, arm, &zid_hex, node.child_mut(), &mut capture).map(
                    |hello| Answer {
                        hello,
                        advertised,
                        banner,
                    },
                )
            }
            (Ok(_), None) => Err(format!(
                "the {} node advertised a locator but never joined the scouting \
                 group; without the join there is no responder and the run below \
                 would be measuring nothing\n--- captured output ---\n{}",
                arm.name,
                wz_integration_tests::common::read_captured(&mut capture)
            )),
            (Err(e), _) => Err(e),
        };
        let _ = node.child_mut().kill();
        let _ = node.child_mut().wait();
        verdicts.push((arm, verdict));
    }

    for (arm, verdict) in &verdicts {
        let Answer {
            hello,
            advertised,
            banner,
        } = match verdict {
            Ok(v) => v,
            Err(e) => panic!("{} arm: {e}", arm.name),
        };

        // THIS TREE'S DISSECT reads the answer. `dissect_scouting_message` is a
        // separate entry point from the transport walk because the MID spaces
        // collide (`0x01` is `Scout` here and `Init` there), so feeding a Hello
        // to the transport dispatcher decodes the WRONG message rather than
        // failing — the confident-wrong-answer this call avoids by construction.
        let walked = dissect_scouting_message(hello, 0)
            .unwrap_or_else(|e| {
                panic!(
                    "{} arm: wz answered {} bytes this tree cannot dissect: {e:?}",
                    arm.name,
                    hello.len()
                )
            })
            .unwrap_or_else(|| {
                panic!(
                    "{} arm: the answer's first byte is not a scouting MID, so it \
                     is not a Hello at all: {:02x?}",
                    arm.name, hello
                )
            });
        assert_eq!(
            walked.name, "Hello",
            "{} arm: a Scout must be answered with a Hello, got {}",
            arm.name, walked.name
        );

        // THE CLAIM. The role is read off the wire, not off the banner.
        assert_eq!(
            bits(&walked, "whatami"),
            Some(u64::from(arm.expect_whatami.to_wire())),
            "{} arm: the Hello must carry this node's own role. The banner said \
             {banner:?} and the wire said otherwise, which is the R311y471 shape: \
             an advertise decision that agrees with itself and not with the wire",
            arm.name,
        );

        // The answer came from the node this arm STARTED, not from a stray
        // responder that happens to share the group. Read by value against the
        // zid this arm pinned.
        let zid = match walked.find("zid").map(|f| &f.value) {
            Some(FieldValue::Zid(b)) => b.clone(),
            other => panic!(
                "{} arm: a Hello always carries a zid; got {other:?}",
                arm.name
            ),
        };
        // Zenoh's rendering, the form the arm's zid was written in.
        let zid_hex = wz_session_core::zid_hex::zid_to_zenoh_hex(&zid);
        assert!(
            zid_hex.starts_with(arm.zid_prefix),
            "{} arm: the Hello came from zid {zid_hex}, which is not the node this \
             arm started (prefix {})",
            arm.name,
            arm.zid_prefix
        );

        // And it is DIALABLE: the locator on the wire is the one the node's own
        // advertise seam chose, not one composed for it. That is what makes the
        // discovery useful rather than merely observable.
        //
        // Except the client, which listens on nothing: genuine
        // `get_hello_locators` is empty for it, so the Hello must carry NO
        // locator, and one that did would advertise an address nothing serves.
        if !arm.dialable() {
            assert!(
                walked.find("locator").is_none(),
                "{} arm: a client listens on nothing, so its Hello must carry no \
                 locator; got {:?}",
                arm.name,
                walked.find("locator").map(|f| &f.value)
            );
            continue;
        }
        let locator = match walked.find("locator").map(|f| &f.value) {
            Some(FieldValue::Text(t)) => t.clone(),
            other => panic!(
                "{} arm: the Hello carries no locator, so a node that discovers \
                 this one still cannot reach it; got {other:?}",
                arm.name
            ),
        };
        assert_eq!(
            &locator, advertised,
            "{} arm: the Hello must advertise the string wz itself chose",
            arm.name
        );
        assert!(
            locator.starts_with("tcp/127.0.0.1:"),
            "{} arm: expected an ephemeral tcp advertise, got {locator:?}",
            arm.name
        );
    }
}
