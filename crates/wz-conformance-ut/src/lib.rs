// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The common part of the upper tester of the zenoh conformance test suite.
//!
//! In the coordinated test method (ISO/IEC 9646-2) a lower tester drives the implementation's
//! wire and commands an upper tester above the implementation's API over the test management
//! protocol (`conformance/suite/tmp.toml`). The upper tester gives no verdict and counts nothing;
//! what it must do is the same above every implementation, so it is written once here, and an
//! adapter maps the abstract service primitives to one API family.
//!
//! - [`executor`]: the answer to each message of the lower tester, and an [`executor::Adapter`]
//!   that calls one API family.
//! - [`sequence`]: every command is carried out at most once, and one sent again is answered with
//!   the confirm it had.
//! - [`handle`]: the upper tester names the entities a command makes, and never names two alike.
//! - [`tmp`]: the protocol's messages, read and written by the codecs SCE generates.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

extern crate alloc;

pub mod executor;
pub mod handle;
pub mod sequence;
pub mod tmp;
