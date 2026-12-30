// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Protobuf wire bytes READ by the types a `.proto` schema gives them: the
//! reading half of the capture crate's writer (`proto_encode`).
//!
//! ## What this is for
//!
//! The wire format carries a field's number and one of four wire types, and
//! nothing else. The schema-less walk (the capture crate's `Protobuf` format)
//! reads what that much allows: a `sint32` of `-3` shows as `varint 5`, a
//! `double` as eight bytes of hex, a packed run of integers as a blob, and a
//! string and a nested message are told apart by guessing. A reader that HOLDS
//! the schema has no reason to guess, and a consumer that holds it and reads
//! the bytes itself is a second reader of the wire format beside this
//! library's one writer -- the two disagree exactly where the format is
//! unusual. This is the one typed reader, and it reads with the same schema
//! reader (`proto_schema`), from the same list of files, under the
//! same rules as the writer.
//!
//! ## What comes out
//!
//! A listing of the fields in the order they are on the wire, ONE ENTRY PER
//! OCCURRENCE ([`DecodedField`]): the field number, the name and the type as the
//! schema writes them, the span of bytes, and the value as the type reads it.
//!
//! * A message field holds the listing of its own fields. A `map` field is, on
//!   the wire, a repeated field of entry messages whose key is field 1 and whose
//!   value is field 2 (`google/protobuf/descriptor.proto`, the comment on
//!   `MessageOptions.map_entry`), and it is listed as exactly that: one entry
//!   per map entry, holding a `key` and a `value`, which are the names `protoc`
//!   gives them and the paths `proto_schema` declares (`5.1`, `5.2`).
//! * A packed run is one entry PER ELEMENT, each with the span of its own bytes
//!   inside the run, so a repeated field reads the same packed or not. Both
//!   forms are accepted for every repeated numeric, `bool` and enum field,
//!   whatever the schema says about packing, as every protobuf parser must.
//! * A field written twice is two entries. A parser keeps the last one (and
//!   merges a message), and so does a member of a oneof another member
//!   follows; this listing does not resolve them, because what the sender
//!   wrote is what a reader of a capture is asking about.
//! * A field the schema does not know -- a number no field has, or a known
//!   number under a wire type its type is never written with, which is what a
//!   protobuf parser treats as unknown too -- is an entry with no name and no
//!   type, holding the raw value of its wire type ([`Value::Unknown`]).
//! * An enum value is its number and the name the enum gives it, or no name
//!   when the enum has none for that number. A proto2 parser files such a value
//!   with the unknown fields; here it stays on the field it arrived in, so a
//!   reader sees which field it was.
//!
//! ## What is refused
//!
//! A wire that is not a message, with the byte offset and, when it happened
//! inside a field the schema knows, that field's full name ([`WireError`]): the
//! bytes end inside a tag, a value or a length; a varint longer than ten bytes,
//! or whose tenth byte carries more than the one bit 64 bits leave for it;
//! field number zero, or one above `2^29 - 1`; the wire types `3` and `4` (the
//! deprecated group markers, which the writer never writes and this reader does
//! not walk) and `6` and `7`, which are none; a packed run that does not end on
//! an element; a `string` that is not UTF-8 (a proto3 parser refuses it, and a
//! proto2 one keeps bytes that a JSON string could not carry); and messages
//! nested deeper than [`MAX_DECODE_DEPTH`]. The first problem is the only one
//! reported, and nothing decoded before it is returned with it: a partial
//! listing reads as the whole message.
//!
//! The schema is refused as the writer refuses it, with the same
//! diagnostic: the reader is the same, and so is the order (an argument, the
//! files, the root message).
//!
//! ## Bounds
//!
//! The work is linear in the bytes. The recursion is one level per message
//! inside a message and stops at [`MAX_DECODE_DEPTH`], because the bytes are
//! the sender's and a run of nested length prefixes would otherwise choose how
//! deep this library's stack goes.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use wz_session_core::bounded::CapacityFull;
use wz_session_core::text_out::{show, PieceOut, Pieces};
use wz_session_core::{sentence, try_sentence};

use wz_app_schema::proto_descriptor;
use wz_app_schema::proto_types::message_called;
pub use wz_app_schema::proto_types::NoMessage;
use wz_app_schema::proto_wire::{self, Raw, WIRE_I32, WIRE_I64, WIRE_LEN, WIRE_VARINT};
pub use wz_app_schema::proto_wire::{WireError, MAX_DECODE_DEPTH};

#[cfg(feature = "proto-text")]
use crate::proto_schema::{Linker, ProtoFile};
use crate::proto_types::{
    EnumInfo, FieldKind, FieldOption, FileOptions, Label, LinkedTypes, MapValueKind, Msg,
    ProtoDiagnostic, ScalarKind,
};

/// One field as it occurs on the wire.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedField {
    /// The field number.
    pub number: u64,
    /// The field's name as the schema writes it, or `None` for a field the
    /// schema does not know. A map entry's two fields are `key` and `value`.
    pub name: Option<String>,
    /// The field's type as the schema writes it: a scalar keyword (`sint32`), a
    /// message's or an enum's full name, or `map<K, V>` for an entry of a map
    /// field. `None` for a field the schema does not know.
    pub ty: Option<String>,
    /// The first byte of the field: its tag, or for an element of a packed run
    /// the element's first byte. Offsets count from the start of the bytes the
    /// reader was handed.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// The value: of a `string`, a `bytes` or an unknown length-delimited
    /// value longer than the limit the reader was given, its first bytes.
    pub value: Value,
    /// How many bytes such a value has on the wire, from a reader given a limit
    /// ([`SchemaSet::decode_within`]): more than `value` holds is a value that
    /// was cut. `None` without a limit and for every other value.
    pub whole_bytes: Option<usize>,
}

/// What a field holds, as its type reads it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `int32`, `int64`, `sint32`, `sint64`, `sfixed32` and `sfixed64`.
    Signed(i64),
    /// `uint32`, `uint64`, `fixed32` and `fixed64`.
    Unsigned(u64),
    /// `float`.
    Float(f32),
    /// `double`.
    Double(f64),
    /// `bool`.
    Bool(bool),
    /// `string`.
    Text(String),
    /// `bytes`.
    Bytes(Vec<u8>),
    /// An enum value: its number, and the name the enum gives that number.
    Enum {
        /// The value on the wire, read as an `int32`.
        number: i32,
        /// The enum's name for it, if it has one.
        name: Option<String>,
    },
    /// A message, a map entry included: its fields, on [`DecodedField`]'s rules.
    Message(Vec<DecodedField>),
    /// A field the schema does not know, as its wire type carries it.
    Unknown(Unknown),
}

/// The raw value of a field the schema does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// Wire type 0.
    Varint(u64),
    /// Wire type 1, read little-endian.
    Fixed64(u64),
    /// Wire type 2: the bytes the length covers.
    Len(Vec<u8>),
    /// Wire type 5, read little-endian.
    Fixed32(u32),
}

impl Unknown {
    /// The wire type's name, in the words the schema-less walk uses.
    pub fn wire_type(&self) -> &'static str {
        match self {
            Self::Varint(_) => "varint",
            Self::Fixed64(_) => "i64",
            Self::Len(_) => "len",
            Self::Fixed32(_) => "i32",
        }
    }

    /// Every word [`Self::wire_type`] can give, one per variant: the vocabulary
    /// a document declares for the key it writes the word under.
    pub fn wire_type_names() -> Vec<&'static str> {
        [
            Self::Varint(0),
            Self::Fixed64(0),
            Self::Len(Vec::new()),
            Self::Fixed32(0),
        ]
        .iter()
        .map(Self::wire_type)
        .collect()
    }
}

/// Why a decoding could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The schema, or an argument about it, was refused: the diagnostic
    /// the writer gives for the same schema.
    Schema(ProtoDiagnostic),
    /// The schema is sound and the bytes are not a message of it.
    Wire(WireError),
}

