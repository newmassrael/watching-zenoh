// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y842 — the READ direction of the stock-zenoh config surface, judged by
//! a REAL zenohd 1.5.0.
//!
//! `zenoh_config_emit_zenohd_interop` (R311y579) settles the WRITE half: a
//! config wz emitted is one zenohd reads back the way wz meant. This file is
//! its inverse and the one that bears on replacement, because an operator
//! replacing a zenoh node does not need wz to write a config — they already
//! have one. Until R311y842 that file was an input to nothing: every wz
//! setting arrived as a bespoke flag.
//!
//! Four legs, each answering a different question, and none of them
//! answerable inside wz:
//!
//! 1. [`wz_reads_the_same_values_out_of_a_config_that_zenohd_does`] — THE
//!    DIFFERENTIAL ORACLE. One hand-written JSON5 file is handed to both
//!    implementations. zenohd prints its own resolved config; wz ingests the
//!    same bytes; the two are compared KEY BY KEY at the same paths. A unit
//!    test can only show wz read the file the way wz meant to, which is
//!    self-consistency; this shows wz read it the way ZENOH does. The
//!    comparison is against zenoh's RESOLVED tree, so a key wz reads at the
//!    wrong path does not merely go missing — it reads zenoh's default where
//!    the operator's value should be, which is the silent failure this leg
//!    exists to catch.
//! 2. [`the_upstream_config_surface_zenohd_resolves_is_enumerated_and_accounted_for`]
//!    — THE CENSUS, and it starts from UPSTREAM rather than from wz. Every
//!    other coverage gate in this tree begins at a wz atom and asks whether it
//!    is proven; none begins at zenoh's own surface and asks whether wz has
//!    anything corresponding. Here the denominator is zenohd's own resolved
//!    config — obtained by execution, not by parsing a document — and every one
//!    is either honoured or named in the pinned unhonoured SET. A zenoh version
//!    that adds a key makes this RED, which is the point: the surface is allowed
//!    to grow, silently growing is not.
//!
//!    ⚠ R2230 (open-debt items 579 / 582) — the leaf count was spelled here as
//!    "111 leaf keys" and is not any more. It moved to 108 when the pin went to
//!    1.10.0 and three `routing/*` keys turned out to be deprecated no-ops
//!    upstream, and a literal in prose is the one copy no gate re-measures.
//!    `scripts/lib/upstream_carries_the_surface.py` is where the denominator is
//!    adjudicated against the pinned binary, in BOTH directions — a key upstream
//!    stopped carrying reds just as loudly as one it added.
//! 3. [`a_wz_node_configured_only_by_a_stock_zenoh_config_reaches_a_real_zenohd`]
//!    — THE DROP-IN. `wz-ap-demo --config <file>` and nothing else: the
//!    endpoint exists in no argv, no env var and no default, only in the
//!    operator's file. The port is reserved at random per run, so a wz that
//!    read the key but not its VALUE cannot pass by dialling something it
//!    already knew.
//! 4. [`a_config_key_zenohd_refuses_is_one_wz_refuses_too`] — THE ACCEPTANCE
//!    BOUNDARY, and the leg that CHANGED the design rather than confirming it.
//!    The first cut of the reader accepted any key it did not model and merely
//!    reported it; handing the same file to a real zenohd showed that zenoh
//!    REFUSES an unknown field outright. Accepting it is the worse drop-in
//!    failure of the two: a typo the operator's old node caught would run
//!    silently under wz with the setting never applied. wz's boundary is now
//!    zenoh's — a key zenoh knows is reported, a key it does not is refused.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set
//! `WZ_ZENOHD_BIN` or run `scripts/build-zenohd.sh`), and leg 3 additionally
//! needs a `wz-ap-demo` built with `--features zenoh-config`. A missing
//! prereq PANICS with the build line rather than skipping: a leg that skips
//! green is one Layer A4 goes on counting as executed.

use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::Duration;

use tempfile::NamedTempFile;

use wz_capture::Dissection;
use wz_codecs::whatami::WhatAmI;
use wz_host_test_support::stall::{lasted_at_least, until};
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, read_captured, wait_for_substring, wz_ap_demo_binary,
    zenohd_binary, ChildGuard, PortReservation,
};
use wz_integration_tests::wire_tap::{synthesise_pcap, tap_proxy, Recording};
use wz_open_plan::zenoh_config::{
    default_listen_endpoint, gateway_south_json, honoured_surface, ConfigReading, ZenohNodeConfig,
    CONFIG_KEYS_PROVEN_ON_THE_WIRE, DAEMON_DEFAULT_MODE, DEEPENABLE_UPSTREAM_KEYS,
    HONOURED_CONFIG_KEYS, LIBRARY_DEFAULT_MODE, UNHONOURED_UPSTREAM_CONFIG_KEYS,
    UPSTREAM_INERT_CONFIG_KEYS, WZ_EXTENSION_CONFIG_KEYS, WZ_EXTENSION_HONOURED_KEYS,
};
use wz_session_core::dissect::{dissect_transport_message, FieldValue};
use wz_session_core::handshake_encode::encode_init;
use wz_session_core::json5::{self, Json5Value};
use wz_session_core::lease::lease_from_wire;
use wz_session_core::policy::{Original, SessionPolicy};
use wz_session_core::session_init_params::{
    KeepAliveConf, LinkRxConf, SessionInitParams, TxQueueConf,
};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::zid_hex::zid_to_zenoh_hex;

/// zenohd prints its resolved config on this line before doing anything else.
// barrier-origin: zenohd "Initial conf:" -- `zenohd/src/main.rs` @ `Initial conf:`
const RESOLVED_CONF_MARKER: &str = "Initial conf:";

/// zenohd's own line for the thing a DIALLER depends on: the listener is up.
///
/// R2091 — separate from [`RESOLVED_CONF_MARKER`] because the two are not the
/// same event and the drop-in leg was gated on the wrong one. Measured on this
/// tree: a TCP connect issued 0.1 ms after `Initial conf:` is REFUSED, and the
/// port becomes connectable **34 ms later** — so a leg that spawns a dialler on
/// the conf line races a bind that has not happened, and loses. That leg had
/// been red on this machine at HEAD, four runs out of four, with a diagnosis
/// ("never established a session") that named no cause. The other legs here
/// only READ the resolved config out of that line and are correct to wait on
/// it; only a leg that connects needs this one.
///
/// R2230 (open-debt item 579) — this is `common::ZENOHD_LISTENER_LINE` now,
/// re-exported rather than spelled, and the constant it points at records why.
/// In short: the line quoted here used to be
/// `tracing::info!("Zenoh can be reached at: {}", locator)` over ALL locators,
/// and the pinned 1.10.0 narrowed it to the non-loopback ones
/// (`orchestrator.rs:610` iterating `get_locators_noloopback()`). Every leg in
/// this file binds loopback, so the old marker cannot fire here at all.
use wz_integration_tests::common::ZENOHD_LISTENER_LINE as LISTENER_UP_MARKER;

/// How long to wait for zenohd to print its resolved config.
const STARTUP_BUDGET: Duration = Duration::from_secs(30);

/// How long to wait for the demo to reach steady state over a loopback TCP
/// link. Deliberately tight: a generous deadline is how a leg comes to be
/// satisfied by something other than the thing under test.
const DEMO_BUDGET: Duration = Duration::from_secs(20);

/// The line the demo logs once its session is open.
const DEMO_ESTABLISHED: &str = "session Established";

/// The operator's file. Deliberately written the way a hand-maintained config
/// is — comments, a bare key, a single-quoted string, a trailing comma — so
/// the leg exercises the JSON5 the reference documents rather than the strict
/// JSON wz's own emitter happens to produce.
///
/// Every value is chosen AWAY from zenoh's default (batch_size 4096 vs 65535,
/// lease 8000 vs 10000, max_links 3 vs 1, max_sessions 7 vs 1000, qos off vs
/// on, compression on vs off, timestamping on vs off, adminspace write on vs
/// off), so the two implementations cannot agree by both landing on a default.
fn operator_config(port: u16) -> String {
    format!(
        r#"/// The deployment's own zenoh config, as it sits on disk.
{{
  mode: 'router',                       // single-quoted, JSON5
  id: "a1b2c3d4",
  namespace: "demo/ns",
  queries_default_timeout: 11000,
  routing: {{ interests: {{ timeout: 9000 }} }},
  listen: {{
    endpoints: ["tcp/127.0.0.1:{port}",],   /* trailing comma */
  }},
  // R2958 (open-debt item 840) — `delay` and `connect_scouted`, honoured by
  // R2950 and moved away from upstream's 500 / true per this fixture's rule.
  scouting: {{ multicast: {{ enabled: false }}, timeout: 2500, delay: 250 }},
  open: {{ return_conditions: {{ connect_scouted: false }} }},
  timestamping: {{ enabled: true }},
  // R2650 — the first interceptor key with a reader. The shape is the one a
  // REAL zenohd was measured to start on, not the one upstream's commented
  // example shows: that block has never been parsed by a shipping binary, and
  // this tree has already been bitten once by copying such an example (a
  // quoted transport weight panics zenohd 1.10.0).
  low_pass_filter: [
    {{ id: "filter1",
       interfaces: ["lo"],
       link_protocols: ["tcp"],
       flows: ["ingress", "egress"],
       messages: ["put", "delete", "query", "reply"],
       key_exprs: ["demo/**"],
       size_limit: 8192 }},
  ],
  adminspace: {{ enabled: true, permissions: {{ read: true, write: true }} }},
  transport: {{
    unicast: {{
      max_links: 3,
      // R2758 — 7, away from upstream's 1000, per this fixture's own rule.
      max_sessions: 7,
      lowlatency: false,
      qos: {{ enabled: false }},
      compression: {{ enabled: true }},
    }},
    // 9, away from upstream's 1000, per this fixture's own rule.
    multicast: {{ max_sessions: 9, qos: {{ enabled: true }} }},
    shared_memory: {{ enabled: false }},
    link: {{
      tls: {{
        root_ca_certificate: "/etc/wz/ca.pem",
        listen_certificate: "/etc/wz/server.pem",
        listen_private_key: "/etc/wz/server.key",
        so_rcvbuf: 12288,
        so_sndbuf: 24576,
      }},
      tcp: {{ so_rcvbuf: 4096, so_sndbuf: 8192 }},
      tx: {{ batch_size: 4096, lease: 8000, threads: 8 }},
    }},
  }},
  // Keys zenoh knows and wz does not honour, present the way they are in a
  // real file: the ingest must REPORT these, not refuse them and not swallow
  // them. R311y844 removed `queries_default_timeout` from HERE rather than
  // from the top of the file: it is honoured now, and a real zenohd refuses a
  // DUPLICATE field as flatly as an unknown one ("duplicate field
  // `queries_default_timeout`"), which is how the doubled key was found.
  metadata: {{ name: 'strawberry' }},
}}
"#
    )
}

/// The same file with ONE key neither implementation knows. Used by the
/// acceptance-boundary leg, where both are required to refuse it.
fn operator_config_with_a_typo(port: u16) -> String {
    operator_config(port).replace("queries_default_timeout:", "queries_defualt_timeout:")
}

/// The census config: enough to start a node and NOTHING optional.
///
/// The surface a resolved config exposes is a function of the config it was
/// given, which is a real property rather than an inconvenience — several
/// upstream keys are opaque SUBTREES that serialise as one `null` leaf when
/// unset and as their own contents when filled in. Measured: the census run
/// against [`operator_config`] reported `metadata/name` where the canonical
/// surface has `metadata`, because that fixture fills the subtree in. So the
/// denominator has to come from a config that fills in nothing, or the census
/// would be measuring the fixture.
fn census_config(port: u16) -> String {
    format!(
        r#"{{
  mode: "peer",
  listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
  scouting: {{ multicast: {{ enabled: false }} }},
}}
"#
    )
}

/// Write `json5` where zenohd can read it.
///
/// The `.json5` SUFFIX is load-bearing: zenoh dispatches its config parser on
/// the file EXTENSION and panics on a file without one.
fn staged_config(json5: &str) -> NamedTempFile {
    let mut file = tempfile::Builder::new()
        .suffix(".json5")
        .tempfile()
        .expect("config tempfile");
    file.write_all(json5.as_bytes()).expect("write config");
    file.flush().expect("flush config");
    file
}

/// Spawn zenohd on `config_path` and nothing else — the config file is the
/// sole input, which is the claim under test. `--rest-http-port none` is the
/// one exception, because the REST plugin binds a fixed default port that two
/// concurrent zenohds would collide on for reasons unrelated to the config.
fn spawn_on_config(label: &'static str, config_path: &std::path::Path) -> (ChildGuard, File) {
    let capture = tempfile::tempfile().expect("tempfile for zenohd output");
    let out = capture.try_clone().expect("dup zenohd stdout handle");
    let err = capture.try_clone().expect("dup zenohd stderr handle");
    let mut command = Command::new(zenohd_binary());
    command
        .arg("-c")
        .arg(config_path)
        .arg("--rest-http-port")
        .arg("none")
        // R2230 (open-debt item 579) — PIN the level, because
        // `LISTENER_UP_MARKER` is a `debug!` since the pin move. `Initial conf:`
        // is an `info!` and the legs that only read it were fine either way; the
        // two legs that wait on the LISTENER were not, and an unpinned filter
        // also let an inherited RUST_LOG decide whether this file passes.
        .env("RUST_LOG", "z=debug")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    (
        ChildGuard::wrap(label, command.spawn().expect("spawn zenohd")),
        capture,
    )
}

/// zenoh's OWN resolved config, parsed with wz's own JSON5 reader.
///
/// Using wz's reader on zenoh's output is deliberate rather than convenient:
/// the same parser has to survive a document it did not write, produced by the
/// implementation being replaced.
fn resolved_config_of(captured: &str) -> Json5Value {
    let line = captured
        .lines()
        .find(|l| l.contains(RESOLVED_CONF_MARKER))
        .unwrap_or_else(|| panic!("zenohd printed no {RESOLVED_CONF_MARKER} line\n{captured}"));
    let (_, body) = line
        .split_once(RESOLVED_CONF_MARKER)
        .expect("the marker is in the line");
    json5::parse(body.trim())
        .unwrap_or_else(|e| panic!("wz cannot read zenohd's own resolved config: {e}\n{body}"))
}

/// One resolved value in the spelling wz's own side renders it in, so the two
/// are literally comparable.
///
/// R2073 — extracted from the differential leg below rather than copied for the
/// silence leg. Two renderers would be two opinions about how a number or an
/// array is spelled, and the whole point of both legs is that one side's answer
/// is compared to the other's without a translation step in between.
/// R2652 — one string as [`render_resolved`] renders a `Json5Value::String`:
/// wrapped in quotes.
///
/// It exists because the defaults leg's `claims` table cannot hold a string
/// LITERAL in a value position — `config_key_fixture_gate.py` reads that table
/// with a regex over `("key",` and would report the literal as a honoured key it
/// cannot find. Building the quotes character by character keeps the row's value
/// derived from wz's own struct while leaving the gate exactly one key to read.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    out.push_str(text);
    out.push('"');
    out
}

fn render_resolved(value: &Json5Value) -> String {
    match value {
        Json5Value::Bool(b) => b.to_string(),
        Json5Value::Number(n) => n.clone(),
        Json5Value::String(s) => format!("\"{s}\""),
        Json5Value::Array(items) => {
            let joined: Vec<String> = items
                .iter()
                .map(|i| match i {
                    Json5Value::String(s) => format!("\"{s}\""),
                    // An object member (a `plugins_loading/search_dirs` spec) as its
                    // JSON text, for the reason the object arm below gives.
                    other => other.to_json5_text(),
                })
                .collect();
            format!("[{}]", joined.join(","))
        }
        // R2788 — an object, which the `plugins` claim is the first row to
        // compare: rendered as its JSON text, so an empty section reads `{}`
        // rather than the `Object([])` a Debug rendering would give.
        Json5Value::Object(_) => value.to_json5_text(),
        other => format!("{other:?}"),
    }
}

// wz-proves: none -- for the reason its emit-direction sibling
// (zenoh_config_emit_zenohd_interop) records: `zenoh-config` is not an
// inventory atom, so A4-1 would reject the name, and registering one is a round
// with its own F=/P=/C= reason rather than a side effect of this file. zenohd
// genuinely adjudicates wz here -- it resolves the same bytes and wz is compared
// against its answer -- which is the foreign-witness shape, minus the registration.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn wz_reads_the_same_values_out_of_a_config_that_zenohd_does() {
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let source = operator_config(port);

    // wz reads the file. This happens BEFORE zenohd is started, so nothing
    // about the running node can have informed it.
    let ingest = ZenohNodeConfig::from_json5(&source)
        .unwrap_or_else(|e| panic!("wz cannot read the operator's config: {e}\n{source}"));

    let file = staged_config(&source);
    drop(reservation);
    let (guard, mut capture) = spawn_on_config("zenohd (operator config)", file.path());
    let captured = wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never printed its resolved config: {e}\n{source}"));
    let resolved = resolved_config_of(&captured);

    // What wz made of each honoured key, in the resolved tree's own spelling,
    // so the two sides are literally comparable.
    let wz = &ingest.config;
    let admin = wz.adminspace.expect("the fixture enables adminspace");
    let expected: Vec<(&str, String)> = vec![
        ("mode", format!("\"{}\"", wz.mode.to_str())),
        // R2859 — `metadata` is honoured whole since R2857 (`a7edeb52`), so the
        // file's value is compared here rather than reported as ignored below;
        // that list still named it, which is the hosted Layer Z red on
        // 36086732537 / 36088995113. Rendered as its JSON text, as the
        // `plugins` object row is.
        (
            "metadata",
            wz.metadata
                .as_ref()
                .map(|value| value.to_json5_text())
                .unwrap_or_default(),
        ),
        (
            "listen/endpoints",
            format!("[\"{}\"]", wz.listen.join("\",\"")),
        ),
        (
            "scouting/multicast/enabled",
            wz.multicast_scouting.to_string(),
        ),
        ("timestamping/enabled", wz.timestamping.to_string()),
        ("transport/unicast/max_links", wz.max_links.to_string()),
        (
            "transport/unicast/max_sessions",
            wz.max_sessions.to_string(),
        ),
        ("transport/unicast/lowlatency", wz.lowlatency.to_string()),
        ("transport/unicast/qos/enabled", wz.qos.to_string()),
        (
            "transport/unicast/compression/enabled",
            wz.compression.to_string(),
        ),
        ("transport/link/tx/batch_size", wz.batch_size.to_string()),
        ("transport/link/tx/lease", wz.lease_ms.to_string()),
        ("adminspace/enabled", String::from("true")),
        ("adminspace/permissions/read", admin.read.to_string()),
        ("adminspace/permissions/write", admin.write.to_string()),
        // R311y844 — the ten keys wz already acted on and could not be told.
        // These are the rows that make the promotion a MEASUREMENT: a key wz
        // reads at the wrong path reads zenoh's default here rather than going
        // missing, which is the silent failure this leg exists to catch.
        ("id", format!("\"{}\"", wz.id.clone().unwrap_or_default())),
        (
            "namespace",
            format!("\"{}\"", wz.namespace.clone().unwrap_or_default()),
        ),
        (
            "queries_default_timeout",
            wz.queries_default_timeout_ms
                .expect("the fixture names it")
                .to_string(),
        ),
        (
            "routing/interests/timeout",
            wz.interests_timeout_ms
                .expect("the fixture names it")
                .to_string(),
        ),
        (
            "scouting/timeout",
            wz.scouting_timeout_ms
                .expect("the fixture names it")
                .to_string(),
        ),
        // R2958 (open-debt item 840) — the two peer start-window keys R2950
        // honoured, compared rather than only named.
        (
            "scouting/delay",
            wz.scouting_delay_ms
                .expect("the fixture names it")
                .to_string(),
        ),
        (
            "open/return_conditions/connect_scouted",
            wz.open_connect_scouted
                .expect("the fixture names it")
                .to_string(),
        ),
        (
            "transport/multicast/qos/enabled",
            wz.multicast_qos.to_string(),
        ),
        (
            "transport/multicast/max_sessions",
            wz.multicast_max_sessions.to_string(),
        ),
        (
            "transport/shared_memory/enabled",
            wz.shared_memory.to_string(),
        ),
        (
            "transport/link/tls/root_ca_certificate",
            format!("\"{}\"", wz.tls_root_ca.clone().unwrap_or_default()),
        ),
        (
            "transport/link/tls/listen_certificate",
            format!(
                "\"{}\"",
                wz.tls_listen_certificate.clone().unwrap_or_default()
            ),
        ),
        (
            "transport/link/tls/listen_private_key",
            format!(
                "\"{}\"",
                wz.tls_listen_private_key.clone().unwrap_or_default()
            ),
        ),
        // R2593 — the per-link-kind socket buffers, each a distinct value so a
        // reader that swapped two paths reads the wrong number here.
        (
            "transport/link/tcp/so_rcvbuf",
            format!(
                "{:?}",
                wz.link_socket_buffers.tcp_so_rcvbuf.unwrap_or_default()
            ),
        ),
        (
            "transport/link/tcp/so_sndbuf",
            format!(
                "{:?}",
                wz.link_socket_buffers.tcp_so_sndbuf.unwrap_or_default()
            ),
        ),
        (
            "transport/link/tls/so_rcvbuf",
            format!(
                "{:?}",
                wz.link_socket_buffers.tls_so_rcvbuf.unwrap_or_default()
            ),
        ),
        (
            "transport/link/tls/so_sndbuf",
            format!(
                "{:?}",
                wz.link_socket_buffers.tls_so_sndbuf.unwrap_or_default()
            ),
        ),
    ];

    for (path, wz_says) in &expected {
        let zenoh_says = resolved
            .get(path)
            .unwrap_or_else(|| panic!("zenohd's resolved config has no {path}\n{captured}"));
        let rendered = render_resolved(zenoh_says);
        assert_eq!(
            &rendered, wz_says,
            "{path}: zenohd resolved {rendered}, wz read {wz_says}\nsource:\n{source}"
        );
    }

    // `connect/endpoints` is the one honoured key the fixture leaves out, and
    // BOTH sides have to agree it is empty — a reader that invented a value
    // here would be as wrong as one that dropped a real one.
    assert!(wz.connect.is_empty());
    assert_eq!(
        resolved.get("connect/endpoints"),
        Some(&Json5Value::Array(Vec::new()))
    );

    // The keys the file carries that wz has no opinion about must have been
    // REPORTED, not silently dropped — and zenohd must have honoured them,
    // which is what makes them wz's gap rather than a bad fixture.
    // R311y844 — `queries_default_timeout` left this list because wz honours it
    // now; it was never a key wz could not act on (`--query-timeout-ms` has
    // carried it for rounds), only one the reader had not been taught.
    // R2859 — `metadata/name` left this list with R2857, which made the reader
    // honour `metadata`; it is compared in `expected` above instead.
    assert_eq!(ingest.ignored, vec!["transport/link/tx/threads"]);
    assert_eq!(
        resolved.get("transport/link/tx/threads"),
        Some(&Json5Value::Number(String::from("8"))),
        "the fixture's unhonoured key is one zenohd itself applied"
    );

    drop(guard);
}

