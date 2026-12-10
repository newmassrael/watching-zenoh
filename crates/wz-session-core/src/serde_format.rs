// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The serialization format's rules over any storage: the bytes of a fixed-width number, of a run
//! of them, of a `VarInt` and of a `bool`, written into a [`Sink`] and read from a [`Source`] by
//! the SCE documents `sources/algorithms/serde_*.scxml` (docs/design/sce-generic-instances.md).
//!
//! The codec of this crate (`crate::serde_codec`) writes into a `Vec<u8>`, zenoh-ext's into
//! `ZBytes`, each C ABI's serializer into its writer, and an image without an allocator into
//! storage it lends ([`Lent`]): each is a sink, and the rules are one. What a storage refuses is in its type ([`Sink::Refusal`]): storage that
//! grows refuses nothing (`Infallible`), lent storage refuses a write past its end ([`Full`]), and
//! a quota is a storage of its own over another ([`Quota`]).

#[cfg(any(feature = "alloc", test))]
use alloc::vec::Vec;
use core::convert::Infallible;
use core::fmt;

/// The documents, generated into `out/wz-session-core/` by the xtask: the fixed-width numbers of
/// 64 bits or fewer, each document instantiated at the four unsigned widths, the `VarInt` and the
/// `bool`. One directory, so a unit names the record it returns as its sibling
/// (`super::serde_leb128_read`).
pub(crate) mod format {
    macro_rules! generated {
        ($($name:ident),* $(,)?) => {
            $(
                #[allow(dead_code, clippy::all)]
                pub(crate) mod $name {
                    include!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../out/wz-session-core/",
                        stringify!($name),
                        ".rs"
                    ));
                }
            )*
        };
    }
    generated!(
        serde_unsigned_byte_t1_wn5_uint8,
        serde_unsigned_byte_t1_wn6_uint16,
        serde_unsigned_byte_t1_wn6_uint32,
        serde_unsigned_byte_t1_wn6_uint64,
        serde_unsigned_value_t1_wn5_uint8,
        serde_unsigned_value_t1_wn6_uint16,
        serde_unsigned_value_t1_wn6_uint32,
        serde_unsigned_value_t1_wn6_uint64,
        serde_leb128_length,
        serde_leb128_byte,
        serde_leb128_value,
        serde_leb128_read,
        serde_bool_byte,
        serde_bool_value,
    );
}

/// The most bytes one `VarInt` takes: ten LEB128 bytes for a value of 2^63 or more, the bound of
/// `serde_leb128_value`'s bytes.
pub const VARINT_MAX: usize = 10;

/// The widest fixed-width number, `i128` and `u128`.
pub const FIXED_MAX: usize = 16;

/// The bytes a run of fixed-width numbers is gathered into on the stack before one write to the
/// storage, and taken into before it is read: the block of [`put_run`] and [`take_run`].
///
/// It trades the stack a run takes against the calls into the storage: one write per block. The
/// value is the one the block sweep of `benches/serde_numbers_cost.rs` chooses (the `block` table,
/// runs of `u8`, `u32` and `f64` written and read at blocks of 16 to 4096 bytes against a plain
/// copy); a caller with less stack to give takes a smaller block with [`put_run_in`] and
/// [`take_run_in`].
pub const RUN_BLOCK_BYTES: usize = 256;

/// A write lent storage has no room for, refused whole: nothing of it was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the storage has no room for the write")
    }
}

/// Where the format's bytes are written: the storage a serializer is given.
pub trait Sink {
    /// What a refused write answers; [`Infallible`] for storage that takes every write.
    type Refusal;

    /// Append `bytes` whole, or refuse them with nothing of them written.
    fn put(&mut self, bytes: &[u8]) -> Result<(), Self::Refusal>;

    /// Room for `n` more bytes ahead of a run of them: a hint, which a sink that does not grow
    /// ignores.
    #[inline]
    fn reserve(&mut self, _n: usize) {}
}

/// Storage that grows: it takes every write.
#[cfg(any(feature = "alloc", test))]
impl Sink for Vec<u8> {
    type Refusal = Infallible;

    #[inline]
    fn put(&mut self, bytes: &[u8]) -> Result<(), Infallible> {
        self.extend_from_slice(bytes);
        Ok(())
    }

    #[inline]
    fn reserve(&mut self, n: usize) {
        Vec::reserve(self, n);
    }
}

