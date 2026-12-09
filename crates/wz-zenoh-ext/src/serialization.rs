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
// src/serialization.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). A number's bytes, a
// LEB128 length and a bool are written and read by the session core's rules of the format
// (`wz_session_core::serde_format`) in place of `to_le_bytes` and the `leb128` crate, a run of
// numbers is written and read in blocks by those rules in place of transmuting the slice, a
// sequence whose length is more than the bytes left is read without reserving that length first,
// a dropped `ZReadIter` stops at an element that fails at the end of the payload, a serializer is
// held to the process's quota of serialized bytes where `serialize-quota` is on
// (`ZSerializer::try_serialize` and `ZSerializeError`, wz's own), and upstream's tests are
// replaced by `serialization/tests.rs`.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    convert::Infallible,
    fmt,
    hash::Hash,
    io::{Read, Seek, SeekFrom, Write},
    marker::PhantomData,
    mem::MaybeUninit,
};

#[cfg(feature = "serialize-quota")]
pub use wz_session_core::serde_codec::ZSerializeError;
use wz_session_core::serde_format::{
    bool_byte, bool_of, put_fixed, put_run, put_varint, take_fixed, take_run, take_varint, Quota,
    QuotaExceeded, Sink, Source,
};
use zenoh::bytes::{ZBytes, ZBytesReader, ZBytesWriter};

// The payload a serializer writes, as storage the process's quota is held over. Its refusal is what
// `ZBytesWriter` declares as a `std::io::Write`, which this file unwraps where upstream's does.
#[derive(Debug)]
struct Payload(ZBytesWriter);

impl Sink for Payload {
    type Refusal = std::io::Error;

    #[inline]
    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.write_all(bytes)
    }
}

// What the format's rules write into: the serializer's payload, or the count of a value measured
// before it is written. A private adapter, not an impl on `ZSerializer`, so the public surface
// stays upstream's.
struct Writer<'s>(&'s mut ZSerializer);

impl Sink for Writer<'_> {
    type Refusal = std::io::Error;

    #[inline]
    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.put(bytes)
    }
}

// The deserializer's reader as a source of the format's rules: a peek reads and seeks back.
struct Reader<'r, 'a>(&'r mut ZBytesReader<'a>);

impl Source for Reader<'_, '_> {
    fn remaining(&self) -> usize {
        self.0.remaining()
    }

    fn peek(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.0.remaining());
        if self.0.read_exact(&mut buf[..n]).is_err() {
            return 0;
        }
        let back = self.0.seek(SeekFrom::Current(-(n as i64)));
        debug_assert!(
            back.is_ok(),
            "a reader seeks back over the bytes it has just read"
        );
        n
    }

    fn advance(&mut self, n: usize) {
        let moved = self.0.seek(SeekFrom::Current(n as i64));
        debug_assert!(
            moved.is_ok(),
            "a reader moves past the bytes a peek has shown"
        );
    }

    fn take(&mut self, buf: &mut [u8]) -> bool {
        buf.len() <= self.0.remaining() && self.0.read_exact(buf).is_ok()
    }
}

/// What upstream's serializer, whose signature refuses nothing, does with a value past the
/// process's quota: it panics, naming the limit, its value and the form that answers the refusal
/// instead, as `Vec::push` aborts where `Vec::try_reserve` answers.
#[cfg(feature = "serialize-quota")]
#[cold]
#[track_caller]
fn past_the_quota(quota: usize) -> ! {
    panic!(
        "a value passes SERIALIZE_QUOTA_BYTES, the process's quota of {quota} bytes a serializer \
         takes: ZSerializer::try_serialize answers it as an error"
    )
}

/// Error occurring in deserialization.
#[derive(Debug)]
pub struct ZDeserializeError;
impl fmt::Display for ZDeserializeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "deserialization error")
    }
}
impl std::error::Error for ZDeserializeError {}

fn default_serialize_n<T: Serialize>(slice: &[T], serializer: &mut ZSerializer) {
    for t in slice {
        t.serialize(serializer)
    }
}

/// Serialization implementation.
///
/// See [Zenoh serialization format RFC][1].
///
/// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
pub trait Serialize {
    /// Serialize the given object into a [`ZSerializer`].
    ///
    /// User may prefer to use [`ZSerializer::serialize`] instead of this function.
    fn serialize(&self, serializer: &mut ZSerializer);
    #[doc(hidden)]
    fn serialize_n(slice: &[Self], serializer: &mut ZSerializer)
    where
        Self: Sized,
    {
        default_serialize_n(slice, serializer);
    }
}
impl<T: Serialize + ?Sized> Serialize for &T {
    fn serialize(&self, serializer: &mut ZSerializer) {
        T::serialize(*self, serializer)
    }
}

