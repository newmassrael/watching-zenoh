// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where hand-written text goes: any sink that takes `&str` and `char`, and a
//! fixed one that refuses what does not fit (fixed-memory step S9b).
//!
//! The admin space writes JSON by hand (no `serde_json`, so the session kernel
//! stays `no_std`). Until this module every one of those writers took a
//! `&mut String`, so a node that wanted its admin reply without an allocator
//! could not have it: the body, each reply key, the config document and the
//! surface manifest were all `String`s that grew on the heap. [`crate::text_out::TextOut`] is the
//! one seam they now write through, and it has three sinks:
//!
//! - `String` (with `alloc`): grows, never refuses, is what the AP has always
//!   used, and writes the same bytes it always wrote;
//! - [`crate::text_out::FixedText`]: `N` bytes inline, no allocation on any build, and a write that
//!   does not fit is NOT dropped and NOT cut short silently. It is recorded: the
//!   sink stops taking text (so what it holds is a prefix, never a prefix with a
//!   hole), keeps COUNTING the bytes the writer asked for, and
//!   [`crate::text_out::FixedText::finish`] answers `Err(Overflow { needed, capacity })`, which is
//!   what the caller refuses and counts;
//! - [`crate::text_out::SliceText`]: the same contract over bytes the caller lends, one body for
//!   every length, so a text written once into a buffer of the stack and, past it, again into an
//!   allocation of the length the first write counted goes through one sink.
//!
//! The writers stay infallible in signature ([`crate::text_out::TextOut::push_str`] returns
//! nothing), because a document of three hundred `push_str` calls with a `?` on
//! each would hide its shape, and because a single check at the end is both
//! cheaper and impossible to forget: [`crate::text_out::FixedText::finish`] is the only way to
//! take the text out as a result, and it cannot answer `Ok` after a refused
//! write. `core::fmt::Write` is the supertrait, so `write!` works on both sinks
//! and a refusal surfaces there as `fmt::Error` too.

use core::fmt;
use core::net::{IpAddr, SocketAddr};

/// A sink for hand-written text. See the module documentation.
///
/// `fmt::Write` is the supertrait so a writer can `write!` into any sink and so
/// the trait is object safe: a `&mut dyn TextOut` is how a writer that does not
/// care which sink it has takes one.
pub trait TextOut: fmt::Write {
    /// Append `s`. A sink that cannot take it records the refusal itself
    /// ([`FixedText::overflow`]); the call never panics and never allocates on a
    /// fixed sink.
    fn push_str(&mut self, s: &str) {
        let _ = self.write_str(s);
    }

    /// Append one character, as [`Self::push_str`] appends a string.
    fn push(&mut self, c: char) {
        let _ = self.write_char(c);
    }

    /// Append `n` in decimal, as `{n}` prints it, without going through `core::fmt`: the
    /// formatting machinery (`Formatter::pad`, `pad_integral`, `fmt::write`) is some 1.6 KB of
    /// code that an image with no other formatting caller would not carry.
    fn push_u64(&mut self, n: u64) {
        let mut digits = [0u8; 20];
        self.push_str(decimal(n, &mut digits));
    }

    /// Append the fraction `part` of `one`, a power of ten past it and no more than `10^18`, as
    /// it stands after a whole number: a point and the digits down to the last that is not zero,
    /// and nothing for none.
    fn push_fraction(&mut self, part: u64, one: u64) {
        debug_assert!(part < one);
        // The one before the fraction keeps the zeros it opens with and stands where the point
        // does.
        let mut rest = one.wrapping_add(part);
        while rest.is_multiple_of(10) {
            rest /= 10;
        }
        if rest != 1 {
            let mut digits = [0u8; 20];
            self.push_str(".");
            self.push_str(decimal(rest, &mut digits).get(1..).unwrap_or_default());
        }
    }

    /// Append `n` in lowercase hexadecimal with no leading zeros, as `{n:x}` prints it, without
    /// going through `core::fmt`.
    fn push_hex_u128(&mut self, n: u128) {
        let mut nibbles = [0u8; 32];
        self.push_str(hexadecimal(n, &mut nibbles));
    }

    /// Append `ip` as `{ip}` prints it, without going through `core::fmt`: dotted decimal for
    /// IPv4, and for IPv6 the RFC 5952 text (lowercase hexadecimal groups, the first longest run
    /// of two or more zero groups as `::`, an IPv4-mapped address as `::ffff:a.b.c.d`). Where
    /// the build names `host-address-text` the text is the host C library's `inet_ntop`'s, as
    /// zenoh-pico's links write theirs; otherwise the core's own writer, which writes
    /// `Ipv6Addr`'s `Display` text, the one zenoh names its links' ends with. The two differ on
    /// an IPv4-compatible address alone (`::a.b.c.d`, deprecated by RFC 4291), which a C library
    /// writes as dotted decimal. One write of the whole text (`address_text`).
    fn push_ip(&mut self, ip: IpAddr) {
        let mut text = [0u8; SOCKET_ADDR_TEXT_LEN];
        self.push_str(address_text(ip, None, &mut text));
    }

    /// Append `at` as `{at}` prints it, without going through `core::fmt`: `a.b.c.d:port` for
    /// IPv4, `[ip]:port` for IPv6 and `[ip%scope]:port` when it names a scope. One write of the
    /// whole text (`address_text`).
    fn push_socket_addr(&mut self, at: SocketAddr) {
        let mut text = [0u8; SOCKET_ADDR_TEXT_LEN];
        self.push_str(socket_addr_text(at, &mut text));
    }
}

/// A sink of text a piece at a time, with no `core::fmt` in it: a `&mut dyn PieceOut` has one
/// entry, [`Self::put`], where a `&mut dyn TextOut` carries `fmt::Write`'s `write_fmt` and with
/// it `core::fmt::write` into every image that makes one. What a writer that is one body for
/// every sink takes ([`crate::endpoint::EndpointText::write`]). Every [`TextOut`] is one; a sink
/// of its own (a fixed row that keeps no piece past one that did not fit) implements it alone.
pub trait PieceOut {
    /// Append `piece` after the pieces before it. A sink that cannot take it records the refusal
    /// itself, as [`TextOut::push_str`] does; the call never panics.
    fn put(&mut self, piece: &str);
}

impl<T: TextOut + ?Sized> PieceOut for T {
    fn put(&mut self, piece: &str) {
        self.push_str(piece);
    }
}

/// A value written as the pieces of its text, in place of an argument of `core::fmt`: what a
/// sentence a node hands out is made of (a refusal's reason, with the name and the numbers it
/// states), so the image that says it links no formatter for it. Text is one piece as it is, a
/// number its decimal digits as `{n}` prints it, and a type with a text of its own puts its
/// pieces in order, which is also what its `Display` writes ([`show`]).
pub trait Pieces {
    /// Put this value's text to `out`, piece after piece.
    fn put_to(&self, out: &mut dyn PieceOut);
}

impl Pieces for str {
    fn put_to(&self, out: &mut dyn PieceOut) {
        out.put(self);
    }
}

#[cfg(feature = "alloc")]
impl Pieces for alloc::string::String {
    fn put_to(&self, out: &mut dyn PieceOut) {
        out.put(self);
    }
}

impl<T: Pieces + ?Sized> Pieces for &T {
    fn put_to(&self, out: &mut dyn PieceOut) {
        (**self).put_to(out);
    }
}

macro_rules! pieces_of_narrower {
    ($($int:ty),*) => {$(
        impl Pieces for $int {
            fn put_to(&self, out: &mut dyn PieceOut) {
                put_number(out, u64::from(*self));
            }
        }
    )*};
}

pieces_of_narrower!(u8, u16, u32);

impl Pieces for u64 {
    fn put_to(&self, out: &mut dyn PieceOut) {
        put_number(out, *self);
    }
}

impl Pieces for usize {
    fn put_to(&self, out: &mut dyn PieceOut) {
        // A `usize` is at most 64 bits on every target this builds for.
        put_number(out, *self as u64);
    }
}

macro_rules! pieces_of_narrower_signed {
    ($($int:ty),*) => {$(
        impl Pieces for $int {
            fn put_to(&self, out: &mut dyn PieceOut) {
                put_signed(out, i64::from(*self));
            }
        }
    )*};
}

pieces_of_narrower_signed!(i8, i16, i32);

