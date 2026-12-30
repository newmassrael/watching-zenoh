// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `.proto` tokenizer behind [`crate::proto_schema`].
//!
//! Public so the readers built on the schema in the capture crate can name its
//! positions; a caller that reads a schema reads it through `proto_schema`, and
//! the file boundary is an authoring convenience.
//!
//! ## What it reads
//!
//! protobuf's own lexical grammar (`google/protobuf/io/tokenizer.h` in the
//! upstream `protobuf` sources, and the "Lexical elements" section of the
//! language specification): identifiers, decimal / octal / hexadecimal
//! integers, floating-point literals, single- and double-quoted strings with
//! the C-style escapes, `//` and `/* */` comments, and single-character
//! symbols. A leading UTF-8 byte-order mark is skipped, which `protoc` also
//! accepts.
//!
//! ## Lazily, and why that is not a style choice
//!
//! The tokenizer hands out ONE token per call. A caller that lexed the whole
//! file first would report a lexical error at line 90 ahead of a syntax error
//! at line 3, which blames a line `protoc` does not blame. Errors therefore
//! surface at the position in the stream where the parser first needs the
//! token, which is the order `protoc` reports them in.
//!
//! ## Positions
//!
//! Lines and columns are 1-based. A column counts BYTES from the start of the
//! line, so a tab is one column and a multi-byte UTF-8 character is several;
//! `protoc` expands a tab to the next multiple of eight, which is a display
//! decision this reader does not reproduce.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

#[cfg(feature = "docs")]
use wz_session_core::bounded::push_heap_text;
use wz_session_core::bounded::{heap_box, push_heap_bytes, CapacityFull};
use wz_session_core::text_out::{hexadecimal, try_text_of, Piece, PieceOut, Pieces};

pub use crate::proto_types::Pos;

/// A lexical or syntactic refusal, with the place it is blamed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    pub pos: Pos,
    pub reason: String,
}

/// A refusal on its way out of the parser, one word wide: every read of a token may refuse, so
/// what each caller hands on is the word and not the refusal. It has none where the heap had no room
/// for what the text says or for why it is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(Option<Box<SyntaxError>>);

impl Refused {
    /// What is wrong with the text; nothing where the refusal is the heap's.
    pub fn told(self) -> Option<SyntaxError> {
        self.0.map(|why| *why)
    }
}

impl<T> From<CapacityFull<T>> for Refused {
    fn from(_: CapacityFull<T>) -> Self {
        Self(None)
    }
}

/// The refusal at `pos` for the sentence `text` makes with `stated`.
#[cold]
#[inline(never)]
pub(crate) fn refused_at(pos: Pos, text: &str, stated: &[Piece<'_>]) -> Refused {
    match try_text_of(text, stated) {
        Ok(reason) => Refused(heap_box(|| SyntaxError { pos, reason }).ok()),
        Err(full) => full.into(),
    }
}

/// The refusal at a place of the text for the sentence the pieces after it make.
macro_rules! refused {
    ($pos:expr, $($pieces:tt)+) => {
        ::wz_session_core::pieces_call!(
            $crate::proto_lex::refused_at,
            ($pos),
            [] [] $($pieces)+
        )
    };
}
pub(crate) use refused;

/// One ASCII punctuation character, the only kind of symbol a `.proto` file has. Only the
/// tokenizer makes one, of a byte it checked, and the grammar names the ones it reads by the
/// constants below, so a symbol is always one byte of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Punct(u8);

impl Punct {
    /// `.`
    pub const DOT: Self = Self(b'.');
    /// `;`
    pub const SEMICOLON: Self = Self(b';');
    /// `=`
    pub const EQUALS: Self = Self(b'=');
    /// `,`
    pub const COMMA: Self = Self(b',');
    /// `-`
    pub const MINUS: Self = Self(b'-');
    /// `{`
    pub const OPEN_BRACE: Self = Self(b'{');
    /// `}`
    pub const CLOSE_BRACE: Self = Self(b'}');
    /// `(`
    pub const OPEN_PAREN: Self = Self(b'(');
    /// `)`
    pub const CLOSE_PAREN: Self = Self(b')');
    /// `[`
    pub const OPEN_BRACKET: Self = Self(b'[');
    /// `]`
    pub const CLOSE_BRACKET: Self = Self(b']');
    /// `<`
    pub const LESS: Self = Self(b'<');
    /// `>`
    pub const GREATER: Self = Self(b'>');

    /// The symbol `b` is, when it is ASCII punctuation.
    fn of_byte(b: u8) -> Option<Self> {
        b.is_ascii_punctuation().then_some(Self(b))
    }
}

wz_session_core::nested_pieces!(Punct);

impl Pieces for Punct {
    fn put_to(&self, out: &mut dyn PieceOut) {
        // An ASCII byte is the UTF-8 text of its character.
        out.put(core::str::from_utf8(core::slice::from_ref(&self.0)).unwrap_or_default());
    }
}

/// The text of `src` from byte `from` to byte `to`, or the refusal at `pos` when the two do not
/// bound whole characters of it. The tokenizer stops only on ASCII bytes, so they do; a slice
/// that panicked instead would link a panic's report into every image that reads a schema.
#[inline(never)]
pub(crate) fn span(src: &str, from: usize, to: usize, pos: Pos) -> Result<&str, Refused> {
    src.get(from..to).ok_or_else(|| {
        refused!(
            pos,
            "bytes ",
            from,
            " to ",
            to,
            " do not bound whole characters of the file"
        )
    })
}

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tok<'a> {
    /// `[A-Za-z_][A-Za-z0-9_]*`.
    Ident(&'a str),
    /// A decimal, octal or hexadecimal integer that fits `u64`.
    Int(u64),
    /// A floating-point literal. The value is never needed: a float appears
    /// only in option values and default values, which are skipped.
    Float,
    /// A string literal, escapes decoded, as raw bytes: where they lie among the
    /// bytes of the strings read ([`Lexer::strings`]). Whether they are text is the
    /// parser's question, asked only where a string is USED.
    Str { from: usize, to: usize },
    /// One punctuation character.
    Sym(Punct),
    /// The end of the file.
    Eof,
}

/// The comments found in the gap in front of a token, by `protoc`'s own rules.
///
/// `protoc` does not keep every comment: it decides, at the gap between two
/// tokens, which comment trails the token before and which leads the token
/// after, and drops the rest as detached. The rule (`NextWithComments` in
/// `google/protobuf/io/tokenizer.cc`):
///
/// * a comment that starts on the same line as the token before trails it, a
///   `//` comment alone (the comments on the lines below do not join it), a
///   `/* */` comment only when nothing else follows it on its line (otherwise it
///   belongs to nobody);
/// * a run of `//` comments on the lines after, with no blank line between them
///   and the token before, trails that token too when a blank line follows the
///   run, and leads the next token when none does;
/// * a blank line detaches whatever precedes it from both;
/// * a comment before a closing `}`, `]` or `)` or before the end of the file
///   leads nothing.
///
/// The text of a comment is what `protoc` stores in `SourceCodeInfo`: after the
/// `//` or the `/*`, up to and including the newline of a line comment, with a
/// block comment's continuation lines stripped of their leading white space and
/// one `*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gap {
    /// The comment trailing the token BEFORE this gap.
    pub trailing: Option<String>,
    /// The comment leading the token that owns this record.
    pub leading: Option<String>,
}