// wz-proves: none -- same registration gap as the differential leg above.
/// R2073 (open-debt item 216) — what each implementation falls back to when the
/// operator's file says NOTHING, key by key.
///
/// ## Why the differential leg above cannot ask this
///
/// Its fixture moves EVERY value away from a default on purpose, so the two
/// implementations cannot agree by both landing on one. That is the right shape
/// for "did wz read what zenohd read", and it is structurally blind to the
/// question underneath it: a drop-in is handed a file that omits most keys, and
/// what the node then does is decided by whichever default each side carries.
/// Two readers can agree on every stated byte and still describe two different
/// nodes. `ZenohNodeConfig::default`'s own doc makes exactly this promise —
/// "zenoh's own defaults for the subset this struct covers, so a caller that
/// overrides one field is not silently redefining the other ten" — and until
/// this leg nothing measured it.
///
/// ## What is comparable, and what would be a category error
///
/// Only the fields that answer with a VALUE for a silent file are claims about
/// what the node does. The `Option` fields are not: `None` there means "the file
/// gave no instruction", which is a record of the DOCUMENT, while zenohd's tree
/// is a RESOLUTION. Comparing the two would be comparing different kinds of
/// statement, and `adminspace` is the trap that makes it concrete — wz's `None`
/// is documented as leaving the block out, while a real zenohd resolves
/// `adminspace/enabled: true`. That pair is pinned below as what it is, rather
/// than asserted as an equality it was never meant to satisfy.
///
/// ## The oracle's own blind spot, named rather than left implicit
///
/// A key a real zenohd resolves to `null` is one the tree has no answer for,
/// and upstream's actual default for it lives in its config crate instead.
/// MEASURED this round rather than assumed: `timestamping/enabled` resolves to
/// `null` under BOTH `mode: "peer"` and `mode: "router"`, while upstream's
/// declared default is per-whatami (`DEFAULT_CONFIG.json5:206`,
/// `{ router: true, peer: false, client: false }`, read at the pinned
/// checkout). wz carries a flat `bool` there, so it agrees with a peer and
/// differs from a ROUTER, and no resolved tree can ever show that. Those keys
/// are listed below so a green run cannot be read as coverage of them.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn the_defaults_each_implementation_falls_back_to_are_pinned_against_a_real_zenohd() {
    // The three keys the census fixture states. Everything else in the upstream
    // surface is silent in it, which is this leg's premise and is asserted
    // below rather than trusted.
    const STATED: &[&str] = &["mode", "listen/endpoints", "scouting/multicast/enabled"];

    // Keys a real zenohd resolves to `null` for a silent file: the tree has no
    // answer, so this leg deliberately does NOT compare them, and says so.
    const THE_TREE_ANSWERS_NULL: &[&str] = &[
        // §5.23 `adminspace-core` — upstream's field is a bare `Value` with no
        // default of its own (`commons/zenoh-config/src/lib.rs` @
        // `metadata: Value,`), so a silent file resolves it to `null`. Unlike
        // the rows below, that `null` IS the value upstream serves, and it is
        // wz's too: `WzConfig::admin_metadata_json` answers `null` for a
        // config that never set the key.
        "metadata",
        "id",
        "namespace",
        "queries_default_timeout",
        "routing/interests/timeout",
        "scouting/timeout",
        // Item 751 (step 7d-2) — MEASURED on zenohd 1.10.1 (the pinned oracle) with this leg's
        // silent census file: `"gateway":{"south":null}`, and its debug print of the loaded
        // config says `gateway: GatewayConf { south: None }`. The pinned `DEFAULT_CONFIG.json5`
        // does state `south: "auto"`, but that file documents the default and is not what a
        // zenohd with a file loads under it: the preset is applied where the key is read. So the
        // tree has no value to compare, as for the keys above. What wz does with the same
        // silence is asserted below, where the claims are, as the preset the reader's writer
        // spells.
        "gateway/south",
        // R2958 (open-debt item 840) — MEASURED on zenohd 1.10.0 with this
        // leg's silent census file: `"scouting":{"delay":null,…}` and
        // `"open":{"return_conditions":{"connect_scouted":null,…}}`. Both are
        // `Option` fields whose defaults (500, `true`) are applied at the read
        // site (`zenoh/src/net/runtime/orchestrator.rs` @
        // `unwrap_or_default!(guard.scouting().delay())`), as for the key above.
        "scouting/delay",
        "open/return_conditions/connect_scouted",
        "transport/link/tls/root_ca_certificate",
        "transport/link/tls/listen_certificate",
        "transport/link/tls/listen_private_key",
        // The connecting side of the same three, classed on the same sentence: DEFAULT_CONFIG
        // carries `connect_private_key: null` and `connect_certificate: null` beside the
        // listening pair. `protocols` is an optional whitelist whose silence means every
        // protocol the build supports, so the tree has no list to compare.
        // (`commons/zenoh-config/src/lib.rs` @ `pub protocols: Option<Vec<String>>,`)
        "transport/link/tls/connect_certificate",
        "transport/link/tls/connect_private_key",
        "transport/link/protocols",
        // MEASURED on a running zenohd with a silent file: the two TLS booleans of the
        // connecting side resolve to `null` although DEFAULT_CONFIG states `enable_mtls: false`
        // and `verify_name_on_connect: true`, because they are `Option` fields whose defaults
        // are applied where they are read. wz's reader leaves each unset for silence and the
        // open applies the same two (`unwrap_or(false)` and `unwrap_or(true)`).
        "transport/link/tls/enable_mtls",
        "transport/link/tls/verify_name_on_connect",
        // The expiry teardown is the third of those `Option` booleans, declared beside them
        // (`commons/zenoh-config/src/lib.rs` @ `close_link_on_expiration: Option<bool>,`) with
        // its `false` applied where it is read, so a silent file resolves it to null on the
        // same reasoning. DERIVED from the declaration, not measured on a running zenohd: if a
        // hosted run shows the tree answering `false`, move the key into `claims`.
        "transport/link/tls/close_link_on_expiration",
        // R2593 — MEASURED on a running zenohd with no file key: its resolved
        // tree prints `"tcp":{"so_rcvbuf":null,"so_sndbuf":null}` and the same
        // two nulls inside `tls`. No buffer size is a kernel default, which the
        // resolved tree cannot show.
        "transport/link/tcp/so_rcvbuf",
        "transport/link/tcp/so_sndbuf",
        "transport/link/tls/so_rcvbuf",
        "transport/link/tls/so_sndbuf",
        // An `Option<u32>` with no default upstream
        // (`commons/zenoh-config/src/lib.rs` @ `file_access_mask: Option<u32>`), so a silent file
        // resolves it to null: the mode a unixpipe link takes is then the link's own default,
        // which the resolved tree cannot show.
        "transport/link/unixpipe/file_access_mask",
        // R2568 — honoured by R2567 and left unclassed, which this leg's own
        // gate caught. Upstream states no value for it either: DEFAULT_CONFIG
        // carries `dictionary_file: null` beside `user` and `password`, so the
        // resolved tree answers null exactly as it does for the TLS paths above.
        "transport/auth/usrpwd/dictionary_file",
        // The usrpwd initiator credential, classed on the sentence above: DEFAULT_CONFIG carries
        // `user` and `password` as `null` beside the dictionary, so a silent file resolves each
        // to null and the tree has no default to compare.
        "transport/auth/usrpwd/user",
        "transport/auth/usrpwd/password",
        // R2627 — the four pubkey identity keys, classed the way the dictionary
        // above is and on the same kind of evidence: the pinned upstream's
        // `DEFAULT_CONFIG.json5` carries `public_key_pem`, `private_key_pem`,
        // `public_key_file` and `private_key_file` all as `null`, so a silent
        // file resolves each to null and the tree has no default to compare.
        "transport/auth/pubkey/private_key_file",
        "transport/auth/pubkey/private_key_pem",
        "transport/auth/pubkey/public_key_file",
        "transport/auth/pubkey/public_key_pem",
        "scouting/multicast/address",
        "scouting/multicast/interface",
        "scouting/multicast/ttl",
        "scouting/multicast/listen",
        // R2652 — the three `access_control` LISTS, MEASURED on this binary with
        // a file that never names the subtree: it resolves
        // `"policies":null,"rules":null,"subjects":null` while giving the two
        // scalars beside them real defaults (`false` and `"deny"`, which is why
        // those two are compared instead). Upstream's own types say the same
        // thing — the lists are `Option<Vec<_>>` and the scalars are not — so
        // "absent" and "empty" are different documents here, unlike
        // `downsampling` and `low_pass_filter`, which resolve to `[]`.
        "access_control/policies",
        "access_control/rules",
        "access_control/subjects",
        // R2142 — R2141 moved these two into `HONOURED_CONFIG_KEYS` and did not
        // class them here, which is what redded hosted Layer Z (run
        // 33022841480). MEASURED rather than assumed, the way this leg's doc
        // requires: a real zenohd on the silent census config resolves BOTH to
        // `null` (upstream's declared defaults are per-whatami --
        // `autoconnect: { router: [], peer: ["router","peer"], client:
        // ["router"] }` and `autoconnect_strategy: { peer: { to_router:
        // "always", to_peer: "always" } }`, DEFAULT_CONFIG.json5:149/:162), so
        // the resolved tree cannot show them and this leg must not pretend to
        // compare them.
        "scouting/multicast/autoconnect",
        "scouting/multicast/autoconnect_strategy",
        "connect/retry",
        // R2159 (open-debt item 229) — MEASURED this round on the census
        // fixture, the way this leg's doc requires rather than inferred from
        // `connect/retry` sitting above them: a real zenohd resolves
        //   connect = {"endpoints":[],"exit_on_failure":null,"retry":null,
        //              "timeout_ms":null}
        //   listen  = {"endpoints":["tcp/127.0.0.1:PORT"],"exit_on_failure":null,
        //              "retry":null,"timeout_ms":null}
        // so all five answer `null` and the tree has nothing to compare. Their
        // upstream defaults live in the config crate instead
        // (`defaults.rs:35-58`), and for the two `connect/*` scalars they are
        // per-whatami, which is the same blind spot `timestamping/enabled`
        // below names.
        "connect/exit_on_failure",
        "connect/timeout_ms",
        "listen/exit_on_failure",
        "listen/retry",
        "listen/timeout_ms",
        // The one where wz DOES carry a flat default and upstream's is a
        // function of `mode`. See this leg's doc: not a gap in the fixture, a
        // limit of the oracle.
        //
        // R2230 (open-debt items 579 / 582) — `routing/peer/mode` LEFT this list.
        // It is not a key the tree answers `null` for any more; the pinned
        // 1.10.0 does not put it in the tree AT ALL, because upstream retired it
        // to a `skip_serializing` deprecated shim. `Some(Null)` and `None` are
        // different findings and this list only ever meant the first, so the
        // key is now asserted by the loop below instead — the stronger claim,
        // and the one that reds if upstream ever brings it back.
        "timestamping/enabled",
        // R2626 — `timestamping/drop_future_timestamp`, and it is here for the
        // `connect/*` scalars' reason rather than its sibling's above. That one
        // is listed because upstream's default is a function of `mode`; this
        // one's default is FLAT (`false`). What puts it here is where the
        // default LIVES: upstream declares the field as an Option
        // (`commons/zenoh-config/src/lib.rs`
        // @ `            drop_future_timestamp: Option<bool>,`) and applies the
        // default only at the read site
        // (`zenoh/src/net/routing/dispatcher/tables.rs`
        // @ `            unwrap_or_default!(config.timestamping().drop_future_timestamp());`),
        // with the constant in `commons/zenoh-config/src/defaults.rs`
        // @ `    pub const drop_future_timestamp: bool = false;`. A silent file
        // therefore leaves the Option `None` and the resolved tree has nothing
        // to answer with.
        //
        // ⚠ DERIVED FROM THE DECLARATION, NOT FROM A RUNNING TREE: this leg is
        // `#[ignore]` and needs a built zenohd, which this round had no way to
        // consult. If a hosted run ever shows the tree answering `false` here,
        // the honest move is to MOVE the key into `claims` and compare it, not
        // to leave it excepted because the exception is quieter.
        "timestamping/drop_future_timestamp",
    ];

    // `adminspace` is a BLOCK on wz's side and three resolved leaves on
    // zenohd's, so the two are different kinds of statement rather than two
    // answers to one question.
    const A_BLOCK_ON_ONE_SIDE_AND_LEAVES_ON_THE_OTHER: &[&str] = &[
        "adminspace/enabled",
        "adminspace/permissions/read",
        "adminspace/permissions/write",
    ];

    // Keys the zenohd BINARY sets over whatever its file says, so its resolved tree
    // answers the binary's value and not the default a file gets from the library
    // (`zenohd/src/main.rs` @ `config.plugins_loading.set_enabled(true).unwrap();`).
    // wz's library reading carries the document's value, `None` for silence, and its
    // daemon reading carries the binary's `true`; all three are asserted below.
    const THE_ZENOHD_BINARY_SETS_IT: &[&str] = &["plugins_loading/enabled"];

    let reservation = PortReservation::pick();
    let port = reservation.port();
    let source = census_config(port);

    let ingest = ZenohNodeConfig::from_json5(&source)
        .unwrap_or_else(|e| panic!("wz cannot read the census config: {e}\n{source}"));

    // ANTI-VACUITY: the whole leg is about SILENCE, so a fixture that had grown
    // a key would quietly narrow it. The premise is asserted, not assumed.
    let mut named = ingest.named.clone();
    named.sort_unstable();
    let mut stated = STATED.to_vec();
    stated.sort_unstable();
    assert_eq!(
        named, stated,
        "the census fixture must state these keys and no others, or this leg is \
         measuring the fixture instead of the defaults\n{source}"
    );

    let file = staged_config(&source);
    drop(reservation);
    let (guard, mut capture) = spawn_on_config("zenohd (silent config)", file.path());
    let captured = wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never printed its resolved config: {e}\n{source}"));
    let resolved = resolved_config_of(&captured);

    // Every key where wz's struct answers with a value for a silent file, in
    // the resolved tree's own spelling.
    let wz = &ingest.config;
    let claims: Vec<(&str, String)> = vec![
        ("connect/endpoints", String::from("[]")),
        // R2633 — in `claims` and not `THE_TREE_ANSWERS_NULL`, because a silent
        // file leaves this key resolving to an EMPTY LIST rather than to null
        // (measured against this same binary before the class was chosen), and
        // wz's struct answers with the same empty list. The row is what notices
        // if either side starts inventing a weight nobody configured.
        (
            "routing/router/linkstate/transport_weights",
            String::from("[]"),
        ),
        // R2650 — the same class and the same reason, MEASURED against this
        // binary rather than inherited from the row above: a zenohd whose file
        // never mentions `low_pass_filter` renders it as `[]`, not `null`, so
        // the tree DOES answer here and the key is comparable. wz's struct
        // answers with the same empty list, and this row is what notices if
        // either side starts inventing a filter nobody configured.
        ("low_pass_filter", String::from("[]")),
        // R2651 — same class and same measurement: a zenohd whose file never
        // mentions `downsampling` renders it `[]`, not `null`, so the tree
        // answers and the key is comparable.
        ("downsampling", String::from("[]")),
        // `qos/network` -- the same class as the two rows above: upstream types it as a
        // list with a default (`commons/zenoh-config/src/lib.rs` @ `network: Vec<QosOverwriteItemConf>,`),
        // so a silent file resolves it to `[]`, and wz's struct answers with the same empty
        // list, which is asserted below rather than rendered here.
        ("qos/network", String::from("[]")),
        // R2652 — the two `access_control` leaves the tree ANSWERS for a silent
        // file, measured against this binary: `"enabled":false` and
        // `"default_permission":"deny"`. Their three siblings resolve to `null`
        // and are classed there instead, so this one subtree is split across two
        // classes — which is the measurement, not an inconsistency: upstream
        // gives the two scalars schema defaults and leaves the three lists
        // absent.
        //
        // ⚠ `default_permission` is rendered through [`quoted`] rather than a
        // `format!`, and that is the weights row's trap paid twice rather than
        // once: this table is read by `config_key_fixture_gate.py` with a regex
        // over `("key",`, and ANY string literal in the value position reads as
        // a second key. `format!("{:?}", …)` was the first cut and the gate
        // reported a honoured key named `{:?}`. The helper has no literal, and
        // the value still comes off wz's own struct, so a wz-side default that
        // stopped matching upstream's would still red here.
        (
            "access_control/enabled",
            wz.access_control.enabled.to_string(),
        ),
        (
            "access_control/default_permission",
            quoted(&wz.access_control.default_permission),
        ),
        ("transport/unicast/max_links", wz.max_links.to_string()),
        (
            "transport/unicast/max_sessions",
            wz.max_sessions.to_string(),
        ),
        (
            "transport/unicast/open_timeout",
            wz.open_timeout_ms.to_string(),
        ),
        ("transport/unicast/lowlatency", wz.lowlatency.to_string()),
        ("transport/unicast/qos/enabled", wz.qos.to_string()),
        (
            "transport/unicast/compression/enabled",
            wz.compression.to_string(),
        ),
        ("transport/link/tx/batch_size", wz.batch_size.to_string()),
        ("transport/link/tx/lease", wz.lease_ms.to_string()),
        // Upstream serializes its `Bits` by name (32bit, quoted), so a silent file resolves to
        // the name and wz's struct answers with its own width's.
        (
            "transport/link/tx/sequence_number_resolution",
            quoted(wz.sn_resolution.zenoh_name()),
        ),
        // R2925 — the queue sizes and the two congestion waits: zenohd resolves
        // a silent file to numbers (2 per priority, 1000 and 5000000
        // microseconds), so each is compared against wz's own default.
        (
            "transport/link/tx/queue/size/control",
            wz.tx_queue.sizes[0].to_string(),
        ),
        (
            "transport/link/tx/queue/size/real_time",
            wz.tx_queue.sizes[1].to_string(),
        ),
        (
            "transport/link/tx/queue/size/interactive_high",
            wz.tx_queue.sizes[2].to_string(),
        ),
        (
            "transport/link/tx/queue/size/interactive_low",
            wz.tx_queue.sizes[3].to_string(),
        ),
        (
            "transport/link/tx/queue/size/data_high",
            wz.tx_queue.sizes[4].to_string(),
        ),
        (
            "transport/link/tx/queue/size/data",
            wz.tx_queue.sizes[5].to_string(),
        ),
        (
            "transport/link/tx/queue/size/data_low",
            wz.tx_queue.sizes[6].to_string(),
        ),
        (
            "transport/link/tx/queue/size/background",
            wz.tx_queue.sizes[7].to_string(),
        ),
        (
            "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
            wz.tx_queue.wait_before_drop_us.to_string(),
        ),
        (
            "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
            wz.tx_queue.max_wait_before_drop_fragments_us.to_string(),
        ),
        (
            "transport/link/tx/queue/congestion_control/block/wait_before_close",
            wz.tx_queue.wait_before_close_us.to_string(),
        ),
        (
            "transport/link/tx/queue/batching/enabled",
            wz.tx_queue.batching.to_string(),
        ),
        // Milliseconds in the tree, microseconds in wz's struct.
        (
            "transport/link/tx/queue/batching/time_limit",
            (wz.tx_queue.batching_time_limit_us / 1_000).to_string(),
        ),
        // A snake-case name in the tree, as upstream's serde spells it.
        (
            "transport/link/tx/queue/allocation/mode",
            quoted(wz.tx_queue.allocation.zenoh_name()),
        ),
        (
            "transport/link/rx/max_message_size",
            wz.link_rx.max_message_size.to_string(),
        ),
        // A plain `usize` upstream with its default applied at declaration (one widest batch),
        // so the tree answers it and wz's struct answers the same.
        (
            "transport/link/rx/buffer_size",
            wz.link_rx.buffer_size.to_string(),
        ),
        (
            "transport/multicast/qos/enabled",
            wz.multicast_qos.to_string(),
        ),
        (
            "transport/multicast/max_sessions",
            wz.multicast_max_sessions.to_string(),
        ),
        (
            "transport/shared_memory/enabled",
            wz.shared_memory.to_string(),
        ),
        // R2788 — `plugins`: a silent file resolves it to an EMPTY SECTION, not
        // to null (MEASURED against the local zenohd v1.10.0 on a silent peer
        // config: `"plugins":{}`), so the tree answers and the key is
        // comparable. wz's struct records the silence as `None`, and a node
        // holding `None` runs no plugin — the empty section's meaning — which is
        // asserted below rather than rendered here, for the literal-in-a-row
        // reason the weights row gives.
        ("plugins", String::from("{}")),
        // The two aggregate lists resolve to `[]` for a silent file (upstream's
        // aggregation block derives its default), and wz's two lists are empty, which is
        // asserted below rather than rendered here.
        ("aggregation/subscribers", String::from("[]")),
        ("aggregation/publishers", String::from("[]")),
        // The same for the stats filter list (upstream's stats block derives its default), and
        // wz's list is empty, asserted below.
        ("stats/filters", String::from("[]")),
        // A silent file resolves to upstream's default search list, a `current_exe_parent`
        // spec and five paths, and wz holds `None` for it, which searches that same list. The
        // list wz searches is rendered here through the tree's own renderer, so the two are one
        // spelling of one value.
        (
            "plugins_loading/search_dirs",
            render_resolved(
                &json5::parse(
                    &wz.plugin_search_dirs
                        .clone()
                        .unwrap_or_default()
                        .to_json5_text(),
                )
                .unwrap(),
            ),
        ),
    ];
    assert!(wz.connect.is_empty(), "the fixture states no connect list");
    assert!(
        wz.plugins.is_none(),
        "the fixture states no plugins section, so wz runs no plugin"
    );
    // R2633 — the claim above is the literal `[]`, so the value it stands for is
    // asserted here rather than formatted into the row: the gate that keeps this
    // table honest reads the row's KEY with a regex, and an expression holding a
    // string would read as a second key (measured — it did).
    assert!(
        wz.router_transport_weights.is_empty(),
        "the fixture states no transport weights"
    );
    assert!(
        wz.qos_network.is_empty(),
        "the fixture states no QoS overwrite rule"
    );
    assert!(
        wz.aggregation_subscribers.is_empty() && wz.aggregation_publishers.is_empty(),
        "the fixture states no aggregate"
    );
    assert!(
        wz.stats_filters.is_empty(),
        "the fixture states no stats filter"
    );
    // The key the tree cannot answer (`THE_TREE_ANSWERS_NULL`): a silent file leaves wz on the
    // `auto` preset, the one the pinned `DEFAULT_CONFIG.json5` documents.
    assert_eq!(
        gateway_south_json(&wz.gateway_south),
        "\"auto\"",
        "a file that never mentions gateway/south leaves the node on the auto preset"
    );

    for (path, wz_says) in &claims {
        let zenoh_says = resolved
            .get(path)
            .unwrap_or_else(|| panic!("zenohd's resolved config has no {path}\n{captured}"));
        // A key that STARTED resolving to null upstream would turn this row
        // into a comparison against nothing, which is the direction that reads
        // as coverage while measuring none.
        assert_ne!(
            zenoh_says,
            &Json5Value::Null,
            "{path} used to resolve to a value and now resolves to null; it \
             belongs in THE_TREE_ANSWERS_NULL, not here\n{captured}"
        );
        assert_eq!(
            &render_resolved(zenoh_says),
            wz_says,
            "{path}: a file that never mentions it starts a zenohd with {} and \
             a wz node with {wz_says} — two different nodes, and nothing said \
             so\n{captured}",
            render_resolved(zenoh_says),
        );
    }

    for path in THE_TREE_ANSWERS_NULL {
        assert_eq!(
            resolved.get(path),
            Some(&Json5Value::Null),
            "{path} is listed as one the tree cannot answer and a real zenohd \
             now resolves it; move it into the compared set\n{captured}"
        );
    }

    // R2230 (open-debt items 579 / 582) — the extension keys are ABSENT from the
    // tree, which is a different finding from resolving to `null` and is why
    // they are asserted here rather than in the list above.
    //
    // This is the leg's own witness for the split the round made: wz accepts
    // these keys and the pinned upstream does not carry them, so they are wz's
    // surface and not zenoh's. Upstream reviving one would red HERE as well as
    // in `upstream_carries_the_surface.py` — two instruments on different
    // machinery, because the classification is what the honoured fraction is
    // divided by.
    assert!(!WZ_EXTENSION_CONFIG_KEYS.is_empty());
    for path in WZ_EXTENSION_CONFIG_KEYS {
        assert_eq!(
            resolved.get(path),
            None,
            "{path} is claimed as a wz EXTENSION and the pinned zenohd carries \
             it in its own resolved tree — so it is upstream surface after all \
             and belongs back on HONOURED_CONFIG_KEYS or \
             UNHONOURED_UPSTREAM_CONFIG_KEYS\n{captured}"
        );
    }

    // The pair that is two kinds of statement, stated as that.
    assert!(
        wz.adminspace.is_none(),
        "wz's default leaves the block out — `None` is the document, not a \
         resolution"
    );
    assert_eq!(
        resolved.get("adminspace/enabled"),
        Some(&Json5Value::Bool(true)),
        "a real zenohd gives a silent file an ENABLED adminspace; wz's reader \
         has nothing to hand on\n{captured}"
    );
    assert_eq!(
        resolved.get("adminspace/permissions/read"),
        Some(&Json5Value::Bool(true)),
        "{captured}"
    );
    assert_eq!(
        resolved.get("adminspace/permissions/write"),
        Some(&Json5Value::Bool(false)),
        "{captured}"
    );
    assert_eq!(
        resolved.get("plugins_loading/enabled"),
        Some(&Json5Value::Bool(true)),
        "zenohd turns by-name plugin loading on over a silent file\n{captured}"
    );
    assert_eq!(
        wz.plugins_loading_enabled, None,
        "wz's library reading carries the silent document, not the zenohd binary's override"
    );
    // The same bytes read as zenohd reads its `--config`, which is what
    // `wz-ap-demo --config` does: the binary's writes over the file are the
    // values this zenohd resolved.
    let as_daemon = ZenohNodeConfig::from_json5_read_as(&source, ConfigReading::Daemon)
        .unwrap_or_else(|e| panic!("wz cannot read the census config as zenohd does: {e}"));
    assert_eq!(
        as_daemon.config.plugins_loading_enabled,
        Some(true),
        "wz's daemon reading leaves by-name plugin loading off where zenohd turns it on"
    );
    assert!(
        as_daemon.config.adminspace.is_some(),
        "wz's daemon reading hosts no adminspace where zenohd enables one\n{captured}"
    );

    // EXHAUSTIVE: every honoured key is in exactly one class. A key added to
    // the surface without a decision about its silent default reds here, which
    // is the only thing keeping this leg from going quietly narrow.
    let mut accounted: Vec<&str> = STATED
        .iter()
        .copied()
        .chain(claims.iter().map(|(k, _)| *k))
        .chain(THE_TREE_ANSWERS_NULL.iter().copied())
        .chain(A_BLOCK_ON_ONE_SIDE_AND_LEAVES_ON_THE_OTHER.iter().copied())
        .chain(THE_ZENOHD_BINARY_SETS_IT.iter().copied())
        .collect();
    accounted.sort_unstable();
    let before = accounted.len();
    accounted.dedup();
    assert_eq!(
        before,
        accounted.len(),
        "a key is accounted for twice: {accounted:?}"
    );
    let mut honoured: Vec<&str> = HONOURED_CONFIG_KEYS.to_vec();
    honoured.sort_unstable();
    assert_eq!(
        accounted, honoured,
        "every honoured key needs a decision about what wz falls back to when \
         the file is silent — compared, or named as one the tree cannot answer"
    );

    drop(guard);
}

// wz-proves: none -- same registration gap as the differential leg above.
/// R2076 (open-debt item 197) — the acceptance boundary, measured case by case
/// against a real zenohd instead of described.
///
/// ## What LEG 3 already covers, and what it cannot
///
/// `a_config_key_zenohd_refuses_is_one_wz_refuses_too` pins ONE shape: an
/// unknown key at the TOP level. Item 197's complaint is a level down — wz's
/// `upstream_knows` accepts anything BELOW a key it knows, while zenoh's own
/// derives carry `deny_unknown_fields`. The item recorded that as prose and
/// noted "no test tells the two apart today"; this leg is that test.
///
/// ## The measurement corrected BOTH sides of the record
///
/// Run this round against zenohd v1.5.0, not inferred: most nested typos ARE
/// refused (`transport.link.tls.root_ca_certificat`, `scouting.multicast.addres`,
/// `transport.link.tx.batch_siz`, and a bogus field inside `qos.network`,
/// `access_control.policies`, `downsampling`, `aggregation`, `low_pass_filter`).
/// Three subtrees are genuinely opaque and start anyway: `connect.retry`,
/// `plugins`, `metadata`. So item 197's "zenoh refuses nested typos too" was
/// right in general and wrong about `connect.retry`, while the code comment that
/// measured `connect.retry` was right about it and read as a general rule. The
/// truth is a THREE-entry exception list, and it is a fact about zenoh that only
/// zenoh can be asked.
///
/// ## Why the rows below both agree and disagree, and why that is the finding
///
/// wz's prefix rule is mostly neutralised downstream: a typo under an HONOURED
/// key reaches a typed reader that refuses it anyway, so the two implementations
/// land in the same place by different routes. Where nothing type-checks — a
/// typo under an UNHONOURED key, which wz never reads — the prefix rule is the
/// only thing looking, and it says yes while zenohd refuses to start. That is
/// the leak, stated as a pinned SET rather than a count so that TIGHTENING the
/// boundary (the next round's work) fails here too, and cannot quietly widen the
/// refusals onto a config zenohd accepts.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn the_acceptance_boundary_is_measured_against_zenohd_case_by_case() {
    /// (label, the fragment added to an otherwise minimal config,
    ///  does a real zenohd START on it, does wz's reader ACCEPT it,
    ///  and when zenohd refuses — the REASON its message must carry)
    ///
    /// A row where the two booleans differ is a recorded divergence, not a
    /// passing grade. They are here so the set cannot change unnoticed.
    ///
    /// R2077 added the fifth column, and it is the fix for this leg's own first
    /// defect: a row can refuse for a reason that has nothing to do with its
    /// label and still look green. "zenohd said no" is not the measurement —
    /// "zenohd said no BECAUSE of the thing this row is about" is. Accepting
    /// rows carry an empty reason and never reach the check.
    const BOUNDARY: &[(&str, &str, bool, bool, &str)] = &[
        // Both refuse: the shape LEG 3 already pins, kept here as the control
        // that this table's zenohd half is not answering "yes" to everything.
        (
            "top-level unknown",
            "bogus_top: 1",
            false,
            false,
            "unknown field `bogus_top`",
        ),
        // Both refuse: a near-miss under an honoured key. wz gets there through
        // its typed reader rather than through the boundary, which is why the
        // prefix rule is invisible in this row.
        (
            "honoured leaf, typo'd sibling",
            r#"transport: { link: { tx: { batch_siz: 4096 } } }"#,
            false,
            false,
            "unknown field `batch_siz`",
        ),
        // Both refuse: R2075's mode-table field check does this one, and
        // upstream answers `unknown field "rooter", expected one of "router",
        // "peer", "client"`.
        //
        // R2077 — this row used to put the table on `listen.endpoints`, which the
        // base document ALREADY states. zenohd then refused it for
        // `duplicate field "listen"` and the row passed while measuring
        // something other than its own label. `connect` is a key the base does
        // not state, and the collision guard below is what now keeps that class
        // from coming back.
        (
            "mode table, typo'd mode name",
            r#"connect: { endpoints: { rooter: ["tcp/127.0.0.1:1"] } }"#,
            false,
            false,
            "unknown field `rooter`",
        ),
        // Both ACCEPT: the three subtrees upstream does not validate inside.
        (
            "opaque subtree: connect.retry",
            r#"connect: { retry: { period_init_mss: 250 } }"#,
            true,
            true,
            "",
        ),
        (
            "opaque subtree: plugins",
            r#"plugins: { rest: { http_port: 8000 } }"#,
            true,
            true,
            "",
        ),
        (
            "opaque subtree: metadata",
            r#"metadata: { name: "strawberry" }"#,
            true,
            true,
            "",
        ),
        // THE DIVERGENCE: a typo BELOW an unhonoured key. Nothing in wz reads
        // it, so nothing type-checks it, and the prefix rule is the only
        // judgement there is.
        (
            "unhonoured leaf, deepened",
            r#"access_control: { enabled: { xyz: true } }"#,
            false,
            false,
            "invalid type: map, expected a boolean",
        ),
        (
            "unhonoured leaf, deepened (auth)",
            r#"transport: { auth: { usrpwd: { user: { xyz: 1 } } } }"#,
            false,
            false,
            "invalid type: map, expected a string",
        ),
        // R2078 — the controls that make the tightening safe, and the reason the
        // exception list is measured rather than guessed: each of these deepens
        // BELOW a key the surface names, and a real zenohd starts on all three.
        // A boundary that refused them would stop a working deployment, which is
        // the worse half of this trade.
        (
            "deepenable: a mode table on an unhonoured key",
            r#"connect: { timeout_ms: { router: 1000, peer: 2000 } }"#,
            true,
            true,
            "",
        ),
        (
            "deepenable: a table of tables",
            r#"scouting: { multicast: { enabled: false },
                           gossip: { autoconnect_strategy: { peer: { to_router: "always" } } } }"#,
            true,
            true,
            "",
        ),
    ];

    /// The rows where the two implementations DISAGREE, by label.
    ///
    /// R2078 emptied it: the two rows that were here are the divergence R2076
    /// measured and this round closed. The constant STAYS, and stays asserted
    /// against the table, so a new divergence has to be declared rather than
    /// noticed.
    const DIVERGES: &[&str] = &[];

    // ── ANTI-VACUITY ────────────────────────────────────────────────────
    // A table that agreed everywhere would read as "the boundary matches" while
    // measuring nothing, and one that disagreed everywhere would mean the
    // fixture is broken rather than the boundary.
    let declared: Vec<&str> = BOUNDARY
        .iter()
        .filter(|(_, _, z, w, _)| z != w)
        .map(|(label, _, _, _, _)| *label)
        .collect();
    assert_eq!(
        declared, DIVERGES,
        "the pinned divergence set no longer matches the table"
    );
    // R2078 — the divergence set is empty now, so the anti-vacuity check moved to
    // the ORACLE: the table must still make a real zenohd both start and refuse.
    // A fixture that had drifted into all-accepting would agree with wz
    // everywhere and measure nothing, which is the shape an empty DIVERGES could
    // otherwise hide.
    assert!(
        BOUNDARY.iter().any(|(_, _, z, _, _)| *z) && BOUNDARY.iter().any(|(_, _, z, _, _)| !*z),
        "the table must exercise BOTH of zenohd's verdicts"
    );
    // R2077 — a refusing row without a reason would be back to "zenohd said no"
    // as the whole measurement, which is the defect this column exists to close.
    for (label, _, zenohd_starts, _, reason) in BOUNDARY {
        assert_eq!(
            reason.is_empty(),
            *zenohd_starts,
            "{label}: a row zenohd refuses needs the reason it refuses FOR, and a \
             row it accepts must not claim one"
        );
    }

    for (label, fragment, zenohd_starts, wz_accepts, reason) in BOUNDARY {
        let reservation = PortReservation::pick();
        let port = reservation.port();
        // R2078 — a row whose subject IS `scouting` has to supply the whole
        // block, because JSON5 has no way to add a field to an object stated
        // above and the collision guard (rightly) refuses a second one. Such a
        // row therefore owes the multicast-off the base would have given it,
        // and is required to carry it rather than trusted to.
        let owns_scouting = fragment.trim_start().starts_with("scouting");
        if owns_scouting {
            assert!(
                fragment.contains("enabled: false"),
                "{label}: a row that supplies its own `scouting` block must keep \
                 multicast off, or the node chatters on the group"
            );
        }
        let base_scouting = if owns_scouting {
            ""
        } else {
            "scouting: { multicast: { enabled: false } },"
        };
        let source = format!(
            r#"{{
  mode: "peer",
  listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
  {base_scouting}
  {fragment}
}}
"#
        );

        // R2077 — THE COLLISION GUARD, and it exists because this leg shipped
        // with a row that did not measure its own label. The base document
        // states `mode`, `listen` and `scouting`; a fragment that re-states one
        // of them produces a document zenohd refuses for `duplicate field`,
        // which is a refusal for the wrong reason and looks exactly like the
        // right one from the outside. Parsing with wz's own reader and counting
        // top-level names is the check that catches it, whatever the fragment
        // spells.
        let parsed = json5::parse(&source)
            .unwrap_or_else(|e| panic!("{label}: the fixture is not JSON5: {e:?}\n{source}"));
        let Json5Value::Object(entries) = &parsed else {
            panic!("{label}: the fixture is not an object\n{source}")
        };
        let mut names: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
        names.sort_unstable();
        let stated = names.len();
        names.dedup();
        assert_eq!(
            stated,
            names.len(),
            "{label}: the fragment re-states a key the base document already \
             has. zenohd refuses such a file for `duplicate field`, so this row \
             would pass on a refusal that has nothing to do with what it \
             claims\n{source}"
        );

        // wz first, and its verdict is read as accept/refuse only -- what it
        // made of the values is every other leg's question.
        let wz = ZenohNodeConfig::from_json5(&source);
        assert_eq!(
            wz.is_ok(),
            *wz_accepts,
            "{label}: wz {} it\n{source}{}",
            if wz.is_ok() { "accepted" } else { "refused" },
            match &wz {
                Ok(_) => String::new(),
                Err(e) => format!("{e:?}"),
            }
        );

        let file = staged_config(&source);
        drop(reservation);
        let (mut guard, mut capture) = spawn_on_config("zenohd (boundary)", file.path());
        if *zenohd_starts {
            wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
                .unwrap_or_else(|e| panic!("{label}: zenohd was expected to start: {e}\n{source}"));
        } else {
            // The REASON first: a refusal for some other cause is what this
            // leg's own first version accepted as proof.
            // These two reasons are serde's own wording for a type mismatch in a
            // derived `Deserialize`, so no string in zenoh's sources holds them.
            // barrier-origin: zenohd "invalid type: map, expected a boolean"
            // barrier-origin: zenohd "invalid type: map, expected a string"
            wait_for_substring(&mut capture, reason, STARTUP_BUDGET).unwrap_or_else(|e| {
                panic!(
                    "{label}: zenohd refused (or hung), but never for the stated \
                     reason `{reason}`: {e}\n{source}"
                )
            });
            let status = exits_within(&mut guard, STARTUP_BUDGET).unwrap_or_else(|| {
                panic!("{label}: zenohd printed the refusal and is still running\n{source}")
            });
            assert!(
                !status.success(),
                "{label}: zenohd exited SUCCESSFULLY on a config it should refuse\n{source}"
            );
        }
        drop(guard);
    }
}

