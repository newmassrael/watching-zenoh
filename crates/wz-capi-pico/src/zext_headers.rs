// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The headers of this crate's own doors (`zext.h` and its `zext/`), as this crate's tests read
//! them: every path to them is written here, so a test names a header and not where it lives.

use std::path::PathBuf;

/// The directory a C program includes the headers from.
pub(crate) fn include() -> PathBuf {
    wz_codegen_build::data_dir("crates/wz-capi-port/include")
}

/// The text of `zext/version.h`.
pub(crate) const VERSION_H: &str = include_str!("../../wz-capi-port/include/zext/version.h");

/// The text of `zext/revision.h`, which `zext/version.h` includes: the numbers, generated from the
/// register of the ABI as this crate's are.
pub(crate) const REVISION_H: &str = include_str!("../../wz-capi-port/include/zext/revision.h");

/// The text of `zext/transport.h`.
#[cfg(feature = "app-transport")]
pub(crate) const TRANSPORT_H: &str = include_str!("../../wz-capi-port/include/zext/transport.h");

/// The text of `zext/handles.h`.
#[cfg(feature = "time-base")]
pub(crate) const HANDLES_H: &str = include_str!("../../wz-capi-port/include/zext/handles.h");
