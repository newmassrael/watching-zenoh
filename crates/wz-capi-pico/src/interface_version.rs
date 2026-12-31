// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The version of the extension interface (`crate::ext_interface`): the one the core answers, and the
//! one the doors of the additional features are built against; and the roles the doors have the core
//! run a call in. Constants only, compiled into both libraries, so each is built with the values of
//! the tree it is built from.

/// The major version of this interface.
pub const ZEXT_INTERFACE_MAJOR: u16 = 3;
/// The minor version of this interface.
pub const ZEXT_INTERFACE_MINOR: u16 = 0;

/// The role of a call `zext_interface_call` runs.
pub type zext_interface_call_role_t = u8;
/// The body is a call the program made.
pub const ZEXT_INTERFACE_CALL_PROGRAM: zext_interface_call_role_t = 0;
/// The body is a step of the program's call.
pub const ZEXT_INTERFACE_CALL_STEP: zext_interface_call_role_t = 1;
/// The body is a call whose answer is not the program's.
pub const ZEXT_INTERFACE_CALL_ASIDE: zext_interface_call_role_t = 2;