/// Build one JSON5 document from `(slash path, value)` pairs, MERGING shared
/// prefixes.
///
/// R2079 — string concatenation cannot do this, and that is not a style point:
/// two pairs under `scouting` emitted separately produce two `scouting` objects,
/// which a real zenohd refuses for `duplicate field` — the trap R2077 paid a
/// round for. Merging is what lets a sweep put its subject beside the
/// multicast-off every row needs, whatever the subject's path.
fn json5_document(pairs: &[(&str, &str)]) -> String {
    fn emit(depth: usize, rows: &[(Vec<&str>, &str)]) -> String {
        let mut out = String::from("{ ");
        let mut i = 0;
        let mut first = true;
        while i < rows.len() {
            let head = rows[i].0[depth];
            let mut j = i;
            while j < rows.len() && rows[j].0[depth] == head {
                j += 1;
            }
            if !first {
                out.push_str(", ");
            }
            first = false;
            out.push_str(head);
            out.push_str(": ");
            if rows[i].0.len() == depth + 1 {
                assert_eq!(
                    j - i,
                    1,
                    "`{}` is both a leaf and a prefix in the same document",
                    rows[i].0.join("/")
                );
                out.push_str(rows[i].1);
            } else {
                out.push_str(&emit(depth + 1, &rows[i..j]));
            }
            i = j;
        }
        out.push_str(" }");
        out
    }
    let mut rows: Vec<(Vec<&str>, &str)> = pairs
        .iter()
        .map(|(p, v)| (p.split('/').collect::<Vec<_>>(), *v))
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    emit(0, &rows)
}

