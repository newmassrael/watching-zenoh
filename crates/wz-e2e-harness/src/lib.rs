// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session every `wz-e2e-*` binary runs on: one cooperative engine (`wz::capi_coop`) opened
//! from zenoh's configuration document by the engine's own open plan, on the endpoint the binary's
//! command line names, and stepped by the binary's one thread.
//!
//! A binary differs from its siblings in the two closures [`run`] takes. `declare` runs once, when
//! the endpoint is open and before the first step, so what it declares stands before any message of
//! a peer is read. `turn` runs after each step taken while a peer's link is up, on the thread that
//! steps the session, so a binary that must see something of its peer before it speaks reads it
//! there and waits for nothing else. No other thread runs, and nothing here reads a clock.
//!
//! See this crate's `Cargo.toml` for why the shared session does not widen what each binary pins.

#[cfg(test)]
use wz_test_panics as _;

use core::mem::MaybeUninit;
use std::io;
use std::net::Ipv4Addr;
use std::process::ExitCode;

pub use wz_capi_port;
pub use wz_session_core;

use wz::capi_coop::arena::{AllocatorMemory, AnyMemory, OpenStorage, PlanFrom};
use wz::capi_coop::open_plan::{engine_texts, CoopBuild, CoopChoices, PlannedOpen};
use wz::capi_coop::open_source::{OpenInput, RowText};
use wz::capi_coop::{ComposedLinks, InitialFinal, LinkCount, OpenKeyIds, Session};
use wz_capi_port::SessionDrive;
use wz_open_plan::open_plan::{dial_role, OpenPlan, StatedEndpoints};
use wz_runtime_posix::host;
use wz_session_core::policy::Original;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::wire_dialect::WireDialect;

pub use wz::capi_coop::EngineHold;

/// The host's stream links, counted and held as the engine's sessions count and hold a link.
type Links = <<host::StreamLinks<LinkCount> as ComposedLinks>::Closed as ComposedLinks>::Drawing<
    host::Entropy,
>;

/// The engine every binary runs its session on.
pub type Engine = Session<Links, host::Clock>;

/// The configuration every binary opens with: a peer that scouts nobody, and a dial that fails the
/// open when nothing answers it, since a binary with no peer has nothing to witness.
const DOCUMENT: &str = r#"{
    mode: "peer",
    scouting: { multicast: { enabled: false } },
    connect: { timeout_ms: 10000, exit_on_failure: true },
}"#;

/// The longest one step waits for its links, in milliseconds.
const STEP_MS: u32 = 100;

/// Where a binary meets its peer, as `host:port`.
pub enum Endpoint {
    /// The binary listens there, and its peer dials.
    Listen(String),
    /// The binary dials there.
    Connect(String),
}

/// The body of a `wz-e2e-*` binary's `main`: open the session on `endpoint`, call `declare`, then
/// step the session with `turn` after each step, until the last peer that came up is gone.
///
/// The lines a fixture waits on are logged under `binary`: `listening on` once the port is bound,
/// or `connected to` once the dial is up.
pub fn run(
    binary: &'static str,
    endpoint: Endpoint,
    declare: impl FnOnce(&EngineHold<Engine>) -> io::Result<()>,
    turn: impl FnMut(&Engine) -> io::Result<()>,
) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info")).init();
    match run_session(binary, endpoint, declare, turn) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{binary}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_session(
    binary: &'static str,
    endpoint: Endpoint,
    declare: impl FnOnce(&EngineHold<Engine>) -> io::Result<()>,
    mut turn: impl FnMut(&Engine) -> io::Result<()>,
) -> io::Result<()> {
    let engine = open(&endpoint)?;
    let mut was_up = false;
    match &endpoint {
        Endpoint::Listen(_) => {
            engine.listening(|at| log::info!("{binary}: listening on {at}"));
        }
        Endpoint::Connect(at) => {
            if engine.faces_up() == 0 {
                return Err(io::Error::other(format!("no link to {at} came up")));
            }
            log::info!("{binary}: connected to {at}");
        }
    }
    declare(&engine)?;
    loop {
        if engine.faces_up() > 0 {
            if !was_up {
                was_up = true;
                log::info!("{binary}: session Established");
            }
            turn(&engine)?;
        } else if was_up {
            break;
        }
        SessionDrive::step_once(&*engine, STEP_MS).map_err(|refused| {
            io::Error::other(format!("the session was not stepped: {refused:?}"))
        })?;
    }
    log::info!("{binary}: session ended");
    SessionDrive::close(&*engine);
    Ok(())
}

/// The session of [`DOCUMENT`] on `endpoint`: a listener's with its port bound, a dialler's with
/// its link up.
fn open(endpoint: &Endpoint) -> io::Result<EngineHold<Engine>> {
    let (listen, connect) = match endpoint {
        Endpoint::Listen(at) => (Some(at), None),
        Endpoint::Connect(at) => (None, Some(at)),
    };
    let stated = |at: Option<&String>| at.into_iter().map(|at| format!("tcp/{at}")).collect();
    let plan = OpenPlan::resolve::<CoopBuild>(
        dial_role::<CoopBuild>(Some("peer")),
        StatedEndpoints {
            connect: stated(connect),
            listen: stated(listen),
        },
        Some(DOCUMENT),
        Original::Zenoh,
    )
    .map_err(|refused| io::Error::other(format!("the document was refused: {refused:?}")))?;
    let choices = CoopChoices {
        tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
        idle_wait_ms: STEP_MS,
        initial_final: InitialFinal::EVERY_PEER_LINK,
        reply_keys: ReplyKeyDialect::Zenoh,
        wire_dialect: WireDialect::Zenoh,
        liveliness_to_self: None,
        clock_moves: None,
        lease_beside_read: None,
    };
    let dial_texts = engine_texts(&plan.connect);
    let listen_texts = engine_texts(&plan.listen);
    let PlannedOpen {
        config,
        asks,
        limits,
        policy,
        ..
    } = PlannedOpen::of(plan, choices)
        .map_err(|refused| io::Error::other(format!("the plan was refused: {refused:?}")))?;
    let dial_views: Vec<_> = dial_texts.iter().map(|text| RowText::of(text)).collect();
    let listen_views: Vec<_> = listen_texts.iter().map(|text| RowText::of(text)).collect();
    Engine::assemble(
        host::StreamLinks::new(Ipv4Addr::UNSPECIFIED, host::TcpDial::DEFAULT)
            .counted_by::<LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing(),
        host::Clock,
        host::Entropy,
        OpenInput::of(
            config,
            asks,
            &mut MaybeUninit::uninit(),
            &limits,
            &dial_views,
            &listen_views,
        ),
        policy,
        OpenKeyIds::none(),
        OpenStorage {
            memory: AnyMemory::of(&AllocatorMemory),
            plan: PlanFrom::config(),
        },
    )
    .and_then(Engine::open_assembled)
    .map_err(|error| io::Error::other(format!("the session did not open: {error:?}")))
}
