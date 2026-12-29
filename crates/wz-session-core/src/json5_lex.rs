// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2824 — the JSON5 LEXER: the grammar of `json5`, with no allocator.
//!
//! `json5` builds a tree, which needs `alloc`. A reader on a target with no
//! heap needs the same grammar and no tree: it walks the document and copies
//! out only the few values it wants, into storage of its own. Writing that
//! reader against a second copy of the grammar would give the two readers two
//! chances to disagree about what a JSON5 document is. So the grammar lives
//! here once, and both read through it: `json5::parse` builds its tree from
//! these scans, and the no-heap readers (the MCU's config-write decoder in
//! `admin_connect`) walk with them directly.
//!
//! What is here is the grammar of <https://spec.json5.org>: its white space, `//`
//! and `/* */` comments, bare member names, single- and double-quoted strings
//! with their escapes (`\uXXXX` surrogate pairs and line continuations among
//! them), numbers kept as their source text, `Infinity` and `NaN` among them, and
//! the three keywords. Every document the grammar holds is read, and one it does
//! not hold is refused at the byte it leaves the grammar at. A bare name is read
//! wider than it: [`Lexer::member_name`] says where.

/// Why a document could not be read, with the byte offset it failed at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Json5Error {
    /// Byte offset into the input where the parse stopped.
    pub offset: usize,
    /// What was expected there.
    pub expected: &'static str,
}

impl Json5Error {
    /// What [`Self::expected`] names when the destination of a decoded value had no room for it:
    /// a fixed buffer that was full, or a heap that refused memory. It is the one refusal that is
    /// not about the document, so a caller tells it apart ([`Self::is_no_room`]) to answer that the
    /// reader could not hold the document rather than that the document is malformed.
    pub const NO_ROOM: &'static str = "room for the decoded value";

    /// Whether the read stopped because a destination had no room ([`Self::NO_ROOM`]), not at a
    /// fault of the document.
    pub fn is_no_room(&self) -> bool {
        self.expected == Self::NO_ROOM
    }
}

impl core::fmt::Display for Json5Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "at byte {}: expected {}", self.offset, self.expected)
    }
}

/// The bytes a scan of the text looks at together.
const WORD: usize = size_of::<usize>();

/// `byte` in every byte of a word.
const fn in_each(byte: u8) -> usize {
    usize::from_ne_bytes([byte; WORD])
}

/// The high bit of every byte of a word.
const HIGHS: usize = in_each(0x80);

/// How many bytes `text` begins with before the first one `stops` names, or all of them, read a
/// word at a time: `stops` answers a word with the high bit of the first byte it stops at, the
/// lowest being the first of the text, and with no lower bit.
#[inline]
fn run_len(text: &[u8], stops: impl Fn(usize) -> usize) -> usize {
    let mut rest = text;
    let last = loop {
        let Some((word, after)) = rest.split_first_chunk::<WORD>() else {
            // The bytes left, and zeros past them: a stop met past the end is the end.
            let mut word = [0; WORD];
            for (slot, byte) in word.iter_mut().zip(rest) {
                *slot = *byte;
            }
            break stops(usize::from_le_bytes(word));
        };
        let met = stops(usize::from_le_bytes(*word));
        if met != 0 {
            break met;
        }
        rest = after;
    };
    // No bit at all counts as many as a word has, which is past the bytes left.
    let within = (last.trailing_zeros() >> 3) as usize;
    let before = text.len().saturating_sub(rest.len());
    before.saturating_add(within.min(rest.len()))
}

/// The high bit of each byte of `word` that a bare member name is not written in: one that is no
/// ASCII letter or digit, `_` or `$`.
#[inline]
fn outside_bare_name(word: usize) -> usize {
    // The low seven bits of each byte, so no sum below carries out of the byte it is made in.
    let low = word & in_each(0x7f);
    let at_least = |bytes: usize, least: u8| -> usize {
        bytes.wrapping_add(in_each(0x80_u8.wrapping_sub(least)))
    };
    // A letter of either case as the small one; nothing else becomes one by it.
    let small = low | in_each(0x20);
    let letter = at_least(small, b'a') & !at_least(small, b'{');
    let digit = at_least(low, b'0') & !at_least(low, b':');
    let other_than = |mark: u8| at_least(low ^ in_each(mark), 1);
    let no_mark = other_than(b'_') & other_than(b'$');
    ((!letter & !digit & no_mark) | word) & HIGHS
}

/// The high bit of the first byte of `word` that is `byte`, and none below it.
#[inline]
fn first_of(word: usize, byte: u8) -> usize {
    let zeros = word ^ in_each(byte);
    zeros.wrapping_sub(in_each(0x01)) & !zeros & HIGHS
}

/// One of the three JSON5 keywords a value may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Json5Keyword {
    /// `true`.
    True,
    /// `false`.
    False,
    /// `null`.
    Null,
}

/// A string or member name as it appears in the source: the text between the
/// quotes (or the bare identifier), not yet unescaped. The scan that produced
/// it has already checked every escape, so decoding it cannot fail on the
/// text — only on the destination running out of room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Json5Str<'a> {
    raw: &'a str,
    /// Offset of `raw[0]` in the document, so a decode can still name a byte.
    at: usize,
    quoted: bool,
    /// Whether `raw` holds an escape; where it holds none, it is the decoded text.
    escaped: bool,
}

/// Room for a string of `N` bytes decoded ([`Json5Str::text_in`]), of which nothing but the count
/// is written until one is.
pub type TextRoom<const N: usize> = heapless::String<N>;

