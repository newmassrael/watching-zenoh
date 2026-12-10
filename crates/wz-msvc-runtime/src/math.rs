// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The floating remainder of the C runtime: `fmod` and `fmodf`, which the compiler calls for
//! Rust's `%` of two `f64`s or two `f32`s, as the instruction sets have no such operation. On the
//! MSVC targets they are the system's C runtime's (the UCRT's), which a library without `std` does
//! not link; x86's compiler calls `fmod` for an `f32` too, since that runtime has no `fmodf` there.
//!
//! The remainder is exact (C11 7.12.10.1): `x - n * y` for the integer `n` of `x / y` truncated
//! toward zero, of `x`'s sign, which a format always holds, so it is computed on the significands
//! by shifts and subtractions and is the same on every machine. Its special cases are C11 F.10.7.1's:
//! a NaN for an infinite `x`, a zero `y` or a NaN operand, `x` itself for an infinite `y` or a
//! `|x|` below `|y|`, and a zero of `x`'s sign for an exact multiple.

/// The remainder function `$name` of the format `$float`, whose bits are a `$bits` with `$fraction`
/// bits of stored significand.
macro_rules! exact_remainder {
    ($(#[$doc:meta])* $name:ident, $float:ty, $bits:ty, $fraction:expr) => {
        $(#[$doc])*
        pub extern "C" fn $name(x: $float, y: $float) -> $float {
            const SIGN: $bits = 1 << (<$bits>::BITS - 1);
            const IMPLICIT: $bits = 1 << $fraction;
            const EXPONENT_ALL_ONES: i32 = (1 << (<$bits>::BITS - 1 - $fraction)) - 1;

            /// The significand of the nonzero magnitude `a` with its leading bit at `IMPLICIT`,
            /// and the exponent that goes with it: a subnormal's is shifted up and its exponent
            /// lowered below 1 by as much.
            fn normalised(a: $bits) -> ($bits, i32) {
                let exponent = (a >> $fraction) as i32;
                if exponent != 0 {
                    return ((a & (IMPLICIT - 1)) | IMPLICIT, exponent);
                }
                let (mut significand, mut exponent) = (a, 1);
                while significand & IMPLICIT == 0 {
                    significand <<= 1;
                    exponent -= 1;
                }
                (significand, exponent)
            }

            let (ux, uy) = (x.to_bits(), y.to_bits());
            let (ax, ay) = (ux & !SIGN, uy & !SIGN);
            if x.is_nan() || y.is_nan() {
                return x + y;
            }
            if ay == 0 || (ax >> $fraction) as i32 == EXPONENT_ALL_ONES {
                return <$float>::NAN;
            }
            if ax <= ay {
                return if ax == ay { 0.0 * x } else { x };
            }
            let (mut sx, mut ex) = normalised(ax);
            let (sy, ey) = normalised(ay);
            // Long division of the significands, one bit of the quotient a step: `sx` stays below
            // `2 * sy`, so it never carries past the bit above `IMPLICIT`.
            while ex > ey {
                if sx >= sy {
                    sx -= sy;
                }
                sx <<= 1;
                ex -= 1;
            }
            if sx >= sy {
                sx -= sy;
            }
            if sx == 0 {
                return 0.0 * x;
            }
            while sx & IMPLICIT == 0 {
                sx <<= 1;
                ex -= 1;
            }
            // A remainder below the smallest normal number is a subnormal, whose bits the shift
            // loses none of: the remainder is a multiple of the smaller operand's last place.
            let magnitude = if ex > 0 {
                (sx & !IMPLICIT) | ((ex as $bits) << $fraction)
            } else {
                sx >> (1 - ex)
            };
            <$float>::from_bits(magnitude | (ux & SIGN))
        }
    };
}

exact_remainder!(
    /// The C runtime's `fmod`: the remainder of `x / y` truncated toward zero.
    fmod,
    f64,
    u64,
    52
);

exact_remainder!(
    /// The C runtime's `fmodf`: the remainder of `x / y` truncated toward zero.
    fmodf,
    f32,
    u32,
    23
);
