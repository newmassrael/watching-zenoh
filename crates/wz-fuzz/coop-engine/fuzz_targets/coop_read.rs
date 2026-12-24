// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine behind the C ABI, opened over a link the harness holds and read as a C
//! program reads it: [`fed`] states the input and what it is held to.

#![no_main]

use libfuzzer_sys::fuzz_target;
use wz_host_test_support::fed_input::CountingAlloc;

#[path = "../../../wz-capi-coop/tests/support/coop_read.rs"]
mod fed;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fuzz_target!(|data: &[u8]| fed::read(data));
