// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the headers of the `zext_*` doors are: a file of its own, which the doors' library
//! compiles for its tests as this crate does for its own.

use std::path::PathBuf;

/// The directory a C program includes the headers from.
pub(crate) fn include() -> PathBuf {
    wz_codegen_build::data_dir("crates/wz-capi-port/include")
}