/// Wait up to `budget` for a child to exit, returning its status.
///
/// R2076 — the refusal witness for the boundary leg. A text marker cannot serve
/// here: zenohd refuses an unknown key with "unknown field" and a mistyped SHAPE
/// with an "invalid type" message, so a leg that knew only one of them would
/// read the other as a hang and blame the wrong thing. The exit is the fact
/// both refusals share.
fn exits_within(guard: &mut ChildGuard, budget: Duration) -> Option<std::process::ExitStatus> {
    let deadline = std::time::Instant::now() + budget;
    loop {
        match guard.child_mut().try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

// wz-proves: none -- same registration gap as the differential leg above.
/// R2082 (open-debt item 211) — the config's transport value on the WIRE, and
/// the discriminator the drop-in leg structurally cannot have.
///
/// ## What LEG 4 proves, and the one line that says it is not enough
///
/// LEG 4 stands a node up from the file alone and requires a real zenohd to open
/// a session with it. Item 211's complaint is that this cannot separate honoured
/// from dropped, "because a discarded value opens a session just as well" — so
/// that leg passes whether `transport/link/tx/batch_size` reached the bytes or
/// was thrown away, and nothing else was looking. The chain was witnessed as far
/// as `SessionInitParams`; the last hop, into the InitSyn, was not.
///
/// ## No new public surface, because the item was right to refuse one
///
/// The round that filed 211 declined to re-export `handshake_encode` for a test
/// and said so. Nothing is exported here either: this tree's own DISSECTOR reads
/// `batch_size` out of an InitSyn, and the analyzer plane is exactly the right
/// oracle for "did my configuration reach the bytes". The listener is the test's
/// own, so the frame read is the frame the demo actually wrote — a length prefix
/// and a payload, the shape `StreamEnvelope` puts on a streamed link.
///
/// ## The discriminator is the SECOND run
///
/// One run cannot tell a honoured value from a default that happens to agree
/// with it. Two files differing ONLY in `batch_size`, and the dissected number
/// has to move with them: a dropped key gives the same number twice, which is
/// precisely the failure this leg exists to catch.
#[test]
#[ignore = "binary-dep e2e: needs wz-ap-demo built with `--features zenoh-config`"]
fn every_key_proven_on_the_wire_is_in_the_frame_a_zenohd_would_receive() {
    /// (key, the fragment for run A, its expected wire spelling,
    ///       the fragment for run B, its expected wire spelling)
    ///
    /// R2083 — two runs per key, and BOTH numbers checked. One run cannot
    /// separate a honoured value from a default that happens to agree with it;
    /// two runs that agree with each OTHER are what a dropped key looks like.
    const FIXTURES: &[(&str, &str, &str, &str, &str)] = &[
        (
            "transport/link/tx/batch_size",
            "transport: { link: { tx: { batch_size: 4096 } } }",
            "4096",
            "transport: { link: { tx: { batch_size: 8192 } } }",
            "8192",
        ),
        // The second id had a LEADING zero (`0f1e2d3c`), and
        // zenohd refuses one in an `id` ("Leading 0s are not valid"), so does the
        // demo since it reads the text as zenoh does, and the run exited before
        // any frame was written. The pair keeps its point — two ids that differ
        // and each read back as written — with an inner zero (`1f0e2d3c`), which
        // is a digit and stays.
        (
            "id",
            r#"id: "a1b2c3d4""#,
            "a1b2c3d4",
            r#"id: "1f0e2d3c""#,
            "1f0e2d3c",
        ),
        // R2085 (item 505) — the first key read out of a frame BEYOND the
        // InitSyn. Both values are deliberately not whole seconds: the OPEN
        // carries a unit flag, and a pair that could be sent either way would
        // let a unit bug pass. The reported number is normalised through
        // `lease_from_wire`, so what is compared is milliseconds either way.
        (
            "transport/link/tx/lease",
            "transport: { link: { tx: { lease: 7500 } } }",
            "7500",
            "transport: { link: { tx: { lease: 3300 } } }",
            "3300",
        ),
        // Both widths are off upstream's 32-bit default, so a zenohd sets the `S` flag for
        // either document and the pair can be asked of it too; read as the width's own word.
        (
            "transport/link/tx/sequence_number_resolution",
            r#"transport: { link: { tx: { sequence_number_resolution: "16bit" } } }"#,
            "16bit",
            r#"transport: { link: { tx: { sequence_number_resolution: "8bit" } } }"#,
            "8bit",
        ),
        // R2086 — the three transport CAPABILITIES, settled by whether the
        // InitSyn offers the extension at all. `true` has to produce the ext and
        // `false` has to produce nothing; a build that offered them
        // unconditionally would give the same answer twice and red.
        // ⚠ The lowlatency row states `qos: { enabled: false }` ITSELF. zenoh's
        // own rule is that the two are mutually exclusive, and wz enforces it at
        // ingest, so a row that only asked for lowlatency was REFUSED outright --
        // the demo never dialled and the leg blamed the build. Same shape as the
        // scouting collision R2078 met: when a row's claim needs a neighbouring
        // key held down, the row owns that too rather than leaning on a default.
        (
            "transport/unicast/lowlatency",
            "transport: { unicast: { lowlatency: true, qos: { enabled: false } } }",
            "offered",
            "transport: { unicast: { lowlatency: false, qos: { enabled: false } } }",
            "absent",
        ),
        (
            "transport/unicast/compression/enabled",
            "transport: { unicast: { compression: { enabled: true } } }",
            "offered",
            "transport: { unicast: { compression: { enabled: false } } }",
            "absent",
        ),
        // R2087 (open-debt item 506) — the THIRD capability, and the one that
        // took a wire sink to earn its row. R2086 measured this key true AND
        // false and got `["patch"]` both times: `initiator_offer` (runner.rs)
        // took `lowlatency` / `compression` / `shm` and no qos argument at all,
        // so the honoured key reached a flag nothing read.
        // ⚠ The row states `lowlatency: false` ITSELF, for the same reason the
        // lowlatency row states `qos: { enabled: false }` — the two are mutually
        // exclusive upstream and wz refuses the pair at ingest, so a row that
        // leaned on a default would be refused outright the moment the default
        // moved.
        (
            "transport/unicast/qos/enabled",
            "transport: { unicast: { qos: { enabled: true }, lowlatency: false } }",
            "offered",
            "transport: { unicast: { qos: { enabled: false }, lowlatency: false } }",
            "absent",
        ),
        // R2095 (open-debt item 513) — the FOURTH capability on the
        // `initiator_offer` seam, and the reason it is here is the item's own
        // instruction: the leg used to stop at the first failure, so `qos`,
        // `compression` and `shm` were left UNMEASURED when `lowlatency` died,
        // and unmeasured must not be read as passed. `shm` was worse than
        // unmeasured — it had no row at all, so nothing would ever have asked.
        //
        // ⚠ It is read by extension IDENTITY, not by name; see `wire_reading`.
        (
            "transport/shared_memory/enabled",
            "transport: { shared_memory: { enabled: true } }",
            "offered",
            "transport: { shared_memory: { enabled: false } }",
            "absent",
        ),
    ];

    // R2179 (open-debt item 220) — a SECOND shape of wire proof, and the
    // population pin is what forced it to be named rather than smuggled in.
    //
    // Every key above is proven by holding the arm still and moving the FILE:
    // two documents differing in one fragment, and the frame has to move with
    // them. `mode` cannot be proven that way and the reason is structural, not
    // a gap: this leg's document template already writes `mode: "{mode}"` from
    // the arm itself, so a fixture fragment naming `mode` a second time is the
    // `duplicate field` refusal R2077 met on `listen` — the same collision the
    // `--max-links` comment below cites for riding argv.
    //
    // ⚠ The register's row for `mode` said it was "①" — one wiring away — and
    // that verdict is right while its route was not. Measured here: the key is
    // proven by holding the FILE's shape still and moving the ARM, which is the
    // axis this leg already had and had never read a key off.
    const ARM_VARYING: &[&str] = &["mode"];

    /// (key, the fragment for run A, its expected reading,
    ///       the fragment for run B, its expected reading)
    ///
    /// R2202 (open-debt item 220) — a THIRD shape of wire proof, and the first
    /// whose frame is not a handshake at all.
    ///
    /// Both shapes above read the TCP link a node dials out. This one reads the
    /// multicast JOIN beacon it broadcasts, because that is where the effect is:
    /// upstream puts `ext_qos` on a Join (`zenoh-protocol` join.rs:103) and gates
    /// it on `config.transport().multicast().qos().enabled()` (`io/zenoh-transport`
    /// multicast/manager.rs:118), and wz's own chain is the mirror —
    /// `--multicast-qos` reaches `MulticastParams::is_qos` (`multicast_glue.rs`),
    /// which is what makes `multicast_join::encode_join` set the `Z` flag and
    /// append the per-priority table. The item said this key needed "the FIXTURES
    /// mechanism widened to read a frame it does not read today"; the widening is
    /// [`beacon_reading_from_a_config`], and it is the same file-moving contract
    /// as `FIXTURES` — two documents, two readings that must differ.
    const BEACON: &[(&str, &str, &str, &str, &str)] = &[(
        "transport/multicast/qos/enabled",
        "transport: { multicast: { qos: { enabled: true } } }",
        "offered",
        "transport: { multicast: { qos: { enabled: false } } }",
        "absent",
    )];

    /// (key, the fragment for run A, its expected reading,
    ///       the fragment for run B, its expected reading)
    ///
    /// R2203 (open-debt item 220) — a FOURTH shape, and the first whose subject
    /// is a node with TWO links rather than a frame a lone node emits.
    ///
    /// `timestamping/enabled` reaches `--timestamping`, and the forwarder spends
    /// it at exactly one site: `route_push`, the path an INBOUND Push takes to
    /// the other faces (`router_forward.rs`, the twin of zenoh's own single stamp
    /// point at `dispatcher/pubsub.rs:328`). There is no
    /// publish-side auto-stamp to read instead — on the single-session path the
    /// key only chooses which CLOCK `FallbackStamp` borrows, and both clocks
    /// stamp (`timestamp_source.rs`), so no frame differs. Measured, not assumed:
    /// `node_hlc` is read in one place in each forwarder and nowhere else.
    ///
    /// ⚠ The two documents are `true` and `false`, and they do NOT reach the flag
    /// symmetrically — the expansion emits `--timestamping` only where the file
    /// DIFFERS from zenoh's shipped map (`{ router: true, peer: false, client:
    /// false }`). So on a router `true` is the un-flagged default and `false` is
    /// the flagged difference, and on a peer it is the other way round. Both arms
    /// still have to answer `stamped` then `bare`, which is what makes this one
    /// table rather than two.
    const RELAY: &[(&str, &str, &str, &str, &str)] = &[(
        "timestamping/enabled",
        "timestamping: { enabled: true }",
        "stamped",
        "timestamping: { enabled: false }",
        "bare",
    )];

    /// (key, the BASELINE fragment, the fragment for run A, its expected
    ///       reading, the fragment for run B, its expected reading)
    ///
    /// R2204 (open-debt item 220) — a FIFTH shape, and the only one whose reason
    /// to exist is the COMMAND LINE rather than the wire.
    ///
    /// `transport/unicast/max_links` reads exactly like the four capability keys
    /// in `FIXTURES`: a UNIT extension on the InitSyn, present or absent. It
    /// could not live there because an argv-typed flag is authoritative — the
    /// expansion withholds the file's value when one is present (`args.rs`,
    /// `decide_pair`) — and two of this leg's arms TYPE `--max-links`. A row in
    /// `FIXTURES` would therefore be asked on arms where the document is not
    /// what set the wire, and both runs would answer alike.
    ///
    /// So the arm population here is `ARMS` filtered to the arms that type NO
    /// number, which is derived from that table rather than listed: an arm that
    /// stops typing one joins this sweep by itself.
    ///
    /// THE BASELINE IS THE THIRD DOCUMENT AND IT IS LOAD-BEARING. Without it,
    /// "this arm does not read the key" and "this arm has the capability on
    /// regardless of the file" are the same pair of equal readings. Row A asks
    /// for the NON-default and row B for the default, so the baseline must
    /// answer what B does — on EVERY arm, judged or not — and an arm whose two
    /// readings both equal that baseline is inert rather than broken.
    const ARGV_OVERRIDABLE: &[(&str, &str, &str, &str, &str, &str)] = &[(
        "transport/unicast/max_links",
        r#"metadata: { name: "max-links-baseline" }"#,
        "transport: { unicast: { max_links: 3 } }",
        "offered",
        "transport: { unicast: { max_links: 1 } }",
        "absent",
    )];

    // The POPULATION is the constant, so a key declared wire-proven without a
    // fixture here reds rather than going unasked — and a fixture for a key the
    // constant no longer claims reds too.
    let mut named: Vec<&str> = FIXTURES.iter().map(|(k, ..)| *k).collect();
    named.extend(ARM_VARYING.iter().copied());
    named.extend(BEACON.iter().map(|(k, ..)| *k));
    named.extend(RELAY.iter().map(|(k, ..)| *k));
    named.extend(ARGV_OVERRIDABLE.iter().map(|(k, ..)| *k));
    named.sort_unstable();
    let mut declared: Vec<&str> = CONFIG_KEYS_PROVEN_ON_THE_WIRE.to_vec();
    declared.sort_unstable();
    assert_eq!(
        named, declared,
        "every key declared proven on the wire needs a pair of files this leg can \
         hand the demo, a row in ARM_VARYING, a row in BEACON, a row in RELAY, or \
         a row in ARGV_OVERRIDABLE"
    );

    // The five shapes must be DISJOINT. A key in two of them would be asked
    // twice under two different contracts, and the weaker answer would decide it.
    for key in ARM_VARYING {
        assert!(
            !FIXTURES.iter().any(|(k, ..)| k == key),
            "{key} is both a fixture pair and arm-varying; one of the two is \
             describing a different key than it thinks"
        );
    }
    for (key, ..) in BEACON {
        assert!(
            !FIXTURES.iter().any(|(k, ..)| k == key) && !ARM_VARYING.contains(key),
            "{key} is a beacon row and also a handshake shape; one of the two is \
             describing a different key than it thinks"
        );
    }
    for (key, ..) in RELAY {
        assert!(
            !FIXTURES.iter().any(|(k, ..)| k == key)
                && !ARM_VARYING.contains(key)
                && !BEACON.iter().any(|(k, ..)| k == key),
            "{key} is a relay row and also one of the three shapes above; one of \
             the two is describing a different key than it thinks"
        );
    }
    for (key, ..) in ARGV_OVERRIDABLE {
        assert!(
            !FIXTURES.iter().any(|(k, ..)| k == key)
                && !ARM_VARYING.contains(key)
                && !BEACON.iter().any(|(k, ..)| k == key)
                && !RELAY.iter().any(|(k, ..)| k == key),
            "{key} is an argv-overridable row and also one of the four shapes \
             above; one of the two is describing a different key than it thinks"
        );
    }

    // R2096 (open-debt item 516) — every fixture is asked in every ARM, and
    // every answer is COLLECTED rather than asserted where it is read.
    //
    // Both halves of that sentence were the item's. Until R2095 the leg ran one
    // run-mode (`mode: "client"`, the single-session initiator) and `assert_eq!`
    // on the spot, so when 511 sent a `mode: "peer"` document to the peer MESH
    // the leg died on the FIRST capability — `lowlatency` — and left `qos`,
    // `compression` and `shm` unmeasured. Three keys that share a seam with the
    // one that failed read, from the outside, exactly like three keys that
    // passed. Collecting means the report names every key that is wrong in every
    // mode it is wrong in, which is what makes a mutation here attributable.
    //
    // The modes are also the CONTROL PAIR. They exercise wz's two dial paths
    // — `Role::Initiator` and `peer_loop` — from the same file, so a wiring that
    // exists on one and not the other shows up as a run-mode-shaped column of
    // failures rather than as one dead leg.
    //
    // R2096 (open-debt item 516) added the SECOND axis, `--max-links`, and its
    // control is in this same sweep for exactly the reason the run-mode axis
    // needed one. `peer_loop` has TWO dial paths inside it — `dial_face` on a
    // single link and `dial_face_multilink` when the aggregation budget is
    // above 1 — and until R2096 only the first carried a `SessionOffer`. So a
    // node offered `lowlatency` at `--max-links 1` and offered nothing at
    // `--max-links 2`, from the same document. One arm cannot see that: it is a
    // DIFFERENCE between two arms, which is why both are asked here and why a
    // mutation that unwires the aggregating entrypoint reds one column and
    // leaves the other green.
    let mut failures: Vec<String> = Vec::new();
    for (mode, max_links) in ARMS {
        for (key, frag_a, want_a, frag_b, want_b) in FIXTURES {
            let arm = ArmLabel(*mode, *max_links);
            let got_a = handshake_field_from_a_config(key, frag_a, *mode, *max_links);
            let got_b = handshake_field_from_a_config(key, frag_b, *mode, *max_links);
            if got_a != *want_a {
                failures.push(format!(
                    "{arm} {key}: the handshake carried {got_a} where the file said {want_a}"
                ));
            }
            if got_b != *want_b {
                failures.push(format!(
                    "{arm} {key}: the handshake carried {got_b} where the file said {want_b}"
                ));
            }
            if got_a == got_b {
                failures.push(format!(
                    "{arm} {key}: the wire value did not move with the file, \
                     so the file is not what set it"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of the {} readings this leg takes disagree with the file that \
         produced them:\n  {}",
        failures.len(),
        FIXTURES.len() * ARMS.len() * 3,
        failures.join("\n  ")
    );

    // ── R2179 (open-debt item 220) — the ARM-VARYING sweep ──────────────────
    //
    // `mode` is read the same way every key above is: out of the frame, by this
    // tree's dissector, from a node the file alone configured. What differs is
    // where the second reading comes from. A fixture pair moves the file and
    // holds the arm; this moves the ARM — which, for this key, IS moving the
    // file, because the arm's only expression in the document is the `mode`
    // line the template writes.
    //
    // ⚠ THE EXPECTATION IS DERIVED, NEVER TYPED. `WhatAmI::to_wire` is the
    // SSOT for the 2-bit handshake packing and says so in its own doc; a
    // literal 0/1/2 here would be a second copy of that bijection with nothing
    // joining it to the first, which is the defect item 530 names and R2176
    // paid off one file over.
    let mut mode_failures: Vec<String> = Vec::new();
    let mut seen_whatami: Vec<(String, String)> = Vec::new();
    for (mode, max_links) in ARMS {
        let arm = ArmLabel(*mode, *max_links);
        // A fragment that names nothing the template already names. `metadata`
        // is upstream's own free-form subtree (`DEEPENABLE_UPSTREAM_KEYS`), so
        // it cannot collide and cannot change what is under judgement.
        let got = handshake_field_from_a_config(
            "mode",
            r#"metadata: { name: "wire-mode-arm" }"#,
            *mode,
            *max_links,
        );
        let want = mode.whatami().to_wire().to_string();
        if got != want {
            mode_failures.push(format!(
                "{arm} mode: the InitSyn carried whatami {got} where the \
                 document's mode asks for {want}"
            ));
        }
        seen_whatami.push((format!("{arm}"), got));
    }
    // Printed for the same reason the fixture sweep prints its ext names: a
    // round asking "what did this arm actually carry" reads it under
    // `--nocapture` instead of re-deriving it.
    eprintln!("wire mode: the InitSyn whatami per arm is {seen_whatami:?}");

    // THE DISCRIMINATOR, and it is the arm-axis twin of the `got_a == got_b`
    // rule the fixture sweep applies. It is asserted over the EXPECTATIONS, not
    // over the readings, and the difference is what makes it a live check
    // rather than a restatement:
    //
    // * over the readings it would be IMPLIED — every arm already had to equal
    //   its own expectation, so distinct expectations force distinct readings.
    //   A check with no path to failing is decoration, which is the verdict
    //   R2176 recorded when it refused to split a count the same way.
    // * over the expectations it fails on ONE edit: a `RunMode::whatami` that
    //   answered the same role for every arm would leave every per-arm equality
    //   satisfiable by a node that packed a constant, and this sweep would then
    //   prove nothing about `mode` while staying green. MEASURED as a mutation,
    //   not reasoned.
    let distinct: std::collections::BTreeSet<u8> =
        ARMS.iter().map(|(m, _)| m.whatami().to_wire()).collect();
    if distinct.len() < 3 {
        mode_failures.push(format!(
            "the arms expect only {} distinct whatami value(s); with fewer than \
             the three roles this sweep does not separate them and a constant \
             would satisfy it",
            distinct.len()
        ));
    }
    assert!(
        mode_failures.is_empty(),
        "{} of the {} arm-varying readings disagree with the document that \
         produced them:\n  {}",
        mode_failures.len(),
        ARMS.len(),
        mode_failures.join("\n  ")
    );

    // ── R2202 (open-debt item 220) — the BEACON sweep ───────────────────────
    //
    // Same contract as the fixture sweep — two documents, and the wire has to
    // MOVE with them — read off a different frame. What is new is that a beacon
    // key's effect does not exist in every arm: wz's multicast egress is spawned
    // inside `run_router_hat` and nowhere else (`runner.rs`), so the two dial
    // arms broadcast nothing at all.
    //
    // ⛔ THAT IS NOT A TABLE OF EXEMPT ARMS. An arm named as "expected to be
    // silent" would be an escape hatch: the day someone gives `peer_loop` a
    // group and forgets this key, the exemption would keep the sweep green. So
    // the partition is DERIVED from what the arms did:
    //
    //  * SPEAKING (a beacon under BOTH documents) is held to the full contract —
    //    each reading matches its file, and the two must differ;
    //  * SILENT (no beacon under EITHER) is a reading, not an excuse: an arm that
    //    starts beaconing joins the judged set by itself;
    //  * MIXED is a FAILURE. This key decides what a beacon CARRIES; a document
    //    that decides whether one is broadcast at all is a different key than the
    //    one this row claims.
    //
    // And at least one arm must speak, or the shape measures nothing — the same
    // anti-vacuity the partition test applies to `wire`.
    let mut beacon_failures: Vec<String> = Vec::new();
    for (key, frag_a, want_a, frag_b, want_b) in BEACON {
        let mut speaking = 0usize;
        let mut seen: Vec<(String, Option<String>, Option<String>)> = Vec::new();
        for (mode, max_links) in ARMS {
            let arm = ArmLabel(*mode, *max_links);
            let got_a = beacon_reading_from_a_config(frag_a, *mode, *max_links);
            let got_b = beacon_reading_from_a_config(frag_b, *mode, *max_links);
            match (got_a.as_deref(), got_b.as_deref()) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    speaking += 1;
                    if a != *want_a {
                        beacon_failures.push(format!(
                            "{arm} {key}: the beacon carried {a} where the file said {want_a}"
                        ));
                    }
                    if b != *want_b {
                        beacon_failures.push(format!(
                            "{arm} {key}: the beacon carried {b} where the file said {want_b}"
                        ));
                    }
                    if a == b {
                        beacon_failures.push(format!(
                            "{arm} {key}: the beacon did not move with the file, \
                             so the file is not what set it"
                        ));
                    }
                }
                (a, b) => beacon_failures.push(format!(
                    "{arm} {key}: the document decided WHETHER a beacon is \
                     broadcast at all ({a:?} then {b:?}); this key decides what a \
                     beacon CARRIES, so one of the two runs is not the node this \
                     row is about"
                )),
            }
            seen.push((format!("{arm}"), got_a, got_b));
        }
        // Printed for the same reason the two sweeps above print theirs: a round
        // asking which arm spoke reads it under `--nocapture` rather than
        // re-deriving it.
        eprintln!("beacon {key}: per-arm readings {seen:?}");
        if speaking == 0 {
            beacon_failures.push(format!(
                "{key}: no arm broadcast a beacon at all, so every reading above \
                 is an absence and this row proves nothing"
            ));
        }
    }
    assert!(
        beacon_failures.is_empty(),
        "{} of the {} beacon readings disagree with the document that produced \
         them:\n  {}",
        beacon_failures.len(),
        BEACON.len() * ARMS.len() * 2,
        beacon_failures.join("\n  ")
    );

    // ── R2203 (open-debt item 220) — the RELAY sweep ────────────────────────
    //
    // Same two-document contract again, on a node that has to be STOOD UP rather
    // than merely spawned: relaying needs two faces, so each run is a three-node
    // star with a tap on each of the node's links.
    //
    // ⛔ THE ARM POPULATION IS DERIVED, NOT LISTED. A node with no listener has
    // one face and cannot relay, and which run-modes listen is
    // `default_listen_endpoint`'s answer — upstream's, not this leg's. So
    // `RunMode::listens` selects the arms, the ones it drops are PRINTED, and a
    // run-mode that gains a listener joins this sweep by itself. The `--max-links`
    // axis is deduplicated away because it selects a DIAL path and every node
    // here is dialled TO; dropping it is derived from the arms as well, not
    // typed as a second list.
    let mut relay_arms: Vec<RunMode> = Vec::new();
    let mut relay_skipped: Vec<String> = Vec::new();
    for (mode, _) in ARMS {
        if !mode.listens() {
            if !relay_skipped.contains(&format!("{mode:?}")) {
                relay_skipped.push(format!("{mode:?}"));
            }
            continue;
        }
        if !relay_arms.contains(mode) {
            relay_arms.push(*mode);
        }
    }
    eprintln!(
        "relay arms: {relay_arms:?}; not listening, so cannot relay: \
         {relay_skipped:?}"
    );
    let mut relay_failures: Vec<String> = Vec::new();
    // ANTI-VACUITY on the population itself, and it can fail: every run-mode
    // losing its listener would empty this and leave the whole shape green.
    if relay_arms.is_empty() {
        relay_failures.push(String::from(
            "no arm listens, so no node here can hold two faces and this shape \
             measures nothing",
        ));
    }
    for (key, frag_a, want_a, frag_b, want_b) in RELAY {
        let mut relaying = 0usize;
        for mode in &relay_arms {
            let got_a = relay_reading_from_a_config(frag_a, *mode);
            let got_b = relay_reading_from_a_config(frag_b, *mode);
            eprintln!("relay {key} [{mode:?}]: {got_a:?} then {got_b:?}");
            // NO-INBOUND IS NEVER A PASS. It is the state R2198's lesson is
            // about: without this arm the same silence would cover "the node
            // declined to stamp" and "the star never converged", and the second
            // one reads as a clean partition.
            for (reading, which) in [(got_a, "A"), (got_b, "B")] {
                if reading == RelayReading::NoInbound {
                    relay_failures.push(format!(
                        "{mode:?} {key} run {which}: no Put reached the node at \
                         all, so this run measured nothing about the key — the \
                         three-node star did not stand up"
                    ));
                }
                if reading == RelayReading::Mixed {
                    relay_failures.push(format!(
                        "{mode:?} {key} run {which}: some relayed Puts carried a \
                         timestamp and some did not; zenoh stamps ONCE at the \
                         head of the forward path, so a split is a defect"
                    ));
                }
            }
            match (got_a.as_str(), got_b.as_str()) {
                (Some(a), Some(b)) => {
                    relaying += 1;
                    if a != *want_a {
                        relay_failures.push(format!(
                            "{mode:?} {key}: the relayed Put was {a} where the \
                             file said {want_a}"
                        ));
                    }
                    if b != *want_b {
                        relay_failures.push(format!(
                            "{mode:?} {key}: the relayed Put was {b} where the \
                             file said {want_b}"
                        ));
                    }
                    if a == b {
                        relay_failures.push(format!(
                            "{mode:?} {key}: the relayed Put did not move with \
                             the file, so the file is not what set it"
                        ));
                    }
                }
                // NO-RELAY on both documents is a READING: this run-mode holds
                // two faces and still does not forward. An arm that starts
                // forwarding is judged the moment it does.
                (None, None) => {}
                (a, b) => relay_failures.push(format!(
                    "{mode:?} {key}: the document decided WHETHER the node \
                     relays at all ({a:?} then {b:?}); this key decides what a \
                     relayed Put CARRIES"
                )),
            }
        }
        if relaying == 0 {
            relay_failures.push(format!(
                "{key}: no listening arm relayed a Put, so every reading above \
                 is an absence and this row proves nothing"
            ));
        }
    }
    assert!(
        relay_failures.is_empty(),
        "{} of the {} relay readings disagree with the document that produced \
         them:\n  {}",
        relay_failures.len(),
        RELAY.len() * relay_arms.len() * 2,
        relay_failures.join("\n  ")
    );

    // ── R2204 (open-debt item 220) — the ARGV-OVERRIDABLE sweep ─────────────
    //
    // The frame and the topology are the fixture sweep's; only the ARM
    // population differs, and it differs for a reason that lives in `args.rs`
    // rather than on the wire: an argv-typed flag is authoritative, so on an arm
    // that types `--max-links` the document is not what set the InitSyn and both
    // runs answer alike. Those arms are FILTERED OUT of the judgement, and the
    // filter is derived from `ARMS`'s own second column rather than listed here.
    //
    // ⛔ The filter is not an exemption, because the arms it keeps are still held
    // to the full contract AND to a third document. The baseline is what
    // separates "this arm does not read the key" from "this arm has the
    // capability on whatever the file says": an inert arm answers the baseline
    // twice, and any other pair of equal readings is a failure.
    let overridable_arms: Vec<(RunMode, Option<usize>)> = ARMS
        .iter()
        .filter(|(_, max_links)| max_links.is_none())
        .copied()
        .collect();
    let typed_out: Vec<String> = ARMS
        .iter()
        .filter(|(_, max_links)| max_links.is_some())
        .map(|(m, ml)| format!("{}", ArmLabel(*m, *ml)))
        .collect();
    eprintln!(
        "argv-overridable arms: {:?}; typing a number, so the file cannot be \
         judged there: {typed_out:?}",
        overridable_arms
            .iter()
            .map(|(m, ml)| format!("{}", ArmLabel(*m, *ml)))
            .collect::<Vec<_>>()
    );
    let mut overridable_failures: Vec<String> = Vec::new();
    // ANTI-VACUITY on the population, and it can fail: every arm typing a number
    // would empty this and leave the whole shape green.
    if overridable_arms.is_empty() {
        overridable_failures.push(String::from(
            "every arm types a number for this axis, so no arm can attribute the \
             wire to the document and this shape measures nothing",
        ));
    }
    for (key, base_frag, frag_a, want_a, frag_b, want_b) in ARGV_OVERRIDABLE {
        let mut deciding = 0usize;
        let mut seen: Vec<(String, String, String, String)> = Vec::new();
        for (mode, max_links) in &overridable_arms {
            let arm = ArmLabel(*mode, *max_links);
            let base = handshake_field_from_a_config(key, base_frag, *mode, *max_links);
            let got_a = handshake_field_from_a_config(key, frag_a, *mode, *max_links);
            let got_b = handshake_field_from_a_config(key, frag_b, *mode, *max_links);
            // THE BASELINE'S OWN CONTRACT, held on every arm including the inert
            // ones: row B states the DEFAULT, so a document that names the key at
            // all must not be what produces the default reading. An arm whose
            // baseline disagrees with B has a default this fixture pair has
            // mislabelled, and every verdict below it would be about the wrong
            // pair.
            if base != *want_b {
                overridable_failures.push(format!(
                    "{arm} {key}: a document naming nothing reads {base} where \
                     row B calls {want_b} the default, so the pair has the \
                     default on the wrong side"
                ));
            }
            if got_a == *want_a && got_b == *want_b && got_a != got_b {
                deciding += 1;
            } else if got_a == base && got_b == base {
                // INERT: the file reaches no aggregation decision on this arm.
                // A reading, not an excuse — an arm that starts reading the key
                // is judged the moment it does.
            } else {
                overridable_failures.push(format!(
                    "{arm} {key}: baseline {base}, then {got_a} for a file asking \
                     {want_a} and {got_b} for one asking {want_b} — neither the \
                     full contract nor an arm that leaves the key alone"
                ));
            }
            seen.push((format!("{arm}"), base, got_a, got_b));
        }
        eprintln!("argv-overridable {key}: per-arm (baseline, A, B) {seen:?}");
        if deciding == 0 {
            overridable_failures.push(format!(
                "{key}: no arm let the DOCUMENT decide, so every reading above is \
                 a default and this row proves nothing"
            ));
        }
    }
    assert!(
        overridable_failures.is_empty(),
        "{} of the {} argv-overridable readings disagree with the document that \
         produced them:\n  {}",
        overridable_failures.len(),
        ARGV_OVERRIDABLE.len() * overridable_arms.len() * 3,
        overridable_failures.join("\n  ")
    );
}

// wz-proves: none -- the registration gap the legs above record: `zenoh-config`
// is not an inventory atom, though zenohd adjudicates every reading here.
/// The handshake keys of [`CONFIG_KEYS_PROVEN_ON_THE_WIRE`], asked of a REAL zenohd with the SAME
/// document before the demo is asked.
///
/// [`every_key_proven_on_the_wire_is_in_the_frame_a_zenohd_would_receive`] holds the demo's frames
/// to the value the file names, which is upstream's meaning by the protocol's text and not by a
/// run of upstream. Here zenohd is brought up on each document first and must show the key moving
/// its own frame: that is the POSITIVE CONTROL, and a row whose two zenohd readings agree is a
/// failure, because it cannot tell a node that honours the key from one that drops it. Only then
/// is the demo brought up on the same two documents, and each of its readings must equal zenohd's.
/// Both nodes write into this test's acceptor and both frames are read by one reader
/// ([`handshake_field_off_the_link`]), so a difference is in what the nodes wrote.
///
/// `mode` is asked by the arm, as the leg above asks it: the three arms' zenohd readings must be
/// three distinct roles, and the demo must read as zenohd does in each arm.
///
/// The keys this zenohd cannot be asked are named with the reason ([`NOT_ASKED_OF_ZENOHD`]), and
/// the population is the constant, so a key that joins the wire list joins this leg or that list.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd and a wz-ap-demo built with `--features zenoh-config`"]
fn every_key_proven_on_the_wire_is_in_the_frame_zenohd_writes_for_the_same_document() {
    /// (key, the arm both nodes are brought up in, the fragment for run A, the fragment for run B)
    ///
    /// The fragments are the leg above's, so the two legs judge the same documents. `max_links` is
    /// asked of the `PeerMesh` arm that types no `--max-links`, the one arm where the document
    /// alone decides the demo's dial path (see `ARGV_OVERRIDABLE` above).
    const ROWS: &[(&str, RunMode, &str, &str)] = &[
        (
            "transport/link/tx/batch_size",
            RunMode::Client,
            "transport: { link: { tx: { batch_size: 4096 } } }",
            "transport: { link: { tx: { batch_size: 8192 } } }",
        ),
        (
            "id",
            RunMode::Client,
            r#"id: "a1b2c3d4""#,
            r#"id: "1f0e2d3c""#,
        ),
        (
            "transport/link/tx/lease",
            RunMode::Client,
            "transport: { link: { tx: { lease: 7500 } } }",
            "transport: { link: { tx: { lease: 3300 } } }",
        ),
        (
            "transport/link/tx/sequence_number_resolution",
            RunMode::Client,
            r#"transport: { link: { tx: { sequence_number_resolution: "16bit" } } }"#,
            r#"transport: { link: { tx: { sequence_number_resolution: "8bit" } } }"#,
        ),
        (
            "transport/unicast/lowlatency",
            RunMode::Client,
            "transport: { unicast: { lowlatency: true, qos: { enabled: false } } }",
            "transport: { unicast: { lowlatency: false, qos: { enabled: false } } }",
        ),
        (
            "transport/unicast/compression/enabled",
            RunMode::Client,
            "transport: { unicast: { compression: { enabled: true } } }",
            "transport: { unicast: { compression: { enabled: false } } }",
        ),
        (
            "transport/unicast/qos/enabled",
            RunMode::Client,
            "transport: { unicast: { qos: { enabled: true }, lowlatency: false } }",
            "transport: { unicast: { qos: { enabled: false }, lowlatency: false } }",
        ),
        (
            "transport/unicast/max_links",
            RunMode::PeerMesh,
            "transport: { unicast: { max_links: 3 } }",
            "transport: { unicast: { max_links: 1 } }",
        ),
    ];
    /// A fragment that names nothing the template names, for the arm-varying `mode` reading.
    const MODE_FRAGMENT: &str = r#"metadata: { name: "wire-mode-differential" }"#;
    const MODE_ARMS: &[RunMode] = &[RunMode::Client, RunMode::PeerMesh, RunMode::RouterHat];

    let mut failures: Vec<String> = Vec::new();

    // The POPULATION. Every row is a wire key, every wire key is a row, `mode` or a named
    // exception, and an exception the wire list no longer carries is stale.
    let mut asked: Vec<&str> = ROWS.iter().map(|(key, ..)| *key).collect();
    asked.push("mode");
    for key in &asked {
        if !CONFIG_KEYS_PROVEN_ON_THE_WIRE.contains(key) {
            failures.push(format!(
                "{key} is asked here and is not in CONFIG_KEYS_PROVEN_ON_THE_WIRE"
            ));
        }
    }
    for key in CONFIG_KEYS_PROVEN_ON_THE_WIRE {
        let excepted = NOT_ASKED_OF_ZENOHD.iter().any(|(k, _)| k == key);
        if !asked.contains(key) && !excepted {
            failures.push(format!(
                "{key} is in CONFIG_KEYS_PROVEN_ON_THE_WIRE and neither a row of this leg nor \
                 named in NOT_ASKED_OF_ZENOHD"
            ));
        }
    }
    for (key, why) in NOT_ASKED_OF_ZENOHD {
        if !CONFIG_KEYS_PROVEN_ON_THE_WIRE.contains(key) {
            failures.push(format!(
                "{key} is excepted ({why}) and is no longer a wire key, so the exception is stale"
            ));
        }
    }

    for (key, run_mode, frag_a, frag_b) in ROWS {
        let upstream_a = zenohd_handshake_field_from_a_config(key, frag_a, *run_mode);
        let upstream_b = zenohd_handshake_field_from_a_config(key, frag_b, *run_mode);
        eprintln!("differential {key} [{run_mode:?}]: zenohd wrote {upstream_a} then {upstream_b}");
        if upstream_a == upstream_b {
            failures.push(format!(
                "{run_mode:?} {key}: zenohd wrote {upstream_a} for both documents, so this zenohd \
                 shows no effect of the key and cannot adjudicate the demo's"
            ));
            continue;
        }
        let wz_a = handshake_field_from_a_config(key, frag_a, *run_mode, None);
        let wz_b = handshake_field_from_a_config(key, frag_b, *run_mode, None);
        eprintln!("differential {key} [{run_mode:?}]: the demo wrote {wz_a} then {wz_b}");
        for (fragment, upstream, wz) in [(frag_a, &upstream_a, &wz_a), (frag_b, &upstream_b, &wz_b)]
        {
            if upstream != wz {
                failures.push(format!(
                    "{run_mode:?} {key}: for `{fragment}` the demo wrote {wz} where zenohd wrote \
                     {upstream}"
                ));
            }
        }
    }

    let mut upstream_roles: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for run_mode in MODE_ARMS {
        let upstream = zenohd_handshake_field_from_a_config("mode", MODE_FRAGMENT, *run_mode);
        let wz = handshake_field_from_a_config("mode", MODE_FRAGMENT, *run_mode, None);
        eprintln!("differential mode [{run_mode:?}]: zenohd wrote {upstream}, the demo {wz}");
        if upstream != wz {
            failures.push(format!(
                "{run_mode:?} mode: the demo's InitSyn carried whatami {wz} where zenohd's \
                 carried {upstream}"
            ));
        }
        upstream_roles.insert(upstream);
    }
    if upstream_roles.len() != MODE_ARMS.len() {
        failures.push(format!(
            "zenohd wrote {} distinct whatami value(s) over {} arms, so its readings do not \
             separate the roles and cannot adjudicate `mode`",
            upstream_roles.len(),
            MODE_ARMS.len()
        ));
    }

    assert!(
        failures.is_empty(),
        "{} disagreement(s) between zenohd and the demo on the same documents:\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

/// Read the link a node `who` dialled to this leg's silent acceptor until the node closes it. Its
/// InitSyn is read first, so the node is known to be inside its handshake, which only a bound of
/// its own can end; whatever else it writes is read past.
fn until_closed(stream: &mut std::net::TcpStream, source: &str, who: &str) {
    stream
        .set_read_timeout(None)
        .expect("a read that ends with the link alone");
    read_stream_frame(stream, source, &format!("{who}'s InitSyn"));
    let mut sink = [0u8; 256];
    loop {
        match stream.read(&mut sink) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                return
            }
            Err(e) => panic!("the silent link of {who} could not be read: {e}\n{source}"),
        }
    }
}

/// Which of its bounds ended a zenohd's dial, as its log names them.
#[derive(Debug, PartialEq, Eq)]
enum EndedBy {
    /// One open's, `transport/unicast/open_timeout` (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `.map_err(|e| zerror!("{e}"))?`, of the elapsed timer).
    OpenTimeout,
    /// The connect phase's, `connect/timeout_ms` (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `Unable to connect to any of {:?}. Timeout!`).
    ConnectTimeout,
}

/// The first bound the log of a zenohd says ended its dial, waited for until it is said: the link
/// may be seen closed before the line is written.
fn zenohds_dial_ended_by(guard: &mut ChildGuard, capture: &mut File, source: &str) -> EndedBy {
    until("the bound zenohd's dial ended by", || {
        // Asked first, so what a zenohd that has ended wrote is all there to read.
        let ended = guard.child_mut().try_wait().expect("zenohd's state");
        let said = read_captured(capture);
        let by = said.lines().find_map(|line| {
            if !line.contains("Unable to connect to") {
                None
            } else if line.contains("deadline has elapsed") {
                Some(EndedBy::OpenTimeout)
            } else if line.contains("Timeout!") {
                Some(EndedBy::ConnectTimeout)
            } else {
                None
            }
        });
        assert!(
            by.is_some() || ended.is_none(),
            "zenohd ended ({ended:?}) and named no bound that ended its dial:\n{said}\n{source}"
        );
        by
    })
}

// wz-proves: none -- the registration gap the legs above record: `zenoh-config`
// is not an inventory atom, though zenohd adjudicates every reading here.
/// `transport/unicast/open_timeout`, read off a node configured only by a document that dials this
/// leg's acceptor, which takes the connection and never answers the InitSyn: the bound the node
/// names as it gives the open up, and that it held the link no shorter than that bound. Upstream
/// bounds one open, the dial and the handshake, by the key and by nothing shorter
/// (`io/zenoh-transport/src/unicast/manager.rs` @
/// `tokio::time::timeout(self.config.unicast.open_timeout, async {`). A real zenohd is brought up
/// on each document first, which is the positive control; the demo is handed the same two.
///
/// No length read here has an upper end, which a loaded host would move. That a node gives an open
/// up no later than the document says is read off the reason: the demo names the bound it kept, and
/// zenohd, whose log names the key and not its value, is brought up once more beside a connect
/// phase's bound between the document's value and the one a node keeps when no document states one,
/// where the timer that fires first is the one its log names.
///
/// The second bound lies past two seconds on purpose: wz once gave an open up when no InitAck came
/// within two seconds, whatever the document said, and a node with that window names another reason.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd and a wz-ap-demo built with `--features zenoh-config`"]
fn a_silent_acceptor_is_given_up_at_the_open_timeout_zenohd_keeps_for_the_same_document() {
    /// (the fragment, the bound it states in milliseconds)
    const DOCUMENTS: [(&str, u64); 2] = [
        ("transport: { unicast: { open_timeout: 300 } }", 300),
        ("transport: { unicast: { open_timeout: 3000 } }", 3000),
    ];
    /// The connect phase's bound the control states beside the first document.
    const CONNECT_MS: u64 = 6000;
    let unstated = SessionTimeouts::from_build().opening_ms;
    assert!(
        DOCUMENTS[0].1 < CONNECT_MS && CONNECT_MS < unstated,
        "a node that ignored the key would give the open up at {unstated} ms, and the control's \
         {CONNECT_MS} ms has to come between that and the {} ms the document states",
        DOCUMENTS[0].1
    );

    let connect = format!("timeout_ms: {CONNECT_MS}, ");
    let mut control = dial_zenohd_connecting(DOCUMENTS[0].0, RunMode::Client, &connect);
    until_closed(&mut control.stream, &control.source, "zenohd");
    assert_eq!(
        zenohds_dial_ended_by(&mut control.guard, &mut control.capture, &control.source),
        EndedBy::OpenTimeout,
        "zenohd did not give the open up at the bound the document states, so it cannot \
         adjudicate the demo's\n{}",
        control.source
    );
    drop(control);

    let mut failures: Vec<String> = Vec::new();
    for (fragment, ms) in DOCUMENTS {
        let bound = Duration::from_millis(ms);

        lasted_at_least(format!("zenohd's open under `{fragment}`"), bound, || {
            let mut node = dial_zenohd(fragment, RunMode::Client);
            until_closed(&mut node.stream, &node.source, "zenohd");
            assert_eq!(
                zenohds_dial_ended_by(&mut node.guard, &mut node.capture, &node.source),
                EndedBy::OpenTimeout,
                "no other bound is stated for a client's dial\n{}",
                node.source
            );
        });

        let mut told = String::new();
        lasted_at_least(format!("the demo's open under `{fragment}`"), bound, || {
            let mut node = dial_the_demo(fragment, RunMode::Client, None, &[]);
            until_closed(&mut node.stream, &node.source, "the demo");
            told = until("the demo's last word", || {
                let said = (node.drained)();
                (said != STDERR_STILL_OPEN).then_some(said)
            });
        });
        let reason = format!("OpenTimeout({bound:?})");
        if !told.contains(&reason) {
            failures.push(format!(
                "for `{fragment}` the demo gave the open up for another reason than {reason}:\n{told}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} disagreement(s) between zenohd and the demo on the same documents:\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

/// The handshake keys of [`CONFIG_KEYS_PROVEN_ON_THE_WIRE`] the zenohd differential does not ask,
/// each with the reason the pinned zenohd cannot adjudicate it on this leg's frames.
const NOT_ASKED_OF_ZENOHD: &[(&str, &str)] = &[
    (
        "transport/shared_memory/enabled",
        "the pinned zenohd is built without shared memory, so its InitSyn offers none whatever the \
         file says; the zenoh-c differential asks it on the shared-memory arm",
    ),
    (
        "transport/multicast/qos/enabled",
        "its frame is the multicast JOIN, which a handshake acceptor does not see",
    ),
    (
        "timestamping/enabled",
        "its effect is on a relayed Put, which needs the three-node star of the relay sweep",
    ),
];

/// The (run-mode, `--max-links`) arms every fixture is asked in.
///
/// R2096 (open-debt item 516). `None` means the flag is not passed at all,
/// which is not laziness — it is what those two run-modes DO with it:
///
/// * `Client` is `--connect`, the one-shot `Role::Initiator`. `main` parses
///   `--max-links` only in the `--peer` arm, so there is no aggregation path
///   here for the flag to select.
/// * `RouterHat` builds its `FaceSources` with `max_links: 1` hard-coded
///   (`runner.rs`, and its comment says why: router-tier aggregation is
///   unwired). Passing a number would read as a claim this arm measures the
///   aggregating path, and it does not.
///
/// `PeerMesh` carries BOTH numbers, and passes the flag EXPLICITLY at 1 as well
/// as at 2 so the only difference between the control and the arm under
/// judgement is the number itself — not whether a flag was present.
///
/// R2204 (open-debt item 220) adds `(PeerMesh, None)`, and it is the arm the
/// register named as missing. An argv-typed flag is AUTHORITATIVE — the
/// expansion withholds the file's value when one is present (`args.rs`,
/// `decide_pair`) — so on the two arms that type `--max-links` the document
/// cannot be what set it, and `transport/unicast/max_links` was unaskable on
/// every arm this table had. This one types no number, so the file's
/// `transport: { unicast: { max_links: N } }` is the only thing choosing
/// `peer_loop`'s dial path. It is additive for every other key: the same
/// documents are asked of one more node.
const ARMS: &[(RunMode, Option<usize>)] = &[
    (RunMode::Client, None),
    (RunMode::PeerMesh, None),
    (RunMode::PeerMesh, Some(1)),
    (RunMode::PeerMesh, Some(2)),
    (RunMode::RouterHat, None),
];

impl RunMode {
    /// What this arm writes on the document's `mode` line.
    ///
    /// R2203 (open-debt item 220) — a method rather than a literal at each
    /// template, because a THIRD proof shape now builds a document of its own
    /// and two spellings of the same arm would be two arms.
    fn document_mode(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::PeerMesh => "peer",
            Self::RouterHat => "router",
        }
    }

    /// Whether a node in this run-mode listens at all, as UPSTREAM decides it.
    ///
    /// R2203 (open-debt item 220) — the relay shape's arm population, DERIVED.
    /// Relaying needs two faces, a node with no listener has one, and which
    /// run-modes listen is `default_listen_endpoint`'s answer rather than a
    /// list of arms this leg excuses: `WhatAmI::Client` is `None` there because
    /// a stock zenoh client never listens. A run-mode that gains a listener
    /// joins the relay sweep by itself.
    fn listens(self) -> bool {
        default_listen_endpoint(self.whatami()).is_some()
    }

    /// The role this arm's document asks for — the value the InitSyn's whatami
    /// has to carry.
    ///
    /// R2179 (open-debt item 220). It is a method on the arm rather than a
    /// table beside the sweep so that adding a run-mode cannot add an arm whose
    /// expected role nobody wrote: the `match` is exhaustive and the compiler
    /// is what says so.
    fn whatami(self) -> WhatAmI {
        match self {
            Self::Client => WhatAmI::Client,
            Self::PeerMesh => WhatAmI::Peer,
            Self::RouterHat => WhatAmI::Router,
        }
    }
}

/// How one arm is named in a failure line: the run-mode plus its link budget.
///
/// A `{mode:?}` alone was enough while the run-mode was the only axis. With two
/// arms sharing `PeerMesh` it is not — a report naming the mode twice with
/// different verdicts is unreadable, and the whole point of the max-links axis
/// is that its two columns are told apart.
struct ArmLabel(RunMode, Option<usize>);

impl std::fmt::Display for ArmLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.1 {
            Some(n) => write!(f, "{:?}[--max-links {n}]", self.0),
            None => write!(f, "{:?}", self.0),
        }
    }
}

/// Which run-mode a fixture's document brings up — and therefore WHICH of wz's
/// two dial paths wrote the frame under judgement.
///
/// R2095 (open-debt item 513) added the axis. It is not a variation for its own
/// sake: the two arms reach different code, and the item exists because one of
/// them reached no `SessionOffer`
/// at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RunMode {
    /// `mode: "client"` — a stock zenoh client never listens, so the document's
    /// `connect` list selects `--connect`: the demo's ONE-SHOT
    /// `Role::Initiator`, which builds its offer in `runner::initiator_offer`.
    ///
    /// This is the arm that was green throughout the item's life, and it is the
    /// CONTROL: a mutation that unwires the mesh must leave it green, or what
    /// the mesh arm measures is not specific to the mesh.
    Client,
    /// `mode: "peer"` — the peer MESH. The document names no `listen`, so
    /// `default_listen_endpoint(Peer)` supplies `tcp/[::]:0` and the run-mode is
    /// `--peer`, whose dials go through `peer_loop`.
    ///
    /// This arm is the whole of what item 513 is about. Before R2095 it carried
    /// `batch_size`, `id` and `lease` — the `SessionInitParams` values — and NO
    /// capability extension whatever, because `peer_loop`'s dial went out
    /// through the bare open.
    PeerMesh,
    /// `mode: "router"` — the router hat, `--router-hat`, the OTHER caller of
    /// `peer_loop`.
    ///
    /// Item 513 named both mesh run-modes, so measuring one would have left the
    /// other's wiring a claim. It is a distinct arm and not a rename of
    /// [`Self::PeerMesh`]: the two are built from different `main` branches
    /// (`RouterHatOpts` vs `PeerOpts`) and either could carry the offer while
    /// the other did not.
    ///
    /// ⚠ Unlike the other two this document NAMES its `listen`, because
    /// `default_listen_endpoint(Router)` is upstream's `tcp/[::]:7447` — a fixed
    /// port, which in a test is a collision waiting for a second run. Naming
    /// `tcp/127.0.0.1:0` keeps the arm ephemeral. What is under judgement is the
    /// frame this node DIALS out, so the address it binds is scaffolding.
    RouterHat,
}

/// Run the demo configured ONLY by a file that names `key`, and return what its
/// handshake actually carried for that key.
///
/// The listener is this test's own socket, so what is read is what the demo
/// wrote. The 2-byte little-endian length prefix is `StreamEnvelope`'s
/// (`stream_link.rs`), and the payload behind it is handed to the dissector
/// rather than to a hand-rolled reader — a second opinion about the frame
/// layout is the last thing a leg about wire fidelity should carry.
///
/// R2085 (open-debt item 505) reaches PAST the first frame. A key announced in
/// the OPEN rather than the INIT — `lease` is the one 211 named — is invisible
/// to a listener that never answers, because the demo has no reason to proceed.
/// So for those keys this speaks the one frame it has to: an InitAck built by
/// `handshake_encode::encode_init`, wz's own production encoder. That keeps the
/// instrument made of this tree's codec at BOTH ends, adds no public surface,
/// and leaves the thing under judgement where it was — the bytes the demo sent.
/// R2118 (open-debt item 507) — the stalled message, and its witness, live in
/// this crate's LIBRARY.
///
/// They were written here first and moved for a reason worth keeping: Layer C0
/// requires every test in a binary-dep fixture to carry the ignore attribute,
/// because `cargo test --workspace` on a fresh checkout has no `wz-ap-demo` to
/// spawn. An ignored witness runs only under a `--ignored` sweep — and this one
/// needs no process, no socket and no daemon, so ignoring it would have put a
/// pure-function assertion in no ordinary run at all.
///
/// ⚠ This paragraph deliberately spells neither attribute out. Layer C0's
/// skip-token check is LEXICAL: it treats any line carrying the test attribute
/// as opening a test and demands a token from the next function it sees, so
/// prose naming that attribute adopts whatever helper follows it. Measured
/// here, on the first draft of this very comment.
///
/// See `wz_integration_tests::common::still_running_reason` for what the
/// message says and why it says it that way.
use wz_integration_tests::common::still_running_reason;

/// A demo brought up on ONE document and caught at its first dial.
///
/// R2202 (open-debt item 220) — extracted from `handshake_field_from_a_config`,
/// which was the only caller until this round added a second proof shape. The
/// shapes read different wires — a handshake frame off the accepted TCP link, a
/// JOIN beacon off a multicast group — and they are comparable only while the
/// NODE is the same one: the same document template, the same argv, and the same
/// "it dialled, so it is up" anchor. Two copies of that setup would be two nodes
/// wearing one arm label, which is exactly the confusion the arm axis exists to
/// prevent.
struct DialledDemo {
    /// Kills the child on drop. FIRST field on purpose: struct fields drop in
    /// declaration order, so the node dies before the file it was pointed at is
    /// unlinked.
    guard: ChildGuard,
    /// The accepted loopback link. The handshake shape reads frames off it; the
    /// beacon shape needs only that it HAPPENED.
    stream: std::net::TcpStream,
    /// The document, verbatim, so a failure message can be pasted into a shell.
    source: String,
    /// The child's stderr once it closes — the reason a refused document gives.
    drained: Box<dyn Fn() -> String>,
    /// Held so the config file outlives the child that reads it.
    config: NamedTempFile,
}

/// What [`DialledDemo::drained`] answers while the child holds its stderr.
const STDERR_STILL_OPEN: &str = "<the child's stderr did not close>";

/// The document a node of the wire legs is brought up on: the arm's `mode`, a dial of this leg's
/// acceptor at `port`, scouting off, and `fragment`. One template for the demo and for zenohd, so
/// the differential leg hands both nodes the same bytes.
///
/// ⚠ `PeerMesh` deliberately names NO `listen`. A binding mode whose document
/// names an empty listen list selects no run-mode at all (`args.rs`), so
/// spelling one here would swap the arm under test for a node that never
/// dials. Leaving it unnamed is what lets `default_listen_endpoint(Peer)`
/// supply `tcp/[::]:0`, which is upstream's own default for the mode.
/// `RouterHat` names one for the opposite reason — see that variant's doc.
fn wire_document(fragment: &str, run_mode: RunMode, port: u16) -> String {
    wire_document_connecting(fragment, run_mode, port, "")
}

/// [`wire_document`], its `connect` object opening with the members `connect`, each with its comma.
fn wire_document_connecting(fragment: &str, run_mode: RunMode, port: u16, connect: &str) -> String {
    let mode = run_mode.document_mode();
    let listen = match run_mode {
        RunMode::Client | RunMode::PeerMesh => "",
        RunMode::RouterHat => "  listen: { endpoints: [\"tcp/127.0.0.1:0\"] },\n",
    };
    format!(
        r#"{{
  mode: "{mode}",
{listen}  connect: {{ {connect}endpoints: ["tcp/127.0.0.1:{port}"] }},
  scouting: {{ multicast: {{ enabled: false }} }},
  {fragment},
}}
"#
    )
}

/// Spawn the demo on a document that names `fragment`, and return once it has
/// dialled this leg's acceptor.
fn dial_the_demo(
    fragment: &str,
    run_mode: RunMode,
    max_links: Option<usize>,
    extra_argv: &[String],
) -> DialledDemo {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback acceptor");
    let port = listener
        .local_addr()
        .expect("the acceptor has an address")
        .port();
    // R2091b (open-debt item 511) pinned this to `client` and said why; R2095
    // (item 513) makes it a PARAMETER, which is the whole shape of the fix.
    //
    // The history is worth keeping. It said `peer` until the round that made
    // `mode` select the run-mode, and it worked only because a peer document
    // with no listen endpoint USED to expand to `--connect`, the single-session
    // initiator. It expands to the peer MESH now, which is what a stock peer is
    // — and the mesh's dial built no `SessionOffer` at all, so the three
    // capability keys stopped reaching the InitSyn. Measured here, by this leg:
    // `transport/unicast/lowlatency` came back `absent` where the file said
    // `offered`. Item 511 pinned the fixture to the run-mode it could still
    // measure and filed the gap as 513 rather than papering over it.
    //
    // R2095 wired `peer_loop`'s dial and accept sites to a `SessionOffer` and
    // this leg is what holds that wiring: `PeerMesh` asks the SAME files of the
    // mesh path, and `Client` stays as the control that says a mesh failure is
    // the mesh's.
    let source = wire_document(fragment, run_mode, port);
    let file = staged_config(&source);

    // R2095 (open-debt item 507's discipline, applied here) — the child's stderr
    // is PIPED, not discarded.
    //
    // It used to be `Stdio::null()`, and that is exactly the shape 507 is about:
    // when the demo refuses a document — a mode this build has no feature for, a
    // key it will not take — it says so on stderr and exits, and a leg that
    // dropped the pipe could report only "the demo never dialled". The run-mode
    // axis makes that reachable in a new way (`mode: "peer"` needs
    // `routing-peer`, `mode: "router"` needs `router-hat-router`), so the reason
    // has to survive to the failure message.
    // R2096 (open-debt item 516) — the aggregation budget rides ARGV, not the
    // document, and that is deliberate.
    //
    // `transport/unicast/max_links` IS a honoured config key, so the file could
    // carry it — but every fixture fragment already opens its own `transport`
    // object, and a document with two of them is the `duplicate field` refusal
    // R2077 met on `listen`. Typing the flag is not a workaround for that: the
    // expansion treats an argv-typed flag as authoritative and withholds the
    // file's value (`args.rs`, `decide_pair`), which is the documented override
    // path. What is under judgement here is still only what the FILE's
    // capability keys reached; the arm decides which of wz's dial paths carried
    // them.
    //
    // R2202 (open-debt item 220) — `extra_argv` rides the same rule and for the
    // same reason. Its one caller passes `--multicast-locator`, which names the
    // GROUP the beacon shape observes; that is scaffolding, exactly as the
    // acceptor's own port is, and it is not the expansion of the key under
    // judgement (`transport/multicast/qos/enabled` reaches `--multicast-qos`,
    // which only the FILE may type).
    let mut cmd = Command::new(&demo);
    cmd.arg("--config")
        .arg(file.path())
        .arg("--key")
        .arg("demo/wire");
    if let Some(n) = max_links {
        cmd.arg("--max-links").arg(n.to_string());
    }
    cmd.args(extra_argv);
    let mut child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wz-ap-demo");
    // Drained on a thread so a demo that fills the pipe buffer is not blocked by
    // this test's own read schedule. The receiver is read only on the failure
    // paths below, where it is the whole point.
    let stderr = child.stderr.take().expect("the child's stderr is piped");
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut text = String::new();
        let mut stderr = stderr;
        let _ = std::io::Read::read_to_string(&mut stderr, &mut text);
        let _ = stderr_tx.send(text);
    });
    let drained = move || {
        stderr_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| String::from(STDERR_STILL_OPEN))
    };
    let mut guard = ChildGuard::wrap("wz-ap-demo (wire batch)", child);

    // R2083 — accept with a DEADLINE. `TcpListener::accept` blocks forever, and
    // a test that waits forever does not fail: it takes the whole job's budget
    // with it. That is not hypothetical — R2082's leg reached Layer E through a
    // missing skip token, met a demo built without `zenoh-config` (which exits
    // on `--config`), and the hosted `demo-spawning e2e` job was CANCELLED on
    // its budget rather than reporting anything. The token is fixed above; this
    // is the half that makes the leg safe wherever it runs.
    listener
        .set_nonblocking(true)
        .expect("a listener that can be polled");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let (stream, _) = loop {
        match listener.accept() {
            Ok(pair) => break pair,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // R2095 — ask whether the child is still ALIVE before asking
                // whether the deadline has passed. A demo that exited on the
                // first line of `main` will never dial, and waiting the full 20s
                // to say so turns one refused document into 20 seconds of the
                // job's budget per fixture. `try_wait` is the cheap question;
                // the stderr it exited with is the answer the message needs.
                if let Ok(Some(status)) = guard.child_mut().try_wait() {
                    panic!(
                        "the demo exited ({status}) before dialling the \
                         acceptor:\n{}\n{source}",
                        drained()
                    );
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{}\n{source}",
                    still_running_reason(&drained())
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("the acceptor could not accept: {e}\n{source}"),
        }
    };
    stream
        .set_nonblocking(false)
        .expect("blocking reads on the accepted stream");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a read deadline");

    DialledDemo {
        guard,
        stream,
        source,
        drained: Box::new(drained),
        config: file,
    }
}

/// The multicast group the beacon shape pins every run to.
///
/// The ADDRESS is this leg's own choice and the node is TOLD it
/// (`--multicast-locator`), as a router joins no group it is not told. The PORT is ephemeral — see
/// [`beacon_reading_from_a_config`], where it comes from the observer's own
/// bind, so two runs on one host never share a group socket.
const BEACON_GROUP: std::net::Ipv4Addr = std::net::Ipv4Addr::new(224, 0, 0, 225);

/// How long a node is given to broadcast, AFTER it has dialled.
///
/// The dial is the liveness anchor and it is what makes a SILENT verdict mean
/// anything: [`dial_the_demo`] returns only once the node is up, and the router
/// hat spawns its multicast egress BEFORE the peer loop that dials
/// (`runner.rs`). So this is a beacon-INTERVAL budget and not a startup one —
/// the group's `join_interval_ms` is 100, which makes four seconds about forty
/// chances. A silent arm costs the whole of it, which is why it is seconds
/// rather than tens of them.
const BEACON_BUDGET: Duration = Duration::from_secs(4);

/// What the node's multicast JOIN beacon carried — `None` when it broadcast none
/// at all on the group its locator names.
///
/// R2202 (open-debt item 220). `transport/multicast/qos/enabled`'s effect is a
/// field of a frame this leg had never read: upstream carries `ext_qos` on a
/// Join (`zenoh-protocol` join.rs:103) and gates it on
/// `config.transport().multicast().qos().enabled()` (`io/zenoh-transport`
/// multicast/manager.rs:118). A handshake acceptor cannot see that at all, so
/// the item's own words were "the FIXTURES mechanism needs widening rather than
/// just another fixture" — this is the widening, and the datagram half of it is
/// the shape `zenoh_join_qos_foreign_witness` already proved on this tree.
///
/// `None` is a READING, not a failure. Which run-modes broadcast is not declared
/// anywhere here: the sweep derives it from what the arms actually did, so an arm
/// that starts or stops beaconing changes the verdict instead of being excused by
/// a table.
fn beacon_reading_from_a_config(
    fragment: &str,
    run_mode: RunMode,
    max_links: Option<usize>,
) -> Option<String> {
    // ⚠ SO_REUSEADDR IS LOAD-BEARING and `std::net::UdpSocket` cannot set it.
    // The node JOINs its own group on its group face (`spawn_router_mcast_group`),
    // so two sockets share this port, and a receiver without the option gets
    // NOTHING. Measured on this tree already, against zenohd, by
    // `zenoh_join_qos_foreign_witness` — which recorded zero datagrams for a
    // whole budget until it set the option.
    let raw = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .expect("open a UDP socket");
    raw.set_reuse_address(true)
        .expect("SO_REUSEADDR, or the node keeps the group to itself");
    // Port 0: the kernel picks, and the number it picks is what the node is then
    // TOLD to use. A fixed port would make two concurrent runs one run.
    raw.bind(&std::net::SocketAddrV4::new(std::net::Ipv4Addr::UNSPECIFIED, 0).into())
        .expect("bind an ephemeral multicast port");
    let observer: std::net::UdpSocket = raw.into();
    let group_port = observer
        .local_addr()
        .expect("the observer has an address")
        .port();
    observer
        .join_multicast_v4(&BEACON_GROUP, &std::net::Ipv4Addr::LOCALHOST)
        .expect("join the group on loopback");
    observer
        .set_read_timeout(Some(Duration::from_millis(250)))
        .expect("a read deadline, so a silent group cannot hang this leg");

    // `#iface=127.0.0.1` rather than `#iface=lo`: the selector's FIRST arm takes
    // an address literal and needs no interface table at all
    // (`link_interfaces::multicast_iface_selector_v4`), so the egress is pinned
    // to the interface this observer joined on without depending on what the
    // loopback device is named. Unpinned, the datagram leaves by the host's
    // default multicast route and a receiver joined on loopback never sees it.
    let locator = format!("udp/{BEACON_GROUP}:{group_port}#iface=127.0.0.1");
    let demo = dial_the_demo(
        fragment,
        run_mode,
        max_links,
        &[String::from("--multicast-locator"), locator],
    );

    let mut reading = None;
    let deadline = std::time::Instant::now() + BEACON_BUDGET;
    let mut buf = [0u8; 65_535];
    while reading.is_none() && std::time::Instant::now() < deadline {
        let Ok((n, _)) = observer.recv_from(&mut buf) else {
            continue;
        };
        if n == 0 {
            continue;
        }
        // The dissector, not a hand-rolled reader — the same second-opinion rule
        // the handshake shape follows. A datagram that does not parse, or parses
        // as something other than a JOIN, is not this shape's subject: the group
        // also carries this node's data plane.
        let Ok(field) = dissect_transport_message(&buf[..n], 0) else {
            continue;
        };
        if field.name != "Join" {
            continue;
        }
        // ⚠ NOT `field.find("qos")` — the dissector names an extension's entry
        // `ext_name` and puts the NAME in its value, which is why `ext_names`
        // exists and why the handshake shape's `Presence` arm carries the same
        // warning. `find` would answer None for every extension that exists.
        reading = Some(if ext_names(&field).iter().any(|n| n == "qos") {
            String::from("offered")
        } else {
            String::from("absent")
        });
    }
    // The node has said everything this reading needed; killing it here rather
    // than at the end of the sweep keeps at most one demo alive at a time.
    drop(demo);
    reading
}

/// What a node did with a Put it was asked to RELAY.
///
/// R2203 (open-debt item 220). `timestamping/enabled` is the last key in the
/// item's `not-yet-read` queue that a fixture can reach, and its effect is on
/// neither a handshake frame nor a beacon: the forwarder applies it at ONE site,
/// `route_push` (`router_forward.rs`), which is the
/// path an INBOUND Push takes on its way out the other faces. So the subject is
/// a node with TWO links, and the reading is the `t` flag of the Put that came
/// out — zenoh-protocol `put.rs:43`, whose `timestamp` field at `:50` the
/// dissector walks as a nested `timestamp` under a `put` node.
///
/// Four outcomes, and the first two are the pair R2198's lesson is about: one
/// word must not cover "this node declined to stamp" and "nothing ever reached
/// it". The inbound half of the capture is what separates them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RelayReading {
    /// No Put reached the node at all, so this run measured NOTHING about the
    /// key — the topology did not stand up. Never a pass.
    NoInbound,
    /// A Put reached it and none left by the other face: this node does not
    /// relay. A reading, not an excuse.
    NoRelay,
    /// It relayed, and every Put that came out carried a timestamp.
    Stamped,
    /// It relayed, and every Put that came out was bare.
    Bare,
    /// It relayed some stamped and some bare. zenoh stamps once, at the head of
    /// the forward path, so a split is a defect rather than a reading.
    Mixed,
}

