// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `.proto` schema READER: a list of files read, imports resolved, names
//! linked, and the field tree of a root message walked.
//!
//! ## What this is for
//!
//! protobuf's wire format carries field numbers and no names and four wire
//! types and no types. A reader that holds the schema knows both, and a program
//! that reads a payload by its fields (the typed reader `wz_app_frame::proto_decode`,
//! the instance keys of a message) must not parse `.proto` itself: a second
//! reader of a language is a second opinion about which field is which, and the
//! two disagree exactly at the unusual constructs. This module is the one
//! reader. The capture crate's declaration door, which turns a schema into the
//! declaration text its payload map installs, walks the same tree through
//! [`Linker::expand_names`] and a [`NameSink`] of its own.
//!
//! ## The tree a walk names
//!
//! [`Linker::expand_names`] names every field of the root message, in
//! declaration order, with its PATH: the field number for a field of the root,
//! and for a field of a message held by a field, the holder's path, a dot, and
//! the field number (`3.2`), which is the spelling a walk of the wire gives a
//! nested field. A repeated field is the same path as a singular one, a field
//! in a `oneof` is an ordinary field, and an enum-typed or scalar field names
//! its own path and nothing under it. A `map<K, V>` field, which on the wire is
//! a repeated field of an entry message whose key is field 1 and whose value is
//! field 2 (`google/protobuf/descriptor.proto`, the comment on
//! `MessageOptions.map_entry`), names `key` under `.1` and `value` under `.2`,
//! the names `protoc` gives the entry message's two fields, and the value
//! message's fields under `.2`.
//!
//! ## What goes in
//!
//! A list of files, each a name and its text, one of them the root file. The
//! library reads no file and runs no callback: the caller read the bytes. An
//! `import` is resolved BY NAME against the list, by exact string equality, so
//! the caller chooses the names to match how the files import each other (the
//! path `protoc` would be given after `-I`). Only the root file and what it
//! imports, transitively, are read; a file in the list nothing imports is
//! ignored, and so is any problem in it. The well-known types
//! (`google/protobuf/timestamp.proto` and the rest) are NOT part of this
//! library: a schema that imports one needs it in the list, like any other
//! file.
//!
//! The root message is named by its full name including the package
//! (`pkg.Outer`, or `Outer` when there is none). It is looked up among the
//! messages of the files that were read.
//!
//! ## What is refused, and why
//!
//! Every refusal is a [`ProtoDiagnostic`] naming a file, a
//! line and a column, except the ones that are not about a place in a file.
//!
//! * `import weak` and editions, stated at their keyword in any file that is
//!   read: a weak import is a dependency a build may leave out, so the names it
//!   would declare cannot be relied on, and an edition is a dialect this reader
//!   does not have.
//! * A `group` field or an `extend` block, but only where the root message
//!   reaches it. The declarations come from the EXPANSION: the root message and
//!   every message reachable from it through field types, a map's value type
//!   included. A group is written with the deprecated group wire types, which
//!   the payload reader stops at, and it names a field of the message that
//!   holds it; an extension's fields are declared outside the message they
//!   extend, so this reader could not attach their names to it. Either one is
//!   therefore refused when the message it holds or extends is one the expansion
//!   visits, stated at the `group` or `extend` keyword in the file it is written
//!   in. Anywhere else it is read for its syntax and changes nothing, which is
//!   what lets a schema import a public options file whose `extend` blocks add
//!   options to `google.protobuf.FieldOptions`, a message no payload is. The
//!   extended message is looked up the way `protoc` looks it up (innermost
//!   scope first, no turning back, imports and public re-exports respected), and
//!   one that cannot be found is an error here as it is there.
//! * A recursive message: one whose tree contains itself. The declaration for a
//!   field at path `1.1.1.1...` has no end, so the cycle is named and refused
//!   rather than expanded to some depth nobody chose.
//! * Everything `protoc` itself refuses that this reader needs to be sure of:
//!   syntax errors, a type that is not defined, one defined in a file the
//!   referencing file does not import, a field number that is zero, above
//!   `2^29 - 1` or in `19000..=19999`, a repeated number, a reserved number or
//!   name, a duplicate name, a map key that is not integral or `string`, a
//!   label where the syntax forbids one.
//!
//! The first problem found is the only one reported, in the order `protoc`
//! meets them: a syntax error before a semantic one, an imported file before
//! the file that imports it. A `group` or an `extend` the root reaches comes
//! AFTER all of those, because which messages the root reaches is known only
//! once every file is read and linked and the root is found; and it comes
//! BEFORE the refusals the expansion itself makes (a recursive message, a path
//! too deep, a sink's own bound), because it is decided from the messages reached
//! and not from the lines written, so a schema too large to expand is not
//! allowed to hide it. When several are reached, the one in the message the
//! expansion visits first is named, and within one message the first found
//! while the files were read.
//!
//! ### What it does not check
//!
//! This is not a validator. Enum bodies are read for their names only, so an
//! enum `protoc` would refuse for its numbering is accepted here; JSON name
//! collisions, option values and `extensions` ranges are not judged. The fields
//! of an `extend` block are read for their syntax and nothing else: their
//! numbers, names and types are not judged, and neither is whether a number
//! lies in an extension range of the message extended. A file accepted here can
//! still fail `protoc`; a file refused here for one of the reasons above would
//! be refused by it too.
//!
//! ## Bounds
//!
//! The work is linear in the text read, except the expansion, which is bounded
//! and refuses past each bound: messages may be nested `MAX_MESSAGE_NESTING`
//! (31, `protoc` 3.21's limit; older releases accept more) levels in the text,
//! imports [`MAX_IMPORT_DEPTH`] files deep, and a field path [`MAX_PATH_DEPTH`]
//! messages deep. A schema with no cycle can still expand exponentially (a
//! message that holds two of a message that holds two of another, ten times
//! over, is a thousand paths from a ten-line file), so a [`NameSink`] that
//! writes its names somewhere bounds how many it takes and refuses past that.

use alloc::string::String;
use alloc::vec::Vec;
use core::mem;

use wz_session_core::bounded::{heap_rows, push_heap_row, push_heap_text, CapacityFull};
use wz_session_core::sorted_vec::SortedVecMap;
use wz_session_core::text_out::{try_text_of, Piece};
use wz_session_core::{sentence, try_sentence};

use crate::proto_lex::Pos;
use crate::proto_parse::{
    parse_file, EnumDecl, ExtendDecl, FieldDecl, FieldOption, FieldType, FileAst, Import,
    ImportKind, MessageDecl, Syntax, TypeName, ValueType, MAX_FIELD_NUMBER,
};
use crate::proto_types::{join, kept, Blocker, BlockerKind, Refused, Target, Told};
pub use crate::proto_types::{
    EnumInfo, FieldKind, FileOptions, Fld, LinkedTypes, MapValueKind, Msg, ProtoDiagnostic,
};

