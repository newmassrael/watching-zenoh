// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Publishes one Put on a literal key expression to a foreign zenoh-pico `z_sub` client.
//!
//! The Put goes out in the first turn that finds the peer's subscriber declared: before that it
//! would reach nobody, and after it one is enough.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;

use wz_e2e_harness::wz_capi_port::{FilterPlane, WireKey};
use wz_e2e_harness::wz_session_core::locality::Locality;
use wz_e2e_harness::wz_session_core::publish_options::PublishOptions;
use wz_e2e_harness::{run, Endpoint};

const BINARY: &str = "wz-e2e-pubsub";

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!("usage: wz-e2e-pubsub --listen <ADDR> --publish <KEY> --value <VALUE>");
        return ExitCode::FAILURE;
    };
    let CliArgs {
        listen,
        publish_key,
        value,
    } = args;

    let mut published = false;
    run(
        BINARY,
        Endpoint::Listen(listen),
        |_| Ok(()),
        move |engine| {
            if published {
                return Ok(());
            }
            match engine.matching_status(FilterPlane::Subscribers, &publish_key, Locality::Remote) {
                Some(true) => {}
                Some(false) => return Ok(()),
                None => return Err(io::Error::other("the session reads no peer's subscribers")),
            }
            engine
                .publish_on_wire_all(
                    &publish_key,
                    &WireKey::literal(),
                    value.as_bytes(),
                    &PublishOptions::put(),
                )
                .map_err(|e| io::Error::other(format!("the Put was refused: {e:?}")))?;
            published = true;
            log::info!(
                "{BINARY}: PUBLISHER EMITTED keyexpr='{publish_key}' payload_len={}",
                value.len()
            );
            Ok(())
        },
    )
}

/// Parsed `--listen / --publish / --value` triple. All three are
/// mandatory; this binary has exactly one mode.
struct CliArgs {
    listen: String,
    publish_key: String,
    value: String,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut listen = None;
        let mut publish_key = None;
        let mut value = None;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--listen" => listen = args.next(),
                "--publish" => publish_key = args.next(),
                "--value" => value = args.next(),
                _ => return None,
            }
        }
        Some(Self {
            listen: listen?,
            publish_key: publish_key?,
            value: value?,
        })
    }
}
