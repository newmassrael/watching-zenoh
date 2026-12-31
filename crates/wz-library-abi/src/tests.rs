// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::ffi::{c_int, c_void};
use core::mem::{align_of, offset_of, size_of};
use core::ptr;

use super::*;

extern crate std;

/// A table's first shape.
#[repr(C)]
struct Early {
    call: Option<unsafe extern "C" fn() -> c_int>,
    name: Text,
}

/// The same major later: two fields more, at the end.
#[repr(C)]
struct Late {
    call: Option<unsafe extern "C" fn() -> c_int>,
    name: Text,
    more: Option<unsafe extern "C" fn() -> c_int>,
    note: Text,
}

/// The call that begins an instance, which the tables of these tests do not have.
type BeginFn = unsafe extern "C" fn(*const HostTable, Text, Sink<Line>, *mut Instance) -> c_int;

const MAJOR: u32 = 3;
const MINOR: u32 = 2;
const FIRST: u32 = size_of::<Early>() as u32;

// SAFETY: `repr(C)`, every field an `Option` of a function pointer or a `Text`, and the first shape
// ends where `name` does.
unsafe impl Table for Early {
    const MAJOR: u32 = MAJOR;
    const MINOR: u32 = MINOR;
    const FIRST_SIZE: u32 = FIRST;

    fn begin(&self) -> Option<BeginFn> {
        None
    }

    fn end(&self) -> Option<unsafe extern "C" fn(instance: Instance)> {
        None
    }

    unsafe fn missing(&self) -> Option<&'static str> {
        self.call.is_none().then_some("call")
    }
}

// SAFETY: as `Early`'s.
unsafe impl Table for Late {
    const MAJOR: u32 = MAJOR;
    const MINOR: u32 = MINOR;
    const FIRST_SIZE: u32 = FIRST;

    fn begin(&self) -> Option<BeginFn> {
        None
    }

    fn end(&self) -> Option<unsafe extern "C" fn(instance: Instance)> {
        None
    }

    unsafe fn missing(&self) -> Option<&'static str> {
        self.call.is_none().then_some("call")
    }
}

// The first shape is the later one's beginning.
const _: () = {
    assert!(offset_of!(Late, more) == size_of::<Early>());
};

unsafe extern "C" fn seven() -> c_int {
    7
}

unsafe extern "C" fn eight() -> c_int {
    8
}

/// What `call` answers, or `None` for one that is not offered.
fn answer(call: Option<unsafe extern "C" fn() -> c_int>) -> Option<c_int> {
    // SAFETY: the calls of these tests take nothing and touch nothing.
    call.map(|call| unsafe { call() })
}

/// The bytes of a text of these tests, which are all `static`.
fn words(text: Text) -> Option<&'static [u8]> {
    // SAFETY: made of a `&'static str`, or read as zero.
    unsafe { text.bytes() }
}

/// An entry that states these numbers and no table.
fn stating(major: u32, minor: u32, size: u32, align: u32) -> Entry<Early> {
    Entry {
        abi_major: major,
        abi_minor: minor,
        table_size: size,
        table_align: align,
        table: ptr::null(),
    }
}

const ALIGN: u32 = align_of::<Early>() as u32;

/// A table of the first shape with bytes that are no table's behind it.
#[repr(C)]
struct Fenced<T> {
    table: T,
    past: [usize; 4],
}

/// Turned red by a reader that takes the host's size for the library's: the fields the library does
/// not have are then read from what lies behind its table.
#[test]
fn a_field_past_a_smaller_table_reads_as_none() {
    let library = Fenced {
        table: Early {
            call: Some(seven),
            name: Text::from_static("early"),
        },
        past: [usize::MAX; 4],
    };
    let entry = Entry::<Late> {
        table: ptr::from_ref(&library).cast(),
        ..Entry::new(ptr::null())
    };
    let entry = Entry {
        table_size: FIRST,
        ..entry
    };
    assert_eq!(entry.compatibility(), Compatibility::Ok);
    // SAFETY: the gate passed, and the table is of the size stated.
    let read = unsafe { entry.read() };
    assert_eq!(answer(read.call), Some(7));
    assert_eq!(words(read.name), Some(&b"early"[..]));
    assert_eq!(answer(read.more), None);
    assert_eq!(words(read.note), None);
}

