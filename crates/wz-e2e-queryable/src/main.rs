// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Answers a foreign zenoh-pico `z_get`: one queryable whose callback answers each query with one
//! Put, the engine ending the reply chain as the callback returns.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{ListenerAsk, QueryRow, QueryableSink, SessionApi, WireKey};
use wz_e2e_harness::wz_session_core::locality::Locality;
use wz_e2e_harness::wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyFrom};
use wz_e2e_harness::{run, Endpoint, EngineHold};

const BINARY: &str = "wz-e2e-queryable";

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-queryable --listen <ADDR> --queryable <KEY> --reply <VALUE>");
        return ExitCode::FAILURE;
    };
    let CliArgs {
        listen,
        queryable_key,
        reply,
    } = args;

    run(
        BINARY,
        Endpoint::Listen(listen),
        move |engine| {
            // Held weakly: the engine holds the callback, so a callback that held the engine would
            // keep both.
            let answering = EngineHold::weak(engine);
            let pattern = queryable_key.clone();
            let sink = QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow, _| {
                let Some(engine) = answering.hold() else {
                    return;
                };
                let answer = AnswerParts::keyed(query.keyexpr, reply.as_bytes());
                match SessionApi::reply_query(
                    &*engine,
                    row,
                    query.keyexpr,
                    &(&answer).into(),
                    ReplyFrom::default(),
                ) {
                    Ok(()) => log::info!(
                        "{BINARY}: QUERYABLE FIRED pattern='{pattern}' rid={} keyexpr='{}' \
                         reply='{reply}'",
                        query.rid,
                        query.keyexpr,
                    ),
                    Err(refused) => {
                        log::error!("{BINARY}: the reply was refused: {refused:?}");
                    }
                }
            });
            engine
                .declare_entity_on_wire(
                    &queryable_key,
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

/// Parsed `--listen / --queryable / --reply` triple. All three are
/// mandatory; this binary has exactly one mode.
struct CliArgs {
    listen: String,
    queryable_key: String,
    reply: String,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut listen = None;
        let mut queryable_key = None;
        let mut reply = None;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--listen" => listen = args.next(),
                "--queryable" => queryable_key = args.next(),
                "--reply" => reply = args.next(),
                _ => return None,
            }
        }
        Some(Self {
            listen: listen?,
            queryable_key: queryable_key?,
            reply: reply?,
        })
    }
}
