// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz-ap-demo — demo orchestration entry point + helper sub-fns.
//
// R287 — extracted from `main.rs` as Phase 3 of the R281 module
// decomposition carry. `run_demo` is the orchestration entry point
// the binary's `fn main` invokes after argv parsing; this module
// decomposes the original 683-line body into a thin assembly +
// six private sub-fns (R230 §5.P inventory pattern):
//
//   * `establish_link` — link setup; both roles delegate to the
//     library session-open seam (Acceptor -> accept_endpoint,
//     Initiator -> dial_endpoint).
//   * `link_pipeline::wire_tcp_stream` (R311ev) — stream split +
//     writer task spawn + `TcpReadDriver` / `TcpWriteDriver`
//     construction, consumed from the library (was the demo-local
//     `wire_link_pipeline` before R311ev lifted it into wz-runtime-tokio).
//   * `install_observer_callbacks` — remote-* registry + reply
//     registry installs that run before drive_session starts.
//   * `install_session_handles` — local subscriber / queryable /
//     liveliness-subscriber RAII handle registration (Session
//     declare_* API).
//   * `activate_role` — FSM role-start event dispatch
//     (`InboundStart` vs `OutboundStart` + `LinkOpened`).
//   * `spawn_background_tasks` — query / publisher / liveliness-get
//     task spawn (R311ot: declares + the LivelinessToken are emitted
//     synchronously pre-drive in `run_demo`, not via a background task
//     + oneshot).
//
// Behaviour is identical to the pre-R287 inlined version. The
// teardown sequence after drive_session ends (sweep abort ->
// tasks join -> LivelinessToken drop -> Close emit -> actions
// drop -> writer drain) was retained inline in R287 because the
// R284 ordering invariant was load-bearing and only doc-enforced.
// R292 lifts the entire seven-step sequence into the sibling
// `teardown` module as a typestate sequence wrapper
// (TeardownInitial -> TasksJoined -> TokenDropped -> CloseEmitted
// -> ActionsDropped -> WriterDrained); the canonical chain is
// the only path from drive_session exit to a returned
// `WriterDrained`, so a hypothetical reorder is now rejected at
// compile time instead of at e2e time
// (`wz_liveliness_subscriber_round_trip_against_wz_acceptor`).

use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

// R311at — JoinHandle types migrate from raw `tokio::task::JoinHandle`
// to wz's [`TokioJoinHandle`], the trait-wrapped form returned by
// `<TokioRuntime as Runtime>::spawn`. The wrapper exposes the same
// `.abort()` + Future shape but yields `Result<T, RuntimeError>` on
// `.await` (instead of `Result<T, tokio::task::JoinError>`), keeping
// the ap-demo binary boundary on the trait surface that
// `wz-runtime-coop` / `wz-runtime-embassy` will eventually populate
// — the reference binary therefore models the per-profile swap shape
// that downstream consumers inherit. R311at also replaces every
// `tokio::spawn(fut)` call with `TokioRuntime.spawn(fut)`; the
// concrete TokioRuntime instance is a unit struct so each call site
// pays zero runtime cost. teardown.rs migrates the same field types
// in lockstep so the typestate handoff stays type-uniform.
//
// R2366 carries that one step further: a call site no longer names
// "the wz runtime", it names WHICH ONE — `PartitionedRuntime::NET`,
// `::APPLICATION` and so on, the drop-in with the same `Runtime`
// impl and the same `TokioJoinHandle` return. `TokioRuntime` is the
// AMBIENT binding, so a node built on it hands every subsystem the
// one worker pool and `WZ_RUNTIME` tunes runtimes nothing runs on.
// This binary is where wz's own node is assembled, so it is where
// the partition either reaches production or does not.
use wz::runtime_core::Runtime;
use wz::runtime_core::TimeSource;
#[cfg(feature = "advanced")]
use wz::runtime_tokio::advanced_subscriber::{
    AdvancedSubscriber, AdvancedSubscriberOptions, HistoryConfig, RecoveryConfig,
};
use wz::runtime_tokio::declare::{LivelinessSample, LivelinessSampleKind};
use wz::runtime_tokio::observer::ApplicationLayerObserver;
use wz::runtime_tokio::reconnect::{
    reconnect_endpoint, ReconnectDriveOutcome, ReconnectPolicy, ReconnectTeardown,
    ReconnectingSession,
};
use wz::runtime_tokio::runtime_impl::TokioJoinHandle;
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::runtime_pool::PartitionedRuntime;
use wz::runtime_tokio::session::{
    LivelinessOptions, LivelinessSubscriber, LivelinessSubscriberOptions, LivelinessToken,
    MatchingListener, PublishOptions, Publisher, Querier, QueryOptions, Queryable,
    QueryableOptions, SubscribeOptions, Subscriber, TokioSession,
};
use wz::runtime_tokio::session_glue::{
    drive_session_until_terminal, IterationEvent, QueryTarget, SessionInitParams,
    SessionLinkActions, SessionTimeouts,
};
use wz::runtime_tokio::session_open::{
    accept_and_open_session_with_offer, accept_endpoint, dial_endpoint,
    initiate_and_open_session_with_staging, offer_for_connect, open_within, AcceptConfig,
    DialConfig, DialedLink, OpenError, OpenedSession, OpenedSessionParts, SessionOffer,
    DEFAULT_OPEN_TICK_MS,
};

// R2592 — the node's per-link-kind socket configuration, carried in
// `TransportTuning` and threaded into every dial and accept config built here.
use wz::runtime_tokio::link_socket::LinkDefaults;
// R2099 (open-debt item 512) — the multi-bind helper's own two names, on the
// same gate the helper carries: a build with neither binding run-mode compiles
// no `bind_all_endpoints`, and an ungated import would then be unused.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
use wz::runtime_tokio::session_open::{bind_endpoint_with_config, BoundListener};
// R2159 (open-debt item 229) — the startup-phase substrate, on the gate its
// consumer set has: the two MESH run-modes are the wz hosts that own a bind
// phase and a dial phase, and `PeerOpts` / `RouterHatOpts` ride the same gate.
// The demo's rule is cfg on the set of consumers, not on the feature that
// happens to be nearest. The one-shot client's connect phase is in
// that set, and the client is in every build, so what it uses is ungated;
// `PhaseArm` and `drive_phase` are still read by the mesh arms alone (R2948
// moved the client onto `drive_connect_phase`).
use wz::runtime_tokio::retry_period::RetryPolicy;
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
use wz::runtime_tokio::startup_phase::drive_phase;
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
use wz::runtime_tokio::startup_phase::PhaseArm;
use wz::runtime_tokio::startup_phase::{
    drive_connect_phase, endpoint_schedule, PhaseBudget, PhasePolicy,
};
use wz::runtime_tokio::sync::Mutex;

use crate::args::{
    demo_session_init_params, DeclareEmitSpec, LivelinessGetSpec, PublisherSpec, QueryEmitSpec,
    QueryRoleSpec, QueryableReply, QueryableSpec, RemoteLogSpec, ReplyConsumerSpec, Role,
    TransportTuning,
};
use crate::shutdown::shutdown_signal;
use crate::tasks::{liveliness_get_task, publisher_task, query_task, QueryAnswerLog};
use crate::teardown;

/// Fail a run whose node clock was refused: the bound `UHLC_MAX_DELTA_MS` states is one the clock
/// does not honour, so the node holds no clock where it was to have one. The error is the clock's
/// own reason, naming the variable and the value, which `main` prints before it exits; upstream's
/// node does not start on such a value either. Each run mode asks this once its clock is built.
fn refuse_a_refused_clock(hlc: &wz::runtime_tokio::node_clock::NodeHlc) -> io::Result<()> {
    match hlc.clock_refused() {
        None => Ok(()),
        Some(refused) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            refused.to_string(),
        )),
    }
}

/// RAII keepers for the local Session-level declarations
/// ([`Subscriber`], [`LivelinessSubscriber`], [`Queryable`]). Held
/// at `run_demo` scope so each handle's `Drop` fires after the
/// drive_session loop ends — the RAII contract emits the matching
/// `Undecl*` wire frame at drop time, and dropping these handles
/// BEFORE `actions` is itself dropped guarantees the writer task
/// is still draining the outbound channel when the retraction
/// frame is enqueued.
struct SessionHandles {
    _subscriber: Option<Subscriber>,
    /// R311y791 — a LIST: `--liveliness-subscribe` is repeatable, so one
    /// session can hold several. Every handle drops at the same scope the
    /// single one did, in declaration order.
    _liveliness_subscribers: Vec<LivelinessSubscriber>,
    /// R311y791 — the `--liveliness-subscribe-on-sample` handle, declared from
    /// inside a callback and therefore reachable only through shared state.
    /// Held at the same scope as its siblings so its `Interest(Final)` goes out
    /// with theirs; the `Mutex` is the callback's write end, not concurrency
    /// this demo otherwise needs.
    _late_liveliness_subscribers: Arc<Mutex<Vec<LivelinessSubscriber>>>,
    _queryable: Option<Queryable>,
    /// R311y347 — `--matching-log`'s publisher + its matching listener. Held here
    /// for a reason the other handles do not have: the listener must OUTLIVE the
    /// publisher_task's burst. The remote's `UndeclSubscriber` — the `false`
    /// edge — arrives AFTER the burst it responded to, so a listener scoped to
    /// the burst would see only half the transition pair. The publisher is kept
    /// alongside it because dropping it would take the listener's keyexpr with it.
    _publisher: Option<Publisher>,
    _matching_listener: Option<MatchingListener>,
    /// R2578 — `--matching-poll`'s task handle. Held so the poll stops when the
    /// session handles drop, rather than reading a registry whose session has
    /// gone. The task owns its OWN `Publisher` clone: since R2577 a clone takes
    /// a reference on the keyexpr's SUBSCRIBERS Interest and its `Drop`
    /// releases one, so the ask outlives the task by exactly the handle above
    /// and no longer.
    _matching_poll_handle: Option<TokioJoinHandle<()>>,
    /// R311y775 — `--querier-matching-log`'s querier + its matching listener,
    /// held for the same RAII reason as the publisher pair above: the listener
    /// must outlive whatever drives the far edge, and dropping the querier would
    /// take the listener's keyexpr with it.
    _querier: Option<Querier>,
    _querier_matching_listener: Option<MatchingListener>,
    /// R311y798 — `--querier-matching-all-complete`'s AllComplete TWIN of the
    /// pair above, on the same keyexpr and held for the same RAII reason. A
    /// separate pair rather than a mode of the one above because both must be
    /// live AT THE SAME TIME: the whole point is to watch one declaration
    /// through two targets simultaneously.
    _querier_all_complete: Option<Querier>,
    _querier_all_complete_matching_listener: Option<MatchingListener>,
    /// R311y442 — `--advanced-subscribe`'s [`AdvancedSubscriber`]. Held for the
    /// same RAII reason as the plain `_subscriber`: dropping it undeclares the
    /// live subscription, and with it the reorder state the history replies feed.
    #[cfg(feature = "advanced")]
    _advanced_subscriber: Option<AdvancedSubscriber>,
}

/// Background-task handles produced by [`spawn_background_tasks`].
/// `run_demo` collects these for teardown: each task gets a 200ms
/// timeout-join window after drive_session ends. (R311ot — the
/// LivelinessToken is no longer returned here; it is declared
/// synchronously pre-drive in `run_demo` and threaded directly into
/// the teardown chain, so its RAII Drop still emits
/// `Declare(UndeclToken)` ahead of Close.)
struct SpawnedTasks {
    publisher_handle: Option<TokioJoinHandle<()>>,
    query_handle: Option<TokioJoinHandle<()>>,
    liveliness_get_handle: Option<TokioJoinHandle<()>>,
    /// R311y442 — `--advanced-publish`'s task. Unlike its three siblings this one
    /// is DELIBERATELY non-terminating: it holds the AdvancedPublisher (and with
    /// it the cache queryable + `@adv` token) open past its burst, because the
    /// window a late subscriber queries is exactly the window after publishing
    /// stops.
    ///
    /// Review follow-up (R311y442, REVIEWER 3): it is kept OUT of the teardown
    /// join set on purpose — a task that never returns would burn the 200ms
    /// window for nothing — but it must still be ABORTED before teardown emits
    /// Close. Dropping the handle does NOT cancel the task
    /// ([`TokioJoinHandle`] mirrors tokio, where `abort` is opt-in), so the
    /// publisher would otherwise outlive `drop_actions()` and enqueue its
    /// cache-queryable + token undeclares onto a closed writer channel, where
    /// they are dropped with a WARN. A foreign advanced subscriber would then
    /// never see the token DELETE, only the link drop.
    #[cfg(feature = "advanced")]
    advanced_publisher_handle: Option<TokioJoinHandle<()>>,
    /// R311y445 — `--group-join`'s task. Non-terminating and abort-on-teardown
    /// for exactly the reasons the advanced-publisher handle above documents:
    /// it HOLDS the group membership (event subscriber, per-member queryable,
    /// keep-alive beacon), and a foreign peer's view is a statement about that
    /// membership still being held.
    #[cfg(feature = "group")]
    group_join_handle: Option<TokioJoinHandle<()>>,
}

/// Step 1 — link setup. Both roles delegate to the library session-open
/// seam (Acceptor -> [`accept_endpoint`], Initiator -> [`dial_endpoint`]).
/// Both paths return a [`DialedLink`] the role-agnostic open helpers
/// consume, after which the FSM-driving code is role-agnostic except
/// for the initial role-start event dispatch (see `activate_role`).
///
/// R121f — this binary does NOT implement connect retry / timeout
/// tuning beyond the kernel default; production callers that need
/// either compose around a `tokio::time::timeout`. Any dial error is
/// surfaced through the `io::Result` return so the binary's exit code
/// reflects the cause.
///
/// R311pm — the Initiator dial delegates wholesale to the library dial
/// seam [`dial_endpoint`], the single home of "turn a `--connect`
/// string into a [`DialedLink`]". The demo no longer re-assembles the
/// parse + dial + error-map the library already owns, and the prior
/// `connect.contains('/')` heuristic is gone: that heuristic forked a
/// bare `HOST:PORT` (std-resolver dial, DNS-capable) away from a
/// `tcp/...` form (numeric-only locator parse), so a `tcp/hostname`
/// silently failed where a bare `hostname` worked. The seam dissolves
/// the fork into one decision — a scheme'd numeric/serial locator dials
/// via `dial_locator`; a scheme-less `HOST:PORT` or a `tcp/HOST` DNS
/// hostname dials via the std resolver — so a hostname behaves the same
/// with or without the explicit `tcp/` scheme. A `ws/...` locator opens
/// a WebSocket session only when the `ws` feature forwards
/// `transport-link-ws`; without it the seam surfaces a typed
/// `Unsupported` io error rather than mis-dialing.
///
/// R311pu — the Acceptor arm delegates to the library accept seam
/// [`accept_endpoint`] (symmetric to the Initiator's [`dial_endpoint`]),
/// dissolving the prior inline `TcpListener::bind` + `accept` re-assembly into
/// the same seam the dial side uses: `accept_endpoint` classifies `--listen`
/// through the shared `plan_endpoint` classifier, then `accept_locator` binds +
/// accepts.
///
/// STATED ASYMMETRY (R311pq, still true at the DEMO level): `accept_locator`
/// wires `Tcp` and leaves `ws/` / `tls/` as typed-`Unsupported` extension
/// points — NOT dead code, the same shape `dial_locator`'s non-tcp arms carry.
/// A wz WS/TLS ACCEPTOR implementation stays unwired because there is no
/// cross-impl WS/TLS DIALER to verify it against (zenoh-pico has no native WS,
/// emscripten-only; the Layer Z WS legs run wz as the WS Initiator against
/// zenohd's `ws/` listener). The `accept_ws` / `accept_tls` primitives exist in
/// the library, so wiring them is a one-arm change when a verified caller lands
/// (R63 concrete-impls-land-alongside-real-callers) — the demo dials, not
/// accepts, those transports today.
/// R311y365/y366 — build the [`DialConfig`] for a one-shot `--connect`. Cert-free
/// transports (tcp/ws/udp/unixsock) take [`DialConfig::default`]; a cert transport
/// threads its `--<scheme>-ca <path>` root-CA PEM into the matching `DialConfig`
/// slot (verifying the server cert chains to that root AND its SAN matches
/// `localhost`). The connect ADDRESS (`<scheme>/127.0.0.1:port`) and the VERIFIED
/// NAME (`localhost`) are decoupled — dial by IP, verify by name — so one
/// self-signed `localhost` cert needs no IP SAN (see `TlsDialConfig::from_ca_pem`
/// / `QuicDialConfig::from_ca_pem`). Each cert transport is applied by its own
/// feature-gated helper, so a new cert transport is one added `apply_*` call — no
/// combinatorial cfg on this function.
///
/// R2592 — and every dial config starts from the node's per-link-kind socket
/// configuration (`--link-config`), so no dial path this binary has can open a
/// link without it: this builder is the only place a non-default `DialConfig`
/// is made.
///
/// And every dial config carries the node's `transport/unicast/open_timeout`
/// (`--open-timeout-ms`), the bound each open of an endpoint it dials runs within,
/// and the node's runtime limits, which the loop that dials holds its directory of
/// locators to.
fn build_dial_config(
    tls_ca: &Option<String>,
    tls_connect: &crate::args::TlsConnectIdentity,
    quic_ca: &Option<String>,
    tuning: &TransportTuning,
) -> io::Result<DialConfig> {
    let cfg = DialConfig::default()
        .with_link_defaults(tuning.link_defaults.clone())
        .with_open_timeout(tuning.open_timeout)
        .with_runtime_limits(tuning.runtime_limits);
    let cfg = apply_tls_ca(cfg, tls_ca, tls_connect)?;
    let cfg = apply_quic_ca(cfg, quic_ca)?;
    Ok(cfg)
}

/// Thread the `--tls-ca` root-CA into `DialConfig.tls` — a `tls/...` dial verifies
/// the peer's server cert against it (server name `localhost`) — and, when
/// `--tls-connect-cert` / `--tls-connect-key` are given, the certificate the dial
/// presents to a listener that asks for one (mutual TLS). No-op when neither was given.
#[cfg(feature = "tls")]
fn apply_tls_ca(
    cfg: DialConfig,
    tls_ca: &Option<String>,
    tls_connect: &crate::args::TlsConnectIdentity,
) -> io::Result<DialConfig> {
    use wz::runtime_tokio::session_open::TlsDialConfig;
    use wz::runtime_tokio::tls_config::{read_pem_file, ClientAuthPem, ServerNameVerification};
    let identity =
        match (&tls_connect.cert, &tls_connect.key) {
            (Some(cert), Some(key)) => Some((read_pem_file(cert)?, read_pem_file(key)?)),
            (None, None) => None,
            _ => return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a tls/... client certificate needs BOTH --tls-connect-cert and --tls-connect-key",
            )),
        };
    let Some(path) = tls_ca else {
        return match identity {
            None => Ok(cfg),
            Some(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a tls/... client certificate needs --tls-ca, the root the listener is verified \
                 against",
            )),
        };
    };
    let ca_pem = read_pem_file(path)?;
    let client_auth = identity.as_ref().map(|(cert, key)| ClientAuthPem {
        cert_chain_pem: cert.as_slice(),
        private_key_pem: key.as_slice(),
    });
    let tls = TlsDialConfig::from_pem(
        Some(ca_pem.as_slice()),
        "localhost",
        client_auth,
        ServerNameVerification::Verify,
    )?;
    Ok(cfg.with_tls(tls))
}

/// The `tls`-less build: a `tls/...` dial surfaces the runtime's typed
/// `Unsupported` at [`dial_endpoint`], so `--tls-ca` and the client certificate are
/// inert (the client's key is not even read: `args::TlsConnectIdentity`).
#[cfg(not(feature = "tls"))]
fn apply_tls_ca(
    cfg: DialConfig,
    _tls_ca: &Option<String>,
    _tls_connect: &crate::args::TlsConnectIdentity,
) -> io::Result<DialConfig> {
    Ok(cfg)
}

/// R2099 (open-debt item 512) — bind EVERY endpoint the node was told to listen
/// on, in order, and return one [`BoundListener`] per member.
///
/// The seam that makes `listen/endpoints` a LIST in the two BINDING run-modes
/// (`--peer`, `--router-hat`). Both used to bind `listen.first()` and drop the
/// rest without a word, so a stock document naming two addresses produced a node
/// reachable at one of them — while the expansion still reported the key APPLIED.
///
/// Upstream shape (read, not remembered): zenoh's `bind_listeners_impl`
/// (`zenoh/src/net/runtime/orchestrator.rs:520-541`) loops the whole configured
/// slice calling `add_listener` on each, then `print_locators` names every bound
/// locator — one node, N bound addresses, one session table.
///
/// FAIL-FAST on any member, which is upstream's `exit_on_failure` default for
/// `listen` (`DEFAULT_CONFIG.json5`: the listen retry block sets
/// `exit_on_failure: true`, against `false` for connect). A node that silently
/// came up on half its addresses is exactly the half-truth this function exists
/// to remove, so a failed member is an error and not a warning.
///
/// EMPTY is rejected here rather than lower down: every caller reaches this from
/// a run-mode flag whose whole argument is the address, so an empty list is a
/// malformed invocation, not a "bind nothing" node (which upstream does express,
/// and which wz has no run-mode for — the expansion in `args.rs` says so).
///
/// Gated on the two run-modes that call it, because a build carrying neither
/// compiles no binding host at all and an ungated helper would be `dead_code`
/// there — the `-D warnings` arm that caught the first cut of this function.
///
/// # R2159 (open-debt item 229) — the fail-fast above is now a POLICY
///
/// `phase` and `schedule` are `listen/{timeout_ms,exit_on_failure}` and
/// `listen/retry`. Passing [`PhasePolicy::LISTEN_DEFAULT`] with any schedule
/// reproduces the behaviour this function had, which is upstream's default and
/// was the only thing it could do; the point of the parameters is the other
/// three arms.
///
/// ⚠ The residue, stated rather than hidden: `exit_on_failure: false` lets this
/// node come up on the SUBSET of its endpoints that bound, which is upstream's
/// behaviour, but a run where NONE bound still fails. Both mesh run-modes derive
/// their routing zid and their advertised self-locator from the first bound
/// listener, so a wz mesh node with no address is not a node these run-modes can
/// bring up — where a zenohd can. That failure carries its own diagnostic and is
/// NOT the exit-on-failure status, because the operator did ask for the node to
/// carry on and it could not.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
async fn bind_all_endpoints(
    listen: &[String],
    accept_cfg: &AcceptConfig,
    run_mode: &str,
    phase: PhasePolicy,
    schedule: RetryPolicy,
) -> io::Result<Vec<BoundListener>> {
    if listen.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wz-ap-demo {run_mode}: no listen endpoint given"),
        ));
    }
    log::info!(
        "wz-ap-demo {run_mode}: {}",
        describe_phase("LISTEN", phase, schedule)
    );
    let mut bound = Vec::with_capacity(listen.len());
    let mut skipped: Vec<&str> = Vec::new();
    for (index, endpoint) in listen.iter().enumerate() {
        let listener = match drive_phase(phase, schedule, |attempt| async move {
            if attempt > 1 {
                log::info!("wz-ap-demo {run_mode}: re-binding {endpoint} (attempt {attempt})");
            }
            bind_endpoint_with_config(endpoint, accept_cfg).await
        })
        .await
        {
            Ok(listener) => listener,
            Err(failed) => {
                // The arm decides, and it is the arm the POLICY chose — not a
                // rule this function carries. `ends_startup` is
                // `exit_on_failure` resolved against the budget, so the two
                // cannot be read differently here than they were in `arm()`.
                if failed.ends_startup {
                    return Err(startup_phase_gave_up(
                        "listen",
                        format!("{endpoint}: {failed}"),
                    ));
                }
                log::warn!(
                    "wz-ap-demo {run_mode}: LISTEN ENDPOINT {}/{} {endpoint} did not bind \
                     ({failed}); listen/exit_on_failure is false, so this node comes up \
                     without it",
                    index + 1,
                    listen.len(),
                );
                skipped.push(endpoint);
                continue;
            }
        };
        // ONE line per BOUND address, emitted HERE rather than in each run-mode
        // host, so a future binding run-mode gets the witness structurally instead
        // of by remembering to copy a log line. This is the observable half of the
        // fix: item 512 was measured by a node that logged a single "listening on"
        // while its document named two endpoints, and the only honest answer to
        // "which addresses did this node bind" is a line per address, carrying the
        // RESOLVED display (so a `:0` ephemeral bind names its real port).
        // Upstream does the same thing at the same moment — `print_locators`
        // (`zenoh/src/net/runtime/orchestrator.rs:581-587`) logs
        // "Zenoh can be reached at: {locator}" once per bound locator.
        log::info!(
            "wz-ap-demo {run_mode}: BOUND LISTEN ENDPOINT {}/{} {} (from {endpoint})",
            index + 1,
            listen.len(),
            listener.local_addr_display()?,
        );
        // R2723's operator notice, moved here by R2886 from the retired star
        // `--router` host so every binding run-mode carries it: a listener that
        // yields one peer at a time (serial) is ADMITTED — upstream serves a tty
        // peer too — but "listening" on it does not mean what it means for every
        // other transport, so the node says so rather than refusing.
        if !listener.supports_mesh_multi_peer() {
            log::info!(
                "wz-ap-demo {run_mode}: {endpoint} is a {} listener, which carries ONE peer \
                 at a time — this node holds a single face off it and accepts the next once \
                 that peer has gone (every other transport holds N concurrently)",
                listener.transport_name()
            );
        }
        bound.push(listener);
    }
    // R2159 — the residue named in this function's doc, made a DIAGNOSTIC rather
    // than a panic in `listeners[0]` one screen later.
    if bound.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!(
                "wz-ap-demo {run_mode}: none of the {} listen endpoint(s) bound ({}). \
                 listen/exit_on_failure is false, but this run-mode derives its routing \
                 identity and its advertised locator from a bound address, so it cannot \
                 come up without one",
                listen.len(),
                skipped.join(", "),
            ),
        ));
    }
    if !skipped.is_empty() {
        log::warn!(
            "wz-ap-demo {run_mode}: came up on {} of {} listen endpoint(s); NOT bound: {}",
            bound.len(),
            listen.len(),
            skipped.join(", "),
        );
    }
    Ok(bound)
}

/// R2159 (open-debt item 229) — the line that makes a startup phase's resolved
/// policy readable, and the one the binary leg greps.
///
/// `describe_reconnect_schedule`'s sibling and written for the same reason: a
/// node that gives up at a moment nobody configured, or never gives up when
/// somebody did, is otherwise something an operator can only infer from
/// behaviour. It renders the RESOLVED policy, so it reports what the host will
/// act on rather than what the file said.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn describe_phase(phase: &str, policy: PhasePolicy, schedule: RetryPolicy) -> String {
    format!(
        "{PHASE_POLICY_LINE} {phase} timeout_ms={} exit_on_failure={} arm={:?} \
         retry={}ms/{}ms/x{}",
        policy.budget.as_ms(),
        policy.exit_on_failure,
        policy.arm(schedule),
        schedule.period_init_ms,
        schedule.period_max_ms,
        schedule.period_increase_factor,
    )
}

/// The prefix [`describe_phase`] renders, pinned as a constant because the
/// binary leg greps for it: an absent line and a renamed one look identical to
/// a `contains`.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) const PHASE_POLICY_LINE: &str = "STARTUP PHASE";

/// R2159 (open-debt item 229) — resolve one phase's two scalars against the
/// default column this run-mode belongs to.
///
/// ONE site for the fallback, called by both mesh arms in `main`, because
/// "what an absent key means" is per-KEY and per-MODE and writing it twice is
/// how the two arms start to disagree. The `default` is passed in rather than
/// derived here: this function knows which key was stated, the caller knows
/// which column it is in.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn resolve_phase(
    timeout: Option<wz::runtime_tokio::startup_phase::PhaseBudget>,
    exit_on_failure: Option<bool>,
    default: PhasePolicy,
) -> PhasePolicy {
    PhasePolicy {
        budget: timeout.unwrap_or(default.budget),
        exit_on_failure: exit_on_failure.unwrap_or(default.exit_on_failure),
    }
}

/// R2159 (open-debt item 229) — the process status a node exits with when a
/// STARTUP PHASE gave up and `exit_on_failure` said to exit.
///
/// DISTINCT from the `1` every other run failure carries, and that is the whole
/// of its job: "the node died" and "the node gave up on the budget you set, as
/// you asked it to" are different events, and an operator's supervisor has to be
/// able to tell them apart — the second is a deployment answer, the first is a
/// fault. `2` is taken by argv refusals.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) const STARTUP_PHASE_EXIT_CODE: u8 = 3;

/// The error a host returns when a startup phase gave up under
/// `exit_on_failure: true`.
///
/// A typed payload inside the `io::Error` rather than a recognisable message,
/// so [`is_startup_phase_give_up`] is a `downcast_ref` and not a string match:
/// every caller of these run-modes is already in `io::Result`, and a sentinel
/// message would make the exit status depend on prose.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
#[derive(Debug)]
pub(crate) struct StartupPhaseGaveUp {
    /// `"listen"` or `"connect"` — which phase, in the config key's own word.
    pub phase: &'static str,
    /// What the phase was doing and why it stopped.
    pub detail: String,
}

#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
impl std::fmt::Display for StartupPhaseGaveUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} phase gave up and {}/exit_on_failure is true: {}",
            self.phase, self.phase, self.detail
        )
    }
}

#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
impl std::error::Error for StartupPhaseGaveUp {}

/// Build the error above as the `io::Error` every mesh run-mode returns.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn startup_phase_gave_up(phase: &'static str, detail: String) -> io::Error {
    io::Error::other(StartupPhaseGaveUp { phase, detail })
}

/// Is this failure a startup phase giving up as configured, rather than a fault?
///
/// Read by `main`'s two mesh arms to choose [`STARTUP_PHASE_EXIT_CODE`] over the
/// generic `1`.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn is_startup_phase_give_up(e: &io::Error) -> bool {
    e.get_ref()
        .is_some_and(|inner| inner.is::<StartupPhaseGaveUp>())
}

/// R2159 (open-debt item 229) — the CONNECT phase's budget, watched over a loop
/// that owns the dial.
///
/// # Why a watchdog and not a `drive_phase`
///
/// The BIND phase is a call this host makes, so it drives it directly. The DIAL
/// phase is not: `peer_loop` owns the connect list, the re-dial schedule and the
/// accept side in ONE loop, where upstream runs `connect_peers` as a startup
/// step before the runtime's steady state. Reaching into that loop to bound it
/// would mean threading a budget through `FaceSources` and every re-dial
/// substrate behind it.
///
/// So the budget is applied where upstream applies it — around the phase, as a
/// wall-clock — and the phase's SUCCESS is observed from the loop's own event
/// stream. That is the same `tokio::time::timeout` shape
/// (`orchestrator.rs:318-335`) expressed over a loop that does not stop when the
/// phase ends.
///
/// # What it counts
///
/// `AcceptEvent::FaceUp` faces this node DIALED (`Face::dialed`), because that
/// is what upstream's `connect_peers` and its start conditions count. R2951 —
/// this counted every `FaceUp`, accepted faces included, and said so as an
/// approximation: `Face` then carried no direction. It carries one now, so a
/// node whose own dials all fail while a peer dials IN is told the truth about
/// its connect phase, as upstream's is.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
struct ConnectPhaseWatch {
    policy: PhasePolicy,
    arm: PhaseArm,
    /// Bumped by the loop's own event closure on every `FaceUp`.
    faces_up: std::rc::Rc<std::cell::Cell<usize>>,
    /// `None` when this run has no bounded dial phase to watch — either the
    /// budget is `UNBOUNDED` / `NO_RETRY`, or the node was given no dial target
    /// at all, which is upstream's own guard (`connect_peers` on an empty list
    /// does nothing, `orchestrator.rs:346`).
    deadline: Option<tokio::time::Instant>,
    fired: bool,
}

#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
impl ConnectPhaseWatch {
    fn new(policy: PhasePolicy, schedule: RetryPolicy, dial_targets: usize) -> Self {
        Self {
            policy,
            arm: policy.arm(schedule),
            faces_up: std::rc::Rc::new(std::cell::Cell::new(0)),
            deadline: (dial_targets > 0)
                .then(|| policy.budget.deadline())
                .flatten()
                .map(|d| tokio::time::Instant::now() + d),
            fired: false,
        }
    }

    /// The counter the loop's event closure bumps. Cloned rather than borrowed
    /// because that closure is `move` and outlives this borrow.
    fn witness(&self) -> std::rc::Rc<std::cell::Cell<usize>> {
        self.faces_up.clone()
    }

    /// Resolves ONCE, when the budget is spent; pends forever otherwise.
    ///
    /// Cancel-safe by construction: the timer is an ABSOLUTE instant rebuilt on
    /// each poll, so a `select!` that drops it and comes back waits for the same
    /// moment rather than restarting a duration.
    async fn elapsed(&mut self) {
        match self.deadline {
            Some(at) if !self.fired => tokio::time::sleep_until(at).await,
            _ => std::future::pending().await,
        }
        self.fired = true;
    }

    /// What the host does now that the budget is spent: `None` to carry on, or
    /// the error that ends the process.
    fn verdict(&self, run_mode: &str) -> Option<io::Error> {
        let seen = self.faces_up.get();
        let budget_ms = self.policy.budget.as_ms();
        if seen > 0 {
            log::info!(
                "wz-ap-demo {run_mode}: connect phase satisfied within {budget_ms}ms \
                 ({seen} face(s) up)"
            );
            return None;
        }
        if !self.arm.ends_startup() {
            log::warn!(
                "wz-ap-demo {run_mode}: connect phase spent its {budget_ms}ms budget with no \
                 session; connect/exit_on_failure is false, so this node keeps running and \
                 keeps re-dialing"
            );
            return None;
        }
        Some(startup_phase_gave_up(
            "connect",
            format!("no session established within {budget_ms}ms"),
        ))
    }
}

/// R311y406 — the four `--<scheme>-cert` / `--<scheme>-key` PEM paths a mesh listen
/// PRESENTS, as ONE named bundle. Used by [`run_router_hat`] (whose positional arg
/// list is already long, so a named bundle both keeps it under the argument-count
/// lint AND rules out a cert/key or tls/quic transposition at the call site).
/// `Default` (all `None`) is the cert-free bind; [`Self::build`] threads them via
/// [`build_accept_config`]. (`run_peer` carries the same four inside [`PeerOpts`].)
#[cfg(feature = "router-hat-router")]
#[derive(Default)]
pub(crate) struct AcceptCertPaths {
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    /// The root a `tls/` listen verifies its clients against (`--tls-mtls`); `None` asks no
    /// client for a certificate.
    pub tls_client_ca: Option<String>,
    pub quic_cert: Option<String>,
    pub quic_key: Option<String>,
}

#[cfg(feature = "router-hat-router")]
impl AcceptCertPaths {
    fn build(&self, link_defaults: &LinkDefaults) -> io::Result<AcceptConfig> {
        build_accept_config(
            &self.tls_cert,
            &self.tls_key,
            &self.tls_client_ca,
            &self.quic_cert,
            &self.quic_key,
            link_defaults,
        )
    }
}

/// R2233 (open-debt item 585) — the DIAL mirror of [`AcceptCertPaths`]: the
/// `--tls-ca` / `--quic-ca` root-CA PEM paths a mesh DIAL verifies its peer
/// against.
///
/// Until this round these two flags existed only on the one-shot
/// `Role::Initiator` arm, and `--tls-ca`'s own doc said so ("Read only by the
/// one-shot `establish_link`"). That was not an oversight in the flag plumbing:
/// the mesh loop had nowhere to put the material, because `FaceSources` carried
/// no trust field at all and its dial called `TcpStream::connect`. With
/// `FaceSources::dial_config` in place, a mesh node that dials `quic/...` or
/// `tls/...` needs exactly this, and a build without it would leave the new
/// capability present and unreachable.
///
/// `Default` (both `None`) is [`DialConfig::default`] — "no client trust
/// material" — under which a `tls/` or `quic/` dial surfaces the runtime's typed
/// `Unsupported`. That is one fact under one name, so there is no second
/// spelling of "absent" here.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
#[derive(Default)]
pub(crate) struct DialCertPaths {
    pub tls_ca: Option<String>,
    /// The certificate a `tls/` dial presents when the listener asks for one.
    pub tls_connect: crate::args::TlsConnectIdentity,
    pub quic_ca: Option<String>,
}

#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
impl DialCertPaths {
    fn build(&self, tuning: &TransportTuning) -> io::Result<DialConfig> {
        build_dial_config(&self.tls_ca, &self.tls_connect, &self.quic_ca, tuning)
    }
}

/// R311y375/y401 — build the [`AcceptConfig`] for a one-shot `--listen`, the accept
/// mirror of [`build_dial_config`]. Cert-free acceptors (tcp/ws/udp) take
/// [`AcceptConfig::default`]; a cert acceptor threads its `--<scheme>-cert` +
/// `--<scheme>-key` PEM (the cert it PRESENTS) into the matching slot. Each cert
/// transport is applied by its own feature-gated helper, so a new cert acceptor is
/// one added `apply_*` call — no combinatorial cfg on this function (the accept
/// mirror of [`build_dial_config`]'s `apply_tls_ca` / `apply_quic_ca` composition).
///
/// R2592 — likewise it starts from the node's per-link-kind socket
/// configuration, the accept mirror of [`build_dial_config`]'s.
fn build_accept_config(
    tls_cert: &Option<String>,
    tls_key: &Option<String>,
    tls_client_ca: &Option<String>,
    quic_cert: &Option<String>,
    quic_key: &Option<String>,
    link_defaults: &LinkDefaults,
) -> io::Result<AcceptConfig> {
    let cfg = AcceptConfig::default().with_link_defaults(link_defaults.clone());
    let cfg = apply_tls_accept(cfg, tls_cert, tls_key, tls_client_ca)?;
    let cfg = apply_quic_accept(cfg, quic_cert, quic_key)?;
    Ok(cfg)
}

/// Thread the `--tls-cert` / `--tls-key` PEM into `AcceptConfig.tls` — the cert a
/// `tls/...` acceptor PRESENTS. Both-or-neither; neither leaves the cert-free
/// default. The accept mirror of [`apply_tls_ca`]. With `tls_client_ca` (`--tls-mtls`)
/// the acceptor asks every client for a certificate that chains to that root, and the
/// key of the one it presents is what proves the client's zid.
#[cfg(feature = "tls")]
fn apply_tls_accept(
    cfg: AcceptConfig,
    tls_cert: &Option<String>,
    tls_key: &Option<String>,
    tls_client_ca: &Option<String>,
) -> io::Result<AcceptConfig> {
    use wz::runtime_tokio::session_open::TlsAcceptConfig;
    use wz::runtime_tokio::tls_config::read_pem_file;
    match (tls_cert, tls_key) {
        (Some(cert_path), Some(key_path)) => {
            let cert_pem = read_pem_file(cert_path)?;
            let key_pem = read_pem_file(key_path)?;
            let client_ca_pem = tls_client_ca.as_ref().map(read_pem_file).transpose()?;
            let tls = TlsAcceptConfig::from_pem(&cert_pem, &key_pem, client_ca_pem.as_deref())?;
            Ok(cfg.with_tls(tls))
        }
        (None, None) if tls_client_ca.is_some() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--tls-mtls asks a tls/... listen for client certificates, and the listen needs \
             --tls-cert and --tls-key of its own",
        )),
        (None, None) => Ok(cfg),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a tls/... --listen needs BOTH --tls-cert and --tls-key",
        )),
    }
}

/// The `tls`-less build: a `tls/...` --listen surfaces the runtime's typed
/// `Unsupported` at [`accept_endpoint`], so `--tls-cert` / `--tls-key` are inert
/// (feature-uniform on [`Role::Acceptor`], only their USE is gated).
#[cfg(not(feature = "tls"))]
fn apply_tls_accept(
    cfg: AcceptConfig,
    _tls_cert: &Option<String>,
    _tls_key: &Option<String>,
    _tls_client_ca: &Option<String>,
) -> io::Result<AcceptConfig> {
    Ok(cfg)
}

/// Thread the `--quic-cert` / `--quic-key` PEM into `AcceptConfig.quic` — the cert a
/// `quic/...` acceptor PRESENTS (a SEPARATE server config from tls: TLS-1.3 + ALPN
/// hq-29, not interchangeable). Both-or-neither, the QUIC twin of
/// [`apply_tls_accept`] and the accept mirror of [`apply_quic_ca`]. R311y401.
#[cfg(feature = "quic")]
fn apply_quic_accept(
    cfg: AcceptConfig,
    quic_cert: &Option<String>,
    quic_key: &Option<String>,
) -> io::Result<AcceptConfig> {
    use wz::runtime_tokio::session_open::QuicAcceptConfig;
    use wz::runtime_tokio::tls_config::read_pem_file;
    match (quic_cert, quic_key) {
        (Some(cert_path), Some(key_path)) => {
            let cert_pem = read_pem_file(cert_path)?;
            let key_pem = read_pem_file(key_path)?;
            let quic = QuicAcceptConfig::from_cert_key_pem(&cert_pem, &key_pem)?;
            Ok(cfg.with_quic(quic))
        }
        (None, None) => Ok(cfg),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a quic/... --listen needs BOTH --quic-cert and --quic-key",
        )),
    }
}

/// The `quic`-less build: a `quic/...` --listen surfaces the runtime's typed
/// `Unsupported` at [`accept_endpoint`], so `--quic-cert` / `--quic-key` are inert.
#[cfg(not(feature = "quic"))]
fn apply_quic_accept(
    cfg: AcceptConfig,
    _quic_cert: &Option<String>,
    _quic_key: &Option<String>,
) -> io::Result<AcceptConfig> {
    Ok(cfg)
}

/// Thread the `--quic-ca` root-CA into `DialConfig.quic` — a `quic/...` dial
/// verifies the peer's server cert against it (server name `localhost`), the QUIC
/// sibling of [`apply_tls_ca`]. No-op when no `--quic-ca` was given.
#[cfg(feature = "quic")]
fn apply_quic_ca(cfg: DialConfig, quic_ca: &Option<String>) -> io::Result<DialConfig> {
    use wz::runtime_tokio::session_open::QuicDialConfig;
    use wz::runtime_tokio::tls_config::read_pem_file;
    match quic_ca {
        Some(path) => {
            let ca_pem = read_pem_file(path)?;
            let quic = QuicDialConfig::from_ca_pem(Some(ca_pem.as_slice()), "localhost")?;
            Ok(cfg.with_quic(quic))
        }
        None => Ok(cfg),
    }
}

/// The `quic`-less build: a `quic/...` dial surfaces the runtime's typed
/// `Unsupported` at [`dial_endpoint`], so `--quic-ca` is inert.
#[cfg(not(feature = "quic"))]
fn apply_quic_ca(cfg: DialConfig, _quic_ca: &Option<String>) -> io::Result<DialConfig> {
    Ok(cfg)
}

/// The WhatAmI bitmask the Scout asks for: `ROUTER (0x01) | PEER (0x02)`. The
/// demo's `--scout` path becomes an Initiator, which announces
/// [`wz::runtime_tokio::session_glue::WhatAmI::Client`] on its own InitSyn, and
/// a client looks for routers and peers — zenoh's own
/// `scouting/multicast/autoconnect.client` default is `"router|peer"`
/// (DEFAULT_CONFIG.json5). A responder answers only when the mask matches its
/// own whatami (zenoh orchestrator.rs:1155 `what.matches(self.whatami())`), so
/// this value is load-bearing: drop the ROUTER bit and a zenohd stays silent.
#[cfg(feature = "scouting-active")]
const SCOUT_WHAT: u8 = 0x03;

/// One scouting CYCLE: emit a Scout, then accept a Hello for this long
/// (`ScoutParams::timeout_ms`, docs/scouting-fsm.md §2.5 default).
#[cfg(feature = "scouting-active")]
const SCOUT_CYCLE_MS: u64 = 1000;

/// Scheduler tick for the drive loop's select cadence. The Hello races this via
/// `poll_event`, so it bounds only how promptly the WINDOW expiry is noticed,
/// never the discovery latency.
#[cfg(feature = "scouting-active")]
const SCOUT_TICK_MS: u64 = 50;

/// R311y428 — resolve an Initiator's session locator by ACTIVE multicast
/// scouting: join `224.0.0.224:7446`, emit a Scout, and return the first
/// locator a peer's Hello advertises. The active-mode counterpart of the static
/// bypass (`scout_static::synth_static_locators`, which returns the configured
/// `--connect` locators verbatim, docs/scouting-fsm.md §2.4.3) — both are
/// pre-session locator resolution, and everything downstream of the returned
/// string is the ordinary Initiator path.
///
/// WHY THIS REPEATS THE CYCLE. `drive_scouting_until_resolved` is ONE cycle by
/// construction (one Scout, one `timeout_ms` window, exit on the first Hello) —
/// the shape of zenoh-pico's `__z_scout_loop`
/// (`vendor/zenoh-pico/src/session/scout.c:57`, which sends the wbuf once and
/// then reads for `period`). A single cycle races a responder that has not
/// finished joining the group: the Scout is a datagram, nothing retransmits it,
/// and the peer's later readiness cannot recover it. zenoh's own scouting
/// answers this by REPEATING — `Runtime::scout` loops the send forever with an
/// exponential backoff while receiving concurrently
/// (zenoh orchestrator.rs:848-877) — so repetition is the upstream shape, not a
/// harness workaround. What is deliberately NOT mirrored is the exponential
/// backoff: zenoh's loop is an unbounded background task where widening the
/// gap saves chatter over hours, whereas this one is a bounded startup budget
/// (default `DEFAULT_SCOUT_BUDGET_MS`) where a constant cycle just spends the
/// budget evenly.
///
/// The window is built ONCE and re-driven: `drive_scouting_until_resolved`
/// opens it on entry, so each pass re-enters the FSM at `Idle` and the trace
/// counters accumulate across cycles (the log below
/// reports them, so a multi-cycle discovery is visible as such).
#[cfg(feature = "scouting-active")]
pub(crate) async fn scout_for_peer_locator(
    zid: Vec<u8>,
    budget_ms: u64,
    socket: &crate::args::ScoutSocketArgs,
    policy: &wz::runtime_tokio::policy::SessionPolicy,
) -> io::Result<String> {
    use wz::runtime_tokio::scouting_glue::{
        drive_scouting_until_resolved, HelloList, ScoutOutcome, ScoutParams, ScoutWindow,
    };
    use wz::runtime_tokio::UdpDriver;

    // R311y845 — the group and port the operator asked for, or zenoh's own
    // default when they asked for nothing, as the argv boundary read it.
    let group = socket.socket();
    // R311y454 / R311y845 — the interface is `None` unless the operator named
    // one. Until y845 it was UNCONDITIONALLY `None`, reasoned as "a discovery
    // beacon must reach every interface a peer could answer on". That default
    // is kept for exactly that reason; what changed is that zenoh's
    // `scouting/multicast/interface` can now override it, which is the case the
    // old reasoning did not cover — a multi-homed node whose peers are on one
    // segment was beaconing wherever the routing table chose, with no way to
    // say otherwise. `--multicast-locator` still narrows the DATA-plane group;
    // this narrows the DISCOVERY one.
    let mut driver =
        UdpDriver::bind_multicast(group.ip(), group.port(), socket.as_socket_config(policy))
            .await
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("wz-ap-demo: --scout could not join the scouting group {group}: {e}"),
                )
            })?;
    // The Scout announces the identity this node will open its session with, so
    // a responder logging the scouter sees the same zid the InitSyn then
    // carries. `--zid` therefore reaches here, not only the session params.
    let mut window = ScoutWindow::new(ScoutParams {
        what: SCOUT_WHAT,
        // The node's zid names the asker; bytes that are no zid ask as nobody.
        zid: wz::runtime_tokio::session_glue::SessionZid::new(&zid).ok(),
        timeout_ms: SCOUT_CYCLE_MS,
        // The IMPLICIT scout: this path wants one dial target and returns as
        // soon as it has one, which is what pico's session-open scout passes
        // (`src/net/session.c:69`). The survey arm belongs to `z_scout`.
        exit_on_first: true,
    });
    let mut hellos = HelloList::new();
    let clock = TokioTime::new();
    let started_ms = clock.now_monotonic_ms();

    log::info!(
        // R311y845 — the socket ACTUALLY joined, not the compiled-in default.
        // A banner naming a group the node is not on is the same defect this
        // round exists to remove, one level down: the operator checks this line
        // to see where their config landed.
        "wz-ap-demo: active multicast scouting on {group} \
         (what=0x{SCOUT_WHAT:02x}, {SCOUT_CYCLE_MS}ms window, {budget_ms}ms budget)"
    );
    loop {
        // `max_iters = None` is the production form (the bound exists for
        // tests): the window itself terminates the cycle, so an unbounded
        // select cannot hang.
        let outcome = drive_scouting_until_resolved(
            &mut driver,
            &mut window,
            &mut hellos,
            &clock,
            None,
            SCOUT_TICK_MS,
        )
        .await;
        let trace = window.trace();
        match outcome {
            ScoutOutcome::Discovered(locator) => {
                // THE WITNESS. This locator was decoded out of a peer's Hello by
                // `record_hello_and_emit`; there is no other producer of a
                // `Discovered`, so the line cannot be printed by a build that
                // merely parsed the flag. Logging the dispatch counters beside
                // it binds the claim to the FSM's own actions.
                // R311y520 — the peer's own metadata, APPENDED at the end so
                // every existing matcher on this line (the zenohd scout interop
                // asserts the locator and `record_hello=1` substrings) keeps
                // matching. Before this round these three fields were decoded
                // and thrown away, so no consumer could tell a router from a
                // client it had just discovered.
                let peers = hellos.hellos();
                let meta = peers
                    .iter()
                    .map(|h| {
                        format!(
                            "v{} {} zid={} locators=[{}]",
                            h.version,
                            h.whatami.map(|w| w.to_str()).unwrap_or("unknown"),
                            wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&h.zid),
                            h.locators.join(","),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                log::info!(
                    "wz-ap-demo: scouted peer locator {locator} \
                     (scout_emit={}, record_hello={}) hellos=[{meta}]",
                    trace.scout_emit,
                    trace.record_hello
                );
                return Ok(locator);
            }
            ScoutOutcome::TimedOut => {
                if clock.now_monotonic_ms().saturating_sub(started_ms) >= budget_ms {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!(
                            "wz-ap-demo: --scout found no peer on {group} \
                             within {budget_ms}ms ({} Scout(s) emitted, {} Hello(s) recorded)",
                            trace.scout_emit, trace.record_hello
                        ),
                    ));
                }
                log::info!(
                    "wz-ap-demo: scout window elapsed with no Hello; re-scouting \
                     (scout_emit={})",
                    trace.scout_emit
                );
            }
            // The scouting LINK died (not the window): retrying on a dead
            // driver would just spin, so this ends the budget immediately.
            ScoutOutcome::LinkLost(cause) => {
                return Err(io::Error::other(format!(
                    "wz-ap-demo: --scout lost the scouting link: {cause:?}"
                )));
            }
            // Unreachable with `max_iters = None`, and reported rather than
            // silently retried so a future bound cannot turn into a spin.
            ScoutOutcome::IterationLimit => {
                return Err(io::Error::other(
                    "wz-ap-demo: --scout hit an iteration limit it does not set",
                ));
            }
        }
    }
}

/// R311y846 — `--scout-listen`: join the scouting group and ANSWER Scouts, so
/// foreign nodes can discover this one.
///
/// The opposite direction from [`scout_for_peer_locator`] above, and deliberately
/// not folded into it. That function RESOLVES — it is the Initiator's way of
/// learning where to dial, and it returns a locator. This one never returns
/// anything: it makes the node findable and keeps doing so for the process's
/// life. A `--scout` node asks; a `--scout-listen` node is asked.
///
/// `locators` is what the node ADVERTISES, taken from the same
/// `advertised_locator()` seam the linkstate self-flood carries, so a foreign
/// peer that autoconnects to the Hello dials the string wz itself chose. Handing
/// this a locator composed here would recreate exactly the blind spot R311y471
/// opened up: two advertise decisions that agree with each other and not with the
/// wire.
///
/// Returns once the responder is LISTENING; the answering runs on a spawned
/// task. A bind failure is propagated rather than warned, for the reason
/// `--scout-addr` aborts on a malformed value: a node that was told to be
/// discoverable and silently is not has no downstream symptom that names the
/// cause.
#[cfg(feature = "scouting-responder")]
pub(crate) async fn spawn_scouting_responder(
    socket: &crate::args::ScoutSocketArgs,
    policy: &wz::runtime_tokio::policy::SessionPolicy,
    whatami: wz::runtime_tokio::session_glue::WhatAmI,
    zid: &[u8],
    locators: Vec<String>,
) -> io::Result<()> {
    use wz::runtime_tokio::scouting_responder::{
        bind_reply_sockets, serve, ResponderIdentity, ResponderStep, ScoutingResponder,
    };
    use wz::runtime_tokio::UdpDriver;

    let group = socket.socket();
    let driver =
        UdpDriver::bind_multicast(group.ip(), group.port(), socket.as_socket_config(policy))
            .await
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!(
                        "wz-ap-demo: --scout-listen could not join the scouting group {group}: {e}"
                    ),
                )
            })?;
    let identity =
        ResponderIdentity::try_new(whatami, zid.to_vec(), locators.clone()).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("wz-ap-demo: --scout-listen cannot answer: {e}"),
            )
        })?;
    // R2956 — zenoh's zid form, as every zid this binary prints.
    let zid_hex = wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(zid);
    // The socket ACTUALLY joined and the identity ACTUALLY answered with — the
    // y845 discipline. An operator reads this line to find out why nothing is
    // discovering them, and a banner naming the compiled-in default would be the
    // one place that cannot tell them.
    log::info!(
        "wz-ap-demo: SCOUT RESPONDER listening on {group} \
         as {} zid {zid_hex} advertising {:?}",
        whatami.to_str(),
        locators
    );
    if locators.is_empty() {
        // Not an error: upstream tolerates a locator-less Hello on the receiving
        // side and simply does not connect (`orchestrator.rs:1102`). But it is
        // the difference between "findable" and "dialable", and the node that
        // reaches it did so via the unspecified-bind branch above, which already
        // warned about the advertise and not about this consequence.
        log::warn!(
            "wz-ap-demo: --scout-listen advertises NO locator, so a peer that \
             discovers this node still cannot dial it (bind a concrete address)"
        );
    }
    // R2219 — the sockets a Hello may LEAVE from, which are not the socket it
    // arrives on. Upstream elects one per asker out of the unicast sockets it
    // holds on the multicast interfaces (`get_best_match`, zenoh
    // `net/runtime/orchestrator.rs:1113-1134`); the population here is resolved
    // the same way its `get_interfaces` resolves one — the named interface's own
    // addresses when `--scout-iface` names one, and every multicast-capable
    // interface's when it does not.
    let reply_addrs = match socket.interface.as_deref() {
        Some(iface) => wz::runtime_tokio::link_interfaces::unicast_addresses_of_interface(iface)
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "wz-ap-demo: --scout-iface {iface} cannot carry a scouting \
                         reply: {e}"
                    ),
                )
            })?
            .into_iter()
            .filter(|ip| ip.is_ipv4())
            .collect::<Vec<_>>(),
        // `None` here is "could not determine", not "no interface qualifies",
        // and the two must not collapse: the first leaves the reply on the group
        // socket and says so below, the second is a host with nothing to elect.
        None => {
            wz::runtime_tokio::link_interfaces::multicast_interface_addresses().unwrap_or_default()
        }
    };
    let (reply_sockets, refused) = bind_reply_sockets(&reply_addrs).await;
    for (addr, error) in &refused {
        // Not fatal: an address enumerated a moment ago can be gone by the time
        // it is bound, and the remaining interfaces still answer. It is a WARN
        // because the node is then answering fewer askers than the operator's
        // interface list implies.
        log::warn!(
            "wz-ap-demo: --scout-listen could not hold a reply socket on \
             {addr}: {error}"
        );
    }
    let responder = ScoutingResponder::with_reply_sockets(driver, identity, reply_sockets);
    let elected_from = responder.reply_sources();
    if elected_from.is_empty() {
        // The state the responder REPORTS as `ReplySource::Group` on every
        // answer, said once here where an operator will see it: the node is
        // findable, and every Hello leaves whichever interface the group bind
        // landed on rather than the one nearest the asker.
        log::warn!(
            "wz-ap-demo: --scout-listen holds NO unicast reply socket, so every \
             Hello leaves the group socket; on a multi-homed host that is not \
             the interface nearest the asker"
        );
    } else {
        log::info!("wz-ap-demo: SCOUT REPLY SOCKETS {elected_from:?}");
    }
    // NET — scouting is network-tier upkeep, the subsystem zenoh puts its own
    // gossip on (`zenoh/src/net/runtime/mod.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, future)`).
    PartitionedRuntime::NET.spawn(serve(responder, |step| {
        match step {
            ResponderStep::Answered { to, from, bytes } => {
                log::info!("wz-ap-demo: SCOUT ANSWERED {to} from {from:?} ({bytes} byte Hello)");
            }
            // At debug: a busy group carries Scouts for roles this node does not
            // have, and its own echo, on every cycle of every neighbour. The
            // information is kept rather than dropped because "a Scout arrived
            // and was refused" is the diagnosis an unfindable node needs.
            ResponderStep::Ignored { from, why } => {
                log::debug!("wz-ap-demo: scout ignored from {from:?}: {why:?}");
            }
            ResponderStep::SourceUnknown => {
                log::warn!(
                    "wz-ap-demo: a Scout arrived with no source address; \
                     there is nowhere to send the Hello"
                );
            }
            ResponderStep::SendFailed { to, from, error } => {
                log::warn!("wz-ap-demo: could not answer the scout at {to} from {from:?}: {error}");
            }
            ResponderStep::LinkLost { cause } => {
                log::warn!("wz-ap-demo: SCOUT RESPONDER link lost: {cause:?}");
            }
        }
    }));
    Ok(())
}

/// R2141 (open-debt item 223) — `--scout-autoconnect`: keep scouting the group,
/// and post a dial-intent for every responder the policy admits.
///
/// zenoh's `Runtime::autoconnect_all` (`net/runtime/orchestrator.rs`), which is
/// the half of multicast scouting this demo did not have. The other two are
/// beside it: [`scout_for_peer_locator`] RESOLVES one locator and returns, and
/// [`spawn_scouting_responder`] ANSWERS without dialling. This one never returns
/// a value — it makes the node keep finding peers for the process's life.
///
/// # The socket is the SENDING half, not the group-port one
///
/// `UdpDriver::bind_multicast_tx` — an ephemeral local port, no join. That
/// is upstream's `ucast_sock`, the socket its scout sends from and receives the
/// unicast Hello replies on, kept distinct from the wildcard-bound `mcast_sock`
/// its responder reads. Here the split earns something concrete: a peer running
/// `--scout-listen` in the SAME process already holds the group port, and a
/// second socket on it would make which of the two receives a unicast Hello a
/// question about `SO_REUSEPORT` hashing.
///
/// Returns once the socket is bound; the scouting runs on a spawned task. A bind
/// failure is propagated rather than warned, for the reason the responder's is: a
/// node told to autoconnect that silently never scouts has no downstream symptom
/// that names the cause.
#[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
async fn spawn_scouting_autoconnect(
    args: &ScoutAutoconnectArgs,
    snapshot: &wz::runtime_tokio::policy::SessionPolicy,
    zid: &[u8],
    dial_tx: wz::runtime_tokio::accept_loop::DialIntentSender,
) -> io::Result<()> {
    use wz::runtime_tokio::routing_policy::{AutoConnect, Zid};
    use wz::runtime_tokio::scouting_autoconnect::{
        serve_autoconnect, AutoconnectPlan, AutoconnectStep,
    };
    use wz::runtime_tokio::scouting_glue::{HelloList, ScoutParams, ScoutWindow};
    use wz::runtime_tokio::UdpDriver;

    let group = args.socket.socket();
    let mut driver = UdpDriver::bind_multicast_tx(
        group.ip(),
        group.port(),
        args.socket.as_socket_config(snapshot),
    )
    .await
    .map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "wz-ap-demo: --scout-autoconnect could not open a scouting sender for {group}: {e}"
            ),
        )
    })?;

    let policy = AutoConnect::with_strategies(Zid::from_slice(zid), args.matcher, args.strategy);
    let mut window = ScoutWindow::new(ScoutParams {
        // The Scout asks for exactly the roles the policy would dial —
        // `autoconnect.matcher()` is what upstream passes as `Runtime::scout`'s
        // `what` here. Asking for roles this node would refuse anyway is traffic
        // with no consequence, and asking for fewer would hide a peer the policy
        // admits.
        what: role_bits(args.matcher),
        zid: wz::runtime_tokio::session_glue::SessionZid::new(zid).ok(),
        timeout_ms: SCOUT_CYCLE_MS,
        // SURVEY mode. `--scout` sets this because it wants ONE dial target;
        // this plane must see every responder in the window, which is the arm
        // upstream's callback runs in (it returns `Loop::Continue` always).
        exit_on_first: false,
    });
    let mut hellos = HelloList::new();

    // The policy this node ACTUALLY installed, not the default — the R311y845
    // discipline. An operator reads this line to find out what their
    // `autoconnect` / `autoconnect_strategy` resolved to for THIS node's mode.
    log::info!(
        "wz-ap-demo: SCOUT AUTOCONNECT on {group} \
         (roles {}, strategy {}{})",
        role_names(args.matcher),
        args.strategy.to_config_str(),
        if args.strategy.is_target_dependent() {
            ", per-target"
        } else {
            ""
        }
    );

    // NET — the autoconnect driver is the gossip/scouting plane's dialer, the
    // same tier as the responder above.
    PartitionedRuntime::NET.spawn(async move {
        serve_autoconnect(
            &mut driver,
            &mut window,
            &mut hellos,
            &TokioTime::new(),
            AutoconnectPlan {
                policy: &policy,
                dial_tx: &dial_tx,
                // Production is unbounded: the window itself ends each cycle, so
                // an unbounded loop cannot spin.
                max_cycles: None,
                tick_interval_ms: SCOUT_TICK_MS,
            },
            |step: AutoconnectStep| match step {
                AutoconnectStep::Dialing { zid, locators } => {
                    // THE WITNESS LINE. A locator here was decoded out of a
                    // responder's Hello; nothing else in this binary can produce
                    // one, so it cannot be printed by a run that merely parsed
                    // the flag.
                    log::info!(
                        "wz-ap-demo: SCOUT AUTOCONNECT dialing zid {} at {locators:?}",
                        wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&zid)
                    );
                }
                // At debug: a busy group carries a Hello from every neighbour on
                // every cycle, and most of them are roles this node's policy does
                // not admit. Kept rather than dropped because "it answered and I
                // refused it" is the diagnosis a node that connects to nobody
                // needs.
                AutoconnectStep::Skipped { zid, why } => {
                    log::debug!(
                        "wz-ap-demo: scout autoconnect skipped zid {}: {why:?}",
                        wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&zid)
                    );
                }
                AutoconnectStep::Cycle { outcome, peers } => {
                    log::debug!("wz-ap-demo: scout autoconnect cycle {outcome:?}, {peers} peer(s)");
                }
                AutoconnectStep::LinkLost => {
                    log::warn!("wz-ap-demo: SCOUT AUTOCONNECT link lost; no longer discovering");
                }
            },
        )
        .await;
    });
    Ok(())
}

/// The Scout `what` bitmask for a role matcher — the API-form bits
/// (`Router=1 | Peer=2 | Client=4`) the Scout body carries.
///
/// Derived from the matcher rather than fixed, so `--scout-autoconnect router`
/// asks the group for routers and nothing else. `WhatAmIMatcher` has no
/// bits accessor (it answers `matches`), so the bits are rebuilt through the
/// same `to_api` bytes the matcher is built from.
#[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
fn role_bits(matcher: wz::runtime_tokio::routing_policy::WhatAmIMatcher) -> u8 {
    use wz::runtime_tokio::routing_policy::WhatAmI;
    [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .filter(|w| matcher.matches(*w))
        .fold(0u8, |bits, w| bits | w.to_api())
}

/// The matcher as the operator spelled it, for the banner. `none` for the empty
/// set — the same spelling the flag accepts, so the line can be pasted back.
#[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
fn role_names(matcher: wz::runtime_tokio::routing_policy::WhatAmIMatcher) -> String {
    use wz::runtime_tokio::routing_policy::WhatAmI;
    let names: Vec<&str> = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .filter(|w| matcher.matches(*w))
        .map(|w| w.to_str())
        .collect();
    if names.is_empty() {
        String::from("none")
    } else {
        names.join(",")
    }
}

/// Dial ONE `--connect` candidate, returning the link with the offer its open
/// makes. R2948 — split out of [`establish_link`]'s walk so the client connect
/// phase can race candidates on their own schedules; the walk and the phase
/// dial through this one body.
async fn dial_candidate(
    endpoint: &str,
    dial_cfg: &DialConfig,
    offer: SessionOffer,
) -> io::Result<(DialedLink, SessionOffer)> {
    // R2944 — this candidate's own QoS metadata, read before its dial: an
    // unreadable value refuses the candidate, as upstream's establishment
    // refuses it.
    let endpoint_offer = offer_for_connect(offer, endpoint).map_err(|e| {
        let e = io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wz-ap-demo: {endpoint}: {e:?}"),
        );
        log::warn!("wz-ap-demo: unable to connect to {endpoint}: {e}");
        e
    })?;
    match dial_endpoint(endpoint, dial_cfg).await {
        Ok(dialed) => {
            // R311po — log WHICH transport was dialed (the DialedLink variant
            // name). This is the WS legs' witness that a `ws/...` --connect
            // really opened a WebSocket link, not a silent TCP fallback.
            log::info!(
                "wz-ap-demo: connected to {endpoint} over {} transport",
                dialed.transport_name()
            );
            Ok((dialed, endpoint_offer))
        }
        Err(e) => {
            log::warn!("wz-ap-demo: unable to connect to {endpoint}: {e}");
            Err(e)
        }
    }
}

/// Dial or accept this run's one link, returning it with the offer its open
/// must make.
///
/// R2944 — the offer comes back because a DIALLED link's QoS metadata is the
/// metadata of the endpoint that opened, and only this function knows which
/// of the `--connect` candidates that was (`offer_for_connect`). An accepted
/// link declares nothing of its own, as upstream's TCP acceptor does, so the
/// acceptor's offer returns unchanged.
async fn establish_link(
    role: &Role,
    tuning: &TransportTuning,
    offer: SessionOffer,
) -> io::Result<(DialedLink, SessionOffer)> {
    let link_defaults = &tuning.link_defaults;
    match role {
        Role::Acceptor {
            listen,
            tls_cert,
            tls_key,
            quic_cert,
            quic_key,
            // The SHM offer is staged at the OPEN, not at the link accept.
            shm: _,
        } => {
            // R311pu/pv — delegate to the library accept seam (symmetric to the
            // Initiator's dial_endpoint), dissolving the inline TcpListener::bind.
            // accept_bound logs the "listening on" / "accepted peer" lines the
            // round-trip test waits on. R311y375/y401 — a `tls/...` / `quic/...`
            // --listen threads its `--<scheme>-cert` / `--<scheme>-key` into the
            // matching `AcceptConfig` server-cert slot (the accept mirror of the
            // Initiator's `--<scheme>-ca` -> DialConfig); every cert-free acceptor
            // (tcp/ws/udp) takes the default.
            // The one-shot listen asks no client for a certificate: `--tls-mtls` is the
            // mesh run-modes' (refused here by `main`).
            let accept_cfg =
                build_accept_config(tls_cert, tls_key, &None, quic_cert, quic_key, link_defaults)?;
            Ok((accept_endpoint(listen, &accept_cfg).await?, offer))
        }
        Role::Initiator {
            connect,
            tls_ca,
            tls_connect,
            quic_ca,
            ..
        } => {
            // R311pw — `reconnect` is ignored here: `establish_link` runs the
            // one-shot dial only. The reconnect-Initiator lifecycle dials inside
            // the supervisor (which re-dials on loss), so `run_demo` routes it
            // away from `establish_link` entirely (it never reaches this arm).
            // R311y365/y366 — a `tls/...` / `quic/...` --connect threads its
            // `--tls-ca` / `--quic-ca` root-CA into the matching `DialConfig` slot;
            // every cert-free transport takes the default.
            let dial_cfg = build_dial_config(tls_ca, tls_connect, quic_ca, tuning)?;
            // R2099 (open-debt item 512, the `connect/endpoints` residue) — try
            // EVERY candidate in order and take the first that opens, which is
            // upstream's client: `connect_peers_single_link`
            // (`zenoh/src/net/runtime/orchestrator.rs:346-369`) loops the
            // configured slice, returns on the first `peer_connector` that
            // succeeds, and fails with "Unable to connect to any of {:?}!" only
            // when none did. Before this round wz's client took `connect[0]` and
            // the rest of the list reached nothing while the key read APPLIED.
            //
            // The LAST error is what surfaces, not the first: an operator whose
            // whole list is unreachable is told about the endpoint the node gave
            // up on, and every attempt is logged as it fails, so a list that
            // succeeded on its third member still shows the two that did not.
            let mut last: Option<io::Error> = None;
            for endpoint in connect {
                match dial_candidate(endpoint, &dial_cfg, offer).await {
                    Ok(dialed) => return Ok(dialed),
                    Err(e) => last = Some(e),
                }
            }
            Err(last.unwrap_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "wz-ap-demo: --connect named no endpoint to dial",
                )
            }))
        }
    }
}

/// Step 3 — install the observer-side callbacks that run BEFORE
/// `drive_session` starts: the three Remote* registries. The outbound
/// Query's pending entry is not here: `--query` asks through
/// `Session::query`, which registers it ([`query_task`]). The local
/// Session-side handles (Subscriber / Queryable / LivelinessSubscriber)
/// belong to [`install_session_handles`]; that split keeps each sub-fn
/// focused on one registry layer.
///
/// R235 — `observer` is `Arc<Mutex<ApplicationLayerObserver>>`. The
/// callback installs in this function run inside one lock scope so
/// the init phase incurs a single lock+drop; the drive_session
/// loop and any background `Session::publish` callers take the lock
/// on each dispatch / loopback fire (mutex contention is negligible
/// — the critical section is the per-event fan-out which is
/// already the serial bottleneck in the registry model).
///
/// An install a registry's observer list refuses (its quota is stated by the
/// observer's creator) ends the run with that refusal: the run asked for the
/// log line and would not print it.
fn install_observer_callbacks(
    observer: &Arc<wz::runtime_tokio::sync::PlainMutex<ApplicationLayerObserver>>,
    remote_log_spec: &RemoteLogSpec,
) -> io::Result<()> {
    let mut observer_lock = observer.lock().expect("observer mutex poisoned");

    // R307.5 — every observer-callback log line below routes through
    // `log::info!` (env_logger) rather than `eprintln!` so that all
    // stderr writes flow through a SINGLE writer + lock discipline.
    // Pre-R307.5, the wz-ap-demo binary mixed `eprintln!` (direct
    // stderr) with `log::info!` (env_logger) writes; an empirically
    // observed ~5% Layer E flake (e.g. R307 30-trial measurement at
    // trial 19) traced to a stderr-interleave between the
    // LIVELINESS-SAMPLE callback's `eprintln!` and a concurrent
    // env_logger record, producing a line like
    // `wz-ap-demo: LIVELINESS SAMPLE wz-ap-demo: LIVELINESS SAMPLE DELETE ...`
    // that defeated the integration tests' substring search. Routing
    // every callback log line through `log::info!` collapses both
    // writers onto the same env_logger Mutex<BufferWriter> + the
    // env_logger record format `[<ts> INFO <module>] <message>` is a
    // strict superset of the prior bare line — integration test
    // substring searches still match because the original text appears
    // verbatim after the env_logger prefix.
    if remote_log_spec.on_remote_subscriber {
        observer_lock.with_app(|app_half| {
            app_half
                .remote_subscribers
                .on_subscriber_declared(|decl| {
                    log::info!(
                        "wz-ap-demo: REMOTE SUBSCRIBER DECLARED id={} keyexpr='{}'",
                        decl.id(),
                        decl.keyexpr(),
                    );
                })
                .map_err(io::Error::other)
        })?;
        observer_lock.with_app(|app_half| {
            app_half
                .remote_subscribers
                .on_subscriber_undeclared(|id| {
                    log::info!("wz-ap-demo: REMOTE SUBSCRIBER UNDECLARED id={id}");
                })
                .map_err(io::Error::other)
        })?;
    }
    if remote_log_spec.on_remote_queryable {
        observer_lock.with_app(|app_half| {
            app_half
                .remote_queryables
                .on_queryable_declared(|decl| {
                    log::info!(
                        "wz-ap-demo: REMOTE QUERYABLE DECLARED id={} keyexpr='{}'",
                        decl.id(),
                        decl.keyexpr(),
                    );
                })
                .map_err(io::Error::other)
        })?;
        observer_lock.with_app(|app_half| {
            app_half
                .remote_queryables
                .on_queryable_undeclared(|id| {
                    log::info!("wz-ap-demo: REMOTE QUERYABLE UNDECLARED id={id}");
                })
                .map_err(io::Error::other)
        })?;
    }
    if remote_log_spec.on_remote_liveliness {
        observer_lock.with_app(|app_half| {
            app_half
                .liveliness
                .on_token_declared(|decl| {
                    log::info!(
                        "wz-ap-demo: REMOTE TOKEN DECLARED id={} keyexpr='{}'",
                        decl.id(),
                        decl.keyexpr(),
                    );
                })
                .map_err(io::Error::other)
        })?;
        observer_lock.with_app(|app_half| {
            app_half
                .liveliness
                .on_token_undeclared(|id| {
                    log::info!("wz-ap-demo: REMOTE TOKEN UNDECLARED id={id}");
                })
                .map_err(io::Error::other)
        })?;
    }
    // observer_lock drops here; subsequent users (drive_session
    // dispatch closure, Session::publish loopback branch) re-lock
    // per-event.
    Ok(())
}

/// Step 4 (Session-handle half) — register the local subscriber /
/// queryable / liveliness-subscriber via the
/// `Session::declare_subscriber` / `declare_queryable` /
/// `declare_liveliness_subscriber` RAII handle API (R245 / R246 /
/// R280 surface). Handles are bundled into [`SessionHandles`]
/// because `run_demo` needs to keep all three alive until after the
/// drive_session loop ends — early Drop would unregister the
/// callback or emit the retraction wire frame too soon.
///
/// R249 timing rationale: `drive_session` has not yet started at
/// this call site, so the registration ordering requirement
/// ("register before drive_session starts so z_put echo during
/// handshake routes through the subscriber") from the R121c-3
/// observation is preserved.
///
/// R283 — the outbound Interest emit during
/// `declare_liveliness_subscriber` is best-effort against the
/// pre-Established state; the wz session FSM holds the wire emit
/// until Established for the same SN-window reason as
/// `send_declare_*`, so a buffered Interest can race the Establish
/// transition without dropping. The R283 Established gate landed
/// on `declare_liveliness_subscriber_aliased` only; the non-aliased
/// entry point used here remains best-effort. Uniform extension of
/// the gate across the non-aliased declare_* surface is the R284
/// carry.
fn install_session_handles(
    session: &TokioSession,
    key: Option<String>,
    declare_spec: &DeclareEmitSpec,
    queryable_spec: Option<QueryableSpec>,
    matching_publisher_keyexpr: Option<&str>,
    // R2578 — `--matching-poll`. A separate `bool` rather than a second
    // keyexpr: both knobs hang off the SAME publisher, and giving the poll its
    // own keyexpr parameter would let the two drift to different literals while
    // the field doc says they cannot.
    matching_poll: bool,
    // R2578 — whether `--matching-log` asked for the LISTENER. The keyexpr above
    // now means "declare a publisher", which either knob wants; this is what
    // still means "and watch it", which only one does.
    matching_listener_wanted: bool,
) -> SessionHandles {
    // R311y442 — the four declare-side knobs arrive as the `DeclareEmitSpec`
    // bundle rather than as four positional arguments. `--advanced-subscribe` +
    // `--history-max` would have pushed this signature to eight parameters; the
    // bundle is the shape the rest of the file already uses (`PublisherSpec`,
    // `QueryRoleSpec`, `RemoteLogSpec`) and it takes the count DOWN, not up.
    let liveliness_subscriber_keyexpr = declare_spec.liveliness_subscriber_keyexpr.as_slice();
    let liveliness_subscriber_history = declare_spec.liveliness_subscriber_history;
    let liveliness_subscribe_on_sample = declare_spec.liveliness_subscriber_on_sample.as_deref();
    let advanced_subscriber_keyexpr = declare_spec.advanced_subscriber_keyexpr.as_deref();
    // R311y449 — the three `#[cfg_attr(not(feature = "advanced"),
    // allow(unused_variables))]` attributes that sat on the next three bindings
    // are GONE. The `advanced`-OFF INERT report below consumes all five under
    // that cfg, so they suppressed nothing — while disarming the very compiler
    // gate R311y448's rationale leaned on. Measured then: dropping `history_max=`,
    // `history_max_age=` or `recovery=` from that line still BUILT, and only the
    // test caught it; y448 had measured `recovery_periodic_ms` alone (unattributed,
    // so a hard error) and generalized from one field to five. Without the
    // attributes, deleting ANY of the five is an `unused_variables` error under
    // `[workspace.lints.rust] warnings = "deny"` — the claim is now true as
    // stated rather than true of two fifths of its subject.
    let advanced_history_max = declare_spec.advanced_history_max;
    let advanced_history_max_age = declare_spec.advanced_history_max_age;
    let advanced_recovery = declare_spec.advanced_recovery;
    let advanced_recovery_heartbeat = declare_spec.advanced_recovery_heartbeat;
    let advanced_recovery_periodic_ms = declare_spec.advanced_recovery_periodic_ms;
    // One reading of the five for the lines either engine prints (`advanced_lines`).
    let advanced_asked = crate::advanced_lines::SubscriberAsked {
        history_max: advanced_history_max,
        history_max_age: advanced_history_max_age,
        recovery: advanced_recovery,
        recovery_heartbeat: advanced_recovery_heartbeat,
        recovery_periodic_ms: advanced_recovery_periodic_ms,
    };
    let subscriber = key.and_then(|filter| {
        let key_for_callback = filter.clone();
        // R311ou — `--key` now declares a ROUTED subscriber: register the local
        // callback AND emit `Declare(DeclSubscriber)` so a router (e.g. zenohd)
        // routes matching Pushes back to this session. The keyexpr was
        // R300-validated at argv parse time (main.rs adds --key to the eager
        // outbound gate), so the only residual reject here is an over-capacity
        // keyexpr / transport-down — log and skip rather than abort the demo
        // (a rejected declare rolls back its local registration, so `None` is
        // the correct "no subscriber" outcome).
        let declared = session.declare_subscriber(
            filter.clone(),
            SubscribeOptions::default(),
            move |sample| {
                // R311gb-2b — the registry delivers `&SampleRef<'_>` (the
                // sink seam accessor contract); read keyexpr / kind /
                // payload through the accessor methods. R222 had already
                // collapsed the prior `match push.keyexpr.body` tagged-union
                // arm extraction, so the call site stays a flat read.
                log::info!(
                    "wz-ap-demo: SUBSCRIBER FIRED filter='{}' keyexpr='{}' kind={:?} payload_len={}",
                    key_for_callback,
                    sample.keyexpr,
                    sample.kind,
                    sample.payload.len(),
                );
            },
        );
        match declared {
            Ok(sub) => {
                log::info!(
                    "wz-ap-demo: DECLARED ROUTED SUBSCRIBER id={} keyexpr='{filter}'",
                    sub.id().as_u64(),
                );
                Some(sub)
            }
            Err(e) => {
                log::warn!("wz-ap-demo: SUBSCRIBER declare rejected for keyexpr='{filter}': {e}");
                None
            }
        }
    });

    // R311y791 — ONE subscriber per `--liveliness-subscribe` occurrence, all on
    // this single session and in argv order, so the handles drop together at
    // `run_demo` scope exactly as the single one did.
    //
    // The ORDER is what a caller can rely on, and the SLOT INDEX is what the
    // log line carries, because the interesting case is the LATER subscriber:
    // against a zenoh router the second CURRENT token interest from one face is
    // answered with the id the router already used for that resource
    // (upstream reuses its per-face token id,
    // `zenoh/src/net/routing/hat/router/token.rs` @ `router_tokens`),
    // so wz's first-declaration-wins guard drops that reply and everything the
    // later subscriber sees comes from the R311y790 local replay.
    // R311y791 — `--liveliness-subscribe-on-sample <keyexpr>`: the LATE
    // subscriber, declared from inside the first subscriber's callback the
    // moment a `Put` proves this session already knows a token.
    //
    // The trigger is an OBSERVABLE, not a sleep, and that is the whole point:
    // the precondition this flag exists to create is "the registry already
    // holds the token", and a timer would leave "the token was late" and "the
    // replay did nothing" looking identical from the sample side — the same
    // reason the interop fixture gates pico on its own declaration banner.
    //
    // Declaring a subscriber from inside a liveliness callback is SAFE by
    // construction and not a liberty taken here: R311lg made the sample plane
    // ride the deferred-fire queue precisely so the callback runs OUTSIDE the
    // observer lock and may re-enter any observer-locking session API. This is
    // that guarantee's first use in the demo.
    let late_liveliness: Arc<Mutex<Vec<LivelinessSubscriber>>> = Arc::new(Mutex::new(Vec::new()));
    let liveliness_subscribers: Vec<_> = liveliness_subscriber_keyexpr
        .iter()
        .enumerate()
        .map(|(slot, filter)| {
            let owned_filter = filter.to_string();
            let key_for_callback = owned_filter.clone();
            // Only slot 0 carries the late-declare trigger: the flag names ONE
            // extra subscriber, so arming every slot would make the count depend
            // on which sample happened to land first.
            let on_sample_keyexpr = if slot == 0 {
                liveliness_subscribe_on_sample.map(|s| s.to_string())
            } else {
                None
            };
            let late_sink = late_liveliness.clone();
            let session_for_late = session.clone();
            // R311q — declare_liveliness_subscriber now returns
            // `Result<LivelinessSubscriber, LivelinessSubscriberAliasError>`
            // for surface parity with the aliased entry point. wz-ap-demo
            // builds with default features (liveliness-subscriber ON), so
            // the only Err variant the caller can hit here is
            // `FeatureDisabled` — impossible on this build. `.expect` is
            // the textbook shape because a panic at this site would
            // indicate a default-features misconfiguration, which is a
            // build-system bug rather than a runtime condition.
            // R311ph — `#[non_exhaustive]` LivelinessSubscriberOptions can't be
            // built with literal syntax outside its crate; set the public `history`
            // field on the default instead. `history = true` (--liveliness-subscribe-history)
            // makes the subscriber order-independent of token declare time.
            let mut liveliness_options = LivelinessSubscriberOptions::default();
            liveliness_options.history = liveliness_subscriber_history;
            session
                .declare_liveliness_subscriber(
                    owned_filter,
                    liveliness_options,
                    move |sample: LivelinessSample<'_>| {
                        let kind_str = match sample.kind {
                            LivelinessSampleKind::Put => "PUT",
                            LivelinessSampleKind::Delete => "DELETE",
                        };
                        // R311y791 — `slot=` is APPENDED, never spliced into the
                        // middle. Four fixtures match this line, two of them on
                        // the exact string through `token_id=N`; a slot inserted
                        // before that point renames the log line for all of them.
                        log::info!(
                            "wz-ap-demo: LIVELINESS SAMPLE {} filter='{}' keyexpr='{}' \
                         token_id={} slot={}",
                            kind_str,
                            key_for_callback,
                            sample.keyexpr,
                            sample.token_id,
                            slot,
                        );
                        // The late declare fires ONCE, on the first Put. A Delete
                        // proves the opposite of the precondition (the token is
                        // gone), so it must not arm it.
                        if sample.kind != LivelinessSampleKind::Put {
                            return;
                        }
                        let Some(late_keyexpr) = on_sample_keyexpr.as_ref() else {
                            return;
                        };
                        let mut held = late_sink.lock().expect("late liveliness handle mutex");
                        if !held.is_empty() {
                            return;
                        }
                        let mut late_options = LivelinessSubscriberOptions::default();
                        late_options.history = true;
                        let late_filter_for_log = late_keyexpr.clone();
                        match session_for_late.declare_liveliness_subscriber(
                            late_keyexpr.clone(),
                            late_options,
                            move |late: LivelinessSample<'_>| {
                                let late_kind = match late.kind {
                                    LivelinessSampleKind::Put => "PUT",
                                    LivelinessSampleKind::Delete => "DELETE",
                                };
                                // Same shape as its siblings, `slot=late` in the
                                // slot position -- one line format, one parser.
                                log::info!(
                                    "wz-ap-demo: LIVELINESS SAMPLE {} filter='{}' keyexpr='{}' \
                                 token_id={} slot=late",
                                    late_kind,
                                    late_filter_for_log,
                                    late.keyexpr,
                                    late.token_id,
                                );
                            },
                        ) {
                            Ok(handle) => {
                                held.push(handle);
                                log::info!(
                                    "wz-ap-demo: LATE LIVELINESS SUBSCRIBER declared on '{}' \
                                 (triggered by a PUT on '{}')",
                                    late_keyexpr,
                                    sample.keyexpr,
                                );
                            }
                            Err(e) => log::warn!(
                                "wz-ap-demo: late liveliness subscriber declare rejected for \
                             keyexpr='{late_keyexpr}': {e}"
                            ),
                        }
                    },
                )
                .expect("liveliness-subscriber feature is ON in wz-ap-demo default build")
        })
        .collect();

    let queryable = queryable_spec.and_then(|spec| {
        let QueryableSpec {
            keyexpr: pattern,
            reply: reply_mode,
            complete: declared_complete,
        } = spec;
        let pattern_for_callback = pattern.clone();
        let pattern_for_log = pattern.clone();
        // R311ow — `--queryable` now declares a ROUTED queryable: register the
        // local reply callback AND emit `Declare(DeclQueryable)` so a router
        // (e.g. zenohd) routes matching Query requests to this session. The
        // keyexpr was R300-validated at argv parse time (main.rs adds
        // --queryable to the eager outbound gate), so the only residual reject
        // here is an over-capacity keyexpr / transport-down — log and skip
        // rather than abort the demo (a rejected declare rolls back its local
        // registration, so `None` is the correct "no queryable" outcome).
        //
        // R311gb-3b — declare_queryable hands the handler the seam contracts
        // (&QueryRef<'_>, &mut dyn ReplyOut); rid + keyexpr are read from the
        // query (its record is their SSOT) rather than the reply sink.
        // R311y798 — `--queryable-complete` rides the SAME declaration that
        // stamps the wire `QueryableInfo` ext, so the local dispatch table and
        // the bytes a peer reads cannot disagree about this queryable's
        // completeness. Default `false` matches zenoh's builder and pico's
        // `_Z_QUERYABLE_COMPLETE_DEFAULT`, at which value pico omits the ext
        // entirely — so a run without the flag puts the same bytes on the wire
        // it always did.
        let declared = session.declare_queryable(
            pattern,
            QueryableOptions::default().with_complete(declared_complete),
            move |query, responder| {
                // R311y481 — the answer arm. `send_err` is signature-stable but
                // its emit is gated `query-reply-err` (`query.rs`'s ReplyOut impl
                // stages it only under the cfg), so an OFF build answers
                // NOTHING here rather than degrading to the OK arm — which is what
                // makes a foreign witness of the ERR line bind to the atom's own
                // code instead of to this dispatch.
                //
                // The log line is emitted AFTER the send in both arms and names
                // which arm ran, so a fixture can tell "wz never fired" from "wz
                // fired and the Reply did not decode" — the two failures a single
                // missing witness line otherwise conflates.
                let arm = match &reply_mode {
                    QueryableReply::Ok { text, keyexprs } if keyexprs.is_empty() => {
                        let _ = responder.send(wz::runtime_tokio::query_sink::AnswerParts::put(
                            text.as_bytes(),
                        ));
                        format!("reply='{text}'")
                    }
                    // `--reply-keyexpr`: one reply per named key, each verdict
                    // logged on its own line so a fixture reads WHICH key the
                    // responder refused, not merely how many replies arrived.
                    QueryableReply::Ok { text, keyexprs } => {
                        for key in keyexprs {
                            match responder.send(wz::runtime_tokio::query_sink::AnswerParts::keyed(
                                key,
                                text.as_bytes(),
                            )) {
                                Ok(()) => log::info!(
                                    "wz-ap-demo: QUERYABLE REPLY ADMITTED keyexpr='{key}'"
                                ),
                                Err(e) => log::info!(
                                    "wz-ap-demo: QUERYABLE REPLY REFUSED keyexpr='{key}': {e}"
                                ),
                            }
                        }
                        format!("reply='{text}' under {} key(s)", keyexprs.len())
                    }
                    QueryableReply::Err(text) => {
                        let _ = responder.send_err(wz::runtime_tokio::query_sink::ErrParts::new(
                            /*encoding_id=*/ None,
                            /*schema=*/ None,
                            text.as_bytes(),
                        ));
                        format!("reply-err='{text}'")
                    }
                };
                log::info!(
                    "wz-ap-demo: QUERYABLE FIRED pattern='{}' rid={} keyexpr='{}' {arm}",
                    pattern_for_callback,
                    query.rid,
                    query.keyexpr,
                );
            },
        );
        match declared {
            Ok(q) => {
                log::info!(
                    "wz-ap-demo: DECLARED ROUTED QUERYABLE id={} keyexpr='{pattern_for_log}'",
                    q.id().as_u64(),
                );
                Some(q)
            }
            Err(e) => {
                log::warn!(
                    "wz-ap-demo: QUERYABLE declare rejected for keyexpr='{pattern_for_log}': {e}"
                );
                None
            }
        }
    });

    // `--matching-log`. Installed PRE-DRIVE so the `true` it reports is the
    // edge the remote's `DeclSubscriber` drives: a listener installed after
    // that declare has been dispatched reports `true` at registration instead
    // (pico's fire-before-insert), which says the publisher matches but not
    // that the transition was observed.
    let (publisher, matching_listener) = match matching_publisher_keyexpr {
        // R2578 — the publisher is declared for EITHER knob, but the listener
        // only for `--matching-log`. MEASURED, and it is why this arm is split:
        // the first cut routed `--matching-poll` through the same
        // `Some(keyexpr)` and so silently installed a matching listener too,
        // whose own Interest then answered the poll. The poll leg passed with
        // the publisher's declare-time ask removed entirely -- a witness that
        // proved nothing, caught only because the demo's own log carried
        // `DECLARED MATCHING LISTENER` in a run that never asked for one.
        Some(keyexpr) if !matching_listener_wanted => (
            Some(session.declare_publisher(keyexpr, PublishOptions::default())),
            None,
        ),
        Some(keyexpr) => {
            let publisher = session.declare_publisher(keyexpr, PublishOptions::default());
            let keyexpr_for_log = keyexpr.to_string();
            match publisher.declare_matching_listener(move |status| {
                log::info!(
                    "wz-ap-demo: MATCHING STATUS keyexpr='{keyexpr_for_log}' matching={}",
                    status.matching,
                );
            }) {
                Ok(listener) => {
                    log::info!(
                        "wz-ap-demo: DECLARED MATCHING LISTENER keyexpr='{keyexpr}' \
                         (transition-only; a remote Decl/UndeclSubscriber drives each edge)"
                    );
                    (Some(publisher), Some(listener))
                }
                // The `session-matching`-OFF arm. Loud on purpose: this is the
                // anti-vacuity twin, and a test that greps for MATCHING STATUS
                // must be able to tell "the feature is off" from "the transition
                // never happened".
                Err(e) => {
                    log::warn!(
                        "wz-ap-demo: MATCHING LISTENER declare rejected for \
                         keyexpr='{keyexpr}': {e:?}"
                    );
                    (Some(publisher), None)
                }
            }
        }
        None => (None, None),
    };

    // R2578 — `--matching-poll`: the COLD-ASK half. The listener above reports
    // transitions a remote causes; this reads what a caller asking cold would
    // see, which is the half §5.4's residual named and which no fixture has ever
    // driven.
    //
    // The task owns a CLONE, deliberately: since R2577 a clone takes its own
    // reference on the keyexpr's SUBSCRIBERS Interest and its `Drop` releases
    // one, so the ask lives exactly as long as the poll does. Handing the task
    // the only handle would have made `SessionHandles` stop holding the ask.
    let matching_poll_handle = match (&publisher, matching_poll) {
        (Some(pubr), true) => Some(PartitionedRuntime::APPLICATION.spawn(
            crate::tasks::matching_poll_task(pubr.clone(), session.actions().clone()),
        )),
        _ => None,
    };

    // R311y775 — `--querier-matching-log`, the QUERYABLE-plane twin of the block
    // above. PRE-DRIVE for the identical reason, and a SEPARATE handle pair
    // because it watches a different registry (`RemoteQueryableRegistry`) behind
    // a different feature (`declare-queryable`).
    //
    // Its log lines are deliberately DISTINCT from the publisher's ("QUERIER
    // MATCHING ..."), not a shared prefix: a fixture that greps `MATCHING STATUS`
    // must not be satisfiable by the other plane's transition, or a run proving
    // one would read as proving both.
    let (querier, querier_matching_listener) =
        match declare_spec.querier_matching_log_keyexpr.as_deref() {
            Some(keyexpr) => {
                let querier = session.declare_querier(keyexpr, QueryOptions::default());
                let keyexpr_for_log = keyexpr.to_string();
                match querier.declare_matching_listener(move |status| {
                    log::info!(
                    "wz-ap-demo: QUERIER MATCHING STATUS keyexpr='{keyexpr_for_log}' matching={}",
                    status.matching,
                );
                }) {
                    Ok(listener) => {
                        log::info!(
                            "wz-ap-demo: DECLARED QUERIER MATCHING LISTENER keyexpr='{keyexpr}' \
                         (transition-only; a remote Decl/UndeclQueryable drives each edge)"
                        );
                        (Some(querier), Some(listener))
                    }
                    // The anti-vacuity arm, loud for the same reason as the publisher
                    // side: a fixture must be able to tell "the feature is off" from
                    // "the transition never happened".
                    Err(e) => {
                        log::warn!(
                            "wz-ap-demo: QUERIER MATCHING LISTENER declare rejected for \
                         keyexpr='{keyexpr}': {e:?}"
                        );
                        (Some(querier), None)
                    }
                }
            }
            None => (None, None),
        };

    // R311y798 — `--querier-matching-all-complete`, the AllComplete TWIN of the
    // block above. Same keyexpr, same session, same instant; the ONLY thing that
    // differs is `QueryTarget::AllComplete` on the options, which switches the
    // matching predicate from "some peer queryable INTERSECTS" to "some COMPLETE
    // queryable INCLUDES" (zenoh `api/querier.rs:225` picks the same
    // discriminant; pico `api.c:1843-1844` the same bool).
    //
    // Declared alongside rather than instead, because the fixture needs both
    // verdicts about ONE declaration at ONE moment. Two demo processes could not
    // give that: they would see two different declarations.
    //
    // The prefix is `QUERIER ALLCOMPLETE MATCHING STATUS`, which neither
    // contains nor is contained by the plain querier's `QUERIER MATCHING STATUS`
    // — so a grep for either cannot be satisfied by the other, which is the
    // separation the whole fixture rests on.
    let (querier_all_complete, querier_all_complete_listener) = match declare_spec
        .querier_matching_log_keyexpr
        .as_deref()
        .filter(|_| declare_spec.querier_matching_all_complete)
    {
        Some(keyexpr) => {
            let querier = session.declare_querier(
                keyexpr,
                QueryOptions::default().with_target(QueryTarget::AllComplete),
            );
            let keyexpr_for_log = keyexpr.to_string();
            match querier.declare_matching_listener(move |status| {
                log::info!(
                    "wz-ap-demo: QUERIER ALLCOMPLETE MATCHING STATUS keyexpr='{keyexpr_for_log}' \
                     matching={}",
                    status.matching,
                );
            }) {
                Ok(listener) => {
                    log::info!(
                        "wz-ap-demo: DECLARED QUERIER ALLCOMPLETE MATCHING LISTENER \
                         keyexpr='{keyexpr}' (target=AllComplete; only a COMPLETE queryable \
                         whose keyexpr INCLUDES this one can raise it)"
                    );
                    (Some(querier), Some(listener))
                }
                // The anti-vacuity arm, loud for the same reason as its two
                // siblings: a fixture must be able to tell "the feature is off"
                // from "the transition never happened".
                Err(e) => {
                    log::warn!(
                        "wz-ap-demo: QUERIER ALLCOMPLETE MATCHING LISTENER declare rejected for \
                         keyexpr='{keyexpr}': {e:?}"
                    );
                    (Some(querier), None)
                }
            }
        }
        None => (None, None),
    };

    // R311y442 — `--advanced-subscribe`. Declared PRE-DRIVE for a reason the
    // plain subscriber does not have: the startup history GET goes out as part of
    // the declare, so declaring it after drive_session started would race the very
    // publishers whose cache it exists to drain.
    #[cfg(feature = "advanced")]
    let advanced_subscriber = advanced_subscriber_keyexpr.map(|filter| {
        let owned_filter = filter.to_string();
        let key_for_sample = owned_filter.clone();
        let key_for_miss = owned_filter.clone();
        let mut history = HistoryConfig::new();
        if let Some(max) = advanced_history_max {
            history = history.max_samples(max);
        }
        if let Some(age) = advanced_history_max_age {
            history = history.max_age(age);
        }
        // R311y443 — history is applied unconditionally (an unset `--history-max`
        // / `--history-max-age` pair leaves `HistoryConfig` at its defaults), but
        // recovery is a separate opt-in, exactly as upstream keeps `.history()`
        // and `.recovery()` separate builder methods.
        let mut options = AdvancedSubscriberOptions::new().with_history(history);
        if advanced_recovery {
            // R311y444 — the heartbeat trigger is ADDITIVE: sample-driven cannot be
            // switched off (it is implied by recovering at all), so this arms a
            // second way for the same GET to be issued, not a different one.
            // R311y447 / R2617 — the two triggers are EXCLUSIVE and the type now
            // says so, so this is one choice rather than an accumulation.
            // `RecoveryConfig<false>::with_heartbeat()` and
            // `::with_periodic_queries()` each consume self and return
            // `RecoveryConfig<true>`, mirroring upstream, whose heartbeat callback
            // relies on the exclusion ("API does not allow both"). The previous
            // shape armed the heartbeat and then ADDED the periodic on top, which
            // the comment here called independent flags while noting that the legs
            // arm exactly one; the pair is now refused at the flag layer in
            // `main.rs`, so reaching this code with both set is impossible.
            //
            // Fully qualified `Duration` rather than a file-level `use`: this sits
            // behind `#[cfg(feature = "advanced")]`, so an import would be unused
            // on the feature-off build and trip -D warnings there.
            let recovery = if advanced_recovery_heartbeat {
                RecoveryConfig::new().with_heartbeat()
            } else if let Some(ms) = advanced_recovery_periodic_ms {
                RecoveryConfig::new().with_periodic_queries(std::time::Duration::from_millis(ms))
            } else {
                RecoveryConfig::new()
            };
            options = options.with_recovery(recovery);
        }
        // R2814 — the seeded form: the startup history GET can flush a hole
        // inside the declare, and the `ADVANCED MISS` line must report it.
        let declared = AdvancedSubscriber::declare_with_options_and_miss_listener(
            session,
            owned_filter,
            options,
            move |sample| {
                // The payload is logged as text, not just a length: the history
                // assertion is a BYTE-EXACTNESS claim about what a foreign
                // zenoh-ext cache replayed, and a length alone cannot carry it.
                log::info!(
                    "{}",
                    crate::advanced_lines::sample(
                        &key_for_sample,
                        &sample.keyexpr,
                        &sample.payload
                    )
                );
            },
            move |miss| {
                log::info!("{}", crate::advanced_lines::miss(&key_for_miss, miss.nb()));
            },
        );
        match declared {
            Ok(sub) => {
                // R311y544 — `recovery_heartbeat=` echoes the ARGV FLAG, so it
                // reports what was asked for and not what was built. The
                // subscriber degrades its heartbeat channel silently when the
                // derived keyexpr is refused, and for months every fixture that
                // "checked heartbeat was on" was reading this echo. The
                // OUTCOME is appended here, at the END of the line so no
                // existing substring assertion moves
                // (`feedback_extend_a_log_line_at_the_end`).
                log::info!(
                    "{}",
                    crate::advanced_lines::subscriber_declared(
                        filter,
                        &advanced_asked,
                        sub.heartbeat_channel_is_live()
                    )
                );
                Some(sub)
            }
            Err(e) => {
                log::warn!(
                    "wz-ap-demo: ADVANCED SUBSCRIBER declare rejected for keyexpr='{filter}': {e:?}"
                );
                None
            }
        }
    });

    // The `advanced`-OFF arm. Loud for the same reason as the matching-listener
    // twin above: a leg that greps for ADVANCED SAMPLE must be able to tell "the
    // demo was built without the feature" from "the history replies never came",
    // and those two are the exact pair this round exists to distinguish.
    #[cfg(not(feature = "advanced"))]
    if let Some(filter) = advanced_subscriber_keyexpr {
        log::warn!(
            "{}",
            crate::advanced_lines::subscriber_inert(filter, &advanced_asked)
        );
    }

    SessionHandles {
        _subscriber: subscriber,
        _liveliness_subscribers: liveliness_subscribers,
        _late_liveliness_subscribers: late_liveliness,
        _queryable: queryable,
        _publisher: publisher,
        _matching_listener: matching_listener,
        _matching_poll_handle: matching_poll_handle,
        _querier: querier,
        _querier_matching_listener: querier_matching_listener,
        _querier_all_complete: querier_all_complete,
        _querier_all_complete_matching_listener: querier_all_complete_listener,
        #[cfg(feature = "advanced")]
        _advanced_subscriber: advanced_subscriber.flatten(),
    }
}

/// Step 4a — spawn the three Established-gated background tasks
/// (publisher / query / declare). The actual gate-wait + emission
/// bodies live in [`crate::tasks`]; this function decides which
/// tasks to spawn based on the per-CLI specs and wires up the
/// shared `session_clock` (R263 epoch invariant).
///
/// R277 — when the caller requested `--declare-token <keyexpr>`,
/// allocate a `oneshot::channel::<LivelinessToken>` so `declare_task`
/// can hand the resulting RAII handle back to `run_demo`. Holding
/// the token at `run_demo` scope is the textbook cross-task
/// lifetime — the peer keeps the liveliness declaration alive for
/// as long as this demo holds the handle, and the explicit drop in
/// the teardown phase guarantees the retraction frame is enqueued
/// while the writer task is still draining (R277 + R278 + R284
/// ordering invariant).
/// R311y442 — the four per-task specs, bundled. `--advanced-publish` would have
/// been the eighth positional argument to [`spawn_background_tasks`]; grouping
/// the specs that already travel together takes the signature DOWN to five and
/// matches how the declare side is already passed (one [`DeclareEmitSpec`]).
struct BackgroundTaskSpecs {
    publisher: Option<PublisherSpec>,
    query: Option<QueryEmitSpec>,
    /// How `query`'s answers are reported and waited for; read only when
    /// `query` is set.
    query_answers: QueryAnswerLog,
    liveliness_get: Option<LivelinessGetSpec>,
    advanced_publish: Option<crate::args::AdvancedPublishSpec>,
    group_join: Option<crate::args::GroupJoinSpec>,
}

fn spawn_background_tasks(
    session: &TokioSession,
    specs: BackgroundTaskSpecs,
    session_clock: TokioTime,
    long_lived: bool,
) -> SpawnedTasks {
    let BackgroundTaskSpecs {
        publisher: publisher_spec,
        query: query_spec,
        query_answers,
        liveliness_get: liveliness_get_spec,
        advanced_publish: advanced_publish_spec,
        group_join: group_join_spec,
    } = specs;
    let publisher_handle = publisher_spec.map(|spec| {
        let session_for_publisher = session.clone();
        // APPLICATION — the demo's own workload, which is exactly what that
        // subsystem names. The four handles below share the classification.
        PartitionedRuntime::APPLICATION.spawn(publisher_task(
            session_for_publisher,
            spec,
            session_clock,
            long_lived,
        ))
    });

    let query_handle = query_spec.map(|spec| {
        let session_for_query = session.clone();
        PartitionedRuntime::APPLICATION.spawn(query_task(
            session_for_query,
            spec,
            query_answers,
            session_clock,
        ))
    });

    let liveliness_get_handle = liveliness_get_spec.map(|spec| {
        let session_for_get = session.clone();
        PartitionedRuntime::APPLICATION.spawn(liveliness_get_task(
            session_for_get,
            spec,
            session_clock,
        ))
    });

    // R311y442 — the advanced publisher declares INSIDE its task (the heartbeat
    // beacon needs a live runtime), so unlike the other declares it cannot move
    // pre-drive into `install_session_handles`.
    #[cfg(feature = "advanced")]
    let advanced_publisher_handle = advanced_publish_spec.map(|spec| {
        let session_for_advanced = session.clone();
        PartitionedRuntime::APPLICATION.spawn(crate::tasks::advanced_publisher_task(
            session_for_advanced,
            spec,
            session_clock,
        ))
    });
    // R311y445 — the group-join task. Same shape as the advanced publisher: it
    // declares inside the task because `Group::join` spawns the lease watchdog.
    #[cfg(feature = "group")]
    let group_join_handle = group_join_spec.map(|spec| {
        let session_for_group = session.clone();
        PartitionedRuntime::APPLICATION.spawn(crate::tasks::group_join_task(
            session_for_group,
            spec,
            session_clock,
        ))
    });
    // The `group`-OFF arm, loud for the same reason as the advanced twins: a leg
    // that greps for the join marker must be able to tell "built without the
    // feature" from "the foreign peer never saw the member".
    #[cfg(not(feature = "group"))]
    if let Some(spec) = group_join_spec {
        log::warn!(
            "wz-ap-demo: --group-join='{}' is INERT (built without the `group` \
             feature); no group will be joined. Also ignored: member_id='{}' \
             lease_secs={:?}",
            spec.group,
            spec.member_id,
            spec.lease_secs,
        );
    }
    // The `advanced`-OFF arm, loud for the same reason as the subscriber twin.
    #[cfg(not(feature = "advanced"))]
    if let Some(spec) = advanced_publish_spec {
        log::warn!("{}", crate::advanced_lines::publisher_inert(&spec));
    }

    // R311ot — no declare_task: all outbound declares (subscriber / queryable /
    // token) are emitted synchronously pre-drive in `run_demo`, so there is no
    // longer a background declare task to spawn.
    SpawnedTasks {
        publisher_handle,
        query_handle,
        liveliness_get_handle,
        #[cfg(feature = "advanced")]
        advanced_publisher_handle,
        #[cfg(feature = "group")]
        group_join_handle,
    }
}

/// R311pw — the demo's session-drive source, forked by lifecycle mode.
/// `OneShot` (Acceptor, or Initiator without `--reconnect`) drives the FSM
/// once to terminal; `Reconnect` (Initiator `--reconnect`) drives the
/// long-lived [`ReconnectingSession`] supervisor, which re-dials + replays the
/// declaration cache on link loss. Both expose the surviving
/// [`SessionLinkActions`] bundle that the steady-state machinery
/// (observer / session / handles / tasks / sweep) and the R292 teardown chain
/// are built over, so only the OPEN and the DRIVE fork — the ~250 lines
/// between them stay mode-agnostic.
///
/// Both variants are boxed: `OpenedSession` embeds the FSM engine (≥256 bytes)
/// and `ReconnectingSession` embeds a whole `OpenedSession` plus more, so an
/// unboxed enum would carry the larger variant's footprint on every value
/// (clippy `large_enum_variant`); boxing keeps `DriveSource` pointer-sized.
enum DriveSource {
    OneShot(Box<OpenedSession>),
    Reconnect(Box<ReconnectingSession>),
}

impl DriveSource {
    /// The surviving actions bundle — the half both modes build the
    /// steady-state Session / handles / tasks over (and the teardown drops).
    fn actions(&self) -> &Arc<SessionLinkActions> {
        match self {
            DriveSource::OneShot(opened) => &opened.actions,
            DriveSource::Reconnect(recon) => recon.actions(),
        }
    }
}

/// R311py — race a drive future against the graceful-shutdown signal: the SSOT
/// for the demo's shutdown-cancel semantics, shared by both [`DriveSource`]
/// arms (the open fork's `actions()` SSOT extended to the drive fork's cancel
/// shell). Returns `Some(outcome)` when the drive terminated on its own, `None`
/// when shutdown cancelled it — dropping the drive future mid-iteration, which
/// is cancel-safe on teardown: the engine/driver live in the caller's frame
/// (not the future), and on shutdown the link is torn down so a dropped partial
/// read loses nothing. `noun` names the drive in the cancel log. The writer
/// task stays alive past cancellation so the R292 teardown can drain Close +
/// UndeclToken + tail frames.
async fn race_against_shutdown<O>(
    drive: impl std::future::Future<Output = O>,
    noun: &str,
) -> Option<O> {
    tokio::select! {
        o = drive => Some(o),
        _ = shutdown_signal() => {
            log::info!(
                "wz-ap-demo: shutdown signal received; halting {noun} \
                 (writer task remains alive to drain Close + UndeclToken + tail frames)"
            );
            None
        }
    }
}

/// R311y435 — build the Initiator's [`SessionOffer`] from the presence flags.
///
/// This function is where the demo's "a flag whose atom was not built is INERT"
/// contract lives, and it is the ONLY place it lives. `args.rs` keeps the CLI
/// surface feature-uniform on purpose — the same flags parse in every build — so
/// a capability this binary cannot provide must be dropped from the offer HERE,
/// before the library sees it. The library layer is deliberately strict about
/// the same input (`SessionLinkActions::apply_offer` returns
/// `UnsupportedCapability` rather than downgrading), because a library caller who
/// asked for a wire form and did not get it has no CLI banner to warn them.
///
/// R311y435 also DELETED the `--lowlatency --compression` rejection this
/// replaced. R311y434 had already established the pair is legal upstream — on a
/// lean link the negotiated wrap is inert, in wz as in zenoh — and left the
/// rejection standing only because `session_open` had one entrypoint per MODE
/// and none staged both offers. `initiate_and_open_session_with_offer` takes the
/// SET, so that reason is gone and the guard went with it.
///
/// R2087 (open-debt item 506) — `qos` joins the argument list, and it is the
/// argument that makes this function fallible. The other three are independent
/// booleans; `qos` and `lowlatency` are the two halves of ONE exclusive choice
/// (`TransportMode`), so a both-on input has no representation to be built into.
/// Answering it by picking a winner is exactly the silent-drop this function
/// exists to refuse, so it is refused instead — see [`exclusive_modes`].
pub(crate) fn initiator_offer(
    qos: bool,
    lowlatency: bool,
    #[allow(unused)] compression: bool,
    #[allow(unused)] shm: bool,
) -> Result<SessionOffer, &'static str> {
    exclusive_modes(qos, lowlatency)?;
    #[allow(unused_mut)]
    let mut offer = SessionOffer::universal();
    #[cfg(feature = "transport-qos")]
    if qos {
        offer = offer.with_mode(wz::runtime_tokio::session_open::TransportMode::Qos);
    }
    #[cfg(feature = "transport-lowlatency")]
    if lowlatency {
        offer = offer.with_mode(wz::runtime_tokio::session_open::TransportMode::LowLatency);
    }
    #[cfg(feature = "session-extcompression")]
    if compression {
        offer = offer.with_compression(true);
    }
    // R311y505 — the SHM establishment capability (UNIT ext 0x2), staged on the
    // same seam as its two siblings so all three compose.
    #[cfg(feature = "session-extshm")]
    if shm {
        offer = offer.with_shm(true);
    }
    Ok(offer)
}

/// R2095 (open-debt item 513) — the MESH run-modes' offer: what every face a
/// `--peer` / `--router-hat` node opens puts on its handshake.
///
/// The item this closes was not that the mesh offered the WRONG capabilities —
/// it offered NONE. `peer_loop`'s dial went out through the bare open, so
/// `--qos`, `--lowlatency`, `--compression`, `--shm` and every stock config key
/// that expands into one of them settled into booleans no InitSyn ever read.
/// The gap was invisible for as long as a `mode: "peer"` document expanded to
/// `--connect` (the single-session initiator, which does build an offer); it
/// surfaced the round `mode` began selecting the run-mode.
///
/// It delegates to [`initiator_offer`] rather than re-deriving the set, because
/// that function is where "a flag whose atom was not built is INERT" lives and
/// where the qos x lowlatency refusal lives. R2944 — it no longer adds a
/// node-wide QoS band: a link's band is its endpoint's, staged at each dial
/// (`session_open::offer_for_endpoint`).
///
/// Gated on the two MESH run-modes: its only caller is `main`'s
/// `mesh_dial_offer`, which those arms own. [`initiator_offer`] below stays
/// ungated — the single-session initiator is in every build.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn mesh_offer(
    qos: bool,
    lowlatency: bool,
    compression: bool,
    shm: bool,
) -> Result<SessionOffer, &'static str> {
    initiator_offer(qos, lowlatency, compression, shm)
}

/// R2087 — the qos x lowlatency exclusivity, as ONE predicate this binary reads
/// from two places: the argv parse (which exits before dialling anything) and
/// [`initiator_offer`] (which is the seam the library sees).
///
/// It is deliberately FEATURE-INDEPENDENT. `--qos` on a build without
/// `transport-qos` is inert, so a lean build could accept the contradictory
/// command line and run — but what the operator ASKED for is contradictory
/// either way, and answering it with a session is worse than refusing it. zenoh
/// makes the same call at `io/zenoh-transport/src/unicast/manager.rs:264-265`
/// (`'qos' and 'lowlatency' options are incompatible`), which is a runtime bail
/// on the configuration and not on what got compiled in.
///
/// The message names the FLAGS rather than the modes because both callers reach
/// it from a command line; the stock-config reader states the same rule in its
/// own vocabulary (`zenoh_config.rs`, "qos and lowlatency are mutually
/// exclusive"), one layer earlier, on the file it read.
pub(crate) fn exclusive_modes(qos: bool, lowlatency: bool) -> Result<(), &'static str> {
    if qos && lowlatency {
        return Err(
            "--qos and --lowlatency are mutually exclusive (zenoh bails on the \
             pair at unicast/manager.rs:264; a session offers ONE transport mode)",
        );
    }
    Ok(())
}

/// R311y505 — the ACCEPT-side offer. Only SHM is staged here: `lowlatency` and
/// `compression` are initiator-only in this demo (their doc comments say so), and
/// widening them would change what every existing acceptor lane puts on the wire.
///
/// Returns `SessionOffer::universal()` when the flag is off or `session-extshm` is
/// unbuilt, which is exactly what `accept_and_open_session` passes — so the
/// acceptor path is unchanged for every caller that does not ask for SHM.
fn acceptor_offer(#[allow(unused)] shm: bool) -> SessionOffer {
    #[allow(unused_mut)]
    let mut offer = SessionOffer::universal();
    #[cfg(feature = "session-extshm")]
    if shm {
        offer = offer.with_shm(true);
    }
    offer
}

/// Open a one-shot Initiator session with `offer` staged.
///
/// One call for every combination: the per-mode match this replaced could not
/// express two offers at once, which is exactly why the demo used to reject
/// `--lowlatency --compression`.
///
/// `south_partition` is set before the first wire byte, as a mesh node sets it
/// on each session it opens: the session's Open then announces the bound the
/// partition gives the remote, and a remote the rules refuse fails the
/// handshake, which is upstream's client (`zenoh/src/net/runtime/mod.rs` @
/// `move |p| region::compute_transient_bound_of(&p, &config)`).
///
/// `timeouts` hold the handshake to the client's open bound
/// (`DialConfig::handshake_timeouts`), so that bound and not a shorter window
/// is what gives a silent peer up.
async fn open_initiator_with_offer(
    offer: SessionOffer,
    dialed: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    south_partition: wz::runtime_tokio::region_partition::SouthPartition,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError> {
    initiate_and_open_session_with_staging(
        dialed,
        params,
        offer,
        move |actions| {
            actions.set_south_partition(south_partition);
            Ok(())
        },
        clock,
        None,
        DEFAULT_OPEN_TICK_MS,
        timeouts,
    )
    .await
}

/// A one-shot client's dial and open, run as upstream's client
/// startup connect phase.
///
/// One attempt is the dial AND the handshake, because that is upstream's unit:
/// `open_transport_unicast` both connects and opens, and it is what
/// `peers_connector_retry` re-attempts. The loop is the runtime's
/// [`drive_phase`], the same one the mesh arms run, so the budget and the
/// schedule cannot mean one thing here and another there.
///
/// `exit_on_failure` is not read: upstream's client connect
/// (`connect_peers_single_link`) never reads it, and a client that did not
/// connect has nothing to come up as.
///
/// A phase that made ONE attempt returns that attempt's error untouched, so a
/// client on the default budget fails exactly as it did before this phase
/// existed.
async fn open_initiator_in_connect_phase(
    role: &Role,
    tuning: &TransportTuning,
    offer: SessionOffer,
    params: SessionInitParams,
    clock: TokioTime,
    phase: PhasePolicy,
    schedule: RetryPolicy,
) -> io::Result<OpenedSession> {
    let Role::Initiator {
        connect,
        tls_ca,
        tls_connect,
        quic_ca,
        south_partition,
        ..
    } = role
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wz-ap-demo: the connect phase runs for a --connect client only",
        ));
    };
    if connect.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wz-ap-demo: --connect named no endpoint to dial",
        ));
    }
    let dial_cfg = build_dial_config(tls_ca, tls_connect, quic_ca, tuning)?;
    // R2948 — each candidate on its own schedule: `connect/retry` with the
    // endpoint's `#retry_period_*` tail on top, raced by the runtime's
    // `drive_connect_phase` as upstream's single-link connect races them.
    let scheduled: Vec<(String, RetryPolicy)> = connect
        .iter()
        .map(|e| (e.clone(), endpoint_schedule(schedule, e)))
        .collect();
    let dial_cfg = &dial_cfg;
    let outcome = drive_connect_phase(phase.budget, &scheduled, |endpoint, attempt| {
        let params = params.clone();
        // Every attempt is a new session, and each one carries the partition.
        let south_partition = south_partition.clone();
        async move {
            if attempt > 1 {
                log::info!("wz-ap-demo: connect attempt {attempt} to {endpoint}");
            }
            // The dial and the handshake are one open, held to
            // `transport/unicast/open_timeout` as upstream's `open_transport_unicast` is.
            let open = async {
                let (dialed, offer) = dial_candidate(endpoint, dial_cfg, offer)
                    .await
                    .map_err(OpenError::Dial)?;
                open_initiator_with_offer(
                    offer,
                    dialed,
                    params,
                    clock,
                    south_partition,
                    dial_cfg.handshake_timeouts(),
                )
                .await
            };
            match open_within(dial_cfg.open_timeout, open).await {
                Ok(opened) => Ok(opened),
                // A dial that failed reports its own error, as it did before the bound.
                Err(OpenError::Dial(e)) => Err(e),
                Err(e) => Err(io::Error::other(format!(
                    "wz-ap-demo: session open failed: {e:?}"
                ))),
            }
        }
    })
    .await;
    outcome.map_err(|failed| match failed.last {
        Some(last) if failed.attempts == 1 => last,
        Some(last) => io::Error::new(
            last.kind(),
            format!(
                "{last} (the connect phase gave up after {} attempts)",
                failed.attempts
            ),
        ),
        None => io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "wz-ap-demo: the connect phase's budget ran out during attempt {}",
                failed.attempts
            ),
        ),
    })
}

/// R2158 (open-debt item 230) — the CLIENT reconnect supervisor's re-dial
/// schedule: zenoh's `connect/retry` SURFACE over pico's constant DEFAULT.
///
/// # Item 230's verdict, and why it was wrong
///
/// The item called this a DIVERGENCE decision rather than a fix: `retry_period`
/// declares this supervisor's parity target to be pico's CONSTANT delay, while
/// `connect/retry` is zenoh's exponential backoff, so feeding the key here would
/// be choosing one upstream over the other and must not happen quietly.
///
/// Both premises are true and the conclusion does not follow. Pico's constant is
/// not a different SCHEDULE from zenoh's — it is a POINT in zenoh's parameter
/// space. Upstream's `ConnectionRetryConf` is three fields
/// (`commons/zenoh-config/src/connection_retry.rs:31-37`), and pico's literal
/// `_z_fut_fn_result_wake_up_after(1000)` (`src/net/session.c`
/// `_z_client_reopen_task_fn`) is `{ period_init_ms: 1000, period_max_ms: 0,
/// period_increase_factor: 1.0 }` — which is exactly
/// [`RetryPolicy::constant(1000)`](wz::runtime_tokio::retry_period::RetryPolicy::constant),
/// pinned as code by `the_pico_constant_is_a_point_in_zenohs_parameter_space`
/// below. `retry_period`'s own module doc had already written the rule this
/// follows: the two DEFAULTS differ, the SCHEDULE is one implementation.
///
/// So there is no parity to trade. The SURFACE is zenoh's and the DEFAULT is
/// pico's, and a node that replaces both implementations gets a knob either one
/// of them has.
///
/// # The narrow question the item left, and its answer
///
/// What a document that OMITS the section means for a client is a real decision,
/// and it is decided by what the node replaces: this supervisor's atom is
/// `Z_FEATURE_AUTO_RECONNECT`, so its unconfigured behaviour stays pico's
/// constant. A configured schedule wins; an absent one changes nothing. That is
/// the whole of it, and it is here as a function with a control pair rather than
/// as a sentence, because a sentence is not a gate (open-debt item 530).
///
/// `max_attempts` is carried from [`ReconnectPolicy::default`] rather than
/// restated, so pico's unbounded shape has ONE home. Upstream's FOURTH retry
/// field, `exit_on_failure`, is deliberately not read: it is a process-lifecycle
/// decision (open-debt item 229), which is the same reason `RetryPolicy` itself
/// excludes it.
pub(crate) fn client_reconnect_policy(
    configured: Option<wz::runtime_tokio::retry_period::RetryPolicy>,
) -> ReconnectPolicy {
    match configured {
        Some(retry) => ReconnectPolicy {
            retry_delay_ms: retry.period_init_ms,
            period_max_ms: retry.period_max_ms,
            period_increase_factor: retry.period_increase_factor,
            ..ReconnectPolicy::default()
        },
        None => ReconnectPolicy::default(),
    }
}

/// The prefix of the line [`describe_reconnect_schedule`] renders, pinned as a
/// constant because the binary test greps for it: an absent line and a renamed
/// one look identical to a `contains`.
pub(crate) const RECONNECT_SCHEDULE_LINE: &str = "RECONNECT SCHEDULE";

/// R2158 (open-debt item 230) — DERIVE, ANNOUNCE, SUPERVISE, in that order and
/// in one place.
///
/// A free function rather than three lines inside `run_demo`'s reconnect arm,
/// and the reason is what watches it: the binary leg
/// (`tests/reconnect_retry_schedule_binary.rs`) reads the ANNOUNCE and infers
/// what the supervisor was handed. That inference is sound exactly while the
/// two read ONE binding with no other policy value in scope, which is what this
/// body guarantees and a longer arm could not.
async fn supervise_reconnect(
    connect: &str,
    params: SessionInitParams,
    dial_config: DialConfig,
    clock: TokioTime,
    connect_retry: Option<wz::runtime_tokio::retry_period::RetryPolicy>,
) -> Result<ReconnectingSession, OpenError> {
    let policy = client_reconnect_policy(connect_retry);
    log::info!(
        "wz-ap-demo: {}",
        describe_reconnect_schedule(policy, connect_retry.is_some())
    );
    reconnect_endpoint(
        connect,
        params,
        dial_config,
        clock,
        policy,
        // Production passes no per-connection iteration cap: the supervised
        // client runs until the shutdown signal cancels the drive future.
        None,
        DEFAULT_OPEN_TICK_MS,
    )
    .await
}

/// R2376 (open-debt item 15, `session-reconnect`) — give a supervised client
/// the RE-SCOUTING reopen plan when its endpoint was discovered.
///
/// The socket is joined HERE rather than reused from
/// [`scout_for_peer_locator`], and that is a deliberate cost: the discovery
/// socket is bound, used and dropped before `run_demo` is entered, so
/// threading it through would make the one-shot `--scout` path carry a handle
/// only the supervised path can use. Joining once more at the point of need
/// keeps the two paths independent, and a join that fails here is reported as
/// what it is — the plan cannot be installed — rather than silently leaving the
/// client on the re-dial branch it was meant to leave.
///
/// A no-op without a plan (`--connect`), which is pico's other branch.
#[cfg(feature = "scouting-active")]
async fn install_rescout_plan(
    recon: &mut ReconnectingSession,
    rescout: Option<&crate::args::RescoutPlan>,
    policy: &wz::runtime_tokio::policy::SessionPolicy,
    clock: TokioTime,
) -> io::Result<()> {
    use wz::runtime_tokio::reconnect_scout::ScoutedGroup;
    use wz::runtime_tokio::scouting_glue::ScoutParams;

    let Some(plan) = rescout else {
        return Ok(());
    };
    let group = plan.socket.socket();
    let driver = wz::runtime_tokio::UdpDriver::bind_multicast(
        group.ip(),
        group.port(),
        plan.socket.as_socket_config(policy),
    )
    .await
    .map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "wz-ap-demo: --scout --reconnect could not hold the scouting \
                 group {group} for re-scouting: {e}"
            ),
        )
    })?;
    recon.set_targets(std::sync::Arc::new(ScoutedGroup::new(
        driver,
        ScoutParams {
            what: SCOUT_WHAT,
            zid: wz::runtime_tokio::session_glue::SessionZid::new(&plan.zid).ok(),
            timeout_ms: SCOUT_CYCLE_MS,
            // Overwritten to `true` by `ScoutedGroup::new` (pico's
            // `_z_locators_by_scout` passes `true`); named here so the value
            // this path intends is visible beside the others.
            exit_on_first: true,
        },
        clock,
        SCOUT_TICK_MS,
        group.to_string(),
    )));
    log::info!(
        "wz-ap-demo: reconnect plan = re-scout {group} \
         (a link loss scouts the group again, then dials every locator the \
          answering Hello advertised)"
    );
    Ok(())
}

/// The `scouting-active`-less build cannot install a plan: scouting is what the
/// plan DOES. `--scout` is already refused at argv there
/// (`resolve_scouted_locator`), so `None` is the only value this arm should
/// ever see and the common case is a plain no-op.
///
/// A plan that arrives anyway is REFUSED, loudly, naming the group it could not
/// hold — it is not passed over. The silent alternative is the exact defect this
/// round removes, one level up: a client that believes it will re-scout, running
/// on a build that will re-dial one address forever, with no line saying which
/// of the two it got. The `--scout` guard and this feature agreeing is an
/// invariant, and an invariant with no failure path is an assumption.
#[cfg(not(feature = "scouting-active"))]
async fn install_rescout_plan(
    _recon: &mut ReconnectingSession,
    rescout: Option<&crate::args::RescoutPlan>,
    _policy: &wz::runtime_tokio::policy::SessionPolicy,
    _clock: TokioTime,
) -> io::Result<()> {
    let Some(plan) = rescout else {
        return Ok(());
    };
    // The operator's own `--scout-addr`, NOT a resolved group: the resolver
    // (`ScoutSocketArgs::socket`) is `scouting-active`-gated too, so this arm
    // does not name the default it would have joined. Reporting what was GIVEN
    // is the honest half, and it is the half that identifies the invocation to
    // fix.
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "wz-ap-demo: a re-scouting reconnect plan (--scout-addr {}, zid {}) \
             needs the `scouting-active` feature; this build cannot scout, so \
             the supervisor would silently re-dial one address instead \
             (build: cargo build -p wz-ap-demo --features scouting-active)",
            plan.socket.address.map_or_else(
                || String::from("<default group>"),
                |group| group.to_string()
            ),
            wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&plan.zid)
        ),
    ))
}

/// R2158 — the line that makes a silently-defaulted schedule impossible to
/// mistake for a configured one.
///
/// `parse_connect_retry`'s own doc names the failure this closes: "the node
/// runs, dials, reconnects, and paces itself by a cadence the operator did not
/// ask for and no log line contradicts". This is that log line, and it names the
/// SOURCE as well as the numbers — the two runs it has to separate differ in
/// where the schedule came from, not only in its digits.
///
/// Rendered from the RESOLVED policy, so it reports what the supervisor is
/// handed rather than what the file said.
pub(crate) fn describe_reconnect_schedule(policy: ReconnectPolicy, configured: bool) -> String {
    format!(
        "{RECONNECT_SCHEDULE_LINE} init={}ms max={}ms factor={} source={}",
        policy.retry_delay_ms,
        policy.period_max_ms,
        policy.period_increase_factor,
        if configured {
            "connect/retry"
        } else {
            "pico-default"
        }
    )
}

/// Demo orchestration entry point. Invoked by `fn main` after argv
/// parsing has been validated and the spec bundles
/// ([`DeclareEmitSpec`], [`RemoteLogSpec`], [`ReplyConsumerSpec`],
/// [`QueryRoleSpec`]) have been assembled. The body is a thin
/// assembly of the six sub-fns above plus the drive_session loop
/// and the R292 teardown typestate chain.
///
/// Teardown ordering invariant (R277 + R278 + R284, compile-time
/// enforced by the `teardown` module since R292). After
/// drive_session_until_terminal returns or shutdown_signal fires,
/// the seven-step teardown runs as the `TeardownInitial ->
/// TasksJoined -> TokenDropped -> CloseEmitted -> ActionsDropped
/// -> WriterDrained` typestate chain. Each step consumes its
/// predecessor by value, so the only path from `TeardownInitial`
/// to `WriterDrained` is the canonical order; per-step rationale
/// (sweep abort, 200ms task join, LivelinessToken Drop emits
/// UndeclToken before the Close frame so the peer observes the
/// retraction before the teardown handshake, Arc drop drains the
/// writer-task sender clones, 50ms tail drain) lives in the
/// per-state doc-comments in `crate::teardown`.
///
/// Reverse order of the UndeclToken / Close steps regresses
/// `wz_liveliness_subscriber_round_trip_against_wz_acceptor` (peer
/// terminates on Close before processing the trailing UndeclToken);
/// the typestate signature makes that reorder a type error.
///
/// R311y435 — this doc block is RE-BOUND, not new. R311y433 inserted
/// `enum InitiatorOffer` between it and `run_demo`, silently making it the
/// enum's doc; removing that enum here would have deleted the teardown
/// invariant along with it. The insertion-strands-attributes hazard is only
/// visible in the rendered docs, never at the diff.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_demo(
    role: Role,
    key: Option<String>,
    publisher_spec: Option<PublisherSpec>,
    query_role_spec: QueryRoleSpec,
    declare_spec: DeclareEmitSpec,
    remote_log_spec: RemoteLogSpec,
    reply_log_spec: ReplyConsumerSpec,
    zid: Vec<u8>,
    tuning: TransportTuning,
    timestamping: crate::args::NodeTimestamping,
    // R2158 (open-debt item 230) — `--connect-retry` / the file's
    // `connect/retry`, for the `--reconnect` supervisor. `Option` and not a
    // resolved `RetryPolicy`, because "the operator said nothing" and "the
    // operator asked for zenoh's defaults" are DIFFERENT here and only this
    // type can tell them apart: the first resolves to pico's constant
    // ([`client_reconnect_policy`]), the second to what it names. The
    // `--peer` / `--router-hat` arms in `main` collapse the same `Option` to
    // `RetryPolicy::ZENOH_DEFAULT` instead, which is the right answer THERE
    // for the mirrored reason -- their parity target is zenoh's
    // `peer_connector_retry`.
    connect_retry: Option<wz::runtime_tokio::retry_period::RetryPolicy>,
    // `--connect-timeout` / the file's `connect/timeout_ms`, for a
    // one-shot `--connect` client's startup connect phase. `None` is the
    // client default, one attempt.
    connect_timeout: Option<PhaseBudget>,
    // `--scout-listen` on the `--connect` client: the socket the
    // client's Scout responder joins. `None` is the run without one.
    #[cfg(feature = "scouting-responder")] scout_listen: Option<crate::args::ScoutSocketArgs>,
    // `--config-queryable` on a single-session run: the admin space this
    // session hosts. `main` refuses it in a build that compiles no host, so a
    // `Some` reaches here only where one exists.
    admin_host: Option<crate::args::SessionAdminSpec>,
) -> io::Result<()> {
    let QueryRoleSpec {
        queryable: queryable_spec,
        query: query_spec,
        liveliness_get: liveliness_get_spec,
    } = query_role_spec;

    // ── Step 1+2: link setup + open, FORKED by lifecycle mode (R311pw).
    //          Acceptor and one-shot Initiator dial/accept ONCE via
    //          establish_link, then open via the library helpers (R311fc).
    //          The reconnect Initiator (`--connect --reconnect`) instead hands
    //          its `--connect` locator to `open_session_with_reconnect`, which
    //          OWNS the dial (it re-dials + replays the declaration cache on
    //          link loss), so it skips establish_link. Both yield a
    //          `DriveSource` exposing the surviving actions bundle steps 3-5
    //          build over.
    //
    //          Handshake is wall-clock bounded by the SCXML handshake timers
    //          (Initiator init_ack/open_ack 2s + link.open_timeout 5s; Acceptor
    //          accepting.inactivity_timeout 1s); production cap = None +
    //          DEFAULT_OPEN_TICK_MS.
    //
    // R294/R263 — `session_clock` is the single shared monotonic epoch threaded
    // into the open helper, install_observer_callbacks, Session::new, the drive
    // loop, and sweep_task (TokioTime is Copy, so every copy is the same epoch).
    let session_clock = TokioTime::new();
    // R2885 (open-debt item 825) — `zid` is the node's identity, resolved once
    // in `main` (the configured `--zid`, else a random one) and shared with the
    // Scout frame and the advanced publisher, so all three name one node.
    #[cfg(feature = "scouting-responder")]
    let scout_zid = zid.clone();
    let params = demo_session_init_params(role.node_kind(), zid, &tuning)?;
    // R2112 (open-debt items 102 + 210) — the role this node ANNOUNCES, read
    // off the params BEFORE they are moved into whichever open path this
    // lifecycle mode takes. It is the role `timestamping.enabled` resolves
    // against, and reading it here rather than restating `role.node_kind()`'s
    // mapping keeps one answer: `demo_session_init_params` owns that mapping.
    let node_whatami = params.whatami;
    // R311q1 — the long-lived (reconnect) lifecycle drives a PERIODIC publisher
    // that re-arms emission across reconnects (data-plane continuity past a
    // sever), vs the default one-shot finite burst. Derived from the role so
    // "an acceptor publishes long-lived" stays unrepresentable (the reconnect
    // flag lives only on the Initiator variant).
    let long_lived = matches!(
        &role,
        Role::Initiator {
            reconnect: true,
            ..
        }
    );
    let drive_src = match &role {
        // R311pw — reconnect Initiator: the supervisor owns the dial. Reuse the
        // library `plan_endpoint` connect-string classifier (scheme-less `tcp/`
        // convenience included), then narrow to the reconnectable subset via
        // `ReconnectLocator::try_from` (a `serial/...` --connect is rejected
        // here with NotReconnectable — pico AUTO_RECONNECT is IP-family only).
        Role::Initiator {
            connect,
            reconnect: true,
            rescout,
            ..
        } => {
            // R311py — one library seam owns the `--connect` string →
            // ReconnectingSession orchestration (parse + narrow-to-reconnectable
            // + supervised open), symmetric with the one-shot `dial_endpoint`.
            // Long-lived lifecycle: per-connection cap = None (run until the
            // shutdown signal cancels the drive future); pico-default retry
            // policy. Cert-free transports take DialConfig::default; a `tls/`
            // reconnect would thread its config here (out of demo scope). A
            // non-reconnectable `--connect` (serial/...) surfaces as a typed
            // OpenError::NotReconnectable inside the {e:?}.
            //
            // R2099 (open-debt item 512) — the retry-supervised client uses the
            // FIRST candidate ONLY, and that is upstream's behaviour rather than
            // a wz shortcut: `connect_peers_single_link`
            // (`zenoh/src/net/runtime/orchestrator.rs:346-369`) walks the list
            // only on its no-retry branch; when a retry schedule is configured it
            // calls `peer_connector_retry(endpoint)` on the first endpoint and
            // RETURNS, so the remaining members are never tried. `--reconnect` is
            // that branch. The extra members are named in a warning rather than
            // dropped in silence — the whole subject of item 512 is a list whose
            // tail went nowhere without anyone saying so.
            //
            // Not reachable from `--config`: the expansion's CLIENT arm emits
            // `--connect` and never `--reconnect`, so a stock document's list
            // takes the one-shot fall-through path below.
            let primary = connect.first().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "wz-ap-demo: --connect named no endpoint to dial",
                )
            })?;
            if connect.len() > 1 {
                log::warn!(
                    "wz-ap-demo: --reconnect supervises the FIRST --connect \
                     endpoint ({primary}); the other {} are not tried (zenoh's \
                     retry branch does the same)",
                    connect.len() - 1
                );
            }
            // R2158 (open-debt item 230) — the schedule reaches the supervisor.
            // Until this round this call read `ReconnectPolicy::default()` and
            // the whole `connect/retry` surface stopped at the `--peer` /
            // `--router-hat` arms, so a client's re-dial cadence was the one
            // thing in this binary a config file could not reach. Resolution
            // and announce live in `supervise_reconnect`, which is where they
            // are watchable.
            // R2592 — the reconnecting client's dial config carries the node's
            // per-link-kind socket config, built by the one dial builder. Its
            // root-CA slots stay empty, as the default this replaced left them:
            // threading `--tls-ca` into a reconnecting dial is a separate
            // question this round does not answer.
            // R2948 — the FIRST open runs upstream's client startup connect
            // phase too: `connect/timeout_ms` decides whether it re-dials, as it
            // does for a one-shot client. The supervisor's schedule governs the
            // re-dials after an established link is lost, which is a different
            // event; `connect/retry` paces both, as upstream's one block does.
            let first_open_phase = PhasePolicy {
                budget: connect_timeout.unwrap_or(PhasePolicy::CONNECT_CLIENT_DEFAULT.budget),
                ..PhasePolicy::CONNECT_CLIENT_DEFAULT
            };
            let first_open_schedule = [(
                primary.clone(),
                endpoint_schedule(connect_retry.unwrap_or(RetryPolicy::ZENOH_DEFAULT), primary),
            )];
            let dial_tuning = &tuning;
            let mut recon = drive_connect_phase(
                first_open_phase.budget,
                &first_open_schedule,
                |endpoint, attempt| {
                    let params = params.clone();
                    async move {
                        if attempt > 1 {
                            log::info!("wz-ap-demo: connect attempt {attempt} to {endpoint}");
                        }
                        let dial_config = build_dial_config(
                            &None,
                            &crate::args::TlsConnectIdentity::default(),
                            &None,
                            dial_tuning,
                        )
                        .map_err(|e| e.to_string())?;
                        supervise_reconnect(
                            endpoint,
                            params,
                            dial_config,
                            session_clock,
                            connect_retry,
                        )
                        .await
                        .map_err(|e| format!("{e:?}"))
                    }
                },
            )
            .await
            .map_err(|failed| {
                io::Error::other(format!(
                    "wz-ap-demo: reconnect session open failed: {}",
                    failed
                        .last
                        .unwrap_or_else(|| String::from("the connect budget ran out"))
                ))
            })?;
            // R2376 (open-debt item 15) — a DISCOVERED endpoint gets the
            // re-scouting plan; a typed one keeps re-dialing itself. Applied
            // AFTER the open on purpose: the first session is brought up by the
            // address `--scout` already resolved (pico opens the scouted
            // locator too), and only the REOPEN differs.
            install_rescout_plan(&mut recon, rescout.as_ref(), &tuning.policy, session_clock)
                .await?;
            log::info!(
                "wz-ap-demo: reconnect-supervised session Established (--reconnect); \
                 link loss re-dials + replays declarations"
            );
            DriveSource::Reconnect(Box::new(recon))
        }
        // Acceptor + one-shot Initiator: dial/accept once, open one-shot.
        _ => {
            let opened = match &role {
                // R311y505 — the accept side now goes through the OFFER seam too,
                // so `--shm` stages the establishment capability before the
                // handshake drives. `acceptor_offer` yields
                // `SessionOffer::universal()` when the flag is absent or the atom
                // is unbuilt, so every existing acceptor lane is byte-identical to
                // the `accept_and_open_session` call this replaces (that helper is
                // itself a thin wrapper over the same `_with_offer` entrypoint).
                Role::Acceptor { shm, .. } => {
                    let (dialed, offer) =
                        establish_link(&role, &tuning, acceptor_offer(*shm)).await?;
                    accept_and_open_session_with_offer(
                        dialed,
                        params,
                        offer,
                        session_clock,
                        None,
                        DEFAULT_OPEN_TICK_MS,
                    )
                    .await
                    .map_err(|e| {
                        io::Error::other(format!("wz-ap-demo: session open failed: {e:?}"))
                    })?
                }
                Role::Initiator { .. } => {
                    // R311y372 / R311y433 / R2087 — an Initiator with `--qos`,
                    // `--lowlatency` or `--compression` OFFERS that capability's
                    // establishment ext on the InitSyn
                    // (`initiate_and_open_session_with_*` -> `set_*_offer(true)`),
                    // so a peer that also offers it negotiates it: qos splits the
                    // SN space per (priority, reliability), lowlatency drops the
                    // Frame(sn) wrapper, compression lz4-wraps every
                    // post-establishment batch. The per-mode atom gating (and the
                    // inert-flag fallback for a build without the atom) lives in
                    // `initiator_offer`, which also holds the qos x lowlatency
                    // refusal — `main` has already refused that pair at the argv
                    // parse, so reaching the `Err` here means a caller built a
                    // `Role` without going through it.
                    let offer = match &role {
                        Role::Initiator {
                            qos,
                            lowlatency,
                            compression,
                            shm,
                            ..
                        } => initiator_offer(*qos, *lowlatency, *compression, *shm)
                            .map_err(io::Error::other)?,
                        _ => SessionOffer::universal(),
                    };
                    // The client's startup connect phase: upstream's
                    // client column unless the invocation states a budget, paced
                    // by `connect/retry` or zenoh's own 1s / 2s / 4s.
                    let phase = PhasePolicy {
                        budget: connect_timeout
                            .unwrap_or(PhasePolicy::CONNECT_CLIENT_DEFAULT.budget),
                        ..PhasePolicy::CONNECT_CLIENT_DEFAULT
                    };
                    open_initiator_in_connect_phase(
                        &role,
                        &tuning,
                        offer,
                        params,
                        session_clock,
                        phase,
                        connect_retry.unwrap_or(RetryPolicy::ZENOH_DEFAULT),
                    )
                    .await?
                }
            };
            // R311y369 — an Initiator with `--namespace <prefix>` installs the
            // keyexpr namespace on the freshly-opened session, so every outbound
            // publish keyexpr is prefixed `<prefix>/<key>` on the wire. Applied
            // ONLY on the one-shot open (reconnect is out of demo scope, like the
            // cert dial config); the field is feature-uniform, only its USE is
            // gated on the `namespace` feature.
            #[cfg(feature = "namespace")]
            if let Role::Initiator {
                namespace: Some(ns),
                ..
            } = &role
            {
                use wz::runtime_tokio::keyexpr_prefix::OwnedNonWildKeyExpr;
                let prefix = OwnedNonWildKeyExpr::new(ns).map_err(|e| {
                    io::Error::other(format!("wz-ap-demo: invalid --namespace {ns:?}: {e:?}"))
                })?;
                opened.actions.set_namespace(prefix);
                log::info!("wz-ap-demo: namespace '{ns}' installed (outbound keyexprs prefixed)");
            }
            // R311y372 — WITNESS the negotiated lowlatency capability: `&=`-merged
            // against the peer's InitAck ext, so `true` here means the peer (a
            // zenohd with `transport/unicast/lowlatency` on, or a wz peer) offered
            // Z_EXT_LOWLATENCY back and the established session runs the lean
            // (Frame-less) data path. The Layer Z cross-impl leg greps this line.
            #[cfg(feature = "transport-lowlatency")]
            if matches!(
                &role,
                Role::Initiator {
                    lowlatency: true,
                    ..
                }
            ) {
                log::info!(
                    "wz-ap-demo: lowlatency negotiated = {}",
                    opened.actions.is_lowlatency()
                );
            }
            // R311y433 — WITNESS the negotiated compression capability: `&=`-merged
            // against the peer's InitAck ext, so `true` here means the peer (a
            // zenohd with `transport/unicast/compression/enabled` on, or a wz peer)
            // offered Z_EXT_COMPRESSION back and every post-establishment batch on
            // this session goes out lz4-wrapped `[BatchHeader][payload]`. The
            // Layer Z cross-impl leg greps this line, in both polarities.
            #[cfg(feature = "session-extcompression")]
            if matches!(
                &role,
                Role::Initiator {
                    compression: true,
                    ..
                }
            ) {
                log::info!(
                    "wz-ap-demo: compression negotiated = {}",
                    opened.actions.is_compression()
                );
                // R311y435 — WITNESS the SECOND half of the R311y434 split, which
                // the line above cannot express. `is_compression()` reports what
                // the handshake NEGOTIATED; `compresses_batches()` reports whether
                // the lz4 wrap is APPLIED, and on a lean link those disagree by
                // design (upstream's lean tx never touches `WBatch`, so the
                // negotiated ext is inert there). Without this line a composed
                // `--lowlatency --compression` session is indistinguishable, from
                // the outside, from the pre-y434 build that wrapped a wire no
                // zenoh peer can read: both log `negotiated = true`. This is the
                // line the composed Layer Z leg reads, and its `false` against the
                // twin's `true` is the whole cross-impl claim.
                log::info!(
                    "wz-ap-demo: batch compression active = {}",
                    opened.actions.compresses_batches()
                );
            }
            // R311y505 — WITNESS the negotiated SHM capability, and it is the line
            // the cross-impl leg reads. `is_shm()` is `local_offer && peer_offer`,
            // so against a real zenohd it must come back FALSE: zenoh's `Shm` is
            // `zextzbuf!(0x2, false)` (header 0x42) while wz offers a UNIT at the
            // same numeric id (header 0x02), and a zenoh extension's identity is
            // `eid = header & !FLAG_Z` — encoding bits included. zenoh reuses that
            // pattern itself (`QoS = zextunit!(0x1)` beside
            // `QoSLink = zextz64!(0x1)`), so the two are DIFFERENT extensions in
            // one TLV space, not one extension read two ways. A `false` here with
            // the session still Established is the fail-safe outcome; a `true`
            // would mean wz believed a peer that cannot map its segments.
            // BOTH roles, unlike the compression witness above: the accept side is
            // the only one a real zenoh `Shm` ext ever reaches (zenoh replies with
            // one only to an offer it understood), so an initiator-only witness
            // would report on the arm that cannot fail.
            #[cfg(feature = "session-extshm")]
            if matches!(
                &role,
                Role::Initiator { shm: true, .. } | Role::Acceptor { shm: true, .. }
            ) {
                log::info!("wz-ap-demo: shm negotiated = {}", opened.actions.is_shm());
            }
            log::info!("wz-ap-demo: session Established; entering steady state");
            DriveSource::OneShot(Box::new(opened))
        }
    };
    let actions = drive_src.actions().clone();

    // The CLIENT role answers Scout like the genuine one. Upstream's
    // `start_client` runs `responder(...)` on the multicast socket when
    // `scouting/multicast/listen` is on (the client default is `true`), and the
    // Hello it answers with names the node as a client with NO locators
    // (`get_hello_locators` is empty for a node that listens on nothing). Started
    // here, after Established, because the dial is the client's one act before it
    // is a node: a responder that came up first would answer Scouts for a node
    // whose session had not opened. A bind failure propagates for the reason
    // `--scout-listen` does on the peer.
    #[cfg(feature = "scouting-responder")]
    if let Some(scout_socket) = scout_listen.as_ref() {
        spawn_scouting_responder(
            scout_socket,
            &tuning.policy,
            node_whatami,
            &scout_zid,
            Vec::new(),
        )
        .await?;
    }

    // ── Step 3: observer-side registry callbacks. The handshake exchanged no
    //          application frames, so wiring the observer here — after
    //          Established — drops nothing.
    //
    // R121k-7-refactor: the six per-domain registries (subscribers /
    // queryables / remote_subscribers / remote_queryables / liveliness /
    // replies) plus the queryable side's pending-reply + pending-final
    // staging buffers are wrapped in a single ApplicationLayerObserver. A
    // single observer.dispatch call inside the drive_session loop fans each
    // IterationEvent into every registry + drains staged outbound records.
    // R235 — `observer` is `Arc<Mutex<ApplicationLayerObserver>>`; the drive
    // loop and any background `Session::publish` take the lock per dispatch.
    let observer = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    install_observer_callbacks(&observer, &remote_log_spec)?;

    // ── Step 4: bundle actions + observer into a Session and spawn the
    //          Established-gated background tasks. Each task polls
    //          `record_established_at` (already > 0 here) then emits, so
    //          spawning post-Established simply skips the gate wait.
    // R311cw — Session::new takes `Arc<T>` clock; wrapping the shared
    // `session_clock` keeps the monotonic epoch load-bearing for the R261
    // register-time deadline_ms vs sweep-time now_ms comparison.
    // R2112 (open-debt items 102 + 210) — the node clock this session hands to
    // its auto-stamp consumers is built from the OPERATOR's
    // `timestamping.enabled` map, not from zenoh's shipped one literally. The
    // live consumer in this binary is `--advanced-publish`: `AdvancedPublisher`
    // borrows `session.node_hlc()` for its `FallbackStamp`, so a document that
    // enables timestamping for this node's role is what decides whether its
    // cached puts carry an HLC stamp or a bare wall clock.
    //
    // The role is `node_whatami`, read off the same `params` the handshake
    // announced, so this session and its wire role cannot disagree about which
    // entry of the map applies.
    let session = TokioSession::new(actions.clone(), observer.clone(), Arc::new(session_clock))
        .with_timestamping(timestamping.map_for(node_whatami), &tuning.runtime_limits);
    refuse_a_refused_clock(session.node_hlc())?;
    // `aggregation/{subscribers,publishers}`: set before the first declaration
    // below, since a declaration keeps the key it was made under.
    session.set_declaration_aggregation(declare_spec.aggregation.clone());
    // `stats/filters`: before the session carries data, so every payload is
    // counted under the keys it meets.
    actions
        .set_stats_key_filters(tuning.stats_filters.clone())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;

    // Read the matching knob BEFORE `publisher_spec` moves into spawn_tasks.
    //
    // R2578 — EITHER knob wants the publisher declared here. `--matching-log`
    // needs it pre-drive because a transition listener installed after the
    // inbound Declare has been dispatched misses the very edge it exists to
    // watch; `--matching-poll` needs the same handle for a different reason,
    // and one R2577 created: `declare_publisher` now takes a refcounted
    // SUBSCRIBERS Interest and `Publisher::drop` releases it, so a publisher
    // declared in a narrower scope would retract its own ask and then read
    // `false` for ever.
    let matching_publisher_keyexpr: Option<&str> = publisher_spec
        .as_ref()
        .filter(|spec| spec.matching_log || spec.matching_poll)
        .map(|spec| spec.keyexpr.as_str());

    let matching_poll_on = publisher_spec
        .as_ref()
        .is_some_and(|spec| spec.matching_poll);
    let matching_listener_on = publisher_spec
        .as_ref()
        .is_some_and(|spec| spec.matching_log);

    let _handles = install_session_handles(
        &session,
        key,
        &declare_spec,
        queryable_spec,
        matching_publisher_keyexpr,
        matching_poll_on,
        matching_listener_on,
    );

    // §5.23 `adminspace-core` — the admin space, declared before the drive loop
    // serves a frame for the reason the handles above are: a GET routed here
    // the moment the router learns the queryable must find it registered. Held
    // to the end of this scope with the handles.
    #[cfg(feature = "adminspace-core")]
    let _admin_space = admin_host.and_then(|spec| host_session_adminspace(&session, spec));
    #[cfg(not(feature = "adminspace-core"))]
    let _ = admin_host;

    // R311ot / R311oy — declare the outbound liveliness TOKEN SYNCHRONOUSLY in
    // this pre-drive registration phase, BEFORE `drive_session_until_terminal`
    // serves any inbound frame (the R249 register-before-serve rule). The
    // subscriber + queryable declares moved to `install_session_handles` in
    // R311oy: `--key` / `--queryable` declare a ROUTED subscriber / queryable
    // through the real `Session::declare_{subscriber, queryable}` path (R311ou /
    // R311ow), retiring the low-level `send_declare_{subscriber, queryable}`
    // raw-emit hooks; only the token's pre-drive declare remains here. It (a)
    // closes the `wz_liveliness_get_round_trip` ordering race by construction —
    // a peer's CURRENT liveliness-get always finds the token in the
    // LocalTokenRegistry — and (b) the background `declare_task` stays retired
    // (the session is already Established here). The token's RAII
    // `LivelinessToken` is held to teardown (its Drop emits `Declare(UndeclToken)`,
    // ordered ahead of Close by the teardown chain).
    let token: Option<LivelinessToken> = match declare_spec.token_keyexpr.as_deref() {
        Some(keyexpr) => {
            match session.declare_token(keyexpr.to_string(), LivelinessOptions::default()) {
                Ok(t) => {
                    log::info!(
                        "wz-ap-demo: DECLARED TOKEN id={id} keyexpr='{keyexpr}'",
                        id = t.id()
                    );
                    Some(t)
                }
                Err(e) => {
                    log::warn!("wz-ap-demo: TOKEN DECLARE rejected for keyexpr='{keyexpr}': {e}");
                    None
                }
            }
        }
        None => None,
    };

    let SpawnedTasks {
        publisher_handle,
        query_handle,
        liveliness_get_handle,
        // R311y442 — held to the end of `run_demo` scope on purpose: dropping the
        // handle would abort the task and take the `@adv` cache with it, closing
        // the very window a foreign subscriber queries.
        #[cfg(feature = "advanced")]
            advanced_publisher_handle: _advanced_publisher_handle,
        #[cfg(feature = "group")]
            group_join_handle: _group_join_handle,
    } = spawn_background_tasks(
        &session,
        BackgroundTaskSpecs {
            publisher: publisher_spec,
            query: query_spec,
            query_answers: QueryAnswerLog {
                replies: reply_log_spec.on_query_reply,
                finals: reply_log_spec.on_query_final,
                timeout_ms: reply_log_spec.query_timeout_ms,
            },
            liveliness_get: liveliness_get_spec,
            advanced_publish: declare_spec.advanced_publish,
            group_join: declare_spec.group_join,
        },
        session_clock,
        long_lived,
    );

    // ── Step 5: drive the session FSM through the steady state until
    //          terminal. The open helper already reached Established; this
    //          continues from there, dispatching inbound application frames.
    //
    // R235 — observer relocks per dispatch; a loopback `Session::publish`
    // callback does NOT deadlock because `local_publish` releases the
    // registry borrow before invoking the user callback, so contention is
    // only between this loop and background `Session::publish` calls, which
    // serialize naturally on the mutex without livelock.
    log::info!("wz-ap-demo: driving session FSM");

    // gc-3 carry #2 — wire the LIVE application switchboard. Register the
    // demo's keyexpr -> domain-event rows (from wz-ap-demo-app's sidecar) onto
    // the observer's switchboard registry, and construct the application
    // statechart engine. An inbound Push on a mapped keyexpr fans out to this
    // engine via `observer.dispatch_switchboard` in the drive loop below — the
    // first time an external peer's published sample drives a real SCE
    // application machine end to end (vs the session FSM the demo always ran).
    #[cfg(feature = "switchboard")]
    {
        let mut obs = observer.lock().expect("observer mutex poisoned");
        obs.with_app(|app| wz_ap_demo_app::register_bindings(app.switchboard));
        log::info!(
            "wz-ap-demo: switchboard registered ({} rows from wz-ap-demo-app's \
             sidecar); app machine = sensor_monitor",
            obs.read_app(|app| app.switchboard.len())
        );
    }
    #[cfg(feature = "switchboard")]
    let mut app_engine = wz_ap_demo_app::new_engine();

    // R264 — sweep_task is a dedicated `TimeSource::sleep`-driven
    // ticker that fires `ReplyRegistry::sweep_timed_out` at the
    // `--sweep-cadence-ms` interval (R270; default 100 ms preserves
    // the pre-R270 hardcoded cadence) as a peer task to
    // `drive_session_until_terminal`. The sweep runs here rather
    // than inside the drive_session loop because
    // `poll_and_dispatch_one` is NOT cancel-safe for length-prefixed
    // link drivers such as the `TcpReadDriver` from `link_pipeline`
    // (cancellation between the u16 length read and the payload
    // read drops captured bytes). Clamping the drive_session loop's
    // sleep arm to the sweep cadence would cancel the in-flight
    // poll once per tick; running the sweep as a peer task means
    // the drive_session loop's poll future runs to completion
    // without competing select arms.
    let sweep_clock = session_clock;
    let observer_for_sweep = observer.clone();
    let actions_for_sweep = actions.clone();
    let session_for_sweep = session.clone();
    let sweep_cadence_ms = u64::from(reply_log_spec.sweep_cadence_ms);
    // APPLICATION — a periodic sweep over retained reply state, which is the
    // shape zenoh gives `ZRuntime::Application.spawn(gc_task(..))`
    // (`zenoh-ext/src/advanced_subscriber.rs`
    // @ `ZRuntime::Application.spawn(gc_task(`).
    let sweep_task = PartitionedRuntime::APPLICATION.spawn(async move {
        loop {
            sweep_clock.sleep(sweep_cadence_ms).await;
            // Lock the observer for the minimum window: a single
            // sweep call. Holding the lock across an await would
            // serialise this task against drive_session's inbound
            // dispatch (also holds observer.lock()).
            {
                let mut obs = match observer_for_sweep.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let now_ms = sweep_clock.now_monotonic_ms();
                let _ = obs.face().replies.sweep_timed_out(now_ms);
                // F3 — the liveliness-get pending table has the same
                // deadline contract as the reply registry (registered with
                // an absolute timeout, swept here so an unanswered get
                // cannot leak its slot); previously documented but unwired.
                // R311ka — drain the staged reconnect-cache prunes in the
                // SAME lock window (the registry's airtight-capacity
                // contract: every staging site drains where it stages; a
                // deferred drain could overflow the staging across
                // un-flushed ticks and permanently re-leak a cache entry).
                let _ = obs.face().liveliness_gets.sweep_timed_out(now_ms);
                for interest_id in obs.face().liveliness_gets.take_finalized() {
                    actions_for_sweep.prune_liveliness_get_interest(interest_id);
                }
            }
            // R311lg — the reply sweep's timed-out on_final fires are
            // STAGED by the deferred reply sinks; drain them now that
            // the observer lock is released (the F-6 drain pairing —
            // every dispatch-like site pairs with a drain). Overlap
            // with the drive loop's drain is lossless (cell backlog).
            session_for_sweep.drain_deferred_fires();
        }
    });

    // R278 — race `drive_session_until_terminal` against the
    // graceful-shutdown signal. Three completion paths:
    //   1. FSM reaches terminal naturally (peer Close received, max
    //      iters hit, lease timeout, etc.) → outcome = Some(...)
    //   2. SIGTERM / SIGINT arrives → outcome = None; drive_session
    //      future is dropped mid-iteration (cancel-safe — the engine
    //      lives in run_demo's stack, not inside the future).
    //   3. (Future) administrative shutdown via in-process channel
    //      → same Future-drop semantics as (2).
    // Bound to a `let` (not an inline `&…::spec_defaults()`) so the borrow
    // outlives the `tokio::select!` future (E0716: a temporary would drop
    // before the select polls the future).
    let session_timeouts = SessionTimeouts::spec_defaults();
    // R311ld — the Session dispatch SSOT pairs the observer dispatch
    // with the deferred-fire drain (the F-6 contract) in one call; the
    // switchboard fan rides the `_with` under-lock hook so it shares
    // the same lock scope as before.
    let session_for_dispatch = session.clone();
    // R311pw — the per-iteration dispatch is built ONCE as a `FnMut` and passed
    // by `&mut` into whichever drive arm runs (a `&mut F` is itself `FnMut`),
    // so the one-shot and reconnect paths share one dispatch body rather than
    // cloning the switchboard fan. The body is unchanged from the pre-fork
    // inline closure (R311ld SSOT dispatch + gc-3 switchboard fan).
    let mut dispatch = |event: IterationEvent<'_, '_>| {
        log::debug!("wz-ap-demo: iteration event = {event:?}");
        // R311ld — the SSOT fans the event into the per-domain
        // registries + flushes staged outbound records, then
        // drains the deferred-fire queue after the lock drops.
        session_for_dispatch.dispatch_iteration_event_with(event, |obs| {
            // gc-3 carry #2 — also fan an inbound Push through the
            // switchboard into the application engine, under the
            // SAME lock scope as the registry fan. IterationEvent
            // is Copy, so the same event drives both. The value
            // injector decodes the wire payload (temp_payload
            // codec) into the typed _event.data; a signal row
            // (reset) injects an empty _event.data. A matched row
            // advances the app machine, which we then step + log.
            #[cfg(feature = "switchboard")]
            {
                let fired = {
                    let mut injector = wz_ap_demo_app::SensorMonitorInjector::new(&mut app_engine);
                    obs.dispatch_switchboard(event, &mut injector)
                };
                if fired > 0 {
                    app_engine.step();
                    log::info!(
                        "wz-ap-demo: APP SWITCHBOARD FIRED fired={fired} \
                         app_state={:?}",
                        app_engine.get_current_state()
                    );
                }
            }
            #[cfg(not(feature = "switchboard"))]
            let _ = obs;
        });
    };

    // R311pw — drive FORK. Both arms race the drive against the graceful
    // shutdown signal via the SAME select!-drop cancel path; each yields the
    // `(was_cancelled, writer_handle)` the shared R292 teardown consumes.
    let (was_cancelled, writer_handle) = match drive_src {
        // One-shot (Acceptor / non-reconnect Initiator): drive the FSM once to
        // terminal. The engine + inbound half live in this stack frame (not
        // inside the future), so the shutdown select!-drop is cancel-safe.
        DriveSource::OneShot(opened) => {
            // R2455 — dismantling an `OpenedSession` goes through `into_parts`.
            let OpenedSessionParts {
                mut engine,
                inbound,
                writer_handle,
                ..
            } = opened.into_parts();
            let mut driver = inbound;
            let outcome = race_against_shutdown(
                drive_session_until_terminal(
                    &mut driver,
                    &actions,
                    &mut engine,
                    Some(10_000),
                    &session_clock,
                    &session_timeouts,
                    &mut dispatch,
                ),
                "drive_session",
            )
            .await;
            match &outcome {
                Some(o) => log::info!("wz-ap-demo: session ended: {o:?}"),
                None => log::info!(
                    "wz-ap-demo: session cancelled by graceful-shutdown signal; \
                     Close(Generic) enqueues after UndeclToken in the writer drain"
                ),
            }
            (outcome.is_none(), writer_handle)
        }
        // Reconnect Initiator (`--reconnect`): the supervisor re-dials + replays
        // the declaration cache on link loss, so the FSM reaching terminal does
        // NOT end the demo — it runs the long-lived lifecycle until the shutdown
        // signal cancels the drive future (`stop` stays false; shutdown is the
        // select!-drop, the same cancel path the one-shot uses). A `GaveUp`
        // (reconnect retries exhausted) also surfaces here as a natural end.
        DriveSource::Reconnect(mut recon) => {
            // R311y521 — THE PRODUCTION CALLER of the link-loss liveliness
            // flush. Wired here, not at the supervisor's construction, because
            // the observer does not exist yet at that point: the session is
            // opened first and the observer is built over the resulting actions
            // bundle. Without this line the flush would be a library primitive
            // no shipped binary reaches — the exact shape R311y503 caught in
            // `storage-mgr-garbage-collection`.
            recon.set_liveliness_flush(session.clone());
            // `stop` stays false: the demo's reconnect lifecycle ends only via
            // the shutdown select!-drop (below) or a GaveUp; it never sets the
            // stop flag (that is the in-process caller-stop path the library
            // tests exercise). per-connection cap = None = long-lived.
            let stop = AtomicBool::new(false);
            let outcome = race_against_shutdown(
                recon.drive(&session_timeouts, &stop, None, &mut dispatch),
                "reconnect supervisor",
            )
            .await;
            match &outcome {
                Some(ReconnectDriveOutcome::Stopped) => {
                    log::info!("wz-ap-demo: reconnect drive stopped")
                }
                Some(ReconnectDriveOutcome::GaveUp { attempts, last }) => log::info!(
                    "wz-ap-demo: reconnect supervisor gave up after {attempts} attempt(s): {last:?}"
                ),
                Some(ReconnectDriveOutcome::IterationLimit) => {
                    log::info!("wz-ap-demo: reconnect drive hit per-connection iteration limit")
                }
                None => log::info!(
                    "wz-ap-demo: reconnect session cancelled by graceful-shutdown signal; \
                     Close(Generic) enqueues after UndeclToken in the writer drain (reconnects={})",
                    recon.reconnects()
                ),
            }
            // R311py — unwrap the supervisor into the teardown handles. `actions`
            // is discarded (we already hold our own clone from
            // drive_src.actions() above); the last-established connection's
            // writer feeds the R292 chain. On a GaveUp the returned writer is the
            // prior, already-closed link — a degenerate (immediately-returning)
            // drain, correct for an abandoned session with no live peer (see
            // ReconnectingSession::into_teardown).
            let ReconnectTeardown {
                actions: _,
                writer_handle,
            } = recon.into_teardown();
            (outcome.is_none(), writer_handle)
        }
    };
    log::info!("wz-ap-demo: action trace = {:?}", actions.trace_snapshot());

    // R292 — seven-step teardown invariant lifted from inline
    // doc-comment to a typestate chain. The fluent sequence below
    // is the only path from drive_session exit to a returned
    // `WriterDrained`; reordering becomes a type error rather than
    // a runtime regression surfaced by
    // `wz_liveliness_subscriber_round_trip_against_wz_acceptor`.
    // Per-step rationale (sweep abort, 200ms task join,
    // LivelinessToken Drop -> UndeclToken on writer channel, Close
    // frame after UndeclToken, Arc-drop drains writer-task sender
    // clones, 50ms tail drain) lives in `crate::teardown`.
    // R311y442 review (REVIEWER 3, finding 5) — abort the non-terminating
    // advanced-publisher task FIRST, so dropping its `AdvancedPublisher` emits the
    // `@adv` cache-queryable + liveliness-token undeclares while the writer is
    // still draining. This is the same R284 step-4 ordering the LivelinessToken
    // already relies on; without it the frames are enqueued after `drop_actions()`
    // and discarded ("dropping frame" WARN, measured 2 per run).
    #[cfg(feature = "advanced")]
    if let Some(handle) = _advanced_publisher_handle {
        handle.abort();
    }
    // R311y445 — same abort obligation: the group task holds a subscriber, a
    // queryable and a keep-alive beacon, and their undeclares must be enqueued
    // before the writer channel closes.
    #[cfg(feature = "group")]
    if let Some(handle) = _group_join_handle {
        handle.abort();
    }

    let _: teardown::WriterDrained = teardown::TeardownInitial {
        sweep_task,
        publisher_handle,
        query_handle,
        liveliness_get_handle,
        token,
        actions,
        writer_handle,
        was_cancelled,
        clock: session_clock,
    }
    .abort_sweep_join_tasks()
    .await
    .drop_liveliness_token()
    .emit_close_if_cancelled()
    .drop_actions()
    .drain_writer()
    .await;

    Ok(())
}

/// R311qi — format a face's remote peer zid for the multi-peer face logs (zid is
/// the routing identity learned at handshake; `?` if the handshake did not
/// surface it). Shared by the router and peer face observers.
///
/// R2956 — in zenoh's form, `zid_hex::zid_to_zenoh_hex`, the string zenohd, the
/// adminspace and a config `id` all use for the same node. It printed per-byte
/// hex in wire order until now, which is the reverse, so the zid in a face line
/// could not be searched for anywhere else.
#[cfg(any(feature = "routing-router", feature = "routing-peer"))]
fn zid_hex(zid: Option<&[u8]>) -> String {
    match zid {
        Some(bytes) => wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(bytes),
        None => "?".to_string(),
    }
}

/// The shared face-lifecycle observer for the multi-peer run-modes — one log line
/// per `AcceptEvent`, prefixed with the caller's `node_label` (`"router"` /
/// `"peer"` / `"router-hat"`). Extracted (rule-of-three) from the byte-identical
/// four-arm match `run_router`, `run_peer`, and `run_router_hat` would otherwise
/// each carry; only the prefix differed. Passed as `|event| log_face_event("...",
/// event)` to `accept_loop` / `peer_loop`.
#[cfg(any(feature = "routing-router", feature = "routing-peer"))]
fn log_face_event(node_label: &str, event: &wz::runtime_tokio::accept_loop::AcceptEvent) {
    use wz::runtime_tokio::accept_loop::AcceptEvent;
    match event {
        // R311y463 — the ROLE is logged beside the zid because it, not the zid,
        // decides the face's routing tier, and the CLIENT-only token/subscriber
        // current-dump and future-push paths key off that tier. Without it a face
        // that routes nothing looks identical to one that routes correctly.
        //
        // R311y464 — NEW FIELDS GO OUTSIDE THE PARENS. The `(peer <p>, zid <z>)`
        // group is a needle contract, and two barriers in
        // wz_gossip_autoconnect_zenohd_interop.rs constrain it from BOTH sides:
        // `settle_needle` wants `, zid <z>)` (the paren is its right delimiter —
        // without one, `zid ff` also matches `zid ffab…`) and `face_needle` wants
        // `UP (peer <ip>:<port>, zid <z>)` with peer and zid ADJACENT. So no
        // position inside the parens satisfies both: y463 appended `whatami` after
        // the zid and stranded all four tests in that file, and moving it between
        // `peer` and `zid` fixed three while still stranding the fourth. Appending
        // after the group strands none, which is why the field sits there and not
        // where it would read more naturally.
        AcceptEvent::FaceUp(face) => {
            log::info!(
                "wz-ap-demo {node_label}: face {} UP (peer {}, zid {}) whatami {:?}",
                face.id.0,
                face.peer,
                zid_hex(face.peer_zid.as_deref()),
                face.peer_whatami
            );
            // R311y506 (session-extqos) — the NEGOTIATED QoS link metadata, in
            // zenoh's endpoint-metadata spelling. Its own line, appended after the
            // face line rather than folded into it, so a fixture pinning the
            // existing UP line through its tail is unaffected.
            //
            // On a node that declared NOTHING this reports the PEER's band
            // verbatim (the merge adopts an undeclared side's counterpart), which
            // is what makes it a witness of the foreign wire: the values can only
            // have come out of the peer's z64 `QoSLink` body.
            #[cfg(feature = "session-extqos")]
            log::info!(
                "wz-ap-demo {node_label}: face {} qos link negotiated = {}",
                face.id.0,
                render_qos_link(&face.qos_link)
            );
        }
        AcceptEvent::FaceDown(face, outcome) => log::info!(
            "wz-ap-demo {node_label}: face {} DOWN (peer {}, {outcome:?})",
            face.id.0,
            face.peer
        ),
        AcceptEvent::FaceFailed { id, peer, cause } => log::warn!(
            "wz-ap-demo {node_label}: face {} FAILED (peer {peer}, {cause:?})",
            id.0
        ),
        AcceptEvent::AcceptError(e) => {
            log::warn!("wz-ap-demo {node_label}: accept error (continuing): {e}")
        }
        // R2758 — the session bound turned a peer away. WARN rather than info:
        // the node is refusing work it was asked to do, and unlike an accept
        // error this one will not clear by itself — it persists until a face
        // leaves or the operator raises `transport/unicast/max_sessions`. The
        // held count is logged because the limit is not in this scope and a
        // reader needs the number the decision was made against.
        AcceptEvent::FaceRefused { id, peer_zid, held } => {
            log::warn!(
                "wz-ap-demo {node_label}: face {} REFUSED (zid {}) — holding {held} \
                 at the max_sessions bound",
                id.0,
                zid_hex(peer_zid.as_deref())
            )
        }
        // R311y213 (transport-multilink) — a second+ physical link aggregated onto
        // an existing session (the demo-owned witness that N-link aggregation
        // actually happened; a joined link never fires FaceUp, so this is the only
        // event a caller sees for the join). Present only under transport-multilink.
        #[cfg(feature = "transport-multilink")]
        AcceptEvent::LinkAggregated {
            peer_zid,
            live_links,
        } => log::info!(
            "wz-ap-demo {node_label}: link AGGREGATED to zid {} (live links now {live_links})",
            zid_hex(Some(peer_zid.as_slice()))
        ),
    }
}

/// Resolve every configured `--connect` dial target for a mesh host, in order.
///
/// R311y809 — ONE resolution for both mesh hosts, through the SHARED classifier.
/// The peer and the router-hat each carried a near-identical loop that parsed
/// its targets with `str::parse::<SocketAddr>()`, which read a grammar no other
/// wz entry point uses: it REJECTED `tcp/HOST:PORT` — zenoh's own spelling, and
/// exactly what `--listen` on the same node accepts — while taking the
/// scheme-less `HOST:PORT`, and it could not resolve a DNS name at all. It also
/// reported a `tls/...` target as a malformed string, when a `tls/...` locator
/// is perfectly well formed and the same loop's ACCEPT side does carry it.
///
/// [`resolve_mesh_dial_target`](wz::runtime_tokio::session_open::resolve_mesh_dial_target)
/// is where all three now separate; this only prefixes the failure with the role
/// so an operator reading stderr knows which host refused. Fail-fast per target
/// (the prior discipline): a malformed or undialable entry stops startup rather
/// than silently dropping a mesh link.
///
/// R2233 (open-debt item 585) — returns LOCATORS. It used to return
/// `SocketAddr`s, which is where every mesh dial's scheme was thrown away: the
/// loop then had nothing but an address and could only `TcpStream::connect` it,
/// so a `--connect quic/...` on a `--peer` was rejected at this seam as
/// "unsupported" no matter that the same node's ACCEPT side carried quic.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
async fn resolve_dial_targets(
    role: &str,
    dial_targets: &[String],
) -> io::Result<Vec<wz::runtime_tokio::locator::AnyLocator>> {
    let mut dials = Vec::with_capacity(dial_targets.len());
    for target in dial_targets {
        let locator = wz::runtime_tokio::session_open::resolve_mesh_dial_target(target)
            .await
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("wz-ap-demo {role}: --connect dial target {e}"),
                )
            })?;
        dials.push(locator);
    }
    Ok(dials)
}

/// R311qg — peer-MESH mode: bind once, DIAL each configured peer, and accept
/// inbound — holding both directions' faces (the `routing-peer` foundation,
/// hold-only). It accepts and also dials out to form a mesh. Binds `listen`, parses the
/// `dial_targets` (TCP socket addresses for this atom), then runs the library
/// [`peer_loop`](wz::runtime_tokio::accept_loop::peer_loop) with a
/// [`TokioRouter`](wz::runtime_tokio::router_forward::TokioRouter) at node mode
/// Peer (item 751 step 7): each held face feeds a peer-hat topology graph, the
/// peer periodically floods its own link-state so neighbours converge, and an
/// inbound link-state is re-flooded onward (transitive mesh propagation). Each
/// face up/down is logged so the live hold set is observable; the shutdown
/// summary reports the dialed / accepted split, high-water concurrency, and the
/// link-state ingest count.
///
/// Runs until the graceful-shutdown signal (SIGTERM / SIGINT). The node identity
/// is whatami Peer (`NodeKind::Peer` maps to 0x02) — which is genuinely correct
/// for a peer (unlike the router, whose 0x02 is a documented stand-in for a true
/// WhatAmI::Router); the well-tested accept / initiate directions drive it.
/// R311y47 — the per-peer behaviour knobs (CLI-derived), bundled into one
/// parameter so the peer entry points stay within the argument-count limit
/// (Introduce-Parameter-Object; the repo's `SessionDriveConfig` retired the same
/// `clippy::too_many_arguments` allow). Consistent with [`crate::InterceptorOpts`].
/// R311y506 (session-extqos) — render QoS link metadata in zenoh's OWN endpoint
/// spelling (`prio=start-end;rel=0|1`, `Metadata::PRIORITIES` / `RELIABILITY`),
/// so the declared-at-startup line and the negotiated-at-face-up line are
/// directly comparable and an operator can paste either onto a zenoh endpoint.
/// `none` when nothing is set — which is also what a presence-only UNIT ext
/// negotiates to.
#[cfg(feature = "session-extqos")]
fn render_qos_link(state: &wz::runtime_tokio::extqos::QosLinkState) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(p) = state.priorities {
        parts.push(format!(
            "prio={}-{}",
            p.start().wire_byte(),
            p.end().wire_byte()
        ));
    }
    if let Some(r) = state.reliability {
        parts.push(format!("rel={}", r as u8));
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join(";")
    }
}

/// R311y220 (transport-qos) — the QoS band a `--publish` peer originates its data
/// Puts at, selected by `--express-high` / `--low`. Maps to the `(priority, express)`
/// pair `RouterForwarder::publish_qos` threads to the transport: on an aggregated QoS multilink session
/// (`--max-links > 1 --qos`) the priority pins the Put onto the per-face band link
/// (`select_link`), so qos priority-band link SELECTION becomes reachable from the
/// demo binary. Absent -> plain `publish` (DEFAULT = Data, the LOW band). NOTE: this
/// couples priority + express into one CLI shorthand (it cannot express e.g.
/// RealTime-non-express) — the two flags are the reachability driver, not the full
/// orthogonal QoS surface.
#[cfg(feature = "transport-qos")]
#[derive(Clone, Copy, Debug)]
pub(crate) enum PublishBand {
    /// `--express-high`: RealTime (the highest APPLICATION priority; the HIGH band
    /// `[Control..=InteractiveLow]`) with the express batch-flush hint.
    ExpressHigh,
    /// `--low`: Background (the lowest priority; the LOW band
    /// `[DataHigh..=Background]`), non-express.
    Low,
}

#[cfg(feature = "transport-qos")]
impl PublishBand {
    /// The `(priority, express)` pair `RouterForwarder::publish_qos`
    /// consumes. RealTime(1) sits in the even-FaceId HIGH band and Background(7) in the
    /// odd-FaceId LOW band (`accept_loop::multilink_priority_range`), so the two select
    /// DISTINCT aggregated links; DEFAULT (Data=5) also lands in the LOW band, so only
    /// `ExpressHigh` routes onto the HIGH-band link the plain-publish path never carries
    /// data on.
    fn priority_express(self) -> (wz::runtime_tokio::qos::Priority, bool) {
        use wz::runtime_tokio::qos::Priority;
        match self {
            PublishBand::ExpressHigh => (Priority::RealTime, true),
            PublishBand::Low => (Priority::Background, false),
        }
    }
}

/// The gossip-autoconnect tie-break, named at module scope so [`PeerOpts`] can
/// carry it (the rest of the facade surface is imported inside `run_peer_mode`).
#[cfg(feature = "routing-peer")]
pub(crate) use wz::runtime_tokio::routing_policy::AutoConnectStrategy;

/// R2141 (open-debt item 223) — the MULTICAST-scouting autoconnect policy as the
/// argv parser and the config expansion both produce it: a role matcher and a
/// per-TARGET tie-break table.
///
/// The two travel together for the reason [`PeerOpts::autoconnect`] folds its
/// opt-in and its strategy into one field: a strategy without a matcher is a
/// tie-break for a policy that admits nobody, and letting that be constructed
/// would make an unusable state representable. `Option<ScoutAutoconnectArgs>` is
/// the opt-in; the empty matcher inside it is the operator's own `none`.
#[cfg(all(feature = "routing-peer", feature = "scouting-active"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScoutAutoconnectArgs {
    /// The scouting socket this plane scouts on — carried here for the reason
    /// [`PeerOpts::scout_listen`] carries one: `--scout-addr` / `--scout-iface` /
    /// `--scout-ttl` mean the same thing for dialling as for asking and
    /// answering, and a network that moved its group moved it for all three.
    pub socket: crate::args::ScoutSocketArgs,
    /// Which discovered roles are dial candidates — zenoh
    /// `scouting/multicast/autoconnect`, already resolved for THIS node's mode.
    pub matcher: wz::runtime_tokio::routing_policy::WhatAmIMatcher,
    /// The per-target tie-break — zenoh
    /// `scouting/multicast/autoconnect_strategy`, likewise mode-resolved.
    pub strategy: wz::runtime_tokio::routing_policy::AutoConnectStrategies,
}

/// The policy of a node that hosts the lifecycle queries (decision D16): the `commander` rows of
/// its `--node-declaration <file>`, the declaration a fixed node of the same policy is built from
/// (`wz::runtime_tokio::node_declaration`), read when the node starts. No file, or a file that
/// names no commander, grants nothing, so every verb is refused to every commander; a commander is
/// a zid the key of the asking link proved, so a grant takes effect over a secure session only.
/// `Err` names the file and what is wrong with it.
#[cfg(feature = "session-close-ingress")]
pub(crate) fn declared_session_grants(
    path: Option<&str>,
) -> Result<wz::runtime_tokio::lifecycle_query::HeapGrants, String> {
    let Some(path) = path else {
        return Ok(wz::runtime_tokio::lifecycle_query::HeapGrants::default());
    };
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("--node-declaration: cannot read {path}: {e}"))?;
    wz::runtime_tokio::node_declaration::commander_grants(&text)
        .map_err(|e| format!("--node-declaration {path}: {e}"))
}

/// What a host's loop gives the lifecycle queries beyond its sessions (decision
/// D6): the intent a close withdraws a peer from, the machines the status query
/// reads, and the opener an open asks. A host whose loop holds no peer by a
/// machine gives `NoIntent`, `NoMachines` and `NoOpener`, and serves the verbs on
/// its sessions alone.
#[cfg(feature = "session-close-ingress")]
struct LoopLifecycle<I, M, P> {
    intent: I,
    machines: M,
    opener: P,
}

/// The key this node seals its replies to sealed commands with (decision D21): the key of its TLS
/// identity (`--tls-key`), whose zid the node's must be. `None`, said once, for a node that has no
/// such key or whose key cannot be read: it verifies no sealed command.
#[cfg(feature = "session-close-ingress")]
fn lifecycle_node_key(
    whatami: &str,
    tls_key: Option<&str>,
) -> Option<wz::runtime_tokio::lifecycle_seal::NodeKey> {
    #[cfg(feature = "tls")]
    if let Some(path) = tls_key {
        let read = wz::runtime_tokio::tls_config::read_pem_file(path)
            .map_err(|e| e.to_string())
            .and_then(|pem| {
                wz::runtime_tokio::lifecycle_seal::node_key_from_pem(&pem)
                    .map_err(|e| e.to_string())
            });
        return match read {
            Ok(key) => Some(key),
            Err(e) => {
                log::warn!("wz-ap-demo {whatami}: {e}; every sealed command is refused");
                None
            }
        };
    }
    #[cfg(not(feature = "tls"))]
    let _ = tls_key;
    log::info!(
        "wz-ap-demo {whatami}: no key of this node's zid (--tls-key), so every sealed command is \
         refused"
    );
    None
}

/// The id the node hosts the entity on `key` under, the next of its one count `ids`, which every
/// entity it hosts on its forwarder takes, as upstream's runtime numbers each
/// (`zenoh/src/api/session.rs` @ `let id = self.0.runtime.next_id();`). `None`, said, once the
/// count is spent: the entity is not hosted rather than hosted under an id another holds.
#[cfg(any(
    feature = "routing-peer",
    all(
        feature = "router-hat-router",
        any(
            feature = "adminspace-router-linkstate",
            feature = "session-close-ingress",
            all(
                feature = "adminspace-write",
                any(feature = "router-connect-reconcile", feature = "router-config-mutate")
            )
        )
    )
))]
fn host_id(
    ids: &wz::runtime_tokio::router_forward::NodeIds,
    key: &str,
) -> Option<wz::runtime_tokio::router_forward::EntityId> {
    let id = ids.take();
    if id.is_none() {
        log::error!("wz-ap-demo: no entity id is left; {key} is not hosted");
    }
    id
}

/// Say once to whom the session lifecycle verbs this host serves are granted.
#[cfg(feature = "session-close-ingress")]
fn log_lifecycle_verbs(whatami: &str, grants: &wz::runtime_tokio::lifecycle_query::HeapGrants) {
    match grants.grants().len() {
        0 => log::info!(
            "wz-ap-demo {whatami}: session lifecycle verbs refused to every commander until \
             a --node-declaration names one"
        ),
        n => log::info!(
            "wz-ap-demo {whatami}: session lifecycle verbs granted by {n} commander row(s) of \
             the --node-declaration, to the zid a secure link or a sealed command proves"
        ),
    }
}

/// Host the session lifecycle queries -- the close, reset, status, open and
/// capability queries (`wz_session_core::lifecycle_query`) -- on a forwarder.
///
/// The forwarder runs a handler from any thread (the region-hat forwarder, the peer's since item
/// 751 step 7b and the router's), so the answerer is shared behind a lock and the handler is
/// `Send`. `register` is the forwarder's `register_local_queryable`. One answerer serves every
/// pattern, so the queries cannot disagree about who this node is or what it permits. `intent`
/// is what a close withdraws the peer from (decision D6): the face loop's reconcile channel on a
/// host that has one, `NoIntent` on one that dials nobody again. `machines` is what the status
/// query reads them from: the board the face loop publishes its machines to, or `NoMachines`.
/// `opener` is what an open asks to hold a peer: the link-state opener of a host whose loop
/// holds its peers by machines, or `NoOpener`, which serves no open query. `node_key` is the key
/// of this node's zid ([`lifecycle_node_key`]), without which the node verifies no sealed command.
#[cfg(feature = "session-close-ingress")]
fn host_session_lifecycle<D, I, M, P, E>(
    zid_hex: &str,
    whatami: &str,
    grants: wz::runtime_tokio::lifecycle_query::HeapGrants,
    node_key: Option<wz::runtime_tokio::lifecycle_seal::NodeKey>,
    directory: D,
    loop_side: LoopLifecycle<I, M, P>,
    mut register: impl FnMut(
        &str,
        Box<
            dyn FnMut(
                    &wz::runtime_tokio::query_sink::QueryRef<'_>,
                    &mut dyn wz::runtime_tokio::query_sink::ReplyOut,
                    wz::runtime_tokio::router_forward::EntityId,
                ) + Send,
        >,
    ) -> Result<usize, E>,
) where
    D: wz::runtime_tokio::lifecycle_query::SessionDirectory + Send + 'static,
    I: wz::runtime_tokio::lifecycle_query::PeerIntent + Send + 'static,
    M: wz::runtime_tokio::lifecycle_query::PeerMachines + Send + 'static,
    P: wz::runtime_tokio::lifecycle_query::PeerOpener + Send + 'static,
    E: std::fmt::Debug,
{
    use wz::runtime_tokio::lifecycle_query::LifecycleQueries;
    use wz::runtime_tokio::query_sink::{QueryRef, ReplyOut};
    // The reset table's seed comes from the OS; a host that cannot draw one serves no lifecycle
    // query rather than a table a peer could crowd with zids chosen for a known seed.
    let reset_seed = match wz::runtime_tokio::lifecycle_reset_seed_from_os_entropy() {
        Ok(seed) => seed,
        Err(e) => {
            log::warn!(
                "wz-ap-demo {whatami}: no entropy for the reset table's seed ({e}); \
                 the session lifecycle queries are not hosted"
            );
            return;
        }
    };
    // A verb may come as a command sealed by its commander's key (decision D17), judged for that
    // commander whatever link carried it, and every reply to one whose signature verified is sealed
    // with the key of this node's zid (decision D21). The verifier holds a counter for every
    // commander the declaration grants and an echo drawn now, so a command sealed before this start
    // is not taken; a host that cannot draw the echo serves no lifecycle query rather than judge a
    // sealed command as the link's. A node without the key of its zid verifies no sealed command:
    // every query that carries one is refused by name.
    use wz::runtime_tokio::lifecycle_seal::{lifecycle_seal_from_os_entropy, LifecycleSealError};
    let seal = match node_key.map(|key| lifecycle_seal_from_os_entropy(zid_hex, &grants, key)) {
        Some(Ok(seal)) => Some(seal),
        Some(Err(e @ LifecycleSealError::Entropy(_))) => {
            log::warn!("wz-ap-demo {whatami}: {e}; the session lifecycle queries are not hosted");
            return;
        }
        Some(Err(e)) => {
            log::warn!("wz-ap-demo {whatami}: {e}; every sealed command is refused");
            None
        }
        None => None,
    };
    log_lifecycle_verbs(whatami, &grants);
    let queries = LifecycleQueries::new(zid_hex, whatami, grants, directory, reset_seed)
        .with_intent(loop_side.intent)
        .with_machines(loop_side.machines)
        .with_opener(loop_side.opener);
    let queries = match seal {
        Some(seal) => queries.with_seal(seal),
        None => queries,
    };
    let queries = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(queries));
    let patterns = queries.guard().patterns();
    for pattern in patterns {
        let answerer = Arc::clone(&queries);
        let handler = move |view: &QueryRef<'_>,
                            out: &mut dyn ReplyOut,
                            _: wz::runtime_tokio::router_forward::EntityId| {
            let answered = answerer.guard().answer(view, out);
            log::info!(
                "wz-ap-demo: session lifecycle query {} -> {answered:?}",
                view.keyexpr
            );
        };
        match register(&pattern, Box::new(handler)) {
            Ok(_) => log::info!("wz-ap-demo {whatami}: session lifecycle query at {pattern}"),
            Err(e) => log::warn!(
                "wz-ap-demo {whatami}: session lifecycle registration of {pattern} failed: {e:?}"
            ),
        }
    }
}

#[cfg(feature = "routing-peer")]
pub(crate) struct PeerOpts {
    /// Whether the node announces itself a client (`--client-node`) rather than a peer
    /// (`--peer`): a client that listens as well as it dials, as upstream's client binds its
    /// listen endpoints before it connects to its router
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_client(&self) -> ZResult<()> {`).
    /// The mesh is the peer's, told to treat what it dials north as a router that holds it for a
    /// client, as the node engine runs a client node.
    pub as_client: bool,
    pub publish_key: Option<String>,
    pub subscribe_key: Option<String>,
    /// `--aggregation-subscribers` / `--aggregation-publishers`: the node's own subscriber and
    /// publisher are declared under the aggregate that includes their key, as a session of
    /// upstream declares them ([`wz::runtime_tokio::declaration_aggregation`]).
    pub aggregation: wz::runtime_tokio::declaration_aggregation::DeclarationAggregation,
    pub unsubscribe_after_data: bool,
    /// Gossip-autoconnect opt-in AND its tie-break, in one field so the two
    /// cannot disagree: `None` = the peer dials only its static `--connect`
    /// targets; `Some(strategy)` = `--autoconnect` with the
    /// `--autoconnect-strategy` the caller chose (default
    /// [`AutoConnectStrategy::Always`], which is zenoh's default too). A
    /// separate `bool` + strategy pair would let "off, but with a strategy"
    /// be constructed; this shape makes that unrepresentable.
    pub autoconnect: Option<AutoConnectStrategy>,
    /// R2141 (open-debt item 223) — the MULTICAST-scouting autoconnect policy
    /// (`--scout-autoconnect` + `--scout-autoconnect-strategy`, zenoh
    /// `scouting/multicast/autoconnect{,_strategy}`).
    ///
    /// Deliberately a SECOND field beside [`autoconnect`](Self::autoconnect) and
    /// not a widening of it. Upstream keeps the two planes' policies apart —
    /// `AutoConnect::multicast` and `AutoConnect::gossip` read two different
    /// config subtrees (`net/common.rs`) — and a deploy routinely wants one
    /// alone: a peer on a discoverable LAN wants the multicast one, a peer
    /// attached to a router mesh wants the gossip one.
    ///
    /// `None` = this run does no multicast autoconnect, which is the behaviour
    /// before R2141 exactly.
    #[cfg(feature = "scouting-active")]
    pub scout_autoconnect: Option<ScoutAutoconnectArgs>,
    /// zenoh `routing.peer.mode` as zenoh itself represents it internally: `true`
    /// = `"linkstate"`, `false` = zenoh's default `"peer_to_peer"` gossip. Set
    /// from `--peer-mode`. It is a SUBSYSTEM-wide setting — every peer AND router
    /// of the mesh must agree — so it is a deploy decision, not a per-run tweak.
    pub full_linkstate: bool,
    pub config_queryable: bool,
    /// R311y48 (§5.23 Phase 3b) — host a config-WRITE subscriber on
    /// `@/<zid>/peer/config/**` so a remote PUT reconfigures this peer's live
    /// forwarder (the `--config-writable` opt-in). HOSTS the surface; whether an
    /// arriving write is applied is [`config_write_permit`](Self::config_write_permit).
    pub config_writable: bool,
    /// R311y51 (§5.23 `adminspace-write`) — grant the `permissions.write` gate so
    /// a received config-WRITE is APPLIED. Default-deny (zenoh `PermissionsConf`
    /// `write:false`): under the `adminspace-write` cfg a PUT is DENIED without
    /// this; with the gate compiled out every PUT applies. Orthogonal to
    /// [`config_writable`](Self::config_writable) — host vs permit.
    pub config_write_permit: bool,
    /// R311y276 (§5.23 `adminspace-read`) — DENY the `permissions.read` GET gate on
    /// the [`config_queryable`](Self::config_queryable) host (`--no-admin-read`).
    /// Under the `adminspace-read` cfg a denied host answers nothing (only the
    /// terminating Final); the value is resolved through
    /// [`admin_read_permit`](wz::runtime_tokio::admin_read_permit), so with the gate
    /// compiled out it is a no-op (permissive read). The read-side mirror of
    /// [`config_write_permit`](Self::config_write_permit).
    pub no_admin_read: bool,
    /// `--session-lifecycle` -- host the session lifecycle queries on this peer:
    /// the close query `@/<zid>/peer/session/close/<peer-zid>` and the capability
    /// query `@/<zid>/peer/session/verbs` (`wz_session_core::lifecycle_query`).
    /// HOSTS the surface; who may command its verbs is
    /// [`node_declaration`](Self::node_declaration). Inert, and said so,
    /// without the `session-close-ingress` feature.
    pub session_lifecycle: bool,
    /// `--node-declaration <file>` -- the node's declaration, whose `commander` rows are the
    /// commanders the node grants its lifecycle verbs to (decision D16), read when the node
    /// starts (`declared_session_grants`). Default deny: with no file, or a file that names no
    /// commander, every verb is answered `refused`, and the capability query still lists the
    /// verbs, because the node knows them. Host vs grant, as
    /// [`config_writable`](Self::config_writable) is to
    /// [`config_write_permit`](Self::config_write_permit).
    pub node_declaration: Option<String>,
    /// §5.23 `adminspace-core` — `--metadata <value>`, the node config's
    /// `metadata`, served as `local_data`'s field. `None` = unset, served `null`.
    pub metadata: Option<wz::runtime_tokio::json5::Json5Value>,
    /// R311y48 — originate a Put to this key each app tick carrying
    /// [`put_payload`](Self::put_payload) (the wire driver for a config-write
    /// PUT). Inert unless both are set.
    pub put_key: Option<String>,
    /// R311y48 — the payload bytes the [`put_key`](Self::put_key) Put carries.
    pub put_payload: Option<String>,
    /// R2655 — originate a DELETE to this key each app tick: the wire driver for
    /// a config-write DELETE, and the twin of [`put_key`](Self::put_key).
    ///
    /// It exists because the write gate has two halves and this driver had one,
    /// so nothing in this tree could put a Del on a config-write keyexpr — the
    /// delete half was reachable in the library and unreachable from a node.
    /// Unlike `--delete`, which is a burst-publisher MODE mutually exclusive
    /// with `--publish`, this rides the ordinary app tick beside the Put driver,
    /// because a config write is a thing a mesh node does while it is doing
    /// everything else.
    #[cfg(feature = "pubsub-delete")]
    pub del_key: Option<String>,
    /// R311y397 (Slice B) — pin this peer's routing zid (`--zid <hex>`),
    /// mirroring [`run_router_hat`]'s override. `None` draws a random one for
    /// every transport ([`crate::args::resolve_node_zid`], R2883).
    pub zid_override: Option<Vec<u8>>,
    /// R311y213 (transport-multilink) — the aggregated-link budget for this peer
    /// (`--max-links`, the `unicast.max_links` analogue). `1` = single-link; `> 1`
    /// aggregates that many physical links to a peer zid into ONE logical session.
    /// Present only under `transport-multilink`; `run_peer` routes it through the
    /// shared [`WzConfig`](wz::runtime_tokio::config::WzConfig) into
    /// `FaceSources.max_links`.
    #[cfg(feature = "transport-multilink")]
    pub max_links: usize,
    /// R2758 — `--max-sessions`, the bound on how many peers this node holds
    /// (zenoh `unicast.max_sessions`). Routed through
    /// `WzConfig::with_max_sessions` into `FaceSources.max_sessions`, so the
    /// loop and the admin GET report the same number.
    ///
    /// A code span and not an intra-doc link: `WzConfig` lives in
    /// `wz-runtime-tokio` and is not in this crate's scope, which Layer C1bz
    /// counts as a broken link rather than as a reference.
    pub max_sessions: usize,
    /// `--accept-pending` and `--accept-timeout-ms`, the bounds on inbound links that are still
    /// mid-handshake: the same two flags `--router-hat` takes, parsed once
    /// ([`crate::args::parse_accept_bounds`]). Upstream's own when absent.
    pub accept: wz::runtime_tokio::accept_bounds::AcceptBounds,
    /// R311y218 (transport-qos) — offer the QoS transport on this peer's aggregated
    /// links (`--qos`). Routed through `WzConfig::with_qos` into `FaceSources.qos`.
    #[cfg(feature = "transport-qos")]
    pub qos: bool,
    /// R2095 (open-debt item 513) — the capability SET every face this peer
    /// opens OFFERS at its handshake.
    ///
    /// Built by [`mesh_offer`] from the same `--qos` / `--lowlatency` /
    /// `--compression` / `--shm` words the single-session initiator reads,
    /// through the same [`initiator_offer`] seam, so a mesh dial and a
    /// `--connect` dial cannot disagree about what a flag means. Before this
    /// field the mesh built no [`SessionOffer`] at all: every one of those flags
    /// — and every stock config key that expands into one — was parsed,
    /// reported as applied, and reached no wire.
    pub offer: SessionOffer,
    /// R311y220 (transport-qos) — the QoS band `--express-high` / `--low` select for
    /// the `--publish` origination (`None` = plain DEFAULT publish). Effective only on
    /// an aggregated QoS multilink session; a no-op band otherwise (the `is_qos()`
    /// clamp forces the effective priority back to DEFAULT downstream).
    #[cfg(feature = "transport-qos")]
    pub publish_band: Option<PublishBand>,
    /// R311y406 — the server cert a `--peer tls/...` / `--peer quic/...` PRESENTS
    /// (`--tls-cert`/`--tls-key`, `--quic-cert`/`--quic-key`), threaded into the
    /// bind's `AcceptConfig` exactly as the one-shot `--listen` and `--router`
    /// (R311y405) do. `None` (cert-free tcp/ws/udp) keeps the default bind. Both
    /// slots of a pair are required together (enforced by `build_accept_config`).
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    /// `--tls-mtls`: the root a `tls/` listen verifies its clients' certificates against
    /// (`crate::args::parse_tls_client_ca`), so the key a client presents proves its zid.
    /// `None` asks no client for a certificate.
    pub tls_client_ca: Option<String>,
    pub quic_cert: Option<String>,
    pub quic_key: Option<String>,
    /// R2233 (open-debt item 585) — the DIAL twin of the four above: the
    /// `--tls-ca` / `--quic-ca` root CAs a `--connect tls/...` / `quic/...`
    /// verifies the PEER against. Cert-free schemes leave both `None`. See
    /// [`DialCertPaths`] for why a mesh run-mode could not carry these before.
    pub dial_certs: DialCertPaths,
    /// R311y512 (`routing-interest-pending-gc`) — zenoh's
    /// `routing.interests.timeout` in milliseconds (`--interest-timeout`): how long
    /// a CLIENT's CURRENT interest, once BROKERED to an upstream face, waits for
    /// that upstream's `DeclareFinal` before the GC abandons it and finalizes the
    /// client anyway. `None` keeps zenoh's own default (10s). A deploy shortens it for a
    /// latency-sensitive leaf; a test shortens it so the GC edge is reachable inside a
    /// bounded run.
    #[cfg(feature = "routing-interest-pending-gc")]
    pub interest_timeout_ms: Option<u64>,
    /// R311y846 — `--scout-listen` (zenoh `scouting/multicast/listen`): answer
    /// Scouts on the multicast group so foreign nodes DISCOVER this peer instead
    /// of having to be told its endpoint.
    ///
    /// Carries the socket the responder joins, not a bare `bool`, because the
    /// group is a value and not a switch: `--scout-addr` / `--scout-iface` /
    /// `--scout-ttl` mean the same thing for answering as for asking, and a
    /// network that moved its scouting group moved it for both directions.
    /// `None` = the flag was absent, which is a node that is reachable only by
    /// configuration — wz's behaviour before this round.
    #[cfg(feature = "scouting-responder")]
    pub scout_listen: Option<crate::args::ScoutSocketArgs>,
    /// R311y849 — `--connect-retry <init_ms>,<max_ms>,<factor>` (zenoh's
    /// `connect.retry`): the schedule this peer paces its outbound re-dials by.
    ///
    /// NOT `Option`, and not cfg-gated: the peer mesh always re-dials, so there
    /// is always a schedule; absent flag means
    /// [`RetryPolicy::ZENOH_DEFAULT`](wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT),
    /// which is what stock zenoh resolves for a config omitting the section. The
    /// caller resolves the default rather than this struct so a malformed value
    /// can still ABORT — a schedule silently replaced by the default is the
    /// failure mode that looks healthy, which is the whole argument for
    /// `parse_connect_retry` returning `Result`.
    pub connect_retry: wz::runtime_tokio::retry_period::RetryPolicy,
    /// R2159 (open-debt item 229) — `connect/{timeout_ms,exit_on_failure}`, the
    /// LIFECYCLE half of the field above: how long the dial phase gets, and
    /// whether spending it without a session ends the process.
    ///
    /// RESOLVED, not `Option`, for [`Self::connect_retry`]'s reason and one
    /// more: what an absent key resolves to depends on this node's MODE
    /// (`PhasePolicy::connect_default_for`), and the caller is where the mode
    /// is known. A malformed value must still ABORT rather than degrade to the
    /// default, which is why the parse stays in `main`.
    pub connect_phase: PhasePolicy,
    /// R2950 — `scouting/delay` under `open/return_conditions/connect_scouted`:
    /// how long this peer's APPLICATION waits for its dialled peers before it
    /// starts, or `None` for no wait. Upstream's `start_peer` holds the session
    /// open back for exactly this (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`),
    /// and the demo's application is what runs after that open.
    pub start_window: Option<std::time::Duration>,
    /// R2159 (open-debt item 229) — `listen/{timeout_ms,exit_on_failure}`: the
    /// same decision for the BIND phase, whose upstream default (`0` / `true`)
    /// is one attempt and a fatal failure.
    pub listen_phase: PhasePolicy,
    /// R2159 (open-debt item 229) — `listen/retry`: what paces the bind phase's
    /// retries when [`Self::listen_phase`]'s budget permits any. Defaults to
    /// zenoh's shipped 1s/4s/x2, exactly as [`Self::connect_retry`] does.
    pub listen_retry: wz::runtime_tokio::retry_period::RetryPolicy,
    /// R2112 (open-debt items 102 + 210) — `--timestamping` (zenoh
    /// `timestamping.enabled`): whether this PEER stamps the un-timestamped Puts
    /// it relays.
    ///
    /// The direction this field opens is the one wz could not express at all:
    /// zenoh's shipped map disables a peer, so absent the flag nothing changes,
    /// and `timestamping: { enabled: { peer: true } }` — a document a real zenoh
    /// peer answers by stamping — reached no behaviour here.
    pub timestamping: crate::args::NodeTimestamping,
    /// Item 751, step 7d — `--gateway-south <partition>`: how this peer's south is partitioned
    /// into subregions. The forwarder's hats are built from it and every session the face loop
    /// opens announces its bound from it, so the one value is handed to the forwarder alone.
    /// `Auto` (no flag) is the pin's preset and every node's default.
    pub south_partition: wz::runtime_tokio::region_partition::SouthPartition,
}

#[cfg(feature = "routing-peer")]
pub(crate) async fn run_peer(
    listen: &[String],
    dial_targets: &[String],
    opts: &PeerOpts,
    interceptors: &crate::InterceptorOpts,
    tuning: TransportTuning,
) -> io::Result<()> {
    run_peer_until(
        listen,
        dial_targets,
        opts,
        interceptors,
        tuning,
        shutdown_signal(),
    )
    .await
}

/// The testable inner of [`run_peer`] (R311y406) — takes the shutdown as a parameter
/// so a unit test can inject an immediately-ready future and witness the bind (e.g. a
/// cert-threaded `--peer quic/` ADMIT) WITHOUT hanging on the real SIGTERM/SIGINT
/// signal. [`run_peer`] is the production wrapper that passes [`shutdown_signal`]. The
/// peer twin of [`run_router_hat_until`].
#[cfg(feature = "routing-peer")]
async fn run_peer_until(
    // R2099 (open-debt item 512) — the WHOLE `listen/endpoints` list, not its
    // first member. Every one is bound (see [`bind_all_endpoints`]); the node's
    // identity-bearing derivations (zid, "listening on" display) key on the FIRST,
    // which is the address the operator wrote first and the one this demo's zid
    // derivation has always used.
    listen: &[String],
    dial_targets: &[String],
    opts: &PeerOpts,
    interceptors: &crate::InterceptorOpts,
    tuning: TransportTuning,
    shutdown: impl std::future::Future<Output = ()>,
) -> io::Result<()> {
    // Destructure into the same local names + types the body uses (the Options as
    // `Option<&str>`), so the bundle is purely a signature change.
    let publish_key = opts.publish_key.as_deref();
    let subscribe_key = opts.subscribe_key.as_deref();
    let unsubscribe_after_data = opts.unsubscribe_after_data;
    let autoconnect = opts.autoconnect;
    let config_queryable = opts.config_queryable;
    let config_writable = opts.config_writable;
    let config_write_permit = opts.config_write_permit;
    let no_admin_read = opts.no_admin_read;
    let session_lifecycle = opts.session_lifecycle;
    let node_declaration = opts.node_declaration.clone();
    let put_key = opts.put_key.as_deref();
    let put_payload = opts.put_payload.as_deref();
    #[cfg(feature = "pubsub-delete")]
    let del_key = opts.del_key.as_deref();
    // R311y397 — pin this peer's routing zid (`--zid`) instead of deriving it from
    // the listen port; owned (not borrowed) because the derivation below consumes it.
    let zid_override = opts.zid_override.clone();
    #[cfg(feature = "transport-multilink")]
    let max_links = opts.max_links;
    #[cfg(feature = "transport-qos")]
    let qos = opts.qos;
    #[cfg(feature = "transport-qos")]
    let publish_band = opts.publish_band;
    // R2159 (open-debt item 229) — the DIAL phase's budget, armed here so its
    // wall-clock starts where the node's own startup does, and composed into the
    // shutdown the loop is given: a phase that gives up ends the node through
    // the SAME graceful path a signal does, so teardown still runs and the
    // summary is still printed. A second exit route would be a second set of
    // teardown semantics.
    let mut connect_watch =
        ConnectPhaseWatch::new(opts.connect_phase, opts.connect_retry, dial_targets.len());
    let connect_faces_up = connect_watch.witness();
    // R2950 — counted here, before the targets move into the loop's sources.
    let dial_target_count = dial_targets.len();
    log::info!(
        "wz-ap-demo peer: {}",
        describe_phase("CONNECT", opts.connect_phase, opts.connect_retry)
    );
    let (phase_tx, phase_rx) = tokio::sync::oneshot::channel::<()>();
    let mut phase_tx = Some(phase_tx);
    let mut phase_give_up: Option<io::Error> = None;
    let shutdown = async move {
        tokio::select! {
            _ = shutdown => {}
            _ = phase_rx => {}
        }
    };
    use crate::args::NodeKind;
    use std::time::Duration;
    use wz::runtime_tokio::accept_loop::{peer_loop, AcceptEvent, FaceSources};
    use wz::runtime_tokio::router_forward::TokioRouter;
    use wz::runtime_tokio::routing_policy::{
        default_autoconnect_matcher, interval_from_freq, AutoConnect, DownsamplingMessage,
        DownsamplingRule, InterceptorConfig, InterceptorFlow, InterceptorLink, LowPassMessage,
        LowPassRule, WhatAmI, Zid,
    };
    use wz::runtime_tokio::sync::PlainMutex;
    // Per-peer routing zid: see `crate::args::resolve_node_zid`. (The periodic self-flood
    // cadence lives in the forwarder itself — R311rf, on the
    // FaceForwarder seam — so this demo owns no flood timer.)
    //
    // Cadence of the DEMO APPLICATION driver (not the protocol flood): a
    // `--publish` peer originates a data Put each tick, and every peer observes
    // its received-data count. Fast enough to publish soon after convergence.
    const APP_TICK_MS: u64 = 250;

    // R311y406 — thread the peer's server cert (PeerOpts.{tls,quic}_cert/key) into
    // the bind's AcceptConfig via the SAME build_accept_config the one-shot `--listen`
    // and `--router` (R311y405) use, so a `--peer tls/...` / `--peer quic/...` presents
    // its cert (was bind_endpoint's cert-free default -> cert-absence reject). A
    // cert-free transport (tcp/ws/udp) keeps its None slots and binds unchanged.
    let accept_cfg = build_accept_config(
        &opts.tls_cert,
        &opts.tls_key,
        &opts.tls_client_ca,
        &opts.quic_cert,
        &opts.quic_key,
        &tuning.link_defaults,
    )?;
    // R2099 (item 512) — bind EVERY member of `listen/endpoints`, not the first.
    let listeners = bind_all_endpoints(
        listen,
        &accept_cfg,
        if opts.as_client {
            "client-node"
        } else {
            "peer"
        },
        opts.listen_phase,
        opts.listen_retry,
    )
    .await?;
    // Non-IP-safe addressing (R311y397): the "listening on" log + the self dial
    // locator render from the per-variant display (`local_addr_display`, total
    // over every transport), taken from the FIRST bound listener (R2099: the
    // one the operator wrote first; `bind_all_endpoints` rejects an empty list,
    // so the index is total).
    let primary = &listeners[0];
    let local_display = primary.local_addr_display()?;

    // This peer's routing zid (the mesh routing graph keys on it). R2883: a
    // configured `--zid`, else a random one, for every transport alike.
    let node_zid: Vec<u8> = crate::args::resolve_node_zid(zid_override)?;
    log::info!("wz-ap-demo peer: zid {}", zid_hex(Some(&node_zid)));

    // Parse the outbound dial targets. R2233 (open-debt item 585) — this comment
    // used to read "TCP socket addresses for this atom. Only the DIAL side is
    // TCP-only; the LISTEN side is transport-general", and that asymmetry is gone:
    // both sides carry the whole IP family now, the dial through `dial_locator`.
    // A malformed target still fails fast rather than silently dropping a mesh link.
    let dials = resolve_dial_targets("peer", dial_targets).await?;

    log::info!(
        "wz-ap-demo peer: listening on {local_display}; dialing {} configured peer(s), \
         holding both directions' faces and forwarding mesh data along the \
         linkstate spanning tree{}",
        dials.len(),
        match (publish_key.is_some(), subscribe_key.is_some()) {
            (true, true) => " (publishing + subscribing)",
            (true, false) => " (publishing)",
            (false, true) => " (subscribing)",
            (false, false) => "",
        }
    );

    // R311rc (c3d-4) — a DISTINCT zid per peer (the mesh routing graph keys on it,
    // so two peers MUST NOT share one). `node_zid` above is the configured
    // `--zid` or a random one (R2883), as a zenoh node's is.
    // The role the node announces, and the session kind that announces it.
    let (role, kind) = if opts.as_client {
        (WhatAmI::Client, NodeKind::ClientNode)
    } else {
        (WhatAmI::Peer, NodeKind::Peer)
    };
    let params = demo_session_init_params(kind, node_zid, &tuning)?;

    // R311rb/rf — the peer maintains a linkstate-peer routing graph: each held
    // face feeds the topology graph (the `RouterForwarder`'s north net), which floods its
    // own link-state on its OWN periodic tick and bootstraps each new neighbour
    // at face-up, so the mesh converges for every peer_loop caller (the flood
    // is on the FaceForwarder seam now, not a hand-rolled select here).
    // `WhatAmI::Peer` is this node's role; `params.zid` is its id. `new` takes a
    // `Zid`; the self zid is this node's own (trusted) identity, so the
    // infallible `Zid::from_slice` is the right boundary ctor (a wire zid would
    // use the validating `Zid::try_from`). Borrows `params.zid`, leaving it owned
    // by `params` to pass on to peer_loop below.
    // R2112 (open-debt items 102 + 210) — the `timestamping.enabled` map this
    // node runs with, resolved against the role it ANNOUNCES. The forwarder is
    // seeded with `WhatAmI::Peer` and resolves the same map against that same
    // role, so the two cannot disagree about which entry applies.
    // R2626 — `--drop-future-timestamp` rides the same section. Applied as a
    // builder because it is not role-resolved: upstream reads it once as a plain
    // bool, unlike the map above.
    //
    // Item 751, step 7b — the peer node is the region-hat forwarder at node mode
    // Peer (`docs/peer-region-hats.md`), the forwarder the router host runs, with
    // the peer hat in `North` and a broker hat for the clients south of it.
    // A client node runs the pin's client hat in `North`, as the node engine opens one
    // (`RouterForwarder::for_node` at Client); a peer runs the peer hat.
    // The forwarder's machines read the node's snapshot, the one its sessions are handed, and its
    // clock the node's runtime limits.
    let forwarder = TokioRouter::for_node_with_clock(
        role,
        Zid::from_slice(&params.zid),
        wz::runtime_tokio::router_forward::router_clock(),
        opts.timestamping.map_for(role),
        &params.policy,
        &tuning.runtime_limits,
    );
    // The node's one count of the entities it hosts on the forwarder.
    let ids = wz::runtime_tokio::router_forward::NodeIds::new();
    let forwarder = forwarder
        .with_limits(&params.limits)
        .with_drop_future_timestamp(opts.timestamping.drop_future_timestamp())
        // Item 751, step 7d — the south partition, before ANYTHING else is set on the hats: it
        // rebuilds them, so a mode chosen first would be lost, and the hats a face joins are the
        // ones it keeps. The face loop reads it back off the forwarder for every session it opens.
        .with_south_partition(opts.south_partition.clone());
    refuse_a_refused_clock(&forwarder.node_hlc())?;
    // `--peer-mode` (zenoh `routing.peer.mode`). Set BEFORE any face registers,
    // because the mode governs how the very first inbound flood is ingested; a
    // node that learned one flood in the wrong mode has already mis-shaped its
    // graph. Default `linkstate` — see the flag's doc for why wz does not adopt
    // zenoh's `peer_to_peer` default here. On the region-hat forwarder it is the
    // mode of the north peer hat (`set_peer_region_full_linkstate`), which is
    // wz's link-state peer extension as a flag of that hat.
    forwarder.set_peer_region_full_linkstate(opts.full_linkstate);
    // A publisher of upstream asks for the subscribers of its key (`declare_publisher` sends the
    // interest), and the router's peer hat tells a peer below it a declaration only for an
    // interest it holds: this peer's `--publish` is such a publisher, and says so before any
    // face registers, so that the interest goes to each router it links to as the face comes up.
    if let Some(key) = publish_key {
        // The number of that interest: one per publisher.
        const PUBLISH_INTEREST_ID: u64 = 1;
        // Under `aggregation/publishers` the interest names the aggregate that
        // includes the key, as upstream's session asks.
        let asked = opts.aggregation.publisher_aggregate(key).unwrap_or(key);
        forwarder.declare_local_interest(PUBLISH_INTEREST_ID, asked, false);
    }
    // R311y512 — `--interest-timeout <ms>` (zenoh `routing.interests.timeout`): how long an
    // interest this node BROKERS to a gateway waits for that gateway's final before the sweep
    // finalizes the client anyway. The broker is the region-hat forwarder's own
    // (`router_forward::brokered_interest`); the default is zenoh's 10 s.
    #[cfg(feature = "routing-interest-pending-gc")]
    if let Some(ms) = opts.interest_timeout_ms {
        forwarder.set_interest_timeout(std::time::Duration::from_millis(ms));
    }
    // Advertise this peer's listen address as its dial locator BEFORE the first
    // face registers, so self's first FULL flood already carries it. A neighbour
    // then learns where to reach this peer (the discovery data — what a future
    // gossip/autoconnect step dials). The locator comes from the listener's
    // `advertised_locator()` (R311y397 dropped the `tcp/` hardcode for
    // `transport_name()`; R311y470 moved it off that to the advertised-scheme SSOT,
    // because `transport_name()` is a LOG word and on two variants is not a dialable
    // scheme — `unixsock` vs zenoh's `unixsock-stream`, and `quic-datagram`, which
    // zenoh spells `quic/<addr>?rel=0`). These strings are FLOODED to peers, so a
    // wrong scheme is a wire defect, not a cosmetic one.
    //
    // An unspecified IP bind (0.0.0.0 / [::], the deploy default) is NOT a dialable
    // address: advertising `tcp/0.0.0.0:<port>` hands a peer a locator it cannot
    // connect to. zenoh expands an unspecified bind to the host's concrete
    // interface addresses (`io/zenoh-link-commons/src/listener.rs:115-145`);
    // until wz mirrors that, advertise nothing rather than a bogus locator —
    // topology still converges, only the (not-yet-consumed) dial hint is withheld.
    // A non-IP listen (unixpipe / …) has no wildcard bind, so it advertises its
    // scheme+path unconditionally (the R311y396 run_router_hat discipline).
    //
    // R2099 (item 512) — one locator per BOUND listener, not one for the first.
    // The list is what a neighbour dials, so a node that binds two addresses and
    // advertises one is reachable by luck; zenoh's `print_locators` publishes
    // `manager().get_locators()`, which is every added listener's locator.
    let self_locators: Vec<String> = listeners
        .iter()
        .filter_map(|listener| match listener.local_addr().ok() {
            Some(addr) if !addr.ip().is_unspecified() => {
                Some(listener.advertised_locator(&addr.to_string()))
            }
            Some(addr) => {
                log::warn!(
                    "listen address {addr} is unspecified (bind-all); advertising no dial \
                     locator (interface expansion is a tracked follow-up)"
                );
                None
            }
            None => listener
                .local_addr_display()
                .ok()
                .map(|display| listener.advertised_locator(&display)),
        })
        .collect();
    // R311y471 — log what we advertise. Until this line the advertised locator was
    // reachable only through an adminspace query, which is why R311y470's two
    // undialable schemes (`unixsock/<path>`, `quic-datagram/<addr>`) survived: no
    // e2e could see the string wz actually put on the wire, so every interop test
    // hand-composed the locator for BOTH sides and agreed with itself. This makes
    // the advertise path observable, so a foreign peer can be handed the string wz
    // chose rather than one the test wrote.
    for locator in &self_locators {
        log::info!("wz-ap-demo: ADVERTISED SELF LOCATOR {locator}");
    }
    // Clone so `self_locators` survives for the §5.23 admin handler below (the
    // forwarder-hosted admin's `local_data` advertises the same dial locators).
    forwarder.set_self_locators(self_locators.clone());

    // R311y846 — and the same strings go into the Hello this peer answers Scouts
    // with, so the node a foreign scouter discovers is dialable at the address
    // its own neighbours were flooded. Started HERE, after the advertise decision
    // and before the face loop: a responder that came up first would answer with
    // a locator list it did not have yet.
    #[cfg(feature = "scouting-responder")]
    if let Some(scout_socket) = opts.scout_listen.as_ref() {
        spawn_scouting_responder(
            scout_socket,
            &params.policy,
            role,
            &params.zid,
            self_locators.clone(),
        )
        .await?;
    }

    // §5.16 interceptor pipeline — assemble ONE InterceptorConfig from the
    // opt-in flags and install it via the single config seam (the wz mirror of
    // zenoh's interceptor_factories(config)), in zenoh's fixed factory order.
    // Absent every flag the config is empty and both chains stay empty (access
    // control disabled, every message admitted).
    let mut interceptor_config = InterceptorConfig::default();

    // R311y48 — the deny-policy SSOT: BOTH the startup `--acl-deny` flag AND the runtime
    // config-write drain (`@/<zid>/peer/config/acl-deny`) build their policy through
    // `crate::sessions_access::deny_policy`, so the two paths produce byte-identical rules
    // from one definition (the §5.16 rule set is not duplicated across setup and
    // reconfigure), and a `--sessions` group's `access.acl_deny` is the same one.
    let acl_deny_policy = |deny_keyexpr: &str| crate::sessions_access::deny_policy(deny_keyexpr);

    // `--acl-deny <keyexpr>`: opt this peer into §5.16 access control at STARTUP —
    // both dropped (not relayed onward), the wz analogue of a router carrying an
    // IngressAclEnforcer. (The same deny is also reachable at RUNTIME via a remote
    // config-write under `--config-writable`, below.)
    if let Some(deny_keyexpr) = interceptors.acl_deny.as_deref() {
        log::info!("wz-ap-demo peer: access control enabled (--acl-deny {deny_keyexpr})");
        interceptor_config.acl = Some(acl_deny_policy(deny_keyexpr));
    }

    // `--downsample <keyexpr>`: opt this peer into §5.16 downsampling (QoS) — the
    // rate-limit sibling of the ACL on the SAME interceptor chain. A governed
    // message is admitted at most once per interval; faster ones are dropped. Off
    // by default. Composes with `--acl-deny` (both run on the chain, both flows).
    //
    // R311y452 — the rate comes from `--downsample-freq <hz>` in zenoh's own
    // config unit (`DownsamplingRuleConf.freq`, a maximum frequency in Hertz),
    // defaulting to the 2 Hz that IS the 500 ms this flag has always meant, and
    // routed through the `interval_from_freq` SSOT so the demo cannot drift from
    // upstream's mapping. `0` is upstream's DROP-ALL rule. As with the low-pass
    // knob, the rule spells out every message KIND and both FLOWS: zenoh's
    // `messages` is a required non-empty list with no all-kinds default, so a knob
    // meaning "rate-limit this keyexpr" has to enumerate them.
    if let Some(downsample_keyexpr) = interceptors.downsample.as_deref() {
        /// The `--downsample` rate when `--downsample-freq` is absent — 2 Hz,
        /// i.e. the 500 ms interval the flag alone meant before R311y452.
        const DEFAULT_DOWNSAMPLE_FREQ_HZ: f64 = 2.0;
        let freq = match interceptors.downsample_freq.as_deref() {
            None => DEFAULT_DOWNSAMPLE_FREQ_HZ,
            Some(raw) => match raw.parse::<f64>() {
                Ok(hz) => hz,
                Err(_) => {
                    log::warn!(
                        "wz-ap-demo peer: --downsample-freq '{raw}' is not a frequency in Hz; \
                         falling back to {DEFAULT_DOWNSAMPLE_FREQ_HZ}"
                    );
                    DEFAULT_DOWNSAMPLE_FREQ_HZ
                }
            },
        };
        let min_interval = interval_from_freq(freq);
        // R311y453 — the two SUBJECT axes. An absent knob leaves its axis EMPTY,
        // which does not narrow (zenoh's `link_protocols: None` / `interfaces:
        // None`). An unparseable protocol name is a hard error rather than a
        // silent no-op: a deploy that meant to narrow the rule and instead got an
        // unnarrowed one would enforce MORE than it asked for, which is exactly
        // the class of silent misconfiguration this axis exists to prevent.
        let link_protocols = match interceptors.downsample_link_protocol.as_deref() {
            None => Vec::new(),
            Some(name) => match InterceptorLink::from_config_str(name) {
                Some(link) => vec![link],
                None => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "--downsample-link-protocol '{name}' is not a known link \
                             protocol (tcp/udp/tls/quic/quic-datagram/serial/unixpipe/\
                             unixsock-stream/vsock/ws)"
                        ),
                    ));
                }
            },
        };
        let interfaces: Vec<String> = interceptors
            .downsample_interface
            .as_deref()
            .map(|nic| vec![nic.to_owned()])
            .unwrap_or_default();
        log::info!(
            "wz-ap-demo peer: downsampling enabled (--downsample {downsample_keyexpr} \
             @ {freq}Hz -> {min_interval:?}, link_protocols {link_protocols:?}, \
             interfaces {interfaces:?})"
        );
        interceptor_config.downsampling = vec![DownsamplingRule {
            key_exprs: vec![downsample_keyexpr.to_owned()],
            min_interval,
            messages: DownsamplingMessage::ALL.to_vec(),
            flows: InterceptorFlow::ALL.to_vec(),
            link_protocols,
            interfaces,
        }];
    }

    // `--max-payload <bytes>`: opt into §5.16 access-quota (a per-key message-size
    // cap, zenoh low_pass) on EVERY keyexpr — a message whose payload PLUS
    // attachment exceeds the limit is dropped. The third interceptor kind on the
    // chain. Off by default; a non-numeric value is ignored with a warning.
    //
    // R311y451 — the rule spells out every message KIND and both FLOWS. zenoh's
    // `messages` is a required non-empty list with no "all" default, so a knob
    // meaning "cap this node's whole message surface" has to enumerate the four
    // kinds; `flows` defaults to both upstream and does so here.
    if let Some(max_payload) = interceptors.max_payload.as_deref() {
        match max_payload.parse::<usize>() {
            Ok(max_payload_size) => {
                log::info!("wz-ap-demo peer: low-pass enabled (--max-payload {max_payload_size}B)");
                interceptor_config.low_pass = vec![LowPassRule {
                    key_exprs: vec!["**".to_owned()],
                    max_payload_size,
                    messages: LowPassMessage::ALL.to_vec(),
                    flows: InterceptorFlow::ALL.to_vec(),
                    link_protocols: Vec::new(),
                    interfaces: Vec::new(),
                }];
            }
            Err(_) => log::warn!(
                "wz-ap-demo peer: --max-payload '{max_payload}' is not a byte count; ignored"
            ),
        }
    }

    // R311y41/y43 — the interceptor install routes deploy-opts -> WzConfig ->
    // forwarder through the typed config, now via the `InterceptorSink` TRAIT SEAM
    // (R311y43: WzConfig drives an abstract sink, decoupled from the concrete
    // RouterForwarder — the same seam a runtime reconfigure re-uses, so setup
    // and runtime share ONE code path). The startup log shows the read-at-open
    // mirror.
    //
    // R311y45 (§5.23 Phase 2b) — the node's config SSOT is now a SHARED
    // `Rc<RefCell<WzConfig>>` (single-task node, so Rc/RefCell not Arc/Mutex). The
    // forwarder-drive installs from it; under `--config-queryable` the
    // forwarder-hosted admin handler reads the SAME instance per query. ONE
    // WzConfig both drives the forwarder AND answers the admin GET — the runtime
    // composition the y42 finding asked for, now STRUCTURALLY closed (one Rc, two
    // surfaces; the Phase-1 deferred sharing primitive lands here with the admin
    // handler as its genuine 2nd holder). CAVEAT: `to_admin_json` serves only the
    // READ-AT-OPEN fields (batch/lease/whatami), handshake-fixed — so a GET cannot
    // OBSERVE a runtime change and the single-instance-ness is a structural
    // property, not a wire-observable one. Live-reconfigure-over-wire visibility
    // (interceptor config in the JSON) is a deferred §5.23 layer.
    let cfg = wz::runtime_tokio::config::WzConfig::from_init_params(&params)
        .with_interceptors(interceptor_config)
        // R311y849 — the SAME schedule the accept loop below is handed. Applied
        // here rather than left at the `WzConfig` default because this instance
        // is what the `--config-queryable` admin GET renders: before this round a
        // peer could be told a cadence, run it, and REPORT zenoh's default, which
        // is worse than not honouring the flag at all -- the operator's own
        // introspection would confirm the wrong answer.
        .with_connect_retry(opts.connect_retry);
    // R311y213 — route --max-links through the shared WzConfig (the config SSOT) so
    // the ONE instance handed to BOTH the aggregation loop (below, via
    // FaceSources.max_links) AND the --config-queryable admin handler is the single
    // budget source — never a config-vs-reality desync (the shared instance is
    // structural; to_admin_json does not yet render max_links). Shadowing (not a
    // `mut` binding) keeps the non-multilink build free of an unused_mut under
    // warnings=deny.
    #[cfg(feature = "transport-multilink")]
    let cfg = cfg.with_max_links(max_links);
    // R2758 — the same routing, for the same reason the comment above gives:
    // the ONE shared instance feeds both `FaceSources.max_sessions` and the
    // admin GET, so the bound a node runs and the bound it reports cannot
    // diverge. Ungated, because every build has the bound.
    let cfg = cfg.with_max_sessions(opts.max_sessions);
    #[cfg(feature = "transport-qos")]
    let cfg = cfg.with_qos(qos);
    // §5.23 adminspace-read / -write — the startup permits land in the SAME shared
    // config both admin hosts read, rather than being captured as two independent
    // bools at two setup sites. That is what makes them LIVE: zenoh re-reads
    // `conf.adminspace.permissions()` inside each admin handler
    // (`net/runtime/adminspace.rs:394` write, `:456` read), so the gate follows a
    // runtime config change; a captured bool cannot. `--no-admin-read` and
    // `--config-write-permit` set the initial values here and nowhere else.
    //
    // NOT `#[cfg(feature = "adminspace-core")]`: wz-ap-demo declares no such feature
    // of its own — `routing-peer` (which gates this whole function) pulls
    // `wz/adminspace-core`, so that cfg would be permanently FALSE and this line
    // would silently never run.
    let cfg = cfg.with_admin_permissions(wz::runtime_tokio::adminspace::AdminSpacePermissions {
        read: !no_admin_read,
        write: config_write_permit,
    });
    // §5.23 `adminspace-core` — the initial `metadata`, into the SAME live config
    // the admin host reads per GET, so a runtime write replaces it there.
    let cfg = with_metadata_flag(cfg, opts.metadata.as_ref());
    // Step 7b — `Arc<PlainMutex<_>>` and not `Rc<RefCell<_>>`: the region-hat forwarder is
    // shared between threads, so the handlers it hosts are `Send`, and the config the
    // admin handler reads is one they hold.
    let wz_config = Arc::new(PlainMutex::new(cfg));
    {
        let cfg = wz_config.guard();
        log::info!(
            "wz-ap-demo peer config (read-at-open): {}",
            cfg.to_admin_json()
        );
        cfg.install_interceptors(&forwarder);
    }
    // R311y213 — echo the effective aggregation budget. `to_admin_json` above omits
    // max_links (it renders acl/read-at-open fields only), so this is the operator's
    // confirmation that --max-links took effect: `> 1` aggregates N links per peer
    // into one logical session, `1` is the single-link path.
    #[cfg(feature = "transport-multilink")]
    log::info!(
        "wz-ap-demo peer: transport-multilink max_links = {max_links} ({})",
        if max_links > 1 {
            "aggregating"
        } else {
            "single-link"
        }
    );

    // R311y48 (§5.23 Phase 3b) — the config-write INTENT slot. A remote PUT to
    // `.../config/acl-deny` parses to a deny keyexpr that the config-write
    // subscriber handler stashes HERE (wire -> intent); the app-tick loop DRAINS
    // and applies it (intent -> reconfigure). The split is structural: the handler
    // is stored INSIDE the forwarder, so it cannot also hold `&forwarder` to drive
    // the reconfigure (an Rc cycle / borrow conflict); the apply therefore happens
    // at the composition root (run_peer), which owns BOTH the shared WzConfig and
    // `&forwarder`. This keeps the forwarder decoupled from WzConfig — the whole
    // point of the R311y43 `InterceptorSink` seam — and the subscriber handler
    // signature unchanged (`FnMut(&SampleRef<'_>)`, no interceptor-sink param a
    // plain data subscriber would never use).
    let pending_acl_deny: Arc<PlainMutex<Option<String>>> = Arc::new(PlainMutex::new(None));

    // §5.23 adminspace-introspection-handlers — the per-query materialization of the
    // subs/queryables this node knows that the admin GET on
    // `@/<zid>/peer/{subscriber,queryable}/**` replies from. The `--config-queryable`
    // handler is stored INSIDE the forwarder (it cannot hold `&forwarder`, the
    // pending_acl_deny rationale above), so the app-tick loop below — which DOES hold
    // `&forwarder` — re-snapshots this shared buffer from
    // `forwarder.subscriptions()/queryables()` each tick (a FULL
    // re-materialization from the live interest table, never an incremental drifting
    // side-table), and the handler reads it. Always allocated (`AdminDeclaration` is
    // always-compiled, like `AdminSession`); refreshed ONLY under the feature, so a
    // feature-off build leaves it empty and the introspection reply legs compile out.
    let introspection: Arc<PlainMutex<Vec<wz::runtime_tokio::adminspace::AdminDeclaration>>> =
        Arc::new(PlainMutex::new(Vec::new()));

    // R311y473 (§5.23) — the admin `local_data` `sessions[]` buffer. Shares the
    // shape and the REASON of `introspection` directly above: the
    // `--config-queryable` handler lives INSIDE the forwarder and therefore cannot
    // also hold `&forwarder`, so the app-tick loop — which does — re-snapshots
    // `forwarder.admin_sessions()` here each tick and the handler reads it.
    //
    // Freshness is therefore one app-tick, exactly as for the introspection buffer.
    // That is why a caller waits for a node-side event (the face-up / aggregation
    // log line) before asserting on an admin GET, rather than racing the tick.
    let admin_sessions: Arc<PlainMutex<Vec<wz::runtime_tokio::adminspace::AdminSession>>> =
        Arc::new(PlainMutex::new(Vec::new()));

    // `--config-queryable`: §5.23 Phase 2b — host this peer's adminspace on the
    // forwarder. A querier's GET for `@/<zid>/peer/config` routes to A's
    // forward_request, finds no remote queryable (the admin key is self-unique),
    // self-dispatches (R311y44) to this handler, which reads the shared WzConfig
    // (its read-at-open mirror) per query and replies via the `answer_admin_query`
    // SSOT (the SAME answerer `Session::declare_adminspace` uses). The reply unwinds
    // to the querier. `sessions[]` is empty — the live forwarder-faces enumeration
    // is a documented deferral; the config GET (the §5.23 headline) does not need it.
    //
    // R2844 — the node's stats registry: the face loop records every face into
    // it, and the metrics leg below serves a snapshot of it. `None` in a build
    // without `transport-stats`, which the library decides.
    let node_stats = wz::runtime_tokio::node_stats::NodeStats::for_node(
        &wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&params.zid),
        params.whatami,
        env!("CARGO_PKG_VERSION"),
    );
    // `stats/filters`: every face this node opens counts its payloads under
    // them. A build without the registry has refused a non-empty list already.
    if let Some(stats) = &node_stats {
        stats.set_key_filters(tuning.stats_filters.clone());
    }
    if config_queryable {
        use wz::runtime_tokio::adminspace::{
            admin_config_key, admin_queryable_key, answer_admin_query, AdminAnswerCtx,
            AdminAnswerOutcome,
        };
        #[cfg(feature = "adminspace-router-linkstate")]
        use wz::runtime_tokio::adminspace::{answer_router_admin_query, AdminRouterCtx};
        use wz::runtime_tokio::query_sink::{QueryRef, ReplyOut};
        use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;
        let zid_hex = zid_to_zenoh_hex(&params.zid);
        // SSOT-derive the role from the same `params.whatami` the config body's
        // `to_admin_json` serializes — a literal would risk the admin keyexpr /
        // reply-key role diverging from the served `"whatami"` if the role changed.
        let whatami_str = params.whatami.to_str();
        let version = env!("CARGO_PKG_VERSION").to_string();
        let locators = self_locators;
        let queryable_key = admin_queryable_key(&zid_hex, whatami_str);
        let config_key = admin_config_key(&zid_hex, whatami_str);
        let shared = wz_config.clone();
        // The introspection buffer the app-tick re-snapshots; the handler reads the
        // node's own declared subs/qabls from it per query (empty when the feature is
        // off — never refreshed — so the reply legs stay inert).
        let introspection_h = introspection.clone();
        // R311y473 — the app-tick-refreshed held-face snapshot (see its declaration).
        let sessions_h = admin_sessions.clone();
        // R311y276 (§5.23 adminspace-read) — resolve the GET permit through the
        // library admin_read_permit cfg site (the read-side mirror of the
        // config-write host's admin_write_permit): --no-admin-read ->
        // permissions.read=false -> under the adminspace-read cfg the handler answers
        // nothing (answer_admin_query returns on !ctx.read, only the Final unwinds);
        // with the gate compiled out it stays permissive (value ignored).
        //
        // Resolved PER GET off the shared config, not once at setup: that is the
        // whole of zenoh's gate, which re-reads the live config inside the admin
        // handler (`net/runtime/adminspace.rs:456-457`). The `to_admin_json` read on
        // the next line already worked this way; the permit did not, which is why a
        // runtime permission change could not reach it.
        log::info!(
            "wz-ap-demo peer: adminspace read permit = {}",
            wz::runtime_tokio::admin_read_permit(&shared.guard().admin_permissions())
        );
        // R2684 (§5.23 `adminspace-router-linkstate`) — this peer's OWN link-state
        // graph, as the read-only render seam its `linkstate/<region>` leg needs.
        //
        // Minted BEFORE the closure and moved in, for the reason the introspection
        // and sessions buffers above are: the handler is registered INTO the
        // forwarder, so it cannot borrow the forwarder at query time. The view
        // renders LIVE per GET rather than from a snapshot.
        //
        // Upstream answers the region of every peer and router hat
        // (`zenoh/src/net/runtime/adminspace.rs` @
        // `fn linkstate_data(prefix: &keyexpr, context: &AdminContext, query: Query) {`).
        #[cfg(feature = "adminspace-router-linkstate")]
        let linkstate_view = forwarder.linkstate_regions_view();
        let node_stats_h = node_stats.clone();
        let handler = move |view: &QueryRef<'_>,
                            out: &mut dyn ReplyOut,
                            _: wz::runtime_tokio::router_forward::EntityId| {
            let admin_read =
                wz::runtime_tokio::admin_read_permit(&shared.guard().admin_permissions());
            let config_json = shared.guard().to_admin_json();
            // §5.23 `adminspace-core` — per GET off the same live config, as
            // upstream reads it inside its handler.
            let metadata_json = String::from(shared.guard().admin_metadata_json());
            // R2844 — the NODE's registry, which the face loop fills with every
            // face this peer holds. This was `None` since R311y810: wz's counters
            // are per-session and this node holds N faces, and there was no
            // counterpart to upstream's one registry to serve instead.
            let stats = node_stats_h
                .as_ref()
                .map(wz::runtime_tokio::node_stats::NodeStats::snapshot);
            let ctx = AdminAnswerCtx {
                zid_hex: &zid_hex,
                whatami: whatami_str,
                version: &version,
                locators: &locators,
                metadata_json: &metadata_json,
                read: admin_read,
                stats: stats.as_ref(),
                // R2859 — this peer joins no data-plane group (the router host
                // is the one run mode that runs a group face), so it lists no
                // multicast member.
                multicast_peers: &[],
            };
            // R311y237 — the node's compiled-in plugin registry (wz-native subsystem
            // set; e.g. storage_manager under `storage-backend`). Empty without the
            // feature so the answerer's `plugins` param stays signature-stable.
            #[cfg(feature = "adminspace-plugins-handlers")]
            let plugins = wz::runtime_tokio::compiled_plugins();
            #[cfg(not(feature = "adminspace-plugins-handlers"))]
            let plugins: Vec<wz::runtime_tokio::adminspace::AdminPlugin> = Vec::new();
            // R311y473 — the LIVE held-face enumeration, replacing the empty slice
            // the §5.23 host shipped as a documented deferral. Resolved per query
            // (never a retained side-table), like `introspection` above.
            let sessions = sessions_h.guard();
            if answer_admin_query(
                view,
                out,
                &ctx,
                &sessions,
                &introspection_h.guard(),
                &plugins,
                &config_json,
            ) == AdminAnswerOutcome::DeniedRead
            {
                // zenoh's deny diagnostic (`adminspace.rs:458-461`). The write host
                // below has always logged its deny; the read host denied silently,
                // so an operator who revoked reads saw nothing in the log.
                log::error!(
                    "{}",
                    wz::runtime_tokio::adminspace::denied_read_diagnostic(view.keyexpr)
                );
            }
            // R2684 — the peer's `linkstate/<region>` leg, the region of its own
            // hat, which upstream serves from a peer as from a router.
            //
            // The empty `successors` is not a placeholder: it is what this node
            // HAS. `route/successor` is read off the router hats alone, and a peer
            // holds none. A client node announces the client role, whose hat holds
            // no graph, so it answers no `linkstate` leg.
            #[cfg(feature = "adminspace-router-linkstate")]
            if whatami_str != "client" {
                let linkstate = linkstate_view.regions_text();
                let rctx = AdminRouterCtx {
                    zid_hex: &zid_hex,
                    whatami: whatami_str,
                    linkstate: &linkstate,
                    successors: &[],
                    read: admin_read,
                };
                let _ = answer_router_admin_query(view, out, &rctx);
            }
        };
        if let Some(id) = host_id(&ids, &queryable_key) {
            forwarder.register_local_queryable(
                id,
                &queryable_key,
                wz::runtime_tokio::adminspace::ADMIN_QUERYABLE_COMPLETE,
                Box::new(handler),
            );
            log::info!("wz-ap-demo peer: adminspace config GET at {config_key}");
        }

        // The resource snapshot, under the extension root beside the router host's, with the same
        // task and the same permit: served only where the node serves its admin space at all.
        #[cfg(feature = "resource-snapshot")]
        {
            use wz::runtime_tokio::adminspace::snapshot_key;
            use wz::runtime_tokio::resource_snapshot_host::SnapshotService;
            // The admin handler above took `zid_hex` by move, so the id is spelled again.
            let snapshot_zid = zid_to_zenoh_hex(&params.zid);
            let snapshot_key = snapshot_key(&snapshot_zid);
            let snapshot_cfg = wz_config.clone();
            let service = SnapshotService::new(&tuning.runtime_limits);
            let messages = forwarder.messages_view();
            // The task runs as long as the node does; its handle is not kept.
            drop(service.spawn(move || messages.reading()));
            let snapshot_handler =
                move |view: &QueryRef<'_>,
                      out: &mut dyn ReplyOut,
                      _: wz::runtime_tokio::router_forward::EntityId| {
                    let read = wz::runtime_tokio::admin_read_permit(
                        &snapshot_cfg.guard().admin_permissions(),
                    );
                    if service.answer(view, out, &snapshot_zid, read)
                        == AdminAnswerOutcome::DeniedRead
                    {
                        log::error!(
                            "{}",
                            wz::runtime_tokio::adminspace::denied_read_diagnostic(view.keyexpr)
                        );
                    }
                };
            if let Some(id) = host_id(&ids, &snapshot_key) {
                forwarder.register_local_queryable(
                    id,
                    &snapshot_key,
                    true,
                    Box::new(snapshot_handler),
                );
                log::info!("wz-ap-demo peer: resource snapshot hosted at {snapshot_key}");
            }
        }
    }

    // `--session-lifecycle`: host the session lifecycle queries -- close a session
    // by its peer's zid and be told what happened, and ask which verbs this node
    // has. Independent of `--config-queryable`: it is not an upstream admin leg but
    // a wz-native one, and a node may serve either alone. A verb is carried out only
    // for a commander a row of the `--node-declaration` names, as the key of the asking
    // link proved it; every other is answered `refused`, and a build without
    // `session-close-ingress` hosts nothing and says so.
    #[cfg(feature = "session-close-ingress")]
    if session_lifecycle {
        // The file was read when the arguments were, so a malformed one stopped the demo
        // there; this is the same reading.
        let grants = declared_session_grants(node_declaration.as_deref()).unwrap_or_else(|e| {
            log::warn!("wz-ap-demo peer: {e}; every lifecycle verb is refused");
            wz::runtime_tokio::lifecycle_query::HeapGrants::default()
        });
        host_session_lifecycle(
            &wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&params.zid),
            params.whatami.to_str(),
            grants,
            lifecycle_node_key(params.whatami.to_str(), opts.tls_key.as_deref()),
            forwarder.lifecycle_directory(),
            // The peer's loop holds no intent it is told of at run time: it dials
            // its static connect list and the peers gossip names, by no machine,
            // so the status query reads its sessions alone; and it has no loop
            // channel to ask a peer to be held through, so it serves no open query.
            LoopLifecycle {
                intent: wz::runtime_tokio::lifecycle_query::NoIntent,
                machines: wz::runtime_tokio::lifecycle_query::NoMachines,
                opener: wz::runtime_tokio::lifecycle_query::NoOpener,
            },
            |pattern, handler| {
                let id = host_id(&ids, pattern).ok_or("no entity id is left")?;
                forwarder.register_local_queryable(id, pattern, true, handler);
                Ok::<usize, &str>(0)
            },
        );
    }
    #[cfg(not(feature = "session-close-ingress"))]
    if session_lifecycle {
        let _ = node_declaration;
        log::warn!(
            "wz-ap-demo peer: --session-lifecycle requires the `session-close-ingress` \
             feature; no lifecycle query is hosted"
        );
    }

    // `--config-writable`: §5.23 Phase 3b — host this peer's config-WRITE
    // subscriber on `@/<zid>/peer/config/**` (zenoh's write-only config subscriber
    // pattern, adminspace.rs:350-353). A remote PUT to a config sub-key floods to
    // this node (the subscriber interest routes it here), and the R311y46
    // dispatch_local_subscribers fires this handler — the Push-plane twin of the
    // y44 self-query dispatch the config GET uses. The handler does wire->intent
    // ONLY (parse + stash the deny keyexpr into `pending_acl_deny`); the app-tick
    // loop applies it (intent->reconfigure), where `&forwarder` is reachable.
    //
    // R2822 — hosted only where the write GATE is compiled. A build without
    // `adminspace-write` used to host this subscriber anyway and resolve every
    // permit to `true`, so `--config-writable` on the default binary applied any
    // remote write regardless of `--config-write-permit`. Upstream has no build
    // like that. Here the flag is inert and says why, the same lockstep
    // `--connect-after` keeps with `router-connect-reconcile`.
    #[cfg(not(feature = "adminspace-write"))]
    if config_writable {
        log::warn!(
            "wz-ap-demo peer: --config-writable requires the `adminspace-write` feature; \
             no config-write subscriber is hosted"
        );
    }
    #[cfg(feature = "adminspace-write")]
    if config_writable {
        use wz::runtime_tokio::admin_write_permit;
        use wz::runtime_tokio::adminspace::{
            parse_admin_config_write, AdminConfigWrite, AdminConfigWriteBody,
            AdminConfigWriteOutcome, AdminConfigWriteSpace,
        };
        use wz::runtime_tokio::sink::SampleRef;
        use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;
        let zid_hex = zid_to_zenoh_hex(&params.zid);
        let whatami_str = params.whatami.to_str();
        // R2661 — ONE value for this node's config-write space. It answers what
        // to subscribe to AND whether an arriving keyexpr belongs here, so the
        // pattern/prefix pair this host used to carry (and a third host once got
        // the wrong way round) no longer exists to be mismatched.
        let write_space = AdminConfigWriteSpace::new(&zid_hex, whatami_str);
        let write_key = String::from(write_space.subscription_pattern());
        // R311y51/y52 (§5.23 adminspace-write) — the `permissions.write` gate, the
        // write-side mirror of the adminspace-read GET gate. `--config-writable`
        // HOSTS the write subscriber; `--config-write-permit` PERMITS the writes it
        // receives (two orthogonal controls — the write analogue of
        // declare_adminspace vs declare_adminspace_with_permissions). The embedder's
        // permission struct is built from the flag (read stays permissive); the
        // library `admin_write_permit` (the adminspace-write cfg site) resolves the
        // effective permit — under the gate it reads `permissions.write` (default-deny,
        // zenoh PermissionsConf write:false), with the gate compiled out it is `true`
        // (apply-all, the pre-y51 behavior). The resolved value then flows through the
        // feature-independent parse_admin_config_write SSOT.
        // The permit source is the SHARED config (seeded from --config-write-permit
        // where the instance is built), read per PUT — upstream takes the config lock
        // inside `send_push` for exactly this reason (`adminspace.rs:394-396`).
        let write_cfg = wz_config.clone();
        log::info!(
            "wz-ap-demo peer: adminspace write permit = {}",
            admin_write_permit(&write_cfg.guard().admin_permissions())
        );
        let pending = pending_acl_deny.clone();
        let handler = move |sample: &SampleRef<'_>| {
            // Gate (permissions.write) + decode via the wz-session-core SSOT, the
            // write-side counterpart of answer_admin_query.
            let write_permitted = wz::runtime_tokio::admin_write_permitted(
                sample.keyexpr,
                &write_cfg.guard().admin_permissions(),
            );
            match parse_admin_config_write(
                &write_space,
                sample.keyexpr,
                // R2646 — the sample's OWN kind, not an assumed Put. The
                // forwarder began delivering Del samples this round; passing
                // `sample.payload` alone would have decoded every delete as a
                // write of the empty value.
                AdminConfigWriteBody::of_sample(sample),
                write_permitted,
                // R2658 — the config-key vocabulary, resolved by the library for
                // the same reason `admin_write_permit` above is: the decoder
                // owns wz's five action verbs and takes the config list as a
                // parameter, and a host that picked its own list would classify
                // differently from its neighbour.
                &wz::runtime_tokio::admin_write_knows_config_key,
            ) {
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AclDeny(deny_kx)) => {
                    log::info!("wz-ap-demo peer: config-write received acl-deny {deny_kx}");
                    *pending.guard() = Some(deny_kx);
                }
                // R311y239 — the storage config-hotreload intents (AddStorage / RemoveStorage,
                // decoded only under adminspace-config-hotreload) are recognized but this demo
                // peer hosts no RuntimeStorageManager: the storage-hosting demo run-mode is a
                // deferred follow-up (run_peer is forwarder-based, no single Session for
                // add_storage), so log + ignore rather than apply. The arm is always compiled
                // (the variants are always present) even when the parse never produces them.
                //
                // R2646 — the message no longer says "storage intent". It has not been only
                // storage intents since R2644 gave the decoder the generic `SetKey`, and this
                // round adds `RemoveKey`: an operator who writes a config PATH at this peer was
                // being told the node lacked a storage manager, which is true and irrelevant.
                // What this arm actually means is "decoded, and this host applies only
                // acl-deny", so that is what it says.
                AdminConfigWriteOutcome::Apply(other) => log::warn!(
                    "wz-ap-demo peer: config-write intent {other:?} decoded but this demo peer \
                     applies only acl-deny (it hosts no storage manager and holds no live config \
                     to write); ignored"
                ),
                // permissions.write=false — zenoh logs this at error (adminspace.rs:397).
                AdminConfigWriteOutcome::Denied => log::error!(
                    "wz-ap-demo peer: config-write DENIED \
                     (adminspace.permissions.write=false; grant with --config-write-permit); \
                     ignored {}",
                    sample.keyexpr
                ),
                AdminConfigWriteOutcome::Malformed => {
                    log::warn!("wz-ap-demo peer: config-write acl-deny with empty payload; ignored")
                }
                // R2658 — the message no longer says "only acl-deny is
                // recognized". Since this round the decoder routes on the two
                // VOCABULARIES rather than on the key's shape, so reaching here
                // means the sub-key is in neither: not one of wz's action verbs,
                // and not a config key this build's registry carries. Naming
                // that is the whole value of the outcome — the previous wording
                // would have sent an operator looking for a typo in `acl-deny`
                // after mistyping a config path.
                AdminConfigWriteOutcome::UnknownKey(key) => log::warn!(
                    "wz-ap-demo peer: config-write unknown key '{key}' (it is neither a config \
                     key this build carries nor one of wz's config-write actions); ignored"
                ),
                // R2646 — a DELETE of one of wz's action-named sub-keys. Logged
                // distinctly from an unknown key on purpose: the operator spelled a
                // sub-key this node has, and the answer is that deleting it means
                // nothing, not that the node has never heard of it.
                AdminConfigWriteOutcome::NotDeletable(key) => log::warn!(
                    "wz-ap-demo peer: config-write DELETE of '{key}' has no meaning (it names an \
                     action, not a config key; delete a config key by its path); ignored"
                ),
                // R2660 — the payload was not text, so nothing was written. Said
                // separately from `Malformed` because that blames the VALUE and
                // this blames the ENCODING, which is upstream's own split.
                AdminConfigWriteOutcome::NotUtf8 => log::error!(
                    "wz-ap-demo peer: config-write payload is not utf8; ignored {}",
                    sample.keyexpr
                ),
                // R2661 — the write is aimed at THIS space but puts a `**` where
                // the space's format writes a one-chunk slot, so which chunks are
                // the sub-key is not decided. Reported rather than dropped: the
                // silent arm below means "not mine", and this one means "mine,
                // and I will not guess".
                AdminConfigWriteOutcome::AmbiguousSpaceAddress => log::error!(
                    "wz-ap-demo peer: config-write key addresses a SET of config spaces \
                     (`**` in the zid or whatami chunk), so its config sub-key is not \
                     determined; ignored {}",
                    sample.keyexpr
                ),
                // The bare `.../config` GET key the `/**` subscriber also matches.
                AdminConfigWriteOutcome::NotAWrite => {}
            }
        };
        if let Some(id) = host_id(&ids, &write_key) {
            forwarder.register_local_subscriber(id, &write_key, Box::new(handler));
            log::info!("wz-ap-demo peer: adminspace config WRITE at {write_key}");
        }
    }

    // `--autoconnect`: opt this peer into gossip-autoconnect. The role matcher is
    // the per-local-whatami SSOT default (a Peer dials discovered routers/peers);
    // the TIE-BREAK now comes from `--autoconnect-strategy` and defaults to
    // `Always`, which is what zenoh defaults to (`DEFAULT_CONFIG.json5`
    // `autoconnect_strategy: { peer: { to_router: "always", to_peer: "always" } }`).
    // R311y431 — it used to be hardcoded to `GreaterZid`, so a deploy could not
    // express zenoh's own default at all; `GreaterZid` is still reachable, and is
    // the double-dial tie-break (of a mutually-discovering pair, only the
    // greater-zid end dials). The forwarder then emits a dial-intent for each
    // admitted discovered peer, and the loop dials it. Absent the flag,
    // `dial_intents` is `None` and the peer dials only its static `--connect`
    // targets (the prior behaviour exactly).
    //
    // R2141 (open-debt item 223) — the channel is built HERE now, because there
    // are two producers that can fill it: the forwarder's gossip emit and the
    // multicast-scouting task below. It exists when EITHER plane is on, and the
    // `dial_tx` clone each takes keeps it open for as long as its producer runs.
    let (dial_tx, dial_intents) = match (
        autoconnect.is_some(),
        #[cfg(feature = "scouting-active")]
        opts.scout_autoconnect.is_some(),
        #[cfg(not(feature = "scouting-active"))]
        false,
    ) {
        (false, false) => (None, None),
        _ => {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            (Some(tx), Some(rx))
        }
    };
    if let Some(strategy) = autoconnect {
        log::info!(
            "wz-ap-demo peer: gossip-autoconnect enabled (--autoconnect, strategy {})",
            strategy.to_config_str()
        );
        let policy = AutoConnect::new(
            Zid::from_slice(&params.zid),
            default_autoconnect_matcher(role),
            strategy,
        );
        forwarder.enable_autoconnect_into(
            policy,
            dial_tx
                .clone()
                .expect("the channel exists when a plane is on"),
        );
    }
    // R2141 — `--scout-autoconnect`: the MULTICAST plane. zenoh's
    // `Runtime::autoconnect_all` — scout the group, and dial every responder the
    // policy admits. Spawned rather than composed into the drive loop for the
    // reason the responder is: it owns a UDP socket and a clock of its own, and
    // the loop that dials owns neither.
    #[cfg(feature = "scouting-active")]
    if let Some(policy_args) = opts.scout_autoconnect.as_ref() {
        spawn_scouting_autoconnect(
            policy_args,
            &params.policy,
            &params.zid,
            dial_tx
                .clone()
                .expect("the channel exists when a plane is on"),
        )
        .await?;
    }
    // The demo's own end is dropped so the channel closes when every producer is
    // gone; each producer holds its own clone.
    drop(dial_tx);

    // Read under ONE guard, before the literal below: a `PlainMutex` is not reentrant, and
    // a guard taken per field would live to the end of the call expression, so the second
    // `.guard()` would wait on the first for ever.
    #[cfg(feature = "transport-multilink")]
    let loop_max_links = wz_config.guard().max_links;
    let loop_max_sessions = wz_config.guard().effective_max_sessions().limit;
    let loop_fut = peer_loop(
        FaceSources {
            // R2099 (item 512) — EVERY bound `listen/endpoints` member, so an
            // inbound peer reaches this node at any address its document named.
            listeners,
            dial_targets: dials,
            // R2233 (open-debt item 585) — the peer's OUTBOUND trust material.
            // Built once here, shared by every dial and every re-dial the loop
            // makes; the default (both CAs absent) is the cert-free mesh, under
            // which a `tls/` or `quic/` target dials to the runtime's typed
            // `Unsupported` rather than to a silent TCP connect.
            dial_config: std::sync::Arc::new(opts.dial_certs.build(&tuning)?),
            dial_intents,
            // A peer node hosts no router multicast ingress plane.
            mcast_ingress: None,
            mcast_members: None,
            mcast_group_subs: None,
            // The runtime connect-list reconcile is a router-hat affordance
            // (`--router-hat --connect-after`); a plain peer node does not host it.
            reconcile: None,
            // R311y213 — the aggregation budget, routed from --max-links through the
            // shared WzConfig (the config SSOT, so the loop and the admin GET agree).
            // `1` = single-link (byte-identical to pre-multilink); `> 1` aggregates
            // that many physical links to a peer zid into ONE logical session.
            #[cfg(feature = "transport-multilink")]
            max_links: loop_max_links,
            // R2758 — the session bound, off the SAME shared WzConfig the admin
            // GET renders, so the loop and the config surface cannot disagree
            // about how many peers this node will hold.
            max_sessions: loop_max_sessions,
            accept: opts.accept,
            ceiling: None,
            peer_board: None,
            // R2095 (open-debt item 513) — the capability offer every face this
            // peer opens carries, dialed and accepted alike (upstream builds
            // `StateOpen` and `StateAccept` from the same manager config; see
            // `FaceSources::offer`). It arrives ALREADY BUILT from `main`'s argv
            // parse, through `mesh_offer`, so the run-mode that dials is not a
            // second place that decides what a flag means.
            //
            // R311y506's declared QoS band is one field of it now. Before R2095
            // it was the ONLY thing this loop could offer, which is why a mesh
            // node's `--lowlatency` / `--compression` / `--shm` reached no wire.
            offer: opts.offer,
            // R311y786 — the re-dial schedule, off the SAME shared WzConfig the
            // admin GET renders, so the peer mesh mode reports the cadence it
            // runs.
            //
            // R311y849 CORRECTS what this comment used to assert. It said "a peer
            // node parses no `--connect-retry` (the flag belongs to
            // `--router-hat`, the run-mode that owns a connect list), so this is
            // the `WzConfig` default" — a divergence written down as a decision,
            // which is the shape R311y838 paid for: the next reader takes it as
            // settled and stops. Its premise was false. `--peer` binds AND dials
            // every `--connect`, and this very field is what paces its re-dials;
            // measured, the flag was accepted and dropped, malformed values
            // included. The value now arrives through `opts`, and the `WzConfig`
            // below carries the same one so the admin GET still renders the
            // cadence actually in force.
            retry: opts.connect_retry,
            // R2844 — the same registry the metrics leg above serves.
            stats: node_stats,
        },
        params,
        TokioTime::new(),
        DEFAULT_OPEN_TICK_MS,
        shutdown,
        {
            // R311y473 — refresh the admin `sessions[]` snapshot on every face
            // event, BEFORE the event is logged, and the order is the point.
            //
            // The app-tick refresh below is a safety net, not the guarantee: it
            // leaves a window in which faces are up and the admin view is still
            // EMPTY, and that window is reached in practice. Measured — the
            // aggregation leg queried immediately after the peer logged its JOIN
            // and read `sessions: []`, while its own twin passed only because a
            // 10s needle timeout happened to let a tick land first. A test that
            // passes for that reason is flaky, and the fix belongs here rather
            // than in a barrier: an admin GET should not depend on tick phase.
            //
            // Refreshing BEFORE the log makes the log line a real happens-before
            // edge for any observer keyed on it, instead of a nearly-always-true
            // race.
            let admin_sessions_ev = admin_sessions.clone();
            let forwarder_ev = &forwarder;
            // R2159 (open-debt item 229) — the CONNECT phase's witness rides the
            // event stream this closure already sees, rather than a second
            // observer: the loop reports a face reaching Established exactly
            // once, here, so counting anywhere else would be counting a
            // different thing.
            let faces_up_ev = connect_faces_up;
            move |event: &AcceptEvent| {
                {
                    let mut buf = admin_sessions_ev.guard();
                    buf.clear();
                    buf.extend(forwarder_ev.admin_sessions());
                }
                // R2951 — this node's own dials only, as upstream counts them.
                if matches!(event, AcceptEvent::FaceUp(face) if face.dialed) {
                    faces_up_ev.set(faces_up_ev.get() + 1);
                }
                log_face_event("peer", event)
            }
        },
        &forwarder,
    );
    tokio::pin!(loop_fut);

    // R311ri (c3c e2e) — a DEMO APPLICATION driver, distinct from the protocol
    // flood (which lives on the FaceForwarder seam, R311rf): on each tick a
    // `--publish` peer ORIGINATES a data Put into the mesh (flooded along its
    // own spanning tree by the forwarder), and EVERY peer observes how many
    // data Pushes it has received, logging the first rise so the e2e witnesses
    // multi-hop delivery. The topology self-flood is NOT here — only the demo's
    // application I/O (publish + observe). The peer loop still drives the flood.
    let mut app_tick = tokio::time::interval(Duration::from_millis(APP_TICK_MS));
    let mut last_data_seen = 0usize;
    let mut announced_interest = false;
    let mut announced_withdrawal = false;
    // R311y220 — one-shot latch so the qos-prioritized origination witness logs ONCE
    // (like `announced_interest`), proving the `--express-high` / `--low` flag actually
    // drove the `publish_qos` branch rather than the DEFAULT `publish` fall-through.
    #[cfg(feature = "transport-qos")]
    let mut announced_qos_publish = false;
    let mut declared = false;
    let mut undeclared = false;
    // R2687 — one-shot latch for the IN-RUN client-sub barrier below, the
    // peer-tier twin of the router hat's `announced_client_sub`. The peer had
    // only the SHUTDOWN witness, which a still-running querier cannot gate on.
    let mut announced_client_sub = false;
    // High-water mark of the topology-graph node count, sampled each tick. The
    // shutdown summary reports THIS, not the live `node_count()`: teardown
    // deregisters every face, and a face-down now GC-prunes the nodes it
    // detached (c3c-3 D3 remove_detached_nodes), so the live graph collapses
    // toward self during shutdown. The peak is the meaningful convergence
    // witness — "this peer's graph held N peers once it had converged" — which
    // is what the e2e asserts on (it must read the converged size, not the
    // mid-teardown remnant).
    let mut peak_nodes = 0usize;
    // High-water mark of the MUTUAL-edge count, sampled each tick — the
    // reciprocal-link witness distinct from `peak_nodes`. An edge forms only
    // when a neighbour's INGESTED link-state advertises a link back to self
    // (`RouterForwarder::north_net_edge_count`), so `peak_edges > 0` proves this peer
    // ingested a FULL-LINKSTATE flood (self-entry `links={self}`), not merely a
    // gossip self-announcement (which bumps `ingested`/`peak_nodes` but carries
    // no reciprocal link → no edge). Sampled at the tick because teardown prunes
    // edges (remove_link), same rationale as `peak_nodes`.
    let mut peak_edges = 0usize;
    // Fires the in-run reciprocal-link witness once, on the positive edge of
    // `edge_count` first rising — the settle barrier an e2e waits on before it
    // graceful-terminates (post-ingest, eliminating the face-UP race).
    let mut announced_reciprocal = false;
    // Fires the in-run ingest witness once, on the positive edge of `ingested`
    // first rising — the post-ingest settle barrier for a peer whose neighbour
    // floods a NODE-only link-state (a gossip `peer_to_peer` peer: `ingested`
    // rises but no reciprocal edge forms, so `announced_reciprocal` never trips).
    let mut announced_ingest = false;
    // Fires the in-run future-push witness once, on the first proactive push.
    let mut announced_future_push = false;
    // R311y48 (§5.23 Phase 3b) — config-write apply state: the deny keyexpr last
    // applied (so a repeated PUT of the same value reconfigures + logs ONCE, not
    // per tick — idempotent), and the high-water interceptor-drop count for the
    // in-run drop witness.
    let mut last_applied_deny: Option<String> = None;
    let mut last_dropped = 0usize;
    // Fires the in-run client-queryable HOSTING witness once, on the positive edge
    // of `client_qabls_seen` first rising — a peer that ingested a co-attached
    // client's DeclareQueryable into `client_qabls` (the R311y177 hosting plane).
    // IN-TICK, not the shutdown block: `client_qabls_seen()` is a LIVE count that the
    // client's pre-shutdown face-down zeroes (deregister drains client_qabls), so a
    // shutdown-latched read would miss it — the log line must be written while the
    // client is still attached so it survives in the captured stderr.
    let mut announced_client_qabl = false;
    // R2950 — the START WINDOW: the application holds its first tick until
    // every dialled peer is up, or `scouting/delay` has passed, as upstream's
    // `start_peer` holds its open back. No dial target, or `connect_scouted`
    // false, is no wait. The face count is `ConnectPhaseWatch`'s witness: this
    // node's own dials, as upstream's start conditions count (R2951).
    let start_gate = opts
        .start_window
        .filter(|_| dial_target_count > 0)
        .map(|w| tokio::time::Instant::now() + w);
    let mut app_started = start_gate.is_none();
    let summary = loop {
        tokio::select! {
            done = &mut loop_fut => break done,
            // R2159 (open-debt item 229) — the DIAL phase's budget elapsing. It
            // fires at most once (`ConnectPhaseWatch::elapsed` pends forever
            // afterwards), and when the verdict is fatal it asks for the SAME
            // graceful shutdown a signal would: the loop tears its faces down,
            // the summary below is printed, and the error is returned at the end.
            _ = connect_watch.elapsed() => {
                if let Some(e) = connect_watch.verdict("peer") {
                    log::error!("wz-ap-demo peer: {e}");
                    phase_give_up = Some(e);
                    if let Some(tx) = phase_tx.take() {
                        let _ = tx.send(());
                    }
                }
            }
            _ = app_tick.tick() => {
                if !app_started {
                    let all_up = connect_watch.faces_up.get() >= dial_target_count;
                    let window_passed =
                        start_gate.is_some_and(|at| tokio::time::Instant::now() >= at);
                    if !all_up && !window_passed {
                        continue;
                    }
                    app_started = true;
                    log::info!(
                        "wz-ap-demo peer: START WINDOW {}",
                        if all_up { "met (every dialled peer up)" } else { "passed" }
                    );
                }
                // The graph's growth, logged at each new peak: the in-run twin of the
                // summary's peak, which a test waits on before it stops a neighbour
                // this peer has not yet counted.
                let nodes_now = forwarder.north_net_node_count();
                if nodes_now > peak_nodes {
                    log::info!("wz-ap-demo peer: topology graph reached {nodes_now} node(s)");
                }
                peak_nodes = peak_nodes.max(nodes_now);
                peak_edges = peak_edges.max(forwarder.north_net_edge_count());
                // The in-run twin of the summary's future-push witness, for the same
                // reason; the count only grows, so the first push is the event.
                if !announced_future_push && forwarder.future_pushes_seen() > 0 {
                    announced_future_push = true;
                    log::info!(
                        "wz-ap-demo peer: pushed a future subscriber ({} push(es) so far)",
                        forwarder.future_pushes_seen()
                    );
                }
                // Ingest witness: this peer decoded a neighbour's link-state flood
                // (the wire control-plane arrived). Logged once, on the positive
                // edge — the post-ingest settle a topology e2e waits on regardless
                // of whether the flood carried a reciprocal link (so a gossip-mode
                // neighbour, which never trips the edge witness below, still has a
                // deterministic barrier).
                if !announced_ingest && forwarder.ingested() > 0 {
                    announced_ingest = true;
                    log::info!(
                        "wz-ap-demo peer: ingested neighbour link-state ({} so far)",
                        forwarder.ingested()
                    );
                }
                // Reciprocal-link witness: a MUTUAL edge appears only once an
                // ingested neighbour flood advertised a link back to self. Logged
                // once, on the positive edge — the deterministic post-ingest signal
                // a full-linkstate federation e2e settles on (and the discriminator
                // a gossip-mode peer never trips: its self-flood carries no links).
                if !announced_reciprocal && forwarder.north_net_edge_count() > 0 {
                    announced_reciprocal = true;
                    log::info!(
                        "wz-ap-demo peer: reciprocal mesh link confirmed ({} edge(s))",
                        forwarder.north_net_edge_count()
                    );
                }
                // Client-queryable HOSTING witness: this peer ingested a co-attached
                // client's DeclareQueryable into `client_qabls` (the R311y177 hosting
                // plane) and self-advertised it into the mesh. Logged once, on the
                // positive edge — the mid-run barrier a cross-impl e2e gates the
                // QUERIER's spawn on, so a query flies only after this peer provably
                // hosts the client queryable. In-tick, not shutdown-latched:
                // `client_qabls_seen()` is a live count the client's teardown
                // face-down zeroes (mirror of the reciprocal/ingest positive edges).
                if !announced_client_qabl && forwarder.client_queryables_seen() > 0 {
                    announced_client_qabl = true;
                    log::info!(
                        "wz-ap-demo peer: learned a client queryable ({} queryable(s))",
                        forwarder.client_queryables_seen()
                    );
                }
                // c3c-3 debt A2 — a `--subscribe` peer declares its interest ONCE.
                // pubsub_tree_change (re_advertise_subscriptions on each tree
                // recompute) re-floods the subscription to peers that join later,
                // so the prior per-tick re-declare workaround is no longer needed.
                // c3c-3 debt A1 — `--unsubscribe-after-data` flips to RETRACTING
                // once the round-trip is confirmed (data received), also once: the
                // undeclare floods the source tree withdrawing this peer's interest
                // at each hop. Self-coordinating, so no timing window is assumed (a
                // peer that joins after the retraction never held the interest, so
                // a retraction needs no re-advertise).
                if let Some(key) = subscribe_key {
                    // Under `aggregation/subscribers` the node declares the aggregate
                    // that includes the key, as upstream's session declares it, and
                    // retracts the same. The callback counts nothing, so what the
                    // aggregate brings beyond the key needs no filtering here.
                    let declared_key = opts.aggregation.subscriber_aggregate(key).unwrap_or(key);
                    if unsubscribe_after_data && forwarder.data_seen() > 0 {
                        if !undeclared {
                            undeclared = true;
                            forwarder.unregister_local_subscriber(declared_key);
                        }
                    } else if !declared {
                        declared = true;
                        // A declaration is its callback, as the pin's session has it
                        // (`docs/peer-region-hats.md`, section 12): the demo counts what
                        // arrives through `data_seen`, so the callback does nothing.
                        if let Some(id) = host_id(&ids, declared_key) {
                            forwarder.register_local_subscriber(id, declared_key, Box::new(|_| {}));
                        }
                        if declared_key != key {
                            log::info!(
                                "wz-ap-demo peer: subscriber {key} declared as aggregate \
                                 {declared_key}"
                            );
                        }
                        // A deterministic barrier for an admin-introspection querier:
                        // the sub is now in `forwarder.subs`, and the introspection
                        // buffer is re-snapshotted at the end of THIS tick (below), so a
                        // querier that waits on this log is guaranteed the admin view
                        // already lists it.
                        log::info!("wz-ap-demo peer: declared subscriber {key}");
                    }
                }
                // R2687 — the IN-RUN client-sub barrier, the peer-tier twin of the
                // router hat's `learned a client sub`. Fires ONCE, from
                // `client_subs_seen()` state, so a test can gate a querier's spawn on
                // this peer provably holding a co-attached client's declaration. The
                // peer had only the SHUTDOWN witness, which is latched for a test that
                // reads stderr AFTER teardown and useless to one that must query while
                // the node runs. Ordered BEFORE the re-snapshot below for the same
                // reason the `declared subscriber` log is: the buffer is rebuilt later
                // in THIS tick, so once this line appears the admin view already lists
                // the client's entry.
                if !announced_client_sub && forwarder.client_subs_seen() > 0 {
                    announced_client_sub = true;
                    log::info!(
                        "wz-ap-demo peer: learned a client sub ({} sub(s))",
                        forwarder.client_subs_seen()
                    );
                }
                // §5.23 adminspace-introspection-handlers — re-snapshot the subs/qabls
                // this node knows into the admin introspection buffer each tick (a FULL
                // re-materialization from the live interest table, never an incremental
                // side-table). Ordered AFTER the declare above so the same tick that
                // declares the --key subscriber also publishes it to the admin view. The
                // queryable buffer is non-empty even here: `--config-queryable`
                // registered the admin queryable itself (self-sourced), which
                // `queryable_sources()` lists — zenoh likewise self-lists its adminspace
                // queryable.
                //
                // R2687 — the sentence that used to end this paragraph ("each entity's
                // source zids become the `peers` bucket ... a peer-tier interest table's
                // sources are peers") is GONE because it stopped being true: the body is
                // now bucketed by the tier that declared each entity, and a co-attached
                // client lands in `clients`.
                #[cfg(feature = "adminspace-introspection-handlers")]
                {
                    use wz::runtime_tokio::adminspace::{AdminDeclaration, AdminEntityKind};
                    // R2687 — the `Sources` body arrives already bucketed by the
                    // TIER that declared each entity, so this host no longer names
                    // a bucket. It used to build one here from a flat zid list —
                    // `peers` filled, `routers` and `clients` hardcoded empty —
                    // which is why a client-attached subscriber was invisible: its
                    // declaration lives in the forwarder's per-face client store,
                    // which the old accessor never read. The hardcoding was the
                    // symptom; the accessor shape that made it the only option was
                    // the cause.
                    // Step 7b — the declarations are the region-hat forwarder's view, the
                    // one the router host reads, so the node's own face is named among
                    // the clients and the node among the peers of what a south region
                    // sourced (`docs/peer-region-hats.md`, section 12).
                    let declarations = forwarder.declarations_view();
                    let mut buf = introspection.guard();
                    buf.clear();
                    buf.extend(
                        declarations
                            .subscribers()
                            .into_iter()
                            .map(|(keyexpr, sources)| AdminDeclaration {
                                kind: AdminEntityKind::Subscriber,
                                keyexpr,
                                sources,
                            }),
                    );
                    buf.extend(
                        declarations
                            .queryables()
                            .into_iter()
                            .map(|(keyexpr, sources)| AdminDeclaration {
                                kind: AdminEntityKind::Queryable,
                                keyexpr,
                                sources,
                            }),
                    );
                    // R2693 — the THIRD leg. Upstream serves five per-entity
                    // handlers and this entry's reason named four; the token one
                    // was claimed by no atom at all until R2691 registered it.
                    // Every upstream hat enumerates tokens, unlike publishers and
                    // queriers where the client and router hats return an empty
                    // map, so no host is excused from this leg by its role.
                    #[cfg(feature = "routing-token-tables")]
                    buf.extend(declarations.tokens().into_iter().map(
                        |(keyexpr, sources)| AdminDeclaration {
                            kind: AdminEntityKind::Token,
                            keyexpr,
                            sources,
                        },
                    ));
                    // R2694 — the FOURTH and FIFTH legs, and the last two
                    // `AdminEntityKind::ALL` names. Unlike the three above they
                    // are not entities: upstream's own oracle test says
                    // "publishers and queriers only exist locally within nodes
                    // that have knowledge of interests"
                    // (`zenoh/src/net/tests/regions/adminspace.rs` @
                    // `NOTE(regions)`), so they are folded from this node's
                    // interest stores and never from the mesh tables. Only the
                    // PEER host owes them: upstream's client and router hats both
                    // return an empty map
                    // (`zenoh/src/net/routing/hat/client/pubsub.rs` @
                    // `fn sourced_publishers`), so the pure-Session host and the
                    // router forwarder emitting nothing here is faithful, not a
                    // second gap.
                    buf.extend(declarations.publishers().into_iter().map(
                        |(keyexpr, sources)| AdminDeclaration {
                            kind: AdminEntityKind::Publisher,
                            keyexpr,
                            sources,
                        },
                    ));
                    buf.extend(declarations.queriers().into_iter().map(
                        |(keyexpr, sources)| AdminDeclaration {
                            kind: AdminEntityKind::Querier,
                            keyexpr,
                            sources,
                        },
                    ));
                }
                // R311y473 (§5.23) — re-snapshot the HELD FACES into the admin
                // `sessions[]` buffer, the same full-re-materialization discipline as
                // the introspection block above (never an incremental side-table).
                //
                // NOT gated on `adminspace-introspection-handlers`: `sessions[]`
                // belongs to `local_data` (adminspace-core), not to the per-entity
                // handlers. And NOT gated on `adminspace-core` either — that is not a
                // wz-ap-demo feature key, only a forwarded one; `run_peer` is
                // `routing-peer`-gated and `routing-peer` pulls `wz/adminspace-core`,
                // which is why the `--config-queryable` block above needs no cfg of
                // its own.
                {
                    let mut buf = admin_sessions.guard();
                    buf.clear();
                    buf.extend(forwarder.admin_sessions());
                }
                if let Some(key) = publish_key {
                    // R311y220 — a `--express-high` / `--low` peer originates its Put
                    // at the selected QoS band via `publish_qos` (making qos
                    // priority-band link selection reachable from the binary); with no
                    // band flag it takes the plain DEFAULT `publish` (byte-identical to
                    // the pre-y220 path). On a non-QoS session the band is a downstream
                    // no-op (the `is_qos()` clamp forces DEFAULT).
                    #[cfg(feature = "transport-qos")]
                    match publish_band {
                        Some(band) => {
                            let (pri, express) = band.priority_express();
                            let _ = forwarder.publish_qos(key, b"wz-mesh-data", pri, express);
                            // Positive, once-only witness that the qos-prioritized
                            // origination path was taken (the e2e asserts this so the
                            // test cannot pass trivially via the DEFAULT `publish`).
                            if !announced_qos_publish {
                                announced_qos_publish = true;
                                log::info!(
                                    "wz-ap-demo peer: originating {band:?} Put via publish_qos \
                                     (priority {pri:?}, express {express})"
                                );
                            }
                        }
                        None => {
                            let _ = forwarder.publish(key, b"wz-mesh-data");
                        }
                    }
                    #[cfg(not(feature = "transport-qos"))]
                    let _ = forwarder.publish(key, b"wz-mesh-data");
                    // Witness the subscription-filtered route: the publisher only
                    // forwards once it has LEARNED an interested subscriber (the
                    // declaration flooded back to it). Logged once, when interest
                    // first arrives — proof the propagation reached the publisher.
                    let interested_now = !forwarder.north_interested(key).is_empty();
                    if !announced_interest && interested_now {
                        announced_interest = true;
                        log::info!(
                            "wz-ap-demo peer: publisher learned subscriber interest ({} peer(s))",
                            forwarder.north_interested(key).len()
                        );
                    } else if announced_interest && !announced_withdrawal && !interested_now {
                        // c3c-3 debt A1 — the retraction reached the publisher: a
                        // learned interest is now gone (non-empty -> empty). A
                        // POSITIVE transition witness (not a flaky non-receipt),
                        // proof the UndeclareSubscriber propagated the full path.
                        announced_withdrawal = true;
                        log::info!(
                            "wz-ap-demo peer: publisher subscriber interest withdrawn"
                        );
                    }
                }
                // R311y48 — the wire driver for a config-write PUT: originate a Put
                // to `--put-key` carrying the `--put-payload` bytes each tick (vs
                // `--publish`'s fixed marker). A remote node uses this to PUT another
                // peer's `@/<A>/peer/config/acl-deny` with the keyexpr to deny.
                if let (Some(k), Some(v)) = (put_key, put_payload) {
                    let _ = forwarder.publish(k, v.as_bytes());
                }
                // R2655 — the DELETE twin of the driver above, on the same tick
                // and for the same reason: a remote node uses it to DELETE a key
                // in another node's `@/<A>/<role>/config/**`, which is the half
                // of upstream's write gate nothing here could reach.
                #[cfg(feature = "pubsub-delete")]
                if let Some(k) = del_key {
                    let _ = forwarder.publish_delete(k);
                }
                // R311y48 — apply a pending config-write: a remote PUT to
                // `.../config/acl-deny` stashed a deny keyexpr; drain it and
                // reconfigure the LIVE forwarder (the Phase-1 InterceptorSink drive),
                // MERGING it into the current interceptor config so the write changes
                // only the ACL slice (the `interceptors()` getter is the read leg).
                // Idempotent: re-applied only when the deny keyexpr CHANGES, so a
                // per-tick PUT of the same value is a no-op and the witness logs once.
                // Drain on its own line so the `RefCell` borrow is released BEFORE the
                // apply body (which re-borrows wz_config) — no nested-borrow fragility.
                let drained = pending_acl_deny.guard().take();
                if let Some(deny_kx) = drained {
                    if last_applied_deny.as_deref() != Some(deny_kx.as_str()) {
                        let mut merged = wz_config.guard().interceptors().clone();
                        merged.acl = Some(acl_deny_policy(&deny_kx));
                        wz_config
                            .guard()
                            .reconfigure_interceptors(merged, &forwarder);
                        log::info!(
                            "wz-ap-demo peer: config reconfigured — now denying {deny_kx}"
                        );
                        last_applied_deny = Some(deny_kx);
                    }
                }
                let seen = forwarder.data_seen();
                if seen > last_data_seen {
                    last_data_seen = seen;
                    log::info!("wz-ap-demo peer: received mesh data ({seen} push(es))");
                }
                // R311y48 — the interceptor-drop witness: a positive-edge log when
                // the forwarder's drop count rises (an ACL/downsample/low-pass drop).
                // After a config-write deny takes effect, the next denied message
                // bumps this — the in-run proof the runtime reconfigure flipped the
                // live verdict.
                let dropped = forwarder.interceptor_dropped();
                if dropped > last_dropped {
                    last_dropped = dropped;
                    log::info!("wz-ap-demo peer: interceptor dropped ({dropped} message(s))");
                }
            }
        }
    };

    log::info!(
        "wz-ap-demo peer: shutdown; dialed {}, accepted {}, served {} peer(s), \
         peak {} concurrent face(s), ingested {} link-state(s), \
         peak {} node(s) in topology graph, {} graph edge(s), {} data push(es) received",
        summary.dialed,
        summary.accepted,
        summary.established,
        summary.peak_concurrent,
        forwarder.ingested(),
        peak_nodes.max(forwarder.north_net_node_count()),
        peak_edges.max(forwarder.north_net_edge_count()),
        forwarder.data_seen()
    );
    // R311y512 — the INTEREST-BROKER witness, on its own line rather than appended to the
    // summary above so the OFF build simply does not print it (the whole block is compiled out)
    // and a test can tell the two builds apart by presence, not by parsing a number out of a
    // shared line. `reaped` is the GC's own counter: it rises only when the tick sweep abandoned
    // a propagated interest whose gateway never answered, which is the event a foreign client
    // observes as its `z_liveliness_get` terminating anyway.
    #[cfg(feature = "routing-interest-pending-gc")]
    log::info!(
        "wz-ap-demo peer: interest broker; {} propagated interest(s) still \
         pending, {} reaped by the GC",
        forwarder.pending_interests_len(),
        forwarder.pending_interests_timed_out()
    );
    // Convergence witness the e2e asserts on: emitted ONLY when this peer
    // actually INGESTED a neighbour's link-state flood — proof topology
    // converged over the wire, not just that a face was held. The register-time
    // bootstrap delivers a neighbour's state at face-up, so a connected mesh
    // has ingested >= 1 by shutdown.
    if forwarder.ingested() > 0 {
        log::info!(
            "wz-ap-demo peer: learned mesh topology (ingested {} link-state(s), peak {} node(s) in graph)",
            forwarder.ingested(),
            peak_nodes.max(forwarder.north_net_node_count())
        );
    }
    // R311y423 — the GOSSIP-AUTOCONNECT witness (`scouting-autoconnect`), and it
    // is deliberately NOT `summary.dialed > 0`: that counter is bumped by the
    // static `--connect` seed and by reconcile too, so it would be green on a node
    // autoconnect never moved. `gossip_dialed` is incremented in exactly one place
    // — the `Step::Dial` arm, reached only through a DialIntent the forwarder emits
    // after the autoconnect policy admits a peer it discovered in a link-state
    // flood. So this line means: this peer learned a peer it was never configured
    // with, and dialed it. Latched at shutdown like the witnesses around it.
    if summary.gossip_dialed > 0 {
        log::info!(
            "wz-ap-demo peer: autoconnected to gossip-discovered peer(s) ({} dial(s))",
            summary.gossip_dialed
        );
    }
    // Reciprocal-link witness (the FULL-LINKSTATE discriminator): emitted ONLY
    // when this peer's graph gained a MUTUAL edge — a neighbour's ingested flood
    // advertised a link back to self. A gossip (`peer_to_peer`) neighbour bumps
    // `ingested` (its self-announcement decodes) but its self-entry carries no
    // links, so no edge forms and this witness stays absent. Thus a full-linkstate
    // peer federation emits BOTH "learned mesh topology" AND this line, while a
    // gossip peer emits ONLY the former — the load-bearing distinction between
    // `routing/peer/mode=linkstate` and the default `peer_to_peer`. Deterministic
    // at shutdown (peak-sampled), mirroring the `learned mesh topology` gate.
    if peak_edges.max(forwarder.north_net_edge_count()) > 0 {
        log::info!(
            "wz-ap-demo peer: confirmed reciprocal mesh link ({} edge(s) in graph)",
            peak_edges.max(forwarder.north_net_edge_count())
        );
    }
    // Data-reception witness — a DETERMINISTIC shutdown counterpart to the
    // in-run app-tick log (R311rj): a peer that received mesh data emits this
    // unconditionally at shutdown, so a test need not race the 250 ms app-tick
    // (the in-run log may not fire between the last reception and SIGTERM).
    // Mirrors the `learned mesh topology` gate on `ingested > 0`.
    if forwarder.data_seen() > 0 {
        log::info!(
            "wz-ap-demo peer: received mesh data ({} push(es))",
            forwarder.data_seen()
        );
    }
    // FUTURE-push witnesses (R311y158) — the peer-tier counterparts of the router-hat
    // `pushed a future subscriber/queryable` logs, emitted unconditionally on >0 at
    // shutdown (latched, so a test need not race the 250 ms app-tick) so a peer-mode
    // pub/querier-before-decl cross-impl e2e (a named follow-up) can gate on the
    // proactive push that deactivated a co-attached client's write-filter.
    if forwarder.future_pushes_seen() > 0 {
        log::info!(
            "wz-ap-demo peer: pushed a future subscriber ({} push(es))",
            forwarder.future_pushes_seen()
        );
    }
    if forwarder.future_qabl_pushes_seen() > 0 {
        log::info!(
            "wz-ap-demo peer: pushed a future queryable ({} push(es))",
            forwarder.future_qabl_pushes_seen()
        );
    }
    // Co-attached CLIENT-sub witness (R311y163 / D4) — the peer-tier twin of the
    // router-hat `learned a client sub` barrier, emitted unconditionally on >0 at
    // shutdown (latched, from `client_subs_seen()` state, so a test need not race the
    // 250 ms app-tick) so a peer-mode cross-impl e2e (the strong #3-a, a foreign pico
    // z_sub CLIENT of this peer) can gate on the client subscription being installed
    // in `client_subs` and advertised into the mesh under self's zid.
    if forwarder.client_subs_seen() > 0 {
        log::info!(
            "wz-ap-demo peer: learned a client sub ({} sub(s))",
            forwarder.client_subs_seen()
        );
    }
    // Subscription-interest witnesses — the DETERMINISTIC shutdown counterparts to
    // the in-run app-tick logs, emitted from STATE unconditionally at shutdown so a
    // test need not race the 250 ms app-tick (mirrors the `received mesh data` /
    // `learned mesh topology` shutdown witnesses). A publisher whose interest set is
    // now NON-empty LEARNED a subscriber; one that saw a learned interest go away
    // (`announced_interest` ever true AND the set now empty) WITHDREW. The learned
    // latch hardens the 2-router federation e2e, whose subscription half propagates
    // across a router hop (R311y128 design-panel A robustness note).
    if let Some(key) = publish_key {
        if !forwarder.north_interested(key).is_empty() {
            log::info!(
                "wz-ap-demo peer: publisher learned subscriber interest ({} peer(s))",
                forwarder.north_interested(key).len()
            );
        } else if announced_interest {
            log::info!("wz-ap-demo peer: publisher subscriber interest withdrawn");
        }
    }
    // R311y48 (§5.23 Phase 3b) — the interceptor-drop witness, DETERMINISTIC
    // shutdown counterpart to the in-run app-tick log: a peer whose forwarder
    // dropped any message (the wire-observable proof a runtime config-write deny
    // took effect on the LIVE forwarder) emits this unconditionally at shutdown, so
    // a test need not race the 250 ms app-tick. A non-zero count on a peer that was
    // admitting data BEFORE the PUT is the "forwarded, then DROPPED" flip.
    if forwarder.interceptor_dropped() > 0 {
        log::info!(
            "wz-ap-demo peer: interceptor dropped ({} message(s))",
            forwarder.interceptor_dropped()
        );
    }
    // R2159 (open-debt item 229) — reported AFTER the witnesses above, not
    // instead of them: this node ran, and what it did while it ran is what those
    // lines say. The give-up is why it STOPPED.
    match phase_give_up {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// P4 §5.21 ACTIVATION — router-hat MODE (`--router-hat <listen>`): the first wz
/// run-mode to present a TRUE wire `WhatAmI::Router` and drive the dual-mesh
/// [`TokioRouter`](wz::runtime_tokio::router_forward::TokioRouter) (the
/// zenoh `hat/router` port) over real transport. The dial+accept
/// [`peer_loop`](wz::runtime_tokio::accept_loop::peer_loop) host, and since
/// R2886 the one router run-mode (`--router` is its other spelling): like the
/// peer-mesh [`run_peer`] it binds `listen`, dials each
/// `dial_targets` (a ROUTER dialing another router for federation — ACTIVATION-4),
/// and holds both directions' faces; unlike the peer it announces Router, drives
/// the router forwarder, and hosts NO local publisher / subscriber / interceptors
/// / autoconnect / locators (a pure router forwards, it does not originate). The
/// forwarder partitions each held face into `routers_net` (a Router neighbour) or
/// `linkstatepeers_net` (a Peer) by the handshake role, converging both meshes on
/// the [`FaceForwarder`](wz::runtime_tokio::accept_loop::FaceForwarder) tick that
/// `peer_loop` drives.
///
/// The application driver here only OBSERVES the forwarder for the e2e witnesses
/// (a pure router runs no application I/O): per-tier convergence (a positive-edge
/// log once a mesh learns its first neighbour), data transit (the first Push that
/// crossed this router), and the deterministic shutdown counterparts (so a test
/// asserts on teardown output without racing the 250 ms tick). Runs until the
/// graceful-shutdown signal (SIGTERM / SIGINT).
/// R311y781 — the router-hat run-mode's CLI-derived behaviour knobs, bundled into
/// one parameter object. Introduce-Parameter-Object, the same move `PeerOpts`
/// (R311y47) and `SessionDriveConfig` made before it, and for the same reason: the
/// `--no-admin-read` knob this round adds pushed the entry points past
/// `clippy::too_many_arguments`, and the repo's recorded preference is to bundle
/// rather than widen the allow. Both `run_router_hat` and `run_router_hat_until`
/// carried that allow before this; both are now within the limit without it, so two
/// pre-existing suppressions are retired alongside.
///
/// Only the knobs belong here. `listen` / `dial_targets` / `connect_after` /
/// `zid_override` are the node's IDENTITY and TOPOLOGY, and `cert_paths` is its own
/// cross-mode bundle reused by the peer entry points — mixing those in would make a
/// bag rather than an object.
#[cfg(feature = "router-hat-router")]
#[derive(Default)]
pub(crate) struct RouterHatOpts {
    /// R2758 — `--max-sessions`, the bound on how many peers this router-hat
    /// holds. Its own field rather than a read of [`PeerOpts`], because the two
    /// run-modes carry separate opts and a router-hat is the node most likely
    /// to reach the limit.
    pub max_sessions: usize,
    /// `--accept-pending` and `--accept-timeout-ms`: how many inbound links may be mid-handshake at
    /// once and how long each gets (upstream's `transport/unicast/accept_pending` and
    /// `accept_timeout`). Upstream's own when the flags are absent.
    pub accept: wz::runtime_tokio::accept_bounds::AcceptBounds,
    /// `--cpu-share` and `--max-data-wait`: what the operator declares about the CPU this router
    /// may count on. `None` declares nothing, so `max_sessions` is the only bound. Carried to
    /// `WzConfig::with_capacity_contract`, which turns it into the number of sessions the router
    /// admits (`WzConfig::effective_max_sessions`).
    pub capacity: Option<wz::runtime_tokio::capacity::CapacityContract>,
    /// `--session-lifecycle` -- host the session lifecycle queries on this router;
    /// the peer twin (`PeerOpts::session_lifecycle`) has the reasoning. The same
    /// bare presence flag in both run-modes, so one spelling means one thing.
    pub session_lifecycle: bool,
    /// `--node-declaration <file>` -- the declaration whose `commander` rows the router
    /// grants its lifecycle verbs to. Default deny; see `PeerOpts::node_declaration`.
    pub node_declaration: Option<String>,
    /// R311y232 (transport-qos ACTIVATION) — offer the per-priority multicast QoS
    /// conduit on the router's data-plane group (`--multicast-qos`). Consumed only
    /// by the `router-multicast-faces` spawns; a build without that face has no
    /// group to offer QoS on. Plain `bool` (not `transport-qos`-gated) so the
    /// run-mode surface stays feature-stable.
    pub multicast_qos: bool,
    /// `--multicast-max-sessions <N>`: how many members the router's group face holds at once,
    /// `transport/multicast/max_sessions`. `None` states no cap, and the face's table rows are
    /// the bound. Consumed only by the `router-multicast-faces` spawn, and a plain field for the
    /// reason `multicast_qos` is.
    pub multicast_max_sessions: Option<usize>,
    /// R311y454 — `--multicast-locator udp/<group>:<port>[#iface=<name>]`: the
    /// router's data-plane group spelled as a LOCATOR, so its `#iface=` tail is
    /// honoured by the same parser every unicast locator uses. `None` keeps the
    /// demo's historical hardcoded group with no interface narrowing.
    pub multicast_locator: Option<String>,
    /// `--govern-multicast`: hold this router's multicast GROUP to the node's
    /// access-control, rate and size policy, in both directions. Off by default,
    /// which is upstream's shape: it installs no interceptor on a multicast
    /// transport, so a policy written for the router's unicast faces leaves the
    /// group alone. Present only under `access-acl-multicast`; a build without it
    /// refuses the flag (see `main`) instead of reading it and doing nothing.
    #[cfg(feature = "access-acl-multicast")]
    pub govern_multicast: bool,
    /// R311y781 (§5.23 adminspace-read) — `--no-admin-read` DENIES this router's
    /// admin GET gate, the router twin of the peer flag. Until this round the
    /// router admin host hardcoded `read: true`, so the gate existed and no
    /// shipping wz ROUTER applied it; the permit now rides the same live
    /// `WzConfig::admin_permissions` slice the peer host reads, re-resolved per GET.
    pub no_admin_read: bool,
    /// §5.23 `adminspace-core` — `--metadata <value>`; see [`PeerOpts::metadata`].
    pub metadata: Option<wz::runtime_tokio::json5::Json5Value>,
    /// R2393 (§5.23 adminspace-write) — `--config-write-permit` GRANTS this router's
    /// config-WRITE gate, the write-side twin of `no_admin_read` above and the same
    /// bare-presence flag `--peer` and `--storage-host` already parse.
    ///
    /// Absent = DENY, which is zenoh's `PermissionsConf` default. It has to exist
    /// because the router-hat's admin permissions were built as
    /// `{ read: !no_admin_read, ..Default::default() }`, and that `Default` is
    /// `write: false` — so when R2393 first hosted a config-write subscriber here,
    /// every PUT it received was `Denied` before the decoder ever ran, and no flag
    /// could grant it. A subscriber whose gate cannot be opened is a surface with no
    /// reachable behaviour.
    pub config_write_permit: bool,
    /// R311y843 — `--batch-size` / `--lease-ms`, the two handshake values a stock
    /// zenoh config can move. The other four run modes take these as a parameter;
    /// this one carries them in the bundle for the reason the bundle exists —
    /// `run_router_hat_until` is at `clippy::too_many_arguments` and this struct's
    /// whole purpose is to absorb a knob rather than widen an allow.
    pub tuning: TransportTuning,
    /// R311y786 — `--connect-retry <init_ms>,<max_ms>,<factor>`: the schedule this
    /// router paces its outbound re-dials by (zenoh's `connect.retry`). Defaults to
    /// [`RetryPolicy::ZENOH_DEFAULT`], so the SHIPPED router runs the growth without
    /// any flag — the flag exists to make the non-default schedules reachable (and
    /// to let an e2e drive the growth on a sub-second cadence), not to opt into a
    /// behaviour nothing would otherwise exercise.
    pub connect_retry: wz::runtime_tokio::retry_period::RetryPolicy,
    /// R2159 (open-debt item 229) — `connect/{timeout_ms,exit_on_failure}` for
    /// the router-hat's dial phase. The peer twin's doc has the reasoning; both
    /// mesh run-modes take the same bundle because both own the same two
    /// phases, which is upstream's own arrangement (`bind_listeners` and
    /// `connect_peers` are one shape with two verbs).
    pub connect_phase: PhasePolicy,
    /// R2159 (open-debt item 229) — `listen/{timeout_ms,exit_on_failure}`.
    pub listen_phase: PhasePolicy,
    /// R2159 (open-debt item 229) — `listen/retry`.
    pub listen_retry: wz::runtime_tokio::retry_period::RetryPolicy,
    /// R2089 (open-debt item 222) — `--scout-listen`: ANSWER Scouts, so a foreign
    /// node discovers this ROUTER without being reconfigured.
    ///
    /// R311y846 wired the responder into `run_peer` only, and that left the mode
    /// most in need of it silent: a stock zenoh CLIENT's
    /// `scouting/multicast/autoconnect` default is `["router"]`, so the one role
    /// every unconfigured client looks for was the one wz would not answer as.
    /// This is the same `ScoutSocketArgs` the peer arm carries, because a network
    /// that moved its scouting group moved it for every role on it.
    ///
    /// Plain field (not `scouting-responder`-gated) for the reason `multicast_qos`
    /// above is plain: the run-mode surface stays feature-stable, and the local
    /// discard in `run_router_hat_until` keeps a responder-less build
    /// warning-clean.
    pub scout_listen: Option<crate::args::ScoutSocketArgs>,
    /// R2095 (open-debt item 513) — the capability SET every face this router-hat
    /// opens OFFERS at its handshake, built by [`mesh_offer`] from the same argv
    /// words `--peer` reads. The item named `--peer` AND `--router-hat`, because
    /// both dial through `peer_loop` and neither built a [`SessionOffer`].
    pub offer: SessionOffer,
    /// R2112 (open-debt items 102 + 210) — `--timestamping` (zenoh
    /// `timestamping.enabled`): whether this ROUTER stamps the un-timestamped
    /// Puts it relays. `Default` is the operator saying nothing, which resolves
    /// to zenoh's shipped map — and for a router that map says `true`, so the
    /// SHIPPED router keeps stamping without any flag. The flag exists to make
    /// the OFF policy reachable, which until this round it was not: the wz
    /// router stamped whatever the operator's document said.
    pub timestamping: crate::args::NodeTimestamping,
    /// R2233 (open-debt item 585) — the `--tls-ca` / `--quic-ca` root CAs this
    /// router-hat's OUTBOUND federation dials verify their peer against, the
    /// dial mirror of the `cert_paths` its listen presents. A knob rather than
    /// identity/topology, which is why it belongs in this bundle; see
    /// [`DialCertPaths`].
    pub dial_certs: DialCertPaths,
    /// R2633 — `routing/router/linkstate/transport_weights`, as the operator's
    /// `--router-link-weight <zid>=<weight>` rows.
    ///
    /// Carried as ROWS rather than as the `zid -> weight` map the forwarder
    /// takes, so the one refusal a well-formed row list can still earn — two
    /// rows naming the same destination — is made by
    /// [`link_weights_from_config`](wz::runtime_tokio::routing_policy::link_weights_from_config),
    /// which is where upstream makes it and where the CONFIG FILE path is
    /// judged too. Two entry points with one rule, rather than one rule per
    /// entry point.
    pub router_link_weights: Vec<wz::runtime_tokio::routing_policy::TransportWeight>,
    /// R2896 (open-debt item 751, rules 8d+8e) — `--peer-mode linkstate` on a
    /// router: its south peer region runs wz's link-state peer extension, so a
    /// subsystem of link-state peers keeps meshing through it. Off (gossip) is
    /// the pin's and the default.
    pub peer_region_full_linkstate: bool,
    /// Open-debt item 751 — `--gateway-south <partition>`: how this router's
    /// south is partitioned into subregions. The forwarder's hats are built from
    /// it and every session the face loop opens announces its bound from it, so
    /// the one value is handed to the forwarder alone. `Auto` (no flag) is the
    /// pin's preset and every router's default.
    pub south_partition: wz::runtime_tokio::region_partition::SouthPartition,
}

#[cfg(feature = "router-hat-router")]
pub(crate) async fn run_router_hat(
    listen: &[String],
    dial_targets: &[String],
    connect_after: Option<(u64, Vec<String>)>,
    zid_override: Option<Vec<u8>>,
    cert_paths: &AcceptCertPaths,
    opts: &RouterHatOpts,
) -> io::Result<()> {
    run_router_hat_until(
        listen,
        dial_targets,
        connect_after,
        zid_override,
        cert_paths,
        opts,
        shutdown_signal(),
    )
    .await
}

/// R2655 — one runtime config write this host has taken off the wire and not
/// yet applied.
///
/// The key and the value TEXT, exactly as the PUT carried them, because
/// `WzConfig::set_by_key_with` is the parse as well as the apply and a second
/// parse at ingress would be a second judge of the same question. `value` is
/// `None` for a DELETE — the same shape the config write gate itself takes,
/// where `None` means the schema default.
///
/// `PartialEq` is what the drain dedups on: the test harness re-publishes the
/// same PUT every app tick, so without it an operator writing a value ONCE
/// would have the sink re-driven, and the log would say "applied", for the life
/// of the node.
#[cfg(all(feature = "router-hat-router", feature = "router-config-mutate"))]
#[derive(Clone, PartialEq, Eq)]
struct PendingConfigWrite {
    key: String,
    value: Option<String>,
}

/// The testable inner of [`run_router_hat`] (R311y406) — takes the shutdown as a
/// parameter so a unit test can inject an immediately-ready future and witness the
/// bind (e.g. a cert-threaded `--router-hat quic/` ADMIT) WITHOUT hanging on the real
/// SIGTERM/SIGINT signal. [`run_router_hat`] is the production wrapper that passes
/// [`shutdown_signal`]. The router-hat twin of [`run_peer_until`].
#[cfg(feature = "router-hat-router")]
async fn run_router_hat_until(
    // R2099 (open-debt item 512) — the WHOLE `listen/endpoints` list; see
    // [`bind_all_endpoints`] and `run_peer_until`'s twin note.
    listen: &[String],
    dial_targets: &[String],
    connect_after: Option<(u64, Vec<String>)>,
    // Optional `--zid <hex>` override: pin this router's routing zid instead of
    // drawing a random one (`crate::args::resolve_node_zid`). The inter-region filter picks
    // the largest gateway zid, so a federation e2e that needs a reproducible
    // carrier pins both zids.
    zid_override: Option<Vec<u8>>,
    // R311y406 — the server cert a `--router-hat tls/...` / `quic/...` presents.
    cert_paths: &AcceptCertPaths,
    // R311y781 — the CLI-derived behaviour knobs (`--multicast-qos`,
    // `--multicast-locator`, `--no-admin-read`); see [`RouterHatOpts`].
    opts: &RouterHatOpts,
    shutdown: impl std::future::Future<Output = ()>,
) -> io::Result<()> {
    // R2159 (open-debt item 229) — the peer twin's arrangement, verbatim: arm
    // the DIAL phase's budget at startup and compose its give-up into the
    // shutdown the loop is given, so one graceful path ends this node however it
    // is asked to stop.
    let mut connect_watch =
        ConnectPhaseWatch::new(opts.connect_phase, opts.connect_retry, dial_targets.len());
    let connect_faces_up = connect_watch.witness();
    log::info!(
        "wz-ap-demo router-hat: {}",
        describe_phase("CONNECT", opts.connect_phase, opts.connect_retry)
    );
    let (phase_tx, phase_rx) = tokio::sync::oneshot::channel::<()>();
    let mut phase_tx = Some(phase_tx);
    let mut phase_give_up: Option<io::Error> = None;
    let shutdown = async move {
        tokio::select! {
            _ = shutdown => {}
            _ = phase_rx => {}
        }
    };
    use crate::args::NodeKind;
    // The multicast knobs are consumed only by the `router-multicast-faces`
    // egress/ingress spawns, so a build without that face has neither a group to
    // offer QoS on nor one to narrow. They stay in the bundle (rather than being
    // cfg-gated fields) so the run-mode surface is feature-stable.
    let multicast_qos = opts.multicast_qos;
    let multicast_max_sessions = opts.multicast_max_sessions;
    let multicast_locator = opts.multicast_locator.as_deref();
    // Same shape, one feature over: the admin permit is consumed only by the router
    // admin host below, which is `adminspace-router-linkstate`-gated. The FIELD stays
    // unconditional so the bundle is feature-stable; the local discard is what keeps
    // a build without those legs warning-clean.
    let no_admin_read = opts.no_admin_read;
    let session_lifecycle = opts.session_lifecycle;
    let node_declaration = opts.node_declaration.clone();
    // R2393 — the write-side twin, read into a local for the SAME reason: the field
    // is unconditional so the bundle stays feature-stable, and only the
    // `adminspace-router-linkstate` arm below consumes it.
    let config_write_permit = opts.config_write_permit;
    // R2089 (open-debt item 222) — same shape again, one feature over: the
    // scouting socket is consumed only by the responder spawn below, which is
    // `scouting-responder`-gated. Read into a local HERE so the field is read in
    // every build (an unconditional field that only a cfg'd arm touches is a
    // `dead_code` error under `-D warnings`, which is how the first cut of this
    // round failed the `router-hat-router`-alone clippy arm), and discarded below
    // when nothing consumes it.
    let scout_listen = opts.scout_listen.as_ref();
    #[cfg(not(feature = "router-multicast-faces"))]
    let _ = multicast_qos;
    #[cfg(not(feature = "router-multicast-faces"))]
    let _ = multicast_max_sessions;
    #[cfg(not(feature = "router-multicast-faces"))]
    let _ = multicast_locator;
    #[cfg(not(feature = "adminspace-router-linkstate"))]
    let _ = no_admin_read;
    #[cfg(not(feature = "adminspace-router-linkstate"))]
    let _ = config_write_permit;
    #[cfg(not(feature = "scouting-responder"))]
    let _ = scout_listen;
    use std::time::Duration;
    use wz::runtime_tokio::accept_loop::{peer_loop_shared, AcceptEvent, FaceSources};
    use wz::runtime_tokio::router_forward::TokioRouter;
    use wz::runtime_tokio::routing_policy::Zid;
    // Cadence of the OBSERVE-only application driver (a pure router originates no
    // data); matches the peer's so the witnesses log promptly after convergence.
    const APP_TICK_MS: u64 = 250;

    // R311y406 — thread the router-hat's server cert (--tls-cert/--quic-cert) into the
    // bind's AcceptConfig via the shared build_accept_config, so a `--router-hat tls/`
    // / `--router-hat quic/` presents its cert (was bind_endpoint's cert-free default).
    let accept_cfg = cert_paths.build(&opts.tuning.link_defaults)?;
    // R2099 (item 512) — bind EVERY member of `listen/endpoints`, not the first.
    let listeners = bind_all_endpoints(
        listen,
        &accept_cfg,
        "router-hat",
        opts.listen_phase,
        opts.listen_retry,
    )
    .await?;
    // Non-IP-safe addressing (R311y396): the log line + the adminspace `local_data`
    // dial locator render from the per-variant display (`local_addr_display`, total
    // over every transport), taken from the FIRST bound listener (R2099, for the
    // reason `run_peer_until` gives).
    let primary = &listeners[0];
    let local_display = primary.local_addr_display()?;

    // The node's routing zid — the mesh graph keys on it (RouterForwarder dedups
    // faces by zid). R2883: a configured `--zid`, else a random one, for every
    // transport alike (`crate::args::resolve_node_zid`).
    let node_zid: Vec<u8> = crate::args::resolve_node_zid(zid_override)?;
    log::info!("wz-ap-demo router-hat: zid {}", zid_hex(Some(&node_zid)));

    // Parse the outbound dial targets (empty for a listen-only router; non-empty
    // for router-to-router federation, ACTIVATION-4). A malformed target fails
    // fast rather than silently dropping a mesh link — the run_peer discipline.
    let dials = resolve_dial_targets("router-hat", dial_targets).await?;

    // The runtime connect-list reconcile affordance (`router-connect-reconcile`):
    // `--connect-after <ms>:<addr>[,<addr>...]` schedules a runtime ADD of the
    // listed connect endpoints `<ms>` after the mesh comes up — an operator-driven
    // trigger of wz's own (upstream re-reads `connect/endpoints` only when a
    // session closes).
    //
    // R2233 (open-debt item 585) — resolved through `resolve_dial_targets`, the
    // SAME seam the static `--connect` list uses, so a runtime add reads the same
    // grammar as a startup one. It used to be a bare
    // `t.parse::<std::net::SocketAddr>()`, which is precisely the half-truth
    // R311y809 removed from the static list and left standing here: it refused
    // `tcp/HOST:PORT` (zenoh's own spelling), could not resolve a name, and could
    // not express a non-tcp scheme at all.
    #[cfg(feature = "router-connect-reconcile")]
    let connect_after_addrs: Option<(u64, Vec<wz::runtime_tokio::locator::AnyLocator>)> =
        match connect_after {
            Some((ms, targets)) => Some((
                ms,
                resolve_dial_targets("router-hat --connect-after", &targets).await?,
            )),
            None => None,
        };
    #[cfg(not(feature = "router-connect-reconcile"))]
    let _ = connect_after;

    log::info!(
        "wz-ap-demo router-hat: listening on {local_display}; dialing {} configured \
         router(s), presenting WhatAmI::Router and forwarding across the router \
         and peer meshes (dual-tier RouterForwarder)",
        dials.len()
    );

    #[cfg_attr(not(feature = "access-acl-multicast"), allow(unused_mut))]
    let mut params = demo_session_init_params(NodeKind::RouterHat, node_zid, &opts.tuning)?;
    // `--govern-multicast` states the node's `govern-multicast` policy, which its router reads
    // for the group: a wz switch with no key in the zenoh document, so the same file still starts
    // a stock zenohd.
    #[cfg(feature = "access-acl-multicast")]
    if opts.govern_multicast {
        params
            .policy
            .select_govern_multicast(wz::runtime_tokio::policy::GovernMulticast::On)
            .map_err(|refused| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("--govern-multicast: {refused:?}"),
                )
            })?;
    }

    // The dual-mesh router forwarder. Self is a WhatAmI::Router in BOTH meshes
    // (the ctor seeds both nets with Router); its zid is this node's own trusted
    // identity, so the infallible boundary ctor is right (a wire zid would use the
    // validating `Zid::try_from`). No set_self_locators (a pure router advertises
    // no dial hint — topology still converges over the accepted/dialed faces), no
    // interceptors (admit-all), no autoconnect (dial only the configured set).
    // R2112 (open-debt items 102 + 210) — the `timestamping.enabled` map this
    // node runs with, resolved against the role it ANNOUNCES. A router-hat is a
    // `WhatAmI::Router` on the wire (`demo_session_init_params(NodeKind::RouterHat, ..)`),
    // and the map is resolved against that same role inside the forwarder, so
    // the two cannot disagree about which entry applies.
    let node_timestamping = opts
        .timestamping
        .map_for(wz::runtime_tokio::session_glue::WhatAmI::Router);
    // R2626 — the section's second key, applied as a builder for the reason the
    // linkstate host states: it is not role-resolved.
    // Item 751 — the south partition, before any face registers (the hats a
    // face joins are the ones it keeps); the face loop reads it back off the
    // forwarder for every session it opens.
    //
    // Shared, because under the `routing-face-drive` policy's upstream value each face's drive
    // is a task of its own and holds the forwarder (`peer_loop_shared`).
    // The router's machines read the node's snapshot, the one its sessions are handed, and its
    // clock the node's runtime limits.
    let forwarder = Arc::new(
        TokioRouter::for_node_with_clock(
            wz::runtime_tokio::session_glue::WhatAmI::Router,
            Zid::from_slice(&params.zid),
            wz::runtime_tokio::router_forward::router_clock(),
            node_timestamping,
            &params.policy,
            &opts.tuning.runtime_limits,
        )
        .with_limits(&params.limits)
        .with_drop_future_timestamp(opts.timestamping.drop_future_timestamp())
        .with_south_partition(opts.south_partition.clone()),
    );
    refuse_a_refused_clock(&forwarder.node_hlc())?;
    // The node's one count of the entities it hosts on the forwarder.
    #[cfg(any(
        feature = "adminspace-router-linkstate",
        feature = "session-close-ingress",
        all(
            feature = "adminspace-write",
            any(feature = "router-connect-reconcile", feature = "router-config-mutate")
        )
    ))]
    let ids = wz::runtime_tokio::router_forward::NodeIds::new();

    // R2634 — the ONE live `WzConfig` this host runs on, built before the first
    // face so the weights it carries are what the first flood advertises. R2633
    // applied the rows from a startup local, which no later reader could reach;
    // holding them on the live config is what makes zenoh's `update_from_config`
    // (`zenoh/src/net/routing/hat/router/mod.rs` @ `fn update_from_config`)
    // expressible here rather than merely unwired. The `adminspace-*` host below
    // borrows THIS cell instead of building a second config, for the same reason
    // `with_max_links` states: one source, not two.
    let host_cfg = Arc::new(wz::runtime_tokio::sync::PlainMutex::new({
        let cfg = wz::runtime_tokio::config::WzConfig::from_init_params(&params)
            // R311y786 — the SAME policy the face loop is handed, so the config
            // GET reports the cadence actually in force rather than the default.
            .with_connect_retry(opts.connect_retry)
            // R2758 — and the same for the session bound, so this host's loop
            // and its admin GET read one number.
            .with_max_sessions(opts.max_sessions);
        // What the operator declared about the CPU this router may count on lowers the number
        // of sessions it admits, and says so once: a router that refuses a session it was
        // configured to admit has a reason an operator can read.
        let cfg = match opts.capacity {
            Some(contract) => cfg.with_capacity_contract(contract),
            None => cfg,
        };
        let admitted = cfg.effective_max_sessions();
        if admitted.limit < cfg.max_sessions {
            eprintln!(
                "wz-ap-demo router-hat: admitting at most {} sessions, not the configured {}: \
                 the keepalives of more would not fit the declared CPU share ({:?} bound)",
                admitted.limit, cfg.max_sessions, admitted.limiter
            );
        }
        // Gated on the DEMO's admin feature (this crate has no `adminspace-core`
        // of its own; that is the wz-side name the permit type lives behind), so
        // the arm is present exactly where the admin host below is.
        #[cfg(feature = "adminspace-router-linkstate")]
        let cfg =
            cfg.with_admin_permissions(wz::runtime_tokio::adminspace::AdminSpacePermissions {
                read: !no_admin_read,
                // R2393 — the WRITE half, seeded from `--config-write-permit` and
                // re-read per PUT below. It was `..Default::default()` (write: false)
                // when this host first grew a config-write subscriber, so the
                // subscriber was reachable and its gate was not: every PUT returned
                // `Denied` before the decoder ran, and no flag existed to grant it.
                // Default-DENY is kept — zenoh's own `PermissionsConf` default — the
                // flag is what makes the grant expressible at all.
                write: config_write_permit,
            });
        // §5.23 `adminspace-core` — the initial `metadata`, under the same gate as
        // the admin host that serves it.
        #[cfg(feature = "adminspace-router-linkstate")]
        let cfg = with_metadata_flag(cfg, opts.metadata.as_ref());
        // A router built without its admin host has no `local_data` to serve the
        // value from; `config_keys_the_demo_drops` reports the key for that build.
        #[cfg(not(feature = "adminspace-router-linkstate"))]
        let _ = &opts.metadata;
        cfg.with_router_link_weights(opts.router_link_weights.clone())
    }));

    // R2633/R2634 — the configured link weights reach the ROUTER tier here,
    // before any face registers, so the first link this router forms already
    // advertises its weight rather than being re-weighted a moment later. That
    // ordering is upstream's too: its router hat builds the network WITH the
    // weights at `init` and only re-applies them on a config update.
    //
    // R2648 (§5.23 adminspace-write) — the runtime config-write INTENT slot for
    // this run-mode, the router twin of `pending_acl_deny` in `run_peer`, and it
    // is split for the same structural reason that one is: the config-write
    // handler is stored INSIDE the forwarder, so it cannot also hold
    // `&forwarder` to drive the reconfigure. The handler turns wire into INTENT
    // and stashes it here; the app-tick loop below — which does hold both the
    // shared config and `&forwarder` — drains it and applies it.
    //
    // ⚠ R2655 CORRECTING R2648, which argued the slot should be TYPED: "there
    // are three config slices and only TWO of them are push-discipline, so
    // there is no population to generalise over, and each drain calls a
    // DIFFERENT `reconfigure_*` with a different typed argument. Erasing the
    // type would buy a match of the same length inside the drain and lose the
    // type." That was true when it was written and is not true now. R2654 gave
    // `WzConfig::set_by_key_with` the sinks and made it dispatch on the
    // registry's SLICE column, so the drain no longer calls a different
    // `reconfigure_*` per slice — it calls ONE function with the key, the value
    // and whatever sinks this host owns. There is nothing left to erase and
    // nothing left to match on.
    //
    // What that buys is the whole of this host's share of the
    // `adminspace-write` residual: a typed slot is one stash PER KEY, and this
    // is one queue for every key whose slice this host has a sink for — which,
    // because `RouterForwarder` is both an `InterceptorSink` and a
    // `RouterLinkWeightSink`, is every push-discipline key in the registry.
    //
    // A QUEUE and not a slot, because ORDER is load-bearing for one of them:
    // the five `access_control/*` keys compile as a subtree, so a policy naming
    // a rule id has to arrive after the rules. A last-write-wins slot per key
    // would keep both writes and lose the sequence.
    //
    // NOT parsed here, and that is the same rule R2648 stated for validation,
    // now applied one step earlier: `set_by_key_with` IS the parse and the
    // apply, so parsing at ingress would make a second judge of the same
    // question. This host is a Push subscriber and answers no one, so an
    // earlier refusal would only move a log line, not reach the writer.
    #[cfg(feature = "router-config-mutate")]
    let pending_config_writes: Arc<
        wz::runtime_tokio::sync::PlainMutex<Vec<PendingConfigWrite>>,
    > = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(Vec::new()));

    // Driven through the config's install seam, not by translating rows here, so
    // setup and any later reconfigure take ONE path. A duplicate destination is
    // refused inside it, because that is where upstream refuses it and where the
    // config-file path is judged: one rule for both entry points. Hard error,
    // never a degraded default — the silently-dropped weight is the failure mode
    // that looks healthy.
    // R2896 (751 rules 8d+8e) — the south peer region's mode, before any face
    // registers: a link's graph shape is decided when it is added.
    forwarder.set_peer_region_full_linkstate(opts.peer_region_full_linkstate);
    {
        let count = host_cfg.guard().router_link_weights().len();
        match host_cfg.guard().install_router_link_weights(&*forwarder) {
            Ok(_) => {
                if count > 0 {
                    log::info!("router-hat: {count} configured link weight(s) applied");
                }
            }
            Err(dup) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "wz-ap-demo router-hat: two link weights name the same \
                         destination {:?}; a stock zenohd refuses the same document",
                        dup.dst_zid
                    ),
                ));
            }
        }
    }

    // R311y188 — router-multicast-faces slice 3: the EGRESS run-mode host. A
    // router built with `router-multicast-faces` attaches a data-plane multicast
    // group as a TX egress face (zenoh `new_transport_multicast` -> McastMux into
    // `mcast_groups`, router.rs:181): `spawn_router_mcast_egress` binds the group
    // socket + drives the loop on a SEPARATE task and returns its `Send` sender,
    // which the forwarder holds via `attach_mcast_group`. A routed Push then
    // egresses to the group at the `route_push` tail. The group address is the
    // demo default (a configurable group is a later concern — the demo hardcodes
    // its zid prefix + tick cadence the same way). The `mcast_faces` INGRESS plane
    // is the deferred milestone.
    // R311y454 — the data-plane group is now CONFIGURABLE, and configurable as a
    // LOCATOR rather than as a bespoke flag triple. That shape is the point: the
    // `locator-iface` atom is about honouring a locator's `#iface=<name>` tail, so
    // a multicast honour reachable only through a Rust parameter would leave the
    // atom's actual semantic unclosed. `--multicast-locator
    // udp/224.0.0.225:7452#iface=eth0` runs through the SAME group endpoint
    // reader every engine opens a group from (`group_locator`, re-exported by
    // `wz-runtime-tokio`), so the tail is parsed in exactly one place. This also
    // retires the "a configurable group is a later concern" note above. The SCOUTING group (`ScoutSocketArgs::socket`) stays unnarrowed on purpose —
    // scouting is a discovery beacon that should reach every interface a peer might
    // answer on, and zenoh likewise scopes `UDP_MULTICAST_IFACE` to a group
    // locator, not to the scout default.
    #[cfg(feature = "router-multicast-faces")]
    // R311y832 — the tuple's third slot became the WHOLE group config, not just
    // `iface`: `#ttl=` and `#join=` ride the same locator and the same
    // reading of it, so honouring them here is what makes them reachable
    // from an operator's `--multicast-locator` rather than only from a struct
    // literal in a test.
    let (mcast_group, mcast_port, mcast_opts) = {
        use std::net::{IpAddr, Ipv4Addr};
        use wz::runtime_tokio::group_locator::{parse_group_locator, GroupLocator};
        use wz::runtime_tokio::McastGroupOptions;
        // The demo's default data-plane router multicast group. Distinct port from
        // scouting (7446/7447) + the loopback e2e tests (7449/7450/7451).
        const MCAST_GROUP: IpAddr = IpAddr::V4(Ipv4Addr::new(224, 0, 0, 225));
        const MCAST_PORT: u16 = 7452;
        match multicast_locator {
            None => (
                MCAST_GROUP,
                MCAST_PORT,
                McastGroupOptions::of_policy(&params.policy),
            ),
            // A malformed value is a HARD ERROR, never a warn-and-default: a deploy
            // that meant to pin its group to one interface and silently got the
            // default multicast route would egress somewhere it did not ask for.
            // Same posture as R311y452's `--downsample-link-protocol`.
            // R2584 — either family. The group carries every socket key the
            // endpoint named, `bind` and `dscp` among them.
            Some(l) => match parse_group_locator(l) {
                Ok(GroupLocator::Udp(group)) => (
                    group.group().ip(),
                    group.group().port(),
                    McastGroupOptions {
                        keys: Some(group),
                        ..McastGroupOptions::of_policy(&params.policy)
                    },
                ),
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("--multicast-locator {l} names no udp group"),
                    ));
                }
                Err(e) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("--multicast-locator {l} names no group a router joins: {e}"),
                    ));
                }
            },
        }
    };
    // R2844 — the node's stats registry, as on the peer host: the face loop
    // records every face into it and the metrics leg serves a snapshot of it.
    // R2852 — made here, before the group face, because the group face is one
    // of the node's transports too and records into the same registry.
    let node_stats = wz::runtime_tokio::node_stats::NodeStats::for_node(
        &wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&params.zid),
        params.whatami,
        env!("CARGO_PKG_VERSION"),
    );
    // `stats/filters`, for every face this router opens, as on the peer host.
    if let Some(stats) = &node_stats {
        stats.set_key_filters(opts.tuning.stats_filters.clone());
    }
    // R2333 (open-debt item 15, `transport-multicast`) — the group faces' stop
    // handles, held here for the whole run and driven at teardown. The library
    // has had a graceful multicast stop since R311y772 and its wire half (the
    // departing Close) since R311y782, but NO shipped host drove either: this
    // router could not stop its group faces short of link loss or process exit,
    // so it left the group silently and every member held a stale peer entry
    // until the lease expired.
    #[cfg(feature = "router-multicast-faces")]
    let mut mcast_stops: Vec<(
        &'static str,
        wz::runtime_tokio::multicast_glue::McastFaceStop,
    )> = Vec::new();

    // R2850 (open-debt item 821) — the router's ONE face on the group: what it
    // forwards into the group and what the group's members send it ride one
    // socket and one drive loop. It used to be two faces, an egress (R311y188)
    // and an ingress (R311y194), which a zenoh member saw as two peers under
    // this router's zid, from two source addresses. The ingress half folds each
    // admitted Push and Query into the forwarder through the face loop's own task
    // (`route_mcast_ingress`, echo-guarded off the groups); the RX self-zid gate
    // drops this node's own loopback, so it never self-delivers. I3b relays the
    // on-group ROUTER members (the Designated-Router candidates) and S2 the
    // group-SUBSCRIBER key expressions, advertised into the mesh.
    // The meters of the groups the router joins, for its resource snapshot: what each group
    // delivers is counted beside what each unicast face does. The group is joined for the
    // router's life, so nothing retires its meter.
    #[cfg(feature = "resource-snapshot")]
    #[cfg_attr(not(feature = "router-multicast-faces"), allow(unused_mut))]
    let mut group_readers: Vec<
        Box<
            dyn Fn() -> wz::runtime_tokio::resource_snapshot_host::NodeMessageReading
                + Send
                + 'static,
        >,
    > = Vec::new();
    #[cfg(feature = "router-multicast-faces")]
    let (mcast_ingress, mcast_members, mcast_group_subs, mcast_membership) = {
        let face = wz::runtime_tokio::multicast_glue::spawn_router_mcast_group(
            mcast_group,
            mcast_port,
            // R2938 — the group's pipeline takes the node's own
            // `transport/link/tx/queue`, as the unicast sessions do, and its
            // `transport/link/rx/max_message_size`.
            wz::runtime_tokio::multicast_glue::RouterGroupProfile {
                zid: params.zid,
                qos: multicast_qos,
                compression: false,
                tx_queue: params.tx_queue,
                link_rx: params.link_rx,
                // The demo's group is zenoh-pico's: its batch is pico's multicast batch
                // (`Z_BATCH_MULTICAST_SIZE`), which every member of the group states alike.
                // Its sequence numbers are the width the node's unicast sessions offer
                // (`transport/link/tx/sequence_number_resolution`).
                beacon: wz::runtime_tokio::multicast_glue::GroupBeacon {
                    lease_ms: 5_000,
                    join_interval_ms: 100,
                    seq_num_res: params.seq_num_res.wire_code(),
                    req_id_res: 0x02,
                    batch_size: 2_048,
                },
                join_rule: wz::runtime_tokio::multicast_glue::GroupJoinRule::Pico,
                // `--multicast-max-sessions`, which a document's `transport/multicast/max_sessions`
                // expands to.
                max_sessions: multicast_max_sessions,
                policy: params.policy,
                limits: params.limits,
            },
            mcast_opts.clone(),
            node_stats.clone(),
        );
        // The group's link, for the policy's `link_protocols` and `interfaces` axes: the NIC
        // the group was joined on, from the same `#iface=` the socket was bound with.
        #[cfg(feature = "access-acl-multicast")]
        forwarder.set_mcast_group_link(wz::runtime_tokio::link_interfaces::multicast_link_subject(
            mcast_opts.as_socket_config().iface,
        ));
        // The demo's router holds no shared memory of its own session, so its group is a plain
        // one: a chunk goes to it as its bytes.
        forwarder.attach_mcast_group(face.outbound, false);
        #[cfg(feature = "resource-snapshot")]
        {
            let meter = std::sync::Arc::clone(&face.messages);
            group_readers.push(Box::new(move || meter.reading()));
        }
        mcast_stops.push(("group", face.stop));
        // R2584 made the group either family; `SocketAddr` is what brackets a v6
        // address before its port, where `{group}:{port}` would print
        // `ff02::7a7a:4e20:7490`, which is ambiguous. A v4 group reads exactly as before.
        log::info!(
            "wz-ap-demo router-hat: multicast group {} joined \
             (router-multicast-faces, {mcast_opts:?}); routed Push forwards to the \
             group and received Push routes to unicast subscribers",
            std::net::SocketAddr::new(mcast_group, mcast_port)
        );
        (
            Some(face.ingress),
            Some(face.members),
            Some(face.group_subs),
            // R2859 — every member on the group, for the adminspace
            // `sessions[]` rows upstream lists after the unicast ones.
            face.membership,
        )
    };
    #[cfg(not(feature = "router-multicast-faces"))]
    let (mcast_ingress, mcast_members, mcast_group_subs) = (None, None, None);
    // A router built without its adminspace has no reader for the member view.
    #[cfg(all(
        feature = "router-multicast-faces",
        not(feature = "adminspace-router-linkstate")
    ))]
    drop(mcast_membership);

    // The runtime connect-list reconcile channel (`router-connect-reconcile`): the
    // loop drains `FaceSources::reconcile`; the host holds the sender and fires it
    // from the app-tick once the `--connect-after` deadline elapses. The one-shot
    // schedule is the deadline and the endpoints to ADD: the loop keeps every
    // startup `--connect` member and adds a listed endpoint only where the set
    // does not hold it yet. Created only when the feature is compiled.
    #[cfg(feature = "router-connect-reconcile")]
    let (reconcile_tx, reconcile_rx) =
        tokio::sync::mpsc::unbounded_channel::<wz::runtime_tokio::accept_loop::ConnectReconcile>();
    // Decision D6 — the board the loop publishes its peer machines to, for the
    // lifecycle status query to read. Handed to the loop only when that query is
    // hosted, so a router that serves no lifecycle publishes nothing.
    #[cfg(all(
        feature = "router-connect-reconcile",
        feature = "session-close-ingress"
    ))]
    let peer_board = wz::runtime_tokio::peer_board::PeerBoard::new();
    #[cfg(all(
        feature = "router-connect-reconcile",
        feature = "session-close-ingress"
    ))]
    let loop_board = session_lifecycle.then(|| peer_board.clone());
    #[cfg(not(all(
        feature = "router-connect-reconcile",
        feature = "session-close-ingress"
    )))]
    let loop_board = None;
    #[cfg(feature = "router-connect-reconcile")]
    let reconcile_schedule: Option<(
        tokio::time::Instant,
        Vec<wz::runtime_tokio::locator::AnyLocator>,
    )> = connect_after_addrs.map(|(ms, addrs)| {
        (
            tokio::time::Instant::now() + Duration::from_millis(ms),
            addrs,
        )
    });
    #[cfg(feature = "router-connect-reconcile")]
    let reconcile = Some(reconcile_rx);
    #[cfg(not(feature = "router-connect-reconcile"))]
    let reconcile: Option<wz::runtime_tokio::accept_loop::ReconcileReceiver> = None;

    // The dial hint this router puts on the wire, decided ONCE. R311y470 — the
    // scheme comes from `advertised_locator()` in BOTH arms, NOT from
    // `transport_name()`: that is a log word, and on two variants it is not a
    // dialable scheme at all (`unixsock` vs zenoh's `unixsock-stream`;
    // `quic-datagram`, which zenoh spells `quic/<addr>?rel=0`). An unspecified IP
    // bind advertises NOTHING (the run_peer discipline): `tcp/0.0.0.0:<port>` is a
    // locator no peer can dial.
    //
    // R2089 (open-debt item 222) — hoisted out of the adminspace block below,
    // which used to own it. It now feeds TWO consumers — the admin `local_data`
    // and the Hello this router answers Scouts with — and computing it twice is
    // exactly the blind spot R311y471 named: two advertise decisions that agree
    // with each other and not with the wire.
    //
    // R2099 (item 512) — one locator per BOUND listener, the run_peer discipline:
    // a router that binds two addresses and advertises one is reachable by luck.
    let self_locators: Vec<String> = listeners
        .iter()
        .filter_map(|listener| match listener.local_addr().ok() {
            Some(addr) if !addr.ip().is_unspecified() => {
                Some(listener.advertised_locator(&addr.to_string()))
            }
            Some(_) => None,
            None => listener
                .local_addr_display()
                .ok()
                .map(|display| listener.advertised_locator(&display)),
        })
        .collect();
    // R311y471 — log what we advertise, so the string wz actually chose is
    // observable to an e2e instead of reachable only through an adminspace query.
    for locator in &self_locators {
        log::info!("wz-ap-demo: ADVERTISED SELF LOCATOR {locator}");
    }
    // R2089 (open-debt item 222) — the ANSWERING half, on the mode a stock
    // client's autoconnect default actually looks for. Spawned HERE, after the
    // advertise decision above and before the face loop below, for the reason
    // run_peer spawns it where it does: a responder that came up first would
    // answer with a locator list it did not have yet.
    //
    // `WhatAmI::Router` is this node's ROLE, not a value copied for the type's
    // sake: it is what makes the `what` gate in `answer_scout` admit a client
    // scouting for routers, and it is what the answering Hello carries.
    #[cfg(feature = "scouting-responder")]
    if let Some(scout_socket) = scout_listen {
        spawn_scouting_responder(
            scout_socket,
            &params.policy,
            wz::runtime_tokio::session_glue::WhatAmI::Router,
            &params.zid,
            self_locators.clone(),
        )
        .await?;
    }
    // Neither consumer compiles: the binding stays (it is where the advertise is
    // DECIDED) and the discard keeps that build warning-clean — the same shape
    // `multicast_qos` / `no_admin_read` use at the top of this function.
    #[cfg(not(any(
        feature = "adminspace-router-linkstate",
        feature = "scouting-responder"
    )))]
    let _ = &self_locators;

    // §5.23 adminspace-router-linkstate — host the router's built-in admin
    // queryable on `@/<zid>/router/**`. The self-sourced qabl is advertised into
    // BOTH meshes at register time (+ re-advertised to late joiners via the derive
    // fold), so a GET from a DIRECTLY-attached OR a REMOTE (cross-node) querier
    // routes to this router, self-dispatches at the route_request empty-route tail,
    // and this handler renders LIVE from the link-state nets per query: one
    // `linkstate/<region>` leg per region of the router's hats, `north` its routers
    // and the peers' subregion its peers, and `route/successor/**` from the
    // routers' net (the wz mirror of upstream's `linkstate_data` and
    // `route_successor`). Root `local_data` (self identity + the
    // listen locator) rides the shared `answer_admin_query` SSOT.
    //
    // R2685 — this comment used to end "the router's `sessions[]` transport
    // table, its config surface (replies \"{}\"), and its per-tier sub/qabl
    // introspection are NAMED deferrals", and all three have since been paid:
    // R2636 gave `sessions[]` the live face set, R2684 rendered the config leg,
    // and the introspection legs are built below. A comment that names a
    // deferral the code beneath it has already closed reads as the current
    // contract, which is how this atom's reason kept re-counting residuals.
    //
    // The sessions this router admits, worked out at each admission from the config as it stands
    // here and from what the node has timed of its own keepalives: a host dearer than the one the
    // costs were recorded on admits fewer, and the bound a burst meets is the calibrated one once
    // the first sessions of it are up. Taken before the admin host below because the capacity
    // report reads the refusals the accept loop counts on this handle.
    // The host's own speed, timed on a private socket before any session exists, so that the first
    // sessions of a burst are admitted on a figure of this host and not only on the recorded one.
    let probed = wz::runtime_tokio::calibrate_with_probe();
    log::info!("wz-ap-demo router-hat: keepalive cost probe timed {probed} writes");
    let session_ceiling = {
        let cfg = host_cfg.guard().clone();
        wz::runtime_tokio::accept_loop::SessionCeiling::new(move || {
            cfg.effective_max_sessions().limit
        })
    };
    // The ceiling bounds who is admitted, not who stays. Sessions admitted while the host was
    // quiet, at a cost the load that comes later multiplies, can be more than the loaded host
    // serves, and their leases run out one after another; a router that declared its CPU share
    // therefore reads the lateness of its keepalive timers, and cuts when they are late
    // (`wz_runtime_tokio::capacity_control`). On a thread of its own and not in this loop, which a
    // router in that state runs every few seconds.
    if opts.capacity.is_some() {
        if let Err(e) = wz::runtime_tokio::capacity_control::spawn_capacity_control(
            host_cfg.guard().clone(),
            forwarder.shed_registry(),
            session_ceiling.clone(),
        ) {
            log::error!(
                "wz-ap-demo router-hat: the capacity control did not start ({e}): the sessions \
                 admitted past what the host serves will not be shed"
            );
        }
    }
    #[cfg(feature = "adminspace-router-linkstate")]
    {
        use wz::runtime_tokio::adminspace::{
            admin_queryable_key, answer_admin_query, answer_router_admin_query, AdminAnswerCtx,
            AdminAnswerOutcome, AdminRouterCtx,
        };
        use wz::runtime_tokio::query_sink::{QueryRef, ReplyOut};
        use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;
        let zid_hex = zid_to_zenoh_hex(&params.zid);
        // SSOT-derive the role from `params.whatami` (= "router"), as run_peer does.
        let whatami_str = params.whatami.to_str();
        let version = env!("CARGO_PKG_VERSION").to_string();
        // The admin `local_data` dial locator: the router sets no forwarder
        // self-locator, but its listen address is a faithful `local_data` locator
        // — the SAME string the Hello carries, taken from the ONE decision above
        // rather than re-derived here (R2089, open-debt item 222).
        let locators: Vec<String> = self_locators.clone();
        let queryable_key = admin_queryable_key(&zid_hex, whatami_str);
        let routers_view = forwarder.routers_net_view();
        // R2636 — taken BEFORE the handler moves, for the same reason the two
        // graph views are: the handler is stored INSIDE the forwarder and so
        // cannot borrow it back.
        let sessions_view = forwarder.sessions_view();
        let linkstate_view = forwarder.linkstate_regions_view();
        // R2685 — the declaration tables, taken here for the SAME reason the
        // three views above are: the handler is stored inside the forwarder and
        // so cannot borrow it back at query time.
        #[cfg(feature = "adminspace-introspection-handlers")]
        let declarations_view = forwarder.declarations_view();
        // R311y781 — the router's permit source, closing the y780 residual. The SAME
        // shape the peer host uses: one shared `WzConfig` whose live
        // `admin_permissions` slice both admin ctxs re-read per GET, seeded once from
        // `--no-admin-read`. A router that answered its adminspace unconditionally was
        // the last shipping wz node the gate could not reach.
        // R2634 — BORROWED, not rebuilt. This host used to construct a second
        // `WzConfig` here, seeded from the same flags as the one the forwarder
        // runs on; two instances of a LIVE config is the desync `with_max_links`
        // warns about, and it became load-bearing the moment a config slice
        // (the router link weights) had to be both applied to the forwarder and
        // re-readable afterwards. The permits and the retry policy it used to set
        // are set where the cell is built, above.
        let admin_cfg = Arc::clone(&host_cfg);
        log::info!(
            "wz-ap-demo router-hat: adminspace read permit = {}",
            wz::runtime_tokio::admin_read_permit(&admin_cfg.guard().admin_permissions())
        );
        let node_stats_h = node_stats.clone();
        #[cfg(feature = "router-multicast-faces")]
        let membership_h = mcast_membership.clone();
        let handler = move |view: &QueryRef<'_>,
                            out: &mut dyn ReplyOut,
                            _: wz::runtime_tokio::router_forward::EntityId| {
            // Resolved per GET off the shared config, exactly as the peer host does —
            // zenoh re-reads the live config inside its admin handler
            // (net/runtime/adminspace.rs:456-457). ONE read feeds BOTH the root ctx
            // and the router-tier ctx below, so a permit change can never leave the
            // two halves of one GET disagreeing.
            let admin_read =
                wz::runtime_tokio::admin_read_permit(&admin_cfg.guard().admin_permissions());
            // Root local_data / config / metrics via the shared SSOT.
            //
            // R2684 — this comment said "config \"{}\" + sessions[] empty are named
            // deferrals on the pure router" and BOTH halves had stopped being true:
            // R2636 gave `sessions[]` the live face set twelve lines below, and the
            // config leg is rendered here now. A comment that names a deferral the
            // code beneath it has already paid is worse than no comment -- it is
            // read as the current contract, which is how this atom's reason kept
            // re-counting a residual R2636 had closed.
            let stats = node_stats_h
                .as_ref()
                .map(wz::runtime_tokio::node_stats::NodeStats::snapshot);
            // §5.23 `adminspace-core` — per GET off the same shared config the
            // permit above is read from.
            let metadata_json = String::from(admin_cfg.guard().admin_metadata_json());
            // R2859 — the members of this router's group, per GET off the face's
            // own peer table: the rows upstream lists after the unicast ones. A
            // router built without a group face is on no group and lists none.
            #[cfg(feature = "router-multicast-faces")]
            let multicast_peers = membership_h.admin_peers();
            #[cfg(not(feature = "router-multicast-faces"))]
            let multicast_peers: Vec<
                wz::runtime_tokio::adminspace::AdminMulticastPeer,
            > = Vec::new();
            let ctx = AdminAnswerCtx {
                zid_hex: &zid_hex,
                whatami: whatami_str,
                version: &version,
                locators: &locators,
                metadata_json: &metadata_json,
                read: admin_read,
                // R2844 — the node's registry; see the peer host above.
                stats: stats.as_ref(),
                multicast_peers: &multicast_peers,
            };
            // R311y237 — the router node's compiled-in plugin registry.
            #[cfg(feature = "adminspace-plugins-handlers")]
            let plugins = wz::runtime_tokio::compiled_plugins();
            #[cfg(not(feature = "adminspace-plugins-handlers"))]
            let plugins: Vec<wz::runtime_tokio::adminspace::AdminPlugin> = Vec::new();
            // R2636 (open-debt item 748) — the router's `sessions[]` transport
            // table, read LIVE per GET off the shared face set. It was a literal
            // `&[]` here, so this node answered "no sessions" whatever it was
            // connected to; the peer host has reported its own since R311y473.
            // Per GET and not captured once, because faces come and go and an
            // operator asking what this router holds must get the answer as of
            // the question.
            let sessions = sessions_view.admin_sessions();
            // R2684 — the router's `config` leg, rendered PER GET off the same
            // shared `WzConfig` the permit above is resolved from. It was the
            // literal `"{}"`, so this node answered "no configuration" whatever it
            // had been started with, while the peer host has rendered its own since
            // R311y812. Same call (`to_admin_json`), same handle type
            // (`Rc<RefCell<WzConfig>>`), and per GET for the reason `sessions[]`
            // above is: a config can be rewritten over the admin plane, so an
            // answer captured once would describe a moment the operator did not ask
            // about.
            let config_json = admin_cfg.guard().to_admin_json();
            // R2685 — the router's per-tier sub/qabl introspection, read LIVE per
            // GET off the declaration tables. It was a literal `&[]` here, so this
            // node answered "nothing is declared" whatever its mesh had told it,
            // while the peer host has reported its own since R311y203.
            //
            // Built per GET and NOT re-snapshotted on an app tick the way the peer
            // host's buffer is: that buffer exists because `run_peer`'s handler
            // cannot reach the forwarder, and the view above removes the need. So
            // freshness here is the GET, not a tick, which is what upstream gives
            // (it answers from the live tables inside its own handler).
            #[cfg(feature = "adminspace-introspection-handlers")]
            let declarations = {
                use wz::runtime_tokio::adminspace::{AdminDeclaration, AdminEntityKind};
                let subs = declarations_view
                    .subscribers()
                    .into_iter()
                    .map(|(keyexpr, sources)| AdminDeclaration {
                        kind: AdminEntityKind::Subscriber,
                        keyexpr,
                        sources,
                    });
                let qabls = declarations_view
                    .queryables()
                    .into_iter()
                    .map(|(keyexpr, sources)| AdminDeclaration {
                        kind: AdminEntityKind::Queryable,
                        keyexpr,
                        sources,
                    });
                // R2694 — the THIRD leg. Gated a second time on the token TABLES:
                // unlike subscribers and queryables the tier tables themselves are
                // optional here, so without them there is no fact to fold rather
                // than an empty one. The publisher/querier legs are absent by a
                // DIFFERENT reason and correctly so — upstream's router hat
                // returns an empty map from both
                // (`zenoh/src/net/routing/hat/router/pubsub.rs` @
                // `fn sourced_publishers`), so this host emitting nothing for them
                // is faithful, not a gap.
                #[cfg(feature = "routing-token-tables")]
                let tokens = declarations_view
                    .tokens()
                    .into_iter()
                    .map(|(keyexpr, sources)| AdminDeclaration {
                        kind: AdminEntityKind::Token,
                        keyexpr,
                        sources,
                    });
                #[cfg(not(feature = "routing-token-tables"))]
                let tokens = std::iter::empty::<AdminDeclaration>();
                subs.chain(qabls).chain(tokens).collect::<Vec<_>>()
            };
            #[cfg(not(feature = "adminspace-introspection-handlers"))]
            let declarations: Vec<wz::runtime_tokio::adminspace::AdminDeclaration> = Vec::new();
            if answer_admin_query(
                view,
                out,
                &ctx,
                &sessions,
                &declarations,
                &plugins,
                &config_json,
            ) == AdminAnswerOutcome::DeniedRead
            {
                log::error!(
                    "{}",
                    wz::runtime_tokio::adminspace::denied_read_diagnostic(view.keyexpr)
                );
            }
            // The ROUTER-tier legs, rendered LIVE per GET: one `linkstate/<region>`
            // leg for each region of the router's hats, and the successor routes.
            let linkstate = linkstate_view.regions_text();
            let successors = routers_view.route_successors_hex();
            let rctx = AdminRouterCtx {
                zid_hex: &zid_hex,
                whatami: whatami_str,
                linkstate: &linkstate,
                successors: &successors,
                // The SAME resolved permit as the root ctx — read once above.
                read: admin_read,
            };
            if answer_router_admin_query(view, out, &rctx) == AdminAnswerOutcome::DeniedRead {
                log::error!(
                    "{}",
                    wz::runtime_tokio::adminspace::denied_read_diagnostic(view.keyexpr)
                );
            }
        };
        if let Some(id) = host_id(&ids, &queryable_key) {
            forwarder.register_local_queryable(
                id,
                &queryable_key,
                wz::runtime_tokio::adminspace::ADMIN_QUERYABLE_COMPLETE,
                Box::new(handler),
            );
            log::info!(
                "wz-ap-demo router-hat: adminspace router legs hosted at {queryable_key} \
                 (linkstate/<region>, route/successor)"
            );
        }

        // The capacity report, under the extension root and not inside upstream's admin space:
        // a GET for `@/**` cannot meet it, so upstream's answers are the bytes they were. Read
        // per GET off the live config, the face table and the accept loop's own counters, and
        // gated by the same admin read permit as every admin leg.
        {
            use wz::runtime_tokio::adminspace::{answer_capacity_query, capacity_report_key};
            let capacity_zid = zid_to_zenoh_hex(&params.zid);
            let capacity_key = capacity_report_key(&capacity_zid);
            let capacity_cfg = Arc::clone(&host_cfg);
            let capacity_sessions = forwarder.sessions_view();
            let capacity_counters = session_ceiling.clone();
            let capacity_egress = forwarder.egress_view();
            let capacity_handler =
                move |view: &QueryRef<'_>,
                      out: &mut dyn ReplyOut,
                      _: wz::runtime_tokio::router_forward::EntityId| {
                    let read = wz::runtime_tokio::admin_read_permit(
                        &capacity_cfg.guard().admin_permissions(),
                    );
                    let report = capacity_cfg.guard().capacity_report(
                        capacity_sessions.admin_sessions().len(),
                        capacity_counters.refused_over_max_sessions(),
                        capacity_counters.refused_over_capacity(),
                        capacity_counters.shed_over_capacity(),
                        Some(capacity_egress.counts()),
                    );
                    if answer_capacity_query(view, out, &capacity_zid, read, &report)
                        == AdminAnswerOutcome::DeniedRead
                    {
                        log::error!(
                            "{}",
                            wz::runtime_tokio::adminspace::denied_read_diagnostic(view.keyexpr)
                        );
                    }
                };
            if let Some(id) = host_id(&ids, &capacity_key) {
                forwarder.register_local_queryable(
                    id,
                    &capacity_key,
                    true,
                    Box::new(capacity_handler),
                );
                log::info!("wz-ap-demo router-hat: capacity report hosted at {capacity_key}");
            }
        }

        // The resource snapshot, under the same extension root: a task takes one on the build's
        // period from the host's own readings and from what every face's receive path has
        // counted, and a GET for `zext/@/<zid>/snapshot` is answered with the latest, gated by the
        // same admin read permit.
        #[cfg(feature = "resource-snapshot")]
        {
            use wz::runtime_tokio::adminspace::snapshot_key;
            use wz::runtime_tokio::resource_snapshot_host::SnapshotService;
            let snapshot_zid = zid_to_zenoh_hex(&params.zid);
            let snapshot_key = snapshot_key(&snapshot_zid);
            let snapshot_cfg = Arc::clone(&host_cfg);
            let service = SnapshotService::new(&opts.tuning.runtime_limits);
            let messages = forwarder.messages_view();
            // What the router's unicast faces have counted, and what each group it joined has.
            let group_readers = group_readers;
            // The task runs as long as the node does; its handle is not kept.
            drop(service.spawn(move || {
                let mut total = messages.reading();
                for group in &group_readers {
                    total.merge(&group());
                }
                total
            }));
            let snapshot_handler =
                move |view: &QueryRef<'_>,
                      out: &mut dyn ReplyOut,
                      _: wz::runtime_tokio::router_forward::EntityId| {
                    let read = wz::runtime_tokio::admin_read_permit(
                        &snapshot_cfg.guard().admin_permissions(),
                    );
                    if service.answer(view, out, &snapshot_zid, read)
                        == AdminAnswerOutcome::DeniedRead
                    {
                        log::error!(
                            "{}",
                            wz::runtime_tokio::adminspace::denied_read_diagnostic(view.keyexpr)
                        );
                    }
                };
            if let Some(id) = host_id(&ids, &snapshot_key) {
                forwarder.register_local_queryable(
                    id,
                    &snapshot_key,
                    true,
                    Box::new(snapshot_handler),
                );
                log::info!("wz-ap-demo router-hat: resource snapshot hosted at {snapshot_key}");
            }
        }
    }

    // `--session-lifecycle` on the router host: the same two queries the peer
    // hosts, answered from this router's faces and the links joined to them. See the
    // peer arm for what is hosted and what the grants decide.
    #[cfg(feature = "session-close-ingress")]
    if session_lifecycle {
        // Decision D6 — the router's loop holds its connect endpoints by their
        // machines, so a close withdraws the peer there and it is not dialled
        // again; without the reconcile there is no intent to withdraw.
        #[cfg(feature = "router-connect-reconcile")]
        let intent = wz::runtime_tokio::accept_loop::LoopIntent(reconcile_tx.clone());
        #[cfg(not(feature = "router-connect-reconcile"))]
        let intent = wz::runtime_tokio::lifecycle_query::NoIntent;
        // The machines the status query reads: the board the loop publishes them
        // to, the same one handed to the loop below.
        #[cfg(feature = "router-connect-reconcile")]
        let machines = peer_board.clone();
        #[cfg(not(feature = "router-connect-reconcile"))]
        let machines = wz::runtime_tokio::lifecycle_query::NoMachines;
        // The opener asks the same loop, from the graphs this router learns its
        // nodes' locators in; without the reconcile there is no loop to ask.
        #[cfg(feature = "router-connect-reconcile")]
        let opener = wz::runtime_tokio::session_lifecycle_open::LinkstateOpener::over(
            forwarder.node_locators(),
            reconcile_tx.clone(),
        );
        #[cfg(not(feature = "router-connect-reconcile"))]
        let opener = wz::runtime_tokio::lifecycle_query::NoOpener;
        let grants = declared_session_grants(node_declaration.as_deref()).unwrap_or_else(|e| {
            log::warn!("wz-ap-demo router-hat: {e}; every lifecycle verb is refused");
            wz::runtime_tokio::lifecycle_query::HeapGrants::default()
        });
        host_session_lifecycle(
            &wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&params.zid),
            params.whatami.to_str(),
            grants,
            lifecycle_node_key(params.whatami.to_str(), cert_paths.tls_key.as_deref()),
            forwarder.lifecycle_directory(),
            LoopLifecycle {
                intent,
                machines,
                opener,
            },
            |pattern, handler| {
                let id = host_id(&ids, pattern).ok_or("no entity id is left")?;
                forwarder.register_local_queryable(id, pattern, true, handler);
                Ok::<usize, &str>(0)
            },
        );
    }
    #[cfg(not(feature = "session-close-ingress"))]
    if session_lifecycle {
        let _ = node_declaration;
        log::warn!(
            "wz-ap-demo router-hat: --session-lifecycle requires the \
             `session-close-ingress` feature; no lifecycle query is hosted"
        );
    }

    // R2649 — the config-WRITE plane sits OUTSIDE the admin-QUERYABLE block above,
    // and that is a correction rather than a tidy-up. It used to be nested inside
    // it, so hosting a WRITE required `adminspace-router-linkstate`, which is the
    // feature for RENDERING the link-state trees to a GET. The consequence was
    // stated in `run-ci.sh`'s own E7b note without being read as a defect:
    // `router-connect-reconcile`'s WIRE producer was compiled out of a build that
    // enables `router-connect-reconcile` and nothing else, so the feature could
    // not reach its own second producer.
    //
    // It needs none of that block: a forwarder to register on, the shared config
    // for the permit, and the node's own zid and role. All three come from
    // function scope, which is why unnesting costs nothing but re-deriving them.
    //
    // R2393 (router-connect-reconcile) — the config-WRITE subscriber that makes
    // the runtime connect list reachable from the WIRE, closing this atom's last
    // live residual: "the trigger is a one-shot --connect-after CLI argument
    // rather than a live config-modification subscription, where upstream
    // re-enters update_peers on config change".
    //
    // NOTHING about the dial changes. The reconcile channel, its add-dedup and
    // the accept loop's ADD-ONLY apply have existed since R311y202; what the
    // residual named was that the channel had exactly ONE producer, a timer that
    // fires once. This is a second producer — the same shape R2333 closed on
    // transport-multicast, where the residual had moved from "there is no way to
    // stop" to "nothing asks to stop".
    //
    // On the FORWARDER (`register_local_subscriber`, R2393) rather than a Session
    // declare: this host is forwarder-based with no single Session, which is why
    // `run_storage_host` exists as a separate per-client-Session mode at all.
    //
    // R2822 — and only under `adminspace-write`, the gate this handler consults.
    // `router-config-mutate` requires that feature; `router-connect-reconcile`
    // does not, because `--connect-after` still drives its channel without a
    // wire write. A reconcile-only build therefore hosts no write subscriber,
    // where it used to host one that applied every write unpermitted.
    #[cfg(all(
        feature = "adminspace-write",
        any(feature = "router-connect-reconcile", feature = "router-config-mutate")
    ))]
    {
        use wz::runtime_tokio::adminspace::{
            parse_admin_config_write, AdminConfigWrite, AdminConfigWriteBody,
            AdminConfigWriteOutcome, AdminConfigWriteSpace,
        };
        use wz::runtime_tokio::sink::SampleRef;
        // Re-derived here rather than borrowed from the queryable block, which
        // is the whole point of the unnesting: both come from `params`, and the
        // config is the SAME `RefCell` through an `Rc` clone, so the read and
        // write gates still cannot disagree about what this node permits —
        // which is what the clone was for when it lived up there.
        let write_zid_hex = wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&params.zid);
        let write_whatami_str = params.whatami.to_str();
        let write_space = AdminConfigWriteSpace::new(&write_zid_hex, write_whatami_str);
        let write_key = String::from(write_space.subscription_pattern());
        let write_cfg = Arc::clone(&host_cfg);
        // Belongs to the ConnectAdd arm alone: the reconcile channel exists
        // only under the feature that intent is named for, and the plane
        // above no longer does.
        #[cfg(feature = "router-connect-reconcile")]
        let write_tx = reconcile_tx.clone();
        // R2661 — THE STRIP PREFIX IS GONE, and with it the defect this comment
        // used to describe. The first cut of this host passed
        // `format!("{write_key}/")` — the PATTERN plus a slash — where the PREFIX
        // belonged: it compiles, it registers, it logs, and then `strip_prefix`
        // never matches, so every PUT decodes `NotAWrite` and is silently
        // ignored. The comment that replaced it claimed one shared origin made
        // the two "impossible to mismatch", which was FALSE while both were
        // `String`: one origin stops a spelling slip, not a transposition. There
        // is now one value, `write_space`, and no second string to hand over.
        // The intent queue this handler stashes into; the app-tick loop owns
        // the sinks and drains it.
        #[cfg(feature = "router-config-mutate")]
        let write_pending_config = Arc::clone(&pending_config_writes);
        let write_handler = move |sample: &SampleRef<'_>| {
            // Re-read per PUT off the SAME live config the GET gate reads —
            // a permit captured at setup could not answer a permission changed
            // since, which is the frozen-permit divergence this tree has already
            // paid for twice.
            let write_permitted = wz::runtime_tokio::admin_write_permitted(
                sample.keyexpr,
                &write_cfg.guard().admin_permissions(),
            );
            match parse_admin_config_write(
                &write_space,
                sample.keyexpr,
                AdminConfigWriteBody::of_sample(sample),
                write_permitted,
                &wz::runtime_tokio::admin_write_knows_config_key,
            ) {
                #[cfg(feature = "router-connect-reconcile")]
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::ConnectAdd(eps)) => {
                    // ⚠ NOT the same entry point as `--connect-after`, and R2393
                    // corrected this comment after claiming it was. The CLI path
                    // goes through `resolve_mesh_dial_target`, which is ASYNC and
                    // RESOLVES a DNS name before dialling; this handler is a sync
                    // closure on the Push ingress and cannot await a resolver, so
                    // it parses only. The consequence, stated rather than left to
                    // be discovered: a NAMED endpoint is accepted here and then
                    // refused downstream by the accept loop's `mesh_dial_plan`
                    // fold (R2233), which warns by name. So the wire form takes
                    // an IP locator; the CLI's accepted set is a strict superset.
                    //
                    // ALL-OR-NOTHING at this layer too: the decoder rejected
                    // empty elements, and an element that does not PARSE stops
                    // the whole batch rather than dialling its parsable half.
                    let mut locs = Vec::with_capacity(eps.len());
                    let mut bad: Option<String> = None;
                    for ep in &eps {
                        match wz::runtime_tokio::locator::parse_any_locator(ep) {
                            Ok(l) => locs.push(l),
                            Err(_) => {
                                bad = Some(ep.clone());
                                break;
                            }
                        }
                    }
                    match bad {
                        Some(ep) => log::warn!(
                            "wz-ap-demo router-hat: config-write connect-add ignored; \
                                 {ep} is not a locator (the batch applies whole or not at all)"
                        ),
                        None => {
                            let n = locs.len();
                            // A closed channel means the face loop is gone — a
                            // shutdown, not an error to shout about.
                            // R2671 (item 770) — an ADD on the channel, not a
                            // replace. This used to send `locs` bare, which the
                            // loop adopted as the WHOLE desired set, so a
                            // `connect-add` of one endpoint silently evicted
                            // every startup `--connect` target from the re-dial
                            // set. Nothing failed at the time: the live faces
                            // stay up, and the loss only shows when one of them
                            // drops and never comes back.
                            if write_tx
                                .send(wz::runtime_tokio::accept_loop::ConnectReconcile::Add(locs))
                                .is_ok()
                            {
                                log::info!(
                                    "wz-ap-demo router-hat: config-write connect-add \
                                         reconciled {n} endpoint(s) onto the connect list"
                                );
                            }
                        }
                    }
                }
                // R2648 — the RUNTIME config-key write. `SetKey` carries the
                // key as DATA rather than as a variant of its own (its doc
                // says so: no decoder arm, no intent and no host arm per
                // key), so what decides whether this host can serve a given
                // key is the runtime-mutable REGISTRY, never a literal list
                // here. A literal would be a second answer to "which keys
                // can change while this node runs".
                //
                // ⚠ R2655 — THE REGISTRY LOOKUP THAT USED TO BE HERE IS GONE,
                // and removing it is the point rather than a tidy-up. It asked
                // "is this key runtime-mutable, and is its slice the one slice
                // this host serves", which is a SECOND answer to a question
                // `set_by_key_with` now answers from the sinks it was handed —
                // `NotRuntimeMutable` for the first half, `NeedsSink` for the
                // second. Two answers to one question is how a host and a
                // registry start disagreeing about which keys a node can change.
                //
                // So the handler queues, unconditionally, and the drain reports
                // the verdict by name. A key this host cannot serve costs one
                // queue entry and one log line a tick later, which is the price
                // of having exactly one judge.
                #[cfg(feature = "router-config-mutate")]
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey { key, value }) => {
                    // ⚠ IT LOGS THE QUEUEING AND NOT AN ACCEPTANCE, and the
                    // wording is the difference: this handler no longer knows
                    // whether the key is servable here, so "queued" is the whole
                    // of what it can truthfully say. The line is kept because it
                    // is the only thing separating "the PUT never arrived" from
                    // "the drain never ran" when an apply is missing.
                    log::info!("wz-ap-demo router-hat: config-write {key} queued for apply");
                    write_pending_config.guard().push(PendingConfigWrite {
                        key,
                        value: Some(value),
                    });
                }
                // R2655 — the DELETE twin, and it is here for the reason the two
                // halves of the write gate are everywhere else in this tree: a
                // reader who finds one must find the other. Before this round it
                // fell through to the `Apply(other)` arm below and was logged as
                // decoded-but-not-applied, which was true of this host and is
                // not any more.
                #[cfg(feature = "router-config-mutate")]
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveKey { key }) => {
                    log::info!("wz-ap-demo router-hat: config-write {key} delete queued for apply");
                    write_pending_config
                        .guard()
                        .push(PendingConfigWrite { key, value: None });
                }
                // Every other intent decodes here (the decoder is one SSOT) but
                // this host applies none: the ACL slice and the storage manager
                // belong to the peer and storage hosts.
                AdminConfigWriteOutcome::Apply(other) => log::warn!(
                    "wz-ap-demo router-hat: config-write intent {other:?} decoded but \
                         this host does not apply it; ignored"
                ),
                // zenoh logs a denied write at error (`adminspace.rs:397`).
                AdminConfigWriteOutcome::Denied => log::error!(
                    "wz-ap-demo router-hat: config-write on {} DENIED \
                         (adminspace.permissions.write is false)",
                    sample.keyexpr
                ),
                AdminConfigWriteOutcome::Malformed => {
                    log::warn!("wz-ap-demo router-hat: config-write malformed payload; ignored")
                }
                AdminConfigWriteOutcome::UnknownKey(k) => {
                    log::warn!("wz-ap-demo router-hat: config-write unknown sub-key {k}; ignored")
                }
                // R2646 — a DELETE of an action-named sub-key, kept apart
                // from UnknownKey above: this node HAS the sub-key and has
                // no meaning for deleting it.
                AdminConfigWriteOutcome::NotDeletable(k) => log::warn!(
                    "wz-ap-demo router-hat: config-write DELETE of '{k}' has no meaning \
                         (it names an action, not a config key); ignored"
                ),
                // R2660 — the ENCODING is refused, not the value.
                AdminConfigWriteOutcome::NotUtf8 => log::error!(
                    "wz-ap-demo router-hat: config-write payload is not utf8; ignored {}",
                    sample.keyexpr
                ),
                // R2661 — aimed at this space, but with a `**` where the format
                // writes a one-chunk slot; reported rather than silently dropped.
                AdminConfigWriteOutcome::AmbiguousSpaceAddress => log::error!(
                    "wz-ap-demo router-hat: config-write key addresses a SET of config \
                         spaces (`**` in the zid or whatami chunk); ignored {}",
                    sample.keyexpr
                ),
                AdminConfigWriteOutcome::NotAWrite => {}
            }
        };
        if let Some(id) = host_id(&ids, &write_key) {
            forwarder.register_local_subscriber(id, &write_key, Box::new(write_handler));
            log::info!("wz-ap-demo router-hat: adminspace config WRITE at {write_key}");
        }
    }

    // The node's id as the host loop's heartbeat names it, read before `params` moves into the
    // face loop below.
    let host_zid_hex = wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(&params.zid);
    // How each face is driven, from the node's snapshot, read before `params` moves too.
    let face_drive = params.policy.routing_face_drive();
    let loop_fut = peer_loop_shared(
        FaceSources {
            // R2099 (item 512) — EVERY bound `listen/endpoints` member.
            listeners,
            dial_targets: dials,
            // R2233 (open-debt item 585) — the router-hat's OUTBOUND trust
            // material, the dial mirror of the cert its listen presents. One
            // build, shared by the static federation dials, the reconcile-added
            // ones, and every re-dial.
            dial_config: std::sync::Arc::new(opts.dial_certs.build(&opts.tuning)?),
            // No gossip-autoconnect on a router (zenoh: routers are reached via
            // configured links, `default_autoconnect_matcher(Router)` is empty) —
            // so no dial-intent stream, exactly run_peer's `--autoconnect`-off arm.
            dial_intents: None,
            mcast_ingress,
            mcast_members,
            mcast_group_subs,
            reconcile,
            // A router-hat holds ONE link per peer; router-tier aggregation is
            // unwired (zenoh's unicast.max_links applies to routers too, but wz's
            // multilink demo path is the --peer mesh mode, run_peer).
            #[cfg(feature = "transport-multilink")]
            max_links: 1,
            // R2758 — the session bound, off the ONE live `WzConfig` this host
            // runs on (`host_cfg`, R2634) exactly as the `--peer` mesh loop
            // takes it off its own: a router-hat holds faces in the same table
            // and is the node most likely to reach the limit. "One source, not
            // two", which is the rule the `host_cfg` comment states.
            max_sessions: host_cfg.guard().effective_max_sessions().limit,
            accept: opts.accept,
            ceiling: Some(session_ceiling.clone()),
            peer_board: loop_board,
            // R2095 (open-debt item 513) — the capability offer every face this
            // router-hat opens carries, built by `mesh_offer` from the SAME argv
            // words the `--peer` mesh mode reads. The item named both run-modes
            // and it meant both: a `--router-hat` dial went out through the bare
            // open too, so a router configured `transport/unicast/lowlatency`
            // offered the lean transport to nobody.
            //
            // R2944 — a link's QoS band is not in it: it is each dialled
            // endpoint's own, staged at the dial. A router-hat holds one link
            // per peer (`max_links: 1` above), so the aggregation path R2096
            // wired for item 516 is not reached from this run-mode at all.
            offer: opts.offer,
            // R311y786 — the re-dial schedule, from `--connect-retry` (default =
            // zenoh's own 1s/4s/x2). This is the router's ONE source for it: the
            // same value seeds the admin config below, so the cadence the loop runs
            // and the cadence the config GET reports cannot disagree.
            retry: opts.connect_retry,
            // R2844 — the same registry the metrics leg serves.
            stats: node_stats,
        },
        params,
        TokioTime::new(),
        DEFAULT_OPEN_TICK_MS,
        shutdown,
        {
            // R2159 (open-debt item 229) — the CONNECT phase's witness, on the
            // event stream the loop already reports through. See the peer twin.
            let faces_up_ev = connect_faces_up;
            move |event: &AcceptEvent| {
                // R2951 — this node's own dials only, as upstream counts them.
                if matches!(event, AcceptEvent::FaceUp(face) if face.dialed) {
                    faces_up_ev.set(faces_up_ev.get() + 1);
                }
                log_face_event("router-hat", event)
            }
        },
        forwarder.clone(),
        face_drive,
    );
    tokio::pin!(loop_fut);

    // OBSERVE-only application driver: a pure router hosts no publisher/subscriber,
    // so the tick samples the dual-mesh convergence + transit for the e2e
    // witnesses. The topology flood + spanning-tree recompute + query-timeout reap
    // run on the FaceForwarder seam (peer_loop drives the tick), NOT here.
    let mut app_tick = tokio::time::interval(Duration::from_millis(APP_TICK_MS));
    // One-shot latch for the `--connect-after` reconcile fire (below).
    #[cfg(feature = "router-connect-reconcile")]
    let mut reconcile_fired = false;
    // R2655 — the last value APPLIED per config key, which is what the drain
    // below dedups the harness's repeated PUTs against. Keyed by config key
    // rather than a single slot, because two keys are two independent writes and
    // one superseding the other would be a fact about the queue rather than
    // about the configuration.
    #[cfg(feature = "router-config-mutate")]
    let mut last_applied_config_write: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    // High-water node counts per tier (teardown collapses the live graphs toward
    // self, so the peak is the meaningful converged-size witness — the run_peer
    // peak_nodes discipline, per net).
    let mut peak_routers = 0usize;
    let mut peak_peers = 0usize;
    // Per-tier convergence high-water announced so far (self alone = 1). A log
    // fires each time a tier reaches a NEW high (self + each newly-learned
    // neighbour), so the trace steps through convergence (2 node(s), then 3, ...)
    // rather than latching at the first >= 2 and hiding later joins. A single
    // router never sees a Router neighbour, so the routers-net line stays silent
    // until federation (ACTIVATION-4). NOTE: these in-run logs are a convergence
    // TRACE — a test that needs a SPECIFIC converged size asserts the deterministic
    // shutdown-summary peak below (which cannot race the tick), not this edge.
    let mut last_announced_peers = 1usize;
    let mut last_announced_routers = 1usize;
    let mut last_data_seen = 0usize;
    let mut last_data_sent = 0usize;
    // The longest a keepalive timer of this router was served after its time, as last logged.
    let mut last_lateness_ms = 0u64;
    let mut lateness_violation_logged = false;
    // The ceiling as last set, so a change is said once.
    let mut last_ceiling = session_ceiling.get();
    let mut last_cost_ns: Option<u64> = None;
    let mut last_queries_seen = 0usize;
    let mut last_deferred_client = 0usize;
    let mut announced_client_sub = false;
    let mut announced_mesh_sub = false;
    let mut announced_future_push = false;
    let mut announced_future_qabl_push = false;
    #[cfg(feature = "routing-token-tables")]
    let mut announced_future_token_push = false;
    // I3c one-shot latches (mcast-ingress DR plane).
    #[cfg(feature = "router-multicast-faces")]
    let mut announced_mcast_members = false;
    #[cfg(feature = "router-multicast-faces")]
    let mut announced_mcast_federated = false;
    #[cfg(feature = "router-multicast-faces")]
    let mut announced_mcast_suppressed = false;
    // S3 sub-plane reachability barrier latch.
    #[cfg(feature = "router-multicast-faces")]
    let mut announced_mcast_group_subs = false;
    // R311y411 — ingest-witness latch, the router-hat twin of the peer loop's
    // `announced_ingest`. See its use below for why the router tier needs one.
    let mut announced_ingest = false;
    // A loop of this process that is busy for half a lease is reported while the sessions it
    // serves can still be told from the ones it has lost (`wz_runtime_tokio::liveness`). The
    // face loop inside `loop_fut` turns its own heartbeat, step by step; this one is the host's:
    // the application tick makes it pass at least every `APP_TICK_MS`, so a pass that does not
    // come for the threshold is a stop of this loop (its tick, its connect watch, or the poll of
    // the face loop).
    wz::runtime_tokio::liveness::set_stall_after(Duration::from_millis(
        host_cfg.guard().effective_lease_ms() / 2,
    ));
    let host_heartbeat = wz::runtime_tokio::liveness::Heartbeat::register(
        format!("router-hat host loop {host_zid_hex}"),
        &["a pass of the host loop"],
        None,
    );
    let summary = loop {
        host_heartbeat.turn(0);
        tokio::select! {
            done = &mut loop_fut => break done,
            // R2159 (open-debt item 229) — the DIAL phase's budget elapsing; the
            // peer twin's arm, verbatim.
            _ = connect_watch.elapsed() => {
                if let Some(e) = connect_watch.verdict("router-hat") {
                    log::error!("wz-ap-demo router-hat: {e}");
                    phase_give_up = Some(e);
                    if let Some(tx) = phase_tx.take() {
                        let _ = tx.send(());
                    }
                }
            }
            _ = app_tick.tick() => {
                // R2648 — the config-write DRAIN: intent -> reconfigure. This is
                // the half the handler structurally cannot do, because it is
                // stored inside the forwarder and so cannot hold `&forwarder`;
                // here both that and the shared config are in hand.
                //
                // `take()` into a local FIRST so the slot's borrow ends before
                // the reconfigure runs -- the handler is free to stash the next
                // write while this one is being applied.
                //
                // A refusal is LOGGED and the live config is left alone, which
                // is the one place this differs from the startup install above:
                // there a duplicate destination is a hard error because the node
                // has not started yet, and here it must not take the node down.
                // `set_by_key_with` snapshots before it stores and rolls back if
                // the consumer refuses, so a refused write has changed nothing.
                //
                // ⚠ R2655 — THE SINKS ARE BOTH OF THE FORWARDER'S, which is what
                // makes this host's write surface the whole registry rather than
                // one slice: `RouterForwarder` implements `InterceptorSink` AND
                // `RouterLinkWeightSink`, so naming both here is not optimism
                // about a future sink — it is the two this object already is.
                #[cfg(feature = "router-config-mutate")]
                {
                    // `take` into a local FIRST so the queue's borrow ends before
                    // the writes run -- the handler is free to stash the next one
                    // while these are being applied.
                    let queued: Vec<PendingConfigWrite> =
                        std::mem::take(&mut *pending_config_writes.guard());
                    let sinks = wz::runtime_tokio::config::ConfigSinks::none()
                        .with_interceptors(&*forwarder)
                        .with_router_link_weights(&*forwarder);
                    // R2667 — the `connect/endpoints` consumer, and it is the
                    // only sink here that is NOT the forwarder. The desired
                    // connect-set lives as a loop-local inside the face drive
                    // loop, so there is no object to hand over; what can be
                    // handed over is the SENDER the loop already drains, which
                    // is also what `--connect-after` and the `connect-add`
                    // intent write to. All three producers therefore converge
                    // on one seam rather than each growing its own.
                    //
                    // Shadowed rather than chained because the builder method is
                    // `#[cfg]`-gated on a feature this host does not require:
                    // chaining it unconditionally would not compile on a
                    // router-hat build without the reconcile substrate.
                    #[cfg(feature = "router-connect-reconcile")]
                    let sinks = sinks.with_connect_endpoints(&reconcile_tx);
                    for write in queued {
                        // IDEMPOTENT, and it has to be: the harness re-publishes
                        // the same PUT every app tick, so an operator writing a
                        // value ONCE would have the sink re-driven, and the log
                        // would say "applied", for the life of the node.
                        //
                        // ⚠ AGAINST THE LAST APPLIED INTENT, not against the live
                        // value, and R2648's warning about a shadow does not reach
                        // this one. That warning is about comparing a DERIVED form
                        // with a source form -- the peer's `acl-deny` drain cannot
                        // compare a keyexpr with the compiled policy it became. This
                        // compares source text with the source text last applied,
                        // which cannot drift from itself, and it is the only
                        // comparison available once the queue stops being typed.
                        if last_applied_config_write.get(&write.key) == Some(&write.value) {
                            continue;
                        }
                        let key = write.key.clone();
                        let outcome = match &write.value {
                            Some(value) => {
                                host_cfg.guard().set_by_key_with(&key, value, &sinks)
                            }
                            None => host_cfg.guard().remove_by_key_with(&key, &sinks),
                        };
                        match outcome {
                            Ok(()) => {
                                let verb = if write.value.is_some() { "wrote" } else { "deleted" };
                                log::info!(
                                    "wz-ap-demo router-hat: config-write {verb} {key} \
                                     at runtime"
                                );
                                last_applied_config_write.insert(key, write.value);
                            }
                            // NOT recorded as applied: a refused write must be
                            // retried if the operator writes it again, and a key
                            // whose subtree is not ready yet becomes writable the
                            // moment the entries it names arrive.
                            Err(err) => log::warn!(
                                "wz-ap-demo router-hat: config-write {key} refused: \
                                 {err:?}"
                            ),
                        }
                    }
                }
                // `--connect-after` reconcile fire: once the deadline elapses, send
                // the listed endpoints on the reconcile channel as an ADD; the loop
                // dials an endpoint the set does not hold yet. One shot, latched.
                // Fires within one app-tick of the deadline — the test gates on the
                // resulting FaceUp event, not on the exact instant.
                //
                // An ADD, the verb `connect-add` sends, and not a REPLACE by the
                // startup dials followed by these. The connect list counts each
                // listing of an endpoint as a link of its own (`EndpointKey`), so
                // that concatenation listed an endpoint named by both `--connect`
                // and `--connect-after` twice, and the loop dialled it a second
                // time; an ADD leaves the startup members, their DNS resolution
                // included, where they are.
                #[cfg(feature = "router-connect-reconcile")]
                if let Some((deadline, added)) = reconcile_schedule.as_ref() {
                    if !reconcile_fired && tokio::time::Instant::now() >= *deadline {
                        reconcile_fired = true;
                        log::info!(
                            "wz-ap-demo router-hat: --connect-after fired; reconciling \
                             connect-list with {} added endpoint(s)",
                            added.len()
                        );
                        let _ = reconcile_tx.send(
                            wz::runtime_tokio::accept_loop::ConnectReconcile::Add(
                                added.clone(),
                            ),
                        );
                    }
                }
                let routers = forwarder.routers_net_node_count();
                let peers = forwarder.linkstatepeers_net_node_count();
                peak_routers = peak_routers.max(routers);
                peak_peers = peak_peers.max(peers);
                if peers > last_announced_peers {
                    last_announced_peers = peers;
                    log::info!("wz-ap-demo router-hat: peers-net converged ({peers} node(s))");
                }
                if routers > last_announced_routers {
                    last_announced_routers = routers;
                    log::info!("wz-ap-demo router-hat: routers-net converged ({routers} node(s))");
                }
                // R311y411 — INGEST witness, mirroring the peer loop's (this loop had
                // none). `routers-net converged` above rises on `add_link` from the
                // INIT-derived zid+whatami, i.e. it is HANDSHAKE-satisfiable and says
                // nothing about the link-state WIRE. But the shutdown summary's
                // `learned mesh topology` is gated on `forwarder.ingested() > 0`, which
                // only rises inside `ingest_inbound_linkstate_tier` — a real
                // `LinkStateList` decode. A topology e2e that settles on convergence
                // and then terminates can therefore race the flood and lose a witness
                // it already earned. This is the deterministic post-ingest barrier that
                // closes that window, and it matters most on an UNRELIABLE link
                // (quic-datagram), where a missed flood is never retransmitted.
                if !announced_ingest && forwarder.ingested() > 0 {
                    announced_ingest = true;
                    log::info!(
                        "wz-ap-demo router-hat: ingested neighbour link-state ({} so far)",
                        forwarder.ingested()
                    );
                }
                // Arrival witness: a Push reached this router. The peers know only
                // THIS router's address (no autoconnect), so a rise proves the data
                // plane reached here; whether it left again is the relay witness below.
                let seen = forwarder.data_seen();
                if seen > last_data_seen {
                    last_data_seen = seen;
                    log::info!("wz-ap-demo router-hat: received mesh data ({seen} push(es))");
                }
                // The sessions this router admits, from what it has measured of its own
                // keepalives (`session_ceiling` above works it out at each admission). A host
                // dearer than the recorded one lowers it; it never rises above the recorded
                // bound. Said once per change, with the cost behind it.
                {
                    let admitted = host_cfg.guard().effective_max_sessions();
                    let cost = wz::runtime_tokio::keepalive_emission_cost_floor_ns();
                    let median = wz::runtime_tokio::keepalive_emission_cost_median_ns();
                    // A median that wobbles by a few percent moves the limit by a few
                    // sessions and the cost by a few nanoseconds; that is not news. The cost
                    // is said when it is first read and when it moves by a tenth, because it
                    // is the figure a reader needs to tell whether the host is dearer than
                    // the one the model was recorded on, even while the limit is unmoved.
                    let cost_moved = match (cost, last_cost_ns) {
                        (Some(now), Some(then)) => now.abs_diff(then) > then / 10,
                        (Some(_), None) => true,
                        (None, _) => false,
                    };
                    if cost_moved || admitted.limit.abs_diff(last_ceiling) > last_ceiling / 20 {
                        log::info!(
                            "wz-ap-demo router-hat: admitting at most {} sessions ({:?} bound; \
                             a keepalive emission costs {:?} ns here, lower decile; median {:?})",
                            admitted.limit,
                            admitted.limiter,
                            cost,
                            median
                        );
                        last_ceiling = admitted.limit;
                        last_cost_ns = cost;
                    }
                }
                // The keepalive timer's lateness, the number the lease depends on
                // (`docs/router-data-plane-scaling.md` section 7.4). Logged when the longest
                // so far grows by a tenth of a second, so a quiet router logs nothing and a
                // starved one leaves a monotone trail whose last line is the run's maximum.
                // Past `2T/3` a peer's lease is spent and the capacity promise, if one was
                // declared, no longer holds: said once, at warn.
                {
                    const LATENESS_LOG_STEP_MS: u64 = 100;
                    let late = wz::runtime_tokio::keepalive_timer_lateness_max_ms();
                    if late >= last_lateness_ms + LATENESS_LOG_STEP_MS {
                        last_lateness_ms = late;
                        log::info!("wz-ap-demo router-hat: keepalive timer lateness max ({late} ms)");
                    }
                    let limit = wz::runtime_tokio::capacity::keepalive_lateness_limit_ms(
                        host_cfg.guard().effective_lease_ms(),
                    );
                    if !lateness_violation_logged && late > limit {
                        lateness_violation_logged = true;
                        log::warn!(
                            "wz-ap-demo router-hat: a keepalive timer was served {late} ms late, over \
                             the {limit} ms a lease allows: the sessions of this router are at risk, \
                             and a declared CPU share is not being met"
                        );
                    }
                }
                // R2904 — the RELAY witness: a Push LEFT this router. `received
                // mesh data` above counts what arrived, and since R2901 a wz peer
                // default-sends its own data to its gateway, so arrival no longer
                // implies relay.
                let sent = forwarder.data_sent();
                if sent > last_data_sent {
                    last_data_sent = sent;
                    log::info!("wz-ap-demo router-hat: relayed mesh data ({sent} push(es))");
                }
                // Double-delivery guard transit witness: another gateway carries
                // a peer-source Push north for a keyexpr this router's client
                // subscribes, so this router DEFERRED the duplicate peer-source
                // copy (the carrier's router-source copy delivers exactly once).
                // R2879 keys it on the inter-region filter, which replaced the
                // master election on the data plane. A rise proves the guard
                // fired (a broken guard never defers, and double-delivers).
                let deferred = forwarder.deferred_client_delivery_seen();
                if deferred > last_deferred_client {
                    last_deferred_client = deferred;
                    log::info!(
                        "wz-ap-demo router-hat: deferred a non-carrier client delivery \
                         ({deferred} suppressed)"
                    );
                }
                // Query transit witness: a Request(Query) crossed this router. With no
                // autoconnect the querier reaches the queryable only THROUGH the router
                // mesh, so a rise proves this router routed the query — the query-plane
                // twin of the data transit witness above (the 2-router query-federation
                // e2e asserts it on BOTH routers to pin the cross-mesh transit).
                let queries = forwarder.queries_seen();
                if queries > last_queries_seen {
                    last_queries_seen = queries;
                    log::info!("wz-ap-demo router-hat: routed a query ({queries} request(s))");
                }
                // Data-plane READINESS witness (barrier for the pico cross-impl e2e):
                // fires ONCE when this router has installed a client's DeclareSubscriber
                // in client_subs, so a test can gate a PUBLISHER's spawn on R provably
                // holding the subscription — a router-confirmed barrier instead of
                // covering the declare-propagation race with a Put burst (the data-plane
                // twin of the router's own "holds N queryable(s)" line).
                if !announced_client_sub && forwarder.client_subs_seen() > 0 {
                    announced_client_sub = true;
                    log::info!("wz-ap-demo router-hat: learned a client sub");
                }
                // REVERSE-data READINESS witness (barrier for the reverse leg):
                // fires ONCE when this router has INGESTED a peer router's (e.g.
                // zenohd's) DeclareSubscriber off the mesh, so a test can gate a
                // PUBLISHER-behind-wz spawn on R provably holding the remote
                // subscription — the write-filter interest a pico publisher sends
                // is answered non-empty only once wz holds a matching sub here
                // (the mesh twin of the "learned a client sub" data-plane witness).
                if !announced_mesh_sub && forwarder.mesh_subs_seen() > 0 {
                    announced_mesh_sub = true;
                    log::info!("wz-ap-demo router-hat: learned a mesh sub");
                }
                // I3c mcast-ingress DR witnesses (router-multicast-faces): the
                // on-group ROUTER member relay + the two DR-gate arms. The
                // membership witness is the loop-safety BARRIER a two-router e2e
                // waits on (each router has the OTHER in its DR candidate set before
                // any Put arrives, killing the startup double-DR transient); the
                // federated/suppressed pair is the deterministic single-bridge proof
                // (exactly ONE of two group-sharing routers federates a keyexpr).
                #[cfg(feature = "router-multicast-faces")]
                {
                    if !announced_mcast_members && forwarder.mcast_member_peak() >= 1 {
                        announced_mcast_members = true;
                        log::info!(
                            "wz-ap-demo router-hat: on-group router members converged ({})",
                            forwarder.mcast_member_peak()
                        );
                    }
                    if !announced_mcast_federated && forwarder.mcast_ingress_federated() > 0 {
                        announced_mcast_federated = true;
                        log::info!(
                            "wz-ap-demo router-hat: federated a mcast-ingress push into the mesh (DR)"
                        );
                    }
                    if !announced_mcast_suppressed && forwarder.mcast_ingress_suppressed() > 0 {
                        announced_mcast_suppressed = true;
                        log::info!(
                            "wz-ap-demo router-hat: suppressed a mcast-ingress federation (not DR)"
                        );
                    }
                    // S3 reachability BARRIER: fires ONCE when this router has
                    // INGESTED an on-group subscriber's DeclareSubscriber and
                    // ADVERTISED it into the unicast mesh. A cross-impl test gates a
                    // mesh-side PUBLISHER's readiness on this — the router provably
                    // holds + advertised the on-group sub before the Put, so the Put
                    // routes toward the router and egresses to the group (resolving
                    // reachability limit (a)). The sub-plane twin of the members barrier.
                    if !announced_mcast_group_subs && forwarder.group_subs_advertised_peak() >= 1 {
                        announced_mcast_group_subs = true;
                        log::info!(
                            "wz-ap-demo router-hat: advertised on-group subscriber(s) into the mesh ({})",
                            forwarder.group_subs_advertised_peak()
                        );
                    }
                }
                // FUTURE-push witness (barrier-free discriminator for the
                // pub-before-sub reverse leg): fires ONCE when this router has
                // PROACTIVELY pushed an unsolicited DeclareSubscriber to a CLIENT
                // face whose FUTURE interest predated the subscription (y146
                // push_future_subscription). A publisher that declared BEFORE any
                // subscriber has its write-filter deactivated ONLY by this push;
                // asserting it distinguishes the FUTURE push from a raced CURRENT
                // interest dump (both otherwise silent).
                if !announced_future_push && forwarder.future_pushes_seen() > 0 {
                    announced_future_push = true;
                    log::info!("wz-ap-demo router-hat: pushed a future subscriber");
                }
                // FUTURE-push QUERY-plane twin (barrier-free discriminator for the
                // querier-before-queryable leg): fires ONCE when this router has
                // PROACTIVELY pushed an unsolicited DeclareQueryable to a CLIENT face
                // whose FUTURE queryable interest predated the queryable (y150
                // push_future_queryable). A querier that declared BEFORE any queryable
                // has its write-filter deactivated ONLY by this push; asserting it
                // distinguishes the FUTURE push from a raced CURRENT interest dump.
                if !announced_future_qabl_push && forwarder.future_qabl_pushes_seen() > 0 {
                    announced_future_qabl_push = true;
                    log::info!("wz-ap-demo router-hat: pushed a future queryable");
                }
                // FUTURE-push LIVELINESS-TOKEN twin (§5.21 routing-token-tables,
                // barrier-free discriminator for the token cross-impl leg): fires
                // ONCE when this router has PROACTIVELY pushed an unsolicited
                // DeclareToken to a CLIENT face whose FUTURE token interest predated
                // the token (slice-4 push_future_token). A liveliness subscriber that
                // declared BEFORE any token receives the token ONLY via this push
                // (a FUTURE-only interest has no CURRENT dump to race), so asserting
                // it proves the delivery was the proactive push, not a raced dump.
                #[cfg(feature = "routing-token-tables")]
                if !announced_future_token_push && forwarder.future_token_pushes_seen() > 0 {
                    announced_future_token_push = true;
                    log::info!("wz-ap-demo router-hat: pushed a future token");
                }
            }
        }
    };

    log::info!(
        "wz-ap-demo router-hat: shutdown; dialed {}, accepted {}, served {} \
         peer(s), peak {} concurrent face(s), ingested {} link-state(s), peak \
         routers-net {} node(s), peak peers-net {} node(s), {} data push(es) \
         received, {} data push(es) relayed",
        summary.dialed,
        summary.accepted,
        summary.established,
        summary.peak_concurrent,
        forwarder.ingested(),
        peak_routers,
        peak_peers,
        forwarder.data_seen(),
        forwarder.data_sent()
    );
    // Deterministic shutdown witnesses (the run_peer counterparts): a router that
    // INGESTED a neighbour's link-state converged over the wire, one that RECEIVED
    // any Push, and one that RELAYED any — each emitted unconditionally at teardown
    // so a test need not race the 250 ms app tick. A router receives pushes it
    // correctly declines to relay, so the last is the transit proof.
    if forwarder.ingested() > 0 {
        log::info!(
            "wz-ap-demo router-hat: learned mesh topology (ingested {} \
             link-state(s), peak routers-net {} node(s), peak peers-net {} node(s))",
            forwarder.ingested(),
            peak_routers,
            peak_peers
        );
    }
    if forwarder.data_seen() > 0 {
        log::info!(
            "wz-ap-demo router-hat: received mesh data ({} push(es))",
            forwarder.data_seen()
        );
    }
    if forwarder.data_sent() > 0 {
        log::info!(
            "wz-ap-demo router-hat: relayed mesh data ({} push(es))",
            forwarder.data_sent()
        );
    }
    // The query-plane transit counterpart (latched, emitted unconditionally on >0 at
    // teardown so a test need not race the app tick) — a router that ROUTED any Query
    // carried query transit, the proof the 2-router query-federation e2e asserts on
    // both routers.
    if forwarder.queries_seen() > 0 {
        log::info!(
            "wz-ap-demo router-hat: routed a query ({} request(s))",
            forwarder.queries_seen()
        );
    }
    // FUTURE-push counterpart (latched, emitted unconditionally on >0 at teardown
    // so a test need not race the 250 ms app tick) — the y146 proactive-push proof
    // the pub-before-sub reverse leg asserts.
    if forwarder.future_pushes_seen() > 0 {
        log::info!(
            "wz-ap-demo router-hat: pushed a future subscriber ({} push(es))",
            forwarder.future_pushes_seen()
        );
    }
    // FUTURE-push QUERY-plane counterpart (latched, emitted unconditionally on >0 at
    // teardown so a test need not race the 250 ms app tick) — the y150 proactive qabl
    // push proof the querier-before-queryable leg asserts.
    if forwarder.future_qabl_pushes_seen() > 0 {
        log::info!(
            "wz-ap-demo router-hat: pushed a future queryable ({} push(es))",
            forwarder.future_qabl_pushes_seen()
        );
    }
    // FUTURE-push LIVELINESS-TOKEN counterpart (latched, emitted unconditionally on
    // >0 at teardown so a test need not race the 250 ms app tick) — the slice-4
    // proactive token-push proof the token cross-impl leg asserts.
    #[cfg(feature = "routing-token-tables")]
    if forwarder.future_token_pushes_seen() > 0 {
        log::info!(
            "wz-ap-demo router-hat: pushed a future token ({} push(es))",
            forwarder.future_token_pushes_seen()
        );
    }
    // I3c mcast-ingress DR witnesses, LATCHED at teardown (emitted unconditionally
    // on a non-zero peak / count so a test never races the 250 ms app tick). The
    // peak member count proves the JOIN->relay->set chain ran; the federated /
    // suppressed pair is the deterministic single-bridge loop-safety proof.
    // R2333 (open-debt item 15) — the graceful multicast departure, driven HERE
    // because this is after the accept loop returned, i.e. after the shutdown
    // signal that ended it. Each face signals its drive loop and is AWAITED, so
    // the group `Close` (R311y782) is provably on the wire before this process
    // exits; dropping the handles instead would stop the loops but race the exit.
    // The outcome is logged per face because "the face stopped" and "the face
    // announced that it stopped" are different claims, and a face whose bind had
    // failed reports `None` — never a graceful departure it did not make.
    #[cfg(feature = "router-multicast-faces")]
    for (which, stop) in mcast_stops {
        match stop.stop().await {
            Some(outcome) => log::info!(
                "wz-ap-demo router-hat: multicast {which} face stopped gracefully ({outcome:?})"
            ),
            None => log::warn!(
                "wz-ap-demo router-hat: multicast {which} face announced no departure \
                 (it never bound, or its task did not join)"
            ),
        }
    }
    #[cfg(feature = "router-multicast-faces")]
    {
        if forwarder.mcast_member_peak() > 0 {
            log::info!(
                "wz-ap-demo router-hat: peak on-group router members {}",
                forwarder.mcast_member_peak()
            );
        }
        if forwarder.mcast_ingress_federated() > 0 {
            log::info!("wz-ap-demo router-hat: federated a mcast-ingress push into the mesh (DR)");
        }
        if forwarder.mcast_ingress_suppressed() > 0 {
            log::info!("wz-ap-demo router-hat: suppressed a mcast-ingress federation (not DR)");
        }
    }
    // R2159 (open-debt item 229) — the peer twin's ending: the witnesses above
    // say what this node did, this says why it stopped.
    match phase_give_up {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// R311y282 — the `volume_id` the storage-host maps its hosted storages onto,
/// per the operator's `--storage-host-dir` choice: a durable `"fs"` when a dir
/// is given AND the `storage-backend-filesystem` backend is compiled, else the
/// volatile default `"mem"`. Zenoh-faithful: the storage VOLUME is a HOST /
/// deployment concern (a config-file / CLI choice), NOT a client wire selection
/// — zenoh storages are configured on the router, not picked over a live
/// connection. So `--storage-host-dir` is the operator declaring "this host's
/// storages are durable", not a per-`storage-add` wire field (that wire field is
/// the deferred §5.23 follow-up, `adminspace.rs` `parse_storage_add_payload`).
///
/// Gated on `adminspace-config-hotreload` — its only caller is the storage-host
/// run-mode (`run_storage_host`, same gate); on a build without it the fn would
/// be dead code (`-D warnings` reject).
#[cfg(feature = "adminspace-config-hotreload")]
fn storage_host_volume_id(dir: Option<&str>) -> &'static str {
    match dir {
        #[cfg(feature = "storage-backend-filesystem")]
        Some(_) => "fs",
        _ => "mem",
    }
}

/// R311y812 — read the LIVE adminspace permissions off the storage host's shared
/// config, the per-GET resolve [`run_storage_host`]'s admin handler makes.
///
/// ONE place decides what a POISONED lock means, and the answer is DENY. A handler
/// that panicked while holding this lock leaves the permit state unknown, and an
/// admin gate whose input is unknown must not answer — the alternative, `unwrap`,
/// panics a second time inside a queryable callback and denies nothing on the way.
/// This is a wz-side concern with no upstream counterpart: zenoh reads its config
/// through a lock that does not poison.
#[cfg(feature = "adminspace-config-hotreload")]
fn admin_permissions_of(
    cfg: &std::sync::Arc<std::sync::Mutex<wz::runtime_tokio::config::WzConfig>>,
) -> wz::runtime_tokio::adminspace::AdminSpacePermissions {
    match cfg.lock() {
        Ok(c) => c.admin_permissions(),
        Err(_) => wz::runtime_tokio::adminspace::AdminSpacePermissions {
            read: false,
            write: false,
        },
    }
}

/// R311y812 — render the storage host's `config` admin leg off that same live
/// instance, so the permit and the reported config come from one moment.
///
/// A poisoned lock yields the empty object rather than a panic, for the reason
/// [`admin_permissions_of`] gives: the host reports nothing it cannot read.
#[cfg(feature = "adminspace-config-hotreload")]
fn admin_config_json_of(
    cfg: &std::sync::Arc<std::sync::Mutex<wz::runtime_tokio::config::WzConfig>>,
) -> String {
    match cfg.lock() {
        Ok(c) => c.to_admin_json(),
        Err(_) => "{}".to_string(),
    }
}

/// §5.23 `adminspace-core` — seed a host's live config with the `--metadata`
/// value, once, the way every run-mode that hosts an adminspace does.
///
/// ⚠ The `expect` is an assertion about `args::metadata_flag`, not a runtime
/// failure mode: that parser refuses, before any run-mode starts, every value
/// this builder could refuse, so reaching the `Err` arm means the two readers
/// disagree about what upstream can read — a defect to surface, not a value to
/// replace quietly with `null`.
#[cfg(any(
    feature = "routing-peer",
    feature = "adminspace-router-linkstate",
    feature = "adminspace-config-hotreload",
    feature = "adminspace-core"
))]
fn with_metadata_flag(
    cfg: wz::runtime_tokio::config::WzConfig,
    metadata: Option<&wz::runtime_tokio::json5::Json5Value>,
) -> wz::runtime_tokio::config::WzConfig {
    match metadata {
        Some(value) => cfg
            .with_metadata(value)
            .expect("--metadata was refused by args::metadata_flag if upstream cannot read it"),
        None => cfg,
    }
}

/// §5.23 `adminspace-core` — host a single-session node's admin space on its
/// own session: the `@/<zid>/<whatami>/**` queryable and the `config/**`
/// subscriber upstream's `AdminSpace::start` declares in every mode, both
/// routed, so another node reaches them through the router this session holds.
///
/// The library's pair, not a handler of this binary's: the key, the answerer
/// and the role in the key (the session's own, `client` for a dialled or
/// scouted run) are the ones every other wz admin host uses. The config is
/// seeded from the session's handshake params with the operator's permits and
/// `metadata`, and is the one the GET reads and a permitted PUT writes.
///
/// The locator list is empty: a client binds nothing, and upstream's client
/// lists none (`zenoh/src/net/runtime/adminspace.rs` @
/// `.get_locators_noloopback()`). A refusal is logged and leaves the session
/// running without the admin space, as a refused `--queryable` does.
#[cfg(feature = "adminspace-core")]
fn host_session_adminspace(
    session: &TokioSession,
    spec: crate::args::SessionAdminSpec,
) -> Option<wz::runtime_tokio::session::AdminSpace> {
    use wz::runtime_tokio::adminspace::{admin_queryable_key, AdminSpacePermissions};
    use wz::runtime_tokio::config::WzConfig;
    use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;

    let params = &session.actions().params;
    let key = admin_queryable_key(&zid_to_zenoh_hex(&params.zid), params.whatami.to_str());
    let config = with_metadata_flag(
        WzConfig::from_init_params(params).with_admin_permissions(AdminSpacePermissions {
            read: spec.read,
            write: spec.write,
        }),
        spec.metadata.as_ref(),
    );
    match session.declare_adminspace_with_config(env!("CARGO_PKG_VERSION"), Vec::new(), config) {
        Ok(admin) => {
            log::info!(
                "wz-ap-demo: adminspace hosted at {key} (read permit = {}, write permit = {})",
                spec.read,
                spec.write
            );
            Some(admin)
        }
        Err(e) => {
            log::warn!("wz-ap-demo: adminspace declare at {key} rejected: {e}");
            None
        }
    }
}

/// §5.23 `adminspace-core` — the storage host's `local_data` `metadata`, off
/// that same live instance per GET.
///
/// A poisoned lock yields `null`, for the reason [`admin_permissions_of`]
/// gives: the host reports nothing it cannot read, and `null` is the value
/// that claims nothing.
#[cfg(feature = "adminspace-config-hotreload")]
fn admin_metadata_json_of(
    cfg: &std::sync::Arc<std::sync::Mutex<wz::runtime_tokio::config::WzConfig>>,
) -> String {
    match cfg.lock() {
        Ok(c) => c.admin_metadata_json().to_string(),
        Err(_) => "null".to_string(),
    }
}

/// R311y277 (§5.23 `adminspace-config-hotreload` ACTIVATION) — the storage-HOSTING
/// run-mode (`--storage-host <listen>`): the config-diff-driven storage lifecycle
/// driven END-TO-END over the wire by a stock zenoh-pico client. A pico `z_put`
/// `@/<zid>/peer/config/storage-add <name>:<keyexpr>` live-spawns a
/// [`RuntimeStorageManager`](wz::runtime_tokio::storage_manager_service::RuntimeStorageManager)-hosted
/// storage, and a subsequent pico `z_get` `@/<zid>/peer/plugins/**` then reports
/// `storage_manager` state `Started` (`Loaded` before); `storage-del <name>`
/// reverses it. This is the ACTIVE-FLIP run-mode the y239 forward reserved: the
/// demo forwarder hosts ([`run_peer`]) are forwarder-based with no single Session
/// for `add_storage`, so this net-new mode hosts a per-client Session instead.
///
/// ## Multi-accept loop (why)
///
/// A stock pico `z_put` and `z_get` are SEPARATE one-shot processes, each opening
/// its own unicast session; a single unicast Session is 1:1 and cannot serve the
/// four sequential clients (add / get / del / get). So the host binds ONCE
/// ([`bind_endpoint`](wz::runtime_tokio::session_open::bind_endpoint)) then loops:
/// accept one client
/// ([`accept_bound_on`](wz::runtime_tokio::session_open::accept_bound_on)) -> open a
/// [`TokioSession`] -> declare the two admin handlers on it -> drive it to terminal
/// (the client disconnects when its one-shot exits) -> drop the session ->
/// re-accept. State that must persist across client sessions is HOISTED above the
/// loop.
///
/// ## The Send+'static handler bound forces Arc-shared state
///
/// `Session::declare_queryable` / `Session::declare_subscriber` callbacks are
/// `Send + 'static` (session/mod.rs), but the manager is NOT `Send` (the storage
/// `Volume` trait carries no `Send` bound). So the manager CANNOT be captured by a
/// handler — it stays task-local in the drive-loop dispatch closure (which has no
/// `Send` bound). The GET handler captures only `storage_started: Arc<AtomicBool>`
/// (+ owned admin-key Strings); the write handler captures only `pending:
/// Arc<Mutex<Vec<AdminConfigWrite>>>` (+ owned Strings). This is why [`run_peer`]'s
/// `Rc<RefCell<>>` forwarder handlers are NOT reused here — an `Rc` capture would be
/// a `cannot be sent between threads` compile error on the Session declare path.
///
/// ## Hosted storages are REBOUND per client session (R311y496)
///
/// A storage is created by `add_storage(&session, ..)` on whichever TRANSIENT
/// client Session carried the `storage-add`, and its capture subscriber and
/// answering queryable are bound to that session. Until R311y496 nothing
/// re-established them, so once that pico one-shot exited the storage was a
/// ZOMBIE: it kept the manager non-empty — `storage_started` stayed true, so a
/// later client's plugins GET reported `Started` — while capturing nothing and
/// answering nothing. The admin plane and the storage plane disagreed about the
/// same storage, and a real zenoh-pico `z_get` for a key a real zenoh-pico
/// `z_put` had just written received only the terminating Final
/// (`apfull_storage_plane_pico_interop.rs` leg 1, which failed before the fix).
///
/// The split is now explicit: the DATA is the `StorageState` over the
/// volume-created backend and belongs to the storage, while the two declaration
/// handles are a BINDING TO ONE SESSION. So every accepted client session calls
/// [`RuntimeStorageManager::rebind_all`](wz::runtime_tokio::storage_manager_service::RuntimeStorageManager::rebind_all),
/// which re-declares each hosted storage's
/// subscriber + queryable on that session against the same stored state. The
/// plugins-STATE witness is unaffected — it still reads `!manager.is_empty()` —
/// and it is now backed by a storage that genuinely serves.
///
/// Data OUTLIVING THE PROCESS is a separate question, and it is the VOLUME's:
/// `--storage-host-dir` puts hosted storages on a durable `FilesystemVolume`
/// whose mirror is rebuilt on open, so a restarted host serves what the previous
/// one stored; without it they ride the volatile `mem` volume and do not.
///
/// ## The adminspace READ permit (R311y812)
///
/// `--no-admin-read` denies this host's admin GET gate, closing the last
/// `adminspace-read` residual: R311y780 gave the peer hosts a live permit source
/// and R311y781 gave the router-hat one, leaving `--storage-host` the only
/// shipping run-mode that hardcoded `read: true`. The residual named the choice —
/// route this host through `Session::declare_adminspace_with_permissions_source`,
/// or give the run-mode its own flag plus config — and this is the second. The
/// first would have to widen the library declare to accept a DYNAMIC plugin
/// registry, because this host's answer is `compiled_plugins_dyn(storage_started)`
/// plus the dlopen'd records; that is a library change made for
/// one caller, where `--no-admin-read` is already one spelling meaning one thing
/// across `--peer` and `--router-hat`.
///
/// The live-config invariant is the same as those two hosts; only the SHARING
/// SHAPE differs. They hold an `Rc<RefCell<WzConfig>>` because their handler goes
/// through the non-`Send` `register_local_queryable`; this host's
/// `Session::declare_queryable` callback is `Send + 'static` (see above), so the
/// same one-instance-read-per-request invariant needs an `Arc<Mutex<_>>`.
/// R2374 (§5.23 `adminspace-read` / `adminspace-write`) — the `--storage-host`
/// knobs, bundled.
///
/// Bundled for exactly the reason [`RouterHatOpts`] is: [`run_storage_host`] was
/// at `clippy::too_many_arguments` with seven, and this round needed an eighth
/// (`config_write_permit`). The struct absorbs the knob rather than widening an
/// allow, which is the idiom R311y781 established here.
#[cfg(feature = "adminspace-config-hotreload")]
pub(crate) struct StorageHostOpts {
    /// `--storage-host-dir <path>`: hosted storages ride a durable
    /// `FilesystemVolume` rooted here rather than the volatile `mem` one.
    pub storage_dir: Option<String>,
    /// `--plugin <path.so>`, repeated: the dlopen'd plugin records that join the
    /// statically composed subsystems in the admin `plugins` leg.
    pub plugin_paths: Vec<String>,
    /// `--storage-volume <path.so>`, repeated, and the `--storage-volume-config`
    /// values that configure them — unresolved, since a volume's id is what its
    /// `.so` declares and the binding happens after `dlopen` (R2436).
    pub dynamic_volume: Option<crate::args::DynamicVolumeArgs>,
    /// `--storage-gc-period-ms` / `--storage-gc-lifespan-ms`.
    pub storage_gc: crate::args::StorageGcArgs,
    /// R311y812 — `--no-admin-read` DENIES this host's admin GET gate. The same
    /// bare presence flag `--peer` and `--router-hat` parse, so one spelling means
    /// one thing across every run-mode that hosts an adminspace.
    pub no_admin_read: bool,
    /// §5.23 `adminspace-core` — `--metadata <value>`; see [`PeerOpts::metadata`].
    pub metadata: Option<wz::runtime_tokio::json5::Json5Value>,
    /// R2374 — `--config-write-permit` PERMITS the config writes this host's
    /// subscriber receives, the write-side twin of the flag above and the same
    /// spelling `--peer` already parses.
    ///
    /// Until this round the storage host's config-WRITE subscriber passed a
    /// hardcoded `true` and consulted no `admin_write_permit`, so
    /// `permissions.write` had one shipping run-mode outside it. The permit is now
    /// seeded here and RE-READ per PUT off the same live config the GET gate
    /// reads, which is what upstream does by taking the config lock inside its
    /// admin `send_push` handler -- the same divergence the read gate's own
    /// frozen-permit clause named, on the write side.
    pub config_write_permit: bool,
    /// R2788 — `--plugins <section>`: the config's `plugins` section as JSON5
    /// text, which this host runs its storage manager from. A `--config` file
    /// naming `plugins` expands to it.
    pub plugins: Option<String>,
    /// `--plugins-loading`: a plugin the section names with no `__path__` is
    /// looked up by name (`plugins_loading/enabled: true`). Absent is the
    /// library's default, under which such a plugin is left unloaded.
    pub plugins_loading: bool,
    /// `--plugin-search-dirs <list>`: where that by-name lookup searches.
    /// `None` searches upstream's default list.
    pub plugin_search_dirs: Option<wz::runtime_tokio::plugin_search_dirs::LibSearchDirs>,
    /// `--aggregation-subscribers` / `--aggregation-publishers`: what each client session's
    /// storages declare their subscribers under.
    pub aggregation: wz::runtime_tokio::declaration_aggregation::DeclarationAggregation,
    /// `--batch-size` / `--lease-ms`.
    pub tuning: TransportTuning,
}

#[cfg(feature = "adminspace-config-hotreload")]
pub(crate) async fn run_storage_host(listen: &str, opts: StorageHostOpts) -> io::Result<()> {
    // Destructured back into the names the body already uses, so the bundle costs
    // this one statement rather than a rename through four hundred lines. The
    // bundle itself is `RouterHatOpts`' reason: this entry point was AT
    // `clippy::too_many_arguments` and R2374 needed one more knob.
    let StorageHostOpts {
        storage_dir,
        plugin_paths,
        dynamic_volume,
        storage_gc,
        no_admin_read,
        config_write_permit,
        plugins: startup_plugins,
        plugins_loading,
        plugin_search_dirs,
        aggregation,
        metadata,
        tuning,
    } = opts;
    // R2788 — the section is applied ONCE, at the first accepted session: a
    // storage is declared on a session, and before one exists there is nothing
    // to host it on and no client that could reach it. A build without
    // `zenoh-config` has no write gate to apply it through, and says so.
    #[cfg(feature = "zenoh-config")]
    let mut startup_plugins = startup_plugins;
    #[cfg(not(feature = "zenoh-config"))]
    if let Some(section) = startup_plugins {
        log::warn!(
            "wz-ap-demo storage-host: --plugins {section} given but this binary lacks the \
             `zenoh-config` feature — INERT, no plugin was started"
        );
    }
    let plugin_paths: &[String] = &plugin_paths;
    let dynamic_volume = dynamic_volume.as_ref();

    use std::sync::atomic::Ordering::Relaxed;

    // R2645 — `answer_admin_query` / `AdminAnswerCtx` / `QueryRef` / `ReplyOut`
    // are GONE from this host's imports, and their absence is the point: this
    // run-mode no longer re-implements the admin answerer, it declares through
    // the library seam and hands it the live inputs.
    use wz::runtime_tokio::adminspace::{
        admin_config_key, AdminConfigWrite, AdminConfigWriteSpace,
    };
    use wz::runtime_tokio::compiled_plugins_dyn;
    use wz::runtime_tokio::config::WzConfig;
    use wz::runtime_tokio::session_open::{accept_bound_on, bind_endpoint_with_config};
    use wz::runtime_tokio::storage_manager_service::RuntimeStorageManager;
    use wz::runtime_tokio::storage_volume::MemoryVolume;

    // R311y492 (§5.22) — the DYNAMIC plugin host. Loaded and started BEFORE the
    // listener binds, so a peer that connects at all connects to a node whose
    // plugin set is already settled; a plugin appearing mid-transcript would make
    // a foreign client's GET racy against startup rather than against anything
    // real.
    //
    // `registry` is bound for the whole function on purpose: it OWNS every
    // `libloading::Library`, and dropping it would `dlclose` a mapping the
    // process may still hold pointers into (see wz-runtime-tokio's plugin module
    // doc). Holding it to the end of the run-mode is the lifetime that is
    // actually correct.
    //
    // R2820 — the registry is now the notification PLANE's, which is what lets
    // a `plugins/<id>` config write start, stop and restart a library plugin
    // after startup. The `--plugin` paths below load into the same registry,
    // OUTSIDE the section: no config write stops them, and one that fails
    // leaves the node running, which is this flag's contract and not zenohd's
    // (zenohd's `--plugin` writes a `__required__` section entry). The plane
    // lives as long as this run-mode, which is the library lifetime the
    // leak below used to state.
    #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
    let library_plane = {
        // `plugins_loading/enabled` as `--plugins-loading` states it, which a `--config` run
        // adds whatever the file says, as zenohd turns by-name loading on over its file.
        let mut plane = wz::runtime_tokio::plugin_plane::DynamicPluginPlane::new(
            wz::runtime_tokio::plugin_plane::PluginsLoading::from_config(Some(plugins_loading)),
        );
        // `plugins_loading/search_dirs`: where that by-name lookup searches, by
        // this plane's every start.
        if let Some(dirs) = plugin_search_dirs {
            plane.set_search_dirs(dirs);
        }
        let registry = plane.registry_mut();
        for path in plugin_paths {
            // R2673 — DECLARE before loading, so a load that fails leaves a
            // record instead of vanishing. The declared NAME is the file stem:
            // upstream takes it from the config that named the plugin, and wz's
            // `--plugin` carries only a path, so the stem is the only name the
            // operator actually supplied. It is used ONLY until the load
            // succeeds, after which the library's own id keys the live slot.
            let declared = std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string());
            if let Err(e) = registry.declare(&declared, path) {
                log::warn!("wz-ap-demo storage-host: plugin '{declared}' not declared: {e}");
                continue;
            }
            match registry.load_declared(&declared).map(str::to_string) {
                Ok(id) => {
                    // R2675 (item 775) — the plugin's OWN id, which is what the
                    // admin record reports and what an operator recognises. The
                    // registry KEY stays the declared name (a failed load yields
                    // no id), but logging the key as the identity printed the
                    // file stem and broke Layer C1bp's barrier, which waits on
                    // `plugin '<library id>' Started`. Key and identity are two
                    // facts; upstream keeps them apart as `name` and `id`.
                    log::info!("wz-ap-demo storage-host: dlopen'd plugin '{id}' from {path}");
                    // ⚠ KEYED BY `declared`, NAMED BY `id`. Both are `&str`, so
                    // the compiler cannot tell them apart -- passing `id` here
                    // would look up a slot that does not exist under that key
                    // and report NotLoaded for a plugin that just loaded.
                    match registry.start(&declared, None) {
                        Ok(()) => {
                            log::info!("wz-ap-demo storage-host: plugin '{id}' Started — {path}")
                        }
                        // A refusal is REPORTED and the plugin stays Loaded. Exiting
                        // here would make one bad plugin take the node down, which is
                        // the opposite of what a plugin host is for.
                        Err(e) => log::warn!(
                            "wz-ap-demo storage-host: plugin '{id}' refused to start: {e}"
                        ),
                    }
                }
                // R2673 — the plugin STAYS in the registry as `Declared` and the
                // admin plane reports it, so a zenoh client can tell
                // declared-but-failed-to-load from never-asked-for. Before this
                // the record vanished with the error and the two were the same
                // observation.
                // R2676 — the phrase `plugin load failed` is a CONTRACT, not
                // prose: Layer C1bp's negative arm waits on it to know the host
                // refused a non-plugin rather than loading one or saying nothing
                // (`wz_plugin_dynamic_loading_pico.rs`, the
                // `wz_plugin_non_plugin_shared_object_is_refused_and_the_node_survives`
                // barrier). R2673 rewrote this line and dropped the phrase; the
                // barrier is hosted-only, so no local gate could see it go. Lead
                // with the failure and keep the slot state after it.
                // Open-debt item 777: `scripts/lib/barrier_needle_gate.py` now
                // grades that barrier's needle against this literal, so
                // rewording the line reds a push instead of a hosted run.
                Err(e) => log::warn!(
                    "wz-ap-demo storage-host: plugin load failed, '{declared}' \
                     stays Declared: {e}"
                ),
            }
        }
        plane
    };
    #[cfg(not(all(unix, feature = "plugin-dynamic-loading")))]
    let library_plane = {
        if !plugin_paths.is_empty() {
            log::warn!(
                "wz-ap-demo storage-host: --plugin given but this binary lacks the \
                 `plugin-dynamic-loading` feature — INERT, nothing was loaded"
            );
        }
        if plugins_loading {
            log::warn!(
                "wz-ap-demo storage-host: --plugins-loading given but this binary lacks the \
                 `plugin-dynamic-loading` feature — INERT, no plugin is looked up"
            );
        }
        if plugin_search_dirs.is_some() {
            log::warn!(
                "wz-ap-demo storage-host: --plugin-search-dirs given but this binary \
                 lacks the `plugin-dynamic-loading` feature — INERT, nothing is searched"
            );
        }
        NoLibraryPlane
    };
    // R2820 — LIVE, where it was a snapshot taken once at startup: a config
    // write can now start or stop a library plugin, and the admin plane must
    // report the state it left. Refreshed after every write the plane serves.
    let plugin_records = std::sync::Arc::new(std::sync::Mutex::new(library_plane.admin_records()));
    // Written to only through the `plugins` write path, which needs
    // `zenoh-config` — the `startup_plugins` idiom above.
    #[cfg(feature = "zenoh-config")]
    let mut library_plane = library_plane;
    use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;

    use crate::args::NodeKind;

    let session_clock = TokioTime::new();
    // The pico witness scrapes ONE zid across all four sequential client sessions,
    // so the host zid must be STABLE across accept-loop iterations: it is drawn
    // once per process, here, before the loop (R2885; until then the demo's
    // constant `01020304`, which every other wz node of the same build shared).
    let params = demo_session_init_params(
        NodeKind::StorageHost,
        crate::args::resolve_node_zid(None)?,
        &tuning,
    )?;
    let node_zid = params.zid;
    let zid_hex = zid_to_zenoh_hex(&node_zid);
    let whatami_str = params.whatami.to_str();

    // R2355 — the storage host HOLDS its scheme-keyed BoundListener. It used to
    // project to a raw TcpListener here (`into_tcp`), which made this the last
    // seam in the tree that forced a listen endpoint down to tcp: the same
    // `ws/...` string worked on `--router` and on the one-shot `--listen` and
    // failed here at bind. `accept_bound_on` borrows the listener across accepts
    // and runs the per-scheme SERVER upgrade, so bind-once/accept-many now works
    // for every scheme this build carries.
    // R2592 — bound through the SAME accept builder every other listen uses, so
    // the storage host's links take the node's per-link-kind socket config too.
    // It carries no server cert (the host has no cert flags), which is what the
    // cert-free `bind_endpoint` it replaces bound with.
    let accept_cfg = build_accept_config(&None, &None, &None, &None, &None, &tuning.link_defaults)?;
    let mut listener = bind_endpoint_with_config(listen, &accept_cfg).await?;
    let local = listener.local_addr_display()?;

    // The admin keys this host serves (SSOT-derived from the same zid/whatami).
    // R2645 — the QUERYABLE key is no longer built here: the library declare
    // derives it from the same `admin_queryable_key(zid, whatami)` SSOT, so
    // naming it twice would be two spellings of one fact.
    let config_key = admin_config_key(&zid_hex, whatami_str); // @/<zid>/peer/config
                                                              // R2661 — one value for the config-write SPACE: it is what this host
                                                              // subscribes to AND what decides whether an arriving keyexpr belongs here.
    let write_space = AdminConfigWriteSpace::new(&zid_hex, whatami_str);
    let write_key = String::from(write_space.subscription_pattern()); // @/<zid>/peer/config/**
                                                                      // R311y812 — the config the admin `config` leg answers from is now HELD, not
                                                                      // rendered and dropped: it is this host's live permit source, the third and last
                                                                      // shipping run-mode to get one (peer R311y780, router-hat R311y781). The GET
                                                                      // handler re-reads `admin_permissions()` off this one instance per request,
                                                                      // which is the whole of zenoh's gate — it takes the config lock INSIDE the
                                                                      // handler (`net/runtime/adminspace.rs:456-457`), so a runtime permission change
                                                                      // reaches the very next request where a captured bool never could.
                                                                      //
                                                                      // R2374 — `write` is now the FLAG rather than a hardcoded `true`. The round
                                                                      // before this one recorded `write: true` as "this host's actual behaviour",
                                                                      // because its config-WRITE subscriber passed a literal permit and consulted no
                                                                      // `admin_write_permit`; that was the truth and it was also the last shipping
                                                                      // run-mode outside `permissions.write`. Seeded here, re-read per PUT below,
                                                                      // and default-DENY like zenoh's `PermissionsConf` — a host that granted writes
                                                                      // to anyone by default is the asymmetry the write gate exists to remove.
    let admin_cfg = std::sync::Arc::new(std::sync::Mutex::new(with_metadata_flag(
        WzConfig::from_init_params(&params).with_admin_permissions(
            wz::runtime_tokio::adminspace::AdminSpacePermissions {
                read: !no_admin_read,
                write: config_write_permit,
            },
        ),
        // §5.23 `adminspace-core` — the initial `metadata`, into the live config
        // the admin GET reads.
        metadata.as_ref(),
    )));
    log::info!(
        "wz-ap-demo storage-host: adminspace read permit = {}",
        wz::runtime_tokio::admin_read_permit(&admin_permissions_of(&admin_cfg))
    );
    log::info!(
        "wz-ap-demo storage-host: adminspace write permit = {}",
        wz::runtime_tokio::admin_write_permit(&admin_permissions_of(&admin_cfg))
    );
    let version = env!("CARGO_PKG_VERSION").to_string();
    let locators = vec![format!("tcp/{local}")];

    // ── State HOISTED above the accept loop (persists across client Sessions) ──
    // The manager is TASK-LOCAL: captured only by the (non-Send) dispatch closure,
    // never by a (Send+'static) Session handler. `RuntimeStorageManager` is not
    // `Send` (the storage `Volume` trait carries no `Send` bound), so this placement
    // is load-bearing, not incidental. R/T are inferred from the `add_storage(&session,
    // ..)` call below (TokioSession's TokioRuntime / TokioTime).
    let mut manager = RuntimeStorageManager::new();
    manager.register_volume("mem", Box::new(MemoryVolume));
    // R311y282 — the operator's durability choice. `--storage-host-dir <dir>` ALSO
    // registers a durable FilesystemVolume under "fs" and maps every hosted storage
    // onto it (zenoh-faithful: the storage VOLUME is a host/deployment concern, not a
    // client wire field). Without the dir (or without the fs backend feature) storages
    // stay on the volatile "mem" volume — the pre-y282 behavior, unchanged.
    let hosted_volume_id = storage_host_volume_id(storage_dir.as_deref());
    #[cfg(feature = "storage-backend-filesystem")]
    if let Some(ref dir) = storage_dir {
        use wz::runtime_tokio::filesystem_storage::FilesystemVolume;
        manager.register_volume("fs", Box::new(FilesystemVolume::new(dir.clone())));
        log::info!(
            "wz-ap-demo storage-host: durable filesystem volume 'fs' rooted at {dir} \
             (hosted storages persist across a host restart)"
        );
    }
    #[cfg(not(feature = "storage-backend-filesystem"))]
    if storage_dir.is_some() {
        log::warn!(
            "wz-ap-demo storage-host: --storage-host-dir ignored (build without the \
             `storage-backend-filesystem` feature); storages are volatile"
        );
    }
    // R311y497 (§5.24 storage-mgr-dynamic-volume-loading) — the DYNAMIC volume.
    // Loaded and configured BEFORE the listener binds, for the same reason the
    // plugin host above is: a peer that connects at all connects to a node whose
    // volume set is already settled, so a foreign client's `storage-add` naming
    // this volume cannot race startup.
    //
    // It is registered under the id the `.so` ITSELF declares, not under an
    // operator-chosen name — otherwise two different libraries could be registered
    // as the same volume and a storage naming it would land on whichever was loaded
    // last. That declared id is what a client puts in
    // `storage-add <name>@<volume_id>:<keyexpr>`, so it is logged.
    #[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
    if let Some(dv) = dynamic_volume {
        use wz::runtime_tokio::dynamic_volume::DynamicVolume;
        // The `capability()` call below is the Volume trait's, and it is logged
        // rather than merely read: whether the loaded volume claims Durable is the
        // one thing an operator needs to see before trusting a storage to it.
        use wz::runtime_tokio::storage_volume::Volume;

        // R2436 — PHASE 1: dlopen every path and learn the id each `.so` declares.
        // Configuration is deliberately NOT applied yet. It cannot be: a config is
        // bound to a volume BY THAT DECLARED ID (upstream's shape — its `volumes`
        // field is a name-keyed object, not a positional list), and no id exists
        // before the library is mapped. A load failure is reported and skipped
        // exactly as before, so one bad path does not take the volume set down.
        let mut loaded: Vec<(String, &String, DynamicVolume)> = Vec::with_capacity(dv.paths.len());
        for path in &dv.paths {
            match DynamicVolume::load(path) {
                Ok(vol) => {
                    let id = vol.id().to_string();
                    // Two libraries declaring ONE id is refused, not last-wins.
                    // `register_volume` documents that re-registering replaces, and
                    // at the registry layer that is right; at the OPERATOR seam it
                    // is the silent misfire this round exists to remove — the
                    // storage would land on whichever `.so` was loaded last, with
                    // both paths in the log and nothing saying which one won.
                    if let Some((_, prior, _)) = loaded.iter().find(|(seen, _, _)| *seen == id) {
                        log::warn!(
                            "wz-ap-demo storage-host: storage volume from {path} declares id \
                             '{id}', already declared by {prior} — it is NOT registered; one \
                             id is one volume"
                        );
                        continue;
                    }
                    loaded.push((id, path, vol));
                }
                Err(e) => {
                    log::warn!(
                        "wz-ap-demo storage-host: storage volume load failed for {path}: {e}"
                    )
                }
            }
        }

        // R2436 — PHASE 2: bind each config to its volume by name. A refusal here
        // is an OPERATOR error (an unknown id, an ambiguous bare config, two
        // configs for one volume), not a volume's, so it is reported once and NO
        // volume is registered: applying the configs that did resolve would leave
        // the node serving a volume set the operator did not describe.
        let ids: Vec<String> = loaded.iter().map(|(id, _, _)| id.clone()).collect();
        match crate::args::bind_volume_configs(&ids, &dv.configs) {
            Ok(bound) => {
                // PHASE 3: configure and register, in argv order.
                for ((id, path, vol), config) in loaded.into_iter().zip(bound) {
                    match vol.configure(config.as_deref()) {
                        Ok(()) => {
                            let cap = vol.capability();
                            manager.register_volume(id.clone(), Box::new(vol));
                            log::info!(
                                "wz-ap-demo storage-host: dlopen'd storage volume '{id}' from \
                                 {path} ({cap:?}); a client mounts on it with \
                                 `storage-add <name>@{id}:<keyexpr>`"
                            );
                        }
                        // A volume that refused its configuration is NOT registered:
                        // a storage hosted on one would look durable and persist
                        // nothing. The node keeps serving so an operator can reach
                        // its admin plane to diagnose exactly this.
                        Err(e) => log::warn!(
                            "wz-ap-demo storage-host: storage volume '{id}' refused its \
                             configuration: {e} — it is NOT registered"
                        ),
                    }
                }
            }
            Err(e) => {
                log::warn!("wz-ap-demo storage-host: {e} — no dynamic storage volume is registered")
            }
        }
    }
    // The INERT arm names its operand, and that is what makes it correct rather
    // than merely polite: this arm is the ONLY reader of `DynamicVolumeArgs` in a
    // build that carries `adminspace-config-hotreload` without the volume feature,
    // so a warning that read no field left both fields dead — which `-D warnings`
    // rejects, and which Layers C1bh and E6h caught. An operator who passed a path
    // also learns WHICH path was ignored.
    #[cfg(not(all(unix, feature = "storage-mgr-dynamic-volume-loading")))]
    if let Some(dv) = dynamic_volume {
        log::warn!(
            "wz-ap-demo storage-host: --storage-volume {} given but this binary lacks \
             the `storage-mgr-dynamic-volume-loading` feature — INERT, nothing was \
             loaded{}",
            dv.paths.join(", "),
            if dv.configs.is_empty() {
                String::new()
            } else {
                format!(
                    " (--storage-volume-config {} is unused)",
                    dv.configs.join(", ")
                )
            }
        );
    }
    // The flag the GET handler reads; shared with the Send+'static handler via Arc.
    let storage_started = Arc::new(AtomicBool::new(false));
    // R311y828 — the storage_manager admin SUB-TREE
    // (`status/plugins/storage_manager/{version,volumes/**,storages/**}`), shared
    // with the same Send+'static handler by the same means and for the same
    // reason: the manager is task-local and not `Send`, so the handler cannot read
    // it directly. Seeded here rather than left empty because the VOLUMES are
    // already registered at this point and are reportable before any storage
    // exists — an empty seed would make a GET taken before the first `storage-add`
    // say the host has no volumes, which is a different claim from "no storages".
    // Refreshed at exactly the site `storage_started` is, so the sub-tree and the
    // Started bit can never disagree about which moment they describe.
    let storage_leaves = Arc::new(std::sync::Mutex::new(manager.admin_status_leaves()));
    // The intent stash the config-write handler fills, drained + applied in the
    // dispatch closure. A std `Mutex` (Send + Sync), NOT the wz `sync::Mutex` aliased
    // at the top of this module — the buffer crosses the Send+'static handler boundary.
    let pending: Arc<std::sync::Mutex<Vec<AdminConfigWrite>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    log::info!(
        "wz-ap-demo storage-host: listening on {local}; config WRITE at {write_key} \
         (storage-add/-del live-spawn a RuntimeStorageManager storage; a plugins GET \
         reports storage_manager Started when one is live)"
    );
    // The dedicated readiness barrier the witness scrapes for the admin root key —
    // emitted AFTER bind + all keys are computed, so a client cannot race the host.
    log::info!("wz-ap-demo storage-host: adminspace config GET at {config_key}");

    // The accept loop serves until the process is killed (the witness SIGKILLs the
    // host via ChildGuard) or a graceful-shutdown signal arrives (Ctrl-C / SIGTERM),
    // handled via the same `race_against_shutdown` SSOT the one-shot demo uses.
    //
    // R2844 — ONE registry across every client session this host serves, in
    // turn, as upstream keeps one per runtime: a session is a transport that
    // opens when it is Established and closes when its drive ends, and its
    // counts outlive it in the registry's totals. Numbered in accept order.
    let node_stats =
        wz::runtime_tokio::node_stats::NodeStats::for_node(&zid_hex, params.whatami, &version);
    // `stats/filters`, for every client session this host serves.
    if let Some(stats) = &node_stats {
        stats.set_key_filters(tuning.stats_filters.clone());
    }
    let mut next_transport: u64 = 0;
    loop {
        let dialed = match race_against_shutdown(
            accept_bound_on(&mut listener),
            "storage-host accept",
        )
        .await
        {
            Some(Ok(d)) => d,
            Some(Err(e)) => {
                log::warn!("wz-ap-demo storage-host: accept failed: {e}; re-accepting");
                continue;
            }
            None => break, // graceful shutdown while idle
        };
        // R311y506 — FULLY QUALIFIED, not imported. This run mode is the only
        // caller of the bare accept helper and it compiles only under
        // `adminspace-config-hotreload`, so an unconditional `use` would be an
        // unused import (denied) in every other build. The name was never
        // imported at all, which is why `--features
        // routing-peer,adminspace-write,adminspace-config-hotreload` (run-ci
        // Layer C1am, arm 2) has been failing to compile on main.
        let opened = match wz::runtime_tokio::session_open::accept_and_open_session(
            dialed,
            params.clone(),
            session_clock,
            None,
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        {
            Ok(o) => o,
            Err(e) => {
                log::warn!("wz-ap-demo storage-host: session open failed: {e:?}; re-accepting");
                continue;
            }
        };
        log::info!("wz-ap-demo storage-host: client session Established");

        let actions = opened.actions.clone();
        let transport_key = next_transport;
        next_transport += 1;
        if let Some(stats) = &node_stats {
            stats.transport_opened(transport_key, &actions);
        }
        let session = TokioSession::new(
            actions.clone(),
            Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
                ApplicationLayerObserver::new(),
            )),
            Arc::new(session_clock),
        );
        // The storages this session will host declare their subscribers under
        // the node's aggregates, as the storage manager's do on upstream's
        // runtime session.
        session.set_declaration_aggregation(aggregation.clone());

        // ── admin GET queryable (Send+'static: captures storage_started + Strings) ──
        // Mirrors run_peer's --config-queryable handler (runner.rs answer path) but
        // swaps compiled_plugins -> compiled_plugins_dyn(storage_started) so
        // the plugins leg reports Started iff a storage is live.
        let get_started = storage_started.clone();
        // R311y828 — the sub-tree snapshot, cloned per declare like the flag above.
        let get_leaves = storage_leaves.clone();
        // R2645 — no `get_zid`: the ctx this host used to build by hand is now the
        // library's, and it derives the zid from the session's own params.
        // Cloned per-declare: the closure is `Send + 'static`,
        // so it owns a handle rather than borrowing. R2820 — a handle to the
        // LIVE records, re-read per GET, since a config write changes them.
        let get_plugin_records = plugin_records.clone();
        let get_locators = locators.clone();
        // R311y812 — the shared LIVE config, not a rendered snapshot. `Arc` rather
        // than the peer/router-hat `Rc` for the reason this function's doc gives:
        // the callback is `Send + 'static`.
        let get_cfg = admin_cfg.clone();
        // R2645 — THIS HOST NO LONGER RE-IMPLEMENTS THE ANSWERER. It used to build
        // its own `declare_queryable` handler that assembled the ctx and called
        // `answer_admin_query` itself, duplicating what the library declare does —
        // and a re-implementation is exactly what the library's per-GET witness
        // (`declare_adminspace_live_permit_source_flips_the_gate_at_runtime`)
        // cannot cover, which is why `adminspace-read` carried a residual saying
        // the per-GET resolve had no witness HERE.
        //
        // The seam could not take this host before: it admitted ONE live input (the
        // permit) and froze the config, the registry and the stats. Now it takes the
        // whole live set, so everything this handler re-read per GET is re-read per
        // GET by the library, in ONE source call so the reply cannot pair a permit
        // from one instant with a config from another.
        //
        // ⚠ The key is unchanged: the seam derives `admin_queryable_key(zid, whatami)`,
        // which is the same function that built `queryable_key` above.
        let get_version_arg = version.clone();
        let get_stats = node_stats.clone();
        let _admin_queryable: Option<Queryable> = match session.declare_adminspace_with_live_inputs(
            get_version_arg,
            get_locators.clone(),
            move || {
                // The DYNAMIC registry: storage_manager is Started when a storage is
                // live (!manager.is_empty(), reflected into storage_started), Loaded
                // otherwise. This is what binds the witness to REAL add_storage.
                let mut plugins = compiled_plugins_dyn(get_started.load(Relaxed));
                // R311y828 — and the subsystem's OWN admin sub-tree, which is what
                // makes `storage_manager` introspectable rather than merely listed.
                // Matched by id rather than by index: the registry gains entries
                // (the `rest` extension point, the dlopen'd records below), and a
                // positional write would then attach a storage manager's volumes to
                // whatever happened to sort first.
                if let Some(sm) = plugins.iter_mut().find(|p| p.id == "storage_manager") {
                    sm.status_leaves = get_leaves
                        .lock()
                        .expect("storage admin leaves poisoned")
                        .clone();
                }
                // R311y492 — the dlopen'd plugins join the SAME slice as the
                // statically composed subsystems, which is the whole point: one
                // admin surface, and the only difference visible on the wire is
                // the `path` field (a real `.so` vs `"__static_lib__"`).
                plugins.extend(
                    get_plugin_records
                        .lock()
                        .expect("plugin admin records poisoned")
                        .iter()
                        .cloned(),
                );
                wz::runtime_tokio::adminspace::AdminLiveInputs {
                    // R311y812 — resolved PER GET off the shared config through the
                    // library `admin_read_permit` cfg site, which the declare now
                    // applies for us.
                    //
                    // ⚠ R2645 measured what this does and does NOT buy, and the
                    // second half of that is no longer true: freezing this —
                    // capturing the same value once at declare time — leaves all
                    // three E6i tests GREEN, reproducing R2374's control, so for
                    // two rounds the liveness was real but UNWITNESSED. Every pico
                    // `z_get` arrives on its own connection, so no lane could tell
                    // a per-GET read from a per-connection one.
                    //
                    // ✅ R2745 (open-debt item 665) built the lane that can.
                    // `wz-e2e-admin-probe` holds ONE session and runs GET -> PUT
                    // -> GET on it, so the revoke lands between two requests on
                    // the SAME connection; Layer E6j drives it. MEASURED both
                    // ways in that round: freezing this line reds E6j at
                    // `replies=4` where it wants 0, and leaves E6i at 3 passed.
                    // ⛔ So E6i is NOT the control for this line — it never was,
                    // and that is what the two rounds above discovered.
                    permissions: admin_permissions_of(&get_cfg),
                    plugins,
                    // The `config` leg is rendered from the SAME live instance per
                    // GET, so the two things this reply reports about the config
                    // cannot come from different moments.
                    config_json: admin_config_json_of(&get_cfg),
                    // §5.23 `adminspace-core` — the config's `metadata`, off the
                    // same live instance per GET.
                    metadata_json: admin_metadata_json_of(&get_cfg),
                    // R2844 — the host's registry across every client session it
                    // has served. This was `None` since R311y810 on the premise that
                    // this node holds N faces; re-measured, it holds ONE session at
                    // a time, in sequence, and the one-session registry would drop
                    // every earlier session's counts, which upstream keeps in its
                    // totals. The seam still takes this from the caller.
                    stats: get_stats
                        .as_ref()
                        .map(wz::runtime_tokio::node_stats::NodeStats::snapshot),
                }
            },
        ) {
            Ok(q) => Some(q),
            Err(e) => {
                log::warn!("wz-ap-demo storage-host: admin queryable declare rejected: {e:?}");
                None
            }
        };

        // ── config-WRITE subscriber (Send+'static: captures pending + Strings) ──
        // Mirrors run_peer's --config-writable handler (runner.rs write path).
        //
        // R2374 — the permit is RESOLVED PER PUT off the same live config the GET
        // gate reads, through the library `admin_write_permit` cfg site. It was a
        // hardcoded `true`, which made this the one shipping run-mode that granted
        // config-writes to anyone; upstream takes the config lock INSIDE
        // `send_push` for exactly this reason (`adminspace.rs:394-396`), so a
        // permit captured at setup could not answer a permission changed since.
        //
        // wire -> intent for the STORAGE intents: the apply (add_storage /
        // remove_storage) happens in the dispatch closure, which owns &mut manager.
        // `AdminReadPermit` is the exception and it is applied HERE, because what
        // it needs is this `Arc<Mutex<WzConfig>>` and nothing else -- routing it
        // through the queue would delay a permission change until the next
        // iteration event, and a permission that takes effect later than it was
        // granted is the frozen permit again, one seam over.
        //
        // R2860 — THE HANDLER IS THE LIBRARY'S NOW. This host used to hold its
        // own copy of upstream's `send_push` (the permit read, the decode, the
        // `admin-read` / `SetKey` / `RemoveKey` writes into `admin_cfg`, and the
        // log line for every refusal), which is exactly the handler
        // `Session::declare_adminspace` now declares for itself. The library's
        // `declare_adminspace_config_writer` applies all of that to the SAME
        // `admin_cfg` the GET reads; what reaches this closure is only what the
        // library cannot apply — the storage intents, and a `plugins/...` key,
        // whose validator is the task-local storage manager the dispatch
        // closure owns.
        let sub_pending = pending.clone();
        let _config_write_sub: Option<Subscriber> =
            match session.declare_adminspace_config_writer(admin_cfg.clone(), move |intent| {
                log::info!("wz-ap-demo storage-host: config-write intent stashed: {intent:?}");
                sub_pending
                    .lock()
                    .expect("storage-host pending mutex poisoned")
                    .push(intent);
            }) {
                Ok(s) => Some(s),
                Err(e) => {
                    log::warn!(
                        "wz-ap-demo storage-host: config-write subscriber declare rejected: {e}"
                    );
                    None
                }
            };

        // ── R311y496: rebind every hosted storage onto THIS client's session ──
        // A storage's stored data belongs to the storage; its capture subscriber
        // and answering queryable belong to a session. This host serves one
        // client session at a time, so without re-establishing that binding
        // every client after the one that created a storage reaches a storage
        // that is hosted but neither captures nor answers — which is what a real
        // zenoh-pico measured before this call existed. Failure is logged and
        // the session is still served: the admin surface remains reachable, which
        // is how an operator would diagnose it.
        if let Err(e) = manager.rebind_all(&session, node_zid) {
            log::warn!(
                "wz-ap-demo storage-host: could not rebind hosted storages onto this \
                 client session: {e} — the admin plane is still served, but storage \
                 reads on this session will not be answered"
            );
        }

        // ── R2788: the config file's `plugins` section, on the FIRST session ──
        // Through the same write gate a wire write takes, as a write of the whole
        // section: the storage manager is not running yet, so its validator has
        // nothing to check, the section is stored, and the notification starts
        // the plugin. The two admin views are refreshed here rather than left to
        // the dispatch closure, which would refresh them only AFTER the first
        // event's handlers had already answered from the stale ones.
        #[cfg(feature = "zenoh-config")]
        if let Some(section) = startup_plugins.take() {
            apply_storage_plugin_write(
                &admin_cfg,
                &mut manager,
                &mut library_plane,
                &plugin_records,
                &session,
                node_zid,
                "plugins",
                Some(&section),
                "from --plugins",
            );
            storage_started.store(!manager.is_empty(), Relaxed);
            *storage_leaves
                .lock()
                .expect("storage admin leaves poisoned") = manager.admin_status_leaves();
        }

        // ── the per-iteration dispatch closure ──
        // Fires the session's handlers, THEN drains + applies the stashed storage
        // intents. add_storage / remove_storage run AFTER
        // `dispatch_iteration_event_with` RETURNS (observer lock released), NOT inside
        // its under_lock closure — the latter forbids observer re-entry (add_storage's
        // declare_subscriber/-queryable re-lock the observer, a deadlock). The closure
        // captures &mut manager (non-Send is OK: drive_session_until_terminal's dispatch
        // bound is bare `FnMut`, no Send), the per-client session clone, the Arcs, and
        // node_zid.
        let session_for_dispatch = session.clone();
        let dispatch_pending = pending.clone();
        let dispatch_started = storage_started.clone();
        // R311y828 — the sub-tree snapshot, refreshed next to the flag below.
        // Cloned per iteration like every other capture here rather than
        // borrowed, so the closure's captures stay uniform.
        let dispatch_leaves = storage_leaves.clone();
        let dispatch_zid = node_zid;
        // The operator-chosen host volume every AddStorage is mapped onto (Copy).
        let dispatch_volume_id = hosted_volume_id;
        // R2787 — the live config, for the `plugins/...` writes the subscriber
        // stashes: they are applied HERE, with the manager as their sink.
        #[cfg(feature = "zenoh-config")]
        let dispatch_cfg = admin_cfg.clone();
        let mut dispatch = |event: IterationEvent<'_, '_>| {
            // Fires the admin GET queryable + config-write subscriber; the config-write
            // handler stashes any AddStorage/RemoveStorage intent into `pending`. This
            // call also flushes staged replies + drains the deferred ResponseFinal
            // fires (session/mod.rs), so the querier's terminating Final is sent.
            session_for_dispatch.dispatch_iteration_event_with(event, |_obs| {});
            // Drain the stashed intents and apply them to the hoisted manager. Copied
            // out first so the pending lock is released before the (potentially
            // re-entrant-to-the-observer) add_storage runs.
            let drained: Vec<AdminConfigWrite> = {
                let mut guard = dispatch_pending
                    .lock()
                    .expect("storage-host pending mutex poisoned");
                guard.drain(..).collect()
            };
            for intent in &drained {
                match intent {
                    AdminConfigWrite::AddStorage {
                        name,
                        volume_id: named_volume,
                        ..
                    } => {
                        match intent.to_storage_config() {
                            Some(mut cfg) => {
                                // R311y497 — the host's volume choice applies ONLY
                                // when the client named none. Before this, the
                                // override was unconditional because the wire could
                                // not carry a volume, which made every registered
                                // volume beyond the host's own flag unreachable.
                                // A client that NAMES a volume gets that volume, or
                                // a VolumeNotFound it can see — not a silent
                                // substitution, which is the shape that would make
                                // a durable-looking storage volatile.
                                if named_volume.is_none() {
                                    cfg.volume_id = dispatch_volume_id.to_string();
                                    // R2802 — upstream's fs volume REQUIRES a
                                    // per-storage `dir`. A storage this host maps
                                    // onto its own volume named no volume at all,
                                    // so the host names the directory too: the
                                    // storage's own name, which is the layout
                                    // `--storage-host-dir` has always produced
                                    // (`<dir>/<name>`).
                                    if cfg.volume_id == "fs" && cfg.volume_cfg.is_empty() {
                                        cfg.volume_cfg.push((
                                            String::from("dir"),
                                            wz::runtime_tokio::json5::Json5Value::String(
                                                name.clone(),
                                            ),
                                        ));
                                    }
                                }
                                // R311y503 — the HOST's garbage-collection
                                // policy, applied to every storage it spawns.
                                // Host-side by design (see `StorageGcArgs`):
                                // the wire intent carries a name and a
                                // keyexpr, never a retention policy. Absent
                                // flags leave `GarbageCollectionConfig`'s
                                // zenoh defaults untouched.
                                if let Some(ms) = storage_gc.period_ms {
                                    cfg.garbage_collection.period =
                                        core::time::Duration::from_millis(ms);
                                }
                                if let Some(ms) = storage_gc.lifespan_ms {
                                    cfg.garbage_collection.lifespan =
                                        core::time::Duration::from_millis(ms);
                                }
                                match manager.add_storage(&session_for_dispatch, &cfg, dispatch_zid)
                                {
                                    // The volume goes at the END, and that position
                                    // is load-bearing rather than cosmetic. TWO
                                    // integration tests pin this line THROUGH its
                                    // `— storage_manager Started` tail
                                    // (apfull_adminspace_pico_interop.rs,
                                    // wz_storage_host_config_hotreload_pico.rs), so
                                    // inserting the volume mid-line breaks them —
                                    // which it did, and both lanes (E12, E6h) caught
                                    // it. Appending leaves every existing barrier a
                                    // prefix of the new line, so a witness can assert
                                    // WHICH volume a storage landed on without any
                                    // consumer being edited.
                                    // R2743 — the BINDING STATE is appended, because
                                    // `Ok` no longer implies the storage answers.
                                    // A declare the transport could not carry now
                                    // leaves the storage hosted-but-unbound rather
                                    // than losing the write, and `rebind_all`
                                    // attaches it on the next accepted session — so
                                    // a log saying only "spawned live storage" would
                                    // overclaim for exactly the case this round
                                    // added. Appended, per the note above: every
                                    // existing barrier stays a prefix of this line.
                                    Ok(()) => {
                                        let bound = manager
                                            .storage(name)
                                            .map(|s| s.is_bound())
                                            .unwrap_or(false);
                                        log::info!(
                                    "wz-ap-demo storage-host: spawned live storage '{name}' \
                                     — storage_manager Started (volume '{}'){}",
                                    cfg.volume_id,
                                    if bound {
                                        ""
                                    } else {
                                        " [UNBOUND: the client's transport was already \
                                          gone; rebind_all attaches it on the next \
                                          accepted session]"
                                    }
                                )
                                    }
                                    Err(e) => log::warn!(
                                        "wz-ap-demo storage-host: add_storage '{name}' failed: {e}"
                                    ),
                                }
                            }
                            None => log::warn!(
                                "wz-ap-demo storage-host: AddStorage intent produced no \
                             StorageConfig; ignored"
                            ),
                        }
                    }
                    AdminConfigWrite::RemoveStorage(name) => {
                        if manager.remove_storage(name) {
                            log::info!(
                                "wz-ap-demo storage-host: despawned '{name}' — storage_manager {}",
                                if manager.is_empty() {
                                    "Loaded"
                                } else {
                                    "Started"
                                }
                            );
                        } else {
                            log::warn!(
                                "wz-ap-demo storage-host: remove_storage '{name}' — \
                                 no such storage"
                            );
                        }
                    }
                    // R2696 — the VOLUME half. `build_volume` resolves the
                    // backend this build carries; an unknown one is refused BY
                    // NAME, never registered as something else.
                    AdminConfigWrite::AddVolume {
                        volume_id,
                        backend,
                        volume_cfg,
                    } => {
                        // Upstream's own default: a volume that names no
                        // backend is backed by the backend of its own name
                        // (`plugins/zenoh-backend-traits/src/config.rs` @
                        // `pub fn backend(&self) -> &str {`).
                        let backend_name = backend.as_deref().unwrap_or(volume_id.as_str());
                        match wz::runtime_tokio::storage_manager_service::build_volume(
                            backend_name,
                            volume_cfg,
                        ) {
                            Ok(volume) => {
                                manager.register_volume(volume_id.clone(), volume);
                                log::info!(
                                    "wz-ap-demo storage-host: registered storage volume \
                                         '{volume_id}' (backend '{backend_name}'); a client \
                                         mounts on it with \
                                         `storage-add <name>@{volume_id}:<keyexpr>`"
                                );
                            }
                            Err(e) => log::warn!(
                                "wz-ap-demo storage-host: volume-add '{volume_id}' \
                                     refused: {e}"
                            ),
                        }
                    }
                    // The cascade is upstream's `kill_volume`, and the log
                    // names every storage it took with it: this is the one
                    // intent whose effect reaches storages the caller did not
                    // name, so an operator reading the log must not have to
                    // infer which ones went.
                    AdminConfigWrite::RemoveVolume(volume_id) => {
                        match manager.remove_volume(volume_id) {
                            Some(hosted) if hosted.is_empty() => log::info!(
                                "wz-ap-demo storage-host: unregistered storage volume \
                                     '{volume_id}' (no storage was hosted on it)"
                            ),
                            Some(hosted) => log::info!(
                                "wz-ap-demo storage-host: unregistered storage volume \
                                     '{volume_id}', despawning {} — storage_manager {}",
                                hosted.join(", "),
                                if manager.is_empty() {
                                    "Loaded"
                                } else {
                                    "Started"
                                }
                            ),
                            None => log::warn!(
                                "wz-ap-demo storage-host: volume-del '{volume_id}' — \
                                     no such volume"
                            ),
                        }
                    }
                    // Not a storage intent; this run-mode hosts no interceptor chain.
                    AdminConfigWrite::AclDeny(_) => log::warn!(
                        "wz-ap-demo storage-host: acl-deny config-write ignored \
                         (this mode hosts no interceptor chain)"
                    ),
                    // R2374 — never queued: the subscriber applies it where it
                    // stands, because a permission that waited for the next
                    // iteration event would take effect later than it was
                    // granted. The arm exists so the match stays exhaustive and
                    // so an intent that DID arrive here is reported rather than
                    // dropped, which is what a `_` would have done.
                    AdminConfigWrite::AdminReadPermit(read) => log::warn!(
                        "wz-ap-demo storage-host: admin-read {read} reached the \
                         dispatch queue; it is applied in the subscriber and \
                         should never be stashed"
                    ),
                    // R2644 — the generic config-key write. Never queued, for the
                    // same reason `AdminReadPermit` is not: the subscriber applies
                    // it where it stands against the live config, so a copy that
                    // waited for the next iteration would take effect later than
                    // it was granted. The arm exists so the match stays exhaustive
                    // and so an intent that DID arrive here is reported.
                    // R2646 — the delete twin, never queued for the same reason.
                    //
                    // R2787 — EXCEPT the `plugins/...` keys, which the subscriber
                    // stashes ON PURPOSE: their validator is the storage manager,
                    // and this is the one place that holds it. Applied through
                    // the config's own write gate with the manager as the sink, so
                    // the merge, the validator and the notification are the
                    // config's rather than a second copy of them here.
                    #[cfg(feature = "zenoh-config")]
                    AdminConfigWrite::SetKey { key, value }
                        if wz::runtime_tokio::config::is_plugins_key(key) =>
                    {
                        apply_storage_plugin_write(
                            &dispatch_cfg,
                            &mut manager,
                            &mut library_plane,
                            &plugin_records,
                            &session_for_dispatch,
                            dispatch_zid,
                            key,
                            Some(value.as_str()),
                            "over the wire",
                        )
                    }
                    #[cfg(feature = "zenoh-config")]
                    AdminConfigWrite::RemoveKey { key }
                        if wz::runtime_tokio::config::is_plugins_key(key) =>
                    {
                        apply_storage_plugin_write(
                            &dispatch_cfg,
                            &mut manager,
                            &mut library_plane,
                            &plugin_records,
                            &session_for_dispatch,
                            dispatch_zid,
                            key,
                            None,
                            "over the wire",
                        )
                    }
                    AdminConfigWrite::RemoveKey { key } => log::warn!(
                        "wz-ap-demo storage-host: config key {key} delete reached \
                         the dispatch queue; it is applied in the subscriber and \
                         should never be stashed"
                    ),
                    AdminConfigWrite::SetKey { key, .. } => log::warn!(
                        "wz-ap-demo storage-host: config key {key} reached the \
                         dispatch queue; it is applied in the subscriber and \
                         should never be stashed"
                    ),
                    // R2393 — the router-hat's connect-list intent. This host runs
                    // no face loop and holds no reconcile sender, so there is
                    // nothing here to apply it to. Reported rather than dropped,
                    // for the reason the arm above gives: a `_` would have hidden
                    // it, and the compiler forcing this decision when the variant
                    // was added is what the exhaustive match is for.
                    AdminConfigWrite::ConnectAdd(eps) => log::warn!(
                        "wz-ap-demo storage-host: connect-add ({} endpoint(s)) \
                         ignored; this mode hosts no face loop to reconcile",
                        eps.len()
                    ),
                }
            }
            // Reflect the LIVE storage state the GET handler reads. Binding to
            // !manager.is_empty() ties the witness to REAL add_storage / remove_storage
            // — never a bare bool flip that would report Started without a live storage
            // (an OVER-CLAIM this design forbids).
            dispatch_started.store(!manager.is_empty(), Relaxed);
            // R311y828 — and the sub-tree, re-rendered from the SAME manager in
            // the same statement group, so an admin GET can never see a
            // storage_manager reported Started whose `storages/**` is still the
            // pre-add snapshot (or the reverse after a `storage-del`).
            *dispatch_leaves
                .lock()
                .expect("storage admin leaves poisoned") = manager.admin_status_leaves();
        };

        // Drive this client session to terminal (it ends when the pico one-shot
        // disconnects). The engine + inbound half live in this stack frame (not inside
        // the future), so the shutdown select!-drop stays cancel-safe (run_demo's
        // OneShot-arm shape). `None` max_iters = run until the client terminates.
        // R2455 — dismantling an `OpenedSession` goes through `into_parts`.
        let OpenedSessionParts {
            mut engine,
            inbound,
            writer_handle,
            ..
        } = opened.into_parts();
        let mut driver = inbound;
        let session_timeouts = SessionTimeouts::spec_defaults();
        let outcome = race_against_shutdown(
            drive_session_until_terminal(
                &mut driver,
                &actions,
                &mut engine,
                None,
                &session_clock,
                &session_timeouts,
                &mut dispatch,
            ),
            "storage-host drive",
        )
        .await;

        // Stop this client's writer task before re-accepting. It would NOT exit on
        // its own: a hosted StorageService holds an `Arc` clone of the actions of
        // whichever session it is currently bound to (a live channel sender), so the
        // writer's channel never closes — abort it explicitly to avoid one lingering
        // task per client. R311y496 makes this MORE load-bearing rather than less:
        // before the rebinding, only a storage created on this session held those
        // actions; now every hosted storage does, until the next accepted client
        // rebinds them off it.
        writer_handle.abort();
        if let Some(stats) = &node_stats {
            stats.transport_closed(transport_key);
        }
        match outcome {
            Some(o) => log::info!("wz-ap-demo storage-host: client session ended: {o:?}"),
            None => {
                log::info!("wz-ap-demo storage-host: graceful shutdown");
                break;
            }
        }
        // `dispatch` (and its &mut manager borrow), `session`, `actions`, and the RAII
        // `_admin_queryable` / `_config_write_sub` handles drop here at scope end. The
        // HOISTED manager (and any storage it holds) survives — the NAMED zombie bound.
    }
    Ok(())
}

/// R2820 — the library plugin plane of a build without dynamic loading: it
/// runs nothing and reports nothing, so the storage host needs no second shape.
///
/// Gated like the storage host, its only user.
#[cfg(all(
    feature = "adminspace-config-hotreload",
    not(all(unix, feature = "plugin-dynamic-loading"))
))]
struct NoLibraryPlane;

#[cfg(all(
    feature = "adminspace-config-hotreload",
    not(all(unix, feature = "plugin-dynamic-loading"))
))]
impl NoLibraryPlane {
    fn admin_records(&self) -> Vec<wz::runtime_tokio::adminspace::AdminPlugin> {
        Vec::new()
    }
}

// Gated like `apply_storage_plugin_write`, its only user.
#[cfg(all(
    feature = "adminspace-config-hotreload",
    feature = "zenoh-config",
    all(unix, feature = "plugin-dynamic-loading")
))]
type LibraryPlane = wz::runtime_tokio::plugin_plane::DynamicPluginPlane;
#[cfg(all(
    feature = "adminspace-config-hotreload",
    feature = "zenoh-config",
    not(all(unix, feature = "plugin-dynamic-loading"))
))]
type LibraryPlane = NoLibraryPlane;

/// R2787 (§5.23 `adminspace-config-hotreload`) — one `plugins/...` config write
/// on the storage host, applied through the live config's own write gate with
/// the storage manager as the running plugin.
///
/// R2820 — and with the LIBRARY plugin plane beside it: the write's validator
/// and notification reach both, and `records` is refreshed from the plane after
/// it, so the admin plane reports the state the write left.
///
/// What the log says is load-bearing: a start's failed steps and a document a
/// start could not read refuse NOTHING (upstream logs them and runs on), so they
/// are logged as the plugin's reports; a refused write is logged as refused and
/// changed nothing; a landed write names the plugin's state after it, which is
/// what the wire witness waits on. A library plugin's report is an error when
/// the plugin is `__required__` — upstream's plane panics there.
#[cfg(all(feature = "adminspace-config-hotreload", feature = "zenoh-config"))]
#[allow(clippy::too_many_arguments)]
fn apply_storage_plugin_write(
    cfg: &std::sync::Mutex<wz::runtime_tokio::config::WzConfig>,
    manager: &mut wz::runtime_tokio::storage_manager_service::RuntimeStorageManager<
        wz::runtime_tokio::runtime_impl::TokioRuntime,
        TokioTime,
    >,
    library_plane: &mut LibraryPlane,
    records: &std::sync::Mutex<Vec<wz::runtime_tokio::adminspace::AdminPlugin>>,
    session: &TokioSession,
    local_zid: wz::runtime_tokio::session_glue::SessionZid,
    key: &str,
    value: Option<&str>,
    origin: &str,
) {
    use wz::runtime_tokio::config::ConfigSinks;
    use wz::runtime_tokio::storage_manager_service::StorageManagerSink;

    let (outcome, reports) = {
        let sink = StorageManagerSink::new(manager, session, local_zid);
        #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
        let library = wz::runtime_tokio::plugin_plane::DynamicPluginSink::new(library_plane);
        #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
        let both: [&dyn wz::runtime_tokio::plugins_config::PluginsSink; 2] = [&sink, &library];
        #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
        let chained = wz::runtime_tokio::plugin_plane::PluginsSinks(&both);
        #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
        let plugins_sink: &dyn wz::runtime_tokio::plugins_config::PluginsSink = &chained;
        #[cfg(not(all(unix, feature = "plugin-dynamic-loading")))]
        let plugins_sink: &dyn wz::runtime_tokio::plugins_config::PluginsSink = &sink;
        let outcome = match cfg.lock() {
            Ok(mut c) => {
                let sinks = ConfigSinks::none().with_plugins(plugins_sink);
                match value {
                    Some(value) => c.set_by_key_with(key, value, &sinks),
                    None => c.remove_by_key_with(key, &sinks),
                }
            }
            Err(_) => {
                log::warn!(
                    "wz-ap-demo storage-host: config key {key} ignored; the config lock is \
                     poisoned"
                );
                return;
            }
        };
        #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
        for report in library.take_reports() {
            if report.required {
                log::error!(
                    "wz-ap-demo storage-host: REQUIRED plugin {}: {}",
                    report.plugin,
                    report.message
                );
            } else {
                log::warn!(
                    "wz-ap-demo storage-host: plugin {}: {}",
                    report.plugin,
                    report.message
                );
            }
        }
        (outcome, sink.take_reports())
    };
    *records.lock().expect("plugin admin records poisoned") = library_plane.admin_records();
    for report in reports {
        log::warn!("wz-ap-demo storage-host: storage_manager: {report}");
    }
    // R2820 — upstream's `Running plugins: {..}` line, after every landed
    // write: the library plugins the section has this node running.
    #[cfg(all(unix, feature = "plugin-dynamic-loading"))]
    if outcome.is_ok() {
        log::info!(
            "wz-ap-demo storage-host: Running plugins: {:?}",
            library_plane.running().collect::<Vec<_>>()
        );
    }
    match outcome {
        Ok(()) => log::info!(
            "wz-ap-demo storage-host: plugins config key {key} {} {origin} — \
             storage_manager plugin {}",
            if value.is_some() {
                "written"
            } else {
                "deleted"
            },
            if manager.plugin_running() {
                "running"
            } else {
                "not running"
            }
        ),
        Err(err) => log::warn!(
            "wz-ap-demo storage-host: plugins config key {key} refused, nothing changed: \
             {err:?}"
        ),
    }
}

/// R2088 — the refusal inside [`initiator_offer`] itself, which nothing reached.
///
/// R2087 wired `--qos` and put the qos x lowlatency rule in TWO places: `main`'s
/// argv parse (so nothing is dialled) and this function (so the library-facing
/// seam cannot be bypassed). Its binary witness proves the FIRST. It cannot
/// prove the second, and that was measured rather than suspected: replacing
/// `exclusive_modes(..)?` here with a discarded call left
/// `exclusive_transport_modes_binary` green and the whole crate suite green,
/// because `main` refuses before this function is ever called with the pair.
///
/// So this branch is unreachable from argv BY DESIGN, and unreachable is exactly
/// the state open-debt item 479 is about: code that can answer a question while
/// nothing asks it. The idiom this follows is `SessionActions::apply_offer`,
/// which asserts its own unreachable exclusivity guard rather than dropping it —
/// the guard is there for a caller that assembles a `Role` without going through
/// the parse, and a guard with no test is a guard that will be deleted by
/// someone who cannot tell it from dead code.
///
/// A unit test is the RIGHT instrument here and not a repeat of 496's mistake:
/// 496 was a shipping seam witnessed only by units, and its fix was to add the
/// binary. Here the shipping seam already HAS its binary witness; what has no
/// route from argv is this branch, so a unit test is the only thing that can
/// reach it at all.
/// R2158 (open-debt item 230) — the CONTROL PAIR for the client reconnect
/// supervisor's schedule, in both directions.
///
/// Item 230's claim was that this supervisor has no config input at all, and
/// that giving it one would be a divergence between the two upstreams wz
/// replaces. The first half was true until this round; the second is refuted
/// here as CODE rather than in prose, because a sentence is not a gate (open
/// debt item 530):
///
///   * `the_pico_constant_is_a_point_in_zenohs_parameter_space` — pico's literal
///     1s re-arm and zenoh's three-field `ConnectionRetryConf` are not two
///     schedules, so honouring the key costs no parity;
///   * `a_configured_schedule_reaches_the_supervisor_unswapped` — the ①
///     direction: the file's three numbers are the three the supervisor walks,
///     in the right slots. Removing the wiring at the call site removes this
///     function's only caller, and the binary leg
///     (`tests/reconnect_retry_schedule_binary.rs`) is what watches THAT.
///   * `an_absent_schedule_leaves_pico_s_constant_in_place` — the ② direction,
///     and the one that a "fix" would break first: resolving `None` to zenoh's
///     `ZENOH_DEFAULT` would give a pico-parity atom a growing wait it has never
///     had, and every other test here would stay green.
#[cfg(test)]
mod client_reconnect_schedule_tests {
    use super::{client_reconnect_policy, describe_reconnect_schedule, ReconnectPolicy};
    use wz::runtime_tokio::retry_period::RetryPolicy;

    /// The refutation of item 230's verdict, as an equality rather than an
    /// argument: `RetryPolicy::constant(1000)` — the transcription of pico's
    /// `_z_fut_fn_result_wake_up_after(1000)` — IS a `ConnectionRetryConf`
    /// value, so zenoh's surface can express pico's behaviour exactly and
    /// honouring `connect/retry` trades nothing away.
    ///
    /// Asserted through `client_reconnect_policy(None)` and not against the
    /// constant alone, so the claim is about the DEFAULT this node runs and not
    /// merely about a constructor nobody calls.
    #[test]
    fn the_pico_constant_is_a_point_in_zenohs_parameter_space() {
        let pico = RetryPolicy::constant(1000);
        let unconfigured = client_reconnect_policy(None);
        assert_eq!(unconfigured.retry_delay_ms, pico.period_init_ms);
        assert_eq!(unconfigured.period_max_ms, pico.period_max_ms);
        assert_eq!(
            unconfigured.period_increase_factor,
            pico.period_increase_factor
        );
        assert!(
            !pico.grows(),
            "pico's shape is the FLAT point of that space, and a growing one \
             would not be parity"
        );
    }

    /// ① — a document that names the schedule gets it, field for field.
    ///
    /// The three numbers are deliberately unlike each other and unlike both
    /// defaults: with `init == max` or a factor of 2 against a power-of-two
    /// ceiling, a swapped pair still produces a plausible sequence. The SEQUENCE
    /// is asserted rather than the fields alone, because what the supervisor
    /// does with the policy is the claim — `250 -> 375 -> 562 -> 843` is
    /// reachable from no other assignment of these three.
    #[test]
    fn a_configured_schedule_reaches_the_supervisor_unswapped() {
        let policy = client_reconnect_policy(Some(RetryPolicy {
            period_init_ms: 250,
            period_max_ms: 9000,
            period_increase_factor: 1.5,
        }));
        assert_eq!(policy.retry_delay_ms, 250);
        assert_eq!(policy.period_max_ms, 9000);
        assert_eq!(policy.period_increase_factor, 1.5);
        assert_eq!(
            policy.max_attempts,
            ReconnectPolicy::default().max_attempts,
            "the attempt cap is pico's and this key does not carry one"
        );
        let mut period = policy.period();
        assert_eq!(
            (0..4).map(|_| period.next_ms()).collect::<Vec<_>>(),
            vec![250, 375, 562, 843],
        );
    }

    /// ② — a document that omits the section changes nothing, and what "nothing"
    /// means here is pico's constant and not zenoh's growth.
    ///
    /// The flat sequence is the assertion, not the field values: zenoh's default
    /// `1000 / 4000 / 2.0` shares its FIRST wait with pico's, so a test that
    /// looked only at `retry_delay_ms` would pass against exactly the mistake
    /// this pins.
    #[test]
    fn an_absent_schedule_leaves_pico_s_constant_in_place() {
        let policy = client_reconnect_policy(None);
        assert_eq!(policy.retry_delay_ms, 1000);
        let mut period = policy.period();
        assert_eq!(
            (0..5).map(|_| period.next_ms()).collect::<Vec<_>>(),
            vec![1000, 1000, 1000, 1000, 1000],
            "the client supervisor's parity target is pico's constant re-arm; \
             zenoh's default would read 1000, 2000, 4000, 4000, 4000"
        );
        assert_ne!(
            policy.period_increase_factor,
            RetryPolicy::ZENOH_DEFAULT.period_increase_factor,
            "the two upstreams' DEFAULTS differ even though their surface does \
             not, and this node replaces the pico one"
        );
    }

    /// The announced line reports the RESOLVED policy and names where it came
    /// from. Both halves matter to the binary leg that greps it: the numbers
    /// separate a configured run from a defaulted one only when they differ, and
    /// `source=` separates them even when an operator configures exactly the
    /// default.
    #[test]
    fn the_announced_line_names_the_numbers_and_their_source() {
        let configured = client_reconnect_policy(Some(RetryPolicy {
            period_init_ms: 250,
            period_max_ms: 9000,
            period_increase_factor: 1.5,
        }));
        assert_eq!(
            describe_reconnect_schedule(configured, true),
            "RECONNECT SCHEDULE init=250ms max=9000ms factor=1.5 source=connect/retry"
        );
        assert_eq!(
            describe_reconnect_schedule(client_reconnect_policy(None), false),
            "RECONNECT SCHEDULE init=1000ms max=0ms factor=1 source=pico-default"
        );
    }
}

#[cfg(test)]
mod exclusive_mode_seam_tests {
    use super::{exclusive_modes, initiator_offer};

    /// The seam refuses the pair on its own, and passes everything zenoh runs.
    ///
    /// The control arms are the harder half and share this test on purpose: a
    /// guard widened to `qos || lowlatency` would still refuse the pair, so a
    /// test that only asserted the refusal would call that correct.
    #[test]
    fn the_offer_seam_refuses_the_pair_and_nothing_else() {
        let refused = initiator_offer(true, true, false, false)
            .expect_err("qos + lowlatency has no representation in a SessionOffer");
        assert!(
            refused.contains("--qos") && refused.contains("--lowlatency"),
            "the refusal must name both flags so a caller knows which to drop: {refused}"
        );

        for (qos, lowlatency) in [(false, false), (true, false), (false, true)] {
            assert!(
                initiator_offer(qos, lowlatency, true, true).is_ok(),
                "qos={qos} lowlatency={lowlatency} is a configuration zenoh runs, \
                 and the offer seam refused it"
            );
        }
    }

    /// The predicate is FEATURE-INDEPENDENT, which is the half a build without
    /// the atoms would otherwise hide. `--qos` on a build without
    /// `transport-qos` is inert, so a rule compiled out alongside the atom would
    /// let a contradictory command line run; zenoh bails on the CONFIGURATION,
    /// not on what was compiled in.
    #[test]
    fn the_rule_does_not_depend_on_which_atoms_this_build_carries() {
        assert!(exclusive_modes(true, true).is_err());
        assert!(exclusive_modes(true, false).is_ok());
        assert!(exclusive_modes(false, true).is_ok());
        assert!(exclusive_modes(false, false).is_ok());
    }

    /// Under `transport-qos` the accepted offer actually carries the MODE, so
    /// this file's own claim ("qos maps to TransportMode::Qos") is checked where
    /// the atom exists. The wire leg proves the same thing end to end; this is
    /// the arm that reds in seconds instead of needing a spawned demo.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn qos_selects_the_qos_transport_mode() {
        use wz::runtime_tokio::session_open::TransportMode;
        let offer = initiator_offer(true, false, false, false).expect("qos alone is legal");
        assert_eq!(offer.mode, TransportMode::Qos);
        let plain = initiator_offer(false, false, false, false).expect("the zero offer is legal");
        assert_eq!(plain.mode, TransportMode::Universal);
    }
}

#[cfg(all(test, feature = "adminspace-config-hotreload"))]
mod storage_host_volume_tests {
    use super::storage_host_volume_id;

    #[test]
    fn dir_selects_fs_when_feature_on_else_mem() {
        // No dir -> always the volatile default.
        assert_eq!(storage_host_volume_id(None), "mem");
        // A dir -> durable "fs" iff the fs backend is compiled; otherwise the
        // flag is inert (the host warns) and storages stay volatile.
        #[cfg(feature = "storage-backend-filesystem")]
        assert_eq!(storage_host_volume_id(Some("/tmp/wz-store")), "fs");
        #[cfg(not(feature = "storage-backend-filesystem"))]
        assert_eq!(storage_host_volume_id(Some("/tmp/wz-store")), "mem");
    }
}

#[cfg(all(test, feature = "router-hat-router", feature = "transport-link-serial"))]
mod serial_caller_failfast_tests {
    use super::run_router_hat_until;

    /// R2886 — moved onto the router hat with `--router` itself; the retired
    /// star host carried the original, and the unixpipe twin it names now lives
    /// as `run_router_hat_without_zid_on_a_unixpipe_listen_serves`.
    ///
    /// ⛔ R2723 — the mesh router ADMITS a `--listen serial/...`, where it used to
    /// refuse one at bind.
    ///
    /// This is the shipped-seam half of the mesh-listen clause: the loop-level
    /// witness (`accept_loop_holds_a_face_off_a_serial_listener`) proves the loop
    /// holds the face, and this proves the CLI path a deployment actually uses no
    /// longer turns the listen away. Its sibling
    /// `run_router_accepts_a_unixpipe_listen_at_bind` is the same shape for the
    /// transport that flipped at R311y392, and this arm is deliberately written
    /// as its twin rather than as something new.
    ///
    /// THE DEVICE DELIBERATELY DOES NOT EXIST, and that is the discriminator
    /// rather than a shortcut: the claim under test is that the BIND is admitted,
    /// and a serial bind records the endpoint while opening NOTHING (the accept
    /// opens the device — the same property
    /// `serial_listen_binds_without_opening_the_device_and_addresses_by_tty`
    /// pins). Handing this test a real pty would make it depend on the accept
    /// succeeding, which is a different claim.
    ///
    /// ⚠ The accept that follows the bind therefore FAILS (`NotFound`), and that
    /// is expected and harmless: `Step::Accepted(Err)` emits an `AcceptError`
    /// event, sleeps `ACCEPT_ERROR_THROTTLE_MS` (100ms) and keeps going, so the
    /// injected immediately-ready shutdown still ends the loop and the call still
    /// returns `Ok(())`. An accept error is not a router failure; a REFUSED BIND
    /// is, which is exactly the difference this arm measures.
    ///
    /// RED reproduction: make the shared bind helper refuse a listener that is
    /// not `supports_mesh_multi_peer` -> `run_router_hat_until` returns an error
    /// -> this `expect` panics.
    #[tokio::test]
    async fn run_router_accepts_a_serial_listen_at_bind() {
        let listen = "serial//dev/wz-no-such-tty-r2723#baudrate=115200".to_string();
        run_router_hat_until(
            std::slice::from_ref(&listen),
            &[],
            None,
            None,
            &super::AcceptCertPaths::default(),
            &super::RouterHatOpts::default(),
            std::future::ready(()),
        )
        .await
        .expect("the mesh router admits a one-peer-at-a-time serial --listen (R2723)");
    }
}

/// R311y809 — the mesh `--connect` target resolution BOTH mesh hosts call.
///
/// These sit on `resolve_dial_targets` rather than on `run_peer_until` /
/// `run_router_hat_until` deliberately: those two take a `PeerOpts` /
/// `RouterHatOpts` whose fields are themselves `#[cfg]`-gated, so constructing
/// one in a test would bind the assertion to a feature combination and break on
/// every future field. The helper IS the whole of what the two sites do with a
/// target — each site is now one `?` line — so pinning it pins the wiring.
/// R2883 / R2885 (open-debt item 825) — a node's default identity, in every
/// run-mode.
#[cfg(test)]
mod node_zid_tests {
    use crate::args::resolve_node_zid;

    #[test]
    fn a_configured_zid_is_kept_verbatim() {
        let zid = vec![0x01, 0x02, 0x03, 0x04];
        assert_eq!(resolve_node_zid(Some(zid.clone())).unwrap(), zid);
    }

    /// Two nodes with no `id` configured get different zids, whatever they
    /// listen on: the property the port derivation lacked across hosts. Each
    /// draw is non-empty, at most 16 bytes, and canonical (no trailing zero).
    #[test]
    fn an_unconfigured_zid_is_random_and_canonical() {
        let draws: Vec<Vec<u8>> = (0..64).map(|_| resolve_node_zid(None).unwrap()).collect();
        for zid in &draws {
            assert!(!zid.is_empty() && zid.len() <= 16, "{zid:02x?}");
            assert_ne!(zid.last(), Some(&0), "canonical length: {zid:02x?}");
        }
        let distinct: std::collections::HashSet<&Vec<u8>> = draws.iter().collect();
        assert_eq!(
            distinct.len(),
            draws.len(),
            "64 draws are pairwise distinct"
        );
    }
}

/// Item 751 — a one-shot client's partition reaches its session's Open, as
/// upstream's client runs its rules on every Open it sends. The partitions are
/// read by the config reader, which is what hands the client one.
#[cfg(all(test, feature = "zenoh-config"))]
mod client_partition_tests {
    use super::open_initiator_with_offer;
    use crate::args::{demo_session_init_params, NodeKind, TransportTuning};
    use wz::runtime_tokio::region_partition::SouthPartition;
    use wz::runtime_tokio::runtime_impl::TokioTime;
    use wz::runtime_tokio::session_glue::SessionTimeouts;
    use wz::runtime_tokio::session_open::{
        accept_and_open_session_with_offer, DialedLink, OpenError, OpenedSession, SessionOffer,
        DEFAULT_OPEN_TICK_MS,
    };

    fn partition(text: &str) -> SouthPartition {
        let value = wz::runtime_tokio::json5::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        wz::runtime_tokio::zenoh_config::gateway_south_of(&value)
            .unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    /// A one-shot client opens to an in-process acceptor of `acceptor` kind with
    /// `south` staged; the client's open result, and whether the acceptor opened.
    async fn open_with(
        acceptor: NodeKind,
        south: SouthPartition,
    ) -> (Result<OpenedSession, OpenError>, bool) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback listener");
        let addr = listener.local_addr().expect("its address");
        let tuning = TransportTuning::default();
        let acceptor_params =
            demo_session_init_params(acceptor, vec![0xa1, 0xb2, 0xc3, 0xd4], &tuning)
                .expect("acceptor params");
        let client_params =
            demo_session_init_params(NodeKind::Initiator, vec![0xc1, 0xb2, 0xc3, 0xd4], &tuning)
                .expect("client params");
        let accept = async move {
            let (stream, _) = listener.accept().await.expect("the client's link");
            accept_and_open_session_with_offer(
                DialedLink::Tcp(stream),
                acceptor_params,
                SessionOffer::universal(),
                TokioTime::new(),
                None,
                DEFAULT_OPEN_TICK_MS,
            )
            .await
            .is_ok()
        };
        let dial = async move {
            let stream = tokio::net::TcpStream::connect(addr)
                .await
                .expect("a loopback dial");
            open_initiator_with_offer(
                SessionOffer::universal(),
                DialedLink::Tcp(stream),
                client_params,
                TokioTime::new(),
                south,
                SessionTimeouts::from_build(),
            )
            .await
        };
        let (accepted, opened) = tokio::join!(accept, dial);
        (opened, accepted)
    }

    /// The bound the client's Open announced for a peer acceptor, as its wire
    /// value: `None` is no `RemoteBound` extension, the `auto` preset.
    async fn announced_for_a_peer(south: SouthPartition) -> Option<u8> {
        let (opened, accepted) = open_with(NodeKind::Acceptor, south).await;
        let opened = opened.unwrap_or_else(|e| panic!("the client opens: {e:?}"));
        assert!(accepted, "the acceptor opens");
        opened.actions.local_remote_bound().map(|bound| bound as u8)
    }

    #[tokio::test]
    async fn the_auto_preset_announces_no_bound() {
        assert_eq!(announced_for_a_peer(SouthPartition::Auto).await, None);
    }

    /// A subregion whose filter matches the peer puts it south (wire value 1).
    #[tokio::test]
    async fn a_subregion_that_matches_the_remote_announces_it_south() {
        let south = partition(r#"[{ filters: [{ modes: ["peer"] }] }]"#);
        assert_eq!(announced_for_a_peer(south).await, Some(1));
    }

    /// A partition none of whose subregions matches the peer leaves it north
    /// (wire value 0), which is still an announcement, unlike the preset.
    #[tokio::test]
    async fn a_partition_that_matches_nothing_announces_the_remote_north() {
        let south = partition(r#"[{ filters: [{ modes: ["router"] }] }]"#);
        assert_eq!(announced_for_a_peer(south).await, Some(0));
    }

    /// A router the client's rules would make a subregion fails the open, as
    /// upstream's client refuses a router region below a non-router one.
    #[cfg(feature = "router-hat-router")]
    #[tokio::test]
    async fn a_router_the_rules_would_place_south_refuses_the_open() {
        let (opened, _) = open_with(NodeKind::RouterHat, partition("[{}]")).await;
        assert!(opened.is_err(), "a client does not hold a router south");
    }
}

#[cfg(all(test, any(feature = "routing-peer", feature = "router-hat-router")))]
mod mesh_dial_target_tests {
    use super::resolve_dial_targets;

    /// THE defect: `tcp/HOST:PORT` was rejected while the bare `HOST:PORT`
    /// worked, on a node whose `--listen` accepts the schemed form. Both
    /// spellings must now reach the same address through the one classifier.
    ///
    /// RED reproduction: restore `target.parse::<std::net::SocketAddr>()` in
    /// `resolve_dial_targets` -> the schemed entry returns InvalidInput and this
    /// `expect` panics.
    #[tokio::test]
    async fn both_tcp_spellings_are_admitted() {
        let targets = vec![
            "127.0.0.1:7447".to_string(),
            "tcp/127.0.0.1:7447".to_string(),
        ];
        let dials = resolve_dial_targets("peer", &targets)
            .await
            .expect("both spellings resolve");
        assert_eq!(dials.len(), 2);
        assert_eq!(dials[0], dials[1], "one classifier, one address");
    }

    /// R2233 (open-debt item 585) — the INVERSION at the demo seam. This test
    /// used to assert that `tls/127.0.0.1:7447` was REFUSED here and that the
    /// message said `tcp-only`. Both halves were true statements about a bypass
    /// (`accept_loop::dial_face` opened a raw `TcpStream` and never reached the
    /// scheme dispatcher), not about a capability, so the demo's `--connect` for
    /// a mesh node could name only tcp targets while the same node's `--listen`
    /// took the whole family. Every IP-family scheme is admitted now.
    #[tokio::test]
    async fn every_ip_scheme_is_admitted_as_a_mesh_dial_target() {
        let targets = vec![
            "tls/127.0.0.1:7447".to_string(),
            "quic/127.0.0.1:7447".to_string(),
            "ws/127.0.0.1:7447".to_string(),
            "udp/127.0.0.1:7447".to_string(),
        ];
        let dials = resolve_dial_targets("router-hat", &targets)
            .await
            .expect("every IP-family scheme is a mesh dial target");
        assert_eq!(dials.len(), 4);
        // The SCHEME must survive to the caller — that is the whole point of
        // carrying a locator instead of an address, and a `Vec` of four equal
        // addresses would satisfy a length check while losing it.
        let schemes: Vec<&str> = dials
            .iter()
            .map(wz::runtime_tokio::session_open::locator_scheme)
            .collect();
        assert_eq!(schemes, vec!["tls", "quic", "ws", "udp"]);
    }

    /// R2900 (`routing-peer`, `routing-router`) — the INVERSE of what this test
    /// asserted until now. An endpoint shape with no address was refused here,
    /// naming the limit, because the mesh loop identified a dial target by its
    /// address. The loop keys a `MeshDialKey` now, so all four shapes are mesh
    /// dial targets on both hosts, as a pin peer or router connects over them.
    /// The schemes are read back so the four cannot collapse into one.
    #[tokio::test]
    async fn every_address_less_shape_is_admitted_as_a_mesh_dial_target() {
        let targets = vec![
            "unixsock-stream//tmp/wz.sock".to_string(),
            "unixpipe//tmp/wz.pipe".to_string(),
            "vsock/3:7447".to_string(),
            "serial//dev/ttyUSB0#baudrate=115200".to_string(),
        ];
        for role in ["peer", "router-hat"] {
            let dials = resolve_dial_targets(role, &targets)
                .await
                .unwrap_or_else(|e| panic!("{role}: every shape is a mesh dial target: {e}"));
            let schemes: Vec<&str> = dials
                .iter()
                .map(wz::runtime_tokio::session_open::locator_scheme)
                .collect();
            assert_eq!(
                schemes,
                vec!["unixsock-stream", "unixpipe", "vsock", "serial"],
                "{role}"
            );
        }
    }

    /// The widening must not swallow real garbage, and it must still fail FAST:
    /// one bad entry stops startup rather than silently dropping a mesh link.
    #[tokio::test]
    async fn a_malformed_target_still_stops_startup() {
        let targets = vec!["127.0.0.1:7447".to_string(), "not-an-endpoint".to_string()];
        let err = resolve_dial_targets("peer", &targets)
            .await
            .expect_err("a malformed target is refused");
        assert!(
            err.to_string().contains("not a dialable endpoint"),
            "expected the malformed arm, got {err}"
        );
    }
}

#[cfg(all(test, feature = "router-hat-router", feature = "quic"))]
mod router_hat_quic_cert_tests {
    use super::{run_router_hat_until, AcceptCertPaths, RouterHatOpts};

    /// R311y406 — the `--router-hat quic/` cert-threading discriminator: run_router_hat
    /// (via its testable inner run_router_hat_until) now ADMITS a quic listen when the
    /// AcceptCertPaths bundle carries --quic-cert/--quic-key (was rejected at bind
    /// cert-absence). The router-hat twin of run_peer_admits / run_router_admits. The
    /// injected immediately-ready shutdown returns peer_loop WITHOUT a peer, so no
    /// handshake round-trip races.
    ///
    /// RED reproduction: RESTORE a cert-free bind in run_router_hat_until
    /// (`AcceptCertPaths::default().build()` or bind_endpoint) -> cert-absence -> the
    /// expect panics. NON-FLAKY: pid-unique temp cert, quic/127.0.0.1:0 OS port,
    /// ready() shutdown. [[feedback-no-flaky-ever]]
    #[tokio::test]
    async fn run_router_hat_admits_a_quic_listen_with_cert_at_bind() {
        use wz_runtime_tokio_test_support::localhost_cert_key_pem;
        let (cert_pem, key_pem) = localhost_cert_key_pem();
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let cert_path = dir
            .join(format!("wz-ap-demo-rh-quic-cert-{pid}.pem"))
            .to_string_lossy()
            .into_owned();
        let key_path = dir
            .join(format!("wz-ap-demo-rh-quic-key-{pid}.pem"))
            .to_string_lossy()
            .into_owned();
        std::fs::write(&cert_path, cert_pem.as_bytes()).expect("write cert pem");
        std::fs::write(&key_path, key_pem.as_bytes()).expect("write key pem");

        let cert_paths = AcceptCertPaths {
            tls_cert: None,
            tls_key: None,
            tls_client_ca: None,
            quic_cert: Some(cert_path.clone()),
            quic_key: Some(key_path.clone()),
        };
        let result = run_router_hat_until(
            std::slice::from_ref(&"quic/127.0.0.1:0".to_string()),
            &[],
            None,
            None,
            &cert_paths,
            // R311y456 — the DEFAULT knobs: no `--multicast-locator` (this test
            // asserts the quic listen ADMIT, and the historical hardcoded group is
            // the right default for it) and a permissive admin read (the zenoh
            // PermissionsConf default) — the gate is not what is under test here.
            &RouterHatOpts::default(),
            std::future::ready(()),
        )
        .await;

        let _ = std::fs::remove_file(&cert_path);
        let _ = std::fs::remove_file(&key_path);
        result
            .expect("the router-hat admits a quic --router-hat listen with --quic-cert (R311y406)");
    }
}

#[cfg(all(
    test,
    feature = "router-hat-router",
    feature = "transport-link-unixpipe",
    unix
))]
mod router_hat_failfast_tests {
    use super::run_router_hat_until;

    /// R2883 (open-debt item 825) — a non-IP unixpipe `--router-hat` listen
    /// WITHOUT `--zid` now SERVES with a random zid, the router twin of the peer
    /// witness. Until R2883 this was the refusal R311y396 pinned.
    ///
    /// RED reproduction: restore the port-derived zid with its non-IP refusal ->
    /// `run_router_hat_until` returns `Err(InvalidInput)` naming `--zid` -> the
    /// `expect` below panics.
    #[tokio::test]
    async fn run_router_hat_without_zid_on_a_unixpipe_listen_serves() {
        let base = std::env::temp_dir()
            .join(format!("wz-ap-demo-rh-failfast-{}", std::process::id()))
            .to_string_lossy()
            .into_owned();
        // Pre-clean any stale FIFO node from a crashed prior run (no-flaky).
        let _ = std::fs::remove_file(format!("{base}_uplink"));

        let listen = format!("unixpipe/{base}");
        // R311y406 — cert-free unixpipe: the AcceptCertPaths quartet is all-None.
        run_router_hat_until(
            std::slice::from_ref(&listen),
            &[],
            None,
            None,
            &super::AcceptCertPaths::default(),
            &super::RouterHatOpts::default(),
            std::future::ready(()),
        )
        .await
        .expect("a unixpipe --router-hat without --zid draws a random zid and serves");

        // bind_endpoint created the request node; its acceptor Drop unlinks it, but
        // SIGKILL-safe best-effort cleanup here too (mirrors the sibling test).
        let _ = std::fs::remove_file(format!("{base}_uplink"));
    }
}

#[cfg(all(test, feature = "routing-peer", feature = "quic"))]
mod peer_quic_cert_tests {
    use super::{run_peer_until, PeerOpts, TransportTuning};
    use crate::InterceptorOpts;

    /// R311y406 — the `--peer quic/` cert-threading discriminator: run_peer (via its
    /// testable inner run_peer_until) now ADMITS a quic listen when PeerOpts carries
    /// --quic-cert/--quic-key (was rejected at bind cert-absence, run_peer having bound
    /// cert-free via bind_endpoint). The QUIC/peer twin of
    /// run_router_admits_a_quic_listen_with_cert_at_bind (R311y405). The injected
    /// immediately-ready shutdown returns peer_loop WITHOUT a peer connecting, so there
    /// is no handshake round-trip to race (a bind-only witness).
    ///
    /// RED reproduction: RESTORE a cert-free bind in run_peer_until
    /// (bind_endpoint_with_config with AcceptConfig::default) -> bind_locator rejects
    /// the quic listen at cert-absence -> run_peer_until returns Err -> this expect
    /// panics. NON-FLAKY: pid-unique temp cert, quic/127.0.0.1:0 OS port, ready()
    /// shutdown. [[feedback-no-flaky-ever]]
    #[tokio::test]
    async fn run_peer_admits_a_quic_listen_with_cert_at_bind() {
        use wz_runtime_tokio_test_support::localhost_cert_key_pem;
        let (cert_pem, key_pem) = localhost_cert_key_pem();
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let cert_path = dir
            .join(format!("wz-ap-demo-peer-quic-cert-{pid}.pem"))
            .to_string_lossy()
            .into_owned();
        let key_path = dir
            .join(format!("wz-ap-demo-peer-quic-key-{pid}.pem"))
            .to_string_lossy()
            .into_owned();
        std::fs::write(&cert_path, cert_pem.as_bytes()).expect("write cert pem");
        std::fs::write(&key_path, key_pem.as_bytes()).expect("write key pem");

        let opts = PeerOpts {
            as_client: false,
            publish_key: None,
            subscribe_key: None,
            aggregation: wz::runtime_tokio::declaration_aggregation::DeclarationAggregation::none(),
            unsubscribe_after_data: false,
            autoconnect: None,
            full_linkstate: true,
            config_queryable: false,
            config_writable: false,
            config_write_permit: false,
            no_admin_read: false,
            session_lifecycle: false,
            node_declaration: None,
            metadata: None,
            put_key: None,
            put_payload: None,
            #[cfg(feature = "pubsub-delete")]
            del_key: None,
            zid_override: None,
            #[cfg(feature = "transport-multilink")]
            max_links: 1,
            // R2758 — upstream's default; these fixtures do not exercise the
            // bound and must not acquire it.
            max_sessions: wz::runtime_tokio::config::DEFAULT_MAX_SESSIONS,
            accept: wz::runtime_tokio::accept_bounds::AcceptBounds::default(),
            #[cfg(feature = "transport-qos")]
            qos: false,
            // R2096 — R2095 added `PeerOpts.offer` and did not reach these two
            // `#[cfg(all(test, routing-peer, quic))]` fixtures, so the crate's
            // test target stopped compiling at that feature pair. The zero
            // offer: both legs are BIND witnesses that never open a session.
            offer: wz::runtime_tokio::session_open::SessionOffer::universal(),
            #[cfg(feature = "transport-qos")]
            publish_band: None,
            tls_cert: None,
            tls_key: None,
            tls_client_ca: None,
            quic_cert: Some(cert_path.clone()),
            quic_key: Some(key_path.clone()),
            // R2233 — these two legs are BIND witnesses with no `--connect`, so
            // there is no dial to carry trust material for; the default is the
            // honest value rather than a placeholder.
            dial_certs: super::DialCertPaths::default(),
            #[cfg(feature = "routing-interest-pending-gc")]
            interest_timeout_ms: None,
            #[cfg(feature = "scouting-responder")]
            scout_listen: None,
            // R2141 — the third fixture field in three rounds (R2095's `offer`,
            // R2112's `timestamping`, now this), and it takes the same default
            // for the same reason: `None` is "the operator asked for no multicast
            // autoconnect", which is the pre-R2141 behaviour exactly, so these
            // two tests keep measuring what they were written for.
            #[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
            scout_autoconnect: None,
            connect_retry: wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT,
            // R2159 — the startup-phase policies, at the SHIPPED column for a
            // peer rather than at `PhasePolicy::default()`: these are BIND
            // witnesses, and `listen`'s shipped answer (one attempt, fatal) is
            // the behaviour they are written against. `default()` is deliberately
            // the permissive policy, so using it here would make a failed bind
            // non-fatal and quietly change what the fixture measures.
            //
            // ⚠ The FOURTH field addition in a row to miss these two literals —
            // R2095's `offer`, R2112's `timestamping`, R2141's
            // `scout_autoconnect` (whose own note two fields up says "the third
            // fixture field in three rounds"), and now this. They sit behind a
            // feature set no ordinary `cargo check` reaches, so what caught it
            // is pre-push gate 2h, which R2153 added for exactly the gap
            // between compiling a test and running it.
            connect_phase: wz::runtime_tokio::startup_phase::PhasePolicy::CONNECT_MESH_DEFAULT,
            start_window: None,
            listen_phase: wz::runtime_tokio::startup_phase::PhasePolicy::LISTEN_DEFAULT,
            listen_retry: wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT,
            // R2133 — R2112 added `PeerOpts.timestamping` and did not reach
            // these two fixtures either, exactly as R2095 did with `offer` six
            // lines up. The default is the OPERATOR SAID NOTHING (`stated:
            // None`), which is what `from_argv` resolves for an absent
            // `--timestamping` and what these BIND witnesses mean: they never
            // relay a Put, so no stamping policy is under test here.
            timestamping: crate::args::NodeTimestamping::default(),
            south_partition: wz::runtime_tokio::region_partition::SouthPartition::Auto,
        };
        let interceptors = InterceptorOpts {
            acl_deny: None,
            downsample: None,
            downsample_freq: None,
            downsample_link_protocol: None,
            downsample_interface: None,
            max_payload: None,
        };

        let result = run_peer_until(
            std::slice::from_ref(&"quic/127.0.0.1:0".to_string()),
            &[],
            &opts,
            &interceptors,
            TransportTuning::default(),
            std::future::ready(()),
        )
        .await;

        // Best-effort cleanup BEFORE the assert (a bind failure still unlinks).
        let _ = std::fs::remove_file(&cert_path);
        let _ = std::fs::remove_file(&key_path);
        result.expect("the mesh peer admits a quic --peer listen with --quic-cert (R311y406)");
    }
}

#[cfg(all(
    test,
    feature = "routing-peer",
    feature = "transport-link-unixpipe",
    unix
))]
mod peer_failfast_tests {
    use super::{run_peer_until, PeerOpts};
    use crate::InterceptorOpts;

    /// R2883 (open-debt item 825) — a non-IP unixpipe `--peer` listen WITHOUT
    /// `--zid` now SERVES: it draws a random zid, as upstream does when the
    /// config names no `id`. Until R2883 this was the refusal R311y397 pinned,
    /// because the zid was derived from a listen port a unixpipe does not have.
    /// The injected immediately-ready shutdown makes the green path a clean
    /// return rather than a SIGTERM wait.
    ///
    /// RED reproduction: restore the port-derived zid with its non-IP refusal ->
    /// `run_peer_until` returns `Err(InvalidInput)` naming `--zid` -> the
    /// `expect` below panics.
    #[tokio::test]
    async fn run_peer_without_zid_on_a_unixpipe_listen_serves() {
        let base = std::env::temp_dir()
            .join(format!("wz-ap-demo-peer-failfast-{}", std::process::id()))
            .to_string_lossy()
            .into_owned();
        // Pre-clean any stale FIFO node from a crashed prior run (no-flaky).
        let _ = std::fs::remove_file(format!("{base}_uplink"));

        // A minimal peer opts bundle — every application knob off; the fail-fast
        // fires at zid derivation, BEFORE any opts field is consumed. The cfg-gated
        // fields are set only under their feature (mirrors main.rs's construction).
        let opts = PeerOpts {
            as_client: false,
            publish_key: None,
            subscribe_key: None,
            aggregation: wz::runtime_tokio::declaration_aggregation::DeclarationAggregation::none(),
            unsubscribe_after_data: false,
            autoconnect: None,
            full_linkstate: true,
            config_queryable: false,
            config_writable: false,
            config_write_permit: false,
            no_admin_read: false,
            session_lifecycle: false,
            node_declaration: None,
            metadata: None,
            put_key: None,
            put_payload: None,
            #[cfg(feature = "pubsub-delete")]
            del_key: None,
            zid_override: None,
            #[cfg(feature = "transport-multilink")]
            max_links: 1,
            // R2758 — upstream's default; these fixtures do not exercise the
            // bound and must not acquire it.
            max_sessions: wz::runtime_tokio::config::DEFAULT_MAX_SESSIONS,
            accept: wz::runtime_tokio::accept_bounds::AcceptBounds::default(),
            #[cfg(feature = "transport-qos")]
            qos: false,
            // R2096 — R2095 added `PeerOpts.offer` and did not reach these two
            // `#[cfg(all(test, routing-peer, quic))]` fixtures, so the crate's
            // test target stopped compiling at that feature pair. The zero
            // offer: both legs are BIND witnesses that never open a session.
            offer: wz::runtime_tokio::session_open::SessionOffer::universal(),
            #[cfg(feature = "transport-qos")]
            publish_band: None,
            tls_cert: None,
            tls_key: None,
            tls_client_ca: None,
            quic_cert: None,
            quic_key: None,
            // R2233 — this fixture never dials, so there is no client trust
            // material to carry. The default is the honest value here, not a
            // placeholder.
            dial_certs: super::DialCertPaths::default(),
            #[cfg(feature = "routing-interest-pending-gc")]
            interest_timeout_ms: None,
            #[cfg(feature = "scouting-responder")]
            scout_listen: None,
            // R2141 — the third fixture field in three rounds (R2095's `offer`,
            // R2112's `timestamping`, now this), and it takes the same default
            // for the same reason: `None` is "the operator asked for no multicast
            // autoconnect", which is the pre-R2141 behaviour exactly, so these
            // two tests keep measuring what they were written for.
            #[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
            scout_autoconnect: None,
            connect_retry: wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT,
            // R2159 — the startup-phase policies, at the SHIPPED column for a
            // peer rather than at `PhasePolicy::default()`: these are BIND
            // witnesses, and `listen`'s shipped answer (one attempt, fatal) is
            // the behaviour they are written against. `default()` is deliberately
            // the permissive policy, so using it here would make a failed bind
            // non-fatal and quietly change what the fixture measures.
            //
            // ⚠ The FOURTH field addition in a row to miss these two literals —
            // R2095's `offer`, R2112's `timestamping`, R2141's
            // `scout_autoconnect` (whose own note two fields up says "the third
            // fixture field in three rounds"), and now this. They sit behind a
            // feature set no ordinary `cargo check` reaches, so what caught it
            // is pre-push gate 2h, which R2153 added for exactly the gap
            // between compiling a test and running it.
            connect_phase: wz::runtime_tokio::startup_phase::PhasePolicy::CONNECT_MESH_DEFAULT,
            start_window: None,
            listen_phase: wz::runtime_tokio::startup_phase::PhasePolicy::LISTEN_DEFAULT,
            listen_retry: wz::runtime_tokio::retry_period::RetryPolicy::ZENOH_DEFAULT,
            // R2133 — R2112 added `PeerOpts.timestamping` and did not reach
            // these two fixtures either, exactly as R2095 did with `offer` six
            // lines up. The default is the OPERATOR SAID NOTHING (`stated:
            // None`), which is what `from_argv` resolves for an absent
            // `--timestamping` and what these BIND witnesses mean: they never
            // relay a Put, so no stamping policy is under test here.
            timestamping: crate::args::NodeTimestamping::default(),
            south_partition: wz::runtime_tokio::region_partition::SouthPartition::Auto,
        };
        let interceptors = InterceptorOpts {
            acl_deny: None,
            downsample: None,
            downsample_freq: None,
            downsample_link_protocol: None,
            downsample_interface: None,
            max_payload: None,
        };

        let listen = format!("unixpipe/{base}");
        run_peer_until(
            std::slice::from_ref(&listen),
            &[],
            &opts,
            &interceptors,
            super::TransportTuning::default(),
            std::future::ready(()),
        )
        .await
        .expect("a unixpipe --peer without --zid draws a random zid and serves");

        // bind_endpoint created the request node; its acceptor Drop unlinks it, but
        // SIGKILL-safe best-effort cleanup here too (mirrors the sibling test).
        let _ = std::fs::remove_file(format!("{base}_uplink"));
    }
}
