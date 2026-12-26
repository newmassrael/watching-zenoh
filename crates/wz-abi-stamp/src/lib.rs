// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ABI stamp an artifact carries: its family, its revision and its layout arm, as one ELF
//! note a reader finds without running the artifact.
//!
//! # Why a note, and why this form
//!
//! A tool that describes an artifact for a device unlike its own host (`docs/target-build-contract.md`)
//! cannot call a door of it: an artifact compiled for another operating system does not run here.
//! The number a consumer needs has to be in the bytes. An ELF note is the form every ELF reader
//! already has a place for, it is not a symbol (so stripping a binary does not remove it, and an
//! executable does not have to export it), and it is a section of its own that a reader finds by
//! name.
//!
//! # What the note holds
//!
//! One JSON object, written once by [`stamp!`], in a fixed key order:
//!
//! ```text
//! {"schema":1,"family":"capi-pico","revision":1,"layout":{"multi_thread":true,"unstable_api":true}}
//! ```
//!
//! `schema` is the version of THIS format. `family` names which contract the number belongs to
//! (the pico C ABI, the zenoh-c drop-in, the session-node executable's argument and document
//! surface); a number means something only inside its family. `revision` is the family's one
//! integer. `layout` is the set of switches that move the C types a program allocates, so a
//! program is told when it links the arm it did not compile against. A family with no such switch
//! writes an empty object.
//!
//! The words (the family and each layout key) are ASCII `[a-z0-9_-]`: the writer does no
//! escaping, and a word outside that set is a compile error, not a stamp a reader cannot parse.
//!
//! # The facts note
//!
//! A second note, written by [`facts!`], carries what a build contains that a reader cannot learn by
//! running it: named lists of words, in the same alphabet. The executable puts the driver roles it
//! plays there, computed at compile time from its own role table, so a tool that describes it for
//! another operating system reads the list from the file and keeps no second copy of the table.
//!
//! ```text
//! {"schema":1,"lists":{"driver_roles":["publish","subscribe"]}}
//! ```
//!
//! # Reading it back
//!
//! [`read_facts`] reads the facts note out of an ELF file's bytes, for a Rust harness that must know
//! what a library it links was built as: the engine a C library runs its sessions on
//! ([`ENGINE_FACT`]), which two builds of one file name do not otherwise tell apart. It is the
//! format's Rust reader, kept beside its writer, as `scripts/lib/elf_facts.py` is the scripts'; like
//! that one it refuses a file it cannot read whole rather than answering that it has no note. No
//! artifact calls it, so it adds nothing to one.
//!
//! # Where it exists
//!
//! The note is emitted on the ELF targets of `wz_cdylib_build::SONAME_TARGET_OS`. Elsewhere
//! [`stamp!`] expands to nothing, and an artifact for such a target carries no stamp: the entry
//! of `docs/target-build-contract.md` does not target one.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

/// The version of the stamp's own format, written as `schema`.
pub const SCHEMA: u32 = 1;

/// The owner name of the notes as a literal, so that the sections' names, which an attribute
/// states, are built from the one spelling. A reader of the artifact reads it, so it is spelled in
/// the public namespace of wz's interfaces (`zext`).
#[doc(hidden)]
#[macro_export]
macro_rules! __note_owner {
    () => {
        "zext"
    };
}

/// The name of the section a note of the kind given lives in, as a literal a `link_section`
/// attribute takes: `.note.<owner>.abi` or `.note.<owner>.facts`.
#[doc(hidden)]
#[macro_export]
macro_rules! __note_section {
    (abi) => {
        concat!(".note.", $crate::__note_owner!(), ".abi")
    };
    (facts) => {
        concat!(".note.", $crate::__note_owner!(), ".facts")
    };
}

/// The owner name of the note, as ELF writes it: NUL included in `namesz`.
pub const NOTE_OWNER: &str = crate::__note_owner!();

/// The owner field of a note: the name, its NUL and the zeros that bring it to a multiple of four,
/// which an ELF note requires.
const OWNER_FIELD: usize = (NOTE_OWNER.len() + 1).div_ceil(4) * 4;

/// [`NOTE_OWNER`] laid out as [`OWNER_FIELD`] bytes.
const fn owner_field() -> [u8; OWNER_FIELD] {
    let mut field = [0u8; OWNER_FIELD];
    let owner = NOTE_OWNER.as_bytes();
    let mut i = 0;
    while i < owner.len() {
        field[i] = owner[i];
        i += 1;
    }
    field
}

/// The note type of an ABI stamp. A reader that finds another type under the owner
/// [`NOTE_OWNER`] skips it.
pub const NOTE_TYPE_ABI_STAMP: u32 = 1;

/// The section the note lives in.
pub const NOTE_SECTION: &str = crate::__note_section!(abi);

/// The note type of a facts note: what this build contains that a reader cannot learn by running
/// it, as named lists of words (the driver roles an executable plays).
pub const NOTE_TYPE_FACTS: u32 = 2;

/// The section the facts note lives in.
pub const FACTS_SECTION: &str = crate::__note_section!(facts);

/// What a word may be made of. The writer does no escaping, so this is what keeps the object
/// parseable.
const fn is_word_byte(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')
}

