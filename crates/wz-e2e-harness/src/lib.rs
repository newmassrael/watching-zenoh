// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Shared session scaffolding for the single-purpose `wz-e2e-*`
//! facade-subset e2e binaries.
//!
//! A `wz-e2e-*` binary runs the same five-step flow — get a connected
//! transport, open the session to Established, perform a plane-specific
//! setup, drive the session FSM until a terminal state or SIGTERM, tear
//! down — differing ONLY in the setup step (a publish burst, or a
//! `declare_*` registration). This module provides that flow in both
//! directions, [`run_acceptor_e2e`] and [`run_initiator_e2e`], plus the
//! env_logger + tokio-runtime `main` wrapper [`run_main`], so each
//! binary carries just its CLI parsing + its plane-specific setup
//! closure.
//!
//! R2745 added the second direction. The family was acceptor-only, which
//! put wz on the listening side of every e2e and left one class of
//! property unobservable: what a wz HOST does across several requests on
//! ONE session, since the foreign clients this tree can drive are
//! one-shot processes. [`run_initiator_e2e`] carries that argument in
//! full.
//!
//! See this crate's `Cargo.toml` for why the shared scaffolding does not
//! break the per-binary subset pinning.

use std::future::Future;
use std::process::ExitCode;
use std::sync::Arc;

use wz::runtime_tokio::link_pipeline::{accept_tcp, bind_tcp_host, dial_tcp_host};
use wz::runtime_tokio::link_socket::LinkSocket;
use wz::runtime_tokio::observer::ApplicationLayerObserver;
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::session::TokioSession;
use wz::runtime_tokio::session_glue::{
    drive_session_until_terminal, IterationEvent, SessionInitParams, SessionTimeouts, WhatAmI,
};
use wz::runtime_tokio::session_open::{
    accept_and_open_session, initiate_and_open_session, DialedLink, OpenedSessionParts,
    DEFAULT_OPEN_TICK_MS,
};

/// Inbound-poll iteration bound for the drive loop (test determinism;
/// the SIGTERM race is the production stop path). Shared by every
/// `wz-e2e-*` binary.
const DRIVE_MAX_ITERS: usize = 10_000;

/// The Established session surface a plane-specific setup closure
/// registers into. Exposes only what the four setups need: the
/// `Session` (for `publish` / `declare_*`) and the shared monotonic
/// `clock` (for a publish burst's inter-emit sleeps). The action sink,
/// observer, FSM engine, and writer handle stay internal to
/// [`run_acceptor_e2e`].
pub struct OpenedE2e {
    /// The Established session. The setup calls `publish` / `declare_*`
    /// on it; any returned RAII handle is held by the harness across the
    /// drive loop (see [`run_acceptor_e2e`]).
    pub session: TokioSession,
    /// The shared monotonic clock (one epoch across the open helper,
    /// Session, and drive loop). `Copy`, so a setup may capture it into a
    /// spawned emission task.
    pub clock: TokioTime,
}