/// Storage a caller lends, written from its start: the sink of a build without an allocator. A
/// write past its end is refused whole.
#[derive(Debug)]
pub struct Lent<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl<'a> Lent<'a> {
    /// A sink over `bytes`, nothing written yet.
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, len: 0 }
    }

    /// What was written, from the start of the storage.
    pub fn written(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }
}

impl Sink for Lent<'_> {
    type Refusal = Full;

    fn put(&mut self, bytes: &[u8]) -> Result<(), Full> {
        let room = self
            .bytes
            .get_mut(self.len..)
            .and_then(|rest| rest.get_mut(..bytes.len()))
            .ok_or(Full)?;
        room.copy_from_slice(bytes);
        self.len = self.len.saturating_add(bytes.len());
        Ok(())
    }
}

/// Storage that keeps nothing and counts what it is given: how many bytes a value's encoding
/// takes, found without writing it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    bytes: usize,
}

impl Measure {
    /// A count of nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes given so far.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Count `n` bytes given in a form of the storage measured, not as a run of bytes (a payload
    /// appended by its slices).
    pub fn take(&mut self, n: usize) {
        self.bytes = self.bytes.saturating_add(n);
    }
}

impl Sink for Measure {
    type Refusal = Infallible;

    #[inline]
    fn put(&mut self, bytes: &[u8]) -> Result<(), Infallible> {
        self.bytes = self.bytes.saturating_add(bytes.len());
        Ok(())
    }
}

/// What storage under a [`Quota`] refuses: a write past the quota, or what the storage under it
/// refused. A build whose serializers keep no quota (without `serialize-quota`) has no write past
/// one, so over storage that refuses nothing it is a value no write makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaExceeded<R> {
    /// The write would pass the quota of this many bytes: nothing of it was written.
    #[cfg(feature = "serialize-quota")]
    Past {
        /// The quota, in bytes.
        quota: usize,
    },
    /// The storage under the quota refused the write.
    Inner(R),
}

impl<R> QuotaExceeded<R> {
    /// What the storage refused, or the quota the write would pass: how a caller answers the two
    /// apart in every build, the second being one only a build whose serializers keep a quota
    /// (`serialize-quota`) makes.
    pub fn storage_refusal(self) -> Result<R, usize> {
        match self {
            #[cfg(feature = "serialize-quota")]
            Self::Past { quota } => Err(quota),
            Self::Inner(refusal) => Ok(refusal),
        }
    }
}

impl<R: fmt::Display> fmt::Display for QuotaExceeded<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(feature = "serialize-quota")]
            Self::Past { quota } => write!(f, "the write passes the quota of {quota} bytes"),
            Self::Inner(refusal) => refusal.fmt(f),
        }
    }
}

/// Storage held to a quota: it takes at most the quota's bytes from when it was made, and a write
/// past them is refused whole. The quota is a property of the storage, so the refusal is in its
/// type ([`QuotaExceeded`]) and nothing of it is kept in the serializer.
///
/// In a build whose serializers keep no quota (without `serialize-quota`), no stage after the build
/// states one (`SERIALIZE_QUOTA_BYTES` is read by that capability alone), so it holds the storage
/// alone, in its bytes, and takes every write the storage takes.
#[derive(Debug)]
pub struct Quota<S> {
    inner: S,
    #[cfg(feature = "serialize-quota")]
    quota: Option<usize>,
    #[cfg(feature = "serialize-quota")]
    taken: usize,
}

impl<S> Quota<S> {
    /// `inner` held to `quota` bytes.
    #[cfg(feature = "serialize-quota")]
    pub fn new(inner: S, quota: usize) -> Self {
        Self {
            inner,
            quota: Some(quota),
            taken: 0,
        }
    }

    /// `inner` under no quota: it refuses only what `inner` refuses.
    pub fn unbounded(inner: S) -> Self {
        Self {
            inner,
            #[cfg(feature = "serialize-quota")]
            quota: None,
            #[cfg(feature = "serialize-quota")]
            taken: 0,
        }
    }

    /// `inner` under the quota the process's runtime limits state (`SERIALIZE_QUOTA_BYTES`, as
    /// `rows` hold it); unbounded where they state none, as every preset's build does.
    #[cfg(feature = "serialize-quota")]
    pub fn held_to(inner: S, rows: &crate::process_limits::ProcessRows) -> Self {
        match rows.serialize_quota_bytes {
            0 => Self::unbounded(inner),
            quota => Self::new(inner, quota),
        }
    }

