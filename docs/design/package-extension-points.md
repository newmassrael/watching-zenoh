# Package extension points: values and behaviour a package links into a wz build

wz holds general mechanisms. A value or a behaviour whose only basis is one comparison target is
made in the package that needs it, not in wz (owner, 2026-12-16; the basis rule is
`docs/design/neutral-basis.md`). This note fixes how a package hands such a value or behaviour to
a wz build: the crate it implements, how the build takes that crate from outside this tree, why the
default build carries nothing for it, and the rules by which the face the package implements may
change. The first extension point is the number a C ABI answers each result kind with.

## 1. Two crates: the face and the slot

**The face** (`crates/wz-package-face`) is the one surface a package sees. It holds the types and
the one trait an extension point is stated in, and nothing of wz's structure:

- `#![no_std]`, `#![forbid(unsafe_code)]`, no dependency of any kind. With no dependency, no public
  item of the face can name a type outside it: a signature can only spell `core` and the face.
- `MAJOR` and `REVISION`, the face's numbers (section 5), generated, never written by a lane.
- The vocabulary the points are stated in. For the first point that is `ResultKind`, the kinds of
  answer a call gives when it does not simply succeed. It moves here from the port
  (`wz-capi-port`'s `result_kind.rs`, on the preset API lane), and the port names it from here,
  so the kinds are one type for wz and for every package.
- One trait, `Package`, with an item per extension point. Every item has a default, and the
  default is "the preset's own": an empty table of differences, a hook that answers `None`.
  Only the stamp, `FACE_MAJOR` and `FACE_REVISION`, the numbers of the face the package was
  written against, has none.

**The slot** (`crates/wz-package-slot`) is the crate whose place a package's crate takes. In this
tree it is the default: one type, `Selected`, implementing `Package` with the stamp alone, so
every point is the preset's. Its only dependency is the face. The crates that have a point name the
slot's `Selected` and nothing of a package; they never learn whether a package was linked.

A package's crate, kept in the package's repository, has the slot's name and version and the face
as its only dependency, and implements `Package` for its own `Selected`, stating only the points
it changes. It is a crate of its own there: its tests run against the face with no wz checkout but
the face.

## 2. How a build takes the package's crate

The crates that have a point declare the slot as a crates.io dependency at the workspace's version,
and the workspace root patches that source with the tree's default:

    [patch.crates-io]
    wz-package-slot = { path = "crates/wz-package-slot" }

A build that links a package's crate states one more patch on its command line, which cargo takes
over the manifest's (the cargo book, "Configuration", `[patch]`: "If a given dependency is patched
both in a cargo configuration file and a Cargo.toml file, the patch in the configuration file is
used"; "Sources can be patched with versions of crates that do not exist"):

    cargo build ... --config 'patch.crates-io.wz-package-slot.path="<the package crate>"'

The path comes from the configuration, as the session profiles a build declares do
(`docs/design/limit-layers.md`, `CONFIG_WZ_SESSION_PROFILES_FILE`): a Kconfig string
`CONFIG_WZ_PACKAGE_SLOT`, empty by default, which the package's own profile file
(`--profile-file`, `scripts/lib/profile_input.py`) sets. `wz_config.resolved_build`, the one place
a configuration becomes a build, turns it into the `--config` argument, so `wz_package.py`,
`pico_windows_package.py` and `ship_image.py` take it with no reader of their own. A run on
another machine carries the crate as it carries the profile file: a declared `[[untracked_input]]`
of `bx.toml` under the git-ignored `profile-input/`, sent by its content, so a run's digest names
the package crate's bytes.

**The lock holds the package to the face.** The workspace's `Cargo.lock` records the slot with its
dependencies: the face, and nothing else. A build with `--locked` (every release build is) refuses
a package crate whose dependencies differ, because its lock would have to change. A package crate
can therefore reach no wz crate, and no wz type, by construction.

### What was weighed and not taken

| Way | Why not |
|---|---|
| A Cargo feature selecting an optional path dependency on the package's crate | wz's manifest would name the package's crate and its place, and the lock records optional dependencies too, so every wz build would resolve the package's checkout |
| A table file the build script reads (the session-profile way) | carries values and no behaviour, so the next points (behaviour on the link side) would need a second mechanism; the package's values would be checked by a parser instead of the type system. The session-profile file stays what it is: rows of wz's own policies and limits chosen when a session opens, not an extension point |
| The package's source compiled into the slot by `#[path]` or `include!` | the package's code would stop being a crate: its module paths would resolve against the slot, and its own tests and the DLL build would compile two different things |
| A symbol the package defines and wz declares (`extern "Rust"`, the `critical-section` way) | a value behind a symbol is not a constant, so a code could no longer be a `const` and every use would read memory; it also needs the package crate linked into the final library, which is the injection problem again |

## 3. The kinds of extension point

- **A table of differences.** The preset's table stays in wz, where its basis is (the pico result
  numbers are zenoh-pico's, `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `} _z_res_t;`).
  The package states only the rows where it answers otherwise:
  `const RESULT_CODES: &'static [(ResultKind, i8)] = &[];`. wz merges the two in a `const`
  evaluation, so the build's table is a constant of the build. A difference is a row a reader can
  audit against the comparison target, and a kind added to the face later takes the preset's number
  in a package that does not mention it.
- **A hook.** A function of `Package` with a default body, taking and returning face types only,
  and answering `None` for "the preset's own" (`fn link_x(..) -> Option<Decision> { None }`). The
  caller is wz's, which keeps the preset's behaviour on `None`. With the default the call is a
  constant `None` after inlining and its branch is gone.

Both are static: there is one `Selected` per build, named by type, never a pointer or a table read
at run time.

## 4. What the default build carries for it

Nothing. Each code of the C ABI is a `const`, `code(ResultKind::X)`, and `code` is a `const fn`
over the merged table, so every use is an immediate in the code it is compiled into, as the literal
it replaces was. On the preset API lane (branch `preset-api-b-1215` at 3674599b38) every `code(..)` call is
inside a `const` item of `crates/wz-capi-pico/src/result.rs`; none takes a kind at run time, so no
table reaches `.rodata`. The lane's final tip is read again before the code lands. A difference table that is empty adds no item to any image. The proof is the
size verdict: the four images (nostd, pdef, api, ship) are measured on the step that lands the
mechanism and must not grow.

A build that links a package's crate changes immediates only: still no table at run time, unless a
later point is a hook whose package body has code, which is then that package's.

## 5. The face's numbers and how they move

The face has a `MAJOR` and a `REVISION`, numbered at landing as the C ABI families are
(`docs/design/abi-revision-at-landing.md`): a lane writes a pending record, the landing files it
into a register `docs/abi/package-face/register.toml`, and the numbers are generated into the face.

| Change to the face | Numbers |
|---|---|
| a new item of `Package` with a default; a new kind; a new face type | `REVISION` + 1 |
| an item removed or renamed, its type or meaning changed, a default changed, a kind removed or its meaning changed, a new item without a default | `MAJOR` + 1 (and `REVISION` + 1) |
| a documentation change that changes no meaning | none |

`ResultKind` is `#[non_exhaustive]`, so a package's `match` over it already has a wildcard and a
new kind breaks no package. Every item but the stamp has a default, so a new point breaks no package.

**The build checks the stamp.** The crates that read the slot evaluate, in a `const`, the face's
acceptance of `Selected`: the package's `FACE_MAJOR` equals the face's `MAJOR`, and its
`FACE_REVISION` is at most the face's `REVISION` (a package written against a later face may rely
on a meaning this one lacks). A refusal stops the build with a sentence naming both numbers. This is
the rule `wz-plugin-abi` holds a plugin to, at compile time instead of at `dlopen`.

