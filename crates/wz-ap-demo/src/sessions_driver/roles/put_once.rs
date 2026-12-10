// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `put`: put `payload` under `key` once.
//!
//! The file is not called `put.rs` because a citation of that name in the store
//! already means the C ABI's `put.rs`, and a second tracked file of the name
//! would make every such citation ambiguous.

use wz::runtime_tokio::sample::SampleKind;

use crate::sessions_driver::port::both_engines;
use crate::sessions_driver::{Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

pub(crate) static ROLE: RoleDef = RoleDef::played_by(
    "put",
    &[
        KeyDef::required("key", KeyKind::Keyexpr),
        KeyDef::required("payload", KeyKind::Text),
    ],
    both_engines!(run),
);

async fn run<S: DriverSession>(ctx: Ctx<S>) {
    ctx.emit(
        &ctx.text("key"),
        SampleKind::Put,
        ctx.text("payload").as_bytes(),
    );
}
