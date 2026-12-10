// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the serialization format costs per fixed-width number, written and read back, for each of
//! the ten number types of 64 bits or fewer.
//!
//! # Why it exists
//!
//! Logic moved from hand Rust into SCE documents must keep the cost it had (owner, 2026-11-27).
//! The bytes of those ten types moved from `to_le_bytes` / `from_le_bytes` into instances of
//! `sources/algorithms/serde_unsigned_byte.scxml` and `serde_unsigned_value.scxml`
//! (docs/design/sce-generic-instances.md, section 5), which answer a byte at a time. This is the
//! instrument the move is held to: the same program built against the tree before the move and
//! after it, on one machine, gives the two figures to compare.
//!
//! # What it measures
//!
//! For each type, over `COUNT` values made before any clock starts, the nanoseconds per value of:
//! `one_write`, each value written by `ZSerializer::serialize`; `one_read`, each read back by
//! `ZDeserializer::deserialize`; `run_write` and `run_read`, the values as one `Vec` through
//! `z_serialize` and `z_deserialize`, the bulk paths. Each figure is the median of nine runs.
//!
//! The `block` table measures what chooses `serde_format::RUN_BLOCK_BYTES`: runs of `u8`, `u32`
//! and `f64` written by `put_run_in` and read by `take_run_in` at blocks of 16 to 4096 bytes,
//! beside `copy`, the run written as upstream writes it on a little-endian target, its memory
//! copied whole, and read back the same way.
//!
//! # What it does not do
//!
//! It fails on no threshold: a wall-clock figure on a shared machine is not a verdict by itself.
//! A comparison runs the before and after programs alternately on one idle machine and reads the
//! medians.

use std::hint::black_box;
use std::time::Instant;

use wz_session_core::serde_codec::{
    z_deserialize, z_serialize, Deserialize, Serialize, ZDeserializer, ZSerializer,
};
use wz_session_core::serde_format::{put_run_in, take_run_in, FixedWidth};

const COUNT: usize = 4096;
const ROUNDS: usize = 64;
const RUNS: usize = 9;

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
    xs[xs.len() / 2]
}

/// The nanoseconds per value of `round`, run `ROUNDS` times over `COUNT` values, median of
/// `RUNS` runs.
fn per_value(mut round: impl FnMut()) -> f64 {
    round();
    let runs = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..ROUNDS {
                round();
            }
            start.elapsed().as_nanos() as f64 / (ROUNDS * COUNT) as f64
        })
        .collect();
    median(runs)
}

fn measure<T>(name: &str, values: &[T])
where
    T: Serialize + Deserialize + Copy + PartialEq + core::fmt::Debug,
    Vec<T>: Serialize + Deserialize,
{
    let one_write = per_value(|| {
        let mut s = ZSerializer::new();
        for v in values {
            s.serialize(black_box(*v))
                .expect("a bench runs under no serialization quota");
        }
        black_box(s.finish());
    });
    let mut s = ZSerializer::new();
    for v in values {
        s.serialize(*v)
            .expect("a bench runs under no serialization quota");
    }
    let one_bytes = s.finish();
    let one_read = per_value(|| {
        let mut d = ZDeserializer::new(black_box(&one_bytes));
        for _ in 0..COUNT {
            black_box(d.deserialize::<T>().expect("written above"));
        }
    });
    let run: Vec<T> = values.to_vec();
    let run_write = per_value(|| {
        black_box(z_serialize(black_box(&run)).expect("a bench runs under no serialization quota"));
    });
    let run_bytes = z_serialize(&run).expect("a bench runs under no serialization quota");
    assert_eq!(
        z_deserialize::<Vec<T>>(&run_bytes).expect("written above"),
        run
    );
    let run_read = per_value(|| {
        black_box(z_deserialize::<Vec<T>>(black_box(&run_bytes)).expect("written above"));
    });
    println!("{name}\t{one_write:.2}\t{one_read:.2}\t{run_write:.2}\t{run_read:.2}");
}