const fn check_word(word: &str) {
    let bytes = word.as_bytes();
    assert!(!bytes.is_empty(), "an ABI stamp word is empty");
    let mut i = 0;
    while i < bytes.len() {
        assert!(
            is_word_byte(bytes[i]),
            "an ABI stamp word is outside [a-z0-9_-]"
        );
        i += 1;
    }
}

/// Write `bytes` at `pos` into `buf`, ignoring what falls outside it, and return the buffer and
/// the position after. Run with an empty buffer, it counts.
const fn put<const N: usize>(mut buf: [u8; N], pos: usize, bytes: &[u8]) -> ([u8; N], usize) {
    let mut i = 0;
    while i < bytes.len() {
        if pos + i < N {
            buf[pos + i] = bytes[i];
        }
        i += 1;
    }
    (buf, pos + bytes.len())
}

/// Write `value` in decimal.
const fn put_u32<const N: usize>(buf: [u8; N], pos: usize, value: u32) -> ([u8; N], usize) {
    let mut digits = [0u8; 10];
    let mut count = 0;
    let mut rest = value;
    loop {
        digits[count] = b'0' + (rest % 10) as u8;
        count += 1;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    let mut out = [0u8; 10];
    let mut i = 0;
    while i < count {
        out[i] = digits[count - 1 - i];
        i += 1;
    }
    let (head, _) = out.split_at(count);
    put(buf, pos, head)
}

/// The JSON object, written into `buf` and counted: the returned position is its length whatever
/// the buffer's own.
const fn fill<const N: usize>(
    buf: [u8; N],
    family: &str,
    revision: u32,
    layout: &[(&str, bool)],
) -> ([u8; N], usize) {
    check_word(family);
    let (buf, pos) = put(buf, 0, b"{\"schema\":");
    let (buf, pos) = put_u32(buf, pos, SCHEMA);
    let (buf, pos) = put(buf, pos, b",\"family\":\"");
    let (buf, pos) = put(buf, pos, family.as_bytes());
    let (buf, pos) = put(buf, pos, b"\",\"revision\":");
    let (buf, pos) = put_u32(buf, pos, revision);
    let (mut buf, mut pos) = put(buf, pos, b",\"layout\":{");
    let mut i = 0;
    while i < layout.len() {
        check_word(layout[i].0);
        if i > 0 {
            (buf, pos) = put(buf, pos, b",");
        }
        (buf, pos) = put(buf, pos, b"\"");
        (buf, pos) = put(buf, pos, layout[i].0.as_bytes());
        (buf, pos) = put(buf, pos, b"\":");
        let value: &[u8] = if layout[i].1 { b"true" } else { b"false" };
        (buf, pos) = put(buf, pos, value);
        i += 1;
    }
    put(buf, pos, b"}}")
}

/// The length of the JSON object for these inputs, without the closing NUL.
pub const fn json_len(family: &str, revision: u32, layout: &[(&str, bool)]) -> usize {
    fill::<0>([], family, revision, layout).1
}

/// The facts object, written into `buf` and counted like [`fill`]: named lists of words, each
/// word and each name held to the same alphabet as the stamp's.
const fn fill_facts<const N: usize>(buf: [u8; N], lists: &[(&str, &[&str])]) -> ([u8; N], usize) {
    let (buf, pos) = put(buf, 0, b"{\"schema\":");
    let (buf, pos) = put_u32(buf, pos, SCHEMA);
    let (mut buf, mut pos) = put(buf, pos, b",\"lists\":{");
    let mut i = 0;
    while i < lists.len() {
        check_word(lists[i].0);
        if i > 0 {
            (buf, pos) = put(buf, pos, b",");
        }
        (buf, pos) = put(buf, pos, b"\"");
        (buf, pos) = put(buf, pos, lists[i].0.as_bytes());
        (buf, pos) = put(buf, pos, b"\":[");
        let words = lists[i].1;
        let mut j = 0;
        while j < words.len() {
            check_word(words[j]);
            if j > 0 {
                (buf, pos) = put(buf, pos, b",");
            }
            (buf, pos) = put(buf, pos, b"\"");
            (buf, pos) = put(buf, pos, words[j].as_bytes());
            (buf, pos) = put(buf, pos, b"\"");
            j += 1;
        }
        (buf, pos) = put(buf, pos, b"]");
        i += 1;
    }
    put(buf, pos, b"}}")
}

/// The length of the facts object for these lists, without the closing NUL.
pub const fn facts_len(lists: &[(&str, &[&str])]) -> usize {
    fill_facts::<0>([], lists).1
}

/// The size of the note's descriptor for a JSON object of `json_len` bytes: the object, one NUL,
/// and the padding that brings it to a multiple of four, which an ELF note requires.
pub const fn desc_size(json_len: usize) -> usize {
    (json_len + 1).div_ceil(4) * 4
}

/// One ELF note, laid out as the format has it: three words, the owner padded to a multiple of
/// four bytes and the descriptor padded to four.
///
/// `D` is the padded descriptor size; [`desc_size`] computes it from the object's length, and
/// [`stamp!`] is the one place that does.
#[repr(C, align(4))]
pub struct Note<const D: usize> {
    namesz: u32,
    descsz: u32,
    kind: u32,
    name: [u8; OWNER_FIELD],
    desc: [u8; D],
}

impl<const D: usize> Note<D> {
    /// The note for these inputs. `D` must be [`desc_size`] of the object's length, which a
    /// const assertion holds.
    pub const fn new(family: &str, revision: u32, layout: &[(&str, bool)]) -> Self {
        let len = json_len(family, revision, layout);
        assert!(
            D == desc_size(len),
            "a note's descriptor size is not the padded object size"
        );
        let (desc, _) = fill::<D>([0u8; D], family, revision, layout);
        Note {
            namesz: (NOTE_OWNER.len() + 1) as u32,
            descsz: (len + 1) as u32,
            kind: NOTE_TYPE_ABI_STAMP,
            name: owner_field(),
            desc,
        }
    }

    /// The facts note for these lists, which a const assertion holds `D` to the size of.
    pub const fn new_facts(lists: &[(&str, &[&str])]) -> Self {
        let len = facts_len(lists);
        assert!(
            D == desc_size(len),
            "a note's descriptor size is not the padded object size"
        );
        let (desc, _) = fill_facts::<D>([0u8; D], lists);
        Note {
            namesz: (NOTE_OWNER.len() + 1) as u32,
            descsz: (len + 1) as u32,
            kind: NOTE_TYPE_FACTS,
            name: owner_field(),
            desc,
        }
    }

    /// The JSON object the note carries.
    pub fn json(&self) -> &str {
        let len = self.descsz as usize - 1;
        core::str::from_utf8(&self.desc[..len]).unwrap_or("")
    }
}

/// Put an ABI stamp in this artifact.
///
/// ```ignore
/// wz_abi_stamp::stamp!(
///     family = "capi-pico",
///     revision = 1,
///     layout = [
///         ("multi_thread", cfg!(feature = "multi-thread")),
///         ("unstable_api", cfg!(feature = "unstable-api")),
///     ],
/// );
/// ```
///
/// Call it once, at module level, in the crate that is the artifact (the cdylib or the binary),
/// and not in a dependency: a note in a library the artifact links is kept or dropped by the
/// linker as that library is. `revision` and each layout value are constant expressions.
#[macro_export]
macro_rules! stamp {
    (
        family = $family:expr,
        revision = $revision:expr,
        layout = [ $( ($key:expr, $value:expr) ),* $(,)? ] $(,)?
    ) => {
        $crate::__on_elf! {
            const _: () = {
                const LAYOUT: &[(&str, bool)] = &[ $( ($key, $value) ),* ];
                const LEN: usize = $crate::json_len($family, $revision, LAYOUT);
                #[used]
                #[link_section = $crate::__note_section!(abi)]
                static ABI_STAMP: $crate::Note<{ $crate::desc_size(LEN) }> =
                    $crate::Note::new($family, $revision, LAYOUT);
            };
        }
    };
}

/// Put a facts note in this artifact: named lists of words that say what this build contains.
///
/// ```ignore
/// wz_abi_stamp::facts!(lists = [("driver_roles", &["publish", "subscribe"])]);
/// ```
///
/// Each list is a constant expression of type `&[&str]`, so a build can compute it from its own
/// tables (the roles whose feature is on). Call it once, in the artifact, like [`stamp!`].
#[macro_export]
macro_rules! facts {
    ( lists = [ $( ($name:expr, $words:expr) ),* $(,)? ] $(,)? ) => {
        $crate::__on_elf! {
            const _: () = {
                const LISTS: &[(&str, &[&str])] = &[ $( ($name, $words) ),* ];
                const LEN: usize = $crate::facts_len(LISTS);
                #[used]
                #[link_section = $crate::__note_section!(facts)]
                static BUILD_FACTS: $crate::Note<{ $crate::desc_size(LEN) }> =
                    $crate::Note::new_facts(LISTS);
            };
        }
    };
}

/// The facts list that names the engine a C library of wz runs its sessions on, one word of
/// [`ENGINE_TOKIO`] and [`ENGINE_COOP`]: what a harness that links a program to a library of one
/// engine reads to refuse a library of the other, which is built under the same file name.
pub const ENGINE_FACT: &str = "engine";

/// The tokio engine's word in [`ENGINE_FACT`], as `scripts/lib/wz_config.py`
/// (`statement_engine`) names the engine of the ABIs other than pico's.
pub const ENGINE_TOKIO: &str = "tokio";

/// The cooperative engine's word in [`ENGINE_FACT`], named as [`ENGINE_TOKIO`] is.
pub const ENGINE_COOP: &str = "coop";

/// The facts list that names what a C library of wz does BEYOND the upstream preset it is a
/// drop-in for, where that changes what a program of the preset observes on the wire: one word
/// for each such behaviour the build has, none for a build that keeps the preset's contract. A
/// harness that holds a program to the preset reads it to tell a behaviour the build added from a
/// departure, and to expect the preset's own behaviour where the word is absent.
pub const BEYOND_PRESET_FACT: &str = "beyond_preset";

/// The word in [`BEYOND_PRESET_FACT`] for a session that answers a peer's `Interest` on a
/// unicast face (its current declarations and `DeclareFinal`, and later ones for a future
/// Interest), which zenoh-pico's unicast session does not do. A peer that declares a publisher
/// opens its write filter only on such an answer when the subscription is a wildcard.
pub const BEYOND_PRESET_INTEREST_ANSWER: &str = "interest-answer";

/// Why the bytes of a file were not read back as an ELF file with a facts note [`facts!`] wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The bytes do not begin with an ELF header of a class and a byte order the format has.
    NotElf,
    /// A header, a section or a note points outside the bytes or overruns what holds it, the
    /// facts section is not a note, or it holds two facts notes.
    Malformed,
    /// The facts note's object is not of the form [`facts!`] writes.
    NotFacts,
}

