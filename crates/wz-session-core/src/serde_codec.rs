// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y68 — `ext-pubsub-serde-codec`: the Zenoh Serialization Format codec.
//!
//! A faithful, no_std + alloc re-implementation of zenoh-ext's
//! `serialization.rs` (`z_serialize` / `z_deserialize` and the
//! `Serialize` / `Deserialize` traits) — the typed application-payload
//! codec defined by the [Zenoh Serialization RFC]. It is a standalone
//! public atom (apps serialize typed payloads the zenoh way) and the
//! leaf prerequisite for the §5.25 advanced pub/sub track: the
//! sample-miss-detection heartbeat carries `z_serialize::<u32>(last_sn)`
//! and the recovery path decodes it with `z_deserialize::<u32>`
//! (zenoh advanced_publisher.rs:394/413, advanced_subscriber.rs:1075 —
//! the SOLE serde consumers; the cache/recovery/history replies carry
//! raw samples, not serde payloads).
//!
//! [Zenoh Serialization RFC]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
//!
//! ## Wire format (byte-identical to zenoh-ext)
//!
//! - Integers (`i8..i128`, `u8..u128`, `f32`, `f64`): little-endian
//!   fixed-width, two's-complement for signed (NOT zigzag) — mirror of
//!   `impl_num!` (serialization.rs:309-356). Up to 64 bits the bytes are
//!   the SCE documents' (`sources/algorithms/serde_unsigned_byte.scxml`,
//!   `serde_unsigned_value.scxml`), each number through the unsigned
//!   integer of its bits; `i128` and `u128` stay here.
//! - `bool`: one byte `0` / `1` (serialization.rs:358-371).
//! - Sequences (`[T]`, `Vec<T>`): a `VarInt` length prefix then the
//!   elements (serialization.rs:373-441).
//! - `str` / `String`: serialized as the `&[u8]` of their UTF-8
//!   (length-prefixed) (serialization.rs:482-501).
//! - Tuples: the fields concatenated with NO framing
//!   (serialization.rs:503-546).
//! - `BTreeMap` / `BTreeSet`: a `VarInt` count then the elements
//!   (each map entry as a `(k, v)` pair) — mirror of zenoh's
//!   `serialize_iter` path (serialization.rs:442-481).
//!
//! ## Deliberate divergences from zenoh-ext (superset-not-mirror)
//!
//! - **Container is `Vec<u8>` / `&[u8]`, not `ZBytes`.** wz's
//!   `Sample.payload` is a `Vec<u8>` (sample.rs:304), so the codec
//!   serializes into a `Vec<u8>` and reads from a `&[u8]` cursor. The
//!   emitted bytes are identical to `ZBytes::to_bytes()` — the golden
//!   vectors below lock that.
//!   Upstream's `impl Serialize for ZBytes`
//!   (`zenoh-ext/src/serialization.rs` @ `impl Serialize for ZBytes`)
//!   writes a `VarInt` length then the raw bytes, which is exactly what
//!   wz's `impl Serialize for Vec<u8>` writes — the type is renamed, the
//!   format is not, and `zbytes_container_shape_is_the_vec_u8_impl`
//!   pins the equality.
//! - **`HashMap` / `HashSet` are the `hashbrown` ones**, not
//!   `std::collections`'. This crate is `#![no_std]`, and it already
//!   carries `hashbrown` for the peer-keyexpr table, so the hash
//!   containers cost no new dependency. They are generic over the hasher
//!   `S` where upstream fixes `RandomState`; the serialized form is a
//!   `VarInt` count then the entries in iteration order, which is what
//!   upstream emits and what upstream's own hash containers cannot make
//!   deterministic either.
//! - **The `serialize_n` / `deserialize_n` bulk hooks keep upstream's
//!   ROLE, not upstream's signature.** Upstream reads through
//!   `std::io::Read`, which can only fill ALREADY-INITIALIZED memory, so
//!   its bulk read takes `&mut [Self]` and carries a second
//!   `deserialize_n_uninit` over `MaybeUninit` to dodge the double
//!   initialization — its own comment at `default_deserialize_n_uninit`
//!   says exactly that. wz's deserializer reads from a BORROWED SLICE,
//!   so the bulk path constructs the `Vec` directly and needs neither
//!   the out-parameter nor the `MaybeUninit` twin:
//!   `Deserialize::deserialize_n` subsumes both upstream methods. (Plain
//!   code, not an intra-doc link: both hooks are `#[doc(hidden)]`, so a link
//!   to one is unresolvable and would spend a Layer C1bz doc-link budget.)
//! - **A serializer is held to the process's quota of serialized bytes**
//!   (`SERIALIZE_QUOTA_BYTES`, stated by no preset): `ZSerializer::serialize`,
//!   `ZSerializer::serialize_iter` and `z_serialize` answer a value past it
//!   with [`ZSerializeError`], the value refused whole, where upstream's
//!   refuse nothing. A limit a door could write past would be no limit. In a
//!   build whose serializers keep no quota (without `serialize-quota`) the
//!   error is a value no serializer makes, so the signatures are the same.
//!
//! ## The two varints, and why this module carries its own
//!
//! zenoh has TWO variable-length integer encodings and they are not the
//! same encoding:
//!
//! - The PROTOCOL `ZInt` (base-128 VLE) every wire field uses. Its 9th
//!   byte carries a full 8 data bits, the continuation bit reused as
//!   data, so a `u64` caps at 9 bytes. That is [`crate::vle`], the SSOT
//!   shared with every SCE-generated codec.
//! - The SERIALIZATION-FORMAT `VarInt`, which zenoh-ext encodes with the
//!   `leb128` crate (`zenoh-ext/Cargo.toml` @ `leb128`) — canonical
//!   LEB128, seven data bits per byte, so a `u64` takes up to ten.
//!
//! They agree for every value `< 2^63` and diverge above it, and
//! `VarInt` is a PUBLIC `Serialize` type, so the divergence is reachable
//! through the API and not only through length prefixes. Until R2362 this
//! module routed `VarInt` through the protocol VLE and called the
//! difference unreachable; it now carries the LEB128 the format actually
//! specifies, module-private, so the protocol SSOT keeps its own subject.

use alloc::{
    borrow::Cow,
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};
use core::{
    hash::{BuildHasher, Hash},
    marker::PhantomData,
};

use hashbrown::{HashMap, HashSet};

use core::convert::Infallible;

#[cfg(feature = "serialize-quota")]
use crate::counter::Counter;
#[cfg(feature = "serialize-quota")]
use crate::serde_format::Measure;
use crate::serde_format::{
    bool_byte, bool_of, put_fixed, put_run, put_varint, take_fixed, take_run, take_varint,
    FixedWidth, Quota, QuotaExceeded, Sink, Source,
};

/// Error returned when deserialization fails (truncated input, an
/// invalid `bool` byte, a non-UTF-8 `String`, or trailing bytes after a
/// top-level [`z_deserialize`]). Mirror of zenoh-ext's `ZDeserializeError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZDeserializeError;

impl core::fmt::Display for ZDeserializeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("deserialization error")
    }
}

/// A value a serializer refused whole, nothing of it written: its encoding passes the process's
/// quota of the bytes a serializer takes (`SERIALIZE_QUOTA_BYTES`). wz's own: upstream's
/// serializer refuses nothing. A build whose serializers keep no quota (without
/// `serialize-quota`) makes none: there it is a value no serializer can make, so a caller's
/// `Result` keeps its shape in every build and its error arm is never taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZSerializeError {
    #[cfg(feature = "serialize-quota")]
    quota: usize,
    #[cfg(not(feature = "serialize-quota"))]
    never: Infallible,
}

impl ZSerializeError {
    /// The quota the value passes, in bytes.
    pub fn quota(&self) -> usize {
        #[cfg(feature = "serialize-quota")]
        {
            self.quota
        }
        #[cfg(not(feature = "serialize-quota"))]
        {
            match self.never {}
        }
    }
}

