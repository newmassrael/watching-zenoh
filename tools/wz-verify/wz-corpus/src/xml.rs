// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `xml.etree.ElementTree` as CPython 3.12 reads a document through expat: `fromstring` of a
//! `str` and `fromstring` / `parse` of bytes, each giving the element tree ElementTree builds
//! (tags, attributes in the order expat reports them, text and tail, namespaces as
//! `{uri}local`) or the `ParseError` it raises, `"<message>: line N, column M"` word for word.
//!
//! The reader follows expat's own structure, measured against expat 2.6/2.7: one tokenizer per
//! state (content, prolog, CDATA section, attribute value, entity value), the prolog's role
//! machine, the start tag's attribute and namespace processing, and the same event position an
//! error is reported at. Its DTD handling is expat's default under ElementTree: the internal
//! subset is read, its general entities are expanded in content and in attribute values, its
//! attribute defaults are applied, its external subset and parameter entities are never read
//! (so a document that references one stops checking undeclared entities, as expat does), and an
//! entity ElementTree cannot expand is its `undefined entity &name;` error.
//!
//! What it does not model it refuses rather than guesses ([`XmlError::Unsupported`]):
//! 1. A name holding a character outside ASCII: expat judges it by its own name tables.
//! 2. A byte stream in UTF-16, or one whose declaration names an encoding other than UTF-8,
//!    US-ASCII or ISO-8859-1 (Python would decode it with a codec).
//! 3. Entity expansion past 4 MiB (expat's amplification limit may apply from 8 MiB) or nested
//!    deeper than 128 references.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

/// An element as ElementTree builds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    /// The tag, `{uri}local` when the element is in a namespace.
    pub tag: String,
    /// The attributes in the order expat reports them: those the tag states, then the defaults
    /// its DTD declares; namespace declarations are not among them.
    pub attrib: Vec<(String, String)>,
    /// The character data before the first child, none when there is none.
    pub text: Option<String>,
    /// The character data after the element's end tag, up to the next tag.
    pub tail: Option<String>,
    pub children: Vec<Element>,
    /// Where expat reports the element's start (`CurrentLineNumber`, 1-based, and
    /// `CurrentColumnNumber`, 0-based, in characters): its `<`, or the entity reference it was
    /// expanded from.
    pub line: usize,
    pub column: usize,
}

impl Element {
    /// `element.get(key)`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attrib
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// `element.find(tag)` for a path that is one tag: the first child with that tag.
    pub fn find(&self, tag: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.tag == tag)
    }

    /// `element.findall(tag)` for a path that is one tag.
    pub fn findall<'e>(&'e self, tag: &'e str) -> impl Iterator<Item = &'e Element> + 'e {
        self.children.iter().filter(move |child| child.tag == tag)
    }

    /// `element.iter()`: the element and every descendant, in document order.
    pub fn iter(&self) -> Vec<&Element> {
        let mut out = Vec::new();
        let mut stack = vec![self];
        while let Some(element) = stack.pop() {
            out.push(element);
            stack.extend(element.children.iter().rev());
        }
        out
    }
}

/// ElementTree's `ParseError`: expat's error code, its position and `str(error)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// `error.code`, expat's `XML_Error`.
    pub code: u32,
    /// `error.position`: the line (1-based) and the column (0-based, in characters).
    pub line: usize,
    pub column: usize,
    message: String,
}

impl ParseError {
    /// `str(error)`.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Why a document gave no tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XmlError {
    /// The `ParseError` ElementTree raises.
    Parse(ParseError),
    /// A document this reader does not model (see the module's list); expat's verdict on it is
    /// unknown here.
    Unsupported(String),
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            XmlError::Parse(e) => f.write_str(&e.message),
            XmlError::Unsupported(why) => write!(f, "not read: {why}"),
        }
    }
}

/// `ElementTree.fromstring(text)` of a `str`: pyexpat hands expat the text as UTF-8 and names
/// that encoding, so a declaration's `encoding` is not read.
pub fn fromstring(text: &str) -> Result<Element, XmlError> {
    Parser::run(text.as_bytes(), true)
}

/// `ElementTree.fromstring(data)` of bytes, and `ElementTree.parse(path).getroot()` of a file's
/// bytes: the encoding is the byte order mark's or the declaration's, UTF-8 by default.
pub fn parse(bytes: &[u8]) -> Result<Element, XmlError> {
    Parser::run(bytes, false)
}

const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";
/// Half of expat's activation threshold for its amplification limit.
const EXPANSION_BOUND: usize = 4 << 20;

// The expat error codes this reader reports.
const ERROR_SYNTAX: u32 = 2;
const ERROR_NO_ELEMENTS: u32 = 3;
const ERROR_INVALID_TOKEN: u32 = 4;
const ERROR_UNCLOSED_TOKEN: u32 = 5;
const ERROR_PARTIAL_CHAR: u32 = 6;
const ERROR_TAG_MISMATCH: u32 = 7;
const ERROR_DUPLICATE_ATTRIBUTE: u32 = 8;
const ERROR_JUNK_AFTER_DOC_ELEMENT: u32 = 9;
const ERROR_PARAM_ENTITY_REF: u32 = 10;
const ERROR_UNDEFINED_ENTITY: u32 = 11;
const ERROR_RECURSIVE_ENTITY_REF: u32 = 12;
const ERROR_ASYNC_ENTITY: u32 = 13;
const ERROR_BAD_CHAR_REF: u32 = 14;
const ERROR_BINARY_ENTITY_REF: u32 = 15;
const ERROR_ATTRIBUTE_EXTERNAL_ENTITY_REF: u32 = 16;
const ERROR_MISPLACED_XML_PI: u32 = 17;
const ERROR_INCORRECT_ENCODING: u32 = 19;
const ERROR_UNCLOSED_CDATA_SECTION: u32 = 20;
const ERROR_UNBOUND_PREFIX: u32 = 27;
const ERROR_UNDECLARING_PREFIX: u32 = 28;
const ERROR_XML_DECL: u32 = 30;
const ERROR_PUBLICID: u32 = 32;
const ERROR_RESERVED_PREFIX_XML: u32 = 38;
const ERROR_RESERVED_PREFIX_XMLNS: u32 = 39;
const ERROR_RESERVED_NAMESPACE_URI: u32 = 40;

/// `XML_ErrorString` of the codes above.
fn error_string(code: u32) -> &'static str {
    match code {
        ERROR_SYNTAX => "syntax error",
        ERROR_NO_ELEMENTS => "no element found",
        ERROR_INVALID_TOKEN => "not well-formed (invalid token)",
        ERROR_UNCLOSED_TOKEN => "unclosed token",
        ERROR_PARTIAL_CHAR => "partial character",
        ERROR_TAG_MISMATCH => "mismatched tag",
        ERROR_DUPLICATE_ATTRIBUTE => "duplicate attribute",
        ERROR_JUNK_AFTER_DOC_ELEMENT => "junk after document element",
        ERROR_PARAM_ENTITY_REF => "illegal parameter entity reference",
        ERROR_UNDEFINED_ENTITY => "undefined entity",
        ERROR_RECURSIVE_ENTITY_REF => "recursive entity reference",
        ERROR_ASYNC_ENTITY => "asynchronous entity",
        ERROR_BAD_CHAR_REF => "reference to invalid character number",
        ERROR_BINARY_ENTITY_REF => "reference to binary entity",
        ERROR_ATTRIBUTE_EXTERNAL_ENTITY_REF => "reference to external entity in attribute",
        ERROR_MISPLACED_XML_PI => "XML or text declaration not at start of entity",
        ERROR_INCORRECT_ENCODING => "encoding specified in XML declaration is incorrect",
        ERROR_UNCLOSED_CDATA_SECTION => "unclosed CDATA section",
        ERROR_UNBOUND_PREFIX => "unbound prefix",
        ERROR_UNDECLARING_PREFIX => "must not undeclare prefix",
        ERROR_XML_DECL => "XML declaration not well-formed",
        ERROR_PUBLICID => "illegal character(s) in public id",
        ERROR_RESERVED_PREFIX_XML => {
            "reserved prefix (xml) must not be undeclared or bound to another namespace name"
        }
        ERROR_RESERVED_PREFIX_XMLNS => "reserved prefix (xmlns) must not be declared or undeclared",
        ERROR_RESERVED_NAMESPACE_URI => {
            "prefix must not be bound to one of the reserved namespace names"
        }
        _ => unreachable!("expat error {code} is not one this reader reports"),
    }
}

/// expat's byte types, one per character here: a character outside ASCII in UTF-8 is
/// [`Bt::Multi`] (a lead byte with its trail), a byte sequence that is no character is
/// [`Bt::Malform`], and a sequence the input ends inside is [`Bt::Partial`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bt {
    Nonxml,
    Malform,
    Lt,
    Amp,
    Rsqb,
    Multi,
    Partial,
    Cr,
    Lf,
    Gt,
    Quot,
    Apos,
    Equals,
    Quest,
    Excl,
    Sol,
    Semi,
    Num,
    Lsqb,
    S,
    Nmstrt,
    Colon,
    Hex,
    Digit,
    Name,
    Minus,
    Other,
    Percnt,
    Lpar,
    Rpar,
    Ast,
    Plus,
    Comma,
    Verbar,
}

/// `asciitab.h` (with `:` its own type, as a namespace-processing parser has it); `internal` is
/// `iasciitab.h`, the table of text expat already decoded, where a carriage return is a space.
fn ascii_type(b: u8, internal: bool) -> Bt {
    match b {
        b'\t' => Bt::S,
        b'\n' => Bt::Lf,
        b'\r' if internal => Bt::S,
        b'\r' => Bt::Cr,
        b' ' => Bt::S,
        b'!' => Bt::Excl,
        b'"' => Bt::Quot,
        b'#' => Bt::Num,
        b'%' => Bt::Percnt,
        b'&' => Bt::Amp,
        b'\'' => Bt::Apos,
        b'(' => Bt::Lpar,
        b')' => Bt::Rpar,
        b'*' => Bt::Ast,
        b'+' => Bt::Plus,
        b',' => Bt::Comma,
        b'-' => Bt::Minus,
        b'.' => Bt::Name,
        b'/' => Bt::Sol,
        b'0'..=b'9' => Bt::Digit,
        b':' => Bt::Colon,
        b';' => Bt::Semi,
        b'<' => Bt::Lt,
        b'=' => Bt::Equals,
        b'>' => Bt::Gt,
        b'?' => Bt::Quest,
        b'A'..=b'F' | b'a'..=b'f' => Bt::Hex,
        b'G'..=b'Z' | b'g'..=b'z' | b'_' => Bt::Nmstrt,
        b'[' => Bt::Lsqb,
        b']' => Bt::Rsqb,
        b'|' => Bt::Verbar,
        0x00..=0x1f => Bt::Nonxml,
        _ => Bt::Other,
    }
}

/// One character of the input (or one byte that is none) and its type.
#[derive(Clone, Copy, Debug)]
struct Unit {
    bt: Bt,
    ch: char,
}

/// A character that is no ASCII byte, for the units that hold none.
const NOT_ASCII: char = '\u{fffd}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Latin1,
    Ascii,
}

/// The units of `bytes` in `encoding`, each with the byte offset it starts at.
fn decode(
    bytes: &[u8],
    base: usize,
    encoding: Encoding,
    units: &mut Vec<Unit>,
    at: &mut Vec<usize>,
) {
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        at.push(base + i);
        if b < 0x80 {
            units.push(Unit {
                bt: ascii_type(b, false),
                ch: b as char,
            });
            i += 1;
            continue;
        }
        match encoding {
            Encoding::Latin1 => {
                // latin1tab.h
                let bt = match b {
                    0xaa | 0xb5 | 0xba => Bt::Nmstrt,
                    0xb7 => Bt::Name,
                    0xd7 | 0xf7 => Bt::Other,
                    0xc0..=0xff => Bt::Nmstrt,
                    _ => Bt::Other,
                };
                units.push(Unit {
                    bt,
                    ch: char::from(b),
                });
                i += 1;
            }
            Encoding::Ascii => {
                units.push(Unit {
                    bt: Bt::Nonxml,
                    ch: NOT_ASCII,
                });
                i += 1;
            }
            Encoding::Utf8 => {
                let n = match b {
                    0xc0..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => 0,
                };
                if n == 0 {
                    units.push(Unit {
                        bt: Bt::Malform,
                        ch: NOT_ASCII,
                    });
                    i += 1;
                } else if bytes.len() - i < n {
                    units.push(Unit {
                        bt: Bt::Partial,
                        ch: NOT_ASCII,
                    });
                    return;
                } else if utf8_invalid(&bytes[i..i + n]) {
                    units.push(Unit {
                        bt: Bt::Malform,
                        ch: NOT_ASCII,
                    });
                    i += 1;
                } else {
                    let ch = std::str::from_utf8(&bytes[i..i + n])
                        .ok()
                        .and_then(|s| s.chars().next())
                        .unwrap_or(NOT_ASCII);
                    units.push(Unit { bt: Bt::Multi, ch });
                    i += n;
                }
            }
        }
    }
}

/// `UTF8_INVALID2/3/4`: a sequence expat does not take as a character (an overlong form, a
/// surrogate, U+FFFE and U+FFFF, a code point past U+10FFFF, a byte that is no trail).
fn utf8_invalid(p: &[u8]) -> bool {
    let trail = |b: u8| b & 0xc0 == 0x80;
    match p.len() {
        2 => p[0] < 0xc2 || !trail(p[1]),
        3 => {
            let third = if p[0] == 0xef && p[1] == 0xbf {
                p[2] > 0xbd
            } else {
                !trail(p[2])
            };
            let second = match p[0] {
                0xe0 => p[1] < 0xa0 || !trail(p[1]),
                0xed => !trail(p[1]) || p[1] > 0x9f,
                _ => !trail(p[1]),
            };
            p[2] & 0x80 == 0 || third || second
        }
        _ => {
            let second = match p[0] {
                0xf0 => p[1] < 0x90 || !trail(p[1]),
                0xf4 => !trail(p[1]) || p[1] > 0x8f,
                _ => !trail(p[1]),
            };
            !trail(p[3]) || !trail(p[2]) || second
        }
    }
}

/// The units of text expat holds already decoded (an entity's replacement text).
fn internal_units(text: &str) -> Vec<Unit> {
    text.chars()
        .map(|ch| Unit {
            bt: if ch.is_ascii() {
                ascii_type(ch as u8, true)
            } else {
                Bt::Multi
            },
            ch,
        })
        .collect()
}

// expat's token codes (xmltok.h); a negative code is a token the input may continue.
const TOK_TRAILING_RSQB: i32 = -5;
const TOK_NONE: i32 = -4;
const TOK_TRAILING_CR: i32 = -3;
const TOK_PARTIAL_CHAR: i32 = -2;
const TOK_PARTIAL: i32 = -1;
const TOK_INVALID: i32 = 0;
const TOK_START_TAG_WITH_ATTS: i32 = 1;
const TOK_START_TAG_NO_ATTS: i32 = 2;
const TOK_EMPTY_ELEMENT_WITH_ATTS: i32 = 3;
const TOK_EMPTY_ELEMENT_NO_ATTS: i32 = 4;
const TOK_END_TAG: i32 = 5;
const TOK_DATA_CHARS: i32 = 6;
const TOK_DATA_NEWLINE: i32 = 7;
const TOK_CDATA_SECT_OPEN: i32 = 8;
const TOK_ENTITY_REF: i32 = 9;
const TOK_CHAR_REF: i32 = 10;
const TOK_PI: i32 = 11;
const TOK_XML_DECL: i32 = 12;
const TOK_COMMENT: i32 = 13;
const TOK_BOM: i32 = 14;
const TOK_PROLOG_S: i32 = 15;
const TOK_DECL_OPEN: i32 = 16;
const TOK_DECL_CLOSE: i32 = 17;
const TOK_NAME: i32 = 18;
const TOK_NMTOKEN: i32 = 19;
const TOK_POUND_NAME: i32 = 20;
const TOK_OR: i32 = 21;
const TOK_PERCENT: i32 = 22;
const TOK_OPEN_PAREN: i32 = 23;
const TOK_CLOSE_PAREN: i32 = 24;
const TOK_OPEN_BRACKET: i32 = 25;
const TOK_CLOSE_BRACKET: i32 = 26;
const TOK_LITERAL: i32 = 27;
const TOK_PARAM_ENTITY_REF: i32 = 28;
const TOK_INSTANCE_START: i32 = 29;
const TOK_NAME_QUESTION: i32 = 30;
const TOK_NAME_ASTERISK: i32 = 31;
const TOK_NAME_PLUS: i32 = 32;
const TOK_COND_SECT_OPEN: i32 = 33;
const TOK_COND_SECT_CLOSE: i32 = 34;
const TOK_CLOSE_PAREN_QUESTION: i32 = 35;
const TOK_CLOSE_PAREN_ASTERISK: i32 = 36;
const TOK_CLOSE_PAREN_PLUS: i32 = 37;
const TOK_COMMA: i32 = 38;
const TOK_ATTRIBUTE_VALUE_S: i32 = 39;
const TOK_CDATA_SECT_CLOSE: i32 = 40;
const TOK_PREFIXED_NAME: i32 = 41;

