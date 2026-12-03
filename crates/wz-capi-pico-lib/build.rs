// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pico C library's link: its SONAME, on an MSVC target linked by the toolchain's own linker the
//! import libraries of the system libraries its graph names, on an MSVC target the DLL's version
//! resource, and a link again when a linker script or the ABI crate's revision changes
//! (`wz_cdylib_build::emit_pico_library`, the build script a repository that pins wz and builds its
//! own library over the ABI crate calls too).

fn main() {
    wz_cdylib_build::emit_pico_library("wz_capi_pico");
}