impl Pieces for i64 {
    fn put_to(&self, out: &mut dyn PieceOut) {
        put_signed(out, *self);
    }
}

impl Pieces for isize {
    fn put_to(&self, out: &mut dyn PieceOut) {
        // An `isize` is at most 64 bits on every target this builds for.
        put_signed(out, *self as i64);
    }
}

/// `n` put to `out` as `{n}` prints it: a minus before the digits of a negative number.
fn put_signed(out: &mut dyn PieceOut, n: i64) {
    if n < 0 {
        out.put("-");
    }
    put_number(out, n.unsigned_abs());
}

impl Pieces for u128 {
    fn put_to(&self, out: &mut dyn PieceOut) {
        put_wide(out, *self);
    }
}

impl Pieces for i128 {
    fn put_to(&self, out: &mut dyn PieceOut) {
        if *self < 0 {
            out.put("-");
        }
        put_wide(out, self.unsigned_abs());
    }
}

/// `n` put to `out` in decimal, one piece. A number of 64 bits takes [`put_number`], which
/// divides by a word a 32-bit target holds in two registers, not four.
#[inline(never)]
fn put_wide(out: &mut dyn PieceOut, mut n: u128) {
    let mut digits = [0u8; 39];
    let mut start = digits.len();
    for slot in digits.iter_mut().rev() {
        // A remainder of ten is below ten, so the byte is an ASCII digit.
        *slot = b'0'.wrapping_add((n % 10) as u8);
        n /= 10;
        start = start.saturating_sub(1);
        if n == 0 {
            break;
        }
    }
    out.put(ascii(digits.get(start..)));
}

/// `n` put to `out` in decimal, one piece. Out of line: a sentence that states a number carries
/// a call of this and not the digits' buffer.
#[inline(never)]
fn put_number(out: &mut dyn PieceOut, n: u64) {
    let mut digits = [0u8; 20];
    out.put(decimal(n, &mut digits));
}

/// A number written as `{n:#x}` prints it: `0x` and its lowercase hexadecimal digits, with no
/// leading zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex(pub u64);

impl Pieces for Hex {
    fn put_to(&self, out: &mut dyn PieceOut) {
        Piece::Hex(self.0).put(out);
    }
}

/// A text written as `{s:?}` prints it: between double quotes, each character escaped as a
/// `str`'s `Debug` escapes it, so a value a sentence shows is told apart from the words around
/// it, a control character and a combining mark by their escapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrDebug<'a>(pub &'a str);

impl Pieces for StrDebug<'_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        put_str_debug(out, self.0);
    }
}

/// `text` put to `out` as `{text:?}` prints it.
fn put_str_debug(out: &mut dyn PieceOut, text: &str) {
    out.put("\"");
    let mut utf8 = [0u8; 4];
    for c in text.chars() {
        if c == '\'' {
            // `char::escape_debug` escapes a single quote, which a `str`'s `Debug` leaves.
            out.put("'");
        } else {
            for e in c.escape_debug() {
                out.put(e.encode_utf8(&mut utf8));
            }
        }
    }
    out.put("\"");
}

/// A character written as `{c:?}` prints it: between single quotes, escaped as `char`'s `Debug`
/// escapes it, so a sentence that shows the character a text may not hold shows a control
/// character by its escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharDebug(pub char);

impl Pieces for CharDebug {
    fn put_to(&self, out: &mut dyn PieceOut) {
        put_char_debug(out, self.0);
    }
}

/// `c` put to `out` as `{c:?}` prints it.
fn put_char_debug(out: &mut dyn PieceOut, c: char) {
    out.put("'");
    if c == '"' {
        // `char::escape_debug` escapes a double quote, which a `char`'s `Debug` leaves.
        out.put("\"");
    } else {
        let mut utf8 = [0u8; 4];
        for e in c.escape_debug() {
            out.put(e.encode_utf8(&mut utf8));
        }
    }
    out.put("'");
}

/// One piece of a sentence (`sentence!`, `put_pieces!`), as data: a text, a number, or a
/// value that puts its own pieces. A sentence is a list of these, so a number or a text it states
/// is held as it is and put by one body ([`Piece::put`]), and only a value with pieces of its own
/// is reached through its table ([`Pieces`]), which a shared library's loader relocates.
#[derive(Clone, Copy)]
pub enum Piece<'a> {
    /// A text, put as it is.
    Text(&'a str),
    /// A number, put as `{n}` prints it.
    Unsigned(u64),
    /// A signed number, put as `{n}` prints it.
    Signed(i64),
    /// A number of 128 bits, put as `{n}` prints it; by reference, so a piece is no wider than
    /// a text.
    Wide(&'a u128),
    /// A signed number of 128 bits, put as `{n}` prints it.
    WideSigned(&'a i128),
    /// A number put as `{n:#x}` prints it ([`Hex`]).
    Hex(u64),
    /// A text put as `{s:?}` prints it ([`StrDebug`]).
    StrDebug(&'a str),
    /// A character put as `{c:?}` prints it ([`CharDebug`]).
    CharDebug(char),
    /// A value that puts its own pieces.
    Nested(&'a dyn Pieces),
}

impl Piece<'_> {
    /// Put this piece's text to `out`.
    #[inline(never)]
    pub fn put(&self, out: &mut dyn PieceOut) {
        match *self {
            Self::Text(text) => out.put(text),
            Self::Unsigned(n) => put_number(out, n),
            Self::Signed(n) => put_signed(out, n),
            Self::Wide(n) => put_wide(out, *n),
            Self::WideSigned(n) => {
                if *n < 0 {
                    out.put("-");
                }
                put_wide(out, n.unsigned_abs());
            }
            Self::Hex(n) => {
                let mut nibbles = [0u8; 32];
                out.put("0x");
                out.put(hexadecimal(u128::from(n), &mut nibbles));
            }
            Self::StrDebug(text) => put_str_debug(out, text),
            Self::CharDebug(c) => put_char_debug(out, c),
            Self::Nested(value) => value.put_to(out),
        }
    }
}

/// A value a sentence can state: the [`Piece`] it is. A text and a number are the piece of their
/// kind; a value with pieces of its own is a [`Piece::Nested`], which `nested_pieces!` says
/// for a type.
pub trait AsPiece {
    /// This value as a piece of a sentence.
    fn as_piece(&self) -> Piece<'_>;
}

impl AsPiece for str {
    fn as_piece(&self) -> Piece<'_> {
        Piece::Text(self)
    }
}

#[cfg(feature = "alloc")]
impl AsPiece for alloc::string::String {
    fn as_piece(&self) -> Piece<'_> {
        Piece::Text(self)
    }
}

impl<T: AsPiece + ?Sized> AsPiece for &T {
    fn as_piece(&self) -> Piece<'_> {
        (**self).as_piece()
    }
}

impl AsPiece for dyn Pieces + '_ {
    fn as_piece(&self) -> Piece<'_> {
        Piece::Nested(self)
    }
}

macro_rules! piece_of_unsigned {
    ($($int:ty),*) => {$(
        impl AsPiece for $int {
            fn as_piece(&self) -> Piece<'_> {
                // Each of these is at most 64 bits on every target this builds for.
                Piece::Unsigned(*self as u64)
            }
        }
    )*};
}

piece_of_unsigned!(u8, u16, u32, u64, usize);

macro_rules! piece_of_signed {
    ($($int:ty),*) => {$(
        impl AsPiece for $int {
            fn as_piece(&self) -> Piece<'_> {
                // Each of these is at most 64 bits on every target this builds for.
                Piece::Signed(*self as i64)
            }
        }
    )*};
}

piece_of_signed!(i8, i16, i32, i64, isize);

impl AsPiece for u128 {
    fn as_piece(&self) -> Piece<'_> {
        Piece::Wide(self)
    }
}

impl AsPiece for i128 {
    fn as_piece(&self) -> Piece<'_> {
        Piece::WideSigned(self)
    }
}

impl AsPiece for Hex {
    fn as_piece(&self) -> Piece<'_> {
        Piece::Hex(self.0)
    }
}

impl AsPiece for StrDebug<'_> {
    fn as_piece(&self) -> Piece<'_> {
        Piece::StrDebug(self.0)
    }
}

impl AsPiece for CharDebug {
    fn as_piece(&self) -> Piece<'_> {
        Piece::CharDebug(self.0)
    }
}