    /// `inner` under the quota of the process's runtime limits as it holds them now
    /// (`process_limits::held_rows`): the one quota every serializer is made under, and none in a
    /// build whose serializers keep none.
    pub fn of_process(inner: S) -> Self {
        #[cfg(feature = "serialize-quota")]
        {
            Self::held_to(inner, &crate::process_limits::held_rows())
        }
        #[cfg(not(feature = "serialize-quota"))]
        {
            Self::unbounded(inner)
        }
    }

    /// Take `n` bytes under the quota through `write`, which writes them into the storage in a
    /// form of its own (a payload's slices kept as slices): refused whole, `write` not called,
    /// where they would pass the quota, and as `write` refuses, which then writes nothing.
    pub fn take_with<R>(
        &mut self,
        n: usize,
        write: impl FnOnce(&mut S) -> Result<(), R>,
    ) -> Result<(), QuotaExceeded<R>> {
        #[cfg(feature = "serialize-quota")]
        {
            let taken = self.taken.saturating_add(n);
            if let Some(quota) = self.quota.filter(|quota| taken > *quota) {
                return Err(QuotaExceeded::Past { quota });
            }
            write(&mut self.inner).map_err(QuotaExceeded::Inner)?;
            self.taken = taken;
            Ok(())
        }
        #[cfg(not(feature = "serialize-quota"))]
        {
            let _ = n;
            write(&mut self.inner).map_err(QuotaExceeded::Inner)
        }
    }

    /// The quota, in bytes; none for an unbounded one.
    pub fn quota(&self) -> Option<usize> {
        #[cfg(feature = "serialize-quota")]
        {
            self.quota
        }
        #[cfg(not(feature = "serialize-quota"))]
        {
            None
        }
    }

    /// The bytes still to be taken before the quota; none for an unbounded one.
    pub fn room(&self) -> Option<usize> {
        #[cfg(feature = "serialize-quota")]
        {
            self.quota.map(|quota| quota.saturating_sub(self.taken))
        }
        #[cfg(not(feature = "serialize-quota"))]
        {
            None
        }
    }

    /// The storage under the quota.
    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    /// The storage under the quota, the quota let go.
    pub fn into_inner(self) -> S {
        self.inner
    }
}

/// Growable storage held to a quota.
#[cfg(any(feature = "alloc", test))]
impl Quota<Vec<u8>> {
    /// Let go of what was written after the storage was `len` bytes long, the quota it took given
    /// back: how a write that cannot be measured before it is made, an iterator read once, is
    /// refused whole.
    pub fn truncate(&mut self, len: usize) {
        #[cfg(feature = "serialize-quota")]
        {
            let let_go = self.inner.len().saturating_sub(len);
            self.taken = self.taken.saturating_sub(let_go);
        }
        self.inner.truncate(len);
    }
}

impl<S: Sink> Sink for Quota<S> {
    type Refusal = QuotaExceeded<S::Refusal>;

    fn put(&mut self, bytes: &[u8]) -> Result<(), Self::Refusal> {
        self.take_with(bytes.len(), |inner| inner.put(bytes))
    }

    /// No more than the quota leaves is reserved: a run's length is the payload's word, and the
    /// quota is what bounds it.
    #[inline]
    fn reserve(&mut self, n: usize) {
        self.inner
            .reserve(self.room().map_or(n, |room| n.min(room)));
    }
}

/// Where the format's bytes are read from.
pub trait Source {
    /// The bytes left to read.
    fn remaining(&self) -> usize;

    /// Copy as many of the bytes left as fit into `buf`, from the cursor, without moving it; how
    /// many were copied.
    fn peek(&mut self, buf: &mut [u8]) -> usize;

    /// Move the cursor past `n` of the bytes a [`peek`](Self::peek) showed.
    fn advance(&mut self, n: usize);

    /// Fill `buf` from the cursor and move past it, or, where fewer bytes are left, take nothing
    /// and leave the cursor where it was.
    fn take(&mut self, buf: &mut [u8]) -> bool {
        if self.peek(buf) < buf.len() {
            return false;
        }
        self.advance(buf.len());
        true
    }
}

/// A slice read from its start, the slice moving past what was read.
impl Source for &[u8] {
    fn remaining(&self) -> usize {
        self.len()
    }

