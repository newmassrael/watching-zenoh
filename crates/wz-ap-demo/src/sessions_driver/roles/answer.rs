// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `answer`: hold a queryable on `key` that answers every query with `reply`.

use crate::sessions_driver::port::both_engines;
use crate::sessions_driver::{Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

pub(crate) static ROLE: RoleDef = RoleDef::played_by(
    "answer",
    &[
        KeyDef::required("key", KeyKind::Keyexpr),
        KeyDef::required("reply", KeyKind::Text),
    ],
    both_engines!(run),
);

async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let key = ctx.text("key");
    let reply = ctx.text("reply");
    let say = ctx.say.clone();
    let bytes = reply.len();
    let declared = ctx.session.answer(&key, reply.into_bytes(), move |asked| {
        say.line(&format!("replied key={asked} bytes={bytes}"));
    });
    match declared {
        Ok(_held) => {
            ctx.say.line(&format!("declared key={key}"));
            ctx.hold().await;
        }
        Err(e) => ctx.say.line(&format!("refused key={key}: {e}")),
    }
}
