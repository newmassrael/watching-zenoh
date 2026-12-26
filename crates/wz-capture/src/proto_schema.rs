// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `.proto` schema text turned into DECLARATION text.
//!
//! ## What this is for
//!
//! protobuf's wire format carries field numbers and no names, so a payload read
//! with [`crate::payload::formats::Protobuf`] shows `3.2` where the author wrote
//! `temperature`. [`crate::payload::formats::FormatMap`] takes the names the way
//! it takes every other piece of configuration: as declaration text, one
//! declaration per line --
//!
//! ```text
//! #@a.proto="syntax ..."           the schema file, as one JSON string
//! demo/**=protobuf@pkg.Outer       which decoder and message read the payload
//! demo/**:3=sensor                 what field 3 is called
//! demo/**:3.2=celsius              what field 2 INSIDE field 3 is called
//! ```
//!
//! A person who owns a `.proto` file should not have to type those lines, and
//! the consumer that wants to let them choose the file must not parse `.proto`
//! itself: a second reader of a language, inside the program that LINKS this
//! library, is a second opinion about which field is which, and the two
//! disagree exactly at the unusual constructs. The one reader is
//! `wz_app_frame::proto_schema`, whose items this module re-exports at the
//! paths they have always had here; what this module adds is the text, in the
//! dialect the existing doors already install and validate.
//!
//! ## What comes out
//!
//! For a key pattern `K` and a root message `pkg.Outer`:
//!
//! * one schema file line `#@<file>="<text>"` per file the root file reaches
//!   (itself and what it imports), in the order the files were handed over, so
//!   the text carries the schema and the payload is READ by its types
//!   ([`crate::proto_decode`]);
//! * the rule `K=protobuf@pkg.Outer`, naming the root message by its full name;
//! * the name lines below. They name what the typed reading names already, and
//!   are kept so that a rule a consumer rewrites to a bare `protobuf` (a walk of
//!   the wire) still names its fields, as the text this door wrote before it
//!   carried the files did;
//! * one `K:path=name` line per field of the root message, in declaration order,
//!   where `path` is the field NUMBER and `name` the field name as written;
//! * and, directly after the line of a field whose type is a message, the lines
//!   of that message's fields, whose path is the parent's path, a dot, and the
//!   field number -- the spelling [`crate::payload::formats::Protobuf`] gives a
//!   nested field (`3.2`), because a declaration is matched to a decoded path by
//!   equality of text.
//!
//! Repeated fields are the same path as a singular one: the decoder reports
//! every occurrence under one path, and one declaration names them all. A field
//! in a `oneof` is an ordinary field. An enum-typed or scalar field names its
//! own path and nothing under it.
//!
//! ### A `map<K, V>` field
//!
//! On the wire a map is a REPEATED field of an entry message whose key is field
//! 1 and whose value is field 2 (`google/protobuf/descriptor.proto`, the
//! comment on `MessageOptions.map_entry`). Declared as `m` with number 5 it
//! emits
//!
//! ```text
//! K:5=m
//! K:5.1=key
//! K:5.2=value
//! ```
//!
//! and, when `V` is a message, the lines of `V`'s fields under `5.2`. `key` and
//! `value` are the names `protoc` gives the entry message's two fields, so a
//! tree compared against a compiled descriptor needs no special case.
//!
//! ### Many key patterns of one schema
//!
//! [`declarations_from_proto_many`] writes one text for a list of pairs, a key
//! pattern and its root message each. The file lines come once, at the head, and
//! each pair's rule and names follow in the order of the list; the files are read
//! once. It is what the texts of the pairs concatenate to, less the file lines
//! that repeat.
//!
//! ## What goes in, and what is refused
//!
//! What the reader takes and what it refuses, and in which order, is the
//! reader's documentation (`wz_app_frame::proto_schema`). This module adds
//! refusals of its own: a key pattern or a file name that holds a line break,
//! which would end its declaration; a file name the declaration dialect reads as
//! a ROS 2 interface definition (`.msg`, `.srv`, `.action`); and an expansion of
//! more than [`MAX_DECLARATIONS`] lines for one key pattern. The last matters
//! because a schema with no cycle can still expand exponentially: a message that
//! holds two of a message that holds two of another, ten times over, is a
//! thousand paths from a ten-line file.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::payload::formats::{escape_field, FormatMap};
use crate::proto_decode::SchemaSet;
use crate::ros_msg::is_definition_file;

