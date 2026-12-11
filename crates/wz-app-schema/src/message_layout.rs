// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader of a MESSAGE LAYOUT: the description, inside a larger document, of where the named
//! numbers of one kind of application message stand ([`crate::layout_table`]).
//!
//! ```text
//! {"record": [                                 // a fixed header, wire order from byte 0, no gaps
//!    {"name": "mark", "bytes": 1, "equals": 3},
//!    {"name": "bits", "bytes": 1, "split": [{"name": "end", "lsb": 7, "width": 1}]},
//!    {"name": "at",   "bytes": 4, "order": "little"} ]}
//!
//! {"protobuf": [                               // numbered fields, whatever else the message has
//!    {"name": "kind", "number": 1},
//!    {"name": "id",   "number": 9, "wire": "fixed64"} ]}
//! ```
//!
//! * a `record` field is a segment profile's field (`bytes` 1 to 8, `order` `"big"`, the
//!   default, or `"little"`, `equals`), and `split` names bit ranges of its value as an
//!   end-to-end profile's does.
//! * a `protobuf` field is a number found by its field number, wherever it stands; `wire` is
//!   `"varint"`, the default, `"fixed32"` or `"fixed64"`. A field the message leaves out holds 0,
//!   as protobuf says, and a field of another wire type is another field.
//! * `equals` is a value the field must hold for the bytes to be a message of the layout.
//!
//! A field is called by its name and a part of it by `<field>.<part>`.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::json5::Json5Value;
use wz_session_core::sentence;
use wz_session_core::text_out::Hex;

use crate::crc_table::width_mask;
use crate::e2e_profile::{read_field_head, read_name, read_split};
use crate::json_doc::{optional, DocError, Entries, Pointer};
use crate::layout_table::{Cell, Layout, NumberedField, Order, RecordField, Wire, MAX_FIELDS};

/// The largest field number a protobuf message has.
const MAX_NUMBER: u64 = (1 << 29) - 1;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Form {
    Record {
        header_bytes: usize,
        fields: Vec<RecordField>,
    },
    Protobuf(Vec<NumberedField>),
}

/// A layout read from a document: its table, and what its cells are called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLayout {
    form: Form,
    names: Vec<(String, Cell)>,
}

impl MessageLayout {
    /// Read the layout `value`, which stands at `path`.
    pub fn read(value: &Json5Value, path: &Pointer<'_>) -> Result<Self, DocError> {
        let entries = path.object(value)?;
        path.check_keys(entries, &["record", "protobuf"])?;
        match (optional(entries, "record"), optional(entries, "protobuf")) {
            (Some(fields), None) => read_record(fields, &path.key("record")),
            (None, Some(fields)) => read_protobuf(fields, &path.key("protobuf")),
            _ => Err(path.refuse("a layout is either a `record` or a `protobuf` message")),
        }
    }

    /// The table a reader and a writer run by.
    #[inline]
    pub fn table(&self) -> Layout<'_> {
        match &self.form {
            Form::Record {
                header_bytes,
                fields,
            } => Layout::Record {
                header_bytes: *header_bytes,
                fields,
            },
            Form::Protobuf(fields) => Layout::Protobuf { fields },
        }
    }

    /// What every cell is called, a field before its parts, in the layout's order.
    pub fn names(&self) -> &[(String, Cell)] {
        &self.names
    }

    /// The cell called `name`.
    pub fn cell(&self, name: &str) -> Option<Cell> {
        self.names.iter().find(|(n, _)| n == name).map(|(_, c)| *c)
    }

    /// The cell called by the string `value` at `path`, refused there when there is none.
    pub fn cell_at(&self, value: &Json5Value, path: &Pointer<'_>) -> Result<Cell, DocError> {
        let name = path.read_string(value)?;
        self.cell(name)
            .ok_or_else(|| path.refuse(sentence!["no field is called `", name, "`"]))
    }

    /// Whether `cell` stands in a field that holds a fixed value.
    pub fn is_fixed(&self, cell: Cell) -> bool {
        let field = usize::from(cell.field);
        match &self.form {
            Form::Record { fields, .. } => fields.get(field).is_some_and(|f| f.equals.is_some()),
            Form::Protobuf(fields) => fields.get(field).is_some_and(|f| f.equals.is_some()),
        }
    }

    /// Whether a field holds a fixed value, so that not every run of bytes is a message.
    pub fn is_marked(&self) -> bool {
        self.names.iter().any(|(_, cell)| self.is_fixed(*cell))
    }

    /// Whether the bytes of a message go on after the layout's own.
    pub fn has_body(&self) -> bool {
        matches!(self.form, Form::Record { .. })
    }
}

/// The byte order `entries`, at `here`, states: big when it states none.
pub(crate) fn read_order(entries: &Entries, here: &Pointer<'_>) -> Result<Order, DocError> {
    let Some(value) = optional(entries, "order") else {
        return Ok(Order::Big);
    };
    let at = here.key("order");
    match at.read_string(value)? {
        "big" => Ok(Order::Big),
        "little" => Ok(Order::Little),
        other => Err(at.refuse(sentence![
            "`",
            other,
            "` is not a byte order: write \"big\" or \"little\""
        ])),
    }
}

