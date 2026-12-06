// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `delete`: delete `key` once.

use wz::runtime_tokio::sample::SampleKind;

use crate::sessions_driver::port::both_engines;
use crate::sessions_driver::{Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

pub(crate) static ROLE: RoleDef = RoleDef::played_by(
    "delete",
    &[KeyDef::required("key", KeyKind::Keyexpr)],
    both_engines!(run),
);

async fn run<S: DriverSession>(ctx: Ctx<S>) {
    ctx.emit(&ctx.text("key"), SampleKind::Del, &[]);
}