/// Each type named is a piece of a sentence that puts its own pieces ([`Piece::Nested`]):
/// `nested_pieces!(Refusal, Error<'_>)`.
#[macro_export]
macro_rules! nested_pieces {
    ($($ty:ty),* $(,)?) => {$(
        impl $crate::text_out::AsPiece for $ty {
            fn as_piece(&self) -> $crate::text_out::Piece<'_> {
                $crate::text_out::Piece::Nested(self)
            }
        }
    )*};
}

/// Put `text` to `out` with each NUL in it replaced by the next of `stated`: the sentence they
/// make. One body for every sentence, and its literals one text, so a place that says one carries
/// that text, the values it states and a call.
#[inline(never)]
pub fn put_all(out: &mut dyn PieceOut, text: &str, stated: &[Piece<'_>]) {
    let mut texts = text.split('\0');
    let mut stated = stated.iter();
    let mut text = texts.next();
    while let Some(literal) = text {
        if !literal.is_empty() {
            out.put(literal);
        }
        text = texts.next();
        if let (Some(_), Some(piece)) = (text, stated.next()) {
            piece.put(out);
        }
    }
}

/// The sentence `text` makes with `stated` ([`put_all`]), on the heap: what `format!` builds of
/// the same pieces.
#[cfg(feature = "alloc")]
#[inline(never)]
pub fn text_of(text: &str, stated: &[Piece<'_>]) -> alloc::string::String {
    let mut made = alloc::string::String::new();
    put_all(&mut made, text, stated);
    made
}

/// [`text_of`], or the heap's refusal where it has no room for the text ([`HeapText`]).
#[cfg(feature = "alloc")]
#[inline(never)]
pub fn try_text_of(
    text: &str,
    stated: &[Piece<'_>],
) -> Result<alloc::string::String, crate::bounded::CapacityFull<()>> {
    let mut made = HeapText::new();
    put_all(&mut made, text, stated);
    made.finish()
}

/// `value` written to a formatter: the `Display` of a type that puts its own pieces, so one body
/// says its text to a sink and to a `write!`. Width and alignment flags are not applied.
pub fn show(value: &dyn Pieces, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut shown = Shown { f, result: Ok(()) };
    value.put_to(&mut shown);
    shown.result
}

/// A formatter as a sink of pieces: it keeps the first refusal of its formatter and puts nothing
/// after it.
struct Shown<'a, 'f> {
    f: &'a mut fmt::Formatter<'f>,
    result: fmt::Result,
}

impl PieceOut for Shown<'_, '_> {
    fn put(&mut self, piece: &str) {
        if self.result.is_ok() {
            self.result = self.f.write_str(piece);
        }
    }
}

/// The sentence its pieces make, on the heap ([`crate::text_out::text_of`]): what `format!`
/// builds of the same text, with no `core::fmt`. Each piece is a [`crate::text_out::AsPiece`]:
/// `sentence!["the key `", key, "` appears twice"]`.
#[cfg(feature = "alloc")]
#[macro_export]
macro_rules! sentence {
    ($($pieces:tt)+) => {
        $crate::pieces_call!($crate::text_out::text_of, (), [] [] $($pieces)+)
    };
}

/// [`sentence!`], or the heap's refusal where it has no room for the text
/// ([`crate::text_out::try_text_of`]).
#[cfg(feature = "alloc")]
#[macro_export]
macro_rules! try_sentence {
    ($($pieces:tt)+) => {
        $crate::pieces_call!($crate::text_out::try_text_of, (), [] [] $($pieces)+)
    };
}

/// Its pieces put to a sink in order ([`crate::text_out::put_all`]), as `write!` writes the same
/// text: `put_pieces!(out, "at byte ", offset)`.
#[macro_export]
macro_rules! put_pieces {
    ($out:expr, $($pieces:tt)+) => {
        $crate::pieces_call!($crate::text_out::put_all, ($out), [] [] $($pieces)+)
    };
}

/// `$call` of the arguments in parentheses, the text the literals among the pieces that follow
/// make, a NUL where another piece stands, and the list of those others, each a
/// [`crate::text_out::AsPiece`] made the [`crate::text_out::Piece`] it is: the body of
/// [`sentence!`] and [`put_pieces!`]. No literal holds a NUL of its own.
///
/// The literals are one text, handed by value: a list of them would carry each one's address and
/// length at every place that says a sentence, and a constant list would hold addresses a shared
/// library's loader relocates, writing its page in every process.
#[doc(hidden)]
#[macro_export]
macro_rules! pieces_call {
    ($call:path, ($($head:expr),*), [$($text:literal)*] [$($stated:expr,)*]) => {
        $call($($head,)* concat!($($text),*), &[$($stated),*])
    };
    (
        $call:path, ($($head:expr),*), [$($text:literal)*] [$($stated:expr,)*]
        $piece:literal $(, $($rest:tt)*)?
    ) => {
        $crate::pieces_call!(
            $call,
            ($($head),*),
            [$($text)* $piece] [$($stated,)*]
            $($($rest)*)?
        )
    };
    (
        $call:path, ($($head:expr),*), [$($text:literal)*] [$($stated:expr,)*]
        $piece:expr $(, $($rest:tt)*)?
    ) => {
        $crate::pieces_call!(
            $call,
            ($($head),*),
            [$($text)* "\0"] [$($stated,)* $crate::text_out::AsPiece::as_piece(&$piece),]
            $($($rest)*)?
        )
    };
}

/// `at` as `{at}` prints it ([`TextOut::push_socket_addr`]), written at the front of `text`: the
/// text, for a writer that puts it into a sink as one piece.
pub fn socket_addr_text(at: SocketAddr, text: &mut [u8; SOCKET_ADDR_TEXT_LEN]) -> &str {
    let scope = match at {
        SocketAddr::V4(_) => 0,
        SocketAddr::V6(v6) => v6.scope_id(),
    };
    address_text(at.ip(), Some((at.port(), scope)), text)
}

/// An address written as `core::net`'s `Display` writes it, for a `write!` or a log line: through
/// [`TextOut::push_ip`] and [`TextOut::push_socket_addr`], so an image whose only address text is
/// this carries none of `core::net`'s formatting. Width and alignment flags are not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddrText<A>(pub A);

/// The longest text [`TextOut::push_socket_addr`] writes: an IPv6 end of the longest text an
/// address takes ([`IP_TEXT_LEN`]), the widest scope and the widest port.
pub const SOCKET_ADDR_TEXT_LEN: usize =
    "[ffff:ffff:ffff:ffff:ffff:ffff:255.255.255.255%4294967295]:65535".len();

impl fmt::Display for AddrText<SocketAddr> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text: FixedText<SOCKET_ADDR_TEXT_LEN> = FixedText::new();
        text.push_socket_addr(self.0);
        f.write_str(text.finish().map_err(|_| fmt::Error)?)
    }
}

impl fmt::Display for AddrText<IpAddr> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text: FixedText<IP_TEXT_LEN> = FixedText::new();
        text.push_ip(self.0);
        f.write_str(text.finish().map_err(|_| fmt::Error)?)
    }
}

/// `ip` as [`TextOut::push_ip`] writes it, or, with `end` (a port and a scope), as
/// [`TextOut::push_socket_addr`] writes a socket address: an IPv6 one in brackets with its scope
/// after `%` when it names one, then the port after `:`. Written at the front of `text`: the
/// text. One body for every sink, out of line: composed through a sink's own writes, the address,
/// the brackets and the port were a copy of the address's writer in each sink an image writes an
/// address to, and a sink too short for the address held a piece of it. The address's own text is
/// the host library's where the build names `host-address-text` and the core's otherwise.
#[inline(never)]
fn address_text(
    ip: IpAddr,
    end: Option<(u16, u32)>,
    text: &mut [u8; SOCKET_ADDR_TEXT_LEN],
) -> &str {
    let bracketed = end.is_some() && ip.is_ipv6();
    let mut len = 0;
    if bracketed {
        len = put_ascii(text, len, b"[");
    }
    let mut held = [0u8; IP_TEXT_ROOM];
    #[cfg(all(feature = "host-address-text", not(miri)))]
    let ip_text = crate::address_text::host::write_ip(ip, &mut held);
    #[cfg(any(not(feature = "host-address-text"), miri))]
    let ip_text = own_ip_text(ip, &mut held);
    len = put_ascii(text, len, ip_text.as_bytes());
    if let Some((port, scope)) = end {
        if bracketed {
            if scope != 0 {
                len = put_ascii(text, len, b"%");
                len = put_decimal(text, len, u64::from(scope));
            }
            len = put_ascii(text, len, b"]");
        }
        len = put_ascii(text, len, b":");
        len = put_decimal(text, len, u64::from(port));
    }
    ascii(text.get(..len))
}