/// Turned red by a gate that asks for the host's own size, or by a reader that takes the library's
/// size for its own and writes past the table it makes.
#[test]
fn a_larger_table_is_read_as_far_as_the_host_knows() {
    let library = Late {
        call: Some(seven),
        name: Text::from_static("late"),
        more: Some(eight),
        note: Text::from_static("unread"),
    };
    let entry = Entry::<Early> {
        abi_major: MAJOR,
        abi_minor: MINOR,
        table_size: size_of::<Late>() as u32,
        table_align: ALIGN,
        table: ptr::from_ref(&library).cast(),
    };
    assert_eq!(entry.compatibility(), Compatibility::Ok);
    // SAFETY: the gate passed, and the table is of the size stated.
    let read = unsafe { entry.read() };
    assert_eq!(answer(read.call), Some(7));
    assert_eq!(words(read.name), Some(&b"late"[..]));
}

/// Turned red by an entry that states another table's numbers.
#[test]
fn a_library_built_against_this_host_is_read_whole() {
    static TABLE: Late = Late {
        call: Some(seven),
        name: Text::from_static("whole"),
        more: Some(eight),
        note: Text::NONE,
    };
    static ENTRY: Entry<Late> = Entry::new(&TABLE);
    assert_eq!(ENTRY.compatibility(), Compatibility::Ok);
    // SAFETY: the gate passed, and the table is a `static` of the type the entry was made of.
    let read = unsafe { ENTRY.read() };
    assert_eq!(answer(read.call), Some(7));
    assert_eq!(answer(read.more), Some(8));
    assert_eq!(words(read.name), Some(&b"whole"[..]));
    assert_eq!(words(read.note), None);
}

/// The first check that fails names the verdict, with both sides' numbers.
///
/// Turned red by the document's checks in another order, or by a verdict that names the host's
/// number as the library's.
#[test]
fn the_first_failing_check_names_the_verdict_with_both_numbers() {
    let (small, askew) = (FIRST - 1, ALIGN * 2);
    assert_eq!(
        stating(MAJOR + 1, MINOR + 1, small, askew).compatibility(),
        Compatibility::MajorMismatch {
            host: MAJOR,
            library: MAJOR + 1,
        }
    );
    assert_eq!(
        stating(MAJOR - 1, MINOR, FIRST, ALIGN).compatibility(),
        Compatibility::MajorMismatch {
            host: MAJOR,
            library: MAJOR - 1,
        }
    );
    assert_eq!(
        stating(MAJOR, MINOR + 1, small, askew).compatibility(),
        Compatibility::MinorTooNew {
            host: MINOR,
            library: MINOR + 1,
        }
    );
    assert_eq!(
        stating(MAJOR, MINOR, small, askew).compatibility(),
        Compatibility::TableTooSmall {
            first: FIRST,
            library: small,
        }
    );
    assert_eq!(
        stating(MAJOR, MINOR, FIRST, askew).compatibility(),
        Compatibility::AlignMismatch {
            host: ALIGN,
            library: askew,
        }
    );
    assert_eq!(
        stating(MAJOR, MINOR - 1, FIRST, ALIGN).compatibility(),
        Compatibility::Ok
    );
}

/// The generated rule over the edges of its integers: the major equal, the minor at most the host's,
/// the size at least the first shape's, the alignment equal.
#[test]
fn the_generated_rule_is_the_one_the_crate_states() {
    use generated::abi_gate_verdict as verdict;
    let edges = [0, 1, 2, u32::MAX - 1, u32::MAX];
    for host in edges {
        for library in edges {
            let of = |refused: bool, code: u8| if refused { code } else { 0 };
            assert_eq!(
                verdict(host, library, 0, 0, 8, 8, 8, 8),
                of(library != host, 1),
                "major {host} {library}"
            );
            assert_eq!(
                verdict(1, 1, host, library, 8, 8, 8, 8),
                of(library > host, 2),
                "minor {host} {library}"
            );
            assert_eq!(
                verdict(1, 1, 0, 0, host, library, 8, 8),
                of(library < host, 3),
                "size {host} {library}"
            );
            assert_eq!(
                verdict(1, 1, 0, 0, 8, 8, host, library),
                of(library != host, 4),
                "alignment {host} {library}"
            );
        }
    }
}

/// Turned red by bytes that are no UTF-8 read as a text, or by a stated one read as none.
#[test]
fn a_text_is_read_only_as_utf8() {
    let said = std::string::String::from("\u{ac12}");
    // SAFETY: what each names outlives the reading.
    unsafe {
        assert_eq!(Text::lend(&said).as_str(), Some("\u{ac12}"));
        assert_eq!(Text::lend("").as_str(), Some(""));
        assert_eq!(Text::NONE.as_str(), None);
        let cut = Text {
            ptr: said.as_ptr(),
            len: 2,
        };
        assert_eq!(cut.bytes(), Some(&said.as_bytes()[..2]));
        assert_eq!(cut.as_str(), None);
    }
}