impl RelayReading {
    /// The spelling a fixture row compares against, or `None` for the outcomes
    /// that are not a reading of the key.
    fn as_str(self) -> Option<&'static str> {
        match self {
            Self::Stamped => Some("stamped"),
            Self::Bare => Some("bare"),
            Self::NoInbound | Self::NoRelay | Self::Mixed => None,
        }
    }
}

/// The synthesised ports the tap recordings are wrapped in.
///
/// The LISTENER's is the lesser of the two on purpose: `wz_capture` names the
/// lesser `(addr, port)` endpoint [`Direction::A`], both endpoints here are
/// `127.0.0.1`, and this leg reads the two halves apart. Asserted below rather
/// than trusted.
const TAP_LISTENER_PORT: u16 = 7447;
/// See [`TAP_LISTENER_PORT`].
const TAP_DIALER_PORT: u16 = 40001;

/// How long the three-node star is given to converge and publish.
///
/// The publisher republishes every app tick, so once the mesh converges delivery
/// is self-healing and there is no one-shot drop to race. This is therefore a
/// CONVERGENCE budget: three processes, two of them dialling through a relay.
const RELAY_BUDGET: Duration = Duration::from_secs(25);

/// The keyexpr the star publishes on. Deliberately NOT the `--key` the relaying
/// node is given, so the node under judgement is a transit rather than a
/// subscriber of its own.
const RELAY_KEYEXPR: &str = "demo/relay";

/// A direct child by name.
///
/// ⛔ NOT `Field::find`, which is depth-first: a `put` node's `timestamp` is a
/// nested field with children of its own, and several other messages in one
/// frame carry a `t` flag. R2046 recorded the same trap one level up.
fn own_child<'a>(
    field: &'a wz_session_core::dissect::Field,
    name: &str,
) -> Option<&'a wz_session_core::dissect::Field> {
    match &field.value {
        FieldValue::Nested(children) => children.iter().find(|c| c.name == name),
        _ => None,
    }
}

/// Whether each `put` under `field` carried a timestamp, in wire order.
fn put_stamps(field: &wz_session_core::dissect::Field, out: &mut Vec<bool>) {
    if field.name == "put" {
        out.push(matches!(
            own_child(field, "t").map(|f| &f.value),
            Some(FieldValue::Flag(true))
        ));
    }
    if let FieldValue::Nested(children) = &field.value {
        for child in children {
            put_stamps(child, out);
        }
    }
}

/// The `put` stamps a tap recorded, split by which endpoint wrote them.
///
/// The recording is wrapped as a pcap and handed to `wz_capture`, the same route
/// every other witness on this tap takes, so the TCP reassembly and the
/// message framing are the analyzer's rather than this leg's.
fn puts_by_side(recording: &Recording) -> (Vec<bool>, Vec<bool>) {
    let segments = recording.lock().expect("recording lock").clone();
    if segments.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let pcap = synthesise_pcap(&segments, TAP_DIALER_PORT, TAP_LISTENER_PORT);
    let Ok(dissection) = Dissection::from_pcap(&pcap) else {
        return (Vec::new(), Vec::new());
    };
    let flows = dissection.flows();
    let Some(flow) = flows.first() else {
        return (Vec::new(), Vec::new());
    };
    // DERIVED, not assumed: the constants above decide which half is A, and this
    // is where that decision is checked instead of being remembered.
    assert_eq!(
        (flow.flow.low.port, flow.flow.high.port),
        (u32::from(TAP_LISTENER_PORT), u32::from(TAP_DIALER_PORT)),
        "the synthesised ports decide which half is Direction::A"
    );
    let (mut from_listener, mut from_dialer) = (Vec::new(), Vec::new());
    for frame in flow.frames().iter() {
        let Ok(bytes) = flow.message_bytes(&frame) else {
            continue;
        };
        let Ok(walked) = dissect_transport_message(&bytes, 0) else {
            continue;
        };
        let sink = if frame.direction == wz_session_core::passive::Direction::A {
            &mut from_listener
        } else {
            &mut from_dialer
        };
        put_stamps(&walked, sink);
    }
    (from_dialer, from_listener)
}

/// Spawn a demo with its stderr captured to a file a marker can be waited for.
fn spawn_captured(
    label: &'static str,
    demo: &std::path::Path,
    args: &[String],
) -> (ChildGuard, File) {
    let stderr = tempfile::tempfile().expect("tempfile for node stderr");
    let writer = stderr.try_clone().expect("dup the stderr handle");
    let child = Command::new(demo)
        .args(args)
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::from(writer))
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {label}: {e}"));
    (ChildGuard::wrap(label, child), stderr)
}

/// Stand up the three-node star around a node configured ONLY by a file, and
/// read what it did to the Put it relayed.
///
/// ```text
///   P2 --publish--> [tap B] --> R (the document's node) --> [tap A] --> C1 --key
/// ```
///
/// R2892 — the subscriber is a CLIENT. A stock zenohd 1.10, as router and as
/// peer, relays a Put from a peer to a client and NOT from one peer to another
/// peer that reaches only it (measured: 5 samples to the client, 0 to the peer,
/// with gossip off and no listener on either end), because its peer hat routes a
/// Put only to a region other than the one it came from
/// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `self.region() != *src_region`).
/// A peer subscriber made this star one the pin never relays, and after R2888
/// the router arm read `NoInbound` for exactly that reason.
///
/// The two taps are the whole instrument. Tap B says a Put ARRIVED (and that it
/// arrived BARE — the control, since the publisher's own document is not the one
/// under judgement); tap A says what left. Neither peer is configured by the
/// file: only R is, so a difference between two runs is the file's.
fn relay_reading_from_a_config(fragment: &str, run_mode: RunMode) -> RelayReading {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);

    // ONE reservation: `PortReservation::pick` refuses an OVERLAPPING second on
    // this thread (R2049), and the taps bind their own ephemeral ports.
    let reservation = PortReservation::pick();
    let relay_port = reservation.port();
    let (sub_tap, sub_rec) = tap_proxy(relay_port);
    let (pub_tap, pub_rec) = tap_proxy(relay_port);

    let mode = run_mode.document_mode();
    // The node NAMES its listen address because the two peers have to find it,
    // and a `:0` would keep the port from this leg. That is scaffolding, the
    // same as the acceptor port the handshake shape writes into its own
    // template; the key under judgement is still only what `fragment` says.
    let source = format!(
        r#"{{
  mode: "{mode}",
  listen: {{ endpoints: ["tcp/127.0.0.1:{relay_port}"] }},
  scouting: {{ multicast: {{ enabled: false }} }},
  {fragment},
}}
"#
    );
    let config = staged_config(&source);

    let (relay_guard, mut relay_err) = spawn_captured(
        "wz-ap-demo (relay under judgement)",
        &demo,
        &[
            String::from("--config"),
            config.path().display().to_string(),
            String::from("--key"),
            String::from("demo/relay-transit"),
        ],
    );
    // Both run-modes that reach this shape print this; waiting on it rather than
    // on a per-mode spelling keeps the marker one string.
    let bound = wait_for_substring(&mut relay_err, "listening on 127.0.0.1:", DEMO_BUDGET);
    drop(reservation);
    bound.unwrap_or_else(|c| {
        panic!("the relay node never bound {relay_port}:\n{c}\n{source}");
    });

    let (sub_guard, mut sub_err) = spawn_captured(
        "wz-ap-demo (relay subscriber, a client)",
        &demo,
        &[
            String::from("--connect"),
            format!("127.0.0.1:{sub_tap}"),
            String::from("--key"),
            String::from(RELAY_KEYEXPR),
        ],
    );
    let (pub_guard, _pub_err) = spawn_captured(
        "wz-ap-demo (relay publisher)",
        &demo,
        &[
            String::from("--peer"),
            String::from("127.0.0.1:0"),
            String::from("--connect"),
            format!("127.0.0.1:{pub_tap}"),
            String::from("--publish"),
            String::from(RELAY_KEYEXPR),
        ],
    );

    // A timeout is NOT a failure here: an arm whose run-mode does not relay will
    // never log this, and saying so is one of the four readings. What the taps
    // recorded is the verdict.
    let delivered = wait_for_substring(&mut sub_err, "SUBSCRIBER FIRED", RELAY_BUDGET);
    drop(pub_guard);
    drop(sub_guard);
    drop(relay_guard);
    // The pumps end when their sockets close with the children; give them the
    // moment that takes before the recordings are read.
    std::thread::sleep(Duration::from_millis(200));

    let (inbound, _) = puts_by_side(&pub_rec);
    let (_, outbound) = puts_by_side(&sub_rec);
    eprintln!(
        "relay {mode}: inbound put(s) {inbound:?}, relayed put(s) {outbound:?}, \
         subscriber saw data: {}",
        delivered.is_ok()
    );
    // THE CONTROL, and it is asserted rather than printed: the publisher is not
    // configured by the file under judgement, so what it puts on the wire must
    // be bare in EVERY run. A stamped inbound Put would mean the reading below
    // is about the publisher's clock and not about this node's.
    assert!(
        inbound.iter().all(|stamped| !stamped),
        "the publisher's own Put arrived STAMPED, so a stamp read downstream \
         would not be this node's: {inbound:?}\n{source}"
    );

    if inbound.is_empty() {
        return RelayReading::NoInbound;
    }
    if outbound.is_empty() {
        return RelayReading::NoRelay;
    }
    if outbound.iter().all(|stamped| *stamped) {
        RelayReading::Stamped
    } else if outbound.iter().all(|stamped| !stamped) {
        RelayReading::Bare
    } else {
        RelayReading::Mixed
    }
}

fn handshake_field_from_a_config(
    key: &str,
    fragment: &str,
    run_mode: RunMode,
    max_links: Option<usize>,
) -> String {
    // R2202 (open-debt item 220) — the document, the argv and the "it dialled,
    // so it is up" anchor moved into [`dial_the_demo`], because a SECOND proof
    // shape now brings the same node up and reads a DIFFERENT wire off it. Two
    // copies of that setup would be two nodes wearing one arm label, and the
    // arms are the only thing that makes the two shapes comparable.
    let DialledDemo {
        guard,
        mut stream,
        source,
        drained: _drained,
        config: _config,
    } = dial_the_demo(fragment, run_mode, max_links, &[]);
    let reading = handshake_field_off_the_link(key, &mut stream, &source, "the demo");
    drop(guard);
    reading
}