/// `n` in decimal copied into `text` at `len`: the length after it.
fn put_decimal(text: &mut [u8], len: usize, n: u64) -> usize {
    let mut digits = [0u8; 20];
    put_ascii(text, len, decimal(n, &mut digits).as_bytes())
}

/// The longest text [`TextOut::push_ip`] writes: `INET6_ADDRSTRLEN` less its NUL, the longest
/// text a C library's `inet_ntop` may write, six groups of four digits before an IPv4 address.
/// The core's own writer writes at most 39 bytes (eight groups of four digits), so a
/// [`FixedText`] of this many bytes holds the text of any address in either form.
pub const IP_TEXT_LEN: usize = "ffff:ffff:ffff:ffff:ffff:ffff:255.255.255.255".len();

/// The bytes an address's text is written into before it is copied to its sink: the longest text
/// and the NUL the C library ends it with.
pub(crate) const IP_TEXT_ROOM: usize = 46;

const _: () = assert!(IP_TEXT_ROOM > IP_TEXT_LEN);

/// `ip` as the core's own writer writes it, at the front of `text`: dotted decimal for IPv4, and
/// for IPv6 `Ipv6Addr`'s `Display` text (an IPv4-mapped address as `::ffff:a.b.c.d`, the
/// groups of any other). The writer of a build with no C library (an MCU's), and of one whose
/// links name their ends as zenoh does; a build with `host-address-text` compiles it for its tests
/// alone, which hold the two forms to one corpus.
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
#[inline(never)]
fn own_ip_text(ip: IpAddr, text: &mut [u8; IP_TEXT_ROOM]) -> &str {
    let len = match ip {
        IpAddr::V4(v4) => put_ipv4(text, 0, v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => {
                let len = put_ascii(text, 0, b"::ffff:");
                put_ipv4(text, len, v4)
            }
            None => put_ipv6_groups(text, v6.segments()),
        },
    };
    ascii(text.get(..len))
}

/// `a.b.c.d` copied into `text` at `len`: the length after it.
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
fn put_ipv4(text: &mut [u8], mut len: usize, ip: core::net::Ipv4Addr) -> usize {
    for (at, octet) in ip.octets().into_iter().enumerate() {
        if at > 0 {
            len = put_ascii(text, len, b".");
        }
        len = put_decimal(text, len, u64::from(octet));
    }
    len
}

/// The groups of an IPv6 address that is not IPv4-mapped, as the core's writer writes them,
/// copied to the front of `text`: the length of the text. Written into one buffer and not through
/// a sink's own `push_str`, where the eight groups, their separators and the `::` were a copy of
/// the sink's write at each, some 1.5 KB of an image that names its links' ends.
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
fn put_ipv6_groups(text: &mut [u8], groups: [u16; 8]) -> usize {
    // The first longest run of two or more zero groups, which `::` stands for: a later run of the
    // same length keeps the first, as `Display` keeps it.
    let (mut best_at, mut best_len, mut run_at, mut run_len) = (0usize, 0usize, 0usize, 0usize);
    for (at, &group) in groups.iter().enumerate() {
        if group == 0 {
            if run_len == 0 {
                run_at = at;
            }
            run_len = run_len.saturating_add(1);
            if run_len > best_len {
                (best_at, best_len) = (run_at, run_len);
            }
        } else {
            run_len = 0;
        }
    }
    let (gap_at, gap_end) = if best_len > 1 {
        (best_at, best_at.saturating_add(best_len))
    } else {
        (usize::MAX, usize::MAX)
    };
    let mut len = 0;
    for (at, &group) in groups.iter().enumerate() {
        if at == gap_at {
            len = put_ascii(text, len, b"::");
            continue;
        }
        if at > gap_at && at < gap_end {
            continue;
        }
        // The group after the run follows the `::`, which already ends in a colon.
        if at > 0 && at != gap_end {
            len = put_ascii(text, len, b":");
        }
        let mut nibbles = [0u8; 32];
        len = put_ascii(
            text,
            len,
            hexadecimal(u128::from(group), &mut nibbles).as_bytes(),
        );
    }
    len
}

/// Copy `bytes` into `text` at `len`: the length after them. Bytes past the end of `text` are
/// not written, which the bounds of the address writers keep from happening.
fn put_ascii(text: &mut [u8], len: usize, bytes: &[u8]) -> usize {
    // The room is cut to the bytes' own length, so the copy's two lengths are one by
    // construction and the copy holds no panic of a mismatch.
    match text
        .get_mut(len..)
        .and_then(|rest| rest.get_mut(..bytes.len()))
    {
        Some(room) => {
            room.copy_from_slice(bytes);
            len.saturating_add(bytes.len())
        }
        None => len,
    }
}

/// `n` in decimal, as `{n}` prints it, written at the end of `digits`: the text of the digits.
/// One body for every sink, out of line, so what a sink's [`TextOut::push_u64`] carries is a call
/// and a write. A separator is written as text and not as a `char` for the same reason: a `char`
/// is encoded as UTF-8 in each sink that is handed one.
#[inline(never)]
fn decimal(mut n: u64, digits: &mut [u8; 20]) -> &str {
    let mut start = digits.len();
    for slot in digits.iter_mut().rev() {
        // A remainder of ten is below ten, so the byte is an ASCII digit.
        *slot = b'0'.wrapping_add((n % 10) as u8);
        n /= 10;
        start = start.saturating_sub(1);
        if n == 0 {
            break;
        }
    }
    ascii(digits.get(start..))
}

/// `n` in lowercase hexadecimal with no leading zeros, as `{n:x}` prints it, written at the end
/// of `nibbles`: the text of the digits. The bytes before the digits are left as they were, so
/// `nibbles` filled with `0` holds `n` in all 32 digits, the text zenoh-pico writes a zid in:
/// the one writer of a number's hexadecimal digits. Out of line, as `decimal` is.
#[inline(never)]
pub fn hexadecimal(mut n: u128, nibbles: &mut [u8; 32]) -> &str {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut start = nibbles.len();
    for slot in nibbles.iter_mut().rev() {
        // A nibble is below sixteen, so it names one of the digits.
        *slot = DIGITS.get((n & 0xf) as usize).copied().unwrap_or(b'0');
        n >>= 4;
        start = start.saturating_sub(1);
        if n == 0 {
            break;
        }
    }
    ascii(nibbles.get(start..))
}

/// The digits a writer above wrote, as text: they are ASCII, so they always are; an empty text
/// stands for what no writer above hands it.
fn ascii(digits: Option<&[u8]>) -> &str {
    core::str::from_utf8(digits.unwrap_or_default()).unwrap_or_default()
}

#[cfg(feature = "alloc")]
impl TextOut for alloc::string::String {}

/// A writer that was handed `&mut W` writes through it as it would through `W`, so
/// a function generic over the sink can pass its own `&mut W` on without caring
/// that the callee takes the sink by value or by reference.
impl<W: TextOut + ?Sized> TextOut for &mut W {}

/// One piece of a console line: text, or a number printed in decimal.
///
/// A console line is handed over as pieces and not as `fmt::Arguments`: the line a lab reads is
/// the same bytes, and the firmware that says it carries no `core::fmt` for it (the machinery is
/// some 3 KB of code that a node with no other formatting caller would not have). A piece is data,
/// so a platform renders it where it likes: [`write_parts`] into a sink, which is how the Zephyr
/// console builds its line and the host builds its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogPart<'a> {
    /// Text, written as it is.
    Str(&'a str),
    /// A number, written in decimal as `{n}` writes it.
    U64(u64),
    /// A 32-bit value, written as `{n:#010x}` writes it: `0x` and eight hexadecimal digits, as an
    /// address is printed.
    Hex32(u32),
}

macro_rules! log_part_from_narrower {
    ($($int:ty),*) => {$(
        impl From<$int> for LogPart<'_> {
            fn from(n: $int) -> Self {
                LogPart::U64(u64::from(n))
            }
        }
    )*};
}

