// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The tokens of CPython 3.12's tokenizer that `pyparse` reads: names, numbers, strings with their
//! escapes decoded, f-strings already split into their literal pieces and replacement fields
//! (PEP 701: a field's expression is tokenized here, recursively, so a nested string may reuse the
//! enclosing quote), operators, and the NEWLINE / INDENT / DEDENT structure of the lines. Every
//! token carries its [`Span`] in `ast`'s sense (UTF-8 byte columns), so a node's position is
//! CPython's. The comments, which no node holds, are read apart by [`comments`], in
//! `tokenize`'s sense (character columns).

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Name(String),
    /// the literal's text as written
    Number(String),
    /// a string or bytes literal; `value` is the decoded text (unread for bytes)
    Str {
        bytes: bool,
        value: String,
    },
    FStr(Vec<FPart>),
    Op(&'static str),
    Newline,
    Indent,
    Dedent,
    End,
}

/// Where a token or a node lies: `lineno`, `col_offset`, `end_lineno`, `end_col_offset` as
/// `ast` gives them, lines from 1 and columns in UTF-8 bytes from the start of their line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    /// empty, where the line structure is, for NEWLINE, INDENT, DEDENT and the end
    pub span: Span,
}

/// A comment as `tokenize` gives its COMMENT token: the text from the `#` to the end of the
/// line, without the line end, and where it starts and ends as (line, column), the column
/// counted in characters of the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub text: String,
    pub start: (u32, u32),
    pub end: (u32, u32),
}

/// A piece of an f-string: literal text and where it is written, or a replacement field.
#[derive(Clone, Debug, PartialEq)]
pub enum FPart {
    Lit { text: String, span: Span },
    Field(Field),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// from its `{` through its `}`
    pub span: Span,
    /// `{x = }`: the source text from after the brace through the `=` and the space after it,
    /// and where that text is
    pub debug: Option<(String, Span)>,
    /// the expression's tokens, ended by `End`
    pub tokens: Vec<Token>,
    /// `ast.FormattedValue.conversion`: -1, or the code of `s`, `r`, `a`
    pub conversion: i32,
    /// the format spec's pieces, and its span from the `:` up to the field's `}`
    pub spec: Option<(Vec<FPart>, Span)>,
}

const OPS: [&str; 47] = [
    "**=", "//=", ">>=", "<<=", "...", "->", ":=", "!=", "==", "<=", ">=", "**", "//", "<<", ">>",
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "@=", "(", ")", "[", "]", "{", "}", ":", ",",
    ";", "+", "-", "*", "/", "|", "&", "<", ">", "=", ".", "%", "~", "^", "@",
];
const BANG: &str = "!";
const PREFIXES: [&str; 8] = ["r", "u", "b", "f", "br", "rb", "fr", "rf"];

type R<T> = Result<T, String>;

/// XID_Start, approximated by the Alphabetic property std knows: a format character such as a
/// BOM is no letter, and CPython refuses it.
fn is_id_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic() || (!c.is_ascii() && c.is_alphabetic())
}

/// XID_Continue, approximated: letters and numbers, the combining marks of the blocks that hold
/// only marks, and the connector punctuation.
fn is_id_continue(c: char) -> bool {
    is_id_start(c)
        || c.is_ascii_digit()
        || (!c.is_ascii() && c.is_alphanumeric())
        || matches!(
            c,
            '\u{300}'..='\u{36f}'
                | '\u{1ab0}'..='\u{1aff}'
                | '\u{1dc0}'..='\u{1dff}'
                | '\u{20d0}'..='\u{20ff}'
                | '\u{fe20}'..='\u{fe2f}'
                | '\u{203f}'
                | '\u{2040}'
                | '\u{2054}'
                | '\u{fe33}'
                | '\u{fe34}'
                | '\u{fe4d}'..='\u{fe4f}'
                | '\u{ff3f}'
        )
}