    fn peek(&mut self, buf: &mut [u8]) -> usize {
        let rest: &[u8] = self;
        let from = rest.get(..buf.len()).unwrap_or(rest);
        match buf.get_mut(..from.len()) {
            Some(to) => {
                to.copy_from_slice(from);
                from.len()
            }
            // `from` is no longer than `buf` by its choice.
            None => 0,
        }
    }

    fn advance(&mut self, n: usize) {
        let rest: &[u8] = self;
        *self = rest.get(n..).unwrap_or_default();
    }
}

/// A number the format writes in a fixed width, least significant byte first.
pub trait FixedWidth: Copy {
    /// The bytes it takes, at most [`FIXED_MAX`].
    const WIDTH: usize;

    /// Its bytes into `out`, which is [`WIDTH`](Self::WIDTH) bytes long.
    fn encode(self, out: &mut [u8]);

    /// The value of the first [`WIDTH`](Self::WIDTH) bytes of `bytes`; none where there are
    /// fewer.
    fn read(bytes: &[u8]) -> Option<Self>;
}

/// The numbers of 64 bits or fewer, by the documents at their width: a signed integer as the
/// unsigned integer of its bits, a float as its IEEE 754 bits. The reinterpretation is here; which
/// bytes in which order is the documents'.
macro_rules! fixed_by_documents {
    ($($ty:ty => $bits:ty, $byte:ident, $value:ident, $to:expr, $from:expr;)*) => {$(
        impl FixedWidth for $ty {
            const WIDTH: usize = core::mem::size_of::<$ty>();

            #[inline]
            fn encode(self, out: &mut [u8]) {
                let to: fn($ty) -> $bits = $to;
                let bits = to(self);
                // `k` runs below the width.
                for (k, b) in out.iter_mut().enumerate() {
                    *b = format::$byte::$byte(bits, k as u32);
                }
            }

            #[inline]
            fn read(bytes: &[u8]) -> Option<Self> {
                let from: fn($bits) -> $ty = $from;
                let window = bytes.get(..Self::WIDTH).unwrap_or(bytes);
                format::$value::$value(window).ok().map(from)
            }
        }
    )*};
}
fixed_by_documents! {
    u8 => u8, serde_unsigned_byte_t1_wn5_uint8, serde_unsigned_value_t1_wn5_uint8,
        |v| v, |b| b;
    u16 => u16, serde_unsigned_byte_t1_wn6_uint16, serde_unsigned_value_t1_wn6_uint16,
        |v| v, |b| b;
    u32 => u32, serde_unsigned_byte_t1_wn6_uint32, serde_unsigned_value_t1_wn6_uint32,
        |v| v, |b| b;
    u64 => u64, serde_unsigned_byte_t1_wn6_uint64, serde_unsigned_value_t1_wn6_uint64,
        |v| v, |b| b;
    i8 => u8, serde_unsigned_byte_t1_wn5_uint8, serde_unsigned_value_t1_wn5_uint8,
        |v| v as u8, |b| b as i8;
    i16 => u16, serde_unsigned_byte_t1_wn6_uint16, serde_unsigned_value_t1_wn6_uint16,
        |v| v as u16, |b| b as i16;
    i32 => u32, serde_unsigned_byte_t1_wn6_uint32, serde_unsigned_value_t1_wn6_uint32,
        |v| v as u32, |b| b as i32;
    i64 => u64, serde_unsigned_byte_t1_wn6_uint64, serde_unsigned_value_t1_wn6_uint64,
        |v| v as u64, |b| b as i64;
    f32 => u32, serde_unsigned_byte_t1_wn6_uint32, serde_unsigned_value_t1_wn6_uint32,
        f32::to_bits, f32::from_bits;
    f64 => u64, serde_unsigned_byte_t1_wn6_uint64, serde_unsigned_value_t1_wn6_uint64,
        f64::to_bits, f64::from_bits;
}

/// The 128-bit integers, written by hand: no SCE integer type holds 128 bits at the pin (a gap
/// requested of SCE, docs/design/sce-generic-instances.md section 5).
macro_rules! fixed_by_hand {
    ($($ty:ty),*) => {$(
        impl FixedWidth for $ty {
            const WIDTH: usize = core::mem::size_of::<$ty>();

            #[inline]
            fn encode(self, out: &mut [u8]) {
                out.copy_from_slice(&self.to_le_bytes());
            }

            #[inline]
            fn read(bytes: &[u8]) -> Option<Self> {
                let window = bytes.get(..Self::WIDTH)?;
                Some(<$ty>::from_le_bytes(window.try_into().ok()?))
            }
        }
    )*};
}
fixed_by_hand!(i128, u128);