impl core::fmt::Display for ZSerializeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "the value passes the serialization quota of {} bytes",
            self.quota()
        )
    }
}

impl core::error::Error for ZSerializeError {}

/// What storage that refuses nothing under a quota refuses is a value past the quota.
impl From<QuotaExceeded<Infallible>> for ZSerializeError {
    fn from(refused: QuotaExceeded<Infallible>) -> Self {
        match refused {
            #[cfg(feature = "serialize-quota")]
            QuotaExceeded::Past { quota } => Self { quota },
            QuotaExceeded::Inner(never) => match never {},
        }
    }
}

/// The element-at-a-time fallback behind [`Serialize::serialize_n`] —
/// the twin of zenoh-ext's `default_serialize_n`.
fn default_serialize_n<T: Serialize, W: Sink>(
    slice: &[T],
    serializer: &mut W,
) -> Result<(), W::Refusal> {
    for t in slice {
        t.serialize(serializer)?;
    }
    Ok(())
}

/// The element-at-a-time fallback behind [`Deserialize::deserialize_n`] —
/// the twin of zenoh-ext's `default_deserialize_n`. Pushes in a loop with
/// no `with_capacity(len)`, so a malformed length cannot drive an
/// unbounded allocation before the truncation check fails.
fn default_deserialize_n<T: Deserialize>(
    len: usize,
    deserializer: &mut ZDeserializer<'_>,
) -> Result<Vec<T>, ZDeserializeError> {
    let mut out = Vec::new();
    for _ in 0..len {
        out.push(T::deserialize(deserializer)?);
    }
    Ok(out)
}

/// A type that can be serialized into the Zenoh Serialization Format, into any storage
/// ([`Sink`]): a [`ZSerializer`], which takes every write, storage under a [`Quota`], lent storage.
pub trait Serialize {
    /// Append the serialized form of `self` to `serializer`, or answer what the storage refused.
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal>;

    /// Bulk-serialize a run of `Self` — the hook every sequence body goes
    /// through, so an implementor can replace `len` calls to
    /// [`Serialize::serialize`] with one pass. The default is exactly
    /// that loop, and an override MUST emit the same bytes it would.
    ///
    /// The wz twin of zenoh-ext's `Serialize::serialize_n`.
    #[doc(hidden)]
    fn serialize_n<W: Sink>(slice: &[Self], serializer: &mut W) -> Result<(), W::Refusal>
    where
        Self: Sized,
    {
        default_serialize_n(slice, serializer)
    }
}

impl<T: Serialize + ?Sized> Serialize for &T {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        T::serialize(*self, serializer)
    }
}

/// A type that can be deserialized from the Zenoh Serialization Format.
pub trait Deserialize: Sized {
    /// Read one value of `Self` from `deserializer`, advancing its cursor.
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError>;

    /// Bulk-deserialize a run of `len` values — the read twin of
    /// [`Serialize::serialize_n`], and the hook every sequence body goes
    /// through once the `VarInt` count has been read.
    ///
    /// This subsumes BOTH of upstream's read hooks. `deserialize_n` and
    /// `deserialize_n_uninit` are two methods there only because a
    /// `std::io::Read` can fill nothing but initialized memory; wz reads
    /// from a borrowed slice, so the run is built straight into a `Vec`
    /// and there is no uninitialized half to dodge.
    #[doc(hidden)]
    fn deserialize_n(
        len: usize,
        deserializer: &mut ZDeserializer<'_>,
    ) -> Result<Vec<Self>, ZDeserializeError> {
        default_deserialize_n(len, deserializer)
    }
}

/// Serializer accumulating bytes into a `Vec<u8>` (the wz analogue of
/// zenoh-ext's `ZSerializer(ZBytesWriter)`), under the process's quota ([`Quota::of_process`]): a
/// value past it is refused whole ([`ZSerializeError`]).
#[derive(Debug)]
pub struct ZSerializer(Quota<Vec<u8>>);

impl Default for ZSerializer {
    fn default() -> Self {
        Self(Quota::of_process(Vec::new()))
    }
}

impl ZSerializer {
    /// Create an empty serializer, under the process's quota as it holds it now.
    pub fn new() -> Self {
        Self::default()
    }

    /// Serialize one object into the buffer, or refuse it whole, writing nothing of it, where its
    /// encoding passes the process's quota (`SERIALIZE_QUOTA_BYTES`, [`serialize_into`]).
    pub fn serialize<T: Serialize>(&mut self, t: T) -> Result<(), ZSerializeError> {
        serialize_into(&t, &mut self.0).map_err(ZSerializeError::from)
    }

    /// Serialize an exact-size iterator as a `VarInt` count followed by
    /// each element — the format `BTreeSet` / `BTreeMap` use, and the
    /// twin of zenoh-ext `ZSerializer::serialize_iter`, or refuse the run whole where it passes
    /// the process's quota (`SERIALIZE_QUOTA_BYTES`): an iterator is read once, so it is not
    /// measured before it is written, and what was written of it is let go.
    pub fn serialize_iter<T: Serialize, I: IntoIterator<Item = T>>(
        &mut self,
        iter: I,
    ) -> Result<(), ZSerializeError>
    where
        I::IntoIter: ExactSizeIterator,
    {
        let before = self.0.get_ref().len();
        serialize_iter(&mut self.0, iter).map_err(|past| {
            self.0.truncate(before);
            match past {
                #[cfg(feature = "serialize-quota")]
                QuotaExceeded::Past { quota } => {
                    refused(quota);
                    ZSerializeError { quota }
                }
                QuotaExceeded::Inner(never) => match never {},
            }
        })
    }

    /// Finish serialization, returning the accumulated bytes.
    pub fn finish(self) -> Vec<u8> {
        self.0.into_inner()
    }
}

/// The serializer's storage is a `Vec<u8>` under the process's quota.
impl Sink for ZSerializer {
    type Refusal = QuotaExceeded<Infallible>;

    #[inline]
    fn put(&mut self, bytes: &[u8]) -> Result<(), Self::Refusal> {
        self.0.put(bytes)
    }

    #[inline]
    fn reserve(&mut self, n: usize) {
        self.0.reserve(n);
    }
}

/// An exact-size iterator as a `VarInt` count followed by each element, into any storage.
fn serialize_iter<W: Sink, T: Serialize, I: IntoIterator<Item = T>>(
    serializer: &mut W,
    iter: I,
) -> Result<(), W::Refusal>
where
    I::IntoIter: ExactSizeIterator,
{
    let iter = iter.into_iter();
    VarInt(iter.len()).serialize(serializer)?;
    for t in iter {
        t.serialize(serializer)?;
    }
    Ok(())
}

/// Deserializer reading from a borrowed byte slice with a position
/// cursor (the wz analogue of zenoh-ext's `ZDeserializer(ZBytesReader)`).
#[derive(Debug)]
pub struct ZDeserializer<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ZDeserializer<'a> {
    /// Create a deserializer over `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    /// Return true when every byte has been consumed.
    pub fn done(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    /// Read one value of `T`, advancing the cursor.
    pub fn deserialize<T: Deserialize>(&mut self) -> Result<T, ZDeserializeError> {
        T::deserialize(self)
    }

    /// Read a `VarInt` count and return an iterator over that many `T` —
    /// the streaming read half, and the twin of zenoh-ext's
    /// `ZDeserializer::deserialize_iter`. It reads what
    /// [`ZSerializer::serialize_iter`] wrote, which is the same framing
    /// every sequence body uses.
    ///
    /// Dropping the iterator early drains the rest of the run, so the
    /// cursor is left where a full read would have left it and the value
    /// after the sequence still parses.
    pub fn deserialize_iter<'b, T: Deserialize>(
        &'b mut self,
    ) -> Result<ZReadIter<'a, 'b, T>, ZDeserializeError> {
        let len = VarInt::<usize>::deserialize(self)?.0;
        Ok(ZReadIter {
            deserializer: self,
            len,
            _phantom: PhantomData,
        })
    }

    /// The bytes left to read, from the cursor.
    fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.pos..).unwrap_or_default()
    }
}

