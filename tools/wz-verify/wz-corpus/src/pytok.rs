// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The tokens of CPython 3.12's tokenizer that `pyparse` reads: names, numbers, strings with their
//! escapes decoded, f-strings already split into their literal pieces and replacement fields
//! (PEP 701: a field's expression is tokenized here, recursively, so a nested string may reuse the
//! enclosing quote), operators, and the NEWLINE / INDENT / DEDENT structure of the lines. Every
//! token carries the line it starts on, which is all of a position the planner reads.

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

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
}

/// A piece of an f-string: literal text from the line it starts on, or a replacement field.
#[derive(Clone, Debug, PartialEq)]
pub enum FPart {
    Lit { text: String, line: u32 },
    Field(Field),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// the line of its `{`
    pub line: u32,
    /// `{x = }`: the source text from after the brace through the `=` and the space after it
    pub debug: Option<String>,
    /// the expression's tokens, ended by `End`
    pub tokens: Vec<Token>,
    /// `ast.FormattedValue.conversion`: -1, or the code of `s`, `r`, `a`
    pub conversion: i32,
    /// the format spec's pieces and the line of its `:`
    pub spec: Option<(Vec<FPart>, u32)>,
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
}

/// The tokens of a module's text, as `ast.parse` of that `str` reads it: CR LF and CR end a line
/// as LF does, a NUL refuses the text, and a BOM is the invalid character CPython says it is.
pub fn tokenize(text: &str) -> R<Vec<Token>> {
    if text.contains('\0') {
        return Err("source code string cannot contain null bytes".into());
    }
    let mut norm = text.replace("\r\n", "\n").replace('\r', "\n");
    if !norm.ends_with('\n') {
        norm.push('\n');
    }
    let mut lexer = Lexer {
        s: norm.chars().collect(),
        i: 0,
        line: 1,
    };
    lexer.file()
}

impl Lexer {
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
                        while self.peek().is_some_and(|c| c != '\n') {
                            self.i += 1;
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
                    out.push(Token {
                        tok: Tok::Indent,
                        line: self.line,
                    });
                } else {
                    while col < *indents.last().unwrap_or(&0) {
                        indents.pop();
                        out.push(Token {
                            tok: Tok::Dedent,
                            line: self.line,
                        });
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
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.i += 1;
                    }
                    continue;
                }
                Some('\\') if self.peek_at(1) == Some('\n') => {
                    self.i += 2;
                    self.line += 1;
                    continue;
                }
                Some('\n') => {
                    if depth == 0 {
                        out.push(Token {
                            tok: Tok::Newline,
                            line: self.line,
                        });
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
            out.push(Token {
                tok: Tok::Dedent,
                line: self.line,
            });
        }
        out.push(Token {
            tok: Tok::End,
            line: self.line,
        });
        Ok(out)
    }

    /// One token that is no line structure: a name, a number, a string, an operator.
    fn token(&mut self) -> R<Token> {
        let line = self.line;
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
                return self.string(&name.to_ascii_lowercase(), line);
            }
            return Ok(Token {
                tok: Tok::Name(name),
                line,
            });
        }
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            return Ok(Token {
                tok: Tok::Number(self.number()),
                line,
            });
        }
        if c == '"' || c == '\'' {
            return self.string("", line);
        }
        for op in OPS {
            let n = op.chars().count();
            if op
                .chars()
                .enumerate()
                .all(|(k, oc)| self.peek_at(k) == Some(oc))
            {
                self.i += n;
                return Ok(Token {
                    tok: Tok::Op(op),
                    line,
                });
            }
        }
        if c == '!' {
            self.i += 1;
            return Ok(Token {
                tok: Tok::Op(BANG),
                line,
            });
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

    fn string(&mut self, prefix: &str, line: u32) -> R<Token> {
        let raw = prefix.contains('r');
        let bytes = prefix.contains('b');
        let q = self.peek().unwrap_or('"');
        let triple = self.peek_at(1) == Some(q) && self.peek_at(2) == Some(q);
        self.i += if triple { 3 } else { 1 };
        if prefix.contains('f') {
            let parts = self.fstring_body(q, triple, raw, false)?;
            return Ok(Token {
                tok: Tok::FStr(parts),
                line,
            });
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
        Ok(Token {
            tok: Tok::Str { bytes, value },
            line,
        })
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
        let mut lit_line = self.line;
        loop {
            let Some(c) = self.peek() else {
                return Err(self.err("unterminated f-string"));
            };
            if self.at_close(q, triple) {
                if in_spec {
                    return Err(self.err("f-string: expecting '}'"));
                }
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
                            line: lit_line,
                        });
                    }
                    parts.push(FPart::Field(self.field(q, triple, raw)?));
                    lit_line = self.line;
                }
                '}' if in_spec => break,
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
                line: lit_line,
            });
        }
        Ok(parts)
    }

    fn field(&mut self, q: char, triple: bool, raw: bool) -> R<Field> {
        let line = self.line;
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
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.i += 1;
                    }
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
            debug = Some(self.s[expr_start..self.i].iter().collect::<String>());
        }
        tokens.push(Token {
            tok: Tok::End,
            line: self.line,
        });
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
            let spec_line = self.line;
            self.i += 1;
            spec = Some((self.fstring_body(q, triple, raw, true)?, spec_line));
        }
        if self.peek() != Some('}') {
            return Err(self.err("f-string: expecting '}'"));
        }
        self.i += 1;
        if debug.is_some() && conversion == -1 && spec.is_none() {
            conversion = 114;
        }
        Ok(Field {
            line,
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
                Tok::Name(n) => format!("{n}@{}", t.line),
                Tok::Number(n) => format!("#{n}@{}", t.line),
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
                line: 1
            }
        );
        let FPart::Field(f) = &parts[1] else { panic!() };
        assert_eq!((f.debug.as_deref(), f.conversion), (Some("x="), 114));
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
                line: 1
            }]
        );
        let FPart::Field(g) = &parts[1] else { panic!() };
        assert_eq!(g.tokens.len(), 4);
        let Tok::FStr(parts) = &kinds(r#"f"{"a" + f'{"b"}'}""#)[0] else {
            panic!()
        };
        assert_eq!(parts.len(), 1);
    }
}
