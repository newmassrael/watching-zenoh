// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Hears a foreign zenoh-pico `z_liveliness` declare its token: one liveliness subscriber whose
//! callback logs each token that comes alive (PUT) and each that goes (DELETE).

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{ListenerAsk, LivelinessSink, WireKey};
use wz_e2e_harness::wz_session_core::declare::liveliness_sample::{
    LivelinessSample, LivelinessSampleKind,
};
use wz_e2e_harness::{run, Endpoint};

const BINARY: &str = "wz-e2e-liveliness";

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-liveliness --listen <ADDR> --subscribe <KEY>");
        return ExitCode::FAILURE;
    };
    let CliArgs {
        listen,
        subscribe_key,
    } = args;

    run(
        BINARY,
        Endpoint::Listen(listen),
        move |engine| {
            let filter = subscribe_key.clone();
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let kind = match sample.kind {
                    LivelinessSampleKind::Put => "PUT",
                    LivelinessSampleKind::Delete => "DELETE",
                };
                log::info!(
                    "{BINARY}: LIVELINESS SAMPLE {kind} filter='{filter}' keyexpr='{}' \
                     token_id={}",
                    sample.keyexpr,
                    sample.token_id,
                );
            });
            // With history: the peer's token may stand before the subscriber's Interest reaches it.
            engine
                .declare_entity_on_wire(
                    &subscribe_key,
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(true, sink),
                )
                .map(drop)
                .map_err(|e| {
                    io::Error::other(format!("the liveliness subscriber was refused: {e:?}"))
                })
        },
        |_| Ok(()),
    )
}

/// Parsed `--listen / --subscribe` pair. Both are mandatory; this binary
/// has exactly one mode.
struct CliArgs {
    listen: String,
    subscribe_key: String,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut listen = None;
        let mut subscribe_key = None;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--listen" => listen = args.next(),
                "--subscribe" => subscribe_key = args.next(),
                _ => return None,
            }
        }
        Some(Self {
            listen: listen?,
            subscribe_key: subscribe_key?,
        })
    }
}
