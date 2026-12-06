// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `get`: ask `key` once and print each reply, waiting at most `timeout_ms`.

use crate::sessions_driver::port::both_engines;
use crate::sessions_driver::{Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

/// How long a `get` waits for its replies when the document names no timeout.
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 3_000;

pub(crate) static ROLE: RoleDef = RoleDef::played_by(
    "get",
    &[
        KeyDef::required("key", KeyKind::Keyexpr),
        KeyDef::defaulted("timeout_ms", KeyKind::Millis, DEFAULT_TIMEOUT_MS),
    ],
    both_engines!(run),
);

async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let key = ctx.text("key");
    let (replies, finals) = (ctx.say.clone(), ctx.say.clone());
    let asked = ctx.session.ask(
        &key,
        ctx.int("timeout_ms").unwrap_or(DEFAULT_TIMEOUT_MS),
        move |reply| {
            replies.line(&format!(
                "reply key={} kind={:?} bytes={}",
                reply.key,
                reply.kind,
                reply.payload.len()
            ));
        },
        move || finals.line("final"),
    );
    match asked {
        Ok(_held) => {
            ctx.say.line(&format!("asked key={key}"));
            ctx.hold().await;
        }
        Err(e) => ctx.say.line(&format!("refused key={key}: {e}")),
    }
}
