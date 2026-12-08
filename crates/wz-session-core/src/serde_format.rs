// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The serialization format's rules over any storage: the bytes of a fixed-width number, of a
//! `VarInt` and of a `bool`, written into a [`Sink`] and read from a [`Source`] by the SCE
//! documents `sources/algorithms/serde_*.scxml` (docs/design/sce-generic-instances.md).
//!
//! The codec of this crate ([`crate::serde_codec`]) writes into a `Vec<u8>`, zenoh-ext's into
//! `ZBytes`, and an image without an allocator into storage it lends ([`Lent`]): each is a sink,
//! and the rules are one. A document answers a byte at a time; [`Sink::put_each`] is the one place
//! those bytes are gathered and handed to the storage.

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
/// `serde_leb128_value`'s bytes, and the longest run [`Sink::put_each`] gathers.
pub const VARINT_MAX: usize = 10;

/// The widest fixed-width number, `i128` and `u128`: what a read from a [`Source`] looks at.
const FIXED_MAX: usize = 16;

/// A write a sink has no room for, refused whole: nothing of it was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

/// Where the format's bytes are written: the storage a preset gives a serializer.
pub trait Sink {
    /// Append `bytes` whole, or refuse them with nothing written.
    fn put(&mut self, bytes: &[u8]) -> Result<(), Full>;

    /// Append bytes `0` to `n - 1`, each answered by `byte`, whole or not at all: the one place the
    /// bytes a document answers one at a time are gathered. `n` is at most [`VARINT_MAX`].
    #[inline]
    fn put_each(&mut self, n: usize, byte: impl Fn(u32) -> u8) -> Result<(), Full> {
        let mut run = [0u8; VARINT_MAX];
        let run = &mut run[..n];
        // `k` runs below `VARINT_MAX`.
        for (k, b) in run.iter_mut().enumerate() {
            *b = byte(k as u32);
        }
        self.put(run)
    }

    /// Room for `n` more bytes ahead of a run of them: a hint, which a sink that does not grow
    /// ignores.
    #[inline]
    fn reserve(&mut self, _n: usize) {}
}

/// Storage that grows: it takes every write.
impl Sink for alloc::vec::Vec<u8> {
    #[inline]
    fn put(&mut self, bytes: &[u8]) -> Result<(), Full> {
        self.extend_from_slice(bytes);
        Ok(())
    }

    #[inline]
    fn put_each(&mut self, n: usize, byte: impl Fn(u32) -> u8) -> Result<(), Full> {
        // `n` is at most `VARINT_MAX`.
        self.extend((0..n as u32).map(byte));
        Ok(())
    }

    #[inline]
    fn reserve(&mut self, n: usize) {
        alloc::vec::Vec::reserve(self, n);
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
        &self.bytes[..self.len]
    }
}

impl Sink for Lent<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Full> {
        let end = self
            .len
            .checked_add(bytes.len())
            .filter(|end| *end <= self.bytes.len())
            .ok_or(Full)?;
        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

/// Where the format's bytes are read from.
pub trait Source {
    /// Copy as many of the bytes left as fit into `buf`, from the cursor, without moving it; how
    /// many were copied.
    fn peek(&mut self, buf: &mut [u8]) -> usize;

    /// Move the cursor past `n` of the bytes a [`peek`](Self::peek) showed.
    fn advance(&mut self, n: usize);
}

/// A slice read from its start, the slice moving past what was read.
impl Source for &[u8] {
    fn peek(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.len());
        buf[..n].copy_from_slice(&self[..n]);
        n
    }

    fn advance(&mut self, n: usize) {
        let rest: &[u8] = self;
        *self = &rest[n.min(rest.len())..];
    }
}

/// A number the format writes in a fixed width, least significant byte first.
pub trait FixedWidth: Copy {
    /// The bytes it takes.
    const WIDTH: usize;

    /// Write it into `sink`, whole or not at all.
    fn put<S: Sink>(self, sink: &mut S) -> Result<(), Full>;

    /// Read it from the first [`WIDTH`](Self::WIDTH) bytes of `bytes`; none where there are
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
            fn put<S: Sink>(self, sink: &mut S) -> Result<(), Full> {
                let to: fn($ty) -> $bits = $to;
                let bits = to(self);
                sink.put_each(Self::WIDTH, |k| format::$byte::$byte(bits, k))
            }

