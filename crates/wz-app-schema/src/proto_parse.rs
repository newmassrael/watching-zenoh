// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `.proto` parser behind [`crate::proto_schema`].
//!
//! Public for the reason [`crate::proto_lex`] is. It turns one file's text into
//! the part of the syntax tree the schema reader ([`crate::proto_schema`]) and
//! the capture crate's value door (`proto_encode`) need: the package, the imports, and
//! for every message its fields (name, number, type, label, oneof, the options
//! that change the wire form, position), its nested messages and enums, its
//! oneofs and its reserved ranges and names. The declaration door uses the shape
//! alone; the value door also needs WHICH scalar a field is (an `int32` and a
//! `sint32` are written differently), the numbers of the enum values, the label,
//! the oneof a field belongs to, and `packed` and `json_name`.
//!
//! ## What is read and what is skipped
//!
//! Read: `syntax`, `package`, `import` and `import public`, `message` (with
//! nesting), `enum` (names and numbers), `oneof`, `map<K, V>`, the three labels,
//! `reserved` (ranges and names), `extensions` (ranges, ignored), `group` fields
//! and `extend` blocks.
//!
//! A `group` is what `protoc` reads it as: a field named for the group in lower
//! case, whose type is a message of the group's own name declared beside it in
//! the enclosing message, so it becomes both (`protoc` leaves the pair in the
//! descriptor as a `TYPE_GROUP` field and a nested type). An `extend` block is
//! kept as the message it extends and the place it was written, and its fields
//! are read for their syntax and dropped: an extension's field is not a field of
//! the message it extends, so nothing in the declaration tree names it. A
//! `group` inside an `extend` block still declares its message, in the scope the
//! block is written in.
//!
//! Every option is kept, with the statement's own grammar so a mistake in one
//! lands on the token that is wrong and does not swallow the statements after
//! it: the `[...]` entries of a field, an enum value or an `extensions` range,
//! and the `option` statements of a file and of a message (see [`FieldOption`]
//! for the name and [`OptionValue`] for the value, as written). The parser does
//! not judge an option, so a file whose `packed` has a value that is no boolean
//! still parses and the declaration door still reads it, and only the value
//! door, which acts on the option, refuses. `service` blocks are skipped
//! (balanced braces).
//!
//! ## Comments
//!
//! A message and a field keep the comments `protoc` attaches to them ([`Docs`]), in a
//! build that keeps them (the crate's `docs` feature); without it they have none.
//! `protoc` does not look at every token for them: it reads the gap after a `;`,
//! a `{` that opens a block and a `}` that closes one, the three tokens that end
//! a declaration, so this parser does the same (`Parser::end_decl`), and the
//! rule for which comment in a gap belongs to which side is the lexer's
//! ([`crate::proto_lex::Gap`]).
//!
//! Refused with a stated reason: `import weak` and editions. Whether a `group`
//! or an `extend` is refused is not the parser's to say; it depends on which
//! messages the root reaches, which the linker finds out.
//!
//! ## Which refusals are the parser's and which are the linker's
//!
//! `protoc` reports a SYNTAX problem and stops; it only builds descriptors, and
//! so only reports a number, a name or a type problem, once the whole file
//! parsed. This reader keeps that order, so a file with a bad field number at
//! line 3 and a missing `;` at line 40 is blamed at line 40 by both. What is
//! therefore recorded here and judged later is everything `protoc` judges in
//! its builder: field-number ranges, duplicate numbers and names, reserved
//! numbers and names, map key types and every type reference.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::text_out::{PieceOut, Pieces};
use wz_session_core::{put_pieces, sentence};

use crate::proto_lex::{span, Lexer, Pos, Punct, SyntaxError, Tok, Token};
pub use crate::proto_types::{
    Docs, FieldOption, Label, OptionValue, ScalarKind, Syntax, MAX_FIELD_NUMBER,
};

/// How deeply messages may be written inside one another.
///
/// The parser recurses once per level, and a `.proto` is text a person handed
/// over: without a bound, a file of nothing but `message A {` repeated is a
/// stack overflow in whatever thread called this library.
///
/// 31 is the limit of `protoc` 3.21, so that release and this parser refuse the
/// same file: MEASURED with protoc 3.21.12, a schema of 31 messages nested in
/// one another compiles and one of 32 is refused with "Reached maximum
/// recursion limit for nested messages" (and, unusually, without a line). It is
/// NOT every release's limit: protoc 3.12.4 compiles at least 128 levels, and
/// there this parser refuses what that `protoc` accepts. The bound stays 31
/// whichever `protoc` is installed. The oracle test in `wz-integration-tests`
/// measures the limit of the `protoc` it runs and holds the door to its own 31
/// on both sides, as a deliberate refusal where `protoc` is more permissive.
pub const MAX_MESSAGE_NESTING: usize = 31;

/// How a file imports another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportKind {
    Normal,
    Public,
}

/// One `import` statement.
#[derive(Clone, Debug)]
pub struct Import {
    pub path: String,
    pub kind: ImportKind,
    /// The `import` keyword, which is where `protoc` blames a missing file.
    pub pos: Pos,
}

/// A name and where it was written.
#[derive(Clone, Debug)]
pub struct Named {
    pub name: String,
    pub pos: Pos,
}

/// One enum value: its name, and the number the wire carries for it.
#[derive(Clone, Debug)]
pub struct EnumValue {
    pub name: Named,
    /// Wider than any legal number so that an illegal one (outside `i32`) is
    /// kept as written and judged by whoever uses the value, instead of being
    /// wrapped here.
    pub number: i128,
}

/// An enum: its names go to the symbol table, and its numbers to the value door.
#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: Named,
    pub values: Vec<EnumValue>,
}

/// A type reference as written, `.pkg.Outer.Inner` or `Inner`.
#[derive(Clone, Debug)]
pub struct TypeName {
    pub text: String,
    pub pos: Pos,
}

/// The value type of a map field.
#[derive(Clone, Debug)]
pub enum MapValue {
    Scalar(ScalarKind),
    Named(TypeName),
}

/// A `map<K, V>` field.
#[derive(Clone, Debug)]
pub struct MapType {
    /// Why the key type is not allowed, judged later (see the module doc).
    pub key_error: Option<String>,
    /// The key's kind when it is a legal one; `None` exactly when `key_error`
    /// is set.
    pub key: Option<ScalarKind>,
    pub value: MapValue,
}

/// What a field's type is: a scalar, a name still to be resolved, a map, or a
/// group.
#[derive(Clone, Debug)]
pub enum FieldType {
    /// A scalar keyword: no nested structure.
    Scalar(ScalarKind),
    /// A message or an enum, to be resolved.
    Named(TypeName),
    Map(MapType),
    /// A `group`: the type is the message of this name, written in the same
    /// message as the field (see the module documentation).
    Group(String),
}

/// One field.
#[derive(Clone, Debug)]
pub struct FieldDecl {
    pub name: Named,
    pub number: u64,
    pub number_pos: Pos,
    pub ty: FieldType,
    /// The first token of the type, where a map key problem is blamed.
    pub ty_pos: Pos,
    pub label: Label,
    /// The index in the message's `oneofs` of the oneof this field is a member
    /// of.
    pub oneof: Option<usize>,
    pub options: Vec<FieldOption>,
    pub docs: Docs,
}

/// One message.
#[derive(Clone, Debug)]
pub struct MessageDecl {
    pub name: Named,
    pub docs: Docs,
    /// The message's own `option` statements, in the order written.
    pub options: Vec<FieldOption>,
    pub oneofs: Vec<Named>,
    pub fields: Vec<FieldDecl>,
    pub nested: Vec<MessageDecl>,
    pub enums: Vec<EnumDecl>,
    /// Inclusive `(first, last)` ranges.
    pub reserved_ranges: Vec<(u64, u64)>,
    pub reserved_names: Vec<String>,
    /// The `extend` blocks written inside this message. They extend some other
    /// message; "inside" decides only which scope their names are looked up from.
    pub extends: Vec<ExtendDecl>,
}

/// One `extend X { ... }` block, as far as the linker needs it.
///
/// The block's fields are not kept as fields: they are extension fields,
/// declared in the scope the block is written in and not in the message it
/// extends, so the tree the declarations come from never holds them. What
/// matters is WHICH message the block extends, WHERE the block is, and the
/// NAMES of the extension fields it declares (an option written as `(name)`
/// is looked up among them).
#[derive(Clone, Debug)]
pub struct ExtendDecl {
    /// The `extend` keyword, where a block that turns out to matter is blamed.
    pub pos: Pos,
    /// The extended message as written.
    pub extendee: TypeName,
    /// The names of the block's fields, in the order written; never empty (the
    /// grammar refuses an empty block). `protoc` looks the extendee up from the
    /// full name of the extension field that carries it, so the FIRST name is
    /// the one the scope search starts from.
    pub fields: Vec<String>,
}

