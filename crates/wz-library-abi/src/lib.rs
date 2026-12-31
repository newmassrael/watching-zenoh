// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rules of the C ABI between a wz host and a library it loads, whatever the library is.
//!
//! A library exports one symbol, which answers an [`Entry`]: the numbers of the ABI it was built
//! against and a pointer to its table of calls. The host judges the numbers
//! ([`Entry::compatibility`]) before it looks at the table, and only then takes a copy of it
//! ([`Entry::read`]). What the table holds is the kind of library's own to state (`wz-plugin-abi`,
//! `wz-volume-abi`).
//!
//! # Growing without a new major
//!
//! A table grows at its end, and says its size. Its reader takes as many bytes as both sides know,
//! and a field past the other side's size reads as zero, which is "none" for every type a table may
//! hold: a call that is not offered, a [`Text`] that is not stated. So a library of before runs in a
//! host of later and the other way round, with neither built again. This is the extensible structure
//! of `clone3` and of Win32's `cbSize`. The same rule reads the table a host hands a library
//! ([`HostTable`]) and every record that crosses by pointer; [`read_sized`] is its one body.
//!
//! What a field means, its place and its type never change within a major. The major's first shape
//! ([`Table::FIRST_SIZE`]) is the least a library may state. No shape ends in padding: a field of
//! later would lie in it, inside the size of a side that never wrote it.
//!
//! # What crosses
//!
//! Values of C alone. Neither side frees what the other allocated: a [`Text`] is lent for the call it
//! is handed in, and what a call has to say it says through a [`Sink`] while it runs, whose words the
//! host copies there and then.
//!
//! No panic may cross. One that reaches an `extern "C"` function ends the process, so a library
//! catches its own and answers [`ERR`].
//!
//! The gate cannot tell whether a call does what it says. Nothing at such a boundary can.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

use core::ffi::{c_int, c_void};
use core::mem::{align_of, offset_of, size_of, MaybeUninit};

// The gate's rule is the SCE `algorithm` document `sources/algorithms/abi_gate_verdict.scxml`,
// committed at `out/wz-library-abi/` (`scripts/regen-codegen.sh`). It takes and answers plain
// integers, so a library's author links nothing for it.
mod generated {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-library-abi",
        "/abi_gate_verdict.rs"
    ));
}

/// The call did what it was asked.
pub const OK: c_int = 0;
/// The call refused or failed. Every answer but [`OK`] says so; this is the one to give when there is
/// no more to say in a number. The reason goes through the call's [`Sink`].
pub const ERR: c_int = -1;

/// UTF-8 bytes and their count, with no NUL of its own at the end.
///
/// One handed in a call is lent for that call. One in a library's table lives as long as the library
/// is loaded.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Text {
    /// The first byte, or null for a text that is not stated.
    pub ptr: *const u8,
    /// How many bytes.
    pub len: usize,
}

// SAFETY: a `Text` is an address and a count, and a thread that has them has no more than two
// numbers. Reading what the address names is `unsafe` on its own (`Text::bytes`).
unsafe impl Send for Text {}
// SAFETY: as `Send`'s. A library's table is a `static`, which asks for it.
unsafe impl Sync for Text {}

impl Text {
    /// No text stated, which is not an empty one.
    pub const NONE: Self = Self {
        ptr: core::ptr::null(),
        len: 0,
    };

    /// `text`, as a library's table states it.
    pub const fn from_static(text: &'static str) -> Self {
        Self::lend(text)
    }

    /// `text`, lent to the other side for one call.
    pub const fn lend(text: &str) -> Self {
        Self {
            ptr: text.as_ptr(),
            len: text.len(),
        }
    }

    /// The text, or `None` for one that is not stated or is no UTF-8.
    ///
    /// # Safety
    /// As [`Self::bytes`]'s.
    pub unsafe fn as_str<'a>(self) -> Option<&'a str> {
        // SAFETY: the caller's contract.
        let bytes = unsafe { self.bytes() }?;
        core::str::from_utf8(bytes).ok()
    }

    /// The bytes, or `None` for a text that is not stated.
    ///
    /// They are what the other side says they are, and need not be UTF-8.
    ///
    /// # Safety
    /// A `ptr` that is not null names `len` bytes that are neither freed nor written for `'a`.
    pub unsafe fn bytes<'a>(self) -> Option<&'a [u8]> {
        if self.ptr.is_null() {
            return None;
        }
        // SAFETY: the caller's contract, of a pointer that is not null.
        Some(unsafe { core::slice::from_raw_parts(self.ptr, self.len) })
    }
}

/// One thing a call has to say in words. It is a record, read by its size with [`read_sized`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Line {
    /// The size of the record as its writer knows it.
    pub size: u32,
    /// What `value` is of, not stated where the call asks for one thing alone.
    pub key: Text,
    /// What is said.
    pub value: Text,
}

/// Where a call says what it has to say, one `T` at a time and as often as it has one. It is the
/// call's own, and ends with it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Sink<T> {
    /// Handed back to [`Self::say`] as it is.
    pub ctx: *mut c_void,
    /// Takes one record, lent for this call with what it points at. Any answer but [`OK`] asks for no
    /// more.
    pub say: unsafe extern "C" fn(ctx: *mut c_void, said: *const T) -> c_int,
}