/// A token and where it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token<'a> {
    pub tok: Tok<'a>,
    pub pos: Pos,
    /// Byte offsets of the token in the source text, `start..end`.
    pub start: usize,
    pub end: usize,
}

/// The tokenizer over one file's text.
pub struct Lexer<'a> {
    src: &'a str,
    at: usize,
    line: u32,
    col: u32,
    /// The bytes of every string literal read, one after another, so that a token is
    /// copied and strings that stand side by side are one run of them.
    pub strings: Vec<u8>,
    /// Whether a token has been handed out: the first gap of a file has no token
    /// before it for a comment to trail.
    #[cfg(feature = "docs")]
    started: bool,
    /// The comments in the gap in front of the token read last.
    #[cfg(feature = "docs")]
    pub gap: Gap,
}

/// What a comment's text is kept in, in a build that keeps comments.
#[cfg(feature = "docs")]
type Kept = String;
/// Nothing is kept of a comment without `docs`: only a reader that shows comments reads them.
#[cfg(not(feature = "docs"))]
#[derive(Default)]
struct Kept {}

/// What a `/` at the cursor starts.
enum CommentStart {
    Line,
    /// A block comment, with the place it began.
    Block(Pos),
}

/// `protoc`'s `CommentCollector`: the comment being read, and where it goes.
#[cfg(feature = "docs")]
struct Collector {
    buffer: String,
    has_comment: bool,
    is_line: bool,
    can_attach_to_prev: bool,
    trailing: Option<String>,
}

#[cfg(feature = "docs")]
impl Collector {
    fn new(can_attach_to_prev: bool) -> Self {
        Self {
            buffer: String::new(),
            has_comment: false,
            is_line: false,
            can_attach_to_prev,
            trailing: None,
        }
    }

    /// Line comments on consecutive lines are one comment; a block comment
    /// before them is another.
    fn line_buffer(&mut self) -> &mut String {
        if self.has_comment && !self.is_line {
            self.flush();
        }
        self.has_comment = true;
        self.is_line = true;
        &mut self.buffer
    }

    fn block_buffer(&mut self) -> &mut String {
        self.flush();
        self.has_comment = true;
        self.is_line = false;
        &mut self.buffer
    }

    fn clear(&mut self) {
        self.buffer.clear();
        self.has_comment = false;
    }

    /// End the comment being read: it trails the token before when it still may,
    /// and is detached (dropped) otherwise.
    fn flush(&mut self) {
        if self.has_comment {
            if self.can_attach_to_prev {
                self.trailing = Some(core::mem::take(&mut self.buffer));
                self.can_attach_to_prev = false;
            }
            self.clear();
        }
    }