/// How many messages deep a field path may go.
///
/// This bounds the recursion that expands the tree, and it is the stack bound
/// for a chain of distinct messages each holding the next, which no cycle check
/// catches. The payload reader itself stops walking nested messages after
/// eight levels, so a name declared deeper than that can never apply; the bound
/// here is for this reader's own stack and is deliberately not that number.
pub const MAX_PATH_DEPTH: usize = 64;

/// How many files deep a chain of imports may go.
pub const MAX_IMPORT_DEPTH: usize = 64;

/// One file handed to the reader.
#[derive(Clone, Copy, Debug)]
pub struct ProtoFile<'a> {
    /// The name other files import it by, and the name diagnostics carry.
    pub name: &'a str,
    /// The file's bytes, which must be UTF-8 (the language specification: source
    /// files are UTF-8). They are checked when the file is READ, not when it is
    /// handed over: a file nothing imports is never opened, so its bytes are
    /// not judged.
    pub text: &'a [u8],
}

/// What a walk of the field tree hands each field to ([`Linker::expand_names`]).
pub trait NameSink {
    /// The field at `path` is called `name`. An error stops the walk and is the
    /// walk's error: a sink that keeps what it is told bounds how much it takes.
    fn name(&mut self, path: &str, name: &str) -> Result<(), ProtoDiagnostic>;
}

/// Read `bytes` as the text of the file `name`, or say where it stops being
/// UTF-8, with a position the way every other problem has one.
///
/// # Errors
///
/// The diagnostic, at the first byte that is not UTF-8.
pub fn text_of<'a>(name: &str, bytes: &'a [u8]) -> Result<&'a str, ProtoDiagnostic> {
    utf8(name, bytes).map_err(ProtoDiagnostic::from)
}

/// [`text_of`], its refusal one word wide.
fn utf8<'a>(name: &str, bytes: &'a [u8]) -> Result<&'a str, Refused> {
    match core::str::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(e) => {
            let valid = e.valid_up_to();
            // `valid_up_to` is never past the end; counted over every byte, were it.
            let before = bytes.get(..valid).unwrap_or(bytes);
            let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
            let line_start = before
                .iter()
                .rposition(|&b| b == b'\n')
                .map_or(0, |p| p + 1);
            let pos = Pos {
                line: line as u32,
                col: (valid - line_start + 1) as u32,
            };
            Err(Refused::new(
                Some(name),
                Some(pos),
                kept("the file is not valid UTF-8"),
            ))
        }
    }
}

/// The refusal at a place of a file that was handed over, for the sentence the pieces after it
/// make.
macro_rules! refused_in {
    ($linker:expr, $file:expr, $pos:expr, $($pieces:tt)+) => {
        ::wz_session_core::pieces_call!(
            Linker::refused,
            ($linker, $file, $pos),
            [] [] $($pieces)+
        )
    };
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Unvisited,
    Loading,
    Done,
}

/// What a name in the symbol table is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Package,
    Message(usize),
    Enum(usize),
    EnumValue,
    Field,
    Oneof,
    Service,
}

impl Kind {
    /// Whether a field may have this as its type.
    fn is_type(self) -> bool {
        matches!(self, Kind::Message(_) | Kind::Enum(_))
    }

    /// Whether a dotted name may descend into this (`protoc`: messages,
    /// packages, enums and services).
    fn is_aggregate(self) -> bool {
        matches!(
            self,
            Kind::Message(_) | Kind::Package | Kind::Enum(_) | Kind::Service
        )
    }
}

/// What a looked-up name is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    /// A message or an enum, `protoc`'s LOOKUP_TYPES: a field's type. A symbol
    /// of the right name that is not a type is stepped over.
    Type,
    /// The message an `extend` block extends, `protoc`'s LOOKUP_ALL: the first symbol of the
    /// right name is the answer, a message or not.
    Extendee,
}

#[derive(Clone, Copy, Debug)]
struct Symbol {
    kind: Kind,
    file: usize,
}

/// An extension field an `extend` block declares, as an option's name finds it.
///
/// Only what says WHERE it is declared is told: nothing about the field's own
/// type or number, because an option's value is not judged here.
pub struct Extension {
    /// The index of the file whose `extend` block declares it.
    pub file: usize,
    /// The package of that file, empty when it declares none.
    pub package: String,
}

/// What is known of one of the files, filled in as it is read.
#[derive(Default)]
struct FileRead {
    state: State,
    /// The syntax it declared.
    syntax: Syntax,
    /// The package it declares, empty for none.
    package: String,
    /// Its imports, kept for the error that names one after the file's tree is gone.
    imports: Vec<Import>,
    /// The files whose symbols an importer of it can see: itself and
    /// whatever it imports `public`, transitively.
    exports: Vec<usize>,
    /// The files whose symbols it can name: itself, its direct
    /// imports, and what they export.
    visible: Vec<usize>,
}

pub struct Linker<'f, 'a> {
    files: &'f [ProtoFile<'a>],
    read: Vec<FileRead>,
    /// Each file's own `option` statements, in the order written.
    options: Vec<Vec<FieldOption>>,
    symbols: SortedVecMap<String, Symbol>,
    pub msgs: Vec<Msg>,
    pub enums: Vec<EnumInfo>,
    /// Every extension field of every file read, by full name. Kept beside
    /// `symbols` and not in it: a clash between an extension and another symbol
    /// is not diagnosed by this reader, which never needed the extension.
    extensions: SortedVecMap<String, Symbol>,
}

impl<'f, 'a> Linker<'f, 'a> {
    /// Check the arguments both doors share and read the root file and
    /// everything it imports: the first problem found is the one returned.
    pub fn read(files: &'f [ProtoFile<'a>], root_file: usize) -> Result<Self, ProtoDiagnostic> {
        if root_file >= files.len() {
            return Err(ProtoDiagnostic::argument(sentence![
                "the root file index ",
                root_file,
                " is outside the ",
                files.len(),
                " file(s) given"
            ]));
        }
        Self::over(files, root_file, 1).map_err(ProtoDiagnostic::from)
    }

    /// Check the arguments and read EVERY file given, each with what it imports,
    /// in the order the files are listed: the first problem found is the one
    /// returned. For a question that has no root message (which messages the
    /// files declare), so that a file nothing imports is read too.
    pub fn read_all(files: &'f [ProtoFile<'a>]) -> Result<Self, ProtoDiagnostic> {
        Self::over(files, 0, files.len()).map_err(ProtoDiagnostic::from)
    }

    /// The type tables a link produced and each file's own options, given up by
    /// the linker that borrows the files: what the typed reader needs to read a
    /// message after the files are gone, and what a writer that narrows by the
    /// nanopb options reads them from (`wz_app_frame::proto_decode::SchemaSet`).
    pub fn into_types(self) -> (Vec<Msg>, Vec<EnumInfo>, Vec<Vec<FieldOption>>) {
        (self.msgs, self.enums, self.options)
    }

    /// The names of the schema, taken out of a linker that is done linking: what is left answers no
    /// name, and goes to [`Self::into_types`].
    pub fn take_names(&mut self) -> LinkedNames {
        LinkedNames {
            files: self.files.iter().map(|f| String::from(f.name)).collect(),
            symbols: mem::take(&mut self.symbols),
        }
    }

    /// The linker of `files`, the names known to be distinct and `count` of the files from
    /// `first` read, each with what it imports.
    #[inline(never)]
    fn over(files: &'f [ProtoFile<'a>], first: usize, count: usize) -> Result<Self, Refused> {
        let mut linker = Linker {
            files,
            read: heap_rows(files.len())?,
            options: heap_rows(files.len())?,
            symbols: SortedVecMap::new(),
            msgs: Vec::new(),
            enums: Vec::new(),
            extensions: SortedVecMap::new(),
        };
        for (i, f) in files.iter().enumerate() {
            if linker.file_named(f.name) != Some(i) {
                let told = try_sentence![
                    "two files are named `",
                    f.name,
                    "`: imports are resolved by name, so each name can stand for one file"
                ];
                return Err(Refused::new(None, None, told));
            }
            push_heap_row(&mut linker.read, FileRead::default())?;
            push_heap_row(&mut linker.options, Vec::new())?;
        }
        let mut chain = Vec::new();
        for file in first..first.saturating_add(count) {
            linker.load(file, &mut chain)?;
        }
        Ok(linker)
    }
}