            #[inline]
            fn read(bytes: &[u8]) -> Option<Self> {
                let from: fn($bits) -> $ty = $from;
                let window = &bytes[..bytes.len().min(Self::WIDTH)];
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
            fn put<S: Sink>(self, sink: &mut S) -> Result<(), Full> {
                sink.put(&self.to_le_bytes())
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

/// Read one fixed-width number from `source` and move past it; none, and the cursor where it was,
/// where fewer bytes than its width are left.
pub fn take_fixed<T: FixedWidth, R: Source>(source: &mut R) -> Option<T> {
    let mut window = [0u8; FIXED_MAX];
    let n = source.peek(&mut window[..T::WIDTH]);
    let value = T::read(&window[..n])?;
    source.advance(T::WIDTH);
    Some(value)
}

/// Write `value` as the format's `VarInt`, canonical LEB128, whole or not at all.
pub fn put_varint<S: Sink>(sink: &mut S, value: u64) -> Result<(), Full> {
    let n = format::serde_leb128_length::serde_leb128_length(value) as usize;
    sink.put_each(n, |k| {
        format::serde_leb128_byte::serde_leb128_byte(value, k)
    })
}

/// The value of the `VarInt` at the start of `bytes` and how many bytes it took; none where it is
/// cut short or passes 64 bits.
pub fn read_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let window = &bytes[..bytes.len().min(VARINT_MAX)];
    let read = format::serde_leb128_value::serde_leb128_value(window).ok()?;
    Some((read.value, read.length as usize))
}

/// Read one `VarInt` from `source` and move past it; none, and the cursor where it was, where it is
/// cut short or passes 64 bits.
pub fn take_varint<R: Source>(source: &mut R) -> Option<u64> {
    let mut window = [0u8; VARINT_MAX];
    let n = source.peek(&mut window);
    let (value, length) = read_varint(&window[..n])?;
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
    use alloc::vec::Vec;

    /// Lent storage takes what fits and refuses a write past its end whole, a gathered run too.
    #[test]
    fn lent_storage_refuses_a_write_past_its_end_whole() {
        let mut storage = [0u8; 5];
        let mut sink = Lent::new(&mut storage);
        assert_eq!(0x0201u16.put(&mut sink), Ok(()));
        assert_eq!(sink.written(), [0x01, 0x02]);
        // Four more do not fit in the three left: nothing of them is written.
        assert_eq!(0x0605_0403u32.put(&mut sink), Err(Full));
        assert_eq!(sink.written(), [0x01, 0x02]);
        assert_eq!(put_varint(&mut sink, 300), Ok(()));
        assert_eq!(sink.written(), [0x01, 0x02, 0xac, 0x02]);
        assert_eq!(sink.put(&[7, 8]), Err(Full));
        assert_eq!(sink.put(&[7]), Ok(()));
        assert_eq!(sink.written(), [0x01, 0x02, 0xac, 0x02, 7]);
        assert_eq!(sink.put(&[]), Ok(()));
    }

    /// Every sink writes the same bytes: what a `Vec` takes, lent storage of room enough takes.
    #[test]
    fn a_vec_and_lent_storage_take_the_same_bytes() {
        let mut grown = Vec::new();
        let mut storage = [0u8; 64];
        let mut lent = Lent::new(&mut storage);
        fn write_all<S: Sink>(sink: &mut S) {
            assert_eq!((-2i16).put(sink), Ok(()));
            assert_eq!(1.0f32.put(sink), Ok(()));
            assert_eq!(u128::MAX.put(sink), Ok(()));
            assert_eq!(put_varint(sink, u64::MAX), Ok(()));
            assert_eq!(sink.put(&[bool_byte(true)]), Ok(()));
        }
        write_all(&mut grown);
        write_all(&mut lent);
        assert_eq!(lent.written(), grown.as_slice());
        assert_eq!(grown.len(), 2 + 4 + 16 + 10 + 1);
    }

    /// A slice read as a source gives back what was written and stays where it was on a refusal.
    #[test]
    fn a_slice_source_reads_back_and_keeps_its_cursor_on_a_refusal() {
        let mut bytes = Vec::new();
        let _ = (-2i16).put(&mut bytes);
        let _ = put_varint(&mut bytes, 300);
        let _ = u128::MAX.put(&mut bytes);
        bytes.push(bool_byte(false));
        bytes.push(2);
        let mut source: &[u8] = &bytes;
        assert_eq!(take_fixed::<i16, _>(&mut source), Some(-2));
        assert_eq!(take_varint(&mut source), Some(300));
        assert_eq!(take_fixed::<u128, _>(&mut source), Some(u128::MAX));
        // Two bytes left: no u32 is there, and the cursor stays.
        assert_eq!(take_fixed::<u32, _>(&mut source), None);
        assert_eq!(source.len(), 2);
        assert_eq!(bool_of(source[0]), Some(false));
        assert_eq!(bool_of(source[1]), None);
        let mut cut: &[u8] = &[0x80];
        assert_eq!(take_varint(&mut cut), None);
        assert_eq!(cut, [0x80]);
        assert_eq!(read_varint(&[0x80, 0x00, 0x07]), Some((0, 2)));
    }
}