fn is_prefix(name: &str) -> bool {
    PREFIXES.contains(&name.to_ascii_lowercase().as_str())
}

struct Lexer {
    s: Vec<char>,
    i: usize,
    line: u32,
    /// the index in `s` where each line starts
    starts: Vec<usize>,
    /// the UTF-8 offset of each index of `s`, and of its end
    offsets: Vec<u32>,
    comments: Vec<Comment>,
}

/// The tokens of a module's text, as `ast.parse` of that `str` reads it: CR LF and CR end a line
/// as LF does, a NUL refuses the text, and a BOM is the invalid character CPython says it is.
pub fn tokenize(text: &str) -> R<Vec<Token>> {
    lex(text).map(|(tokens, _)| tokens)
}

/// The comments of a module's text, in their order: `tokenize`'s COMMENT tokens, read by the
/// tokenizer `ast.parse` uses, so Err when that refuses the text.
pub fn comments(text: &str) -> R<Vec<Comment>> {
    lex(text).map(|(_, comments)| comments)
}

fn lex(text: &str) -> R<(Vec<Token>, Vec<Comment>)> {
    if text.contains('\0') {
        return Err("source code string cannot contain null bytes".into());
    }
    let mut norm = text.replace("\r\n", "\n").replace('\r', "\n");
    if !norm.ends_with('\n') {
        norm.push('\n');
    }
    let s: Vec<char> = norm.chars().collect();
    let mut starts = vec![0];
    let mut offsets = Vec::with_capacity(s.len() + 1);
    let mut offset = 0u32;
    for (k, &c) in s.iter().enumerate() {
        offsets.push(offset);
        offset += c.len_utf8() as u32;
        if c == '\n' {
            starts.push(k + 1);
        }
    }
    offsets.push(offset);
    let mut lexer = Lexer {
        s,
        i: 0,
        line: 1,
        starts,
        offsets,
        comments: Vec::new(),
    };
    let tokens = lexer.file()?;
    Ok((tokens, lexer.comments))
}

impl Lexer {
    /// The line of index `i` of the text, and its column there in UTF-8 bytes and in characters.
    fn place(&self, i: usize) -> (u32, u32, u32) {
        let row = self.starts.partition_point(|&start| start <= i);
        let start = self.starts[row - 1];
        (
            row as u32,
            self.offsets[i] - self.offsets[start],
            (i - start) as u32,
        )
    }

    fn span(&self, from: usize, to: usize) -> Span {
        let (line, col, _) = self.place(from);
        let (end_line, end_col, _) = self.place(to);
        Span {
            line,
            col,
            end_line,
            end_col,
        }
    }

    /// A token of the line structure, where the reading is.
    fn mark(&self, tok: Tok) -> Token {
        Token {
            tok,
            span: self.span(self.i, self.i),
        }
    }

    /// Reads the comment at the reading's `#` up to the end of its line, which it leaves.
    fn comment(&mut self) {
        let from = self.i;
        while self.peek().is_some_and(|c| c != '\n') {
            self.i += 1;
        }
        let (line, _, col) = self.place(from);
        let (end_line, _, end_col) = self.place(self.i);
        self.comments.push(Comment {
            text: self.s[from..self.i].iter().collect(),
            start: (line, col),
            end: (end_line, end_col),
        });
    }

    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn peek_at(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }

    fn err(&self, what: &str) -> String {
        format!("line {}: {what}", self.line)
    }