use wz_app_frame::proto_schema::{text_of, NameSink};
pub use wz_app_frame::proto_schema::{
    ProtoDiagnostic, ProtoFile, MAX_IMPORT_DEPTH, MAX_PATH_DEPTH,
};
// The linked tables the value, description, range and size doors of this crate
// read. Not part of this crate's surface, as they were not before they moved.
pub(crate) use wz_app_frame::proto_schema::{
    FieldKind, Fld, LinkedNames, LinkedTypes, Linker, MapValueKind, Msg,
};

/// The most lines the result for ONE key pattern may hold, the file lines and
/// the rule line included.
pub const MAX_DECLARATIONS: usize = 16_384;

/// The declarations a schema produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtoDeclarations {
    /// The declaration text: a schema file line per file read, the rule line,
    /// then one line per named path, each ending in a newline.
    pub text: String,
    /// How many declarations the text holds, which is the number
    /// [`FormatMap::declare_all`] reports installing for it.
    pub installed: usize,
}

/// Turn the schema in `files` into declarations for `key_pattern`.
///
/// `key_pattern` is a key expression as its author means it, NOT declaration
/// text: the characters the declaration dialect reserves are quoted here. It
/// must not hold a line break, which would end the declaration.
/// `root_message` is the root message's full name. `root_file` indexes `files`.
///
/// # Errors
///
/// A [`ProtoDiagnostic`] for the first problem found; see the module documentation
/// for what is refused. The produced text is always accepted by
/// [`FormatMap::declare_all`], because it is run through it before it is
/// returned: a key pattern that dialect cannot install is refused here, with the
/// installer's own words, rather than handed back to fail somewhere else.
pub fn declarations_from_proto(
    key_pattern: &str,
    root_message: &str,
    files: &[ProtoFile<'_>],
    root_file: usize,
) -> Result<ProtoDeclarations, ProtoDiagnostic> {
    check_key_pattern(key_pattern)?;
    let linker = link(files, root_file)?;
    let root = declarable_root(&linker, root_message, root_file)?;
    let text = SchemaFiles::write(&linker, files)?;
    let lines = text.rule_and_names(&linker, root, key_pattern)?;
    let mut installer = text.installer(linker)?;
    let installed = installer.install(&lines)?;
    Ok(ProtoDeclarations {
        installed: text.lines + installed,
        text: text.text + &lines,
    })
}

/// A key pattern and the message its payloads carry: one of the pairs
/// [`declarations_from_proto_many`] declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtoBinding<'a> {
    /// The key expression as its author means it, on
    /// [`declarations_from_proto`]'s rules.
    pub key_pattern: &'a str,
    /// The message's full name, package included.
    pub root_message: &'a str,
}

/// The declarations a schema produced for a list of pairs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtoBindingDeclarations {
    /// The declaration text: each schema file once, then for every pair that
    /// was declared, in the order given, its rule and its names. Empty when no
    /// pair was declared, because a file no rule reads declares nothing.
    pub text: String,
    /// How many declarations the text holds, on
    /// [`ProtoDeclarations::installed`]'s terms.
    pub installed: usize,
    /// The pairs that were refused, in the order given. The text holds nothing
    /// of them.
    pub refused: Vec<RefusedBinding>,
}

/// One pair that could not be declared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedBinding {
    /// Its index in the list given.
    pub index: usize,
    /// Why, and where in the schema when it is about a place in it.
    pub why: ProtoDiagnostic,
}