/// A token's code and where the next one starts (meaningful for the codes that say so).
type Scan = Result<(i32, usize), XmlError>;

fn tok(code: i32, next: usize) -> Scan {
    Ok((code, next))
}

fn unsupported_name() -> XmlError {
    XmlError::Unsupported("a name holding a character outside ASCII".to_owned())
}

/// What a name position makes of a unit (CHECK_NMSTRT_CASES / CHECK_NAME_CASES).
enum Nm {
    /// The unit continues the name.
    Yes,
    /// The input ends inside the character.
    Partial,
    /// The token's other cases decide.
    No,
}

/// The arms CHECK_NAME_CASES and CHECK_NMSTRT_CASES add to a tokenizer's switch: a name
/// character advances and is `true`, a character the input ends inside is a partial character.
macro_rules! name_cases {
    ($scanner:ident, $p:ident, $start:expr) => {
        match $scanner.nm($p, $start)? {
            Nm::Yes => {
                $p += 1;
                true
            }
            Nm::Partial => return tok(TOK_PARTIAL_CHAR, $p),
            Nm::No => false,
        }
    };
}

/// expat's tokenizers (xmltok_impl.c) over the units of one text.
struct Scanner<'u> {
    u: &'u [Unit],
}

impl Scanner<'_> {
    fn bt(&self, p: usize) -> Bt {
        self.u[p].bt
    }

    fn is(&self, p: usize, c: char) -> bool {
        self.u[p].ch == c
    }

    fn nm(&self, p: usize, start: bool) -> Result<Nm, XmlError> {
        Ok(match self.bt(p) {
            Bt::Nmstrt | Bt::Hex => Nm::Yes,
            Bt::Digit | Bt::Name | Bt::Minus if !start => Nm::Yes,
            Bt::Multi => return Err(unsupported_name()),
            Bt::Partial => Nm::Partial,
            _ => Nm::No,
        })
    }

    /// INVALID_CASES: a unit no token may hold.
    fn invalid(&self, p: usize) -> Option<(i32, usize)> {
        match self.bt(p) {
            Bt::Partial => Some((TOK_PARTIAL_CHAR, p)),
            Bt::Nonxml | Bt::Malform => Some((TOK_INVALID, p)),
            _ => None,
        }
    }

    fn text(&self, start: usize, end: usize) -> String {
        self.u[start..end].iter().map(|u| u.ch).collect()
    }

    /// `XmlNameMatchesAscii`.
    fn name_matches(&self, start: usize, end: usize, word: &str) -> bool {
        end >= start
            && end - start == word.len()
            && self.u[start..end]
                .iter()
                .zip(word.chars())
                .all(|(u, c)| u.ch == c)
    }

    /// `XmlNameLength`.
    fn name_length(&self, start: usize) -> usize {
        self.u[start..]
            .iter()
            .take_while(|u| {
                matches!(
                    u.bt,
                    Bt::Multi | Bt::Nmstrt | Bt::Colon | Bt::Hex | Bt::Digit | Bt::Name | Bt::Minus
                )
            })
            .count()
    }

    fn scan_comment(&self, mut p: usize, end: usize) -> Scan {
        if p < end {
            if !self.is(p, '-') {
                return tok(TOK_INVALID, p);
            }
            p += 1;
            while p < end {
                if let Some(r) = self.invalid(p) {
                    return Ok(r);
                }
                p += 1;
                if self.bt(p - 1) == Bt::Minus {
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    if self.is(p, '-') {
                        p += 1;
                        if p >= end {
                            return tok(TOK_PARTIAL, p);
                        }
                        if !self.is(p, '>') {
                            return tok(TOK_INVALID, p);
                        }
                        return tok(TOK_COMMENT, p + 1);
                    }
                }
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_decl(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        match self.bt(p) {
            Bt::Minus => return self.scan_comment(p + 1, end),
            Bt::Lsqb => return tok(TOK_COND_SECT_OPEN, p + 1),
            Bt::Nmstrt | Bt::Hex => p += 1,
            _ => return tok(TOK_INVALID, p),
        }
        while p < end {
            match self.bt(p) {
                Bt::Percnt => {
                    if end - p < 2 {
                        return tok(TOK_PARTIAL, p);
                    }
                    if matches!(self.bt(p + 1), Bt::S | Bt::Cr | Bt::Lf | Bt::Percnt) {
                        return tok(TOK_INVALID, p);
                    }
                    return tok(TOK_DECL_OPEN, p);
                }
                Bt::S | Bt::Cr | Bt::Lf => return tok(TOK_DECL_OPEN, p),
                Bt::Nmstrt | Bt::Hex => p += 1,
                _ => return tok(TOK_INVALID, p),
            }
        }
        tok(TOK_PARTIAL, p)
    }

    /// `checkPiTarget`: the token a target makes, none for an `xml` spelled in upper case.
    fn pi_target(&self, target: usize, end: usize) -> Option<i32> {
        if end - target != 3 {
            return Some(TOK_PI);
        }
        let mut upper = false;
        for (i, (lower, capital)) in [('x', 'X'), ('m', 'M'), ('l', 'L')].into_iter().enumerate() {
            let c = self.u[target + i].ch;
            if c == capital {
                upper = true;
            } else if c != lower {
                return Some(TOK_PI);
            }
        }
        (!upper).then_some(TOK_XML_DECL)
    }

    fn scan_pi(&self, mut p: usize, end: usize) -> Scan {
        let target = p;
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !name_cases!(self, p, true) {
            return tok(TOK_INVALID, p);
        }
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            match self.bt(p) {
                Bt::S | Bt::Cr | Bt::Lf => {
                    let Some(code) = self.pi_target(target, p) else {
                        return tok(TOK_INVALID, p);
                    };
                    p += 1;
                    while p < end {
                        if let Some(r) = self.invalid(p) {
                            return Ok(r);
                        }
                        p += 1;
                        if self.bt(p - 1) == Bt::Quest {
                            if p >= end {
                                return tok(TOK_PARTIAL, p);
                            }
                            if self.is(p, '>') {
                                return tok(code, p + 1);
                            }
                        }
                    }
                    return tok(TOK_PARTIAL, p);
                }
                Bt::Quest => {
                    let Some(code) = self.pi_target(target, p) else {
                        return tok(TOK_INVALID, p);
                    };
                    p += 1;
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    if self.is(p, '>') {
                        return tok(code, p + 1);
                    }
                    return tok(TOK_INVALID, p);
                }
                _ => return tok(TOK_INVALID, p),
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_cdata_section(&self, mut p: usize, end: usize) -> Scan {
        if end - p < 6 {
            return tok(TOK_PARTIAL, p);
        }
        for c in "CDATA[".chars() {
            if !self.is(p, c) {
                return tok(TOK_INVALID, p);
            }
            p += 1;
        }
        tok(TOK_CDATA_SECT_OPEN, p)
    }

    fn cdata_section_tok(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_NONE, p);
        }
        match self.bt(p) {
            Bt::Rsqb => {
                p += 1;
                if p >= end {
                    return tok(TOK_PARTIAL, p);
                }
                if self.is(p, ']') {
                    p += 1;
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    if self.is(p, '>') {
                        return tok(TOK_CDATA_SECT_CLOSE, p + 1);
                    }
                    p -= 1;
                }
            }
            Bt::Cr => {
                p += 1;
                if p >= end {
                    return tok(TOK_PARTIAL, p);
                }
                if self.bt(p) == Bt::Lf {
                    p += 1;
                }
                return tok(TOK_DATA_NEWLINE, p);
            }
            Bt::Lf => return tok(TOK_DATA_NEWLINE, p + 1),
            _ => {
                if let Some(r) = self.invalid(p) {
                    return Ok(r);
                }
                p += 1;
            }
        }
        while p < end {
            match self.bt(p) {
                Bt::Partial | Bt::Nonxml | Bt::Malform | Bt::Cr | Bt::Lf | Bt::Rsqb => {
                    return tok(TOK_DATA_CHARS, p)
                }
                _ => p += 1,
            }
        }
        tok(TOK_DATA_CHARS, p)
    }

    fn scan_end_tag(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !name_cases!(self, p, true) {
            return tok(TOK_INVALID, p);
        }
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            match self.bt(p) {
                Bt::S | Bt::Cr | Bt::Lf => {
                    p += 1;
                    while p < end {
                        match self.bt(p) {
                            Bt::S | Bt::Cr | Bt::Lf => p += 1,
                            Bt::Gt => return tok(TOK_END_TAG, p + 1),
                            _ => return tok(TOK_INVALID, p),
                        }
                    }
                    return tok(TOK_PARTIAL, p);
                }
                Bt::Colon => p += 1,
                Bt::Gt => return tok(TOK_END_TAG, p + 1),
                _ => return tok(TOK_INVALID, p),
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_hex_char_ref(&self, mut p: usize, end: usize) -> Scan {
        if p < end {
            if !matches!(self.bt(p), Bt::Digit | Bt::Hex) {
                return tok(TOK_INVALID, p);
            }
            p += 1;
            while p < end {
                match self.bt(p) {
                    Bt::Digit | Bt::Hex => p += 1,
                    Bt::Semi => return tok(TOK_CHAR_REF, p + 1),
                    _ => return tok(TOK_INVALID, p),
                }
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_char_ref(&self, mut p: usize, end: usize) -> Scan {
        if p < end {
            if self.is(p, 'x') {
                return self.scan_hex_char_ref(p + 1, end);
            }
            if self.bt(p) != Bt::Digit {
                return tok(TOK_INVALID, p);
            }
            p += 1;
            while p < end {
                match self.bt(p) {
                    Bt::Digit => p += 1,
                    Bt::Semi => return tok(TOK_CHAR_REF, p + 1),
                    _ => return tok(TOK_INVALID, p),
                }
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_ref(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !name_cases!(self, p, true) {
            return match self.bt(p) {
                Bt::Num => self.scan_char_ref(p + 1, end),
                _ => tok(TOK_INVALID, p),
            };
        }
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            return match self.bt(p) {
                Bt::Semi => tok(TOK_ENTITY_REF, p + 1),
                _ => tok(TOK_INVALID, p),
            };
        }
        tok(TOK_PARTIAL, p)
    }

    /// The `/>` of an empty element.
    fn empty_close(&self, mut p: usize, end: usize, code: i32) -> Scan {
        p += 1;
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !self.is(p, '>') {
            return tok(TOK_INVALID, p);
        }
        tok(code, p + 1)
    }

    fn scan_atts(&self, mut p: usize, end: usize) -> Scan {
        let mut had_colon = false;
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            match self.bt(p) {
                Bt::Colon => {
                    if had_colon {
                        return tok(TOK_INVALID, p);
                    }
                    had_colon = true;
                    p += 1;
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    if !name_cases!(self, p, true) {
                        return tok(TOK_INVALID, p);
                    }
                }
                Bt::S | Bt::Cr | Bt::Lf | Bt::Equals => {
                    if self.bt(p) != Bt::Equals {
                        loop {
                            p += 1;
                            if p >= end {
                                return tok(TOK_PARTIAL, p);
                            }
                            match self.bt(p) {
                                Bt::Equals => break,
                                Bt::S | Bt::Lf | Bt::Cr => {}
                                _ => return tok(TOK_INVALID, p),
                            }
                        }
                    }
                    had_colon = false;
                    let open = loop {
                        p += 1;
                        if p >= end {
                            return tok(TOK_PARTIAL, p);
                        }
                        match self.bt(p) {
                            open @ (Bt::Quot | Bt::Apos) => break open,
                            Bt::S | Bt::Lf | Bt::Cr => {}
                            _ => return tok(TOK_INVALID, p),
                        }
                    };
                    p += 1;
                    loop {
                        if p >= end {
                            return tok(TOK_PARTIAL, p);
                        }
                        let t = self.bt(p);
                        if t == open {
                            break;
                        }
                        if let Some(r) = self.invalid(p) {
                            return Ok(r);
                        }
                        match t {
                            Bt::Amp => {
                                let (code, next) = self.scan_ref(p + 1, end)?;
                                if code <= 0 {
                                    return tok(code, next);
                                }
                                p = next;
                            }
                            Bt::Lt => return tok(TOK_INVALID, p),
                            _ => p += 1,
                        }
                    }
                    p += 1;
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    match self.bt(p) {
                        Bt::S | Bt::Cr | Bt::Lf => {}
                        Bt::Sol => return self.empty_close(p, end, TOK_EMPTY_ELEMENT_WITH_ATTS),
                        Bt::Gt => return tok(TOK_START_TAG_WITH_ATTS, p + 1),
                        _ => return tok(TOK_INVALID, p),
                    }
                    loop {
                        p += 1;
                        if p >= end {
                            return tok(TOK_PARTIAL, p);
                        }
                        if name_cases!(self, p, true) {
                            break;
                        }
                        match self.bt(p) {
                            Bt::S | Bt::Cr | Bt::Lf => {}
                            Bt::Gt => return tok(TOK_START_TAG_WITH_ATTS, p + 1),
                            Bt::Sol => {
                                return self.empty_close(p, end, TOK_EMPTY_ELEMENT_WITH_ATTS)
                            }
                            _ => return tok(TOK_INVALID, p),
                        }
                    }
                }
                _ => return tok(TOK_INVALID, p),
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_lt(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !name_cases!(self, p, true) {
            return match self.bt(p) {
                Bt::Excl => {
                    p += 1;
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    match self.bt(p) {
                        Bt::Minus => self.scan_comment(p + 1, end),
                        Bt::Lsqb => self.scan_cdata_section(p + 1, end),
                        _ => tok(TOK_INVALID, p),
                    }
                }
                Bt::Quest => self.scan_pi(p + 1, end),
                Bt::Sol => self.scan_end_tag(p + 1, end),
                _ => tok(TOK_INVALID, p),
            };
        }
        let mut had_colon = false;
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            match self.bt(p) {
                Bt::Colon => {
                    if had_colon {
                        return tok(TOK_INVALID, p);
                    }
                    had_colon = true;
                    p += 1;
                    if p >= end {
                        return tok(TOK_PARTIAL, p);
                    }
                    if !name_cases!(self, p, true) {
                        return tok(TOK_INVALID, p);
                    }
                }
                Bt::S | Bt::Cr | Bt::Lf => {
                    p += 1;
                    while p < end {
                        if name_cases!(self, p, true) {
                            return self.scan_atts(p, end);
                        }
                        match self.bt(p) {
                            Bt::Gt => return tok(TOK_START_TAG_NO_ATTS, p + 1),
                            Bt::Sol => return self.empty_close(p, end, TOK_EMPTY_ELEMENT_NO_ATTS),
                            Bt::S | Bt::Cr | Bt::Lf => p += 1,
                            _ => return tok(TOK_INVALID, p),
                        }
                    }
                    return tok(TOK_PARTIAL, p);
                }
                Bt::Gt => return tok(TOK_START_TAG_NO_ATTS, p + 1),
                Bt::Sol => return self.empty_close(p, end, TOK_EMPTY_ELEMENT_NO_ATTS),
                _ => return tok(TOK_INVALID, p),
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn content_tok(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_NONE, p);
        }
        match self.bt(p) {
            Bt::Lt => return self.scan_lt(p + 1, end),
            Bt::Amp => return self.scan_ref(p + 1, end),
            Bt::Cr => {
                p += 1;
                if p >= end {
                    return tok(TOK_TRAILING_CR, p);
                }
                if self.bt(p) == Bt::Lf {
                    p += 1;
                }
                return tok(TOK_DATA_NEWLINE, p);
            }
            Bt::Lf => return tok(TOK_DATA_NEWLINE, p + 1),
            Bt::Rsqb => {
                p += 1;
                if p >= end {
                    return tok(TOK_TRAILING_RSQB, p);
                }
                if self.is(p, ']') {
                    p += 1;
                    if p >= end {
                        return tok(TOK_TRAILING_RSQB, p);
                    }
                    if self.is(p, '>') {
                        return tok(TOK_INVALID, p);
                    }
                    p -= 1;
                }
            }
            _ => {
                if let Some(r) = self.invalid(p) {
                    return Ok(r);
                }
                p += 1;
            }
        }
        while p < end {
            match self.bt(p) {
                Bt::Rsqb => {
                    if end - p >= 2 {
                        if !self.is(p + 1, ']') {
                            p += 1;
                            continue;
                        }
                        if end - p >= 3 {
                            if !self.is(p + 2, '>') {
                                p += 1;
                                continue;
                            }
                            return tok(TOK_INVALID, p + 2);
                        }
                    }
                    return tok(TOK_DATA_CHARS, p);
                }
                Bt::Amp | Bt::Lt | Bt::Nonxml | Bt::Malform | Bt::Partial | Bt::Cr | Bt::Lf => {
                    return tok(TOK_DATA_CHARS, p)
                }
                _ => p += 1,
            }
        }
        tok(TOK_DATA_CHARS, p)
    }

    fn scan_percent(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !name_cases!(self, p, true) {
            return match self.bt(p) {
                Bt::S | Bt::Lf | Bt::Cr | Bt::Percnt => tok(TOK_PERCENT, p),
                _ => tok(TOK_INVALID, p),
            };
        }
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            return match self.bt(p) {
                Bt::Semi => tok(TOK_PARAM_ENTITY_REF, p + 1),
                _ => tok(TOK_INVALID, p),
            };
        }
        tok(TOK_PARTIAL, p)
    }

    fn scan_pound_name(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_PARTIAL, p);
        }
        if !name_cases!(self, p, true) {
            return tok(TOK_INVALID, p);
        }
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            return match self.bt(p) {
                Bt::Cr | Bt::Lf | Bt::S | Bt::Rpar | Bt::Gt | Bt::Percnt | Bt::Verbar => {
                    tok(TOK_POUND_NAME, p)
                }
                _ => tok(TOK_INVALID, p),
            };
        }
        tok(-TOK_POUND_NAME, p)
    }

    fn scan_lit(&self, open: Bt, mut p: usize, end: usize) -> Scan {
        while p < end {
            if let Some(r) = self.invalid(p) {
                return Ok(r);
            }
            let t = self.bt(p);
            p += 1;
            if matches!(t, Bt::Quot | Bt::Apos) && t == open {
                if p >= end {
                    return tok(-TOK_LITERAL, p);
                }
                return match self.bt(p) {
                    Bt::S | Bt::Cr | Bt::Lf | Bt::Gt | Bt::Percnt | Bt::Lsqb => tok(TOK_LITERAL, p),
                    _ => tok(TOK_INVALID, p),
                };
            }
        }
        tok(TOK_PARTIAL, p)
    }

    fn prolog_space(&self, mut p: usize, end: usize) -> Scan {
        loop {
            p += 1;
            if p >= end {
                return tok(TOK_PROLOG_S, p);
            }
            match self.bt(p) {
                Bt::S | Bt::Lf => {}
                Bt::Cr if p + 1 != end => {}
                _ => return tok(TOK_PROLOG_S, p),
            }
        }
    }

    fn prolog_tok(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_NONE, p);
        }
        let mut code = match self.bt(p) {
            Bt::Quot => return self.scan_lit(Bt::Quot, p + 1, end),
            Bt::Apos => return self.scan_lit(Bt::Apos, p + 1, end),
            Bt::Lt => {
                p += 1;
                if p >= end {
                    return tok(TOK_PARTIAL, p);
                }
                return match self.bt(p) {
                    Bt::Excl => self.scan_decl(p + 1, end),
                    Bt::Quest => self.scan_pi(p + 1, end),
                    Bt::Nmstrt | Bt::Hex | Bt::Multi | Bt::Partial => {
                        tok(TOK_INSTANCE_START, p - 1)
                    }
                    _ => tok(TOK_INVALID, p),
                };
            }
            Bt::Cr if p + 1 == end => return tok(-TOK_PROLOG_S, end),
            Bt::Cr | Bt::S | Bt::Lf => return self.prolog_space(p, end),
            Bt::Percnt => return self.scan_percent(p + 1, end),
            Bt::Comma => return tok(TOK_COMMA, p + 1),
            Bt::Lsqb => return tok(TOK_OPEN_BRACKET, p + 1),
            Bt::Rsqb => {
                p += 1;
                if p >= end {
                    return tok(-TOK_CLOSE_BRACKET, p);
                }
                if self.is(p, ']') {
                    if end - p < 2 {
                        return tok(TOK_PARTIAL, p);
                    }
                    if self.is(p + 1, '>') {
                        return tok(TOK_COND_SECT_CLOSE, p + 2);
                    }
                }
                return tok(TOK_CLOSE_BRACKET, p);
            }
            Bt::Lpar => return tok(TOK_OPEN_PAREN, p + 1),
            Bt::Rpar => {
                p += 1;
                if p >= end {
                    return tok(-TOK_CLOSE_PAREN, p);
                }
                return match self.bt(p) {
                    Bt::Ast => tok(TOK_CLOSE_PAREN_ASTERISK, p + 1),
                    Bt::Quest => tok(TOK_CLOSE_PAREN_QUESTION, p + 1),
                    Bt::Plus => tok(TOK_CLOSE_PAREN_PLUS, p + 1),
                    Bt::Cr | Bt::Lf | Bt::S | Bt::Gt | Bt::Comma | Bt::Verbar | Bt::Rpar => {
                        tok(TOK_CLOSE_PAREN, p)
                    }
                    _ => tok(TOK_INVALID, p),
                };
            }
            Bt::Verbar => return tok(TOK_OR, p + 1),
            Bt::Gt => return tok(TOK_DECL_CLOSE, p + 1),
            Bt::Num => return self.scan_pound_name(p + 1, end),
            Bt::Multi => return Err(unsupported_name()),
            Bt::Partial => return tok(TOK_PARTIAL_CHAR, p),
            Bt::Nmstrt | Bt::Hex => TOK_NAME,
            Bt::Digit | Bt::Name | Bt::Minus | Bt::Colon => TOK_NMTOKEN,
            _ => return tok(TOK_INVALID, p),
        };
        p += 1;
        while p < end {
            if name_cases!(self, p, false) {
                continue;
            }
            match self.bt(p) {
                Bt::Gt
                | Bt::Rpar
                | Bt::Comma
                | Bt::Verbar
                | Bt::Lsqb
                | Bt::Percnt
                | Bt::S
                | Bt::Cr
                | Bt::Lf => return tok(code, p),
                Bt::Colon => {
                    p += 1;
                    if code == TOK_NAME {
                        if p >= end {
                            return tok(TOK_PARTIAL, p);
                        }
                        code = TOK_PREFIXED_NAME;
                        if !name_cases!(self, p, false) {
                            code = TOK_NMTOKEN;
                        }
                    } else if code == TOK_PREFIXED_NAME {
                        code = TOK_NMTOKEN;
                    }
                }
                t @ (Bt::Plus | Bt::Ast | Bt::Quest) => {
                    if code == TOK_NMTOKEN {
                        return tok(TOK_INVALID, p);
                    }
                    let code = match t {
                        Bt::Plus => TOK_NAME_PLUS,
                        Bt::Ast => TOK_NAME_ASTERISK,
                        _ => TOK_NAME_QUESTION,
                    };
                    return tok(code, p + 1);
                }
                _ => return tok(TOK_INVALID, p),
            }
        }
        tok(-code, p)
    }

    fn attribute_value_tok(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_NONE, p);
        }
        let start = p;
        while p < end {
            match self.bt(p) {
                Bt::Amp if p == start => return self.scan_ref(p + 1, end),
                Bt::Amp => return tok(TOK_DATA_CHARS, p),
                Bt::Lt => return tok(TOK_INVALID, p),
                Bt::Lf if p == start => return tok(TOK_DATA_NEWLINE, p + 1),
                Bt::Cr if p == start => {
                    p += 1;
                    if p >= end {
                        return tok(TOK_TRAILING_CR, p);
                    }
                    if self.bt(p) == Bt::Lf {
                        p += 1;
                    }
                    return tok(TOK_DATA_NEWLINE, p);
                }
                Bt::S if p == start => return tok(TOK_ATTRIBUTE_VALUE_S, p + 1),
                Bt::Lf | Bt::Cr | Bt::S => return tok(TOK_DATA_CHARS, p),
                _ => p += 1,
            }
        }
        tok(TOK_DATA_CHARS, p)
    }

    fn entity_value_tok(&self, mut p: usize, end: usize) -> Scan {
        if p >= end {
            return tok(TOK_NONE, p);
        }
        let start = p;
        while p < end {
            match self.bt(p) {
                Bt::Amp if p == start => return self.scan_ref(p + 1, end),
                Bt::Percnt if p == start => {
                    let (code, next) = self.scan_percent(p + 1, end)?;
                    let code = if code == TOK_PERCENT {
                        TOK_INVALID
                    } else {
                        code
                    };
                    return tok(code, next);
                }
                Bt::Lf if p == start => return tok(TOK_DATA_NEWLINE, p + 1),
                Bt::Cr if p == start => {
                    p += 1;
                    if p >= end {
                        return tok(TOK_TRAILING_CR, p);
                    }
                    if self.bt(p) == Bt::Lf {
                        p += 1;
                    }
                    return tok(TOK_DATA_NEWLINE, p);
                }
                Bt::Amp | Bt::Percnt | Bt::Lf | Bt::Cr => return tok(TOK_DATA_CHARS, p),
                _ => p += 1,
            }
        }
        tok(TOK_DATA_CHARS, p)
    }

    /// `XmlIsPublicId`: the first unit of a literal's text a public id may not hold.
    fn public_id_fault(&self, start: usize, next: usize) -> Option<usize> {
        (start + 1..next - 1).find(|&p| {
            let unit = self.u[p];
            let fine = match unit.bt {
                Bt::Digit
                | Bt::Hex
                | Bt::Minus
                | Bt::Apos
                | Bt::Lpar
                | Bt::Rpar
                | Bt::Plus
                | Bt::Comma
                | Bt::Sol
                | Bt::Equals
                | Bt::Quest
                | Bt::Cr
                | Bt::Lf
                | Bt::Semi
                | Bt::Excl
                | Bt::Ast
                | Bt::Percnt
                | Bt::Num
                | Bt::Colon => true,
                Bt::S => unit.ch != '\t',
                Bt::Name | Bt::Nmstrt if unit.ch.is_ascii() => true,
                _ => matches!(unit.ch, '$' | '@'),
            };
            !fine
        })
    }

    /// `XmlGetAttributes`: each attribute's name and the span of its value.
    fn attributes(&self, start: usize) -> Vec<(usize, usize, usize)> {
        #[derive(PartialEq)]
        enum State {
            Other,
            InName,
            InValue,
        }
        let mut state = State::InName;
        let mut out = Vec::new();
        let (mut name, mut value, mut open) = (0, 0, Bt::Quot);
        let mut p = start + 1;
        loop {
            match self.bt(p) {
                Bt::Multi | Bt::Nmstrt | Bt::Hex if state == State::Other => {
                    name = p;
                    state = State::InName;
                }
                t @ (Bt::Quot | Bt::Apos) => {
                    if state != State::InValue {
                        value = p + 1;
                        state = State::InValue;
                        open = t;
                    } else if open == t {
                        state = State::Other;
                        out.push((name, value, p));
                    }
                }
                Bt::S | Bt::Cr | Bt::Lf if state == State::InName => state = State::Other,
                Bt::Gt | Bt::Sol if state != State::InValue => return out,
                _ => {}
            }
            p += 1;
        }
    }

    /// `XmlPredefinedEntityName`.
    fn predefined(&self, start: usize, end: usize) -> Option<char> {
        match self.text(start, end).as_str() {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => None,
        }
    }

    /// `XmlCharRefNumber` of the reference at `p`, none for a number no character has.
    fn char_ref(&self, p: usize) -> Option<char> {
        let mut p = p + 2;
        let hex = self.is(p, 'x');
        if hex {
            p += 1;
        }
        let mut n: u32 = 0;
        while !self.is(p, ';') {
            let digit = self.u[p].ch.to_digit(if hex { 16 } else { 10 })?;
            n = if hex { n << 4 | digit } else { n * 10 + digit };
            if n >= 0x110000 {
                return None;
            }
            p += 1;
        }
        let refused = match n >> 8 {
            0xd8..=0xdf => true,
            0 => n < 0x20 && !matches!(n, 0x9 | 0xa | 0xd),
            0xff => n == 0xfffe || n == 0xffff,
            _ => false,
        };
        if refused {
            None
        } else {
            char::from_u32(n)
        }
    }
}

/// The roles of xmlrole.h that change what the parser does; the others are [`Role::None`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Error,
    None,
    XmlDecl,
    InstanceStart,
    DoctypeSystemId,
    DoctypePublicId,
    GeneralEntityName,
    ParamEntityName,
    EntityValue,
    EntityPublicId,
    EntityNotationName,
    NotationPublicId,
    AttlistElementName,
    AttributeName,
    AttributeTypeCdata,
    AttributeTypeId,
    /// `#IMPLIED` or `#REQUIRED`.
    NoDefault,
    /// A default value, `#FIXED` or not.
    DefaultValue,
    GroupOpen,
    GroupSequence,
    GroupChoice,
    ParamEntityRef,
}

/// The handlers of xmlrole.c's prolog state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Prolog0,
    Prolog1,
    Prolog2,
    Doctype0,
    Doctype1,
    Doctype2,
    Doctype3,
    Doctype4,
    Doctype5,
    InternalSubset,
    Entity0,
    Entity1,
    Entity2,
    Entity3,
    Entity4,
    Entity5,
    Entity6,
    Entity7,
    Entity8,
    Entity9,
    Entity10,
    Notation0,
    Notation1,
    Notation2,
    Notation3,
    Notation4,
    Attlist0,
    Attlist1,
    Attlist2,
    Attlist3,
    Attlist4,
    Attlist5,
    Attlist6,
    Attlist7,
    Attlist8,
    Attlist9,
    Element0,
    Element1,
    Element2,
    Element3,
    Element4,
    Element5,
    Element6,
    Element7,
    DeclClose,
    Error,
}

/// `PROLOG_STATE` of the document entity.
struct Prolog {
    state: State,
    level: usize,
}

impl Prolog {
    /// `XmlTokenRole` of the token `s..next`.
    fn role(&mut self, sc: &Scanner, code: i32, s: usize, next: usize) -> Role {
        use State::*;
        let word = |w: &str| sc.name_matches(s, next, w);
        let decl = |w: &str| sc.name_matches(s + 2, next, w);
        let pound = |w: &str| sc.name_matches(s + 1, next, w);
        let name = matches!(code, TOK_NAME | TOK_PREFIXED_NAME);
        let (to, role) = match (self.state, code) {
            (Prolog0 | Prolog1, TOK_PROLOG_S | TOK_PI | TOK_COMMENT) => (Prolog1, Role::None),
            (Prolog0, TOK_XML_DECL) => (Prolog1, Role::XmlDecl),
            (Prolog0 | Prolog1, TOK_BOM) => (self.state, Role::None),
            (Prolog0 | Prolog1, TOK_DECL_OPEN) if decl("DOCTYPE") => (Doctype0, Role::None),
            (Prolog0 | Prolog1 | Prolog2, TOK_INSTANCE_START) => (Error, Role::InstanceStart),
            (Prolog2, TOK_PROLOG_S | TOK_PI | TOK_COMMENT) => (Prolog2, Role::None),
            (Doctype0, TOK_PROLOG_S) => (Doctype0, Role::None),
            (Doctype0, _) if name => (Doctype1, Role::None),
            (Doctype1 | Doctype4, TOK_OPEN_BRACKET) => (InternalSubset, Role::None),
            (Doctype1 | Doctype4 | Doctype5, TOK_DECL_CLOSE) => (Prolog2, Role::None),
            (Doctype1, TOK_NAME) if word("SYSTEM") => (Doctype3, Role::None),
            (Doctype1, TOK_NAME) if word("PUBLIC") => (Doctype2, Role::None),
            (Doctype2, TOK_LITERAL) => (Doctype3, Role::DoctypePublicId),
            (Doctype3, TOK_LITERAL) => (Doctype4, Role::DoctypeSystemId),
            (Doctype1 | Doctype2 | Doctype3 | Doctype4 | Doctype5, TOK_PROLOG_S) => {
                (self.state, Role::None)
            }
            (InternalSubset, TOK_PROLOG_S | TOK_PI | TOK_COMMENT | TOK_NONE) => {
                (InternalSubset, Role::None)
            }
            (InternalSubset, TOK_DECL_OPEN) if decl("ENTITY") => (Entity0, Role::None),
            (InternalSubset, TOK_DECL_OPEN) if decl("ATTLIST") => (Attlist0, Role::None),
            (InternalSubset, TOK_DECL_OPEN) if decl("ELEMENT") => (Element0, Role::None),
            (InternalSubset, TOK_DECL_OPEN) if decl("NOTATION") => (Notation0, Role::None),
            (InternalSubset, TOK_PARAM_ENTITY_REF) => (InternalSubset, Role::ParamEntityRef),
            (InternalSubset, TOK_CLOSE_BRACKET) => (Doctype5, Role::None),
            (
                Entity0 | Entity1 | Entity2 | Entity3 | Entity4 | Entity5 | Entity6 | Entity7
                | Entity8 | Entity9 | Entity10,
                TOK_PROLOG_S,
            ) => (self.state, Role::None),
            (Entity0, TOK_PERCENT) => (Entity1, Role::None),
            (Entity0, TOK_NAME) => (Entity2, Role::GeneralEntityName),
            (Entity1, TOK_NAME) => (Entity7, Role::ParamEntityName),
            (Entity2, TOK_NAME) if word("SYSTEM") => (Entity4, Role::None),
            (Entity2, TOK_NAME) if word("PUBLIC") => (Entity3, Role::None),
            (Entity2 | Entity7, TOK_LITERAL) => (DeclClose, Role::EntityValue),
            (Entity3, TOK_LITERAL) => (Entity4, Role::EntityPublicId),
            (Entity4, TOK_LITERAL) => (Entity5, Role::None),
            (Entity5 | Entity10, TOK_DECL_CLOSE) => (InternalSubset, Role::None),
            (Entity5, TOK_NAME) if word("NDATA") => (Entity6, Role::None),
            (Entity6, TOK_NAME) => (DeclClose, Role::EntityNotationName),
            (Entity7, TOK_NAME) if word("SYSTEM") => (Entity9, Role::None),
            (Entity7, TOK_NAME) if word("PUBLIC") => (Entity8, Role::None),
            (Entity8, TOK_LITERAL) => (Entity9, Role::EntityPublicId),
            (Entity9, TOK_LITERAL) => (Entity10, Role::None),
            (Notation0 | Notation1 | Notation2 | Notation3 | Notation4, TOK_PROLOG_S) => {
                (self.state, Role::None)
            }
            (Notation0, TOK_NAME) => (Notation1, Role::None),
            (Notation1, TOK_NAME) if word("SYSTEM") => (Notation3, Role::None),
            (Notation1, TOK_NAME) if word("PUBLIC") => (Notation2, Role::None),
            (Notation2, TOK_LITERAL) => (Notation4, Role::NotationPublicId),
            (Notation3 | Notation4, TOK_LITERAL) => (DeclClose, Role::None),
            (Notation4, TOK_DECL_CLOSE) => (InternalSubset, Role::None),
            (
                Attlist0 | Attlist1 | Attlist2 | Attlist3 | Attlist4 | Attlist5 | Attlist6
                | Attlist7 | Attlist8 | Attlist9,
                TOK_PROLOG_S,
            ) => (self.state, Role::None),
            (Attlist0, _) if name => (Attlist1, Role::AttlistElementName),
            (Attlist1, TOK_DECL_CLOSE) => (InternalSubset, Role::None),
            (Attlist1, _) if name => (Attlist2, Role::AttributeName),
            (Attlist2, TOK_NAME) if word("CDATA") => (Attlist8, Role::AttributeTypeCdata),
            (Attlist2, TOK_NAME) if word("ID") => (Attlist8, Role::AttributeTypeId),
            (Attlist2, TOK_NAME)
                if [
                    "IDREF", "IDREFS", "ENTITY", "ENTITIES", "NMTOKEN", "NMTOKENS",
                ]
                .into_iter()
                .any(word) =>
            {
                (Attlist8, Role::None)
            }
            (Attlist2, TOK_NAME) if word("NOTATION") => (Attlist5, Role::None),
            (Attlist2, TOK_OPEN_PAREN) => (Attlist3, Role::None),
            (Attlist3, TOK_NMTOKEN | TOK_NAME | TOK_PREFIXED_NAME) => (Attlist4, Role::None),
            (Attlist4, TOK_CLOSE_PAREN) | (Attlist7, TOK_CLOSE_PAREN) => (Attlist8, Role::None),
            (Attlist4, TOK_OR) => (Attlist3, Role::None),
            (Attlist5, TOK_OPEN_PAREN) => (Attlist6, Role::None),
            (Attlist6, TOK_NAME) => (Attlist7, Role::None),
            (Attlist7, TOK_OR) => (Attlist6, Role::None),
            (Attlist8, TOK_POUND_NAME) if pound("IMPLIED") || pound("REQUIRED") => {
                (Attlist1, Role::NoDefault)
            }
            (Attlist8, TOK_POUND_NAME) if pound("FIXED") => (Attlist9, Role::None),
            (Attlist8 | Attlist9, TOK_LITERAL) => (Attlist1, Role::DefaultValue),
            (
                Element0 | Element1 | Element2 | Element3 | Element4 | Element5 | Element6
                | Element7,
                TOK_PROLOG_S,
            ) => (self.state, Role::None),
            (Element0, _) if name => (Element1, Role::None),
            (Element1, TOK_NAME) if word("EMPTY") || word("ANY") => (DeclClose, Role::None),
            (Element1, TOK_OPEN_PAREN) => {
                self.level = 1;
                (Element2, Role::GroupOpen)
            }
            (Element2, TOK_POUND_NAME) if pound("PCDATA") => (Element3, Role::None),
            (Element2 | Element6, TOK_OPEN_PAREN) => {
                self.level = if self.state == Element2 {
                    2
                } else {
                    self.level + 1
                };
                (Element6, Role::GroupOpen)
            }
            (
                Element2 | Element6,
                TOK_NAME | TOK_PREFIXED_NAME | TOK_NAME_QUESTION | TOK_NAME_ASTERISK
                | TOK_NAME_PLUS,
            ) => (Element7, Role::None),
            (Element3, TOK_CLOSE_PAREN | TOK_CLOSE_PAREN_ASTERISK) => (DeclClose, Role::None),
            (Element3 | Element5, TOK_OR) => (Element4, Role::None),
            (Element4, _) if name => (Element5, Role::None),
            (Element5, TOK_CLOSE_PAREN_ASTERISK) => (DeclClose, Role::None),
            (
                Element7,
                TOK_CLOSE_PAREN
                | TOK_CLOSE_PAREN_ASTERISK
                | TOK_CLOSE_PAREN_QUESTION
                | TOK_CLOSE_PAREN_PLUS,
            ) => {
                self.level -= 1;
                (
                    if self.level == 0 { DeclClose } else { Element7 },
                    Role::None,
                )
            }
            (Element7, TOK_COMMA) => (Element6, Role::GroupSequence),
            (Element7, TOK_OR) => (Element6, Role::GroupChoice),
            (DeclClose, TOK_PROLOG_S) => (DeclClose, Role::None),
            (DeclClose, TOK_DECL_CLOSE) => (InternalSubset, Role::None),
            (Error, _) => (Error, Role::None),
            _ => (Error, Role::Error),
        };
        self.state = to;
        role
    }
}

impl Scanner<'_> {
    /// `toAscii`: the ASCII character at `p`, none past `end` or for any other character.
    fn ascii(&self, p: usize, end: usize) -> Option<char> {
        (p < end && self.u[p].ch.is_ascii()).then(|| self.u[p].ch)
    }

    fn space(&self, p: usize, end: usize) -> bool {
        matches!(self.ascii(p, end), Some(' ' | '\r' | '\n' | '\t'))
    }

    /// `parsePseudoAttribute` from `p`: none at the end, else the name, its end, the value and
    /// where the next one starts; the unit at fault when it is not one.
    fn pseudo_attribute(
        &self,
        mut p: usize,
        end: usize,
    ) -> Result<Option<(usize, usize, usize, usize)>, usize> {
        if p == end {
            return Ok(None);
        }
        if !self.space(p, end) {
            return Err(p);
        }
        while self.space(p, end) {
            p += 1;
        }
        if p == end {
            return Ok(None);
        }
        let name = p;
        let name_end = loop {
            match self.ascii(p, end) {
                None => return Err(p),
                Some('=') => break p,
                Some(_) if self.space(p, end) => {
                    let name_end = p;
                    while self.space(p, end) {
                        p += 1;
                    }
                    if self.ascii(p, end) != Some('=') {
                        return Err(p);
                    }
                    break name_end;
                }
                Some(_) => p += 1,
            }
        };
        if p == name {
            return Err(p);
        }
        p += 1;
        while self.space(p, end) {
            p += 1;
        }
        let open = match self.ascii(p, end) {
            Some(c @ ('"' | '\'')) => c,
            _ => return Err(p),
        };
        p += 1;
        let value = p;
        loop {
            match self.ascii(p, end) {
                Some(c) if c == open => break,
                Some(c) if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') => p += 1,
                _ => return Err(p),
            }
        }
        Ok(Some((name, name_end, value, p + 1)))
    }

    /// `XmlParseXmlDecl` of the declaration `s..next`: the span of its encoding name and its
    /// standalone flag, or the unit at fault.
    #[allow(clippy::type_complexity)]
    fn xml_decl(
        &self,
        s: usize,
        next: usize,
    ) -> Result<(Option<(usize, usize)>, Option<bool>), usize> {
        let end = next - 2;
        let Some((name, name_end, _, mut p)) = self.pseudo_attribute(s + 5, end)? else {
            return Err(s + 5);
        };
        if !self.name_matches(name, name_end, "version") {
            return Err(name);
        }
        let Some((mut name, mut name_end, mut value, after)) = self.pseudo_attribute(p, end)?
        else {
            return Ok((None, None));
        };
        p = after;
        let mut encoding = None;
        if self.name_matches(name, name_end, "encoding") {
            if !self
                .ascii(value, end)
                .is_some_and(|c| c.is_ascii_alphabetic())
            {
                return Err(value);
            }
            encoding = Some((value, p - 1));
            let Some(attribute) = self.pseudo_attribute(p, end)? else {
                return Ok((encoding, None));
            };
            (name, name_end, value, p) = attribute;
        }
        if !self.name_matches(name, name_end, "standalone") {
            return Err(name);
        }
        let standalone = if self.name_matches(value, p - 1, "yes") {
            true
        } else if self.name_matches(value, p - 1, "no") {
            false
        } else {
            return Err(value);
        };
        while self.space(p, end) {
            p += 1;
        }
        if p != end {
            return Err(p);
        }
        Ok((encoding, Some(standalone)))
    }
}

