// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `FileDescriptorSet` `protoc` compiles a schema into (`protoc -o`), read
//! into the type tables the typed reader and the writer read: a schema compiled
//! when the program is built, handed over as bytes, with no `.proto` text read
//! when it runs.
//!
//! ## How it is read
//!
//! A descriptor set is itself a protobuf message (`google/protobuf/descriptor.proto`).
//! `check` walks all of it once, as the typed reader of a payload would
//! under the part of `descriptor.proto` this module reads (`held`), and refuses what that
//! reader refuses, at the same byte and in the same words (`proto_wire`). Every step after it
//! takes what it needs from the bytes themselves and keeps no copy of them: where a field may
//! be given once, its last occurrence is the one that counts. What this module does not read
//! (JSON names, source info, default values, reserved and extension ranges, extensions and
//! services) is passed over: it changes nothing a payload is read or written by.
//!
//! ## What it gives
//!
//! The tables the `.proto` text reader links from the text the set was compiled
//! from (the tests hold the two to each other): every message and enum of every
//! file, at the indices the text reader gives them; a `map` field as a map, not as
//! the entry message `protoc` writes for it; a proto3 `optional` field as a field
//! with presence, not as the member of the oneof `protoc` makes for it. Of the
//! options, those the readers act on are carried, named as a `.proto` file writes
//! them: `packed` and `deprecated` of a field, `deprecated` of a message, and
//! nanopb's options at the three levels it sets them (`(nanopb).int_size` and the
//! rest), which `protoc` keeps as field 1010 of each options message. Every other
//! option is left out, and so is every comment.
//!
//! ## What is refused
//!
//! Bytes that are not a `FileDescriptorSet` (at their
//! byte); two files of one name; a file that imports one the set does not carry
//! (compiled without `--include_imports`); editions and weak imports, which the
//! text reader refuses too; a field number outside `1..=2^29 - 1`, in the range the
//! protobuf library reserves, or used twice in one message; a type the set does not
//! define, or of the other kind; a field type or label `descriptor.proto` does not
//! have; a map entry used as anything but a repeated field, or whose key or value is
//! not one a map may have; two types of one full name. Each refusal names the file
//! it is in.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::bounded::{heap_rows, insert_heap_row, push_heap_row};
use wz_session_core::text_out::{try_text_of, Piece};
use wz_session_core::try_sentence;

use crate::proto_types::{
    join, kept, EnumInfo, FieldKind, FieldOption, Fld, Label, MapValueKind, Msg, OptionValue, Pos,
    ProtoDiagnostic, Refused, ScalarKind, Syntax, Told, MAX_FIELD_NUMBER,
};
use crate::proto_wire::{self, Raw, WireError};

/// The field number nanopb's options extend each options message with.
const NANOPB_EXTENSION: u64 = 1010;

// `FieldDescriptorProto.Label`.
const LABEL_OPTIONAL: i64 = 1;
const LABEL_REQUIRED: i64 = 2;
const LABEL_REPEATED: i64 = 3;

// The `FieldDescriptorProto.Type` values that are not a scalar.
const TYPE_GROUP: i64 = 10;
const TYPE_MESSAGE: i64 = 11;
const TYPE_ENUM: i64 = 14;

/// The tables a descriptor set is read into.
pub struct Tables {
    /// Every message, at the index a field names it by.
    pub messages: Vec<Msg>,
    /// Every enum, at the index a field names it by.
    pub enums: Vec<EnumInfo>,
    /// Each file's own options, at the index a message names its file by.
    pub file_options: Vec<Vec<FieldOption>>,
}

/// Read a `FileDescriptorSet`, the bytes `protoc --include_imports -o` writes,
/// into the tables the `.proto` text reader would link from the same files.
///
/// # Errors
///
/// The first problem found (see the module documentation), naming the file it
/// is in when it is in one, or a heap with no room for the tables
/// ([`ProtoDiagnostic::is_no_room`]).
// Out of line: it runs once per schema, in the crate that is built for size, and a caller that
// is built for speed would take the whole reader in.
#[inline(never)]
pub fn read(bytes: &[u8]) -> Result<Tables, ProtoDiagnostic> {
    tables(bytes).map_err(ProtoDiagnostic::from)
}

