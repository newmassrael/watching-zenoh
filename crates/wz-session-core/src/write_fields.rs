// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one way a value too large to build in a frame is written where it is kept: field by field,
//! through each field's own address (`write_fields!`).

/// Writes the fields of a struct into the memory at a raw pointer, one statement for each, from
/// the `name: expr` list a struct literal takes (attributes included).
///
/// A struct literal of this size is built as a value and then moved to where it is kept, and the
/// value is a copy in the frame of whoever builds it; the fields made here are made one after the
/// other, each in a block of its own, so no two of them are alive together and the compiler can
/// give them one stack slot. The list is also destructured, without `..`, in a closure that is
/// never called: a field left out of the list does not compile, as it would not in a literal.
///
/// A field whose value is itself large goes in the `in_place` list: it is given the address of
/// its field and writes it there, in a function of its own (`name => |field| write(field)`), so
/// that what it holds while it does is released before the next field is made. Two values made
/// in one function were two slots of its frame, however the statements were cut.
#[doc(hidden)]
#[macro_export]
macro_rules! write_fields {
    (
        $at:expr, $ty:ident {
            $( $(#[$m:meta])* $f:ident : $e:expr ),* $(,)?
        } in_place {
            $( $(#[$pm:meta])* $g:ident => $init:expr ),* $(,)?
        }
    ) => {{
        let at = $at;
        $(
            $(#[$m])*
            {
                let value = $e;
                // SAFETY: `at` is valid for writes of the whole struct and holds no live value
                // (the caller's contract); each field is written once, and none is read.
                unsafe { core::ptr::addr_of_mut!((*at).$f).write(value) };
            }
        )*
        $(
            $(#[$pm])*
            {
                // SAFETY: as above; the function is given the address of the field to write.
                let field = unsafe { core::ptr::addr_of_mut!((*at).$g) };
                ($init)(field);
            }
        )*
        let _every_field_is_listed = || {
            // SAFETY: never called; the pattern is only type-checked.
            let $ty { $( $(#[$m])* $f: _, )* $( $(#[$pm])* $g: _, )* } = unsafe { &*at };
        };
    }};
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;
    use std::string::String;

    struct Kept {
        count: u32,
        name: String,
        table: [u64; 4],
    }

    /// Every field the list names, by value or in place, is written where the struct is kept, so
    /// the value read back is the literal's and owns what it holds. Turned red by a field written
    /// at another field's address or left unwritten.
    #[test]
    fn every_field_listed_is_written_where_the_struct_is_kept() {
        let mut place = MaybeUninit::<Kept>::uninit();
        write_fields!(
            place.as_mut_ptr(),
            Kept {
                count: 7,
                name: String::from("kept"),
            } in_place {
                table => |field: *mut [u64; 4]| {
                    // SAFETY: `field` is the address of the struct's own field, written once.
                    unsafe { field.write([1, 2, 3, 4]) }
                },
            }
        );
        // SAFETY: the list names every field, so each is written.
        let kept = unsafe { place.assume_init() };
        assert_eq!(
            (kept.count, kept.name.as_str(), kept.table),
            (7, "kept", [1, 2, 3, 4])
        );
    }
}