/// The facts note of the ELF file `elf`, read from its section headers, which a stripped file
/// keeps: `Ok(None)` for a file with no facts section, which is a file built without the note.
/// A file the reader cannot read whole is refused, never answered as one with no note: a damaged
/// artifact must not pass for one that carries none. Zero bytes from the end of a note to the end
/// of the section are padding the toolchain laid there, and are not read as a note.
pub fn read_facts(elf: &[u8]) -> Result<Option<Facts<'_>>, ReadError> {
    let file = Elf::of(elf)?;
    let Some(section) = file.section(FACTS_SECTION)? else {
        return Ok(None);
    };
    let mut found = None;
    let mut at = 0;
    while at < section.len() {
        // AddressSanitizer appends a zeroed redzone to the note's static, up to a multiple of 32
        // bytes, which need not be a whole number of note headers.
        if section[at..].iter().all(|&byte| byte == 0) {
            break;
        }
        let name_size = file.u32_in(section, at)? as usize;
        let desc_size = file.u32_in(section, at + 4)? as usize;
        let kind = file.u32_in(section, at + 8)?;
        // The owner and the descriptor each start on four bytes, as the format lays a note out.
        let name_at = at + 12;
        let name_end = name_at.checked_add(name_size).ok_or(ReadError::Malformed)?;
        let desc_at = name_end
            .checked_next_multiple_of(4)
            .ok_or(ReadError::Malformed)?;
        let desc_end = desc_at.checked_add(desc_size).ok_or(ReadError::Malformed)?;
        let desc = section.get(desc_at..desc_end).ok_or(ReadError::Malformed)?;
        // In bounds: the owner ends before the descriptor starts.
        let name = &section[name_at..name_end];
        if name.strip_suffix(&[0]) == Some(NOTE_OWNER.as_bytes()) && kind == NOTE_TYPE_FACTS {
            if found.is_some() {
                return Err(ReadError::Malformed);
            }
            found = Some(desc);
        }
        at = desc_end
            .checked_next_multiple_of(4)
            .ok_or(ReadError::Malformed)?;
    }
    let Some(desc) = found else {
        return Ok(None);
    };
    // The descriptor is the object and its NUL.
    let object = desc
        .strip_suffix(&[0])
        .and_then(|object| core::str::from_utf8(object).ok())
        .ok_or(ReadError::NotFacts)?;
    Facts::of(object).map(Some).ok_or(ReadError::NotFacts)
}