/// What a linked schema answers by name, held once the linker that borrows the files is gone:
/// which message a caller names, and which file a problem is in.
#[derive(Debug)]
pub struct LinkedNames {
    /// The files' names, by the index a message's `file` holds.
    files: Vec<String>,
    symbols: SortedVecMap<String, Symbol>,
}

impl LinkedNames {
    /// The name of the file at `file`; empty for an index the schema has no file at.
    pub fn name_of(&self, file: usize) -> &str {
        self.files.get(file).map_or("", String::as_str)
    }

    /// [`Linker::root_message`], of the linker these names were taken from.
    pub fn root_message(&self, name: &str, root_file: usize) -> Result<usize, ProtoDiagnostic> {
        root_called(&self.symbols, name, self.name_of(root_file))
    }
}

/// The index of the message `name` of a schema whose root file is `here`, which a refusal blames.
fn root_called(
    symbols: &SortedVecMap<String, Symbol>,
    name: &str,
    here: &str,
) -> Result<usize, ProtoDiagnostic> {
    match symbols.get(name).copied() {
        Some(Symbol {
            kind: Kind::Message(idx),
            ..
        }) => Ok(idx),
        Some(Symbol { kind, .. }) => Err(ProtoDiagnostic::in_file(
            here,
            sentence![
                "`",
                name,
                "` is ",
                match kind {
                    Kind::Enum(_) => "an enum",
                    Kind::Package => "a package",
                    Kind::Service => "a service",
                    Kind::Field | Kind::Oneof | Kind::EnumValue => "a member of a message or enum",
                    Kind::Message(_) => "a message",
                },
                ", not a message"
            ],
        )),
        None => Err(ProtoDiagnostic::in_file(
            here,
            sentence![
                "the message `",
                name,
                "` is not defined in this file or in the files it imports (the name is the \
                 full name, package included)"
            ],
        )),
    }
}

impl FileOptions for Linker<'_, '_> {
    fn options_of_file(&self, file: usize) -> &[FieldOption] {
        self.options.get(file).map_or(&[][..], Vec::as_slice)
    }
}

impl LinkedTypes for Linker<'_, '_> {
    fn linked_messages(&self) -> &[Msg] {
        &self.msgs
    }

    fn linked_enums(&self) -> &[EnumInfo] {
        &self.enums
    }
}

