// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config states, written once as constant bytes (`zext_open_table_t`), and a config stated
//! again from them: a program that opens its sessions from such a table reads no config text.
//!
//! A table holds what a config *states* and nothing it leaves unsaid, so it is a statement and not a
//! verdict: the open judges what is stated again of it by the body `z_open` judges a config by, and
//! what it leaves unsaid takes the defaults of the library that opens it. It is therefore opened by
//! every library that knows what it states, whichever made it. For that each thing it states goes under
//! a name or a number that is never given to anything else: a policy, a limit and a profile under the
//! id the declaration keeps for good (`retired_policy` and `retired_limit` of
//! `deploy/wz-config.toml`), a key under zenoh-pico's own number, and every other thing in a part of
//! the list below, whose number stays its own ([`frame::Part`]). A part marked as one that may not be
//! passed over is refused by name where the library does not know it, the rule of protocol buffers'
//! field numbers with COSE's `crit` (RFC 9052, section 3.1).
//!
//! The bytes are little-endian on every target, hold no address, and lie at a multiple of 4.
//!
//! What differs from one device to the next is not in the table: a text of it may name a value the
//! device brings to the open ([`values`]).

pub mod door;
#[cfg(test)]
mod format_2;
pub(crate) mod frame;
mod state;
#[cfg(test)]
mod tests;
#[cfg(feature = "open-table-tool")]
mod text;
#[cfg(feature = "open-table-tool")]
#[doc(hidden)]
pub mod tool;
pub(crate) mod values;
#[cfg(feature = "open-table-tool")]
mod write;

use crate::result::{ZResult, Z_OK};

/// `code`, what stating one thing of a config came to.
fn taken(code: ZResult) -> Result<(), ZResult> {
    match code {
        Z_OK => Ok(()),
        refused => Err(refused),
    }
}
