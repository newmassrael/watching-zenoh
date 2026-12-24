// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seeds a test of a simulated world runs under (`docs/deterministic-tests.md`, section 3),
//! and the generator a world draws from one with: the one list and the one variable every world of
//! the tree takes its seeds by, whichever crate's sessions it holds.

use std::panic::AssertUnwindSafe;

/// The seeds a test of the world runs under ([`each_seed`]): each decides the entropy, when the
/// world turns, which stand-in turns first, and on a network that disorders the order and the loss
/// of the datagrams.
pub const SEEDS: [u64; 8] = [
    0x5eed_0001,
    0x5eed_0002,
    0x5eed_0003,
    0x5eed_0004,
    0x0bad_5eed,
    0xdead_beef,
    0x1234_5678_9abc_def0,
    u64::MAX,
];

/// The variable that names seeds a run takes beside [`SEEDS`] (`docs/design/flake-zero.md`,
/// 5.2): the nightly lane names seeds drawn from the tree, and the value a red prints replays it.
pub const SEEDS_VARIABLE: &str = "WZ_SIM_SEEDS";

/// The seeds a test of the world runs under: [`SEEDS`], then each seed `named` lists (decimal,
/// or hexadecimal after `0x`, separated by commas or white space) in its order. A list that does
/// not read is refused, not run as [`SEEDS`] alone: a lane that named seeds would otherwise pass on
/// the fixed ones and report seeds it never ran.
fn seeds_of(named: Option<&str>) -> Result<Vec<u64>, String> {
    let mut seeds = SEEDS.to_vec();
    let words = named
        .unwrap_or_default()
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|word| !word.is_empty());
    for word in words {
        let read = match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => word.parse::<u64>(),
        };
        seeds.push(read.map_err(|why| format!("`{word}` is not a seed ({why})"))?);
    }
    Ok(seeds)
}

/// The seeds of this run: [`seeds_of`] what [`SEEDS_VARIABLE`] holds, read once for the process
/// and handed to every world as a value, so no test reads the environment. A value that does not
/// read fails each test that asks, naming the variable.
pub fn run_seeds() -> &'static [u64] {
    static RUN: std::sync::OnceLock<Result<Vec<u64>, String>> = std::sync::OnceLock::new();
    let read = RUN.get_or_init(|| {
        let named = std::env::var_os(SEEDS_VARIABLE);
        match named.as_deref().map(std::ffi::OsStr::to_str) {
            None => seeds_of(None),
            Some(Some(text)) => seeds_of(Some(text)),
            Some(None) => Err("the value is not UTF-8".to_string()),
        }
    });
    match read {
        Ok(seeds) => seeds,
        Err(why) => panic!("{SEEDS_VARIABLE}: {why}"),
    }
}

/// Run `test` under each seed of the run ([`run_seeds`]) in order. The first seed it fails under
/// fails the test, that seed named in the message: a run of one seed is a function of it, so the
/// seed is all a failure needs to be had again.
pub fn each_seed(test: impl Fn(u64)) {
    for &seed in run_seeds() {
        if let Err(failure) = std::panic::catch_unwind(AssertUnwindSafe(|| test(seed))) {
            let said = failure
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| failure.downcast_ref::<&str>().copied())
                .unwrap_or("a panic that said nothing");
            panic!("under seed {seed:#x}: {said}");
        }
    }
}

/// The next word of the splitmix64 stream `state` holds, the state moved on.
pub fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut word = *state;
    word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    word ^ (word >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run takes [`SEEDS`] and then the seeds its variable names, in their order, decimal or
    /// hexadecimal, between commas or white space; a value with no seed adds none. Turned red by a
    /// list that drops a named seed, reads one in another base or reorders them.
    #[test]
    fn a_run_takes_the_fixed_seeds_and_then_the_ones_it_names() {
        assert_eq!(seeds_of(None), Ok(SEEDS.to_vec()), "CONTROL: none named");
        assert_eq!(
            seeds_of(Some("")),
            Ok(SEEDS.to_vec()),
            "CONTROL: an empty value"
        );
        let mut named = SEEDS.to_vec();
        named.extend([0x10, 7, 0xff, u64::MAX]);
        assert_eq!(
            seeds_of(Some("0x10, 7\n0XfF 18446744073709551615")),
            Ok(named)
        );
    }

    /// A named seed that does not read refuses the whole list, naming the word: a lane that asked for
    /// seeds is not run on the fixed ones alone. Turned red by a word skipped, or a seed past 64 bits
    /// cut to fit.
    #[test]
    fn a_named_seed_that_does_not_read_refuses_the_list() {
        for (value, word) in [
            ("0x10,seven", "seven"),
            ("18446744073709551616", "18446744073709551616"),
            ("0x", "0x"),
            ("-1", "-1"),
        ] {
            let refused = seeds_of(Some(value)).expect_err(value);
            assert!(
                refused.contains(&format!("`{word}`")),
                "{value}: the refusal names the word: {refused}"
            );
        }
    }
}
