// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh-ext`: upstream's serialization (`up_ext`) and wz's (`wz_ext`) handed the same values,
//! the bytes each writes held equal and each crate reading back what the other wrote; the lengths
//! `internal` exposes as `VarInt` written alike; and a payload one crate refuses refused by the
//! other.

use std::collections::{BTreeMap, BTreeSet};

/// The bytes `$ext` writes for `$value`.
macro_rules! bytes_of {
    ($ext:ident, $value:expr) => {
        $ext::z_serialize(&$value).to_bytes().into_owned()
    };
}

/// One value through both crates: the same bytes, and each crate reads the other's back to it.
macro_rules! same {
    ($ty:ty, $value:expr) => {{
        let value: $ty = $value;
        let up = bytes_of!(up_ext, value);
        let wz = bytes_of!(wz_ext, value);
        assert_eq!(up, wz, "the bytes of {value:?}");
        let read: $ty = wz_ext::z_deserialize(&wz_zenoh::bytes::ZBytes::from(up))
            .expect("wz reads upstream's bytes");
        assert_eq!(read, value);
        let read: $ty = up_ext::z_deserialize(&up_zenoh::bytes::ZBytes::from(wz))
            .expect("upstream reads wz's bytes");
        assert_eq!(read, value);
    }};
}

/// Bytes neither crate reads as a `$ty`.
macro_rules! refused {
    ($ty:ty, $bytes:expr) => {{
        let bytes: Vec<u8> = $bytes;
        let up = up_ext::z_deserialize::<$ty>(&up_zenoh::bytes::ZBytes::from(bytes.clone()));
        let wz = wz_ext::z_deserialize::<$ty>(&wz_zenoh::bytes::ZBytes::from(bytes.clone()));
        assert!(up.is_err(), "upstream refuses {bytes:?}");
        assert!(wz.is_err(), "wz refuses {bytes:?}");
    }};
}

#[test]
fn numbers_and_booleans_are_written_alike() {
    same!(u8, 0xa5);
    same!(u16, 0xbeef);
    same!(u32, 0xdead_beef);
    same!(u64, u64::MAX);
    same!(u128, u128::MAX - 1);
    same!(i8, -1);
    same!(i16, i16::MIN);
    same!(i32, -42);
    same!(i64, i64::MIN + 1);
    same!(i128, -7);
    same!(f32, 1.5);
    same!(f64, -0.25);
    same!(bool, true);
    same!(bool, false);
}

#[test]
fn strings_and_sequences_are_written_with_their_length_alike() {
    same!(String, String::new());
    same!(String, "zenoh".to_owned());
    same!(String, "\u{fc}berall".to_owned());
    same!(Vec<u8>, vec![0, 1, 2, 255]);
    same!(Vec<u32>, (0..200).collect());
    same!(
        Vec<String>,
        vec!["a".to_owned(), String::new(), "bc".to_owned()]
    );
    same!([u16; 3], [1, 2, 3]);
}

#[test]
fn ordered_maps_sets_and_tuples_are_written_alike() {
    same!(
        BTreeMap<String, u16>,
        [("one".to_owned(), 1), ("two".to_owned(), 2)].into_iter().collect()
    );
    same!(BTreeSet<i32>, [-3, 0, 9].into_iter().collect());
    same!((u8, String, f64), (7, "seven".to_owned(), 7.0));
}

#[test]
fn a_length_is_written_alike_by_both_crates() {
    for n in [
        0usize,
        1,
        127,
        128,
        300,
        16_383,
        16_384,
        u32::MAX as usize,
        usize::MAX,
    ] {
        let up = bytes_of!(up_ext, up_ext::VarInt(n));
        let wz = bytes_of!(wz_ext, wz_ext::VarInt(n));
        assert_eq!(up, wz, "the bytes of the length {n}");
        let read: wz_ext::VarInt<usize> =
            wz_ext::z_deserialize(&wz_zenoh::bytes::ZBytes::from(up)).expect("wz reads it");
        assert_eq!(read.0, n);
    }
}

#[test]
fn a_payload_upstream_refuses_wz_refuses() {
    // too short for the type
    refused!(u32, vec![1, 2]);
    // a byte left over after the value
    refused!(u8, vec![1, 2]);
    // a length longer than what follows it
    refused!(String, vec![3, b'a']);
    // a string that is not UTF-8
    refused!(String, vec![1, 0xff]);
    // an array whose length is not its type's
    refused!([u8; 2], vec![3, 1, 2, 3]);
}