## 6. The gate

`scripts/lib/package_face_gate.py` (`--check`, `--selftest`), reading no compiler:

1. The face has no `[dependencies]`, `[build-dependencies]` or `[target.*.dependencies]`, and is
   `no_std`.
2. The face's public surface (each `pub` item, each trait item with whether it has a default, each
   kind) is the register's catalog: a change to it without its pending record is refused, and the
   record's class (revision or major) must be the one the table of section 5 gives the change.
3. Every item of `Package` but the stamp has a default.
4. The slot in this tree implements the stamp and nothing else, and `Cargo.lock` lists the face as
   the slot's only dependency.
5. Each `[[untracked_input]]` that carries a package crate, and the Kconfig symbol, exist together.

## 7. The first point: result codes

- The face: `ResultKind` (moved from the port), and `Package::RESULT_CODES`.
- `wz-capi-pico`'s `result.rs`: the pico table stays as the preset's (`code_table!`); `code` reads
  the merged table. The additional library (`wz-capi-pico-ext`), which compiles the same file, names
  the slot as the core does.
- A merge refuses, at compile time and by kind, a difference that changes the class of an answer: a
  kind the preset answers with a positive number (an end or an empty channel, which a C loop tests
  as "not a failure") stays positive, and a failure stays negative. Two kinds may share a number (a
  target that has no number of its own for a kind answers its generic failure).
- **The headers.** `zext/errors.h` and the pico-compatible header state numbers; a program
  compiled against them compares what the library answers. A package that changes a number ships
  headers that state its numbers. Open: whether `wz_package.py`'s header check reads the merged
  table (a build fact written by the slot's merge) or the package owns its headers whole.
- **Per build, not per session.** A build linking a package's table answers its numbers in every
  session, including one opened under no named profile. A per-session table would make every code a
  read through the session, which a door without a session cannot do. Open for the owner: whether
  that is acceptable for the release, whose default sessions are the preset's (2026-12-15).

## 8. The next points

The items the neutral-basis audit classes `target` (a value or behaviour serving one comparison
target, `deploy/neutral-basis-owed.toml`) each become an item of `Package`: a table of differences
where the item is a value, a hook where it is a behaviour, with the preset's own as the default and
the wz code that reads it keeping the preset's behaviour on the default. Each such step deletes the
switch, policy value or table that carried the item in wz in the same commit, and its owed row.

## 9. Tests

- The face: the stamp acceptance (`accepts(major, revision)`) for an equal major and an earlier,
  equal and later revision, and for another major; `ResultKind::ALL` lists each kind once.
- The merge: with the default slot every kind's code is the preset's; a difference changes its own
  kind only; a difference that changes an answer's class is refused.
- The mechanism, end to end, as a lane: a sample slot under `crates/wz-package-slot/sample/`
  (excluded from the workspace, as a package's crate is outside it), linked by the `--config` patch,
  with the result-code test of `wz-capi-pico` reading its numbers. A build of it that changes
  `Cargo.lock` fails the lane.