/// The first [`FixedWidth::WIDTH`] bytes of `bytes`: a width is 1 to [`FIXED_MAX`] bytes, held at
/// compile time where `T` is named.
#[inline]
fn width_of<T: FixedWidth>(bytes: &mut [u8; FIXED_MAX]) -> &mut [u8] {
    const {
        assert!(
            T::WIDTH > 0 && T::WIDTH <= FIXED_MAX,
            "a number takes 1 to FIXED_MAX bytes"
        )
    };
    bytes.get_mut(..T::WIDTH).unwrap_or_default()
}

/// How many numbers of `T` a block of `BLOCK` bytes holds whole: at least one, since a block is at
/// least [`FIXED_MAX`] bytes and a width 1 to [`FIXED_MAX`], each held at compile time.
#[inline]
fn per_block<const BLOCK: usize, T: FixedWidth>() -> usize {
    const {
        assert!(BLOCK >= FIXED_MAX, "a block holds the widest number");
        assert!(
            T::WIDTH > 0 && T::WIDTH <= FIXED_MAX,
            "a number takes 1 to FIXED_MAX bytes"
        );
    };
    BLOCK.checked_div(T::WIDTH).unwrap_or(1)
}

/// The bytes of `count` numbers of `T` at the start of `block`, `count` being at most
/// [`per_block`]'s.
#[inline]
fn block_of<const BLOCK: usize, T: FixedWidth>(block: &mut [u8; BLOCK], count: usize) -> &mut [u8] {
    block
        .get_mut(..count.saturating_mul(T::WIDTH))
        .unwrap_or_default()
}

/// Write one fixed-width number into `sink`, in one write.
#[inline]
pub fn put_fixed<T: FixedWidth, S: Sink>(value: T, sink: &mut S) -> Result<(), S::Refusal> {
    let mut bytes = [0u8; FIXED_MAX];
    let bytes = width_of::<T>(&mut bytes);
    value.encode(bytes);
    sink.put(bytes)
}

/// Write a run of fixed-width numbers into `sink`: each value's bytes one after the other,
/// gathered in blocks of [`RUN_BLOCK_BYTES`].
#[inline]
pub fn put_run<T: FixedWidth, S: Sink>(run: &[T], sink: &mut S) -> Result<(), S::Refusal> {
    put_run_in::<RUN_BLOCK_BYTES, T, S>(run, sink)
}

/// [`put_run`] in blocks of `BLOCK` bytes, at least [`FIXED_MAX`]: one write to the storage per
/// block. A refusal leaves the blocks before it written.
pub fn put_run_in<const BLOCK: usize, T: FixedWidth, S: Sink>(
    run: &[T],
    sink: &mut S,
) -> Result<(), S::Refusal> {
    let per_block = per_block::<BLOCK, T>();
    sink.reserve(run.len().saturating_mul(T::WIDTH));
    let mut block = [0u8; BLOCK];
    for values in run.chunks(per_block) {
        let bytes = block_of::<BLOCK, T>(&mut block, values.len());
        for (value, out) in values.iter().zip(bytes.chunks_exact_mut(T::WIDTH)) {
            value.encode(out);
        }
        sink.put(bytes)?;
    }
    Ok(())
}

/// Read one fixed-width number from `source` and move past it; none, and the cursor where it was,
/// where fewer bytes than its width are left.
#[inline]
pub fn take_fixed<T: FixedWidth, R: Source>(source: &mut R) -> Option<T> {
    let mut bytes = [0u8; FIXED_MAX];
    let bytes = width_of::<T>(&mut bytes);
    if !source.take(bytes) {
        return None;
    }
    T::read(bytes)
}

/// Read a run of `out.len()` fixed-width numbers from `source` into `out`, taken in blocks of
/// [`RUN_BLOCK_BYTES`]; none, and the cursor where it was, where fewer bytes than the run's are
/// left.
#[inline]
pub fn take_run<T: FixedWidth, R: Source>(source: &mut R, out: &mut [T]) -> Option<()> {
    take_run_in::<RUN_BLOCK_BYTES, T, R>(source, out)
}

