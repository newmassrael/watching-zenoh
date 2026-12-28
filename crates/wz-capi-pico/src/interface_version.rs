// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The version of the extension interface (`crate::ext_interface`): the one the core answers, and the
//! one the doors of the additional features are built against. Constants only, compiled into both
//! libraries, so each is built with the version of the tree it is built from.

/// The major version of this interface.
pub const ZEXT_INTERFACE_MAJOR: u16 = 1;
/// The minor version of this interface.
pub const ZEXT_INTERFACE_MINOR: u16 = 12;
