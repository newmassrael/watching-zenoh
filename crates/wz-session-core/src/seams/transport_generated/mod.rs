// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seam `transport_seam` and the documents it imports, as `sce-codegen generate` writes
//! them with the limit the deployment builds the seam with, then formatted by rustfmt:
//!
//! `sce-codegen generate -l rust --with-imports --limit frame_max=2048 -o
//! crates/wz-session-core/src/seams/transport_generated
//! sources/session/proposed/transport_seam.scxml`
//!
//! Each unit names the others as siblings (`super::tx_result`), so they share this parent, and
//! the limit enters the source-hash of every unit written, so this tree is one generation and is
//! not shared with the session seam's.

pub mod init_outcome;
pub mod link_tx;
pub mod transport_seam;
pub mod tx_result;