impl ExtendDecl {
    /// The name of the block's first field.
    pub fn first_field(&self) -> &str {
        self.fields.first().map_or("", String::as_str)
    }
}

/// One parsed file.
#[derive(Clone, Debug)]
pub struct FileAst {
    pub syntax: Syntax,
    pub package: Option<Named>,
    pub imports: Vec<Import>,
    pub messages: Vec<MessageDecl>,
    pub enums: Vec<EnumDecl>,
    pub services: Vec<Named>,
    /// The `extend` blocks written at the top level of the file.
    pub extends: Vec<ExtendDecl>,
    /// The file's own `option` statements, in the order written.
    pub options: Vec<FieldOption>,
}

/// A readable name for what a token is, for "expected X, found Y".
struct Found<'t, 'a>(&'t Tok<'a>);

wz_session_core::nested_pieces!(Found<'_, '_>);

impl Pieces for Found<'_, '_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self.0 {
            Tok::Ident(s) => put_pieces!(out, "`", *s, "`"),
            Tok::Int(n) => put_pieces!(out, "the number ", *n),
            Tok::Float => out.put("a floating-point number"),
            Tok::Str(_) => out.put("a string"),
            Tok::Sym(c) => put_pieces!(out, "`", *c, "`"),
            Tok::Eof => out.put("the end of the file"),
        }
    }
}

/// Where a field is written: a message body, a oneof inside one, or an
/// `extend` block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Message,
    Oneof,
    Extend,
}

struct Parser<'a> {
    src: &'a str,
    lex: Lexer<'a>,
    ahead: VecDeque<Result<Token<'a>, SyntaxError>>,
    syntax: Syntax,
    /// The comment that leads the declaration about to start: found in the gap
    /// after the last `;`, `{` or `}` that ended a declaration, which is where
    /// `protoc` looks for it.
    #[cfg(feature = "docs")]
    upcoming: Option<String>,
}

/// Parse one file.
///
/// The first problem is the only one reported: it is the one a person fixes
/// first, and later ones are often its consequence.
pub fn parse_file(src: &str) -> Result<FileAst, SyntaxError> {
    let mut p = Parser {
        src,
        lex: Lexer::new(src),
        ahead: VecDeque::new(),
        syntax: Syntax::Proto2,
        #[cfg(feature = "docs")]
        upcoming: None,
    };
    p.file()
}

impl<'a> Parser<'a> {
    fn fill(&mut self, n: usize) {
        while self.ahead.len() <= n {
            let next = self.lex.next_token();
            self.ahead.push_back(next);
        }
    }