wz_session_core::nested_pieces!(DecodeError);

impl Pieces for DecodeError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Schema(d) => d.put_to(out),
            Self::Wire(w) => w.put_to(out),
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// A schema read and its root message found: what reading any number of
/// messages of one type needs, built once.
#[cfg(feature = "proto-text")]
pub struct LinkedSchema<'f, 'a> {
    linker: Linker<'f, 'a>,
    root: usize,
}

#[cfg(feature = "proto-text")]
impl<'f, 'a> LinkedSchema<'f, 'a> {
    /// Read `files` and find `root_message` in them, by full name including the
    /// package, looked up from the file `root_file` indexes.
    ///
    /// # Errors
    ///
    /// The diagnostic the writer's `encode_message` gives for the same
    /// schema and name.
    pub fn link(
        files: &'f [ProtoFile<'a>],
        root_file: usize,
        root_message: &str,
    ) -> Result<Self, ProtoDiagnostic> {
        let linker = Linker::read(files, root_file)?;
        let root = linker.root_message(root_message, root_file)?;
        Ok(Self { linker, root })
    }

    /// The full name of the root message.
    pub fn message(&self) -> &str {
        &self.linker.msgs[self.root].full_name
    }

    /// Read `bytes` as one root message.
    ///
    /// # Errors
    ///
    /// A [`WireError`] for the first problem found; see the module
    /// documentation.
    pub fn decode(&self, bytes: &[u8]) -> Result<Vec<DecodedField>, WireError> {
        Reader {
            msgs: &self.linker.msgs,
            enums: &self.linker.enums,
        }
        .message_within(Owner::Message(self.root), bytes, None)
    }
}

/// A schema read from EVERY file given and held without borrowing them: what a
/// declaration text that carries `.proto` files keeps for as long as the map it
/// built is consulted (the capture crate's `FormatMap`).
///
/// `LinkedSchema` borrows its files and names one root, which is right for a
/// door that reads one frame. A map is consulted for every message of a capture
/// and names a message per rule, so it reads the files ONCE, into this, and each
/// rule holds the [`SchemaMessage`] it names. Every file is read, as
/// `proto_message_list` reads them, because a rule may name a message of any
/// of them; a problem in any file is therefore a problem of the set.
pub struct SchemaSet {
    msgs: Vec<Msg>,
    enums: Vec<EnumInfo>,
    /// Each file's own `option` statements, by the index a message's `file`
    /// holds: what a writer that narrows by the nanopb options merges first.
    file_options: Vec<Vec<FieldOption>>,
}

/// One message of a [`SchemaSet`], as [`SchemaSet::message`] found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemaMessage(pub(crate) usize);

impl fmt::Debug for SchemaSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemaSet")
            .field("messages", &self.msgs.len())
            .field("enums", &self.enums.len())
            .finish()
    }
}

impl FileOptions for SchemaSet {
    fn options_of_file(&self, file: usize) -> &[FieldOption] {
        self.file_options.get(file).map_or(&[][..], Vec::as_slice)
    }
}

impl LinkedTypes for SchemaSet {
    fn linked_messages(&self) -> &[Msg] {
        &self.msgs
    }

    fn linked_enums(&self) -> &[EnumInfo] {
        &self.enums
    }
}

impl SchemaSet {
    /// Read every file of `files`, each with what it imports.
    ///
    /// # Errors
    ///
    /// The first problem found, in the order the files are listed, with the
    /// diagnostic the writer gives for the same file.
    #[cfg(feature = "proto-text")]
    pub fn read(files: &[ProtoFile<'_>]) -> Result<Self, ProtoDiagnostic> {
        Ok(Self::from_linked(Linker::read_all(files)?))
    }

    /// The set of the files `linker` has read, so a caller that linked them for
    /// a question of its own does not read them a second time to keep them.
    ///
    /// It holds the messages of the files read and of no other: a linker that
    /// read one root file holds what that file reaches.
    #[cfg(feature = "proto-text")]
    pub fn from_linked(linker: Linker<'_, '_>) -> Self {
        let (msgs, enums, file_options) = linker.into_types();
        Self {
            msgs,
            enums,
            file_options,
        }
    }

    /// Read a `FileDescriptorSet`, the bytes `protoc --include_imports -o` writes,
    /// into the tables the `.proto` text reader would link from the same files.
    ///
    /// # Errors
    ///
    /// The first problem found, naming the file it is in when it is in one
    /// ([`wz_app_schema::proto_descriptor`]).
    pub fn from_descriptor_set(bytes: &[u8]) -> Result<Self, ProtoDiagnostic> {
        let tables = proto_descriptor::read(bytes)?;
        Ok(Self {
            msgs: tables.messages,
            enums: tables.enums,
            file_options: tables.file_options,
        })
    }

    /// The message whose full name, package included, is `full_name`.
    ///
    /// # Errors
    ///
    /// The name is an enum's, or no file of the set defines it.
    pub fn message<'n>(&self, full_name: &'n str) -> Result<SchemaMessage, NoMessage<'n>> {
        message_called(&self.msgs, &self.enums, full_name).map(SchemaMessage)
    }

    /// The full name of `message`.
    pub fn message_name(&self, message: SchemaMessage) -> &str {
        &self.msgs[message.0].full_name
    }

    /// The linked message `message` names: its fields, their types and labels,
    /// for a reader that picks fields out of a decoding by number.
    pub fn linked(&self, message: SchemaMessage) -> &Msg {
        &self.msgs[message.0]
    }

    /// The linked message at `index`, as a field of message type names it
    /// ([`FieldKind::Message`]); `None` for an index the set has not.
    pub fn linked_at(&self, index: usize) -> Option<&Msg> {
        self.msgs.get(index)
    }

    /// The enum at `index`, as a field of enum type names it
    /// ([`FieldKind::Enum`]): its values' names and numbers, and whether it is
    /// closed; `None` for an index the set has not.
    pub fn enum_at(&self, index: usize) -> Option<&EnumInfo> {
        self.enums.get(index)
    }

    /// Read `bytes` as one `message`, on `LinkedSchema::decode`'s rules.
    ///
    /// # Errors
    ///
    /// A [`WireError`] for the first problem found; see the module
    /// documentation.
    pub fn decode(
        &self,
        message: SchemaMessage,
        bytes: &[u8],
    ) -> Result<Vec<DecodedField>, WireError> {
        self.decode_within(message, bytes, None)
    }

    /// [`Self::decode`], keeping at most `limit` bytes of each `string`,
    /// `bytes` and unknown length-delimited value, a string's cut at a
    /// character. The rest of a value is stepped over by its length: it is
    /// neither copied nor, in a string, checked for being UTF-8.
    ///
    /// # Errors
    ///
    /// [`Self::decode`]'s, except for a string that stops being UTF-8 past the
    /// limit, which is not found out.
    pub fn decode_within(
        &self,
        message: SchemaMessage,
        bytes: &[u8],
        limit: Option<usize>,
    ) -> Result<Vec<DecodedField>, WireError> {
        Reader {
            msgs: &self.msgs,
            enums: &self.enums,
        }
        .message_within(Owner::Message(message.0), bytes, limit)
    }
}

/// The bytes of a message that may not stand together, for a reader that goes to
/// few of them ([`SchemaSet::decode_run`]).
pub trait WireRun {
    /// The bytes from `at` on, as far as they stand together, which is at least
    /// one before the end. `None` when they are not there to read.
    fn from(&self, at: usize) -> Option<Cow<'_, [u8]>>;
    /// The `len` bytes at `at` together, copied where they stand apart. `None`
    /// when they are not there to read.
    fn at(&self, at: usize, len: usize) -> Option<Cow<'_, [u8]>>;
}

/// Why a [`WireRun`] was not read as a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// The bytes are not one.
    Wire(WireError),
    /// Bytes the reader had to go to are not there to read.
    NotThere,
}