/// A general entity the internal subset declares.
struct Entity {
    /// The replacement text, none for an external entity.
    text: Option<Rc<[Unit]>>,
    /// The replacement text's length in UTF-8, what expanding it costs.
    bytes: usize,
    /// Declared with `NDATA`.
    notation: bool,
    /// Being expanded.
    open: bool,
}

/// A default an `ATTLIST` declares (`DEFAULT_ATTRIBUTE`).
#[derive(Clone)]
struct DefaultAttribute {
    id: String,
    value: Option<String>,
    cdata: bool,
}

#[derive(Default)]
struct ElementType {
    prefix: Option<String>,
    defaults: Vec<DefaultAttribute>,
}

/// A namespace prefix; none is the default namespace.
type Prefix = Option<String>;

/// `ATTRIBUTE_ID`.
struct AttributeId {
    prefix: Option<Prefix>,
    xmlns: bool,
    maybe_tokenized: bool,
}

/// An element whose end tag has not come yet.
struct Tag {
    raw: String,
    bindings: Vec<Prefix>,
}

/// ElementTree's `TreeBuilder` with comments and processing instructions left out.
#[derive(Default)]
struct Builder {
    open: Vec<Element>,
    root: Option<Element>,
    data: Option<String>,
    tail: bool,
}

impl Builder {
    fn data(&mut self) -> &mut String {
        self.data.get_or_insert_with(String::new)
    }

