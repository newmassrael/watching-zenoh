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

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::bounded::{push_heap_row, push_heap_text, CapacityFull};
use wz_session_core::text_out::{PieceOut, Pieces};
use wz_session_core::{put_pieces, try_sentence};

use crate::proto_lex::{refused, span, Lexer, Pos, Punct, Refused, Tok, Token};
use crate::proto_types::kept;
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

/// An enum: its names go to the symbol table, and its numbers to the value door.
#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: Named,
    /// Each value's name and the number the wire carries for it. The number is wider than any
    /// legal one so that an illegal one (outside `i32`) is kept as written and judged by whoever
    /// uses the value, instead of being wrapped here.
    pub values: Vec<(String, i128)>,
    /// Where each value's name was written, in the order of `values`.
    pub placed: Vec<Pos>,
}

/// A type reference as written, `.pkg.Outer.Inner` or `Inner`.
#[derive(Clone, Debug)]
pub struct TypeName {
    pub text: String,
    pub pos: Pos,
}

/// The type of one value: a field's, or the values' of a map field.
#[derive(Clone, Debug)]
pub enum ValueType {
    /// A scalar keyword: no nested structure.
    Scalar(ScalarKind),
    /// A message or an enum, to be resolved.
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
    pub value: ValueType,
}

/// What a field's type is: the type of its value, a map, or a group.
#[derive(Clone, Debug)]
pub enum FieldType {
    Value(ValueType),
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
struct Found<'a>(Tok<'a>);

wz_session_core::nested_pieces!(Found<'_>);

impl Pieces for Found<'_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self.0 {
            Tok::Ident(s) => put_pieces!(out, "`", s, "`"),
            Tok::Int(n) => put_pieces!(out, "the number ", n),
            Tok::Float => out.put("a floating-point number"),
            Tok::Str { .. } => out.put("a string"),
            Tok::Sym(c) => put_pieces!(out, "`", c, "`"),
            Tok::Eof => out.put("the end of the file"),
        }
    }
}

/// The comments of `docs`, for the second declaration they are on.
fn docs_again(docs: &Docs) -> Result<Docs, CapacityFull<()>> {
    Ok(Docs {
        leading: docs.leading.as_deref().map(kept).transpose()?,
        trailing: docs.trailing.as_deref().map(kept).transpose()?,
    })
}

/// Where a field is written: a message body, a oneof inside one (by its index among the
/// message's), or an `extend` block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Message,
    Oneof(usize),
    Extend,
}

struct Parser<'a> {
    src: &'a str,
    lex: Lexer<'a>,
    /// The token read last: the next one while it is `held`, the one consumed last otherwise.
    now: Token<'a>,
    held: bool,
    /// The token after `now`, when the grammar had to look at two.
    second: Option<Token<'a>>,
    /// Why what follows the tokens read is no token. It is said where the parser first needs the
    /// token, so whatever is wrong before it is said first.
    failed: Option<Refused>,
    syntax: Syntax,
    /// The comments of the declaration that ended last.
    docs: Docs,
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
pub fn parse_file(src: &str) -> Result<FileAst, Refused> {
    let start = Pos { line: 1, col: 1 };
    let mut p = Parser {
        src,
        lex: Lexer::new(src),
        now: Token {
            tok: Tok::Eof,
            pos: start,
            start: 0,
            end: 0,
        },
        held: false,
        second: None,
        failed: None,
        syntax: Syntax::Proto2,
        docs: Docs::default(),
        #[cfg(feature = "docs")]
        upcoming: None,
    };
    p.file()
}

impl<'a> Parser<'a> {
    /// Whether the next token is in `now`: it is, unless it does not lex.
    #[inline(never)]
    fn reach(&mut self) -> bool {
        if !self.held {
            if let Some(next) = self.second.take() {
                self.now = next;
                self.held = true;
            } else if self.failed.is_none() {
                match self.lex.next_token() {
                    Ok(next) => {
                        self.now = next;
                        self.held = true;
                    }
                    Err(refused) => self.failed = Some(refused),
                }
            }
        }
        self.held
    }

    /// Read the next token into `now` without consuming it. A lexical error surfaces here,
    /// because here is where the parser first needs the token.
    #[inline(never)]
    fn look(&mut self) -> Result<(), Refused> {
        if self.reach() {
            return Ok(());
        }
        // A token that was not reached left its refusal behind.
        Err(self
            .failed
            .take()
            .unwrap_or_else(|| refused!(self.now.pos, "internal: no token")))
    }