impl From<WireError> for RunError {
    fn from(e: WireError) -> Self {
        Self::Wire(e)
    }
}

impl SchemaSet {
    /// [`Self::decode_within`] of the `len` bytes of `run`, going to no more of
    /// a value longer than `limit` than is kept of it. A run that stands apart
    /// says what the same bytes together say.
    ///
    /// # Errors
    ///
    /// [`Self::decode_within`]'s, and that a byte it goes to is not there.
    pub fn decode_run(
        &self,
        message: SchemaMessage,
        run: &dyn WireRun,
        len: usize,
        limit: usize,
    ) -> Result<Vec<DecodedField>, RunError> {
        let reader = Reader {
            msgs: &self.msgs,
            enums: &self.enums,
        };
        let mut listing = Listing {
            reader: &reader,
            limit: Some(limit),
            open: alloc::vec![Vec::new()],
        };
        reader.walk_run(Owner::Message(message.0), run, (0, len), 0, &mut listing)?;
        Ok(listing.open.pop().unwrap_or_default())
    }
}

/// Read `bytes` as the message `root_message` of the schema in `files`.
///
/// # Errors
///
/// A [`DecodeError`] for the first problem found: the schema's, then the
/// bytes'.
#[cfg(feature = "proto-text")]
pub fn decode_message(
    root_message: &str,
    files: &[ProtoFile<'_>],
    root_file: usize,
    bytes: &[u8],
) -> Result<Vec<DecodedField>, DecodeError> {
    let schema = LinkedSchema::link(files, root_file, root_message).map_err(DecodeError::Schema)?;
    schema.decode(bytes).map_err(DecodeError::Wire)
}

// ---- the wire ------------------------------------------------------------

/// The wire type a value of this scalar kind is written with, alone.
fn scalar_wire(kind: ScalarKind) -> u64 {
    match kind {
        ScalarKind::Int32
        | ScalarKind::Int64
        | ScalarKind::Uint32
        | ScalarKind::Uint64
        | ScalarKind::Sint32
        | ScalarKind::Sint64
        | ScalarKind::Bool => WIRE_VARINT,
        ScalarKind::Fixed64 | ScalarKind::Sfixed64 | ScalarKind::Double => WIRE_I64,
        ScalarKind::Fixed32 | ScalarKind::Sfixed32 | ScalarKind::Float => WIRE_I32,
        ScalarKind::String | ScalarKind::Bytes => WIRE_LEN,
    }
}

/// A scalar read from a varint or a fixed-width value already known to be of
/// the kind's wire type.
fn scalar_item(kind: ScalarKind, v: u64) -> Item<'static> {
    match kind {
        // An `int32` is written sign-extended and read back truncated, as
        // protobuf's own parsers read it.
        ScalarKind::Int32 | ScalarKind::Sfixed32 => Item::Signed(i64::from(v as u32 as i32)),
        ScalarKind::Int64 | ScalarKind::Sfixed64 => Item::Signed(v as i64),
        ScalarKind::Uint32 | ScalarKind::Fixed32 => Item::Unsigned(u64::from(v as u32)),
        ScalarKind::Uint64 | ScalarKind::Fixed64 => Item::Unsigned(v),
        ScalarKind::Sint32 => {
            let n = v as u32;
            Item::Signed(i64::from((n >> 1) as i32 ^ -((n & 1) as i32)))
        }
        ScalarKind::Sint64 => Item::Signed((v >> 1) as i64 ^ -((v & 1) as i64)),
        ScalarKind::Bool => Item::Bool(v != 0),
        ScalarKind::Float => Item::Float(f32::from_bits(v as u32)),
        ScalarKind::Double => Item::Double(f64::from_bits(v)),
        // Never reached: a string or bytes is a length-delimited value, which
        // `Reader::field` reads before it asks for a number.
        ScalarKind::String | ScalarKind::Bytes => Item::Bytes(&[]),
    }
}

/// One value of a field the schema knows, as the walk reads it: [`Value`]'s scalars, borrowing a
/// string or bytes from the bytes read and naming an enum value by its number alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Item<'b> {
    Signed(i64),
    Unsigned(u64),
    Float(f32),
    Double(f64),
    Bool(bool),
    Text(&'b str),
    Bytes(&'b [u8]),
    /// The value on the wire, read as an `int32`.
    Enum(i32),
}

// ---- the reader ----------------------------------------------------------

/// What a field holds, as far as reading it goes: [`FieldKind`] with a map's
/// value folded into the same three cases.
#[derive(Clone, Copy)]
enum Holds {
    Scalar(ScalarKind),
    Enum(usize),
    Message(usize),
    Map { key: ScalarKind, value: MapHolds },
    Group,
}

/// A map's value: a scalar, an enum or a message.
#[derive(Clone, Copy)]
enum MapHolds {
    Scalar(ScalarKind),
    Enum(usize),
    Message(usize),
}

impl From<MapHolds> for Holds {
    fn from(h: MapHolds) -> Self {
        match h {
            MapHolds::Scalar(k) => Self::Scalar(k),
            MapHolds::Enum(e) => Self::Enum(e),
            MapHolds::Message(m) => Self::Message(m),
        }
    }
}

/// One field of the message being read, as the reader needs it.
struct Spec<'s> {
    name: &'s str,
    holds: Holds,
    repeated: bool,
    /// What the field's full name is made of before its own name: the message's full name, and,
    /// for a field of a map's entry, the map field's name. The full name is written only when a
    /// problem inside the field is reported.
    prefix: (&'s str, Option<&'s str>),
}

impl Spec<'_> {
    /// The full name a problem inside the field is blamed on.
    fn full_name(&self) -> Result<String, CapacityFull<()>> {
        match self.prefix {
            (message, None) => try_sentence![message, ".", self.name],
            (message, Some(map)) => try_sentence![message, ".", map, ".", self.name],
        }
    }
}

/// The message whose fields are being read: a message of the schema, or the
/// entry message of a map field, which the schema does not hold as a message.
#[derive(Clone, Copy)]
enum Owner<'s> {
    Message(usize),
    Entry {
        key: ScalarKind,
        value: MapHolds,
        /// The full name of the message the map field is declared in.
        holder: &'s str,
        /// The map field's name.
        map: &'s str,
    },
}

