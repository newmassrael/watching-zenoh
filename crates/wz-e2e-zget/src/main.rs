// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Asks one query a foreign zenoh-pico `z_queryable` answers, and logs each reply and the get's
//! end.
//!
//! The query goes out in the first turn that finds the peer's queryable declared: before that
//! nobody would answer it, and after it one is enough.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{FilterPlane, GetOf, GetOrder, ReplyCallback, WireKey};
use wz_e2e_harness::wz_session_core::locality::Locality;
use wz_e2e_harness::wz_session_core::query_options::QueryOptions;
use wz_e2e_harness::wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_e2e_harness::{run, Endpoint};

const BINARY: &str = "wz-e2e-zget";

/// Logs the get's end: the engine lets go of the callback that holds it once the get is over.
struct Final(String);

impl Drop for Final {
    fn drop(&mut self) {
        log::info!("{BINARY}: ZGET FINAL RECEIVED keyexpr='{}'", self.0);
    }
}

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-zget --listen <ADDR> --query <KEY>");
        return ExitCode::FAILURE;
    };
    let CliArgs { listen, query_key } = args;

    let mut asked = false;
    run(
        BINARY,
        Endpoint::Listen(listen),
        |_| Ok(()),
        move |engine| {
            if asked {
                return Ok(());
            }
            let queryables = FilterPlane::Queryables {
                complete_required: false,
            };
            match engine.matching_status(queryables, &query_key, Locality::Remote) {
                Some(true) => {}
                Some(false) => return Ok(()),
                None => return Err(io::Error::other("the session reads no peer's queryables")),
            }
            let end = Final(query_key.clone());
            engine
                .issue_get(
                    &GetOrder::plain(
                        &query_key,
                        &WireKey::literal(),
                        GetOf::Query(QueryOptions::get().ask()),
                    ),
                    None,
                    ReplyCallback::shared(move |reply| {
                        let _until_the_get_ends = &end;
                        log_reply(reply);
                    }),
                )
                .map_err(|e| io::Error::other(format!("the get was refused: {e:?}")))?;
            asked = true;
            log::info!("{BINARY}: GET ISSUED keyexpr='{query_key}'");
            Ok(())
        },
    )
}

fn log_reply(reply: &ReplyRef<'_>) {
    let payload = reply.payload.to_vec();
    let payload = String::from_utf8_lossy(&payload);
    let body = match reply.kind {
        ReplyKind::Put => format!("Put payload={payload:?}"),
        ReplyKind::Del => String::from("Del"),
        ReplyKind::Err => format!("Err payload={payload:?}"),
    };
    log::info!(
        "{BINARY}: ZGET REPLY RECEIVED rid={} keyexpr='{}' body={body}",
        reply.rid,
        reply.keyexpr,
    );
}

/// Parsed `--listen / --query` pair. Both are mandatory; this binary has
/// exactly one mode.
struct CliArgs {
    listen: String,
    query_key: String,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut listen = None;
        let mut query_key = None;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--listen" => listen = args.next(),
                "--query" => query_key = args.next(),
                _ => return None,
            }
        }
        Some(Self {
            listen: listen?,
            query_key: query_key?,
        })
    }
}