fn default_deserialize_n<T: Deserialize>(
    in_place: &mut [T],
    deserializer: &mut ZDeserializer,
) -> Result<(), ZDeserializeError> {
    for t in in_place {
        *t = T::deserialize(deserializer)?;
    }
    Ok(())
}

fn default_deserialize_n_uninit<'a, T: Deserialize>(
    in_place: &'a mut [MaybeUninit<T>],
    deserializer: &mut ZDeserializer,
) -> Result<&'a mut [T], ZDeserializeError> {
    for t in in_place.iter_mut() {
        t.write(T::deserialize(deserializer)?);
    }
    // SAFETY: all members of the slices have been initialized
    Ok(unsafe { &mut *(in_place as *mut [MaybeUninit<T>] as *mut [T]) })
}

/// Deserialization implementation.
///
/// See [Zenoh serialization format RFC][1].
///
/// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
pub trait Deserialize: Sized {
    /// Deserialize the given type from a [`ZDeserializer`].
    ///
    /// User may prefer to use [`ZDeserializer::deserialize`] instead of this function.
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError>;
    #[doc(hidden)]
    fn deserialize_n(
        in_place: &mut [Self],
        deserializer: &mut ZDeserializer,
    ) -> Result<(), ZDeserializeError> {
        default_deserialize_n(in_place, deserializer)
    }
    #[doc(hidden)]
    fn deserialize_n_uninit<'a>(
        in_place: &'a mut [MaybeUninit<Self>],
        deserializer: &mut ZDeserializer,
    ) -> Result<&'a mut [Self], ZDeserializeError> {
        default_deserialize_n_uninit(in_place, deserializer)
    }
}

/// Serialize an object according to the [Zenoh serialization format][1].
///
/// Serialization doesn't take the ownership of the data.
///
/// This function takes any type implementing the [`Serialize`] trait and
/// creates [`ZBytes`] containing the serialized data.
/// This trait is implemented for all the primitive types (integers, floats, bool) and
/// standard collections (arrays, slices, `Vec`, `String`, `HashMap`, `HashSet`, etc)
/// and could be implemented for user-defined types.
///
/// # Examples
///
/// ```rust
/// use zenoh_ext::*;
/// let zbytes = z_serialize(&(42i32, vec![1u8, 2, 3]));
/// assert_eq!(z_deserialize::<(i32, Vec<u8>)>(&zbytes).unwrap(), (42i32, vec![1u8, 2, 3]));
/// ```
///
/// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
pub fn z_serialize<T: Serialize + ?Sized>(t: &T) -> ZBytes {
    let mut serializer = ZSerializer::new();
    serializer.serialize(t);
    serializer.finish()
}

/// Deserialize an object according to the [Zenoh serialization format][1].
///
/// The destination type is given as a type parameter. If the data cannot be
/// deserialized into the given type, an error is returned.
///
/// # Examples
///
/// ```rust
/// use zenoh_ext::*;
/// let zbytes = z_serialize(&(42i32, vec![1u8, 2, 3]));
/// assert_eq!(z_deserialize::<(i32, Vec<u8>)>(&zbytes).unwrap(), (42i32, vec![1u8, 2, 3]));
/// ```
///
/// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
pub fn z_deserialize<T: Deserialize>(zbytes: &ZBytes) -> Result<T, ZDeserializeError> {
    let mut deserializer = ZDeserializer::new(zbytes);
    let t = T::deserialize(&mut deserializer)?;
    if !deserializer.done() {
        return Err(ZDeserializeError);
    }
    Ok(t)
}

/// Serializer implementing the [Zenoh serialization format][1].
///
/// Serializing objects one after the other is equivalent to serialize a tuple of these objects.
///
/// # Examples
///
/// ```rust
/// use zenoh_ext::*;
/// let mut serializer = ZSerializer::new();
/// serializer.serialize(42i32);
/// serializer.serialize(vec![1u8, 2, 3]);
/// let zbytes = serializer.finish();
/// assert_eq!(z_deserialize::<(i32, Vec<u8>)>(&zbytes).unwrap(), (42i32, vec![1u8, 2, 3]));
/// ```
///
/// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
#[derive(Debug)]
pub struct ZSerializer {
    /// The payload, under the process's quota as it held it when the serializer was made.
    payload: Quota<Payload>,
    /// The count of the value being measured before it is written, which its writes go to.
    #[cfg(feature = "serialize-quota")]
    measuring: Option<wz_session_core::serde_format::Measure>,
    /// Whether a value measured within the quota is being written, so the values it is made of
    /// are not measured again.
    #[cfg(feature = "serialize-quota")]
    admitted: bool,
}