log_part_from_narrower!(u8, u16, u32);

impl From<u64> for LogPart<'_> {
    fn from(n: u64) -> Self {
        LogPart::U64(n)
    }
}

impl From<usize> for LogPart<'_> {
    fn from(n: usize) -> Self {
        // A `usize` is at most 64 bits on every target this builds for.
        LogPart::U64(n as u64)
    }
}

impl<'a> From<&'a str> for LogPart<'a> {
    fn from(text: &'a str) -> Self {
        LogPart::Str(text)
    }
}

/// Write `parts` to `out`, in order, as the line they make.
pub fn write_parts<W: TextOut + ?Sized>(out: &mut W, parts: &[LogPart<'_>]) {
    for part in parts {
        match *part {
            LogPart::Str(text) => out.push_str(text),
            LogPart::U64(n) => out.push_u64(n),
            LogPart::Hex32(n) => {
                const DIGITS: &[u8; 16] = b"0123456789abcdef";
                // The eight digits after `0x`, most significant first.
                const SHIFTS: [u32; 8] = [28, 24, 20, 16, 12, 8, 4, 0];
                let mut text = *b"0x00000000";
                for (digit, shift) in text.iter_mut().skip(2).zip(SHIFTS) {
                    // A nibble names one of the sixteen digits.
                    *digit = DIGITS
                        .get(((n >> shift) & 0xf) as usize)
                        .copied()
                        .unwrap_or(b'0');
                }
                // The bytes are `0x` and ASCII hex digits, so they are valid text.
                if let Ok(text) = core::str::from_utf8(&text) {
                    out.push_str(text);
                }
            }
        }
    }
}

/// The bytes a fixed sink was asked to hold and what it can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overflow {
    /// Every byte the writer asked the sink for, the ones that did not fit
    /// included: the capacity the document would have needed.
    pub needed: usize,
    /// The sink's capacity, `N`.
    pub capacity: usize,
}

impl fmt::Display for Overflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "wrote {} bytes into a buffer of {}",
            self.needed, self.capacity
        )
    }
}

/// `N` bytes of text, inline, that refuse what does not fit. See the module
/// documentation for the contract; the short form is: a prefix is never
/// delivered as if it were the whole, and nothing is ever allocated.
///
/// Built on [`crate::bounded::PlacedText`], the repo's fixed text whose length lies ahead of its
/// bytes, and not on [`crate::bounded::BoundedString`], whose bound is only advisory on the
/// growable backing: a buffer a caller chose for its bound must hold that bound on every build.
/// What it counts lies first too, so its code is one body for every `N` (R4800).
// `repr(C)`: the count and the text's length lie first, at the same offsets for every `N`.
#[derive(Debug)]
#[repr(C)]
pub struct FixedText<const N: usize> {
    /// Bytes asked for since the last [`Self::clear`], whether they fit or not.
    demanded: usize,
    text: crate::bounded::PlacedText<N>,
}

impl<const N: usize> FixedText<N> {
    /// An empty buffer. `const`, so one can sit in a `static`.
    pub const fn new() -> Self {
        Self {
            demanded: 0,
            text: crate::bounded::PlacedText::new(),
        }
    }

    /// [`Self::new`] made at `place`, nothing written to its bytes: a buffer made where its holder
    /// keeps it, with no frame of its size on the way.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it.
    pub unsafe fn init_at(place: core::ptr::NonNull<Self>) {
        let at = place.as_ptr();
        // SAFETY: the caller's; the bytes are `MaybeUninit`, so the counts alone make it whole.
        unsafe {
            core::ptr::addr_of_mut!((*at).demanded).write(0);
            crate::bounded::PlacedText::init_at(core::ptr::NonNull::new_unchecked(
                core::ptr::addr_of_mut!((*at).text),
            ));
        }
    }

    /// Whether a document of `len` bytes fits, read against the room as a value (R4800).
    pub fn fits(len: usize) -> bool {
        len <= crate::bounded::room::<N>()
    }

    /// Empty the buffer and forget the refusal, ready for the next document.
    pub fn clear(&mut self) {
        self.text.clear();
        self.demanded = 0;
    }

    /// The capacity, `N`.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many bytes were asked for since the last [`Self::clear`].
    pub fn demanded(&self) -> usize {
        self.demanded
    }

    /// Whether a write was refused since the last [`Self::clear`].
    pub fn overflowed(&self) -> bool {
        self.demanded > crate::bounded::room::<N>()
    }

    /// The refusal, if there was one.
    pub fn overflow(&self) -> Option<Overflow> {
        self.overflowed().then_some(Overflow {
            needed: self.demanded,
            capacity: N,
        })
    }

    /// The text taken out as a result: `Ok` only if nothing was refused.
    ///
    /// This is the way to read a document that was written into the buffer. It
    /// cannot answer `Ok` with a cut-short text.
    pub fn finish(&self) -> Result<&str, Overflow> {
        match self.overflow() {
            None => Ok(self.text.as_str()),
            Some(overflow) => Err(overflow),
        }
    }

    /// What the buffer holds, WITHOUT asking whether something was refused. After
    /// a refusal it is a prefix of the document, which is why this is not the way
    /// to take a reply out: use [`Self::finish`].
    pub fn prefix(&self) -> &str {
        self.text.as_str()
    }
}

impl<const N: usize> Default for FixedText<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> fmt::Write for FixedText<N> {
    // Out of line, and a shell: every piece a writer pushes is a call of this, so a call site
    // keeps the two arguments it hands, and the count and the append are one body for every `N`
    // (`PlacedText::push_counted`), past a refusal appending nothing, so the text stays a prefix
    // and `needed` the size the whole document needs.
    #[inline(never)]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.text
            .push_counted(&mut self.demanded, s)
            .map_err(|_| fmt::Error)
    }
}

impl<const N: usize> TextOut for FixedText<N> {}

/// A text held in place takes each piece whole or not at all
/// ([`crate::bounded::PlacedText::push_str`]): a writer
/// whose pieces could carry it past its room hands them to a [`FixedText`], which says so.
impl<const N: usize> TextOut for crate::bounded::PlacedText<N> {}

/// Text written into bytes the caller lends, under [`FixedText`]'s contract: what does not fit is
/// refused and counted, what is held stays a prefix of the document, and [`Self::finish`] answers
/// `Ok` only if nothing was refused. One body for every length of buffer, so a writer that writes
/// a text into a buffer of its stack and, past it, again into one of the length the first write
/// counted ([`Overflow::needed`]) writes both through the same sink.
pub struct SliceText<'a> {
    bytes: &'a mut [u8],
    /// Bytes asked for, whether they fit or not; while none was refused, the bytes held.
    demanded: usize,
}

impl<'a> SliceText<'a> {
    /// An empty text over `bytes`.
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, demanded: 0 }
    }

    /// The text taken out as a result: `Ok` only if nothing was refused.
    pub fn finish(&self) -> Result<&str, Overflow> {
        match self.bytes.get(..self.demanded) {
            // Only whole texts are copied in, so what is held is UTF-8 and reads as it.
            Some(held) => Ok(core::str::from_utf8(held).unwrap_or_default()),
            None => Err(Overflow {
                needed: self.demanded,
                capacity: self.bytes.len(),
            }),
        }
    }
}

impl fmt::Write for SliceText<'_> {
    // Out of line, as `FixedText`'s is: every piece a writer pushes is a call of this.
    #[inline(never)]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let at = self.demanded;
        self.demanded = at.saturating_add(s.len());
        // Past a refusal `at` is past the bytes, so nothing more is written and the text held
        // stays a prefix. The room is cut to the text's own length, so the copy holds no panic
        // of a mismatch.
        let Some(into) = self
            .bytes
            .get_mut(at..)
            .and_then(|rest| rest.get_mut(..s.len()))
        else {
            return Err(fmt::Error);
        };
        into.copy_from_slice(s.as_bytes());
        Ok(())
    }
}

impl TextOut for SliceText<'_> {}

/// Text on the heap under [`FixedText`]'s contract: a write the heap has no room for is refused
/// and remembered, the text held stays a prefix of the document, and [`Self::finish`] hands the
/// text out only if nothing was refused. Each write asks the heap with `try_reserve`
/// ([`crate::bounded::push_heap_text`]), so a full heap is an answer the caller gives, where a
/// `String` growing would end the program.
#[cfg(feature = "alloc")]
#[derive(Debug, Default)]
pub struct HeapText {
    text: alloc::string::String,
    refused: bool,
}