/// What a library keeps for one thing the host had it begin. The host hands it back and never looks
/// into it, so a null one is as good as any.
pub type Instance = *mut c_void;

/// Writes one line of a library to the host's log. A `level` that is none of the five is read as
/// [`LOG_INFO`].
pub type LogFn = unsafe extern "C" fn(ctx: *mut c_void, level: u32, text: Text);

/// Something failed.
pub const LOG_ERROR: u32 = 1;
/// Something is wrong and the library went on.
pub const LOG_WARN: u32 = 2;
/// What an operator reads in passing.
pub const LOG_INFO: u32 = 3;
/// What the library's author reads.
pub const LOG_DEBUG: u32 = 4;
/// Every step.
pub const LOG_TRACE: u32 = 5;

/// Asks a library's `status` for the report of the instance: one line, whose value is
/// `{"level": "Info" | "Warning" | "Error", "messages": [..]}`, the messages left out where there are
/// none.
pub const STATUS_REPORT: u32 = 1;
/// Asks a library's `status` for the plugins the instance runs: one line for each, under its id, whose
/// value is its record: `name`, `id`, `version`, `long_version`, `path`, `state`
/// (`"Declared"`, `"Loaded"` or `"Started"`) and `report`, as [`STATUS_REPORT`] has it.
pub const STATUS_PLUGINS: u32 = 2;
/// Asks a library's `status` for the instance's part of the host's admin space: one line for each key
/// below the root, under the whole key, whose value is what the space answers there.
pub const STATUS_SPACE: u32 = 3;

/// What a host offers a library, handed to the call that begins an instance.
///
/// It is never null, is that instance's own, and stands unchanged from that call until the call that
/// ends the instance has returned, or until the first has returned if it refused. A library may keep
/// the pointer for that long. It grows as a library's table does, so a library of later reads one of
/// before through [`read_sized`], with [`Self::size`], and finds the fields it lacks to be none.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostTable {
    /// The size of the table as the host knows it.
    pub size: u32,
    /// Handed back to every call of this table as it is.
    pub ctx: *mut c_void,
    /// The host's log. Every host offers it.
    ///
    /// It may be called from any thread, by several at once, and from within any call of the library,
    /// for as long as the table stands, and never from a signal handler. A library that runs threads
    /// of its own ends them before the call that ends the instance returns.
    pub log: Option<LogFn>,
}

/// What a host asks of a kind of library's table: the numbers of its ABI, the least size of its major,
/// and which of its calls begin and end an instance.
///
/// # Safety
/// The type is `repr(C)`, every field of it is one that all-zero bytes are a value of (an `Option` of
/// a function pointer, a [`Text`], an integer), and [`Self::FIRST_SIZE`] is where a field ends.
pub unsafe trait Table {
    /// Moved when a field changes its place, its type or its meaning.
    const MAJOR: u32;
    /// Moved when the host gives a field a meaning a library may come to rely on. A field added at
    /// the end moves neither number.
    const MINOR: u32;
    /// The size of the major's first shape, which every table of it has at least.
    const FIRST_SIZE: u32;

    /// The call that begins an instance with `config`, not stated where the operator gave none, and
    /// writes it to `out`. Any answer but [`OK`] refuses, with the reason said to `why`; there is
    /// then no instance, and nothing to end.
    fn begin(
        &self,
    ) -> Option<
        unsafe extern "C" fn(
            host: *const HostTable,
            config: Text,
            why: Sink<Line>,
            out: *mut Instance,
        ) -> c_int,
    >;

    /// The call that ends an instance, once for each that began. No call of it runs or follows.
    fn end(&self) -> Option<unsafe extern "C" fn(instance: Instance)>;

    /// The name of the first field that keeps a host from using the table, if there is one: one it
    /// cannot do without that is none, or a text that is no UTF-8. Where it answers `None`,
    /// [`Self::begin`] and [`Self::end`] answer a call.
    ///
    /// # Safety
    /// The table's texts are a loaded library's, as [`Entry::read`] copied them, or `static`.
    unsafe fn missing(&self) -> Option<&'static str>;
}

/// What a library's entry symbol answers. The places of its five fields hold for every major.
#[repr(C)]
#[derive(Debug)]
pub struct Entry<T> {
    /// The major the library was built against.
    pub abi_major: u32,
    /// The minor the library was built against.
    pub abi_minor: u32,
    /// The size of the table as the library knows it.
    pub table_size: u32,
    /// The alignment of the table as the library knows it.
    pub table_align: u32,
    /// The table, to be read once [`Self::compatibility`] answered [`Compatibility::Ok`] and not
    /// before.
    pub table: *const T,
}

// SAFETY: the entry is written once, by the compiler. Its pointer is shared as the number it is, and
// what it names is read through `unsafe` alone, of a table that is itself `Sync`.
unsafe impl<T: Sync> Sync for Entry<T> {}

