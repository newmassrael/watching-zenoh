// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The boundary helpers of the doors built apart from the core: the core's own (`ffi/boundary.rs`),
//! compiled here for this library, and with `call-cause` the four that tell the core's record why a
//! call failed (`ffi/told.rs`).

#[path = "../../wz-capi-pico/src/ffi/boundary.rs"]
mod boundary;
#[cfg(feature = "call-cause")]
mod told;
#[cfg(not(feature = "call-cause"))]
pub(crate) use boundary::{aside, guarded, short_storage, step};
pub(crate) use boundary::{catch, guard_val, size_into, SendPtr};
#[cfg(feature = "call-cause")]
pub(crate) use told::{aside, guarded, short_storage, step};