/// The refusal of bytes that are no descriptor set, or the heap's where it had no room to tell it.
#[cold]
#[inline(never)]
fn no_set(why: WireError) -> Refused {
    match why.is_untold() {
        true => Refused::NO_ROOM,
        false => {
            let told = try_sentence!["the bytes are not a FileDescriptorSet: ", why];
            Refused::new(None, None, told)
        }
    }
}

fn tables(set: &[u8]) -> Result<Tables, Refused> {
    check(Proto::Set, set, 0, 0).map_err(no_set)?;
    let mut reader = Reader::default();
    for file in runs(set, 1) {
        reader.file(file)?;
    }
    reader.check_imports()?;
    reader.register()?;
    reader.link()
}

// ---- the bytes --------------------------------------------------------------

/// A message of `descriptor.proto`, or nanopb's of its options.
#[derive(Clone, Copy)]
enum Proto {
    Set,
    File,
    Message,
    Field,
    Oneof,
    Enum,
    EnumValue,
    FileOptions,
    MessageOptions,
    FieldOptions,
    Nanopb,
}

impl Proto {
    /// Its name in `google.protobuf`, which a refusal inside a field of it names the field by.
    const fn name(self) -> &'static str {
        match self {
            Self::Set => "FileDescriptorSet",
            Self::File => "FileDescriptorProto",
            Self::Message => "DescriptorProto",
            Self::Field => "FieldDescriptorProto",
            Self::Oneof => "OneofDescriptorProto",
            Self::Enum => "EnumDescriptorProto",
            Self::EnumValue => "EnumValueDescriptorProto",
            Self::FileOptions => "FileOptions",
            Self::MessageOptions => "MessageOptions",
            Self::FieldOptions => "FieldOptions",
            Self::Nanopb => "NanoPBOptions",
        }
    }
}

/// What the run of bytes a field holds must be.
#[derive(Clone, Copy)]
enum Held {
    Text,
    /// Varints one after another: a repeated integer field written packed.
    Varints,
    Message(Proto),
}

/// The fields of `proto` whose runs of bytes this module reads, by number. Every number is
/// `descriptor.proto`'s. An integer or a boolean is not here: whatever varint one holds is one.
const fn held(proto: Proto, number: u64) -> Option<(&'static str, Held)> {
    Some(match (proto, number) {
        (Proto::Set, 1) => ("file", Held::Message(Proto::File)),
        (
            Proto::File
            | Proto::Message
            | Proto::Field
            | Proto::Oneof
            | Proto::Enum
            | Proto::EnumValue,
            1,
        ) => ("name", Held::Text),
        (Proto::File, 2) => ("package", Held::Text),
        (Proto::File, 3) => ("dependency", Held::Text),
        (Proto::File, 4) => ("message_type", Held::Message(Proto::Message)),
        (Proto::File, 5) | (Proto::Message, 4) => ("enum_type", Held::Message(Proto::Enum)),
        (Proto::File, 8) => ("options", Held::Message(Proto::FileOptions)),
        (Proto::File, 11) => ("weak_dependency", Held::Varints),
        (Proto::File, 12) => ("syntax", Held::Text),
        (Proto::Message, 2) => ("field", Held::Message(Proto::Field)),
        (Proto::Message, 3) => ("nested_type", Held::Message(Proto::Message)),
        (Proto::Message, 7) => ("options", Held::Message(Proto::MessageOptions)),
        (Proto::Message, 8) => ("oneof_decl", Held::Message(Proto::Oneof)),
        (Proto::Field, 6) => ("type_name", Held::Text),
        (Proto::Field, 8) => ("options", Held::Message(Proto::FieldOptions)),
        (Proto::Enum, 2) => ("value", Held::Message(Proto::EnumValue)),
        (Proto::FileOptions | Proto::MessageOptions | Proto::FieldOptions, NANOPB_EXTENSION) => {
            ("nanopb", Held::Message(Proto::Nanopb))
        }
        _ => return None,
    })
}