    fn detach_from_prev(&mut self) {
        self.can_attach_to_prev = false;
    }

    /// Whatever is still being read leads the next token.
    fn finish(self) -> Gap {
        Gap {
            trailing: self.trailing,
            leading: self.has_comment.then_some(self.buffer),
        }
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        let at = if src.as_bytes().starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        Self {
            src,
            at,
            line: 1,
            col: 1,
            strings: Vec::new(),
            #[cfg(feature = "docs")]
            started: false,
            #[cfg(feature = "docs")]
            gap: Gap::default(),
        }
    }

    fn pos(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
        }
    }

    fn byte(&self, ahead: usize) -> Option<u8> {
        self.src.as_bytes().get(self.at + ahead).copied()
    }

    /// Advance one byte, keeping the line and column in step.
    #[inline(never)]
    fn bump(&mut self) {
        if let Some(b) = self.byte(0) {
            self.at += 1;
            if b == b'\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
        }
    }

    /// Advance past every byte `of` takes.
    #[inline(never)]
    fn skip(&mut self, of: fn(u8) -> bool) {
        while self.byte(0).is_some_and(of) {
            self.bump();
        }
    }

    /// Keep the text from byte `from` to byte `to` as a comment's.
    #[cfg(feature = "docs")]
    fn keep(&self, from: usize, to: usize, out: &mut Kept) -> Result<(), Refused> {
        push_heap_text(out, span(self.src, from, to, self.pos())?)?;
        Ok(())
    }

    #[cfg(not(feature = "docs"))]
    fn keep(&self, _from: usize, _to: usize, _out: &mut Kept) -> Result<(), Refused> {
        Ok(())
    }

    /// Skip whitespace and comments. An unterminated block comment is the only
    /// way this fails.
    fn skip_trivia(&mut self) -> Result<(), Refused> {
        loop {
            self.skip(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c));
            let mut kept = Kept::default();
            match self.comment_start() {
                Some(CommentStart::Line) => self.line_comment(&mut kept)?,
                Some(CommentStart::Block(started)) => self.block_comment(&mut kept, started)?,
                None => return Ok(()),
            }
        }
    }

    /// Skip the blanks that are not a line break, as `protoc` counts them.
    fn blanks(&mut self) {
        self.skip(|b| matches!(b, b' ' | b'\t' | b'\r' | 0x0b | 0x0c));
    }

    /// Consume `//` or `/*` when the cursor is on one. A `/` that is neither is a
    /// symbol, and is left for the token that follows.
    fn comment_start(&mut self) -> Option<CommentStart> {
        if self.byte(0) != Some(b'/') {
            return None;
        }
        let started = self.pos();
        match self.byte(1) {
            Some(b'/') => {
                self.bump();
                self.bump();
                Some(CommentStart::Line)
            }
            Some(b'*') => {
                self.bump();
                self.bump();
                Some(CommentStart::Block(started))
            }
            _ => None,
        }
    }

    /// The rest of a `//` comment: the text after the slashes up to and including
    /// the line break, which is what `protoc` keeps.
    fn line_comment(&mut self, out: &mut Kept) -> Result<(), Refused> {
        let from = self.at;
        self.skip(|b| b != b'\n');
        self.bump();
        self.keep(from, self.at, out)
    }

    /// The rest of a `/* */` comment, as `protoc` reads it: each line's leading
    /// white space and one `*` are not part of the text, and neither is the
    /// closing `*/`. An unterminated comment is the only way this fails.
    fn block_comment(&mut self, out: &mut Kept, started: Pos) -> Result<(), Refused> {
        let mut from = self.at;
        loop {
            self.skip(|b| !matches!(b, b'*' | b'\n'));
            let Some(stopped) = self.byte(0) else {
                // Blamed where the file ends, as `protoc` does, with the
                // place the comment began in the text because that is the
                // line a person must fix.
                return Err(refused!(
                    self.pos(),
                    "end of file inside a block comment that began at line ",
                    started.line,
                    ", column ",
                    started.col
                ));
            };
            self.bump();
            if stopped == b'\n' {
                self.keep(from, self.at, out)?;
                self.blanks();
                if self.byte(0) == Some(b'*') {
                    self.bump();
                    if self.byte(0) == Some(b'/') {
                        self.bump();
                        return Ok(());
                    }
                }
                from = self.at;
            } else if self.byte(0) == Some(b'/') {
                self.bump();
                return self.keep(from, self.at - 2, out);
            }
        }
    }

    /// The gap in front of the next token: the comment that trails the token
    /// before it and the one that leads this one, by the rule [`Gap`] states.
    ///
    /// Leaves the cursor on the next token, so every caller that wants only the
    /// token goes on to read it.
    #[cfg(feature = "docs")]
    fn read_gap(&mut self) -> Result<Gap, Refused> {
        let mut c = Collector::new(self.started);
        if self.started {
            // A comment on the line of the token before is that token's.
            self.blanks();
            match self.comment_start() {
                Some(CommentStart::Line) => {
                    self.line_comment(c.line_buffer())?;
                    // The lines below do not join a trailing comment.
                    c.flush();
                }
                Some(CommentStart::Block(started)) => {
                    self.block_comment(c.block_buffer(), started)?;
                    self.blanks();
                    if self.byte(0) != Some(b'\n') {
                        // The next token is on this line, so the comment belongs
                        // to neither side.
                        self.skip_trivia()?;
                        return Ok(Gap::default());
                    }
                    self.bump();
                    c.flush();
                }
                None => {
                    if self.byte(0) == Some(b'\n') {
                        self.bump();
                    } else {
                        // The next token is on the same line: no comments.
                        self.skip_trivia()?;
                        return Ok(Gap::default());
                    }
                }
            }
        }
        // Now on a line after the token before, or at the start of the file.
        loop {
            self.blanks();
            match self.comment_start() {
                Some(CommentStart::Line) => self.line_comment(c.line_buffer())?,
                Some(CommentStart::Block(started)) => {
                    self.block_comment(c.block_buffer(), started)?;
                    // The rest of the line is not a blank line.
                    self.blanks();
                    if self.byte(0) == Some(b'\n') {
                        self.bump();
                    }
                }
                None => {
                    if self.byte(0) == Some(b'\n') {
                        // A blank line ends the comment and cuts it off from the
                        // token before.
                        self.bump();
                        c.flush();
                        c.detach_from_prev();
                    } else {
                        // A closing bracket or the end of the file ends a scope:
                        // a comment in front of it leads nothing.
                        if matches!(self.byte(0), None | Some(b'}' | b']' | b')')) {
                            c.flush();
                        }
                        return Ok(c.finish());
                    }
                }
            }
        }
    }

    /// The next token. Calling it again after `Tok::Eof` returns `Tok::Eof`.
    ///
    /// The comments in front of it are in `gap` when the build keeps them; otherwise they are
    /// skipped, and the cursor, the line count and the refusal of an unterminated block comment
    /// are the ones the kept gap gives.
    pub fn next_token(&mut self) -> Result<Token<'a>, Refused> {
        #[cfg(feature = "docs")]
        {
            self.gap = self.read_gap()?;
            self.started = true;
        }
        #[cfg(not(feature = "docs"))]
        self.skip_trivia()?;
        let pos = self.pos();
        let start = self.at;
        let tok = self.token(pos)?;
        Ok(Token {
            tok,
            pos,
            start,
            end: self.at,
        })
    }

    /// The token under the cursor, which is past any trivia.
    fn token(&mut self, pos: Pos) -> Result<Tok<'a>, Refused> {
        let Some(b) = self.byte(0) else {
            return Ok(Tok::Eof);
        };
        if is_ident_start(b) {
            let start = self.at;
            self.skip(is_ident_continue);
            return Ok(Tok::Ident(span(self.src, start, self.at, pos)?));
        }
        if b.is_ascii_digit() || (b == b'.' && self.byte(1).is_some_and(|n| n.is_ascii_digit())) {
            return self.number(pos);
        }
        if b == b'"' || b == b'\'' {
            return self.string(b);
        }
        if let Some(symbol) = Punct::of_byte(b) {
            self.bump();
            return Ok(Tok::Sym(symbol));
        }
        // Anything else is a control byte or the first byte of a non-ASCII
        // character outside a string or comment. The character is named by its
        // code point when it is one, because "invalid character" alone sends a
        // reader hunting for a byte they cannot see.
        Err(
            match span(self.src, self.at, self.src.len(), pos)?.chars().next() {
                Some(c) if !c.is_ascii() => refused!(
                    pos,
                    "the character U+",
                    UpperHex {
                        value: u32::from(c),
                        width: 4
                    },
                    " is not allowed outside a string or a comment"
                ),
                _ => refused!(
                    pos,
                    "the control byte 0x",
                    UpperHex {
                        value: u32::from(b),
                        width: 2
                    },
                    " is not allowed in a .proto file"
                ),
            },
        )
    }

    fn number(&mut self, start: Pos) -> Result<Tok<'a>, Refused> {
        let mut digits = self.at;
        let mut radix = 10;
        let mut float = false;
        if self.byte(0) == Some(b'0') && matches!(self.byte(1), Some(b'x' | b'X')) {
            self.bump();
            self.bump();
            digits = self.at;
            radix = 16;
            self.skip(|d| d.is_ascii_hexdigit());
            if digits == self.at {
                return Err(refused!(
                    self.pos(),
                    "\"0x\" must be followed by hexadecimal digits"
                ));
            }
        } else {
            self.skip(|d| d.is_ascii_digit());
            // A fraction, an exponent or an `f` suffix makes it a float. The
            // dot is only a fraction when it is part of this number: `.pkg` is
            // handled before this function is reached.
            if self.byte(0) == Some(b'.') {
                float = true;
                self.bump();
                self.skip(|d| d.is_ascii_digit());
            }
            if matches!(self.byte(0), Some(b'e' | b'E')) {
                float = true;
                self.bump();
                if matches!(self.byte(0), Some(b'+' | b'-')) {
                    self.bump();
                }
                let exponent = self.at;
                self.skip(|d| d.is_ascii_digit());
                if exponent == self.at {
                    return Err(refused!(self.pos(), "an exponent needs at least one digit"));
                }
            }
            if float && matches!(self.byte(0), Some(b'f' | b'F')) {
                self.bump();
            }
        }
        let tok = if float {
            Tok::Float
        } else {
            let digits = span(self.src, digits, self.at, start)?.as_bytes();
            if radix == 10 && digits.len() > 1 && digits.first() == Some(&b'0') {
                radix = 8;
                if digits.iter().any(|&d| d > b'7') {
                    return Err(refused!(
                        start,
                        "a number starting with a zero must be octal"
                    ));
                }
            }
            let value = digits.iter().try_fold(0u64, |value, &d| {
                value.checked_mul(radix)?.checked_add(hex_value(d).into())
            });
            Tok::Int(value.ok_or_else(|| refused!(start, "integer out of range"))?)
        };
        if self.byte(0).is_some_and(is_ident_start) {
            return Err(refused!(
                self.pos(),
                "a number must be followed by a space or a symbol, not by an identifier"
            ));
        }
        Ok(tok)
    }

    /// A quoted string, escapes decoded. The opening quote is under the cursor.
    fn string(&mut self, quote: u8) -> Result<Tok<'a>, Refused> {
        self.bump();
        let from = self.strings.len();
        loop {
            let here = self.pos();
            let Some(b) = self.byte(0) else {
                return Err(refused!(here, "end of file inside a string literal"));
            };
            if b == b'\n' {
                return Err(refused!(
                    here,
                    "a string literal cannot cross a line boundary"
                ));
            }
            self.bump();
            if b == quote {
                return Ok(Tok::Str {
                    from,
                    to: self.strings.len(),
                });
            }
            if b != b'\\' {
                push_heap_bytes(&mut self.strings, &[b])?;
                continue;
            }
            let Some(escape) = self.byte(0) else {
                return Err(refused!(self.pos(), "end of file inside a string literal"));
            };
            // The backslash's position is where a bad escape is blamed.
            let Some((bytes, len)) = self.escape(escape) else {
                return Err(refused!(
                    here,
                    "invalid escape sequence in a string literal"
                ));
            };
            push_heap_bytes(&mut self.strings, bytes.get(..len).unwrap_or(&bytes))?;
        }
    }

    /// One escape sequence, whose first byte after the backslash is `c`, under the cursor:
    /// the bytes it stands for and how many they are, or nothing when it is none.
    fn escape(&mut self, c: u8) -> Option<([u8; 4], usize)> {
        let byte = match c {
            b'a' => 0x07,
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 0x0b,
            b'\\' | b'?' | b'\'' | b'"' => c,
            b'0'..=b'7' => {
                let value = self.digits(8, 3).0;
                return Some(([value as u8, 0, 0, 0], 1));
            }
            b'x' | b'X' => {
                self.bump();
                let (value, read) = self.digits(16, 2);
                return (read > 0).then_some(([value as u8, 0, 0, 0], 1));
            }
            b'u' | b'U' => {
                self.bump();
                let mut code = self.whole(if c == b'u' { 4 } else { 8 })?;
                if c == b'u' && (0xD800..0xDC00).contains(&code) {
                    // A high surrogate is only meaningful with the low half
                    // that follows it as another `\u` escape.
                    if self.byte(0) != Some(b'\\') || self.byte(1) != Some(b'u') {
                        return None;
                    }
                    self.bump();
                    self.bump();
                    let low = self.whole(4)?;
                    if !(0xDC00..0xE000).contains(&low) {
                        return None;
                    }
                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                }
                let c = char::from_u32(code)?;
                let mut bytes = [0; 4];
                let len = c.encode_utf8(&mut bytes).len();
                return Some((bytes, len));
            }
            _ => return None,
        };
        self.bump();
        Some(([byte, 0, 0, 0], 1))
    }

    /// Up to `most` digits of base `radix`, 8 or 16: their value, and how many there were.
    fn digits(&mut self, radix: u32, most: usize) -> (u32, usize) {
        let mut value = 0;
        let mut read = 0;
        while let Some(digit) = self
            .byte(0)
            .filter(|d| read < most && d.is_ascii_hexdigit())
            .map(hex_value)
            .filter(|&d| d < radix)
        {
            value = value * radix + digit;
            self.bump();
            read += 1;
        }
        (value, read)
    }

    /// The value of exactly `count` hexadecimal digits.
    fn whole(&mut self, count: usize) -> Option<u32> {
        let (value, read) = self.digits(16, count);
        (read == count).then_some(value)
    }
}

