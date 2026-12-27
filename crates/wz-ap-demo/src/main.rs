// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz-ap-demo — AP MVP demo binary entry point.
//
// R121b: functional round. Wires the session FSM + DECLARE
// subscriber + msg_put inbound dispatch end-to-end against an
// external zenoh-pico peer over real TCP.
//
// R121e (this round): bidirectional pubsub. Adds publisher-side
// emission so the binary can drive zenoh-pico's `z_sub` (in
// addition to the R121b/c/d subscriber-side reception that
// already round-trips against `z_put`). The publisher path
// composes the existing wz-codecs `Push` + `Frame` envelopes via
// `wz::runtime_tokio::session_glue::{build_push_literal,
// encode_frame_with_push}` and dispatches through the same
// `TcpWriteDriver` mpsc channel that the FSM script-actions
// use for the handshake outbound — no nested `block_on` (R121d
// constraint preserved).
//
// CLI shape (R121b base, R121e --publish/--value, R121f --connect):
//
//   wz-ap-demo (--listen <addr> | --connect <addr>)
//              [--key <keyexpr>]
//              [--publish <keyexpr> --value <text>]
//
//   --listen   server-side TCP bind address (acceptor mode;
//              e.g. 127.0.0.1:7447). Binds + accepts one peer,
//              then drives the session FSM with `InboundStart`.
//   --connect  remote peer locator (initiator mode). A bare
//              HOST:PORT (e.g. 127.0.0.1:7447) dials TCP; a
//              scheme'd tcp/HOST:PORT or ws/HOST:PORT dials that
//              transport (ws/ needs the `ws` build feature). Then
//              drives the session FSM with `OutboundStart` +
//              `LinkOpened` so wz emits the first `InitSyn` and
//              walks the 4-way handshake from the dialing side.
//              Exactly one of --listen / --connect is required;
//              the two modes are mutually exclusive (a single
//              demo invocation acts as either acceptor OR
//              initiator, never both).
//   --key      DECLARE subscriber keyexpr (e.g. demo/example).
//              Each Push whose keyexpr matches this pattern fires
//              the demo callback (prints to stderr).
//              Optional — when omitted, no subscriber callback is
//              registered and inbound Pushes are silently dropped.
//   --publish  Publisher keyexpr literal (e.g. demo/test).
//              When present, the demo spawns a publisher task that
//              waits for the session FSM to reach Established
//              (role-agnostic `record_established_at` counter,
//              fires on both acceptor and initiator sides), then
//              emits N copies of the Push at a fixed cadence so a
//              z_sub peer can observe one (z_sub uses
//              `while(1) sleep(1)` so any single copy is enough;
//              the multi-copy emission absorbs tail-latency /
//              declare-subscriber timing variance).
//              Requires --value.
//   --value    Publisher payload text. Required when --publish is
//              present; ignored otherwise.
//
// At least one of {--key, --publish} must be supplied — running
// the demo with neither makes the session FSM advance but
// generates no observable AP-layer behaviour.
//
// Bidirectional TCP wiring (the architecturally non-trivial bit):
//
//   `drive_session_until_terminal` borrows the inbound driver as
//   `&mut LinkDriver` while `SessionLinkActions` holds the outbound
//   driver as `Arc<dyn BoxedLinkDriver>`. A single TcpStream cannot
//   satisfy both shapes simultaneously, so the connection is split
//   into owned read + write halves (Tokio's `TcpStream::into_split`)
//   threaded as two cooperating drivers — a `TcpReadDriver`
//   (`LinkDriver`; codec-decodes one Zenoh stream envelope per
//   `poll_event`) and a `TcpWriteDriver` (`BoxedLinkDriver`;
//   `send_blocking` is a non-blocking enqueue onto an mpsc channel
//   drained by a dedicated writer task that frames each payload via
//   the `StreamEnvelope` codec). The channel decouples the sync
//   script-action / async-runtime boundary so no nested
//   `Handle::block_on` is needed (the reentrancy panic the R121d
//   constraint guards against).
//
//   R311ev — this split pipeline lives in the library as
//   `wz::runtime_tokio::link_pipeline::wire_tcp_stream` (lifted from
//   the demo's former local `link_driver` module at R311et). The demo
//   consumes it directly; see that module's doc for the full
//   read/write-split rationale.

#[cfg(test)]
use wz_test_panics as _;

use std::env;
use std::process::ExitCode;

use wz::runtime_tokio::keyexpr_canon::validate_keyexpr;

// Every module of the binary reads the AP runtime a preset brings, so a build of its other
// features alone stops at an unresolved import that names no preset.
#[cfg(not(any(feature = "preset-ap-client", feature = "preset-ap-full")))]
compile_error!(
    "wz-ap-demo: the demo runs an AP preset's sessions: name `preset-ap-client` (the default) or \
     `preset-ap-full`"
);

mod advanced_lines;
mod args;
#[cfg(feature = "engine-coop")]
mod coop_demo;
#[cfg(feature = "engine-coop")]
mod coop_mesh;
#[cfg(feature = "engine-coop")]
mod coop_storage_host;
mod flags;
mod group_join;
mod runner;
mod sessions;
mod sessions_access;
#[cfg(feature = "engine-coop")]
mod sessions_coop;
mod sessions_driver;
mod sessions_facilities;
mod sessions_run;
mod sessions_scouting;
mod shutdown;
mod stop_event;
mod surface;
mod tasks;
mod teardown;
mod usage;

use crate::args::{
    parse_pair, parse_pairs, AdvancedPublishSpec, DeclareEmitSpec, LivelinessGetSpec,
    PublisherSpec, PushOperation, QueryEmitSpec, QueryRoleSpec, QueryableReply, QueryableSpec,
    RemoteLogSpec, ReplyConsumerSpec, Role, DEFAULT_SCOUT_BUDGET_MS,
};
use crate::runner::run_demo;
use crate::usage::{print_usage, ABOUT};

/// The stack, in bytes, of the thread the demo does its work on.
///
/// A process's FIRST thread has a stack the host chose, not the demo: 8 MiB on
/// Linux and macOS, 1 MiB on Windows. `--peer` polls the whole mesh future on that
/// thread through `Runtime::block_on`, and an unoptimised build gives that future
/// frames of tens of KiB each (measured on Linux, debug: `main` 69 KB, a face
/// driver's constructor 57 KB, the peer's run-loop 49 KB, the shutdown wait 34 KB,
/// 255 KB in all before the first subscriber is declared). Windows' debug codegen
/// spends more per frame than that, and on a hosted Windows runner the peer died
/// with `thread 'main' has overflowed its stack` before it dialled anything, while
/// every other host passed. The budget is therefore the demo's own, the same on
/// every host: the work runs on a thread this size.
const DEMO_STACK_BYTES: usize = 16 * 1024 * 1024;

/// Runs [`demo_main`] on a thread of [`DEMO_STACK_BYTES`] and reports its exit
/// status. A panic in it is the process's exit status 101, as a panic on the first
/// thread would have been.
fn main() -> ExitCode {
    let worker = std::thread::Builder::new()
        .name("wz-ap-demo".to_owned())
        .stack_size(DEMO_STACK_BYTES)
        .spawn(demo_main);
    match worker {
        Ok(handle) => handle.join().unwrap_or(ExitCode::from(101)),
        Err(e) => {
            eprintln!(
                "wz-ap-demo: cannot start the demo thread ({DEMO_STACK_BYTES} byte stack): {e}"
            );
            ExitCode::from(1)
        }
    }
}