/// The value `entries`, at `here`, holds a field of `bytes` bytes to.
pub(crate) fn read_equals(
    entries: &Entries,
    here: &Pointer<'_>,
    bytes: usize,
) -> Result<Option<u64>, DocError> {
    let Some(value) = optional(entries, "equals") else {
        return Ok(None);
    };
    let at = here.key("equals");
    let wanted = at.read_uint(value)?;
    if wanted & !width_mask((bytes * 8) as u8) != 0 {
        return Err(at.refuse(sentence![
            Hex(wanted),
            " does not fit the field's ",
            bytes,
            " bytes"
        ]));
    }
    Ok(Some(wanted))
}

/// The fields of a list at `path`, as many as a layout has.
fn items<'v>(value: &'v Json5Value, path: &Pointer<'_>) -> Result<&'v [Json5Value], DocError> {
    let items = path.array(value)?;
    if items.is_empty() || items.len() > MAX_FIELDS {
        return Err(path.refuse(sentence![
            "a layout has 1 to ",
            MAX_FIELDS,
            " fields, this one has ",
            items.len()
        ]));
    }
    Ok(items)
}

fn called(names: &[(String, Cell)], name: &str) -> bool {
    names.iter().any(|(n, _)| n == name)
}

/// Call the field at `index`, `bits` wide, `name`, and each part its `split` states by the two
/// names joined. A field with a fixed value is one value and has no parts.
fn name_cells(
    names: &mut Vec<(String, Cell)>,
    name: String,
    index: usize,
    bits: u8,
    fixed: bool,
    entries: &Entries,
    here: &Pointer<'_>,
) -> Result<(), DocError> {
    let field = index as u8;
    let split_at = here.key("split");
    let parts = match optional(entries, "split") {
        None => Vec::new(),
        Some(_) if fixed => {
            return Err(split_at.refuse(sentence![
                "the field `",
                name,
                "` holds a fixed value (`equals`), so it has no parts"
            ]))
        }
        Some(value) => read_split(value, &split_at, bits, &["name", "lsb", "width"])?,
    };
    names.push((
        name.clone(),
        Cell {
            field,
            lsb: 0,
            width: bits,
        },
    ));
    for (i, part) in parts.into_iter().enumerate() {
        let full = sentence![name, ".", part.name];
        if called(names, &full) {
            return Err(split_at
                .index(i)
                .refuse(sentence!["two fields are called `", full, "`"]));
        }
        names.push((
            full,
            Cell {
                field,
                lsb: part.lsb,
                width: part.width,
            },
        ));
    }
    Ok(())
}

fn read_record(value: &Json5Value, path: &Pointer<'_>) -> Result<MessageLayout, DocError> {
    let mut names = Vec::new();
    let mut fields = Vec::new();
    let mut offset = 0usize;
    for (index, item) in items(value, path)?.iter().enumerate() {
        let here = path.index(index);
        let entries = here.object(item)?;
        here.check_keys(entries, &["name", "bytes", "order", "equals", "split"])?;
        let (name, bytes) = read_field_head(&here, entries, &|name| called(&names, name))?;
        let order = read_order(entries, &here)?;
        let equals = read_equals(entries, &here, bytes)?;
        let bits = (bytes * 8) as u8;
        name_cells(
            &mut names,
            name,
            index,
            bits,
            equals.is_some(),
            entries,
            &here,
        )?;
        fields.push(RecordField {
            offset,
            bytes,
            order,
            equals,
        });
        offset += bytes;
    }
    Ok(MessageLayout {
        form: Form::Record {
            header_bytes: offset,
            fields,
        },
        names,
    })
}

fn read_protobuf(value: &Json5Value, path: &Pointer<'_>) -> Result<MessageLayout, DocError> {
    let mut names = Vec::new();
    let mut fields: Vec<NumberedField> = Vec::new();
    for (index, item) in items(value, path)?.iter().enumerate() {
        let here = path.index(index);
        let entries = here.object(item)?;
        here.check_keys(entries, &["name", "number", "wire", "equals", "split"])?;
        let name_at = here.key("name");
        let name = read_name(&name_at, here.required(entries, "name")?)?;
        if called(&names, &name) {
            return Err(name_at.refuse(sentence!["two fields are called `", name, "`"]));
        }
        let number_at = here.key("number");
        let number = number_at.read_uint(here.required(entries, "number")?)?;
        if number == 0 || number > MAX_NUMBER {
            return Err(number_at.refuse(sentence![
                "a field number is 1 to ",
                MAX_NUMBER,
                ", this one is ",
                number
            ]));
        }
        let number = number as u32;
        if fields.iter().any(|f| f.number == number) {
            return Err(number_at.refuse("two fields have this number"));
        }
        let wire = read_wire(entries, &here)?;
        let bits = wire.bits();
        let equals = read_equals(entries, &here, usize::from(bits / 8))?;
        name_cells(
            &mut names,
            name,
            index,
            bits,
            equals.is_some(),
            entries,
            &here,
        )?;
        fields.push(NumberedField {
            number,
            wire,
            equals,
        });
    }
    Ok(MessageLayout {
        form: Form::Protobuf(fields),
        names,
    })
}

fn read_wire(entries: &Entries, here: &Pointer<'_>) -> Result<Wire, DocError> {
    let Some(value) = optional(entries, "wire") else {
        return Ok(Wire::Varint);
    };
    let at = here.key("wire");
    match at.read_string(value)? {
        "varint" => Ok(Wire::Varint),
        "fixed32" => Ok(Wire::Fixed32),
        "fixed64" => Ok(Wire::Fixed64),
        other => Err(at.refuse(sentence![
            "`",
            other,
            "` is not how a number is written: write \"varint\", \"fixed32\" or \"fixed64\""
        ])),
    }
}