#[cfg(feature = "alloc")]
impl HeapText {
    /// An empty text, which holds no memory until it is written.
    pub const fn new() -> Self {
        Self {
            text: alloc::string::String::new(),
            refused: false,
        }
    }

    /// An empty text with room for `bytes` bytes, or one that has refused where the heap has not
    /// the room. A text written within its room lies in one block from its first byte to its last,
    /// where one that grows leaves what it held in each block it grew out of.
    pub fn with_room(bytes: usize) -> Self {
        let mut text = alloc::string::String::new();
        let refused = text.try_reserve_exact(bytes).is_err();
        Self { text, refused }
    }

    /// The text written, or the refusal of the heap if any write was refused.
    pub fn finish(self) -> Result<alloc::string::String, crate::bounded::CapacityFull<()>> {
        if self.refused {
            return Err(crate::bounded::CapacityFull(()));
        }
        Ok(self.text)
    }
}

#[cfg(feature = "alloc")]
impl fmt::Write for HeapText {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        // Past a refusal nothing more is written, so the text held stays a prefix.
        if self.refused {
            return Err(fmt::Error);
        }
        crate::bounded::push_heap_text(&mut self.text, s).map_err(|_| {
            self.refused = true;
            fmt::Error
        })
    }
}

#[cfg(feature = "alloc")]
impl TextOut for HeapText {}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv4Addr;

    /// The address adapter writes what `core::net`'s `Display` writes, the longest addresses
    /// whole. Turned red by a buffer under the longest text, which the adapter refuses.
    #[test]
    fn an_address_is_written_as_the_formatter_writes_it() {
        use core::net::{Ipv6Addr, SocketAddrV6};
        let widest = Ipv6Addr::new(
            0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
        );
        for ip in [
            IpAddr::V4(Ipv4Addr::new(255, 255, 255, 255)),
            IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv4Addr::new(10, 0, 0, 1).to_ipv6_mapped()),
            IpAddr::V6(widest),
        ] {
            assert_eq!(std::format!("{}", AddrText(ip)), std::format!("{ip}"));
            let at = SocketAddr::new(ip, 65535);
            assert_eq!(std::format!("{}", AddrText(at)), std::format!("{at}"));
        }
        let scoped = SocketAddr::V6(SocketAddrV6::new(widest, 65535, 0, u32::MAX));
        assert_eq!(
            std::format!("{}", AddrText(scoped)),
            std::format!("{scoped}")
        );
    }

    /// A sentence the heap may refuse says what the one it may not says.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_sentence_that_may_be_refused_says_the_same() {
        assert_eq!(
            try_sentence!("at byte ", 12u32, ": ", "expected a name").ok(),
            Some(sentence!("at byte ", 12u32, ": ", "expected a name"))
        );
    }

    #[test]
    fn the_number_writers_print_what_the_formatter_prints() {
        for n in [0u64, 1, 9, 10, 99, 100, 65_535, 4_294_967_295, u64::MAX] {
            let mut t: FixedText<24> = FixedText::new();
            t.push_u64(n);
            assert_eq!(t.finish(), Ok(std::format!("{n}").as_str()), "decimal {n}");
        }
        for n in [0u128, 1, 0xf, 0x10, 0xabcd, u64::MAX as u128, u128::MAX] {
            let mut t: FixedText<40> = FixedText::new();
            t.push_hex_u128(n);
            assert_eq!(t.finish(), Ok(std::format!("{n:x}").as_str()), "hex {n}");
        }
    }

    /// Every address of the corpus (each IPv4 class, each zero-run case of RFC 5952, the
    /// IPv4-mapped and -translated forms, a scope and the widest port) is written as the corpus
    /// says, by the writer the build links and, where the build names `host-address-text`, by the
    /// core's own writer too. Turned red by a writer that compresses a lone zero group, keeps a
    /// later run of equal length, or writes a mapped address as groups.
    #[test]
    fn every_address_of_the_corpus_is_written_as_the_corpus_says() {
        for &(ip, text) in crate::address_text::corpus::ADDRESSES {
            let mut held = [0u8; IP_TEXT_ROOM];
            assert_eq!(
                own_ip_text(ip, &mut held),
                text,
                "the core's writer, {ip:?}"
            );
            let mut t: FixedText<IP_TEXT_LEN> = FixedText::new();
            t.push_ip(ip);
            assert_eq!(t.finish(), Ok(text), "the linked writer, {ip:?}");
        }
        for &(at, text) in crate::address_text::corpus::SOCKET_ADDRESSES {
            let mut t: FixedText<SOCKET_ADDR_TEXT_LEN> = FixedText::new();
            t.push_socket_addr(at);
            assert_eq!(t.finish(), Ok(text), "{at:?}");
        }
    }

    /// The host library writes every address of the corpus as the corpus says, so a link's end
    /// reads the same whichever form the build links. Each is written into a buffer of no zero
    /// byte, so the text ends at the NUL the library wrote. Turned red by a host writer handed the
    /// wrong family number or the address's bytes in the wrong order, or one that measures the
    /// text past its NUL.
    #[cfg(all(feature = "host-address-text", not(miri)))]
    #[test]
    fn the_host_writes_every_address_of_the_corpus_as_the_corpus_says() {
        for &(ip, text) in crate::address_text::corpus::ADDRESSES {
            let mut held = [b'x'; IP_TEXT_ROOM];
            assert_eq!(
                crate::address_text::host::write_ip(ip, &mut held),
                text,
                "{ip:?}"
            );
        }
    }

    /// The one address the two forms write differently: an IPv4-compatible one, which the GNU
    /// C library writes as `::a.b.c.d` and the core as `Ipv6Addr`'s `Display` does, in groups.
    /// Read back, each text is the same address.
    #[cfg(all(
        all(feature = "host-address-text", not(miri)),
        target_os = "linux",
        target_env = "gnu"
    ))]
    #[test]
    fn an_ipv4_compatible_address_is_the_one_the_two_forms_write_apart() {
        let ip = IpAddr::V6(core::net::Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0xc000, 0x0280));
        let (mut own, mut host) = ([0u8; IP_TEXT_ROOM], [0u8; IP_TEXT_ROOM]);
        assert_eq!(own_ip_text(ip, &mut own), "::c000:280");
        assert_eq!(
            crate::address_text::host::write_ip(ip, &mut host),
            "::192.0.2.128"
        );
        assert_eq!(crate::address_text::read_ip_addr(b"::c000:280"), Some(ip));
        assert_eq!(
            crate::address_text::read_ip_addr(b"::192.0.2.128"),
            Some(ip)
        );
    }

    /// An address is one write of its whole text: a fixed sink too short for it keeps none of it
    /// and counts all of it, as it does any text it refuses. Turned red by an address composed
    /// through the sink a piece at a time, which leaves the pieces that fit in the refused sink.
    #[test]
    fn an_address_is_written_whole_or_not_at_all() {
        let at = SocketAddr::from(([192, 168, 1, 50], 7447));
        let mut short: FixedText<8> = FixedText::new();
        short.push_str("udp/");
        short.push_socket_addr(at);
        assert_eq!(short.prefix(), "udp/");
        assert_eq!(
            short.overflow(),
            Some(Overflow {
                needed: "udp/192.168.1.50:7447".len(),
                capacity: 8
            })
        );
        let mut short: FixedText<4> = FixedText::new();
        short.push_ip(at.ip());
        assert_eq!(short.prefix(), "");
        assert_eq!(
            short.overflow().map(|o| o.needed),
            Some("192.168.1.50".len())
        );
    }

    /// A text over lent bytes holds what fits and, past them, holds a prefix and counts the whole
    /// document, so a second write into bytes of the length counted holds all of it. Turned red
    /// by a write that copies the part of a piece that fits (the text held is no longer a prefix
    /// of whole pieces) or that stops counting at a refusal.
    #[test]
    fn a_text_over_lent_bytes_holds_what_fits_and_counts_what_does_not() {
        let at = SocketAddr::from(([192, 168, 1, 50], 7447));
        let whole = "udp/192.168.1.50:7447";
        let mut short = [0u8; 8];
        let mut text = SliceText::new(&mut short);
        text.push_str("udp/");
        text.push_socket_addr(at);
        text.push_str("");
        assert_eq!(
            text.finish(),
            Err(Overflow {
                needed: whole.len(),
                capacity: 8
            })
        );
        assert_eq!(&short[..4], b"udp/", "the piece that fit");
        assert_eq!(&short[4..], [0; 4], "nothing of the refused address");
        let mut exact = [0u8; "udp/192.168.1.50:7447".len()];
        let mut text = SliceText::new(&mut exact);
        text.push_str("udp/");
        text.push_socket_addr(at);
        assert_eq!(text.finish(), Ok(whole));
        let mut none: [u8; 0] = [];
        assert_eq!(SliceText::new(&mut none).finish(), Ok(""), "an empty text");
    }

    /// A text over lent bytes writes every piece as a fixed sink does. Turned red by a write that
    /// puts a piece anywhere but after the one before it.
    #[test]
    fn a_text_over_lent_bytes_writes_as_a_fixed_sink_does() {
        use core::net::{Ipv6Addr, SocketAddrV6};
        let scoped = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7446,
            0,
            3,
        ));
        for at in [SocketAddr::from(([10, 0, 0, 1], 7447)), scoped] {
            let mut fixed: FixedText<64> = FixedText::new();
            let mut bytes = [0u8; 64];
            let mut lent = SliceText::new(&mut bytes);
            for out in [&mut fixed as &mut dyn TextOut, &mut lent] {
                out.push_str("udp/");
                out.push_socket_addr(at);
                out.push('#');
                out.push_u64(42);
            }
            assert_eq!(lent.finish(), fixed.finish(), "{at}");
        }
    }

    #[test]
    fn a_line_of_parts_is_the_line_the_formatter_makes() {
        let mut t: FixedText<64> = FixedText::new();
        write_parts(
            &mut t,
            &[
                LogPart::Str("stack: peak "),
                LogPart::U64(3524),
                LogPart::Str(" of "),
                LogPart::U64(32768),
                LogPart::Str(" bytes"),
            ],
        );
        assert_eq!(
            t.finish(),
            Ok(std::format!("stack: peak {} of {} bytes", 3524, 32768).as_str())
        );
    }

    #[test]
    fn an_address_part_is_what_the_padded_alternate_hex_format_prints() {
        for n in [0u32, 1, 0xf, 0x10, 0x2000_0000, 0xdead_beef, u32::MAX] {
            let mut t: FixedText<16> = FixedText::new();
            write_parts(&mut t, &[LogPart::Hex32(n)]);
            assert_eq!(t.finish(), Ok(std::format!("{n:#010x}").as_str()), "{n}");
        }
    }

    #[test]
    fn the_integers_and_text_convert_into_the_part_they_are() {
        assert_eq!(LogPart::from(7u8), LogPart::U64(7));
        assert_eq!(LogPart::from(65_535u16), LogPart::U64(65_535));
        assert_eq!(LogPart::from(u32::MAX), LogPart::U64(u64::from(u32::MAX)));
        assert_eq!(LogPart::from(u64::MAX), LogPart::U64(u64::MAX));
        assert_eq!(LogPart::from(12usize), LogPart::U64(12));
        assert_eq!(LogPart::from("x"), LogPart::Str("x"));
    }

    #[test]
    fn a_number_that_does_not_fit_is_refused_and_counted_like_any_text() {
        let mut t: FixedText<3> = FixedText::new();
        t.push_u64(12_345);
        assert_eq!(
            t.finish(),
            Err(Overflow {
                needed: 5,
                capacity: 3
            })
        );
    }

    #[test]
    fn a_document_that_fits_is_the_text_and_a_document_of_exactly_n_bytes_fits() {
        let mut t: FixedText<8> = FixedText::new();
        t.push_str("abcd");
        t.push('e');
        t.push_str("fgh");
        assert_eq!(t.finish(), Ok("abcdefgh"));
        assert_eq!(t.demanded(), 8);
        assert!(!t.overflowed());
    }

    #[test]
    fn one_byte_more_is_refused_and_the_size_it_needs_is_reported() {
        let mut t: FixedText<8> = FixedText::new();
        t.push_str("abcdefgh");
        t.push('i');
        assert_eq!(
            t.finish(),
            Err(Overflow {
                needed: 9,
                capacity: 8
            })
        );
        // The text is the prefix that fit, never a prefix with a hole in it.
        assert_eq!(t.prefix(), "abcdefgh");
    }

    #[test]
    fn nothing_is_written_after_a_refusal_so_a_short_write_cannot_fill_the_gap() {
        let mut t: FixedText<6> = FixedText::new();
        t.push_str("abcd");
        t.push_str("efgh"); // refused: 8 > 6
        t.push('x'); // would fit in the two bytes left, and must not
        assert_eq!(t.prefix(), "abcd");
        assert_eq!(
            t.overflow(),
            Some(Overflow {
                needed: 9,
                capacity: 6
            })
        );
    }

    #[test]
    fn clear_makes_the_buffer_ready_for_the_next_document() {
        let mut t: FixedText<4> = FixedText::new();
        t.push_str("abcde");
        assert!(t.overflowed());
        t.clear();
        t.push_str("wxyz");
        assert_eq!(t.finish(), Ok("wxyz"));
    }

    #[test]
    fn write_macro_reaches_the_sink_and_a_refusal_is_a_fmt_error() {
        use core::fmt::Write as _;
        let mut t: FixedText<4> = FixedText::new();
        assert!(write!(t, "{}", 123).is_ok());
        assert!(write!(t, "{}", 45).is_err());
        assert_eq!(t.overflow().map(|o| o.needed), Some(5));
    }

    /// A growing sink and a fixed one write an address the same, as the formatter writes it: a scoped
    /// IPv6 end, an IPv4-mapped one and an IPv4 one, each with its port and bare. Turned red by a
    /// sink whose address writer is not the one composer's.
    #[cfg(feature = "alloc")]
    #[test]
    fn every_sink_writes_an_address_as_the_formatter_does() {
        use core::net::{Ipv6Addr, SocketAddrV6};
        let ends = [
            SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
                7446,
                0,
                3,
            )),
            SocketAddr::from((Ipv4Addr::new(10, 0, 0, 1).to_ipv6_mapped(), 7447)),
            SocketAddr::from(([224, 0, 0, 224], 7446)),
        ];
        for at in ends {
            let mut s = alloc::string::String::new();
            s.push_socket_addr(at);
            s.push(' ');
            s.push_ip(at.ip());
            let mut f: FixedText<128> = FixedText::new();
            f.push_socket_addr(at);
            f.push(' ');
            f.push_ip(at.ip());
            assert_eq!(f.finish(), Ok(s.as_str()), "{at:?}");
            assert_eq!(s, std::format!("{at} {}", at.ip()), "{at:?}");
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn a_string_takes_any_amount_and_writes_the_same_bytes() {
        fn document(out: &mut dyn TextOut) {
            out.push_str("{\"k\":");
            out.push('1');
            out.push('}');
        }
        let mut s = alloc::string::String::new();
        document(&mut s);
        let mut f: FixedText<16> = FixedText::new();
        document(&mut f);
        assert_eq!(f.finish(), Ok(s.as_str()));
    }

    /// A number is put as `{n}` prints it and a `Hex` as `{n:#x}` does, at the ends of each
    /// width. Turned red by a digit dropped or a prefix left out in `put_number` or `Hex`.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_number_piece_is_what_the_formatter_prints() {
        for n in [0u64, 1, 9, 10, 0x1f, 1 << 32, u64::MAX - 1, u64::MAX] {
            assert_eq!(crate::sentence![n], std::format!("{n}"));
            assert_eq!(crate::sentence![Hex(n)], std::format!("{n:#x}"));
        }
        assert_eq!(crate::sentence![u8::MAX], "255");
        assert_eq!(crate::sentence![u16::MAX], "65535");
        assert_eq!(crate::sentence![u32::MAX], "4294967295");
        assert_eq!(crate::sentence![usize::MAX], std::format!("{}", usize::MAX));
    }

    /// Every character is shown as its `Debug` shows it. Turned red by taking the double quote
    /// through `escape_debug`, which escapes it where `Debug` does not.
    #[test]
    fn a_character_is_shown_as_its_debug_shows_it() {
        for c in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
            let mut shown: FixedText<16> = FixedText::new();
            CharDebug(c).put_to(&mut shown);
            assert_eq!(shown.finish(), Ok(std::format!("{c:?}").as_str()));
        }
    }

    /// A type that puts its own pieces: a name between two texts and a count.
    struct Named<'a>(&'a str, u32);

    impl Pieces for Named<'_> {
        fn put_to(&self, out: &mut dyn PieceOut) {
            crate::put_pieces!(out, "the field `", self.0, "` holds ", self.1);
        }
    }

    crate::nested_pieces!(Named<'_>);

    impl fmt::Display for Named<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            show(self, f)
        }
    }

    /// A sentence is the text `format!` builds of the same pieces, a type's own pieces among
    /// them, borrowed or owned. Turned red by a piece put out of order in `put_all`.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_sentence_is_the_text_the_formatter_builds() {
        let name = std::string::String::from("id");
        let named = Named(&name, 7);
        assert_eq!(std::format!("{named}"), "the field `id` holds 7");
        assert_eq!(
            crate::sentence!["values: ", named, " (", name, ", ", &name, ")"],
            std::format!("values: {named} ({name}, {name})")
        );
    }

    /// A literal is put where it stands among the other pieces, and one that a method or an
    /// operator continues is the expression it begins; a trailing comma, a sentence of literals
    /// alone and one of none say the same text. Turned red by a literal dropped or put out of order
    /// by the macro's walk.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_sentences_literals_are_its_pieces_in_order() {
        assert_eq!(crate::sentence!["a", "b", 3, "c",], "ab3c");
        assert_eq!(crate::sentence!["only"], "only");
        assert_eq!(crate::sentence!["four".len(), "=", 2 + 2], "4=4");
        assert_eq!(crate::sentence![-1, "/", 'x'.len_utf8()], "-1/1");
        let (one, two) = ("\0", 2u8);
        assert_eq!(
            crate::sentence![one, two],
            "\x002",
            "a value's NUL is its own"
        );
        assert_eq!(
            crate::sentence!["caf\u{e9} ", two, "\u{c548}"],
            "caf\u{e9} 2\u{c548}"
        );
    }

    /// A sink is put the literals in order, those that stand together as one piece, whether the
    /// list holds other pieces or literals alone, after a trailing comma too. Turned red by a
    /// literal dropped or put out of order by `put_pieces!`'s walk, or a sink handed another
    /// argument.
    #[test]
    fn put_pieces_puts_its_literals_in_order() {
        let mut mixed: FixedText<32> = FixedText::new();
        crate::put_pieces!(&mut mixed, "a", 7u32, "b".len(), "c",);
        assert_eq!(mixed.finish(), Ok("a71c"));
        let mut literals: FixedText<32> = FixedText::new();
        crate::put_pieces!(&mut literals, "only", " these");
        assert_eq!(literals.finish(), Ok("only these"));
    }

    /// A formatter that refuses a piece ends the `Display` with its refusal, and nothing is put
    /// after the piece it refused. Turned red by a `Shown` that keeps putting past a refusal.
    #[test]
    fn a_display_of_pieces_stops_at_its_formatters_refusal() {
        use core::fmt::Write as _;
        let mut short: FixedText<12> = FixedText::new();
        assert!(write!(short, "{}", Named("id", 7)).is_err());
        assert_eq!(short.prefix(), "the field `");
        assert_eq!(short.demanded(), "the field `".len() + "id".len());
    }

    /// A fraction is its point and digits, the zeros it opens with kept and those it ends in left
    /// out, and nothing where it is none. Turned red by an opening zero lost, an ending one kept,
    /// or a bare point.
    #[test]
    fn a_fraction_keeps_its_opening_zeros_and_drops_its_ending_ones() {
        const WIDEST: u64 = 1_000_000_000_000_000_000;
        for (part, one, shown) in [
            (0, 1_000_000_000, ""),
            (0, 1, ""),
            (500_000_000, 1_000_000_000, ".5"),
            (1, 1_000_000_000, ".000000001"),
            (20_300, 1_000_000, ".0203"),
            (WIDEST - 1, WIDEST, ".999999999999999999"),
        ] {
            let mut text: FixedText<32> = FixedText::new();
            text.push_fraction(part, one);
            assert_eq!(text.finish(), Ok(shown), "{part} of {one}");
        }
    }

    /// A signed number is its decimal, with a minus before a negative one, as `{n}` prints it,
    /// at both ends of its width. Turned red by a minus lost, or by the magnitude of the most
    /// negative number taken by negating it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_signed_number_is_its_decimal_after_its_sign() {
        assert_eq!(
            crate::sentence![-7i8, " ", i8::MIN, " ", i8::MAX, " ", 0i16],
            "-7 -128 127 0"
        );
        assert_eq!(
            crate::sentence![i64::MIN, " ", i32::MIN, " ", isize::MAX],
            std::format!("{} {} {}", i64::MIN, i32::MIN, isize::MAX)
        );
    }

    /// A number of 128 bits is its decimal, with a minus before a negative one, as `{n}` prints
    /// it, at both ends of its width. Turned red by a digit lost past the 64th bit or a minus
    /// lost.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_wide_number_is_its_decimal_after_its_sign() {
        assert_eq!(
            crate::sentence![
                i128::MIN,
                " ",
                i128::MAX,
                " ",
                u128::MAX,
                " ",
                0u128,
                " ",
                -1i128
            ],
            std::format!("{} {} {} 0 -1", i128::MIN, i128::MAX, u128::MAX)
        );
    }

    /// A text is shown as `{s:?}` shows it for every escape `str`'s `Debug` has: the quotes,
    /// the backslash, the named control characters, the other control characters, a combining
    /// mark first and after a letter, a character a font has no glyph for, and plain text in
    /// several scripts. Turned red by a character escaped another way than `Debug` escapes it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_text_is_shown_as_its_debug_shows_it() {
        let texts = [
            "",
            "plain",
            "\"double\" and 'single' quotes",
            "back\\slash",
            "\t\r\n\0",
            "\u{1}\u{1b}\u{7f}\u{80}\u{9f}",
            "\u{301}a\u{301}",
            "\u{200b}\u{feff}\u{e000}\u{10ffff}",
            "\u{fffd}\u{2028}\u{ad}",
            "zone \u{e9}t\u{e9} \u{c548}\u{b155} \u{1f600}",
        ];
        for text in texts {
            assert_eq!(
                crate::sentence![StrDebug(text)],
                std::format!("{text:?}"),
                "{text:?}"
            );
        }
        let mut every = std::string::String::new();
        for code in (0..0x3000u32)
            .chain(0xe000..0xe100)
            .chain(0x1_0000..0x1_0100)
        {
            if let Some(c) = char::from_u32(code) {
                every.push(c);
            }
        }
        assert_eq!(
            crate::sentence![StrDebug(&every)],
            std::format!("{every:?}")
        );
    }

    /// Each kind of piece is put as `format!` prints the value it holds, a value with pieces of
    /// its own among them, borrowed or reached through its table. Turned red by a piece put as
    /// another kind, or a number or text put with the wrong form.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_piece_is_put_as_its_kind_prints() {
        let named = Named("id", 7);
        let table: &dyn Pieces = &named;
        let borrowed = &named;
        let wide = u128::MAX;
        let negative = i128::MIN;
        let parts = [
            Piece::Text("t "),
            Piece::Unsigned(42),
            Piece::Signed(-42),
            Piece::Wide(&wide),
            Piece::WideSigned(&negative),
            Piece::Hex(0xbeef),
            Piece::StrDebug("a\"b"),
            Piece::CharDebug('\n'),
            Piece::Nested(&named),
            table.as_piece(),
            (&borrowed).as_piece(),
        ];
        assert_eq!(
            text_of(&"\0".repeat(parts.len()), &parts),
            std::format!(
                "t 42-42{wide}{negative}0xbeef{:?}{:?}{named}{named}{named}",
                "a\"b",
                '\n'
            )
        );
        assert!(matches!(7u8.as_piece(), Piece::Unsigned(7)));
        assert!(matches!((-7i16).as_piece(), Piece::Signed(-7)));
        assert!(matches!("x".as_piece(), Piece::Text("x")));
        assert!(matches!(Hex(3).as_piece(), Piece::Hex(3)));
    }
}