/// A REAL zenohd brought up on the same [`wire_document`] the demo is, and what its handshake
/// carried for `key`.
///
/// The acceptor is this test's socket and the reading is [`handshake_field_off_the_link`], the
/// one the demo's frames are read with, so a difference between the two nodes' readings is a
/// difference in what they wrote and not in how this leg read it.
fn zenohd_handshake_field_from_a_config(key: &str, fragment: &str, run_mode: RunMode) -> String {
    let DialledZenohd {
        guard,
        mut stream,
        source,
        capture: _capture,
        config: _config,
    } = dial_zenohd(fragment, run_mode);
    let reading = handshake_field_off_the_link(key, &mut stream, &source, "zenohd");
    drop(guard);
    reading
}

/// A REAL zenohd brought up on ONE [`wire_document`] and caught at its first dial: the zenohd
/// twin of [`DialledDemo`], so a leg that reads the link reads the two nodes' links alike.
struct DialledZenohd {
    /// Kills the child on drop; first, so it dies before its file is unlinked.
    guard: ChildGuard,
    /// The accepted loopback link, blocking, with a 20 s read deadline.
    stream: std::net::TcpStream,
    /// The document, verbatim, for a failure message.
    source: String,
    /// What zenohd printed, for a failure message.
    capture: File,
    /// Held so the config file outlives the child that reads it.
    config: NamedTempFile,
}

/// Spawn zenohd on a [`wire_document`] that names `fragment`, and return once it has dialled
/// this leg's acceptor.
fn dial_zenohd(fragment: &str, run_mode: RunMode) -> DialledZenohd {
    dial_zenohd_connecting(fragment, run_mode, "")
}

/// [`dial_zenohd`] on a [`wire_document_connecting`].
fn dial_zenohd_connecting(fragment: &str, run_mode: RunMode, connect: &str) -> DialledZenohd {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback acceptor");
    let port = listener
        .local_addr()
        .expect("the acceptor has an address")
        .port();
    let source = wire_document_connecting(fragment, run_mode, port, connect);
    let config = staged_config(&source);
    let (mut guard, mut capture) = spawn_on_config("zenohd (wire differential)", config.path());

    listener
        .set_nonblocking(true)
        .expect("a listener that can be polled");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if let Ok(Some(status)) = guard.child_mut().try_wait() {
                    panic!(
                        "zenohd exited ({status}) before dialling the acceptor:\n{}\n{source}",
                        read_captured(&mut capture)
                    );
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "zenohd never dialled the acceptor within the deadline:\n{}\n{source}",
                    read_captured(&mut capture)
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("the acceptor could not accept: {e}\n{source}"),
        }
    };
    stream
        .set_nonblocking(false)
        .expect("blocking reads on the accepted stream");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a read deadline");
    DialledZenohd {
        guard,
        stream,
        source,
        capture,
        config,
    }
}

/// What the handshake a node `who` opened on `stream` carried for `key`, read by this tree's
/// dissector out of the frame [`wire_reading`] names for it.
fn handshake_field_off_the_link(
    key: &str,
    stream: &mut std::net::TcpStream,
    source: &str,
    who: &str,
) -> String {
    let payload = read_stream_frame(stream, source, &format!("{who}'s first frame"));

    let (frame, reading) = wire_reading(key);
    let wire_name = reading.field();
    let payload = match frame {
        HandshakeFrame::InitSyn => payload,
        HandshakeFrame::OpenSyn => {
            // The InitSyn is not what is being read here, but it is still the
            // frame that has to have arrived: answering an OPEN with an INIT|ACK
            // would leave the next read waiting on a peer that had already given
            // up, and the deadline would then blame the wrong thing.
            let init = dissect_transport_message(&payload, 0).unwrap_or_else(|e| {
                panic!("wz cannot dissect {who}'s first frame: {e:?}\n{source}")
            });
            // An INIT is told by its `zid` and an OPEN by its `lease`. Not by
            // `batch_size`: that rides behind the `S` flag, which upstream sets
            // only when the size or the resolution is not the default, so a
            // zenohd InitSyn for a document that names neither carries none.
            assert!(
                init.find("zid").is_some() && init.find("lease").is_none(),
                "the first frame is not an InitSyn, so the OPEN this leg wants \
                 will never be sent\n{init:?}"
            );

            // An honest InitAck, built by THIS TREE'S OWN encoder. Nothing is
            // exported to make it: `handshake_encode::encode_init` is already
            // public, which is what open-debt 505 had not checked when it listed
            // "a new observation surface" and "a hand-rolled accept FSM" as the
            // only two routes to the OPEN. The acceptor here is an INSTRUMENT --
            // what is judged is still only what the node wrote.
            let mut params = instrument_init_params(WhatAmI::Router, &[0x0a; 4]);
            params.cookie = vec![0xc0, 0x0c, 0x1e, 0x00];
            let ack = encode_init(&params, true, &[], None)
                .unwrap_or_else(|e| panic!("wz cannot encode its own InitAck: {e:?}"));
            let len = u16::try_from(ack.len()).expect("an InitAck fits a 2-byte prefix");
            stream
                .write_all(&len.to_le_bytes())
                .and_then(|()| stream.write_all(&ack))
                .unwrap_or_else(|e| panic!("could not answer the InitSyn: {e}\n{source}"));
            read_stream_frame(stream, source, &format!("{who}'s OPEN"))
        }
    };

    let field = dissect_transport_message(&payload, 0)
        .unwrap_or_else(|e| panic!("wz cannot dissect the frame it asked for: {e:?}\n{source}"));

    // R2086 — a key can be settled by a field that is either THERE or NOT, with
    // no value to read. The four transport capabilities the demo offers ride the
    // InitSyn as UNIT extensions (`ext_name.rs`: `qos` 0x1, `multi_link` 0x4,
    // `low_latency` 0x5, `compression` 0x6): a UNIT ext carries no payload, so
    // its PRESENCE is the whole announcement. Reporting that as a value keeps the
    // sweep's contract intact -- two runs must still disagree -- without pretending
    // to read a number that is not on the wire.
    if let Reading::Presence(name) = reading {
        // ⚠ NOT `field.find(name)`. The dissector does not name an extension's
        // field after the extension: it emits a field CALLED `ext_name` whose
        // VALUE is the name (`dissect.rs:742`), because an ext entry's identity
        // is its id and the name is a reading of that id. `find` would have
        // returned None for every extension that exists, which is a green
        // "absent" for the wrong reason -- and both runs would have agreed, so
        // only the two-run rule would have caught it.
        let offered = ext_names(&field);
        // The verdict stays canonical so the sweep can compare it; the list goes
        // to stderr, where a round asking "why is this absent" reads it under
        // `--nocapture` instead of re-deriving it.
        eprintln!("wire {key} ({who}): the InitSyn offered {offered:?}");
        return if offered.iter().any(|n| n == name) {
            "offered".to_string()
        } else {
            "absent".to_string()
        };
    }

    match field.find(wire_name).map(|f| &f.value) {
        Some(FieldValue::Uint(v)) if wire_name == "lease" => {
            // The lease's UNIT is on the wire, in the OPEN's `t` flag: set means
            // seconds. Reporting the raw number would make a leg about wire
            // fidelity depend on which unit the encoder happened to choose, so
            // the flag is read and the value normalised back to milliseconds by
            // the same `lease_from_wire` the receiving side uses.
            let in_seconds = matches!(
                field.find("t").map(|f| &f.value),
                Some(FieldValue::Flag(true))
            );
            lease_from_wire(in_seconds, *v).to_string()
        }
        Some(FieldValue::Uint(v)) => v.to_string(),
        // R2179 (open-debt item 220) — a field PACKED INTO BITS of a byte, which
        // no wire-proven key had been before `mode`. The dissector reports those
        // as `Bits` rather than `Uint` (`dissect.rs`: `bits("whatami", ..)`),
        // and this arm's absence is what the leg failed on first — loudly, by
        // the `other` arm below, which printed `Some(Bits(2))` and named the
        // gap rather than reporting the key as missing. That is the arm doing
        // its job: an unreadable field is not an absent one.
        Some(FieldValue::Bits(v)) => v.to_string(),
        // A code the dissector names in upstream's own words (the `sn_res` widths), compared as
        // the word: the code behind it is what both nodes wrote, and the word is a bijection of it.
        Some(FieldValue::Label(word)) => word.to_string(),
        // The zid, spelled as ZENOH prints it and not in the
        // wire's byte order. The frame carries the id as its little-endian bytes;
        // zenoh prints those read as a `u128` in hex, so the text is the bytes
        // REVERSED. This arm rendered them per byte in wire order until the demo
        // learned to read `--zid` and a config `id` the way zenoh does, and from
        // that round `id: "a1b2c3d4"` reached the wire correctly and was read
        // back here as `d4c3b2a1`: the leg had agreed with the demo's old,
        // reversed decode rather than with zenoh's.
        //
        // The recipe is `zid_to_zenoh_hex`, the function the demo names its own
        // node with. It is adjudicated against a running zenohd where a zenohd
        // prints a zid it received (`a_configured_zenohd_zid_renders_as_it_was_written`
        // and the adminspace interop legs), so the wire text here is compared
        // in the one spelling both implementations print.
        //
        // The tree types a zid as `Zid` since revision 17 of the field
        // document, so that is the variant this arm reads; it used to be a
        // `Bytes` field, and the recipe above is now also the one the tree's own
        // `value` uses. Only the zid is a reading of this kind: a bytes-valued
        // key falls to the arm below, which names it, rather than inheriting it.
        Some(FieldValue::Zid(b)) if wire_name == "zid" => zid_to_zenoh_hex(b),
        other => panic!("the frame carries no {wire_name}: {other:?}\n{field:?}"),
    }
}

/// Which handshake frame a wire-proven key rides in, and the dissector's own
/// name for it there.
///
/// A key whose wire spelling this leg cannot read is refused LOUDLY rather than
/// reported as a miss: adding a name to `CONFIG_KEYS_PROVEN_ON_THE_WIRE` is a
/// claim that something reads it, and this is where that claim is kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HandshakeFrame {
    InitSyn,
    OpenSyn,
}