/// What a walk of a message's wire meets, in the order the bytes hold it. The walk reads and
/// refuses the bytes the one way the module documentation states; what is kept of them is the
/// visitor's, so a listing and a reading of one field take the same walk.
trait Visit<'b> {
    /// A value of a field the schema knows, at `span`: one per occurrence, and one per element of
    /// a packed run.
    fn known(&mut self, number: u64, spec: &Spec<'_>, item: Item<'b>, span: (usize, usize));
    /// A `string` value, whose bytes `run` start at `from`: checked whole and told as any other
    /// value, unless the visitor keeps less of it than that.
    fn text(
        &mut self,
        number: u64,
        spec: &Spec<'_>,
        run: &'b [u8],
        from: usize,
        span: (usize, usize),
    ) -> Result<(), WireError> {
        let text = proto_wire::text(run, from)?;
        self.known(number, spec, Item::Text(text), span);
        Ok(())
    }
    /// A field the schema does not know, or a known number under a wire type its type is never
    /// written with; `raw` indexes `bytes`, the message it was read in.
    fn unknown(&mut self, number: u64, raw: Raw<'b>, span: (usize, usize));
    /// A message field, or a map's entry, begins: what follows until its [`Self::leave`] is in it.
    fn enter(&mut self, number: u64, spec: &Spec<'_>);
    /// The message field `enter` began was read whole, at `span`.
    fn leave(&mut self, number: u64, spec: &Spec<'_>, span: (usize, usize));
}

/// The reader borrows the schema's TYPE TABLES and nothing else: the messages
/// and the enums a link produced. That is what lets [`SchemaSet`] hold a schema
/// without borrowing the files it was read from.
struct Reader<'s> {
    msgs: &'s [Msg],
    enums: &'s [EnumInfo],
}

impl<'s> Reader<'s> {
    /// The type of a value as the schema writes it.
    fn type_name(&self, holds: Holds) -> String {
        match holds {
            Holds::Scalar(k) => String::from(k.keyword()),
            // A type the schema links is one of its own; past them, no name.
            Holds::Enum(e) => self
                .enums
                .get(e)
                .map(|e| e.full_name.clone())
                .unwrap_or_default(),
            Holds::Message(m) => self
                .msgs
                .get(m)
                .map(|m| m.full_name.clone())
                .unwrap_or_default(),
            Holds::Map { key, value } => {
                sentence![
                    "map<",
                    key.keyword(),
                    ", ",
                    self.type_name(value.into()),
                    ">"
                ]
            }
            Holds::Group => String::from("group"),
        }
    }

    /// The field numbered `number` of `owner`, if it has one.
    fn spec(&self, owner: Owner<'s>, number: u64) -> Option<Spec<'s>> {
        match owner {
            Owner::Message(m) => {
                let msg = self.msgs.get(m)?;
                let f = msg.fields.iter().find(|f| f.number == number)?;
                let holds = match f.kind {
                    FieldKind::Scalar(k) => Holds::Scalar(k),
                    FieldKind::Enum(e) => Holds::Enum(e),
                    FieldKind::Message(m) => Holds::Message(m),
                    FieldKind::Group => Holds::Group,
                    FieldKind::Map { key, value } => Holds::Map {
                        key,
                        value: match value {
                            MapValueKind::Scalar(k) => MapHolds::Scalar(k),
                            MapValueKind::Enum(e) => MapHolds::Enum(e),
                            MapValueKind::Message(m) => MapHolds::Message(m),
                        },
                    },
                };
                Some(Spec {
                    name: &f.name,
                    holds,
                    repeated: f.label == Label::Repeated,
                    prefix: (&msg.full_name, None),
                })
            }
            Owner::Entry {
                key,
                value,
                holder,
                map,
            } => match number {
                1 => Some(Spec {
                    name: "key",
                    holds: Holds::Scalar(key),
                    repeated: false,
                    prefix: (holder, Some(map)),
                }),
                2 => Some(Spec {
                    name: "value",
                    holds: value.into(),
                    repeated: false,
                    prefix: (holder, Some(map)),
                }),
                _ => None,
            },
        }
    }

    /// The fields of one message of `owner`'s type, `bytes`, as a listing ([`DecodedField`])
    /// that keeps at most `limit` bytes of a value.
    fn message_within(
        &self,
        owner: Owner<'s>,
        bytes: &[u8],
        limit: Option<usize>,
    ) -> Result<Vec<DecodedField>, WireError> {
        let mut listing = Listing {
            reader: self,
            limit,
            open: alloc::vec![Vec::new()],
        };
        self.walk(owner, bytes, 0, 0, &mut listing)?;
        Ok(listing.open.pop().unwrap_or_default())
    }

    /// Walk one message of `owner`'s type, in `bytes`, which sit at `base` in the bytes the
    /// reader was handed, telling `visit` what it meets.
    ///
    /// The visitor is dispatched, not a type parameter: the walk is the bulk of the reader and
    /// each visitor a few lines, so one body serves every reading of the bytes.
    fn walk<'b>(
        &self,
        owner: Owner<'s>,
        bytes: &'b [u8],
        base: usize,
        depth: usize,
        visit: &mut dyn Visit<'b>,
    ) -> Result<(), WireError> {
        let mut at = 0usize;
        while at < bytes.len() {
            let start = at;
            let (number, wire) = proto_wire::tag(bytes, &mut at, base)?;
            let raw = proto_wire::value(bytes, &mut at, wire, base)?;
            let span = (base + start, base + at);
            match self.spec(owner, number) {
                Some(spec) => self.field(&spec, number, raw, base, span, depth, visit)?,
                None => visit.unknown(number, raw, span),
            }
        }
        Ok(())
    }

    /// One occurrence of a field the schema knows: one value, or one per element
    /// of a packed run, or an unknown field when the wire type is not one the
    /// field's type is written with.
    #[allow(clippy::too_many_arguments)]
    fn field<'b>(
        &self,
        spec: &Spec<'s>,
        number: u64,
        raw: Raw<'b>,
        base: usize,
        span: (usize, usize),
        depth: usize,
        visit: &mut dyn Visit<'b>,
    ) -> Result<(), WireError> {
        let blame = |e: WireError| e.inside(|| spec.full_name());
        match (spec.holds, raw) {
            (Holds::Scalar(ScalarKind::String), Raw::Len(a, run)) => {
                visit
                    .text(number, spec, run, base + a, span)
                    .map_err(blame)?;
            }
            (Holds::Scalar(ScalarKind::Bytes), Raw::Len(_, run)) => {
                visit.known(number, spec, Item::Bytes(run), span);
            }
            (Holds::Scalar(kind), Raw::Len(a, run))
                if spec.repeated && scalar_wire(kind) != WIRE_LEN =>
            {
                let mut at = 0usize;
                while at < run.len() {
                    let element = at;
                    let v = match scalar_wire(kind) {
                        WIRE_VARINT => {
                            proto_wire::varint(run, &mut at, base + a, "a packed varint")
                        }
                        WIRE_I64 => proto_wire::fixed(run, &mut at, 8, base + a),
                        _ => proto_wire::fixed(run, &mut at, 4, base + a),
                    }
                    .map_err(blame)?;
                    visit.known(
                        number,
                        spec,
                        scalar_item(kind, v),
                        (base + a + element, base + a + at),
                    );
                }
            }
            (Holds::Enum(_), Raw::Len(a, run)) if spec.repeated => {
                let mut at = 0usize;
                while at < run.len() {
                    let element = at;
                    let v = proto_wire::varint(run, &mut at, base + a, "a packed varint")
                        .map_err(blame)?;
                    visit.known(
                        number,
                        spec,
                        Item::Enum(v as u32 as i32),
                        (base + a + element, base + a + at),
                    );
                }
            }
            (Holds::Scalar(kind), raw) if raw.wire_type() == scalar_wire(kind) => {
                let v = match raw {
                    Raw::Varint(v) | Raw::Fixed64(v) => v,
                    Raw::Fixed32(v) => u64::from(v),
                    // A length-delimited scalar is a string or bytes, read above.
                    Raw::Len(..) => 0,
                };
                visit.known(number, spec, scalar_item(kind, v), span);
            }
            (Holds::Enum(_), Raw::Varint(v)) => {
                visit.known(number, spec, Item::Enum(v as u32 as i32), span);
            }
            (Holds::Message(m), Raw::Len(a, run)) => {
                visit.enter(number, spec);
                self.nested(Owner::Message(m), run, base + a, depth, visit)
                    .map_err(blame)?;
                visit.leave(number, spec, span);
            }
            (Holds::Map { key, value }, Raw::Len(a, run)) => {
                // A map field is declared in a message, whose full name its prefix holds.
                let owner = Owner::Entry {
                    key,
                    value,
                    holder: spec.prefix.0,
                    map: spec.name,
                };
                visit.enter(number, spec);
                self.nested(owner, run, base + a, depth, visit)
                    .map_err(blame)?;
                visit.leave(number, spec, span);
            }
            // A known number under a wire type its type is never written with:
            // a protobuf parser files it with the unknown fields, and so does
            // this reader.
            _ => visit.unknown(number, raw, span),
        }
        Ok(())
    }

    /// [`Self::walk`] of a message that stands at `at` up to `end` of `run`, for a listing under a
    /// limit: what stands together is walked as it is, and of a field that does not, only what the
    /// listing keeps is gone to.
    fn walk_run(
        &self,
        owner: Owner<'s>,
        run: &dyn WireRun,
        (mut at, end): (usize, usize),
        depth: usize,
        listing: &mut Listing<'_, 's>,
    ) -> Result<(), RunError> {
        /// A tag and what follows it up to a value's bytes, or the value itself where it is not
        /// length-delimited: two varints of ten bytes at the most.
        const HEAD: usize = 20;
        while at < end {
            let piece = run.from(at).ok_or(RunError::NotThere)?;
            let piece = piece.get(..end - at).unwrap_or(&piece);
            if piece.is_empty() {
                return Err(RunError::NotThere);
            }
            if piece.len() == end - at {
                return Ok(self.walk(owner, piece, at, depth, listing)?);
            }
            let from = at;
            while at < from + piece.len() {
                let here = &piece[at - from..];
                let joined;
                let head = if here.len() >= HEAD {
                    here
                } else {
                    joined = run.at(at, HEAD.min(end - at)).ok_or(RunError::NotThere)?;
                    &joined[..]
                };
                let mut read = 0usize;
                let (number, wire) = proto_wire::tag(head, &mut read, at)?;
                let spec = self.spec(owner, number);
                if wire != WIRE_LEN {
                    let raw = proto_wire::value(head, &mut read, wire, at)?;
                    let span = (at, at + read);
                    match &spec {
                        Some(spec) => self.field(spec, number, raw, at, span, depth, listing)?,
                        None => listing.unknown(number, raw, span),
                    }
                    at += read;
                    continue;
                }
                let beyond = (end - at).saturating_sub(head.len());
                let len = proto_wire::length(head, &mut read, at, beyond)?;
                let body = at + read;
                let span = (at, body + len);
                let inner = spec
                    .as_ref()
                    .and_then(|spec| Some((spec, Self::inside(spec)?)));
                if let Some(value) = here.get(read..read + len) {
                    let raw = Raw::Len(read, value);
                    match &spec {
                        Some(spec) => self.field(spec, number, raw, at, span, depth, listing)?,
                        None => listing.unknown(number, raw, span),
                    }
                } else if let Some((spec, owner)) = inner {
                    listing.enter(number, spec);
                    proto_wire::deeper(depth, body)
                        .map_err(RunError::Wire)
                        .and_then(|depth| self.walk_run(owner, run, (body, span.1), depth, listing))
                        .map_err(|e| match e {
                            RunError::Wire(e) => RunError::Wire(e.inside(|| spec.full_name())),
                            RunError::NotThere => RunError::NotThere,
                        })?;
                    listing.leave(number, spec, span);
                } else {
                    // Every element of a packed run is listed; of any other value, what is kept,
                    // and one byte more, which tells a value cut from one that ends there.
                    let packed = spec.as_ref().is_some_and(|spec| match spec.holds {
                        Holds::Scalar(kind) => spec.repeated && scalar_wire(kind) != WIRE_LEN,
                        Holds::Enum(_) => spec.repeated,
                        _ => false,
                    });
                    let wanted = match listing.limit {
                        Some(limit) if !packed => len.min(limit.saturating_add(1)),
                        _ => len,
                    };
                    let first = run.at(body, wanted).ok_or(RunError::NotThere)?;
                    match &spec {
                        Some(spec) if packed => {
                            let raw = Raw::Len(read, &first);
                            self.field(spec, number, raw, at, span, depth, listing)?;
                        }
                        Some(spec) if matches!(spec.holds, Holds::Scalar(ScalarKind::String)) => {
                            listing
                                .text_of(number, spec, (&first, len), body, span)
                                .map_err(|e| e.inside(|| spec.full_name()))?;
                        }
                        Some(spec) if matches!(spec.holds, Holds::Scalar(ScalarKind::Bytes)) => {
                            let kept = Item::Bytes(listing.kept(&first));
                            listing.push_known(number, spec, kept, Some(len), span);
                        }
                        _ => listing.unknown_of(number, Raw::Len(read, &first), Some(len), span),
                    }
                }
                at = span.1;
            }
        }
        Ok(())
    }

    /// The message a field that holds one is read as: its type, or a map's entry, whose field is
    /// declared in the message its prefix names.
    fn inside(spec: &Spec<'s>) -> Option<Owner<'s>> {
        match spec.holds {
            Holds::Message(m) => Some(Owner::Message(m)),
            Holds::Map { key, value } => Some(Owner::Entry {
                key,
                value,
                holder: spec.prefix.0,
                map: spec.name,
            }),
            _ => None,
        }
    }

    /// One level down, or the refusal that the bytes nest too deep.
    fn nested<'b>(
        &self,
        owner: Owner<'s>,
        bytes: &'b [u8],
        base: usize,
        depth: usize,
        visit: &mut dyn Visit<'b>,
    ) -> Result<(), WireError> {
        let depth = proto_wire::deeper(depth, base)?;
        self.walk(owner, bytes, base, depth, visit)
    }

    /// The value `item` of a field that holds `holds`, as a listing holds it.
    fn value_of(&self, holds: Holds, item: Item<'_>) -> Value {
        match item {
            Item::Signed(v) => Value::Signed(v),
            Item::Unsigned(v) => Value::Unsigned(v),
            Item::Float(v) => Value::Float(v),
            Item::Double(v) => Value::Double(v),
            Item::Bool(v) => Value::Bool(v),
            Item::Text(text) => Value::Text(String::from(text)),
            Item::Bytes(bytes) => Value::Bytes(bytes.to_vec()),
            Item::Enum(number) => {
                let name = match holds {
                    Holds::Enum(e) => self.enums.get(e).and_then(|e| {
                        let found = e.values.iter().find(|(_, n)| *n == i128::from(number));
                        found.map(|(name, _)| name.clone())
                    }),
                    _ => None,
                };
                Value::Enum { number, name }
            }
        }
    }
}

