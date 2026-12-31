// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number a session draws for its life.

use super::draw_life;
use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

/// Draws the bytes it holds, or none.
struct Draws(Option<[u8; 4]>);

impl EntropySource for Draws {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        let drawn = self.0.ok_or(EntropyUnavailable)?;
        buf.copy_from_slice(&drawn);
        Ok(())
    }
}

/// A life is the number drawn for it, but for 0, which says none: a session that drew it says another.
/// One that could draw nothing is of no life, so it is not opened. Turned red by a 0 let through, or by a
/// number made up where none was drawn.
#[test]
fn a_life_is_the_number_drawn_and_never_0() {
    for (drawn, life) in [
        ([0; 4], 1),
        ([1, 0, 0, 0], 1),
        ([0xf0, 0xde, 0xbc, 0x9a], 0x9abc_def0),
        ([0xff; 4], u32::MAX),
    ] {
        assert_eq!(draw_life(&mut Draws(Some(drawn))), Ok(life));
    }
    assert_eq!(draw_life(&mut Draws(None)), Err(EntropyUnavailable));
}
