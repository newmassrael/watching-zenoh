// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The facade's public API, reached as a client of one session, for Layer F to measure.
//!
//! What is measured is what links: every call is compiled where the facade's build serves it, and
//! run only when the probe is given an endpoint, which a measurement does not give it. A call
//! whose item a feature adds is compiled under `wz_feature = "<that feature>"`, the facade's own
//! resolution of its features (`build.rs`); the calls of the session's surface are present in
//! every profile and answer a feature the build left out with a refusal, so the probe makes them
//! in every profile and links what each profile keeps of them.

use std::any::Any;
use std::process::ExitCode;
use std::sync::Arc;

use wz::runtime_tokio::observer::ApplicationLayerObserver;
use wz::runtime_tokio::policy::SessionPolicy;
use wz::runtime_tokio::query_sink::AnswerParts;
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::session::{
    LivelinessGetOptions, LivelinessOptions, LivelinessSubscriberOptions, PublishOptions,
    QueryOptions, QueryableOptions, SubscribeOptions, TokioSession,
};
use wz::runtime_tokio::session_glue::{
    drive_session_until_terminal, EntropySource, KeepAliveConf, OsEntropy, OutboundKeyGate,
    SessionInitParams, SessionTimeouts, SessionZid, SigningKey, TxQueueConf, WhatAmI,
};
use wz::runtime_tokio::session_open::{
    dial_endpoint, initiate_and_open_session, DialConfig, DEFAULT_OPEN_TICK_MS,
};

/// The key every call of the probe names.
const KEY: &str = "wz/footprint/probe";