/// The walk that lists every field ([`DecodedField`]): the listing of each message the walk is
/// inside, the outermost first.
struct Listing<'r, 's> {
    reader: &'r Reader<'s>,
    /// The most bytes kept of one `string`, `bytes` or unknown length-delimited value.
    limit: Option<usize>,
    open: Vec<Vec<DecodedField>>,
}

impl Listing<'_, '_> {
    /// `run` as far as the limit goes.
    fn kept<'b>(&self, run: &'b [u8]) -> &'b [u8] {
        match self.limit {
            Some(limit) => run.get(..limit).unwrap_or(run),
            None => run,
        }
    }

    /// The entry of a field the schema knows, whose value is `whole` bytes long on the wire when
    /// it is a string or bytes.
    fn push_known(
        &mut self,
        number: u64,
        spec: &Spec<'_>,
        item: Item<'_>,
        whole: Option<usize>,
        span: (usize, usize),
    ) {
        let field = DecodedField {
            number,
            name: Some(String::from(spec.name)),
            ty: Some(self.reader.type_name(spec.holds)),
            start: span.0,
            end: span.1,
            value: self.reader.value_of(spec.holds, item),
            whole_bytes: self.limit.and(whole),
        };
        self.push(field);
    }

    /// The entry of a `string` of `whole` bytes that begins with `run`.
    fn text_of(
        &mut self,
        number: u64,
        spec: &Spec<'_>,
        (run, whole): (&[u8], usize),
        from: usize,
        span: (usize, usize),
    ) -> Result<(), WireError> {
        let text = match self.limit {
            Some(limit) => proto_wire::text_within(run, from, limit)?,
            None => proto_wire::text(run, from)?,
        };
        self.push_known(number, spec, Item::Text(text), Some(whole), span);
        Ok(())
    }

    /// The entry of a field the schema does not know, whose value is `whole` bytes long when it is
    /// length-delimited and may be held by its first ones.
    fn unknown_of(
        &mut self,
        number: u64,
        raw: Raw<'_>,
        whole: Option<usize>,
        span: (usize, usize),
    ) {
        let raw = match raw {
            Raw::Len(at, run) => Raw::Len(at, self.kept(run)),
            raw => raw,
        };
        let field = DecodedField {
            whole_bytes: self.limit.and(whole),
            ..unknown(number, raw, span)
        };
        self.push(field);
    }

    fn push(&mut self, field: DecodedField) {
        if let Some(listing) = self.open.last_mut() {
            listing.push(field);
        }
    }
}