impl<'a> Json5Str<'a> {
    /// The raw source bytes, escapes unresolved.
    pub fn raw(&self) -> &'a [u8] {
        self.raw.as_bytes()
    }

    /// The decoded text where it lies in the source, for one written with no
    /// escape; `None` for one that has to be decoded ([`Self::decode_into`]).
    pub fn plain(&self) -> Option<&'a str> {
        (!self.escaped).then_some(self.raw)
    }

    /// The decoded text, for a reader that matches it against texts it knows: where it lies in
    /// the source, or decoded into `room`, handed empty, for one written with an escape. `None`
    /// for one decoded past `room`.
    // One body for every text a reader matches.
    #[inline(never)]
    pub fn text_in<'r, const N: usize>(&self, room: &'r mut TextRoom<N>) -> Option<&'r str>
    where
        'a: 'r,
    {
        if let Some(plain) = self.plain() {
            return Some(plain);
        }
        self.decode_into(room).ok()?;
        Some(room.as_str())
    }

    /// Where the raw text begins, in bytes of the document.
    pub fn at(&self) -> usize {
        self.at
    }

    /// Whether this came from a bare identifier rather than a quoted string.
    pub fn is_identifier(&self) -> bool {
        !self.quoted
    }

    /// Whether the decoded text equals `text`, without decoding into storage.
    pub fn eq_str(&self, text: &str) -> bool {
        if let Some(plain) = self.plain() {
            return plain == text;
        }
        struct Cmp<'t> {
            rest: &'t str,
            equal: bool,
        }
        impl core::fmt::Write for Cmp<'_> {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                match self.rest.strip_prefix(s) {
                    Some(rest) if self.equal => self.rest = rest,
                    _ => self.equal = false,
                }
                Ok(())
            }
        }
        let mut cmp = Cmp {
            rest: text,
            equal: true,
        };
        // The text was validated by the scan, so the only failure is the sink's,
        // and this sink never fails.
        let _ = self.decode_into(&mut cmp);
        cmp.equal && cmp.rest.is_empty()
    }

    /// Resolve the escapes into `out`. `Err` carries the offset of the piece
    /// the destination could not take, with `expected` naming the reason.
    ///
    /// `core::fmt::Write` rather than a bespoke trait, so `String` and
    /// `heapless::String` are both destinations, and one that runs out of
    /// room says so with `fmt::Error`.
    pub fn decode_into(&self, out: &mut dyn core::fmt::Write) -> Result<(), Json5Error> {
        if let Some(plain) = self.plain() {
            return out.write_str(plain).map_err(|_| Json5Error {
                offset: self.at,
                expected: Json5Error::NO_ROOM,
            });
        }
        let mut lex = Lexer {
            rest: self.raw,
            end: self.at.saturating_add(self.raw.len()),
        };
        lex.walk_string_body(None, Some(out))
    }
}

/// A cursor over a JSON5 document: the text it has still to read.
// The text ahead, rather than the whole and a place in it: each step asks for the next byte, and
// the place is asked for by a refusal alone.
#[derive(Debug, Clone)]
pub struct Lexer<'a> {
    rest: &'a str,
    /// The document's offset past the last byte of `rest`, which no reading moves: a lexer over a
    /// slice of a document (a string body being decoded) names document offsets by it.
    end: usize,
}

/// `text` from its first byte that `is_of` refuses.
#[inline]
fn past(mut text: &[u8], is_of: impl Fn(&u8) -> bool) -> &[u8] {
    while let [byte, rest @ ..] = text {
        if !is_of(byte) {
            break;
        }
        text = rest;
    }
    text
}

/// `text` from the end of the line it begins in, which is where a `//` comment ends.
fn past_line(mut text: &[u8]) -> &[u8] {
    while let [_, rest @ ..] = text {
        // The last two bytes of the second are U+2028's and U+2029's.
        if matches!(text, [b'\n' | b'\r', ..] | [0xe2, 0x80, 0xa8 | 0xa9, ..]) {
            break;
        }
        text = rest;
    }
    text
}