fn hex_value(d: u8) -> u32 {
    match d {
        b'0'..=b'9' => u32::from(d - b'0'),
        b'a'..=b'f' => u32::from(d - b'a') + 10,
        _ => u32::from(d - b'A') + 10,
    }
}

/// A number as `{value:0width$X}` prints it: its uppercase hexadecimal digits, zeros in front up
/// to `width`, the way a refusal names a code point and a byte.
struct UpperHex {
    value: u32,
    width: usize,
}

wz_session_core::nested_pieces!(UpperHex);

impl Pieces for UpperHex {
    fn put_to(&self, out: &mut dyn PieceOut) {
        // `hexadecimal` leaves the bytes before its digits as they were: zeros.
        let mut nibbles = [b'0'; 32];
        let digits = hexadecimal(u128::from(self.value), &mut nibbles).len();
        let start = nibbles.len().saturating_sub(digits.max(self.width));
        if let Some(text) = nibbles.get_mut(start..) {
            text.make_ascii_uppercase();
            out.put(core::str::from_utf8(text).unwrap_or_default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use wz_session_core::sentence;

    fn all(src: &str) -> Result<Vec<Tok<'_>>, Refused> {
        let mut lex = Lexer::new(src);
        let mut out = Vec::new();
        loop {
            let t = lex.next_token()?;
            if t.tok == Tok::Eof {
                return Ok(out);
            }
            out.push(t.tok);
        }
    }

    fn err(src: &str) -> SyntaxError {
        let refused = all(src).expect_err("the text must not lex");
        refused.told().expect("the heap has room")
    }

    /// The bytes of the one string `src` is.
    fn string(src: &str) -> Vec<u8> {
        let mut lex = Lexer::new(src);
        let Tok::Str { from, to } = lex.next_token().expect("lexes").tok else {
            panic!("{src} is a string");
        };
        assert_eq!(lex.next_token().expect("lexes").tok, Tok::Eof);
        lex.strings[from..to].to_vec()
    }

    #[test]
    fn identifiers_numbers_strings_and_symbols_are_told_apart() {
        let toks = all("message M { int32 a = 0x1F; string s = 'x\\n'; float f = 1.5e3; }")
            .expect("lexes");
        assert!(toks.contains(&Tok::Ident("message")));
        assert!(toks.contains(&Tok::Int(0x1F)));
        assert!(toks.contains(&Tok::Str { from: 0, to: 2 }));
        assert_eq!(string("'x\\n'"), b"x\n");
        assert!(toks.contains(&Tok::Float));
        assert!(toks.contains(&Tok::Sym(Punct::OPEN_BRACE)));
    }

    #[test]
    fn octal_and_decimal_are_read_by_their_base() {
        assert_eq!(
            all("017 17 0").expect("lexes"),
            [Tok::Int(15), Tok::Int(17), Tok::Int(0)]
        );
    }

    #[test]
    fn a_dot_before_a_digit_is_a_float_and_before_a_letter_is_a_symbol() {
        assert_eq!(all(".5").expect("lexes"), [Tok::Float]);
        assert_eq!(
            all(".pkg").expect("lexes"),
            [Tok::Sym(Punct::DOT), Tok::Ident("pkg")]
        );
    }

    #[test]
    fn comments_and_whitespace_are_skipped_and_lines_are_counted() {
        let mut lex = Lexer::new("// one\n/* two\nthree */ x");
        let t = lex.next_token().expect("lexes");
        assert_eq!(t.tok, Tok::Ident("x"));
        assert_eq!(t.pos, Pos { line: 3, col: 10 });
    }

    #[test]
    fn a_byte_order_mark_is_skipped_and_does_not_move_the_column() {
        let mut lex = Lexer::new("\u{feff}syntax");
        let t = lex.next_token().expect("lexes");
        assert_eq!(t.tok, Tok::Ident("syntax"));
        assert_eq!(t.pos, Pos { line: 1, col: 1 });
    }

    #[test]
    fn every_string_escape_decodes() {
        let read = string(r#""\a\b\f\n\r\t\v\\\?\'\"\101\x41\u00e9\U0001F600""#);
        let want: Vec<u8> = [
            0x07, 0x08, 0x0c, b'\n', b'\r', b'\t', 0x0b, b'\\', b'?', b'\'', b'"', b'A', b'A',
        ]
        .into_iter()
        .chain("\u{e9}\u{1F600}".bytes())
        .collect();
        assert_eq!(read, want);
    }

    #[test]
    fn a_surrogate_pair_escape_is_one_character() {
        assert_eq!(string(r#""\ud83d\ude00""#), "\u{1F600}".as_bytes());
        // The high half of the pair with another escape after it, or with a half that is not the
        // low one.
        for text in [r#""\ud83d\n""#, r#""\ud83d\u0041""#, r#""\u12""#] {
            assert!(err(text).reason.contains("invalid escape"), "{text}");
        }
        assert!(err(r#""\ud83d""#).reason.contains("invalid escape"));
    }

    #[test]
    fn lexical_errors_name_the_place_that_is_wrong() {
        let e = err("a\n  \"x\\qy\"");
        assert_eq!(e.pos, Pos { line: 2, col: 5 });
        assert!(e.reason.contains("invalid escape"));

        let e = err("\n\"abc\n\"");
        assert_eq!(e.pos, Pos { line: 2, col: 5 });
        assert!(e.reason.contains("cross a line"));

        let e = err("x \"abc");
        assert!(e.reason.contains("end of file inside a string"));

        let e = err("0x");
        assert!(e.reason.contains("hexadecimal"));

        let e = err("1abc");
        assert_eq!(e.pos, Pos { line: 1, col: 2 });
        assert!(e.reason.contains("followed by"));

        let e = err("09");
        assert!(e.reason.contains("octal"));

        let e = err("99999999999999999999");
        assert!(e.reason.contains("out of range"));

        let e = err("1e+");
        assert!(e.reason.contains("exponent"));

        let e = err("\u{e9}");
        assert!(e.reason.contains("U+00E9"));
    }

    #[test]
    fn an_unterminated_block_comment_is_blamed_where_the_file_ends() {
        let e = err("a\n/* never\nclosed\n");
        assert_eq!(e.pos, Pos { line: 4, col: 1 });
        assert!(e.reason.contains("began at line 2"));
    }

    /// The gap in front of token number `index` of `src` (the end of the file
    /// counts as a token): `(trailing, leading)`.
    #[cfg(feature = "docs")]
    fn gap_before(src: &str, index: usize) -> (Option<String>, Option<String>) {
        let mut lex = Lexer::new(src);
        for _ in 0..=index {
            lex.next_token().expect("lexes");
        }
        (lex.gap.trailing, lex.gap.leading)
    }

    #[cfg(feature = "docs")]
    fn s(text: &str) -> Option<String> {
        Some(String::from(text))
    }

    #[cfg(feature = "docs")]
    #[test]
    fn a_comment_on_the_line_of_the_token_before_trails_it() {
        // `//` after a token trails it, and the comment on the next lines is the
        // next token's, not a continuation of the trailing one.
        assert_eq!(
            gap_before("a // t\n// l\nb", 1),
            (s(" t\n"), s(" l\n")),
            "line comments"
        );
        assert_eq!(gap_before("a /* x */\nb", 1), (s(" x "), None), "block");
        // A block comment with a token after it on its line belongs to nobody.
        assert_eq!(gap_before("a /* x */ b", 1), (None, None));
    }

    #[cfg(feature = "docs")]
    #[test]
    fn a_blank_line_detaches_and_a_run_before_one_trails() {
        // No blank line before the run, one after it: the run trails.
        assert_eq!(
            gap_before("a\n// run\n// two\n\nb", 1),
            (s(" run\n two\n"), None)
        );
        // A blank line before it: detached from both.
        assert_eq!(gap_before("a\n\n// d\n\nb", 1), (None, None));
        // No blank line after it either: it leads the next token.
        assert_eq!(gap_before("a\n\n// l\nb", 1), (None, s(" l\n")));
    }

    #[cfg(feature = "docs")]
    #[test]
    fn a_comment_before_a_closing_bracket_leads_nothing() {
        // The end of the file, and a `}`: neither takes a leading comment, and the
        // comment goes to the token before when it still may.
        assert_eq!(gap_before("a\n// end\n", 1), (s(" end\n"), None));
        assert_eq!(gap_before("a\n// end\n}", 1), (s(" end\n"), None));
        // Detached by a blank line first: nobody has it.
        assert_eq!(gap_before("a\n\n// end\n}", 1), (None, None));
    }

    #[cfg(feature = "docs")]
    #[test]
    fn a_block_comment_is_stripped_the_way_protoc_strips_it() {
        // `/**` starts the text with the second star; each continuation line loses
        // its indent and one star; the closing `*/` is not text.
        assert_eq!(
            gap_before("/**\n * hi\n *  there\n */\nx", 0),
            (None, s("*\n hi\n  there\n"))
        );
        assert_eq!(gap_before("/* one */\nx", 0), (None, s(" one ")));
    }

    #[cfg(feature = "docs")]
    #[test]
    fn the_first_token_has_no_token_before_it_for_a_comment_to_trail() {
        let mut lex = Lexer::new("// lead\nx");
        let t = lex.next_token().expect("x");
        assert_eq!((lex.gap.trailing, lex.gap.leading), (None, s(" lead\n")));
        assert_eq!((t.start, t.end), (8, 9));
    }

    /// Without `docs` the same tokens stand at the same places.
    #[cfg(not(feature = "docs"))]
    #[test]
    fn a_build_without_docs_moves_no_token() {
        let mut lex = Lexer::new("a // t\n// l\n\n/* b */ b");
        let a = lex.next_token().expect("a");
        let b = lex.next_token().expect("b");
        let end = lex.next_token().expect("end");
        assert_eq!(a.tok, Tok::Ident("a"));
        assert_eq!(a.pos, Pos { line: 1, col: 1 });
        assert_eq!(b.tok, Tok::Ident("b"));
        assert_eq!(b.pos, Pos { line: 4, col: 9 });
        assert_eq!(end.tok, Tok::Eof);
    }

    #[test]
    fn strings_side_by_side_are_one_run_of_bytes() {
        let mut lex = Lexer::new(r#""a\n" 'bc'"#);
        let first = lex.next_token().expect("first").tok;
        let second = lex.next_token().expect("second").tok;
        assert_eq!(first, Tok::Str { from: 0, to: 2 });
        assert_eq!(second, Tok::Str { from: 2, to: 4 });
        assert_eq!(lex.strings, b"a\nbc");
    }

    #[test]
    fn the_largest_integer_of_each_base_is_read_and_one_more_is_refused() {
        for (last, past) in [
            ("18446744073709551615", "18446744073709551616"),
            ("0xffffffffffffffff", "0x10000000000000000"),
            ("01777777777777777777777", "02000000000000000000000"),
        ] {
            assert_eq!(all(last).expect("lexes"), [Tok::Int(u64::MAX)]);
            assert_eq!(err(past).reason, "integer out of range");
        }
        assert_eq!(all("00").expect("lexes"), [Tok::Int(0)]);
    }

    #[test]
    fn a_token_keeps_its_byte_span() {
        let mut lex = Lexer::new("ab  1.5");
        let a = lex.next_token().expect("ab");
        let f = lex.next_token().expect("float");
        assert_eq!((a.start, a.end), (0, 2));
        assert_eq!((f.tok, f.start, f.end), (Tok::Float, 4, 7));
    }

    #[test]
    fn a_token_error_is_not_raised_before_the_token_before_it_is_read() {
        // The lexer is lazy: the bad string is the SECOND token, so the first
        // call must succeed. A tokenizer that lexed the file up front would
        // fail here and blame a later line than the parser's first need.
        let mut lex = Lexer::new("ok \"unterminated");
        assert_eq!(lex.next_token().expect("first").tok, Tok::Ident("ok"));
        assert!(lex.next_token().is_err());
    }
    #[test]
    fn the_refusals_of_the_text_are_worded_byte_for_byte() {
        assert_eq!(
            err("message M {}\n  /* never closed").reason,
            "end of file inside a block comment that began at line 2, column 3"
        );
        let outside = [
            ("\u{e9}", "U+00E9"),
            ("\u{20ac}", "U+20AC"),
            ("\u{1f600}", "U+1F600"),
        ];
        for (text, point) in outside {
            assert_eq!(
                err(text).reason,
                String::from("the character ")
                    + point
                    + " is not allowed outside a string or a comment"
            );
        }
        for (text, byte) in [("\u{1}", "0x01"), ("\u{1b}", "0x1B"), ("\u{7f}", "0x7F")] {
            assert_eq!(
                err(text).reason,
                String::from("the control byte ") + byte + " is not allowed in a .proto file"
            );
        }
    }
    #[test]
    fn symbols_are_one_punctuation_byte_no_panic() {
        let named = [
            (Punct::DOT, "."),
            (Punct::SEMICOLON, ";"),
            (Punct::EQUALS, "="),
            (Punct::COMMA, ","),
            (Punct::MINUS, "-"),
            (Punct::OPEN_BRACE, "{"),
            (Punct::CLOSE_BRACE, "}"),
            (Punct::OPEN_PAREN, "("),
            (Punct::CLOSE_PAREN, ")"),
            (Punct::OPEN_BRACKET, "["),
            (Punct::CLOSE_BRACKET, "]"),
            (Punct::LESS, "<"),
            (Punct::GREATER, ">"),
        ];
        for (symbol, text) in named {
            assert_eq!(Punct::of_byte(symbol.0), Some(symbol));
            assert_eq!(sentence![symbol], text);
        }
        assert_eq!(
            Punct::of_byte(b'~').map(|p| sentence![p]).as_deref(),
            Some("~")
        );
        for not_one in [b'a', b'0', b' ', 0x1b, 0x7f, 0xc3] {
            assert_eq!(Punct::of_byte(not_one), None, "{not_one:#x}");
        }
        assert_eq!(
            all("a{").expect("lexes"),
            [Tok::Ident("a"), Tok::Sym(Punct::OPEN_BRACE)]
        );
    }

    #[test]
    fn a_span_off_a_character_is_refused_no_panic() {
        let at = Pos { line: 1, col: 2 };
        assert_eq!(span("x\u{e9}y", 1, 3, at), Ok("\u{e9}"));
        assert_eq!(
            span("x\u{e9}y", 1, 2, at),
            Err(refused_at(
                at,
                "bytes 1 to 2 do not bound whole characters of the file",
                &[]
            ))
        );
        assert_eq!(
            span("xy", 1, 9, at).map_err(|e| e.told().map(|e| e.reason)),
            Err(Some(String::from(
                "bytes 1 to 9 do not bound whole characters of the file"
            )))
        );
    }
}