impl<'b> Visit<'b> for Listing<'_, '_> {
    fn known(&mut self, number: u64, spec: &Spec<'_>, item: Item<'b>, span: (usize, usize)) {
        let (item, whole) = match item {
            Item::Bytes(run) => (Item::Bytes(self.kept(run)), Some(run.len())),
            item => (item, None),
        };
        self.push_known(number, spec, item, whole, span);
    }

    fn text(
        &mut self,
        number: u64,
        spec: &Spec<'_>,
        run: &'b [u8],
        from: usize,
        span: (usize, usize),
    ) -> Result<(), WireError> {
        self.text_of(number, spec, (run, run.len()), from, span)
    }

    fn unknown(&mut self, number: u64, raw: Raw<'b>, span: (usize, usize)) {
        let whole = match raw {
            Raw::Len(_, run) => Some(run.len()),
            _ => None,
        };
        self.unknown_of(number, raw, whole, span);
    }

    fn enter(&mut self, _number: u64, _spec: &Spec<'_>) {
        self.open.push(Vec::new());
    }

    fn leave(&mut self, number: u64, spec: &Spec<'_>, span: (usize, usize)) {
        let fields = self.open.pop().unwrap_or_default();
        let field = DecodedField {
            number,
            name: Some(String::from(spec.name)),
            ty: Some(self.reader.type_name(spec.holds)),
            start: span.0,
            end: span.1,
            value: Value::Message(fields),
            whole_bytes: None,
        };
        self.push(field);
    }
}

/// Where one field path of a message stands in its bytes, as a protobuf parser reads it: the last
/// occurrence of the field wins, and the occurrences of a message field are one message.
#[cfg(any(feature = "instance-key", all(test, feature = "proto-text")))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AtPath<'b> {
    /// The field is there, with this value.
    Found(Item<'b>),
    /// Every message along the path is there, and the field is not.
    LeafMissing,
    /// A message field along the path is not there.
    HolderMissing,
}

/// The walk that reads one field path ([`SchemaSet::read_path`]) and keeps nothing else.
#[cfg(any(feature = "instance-key", all(test, feature = "proto-text")))]
struct PathRead<'p, 'b> {
    /// The field numbers along the path, the outermost first.
    path: &'p [u64],
    /// How many messages deep the walk is.
    depth: usize,
    /// How many of the messages the walk is inside are the path's holders, from the outermost.
    matched: usize,
    /// Whether every holder of the path was met.
    holders_met: bool,
    found: Option<Item<'b>>,
}

#[cfg(any(feature = "instance-key", all(test, feature = "proto-text")))]
impl<'b> Visit<'b> for PathRead<'_, 'b> {
    fn known(&mut self, number: u64, _spec: &Spec<'_>, item: Item<'b>, _span: (usize, usize)) {
        if self.matched == self.depth
            && self.depth + 1 == self.path.len()
            && self.path.get(self.depth) == Some(&number)
        {
            self.found = Some(item);
        }
    }

    fn unknown(&mut self, _number: u64, _raw: Raw<'b>, _span: (usize, usize)) {}

    fn enter(&mut self, number: u64, _spec: &Spec<'_>) {
        if self.matched == self.depth
            && self.depth + 1 < self.path.len()
            && self.path.get(self.depth) == Some(&number)
        {
            self.matched = self.depth + 1;
            if self.matched + 1 == self.path.len() {
                self.holders_met = true;
            }
        }
        self.depth += 1;
    }

    fn leave(&mut self, _number: u64, _spec: &Spec<'_>, _span: (usize, usize)) {
        self.depth = self.depth.saturating_sub(1);
        self.matched = self.matched.min(self.depth);
    }
}

#[cfg(any(feature = "instance-key", all(test, feature = "proto-text")))]
impl SchemaSet {
    /// The value at the field path `numbers` (the outermost field's number first) of `bytes` read
    /// as `message`, as [`AtPath`] says a parser reads it. The bytes are read and refused as
    /// [`Self::decode`] reads and refuses them, and nothing is allocated unless they are refused:
    /// a string or bytes value borrows `bytes`.
    ///
    /// # Errors
    ///
    /// The [`WireError`] [`Self::decode`] gives for the same bytes.
    pub(crate) fn read_path<'b>(
        &self,
        message: SchemaMessage,
        bytes: &'b [u8],
        numbers: &[u64],
    ) -> Result<AtPath<'b>, WireError> {
        let mut read = PathRead {
            path: numbers,
            depth: 0,
            matched: 0,
            // The message read is the one holder of a field of its own.
            holders_met: numbers.len() <= 1,
            found: None,
        };
        Reader {
            msgs: &self.msgs,
            enums: &self.enums,
        }
        .walk(Owner::Message(message.0), bytes, 0, 0, &mut read)?;
        Ok(match read.found {
            Some(item) => AtPath::Found(item),
            None if read.holders_met => AtPath::LeafMissing,
            None => AtPath::HolderMissing,
        })
    }
}

/// What a walk of a message's bytes tells a reader that keeps values of its own
/// ([`SchemaSet::walk_fields`]), in the order the bytes hold them.
#[cfg(feature = "message-payload")]
pub(crate) trait FieldEvents<'b> {
    /// A value of field `number`, which the schema knows: one per occurrence, and one per element
    /// of a packed run.
    fn value(&mut self, number: u64, item: Item<'b>);
    /// Bytes a reader keeps as the wire wrote them, at `span` of the bytes walked: a field the
    /// schema does not know, a known number under a wire type its type is never written with, a
    /// group, and each entry of a map, whole.
    fn kept(&mut self, span: (usize, usize));
    /// A message field `number` begins: the values that follow until [`Self::leave`] are its.
    fn enter(&mut self, number: u64);
    /// The message field [`Self::enter`] began was read whole.
    fn leave(&mut self);
}

/// The walk as [`FieldEvents`] see it: a map's entries are kept whole, and nothing inside one is
/// told.
#[cfg(feature = "message-payload")]
struct Events<'e, 'b> {
    events: &'e mut dyn FieldEvents<'b>,
    /// How many map entries the walk is inside.
    in_map: usize,
}

#[cfg(feature = "message-payload")]
impl<'b> Visit<'b> for Events<'_, 'b> {
    fn known(&mut self, number: u64, _spec: &Spec<'_>, item: Item<'b>, _span: (usize, usize)) {
        if self.in_map == 0 {
            self.events.value(number, item);
        }
    }

    fn unknown(&mut self, _number: u64, _raw: Raw<'b>, span: (usize, usize)) {
        if self.in_map == 0 {
            self.events.kept(span);
        }
    }

    fn enter(&mut self, number: u64, spec: &Spec<'_>) {
        if matches!(spec.holds, Holds::Map { .. }) || self.in_map > 0 {
            self.in_map += 1;
        } else {
            self.events.enter(number);
        }
    }

    fn leave(&mut self, _number: u64, _spec: &Spec<'_>, span: (usize, usize)) {
        match self.in_map {
            0 => self.events.leave(),
            1 => {
                self.in_map = 0;
                self.events.kept(span);
            }
            _ => self.in_map -= 1,
        }
    }
}

