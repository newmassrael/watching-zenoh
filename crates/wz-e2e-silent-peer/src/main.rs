// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that is up and never answers: one queryable on every key, whose callback keeps each query
//! it is handed and never lets go of it. A kept query is owed its answer, so no reply and no Final
//! goes back, and only the asker's own timeout ends its get.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{ListenerAsk, QueryRow, QueryableSink, SessionApi, WireKey};
use wz_e2e_harness::wz_session_core::locality::Locality;
use wz_e2e_harness::wz_session_core::query_sink::QueryRef;
use wz_e2e_harness::{run, Endpoint, EngineHold};

const BINARY: &str = "wz-e2e-silent-peer";

fn main() -> ExitCode {
    let Some(listen) = parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-silent-peer --listen <ADDR>");
        return ExitCode::FAILURE;
    };

    run(
        BINARY,
        Endpoint::Listen(listen),
        |engine| {
            let keeping = EngineHold::weak(engine);
            let sink = QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow, _| {
                let Some(engine) = keeping.hold() else {
                    return;
                };
                let kept = SessionApi::keep_query(&*engine, row);
                // A query it could not keep would be ended as this returns, and the test it stands
                // in would read a reply that ended early as a timeout that came early.
                assert!(
                    matches!(kept, Ok(Some(_))),
                    "{BINARY}: a query was not kept: {kept:?}"
                );
                log::info!("{BINARY}: QUERY KEPT keyexpr='{}'", query.keyexpr);
            });
            engine
                .declare_entity_on_wire(
                    "**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::queryable(Locality::Any, false, false, sink),
                )
                .map(drop)
                .map_err(|e| io::Error::other(format!("the queryable was refused: {e:?}")))
        },
        |_| Ok(()),
    )
}

/// `--listen <ADDR>` and nothing else: a peer that answers nothing has nothing more to be told.
fn parse(mut args: impl Iterator<Item = String>) -> Option<String> {
    match (args.next()?.as_str(), args.next(), args.next()) {
        ("--listen", Some(at), None) => Some(at),
        _ => None,
    }
}
