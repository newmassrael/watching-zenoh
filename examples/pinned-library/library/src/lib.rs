// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pico C library under this repository's name: the exports are `wz-capi-pico`'s, and what a
//! library without `std` needs from its last crate is the ABI crate's macro.

#![cfg_attr(panic = "abort", no_std)]

extern crate abi;

#[cfg(panic = "abort")]
abi::c_library_runtime!();