    fn file(&mut self) -> R<Vec<Token>> {
        let mut out: Vec<Token> = Vec::new();
        let mut indents = vec![0usize];
        let mut depth = 0usize;
        let mut line_start = true;
        loop {
            if line_start && depth == 0 {
                let mut col = 0usize;
                loop {
                    match self.peek() {
                        Some(' ') => col += 1,
                        Some('\t') => col = (col / 8 + 1) * 8,
                        Some('\x0c') => col = 0,
                        _ => break,
                    }
                    self.i += 1;
                }
                match self.peek() {
                    None => break,
                    Some('#') | Some('\n') => {
                        if self.peek() == Some('#') {
                            self.comment();
                        }
                        self.i += 1;
                        self.line += 1;
                        continue;
                    }
                    Some('\\') if self.peek_at(1) == Some('\n') => {
                        self.i += 2;
                        self.line += 1;
                        continue;
                    }
                    _ => {}
                }
                let top = *indents.last().unwrap_or(&0);
                if col > top {
                    indents.push(col);
                    out.push(self.mark(Tok::Indent));
                } else {
                    while col < *indents.last().unwrap_or(&0) {
                        indents.pop();
                        out.push(self.mark(Tok::Dedent));
                    }
                    if col != *indents.last().unwrap_or(&0) {
                        return Err(self.err("unindent does not match any outer indentation level"));
                    }
                }
                line_start = false;
            }
            match self.peek() {
                None => break,
                Some(' ' | '\t' | '\x0c') => {
                    self.i += 1;
                    continue;
                }
                Some('#') => {
                    self.comment();
                    continue;
                }
                Some('\\') if self.peek_at(1) == Some('\n') => {
                    self.i += 2;
                    self.line += 1;
                    continue;
                }
                Some('\n') => {
                    if depth == 0 {
                        out.push(self.mark(Tok::Newline));
                        line_start = true;
                    }
                    self.i += 1;
                    self.line += 1;
                    continue;
                }
                _ => {}
            }
            let token = self.token()?;
            if let Tok::Op(o) = token.tok {
                match o {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth = depth
                            .checked_sub(1)
                            .ok_or_else(|| self.err(&format!("unmatched '{o}'")))?;
                    }
                    _ => {}
                }
            }
            out.push(token);
        }
        if depth != 0 {
            return Err(self.err("unexpected EOF: a bracket is not closed"));
        }
        for _ in 1..indents.len() {
            out.push(self.mark(Tok::Dedent));
        }
        out.push(self.mark(Tok::End));
        Ok(out)
    }

    /// One token that is no line structure: a name, a number, a string, an operator.
    fn token(&mut self) -> R<Token> {
        let from = self.i;
        let tok = self.scan()?;
        Ok(Token {
            tok,
            span: self.span(from, self.i),
        })
    }

    fn scan(&mut self) -> R<Tok> {
        let Some(c) = self.peek() else {
            return Err(self.err("unexpected EOF"));
        };
        if is_id_start(c) {
            let start = self.i;
            while self.peek().is_some_and(is_id_continue) {
                self.i += 1;
            }
            let name: String = self.s[start..self.i].iter().collect();
            if matches!(self.peek(), Some('"' | '\'')) && is_prefix(&name) {
                return self.string(&name.to_ascii_lowercase());
            }
            return Ok(Tok::Name(name));
        }
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            return Ok(Tok::Number(self.number()));
        }
        if c == '"' || c == '\'' {
            return self.string("");
        }
        for op in OPS {
            let n = op.chars().count();
            if op
                .chars()
                .enumerate()
                .all(|(k, oc)| self.peek_at(k) == Some(oc))
            {
                self.i += n;
                return Ok(Tok::Op(op));
            }
        }
        if c == '!' {
            self.i += 1;
            return Ok(Tok::Op(BANG));
        }
        Err(self.err(&format!("invalid character {c:?}")))
    }

    fn number(&mut self) -> String {
        let start = self.i;
        let digits = |l: &mut Lexer| {
            while l.peek().is_some_and(|c| c.is_ascii_digit() || c == '_') {
                l.i += 1;
            }
        };
        if self.peek() == Some('0')
            && matches!(self.peek_at(1), Some('x' | 'X' | 'o' | 'O' | 'b' | 'B'))
        {
            self.i += 2;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_hexdigit() || c == '_')
            {
                self.i += 1;
            }
        } else {
            digits(self);
            if self.peek() == Some('.') {
                self.i += 1;
                digits(self);
            }
            if matches!(self.peek(), Some('e' | 'E')) {
                let signed = matches!(self.peek_at(1), Some('+' | '-'));
                let k = if signed { 2 } else { 1 };
                if self.peek_at(k).is_some_and(|c| c.is_ascii_digit()) {
                    self.i += k;
                    digits(self);
                }
            }
            if matches!(self.peek(), Some('j' | 'J')) {
                self.i += 1;
            }
        }
        self.s[start..self.i].iter().collect()
    }

    fn at_close(&self, q: char, triple: bool) -> bool {
        self.peek() == Some(q)
            && (!triple || (self.peek_at(1) == Some(q) && self.peek_at(2) == Some(q)))
    }

    fn string(&mut self, prefix: &str) -> R<Tok> {
        let raw = prefix.contains('r');
        let bytes = prefix.contains('b');
        let q = self.peek().unwrap_or('"');
        let triple = self.peek_at(1) == Some(q) && self.peek_at(2) == Some(q);
        self.i += if triple { 3 } else { 1 };
        if prefix.contains('f') {
            return Ok(Tok::FStr(self.fstring_body(q, triple, raw, false)?));
        }
        let mut value = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(self.err("unterminated string literal"));
            };
            if self.at_close(q, triple) {
                self.i += if triple { 3 } else { 1 };
                break;
            }
            match c {
                '\n' => {
                    if !triple {
                        return Err(self.err("unterminated string literal"));
                    }
                    value.push('\n');
                    self.i += 1;
                    self.line += 1;
                }
                '\\' if raw || bytes => self.raw_escape(&mut value, q),
                '\\' => self.escape(&mut value)?,
                _ => {
                    value.push(c);
                    self.i += 1;
                }
            }
        }
        Ok(Tok::Str { bytes, value })
    }

    /// A backslash of a raw literal: kept, and it keeps the quote or backslash after it from
    /// ending the literal or escaping again.
    fn raw_escape(&mut self, out: &mut String, q: char) {
        out.push('\\');
        self.i += 1;
        if let Some(n) = self.peek() {
            if n == q || n == '\\' || n == '\n' {
                out.push(n);
                self.i += 1;
                if n == '\n' {
                    self.line += 1;
                }
            }
        }
    }

    /// A backslash escape of a str literal, decoded; an unknown one keeps its backslash and
    /// leaves the character after it to be read as it is.
    fn escape(&mut self, out: &mut String) -> R<()> {
        self.i += 1;
        let Some(n) = self.peek() else {
            return Err(self.err("unterminated string literal"));
        };
        let simple = match n {
            '\n' => {
                self.i += 1;
                self.line += 1;
                return Ok(());
            }
            '\\' | '\'' | '"' => Some(n),
            'a' => Some('\x07'),
            'b' => Some('\x08'),
            'f' => Some('\x0c'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            'v' => Some('\x0b'),
            _ => None,
        };
        if let Some(c) = simple {
            out.push(c);
            self.i += 1;
            return Ok(());
        }
        let hex = |l: &mut Lexer, count: usize| -> R<char> {
            let digits: String = (1..=count).filter_map(|k| l.peek_at(k)).collect();
            if digits.chars().count() != count || !digits.chars().all(|d| d.is_ascii_hexdigit()) {
                return Err(l.err("truncated escape"));
            }
            l.i += count + 1;
            let v = u32::from_str_radix(&digits, 16).map_err(|e| l.err(&e.to_string()))?;
            char::from_u32(v).ok_or_else(|| l.err("an escape names no character this reader holds"))
        };
        match n {
            '0'..='7' => {
                let mut v = 0u32;
                let mut k = 0;
                while k < 3 && self.peek().is_some_and(|d| ('0'..='7').contains(&d)) {
                    v = v * 8 + self.peek().and_then(|d| d.to_digit(8)).unwrap_or(0);
                    self.i += 1;
                    k += 1;
                }
                out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
            }
            'x' => out.push(hex(self, 2)?),
            'u' => out.push(hex(self, 4)?),
            'U' => out.push(hex(self, 8)?),
            'N' => {
                let close = (2..)
                    .find(|&k| matches!(self.peek_at(k), Some('}') | None))
                    .unwrap_or(2);
                if self.peek_at(1) != Some('{') || self.peek_at(close).is_none() {
                    return Err(self.err("malformed \\N character escape"));
                }
                let name: String = (2..close).filter_map(|k| self.peek_at(k)).collect();
                // CPython takes a character's name case-blind and no looser spelling, so the
                // lookup's loose match is held to the character's own name.
                let wanted = name.to_uppercase();
                let c = unicode_names2::character(&wanted)
                    .filter(|&c| unicode_names2::name(c).is_some_and(|n| n.to_string() == wanted))
                    .ok_or_else(|| self.err("unknown Unicode character name"))?;
                self.i += close + 1;
                out.push(c);
            }
            _ => out.push('\\'),
        }
        Ok(())
    }

    /// The pieces of an f-string up to its closing quote, or of a format spec up to the `}` that
    /// ends it (left for the field to read).
    fn fstring_body(&mut self, q: char, triple: bool, raw: bool, in_spec: bool) -> R<Vec<FPart>> {
        let mut parts = Vec::new();
        let mut lit = String::new();
        let mut lit_from = self.i;
        let lit_to;
        loop {
            let Some(c) = self.peek() else {
                return Err(self.err("unterminated f-string"));
            };
            if self.at_close(q, triple) {
                if in_spec {
                    return Err(self.err("f-string: expecting '}'"));
                }
                lit_to = self.i;
                self.i += if triple { 3 } else { 1 };
                break;
            }
            match c {
                '{' if !in_spec && self.peek_at(1) == Some('{') => {
                    lit.push('{');
                    self.i += 2;
                }
                '{' => {
                    if !lit.is_empty() {
                        parts.push(FPart::Lit {
                            text: std::mem::take(&mut lit),
                            span: self.span(lit_from, self.i),
                        });
                    }
                    parts.push(FPart::Field(self.field(q, triple, raw)?));
                    lit_from = self.i;
                }
                '}' if in_spec => {
                    lit_to = self.i;
                    break;
                }
                '}' if self.peek_at(1) == Some('}') => {
                    lit.push('}');
                    self.i += 2;
                }
                '}' => return Err(self.err("f-string: single '}' is not allowed")),
                '\n' => {
                    if !triple {
                        return Err(self.err("unterminated f-string literal"));
                    }
                    lit.push('\n');
                    self.i += 1;
                    self.line += 1;
                }
                '\\' if raw => self.raw_escape(&mut lit, q),
                '\\' => self.escape(&mut lit)?,
                _ => {
                    lit.push(c);
                    self.i += 1;
                }
            }
        }
        if !lit.is_empty() {
            parts.push(FPart::Lit {
                text: lit,
                span: self.span(lit_from, lit_to),
            });
        }
        Ok(parts)
    }

    fn field(&mut self, q: char, triple: bool, raw: bool) -> R<Field> {
        let open = self.i;
        self.i += 1;
        let expr_start = self.i;
        let mut tokens = Vec::new();
        let mut depth = 0usize;
        loop {
            match self.peek() {
                None => return Err(self.err("f-string: expecting '}'")),
                Some(' ' | '\t' | '\x0c') => {
                    self.i += 1;
                    continue;
                }
                Some('\n') => {
                    self.i += 1;
                    self.line += 1;
                    continue;
                }
                Some('\\') if self.peek_at(1) == Some('\n') => {
                    self.i += 2;
                    self.line += 1;
                    continue;
                }
                Some('#') => {
                    self.comment();
                    continue;
                }
                Some(c)
                    if depth == 0
                        && (c == '}' || c == ':' || (c == '!' && self.peek_at(1) != Some('='))) =>
                {
                    break
                }
                _ => {}
            }
            let token = self.token()?;
            if let Tok::Op(o) = token.tok {
                match o {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth = depth
                            .checked_sub(1)
                            .ok_or_else(|| self.err(&format!("f-string: unmatched '{o}'")))?;
                    }
                    _ => {}
                }
            }
            tokens.push(token);
        }
        let mut debug = None;
        if matches!(
            tokens.last(),
            Some(Token {
                tok: Tok::Op("="),
                ..
            })
        ) {
            tokens.pop();
            debug = Some((
                self.s[expr_start..self.i].iter().collect::<String>(),
                self.span(expr_start, self.i),
            ));
        }
        tokens.push(self.mark(Tok::End));
        let mut conversion = -1;
        if self.peek() == Some('!') {
            self.i += 1;
            conversion = match self.peek() {
                Some('s') => 115,
                Some('r') => 114,
                Some('a') => 97,
                _ => return Err(self.err("f-string: invalid conversion character")),
            };
            self.i += 1;
        }
        let mut spec = None;
        if self.peek() == Some(':') {
            let colon = self.i;
            self.i += 1;
            let parts = self.fstring_body(q, triple, raw, true)?;
            spec = Some((parts, self.span(colon, self.i)));
        }
        if self.peek() != Some('}') {
            return Err(self.err("f-string: expecting '}'"));
        }
        self.i += 1;
        if debug.is_some() && conversion == -1 && spec.is_none() {
            conversion = 114;
        }
        Ok(Field {
            span: self.span(open, self.i),
            debug,
            tokens,
            conversion,
            spec,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<Tok> {
        tokenize(text).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn pytok_lines_and_indentation() {
        let toks = tokenize("if x:\n    y = (1,\n  2)\n# c\nz\n").unwrap();
        let shape: Vec<String> = toks
            .iter()
            .map(|t| match &t.tok {
                Tok::Name(n) => format!("{n}@{}", t.span.line),
                Tok::Number(n) => format!("#{n}@{}", t.span.line),
                Tok::Op(o) => o.to_string(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            shape,
            [
                "if@1", "x@1", ":", "Newline", "Indent", "y@2", "=", "(", "#1@2", ",", "#2@3", ")",
                "Newline", "Dedent", "z@5", "Newline", "End"
            ]
        );
    }

    #[test]
    fn pytok_strings_decode_their_escapes() {
        let s = |text: &str| match &kinds(text)[0] {
            Tok::Str { value, .. } => value.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(s(r#""a\tb\x41\101\q""#), "a\tbAA\\q");
        assert_eq!(s(r#"r"a\"b\n""#), "a\\\"b\\n");
        assert_eq!(s("'''a\nb'''"), "a\nb");
        assert_eq!(s("\"a\\\nb\""), "ab");
        assert!(tokenize("\"a\nb\"").is_err());
        assert_eq!(s("'\\N{BULLET}\\N{bullet}'"), "\u{2022}\u{2022}");
        assert!(tokenize("'\\N{NO SUCH NAME}'").is_err());
    }

    #[test]
    fn pytok_fstring_fields() {
        let Tok::FStr(parts) = &kinds(r#"f"a{{b{x=}c{y!r:>{w}}""#)[0] else {
            panic!()
        };
        assert_eq!(parts.len(), 4);
        assert_eq!(
            parts[0],
            FPart::Lit {
                text: "a{b".into(),
                span: Span {
                    line: 1,
                    col: 2,
                    end_line: 1,
                    end_col: 6
                }
            }
        );
        let FPart::Field(f) = &parts[1] else { panic!() };
        let debug = f.debug.as_ref().map(|(text, _)| text.as_str());
        assert_eq!((debug, f.conversion), (Some("x="), 114));
        let FPart::Field(g) = &parts[3] else { panic!() };
        assert_eq!(g.conversion, 114);
        let (spec, _) = g.spec.as_ref().unwrap();
        assert_eq!(spec.len(), 2);
        let Tok::FStr(parts) = &kinds(r#"f"{x:=5}{a!=b}""#)[0] else {
            panic!()
        };
        let FPart::Field(f) = &parts[0] else { panic!() };
        assert_eq!(
            f.spec.as_ref().unwrap().0,
            vec![FPart::Lit {
                text: "=5".into(),
                span: Span {
                    line: 1,
                    col: 5,
                    end_line: 1,
                    end_col: 7
                }
            }]
        );
        let FPart::Field(g) = &parts[1] else { panic!() };
        assert_eq!(g.tokens.len(), 4);
        let Tok::FStr(parts) = &kinds(r#"f"{"a" + f'{"b"}'}""#)[0] else {
            panic!()
        };
        assert_eq!(parts.len(), 1);
    }

    fn at(line: u32, col: u32, end_line: u32, end_col: u32) -> Span {
        Span {
            line,
            col,
            end_line,
            end_col,
        }
    }

    #[test]
    fn pytok_a_token_spans_its_text_in_utf8_bytes() {
        let toks = tokenize("\u{e9} = '\u{e9}'  # c\nf(\n  x)\n").unwrap();
        let spans: Vec<(String, Span)> = toks
            .iter()
            .filter(|t| !matches!(t.tok, Tok::Newline | Tok::End))
            .map(|t| (format!("{:?}", t.tok), t.span))
            .collect();
        assert_eq!(spans[0].1, at(1, 0, 1, 2));
        assert_eq!(spans[1].1, at(1, 3, 1, 4));
        assert_eq!(spans[2].1, at(1, 5, 1, 9));
        assert_eq!(spans[5].1, at(3, 2, 3, 3));
        assert_eq!(spans[6].1, at(3, 3, 3, 4));
        let multi = tokenize("x = '''a\nbc'''\n").unwrap();
        assert_eq!(multi[2].span, at(1, 4, 2, 5));
    }

    #[test]
    fn pytok_an_fstring_field_spans_its_braces_and_its_spec_the_colon_on() {
        let Tok::FStr(parts) = &kinds(r#"f"a{x=}{y:>{w}}""#)[0] else {
            panic!()
        };
        let FPart::Field(x) = &parts[1] else { panic!() };
        assert_eq!(x.span, at(1, 3, 1, 7));
        assert_eq!(x.debug, Some(("x=".to_string(), at(1, 4, 1, 6))));
        let FPart::Field(y) = &parts[2] else { panic!() };
        assert_eq!(y.span, at(1, 7, 1, 15));
        assert_eq!(y.spec.as_ref().unwrap().1, at(1, 9, 1, 14));
        assert_eq!(y.tokens[0].span, at(1, 8, 1, 9));
    }

    fn comment(text: &str, start: (u32, u32), end: (u32, u32)) -> Comment {
        Comment {
            text: text.into(),
            start,
            end,
        }
    }

    #[test]
    fn pytok_comments_are_tokenizes_comment_tokens() {
        let text = "x = 1  # c\r\n# top\n  # in\ny = (1, # \u{fc}\n 2)\nz = f'''{\nx # f\n}'''\n#";
        assert_eq!(
            comments(text).unwrap(),
            [
                comment("# c", (1, 7), (1, 10)),
                comment("# top", (2, 0), (2, 5)),
                comment("# in", (3, 2), (3, 6)),
                comment("# \u{fc}", (4, 8), (4, 11)),
                comment("# f", (7, 2), (7, 5)),
                comment("#", (9, 0), (9, 1)),
            ]
        );
        assert_eq!(
            comments("s = '# no comment'\n").unwrap(),
            Vec::<Comment>::new()
        );
        assert!(comments("x = 1 # c\0\n").is_err());
        assert!(comments("x = (\n# c\n").is_err());
    }
}