impl ZSerializer {
    /// Instantiate a [`ZSerializer`], under the process's quota of serialized bytes as it holds
    /// it now.
    pub fn new() -> Self {
        Self::over(Quota::of_process(Payload(ZBytes::writer())))
    }

    /// A serializer writing into `payload`.
    fn over(payload: Quota<Payload>) -> Self {
        Self {
            payload,
            #[cfg(feature = "serialize-quota")]
            measuring: None,
            #[cfg(feature = "serialize-quota")]
            admitted: false,
        }
    }

    /// Serialize the given object into a [`ZSerializer`].
    ///
    /// Serialization doesn't take the ownership of the data.
    ///
    /// # Panics
    /// Where `serialize-quota` is on and its encoding passes the process's quota of serialized
    /// bytes, which `try_serialize` answers as an error.
    pub fn serialize<T: Serialize>(&mut self, t: T) {
        #[cfg(feature = "serialize-quota")]
        if let Err(refused) = self.try_serialize(t) {
            past_the_quota(refused.quota());
        }
        // Without the quota there is nothing to refuse, and no door beside upstream's: the
        // surface is upstream's alone.
        #[cfg(not(feature = "serialize-quota"))]
        t.serialize(self);
    }

    /// Serialize the given object, or refuse it whole, writing nothing of it, where its encoding
    /// passes the process's quota of serialized bytes: it is measured before it is written. wz's
    /// own, beside upstream's [`Self::serialize`], as `Vec::try_reserve` is beside `Vec::push`.
    #[cfg(feature = "serialize-quota")]
    pub fn try_serialize<T: Serialize>(&mut self, t: T) -> Result<(), ZSerializeError> {
        if let (false, false, Some(quota), Some(room)) = (
            self.admitted,
            self.measuring.is_some(),
            self.payload.quota(),
            self.payload.room(),
        ) {
            self.measuring = Some(wz_session_core::serde_format::Measure::new());
            t.serialize(self);
            let measured = self.measuring.take().map_or(0, |count| count.bytes());
            if measured > room {
                return Err(QuotaExceeded::<Infallible>::Past { quota }.into());
            }
            self.admitted = true;
            t.serialize(self);
            self.admitted = false;
            return Ok(());
        }
        t.serialize(self);
        Ok(())
    }

    /// Write `bytes`: counted while a value is measured, and otherwise into the payload. A write
    /// past the quota is reached only outside a measured value, by a type's `serialize` called
    /// on its own, and panics, as [`Self::serialize`] does.
    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        #[cfg(feature = "serialize-quota")]
        if let Some(count) = self.measuring.as_mut() {
            count.take(bytes.len());
            return Ok(());
        }
        match self.payload.put(bytes) {
            Ok(()) => Ok(()),
            #[cfg(feature = "serialize-quota")]
            Err(QuotaExceeded::Past { quota }) => past_the_quota(quota),
            Err(QuotaExceeded::Inner(refused)) => Err(refused),
        }
    }

    /// Append `bytes` as slices of the payload, held to the quota as a write is.
    fn append(&mut self, bytes: ZBytes) {
        let n = bytes.len();
        #[cfg(feature = "serialize-quota")]
        if let Some(count) = self.measuring.as_mut() {
            count.take(n);
            return;
        }
        let appended = self.payload.take_with(n, |payload| {
            payload.0.append(bytes);
            Ok::<(), Infallible>(())
        });
        match appended {
            Ok(()) => {}
            #[cfg(feature = "serialize-quota")]
            Err(QuotaExceeded::Past { quota }) => past_the_quota(quota),
            Err(QuotaExceeded::Inner(never)) => match never {},
        }
    }

    /// Serialize the given iterator into a [`ZSerializer`].
    ///
    /// Sequence serialized with this method may be deserialized with [`ZDeserializer::deserialize_iter`].
    /// See [Zenoh serialization format RFC][1].
    ///
    /// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md#sequences
    pub fn serialize_iter<T: Serialize, I: IntoIterator<Item = T>>(&mut self, iter: I)
    where
        I::IntoIter: ExactSizeIterator,
    {
        let iter = iter.into_iter();
        self.serialize(VarInt(iter.len()));
        for t in iter {
            t.serialize(self);
        }
    }

    /// Finish serialization by returning a [`ZBytes`].
    pub fn finish(self) -> ZBytes {
        self.payload.into_inner().0.finish()
    }
}

