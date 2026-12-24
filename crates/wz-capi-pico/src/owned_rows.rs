// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The registry of the doors of every owned type, which the gravestone test walks: one row a door,
//! entered before `main` by the door itself (`crate::abi::owned_row!`, in the body of each null,
//! check, take and drop), and one row a type beside its facts (`crate::abi::impl_type_facts!`),
//! so a type a family makes is walked without a line of the test naming it, and a type whose drop
//! or null enters no row is named. What the build provides names the types that must be walked:
//! every type a zenoh-pico library of the build's configuration defines, or zext.h declares, a
//! null or a check of has that door here. A test build's alone: the library has no registry.
//!
//! The rule every row is held to, zenoh-pico's
//! (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @ `*obj = src->_this;`): a null writes the gravestone, every byte zero; a move leaves its
//! source a gravestone and a move of a gravestone moves a gravestone; a drop of a gravestone lets
//! nothing go; the value the move carried is let go of once by its drop; and the check says a
//! gravestone holds nothing and a live value holds one.
//! The test makes the value up (no release could take it), so the one drop body counts the release
//! it would run instead of running it, on the thread that asks ([`releases`]).

use core::cell::Cell;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::abi::TypeFacts;

/// One door of one owned type, or the type itself.
pub(crate) struct Row {
    /// The owned type, as its family names it.
    ty: &'static str,
    /// The facts the rule's bodies read of the type.
    facts: fn() -> TypeFacts,
    door: Door,
    /// What writes a live value of the type into a zeroed block, for a type whose doors read the
    /// value before the rule's body does (an encoding's drop reads its id); `None` for a type any
    /// bytes make a live value of.
    live: Option<unsafe fn(*mut u8)>,
    /// The row entered before this one.
    next: AtomicPtr<Row>,
}

