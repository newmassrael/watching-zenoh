// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Declares one liveliness token, which the session answers a foreign zenoh-pico
//! `z_get_liveliness` with. The declaration stands before the first message of the peer is read, so
//! a peer that asks once is answered with it.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{ListenerAsk, WireKey};
use wz_e2e_harness::{run, Endpoint};

const BINARY: &str = "wz-e2e-liveliness-token";

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-liveliness-token --listen <ADDR> --token <KEY>");
        return ExitCode::FAILURE;
    };
    let CliArgs { listen, token_key } = args;

    run(
        BINARY,
        Endpoint::Listen(listen),
        move |engine| {
            engine
                .declare_entity_on_wire(
                    &token_key,
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .map_err(|e| io::Error::other(format!("the token was refused: {e:?}")))?;
            log::info!("{BINARY}: DECLARED TOKEN keyexpr='{token_key}'");
            Ok(())
        },
        |_| Ok(()),
    )
}

/// Parsed `--listen / --token` pair. Both are mandatory; this binary has
/// exactly one mode.
struct CliArgs {
    listen: String,
    token_key: String,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut listen = None;
        let mut token_key = None;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--listen" => listen = args.next(),
                "--token" => token_key = args.next(),
                _ => return None,
            }
        }
        Some(Self {
            listen: listen?,
            token_key: token_key?,
        })
    }
}
