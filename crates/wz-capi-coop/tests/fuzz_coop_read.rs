// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The fuzz target of the engine's read (`crates/wz-fuzz/coop-engine`), run on the inputs that
//! once failed, so a change that breaks the target's harness or brings a failure back is red where
//! it is made and not on the night's fuzzing.

#![cfg(all(feature = "queryable", feature = "runtime-plan"))]

use wz_fuzz_ingress_common::CountingAlloc;

#[path = "../../wz-fuzz/coop-engine/fuzz_targets/coop_read/fed.rs"]
mod fed;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// The empty input: a session opens over the far end's handshake and reads nothing. Turned red by
/// a harness whose link or config the engine no longer opens on, which fails every input alike, as
/// its link in a cell of the engine's table did.
#[test]
fn the_empty_input_opens_the_session() {
    fed::read(&[]);
}
