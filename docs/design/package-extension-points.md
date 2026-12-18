# Package extension points: values and behaviour a package links into a wz build

wz holds general mechanisms. A value or a behaviour whose only basis is one comparison target is
made in the package that needs it, not in wz (owner, 2026-12-16; the basis rule is
`docs/design/neutral-basis.md`). This note fixes how a package hands such a value or behaviour to
a wz build:

- the one face a package implements;
- how the build takes the package's crate from outside this tree;
- how a session chooses it;
- why a build without it carries nothing for it;
- the rules by which the face may change;
- where each item the neutral-basis audit classes `target` goes.

The first point is the number a C ABI answers each result kind with.

## 1. Two crates: the face and the slot

**The face** (`crates/wz-package-face`) is the one surface a package sees, with one pair of numbers
and one compatibility rule for every point. It holds the types and the one trait the points are
stated in, and nothing of wz's structure:

- `#![no_std]`, `#![forbid(unsafe_code)]`, no allocation, no dependency of any kind. With no
  dependency, no public item can name a type outside the face: a signature spells `core` and the
  face only.
- `MAJOR` and `REVISION` (section 6), generated, never written by a lane.
- The vocabulary the points are stated in (section 4): `ResultKind`, which moves here from the port
  (`wz-capi-port`'s `result_kind.rs`, on the preset API lane) and which the port names from here,
  and the small views and answers of the hooks.
- One trait, `Package`, with an item per point. Every item has a default, so a package states only
  the points it fills. Only the stamp, `FACE_MAJOR` and `FACE_REVISION`, has none: the numbers of
  the face the package was written against.

**The slot** (`crates/wz-package-slot`) is the crate whose place a package's crate takes. In this
tree it is the default: one type, `Selected`, implementing `Package` with the stamp alone. Its
only dependency is the face. A crate that has a point names `wz_package_slot::Selected` and nothing
of any package.

A package's crate, kept in the package's repository, has the slot's name and version, has the face
as its only dependency, and implements `Package` for its own `Selected`. It is a crate there: its
tests run against the face with no wz checkout but the face.

## 2. How a build takes the package's crate

The crates that have a point declare the slot by its path in the tree, as they declare every other
crate of wz:

    wz-package-slot = { path = "../wz-package-slot" }

So every workspace that reaches them, in this tree or a consumer's (`examples/pinned-library`), resolves
the slot with no row of its own, and a build that links no package is the build it was.

A build that links a package's crate patches that path source on its command line. A path source is
named in `[patch]` by its `file://` URL, the absolute place of the tree's slot on the machine cargo
runs on:

    cargo build ... --config 'patch."file:///<the tree>/crates/wz-package-slot".wz-package-slot.path="<the package crate>"'

The path comes from the configuration, as the session profiles a build declares do
(`docs/design/limit-layers.md`, `CONFIG_WZ_SESSION_PROFILES_FILE`):

- A Kconfig string, `CONFIG_WZ_PACKAGE_SLOT`, empty by default, which the package's profile file
  (`--profile-file`, `scripts/lib/profile_input.py`) sets. A relative path is read from the
  directory of the configuration file that states it (the last of the merge to state it), not
  from this tree's root: a package builds on a core checkout it does not write, and keeps its
  crate beside its profile.
- `wz_config.resolved_build`, the one place a configuration becomes a build, turns it into the
  `--config` argument. So `wz_package.py`, `pico_windows_package.py` and `ship_image.py` take it
  with no reader of their own. Both places in it are absolute, so the argument is computed on the
  machine that runs cargo, where those scripts run.
- A run on another machine carries the crate as it carries the profile file: a declared
  `[[untracked_input]]` of `bx.toml` under the git-ignored `profile-input/`, sent by its
  content. The run's digest names the package crate's bytes.

A patch whose source is in no crate's graph is one cargo warns of and builds without, so a patch
computed for another machine's tree would build the preset. That is a build failure, not a
warning: the configuration that names a package hands the build the name, and a constant of the
face compared with the linked `Selected`'s stops a build that linked the tree's slot instead. It
comes with the first point a package fills.

**The slot is no member of the workspace.** Cargo puts no patch in the place of a workspace
member: with the slot a member, the patch above fails for every package ("failed to select a
version for `wz-package-slot`"), whatever the package's crate holds. So the root excludes
`crates/wz-package-slot` (a path dependency under the root is made a member unless excluded), and
its manifest states its own fields, inheriting none. It stays in `Cargo.lock` all the same, as a
path dependency of the crates that read it, so nothing that held it to the face is lost: the lock
records it, and `scripts/lib/package_face_gate.py` refuses a tree where it is a member, is not
excluded, inherits from the workspace, or is missing from the lock.

**The lock holds the package to the face.** `Cargo.lock` records the slot with its dependencies:
the face, and nothing else. A build with `--locked` (every release build is one) refuses a package
crate whose name, version or dependencies differ, because the lock would have to change. A package
crate can therefore reach no wz crate and no wz type.

The face the lock names is this tree's, by its path. A package's crate, kept in its own repository,
names its face however its own tests reach it: by git, from crates.io, or by a path into its own
checkout. Each of those is another source, so cargo would add a second face to the lock and
`--locked` would refuse the build. The configuration therefore hands a second patch with the
first (`wz_config.package_face_args`): it reads the package crate's manifest with
`cargo metadata --no-deps` and patches the source it names for the face with this tree's face. A
crate that already names this tree's face by its path needs none. With both patches, the slot
resolves to the package's crate and its face to this tree's, and the lock is unchanged. A crate
that is not `wz-package-slot`, one that names no face, and a face from a source no patch can name
are refused before cargo runs.

### What was weighed and not taken

| Way | Why not |
|---|---|
| The slot as a crates.io dependency that the workspace's root patches with the tree's crate, and a build patches again with the package's | every other workspace that reaches a reader, in this tree and a consumer's, would need the same patch row or fail to resolve, since no such crate is published |
| A Cargo feature selecting an optional path dependency on the package's crate | wz's manifest would name the package's crate and its place; the lock records optional dependencies too, so every wz build would resolve the package's checkout |
| A table file the build script reads, as the session-profile file is read | it carries values and no behaviour, so the hooks of section 4 would need a second mechanism, and the package's values would be checked by a parser and not by the type system. The session-profile file stays what it is: the rows that choose among wz's own policies and limits when a session opens |
| The package's source compiled into the slot by `#[path]` or `include!` | the package's code would stop being a crate: its paths would resolve against the slot, and its own tests and the library would compile two different things |
| A symbol the package defines and wz declares (`extern "Rust"`) | a value behind a symbol is not a constant, so no code could stay a `const`; and the package crate would still have to be linked into the final library, which is the same problem |
| `paths` overrides of a cargo configuration | the cargo book limits them to crates published to crates.io and to a graph of the same shape; a patch is the documented form |

## 3. A session chooses the package by its profile

A library's default behaviour is the preset's, and a comparison target's behaviour is a named
profile chosen when a session opens (owner, 2026-12-15). A point therefore never replaces the
preset in the whole build. It is selected per session, through the mechanism that already does
this: a policy value.

- Each point has a policy in `deploy/wz-config.toml`. That policy gains one value, `package`:
  "the package's `Package` item decides", and names the item in `package_item`. The preset's values
  stay as they are. The value is never a default, nor an original's own.
- `package` is in a build's domain of the policy only where the build allows it by name
  (`CONFIG_WZ_POLICY_<NAME>_ALLOWS_PACKAGE`, off by default, `WZ_POLICY_<NAME>_ALLOWS_PACKAGE=on` in
  the build's environment) or runs it by default. Every other value of a policy is allowed unstated
  where something selects a policy after the build, and `WZ_POLICY_DOMAINS=full` allows every one of
  them; neither allows `package` (`Domain::only_if_asked`). The package's profile file turns it on.
- The package's named profile (a `[[profile]]` row of its session-profiles file) states
  `<policy> = package`. A session opened under that profile takes it; a session opened under no
  profile keeps the preset's value. That is the 2026-12-15 rule, with nothing new to enforce it.
- A build whose domain of a policy holds `package` while its slot gives that item no value fails to
  compile, by a `const` assertion naming the policy and the item (`policy_binding::package_answers`,
  generated for each such policy). So an item a policy names is an `Option` whose default is `None`:
  a build can ask a constant whether the package answers, and cannot ask it of a function whose
  default body answers nothing.

A point that is a value of the whole library and not of a session (none yet) would be a constant of
the build. A door that has no session to read (a code returned before any session exists, for
example) answers the preset's.

## 4. The points

Each point is an item of `Package` with a default, a policy value `package` that selects it, and a
wz caller that keeps the preset's behaviour where the session's value is not `package`. The items
for points after the first are placed here so that the first major of the face holds them; their
exact signatures are fixed by the step that moves each, before the face's first release (section 6).

| Point | Policy, and the value that goes | `Package` item (default) | Face types it uses |
|---|---|---|---|
| Result numbers | `result-codes` (new): `preset` or `package` | `const RESULT_CODES: &[(ResultKind, i8)] = &[]`, the rows that differ from the preset's table | `ResultKind` |
| Key wire forms and their dictionary | `key-wire-form`: every form and the code that reads and writes it stay in wz, each on its basis (an upstream pin's file:line, or a use the protocol allows); which form a session takes is its profile's value | `const KEY_IDS: &[(u16, &str)] = &[]`, the dictionary a form that names keys by id reads; its digest for the Init is computed as a `const` | none |
| Liveliness interest without keys | `liveliness-interest-keyexprs`: `omit` goes, `package` comes | `fn liveliness_interest_asks_keys() -> bool` (`true`) | none |
| Link tie order | `link-tie-order`: `zid-bytes` goes, `package` comes; `zid-number` stays | `const ZID_ORDER: Option<ZidOrder> = None`, `ZidOrder` being `fn(&Zid, &Zid) -> core::cmp::Ordering`, the session's own id first. Moved: `link_admission.rs`, `Ranks::by` | `Zid` (the id's sixteen bytes, the wire's first first) |
| Retraction names | `retraction-naming`: `whole` goes, `package` comes; `none` and `declared` stay | `const RETRACTION_NAME: Option<RetractionNamer> = None`, `RetractionNamer` being `fn(RetractedEntity) -> RetractionName`. A retraction can name only the entity's own key, so the package chooses its form per kind and wz composes the text: no buffer crosses the face. Moved: `session_actions.rs`, `retraction_name` | `RetractedEntity` (subscriber, queryable, token), `RetractionName` (no key, as declared, whole) |
| Turn accounting of a paced sync | `declaration-sync-final-in-burst` (a bool, `on`) becomes a choice `off` or `package` | `fn final_counts_in_burst() -> bool` (`false`) | none |
| Gap verdict and the state of a declaration sync | `reliable-gap-reconnect`: `until-declarations-synced` and `until-declarations-synced-when-begun` go, `package` comes; `off` and `always` stay; the three `DECLARATION_SYNC_*_NO_PROGRESS_MS` / `_RETRY_INTERVAL_MS` limits go with them | `fn gap_verdict(sync: DeclarationSync) -> GapVerdict` (`GapVerdict::Preset`), `const SYNC_WATCH: Option<SyncWatch> = None` | `DeclarationSync` (read-only: the link accepted or dialled, the peer's sync begun, settled, the time since its last progress), `GapVerdict`, `SyncWatch` (the three times) |
| Takeover of a held link | `link-takeover`: `keep-held` stays, `retire-held` goes, `package` comes; the act of retiring a held link stays in wz, carried by the capability `link-takeover` | `const TAKES_OVER: Option<TakesOver> = None`, `TakesOver` being `fn(HeldLink) -> bool`, asked of each link held to the node but one the multilink extension joins to the new one. Moved: `link_admission.rs`, `takeover_by`; runtime-coop `faces.rs`, `take_over` | `HeldLink` (dialled or taken, established, its node's id) |
| A new link gated on its history | `link-history-gate` (new): `off` or `package`; the capability of that name and its limits `MAX_GATED_PUBLISHERS`, `MAX_GATED_LINKS` go | `fn link_send_admits(link: GatedLink, state: &mut GateWord) -> bool` (`true`), `fn link_query_answered(link: GatedLink, state: &mut GateWord)` (nothing), `const GATED_ROWS: usize = 0` | `GatedLink`, `GateWord` (a row of state the caller owns) |
| Link rules of an entity's set | `entity-link-rules` (new): `set` or `package`; the capability of that name, its readings and the table of registered peers go; the entity's set of links and its door stay | `fn link_admits(entity: EntityRule, link: LinkView, peer: PeerView) -> Option<bool>` (`None`: the set alone decides) | `EntityRule`, `LinkView`, `PeerView` |

A hook a policy selects is a constant that holds a function, or `None`: one `Selected` per build,
named by type, so every call is static and a build whose package states none has no branch. The rows
above that still write a function are placed, not moved: the step that moves each states it as such a
constant. A hook takes and returns face types only. A buffer it writes is the caller's,
bounded, and nothing allocates. A size a package states (`KEY_IDS`'s rows, `GATED_ROWS`) is a
`const` that sizes a wz array at compile time; at its default the point holds no byte.

A hook that remembers something per link has no receiver to keep it in, so the caller keeps it: a
row of a face type (`GateWord`) in a wz array of `GATED_ROWS` rows, handed to the hook by `&mut`.

A member of a C ABI that selects a behaviour leaving wz (`link_history_ms`, the link rule of a
publication) stays, so the family's revision does not move: wz reads no meaning into it and hands
its value to the item, and its header comment and register row say so.

The profile `fixed-keys` needs no point: it is a profile, and it moves whole to the package's
session-profiles file.

## 5. What a build without a package carries for it

Nothing, by two facts that already hold in this tree:

- A policy whose domain is one value holds no byte in a session, and its read is a constant
  (`policy_binding::Bound`, as `replay_pacing.rs` holds `declaration-sync-final-in-burst`).
  Without `package` in the domain, every `if value == package` is a constant `false` and its
  branch, with the hook call, is gone.
- The preset's result numbers stay `const` items, `code(ResultKind::X)`, an immediate wherever
  one is used. On the preset API lane (branch `preset-api-b-1215` at 3674599b38) every `code(..)`
  call is inside a `const` item of `crates/wz-capi-pico/src/result.rs`; none takes a kind at run
  time. Read again at the lane's final tip, b92d646df4: all 66 calls are inside `const` items, and
  none takes a kind at run time.

A build that allows `package` for a policy pays for the session's choice of it (a byte at most) and
for the package's code. For result numbers it pays a translation at each door that has a session:
the preset's number becomes the package's for the session's kind, which is one table of 66 bytes
plus a lookup. That is the package build's cost, never the default build's.

The size verdict is the proof. The four images (nostd, pdef, api, ship) are measured on the step
that lands the mechanism and on each step that moves a point, and none may grow.

## 6. The face's numbers and how they move

The face has a `MAJOR` and a `REVISION`, numbered at landing as the C ABI families are
(`docs/design/abi-revision-at-landing.md`). A lane writes a pending record; the landing files it
into a register, `docs/abi/package-face/register.toml`; the numbers are generated into the face.

| Change to the face | Numbers |
|---|---|
| a new item of `Package` with a default; a new kind; a new face type; a new variant of a `#[non_exhaustive]` answer | `REVISION` + 1 |
| an item removed or renamed; its signature, type, meaning or default changed; a kind removed or its meaning changed; a new item without a default | `MAJOR` + 1 (and `REVISION` + 1) |
| a documentation change that changes no meaning | none |

Until a release has shipped a library linked against a major (the register's `released_majors`),
that major's items may still change with a revision alone. That is how the points of section 4 get
their exact signatures without spending majors.

The face's enums and answer types are `#[non_exhaustive]`, so a package's `match` already has a
wildcard and a new variant breaks no package. Every item but the stamp has a default, so a new point
breaks no package.

**The build checks the stamp.** The crates that read the slot evaluate, in a `const`, the face's
acceptance of `Selected`:

- the package's `FACE_MAJOR` must equal the face's `MAJOR`;
- its `FACE_REVISION` must be at most the face's `REVISION`, because a package written against a
  later face may rely on a meaning this one lacks.

A refusal stops the build with a sentence naming both numbers. `wz-plugin-abi` holds a plugin to
the same rule at `dlopen`.

## 7. The gate

`scripts/lib/package_face_gate.py` (`--check`, `--selftest`) reads no compiler. It checks:

1. The face has no `[dependencies]`, `[build-dependencies]` or `[target.*.dependencies]`, and is
   `no_std`.
2. The face's public surface is the register's catalog: each `pub` item, each trait item and
   whether it has a default, each variant. A change to it without its pending record is refused, and
   the record's class (revision or major) must be the one section 6 gives the change.
3. Every item of `Package` but the stamp has a default.
4. The slot of this tree states the stamp and nothing else, and `Cargo.lock` lists the face as the
   slot's only dependency. Every crate that reads the slot names it by its path in the tree and
   evaluates the stamp.
5. Each policy value `package` names the `Package` item it selects, an `Option` whose default is
   `None`, and each item but the stamp is named by one policy.
6. The Kconfig string and the `[[untracked_input]]` that carry a package crate exist together.

## 8. Headers state the numbers through one generator

A header that states a result number (`zext/errors.h`, and every shipped header that defines a
code) is never written by hand. Its numbers are rendered from the table:

- **The preset's headers** are rendered from wz's pico table. The prose of each code stays in the
  header's template; the generator writes the value.
- **A package profile's numbers** are rendered by the same generator from the merged table (the
  preset's table with the package's `RESULT_CODES`), in a header the package ships for programs
  that open sessions under its profile. The package's build calls the generator; it is a host
  program of wz, built with the same `--config` patch, so it reads the same `Selected`.
- **`wz_package.py`'s header check** holds one thing: each generated header equals the rendering
  of the table the library was built with. It does not judge the numbers.
- **In this tree**, the generated preset headers are checked current with the other generated
  files. A number in a header that does not come from the generator is a finding.

## 9. The first point: result codes

- **The face:** `ResultKind` (moved from the port), `Package::RESULT_CODES`.
- **The policy:** `result-codes`, values `preset` (the default) and `package`.
- **`wz-capi-pico`'s `result.rs`:** the pico table stays the preset's (`code_table!`), and every
  code stays a `const`. A door that has a session passes its answer through the session's
  translation, which is the identity unless the session's value is `package`. The additional
  library (`wz-capi-pico-ext`), which compiles the same file, names the slot as the core does.
- **The merge**, evaluated in a `const`, refuses by kind a difference that changes the class of an
  answer. A kind the preset answers with a positive number (an end or an empty channel, which a C
  loop tests as "not a failure") stays positive, and a failure stays negative.
- **Shared numbers:** two kinds may share a number. A target that has no number of its own for a
  kind answers its generic failure.
- **The translation from a preset number back to its kind** relies on the preset's numbers being
  distinct, which a test holds.
- **The held branch** `preset-api-fixedbanks-1215` (a second set of numbers behind a build axis) is
  not taken. Its four differing rows are the package crate's `RESULT_CODES`.

## 10. Who moves what

- **This lane:**
  - the face and the slot;
  - the build's patch, the Kconfig string and the carried input;
  - the stamp check and the gate;
  - the register family;
  - the header generator;
  - the first point;
  - a sample slot under `crates/wz-package-slot/sample/`, excluded from the workspace as a
    package's crate is outside it, which a lane links by the `--config` patch to run the
    result-code tests on its numbers. A build of it that changes `Cargo.lock` fails the lane.
- **The neutral move lane:** each other point of section 4. In one step it:
  - fixes the item's signature;
  - adds `package` to the policy;
  - deletes the value that goes, with its code, its limits and its owed row;
  - reads the item where that code was.

## 11. Tests

- **The face:**
  - the stamp acceptance for an equal major and an earlier, equal and later revision, and for
    another major;
  - `ResultKind::ALL` lists each kind once.
- **The merge:**
  - with the default slot, every kind's code is the preset's;
  - a difference changes its own kind only;
  - a difference that changes an answer's class is refused;
  - the preset's numbers are distinct.
- **The selection:**
  - a session under no profile answers the preset's numbers;
  - a session whose `result-codes` is `package` answers the package's, on the sample slot;
  - a build whose domain allows `package` with a slot that gives no value is refused by its
    `const` check (a compile-fail case of the lane).
- **The generator:** the preset's rendered headers equal the committed ones, and the sample slot's
  rendering states its numbers.