/// The named lists of a facts note, read back as [`facts!`] wrote them.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// The body of the `lists` object, every entry and word of it read once when it was made.
    lists: &'a str,
}

impl<'a> Facts<'a> {
    /// The lists of `object`, or `None` for an object not of the form [`fill_facts`] writes.
    fn of(object: &'a str) -> Option<Self> {
        let rest = object.strip_prefix("{\"schema\":")?;
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        if rest[..digits].parse::<u32>().ok()? != SCHEMA {
            return None;
        }
        let lists = rest[digits..]
            .strip_prefix(",\"lists\":{")?
            .strip_suffix("}}")?;
        lists_read_whole(lists).then_some(Facts { lists })
    }

    /// The words of the list `name`, or `None` when the note has no list of that name.
    pub fn list(&self, name: &str) -> Option<Words<'a>> {
        let mut rest = self.lists;
        loop {
            let (found, words, after) = entry(rest)?;
            if found == name {
                return Some(Words { rest: words });
            }
            rest = after.strip_prefix(',')?;
        }
    }
}

/// The words of one list of a facts note, in the order the note holds them.
#[derive(Clone, Debug)]
pub struct Words<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Words<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let (word, rest) = quoted(self.rest)?;
        self.rest = rest.strip_prefix(',').unwrap_or(rest);
        Some(word)
    }
}

/// A word in quotes at the start of `s`, and what follows its closing quote.
fn quoted(s: &str) -> Option<(&str, &str)> {
    let s = s.strip_prefix('"')?;
    let end = s.find('"')?;
    let word = &s[..end];
    (!word.is_empty() && word.bytes().all(is_word_byte)).then_some((word, &s[end + 1..]))
}

/// The entry `"name":["word",...]` at the start of `s`: its name, the words between its brackets
/// and what follows it. A word holds no bracket, so the first closing one ends the list.
fn entry(s: &str) -> Option<(&str, &str, &str)> {
    let (name, rest) = quoted(s)?;
    let rest = rest.strip_prefix(":[")?;
    let end = rest.find(']')?;
    Some((name, &rest[..end], &rest[end + 1..]))
}

/// Whether `items` is empty or items `read` takes whole, each after the first behind a comma.
fn comma_list(mut items: &str, read: impl Fn(&str) -> Option<&str>) -> bool {
    if items.is_empty() {
        return true;
    }
    loop {
        let Some(rest) = read(items) else {
            return false;
        };
        if rest.is_empty() {
            return true;
        }
        let Some(rest) = rest.strip_prefix(',') else {
            return false;
        };
        items = rest;
    }
}

/// Whether the body of a `lists` object is entries of words, every one of the note's alphabet.
fn lists_read_whole(lists: &str) -> bool {
    comma_list(lists, |s| {
        let (_, words, rest) = entry(s)?;
        comma_list(words, |w| quoted(w).map(|(_, rest)| rest)).then_some(rest)
    })
}

