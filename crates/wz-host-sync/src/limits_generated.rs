// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// GENERATED from deploy/wz-config.toml by scripts/lib/wz_config.py --emit rust-limits:wz-host-sync.
// Do not edit: `wz_config.py --check` fails when this file is stale.

//! The value of each limit this crate sizes storage by, as its code reads it: the number the
//! build's environment states as `WZ_LIMIT_<NAME>`, or the declared default when it states
//! none. The session core reads the same declaration (`caps.rs`).

use super::limit;

/// The default of a limit in a zenoh preset's build (`zenoh_build`, `zenoh_preset`):
/// `zenoh` in this crate built with `limits-zenoh`, else the declared `own`.
const fn zenoh_or(zenoh: usize, own: usize) -> usize {
    if cfg!(feature = "limits-zenoh") {
        zenoh
    } else {
        own
    }
}

// A zenoh preset's build (`limits-zenoh`, the zenoh-c ABI's `os-host`) takes its
// `zenoh_preset` value: upstream has no such bound.
pub(super) const HOST_THREADS: usize =
    limit(option_env!("WZ_LIMIT_HOST_THREADS"), zenoh_or(1024, 64));