impl Default for ZSerializer {
    fn default() -> Self {
        Self::new()
    }
}

impl From<ZSerializer> for ZBytes {
    fn from(value: ZSerializer) -> Self {
        value.finish()
    }
}

/// Deserializer implementing the [Zenoh serialization format][1].
///
/// Deserializing objects one after the other is equivalent to serialize a tuple of these objects.
///
/// # Examples
///
/// ```rust
/// use zenoh_ext::*;
/// let zbytes = z_serialize(&(42i32, vec![1u8, 2, 3]));
/// let mut deserializer = ZDeserializer::new(&zbytes);
/// assert_eq!(deserializer.deserialize::<i32>().unwrap(), 42i32);
/// assert_eq!(deserializer.deserialize::<Vec<u8>>().unwrap(), vec![1u8, 2, 3]);
/// assert!(deserializer.done())
/// ```
///
/// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md
#[derive(Debug)]
pub struct ZDeserializer<'a>(ZBytesReader<'a>);

impl<'a> ZDeserializer<'a> {
    /// Instantiate a [`ZDeserializer`] from a [`ZBytes`].
    pub fn new(zbytes: &'a ZBytes) -> Self {
        Self(zbytes.reader())
    }

    /// Return true if there is no data left to deserialize.
    pub fn done(&self) -> bool {
        self.0.is_empty()
    }

    /// Deserialize the given type from a [`ZDeserializer`].
    pub fn deserialize<T: Deserialize>(&mut self) -> Result<T, ZDeserializeError> {
        T::deserialize(self)
    }

    /// Deserialize an iterator into a [`ZDeserializer`].
    ///
    /// Sequence deserialized with this method may have been serialized with [`ZSerializer::serialize_iter`].
    /// See [Zenoh serialization format RFC][1].
    ///
    /// [1]: https://github.com/eclipse-zenoh/roadmap/blob/main/rfcs/ALL/Serialization.md#sequences
    pub fn deserialize_iter<'b, T: Deserialize>(
        &'b mut self,
    ) -> Result<ZReadIter<'a, 'b, T>, ZDeserializeError> {
        let len = <VarInt<usize>>::deserialize(self)?.0;
        Ok(ZReadIter {
            deserializer: self,
            len,
            _phantom: PhantomData,
        })
    }
}

/// Iterator returned by [`ZDeserializer::deserialize_iter`].
pub struct ZReadIter<'a, 'b, T: Deserialize> {
    deserializer: &'b mut ZDeserializer<'a>,
    len: usize,
    _phantom: PhantomData<T>,
}

impl<T: Deserialize> fmt::Debug for ZReadIter<'_, '_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZReadIter")
            .field("deserializer", &"..")
            .field("len", &self.len)
            .finish()
    }
}

impl<T: Deserialize> Iterator for ZReadIter<'_, '_, T> {
    type Item = Result<T, ZDeserializeError>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(T::deserialize(self.deserializer))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<T: Deserialize> ExactSizeIterator for ZReadIter<'_, '_, T> {}

impl<T: Deserialize> Drop for ZReadIter<'_, '_, T> {
    fn drop(&mut self) {
        // An element that fails with no byte left fails the same way for every one after it, so
        // the rest of a count read from the payload is not walked one failure at a time.
        while let Some(item) = self.next() {
            if item.is_err() && self.deserializer.done() {
                break;
            }
        }
    }
}

impl Serialize for ZBytes {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serializer.serialize(VarInt(self.len()));
        serializer.append(self.clone());
    }
}