    fn flush(&mut self) {
        let Some(data) = self.data.take() else {
            return;
        };
        let last = if self.tail {
            match self.open.last_mut() {
                Some(parent) => parent.children.last_mut(),
                None => self.root.as_mut(),
            }
        } else {
            self.open.last_mut()
        };
        if let Some(last) = last {
            if self.tail {
                last.tail = Some(data);
            } else {
                last.text = Some(data);
            }
        }
    }

    fn start(&mut self, tag: String, attrib: Vec<(String, String)>, at: (usize, usize)) {
        self.flush();
        self.open.push(Element {
            tag,
            attrib,
            text: None,
            tail: None,
            children: Vec::new(),
            line: at.0,
            column: at.1,
        });
        self.tail = false;
    }

    fn end(&mut self) {
        self.flush();
        if let Some(element) = self.open.pop() {
            match self.open.last_mut() {
                Some(parent) => parent.children.push(element),
                None => self.root = Some(element),
            }
        }
        self.tail = true;
    }
}

/// How deep entity references may nest here; expat holds no such bound, so a deeper document
/// is not read rather than read differently.
const DEPTH_BOUND: usize = 128;

/// What an entity reference in an attribute value or in content comes to.
enum Reference {
    Undefined,
    Open,
    Binary,
    External,
    Text(Rc<[Unit]>, usize),
}

/// One parse: the document's units, expat's parser state and the tree being built.
struct Parser<'b> {
    bytes: &'b [u8],
    doc: Rc<[Unit]>,
    offsets: Vec<usize>,
    encoding: Encoding,
    /// The text came as a `str`: the declaration's encoding is not read.
    protocol: bool,
    /// `m_eventPtr`, a unit of the document.
    event: usize,
    /// The unit, line and column the last position was counted to.
    cursor: Cell<(usize, usize, usize)>,
    general: HashMap<String, Entity>,
    has_param_entity_refs: bool,
    standalone: bool,
    keep_processing: bool,
    element_types: HashMap<String, ElementType>,
    attribute_ids: HashMap<String, AttributeId>,
    bindings: HashMap<Prefix, Vec<Option<String>>>,
    tags: Vec<Tag>,
    tree: Builder,
    expanded: usize,
    depth: usize,
    prolog: Prolog,
    connectors: Vec<u8>,
    decl_entity: Option<String>,
    decl_element: String,
    decl_attribute: String,
    decl_cdata: bool,
    decl_id: bool,
}