/// Whether `c`, a character past ASCII, is white space of JSON5: the no-break space, the byte
/// order mark, the two line terminators and Unicode's space separators.
fn is_wide_space(c: char) -> bool {
    matches!(
        c,
        '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// Whether the decimal digits `text` begins with are a `0` and more, which no number of JSON5 is
/// written with.
fn leads_with_zero(text: &[u8]) -> bool {
    matches!(text, [b'0', b'0'..=b'9', ..])
}

/// How many bytes the number `text` begins with is written in, or what it lacks.
fn number_len(text: &[u8]) -> Result<usize, &'static str> {
    let unsigned = match text {
        [b'-' | b'+', rest @ ..] => rest,
        _ => text,
    };
    let word = unsigned
        .strip_prefix(b"Infinity")
        .or_else(|| unsigned.strip_prefix(b"NaN"));
    let after = if let Some(after) = word {
        after
    } else if let [b'0', b'x' | b'X', hex @ ..] = unsigned {
        let after = past(hex, u8::is_ascii_hexdigit);
        if after.len() == hex.len() {
            return Err("hex digits after 0x");
        }
        after
    } else if leads_with_zero(unsigned) {
        return Err("no digit after a leading 0");
    } else {
        let mut after = past(unsigned, u8::is_ascii_digit);
        if let [b'.', fraction @ ..] = after {
            after = past(fraction, u8::is_ascii_digit);
        }
        if after.len() == unsigned.len() {
            return Err("a number");
        }
        if let [b'e' | b'E', exponent @ ..] = after {
            let digits = match exponent {
                [b'-' | b'+', rest @ ..] => rest,
                _ => exponent,
            };
            after = past(digits, u8::is_ascii_digit);
            if after.len() == digits.len() {
                return Err("exponent digits");
            }
        }
        after
    };
    Ok(text.len().saturating_sub(after.len()))
}

impl<'a> Lexer<'a> {
    /// A lexer at the start of `input`.
    pub fn new(input: &'a str) -> Self {
        Self {
            rest: input,
            end: input.len(),
        }
    }

    /// The current byte offset.
    pub fn pos(&self) -> usize {
        self.end.saturating_sub(self.rest.len())
    }

    /// The text read since `start`, a copy of this lexer taken where that text begins: for a reader
    /// that hands a value it stepped over whole to a reader of its own. Empty for a copy that has
    /// read further than this one.
    pub fn since(&self, start: &Self) -> &'a str {
        start
            .rest
            .len()
            .checked_sub(self.rest.len())
            .and_then(|read| start.rest.get(..read))
            .unwrap_or_default()
    }

    /// The text not read yet.
    pub fn ahead(&self) -> &'a str {
        self.rest
    }

    /// Move past `value` where the text ahead begins with it, and say whether it did: a value a
    /// reader has read before and kept the text of is stepped over by its bytes. Nothing is read
    /// where it does not.
    pub fn passes(&mut self, value: &str) -> bool {
        match self.rest.strip_prefix(value) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Whether the whole input has been consumed.
    pub fn at_end(&self) -> bool {
        self.rest.is_empty()
    }

    /// An error at the current offset.
    pub fn err(&self, expected: &'static str) -> Json5Error {
        Json5Error {
            offset: self.pos(),
            expected,
        }
    }

    /// The next byte, not consumed.
    pub fn peek(&self) -> Option<u8> {
        self.rest.as_bytes().first().copied()
    }

    /// The byte `ahead` past the next one, not consumed.
    fn peek_at(&self, ahead: usize) -> Option<u8> {
        self.rest.as_bytes().get(ahead).copied()
    }

    /// The next `n` bytes, consumed. The caller has just looked at them and knows them to be whole
    /// characters; a count past the end, or one that ends within a character, consumes nothing.
    #[inline]
    fn take(&mut self, n: usize) -> &'a str {
        let Some((taken, rest)) = self.rest.split_at_checked(n) else {
            return "";
        };
        self.rest = rest;
        taken
    }

    /// Move past `n` bytes the caller has just looked at ([`Self::take`]).
    #[inline]
    fn advance(&mut self, n: usize) {
        self.take(n);
    }

    /// Consume one byte, which the caller has just peeked and which is a character of its own; a
    /// byte of a longer one is not consumed. Taken as the character it is, not cut out as a byte:
    /// where the caller has matched the byte, no test of where a character ends is left to make.
    #[inline]
    pub fn bump(&mut self) {
        if self.peek().is_some_and(|byte| byte.is_ascii()) {
            let mut ahead = self.rest.chars();
            ahead.next();
            self.rest = ahead.as_str();
        }
    }

    /// Consume `byte` or fail naming `expected`.
    pub fn consume(&mut self, byte: u8, expected: &'static str) -> Result<(), Json5Error> {
        if self.peek() == Some(byte) {
            self.bump();
            Ok(())
        } else {
            Err(self.err(expected))
        }
    }

    /// [`Self::consume`] under the name its first callers use.
    pub fn expect(&mut self, byte: u8, expected: &'static str) -> Result<(), Json5Error> {
        self.consume(byte, expected)
    }

    /// Whitespace and both comment forms. An unterminated block comment is an
    /// error rather than an implicit end-of-file: it would otherwise swallow
    /// the rest of a config silently.
    // One body for every place a walk runs it between two tokens.
    #[inline(never)]
    pub fn skip_trivia(&mut self) -> Result<(), Json5Error> {
        loop {
            self.skip_space();
            let ahead = self.rest.as_bytes();
            let after = match ahead {
                [b'/', b'/', line @ ..] => past_line(line),
                [b'/', b'*', body @ ..] => {
                    let mut body = body;
                    loop {
                        body = match body {
                            [b'*', b'/', after @ ..] => break after,
                            [_, after @ ..] => after,
                            [] => return Err(self.err("*/ closing a block comment")),
                        };
                    }
                }
                _ => return Ok(()),
            };
            self.advance(ahead.len().saturating_sub(after.len()));
        }
    }

    /// Past the whitespace ahead.
    #[inline]
    fn skip_space(&mut self) {
        loop {
            match self.peek() {
                // Tab, line feed, vertical tab, form feed and carriage return.
                Some(b' ' | b'\t'..=b'\r') => self.bump(),
                Some(0x80..) => match self.wide(true) {
                    0 => return,
                    space => self.advance(space),
                },
                _ => return,
            }
        }
    }

    /// How many bytes the character ahead is written in where it lies past ASCII and is white
    /// space or not, as `space` asks; 0 where it is no such character.
    // Out of line: few documents hold one between two tokens.
    #[cold]
    #[inline(never)]
    fn wide(&self, space: bool) -> usize {
        match self.rest.chars().next() {
            Some(c) if !c.is_ascii() && is_wide_space(c) == space => c.len_utf8(),
            _ => 0,
        }
    }

    /// [`Self::skip_trivia`] where the next byte may begin some, and nothing done where it begins a
    /// token: what a walk asks for between two tokens. Most of them touch or lie a space apart,
    /// so the call is made for a comment alone.
    #[inline]
    pub(crate) fn next_token(&mut self) -> Result<(), Json5Error> {
        self.skip_space();
        match self.peek() {
            Some(b'/') => self.skip_trivia(),
            _ => Ok(()),
        }
    }

    /// [`Self::consume`] past any trivia before `byte`, which begins none itself.
    #[inline]
    fn consume_next(&mut self, byte: u8, expected: &'static str) -> Result<(), Json5Error> {
        if self.peek() != Some(byte) {
            self.skip_trivia()?;
        }
        self.consume(byte, expected)
    }

    /// Whether the next byte starts a number.
    pub fn at_number(&self) -> bool {
        // `Infinity` and `NaN` are numbers, and no other value begins with their letters.
        matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'0'..=b'9' | b'I' | b'N')
        )
    }

    /// Whether the next byte starts a quoted string.
    pub fn at_string(&self) -> bool {
        matches!(self.peek(), Some(b'"' | b'\''))
    }

    /// A keyword.
    // One body for every walk that reads a value.
    #[inline(never)]
    pub fn keyword(&mut self) -> Result<Json5Keyword, Json5Error> {
        for (word, kw) in [
            ("true", Json5Keyword::True),
            ("false", Json5Keyword::False),
            ("null", Json5Keyword::Null),
        ] {
            if self.rest.starts_with(word) {
                self.advance(word.len());
                return Ok(kw);
            }
        }
        Err(self.err("a value"))
    }

    /// The name of the next member of an object whose `{` or last `,` was read, past the `:` after
    /// it to where its value begins, or `None` past the object's `}`.
    // One body for every walk that reads a member.
    #[inline(never)]
    pub fn next_member(&mut self) -> Result<Option<Json5Str<'a>>, Json5Error> {
        self.next_token()?;
        match self.peek() {
            Some(b'}') => {
                self.bump();
                return Ok(None);
            }
            None => return Err(self.err("} closing an object")),
            _ => {}
        }
        let name = self.member_name()?;
        self.consume_next(b':', ": after a member name")?;
        self.next_token()?;
        Ok(Some(name))
    }

    /// A quoted string or a bare name, which begins with no digit.
    ///
    /// JSON5 takes the letters, digits, marks and connectors of Unicode into a bare name, and
    /// `\uXXXX` for one of them. Every character past ASCII but its white space is taken here, and
    /// every `\uXXXX`: which of them is a letter is a table of Unicode's in the image, and a reader
    /// that knows its names by their text refuses one it does not know whatever it is made of.
    // Within the one walk of a member, whose cursor it moves, rather than a call of its own.
    #[inline]
    pub fn member_name(&mut self) -> Result<Json5Str<'a>, Json5Error> {
        if self.at_string() {
            return self.string();
        }
        let start = self.clone();
        let bytes = self.rest.as_bytes();
        if !bytes.first().is_some_and(u8::is_ascii_digit) {
            self.advance(run_len(bytes, outside_bare_name));
        }
        let escaped = matches!(self.peek(), Some(b'\\' | 0x80..)) && self.name_past_ascii()?;
        let raw = self.since(&start);
        if raw.is_empty() {
            return Err(self.err("a member name"));
        }
        Ok(Json5Str {
            raw,
            at: start.pos(),
            quoted: false,
            escaped,
        })
    }

    /// The rest of a bare name from its first character past ASCII or its first escape, and whether
    /// it holds an escape.
    #[cold]
    #[inline(never)]
    fn name_past_ascii(&mut self) -> Result<bool, Json5Error> {
        let mut escaped = false;
        loop {
            self.advance(run_len(self.rest.as_bytes(), outside_bare_name));
            if self.peek() == Some(b'\\') {
                self.advance(1);
                self.consume(b'u', "\\u in a bare name")?;
                self.unicode_escape()?;
                escaped = true;
                continue;
            }
            match self.wide(false) {
                0 => return Ok(escaped),
                letter => self.advance(letter),
            }
        }
    }

    /// A quoted string, its escapes checked, returned undecoded. The lexer must
    /// be at the opening quote.
    pub fn string(&mut self) -> Result<Json5Str<'a>, Json5Error> {
        let Some(quote @ (b'"' | b'\'')) = self.peek() else {
            return Err(self.err("a quoted string"));
        };
        self.bump();
        let at = self.pos();
        let body = self.rest;
        let run = self.run_to(quote);
        let escaped = self.peek_at(run) != Some(quote);
        let raw = if escaped {
            self.walk_string_body(Some(quote), None)?;
            // The walk stops just past the closing quote.
            let read = body.len().saturating_sub(self.rest.len());
            body.get(..read.saturating_sub(1)).unwrap_or_default()
        } else {
            let raw = self.take(run);
            self.advance(1);
            raw
        };
        Ok(Json5Str {
            raw,
            at,
            quoted: true,
            escaped,
        })
    }

    /// How many bytes ahead the next escape, `stop` or line's end that no string holds is, or the
    /// end of the text: each is ASCII and so no part of another character.
    #[inline]
    fn run_to(&self, stop: u8) -> usize {
        run_len(self.rest.as_bytes(), |word| {
            first_of(word, b'\\')
                | first_of(word, stop)
                | first_of(word, b'\n')
                | first_of(word, b'\r')
        })
    }

    /// The one implementation of a string body with an escape in it, or with no
    /// closing quote on the line it begins in. With `quote` it scans to and past the closing quote;
    /// without it (a decode over an already-scanned body) it runs to the end
    /// of the text. Pieces go to `out` if given: each run between two escapes
    /// whole, and each escape's value.
    fn walk_string_body(
        &mut self,
        quote: Option<u8>,
        mut out: Option<&mut dyn core::fmt::Write>,
    ) -> Result<(), Json5Error> {
        let mut emit = |lex: &Self, s: &str| -> Result<(), Json5Error> {
            match out.as_deref_mut() {
                Some(w) => w.write_str(s).map_err(|_| lex.err(Json5Error::NO_ROOM)),
                None => Ok(()),
            }
        };
        let stop = quote.unwrap_or(b'\\');
        loop {
            let run = self.run_to(stop);
            if run != 0 {
                emit(self, self.rest.get(..run).unwrap_or_default())?;
                self.advance(run);
            }
            let Some(c) = self.peek() else {
                return match quote {
                    Some(_) => Err(self.err("a closing quote")),
                    None => Ok(()),
                };
            };
            if matches!(c, b'\n' | b'\r') {
                return Err(self.err("a closing quote before the line ends"));
            }
            self.advance(1);
            match c {
                b'\\' => {
                    let Some(esc) = self.rest.chars().next() else {
                        return Err(self.err("an escape after backslash"));
                    };
                    // JSON5 has no octal escape: a digit is one alone as `\0`.
                    let before_digit = self.peek_at(1).is_some_and(|next| next.is_ascii_digit());
                    if esc.is_ascii_digit() && (esc != '0' || before_digit) {
                        return Err(self.err("a known escape"));
                    }
                    let itself = self.take(esc.len_utf8());
                    let mut room = [0u8; 4];
                    let piece: &str = match esc {
                        'b' => "\u{8}",
                        'f' => "\u{c}",
                        'n' => "\n",
                        'r' => "\r",
                        't' => "\t",
                        'v' => "\u{b}",
                        '0' => "\0",
                        // A backslash before a line's end continues the line: neither is of the
                        // value.
                        '\r' => {
                            if self.peek() == Some(b'\n') {
                                self.advance(1);
                            }
                            ""
                        }
                        '\n' | '\u{2028}' | '\u{2029}' => "",
                        // Two digits name a character each: none is past the last.
                        'x' => char::from_u32(self.hex(2, "two hex digits")?)
                            .unwrap_or_default()
                            .encode_utf8(&mut room),
                        'u' => self.unicode_escape()?.encode_utf8(&mut room),
                        _ => itself,
                    };
                    emit(self, piece)?;
                }
                _ => return Ok(()),
            }
        }
    }

    /// `\uXXXX`, including a surrogate pair — a config carrying a non-BMP
    /// character in a path is unlikely but a lone unpaired surrogate must not
    /// become a silent replacement character.
    fn unicode_escape(&mut self) -> Result<char, Json5Error> {
        let hi = self.hex(4, "four hex digits")?;
        if (0xD800..0xDC00).contains(&hi) {
            if self.peek() != Some(b'\\') || self.peek_at(1) != Some(b'u') {
                return Err(self.err("a low surrogate escape"));
            }
            self.advance(2);
            let lo = self.hex(4, "four hex digits")?;
            if !(0xDC00..0xE000).contains(&lo) {
                return Err(self.err("a low surrogate escape"));
            }
            // The two ranges just checked make the masks the offsets into them,
            // and the sum at most 0x10FFFF.
            let cp = (((hi & 0x3FF) << 10) | (lo & 0x3FF)).wrapping_add(0x1_0000);
            return char::from_u32(cp).ok_or_else(|| self.err("a Unicode scalar"));
        }
        char::from_u32(hi).ok_or_else(|| self.err("a Unicode scalar"))
    }

    /// The next `count` hexadecimal digits, at most eight, or a refusal that names `lacks`.
    fn hex(&mut self, count: usize, lacks: &'static str) -> Result<u32, Json5Error> {
        let Some(digits) = self.rest.as_bytes().get(..count) else {
            return Err(self.err(lacks));
        };
        let mut v = 0u32;
        for &b in digits {
            let d = char::from(b).to_digit(16).ok_or_else(|| self.err(lacks))?;
            v = (v << 4) | d;
        }
        self.advance(count);
        Ok(v)
    }

    /// Consume a number's source text. The SHAPE is validated here (so a bare
    /// `-` or `0x` is rejected at the offset it occurs) while the VALUE is
    /// left to the consumer, which knows the target type.
    // One body for every walk that reads a value.
    #[inline(never)]
    pub fn number(&mut self) -> Result<&'a str, Json5Error> {
        match number_len(self.rest.as_bytes()) {
            Ok(len) => Ok(self.take(len)),
            Err(lacks) => Err(self.err(lacks)),
        }
    }

    /// The whole number next where it is written in decimal digits alone and a `u64` holds it, read
    /// in the pass that finds its end. Nothing is consumed of one written any other way, which
    /// [`Self::number`] reads.
    #[cfg(feature = "alloc")]
    pub(crate) fn digits(&mut self) -> Option<u64> {
        let text = self.rest.as_bytes();
        if leads_with_zero(text) {
            return None;
        }
        let mut value = 0u64;
        let mut rest = text;
        while let [digit @ b'0'..=b'9', after @ ..] = rest {
            value = value
                .checked_mul(10)?
                .checked_add(u64::from(digit.wrapping_sub(b'0')))?;
            rest = after;
        }
        if rest.len() == text.len() || matches!(rest, [b'.' | b'e' | b'E' | b'x' | b'X', ..]) {
            return None;
        }
        self.advance(text.len().saturating_sub(rest.len()));
        Some(value)
    }

    /// Skip one whole value of any shape, checking it as it goes. For a reader
    /// that walks a document for a few members and must still refuse a
    /// malformed one it does not care about. Nesting is bounded by
    /// `max_depth`, because this runs on targets with small stacks.
    pub fn skip_value(&mut self, max_depth: usize) -> Result<(), Json5Error> {
        match self.peek() {
            // An object and an array are one walk: an object's members are named, and each
            // refusal names the container it is met in.
            Some(open @ (b'{' | b'[')) => {
                let Some(inner) = max_depth.checked_sub(1) else {
                    return Err(self.err("a shallower value"));
                };
                let (close, after) = if open == b'{' {
                    (b'}', ", or } after a member")
                } else {
                    (b']', ", or ] after an element")
                };
                self.advance(1);
                loop {
                    if open == b'{' {
                        if self.next_member()?.is_none() {
                            return Ok(());
                        }
                    } else {
                        self.skip_trivia()?;
                        match self.peek() {
                            Some(b']') => {
                                self.advance(1);
                                return Ok(());
                            }
                            None => return Err(self.err("] closing an array")),
                            _ => {}
                        }
                    }
                    self.skip_value(inner)?;
                    self.skip_trivia()?;
                    match self.peek() {
                        Some(b',') => self.advance(1),
                        Some(c) if c == close => {}
                        _ => return Err(self.err(after)),
                    }
                }
            }
            Some(b'"' | b'\'') => self.string().map(|_| ()),
            Some(_) if self.at_number() => self.number().map(|_| ()),
            Some(_) => self.keyword().map(|_| ()),
            None => Err(self.err("a value")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixed-room sink, the shape an MCU decode writes into.
    struct Fixed<const N: usize> {
        buf: [u8; N],
        len: usize,
    }
    impl<const N: usize> core::fmt::Write for Fixed<N> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let end = self.len + s.len();
            if end > N {
                return Err(core::fmt::Error);
            }
            self.buf[self.len..end].copy_from_slice(s.as_bytes());
            self.len = end;
            Ok(())
        }
    }
    impl<const N: usize> Fixed<N> {
        fn new() -> Self {
            Self {
                buf: [0; N],
                len: 0,
            }
        }
        fn as_str(&self) -> &str {
            core::str::from_utf8(&self.buf[..self.len]).unwrap()
        }
    }

    #[test]
    fn a_string_decodes_into_fixed_room_or_says_it_did_not_fit() {
        let doc = r#"'tcp/1.2.3.4:7447' "x\ty""#;
        let mut lex = Lexer::new(doc);
        let s = lex.string().unwrap();
        let mut room = Fixed::<32>::new();
        s.decode_into(&mut room).unwrap();
        assert_eq!(room.as_str(), "tcp/1.2.3.4:7447");
        assert!(s.eq_str("tcp/1.2.3.4:7447"));
        assert!(!s.eq_str("tcp/1.2.3.4:744"));

        let mut tight = Fixed::<4>::new();
        let e = s.decode_into(&mut tight).unwrap_err();
        assert_eq!(e.expected, Json5Error::NO_ROOM);
        assert!(e.is_no_room());

        lex.skip_trivia().unwrap();
        let t = lex.string().unwrap();
        let mut room = Fixed::<8>::new();
        t.decode_into(&mut room).unwrap();
        assert_eq!(room.as_str(), "x\ty");
        assert!(lex.at_end());
    }

    /// The text between two places of a cursor is what was read from one to the other, as it lies
    /// in the input, and none where the first is the further. Turned red by a reading that starts at
    /// the input's start whatever the first place, or ends past the second.
    #[test]
    fn since_is_the_text_read_from_an_earlier_place() {
        let text = "[1, {b: 'c'}] ";
        let start = Lexer::new(text);
        let mut inner = start.clone();
        inner.bump();
        let mut lex = start.clone();
        lex.skip_value(4).unwrap();
        assert_eq!(lex.since(&start), "[1, {b: 'c'}]");
        assert_eq!(lex.since(&inner), "1, {b: 'c'}]");
        assert_eq!(lex.since(&lex.clone()), "");
        assert_eq!(start.since(&lex), "", "a place further than this one");
    }

    /// One byte is consumed where it is a character of its own, whatever follows it, and none
    /// where it begins a longer one or nothing is left. Turned red by a character of several bytes
    /// taken for the byte it begins with.
    #[test]
    fn a_byte_is_consumed_where_it_is_a_character_of_its_own() {
        for (doc, past) in [("{}", 1), ("}\u{e9}", 1), ("\u{e9}}", 0), ("}", 1), ("", 0)] {
            let mut lex = Lexer::new(doc);
            lex.bump();
            assert_eq!(lex.pos(), past, "{doc}");
        }
        let mut lex = Lexer::new("\u{e9}");
        assert!(lex.consume(b'e', "an e").is_err());
        assert_eq!(lex.consume(0xc3, "its first byte"), Ok(()));
        assert_eq!(lex.pos(), 0);
    }

    /// What lies between two tokens is passed over whole, blanks and both forms of comment, a
    /// comment's characters of several bytes among them; a comment nothing closes is refused where
    /// it opens, and a slash that opens none is left. Turned red by a comment that ends at a star or
    /// a slash alone, or by a cursor left within a character.
    #[test]
    fn trivia_is_passed_over_whole_and_an_open_comment_refused_where_it_opens() {
        for (doc, rest) in [
            (" \t\r\n1 ", "1 "),
            ("// \u{e9}\u{20ac} */\n 1", "1"),
            ("/* \u{e9} * / */1", "1"),
            ("/**//*/ */ // x\n/***/1", "1"),
            (" // to the end", ""),
            ("\u{b}\u{c}\u{a0}\u{feff}\u{2028}\u{2029}\u{3000}1", "1"),
            ("// \u{e9}\r\u{a0}// \u{20ac}\u{2029}\u{e9}", "\u{e9}"),
            ("/ 1", "/ 1"),
            ("\u{e9}", "\u{e9}"),
            ("\u{85}", "\u{85}"),
            ("", ""),
        ] {
            let mut lex = Lexer::new(doc);
            lex.skip_trivia().unwrap();
            assert_eq!(lex.pos(), doc.len() - rest.len(), "{doc}");
            assert_eq!(lex.at_end(), rest.is_empty(), "{doc}");
            let mut between = Lexer::new(doc);
            between.next_token().unwrap();
            assert_eq!(between.pos(), lex.pos(), "{doc}: between two tokens");
        }
        for (doc, offset) in [("/*", 0), (" /* \u{e9}", 1), ("1/*/", 1), ("//\n/* *", 3)] {
            let mut lex = Lexer::new(doc);
            if lex.at_number() {
                lex.bump();
            }
            let refused = lex.skip_trivia().unwrap_err();
            assert_eq!(
                (refused.offset, refused.expected),
                (offset, "*/ closing a block comment"),
                "{doc}"
            );
        }
    }

    /// A number is its sign, its digits, its fraction and its exponent, or its hexadecimal digits,
    /// up to the first byte that is none of them, and one that lacks a part is refused where it
    /// begins with nothing read. Turned red by a part taken twice or left behind, or by a cursor
    /// moved by a refusal.
    #[test]
    fn a_number_is_read_to_its_last_part_or_refused_where_it_begins() {
        for (doc, number) in [
            ("0", "0"),
            ("-12,", "-12"),
            ("+7.25e-3}", "+7.25e-3"),
            ("1.5.2", "1.5"),
            (".5E+10 ", ".5E+10"),
            ("-0x1fG", "-0x1f"),
            ("0X9\u{e9}", "0X9"),
            ("10x4", "10"),
            ("Infinity,", "Infinity"),
            ("-Infinity]", "-Infinity"),
            ("+NaN ", "+NaN"),
        ] {
            let mut lex = Lexer::new(doc);
            assert_eq!(lex.number().unwrap(), number, "{doc}");
            assert_eq!(lex.pos(), number.len(), "{doc}");
        }
        for (doc, lacks) in [
            ("", "a number"),
            ("-", "a number"),
            ("+x", "a number"),
            ("\u{e9}", "a number"),
            ("0x", "hex digits after 0x"),
            ("-0xg", "hex digits after 0x"),
            ("1e", "exponent digits"),
            ("1.5e+z", "exponent digits"),
            ("Inf", "a number"),
            ("-Nan", "a number"),
            ("007", "no digit after a leading 0"),
            ("-01.5", "no digit after a leading 0"),
        ] {
            let mut lex = Lexer::new(doc);
            let refused = lex.number().unwrap_err();
            assert_eq!((refused.offset, refused.expected), (0, lacks), "{doc}");
            assert_eq!(lex.pos(), 0, "{doc}");
        }
    }

    /// A number of decimal digits alone is read in one pass to the value its text has, and one of
    /// any other form, one past a `u64` and no number are left where they are. Turned red by the
    /// digits before a fraction, an exponent or an `x` taken for the whole number.
    #[cfg(feature = "alloc")]
    #[test]
    fn digits_are_read_whole_or_not_at_all() {
        for (doc, value) in [
            ("0", 0),
            ("1,", 1),
            ("700}", 700),
            ("65535 ", 65_535),
            ("18446744073709551615]", u64::MAX),
        ] {
            let mut lex = Lexer::new(doc);
            assert_eq!(lex.digits(), Some(value), "{doc}");
            let mut twin = Lexer::new(doc);
            let text = twin.number().unwrap();
            assert_eq!(crate::json5::number_as_u64(text), Some(value), "{doc}");
            assert_eq!(lex.pos(), twin.pos(), "{doc}");
        }
        for doc in [
            "",
            "-1",
            "+1",
            ".5",
            "1.5",
            "1.",
            "1e3",
            "2E3",
            "0x1f",
            "0X1F",
            "5x",
            "007",
            "00",
            "a",
            "Infinity",
            "NaN",
            "18446744073709551616",
            "\u{e9}",
        ] {
            let mut lex = Lexer::new(doc);
            assert_eq!(lex.digits(), None, "{doc}");
            assert_eq!(lex.pos(), 0, "{doc}");
        }
    }

    #[test]
    fn skip_value_checks_what_it_skips_and_bounds_its_depth() {
        let mut lex = Lexer::new("{a: [1, 'b', {c: null}], /* x */ d: true,}");
        lex.skip_value(8).unwrap();
        assert!(lex.at_end());

        let mut bad = Lexer::new("{a: [1, 'b' {c: null}]}");
        assert_eq!(
            bad.skip_value(8).unwrap_err().expected,
            ", or ] after an element"
        );

        let mut deep = Lexer::new("[[[[1]]]]");
        assert_eq!(
            deep.skip_value(3).unwrap_err().expected,
            "a shallower value"
        );
    }

    /// An object and an array are skipped by one walk, and each refusal names the container it
    /// is met in and the offset it is met at: a member past its name, a container left open, a
    /// close of the other kind. Turned red by a walk that reads an array's elements as members,
    /// an object's members without their names, or names one container's refusal for the other.
    #[test]
    fn skip_value_names_the_container_each_refusal_is_met_in() {
        for (doc, offset, expected) in [
            ("{a: 1,", 6, "} closing an object"),
            ("[1,", 3, "] closing an array"),
            ("{a: 1]", 5, ", or } after a member"),
            ("[1}", 2, ", or ] after an element"),
            ("{a 1}", 3, ": after a member name"),
            ("[a: 1]", 1, "a value"),
            ("{1: 2}", 1, "a member name"),
        ] {
            let refused = Lexer::new(doc).skip_value(8).unwrap_err();
            assert_eq!(
                (refused.offset, refused.expected),
                (offset, expected),
                "{doc}"
            );
        }
        let mut both = Lexer::new("[{a: []}, {}, [{b: {}}]] x");
        both.skip_value(8).unwrap();
        assert_eq!(both.pos(), 24);
    }

    /// A string decodes to its text with each escape's value in its place and the text between
    /// two escapes as it lies, a character of several bytes and the other quote among it; one
    /// written with no escape is its own text, and one written with any is not. Turned red by a
    /// run that ends at a byte within a character or at the other quote, or by a string with an
    /// escape handed out undecoded.
    #[test]
    fn a_string_is_its_own_text_unless_it_holds_an_escape() {
        for (doc, plain, decoded) in [
            ("'ab\\u00e9cd\\nef'", None, "ab\u{e9}cd\nef"),
            (
                "'a\u{e9}\u{20ac}\"b'",
                Some("a\u{e9}\u{20ac}\"b"),
                "a\u{e9}\u{20ac}\"b",
            ),
            ("'a\u{e9}\\'\u{20ac}'", None, "a\u{e9}'\u{20ac}"),
            ("'ab\\\ncd'", None, "abcd"),
            ("'\\x41\\v\\q\\\u{20ac}\\0'", None, "A\u{b}q\u{20ac}\0"),
            ("''", Some(""), ""),
        ] {
            let s = Lexer::new(doc).string().unwrap();
            assert_eq!(s.plain(), plain, "{doc}");
            let mut room = Fixed::<16>::new();
            s.decode_into(&mut room).unwrap();
            assert_eq!(room.as_str(), decoded, "{doc}");
            assert!(s.eq_str(decoded), "{doc}");
            assert!(!s.eq_str("ab"), "{doc}");
        }
        assert_eq!(
            Lexer::new("name: 1").member_name().unwrap().plain(),
            Some("name")
        );
    }

    /// The text a reader matches is where the source holds it, whatever the room, for a string
    /// written with no escape, and is decoded into the room for one with an escape, which has to
    /// fit it. Turned red by a text with no escape copied or held to the room, or by one that
    /// does not fit cut short.
    #[test]
    fn a_text_to_match_takes_room_only_where_it_holds_an_escape() {
        let doc = "'longer than the room'";
        let mut room = TextRoom::<4>::new();
        let plain = Lexer::new(doc).string().unwrap();
        let text = plain.text_in(&mut room).unwrap();
        assert_eq!(text.as_ptr(), doc[1..].as_ptr());
        assert_eq!(text, "longer than the room");
        let fits = Lexer::new("'\\u0061bcd'").string().unwrap();
        assert_eq!(fits.text_in(&mut room), Some("abcd"));
        let past = Lexer::new("'\\u0061bcde'").string().unwrap();
        assert_eq!(past.text_in(&mut TextRoom::<4>::new()), None);
    }

    /// The set of the bytes a bare name holds is the ASCII letters and digits, `_` and `$`, asked for
    /// every value of a byte at every place of a word, among bytes at either end of each range.
    /// Turned red by a byte answered for its neighbour, or by a byte past ASCII taken for the one
    /// its low bits spell.
    #[test]
    fn a_bare_name_holds_the_identifier_bytes_and_no_other() {
        let is_own = |byte| matches!(byte, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'$');
        for byte in 0..=u8::MAX {
            for beside in [
                0x00, b'$', b'0', b'9', b'A', b'Z', b'a', b'z', 0x7f, 0x80, 0xff,
            ] {
                for at in 0..WORD {
                    let mut word = [beside; WORD];
                    word[at] = byte;
                    let outside = outside_bare_name(usize::from_le_bytes(word)).to_le_bytes();
                    for (held, answer) in word.into_iter().zip(outside) {
                        let expected = if is_own(held) { 0 } else { 0x80 };
                        assert_eq!(answer, expected, "{held:#04x} of {word:x?}");
                    }
                }
            }
        }
    }

    /// A run ends at the first byte that stops it, wherever that lies in a word or past the last
    /// whole one, and at the end of a text that has none, whatever follows the first. Turned red by
    /// the zeros past a short text read as part of it, or by a later stop taken for the first.
    #[test]
    fn a_run_ends_at_the_first_byte_that_stops_it() {
        let stops = |word| first_of(word, b'\\') | first_of(word, b'"');
        for other in [b'a', 0x00, 0x01, b'!', b'#', 0x5d, 0x80, 0xa2, 0xff] {
            for len in 0..=(3 * WORD) {
                let text = std::vec![other; len];
                assert_eq!(run_len(&text, stops), len, "{other:#04x} {len}");
                for at in 0..len {
                    for stop in *b"\\\"" {
                        let mut text = text.clone();
                        text[at] = stop;
                        assert_eq!(run_len(&text, stops), at, "{other:#04x} {len} {at}");
                        text[len - 1] = b'"';
                        assert_eq!(run_len(&text, stops), at, "{other:#04x} {len} {at}");
                    }
                }
            }
        }
    }

    /// A bare name is the letters, digits, `_` and `$`, and the characters past ASCII that are no
    /// white space, up to the first that is none, at the end of the text too; one of no such
    /// character or that a digit begins is refused with nothing read. Turned red by a character of
    /// another kind taken into a name, or a cursor moved by a refusal.
    #[test]
    fn a_bare_name_ends_at_the_first_byte_that_is_none_of_its_own() {
        for (doc, name) in [
            ("MAX_9$z:1", "MAX_9$z"),
            ("a-b", "a"),
            ("a\u{e9}", "a\u{e9}"),
            ("\u{e9}a\u{20ac}9:", "\u{e9}a\u{20ac}9"),
            ("\u{e9}\u{a0}a", "\u{e9}"),
            ("_", "_"),
            ("zZaA09 ", "zZaA09"),
        ] {
            let mut lex = Lexer::new(doc);
            let read = lex.member_name().unwrap();
            assert_eq!(read.plain(), Some(name), "{doc}");
            assert!(read.is_identifier(), "{doc}");
            assert_eq!(lex.pos(), name.len(), "{doc}");
        }
        for doc in ["", "9a", "9\u{e9}", ":a", "\u{a0}a", "-"] {
            let mut lex = Lexer::new(doc);
            let refused = lex.member_name().unwrap_err();
            assert_eq!((refused.offset, refused.expected), (0, "a member name"));
            assert_eq!(lex.pos(), 0, "{doc}");
        }
    }

    /// A bare name written with an escape is the text it decodes to, matched and decoded as a
    /// string's is, and one whose escape is none a name takes is refused at it. Turned red by an
    /// escaped name handed out as its own text, or by a string's other escapes taken into one.
    #[test]
    fn an_escaped_bare_name_is_the_text_it_decodes_to() {
        let mut lex = Lexer::new("m\\u006fd\\u0065\u{e9}:1");
        let name = lex.member_name().unwrap();
        assert_eq!((name.plain(), name.is_identifier()), (None, true));
        assert!(name.eq_str("mode\u{e9}"));
        assert!(!name.eq_str("mode"));
        assert_eq!(name.text_in(&mut TextRoom::<8>::new()), Some("mode\u{e9}"));
        assert_eq!(lex.ahead(), ":1");
        for (doc, offset, expected) in [
            ("a\\x62", 2, "\\u in a bare name"),
            ("a\\", 2, "\\u in a bare name"),
            ("\u{e9}\\u00", 4, "four hex digits"),
        ] {
            let refused = Lexer::new(doc).member_name().unwrap_err();
            assert_eq!(
                (refused.offset, refused.expected),
                (offset, expected),
                "{doc}"
            );
        }
    }

    /// A member's name is read with the `:` after it, the lexer left where its value begins, and an
    /// object's `}` is read as no member; a name with no `:`, a value where a name is due and an
    /// object left open are each refused by name where they are met. Turned red by a walk that
    /// leaves the `:` or a blank for the value's reader, or takes the end of the text for an
    /// object's.
    #[test]
    fn a_member_is_read_to_where_its_value_begins() {
        for (doc, name, rest) in [
            ("a:1", Some("a"), "1"),
            (" /**/ 'b c' : // x\n [", Some("b c"), "["),
            ("$_:}", Some("$_"), "}"),
            ("} 2", None, " 2"),
            (" \n}", None, ""),
        ] {
            let mut lex = Lexer::new(doc);
            let read = lex.next_member().unwrap();
            assert_eq!(read.as_ref().and_then(Json5Str::plain), name, "{doc}");
            assert_eq!(lex.pos(), doc.len() - rest.len(), "{doc}");
        }
        for (doc, offset, expected) in [
            ("", 0, "} closing an object"),
            (" // }", 5, "} closing an object"),
            ("a 1", 2, ": after a member name"),
            ("a", 1, ": after a member name"),
            (" 1: 2", 1, "a member name"),
            ("'a: 1}", 6, "a closing quote"),
            ("a: /* 1", 3, "*/ closing a block comment"),
        ] {
            let refused = Lexer::new(doc).next_member().unwrap_err();
            assert_eq!(
                (refused.offset, refused.expected),
                (offset, expected),
                "{doc}"
            );
        }
    }

    /// A string is refused at the escape it does not know, wherever the text before it ends, at
    /// the end of the text where nothing closes it, and where no quote opens it. Turned red by a
    /// run that steps past an escape or the closing quote, or by a walk that takes the byte it
    /// starts at for a quote.
    #[test]
    fn a_string_is_refused_at_the_escape_or_the_end_it_stops_at() {
        for (doc, offset, expected) in [
            ("'a\u{e9}\\1'", 5, "a known escape"),
            ("'\\00'", 2, "a known escape"),
            ("'a\\u12'", 4, "four hex digits"),
            ("'a\\x1'", 4, "two hex digits"),
            ("'a\\", 3, "an escape after backslash"),
            ("'ab", 3, "a closing quote"),
            ("'ab\"", 4, "a closing quote"),
            ("'ab\nc'", 3, "a closing quote before the line ends"),
            (
                "\"\\n\u{e9}\r\n\"",
                5,
                "a closing quote before the line ends",
            ),
            ("1ab1", 0, "a quoted string"),
            ("\u{e9}ab\u{e9}", 0, "a quoted string"),
        ] {
            let refused = Lexer::new(doc).string().unwrap_err();
            assert_eq!(
                (refused.offset, refused.expected),
                (offset, expected),
                "{doc}"
            );
        }
    }
}
