// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `subscribe`: hold a subscriber on `key`, printing each sample.

use crate::sessions_driver::port::both_engines;
use crate::sessions_driver::{Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

pub(crate) static ROLE: RoleDef = RoleDef::played_by(
    "subscribe",
    &[KeyDef::required("key", KeyKind::Keyexpr)],
    both_engines!(run),
);

async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let key = ctx.text("key");
    let say = ctx.say.clone();
    let declared = ctx.session.subscribe(&key, move |sample| {
        say.line(&format!(
            "sample key={} kind={:?} bytes={}",
            sample.key,
            sample.kind,
            sample.payload.len()
        ));
    });
    match declared {
        Ok(_held) => {
            ctx.say.line(&format!("declared key={key}"));
            ctx.hold().await;
        }
        Err(e) => ctx.say.line(&format!("refused key={key}: {e}")),
    }
}