/// An ELF file's bytes, with the class and the byte order its header states.
struct Elf<'a> {
    bytes: &'a [u8],
    /// ELF64 (`ELFCLASS64`) rather than ELF32.
    wide: bool,
    /// Big-endian (`ELFDATA2MSB`) rather than little-endian.
    big: bool,
}

impl<'a> Elf<'a> {
    /// The `sh_type` of a note section.
    const SHT_NOTE: u32 = 7;
    /// The `e_shstrndx` that says the index is in section 0's `sh_link`.
    const SHN_XINDEX: usize = 0xffff;

    fn of(bytes: &'a [u8]) -> Result<Self, ReadError> {
        if bytes.get(..4) != Some(b"\x7fELF".as_slice()) {
            return Err(ReadError::NotElf);
        }
        let wide = match bytes.get(4) {
            Some(1) => false,
            Some(2) => true,
            _ => return Err(ReadError::NotElf),
        };
        let big = match bytes.get(5) {
            Some(1) => false,
            Some(2) => true,
            _ => return Err(ReadError::NotElf),
        };
        Ok(Elf { bytes, wide, big })
    }

    /// The unsigned integer of `width` bytes at `at` in `bytes`, in the file's byte order.
    fn uint_in(&self, bytes: &[u8], at: usize, width: usize) -> Result<u64, ReadError> {
        let field = at
            .checked_add(width)
            .and_then(|end| bytes.get(at..end))
            .ok_or(ReadError::Malformed)?;
        let gather = |value: u64, byte: &u8| (value << 8) | u64::from(*byte);
        Ok(if self.big {
            field.iter().fold(0, gather)
        } else {
            field.iter().rev().fold(0, gather)
        })
    }

    fn u32_in(&self, bytes: &[u8], at: usize) -> Result<u32, ReadError> {
        u32::try_from(self.uint_in(bytes, at, 4)?).map_err(|_| ReadError::Malformed)
    }

    /// A field of the file: two or four bytes, or an address or offset, whose width is the class's.
    fn field(&self, at: usize, width: usize) -> Result<usize, ReadError> {
        let value = self.uint_in(self.bytes, at, width)?;
        usize::try_from(value).map_err(|_| ReadError::Malformed)
    }

    fn word(&self, at: usize) -> Result<usize, ReadError> {
        self.field(at, if self.wide { 8 } else { 4 })
    }

    /// The bytes of the section whose header lies at `header`.
    fn contents(&self, header: usize) -> Result<&'a [u8], ReadError> {
        let (offset_at, size_at) = if self.wide {
            (0x18, 0x20)
        } else {
            (0x10, 0x14)
        };
        let offset = self.word(header + offset_at)?;
        let size = self.word(header + size_at)?;
        offset
            .checked_add(size)
            .and_then(|end| self.bytes.get(offset..end))
            .ok_or(ReadError::Malformed)
    }

    /// The bytes of the note section `name`, or `None` when the file has no section of that name.
    fn section(&self, name: &str) -> Result<Option<&'a [u8]>, ReadError> {
        let (shoff_at, entsize_at, shnum_at, shstrndx_at) = if self.wide {
            (0x28, 0x3a, 0x3c, 0x3e)
        } else {
            (0x20, 0x2e, 0x30, 0x32)
        };
        let shoff = self.word(shoff_at)?;
        if shoff == 0 {
            return Ok(None);
        }
        let entsize = self.field(entsize_at, 2)?;
        let least = if self.wide { 0x40 } else { 0x28 };
        if entsize < least {
            return Err(ReadError::Malformed);
        }
        let header = |index: usize| {
            index
                .checked_mul(entsize)
                .and_then(|from| from.checked_add(shoff))
                .ok_or(ReadError::Malformed)
        };
        // Section 0 holds the count and the string table's index when the header's fields cannot.
        let (size_at, link_at) = if self.wide {
            (0x20, 0x28)
        } else {
            (0x14, 0x18)
        };
        let mut count = self.field(shnum_at, 2)?;
        if count == 0 {
            count = self.word(header(0)? + size_at)?;
        }
        let mut names_index = self.field(shstrndx_at, 2)?;
        if names_index == Self::SHN_XINDEX {
            names_index = self.field(header(0)? + link_at, 4)?;
        }
        if names_index >= count {
            return Err(ReadError::Malformed);
        }
        let names = self.contents(header(names_index)?)?;
        for index in 0..count {
            let at = header(index)?;
            let name_at = self.field(at, 4)?;
            let rest = names.get(name_at..).ok_or(ReadError::Malformed)?;
            let end = rest
                .iter()
                .position(|&byte| byte == 0)
                .ok_or(ReadError::Malformed)?;
            let found = &rest[..end];
            if found != name.as_bytes() {
                continue;
            }
            if self.u32_in(self.bytes, at + 4)? != Self::SHT_NOTE {
                return Err(ReadError::Malformed);
            }
            return self.contents(at).map(Some);
        }
        Ok(None)
    }
}

