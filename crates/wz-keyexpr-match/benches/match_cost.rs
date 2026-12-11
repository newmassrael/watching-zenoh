// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one question of two keys costs: each relation of the matcher over pairs that reach its
//! different paths, and the reading of a key's facts, in nanoseconds.
//!
//! # Why it exists
//!
//! The matcher is generated, so its speed is the generator's and its runtime's as much as its
//! documents': a generator that reads a proven index through a call moves every figure here with
//! no document changed. The same program built against the tree before such a move and after it,
//! on one machine, gives the two figures to compare.
//!
//! # What it measures
//!
//! One row a pair: `intersects`, `includes` and `matches`, each asked of the pair as it stands
//! and held to the answer the row states, so a row that answers otherwise is a failure and not a
//! figure; and `facts`, the facts read of the pair's second key. Each figure is the median of
//! `RUNS` runs.
//!
//! # What it does not do
//!
//! It fails on no threshold: a wall-clock figure on a shared machine is not a verdict by itself.
//! A comparison runs the before and after programs alternately on one idle machine and reads the
//! medians.

use std::hint::black_box;
use std::time::Instant;

use wz_keyexpr_match::{keyexpr_includes, keyexpr_intersects, keyexpr_matches, KeyFacts};

const ASKS: u32 = 100_000;
const RUNS: usize = 9;

/// The key most rows ask about: eight literal chunks.
const KEY: &str = "factory/line-04/cell-17/robot/arm/joint-2/sensor/temperature";

/// A pair of keys and what the three relations answer of it.
struct Pair {
    name: &'static str,
    a: &'static str,
    b: &'static str,
    intersects: bool,
    includes: bool,
    matches: bool,
}

/// A row whose three relations give one answer.
const fn alike(name: &'static str, a: &'static str, b: &'static str, answer: bool) -> Pair {
    Pair {
        name,
        a,
        b,
        intersects: answer,
        includes: answer,
        matches: answer,
    }
}

const PAIRS: [Pair; 8] = [
    alike("equal short", "thr", "thr", true),
    alike("equal", KEY, KEY, true),
    alike(
        "last byte differs",
        "factory/line-04/cell-17/robot/arm/joint-2/sensor/temperaturf",
        KEY,
        false,
    ),
    alike(
        "one chunk",
        "factory/*/cell-17/robot/arm/joint-2/*/temperature",
        KEY,
        true,
    ),
    alike("tail", "factory/**", KEY, true),
    alike("middle", "**/robot/**/temperature", KEY, true),
    alike(
        "in a chunk",
        "factory/line-$*/cell-1$*/robot/arm/joint-2/sensor/temp$*",
        KEY,
        true,
    ),
    Pair {
        name: "two patterns",
        a: "factory/**/sensor/*",
        b: "factory/*/cell-17/**/temperature",
        intersects: true,
        includes: false,
        matches: false,
    },
];

/// The nanoseconds of one `ask`, the median of `RUNS` runs of `ASKS`.
fn per_ask<T>(mut ask: impl FnMut() -> T) -> f64 {
    let mut runs: [f64; RUNS] = core::array::from_fn(|_| {
        let start = Instant::now();
        for _ in 0..ASKS {
            black_box(ask());
        }
        start.elapsed().as_nanos() as f64 / f64::from(ASKS)
    });
    runs.sort_by(f64::total_cmp);
    runs[RUNS / 2]
}

fn main() {
    println!("pair\tintersects_ns\tincludes_ns\tmatches_ns\tfacts_ns");
    for pair in &PAIRS {
        let Pair { name, a, b, .. } = *pair;
        assert_eq!(keyexpr_intersects(a, b), pair.intersects, "{name}");
        assert_eq!(keyexpr_includes(a, b), pair.includes, "{name}");
        assert_eq!(keyexpr_matches(a, b), pair.matches, "{name}");
        let intersects = per_ask(|| keyexpr_intersects(black_box(a), black_box(b)));
        let includes = per_ask(|| keyexpr_includes(black_box(a), black_box(b)));
        let matches = per_ask(|| keyexpr_matches(black_box(a), black_box(b)));
        let facts = per_ask(|| KeyFacts::of(black_box(b)));
        println!("{name}\t{intersects:.1}\t{includes:.1}\t{matches:.1}\t{facts:.1}");
    }
}