impl<'b> Parser<'b> {
    fn run(bytes: &'b [u8], protocol: bool) -> Result<Element, XmlError> {
        let mut units = Vec::with_capacity(bytes.len());
        let mut offsets = Vec::with_capacity(bytes.len());
        decode(bytes, 0, Encoding::Utf8, &mut units, &mut offsets);
        let mut parser = Parser {
            bytes,
            doc: units.into(),
            offsets,
            encoding: Encoding::Utf8,
            protocol,
            event: 0,
            cursor: Cell::new((0, 0, 0)),
            general: HashMap::new(),
            has_param_entity_refs: false,
            standalone: false,
            keep_processing: true,
            element_types: HashMap::new(),
            attribute_ids: HashMap::new(),
            bindings: HashMap::from([(
                Some("xml".to_owned()),
                vec![Some(XML_NAMESPACE.to_owned())],
            )]),
            tags: Vec::new(),
            tree: Builder::default(),
            expanded: 0,
            depth: 0,
            prolog: Prolog {
                state: State::Prolog0,
                level: 0,
            },
            connectors: Vec::new(),
            decl_entity: None,
            decl_element: String::new(),
            decl_attribute: String::new(),
            decl_cdata: false,
            decl_id: false,
        };
        // initScan: what the first bytes say of the encoding.
        let utf16 = || XmlError::Unsupported("a byte stream in UTF-16".to_owned());
        let start = match bytes {
            [0x00 | 0x3c | 0xfe | 0xff | 0xef] | [0xef, 0xbb] => {
                return Err(parser.fail(ERROR_UNCLOSED_TOKEN));
            }
            [0xfe, 0xff, ..] | [0xff, 0xfe, ..] => return Err(utf16()),
            [0xef, 0xbb, 0xbf, ..] => 1,
            [0xef, 0xbb, ..] => 0,
            [0, _, ..] | [_, 0, ..] => return Err(utf16()),
            _ => 0,
        };
        parser.prolog(start)?;
        parser.tree.root.take().ok_or_else(|| {
            XmlError::Unsupported("a document that ended without its root".to_owned())
        })
    }

    /// `XML_GetCurrentLineNumber` and `XML_GetCurrentColumnNumber` at document unit `to`.
    fn position(&self, to: usize) -> (usize, usize) {
        let (mut at, mut line, mut column) = self.cursor.get();
        if to < at {
            (at, line, column) = (0, 0, 0);
        }
        while at < to {
            match self.doc[at].bt {
                Bt::Lf => {
                    line += 1;
                    column = 0;
                }
                Bt::Cr => {
                    line += 1;
                    column = 0;
                    if at + 1 < to && self.doc[at + 1].bt == Bt::Lf {
                        at += 1;
                    }
                }
                _ => column += self.columns(at),
            }
            at += 1;
        }
        self.cursor.set((at, line, column));
        (line + 1, column)
    }

    /// The columns document unit `at` counts for: expat counts in the encoding it holds when
    /// asked, so once a declaration switched to a one-byte encoding, a byte order mark read
    /// before the switch counts each of its three bytes.
    fn columns(&self, at: usize) -> usize {
        if self.encoding == Encoding::Utf8 {
            return 1;
        }
        let end = self
            .offsets
            .get(at + 1)
            .copied()
            .unwrap_or(self.bytes.len());
        end - self.offsets[at]
    }

    fn error(&self, code: u32, what: &str) -> XmlError {
        let (line, column) = self.position(self.event);
        XmlError::Parse(ParseError {
            code,
            line,
            column,
            message: format!("{what}: line {line}, column {column}"),
        })
    }

    /// expat's error `code` at the event position.
    fn fail(&self, code: u32) -> XmlError {
        self.error(code, error_string(code))
    }

    /// ElementTree's own error for a reference expat leaves to its default handler.
    fn undefined(&self, reference: String) -> XmlError {
        if reference.len() > 100 && !reference.is_char_boundary(100) {
            return XmlError::Unsupported("an entity reference cut inside a character".to_owned());
        }
        let shown = &reference[..reference.len().min(100)];
        self.error(ERROR_UNDEFINED_ENTITY, &format!("undefined entity {shown}"))
    }

    fn unexpected(&self) -> XmlError {
        XmlError::Unsupported("a token expat reports as an unexpected parser state".to_owned())
    }

    /// Counts an entity's expansion against the bound past which expat's amplification limit
    /// may apply.
    fn expand(&mut self, bytes: usize) -> Result<(), XmlError> {
        self.expanded += bytes;
        self.depth += 1;
        if self.bytes.len() + self.expanded > EXPANSION_BOUND || self.depth > DEPTH_BOUND {
            return Err(XmlError::Unsupported(
                "entity expansion past the bound this reader models".to_owned(),
            ));
        }
        Ok(())
    }

    fn reference(&self, name: &str) -> Reference {
        match self.general.get(name) {
            None => Reference::Undefined,
            Some(entity) if entity.open => Reference::Open,
            Some(entity) if entity.notation => Reference::Binary,
            Some(Entity { text: None, .. }) => Reference::External,
            Some(Entity {
                text: Some(text),
                bytes,
                ..
            }) => Reference::Text(Rc::clone(text), *bytes),
        }
    }

    fn set_open(&mut self, name: &str, open: bool) {
        if let Some(entity) = self.general.get_mut(name) {
            entity.open = open;
        }
    }

    fn checks_entities(&self) -> bool {
        !self.has_param_entity_refs || self.standalone
    }

    fn prolog(&mut self, mut s: usize) -> Result<(), XmlError> {
        loop {
            let doc = Rc::clone(&self.doc);
            let sc = Scanner { u: &doc };
            let end = doc.len();
            let (mut code, mut next) = sc.prolog_tok(s, end)?;
            self.event = s;
            if code <= 0 {
                match code {
                    TOK_INVALID => {
                        self.event = next;
                        return Err(self.fail(ERROR_INVALID_TOKEN));
                    }
                    TOK_PARTIAL => return Err(self.fail(ERROR_UNCLOSED_TOKEN)),
                    TOK_PARTIAL_CHAR => return Err(self.fail(ERROR_PARTIAL_CHAR)),
                    TOK_NONE => return Err(self.fail(ERROR_NO_ELEMENTS)),
                    _ if code == -TOK_PROLOG_S => code = TOK_PROLOG_S,
                    _ => {
                        code = -code;
                        next = end;
                    }
                }
            }
            let role = self.prolog.role(&sc, code, s, next);
            match role {
                Role::None => {}
                Role::Error => {
                    return Err(self.fail(match code {
                        TOK_PARAM_ENTITY_REF => ERROR_PARAM_ENTITY_REF,
                        TOK_XML_DECL => ERROR_MISPLACED_XML_PI,
                        _ => ERROR_SYNTAX,
                    }));
                }
                Role::XmlDecl => self.xml_decl(&sc, s, next)?,
                Role::InstanceStart => {
                    let doc = Rc::clone(&self.doc);
                    return self.content(&doc, true, 0, s);
                }
                Role::DoctypePublicId => {
                    self.has_param_entity_refs = true;
                    self.decl_entity = None;
                    self.public_id(&sc, s, next)?;
                }
                Role::EntityPublicId | Role::NotationPublicId => self.public_id(&sc, s, next)?,
                Role::DoctypeSystemId => {
                    self.has_param_entity_refs = true;
                    self.decl_entity = None;
                }
                Role::GeneralEntityName => {
                    let name = sc.text(s, next);
                    self.decl_entity = None;
                    if sc.predefined(s, next).is_none()
                        && self.keep_processing
                        && !self.general.contains_key(&name)
                    {
                        self.general.insert(
                            name.clone(),
                            Entity {
                                text: None,
                                bytes: 0,
                                notation: false,
                                open: false,
                            },
                        );
                        self.decl_entity = Some(name);
                    }
                }
                Role::ParamEntityName => self.decl_entity = None,
                Role::EntityValue => {
                    if self.keep_processing {
                        let text = self.entity_value(&sc, s + 1, next - 1)?;
                        if let Some(name) = &self.decl_entity {
                            if let Some(entity) = self.general.get_mut(name) {
                                entity.bytes = text.len();
                                entity.text = Some(internal_units(&text).into());
                            }
                        }
                    }
                }
                Role::EntityNotationName => {
                    if self.keep_processing {
                        if let Some(name) = &self.decl_entity {
                            if let Some(entity) = self.general.get_mut(name) {
                                entity.notation = true;
                            }
                        }
                    }
                }
                Role::AttlistElementName => {
                    self.decl_element = sc.text(s, next);
                    self.element_type(&self.decl_element.clone());
                }
                Role::AttributeName => {
                    self.decl_attribute = sc.text(s, next);
                    self.attribute_id(&self.decl_attribute.clone());
                    self.decl_cdata = false;
                    self.decl_id = false;
                }
                Role::AttributeTypeCdata => self.decl_cdata = true,
                Role::AttributeTypeId => self.decl_id = true,
                Role::NoDefault => {
                    if self.keep_processing {
                        self.define_attribute(None);
                    }
                }
                Role::DefaultValue => {
                    if self.keep_processing {
                        let value =
                            self.attribute_value(&doc, true, self.decl_cdata, s + 1, next - 1)?;
                        self.define_attribute(Some(value));
                    }
                }
                Role::GroupOpen => {
                    let level = self.prolog.level;
                    if self.connectors.len() <= level {
                        self.connectors.resize(level + 1, 0);
                    }
                    self.connectors[level] = 0;
                }
                Role::GroupSequence | Role::GroupChoice => {
                    // A group joins its members with one connector, never both.
                    let (refused, mine) = if role == Role::GroupSequence {
                        (b'|', b',')
                    } else {
                        (b',', b'|')
                    };
                    let level = self.prolog.level;
                    if self.connectors.len() <= level {
                        self.connectors.resize(level + 1, 0);
                    }
                    if self.connectors[level] == refused {
                        return Err(self.fail(ERROR_SYNTAX));
                    }
                    self.connectors[level] = mine;
                }
                Role::ParamEntityRef => {
                    self.has_param_entity_refs = true;
                    self.keep_processing = self.standalone;
                }
            }
            s = next;
        }
    }

    fn public_id(&mut self, sc: &Scanner, s: usize, next: usize) -> Result<(), XmlError> {
        match sc.public_id_fault(s, next) {
            Some(fault) => {
                self.event = fault;
                Err(self.fail(ERROR_PUBLICID))
            }
            None => Ok(()),
        }
    }

    /// `processXmlDecl`.
    fn xml_decl(&mut self, sc: &Scanner, s: usize, next: usize) -> Result<(), XmlError> {
        let (encoding, standalone) = match sc.xml_decl(s, next) {
            Ok(decl) => decl,
            Err(fault) => {
                self.event = fault;
                return Err(self.fail(ERROR_XML_DECL));
            }
        };
        if standalone == Some(true) {
            self.standalone = true;
        }
        let Some((start, end)) = encoding.filter(|_| !self.protocol) else {
            return Ok(());
        };
        let name = sc.text(start, end).to_ascii_uppercase();
        let encoding = match name.as_str() {
            "UTF-8" => Encoding::Utf8,
            "ISO-8859-1" => Encoding::Latin1,
            "US-ASCII" => Encoding::Ascii,
            "UTF-16" | "UTF-16BE" | "UTF-16LE" => {
                self.event = start;
                return Err(self.fail(ERROR_INCORRECT_ENCODING));
            }
            _ => {
                return Err(XmlError::Unsupported(format!(
                    "the encoding {name}, which expat leaves to Python's codecs"
                )))
            }
        };
        if encoding != self.encoding {
            self.encoding = encoding;
            let from = self.offsets.get(next).copied().unwrap_or(self.bytes.len());
            let mut units = self.doc[..next].to_vec();
            self.offsets.truncate(next);
            decode(
                &self.bytes[from..],
                from,
                encoding,
                &mut units,
                &mut self.offsets,
            );
            self.doc = units.into();
            self.cursor.set((0, 0, 0));
        }
        Ok(())
    }

    fn element_type(&mut self, name: &str) {
        if !self.element_types.contains_key(name) {
            let prefix = name.find(':').map(|colon| name[..colon].to_owned());
            self.element_types.insert(
                name.to_owned(),
                ElementType {
                    prefix,
                    defaults: Vec::new(),
                },
            );
        }
    }

    /// `getAttributeId`.
    fn attribute_id(&mut self, name: &str) {
        if self.attribute_ids.contains_key(name) {
            return;
        }
        let (prefix, xmlns) = if name == "xmlns" {
            (Some(None), true)
        } else if let Some(prefix) = name.strip_prefix("xmlns:") {
            (Some(Some(prefix.to_owned())), true)
        } else {
            (
                name.find(':').map(|colon| Some(name[..colon].to_owned())),
                false,
            )
        };
        self.attribute_ids.insert(
            name.to_owned(),
            AttributeId {
                prefix,
                xmlns,
                maybe_tokenized: false,
            },
        );
    }

    /// `defineAttribute` for the declaration being read.
    fn define_attribute(&mut self, value: Option<String>) {
        let id = self.decl_attribute.clone();
        let cdata = self.decl_cdata;
        let is_id = value.is_none() && self.decl_id;
        let Some(element) = self.element_types.get_mut(&self.decl_element) else {
            return;
        };
        if (value.is_some() || is_id) && element.defaults.iter().any(|d| d.id == id) {
            return;
        }
        element.defaults.push(DefaultAttribute {
            id: id.clone(),
            value,
            cdata,
        });
        if !cdata {
            if let Some(attribute) = self.attribute_ids.get_mut(&id) {
                attribute.maybe_tokenized = true;
            }
        }
    }

    /// `storeEntityValue` of a literal's text.
    fn entity_value(&mut self, sc: &Scanner, mut p: usize, end: usize) -> Result<String, XmlError> {
        let mut text = String::new();
        loop {
            let (code, mut next) = sc.entity_value_tok(p, end)?;
            match code {
                TOK_NONE => return Ok(text),
                TOK_PARAM_ENTITY_REF => {
                    self.event = p;
                    return Err(self.fail(ERROR_PARAM_ENTITY_REF));
                }
                TOK_ENTITY_REF | TOK_DATA_CHARS => text.push_str(&sc.text(p, next)),
                TOK_TRAILING_CR | TOK_DATA_NEWLINE => {
                    if code == TOK_TRAILING_CR {
                        next = p + 1;
                    }
                    text.push('\n');
                }
                TOK_CHAR_REF => match sc.char_ref(p) {
                    Some(c) => text.push(c),
                    None => {
                        self.event = p;
                        return Err(self.fail(ERROR_BAD_CHAR_REF));
                    }
                },
                TOK_PARTIAL => {
                    self.event = p;
                    return Err(self.fail(ERROR_INVALID_TOKEN));
                }
                TOK_INVALID => {
                    self.event = next;
                    return Err(self.fail(ERROR_INVALID_TOKEN));
                }
                _ => return Err(self.unexpected()),
            }
            p = next;
        }
    }

    /// `storeAttributeValue`: the value of `start..end`, normalized as its type says.
    fn attribute_value(
        &mut self,
        u: &[Unit],
        doc: bool,
        cdata: bool,
        start: usize,
        end: usize,
    ) -> Result<String, XmlError> {
        let mut value = String::new();
        self.append_attribute_value(u, doc, cdata, start, end, &mut value)?;
        if !cdata && value.ends_with(' ') {
            value.pop();
        }
        Ok(value)
    }