    /// Consume the next token, which `now` then holds until another is looked at.
    fn bump(&mut self) -> Result<(), Refused> {
        self.look()?;
        self.held = false;
        Ok(())
    }

    /// The token after the next, or `None` when it does not lex: the parser
    /// will meet that error itself when it consumes up to it.
    fn after_next(&mut self) -> Option<Token<'a>> {
        if self.reach() && self.second.is_none() && self.failed.is_none() {
            match self.lex.next_token() {
                Ok(second) => self.second = Some(second),
                Err(refused) => self.failed = Some(refused),
            }
        }
        self.second
    }

    /// A declaration has just ended: the `;` that ends a statement, the `{` that
    /// opens a block, or the `}` that closes one. Reads the gap after it and
    /// leaves in `docs` the comments that now belong to the declaration, as `protoc` does
    /// at the same three tokens: the comment that led it (found when the
    /// declaration before ended) and the one that trails it. The comment that
    /// leads the NEXT declaration is kept for it. A build that keeps no comment leaves none.
    ///
    /// Looks at the token after, which a lexical error there surfaces at, the place
    /// `protoc` meets it.
    fn end_decl(&mut self) -> Result<(), Refused> {
        self.look()?;
        #[cfg(feature = "docs")]
        {
            let gap = core::mem::take(&mut self.lex.gap);
            self.docs = Docs {
                leading: core::mem::replace(&mut self.upcoming, gap.leading),
                trailing: gap.trailing,
            };
        }
        Ok(())
    }

    fn is_sym(&mut self, c: Punct) -> bool {
        self.reach() && self.now.tok == Tok::Sym(c)
    }

    fn is_ident(&mut self, word: &str) -> bool {
        self.reach() && self.now.tok == Tok::Ident(word)
    }

    /// Consume the next token if it is `c`.
    #[inline(never)]
    fn eat(&mut self, c: Punct) -> bool {
        let is = self.is_sym(c);
        if is {
            self.held = false;
        }
        is
    }

    /// The refusal of the token in `now` where the grammar takes `what`.
    #[cold]
    #[inline(never)]
    fn expected(&self, what: &str) -> Refused {
        refused!(
            self.now.pos,
            "expected ",
            what,
            ", found ",
            Found(self.now.tok)
        )
    }

    /// The refusal of a file that ends inside `what`.
    #[cold]
    #[inline(never)]
    fn unclosed(&self, what: &str) -> Refused {
        refused!(self.now.pos, "end of file inside ", what, " (missing `}`)")
    }

    #[inline(never)]
    fn expect_sym(&mut self, c: Punct, context: &str) -> Result<(), Refused> {
        self.bump()?;
        if self.now.tok == Tok::Sym(c) {
            return Ok(());
        }
        Err(refused!(
            self.now.pos,
            "expected `",
            c,
            "` ",
            context,
            ", found ",
            Found(self.now.tok)
        ))
    }

    /// The `;` of a statement, with the declaration it ends.
    #[inline(never)]
    fn end_statement(&mut self, context: &str) -> Result<(), Refused> {
        self.expect_sym(Punct::SEMICOLON, context)?;
        self.end_decl()
    }

    /// The `{` that opens a block of declarations.
    #[inline(never)]
    fn open(&mut self, context: &str) -> Result<(), Refused> {
        self.expect_sym(Punct::OPEN_BRACE, context)?;
        self.end_decl()
    }

    /// Whether another declaration of the block `what` comes next, in `now`: the empty statements
    /// before it are passed over, and the `}` that ends the block is consumed.
    #[inline(never)]
    fn member(&mut self, what: &str) -> Result<bool, Refused> {
        loop {
            self.look()?;
            let closes = match self.now.tok {
                Tok::Sym(Punct::SEMICOLON) => false,
                Tok::Sym(Punct::CLOSE_BRACE) => true,
                Tok::Eof => return Err(self.unclosed(what)),
                _ => return Ok(true),
            };
            self.held = false;
            self.end_decl()?;
            if closes {
                return Ok(false);
            }
        }
    }

    /// An identifier, which `now` then holds.
    #[inline(never)]
    fn expect_ident(&mut self, what: &str) -> Result<&'a str, Refused> {
        self.bump()?;
        match self.now.tok {
            Tok::Ident(word) => Ok(word),
            _ => Err(self.expected(what)),
        }
    }

    /// The name of a declaration.
    #[inline(never)]
    fn named(&mut self, what: &str) -> Result<Named, Refused> {
        let name = kept(self.expect_ident(what)?)?;
        Ok(Named {
            name,
            pos: self.now.pos,
        })
    }

    /// An integer, which `now` then holds.
    #[inline(never)]
    fn int(&mut self, what: &str) -> Result<u64, Refused> {
        self.bump()?;
        match self.now.tok {
            Tok::Int(n) => Ok(n),
            _ => Err(self.expected(what)),
        }
    }

    /// `ident(.ident)*`, after `name`: the first is `what`, and each after a dot `then`.
    #[inline(never)]
    fn dotted(&mut self, name: &mut String, what: &str, then: &str) -> Result<(), Refused> {
        push_heap_text(name, self.expect_ident(what)?)?;
        while self.eat(Punct::DOT) {
            push_heap_text(name, ".")?;
            push_heap_text(name, self.expect_ident(then)?)?;
        }
        Ok(())
    }

    /// One string literal, or several adjacent ones, as text.
    #[inline(never)]
    fn string_value(&mut self) -> Result<String, Refused> {
        self.bump()?;
        let Tok::Str { from, mut to } = self.now.tok else {
            return Err(self.expected("a string"));
        };
        let pos = self.now.pos;
        // The bytes of strings side by side lie side by side in the tokenizer.
        while self.reach() {
            let Tok::Str { to: end, .. } = self.now.tok else {
                break;
            };
            to = end;
            self.held = false;
        }
        let bytes = self.lex.strings.get(from..to).unwrap_or_default();
        match core::str::from_utf8(bytes) {
            Ok(text) => Ok(kept(text)?),
            Err(_) => Err(refused!(pos, "the string is not valid UTF-8")),
        }
    }

    // ---- file level -------------------------------------------------------

    fn file(&mut self) -> Result<FileAst, Refused> {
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
        // The comment in front of the first declaration leads it. The token is looked at in
        // every build, so a lexical error in it surfaces here.
        self.look()?;
        #[cfg(feature = "docs")]
        {
            self.upcoming = core::mem::take(&mut self.lex.gap).leading;
        }
        if self.is_ident("syntax") {
            self.syntax_statement()?;
            ast.syntax = self.syntax;
        }
        loop {
            self.look()?;
            let word = match self.now.tok {
                Tok::Eof => return Ok(ast),
                Tok::Sym(Punct::SEMICOLON) => {
                    self.held = false;
                    self.end_decl()?;
                    continue;
                }
                Tok::Ident(word) => word,
                _ => "",
            };
            match word {
                "import" => {
                    let import = self.import_statement()?;
                    push_heap_row(&mut ast.imports, import)?;
                }
                "package" => {
                    self.held = false;
                    if ast.package.is_some() {
                        return Err(refused!(self.now.pos, "a file has one package statement"));
                    }
                    self.look()?;
                    let pos = self.now.pos;
                    let mut name = String::new();
                    self.dotted(&mut name, "a package name", "a package name")?;
                    self.end_statement("after the package name")?;
                    ast.package = Some(Named { name, pos });
                }
                "option" => {
                    let option = self.option_statement()?;
                    push_heap_row(&mut ast.options, option)?;
                }
                "message" => self.message(0, &mut ast.messages)?,
                "enum" => self.enum_decl(&mut ast.enums)?,
                "service" => {
                    self.held = false;
                    let name = self.named("a service name")?;
                    self.braces("to open a service", "a service")?;
                    self.end_decl()?;
                    push_heap_row(&mut ast.services, name)?;
                }
                // A group in the block declares its message at the top
                // level, beside the block: depth 0, like any top-level one.
                "extend" => self.extend_block(0, &mut ast.messages, &mut ast.extends)?,
                "edition" => {
                    return Err(refused!(
                        self.now.pos,
                        "editions are not supported: declare `syntax = \"proto2\";` or \
                         `syntax = \"proto3\";`"
                    ))
                }
                _ => {
                    return Err(
                        self.expected("a top-level statement (`message`, `enum`, `import`, ...)")
                    )
                }
            }
        }
    }

    fn syntax_statement(&mut self) -> Result<(), Refused> {
        self.bump()?;
        self.expect_sym(Punct::EQUALS, "after `syntax`")?;
        self.look()?;
        let pos = self.now.pos;
        let value = self.string_value()?;
        self.end_statement("after the syntax string")?;
        self.syntax = match value.as_str() {
            "proto2" => Syntax::Proto2,
            "proto3" => Syntax::Proto3,
            other => {
                return Err(refused!(
                    pos,
                    "unrecognised syntax \"",
                    other,
                    "\": this reader knows \"proto2\" and \"proto3\""
                ))
            }
        };
        Ok(())
    }

    fn import_statement(&mut self) -> Result<Import, Refused> {
        self.bump()?;
        let pos = self.now.pos;
        let mut kind = ImportKind::Normal;
        if self.is_ident("public") {
            self.held = false;
            kind = ImportKind::Public;
        } else if self.is_ident("weak") {
            return Err(refused!(
                self.now.pos,
                "`import weak` is not supported: a weak import is a dependency a build may \
                 leave out, so the names it would declare cannot be relied on"
            ));
        }
        let path = self.string_value()?;
        self.end_statement("after the imported path")?;
        Ok(Import { path, kind, pos })
    }

    /// A `{ ... }`, whatever is inside it: the text between the outer braces. Those of a value do
    /// not end a declaration; a caller whose braces do says so.
    #[inline(never)]
    fn braces(&mut self, context: &str, what: &str) -> Result<&'a str, Refused> {
        self.expect_sym(Punct::OPEN_BRACE, context)?;
        let open = self.now;
        let mut depth = 1usize;
        loop {
            self.bump()?;
            match self.now.tok {
                Tok::Eof => return Err(self.unclosed(what)),
                Tok::Sym(Punct::OPEN_BRACE) => depth += 1,
                Tok::Sym(Punct::CLOSE_BRACE) => {
                    depth -= 1;
                    if depth == 0 {
                        return span(self.src, open.end, self.now.start, open.pos);
                    }
                }
                _ => {}
            }
        }
    }

    // ---- options ----------------------------------------------------------

    /// `option name = value;` with the statement's own grammar.
    #[inline(never)]
    fn option_statement(&mut self) -> Result<FieldOption, Refused> {
        self.bump()?;
        let option = self.option_assignment()?;
        self.end_statement("after the option")?;
        Ok(option)
    }

    /// `name = value`, shared by option statements and `[...]` lists.
    ///
    /// Every option is kept, whatever its name and its value: the parser reads
    /// the statement's grammar and does not judge the option. Who acts on one
    /// (`packed` and `json_name` are acted on by the value door, an extension
    /// option by whoever knows its extension) decides what it may be.
    #[inline(never)]
    fn option_assignment(&mut self) -> Result<FieldOption, Refused> {
        // The name: parts joined by dots, a part being an identifier or an
        // extension name in parentheses.
        let mut name = String::new();
        loop {
            self.bump()?;
            match self.now.tok {
                Tok::Ident(word) => push_heap_text(&mut name, word)?,
                Tok::Sym(Punct::OPEN_PAREN) => {
                    push_heap_text(&mut name, "(")?;
                    loop {
                        self.bump()?;
                        let part = match self.now.tok {
                            Tok::Ident(word) => word,
                            Tok::Sym(Punct::DOT) => ".",
                            Tok::Sym(Punct::CLOSE_PAREN) => break,
                            _ => {
                                return Err(
                                    self.expected("`)` to close the extension name in an option")
                                )
                            }
                        };
                        push_heap_text(&mut name, part)?;
                    }
                    push_heap_text(&mut name, ")")?;
                }
                _ => return Err(self.expected("an option name")),
            }
            if !self.eat(Punct::DOT) {
                break;
            }
            push_heap_text(&mut name, ".")?;
        }
        self.expect_sym(Punct::EQUALS, "after the option name")?;
        // The value: a signed identifier or number, strings, or an aggregate.
        self.look()?;
        let value_pos = self.now.pos;
        let sign = if self.eat(Punct::MINUS) { "-" } else { "" };
        self.look()?;
        let value = match self.now.tok {
            Tok::Str { .. } if sign.is_empty() => OptionValue::Str(self.string_value()?),
            Tok::Sym(Punct::OPEN_BRACE) if sign.is_empty() => {
                let inside = self.braces("to open an option value", "an option value")?;
                OptionValue::Aggregate(kept(inside.trim())?)
            }
            found => {
                self.held = false;
                match found {
                    Tok::Int(n) if sign.is_empty() => OptionValue::Int(i128::from(n)),
                    Tok::Int(n) => OptionValue::Int(-i128::from(n)),
                    Tok::Ident(word) => OptionValue::Ident(try_sentence![sign, word]?),
                    Tok::Float => {
                        let Token {
                            start, end, pos, ..
                        } = self.now;
                        OptionValue::Float(try_sentence![sign, span(self.src, start, end, pos)?]?)
                    }
                    _ if sign.is_empty() => return Err(self.expected("an option value")),
                    _ => return Err(self.expected("a number after `-`")),
                }
            }
        };
        Ok(FieldOption {
            name,
            value,
            value_pos,
        })
    }

    /// `[name = value, ...]` after a field or an enum value, every entry in the
    /// order written; none when no bracket opens one.
    #[inline(never)]
    fn bracketed_options(&mut self) -> Result<Vec<FieldOption>, Refused> {
        let mut options = Vec::new();
        let mut more = self.eat(Punct::OPEN_BRACKET);
        while more {
            push_heap_row(&mut options, self.option_assignment()?)?;
            self.bump()?;
            more = match self.now.tok {
                Tok::Sym(Punct::COMMA) => true,
                Tok::Sym(Punct::CLOSE_BRACKET) => false,
                _ => return Err(self.expected("`,` or `]` in the options")),
            };
        }
        Ok(options)
    }

    // ---- enums ------------------------------------------------------------

    /// `enum Name { ... }` with the cursor on `enum`, put after `enums`.
    #[inline(never)]
    fn enum_decl(&mut self, enums: &mut Vec<EnumDecl>) -> Result<(), Refused> {
        self.bump()?;
        let name = self.named("an enum name")?;
        self.open("to open the enum")?;
        let mut values = Vec::new();
        let mut placed = Vec::new();
        while self.member("an enum")? {
            match self.now.tok {
                Tok::Ident("option") => {
                    self.option_statement()?;
                }
                Tok::Ident("reserved") => {
                    // Ranges and names, in a grammar of numbers, `to`, `max`,
                    // commas and strings; nothing here names a declared value.
                    self.held = false;
                    loop {
                        self.bump()?;
                        match self.now.tok {
                            Tok::Sym(Punct::SEMICOLON) => break,
                            Tok::Eof => {
                                return Err(refused!(
                                    self.now.pos,
                                    "end of file inside an enum reservation (missing `;`)"
                                ))
                            }
                            _ => {}
                        }
                    }
                    self.end_decl()?;
                }
                Tok::Ident(value) => {
                    self.held = false;
                    push_heap_row(&mut placed, self.now.pos)?;
                    self.expect_sym(Punct::EQUALS, "after the enum value name")?;
                    let negative = self.eat(Punct::MINUS);
                    let number = i128::from(self.int("the enum value's number")?);
                    self.bracketed_options()?;
                    self.end_statement("after the enum value")?;
                    let number = if negative { -number } else { number };
                    push_heap_row(&mut values, (kept(value)?, number))?;
                }
                _ => return Err(self.expected("an enum value")),
            }
        }
        let made = EnumDecl {
            name,
            values,
            placed,
        };
        push_heap_row(enums, made)?;
        Ok(())
    }

    // ---- messages ---------------------------------------------------------

    /// The refusal of a message nested past the bound, at the keyword that opens it.
    #[cold]
    #[inline(never)]
    fn too_deep(pos: Pos) -> Refused {
        refused!(
            pos,
            "messages are nested more than ",
            MAX_MESSAGE_NESTING,
            " levels deep"
        )
    }

    /// `message Name { ... }` with the cursor on `message`, put after `messages`.
    fn message(&mut self, depth: usize, messages: &mut Vec<MessageDecl>) -> Result<(), Refused> {
        self.bump()?;
        if depth >= MAX_MESSAGE_NESTING {
            return Err(Self::too_deep(self.now.pos));
        }
        let name = self.named("a message name")?;
        self.message_body(name, depth, messages)
    }

    /// A message's `{ ... }` once its name is known: the body of a `message`
    /// statement, and of a `group`, which is a message written inside a field.
    /// `depth` is how deeply the message itself is nested, as in
    /// [`Self::message`], and the message is put after `messages`.
    #[inline(never)]
    fn message_body(
        &mut self,
        name: Named,
        depth: usize,
        messages: &mut Vec<MessageDecl>,
    ) -> Result<(), Refused> {
        self.open("to open the message")?;
        let mut msg = MessageDecl {
            name,
            // A message's comments are the ones around its `{`: the comment before
            // its keyword, and the one after the brace.
            docs: core::mem::take(&mut self.docs),
            options: Vec::new(),
            oneofs: Vec::new(),
            fields: Vec::new(),
            nested: Vec::new(),
            enums: Vec::new(),
            reserved_ranges: Vec::new(),
            reserved_names: Vec::new(),
            extends: Vec::new(),
        };
        while self.member("a message")? {
            let word = match self.now.tok {
                Tok::Ident(word) => word,
                _ => "",
            };
            match word {
                "message" => self.message(depth + 1, &mut msg.nested)?,
                "enum" => self.enum_decl(&mut msg.enums)?,
                "extend" => self.extend_block(depth + 1, &mut msg.nested, &mut msg.extends)?,
                "option" => {
                    let option = self.option_statement()?;
                    push_heap_row(&mut msg.options, option)?;
                }
                "extensions" => self.extensions()?,
                "reserved" => self.reserved(&mut msg)?,
                "oneof" => {
                    self.held = false;
                    let name = self.named("a oneof name")?;
                    self.open("to open the oneof")?;
                    let scope = Scope::Oneof(msg.oneofs.len());
                    push_heap_row(&mut msg.oneofs, name)?;
                    while self.member("a oneof")? {
                        if self.is_ident("option") {
                            self.option_statement()?;
                        } else {
                            let field = self.field(scope, depth + 1, &mut msg.nested)?;
                            push_heap_row(&mut msg.fields, field)?;
                        }
                    }
                }
                _ => {
                    let field = self.field(Scope::Message, depth + 1, &mut msg.nested)?;
                    push_heap_row(&mut msg.fields, field)?;
                }
            }
        }
        push_heap_row(messages, msg)?;
        Ok(())
    }

    /// `extensions 100 to 199, 300;`. The ranges are accepted and ignored: the
    /// fields that fill them are declared by `extend` blocks, which name no
    /// field of this message.
    fn extensions(&mut self) -> Result<(), Refused> {
        self.bump()?;
        self.look()?;
        if self.syntax == Syntax::Proto3 {
            return Err(refused!(
                self.now.pos,
                "extension ranges are not allowed in proto3"
            ));
        }
        self.ranges(&mut Vec::new())?;
        self.bracketed_options()?;
        self.end_statement("after the extension ranges")
    }

    /// `reserved 2, 15, 9 to 11;` or `reserved "foo", "bar";`.
    fn reserved(&mut self, msg: &mut MessageDecl) -> Result<(), Refused> {
        self.bump()?;
        self.look()?;
        match self.now.tok {
            Tok::Str { .. } => loop {
                push_heap_row(&mut msg.reserved_names, self.string_value()?)?;
                if !self.eat(Punct::COMMA) {
                    break;
                }
            },
            Tok::Int(_) => self.ranges(&mut msg.reserved_ranges)?,
            _ => {
                return Err(
                    self.expected("a field number range or a quoted field name after `reserved`")
                )
            }
        }
        self.end_statement("after the reservation")
    }

    /// `N`, `N to M` or `N to max`, comma separated: at least one.
    #[inline(never)]
    fn ranges(&mut self, out: &mut Vec<(u64, u64)>) -> Result<(), Refused> {
        loop {
            let first = self.int("a field number")?;
            let mut last = first;
            if self.is_ident("to") {
                self.held = false;
                self.bump()?;
                last = match self.now.tok {
                    Tok::Int(n) => n,
                    Tok::Ident("max") => MAX_FIELD_NUMBER,
                    _ => return Err(self.expected("a field number or `max` after `to`")),
                };
            }
            push_heap_row(out, (first, last))?;
            if !self.eat(Punct::COMMA) {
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
    ///
    /// Everything of a group but the last step is `protoc`'s own parser, read off its
    /// behaviour: proto3 has no groups; the name starts with a capital letter;
    /// the options come before the body; a `;` where the body should start is
    /// "missing group body". The field is named for the group in lower case
    /// (MEASURED, protoc 3.21.12: `group FooBar_Baz` is the field `foobar_baz`
    /// of type `.M.FooBar_Baz`).
    #[inline(never)]
    fn field(
        &mut self,
        scope: Scope,
        body_depth: usize,
        groups: &mut Vec<MessageDecl>,
    ) -> Result<FieldDecl, Refused> {
        self.look()?;
        let first = self.now.pos;
        let label = match self.now.tok {
            Tok::Ident("optional") => Label::Optional,
            Tok::Ident("required") => Label::Required,
            Tok::Ident("repeated") => Label::Repeated,
            _ => Label::Implicit,
        };
        let labelled = label != Label::Implicit;
        let oneof = match scope {
            Scope::Oneof(index) => Some(index),
            _ => None,
        };
        if labelled {
            if oneof.is_some() {
                return Err(refused!(
                    first,
                    "fields in a oneof must not have a label (required / optional / repeated)"
                ));
            }
            self.held = false;
            self.look()?;
            if label == Label::Required && self.syntax == Syntax::Proto3 {
                // Blamed at the type that follows the label, which is the token
                // `protoc` points at.
                return Err(refused!(
                    self.now.pos,
                    "required fields are not allowed in proto3"
                ));
            }
        }
        let ty_pos = self.now.pos;
        let less = match self.now.tok {
            Tok::Ident("map") => self
                .after_next()
                .filter(|second| second.tok == Tok::Sym(Punct::LESS)),
            _ => None,
        };
        // A map field has no label even in proto2, and `protoc` accepts it
        // (in an `extend` block it refuses it for being a map instead).
        if !labelled && oneof.is_none() && self.syntax == Syntax::Proto2 && less.is_none() {
            return Err(refused!(
                first,
                "expected `required`, `optional` or `repeated` before the type (proto2 fields \
                 are labelled; declare `syntax = \"proto3\";` to drop the label)"
            ));
        }
        let mut ty = if let Some(less) = less {
            if labelled {
                return Err(refused!(
                    ty_pos,
                    "labels (required / optional / repeated) are not allowed on map fields"
                ));
            }
            if oneof.is_some() {
                return Err(refused!(ty_pos, "map fields are not allowed in a oneof"));
            }
            if scope == Scope::Extend {
                // Blamed at the `<`, the token `protoc` points at.
                return Err(refused!(
                    less.pos,
                    "map fields are not allowed to be extensions"
                ));
            }
            FieldType::Map(self.map_type()?)
        } else if self.is_ident("group") {
            self.held = false;
            if self.syntax == Syntax::Proto3 {
                return Err(refused!(
                    ty_pos,
                    "groups are not supported in proto3 syntax"
                ));
            }
            FieldType::Group(String::new())
        } else {
            FieldType::Value(self.value_type("a field type")?)
        };

        let group = matches!(ty, FieldType::Group(_));
        let (what, after) = if group {
            ("a group name", "after the group name")
        } else {
            ("a field name", "after the field name")
        };
        let mut name = self.named(what)?;
        if group && !name.name.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Err(refused!(
                name.pos,
                "group names must start with a capital letter"
            ));
        }
        self.expect_sym(Punct::EQUALS, after)?;
        let number = self.int("the field number")?;
        let number_pos = self.now.pos;
        let options = self.bracketed_options()?;
        let docs = if group {
            if !self.is_sym(Punct::OPEN_BRACE) {
                self.look()?;
                return Err(refused!(
                    self.now.pos,
                    "missing group body: expected `{` after the group's number, found ",
                    Found(self.now.tok)
                ));
            }
            if body_depth >= MAX_MESSAGE_NESTING {
                return Err(Self::too_deep(ty_pos));
            }
            let body = Named {
                name: kept(&name.name)?,
                pos: name.pos,
            };
            self.message_body(body, body_depth, groups)?;
            let mut lower = kept(&name.name)?;
            lower.make_ascii_lowercase();
            ty = FieldType::Group(core::mem::replace(&mut name.name, lower));
            // The group is one declaration with two faces, a field and a message, and
            // the comments around its `{` are on both.
            groups
                .last()
                .map(|body| docs_again(&body.docs))
                .transpose()?
                .unwrap_or_default()
        } else {
            self.end_statement("after the field")?;
            core::mem::take(&mut self.docs)
        };
        Ok(FieldDecl {
            name,
            number,
            number_pos,
            ty,
            ty_pos,
            label,
            oneof,
            options,
            docs,
        })
    }

    /// `extend Name { field... }` with the cursor on `extend`, put after `extends`.
    ///
    /// The grammar is `protoc`'s: the block holds fields and nothing else (no
    /// option, no nested message, no stray `;`) and at least one of them, so
    /// `extend X {}` is a syntax error at the `}`. Labels follow the file's
    /// syntax as they do in a message. A `group` in the block pushes its message
    /// onto `groups`, the scope the BLOCK is written in. The fields themselves
    /// are dropped (see [`ExtendDecl`]); their names are kept, in order.
    #[inline(never)]
    fn extend_block(
        &mut self,
        body_depth: usize,
        groups: &mut Vec<MessageDecl>,
        extends: &mut Vec<ExtendDecl>,
    ) -> Result<(), Refused> {
        self.bump()?;
        let pos = self.now.pos;
        let extendee = self.type_ref("the name of the message to extend")?;
        if ScalarKind::from_keyword(&extendee.text).is_some() {
            return Err(refused!(
                extendee.pos,
                "expected a message type to extend, found the scalar type `",
                extendee.text,
                "`"
            ));
        }
        self.open("to open the extend block")?;
        let mut fields = Vec::new();
        loop {
            self.look()?;
            if self.now.tok == Tok::Eof {
                return Err(self.unclosed("an extend block"));
            }
            let field = self.field(Scope::Extend, body_depth, groups)?;
            push_heap_row(&mut fields, field.name.name)?;
            if self.eat(Punct::CLOSE_BRACE) {
                self.end_decl()?;
                let made = ExtendDecl {
                    pos,
                    extendee,
                    fields,
                };
                push_heap_row(extends, made)?;
                return Ok(());
            }
        }
    }

    /// A type reference as written: a scalar keyword, or a possibly dotted,
    /// possibly absolute name.
    #[inline(never)]
    fn type_ref(&mut self, what: &str) -> Result<TypeName, Refused> {
        self.look()?;
        let pos = self.now.pos;
        let mut text = String::new();
        if self.eat(Punct::DOT) {
            push_heap_text(&mut text, ".")?;
        }
        self.dotted(&mut text, what, "a name after `.`")?;
        Ok(TypeName { text, pos })
    }

    /// [`Self::type_ref`], sorted into a scalar (nothing to resolve) and a
    /// name (a message or an enum, resolved by the linker).
    #[inline(never)]
    fn value_type(&mut self, what: &str) -> Result<ValueType, Refused> {
        let written = self.type_ref(what)?;
        Ok(match ScalarKind::from_keyword(&written.text) {
            Some(kind) => ValueType::Scalar(kind),
            None => ValueType::Named(written),
        })
    }

    /// `map<K, V>` with the cursor on `map`.
    fn map_type(&mut self) -> Result<MapType, Refused> {
        self.bump()?;
        self.expect_sym(Punct::LESS, "after `map`")?;
        let written = self.type_ref("the map's key type")?;
        let key = ScalarKind::from_keyword(&written.text).filter(|k| k.may_key_a_map());
        let key_error = match key {
            Some(_) => None,
            None => Some(try_sentence![
                "`",
                written.text,
                "` cannot be a map key: a key must be an integral type or `string`"
            ]?),
        };
        self.expect_sym(Punct::COMMA, "between the map's key and value types")?;
        let value = self.value_type("the map's value type")?;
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
    use crate::proto_lex::SyntaxError;
    use alloc::format;

    fn parse(src: &str) -> FileAst {
        parse_file(src).unwrap_or_else(|e| panic!("{src}\n=> {e:?}"))
    }

    fn fail(src: &str) -> SyntaxError {
        let refused = parse_file(src).expect_err("the text must not parse");
        refused.told().expect("the heap has room")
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
    fn an_option_keeps_its_value_as_it_was_written() {
        let ast = parse(
            "option (a.b).c = 'x' \"y\"; option d = 7; option e = -7; option f = on; option g = 2.5; \
             option h = { i { j: 1 } };",
        );
        let text = String::from;
        let kept: Vec<_> = ast.options.into_iter().map(|o| (o.name, o.value)).collect();
        assert_eq!(
            kept,
            [
                (text("(a.b).c"), OptionValue::Str(text("xy"))),
                (text("d"), OptionValue::Int(7)),
                (text("e"), OptionValue::Int(-7)),
                (text("f"), OptionValue::Ident(text("on"))),
                (text("g"), OptionValue::Float(text("2.5"))),
                (text("h"), OptionValue::Aggregate(text("i { j: 1 }"))),
            ]
        );
    }

    #[test]
    fn an_enum_keeps_each_value_with_its_number_and_its_place() {
        let ast = parse("enum E { option x = 1; A = 0;; reserved 4 to max;\n  B = -2 [y = 1]; }");
        let e = &ast.enums[0];
        assert_eq!(e.values, [(String::from("A"), 0), (String::from("B"), -2)]);
        assert_eq!(
            e.placed,
            [Pos { line: 1, col: 24 }, Pos { line: 2, col: 3 }]
        );
    }

    #[test]
    fn a_map_looks_two_tokens_ahead_and_a_bad_second_token_waits_its_turn() {
        // `map` is a message type here: the token after it opens no map.
        let ast = parse("syntax = \"proto3\"; message M { map map = 1; }");
        assert_eq!(names(&ast.messages[0].fields), [("map", 1)]);
        // The token after `map` does not lex. In proto2 the missing label is said first.
        let e = fail("message M { map \"never closed");
        assert!(e.reason.contains("`required`, `optional` or `repeated`"));
        let e = fail("syntax = \"proto3\"; message M { map \"never closed");
        assert!(
            e.reason.contains("end of file inside a string"),
            "{}",
            e.reason
        );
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
