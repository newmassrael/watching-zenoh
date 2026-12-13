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
use crate::e2e_profile::{read_new_name, read_split, read_width};
use crate::json_doc::{Members, Pointer, Refused};
use crate::layout_table::{Cell, Layout, NumberedField, Order, RecordField, Wire, MAX_FIELDS};
use crate::refusal;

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
    pub fn read(value: &Json5Value, path: &Pointer<'_>) -> Result<Self, Refused> {
        let forms = path.members(value, "record, protobuf")?;
        match (forms.get("record"), forms.get("protobuf")) {
            (Some(fields), None) => read_fields(fields, &path.key("record"), false),
            (None, Some(fields)) => read_fields(fields, &path.key("protobuf"), true),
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
    pub fn cell_at(&self, value: &Json5Value, path: &Pointer<'_>) -> Result<Cell, Refused> {
        let name = path.read_string(value)?;
        self.cell_called(name, path)
    }

    /// The cell called `name`, refused at `path` when there is none.
    #[inline(never)]
    pub(crate) fn cell_called(&self, name: &str, path: &Pointer<'_>) -> Result<Cell, Refused> {
        self.cell(name)
            .ok_or_else(|| path.refuse_named("no field is called `", name, "`"))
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

/// The byte order `field` states: big when it states none.
pub(crate) fn read_order(field: &Members<'_>) -> Result<Order, Refused> {
    let not = "a byte order: write \"big\" or \"little\"";
    Ok(match field.choice("order", "big, little", not)? {
        0 => Order::Big,
        _ => Order::Little,
    })
}

/// The value `field` holds its `bytes` bytes to.
pub(crate) fn read_equals(field: &Members<'_>, bytes: usize) -> Result<Option<u64>, Refused> {
    if field.get("equals").is_none() {
        return Ok(None);
    }
    let at = field.key("equals");
    let wanted = field.uint("equals")?;
    if wanted & !width_mask((bytes * 8) as u8) != 0 {
        return Err(refusal![
            at,
            Hex(wanted),
            " does not fit the field's ",
            bytes,
            " bytes"
        ]);
    }
    Ok(Some(wanted))
}

/// The fields of a list at `path`, as many as a layout has.
fn items<'v>(value: &'v Json5Value, path: &Pointer<'_>) -> Result<&'v [Json5Value], Refused> {
    let items = path.array(value)?;
    path.check_count(items.len(), MAX_FIELDS, "a layout", "fields")?;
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
    stated: &Members<'_>,
) -> Result<(), Refused> {
    let field = index as u8;
    let split_at = stated.key("split");
    let parts = match stated.get("split") {
        None => Vec::new(),
        Some(_) if fixed => {
            let why = "` holds a fixed value (`equals`), so it has no parts";
            return Err(split_at.refuse_named("the field `", &name, why));
        }
        Some(value) => read_split(value, &split_at, bits, "name, lsb, width")?,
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
            let at = split_at.index(i);
            return Err(at.refuse_named("two fields are called `", &full, "`"));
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

/// The layout whose fields are the list `value` at `path`: a protobuf message's where they are
/// `numbered`, a fixed header's otherwise.
fn read_fields(
    value: &Json5Value,
    path: &Pointer<'_>,
    numbered: bool,
) -> Result<MessageLayout, Refused> {
    let stated = match numbered {
        true => "name, number, wire, equals, split",
        false => "name, bytes, order, equals, split",
    };
    let mut names = Vec::new();
    let mut records: Vec<RecordField> = Vec::new();
    let mut numbers: Vec<NumberedField> = Vec::new();
    let mut offset = 0usize;
    for (index, item) in items(value, path)?.iter().enumerate() {
        let here = path.index(index);
        let field = here.members(item, stated)?;
        let name = read_new_name(&field, &|name| called(&names, name))?;
        let (bytes, fixed) = match numbered {
            true => {
                let number = read_number(&field, &numbers)?;
                let wire = read_wire(&field)?;
                let bytes = usize::from(wire.bits() / 8);
                let equals = read_equals(&field, bytes)?;
                numbers.push(NumberedField {
                    number,
                    wire,
                    equals,
                });
                (bytes, equals.is_some())
            }
            false => {
                let bytes = read_width(&field)?;
                let order = read_order(&field)?;
                let equals = read_equals(&field, bytes)?;
                records.push(RecordField {
                    offset,
                    bytes,
                    order,
                    equals,
                });
                (bytes, equals.is_some())
            }
        };
        offset += bytes;
        let bits = (bytes * 8) as u8;
        name_cells(&mut names, name, index, bits, fixed, &field)?;
    }
    let form = match numbered {
        true => Form::Protobuf(numbers),
        false => Form::Record {
            header_bytes: offset,
            fields: records,
        },
    };
    Ok(MessageLayout { form, names })
}

/// The field number `field` states, which none of `earlier` has.
fn read_number(field: &Members<'_>, earlier: &[NumberedField]) -> Result<u32, Refused> {
    let at = field.key("number");
    let number = at.check_range(field.uint("number")?, MAX_NUMBER, "a field number is", "")? as u32;
    match earlier.iter().any(|f| f.number == number) {
        true => Err(at.refuse("two fields have this number")),
        false => Ok(number),
    }
}

fn read_wire(field: &Members<'_>) -> Result<Wire, Refused> {
    let not = "how a number is written: write \"varint\", \"fixed32\" or \"fixed64\"";
    Ok(
        match field.choice("wire", "varint, fixed32, fixed64", not)? {
            0 => Wire::Varint,
            1 => Wire::Fixed32,
            _ => Wire::Fixed64,
        },
    )
}
