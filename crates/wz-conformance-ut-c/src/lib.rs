// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The upper tester of the zenoh conformance test suite for an implementation a C program calls.
//!
//! The rules of the test management protocol are `wz-conformance-ut`'s; this crate runs them on a
//! host above a program of the implementation's API family, which supplies one C function per
//! abstract service primitive (`include/wz_conformance_ut.h`) and is linked against the library
//! under test. The library is then the artifact a deployer links, and this crate links none of it.
//!
//! - [`adapter`]: the adapter whose calls are the program's functions, and the functions its
//!   callbacks report through.
//! - [`observer`]: what the callbacks report, queued by the upper tester's clock until its thread
//!   indicates it, and counted when the queue cannot hold it.
//! - [`frame`]: the protocol's frames on a stream.
//! - [`serve`]: one connection of the lower tester answered, and what listens for it:
//!   `wzut_serve`, which the C program calls, and [`serve::listen_and_serve`] for a program whose
//!   adapter is of a Rust API (`conformance/ut-zenoh`).

#[cfg(test)]
use wz_test_panics as _;

pub mod adapter;
pub mod frame;
pub mod observer;
pub mod serve;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod pico_program;