/// Walk one `proto` in `bytes`, which start at `base` in the set, and everything in it.
fn check(proto: Proto, bytes: &[u8], base: usize, depth: usize) -> Result<(), WireError> {
    let mut at = 0;
    while at < bytes.len() {
        let (number, wire) = proto_wire::tag(bytes, &mut at, base)?;
        let Raw::Len(start, run) = proto_wire::value(bytes, &mut at, wire, base)? else {
            continue;
        };
        let Some((name, held)) = held(proto, number) else {
            continue;
        };
        let from = base + start;
        let found = match held {
            Held::Text => proto_wire::text(run, from).map(|_| ()),
            Held::Varints => check_varints(run, from),
            Held::Message(inner) => {
                proto_wire::deeper(depth, from).and_then(|depth| check(inner, run, from, depth))
            }
        };
        found
            .map_err(|e| e.inside(|| try_sentence!["google.protobuf.", proto.name(), ".", name]))?;
    }
    Ok(())
}

fn check_varints(run: &[u8], from: usize) -> Result<(), WireError> {
    let mut at = 0;
    while at < run.len() {
        proto_wire::varint(run, &mut at, from, "a packed varint")?;
    }
    Ok(())
}

/// The fields of one message `check` walked, in the order of the wire.
struct Fields<'d> {
    bytes: &'d [u8],
    at: usize,
}

impl<'d> Iterator for Fields<'d> {
    type Item = (u64, Raw<'d>);

    // One body for every walk of this module: it runs once per schema, and its steps are inline.
    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.bytes.len() {
            return None;
        }
        let (number, wire) = proto_wire::tag(self.bytes, &mut self.at, 0).ok()?;
        let raw = proto_wire::value(self.bytes, &mut self.at, wire, 0).ok()?;
        Some((number, raw))
    }
}

const fn fields(desc: &[u8]) -> Fields<'_> {
    Fields { bytes: desc, at: 0 }
}

/// Every run of bytes at one number of a message, in the order of the wire: the messages and the
/// texts of a field.
struct Runs<'d> {
    fields: Fields<'d>,
    number: u64,
}

impl<'d> Iterator for Runs<'d> {
    type Item = &'d [u8];

    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.fields.next()? {
                (number, Raw::Len(_, run)) if number == self.number => return Some(run),
                _ => {}
            }
        }
    }
}

const fn runs(desc: &[u8], number: u64) -> Runs<'_> {
    Runs {
        fields: fields(desc),
        number,
    }
}

/// The run of bytes at `number`, the last one when the wire holds several.
#[inline(never)]
fn run(desc: &[u8], number: u64) -> Option<&[u8]> {
    runs(desc, number).last()
}

/// A run `check` found to be text.
fn as_text(run: &[u8]) -> &str {
    core::str::from_utf8(run).unwrap_or_default()
}

/// The string at `number`, the last one when the wire holds several.
#[inline(never)]
fn text(desc: &[u8], number: u64) -> Option<&str> {
    run(desc, number).map(as_text)
}

/// The varint at `number`, the last one when the wire holds several.
#[inline(never)]
fn varint(desc: &[u8], number: u64) -> Option<u64> {
    let mut last = None;
    for (at, raw) in fields(desc) {
        if let (true, Raw::Varint(v)) = (at == number, raw) {
            last = Some(v);
        }
    }
    last
}

/// A varint read as an `int32`, as protobuf's own parsers read it.
fn as_int(v: u64) -> i64 {
    i64::from(v as u32 as i32)
}

/// The integer at `number`, the last one when the wire holds several.
fn int(desc: &[u8], number: u64) -> Option<i64> {
    varint(desc, number).map(as_int)
}

/// Whether the boolean at `number` is set to true.
fn is_set(desc: &[u8], number: u64) -> bool {
    varint(desc, number).is_some_and(|v| v != 0)
}

// ---- the options a reader acts on ------------------------------------------

/// What an option's value is written as.
#[derive(Clone, Copy)]
enum Written {
    Bool,
    Int,
    /// The name nanopb gives the number, and the number when it has none for it.
    Word(fn(i64) -> Option<&'static str>),
}

const fn int_size(n: i64) -> Option<&'static str> {
    Some(match n {
        0 => "IS_DEFAULT",
        8 => "IS_8",
        16 => "IS_16",
        32 => "IS_32",
        64 => "IS_64",
        _ => return None,
    })
}