/// The deserializer's borrowed slice, read from its cursor.
impl Source for ZDeserializer<'_> {
    fn remaining(&self) -> usize {
        self.rest().len()
    }

    fn peek(&mut self, buf: &mut [u8]) -> usize {
        let mut rest = self.rest();
        rest.peek(buf)
    }

    fn advance(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n.min(self.remaining()));
    }
}

/// Iterator returned by [`ZDeserializer::deserialize_iter`] — the wz twin
/// of zenoh-ext's `ZReadIter`.
#[derive(Debug)]
pub struct ZReadIter<'a, 'b, T: Deserialize> {
    deserializer: &'b mut ZDeserializer<'a>,
    len: usize,
    _phantom: PhantomData<T>,
}

impl<T: Deserialize> Iterator for ZReadIter<'_, '_, T> {
    type Item = Result<T, ZDeserializeError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.len == 0 {
            return None;
        }
        self.len = self.len.saturating_sub(1);
        Some(T::deserialize(self.deserializer))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<T: Deserialize> ExactSizeIterator for ZReadIter<'_, '_, T> {}

impl<T: Deserialize> Drop for ZReadIter<'_, '_, T> {
    fn drop(&mut self) {
        self.by_ref().for_each(drop);
    }
}

/// Serialize `t` into a fresh `Vec<u8>` per the Zenoh Serialization
/// Format. Byte-identical to zenoh-ext `z_serialize(t).to_bytes()`, or refused where its
/// encoding passes the process's quota (`SERIALIZE_QUOTA_BYTES`, [`ZSerializer::serialize`]).
pub fn z_serialize<T: Serialize + ?Sized>(t: &T) -> Result<Vec<u8>, ZSerializeError> {
    let mut serializer = ZSerializer::new();
    serializer.serialize(t)?;
    Ok(serializer.finish())
}

/// Serialize `t` onto the end of `sink`, refused whole when its encoding would pass the quota
/// the storage is held to: the value is measured under the quota before a byte of it is written, so
/// a refusal ([`QuotaExceeded::Past`]) leaves the storage as it was, and it is counted
/// ([`serialize_refusals`]). What the storage under the quota refuses is answered as its own
/// ([`QuotaExceeded::Inner`]). The process's quota is [`Quota::of_process`], which
/// [`ZSerializer`] and [`z_serialize`] are held to.
pub fn serialize_into<T: Serialize + ?Sized, W: Sink>(
    t: &T,
    sink: &mut Quota<W>,
) -> Result<(), QuotaExceeded<W::Refusal>> {
    #[cfg(feature = "serialize-quota")]
    {
        let written = match (sink.quota(), sink.room()) {
            (Some(quota), Some(room)) if measures_past(t, room) => {
                Err(QuotaExceeded::Past { quota })
            }
            _ => t.serialize(sink),
        };
        if let Err(QuotaExceeded::Past { quota }) = written {
            refused(quota);
        }
        written
    }
    #[cfg(not(feature = "serialize-quota"))]
    {
        t.serialize(sink)
    }
}

/// Whether `t`'s encoding takes more than `room` bytes, found without writing it: a measure under
/// that quota refuses at the first byte past it.
#[cfg(feature = "serialize-quota")]
fn measures_past<T: Serialize + ?Sized>(t: &T, room: usize) -> bool {
    t.serialize(&mut Quota::new(Measure::new(), room)).is_err()
}

/// Count a value refused past `quota`, and say so at the first refusal and at each doubling, so a
/// program that keeps writing past the quota does not flood the log.
#[cfg(feature = "serialize-quota")]
fn refused(quota: usize) {
    SERIALIZE_REFUSALS.bump();
    let so_far = SERIALIZE_REFUSALS.get();
    if so_far.is_power_of_two() {
        crate::diag_warn!(
            "serde_codec: refused a value past the serialization quota of {quota} bytes; \
             {so_far} refused so far"
        );
    }
}

/// The values [`serialize_into`] and [`ZSerializer::serialize_iter`] refused in this process.
#[cfg(feature = "serialize-quota")]
static SERIALIZE_REFUSALS: Counter = Counter::new();

/// How many values a serializer has refused in this process, because their encoding would
/// pass the build's quota: what tells an operator the quota was reached. Only rises; none in a
/// build whose serializers keep no quota.
pub fn serialize_refusals() -> usize {
    #[cfg(feature = "serialize-quota")]
    {
        SERIALIZE_REFUSALS.get()
    }
    #[cfg(not(feature = "serialize-quota"))]
    {
        0
    }
}

/// Deserialize one `T` from `bytes`. Fails if `bytes` is malformed, too
/// short, or carries trailing bytes after `T` (the zenoh-ext
/// `!done()` trailing-byte reject, serialization.rs:146-148).
pub fn z_deserialize<T: Deserialize>(bytes: &[u8]) -> Result<T, ZDeserializeError> {
    let mut deserializer = ZDeserializer::new(bytes);
    let t = T::deserialize(&mut deserializer)?;
    if !deserializer.done() {
        return Err(ZDeserializeError);
    }
    Ok(t)
}

/// LEB128-style variable-length wrapper used for length prefixes. Only
/// `VarInt<usize>` is serializable, matching zenoh-ext (serialization.rs:550).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarInt<T>(pub T);

impl Serialize for VarInt<usize> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        put_varint(serializer, self.0 as u64)
    }
}

impl Deserialize for VarInt<usize> {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        // Refused where it is cut short or passes 64 bits, the cursor where it was.
        let n = take_varint(deserializer).ok_or(ZDeserializeError)?;
        Ok(VarInt(usize::try_from(n).map_err(|_| ZDeserializeError)?))
    }
}

macro_rules! impl_num {
    ($($ty:ty),* $(,)?) => {$(
        impl Serialize for $ty {
            #[inline]
            fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
                put_fixed(*self, serializer)
            }

            /// The bulk write: the run's bytes gathered in blocks, one write to the storage per
            /// block (`serde_format::put_run`). Upstream transmutes the slice to its
            /// little-endian bytes (`unsafe { slice.align_to().1 }`); the run here is the same
            /// bytes by the format's rules, on any target.
            #[inline]
            fn serialize_n<W: Sink>(slice: &[Self], serializer: &mut W) -> Result<(), W::Refusal> {
                put_run(slice, serializer)
            }
        }
        impl Deserialize for $ty {
            #[inline]
            fn deserialize(
                deserializer: &mut ZDeserializer<'_>,
            ) -> Result<Self, ZDeserializeError> {
                take_fixed(deserializer).ok_or(ZDeserializeError)
            }

            /// The bulk read: the run's whole byte span is checked against the bytes left ONCE,
            /// before anything is allocated, so a malformed length cannot drive a reservation
            /// past the input the way it could in the generic path.
            #[inline]
            fn deserialize_n(
                len: usize,
                deserializer: &mut ZDeserializer<'_>,
            ) -> Result<Vec<Self>, ZDeserializeError> {
                let span = len
                    .checked_mul(<$ty as FixedWidth>::WIDTH)
                    .ok_or(ZDeserializeError)?;
                if deserializer.remaining() < span {
                    return Err(ZDeserializeError);
                }
                let mut out = alloc::vec![<$ty>::default(); len];
                take_run(deserializer, &mut out).ok_or(ZDeserializeError)?;
                Ok(out)
            }
        }
    )*};
}
// Each through the serialization format's rules (`crate::serde_format::FixedWidth`): the ten of 64
// bits or fewer by the SCE documents, the two of 128 bits by hand.
impl_num!(i8, i16, i32, i64, i128, u8, u16, u32, u64, u128, f32, f64);