#[cfg(feature = "message-payload")]
impl SchemaSet {
    /// Walk `bytes` read as `message`, telling `events` what they hold. The bytes are read and
    /// refused as [`Self::decode`] reads and refuses them, and the walk allocates nothing unless
    /// they are refused; what is kept of them is `events`'s.
    ///
    /// # Errors
    ///
    /// The [`WireError`] [`Self::decode`] gives for the same bytes. What `events` was told before
    /// it is all it is told.
    pub(crate) fn walk_fields<'b>(
        &self,
        message: SchemaMessage,
        bytes: &'b [u8],
        events: &mut dyn FieldEvents<'b>,
    ) -> Result<(), WireError> {
        let mut walk = Events { events, in_map: 0 };
        Reader {
            msgs: &self.msgs,
            enums: &self.enums,
        }
        .walk(Owner::Message(message.0), bytes, 0, 0, &mut walk)
    }
}

/// The entry of a field the schema does not know.
fn unknown(number: u64, raw: Raw<'_>, span: (usize, usize)) -> DecodedField {
    DecodedField {
        number,
        name: None,
        ty: None,
        start: span.0,
        end: span.1,
        value: Value::Unknown(match raw {
            Raw::Varint(v) => Unknown::Varint(v),
            Raw::Fixed64(v) => Unknown::Fixed64(v),
            Raw::Fixed32(v) => Unknown::Fixed32(v),
            Raw::Len(_, run) => Unknown::Len(run.to_vec()),
        }),
        whole_bytes: None,
    }
}

// The reading of one field path against the listing it must agree with: every payload is read
// both ways, and the field the old lookup over the listing finds is the one the walk finds. The
// schema and every byte are synthetic, laid by hand.
#[cfg(all(test, feature = "proto-text"))]
mod read_path_tests {
    use alloc::vec::Vec;

    use super::{AtPath, DecodedField, Item, SchemaSet, Value};
    use crate::proto_schema::ProtoFile;

    const SCHEMA: &str = r#"
syntax = "proto3";
package syn.path;
message Leaf {
  sint32 tilt = 1;
  string tag = 2;
}
message Holder {
  Leaf leaf = 1;
  uint32 bay = 2;
}
message Root {
  Holder holder = 1;
  optional uint32 serial = 2;
  map<string, uint32> table = 3;
  repeated uint32 many = 4;
}
"#;

    /// Where a path stands, as either reading tells it, the found value compared as the listing
    /// holds it.
    #[derive(Debug, PartialEq)]
    enum Seen {
        Refused,
        Found(Value),
        LeafMissing,
        HolderMissing,
    }

    /// The lookup a listing was read by before the walk: the last occurrence of the field, and the
    /// occurrences of a message field read as one.
    fn listed(fields: &[DecodedField], numbers: &[u64]) -> Seen {
        let Some((&first, rest)) = numbers.split_first() else {
            return Seen::LeafMissing;
        };
        if rest.is_empty() {
            return fields
                .iter()
                .rev()
                .find(|f| f.number == first && !matches!(f.value, Value::Unknown(_)))
                .map_or(Seen::LeafMissing, |f| Seen::Found(f.value.clone()));
        }
        let mut found = None;
        let mut leaf_missing = false;
        for f in fields.iter().filter(|f| f.number == first) {
            if let Value::Message(inner) = &f.value {
                match listed(inner, rest) {
                    Seen::Found(value) => found = Some(value),
                    Seen::LeafMissing => leaf_missing = true,
                    Seen::HolderMissing | Seen::Refused => {}
                }
            }
        }
        match found {
            Some(value) => Seen::Found(value),
            None if leaf_missing => Seen::LeafMissing,
            None => Seen::HolderMissing,
        }
    }

    /// A value the walk read, as the listing holds it (an enum's name aside, which no path here
    /// reads).
    fn as_listed(item: Item<'_>) -> Value {
        match item {
            Item::Signed(v) => Value::Signed(v),
            Item::Unsigned(v) => Value::Unsigned(v),
            Item::Float(v) => Value::Float(v),
            Item::Double(v) => Value::Double(v),
            Item::Bool(v) => Value::Bool(v),
            Item::Text(text) => Value::Text(text.into()),
            Item::Bytes(bytes) => Value::Bytes(bytes.to_vec()),
            Item::Enum(number) => Value::Enum { number, name: None },
        }
    }

    fn walked(schema: &SchemaSet, bytes: &[u8], numbers: &[u64]) -> Seen {
        let root = schema.message("syn.path.Root").expect("the root");
        match schema.read_path(root, bytes, numbers) {
            Err(_) => Seen::Refused,
            Ok(AtPath::Found(item)) => Seen::Found(as_listed(item)),
            Ok(AtPath::LeafMissing) => Seen::LeafMissing,
            Ok(AtPath::HolderMissing) => Seen::HolderMissing,
        }
    }

    fn by_listing(schema: &SchemaSet, bytes: &[u8], numbers: &[u64]) -> Seen {
        let root = schema.message("syn.path.Root").expect("the root");
        match schema.decode(root, bytes) {
            Err(_) => Seen::Refused,
            Ok(fields) => listed(&fields, numbers),
        }
    }

    fn schema() -> SchemaSet {
        let files = [ProtoFile {
            name: "syn/path.proto",
            text: SCHEMA.as_bytes(),
        }];
        SchemaSet::read(&files).expect("the synthetic schema reads")
    }

    /// Payloads laid by hand: a tag is `number << 3 | wire type`.
    fn payloads() -> Vec<(&'static str, Vec<u8>)> {
        alloc::vec![
            ("empty", alloc::vec![]),
            ("serial 150", alloc::vec![0x10, 0x96, 0x01]),
            ("tilt -3", alloc::vec![0x0A, 0x04, 0x0A, 0x02, 0x08, 0x05]),
            (
                "two holders, the second's tilt 5",
                alloc::vec![0x0A, 0x04, 0x0A, 0x02, 0x08, 0x05, 0x0A, 0x04, 0x0A, 0x02, 0x08, 0x0A],
            ),
            (
                "a later holder without the leaf",
                alloc::vec![0x0A, 0x04, 0x0A, 0x02, 0x08, 0x05, 0x0A, 0x02, 0x10, 0x07],
            ),
            ("a holder with no leaf", alloc::vec![0x0A, 0x02, 0x10, 0x07]),
            ("an empty leaf", alloc::vec![0x0A, 0x02, 0x0A, 0x00]),
            (
                "the tag x",
                alloc::vec![0x0A, 0x05, 0x0A, 0x03, 0x12, 0x01, 0x78]
            ),
            (
                "serial under a fixed32",
                alloc::vec![0x15, 0x01, 0x00, 0x00, 0x00]
            ),
            (
                "a map entry, then serial 2",
                alloc::vec![0x1A, 0x05, 0x0A, 0x01, 0x61, 0x10, 0x09, 0x10, 0x02],
            ),
            ("a packed run", alloc::vec![0x22, 0x02, 0x01, 0x02]),
            ("an unknown field", alloc::vec![0x48, 0x01, 0x10, 0x03]),
            ("cut inside a varint", alloc::vec![0x10]),
            (
                "a tag that is no UTF-8",
                alloc::vec![0x0A, 0x05, 0x0A, 0x03, 0x12, 0x01, 0xFF],
            ),
            ("field number zero", alloc::vec![0x00, 0x01]),
        ]
    }

    #[test]
    fn a_path_reads_as_the_listing_of_the_same_bytes_does() {
        let schema = schema();
        let paths: [&[u64]; 5] = [&[], &[2], &[1, 2], &[1, 1, 1], &[1, 1, 2]];
        for (what, bytes) in payloads() {
            for path in paths {
                assert_eq!(
                    walked(&schema, &bytes, path),
                    by_listing(&schema, &bytes, path),
                    "{what}, the path {path:?}"
                );
            }
        }
    }