const fn field_type(n: i64) -> Option<&'static str> {
    Some(match n {
        0 => "FT_DEFAULT",
        1 => "FT_CALLBACK",
        2 => "FT_STATIC",
        3 => "FT_IGNORE",
        4 => "FT_POINTER",
        5 => "FT_INLINE",
        _ => return None,
    })
}

/// nanopb's options, by their numbers in `NanoPBOptions`.
const fn nanopb_option(number: u64) -> Option<(&'static str, Written)> {
    Some(match number {
        1 => ("max_size", Written::Int),
        2 => ("max_count", Written::Int),
        3 => ("type", Written::Word(field_type)),
        6 => ("skip_message", Written::Bool),
        7 => ("int_size", Written::Word(int_size)),
        8 => ("no_unions", Written::Bool),
        14 => ("max_length", Written::Int),
        27 => ("type_override", Written::Int),
        31 => ("label_override", Written::Int),
        35 => ("discard_deprecated", Written::Bool),
        _ => return None,
    })
}

/// The plain options of a message and of a field, by their numbers in `MessageOptions` and
/// `FieldOptions`.
const fn message_option(number: u64) -> Option<&'static str> {
    match number {
        3 => Some("deprecated"),
        _ => None,
    }
}

const fn field_option(number: u64) -> Option<&'static str> {
    match number {
        2 => Some("packed"),
        3 => Some("deprecated"),
        _ => None,
    }
}

const fn no_option(_: u64) -> Option<&'static str> {
    None
}

/// The option `name` with the value `v`, valued as a `.proto` file writes it.
fn option(name: Told, v: u64, written: Written) -> Result<FieldOption, Refused> {
    let word = match written {
        Written::Bool => Some(if v != 0 { "true" } else { "false" }),
        Written::Int => None,
        Written::Word(word) => word(as_int(v)),
    };
    Ok(FieldOption {
        name: name?,
        value: match word {
            Some(word) => OptionValue::Ident(kept(word)?),
            None => OptionValue::Int(i128::from(as_int(v))),
        },
        value_pos: Pos::NOWHERE,
    })
}