impl Serialize for bool {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serializer.put(&[bool_byte(*self)])
    }
}
impl Deserialize for bool {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        bool_of(u8::deserialize(deserializer)?).ok_or(ZDeserializeError)
    }
}

fn serialize_slice<T: Serialize, W: Sink>(
    slice: &[T],
    serializer: &mut W,
) -> Result<(), W::Refusal> {
    VarInt(slice.len()).serialize(serializer)?;
    T::serialize_n(slice, serializer)
}

fn deserialize_slice<T: Deserialize>(
    deserializer: &mut ZDeserializer<'_>,
) -> Result<Vec<T>, ZDeserializeError> {
    let len = VarInt::<usize>::deserialize(deserializer)?.0;
    T::deserialize_n(len, deserializer)
}

impl<T: Serialize> Serialize for [T] {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_slice(self, serializer)
    }
}
impl<T: Serialize, const N: usize> Serialize for [T; N] {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_slice(self.as_slice(), serializer)
    }
}
impl<T: Deserialize, const N: usize> Deserialize for [T; N] {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        // The length prefix must name EXACTLY N, the same reject upstream
        // makes before it reads a single element.
        if VarInt::<usize>::deserialize(deserializer)?.0 != N {
            return Err(ZDeserializeError);
        }
        let elems = T::deserialize_n(N, deserializer)?;
        // `deserialize_n` returned N elements or errored, so the convert
        // cannot fail; `map_err` rather than `unwrap` keeps the `T: Debug`
        // bound upstream's `MaybeUninit` route also avoids.
        <[T; N]>::try_from(elems).map_err(|_| ZDeserializeError)
    }
}
impl<'a, T: Serialize + 'a> Serialize for Cow<'a, [T]>
where
    [T]: alloc::borrow::ToOwned,
{
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_slice(self, serializer)
    }
}
impl<T: Serialize> Serialize for Box<[T]> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_slice(self, serializer)
    }
}
impl<T: Deserialize> Deserialize for Box<[T]> {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        Ok(deserialize_slice(deserializer)?.into_boxed_slice())
    }
}
impl<T: Serialize> Serialize for Vec<T> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_slice(self, serializer)
    }
}
impl<T: Deserialize> Deserialize for Vec<T> {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        deserialize_slice(deserializer)
    }
}

impl Serialize for str {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        self.as_bytes().serialize(serializer)
    }
}
impl Serialize for Cow<'_, str> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        self.as_bytes().serialize(serializer)
    }
}
impl Serialize for String {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        self.as_bytes().serialize(serializer)
    }
}
impl Deserialize for String {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        String::from_utf8(Vec::<u8>::deserialize(deserializer)?).map_err(|_| ZDeserializeError)
    }
}

impl<T: Serialize + Eq + Hash, S> Serialize for HashSet<T, S> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_iter(serializer, self)
    }
}
impl<T: Deserialize + Eq + Hash, S: BuildHasher + Default> Deserialize for HashSet<T, S> {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl<T: Serialize + Ord> Serialize for BTreeSet<T> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_iter(serializer, self)
    }
}
impl<T: Deserialize + Ord> Deserialize for BTreeSet<T> {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl<K: Serialize + Eq + Hash, V: Serialize, S> Serialize for HashMap<K, V, S> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_iter(serializer, self)
    }
}
impl<K: Deserialize + Eq + Hash, V: Deserialize, S: BuildHasher + Default> Deserialize
    for HashMap<K, V, S>
{
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl<K: Serialize + Ord, V: Serialize> Serialize for BTreeMap<K, V> {
    fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
        serialize_iter(serializer, self)
    }
}
impl<K: Deserialize + Ord, V: Deserialize> Deserialize for BTreeMap<K, V> {
    fn deserialize(deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}

macro_rules! impl_tuple {
    ($($ty:ident $idx:tt),+) => {
        impl<$($ty: Serialize),+> Serialize for ($($ty,)+) {
            fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
                $(self.$idx.serialize(serializer)?;)+
                Ok(())
            }
        }
        impl<$($ty: Deserialize),+> Deserialize for ($($ty,)+) {
            fn deserialize(
                deserializer: &mut ZDeserializer<'_>,
            ) -> Result<Self, ZDeserializeError> {
                Ok(($($ty::deserialize(deserializer)?,)+))
            }
        }
    };
}
/// The empty tuple: zero fields concatenated is zero bytes. Upstream's
/// `impl_tuple!` recursion emits this arity first (its `@@` arm with an
/// empty type list), so `z_serialize(&())` is an empty payload there too.
impl Serialize for () {
    fn serialize<W: Sink>(&self, _serializer: &mut W) -> Result<(), W::Refusal> {
        Ok(())
    }
}
impl Deserialize for () {
    fn deserialize(_deserializer: &mut ZDeserializer<'_>) -> Result<Self, ZDeserializeError> {
        Ok(())
    }
}

impl_tuple!(T0 0);
impl_tuple!(T0 0, T1 1);
impl_tuple!(T0 0, T1 1, T2 2);
impl_tuple!(T0 0, T1 1, T2 2, T3 3);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9, T10 10);
impl_tuple!(T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9, T10 10, T11 11);
impl_tuple!(
    T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9, T10 10, T11 11, T12 12
);
impl_tuple!(
    T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9, T10 10, T11 11, T12 12,
    T13 13
);
impl_tuple!(
    T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9, T10 10, T11 11, T12 12,
    T13 13, T14 14
);
impl_tuple!(
    T0 0, T1 1, T2 2, T3 3, T4 4, T5 5, T6 6, T7 7, T8 8, T9 9, T10 10, T11 11, T12 12,
    T13 13, T14 14, T15 15
);

#[cfg(test)]
mod tests {
    use super::*;

    /// `t` as [`z_serialize`] writes it, under no quota as every test runs.
    fn serialized<T: Serialize + ?Sized>(t: &T) -> Vec<u8> {
        z_serialize(t).expect("a test runs under no serialization quota")
    }
    use alloc::{string::ToString, vec};