    /// `appendAttributeValue`.
    fn append_attribute_value(
        &mut self,
        u: &[Unit],
        doc: bool,
        cdata: bool,
        mut p: usize,
        end: usize,
        value: &mut String,
    ) -> Result<(), XmlError> {
        let sc = Scanner { u };
        loop {
            let (code, mut next) = sc.attribute_value_tok(p, end)?;
            let at_space = value.is_empty() || value.ends_with(' ');
            match code {
                TOK_NONE => return Ok(()),
                TOK_INVALID | TOK_PARTIAL => {
                    if doc {
                        self.event = if code == TOK_INVALID { next } else { p };
                    }
                    return Err(self.fail(ERROR_INVALID_TOKEN));
                }
                TOK_CHAR_REF => match sc.char_ref(p) {
                    Some(' ') if !cdata && at_space => {}
                    Some(c) => value.push(c),
                    None => {
                        if doc {
                            self.event = p;
                        }
                        return Err(self.fail(ERROR_BAD_CHAR_REF));
                    }
                },
                TOK_DATA_CHARS => value.extend(u[p..next].iter().map(|unit| unit.ch)),
                TOK_TRAILING_CR | TOK_ATTRIBUTE_VALUE_S | TOK_DATA_NEWLINE => {
                    if code == TOK_TRAILING_CR {
                        next = p + 1;
                    }
                    if cdata || !at_space {
                        value.push(' ');
                    }
                }
                TOK_ENTITY_REF => {
                    if let Some(c) = sc.predefined(p + 1, next - 1) {
                        value.push(c);
                    } else {
                        let name = sc.text(p + 1, next - 1);
                        let code = match self.reference(&name) {
                            Reference::Undefined if self.checks_entities() => {
                                ERROR_UNDEFINED_ENTITY
                            }
                            Reference::Undefined => 0,
                            Reference::Open => ERROR_RECURSIVE_ENTITY_REF,
                            Reference::Binary => ERROR_BINARY_ENTITY_REF,
                            Reference::External => ERROR_ATTRIBUTE_EXTERNAL_ENTITY_REF,
                            Reference::Text(text, bytes) => {
                                self.expand(bytes)?;
                                self.set_open(&name, true);
                                self.append_attribute_value(
                                    &text,
                                    false,
                                    cdata,
                                    0,
                                    text.len(),
                                    value,
                                )?;
                                self.set_open(&name, false);
                                self.depth -= 1;
                                0
                            }
                        };
                        if code != 0 {
                            if doc && code != ERROR_UNDEFINED_ENTITY {
                                self.event = p;
                            }
                            return Err(self.fail(code));
                        }
                    }
                }
                _ => return Err(self.unexpected()),
            }
            p = next;
        }
    }

    /// `doContent` over `u` from `s`: the document's when `doc`, else an entity's text expanded
    /// at tag level `start_level`.
    fn content(
        &mut self,
        u: &[Unit],
        doc: bool,
        start_level: usize,
        mut s: usize,
    ) -> Result<(), XmlError> {
        let sc = Scanner { u };
        let end = u.len();
        if doc {
            self.event = s;
        }
        loop {
            let (code, mut next) = sc.content_tok(s, end)?;
            match code {
                TOK_TRAILING_CR | TOK_TRAILING_RSQB => {
                    if code == TOK_TRAILING_CR {
                        self.tree.data().push('\n');
                    } else {
                        self.tree
                            .data()
                            .extend(u[s..end].iter().map(|unit| unit.ch));
                        if doc {
                            self.event = end;
                        }
                    }
                    if start_level == 0 {
                        return Err(self.fail(ERROR_NO_ELEMENTS));
                    }
                    if self.tags.len() != start_level {
                        return Err(self.fail(ERROR_ASYNC_ENTITY));
                    }
                    return Ok(());
                }
                TOK_NONE => {
                    if start_level == 0 {
                        return Err(self.fail(ERROR_NO_ELEMENTS));
                    }
                    if self.tags.len() != start_level {
                        return Err(self.fail(ERROR_ASYNC_ENTITY));
                    }
                    return Ok(());
                }
                TOK_INVALID => {
                    if doc {
                        self.event = next;
                    }
                    return Err(self.fail(ERROR_INVALID_TOKEN));
                }
                TOK_PARTIAL => return Err(self.fail(ERROR_UNCLOSED_TOKEN)),
                TOK_PARTIAL_CHAR => return Err(self.fail(ERROR_PARTIAL_CHAR)),
                TOK_ENTITY_REF => self.entity_ref(&sc, s, next)?,
                TOK_START_TAG_NO_ATTS | TOK_START_TAG_WITH_ATTS => {
                    self.start_tag(&sc, doc, s, false)?
                }
                TOK_EMPTY_ELEMENT_NO_ATTS | TOK_EMPTY_ELEMENT_WITH_ATTS => {
                    self.start_tag(&sc, doc, s, true)?;
                    if self.tags.is_empty() {
                        return self.epilog(u, next);
                    }
                }
                TOK_END_TAG => {
                    if self.tags.len() == start_level {
                        return Err(self.fail(ERROR_ASYNC_ENTITY));
                    }
                    let raw = sc.text(s + 2, s + 2 + sc.name_length(s + 2));
                    if self.tags.last().is_some_and(|tag| tag.raw != raw) {
                        if doc {
                            self.event = s + 2;
                        }
                        return Err(self.fail(ERROR_TAG_MISMATCH));
                    }
                    if let Some(tag) = self.tags.pop() {
                        self.tree.end();
                        self.unbind(tag.bindings);
                    }
                    if self.tags.is_empty() {
                        return self.epilog(u, next);
                    }
                }
                TOK_CHAR_REF => match sc.char_ref(s) {
                    Some(c) => self.tree.data().push(c),
                    None => return Err(self.fail(ERROR_BAD_CHAR_REF)),
                },
                TOK_XML_DECL => return Err(self.fail(ERROR_MISPLACED_XML_PI)),
                TOK_DATA_NEWLINE => self.tree.data().push('\n'),
                TOK_CDATA_SECT_OPEN => next = self.cdata_section(&sc, doc, next)?,
                TOK_DATA_CHARS => self
                    .tree
                    .data()
                    .extend(u[s..next].iter().map(|unit| unit.ch)),
                _ => {}
            }
            s = next;
            if doc {
                self.event = s;
            }
        }
    }

    fn entity_ref(&mut self, sc: &Scanner, s: usize, next: usize) -> Result<(), XmlError> {
        if let Some(c) = sc.predefined(s + 1, next - 1) {
            self.tree.data().push(c);
            return Ok(());
        }
        let name = sc.text(s + 1, next - 1);
        match self.reference(&name) {
            Reference::Undefined if self.checks_entities() => {
                Err(self.fail(ERROR_UNDEFINED_ENTITY))
            }
            Reference::Undefined | Reference::External => Err(self.undefined(sc.text(s, next))),
            Reference::Open => Err(self.fail(ERROR_RECURSIVE_ENTITY_REF)),
            Reference::Binary => Err(self.fail(ERROR_BINARY_ENTITY_REF)),
            Reference::Text(text, bytes) => {
                self.expand(bytes)?;
                self.set_open(&name, true);
                let level = self.tags.len();
                self.content(&text, false, level, 0)?;
                self.set_open(&name, false);
                self.depth -= 1;
                Ok(())
            }
        }
    }

    fn start_tag(
        &mut self,
        sc: &Scanner,
        doc: bool,
        s: usize,
        empty: bool,
    ) -> Result<(), XmlError> {
        let raw = sc.text(s + 1, s + 1 + sc.name_length(s + 1));
        let mut bindings = Vec::new();
        let (tag, attrib) = self.store_atts(sc, doc, s, &raw, &mut bindings)?;
        let at = self.position(self.event);
        self.tree.start(tag, attrib, at);
        if empty {
            self.tree.end();
            self.unbind(bindings);
        } else {
            self.tags.push(Tag { raw, bindings });
        }
        Ok(())
    }

    fn binding(&self, prefix: &Prefix) -> Option<String> {
        self.bindings.get(prefix)?.last()?.clone()
    }

    fn unbind(&mut self, bindings: Vec<Prefix>) {
        for prefix in bindings {
            if let Some(stack) = self.bindings.get_mut(&prefix) {
                stack.pop();
            }
        }
    }

    /// `addBinding`.
    fn bind(
        &mut self,
        prefix: Prefix,
        uri: &str,
        bindings: &mut Vec<Prefix>,
    ) -> Result<(), XmlError> {
        if uri.is_empty() && prefix.is_some() {
            return Err(self.fail(ERROR_UNDECLARING_PREFIX));
        }
        let must_be_xml = match prefix.as_deref() {
            Some("xmlns") => return Err(self.fail(ERROR_RESERVED_PREFIX_XMLNS)),
            Some("xml") => true,
            _ => false,
        };
        // ElementTree's namespace separator is no URI character, so expat refuses it in one.
        if uri.contains('}') {
            return Err(self.fail(ERROR_SYNTAX));
        }
        let is_xml = uri == XML_NAMESPACE;
        if must_be_xml != is_xml {
            return Err(self.fail(if must_be_xml {
                ERROR_RESERVED_PREFIX_XML
            } else {
                ERROR_RESERVED_NAMESPACE_URI
            }));
        }
        if uri == XMLNS_NAMESPACE {
            return Err(self.fail(ERROR_RESERVED_NAMESPACE_URI));
        }
        let uri = (!uri.is_empty()).then(|| uri.to_owned());
        self.bindings.entry(prefix.clone()).or_default().push(uri);
        bindings.push(prefix);
        Ok(())
    }

    /// `storeAtts`: the element's tag and attributes as ElementTree names them.
    #[allow(clippy::type_complexity)]
    fn store_atts(
        &mut self,
        sc: &Scanner,
        doc: bool,
        s: usize,
        name: &str,
        bindings: &mut Vec<Prefix>,
    ) -> Result<(String, Vec<(String, String)>), XmlError> {
        self.element_type(name);
        let mut specified = HashSet::new();
        let mut atts = Vec::new();
        for (at, value_start, value_end) in sc.attributes(s) {
            let att = sc.text(at, at + sc.name_length(at));
            self.attribute_id(&att);
            if !specified.insert(att.clone()) {
                if doc {
                    self.event = at;
                }
                return Err(self.fail(ERROR_DUPLICATE_ATTRIBUTE));
            }
            let cdata = !self.attribute_ids[&att].maybe_tokenized
                || self.element_types[name]
                    .defaults
                    .iter()
                    .find(|d| d.id == att)
                    .is_none_or(|d| d.cdata);
            let value = self.attribute_value(sc.u, doc, cdata, value_start, value_end)?;
            self.place(att, value, bindings, &mut atts)?;
        }
        for default in self.element_types[name].defaults.clone() {
            if specified.contains(&default.id) {
                continue;
            }
            if let Some(value) = default.value {
                if !self.attribute_ids[&default.id].xmlns {
                    specified.insert(default.id.clone());
                }
                self.place(default.id, value, bindings, &mut atts)?;
            }
        }
        let mut expanded = HashSet::new();
        let mut attrib = Vec::with_capacity(atts.len());
        for (att, value) in atts {
            let Some(Some(prefix)) = &self.attribute_ids[&att].prefix else {
                attrib.push((att, value));
                continue;
            };
            let Some(uri) = self.binding(&Some(prefix.clone())) else {
                return Err(self.fail(ERROR_UNBOUND_PREFIX));
            };
            let key = format!("{{{uri}}}{}", &att[prefix.len() + 1..]);
            if !expanded.insert(key.clone()) {
                return Err(self.fail(ERROR_DUPLICATE_ATTRIBUTE));
            }
            attrib.push((key, value));
        }
        let tag = match self.element_types[name].prefix.clone() {
            Some(prefix) => {
                let local = &name[prefix.len() + 1..];
                let Some(uri) = self.binding(&Some(prefix)) else {
                    return Err(self.fail(ERROR_UNBOUND_PREFIX));
                };
                format!("{{{uri}}}{local}")
            }
            None => match self.binding(&None) {
                Some(uri) => format!("{{{uri}}}{name}"),
                None => name.to_owned(),
            },
        };
        Ok((tag, attrib))
    }

    /// An attribute's place: a namespace declaration binds its prefix, any other is kept.
    fn place(
        &mut self,
        att: String,
        value: String,
        bindings: &mut Vec<Prefix>,
        atts: &mut Vec<(String, String)>,
    ) -> Result<(), XmlError> {
        let id = &self.attribute_ids[&att];
        match (&id.prefix, id.xmlns) {
            (Some(prefix), true) => {
                let prefix = prefix.clone();
                self.bind(prefix, &value, bindings)
            }
            _ => {
                atts.push((att, value));
                Ok(())
            }
        }
    }

    /// `doCdataSection` from just after `<![CDATA[`: where the section ends.
    fn cdata_section(&mut self, sc: &Scanner, doc: bool, mut s: usize) -> Result<usize, XmlError> {
        let end = sc.u.len();
        if doc {
            self.event = s;
        }
        loop {
            let (code, next) = sc.cdata_section_tok(s, end)?;
            match code {
                TOK_CDATA_SECT_CLOSE => return Ok(next),
                TOK_DATA_NEWLINE => self.tree.data().push('\n'),
                TOK_DATA_CHARS => self
                    .tree
                    .data()
                    .extend(sc.u[s..next].iter().map(|unit| unit.ch)),
                TOK_INVALID => {
                    if doc {
                        self.event = next;
                    }
                    return Err(self.fail(ERROR_INVALID_TOKEN));
                }
                TOK_PARTIAL_CHAR => return Err(self.fail(ERROR_PARTIAL_CHAR)),
                TOK_PARTIAL | TOK_NONE => return Err(self.fail(ERROR_UNCLOSED_CDATA_SECTION)),
                _ => return Err(self.unexpected()),
            }
            s = next;
            if doc {
                self.event = s;
            }
        }
    }