/// Every extension NAME the dissector could read in this frame, in order.
///
/// An ext entry is identified on the wire by its id; `ext_name` is the
/// dissector's READING of that id, carried as a `Label` field beside it. So the
/// question "was this capability offered" is a scan for that label's value, and
/// it has to visit every entry -- `Field::find` stops at the first match, and
/// what is wanted here is the whole chain.
fn ext_names(field: &wz_session_core::dissect::Field) -> Vec<String> {
    fn walk(f: &wz_session_core::dissect::Field, out: &mut Vec<String>) {
        if f.name == "ext_name" {
            if let FieldValue::Label(name) = &f.value {
                out.push(name.to_string());
            }
        }
        if let FieldValue::Nested(children) = &f.value {
            for child in children {
                walk(child, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(field, &mut out);
    out
}

/// How a key's effect shows up in its frame: as a field carrying a VALUE, or as
/// a field that is simply present or missing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reading {
    Value(&'static str),
    Presence(&'static str),
}

impl Reading {
    fn field(self) -> &'static str {
        match self {
            Self::Value(name) | Self::Presence(name) => name,
        }
    }
}

fn wire_reading(key: &str) -> (HandshakeFrame, Reading) {
    use HandshakeFrame::{InitSyn, OpenSyn};
    match key {
        "transport/link/tx/batch_size" => (InitSyn, Reading::Value("batch_size")),
        "id" => (InitSyn, Reading::Value("zid")),
        "transport/link/tx/lease" => (OpenSyn, Reading::Value("lease")),
        // The dissector names each half of `sn_res` by its width's word; the frame half is the
        // one the key sets, the request-id half has no key upstream.
        "transport/link/tx/sequence_number_resolution" => {
            (InitSyn, Reading::Value("sn_res_frame_sn"))
        }
        "transport/unicast/lowlatency" => (InitSyn, Reading::Presence("low_latency")),
        "transport/unicast/compression/enabled" => (InitSyn, Reading::Presence("compression")),
        "transport/unicast/qos/enabled" => (InitSyn, Reading::Presence("qos")),
        // R2095 — the FOURTH capability on the `initiator_offer` seam, and the
        // one item 513 named as unmeasured. Its Init form is
        // `extshm::SHM_INIT_EXT_HEADER` = 0x42 (ZBuf `0x40` | id `0x2`), which
        // is the identity `crate::ext_name`'s `Init` table already spells `shm`
        // — so it reads by NAME like its three siblings.
        //
        // ⚠ That was MEASURED here, not assumed, and the assumption it replaced
        // was wrong. R2095 first wrote this row as a read by `(id, encoding)`
        // on the strength of R311y505's sentence that "wz offers a UNIT at the
        // same numeric id (header 0x02)", which is true of
        // `extshm::shm_unit_ext` and NOT of the Init offer this leg reads. The
        // leg reported the frame's actual ext identities and it was `(2, 2)` —
        // ZBuf. Two rows in the same module, one sentence about them.
        "transport/shared_memory/enabled" => (InitSyn, Reading::Presence("shm")),
        // R2179 (open-debt item 220) — the first ARM-VARYING key, and the first
        // one whose effect is a FIELD of the InitSyn rather than an extension
        // on it. `whatami` is packed into the `cbyte`'s low two bits and the
        // dissector already names it (`dissect.rs`, the `T_MID_INIT` arm), so
        // nothing new reads the wire here: what was missing was a sweep shape
        // for a key whose two readings live in two ARMS instead of two files.
        "mode" => (InitSyn, Reading::Value("whatami")),
        // R2204 (open-debt item 220) — the LAST key of the item's `not-yet-read`
        // queue, and it reads like the four capabilities above: a UNIT extension
        // whose PRESENCE is the whole announcement (`ext_name.rs`: `multi_link`
        // 0x4). What made it different was never the reading — it was that an
        // argv-typed `--max-links` overrides the file on the arms this leg used
        // to have, so no arm could attribute the offer to the DOCUMENT.
        //
        // ⚠ The frame carries the CAPABILITY and not the number: `> 1` is
        // provable here and the exact count is not, which is why the fixture
        // pair is 3 against 1 rather than 3 against 2.
        "transport/unicast/max_links" => (InitSyn, Reading::Presence("multi_link")),
        other => panic!("{other} is declared wire-proven and this leg cannot read it"),
    }
}

/// The init parameters of the instrument that answers a node's InitSyn: a node of `whatami`
/// and `zid` under zenoh's policy, at the sizes upstream's default document states (a 32-bit
/// ring, a two-bit request id, a batch of 65535).
fn instrument_init_params(whatami: WhatAmI, zid: &[u8]) -> SessionInitParams {
    let policy = SessionPolicy::of_original(Original::Zenoh);
    SessionInitParams {
        whatami,
        zid: SessionZid::new(zid).expect("a zid of 1 to 16 bytes"),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 65535,
        lease_ms: 10_000,
        keep_alive: KeepAliveConf::default(),
        initial_sn: 0,
        cookie: Vec::new(),
        tx_queue: TxQueueConf::of_snapshot(&policy, &wz_session_core::limits::SessionLimits::BUILD),
        link_rx: LinkRxConf::default(),
        policy,
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: SigningKey::new(vec![0xAB; 32])
            .expect("a key of 32 bytes")
            .into(),
        region: None,
    }
}

/// One `StreamEnvelope` frame: a 2-byte little-endian length and its payload
/// (`stream_link.rs`). `what` names the frame so a short read blames the read
/// that was actually being attempted.
fn read_stream_frame(stream: &mut std::net::TcpStream, source: &str, what: &str) -> Vec<u8> {
    let mut prefix = [0u8; 2];
    stream
        .read_exact(&mut prefix)
        .unwrap_or_else(|e| panic!("no length prefix for {what}: {e}\n{source}"));
    let len = u16::from_le_bytes(prefix) as usize;
    assert!(len > 0, "a zero-length frame is not {what}\n{source}");
    let mut payload = vec![0u8; len];
    stream
        .read_exact(&mut payload)
        .unwrap_or_else(|e| panic!("{what} was short of its own prefix: {e}\n{source}"));
    payload
}

// wz-proves: none -- same registration gap as the leg above.
/// R2079 (open-debt item 502) — EVERY key wz lets deepen is asked of a real
/// zenohd, not three of them.
///
/// ## Why a sweep and not more rows
///
/// R2078 widened the acceptance boundary's exception list to sixteen keys, each
/// verified once by hand, and R2076's leg then re-asked THREE of them. The other
/// thirteen were a claim about zenoh that nothing checked, and the failure
/// direction is the bad one: a key wrongly on the list makes wz accept a typo,
/// while a key wrongly OFF it makes wz refuse a file a real zenohd starts on and
/// the operator hears only "it will not start".
///
/// ⛔ That is not hypothetical — it had already happened. Sweeping the WHOLE
/// surface against zenohd (and not re-reading the list) found `listen/retry`
/// missing: `connect/retry`'s twin, opaque for the same reason, and R2078
/// enumerated the mode-dependent keys carefully while never looking for a second
/// opaque subtree. This leg is what would have caught it.
///
/// ## The values are legal on purpose
///
/// Six probes in the round that built this list came back "refused" and were
/// DEAD — four on `duplicate field` because a fixture restated its own base key,
/// two on a wrong value shape (`autoconnect` takes an ARRAY,
/// `DEFAULT_CONFIG.json5:146-149`). So each row here carries a value upstream
/// documents, the document is MERGED rather than concatenated, and a row that
/// stops meaning what it says shows up as zenohd refusing to start.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn every_key_wz_lets_deepen_is_one_a_real_zenohd_deepens_too() {
    /// (key, a deeper value upstream documents for it)
    ///
    /// `listen/endpoints` takes the ROUTER row deliberately: this node is a
    /// peer, so it binds nothing and the leg cannot collide with a port.
    const LEGAL: &[(&str, &str)] = &[
        ("connect/endpoints", r#"{ router: ["tcp/127.0.0.1:1"] }"#),
        ("connect/exit_on_failure", "{ router: true }"),
        ("connect/retry", "{ period_init_ms: 250 }"),
        ("connect/timeout_ms", "{ router: 1000 }"),
        ("listen/endpoints", "{ router: [] }"),
        ("listen/exit_on_failure", "{ router: true }"),
        ("listen/retry", "{ period_init_ms: 250 }"),
        ("listen/timeout_ms", "{ router: 1000 }"),
        ("metadata", r#"{ name: "strawberry" }"#),
        ("plugins", "{ rest: { zzz_unknown: 1 } }"),
        ("scouting/gossip/autoconnect", "{ router: [] }"),
        (
            "scouting/gossip/autoconnect_strategy",
            r#"{ peer: { to_router: "always" } }"#,
        ),
        ("scouting/gossip/target", r#"{ router: ["router"] }"#),
        ("scouting/multicast/autoconnect", "{ router: [] }"),
        (
            "scouting/multicast/autoconnect_strategy",
            r#"{ peer: { to_router: "always" } }"#,
        ),
        ("scouting/multicast/listen", "{ router: true }"),
        ("timestamping/enabled", "{ router: true }"),
    ];

    // ── EXHAUSTIVE ──────────────────────────────────────────────────────
    // The population is the CONSTANT, so a key added to it without a measured
    // value reds here rather than going unasked.
    let mut named: Vec<&str> = LEGAL.iter().map(|(k, _)| *k).collect();
    named.sort_unstable();
    let mut declared: Vec<&str> = DEEPENABLE_UPSTREAM_KEYS.to_vec();
    declared.sort_unstable();
    assert_eq!(
        named, declared,
        "every key the reader lets deepen needs a value this leg can hand a \
         real zenohd"
    );

    for (key, value) in LEGAL {
        let source = json5_document(&[
            ("mode", "\"peer\""),
            ("scouting/multicast/enabled", "false"),
            (key, value),
        ]);

        // wz first: nothing about the running node can have informed it.
        ZenohNodeConfig::from_json5(&source).unwrap_or_else(|e| {
            panic!("{key}: wz refuses a shape it declares deepenable: {e:?}\n{source}")
        });

        let file = staged_config(&source);
        let (guard, mut capture) = spawn_on_config("zenohd (deepenable)", file.path());
        wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET).unwrap_or_else(
            |e| {
                panic!(
                    "{key}: wz lets this deepen and a real zenohd does not start on \
                     it — an operator's legal file would be refused by wz for the \
                     opposite reason, or accepted by wz and refused by zenohd: \
                     {e}\n{source}"
                )
            },
        );
        drop(guard);
    }
}

// wz-proves: none -- same registration gap as the leg above.
/// R2075 (open-debt item 499) — upstream's MODE-DEPENDENT spelling, on the key
/// where refusing it is fatal rather than merely partial.
///
/// `listen.endpoints` is `ModeDependentValue<Vec<EndPoint>>` upstream
/// (`commons/zenoh-config/src/lib.rs`, read at the pinned checkout), so a file
/// may give it as a `{ router, peer, client }` table and each node takes its own
/// row. wz's reader accepted only the plain list and answered the table with
/// `WrongType` — which is not a missing feature but a node that does not start,
/// on one of the two most ordinary keys a config has.
///
/// The two halves are ONE leg on purpose. A unit test can show wz resolving the
/// table; only a real zenohd can show that the table MEANS what wz now takes it
/// to mean, and it shows it by BINDING — two nodes of different modes, reading
/// the same bytes, landing on different ports. Each mode also asserts the OTHER
/// row was not bound, because "it came up somewhere" is what a reader that
/// flattened the table would also produce.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn a_mode_dependent_endpoint_table_binds_the_same_row_for_zenohd_and_for_wz() {
    /// zenohd's own line for the endpoint it actually BOUND.
    ///
    /// R2230 (open-debt item 579) — was `"Zenoh can be reached at: "`, which
    /// 1.10.0 narrowed to non-loopback locators; see
    /// `common::ZENOHD_LISTENER_LINE`. The replacement is the better witness for
    /// what this leg claims: the prose above says the table is proved "by
    /// BINDING", and `Listener added:` is emitted at the bind, whereas a
    /// reachability advertisement is about locators a node publishes.
    const REACHABLE: &str = LISTENER_UP_MARKER;

    // One reservation and not two `pick`s: the reservation mutex is
    // non-reentrant, and a port the reservation hands out is guaranteed to
    // differ from the one it carries.
    let reservation = PortReservation::pick();
    let peer_port = reservation.next_port();
    let router_port = reservation.port();
    let template = format!(
        r#"{{
  mode: "MODE",
  listen: {{ endpoints: {{ router: ["tcp/127.0.0.1:{router_port}"],
                           peer:   ["tcp/127.0.0.1:{peer_port}"] }} }},
  scouting: {{ multicast: {{ enabled: false }} }},
}}
"#
    );
    drop(reservation);

    for (mode, mine, theirs) in [
        ("router", router_port, peer_port),
        ("peer", peer_port, router_port),
    ] {
        let source = template.replace("MODE", mode);

        // wz reads the file BEFORE zenohd is started, so nothing about the
        // running node can have informed it.
        let ingest = ZenohNodeConfig::from_json5(&source).unwrap_or_else(|e| {
            panic!("{mode}: wz cannot read the table spelling: {e:?}\n{source}")
        });
        assert_eq!(
            ingest.config.listen,
            vec![format!("tcp/127.0.0.1:{mine}")],
            "{mode}: wz resolved the wrong row\n{source}"
        );

        let file = staged_config(&source);
        let (guard, mut capture) = spawn_on_config("zenohd (mode table)", file.path());
        let captured = wait_for_substring(&mut capture, REACHABLE, STARTUP_BUDGET)
            .unwrap_or_else(|e| panic!("{mode}: zenohd never came up: {e}\n{source}"));
        let line = captured
            .lines()
            .find(|l| l.contains(REACHABLE))
            .expect("the marker is in the capture");
        assert!(
            line.contains(&format!("tcp/127.0.0.1:{mine}")),
            "{mode}: zenohd bound something other than its own row: {line}"
        );
        assert!(
            !line.contains(&format!("tcp/127.0.0.1:{theirs}")),
            "{mode}: zenohd bound the other mode's row too, so the table is not \
             a per-mode selection after all: {line}"
        );
        drop(guard);
    }
}

// wz-proves: none -- same registration gap as the leg above.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn a_config_key_zenohd_refuses_is_one_wz_refuses_too() {
    // THE ACCEPTANCE BOUNDARY, and it is the design this round MEASURED rather
    // than chose. The first cut accepted any unknown key and merely reported
    // it; a real zenohd handed the same file refuses to start. Accepting it
    // would be the worse drop-in failure: a typo the operator's OLD node
    // caught would silently run under wz with the setting never applied.
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let source = operator_config_with_a_typo(port);

    let err =
        ZenohNodeConfig::from_json5(&source).expect_err("wz accepted a key stock zenoh refuses");
    assert!(
        format!("{err}").contains("queries_defualt_timeout"),
        "wz refused the file but not for the typo: {err}"
    );

    let file = staged_config(&source);
    drop(reservation);
    let (guard, mut capture) = spawn_on_config("zenohd (typo config)", file.path());
    // zenohd EXITS on a bad config, so the witness is its refusal, not a
    // resolved-config line. Waiting for the refusal text (rather than for the
    // process to die) keeps the leg from passing on any other kind of death.
    let captured = wait_for_substring(&mut capture, "unknown field", STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd did not refuse the typo: {e}\n{source}"));
    assert!(
        captured.contains("queries_defualt_timeout"),
        "zenohd refused for some other reason\n{captured}"
    );

    drop(guard);
}

// wz-proves: none -- same registration gap as the leg above.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn the_upstream_config_surface_zenohd_resolves_is_enumerated_and_accounted_for() {
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let source = census_config(port);
    let file = staged_config(&source);
    drop(reservation);
    let (guard, mut capture) = spawn_on_config("zenohd (surface census)", file.path());
    let captured = wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never printed its resolved config: {e}"));

    // THE DENOMINATOR IS UPSTREAM'S, OBTAINED BY EXECUTION. Not
    // DEFAULT_CONFIG.json5 (which documents a subset and comments most of it
    // out) and not a wz-side list: zenoh serialises its whole `Config` here,
    // so this is the surface a replacement has to face.
    let upstream = resolved_config_of(&captured).leaf_paths();

    // R2963 (open-debt item 843) — the honoured half is `honoured_surface()`,
    // every flat list of honoured surface keys, not `HONOURED_CONFIG_KEYS`
    // alone. R2957 gave the zenoh-c session two keys of its own; with only the
    // node's list here both landed in `unhonoured` and this leg reddened on a
    // surface that had not moved.
    let honoured: Vec<&String> = upstream
        .iter()
        .filter(|p| honoured_surface().any(|key| key == p.as_str()))
        .collect();
    // R2336 (open-debt item 15) — the INERT keys are subtracted here and
    // adjudicated below, not silently skipped. They ARE in this dump; the whole
    // reason they needed a fourth list is that upstream's serializer carries
    // them while upstream's code never reads them, so the daemon can prove they
    // exist and cannot prove they do anything.
    let unhonoured: Vec<&str> = upstream
        .iter()
        .filter(|p| {
            !honoured_surface().any(|key| key == p.as_str())
                && !UPSTREAM_INERT_CONFIG_KEYS.contains(&p.as_str())
        })
        .map(String::as_str)
        .collect();
    // A name upstream does not resolve cannot be parked in the inert list. This
    // is the direction that makes the list an exemption: without it, a later
    // round could quiet any surface check by writing a key here that upstream
    // has never heard of.
    let unresolved: Vec<&&str> = UPSTREAM_INERT_CONFIG_KEYS
        .iter()
        .filter(|k| !upstream.iter().any(|p| p == *k))
        .collect();
    assert!(
        unresolved.is_empty(),
        "an inert key a real zenohd does not resolve at all: {unresolved:?} — \
         it is not upstream surface being exempted, it is a name upstream does \
         not have, and that needs a decision rather than a list entry"
    );

    // Every key wz claims to honour must actually be IN the upstream surface —
    // a honoured key upstream does not have is wz reading a path that no zenoh
    // config will ever carry.
    let missing: Vec<&str> = honoured_surface()
        .filter(|k| !upstream.iter().any(|p| p == k))
        .collect();
    assert!(
        missing.is_empty(),
        "wz honours keys a real zenohd does not resolve: {missing:?}"
    );

    // The SET, not the count. A key added upstream, or one wz starts honouring,
    // reds here and has to be classified in the round that moved it. The
    // expected list lives in the LIBRARY (it is what `from_json5` accepts) and
    // is adjudicated here: wz declares, a running zenohd judges.
    assert_eq!(
        unhonoured, UNHONOURED_UPSTREAM_CONFIG_KEYS,
        "the upstream config surface moved"
    );
    assert_eq!(
        honoured.len() + unhonoured.len() + UPSTREAM_INERT_CONFIG_KEYS.len(),
        upstream.len(),
        "the partition lost a key"
    );

    drop(guard);
}

// wz-proves: none -- same registration gap as the legs above.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd and a wz-ap-demo built \
            with --features zenoh-config"]
fn a_wz_node_configured_only_by_a_stock_zenoh_config_reaches_a_real_zenohd() {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);

    let reservation = PortReservation::pick();
    let port = reservation.port();
    // The ROUTER's file names a listen endpoint; the wz node's file names the
    // same endpoint to connect to. The port exists in no argv and no default:
    // a wz that read the key but not its value cannot pass this by dialling
    // something it already knew.
    let router_source = operator_config(port);
    let router_file = staged_config(&router_source);
    // R311y843 — the wz node's file carries the two HANDSHAKE values as well as
    // the endpoint, both moved away from the demo's own (4096 vs 65535, 3000 vs
    // 10000), plus the compression offer. Until this round the file's endpoint
    // was the only thing that reached the node, so this leg adjudicated the
    // topology half of a drop-in and nothing about the wire; these three now
    // reach the InitSyn/OpenSyn a REAL zenohd reads, and a value zenoh will not
    // open on reds here rather than in an operator's deployment.
    let client_source = format!(
        r#"/// The wz node's own config -- the same file an operator would have
/// handed to a zenoh client.
{{
  mode: "client",
  // R311y849 — `retry` sits beside the endpoints it paces, and like the four
  // multicast leaves below it is named here BECAUSE it must reach nothing in
  // this invocation.
  //
  // R2158 (open-debt item 230) — THE VERDICT IS UNCHANGED AND ITS REASON IS
  // NOT, so the reason is rewritten here rather than left to read as still
  // true. y849 said the precondition is a run mode that owns a connect LIST,
  // and that a client's reconnect supervisor is a different substrate with a
  // different declared parity target, so the flag would reach a binary with no
  // parse for it. Both halves have stopped holding: `parse_connect_retry` is
  // ungated and every build parses the flag, and the supervisor now HONOURS
  // `connect/retry` — pico's constant turned out to be a point in zenoh's
  // parameter space rather than a rival schedule, so the surface is zenoh's and
  // only the DEFAULT is pico's.
  //
  // What survives is the precondition itself, restated as what it always
  // measured: the run must RE-DIAL. This invocation is a one-shot client — it
  // types no `--reconnect` — so it dials once, and a re-dial schedule would
  // pace nothing. That is why the key still reaches nothing here.
  //
  // R2159 (open-debt item 229) — `timeout_ms` and `exit_on_failure` join it in
  // the same block and in the same state: NAMED here because they must reach
  // nothing in this invocation. Their sinks are the two MESH run-modes, which
  // are the wz hosts that own a bind phase and a dial phase together; a
  // one-shot client has neither a listener to survive a refused dial nor a
  // second attempt to bound. The values are upstream's own CLIENT column
  // (`timeout_ms: 0`, `exit_on_failure: true`, `defaults.rs:38-48`), so this
  // stays a file an operator could plausibly have — and it is the column wz
  // already behaves as, which is why the expansion withholding them here is
  // the honest answer rather than a shortfall.
  connect: {{
    endpoints: ["tcp/127.0.0.1:{port}"],
    retry: {{ period_init_ms: 1000, period_max_ms: 4000, period_increase_factor: 2 }},
    timeout_ms: 0,
    exit_on_failure: true,
  }},
  // R2159 (open-debt item 229) — the BIND phase's three, named for the sharpest
  // version of the reason above: this node is a client, and `listen/endpoints`
  // is the one honoured key this leg's role FORBIDS (see the exception below).
  // A node that binds nothing has no bind phase, so all three must reach
  // nothing, and an expansion that emitted a `--listen-*` flag here would be
  // configuring a phase that does not run. Values are upstream's own defaults
  // for every mode (`timeout_ms: 0`, `exit_on_failure: true`, and the shipped
  // 1000/4000/2 schedule).
  listen: {{
    retry: {{ period_init_ms: 1000, period_max_ms: 4000, period_increase_factor: 2 }},
    timeout_ms: 0,
    exit_on_failure: true,
  }},
  // §5.23 `adminspace-core` — `metadata`, served in the `local_data` of the
  // admin space this client hosts: the `adminspace` block below enables one,
  // and a build carrying the single-session host expands the pair to
  // `--config-queryable` and `--metadata`; a build without it withholds both
  // by name. The value is upstream's own example
  // (`DEFAULT_CONFIG.json5` @ `metadata: {{`).
  metadata: {{ name: "strawberry", location: "Penny Lane" }},
  // R311y846 — the four `multicast` leaves are named here BECAUSE they must
  // reach nothing in this invocation, which is the half the unit tests cannot
  // put in front of the binary. Each carries a command-line precondition this
  // node does not meet (the socket three need `--scout` or `--scout-listen`;
  // the answering one needs `--peer` and a feature this lane does not build),
  // so an expansion that emitted any of them would hand a VALID operator config
  // to a binary that exits(2) — the exact failure R311y844 measured and this
  // fixture exists to keep measuring. Values are upstream's own defaults, and
  // `listen: false` matches the `enabled: false` above: a client that dials an
  // endpoint is not on the group in either direction.
  // R2141 (open-debt item 223) — `autoconnect` and `autoconnect_strategy` join
  // the same list, for the same reason and with the same requirement: they must
  // reach NOTHING here. Their precondition is a run mode that both scouts and
  // owns a dial-intent stream, which is `--peer`; this node is a client that
  // dials one endpoint, so an expansion emitting `--scout-autoconnect` would
  // hand a valid operator config to a binary that exits(2) on it.
  //
  // The values are upstream's own CLIENT defaults (`autoconnect: ["router"]`,
  // `autoconnect_strategy: "always"`, `DEFAULT_CONFIG.json5`), so this fixture
  // stays a file an operator could plausibly have.
  scouting: {{
    multicast: {{
      enabled: false,
      address: "224.0.0.224:7446",
      interface: "auto",
      ttl: 1,
      listen: false,
      autoconnect: ["router"],
      autoconnect_strategy: "always",
    }},
    timeout: 2500,
    // R2958 (open-debt item 840) — named because it must reach NOTHING here:
    // only a peer's startup waits for its peers, so a client's expansion
    // withholds it. Upstream's own default (500).
    delay: 500,
  }},
  // R2958 — `scouting/delay`'s partner, withheld from a client for the same
  // reason. Upstream's own default (`true`).
  open: {{ return_conditions: {{ connect_scouted: true }} }},
  transport: {{
    unicast: {{
      max_links: 2,
      // R2758 — the session bound. Named here because this fixture is what a
      // connecting client actually hands wz, and the leg asserts it names every
      // honoured key: a key wz reads but no fixture carries is a key no run
      // exercises. NON-DEFAULT on purpose (upstream's is 1000), so a wz that
      // ignored the document and kept its own default would differ.
      max_sessions: 7,
      // Half upstream's ten seconds, and far above what a dial to the local router takes.
      open_timeout: 5000,
      lowlatency: false,
      qos: {{ enabled: true }},
      compression: {{ enabled: true }},
    }},
    // 9, away from upstream's 1000, per this fixture's own rule.
    multicast: {{ max_sessions: 9, qos: {{ enabled: true }} }},
    shared_memory: {{ enabled: false }},
    // R2627 — the pubkey identity, NAMED rather than excepted, and the contrast
    // with `usrpwd/dictionary_file` (excepted below) is the whole decision. That
    // dictionary is RESPONDER state, so a node that only dials carries none. The
    // pubkey identity is not: zenoh's pubkey is MUTUAL, the INITIATOR sends its
    // own public key on InitSyn and decrypts the responder's challenge with its
    // own private key, so a connecting client genuinely carries one. Excepting it
    // on the dictionary's reason would make this leg's assertion pass while
    // falsifying the sentence it asserts.
    // The values are placeholders and never decoded, which is a property of the
    // binary rather than a hope: `wz-ap-demo` has no auth plane and no
    // `access-extauth-*` feature, so it names these keys and reports them
    // `NoSinkInThisBuild`, and the loader that would parse them does not exist in
    // that build. This file is fed to the DEMO; the zenohd it dials is started on
    // `router_file`, which names no pubkey. Both pairs are named so the file names
    // every honoured key; upstream would take the inline pair first.
    auth: {{
      pubkey: {{
        public_key_pem: "PLACEHOLDER-PUBLIC-PEM",
        private_key_pem: "PLACEHOLDER-PRIVATE-PEM",
        public_key_file: "/etc/wz/pubkey.pem",
        private_key_file: "/etc/wz/pubkey.key",
      }},
      // The usrpwd INITIATOR credential, NAMED for the pubkey identity's reason: it is what a
      // connecting client presents, so a client genuinely carries it (unlike the dictionary,
      // which is responder state). Placeholders, and never presented by this binary: the
      // demo has no auth plane, so it names both keys and reports them `NoSinkInThisBuild`.
      usrpwd: {{
        user: "wz-fixture-user",
        password: "wz-fixture-placeholder",
      }},
    }},
    link: {{
      // R2593 — the per-link-kind socket buffers. A client that dials tcp
      // takes the tcp pair; the tls pair reaches its `--link-config` and waits
      // unused, which is upstream's shape too (the kind's configuration exists
      // whether or not a link of that kind opens).
      tls: {{
        root_ca_certificate: "/etc/wz/ca.pem",
        listen_certificate: "/etc/wz/server.pem",
        listen_private_key: "/etc/wz/server.key",
        // The connecting side of the mutual-authentication pair, each off its default so
        // the demo has something to apply. Nothing here dials tls, so none of it is used.
        enable_mtls: true,
        connect_certificate: "/etc/wz/client.pem",
        connect_private_key: "/etc/wz/client.key",
        verify_name_on_connect: false,
        // Off its `false` default; it reaches each certificate kind's `--link-config` and
        // waits unused, since nothing here dials tls or quic.
        close_link_on_expiration: true,
        so_rcvbuf: 12288,
        so_sndbuf: 24576,
      }},
      tcp: {{ so_rcvbuf: 65536, so_sndbuf: 65536 }},
      // The unixpipe kind's FIFO mode (0o660, decimal as upstream reads it), off its absent
      // default; it reaches `--link-config` and waits unused, as the tls pair does.
      unixpipe: {{ file_access_mask: 432 }},
      protocols: ["tcp", "tls"],
      // R2925 — the queue sizes and the two congestion waits, each off its
      // default so the demo has something to apply.
      tx: {{
        batch_size: 4096,
        lease: 3000,
        // 16 bits against the router's 32: the session settles on the smaller, the file's.
        sequence_number_resolution: "16bit",
        queue: {{
          size: {{
            control: 3, real_time: 3, interactive_high: 3, interactive_low: 3,
            data_high: 3, data: 3, data_low: 3, background: 3,
          }},
          congestion_control: {{
            drop: {{ wait_before_drop: 2000, max_wait_before_drop_fragments: 40000 }},
            block: {{ wait_before_close: 6000000 }},
          }},
          // Off, so each message leaves as a frame of its own: the one put still reaches. The
          // bound is stated too, off upstream's 1 ms, and holds nothing back with batching off.
          batching: {{ enabled: false, time_limit: 5 }},
          // Off upstream's `lazy`: the queue takes its batches when the session is established.
          allocation: {{ mode: "init" }},
        }},
      }},
      // The largest message a session rejoins from fragments, off its 1 GiB
      // default and still far above anything this leg sends; and the read storage
      // each stream link pools, two widest batches where the default is one.
      rx: {{ buffer_size: 131070, max_message_size: 65536 }},
    }},
  }},
  // R311y844 — this file now names EVERY honoured key, which turns this leg
  // into the gate for a class the unit tests are structurally blind to: they
  // check the argv the expansion BUILDS, and the failure mode is an argv the
  // demo REFUSES. Four of the flags exit(2) when a precondition is unmet
  // (`--scout-timeout-ms requires --scout`, `--query-timeout-ms requires
  // --query`, and two that need a cargo feature), and the round's first cut
  // emitted them unconditionally — measured, by running this binary and
  // getting `--scout-timeout-ms requires --scout` and rc=2 out of a VALID
  // stock config. The expansion withholds them now, and this fixture is what
  // notices if it stops.
  //
  // The unhonoured keys stay out on purpose: they are reported, and this leg
  // is about the ones wz claims to apply.
  //
  // The `id` is NOT the router file's (`a1b2c3d4`). A node
  // that dials a zenohd carrying its own zid is refused: zenohd logs the attempt
  // (`io/zenoh-transport/src/unicast/manager.rs` @ `Attempt to establish transport to itself`)
  // and closes the link with `CONNECTION_TO_SELF`, so the demo reports the link
  // lost right after connecting. This leg passed only because the demo decoded the
  // text per byte, which gave the two nodes DIFFERENT wire zids for the SAME
  // text; once the demo read the text as zenoh does, the shared string became a
  // shared identity. It is also not `b1b2c3d4`, the destination the weight below
  // names: a node weighing a link to itself is not what this fixture is about.
  id: "c1d2e3f4",
  namespace: "demo/ns",
  // R2626 — `drop_future_timestamp` joins the EXISTING `timestamping` block for
  // the reason `peer/mode` joined `routing` below: a second block naming the
  // same section would be a document no operator writes. `true` and not the
  // shipped `false`, so the expansion has something to emit.
  timestamping: {{ enabled: true, drop_future_timestamp: true }},
  queries_default_timeout: 11000,
  // R2650 — `low_pass_filter`, named here because a client's file can carry it
  // and this fixture asserts the reader names every honoured key an operator
  // could hand it. The SHAPE is one a real zenohd was measured to start on
  // rather than one copied from upstream's commented example, which no shipping
  // binary has ever parsed -- the trap that made a quoted transport weight panic
  // zenohd 1.10.0.
  low_pass_filter: [
    {{ id: "filter1",
       interfaces: ["lo"],
       link_protocols: ["tcp"],
       flows: ["ingress", "egress"],
       messages: ["put", "delete", "query", "reply"],
       key_exprs: ["demo/**"],
       size_limit: 8192 }},
  ],
  // R2651 — `downsampling`, the second interceptor key with a reader. The shape
  // is one a REAL zenohd was measured to start on, and `freq` is UNQUOTED for
  // the reason a transport weight is: upstream's own commented example writes a
  // weight quoted and a shipping zenohd cannot load that.
  downsampling: [
    {{ id: "ds1",
       interfaces: ["lo"],
       link_protocols: ["tcp"],
       flows: ["ingress", "egress"],
       messages: ["put", "delete", "query", "reply"],
       rules: [ {{ key_expr: "demo/slow", freq: 0.5 }} ] }},
  ],
  // `qos/network`, named here for the reason `low_pass_filter` is: a client's file can
  // carry it and this fixture asserts the reader names every honoured key. The rule is
  // INERT for this leg: it names a key expression nothing here publishes on, so turning
  // the interceptor on cannot change what the leg observes.
  qos: {{
    network: [
      {{ id: "q1",
         messages: ["put"],
         key_exprs: ["inert/qos/**"],
         overwrite: {{ priority: "real_time", congestion_control: "block", express: true }} }},
    ],
  }},
  // R2652 — the five `access_control/*` keys, the last of the seven interceptor
  // keys to get a reader. Named together because they ARE one subtree: upstream
  // compiles `rules` x `subjects` x `policies` into its enforcer in one step and
  // a file naming only some of them configures nothing.
  //
  // ⚠ ENABLED AND INERT, which is deliberate and not a half-measure. `enabled`
  // is `true` because upstream's default is `false`, so a fixture saying `false`
  // would name the key while proving the reader only parsed a boolean. The
  // policy is then written so that turning it on cannot change what this leg
  // observes: `default_permission` is `allow`, and the single rule DENIES a
  // keyexpr this leg never publishes or subscribes to. A fixture that gated the
  // leg's own traffic would make a reader bug and an enforcement bug produce the
  // same red.
  //
  // The subject names four of upstream's five axes. `cert_common_names` is the
  // fifth and it is absent on purpose: wz's rule model has no certificate axis,
  // so a subject carrying it is handled by the permission-asymmetric rule at
  // `acl_config_from_inputs`, and THAT belongs in a unit test that can assert
  // which rules were installed -- not in a leg whose verdict is "the node came
  // up and reached a real zenohd".
  access_control: {{
    enabled: true,
    default_permission: "allow",
    rules: [
      {{ id: "r1",
         key_exprs: ["forbidden/**"],
         messages: ["put", "delete", "query", "reply"],
         flows: ["ingress", "egress"],
         permission: "deny" }},
    ],
    subjects: [
      {{ id: "s1",
         interfaces: ["lo"],
         usernames: ["demo"],
         link_protocols: ["tcp"] }},
    ],
    policies: [
      {{ id: "p1", rules: ["r1"], subjects: ["s1"] }},
    ],
  }},
  // R2065 — `peer/mode` joins the EXISTING `routing` block rather than opening
  // a second one. The first cut added its own `routing: {{ … }}` earlier in the
  // file and this later object silently won, so `interests/timeout` was named
  // and `peer/mode` was not: in JSON5 a duplicate key reads as a MISSING key,
  // and this leg is what caught it.
  //
  // Named for the same reason as the multicast leaves above — it must reach
  // NOTHING here. The expansion emits `--peer-mode` only for `peer-to-peer`,
  // and this says `linkstate`, which is upstream's default and what an absent
  // flag already means; a client dialling one endpoint has no discovery plane
  // to switch.
  // R2633 — `router/linkstate/transport_weights` joins the SAME block, for the
  // reason `peer/mode` did: a second `routing` object would silently win and
  // leave one of them unnamed. The weight is UNQUOTED and the zid lowercase
  // without a leading zero, because this file is loaded by a REAL zenohd —
  // upstream's own commented example writes `weight: "200"`, which that binary
  // refuses in its parser (measured, R2633), and an uppercase or leading-zero
  // zid is refused by name.
  routing: {{
    interests: {{ timeout: 9000 }},
    peer: {{ mode: "linkstate" }},
    router: {{ linkstate: {{ transport_weights: [
      {{ dst_zid: "b1b2c3d4", weight: 200 }},
    ] }} }},
  }},
  adminspace: {{ enabled: true, permissions: {{ read: true, write: false }} }},
  // The aggregates this client's session declares its subscribers and publishers
  // under: one declaration each for everything below `dropin`.
  aggregation: {{ subscribers: ["dropin/**"], publishers: ["dropin/**"] }},
  // The key this client's session counts its payloads under.
  stats: {{ filters: [{{ key: "dropin/**" }}] }},
}}
"#
    );
    // R311y844 — COVERAGE, so the gate above cannot silently narrow: a
    // twenty-fifth honoured key that this fixture does not name would never be
    // put in front of the binary, and the leg would go on passing while the
    // class it now covers reopened.
    let client_ingest = ZenohNodeConfig::from_json5(&client_source)
        .unwrap_or_else(|e| panic!("the drop-in fixture is not readable: {e}\n{client_source}"));
    let mut fixture_names = client_ingest.named.clone();
    // `listen/endpoints` is the ONE honoured key this leg's role forbids, the
    // mirror of the exception the oracle leg makes for `connect/endpoints`: a
    // client that also listens expands to `--listen` instead of `--connect`,
    // which is a different node from the one this leg is about. Named here
    // rather than left as a silent shortfall.
    // R2230 (open-debt items 579 / 582) — `WZ_EXTENSION_HONOURED_KEYS` joins the
    // expected set. The claim this leg makes is about what the EXPANSION can
    // emit, and a honoured extension is emitted exactly like a honoured surface
    // key: `routing/peer/mode` left the surface because upstream retired it, not
    // because wz stopped reading it. Comparing against the surface half alone
    // would have quietly dropped a flag this binary must still accept.
    // R2568 — `transport/auth/usrpwd/dictionary_file` is the SECOND key this
    // leg's role forbids, and it is excepted for the same kind of reason as
    // `listen/endpoints` rather than a new kind. In the usrpwd handshake the
    // client is the INITIATOR and the RESPONDER is what reads the dictionary
    // (wz feeds it to `UsrPwdMethod::responder`), so a node that only dials
    // carries no such store — the mirror of a client that binds nothing.
    // ⚠ Naming a staged file here instead would make this assertion PASS while
    // making the sentence it asserts FALSE, since that sentence is "every
    // honoured key a connecting client can carry". It would also put a path in
    // front of a real zenohd, which reads the dictionary EAGERLY
    // (`tokio::fs::read_to_string` in `from_config`) and refuses to start when
    // it cannot — Layer Z feeds this fixture to one.
    // ⚠ The comment lives HERE, above the statement, because the gate anchors
    // the exception list on the chain itself and admits only whitespace between
    // its links: a comment inside it reds with "could not anchor the fixture's
    // own exception list", which is the gate refusing to carry its own copy.
    // Open-debt 722 carries the redraw: two exceptions now share one reason, so
    // the predicate wants to be a ROLE question and cannot ask one.
    // R2788 — `plugins` is the THIRD, and for that same kind of reason: in wz
    // only `--storage-host` runs a storage manager, so a connecting client's run
    // is told the section was withheld from it rather than handed a flag (see
    // the demo's `plugins` site). A client whose file names a section therefore
    // carries nothing this leg could ask the binary to accept. Item 722's
    // redraw now has three members sharing one reason.
    // Item 751 (step 7d-2) — `gateway/south` is the FOURTH, for the same kind of
    // reason: only a region-hat node (`--peer` or `--router-hat`) places its
    // remotes by a partition, and a connecting client holds no hat, so its run is
    // told the key was withheld from it rather than handed `--gateway-south`.
    // `plugins_loading/enabled` is the FIFTH, beside `plugins` and for its reason: only
    // `--storage-host` runs a plugin plane, so a connecting client looks no plugin up and its
    // run is told the key was withheld. This process's reader is also built with no plugin host,
    // so the one value the file could state and still be read here is the library's `false`.
    // `plugins_loading/search_dirs` is the SIXTH, with them: the list is where that plane's
    // lookup searches, so a connecting client's run is told it was withheld rather than handed
    // `--plugin-search-dirs`.
    let mut every_honoured: Vec<&str> = HONOURED_CONFIG_KEYS
        .iter()
        .chain(WZ_EXTENSION_HONOURED_KEYS)
        .copied()
        .filter(|k| *k != "listen/endpoints")
        .filter(|k| *k != "transport/auth/usrpwd/dictionary_file")
        .filter(|k| *k != "plugins")
        .filter(|k| *k != "gateway/south")
        .filter(|k| *k != "plugins_loading/enabled")
        .filter(|k| *k != "plugins_loading/search_dirs")
        .collect();
    fixture_names.sort_unstable();
    every_honoured.sort_unstable();
    assert_eq!(
        fixture_names, every_honoured,
        "the drop-in fixture must name every honoured key a connecting client \
         can carry, so every flag the expansion can emit is one this binary is \
         asked to accept"
    );

    let client_file = staged_config(&client_source);
    drop(reservation);

    let (router, mut router_capture) =
        spawn_on_config("zenohd (drop-in target)", router_file.path());
    wait_for_substring(&mut router_capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never came up: {e}"));
    // R2091 — and then for the LISTENER, which is a later event. The demo below
    // dials once and exits on a refusal, so gating it on the conf line put a
    // 34 ms hole between "zenohd said something" and "zenohd can be reached",
    // which this machine lost every time. See [`LISTENER_UP_MARKER`].
    wait_for_substring(&mut router_capture, LISTENER_UP_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd printed its config but never bound a listener: {e}"));

    let capture = tempfile::tempfile().expect("tempfile for demo output");
    let out = capture.try_clone().expect("dup demo stdout handle");
    let err = capture.try_clone().expect("dup demo stderr handle");
    let mut command = Command::new(&demo);
    // `--config` and the payload flags ONLY. No `--connect`: if the endpoint
    // were also on the command line this leg would not distinguish a wz that
    // read the file from one that ignored it.
    command
        .arg("--config")
        .arg(client_file.path())
        .arg("--publish")
        .arg("demo/config/dropin")
        .arg("--value")
        .arg("configured-by-the-operators-own-file")
        .env("RUST_LOG", "info")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    let demo_guard = ChildGuard::wrap(
        "wz-ap-demo (--config)",
        command.spawn().expect("spawn wz-ap-demo"),
    );

    let mut demo_capture = capture;
    let seen = wait_for_substring(&mut demo_capture, DEMO_ESTABLISHED, DEMO_BUDGET);
    if let Err(e) = &seen {
        // PANIC, never skip: a build without the feature must fail the lane
        // rather than pass it quietly.
        let so_far = wz_integration_tests::common::read_captured(&mut demo_capture);
        assert!(
            !so_far.contains("--config requires the `zenoh-config` feature"),
            "this lane's wz-ap-demo was built without the feature under test; \
             rebuild with `cargo build -p wz-ap-demo --features zenoh-config`"
        );
        panic!("wz-ap-demo never established a session from the config file alone: {e}\n{so_far}");
    }
    let seen = seen.expect("checked above");
    // The endpoint came out of the file and nowhere else, so the expansion has
    // to name it: this is what separates "the demo connected" from "the demo
    // connected TO WHAT THE FILE SAID".
    assert!(
        seen.contains(&format!("tcp/127.0.0.1:{port}")),
        "the demo's own report does not name the endpoint the file carried\n{seen}"
    );
    // R2081 (open-debt item 208) — the report is THREE lines now, and this leg
    // asserts all three because it is the only place the SHIPPING binary's own
    // words are read. The old single `honoured` line said what the reader took
    // and nothing about what this node does with it; a key with no sink here
    // printed under the same word as one that reached a flag, so an operator
    // asking "did my setting take effect" had to diff it against `argv +=`
    // themselves.
    for line in ["READ ", "APPLIED ", "READ BUT NOT APPLIED "] {
        assert!(
            seen.contains(line),
            "the demo's report is missing its `{line}` line\n{seen}"
        );
    }
    // And the split is a real partition, not a relabelling: each half must be
    // non-empty, read off the lines themselves, because a report that printed
    // the same list twice -- or stopped printing one of them -- would satisfy
    // the check above.
    //
    // R2112 (open-debt items 102 + 210) — this pair USED to name
    // `timestamping/enabled`, and that key moved: it now reaches
    // `--timestamping`, so it is the APPLIED example below rather than the
    // unapplied one here. Both halves are kept, over one key each, because the
    // partition is what this leg measures and a single-sided check would pass on
    // a report that had simply stopped printing one of the lists.
    let applied_line = seen
        .lines()
        .find(|l| l.contains("APPLIED [") && !l.contains("NOT APPLIED"))
        .unwrap_or_else(|| panic!("no APPLIED line in the demo's report\n{seen}"));
    // The key that DOES reach a flag, asserted on the SHIPPING binary's own
    // words. The unit tests read the argv the expansion builds; this reads what
    // the binary printed after being handed the file, which is the only place
    // the two can be seen to agree.
    assert!(
        applied_line.contains("timestamping/enabled"),
        "`timestamping/enabled` reaches `--timestamping` on this build, so the \
         shipping binary must report it applied\n{applied_line}"
    );
    let not_applied_line = seen
        .lines()
        .find(|l| l.contains("READ BUT NOT APPLIED"))
        .expect("checked above");
    // R2145 (unregistered open-debt item 209) — the unapplied half is asserted
    // NON-EMPTY rather than by naming a key, and the naming is what had to go.
    //
    // This pair has now been re-pointed twice at whichever key currently has no
    // sink: R2112 when `timestamping/enabled` gained `--timestamping`, and this
    // round when `scouting/multicast/enabled` gained a withholding of its own.
    // A hardcoded example of "the key with no sink" rots every time the demo
    // learns one, and it rots as a RED that reads like a regression rather than
    // like progress. What this leg is for is the PARTITION -- a report that had
    // stopped printing one of the two lists, or that printed the same list
    // twice -- and a non-empty check on each side refuses both of those without
    // pinning a key that is expected to move.
    assert!(
        not_applied_line.contains('"'),
        "the unapplied half is empty, so the split above proves nothing: a \
         report that stopped printing this list would pass every other check \
         in this leg\n{not_applied_line}"
    );
    // R311y843 — the SHIPPING binary's own account of what the file became.
    // The `argv +=` line is where a dropped key is visibly absent. Asserted here
    // rather than only in the unit test because that test calls the expansion
    // directly, and this is the binary an operator runs, in a process a real
    // zenohd opened a session with.
    for expected in [
        "--batch-size",
        "4096",
        "--lease-ms",
        "3000",
        "--compression",
    ] {
        assert!(
            seen.contains(expected),
            "the demo's expansion report does not carry {expected}, so the \
             file's transport values reached the report and not the argv\n{seen}"
        );
    }

    drop(demo_guard);
    drop(router);
}

/// LEG 13: an element of `connect/endpoints` may be upstream's locators GROUP,
/// `{ strategy, locators: [...] }`, and a node started on such a file dials the
/// locators the group names.
///
/// Upstream types the list `Vec<EndPoints>`, a bare endpoint string OR a group
/// (`commons/zenoh-protocol/src/core/endpoint.rs` @ `pub enum EndPoints {`), so a
/// stock config may spell its only router that way. The file reader used to
/// answer the first object with `WrongType` and refuse the whole document, which
/// no unit test of the reader's own acceptance shows from the operator's side:
/// the node does not START. This leg is that side. As in the drop-in leg above
/// the endpoint exists in no argv and no default (the port is reserved at random
/// per run), so reaching the zenohd means the group's locator was read out of the
/// file.
// wz-proves: none -- same registration gap as the legs above.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd and a wz-ap-demo built \
            with --features zenoh-config"]
fn a_connect_endpoint_group_in_a_stock_zenohd_config_is_dialled() {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);

    let reservation = PortReservation::pick();
    let port = reservation.port();
    let router_file = staged_config(&operator_config(port));
    let group_source = format!(
        r#"{{
  mode: "client",
  connect: {{
    endpoints: [
      {{ strategy: "allOf", locators: ["tcp/127.0.0.1:{port}"] }},
    ],
  }},
}}"#
    );
    let client_file = staged_config(&group_source);
    drop(reservation);

    let (router, mut router_capture) = spawn_on_config("zenohd (group target)", router_file.path());
    wait_for_substring(&mut router_capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never came up: {e}"));
    wait_for_substring(&mut router_capture, LISTENER_UP_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd printed its config but never bound a listener: {e}"));

    let capture = tempfile::tempfile().expect("tempfile for demo output");
    let out = capture.try_clone().expect("dup demo stdout handle");
    let err = capture.try_clone().expect("dup demo stderr handle");
    let mut command = Command::new(&demo);
    // `--config` and the payload flags ONLY, for the reason the drop-in leg
    // gives: an endpoint also on the command line would not tell a wz that read
    // the group from one that ignored the file.
    command
        .arg("--config")
        .arg(client_file.path())
        .arg("--publish")
        .arg("demo/config/group")
        .arg("--value")
        .arg("dialled-from-a-locators-group")
        .env("RUST_LOG", "info")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    let demo_guard = ChildGuard::wrap(
        "wz-ap-demo (--config, locators group)",
        command.spawn().expect("spawn wz-ap-demo"),
    );

    let mut demo_capture = capture;
    let seen = wait_for_substring(&mut demo_capture, DEMO_ESTABLISHED, DEMO_BUDGET);
    if let Err(e) = &seen {
        let so_far = wz_integration_tests::common::read_captured(&mut demo_capture);
        assert!(
            !so_far.contains("--config requires the `zenoh-config` feature"),
            "this lane's wz-ap-demo was built without the feature under test; \
             rebuild with `cargo build -p wz-ap-demo --features zenoh-config`"
        );
        panic!("wz-ap-demo never established a session from a locators group: {e}\n{so_far}");
    }
    let seen = seen.expect("checked above");
    assert!(
        seen.contains(&format!("tcp/127.0.0.1:{port}")),
        "the demo's own report does not name the locator the group carried\n{seen}"
    );

    drop(demo_guard);
    drop(router);
}

/// R311y849 — LEG 5: the schedule the file carried is the schedule the node
/// RUNS.
///
/// The four legs above stop at the boundary: they show that wz reads the same
/// values zenohd does, that every upstream leaf is accounted for, and that a
/// node started from the file alone reaches a real zenohd. None of them shows a
/// honoured value CHANGING what the process does — and `connect/retry` is
/// exactly the key where that gap matters, because a schedule the reader
/// ingests and nothing consumes looks identical, from the config report, to one
/// in force. Measured before the fix: the `--peer` arm accepted
/// `--connect-retry` and dropped it, malformed values included, so the key
/// could have been declared honoured while pacing nothing.
///
/// The witness is the ATTEMPT COUNT in a fixed window, and the control is the
/// same file with the retry block deleted. Two runs of one binary differing in
/// one block: if the count does not move, the file reached nothing, whatever
/// the config report says. Counts rather than inter-arrival gaps, because the
/// gap between two log lines is a scheduler artefact under load while a count
/// over seconds is not.
///
/// No zenohd here, deliberately: the target port has NOTHING on it. A refused
/// dial is the observable, and providing a listener would remove it.
// wz-proves: none -- and for a DIFFERENT reason from the four legs above,
// which is why it is stated rather than pointed at them. Those adjudicate wz
// against a real zenohd and lack only a registered atom name. This leg has no
// foreign adjudicator at all: what it compares is two runs of wz's OWN binary
// differing in one config block, over a port nothing listens on. That is a
// self-differential and a foreign-witness count must not absorb it. Layer A4
// reded on this leg's silence (2026-08-18) rather than on a wrong claim, which
// is the gate working -- an interop corpus test that declares nothing makes the
// proof number quietly optimistic.
#[test]
#[ignore = "binary-dep e2e: needs wz-ap-demo[+zenoh-config,+routing-peer,\
            +router-connect-reconcile]; runs via --ignored"]