    /// Canonical LEB128 written by hand, the encoder the documents replaced: kept as the tests'
    /// oracle of what the documents write, so a change to either reds here.
    fn write_leb128(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut byte = (v as u8) & 0x7f;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if v == 0 {
                return;
            }
        }
    }

    /// The text of the generated unit `$name` of `out/wz-session-core/`, with its name.
    macro_rules! unit {
        ($name:literal) => {
            (
                $name,
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../out/wz-session-core/",
                    $name,
                    ".rs"
                )),
            )
        };
    }

    /// The exact byte vectors from zenoh-ext serialization.rs:653-673
    /// (`binary_format` test). Locks wz's emit to zenoh's wire bytes.
    #[test]
    fn binary_format_matches_zenoh_golden_vectors() {
        let i1: i32 = 1234566;
        assert_eq!(serialized(&i1), vec![134, 214, 18, 0]);
        let i2: i32 = -49245;
        assert_eq!(serialized(&i2), vec![163, 63, 255, 255]);
        let s: &str = "test";
        assert_eq!(serialized(s), vec![4, 116, 101, 115, 116]);
        let t: (u16, f32, &str) = (500, 1234.0, "test");
        assert_eq!(
            serialized(&t),
            vec![244, 1, 0, 64, 154, 68, 4, 116, 101, 115, 116]
        );
        let v: Vec<i64> = vec![-100, 500, 100000, -20000000];
        assert_eq!(
            serialized(&v),
            vec![
                4, 156, 255, 255, 255, 255, 255, 255, 255, 244, 1, 0, 0, 0, 0, 0, 0, 160, 134, 1,
                0, 0, 0, 0, 0, 0, 211, 206, 254, 255, 255, 255, 255
            ]
        );
        let vp: Vec<(&str, i16)> = vec![("s1", 10), ("s2", -10000)];
        assert_eq!(
            serialized(&vp),
            vec![2, 2, 115, 49, 10, 0, 2, 115, 50, 240, 216]
        );
    }

    /// The §5.25 heartbeat path: `z_serialize::<u32>(last_sn)` is a bare
    /// 4-byte little-endian u32 (no length prefix), decoded back by
    /// `z_deserialize::<u32>` (zenoh advanced_publisher.rs:394,
    /// advanced_subscriber.rs:1075).
    #[test]
    fn heartbeat_u32_roundtrips_as_4_le_bytes() {
        let last_sn: u32 = 0x4000;
        let bytes = serialized(&last_sn);
        assert_eq!(bytes, vec![0x00, 0x40, 0x00, 0x00]);
        assert_eq!(z_deserialize::<u32>(&bytes).unwrap(), 0x4000);
        assert_eq!(
            z_deserialize::<u32>(&serialized(&u32::MAX)).unwrap(),
            u32::MAX
        );
        assert_eq!(z_deserialize::<u32>(&serialized(&0u32)).unwrap(), 0);
    }

    #[test]
    fn scalar_and_collection_roundtrips() {
        assert!(z_deserialize::<bool>(&serialized(&true)).unwrap());
        assert!(!z_deserialize::<bool>(&serialized(&false)).unwrap());
        assert_eq!(
            z_deserialize::<i128>(&serialized(&i128::MIN)).unwrap(),
            i128::MIN
        );
        assert_eq!(
            z_deserialize::<String>(&serialized(&"héllo".to_string())).unwrap(),
            "héllo"
        );
        let v: Vec<u32> = vec![1, 2, 3, 100000];
        assert_eq!(z_deserialize::<Vec<u32>>(&serialized(&v)).unwrap(), v);
        let tup: (u8, String, bool) = (7, "x".to_string(), true);
        assert_eq!(
            z_deserialize::<(u8, String, bool)>(&serialized(&tup)).unwrap(),
            tup
        );
    }

    /// `BTreeMap` / `BTreeSet` carry a `VarInt` count then elements —
    /// the deterministic-ordered replacement for zenoh's `HashMap`.
    #[test]
    fn btree_roundtrips_deterministically() {
        let mut map = BTreeMap::new();
        map.insert(2u32, "two".to_string());
        map.insert(1u32, "one".to_string());
        let bytes = serialized(&map);
        // VarInt(2) then ascending keys (BTreeMap order): 1, "one", 2, "two".
        assert_eq!(bytes[0], 2);
        assert_eq!(z_deserialize::<BTreeMap<u32, String>>(&bytes).unwrap(), map);

        let set: BTreeSet<u16> = [5u16, 1, 3].into_iter().collect();
        assert_eq!(
            z_deserialize::<BTreeSet<u16>>(&serialized(&set)).unwrap(),
            set
        );
    }

    #[test]
    fn varint_roundtrips_to_usize_max() {
        for v in [0usize, 1, 127, 128, 16384, usize::MAX] {
            let bytes = serialized(&VarInt(v));
            assert_eq!(z_deserialize::<VarInt<usize>>(&bytes).unwrap(), VarInt(v));
        }
    }

    /// R2362 — `VarInt` is CANONICAL LEB128, not the protocol `ZInt` VLE.
    ///
    /// The two agree below `2^63` and part above it: LEB128 spends seven
    /// data bits per byte, so `u64::MAX` is TEN bytes of `0xff` capped by
    /// a `0x01`, where [`crate::vle`] packs the ninth byte with eight data
    /// bits and stops at NINE. `VarInt` is public `Serialize` surface, so
    /// that difference is reachable through the API and not only through
    /// length prefixes. Routing this back through `crate::vle` reds here.
    ///
    /// `VarInt` is `VarInt<usize>` only, as upstream's is, so the split is
    /// reachable through it where `usize` is 64 bits. On a 32-bit host its
    /// largest value is `2^32 - 1`, five LEB128 bytes, which is the encoding
    /// upstream's `leb128::write::unsigned(len as u64)` gives there too: the
    /// writer takes a `u64` and nothing is cut. The writer itself is held at
    /// `u64::MAX` on every host.
    #[test]
    fn varint_is_leb128_not_the_protocol_vle() {
        // `u64::MAX`, the value that separates the two encodings.
        let ten: Vec<u8> = vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        let mut leb = alloc::vec::Vec::new();
        write_leb128(&mut leb, u64::MAX);
        assert_eq!(
            leb, ten,
            "u64::MAX is ten LEB128 bytes; the protocol VLE would emit nine",
        );
        // The public type at its largest value on this host.
        let widest = serialized(&VarInt(usize::MAX));
        match usize::BITS {
            64 => assert_eq!(widest, ten, "VarInt(usize::MAX) is u64::MAX here"),
            32 => assert_eq!(
                widest,
                vec![0xff, 0xff, 0xff, 0xff, 0x0f],
                "VarInt(usize::MAX) is 2^32 - 1 here, five LEB128 bytes"
            ),
            other => panic!("no expectation for a {other}-bit usize"),
        }
        assert_eq!(
            z_deserialize::<VarInt<usize>>(&widest).unwrap(),
            VarInt(usize::MAX)
        );
        // The protocol VLE's nine-byte form must NOT decode as this value:
        // it is a different encoding, and reading it as LEB128 is a short,
        // wrong number followed by trailing bytes.
        let mut vle_form = alloc::vec::Vec::new();
        crate::vle::encode_vle_u64_into(&mut vle_form, u64::MAX);
        assert_eq!(
            vle_form.len(),
            9,
            "the protocol VLE caps a u64 at nine bytes"
        );
        assert_ne!(vle_form, leb);
        assert!(z_deserialize::<VarInt<usize>>(&vle_form).is_err());

        // Below the split the two agree, which is why every length prefix
        // in the golden vectors is unchanged; through `VarInt` wherever the
        // value is a `usize` of this host.
        for v in [0u64, 1, 127, 128, 300, 16384, (1u64 << 63) - 1] {
            let mut vle = alloc::vec::Vec::new();
            crate::vle::encode_vle_u64_into(&mut vle, v);
            let mut leb = alloc::vec::Vec::new();
            write_leb128(&mut leb, v);
            assert_eq!(leb, vle, "value {v}");
            if let Ok(n) = usize::try_from(v) {
                assert_eq!(serialized(&VarInt(n)), vle, "VarInt({v})");
            }
        }

        // A value past this host's `usize` is refused, not cut: 2^32 in
        // LEB128 reads as a `VarInt` only where `usize` holds it.
        let mut past_u32 = alloc::vec::Vec::new();
        write_leb128(&mut past_u32, 1 << 32);
        assert_eq!(
            z_deserialize::<VarInt<usize>>(&past_u32).is_ok(),
            usize::try_from(1u64 << 32).is_ok()
        );

        // The overflow reject `leb128::read::unsigned` makes at shift 63.
        assert!(z_deserialize::<VarInt<usize>>(&[
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02
        ])
        .is_err());
    }

    /// R2362 — the arities upstream's `impl_tuple!` recursion covers:
    /// zero through sixteen. wz stopped at eight, so a nine-field tuple
    /// was not serializable at all.
    #[test]
    fn tuple_arities_zero_and_nine_through_sixteen() {
        // The element type is spelled out: an empty `vec![]` is ambiguous once
        // the crate's feature union pulls a second `PartialEq<_>` for `u8`
        // into scope (`serde_json::Value`), and the narrower single-feature
        // build this test was first run under could not see that.
        let empty: Vec<u8> = Vec::new();
        assert_eq!(serialized(&()), empty);
        assert_eq!(z_deserialize::<()>(&[]).unwrap(), ());

        type Nine = (u8, u8, u8, u8, u8, u8, u8, u8, u8);
        let nine: Nine = (1, 2, 3, 4, 5, 6, 7, 8, 9);
        assert_eq!(serialized(&nine), vec![1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(z_deserialize::<Nine>(&serialized(&nine)).unwrap(), nine);

        #[rustfmt::skip]
        type Sixteen = (
            u8, u8, u8, u8, u8, u8, u8, u8,
            u8, u8, u8, u8, u8, u8, u8, u16,
        );
        let sixteen: Sixteen = (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0x0102);
        assert_eq!(
            serialized(&sixteen),
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0x02, 0x01],
            "tuple fields concatenate with no framing, the last one little-endian",
        );
        // `core` stops implementing `Debug` / `PartialEq` for tuples at
        // arity twelve, so the read back is compared by re-serializing it
        // rather than by `assert_eq!` on the tuple itself.
        let Ok(back) = z_deserialize::<Sixteen>(&serialized(&sixteen)) else {
            panic!("a sixteen-field tuple must deserialize");
        };
        assert_eq!(serialized(&back), serialized(&sixteen));
    }

    /// R2362 — the four sequence carriers upstream serializes and wz did
    /// not: `[T; N]`, `Box<[T]>`, `Cow<[T]>` and `Cow<str>`. All four
    /// share `Vec`'s framing, so the assertion is byte equality with the
    /// `Vec` form plus the round trip for the two readable ones.
    #[test]
    fn array_box_and_cow_carriers_share_the_vec_framing() {
        let arr: [u16; 3] = [1, 2, 3];
        let as_vec: Vec<u16> = vec![1, 2, 3];
        assert_eq!(serialized(&arr), serialized(&as_vec));
        assert_eq!(z_deserialize::<[u16; 3]>(&serialized(&arr)).unwrap(), arr);
        // A length prefix that does not name N is refused before any
        // element is read (upstream's own N-mismatch reject).
        assert!(z_deserialize::<[u16; 4]>(&serialized(&arr)).is_err());
        assert!(z_deserialize::<[u16; 2]>(&serialized(&arr)).is_err());

        let boxed: Box<[u16]> = as_vec.clone().into_boxed_slice();
        assert_eq!(serialized(&boxed), serialized(&as_vec));
        assert_eq!(
            z_deserialize::<Box<[u16]>>(&serialized(&boxed)).unwrap(),
            boxed
        );

        let borrowed: Cow<'_, [u16]> = Cow::Borrowed(&as_vec);
        let owned: Cow<'_, [u16]> = Cow::Owned(as_vec.clone());
        assert_eq!(serialized(&borrowed), serialized(&as_vec));
        assert_eq!(serialized(&owned), serialized(&as_vec));

        let cow_str: Cow<'_, str> = Cow::Borrowed("test");
        assert_eq!(serialized(&cow_str), vec![4, 116, 101, 115, 116]);
        assert_eq!(serialized(&cow_str), serialized(&"test".to_string()));
    }

    /// R2362 — the hash containers. wz's are `hashbrown`'s (this crate is
    /// `no_std` and already carries the dependency), and their wire form
    /// is the same `VarInt` count plus entries every collection uses, so a
    /// `HashMap` and the `BTreeMap` holding the same single entry emit the
    /// same bytes.
    #[test]
    fn hash_containers_share_the_collection_framing() {
        let mut hset: HashSet<u16> = HashSet::new();
        hset.insert(7);
        let bset: BTreeSet<u16> = [7u16].into_iter().collect();
        assert_eq!(serialized(&hset), serialized(&bset));
        assert_eq!(
            z_deserialize::<HashSet<u16>>(&serialized(&hset)).unwrap(),
            hset
        );

        let mut hmap: HashMap<u16, String> = HashMap::new();
        hmap.insert(1, "one".to_string());
        let mut bmap: BTreeMap<u16, String> = BTreeMap::new();
        bmap.insert(1, "one".to_string());
        assert_eq!(serialized(&hmap), serialized(&bmap));
        assert_eq!(
            z_deserialize::<HashMap<u16, String>>(&serialized(&hmap)).unwrap(),
            hmap
        );

        // Multi-entry: iteration order is the hasher's, so the assertion
        // is the round trip rather than the bytes.
        let many: HashMap<u32, u32> = (0u32..8).map(|k| (k, k * 3)).collect();
        assert_eq!(
            z_deserialize::<HashMap<u32, u32>>(&serialized(&many)).unwrap(),
            many
        );
    }

    /// R2362 — the streaming read half. `deserialize_iter` reads what
    /// `serialize_iter` wrote, and dropping it early DRAINS the rest of
    /// the run so the value after the sequence still parses.
    #[test]
    fn deserialize_iter_streams_and_drains_on_drop() {
        let mut s = ZSerializer::new();
        s.serialize_iter([10u16, 20, 30])
            .expect("a test runs under no serialization quota");
        s.serialize(0xabcdu16)
            .expect("a test runs under no serialization quota");
        let bytes = s.finish();

        let mut d = ZDeserializer::new(&bytes);
        let it = d.deserialize_iter::<u16>().unwrap();
        assert_eq!(it.len(), 3);
        let read: Result<Vec<u16>, _> = it.collect();
        assert_eq!(read.unwrap(), vec![10, 20, 30]);
        assert_eq!(d.deserialize::<u16>().unwrap(), 0xabcd);
        assert!(d.done());

        // Early drop: take one element, drop the iterator, and the tail
        // value must still be where it was.
        let mut d = ZDeserializer::new(&bytes);
        {
            let mut it = d.deserialize_iter::<u16>().unwrap();
            assert_eq!(it.next().unwrap().unwrap(), 10);
        }
        assert_eq!(d.deserialize::<u16>().unwrap(), 0xabcd);
        assert!(d.done());
    }

    /// R2362 — the bulk hooks are WIRED, not merely declared. The proof
    /// is a type whose overrides emit and consume a different shape than
    /// `len` calls to the single-value methods: if `serialize_slice` /
    /// `deserialize_slice` went back to a plain loop, the run would carry
    /// the single-value bytes and this reds.
    #[test]
    fn sequence_bodies_go_through_the_bulk_hooks() {
        #[derive(Debug, PartialEq, Eq)]
        struct Marked(u8);

        impl Serialize for Marked {
            fn serialize<W: Sink>(&self, serializer: &mut W) -> Result<(), W::Refusal> {
                // Single-value form: the byte, tagged 0xA0.
                0xa0u8.serialize(serializer)?;
                self.0.serialize(serializer)
            }
            fn serialize_n<W: Sink>(slice: &[Self], serializer: &mut W) -> Result<(), W::Refusal> {
                // Bulk form: one 0xB0 marker, then the bare bytes.
                0xb0u8.serialize(serializer)?;
                for m in slice {
                    m.0.serialize(serializer)?;
                }
                Ok(())
            }
        }
        impl Deserialize for Marked {
            fn deserialize(
                deserializer: &mut ZDeserializer<'_>,
            ) -> Result<Self, ZDeserializeError> {
                if u8::deserialize(deserializer)? != 0xa0 {
                    return Err(ZDeserializeError);
                }
                Ok(Marked(u8::deserialize(deserializer)?))
            }
            fn deserialize_n(
                len: usize,
                deserializer: &mut ZDeserializer<'_>,
            ) -> Result<Vec<Self>, ZDeserializeError> {
                if u8::deserialize(deserializer)? != 0xb0 {
                    return Err(ZDeserializeError);
                }
                let mut out = Vec::new();
                for _ in 0..len {
                    out.push(Marked(u8::deserialize(deserializer)?));
                }
                Ok(out)
            }
        }

        let v = vec![Marked(1), Marked(2)];
        // VarInt(2), the BULK marker, then the two bare bytes. A plain
        // per-element loop would have written 0xa0 twice instead.
        assert_eq!(serialized(&v), vec![2, 0xb0, 1, 2]);
        assert_eq!(z_deserialize::<Vec<Marked>>(&serialized(&v)).unwrap(), v);
        // The single-value path is still reachable and still tagged 0xA0.
        assert_eq!(serialized(&Marked(9)), vec![0xa0, 9]);
    }

    /// R2362 — the numeric bulk read is bounds-checked over the WHOLE run
    /// before it allocates, so a length prefix that overruns the buffer
    /// fails without a large reservation.
    #[test]
    fn numeric_bulk_read_rejects_an_overrunning_length() {
        // VarInt(0xffff_ffff) then two bytes: the span check fails first.
        let mut bytes = alloc::vec::Vec::new();
        write_leb128(&mut bytes, 0xffff_ffff);
        bytes.extend_from_slice(&[1, 2]);
        assert!(z_deserialize::<Vec<u64>>(&bytes).is_err());
        // The honest form still round-trips through the same path.
        let v: Vec<u64> = vec![1, 2, u64::MAX];
        assert_eq!(z_deserialize::<Vec<u64>>(&serialized(&v)).unwrap(), v);
    }

    /// R2362 — wz has no `ZBytes`, and that is a CONTAINER rename rather
    /// than a missing format. Upstream's `impl Serialize for ZBytes`
    /// writes `VarInt(len)` then the raw bytes; wz's payload container is
    /// `Vec<u8>` and its impl writes exactly that.
    #[test]
    fn zbytes_container_shape_is_the_vec_u8_impl() {
        let payload: Vec<u8> = vec![0xde, 0xad, 0xbe, 0xef];
        let mut expected = alloc::vec::Vec::new();
        write_leb128(&mut expected, payload.len() as u64);
        expected.extend_from_slice(&payload);
        assert_eq!(serialized(&payload), expected);
        assert_eq!(
            z_deserialize::<Vec<u8>>(&serialized(&payload)).unwrap(),
            payload
        );
    }

    #[test]
    fn rejects_trailing_bytes_truncation_and_bad_bool() {
        // Trailing byte after a u32 (the !done() reject).
        assert!(z_deserialize::<u32>(&[1, 0, 0, 0, 99]).is_err());
        // Truncated u32 (only 3 bytes).
        assert!(z_deserialize::<u32>(&[1, 0, 0]).is_err());
        // bool byte must be 0 or 1.
        assert!(z_deserialize::<bool>(&[2]).is_err());
        // A length prefix that overruns the buffer.
        assert!(z_deserialize::<Vec<u8>>(&[5, 1, 2]).is_err());
    }

    /// Every fixed-width number of 64 bits or fewer goes through the instances of the documents:
    /// its bytes are the little-endian bytes of its bits, and they read back to the value, at each
    /// edge of its range.
    #[test]
    fn fixed_width_numbers_are_their_bits_little_endian_through_the_instances() {
        macro_rules! edges {
            ($($ty:ty),*) => {$(
                for v in [<$ty>::MIN, <$ty>::MAX, <$ty>::default()] {
                    let bytes = serialized(&v);
                    assert_eq!(bytes, v.to_le_bytes().to_vec(), "{} {v}", stringify!($ty));
                    assert_eq!(z_deserialize::<$ty>(&bytes).unwrap(), v, "{}", stringify!($ty));
                }
            )*};
        }
        edges!(u8, u16, u32, u64, i8, i16, i32, i64, f32, f64);
        assert_eq!(serialized(&0x0201u16), vec![0x01, 0x02]);
        assert_eq!(serialized(&-2i16), vec![0xfe, 0xff]);
        assert_eq!(serialized(&1.0f32), vec![0x00, 0x00, 0x80, 0x3f]);
        assert_eq!(serialized(&-0.0f64), vec![0, 0, 0, 0, 0, 0, 0, 0x80]);
        // A NaN keeps its payload: the bits are written, not the value.
        let nan = f64::from_bits(0x7ff8_0000_0000_0001);
        let read = z_deserialize::<f64>(&serialized(&nan)).unwrap();
        assert_eq!(read.to_bits(), nan.to_bits());
        // The bulk paths go through the same instances.
        let run: Vec<i16> = vec![-2, 0x0201, i16::MIN];
        let bytes = serialized(&run);
        assert_eq!(bytes, vec![3, 0xfe, 0xff, 0x01, 0x02, 0x00, 0x80]);
        assert_eq!(z_deserialize::<Vec<i16>>(&bytes).unwrap(), run);
    }

    /// Fewer bytes than a number's width are refused by the value document, and the cursor stays
    /// where it was, so the bytes still read as a narrower number.
    #[test]
    fn fixed_width_number_short_of_its_width_is_refused_and_the_cursor_stays() {
        assert!(z_deserialize::<u8>(&[]).is_err());
        assert!(z_deserialize::<u16>(&[1]).is_err());
        assert!(z_deserialize::<i32>(&[1, 2, 3]).is_err());
        assert!(z_deserialize::<f64>(&[0; 7]).is_err());
        let mut d = ZDeserializer::new(&[1, 2, 3]);
        assert!(d.deserialize::<u32>().is_err());
        assert_eq!(d.deserialize::<u16>().unwrap(), 0x0201);
        assert_eq!(d.deserialize::<u8>().unwrap(), 3);
        assert!(d.done());
    }

    /// The byte document answers byte `k` of the bits below the width and 0 past it.
    #[test]
    fn fixed_width_byte_unit_answers_zero_past_the_width() {
        use crate::serde_format::format::serde_unsigned_byte_t1_wn5_uint8::serde_unsigned_byte_t1_wn5_uint8 as byte8;
        use crate::serde_format::format::serde_unsigned_byte_t1_wn6_uint64::serde_unsigned_byte_t1_wn6_uint64 as byte64;
        assert_eq!(byte8(0xab, 0), 0xab);
        assert_eq!(byte8(0xab, 1), 0);
        assert_eq!(byte64(0x0807_0605_0403_0201, 0), 0x01);
        assert_eq!(byte64(0x0807_0605_0403_0201, 7), 0x08);
        assert_eq!(byte64(0x0807_0605_0403_0201, 8), 0);
        assert_eq!(byte64(u64::MAX, u32::MAX), 0);
    }

    /// The generated units hold no allocator and no `std` (docs/design/sce-generic-instances.md,
    /// section 4.4): what the MCU preset links.
    #[test]
    fn fixed_width_units_name_no_allocator_and_no_std() {
        for (name, text) in [
            unit!("serde_unsigned_byte_t1_wn5_uint8"),
            unit!("serde_unsigned_byte_t1_wn6_uint16"),
            unit!("serde_unsigned_byte_t1_wn6_uint32"),
            unit!("serde_unsigned_byte_t1_wn6_uint64"),
            unit!("serde_unsigned_value_t1_wn5_uint8"),
            unit!("serde_unsigned_value_t1_wn6_uint16"),
            unit!("serde_unsigned_value_t1_wn6_uint32"),
            unit!("serde_unsigned_value_t1_wn6_uint64"),
        ] {
            for word in ["std::", "alloc::", "Vec<", "Box<"] {
                assert!(!text.contains(word), "{name} names {word}");
            }
        }
    }

    /// The `VarInt` the documents write is canonical LEB128 at every length from one byte to ten,
    /// and reads back to its value.
    #[test]
    fn document_varint_is_canonical_leb128_at_every_length() {
        use crate::serde_format::format::serde_leb128_byte::serde_leb128_byte as byte;
        use crate::serde_format::format::serde_leb128_length::serde_leb128_length as length;
        for n in 1..=10u32 {
            // The least value of n bytes, and the greatest.
            let least = if n == 1 { 0 } else { 1u64 << (7 * (n - 1)) };
            let most = if n == 10 {
                u64::MAX
            } else {
                (1u64 << (7 * n)) - 1
            };
            for value in [least, most] {
                assert_eq!(length(value), n, "length of {value}");
                let mut expected = Vec::new();
                write_leb128(&mut expected, value);
                let written: Vec<u8> = (0..n).map(|k| byte(value, k)).collect();
                assert_eq!(written, expected, "bytes of {value}");
                if let Ok(as_usize) = usize::try_from(value) {
                    let bytes = serialized(&VarInt(as_usize));
                    assert_eq!(bytes, expected, "VarInt({value})");
                    assert_eq!(
                        z_deserialize::<VarInt<usize>>(&bytes).unwrap(),
                        VarInt(as_usize)
                    );
                }
            }
        }
        // No byte of the format stands past the tenth.
        assert_eq!(byte(u64::MAX, 10), 0);
        assert_eq!(byte(u64::MAX, u32::MAX), 0);
        assert_eq!(byte(300, 0), 0xac);
        assert_eq!(byte(300, 1), 0x02);
    }

    /// A `VarInt` cut short, or one whose tenth byte holds bits past 64, is refused and the cursor
    /// stays; a longer encoding than the canonical one reads as the value it states.
    #[test]
    fn document_varint_refusals_keep_the_cursor_and_longer_forms_read() {
        assert!(z_deserialize::<VarInt<usize>>(&[]).is_err());
        assert!(z_deserialize::<VarInt<usize>>(&[0x80]).is_err());
        let mut past = vec![0xff; 9];
        past.push(0x02);
        assert!(z_deserialize::<VarInt<usize>>(&past).is_err());
        assert!(z_deserialize::<VarInt<usize>>(&[0xff; 10]).is_err());
        let mut d = ZDeserializer::new(&[0x80]);
        assert!(d.deserialize::<VarInt<usize>>().is_err());
        assert_eq!(d.deserialize::<u8>().unwrap(), 0x80);
        assert!(d.done());
        let mut d = ZDeserializer::new(&[0x80, 0x00, 0x07]);
        assert_eq!(d.deserialize::<VarInt<usize>>().unwrap(), VarInt(0));
        assert_eq!(d.deserialize::<u8>().unwrap(), 7);
        assert!(d.done());
    }

    /// A `bool` is one byte, 1 or 0, by the documents; any other byte is refused.
    #[test]
    fn document_bool_is_one_byte_of_one_or_zero() {
        assert_eq!(serialized(&true), vec![1]);
        assert_eq!(serialized(&false), vec![0]);
        assert!(z_deserialize::<bool>(&[1]).unwrap());
        assert!(!z_deserialize::<bool>(&[0]).unwrap());
        for refused in [2u8, 0x80, 0xff] {
            assert!(z_deserialize::<bool>(&[refused]).is_err(), "{refused}");
        }
        assert!(z_deserialize::<bool>(&[]).is_err());
    }

    /// The `VarInt` and `bool` units hold no allocator and no `std`
    /// (docs/design/sce-generic-instances.md, section 4.4).
    #[test]
    fn document_units_of_varint_and_bool_name_no_allocator_and_no_std() {
        for (name, text) in [
            unit!("serde_leb128_length"),
            unit!("serde_leb128_byte"),
            unit!("serde_leb128_value"),
            unit!("serde_leb128_read"),
            unit!("serde_bool_byte"),
            unit!("serde_bool_value"),
        ] {
            for word in ["std::", "alloc::", "Vec<", "Box<"] {
                assert!(!text.contains(word), "{name} names {word}");
            }
        }
    }

    /// A value past the quota is refused whole and counted, the storage left as it was; one within
    /// it is written as `z_serialize` writes it, and so is any under no quota.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn quota_refuses_a_value_past_it_whole_and_counts_it() {
        let value: Vec<u32> = vec![1, 2, 3];
        // A count byte and twelve.
        let encoded = serialized(&value);
        assert_eq!(encoded.len(), 13);
        let mut sink = Quota::new(Vec::<u8>::new(), 13);
        assert_eq!(serialize_into(&7u8, &mut sink), Ok(()));
        let before = serialize_refusals();
        assert_eq!(
            serialize_into(&value, &mut sink),
            Err(QuotaExceeded::Past { quota: 13 })
        );
        assert!(serialize_refusals() > before);
        // Refused whole: the byte before it is all there is, and twelve more still fit.
        assert_eq!(sink.get_ref().as_slice(), [7]);
        assert_eq!(serialize_into(&vec![9u8; 11], &mut sink), Ok(()));
        assert_eq!(serialize_into(&(), &mut sink), Ok(()));
        assert_eq!(
            serialize_into(&false, &mut sink),
            Err(QuotaExceeded::Past { quota: 13 })
        );
        let mut expected = vec![7u8, 11];
        expected.extend_from_slice(&[9; 11]);
        assert_eq!(sink.into_inner(), expected);
        // No quota: nothing is refused, and the bytes are the same.
        let mut unbounded = Quota::unbounded(Vec::<u8>::new());
        assert_eq!(serialize_into(&value, &mut unbounded), Ok(()));
        assert_eq!(unbounded.into_inner(), encoded);
        // Every preset states none: the build's quota refuses nothing.
        assert_eq!(crate::caps::SERIALIZE_QUOTA_BYTES, 0);
        let mut door = Quota::held_to(Vec::<u8>::new(), &crate::process_limits::ProcessRows::BUILD);
        assert_eq!(serialize_into(&value, &mut door), Ok(()));
        assert_eq!(door.into_inner(), encoded);
    }

    /// A serializer under a quota refuses a value past it whole, the bytes before it kept, and a
    /// run of a collection past it whole as well, what it wrote of the run let go and its quota
    /// given back, and counts both; one made with nothing stated is under none. Turned red by a
    /// `serialize` that writes past the quota, or a `serialize_iter` that keeps part of a run.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn a_serializer_refuses_a_value_past_its_quota_whole() {
        let mut serializer = ZSerializer(Quota::new(Vec::new(), 7));
        assert_eq!(serializer.serialize(1u32), Ok(()));
        let before = serialize_refusals();
        assert_eq!(
            serializer.serialize((1u8, 2u16, 3u8)),
            Err(ZSerializeError { quota: 7 }),
            "four bytes in the three left"
        );
        assert_eq!(
            serializer
                .serialize_iter([1u8, 2, 3])
                .map_err(|refused| refused.quota()),
            Err(7),
            "a count and three bytes in the three left"
        );
        assert!(serialize_refusals() >= before + 2);
        assert_eq!(serializer.serialize_iter([5u8, 6]), Ok(()));
        assert_eq!(serializer.serialize(()), Ok(()), "nothing fits in nothing");
        assert_eq!(serializer.serialize(7u8), Err(ZSerializeError { quota: 7 }));
        assert_eq!(serializer.finish(), [1, 0, 0, 0, 2, 5, 6]);
        assert_eq!(
            ZSerializer::new().0.quota(),
            None,
            "every preset states no quota"
        );
    }

    /// A value within the quota that the storage under it refuses is answered as that storage's
    /// refusal, not as the quota's.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn quota_answers_the_storage_refusal_as_its_own() {
        let mut storage = [0u8; 4];
        let mut sink = Quota::new(crate::serde_format::Lent::new(&mut storage), 8);
        assert_eq!(
            serialize_into(&u64::MAX, &mut sink),
            Err(QuotaExceeded::Inner(crate::serde_format::Full))
        );
        assert_eq!(serialize_into(&u32::MAX, &mut sink), Ok(()));
        assert_eq!(sink.get_ref().written(), [0xff; 4]);
    }

    /// A build whose serializers keep no quota makes no refusal: its serializer's `Result` is the
    /// size of what it holds, the error arm a value no serializer can make, and it writes what
    /// `z_serialize` writes. Turned red by an error a serializer of that build can make.
    #[cfg(not(feature = "serialize-quota"))]
    #[test]
    fn a_build_without_a_quota_refuses_no_value() {
        assert_eq!(core::mem::size_of::<Result<(), ZSerializeError>>(), 0);
        let mut serializer = ZSerializer::new();
        assert_eq!(serializer.0.quota(), None);
        let Ok(()) = serializer.serialize(vec![1u32, 2, 3]);
        let Ok(()) = serializer.serialize_iter([5u8, 6]);
        assert_eq!(
            serializer.finish(),
            [serialized(&vec![1u32, 2, 3]), vec![2, 5, 6]].concat()
        );
        assert_eq!(serialize_refusals(), 0);
    }
}