/// Turned red by a text that is not stated read as an empty one, or the other way round.
#[test]
fn a_text_not_stated_is_not_an_empty_one() {
    assert_eq!(words(Text::NONE), None);
    assert_eq!(words(Text::from_static("")), Some(&b""[..]));
    assert_eq!(words(Text::from_static("a\0b")), Some(&b"a\0b"[..]));
}

unsafe extern "C" fn no_log(_ctx: *mut c_void, _level: u32, _text: Text) {}

/// A host's table of before this one had a log, with bytes that are no table's behind it.
#[repr(C)]
struct Bare {
    size: u32,
    ctx: *mut c_void,
}

/// Turned red by a library that reads its own size of a host's table: the call an older host lacks is
/// then what lies behind its table.
#[test]
fn a_call_an_older_host_lacks_reads_as_none() {
    let mut kept = 0_u8;
    let ctx = ptr::from_mut(&mut kept).cast::<c_void>();
    let host = Fenced {
        table: Bare {
            size: size_of::<Bare>() as u32,
            ctx,
        },
        past: [usize::MAX; 4],
    };
    // SAFETY: the bytes are a `HostTable`'s as far as `size` says.
    let read = unsafe { read_sized::<HostTable>(ptr::from_ref(&host).cast(), host.table.size) };
    assert_eq!(read.ctx, ctx);
    assert!(read.log.is_none());
}

/// A host's table later than this one: one field more, at the end.
#[repr(C)]
struct Richer {
    known: HostTable,
    more: usize,
}

/// Turned red by a library that refuses a host's table for being larger, or that writes past its own.
#[test]
fn a_later_hosts_table_is_read_as_far_as_the_library_knows() {
    let host = Richer {
        known: HostTable {
            size: size_of::<Richer>() as u32,
            ctx: ptr::null_mut(),
            log: Some(no_log),
        },
        more: usize::MAX,
    };
    assert_eq!(host.more, usize::MAX);
    // SAFETY: the bytes are a `HostTable`'s and one field more.
    let read = unsafe { read_sized::<HostTable>(ptr::from_ref(&host).cast(), host.known.size) };
    assert_eq!(read.size, size_of::<Richer>() as u32);
    assert!(read.log.is_some());
}

/// Two things are said to a sink, and its answer to the second reaches the call that says them.
///
/// Turned red by a `Sink` whose context does not come back as it was given.
#[test]
fn a_sink_hands_its_context_back_and_can_ask_for_no_more() {
    unsafe extern "C" fn take_two(ctx: *mut c_void, said: *const Line) -> c_int {
        // SAFETY: `ctx` is the count below, which outlives the call; the line is this call's.
        let (taken, said) = unsafe { (&mut *ctx.cast::<usize>(), &*said) };
        assert_eq!(words(said.key), None);
        assert_eq!(words(said.value), Some(&b"said"[..]));
        *taken += 1;
        if *taken < 2 {
            OK
        } else {
            ERR
        }
    }
    let mut taken = 0_usize;
    let sink = Sink {
        ctx: ptr::from_mut(&mut taken).cast(),
        say: take_two,
    };
    let line = Line {
        size: size_of::<Line>() as u32,
        key: Text::NONE,
        value: Text::from_static("said"),
    };
    for _ in 0..5 {
        // SAFETY: the sink above, on the thread that made it.
        if unsafe { (sink.say)(sink.ctx, &line) } != OK {
            break;
        }
    }
    assert_eq!(taken, 2);
}

/// A line of before it had a value, with bytes that are no line's behind it.
#[repr(C)]
struct KeyAlone {
    size: u32,
    key: Text,
}

/// Turned red by a record read by its reader's size and not its writer's.
#[test]
fn a_record_is_read_as_far_as_its_writer_says() {
    let written = Fenced {
        table: KeyAlone {
            size: size_of::<KeyAlone>() as u32,
            key: Text::from_static("key"),
        },
        past: [usize::MAX; 4],
    };
    // SAFETY: the bytes are a `Line`'s as far as `size` says.
    let read = unsafe { read_sized::<Line>(ptr::from_ref(&written).cast(), written.table.size) };
    assert_eq!(words(read.key), Some(&b"key"[..]));
    assert_eq!(words(read.value), None);
}
