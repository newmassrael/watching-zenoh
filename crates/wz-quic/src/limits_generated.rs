// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// GENERATED from deploy/wz-config.toml by scripts/lib/wz_config.py --emit rust-limits:wz-quic.
// Do not edit: `wz_config.py --check` fails when this file is stale.

//! The value of each limit this crate sizes storage by, as its code reads it: the number the
//! build's environment states as `WZ_LIMIT_<NAME>`, or the declared default when it states
//! none. The session core reads the same declaration (`caps.rs`).

use super::limit;

pub(super) const QUIC_SENT_ROWS: usize = limit(option_env!("WZ_LIMIT_QUIC_SENT_ROWS"), 16);
pub(super) const QUIC_RANGE_ROWS: usize = limit(option_env!("WZ_LIMIT_QUIC_RANGE_ROWS"), 4);
pub(super) const QUIC_SEND_RING_BYTES: usize =
    limit(option_env!("WZ_LIMIT_QUIC_SEND_RING_BYTES"), 2920);
pub(super) const QUIC_RECEIVE_RING_BYTES: usize =
    limit(option_env!("WZ_LIMIT_QUIC_RECEIVE_RING_BYTES"), 3072);
