// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seam `session_seam` and the enumeration it imports, as `sce-codegen generate` writes
//! them, then formatted by rustfmt:
//!
//! `sce-codegen generate -l rust --with-imports -o crates/wz-session-core/src/seams/session_generated
//! sources/session/proposed/session_seam.scxml`

pub mod init_outcome;
pub mod session_seam;
