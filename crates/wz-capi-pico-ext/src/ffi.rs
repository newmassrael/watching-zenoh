// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The boundary helpers of the doors built apart from the core: the core's own (`ffi/boundary.rs`),
//! compiled here for this library, and with `call-cause` the four that tell the core's record why a
//! call failed (`core_view::told`).

#[path = "../../wz-capi-pico/src/ffi/boundary.rs"]
mod boundary;
#[cfg(feature = "call-cause")]
pub(crate) use crate::core_view::told::{aside, guarded, short_storage, step};
#[cfg(not(feature = "call-cause"))]
pub(crate) use boundary::{aside, guarded, short_storage, step};
// Named by the doors that read one value, which a build may have none of.
#[allow(unused_imports)]
pub(crate) use boundary::value_into;
pub(crate) use boundary::{catch, guard_val, size_into, SendPtr};