// R311y851 — the fn carries `zenohd` because Layer C0's naming obligation is
// about the FILE's family, not about which binaries this one leg happens to
// need. libtest's `--skip` matches the function name, so a leg in a
// zenohd-family file whose name lacks the token is a leg Layer E's default
// sweep RUNS, against whatever binaries that lane built -- and Layer Z, which
// owns this file and expects five, would still be the lane that meant to run
// it. Hosted C0 has been red on this since the leg landed.
fn the_retry_schedule_a_stock_zenohd_config_carries_is_the_one_the_node_runs() {
    let demo = wz_ap_demo_binary();
    // A demo predating this round has no peer-arm parse for the schedule at
    // all, so a stale one reproduces the exact failure this leg detects.
    assert_demo_binary_newer_than_sources(&demo);

    // Both runs dial THIS, and nothing ever listens on it.
    let dead = PortReservation::pick();
    let dead_port = dead.port();
    drop(dead);

    // `period_max_ms` equals `period_init_ms` and the factor is 1, so the
    // schedule is a flat 300ms and the growth arithmetic cannot muddy the
    // comparison.
    let tight = attempts_in_window(
        &demo,
        &format!(
            r#"{{
  mode: "peer",
  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
  connect: {{
    endpoints: ["tcp/127.0.0.1:{dead_port}"],
    retry: {{ period_init_ms: 300, period_max_ms: 300, period_increase_factor: 1 }},
  }},
  scouting: {{ multicast: {{ enabled: false }} }},
}}
"#
        ),
    );

    // THE CONTROL — the same file, one block removed. Its cadence is zenoh's
    // own default (1s, then 2s, then 4s), which is what wz ran for every
    // invocation before this round.
    let default_paced = attempts_in_window(
        &demo,
        &format!(
            r#"{{
  mode: "peer",
  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
  connect: {{ endpoints: ["tcp/127.0.0.1:{dead_port}"] }},
  scouting: {{ multicast: {{ enabled: false }} }},
}}
"#
        ),
    );

    // Vacuity guard: a run that never dialled at all would satisfy any
    // "fewer than" comparison. Both arms must have actually tried.
    assert!(
        default_paced >= 2,
        "the control never re-dialled ({default_paced} attempt(s)); the leg is \
         measuring a node that did not run, not a schedule"
    );
    // The bound is deliberately loose. Over a 6s window a flat 300ms schedule
    // is ~20 attempts and zenoh's default is 3, so a 3x margin separates them
    // by more than any plausible scheduling jitter while asserting nothing
    // about a number this test does not own.
    assert!(
        tight >= default_paced * 3,
        "the file's 300ms schedule produced {tight} attempt(s) against the \
         control's {default_paced}: the config reached the report and not the \
         re-dial loop"
    );
}

/// Start `wz-ap-demo --config <file>` — the DROP-IN invocation, with no role
/// and no schedule typed — and count the dial attempts it logs in a fixed
/// window.
///
/// The argv is the point. Everything this leg varies arrives through the file,
/// which is what an operator replacing a zenoh node actually has.
fn attempts_in_window(demo: &std::path::Path, source: &str) -> usize {
    const WINDOW: Duration = Duration::from_secs(6);
    // R311y851 — a node has to have STARTED before its cadence exists. Startup
    // on a loaded CI runner is seconds, and a window timed from `spawn` spends
    // them: the control arm came back with ONE attempt on hosted (2026-08-18)
    // against three on the dev box, and the leg's own vacuity guard called that
    // "a node that did not run" — which was exactly right and named the wrong
    // subject. Generous, because this bound is not what the leg measures; it
    // only has to be longer than any plausible start.
    const STARTUP: Duration = Duration::from_secs(30);
    const POLL: Duration = Duration::from_millis(50);
    const FAILED_DIAL: &str = "FAILED (peer";

    let file = staged_config(source);
    let capture = tempfile::tempfile().expect("tempfile for demo output");
    let out = capture.try_clone().expect("dup demo stdout handle");
    let err = capture.try_clone().expect("dup demo stderr handle");
    let mut command = Command::new(demo);
    command
        .arg("--config")
        .arg(file.path())
        .env("RUST_LOG", "info")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    let guard = ChildGuard::wrap(
        "wz-ap-demo (--config, re-dial cadence)",
        command.spawn().expect("spawn wz-ap-demo"),
    );

    // The window opens on the FIRST dial, so both arms are measured over the
    // same six seconds OF CADENCE rather than over six seconds that begin with
    // however long this host took to link and boot a binary.
    // `read_captured` reads by `pread`, so polling it does not move the offset
    // the child is appending at — the same property the shared-offset test in
    // `common` pins.
    let mut capture = capture;

    // R311y851 — THE THIRD FEATURE GUARD, and it is the one this leg was
    // missing. The demo prints its own feature set at startup, so the build is
    // readable rather than assumed.
    //
    // Measured on 2026-08-18, at this lane's exact feature set: the peer arm
    // dials each configured address ONCE and never again, whatever schedule the
    // file carries, because the loop that re-dials a desired peer lives behind
    // `router-connect-reconcile` (`accept_loop.rs:1645-1659` — with neither that
    // feature nor `transport-multilink` the policy is discarded, and
    // `transport-multilink` alone paces link RE-ADDS rather than a peer that
    // never connected). The admin config still renders zenoh's 1s/4s/2.0, so the
    // node reports a cadence it does not run. Without this guard the leg reads
    // that as one attempt and the vacuity assertion blames "a node that did not
    // run", which is the right complaint about the wrong subject and cost a
    // hosted red to attribute.
    let deadline = std::time::Instant::now() + STARTUP;
    loop {
        let logged = wz_integration_tests::common::read_captured(&mut capture);
        if let Some(line) = logged.lines().find(|l| l.contains("BUILD FEATURES")) {
            assert!(
                line.contains("router-connect-reconcile"),
                "this lane's wz-ap-demo cannot RE-dial at all -- the peer arm's \
                 re-dial loop is behind `router-connect-reconcile` and this build \
                 has: {line}\nRebuild with that feature; a cadence cannot be \
                 measured on a node that dials once."
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the demo printed no BUILD FEATURES line in {}s",
            STARTUP.as_secs()
        );
        std::thread::sleep(POLL);
    }

    let deadline = std::time::Instant::now() + STARTUP;
    let mut waited = Duration::ZERO;
    loop {
        if wz_integration_tests::common::read_captured(&mut capture).contains(FAILED_DIAL) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no dial attempt in {}s; the node never reached its connect list, \
             so there is no cadence here to measure",
            STARTUP.as_secs()
        );
        std::thread::sleep(POLL);
        waited += POLL;
    }
    // Recorded rather than discarded: if this is ever large it is the fact that
    // explains a surprising count, and a number nobody printed cannot do that.
    eprintln!("first dial after ~{}ms of startup", waited.as_millis());

    std::thread::sleep(WINDOW);
    drop(guard);

    let logged = wz_integration_tests::common::read_captured(&mut capture);
    // PANIC rather than return 0: a build without either feature would
    // otherwise read as "this schedule never re-dialled", which is the same
    // number a broken schedule produces.
    assert!(
        !logged.contains("--config requires the `zenoh-config` feature"),
        "this lane's wz-ap-demo was built without the feature under test; \
         rebuild with `cargo build -p wz-ap-demo --features zenoh-config`"
    );
    assert!(
        !logged.contains("--peer requires the `routing-peer` feature"),
        "this lane's wz-ap-demo cannot run the peer arm; rebuild with \
         `cargo build -p wz-ap-demo --features routing-peer`"
    );
    logged.matches(FAILED_DIAL).count()
}

// wz-proves: none -- same registration gap as the legs above.
/// R2091b (open-debt item 511) — LEG 11: THE ENDPOINT A NODE BINDS WHEN ITS
/// DOCUMENT NAMES NONE, adjudicated by the implementation that would bind it.
///
/// wz's `--config` expansion materialises [`default_listen_endpoint`] for a
/// document that names no `listen/endpoints`, which is what makes a stock
/// `{ mode: "router", connect: [..] }` come up as a ROUTER instead of as a
/// client. That constant is an UPSTREAM fact, and a constant quoted out of a
/// checkout is a fact about a file somebody read once; a running zenohd
/// resolving the same document is the fact itself.
///
/// ## Why the RESOLVED CONFIG and not the listener
///
/// A router's default is port 7447 — a real, fixed port. A leg that proved this
/// by reading the listener line would bind it, and would then fail on
/// any machine where something else already had it: an upstream-agreement claim
/// turned into a port-availability claim, which is the class this very file paid
/// for one round ago. zenohd renders the WHOLE mode table into its
/// `Initial conf:` line whatever mode it is in (measured, both ways), so the
/// answer is there without a socket.
///
/// ## The client row is an ABSENCE, and it is the sharp one
///
/// Upstream's table has `router` and `peer` entries and no `client` entry, and
/// that absence is the instruction: a zenoh client never listens. wz encodes it
/// as `None`, and the pairing is asserted in both directions here — a table that
/// grew a `client` row, or a wz that started returning an address for one, is
/// the same divergence seen from either end.
///
/// R2095 — the name carries `zenohd` because this FILE's basename declares that
/// family and Layer C0's skip-token obligation matches on the FUNCTION name.
/// R2092 landed it as `the_endpoint_a_node_binds_when_its_document_names_none_is_upstreams_own`,
/// which reads well and is invisible to `--skip zenohd`: Layer E's default sweep
/// would RUN a leg that needs a zenohd it does not build. Paid here rather than
/// carried, because it is the same file this round rewrites and it is what stops
/// Layer C0 from reaching any gate behind it.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn zenohd_and_wz_agree_on_the_endpoint_a_node_binds_when_its_document_names_none() {
    // Names NO listen key at all, which is the whole precondition: a document
    // that named one — an empty list included — would suppress the default on
    // both sides, and this leg would be measuring nothing.
    let source = String::from(
        r#"{ mode: "peer",
             connect: { endpoints: ["tcp/127.0.0.1:1"] },
             scouting: { multicast: { enabled: false } } }"#,
    );
    let ingest = ZenohNodeConfig::from_json5(&source)
        .unwrap_or_else(|e| panic!("wz cannot read the fixture: {e}\n{source}"));
    assert!(
        !ingest.named.contains(&"listen/endpoints"),
        "the fixture names the key, so nothing here reaches a default: {:?}",
        ingest.named
    );

    let file = staged_config(&source);
    let (guard, mut capture) = spawn_on_config("zenohd (no listen key)", file.path());
    let captured = wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never printed its resolved config: {e}\n{source}"));
    let resolved = resolved_config_of(&captured);

    // `Json5Value::Object` is an ordered Vec of pairs, not a map — the reader
    // keeps document order on purpose — so a field is a search.
    fn field<'a>(fields: &'a [(String, Json5Value)], name: &str) -> Option<&'a Json5Value> {
        fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }

    let Json5Value::Object(root) = &resolved else {
        panic!("zenohd's resolved config is not an object");
    };
    let Some(Json5Value::Object(listen)) = field(root, "listen") else {
        panic!("zenohd's resolved config carries no `listen` object\n{captured}");
    };
    let Some(Json5Value::Object(table)) = field(listen, "endpoints") else {
        panic!(
            "zenohd resolved `listen.endpoints` to something other than the mode \
             table this leg reads: {:?}",
            field(listen, "endpoints")
        );
    };

    for (mode, row) in [(WhatAmI::Router, "router"), (WhatAmI::Peer, "peer")] {
        let Some(Json5Value::Array(items)) = field(table, row) else {
            panic!("upstream's default table has no `{row}` row: {table:?}");
        };
        let Some(Json5Value::String(upstream)) = items.first() else {
            panic!("upstream's `{row}` default is not an endpoint string: {items:?}");
        };
        assert_eq!(
            default_listen_endpoint(mode).map(String::from),
            Some(upstream.clone()),
            "wz binds a different address than a stock {row} does when the \
             document names none"
        );
    }

    // The absence, both ways.
    assert!(
        field(table, "client").is_none(),
        "upstream's default table grew a `client` row, so \"a zenoh client never \
         listens\" is no longer what its absence says: {table:?}"
    );
    assert_eq!(
        default_listen_endpoint(WhatAmI::Client),
        None,
        "wz would bind an address for a client that upstream never gives one"
    );

    drop(guard);
}

/// Upstream's own statement of what an omitted key resolves to, installed
/// beside the binary it was built from (`scripts/build-zenohd.sh`).
///
/// R2109 (open-debt item 514) — DERIVED from the zenohd path rather than read
/// off a machine-local checkout path, for the reason the register's own
/// pointers keep going stale: a path written down once is a fact about the
/// machine that wrote it. The document travels with the oracle provisioning, so
/// a tree that has a zenohd built from SOURCE has it and one that took the
/// crates.io path has neither -- the same split the storage-manager cdylib and
/// the example oracles already have (the published crates carry no copy of it;
/// it lives at the repo root).
fn upstream_default_config_document() -> String {
    let zenohd = zenohd_binary();
    let path = zenohd
        .parent()
        .unwrap_or_else(|| panic!("zenohd at {} has no parent dir", zenohd.display()))
        .join("DEFAULT_CONFIG.json5");
    // PANIC, never a fallback: an expectation that reverts to a constant when
    // its oracle is missing is not an expectation, it IS the constant. A run
    // that cannot reach upstream's document has to say so.
    std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "upstream's DEFAULT_CONFIG.json5 is not at {} ({e}); it is installed \
             beside zenohd by `scripts/build-zenohd.sh` from a SOURCE tree -- \
             re-provision it, or point ZENOHD_SRC at a zenoh \
             checkout that names the pin",
            path.display()
        )
    })
}

/// The role a TOP-LEVEL `mode` names in an upstream document, or `None` when
/// the document states none.
///
/// Parsed, never matched. `DEFAULT_CONFIG.json5` carries four uncommented
/// `mode:` keys -- the top-level one plus `routing.peer.mode` and two
/// `shm`/`tls` `mode: "lazy"` -- and zenohd's own resolved config carries
/// three, so a pattern over either text answers a different question than this
/// does. R2083 paid for exactly that shape once, counting quoted words inside a
/// comment as keys.
fn top_level_mode_of(document: &str) -> Option<WhatAmI> {
    let Json5Value::Object(root) = json5::parse(document)
        .unwrap_or_else(|e| panic!("wz cannot read upstream's own reference document: {e}"))
    else {
        panic!("upstream's reference document is not an object");
    };
    let (_, value) = root.iter().find(|(k, _)| k == "mode")?;
    let Json5Value::String(name) = value else {
        panic!("upstream's top-level `mode` is not a string: {value:?}");
    };
    Some(
        [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
            .into_iter()
            .find(|w| w.to_str() == name)
            .unwrap_or_else(|| panic!("upstream's top-level `mode` is {name:?}")),
    )
}

// wz-proves: none -- same registration gap as the legs above.
/// R2109 (open-debt item 514) — LEG 12: WHAT A DOCUMENT THAT NAMES NO `mode`
/// MEANS, asked of BOTH upstream readers that read it.
///
/// The other eleven legs here grade a value the operator WROTE. This one grades
/// a SILENCE, and `mode` is the only key whose silence upstream resolves two
/// different ways:
///
/// * the zenoh LIBRARY resolves an absent `mode` through `zenoh-config`'s
///   `defaults::mode`, which `DEFAULT_CONFIG.json5` states as the uncommented
///   `mode: "peer"` near the top of the file. That document is the oracle for
///   this half, DERIVED here rather than transcribed;
/// * `zenohd` overwrites the absence with `WhatAmI::Router` before it builds a
///   runtime. That half is measured by handing a real zenohd the SAME bytes and
///   reading the mode out of its own resolved config -- LEG 11's argument, for
///   LEG 11's reason: a constant quoted out of a checkout is a fact about a
///   file somebody read once.
///
/// wz reads the silence both ways too, each at its own entry point: the
/// library reading (`ZenohNodeConfig::from_json5`, what a library session
/// opens with) takes the library's peer, and `wz-ap-demo --config`, wz's
/// zenohd counterpart, takes the daemon's router. This leg pins each against
/// its upstream reader and that the shipping binary says both out loud.
///
/// ## Why the whole chain is ONE leg
///
/// Assertions that could be separate tests, and splitting them would dissolve
/// the claim: "wz's library reads it as peer" is true of a wz that hardcoded
/// peer, "upstream says peer" is true of a document nobody consulted, "a real
/// zenohd says router" is true of a divergence wz does not follow, and "the
/// report has a line" is true of a line that names the wrong roles. The
/// finding is the CONJUNCTION, and one fixture string handed to every reader is
/// what makes it one.
///
/// The name carries `zenohd` because Layer C0's skip-token obligation matches
/// on the FUNCTION name and Layer E's default sweep provisions no router.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd + its DEFAULT_CONFIG.json5 (scripts/build-zenohd.sh)"]
fn zenohd_and_the_config_form_read_an_unstated_mode_as_router_where_the_library_reads_peer() {
    // (1) THE UPSTREAM DERIVATION. There is no literal `peer` on this side of
    // the comparison: a document stating no top-level `mode` FAILS here rather
    // than yielding one, which is what stops this leg from grading a constant
    // against itself.
    let reference = upstream_default_config_document();
    let library_default = top_level_mode_of(&reference).unwrap_or_else(|| {
        panic!(
            "upstream's DEFAULT_CONFIG.json5 states no top-level `mode`, so this \
             leg has no derived expectation to grade wz against"
        )
    });
    assert_eq!(
        LIBRARY_DEFAULT_MODE,
        library_default,
        "wz reads a document's silence about `mode` as `{}` while upstream's own \
         reference document gives an unset `mode` as `{}`",
        LIBRARY_DEFAULT_MODE.to_str(),
        library_default.to_str()
    );

    // (2) WZ'S LIBRARY READING, on a document that names no `mode` at all. The
    // endpoint is there so the file describes a deployable node rather than an
    // empty object; nothing in it speaks to the run-mode.
    let source = String::from(
        r#"{ listen: { endpoints: ["tcp/127.0.0.1:0"] },
             scouting: { multicast: { enabled: false } } }"#,
    );
    let ingest = ZenohNodeConfig::from_json5(&source)
        .unwrap_or_else(|e| panic!("wz cannot read the fixture: {e}\n{source}"));
    assert!(
        !ingest.named.contains(&"mode"),
        "the fixture names the key, so there is no silence here to grade: {:?}",
        ingest.named
    );
    assert_eq!(
        ingest.config.mode, library_default,
        "wz came up in a run-mode upstream's own document does not give an unset \
         `mode`"
    );
    let unstated = ingest
        .mode_left_unstated()
        .expect("a document that names no `mode` left it unstated");
    assert_eq!(unstated.read_as, library_default);

    // (3) THE DAEMON, on the SAME bytes. Read out of zenohd's resolved config
    // rather than off its wire role, for LEG 11's reason: a router's default is
    // port 7447, and proving the role by connecting would turn an
    // upstream-agreement claim into a port-availability one.
    let file = staged_config(&source);
    let (guard, mut capture) = spawn_on_config("zenohd (no mode key)", file.path());
    let captured = wait_for_substring(&mut capture, RESOLVED_CONF_MARKER, STARTUP_BUDGET)
        .unwrap_or_else(|e| panic!("zenohd never printed its resolved config: {e}\n{source}"));
    let resolved = resolved_config_of(&captured);
    let Json5Value::Object(root) = &resolved else {
        panic!("zenohd's resolved config is not an object");
    };
    let (_, daemon_value) = root
        .iter()
        .find(|(k, _)| k == "mode")
        .unwrap_or_else(|| panic!("zenohd resolved no top-level `mode` at all\n{captured}"));
    let Json5Value::String(daemon_mode) = daemon_value else {
        panic!("zenohd resolved `mode` to something that is not a role: {daemon_value:?}");
    };
    let daemon_mode = daemon_mode.clone();
    drop(guard);
    assert_eq!(
        daemon_mode.as_str(),
        DAEMON_DEFAULT_MODE.to_str(),
        "a real zenohd resolved this mode-less document to a role other than the \
         one `DAEMON_DEFAULT_MODE` tells operators it takes"
    );
    // THE DIVERGENCE ITSELF, asserted rather than assumed. Were upstream ever to
    // make the two readings agree, every line this round added would be telling
    // operators about a difference that no longer exists -- and BOTH assertions
    // above would still pass.
    assert_ne!(
        daemon_mode.as_str(),
        library_default.to_str(),
        "the daemon and the library now read a silent `mode` the same way, so \
         item 514's divergence is gone and the report should stop claiming it"
    );
    let daemon_role = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .find(|w| w.to_str() == daemon_mode)
        .unwrap_or_else(|| panic!("zenohd resolved `mode` to {daemon_mode:?}"));

    // (3b) WZ'S DAEMON READING, on the SAME bytes, against the zenohd above.
    let as_daemon = ZenohNodeConfig::from_json5_read_as(&source, ConfigReading::Daemon)
        .unwrap_or_else(|e| panic!("wz cannot read the fixture as zenohd does: {e}\n{source}"));
    assert_eq!(
        as_daemon.config.mode, daemon_role,
        "wz's daemon reading came up in a run-mode a real zenohd does not give \
         the same mode-less document"
    );
    assert_eq!(
        as_daemon
            .mode_left_unstated()
            .expect("the fixture names no `mode`")
            .read_as,
        daemon_role
    );

    // (4) AND THE SHIPPING BINARY SAYS SO. The verdict above lives in a library
    // this leg links; what an operator gets is what `main` prints, and the two
    // are only the same while something reads them together.
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);
    let demo_capture = tempfile::tempfile().expect("tempfile for demo output");
    let out = demo_capture.try_clone().expect("dup demo stdout handle");
    let err = demo_capture.try_clone().expect("dup demo stderr handle");
    let mut command = Command::new(&demo);
    command
        .arg("--config")
        .arg(file.path())
        .env("RUST_LOG", "info")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    // Spawned and dropped, never waited on: this node binds and stays up, so a
    // witness that waited for it to exit would hang. The whole config report is
    // written BEFORE any run-mode dispatch, which is what makes reading it here
    // safe whatever this build can or cannot run.
    let demo_guard = ChildGuard::wrap(
        "wz-ap-demo (--config, unstated mode)",
        command.spawn().expect("spawn wz-ap-demo"),
    );
    let mut demo_capture = demo_capture;
    let seen = wait_for_substring(&mut demo_capture, "MODE UNSTATED", DEMO_BUDGET);
    if let Err(e) = &seen {
        let so_far = wz_integration_tests::common::read_captured(&mut demo_capture);
        // PANIC, never skip: a build without the feature must fail the lane
        // rather than pass it quietly.
        assert!(
            !so_far.contains("--config requires the `zenoh-config` feature"),
            "this lane's wz-ap-demo was built without the feature under test; \
             rebuild with `cargo build -p wz-ap-demo --features zenoh-config`"
        );
        panic!("the demo's report never named the mode it was not given: {e}\n{so_far}");
    }
    let seen = seen.expect("checked above");
    drop(demo_guard);
    let line = seen
        .lines()
        .find(|l| l.contains("MODE UNSTATED"))
        .expect("checked above");
    // BOTH roles on the one line. Naming only this node's would repeat the
    // `argv +=` line; the fact an operator moving the file to a library session
    // needs is the OTHER reading.
    for role in [library_default.to_str(), daemon_mode.as_str()] {
        assert!(
            line.contains(role),
            "the operator's line does not name `{role}`\n{line}"
        );
    }
    // And the run-mode it actually selected is the one the real zenohd above
    // took, so the line, the argv and the daemon cannot disagree.
    let expected_flag = match daemon_role {
        WhatAmI::Router => "--router-hat",
        WhatAmI::Peer => "--peer",
        WhatAmI::Client => "--connect",
    };
    assert!(
        seen.contains(&format!("argv += [\"{expected_flag}\"")),
        "the expansion selected a run-mode other than the one its own report \
         names\n{seen}"
    );
}