/// The options a reader acts on of the options message at `number` of `desc`, in the order of the
/// wire: the plain ones `plain` names, and nanopb's under `extension`, named as a `.proto` file
/// writes them.
#[inline(never)]
fn options_of(
    desc: &[u8],
    number: u64,
    plain: fn(u64) -> Option<&'static str>,
    extension: &str,
) -> Result<Vec<FieldOption>, Refused> {
    let mut out = Vec::new();
    for (number, raw) in fields(run(desc, number).unwrap_or_default()) {
        match raw {
            Raw::Len(_, set) if number == NANOPB_EXTENSION => {
                for (number, raw) in fields(set) {
                    if let (Raw::Varint(v), Some((key, written))) = (raw, nanopb_option(number)) {
                        let name = try_sentence!["(", extension, ").", key];
                        push_heap_row(&mut out, option(name, v, written)?)?;
                    }
                }
            }
            Raw::Varint(v) => {
                if let Some(name) = plain(number) {
                    push_heap_row(&mut out, option(kept(name), v, Written::Bool)?)?;
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

// ---- the reader -------------------------------------------------------------

/// The refusal of a file of the set for the sentence its pieces are.
macro_rules! refusal {
    ($reader:expr, $file:expr, $($pieces:tt)+) => {
        ::wz_session_core::pieces_call!(Reader::refuse, ($reader, $file), [] [] $($pieces)+)
    };
}

/// One file of the set, as far as the tables need it.
struct FileIn<'d> {
    name: &'d str,
    package: &'d str,
    syntax: Syntax,
    desc: &'d [u8],
}

/// A message of the set, in the order the text reader registers messages.
struct MessageIn<'d> {
    full_name: String,
    file: usize,
    parent: Option<usize>,
    desc: &'d [u8],
}

/// What a full name stands for, at its index among its kind.
#[derive(Clone, Copy)]
enum Named {
    Message(usize),
    Enum(usize),
    /// The entry message `protoc` writes for a `map` field.
    Entry(usize),
}

#[derive(Default)]
struct Reader<'d> {
    files: Vec<FileIn<'d>>,
    messages: Vec<MessageIn<'d>>,
    entries: Vec<MessageIn<'d>>,
    enums: Vec<EnumInfo>,
    /// Everything declared, in the order of the full names.
    names: Vec<Named>,
}

impl<'d> Reader<'d> {
    /// The refusal of the file at `file`, a place the walk over the set took from the set.
    #[cold]
    #[inline(never)]
    fn refuse(&self, file: usize, text: &str, stated: &[Piece<'_>]) -> Refused {
        let name = self.files.get(file).map_or("", |f| f.name);
        Refused::new(Some(name), None, try_text_of(text, stated))
    }

    fn syntax_of(&self, file: usize) -> Syntax {
        self.files.get(file).map_or(Syntax::Proto2, |f| f.syntax)
    }

    fn holds_file(&self, name: &str) -> bool {
        self.files.iter().any(|f| f.name == name)
    }

    /// Take one `FileDescriptorProto`, refusing what this reader does not read.
    fn file(&mut self, desc: &'d [u8]) -> Result<(), Refused> {
        let Some(name) = text(desc, 1) else {
            let told = kept("a file of the descriptor set has no name");
            return Err(Refused::new(None, None, told));
        };
        let twice = self.holds_file(name);
        let file = self.files.len();
        // The file is in the table before it is judged, so a refusal names it as any other does.
        let taken = FileIn {
            name,
            package: text(desc, 2).unwrap_or_default(),
            syntax: Syntax::Proto2,
            desc,
        };
        push_heap_row(&mut self.files, taken)?;
        if twice {
            return Err(refusal!(
                self,
                file,
                "the descriptor set holds two files of this name: imports are resolved by name, so \
                 each name can stand for one file",
            ));
        }
        let syntax = match text(desc, 12) {
            None | Some("" | "proto2") => Syntax::Proto2,
            Some("proto3") => Syntax::Proto3,
            Some(other) if other != "editions" => {
                return Err(refusal!(
                    self,
                    file,
                    "the syntax \"",
                    other,
                    "\" is not proto2 or proto3"
                ));
            }
            Some(_) => return Err(self.no_editions(file)),
        };
        if varint(desc, 14).is_some() {
            return Err(self.no_editions(file));
        }
        if varint(desc, 11).is_some() || runs(desc, 11).any(|run| !run.is_empty()) {
            return Err(refusal!(
                self,
                file,
                "a weak import is not supported: a build may leave the file it names out, so the \
                 names it would declare cannot be relied on",
            ));
        }
        if let Some(f) = self.files.last_mut() {
            f.syntax = syntax;
        }
        Ok(())
    }

    fn no_editions(&self, file: usize) -> Refused {
        refusal!(self, file, "editions are not supported")
    }

    /// Every import names a file of the set.
    fn check_imports(&self) -> Result<(), Refused> {
        for (file, f) in self.files.iter().enumerate() {
            for import in runs(f.desc, 3).map(as_text) {
                if !self.holds_file(import) {
                    return Err(refusal!(
                        self,
                        file,
                        "it imports \"",
                        import,
                        "\", which the descriptor set does not hold: compile the schema \
                         with protoc --include_imports"
                    ));
                }
            }
        }
        Ok(())
    }

    fn full_name(&self, named: Named) -> &str {
        let name = match named {
            Named::Message(at) => self.messages.get(at).map(|m| &m.full_name),
            Named::Entry(at) => self.entries.get(at).map(|m| &m.full_name),
            Named::Enum(at) => self.enums.get(at).map(|e| &e.full_name),
        };
        name.map_or("", String::as_str)
    }

    /// Where `full` is among the names declared, or where it would be.
    #[inline(never)]
    fn place_of(&self, full: &str) -> Result<usize, usize> {
        self.names
            .binary_search_by(|named| self.full_name(*named).cmp(full))
    }

    /// Declare `named`, which the file at `file` holds.
    #[inline(never)]
    fn declare(&mut self, file: usize, named: Named) -> Result<(), Refused> {
        let full = self.full_name(named);
        match self.place_of(full) {
            Err(place) => {
                insert_heap_row(&mut self.names, place, named)?;
                Ok(())
            }
            Ok(_) => Err(refusal!(
                self,
                file,
                "\"",
                full,
                "\" is defined twice in the descriptor set"
            )),
        }
    }

    /// Register every message and enum, in the order the text reader does: the
    /// files in the order of the set; in a file its messages, then its enums; in a
    /// message itself, its nested messages, then its enums.
    fn register(&mut self) -> Result<(), Refused> {
        for file in 0..self.files.len() {
            let Some(f) = self.files.get(file) else {
                break;
            };
            let (package, desc) = (f.package, f.desc);
            for message in runs(desc, 4) {
                self.register_message(file, package, None, message)?;
            }
            for inner in runs(desc, 5) {
                self.register_enum(file, package, inner)?;
            }
        }
        Ok(())
    }

    fn register_message(
        &mut self,
        file: usize,
        scope: &str,
        parent: Option<usize>,
        desc: &'d [u8],
    ) -> Result<(), Refused> {
        let Some(name) = text(desc, 1) else {
            return Err(refusal!(
                self,
                file,
                "a message in \"",
                scope,
                "\" has no name"
            ));
        };
        let full = join(scope, name)?;
        let message = MessageIn {
            full_name: kept(&full)?,
            file,
            parent,
            desc,
        };
        if run(desc, 7).is_some_and(|options| is_set(options, 7)) {
            push_heap_row(&mut self.entries, message)?;
            return self.declare(file, Named::Entry(self.entries.len() - 1));
        }
        let at = self.messages.len();
        push_heap_row(&mut self.messages, message)?;
        self.declare(file, Named::Message(at))?;
        for nested in runs(desc, 3) {
            self.register_message(file, &full, Some(at), nested)?;
        }
        for inner in runs(desc, 4) {
            self.register_enum(file, &full, inner)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn register_enum(&mut self, file: usize, scope: &str, desc: &[u8]) -> Result<(), Refused> {
        let Some(name) = text(desc, 1) else {
            return Err(refusal!(
                self,
                file,
                "an enum in \"",
                scope,
                "\" has no name"
            ));
        };
        let full_name = join(scope, name)?;
        let mut values = Vec::new();
        for value in runs(desc, 2) {
            let (Some(name), Some(number)) = (text(value, 1), int(value, 2)) else {
                return Err(refusal!(
                    self,
                    file,
                    "a value of the enum \"",
                    full_name,
                    "\" has no name or no number"
                ));
            };
            push_heap_row(&mut values, (kept(name)?, i128::from(number)))?;
        }
        let made = EnumInfo {
            full_name,
            syntax: self.syntax_of(file),
            values,
        };
        push_heap_row(&mut self.enums, made)?;
        self.declare(file, Named::Enum(self.enums.len() - 1))
    }

    /// What the `type_name` of the field `desc`, whose full name is `field`, stands for.
    #[inline(never)]
    fn type_of(&self, file: usize, field: &str, desc: &[u8]) -> Result<Named, Refused> {
        let Some(written) = text(desc, 6) else {
            return Err(refusal!(
                self,
                file,
                "the field \"",
                field,
                "\" names no type"
            ));
        };
        let Some(full) = written.strip_prefix('.') else {
            return Err(refusal!(
                self,
                file,
                "the type name \"",
                written,
                "\" is not a full name (protoc writes a leading dot)"
            ));
        };
        let found = self.place_of(full).ok().and_then(|at| self.names.get(at));
        found.copied().ok_or_else(|| {
            refusal!(
                self,
                file,
                "\"",
                written,
                "\" is not defined in the descriptor set"
            )
        })
    }

    /// The kind of a field whose type is `ty`: a scalar, an enum or a message;
    /// a map is the caller's, which knows the label.
    #[inline(never)]
    fn kind(&self, file: usize, field: &str, ty: i64, desc: &[u8]) -> Result<FieldKind, Refused> {
        if let Some(scalar) = scalar(ty) {
            return Ok(FieldKind::Scalar(scalar));
        }
        let wrong = match ty {
            TYPE_GROUP => return Ok(FieldKind::Group),
            TYPE_MESSAGE => match self.type_of(file, field, desc)? {
                Named::Message(target) => return Ok(FieldKind::Message(target)),
                Named::Entry(_) => "holds a map entry and is not repeated",
                Named::Enum(_) => "is of message type and names an enum",
            },
            TYPE_ENUM => match self.type_of(file, field, desc)? {
                Named::Enum(target) => return Ok(FieldKind::Enum(target)),
                Named::Message(_) | Named::Entry(_) => "is of enum type and names a message",
            },
            _ => {
                return Err(refusal!(
                    self,
                    file,
                    "the field \"",
                    field,
                    "\" has the unknown type ",
                    ty
                ))
            }
        };
        Err(refusal!(self, file, "the field \"", field, "\" ", wrong))
    }

    /// The map a repeated field of the entry message `entry` is.
    #[inline(never)]
    fn map(&self, file: usize, field: &str, entry: &[u8]) -> Result<FieldKind, Refused> {
        let member = |number: i64| runs(entry, 2).find(|f| int(f, 3) == Some(number));
        let wrong = match (member(1), member(2)) {
            (Some(key), Some(value)) => match int(key, 5).and_then(scalar) {
                Some(key) if key.may_key_a_map() => match int(value, 5) {
                    Some(ty) => {
                        let value = match self.kind(file, field, ty, value)? {
                            FieldKind::Scalar(kind) => Some(MapValueKind::Scalar(kind)),
                            FieldKind::Enum(target) => Some(MapValueKind::Enum(target)),
                            FieldKind::Message(target) => Some(MapValueKind::Message(target)),
                            FieldKind::Group | FieldKind::Map { .. } => None,
                        };
                        if let Some(value) = value {
                            return Ok(FieldKind::Map { key, value });
                        }
                        "has a value that is not a scalar, an enum or a message"
                    }
                    None => "has a value with no type",
                },
                _ => "has a key that is not an integral type, bool or string",
            },
            _ => "has an entry without a key or a value",
        };
        Err(refusal!(
            self,
            file,
            "the map field \"",
            field,
            "\" ",
            wrong
        ))
    }

    /// Link every message's fields and give up the tables.
    fn link(self) -> Result<Tables, Refused> {
        let mut messages = heap_rows(self.messages.len())?;
        for m in &self.messages {
            push_heap_row(&mut messages, self.link_message(m)?)?;
        }
        let mut file_options = heap_rows(self.files.len())?;
        for f in &self.files {
            let options = options_of(f.desc, 8, no_option, "nanopb_fileopt")?;
            push_heap_row(&mut file_options, options)?;
        }
        Ok(Tables {
            messages,
            enums: self.enums,
            file_options,
        })
    }

    fn link_message(&self, m: &MessageIn<'d>) -> Result<Msg, Refused> {
        let (places, oneofs) = oneofs(m.desc)?;
        let mut numbers = Vec::new();
        let mut fields = Vec::new();
        for desc in runs(m.desc, 2) {
            let field = self.link_field(m, desc, &mut numbers, &places)?;
            push_heap_row(&mut fields, field)?;
        }
        Ok(Msg::new(
            kept(&m.full_name)?,
            m.file,
            m.parent,
            self.syntax_of(m.file),
            fields,
            oneofs,
            options_of(m.desc, 7, message_option, "nanopb_msgopt")?,
        ))
    }

    /// The field `desc` of `m`, whose fields read before it have the `numbers`, kept sorted, and
    /// whose oneofs are at `places` among those the text declares.
    #[inline(never)]
    fn link_field(
        &self,
        m: &MessageIn<'d>,
        desc: &[u8],
        numbers: &mut Vec<u64>,
        places: &[Option<usize>],
    ) -> Result<Fld, Refused> {
        let file = m.file;
        let Some(name) = text(desc, 1) else {
            return Err(refusal!(
                self,
                file,
                "a field of \"",
                m.full_name,
                "\" has no name"
            ));
        };
        let full = join(&m.full_name, name)?;
        let refuse = |what: &str| refusal!(self, file, "the field \"", full, "\" ", what);
        let number = match int(desc, 3).and_then(|n| u64::try_from(n).ok()) {
            Some(n @ 1..=MAX_FIELD_NUMBER) => n,
            _ => {
                return Err(refusal!(
                    self,
                    file,
                    "the field \"",
                    full,
                    "\" has no number from 1 to ",
                    MAX_FIELD_NUMBER
                ))
            }
        };
        if (19_000..=19_999).contains(&number) {
            return Err(refuse(
                "has a number in 19000 through 19999, which the protocol buffer library reserves",
            ));
        }
        match numbers.binary_search(&number) {
            Err(place) => insert_heap_row(numbers, place, number)?,
            Ok(_) => {
                return Err(refusal!(
                    self,
                    file,
                    "the field \"",
                    full,
                    "\" has the number ",
                    number,
                    ", which another field of the message has"
                ))
            }
        }
        let Some(ty) = int(desc, 5) else {
            return Err(refuse("has no type"));
        };
        let oneof = match int(desc, 9) {
            None => None,
            Some(o) => match usize::try_from(o).ok().and_then(|o| places.get(o)) {
                Some(place) => *place,
                None => {
                    return Err(refusal!(
                        self,
                        file,
                        "the field \"",
                        full,
                        "\" names the oneof ",
                        o,
                        ", which the message has not"
                    ))
                }
            },
        };
        let written = int(desc, 4);
        let entry = match (ty, written) {
            (TYPE_MESSAGE, Some(LABEL_REPEATED)) => match self.type_of(file, &full, desc)? {
                Named::Entry(at) => self.entries.get(at),
                Named::Message(_) | Named::Enum(_) => None,
            },
            _ => None,
        };
        let (kind, label) = match entry {
            Some(entry) => (self.map(file, &full, entry.desc)?, Label::Implicit),
            None => {
                let kind = self.kind(file, &full, ty, desc)?;
                let label = match written {
                    Some(LABEL_REPEATED) => Label::Repeated,
                    Some(LABEL_REQUIRED) => Label::Required,
                    Some(LABEL_OPTIONAL) => {
                        let member = oneof.is_some() || self.syntax_of(file) == Syntax::Proto3;
                        if member && !is_set(desc, 17) {
                            Label::Implicit
                        } else {
                            Label::Optional
                        }
                    }
                    Some(other) => {
                        return Err(refusal!(
                            self,
                            file,
                            "the field \"",
                            full,
                            "\" has the unknown label ",
                            other
                        ))
                    }
                    None => return Err(refuse("has no label")),
                };
                (kind, label)
            }
        };
        Ok(Fld::new(
            kept(name)?,
            number,
            kind,
            label,
            oneof,
            options_of(desc, 8, field_option, "nanopb")?,
        ))
    }
}

/// The oneofs of the message `desc`: where each one the set declares is among those the text
/// declares, and the names of those.
///
/// The oneof `protoc` makes for each proto3 `optional` field is not one the text declares, and is
/// nowhere: the text reader gives such a field presence and no oneof.
fn oneofs(desc: &[u8]) -> Result<(Vec<Option<usize>>, Vec<String>), Refused> {
    let mut places: Vec<Option<usize>> = Vec::new();
    for _ in runs(desc, 8) {
        push_heap_row(&mut places, Some(0))?;
    }
    for field in runs(desc, 2).filter(|f| is_set(f, 17)) {
        let made = int(field, 9).and_then(|o| usize::try_from(o).ok());
        if let Some(place) = made.and_then(|o| places.get_mut(o)) {
            *place = None;
        }
    }
    let mut names = Vec::new();
    for (place, oneof) in places.iter_mut().zip(runs(desc, 8)) {
        if let Some(at) = place {
            *at = names.len();
            push_heap_row(&mut names, kept(text(oneof, 1).unwrap_or_default())?)?;
        }
    }
    Ok((places, names))
}

/// The scalar a `FieldDescriptorProto.Type` value is, if it is one.
const fn scalar(ty: i64) -> Option<ScalarKind> {
    Some(match ty {
        1 => ScalarKind::Double,
        2 => ScalarKind::Float,
        3 => ScalarKind::Int64,
        4 => ScalarKind::Uint64,
        5 => ScalarKind::Int32,
        6 => ScalarKind::Fixed64,
        7 => ScalarKind::Fixed32,
        8 => ScalarKind::Bool,
        9 => ScalarKind::String,
        12 => ScalarKind::Bytes,
        13 => ScalarKind::Uint32,
        15 => ScalarKind::Sfixed32,
        16 => ScalarKind::Sfixed64,
        17 => ScalarKind::Sint32,
        18 => ScalarKind::Sint64,
        _ => return None,
    })
}
