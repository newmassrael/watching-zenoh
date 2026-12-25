// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the two programs of the xtask share: the codec set a generation reads and writes
//! (`codec_set`), and, with the `forge` feature, the generation itself (`forge`), the one
//! module that links SCE's library (`sce-build`) and libxml2 under it.
//!
//! `xtask` regenerates `out/**`. Built with `forge` it generates the codecs in its own process;
//! built without, it hands the set to `codec-gen` (`src/bin/codec_gen.rs`), which is `forge`
//! alone. SCE's library is most of what the xtask takes to compile and moves only with the SCE
//! pin, while the lists of `main.rs` move with every document, so each program is built and kept
//! for what it is compiled from (`scripts/build-xtask.sh`), the xtask without the library, and
//! `scripts/regen-codegen.sh` runs the two.

pub mod codec_set;
#[cfg(feature = "forge")]
pub mod forge;