/// The run of `values` written and read at one block of `BLOCK` bytes, nanoseconds per value.
fn at_block<const BLOCK: usize, T>(name: &str, values: &[T])
where
    T: FixedWidth + Default + PartialEq + core::fmt::Debug,
{
    let write = per_value(|| {
        let mut out = Vec::new();
        let Ok(()) = put_run_in::<BLOCK, T, _>(black_box(values), &mut out);
        black_box(out);
    });
    let mut bytes = Vec::new();
    let Ok(()) = put_run_in::<BLOCK, T, _>(values, &mut bytes);
    let mut back = vec![T::default(); values.len()];
    let read = per_value(|| {
        let mut source: &[u8] = black_box(&bytes);
        take_run_in::<BLOCK, T, _>(&mut source, &mut back).expect("written above");
        black_box(&back);
    });
    assert_eq!(back, values);
    println!("{name}\t{BLOCK}\t{write:.3}\t{read:.3}");
}

/// The run written and read as upstream does on a little-endian target: its memory copied whole.
/// The memory of a run of numbers as bytes, as upstream's `align_to` reads it.
fn as_bytes<T: FixedWidth>(v: &[T]) -> &[u8] {
    // SAFETY: the numbers measured have no padding and every bit pattern of their bytes is a value
    // of them, which is what upstream's `align_to` relies on too.
    unsafe { v.align_to::<u8>().1 }
}

fn at_copy<T: FixedWidth + Default + Copy>(name: &str, values: &[T]) {
    let write = per_value(|| {
        let mut out = Vec::new();
        out.extend_from_slice(as_bytes(black_box(values)));
        black_box(out);
    });
    let bytes = as_bytes(values).to_vec();
    let mut back = vec![T::default(); values.len()];
    let read = per_value(|| {
        // SAFETY: as above; `back` is as long as the run.
        let into = unsafe { back.align_to_mut::<u8>().1 };
        into.copy_from_slice(black_box(&bytes));
        black_box(&back);
    });
    println!("{name}\tcopy\t{write:.3}\t{read:.3}");
}

fn blocks<T: FixedWidth + Default + PartialEq + Copy + core::fmt::Debug>(name: &str, values: &[T]) {
    at_copy(name, values);
    at_block::<16, T>(name, values);
    at_block::<64, T>(name, values);
    at_block::<256, T>(name, values);
    at_block::<1024, T>(name, values);
    at_block::<4096, T>(name, values);
}

fn main() {
    // One sequence of 64-bit words for every type, each type taking its own bits of them.
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let words: Vec<u64> = (0..COUNT)
        .map(|_| {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            x
        })
        .collect();
    println!("type\tone_write_ns\tone_read_ns\trun_write_ns\trun_read_ns");
    macro_rules! each {
        ($($ty:ty => $from:expr),* $(,)?) => {$(
            let from: fn(u64) -> $ty = $from;
            let values: Vec<$ty> = words.iter().map(|w| from(*w)).collect();
            measure(stringify!($ty), &values);
        )*};
    }
    each!(
        u8 => |w| w as u8,
        u16 => |w| w as u16,
        u32 => |w| w as u32,
        u64 => |w| w,
        i8 => |w| w as i8,
        i16 => |w| w as i16,
        i32 => |w| w as i32,
        i64 => |w| w as i64,
        // Finite floats, so a read compares equal to what was written.
        f32 => |w| (w >> 40) as f32 / 3.0,
        f64 => |w| (w >> 11) as f64 / 7.0,
    );
    println!("type\tblock\twrite_ns\tread_ns");
    blocks("u8", &words.iter().map(|w| *w as u8).collect::<Vec<_>>());
    blocks("u32", &words.iter().map(|w| *w as u32).collect::<Vec<_>>());
    blocks(
        "f64",
        &words
            .iter()
            .map(|w| (w >> 11) as f64 / 7.0)
            .collect::<Vec<_>>(),
    );
}
