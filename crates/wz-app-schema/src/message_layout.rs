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

impl Form {
    /// Read where the number of one more field, `field`, stands, and how many bytes it has.
    #[inline(never)]
    fn read_field(&mut self, field: &Members<'_>) -> Result<usize, Refused> {
        Ok(match self {
            Self::Protobuf(fields) => {
                let number = read_number(field, fields)?;
                let wire = read_wire(field)?;
                let bytes = usize::from(wire.bits() / 8);
                let equals = read_equals(field, bytes)?;
                fields.push(NumberedField {
                    number,
                    wire,
                    equals,
                });
                bytes
            }
            Self::Record {
                header_bytes,
                fields,
            } => {
                let bytes = read_width(field)?;
                let order = read_order(field)?;
                let equals = read_equals(field, bytes)?;
                fields.push(RecordField {
                    offset: *header_bytes,
                    bytes,
                    order,
                    equals,
                });
                *header_bytes += bytes;
                bytes
            }
        })
    }
}

/// A layout read from a document: its table, and what its cells are called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLayout {
    form: Form,
    names: Vec<(String, Cell)>,
}

impl MessageLayout {
    /// A layout of no field, to be read into.
    pub(crate) const EMPTY: Self = Self {
        form: Form::Protobuf(Vec::new()),
        names: Vec::new(),
    };

    /// Read the layout `value`, which stands at `path`.
    pub fn read(value: &Json5Value, path: &Pointer<'_>) -> Result<Self, Refused> {
        let mut made = Self::EMPTY;
        made.read_in(value, path)?;
        Ok(made)
    }

    /// Read the layout `value`, which stands at `path`, into this one, which has nothing yet: a
    /// protobuf message's fields are numbered, a fixed header's are not.
    // Filled where it stays, so a refusal lets go of it in one place and not at every step.
    #[inline(never)]
    pub(crate) fn read_in(
        &mut self,
        value: &Json5Value,
        path: &Pointer<'_>,
    ) -> Result<(), Refused> {
        let forms = path.members(value, "record, protobuf")?;
        let (key, stated, list) = match (forms.get("record"), forms.get("protobuf")) {
            (Some(list), None) => {
                self.form = Form::Record {
                    header_bytes: 0,
                    fields: Vec::new(),
                };
                ("record", "name, bytes, order, equals, split", list)
            }
            (None, Some(list)) => ("protobuf", "name, number, wire, equals, split", list),
            _ => return Err(path.refuse("a layout is either a `record` or a `protobuf` message")),
        };
        let path = path.key(key);
        let items = path.array(list)?;
        path.check_count(items.len(), MAX_FIELDS, "a layout", "fields")?;
        for (index, item) in items.iter().enumerate() {
            let here = path.index(index);
            let field = here.members(item, stated)?;
            let name = read_new_name(&field, &|name| self.cell(name).is_some())?;
            let bytes = self.form.read_field(&field)?;
            self.name_cells(name, index, bytes, &field)?;
        }
        Ok(())
    }

    /// Call the field at `index`, `bytes` wide, `name`, and each part its `split` states by the
    /// two names joined. A field with a fixed value is one value and has no parts.
    #[inline(never)]
    fn name_cells(
        &mut self,
        name: String,
        index: usize,
        bytes: usize,
        stated: &Members<'_>,
    ) -> Result<(), Refused> {
        let (field, width) = (index as u8, (bytes * 8) as u8);
        let whole = Cell {
            field,
            lsb: 0,
            width,
        };
        let first = self.names.len();
        self.names.push((name, whole));
        let Some(split) = stated.get("split") else {
            return Ok(());
        };
        let split_at = stated.key("split");
        if self.is_fixed(whole) {
            let why = "` holds a fixed value (`equals`), so it has no parts";
            let name = &self.names[first].0;
            return Err(split_at.refuse_named("the field `", name, why));
        }
        let parts = read_split(split, &split_at, width, "name, lsb, width")?;
        for (i, part) in parts.iter().enumerate() {
            let full = sentence![self.names[first].0, ".", part.name];
            if self.cell(&full).is_some() {
                let at = split_at.index(i);
                return Err(at.refuse_named("two fields are called `", &full, "`"));
            }
            let cell = Cell {
                field,
                lsb: part.lsb,
                width: part.width,
            };
            self.names.push((full, cell));
        }
        Ok(())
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