/// RAII wrapper that aborts a spawned tokio task on drop. The pubsub
/// binary's publish burst runs as a background task; returning it wrapped
/// in `AbortOnDrop` from the setup closure lets the harness stop the
/// emission at teardown with the same drop-ordered cleanup it uses for
/// the reactive planes' RAII handles (a bare `JoinHandle` detaches rather
/// than aborts on drop).
pub struct AbortOnDrop(pub tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The `main` wrapper every `wz-e2e-*` binary shares: initialise
/// env_logger (info default so the integration tests see the "listening
/// on" line), build a multi-thread tokio runtime, and block on `body`,
/// mapping its `io::Result` to a process exit code. `binary_name` tags
/// the runtime-build / body-error log lines.
pub fn run_main(
    binary_name: &'static str,
    body: impl Future<Output = std::io::Result<()>>,
) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            log::error!("{binary_name}: failed to build tokio runtime: {e}");
            return ExitCode::FAILURE;
        }
    };

    match runtime.block_on(body) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error!("{binary_name}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Run the standard acceptor e2e flow.
///
///   1. bind a TCP listener on `listen` and accept one peer;
///   2. open the session to Established via `accept_and_open_session`;
///   3. call `setup(&OpenedE2e)` — the plane-specific registration /
///      emission; its return value `H` is held alive across the drive
///      loop (an RAII `declare_*` handle, or an [`AbortOnDrop`] publish
///      task) and dropped FIRST at teardown, so a wire-emitting Drop
///      (e.g. `LivelinessToken`'s `UndeclToken`) is enqueued before the
///      writer channel closes;
///   4. drive the session FSM until terminal or SIGTERM, fanning every
///      inbound event through `observer.dispatch` (this is what routes
///      an inbound Query / Interest / Declare to the registry `setup`
///      registered);
///   5. tear down — drop the hold, then the session + action senders so
///      the writer task drains, with a brief tail window.
///
/// `binary_name` tags the harness log lines (`listening on`, `accepted
/// peer`, `session Established`, `session ended`); the integration tests
/// gate on `listening on`, and each binary's setup logs its own plane
/// witness.
pub async fn run_acceptor_e2e<H>(
    binary_name: &'static str,
    listen: String,
    setup: impl FnOnce(&OpenedE2e) -> std::io::Result<H>,
) -> std::io::Result<()> {
    // ── Step 1: bind + accept one peer. R311pv — share the library accept
    //    primitives (bind_tcp_host + accept_tcp) instead of an inline
    //    TcpListener::bind, the same seam wz-ap-demo's establish_link uses; the
    //    binary-name-tagged log lines stay here (the harness owns its prefix,
    //    so it cannot share accept_bound's "wz accept:" form).
    // R311y236 — the e2e harness listens on a scheme-less host:port with no
    // locator `#iface=`, so no interface bind is threaded (`None`).
    let listener = bind_tcp_host(&listen, &LinkSocket::NONE).await?;
    log::info!("{binary_name}: listening on {}", listener.local_addr()?);
    let (stream, peer) = accept_tcp(listener).await?;
    log::info!("{binary_name}: accepted peer {peer}");

    // ── Step 2: open the session to Established. TokioTime is Copy, so
    //           one epoch is shared across the open helper, Session, and
    //           the drive loop.
    let clock = TokioTime::new();
    // R2455 — an `OpenedSession` is taken apart ONLY through `into_parts`; its
    // `Drop` impl is what makes a spawned drive carry the writer handle along
    // with the fields it names instead of sealing it at scope exit.
    let OpenedSessionParts {
        mut engine,
        actions,
        inbound,
        writer_handle,
        clock: _,
    } = accept_and_open_session(
        DialedLink::Tcp(stream),
        session_init_params(&ACCEPTOR_ZID),
        clock,
        None,
        DEFAULT_OPEN_TICK_MS,
    )
    .await
    .map_err(|e| std::io::Error::other(format!("session open failed: {e:?}")))?
    .into_parts();
    log::info!("{binary_name}: session Established; entering steady state");

    // ── Step 3: plane-specific setup. The observer is the same Arc the
    //           Session registers into and the drive loop dispatches into.
    let observer = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session = TokioSession::new(actions.clone(), observer.clone(), Arc::new(clock));
    let opened = OpenedE2e { session, clock };
    let hold = setup(&opened)?;

    // ── Step 4: drive the FSM until terminal or SIGTERM. The dispatch
    //           closure fans inbound events into the observer, which
    //           routes them to whatever registry `setup` registered.
    let mut driver = inbound;
    let actions_for_loop = actions.clone();
    // R311ld — the Session dispatch SSOT pairs the observer dispatch
    // with the deferred-fire drain (the F-6 contract) in one call;
    // harness-driven binaries get the same dispatch shape as the
    // production runner. The session's own actions handle is the same
    // Arc this loop threads, so the flush sink is unchanged.
    let session_for_dispatch = opened.session.clone();
    // Bound to a `let` (not an inline `&…::spec_defaults()`) so the
    // borrow outlives the `tokio::select!` future (E0716: a temporary
    // would drop before the select polls the future).
    let session_timeouts = SessionTimeouts::spec_defaults();
    let outcome = tokio::select! {
        o = drive_session_until_terminal(
            &mut driver,
            &actions_for_loop,
            &mut engine,
            Some(DRIVE_MAX_ITERS),
            &clock,
            &session_timeouts,
            |event: IterationEvent<'_, '_>| {
                session_for_dispatch.dispatch_iteration_event(event);
            },
        ) => Some(o),
        _ = shutdown_signal() => None,
    };
    match &outcome {
        Some(o) => log::info!("{binary_name}: session ended: {o:?}"),
        None => log::info!("{binary_name}: shutdown signal received; draining writer"),
    }

    // ── Step 5: teardown. Drop the hold FIRST (RAII unregister /
    //           UndeclToken emit / publish-task abort), then every action
    //           sender clone so the writer task observes its channel close
    //           and drains; give it a brief tail window to flush.
    drop(hold);
    drop(opened);
    drop(actions_for_loop);
    drop(actions);
    // R311y519 — SEAL + await to completion. The wall-clock tail window this
    // replaces could cut a writer that was still making progress; the seal makes
    // the queue finite and the per-write bound covers a wedged peer.
    writer_handle.drain().await;
    Ok(())
}

/// R2745 — the DIALING twin of [`run_acceptor_e2e`], and it exists because a
/// whole class of property was unobservable without it.
///
/// Every `wz-e2e-*` binary until now was an ACCEPTOR, so every e2e in this
/// family put wz on the listening side and a foreign client on the dialing
/// side. That is the right shape for wire-parity witnesses, and it is the
/// wrong shape for witnessing what a wz HOST does across several requests on
/// ONE session: the foreign clients this tree can drive are one-shot processes
/// (a stock zenoh-pico `z_get` takes no repeat flag), so every request they
/// make arrives on a connection of its own. A host that re-resolves some piece
/// of live state PER REQUEST and one that re-resolves it PER CONNECTION answer
/// such a client identically, and the difference between them is the whole
/// property — open-debt item 665, which R2374 measured by freezing the
/// `adminspace-read` permit and watching all three Layer E6i tests stay green.
///
/// So this is the side the family was missing rather than a second spelling of
/// the one it had. A binary built on it DIALS a host, holds ONE session, and
/// its setup closure may issue as many requests as it likes with anything it
/// likes in between.
///
/// The five steps are [`run_acceptor_e2e`]'s, and only the first two differ:
/// dial instead of bind-and-accept, and [`initiate_and_open_session`] instead
/// of `accept_and_open_session`. Steps 3-5 — setup, the dispatching drive
/// loop, and the drop-ordered teardown that lets a wire-emitting `Drop` reach
/// the writer before it seals — are the same code shape for the same reasons,
/// and any change to them belongs in both.
///
/// `binary_name` tags the log lines the same way; the line an integration test
/// gates on here is `connected to`, the dialing counterpart of the acceptor's
/// `listening on`.
pub async fn run_initiator_e2e<H>(
    binary_name: &'static str,
    connect: String,
    setup: impl FnOnce(&OpenedE2e) -> std::io::Result<H>,
) -> std::io::Result<()> {
    // ── Step 1: dial. `dial_tcp_host` is the library primitive wz-ap-demo's
    //    `establish_link` uses, paired here with `bind_tcp_host` above so the
    //    two directions of this harness resolve a host:port the same way.
    //    No locator `#iface=`, so no interface bind is threaded (`None`) —
    //    R311y236's reason, unchanged on this side.
    let stream = dial_tcp_host(&connect, &LinkSocket::NONE).await?;
    log::info!("{binary_name}: connected to {connect}");

    // ── Step 2: open the session to Established, in the INITIATOR role.
    //    TokioTime is Copy, so one epoch is shared across the open helper,
    //    Session, and the drive loop.
    let clock = TokioTime::new();
    // R2455 — an `OpenedSession` is taken apart ONLY through `into_parts`.
    let OpenedSessionParts {
        mut engine,
        actions,
        inbound,
        writer_handle,
        clock: _,
    } = initiate_and_open_session(
        DialedLink::Tcp(stream),
        session_init_params(&process_zid(std::process::id())),
        clock,
        None,
        DEFAULT_OPEN_TICK_MS,
    )
    .await
    .map_err(|e| std::io::Error::other(format!("session open failed: {e:?}")))?
    .into_parts();
    log::info!("{binary_name}: session Established; entering steady state");

    // ── Step 3: plane-specific setup.
    let observer = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session = TokioSession::new(actions.clone(), observer.clone(), Arc::new(clock));
    let opened = OpenedE2e { session, clock };
    let hold = setup(&opened)?;

    // ── Step 4: drive the FSM until terminal or SIGTERM.
    let mut driver = inbound;
    let actions_for_loop = actions.clone();
    let session_for_dispatch = opened.session.clone();
    let session_timeouts = SessionTimeouts::spec_defaults();
    let outcome = tokio::select! {
        o = drive_session_until_terminal(
            &mut driver,
            &actions_for_loop,
            &mut engine,
            Some(DRIVE_MAX_ITERS),
            &clock,
            &session_timeouts,
            |event: IterationEvent<'_, '_>| {
                session_for_dispatch.dispatch_iteration_event(event);
            },
        ) => Some(o),
        _ = shutdown_signal() => None,
    };
    match &outcome {
        Some(o) => log::info!("{binary_name}: session ended: {o:?}"),
        None => log::info!("{binary_name}: shutdown signal received; draining writer"),
    }

    // ── Step 5: teardown, hold first.
    drop(hold);
    drop(opened);
    drop(actions_for_loop);
    drop(actions);
    writer_handle.drain().await;
    Ok(())
}

/// R311y338 — run an acceptor that completes the session handshake, stays
/// transport-alive, and **never answers an application Request**. The silence
/// is this function's CONTRACT, not an omission: the drive loop below hands
/// inbound events to NOBODY.
///
/// WHY THIS EXISTS AS ITS OWN LOOP rather than `run_acceptor_e2e` with an empty
/// setup. An empty setup registers no queryable, but the loop still dispatches
/// into the session, so whether anything answers would depend on the
/// COMPILED-IN response plane — and that is a property of the BUILD GRAPH, not
/// of a manifest. Cargo unifies features across packages built in one
/// invocation, so `cargo build -p wz-ap-demo -p wz-e2e-silent-peer` hands the
/// double `codec-response` + `query-queryable` and it starts answering. That is
/// measured, not hypothetical: it is exactly how the R311y338 fixture first
/// failed, and it would have converted the query-timeout e2e into a happy-path
/// test without a single line changing.
///
/// So the silence lives HERE, in code the double owns, where no feature
/// unification can reach it. The caller's manifest omitting the response plane
/// is defence in depth on top of this — not the other way round.
///
/// The session FSM is still driven (keepalive, lease), so the peer is UP and
/// merely mute — which is precisely the thing a query timeout defends against.
/// There is no observer and no `Session`: an acceptor that answers nothing needs
/// neither.
pub async fn run_silent_acceptor_e2e(
    binary_name: &'static str,
    listen: String,
) -> std::io::Result<()> {
    let listener = bind_tcp_host(&listen, &LinkSocket::NONE).await?;
    log::info!("{binary_name}: listening on {}", listener.local_addr()?);
    let (stream, peer) = accept_tcp(listener).await?;
    log::info!("{binary_name}: accepted peer {peer}");

    let clock = TokioTime::new();
    // R2455 — an `OpenedSession` is taken apart ONLY through `into_parts`; its
    // `Drop` impl is what makes a spawned drive carry the writer handle along
    // with the fields it names instead of sealing it at scope exit.
    let OpenedSessionParts {
        mut engine,
        actions,
        inbound,
        writer_handle,
        clock: _,
    } = accept_and_open_session(
        DialedLink::Tcp(stream),
        session_init_params(&ACCEPTOR_ZID),
        clock,
        None,
        DEFAULT_OPEN_TICK_MS,
    )
    .await
    .map_err(|e| std::io::Error::other(format!("session open failed: {e:?}")))?
    .into_parts();
    log::info!("{binary_name}: session Established; entering steady state");

    let mut driver = inbound;
    let actions_for_loop = actions.clone();
    let session_timeouts = SessionTimeouts::spec_defaults();
    let outcome = tokio::select! {
        o = drive_session_until_terminal(
            &mut driver,
            &actions_for_loop,
            &mut engine,
            Some(DRIVE_MAX_ITERS),
            &clock,
            &session_timeouts,
            |_event: IterationEvent<'_, '_>| {
                // DELIBERATE SILENCE. This is the whole point of this function:
                // the inbound event is dropped here and reaches no application
                // plane, so no Reply and no ResponseFinal can ever be produced,
                // whatever features the build graph happens to enable. Do not
                // "fix" this by dispatching — see the fn doc.
            },
        ) => Some(o),
        _ = shutdown_signal() => None,
    };
    match &outcome {
        Some(o) => log::info!("{binary_name}: session ended: {o:?}"),
        None => log::info!("{binary_name}: shutdown signal received; draining writer"),
    }

    drop(actions_for_loop);
    drop(actions);
    // R311y519 — SEAL + await to completion. The wall-clock tail window this
    // replaces could cut a writer that was still making progress; the seal makes
    // the queue finite and the per-write bound covers a wedged peer.
    writer_handle.drain().await;
    Ok(())
}

/// The zid every binary that accepts opens under: it accepts one peer, and a fixture runs one.
const ACCEPTOR_ZID: [u8; 4] = [0x01, 0x02, 0x03, 0x04];

/// The zid a binary that dials opens under in the process `pid`: one of the process's own, since
/// one host may hold several of them at once. A node holds one link of a peer unless it admits
/// more, so two processes that dialled under one zid would be one peer to it, and the second
/// would be refused. It ends in a byte that is not zero, as a zid on the wire does.
fn process_zid(pid: u32) -> [u8; 5] {
    let [a, b, c, d] = pid.to_le_bytes();
    [a, b, c, d, 0x01]
}

/// The session parameters every `wz-e2e-*` binary opens with, under `zid`: the
/// `Peer`-role projection of the zenoh-1.5.0 interop wire-negotiation profile
/// (its SSOT is `zenoh_interop_session_init_params` in the test-support crate),
/// with the binary's own zid. Only the role (`Peer` here vs the
/// storage-interop e2e's `Client`) and the zid vary; the eight negotiation
/// fields (version 0x09, batch_size 65535, resolutions, the fixed 0xAB demo
/// signing key) come from the shared profile. A real deployment supplies
/// per-process entropy for the signing key.
fn session_init_params(zid: &[u8]) -> SessionInitParams {
    wz_runtime_tokio_test_support::zenoh_interop_session_init_params(WhatAmI::Peer, zid)
}

/// Resolve on the first SIGTERM / SIGINT (unix) or Ctrl-C (other). The
/// Layer E2 integration tests send SIGTERM after they witness the
/// round-trip, so this is the binaries' production stop path.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        let mut intr = signal(SignalKind::interrupt()).expect("install SIGINT handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = intr.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::{process_zid, ACCEPTOR_ZID};

    /// Two processes that dial have two zids, neither an acceptor's, and each ends in a byte that
    /// is not zero whatever the process's id. Turned red by a zid every process shares.
    #[test]
    fn a_dialling_process_has_a_zid_of_its_own() {
        assert_ne!(process_zid(1), process_zid(2));
        for pid in [1, 256, u32::MAX] {
            assert_ne!(process_zid(pid).last(), Some(&0));
            assert_ne!(process_zid(pid).as_slice(), ACCEPTOR_ZID);
        }
    }
}
