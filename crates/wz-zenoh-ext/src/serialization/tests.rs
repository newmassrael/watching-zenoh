//
// Copyright (c) 2024 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// src/serialization.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: the vectors of that file's `binary_format` test are upstream's,
// value for value; the other tests are this crate's own, of that file's names and of the rules it
// writes each type by.

//! The bytes of the serialization format, held to upstream's: the vectors of upstream's own
//! `binary_format` test, the bytes its rules give for the other types, the session core's codec
//! writing the same bytes, and the payloads a reader refuses.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Write,
};

use wz_session_core::serde_codec;
use zenoh::bytes::ZBytes;

use super::*;

fn bytes_of<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    z_serialize(value).to_bytes().into_owned()
}

fn payload(bytes: &[u8]) -> ZBytes {
    ZBytes::from(bytes)
}

/// Upstream's `binary_format` test, value for value (zenoh-ext 1.10.2,
/// `src/serialization.rs:681-699`).
#[test]
fn the_bytes_are_upstreams_binary_format_vectors() {
    let i1: i32 = 1234566;
    assert_eq!(bytes_of(&i1), vec![134, 214, 18, 0]);
    let i2: i32 = -49245;
    assert_eq!(bytes_of(&i2), vec![163, 63, 255, 255]);
    let s: &str = "test";
    assert_eq!(bytes_of(&s), vec![4, 116, 101, 115, 116]);
    let t: (u16, f32, &str) = (500, 1234.0, "test");
    assert_eq!(
        bytes_of(&t),
        vec![244, 1, 0, 64, 154, 68, 4, 116, 101, 115, 116]
    );
    let v: Vec<i64> = vec![-100, 500, 100000, -20000000];
    assert_eq!(
        bytes_of(&v),
        vec![
            4, 156, 255, 255, 255, 255, 255, 255, 255, 244, 1, 0, 0, 0, 0, 0, 0, 160, 134, 1, 0, 0,
            0, 0, 0, 0, 211, 206, 254, 255, 255, 255, 255
        ]
    );
    let vp: Vec<(&str, i16)> = vec![("s1", 10), ("s2", -10000)];
    assert_eq!(
        bytes_of(&vp),
        vec![2, 2, 115, 49, 10, 0, 2, 115, 50, 240, 216]
    );
    for (value, bytes) in [(i1, [134u8, 214, 18, 0]), (i2, [163, 63, 255, 255])] {
        assert_eq!(z_deserialize::<i32>(&payload(&bytes)).unwrap(), value);
    }
    assert_eq!(
        z_deserialize::<Vec<(String, i16)>>(&payload(&[
            2, 2, 115, 49, 10, 0, 2, 115, 50, 240, 216
        ]))
        .unwrap(),
        vec![("s1".to_string(), 10), ("s2".to_string(), -10000)]
    );
}