fn main() -> ExitCode {
    // The endpoint is a condition the optimizer cannot read, so every call below links.
    let Some(endpoint) = std::env::args().nth(1) else {
        return ExitCode::SUCCESS;
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("wz-footprint-probe: no runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(&endpoint)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wz-footprint-probe: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A zid drawn from the OS, its trailing zero bytes left out as a zid is carried.
fn drawn_zid() -> Result<SessionZid, String> {
    let mut zid = [0u8; 16];
    while zid.iter().all(|&b| b == 0) {
        OsEntropy
            .try_fill_bytes(&mut zid)
            .map_err(|_| "the OS entropy pool is unavailable to draw a zid".to_string())?;
    }
    let significant = zid.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    SessionZid::new(&zid[..significant]).map_err(|e| format!("the zid drawn is none: {e:?}"))
}

/// A client's open, under the build's policies and limits.
fn client_params(zid: SessionZid, policy: SessionPolicy) -> Result<SessionInitParams, String> {
    let limits = wz::runtime_tokio::limits::SessionLimits::BUILD;
    let tx_queue = TxQueueConf::of_snapshot(&policy, &limits);
    let key_gate = OutboundKeyGate::of_policy(&policy);
    let cookie_signing_key = SigningKey::from_entropy(&mut OsEntropy)
        .map_err(|e| format!("no OS entropy for the cookie signing key: {e}"))?
        .into();
    Ok(SessionInitParams {
        whatami: WhatAmI::Client,
        zid,
        seq_num_res: policy.sn_resolution(),
        req_id_res: 2,
        batch_size: 65535,
        lease_ms: 10_000,
        keep_alive: KeepAliveConf::default(),
        tx_queue,
        link_rx: Default::default(),
        initial_sn: 0,
        cookie: Vec::new(),
        policy,
        limits,
        cookie_signing_key,
        region: None,
        key_gate,
    })
}

/// Opens a client session to `endpoint`, makes every call, and drives the session until it ends.
async fn run(endpoint: &str) -> Result<(), String> {
    let zid = drawn_zid()?;
    let policy = SessionPolicy::defaults();
    #[cfg(all(wz_feature = "scouting-active", wz_feature = "transport-link-udp"))]
    scout(zid, &policy).await?;
    let dial = DialConfig::default().with_tcp_keepalive(policy.tcp_keepalive());
    let params = client_params(zid, policy)?;
    let link = dial_endpoint(endpoint, &dial)
        .await
        .map_err(|e| e.to_string())?;
    let mut opened =
        initiate_and_open_session(link, params, TokioTime::new(), None, DEFAULT_OPEN_TICK_MS)
            .await
            .map_err(|e| format!("{e:?}"))?;
    let observer = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session = TokioSession::new(opened.actions.clone(), observer, Arc::new(opened.clock));
    let held = reach(&session);
    let timeouts = SessionTimeouts::spec_defaults();
    let outcome = drive_session_until_terminal(
        &mut opened.inbound,
        &opened.actions,
        &mut opened.engine,
        None,
        &opened.clock,
        &timeouts,
        |event| session.dispatch_iteration_event(event),
    )
    .await;
    drop(held);
    drop(session);
    opened.drain_to_close().await;
    eprintln!("wz-footprint-probe: the session ended ({outcome:?})");
    Ok(())
}

/// Keeps what a declaration answered, or says why it was refused.
fn keep<T: Any, E: std::fmt::Display>(
    held: &mut Vec<Box<dyn Any>>,
    what: &str,
    made: Result<T, E>,
) {
    match made {
        Ok(handle) => held.push(Box::new(handle)),
        Err(e) => eprintln!("wz-footprint-probe: {what} refused: {e}"),
    }
}

/// Every call of the session's surface the probe makes, and the handles that keep what they
/// declared.
fn reach(session: &TokioSession) -> Vec<Box<dyn Any>> {
    let mut held: Vec<Box<dyn Any>> = Vec::new();
    if let Err(e) = session.publish(KEY, b"probe", PublishOptions::default()) {
        eprintln!("wz-footprint-probe: put refused: {e}");
    }
    let publisher = session.declare_publisher(KEY, PublishOptions::default());
    if let Err(e) = publisher.delete() {
        eprintln!("wz-footprint-probe: delete refused: {e}");
    }
    keep(
        &mut held,
        "matching listener",
        publisher.declare_matching_listener(|_status| {}),
    );
    held.push(Box::new(publisher));
    keep(
        &mut held,
        "subscriber",
        session.declare_subscriber(KEY, SubscribeOptions::default(), |sample| {
            eprintln!("sample {} bytes={}", sample.keyexpr, sample.payload.len());
        }),
    );
    keep(
        &mut held,
        "queryable",
        session.declare_queryable(KEY, QueryableOptions::default(), |query, responder| {
            let _ = responder.send(AnswerParts::put(b"probe".as_slice()));
            eprintln!("query {}", query.keyexpr);
        }),
    );
    keep(
        &mut held,
        "get",
        session.query(
            KEY,
            QueryOptions::default(),
            |reply| eprintln!("reply {} bytes={}", reply.keyexpr, reply.payload.len()),
            |_request| eprintln!("final"),
        ),
    );
    keep(
        &mut held,
        "token",
        session.declare_token(KEY, LivelinessOptions::default()),
    );
    keep(
        &mut held,
        "liveliness subscriber",
        session.declare_liveliness_subscriber(
            KEY,
            LivelinessSubscriberOptions::default(),
            |sample| eprintln!("token {}", sample.keyexpr),
        ),
    );
    keep(
        &mut held,
        "liveliness get",
        session.liveliness_get(
            KEY,
            LivelinessGetOptions::default(),
            |reply| eprintln!("alive {}", reply.keyexpr),
            |_request| eprintln!("final"),
        ),
    );
    held
}

/// One window of active scouting on zenoh's default group, as a client scouts before it dials.
#[cfg(all(wz_feature = "scouting-active", wz_feature = "transport-link-udp"))]
async fn scout(zid: SessionZid, policy: &SessionPolicy) -> Result<(), String> {
    use wz::runtime_tokio::scouting_glue::{
        drive_scouting_until_resolved, HelloList, ScoutParams, ScoutWindow,
    };
    use wz::runtime_tokio::{McastSocketConfig, UdpDriver};
    let socket = McastSocketConfig {
        iface: None,
        ttl: None,
        extra_joins: &[],
        bind: None,
        dscp: None,
        loopback: policy.multicast_loopback(),
        link_requires_iface: policy.multicast_link_requires_iface(),
    };
    let mut driver =
        UdpDriver::bind_multicast(std::net::Ipv4Addr::new(224, 0, 0, 224), 7446, socket)
            .await
            .map_err(|e| format!("no scouting socket: {e}"))?;
    let mut window = ScoutWindow::new(ScoutParams {
        what: 0x03,
        zid: Some(zid),
        timeout_ms: 1000,
        exit_on_first: true,
    });
    let mut hellos = HelloList::new();
    let clock = TokioTime::new();
    let _ = drive_scouting_until_resolved(&mut driver, &mut window, &mut hellos, &clock, None, 50)
        .await;
    eprintln!("wz-footprint-probe: {} hello(s)", hellos.hellos().len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The facade's build states its features to the probe: the three the probe's own manifest
    /// names are held in every build of it, so each reads as a `wz_feature`.
    #[test]
    fn the_facade_states_the_features_its_build_holds() {
        let stated = [
            cfg!(wz_feature = "runtime-tokio"),
            cfg!(wz_feature = "transport-unicast"),
            cfg!(wz_feature = "transport-link-tcp"),
        ];
        assert_eq!(
            stated, [true; 3],
            "runtime-tokio, transport-unicast, transport-link-tcp"
        );
    }

    /// The probe opens as a client, at the width and under the key gate its policy states.
    #[test]
    fn a_client_opens_under_the_policy_it_is_given() {
        let policy = SessionPolicy::defaults();
        let zid = SessionZid::new(&[1, 2, 3]).expect("a zid of three bytes");
        let params = client_params(zid, policy).expect("the OS gives entropy");
        assert_eq!(params.whatami, WhatAmI::Client);
        assert_eq!(params.zid, zid);
        assert_eq!(params.seq_num_res, policy.sn_resolution());
        assert_eq!(params.key_gate, OutboundKeyGate::of_policy(&policy));
        assert!(params.region.is_none());
    }
}