macro_rules! impl_num {
    ($($ty:ty),* $(,)?) => {$(
        impl Serialize for $ty {
            fn serialize(&self, serializer: &mut ZSerializer) {
                put_fixed(*self, &mut Writer(serializer)).unwrap();
            }
            // The run's bytes by the format's rules, gathered in blocks: what upstream writes by
            // transmuting the slice on a little-endian target, on any target.
            fn serialize_n(slice: &[Self], serializer: &mut ZSerializer) where Self: Sized {
                put_run(slice, &mut Writer(serializer)).unwrap();
            }
        }
        impl Deserialize for $ty {
            fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
                take_fixed(&mut Reader(&mut deserializer.0)).ok_or(ZDeserializeError)
            }
            fn deserialize_n(in_place: &mut [Self], deserializer: &mut ZDeserializer) -> Result<(), ZDeserializeError> {
                take_run(&mut Reader(&mut deserializer.0), in_place).ok_or(ZDeserializeError)
            }
            fn deserialize_n_uninit<'a>(in_place: &'a mut [MaybeUninit<Self>], deserializer: &mut ZDeserializer) -> Result<&'a mut [Self], ZDeserializeError> {
                // A run is read into initialized memory, so the slice is filled first.
                in_place.fill(MaybeUninit::new(Self::default()));
                // SAFETY: all members of the slices have been initialized
                let initialized = unsafe { &mut *(in_place as *mut [MaybeUninit<Self>] as *mut [Self]) };
                Self::deserialize_n(initialized, deserializer)?;
                Ok(initialized)
            }
        }
    )*};
}
impl_num!(i8, i16, i32, i64, i128, u8, u16, u32, u64, u128, f32, f64);

impl Serialize for bool {
    fn serialize(&self, serializer: &mut ZSerializer) {
        bool_byte(*self).serialize(serializer);
    }
}
impl Deserialize for bool {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        bool_of(u8::deserialize(deserializer)?).ok_or(ZDeserializeError)
    }
}

fn serialize_slice<T: Serialize>(slice: &[T], serializer: &mut ZSerializer) {
    serializer.serialize(VarInt(slice.len()));
    T::serialize_n(slice, serializer);
}

fn deserialize_slice<T: Deserialize>(
    deserializer: &mut ZDeserializer,
) -> Result<Box<[T]>, ZDeserializeError> {
    let len = <VarInt<usize>>::deserialize(deserializer)?.0;
    // The length comes from the payload, so it does not size an allocation larger than the bytes
    // left could fill: past them the elements are read one at a time, and the first one missing
    // fails the read where upstream's `Vec::with_capacity` panics or aborts first.
    if len > deserializer.0.remaining() && std::mem::size_of::<T>() != 0 {
        let mut vec = Vec::new();
        for _ in 0..len {
            vec.push(T::deserialize(deserializer)?);
        }
        return Ok(vec.into_boxed_slice());
    }
    let mut vec = Vec::with_capacity(len);
    let slice = T::deserialize_n_uninit(&mut vec.spare_capacity_mut()[..len], deserializer)?;
    let (slice_ptr, slice_len) = (slice.as_ptr(), slice.len());
    assert_eq!((slice_ptr, slice_len), (vec.as_ptr(), len));
    // SAFETY: assertion checks the returned slice is vector's one, and it's returned initialized
    unsafe { vec.set_len(len) };
    Ok(vec.into_boxed_slice())
}