fn demo_main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    // R2886 (open-debt item 824) — `--router` is a spelling of `--router-hat`,
    // resolved HERE, before any reader of the argv, so every later check sees
    // one name for the one router mode ([`crate::args::canonical_run_flags`]).
    #[cfg(feature = "routing-router")]
    let args: Vec<String> = crate::args::canonical_run_flags(&args);
    let rest = &args[1..];

    // R311y482 — the BUILD FEATURES line, emitted HERE: ahead of the --help
    // return AND ahead of every mode branch below, so no invocation can omit it.
    // `eprintln!` rather than `log::info!` on purpose — the `--router` / `--peer`
    // / `--router-hat` / `--storage-host` modes each own their env_logger init
    // further down, so a logged line would be dropped by whichever path had not
    // initialised yet. See `usage::build_features` for why this line is
    // load-bearing rather than decorative.
    eprintln!("{}", crate::usage::build_features());

    if rest.is_empty() || rest.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return ExitCode::SUCCESS;
    }

    // `--driver-vocabulary`: what a `--sessions` driver of THIS build plays, as JSON a harness
    // reads before it writes a document; made from the role table the reader judges with.
    if rest.len() == 1 && rest[0] == "--driver-vocabulary" {
        print!("{}", crate::sessions_driver::vocabulary());
        return ExitCode::SUCCESS;
    }

    // Open-debt item 900 — `--sessions <file>`: several local sessions in this
    // one process, each from its entry in the document. Ahead of every other
    // reader because it takes no other flag (`sessions::sessions_flag` says
    // why), so nothing below has a value to read.
    match crate::sessions::sessions_flag(rest) {
        None => {}
        Some(Err(message)) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
        Some(Ok(document)) => return run_sessions_mode(&document),
    }
    // `--check-sessions <file>`: the same document judged for this build and not
    // started. Read after `--sessions`, so a command line carrying both is refused
    // there, with this flag named among the extras.
    match crate::sessions::check_sessions_flag(rest) {
        None => {}
        Some(Err(message)) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
        Some(Ok(document)) => return check_sessions_mode(&document),
    }
    // `--device-requires <file>`: the same document judged, answered with what a
    // `--sessions` run of it asks of the operating system. Read after
    // `--check-sessions`, for the reason that one is read after `--sessions`.
    match crate::sessions::device_requires_flag(rest) {
        None => {}
        Some(Err(message)) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
        Some(Ok(document)) => return device_requires_mode(&document),
    }

    // The whole command line against the flag table, before any other reader looks a flag up:
    // a word no reader asks for would otherwise be taken and ignored, and a flag whose feature
    // this build lacks would start a node without the effect it names. After the three
    // document flags, which take no other word and refuse every other one themselves.
    if let Err(message) = crate::flags::check_argv(rest) {
        eprintln!("wz-ap-demo: {message}");
        return ExitCode::from(2);
    }

    // R2072 (open-debt item 496) — `--check-topology <file>` once per node: the
    // SET verdict over a whole deployment, before any of it is started. Handled
    // ahead of `--config` and of every mode branch because it starts NOTHING:
    // it reads the files, answers, and exits. R2070b shipped `validate_topology`
    // with no consumer outside its own tests; this is the consumer.
    #[cfg(feature = "zenoh-config")]
    if let Some(verdict) = crate::args::check_topology(rest, |p| {
        std::fs::read_to_string(p).map_err(|e| format!("--check-topology: cannot read {p}: {e}"))
    }) {
        return match verdict {
            Ok(report) => {
                eprintln!("wz-ap-demo: {report}");
                ExitCode::SUCCESS
            }
            Err(report) => {
                eprintln!("wz-ap-demo: {report}");
                ExitCode::from(2)
            }
        };
    }
    #[cfg(not(feature = "zenoh-config"))]
    if rest.iter().any(|a| a == "--check-topology") {
        eprintln!(
            "wz-ap-demo: --check-topology requires the `zenoh-config` feature \
             (build: cargo build -p wz-ap-demo --features zenoh-config)"
        );
        return ExitCode::from(2);
    }

    // R311y842 — `--config <file>`: the stock zenoh config an operator already
    // has, expanded into the argv every branch below already knows how to
    // parse. Handled HERE, ahead of every mode branch, because it can select
    // the mode. The expansion is owned by `args::expand_stock_zenoh_config`;
    // this is only where it is applied and reported.
    //
    // Whether this node is DESCRIBED by a document, read before the
    // expansion rebinds `rest`. See the no-action refusal below for what it
    // decides.
    let from_document = rest.iter().any(|a| a == "--config");
    #[cfg(feature = "zenoh-config")]
    let expanded;
    //
    // The node's snapshot of the policies is decided here too, once: what the file's `zext` member
    // resolved to, or the demo's own for a node no file describes. It is handed to the tuning
    // below, and through it to every session, router and socket the node makes. The node's runtime
    // limits are decided with it and reach, through the tuning, the clock and the resource
    // snapshot the node makes for itself.
    #[cfg(feature = "zenoh-config")]
    let (rest, node_policy, node_limits, node_session_limits) =
        match crate::args::expand_stock_zenoh_config(rest, |p| {
            std::fs::read_to_string(p).map_err(|e| format!("--config: cannot read {p}: {e}"))
        }) {
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
            Ok(None) => (
                rest,
                crate::args::resolve_policy(),
                crate::args::resolve_runtime_limits(),
                wz::runtime_tokio::limits::SessionLimits::BUILD,
            ),
            Ok(Some(exp)) => {
                // R2081 (open-debt item 208) — READ and APPLIED are two facts and
                // this used to print them as one. The old line said "honoured" and
                // listed everything the READER took from the file; whether any of it
                // reached this NODE was a separate line the operator had to diff
                // against by hand.
                //
                // R2091 (open-debt item 508) — and the second line used to lie. It
                // was derived from a per-BUILD list of keys with no sink, so every
                // key whose flag carries an INVOCATION precondition was reported
                // applied while the expansion silently withheld it. Measured before
                // this round, on a file naming five such keys: all five printed as
                // APPLIED beside an `argv +=` line that carried none of them. The
                // verdicts are now decided where the flags are decided, and the
                // not-applied half names WHY for each key — "no sink in this build"
                // is one reason among several, and it is no longer the only one the
                // report can express.
                // R2124 (open-debt item 504) — THE REPORT IS DATA, AND THIS LOOP IS
                // THE WHOLE OF IT.
                //
                // What stood here was one hand-written `eprintln!` per axis, so a
                // fifth axis on the reader reached an operator only if somebody
                // remembered to add a sixth line. MEASURED before the change:
                // deleting the READ line — which is the report of WHICH honoured
                // keys the file named — reded nothing across 41 tests. The one
                // thing that ever caught it was `dead_code`, and only for a field
                // whose LAST reader was the line being deleted.
                //
                // `report_lines` is where the axes live now, beside the struct that
                // holds them, and `every_axis_the_reader_hands_over_reaches_a_line`
                // is what refuses a field that reaches neither a line nor a stated
                // reason for not being one.
                for (label, body) in exp.report_lines() {
                    eprintln!("wz-ap-demo: --config {}: {label} {body}", exp.path);
                }
                let node_policy = exp.policies.policy;
                let node_limits = exp.policies.limits.runtime;
                let node_session_limits = exp.policies.limits.session;
                expanded = exp.argv;
                (&expanded[..], node_policy, node_limits, node_session_limits)
            }
        };
    #[cfg(not(feature = "zenoh-config"))]
    if rest.iter().any(|a| a == "--config") {
        eprintln!(
            "wz-ap-demo: --config requires the `zenoh-config` feature \
             (build: cargo build -p wz-ap-demo --features zenoh-config)"
        );
        return ExitCode::from(2);
    }
    #[cfg(not(feature = "zenoh-config"))]
    let node_policy = crate::args::resolve_policy();
    #[cfg(not(feature = "zenoh-config"))]
    let node_limits = crate::args::resolve_runtime_limits();
    // A node no document describes resolves no session limits: the build's are named.
    #[cfg(not(feature = "zenoh-config"))]
    let node_session_limits = wz::runtime_tokio::limits::SessionLimits::BUILD;

    // R311y843 — the two handshake values an operator can move, read ONCE from
    // the already-expanded command line so every run mode announces the same
    // pair. Read here rather than inside each mode because the failure is a
    // parse failure: a node that started with a default lease because the
    // digits were unreadable is the silent misconfiguration `--config` exists
    // to end.
    let tuning = match crate::args::TransportTuning::from_argv_under(
        rest,
        node_policy,
        &node_session_limits,
    ) {
        Ok(t) => t.with_runtime_limits(node_limits),
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };

    // §5.23 `adminspace-core` — `--metadata <value>`, read ONCE beside the
    // tuning above for the same reason: every run-mode that hosts an
    // adminspace serves the same value, and an unreadable one is refused before
    // any of them starts.
    let metadata = match crate::args::metadata_flag(rest) {
        Ok(m) => m,
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };

    // `--aggregation-subscribers` / `--aggregation-publishers`, read ONCE for
    // the same reason: the session of a single-session run and the local
    // declarations of a peer node declare under the same aggregates, and a list
    // this build cannot apply stops the node rather than starting it without.
    let aggregation = match crate::args::declaration_aggregation_flags(rest) {
        Ok(aggregation) => aggregation,
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };

    // R2112 (open-debt items 102 + 210) — `--timestamping <true|false>`, read
    // ONCE beside the tuning above and for the same reason: it is a NODE-scoped
    // policy, so every run mode must resolve one answer, and a malformed value
    // must stop the node rather than start it under the other policy.
    let timestamping = match crate::args::NodeTimestamping::from_argv(rest) {
        Ok(t) => t,
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };

    // R2158 (open-debt item 230) — `--connect-retry <init_ms>,<max_ms>,<factor>`
    // (the argv shape `connect/retry` expands into), read ONCE here beside the
    // two above and for the identical reason: it is a NODE-scoped policy whose
    // malformed value must stop the node rather than start it on a cadence
    // nobody asked for. Until this round each DIALLING arm ran its own copy of
    // this block and the single-session arm ran none, which is why the CLIENT
    // `--reconnect` supervisor had no config input at all — item 230.
    //
    // The `Option` is carried UNRESOLVED past this point on purpose. Absent
    // means different things to the two parity targets downstream: the mesh
    // arms (`--peer` / `--router-hat`) mirror zenoh's `peer_connector_retry`
    // and resolve it to `RetryPolicy::ZENOH_DEFAULT`, the client `--reconnect`
    // supervisor mirrors pico's `_z_client_reopen_task_fn` and resolves it to
    // that constant (`runner::client_reconnect_policy`). Collapsing here would
    // pick one of them for both.
    let connect_retry = match crate::args::parse_connect_retry(rest) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };

    // R2159 (open-debt item 229) — the connection-retry LIFECYCLE, read ONCE
    // here beside the schedule and for the identical reason: these are
    // NODE-scoped policies whose malformed value must stop the node rather than
    // start it on a budget nobody asked for.
    //
    // Carried UNRESOLVED past this point, again for the schedule's reason: what
    // an absent `connect/*` key means depends on this node's MODE (`-1`/`false`
    // for a router and peer, `0`/`true` for a client), so collapsing it here
    // would pick one column for every run-mode. The two mesh arms below resolve
    // it against `PhasePolicy::CONNECT_MESH_DEFAULT`, which is the column they
    // announce.
    let phase_parse = (|| {
        Ok::<_, String>((
            crate::args::parse_phase_timeout(rest, "--connect-timeout")?,
            crate::args::parse_phase_exit_on_failure(rest, "--connect-exit-on-failure")?,
            crate::args::parse_phase_timeout(rest, "--listen-timeout")?,
            crate::args::parse_phase_exit_on_failure(rest, "--listen-exit-on-failure")?,
            crate::args::parse_listen_retry(rest)?,
        ))
    })();
    let (connect_timeout, connect_exit, listen_timeout, listen_exit, listen_retry) =
        match phase_parse {
            Ok(parsed) => parsed,
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
        };
    // Four of the five above are consumed by the two MESH run-modes only — they
    // are the wz hosts that own a bind phase and a dial phase. A build with neither
    // still PARSES them, because this file's rule is that a flag's refusal does
    // not depend on the build, so the values are discarded HERE rather than the
    // parse being compiled away.
    // `connect_timeout` is the fifth, and the one-shot client's
    // startup connect phase reads it in every build.
    #[cfg(not(any(feature = "routing-peer", feature = "router-hat-router")))]
    let _ = (connect_exit, listen_timeout, listen_exit, listen_retry);
    // R2950 — the peer's start window, parsed in every build for the same
    // reason and read by the `--peer` arm alone: upstream's router and client
    // do not wait for their peers.
    let start_window = match crate::args::parse_start_window(rest) {
        Ok(window) => window,
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };
    #[cfg(not(feature = "routing-peer"))]
    let _ = start_window;

    // R311qa — `--router <addr>` is the router run-mode. R2886 (open-debt item
    // 824): with `routing-router` the flag never reaches here, because `main`
    // canonicalised it to `--router-hat` on entry ([`crate::args::canonical_run_flags`])
    // and the router-hat branch below serves it. A build without the feature
    // still rejects the flag BY NAME rather than silently no-op'ing, so the
    // catalog claim and the binary stay in lockstep.
    #[cfg(not(feature = "routing-router"))]
    if parse_pair(rest, "--router").is_some() {
        eprintln!(
            "wz-ap-demo: --router requires the `routing-router` feature \
             (build: cargo build -p wz-ap-demo --features routing-router)"
        );
        return ExitCode::from(2);
    }

    // Item 751 — a south partition is held by the modes that run the region-hat forwarder,
    // the router hat, the peer and the client node (step 7d), and by a one-shot client's
    // session. Upstream builds a hat for every region a partition can place a remote in,
    // whatever its node mode (`zenoh/src/net/routing/gateway.rs` @
    // `GatewaySouthConf::Custom(subregions) => {`), and decides on every Open, a client's
    // included, the bound the partition gives the remote
    // (`zenoh/src/net/runtime/mod.rs` @ `move |p| region::compute_transient_bound_of(&p, &config)`).
    // Refused rather than ignored on every other mode, so a node never runs on the `auto`
    // preset while its operator asked for a partition.
    if parse_pair(rest, "--gateway-south").is_some()
        && parse_pair(rest, "--router-hat").is_none()
        && parse_pair(rest, "--peer").is_none()
        && parse_pair(rest, "--client-node").is_none()
        && parse_pair(rest, "--connect").is_none()
    {
        eprintln!(
            "wz-ap-demo: --gateway-south requires --router-hat, --peer, --client-node or \
             --connect (an acceptor or a scout run holds no partition)"
        );
        return ExitCode::from(2);
    }
    // The reconnect supervisor reopens each link through its own open, which stages no
    // partition, so a `--reconnect` client would announce none after asking for one.
    if parse_pair(rest, "--gateway-south").is_some()
        && rest.iter().any(|a| a == "--reconnect")
        && parse_pair(rest, "--peer").is_none()
        && parse_pair(rest, "--client-node").is_none()
        && parse_pair(rest, "--router-hat").is_none()
    {
        eprintln!(
            "wz-ap-demo: --gateway-south is not carried by a --reconnect client: its \
             supervisor reopens the link without a partition"
        );
        return ExitCode::from(2);
    }
    // The partition every run mode that holds one is handed, read once by the config
    // reader's own `gateway/south` reader and REFUSED loudly rather than degraded: a
    // partition the operator asked for and did not get places remotes in regions nobody
    // chose.
    let south_partition = match crate::args::parse_gateway_south(rest) {
        Ok(partition) => partition,
        Err(msg) => {
            eprintln!("wz-ap-demo: {msg}");
            return ExitCode::from(2);
        }
    };

    // `--govern-multicast` holds the router's multicast GROUP to the node's policy, which
    // upstream does not (it installs no interceptor on a multicast transport). Only the router
    // hat has a group face, and only a build with both the group face and the governance can
    // act on the flag, so every other case REFUSES it: a flag read and ignored is a node whose
    // operator believes its group is covered by an ACL it is outside.
    if rest.iter().any(|a| a == "--govern-multicast") {
        let why = if parse_pair(rest, "--router-hat").is_none() {
            Some("requires --router-hat (only the router hat has a multicast group face)")
        } else if parse_pair(rest, "--multicast-locator").is_none() {
            Some("requires --multicast-locator (a router told no group joins none to govern)")
        } else if !cfg!(feature = "router-multicast-faces") {
            Some(
                "requires the `router-multicast-faces` build feature (without it the router \
                 has no group to govern)",
            )
        } else if !cfg!(feature = "access-acl-multicast") {
            Some(
                "requires the `access-acl-multicast` build feature (build: cargo build -p \
                 wz-ap-demo --features router-multicast-faces,access-acl-multicast)",
            )
        } else {
            None
        };
        if let Some(why) = why {
            eprintln!("wz-ap-demo: --govern-multicast {why}");
            return ExitCode::from(2);
        }
    }

    // R311qg — `--peer <listen>` selects the peer-MESH mode (dial the configured
    // `--connect` peers AND accept inbound on `<listen>`, holding both — the
    // routing-peer foundation), handled before the single-session role parse.
    // The outbound dial targets come from `--connect` (comma-separated here,
    // where in single-session mode it is one initiator address). Opt-in behind
    // `routing-peer`: a build without it rejects the flag rather than silently
    // no-op'ing, so the catalog claim and the binary stay in lockstep.
    //
    // `--client-node <listen>` is the same mesh announcing the client role: a client that binds
    // its listen endpoints and dials its router, as upstream's client does
    // (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_client(&self) -> ZResult<()> {`).
    // `--coop-engine` runs the single-session run and these two on the cooperative engine; the
    // router run-modes below would take the flag and run on the tokio engine regardless.
    #[cfg(feature = "engine-coop")]
    let coop_engine = match crate::coop_demo::coop_engine_flag(rest) {
        Ok(asked) => asked,
        Err(message) => {
            eprintln!("wz-ap-demo: {message}");
            return ExitCode::from(2);
        }
    };
    #[cfg(feature = "engine-coop")]
    if let Some(message) = crate::coop_storage_host::cfg_refusal(rest, coop_engine) {
        eprintln!("wz-ap-demo: {message}");
        return ExitCode::from(2);
    }
    let mesh_arm = match (
        parse_pair(rest, "--peer"),
        parse_pair(rest, "--client-node"),
    ) {
        (Some(_), Some(_)) => {
            eprintln!("wz-ap-demo: --peer and --client-node are two roles of one node; name one");
            return ExitCode::from(2);
        }
        (Some(listen), None) => Some((listen, false)),
        (None, Some(listen)) => Some((listen, true)),
        (None, None) => None,
    };
    // `--coop-engine`: the mesh node on the zenoh API over the cooperative engine, beside the
    // tokio one until a lane's verdict on it is the same (docs/design/tokio-engine-exit.md, T9).
    #[cfg(feature = "engine-coop")]
    if let (true, Some((listen, as_client))) = (coop_engine, &mesh_arm) {
        let zid = match parse_pair(rest, "--zid")
            .map(|h| parse_zid_hex(&h))
            .transpose()
        {
            Ok(zid) => zid,
            Err(e) => {
                eprintln!("wz-ap-demo: --zid {e}");
                return ExitCode::from(2);
            }
        };
        let linkstate = match crate::args::parse_peer_mode(rest) {
            Ok(linkstate) => linkstate,
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
        };
        let material = match crate::coop_demo::mesh_material(rest) {
            Ok(material) => material,
            Err(e) => {
                eprintln!("wz-ap-demo: {e}");
                return ExitCode::from(2);
            }
        };
        let lifecycle = match crate::coop_mesh::MeshLifecycle::from_args(rest) {
            Ok(lifecycle) => lifecycle,
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
        };
        let app = match crate::coop_mesh::MeshAppAsks::from_args(rest) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
        };
        let asked = match crate::coop_mesh::asked_members(
            rest,
            &crate::coop_mesh::NodeAsks {
                aggregation: &aggregation,
                #[cfg(feature = "zenoh-config")]
                south: &south_partition,
                metadata: metadata.as_ref(),
                connect_exit,
                listen_timeout,
                listen_exit,
                listen_retry,
            },
        ) {
            Ok(asked) => asked,
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
        };
        return run_coop_mesh_mode(crate::coop_mesh::CoopMesh {
            listen: crate::args::split_endpoint_list(listen),
            connect: parse_pair(rest, "--connect")
                .map(|list| crate::args::split_endpoint_list(&list))
                .unwrap_or_default(),
            as_client: *as_client,
            zid,
            linkstate,
            app,
            tuning,
            timestamping,
            connect_phase: crate::coop_demo::ConnectPhase {
                retry: connect_retry,
                timeout: connect_timeout,
            },
            material,
            lifecycle,
            asked,
        });
    }
    if let Some((peer_listen, as_client)) = mesh_arm {
        #[cfg(feature = "routing-peer")]
        {
            let dial_targets: Vec<String> = parse_pair(rest, "--connect")
                .map(|s| s.split(',').map(|t| t.trim().to_string()).collect())
                .unwrap_or_default();
            // A client reaches the rest of the system through the router it dials, and
            // upstream's client with nothing to dial and no scouting does not start
            // (`zenoh/src/net/runtime/orchestrator.rs` @
            // `bail!("No peer specified and multicast scouting deactivated!")`).
            if as_client && dial_targets.is_empty() {
                eprintln!("wz-ap-demo: --client-node dials its router; name it with --connect");
                return ExitCode::from(2);
            }
            // R311ri (c3c e2e) — `--publish <key>` makes this peer ORIGINATE
            // data into the mesh (flooded along its spanning tree); absent, the
            // peer only forwards others' data.
            let publish_key = parse_pair(rest, "--publish");
            // R311rs (c3c-3 atom4-ii) — `--subscribe <key>` makes this peer
            // DECLARE interest in a keyexpr; the declaration floods across the
            // mesh so a `--publish` peer's subscription-filtered route reaches
            // it. Without a subscriber the data plane forwards nothing.
            let subscribe_key = parse_pair(rest, "--subscribe");
            // c3c-3 debt A1 — `--unsubscribe-after-data` makes a `--subscribe`
            // peer RETRACT its interest once it has confirmed the round-trip
            // (received data on the subscription): a self-coordinating lifecycle
            // that drives the UndeclareSubscriber propagation with no timing
            // window. Meaningful only alongside `--subscribe`.
            let unsubscribe_after_data = rest.iter().any(|a| a == "--unsubscribe-after-data");
            // Gossip-autoconnect opt-in: discover peers off the link-state flood
            // and DIAL the policy-admitted ones (a mesh that grows past the static
            // `--connect` set). Off by default — a peer dials only `--connect`.
            //
            // R311y431 — `--autoconnect-strategy <always|greater-zid>` picks the
            // tie-break, and the DEFAULT is `always` because that is zenoh's
            // default (`DEFAULT_CONFIG.json5` `autoconnect_strategy: { peer: {
            // to_router: "always", to_peer: "always" } }`). Before this the demo
            // hardcoded `greater-zid`, so no deploy could express zenoh's own
            // default. The strategy rides INSIDE the opt-in (`Option<_>`), so
            // "off, but with a strategy" cannot be constructed; a strategy given
            // without the opt-in is a hard error rather than a silent no-op.
            let autoconnect = if rest.iter().any(|a| a == "--autoconnect") {
                match parse_pair(rest, "--autoconnect-strategy").as_deref() {
                    None | Some("always") => Some(crate::runner::AutoConnectStrategy::Always),
                    Some("greater-zid") => Some(crate::runner::AutoConnectStrategy::GreaterZid),
                    Some(other) => {
                        eprintln!(
                            "wz-ap-demo: --autoconnect-strategy {other}: expected \
                             `always` or `greater-zid`"
                        );
                        return ExitCode::from(2);
                    }
                }
            } else if let Some(v) = parse_pair(rest, "--autoconnect-strategy") {
                eprintln!("wz-ap-demo: --autoconnect-strategy {v} requires --autoconnect");
                return ExitCode::from(2);
            } else {
                None
            };
            // R311y431 — `--peer-mode <linkstate|peer-to-peer>`: zenoh's
            // `routing.peer.mode`, which selects the whole routing hat
            // (`hat/mod.rs` -> `linkstate_peer` vs `p2p_peer`) and, per zenoh's
            // own config, "needs to be set to the same value in all peers and
            // routers of the subsystem".
            //
            // ⛔ R2896 (open-debt item 751, rules 8d+8e) — the default is now
            // `peer-to-peer`, the pin's only peer mode, and the paragraph that
            // stood here defending a `linkstate` default is retired with it. It
            // held while wz's gossip plane could not carry data (see R2236
            // below) and while a wz router's peer region ran link-state; both
            // ended, and a gossip router with link-state peers was measured to
            // break the mesh. `linkstate` stays as an explicit opt-in, wz's
            // extension kept on the owner's decision of 2026-08-31. The router
            // run-mode reads the same flag through `args::parse_peer_mode`.
            //
            // R2236 (open-debt item 588) — `peer-to-peer` now carries a
            // DECLARATION and DATA plane too, and that sentence is why this
            // comment changed rather than being tidied. It used to end "its data
            // plane in that mode is NOT claimed", and the cost of that was
            // exact: the pinned upstream 1.10.0 deleted the full-linkstate peer
            // HAT, so a genuine peer never advertises a link back, no graph edge
            // forms, and a wz peer in EITHER mode exchanged no pub/sub data with
            // it at all -- `linkstate` because its tree had no children,
            // `peer-to-peer` because it only ever did discovery. The gossip arms
            // in the peer's forwarder (origin declaration, join-time
            // re-advertise, self-originated data) are what closed that, so this
            // mode is now the one to run against a stock zenoh subsystem.
            let full_linkstate = match crate::args::parse_peer_mode(rest) {
                Ok(v) => v,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            // R311y512 — `--interest-timeout <ms>`: zenoh's
            // `routing.interests.timeout`, the window a BROKERED current interest
            // gives its upstream to answer before the GC finalizes the waiting
            // client. Parsed unconditionally so an unsupported build REJECTS the
            // flag rather than silently ignoring it; only the value is cfg-carried.
            #[cfg(feature = "routing-interest-pending-gc")]
            let interest_timeout_ms = match parse_pair(rest, "--interest-timeout") {
                None => None,
                Some(v) => match v.parse::<u64>() {
                    Ok(ms) => Some(ms),
                    Err(_) => {
                        eprintln!(
                            "wz-ap-demo: --interest-timeout {v}: expected a \
                             millisecond count"
                        );
                        return ExitCode::from(2);
                    }
                },
            };
            #[cfg(not(feature = "routing-interest-pending-gc"))]
            if let Some(v) = parse_pair(rest, "--interest-timeout") {
                eprintln!(
                    "wz-ap-demo: --interest-timeout {v} requires the \
                     `routing-interest-pending-gc` feature"
                );
                return ExitCode::from(2);
            }
            // Item 751, step 7d — `--gateway-south <partition>`, parsed once above.
            let south_partition = south_partition.clone();
            // R311tt (§5.16 access control) — `--acl-deny <keyexpr>` opts this
            // peer into ACL enforcement: an allow-default policy with one ingress
            // Put deny rule on the keyexpr (every peer subject). A Put a neighbour
            // floods on a denied keyexpr is dropped here, not relayed onward.
            // Off by default — without the flag the peer enforces nothing.
            let acl_deny = parse_pair(rest, "--acl-deny");
            // R311tw (§5.16 downsampling) — `--downsample <keyexpr>` rate-limits
            // data on the keyexpr, the QoS sibling of the ACL on the same
            // interceptor chain. Off by default.
            let downsample = parse_pair(rest, "--downsample");
            // R311y452 — `--downsample-freq <hz>` sets that rate in zenoh's own
            // config unit, a maximum FREQUENCY in Hertz (`DownsamplingRuleConf.freq`),
            // rather than in an interval wz invented. Defaults to 2 Hz, which is the
            // 500 ms the flag alone has always meant. `0` is upstream's DROP-ALL
            // rule. Inert without `--downsample`.
            let downsample_freq = parse_pair(rest, "--downsample-freq");
            // R311y453 — the §5.16 SUBJECT axes on the downsampling rule.
            // `--downsample-link-protocol <name>` narrows it to faces speaking that
            // link protocol; `--downsample-interface <nic>` to faces whose link sits
            // on that NIC. Either absent leaves its axis unnarrowed, which is
            // zenoh's `None`. Both inert without `--downsample`.
            let downsample_link_protocol = parse_pair(rest, "--downsample-link-protocol");
            let downsample_interface = parse_pair(rest, "--downsample-interface");
            // R311tx (§5.16 access-quota) — `--max-payload <bytes>` caps every
            // keyexpr's Put payload size (zenoh low_pass); a larger Put is dropped
            // on egress. Off by default.
            let max_payload = parse_pair(rest, "--max-payload");
            // R311y45 (§5.23 Phase 2b) — `--config-queryable` opts this peer into
            // hosting its adminspace on the forwarder: a GET for
            // `@/<zid>/peer/config` is answered with the node's LIVE shared WzConfig
            // (the forwarder self-dispatch, R311y44). Off by default.
            let config_queryable = rest.iter().any(|a| a == "--config-queryable");
            // R311y48 (§5.23 Phase 3b) — `--config-writable` opts this peer into
            // hosting its config-WRITE subscriber on `@/<zid>/peer/config/**`: a
            // remote PUT to a config sub-key (`.../config/acl-deny <keyexpr>`)
            // reconfigures the LIVE forwarder (the R311y46 Push-plane self-dispatch
            // + the Phase-1 reconfigure drive). Off by default.
            let config_writable = rest.iter().any(|a| a == "--config-writable");
            // R311y51 (§5.23 adminspace-write) — `--config-write-permit` grants the
            // permissions.write gate (default-deny, zenoh PermissionsConf write:false).
            // Under `adminspace-write` a config-write PUT is APPLIED only with this
            // flag; without it the write is DENIED. Off by default. Orthogonal to
            // `--config-writable` (which HOSTS the write subscriber): host vs permit.
            let config_write_permit = rest.iter().any(|a| a == "--config-write-permit");
            // R311y276 (§5.23 adminspace-read) — `--no-admin-read` DENIES the
            // permissions.read GET gate on the `--config-queryable` host: under the
            // `adminspace-read` cfg the admin queryable then answers nothing (the
            // querier gets only the terminating Final). Default permissive (read:true,
            // zenoh PermissionsConf default). Off by default; inert without
            // `--config-queryable` (nothing hosts the admin GET) and, with the gate
            // compiled out, a no-op (admin_read_permit ignores the value).
            let no_admin_read = rest.iter().any(|a| a == "--no-admin-read");
            // R311y48 — `--put-key <keyexpr> --put-payload <text>`: originate a Put
            // carrying a SPECIFIC payload each app tick (vs `--publish`, which sends
            // a fixed marker). The wire driver a remote node uses to PUT another
            // peer's config-write key (`--put-key @/<A>/peer/config/acl-deny
            // --put-payload <denied-keyexpr>`). Both off by default; meaningful only
            // when both are set.
            let put_key = parse_pair(rest, "--put-key");
            let put_payload = parse_pair(rest, "--put-payload");
            // R2655 — `--del-key <keyexpr>`, the DELETE twin of the pair above
            // and the wire driver a remote node uses to DELETE a key in another
            // node's `@/<A>/<role>/config/**`. It takes no payload, because a
            // `MsgDel` has no payload slot on the wire; taking one and
            // discarding it would be the representable-but-meaningless pair the
            // Del carrier was built to avoid.
            #[cfg(feature = "pubsub-delete")]
            let del_key = parse_pair(rest, "--del-key");
            // R311y213 (transport-multilink) — `--max-links <N>` sets the aggregated-
            // link budget (the unicast.max_links analogue): `> 1` aggregates N physical
            // links to a peer zid into ONE logical session (achieved by dialing the
            // same peer N times, e.g. `--connect a,a`, or a mutual connect). Non-numeric
            // or `0` warns and falls back to `1` (single-link), mirroring --max-payload's
            // graceful-degrade rather than aborting the run.
            // A count past the links a face of the build holds is refused, as an open of a
            // document is (`args::parse_max_links`).
            #[cfg(feature = "transport-multilink")]
            let max_links: usize = match crate::args::parse_max_links(rest) {
                Ok(max_links) => max_links,
                Err(past) => {
                    eprintln!("wz-ap-demo: {past}");
                    return ExitCode::from(2);
                }
            };
            // R2758 — `--max-sessions <N>` bounds how many peers this node
            // holds at once (zenoh `unicast.max_sessions`). UNGATED, unlike
            // `--max-links` above: aggregation is a `transport-multilink`
            // capability, a bound on peers is a property of every build. The
            // parse is `args::parse_max_sessions`, shared with `--router-hat`.
            let max_sessions: usize = crate::args::parse_max_sessions(rest);
            // `--accept-pending` / `--accept-timeout-ms`: the bounds on handshakes in flight,
            // read as `--router-hat` reads them.
            let accept = crate::args::parse_accept_bounds(rest);
            // R311y218 (transport-qos) — `--qos` (presence bool) offers the QoS
            // transport on this peer's aggregated links (the WzConfig.qos knob),
            // threaded through the multilink open path (option-b). Priority
            // segregation across links is y219.
            //
            // R2087 CORRECTS the sentence that stood here, which had outlived
            // the code by exactly one round in the other direction: it read
            // "TAKES EFFECT ONLY WITH `--max-links > 1` ... a single-link peer
            // takes the bare open arms and does NOT offer qos". That was true of
            // THIS arm and was written as though it were true of the flag, and
            // the flag has a second reader now — the single-session
            // `Role::Initiator` parse stages `TransportMode::Qos` on the
            // `SessionOffer` whatever `--max-links` says (open-debt item 506).
            // A scope stated as a property of a flag is the shape open-debt item
            // 47 is about, so it is stated as a property of this ARM instead.
            #[cfg(feature = "transport-qos")]
            let qos = rest.iter().any(|a| a == "--qos");
            // R2944 (session-extqos) — a link's QoS metadata is its ENDPOINT's,
            // as upstream's is: write it on the endpoint, zenoh's own spelling
            // (`--connect 'tcp/HOST:PORT?prio=1-4;rel=1'`), and every dial of
            // that endpoint declares it. The node-wide band this arm used to
            // read retired with it: upstream has no node-wide band, and a TCP
            // acceptor declares none, because the accepted link's own endpoint
            // carries no metadata. The aggregating refusal that stood here went
            // with it — each aggregated link now declares what its own endpoint
            // says, or its per-face band where the endpoint says nothing
            // (`multilink_priority_range`), and that band is advertised (R2941).
            // R311y220 (transport-qos) — `--express-high` / `--low` select the QoS band
            // the `--publish` peer originates its data Puts at (mapped in `run_peer` to
            // `publish_qos`'s (priority, express) via `PublishBand`). Mutually exclusive;
            // `--express-high` wins with a warning if both are given (graceful-degrade,
            // like `--max-links`). Meaningful on an aggregated QoS multilink session
            // (`--max-links > 1 --qos`); otherwise a runtime no-op (the `is_qos()` clamp
            // forces DEFAULT). Off by default -> plain DEFAULT publish (LOW band).
            #[cfg(feature = "transport-qos")]
            let publish_band = {
                let express_high = rest.iter().any(|a| a == "--express-high");
                let low = rest.iter().any(|a| a == "--low");
                match (express_high, low) {
                    (true, true) => {
                        eprintln!(
                            "wz-ap-demo: --express-high and --low are mutually exclusive; \
                             using --express-high"
                        );
                        Some(crate::runner::PublishBand::ExpressHigh)
                    }
                    (true, false) => Some(crate::runner::PublishBand::ExpressHigh),
                    (false, true) => Some(crate::runner::PublishBand::Low),
                    (false, false) => None,
                }
            };
            // `--zid <hex>` (optional): PIN this peer's routing zid instead of
            // deriving it from the ephemeral listen port. REQUIRED for a non-IP
            // listen (unixpipe / unixsock / vsock has no port to derive a distinct
            // mesh-graph zid from — R311y397); also gives a deterministic IP mesh id.
            // Mirrors the --router-hat parse.
            let zid_override: Option<Vec<u8>> = match parse_pair(rest, "--zid") {
                Some(h) => match parse_zid_hex(&h) {
                    Ok(bytes) => Some(bytes),
                    Err(e) => {
                        eprintln!("wz-ap-demo: --zid {e}");
                        return ExitCode::from(2);
                    }
                },
                None => None,
            };
            // R311y846 — `--scout-listen`: answer Scouts so foreign nodes find
            // this peer. Parsed HERE rather than beside `--scout` further down,
            // because that block is downstream of this mode's `return` — the
            // scouting flags there belong to the one-shot Initiator, and the two
            // directions do not share a code path even though they share a
            // socket. The socket flags are the SAME three (`--scout-addr` /
            // `--scout-iface` / `--scout-ttl`): a network that moved its
            // scouting group moved it for asking and for answering alike.
            #[cfg(feature = "scouting-responder")]
            let scout_listen = if rest.iter().any(|a| a == "--scout-listen") {
                match crate::args::parse_scout_socket(rest) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        eprintln!("wz-ap-demo: {msg}");
                        return ExitCode::from(2);
                    }
                }
            } else {
                // The socket flags without the direction that uses them: refused
                // rather than ignored, the discipline `--scout-timeout-ms
                // requires --scout` set. In peer mode `--scout` itself is not a
                // role, so `--scout-listen` is the only thing they can qualify.
                match crate::args::parse_scout_socket(rest) {
                    // R2141 — `--scout-autoconnect` is the SECOND direction that
                    // joins this socket, so it qualifies the three flags exactly
                    // as `--scout-listen` does. Before this round `--scout-listen`
                    // was the only one, and the sentence below said so.
                    Ok(v)
                        if v != crate::args::ScoutSocketArgs::default()
                            && !rest.iter().any(|a| a == "--scout-autoconnect") =>
                    {
                        eprintln!(
                            "wz-ap-demo: --scout-addr / --scout-iface / --scout-ttl \
                             require --scout-listen in --peer mode"
                        );
                        return ExitCode::from(2);
                    }
                    Ok(_) => None,
                    Err(msg) => {
                        eprintln!("wz-ap-demo: {msg}");
                        return ExitCode::from(2);
                    }
                }
            };
            // R2141 (open-debt item 223) — `--scout-autoconnect <roles>` and its
            // `--scout-autoconnect-strategy <spec>`: keep scouting the group and
            // dial every responder the policy admits (zenoh
            // `scouting/multicast/autoconnect{,_strategy}`).
            //
            // Parsed in THIS arm and nowhere else, for the reason `--scout-listen`
            // is: the plane posts dial-intents, and `--peer` is the only run mode
            // that owns a stream to post them into (`--router-hat` passes
            // `dial_intents: None`, mirroring zenoh, whose router-mode autoconnect
            // default is the empty set).
            #[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
            let scout_autoconnect = match crate::args::parse_scout_autoconnect(rest) {
                Ok(v) => v,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            #[cfg(not(all(feature = "scouting-active", feature = "routing-peer")))]
            if rest.iter().any(|a| a == "--scout-autoconnect") {
                eprintln!(
                    "wz-ap-demo: --scout-autoconnect requires the `scouting-active` \
                     build feature (build: cargo build -p wz-ap-demo --features \
                     scouting-active)"
                );
                return ExitCode::from(2);
            }
            #[cfg(not(feature = "scouting-responder"))]
            if rest.iter().any(|a| a == "--scout-listen") {
                eprintln!(
                    "wz-ap-demo: --scout-listen requires the `scouting-responder` \
                     build feature (build: cargo build -p wz-ap-demo --features \
                     scouting-responder)"
                );
                return ExitCode::from(2);
            }
            // R311y849 — `--connect-retry <init_ms>,<max_ms>,<factor>`, the same
            // schedule the `--router-hat` arm below resolves and for the same
            // reason: a peer mesh dials every `--connect` and re-dials a refused
            // one on it. A malformed value ABORTS; until R311y849 the peer arm
            // never called the parser, so `--connect-retry banana` started a
            // node that paced itself by a cadence nobody asked for and said
            // nothing about it.
            //
            // R2158 (open-debt item 230) — the PARSE (and its refusal) moved up
            // to the one node-scoped read; what stays here is the RESOLUTION of
            // an absent schedule, which is this arm's own answer:
            // `RetryPolicy::ZENOH_DEFAULT`, because a peer mesh's parity target
            // is zenoh's `peer_connector_retry`. The client supervisor resolves
            // the same `None` to pico's constant instead.
            let peer_connect_retry = connect_retry
                .unwrap_or(wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT);
            // R2095 (open-debt item 513) — the capability offer this peer puts on
            // every handshake it opens, dialled or accepted. Read off the SAME
            // argv words the single-session initiator reads, and refused loudly
            // on the exclusive qos x lowlatency pair rather than resolved.
            let peer_offer = match mesh_dial_offer(rest) {
                Ok(offer) => offer,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            // R2096 (open-debt item 516) — the R2095 REFUSAL that stood here is
            // gone, because the fact it stated stopped being true.
            //
            // R2095 could wire only `peer_loop`'s single-link dial to the offer;
            // the aggregating dial was a different entrypoint that took a bare
            // `qos: bool`, so `--lowlatency` / `--compression` / `--shm` with
            // `--max-links > 1` would have established a healthy-looking session
            // carrying none of them. Refusing the combination was the honest
            // answer to a capability that could not reach the wire (R311y506's
            // treatment of `--qos-band`), and it was explicitly temporary.
            //
            // R2096 widened `initiate_and_open_session_with_multilink` /
            // `accept_and_open_session_with_multilink` to take the whole
            // `SessionOffer`, so every capability reaches the aggregating path
            // too. A guard left here would now refuse a configuration that
            // works — the code form of open-debt item 47, a rule outliving the
            // limitation it described. The witness that it is gone is
            // `tests/mesh_offer_multilink_binary.rs`, which asserts the same
            // argv REACHES the bind.
            return run_peer_mode(
                // R2099 (open-debt item 512) — `--peer` takes an endpoint LIST,
                // the shape `--connect` above already has, because
                // `listen/endpoints` is a list in every stock zenoh document and
                // upstream binds all of it.
                crate::args::split_endpoint_list(&peer_listen),
                dial_targets,
                crate::runner::PeerOpts {
                    as_client,
                    publish_key,
                    subscribe_key,
                    aggregation: aggregation.clone(),
                    unsubscribe_after_data,
                    autoconnect,
                    full_linkstate,
                    config_queryable,
                    config_writable,
                    config_write_permit,
                    no_admin_read,
                    session_lifecycle: rest.iter().any(|a| a == "--session-lifecycle"),
                    node_declaration: parse_pair(rest, "--node-declaration"),
                    metadata: metadata.clone(),
                    put_key,
                    put_payload,
                    #[cfg(feature = "pubsub-delete")]
                    del_key,
                    zid_override,
                    #[cfg(feature = "transport-multilink")]
                    max_links,
                    max_sessions,
                    accept,
                    #[cfg(feature = "transport-qos")]
                    qos,
                    #[cfg(feature = "transport-qos")]
                    publish_band,
                    // R311y406 — a `--peer tls/...` / `--peer quic/...` threads its
                    // server cert via the same flags the `--listen`/`--router` paths
                    // use; cert-free schemes leave them None.
                    tls_cert: parse_pair(rest, "--tls-cert"),
                    tls_key: parse_pair(rest, "--tls-key"),
                    tls_client_ca: crate::args::parse_tls_client_ca(rest),
                    quic_cert: parse_pair(rest, "--quic-cert"),
                    quic_key: parse_pair(rest, "--quic-key"),
                    // R2233 (open-debt item 585) — the DIAL twin: a `--connect
                    // tls/...` / `quic/...` from this peer verifies the peer's
                    // server cert against these. The same two flags the one-shot
                    // Initiator has always read; the mesh run-modes could not use
                    // them until the loop had somewhere to put the material.
                    dial_certs: crate::runner::DialCertPaths {
                        tls_ca: parse_pair(rest, "--tls-ca"),
                        tls_connect: crate::args::TlsConnectIdentity::from_args(rest),
                        quic_ca: parse_pair(rest, "--quic-ca"),
                    },
                    #[cfg(feature = "routing-interest-pending-gc")]
                    interest_timeout_ms,
                    #[cfg(feature = "scouting-responder")]
                    scout_listen,
                    #[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
                    scout_autoconnect,
                    connect_retry: peer_connect_retry,
                    // R2159 (open-debt item 229) — the LIFECYCLE half, resolved
                    // against the column a PEER announces: `connect` is
                    // unbounded and non-fatal (this node has its own listener to
                    // be), `listen` is one attempt and fatal (the address is
                    // this node's identity to everyone else). A client node's dial is
                    // a client's: its router is how it reaches the rest, so it resolves
                    // against the client column.
                    connect_phase: crate::runner::resolve_phase(
                        connect_timeout,
                        connect_exit,
                        if as_client {
                            wz::runtime_tokio::startup_phase::PhasePolicy::CONNECT_CLIENT_DEFAULT
                        } else {
                            wz::runtime_tokio::startup_phase::PhasePolicy::CONNECT_MESH_DEFAULT
                        },
                    ),
                    start_window,
                    listen_phase: crate::runner::resolve_phase(
                        listen_timeout,
                        listen_exit,
                        wz::runtime_tokio::startup_phase::PhasePolicy::LISTEN_DEFAULT,
                    ),
                    listen_retry: listen_retry
                        .unwrap_or(wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT),
                    offer: peer_offer,
                    // R2112 (open-debt items 102 + 210) — zenoh
                    // `timestamping.enabled`, resolved by the forwarder against
                    // the `WhatAmI::Peer` this run-mode announces.
                    timestamping,
                    south_partition,
                },
                InterceptorOpts {
                    acl_deny,
                    downsample,
                    downsample_freq,
                    downsample_link_protocol,
                    downsample_interface,
                    max_payload,
                },
                tuning,
            );
        }
        #[cfg(not(feature = "routing-peer"))]
        {
            let _ = peer_listen;
            eprintln!(
                "wz-ap-demo: {} requires the `routing-peer` feature \
                 (build: cargo build -p wz-ap-demo --features routing-peer)",
                if as_client { "--client-node" } else { "--peer" }
            );
            return ExitCode::from(2);
        }
    }

    // P4 §5.21 ACTIVATION — `--router-hat <listen>` selects the router-hat mode:
    // present a true wire WhatAmI::Router and drive the dual-mesh RouterForwarder
    // over real transport (bind `<listen>`, dial the `--connect` router set for
    // federation, hold both directions). Handled before the single-session role
    // parse. Opt-in behind `router-hat-router` (the active run-mode atom): a build
    // without it rejects the flag (the --router / --peer feature-gate discipline)
    // so the catalog claim and the binary stay in lockstep.
    if let Some(router_hat_listen) = parse_pair(rest, "--router-hat") {
        #[cfg(feature = "router-hat-router")]
        {
            let dial_targets: Vec<String> = parse_pair(rest, "--connect")
                .map(|s| s.split(',').map(|t| t.trim().to_string()).collect())
                .unwrap_or_default();
            // `--connect-after <ms>:<addr>[,<addr>...]` (router-connect-reconcile):
            // schedule a runtime connect-list ADD `<ms>` after startup. Split on the
            // FIRST `:` so the `<addr>` `host:port` colon is preserved.
            #[cfg(feature = "router-connect-reconcile")]
            let connect_after: Option<(u64, Vec<String>)> = parse_pair(rest, "--connect-after")
                .and_then(|s| {
                    let (ms, addrs) = s.split_once(':')?;
                    let ms: u64 = ms.trim().parse().ok()?;
                    let addrs: Vec<String> =
                        addrs.split(',').map(|t| t.trim().to_string()).collect();
                    Some((ms, addrs))
                });
            #[cfg(not(feature = "router-connect-reconcile"))]
            let connect_after: Option<(u64, Vec<String>)> = {
                // Feature off: the flag is inert. Surface an explicit hint (keeping
                // the catalog claim and the binary in lockstep) rather than silently
                // ignoring it.
                if parse_pair(rest, "--connect-after").is_some() {
                    eprintln!(
                        "wz-ap-demo: --connect-after requires the \
                         `router-connect-reconcile` feature; ignoring"
                    );
                }
                None
            };
            // R311y232 (transport-qos ACTIVATION) — `--multicast-qos` (presence bool)
            // offers the per-priority QoS conduit on the router's data-plane
            // multicast group (the wz seam for zenoh `transport.multicast.qos.enabled`,
            // default false, DISTINCT from the unicast `--qos` / `transport.unicast.qos`
            // knob). Gated on `transport-qos` (no per-priority conduit compiles
            // otherwise); a build without the feature ignores the flag and offers the
            // pico-faithful 2-channel group.
            #[cfg(feature = "transport-qos")]
            let multicast_qos = rest.iter().any(|a| a == "--multicast-qos");
            #[cfg(not(feature = "transport-qos"))]
            let multicast_qos = {
                if rest.iter().any(|a| a == "--multicast-qos") {
                    eprintln!(
                        "wz-ap-demo: --multicast-qos requires the `transport-qos` \
                         feature; offering the non-QoS multicast group"
                    );
                }
                false
            };
            // `--multicast-max-sessions <N>`: the cap on the members of the router's group face
            // (`args::parse_multicast_max_sessions`). A value that is not a count fails the run.
            let multicast_max_sessions = match crate::args::parse_multicast_max_sessions(rest) {
                Ok(cap) => cap,
                Err(e) => {
                    eprintln!("wz-ap-demo: {e}");
                    return ExitCode::from(2);
                }
            };
            // `--zid <hex>` (optional): PIN this router's zid so the mesh master
            // election (HRW over shared_nodes) is deterministic — a federation e2e
            // needs a reproducible non-master. Without it the zid derives from the
            // ephemeral listen port and varies per run (the flaky root cause).
            let zid_override: Option<Vec<u8>> = match parse_pair(rest, "--zid") {
                Some(h) => match parse_zid_hex(&h) {
                    Ok(bytes) => Some(bytes),
                    Err(e) => {
                        eprintln!("wz-ap-demo: --zid {e}");
                        return ExitCode::from(2);
                    }
                },
                None => None,
            };
            // R311y786 — `--connect-retry <init_ms>,<max_ms>,<factor>`. A malformed
            // value ABORTS: the alternative is a node that paces its re-dials by a
            // schedule the operator did not ask for, which nothing downstream
            // contradicts.
            //
            // R2158 (open-debt item 230) — the PARSE moved to the one
            // node-scoped read above; this is the RESOLUTION, and it is zenoh's
            // default because a router hat federates by dialling its peer
            // routers, which is `peer_connector_retry`'s own shape. Named
            // separately from the peer arm's identical line rather than shared,
            // because the two arms `return` from different blocks.
            let connect_retry = connect_retry
                .unwrap_or(wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT);
            // R2089 (open-debt item 222) — `--scout-listen` on the ROUTER. Parsed
            // here rather than beside `--scout` further down for the reason the
            // `--peer` arm gives: that block is downstream of this mode's `return`,
            // and the two scouting directions do not share a code path even though
            // they share a socket. Byte-identical shape to the peer arm's parse,
            // deliberately: one spelling means one thing across run-modes, and the
            // socket flags qualify answering exactly as they qualify asking.
            #[cfg(feature = "scouting-responder")]
            let scout_listen = if rest.iter().any(|a| a == "--scout-listen") {
                match crate::args::parse_scout_socket(rest) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        eprintln!("wz-ap-demo: {msg}");
                        return ExitCode::from(2);
                    }
                }
            } else {
                // The socket flags without the direction that uses them: refused
                // rather than ignored. In `--router-hat` mode `--scout` is not a
                // role, so `--scout-listen` is the only thing they can qualify.
                match crate::args::parse_scout_socket(rest) {
                    Ok(v) if v != crate::args::ScoutSocketArgs::default() => {
                        eprintln!(
                            "wz-ap-demo: --scout-addr / --scout-iface / --scout-ttl \
                             require --scout-listen in --router-hat mode"
                        );
                        return ExitCode::from(2);
                    }
                    Ok(_) => None,
                    Err(msg) => {
                        eprintln!("wz-ap-demo: {msg}");
                        return ExitCode::from(2);
                    }
                }
            };
            #[cfg(not(feature = "scouting-responder"))]
            let scout_listen: Option<crate::args::ScoutSocketArgs> = {
                if rest.iter().any(|a| a == "--scout-listen") {
                    eprintln!(
                        "wz-ap-demo: --scout-listen requires the `scouting-responder` \
                         build feature (build: cargo build -p wz-ap-demo --features \
                         scouting-responder)"
                    );
                    return ExitCode::from(2);
                }
                None
            };
            // R2095 (open-debt item 513) — the capability offer this router-hat
            // puts on every handshake it opens. Refused loudly (not resolved)
            // when the argv names the exclusive qos x lowlatency pair, which is
            // the same refusal the single-session parse below makes.
            let offer = match mesh_dial_offer(rest) {
                Ok(offer) => offer,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            // R2633 — `--router-link-weight <zid>=<weight>`, the argv the
            // `routing/router/linkstate/transport_weights` expansion emits.
            // REFUSED loudly rather than degraded, the rule every parsed-value
            // flag here follows: a weight the operator asked for and did not get
            // is a routing decision made silently.
            let router_link_weights = match crate::args::parse_router_link_weights(rest) {
                Ok(rows) => rows,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            // R2896 (751 rules 8d+8e) — the peer region runs what its peers run.
            let peer_region_full_linkstate = match crate::args::parse_peer_mode(rest) {
                Ok(v) => v,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            // Item 751 — `--gateway-south <partition>`, parsed once above.
            let south_partition = south_partition.clone();
            // `--cpu-share` / `--max-data-wait` — what the operator declares about the CPU this
            // router may count on. REFUSED loudly rather than degraded: a promise the operator
            // asked for and did not get would read as the promise holding.
            let capacity = match crate::args::parse_capacity_contract(rest) {
                Ok(v) => v,
                Err(msg) => {
                    eprintln!("wz-ap-demo: {msg}");
                    return ExitCode::from(2);
                }
            };
            return run_router_hat_mode(
                // R2099 (open-debt item 512) — an endpoint LIST, exactly as
                // `--peer` now takes: both are BINDING run-modes reading the same
                // `listen/endpoints` key, and upstream binds every member.
                crate::args::split_endpoint_list(&router_hat_listen),
                dial_targets,
                connect_after,
                zid_override,
                // R311y406 — a `--router-hat tls/...` / `quic/...` threads its server
                // cert via the same flags the other listen paths use.
                crate::runner::AcceptCertPaths {
                    tls_cert: parse_pair(rest, "--tls-cert"),
                    tls_key: parse_pair(rest, "--tls-key"),
                    tls_client_ca: crate::args::parse_tls_client_ca(rest),
                    quic_cert: parse_pair(rest, "--quic-cert"),
                    quic_key: parse_pair(rest, "--quic-key"),
                },
                crate::runner::RouterHatOpts {
                    // R2758 — the same parse the peer mesh mode uses; one flag,
                    // one meaning, both run-modes.
                    max_sessions: crate::args::parse_max_sessions(rest),
                    accept: crate::args::parse_accept_bounds(rest),
                    capacity,
                    // R2233 (open-debt item 585) — the DIAL mirror of the
                    // `AcceptCertPaths` above: a `--connect quic/...` federation
                    // link from this router-hat verifies the far router's server
                    // cert against these.
                    dial_certs: crate::runner::DialCertPaths {
                        tls_ca: parse_pair(rest, "--tls-ca"),
                        tls_connect: crate::args::TlsConnectIdentity::from_args(rest),
                        quic_ca: parse_pair(rest, "--quic-ca"),
                    },
                    multicast_qos,
                    multicast_max_sessions,
                    // `--govern-multicast`, refused above on every case that cannot act on it.
                    #[cfg(feature = "access-acl-multicast")]
                    govern_multicast: rest.iter().any(|a| a == "--govern-multicast"),
                    // R2633 — the router's configured link weights (see the
                    // parse above).
                    router_link_weights,
                    peer_region_full_linkstate,
                    south_partition,
                    // R311y454 — `--multicast-locator udp/<group>:<port>[#iface=<name>]`:
                    // the router's data-plane multicast group, spelled as a LOCATOR so
                    // the `#iface=` tail is honoured by the same parser every unicast
                    // locator uses. Absent => no group. Validated in
                    // `run_router_hat_until`, and a bad value is a hard error there.
                    multicast_locator: parse_pair(rest, "--multicast-locator"),
                    // R311y781 (§5.23 adminspace-read) — the SAME `--no-admin-read` the
                    // peer mode parses, now reaching the router-hat admin host. Until
                    // this round that host hardcoded `read: true`, so no shipping wz
                    // ROUTER could apply the gate at all — the residual the y780 round
                    // named and left open. Parsed identically (a bare presence flag) so
                    // one spelling means one thing across run-modes.
                    no_admin_read: rest.iter().any(|a| a == "--no-admin-read"),
                    // The lifecycle queries: the same two bare flags `--peer` parses.
                    session_lifecycle: rest.iter().any(|a| a == "--session-lifecycle"),
                    node_declaration: parse_pair(rest, "--node-declaration"),
                    // R2393 (§5.23 adminspace-write) — the write-side twin, the SAME
                    // bare presence flag `--peer` and `--storage-host` parse, so one
                    // spelling means one thing across every run-mode that hosts an
                    // adminspace. Absent = DENY (zenoh's `PermissionsConf` default).
                    // Until this round the router-hat's write permit was a hardcoded
                    // `Default` false with no flag to move it, so the config-write
                    // subscriber R2393 added could never apply anything.
                    config_write_permit: rest.iter().any(|a| a == "--config-write-permit"),
                    // §5.23 `adminspace-core` — the one value read above.
                    metadata: metadata.clone(),
                    connect_retry,
                    // R2159 (open-debt item 229) — resolved against the same
                    // column the peer arm uses: upstream's `connect` defaults
                    // are identical for `router` and `peer`
                    // (`defaults.rs:38-48`), which is what
                    // `CONNECT_MESH_DEFAULT` names, and `listen`'s are `Unique`
                    // across all three modes.
                    connect_phase: crate::runner::resolve_phase(
                        connect_timeout,
                        connect_exit,
                        wz::runtime_tokio::startup_phase::PhasePolicy::CONNECT_MESH_DEFAULT,
                    ),
                    listen_phase: crate::runner::resolve_phase(
                        listen_timeout,
                        listen_exit,
                        wz::runtime_tokio::startup_phase::PhasePolicy::LISTEN_DEFAULT,
                    ),
                    listen_retry: listen_retry
                        .unwrap_or(wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT),
                    tuning,
                    // R2089 (open-debt item 222) — what makes a stock client's
                    // `autoconnect: ["router"]` default reach a wz node at all.
                    scout_listen,
                    offer,
                    // R2112 (open-debt items 102 + 210) — zenoh
                    // `timestamping.enabled`, resolved by the forwarder against
                    // the `WhatAmI::Router` this run-mode announces.
                    timestamping,
                },
            );
        }
        #[cfg(not(feature = "router-hat-router"))]
        {
            let _ = router_hat_listen;
            eprintln!(
                "wz-ap-demo: --router-hat requires the `router-hat-router` feature \
                 (build: cargo build -p wz-ap-demo --features router-hat-router)"
            );
            return ExitCode::from(2);
        }
    }

    // R311y277 (§5.23 adminspace-config-hotreload ACTIVATION) — `--storage-host
    // <listen>` selects the storage-hosting mode: a bare-Session admin host that
    // live-spawns storages from a stock zenoh-pico client's config-writes and
    // reflects storage_manager Started in its plugins admin leg. Handled before the
    // single-session role parse. Opt-in behind `adminspace-config-hotreload`
    // (mirrors --router-hat): a build without it rejects the flag rather than
    // silently no-op'ing, so the catalog claim and the binary stay in lockstep.
    if let Some(storage_host_listen) = parse_pair(rest, "--storage-host") {
        // `--coop-engine`: the node on the zenoh API over the cooperative engine, its storage
        // manager a plugin of the node (docs/design/tokio-engine-exit.md, T9).
        #[cfg(feature = "engine-coop")]
        if coop_engine {
            return run_coop_storage_host_mode(crate::coop_storage_host::CoopStorageHost {
                listen: storage_host_listen,
                storage_dir: parse_pair(rest, "--storage-host-dir"),
                admin: crate::args::SessionAdminSpec {
                    read: !rest.iter().any(|a| a == "--no-admin-read"),
                    write: rest.iter().any(|a| a == "--config-write-permit"),
                    metadata: metadata.clone(),
                },
                plugins: parse_pair(rest, "--plugins"),
                cfg: parse_pairs(rest, "--cfg"),
                tuning,
                aggregation: !aggregation.is_empty(),
                uncarried: crate::coop_storage_host::uncarried_flags(rest),
            });
        }
        #[cfg(feature = "adminspace-config-hotreload")]
        return {
            // R311y497 — `--storage-volume <path.so>` (+ its config) dlopens a
            // storage volume. A config with no path is REPORTED rather than
            // ignored: it is an operator who asked for a dynamic volume and typed
            // one flag, and silence would leave the storages on `mem` with nothing
            // said about why.
            //
            // R2436 — both flags are REPEATABLE. A volume set is plural at the pin
            // (the storage manager's `volumes` field is a name-keyed object, not a
            // single record), and `parse_pair` keeps only the first occurrence, so
            // until this round a second `--storage-volume` vanished without a word.
            // Which config belongs to which volume is NOT decided here: a wz volume
            // declares its own id inside the `.so`, so the binding is done by
            // `args::bind_volume_configs` at the load site, once the ids exist.
            let volume_configs = parse_pairs(rest, "--storage-volume-config");
            let volume_paths = parse_pairs(rest, "--storage-volume");
            let dynamic_volume = if volume_paths.is_empty() {
                if !volume_configs.is_empty() {
                    eprintln!(
                        "wz-ap-demo: --storage-volume-config given without \
                         --storage-volume; no volume is loaded and the config is \
                         unused"
                    );
                }
                None
            } else {
                Some(crate::args::DynamicVolumeArgs {
                    paths: volume_paths,
                    configs: volume_configs,
                })
            };
            // R311y503 — the per-storage GC policy this host spawns storages
            // with. A malformed number is REPORTED and the default kept, rather
            // than parsed as `None` and silently ignored: an operator who typed
            // a retention policy must not get the 24-hour default in silence.
            let gc_ms = |flag: &str| -> Option<u64> {
                parse_pair(rest, flag).and_then(|v| match v.parse::<u64>() {
                    Ok(n) => Some(n),
                    Err(e) => {
                        eprintln!(
                            "wz-ap-demo: {flag} {v:?} is not a number ({e}); using the default"
                        );
                        None
                    }
                })
            };
            let storage_gc = crate::args::StorageGcArgs {
                period_ms: gc_ms("--storage-gc-period-ms"),
                lifespan_ms: gc_ms("--storage-gc-lifespan-ms"),
            };
            run_storage_host_mode(
                storage_host_listen,
                crate::runner::StorageHostOpts {
                    storage_dir: parse_pair(rest, "--storage-host-dir"),
                    dynamic_volume,
                    storage_gc,
                    // R311y812 (§5.23 adminspace-read) — the SAME bare presence flag
                    // `--peer` and `--router-hat` parse, so one spelling means one thing
                    // across every run-mode that hosts an adminspace.
                    no_admin_read: rest.iter().any(|a| a == "--no-admin-read"),
                    // R2374 (§5.23 adminspace-write) — and its write-side twin, the
                    // same spelling `--peer` parses. Absent = DENY, which is zenoh's
                    // `PermissionsConf` default; this host granted unconditionally
                    // until this round.
                    config_write_permit: rest.iter().any(|a| a == "--config-write-permit"),
                    // R2788 — the `plugins` section as JSON5 text, which a
                    // `--config` file's `plugins` key expands to.
                    plugins: parse_pair(rest, "--plugins"),
                    aggregation: aggregation.clone(),
                    // §5.23 `adminspace-core` — the one value read above.
                    metadata: metadata.clone(),
                    tuning,
                },
            )
        };
        #[cfg(not(feature = "adminspace-config-hotreload"))]
        {
            let _ = storage_host_listen;
            eprintln!(
                "wz-ap-demo: --storage-host requires the `adminspace-config-hotreload` feature \
                 (build: cargo build -p wz-ap-demo --features adminspace-config-hotreload)"
            );
            return ExitCode::from(2);
        }
    }

    // R121f — exactly one of --listen / --connect must be supplied.
    // The demo's session FSM role-start is hard-coded to one or
    // the other (Acceptor calls InboundStart on listen; Initiator
    // calls OutboundStart + LinkOpened on connect) — there is no
    // self-loopback configuration that would justify both.
    let listen_opt = parse_pair(rest, "--listen");
    let connect_opt = parse_pair(rest, "--connect");
    // R311y428 — `--scout` is a THIRD way to reach the same Initiator role:
    // the connect locator is DISCOVERED by active multicast scouting instead of
    // given on argv. It is therefore resolved into `connect_opt` below, before
    // the role match, rather than modelled as another node kind — scouting is
    // pre-session locator resolution (docs/scouting-fsm.md), and everything
    // downstream of the resolved string is the ordinary one-shot Initiator.
    let scout_requested = rest.iter().any(|a| a == "--scout");
    let scout_budget_ms: Option<u64> = match parse_pair(rest, "--scout-timeout-ms") {
        Some(raw) => match raw.parse::<u64>() {
            Ok(0) => {
                eprintln!(
                    "wz-ap-demo: --scout-timeout-ms must be > 0 (it is the TOTAL \
                     discovery budget; 0 would emit no Scout at all)"
                );
                return ExitCode::from(2);
            }
            Ok(ms) => Some(ms),
            Err(e) => {
                eprintln!("wz-ap-demo: --scout-timeout-ms {raw:?} is not a u64: {e}");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    if scout_budget_ms.is_some() && !scout_requested {
        eprintln!("wz-ap-demo: --scout-timeout-ms requires --scout");
        return ExitCode::from(2);
    }
    // R311y845 — WHERE to look, the argv form of zenoh's
    // `scouting/multicast/{address,interface,ttl}`. Same precondition as
    // `--scout-timeout-ms` above and for the same reason: a scouting socket
    // named by a node that is not scouting is an instruction that reaches
    // nothing, and silence there loses a setting the operator typed.
    let scout_socket = match crate::args::parse_scout_socket(rest) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("wz-ap-demo: {msg}");
            return ExitCode::from(2);
        }
    };
    // `--scout-listen` on the one-shot client: the direction that
    // ANSWERS Scouts, which the genuine client does by default
    // (`scouting/multicast/listen`). It qualifies the same three socket flags as
    // `--scout` does, and it has no meaning on an acceptor (`--listen`), which
    // is not a client and has its own answering paths (`--peer`, `--router-hat`).
    let scout_listen_requested = rest.iter().any(|a| a == "--scout-listen");
    if scout_socket != crate::args::ScoutSocketArgs::default()
        && !scout_requested
        && !scout_listen_requested
    {
        eprintln!(
            "wz-ap-demo: --scout-addr / --scout-iface / --scout-ttl require --scout \
             or --scout-listen"
        );
        return ExitCode::from(2);
    }
    if scout_listen_requested && listen_opt.is_some() {
        eprintln!(
            "wz-ap-demo: --scout-listen answers as a client; an acceptor (--listen) \
             does not take it (use --peer or --router-hat to be discoverable)"
        );
        return ExitCode::from(2);
    }
    #[cfg(not(feature = "scouting-responder"))]
    if scout_listen_requested {
        eprintln!(
            "wz-ap-demo: --scout-listen requires the `scouting-responder` \
             build feature (build: cargo build -p wz-ap-demo --features \
             scouting-responder)"
        );
        return ExitCode::from(2);
    }
    if scout_requested && (listen_opt.is_some() || connect_opt.is_some()) {
        eprintln!(
            "wz-ap-demo: --scout is mutually exclusive with --listen / --connect \
             (it DISCOVERS the locator --connect would have named; an acceptor \
              has nothing to discover)"
        );
        return ExitCode::from(2);
    }
    // §5.23 `adminspace-core` — the admin space this single-session node hosts on
    // its own session (`--config-queryable`), read and refused BEFORE a scout
    // goes out or a link opens: a run that cannot host it says so by name rather
    // than coming up without the keys the operator asked it to answer.
    let single_session_flag = if listen_opt.is_some() {
        "--listen"
    } else if scout_requested {
        "--scout"
    } else {
        "--connect"
    };
    #[cfg(feature = "engine-coop")]
    let admin_on_coop = coop_engine;
    #[cfg(not(feature = "engine-coop"))]
    let admin_on_coop = false;
    let admin_host =
        match crate::args::session_admin_spec(rest, single_session_flag, metadata, admin_on_coop) {
            Ok(spec) => spec,
            Err(message) => {
                eprintln!("wz-ap-demo: {message}");
                return ExitCode::from(2);
            }
        };

    // env_logger reads RUST_LOG (defaults to off). The integration
    // test fixture (R121c) sets RUST_LOG=info to surface subscriber-
    // dispatch / session-FSM transitions in the child stderr capture.
    //
    // R311y428 — initialised HERE (was: after the whole argv parse, just before
    // the banner) because `--scout` LOGS ITS WITNESS — the locator a peer's
    // Hello advertised — and that happens before the role exists. Measured, not
    // reasoned: with the init still downstream, a real `--scout` run against
    // zenohd discovered and dialed the right locator while emitting NO scouting
    // line at all, so a test asserting on that line would have been asserting on
    // a line the binary could never print. Still exactly ONE init on this path:
    // the `--router` / `--peer` / `--router-hat` / `--storage-host` modes return
    // upstream of this point and keep their own (a second call panics).
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    eprintln!("{ABOUT}");

    // Optional `--zid <hex>`: pin the single-session node's zid. Without it the
    // node draws a random one (R2885, below), so two session nodes behind one
    // router no longer collide by default; a pinned zid is for a test that needs
    // to know the identity in advance.
    //
    // R311y428 — parsed HERE (was: just before the run_demo call) because
    // `--scout` puts this identity on the wire in its Scout frame, which is
    // emitted before the session role exists.
    let zid_override: Option<Vec<u8>> = match parse_pair(rest, "--zid") {
        Some(h) => match parse_zid_hex(&h) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                eprintln!("wz-ap-demo: --zid {e}");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // R2885 (open-debt item 825) — the node's identity, resolved ONCE: the
    // configured `--zid`, else a random one, as upstream draws one. The Scout
    // frame, the reconnect's re-scout, the advanced publisher's source id and
    // the session handshake all announce THIS value, so they name one node.
    // Until R2885 each fell back to the constant `01020304` on its own, which
    // agreed only because it was a constant, and made two wz clients of one
    // router the same node.
    let node_zid: Vec<u8> = match crate::args::resolve_node_zid(zid_override) {
        Ok(zid) => zid,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };

    // Build the multi-thread runtime explicitly so the spawned
    // writer task (link_pipeline) + the background publisher / query /
    // declare tasks run on worker threads alongside the drive_session
    // poll loop. The outbound `TcpWriteDriver` is a non-blocking channel
    // enqueue (no `block_on`), so this flavor is for task concurrency,
    // not a block_on-deadlock workaround.
    //
    // R311y428 — built HERE (was: after the argv parse, just before the
    // `run_demo` block_on) because `--scout` needs an async context BEFORE the
    // role exists — the locator it discovers IS the Initiator's connect target.
    // The same runtime drives `run_demo` below, so this is a move, not a second
    // runtime. The only observable reordering is that a runtime-build failure
    // now precedes the eager keyexpr validation; both are startup rejections
    // with distinct messages.
    let runtime = match build_demo_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
            return ExitCode::from(1);
        }
    };

    // R311y428 — `--scout` resolves the Initiator's locator by ACTIVE multicast
    // scouting; from here on the two paths are indistinguishable, which is the
    // point (a scouted locator is dialed by the same one-shot Initiator code as
    // an argv one).
    // On the cooperative engine `--scout` is the session's own lookup, stated in its
    // configuration (`coop_demo::Lookup`): no locator is found for it before it opens.
    #[cfg(feature = "engine-coop")]
    let looks_up = scout_requested && coop_engine;
    #[cfg(not(feature = "engine-coop"))]
    let looks_up = false;
    let connect_opt = if scout_requested && !looks_up {
        let budget_ms = scout_budget_ms.unwrap_or(DEFAULT_SCOUT_BUDGET_MS);
        match resolve_scouted_locator(
            &runtime,
            node_zid.clone(),
            budget_ms,
            &scout_socket,
            &tuning.policy,
        ) {
            Ok(locator) => Some(locator),
            Err(code) => return code,
        }
    } else {
        connect_opt
    };
    // R311pw — `--reconnect` is a presence flag (no value): it opts the
    // Initiator into the long-lived reconnect-supervised lifecycle. It is
    // meaningful ONLY with `--connect` (pico AUTO_RECONNECT is client-only);
    // pairing it with `--listen` is a usage error, rejected below.
    let reconnect = rest.iter().any(|a| a == "--reconnect");
    // R311y372 / R311y433 — the two transport-MODE presence flags an Initiator
    // may offer on its InitSyn. R311y435 REMOVED the rejection of their
    // combination. The chain of reasons is worth keeping straight: y433 rejected
    // the pair as having "no coherent cross-impl wire meaning", which y434 showed
    // was true only of a wz defect (wz wrapped compression outside the lean
    // encode; zenoh's lean transport ignores the negotiated wrap). y434 fixed the
    // defect and kept the rejection for a NARROWER, purely local reason —
    // session_open had one entrypoint per MODE and none staged both offers — and
    // named widening it as the next slice. That slice is y435:
    // `initiate_and_open_session_with_staging` takes the SET, so both flags now
    // compose here exactly as they do upstream, and `runner::initiator_offer`
    // builds the offer.
    let lowlatency = rest.iter().any(|a| a == "--lowlatency");
    let compression = rest.iter().any(|a| a == "--compression");
    // R2087 (open-debt item 506) — `--qos` reaches the SINGLE-session open too.
    // It has selected the aggregated (`--max-links > 1`) QoS path since R311y218
    // and been a no-op here, which is what made
    // `transport/unicast/qos/enabled` a honoured key with no wire sink: the
    // reader expanded it into this flag and the flag reached nothing. Parsed
    // feature-uniformly, like its two siblings above — `initiator_offer` is
    // where a build without `transport-qos` drops it.
    let qos = rest.iter().any(|a| a == "--qos");
    // The qos x lowlatency exclusivity, refused BEFORE anything is dialled. The
    // rule itself lives in `runner::exclusive_modes`, which `initiator_offer`
    // reads as well, so the argv path and the library-facing seam cannot drift
    // apart; what this call site adds is WHERE it is noticed — a usage error
    // that costs a peer a connection is a usage error reported late.
    if let Err(msg) = crate::runner::exclusive_modes(qos, lowlatency) {
        eprintln!("wz-ap-demo: {msg}");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // R311y505 — `--shm` presence flag: offer the SHM establishment UNIT ext
    // (id 0x2) on the InitSyn. Presence-parsed like its two siblings.
    let shm = rest.iter().any(|a| a == "--shm");
    let role: Role = match (listen_opt, connect_opt) {
        (Some(_), None) if reconnect => {
            eprintln!(
                "wz-ap-demo: --reconnect requires --connect (an acceptor has no \
                 client reopen-task model; pico Z_FEATURE_AUTO_RECONNECT is client-only)"
            );
            eprintln!();
            print_usage();
            return ExitCode::from(2);
        }
        (Some(addr), None) => Role::Acceptor {
            listen: addr,
            // R311y375 — the cert-chain + private-key PEM paths a `tls/...` --listen
            // PRESENTS (the accept mirror of the Initiator's --tls-ca). Read here,
            // applied only on the one-shot accept path (establish_link /
            // build_accept_config); `None` for a non-tls listen.
            tls_cert: parse_pair(rest, "--tls-cert"),
            tls_key: parse_pair(rest, "--tls-key"),
            // R311y401 — the cert-chain + private-key PEM paths a `quic/...` --listen
            // PRESENTS (the QUIC twin of --tls-cert/--tls-key; SEPARATE flags since the
            // demo builds QUIC's own server config (TLS-1.3 + ALPN hq-29) from them,
            // the cert PEM itself being interchangeable). Applied only on the one-shot
            // accept path; `None` for a non-quic listen.
            quic_cert: parse_pair(rest, "--quic-cert"),
            quic_key: parse_pair(rest, "--quic-key"),
            // R311y505 — the accept-side SHM offer. Same presence flag as the dial
            // side; on this side it is what makes a false positive VISIBLE, because
            // only a zenohd that DIALS puts a real zenoh `Shm` ext in front of wz's
            // decoder.
            shm,
        },
        // R2099 (open-debt item 512, the `connect/endpoints` residue) — an
        // endpoint LIST, the shape the mesh run-modes' `--connect` has always
        // had. A stock document's `connect/endpoints` is a list; this arm used to
        // receive only its first member because the expansion emitted only that.
        // An all-empty value (`--connect ""`, or nothing but commas) is a usage
        // error refused HERE rather than surfaced later as a dial failure that
        // names an empty locator.
        (None, Some(addr)) if crate::args::split_endpoint_list(&addr).is_empty() => {
            eprintln!("wz-ap-demo: --connect {addr:?} names no endpoint to dial");
            eprintln!();
            print_usage();
            return ExitCode::from(2);
        }
        (None, None) if !looks_up => {
            eprintln!("wz-ap-demo: exactly one of --listen / --connect is required");
            eprintln!();
            print_usage();
            return ExitCode::from(2);
        }
        (None, connect) => Role::Initiator {
            // A client that looks its node up states no endpoint.
            connect: connect
                .map(|addr| crate::args::split_endpoint_list(&addr))
                .unwrap_or_default(),
            reconnect,
            // R311y365 — the root-CA PEM path for a `tls/...` --connect (verified
            // against server name `localhost`). Read here, applied only on the
            // one-shot dial path (establish_link); `None` for a non-tls connect.
            tls_ca: parse_pair(rest, "--tls-ca"),
            // The certificate a `tls/...` --connect presents when the listener asks for one.
            tls_connect: crate::args::TlsConnectIdentity::from_args(rest),
            // R311y366 — root-CA PEM path for a `quic/...` --connect (QUIC sibling
            // of --tls-ca; verified against server name `localhost`).
            quic_ca: parse_pair(rest, "--quic-ca"),
            // R311y369 — keyexpr namespace prefix for outbound publishes.
            namespace: parse_pair(rest, "--namespace"),
            // R2087 — `--qos` presence flag: offer the QoS UNIT ext (0x1) on the
            // InitSyn. Exclusive with `--lowlatency`, refused above.
            qos,
            // R311y372 — `--lowlatency` presence flag: offer the lowlatency
            // transport on the InitSyn (mirror of `--reconnect` presence parsing).
            lowlatency,
            // R311y433 — `--compression` presence flag: offer Z_EXT_COMPRESSION
            // (0x6) on the InitSyn, so a peer that also offers it negotiates the
            // per-batch lz4 wrap. Exclusive with `--lowlatency` (guard arm above).
            compression,
            // R311y505 — `--shm` presence flag: offer the SHM establishment UNIT
            // ext (0x2). A peer that does not reflect it leaves SHM off, which is
            // exactly what a real zenohd does (its Shm is a ZBuf ext, a different
            // eid), so the capability resolves to disabled and the link is
            // unaffected.
            shm,
            // R2376 — retain the reopen PLAN when this endpoint was DISCOVERED
            // rather than typed. `--scout` above replaced `connect_opt` with the
            // one locator a Hello advertised, and from there the supervisor
            // could only re-dial that address; pico re-scouts instead
            // (`_z_open`'s no-locator branch). Built only for `--reconnect`,
            // because a one-shot open never reopens and would retain a plan
            // nothing reads.
            rescout: (scout_requested && reconnect && !looks_up).then(|| {
                crate::args::RescoutPlan {
                    // Path-qualified rather than via the `use` at the top of this
                    // file: that import is `scouting-active`-gated, while this
                    // construction is feature-uniform like every other field of the
                    // variant (the flag PARSES in both builds and only its
                    // execution is gated — `resolve_scouted_locator`).
                    zid: node_zid.clone(),
                    socket: scout_socket.clone(),
                }
            }),
            // Item 751 — `--gateway-south`, which a one-shot client's session
            // carries to its Open; refused above on a `--reconnect` or `--scout`
            // run, so those carry the `auto` preset.
            south_partition: south_partition.clone(),
        },
        (Some(_), Some(_)) => {
            eprintln!("wz-ap-demo: --listen and --connect are mutually exclusive");
            eprintln!();
            print_usage();
            return ExitCode::from(2);
        }
    };

    // R121e — the demo accepts subscriber-only, publisher-only,
    // OR both. The argument-validation matrix:
    //
    //   --key alone                       → subscriber mode (R121d).
    //   --publish + --value (no --key)    → publisher mode (R121e).
    //   --key + --publish + --value       → bidirectional mode
    //                                       (useful for loopback /
    //                                       echo scenarios).
    //   none of the above                 → reject (exit 2) — running
    //                                       the demo with no AP-layer
    //                                       behaviour does nothing
    //                                       observable.
    //   --publish without --value         → reject (exit 2) — the
    //                                       payload is mandatory once
    //                                       a publisher key is set.
    let key_opt = parse_pair(rest, "--key");
    let publish_opt = parse_pair(rest, "--publish");
    let value_opt = parse_pair(rest, "--value");
    // R219 — `--delete <keyexpr>` opts the demo into the
    // delete-keyexpr publisher mode: each burst tick emits a
    // `Frame[Push(MsgDel)]` instead of `Frame[Push(MsgPut(payload))]`.
    // Mutually exclusive with --publish (the two are distinct
    // application semantics; a publisher emits either Puts or
    // Deletes, not both, on a single run).
    let delete_opt = parse_pair(rest, "--delete");
    // R121g — `--declare-id <N>` opts the publisher into the
    // DECLARE-aliased path: send one `Declare(DeclKexpr(N, suffix))`
    // before the burst, then emit aliased Pushes carrying only
    // `id=N`. Defaults to None (literal-keyexpr path, R121e shape).
    // R219 — meaningful when EITHER --publish OR --delete is set.
    let declare_id_opt = parse_pair(rest, "--declare-id");
    // R121j-5c-e2e-demo — queryable / query CLI surface.
    // --queryable + --reply registers an inbound Request(Query) callback
    // that emits one Put-form Reply with the --reply payload. --query
    // emits a single outbound Request(Query) on the given keyexpr once
    // the session reaches Established (mirror of --publish timing
    // gate). Both are independent of --key / --publish; one demo
    // instance can act simultaneously as publisher + queryable + query
    // emitter if the corresponding argv combination is supplied.
    let queryable_opt = parse_pair(rest, "--queryable");
    let reply_opt = parse_pair(rest, "--reply");
    let query_opt = parse_pair(rest, "--query");
    // R311y481 — `--reply-err <text>` makes the queryable answer an ERR-form
    // Reply instead of `--reply`'s OK Put-form one. Mutually exclusive with
    // `--reply` (rejected below): a queryable answers one Query with one arm.
    let reply_err_opt = parse_pair(rest, "--reply-err");
    // R311y481 — `--query-params <params>` puts URL-style selector parameters on
    // the outbound Query body (`Q_P` flag + slice), and `--query-attachment
    // <k>=<v>[,…]` puts a kv-pair attachment on its ext 0x05. Both feature-uniform
    // (always parsed); see `QueryEmitSpec` for why the inertness is decided
    // downstream rather than here.
    let query_params_opt = parse_pair(rest, "--query-params");
    let query_attachment_opt = parse_pair(rest, "--query-attachment");
    // R311y481 — `--query-after-ms <ms>` holds the one-shot Query that long after
    // Established, so a foreign queryable has time to finish declaring. A
    // malformed value is a HARD error rather than a silent None, for the reason
    // `--liveliness-get-after-ms` rejects: an ordering knob that quietly does
    // nothing leaves the Query firing at t=0, which is the exact race it exists to
    // remove -- and the proof would then go green only when the timing happened to
    // work, i.e. flakily.
    let query_after_ms: Option<u64> = match parse_pair(rest, "--query-after-ms") {
        Some(s) => match s.trim().parse::<u64>() {
            Ok(ms) => Some(ms),
            Err(_) => {
                eprintln!("wz-ap-demo: --query-after-ms expects milliseconds, got '{s}'");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // liveliness-get — optional `--liveliness-get <keyexpr>` issues one
    // CURRENT liveliness snapshot Interest once Established and logs each
    // reply + the terminating final. Reply-consuming "get" surface on the
    // declaration plane (sibling of --query on the Request plane).
    let liveliness_get_opt = parse_pair(rest, "--liveliness-get");
    // R311y353 — `--liveliness-get-after-ms <ms>` holds the get that long after
    // Established, so a foreign token holder has time to declare. A malformed
    // value is a HARD error rather than a silent None, for the same reason
    // `--publish-after-ms` rejects: an ordering knob that quietly does nothing
    // leaves the get firing at t=0, which is the exact race it exists to remove
    // -- and the proof would go green on an empty snapshot only when the timing
    // happened to work, i.e. flakily.
    let liveliness_get_after_ms: Option<u64> = match parse_pair(rest, "--liveliness-get-after-ms") {
        Some(s) => match s.trim().parse::<u64>() {
            Ok(ms) => Some(ms),
            Err(_) => {
                eprintln!("wz-ap-demo: --liveliness-get-after-ms expects milliseconds, got '{s}'");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // R121k-5 / R311oy — declare emit + remote-declare callback CLI surface.
    // The low-level `--declare-subscriber` / `--declare-queryable` raw-emit
    // hooks were retired: `--key` / `--queryable` now declare a ROUTED
    // subscriber / queryable through the real `Session::declare_{subscriber,
    // queryable}` path (R311ou / R311ow), which is the production declare path.
    // `--declare-token` stays — it IS the high-level `Session::declare_token`
    // (RAII liveliness token), not a low-level wire-emit hook.
    let declare_token_opt = parse_pair(rest, "--declare-token");
    // R280 — optional `--liveliness-subscribe <keyexpr>` registers a
    // liveliness subscriber on the literal keyexpr pattern. Emits one
    // outbound Interest once Established and logs every matching peer
    // DeclToken / UndeclToken sample to stderr.
    // R311y791 — REPEATABLE: one subscriber per occurrence, all on this one
    // session, in argv order.
    let liveliness_subscribe_opt = parse_pairs(rest, "--liveliness-subscribe");
    // R311ph — `--liveliness-subscribe-history` declares the liveliness
    // subscriber with `history = true` (replay current alive tokens on
    // subscription), so an observer is order-independent of token declare time.
    let liveliness_subscribe_history = rest.iter().any(|a| a == "--liveliness-subscribe-history");
    // R311y791 — `--liveliness-subscribe-on-sample <keyexpr>` declares one MORE
    // liveliness subscriber, from inside the first one's callback, once a Put
    // has proven the session already knows a token.
    let liveliness_subscribe_on_sample = parse_pair(rest, "--liveliness-subscribe-on-sample");
    // R311y775 — `--querier-matching-log <keyexpr>` declares a Querier plus a
    // `Querier::declare_matching_listener` on that keyexpr. The QUERYABLE-plane
    // twin of `--matching-log`; valued rather than bare because a querier carries
    // its own keyexpr and does not ride the publisher. Not cfg-gated, on the same
    // terms as `--matching-log`: the OFF build must reach the typed reject.
    let querier_matching_log_opt = parse_pair(rest, "--querier-matching-log");
    // R311y798 — `--querier-matching-all-complete`, a bare companion that adds
    // an AllComplete-targeted TWIN querier on the very same keyexpr. Bare, so
    // the two cannot differ in the keyexpr; see the field doc for why that
    // matters to the fixture.
    let querier_matching_all_complete = rest.iter().any(|a| a == "--querier-matching-all-complete");
    if querier_matching_all_complete && querier_matching_log_opt.is_none() {
        eprintln!(
            "wz-ap-demo: --querier-matching-all-complete decorates \
             --querier-matching-log; pass --querier-matching-log <keyexpr>"
        );
        return ExitCode::from(2);
    }
    // R311y442 — `--advanced-subscribe <keyexpr>` declares an AdvancedSubscriber
    // whose STARTUP HISTORY GET asks every matching publisher's `@adv` cache for
    // the samples it published before this subscriber existed. `--history-max <N>`
    // caps that GET (`_max=N`). Feature-uniform parse (the `namespace` idiom): the
    // flags always parse, and `install_session_handles` reports the inert case on a
    // build without the `advanced` feature.
    let advanced_subscribe_opt = parse_pair(rest, "--advanced-subscribe");
    let advanced_history_max: Option<usize> = match parse_pair(rest, "--history-max") {
        Some(s) => match s.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => {
                eprintln!("wz-ap-demo: --history-max must be a usize (got {s:?})");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    let advanced_history_max_age: Option<f64> = match parse_pair(rest, "--history-max-age") {
        Some(s) => match s.parse::<f64>() {
            Ok(n) if n.is_finite() && n > 0.0 => Some(n),
            _ => {
                eprintln!("wz-ap-demo: --history-max-age must be a positive f64 (got {s:?})");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // R311y443 — `--advanced-recovery` arms the SAMPLE-DRIVEN retransmission
    // trigger on that subscriber: a forward gap in a source's sequence numbers
    // is buffered and back-filled by an `_sn=last+1..` GET against that source's
    // `@adv` cache, instead of being reported as a Miss and delivered past.
    //
    // Sample-driven ONLY — no periodic re-ask, no heartbeat listener — and that
    // is what makes it a usable proof vehicle rather than just a feature switch.
    // wz has three recovery triggers and upstream's `z_advanced_pub` oracle emits
    // a 500 ms heartbeat beacon, so a subscriber with all three armed recovers a
    // gap without telling you WHICH trigger did it. With only the gap trigger
    // live, a recovered sample is attributable to the gap that preceded it.
    let advanced_recovery = rest.iter().any(|a| a == "--advanced-recovery");
    // R311y444 — the HEARTBEAT trigger, armed separately so the two triggers stay
    // distinguishable (they issue different selectors; see the field doc).
    let advanced_recovery_heartbeat = rest.iter().any(|a| a == "--advanced-recovery-heartbeat");
    if advanced_recovery_heartbeat && !advanced_recovery {
        eprintln!(
            "wz-ap-demo: --advanced-recovery-heartbeat requires --advanced-recovery \
             (the heartbeat trigger lives inside RecoveryConfig; without recovery it \
             would arm nothing)"
        );
        return ExitCode::from(2);
    }
    // The ceiling on `--advanced-recovery-periodic`, one hour. Far above any
    // plausible re-ask cadence and far below the u64::MAX that reads as armed
    // while never firing (R311y447-review).
    const PERIODIC_MAX_MS: u64 = 3_600_000;
    // R311y447 — the PERIODIC trigger, armed separately for the same reason as the
    // heartbeat one. It takes a PERIOD rather than being a bare switch because the
    // period is the observable: periodic emits the same OPEN `_sn=last+1..`
    // selector sample-driven does, so what distinguishes it is that it asks on a
    // cadence with no gap to explain the ask, and a fixture must know the cadence.
    let advanced_recovery_periodic_ms: Option<u64> =
        match parse_pair(rest, "--advanced-recovery-periodic") {
            Some(s) => match s.parse::<u64>() {
                Ok(0) => {
                    eprintln!(
                        "wz-ap-demo: --advanced-recovery-periodic must be > 0 \
                         (the runtime clamps a 0 ms period to 1 ms, i.e. a GET storm)"
                    );
                    return ExitCode::from(2);
                }
                // R311y447-review (REVIEWER 3) — the SYMMETRIC guard. The 0 case
                // is rejected because a degenerate period misrepresents the armed
                // state, and the top end does exactly the same thing from the
                // other side: `Duration::from_millis(u64::MAX)` survives the
                // runtime's `.max(1)` clamp (advanced_subscriber.rs:1516) as a
                // ~584-million-year sleep, so the declare marker reports the
                // trigger ARMED while its behaviour is identical to unarmed. The
                // ceiling is the run window a fixture could plausibly use; past
                // it, "armed" is a claim the process will never honour.
                Ok(n) if n > PERIODIC_MAX_MS => {
                    eprintln!(
                        "wz-ap-demo: --advanced-recovery-periodic {n} ms exceeds the \
                         {PERIODIC_MAX_MS} ms ceiling; a period no run will reach \
                         reports the trigger as armed while it never fires"
                    );
                    return ExitCode::from(2);
                }
                Ok(n) => Some(n),
                Err(_) => {
                    eprintln!(
                        "wz-ap-demo: --advanced-recovery-periodic must be a u64 \
                         millisecond period (got {s:?})"
                    );
                    return ExitCode::from(2);
                }
            },
            None => None,
        };
    if advanced_recovery_periodic_ms.is_some() && !advanced_recovery {
        eprintln!(
            "wz-ap-demo: --advanced-recovery-periodic requires --advanced-recovery \
             (the periodic trigger lives inside RecoveryConfig; without recovery it \
             would arm nothing)"
        );
        return ExitCode::from(2);
    }
    // R2617 — the two triggers are now MUTUALLY EXCLUSIVE, and the demo has to
    // say so at the flag layer because the type no longer lets the runner
    // express the pair. This is not a new restriction on the legs: this file's
    // own runner comment already recorded that "the legs arm exactly one, which
    // is what keeps a recovery GET attributable to the trigger under test" --
    // it was a convention the API did not enforce, and upstream enforces it
    // (`zenoh-ext/src/advanced_subscriber.rs` @ `// NOTE: API does not allow both heartbeat and periodic_queries`).
    // Refusing beats silently picking one: a leg that asked for both would
    // otherwise measure a trigger it did not name.
    if advanced_recovery_heartbeat && advanced_recovery_periodic_ms.is_some() {
        eprintln!(
            "wz-ap-demo: --advanced-recovery-heartbeat and \
             --advanced-recovery-periodic are mutually exclusive (they are two \
             triggers for the same recovery GET, and RecoveryConfig makes the \
             pair unrepresentable, as zenoh-ext does); arm exactly one"
        );
        return ExitCode::from(2);
    }
    // R311y442 — `--advanced-publish <keyexpr>` is the ANSWERING half: a wz
    // AdvancedPublisher whose `@adv` cache a FOREIGN advanced subscriber drains.
    // `--cache-max` sets the ring depth, `--advanced-publish-count` the burst size.
    let advanced_publish_opt = parse_pair(rest, "--advanced-publish");
    let advanced_cache_max: Option<usize> = match parse_pair(rest, "--cache-max") {
        Some(s) => match s.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => {
                eprintln!("wz-ap-demo: --cache-max must be a usize (got {s:?})");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // Cloned here because `value_opt` is MOVED into `publisher_spec` further down;
    // `--value` is shared between the plain and the advanced publisher.
    let advanced_publish_value = value_opt.clone();
    let advanced_publish_count: usize = match parse_pair(rest, "--advanced-publish-count") {
        Some(s) => match s.parse::<usize>() {
            Ok(n) => n,
            Err(_) => {
                eprintln!("wz-ap-demo: --advanced-publish-count must be a usize (got {s:?})");
                return ExitCode::from(2);
            }
        },
        None => 5,
    };
    // R311y444 — `--advanced-publish-heartbeat <ms>` arms the publisher's last-sn
    // BEACON. Parsed as its own flag rather than folded into `--advanced-publish`
    // because its ABSENCE is load-bearing: the control twin of the beacon leg is
    // the same argv minus this flag, so a default that armed it would make the
    // two legs indistinguishable.
    let advanced_publish_heartbeat_ms: Option<u64> =
        match parse_pair(rest, "--advanced-publish-heartbeat") {
            Some(s) => match s.parse::<u64>() {
                Ok(0) => {
                    eprintln!(
                        "wz-ap-demo: --advanced-publish-heartbeat must be > 0 ms \
                         (0 would spin the beacon loop)"
                    );
                    return ExitCode::from(2);
                }
                Ok(n) => Some(n),
                Err(_) => {
                    eprintln!(
                        "wz-ap-demo: --advanced-publish-heartbeat must be a u64 \
                         millisecond period (got {s:?})"
                    );
                    return ExitCode::from(2);
                }
            },
            None => None,
        };
    // R311y444-review (REVIEWER 3) — the sibling guard. `--advanced-publish-heartbeat`
    // arms a beacon ON the advanced publisher, so without `--advanced-publish` it
    // has nothing to arm. Rejected rather than ignored, matching this file's own
    // convention for `--value` without a publisher flag ("rejected to surface
    // mis-wired argv") and its twin `--advanced-recovery-heartbeat` above. The
    // first version of this round guarded one of the two new flags and not the
    // other, in a single commit.
    if advanced_publish_heartbeat_ms.is_some() && advanced_publish_opt.is_none() {
        eprintln!(
            "wz-ap-demo: --advanced-publish-heartbeat requires --advanced-publish \
             (the beacon rides the advanced publisher; without one it arms nothing)"
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // R311y445 — `--group-join <group>`: join a zenoh-ext GROUP. The member id is
    // its own flag because it is the literal a FOREIGN peer prints in its view
    // listing, so a fixture must be able to pin it rather than grep for whatever
    // zid the demo happened to get.
    let group_join_opt = parse_pair(rest, "--group-join");
    let group_member_id_opt = parse_pair(rest, "--group-member-id");
    let group_lease_secs: Option<u64> = match parse_pair(rest, "--group-lease-secs") {
        Some(s) => match s.parse::<u64>() {
            Ok(0) => {
                eprintln!(
                    "wz-ap-demo: --group-lease-secs must be > 0 (a 0 lease expires instantly)"
                );
                return ExitCode::from(2);
            }
            Ok(n) => Some(n),
            Err(_) => {
                eprintln!("wz-ap-demo: --group-lease-secs must be a u64 (got {s:?})");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // The sibling guard, per R311y444-review: a flag that configures a mode is
    // rejected without that mode rather than silently ignored.
    for (flag, present) in [
        ("--group-member-id", group_member_id_opt.is_some()),
        ("--group-lease-secs", group_lease_secs.is_some()),
    ] {
        if present && group_join_opt.is_none() {
            eprintln!(
                "wz-ap-demo: {flag} requires --group-join (without a group there is \
                 no member to configure)"
            );
            eprintln!();
            print_usage();
            return ExitCode::from(2);
        }
    }
    let on_remote_sub_log = rest.iter().any(|a| a == "--on-remote-subscriber-log");
    let on_remote_q_log = rest.iter().any(|a| a == "--on-remote-queryable-log");
    let on_remote_l_log = rest.iter().any(|a| a == "--on-remote-liveliness-log");
    // R121j-6-e2e — initiator-side ReplyRegistry log flags. Both
    // require --query (the rid is bound to the outbound Query the
    // demo emits; without that there is no z_get to consume replies
    // for). Reject explicitly so a mis-wired argv (`--on-query-reply-log`
    // on a queryable-side process) surfaces here rather than silently
    // installing an unreachable callback.
    let on_query_reply_log = rest.iter().any(|a| a == "--on-query-reply-log");
    let on_query_final_log = rest.iter().any(|a| a == "--on-query-final-log");
    // R263 — optional --query-timeout-ms <N> is the outbound Query's
    // timeout, so a peer that never replies surfaces the demo's on_final
    // callback within N + driver-loop-tick wall time. Default 0 is the
    // library default an application query gets.
    let query_timeout_ms_opt = parse_pair(rest, "--query-timeout-ms");
    let query_timeout_ms: u32 = match query_timeout_ms_opt {
        Some(s) => match s.parse::<u32>() {
            Ok(n) => n,
            Err(_) => {
                eprintln!("wz-ap-demo: --query-timeout-ms must be a u32 (got {s:?})",);
                return ExitCode::from(2);
            }
        },
        None => 0,
    };
    // R270 — optional --sweep-cadence-ms <N> sets the R264 sweep_task
    // tick period. Must be > 0 (0 would be a busy loop); default 100
    // matches the pre-R270 hardcoded constant. R264 carry closed here:
    // the cadence is now a CLI-tunable knob rather than a literal at
    // the sleep call site, so wall-time-bounded tests + topology-
    // specific tuning have a first-class entry point.
    let sweep_cadence_ms_opt = parse_pair(rest, "--sweep-cadence-ms");
    let sweep_cadence_ms: u32 = match sweep_cadence_ms_opt {
        Some(s) => match s.parse::<u32>() {
            Ok(0) => {
                eprintln!("wz-ap-demo: --sweep-cadence-ms must be > 0 (0 would busy-loop)",);
                return ExitCode::from(2);
            }
            Ok(n) => n,
            Err(_) => {
                eprintln!("wz-ap-demo: --sweep-cadence-ms must be a u32 (got {s:?})",);
                return ExitCode::from(2);
            }
        },
        None => 100,
    };
    // The refusal guards a TYPED command line against mis-wiring: an
    // argv that names a role and no work is more likely a dropped flag than an
    // intent. A node DESCRIBED by a `--config` document is not that: a document
    // with a `mode` and endpoints and nothing else is a whole node, and zenohd
    // runs it as one — a client that holds its session until signalled. Such a
    // run drives the session through the same steady state as any other and
    // ends on the shutdown signal.
    if !from_document
        && key_opt.is_none()
        && publish_opt.is_none()
        && delete_opt.is_none()
        && queryable_opt.is_none()
        && query_opt.is_none()
        && declare_token_opt.is_none()
        && liveliness_subscribe_opt.is_empty()
        && liveliness_get_opt.is_none()
        && !on_remote_sub_log
        && !on_remote_q_log
        && !on_remote_l_log
        // R311y442 — `--advanced-subscribe` is a standalone role like `--key`:
        // it declares a subscriber and drains the publishers' `@adv` caches, so
        // a demo carrying only this flag has real work to do.
        && advanced_subscribe_opt.is_none()
        && advanced_publish_opt.is_none()
        // R311y445 — `--group-join` is a standalone role too: joining a group
        // declares an event subscriber, a per-member queryable and a keep-alive
        // beacon, which is exactly the work a foreign group peer observes.
        && group_join_opt.is_none()
        // R311y775 — `--querier-matching-log` is a standalone role: it declares a
        // Querier plus a matching listener and emits the QUERYABLES Interest that
        // makes the watch work behind a router. A demo carrying only this flag
        // has real work to do, and leaving it out of this list is what made its
        // first fixture run die here with "at least one of ..." rather than at
        // the assertion it was written for.
        && querier_matching_log_opt.is_none()
        // An admin space is work of its own: a client that only answers its
        // `@/<zid>/client/**` keys is the node another client asks.
        && admin_host.is_none()
    {
        eprintln!(
            "wz-ap-demo: at least one of --key / --publish / --delete / --queryable / --query / \
             --declare-token / --liveliness-subscribe / --liveliness-get / \
             --advanced-subscribe / --advanced-publish / --group-join / \
             --querier-matching-log / --config-queryable / --on-remote-* must be supplied",
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if publish_opt.is_some() && value_opt.is_none() {
        eprintln!("wz-ap-demo: --publish requires --value");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // R311y442 — `--advanced-publish` carries a payload too, so it joins `--publish`
    // as a legitimate reason for `--value` to be present. The mis-wired-argv reject
    // stays for the case neither publisher flag is set.
    if advanced_publish_opt.is_some() && value_opt.is_none() {
        eprintln!("wz-ap-demo: --advanced-publish requires --value");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if publish_opt.is_none() && advanced_publish_opt.is_none() && value_opt.is_some() {
        eprintln!(
            "wz-ap-demo: --value is only meaningful with --publish / --advanced-publish \
             (rejected to surface mis-wired argv)"
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // R219 — --delete and --publish are distinct publisher modes; a
    // single run emits either Puts (Put payloads via --value) or
    // Deletes (no payload). Mixing both on one run does not match
    // any real-world application surface and would complicate
    // publisher_task's dispatch — reject explicitly here.
    if publish_opt.is_some() && delete_opt.is_some() {
        eprintln!("wz-ap-demo: --publish and --delete are mutually exclusive (pick one publisher mode per run)");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if delete_opt.is_some() && value_opt.is_some() {
        eprintln!("wz-ap-demo: --delete does not accept --value (MsgDel carries no payload — rejected to surface mis-wired argv)");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if declare_id_opt.is_some() && publish_opt.is_none() && delete_opt.is_none() {
        eprintln!("wz-ap-demo: --declare-id is only meaningful with --publish or --delete");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // R311y481 — `--reply-err` joins `--reply` as a legitimate answer arm, so both
    // directions of this pair-check widen with it. The mutual EXCLUSION of the two
    // is checked here too rather than beside the spec construction below: this is
    // where the demo's argv pair-checks live, and a second validation site is a
    // second place for the rules to drift.
    if reply_opt.is_some() && reply_err_opt.is_some() {
        eprintln!(
            "wz-ap-demo: --reply and --reply-err are mutually exclusive; a queryable \
             answers a Query with an OK reply OR an ERR reply, not both",
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // The session lifecycle queries are hosted by the two mesh run-modes, and the
    // permit means nothing without the host: refused rather than ignored, for the
    // reason the pair-checks above give.
    let has_flag = |flag: &str| rest.iter().any(|a| a == flag);
    if has_flag("--session-lifecycle") && !(has_flag("--peer") || has_flag("--router-hat")) {
        eprintln!("wz-ap-demo: --session-lifecycle requires --peer or --router-hat");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // Mutual TLS is asked by a listener of the mesh run-modes, which verify their clients
    // against --tls-ca; the one-shot --listen has no client to grant anything to.
    if has_flag("--tls-mtls") && !(has_flag("--peer") || has_flag("--router-hat")) {
        eprintln!("wz-ap-demo: --tls-mtls requires --peer or --router-hat");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if has_flag("--tls-mtls") && !has_flag("--tls-ca") {
        eprintln!(
            "wz-ap-demo: --tls-mtls requires --tls-ca, the root a client's certificate is \
             verified against"
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if has_flag("--node-declaration") && !has_flag("--session-lifecycle") {
        eprintln!("wz-ap-demo: --node-declaration requires --session-lifecycle");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // A declaration that does not read is refused here, before any node is up, rather than
    // leaving a node that refuses every commander for a reason its operator never sees.
    #[cfg(feature = "session-close-ingress")]
    if let Err(e) =
        crate::runner::declared_session_grants(parse_pair(rest, "--node-declaration").as_deref())
    {
        eprintln!("wz-ap-demo: {e}");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if queryable_opt.is_some() && reply_opt.is_none() && reply_err_opt.is_none() {
        eprintln!("wz-ap-demo: --queryable requires --reply <text> or --reply-err <text>");
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if queryable_opt.is_none() && (reply_opt.is_some() || reply_err_opt.is_some()) {
        eprintln!(
            "wz-ap-demo: --reply / --reply-err are only meaningful with --queryable (rejected to surface mis-wired argv)",
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // `--reply-keyexpr` names the key an OK reply is staged under, so it has no
    // meaning without `--reply`: an ERR reply carries no keyexpr, and with no
    // queryable there is no reply at all. Rejected rather than dropped, for the
    // reason the pair-checks above give.
    let reply_keyexprs = parse_pairs(rest, "--reply-keyexpr");
    if !reply_keyexprs.is_empty() && reply_opt.is_none() {
        eprintln!(
            "wz-ap-demo: --reply-keyexpr decorates --reply (an ERR reply carries no \
             keyexpr); pass --queryable <keyexpr> --reply <text>",
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if (on_query_reply_log || on_query_final_log) && query_opt.is_none() {
        eprintln!(
            "wz-ap-demo: --on-query-reply-log / --on-query-final-log require --query \
             (the ReplyRegistry binds to the rid of the outbound Query this demo emits)",
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    if query_timeout_ms > 0 && query_opt.is_none() {
        eprintln!(
            "wz-ap-demo: --query-timeout-ms requires --query (the timeout binds to \
             the pending entry the outbound Query registers)",
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    let declare_id_parsed: Option<u16> = match declare_id_opt {
        Some(s) => {
            match s.parse::<u16>() {
                Ok(0) => {
                    eprintln!("wz-ap-demo: --declare-id must be non-zero (0 is the literal-keyexpr sentinel)");
                    return ExitCode::from(2);
                }
                Ok(n) => Some(n),
                Err(e) => {
                    eprintln!(
                        "wz-ap-demo: --declare-id must be a positive integer of at most 65535 \
                         (an ExprId) ({e})"
                    );
                    return ExitCode::from(2);
                }
            }
        }
        None => None,
    };
    // R219 — publisher_spec carries both Put and Delete modes through
    // a single channel into publisher_task. Put requires --value
    // (validated above); Delete carries no payload.
    // R311y345 — `--publish-after-ms <ms>` holds the burst that long after
    // Established, leaving the line idle. A malformed value is a hard error
    // rather than a silent None: an ordering knob that quietly does nothing
    // would turn the keepalive proof vacuous (the burst would fire at t=0 and
    // the lease window it exists to cross would never open).
    let publish_after_ms: Option<u64> = match parse_pair(rest, "--publish-after-ms") {
        Some(s) => match s.trim().parse::<u64>() {
            Ok(ms) => Some(ms),
            Err(_) => {
                eprintln!("wz-ap-demo: --publish-after-ms expects milliseconds, got '{s}'");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    // R311y345 — `--batch` wraps the burst in a TX batching window. A bare flag
    // (no value), like `--reconnect` and `--delete`.
    let batch = rest.iter().any(|a| a == "--batch");
    // R311y347 — `--matching-log` installs a matching listener on the publish
    // keyexpr. A bare flag, same family as `--batch` / `--on-remote-*-log`.
    // Deliberately NOT cfg-gated: the `session-matching`-OFF build must reach the
    // same path and surface the typed reject, because that arm is the
    // anti-vacuity twin the proof rests on.
    let matching_log = rest.iter().any(|a| a == "--matching-log");
    // R2578 — `--matching-poll`, the same family and the same NOT-cfg-gated
    // rule: the `session-matching`-OFF build must reach this path so its own
    // arm is observable, which for a poll means the task reporting the build it
    // was compiled from (see the field doc).
    let matching_poll = rest.iter().any(|a| a == "--matching-poll");
    let publisher_spec: Option<PublisherSpec> = match (publish_opt, value_opt, delete_opt) {
        (Some(k), Some(v), None) => Some(PublisherSpec {
            keyexpr: k,
            operation: PushOperation::Put { value: v },
            declare_id: declare_id_parsed,
            publish_after_ms,
            batch,
            matching_log,
            matching_poll,
        }),
        (None, None, Some(k)) => Some(PublisherSpec {
            keyexpr: k,
            operation: PushOperation::Delete,
            declare_id: declare_id_parsed,
            publish_after_ms,
            batch,
            matching_log,
            matching_poll,
        }),
        _ => None,
    };
    // A knob that silently does nothing is how a proof goes vacuous (R311y345's
    // rule for --publish-after-ms). `--matching-log` needs a publisher to hang
    // the listener on, so name the mistake rather than ignoring the flag.
    if matching_log && publisher_spec.is_none() {
        eprintln!(
            "wz-ap-demo: --matching-log needs a publisher; pass --publish <keyexpr> \
             --value <text> (or --delete <keyexpr>)"
        );
        return ExitCode::from(2);
    }
    // Same rule, same reason: a knob that silently does nothing is how a proof
    // goes vacuous, and this one has no publisher to poll without a spec.
    if matching_poll && publisher_spec.is_none() {
        eprintln!(
            "wz-ap-demo: --matching-poll needs a publisher; pass --publish <keyexpr> \
             --value <text> (or --delete <keyexpr>)"
        );
        return ExitCode::from(2);
    }
    // The three argv pair-checks this match relies on (`--reply` xor `--reply-err`;
    // each needs `--queryable`; `--queryable` needs one of them) all fired above,
    // at the demo's pair-check site. So every reachable combination here is
    // well-formed and the `_` arm is genuinely "no queryable requested".
    // R311y798 — `--queryable-complete`, a bare flag decorating `--queryable`.
    let queryable_complete = rest.iter().any(|a| a == "--queryable-complete");
    let queryable_spec: Option<QueryableSpec> = match (queryable_opt, reply_opt, reply_err_opt) {
        (Some(keyexpr), Some(text), None) => Some(QueryableSpec {
            keyexpr,
            reply: QueryableReply::Ok {
                text,
                keyexprs: reply_keyexprs,
            },
            complete: queryable_complete,
        }),
        (Some(keyexpr), None, Some(text)) => Some(QueryableSpec {
            keyexpr,
            reply: QueryableReply::Err(text),
            complete: queryable_complete,
        }),
        _ => None,
    };
    // A knob that silently does nothing is how a proof goes vacuous — the rule
    // `--matching-log` states just above. `--queryable-complete` decorates a
    // queryable, so name the mistake rather than dropping the flag.
    if queryable_complete && queryable_spec.is_none() {
        eprintln!(
            "wz-ap-demo: --queryable-complete decorates --queryable; pass \
             --queryable <keyexpr> with --reply <text> or --reply-err <text>"
        );
        return ExitCode::from(2);
    }
    // R311y481 — `--query-params` / `--query-attachment` decorate `--query`, so a
    // run that passes one without it would emit nothing at all. Reject rather
    // than ignore, for the reason the `--reply` guard above states.
    if query_opt.is_none()
        && (query_params_opt.is_some()
            || query_attachment_opt.is_some()
            || query_after_ms.is_some())
    {
        eprintln!(
            "wz-ap-demo: --query-params / --query-attachment / --query-after-ms \
             decorate an outbound Query; pass --query <keyexpr>"
        );
        eprintln!();
        print_usage();
        return ExitCode::from(2);
    }
    // `<k>=<v>[,<k>=<v>…]`. A malformed pair is a HARD error: an attachment that
    // silently drops a pair changes the sequence COUNT a foreign decoder reads,
    // so it would corrupt the very witness the flag exists to produce.
    let query_attachment_pairs: Option<Vec<(String, String)>> = match &query_attachment_opt {
        Some(spec) => {
            let mut pairs = Vec::new();
            for item in spec.split(',') {
                match item.split_once('=') {
                    Some((k, v)) if !k.is_empty() => pairs.push((k.to_string(), v.to_string())),
                    _ => {
                        eprintln!(
                            "wz-ap-demo: --query-attachment expects \
                             '<key>=<value>[,<key>=<value>…]' with a non-empty key, \
                             got {item:?}"
                        );
                        return ExitCode::from(2);
                    }
                }
            }
            Some(pairs)
        }
        None => None,
    };
    let query_spec: Option<QueryEmitSpec> = query_opt.map(|keyexpr| QueryEmitSpec {
        keyexpr,
        parameters: query_params_opt,
        attachment: query_attachment_pairs,
        after_ms: query_after_ms,
    });

    // R311y428 — the env_logger init + the `{ABOUT}` banner that stood here
    // moved UP, ahead of the `--scout` locator resolution (see the comment at
    // that site). The role echo below is unchanged and still reports the
    // Initiator's `connect` — for a scouted run, that IS the discovered locator.
    match &role {
        Role::Acceptor {
            listen,
            tls_cert,
            tls_key,
            quic_cert,
            quic_key,
            shm,
        } => {
            log::info!("listen  = {listen}");
            if let (Some(cert), Some(key)) = (tls_cert, tls_key) {
                log::info!("tls-cert = {cert}");
                log::info!("tls-key  = {key}");
            }
            if let (Some(cert), Some(key)) = (quic_cert, quic_key) {
                log::info!("quic-cert = {cert}");
                log::info!("quic-key  = {key}");
            }
            if *shm {
                log::info!("shm = on (offers the SHM establishment UNIT ext 0x2 on the InitAck)");
            }
        }
        Role::Initiator {
            connect,
            reconnect,
            tls_ca,
            tls_connect,
            quic_ca,
            namespace,
            qos,
            lowlatency,
            compression,
            shm,
            rescout,
            // Carried to the session by the open rather than printed here.
            south_partition: _,
        } => {
            // R2099 — the whole candidate list, in dial order; `establish_link`
            // takes the first that opens.
            log::info!("connect = {}", connect.join(","));
            if *reconnect {
                log::info!("reconnect = on (long-lived supervised lifecycle)");
            }
            // R2376 — say WHICH pico branch this client's reopen takes. The two
            // differ in what a link loss does (re-dial one address vs scout the
            // group again), and until this line the banner reported a
            // `--scout`ed client and a `--connect`ed one identically.
            if rescout.is_some() {
                log::info!(
                    "reconnect plan = re-scout (the endpoint was discovered; a \
                     link loss scouts the group again)"
                );
            }
            if let Some(ca) = tls_ca {
                log::info!("tls-ca  = {ca} (tls/ dial verifies server name localhost)");
            }
            if let Some(cert) = &tls_connect.cert {
                log::info!("tls-connect-cert = {cert} (presented when a tls/ listener asks)");
            }
            if let Some(ca) = quic_ca {
                log::info!("quic-ca = {ca} (quic/ dial verifies server name localhost)");
            }
            if let Some(ns) = namespace {
                log::info!("namespace = {ns} (outbound keyexprs prefixed {ns}/<key>)");
            }
            if *qos {
                log::info!("qos = on (offers the QoS UNIT ext 0x1 on the InitSyn)");
            }
            if *lowlatency {
                log::info!("lowlatency = on (offers Z_EXT_LOWLATENCY on the InitSyn)");
            }
            if *compression {
                log::info!("compression = on (offers Z_EXT_COMPRESSION on the InitSyn)");
            }
            if *shm {
                log::info!("shm = on (offers the SHM establishment UNIT ext 0x2 on the InitSyn)");
            }
        }
    }
    if let Some(k) = &key_opt {
        log::info!("key     = {k}");
    }
    if let Some(PublisherSpec {
        keyexpr: k,
        operation: op,
        declare_id: id,
        publish_after_ms: after,
        batch: batch_on,
        matching_log: matching_on,
        matching_poll: matching_poll_on,
    }) = &publisher_spec
    {
        if *matching_poll_on {
            log::info!(
                "matching-poll = on (reads get_matching_status on a cadence; \
                 the COLD-ASK half, which a transition listener never exercises)"
            );
        }
        if *batch_on {
            log::info!("batch   = on (burst rides ONE frame; zp_start_batching parity)");
        }
        if *matching_on {
            log::info!(
                "matching = on (logs every matching-status transition a remote \
                 Decl/UndeclSubscriber drives)"
            );
        }
        if let Some(ms) = after {
            log::info!("publish-after = {ms}ms (burst held; session idle for this window)");
        }
        match op {
            PushOperation::Put { value } => {
                log::info!("publish = {k}");
                log::info!("value   = {value}");
            }
            PushOperation::Delete => {
                log::info!("delete  = {k} (R219 Del-mode, no payload)");
            }
        }
        if let Some(n) = id {
            log::info!("declare-id = {n} (R121g DECLARE-aliased mode)");
        }
    }
    if let Some(QueryableSpec {
        keyexpr,
        reply,
        complete,
    }) = &queryable_spec
    {
        log::info!("queryable = {keyexpr} (complete = {complete})");
        match reply {
            QueryableReply::Ok { text, keyexprs } if keyexprs.is_empty() => {
                log::info!("reply     = {text}")
            }
            QueryableReply::Ok { text, keyexprs } => {
                log::info!("reply     = {text} under {keyexprs:?}")
            }
            QueryableReply::Err(text) => {
                log::info!("reply-err = {text} (ERR-form Reply, not a Put-form one)")
            }
        }
    }
    if let Some(QueryEmitSpec {
        keyexpr,
        parameters,
        attachment,
        after_ms,
    }) = &query_spec
    {
        log::info!("query   = {keyexpr}");
        if let Some(ms) = after_ms {
            log::info!("query-after = {ms}ms (one-shot Query held; line idle for this window)");
        }
        if let Some(params) = parameters {
            log::info!("query-params = {params} (Q_P flag + selector slice)");
        }
        if let Some(pairs) = attachment {
            log::info!(
                "query-attachment = {} pair(s) {:?} (ext 0x05, ze_serializer kv form)",
                pairs.len(),
                pairs,
            );
        }
    }
    if let Some(d) = &declare_token_opt {
        log::info!("declare-token = {d}");
    }
    for (i, d) in liveliness_subscribe_opt.iter().enumerate() {
        log::info!("liveliness-subscribe[{i}] = {d}");
    }
    if on_remote_sub_log {
        log::info!("on-remote-subscriber-log = true");
    }
    if on_remote_q_log {
        log::info!("on-remote-queryable-log = true");
    }
    if on_remote_l_log {
        log::info!("on-remote-liveliness-log = true");
    }
    if on_query_reply_log {
        log::info!("on-query-reply-log = true");
    }
    if on_query_final_log {
        log::info!("on-query-final-log = true");
    }

    // The keys the demo declares and answers under are made here, of argv texts,
    // so their form is judged here: the user learns which flag is wrong at once
    // and not when the session is established. No send judges a reply's key or a
    // put's, so a malformed one would leave as it is written.
    let reply_keyexprs_outbound: &[String] = match queryable_spec.as_ref().map(|q| &q.reply) {
        Some(QueryableReply::Ok { keyexprs, .. }) => keyexprs,
        _ => &[],
    };
    for (flag, keyexpr_opt) in [
        ("--key", key_opt.as_deref()),
        (
            "--queryable",
            queryable_spec.as_ref().map(|q| q.keyexpr.as_str()),
        ),
        ("--declare-token", declare_token_opt.as_deref()),
        // R311y442 — `--advanced-subscribe` joined for the same reason as `--key`:
        // an AdvancedSubscriber declares a ROUTED subscriber on the keyexpr AND
        // derives its startup history GET (`<keyexpr>/@adv/**`) from it, so the
        // literal reaches the outbound wire on two paths, not one.
        ("--advanced-subscribe", advanced_subscribe_opt.as_deref()),
        // The advanced publisher emits Puts on this literal AND declares its cache
        // queryable + `@adv` liveliness token under it, so it is outbound twice over.
        ("--advanced-publish", advanced_publish_opt.as_deref()),
    ]
    .into_iter()
    .chain(
        reply_keyexprs_outbound
            .iter()
            .map(|k| ("--reply-keyexpr", Some(k.as_str()))),
    ) {
        if let Some(keyexpr) = keyexpr_opt {
            if let Err(e) = validate_keyexpr(keyexpr) {
                eprintln!("wz-ap-demo: {flag}={keyexpr:?} is no key expression: {e}");
                return ExitCode::from(2);
            }
        }
    }

    let declare_spec = DeclareEmitSpec {
        aggregation,
        token_keyexpr: declare_token_opt,
        liveliness_subscriber_keyexpr: liveliness_subscribe_opt,
        liveliness_subscriber_history: liveliness_subscribe_history,
        liveliness_subscriber_on_sample: liveliness_subscribe_on_sample,
        querier_matching_log_keyexpr: querier_matching_log_opt,
        querier_matching_all_complete,
        advanced_subscriber_keyexpr: advanced_subscribe_opt,
        advanced_history_max,
        advanced_history_max_age,
        advanced_recovery,
        advanced_recovery_heartbeat,
        advanced_recovery_periodic_ms,
        group_join: group_join_opt.map(|group| crate::args::GroupJoinSpec {
            group,
            // Defaulted rather than required: the id only has to be STABLE for a
            // fixture to grep, and a literal default keeps the common case short.
            member_id: group_member_id_opt.unwrap_or_else(|| "wz-member".to_string()),
            lease_secs: group_lease_secs,
        }),
        advanced_publish: advanced_publish_opt.map(|keyexpr| AdvancedPublishSpec {
            keyexpr,
            // Guarded above: `--advanced-publish` without `--value` already exited.
            value: advanced_publish_value.unwrap_or_default(),
            count: advanced_publish_count,
            cache_max: advanced_cache_max,
            interval_ms: 200,
            heartbeat_ms: advanced_publish_heartbeat_ms,
        }),
    };
    let remote_log_spec = RemoteLogSpec {
        on_remote_subscriber: on_remote_sub_log,
        on_remote_queryable: on_remote_q_log,
        on_remote_liveliness: on_remote_l_log,
    };
    let reply_log_spec = ReplyConsumerSpec {
        on_query_reply: on_query_reply_log,
        on_query_final: on_query_final_log,
        query_timeout_ms,
        sweep_cadence_ms,
    };
    let query_role_spec = QueryRoleSpec {
        queryable: queryable_spec,
        query: query_spec,
        liveliness_get: liveliness_get_opt.map(|keyexpr| LivelinessGetSpec {
            keyexpr,
            after_ms: liveliness_get_after_ms,
        }),
    };
    let outcome = runtime.block_on(async move {
        // `--coop-engine`: the single-session run on the zenoh API over the cooperative engine,
        // beside the tokio one until a lane's verdict on it is the same
        // (docs/design/tokio-engine-exit.md, T9).
        #[cfg(feature = "engine-coop")]
        if coop_engine {
            return crate::coop_demo::run(crate::coop_demo::CoopRun {
                role,
                key: key_opt,
                publisher: publisher_spec,
                query_role: query_role_spec,
                declare: declare_spec,
                remote_log: remote_log_spec,
                reply_log: reply_log_spec,
                zid: node_zid,
                tuning,
                timestamping,
                connect: crate::coop_demo::ConnectPhase {
                    retry: connect_retry,
                    timeout: connect_timeout,
                },
                scout_listen: scout_listen_requested.then(|| scout_socket.clone()),
                lookup: looks_up.then(|| crate::coop_demo::Lookup {
                    socket: scout_socket.clone(),
                    timeout_ms: scout_budget_ms.unwrap_or(DEFAULT_SCOUT_BUDGET_MS),
                    again: reconnect,
                }),
                admin: admin_host,
            })
            .await;
        }
        run_demo(
            role,
            key_opt,
            publisher_spec,
            query_role_spec,
            declare_spec,
            remote_log_spec,
            reply_log_spec,
            node_zid,
            tuning,
            timestamping,
            connect_retry,
            connect_timeout,
            #[cfg(feature = "scouting-responder")]
            scout_listen_requested.then_some(scout_socket),
            admin_host,
        )
        .await
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wz-ap-demo: {e}");
            ExitCode::from(1)
        }
    }
}

/// R2095 (open-debt item 513) — the capability offer a MESH run-mode
/// (`--peer` / `--router-hat`) hands its loop, read off the SAME argv words the
/// single-session `Role::Initiator` parse reads.
///
/// It exists because the mesh had NO such reader. `--qos`, `--lowlatency`,
/// `--compression` and `--shm` parse in every build and are reported as applied
/// by the stock-config expansion, but `peer_loop`'s dial went out through the
/// bare open, so on a mesh node all four settled into booleans no InitSyn ever
/// carried. Measured by `wz_reads_a_stock_zenohd_config`'s wire leg the round
/// `mode: "peer"` began selecting the peer MESH instead of expanding to
/// `--connect`.
///
/// The presence reads are the initiator arm's, verbatim, and the SET is built by
/// `runner::mesh_offer` -> `runner::initiator_offer` — the seam that drops a
/// capability this build cannot provide and refuses the qos x lowlatency pair.
/// Reading the same words through the same builder is what keeps "what a flag
/// means" from becoming a per-run-mode fact.
///
/// Gated on the two MESH run-modes because it has exactly two callers and they
/// are those arms. A build with neither has no `--peer` and no `--router-hat`
/// to parse, so there is no mesh dial for an offer to ride.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
fn mesh_dial_offer(
    rest: &[String],
) -> Result<wz::runtime_tokio::session_open::SessionOffer, String> {
    crate::runner::mesh_offer(
        rest.iter().any(|a| a == "--qos"),
        rest.iter().any(|a| a == "--lowlatency"),
        rest.iter().any(|a| a == "--compression"),
        rest.iter().any(|a| a == "--shm"),
    )
    .map_err(str::to_string)
}

/// Decode a `--zid <hex>` value (or a config `id`, which expands to it) into the
/// wire zid bytes, the way zenoh reads the same text.
///
/// The text is a `ZenohId` as zenoh PRINTS it: the 16-byte
/// little-endian id read as a `u128` in hex. So `c11e47c11e49` is the wire bytes
/// `[0x49, 0x1e, 0xc1, 0x47, 0x1e, 0xc1]`, and the node reports itself as
/// `c11e47c11e49` again — as a zenohd started on the same document does. This
/// decoded the text PER BYTE, in written order, until it was fixed, which is the
/// reverse; the display side (`zid_to_zenoh_hex`) was already zenoh's, so a
/// node's own `id` came back reversed. The parse is now that function's inverse,
/// `zid_hex::zenoh_hex_to_zid`, and so carries zenoh's refusals with it: empty,
/// a leading `0` (which is also how an all-zero id is refused), uppercase,
/// non-hex, and more than 16 bytes.
fn parse_zid_hex(h: &str) -> Result<Vec<u8>, String> {
    let h = h.trim();
    wz::runtime_tokio::zid_hex::zenoh_hex_to_zid(h).ok_or_else(|| {
        format!(
            "must be a zenoh id as zenoh prints it: lowercase hex, no leading 0, at \
             most 32 digits (got {h:?})"
        )
    })
}

/// The demo's multi-thread tokio runtime (2 workers + io + time) — the SSOT for
/// both the single-session `run_demo` path and the `--router` multi-peer path.
/// Multi-thread so the spawned writer tasks (per session, and per face in the
/// router) run on workers alongside the drive loop.
fn build_demo_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_io()
        .enable_time()
        .build()
}

/// R311y428 — run one ACTIVE multicast scouting discovery and hand back the
/// locator a peer's Hello advertised, which the caller uses as the Initiator's
/// `--connect` target. `zid` is the node's resolved identity
/// ([`crate::args::resolve_node_zid`]), the same one the session will open with.
///
/// Blocks on the demo runtime rather than being awaited inside `run_demo`
/// because the discovered locator is what CONSTRUCTS the role — there is no
/// Initiator to await it from yet.
#[cfg(feature = "scouting-active")]
fn resolve_scouted_locator(
    runtime: &tokio::runtime::Runtime,
    zid: Vec<u8>,
    budget_ms: u64,
    socket: &crate::args::ScoutSocketArgs,
    policy: &wz::runtime_tokio::policy::SessionPolicy,
) -> Result<String, ExitCode> {
    runtime
        .block_on(crate::runner::scout_for_peer_locator(
            zid, budget_ms, socket, policy,
        ))
        .map_err(|e| {
            eprintln!("{e}");
            ExitCode::from(1)
        })
}

/// The `scouting-active`-less build REJECTS `--scout` rather than silently
/// falling back to some other locator source — the same "the catalog claim and
/// the binary stay in lockstep" rule the `--router` / `--router-hat` /
/// `--storage-host` mode flags follow. Nothing about the flag's PARSE is gated;
/// only its execution is, so argv diagnostics are identical in both builds.
#[cfg(not(feature = "scouting-active"))]
fn resolve_scouted_locator(
    _runtime: &tokio::runtime::Runtime,
    _zid: Vec<u8>,
    _budget_ms: u64,
    _socket: &crate::args::ScoutSocketArgs,
    _policy: &wz::runtime_tokio::policy::SessionPolicy,
) -> Result<String, ExitCode> {
    eprintln!(
        "wz-ap-demo: --scout requires the `scouting-active` feature \
         (build: cargo build -p wz-ap-demo --features scouting-active)"
    );
    Err(ExitCode::from(2))
}

/// R311tw — the §5.16 interceptor opt-ins (`--acl-deny` / `--downsample`)
/// bundled into one parameter object, so the peer entry points stay under the
/// argument-count lint as the interceptor flag set grows — the same param-object
/// shape R311lw used for `run_session`. Each is `None` unless its flag was given.
#[cfg(feature = "routing-peer")]
pub(crate) struct InterceptorOpts {
    pub(crate) acl_deny: Option<String>,
    pub(crate) downsample: Option<String>,
    /// R311y452 — the `--downsample` rate as zenoh's maximum frequency in Hertz;
    /// `None` keeps the 2 Hz (500 ms) the flag alone has always meant.
    pub(crate) downsample_freq: Option<String>,
    /// R311y453 — narrow the downsampling rule to one link PROTOCOL, or `None`
    /// to leave that subject axis unnarrowed (zenoh's `link_protocols: None`).
    pub(crate) downsample_link_protocol: Option<String>,
    /// R311y453 — narrow the downsampling rule to one NIC NAME, or `None` to
    /// leave that axis unnarrowed (zenoh's `interfaces: None`).
    pub(crate) downsample_interface: Option<String>,
    pub(crate) max_payload: Option<String>,
}

/// R311qg — peer-MESH mode entry: bind `listen`, dial each `dial_targets` peer,
/// and hold both directions' faces (the `routing-peer` foundation, hold-only).
/// Like the router run-mode, a hold-only mesh peer has no per-face application
/// behaviour.
#[cfg(feature = "routing-peer")]
fn run_peer_mode(
    listen: Vec<String>,
    dial_targets: Vec<String>,
    opts: crate::runner::PeerOpts,
    interceptors: InterceptorOpts,
    tuning: crate::args::TransportTuning,
) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    let runtime = match build_demo_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
            return ExitCode::from(1);
        }
    };
    mesh_exit_code(runtime.block_on(crate::runner::run_peer(
        &listen,
        &dial_targets,
        &opts,
        &interceptors,
        tuning,
    )))
}

/// Open-debt item 900 — `--sessions <file>`: read the document, refuse what
/// the rules or this build refuse (every refusal, each by its key path, exit
/// 2), then run every session until each has ended or the process is
/// signalled ([`sessions_run::run_sessions`]). Exit 0, or 1 when a session
/// failed to serve.
fn run_sessions_mode(document: &crate::sessions::DocumentArgs) -> ExitCode {
    let path = document.path.as_str();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("wz-ap-demo: --sessions: cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let caps = crate::sessions::BuildCapabilities::of_this_build_on(document.coop_engine);
    match crate::sessions::judge_sessions_document(&text, &caps) {
        Ok(plan) => {
            env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info"))
                .init();
            let runtime = match build_demo_runtime() {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
                    return ExitCode::from(1);
                }
            };
            #[cfg(feature = "engine-coop")]
            let ran = if document.coop_engine {
                runtime.block_on(crate::sessions_run::run_sessions_with(
                    plan,
                    crate::sessions_coop::run_session,
                ))
            } else {
                runtime.block_on(crate::sessions_run::run_sessions(plan))
            };
            #[cfg(not(feature = "engine-coop"))]
            let ran = runtime.block_on(crate::sessions_run::run_sessions(plan));
            match ran {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(e) => {
                    eprintln!("wz-ap-demo: --sessions {path}: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Err(refusals) => {
            for refusal in &refusals {
                eprintln!("wz-ap-demo: --sessions {path}: {refusal}");
            }
            ExitCode::from(2)
        }
    }
}

/// `--check-sessions <file>`: the verdict of `--sessions` on the same document
/// for THIS build, and nothing started. Exit 0 when the document is accepted, 2
/// when the rules or this build refuse it (every refusal on stderr, each by its
/// key path, as `--sessions` prints them), 3 when the file cannot be read.
///
/// Nothing is opened: no socket, no runtime, no logger. The verdict is a
/// property of the document and of the features this binary was built with, so a
/// caller that asks the binary it is about to start gets the answer that start
/// would give.
fn check_sessions_mode(document: &crate::sessions::DocumentArgs) -> ExitCode {
    let path = document.path.as_str();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("wz-ap-demo: --check-sessions: cannot read {path}: {e}");
            return ExitCode::from(3);
        }
    };
    let caps = crate::sessions::BuildCapabilities::of_this_build_on(document.coop_engine);
    match crate::sessions::judge_sessions_document(&text, &caps) {
        Ok(plan) => {
            eprintln!(
                "wz-ap-demo: --check-sessions {path}: accepted, {} session(s)",
                plan.sessions.len()
            );
            ExitCode::SUCCESS
        }
        Err(refusals) => {
            for refusal in &refusals {
                eprintln!("wz-ap-demo: --check-sessions {path}: {refusal}");
            }
            ExitCode::from(2)
        }
    }
}

/// `--device-requires <file>`: the document judged as `--check-sessions` judges
/// it, and for a document it accepts, what a `--sessions` run of it asks of the
/// operating system as one JSON line on stdout
/// ([`crate::sessions_facilities`]). The exit status is `--check-sessions`'.
fn device_requires_mode(document: &crate::sessions::DocumentArgs) -> ExitCode {
    let path = document.path.as_str();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("wz-ap-demo: --device-requires: cannot read {path}: {e}");
            return ExitCode::from(3);
        }
    };
    let caps = crate::sessions::BuildCapabilities::of_this_build_on(document.coop_engine);
    match crate::sessions::judge_sessions_document(&text, &caps) {
        Ok(plan) => {
            println!(
                "{}",
                crate::sessions_facilities::device_requires_of(&plan).to_json()
            );
            ExitCode::SUCCESS
        }
        Err(refusals) => {
            for refusal in &refusals {
                eprintln!("wz-ap-demo: --device-requires {path}: {refusal}");
            }
            ExitCode::from(2)
        }
    }
}

/// R2159 (open-debt item 229) — the exit status a MESH run-mode reports.
///
/// The one place the startup-phase status is chosen, so the two mesh arms
/// cannot answer differently. A phase that gave up as CONFIGURED is not a fault
/// and does not read as one: the operator asked for a bounded budget and for the
/// node to end when it was spent, and an exit status that says so is the whole
/// observable difference between honouring `exit_on_failure` and dying.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
fn mesh_exit_code(outcome: std::io::Result<()>) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wz-ap-demo: {e}");
            if crate::runner::is_startup_phase_give_up(&e) {
                ExitCode::from(crate::runner::STARTUP_PHASE_EXIT_CODE)
            } else {
                ExitCode::from(1)
            }
        }
    }
}

/// R311y277 (§5.23 adminspace-config-hotreload ACTIVATION) — storage-host mode
/// entry (`--storage-host <listen>`): init logging, build the runtime, and run the
/// multi-accept storage-hosting loop
/// ([`runner::run_storage_host`]). Mirrors
/// [`run_router_hat_mode`] — a bare loop with no per-connection application I/O,
/// just the admin GET queryable + config-write subscriber + the storage lifecycle
/// apply (live-spawn / -despawn a `RuntimeStorageManager` storage).
#[cfg(feature = "adminspace-config-hotreload")]
fn run_storage_host_mode(listen: String, opts: crate::runner::StorageHostOpts) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    let runtime = match build_demo_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(crate::runner::run_storage_host(&listen, opts)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wz-ap-demo: {e}");
            ExitCode::from(1)
        }
    }
}

/// The mesh node on the cooperative engine (`--coop-engine --peer <listen>` or
/// `--client-node <listen>`, [`coop_mesh::run`]).
#[cfg(feature = "engine-coop")]
fn run_coop_mesh_mode(mesh: crate::coop_mesh::CoopMesh) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    let runtime = match build_demo_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(crate::coop_mesh::run(mesh)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wz-ap-demo: {e}");
            ExitCode::from(1)
        }
    }
}

/// The storage host on the cooperative engine (`--coop-engine --storage-host <listen>`,
/// [`coop_storage_host::run`]).
#[cfg(feature = "engine-coop")]
fn run_coop_storage_host_mode(host: crate::coop_storage_host::CoopStorageHost) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    let runtime = match build_demo_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(crate::coop_storage_host::run(host)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wz-ap-demo: {e}");
            ExitCode::from(1)
        }
    }
}

/// P4 §5.21 ACTIVATION — router-hat mode entry (`--router-hat <listen>`): present
/// a true wire WhatAmI::Router and drive the dual-mesh RouterForwarder over real
/// transport ([`runner::run_router_hat`]). Mirrors
/// [`run_peer_mode`] — bind + dial the `--connect` router set + hold faces — but
/// the node announces Router and hosts no application I/O (a pure router).
#[cfg(feature = "router-hat-router")]
fn run_router_hat_mode(
    listen: Vec<String>,
    dial_targets: Vec<String>,
    connect_after: Option<(u64, Vec<String>)>,
    zid_override: Option<Vec<u8>>,
    cert_paths: crate::runner::AcceptCertPaths,
    // R311y781 — the CLI-derived behaviour knobs (`--multicast-qos`,
    // `--multicast-locator`, `--no-admin-read`), bundled so this entry point stays
    // inside `clippy::too_many_arguments` as knobs accrue. See
    // [`RouterHatOpts`](crate::runner::RouterHatOpts).
    opts: crate::runner::RouterHatOpts,
) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    let runtime = match build_demo_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("wz-ap-demo: tokio runtime build failed: {e}");
            return ExitCode::from(1);
        }
    };
    mesh_exit_code(runtime.block_on(crate::runner::run_router_hat(
        &listen,
        &dial_targets,
        connect_after,
        zid_override,
        &cert_paths,
        &opts,
    )))
}

// R2956 — at the end of the file: clippy's `items_after_test_module` refuses a
// test module with items after it, which is where R2955 put this one.
#[cfg(test)]
mod zid_flag_tests {
    use super::parse_zid_hex;
    use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;

    /// The consumer's measured case: a node given `c11e47c11e49` must
    /// report `c11e47c11e49`, as zenohd does, not the reversed `491ec1471ec1`.
    #[test]
    fn an_authored_zid_comes_back_as_written() {
        let wire = parse_zid_hex("c11e47c11e49").expect("a valid zid");
        assert_eq!(wire, vec![0x49, 0x1e, 0xc1, 0x47, 0x1e, 0xc1]);
        assert_eq!(zid_to_zenoh_hex(&wire), "c11e47c11e49");
    }

    /// zenoh's refusals travel with the parse: a leading 0 (also how all-zero
    /// is refused), uppercase, non-hex, empty, and more than 16 bytes.
    #[test]
    fn the_spellings_zenoh_refuses_are_refused() {
        for bad in ["0a0b0c0d", "00", "ABC", "xyz", "", &"1".repeat(33)] {
            assert!(parse_zid_hex(bad).is_err(), "{bad:?} must be refused");
        }
    }
}