impl<'a> Linker<'_, 'a> {
    pub fn name_of(&self, file: usize) -> &'a str {
        self.files[file].name
    }

    /// The file handed over under `name`.
    fn file_named(&self, name: &str) -> Option<usize> {
        self.files.iter().position(|f| f.name == name)
    }

    /// The refusal at `pos` of the file `file`, for the sentence `text` makes with `stated`.
    #[cold]
    #[inline(never)]
    fn refused(&self, file: usize, pos: Pos, text: &str, stated: &[Piece<'_>]) -> Refused {
        Refused::new(
            Some(self.name_of(file)),
            Some(pos),
            try_text_of(text, stated),
        )
    }

    /// The syntax tree of the file `idx`.
    fn parsed(&self, idx: usize) -> Result<FileAst, Refused> {
        let text = utf8(self.name_of(idx), self.files[idx].text)?;
        parse_file(text).map_err(|refused| match refused.told() {
            Some(e) => Refused::new(Some(self.name_of(idx)), Some(e.pos), Ok(e.reason)),
            None => Refused::NO_ROOM,
        })
    }

    /// Parse `idx`, load what it imports, then link it -- the order `protoc`
    /// builds in, so the first problem found is the one it would report.
    #[inline(never)]
    fn load(&mut self, idx: usize, chain: &mut Vec<usize>) -> Result<(), Refused> {
        if self.read[idx].state == State::Done {
            return Ok(());
        }
        self.read[idx].state = State::Loading;
        push_heap_row(chain, idx)?;
        let mut ast = self.parsed(idx)?;
        self.read[idx].imports = mem::take(&mut ast.imports);

        // What this file's importers will be able to see, and what this file
        // itself can: `import public` re-exports, a plain `import` does not.
        let (mut exports, mut visible) = (Vec::new(), Vec::new());
        see(&mut exports, &[idx])?;
        see(&mut visible, &[idx])?;
        let mut at = 0;
        while let Some(import) = self.read[idx].imports.get(at) {
            let Some(target) = self.file_named(&import.path) else {
                return Err(refused_in!(
                    self,
                    idx,
                    import.pos,
                    "import \"",
                    import.path,
                    "\" is not among the files given: imports are matched by name against that \
                     list"
                ));
            };
            if self.read[idx].imports[..at]
                .iter()
                .any(|earlier| earlier.path == import.path)
            {
                return Err(refused_in!(
                    self,
                    idx,
                    import.pos,
                    "import \"",
                    import.path,
                    "\" is listed twice"
                ));
            }
            if self.read[target].state == State::Loading {
                return Err(self.cycle(target, chain));
            }
            if chain.len() >= MAX_IMPORT_DEPTH {
                return Err(refused_in!(
                    self,
                    idx,
                    import.pos,
                    "imports are nested more than ",
                    MAX_IMPORT_DEPTH,
                    " files deep"
                ));
            }
            let public = import.kind == ImportKind::Public;
            self.load(target, chain)?;
            let exported = &self.read[target].exports;
            see(&mut visible, exported)?;
            if public {
                see(&mut exports, exported)?;
            }
            at += 1;
        }

        let file = &mut self.read[idx];
        file.syntax = ast.syntax;
        file.exports = exports;
        file.visible = visible;
        self.options[idx] = mem::take(&mut ast.options);
        self.link_file(idx, ast)?;
        self.read[idx].state = State::Done;
        let left = chain.pop();
        debug_assert_eq!(left, Some(idx), "the load leaves the file it entered");
        Ok(())
    }

    /// The diagnostic for an import that comes back to a file being loaded.
    ///
    /// Blamed, as `protoc` does, in the file where the cycle starts, at the
    /// import that leads along it.
    #[cold]
    #[inline(never)]
    fn cycle(&self, start: usize, chain: &[usize]) -> Refused {
        let from = chain.iter().position(|&f| f == start).unwrap_or(0);
        let told = || -> Told {
            let mut told = kept("file recursively imports itself: ")?;
            for &file in chain.get(from..).unwrap_or(chain) {
                push_heap_text(&mut told, self.name_of(file))?;
                push_heap_text(&mut told, " -> ")?;
            }
            push_heap_text(&mut told, self.name_of(start))?;
            Ok(told)
        };
        let next = chain.get(from + 1).copied().unwrap_or(start);
        let wanted = self.name_of(next);
        let site = self.read[start]
            .imports
            .iter()
            .find(|import| import.path == wanted)
            .map_or(Pos { line: 1, col: 1 }, |import| import.pos);
        Refused::new(Some(self.name_of(start)), Some(site), told())
    }

    // ---- symbols ----------------------------------------------------------

    /// Put `full` into the symbol table, refusing a name that stands for something already.
    #[inline(never)]
    fn declare(&mut self, full: String, kind: Kind, file: usize, pos: Pos) -> Result<(), Refused> {
        let Some(prev) = self.find(&full) else {
            self.symbols.make_room()?;
            self.symbols.insert(full, Symbol { kind, file });
            return Ok(());
        };
        if prev.kind == Kind::Package && kind == Kind::Package {
            // Two files of one package, or a package and its parent.
            return Ok(());
        }
        let (scope, short) = full.rsplit_once('.').unwrap_or(("", full.as_str()));
        let (inside, holder, close) = if prev.file != file {
            (" in file \"", self.name_of(prev.file), "\"")
        } else if scope.is_empty() {
            ("", "", "")
        } else {
            (" in \"", scope, "\"")
        };
        let sibling = if kind == Kind::EnumValue || prev.kind == Kind::EnumValue {
            " (enum values are siblings of their enum, not children of it, so a value \
             name must be unique in the enclosing scope)"
        } else {
            ""
        };
        Err(refused_in!(
            self,
            file,
            pos,
            "\"",
            short,
            "\" is already defined",
            inside,
            holder,
            close,
            sibling
        ))
    }

    /// Register one enum: its own name, then its values as siblings.
    #[inline(never)]
    fn declare_enum(&mut self, scope: &str, e: &mut EnumDecl, file: usize) -> Result<(), Refused> {
        let full_name = join(scope, &e.name.name)?;
        let kind = Kind::Enum(self.enums.len());
        self.declare(kept(&full_name)?, kind, file, e.name.pos)?;
        for ((name, _), pos) in e.values.iter().zip(&e.placed) {
            self.declare(join(scope, name)?, Kind::EnumValue, file, *pos)?;
        }
        let made = EnumInfo {
            full_name,
            syntax: self.read[file].syntax,
            values: mem::take(&mut e.values),
        };
        push_heap_row(&mut self.enums, made)?;
        Ok(())
    }

    /// Register one message and everything inside it, in the order `protoc`
    /// does: the message, its oneofs, its fields, then its nested messages and
    /// enums. The order decides which of two clashing names is blamed.
    #[inline(never)]
    fn declare_message(
        &mut self,
        scope: &str,
        parent: Option<usize>,
        m: &mut MessageDecl,
        file: usize,
    ) -> Result<(), Refused> {
        let full = join(scope, &m.name.name)?;
        let idx = self.msgs.len();
        self.declare(kept(&full)?, Kind::Message(idx), file, m.name.pos)?;
        let mut oneofs = heap_rows(m.oneofs.len())?;
        for o in &mut m.oneofs {
            self.declare(join(&full, &o.name)?, Kind::Oneof, file, o.pos)?;
            push_heap_row(&mut oneofs, mem::take(&mut o.name))?;
        }
        for f in &m.fields {
            self.declare(join(&full, &f.name.name)?, Kind::Field, file, f.name.pos)?;
        }
        let made = Msg {
            full_name: kept(&full)?,
            file,
            parent,
            syntax: self.read[file].syntax,
            fields: Vec::new(),
            oneofs,
            docs: mem::take(&mut m.docs),
            options: mem::take(&mut m.options),
            blockers: Vec::new(),
        };
        push_heap_row(&mut self.msgs, made)?;
        for n in &mut m.nested {
            self.declare_message(&full, Some(idx), n, file)?;
        }
        for e in &mut m.enums {
            self.declare_enum(&full, e, file)?;
        }
        Ok(())
    }

    /// Declare everything the file `file` writes, then link it.
    fn link_file(&mut self, file: usize, mut ast: FileAst) -> Result<(), Refused> {
        let mut package = String::new();
        if let Some(p) = &ast.package {
            for part in p.name.split('.') {
                package = join(&package, part)?;
                self.declare(kept(&package)?, Kind::Package, file, p.pos)?;
            }
        }
        self.read[file].package = kept(&package)?;
        let mut linked = self.msgs.len();
        for m in &mut ast.messages {
            self.declare_message(&package, None, m, file)?;
        }
        for e in &mut ast.enums {
            self.declare_enum(&package, e, file)?;
        }
        for s in &ast.services {
            self.declare(join(&package, &s.name)?, Kind::Service, file, s.pos)?;
        }

        for m in &mut ast.messages {
            self.link_message(&mut linked, m, file)?;
        }
        // After the messages, as `protoc` cross-links a file's own extensions
        // after its messages.
        self.link_extends(&package, &ast.extends, file)
    }

    // ---- resolving field types -------------------------------------------

    #[inline(never)]
    fn find(&self, name: &str) -> Option<Symbol> {
        self.symbols.get(name).copied()
    }

    /// The symbol a name written inside `relative_to` refers to
    /// -- `protoc`'s own search (`DescriptorBuilder::LookupSymbol`):
    /// the first part of the name is looked for in the enclosing scopes from
    /// the innermost out, the first scope that has it wins, and the rest of a
    /// dotted name is then looked for inside what was found, with no turning
    /// back. A symbol of the right name that a name cannot descend into is
    /// stepped over, and so, under [`Want::Type`], is one that is not a type.
    fn lookup(&self, name: &str, relative_to: &str, want: Want) -> Result<Option<Symbol>, Refused> {
        if let Some(absolute) = name.strip_prefix('.') {
            return Ok(self.find(absolute));
        }
        let first = name.split('.').next().unwrap_or(name);
        let mut scope = relative_to;
        loop {
            match scope.rsplit_once('.') {
                None => return Ok(self.find(name)),
                Some((outer, _)) => scope = outer,
            }
            let Some(sym) = self.find(&join(scope, first)?) else {
                continue;
            };
            if first.len() != name.len() {
                if sym.kind.is_aggregate() {
                    return Ok(self.find(&join(scope, name)?));
                }
            } else if want == Want::Extendee || sym.kind.is_type() {
                return Ok(Some(sym));
            }
        }
    }

    /// Resolve the name `written` inside `relative_to`, the full name of the field that
    /// mentions it: the type a field has, or the message an `extend` block extends, whose
    /// first extension field's name the search starts from.
    ///
    /// `protoc` looks an extendee up with LOOKUP_ALL, not the LOOKUP_TYPES a
    /// field's type gets: the first symbol of the right name is the answer even
    /// when it is not a type. MEASURED, protoc 3.21.12: an `extend Base` written
    /// in a message that has a FIELD called `Base` says `"Base" is not a message
    /// type`, where a field of type `Base` there would have found the message.
    ///
    /// `file` may name its own symbols, its direct imports' and
    /// what they re-export; another's is the error `protoc` gives for a symbol
    /// defined in a file that `file` does not import.
    #[inline(never)]
    fn resolve(
        &self,
        file: usize,
        relative_to: &str,
        written: &TypeName,
        want: Want,
    ) -> Result<MapValueKind, Refused> {
        let TypeName { text, pos } = written;
        let Some(sym) = self.lookup(text, relative_to, want)? else {
            return Err(refused_in!(
                self,
                file,
                *pos,
                "\"",
                text,
                "\" is not defined"
            ));
        };
        let found = match sym.kind {
            Kind::Message(message) => MapValueKind::Message(message),
            Kind::Enum(e) if want == Want::Type => MapValueKind::Enum(e),
            _ => {
                let wanted = match want {
                    Want::Type => "type",
                    Want::Extendee => "message type",
                };
                return Err(refused_in!(
                    self,
                    file,
                    *pos,
                    "\"",
                    text,
                    "\" is not a ",
                    wanted
                ));
            }
        };
        if !self.read[file].visible.contains(&sym.file) {
            return Err(refused_in!(
                self,
                file,
                *pos,
                "\"",
                text,
                "\" seems to be defined in \"",
                self.name_of(sym.file),
                "\", which is not imported by \"",
                self.name_of(file),
                "\"; to use it here, add the import"
            ));
        }
        Ok(found)
    }

    /// Record which message each of `extends`, written in `scope`, extends, so a root that
    /// reaches the message can be refused, and refuse an extendee that does not resolve now.
    ///
    /// Nothing is checked about the extension fields themselves (see the module
    /// documentation), so only the message is looked up.
    #[inline(never)]
    fn link_extends(
        &mut self,
        scope: &str,
        extends: &[ExtendDecl],
        file: usize,
    ) -> Result<(), Refused> {
        for e in extends {
            let first = join(scope, e.first_field())?;
            let extended = self.resolve(file, &first, &e.extendee, Want::Extendee)?;
            if let MapValueKind::Message(target) = extended {
                let blocker = Blocker {
                    file,
                    pos: e.pos,
                    kind: BlockerKind::Extend,
                };
                push_heap_row(&mut self.msgs[target].blockers, blocker)?;
            }
            // The block's fields are extensions declared in `scope`; an option that
            // names one is told where it is declared by this record.
            for name in &e.fields {
                let kind = Kind::Field;
                self.extensions.make_room()?;
                self.extensions
                    .get_or_insert_with(join(scope, name)?, || Symbol { kind, file });
            }
        }
        Ok(())
    }

    /// The extension field an option written inside the message `msg` names, if
    /// a file read declares one of that name.
    ///
    /// `written` is the name as the file spelled it; only a name whose FIRST part
    /// is parenthesised is an extension's (`(ext)`, `(.pkg.ext).field`), and the
    /// answer is the declaration of that first part. The name inside the
    /// parentheses is searched the way `protoc` searches a relative name: from
    /// the message outwards, each enclosing scope in turn, then the package, then
    /// the top; a leading `.` names the full name directly. Nothing is guessed: a
    /// name no read file declares has no answer, and that is the caller's
    /// "unresolved".
    pub fn extension_named(&self, msg: usize, written: &str) -> Option<(String, Extension)> {
        let inner = written.strip_prefix('(')?;
        let (inner, _) = inner.split_once(')')?;
        let found = |name: String| {
            let file = self.extensions.get(&name)?.file;
            // The package is the one the file declares, which the extension's scope starts with
            // when its block is at the top level and is not when it is inside a message.
            let package = self.read[file].package.clone();
            Some((name, Extension { file, package }))
        };
        if let Some(absolute) = inner.strip_prefix('.') {
            return found(String::from(absolute));
        }
        let mut scope = self.msgs[msg].full_name.as_str();
        loop {
            let name = match scope {
                "" => String::from(inner),
                scope => sentence![scope, ".", inner],
            };
            if let Some(extension) = found(name) {
                return Some(extension);
            }
            match scope.rsplit_once('.') {
                Some((outer, _)) => scope = outer,
                None if scope.is_empty() => return None,
                None => scope = "",
            }
        }
    }

    /// Link the message at `next` among the messages, which `m` writes, and those inside it,
    /// which are after it in the order they were declared; `next` is then past them.
    #[inline(never)]
    fn link_message(
        &mut self,
        next: &mut usize,
        m: &mut MessageDecl,
        file: usize,
    ) -> Result<(), Refused> {
        let idx = *next;
        *next += 1;
        let full = kept(&self.msgs[idx].full_name)?;
        // The highest number so far: one above it is not used already.
        let mut highest = 0;
        for f in &mut m.fields {
            let number = f.number;
            let place = f.number_pos;
            if number == 0 {
                return Err(refused_in!(
                    self,
                    file,
                    place,
                    "field numbers must be positive integers"
                ));
            }
            if number > MAX_FIELD_NUMBER {
                return Err(refused_in!(
                    self,
                    file,
                    place,
                    "field numbers cannot be greater than ",
                    MAX_FIELD_NUMBER
                ));
            }
            if (19_000..=19_999).contains(&number) {
                return Err(refused_in!(
                    self,
                    file,
                    place,
                    "field numbers 19000 through 19999 are reserved for the protocol buffer \
                     library implementation"
                ));
            }
            if m.reserved_ranges
                .iter()
                .any(|&(a, b)| (a..=b).contains(&number))
            {
                return Err(refused_in!(
                    self,
                    file,
                    place,
                    "field `",
                    f.name.name,
                    "` uses the reserved number ",
                    number
                ));
            }
            if m.reserved_names.contains(&f.name.name) {
                return Err(refused_in!(
                    self,
                    file,
                    f.name.pos,
                    "the field name `",
                    f.name.name,
                    "` is reserved"
                ));
            }
            if number <= highest {
                let before = &self.msgs[idx].fields;
                if let Some(first) = before.iter().find(|e| e.number == number) {
                    return Err(refused_in!(
                        self,
                        file,
                        place,
                        "field number ",
                        number,
                        " is already used in \"",
                        full,
                        "\" by field `",
                        first.name,
                        "`"
                    ));
                }
            }
            highest = highest.max(number);
            let (target, kind, ty_pos) = self.link_type(idx, &full, f, file)?;
            let linked = Fld {
                name: mem::take(&mut f.name.name),
                number,
                target,
                ty_pos,
                kind,
                label: f.label,
                oneof: f.oneof,
                options: mem::take(&mut f.options),
                docs: mem::take(&mut f.docs),
            };
            push_heap_row(&mut self.msgs[idx].fields, linked)?;
        }

        for n in &mut m.nested {
            self.link_message(next, n, file)?;
        }
        // After the fields and the nested messages, as `protoc` cross-links a
        // message's own extensions after both.
        self.link_extends(&full, &m.extends, file)
    }

    /// What the field `f` of the message `idx`, called `full`, holds, and where it is blamed
    /// for it.
    #[inline(never)]
    fn link_type(
        &mut self,
        idx: usize,
        full: &str,
        f: &FieldDecl,
        file: usize,
    ) -> Result<(Target, FieldKind, Pos), Refused> {
        let (key, value) = match &f.ty {
            FieldType::Value(value) => (None, value),
            FieldType::Map(map) => {
                let Some(key) = map.key else {
                    let reason = map.key_error.as_deref();
                    return Err(refused_in!(
                        self,
                        file,
                        f.ty_pos,
                        reason.unwrap_or("internal: a map key without a kind")
                    ));
                };
                (Some(key), &map.value)
            }
            FieldType::Group(group) => {
                // The parser put the group's message beside this field, so
                // it is the symbol of that name in this message's scope.
                let Some(Symbol {
                    kind: Kind::Message(target),
                    ..
                }) = self.find(&join(full, group)?)
                else {
                    let told = kept("internal: group message not registered");
                    return Err(Refused::new(Some(self.name_of(file)), None, told));
                };
                let blocker = Blocker {
                    file,
                    pos: f.ty_pos,
                    kind: BlockerKind::Group(kept(group)?),
                };
                push_heap_row(&mut self.msgs[idx].blockers, blocker)?;
                return Ok((Target::Message(target), FieldKind::Group, f.ty_pos));
            }
        };
        let (value, pos) = match value {
            ValueType::Scalar(scalar) => (MapValueKind::Scalar(*scalar), f.ty_pos),
            ValueType::Named(written) => {
                let field = join(full, &f.name.name)?;
                let held = self.resolve(file, &field, written, Want::Type)?;
                (held, written.pos)
            }
        };
        let message = match value {
            MapValueKind::Message(message) => Some(message),
            _ => None,
        };
        Ok(match key {
            Some(key) => (Target::Map(message), FieldKind::Map { key, value }, pos),
            None => (
                message.map_or(Target::Leaf, Target::Message),
                match value {
                    MapValueKind::Scalar(scalar) => FieldKind::Scalar(scalar),
                    MapValueKind::Enum(e) => FieldKind::Enum(e),
                    MapValueKind::Message(message) => FieldKind::Message(message),
                },
                pos,
            ),
        })
    }

    // ---- the root and the expansion --------------------------------------

    pub fn root_message(&self, name: &str, root_file: usize) -> Result<usize, ProtoDiagnostic> {
        root_called(&self.symbols, name, self.name_of(root_file))
    }

    /// The messages the expansion from `root` visits, each once, in the order
    /// it first reaches them (a field's message before the next field's, the
    /// way [`Self::expand_names`] names them).
    ///
    /// Found with a work list and not by recursion: a chain of distinct
    /// messages can be as long as the schema, and this runs before the expansion
    /// whose depth bound would stop a recursive walk.
    pub fn reached_from(&self, root: usize) -> Vec<usize> {
        let mut seen = alloc::vec![false; self.msgs.len()];
        let mut order = Vec::new();
        let mut pending = alloc::vec![root];
        while let Some(msg) = pending.pop() {
            if core::mem::replace(&mut seen[msg], true) {
                continue;
            }
            order.push(msg);
            // Reversed, so the first field's message is the next one popped.
            for f in self.msgs[msg].fields.iter().rev() {
                match f.target {
                    Target::Message(inner) | Target::Map(Some(inner)) => pending.push(inner),
                    Target::Leaf | Target::Map(None) => {}
                }
            }
        }
        order
    }

    /// Refuse a `group` or an `extend` that touches a message the expansion
    /// from `root` visits.
    ///
    /// Both are read wherever they are written, because the reader cannot know
    /// before it has the root whether they matter; this is where it finds out.
    /// A group is a field of the message that holds it, and an extension is
    /// declared outside the message it extends, so a declaration for either
    /// message would have to leave a field out or invent a path for it.
    pub fn refuse_what_the_root_reaches(&self, root: usize) -> Result<(), ProtoDiagnostic> {
        let root_name = self.msgs[root].full_name.as_str();
        for msg in self.reached_from(root) {
            let held = &self.msgs[msg];
            let Some(blocker) = held.blockers.first() else {
                continue;
            };
            let reaches = if msg == root {
                String::from("is the root message")
            } else {
                sentence!["the root message `", root_name, "` reaches"]
            };
            let reason = match &blocker.kind {
                BlockerKind::Group(group) => sentence![
                    "group fields are not supported: the group `",
                    group,
                    "` is a field of `",
                    held.full_name,
                    "`, which ",
                    reaches,
                    "; a group is written on the wire with the deprecated start-group / \
                     end-group markers, which the payload reader does not decode"
                ],
                BlockerKind::Extend => sentence![
                    "`extend` is not supported: it extends `",
                    held.full_name,
                    "`, which ",
                    reaches,
                    "; an extension's fields are declared outside the message they extend, so \
                     this reader could not attach their names to it"
                ],
            };
            return Err(ProtoDiagnostic::at(
                self.name_of(blocker.file),
                blocker.pos,
                reason,
            ));
        }
        Ok(())
    }

    /// Whether the file `file` indexes was read: the root file and what it
    /// imports, transitively. A file nothing imports is not.
    pub fn has_read(&self, file: usize) -> bool {
        self.read.get(file).is_some_and(|f| f.state == State::Done)
    }

    /// Name every field of the message `root` to `sink`, with its path, in the
    /// order the module documentation states, recursing into the messages its
    /// fields hold.
    ///
    /// # Errors
    ///
    /// A message that contains itself, a path more than [`MAX_PATH_DEPTH`]
    /// messages deep, or the first error `sink` gives.
    pub fn expand_names(
        &self,
        root: usize,
        sink: &mut impl NameSink,
    ) -> Result<(), ProtoDiagnostic> {
        self.expand(root, "", &mut Vec::new(), sink)
    }

    /// Name the fields of `msg` under `prefix`, recursing into message types.
    /// `stack` is the messages being expanded, outermost first.
    fn expand(
        &self,
        msg: usize,
        prefix: &str,
        stack: &mut Vec<usize>,
        out: &mut impl NameSink,
    ) -> Result<(), ProtoDiagnostic> {
        stack.push(msg);
        for f in &self.msgs[msg].fields {
            let path = if prefix.is_empty() {
                sentence![f.number]
            } else {
                sentence![prefix, ".", f.number]
            };
            out.name(&path, &f.name)?;
            match f.target {
                Target::Leaf => {}
                Target::Message(inner) => self.descend(inner, &path, f.ty_pos, stack, out)?,
                Target::Map(value) => {
                    out.name(&sentence![path, ".1"], "key")?;
                    let value_path = sentence![path, ".2"];
                    out.name(&value_path, "value")?;
                    if let Some(inner) = value {
                        self.descend(inner, &value_path, f.ty_pos, stack, out)?;
                    }
                }
            }
        }
        let left = stack.pop();
        debug_assert_eq!(left, Some(msg), "the walk leaves the message it entered");
        Ok(())
    }

    /// Step into the message `inner` at `path`, refusing a message that is
    /// already being expanded and a chain that is too long.
    fn descend(
        &self,
        inner: usize,
        path: &str,
        ty_pos: Pos,
        stack: &mut Vec<usize>,
        out: &mut impl NameSink,
    ) -> Result<(), ProtoDiagnostic> {
        let holder = &self.msgs[stack.last().copied().unwrap_or(inner)];
        let here = self.name_of(holder.file);
        if let Some(from) = stack.iter().position(|&m| m == inner) {
            let mut chain: Vec<&str> = stack
                .get(from..)
                .unwrap_or(stack.as_slice())
                .iter()
                .map(|&m| self.msgs[m].full_name.as_str())
                .collect();
            chain.push(self.msgs[inner].full_name.as_str());
            return Err(ProtoDiagnostic::at(
                here,
                ty_pos,
                sentence![
                    "the message `",
                    self.msgs[inner].full_name,
                    "` contains itself (",
                    chain.join(" -> "),
                    "): its fields would need a declaration at every depth, so a recursive \
                     message cannot be declared"
                ],
            ));
        }
        if stack.len() >= MAX_PATH_DEPTH {
            return Err(ProtoDiagnostic::at(
                here,
                ty_pos,
                sentence![
                    "messages are nested more than ",
                    MAX_PATH_DEPTH,
                    " levels deep at `",
                    path,
                    "`"
                ],
            ));
        }
        self.expand(inner, path, stack, out)
    }
}

