// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The library's SONAME.

fn main() {
    wz_cdylib_build::emit_c_library("wz_open_table");
}