    /// `epilogProcessor` from the end of the root element.
    fn epilog(&mut self, u: &[Unit], mut s: usize) -> Result<(), XmlError> {
        let sc = Scanner { u };
        self.event = s;
        loop {
            let (code, next) = sc.prolog_tok(s, u.len())?;
            match code {
                TOK_NONE => return Ok(()),
                _ if code == -TOK_PROLOG_S => return Ok(()),
                TOK_PROLOG_S | TOK_PI | TOK_COMMENT => {}
                TOK_INVALID => {
                    self.event = next;
                    return Err(self.fail(ERROR_INVALID_TOKEN));
                }
                TOK_PARTIAL => return Err(self.fail(ERROR_UNCLOSED_TOKEN)),
                TOK_PARTIAL_CHAR => return Err(self.fail(ERROR_PARTIAL_CHAR)),
                _ => return Err(self.fail(ERROR_JUNK_AFTER_DOC_ELEMENT)),
            }
            s = next;
            self.event = s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    enum Input {
        S(&'static str),
        B(&'static [u8]),
    }
    use Input::{B, S};

    fn quote(text: &str) -> String {
        let mut out = String::from('"');
        for c in text.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                ' '..='~' => out.push(c),
                _ => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            }
        }
        out.push('"');
        out
    }

    fn dump(element: &Element) -> String {
        let attrib: Vec<String> = element
            .attrib
            .iter()
            .map(|(key, value)| format!("{}={}", quote(key), quote(value)))
            .collect();
        let optional = |text: &Option<String>| text.as_deref().map_or("-".to_owned(), quote);
        let children: Vec<String> = element.children.iter().map(dump).collect();
        format!(
            "{}[{}] {} {} {}:{} ({})",
            quote(&element.tag),
            attrib.join(" "),
            optional(&element.text),
            optional(&element.tail),
            element.line,
            element.column,
            children.join(" ")
        )
    }

    fn outcome(input: &Input) -> String {
        let read = match input {
            S(text) => fromstring(text),
            B(bytes) => parse(bytes),
        };
        match read {
            Ok(root) => dump(&root),
            Err(XmlError::Parse(e)) => format!("{} {}", e.code, e.message()),
            Err(XmlError::Unsupported(_)) => "unsupported".to_owned(),
        }
    }

    /// Each document with the tree or the ParseError CPython 3.12 over expat 2.6 gives for it
    /// (the tree's positions are the ones pyexpat reports at each start tag); a document this
    /// reader refuses to model is `unsupported`.
    const CPYTHON: &[(Input, &str)] = &[
        (
            S("<a x='1'>t<b/>u</a>"),
            r#""a"["x"="1"] "t" - 1:0 ("b"[] - "u" 1:10 ())"#,
        ),
        (
            S("<r xmlns=\"urn:d\" xmlns:p=\"urn:p\"><p:c p:x=\"1\" y=\"2\"/><d/></r>"),
            r#""{urn:d}r"[] - - 1:0 ("{urn:p}c"["{urn:p}x"="1" "y"="2"] - - 1:33 () "{urn:d}d"[] - - 1:53 ())"#,
        ),
        (
            S("<a xml:lang=\"en\"/>"),
            r#""a"["{http://www.w3.org/XML/1998/namespace}lang"="en"] - - 1:0 ()"#,
        ),
        (
            S("<a xmlns=\"u\"><b xmlns=\"\"><c/></b><d/></a>"),
            r#""{u}a"[] - - 1:0 ("b"[] - - 1:13 ("c"[] - - 1:25 ()) "{u}d"[] - - 1:33 ())"#,
        ),
        (
            S("<a>x<!--c-->y<?p d?>z<b/>t<!--q-->u</a>"),
            r#""a"[] "xyz" - 1:0 ("b"[] - "tu" 1:21 ())"#,
        ),
        (
            S("<a>1<![CDATA[<&]]]>2</a>"),
            r#""a"[] "1<&]2" - 1:0 ()"#,
        ),
        (
            S("<a>\r\nx\ry\n</a>"),
            r#""a"[] "\u{a}x\u{a}y\u{a}" - 1:0 ()"#,
        ),
        (
            S("<a x=\" a\tb\r\nc  \" y=\"&#32;&#x20;z\n\"/>"),
            r#""a"["x"=" a b c  " "y"="  z "] - - 1:0 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x CDATA \"d\" y NMTOKENS \"  p  q  \" z CDATA #IMPLIED>]><a y=\" m  n \"/>"),
            r#""a"["y"="m n" "x"="d"] - - 1:78 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"x<b>&f;</b>y\"><!ENTITY f \"F\">]>\n<a>1&e;2</a>"),
            r#""a"[] "1x" - 2:0 ("b"[] "F" "y2" 2:4 ())"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"v&#38;amp;w\">]><a x=\"1&e;2\"/>"),
            r#""a"["x"="1v&w2"] - - 1:40 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"v&#38;w\">]><a x=\"1&e;2\"/>"),
            r#"4 not well-formed (invalid token): line 1, column 36"#,
        ),
        (
            S("<a>&#65;&#x42;&lt;&gt;&amp;&quot;&apos;</a>"),
            r#""a"[] "AB<>&\"'" - 1:0 ()"#,
        ),
        (
            S("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><a/>"),
            r#""a"[] - - 1:55 ()"#,
        ),
        (
            S("\u{feff}<a><b></a>"),
            r#"7 mismatched tag: line 1, column 9"#,
        ),
        (
            B(b"\xef\xbb\xbf<a><b></a>"),
            r#"7 mismatched tag: line 1, column 9"#,
        ),
        (
            B(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><\xe9 x=\"\xe9\">\xe9</\xe9>"),
            r#""\u{e9}"["x"="\u{e9}"] "\u{e9}" - 1:43 ()"#,
        ),
        (
            B(b"<?xml version=\"1.0\" encoding=\"US-ASCII\"?><a>\xe9</a>"),
            r#"4 not well-formed (invalid token): line 1, column 44"#,
        ),
        (
            S("<?xml version='1.0'?>\n<!-- c -->\n<a/>\n<!-- d -->\n"),
            r#""a"[] - - 3:0 ()"#,
        ),
        (
            S("<a>\n  <b/>\n  <b>t</b>\n</a>"),
            r#""a"[] "\u{a}  " - 1:0 ("b"[] - "\u{a}  " 2:2 () "b"[] "t" "\u{a}" 3:2 ())"#,
        ),
        (
            S("<!DOCTYPE a SYSTEM \"x.dtd\"><a>&e;</a>"),
            r#"11 undefined entity &e;: line 1, column 30"#,
        ),
        (
            S("<!DOCTYPE a SYSTEM \"x\"><a x=\"1&e;2\"/>"),
            r#""a"["x"="12"] - - 1:23 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e SYSTEM \"x\">]><a>&e;</a>"),
            r#"11 undefined entity &e;: line 1, column 40"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e SYSTEM \"x\">]><a x=\"&e;\"/>"),
            r#"16 reference to external entity in attribute: line 1, column 43"#,
        ),
        (
            S("<!DOCTYPE a [<!NOTATION n SYSTEM \"x\"><!ENTITY e SYSTEM \"y\" NDATA n>]><a>&e;</a>"),
            r#"15 reference to binary entity: line 1, column 72"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"&f;\"><!ENTITY f \"&e;\">]><a>&e;</a>"),
            r#"12 recursive entity reference: line 1, column 52"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY % p \"x\"> %p; <!ENTITY e \"y\">]><a>&e;</a>"),
            r#"11 undefined entity &e;: line 1, column 55"#,
        ),
        (
            S("<?xml version=\"1.0\" standalone=\"yes\"?><!DOCTYPE a [<!ENTITY % p \"x\"> %p; <!ENTITY e \"y\">]><a>&e;</a>"),
            r#""a"[] "y" - 1:90 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY % p \"x\"><!ENTITY e \"%p;\">]><a/>"),
            r#"10 illegal parameter entity reference: line 1, column 42"#,
        ),
        (
            S("<!DOCTYPE a [<!ELEMENT a (b,c|d)>]><a/>"),
            r#"2 syntax error: line 1, column 29"#,
        ),
        (
            S("<!DOCTYPE a [<!ELEMENT a (#PCDATA|b)*><!ELEMENT b EMPTY><!ATTLIST b t (x|y) \"x\">]><a><b/></a>"),
            r#""a"[] - - 1:82 ("b"["t"="x"] - - 1:85 ())"#,
        ),
        (
            S("<p:a/>"),
            r#"27 unbound prefix: line 1, column 0"#,
        ),
        (
            S("<a p:x=\"1\"/>"),
            r#"27 unbound prefix: line 1, column 0"#,
        ),
        (
            S("<a xmlns:p=\"u\" xmlns:q=\"u\" p:x=\"1\" q:x=\"2\"/>"),
            r#"8 duplicate attribute: line 1, column 0"#,
        ),
        (
            S("<a x=\"1\" x=\"2\"/>"),
            r#"8 duplicate attribute: line 1, column 9"#,
        ),
        (
            S("<a xmlns:p=\"\"/>"),
            r#"28 must not undeclare prefix: line 1, column 0"#,
        ),
        (
            S("<a xmlns:xml=\"u\"/>"),
            r#"38 reserved prefix (xml) must not be undeclared or bound to another namespace name: line 1, column 0"#,
        ),
        (
            S("<a xmlns:xmlns=\"u\"/>"),
            r#"39 reserved prefix (xmlns) must not be declared or undeclared: line 1, column 0"#,
        ),
        (
            S("<a xmlns:p=\"http://www.w3.org/XML/1998/namespace\"/>"),
            r#"40 prefix must not be bound to one of the reserved namespace names: line 1, column 0"#,
        ),
        (
            S("<a xmlns=\"http://www.w3.org/2000/xmlns/\"/>"),
            r#"40 prefix must not be bound to one of the reserved namespace names: line 1, column 0"#,
        ),
        (
            S("<a xmlns:p=\"u}v\"/>"),
            r#"2 syntax error: line 1, column 0"#,
        ),
        (
            S("<a><b></a>"),
            r#"7 mismatched tag: line 1, column 8"#,
        ),
        (
            S(""),
            r#"3 no element found: line 1, column 0"#,
        ),
        (
            S("<a>"),
            r#"3 no element found: line 1, column 3"#,
        ),
        (
            S("<a></a><b/>"),
            r#"9 junk after document element: line 1, column 7"#,
        ),
        (
            S("<a/>x"),
            r#"9 junk after document element: line 1, column 4"#,
        ),
        (
            S("<a>&#0;</a>"),
            r#"14 reference to invalid character number: line 1, column 3"#,
        ),
        (
            S("<a>&#xD800;</a>"),
            r#"14 reference to invalid character number: line 1, column 3"#,
        ),
        (
            S("<a>]]></a>"),
            r#"4 not well-formed (invalid token): line 1, column 5"#,
        ),
        (
            S("<a b></a>"),
            r#"4 not well-formed (invalid token): line 1, column 4"#,
        ),
        (
            S("<a>\u{1}</a>"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            S("<?xml version='1.0'?><?xml version='1.0'?><a/>"),
            r#"17 XML or text declaration not at start of entity: line 1, column 21"#,
        ),
        (
            S("<a><?xml version='1.0'?></a>"),
            r#"17 XML or text declaration not at start of entity: line 1, column 3"#,
        ),
        (
            S("<?xml encoding='x'?><a/>"),
            r#"30 XML declaration not well-formed: line 1, column 6"#,
        ),
        (
            B(b"<?xml version='1.0' encoding='UTF-16'?><a/>"),
            r#"19 encoding specified in XML declaration is incorrect: line 1, column 30"#,
        ),
        (
            S("<a><![CDATA[x"),
            r#"20 unclosed CDATA section: line 1, column 13"#,
        ),
        (
            S("<a>&e;</a>"),
            r#"11 undefined entity: line 1, column 3"#,
        ),
        (
            S("<a x='&e;'/>"),
            r#"11 undefined entity: line 1, column 0"#,
        ),
        (
            S("<!DOCTYPE a PUBLIC 'a\tb' 'x'><a/>"),
            r#"32 illegal character(s) in public id: line 1, column 21"#,
        ),
        (
            S("<a"),
            r#"5 unclosed token: line 1, column 0"#,
        ),
        (
            S("<a>\r"),
            r#"3 no element found: line 1, column 3"#,
        ),
        (
            S("<a>]"),
            r#"3 no element found: line 1, column 4"#,
        ),
        (
            S("<!DOCTYPE a [ %p; ]><a/>"),
            r#""a"[] - - 1:20 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e %p;>]><a/>"),
            r#"10 illegal parameter entity reference: line 1, column 24"#,
        ),
        (
            S("<a/><?xml version='1.0'?>"),
            r#"9 junk after document element: line 1, column 4"#,
        ),
        (
            S("<!-- a -- b --><a/>"),
            r#"4 not well-formed (invalid token): line 1, column 9"#,
        ),
        (
            S("<a:b:c/>"),
            r#"4 not well-formed (invalid token): line 1, column 4"#,
        ),
        (
            S("<a>&a:b;</a>"),
            r#"4 not well-formed (invalid token): line 1, column 5"#,
        ),
        (
            B(b"<a>\xc3"),
            r#"6 partial character: line 1, column 3"#,
        ),
        (
            B(b"<a>\xff</a>"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            B(b"<a>caf\xc3\xa9</a>"),
            r#""a"[] "caf\u{e9}" - 1:0 ()"#,
        ),
        (
            B(b"<a>\xc3\xa9<b></a>"),
            r#"7 mismatched tag: line 1, column 9"#,
        ),
        (
            B(b"<\xc3\xa9/>"),
            r#"unsupported"#,
        ),
        (
            B(b"\xff\xfe<\x00a\x00/\x00>\x00"),
            r#"unsupported"#,
        ),
        (
            B(b"<?xml version='1.0' encoding='cp1252'?><a/>"),
            r#"unsupported"#,
        ),
        (
            S("<?xml version='1.0' encoding='ISO-8859-1'?><a>\u{e9}</a>"),
            r#""a"[] "\u{e9}" - 1:43 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<b/>t\">]><a>&e;u</a>"),
            r#""a"[] - - 1:34 ("b"[] - "tu" 1:37 ())"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<b>\">]><a>&e;</b></a>"),
            r#"13 asynchronous entity: line 1, column 35"#,
        ),
        (
            S("<!DOCTYPE a [\n<!ENTITY e \"<b/>\">\n]>\n<a>\n  &e;</a>"),
            r#""a"[] "\u{a}  " - 4:0 ("b"[] - - 5:2 ())"#,
        ),
        (
            S("<a\n  x=\"1\"\n  x=\"2\"/>"),
            r#"8 duplicate attribute: line 3, column 2"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a xmlns CDATA \"urn:x\">]><a><b/></a>"),
            r#""{urn:x}a"[] - - 1:47 ("{urn:x}b"[] - - 1:50 ())"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x CDATA #IMPLIED><!ATTLIST a x CDATA \"d\">]><a/>"),
            r#""a"[] - - 1:68 ()"#,
        ),
        (
            S("<a>x</a>  \n"),
            r#""a"[] "x" - 1:0 ()"#,
        ),
        (
            S("<a/>\r"),
            r#""a"[] - - 1:0 ()"#,
        ),
        (
            S("<"),
            r#"5 unclosed token: line 1, column 0"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"&#60;b/>\">]><a>&e;</a>"),
            r#""a"[] - - 1:37 ("b"[] - - 1:40 ())"#,
        ),
        (
            S("<!DOCTYPE a SYSTEM \"x\"><a>&xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx;</a>"),
            r#"11 undefined entity &xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx: line 1, column 26"#,
        ),
        (
            S("<a>\n<b>\r\n<c x=\"&lt;\"/></b></a>"),
            r#""a"[] "\u{a}" - 1:0 ("b"[] "\u{a}" - 2:0 ("c"["x"="<"] - - 3:0 ()))"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x ID #IMPLIED y CDATA \"1\">]><a x=\"  i  \"/>"),
            r#""a"["x"="i" "y"="1"] - - 1:53 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"a\r\nb\">]><a>&e;</a>"),
            r#""a"[] "a\u{a}b" - 2:5 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"1\"><!ENTITY e \"2\">]><a>&e;</a>"),
            r#""a"[] "1" - 1:45 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY lt \"x\">]><a>&lt;</a>"),
            r#""a"[] "<" - 1:31 ()"#,
        ),
        (
            S("<a xmlns:p=\"u\"><p:b/></a><!-- tail -->"),
            r#""a"[] - - 1:0 ("{u}b"[] - - 1:15 ())"#,
        ),
        (
            S("<a\tb = \"1\" />"),
            r#""a"["b"="1"] - - 1:0 ()"#,
        ),
        (
            S("<a b=\"1\"c=\"2\"/>"),
            r#"4 not well-formed (invalid token): line 1, column 8"#,
        ),
        (
            S("<a b=\"<\"/>"),
            r#"4 not well-formed (invalid token): line 1, column 6"#,
        ),
        (
            S("<a b=\"&#1;\"/>"),
            r#"14 reference to invalid character number: line 1, column 6"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"x\">]><a b=\"&e;&e;\" e=\"&e\"/>"),
            r#"4 not well-formed (invalid token): line 1, column 49"#,
        ),
        (
            S("<a>\u{85}\u{2028}</a>"),
            r#""a"[] "\u{85}\u{2028}" - 1:0 ()"#,
        ),
        (
            B(b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<root/>"),
            r#""root"[] - - 2:0 ()"#,
        ),
        (
            S("<a x=\"&#9;&#10;&#13;\"/>"),
            r#""a"["x"="\u{9}\u{a}\u{d}"] - - 1:0 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x NMTOKENS #IMPLIED><!ENTITY e \" p  q \">]><a x=\" &e; r \"/>"),
            r#""a"["x"="p q r"] - - 1:67 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"v\"><!ATTLIST a x CDATA \"&e;\">]><a/>"),
            r#""a"["x"="v"] - - 1:56 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x CDATA \"&u;\">]><a/>"),
            r#"11 undefined entity: line 1, column 33"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a p:x CDATA \"1\">]><a xmlns:p=\"u\"/>"),
            r#""a"["{u}x"="1"] - - 1:41 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a p:x CDATA \"1\">]><a/>"),
            r#"27 unbound prefix: line 1, column 41"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a xmlns:p CDATA \"u\">]><a p:x=\"1\"><p:b/></a>"),
            r#""a"["{u}x"="1"] - - 1:45 ("{u}b"[] - - 1:56 ())"#,
        ),
        (
            S("<a><![CDATA[x\r\ny\rz]]></a>"),
            r#""a"[] "x\u{a}y\u{a}z" - 1:0 ()"#,
        ),
        (
            S("<a><![CDATA[\u{1}]]></a>"),
            r#"4 not well-formed (invalid token): line 1, column 12"#,
        ),
        (
            S("<!--\u{1}--><a/>"),
            r#"4 not well-formed (invalid token): line 1, column 4"#,
        ),
        (
            S("<?XML x?><a/>"),
            r#"4 not well-formed (invalid token): line 1, column 5"#,
        ),
        (
            S("<?xml-stylesheet x?><a/>"),
            r#""a"[] - - 1:20 ()"#,
        ),
        (
            S("<?xml version=\"1.0\"encoding=\"UTF-8\"?><a/>"),
            r#"30 XML declaration not well-formed: line 1, column 19"#,
        ),
        (
            S("<?xml version=\"1.0\" standalone=\"maybe\"?><a/>"),
            r#"30 XML declaration not well-formed: line 1, column 32"#,
        ),
        (
            S("<?xml version=\"1.0\" encoding=\"1x\"?><a/>"),
            r#"30 XML declaration not well-formed: line 1, column 30"#,
        ),
        (
            S("<?xml version=\"1.0\" ?><a/>"),
            r#""a"[] - - 1:22 ()"#,
        ),
        (
            S("<?xml version = '1.0' ?><a/>"),
            r#""a"[] - - 1:24 ()"#,
        ),
        (
            S("<?xml?><a/>"),
            r#"30 XML declaration not well-formed: line 1, column 5"#,
        ),
        (
            S("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"no\" ?><a/>"),
            r#""a"[] - - 1:55 ()"#,
        ),
        (
            S("<!DOCTYPE a><!DOCTYPE a><a/>"),
            r#"2 syntax error: line 1, column 12"#,
        ),
        (
            S("<a/><!DOCTYPE a>"),
            r#"9 junk after document element: line 1, column 4"#,
        ),
        (
            S("<!DOCTYPE a PUBLIC \"-//X//EN\" \"x.dtd\"><a/>"),
            r#""a"[] - - 1:38 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ELEMENT a ANY><!ELEMENT b (c|d)+><!ELEMENT e (f,(g|h)*,i?)><!ELEMENT j (#PCDATA)><!ELEMENT k (#PCDATA|l|m)*>]><a/>"),
            r#""a"[] - - 1:125 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ELEMENT a (#PCDATA|b)>]><a/>"),
            r#"2 syntax error: line 1, column 35"#,
        ),
        (
            S("<!DOCTYPE a [<!ELEMENT a ((b,c)|d)>]><a/>"),
            r#""a"[] - - 1:37 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ELEMENT a (b|(c,d),e)>]><a/>"),
            r#"2 syntax error: line 1, column 33"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x NOTATION (n|m) #IMPLIED>]><a/>"),
            r#""a"[] - - 1:53 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x (1|2) \"1\" y CDATA #FIXED \"f\">]><a/>"),
            r#""a"["x"="1" "y"="f"] - - 1:58 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ATTLIST a x CDATA #BOGUS>]><a/>"),
            r#"2 syntax error: line 1, column 33"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e PUBLIC \"p\" \"s\">]><a/>"),
            r#""a"[] - - 1:41 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e PUBLIC \"p{\" \"s\">]><a/>"),
            r#"32 illegal character(s) in public id: line 1, column 33"#,
        ),
        (
            S("<!DOCTYPE a [<!NOTATION n PUBLIC \"p\">]><a/>"),
            r#""a"[] - - 1:39 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY % p SYSTEM \"x\"> %p; ]><a>&u;</a>"),
            r#"11 undefined entity &u;: line 1, column 47"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"&#x26;#60;\">]><a>&e;</a>"),
            r#""a"[] "<" - 1:39 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"&lt;\">]><a>&e;</a>"),
            r#""a"[] "<" - 1:33 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<!--c-->x<?p?>\">]><a>&e;</a>"),
            r#""a"[] "x" - 1:43 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<![CDATA[x]]>\">]><a>&e;</a>"),
            r#""a"[] "x" - 1:42 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"x]]>y\">]><a>&e;</a>"),
            r#"4 not well-formed (invalid token): line 1, column 37"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"]\">]><a>&e;</a>"),
            r#""a"[] "]" - 1:30 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"</a>\">]><a>&e;"),
            r#"13 asynchronous entity: line 1, column 36"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<b x='1' x='2'/>\">]><a>&e;</a>"),
            r#"8 duplicate attribute: line 1, column 48"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"a&#38;b\">]><a>&e;</a>"),
            r#"5 unclosed token: line 1, column 39"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"&#xFFFE;\">]><a/>"),
            r#"14 reference to invalid character number: line 1, column 25"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"x\" junk>]><a/>"),
            r#"2 syntax error: line 1, column 28"#,
        ),
        (
            S("<!DOCTYPE a [ ]  ><a/>"),
            r#""a"[] - - 1:18 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!-- c --><?p x?>]><a/>"),
            r#""a"[] - - 1:32 ()"#,
        ),
        (
            S("< a/>"),
            r#"4 not well-formed (invalid token): line 1, column 1"#,
        ),
        (
            S("<a></ a>"),
            r#"4 not well-formed (invalid token): line 1, column 5"#,
        ),
        (
            S("<a></a >"),
            r#""a"[] - - 1:0 ()"#,
        ),
        (
            S("<a/ >"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            S("<a x=1/>"),
            r#"4 not well-formed (invalid token): line 1, column 5"#,
        ),
        (
            S("<a x/>"),
            r#"4 not well-formed (invalid token): line 1, column 4"#,
        ),
        (
            S("<a =\"\"/>"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            B(b"<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><a>\x80</a>"),
            r#""a"[] "\u{80}" - 1:43 ()"#,
        ),
        (
            B(b"<a x=\"\xc3(\"/>"),
            r#"4 not well-formed (invalid token): line 1, column 6"#,
        ),
        (
            B(b"<a>\xc0\x80</a>"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            B(b"<a>\xed\xa0\x80</a>"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            B(b"<a>\xef\xbf\xbe</a>"),
            r#"4 not well-formed (invalid token): line 1, column 3"#,
        ),
        (
            B(b"<a>\xf0\x9f\x98\x80<b></a>"),
            r#"7 mismatched tag: line 1, column 9"#,
        ),
        (
            B(b"<a x=\"\xe2\x82"),
            r#"6 partial character: line 1, column 0"#,
        ),
        (
            B(b"\xef\xbb\xbf<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xe9</a>"),
            r#""a"[] "\u{e9}" - 1:46 ()"#,
        ),
        (
            S("<a>\r\n\r\n<b></a>"),
            r#"7 mismatched tag: line 3, column 5"#,
        ),
        (
            S("\n\n<a>"),
            r#"3 no element found: line 3, column 3"#,
        ),
        (
            S("<a>\t<b></a>"),
            r#"7 mismatched tag: line 1, column 9"#,
        ),
        (
            S("<a xmlns:p=\"u\"><p:b xmlns:p=\"v\"><p:c/></p:b><p:d/></a>"),
            r#""a"[] - - 1:0 ("{v}b"[] - - 1:15 ("{v}c"[] - - 1:32 ()) "{u}d"[] - - 1:44 ())"#,
        ),
        (
            S("<a xmlns:a=\"u\" a:a=\"1\" a=\"2\"/>"),
            r#""a"["{u}a"="1" "a"="2"] - - 1:0 ()"#,
        ),
        (
            S("<a xmlns=\"u\" x=\"1\"/>"),
            r#""{u}a"["x"="1"] - - 1:0 ()"#,
        ),
        (
            S("<xml:a/>"),
            r#""{http://www.w3.org/XML/1998/namespace}a"[] - - 1:0 ()"#,
        ),
        (
            S("<xmlns:a/>"),
            r#"27 unbound prefix: line 1, column 0"#,
        ),
        (
            S("<a xmlns:p=\"u\" p:x=\"1\" xmlns:q=\"u\" q:y=\"2\"/>"),
            r#""a"["{u}x"="1" "{u}y"="2"] - - 1:0 ()"#,
        ),
        (
            S("<a.b-c_d/>"),
            r#""a.b-c_d"[] - - 1:0 ()"#,
        ),
        (
            S("<_a/>"),
            r#""_a"[] - - 1:0 ()"#,
        ),
        (
            S("<1a/>"),
            r#"4 not well-formed (invalid token): line 1, column 1"#,
        ),
        (
            S("<-a/>"),
            r#"4 not well-formed (invalid token): line 1, column 1"#,
        ),
        (
            S("<a>&#x110000;</a>"),
            r#"14 reference to invalid character number: line 1, column 3"#,
        ),
        (
            S("<a>&#xFFFF;</a>"),
            r#"14 reference to invalid character number: line 1, column 3"#,
        ),
        (
            S("<a>&#xFFFD;&#x10FFFF;</a>"),
            r#""a"[] "\u{fffd}\u{10ffff}" - 1:0 ()"#,
        ),
        (
            S("<a>&#9;&#10;&#13;</a>"),
            r#""a"[] "\u{9}\u{a}\u{d}" - 1:0 ()"#,
        ),
        (
            S("<a>&#99999999999;</a>"),
            r#"14 reference to invalid character number: line 1, column 3"#,
        ),
        (
            S("<a><b/>t<![CDATA[c]]>m</a>"),
            r#""a"[] - - 1:0 ("b"[] - "tcm" 1:3 ())"#,
        ),
        (
            S("<a>\u{1f600}<b></a>"),
            r#"7 mismatched tag: line 1, column 9"#,
        ),
        (
            S("<a x=\"\u{e9}\"/>"),
            r#""a"["x"="\u{e9}"] - - 1:0 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"\u{e9}\">]><a>&e;</a>"),
            r#""a"[] "\u{e9}" - 1:30 ()"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<\u{e9}/>\">]><a>&e;</a>"),
            r#"unsupported"#,
        ),
        (
            S("<a><b></b></c></a>"),
            r#"7 mismatched tag: line 1, column 12"#,
        ),
        (
            S("<a></a"),
            r#"5 unclosed token: line 1, column 3"#,
        ),
        (
            S("<a><!-- x"),
            r#"5 unclosed token: line 1, column 3"#,
        ),
        (
            S("<a><?p"),
            r#"5 unclosed token: line 1, column 3"#,
        ),
        (
            S("<a x=\"1"),
            r#"5 unclosed token: line 1, column 0"#,
        ),
        (
            S("<!DOCTYPE"),
            r#"5 unclosed token: line 1, column 0"#,
        ),
        (
            S("<!DOCTYPE a ["),
            r#"3 no element found: line 1, column 13"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"x"),
            r#"5 unclosed token: line 1, column 24"#,
        ),
        (
            S("<a>&amp"),
            r#"5 unclosed token: line 1, column 3"#,
        ),
        (
            S("<a>&#"),
            r#"5 unclosed token: line 1, column 3"#,
        ),
        (
            S("<a/><!-- x"),
            r#"5 unclosed token: line 1, column 4"#,
        ),
        (
            S("<a/><"),
            r#"5 unclosed token: line 1, column 4"#,
        ),
        (
            S("<a/>]"),
            r#"9 junk after document element: line 1, column 4"#,
        ),
        (
            S("<a/>&x;"),
            r#"4 not well-formed (invalid token): line 1, column 4"#,
        ),
        (
            S("<!ELEMENT a ANY><a/>"),
            r#"2 syntax error: line 1, column 0"#,
        ),
        (
            S("<!-- c --><!DOCTYPE a><a/>"),
            r#""a"[] - - 1:22 ()"#,
        ),
        (
            S("<?p?><?xml version=\"1.0\"?><a/>"),
            r#"17 XML or text declaration not at start of entity: line 1, column 5"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"1\">]><a>&e;&e;<b>&e;</b>&e;</a>"),
            r#""a"[] "11" - 1:30 ("b"[] "1" "1" 1:39 ())"#,
        ),
        (
            S("<!DOCTYPE a [<!ENTITY e \"<b/><c/>\">]><a x=\"1\">&e;</a>"),
            r#""a"["x"="1"] - - 1:37 ("b"[] - - 1:46 () "c"[] - - 1:46 ())"#,
        ),
        (
            S("<a><b>x</b>\n<b>y</b>\n</a>"),
            r#""a"[] - - 1:0 ("b"[] "x" "\u{a}" 1:3 () "b"[] "y" "\u{a}" 2:0 ())"#,
        ),
    ];

    #[test]
    fn xml_reads_every_document_as_elementtree_does() {
        let wrong: Vec<String> = CPYTHON
            .iter()
            .enumerate()
            .filter_map(|(i, (input, want))| {
                let got = outcome(input);
                (got != *want).then(|| format!("case {i}\n  want {want}\n  got  {got}"))
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "{} of {} differ:\n{}",
            wrong.len(),
            CPYTHON.len(),
            wrong.join("\n")
        );
    }

    #[test]
    fn xml_finds_gets_and_walks_as_elementtree_does() {
        let ns = "{http://example.org/sce}";
        let root = parse(
            b"<?xml version='1.0'?>\n<s:doc xmlns:s='http://example.org/sce' s:kind='pool'>\
              <s:dims> 2 </s:dims><s:dims>3</s:dims><other/></s:doc>",
        )
        .expect("well-formed");
        assert_eq!(root.tag, format!("{ns}doc"));
        assert_eq!(root.get(&format!("{ns}kind")), Some("pool"));
        assert_eq!(root.get("kind"), None);
        let dims = root.find(&format!("{ns}dims")).expect("a dims child");
        assert_eq!(dims.text.as_deref().map(str::trim), Some("2"));
        assert_eq!(root.findall(&format!("{ns}dims")).count(), 2);
        assert!(root.find("dims").is_none());
        let walk: Vec<&str> = root.iter().iter().map(|e| e.tag.as_str()).collect();
        assert_eq!(
            walk,
            [
                format!("{ns}doc"),
                format!("{ns}dims"),
                format!("{ns}dims"),
                "other".to_owned()
            ]
        );
        assert_eq!((root.line, root.column), (2, 0));
    }

    #[test]
    fn xml_parse_error_reads_as_str_of_elementtrees() {
        let Err(XmlError::Parse(e)) = fromstring("<a><b></a>") else {
            panic!("a mismatched tag must not parse");
        };
        assert_eq!((e.code, e.line, e.column), (7, 1, 8));
        assert_eq!(e.to_string(), "mismatched tag: line 1, column 8");
        assert_eq!(
            XmlError::Parse(e).to_string(),
            "mismatched tag: line 1, column 8"
        );
    }

    #[test]
    fn xml_refuses_expansion_and_nesting_past_its_bounds() {
        let word = "x".repeat(1000);
        let fan = "&a;".repeat(100);
        let wide = format!(
            "<!DOCTYPE r [<!ENTITY a \"{word}\"><!ENTITY b \"{fan}\"><!ENTITY c \"{}\">]><r>&c;</r>",
            "&b;".repeat(100)
        );
        assert!(matches!(fromstring(&wide), Err(XmlError::Unsupported(_))));
        let mut chain = String::from("<!DOCTYPE r [<!ENTITY e0 \"x\">");
        for i in 1..=DEPTH_BOUND + 1 {
            chain.push_str(&format!("<!ENTITY e{i} \"&e{};\">", i - 1));
        }
        chain.push_str(&format!("]><r>&e{};</r>", DEPTH_BOUND + 1));
        assert!(matches!(fromstring(&chain), Err(XmlError::Unsupported(_))));
        let shallow =
            "<!DOCTYPE r [<!ENTITY e0 \"x\"><!ENTITY e1 \"&e0;&e0;\">]><r a=\"&e1;\">&e1;</r>";
        let root = fromstring(shallow).expect("within the bounds");
        assert_eq!(
            (root.get("a"), root.text.as_deref()),
            (Some("xx"), Some("xx"))
        );
    }
}