/// [`take_run`] in blocks of `BLOCK` bytes, at least [`FIXED_MAX`].
pub fn take_run_in<const BLOCK: usize, T: FixedWidth, R: Source>(
    source: &mut R,
    out: &mut [T],
) -> Option<()> {
    let per_block = per_block::<BLOCK, T>();
    if source.remaining() < out.len().checked_mul(T::WIDTH)? {
        return None;
    }
    let mut block = [0u8; BLOCK];
    for values in out.chunks_mut(per_block) {
        let bytes = block_of::<BLOCK, T>(&mut block, values.len());
        // The whole run is there: a block is never short.
        if !source.take(bytes) {
            return None;
        }
        for (value, b) in values.iter_mut().zip(bytes.chunks_exact(T::WIDTH)) {
            *value = T::read(b)?;
        }
    }
    Some(())
}

/// Write `value` as the format's `VarInt`, canonical LEB128, in one write.
pub fn put_varint<S: Sink>(sink: &mut S, value: u64) -> Result<(), S::Refusal> {
    let mut bytes = [0u8; VARINT_MAX];
    // At most `VARINT_MAX`, the bound of `serde_leb128_length`.
    let n = format::serde_leb128_length::serde_leb128_length(value) as usize;
    let bytes = bytes.get_mut(..n).unwrap_or_default();
    for (k, b) in bytes.iter_mut().enumerate() {
        *b = format::serde_leb128_byte::serde_leb128_byte(value, k as u32);
    }
    sink.put(bytes)
}

/// The value of the `VarInt` at the start of `bytes` and how many bytes it took; none where it is
/// cut short or passes 64 bits.
pub fn read_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let window = bytes.get(..VARINT_MAX).unwrap_or(bytes);
    let read = format::serde_leb128_value::serde_leb128_value(window).ok()?;
    Some((read.value, read.length as usize))
}

/// Read one `VarInt` from `source` and move past it; none, and the cursor where it was, where it is
/// cut short or passes 64 bits.
pub fn take_varint<R: Source>(source: &mut R) -> Option<u64> {
    let mut window = [0u8; VARINT_MAX];
    let n = source.peek(&mut window);
    let (value, length) = read_varint(window.get(..n).unwrap_or_default())?;
    source.advance(length);
    Some(value)
}

/// The byte the format writes for `value`.
pub fn bool_byte(value: bool) -> u8 {
    format::serde_bool_byte::serde_bool_byte(value)
}