    #[test]
    fn the_last_occurrence_is_found_and_a_missing_holder_is_told_apart() {
        let schema = schema();
        let all = payloads();
        let bytes = |what: &str| {
            all.iter()
                .find(|(name, _)| *name == what)
                .map(|(_, bytes)| bytes.clone())
                .expect("a payload of the list")
        };
        assert_eq!(
            walked(
                &schema,
                &bytes("two holders, the second's tilt 5"),
                &[1, 1, 1]
            ),
            Seen::Found(Value::Signed(5))
        );
        assert_eq!(
            walked(
                &schema,
                &bytes("a later holder without the leaf"),
                &[1, 1, 1]
            ),
            Seen::Found(Value::Signed(-3))
        );
        assert_eq!(
            walked(&schema, &bytes("a holder with no leaf"), &[1, 1, 1]),
            Seen::HolderMissing
        );
        assert_eq!(
            walked(&schema, &bytes("an empty leaf"), &[1, 1, 1]),
            Seen::LeafMissing
        );
        assert_eq!(
            walked(&schema, &bytes("serial under a fixed32"), &[2]),
            Seen::LeafMissing
        );
        assert_eq!(
            walked(&schema, &bytes("the tag x"), &[1, 1, 2]),
            Seen::Found(Value::Text("x".into()))
        );
        assert_eq!(
            walked(&schema, &bytes("a tag that is no UTF-8"), &[2]),
            Seen::Refused,
            "a payload the listing refuses is refused whatever path is read"
        );
    }
}

// A message that stands in pieces against the same bytes together: every payload, whole and cut
// short at every byte, says the same one way and the other. The schema and every byte are
// synthetic, laid by hand.
#[cfg(all(test, feature = "proto-text"))]
mod run_tests {
    use alloc::borrow::Cow;
    use alloc::vec::Vec;
    use core::cell::Cell;

    use super::{RunError, SchemaSet, Value, WireRun};
    use crate::proto_schema::ProtoFile;

    const SCHEMA: &str = r#"
syntax = "proto3";
package syn.run;
enum Kind { NONE = 0; SOME = 1; }
message Part {
  string note = 1;
  bytes body = 2;
  Part inner = 3;
}
message Root {
  uint32 serial = 1;
  Part part = 2;
  map<string, Part> parts = 3;
  repeated uint32 many = 4;
  repeated Kind kinds = 5;
  fixed64 stamp = 6;
  uint32 last = 7;
}
"#;

    fn schema() -> SchemaSet {
        let files = [ProtoFile {
            name: "syn/run.proto",
            text: SCHEMA.as_bytes(),
        }];
        SchemaSet::read(&files).expect("the synthetic schema reads")
    }

    /// Bytes in pieces of `piece`, those from `gone` on not there, counting the bytes gone to
    /// piece by piece.
    struct Pieces<'a> {
        bytes: &'a [u8],
        piece: usize,
        gone: usize,
        joined: Cell<usize>,
    }

    impl WireRun for Pieces<'_> {
        fn from(&self, at: usize) -> Option<Cow<'_, [u8]>> {
            let end = ((at / self.piece + 1) * self.piece).min(self.bytes.len());
            if end > self.gone {
                return None;
            }
            self.bytes.get(at..end).map(Cow::Borrowed)
        }

        fn at(&self, at: usize, len: usize) -> Option<Cow<'_, [u8]>> {
            if at + len > self.gone {
                return None;
            }
            self.joined.set(self.joined.get() + len);
            self.bytes.get(at..at + len).map(Cow::Borrowed)
        }
    }

    fn pieces(bytes: &[u8], piece: usize) -> Pieces<'_> {
        Pieces {
            bytes,
            piece,
            gone: usize::MAX,
            joined: Cell::new(0),
        }
    }

    /// A length-delimited field: its number, below 16, and its bytes.
    fn field(number: u8, body: &[u8]) -> Vec<u8> {
        let mut out = alloc::vec![number << 3 | 2];
        let mut len = body.len();
        while len > 0x7f {
            out.push(len as u8 | 0x80);
            len >>= 7;
        }
        out.push(len as u8);
        out.extend_from_slice(body);
        out
    }

    fn payloads() -> Vec<Vec<u8>> {
        let inner = [
            field(1, "caf\u{e9} au lait".as_bytes()),
            field(2, &[0xEE; 40]),
        ]
        .concat();
        let part = [field(3, &inner), field(1, b"outer"), field(9, &[1; 30])].concat();
        alloc::vec![
            [
                alloc::vec![0x08, 0x96, 0x01],
                field(2, &part),
                field(3, &[field(1, b"key"), field(2, &part)].concat()),
                field(4, &[1, 0x96, 0x01, 3]),
                field(5, &[1, 0, 7]),
                alloc::vec![0x31, 1, 2, 3, 4, 5, 6, 7, 8],
                // A known number as a run of bytes, which its type is never written as.
                field(7, &[5; 25]),
                alloc::vec![0x38, 9],
            ]
            .concat(),
            // A string that is no UTF-8 at its second byte, and a packed run that ends inside an
            // element.
            field(2, &field(1, b"a\xFFb and more than a piece")),
            field(4, &[1, 2, 0x80]),
            // Tags and lengths no message has.
            alloc::vec![0x00, 0x01],
            alloc::vec![0x0B, 0x01],
            alloc::vec![0x12, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 0],
            // Deeper than a reader walks.
            (0..70).fold(Vec::new(), |inside, _| field(3, &inside)),
            field(2, &(0..70).fold(Vec::new(), |inside, _| field(3, &inside))),
        ]
    }

    #[test]
    fn a_message_in_pieces_says_what_it_says_together() {
        let schema = schema();
        let root = schema.message("syn.run.Root").expect("the root");
        for payload in payloads() {
            for end in 0..=payload.len() {
                let bytes = &payload[..end];
                for limit in [0, 1, 4, 5, 13, 40, 1_000] {
                    let together = schema
                        .decode_within(root, bytes, Some(limit))
                        .map_err(RunError::Wire);
                    for piece in [1, 2, 3, 7, 19, 21, 64, 10_000] {
                        assert_eq!(
                            schema.decode_run(root, &pieces(bytes, piece), end, limit),
                            together,
                            "{bytes:02x?} within {limit}, {piece} together"
                        );
                    }
                }
            }
        }
    }

    /// A value longer than a piece is stepped over, and one behind it is read.
    #[test]
    fn a_large_value_costs_what_is_kept_of_it() {
        let schema = schema();
        let root = schema.message("syn.run.Root").expect("the root");
        let mut joined = Vec::new();
        for length in [10_000, 1_000_000] {
            let bytes = [
                field(2, &field(2, &alloc::vec![7; length])),
                alloc::vec![0x38, 9],
            ]
            .concat();
            let run = pieces(&bytes, 1_000);
            let fields = schema
                .decode_run(root, &run, bytes.len(), 16)
                .expect("reads");
            assert_eq!(fields.last().map(|f| &f.value), Some(&Value::Unsigned(9)));
            let Value::Message(part) = &fields[0].value else {
                panic!("a message: {fields:?}");
            };
            assert_eq!(part[0].value, Value::Bytes(alloc::vec![7; 16]));
            assert_eq!(part[0].whole_bytes, Some(length));
            joined.push(run.joined.get());
        }
        assert_eq!(joined[0], joined[1]);
        assert!(joined[0] < 100, "{joined:?}");
    }

    /// Bytes that are gone are said to be where the reader goes to them, and are no matter where it
    /// steps over them.
    #[test]
    fn bytes_that_are_not_there_are_told_apart_from_a_bad_message() {
        let schema = schema();
        let root = schema.message("syn.run.Root").expect("the root");
        let bytes = field(2, &field(2, &[7; 500]));
        let run = Pieces {
            gone: 100,
            ..pieces(&bytes, 10)
        };
        let read = |limit| schema.decode_run(root, &run, bytes.len(), limit);
        assert!(read(16).is_ok());
        assert_eq!(read(400), Err(RunError::NotThere));
        let run = Pieces { gone: 0, ..run };
        assert_eq!(
            schema.decode_run(root, &run, bytes.len(), 16),
            Err(RunError::NotThere)
        );
    }
}