/// The items it wraps, on the ELF targets only: the one place that list is written.
#[doc(hidden)]
#[macro_export]
macro_rules! __on_elf {
    ( $( $item:item )* ) => {
        $(
            #[cfg(any(
                target_os = "android",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "fuchsia",
                target_os = "haiku",
                target_os = "illumos",
                target_os = "linux",
                target_os = "netbsd",
                target_os = "nto",
                target_os = "openbsd",
                target_os = "redox",
                target_os = "solaris",
            ))]
            $item
        )*
    };
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn the_object_is_the_documented_one() {
        const LAYOUT: &[(&str, bool)] = &[("multi_thread", true), ("local_subscriber", false)];
        const LEN: usize = json_len("capi-pico", 12, LAYOUT);
        let note = Note::<{ desc_size(LEN) }>::new("capi-pico", 12, LAYOUT);
        assert_eq!(
            note.json(),
            r#"{"schema":1,"family":"capi-pico","revision":12,"layout":{"multi_thread":true,"local_subscriber":false}}"#
        );
    }

    #[test]
    fn a_family_with_no_layout_writes_an_empty_object() {
        const LEN: usize = json_len("ap-demo-surface", 1, &[]);
        let note = Note::<{ desc_size(LEN) }>::new("ap-demo-surface", 1, &[]);
        assert_eq!(
            note.json(),
            r#"{"schema":1,"family":"ap-demo-surface","revision":1,"layout":{}}"#
        );
    }

    // The literals are what a reader of an artifact matches, so the test states them rather than
    // deriving them from the items it checks.
    #[test]
    fn the_notes_are_owned_and_placed_under_the_zext_name() {
        assert_eq!(NOTE_OWNER, "zext");
        assert_eq!(NOTE_SECTION, ".note.zext.abi");
        assert_eq!(FACTS_SECTION, ".note.zext.facts");
        const LEN: usize = json_len("capi-c", 6, &[]);
        let note = Note::<{ desc_size(LEN) }>::new("capi-c", 6, &[]);
        assert_eq!(note.namesz, 5);
        assert_eq!(note.name, *b"zext\0\0\0\0");
        const FACTS: usize = facts_len(&[]);
        let facts = Note::<{ desc_size(FACTS) }>::new_facts(&[]);
        assert_eq!(facts.name, note.name);
    }

    #[test]
    fn the_descriptor_is_padded_to_four_and_the_sizes_say_so() {
        assert_eq!(desc_size(0), 4);
        assert_eq!(desc_size(3), 4);
        assert_eq!(desc_size(4), 8);
        const LEN: usize = json_len("capi-c", 6, &[]);
        let note = Note::<{ desc_size(LEN) }>::new("capi-c", 6, &[]);
        assert_eq!(note.descsz as usize, LEN + 1);
        assert_eq!(note.namesz as usize, NOTE_OWNER.len() + 1);
        assert_eq!(note.kind, NOTE_TYPE_ABI_STAMP);
        assert_eq!(core::mem::size_of_val(&note) % 4, 0);
        assert_eq!(core::mem::align_of_val(&note), 4);
    }

    #[test]
    fn the_largest_revision_renders_in_ten_digits() {
        const LEN: usize = json_len("capi-c", u32::MAX, &[]);
        let note = Note::<{ desc_size(LEN) }>::new("capi-c", u32::MAX, &[]);
        assert!(note.json().contains("\"revision\":4294967295,"));
        const ZERO: usize = json_len("capi-c", 0, &[]);
        let zero = Note::<{ desc_size(ZERO) }>::new("capi-c", 0, &[]);
        assert!(zero.json().contains("\"revision\":0,"));
    }

    #[test]
    fn the_macro_leaves_a_note_in_the_test_binary() {
        stamp!(
            family = "stamp-test",
            revision = 7,
            layout = [("flag", true)]
        );
    }

    #[test]
    fn a_facts_note_lists_words_by_name() {
        const LISTS: &[(&str, &[&str])] =
            &[("driver_roles", &["publish", "subscribe"]), ("empty", &[])];
        const LEN: usize = facts_len(LISTS);
        let note = Note::<{ desc_size(LEN) }>::new_facts(LISTS);
        assert_eq!(
            note.json(),
            r#"{"schema":1,"lists":{"driver_roles":["publish","subscribe"],"empty":[]}}"#
        );
        assert_eq!(note.kind, NOTE_TYPE_FACTS);
        assert_eq!(note.descsz as usize, LEN + 1);
    }

    #[test]
    fn a_facts_note_with_no_list_writes_an_empty_object() {
        const LEN: usize = facts_len(&[]);
        let note = Note::<{ desc_size(LEN) }>::new_facts(&[]);
        assert_eq!(note.json(), r#"{"schema":1,"lists":{}}"#);
    }

    #[test]
    fn the_facts_macro_leaves_a_note_in_the_test_binary() {
        facts!(lists = [("roles", &["a", "b-c"])]);
    }

    /// A field of `width` bytes written at `at`, in byte order `big`.
    fn put(buf: &mut [u8], at: usize, value: u64, width: usize, big: bool) {
        let bytes = value.to_be_bytes();
        let field = &bytes[8 - width..];
        for (i, byte) in field.iter().enumerate() {
            let place = if big { at + i } else { at + width - 1 - i };
            buf[place] = *byte;
        }
    }

    /// A note laid out as the format has it, in byte order `big`.
    fn note_bytes(big: bool, owner: &[u8], kind: u32, desc: &[u8]) -> std::vec::Vec<u8> {
        let mut out = std::vec![0u8; 12];
        put(&mut out, 0, owner.len() as u64, 4, big);
        put(&mut out, 4, desc.len() as u64, 4, big);
        put(&mut out, 8, u64::from(kind), 4, big);
        out.extend_from_slice(owner);
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend_from_slice(desc);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    /// [`NOTE_OWNER`] and its NUL, as a note's `namesz` counts it.
    fn owner() -> std::vec::Vec<u8> {
        let mut owner = std::vec::Vec::from(NOTE_OWNER.as_bytes());
        owner.push(0);
        owner
    }

    /// A facts note of `object`, its descriptor the object and its NUL.
    fn facts_note(big: bool, object: &str) -> std::vec::Vec<u8> {
        let mut desc = std::vec::Vec::from(object.as_bytes());
        desc.push(0);
        note_bytes(big, &owner(), NOTE_TYPE_FACTS, &desc)
    }

    /// The `sh_type` of a section of plain bytes.
    const SHT_PROGBITS: u32 = 1;

    /// An ELF file of class `wide` and byte order `big` holding `sections` (name, type, bytes)
    /// after the null section, the section names last.
    fn elf(wide: bool, big: bool, sections: &[(&str, u32, &[u8])]) -> std::vec::Vec<u8> {
        let (header_size, entsize) = if wide { (64, 64) } else { (52, 40) };
        let word = if wide { 8 } else { 4 };
        let mut names = std::vec![0u8];
        let mut name_at = std::vec::Vec::new();
        for (name, _, _) in sections {
            name_at.push(names.len());
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
        let names_name = names.len();
        names.extend_from_slice(b".shstrtab\0");
        let mut out = std::vec![0u8; header_size];
        let mut placed = std::vec::Vec::new();
        for (_, _, bytes) in sections {
            placed.push((out.len(), bytes.len()));
            out.extend_from_slice(bytes);
        }
        let names_offset = out.len();
        out.extend_from_slice(&names);
        out.resize(out.len().next_multiple_of(8), 0);
        let shoff = out.len();
        let mut rows = std::vec![(0, 0, 0, 0)];
        for (i, (_, kind, _)) in sections.iter().enumerate() {
            rows.push((name_at[i], *kind, placed[i].0, placed[i].1));
        }
        rows.push((names_name, 3, names_offset, names.len()));
        let (offset_at, size_at) = if wide { (0x18, 0x20) } else { (0x10, 0x14) };
        for (name, kind, offset, size) in &rows {
            let at = out.len();
            out.resize(at + entsize, 0);
            put(&mut out, at, *name as u64, 4, big);
            put(&mut out, at + 4, u64::from(*kind), 4, big);
            put(&mut out, at + offset_at, *offset as u64, word, big);
            put(&mut out, at + size_at, *size as u64, word, big);
        }
        out[..4].copy_from_slice(b"\x7fELF");
        out[4] = if wide { 2 } else { 1 };
        out[5] = if big { 2 } else { 1 };
        out[6] = 1;
        let (shoff_at, entsize_at) = if wide { (0x28, 0x3a) } else { (0x20, 0x2e) };
        put(&mut out, shoff_at, shoff as u64, word, big);
        put(&mut out, entsize_at, entsize as u64, 2, big);
        put(&mut out, entsize_at + 2, rows.len() as u64, 2, big);
        put(&mut out, entsize_at + 4, (rows.len() - 1) as u64, 2, big);
        out
    }

    /// The words of list `name` of `facts`, or `None` when it has no such list.
    fn words_of<'a>(facts: &Facts<'a>, name: &str) -> Option<std::vec::Vec<&'a str>> {
        facts.list(name).map(Iterator::collect)
    }

    /// The object the facts macro writes is read back, list by list, from a file of either class
    /// and either byte order, past a note of another owner in the same section. Turned red by a
    /// reader that reads one class's or one byte order's offsets for both, or stops at the first
    /// note.
    #[test]
    fn a_facts_note_reads_back_from_either_class_and_byte_order() {
        const LISTS: &[(&str, &[&str])] = &[
            ("roles", &["a", "b-c"]),
            (ENGINE_FACT, &[ENGINE_COOP]),
            ("none", &[]),
        ];
        const LEN: usize = facts_len(LISTS);
        let written = Note::<{ desc_size(LEN) }>::new_facts(LISTS);
        for (wide, big) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut section = note_bytes(big, b"GNU\0", 3, &[1, 2, 3, 4]);
            section.extend(facts_note(big, written.json()));
            let file = elf(
                wide,
                big,
                &[
                    (NOTE_SECTION, Elf::SHT_NOTE, b"".as_slice()),
                    (FACTS_SECTION, Elf::SHT_NOTE, section.as_slice()),
                ],
            );
            let facts = read_facts(&file)
                .expect("a well-formed file reads")
                .expect("the file carries the note");
            assert_eq!(words_of(&facts, "roles"), Some(std::vec!["a", "b-c"]));
            assert_eq!(words_of(&facts, ENGINE_FACT), Some(std::vec![ENGINE_COOP]));
            assert_eq!(words_of(&facts, "none"), Some(std::vec![]));
            assert_eq!(words_of(&facts, "absent"), None, "wide {wide}, big {big}");
        }
    }

    /// CONTROL: a file with no facts section, or with no section headers at all, carries no
    /// note, and says so rather than refusing.
    #[test]
    fn a_file_without_the_facts_section_has_no_facts() {
        let file = elf(
            true,
            false,
            &[(NOTE_SECTION, Elf::SHT_NOTE, b"".as_slice())],
        );
        assert_eq!(read_facts(&file).map(|f| f.is_some()), Ok(false));
        let mut bare = elf(true, false, &[]);
        put(&mut bare, 0x28, 0, 8, false);
        assert_eq!(read_facts(&bare).map(|f| f.is_some()), Ok(false));
    }

    /// What is not an ELF file, a file cut short, a facts section that is not a note, two facts
    /// notes and a note that overruns its section are each refused, never answered as a file with
    /// no note. Turned red by a reader that returns `None` where it could not read.
    #[test]
    fn a_file_the_reader_cannot_read_whole_is_refused() {
        let note = facts_note(false, r#"{"schema":1,"lists":{"engine":["tokio"]}}"#);
        let good = elf(
            true,
            false,
            &[(FACTS_SECTION, Elf::SHT_NOTE, note.as_slice())],
        );
        assert!(
            matches!(read_facts(&good), Ok(Some(_))),
            "CONTROL: the file reads"
        );

        assert_eq!(read_facts(b"not an elf").err(), Some(ReadError::NotElf));
        let mut class = good.clone();
        class[4] = 3;
        assert_eq!(read_facts(&class).err(), Some(ReadError::NotElf));
        assert_eq!(
            read_facts(&good[..good.len() - 48]).err(),
            Some(ReadError::Malformed)
        );
        let plain = elf(
            true,
            false,
            &[(FACTS_SECTION, SHT_PROGBITS, note.as_slice())],
        );
        assert_eq!(read_facts(&plain).err(), Some(ReadError::Malformed));
        let mut twice = note.clone();
        twice.extend_from_slice(&note);
        let two = elf(
            true,
            false,
            &[(FACTS_SECTION, Elf::SHT_NOTE, twice.as_slice())],
        );
        assert_eq!(read_facts(&two).err(), Some(ReadError::Malformed));
        let mut overrun = note;
        put(&mut overrun, 4, 4096, 4, false);
        let long = elf(
            true,
            false,
            &[(FACTS_SECTION, Elf::SHT_NOTE, overrun.as_slice())],
        );
        assert_eq!(read_facts(&long).err(), Some(ReadError::Malformed));
    }

    /// The facts note reads back from a section padded after it with zeros of any length a note
    /// ends on, as an AddressSanitizer build pads it, in either class; a tail that is not all zeros
    /// is still refused. Turned red by a reader that reads a zero tail as a note cut short.
    #[test]
    fn a_facts_note_followed_by_zero_padding_reads() {
        let note = facts_note(false, r#"{"schema":1,"lists":{"engine":["coop"]}}"#);
        for wide in [false, true] {
            for tail in [4, 8, 12, 32, 44] {
                let mut section = note.clone();
                section.resize(section.len() + tail, 0);
                let file = elf(
                    wide,
                    false,
                    &[(FACTS_SECTION, Elf::SHT_NOTE, section.as_slice())],
                );
                let facts = read_facts(&file)
                    .expect("a padded section reads")
                    .expect("the padded section carries the note");
                assert_eq!(
                    words_of(&facts, ENGINE_FACT),
                    Some(std::vec![ENGINE_COOP]),
                    "wide {wide}, tail {tail}"
                );
            }
        }
        let mut stray = note;
        stray.extend_from_slice(&[0, 0, 0, 1]);
        let file = elf(
            true,
            false,
            &[(FACTS_SECTION, Elf::SHT_NOTE, stray.as_slice())],
        );
        assert_eq!(read_facts(&file).err(), Some(ReadError::Malformed));
    }

    /// An object that is not of the facts form (the stamp's, a word out of the alphabet, a
    /// descriptor with no NUL, another schema) is refused as such.
    #[test]
    fn a_note_not_of_the_facts_form_is_refused() {
        let refused = |desc: &[u8]| {
            let note = note_bytes(false, &owner(), NOTE_TYPE_FACTS, desc);
            read_facts(&elf(
                false,
                false,
                &[(FACTS_SECTION, Elf::SHT_NOTE, note.as_slice())],
            ))
            .err()
        };
        let stamp: &[u8] =
            b"{\"schema\":1,\"family\":\"capi-pico\",\"revision\":6,\"layout\":{}}\0";
        assert_eq!(refused(stamp), Some(ReadError::NotFacts));
        let upper: &[u8] = b"{\"schema\":1,\"lists\":{\"engine\":[\"Coop\"]}}\0";
        assert_eq!(refused(upper), Some(ReadError::NotFacts));
        let unended: &[u8] = b"{\"schema\":1,\"lists\":{}}";
        assert_eq!(refused(unended), Some(ReadError::NotFacts));
        let later: &[u8] = b"{\"schema\":2,\"lists\":{}}\0";
        assert_eq!(refused(later), Some(ReadError::NotFacts));
        let unclosed: &[u8] = b"{\"schema\":1,\"lists\":{\"engine\":[\"coop\"}}\0";
        assert_eq!(refused(unclosed), Some(ReadError::NotFacts));
        let ok: &[u8] = b"{\"schema\":1,\"lists\":{}}\0";
        assert_eq!(refused(ok), None, "CONTROL: an empty facts object reads");
    }
}
