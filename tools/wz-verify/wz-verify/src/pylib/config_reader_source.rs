// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the configuration reader's source is, from `scripts/lib/config_reader_source.py`: the one
//! path every gate that reads it names, so a move of the file is one line here and one there.

/// The reader's source, relative to the repository's root, as a literal: `concat!` takes it where
/// a reason text names the file.
macro_rules! zenoh_config_rs {
    () => {
        "crates/wz-open-plan/src/zenoh_config.rs"
    };
}
pub(crate) use zenoh_config_rs;

/// The reader's source, relative to the repository's root.
pub const ZENOH_CONFIG_RS: &str = zenoh_config_rs!();
