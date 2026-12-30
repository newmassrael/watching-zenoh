// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The parameters of a CRC and the table derived from them: what a profile names and checks once,
//! when it is read, so that the engine a frame's CRC is fed through is built with the profile and
//! not per frame. The digest that feeds bytes through the table is `wz-app-frame`'s (`e2e_crc`),
//! which re-exports these items at the paths they had there; the model and the published sets it
//! is graded against are described in that module.
//!
//! # How the table form is derived from the model
//!
//! With `refin` set, the register is held REFLECTED (bit 0 is the highest
//! power), so a byte is combined by XOR at the bottom and the register shifts
//! right, with the reflected polynomial. With it clear, the register is held
//! in the normal orientation, the byte is combined at the top and the register
//! shifts left. At the end the register is reflected exactly when `refin` and
//! `refout` disagree, because a register held reflected is already in the
//! `refout` orientation when `refout` is set. The digest's tests grade this
//! against the model's bit-at-a-time definition on random parameter sets, so
//! the derivation is checked rather than argued.

use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, Hex, PieceOut, Pieces};

/// The widths the engine implements.
pub const SUPPORTED_WIDTHS: [u8; 4] = [8, 16, 32, 64];

/// The six parameters of the catalogue's model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrcParams {
    /// 8, 16, 32 or 64.
    pub width: u8,
    /// The polynomial without its `x^width` term, normal orientation.
    pub poly: u64,
    /// The register's start value, normal orientation.
    pub init: u64,
    /// Whether each input byte is reflected before it enters the register.
    pub refin: bool,
    /// Whether the register is reflected before `xorout` is applied.
    pub refout: bool,
    /// XORed into the result last.
    pub xorout: u64,
}

/// Why a set of parameters cannot drive the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrcParamsError {
    /// The width is not one of [`SUPPORTED_WIDTHS`].
    UnsupportedWidth(u8),
    /// A parameter has a bit set above the width.
    DoesNotFit {
        /// Which parameter: `poly`, `init` or `xorout`.
        what: &'static str,
        /// The value given.
        value: u64,
        /// The width it was meant to fit.
        width: u8,
    },
}

wz_session_core::nested_pieces!(CrcParamsError);

impl Pieces for CrcParamsError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::UnsupportedWidth(w) => put_pieces!(
                out,
                "a CRC width of ",
                w,
                " bits is not supported (this library has 8, 16, 32 and 64)"
            ),
            Self::DoesNotFit { what, value, width } => put_pieces!(
                out,
                "the CRC ",
                what,
                " ",
                Hex(*value),
                " does not fit the ",
                width,
                "-bit width"
            ),
        }
    }
}

impl core::fmt::Display for CrcParamsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// The all-ones value of `width` bits.
#[inline]
pub fn width_mask(width: u8) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

/// `value` with its low `width` bits in reverse order. Bits above `width` must
/// be clear.
#[inline]
pub fn reflect(value: u64, width: u8) -> u64 {
    value.reverse_bits() >> (64 - u32::from(width))
}

/// Whether `params` can drive the engine: a width it implements, and no parameter with a bit set
/// above it.
fn check(params: &CrcParams) -> Result<(), CrcParamsError> {
    if !SUPPORTED_WIDTHS.contains(&params.width) {
        return Err(CrcParamsError::UnsupportedWidth(params.width));
    }
    let mask = width_mask(params.width);
    for (what, value) in [
        ("poly", params.poly),
        ("init", params.init),
        ("xorout", params.xorout),
    ] {
        if value & !mask != 0 {
            return Err(CrcParamsError::DoesNotFit {
                what,
                value,
                width: params.width,
            });
        }
    }
    Ok(())
}

/// A CRC engine: the parameters and the 256-entry table derived from them.
///
/// Built once, by whoever holds the parameters: a profile builds the engine of
/// its CRC when it is read, so feeding a frame costs only the bytes fed. The
/// table costs 2048 inner steps, which is why no frame builds it.
#[derive(Debug, Clone)]
pub struct Crc {
    params: CrcParams,
    table: [u64; 256],
}