    /// The next token without consuming it. A lexical error surfaces here,
    /// because here is where the parser first needs the token.
    fn peek(&mut self) -> Result<&Token<'a>, SyntaxError> {
        self.fill(0);
        match &self.ahead[0] {
            Ok(t) => Ok(t),
            Err(e) => Err(e.clone()),
        }
    }

    /// The token after the next, or `None` when it does not lex: the parser
    /// will meet that error itself when it consumes up to it.
    fn peek_second(&mut self) -> Option<&Token<'a>> {
        self.fill(1);
        self.ahead[1].as_ref().ok()
    }

    fn bump(&mut self) -> Result<Token<'a>, SyntaxError> {
        self.fill(0);
        match self.ahead.pop_front() {
            Some(t) => t,
            // `fill(0)` leaves at least one entry; this arm is unreachable but
            // total, so a future edit to `fill` cannot turn it into a panic.
            None => Err(SyntaxError::new(
                Pos { line: 1, col: 1 },
                "internal: no token",
            )),
        }
    }

    /// The text of a token as it was written.
    fn text_of(&self, t: &Token<'a>) -> Result<&'a str, SyntaxError> {
        span(self.src, t.start, t.end, t.pos)
    }

    /// A declaration has just ended: the `;` that ends a statement, the `{` that
    /// opens a block, or the `}` that closes one. Reads the gap after it and
    /// returns the comments that now belong to the declaration, as `protoc` does
    /// at the same three tokens: the comment that led it (found when the
    /// declaration before ended) and the one that trails it. The comment that
    /// leads the NEXT declaration is kept for it.
    ///
    /// Peeks the token after, which a lexical error there surfaces at, the place
    /// `protoc` meets it.
    #[cfg(feature = "docs")]
    fn end_decl(&mut self) -> Result<Docs, SyntaxError> {
        let next = self.peek()?;
        let (trailing, leading_next) = match &next.gap {
            Some(gap) => (gap.trailing.clone(), gap.leading.clone()),
            None => (None, None),
        };
        let leading = core::mem::replace(&mut self.upcoming, leading_next);
        Ok(Docs { leading, trailing })
    }

    /// A declaration has just ended, in a build that keeps no comment: the token
    /// after is peeked as the build that keeps them peeks it, so a lexical error
    /// surfaces at the same place, and the declaration has no comment.
    #[cfg(not(feature = "docs"))]
    fn end_decl(&mut self) -> Result<Docs, SyntaxError> {
        self.peek()?;
        Ok(Docs::default())
    }

    fn is_sym(&mut self, c: Punct) -> bool {
        matches!(self.peek(), Ok(t) if t.tok == Tok::Sym(c))
    }

    fn is_ident(&mut self, word: &str) -> bool {
        matches!(self.peek(), Ok(t) if t.tok == Tok::Ident(word))
    }

    fn expect_sym(&mut self, c: Punct, context: &str) -> Result<Pos, SyntaxError> {
        let t = self.bump()?;
        if t.tok == Tok::Sym(c) {
            Ok(t.pos)
        } else {
            Err(SyntaxError::new(
                t.pos,
                sentence!["expected `", c, "` ", context, ", found ", Found(&t.tok)],
            ))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<Named, SyntaxError> {
        let t = self.bump()?;
        match t.tok {
            Tok::Ident(s) => Ok(Named {
                name: String::from(s),
                pos: t.pos,
            }),
            other => Err(SyntaxError::new(
                t.pos,
                sentence!["expected ", what, ", found ", Found(&other)],
            )),
        }
    }

    /// `ident(.ident)*`, as one dotted string.
    fn dotted_name(&mut self, what: &str) -> Result<Named, SyntaxError> {
        let first = self.expect_ident(what)?;
        let mut name = first.name;
        while self.is_sym(Punct::DOT) {
            self.bump()?;
            let part = self.expect_ident(what)?;
            name.push('.');
            name.push_str(&part.name);
        }
        Ok(Named {
            name,
            pos: first.pos,
        })
    }

    /// One string literal, or several adjacent ones, as text.
    fn string_value(&mut self) -> Result<(String, Pos), SyntaxError> {
        let t = self.bump()?;
        let Tok::Str(mut bytes) = t.tok else {
            return Err(SyntaxError::new(
                t.pos,
                sentence!["expected a string, found ", Found(&t.tok)],
            ));
        };
        while matches!(self.peek(), Ok(n) if matches!(n.tok, Tok::Str(_))) {
            if let Tok::Str(more) = self.bump()?.tok {
                bytes.extend_from_slice(&more);
            }
        }
        String::from_utf8(bytes)
            .map(|s| (s, t.pos))
            .map_err(|_| SyntaxError::new(t.pos, "the string is not valid UTF-8"))
    }

    // ---- file level -------------------------------------------------------

    fn file(&mut self) -> Result<FileAst, SyntaxError> {
        let mut ast = FileAst {
            syntax: Syntax::Proto2,
            package: None,
            imports: Vec::new(),
            messages: Vec::new(),
            enums: Vec::new(),
            services: Vec::new(),
            extends: Vec::new(),
            options: Vec::new(),
        };
        // The comment in front of the first declaration leads it. Peeked in every
        // build, so a lexical error on the first token surfaces here.
        #[cfg(feature = "docs")]
        {
            self.upcoming = self.peek()?.gap.as_ref().and_then(|g| g.leading.clone());
        }
        #[cfg(not(feature = "docs"))]
        self.peek()?;
        if self.is_ident("syntax") {
            ast.syntax = self.syntax_statement()?;
            self.syntax = ast.syntax;
        }
        loop {
            let t = self.peek()?.clone();
            match t.tok {
                Tok::Eof => return Ok(ast),
                Tok::Sym(Punct::SEMICOLON) => {
                    self.bump()?;
                    self.end_decl()?;
                }
                Tok::Ident("import") => {
                    let import = self.import_statement()?;
                    ast.imports.push(import);
                }
                Tok::Ident("package") => {
                    self.bump()?;
                    if ast.package.is_some() {
                        return Err(SyntaxError::new(t.pos, "a file has one package statement"));
                    }
                    let name = self.dotted_name("a package name")?;
                    self.expect_sym(Punct::SEMICOLON, "after the package name")?;
                    self.end_decl()?;
                    ast.package = Some(name);
                }
                Tok::Ident("option") => {
                    let option = self.option_statement()?;
                    ast.options.push(option);
                }
                Tok::Ident("message") => {
                    let m = self.message(0)?;
                    ast.messages.push(m);
                }
                Tok::Ident("enum") => {
                    let e = self.enum_decl()?;
                    ast.enums.push(e);
                }
                Tok::Ident("service") => {
                    self.bump()?;
                    let name = self.expect_ident("a service name")?;
                    self.skip_braces("a service")?;
                    self.end_decl()?;
                    ast.services.push(name);
                }
                Tok::Ident("extend") => {
                    // A group in the block declares its message at the top
                    // level, beside the block: depth 0, like any top-level one.
                    let e = self.extend_block(0, &mut ast.messages)?;
                    ast.extends.push(e);
                }
                Tok::Ident("edition") => {
                    return Err(SyntaxError::new(
                        t.pos,
                        "editions are not supported: declare `syntax = \"proto2\";` or \
                         `syntax = \"proto3\";`",
                    ))
                }
                other => {
                    return Err(SyntaxError::new(
                        t.pos,
                        sentence![
                            "expected a top-level statement (`message`, `enum`, `import`, ...), \
                             found ",
                            Found(&other)
                        ],
                    ))
                }
            }
        }
    }

    fn syntax_statement(&mut self) -> Result<Syntax, SyntaxError> {
        self.bump()?;
        self.expect_sym(Punct::EQUALS, "after `syntax`")?;
        let (value, pos) = self.string_value()?;
        self.expect_sym(Punct::SEMICOLON, "after the syntax string")?;
        self.end_decl()?;
        match value.as_str() {
            "proto2" => Ok(Syntax::Proto2),
            "proto3" => Ok(Syntax::Proto3),
            other => Err(SyntaxError::new(
                pos,
                sentence![
                    "unrecognised syntax \"",
                    other,
                    "\": this reader knows \"proto2\" and \"proto3\""
                ],
            )),
        }
    }

    fn import_statement(&mut self) -> Result<Import, SyntaxError> {
        let at = self.bump()?;
        let mut kind = ImportKind::Normal;
        if self.is_ident("public") {
            self.bump()?;
            kind = ImportKind::Public;
        } else if self.is_ident("weak") {
            let weak = self.bump()?;
            return Err(SyntaxError::new(
                weak.pos,
                "`import weak` is not supported: a weak import is a dependency a build may \
                 leave out, so the names it would declare cannot be relied on",
            ));
        }
        let (path, _) = self.string_value()?;
        self.expect_sym(Punct::SEMICOLON, "after the imported path")?;
        self.end_decl()?;
        Ok(Import {
            path,
            kind,
            pos: at.pos,
        })
    }

    // ---- skipped constructs ----------------------------------------------

    /// Consume a `{ ... }` block, whatever is inside it, and report where it
    /// ended. The brace under the cursor opens it.
    fn skip_braces(&mut self, what: &str) -> Result<(), SyntaxError> {
        self.expect_sym(Punct::OPEN_BRACE, &sentence!["to open ", what])?;
        let mut depth = 1usize;
        loop {
            let t = self.bump()?;
            match t.tok {
                Tok::Eof => {
                    return Err(SyntaxError::new(
                        t.pos,
                        sentence!["end of file inside ", what, " (missing `}`)"],
                    ))
                }
                Tok::Sym(Punct::OPEN_BRACE) => depth += 1,
                Tok::Sym(Punct::CLOSE_BRACE) => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }

    /// `option name = value;` with the statement's own grammar.
    fn option_statement(&mut self) -> Result<FieldOption, SyntaxError> {
        self.bump()?;
        let option = self.option_assignment()?;
        self.expect_sym(Punct::SEMICOLON, "after the option")?;
        self.end_decl()?;
        Ok(option)
    }

    /// `name = value`, shared by option statements and `[...]` lists.
    ///
    /// Every option is kept, whatever its name and its value: the parser reads
    /// the statement's grammar and does not judge the option. Who acts on one
    /// (`packed` and `json_name` are acted on by the value door, an extension
    /// option by whoever knows its extension) decides what it may be.
    fn option_assignment(&mut self) -> Result<FieldOption, SyntaxError> {
        // The name: parts joined by dots, a part being an identifier or an
        // extension name in parentheses.
        let mut name = String::new();
        loop {
            if !name.is_empty() {
                name.push('.');
            }
            let t = self.bump()?;
            match t.tok {
                Tok::Ident(word) => name.push_str(word),
                Tok::Sym(Punct::OPEN_PAREN) => {
                    name.push('(');
                    loop {
                        let inner = self.bump()?;
                        match inner.tok {
                            Tok::Ident(word) => name.push_str(word),
                            Tok::Sym(Punct::DOT) => name.push('.'),
                            Tok::Sym(Punct::CLOSE_PAREN) => break,
                            other => {
                                return Err(SyntaxError::new(
                                    inner.pos,
                                    sentence![
                                        "expected `)` to close the extension name in an \
                                         option, found ",
                                        Found(&other)
                                    ],
                                ))
                            }
                        }
                    }
                    name.push(')');
                }
                other => {
                    return Err(SyntaxError::new(
                        t.pos,
                        sentence!["expected an option name, found ", Found(&other)],
                    ))
                }
            }
            if self.is_sym(Punct::DOT) {
                self.bump()?;
            } else {
                break;
            }
        }
        self.expect_sym(Punct::EQUALS, "after the option name")?;
        // The value: a signed identifier or number, strings, or an aggregate.
        let v = self.peek()?.clone();
        let value = match v.tok {
            Tok::Sym(Punct::MINUS) => {
                self.bump()?;
                let n = self.bump()?;
                match n.tok {
                    Tok::Int(magnitude) => OptionValue::Int(-i128::from(magnitude)),
                    Tok::Ident(word) => OptionValue::Ident(sentence!["-", word]),
                    Tok::Float => OptionValue::Float(sentence!["-", self.text_of(&n)?]),
                    other => {
                        return Err(SyntaxError::new(
                            n.pos,
                            sentence!["expected a number after `-`, found ", Found(&other)],
                        ))
                    }
                }
            }
            Tok::Ident(word) => {
                self.bump()?;
                OptionValue::Ident(String::from(word))
            }
            Tok::Int(n) => {
                self.bump()?;
                OptionValue::Int(i128::from(n))
            }
            Tok::Float => {
                self.bump()?;
                OptionValue::Float(String::from(self.text_of(&v)?))
            }
            Tok::Str(_) => OptionValue::Str(self.string_value()?.0),
            Tok::Sym(Punct::OPEN_BRACE) => {
                OptionValue::Aggregate(self.aggregate_text("an option value")?)
            }
            other => {
                return Err(SyntaxError::new(
                    v.pos,
                    sentence!["expected an option value, found ", Found(&other)],
                ))
            }
        };
        Ok(FieldOption {
            name,
            value,
            value_pos: v.pos,
        })
    }

    /// A `{ ... }` aggregate value, whatever is inside it, as the text between
    /// the outer braces, trimmed. The brace under the cursor opens it. The braces
    /// of a value do not end a declaration.
    fn aggregate_text(&mut self, what: &str) -> Result<String, SyntaxError> {
        let open = self.bump()?;
        if open.tok != Tok::Sym(Punct::OPEN_BRACE) {
            return Err(SyntaxError::new(
                open.pos,
                sentence!["expected `{` to open ", what, ", found ", Found(&open.tok)],
            ));
        }
        let mut depth = 1usize;
        loop {
            let t = self.bump()?;
            match t.tok {
                Tok::Eof => {
                    return Err(SyntaxError::new(
                        t.pos,
                        sentence!["end of file inside ", what, " (missing `}`)"],
                    ))
                }
                Tok::Sym(Punct::OPEN_BRACE) => depth += 1,
                Tok::Sym(Punct::CLOSE_BRACE) => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(String::from(
                            span(self.src, open.end, t.start, open.pos)?.trim(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    /// `[name = value, ...]` after a field or an enum value, every entry in the
    /// order written.
    fn bracketed_options(&mut self) -> Result<Vec<FieldOption>, SyntaxError> {
        self.expect_sym(Punct::OPEN_BRACKET, "to open the options")?;
        let mut kept = Vec::new();
        loop {
            kept.push(self.option_assignment()?);
            let t = self.bump()?;
            match t.tok {
                Tok::Sym(Punct::COMMA) => {}
                Tok::Sym(Punct::CLOSE_BRACKET) => return Ok(kept),
                other => {
                    return Err(SyntaxError::new(
                        t.pos,
                        sentence!["expected `,` or `]` in the options, found ", Found(&other)],
                    ))
                }
            }
        }
    }

    // ---- enums ------------------------------------------------------------

    fn enum_decl(&mut self) -> Result<EnumDecl, SyntaxError> {
        self.bump()?;
        let name = self.expect_ident("an enum name")?;
        self.expect_sym(Punct::OPEN_BRACE, "to open the enum")?;
        self.end_decl()?;
        let mut values = Vec::new();
        loop {
            let t = self.peek()?.clone();
            match t.tok {
                Tok::Sym(Punct::CLOSE_BRACE) => {
                    self.bump()?;
                    self.end_decl()?;
                    return Ok(EnumDecl { name, values });
                }
                Tok::Eof => {
                    return Err(SyntaxError::new(
                        t.pos,
                        "end of file inside an enum (missing `}`)",
                    ))
                }
                Tok::Sym(Punct::SEMICOLON) => {
                    self.bump()?;
                    self.end_decl()?;
                }
                Tok::Ident("option") => {
                    self.option_statement()?;
                }
                Tok::Ident("reserved") => {
                    // Ranges and names, in a grammar of numbers, `to`, `max`,
                    // commas and strings; nothing here names a declared value.
                    self.bump()?;
                    loop {
                        let r = self.bump()?;
                        match r.tok {
                            Tok::Sym(Punct::SEMICOLON) => break,
                            Tok::Eof => {
                                return Err(SyntaxError::new(
                                    r.pos,
                                    "end of file inside an enum reservation (missing `;`)",
                                ))
                            }
                            _ => {}
                        }
                    }
                    self.end_decl()?;
                }
                Tok::Ident(_) => {
                    let value = self.expect_ident("an enum value name")?;
                    self.expect_sym(Punct::EQUALS, "after the enum value name")?;
                    let negative = self.is_sym(Punct::MINUS);
                    if negative {
                        self.bump()?;
                    }
                    let n = self.bump()?;
                    let Tok::Int(magnitude) = n.tok else {
                        return Err(SyntaxError::new(
                            n.pos,
                            sentence!["expected the enum value's number, found ", Found(&n.tok)],
                        ));
                    };
                    if self.is_sym(Punct::OPEN_BRACKET) {
                        self.bracketed_options()?;
                    }
                    self.expect_sym(Punct::SEMICOLON, "after the enum value")?;
                    self.end_decl()?;
                    let number = i128::from(magnitude);
                    values.push(EnumValue {
                        name: value,
                        number: if negative { -number } else { number },
                    });
                }
                other => {
                    return Err(SyntaxError::new(
                        t.pos,
                        sentence!["expected an enum value, found ", Found(&other)],
                    ))
                }
            }
        }
    }

    // ---- messages ---------------------------------------------------------

    fn message(&mut self, depth: usize) -> Result<MessageDecl, SyntaxError> {
        let keyword = self.bump()?;
        if depth >= MAX_MESSAGE_NESTING {
            return Err(SyntaxError::new(
                keyword.pos,
                sentence![
                    "messages are nested more than ",
                    MAX_MESSAGE_NESTING,
                    " levels deep"
                ],
            ));
        }
        let name = self.expect_ident("a message name")?;
        self.message_body(name, depth)
    }

    /// A message's `{ ... }` once its name is known: the body of a `message`
    /// statement, and of a `group`, which is a message written inside a field.
    /// `depth` is how deeply the message itself is nested, as in
    /// [`Self::message`].
    fn message_body(&mut self, name: Named, depth: usize) -> Result<MessageDecl, SyntaxError> {
        self.expect_sym(Punct::OPEN_BRACE, "to open the message")?;
        // A message's comments are the ones around its `{`: the comment before
        // its keyword, and the one after the brace.
        let docs = self.end_decl()?;
        let mut msg = MessageDecl {
            name,
            docs,
            options: Vec::new(),
            oneofs: Vec::new(),
            fields: Vec::new(),
            nested: Vec::new(),
            enums: Vec::new(),
            reserved_ranges: Vec::new(),
            reserved_names: Vec::new(),
            extends: Vec::new(),
        };
        loop {
            let t = self.peek()?.clone();
            match t.tok {
                Tok::Sym(Punct::CLOSE_BRACE) => {
                    self.bump()?;
                    self.end_decl()?;
                    return Ok(msg);
                }
                Tok::Eof => {
                    return Err(SyntaxError::new(
                        t.pos,
                        "end of file inside a message (missing `}`)",
                    ))
                }
                Tok::Sym(Punct::SEMICOLON) => {
                    self.bump()?;
                    self.end_decl()?;
                }
                Tok::Ident("message") => {
                    let nested = self.message(depth + 1)?;
                    msg.nested.push(nested);
                }
                Tok::Ident("enum") => {
                    let e = self.enum_decl()?;
                    msg.enums.push(e);
                }
                Tok::Ident("extend") => {
                    let e = self.extend_block(depth + 1, &mut msg.nested)?;
                    msg.extends.push(e);
                }
                Tok::Ident("option") => {
                    let option = self.option_statement()?;
                    msg.options.push(option);
                }
                Tok::Ident("extensions") => self.extensions(t.pos)?,
                Tok::Ident("reserved") => self.reserved(&mut msg)?,
                Tok::Ident("oneof") => self.oneof(&mut msg, depth)?,
                _ => {
                    let f = self.field(Scope::Message, depth + 1, &mut msg.nested)?;
                    msg.fields.push(f);
                }
            }
        }
    }

    fn oneof(&mut self, msg: &mut MessageDecl, depth: usize) -> Result<(), SyntaxError> {
        self.bump()?;
        let name = self.expect_ident("a oneof name")?;
        self.expect_sym(Punct::OPEN_BRACE, "to open the oneof")?;
        self.end_decl()?;
        msg.oneofs.push(name);
        let index = msg.oneofs.len() - 1;
        loop {
            let t = self.peek()?.clone();
            match t.tok {
                Tok::Sym(Punct::CLOSE_BRACE) => {
                    self.bump()?;
                    self.end_decl()?;
                    return Ok(());
                }
                Tok::Eof => {
                    return Err(SyntaxError::new(
                        t.pos,
                        "end of file inside a oneof (missing `}`)",
                    ))
                }
                Tok::Sym(Punct::SEMICOLON) => {
                    self.bump()?;
                    self.end_decl()?;
                }
                Tok::Ident("option") => {
                    self.option_statement()?;
                }
                _ => {
                    let mut f = self.field(Scope::Oneof, depth + 1, &mut msg.nested)?;
                    f.oneof = Some(index);
                    msg.fields.push(f);
                }
            }
        }
    }

    /// `extensions 100 to 199, 300;`. The ranges are accepted and ignored: the
    /// fields that fill them are declared by `extend` blocks, which name no
    /// field of this message.
    fn extensions(&mut self, keyword: Pos) -> Result<(), SyntaxError> {
        self.bump()?;
        let first = self.peek()?.pos;
        if self.syntax == Syntax::Proto3 {
            return Err(SyntaxError::new(
                first,
                "extension ranges are not allowed in proto3",
            ));
        }
        let mut ranges = Vec::new();
        self.ranges(&mut ranges)?;
        if ranges.is_empty() {
            return Err(SyntaxError::new(
                keyword,
                "`extensions` needs at least one range",
            ));
        }
        if self.is_sym(Punct::OPEN_BRACKET) {
            self.bracketed_options()?;
        }
        self.expect_sym(Punct::SEMICOLON, "after the extension ranges")?;
        self.end_decl()?;
        Ok(())
    }

    /// `reserved 2, 15, 9 to 11;` or `reserved "foo", "bar";`.
    fn reserved(&mut self, msg: &mut MessageDecl) -> Result<(), SyntaxError> {
        self.bump()?;
        let t = self.peek()?.clone();
        match t.tok {
            Tok::Str(_) => loop {
                let (name, _) = self.string_value()?;
                msg.reserved_names.push(name);
                if self.is_sym(Punct::COMMA) {
                    self.bump()?;
                } else {
                    break;
                }
            },
            Tok::Int(_) => {
                let mut ranges = Vec::new();
                self.ranges(&mut ranges)?;
                msg.reserved_ranges.extend(ranges);
            }
            other => {
                return Err(SyntaxError::new(
                    t.pos,
                    sentence![
                        "expected a field number range or a quoted field name after `reserved`, \
                         found ",
                        Found(&other)
                    ],
                ))
            }
        }
        self.expect_sym(Punct::SEMICOLON, "after the reservation")?;
        self.end_decl()?;
        Ok(())
    }

    /// `N`, `N to M` or `N to max`, comma separated.
    fn ranges(&mut self, out: &mut Vec<(u64, u64)>) -> Result<(), SyntaxError> {
        loop {
            let a = self.bump()?;
            let Tok::Int(first) = a.tok else {
                return Err(SyntaxError::new(
                    a.pos,
                    sentence!["expected a field number, found ", Found(&a.tok)],
                ));
            };
            let mut last = first;
            if self.is_ident("to") {
                self.bump()?;
                let b = self.bump()?;
                last = match b.tok {
                    Tok::Int(n) => n,
                    Tok::Ident("max") => MAX_FIELD_NUMBER,
                    other => {
                        return Err(SyntaxError::new(
                            b.pos,
                            sentence![
                                "expected a field number or `max` after `to`, found ",
                                Found(&other)
                            ],
                        ))
                    }
                };
            }
            out.push((first, last));
            if self.is_sym(Punct::COMMA) {
                self.bump()?;
            } else {
                return Ok(());
            }
        }
    }

    /// One field, with its label if the scope has one.
    ///
    /// A `group` declares a message as well as a field. The field is returned;
    /// the message is pushed onto `groups`, the list of the scope the field is
    /// written in, and is `body_depth` levels deep (the same count
    /// [`Self::message`] takes), so a group's body counts against
    /// `MAX_MESSAGE_NESTING` as a nested `message` does.
    fn field(
        &mut self,
        scope: Scope,
        body_depth: usize,
        groups: &mut Vec<MessageDecl>,
    ) -> Result<FieldDecl, SyntaxError> {
        let first = self.peek()?.clone();
        let label = match first.tok {
            Tok::Ident(w @ ("optional" | "required" | "repeated")) => Some(w),
            _ => None,
        };
        let field_label = match label {
            Some("optional") => Label::Optional,
            Some("required") => Label::Required,
            Some("repeated") => Label::Repeated,
            _ => Label::Implicit,
        };
        if label.is_some() {
            if scope == Scope::Oneof {
                return Err(SyntaxError::new(
                    first.pos,
                    "fields in a oneof must not have a label (required / optional / repeated)",
                ));
            }
            self.bump()?;
            if label == Some("required") && self.syntax == Syntax::Proto3 {
                // Blamed at the type that follows the label, which is the token
                // `protoc` points at.
                let at = self.peek()?.pos;
                return Err(SyntaxError::new(
                    at,
                    "required fields are not allowed in proto3",
                ));
            }
        } else if scope != Scope::Oneof && self.syntax == Syntax::Proto2 {
            // A map field has no label even in proto2, and `protoc` accepts it
            // (in an `extend` block it refuses it for being a map instead).
            let is_map = self.is_ident("map")
                && self
                    .peek_second()
                    .is_some_and(|t| t.tok == Tok::Sym(Punct::LESS));
            if !is_map {
                return Err(SyntaxError::new(
                    first.pos,
                    "expected `required`, `optional` or `repeated` before the type (proto2 fields \
                     are labelled; declare `syntax = \"proto3\";` to drop the label)",
                ));
            }
        }

        let ty_pos = self.peek()?.pos;
        let ty = if self.is_ident("map")
            && self
                .peek_second()
                .is_some_and(|t| t.tok == Tok::Sym(Punct::LESS))
        {
            if label.is_some() {
                return Err(SyntaxError::new(
                    ty_pos,
                    "labels (required / optional / repeated) are not allowed on map fields",
                ));
            }
            if scope == Scope::Oneof {
                return Err(SyntaxError::new(
                    ty_pos,
                    "map fields are not allowed in a oneof",
                ));
            }
            if scope == Scope::Extend {
                // Blamed at the `<`, the token `protoc` points at.
                let at = self.peek_second().map_or(ty_pos, |t| t.pos);
                return Err(SyntaxError::new(
                    at,
                    "map fields are not allowed to be extensions",
                ));
            }
            FieldType::Map(self.map_type()?)
        } else if self.is_ident("group") {
            let mut group = self.group_field(body_depth, groups)?;
            group.label = field_label;
            return Ok(group);
        } else {
            self.type_name("a field type")?
        };

        let name = self.expect_ident("a field name")?;
        self.expect_sym(Punct::EQUALS, "after the field name")?;
        let (number, number_pos) = self.field_number()?;
        let options = if self.is_sym(Punct::OPEN_BRACKET) {
            self.bracketed_options()?
        } else {
            Vec::new()
        };
        self.expect_sym(Punct::SEMICOLON, "after the field")?;
        let docs = self.end_decl()?;
        Ok(FieldDecl {
            name,
            number,
            number_pos,
            ty,
            ty_pos,
            label: field_label,
            oneof: None,
            options,
            docs,
        })
    }

    /// The number after a field's `=`, and where it was written.
    fn field_number(&mut self) -> Result<(u64, Pos), SyntaxError> {
        let n = self.bump()?;
        let Tok::Int(number) = n.tok else {
            return Err(SyntaxError::new(
                n.pos,
                sentence!["expected the field number, found ", Found(&n.tok)],
            ));
        };
        Ok((number, n.pos))
    }

    /// `group Name = N [options] { ... }` with the cursor on `group`.
    ///
    /// Everything but the last step is `protoc`'s own parser, read off its
    /// behaviour: proto3 has no groups; the name starts with a capital letter;
    /// the options come before the body; a `;` where the body should start is
    /// "missing group body". The field is named for the group in lower case
    /// (MEASURED, protoc 3.21.12: `group FooBar_Baz` is the field `foobar_baz`
    /// of type `.M.FooBar_Baz`), and the message goes into `groups`, the list of
    /// the scope the group is written in.
    fn group_field(
        &mut self,
        body_depth: usize,
        groups: &mut Vec<MessageDecl>,
    ) -> Result<FieldDecl, SyntaxError> {
        let keyword = self.bump()?;
        if self.syntax == Syntax::Proto3 {
            return Err(SyntaxError::new(
                keyword.pos,
                "groups are not supported in proto3 syntax",
            ));
        }
        let name = self.expect_ident("a group name")?;
        if !name.name.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Err(SyntaxError::new(
                name.pos,
                "group names must start with a capital letter",
            ));
        }
        self.expect_sym(Punct::EQUALS, "after the group name")?;
        let (number, number_pos) = self.field_number()?;
        let options = if self.is_sym(Punct::OPEN_BRACKET) {
            self.bracketed_options()?
        } else {
            Vec::new()
        };
        let open = self.peek()?.clone();
        if open.tok != Tok::Sym(Punct::OPEN_BRACE) {
            return Err(SyntaxError::new(
                open.pos,
                sentence![
                    "missing group body: expected `{` after the group's number, found ",
                    Found(&open.tok)
                ],
            ));
        }
        if body_depth >= MAX_MESSAGE_NESTING {
            return Err(SyntaxError::new(
                keyword.pos,
                sentence![
                    "messages are nested more than ",
                    MAX_MESSAGE_NESTING,
                    " levels deep"
                ],
            ));
        }
        let body = self.message_body(name.clone(), body_depth)?;
        // The group is one declaration with two faces, a field and a message, and
        // the comments around its `{` are on both.
        let docs = body.docs.clone();
        groups.push(body);
        Ok(FieldDecl {
            name: Named {
                name: name.name.to_ascii_lowercase(),
                pos: name.pos,
            },
            number,
            number_pos,
            ty: FieldType::Group(name.name),
            ty_pos: keyword.pos,
            // The caller knows the label the group was written with.
            label: Label::Implicit,
            oneof: None,
            options,
            docs,
        })
    }

    /// `extend Name { field... }` with the cursor on `extend`.
    ///
    /// The grammar is `protoc`'s: the block holds fields and nothing else (no
    /// option, no nested message, no stray `;`) and at least one of them, so
    /// `extend X {}` is a syntax error at the `}`. Labels follow the file's
    /// syntax as they do in a message. A `group` in the block pushes its message
    /// onto `groups`, the scope the BLOCK is written in. The fields themselves
    /// are dropped (see [`ExtendDecl`]); their names are kept, in order.
    fn extend_block(
        &mut self,
        body_depth: usize,
        groups: &mut Vec<MessageDecl>,
    ) -> Result<ExtendDecl, SyntaxError> {
        let keyword = self.bump()?;
        let extendee = self.raw_type("the name of the message to extend")?;
        if ScalarKind::from_keyword(&extendee.text).is_some() {
            return Err(SyntaxError::new(
                extendee.pos,
                sentence![
                    "expected a message type to extend, found the scalar type `",
                    extendee.text,
                    "`"
                ],
            ));
        }
        self.expect_sym(Punct::OPEN_BRACE, "to open the extend block")?;
        self.end_decl()?;
        let mut fields = Vec::new();
        loop {
            let at = self.peek()?.clone();
            if at.tok == Tok::Eof {
                return Err(SyntaxError::new(
                    at.pos,
                    "end of file inside an extend block (missing `}`)",
                ));
            }
            let field = self.field(Scope::Extend, body_depth, groups)?;
            fields.push(field.name.name);
            if self.is_sym(Punct::CLOSE_BRACE) {
                self.bump()?;
                self.end_decl()?;
                return Ok(ExtendDecl {
                    pos: keyword.pos,
                    extendee,
                    fields,
                });
            }
        }
    }

    /// A type reference as written: a scalar keyword, or a possibly dotted,
    /// possibly absolute name.
    fn raw_type(&mut self, what: &str) -> Result<TypeName, SyntaxError> {
        let first = self.peek()?.clone();
        let mut text = String::new();
        if first.tok == Tok::Sym(Punct::DOT) {
            self.bump()?;
            text.push('.');
        }
        let head = self.expect_ident(what)?;
        text.push_str(&head.name);
        while self.is_sym(Punct::DOT) {
            self.bump()?;
            let part = self.expect_ident("a name after `.`")?;
            text.push('.');
            text.push_str(&part.name);
        }
        Ok(TypeName {
            text,
            pos: first.pos,
        })
    }

    /// [`Self::raw_type`], sorted into a scalar (nothing to resolve) and a
    /// name (a message or an enum, resolved by the linker).
    fn type_name(&mut self, what: &str) -> Result<FieldType, SyntaxError> {
        let raw = self.raw_type(what)?;
        Ok(match ScalarKind::from_keyword(&raw.text) {
            Some(kind) => FieldType::Scalar(kind),
            None => FieldType::Named(raw),
        })
    }

    /// `map<K, V>` with the cursor on `map`.
    fn map_type(&mut self) -> Result<MapType, SyntaxError> {
        self.bump()?;
        self.expect_sym(Punct::LESS, "after `map`")?;
        let key_text = self.raw_type("the map's key type")?;
        let key = ScalarKind::from_keyword(&key_text.text).filter(|k| k.may_key_a_map());
        let key_error = key.is_none().then(|| {
            sentence![
                "`",
                key_text.text,
                "` cannot be a map key: a key must be an integral type or `string`"
            ]
        });
        self.expect_sym(Punct::COMMA, "between the map's key and value types")?;
        let value = match self.type_name("the map's value type")? {
            FieldType::Scalar(kind) => MapValue::Scalar(kind),
            FieldType::Named(t) => MapValue::Named(t),
            // `type_name` reads a scalar keyword or a name and nothing else.
            FieldType::Map(_) | FieldType::Group(_) => {
                return Err(SyntaxError::new(
                    key_text.pos,
                    "internal: a map value type was read as a map or a group",
                ))
            }
        };
        self.expect_sym(Punct::GREATER, "to close the map type")?;
        Ok(MapType {
            key_error,
            key,
            value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    fn parse(src: &str) -> FileAst {
        parse_file(src).unwrap_or_else(|e| panic!("{src}\n=> {e:?}"))
    }

    fn fail(src: &str) -> SyntaxError {
        parse_file(src).expect_err("the text must not parse")
    }

    #[test]
    fn a_file_without_a_syntax_statement_is_proto2() {
        assert_eq!(parse("message M {}").syntax, Syntax::Proto2);
        assert_eq!(parse("syntax = \"proto3\";").syntax, Syntax::Proto3);
    }

    #[test]
    fn a_message_keeps_its_fields_nesting_and_oneofs() {
        let ast = parse(
            r#"syntax = "proto3";
               package a.b;
               message M {
                 int32 x = 1;
                 repeated N n = 2 [deprecated = true];
                 oneof pick { string s = 3; int64 i = 4; }
                 map<string, N> by = 5;
                 message N { bool ok = 1; }
                 enum E { Z = 0; ONE = 1 [deprecated = true]; }
                 reserved 7, 9 to 11, 20 to max;
                 reserved "gone";
               }"#,
        );
        let m = &ast.messages[0];
        assert_eq!(ast.package.as_ref().map(|p| p.name.as_str()), Some("a.b"));
        let numbers: Vec<_> = m
            .fields
            .iter()
            .map(|f| (f.name.name.as_str(), f.number))
            .collect();
        assert_eq!(numbers, [("x", 1), ("n", 2), ("s", 3), ("i", 4), ("by", 5)]);
        assert_eq!(m.oneofs[0].name, "pick");
        assert_eq!(m.nested[0].name.name, "N");
        assert_eq!(m.enums[0].values.len(), 2);
        assert_eq!(m.reserved_ranges, [(7, 7), (9, 11), (20, MAX_FIELD_NUMBER)]);
        assert_eq!(m.reserved_names, ["gone"]);
    }

    #[test]
    fn a_proto2_map_field_needs_no_label_and_other_fields_do() {
        parse("syntax = \"proto2\"; message M { map<string, int32> m = 1; }");
        let e = fail("syntax = \"proto2\";\nmessage M {\n  int32 a = 1;\n}");
        assert_eq!(e.pos.line, 3);
        assert!(e.reason.contains("`required`, `optional` or `repeated`"));
    }

    #[test]
    fn options_and_services_are_skipped_with_their_own_grammar() {
        parse(
            r#"syntax = "proto3";
               option java_package = "x";
               option (my.ext).field = { a: 1 b: [1, 2] c { d: "}" } };
               option go = -1;
               service S { rpc A(Q) returns (R) { option deprecated = true; } }
               message M { option deprecated = true; int32 a = 1 [(x.y) = "v", json_name = "z"]; }"#,
        );
    }

    #[test]
    fn an_option_missing_its_semicolon_does_not_swallow_the_next_field() {
        let e = fail(
            "syntax = \"proto3\";\nmessage M {\n  option deprecated = true\n  int32 a = 1;\n}",
        );
        assert_eq!(e.pos.line, 4);
        assert!(e.reason.contains("expected `;`"));
    }

    #[test]
    fn weak_imports_and_editions_are_refused_with_a_reason() {
        let e = fail("syntax = \"proto3\";\nimport weak \"a.proto\";");
        assert_eq!(e.pos.line, 2);
        assert!(e.reason.contains("import weak"));

        let e = fail("edition = \"2023\";");
        assert!(e.reason.contains("editions are not supported"));
    }

    #[test]
    fn syntax_errors_name_the_token_that_is_wrong() {
        let e = fail("syntax = \"proto3\";\nmessage M {\n  int32 a = 1\n  int32 b = 2;\n}");
        assert_eq!((e.pos.line, e.pos.col), (4, 3));
        assert!(e.reason.contains("expected `;`"));

        let e = fail("syntax = \"proto3\";\nmessage M {\n  int32 = 1;\n}");
        assert_eq!(e.pos.line, 3);
        assert!(e.reason.contains("a field name"));

        let e = fail("syntax = \"proto3\";\nmessage {\n}");
        assert_eq!(e.pos.line, 2);
        assert!(e.reason.contains("a message name"));

        let e = fail("syntax = \"proto3\";\nmessage M {\n  int32 a = -1;\n}");
        assert_eq!(e.pos.line, 3);
        assert!(e.reason.contains("the field number"));

        let e = fail("syntax = \"proto3\";\nfoo bar;");
        assert_eq!(e.pos.line, 2);
        assert!(e.reason.contains("top-level statement"));

        let e = fail("syntax = \"proto3\";\nmessage M {\n  int32 a = 1;\n}\n}\n");
        assert_eq!(e.pos.line, 5);

        let e = fail("syntax = \"proto3\";\nmessage M {\n  int32 a = 1;\n");
        assert!(e.reason.contains("missing `}`"));
    }

    #[test]
    fn a_syntax_statement_is_checked_and_a_package_is_once() {
        let e = fail("syntax = \"proto4\";");
        assert_eq!((e.pos.line, e.pos.col), (1, 10));
        assert!(e.reason.contains("proto4"));
        let e = fail("syntax = \"proto3\";\npackage a;\npackage b;");
        assert_eq!(e.pos.line, 3);
        let e = fail("syntax = \"proto3\"\nmessage M {}");
        assert_eq!(e.pos.line, 2);
    }

    #[test]
    fn proto3_refuses_required_and_extension_ranges_and_labels_in_a_oneof() {
        let e = fail("syntax = \"proto3\";\nmessage M {\n  required int32 a = 1;\n}");
        assert_eq!((e.pos.line, e.pos.col), (3, 12));
        let e = fail("syntax = \"proto3\";\nmessage M {\n  extensions 100 to 199;\n}");
        assert_eq!((e.pos.line, e.pos.col), (3, 14));
        let e = fail(
            "syntax = \"proto3\";\nmessage M {\n  oneof o {\n    repeated int32 a = 1;\n  }\n}",
        );
        assert_eq!((e.pos.line, e.pos.col), (4, 5));
        let e = fail("syntax = \"proto3\";\nmessage M {\n  repeated map<int32, int32> a = 1;\n}");
        assert_eq!(e.pos.line, 3);
    }

    #[test]
    fn messages_nested_past_the_bound_are_refused_without_overflowing_the_stack() {
        let mut src = String::from("syntax = \"proto3\";\n");
        for i in 0..100_000 {
            src.push_str(&format!("message M{i} {{\n"));
        }
        let e = fail(&src);
        assert!(e.reason.contains("nested more than"));
        assert_eq!(e.pos.line as usize, MAX_MESSAGE_NESTING + 2);
    }

    #[test]
    fn a_lexical_error_after_a_syntax_error_is_not_the_one_reported() {
        // The syntax error is at line 2; the unterminated string is at line 3.
        // A parser that lexed first would report line 3.
        let e = fail("syntax = \"proto3\";\nmessage M { int32 = 1; }\n\"never closed");
        assert_eq!(e.pos.line, 2);
    }

    #[test]
    fn a_reserved_statement_must_say_what_it_reserves() {
        let e = fail("syntax = \"proto3\";\nmessage M {\n  reserved a;\n}");
        assert_eq!(e.pos.line, 3);
        let e = fail("syntax = \"proto3\";\nmessage M {\n  reserved \"a\", 5;\n}");
        assert_eq!(e.pos.line, 3);
    }

    #[test]
    fn a_map_key_that_is_not_integral_or_string_is_recorded_for_the_linker() {
        let ast = parse("syntax = \"proto3\"; message M { map<Foo, int32> a = 1; }");
        let FieldType::Map(map) = &ast.messages[0].fields[0].ty else {
            panic!("a map field");
        };
        assert!(map.key_error.is_some());
        // `float` is a scalar keyword but not a key: the linker judges it, so
        // the parser does not report it ahead of an earlier syntax error.
        let ast = parse("syntax = \"proto3\"; message M { map<float, int32> a = 1; }");
        let FieldType::Map(map) = &ast.messages[0].fields[0].ty else {
            panic!("a map field");
        };
        assert!(map.key_error.is_some());
        let ast = parse("syntax = \"proto3\"; message M { map<fixed64, int32> a = 1; }");
        let FieldType::Map(map) = &ast.messages[0].fields[0].ty else {
            panic!("a map field");
        };
        assert!(map.key_error.is_none());
    }

    fn names(fields: &[FieldDecl]) -> Vec<(&str, u64)> {
        fields
            .iter()
            .map(|f| (f.name.name.as_str(), f.number))
            .collect()
    }

    #[test]
    fn a_group_is_a_lower_case_field_and_a_message_beside_it() {
        let ast = parse(
            "syntax = \"proto2\";\nmessage M {\n  optional group FooBar_Baz = 3 [deprecated = true] {\n    optional int32 x = 2;\n  };\n  optional int32 y = 4;\n}",
        );
        let m = &ast.messages[0];
        // MEASURED, protoc 3.21.12: the field is the group's name in lower case.
        assert_eq!(names(&m.fields), [("foobar_baz", 3), ("y", 4)]);
        let FieldType::Group(group) = &m.fields[0].ty else {
            panic!("a group field");
        };
        assert_eq!(group, "FooBar_Baz");
        // The field is blamed at the `group` keyword, its name where it was written.
        assert_eq!((m.fields[0].ty_pos.line, m.fields[0].ty_pos.col), (3, 12));
        assert_eq!(
            (m.fields[0].name.pos.line, m.fields[0].name.pos.col),
            (3, 18)
        );
        // The message is the group's own name, with the group's fields, beside it.
        assert_eq!(m.nested.len(), 1);
        assert_eq!(m.nested[0].name.name, "FooBar_Baz");
        assert_eq!(names(&m.nested[0].fields), [("x", 2)]);
    }

    #[test]
    fn a_group_in_a_oneof_or_in_a_group_declares_its_message_in_the_enclosing_message() {
        let ast = parse(
            "syntax = \"proto2\";\nmessage M {\n  oneof o {\n    group G = 1 { optional group In = 3 { optional int32 z = 4; } optional int32 a = 2; }\n    int32 y = 5;\n  }\n}",
        );
        let m = &ast.messages[0];
        assert_eq!(names(&m.fields), [("g", 1), ("y", 5)]);
        assert_eq!(m.nested.len(), 1, "only G is a message of M");
        let g = &m.nested[0];
        assert_eq!(names(&g.fields), [("in", 3), ("a", 2)]);
        assert_eq!(g.nested[0].name.name, "In");
        assert_eq!(names(&g.nested[0].fields), [("z", 4)]);
    }

    #[test]
    fn an_extend_block_keeps_its_extendee_and_where_it_is_and_no_field() {
        let ast = parse(
            "syntax = \"proto2\";\nextend .a.B {\n  optional int32 x = 100;\n  optional int32 y = 101;\n}\nmessage M {\n  extend C { optional int32 z = 5; }\n  optional int32 w = 1;\n}",
        );
        assert_eq!(ast.extends.len(), 1);
        let top = &ast.extends[0];
        assert_eq!((top.pos.line, top.pos.col), (2, 1), "the `extend` keyword");
        assert_eq!(top.extendee.text, ".a.B");
        assert_eq!(
            (top.extendee.pos.line, top.extendee.pos.col),
            (2, 8),
            "the extendee, where an unresolved one is blamed"
        );
        assert_eq!(
            top.fields,
            ["x", "y"],
            "every field name, in the order written"
        );
        assert_eq!(top.first_field(), "x");
        let m = &ast.messages[0];
        assert_eq!(m.extends.len(), 1);
        assert_eq!((m.extends[0].pos.line, m.extends[0].pos.col), (7, 3));
        assert_eq!(m.extends[0].extendee.text, "C");
        assert_eq!(m.extends[0].fields, ["z"]);
        assert_eq!(
            names(&m.fields),
            [("w", 1)],
            "an extension field is not a field of the message that holds the block"
        );
    }

    #[test]
    fn a_group_in_an_extend_block_declares_its_message_in_the_scope_of_the_block() {
        let ast = parse(
            "syntax = \"proto2\";\nextend B {\n  optional group G = 100 { optional int32 q = 1; }\n}\nmessage M {\n  extend B { optional group H = 101 { optional int32 r = 1; } }\n}",
        );
        let top: Vec<&str> = ast.messages.iter().map(|m| m.name.name.as_str()).collect();
        assert_eq!(top, ["G", "M"], "the file-level block's group is top level");
        assert_eq!(ast.extends[0].fields, ["g"]);
        let m = &ast.messages[1];
        assert!(m.fields.is_empty());
        assert_eq!(m.nested.len(), 1);
        assert_eq!(m.nested[0].name.name, "H");
        assert_eq!(m.extends[0].fields, ["h"]);
    }

    #[test]
    fn an_extend_block_is_read_with_the_grammar_protoc_reads_it_with() {
        // Each position is the one `protoc` 3.21.12 reports for the same text.
        let cases: &[(&str, usize, usize, &str)] = &[
            (
                "syntax = \"proto2\";\nextend B {\n}",
                3,
                1,
                "`required`, `optional` or `repeated`",
            ),
            ("syntax = \"proto3\";\nextend B {\n}", 3, 1, "a field type"),
            (
                "syntax = \"proto2\";\nextend B {\n  int32 a = 1;\n}",
                3,
                3,
                "`required`, `optional` or `repeated`",
            ),
            (
                "syntax = \"proto2\";\nextend B {\n  optional int32 a = 1;\n  ;\n}",
                4,
                3,
                "`required`, `optional` or `repeated`",
            ),
            (
                "syntax = \"proto2\";\nextend B {\n  option deprecated = true;\n}",
                3,
                3,
                "`required`, `optional` or `repeated`",
            ),
            (
                "syntax = \"proto2\";\nextend B {\n  optional int32 a = 1;\n  message N {}\n}",
                4,
                3,
                "`required`, `optional` or `repeated`",
            ),
            (
                "syntax = \"proto2\";\nextend B {\n  map<string, int32> m = 1;\n}",
                3,
                6,
                "to be extensions",
            ),
            (
                "syntax = \"proto2\";\nextend int32 {\n  optional int32 a = 1;\n}",
                2,
                8,
                "scalar type `int32`",
            ),
            (
                "syntax = \"proto2\";\nextend B {\n  optional int32 a = 1\n}",
                4,
                1,
                "expected `;`",
            ),
            (
                "syntax = \"proto3\";\nextend B {\n  required int32 a = 1;\n}",
                3,
                12,
                "required fields are not allowed in proto3",
            ),
            (
                "syntax = \"proto2\";\nextend B {\n  optional int32 a = 1;\n",
                4,
                1,
                "missing `}`",
            ),
        ];
        for (src, line, col, reason) in cases {
            let e = fail(src);
            assert_eq!(
                (e.pos.line as usize, e.pos.col as usize),
                (*line, *col),
                "{src}"
            );
            assert!(e.reason.contains(reason), "{src}\n=> {}", e.reason);
        }
        // The labels follow the syntax: proto3 needs none, and `optional` and
        // `repeated` are fine.
        let ast = parse(
            "syntax = \"proto3\";\nextend B { string a = 1; optional int32 b = 2; repeated int32 c = 3; }",
        );
        assert_eq!(ast.extends[0].fields, ["a", "b", "c"]);
    }

    #[test]
    fn a_group_is_read_with_the_grammar_protoc_reads_it_with() {
        let cases: &[(&str, usize, usize, &str)] = &[
            (
                "syntax = \"proto3\";\nmessage M {\n  optional group G = 1 { }\n}",
                3,
                12,
                "not supported in proto3",
            ),
            (
                "syntax = \"proto2\";\nmessage M {\n  optional group g = 1 { }\n}",
                3,
                18,
                "capital letter",
            ),
            (
                "syntax = \"proto2\";\nmessage M {\n  optional group G = 1;\n}",
                3,
                23,
                "missing group body",
            ),
            (
                "syntax = \"proto2\";\nmessage M {\n  group G = 1 { }\n}",
                3,
                3,
                "`required`, `optional` or `repeated`",
            ),
            (
                "syntax = \"proto2\";\nmessage M {\n  optional group G = 1 { optional int32 x = 2 }\n}",
                3,
                47,
                "expected `;`",
            ),
        ];
        for (src, line, col, reason) in cases {
            let e = fail(src);
            assert_eq!(
                (e.pos.line as usize, e.pos.col as usize),
                (*line, *col),
                "{src}"
            );
            assert!(e.reason.contains(reason), "{src}\n=> {}", e.reason);
        }
    }

    #[test]
    fn a_groups_body_counts_against_the_nesting_bound_like_a_message() {
        // `protoc` 3.21.12 compiles `levels` messages written inside one
        // another up to 31 and refuses the 32nd, a group's body counting as
        // one: MEASURED with a message holding 30 groups in a chain.
        let chain = |levels: usize| {
            let mut src = String::from("syntax = \"proto2\";\nmessage M0 {\n");
            for i in 1..levels {
                src.push_str(&format!("optional group G{i} = 1 {{\n"));
            }
            for _ in 0..levels {
                src.push_str("}\n");
            }
            src
        };
        parse(&chain(MAX_MESSAGE_NESTING));
        let e = fail(&chain(MAX_MESSAGE_NESTING + 1));
        assert!(e.reason.contains("nested more than"), "{}", e.reason);
        assert_eq!(e.pos.line as usize, MAX_MESSAGE_NESTING + 2);
    }
    #[test]
    fn the_refusals_of_the_grammar_are_worded_byte_for_byte() {
        let cases = [
            (
                "package a b;",
                "expected `;` after the package name, found `b`",
            ),
            (
                "package a 5;",
                "expected `;` after the package name, found the number 5",
            ),
            (
                "package a {",
                "expected `;` after the package name, found `{`",
            ),
            (
                "package a \"s\";",
                "expected `;` after the package name, found a string",
            ),
            (
                "package a 1.5;",
                "expected `;` after the package name, found a floating-point number",
            ),
            (
                "package a",
                "expected `;` after the package name, found the end of the file",
            ),
            ("package 7;", "expected a package name, found the number 7"),
            (
                "syntax = \"proto4\";",
                "unrecognised syntax \"proto4\": this reader knows \"proto2\" and \"proto3\"",
            ),
            ("syntax = 3;", "expected a string, found the number 3"),
            (
                "5",
                "expected a top-level statement (`message`, `enum`, `import`, ...), found the \
                 number 5",
            ),
            ("service S {", "end of file inside a service (missing `}`)"),
            ("service S ;", "expected `{` to open a service, found `;`"),
            (
                "option (a.b = 1;",
                "expected `)` to close the extension name in an option, found `=`",
            ),
            ("option = 1;", "expected an option name, found `=`"),
            (
                "option a = -\"x\";",
                "expected a number after `-`, found a string",
            ),
            ("option a = ;", "expected an option value, found `;`"),
            (
                "option a = { b: 1",
                "end of file inside an option value (missing `}`)",
            ),
            (
                "syntax = \"proto3\"; message M { int32 a = 1 [deprecated = true; }",
                "expected `,` or `]` in the options, found `;`",
            ),
            (
                "enum E { A = B; }",
                "expected the enum value's number, found `B`",
            ),
            ("enum E { 5 }", "expected an enum value, found the number 5"),
            (
                "message M { reserved ; }",
                "expected a field number range or a quoted field name after `reserved`, found `;`",
            ),
            (
                "message M { extensions x; }",
                "expected a field number, found `x`",
            ),
            (
                "message M { reserved 1 to y; }",
                "expected a field number or `max` after `to`, found `y`",
            ),
            (
                "syntax = \"proto3\"; message M { int32 a = b; }",
                "expected the field number, found `b`",
            ),
            (
                "syntax = \"proto2\"; message M { optional group G = 1; }",
                "missing group body: expected `{` after the group's number, found `;`",
            ),
            (
                "syntax = \"proto2\"; extend int32 { }",
                "expected a message type to extend, found the scalar type `int32`",
            ),
        ];
        for (text, reason) in cases {
            assert_eq!(fail(text).reason, reason, "{text}");
        }

        let deep = "message M {\n".repeat(MAX_MESSAGE_NESTING + 1);
        assert_eq!(
            fail(&deep).reason,
            "messages are nested more than 31 levels deep"
        );

        let ast = parse("syntax = \"proto3\"; message M { map<float, int32> a = 1; }");
        let FieldType::Map(map) = &ast.messages[0].fields[0].ty else {
            panic!("a map field");
        };
        assert_eq!(
            map.key_error.as_deref(),
            Some("`float` cannot be a map key: a key must be an integral type or `string`")
        );

        let ast = parse("option a = -inf; option b = -1.5;");
        assert_eq!(
            ast.options[0].value,
            OptionValue::Ident(String::from("-inf"))
        );
        assert_eq!(
            ast.options[1].value,
            OptionValue::Float(String::from("-1.5"))
        );
    }
}