/// The `bool` the format reads from `byte`; none for a byte it never writes.
pub fn bool_of(byte: u8) -> Option<bool> {
    format::serde_bool_value::serde_bool_value(byte).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lent storage takes what fits and refuses a write past its end whole.
    #[test]
    fn lent_storage_refuses_a_write_past_its_end_whole() {
        let mut storage = [0u8; 5];
        let mut sink = Lent::new(&mut storage);
        assert_eq!(put_fixed(0x0201u16, &mut sink), Ok(()));
        assert_eq!(sink.written(), [0x01, 0x02]);
        // Four more do not fit in the three left: nothing of them is written.
        assert_eq!(put_fixed(0x0605_0403u32, &mut sink), Err(Full));
        assert_eq!(sink.written(), [0x01, 0x02]);
        assert_eq!(put_varint(&mut sink, 300), Ok(()));
        assert_eq!(sink.written(), [0x01, 0x02, 0xac, 0x02]);
        assert_eq!(sink.put(&[7, 8]), Err(Full));
        assert_eq!(sink.put(&[7]), Ok(()));
        assert_eq!(sink.written(), [0x01, 0x02, 0xac, 0x02, 7]);
        assert_eq!(sink.put(&[]), Ok(()));
    }

    /// A quota is the storage's: a write past it is refused whole and named with the quota, one the
    /// storage under it refuses is named as that storage's, and it reserves no more than it has room
    /// for.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn a_quota_refuses_a_write_past_it_whole() {
        let mut sink = Quota::new(Vec::new(), 3);
        assert_eq!(sink.room(), Some(3));
        assert_eq!(sink.put(&[1, 2]), Ok(()));
        assert_eq!(sink.put(&[3, 4]), Err(QuotaExceeded::Past { quota: 3 }));
        assert_eq!(sink.get_ref().as_slice(), [1, 2]);
        assert_eq!(sink.room(), Some(1));
        sink.reserve(usize::MAX);
        assert!(sink.get_ref().capacity() < 64);
        assert_eq!(sink.put(&[3]), Ok(()));
        assert_eq!(sink.put(&[]), Ok(()));
        assert_eq!(sink.put(&[4]), Err(QuotaExceeded::Past { quota: 3 }));
        assert_eq!(sink.into_inner(), [1, 2, 3]);

        let mut storage = [0u8; 2];
        let mut lent = Quota::new(Lent::new(&mut storage), 8);
        assert_eq!(put_fixed(1u32, &mut lent), Err(QuotaExceeded::Inner(Full)));
        assert_eq!(lent.room(), Some(8));

        let mut unbounded = Quota::unbounded(Measure::new());
        assert_eq!(unbounded.room(), None);
        assert_eq!(put_run(&[0u64; 100], &mut unbounded), Ok(()));
        assert_eq!(unbounded.get_ref().bytes(), 800);
        // Every preset states no quota.
        let build = crate::process_limits::ProcessRows::BUILD;
        assert_eq!(Quota::held_to(Vec::<u8>::new(), &build).quota(), None);
    }

    /// A write in a form of the storage's own is held to the quota as a put is: refused whole past
    /// it, the storage not reached, and answered as the storage's own refusal within it.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn a_write_of_the_storages_own_form_is_held_to_the_quota() {
        let mut sink = Quota::new(Vec::<u8>::new(), 4);
        assert_eq!(
            sink.take_with(3, |inner| inner.put(&[1, 2, 3])),
            Ok::<(), QuotaExceeded<Infallible>>(())
        );
        let mut reached = false;
        assert_eq!(
            sink.take_with(2, |_| {
                reached = true;
                Ok::<(), ()>(())
            }),
            Err(QuotaExceeded::Past { quota: 4 })
        );
        assert!(
            !reached,
            "a write past the quota does not reach the storage"
        );
        assert_eq!(
            sink.take_with(1, |_| Err("full")),
            Err(QuotaExceeded::Inner("full"))
        );
        assert_eq!(sink.room(), Some(1), "a refused write takes nothing");
        assert_eq!(sink.into_inner(), [1, 2, 3]);
    }

    /// A build whose serializers keep no quota holds the storage alone, in its bytes, and answers
    /// only what the storage refuses: a serializer of the process is unbounded. Turned red by a
    /// quota that keeps a count, or a limit, in a build without the capability.
    #[cfg(not(feature = "serialize-quota"))]
    #[test]
    fn a_build_without_a_quota_holds_the_storage_alone() {
        assert_eq!(
            core::mem::size_of::<Quota<Vec<u8>>>(),
            core::mem::size_of::<Vec<u8>>()
        );
        let mut sink = Quota::of_process(Vec::new());
        assert_eq!((sink.quota(), sink.room()), (None, None));
        assert_eq!(put_run(&[0u64; 100], &mut sink), Ok(()));
        sink.truncate(8);
        assert_eq!(sink.into_inner(), [0u8; 8]);
        let mut storage = [0u8; 2];
        let mut lent = Quota::of_process(Lent::new(&mut storage));
        let refused = put_fixed(1u32, &mut lent).map_err(QuotaExceeded::storage_refusal);
        assert_eq!(refused, Err(Ok(Full)));
    }

    /// Storage is held to the quota the process's runtime limits state, not to the build's.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn storage_is_held_to_the_quota_its_limits_state() {
        let mut limits = crate::limits::RuntimeLimits::defaults();
        match limits.select_serialize_quota_bytes(5) {
            Ok(()) => {
                let stated =
                    crate::process_limits::ProcessRows::of(&limits).expect("a quota lends no rows");
                let mut sink = Quota::held_to(Vec::<u8>::new(), &stated);
                assert_eq!(sink.quota(), Some(5));
                assert_eq!(put_fixed(1u32, &mut sink), Ok(()));
                assert_eq!(
                    put_fixed(1u16, &mut sink),
                    Err(QuotaExceeded::Past { quota: 5 })
                );
            }
            // A build whose domains keep only its own values states none.
            Err(_) => assert_eq!(
                limits.serialize_quota_bytes(),
                crate::caps::SERIALIZE_QUOTA_BYTES
            ),
        }
    }

    /// A run is its values' bytes one after the other, at any block, for every width; read back
    /// at any block it is the run again, and a source shorter than the run gives nothing and keeps
    /// its cursor.
    #[test]
    fn a_run_is_its_values_bytes_at_any_block() {
        fn check<T: FixedWidth + PartialEq + core::fmt::Debug + Default>(make: fn(usize) -> T) {
            let run: Vec<T> = (0..300).map(make).collect();
            let mut each = Vec::new();
            for v in &run {
                let Ok(()) = put_fixed(*v, &mut each);
            }
            let mut small = Vec::new();
            let Ok(()) = put_run_in::<FIXED_MAX, T, _>(&run, &mut small);
            let mut large = Vec::new();
            let Ok(()) = put_run_in::<4096, T, _>(&run, &mut large);
            let mut chosen = Vec::new();
            let Ok(()) = put_run(&run, &mut chosen);
            assert_eq!(small, each);
            assert_eq!(large, each);
            assert_eq!(chosen, each);
            let mut back = alloc::vec![T::default(); run.len()];
            let mut source: &[u8] = &each;
            assert_eq!(
                take_run_in::<FIXED_MAX, T, _>(&mut source, &mut back),
                Some(())
            );
            assert_eq!(back, run);
            assert!(source.is_empty());
            let mut source: &[u8] = &each;
            assert_eq!(take_run(&mut source, &mut back), Some(()));
            assert_eq!(back, run);
            let mut short: &[u8] = &each[..each.len() - 1];
            assert_eq!(take_run(&mut short, &mut back), None);
            assert_eq!(short.len(), each.len() - 1);
        }
        check::<u8>(|i| i as u8);
        check::<i8>(|i| (i as i8).wrapping_neg());
        check::<u16>(|i| (i * 251) as u16);
        check::<i16>(|i| -(i as i16) * 97);
        check::<u32>(|i| (i as u32).wrapping_mul(0x9E37_79B9));
        check::<i32>(|i| -(i as i32) * 65_537);
        check::<u64>(|i| (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        check::<i64>(|i| (-(i as i64)) << 40);
        check::<u128>(|i| ((i as u128) << 100) | i as u128);
        check::<i128>(|i| (-(i as i128)) << 90);
        check::<f32>(|i| i as f32 / 3.0);
        check::<f64>(|i| -(i as f64) / 7.0);
    }

    /// Every sink writes the same bytes: what a `Vec` takes, lent storage of room enough takes, and
    /// a measure counts them.
    #[test]
    fn a_vec_lent_storage_and_a_measure_take_the_same_bytes() {
        fn write_all<S: Sink>(sink: &mut S) -> Result<(), S::Refusal> {
            put_fixed(-2i16, sink)?;
            put_fixed(1.0f32, sink)?;
            put_fixed(u128::MAX, sink)?;
            put_varint(sink, u64::MAX)?;
            sink.put(&[bool_byte(true)])
        }
        let mut grown = Vec::new();
        let Ok(()) = write_all(&mut grown);
        let mut storage = [0u8; 64];
        let mut lent = Lent::new(&mut storage);
        assert_eq!(write_all(&mut lent), Ok(()));
        assert_eq!(lent.written(), grown.as_slice());
        let mut measure = Measure::new();
        let Ok(()) = write_all(&mut measure);
        assert_eq!(measure.bytes(), grown.len());
        assert_eq!(grown.len(), 2 + 4 + 16 + 10 + 1);
    }

    /// A slice read as a source gives back what was written and stays where it was on a refusal.
    #[test]
    fn a_slice_source_reads_back_and_keeps_its_cursor_on_a_refusal() {
        let mut bytes = Vec::new();
        let Ok(()) = put_fixed(-2i16, &mut bytes);
        let Ok(()) = put_varint(&mut bytes, 300);
        let Ok(()) = put_fixed(u128::MAX, &mut bytes);
        bytes.push(bool_byte(false));
        bytes.push(2);
        let mut source: &[u8] = &bytes;
        assert_eq!(take_fixed::<i16, _>(&mut source), Some(-2));
        assert_eq!(take_varint(&mut source), Some(300));
        assert_eq!(take_fixed::<u128, _>(&mut source), Some(u128::MAX));
        // Two bytes left: no u32 is there, and the cursor stays.
        assert_eq!(take_fixed::<u32, _>(&mut source), None);
        assert_eq!(source.remaining(), 2);
        assert_eq!(bool_of(source[0]), Some(false));
        assert_eq!(bool_of(source[1]), None);
        let mut cut: &[u8] = &[0x80];
        assert_eq!(take_varint(&mut cut), None);
        assert_eq!(cut, [0x80]);
        assert_eq!(read_varint(&[0x80, 0x00, 0x07]), Some((0, 2)));
    }
}