impl Crc {
    /// An engine for `params`, or the reason they cannot be one.
    pub fn new(params: CrcParams) -> Result<Self, CrcParamsError> {
        check(&params)?;
        let mut crc = Self {
            params,
            table: [0; 256],
        };
        crc.derive_table();
        Ok(crc)
    }

    /// An engine for `params` in a block of the heap, none where the heap has no room for it, or
    /// the reason they cannot be one. The table is derived in the block, where it stays: a reader
    /// that keeps the engine in what it returns moves a pointer up its callers, not the table.
    #[cfg(feature = "alloc")]
    pub fn boxed(params: CrcParams) -> Result<Option<alloc::boxed::Box<Self>>, CrcParamsError> {
        check(&params)?;
        let made = wz_session_core::bounded::heap_box(|| Self {
            params,
            table: [0; 256],
        });
        Ok(made.ok().map(|mut crc| {
            crc.derive_table();
            crc
        }))
    }

    /// Derives the table from the parameters, which [`check`] admitted.
    fn derive_table(&mut self) {
        let params = self.params;
        let mask = width_mask(params.width);
        if params.refin {
            let poly = reflect(params.poly, params.width);
            for (index, slot) in self.table.iter_mut().enumerate() {
                let mut r = index as u64;
                for _ in 0..8 {
                    r = if r & 1 != 0 { (r >> 1) ^ poly } else { r >> 1 };
                }
                *slot = r;
            }
        } else {
            let top = 1u64 << (params.width - 1);
            for (index, slot) in self.table.iter_mut().enumerate() {
                let mut r = (index as u64) << (params.width - 8);
                for _ in 0..8 {
                    r = if r & top != 0 {
                        (r << 1) ^ params.poly
                    } else {
                        r << 1
                    };
                }
                *slot = r & mask;
            }
        }
    }

    /// The parameters this engine was built from.
    #[inline]
    pub fn params(&self) -> &CrcParams {
        &self.params
    }

    /// The table derived from the parameters, indexed by the byte combined with
    /// the register in the orientation `refin` gives it.
    #[inline]
    pub fn table(&self) -> &[u64; 256] {
        &self.table
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;

    /// A reflected and a normal set, each of a width the engine implements.
    const SETS: [CrcParams; 2] = [
        CrcParams {
            width: 32,
            poly: 0xf4ac_fb13,
            init: 0xffff_ffff,
            refin: true,
            refout: true,
            xorout: 0xffff_ffff,
        },
        CrcParams {
            width: 16,
            poly: 0x1021,
            init: 0xffff,
            refin: false,
            refout: false,
            xorout: 0,
        },
    ];

    /// The engine made in a block of the heap is the engine `new` makes, its table derived there.
    #[test]
    fn a_boxed_engine_is_the_engine_new_makes() {
        for params in SETS {
            let boxed = Crc::boxed(params).unwrap().expect("the heap has room");
            let made = Crc::new(params).unwrap();
            assert_eq!(boxed.params(), made.params());
            assert_eq!(boxed.table(), made.table());
            assert_ne!(boxed.table()[1], 0, "the table is derived, not left zero");
        }
    }

    /// Parameters `new` refuses are refused in a block of the heap for the same reason.
    #[test]
    fn a_boxed_engine_is_refused_as_new_refuses_it() {
        let wide = CrcParams {
            width: 12,
            ..SETS[1]
        };
        assert_eq!(
            Crc::boxed(wide).unwrap_err(),
            CrcParamsError::UnsupportedWidth(12)
        );
        let over = CrcParams {
            poly: 0x1_1021,
            ..SETS[1]
        };
        assert_eq!(Crc::boxed(over).unwrap_err(), Crc::new(over).unwrap_err());
    }
}
