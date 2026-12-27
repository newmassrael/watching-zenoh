// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sees a foreign zenoh-pico `z_sub` declare its subscriber: a declaration watch on the peers'
//! subscribers, which logs each as it is declared and sends nothing.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{DeclWatchSink, SessionApi};
use wz_e2e_harness::wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};
use wz_e2e_harness::{run, Endpoint};

const BINARY: &str = "wz-e2e-declare-observer";

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-declare-observer --listen <ADDR> --observe <KEY>");
        return ExitCode::FAILURE;
    };
    let CliArgs {
        listen,
        observe_key,
    } = args;

    run(
        BINARY,
        Endpoint::Listen(listen),
        move |engine| {
            let sink = DeclWatchSink::shared(move |event| {
                if let DeclWatchEvent::Declared { id, keyexpr, .. } = event {
                    log::info!(
                        "{BINARY}: REMOTE SUBSCRIBER DECLARED observe='{observe_key}' \
                         keyexpr='{keyexpr}' sub_id={id}"
                    );
                }
            });
            SessionApi::declare_decl_watch(
                &**engine,
                DeclPlane::Subscribers,
                DeclWatchKey { keyexpr: None },
                sink,
            )
            .map(drop)
            .map_err(|e| io::Error::other(format!("the watch was refused: {e:?}")))
        },
        |_| Ok(()),
    )
}

/// Parsed `--listen / --observe` pair. Both are mandatory; this binary
/// has exactly one mode. `--observe` names the witness's lines alone: the
/// watch tells every subscriber the peer declares, whatever its key.
struct CliArgs {
    listen: String,
    observe_key: String,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut listen = None;
        let mut observe_key = None;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--listen" => listen = args.next(),
                "--observe" => observe_key = args.next(),
                _ => return None,
            }
        }
        Some(Self {
            listen: listen?,
            observe_key: observe_key?,
        })
    }
}