/// What the gate says of a library, with both sides' numbers where it refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    /// The table may be read.
    Ok,
    /// The major differs, so the table means something else.
    MajorMismatch {
        /// The host's.
        host: u32,
        /// The library's.
        library: u32,
    },
    /// The library relies on a minor this host does not have.
    MinorTooNew {
        /// The host's.
        host: u32,
        /// The library's.
        library: u32,
    },
    /// The table is smaller than its major's first shape.
    TableTooSmall {
        /// The least the host takes.
        first: u32,
        /// The library's.
        library: u32,
    },
    /// The table's alignment differs.
    AlignMismatch {
        /// The host's.
        host: u32,
        /// The library's.
        library: u32,
    },
}

/// The size of `T` as an entry states it.
const fn size_stated<T>() -> u32 {
    size_of::<T>() as u32
}

/// The alignment of `T` as an entry states it.
const fn align_stated<T>() -> u32 {
    align_of::<T>() as u32
}

impl<T: Table> Entry<T> {
    /// The entry of a library whose table is `table`, with the numbers of the crates it was built
    /// against.
    pub const fn new(table: *const T) -> Self {
        Self {
            abi_major: T::MAJOR,
            abi_minor: T::MINOR,
            table_size: size_stated::<T>(),
            table_align: align_stated::<T>(),
            table,
        }
    }

    /// Whether this host may read the library's table. It reads the entry's numbers alone, so nothing
    /// of the library runs for it.
    ///
    /// The checks and their order are `sources/algorithms/abi_gate_verdict.scxml`'s.
    pub fn compatibility(&self) -> Compatibility {
        let align = align_stated::<T>();
        match generated::abi_gate_verdict(
            T::MAJOR,
            self.abi_major,
            T::MINOR,
            self.abi_minor,
            T::FIRST_SIZE,
            self.table_size,
            align,
            self.table_align,
        ) {
            0 => Compatibility::Ok,
            1 => Compatibility::MajorMismatch {
                host: T::MAJOR,
                library: self.abi_major,
            },
            2 => Compatibility::MinorTooNew {
                host: T::MINOR,
                library: self.abi_minor,
            },
            3 => Compatibility::TableTooSmall {
                first: T::FIRST_SIZE,
                library: self.table_size,
            },
            // 4, the document's last. A verdict it gains is a refusal until it is named here.
            _ => Compatibility::AlignMismatch {
                host: align,
                library: self.table_align,
            },
        }
    }

    /// The library's table as this host knows it: what the library's is too small for reads as none,
    /// and what it holds past the host's is left unread.
    ///
    /// # Safety
    /// [`Self::compatibility`] answered [`Compatibility::Ok`], and `table` is not null and names a
    /// table of the size the entry states.
    pub unsafe fn read(&self) -> T {
        // SAFETY: the caller's contract; `Table` says all-zero bytes are a value of each field.
        unsafe { read_sized(self.table, self.table_size) }
    }
}

/// The value at `from`, whose writer knows it to be `size` bytes: as many as both sides know, and
/// zero in every field the writer's is too small for.
///
/// # Safety
/// `from` is not null and names `size` bytes; they are a `T` as far as they go, ending where a field
/// of it ends or past all of it; and all-zero bytes are a value of every field of `T`.
pub unsafe fn read_sized<T>(from: *const T, size: u32) -> T {
    let known = (size as usize).min(size_of::<T>());
    let mut read = MaybeUninit::<T>::zeroed();
    // SAFETY: `known` bytes are there to read, by the caller's contract, and to write, being no more
    // than a `T`; the one just made overlaps nothing. What was not written is zero, a value of the
    // fields it is of.
    unsafe {
        core::ptr::copy_nonoverlapping(from.cast::<u8>(), read.as_mut_ptr().cast::<u8>(), known);
        read.assume_init()
    }
}

/// The width of a pointer, of which the values that cross are made.
const WORD: usize = size_of::<usize>();

// The places both sides count on, whichever compiler built them.
const _: () = {
    assert!(offset_of!(Entry<HostTable>, abi_major) == 0);
    assert!(offset_of!(Entry<HostTable>, abi_minor) == 4);
    assert!(offset_of!(Entry<HostTable>, table_size) == 8);
    assert!(offset_of!(Entry<HostTable>, table_align) == 12);
    assert!(offset_of!(Entry<HostTable>, table) == 16);
    assert!(offset_of!(Text, ptr) == 0);
    assert!(offset_of!(Text, len) == WORD);
    assert!(size_of::<Text>() == 2 * WORD);
    assert!(offset_of!(Sink<Line>, ctx) == 0);
    assert!(offset_of!(Sink<Line>, say) == WORD);
    assert!(size_of::<Sink<Line>>() == 2 * WORD);
    assert!(offset_of!(Line, size) == 0);
    assert!(offset_of!(Line, key) == WORD);
    assert!(offset_of!(Line, value) == 3 * WORD);
    assert!(size_of::<Line>() == 5 * WORD);
    assert!(offset_of!(HostTable, size) == 0);
    assert!(offset_of!(HostTable, ctx) == WORD);
    assert!(offset_of!(HostTable, log) == 2 * WORD);
    assert!(size_of::<HostTable>() == 3 * WORD);
};

#[cfg(test)]
mod tests;