/// The rules upstream writes the other types by: a number as its little-endian bytes
/// (`src/serialization.rs:331`), a bool as one byte (`:376`), a payload as its length and its
/// bytes (`:320`), a map or a set as its count and its entries in iteration order (`:490`,
/// `:470`, through `serialize_iter` at `:199`), an array with its length (`:414`) and a tuple
/// as its members one after the other (`:534`).
#[test]
fn the_other_types_are_written_by_upstreams_rules() {
    assert_eq!(bytes_of(&true), vec![1]);
    assert_eq!(bytes_of(&false), vec![0]);
    assert_eq!(bytes_of(&1.0f64), vec![0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
    assert_eq!(bytes_of(&-1i128), vec![0xff; 16]);
    assert_eq!(bytes_of(&0x0102u16), vec![2, 1]);
    assert_eq!(bytes_of(&payload(&[9u8, 8, 7])), vec![3, 9, 8, 7]);
    let map = BTreeMap::from([(2u8, "b".to_string()), (1u8, "a".to_string())]);
    assert_eq!(bytes_of(&map), vec![2, 1, 1, b'a', 2, 1, b'b']);
    assert_eq!(bytes_of(&BTreeSet::from([5u16])), vec![1, 5, 0]);
    assert_eq!(bytes_of(&[1u16, 0x0203]), vec![2, 1, 0, 3, 2]);
    assert_eq!(bytes_of(&()), Vec::<u8>::new());
    assert_eq!(bytes_of(&(7u8, true, "x")), vec![7, 1, 1, b'x']);
}

/// A length is unsigned LEB128, as upstream's `leb128::write::unsigned` writes it
/// (`src/serialization.rs:580`): seven bits a byte, low group first, the high bit on every byte
/// but the last.
#[test]
fn a_length_is_unsigned_leb128() {
    for (value, bytes) in [
        (0usize, vec![0x00u8]),
        (1, vec![0x01]),
        (127, vec![0x7f]),
        (128, vec![0x80, 0x01]),
        (300, vec![0xac, 0x02]),
        (16384, vec![0x80, 0x80, 0x01]),
    ] {
        assert_eq!(bytes_of(&VarInt(value)), bytes, "VarInt({value})");
        assert_eq!(
            z_deserialize::<VarInt<usize>>(&payload(&bytes)).unwrap(),
            VarInt(value)
        );
    }
    let long = vec![0x55u8; 200];
    let mut expected = vec![0xc8, 0x01];
    expected.extend_from_slice(&long);
    assert_eq!(bytes_of(&long), expected);
    // A length written with more bytes than it needs reads as the same length.
    assert_eq!(
        z_deserialize::<VarInt<usize>>(&payload(&[0x80, 0x00])).unwrap(),
        VarInt(0)
    );
}

/// A length whose bytes lie in two slices of the payload reads whole, and one cut short is refused
/// with the reader where it was, the bytes still there to read.
#[test]
fn a_length_reads_across_the_slices_of_a_payload() {
    let mut writer = ZBytes::writer();
    writer.append(payload(&[0xac]));
    writer.append(payload(&[0x02, 0x07]));
    let split = writer.finish();
    let mut deserializer = ZDeserializer::new(&split);
    assert_eq!(
        deserializer.deserialize::<VarInt<usize>>().unwrap(),
        VarInt(300)
    );
    assert_eq!(deserializer.deserialize::<u8>().unwrap(), 7);
    assert!(deserializer.done());
    let mut writer = ZBytes::writer();
    writer.append(payload(&[0x80]));
    writer.append(payload(&[0x80]));
    let cut = writer.finish();
    let mut deserializer = ZDeserializer::new(&cut);
    assert!(deserializer.deserialize::<VarInt<usize>>().is_err());
    assert!(!deserializer.done());
    assert_eq!(deserializer.deserialize::<u16>().unwrap(), 0x8080);
}

/// A run longer than a block is each value's little-endian bytes one after the other, as
/// upstream's copy of the slice gives them, and it reads back from a payload cut into slices that
/// fall across values and blocks; a run the payload is short of is refused.
#[test]
fn a_run_of_numbers_is_their_bytes_and_reads_across_slices() {
    let run: Vec<u32> = (0..1000u32).map(|i| i.wrapping_mul(0x9e37_79b9)).collect();
    let mut expected = vec![0xe8, 0x07];
    for v in &run {
        expected.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(bytes_of(&run), expected);
    let doubles: Vec<f64> = (0..100).map(|i| f64::from(i) / -7.0).collect();
    let mut expected_doubles = vec![100];
    for v in &doubles {
        expected_doubles.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(bytes_of(&doubles), expected_doubles);
    let mut writer = ZBytes::writer();
    for piece in expected.chunks(7) {
        writer.append(payload(piece));
    }
    let split = writer.finish();
    assert_eq!(z_deserialize::<Vec<u32>>(&split).unwrap(), run);
    assert!(z_deserialize::<Vec<u32>>(&payload(&expected[..expected.len() - 1])).is_err());
}

#[cfg(target_pointer_width = "64")]
#[test]
fn the_widest_length_takes_ten_bytes_and_a_bit_past_64_is_refused() {
    let mut widest = vec![0xffu8; 9];
    widest.push(0x01);
    assert_eq!(bytes_of(&VarInt(usize::MAX)), widest);
    assert_eq!(
        z_deserialize::<VarInt<usize>>(&payload(&widest)).unwrap(),
        VarInt(usize::MAX)
    );
    let mut past = vec![0xffu8; 9];
    past.push(0x02);
    assert!(z_deserialize::<VarInt<usize>>(&payload(&past)).is_err());
}

/// The session core's codec writes the same format without the standard library; it and this
/// crate write the same bytes for the same value.
#[test]
fn the_session_cores_codec_writes_the_same_bytes() {
    macro_rules! same_bytes {
        ($($value:expr),* $(,)?) => {$(
            let value = $value;
            assert_eq!(
                bytes_of(&value),
                serde_codec::z_serialize(&value)
                    .expect("a test runs under no serialization quota"),
                "{}",
                stringify!($value)
            );
        )*};
    }
    same_bytes!(
        0x4000u32,
        u64::MAX,
        -7i8,
        2.5f32,
        true,
        "héllo",
        "x".repeat(300),
        vec![1u32, 2, 3, 100000],
        (500u16, 1234.0f32, "test"),
        vec![("s1", 10i16), ("s2", -10000)],
        BTreeMap::from([(1u8, "one".to_string()), (2u8, "two".to_string())]),
        [3u8, 4, 5],
    );
}

/// What one serializer writes value after value is the tuple of those values, and a deserializer
/// reads them back one at a time.
#[test]
fn values_written_one_after_the_other_are_their_tuple() {
    let mut serializer = ZSerializer::new();
    serializer.serialize(42i32);
    serializer.serialize(vec![1u8, 2, 3]);
    let zbytes = serializer.finish();
    assert_eq!(zbytes.to_bytes(), bytes_of(&(42i32, vec![1u8, 2, 3])));
    let mut deserializer = ZDeserializer::new(&zbytes);
    assert_eq!(deserializer.deserialize::<i32>().unwrap(), 42);
    assert!(!deserializer.done());
    assert_eq!(
        deserializer.deserialize::<Vec<u8>>().unwrap(),
        vec![1, 2, 3]
    );
    assert!(deserializer.done());
}

/// A sequence read through `deserialize_iter` and dropped before its end is read to its end, so
/// what follows it is read in its place.
#[test]
fn an_iterator_dropped_early_still_reads_past_its_sequence() {
    let mut serializer = ZSerializer::new();
    serializer.serialize_iter([10u16, 20, 30]);
    serializer.serialize(0xabu8);
    let zbytes = serializer.finish();
    assert_eq!(zbytes.to_bytes(), vec![3, 10, 0, 20, 0, 30, 0, 0xab]);
    let mut deserializer = ZDeserializer::new(&zbytes);
    {
        let mut iter = deserializer.deserialize_iter::<u16>().unwrap();
        assert_eq!(iter.len(), 3);
        assert_eq!(iter.next().unwrap().unwrap(), 10);
    }
    assert_eq!(deserializer.deserialize::<u8>().unwrap(), 0xab);
    assert!(deserializer.done());
}

/// A payload made of several slices reads as the bytes laid end to end, a number cut across two
/// of them included.
#[test]
fn a_payload_of_several_slices_reads_as_one() {
    let whole = bytes_of(&(1234566i32, "test", vec![-100i64, 500]));
    let mut writer = ZBytes::writer();
    writer.append(ZBytes::from(whole[..2].to_vec()));
    writer.append(ZBytes::from(whole[2..7].to_vec()));
    writer.write_all(&whole[7..]).unwrap();
    let pieces = writer.finish();
    assert!(pieces.slices().count() > 1);
    assert_eq!(
        z_deserialize::<(i32, String, Vec<i64>)>(&pieces).unwrap(),
        (1234566, "test".to_string(), vec![-100, 500])
    );
    let nested = bytes_of(&pieces);
    assert_eq!(usize::from(nested[0]), whole.len());
    assert_eq!(&nested[1..], whole.as_slice());
}

#[test]
fn the_values_read_back_as_written() {
    let map = HashMap::from([("hello".to_string(), "world".to_string())]);
    assert_eq!(
        z_deserialize::<HashMap<String, String>>(&z_serialize(&map)).unwrap(),
        map
    );
    for value in [i64::MIN, -1, 0, 1, i64::MAX] {
        assert_eq!(z_deserialize::<i64>(&z_serialize(&value)).unwrap(), value);
    }
    let floats = vec![42.0f64, 0.15];
    assert_eq!(
        z_deserialize::<Vec<f64>>(&z_serialize(floats.as_slice())).unwrap(),
        floats
    );
    let array: [u32; 3] = [1, 2, 3];
    assert_eq!(
        z_deserialize::<[u32; 3]>(&z_serialize(&array)).unwrap(),
        array
    );
    assert_eq!(
        z_deserialize::<Box<[u8]>>(&z_serialize(&[7u8, 8])).unwrap(),
        vec![7u8, 8].into_boxed_slice()
    );
    let tuple = (VarInt(42usize), 42.0f32, "42".to_string());
    assert_eq!(
        z_deserialize::<(VarInt<usize>, f32, String)>(&z_serialize(&tuple)).unwrap(),
        tuple
    );
}

#[test]
fn a_payload_that_is_not_the_type_is_refused() {
    // A byte left over after the value.
    assert!(z_deserialize::<u8>(&payload(&[1, 2])).is_err());
    // A number cut short.
    assert!(z_deserialize::<i32>(&payload(&[1, 2, 3])).is_err());
    // A bool that is neither 0 nor 1.
    assert!(z_deserialize::<bool>(&payload(&[2])).is_err());
    // A string that is not UTF-8.
    assert!(z_deserialize::<String>(&payload(&[1, 0xff])).is_err());
    // An array whose length is not the type's.
    assert!(z_deserialize::<[u8; 2]>(&payload(&[3, 1, 2, 3])).is_err());
    // A sequence with fewer elements than its length.
    assert!(z_deserialize::<Vec<u16>>(&payload(&[3, 1, 0, 2, 0])).is_err());
    assert!(z_deserialize::<Vec<String>>(&payload(&[2, 1, b'a'])).is_err());
    // A length cut short.
    assert!(z_deserialize::<Vec<u8>>(&payload(&[0x80])).is_err());
}

/// A length larger than any payload is refused as a short sequence: it does not size an
/// allocation first, and a count is not walked to its end once its elements fail at the end of the
/// payload.
#[test]
fn a_length_past_the_payload_is_refused_without_reserving_it() {
    let mut serializer = ZSerializer::new();
    serializer.serialize(VarInt(usize::MAX));
    serializer.serialize(1u8);
    serializer.serialize(2u8);
    let huge = serializer.finish();
    assert!(z_deserialize::<Vec<u8>>(&huge).is_err());
    assert!(z_deserialize::<Vec<u64>>(&huge).is_err());
    assert!(z_deserialize::<String>(&huge).is_err());
    assert!(z_deserialize::<HashMap<u8, u8>>(&huge).is_err());
}

/// A map whose element fails while bytes are left is still read to its end, as upstream's drop of
/// the iterator reads it (`src/serialization.rs:314`), so what follows it is read in its place.
#[test]
fn a_sequence_with_a_failing_element_is_still_read_past() {
    let zbytes = payload(&[2, 1, 1, 0xff, 2, 1, b'b', 0x7e]);
    let mut deserializer = ZDeserializer::new(&zbytes);
    assert!(deserializer.deserialize::<HashMap<u8, String>>().is_err());
    assert_eq!(deserializer.deserialize::<u8>().unwrap(), 0x7e);
    assert!(deserializer.done());
}

/// A serializer under a quota of `quota` bytes.
#[cfg(feature = "serialize-quota")]
fn under(quota: usize) -> ZSerializer {
    ZSerializer::over(Quota::new(Payload(ZBytes::writer()), quota))
}

/// A serializer refuses a value whose encoding passes its quota whole, a tuple's fields with it,
/// and takes what fits after it, an appended payload counted by its bytes; one made with nothing
/// stated is under no quota. Turned red by a `try_serialize` that writes before it measures.
#[cfg(feature = "serialize-quota")]
#[test]
fn a_serializer_refuses_a_value_past_its_quota_whole() {
    let mut serializer = under(7);
    assert_eq!(serializer.try_serialize(1u32), Ok(()));
    assert_eq!(
        serializer
            .try_serialize((1u8, 2u16, 3u8))
            .map_err(|refused| refused.quota()),
        Err(7),
        "four bytes in the three left"
    );
    assert_eq!(serializer.try_serialize(ZBytes::from(vec![9u8])), Ok(()));
    assert_eq!(serializer.try_serialize(5u8), Ok(()));
    assert_eq!(
        serializer.try_serialize(()),
        Ok(()),
        "nothing fits in nothing"
    );
    assert_eq!(serializer.try_serialize(6u8).map_err(|e| e.quota()), Err(7));
    assert_eq!(
        serializer.finish().to_bytes().into_owned(),
        [1, 0, 0, 0, 1, 9, 5]
    );
    assert_eq!(ZSerializer::new().payload.quota(), None);
}

/// `serialize`, whose signature is upstream's and refuses nothing, panics on a value past the
/// quota, naming the quota and the form that answers it.
#[cfg(feature = "serialize-quota")]
#[test]
#[should_panic(
    expected = "the process's quota of 2 bytes a serializer takes: ZSerializer::try_serialize"
)]
fn serialize_past_the_quota_panics_naming_it() {
    under(2).serialize(1u32);
}

/// A build whose serializers keep no quota holds the payload alone and refuses no value, an
/// appended payload among them. Turned red by a count or a quota kept in a build without the
/// capability.
#[cfg(not(feature = "serialize-quota"))]
#[test]
fn a_serializer_without_a_quota_refuses_no_value() {
    assert_eq!(
        std::mem::size_of::<ZSerializer>(),
        std::mem::size_of::<Payload>()
    );
    let mut serializer = ZSerializer::new();
    assert_eq!(serializer.payload.quota(), None);
    assert!(serializer.try_serialize(1u32).is_ok());
    assert!(serializer.try_serialize(ZBytes::from(vec![9u8])).is_ok());
    serializer.serialize(5u8);
    assert_eq!(
        serializer.finish().to_bytes().into_owned(),
        [1, 0, 0, 0, 1, 9, 5]
    );
}