impl<T: Serialize> Serialize for [T] {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serialize_slice(self, serializer);
    }
}
impl<T: Serialize, const N: usize> Serialize for [T; N] {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serialize_slice(self.as_slice(), serializer);
    }
}
impl<'a, T: Serialize + 'a> Serialize for Cow<'a, [T]>
where
    [T]: ToOwned,
{
    fn serialize(&self, serializer: &mut ZSerializer) {
        serialize_slice(self, serializer);
    }
}
impl<T: Serialize> Serialize for Box<[T]> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serialize_slice(self, serializer);
    }
}
impl<T: Deserialize> Deserialize for Box<[T]> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        deserialize_slice(deserializer)
    }
}
impl<T: Serialize> Serialize for Vec<T> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serialize_slice(self, serializer)
    }
}
impl<T: Deserialize, const N: usize> Deserialize for [T; N] {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        if <VarInt<usize>>::deserialize(deserializer)?.0 != N {
            return Err(ZDeserializeError);
        }
        let mut array = std::array::from_fn(|_| MaybeUninit::uninit());
        let slice = T::deserialize_n_uninit(&mut array, deserializer)?;
        let (slice_ptr, slice_len) = (slice.as_ptr(), slice.len());
        assert_eq!((slice_ptr, slice_len), (array.as_ptr().cast::<T>(), N));
        // SAFETY: assertion checks the returned slice is array's one, and it's returned initialized
        Ok(array.map(|t| unsafe { t.assume_init() }))
    }
}
impl<T: Deserialize> Deserialize for Vec<T> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        Ok(deserialize_slice(deserializer)?.into_vec())
    }
}
impl<T: Serialize + Eq + Hash> Serialize for HashSet<T> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serializer.serialize_iter(self);
    }
}
impl<T: Deserialize + Eq + Hash> Deserialize for HashSet<T> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl<T: Serialize + Ord> Serialize for BTreeSet<T> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serializer.serialize_iter(self);
    }
}
impl<T: Deserialize + Ord> Deserialize for BTreeSet<T> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl<K: Serialize + Eq + Hash, V: Serialize> Serialize for HashMap<K, V> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serializer.serialize_iter(self);
    }
}
impl<K: Deserialize + Eq + Hash, V: Deserialize> Deserialize for HashMap<K, V> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl<K: Serialize + Ord, V: Serialize> Serialize for BTreeMap<K, V> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        serializer.serialize_iter(self);
    }
}
impl<K: Deserialize + Ord, V: Deserialize> Deserialize for BTreeMap<K, V> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        deserializer.deserialize_iter()?.collect()
    }
}
impl Serialize for str {
    fn serialize(&self, serializer: &mut ZSerializer) {
        self.as_bytes().serialize(serializer);
    }
}
impl Serialize for Cow<'_, str> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        self.as_bytes().serialize(serializer);
    }
}
impl Serialize for String {
    fn serialize(&self, serializer: &mut ZSerializer) {
        self.as_bytes().serialize(serializer);
    }
}
impl Deserialize for String {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        String::from_utf8(Deserialize::deserialize(deserializer)?).or(Err(ZDeserializeError))
    }
}

macro_rules! impl_tuple {
    ($($ty:ident/$i:tt),* $(,)?) => {
        impl_tuple!(@;$($ty/$i),*);
    };
    (@$($ty:ident/$i:tt),*; $next:ident/$next_i:tt $(, $remain:ident/$remain_i:tt)*) => {
        impl_tuple!(@@$($ty/$i),*);
        impl_tuple!(@$($ty/$i,)* $next/$next_i; $($remain/$remain_i),*);
    };
    (@$($ty:ident/$i:tt),*;) => {
        impl_tuple!(@@$($ty/$i),*);
    };
    (@@$($ty:ident/$i:tt),* $(,)?) => {
        #[allow(unused)]
        impl<$($ty: Serialize),*> Serialize for ($($ty,)*) {
            fn serialize(&self, serializer: &mut ZSerializer) {
                $(self.$i.serialize(serializer);)*
            }
        }
        #[allow(unused)]
        impl<$($ty: Deserialize),*> Deserialize for ($($ty,)*) {
            fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
                Ok(($($ty::deserialize(deserializer)?,)*))
            }
        }
    };
}
impl_tuple!(
    T0 / 0,
    T1 / 1,
    T2 / 2,
    T3 / 3,
    T4 / 4,
    T5 / 5,
    T6 / 6,
    T7 / 7,
    T8 / 8,
    T9 / 9,
    T10 / 10,
    T11 / 11,
    T12 / 12,
    T13 / 13,
    T14 / 14,
    T15 / 15,
);

/// The [LEB128](https://en.wikipedia.org/wiki/LEB128) variable-length integer encoding.
///
/// The `zenoh-ext` implements serialization and deserialization of integers in variable-length `LEB128` format.
/// Currently it's implemented for `usize` only using the wrapper struct `VarInt<usize>`:
/// the traits [`Serialize`] and [`Deserialize`] are implemented for `VarInt<usize>` in the
/// encoding of the [leb128](https://crates.io/crates/leb128) crate.
///
/// This is used internally for serializing lengths of sequences (slices, `Vec`, `String`, `HashMap`, etc)
/// and could be used by users to serialize integer values in a more compact way.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarInt<T>(pub T);
impl Serialize for VarInt<usize> {
    fn serialize(&self, serializer: &mut ZSerializer) {
        put_varint(&mut Writer(serializer), self.0 as u64).unwrap();
    }
}
impl Deserialize for VarInt<usize> {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, ZDeserializeError> {
        let n = take_varint(&mut Reader(&mut deserializer.0)).ok_or(ZDeserializeError)?;
        Ok(VarInt(<usize>::try_from(n).or(Err(ZDeserializeError))?))
    }
}

#[cfg(test)]
mod tests;