/// Turn the schema in `files` into ONE declaration text for every pair of
/// `bindings`.
///
/// The files are read once however many pairs there are, and the text holds each
/// of them once: what [`declarations_from_proto`] writes for each pair, without
/// the files every one of those texts repeats. A key pattern is declared by the
/// first pair that can declare it, and a later pair with the same pattern is
/// refused: a key is read by the first rule that covers it, so the later rule
/// would never be used while its names still named the fields the first one's
/// message has not. Two DIFFERENT patterns that overlap are both declared, and
/// the first in the list wins where both cover a key.
///
/// # Errors
///
/// The diagnostic for what no pair can be declared without: a file that cannot
/// be read, an import that is not among them, a file name a declaration cannot
/// carry. Everything that is about one pair is in
/// [`ProtoBindingDeclarations::refused`], with the diagnostic
/// [`declarations_from_proto`] gives for it.
pub fn declarations_from_proto_many(
    bindings: &[ProtoBinding<'_>],
    files: &[ProtoFile<'_>],
    root_file: usize,
) -> Result<ProtoBindingDeclarations, ProtoDiagnostic> {
    let linker = link(files, root_file)?;
    let mut text = SchemaFiles::write(&linker, files)?;
    let written: Vec<Result<String, ProtoDiagnostic>> = bindings
        .iter()
        .map(|binding| {
            check_key_pattern(binding.key_pattern)?;
            let root = declarable_root(&linker, binding.root_message, root_file)?;
            text.rule_and_names(&linker, root, binding.key_pattern)
        })
        .collect();
    let mut installer = text.installer(linker)?;

    let mut refused = Vec::new();
    let mut declared_by: BTreeMap<&str, usize> = BTreeMap::new();
    let mut installed = text.lines;
    for (index, (binding, lines)) in bindings.iter().zip(written).enumerate() {
        let outcome = lines.and_then(|lines| {
            if let Some(first) = declared_by.get(binding.key_pattern) {
                return Err(ProtoDiagnostic::argument(format!(
                    "pair {first} of the list already declares the key pattern `{}`, and a key \
                     is read by the first rule that covers it",
                    binding.key_pattern
                )));
            }
            installed += installer.install(&lines)?;
            text.text.push_str(&lines);
            Ok(())
        });
        match outcome {
            Ok(()) => {
                declared_by.insert(binding.key_pattern, index);
            }
            Err(why) => refused.push(RefusedBinding { index, why }),
        }
    }
    if declared_by.is_empty() {
        return Ok(ProtoBindingDeclarations {
            text: String::new(),
            installed: 0,
            refused,
        });
    }
    Ok(ProtoBindingDeclarations {
        text: text.text,
        installed,
        refused,
    })
}

/// Read the file `root_file` indexes and what it imports.
///
/// With [`read_set`], every reading of a `.proto` text that writing or
/// installing a declaration makes, which is what lets a test count them.
fn link<'f, 'a>(
    files: &'f [ProtoFile<'a>],
    root_file: usize,
) -> Result<Linker<'f, 'a>, ProtoDiagnostic> {
    #[cfg(test)]
    readings::count();
    Linker::read(files, root_file)
}

/// Read every file of `files`, for the declared rules that name a message of
/// them.
pub(crate) fn read_set(files: &[ProtoFile<'_>]) -> Result<SchemaSet, ProtoDiagnostic> {
    #[cfg(test)]
    readings::count();
    SchemaSet::read(files)
}

/// Refuse a key pattern no declaration line can hold. What else is wrong with
/// one is the installer's to say.
fn check_key_pattern(key_pattern: &str) -> Result<(), ProtoDiagnostic> {
    if key_pattern.is_empty() {
        return Err(ProtoDiagnostic::argument("the key pattern is empty"));
    }
    if key_pattern.contains(['\n', '\r']) {
        return Err(ProtoDiagnostic::argument(
            "the key pattern holds a line break, which would end its declaration",
        ));
    }
    Ok(())
}

/// The message `root_message`, if it and everything it reaches can be declared.
fn declarable_root(
    linker: &Linker<'_, '_>,
    root_message: &str,
    root_file: usize,
) -> Result<usize, ProtoDiagnostic> {
    let root = linker.root_message(root_message, root_file)?;
    linker.refuse_what_the_root_reaches(root)?;
    Ok(root)
}

/// The schema file lines of a text: one per file the root file reaches, which
/// are exactly the ones read. A file nothing imports is left out, as it is never
/// read here either.
struct SchemaFiles {
    text: String,
    lines: usize,
}

impl SchemaFiles {
    fn write(linker: &Linker<'_, '_>, files: &[ProtoFile<'_>]) -> Result<Self, ProtoDiagnostic> {
        let mut out = Emitter {
            key: String::new(),
            text: String::new(),
            lines: 0,
        };
        for (at, file) in files.iter().enumerate() {
            if linker.has_read(at) {
                out.schema_file(file, text_of(file.name, file.text)?)?;
            }
        }
        Ok(Self {
            text: out.text,
            lines: out.lines,
        })
    }

    /// The rule and the names of one key pattern. The line budget is the key
    /// pattern's own and counts the file lines it needs, so a pair is refused
    /// for its size exactly when it would be refused alone.
    fn rule_and_names(
        &self,
        linker: &Linker<'_, '_>,
        root: usize,
        key_pattern: &str,
    ) -> Result<String, ProtoDiagnostic> {
        let mut out = Emitter {
            key: escape_field(key_pattern),
            text: String::new(),
            lines: self.lines,
        };
        out.rule(&linker.msgs[root].full_name)?;
        linker.expand_names(root, &mut out)?;
        Ok(out.text)
    }

    /// The map the lines are checked against before they are returned, holding
    /// the files already.
    ///
    /// It takes the types `linker` linked and does not read the files again:
    /// they are the same files, and a message every rule names is among them.
    fn installer(&self, linker: Linker<'_, '_>) -> Result<Installer, ProtoDiagnostic> {
        let mut map = FormatMap::new();
        map.declare_all(&self.text).map_err(|bad| {
            ProtoDiagnostic::argument(format!("a file name cannot be declared: {}", bad.error))
        })?;
        map.adopt_schema_set(SchemaSet::from_linked(linker));
        Ok(Installer { map })
    }
}

/// The installer the text is meant for, so the result and the door that takes
/// it can never disagree about what a valid declaration is.
struct Installer {
    map: FormatMap<'static>,
}

impl Installer {
    /// Install the rule and the names of one key pattern. Only the pattern is
    /// free text, so a refusal here is the pattern's.
    fn install(&mut self, lines: &str) -> Result<usize, ProtoDiagnostic> {
        self.map.declare_all(lines).map_err(|bad| {
            ProtoDiagnostic::argument(format!("the key pattern cannot be declared: {}", bad.error))
        })
    }
}

/// The text being written, with the line budget.
struct Emitter {
    /// The key pattern, quoted for the declaration dialect.
    key: String,
    text: String,
    lines: usize,
}

impl Emitter {
    fn reserve(&mut self) -> Result<(), ProtoDiagnostic> {
        if self.lines >= MAX_DECLARATIONS {
            return Err(ProtoDiagnostic::argument(format!(
                "the schema expands to more than {MAX_DECLARATIONS} declarations: a message \
                 reached by many paths is written out once per path"
            )));
        }
        self.lines += 1;
        Ok(())
    }

    /// One schema file: `#@<file>="<text>"`, the text as one JSON string so a
    /// file of many lines is one declaration line ([`crate::payload_typed`]).
    fn schema_file(&mut self, file: &ProtoFile<'_>, text: &str) -> Result<(), ProtoDiagnostic> {
        if file.name.contains(['\n', '\r']) {
            return Err(ProtoDiagnostic::argument(format!(
                "the file name `{}` holds a line break, which would end its declaration",
                file.name.escape_debug()
            )));
        }
        if is_definition_file(file.name) {
            return Err(ProtoDiagnostic::argument(format!(
                "the file name `{}` is one a declaration text reads as a ROS 2 interface \
                 definition and not as a `.proto` file",
                file.name.escape_debug()
            )));
        }
        self.reserve()?;
        self.text.push_str("#@");
        self.text.push_str(&escape_field(file.name));
        self.text.push('=');
        wz_session_core::json::escape_into(text, &mut self.text);
        self.text.push('\n');
        Ok(())
    }

    /// The rule, naming the root message as the body schema, so the payload is
    /// read by its types with the files above.
    fn rule(&mut self, root_message: &str) -> Result<(), ProtoDiagnostic> {
        self.reserve()?;
        self.text.push_str(&self.key);
        self.text.push_str("=protobuf@");
        self.text.push_str(root_message);
        self.text.push('\n');
        Ok(())
    }
}

impl NameSink for Emitter {
    fn name(&mut self, path: &str, name: &str) -> Result<(), ProtoDiagnostic> {
        self.reserve()?;
        self.text.push_str(&self.key);
        self.text.push(':');
        self.text.push_str(path);
        self.text.push('=');
        self.text.push_str(name);
        self.text.push('\n');
        Ok(())
    }
}

/// How many times this thread read a set of `.proto` files.
#[cfg(test)]
pub(crate) mod readings {
    use core::cell::Cell;

    std::thread_local! {
        static TAKEN: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn count() {
        TAKEN.with(|taken| taken.set(taken.get() + 1));
    }

    /// The readings `run` makes, and what it returns.
    pub(crate) fn during<T>(run: impl FnOnce() -> T) -> (usize, T) {
        let before = TAKEN.with(Cell::get);
        let out = run();
        (TAKEN.with(Cell::get) - before, out)
    }
}