/// What a row names, a door by its C name first.
#[derive(Clone, Copy)]
pub(crate) enum Door {
    /// The type's facts, entered by the family that made them: a type the registry knows of
    /// whether or not a door of it is entered.
    Facts,
    /// Moves the value of the second block into the first (pico `z_*_take`).
    Take(&'static str, fn(*mut u8, *mut u8)),
    /// Lets the value of the block go (pico `z_*_drop`, `z_undeclare_*`).
    Drop(&'static str, fn(*mut u8)),
    /// Writes the gravestone into the block (pico `z_internal_*_null`).
    Null(&'static str, fn(*mut u8)),
    /// Whether the block holds a value (pico `z_internal_*_check`).
    Check(&'static str, fn(*const u8) -> bool),
}

impl Row {
    /// The row of `door` of the type `ty`.
    pub(crate) const fn new(
        ty: &'static str,
        facts: fn() -> TypeFacts,
        door: Door,
        live: Option<unsafe fn(*mut u8)>,
    ) -> Self {
        Self {
            ty,
            facts,
            door,
            live,
            next: AtomicPtr::new(ptr::null_mut()),
        }
    }
}

/// The row entered last.
static HEAD: AtomicPtr<Row> = AtomicPtr::new(ptr::null_mut());

/// Enter `row`: run once for each row, by the loader, before `main`.
pub(crate) fn enter(row: &'static Row) {
    let at = ptr::from_ref(row).cast_mut();
    let mut head = HEAD.load(Ordering::Acquire);
    loop {
        row.next.store(head, Ordering::Relaxed);
        match HEAD.compare_exchange_weak(head, at, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(seen) => head = seen,
        }
    }
}

/// Every row entered.
fn rows() -> impl Iterator<Item = &'static Row> {
    let mut at = HEAD.load(Ordering::Acquire);
    core::iter::from_fn(move || {
        // SAFETY: every pointer in the list is a `static` row `enter` was handed.
        let row = unsafe { at.as_ref() }?;
        at = row.next.load(Ordering::Acquire);
        Some(row)
    })
}

std::thread_local! {
    /// The releases the one drop body counted instead of running, on a thread inside [`releases`].
    static COUNTED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Whether the release the one drop body is about to run is counted instead of run: `true` on a
/// thread inside [`releases`], whose blocks hold values the test made up, unless `made_up` says the
/// block holds none: a gravestone whose type's release the library runs, as it passes over the
/// parts it finds null (`crate::abi::Live::Parts`), and which is then run. `made_up` is asked on
/// such a thread alone, whose blocks are written whole.
pub(crate) fn counted_instead(made_up: impl FnOnce() -> bool) -> bool {
    COUNTED.with(|counted| match counted.get() {
        Some(seen) if made_up() => {
            counted.set(Some(seen + 1));
            true
        }
        _ => false,
    })
}

/// The releases `run` asks of the one drop body, counted and not run.
fn releases(run: impl FnOnce()) -> usize {
    COUNTED.with(|counted| counted.set(Some(0)));
    run();
    COUNTED.with(Cell::take).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    /// A take door: its C name and its call.
    type TakeDoor = (&'static str, fn(*mut u8, *mut u8));

    /// A drop door: its C name and its call.
    type DropDoor = (&'static str, fn(*mut u8));

    /// A null door: its C name and its call.
    type NullDoor = (&'static str, fn(*mut u8));

    /// A check door: its C name and its call.
    type CheckDoor = (&'static str, fn(*const u8) -> bool);

    /// The doors of one owned type the registry holds.
    struct Doors {
        facts: fn() -> TypeFacts,
        live: Option<unsafe fn(*mut u8)>,
        takes: Vec<TakeDoor>,
        drops: Vec<DropDoor>,
        nulls: Vec<NullDoor>,
        checks: Vec<CheckDoor>,
    }

    /// The type a row names, the last segment of the path its family wrote.
    fn type_name(ty: &str) -> String {
        let last = ty.rsplit("::").next().unwrap_or(ty);
        last.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// The rows by the type they name.
    fn doors() -> BTreeMap<String, Doors> {
        let mut doors = BTreeMap::new();
        for row in rows() {
            let entry = doors.entry(type_name(row.ty)).or_insert_with(|| Doors {
                facts: row.facts,
                live: None,
                takes: Vec::new(),
                drops: Vec::new(),
                nulls: Vec::new(),
                checks: Vec::new(),
            });
            entry.live = entry.live.or(row.live);
            match row.door {
                Door::Facts => {}
                Door::Take(name, run) => entry.takes.push((name, run)),
                Door::Drop(name, run) => entry.drops.push((name, run)),
                Door::Null(name, run) => entry.nulls.push((name, run)),
                Door::Check(name, run) => entry.checks.push((name, run)),
            }
        }
        doors
    }

    /// The byte a made-up live value holds at `at`: never zero, so every word of the block is live
    /// whichever the type reads, and different along the first 128 bytes, so a move that carries
    /// part of a block is seen.
    fn live_byte(at: usize) -> u8 {
        0x80 | (at % 0x80) as u8
    }

    /// A block of `size` bytes, aligned as every owned block is.
    fn block(size: usize) -> Vec<u64> {
        vec![0u64; size.div_ceil(core::mem::size_of::<u64>())]
    }

    /// The first `size` bytes of `block`.
    fn bytes_of(block: &[u64], size: usize) -> Vec<u8> {
        // SAFETY: `block` holds at least `size` bytes, every one initialised.
        unsafe { core::slice::from_raw_parts(block.as_ptr().cast::<u8>(), size) }.to_vec()
    }

    /// A block holding `value`.
    fn holding(value: &[u8]) -> Vec<u64> {
        let mut made = block(value.len());
        // SAFETY: `made` holds `value.len()` bytes.
        unsafe { ptr::copy_nonoverlapping(value.as_ptr(), made.as_mut_ptr().cast(), value.len()) };
        made
    }

    /// A made-up live value of the type: its own writer's, or bytes none of which is zero.
    fn live_value(facts: TypeFacts, live: Option<unsafe fn(*mut u8)>) -> Vec<u8> {
        let size = facts.size();
        match live {
            Some(write) => {
                let mut made = block(size);
                // SAFETY: a zeroed block of the type's size, which the type's own writer fills.
                unsafe { write(made.as_mut_ptr().cast()) };
                bytes_of(&made, size)
            }
            None => (0..size).map(live_byte).collect(),
        }
    }

    /// What a check of the type says of the block at `at` against `holds`, the state `what` names:
    /// the first check that says otherwise.
    fn checks_say(
        ty: &str,
        checks: &[CheckDoor],
        at: *const u8,
        holds: bool,
        what: &str,
    ) -> Option<String> {
        let (name, _) = checks.iter().find(|(_, check)| check(at) != holds)?;
        let said = if holds { "nothing" } else { "a value" };
        Some(format!("{ty}: {name} says {what} holds {said}"))
    }

    /// Walk one type through each of its null doors: on a live value the check says it holds one,
    /// the null leaves every byte zero and the check says it holds nothing, a null of that
    /// gravestone leaves it as it is, and a null pointer is left alone.
    fn walk_nulls(ty: &str, doors: &Doors, value: &[u8]) -> Vec<String> {
        let size = value.len();
        let mut found = Vec::new();
        found.extend(checks_say(
            ty,
            &doors.checks,
            ptr::null(),
            false,
            "a null pointer",
        ));
        for &(name, null) in &doors.nulls {
            let mut made = holding(value);
            let at = made.as_mut_ptr().cast::<u8>();
            found.extend(checks_say(ty, &doors.checks, at, true, "a live value"));
            null(at);
            if bytes_of(&made, size).iter().any(|&byte| byte != 0) {
                found.push(format!("{ty}: {name} left bytes of the value it nulled"));
                continue;
            }
            found.extend(checks_say(
                ty,
                &doors.checks,
                at,
                false,
                &format!("what {name} wrote"),
            ));
            null(at);
            if bytes_of(&made, size).iter().any(|&byte| byte != 0) {
                found.push(format!("{ty}: {name} of a gravestone wrote into it"));
            }
            null(ptr::null_mut());
        }
        found
    }

    /// Walk one type through one of its takes (the rule's own move when it has none) and one of
    /// its drops: what each step found against the rule, empty when it held.
    fn walk(
        ty: &str,
        doors: &Doors,
        value: &[u8],
        take: Option<TakeDoor>,
        (dropped_by, let_go): DropDoor,
    ) -> Option<String> {
        let facts = (doors.facts)();
        let size = value.len();
        let move_by = |target_at: *mut u8, source_at: *mut u8| match take {
            Some((name, run)) => {
                run(target_at, source_at);
                name
            }
            None => {
                // SAFETY: two blocks of the type's size.
                unsafe { crate::abi::obj_move(target_at, source_at, facts) };
                "the rule's move"
            }
        };
        let mut source = holding(value);
        let mut target = block(size);
        let source_at = source.as_mut_ptr().cast::<u8>();
        let target_at = target.as_mut_ptr().cast::<u8>();
        let moved_by = move_by(target_at, source_at);
        if bytes_of(&source, size).iter().any(|&byte| byte != 0) {
            return Some(format!("{ty}: {moved_by} left its source live"));
        }
        if bytes_of(&target, size) != value {
            return Some(format!("{ty}: {moved_by} did not carry the value"));
        }
        let what = format!("the source {moved_by} left");
        if let Some(found) = checks_say(ty, &doors.checks, source_at, false, &what) {
            return Some(found);
        }
        let what = format!("the value {moved_by} carried");
        if let Some(found) = checks_say(ty, &doors.checks, target_at, true, &what) {
            return Some(found);
        }
        // A gravestone moved over a live value: the target is the gravestone and its value is
        // not let go of, as zenoh-pico's take writes the target without reading it.
        let mut over = holding(value);
        let over_at = over.as_mut_ptr().cast::<u8>();
        let freed = releases(|| {
            move_by(over_at, source_at);
        });
        if freed != 0 {
            return Some(format!(
                "{ty}: {moved_by} of a gravestone let go of its target {freed} times"
            ));
        }
        if bytes_of(&over, size).iter().any(|&byte| byte != 0)
            || bytes_of(&source, size).iter().any(|&byte| byte != 0)
        {
            return Some(format!(
                "{ty}: {moved_by} of a gravestone moved more than one"
            ));
        }
        let what = format!("the gravestone {moved_by} moved");
        if let Some(found) = checks_say(ty, &doors.checks, over_at, false, &what) {
            return Some(found);
        }
        let freed = releases(|| let_go(source_at));
        if freed != 0 {
            return Some(format!(
                "{ty}: {dropped_by} of the gravestone let go {freed} times"
            ));
        }
        if bytes_of(&source, size).iter().any(|&byte| byte != 0) {
            return Some(format!(
                "{ty}: {dropped_by} of the gravestone wrote into it"
            ));
        }
        let what = format!("the gravestone {dropped_by} was handed");
        if let Some(found) = checks_say(ty, &doors.checks, source_at, false, &what) {
            return Some(found);
        }
        let freed = releases(|| let_go(target_at));
        if freed != 1 {
            return Some(format!(
                "{ty}: {dropped_by} of the moved value let go {freed} times"
            ));
        }
        None
    }

    /// Every owned type the registry holds follows the one rule: through each of its nulls, takes
    /// and drops, a null leaves every byte zero, a move leaves its source every byte zero and a
    /// move of that gravestone moves a gravestone and lets nothing go, a drop of a gravestone lets
    /// nothing go, the drop of the moved value lets it go once, and each check of the type says
    /// a gravestone holds nothing and a live value holds one. A type the registry knows of with
    /// no drop or no null in it fails too: its door is not on the rule's body. Turned red by a
    /// take that copies and leaves the source (`core::ptr::write_bytes(src, 0, size)` in
    /// `crate::abi::take_block` gone, or a take of its own that copies), a drop that runs its
    /// release for a gravestone (`if !holds` in `crate::abi::retire_with` gone; a link's release,
    /// which is run for one, that does not pass over its null texts), a drop of
    /// its own beside the rule's body (`z_bytes_drop` off it), a null that leaves a word
    /// (`write_bytes` in `crate::abi::obj_null` gone), a check that reads another word than the
    /// gravestone's (`closure_check` reading the context), or a family door whose body calls
    /// another type's facts.
    #[test]
    fn every_owned_type_leaves_a_gravestone_after_a_move() {
        let doors = doors();
        assert!(
            doors.contains_key("z_owned_config_t"),
            "the registry is entered before main: it holds the config's doors"
        );
        let mut found = Vec::new();
        for (ty, doors) in &doors {
            let facts = (doors.facts)();
            if doors.drops.is_empty() {
                found.push(format!("{ty}: no drop of it is on the rule's body"));
                continue;
            }
            if doors.nulls.is_empty() {
                found.push(format!("{ty}: no null of it is in the registry"));
            }
            let value = live_value(facts, doors.live);
            found.extend(walk_nulls(ty, doors, &value));
            let takes: Vec<Option<TakeDoor>> = if doors.takes.is_empty() {
                vec![None]
            } else {
                doors.takes.iter().copied().map(Some).collect()
            };
            for take in &takes {
                for let_go in &doors.drops {
                    found.extend(walk(ty, doors, &value, *take, *let_go));
                }
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    /// A release the one drop body runs outside [`releases`] is run, not counted: the count is
    /// the asking thread's alone, so the tests that run beside this one let their values go.
    #[test]
    fn a_release_outside_the_count_is_run() {
        assert!(!counted_instead(|| true));
        assert_eq!(releases(|| assert!(counted_instead(|| true))), 1);
        assert_eq!(releases(|| assert!(!counted_instead(|| false))), 0);
        assert!(!counted_instead(|| true));
    }

    /// The words and the marks of `text`, as far as the doors below need C's tokens.
    fn tokens(text: &str) -> Vec<&str> {
        let mut tokens: Vec<&str> = Vec::new();
        let mut start = None;
        for (at, c) in text.char_indices() {
            let word = c.is_ascii_alphanumeric() || c == '_';
            match (word, start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    tokens.push(&text[from..at]);
                    start = None;
                }
                _ => {}
            }
            if !word && !c.is_whitespace() {
                tokens.push(&text[at..at + c.len_utf8()]);
            }
        }
        if let Some(from) = start {
            tokens.push(&text[from..]);
        }
        tokens
    }

    /// The lines of a preprocessed unit that came from the files `keep` takes, by the line
    /// markers the C preprocessor writes (`# <line> "<file>"`).
    fn from_files(preprocessed: &str, keep: impl Fn(&str) -> bool) -> String {
        let mut kept = String::new();
        let mut keeping = false;
        for line in preprocessed.lines() {
            if let Some(file) = line
                .strip_prefix("# ")
                .and_then(|marker| marker.split('"').nth(1))
            {
                keeping = keep(file);
            } else if keeping {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        kept
    }

    /// The owned types `text` has a door `kind` (`null` or `check`) of, the type of the
    /// first parameter of each `*_internal_*_<kind>`: those it declares (`;` after the
    /// parameters), or with `bodies` those it defines outside a `static` (`{` after them). A
    /// call's argument names no owned type, and a `static` body is no door of a library.
    fn owned_doors(text: &str, kind: &str, bodies: bool) -> BTreeSet<String> {
        let tokens = tokens(text);
        let suffix = format!("_{kind}");
        let mut types = BTreeSet::new();
        for (at, token) in tokens.iter().enumerate() {
            if !(token.contains("_internal_") && token.ends_with(&suffix))
                || tokens.get(at + 1) != Some(&"(")
            {
                continue;
            }
            let mut params = tokens[at + 2..]
                .iter()
                .copied()
                .skip_while(|token| *token == "const" || *token == "struct");
            let Some(ty) = params.next().filter(|ty| ty.contains("_owned_")) else {
                continue;
            };
            if params.next() != Some("*") {
                continue;
            }
            let mut depth = 0usize;
            let close = tokens[at + 1..].iter().position(|token| {
                match *token {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            let after = close.and_then(|close| tokens.get(at + 2 + close).copied());
            let is_static = tokens[..at]
                .iter()
                .rev()
                .take_while(|token| !matches!(**token, ";" | "{" | "}"))
                .any(|token| *token == "static");
            let door = if bodies {
                after == Some("{") && !is_static
            } else {
                after == Some(";")
            };
            if door {
                types.insert(ty.to_owned());
            }
        }
        types
    }

    /// The door reader's own control: a declaration is read and a call is not, a body outside a
    /// `static` is read and a `static inline` one is not, and the lines of the files a line
    /// marker names are kept apart from the rest.
    #[test]
    fn a_door_is_read_and_a_call_is_not() {
        let text = "# 1 \"zenoh-pico.h\"\n\
                    void z_internal_a_null(z_owned_a_t *obj);\n\
                    _Bool z_internal_a_check(const z_owned_a_t *obj);\n\
                    static inline void z_internal_b_null(z_owned_b_t *v) { v->_val = 0; }\n\
                    static inline void z_b_take(z_owned_b_t *o, z_moved_b_t *s) {\n\
                    *o = s->_this; z_internal_b_null(&s->_this); }\n\
                    # 1 \"zext/c.h\" 1\n\
                    void zext_internal_c_null(zext_owned_c_t *this_);\n\
                    # 9 \"api.c\" 2\n\
                    void z_internal_d_null(z_owned_d_t *obj) { obj->_rc = (struct r){0}; }\n";
        let declared: Vec<String> = owned_doors(text, "null", false).into_iter().collect();
        assert_eq!(declared, ["z_owned_a_t", "zext_owned_c_t"]);
        let checks: Vec<String> = owned_doors(text, "check", false).into_iter().collect();
        assert_eq!(checks, ["z_owned_a_t"]);
        let defined: Vec<String> = owned_doors(text, "null", true).into_iter().collect();
        assert_eq!(defined, ["z_owned_d_t"]);
        let zext = from_files(text, |file| file.starts_with("zext/"));
        let declared: Vec<String> = owned_doors(&zext, "null", false).into_iter().collect();
        assert_eq!(declared, ["zext_owned_c_t"]);
    }

    /// The text the host C compiler preprocesses `source` into, against the build's config.h in
    /// `overlay`, as a program of the build is; a compiler that cannot be started or that refuses
    /// the source fails the test.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn preprocessed(overlay: &std::path::Path, source: &std::path::Path) -> String {
        let platform = if cfg!(target_os = "macos") {
            "-DZENOH_MACOS"
        } else {
            "-DZENOH_LINUX"
        };
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let read = std::process::Command::new(&cc)
            .args(["-std=gnu11", "-E", platform, "-I"])
            .arg(overlay)
            .arg("-I")
            .arg(wz_codegen_build::data_dir("vendor/zenoh-pico/include"))
            .arg("-I")
            .arg(wz_codegen_build::data_dir("crates/wz-capi-core/include"))
            .arg(source)
            .output()
            .unwrap_or_else(|e| panic!("the host C compiler `{cc}` could not be started: {e}"));
        assert!(
            read.status.success(),
            "{} does not preprocess:\n{}",
            source.display(),
            String::from_utf8_lossy(&read.stderr)
        );
        String::from_utf8_lossy(&read.stdout).into_owned()
    }

    /// The C sources under `dir` that name an owned function, a door or its macro.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn owned_sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{} could not be read: {e}", dir.display()));
        for entry in entries {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                owned_sources(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "c") {
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("{} could not be read: {e}", path.display()));
                if text.contains("_internal_") || text.contains("_Z_OWNED_FUNCTIONS") {
                    found.push(path);
                }
            }
        }
    }

    /// Every owned type the build provides a null or a check of has that door in the registry, so
    /// the walk above reaches each one: the list is upstream's and the headers', and a type of it
    /// no door of the registry names fails here. zenoh-pico declares the owned functions of
    /// capabilities a build may lack whatever its config.h says
    /// (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
    /// `_Z_OWNED_FUNCTIONS_DEF(cancellation_token)`) and its library defines them
    /// only under the switch, so its list is what its own sources define, outside a `static`,
    /// under the config.h `wz_config.py --pico-config-h` renders for this build's features: what a
    /// zenoh-pico library of that configuration provides. wz's own list is what zext.h declares
    /// there, each declaration under the switch of its capability. A handler's doors are
    /// `static inline` code of the header, no door of the library; the oracle walk of
    /// wz-integration-tests reaches them. A missing interpreter or compiler fails the test.
    /// Turned red by a null or check door whose `owned_row!` is gone (`z_internal_session_null`'s),
    /// or by a door a zenoh-pico library of the configuration has and the build lacks.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn every_owned_type_the_build_provides_is_walked() {
        let features: Vec<&str> = env!("WZ_CAPI_PICO_FEATURES")
            .split(',')
            .filter(|feature| !feature.is_empty())
            .collect();
        let asked: Vec<&str> = features
            .iter()
            .copied()
            .filter(|feature| *feature != "default")
            .collect();
        let mut render = std::process::Command::new("python3");
        render
            .arg(wz_codegen_build::data("scripts/lib/wz_config.py"))
            .arg("--pico-config-h");
        if !features.contains(&"default") {
            render.args(["--engine", "coop"]);
        }
        let rendered = render
            .arg(asked.join(","))
            .output()
            .unwrap_or_else(|e| panic!("python3 could not be started: {e}"));
        assert!(
            rendered.status.success(),
            "wz_config.py --pico-config-h refused the build {features:?}:\n{}",
            String::from_utf8_lossy(&rendered.stderr)
        );
        let scratch = wz_codegen_build::ScratchDir::new("wz-owned-rows-headers");
        let overlay = scratch.path().join("overlay");
        std::fs::create_dir_all(overlay.join("zenoh-pico")).expect("the overlay directory");
        std::fs::write(overlay.join("zenoh-pico/config.h"), &rendered.stdout)
            .expect("the build's config.h");

        let mut sources = Vec::new();
        owned_sources(
            &wz_codegen_build::data_dir("vendor/zenoh-pico/src"),
            &mut sources,
        );
        sources.sort();
        let mut upstream_nulls = BTreeSet::new();
        let mut upstream_checks = BTreeSet::new();
        for source in &sources {
            let text = preprocessed(&overlay, source);
            let own = from_files(&text, |file| std::path::Path::new(file) == source.as_path());
            upstream_nulls.extend(owned_doors(&own, "null", true));
            upstream_checks.extend(owned_doors(&own, "check", true));
        }
        for control in ["z_owned_session_t", "z_owned_config_t", "z_owned_string_t"] {
            assert!(
                upstream_nulls.contains(control) && upstream_checks.contains(control),
                "CONTROL: the {} zenoh-pico source(s) read define no null and check of `{control}`, \
                 which every library defines; {} null(s) and {} check(s) were read",
                sources.len(),
                upstream_nulls.len(),
                upstream_checks.len()
            );
        }

        let program = scratch.path().join("owned_types.c");
        std::fs::write(&program, "#include \"zenoh-pico.h\"\n#include \"zext.h\"\n")
            .expect("the program");
        let core_include = wz_codegen_build::data_dir("crates/wz-capi-core/include");
        let zext = from_files(&preprocessed(&overlay, &program), |file| {
            std::path::Path::new(file).starts_with(&core_include)
        });
        assert!(
            zext.contains("zext_"),
            "CONTROL: no line of the preprocessed program came from {}",
            core_include.display()
        );

        let doors = doors();
        let lists = [
            (
                "a zenoh-pico library of the configuration defines",
                upstream_nulls,
                true,
            ),
            (
                "a zenoh-pico library of the configuration defines",
                upstream_checks,
                false,
            ),
            ("zext.h declares", owned_doors(&zext, "null", false), true),
            ("zext.h declares", owned_doors(&zext, "check", false), false),
        ];
        let mut found = Vec::new();
        let mut types = BTreeSet::new();
        for (whose, list, null) in &lists {
            for ty in list {
                types.insert(ty.clone());
                let walked = doors.get(ty).is_some_and(|row| {
                    if *null {
                        !row.nulls.is_empty()
                    } else {
                        !row.checks.is_empty()
                    }
                });
                if !walked {
                    let kind = if *null { "null" } else { "check" };
                    found.push(format!("{ty}: {whose} its {kind}, the registry has none"));
                }
            }
        }
        assert!(
            found.is_empty(),
            "{} of the {} owned type(s) the build {features:?} provides are not walked:\n{}",
            found.len(),
            types.len(),
            found.join("\n")
        );
    }
}