/// Add to `files` those of `more` it does not hold.
fn see(files: &mut Vec<usize>, more: &[usize]) -> Result<(), CapacityFull<usize>> {
    for file in more {
        if !files.contains(file) {
            push_heap_row(files, *file)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const P3: &str = "syntax = \"proto3\";\n";

    fn files<'a>(texts: &[(&'a str, &'a str)]) -> Vec<ProtoFile<'a>> {
        texts
            .iter()
            .map(|&(name, text)| ProtoFile {
                name,
                text: text.as_bytes(),
            })
            .collect()
    }

    /// The linker over `texts`, the first of which is the root file, or a panic that prints why.
    fn linked<'f, 'a>(files: &'f [ProtoFile<'a>]) -> Linker<'f, 'a> {
        match Linker::read(files, 0) {
            Ok(linker) => linker,
            Err(d) => panic!("{d}"),
        }
    }

    /// The reason the files are refused for when they are read and linked.
    fn refused(texts: &[(&str, &str)]) -> String {
        match Linker::read(&files(texts), 0) {
            Ok(_) => panic!("the schema must be refused"),
            Err(d) => d.reason,
        }
    }

    /// Every path and name the expansion hands its sink.
    #[derive(Default)]
    struct Names(Vec<(String, String)>);

    impl NameSink for Names {
        fn name(&mut self, path: &str, name: &str) -> Result<(), ProtoDiagnostic> {
            self.0.push((String::from(path), String::from(name)));
            Ok(())
        }
    }

    #[test]
    fn the_refusals_of_the_files_and_their_imports_are_worded_byte_for_byte() {
        let one = files(&[("a.proto", P3)]);
        match Linker::read(&one, 3) {
            Ok(_) => panic!("a root outside the files must be refused"),
            Err(d) => assert_eq!(
                d.reason,
                "the root file index 3 is outside the 1 file(s) given"
            ),
        }
        assert_eq!(
            refused(&[("a.proto", P3), ("a.proto", P3)]),
            "two files are named `a.proto`: imports are resolved by name, so each name can stand \
             for one file"
        );
        assert_eq!(
            refused(&[("a.proto", "import \"b.proto\";")]),
            "import \"b.proto\" is not among the files given: imports are matched by name against \
             that list"
        );
        assert_eq!(
            refused(&[
                ("a.proto", "import \"b.proto\"; import \"b.proto\";"),
                ("b.proto", P3),
            ]),
            "import \"b.proto\" is listed twice"
        );
        assert_eq!(
            refused(&[
                ("a.proto", "import \"b.proto\";"),
                ("b.proto", "import \"a.proto\";"),
            ]),
            "file recursively imports itself: a.proto -> b.proto -> a.proto"
        );
    }

    #[test]
    fn the_refusals_of_the_names_are_worded_byte_for_byte() {
        assert_eq!(
            refused(&[("a.proto", "message M {} message M {}")]),
            "\"M\" is already defined"
        );
        assert_eq!(
            refused(&[("a.proto", "message M { message A {} message A {} }")]),
            "\"A\" is already defined in \"M\""
        );
        assert_eq!(
            refused(&[
                ("a.proto", "import \"b.proto\"; message B {}"),
                ("b.proto", "message B {}"),
            ]),
            "\"B\" is already defined in file \"b.proto\""
        );
        assert_eq!(
            refused(&[("a.proto", "enum E { A = 0; } enum F { A = 0; }")]),
            "\"A\" is already defined (enum values are siblings of their enum, not children of \
             it, so a value name must be unique in the enclosing scope)"
        );
        assert_eq!(
            refused(&[("a.proto", "syntax = \"proto3\"; message M { N n = 1; }")]),
            "\"N\" is not defined"
        );
        assert_eq!(
            refused(&[
                (
                    "a.proto",
                    "syntax = \"proto3\"; import \"c.proto\"; message A { B b = 1; }"
                ),
                ("c.proto", "import \"b.proto\";"),
                ("b.proto", "syntax = \"proto3\"; message B {}"),
            ]),
            "\"B\" seems to be defined in \"b.proto\", which is not imported by \"a.proto\"; to \
             use it here, add the import"
        );
        assert_eq!(
            refused(&[(
                "a.proto",
                "syntax = \"proto2\"; message M { extensions 1 to 9; } extend N { optional int32 \
                 x = 1; }"
            )]),
            "\"N\" is not defined"
        );
        assert_eq!(
            refused(&[(
                "a.proto",
                "syntax = \"proto2\"; enum E { Z = 0; } extend E { optional int32 x = 1; }"
            )]),
            "\"E\" is not a message type"
        );
        // A dotted name is looked for inside the message its first part names.
        let ok = files(&[(
            "a.proto",
            "syntax = \"proto3\"; message M { message A {} } message N { M.A a = 1; }",
        )]);
        linked(&ok);
    }

    #[test]
    fn the_refusals_of_the_fields_are_worded_byte_for_byte() {
        let cases = [
            (
                "message M { int32 a = 1; int32 b = 1; }",
                "field number 1 is already used in \"M\" by field `a`",
            ),
            (
                "message M { reserved 2; int32 a = 2; }",
                "field `a` uses the reserved number 2",
            ),
            (
                "message M { reserved \"a\"; int32 a = 1; }",
                "the field name `a` is reserved",
            ),
            (
                "message M { int32 a = 536870912; }",
                "field numbers cannot be greater than 536870911",
            ),
            (
                "message M { map<float, int32> a = 1; }",
                "`float` cannot be a map key: a key must be an integral type or `string`",
            ),
        ];
        for (body, reason) in cases {
            let text = String::from(P3) + body;
            assert_eq!(refused(&[("a.proto", &text)]), reason, "{body}");
        }
    }

    #[test]
    fn every_kind_of_field_is_linked_to_what_it_holds() {
        let schema = files(&[
            (
                "a.proto",
                "syntax = \"proto3\"; import \"b.proto\"; package p;\n\
                 message M { int32 a = 4; Color b = 2; In c = 3; map<string, In> d = 1; \
                 map<int32, Color> e = 5; map<bool, bytes> f = 6; repeated q.Far g = 7; \
                 message In {} enum Color { RED = 0; } }",
            ),
            ("b.proto", "import public \"c.proto\";"),
            ("c.proto", "syntax = \"proto3\"; package q; message Far {}"),
        ]);
        let linker = linked(&schema);
        let at = |name: &str| match linker.root_message(name, 0) {
            Ok(at) => at,
            Err(d) => panic!("{d}"),
        };
        let m = &linker.msgs[at("p.M")];
        let kinds: Vec<_> = m.fields.iter().map(|f| f.kind).collect();
        assert_eq!(linker.enums[0].full_name, "p.M.Color");
        let inside = at("p.M.In");
        assert_eq!(linker.msgs[inside].parent, Some(at("p.M")));
        assert!(matches!(
            kinds[..],
            [
                FieldKind::Scalar(_),
                FieldKind::Enum(0),
                FieldKind::Message(c),
                FieldKind::Map { value: MapValueKind::Message(d), .. },
                FieldKind::Map { value: MapValueKind::Enum(0), .. },
                FieldKind::Map { value: MapValueKind::Scalar(_), .. },
                FieldKind::Message(g),
            ] if c == inside && d == inside && linker.msgs[g].full_name == "q.Far"
        ));
    }

    #[test]
    fn a_number_is_found_again_below_the_highest_before_it() {
        assert_eq!(
            refused(&[(
                "a.proto",
                "syntax = \"proto3\"; message M { int32 a = 3; int32 b = 1; int32 c = 2; int32 d = 1; }"
            )]),
            "field number 1 is already used in \"M\" by field `b`"
        );
    }

    #[test]
    fn the_refusals_of_the_root_are_worded_byte_for_byte() {
        let schema = files(&[(
            "a.proto",
            "syntax = \"proto2\"; package p; enum E { Z = 0; }\n\
             message Base { extensions 100 to 200; }\n\
             extend Base { optional int32 x = 100; }\n\
             message Holder { optional Base b = 1; }\n\
             message Grouped { optional group G = 1 { optional int32 y = 2; } }",
        )]);
        let linker = linked(&schema);
        let reason = |name: &str| match linker.root_message(name, 0) {
            Ok(_) => panic!("{name} must not be a root message"),
            Err(d) => d.reason,
        };
        assert_eq!(
            reason("N"),
            "the message `N` is not defined in this file or in the files it imports (the name is \
             the full name, package included)"
        );
        assert_eq!(reason("p.E"), "`p.E` is an enum, not a message");
        assert_eq!(reason("p"), "`p` is a package, not a message");

        let blocked = |name: &str| {
            let root = match linker.root_message(name, 0) {
                Ok(root) => root,
                Err(d) => panic!("{d}"),
            };
            match linker.refuse_what_the_root_reaches(root) {
                Ok(()) => panic!("{name} reaches what the reader refuses"),
                Err(d) => d.reason,
            }
        };
        assert_eq!(
            blocked("p.Holder"),
            "`extend` is not supported: it extends `p.Base`, which the root message \
             `p.Holder` reaches; an extension's fields are declared outside the message they \
             extend, so this reader could not attach their names to it"
        );
        assert_eq!(
            blocked("p.Base"),
            "`extend` is not supported: it extends `p.Base`, which is the root message; an \
             extension's fields are declared outside the message they extend, so this reader \
             could not attach their names to it"
        );
        assert_eq!(
            blocked("p.Grouped"),
            "group fields are not supported: the group `G` is a field of `p.Grouped`, which is \
             the root message; a group is written on the wire with the deprecated start-group / \
             end-group markers, which the payload reader does not decode"
        );
    }

    #[test]
    fn the_paths_and_the_refusals_of_the_expansion_are_worded_byte_for_byte() {
        let schema = files(&[(
            "a.proto",
            "syntax = \"proto3\"; message N { int32 v = 1; }\n\
             message M { int32 a = 1; N n = 2; map<string, N> m = 3; }\n\
             message R { R again = 4; }",
        )]);
        let linker = linked(&schema);
        let root = |name: &str| match linker.root_message(name, 0) {
            Ok(root) => root,
            Err(d) => panic!("{d}"),
        };
        let mut names = Names::default();
        if let Err(d) = linker.expand_names(root("M"), &mut names) {
            panic!("{d}");
        }
        let expected = [
            ("1", "a"),
            ("2", "n"),
            ("2.1", "v"),
            ("3", "m"),
            ("3.1", "key"),
            ("3.2", "value"),
            ("3.2.1", "v"),
        ];
        assert_eq!(
            names.0,
            expected.map(|(p, n)| (String::from(p), String::from(n)))
        );
        match linker.expand_names(root("R"), &mut Names::default()) {
            Ok(()) => panic!("a message that holds itself must be refused"),
            Err(d) => assert_eq!(
                d.reason,
                "the message `R` contains itself (R -> R): its fields would need a declaration \
                 at every depth, so a recursive message cannot be declared"
            ),
        }
    }
    #[test]
    fn dotted_and_extension_names_are_cut_no_panic() {
        let nested = files(&[(
            "a.proto",
            "syntax = \"proto3\"; package p.q;\n\
             message M { message A { message B {} } }\n\
             message N { M.A.B b = 1; }",
        )]);
        linked(&nested);
        assert_eq!(
            refused(&[(
                "a.proto",
                "syntax = \"proto3\"; package p.q; message M {} message N { M.X b = 1; }"
            )]),
            "\"M.X\" is not defined"
        );

        let schema = files(&[(
            "a.proto",
            "syntax = \"proto2\"; package p;\n\
             message Base { extensions 100 to 200; }\n\
             extend Base { optional int32 ext = 100; }\n\
             message M { message In {} }",
        )]);
        let linker = linked(&schema);
        let inner = match linker.root_message("p.M.In", 0) {
            Ok(inner) => inner,
            Err(d) => panic!("{d}"),
        };
        let found = |written: &str| linker.extension_named(inner, written).map(|(name, _)| name);
        assert_eq!(found("(ext)").as_deref(), Some("p.ext"));
        assert_eq!(found("(.p.ext)").as_deref(), Some("p.ext"));
        assert_eq!(found("(ext).field").as_deref(), Some("p.ext"));
        assert_eq!(found("(ext"), None);
        assert_eq!(found("(nope)"), None);
        assert_eq!(found("ext"), None);
    }
}
