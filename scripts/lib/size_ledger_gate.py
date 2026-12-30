#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4619 (debt-pico-host-size-ceiling) -- the size ledger of the pico C ABI's package library: its
function bytes and zenoh-pico's, built as the same build, by AREA, each area's ratio held under a
ratchet (docs/c-abi-architecture.md, principle P9 and step 1 of its migration).

The citation is the open-debt item the pico ceiling is registered under: this gate is how that
debt is read area by area, and every row of its ledger is registered under it.

## Why this exists

The pico ceiling (deploy/pico_host_ceiling.json, read by capability_cost_gate.py) holds a case's
whole text to a ratio of zenoh-pico's. A total does not say where the bytes are: on 2026-11-23 the
package form read 2.22 times zenoh-pico in total while its areas read from 1.04 (the wire codec)
to 4.56 (the C ABI doors), and a change that grows one area while another shrinks moves the total
by their difference only. The architecture is judged area by area, so this gate is too: a change
that grows an area is refused in that area.

And one feature bundle does not say what the others cost. The ratio of a whole library grows with
its features (by the ceiling's rows, the nostd client read 0.94 times zenoh-pico on 2026-11-25 and
the cooperative peer 1.26 on 2026-11-26), so a ledger of the smallest client alone holds nothing of
what a feature adds. Each case of the ledger is a feature bundle, every area of each is held, and
`--per-feature` says what each feature adds to each area on both sides.

## What is read, and where it comes from

Each case of capability_cost_gate.py the ledger names (`cases`): the client in its package form,
the cooperative peer, each with its on-use form, and `pico-api-coop-nostd`, the Linux twin of the
Windows package's like-for-like library, whose features that gate reads from the profile the
Windows lane builds the library from. The cases are defined there and only named here, and a case
there says whether the ledger reads it (`Case.ledger`): the two lists are one, or the ledger is
refused (`rule_findings`). Each with its zenoh-pico reference,
built by that gate's own functions (`build`, `pico_reference_build`, `pico_reference_tree`) in
its environment (`build_env`): the same commands, the same target directory and the same
reference directory, so in Layer C1cs, after the cost gate built a case, neither is built a second
time. A library that holds a build path, that another linker wrote, or
whose strip moved its code (below) is no figure here, as it is no figure there.

Each is ONE build with its line tables, as the packaging entry builds a package
(`wz_package.ship_debug_env`; the reference with GCC's level 1, `LINE_TABLES_CFLAGS` of
`reference_build`). The cost gate measures that build with its debug information taken off
(`wz_package.strip_debug`), the file a deployer receives, and this gate reads the areas from the
line tables of the same build, so they describe the code measured and no other: a second build with
line tables beside one without them was measured to differ in its executable sections. Taking debug
sections off moves no code, and that is not taken on trust: the cost gate holds every executable
section of the stripped file (its name, its address and a digest of its bytes) to the build's
(`link_findings`).

What is code is what it was: the text symbols with a size (`nm --defined-only -S`, kinds t, T, w
and W). LLVM merges identical functions into aliases of one body, and the linker keeps every name
of an address, so the names of one address are ONE body, counted once at its largest size.

## Who wrote a byte

Fat LTO inlines a helper into its callers, so the bytes of a symbol are the code of every function
inlined into it. Read by symbol, the change that removed the GOT reads on 2026-11-25 took 13.6 KB
from the total and still showed the doors 5.2 KB larger: the helpers it let the compiler inline
into the `z_*` doors had moved there. So a body's bytes are read the way bloaty reads inlines:
each address goes to the innermost source location the line table (`.debug_line`) gives it, which
for inlined code is the file of the inlined function, and the FILE is placed by the owner rules.
The copies of a generic go to the file that defines it, as they go to its owner in the symbol
reading.

Inlined LANGUAGE RUNTIME code is the exception (owner's ruling, 2026-11-25), by one rule on both
sides. A byte whose line names a file of the runtime of the language it is written in goes to the
file of the innermost call in its inline chain written outside the runtime: the caller. Rust's
runtime is core, alloc, std and the crates they vendor (`/rustc/<hash>/library/..`); C's is the
toolchain's headers (`/usr/include`, a sysroot's or a cross C library's `include`, the
compiler's own `lib/gcc/../include`), where the C library's and libgcc's inline functions are
written. What `ptr::write`, `Option::map` or a slice index inlines into a wz function is that
function's code, as a fortified `memcpy` inlined into a zenoh-pico function is that function's.
Only a runtime function's own body, a function left out of line, keeps its file, and is language
support. A runtime macro expanded in a caller is not in the chain, but the toolchain collapses an
external macro's lines to its call site, so its bytes are the caller's line already.

The chain is the byte's FRAMES, read from `.debug_info`: the function whose code holds it
(DW_TAG_subprogram) and each call inlined into it (DW_TAG_inlined_subroutine), each by its
addresses (DW_AT_low_pc and DW_AT_high_pc, or DW_AT_ranges), an inlined call with the file of the
call (DW_AT_call_file) and each frame with the file its function is declared in (DW_AT_decl_file,
through DW_AT_abstract_origin and DW_AT_specification, in the line table of the unit that states
it, which under LTO can be another unit). The frames of a function the linker discarded are left
out, as its rows are. The walk goes from the innermost inlined call outwards and ends at the
function's own file; a call whose file the table does not name ends it, and the byte keeps its
file. GCC at `-g1` writes the functions and not their inline trees, so a zenoh-pico byte of a
toolchain header goes to the file of the function that holds it.

A byte the line table names no source for, a row of line 0 or a byte no row covers, is the code
of the innermost frame that holds it: the file its function is declared in, the compiler's own code
in a function (drop glue, a closure's shim, a piece of a panic path) being that function's. When
that function is the language runtime's, or no entry declares its file, the byte goes to its
caller by the same walk, and a runtime function's own body keeps the runtime's file. A byte no
frame gives a file (rustc's line tables only write no DW_AT_decl_file on a function) is its body's:
it goes to the area the body's symbols are placed in (the symbol reading below: its names' name
rules, else their owners' rules), else it is unclassified under the owner its names carry, so the
rule that owner lacks is what places it. Only a byte of a body whose names carry no owner and
which no name rule places (a C symbol of an object built without debug information, the C
runtime's start files) is UNATTRIBUTED: counted apart, in no area, and either library's
unattributed bytes over `unattributed_bytes_at_most` fail, naming the bodies that hold most. LLVM
gives line 0 to more code than GCC does, so reading it by its frame, then by its symbol, is what
keeps that difference out of the comparison, and the limit is what keeps the rest from taking
bytes out of wz's areas unseen. `--explain` says per area how many bytes of inlined runtime code,
how many bytes of no source line by their frame and how many by their body's symbols it counts.

The line tables are read from the build's bytes, DWARF 2 to 5, with `.debug_info` giving each
unit's compilation directory, which a relative path is read from. A sequence that starts outside
the library's executable sections is the table of a function the linker discarded (GNU ld writes
its address as 0) and is left out.

wz: the owner of a file is a crate::module path, as an owner rule names it. A file in a crate's
source tree (the directory of its library's root, found by the `Cargo.toml` above it under the
checkout or the cargo home the build normalization maps) is the module its path names: `a/b.rs`
and `a/b/mod.rs` are `crate::a::b`. The standard library's files
(`/rustc/<hash>/library/<crate>/src/..`) and those of the crates it vendors are read the same way
from their paths. A file outside every source tree is code a crate includes (the SCE output under
`out/`): it is the module whose `include!` brings it in, read in the sources of the crate
`out/<dir>` mirrors (`crates/<dir>`): an `include!` written out in its `mod` block, or a
`macro_rules!` that declares `mod $name` and includes `stringify!($name)` or a `$file` literal,
at each name its invocations list. A generated file whose code is inlined everywhere has no body
of its own, so this is the only reading that places it with its module. A file no source names is
the module its own functions are named in, the longest module path the v0 names of the bodies
that begin in it share, and one none of whose functions is a body of its own is the crate whose
directory under `out/` holds it.

wz's third-party collections are language support as zenoh-pico's are: `heapless` (the bounded
vector and string the no-heap build holds its tables in) is the counterpart of zenoh-pico's
`src/collections`, which its rules place in language, as they place `alloc` and `hashbrown`.

zenoh-pico: the owner of a file is its path in the export of the submodule the reference was built
from (`src/..`, `include/..`). A file outside the export is the C toolchain's,
`toolchain/<its path>`: the compiler's and the C library's headers, whose inline functions are
their callers' where they are inlined (above) and language support where they are left out of line.

## The symbol reading, beside it

Before the line tables, a whole body went to the area its NAMES were placed in (the area most of
them are placed in, a tie to the area the ledger lists first; a name rule first, and a symbol with
several owners placed only when the rules of all of them name one area). `--explain` still prints
what that reading gives each area beside the line reading. It costs nothing, the symbols being read
anyway, and it is kept: the difference between the two readings of an area is the code inlining
moved across its border. The owner of a symbol in it:

wz: the owner of a Rust symbol is read from its v0 mangling (RFC 2603), not from its demangled
text. It is the path of the item, and for an item of an impl block the module that wrote the
impl, which the mangling records and the demangled `<T as Trait>::f` does not: an impl written in
`wz_runtime_coop::session_drive` for `alloc::rc::Rc<..>` is the runtime's code, not alloc's. A
trait item with no impl (a default method's body, a compiler shim) is the trait's. Generic
arguments own nothing: `core::ptr::drop_glue::<wz_runtime_posix::stream::StreamReader>` is drop
glue, language support. A name that is not v0 (the C exports, and a symbol a toolchain mangled
another way) has no owner, and only a name rule places it.

zenoh-pico: the owner of a symbol is the source file that defines it. The definitions are read
from the export of the submodule the reference was built from: every header under include/ and
src/, and every .c file the build compiled, which the object files of its CMake target name. A
definition is a function head at column 0 whose parameter list is followed by its body (the
sources are clang-formatted, so a head is never indented). A name no head defines (one a macro
writes) is owned by the object file of the build that defines it, and a name several files define
narrows to the files the build compiled it in. A compiler clone (`.isra.0`, `.constprop.0`,
`.part.0`, `.cold`) is its function's.

## The rules are data

deploy/size_ledger.json holds, per side, `names` (regular expressions over a symbol's name with its
clone suffix removed; the first that matches, in the file's order, places it) and `owners`
(prefixes of an owner path, `crate::module` for wz and a file or directory for zenoh-pico; the
longest that matches at a segment boundary places it). A byte goes to the owner rule of its file,
but a byte of a body's OWN file (the file of the body's first row, where its function is written)
goes to the area a name rule gives the body when one does: a function a C macro writes, which the
line table places at the macro's expansion, and a symbol the toolchain requires keep the area their
name gives them, while what was inlined into them still goes by its own file. A byte whose file no
rule places is UNCLASSIFIED, and either library's unclassified bytes over
`unclassified_bytes_at_most` fail, naming the largest owners: a crate, module or file a change
brings is given an area in that commit. A rule that placed nothing in a run is printed, so a
renamed module is seen.

## The heap boundary

zenoh-pico's dynamic memory goes through the C library (`malloc`, `realloc` and `free` are
imports of its library), while wz's goes through cells of its own inside its library: an arena's
counted spans, a session's link cells, the byte tables links borrow, the process pools and the slot
an object is placed in. The two are compared in one area, `heap` (owner's ruling, 2026-11-30,
docs/design/size-boundary-and-job-ratchets.md): the wz owner rules of the cells name it, and on the
zenoh-pico side it holds the allocator zenoh-pico's image links, which the reference library does
not carry. That allocator is the ledger's `allocator`: picolibc's malloc family, vendored verbatim
under its `tree` and pinned by each file's sha256 (a file that differs fails before anything is
built), compiled by the reference's compiler with the flags of an object of the reference's shared
target (read from the `compile_commands.json` of its CMake tree, less zenoh-pico's defines, include
paths and outputs, `reference_compile_flags`) and two headers of macros and declarations that give
its files what picolibc's own headers would (`ALLOCATOR_CDEFS`, `ALLOCATOR_LOCK`). Each function of
its `api` the reference's library imports (`nm -D --undefined-only`) is forced into a shared link
of its archive with no C library (`-Wl,-u,NAME`), so the linker pulls what an image linking that C
library carries; a function imported that its files do not define fails. What the allocator calls
in turn (`memset`, `sbrk`, the lock hooks) stays the C library's and the platform's, as zenoh-pico's
own calls to them are. The image is read as the reference is, its addresses moved past every
address of the reference (`ALLOCATOR_ADDRESS_BASE`), and a file of its tree is owned
`allocator/<its path in the tree>`. The cost gate's reference and the text it reads are unchanged.

For one transition the ledger's `transition` says what the boundary before read: the area it adds,
the area each wz owner rule of it held before, and the zenoh-pico owner rules counted nowhere before
(null). Each case prints its areas and its total under that boundary beside the new ones
(`boundary_before`); the rows grade the new boundary only, under which no area but `heap` gains a
byte on either side.

## A boundary that moves

The areas are compared so that one work is counted in one area on both sides; where a side counts a
work in another area than the other, its owner rules move (docs/size/readings/work-census-sessions-driver.md
section 4). The ledger's `transition` then names, per side, each owner rule it moves with the area
that rule held, and the boundary before is read as above. A row's bound is a ratio of its area's
bytes, so a move that gives an area another work's bytes leaves its bound measuring nothing it was
set on. Each case's rows are restated on the new boundary by one build read on both
(`rebase_record`, printed by `--measure` and `--check` on `REBASE_LINE`): the transition's
`rebased` record states, per case, the tip of that build and every declared area's bytes before
and after as `[wz, pico]`, and for an area whose bytes moved and whose row has a reading, the
reading the row held (`was`); the row's reading is that reading moved by those bytes, and its bound
that reading's ratio rounded up, as every bound is. The check reads the record's arithmetic and that
the areas sum alike on both boundaries, so the whole image's bytes and ratio do not move
(`rebased_findings`), and `--ceilings` takes a ratchet that rises only as such a move from the
reading it held at the change's base, and only where the base's rules placed each moved rule in the
area the transition says (`moved_rows`). A red row stays red by the bytes it was over; a ratchet
moves down, or with its boundary.

## The jobs

An area's ratio holds the area's bytes, not where in it they are: a change that removes a body of
one job and writes its work again in another job of the same area lands at the area's ratio. So
each case is also read by JOB, a unit of work both libraries do (the session, the tasks, the
transports, the links, the codec, the doors, ...), and held per job
(docs/design/size-boundary-and-job-ratchets.md section 4). The ledger's `jobs` holds the jobs,
the families of a job that has them (the doors', from docs/design/edge-parity.md), and per side an
ordered table of rows: a byte goes to the first row whose `owner`, a regular expression, matches
its owner label (`piece_label`: a wz `crate::module`, a zenoh-pico file, or the label of a byte of
no source line) and whose `name`, when stated, matches a name of its body as `--bodies` shows it,
demangled (`job_of`, `job_names`). A SITE is code a side writes to be inlined at each place that
takes a lock or reads a cell (wz's `#[inline]` wrappers over its lock and its atomic cells,
zenoh-pico's `static inline` lock and atomic functions); the `sites` of `jobs` names their owners,
one regular expression over an owner label per side. A site's bytes inlined into code outside the
sites are read by the owner of that code, the first file they are inlined into that is no site's
(`inlined_callers`, `site_caller`), as a C lock function written in a session header counts at
the session: a site's bytes are the work of the place that calls it, on both sides by one rule. A
site's own code left out of line, and bytes whose caller's owner is not read, keep their owner, and
no area moves: the areas read every byte by its file as above. A byte of a job with families no
family row places is that
job's `other` family, and a byte no row places is the job `other`, reported and held like any
job, so an owner a change brings is seen, not dropped. A row narrowed by name states the cases it
places bytes in (`places_in`), and each case prints the bytes each such row placed: one that
places none of a case it names is a finding (`name_rows`), so a name that matches nothing, or
work that left a case, is seen, not read as bytes moved. zenoh-pico's rows
place the link and transport values and the scout doors of its `api.c` with connectivity and
scouting, where wz places the same work, so a job compares like with like.

Each case prints its jobs and families on both sides with their ratio, ceiling and target. A case
the ledger's `ceilings` names is held: each job's and family's wz bytes at most its ceiling, with no
tolerance (the wz build is reproducible, so a byte more is a byte a change brought); a reading
under it prints the lower ceilings to commit, unless a job of the case reads over its own: a
reading with a job over its ceiling lowers none (`lowered`); a null ceiling is unfilled and fails
with the value this run reads. The ceilings this run reads are printed in every mode, never above
the ledger's.
`--check` also compares the ledger's ceilings with the ledger at `WZ_SIZE_LEDGER_BASE`
(the last landing before HEAD when unset, `abi_register.landed_before`: on main itself `origin/main`
is the commit judged) and fails a ceiling raised, unfilled or dropped there
(`raised_ceilings`), so a ceiling only moves down; a base git cannot read is said and compares
nothing. `targets` are a design's bytes for a job or family, printed beside and never graded.

## The ratchet at every landing

`--landing ID...` reads the named cases as `--explain` does and grades their jobs alone, not their
area rows: each job, family and `other` at most its ceiling, and the reading valid (unclassified and
unattributed bytes within their limits, the frames record kept). It prints the reading on one line,
`size-ledger-landing: {...}` (the case, the day, the digest of its library and its wz bytes by
job), and the total of the jobs beside the sum of their ceilings and of their targets. Layer C1tw
runs it on the API twin at every tip of main the postsubmit tier judges
(docs/design/api-twin-reading-per-landing.md), so the landing that grows a job is the one its reading
fails at.

A case's ceilings are the last landed reading: the postsubmit sheriff reads that line from the
lane's log and commits each ceiling lowered to it (`lowered_text`, the one rule `lowered`, which the
printed ceilings follow too), and gate 0t takes that landing while a unit is red, since it lowers
ceilings and does nothing else (`lowers_only`). Its `targets` are zenoh-pico's bytes for each job,
which do not move; a job whose ceiling reaches its target prints `met`.

A ceiling moves up only as a commit's trailer says (COMMIT_FORMAT.md 3a; `raised_ceilings`):
`Size-Move: CASE FROM -> TO BYTES` raises TO by at most BYTES and asks FROM to fall by at least
BYTES (a family's bytes are its job's too); `Size-Profile: CASE` raises the case's ceilings when the
change moves the profile its features are read from (`profile_paths`); `Size-Rebase: CASE` sets
them to a reading, with the record it adds to the case's `rebases` (its date, the tip it was read
at and why). A case's first rebase is its own; each later one names the owner's decision that
allows it (`approved_by`, `owner YYYY-MM-DD`), and a record once written is never changed. A ledger
written before the list held its one record as `rebase`, and a base of that form is read as the
list of it (`rebases_of`). `--ceilings BASE..HEAD` reads that from git at both ends
with no build; pre-push gate 0s runs it on every landing. `--merge` is the ledger's merge driver
(`[land.merge.size-ledger]` in bx.toml): the text merges as git merges it, and each ceiling key by
itself, a ceiling both sides lowered taking the lower and any other value both sides changed
differently refusing.

## The ratchet

Each area of each case has a row, with the rule of a row of the pico ceiling (pico_host_ceiling.py,
the one implementation): locked at WIN, or `ratio_at_most`, the ratio of the reading it was set
from rounded up to four places, under the open-debt item it is registered under. A reading over its
row by more than the tolerance fails; one under it by more prints the tighter row to commit; an
area that reads WIN fails until its row is locked, and a locked area reads WIN or fails. A row
whose ratio is null is unfilled and fails with the row this run reads, and a case is added with
every row unfilled: its rows are set from `--measure`'s output, never written by hand. An area
that reads no byte on one side has no ratio and fails: its rules give that side none of its code.
The areas and the rules are the ledger's, one set for every case, so an area means one thing in
every bundle.

## One feature at a time

`--per-feature` steps from the ledger's `base_case` to each other case (or to the cases it names):
for each feature the case names, in its order, that the features before it do not already turn on,
it builds the base case's build (its profile and configuration files) with the features before it
and this one, and zenoh-pico with the switches those features answer (`pico_reference`, the same
derivation as every reference), and reads both by area as `--measure` does. Each step's
additions are printed by area on each side, with wz's addition over zenoh-pico's, then the
features by that excess, most first: a feature that costs wz more than it costs zenoh-pico is
named, and so is the area it costs it in. A feature zenoh-pico has no switch of adds nothing to
zenoh-pico, and says so. A step adds what the features before it make it cost, so the chain's
order is the case's; a build that turns on the same features as a step of another chain is read
once. It grades nothing, and the whole report goes to `size-ledger/per-feature-CASE.json` under the
cost gate's target directory. A step's library is kept under the cost gate's `shipped` tree in a
directory named by its id (`step_id`: the base case, the count of the features it builds and a
digest of their list, so the name stays within one file name's limit however long the chain), and
the list itself is in that directory's `features.txt`.

## What holds an area's bytes

`--explain` reads the same cases as `--measure` (the same builds, so after a measure it builds
nothing again) and says, for each area, what holds its bytes, and how many bytes the symbol reading
gives it, and how many bytes of inlined language runtime code it counts by their caller's file and
how many bytes of no source line by their frame's: on the wz side the owner modules and the source
files by bytes, the bodies by their bytes in the area with the name each is shown by and how many
other names its address carries, and the generic functions with more than one copy (a demangled
name with every generic argument list removed is one function); on the zenoh-pico side the source
files by bytes. Each owner (a wz module, a zenoh-pico file) also names the bodies that hold its
bytes, by its bytes in each: the largest few in the JSON with the sum of the rest, the largest
three in the tables, so code inlined into another owner's function is found by that function's
name. The unclassified and the unattributed bytes are explained as two areas of their own. The
tables print the head of each list; the whole lists go to `size-ledger/explain-<case>.json`
under the cost gate's target directory, with every source file of each side, its owner and how the
owner was read, and the report it replaces is kept beside it as `explain-<case>.previous.json`, so
two measurements diff. Its header names what was measured (`measured`, `measured_source`): the
commit and the tree of the checkout, its code tree (`code_tree`: the tree less readings and prose,
which a reading committed beside the code leaves as it was), and whether a tracked file differed
from them, so a report is read again from the tree it names and not from the date beside it.
The wz side of each area, and the whole wz library, are also split by who wrote their source: a
file under `out/` of the checkout is GENERATED (SCE's generator wrote it), one under `vendor/sce/`
is the SCE RUNTIME the generated code calls, any other file (wz's crates, the standard library,
the crates of the cargo home) is HAND-WRITTEN, and bytes of no source file are of no source line.
Inlined code is its file's here as in the areas, so a generated function inlined into a
hand-written one is generated bytes. The split grades nothing and moves no area: it is what says
whether a move of logic into a document (docs/c-abi-migration/sce-seam.md) took more bytes out of
the hand-written code than it added to the generated.
Names are demangled by `c++filt` (binutils, beside the `nm` this gate reads with), and shown
mangled when it cannot.

## A Windows DLL by area

`--explain --dll DLL CASE` reads a Windows DLL of one of the Windows cases of the ceiling table
(pico_windows_package.py) and its PDB by the same areas, rules and placing as above, the facts
read from CodeView in place of DWARF (pdb_facts.py, the one reader of a PDB): a byte's source is
the deepest inline site that covers it, else its procedure's line row; a procedure and each range
of a site are its frames; one body per address, as the linker folds identical functions. It prints
and keeps beside the Linux reports what holds each area, the DLL's text by part (functions, the
fill between them, the unwind table and records, the import and export tables, other read-only
data), adding up to the text the Windows rows read, and, for the like-for-like library, the excess
over its Linux twin by area and by owner. It grades nothing. docs/c-abi-migration/dll-explain.md
is the design.

## Where it runs

Layer C1cs, as the leg after the cost gate, whose builds it reads; it builds nothing of its own but
zenoh-pico's allocator, a few files compiled and linked beside each reference.
Each case `--check`, `--measure` or `--explain` reads leaves its FRAMES RECORD
(`frames-<case>.json.gz` beside the explain reports, `frames_path`): the frames of its wz build
as this gate read them for its areas, with the sha256 of that build's bytes and the commit and
tree it was built from (`measured_source`). inline_copies_gate.py,
the leg after this one, reads its inline copies from that record, so a case's `.debug_info` is
parsed once in the layer; a record that cannot be written is a finding.
With `--shards N --shard K`, or a part of the fleet (`--part case-<id>` or `--part shard-K-of-N`,
capability_cost_gate.py "The parts of the fleet"), a case is read only by the run the cost gate
deals it to, and every run checks the ledger itself, which needs no build. A case is read from its
own target directory (`capability_cost_gate.case_target`), where the cost gate built it and no other
case builds. `--per-feature` builds a library and a reference for each step, one after another in
the directory of the ledger's base case, so it is run by hand on one host and in no layer. Layer C0
runs `--selftest`, which holds the readers, the rules and the ratchet on synthetic input and the
committed ledger to its own rules.

Usage:
    size_ledger_gate.py --check [--shards N --shard K | --part P] [ID...]
                               read each case (or the named ones), grade every area against its row
    size_ledger_gate.py --measure [--shards N --shard K | --part P] [ID...]
                               read the same and print each table and the rows to commit
    size_ledger_gate.py --explain [--shards N --shard K | --part P] [--bodies RE] [--lines RE]
                               [ID...]
                               --measure, then what holds each area's bytes, kept as JSON; with
                               --bodies, every body an owner or the demangled name of matches,
                               whole: its bytes, its owners' and its name uncut; with --lines,
                               each body the demangled name of matches, its bytes by the file and
                               line each owner is read from (the case's lines read for this run)
    size_ledger_gate.py --landing ID...
                               --explain of the named cases, each job graded against its ceiling
                               and the reading printed on one line
    size_ledger_gate.py --ceilings BASE..HEAD
                               the job ceilings the change raises beyond its size trailers
    size_ledger_gate.py --merge BASE OURS THEIRS PATH [--marker-size=N]
                               the ledger's merge driver
    size_ledger_gate.py --explain --dll DLL [--pdb PDB] [--twin JSON] CASE
                               a Windows DLL of CASE by area, from its PDB, against its Linux twin
    size_ledger_gate.py --per-feature [ID...]
                               step from the base case to each case, one feature at a time
    size_ledger_gate.py --selftest

Exit codes: 0 the ledger holds, 1 a finding, 2 a usage error or a host that cannot build.
"""

from __future__ import annotations

import argparse
import bisect
import datetime
import gzip
import hashlib
import json
import os
import pathlib
import posixpath
import re
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass, field, replace

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import abi_register  # noqa: E402  (the last landing a checkout holds)
import build_normalization  # noqa: E402  (the prefixes a build's paths are mapped by)
import capability_cost_gate as cost  # noqa: E402  (the builds this gate reads, one copy)
import census_shard_plan  # noqa: E402  (the shard plan of Layer C1cs)
import elf_facts  # noqa: E402  (the one reader of an ELF's sections)
import lane_decl  # noqa: E402  (the entries of the lanes that read the ledger)
import pdb_facts  # noqa: E402  (the one reader of a PDB's streams)
import pico_windows_package  # noqa: E402  (the one PE reader, and the Windows cases)
import wz_config  # noqa: E402  (the declaration a reference is derived from)
from git_tree import glob_regex  # noqa: E402  (how a lane's declared glob matches a path)
from pico_host_ceiling import (  # noqa: E402  (the one rule of a ratio row)
    ceil_ratio, ceiling_reading, ceiling_row, ceiling_rows, format_row, grade_ceiling,
    load_ceiling, row_findings,
)

ROOT = pathlib.Path(__file__).resolve().parents[2]
LEDGER = ROOT / "deploy" / "size_ledger.json"
LEDGER_SCHEMA = 4
TABLE_KEYS = frozenset(("about", "schema", "cases", "base_case", "unclassified_bytes_at_most",
                        "unattributed_bytes_at_most", "areas", "rules", "allocator", "transition",
                        "jobs"))
SIDES = ("wz", "pico")
RULE_KINDS = ("names", "owners")
# The segment separator of an owner path on each side: a Rust path and a source path.
SEPARATOR = {"wz": "::", "pico": "/"}
OWNER_SHAPE = {
    "wz": re.compile(r"[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*"),
    "pico": re.compile(r"[A-Za-z0-9_+.-]+(?:/[A-Za-z0-9_+.-]+)*"),
}
AREA_ID = re.compile(r"[a-z][a-z0-9-]*")
# The symbol kinds of code: local and global text, and weak definitions.
TEXT_KINDS = frozenset("tTwW")
# Where the reference build keeps the objects of zenoh-pico's shared library target, under its
# CMake tree, and the library itself, under the reference directory (pico_reference_tree).
PICO_TARGET_OBJECTS = pathlib.Path("build") / "CMakeFiles" / "zenohpico_shared.dir"
PICO_LIBRARY = pathlib.Path("build") / "lib" / "libzenohpico.so"
# The source trees of the export whose headers can define a function.
PICO_HEADER_TREES = ("include", "src")
# How many unclassified bodies a finding names, largest first.
UNCLASSIFIED_NAMED = 12
MEASURE = "python3 scripts/lib/size_ledger_gate.py --measure"
# --per-feature: the report it keeps under the target directory, beside --explain's.
PER_FEATURE_SCHEMA = 1
# --per-feature: a step's id, which names its directory under the cost gate's `shipped` tree, is its
# base case, how many features it builds and a digest of their list (`step_id`), since a name
# joined from every feature passes the file system's limit on one name (`NAME_MAX`, 255 bytes
# on the file systems the gate runs on) past about eighteen of them. The list itself is kept in
# that directory (`STEP_FEATURES`, one feature a line, in the order the step builds them).
STEP_DIGEST_CHARS = 12
STEP_FEATURES = "features.txt"
NAME_MAX = 255
# --explain: how many rows each of its tables prints (the JSON keeps every row), the width a name
# is cut to there, the tool that demangles, and where the report goes under the target directory.
EXPLAIN_OWNERS = 30
EXPLAIN_SYMBOLS = 40
EXPLAIN_GENERICS = 30
EXPLAIN_FILES = 20
EXPLAIN_NAME_WIDTH = 140
# --explain: how many of an owner's bodies its row in the JSON names, largest first (the rest are
# summed so the row still adds up to the owner's bytes), and how many of them the tables print.
EXPLAIN_OWNER_SYMBOLS = 20
EXPLAIN_OWNER_SYMBOLS_SHOWN = 3
EXPLAIN_SCHEMA = 6
# The register fact_owner_gate holds: the layer of each crate above L3. --explain reads the wz
# bytes of each layer from it as a reading beside the areas, which grades nothing.
FACT_OWNERS = ROOT / "deploy" / "fact_owners.json"
# The wz bytes of no crate the register places: L3 and below, and bytes of no owner.
REST_OF_LAYERS = "(L3 and below, or no owner)"
DEMANGLER = "c++filt"
EXPLAIN_DIR = "size-ledger"
UNCLASSIFIED_AREA = "(unclassified)"
UNATTRIBUTED_AREA = "(unattributed)"
# How --explain names the bytes of a body no line row gives a source, and a source with no owner.
NO_LINE = "(no source line)"
# How --explain names bytes of no source line its body's symbols place and no owner of theirs names.
BY_SYMBOL = "(no source line, placed by its symbol)"
NO_OWNER = "(no owner)"
# The tree the SCE output is committed in, whose directories mirror those of `crates/`.
OUT_TREE = "out"
# The owner of a zenoh-pico reference's source outside the export: the C toolchain's headers.
TOOLCHAIN_OWNER = "toolchain"
# The owner of a source file of zenoh-pico's allocator, the directory of the reference it is built
# in, and the address its image is read at: past every address of a reference library, so no body
# of the one is read as a body of the other (module doc, "The heap boundary").
ALLOCATOR_OWNER = "allocator"
ALLOCATOR_BUILD = "allocator"
ALLOCATOR_ADDRESS_BASE = 1 << 48
ALLOCATOR_KEYS = frozenset(("about", "tree", "upstream", "tag", "commit", "api", "sources",
                            "files"))
TRANSITION_KEYS = frozenset(("about", "area", "wz", "pico", "rebased"))
# The keys of one case's record of a boundary that moves, and of one area's entry in it; the line
# `--measure` prints a case's record and its restated rows on (module doc, "A boundary that moves").
REBASED_KEYS = frozenset(("tip", "areas"))
REBASED_AREA_KEYS = frozenset(("before", "after", "was"))
REBASE_LINE = "size-ledger-rebase: "
C_NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
SHA256_HEX = re.compile(r"[0-9a-f]{64}")
COMMIT_ID = re.compile(r"[0-9a-f]{40}")
# The job a byte no row of its side places is in, and the family of a job's byte no family row
# places (module doc, "The jobs"); the keys of the ledger's `jobs`, of a row and of a case's
# ceilings; and the variable that names the ledger a change's ceilings are compared with.
JOB_OTHER = "other"
JOBS_KEYS = frozenset(("about", "ids", "families", "sites", "wz", "pico", "ceilings"))
JOB_ROW_KEYS = frozenset(("job", "family", "owner", "name", "places_in"))
CEILING_KEYS = frozenset(("date", "wz_at_most", "targets", "rebases"))
LEDGER_BASE_VARIABLE = "WZ_SIZE_LEDGER_BASE"
# How a source file's owner was read (module doc, "Who wrote a byte").
BY_PATH = "path"
BY_INCLUDE = "include site"
BY_FUNCTIONS = "functions"
BY_OUT_TREE = "out directory"
# The tree of the SCE submodule, which holds the runtimes the generated code calls.
SCE_TREE = "vendor/sce"
# Who wrote the bytes of a wz source file (`source_origin`), in the order --explain lists them;
# bytes of no source file are NO_LINE's.
GENERATED = "generated"
SCE_RUNTIME = "SCE runtime"
HAND_WRITTEN = "hand-written"
ORIGINS = (GENERATED, SCE_RUNTIME, HAND_WRITTEN, NO_LINE)


# ── who wrote a wz symbol: the v0 mangling ─────────────────────────────────────────────────────


class ManglingError(ValueError):
    """A name that does not read as the Rust v0 mangling."""


# RFC 2603: the one-letter basic types (`p` is the placeholder `_`), and the tags of a path.
_BASIC_TYPES = frozenset("abcdefhijlmnopstuvxyz")
_PATH_TAGS = frozenset("CMXYNI")
_HEX_DIGITS = frozenset("0123456789abcdef")


class _V0Reader:
    """One v0 symbol, the text after `_R`. Each production takes the index it starts at and returns
    the index after it; `path` returns the owner too. A back-reference names text before itself,
    so its target is read with the end of the text moved to the reference: a malformed one cannot
    loop."""

    def __init__(self, text: str) -> None:
        self.text = text
        self.end = len(text)

    def at(self, i: int) -> str:
        if i >= self.end:
            raise ManglingError("the name ends inside a production")
        return self.text[i]

    def base62(self, i: int) -> tuple[int, int]:
        if self.at(i) == "_":
            return 0, i + 1
        value = 0
        while (c := self.at(i)) != "_":
            if "0" <= c <= "9":
                digit = ord(c) - ord("0")
            elif "a" <= c <= "z":
                digit = ord(c) - ord("a") + 10
            elif "A" <= c <= "Z":
                digit = ord(c) - ord("A") + 36
            else:
                raise ManglingError(f"{c!r} is no base-62 digit")
            value = value * 62 + digit
            i += 1
        return value + 1, i + 1

    def disambiguator(self, i: int) -> int:
        return self.base62(i + 1)[1] if self.at(i) == "s" else i

    def identifier(self, i: int) -> tuple[str, int]:
        punycode = self.at(i) == "u"
        if punycode:
            i += 1
        start = i
        if self.at(i) == "0":
            i += 1
        else:
            while i < self.end and "0" <= self.text[i] <= "9":
                i += 1
        if i == start:
            raise ManglingError("an identifier without its length")
        length = int(self.text[start:i])
        if i < self.end and self.text[i] == "_":
            i += 1
        if i + length > self.end:
            raise ManglingError("an identifier runs past the name")
        name = self.text[i:i + length]
        return (f"punycode:{name}" if punycode else name), i + length

    def backref(self, i: int) -> tuple[int, int]:
        target, after = self.base62(i + 1)
        if target >= i:
            raise ManglingError("a back-reference that does not point back")
        return target, after

    def path(self, i: int) -> tuple[tuple[str, ...], int]:
        tag = self.at(i)
        if tag == "C":
            name, i = self.identifier(self.disambiguator(i + 1))
            return (name,), i
        if tag == "M":
            owner, i = self.path(self.disambiguator(i + 1))
            return owner, self.type(i)
        if tag == "X":
            owner, i = self.path(self.disambiguator(i + 1))
            return owner, self.path(self.type(i))[1]
        if tag == "Y":
            return self.path(self.type(i + 1))
        if tag == "N":
            namespace = self.at(i + 1)
            owner, i = self.path(i + 2)
            name, i = self.identifier(self.disambiguator(i))
            # A closure or a shim (an upper-case namespace) is its parent's code.
            return (owner + (name,) if namespace.islower() and name else owner), i
        if tag == "I":
            owner, i = self.path(i + 1)
            while self.at(i) != "E":
                i = self.generic_arg(i)
            return owner, i + 1
        if tag == "B":
            target, after = self.backref(i)
            saved, self.end = self.end, i
            try:
                owner = self.path(target)[0]
            finally:
                self.end = saved
            return owner, after
        raise ManglingError(f"{tag!r} begins no path")

    def generic_arg(self, i: int) -> int:
        tag = self.at(i)
        if tag == "L":
            return self.base62(i + 1)[1]
        if tag == "K":
            return self.const(i + 1)
        return self.type(i)

    def type(self, i: int) -> int:
        tag = self.at(i)
        if tag in _BASIC_TYPES:
            return i + 1
        if tag in _PATH_TAGS:
            return self.path(i)[1]
        if tag == "B":
            return self.backref(i)[1]
        if tag in ("S", "P", "O"):
            return self.type(i + 1)
        if tag in ("R", "Q"):
            i += 1
            if self.at(i) == "L":
                i = self.base62(i + 1)[1]
            return self.type(i)
        if tag == "A":
            return self.const(self.type(i + 1))
        if tag == "T":
            i += 1
            while self.at(i) != "E":
                i = self.type(i)
            return i + 1
        if tag == "F":
            return self.fn_sig(i + 1)
        if tag == "D":
            return self.dyn_bounds(i + 1)
        raise ManglingError(f"{tag!r} begins no type")

    def fn_sig(self, i: int) -> int:
        if self.at(i) == "G":
            i = self.base62(i + 1)[1]
        if self.at(i) == "U":
            i += 1
        if self.at(i) == "K":
            i += 1
            i = i + 1 if self.at(i) == "C" else self.identifier(i)[1]
        while self.at(i) != "E":
            i = self.type(i)
        return self.type(i + 1)

    def dyn_bounds(self, i: int) -> int:
        if self.at(i) == "G":
            i = self.base62(i + 1)[1]
        while self.at(i) != "E":
            i = self.path(i)[1]
            while self.at(i) == "p":
                i = self.type(self.identifier(i + 1)[1])
        i += 1
        if self.at(i) != "L":
            raise ManglingError("a dyn type without its lifetime")
        return self.base62(i + 1)[1]

    def const(self, i: int) -> int:
        tag = self.at(i)
        if tag == "p":
            return i + 1
        if tag == "B":
            return self.backref(i)[1]
        i = self.type(i)
        if self.at(i) == "n":
            i += 1
        while self.at(i) in _HEX_DIGITS:
            i += 1
        if self.at(i) != "_":
            raise ManglingError("a constant without its terminator")
        return i + 1


def v0_owner(symbol: str) -> tuple[str, ...]:
    """The path of what wrote a v0 symbol (module doc, "Who wrote a symbol"): the item's path, an
    impl item's impl module, a trait item's trait. A suffix after the first `.` (`.llvm.<n>`) is
    the toolchain's, and the instantiating crate after the path is not an owner."""
    text = symbol.split(".", 1)[0]
    if not text.startswith("_R"):
        raise ManglingError("not a v0 name")
    reader = _V0Reader(text[2:])
    i = 0
    while i < reader.end and "0" <= reader.text[i] <= "9":
        i += 1  # the encoding version, which no toolchain writes yet
    try:
        owner, i = reader.path(i)
        if i < reader.end:
            i = reader.path(i)[1]
    except RecursionError as e:
        raise ManglingError("nested deeper than this reader follows") from e
    if i != reader.end:
        raise ManglingError("text after the instantiating crate")
    return owner


# ── who wrote a zenoh-pico symbol: the source that defines it ──────────────────────────────────

_C_KEYWORDS = frozenset(("if", "for", "while", "switch", "return", "sizeof", "defined", "do",
                         "else", "case"))
# A function head at column 0: the declarator's name and the parenthesis after it.
_C_HEAD = re.compile(r"^(?![\s#])[^;{}()=\n]*?\b([A-Za-z_][A-Za-z0-9_]*)\s*\(", re.M)
_C_ATTRIBUTE = re.compile(r"\b(?:__attribute__|__declspec)\s*\(")
_NOT_NEWLINE = re.compile(r"[^\n]")


def strip_c(text: str) -> str:
    """C text with its comments blanked, its string and character literals emptied and its
    preprocessor lines removed, newlines kept, so what stood at column 0 still does."""
    out: list[str] = []
    i, n, line_start = 0, len(text), True
    while i < n:
        if line_start:
            j = i
            while j < n and text[j] in " \t":
                j += 1
            if j < n and text[j] == "#":
                while j < n and text[j] != "\n":
                    if text.startswith("\\\n", j):
                        j += 2
                    elif text.startswith("/*", j):
                        close = text.find("*/", j + 2)
                        j = n if close < 0 else close + 2
                    else:
                        j += 1
                out.append("\n")
                i = j + 1
                continue
        c = text[i]
        if text.startswith("//", i):
            close = text.find("\n", i)
            i = n if close < 0 else close
            line_start = False
            continue
        if text.startswith("/*", i):
            close = text.find("*/", i + 2)
            end = n if close < 0 else close + 2
            out.append(_NOT_NEWLINE.sub(" ", text[i:end]))
            i = end
            line_start = False
            continue
        if c in "\"'":
            j = i + 1
            while j < n and text[j] != c and text[j] != "\n":
                j += 2 if text[j] == "\\" else 1
            out.append(c + c)
            i = j + 1
            line_start = False
            continue
        out.append(c)
        line_start = c == "\n"
        i += 1
    return "".join(out)


def strip_attributes(code: str) -> str:
    """`code` with every `__attribute__((..))` and `__declspec(..)` removed, with the blanks after
    it, so a head that opened with one starts at column 0 like any other."""
    out: list[str] = []
    i = 0
    while (m := _C_ATTRIBUTE.search(code, i)) is not None:
        out.append(code[i:m.start()])
        j, depth = m.end(), 1
        while j < len(code) and depth:
            if code[j] == "(":
                depth += 1
            elif code[j] == ")":
                depth -= 1
            j += 1
        while j < len(code) and code[j] in " \t":
            j += 1
        out.append("\n" * code.count("\n", m.start(), j))
        i = j
    out.append(code[i:])
    return "".join(out)


def _opens_body(code: str, i: int) -> bool:
    """Whether the parameter list whose `(` ends before `i` closes and is followed by a body."""
    depth = 1
    while i < len(code) and depth:
        c = code[i]
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif c in "{};":
            return False
        i += 1
    while i < len(code) and code[i].isspace():
        i += 1
    return depth == 0 and i < len(code) and code[i] == "{"


def c_definitions(text: str) -> set[str]:
    """The functions a C file defines at column 0."""
    code = strip_attributes(strip_c(text))
    return {m.group(1) for m in _C_HEAD.finditer(code)
            if m.group(1) not in _C_KEYWORDS and _opens_body(code, m.end())}


def pico_definitions(src: pathlib.Path, compiled: Iterable[str]) -> dict[str, set[str]]:
    """Each function name the export at `src` defines -> the files that define it: the headers of
    its include/ and src/ trees and the .c files of `compiled` (paths relative to `src`)."""
    files = set(compiled)
    for tree in PICO_HEADER_TREES:
        if (src / tree).is_dir():
            files |= {p.relative_to(src).as_posix() for p in (src / tree).rglob("*.h")}
    owners: dict[str, set[str]] = {}
    for rel in sorted(files):
        path = src / rel
        if path.is_file():
            for name in c_definitions(path.read_text(encoding="utf-8", errors="replace")):
                owners.setdefault(name, set()).add(rel)
    return owners


def clone_base(name: str) -> str:
    """The function a symbol is a part or a clone of: its name before the first `.`."""
    return name.split(".", 1)[0]


def object_owners(listing: str, objects_dir: str) -> dict[str, set[str]]:
    """Each text symbol of an `nm -A --defined-only` listing of the objects under `objects_dir` ->
    the sources whose objects define it (`src/api/api.c` for `<objects_dir>/src/api/api.c.o`)."""
    prefix = objects_dir.rstrip("/") + "/"
    owners: dict[str, set[str]] = {}
    for line in listing.splitlines():
        where, sep, rest = line.rpartition(":")
        parts = rest.split()
        if not sep or len(parts) != 3 or parts[1] not in TEXT_KINDS:
            continue
        rel = where[len(prefix):] if where.startswith(prefix) else where
        if rel.endswith(".o"):
            rel = rel[:-2]
        owners.setdefault(clone_base(parts[2]), set()).add(rel)
    return owners


def pico_owners(base: str, definitions: Mapping[str, set[str]],
                built: Mapping[str, set[str]]) -> set[str]:
    """The files that wrote `base`: those that define it and the build compiled it in, else those
    that define it (a header's inline function, which no object names as its file), else the
    objects that define it (a name a macro writes)."""
    parsed = definitions.get(base, set())
    objects = built.get(base, set())
    return (parsed & objects) or set(parsed) or set(objects)


# ── the symbols of a library ───────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Symbol:
    address: int
    size: int
    name: str
    owners: tuple[str, ...] = ()


def text_symbols(listing: str) -> list[tuple[int, int, str]]:
    """(address, size, name) of each sized text symbol of an `nm --defined-only -S` listing."""
    out: list[tuple[int, int, str]] = []
    for line in listing.splitlines():
        parts = line.split(None, 3)
        if len(parts) != 4 or parts[2] not in TEXT_KINDS:
            continue
        try:
            address, size = int(parts[0], 16), int(parts[1], 16)
        except ValueError:
            continue
        if size:
            out.append((address, size, parts[3]))
    return out


def wz_symbols(listing: str) -> tuple[list[Symbol], list[str]]:
    """The text symbols of the wz library with their owners, and the `_R` names that do not
    read."""
    symbols: list[Symbol] = []
    unread: list[str] = []
    for address, size, name in text_symbols(listing):
        owners: tuple[str, ...] = ()
        if name.startswith("_R"):
            try:
                owners = ("::".join(v0_owner(name)),)
            except ManglingError:
                unread.append(name)
        symbols.append(Symbol(address, size, name, owners))
    return symbols, unread


def pico_symbols(listing: str, definitions: Mapping[str, set[str]],
                 built: Mapping[str, set[str]]) -> list[Symbol]:
    return [Symbol(address, size, name,
                   tuple(sorted(pico_owners(clone_base(name), definitions, built))))
            for address, size, name in text_symbols(listing)]


# ── the line tables of a library: which source each byte of code came from ───────────────────

SHF_EXECINSTR = elf_facts.SHF_EXECINSTR
SHF_COMPRESSED = 0x800
ELFCOMPRESS_ZLIB = 1
# The sections the line reader reads: the tables, the units that name their directories and hold
# the functions and their inline trees, the strings either can point into, and the address and
# range tables a frame's addresses are read from.
DWARF_SECTIONS = (".debug_line", ".debug_info", ".debug_abbrev", ".debug_str", ".debug_line_str",
                  ".debug_str_offsets", ".debug_addr", ".debug_ranges", ".debug_rnglists")
DW_TAG_INLINED_SUBROUTINE = 0x1D
DW_TAG_COMPILE_UNIT = 0x11
DW_TAG_SUBPROGRAM = 0x2E
DW_TAG_PARTIAL_UNIT = 0x3C
DW_UT_COMPILE = 1
DW_UT_PARTIAL = 3
DW_AT_NAME = 0x03
DW_AT_STMT_LIST = 0x10
DW_AT_LOW_PC = 0x11
DW_AT_HIGH_PC = 0x12
DW_AT_COMP_DIR = 0x1B
DW_AT_RANGES = 0x55
DW_AT_CALL_FILE = 0x58
DW_AT_CALL_LINE = 0x59
DW_AT_DECL_FILE = 0x3A
DW_AT_ABSTRACT_ORIGIN = 0x31
DW_AT_SPECIFICATION = 0x47
DW_AT_LINKAGE_NAME = 0x6E
DW_AT_STR_OFFSETS_BASE = 0x72
DW_AT_ADDR_BASE = 0x73
DW_AT_RNGLISTS_BASE = 0x74
DW_AT_MIPS_LINKAGE_NAME = 0x2007
# The attributes the frame reader keeps of an entry: where its code is, the file and the line of its
# call, the file its function is declared in, the function's names, the entries that state what it
# does not, and the unit's string offsets, which a name of an indexed string form is read through.
_FRAME_ATTRIBUTES = frozenset((DW_AT_STMT_LIST, DW_AT_LOW_PC, DW_AT_HIGH_PC, DW_AT_RANGES,
                               DW_AT_CALL_FILE, DW_AT_CALL_LINE, DW_AT_ADDR_BASE,
                               DW_AT_RNGLISTS_BASE, DW_AT_DECL_FILE, DW_AT_ABSTRACT_ORIGIN,
                               DW_AT_SPECIFICATION, DW_AT_NAME, DW_AT_LINKAGE_NAME,
                               DW_AT_MIPS_LINKAGE_NAME, DW_AT_STR_OFFSETS_BASE))
# A function's names, the symbol's first: the linkage name (DWARF 4 and later, and the vendor
# attribute toolchains wrote before it), then the name the source gives it.
_LINKAGE_ATTRIBUTES = (DW_AT_LINKAGE_NAME, DW_AT_MIPS_LINKAGE_NAME)
DW_FORM_ADDR = 0x01
DW_FORM_REF_ADDR = 0x10
# ref1, ref2, ref4, ref8 and ref_udata: an offset from the start of the entry's own unit.
_UNIT_REF_FORMS = frozenset((0x11, 0x12, 0x13, 0x14, 0x15))
DW_FORM_RNGLISTX = 0x23
# addrx, addrx1 to addrx4: an index into the unit's table of .debug_addr.
_ADDRX_FORMS = frozenset((0x1B, 0x29, 0x2A, 0x2B, 0x2C))
DW_LNCT_PATH = 1
DW_LNCT_DIRECTORY_INDEX = 2
# The forms whose value is a fixed number of bytes (DWARF 5, section 7.5.6).
_FIXED_FORMS = {0x05: 2, 0x06: 4, 0x07: 8, 0x0B: 1, 0x0C: 1, 0x11: 1, 0x12: 2, 0x13: 4, 0x14: 8,
                0x1C: 4, 0x1E: 16, 0x20: 8, 0x24: 8, 0x29: 1, 0x2A: 2, 0x2B: 3, 0x2C: 4}
_STRX_FORMS = {0x25: 1, 0x26: 2, 0x27: 3, 0x28: 4}


class DwarfError(ValueError):
    """Line tables this reader cannot read; the message says where."""


class _Cursor:
    """A read position in one DWARF section, which no read takes past `end`."""

    def __init__(self, data: bytes, little: bool, at: int = 0) -> None:
        self.data = data
        self.little = little
        self.pos = at
        self.end = len(data)

    def take(self, n: int) -> bytes:
        if n < 0 or self.pos + n > self.end:
            raise DwarfError(f"a field at {self.pos:#x} runs past its unit")
        out = self.data[self.pos:self.pos + n]
        self.pos += n
        return out

    def u(self, n: int) -> int:
        return int.from_bytes(self.take(n), "little" if self.little else "big")

    def s8(self) -> int:
        value = self.u(1)
        return value - 256 if value >= 128 else value

    def uleb(self) -> int:
        value = shift = 0
        while True:
            byte = self.u(1)
            value |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                return value

    def sleb(self) -> int:
        value = shift = 0
        while True:
            byte = self.u(1)
            value |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                return value - (1 << shift) if byte & 0x40 else value

    def cstr(self) -> str:
        stop = self.data.find(b"\x00", self.pos, self.end)
        if stop < 0:
            raise DwarfError(f"a string at {self.pos:#x} runs past its unit")
        text = self.data[self.pos:stop].decode("utf-8", "replace")
        self.pos = stop + 1
        return text

    def unit(self) -> tuple[int, int]:
        """Read a unit's length, bound the cursor to the unit, and return the unit's end and the
        size of its offsets (4, or 8 in the 64-bit format)."""
        length, size = self.u(4), 4
        if length == 0xFFFFFFFF:
            length, size = self.u(8), 8
        elif length >= 0xFFFFFFF0:
            raise DwarfError(f"a unit at {self.pos - 4:#x} has the reserved length {length:#x}")
        end = self.pos + length
        if end > len(self.data):
            raise DwarfError(f"a unit at {self.pos - size:#x} runs past its section")
        self.end = end
        return end, size


def _string_at(sections: Mapping[str, bytes], name: str, offset: int) -> str:
    data = sections.get(name, b"")
    stop = data.find(b"\x00", offset)
    if not 0 <= offset < len(data) or stop < 0:
        raise DwarfError(f"a string at {offset:#x} lies outside {name}")
    return data[offset:stop].decode("utf-8", "replace")


def _form_value(cur: _Cursor, form: int, offsets: int, address: int,
                sections: Mapping[str, bytes], implicit: int = 0) -> object:
    """The value of one attribute: an int, a str, ("strx", n) for the n-th string of the unit's
    string offsets, or None for a value this reader does not keep (a block, a supplementary
    string)."""
    if form == 0x16:  # indirect: the form comes first
        return _form_value(cur, cur.uleb(), offsets, address, sections, implicit)
    if form == 0x08:
        return cur.cstr()
    if form == 0x0E:
        return _string_at(sections, ".debug_str", cur.u(offsets))
    if form == 0x1F:
        return _string_at(sections, ".debug_line_str", cur.u(offsets))
    if form == 0x1A:
        return ("strx", cur.uleb())
    if form in _STRX_FORMS:
        return ("strx", cur.u(_STRX_FORMS[form]))
    if form == 0x01:
        return cur.u(address)
    if form in (0x10, 0x17, 0x1D):  # ref_addr, sec_offset, strp_sup
        return cur.u(offsets)
    if form in _FIXED_FORMS:
        return cur.u(_FIXED_FORMS[form])
    if form == 0x0D:
        return cur.sleb()
    if form in (0x0F, 0x15, 0x1B, 0x22, 0x23):  # udata, ref_udata, addrx, loclistx, rnglistx
        return cur.uleb()
    if form == 0x19:  # flag_present
        return 1
    if form == 0x21:  # implicit_const: the value is the abbreviation's
        return implicit
    if form in (0x09, 0x18):  # block, exprloc
        cur.take(cur.uleb())
        return None
    if form in (0x0A, 0x03, 0x04):  # block1, block2, block4
        cur.take(cur.u({0x0A: 1, 0x03: 2, 0x04: 4}[form]))
        return None
    raise DwarfError(f"the form {form:#x} at {cur.pos:#x} is no form of DWARF 2 to 5")


Abbreviation = tuple[int, bool, list[tuple[int, int, int]]]


def _abbreviations(data: bytes, offset: int) -> dict[int, Abbreviation]:
    """The abbreviation table at `offset` of `.debug_abbrev`: each code -> its tag, whether its
    entry has children, and its (attribute, form, implicit constant) list."""
    cur = _Cursor(data, True, offset)
    table: dict[int, Abbreviation] = {}
    while (code := cur.uleb()) != 0:
        tag = cur.uleb()
        children = cur.u(1) != 0
        attributes: list[tuple[int, int, int]] = []
        while True:
            name, form = cur.uleb(), cur.uleb()
            implicit = cur.sleb() if form == 0x21 else 0
            if name == 0 and form == 0:
                break
            attributes.append((name, form, implicit))
        table[code] = (tag, children, attributes)
    return table


@dataclass(frozen=True)
class _Unit:
    """The header of one unit of `.debug_info`: where it starts and ends, the size of its offsets,
    its version, its kind (DW_UT_*; a unit of DWARF 2 to 4 is a compile unit), the size of its
    addresses, its abbreviation table's offset in `.debug_abbrev` and where its first entry is."""
    at: int
    end: int
    offsets: int
    version: int
    kind: int
    address: int
    abbrev: int
    entries: int


def _units(info: bytes, little: bool) -> Iterator[_Unit]:
    """Each unit of `.debug_info`, in order."""
    at = 0
    while at < len(info):
        cur = _Cursor(info, little, at)
        end, offsets = cur.unit()
        version = cur.u(2)
        kind = DW_UT_COMPILE
        if version >= 5:
            kind, address, table_at = cur.u(1), cur.u(1), cur.u(offsets)
            if kind in (2, 6):  # a type unit: its signature and its type's offset
                cur.take(8 + offsets)
            elif kind in (4, 5):  # a skeleton or split unit: its id
                cur.take(8)
        elif version >= 2:
            table_at, address = cur.u(offsets), cur.u(1)
        else:
            raise DwarfError(f"the unit at {at:#x} of .debug_info is DWARF version {version}")
        yield _Unit(at, end, offsets, version, kind, address, table_at, cur.pos)
        at = end


def _unit_cursor(info: bytes, little: bool, unit: _Unit) -> _Cursor:
    """A cursor at the unit's first entry, which no read takes past the unit."""
    cur = _Cursor(info, little, unit.entries)
    cur.end = unit.end
    return cur


def _shape(tables: dict[int, dict[int, Abbreviation]], abbrev: bytes, unit: _Unit,
           code: int) -> Abbreviation:
    """The abbreviation `code` of the unit's table, read once per table."""
    if unit.abbrev not in tables:
        tables[unit.abbrev] = _abbreviations(abbrev, unit.abbrev)
    if code not in tables[unit.abbrev]:
        raise DwarfError(f"the unit at {unit.at:#x} of .debug_info uses the abbreviation {code}, "
                         f"which its table does not have")
    return tables[unit.abbrev][code]


def unit_directories(sections: Mapping[str, bytes], little: bool) -> dict[int, str]:
    """Each line table's offset in `.debug_line` -> the compilation directory of the unit of
    `.debug_info` that names it (DW_AT_stmt_list, DW_AT_comp_dir), read from each unit's first
    entry."""
    info = sections.get(".debug_info", b"")
    abbrev = sections.get(".debug_abbrev", b"")
    tables: dict[int, dict[int, Abbreviation]] = {}
    out: dict[int, str] = {}
    for unit in _units(info, little):
        cur = _unit_cursor(info, little, unit)
        code = cur.uleb()
        if code:
            values = {name: _form_value(cur, form, unit.offsets, unit.address, sections, implicit)
                      for name, form, implicit in _shape(tables, abbrev, unit, code)[2]}
            directory = values.get(DW_AT_COMP_DIR)
            if isinstance(directory, tuple):
                base = values.get(DW_AT_STR_OFFSETS_BASE)
                directory = (_strx(sections, base, directory[1], unit.offsets, little)
                             if isinstance(base, int) else None)
            stmt = values.get(DW_AT_STMT_LIST)
            if isinstance(stmt, int) and isinstance(directory, str):
                out[stmt] = directory
    return out


def _strx(sections: Mapping[str, bytes], base: int, index: int, offsets: int, little: bool) -> str:
    cur = _Cursor(sections.get(".debug_str_offsets", b""), little, base + index * offsets)
    return _string_at(sections, ".debug_str", cur.u(offsets))


@dataclass(frozen=True)
class LineRow:
    """A row of a line table: the address it starts at, the source it names (None for a row of line
    0 or a file index the table has no file for) and its line."""
    address: int
    source: str | None
    line: int


def _full_path(name: str, directory: str | None, base: str | None,
               names: build_normalization.ShipNames | None = None) -> str:
    """A table's file name made absolute where its directory and the unit's directory allow, with
    `..` resolved: an `include!` of `crates/x/../../out/y.rs` is `out/y.rs`. In a library built
    by the packaging rule (`names`, its inverse) a path the rule wrote whole (a file's name, a path
    under a token) is joined to no directory, and the path is read back as the gate's rule writes it
    before `..` is resolved, since a `..` after a token belongs to the token's directory; a name or
    a token the rule did not give refuses the reading."""
    def whole(path: str) -> bool:
        return posixpath.isabs(path) or (names is not None and names.rooted(path))

    path = name
    if not whole(path) and directory:
        path = posixpath.join(directory, path)
    if not whole(path) and base:
        path = posixpath.join(base, path)
    if names is not None:
        try:
            path = names.source(path)
        except build_normalization.NormalizationError as e:
            raise DwarfError(f"a line table names {path!r}, which the library's packaging rule "
                             f"does not read back: {e}") from e
    return posixpath.normpath(path)


LineSequence = tuple[list[LineRow], int]
FileNames = Callable[[int], "str | None"]


def _no_file(index: int) -> str | None:
    """The file names of a line table with no files."""
    return None


def line_table(data: bytes, at: int, little: bool, base: str | None,
               sections: Mapping[str, bytes],
               names: build_normalization.ShipNames | None = None
               ) -> tuple[list[LineSequence], int, FileNames]:
    """The sequences of the line table at `at` of `.debug_line`, each its rows and the address it
    ends at, the offset of the next table, and the table's file names: a file index (a row's, or
    an inlined call's DW_AT_call_file) -> its path, None for an index the table has no file for.
    `base` is the unit's compilation directory; `names` the inverse of the packaging rule the
    library was built by (`_full_path`), None for a build by the gate's rule."""
    cur = _Cursor(data, little, at)
    end, offsets = cur.unit()
    if end == cur.pos:
        return [], end, _no_file
    version = cur.u(2)
    if not 2 <= version <= 5:
        raise DwarfError(f"the line table at {at:#x} is DWARF version {version}")
    address_size = 8
    if version >= 5:
        address_size = cur.u(1)
        cur.u(1)  # the segment selector's size
    program = cur.u(offsets)
    program += cur.pos
    unit_length = cur.u(1)
    ops_per_unit = cur.u(1) if version >= 4 else 1
    cur.u(1)  # whether a row is a statement by default, which says nothing of its source
    line_base, line_range, opcode_base = cur.s8(), cur.u(1), cur.u(1)
    if line_range == 0 or ops_per_unit == 0 or opcode_base == 0:
        raise DwarfError(f"the line table at {at:#x} has a zero line range, operation count or "
                         f"opcode base")
    operands = [cur.u(1) for _ in range(opcode_base - 1)]
    files: list[tuple[str, str | None]] = []  # (name, directory) in the table's own numbering
    include: list[str] = []  # the directories of DWARF 2 to 4, numbered from 1
    if version >= 5:
        directories: list[str | None] = []
        for entry in _entries(cur, offsets, address_size, sections):
            path = entry.get(DW_LNCT_PATH)
            directories.append(path if isinstance(path, str) else None)
        if base is None and directories and directories[0]:
            base = directories[0]
        for entry in _entries(cur, offsets, address_size, sections):
            path, index = entry.get(DW_LNCT_PATH), entry.get(DW_LNCT_DIRECTORY_INDEX, 0)
            directory = (directories[index] if isinstance(index, int)
                         and 0 <= index < len(directories) else None)
            files.append((path if isinstance(path, str) else "", directory))
        first_file = 0
    else:
        while text := cur.cstr():
            include.append(text)
        while name := cur.cstr():
            index = cur.uleb()
            cur.uleb()  # the modification time
            cur.uleb()  # the length
            files.append((name, include[index - 1] if 0 < index <= len(include) else None))
        first_file = 1
    paths: dict[int, str | None] = {}

    def source(index: int) -> str | None:
        if index not in paths:
            at_ = index - first_file
            paths[index] = (_full_path(files[at_][0], files[at_][1], base, names)
                            if 0 <= at_ < len(files) and files[at_][0] else None)
        return paths[index]

    sequences: list[tuple[list[LineRow], int]] = []
    rows: list[LineRow] = []
    address, op_index, file_index, line = 0, 0, 1, 1

    def advance(operation: int) -> None:
        nonlocal address, op_index
        if ops_per_unit == 1:
            address += unit_length * operation
        else:
            address += unit_length * ((op_index + operation) // ops_per_unit)
            op_index = (op_index + operation) % ops_per_unit

    def emit() -> None:
        rows.append(LineRow(address, source(file_index) if line else None, line))

    cur.pos = program
    while cur.pos < end:
        op = cur.u(1)
        if op >= opcode_base:
            step = op - opcode_base
            advance(step // line_range)
            line += line_base + step % line_range
            emit()
        elif op == 0:
            length = cur.uleb()
            stop = cur.pos + length
            sub = cur.u(1) if length else 0
            if sub == 1:  # the end of a sequence: its end address, then the state is reset
                sequences.append((rows, address))
                rows = []
                address, op_index, file_index, line = 0, 0, 1, 1
            elif sub == 2:
                address, op_index = cur.u(length - 1), 0
            elif sub == 3:  # a file defined in the program (DWARF 2 to 4)
                name = cur.cstr()
                index = cur.uleb()
                files.append((name, include[index - 1] if 0 < index <= len(include) else None))
            cur.pos = stop
        elif op == 1:
            emit()
        elif op == 2:
            advance(cur.uleb())
        elif op == 3:
            line += cur.sleb()
        elif op == 4:
            file_index = cur.uleb()
        elif op == 8:
            advance((255 - opcode_base) // line_range)
        elif op == 9:
            address += cur.u(2)
            op_index = 0
        else:  # the column, the statement and block flags, the ISA: nothing of the source
            for _ in range(operands[op - 1]):
                cur.uleb()
    return sequences, end, source


def _entries(cur: _Cursor, offsets: int, address: int,
             sections: Mapping[str, bytes]) -> list[dict[int, object]]:
    """A DWARF 5 directory or file name table: its entry format, then its entries."""
    formats = [(cur.uleb(), cur.uleb()) for _ in range(cur.u(1))]
    return [{content: _form_value(cur, form, offsets, address, sections)
             for content, form in formats} for _ in range(cur.uleb())]


def line_tables(sections: Mapping[str, bytes], little: bool,
                names: build_normalization.ShipNames | None = None
                ) -> dict[int, tuple[list[LineSequence], FileNames]]:
    """Each line table of `.debug_line` by its offset (a unit's DW_AT_stmt_list): its sequences and
    its file names (`line_table`, under `names`)."""
    data = sections.get(".debug_line", b"")
    directories = unit_directories(sections, little)
    out: dict[int, tuple[list[LineSequence], FileNames]] = {}
    at = 0
    while at < len(data):
        found, end, files = line_table(data, at, little, directories.get(at), sections, names)
        out[at] = (found, files)
        at = end
    return out


def line_sequences(sections: Mapping[str, bytes], little: bool,
                   names: build_normalization.ShipNames | None = None) -> list[LineSequence]:
    """Every sequence of every line table of `.debug_line` (`line_tables`, under `names`)."""
    return [sequence for found, _ in line_tables(sections, little, names).values() for sequence in found]


@dataclass(frozen=True)
class Span:
    """Code bytes [start, end) of one row: the source the row names, None when it names none.
    `inlined` is the language runtime file the row names for bytes `to_frames` gave to the
    file of the call that inlined them, which is then `source`; None for bytes it left alone.
    `framed` says the row names no source for these bytes (line 0, or no row) and `source` is
    the file of the frame that holds them (`frame_file`)."""
    start: int
    end: int
    source: str | None
    inlined: str | None = None
    framed: bool = False
    # The line of `source` the bytes are read from, in a reading that asked for lines
    # (`dwarf_reading`, `--lines`): the row's line, or for runtime code `inlined` the line of
    # the call that gave it to `source` (`caller_line`); None in every other reading, for
    # `framed` bytes, and where no call states one.
    line: int | None = None
    # The files of the code these bytes are inlined into, innermost first (`inlined_callers`),
    # which the jobs read a site's bytes by (module doc, "The jobs"); () for a function's own code
    # and for bytes no frame holds.
    callers: tuple[str, ...] = ()


LiveRow = tuple[int, int, LineRow]


def live_rows(sequences: Iterable[tuple[list[LineRow], int]],
              code: list[tuple[int, int]]) -> list[LiveRow]:
    """The rows of the sequences that start in the library's code (`code`, its executable
    sections' address ranges), each with the bytes [start, stop) it holds up to the next row;
    sorted, and where two overlap, the bytes are the row's that starts first. A sequence that
    starts outside the code describes a function the linker discarded (GNU ld gives it address 0,
    lld -1)."""
    pieces: list[LiveRow] = []
    for rows, end in sequences:
        if not rows or not any(lo <= rows[0].address < hi for lo, hi in code):
            continue
        for n, row in enumerate(rows):
            stop = rows[n + 1].address if n + 1 < len(rows) else end
            if stop > row.address:
                pieces.append((row.address, stop, row))
    pieces.sort(key=lambda piece: (piece[0], piece[1]))
    out: list[LiveRow] = []
    reach = -1
    for start, stop, row in pieces:
        begin = max(start, reach)
        if begin < stop:
            out.append((begin, stop, row))
        reach = max(reach, stop)
    return out


def live_spans(sequences: Iterable[tuple[list[LineRow], int]],
               code: list[tuple[int, int]]) -> list[Span]:
    """The bytes of each row of `live_rows` with the source it names."""
    return [Span(start, stop, row.source) for start, stop, row in live_rows(sequences, code)]


# ── the frames: functions and their inline trees ───────────────────────────────────────────────


@dataclass(frozen=True)
class Frame:
    """Code bytes [start, end) of one frame: a function's own code (depth 0, DW_TAG_subprogram) or
    a call inlined into it (DW_TAG_inlined_subroutine, depth 1 for a call inlined into the function
    itself). `call` is the file of an inlined call in its caller (DW_AT_call_file; None when the
    unit's line table has no such file, and for depth 0); `origin` the file the frame's function
    is declared in (DW_AT_decl_file, through DW_AT_abstract_origin and DW_AT_specification when the
    entry states none; None when no entry of the chain does). `function` is the name of the
    frame's function, read the same way: its linkage name when an entry of the chain states one,
    else its DW_AT_name, else None. `entry` is the offset in `.debug_info` of the frame's own
    entry, which the ranges of one function or of one inlined call share: an inlined call is one
    copy of its function however many ranges its code lies in. None for a frame read from no
    `.debug_info` entry. `call_line` is the line of an inlined call in its caller
    (DW_AT_call_line; None when the entry states none). `home` is the file the frame's function is
    written in and `line` the first line of that file its copy holds (`placed_frames`): a build
    with line tables only states no declaration and names a function by its DW_AT_name alone, and
    there these are what tells one function from another of the same name. None when nothing reads
    them."""
    start: int
    end: int
    depth: int
    call: str | None
    origin: str | None = None
    function: str | None = None
    entry: int | None = None
    call_line: int | None = None
    home: str | None = None
    line: int | None = None


def _number(entry: tuple[int, object], unit: _Unit) -> int:
    if not isinstance(entry[1], int):
        raise DwarfError(f"an attribute of form {entry[0]:#x} in the unit at {unit.at:#x} is no "
                         f"number")
    return entry[1]


class _Places:
    """Where the entries of one unit are: DW_AT_low_pc with DW_AT_high_pc, or DW_AT_ranges, read
    against the unit's base address (its own DW_AT_low_pc) and its tables in `.debug_addr`
    (DW_AT_addr_base) and `.debug_rnglists` (DW_AT_rnglists_base) for DWARF 5, or
    `.debug_ranges` for DWARF 2 to 4."""

    def __init__(self, sections: Mapping[str, bytes], little: bool, unit: _Unit,
                 values: Mapping[int, tuple[int, object]]) -> None:
        self.sections = sections
        self.little = little
        self.unit = unit
        self.addr_base = (_number(values[DW_AT_ADDR_BASE], unit)
                          if DW_AT_ADDR_BASE in values else None)
        self.rnglists_base = (_number(values[DW_AT_RNGLISTS_BASE], unit)
                              if DW_AT_RNGLISTS_BASE in values else None)
        low = values.get(DW_AT_LOW_PC)
        self.base = self.address(low) if low is not None else 0

    def indexed(self, index: int) -> int:
        """The address at `index` of the unit's table in `.debug_addr`."""
        if self.addr_base is None:
            raise DwarfError(f"the unit at {self.unit.at:#x} indexes .debug_addr and names no "
                             f"DW_AT_addr_base")
        size = self.unit.address
        return _Cursor(self.sections.get(".debug_addr", b""), self.little,
                       self.addr_base + index * size).u(size)

    def address(self, entry: tuple[int, object]) -> int:
        value = _number(entry, self.unit)
        return self.indexed(value) if entry[0] in _ADDRX_FORMS else value

    def ranges(self, values: Mapping[int, tuple[int, object]]) -> list[tuple[int, int]]:
        """The address ranges of an entry; none for an entry that states none."""
        low, high = values.get(DW_AT_LOW_PC), values.get(DW_AT_HIGH_PC)
        if low is not None and high is not None:
            start = self.address(low)
            if high[0] == DW_FORM_ADDR or high[0] in _ADDRX_FORMS:
                return [(start, self.address(high))]
            return [(start, start + _number(high, self.unit))]
        listed = values.get(DW_AT_RANGES)
        if listed is None:
            return []
        offset = _number(listed, self.unit)
        if listed[0] == DW_FORM_RNGLISTX:
            if self.rnglists_base is None:
                raise DwarfError(f"the unit at {self.unit.at:#x} indexes .debug_rnglists and "
                                 f"names no DW_AT_rnglists_base")
            at = _Cursor(self.sections.get(".debug_rnglists", b""), self.little,
                         self.rnglists_base + offset * self.unit.offsets)
            offset = self.rnglists_base + at.u(self.unit.offsets)
        if self.unit.version >= 5:
            return self.range_list(offset)
        return self.range_pairs(offset)

    def range_list(self, offset: int) -> list[tuple[int, int]]:
        """A range list of `.debug_rnglists` (DWARF 5, section 7.25)."""
        cur = _Cursor(self.sections.get(".debug_rnglists", b""), self.little, offset)
        size = self.unit.address
        base = self.base
        out: list[tuple[int, int]] = []
        while (kind := cur.u(1)) != 0:  # DW_RLE_end_of_list
            if kind == 1:  # base_addressx
                base = self.indexed(cur.uleb())
            elif kind == 2:  # startx_endx
                start = self.indexed(cur.uleb())
                out.append((start, self.indexed(cur.uleb())))
            elif kind == 3:  # startx_length
                start = self.indexed(cur.uleb())
                out.append((start, start + cur.uleb()))
            elif kind == 4:  # offset_pair
                start = base + cur.uleb()
                out.append((start, base + cur.uleb()))
            elif kind == 5:  # base_address
                base = cur.u(size)
            elif kind == 6:  # start_end
                start = cur.u(size)
                out.append((start, cur.u(size)))
            elif kind == 7:  # start_length
                start = cur.u(size)
                out.append((start, start + cur.uleb()))
            else:
                raise DwarfError(f"the range list at {offset:#x} of .debug_rnglists has the "
                                 f"unknown entry kind {kind:#x}")
        return out

    def range_pairs(self, offset: int) -> list[tuple[int, int]]:
        """A range list of `.debug_ranges` (DWARF 2 to 4): pairs of addresses from the base, a
        pair whose first is the largest address selecting a new base, two zeros ending it."""
        cur = _Cursor(self.sections.get(".debug_ranges", b""), self.little, offset)
        size = self.unit.address
        top = (1 << (8 * size)) - 1
        base = self.base
        out: list[tuple[int, int]] = []
        while True:
            start, end = cur.u(size), cur.u(size)
            if start == 0 and end == 0:
                return out
            if start == top:
                base = end
            else:
                out.append((base + start, base + end))


def _references(values: Mapping[int, tuple[int, object]], unit: _Unit) -> tuple[int, ...]:
    """The offsets in `.debug_info` of the entries an entry's DW_AT_abstract_origin and
    DW_AT_specification name, in that order; a reference of another form (a type signature, a
    supplementary file) names none read here."""
    out: list[int] = []
    for name in (DW_AT_ABSTRACT_ORIGIN, DW_AT_SPECIFICATION):
        entry = values.get(name)
        if entry is None:
            continue
        if entry[0] in _UNIT_REF_FORMS:
            out.append(unit.at + _number(entry, unit))
        elif entry[0] == DW_FORM_REF_ADDR:
            out.append(_number(entry, unit))
    return tuple(out)


def _through_origins(stated: Mapping[int, tuple[str | None, tuple[int, ...]]], entry: int | None,
                     known: dict[int, str | None]) -> str | None:
    """What the subprogram entry at `entry` states of its function (in `stated`, each entry's own
    value and the entries it refers to): its own, else that of the entries it refers to by
    DW_AT_abstract_origin and DW_AT_specification, nearest first; None when none states one.
    `known` keeps what was found per entry."""
    if entry is None:
        return None
    if entry not in known:
        seen: set[int] = set()
        todo = [entry]
        found: str | None = None
        while todo and found is None:
            at = todo.pop(0)
            if at in seen or at not in stated:
                continue
            seen.add(at)
            found, refers = stated[at]
            todo += refers
        known[entry] = found
    return known[entry]


def code_frames(sections: Mapping[str, bytes], little: bool, code: list[tuple[int, int]],
                files: Mapping[int, FileNames]) -> list[Frame]:
    """Every frame of the compile units of `.debug_info` whose function has code in the library
    (`code`, its executable sections' ranges; a function the linker discarded has its address
    outside them, as `live_spans` reads): each function's own and each call inlined into it, with
    the file of each call and each declaration read from the line table of the unit that states it
    (`files`, by DW_AT_stmt_list), and the name of each frame's function. A function's
    declaration can be in another unit (an abstract instance under LTO), so the files and the names
    are resolved once every unit is read."""
    info = sections.get(".debug_info", b"")
    abbrev = sections.get(".debug_abbrev", b"")
    tables: dict[int, dict[int, Abbreviation]] = {}
    # Each subprogram entry by its offset: its own declared file, linkage name and name, each with
    # the entries it refers to.
    declared: dict[int, tuple[str | None, tuple[int, ...]]] = {}
    linkage: dict[int, tuple[str | None, tuple[int, ...]]] = {}
    called: dict[int, tuple[str | None, tuple[int, ...]]] = {}
    # Each frame as read: its range, its depth, its call's file and line, the entry that declares
    # it and its own entry.
    read: list[tuple[int, int, int, str | None, int | None, int | None, int]] = []
    for unit in _units(info, little):
        if unit.kind not in (DW_UT_COMPILE, DW_UT_PARTIAL):
            continue
        cur = _unit_cursor(info, little, unit)
        places: _Places | None = None
        names: FileNames = _no_file
        str_base: int | None = None
        # Per open entry with children: its depth in an inline tree, and whether its code is live.
        open_: list[tuple[int, bool]] = []
        while cur.pos < unit.end:
            at = cur.pos
            code_ = cur.uleb()
            if code_ == 0:
                if open_:
                    open_.pop()
                continue
            tag, children, attributes = _shape(tables, abbrev, unit, code_)
            values: dict[int, tuple[int, object]] = {}
            for name, form, implicit in attributes:
                value = _form_value(cur, form, unit.offsets, unit.address, sections, implicit)
                if name in _FRAME_ATTRIBUTES:
                    values[name] = (form, value)
            depth, live = open_[-1] if open_ else (0, False)
            if tag in (DW_TAG_COMPILE_UNIT, DW_TAG_PARTIAL_UNIT):
                places = _Places(sections, little, unit, values)
                stmt = values.get(DW_AT_STMT_LIST)
                names = (files[stmt[1]] if stmt is not None and isinstance(stmt[1], int)
                         and stmt[1] in files else _no_file)
                base = values.get(DW_AT_STR_OFFSETS_BASE)
                str_base = base[1] if base is not None and isinstance(base[1], int) else None
                depth, live = 0, False
            elif tag == DW_TAG_SUBPROGRAM:
                decl = values.get(DW_AT_DECL_FILE)
                refers = _references(values, unit)
                declared[at] = (names(decl[1]) if decl is not None and isinstance(decl[1], int)
                                else None, refers)
                linkage[at] = (_entry_text(sections, little, unit, str_base, values,
                                           _LINKAGE_ATTRIBUTES), refers)
                called[at] = (_entry_text(sections, little, unit, str_base, values,
                                          (DW_AT_NAME,)), refers)
                if places is not None:
                    depth = 0
                    ranges = [(start, end) for start, end in places.ranges(values) if end > start]
                    live = any(lo <= start < hi for start, _ in ranges for lo, hi in code)
                    if live:
                        read += [(start, end, 0, None, None, at, at) for start, end in ranges]
            elif tag == DW_TAG_INLINED_SUBROUTINE:
                depth += 1
                if live and places is not None:
                    call = values.get(DW_AT_CALL_FILE)
                    where = (names(call[1]) if call is not None and isinstance(call[1], int)
                             else None)
                    stated = values.get(DW_AT_CALL_LINE)
                    call_line = (stated[1] if stated is not None and isinstance(stated[1], int)
                                 else None)
                    origin = _references(values, unit)
                    read += [(start, end, depth, where, call_line,
                              origin[0] if origin else None, at)
                             for start, end in places.ranges(values) if end > start]
            if children:
                open_.append((depth, live))
    known: dict[int, str | None] = {}
    known_linkage: dict[int, str | None] = {}
    known_called: dict[int, str | None] = {}

    def function(entry: int | None) -> str | None:
        found = _through_origins(linkage, entry, known_linkage)
        return found if found is not None else _through_origins(called, entry, known_called)

    return [Frame(start, end, depth, call, _through_origins(declared, origin, known),
                  function(origin), entry, call_line)
            for start, end, depth, call, call_line, origin, entry in read]


def _entry_text(sections: Mapping[str, bytes], little: bool, unit: _Unit, str_base: int | None,
                values: Mapping[int, tuple[int, object]], attributes: Iterable[int]) -> str | None:
    """The first of `attributes` an entry states as a string: written in place or in
    `.debug_str` (read already), or an index into the unit's string offsets, read through their
    base (DW_AT_str_offsets_base of the unit); None when it states none of them, or an index with
    no base to read it by."""
    for name in attributes:
        entry = values.get(name)
        if entry is None:
            continue
        value = entry[1]
        if isinstance(value, str):
            return value
        if isinstance(value, tuple) and str_base is not None:
            return _strx(sections, str_base, value[1], unit.offsets, little)
    return None


Chain = tuple[Frame, ...]


def frame_chains(frames: Iterable[Frame]) -> list[tuple[int, int, Chain]]:
    """The address ranges the frames cover, sorted, none overlapping, each with the frames that
    hold its bytes, the innermost first: within one range the same frames hold every byte."""
    held_by = [frame for frame in frames if frame.end > frame.start]
    opened: dict[int, list[int]] = {}
    closed: dict[int, list[int]] = {}
    for n, frame in enumerate(held_by):
        opened.setdefault(frame.start, []).append(n)
        closed.setdefault(frame.end, []).append(n)
    points = sorted(set(opened) | set(closed))
    held: set[int] = set()
    out: list[tuple[int, int, Chain]] = []
    for at, point in enumerate(points):
        held.difference_update(closed.get(point, ()))
        held.update(opened.get(point, ()))
        if held and at + 1 < len(points):
            chain = tuple(held_by[n] for n in sorted(held, key=lambda n: (-held_by[n].depth, n)))
            out.append((point, points[at + 1], chain))
    return out


def frame_homes(chain: Chain) -> tuple[str | None, ...]:
    """The files the code of a chain (innermost first) is written in, from the innermost caller
    out: the file of each inlined call, then the file of the function the calls are inlined into."""
    return tuple(frame.call if frame.depth else frame.origin for frame in chain)


def caller_file(homes: Iterable[str | None]) -> str | None:
    """The first file of `homes` (innermost first) written outside the language runtime, or None
    when every one is the runtime's (the bytes are of a runtime function's own body) or one is
    unknown before such a file is reached."""
    for home in homes:
        if home is None:
            return None
        if not language_runtime_file(home):
            return home
    return None


def caller_line(chain: Chain) -> int | None:
    """The line of `caller_file`'s file that runtime code held by `chain` (innermost first) is
    called at: the call line of the innermost inlined call written outside the language runtime;
    None when that file is a function's own (no call states a line in it) or none is found."""
    for frame in chain:
        home = frame.call if frame.depth else frame.origin
        if home is None:
            return None
        if not language_runtime_file(home):
            return frame.call_line if frame.depth else None
    return None


def inlined_callers(chain: Chain) -> tuple[str, ...]:
    """The files of the code the bytes of `chain` (innermost first) are inlined into, innermost
    first: the file of each inlined call and then of the function they are inlined into
    (`frame_homes`), the language runtime's left out and a file named twice in a row once, up to a
    file no entry states. () when the innermost frame is a function's own code (depth 0)."""
    if not chain or chain[0].depth == 0:
        return ()
    out: list[str] = []
    for home in frame_homes(chain):
        if home is None:
            break
        if language_runtime_file(home) or (out and out[-1] == home):
            continue
        out.append(home)
    return tuple(out)


def frame_file(chain: Chain) -> str | None:
    """The file of a byte the line table names no source for, held by `chain` (innermost first):
    the file the innermost frame's function is declared in, the compiler's code in a function
    (drop glue, a closure's shim, a panic path's piece) being that function's. A function of the
    language runtime, and one no entry declares a file for, is its caller's (`caller_file`); a
    runtime function's own body keeps its file. None when no file is found."""
    origin = chain[0].origin
    if origin is not None and not language_runtime_file(origin):
        return origin
    caller = caller_file(frame_homes(chain))
    return caller if caller is not None else origin


def _framed(start: int, stop: int, span: Span | None, chain: Chain | None) -> Span | None:
    """Bytes [start, stop) of `span` (None where no row covers them), held by `chain`: a file
    of the language runtime inlined into code written outside it goes to that code's file
    (`caller_file`), and bytes of no source go to their frame's (`frame_file`). Each span with a
    chain says the files its bytes are inlined into (`inlined_callers`)."""
    callers = inlined_callers(chain) if chain is not None else ()
    if span is not None and span.source is not None:
        if chain is None or not language_runtime_file(span.source):
            return Span(start, stop, span.source, line=span.line, callers=callers)
        caller = caller_file(frame_homes(chain))
        if caller is None:
            return Span(start, stop, span.source, line=span.line, callers=callers)
        # A reading that asked for no lines carries none, so its spans join as they did.
        return Span(start, stop, caller, span.source,
                    line=None if span.line is None else caller_line(chain), callers=callers)
    home = frame_file(chain) if chain is not None else None
    if home is not None:
        return Span(start, stop, home, framed=True, callers=callers)
    return None if span is None else Span(start, stop, None)


def to_frames(spans: list[Span], frames: Iterable[Frame]) -> list[Span]:
    """`spans` read with the frames that hold their bytes (module doc, "Who wrote a byte"): the
    bytes of a language runtime file inlined into code written outside it go to the file of the
    innermost such call, the line table's file kept in `inlined`; the bytes of line 0 and those
    no row covers go to their frame's file, marked `framed`; the bytes of a runtime function's
    own body keep their file, and bytes no frame holds keep what the line table says. `spans` are
    sorted and none overlaps (`live_spans`)."""
    chains = frame_chains(frames)
    if not chains:
        return spans
    points = sorted({p for span in spans for p in (span.start, span.end)}
                    | {p for start, end, _ in chains for p in (start, end)})
    out: list[Span] = []
    at_span = at_chain = 0
    for start, stop in zip(points, points[1:]):
        while at_span < len(spans) and spans[at_span].end <= start:
            at_span += 1
        while at_chain < len(chains) and chains[at_chain][1] <= start:
            at_chain += 1
        span = (spans[at_span] if at_span < len(spans) and spans[at_span].start <= start
                else None)
        chain = (chains[at_chain][2] if at_chain < len(chains) and chains[at_chain][0] <= start
                 else None)
        piece = _framed(start, stop, span, chain)
        if piece is None:
            continue
        last = out[-1] if out else None
        if (last is not None and last.end == piece.start and last.source == piece.source
                and last.inlined == piece.inlined and last.framed == piece.framed
                and last.line == piece.line and last.callers == piece.callers):
            out[-1] = Span(last.start, piece.end, last.source, last.inlined, last.framed,
                           last.line, last.callers)
        else:
            out.append(piece)
    return out


def placed_frames(frames: list[Frame], rows: list[LiveRow]) -> list[Frame]:
    """`frames` each with the place of its function in the source: `home`, the file it is written
    in, and `line`, the first line of that file its copy holds, both read per copy (a frame's
    `entry`, over all its ranges). The file is the declaration's (`origin`) when an entry states
    one. A build with line tables only states none, and there the line table names it: the file
    the rows of the bytes the copy holds itself name, the one with the most bytes, else the file its
    own inlined calls are written in (their DW_AT_call_file), the one most of them name. `line` is
    the least line of that file the copy's own rows and its inlined calls (DW_AT_call_line) name.
    `rows` are `live_rows`, sorted and none overlapping."""
    held: dict[int, dict[str, int]] = {}
    called: dict[int, dict[str, int]] = {}
    least: dict[int, dict[str, int]] = {}

    def saw(entry: int, source: str, line: int | None) -> None:
        if line is not None and line > 0:
            lines = least.setdefault(entry, {})
            lines[source] = min(lines.get(source, line), line)

    chains = frame_chains(frames)
    at_row = at_chain = 0
    while at_row < len(rows) and at_chain < len(chains):
        row_start, row_stop, row = rows[at_row]
        start, stop, chain = chains[at_chain]
        size = min(row_stop, stop) - max(row_start, start)
        inner = chain[0].entry
        if size > 0 and row.source is not None and inner is not None:
            files = held.setdefault(inner, {})
            files[row.source] = files.get(row.source, 0) + size
            saw(inner, row.source, row.line)
        if row_stop <= stop:
            at_row += 1
        else:
            at_chain += 1
    counted: set[tuple[int, int]] = set()
    for _, _, chain in chains:
        for callee, caller in zip(chain, chain[1:]):
            if (callee.depth != caller.depth + 1 or callee.call is None or callee.entry is None
                    or caller.entry is None or (caller.entry, callee.entry) in counted):
                continue
            counted.add((caller.entry, callee.entry))
            files = called.setdefault(caller.entry, {})
            files[callee.call] = files.get(callee.call, 0) + 1
            saw(caller.entry, callee.call, callee.call_line)

    def most(counts: Mapping[str, int] | None) -> str | None:
        return min(counts.items(), key=lambda kv: (-kv[1], kv[0]))[0] if counts else None

    out: list[Frame] = []
    for frame in frames:
        if frame.entry is None:
            out.append(frame)
            continue
        home = frame.origin
        if home is None:
            home = most(held.get(frame.entry)) or most(called.get(frame.entry))
        line = least.get(frame.entry, {}).get(home) if home is not None else None
        out.append(replace(frame, home=home, line=line))
    return out


def dwarf_reading(dwarf: Mapping[str, bytes], little: bool, code: list[tuple[int, int]],
                  names: build_normalization.ShipNames | None = None,
                  lines: bool = False) -> tuple[list[Span], list[Frame]]:
    """The line spans of a library's code (`live_spans`) read with the frames of its functions
    (`to_frames`): inlined language runtime code goes to its caller's file and code of no source
    line to its frame's, on either side by the same rule; and the frames themselves, each placed
    in its source (`placed_frames`), which the inline copies gate reads (`frames_bytes`), so a
    library's `.debug_info` and line tables are read once. A library built by the packaging rule is
    read through its inverse (`names`), so its paths are the ones a build by the gate's rule holds.
    With `lines` each span also carries its line (`Span.line`), so a span holds one line and the
    reading takes more spans for the same bytes: only `--lines` asks for it."""
    tables = line_tables(dwarf, little, names)
    rows = live_rows([sequence for found, _ in tables.values() for sequence in found], code)
    spans = [Span(start, stop, row.source,
                  line=row.line if lines and row.source is not None else None)
             for start, stop, row in rows]
    files = {at: names for at, (_, names) in tables.items()}
    frames = placed_frames(code_frames(dwarf, little, code, files), rows)
    return to_frames(spans, frames), frames


def dwarf_spans(dwarf: Mapping[str, bytes], little: bool, code: list[tuple[int, int]],
                names: build_normalization.ShipNames | None = None) -> list[Span]:
    """The line spans of `dwarf_reading`."""
    return dwarf_reading(dwarf, little, code, names)[0]


def _section_data(data: bytes, section: elf_facts.Section) -> bytes:
    """A section's bytes, inflated when the linker compressed it (SHF_COMPRESSED with zlib)."""
    raw = elf_facts.section_bytes(data, section)
    if not section.flags & SHF_COMPRESSED:
        return raw
    order = "<" if data[5] == 1 else ">"
    # Elf64_Chdr is type, reserved, size, alignment; Elf32_Chdr type, size, alignment.
    head = order + ("IIQQ" if data[4] == 2 else "III")
    fields = struct.unpack_from(head, raw)
    kind, size = fields[0], fields[-2]
    if kind != ELFCOMPRESS_ZLIB:
        raise DwarfError(f"{section.name} is compressed with type {kind}, which this reader does "
                         f"not inflate (zlib is {ELFCOMPRESS_ZLIB})")
    out = zlib.decompress(raw[struct.calcsize(head):])
    if len(out) != size:
        raise DwarfError(f"{section.name} inflates to {len(out)} bytes, not the {size} it states")
    return out


def code_ranges(sections: Iterable[elf_facts.Section]) -> list[tuple[int, int]]:
    return [(s.addr, s.addr + s.size) for s in sections if s.flags & SHF_EXECINSTR and s.size]


def library_dwarf(lib: pathlib.Path) -> tuple[dict[str, bytes], bool, list[tuple[int, int]]]:
    """A library's debug sections (inflated), whether it is little-endian, and its executable
    sections' ranges; a DwarfError when it carries no line table."""
    data = lib.read_bytes()
    sections = elf_facts.sections(data)
    dwarf = {s.name: _section_data(data, s) for s in sections if s.name in DWARF_SECTIONS}
    if not dwarf.get(".debug_line"):
        raise DwarfError(f"{lib} has no .debug_line: its line tables were not written or were "
                         f"stripped, so no byte of it names its source")
    return dwarf, data[5] == 1, code_ranges(sections)


def read_library(lib: pathlib.Path, names: build_normalization.ShipNames | None = None,
                 lines: bool = False) -> tuple[list[Span], list[Frame]]:
    """The line spans and the frames of a library's code (`dwarf_reading`, under `names` for a
    library built by the packaging rule, each with its line when `lines`), or a DwarfError saying
    why none."""
    return dwarf_reading(*library_dwarf(lib), names, lines)


def library_digest(lib: pathlib.Path) -> str:
    """The sha256 of a library's bytes: the build a frames record (`frames_bytes`) was read from,
    which its reader holds the library it grades to."""
    return hashlib.sha256(lib.read_bytes()).hexdigest()


# ── the frames of a case, for the inline copies gate ───────────────────────────────────────────

# A record of the frames this gate read of a case's wz library, written beside its other reports
# so the inline copies gate (inline_copies_gate.py) reads the case's inline trees without parsing
# its `.debug_info` a second time. Its schema, written in the record and refused when another.
FRAMES_SCHEMA = 3
FRAMES_KEYS = frozenset(("schema", "case", "library_sha256", "measured", "strings", "frames"))


def frames_path(case_id: str) -> pathlib.Path:
    return cost.TARGET / EXPLAIN_DIR / f"frames-{case_id}.json.gz"


def frames_bytes(case_id: str, digest: str, frames: Iterable[Frame],
                 measured: Mapping[str, object] | None = None) -> bytes:
    """A case's frames as a record: what was measured (`measured_source`), each frame's numbers
    (-1 for None), and its call's file, its origin, its function and its home as indices into one
    table of strings (-1 for None), gzip-compressed with no time in its header, so one reading
    writes the same bytes."""
    strings: dict[str, int] = {}

    def index(text: str | None) -> int:
        if text is None:
            return -1
        return strings.setdefault(text, len(strings))

    def number(value: int | None) -> int:
        return -1 if value is None else value

    rows = [[f.start, f.end, f.depth, index(f.call), index(f.origin), index(f.function),
             number(f.entry), number(f.call_line), index(f.home), number(f.line)] for f in frames]
    record = {"schema": FRAMES_SCHEMA, "case": case_id, "library_sha256": digest,
              "measured": None if measured is None else dict(measured), "strings": list(strings),
              "frames": rows}
    return gzip.compress(json.dumps(record, separators=(",", ":")).encode("utf-8"), mtime=0)


def frames_from_bytes(data: bytes) -> tuple[str, str, list[Frame]]:
    """The case, the library digest and the frames of a record `frames_bytes` wrote; a
    ValueError naming what does not read."""
    try:
        record = json.loads(gzip.decompress(data).decode("utf-8"))
    except (OSError, EOFError, UnicodeDecodeError, zlib.error) as e:
        raise ValueError(f"the frames record does not inflate: {e}") from e
    if not isinstance(record, dict) or set(record) != FRAMES_KEYS:
        raise ValueError(f"the frames record must hold exactly {', '.join(sorted(FRAMES_KEYS))}")
    if record["schema"] != FRAMES_SCHEMA:
        raise ValueError(f"the frames record is schema {record['schema']!r}, not {FRAMES_SCHEMA}")
    strings = record["strings"]
    if (not isinstance(record["case"], str) or not isinstance(record["library_sha256"], str)
            or not isinstance(strings, list) or not all(isinstance(s, str) for s in strings)
            or not isinstance(record["frames"], list)
            or not (record["measured"] is None or isinstance(record["measured"], dict))):
        raise ValueError("the frames record's case, digest, strings or frames are of no form")

    def text(at: object) -> str | None:
        if type(at) is not int or not -1 <= at < len(strings):
            raise ValueError(f"the frames record names the string {at!r}, which it has not")
        return None if at == -1 else strings[at]

    def number(value: int) -> int | None:
        return None if value == -1 else value

    frames: list[Frame] = []
    for row in record["frames"]:
        if (not isinstance(row, list) or len(row) != 10
                or not all(type(row[at]) is int for at in (0, 1, 2, 6, 7, 9))):
            raise ValueError(f"the frames record holds the row {row!r}, which is no frame")
        frames.append(Frame(row[0], row[1], row[2], text(row[3]), text(row[4]), text(row[5]),
                            number(row[6]), number(row[7]), text(row[8]), number(row[9])))
    return record["case"], record["library_sha256"], frames


def keep_frames(case_id: str, digest: str, frames: Iterable[Frame],
                measured: Mapping[str, object] | None = None) -> list[str]:
    """Write a case's frames record where `frames_path` says, through a file beside it renamed
    over it, so no reader sees half of one; a finding when it cannot be written."""
    path = frames_path(case_id)
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        part = path.with_name(path.name + ".part")
        part.write_bytes(frames_bytes(case_id, digest, frames, measured))
        os.replace(part, path)
    except OSError as e:
        return [f"the frames record {path}, which the inline copies gate reads, could not be "
                f"written: {e}"]
    return []


# ── who wrote a source file ────────────────────────────────────────────────────────────────────

# A file of the standard library, as the toolchain's own build or the rust-src component names it,
# and one of a crate the standard library vendors.
_STD_SOURCE = re.compile(r"(?:^/rustc/[0-9a-f]+|/lib/rustlib/src/rust)/library/(.+)$")
_STD_VENDORED = re.compile(r"^/cargo/registry/[0-9a-f]{16}/([A-Za-z0-9_.-]+?)-\d[^/]*/(.+)$")
# A header of a C toolchain: the C library's (`/usr/include`, a sysroot's `usr/include`, a cross C
# library's `<target triple>/include`) and the compiler's own (GCC's
# `lib/gcc/<triple>/<version>/include`, clang's `lib/clang/<version>/include`), where libgcc's
# and the C library's inline functions (the fortified string functions) are written.
_C_TOOLCHAIN_HEADER = re.compile(
    r"(?:^|/)usr/include/"
    r"|/lib/gcc(?:-cross)?/[^/]+/[^/]+/include(?:-fixed)?/"
    r"|/lib/clang/[^/]+/include/"
    r"|/[A-Za-z0-9_]+(?:-[A-Za-z0-9_.]+)*"
    r"-(?:elf|eabi|eabihf|gnu|gnueabi|gnueabihf|musl|musleabi|musleabihf)/include/")
_MANIFEST_TABLE = re.compile(r"^\s*(\[+)\s*([^\[\]]+?)\s*\]")
_MANIFEST_KEY = re.compile(r"""^\s*(name|path)\s*=\s*["']([^"']+)["']""")


def manifest_crate(text: str) -> tuple[str, str] | None:
    """The crate a Cargo manifest builds as a library, its name and its root file (relative to the
    manifest), or None for a manifest with no [package] (a workspace's)."""
    table: str | None = None
    package = lib_name = None
    lib_root = "src/lib.rs"
    for line in text.splitlines():
        head = _MANIFEST_TABLE.match(line)
        if head:
            # An array of tables (`[[bin]]`) is no table whose keys are read here.
            table = head.group(2) if len(head.group(1)) == 1 else None
            continue
        key = _MANIFEST_KEY.match(line)
        if key is None:
            continue
        if table == "package" and key.group(1) == "name":
            package = key.group(2)
        elif table == "lib" and key.group(1) == "name":
            lib_name = key.group(2)
        elif table == "lib" and key.group(1) == "path":
            lib_root = key.group(2)
    if package is None:
        return None
    return (lib_name or package).replace("-", "_"), lib_root


def module_of_file(rel: str, root_file: str) -> list[str] | None:
    """The module path of the source file `rel`, relative to the directory of the crate's root file
    `root_file`: the root file is the crate, `a/b.rs` and `a/b/mod.rs` are a::b; None for a file
    that is no module (not Rust)."""
    if rel == root_file:
        return []
    if not rel.endswith(".rs"):
        return None
    parts = rel[:-3].split("/")
    return parts[:-1] if parts[-1] == "mod" else parts


def language_runtime_file(path: str) -> bool:
    """Whether `path` is a file of a language's runtime, whose code inlined into a library is
    the caller's (module doc, "Who wrote a byte"): of Rust's standard library (core, alloc, std
    and the crates below `library/`) or of a crate it vendors, as the toolchain's own build names
    it, or a header of a C toolchain."""
    return (_STD_SOURCE.search(path) is not None or _STD_VENDORED.match(path) is not None
            or _C_TOOLCHAIN_HEADER.search(path) is not None)


def std_owner(path: str) -> str | None:
    """The owner of a file of the standard library or of a crate it vendors, read from its path:
    `.../library/core/src/ptr/mod.rs` is core::ptr, and a crate in a directory of its own below
    `library/` (`stdarch/crates/core_arch/src/..`) is that directory's crate."""
    found = _STD_SOURCE.search(path)
    if found:
        segments = found.group(1).split("/")
        if "src" not in segments[1:]:
            return None
        at = segments.index("src", 1)
        crate, rel = segments[at - 1], "/".join(segments[at + 1:])
    else:
        found = _STD_VENDORED.match(path)
        if found is None or not found.group(2).startswith("src/"):
            return None
        crate, rel = found.group(1), found.group(2)[len("src/"):]
    modules = module_of_file(rel, "lib.rs")
    return None if modules is None else "::".join([crate.replace("-", "_"), *modules])


def mapped_path(path: str, prefixes: build_normalization.Prefixes) -> str:
    """`path` as the build writes it into a binary: under the last of the build's prefix maps
    whose prefix it starts with (build_normalization.py, "The rule")."""
    for src, dst in reversed(build_normalization.mappings(prefixes)):
        if path == src or path.startswith(src + "/"):
            return dst + path[len(src):]
    return path


# A Rust comment, or a string, byte string, raw string or character literal: what the reading of
# an include site blanks, so a bracket or a word inside one is no code.
_RUST_INERT = re.compile(r'//[^\n]*|/\*.*?\*/|(?<!\w)b?r(#*)".*?"\1|(?<!\w)b?"(?:[^"\\]|\\.)*"'
                         r"|(?<!\w)b?'(?:[^'\\]|\\.)'", re.S)
_RUST_STRING = re.compile(r'"((?:[^"\\]|\\.)*)"')
_RUST_MOD_OPEN = re.compile(r"\bmod\s+([A-Za-z_]\w*)\s*\{")
_RUST_INCLUDE = re.compile(r"\binclude!\s*\(")
_RUST_MACRO_DEF = re.compile(r"\bmacro_rules!\s*([A-Za-z_]\w*)\s*\{")
_RUST_STRINGIFIED = re.compile(r"\bstringify!\s*\(\s*\$[A-Za-z_]\w*\s*\)")
_RUST_METAVAR = re.compile(r"\$[A-Za-z_]\w*")
_RUST_IDENT = re.compile(r"(?<![\w$#'])([A-Za-z_]\w*)")
_RUST_NAMED_FILE = re.compile(r'\(\s*([A-Za-z_]\w*)\s*,\s*"((?:[^"\\]|\\.)*)"\s*\)')


def rust_masked(text: str) -> str:
    """`text` with every comment and literal blanked character for character, so an
    offset into it is an offset into `text`."""
    return _RUST_INERT.sub(lambda m: " " * len(m.group(0)), text)


def rust_pairs(masked: str) -> dict[int, int]:
    """Each opening bracket of `masked` -> the offset of the bracket that closes it."""
    pairs: dict[int, int] = {}
    stack: list[int] = []
    for at, char in enumerate(masked):
        if char in "([{":
            stack.append(at)
        elif char in ")]}" and stack:
            pairs[stack.pop()] = at
    return pairs


def rust_included_files(text: str, out_dir: str) -> dict[str, list[str]]:
    """Each file under `out_dir` (`out/<dir>/`) the Rust source `text` brings in by
    `include!` -> the module path, inside `text`'s own module, that holds it. Three forms
    are read: an `include!` written out, whose string pieces join to the file's path, in the
    `mod name { .. }` blocks open around it; and a `macro_rules!` whose arm declares `mod $name`
    and includes either `stringify!($name)` after the directory, each name an invocation of it
    lists being a module and its file, or a `$file` literal, each `(name, "file")` an
    invocation lists being one. An invocation in another source than the macro's is not read."""
    masked = rust_masked(text)
    pairs = rust_pairs(masked)
    end = len(masked)
    blocks = [(found.start(), pairs.get(found.end() - 1, end), found.group(1))
              for found in _RUST_MOD_OPEN.finditer(masked)]

    def mods_at(offset: int) -> list[str]:
        return [name for start, stop, name in blocks if start < offset < stop]

    macros = [(found.group(1), found.end() - 1, pairs.get(found.end() - 1, end))
              for found in _RUST_MACRO_DEF.finditer(masked)]

    def calls(name: str, start: int, stop: int) -> Iterator[tuple[int, int]]:
        for call in re.finditer(rf"(?<![\w$]){re.escape(name)}!\s*[(\[{{]", masked):
            if not start <= call.start() <= stop:
                yield call.start(), call.end() - 1

    found: dict[str, list[str]] = {}
    for site in _RUST_INCLUDE.finditer(masked):
        if any(start < site.start() < stop for _, start, stop in macros):
            continue
        opening = site.end() - 1
        joined = "".join(_RUST_STRING.findall(text[opening:pairs.get(opening, end)]))
        if out_dir in joined:
            found.setdefault(joined.rsplit(out_dir, 1)[-1], mods_at(site.start()))
    for name, start, stop in macros:
        if "mod $" not in masked[start:stop]:
            continue
        include = _RUST_INCLUDE.search(masked, start, stop)
        if include is None:
            continue
        opening = include.end() - 1
        args_masked = masked[opening:pairs.get(opening, end)]
        args = text[opening:opening + len(args_masked)]
        stringified = _RUST_STRINGIFIED.search(args_masked)
        if stringified is not None:
            before = "".join(_RUST_STRING.findall(args[:stringified.start()]))
            after = "".join(_RUST_STRING.findall(args[stringified.end():]))
            if not before.endswith(out_dir):
                continue
            for at, bracket in calls(name, start, stop):
                outer = mods_at(at)
                for ident in _RUST_IDENT.findall(masked[bracket:pairs.get(bracket, end)]):
                    found.setdefault(ident + after, [*outer, ident])
        elif (_RUST_METAVAR.search(args_masked) is not None
              and "".join(_RUST_STRING.findall(args)).endswith(out_dir)):
            for at, bracket in calls(name, start, stop):
                outer = mods_at(at)
                listed = text[bracket:pairs.get(bracket, end)]
                for module, file_ in _RUST_NAMED_FILE.findall(listed):
                    found.setdefault(file_, [*outer, module])
    return found


class RustSources:
    """Who wrote a source file of the wz library, by its path: the crate whose source tree holds it,
    found by the nearest Cargo.toml above it under one of `roots` (a prefix a path can start with
    in the binary, and the directory of this host it stands for), and the module its path in that
    tree names. `checkout` holds `out/` and `crates/`."""

    def __init__(self, roots: Iterable[tuple[str, pathlib.Path]], checkout: pathlib.Path) -> None:
        self.roots = list(dict.fromkeys(roots))
        self.checkout = checkout
        self.manifests: dict[pathlib.Path, tuple[str, pathlib.Path, str] | None] = {}
        self.includes: dict[tuple[str, str], dict[str, str]] = {}

    def hosts(self, path: str) -> Iterator[tuple[pathlib.Path, pathlib.Path]]:
        """Each file of this host `path` can stand for, with the root it is under."""
        for prefix, root in self.roots:
            if path.startswith(prefix.rstrip("/") + "/"):
                yield root / path[len(prefix.rstrip("/")) + 1:], root

    def manifest(self, directory: pathlib.Path) -> tuple[str, pathlib.Path, str] | None:
        """The crate the manifest in `directory` builds: its name, its source tree and the name of
        its root file; None when the directory has no manifest of a package."""
        if directory not in self.manifests:
            found = None
            file_ = directory / "Cargo.toml"
            if file_.is_file():
                crate = manifest_crate(file_.read_text(encoding="utf-8", errors="replace"))
                if crate is not None:
                    root_file = directory / crate[1]
                    found = (crate[0], root_file.parent, root_file.name)
            self.manifests[directory] = found
        return self.manifests[directory]

    def owner(self, path: str) -> str | None:
        """The module `path` is a file of, or None for a file outside every crate's source tree
        (code a crate includes) and one this host has no manifest above."""
        found = std_owner(path)
        if found is not None:
            return found
        for host, root in self.hosts(path):
            directory = host.parent
            while True:
                crate = self.manifest(directory)
                if crate is not None or directory == root or directory.parent == directory:
                    break
                directory = directory.parent
            if crate is None:
                continue
            name, tree, root_file = crate
            try:
                rel = host.relative_to(tree).as_posix()
            except ValueError:
                return None
            modules = module_of_file(rel, root_file)
            return None if modules is None else "::".join([name, *modules])
        return None

    def checkout_file(self, path: str) -> str | None:
        """`path` relative to the checkout, for a file of it (`out/..`, `crates/..`,
        `vendor/..`); None for a file outside it (the standard library, the cargo home)."""
        for host, _ in self.hosts(path):
            try:
                return host.relative_to(self.checkout).as_posix()
            except ValueError:
                continue
        return None

    def out_crate(self, path: str) -> str | None:
        """The crate whose directory under `out/` holds `path`: `out/<dir>` mirrors
        `crates/<dir>`."""
        for host, _ in self.hosts(path):
            try:
                rel = host.relative_to(self.checkout / OUT_TREE)
            except ValueError:
                continue
            if len(rel.parts) > 1:
                crate = self.manifest(self.checkout / "crates" / rel.parts[0])
                if crate is not None:
                    return crate[0]
        return None

    def includer(self, path: str) -> str | None:
        """The module whose `include!` brings `path`, a file under `out/<dir>/`, into the crate
        `crates/<dir>` builds (`rust_included_files`), or None when no source of that crate names
        it."""
        for host, _ in self.hosts(path):
            try:
                rel = host.relative_to(self.checkout / OUT_TREE)
            except ValueError:
                continue
            if len(rel.parts) < 2:
                continue
            crate = self.manifest(self.checkout / "crates" / rel.parts[0])
            if crate is None:
                continue
            included = self.included(crate, f"{OUT_TREE}/{rel.parts[0]}/")
            module = included.get("/".join(rel.parts[1:]))
            if module is not None:
                return module
        return None

    def included(self, crate: tuple[str, pathlib.Path, str], out_dir: str) -> dict[str, str]:
        """Each file under `out_dir` a source of `crate` includes -> the module that holds it, the
        first source in path order winning; read once a crate."""
        name, tree, root_file = crate
        if (name, out_dir) not in self.includes:
            found: dict[str, str] = {}
            for source in sorted(tree.rglob("*.rs")):
                text = source.read_text(encoding="utf-8", errors="replace")
                if "include!" not in text:
                    continue
                modules = module_of_file(source.relative_to(tree).as_posix(), root_file)
                if modules is None:
                    continue
                for included, inner in rust_included_files(text, out_dir).items():
                    found.setdefault(included, "::".join([name, *modules, *inner]))
            self.includes[(name, out_dir)] = found
        return self.includes[(name, out_dir)]


def _common_prefix(paths: list[tuple[str, ...]]) -> tuple[str, ...]:
    if not paths:
        return ()
    common = paths[0]
    for path in paths[1:]:
        n = 0
        while n < min(len(common), len(path)) and common[n] == path[n]:
            n += 1
        common = common[:n]
    return common


def source_at(spans: list[Span], starts: list[int], address: int) -> str | None:
    """The source of the span that holds `address`, None when none does or it names none."""
    at = bisect.bisect_right(starts, address) - 1
    if at >= 0 and spans[at].start <= address < spans[at].end:
        return spans[at].source
    return None


def span_files(spans: Iterable[Span]) -> set[str]:
    """The files `spans` name: each span's source and each file its bytes are inlined into
    (`Span.callers`), so the owner of code a site is inlined into is read (`site_caller`) where
    that code holds no byte of its own."""
    out: set[str] = set()
    for span in spans:
        if span.source is not None:
            out.add(span.source)
        out.update(span.callers)
    return out


def wz_source_owners(spans: list[Span], bodies: Iterable[Body],
                     reader: RustSources) -> dict[str, tuple[str | None, str | None]]:
    """Each source file of the wz library -> its owner and how the owner was read (module doc,
    "Who wrote a byte"): by its path; else by the module whose `include!` brings it in; else by
    the module path the v0 names of the bodies that begin in it share (a body whose names are of
    several modules, an alias of merged functions, says nothing of its file); else by its directory
    under `out/`; else (None, None)."""
    out: dict[str, tuple[str | None, str | None]] = {}
    for path in sorted(span_files(spans)):
        owner = reader.owner(path)
        if owner is not None:
            out[path] = (owner, BY_PATH)
        elif (site := reader.includer(path)) is not None:
            out[path] = (site, BY_INCLUDE)
        else:
            out[path] = (None, None)
    starts = [span.start for span in spans]
    modules: dict[str, list[tuple[str, ...]]] = {}
    for body in bodies:
        own = source_at(spans, starts, body.address)
        if own is None or out[own][0] is not None:
            continue
        named = {tuple(owner.split("::")[:-1]) for symbol in body.names for owner in symbol.owners}
        if len(named) == 1:
            modules.setdefault(own, []).append(named.pop())
    for path, (owner, _) in out.items():
        if owner is not None:
            continue
        common = _common_prefix(modules.get(path, []))
        if common:
            out[path] = ("::".join(common), BY_FUNCTIONS)
        elif (crate := reader.out_crate(path)) is not None:
            out[path] = (crate, BY_OUT_TREE)
    return out


def source_origin(rel: str | None) -> str:
    """Who wrote a wz source file, by its path in the checkout (`RustSources.checkout_file`, None
    for a file outside it): SCE's generator for a file under `out/`, SCE's runtimes for one under
    `vendor/sce/`, else a hand (wz's crates, the standard library, the crates of the cargo
    home). A path is read by its segments, so `output/` is no `out/`."""
    if rel is not None:
        parts = pathlib.PurePosixPath(rel).parts
        if parts[:1] == (OUT_TREE,):
            return GENERATED
        if parts[:2] == tuple(SCE_TREE.split("/")):
            return SCE_RUNTIME
    return HAND_WRITTEN


def wz_source_origins(paths: Iterable[str], reader: RustSources) -> dict[str, str]:
    """Each source file of the wz library -> who wrote it (`source_origin`)."""
    return {path: source_origin(reader.checkout_file(path)) for path in paths}


def pico_source_owners(spans: list[Span], exports: Iterable[str],
                       allocator: Iterable[str] = ()) -> dict[str, tuple[str | None, str | None]]:
    """Each source file of the zenoh-pico reference -> its path in the export (`exports`, the
    export's directory as the binary and as this host write it), `allocator/` and its path in the
    tree of zenoh-pico's allocator (`allocator`, that tree written both ways), or the C
    toolchain's."""
    roots = [e.rstrip("/") + "/" for e in exports]
    held = [a.rstrip("/") + "/" for a in allocator]
    out: dict[str, tuple[str | None, str | None]] = {}
    for path in sorted(span_files(spans)):
        rel = next((path[len(root):] for root in roots if path.startswith(root)), None)
        kept = next((path[len(root):] for root in held if path.startswith(root)), None)
        if rel is not None:
            owner = rel
        elif kept is not None:
            owner = f"{ALLOCATOR_OWNER}/{kept}"
        else:
            owner = f"{TOOLCHAIN_OWNER}/{path.lstrip('/')}"
        out[path] = (owner, BY_PATH)
    return out


# ── the rules and the tally ────────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Rules:
    names: tuple[tuple[str, re.Pattern[str], str], ...]
    owners: Mapping[str, str]
    separator: str


def side_rules(table: dict, side: str) -> Rules:
    spec = table["rules"][side]
    return Rules(tuple((key, re.compile(key), area) for key, area in spec["names"].items()),
                 dict(spec["owners"]), SEPARATOR[side])


def owner_rule(rules: Rules, owner: str) -> str | None:
    """The longest owner prefix that matches `owner` at a segment boundary, or None."""
    best: str | None = None
    for prefix in rules.owners:
        if owner == prefix or owner.startswith(prefix + rules.separator):
            if best is None or len(prefix) > len(best):
                best = prefix
    return best


def classify(rules: Rules, symbol: Symbol) -> tuple[str | None, tuple[str, ...]]:
    """The area that places `symbol`, or None, and the rules that placed it."""
    base = clone_base(symbol.name)
    for key, pattern, area in rules.names:
        if pattern.search(base):
            return area, (f"names {key}",)
    prefixes = [owner_rule(rules, owner) for owner in symbol.owners]
    if not prefixes or any(p is None for p in prefixes):
        return None, ()
    areas = {rules.owners[p] for p in prefixes if p is not None}
    if len(areas) != 1:
        return None, ()
    return areas.pop(), tuple(f"owners {p}" for p in prefixes)


@dataclass
class Tally:
    by_area: dict[str, int]
    total: int = 0
    # (bytes, names) of each body no rule placed, largest first.
    unclassified: list[tuple[int, tuple[str, ...]]] = field(default_factory=list)
    used: set[str] = field(default_factory=set)
    # (bytes, names) of each body's bytes no line row gives a source, largest first.
    unattributed: list[tuple[int, tuple[str, ...]]] = field(default_factory=list)

    @property
    def unclassified_bytes(self) -> int:
        return sum(size for size, _ in self.unclassified)

    @property
    def unattributed_bytes(self) -> int:
        return sum(size for size, _ in self.unattributed)


@dataclass(frozen=True)
class Body:
    """The names of one address: one body, at its largest size, in `area` (None when no rule
    places it), shown by `lead`, the shortest of its names that are placed in that area."""
    address: int
    size: int
    names: tuple[Symbol, ...]
    area: str | None
    lead: Symbol


def place_bodies(symbols: Iterable[Symbol], rules: Rules,
                 areas: list[str]) -> tuple[list[Body], set[str]]:
    """Each address one body, in the area most of its names are placed in, a tie to the area
    listed first; and the rules that placed a name."""
    by_address: dict[int, list[Symbol]] = {}
    for symbol in symbols:
        by_address.setdefault(symbol.address, []).append(symbol)
    bodies: list[Body] = []
    used: set[str] = set()
    for address in sorted(by_address):
        names = tuple(sorted(by_address[address], key=lambda s: s.name))
        placed: list[str | None] = []
        votes: dict[str, int] = {}
        for symbol in names:
            area, rule = classify(rules, symbol)
            used.update(rule)
            placed.append(area)
            if area is not None:
                votes[area] = votes.get(area, 0) + 1
        winner = min(votes, key=lambda a: (-votes[a], areas.index(a))) if votes else None
        lead = min(zip(names, placed),
                   key=lambda pair: (pair[1] != winner, len(pair[0].name), pair[0].name))[0]
        bodies.append(Body(address, max(s.size for s in names), names, winner, lead))
    return bodies, used


def tally_bodies(bodies: Iterable[Body], used: set[str], areas: list[str]) -> Tally:
    result = Tally({area: 0 for area in areas}, used=set(used))
    for body in bodies:
        result.total += body.size
        if body.area is None:
            result.unclassified.append((body.size, tuple(sorted({s.name for s in body.names}))))
        else:
            result.by_area[body.area] += body.size
    result.unclassified.sort(key=lambda body: (-body[0], body[1]))
    return result


def tally(symbols: Iterable[Symbol], rules: Rules, areas: list[str]) -> Tally:
    """The bytes of each area, each address one body (`place_bodies`)."""
    bodies, used = place_bodies(symbols, rules, areas)
    return tally_bodies(bodies, used, areas)


@dataclass(frozen=True)
class Piece:
    """The bytes of one body from one source: `source` the file the line table names (None for
    bytes it names none for), `owner` who wrote that file, `area` where the rules place them
    (None when none does)."""
    body: Body
    size: int
    source: str | None
    owner: str | None
    area: str | None
    # The language runtime file whose bytes these are, inlined here and given to the file of the
    # call that inlined them (`to_frames`); None for bytes of the file the line table names.
    inlined: str | None = None
    # Whether the line table names no source for these bytes and they are given to the file of the
    # frame that holds them (`frame_file`).
    framed: bool = False
    # Whether neither the line table nor a frame names a source for these bytes and they are placed
    # by the body's symbols (`symbol_piece`): `owner` is then a symbol's owner, not a file's.
    symbol_placed: bool = False
    # For a site's bytes inlined into code outside the sites, the owner of that code, which the
    # jobs read in place of `owner` (`site_caller`); None for every other piece.
    caller: str | None = None


def name_area(rules: Rules, body: Body, areas: list[str]) -> tuple[str | None, set[str]]:
    """The area the name rules give a body (the area most of its names are placed in, a tie to the
    area listed first), or None, and the rules that gave it."""
    votes: dict[str, int] = {}
    used: dict[str, set[str]] = {}
    for symbol in body.names:
        base = clone_base(symbol.name)
        for key, pattern, area in rules.names:
            if pattern.search(base):
                votes[area] = votes.get(area, 0) + 1
                used.setdefault(area, set()).add(f"names {key}")
                break
    if not votes:
        return None, set()
    winner = min(votes, key=lambda a: (-votes[a], areas.index(a)))
    return winner, used[winner]


def symbol_piece(rules: Rules, body: Body, size: int) -> tuple[Piece, set[str]]:
    """The `size` bytes of `body` neither a line nor a frame names a source for (module doc, "Who
    wrote a byte"), and the rules that placed them: in the area the body's symbols are placed in
    (`place_bodies`, its names' name rules, else their owners' rules); else unclassified by the
    owner its names carry, so a rule for that owner places them; else, a body whose names carry no
    owner, unattributed."""
    owners = sorted({owner for symbol in (body.lead, *body.names) for owner in symbol.owners},
                    key=lambda owner: (owner not in body.lead.owners, owner))
    owner = owners[0] if owners else None
    used: set[str] = set()
    if body.area is not None:
        for symbol in body.names:
            area, rule = classify(rules, symbol)
            if area == body.area:
                used.update(rule)
    if body.area is None and owner is None:
        return Piece(body, size, None, None, None), used
    return Piece(body, size, None, owner, body.area, symbol_placed=True), used


def site_caller(callers: Iterable[str], owner: str | None,
                owners: Mapping[str, tuple[str | None, str | None]],
                sites: re.Pattern[str] | None) -> str | None:
    """The owner the jobs read a site's bytes by (module doc, "The jobs"): for bytes of an owner
    `sites` matches, the owner of the first of `callers` (`inlined_callers`) it does not match;
    None for the bytes of any other owner, for a site's own code (no caller outside the sites) and
    where a caller's owner is not read (`owners`), so such bytes keep their owner's job."""
    if sites is None or owner is None or not sites.search(owner):
        return None
    for path in callers:
        found = owners.get(path, (None, None))[0]
        if found is None:
            return None
        if not sites.search(found):
            return found
    return None


def attribute(bodies: Iterable[Body], spans: list[Span],
              owners: Mapping[str, tuple[str | None, str | None]], rules: Rules,
              areas: list[str],
              sites: re.Pattern[str] | None = None) -> tuple[list[Piece], set[str]]:
    """Each body's bytes by the source the line table gives them (module doc, "Who wrote a byte"):
    a byte of the body's own file goes to the area a name rule gives the body when one does, every
    other byte to the owner rule of its file's owner; a byte no span gives a source goes by the
    body's symbols (`symbol_piece`). `spans` are `dwarf_spans`, so the file of inlined language
    runtime code is its caller's and the file of a byte of no source line its frame's. A piece of a
    site (`sites`, the owners of the side's `jobs` `sites`) inlined into other code also names that
    code's owner (`site_caller`), which moves no area. Returns the pieces and the rules that placed
    a byte."""
    starts = [span.start for span in spans]
    pieces: list[Piece] = []
    used: set[str] = set()
    for body in bodies:
        own = source_at(spans, starts, body.address)
        named, by_name = name_area(rules, body, areas)
        low, high = body.address, body.address + body.size
        sizes: dict[tuple[str | None, str | None, str | None, str | None, bool, str | None],
                    int] = {}
        covered = unsourced = 0
        at = max(bisect.bisect_right(starts, low) - 1, 0)
        while at < len(spans) and spans[at].start < high:
            span = spans[at]
            at += 1
            count = min(span.end, high) - max(span.start, low)
            if count <= 0:
                continue
            covered += count
            if span.source is None:
                unsourced += count
                continue
            moved = span.inlined
            owner = owners.get(span.source, (None, None))[0]
            caller = site_caller(span.callers, owner, owners, sites)
            if named is not None and span.source == own:
                used |= by_name
                key: tuple[str, str | None, str | None, str | None, bool, str | None] = (
                    span.source, owner, named, moved, span.framed, caller)
            else:
                prefix = owner_rule(rules, owner) if owner is not None else None
                if prefix is not None:
                    used.add(f"owners {prefix}")
                key = (span.source, owner, rules.owners[prefix] if prefix is not None else None,
                       moved, span.framed, caller)
            sizes[key] = sizes.get(key, 0) + count
        pieces += [Piece(body, count, source, owner_, area, moved_, framed, caller=caller_)
                   for (source, owner_, area, moved_, framed, caller_), count in sizes.items()]
        unsourced += body.size - covered
        if unsourced:
            piece, placed = symbol_piece(rules, body, unsourced)
            pieces.append(piece)
            used |= placed
    return pieces, used


def piece_label(piece: Piece) -> str:
    """How a piece's source is named in a finding and in --explain: its owner, else its file, else
    how its body's symbols placed it."""
    if piece.owner is not None:
        return piece.owner
    if piece.symbol_placed:
        return BY_SYMBOL
    return NO_LINE if piece.source is None else f"{NO_OWNER} {piece.source}"


def unattributed(piece: Piece) -> bool:
    """Whether no line, no frame and no symbol of its body names who wrote a piece's bytes."""
    return piece.source is None and not piece.symbol_placed


def tally_pieces(pieces: Iterable[Piece], used: set[str], areas: list[str]) -> Tally:
    """The bytes of each area by line, the unplaced ones by the owner (or file) that holds them, and
    the unattributed ones (`unattributed`) by the body that holds them."""
    result = Tally({area: 0 for area in areas}, used=set(used))
    unplaced: dict[str, int] = {}
    unlined: dict[tuple[str, ...], int] = {}
    for piece in pieces:
        result.total += piece.size
        if unattributed(piece):
            names = tuple(sorted({s.name for s in piece.body.names}))
            unlined[names] = unlined.get(names, 0) + piece.size
        elif piece.area is None:
            label = piece_label(piece)
            unplaced[label] = unplaced.get(label, 0) + piece.size
        else:
            result.by_area[piece.area] += piece.size
    result.unclassified = sorted(((size, (label,)) for label, size in unplaced.items()),
                                 key=lambda row: (-row[0], row[1]))
    result.unattributed = sorted(((size, names) for names, size in unlined.items()),
                                 key=lambda row: (-row[0], row[1]))
    return result


def unused_rules(table: dict, side: str, used: set[str]) -> list[str]:
    spec = table["rules"][side]
    return [f"{kind} {key}" for kind in RULE_KINDS for key in spec[kind]
            if f"{kind} {key}" not in used]


# ── the ledger ─────────────────────────────────────────────────────────────────────────────────


def load_ledger(path: pathlib.Path = LEDGER) -> object:
    if not path.is_file():
        return None
    return json.loads(path.read_text(encoding="utf-8"))


def area_ids(table: object) -> list[str]:
    areas = table.get("areas") if isinstance(table, dict) else None
    if not isinstance(areas, list):
        return []
    return [a["id"] for a in areas if isinstance(a, dict) and isinstance(a.get("id"), str)]


def pico_case_ids() -> list[str]:
    return [c.id for c in cost.CASES if c.package == "wz-capi-pico"]


def ledger_case_ids() -> list[str]:
    """The cases capability_cost_gate.py says this ledger reads (`Case.ledger`)."""
    return [c.id for c in cost.CASES if c.ledger]


def ledger_cases(table: object) -> dict:
    """The ledger's cases, each id -> its rows by area; empty when it has none that reads."""
    cases = table.get("cases") if isinstance(table, dict) else None
    return cases if isinstance(cases, dict) else {}


def measure_command(case_id: str) -> str:
    """The command that prints a case's rows, which an unfilled row's finding names."""
    return f"{MEASURE} {case_id}"


def rule_findings(table: object, case_ids: Iterable[str],
                  declared: Iterable[str] | None = None) -> list[str]:
    """What keeps the ledger from being read: its shape, its case, its areas and its rules. Static,
    so every shard and the selftest run it. `declared` are the cases the cost gate says the ledger
    reads (`ledger_case_ids` when None): the ledger's cases are those and no other, so a case
    added to the cost gate to be read by area is refused until the ledger holds it."""
    where = LEDGER.relative_to(ROOT)
    if not isinstance(table, dict):
        return [f"{where} is missing or is no object: the package library's areas are held there"]
    if table.get("schema") != LEDGER_SCHEMA:
        return [f"{where} is not schema {LEDGER_SCHEMA}"]
    out = [f"{where} has the unknown key {key!r}" for key in sorted(set(table) - TABLE_KEYS)]
    cases = table.get("cases")
    known = set(case_ids)
    if not isinstance(cases, dict) or not cases:
        out.append(f"{where}: cases is no object of the cases whose areas it holds")
    else:
        out += [f"{where}: case {case_id!r} is no pico case of capability_cost_gate.py, whose "
                f"builds this gate reads" for case_id in cases if case_id not in known]
        said = set(ledger_case_ids() if declared is None else declared)
        out += [f"{where}: case {case_id!r} is a pico case of capability_cost_gate.py that does "
                f"not say ledger=True, the cases this ledger reads"
                for case_id in cases if case_id in known and case_id not in said]
        out += [f"{where}: no case {case_id!r}, which capability_cost_gate.py says this ledger "
                f"reads (ledger=True): add it with every row unfilled, then set its rows from "
                f"{measure_command(case_id)}" for case_id in sorted(said - set(cases))]
        base = table.get("base_case")
        if not isinstance(base, str) or base not in cases:
            out.append(f"{where}: base_case {base!r} is none of its cases: --per-feature steps "
                       f"from it to each other case")
    limit = table.get("unclassified_bytes_at_most")
    if type(limit) is not int or limit < 0:
        out.append(f"{where}: unclassified_bytes_at_most is no byte count")
    if "unattributed_bytes_at_most" not in table:
        out.append(f"{where} has no unattributed_bytes_at_most (null until a run has read it)")
    else:
        limit = table["unattributed_bytes_at_most"]
        if limit is not None and (type(limit) is not int or limit < 0):
            out.append(f"{where}: unattributed_bytes_at_most is no byte count and not null")
    areas = table.get("areas")
    ids: list[str] = []
    if not isinstance(areas, list) or not areas:
        out.append(f"{where}: areas is no list of areas")
    else:
        for n, area in enumerate(areas):
            if not isinstance(area, dict) or set(area) != {"id", "title"}:
                out.append(f"{where}: area {n} must state exactly its id and its title")
                continue
            if not isinstance(area["id"], str) or not AREA_ID.fullmatch(area["id"]):
                out.append(f"{where}: area {n} has no id of the form {AREA_ID.pattern}")
                continue
            if area["id"] in ids:
                out.append(f"{where}: the area {area['id']!r} is declared twice")
                continue
            if not isinstance(area["title"], str) or not area["title"].strip():
                out.append(f"{where}: the area {area['id']!r} has no title")
            ids.append(area["id"])
    rules = table.get("rules")
    if not isinstance(rules, dict) or set(rules) != set(SIDES):
        return out + [f"{where}: rules must hold exactly the sides {', '.join(SIDES)}"]
    for side in SIDES:
        spec = rules[side]
        if not isinstance(spec, dict) or set(spec) != set(RULE_KINDS):
            out.append(f"{where}: the {side} rules must hold exactly {', '.join(RULE_KINDS)}")
            continue
        named: set[str] = set()
        for kind in RULE_KINDS:
            entries = spec[kind]
            if not isinstance(entries, dict):
                out.append(f"{where}: the {side} {kind} rules are no object")
                continue
            for key, area in entries.items():
                if isinstance(area, str) and area in ids:
                    named.add(area)
                else:
                    out.append(f"{where}: the {side} {kind} rule {key!r} names {area!r}, which is "
                               f"no declared area")
                if kind == "names":
                    try:
                        re.compile(key)
                    except re.error as e:
                        out.append(f"{where}: the {side} name rule {key!r} is no regular "
                                   f"expression ({e})")
                elif not OWNER_SHAPE[side].fullmatch(key) or ".." in key.split("/"):
                    shape = "crate::module path" if side == "wz" else "relative source path"
                    out.append(f"{where}: the {side} owner rule {key!r} is no {shape}")
        for area in ids:
            if area not in named:
                out.append(f"{where}: no {side} rule names the area {area!r}, so its {side} side "
                           f"would read no byte")
    return (out + allocator_findings(table.get("allocator")) + transition_findings(table, ids)
            + jobs_findings(table, list(cases) if isinstance(cases, dict) else []))


def relative_path(text: object) -> bool:
    """Whether `text` is a path relative to a directory it cannot leave."""
    if not isinstance(text, str) or not text or text.startswith("/"):
        return False
    parts = text.split("/")
    return ".." not in parts and "" not in parts


def allocator_findings(spec: object, root: pathlib.Path = ROOT) -> list[str]:
    """What keeps the ledger's `allocator` from naming one pinned allocator whose files in the
    checkout under `root` are the ones it pins (module doc, "The heap boundary")."""
    where = f"{LEDGER.relative_to(ROOT)}: allocator"
    if not isinstance(spec, dict):
        return [f"{where} is no object: the allocator zenoh-pico's image links is counted from it"]
    out = [f"{where} has the unknown key {key!r}" for key in sorted(set(spec) - ALLOCATOR_KEYS)]
    missing = sorted(ALLOCATOR_KEYS - {"about"} - set(spec))
    if missing:
        return out + [f"{where} states no {', '.join(missing)}"]
    if not relative_path(spec["tree"]):
        out.append(f"{where}: tree {spec['tree']!r} is no relative path of the checkout")
    for key in ("upstream", "tag"):
        if not isinstance(spec[key], str) or not spec[key]:
            out.append(f"{where}: {key} is empty")
    if not isinstance(spec["commit"], str) or not COMMIT_ID.fullmatch(spec["commit"]):
        out.append(f"{where}: commit is no full commit id of its upstream")
    api = spec["api"]
    if (not isinstance(api, list) or not api
            or not all(isinstance(name, str) and C_NAME.fullmatch(name) for name in api)
            or len(set(api)) != len(api)):
        out.append(f"{where}: api is no list of distinct C function names")
    files = spec["files"]
    if (not isinstance(files, dict) or not files
            or not all(relative_path(rel) and isinstance(digest, str)
                       and SHA256_HEX.fullmatch(digest) for rel, digest in files.items())):
        return out + [f"{where}: files is no object of each file's path in the tree and its sha256"]
    sources = spec["sources"]
    if (not isinstance(sources, list) or not sources
            or not all(isinstance(rel, str) and rel in files and rel.endswith(".c")
                       for rel in sources)):
        out.append(f"{where}: sources is no list of the .c files of files that are compiled")
    if out:
        return out
    tree = root / spec["tree"]
    for rel, digest in sorted(files.items()):
        path = tree / rel
        if not path.is_file():
            out.append(f"{where}: {spec['tree']}/{rel} is missing")
        elif hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            out.append(f"{where}: {spec['tree']}/{rel} is not the file the ledger pins (sha256 "
                       f"{digest}): the allocator is {spec['tag']} as its upstream has it, and "
                       f"another is a new pin")
    return out


RUNCI = ROOT / "scripts" / "run-ci.sh"
LANES_DECL = ROOT / lane_decl.DECL_PATH
#: A layer function of the dispatch script, its name and its body to the brace that closes it at
#: the start of a line.
_LAYER_FN = re.compile(r"^(layer_[a-z0-9_]+)\(\) \{\n(.*?)^\}$", re.M | re.S)
#: A run of this gate that reads a case, and so builds the allocator beside its reference.
_READING_RUN = re.compile(r"scripts/lib/size_ledger_gate\.py --(?:check|measure|explain|landing)\b")


def reading_lane_findings(spec: object, runci: str, lanes_text: str) -> list[str]:
    """The lanes whose function runs a reading of the ledger's cases and whose entry in the lane
    declaration does not hold every file of the allocator's tree. The ledger names the tree by a
    value, which no reader of a lane's inputs follows, so a lane's key holds the tree only by its
    `decl` (docs/design/size-ratchet-at-landing.md, section 2); without it an edit of the
    allocator moves no key, and the lane's pass at the old key is inherited."""
    if (not isinstance(spec, dict) or not isinstance(spec.get("tree"), str)
            or not isinstance(spec.get("files"), dict)):
        return []
    paths = [f"{spec['tree']}/{rel}" for rel in sorted(spec["files"])]
    entries, _ = lane_decl.parse(lanes_text)
    by_fn = {entry.fn: entry for entry in entries}
    out: list[str] = []
    for fn, body in _LAYER_FN.findall(runci):
        if not _READING_RUN.search(body):
            continue
        entry = by_fn.get(fn)
        if entry is None:
            out.append(f"{fn} of {RUNCI.relative_to(ROOT)} reads the ledger's cases and no entry "
                       f"of {lane_decl.DECL_PATH} names it")
            continue
        globs = [glob_regex(pattern) for pattern in entry.decl]
        missing = [path for path in paths if not any(g.fullmatch(path) for g in globs)]
        if missing:
            out.append(f"lane {entry.id} ({fn}) reads the ledger's cases and builds the allocator "
                       f"from {spec['tree']}, and its entry in {lane_decl.DECL_PATH} declares "
                       f"none of {', '.join(missing)}: add \"{spec['tree']}/**\" to its decl, or "
                       f"an edit of the allocator moves no key of the lane")
    return out


def transition_findings(table: dict, ids: list[str]) -> list[str]:
    """What keeps the ledger's `transition`, when it has one, from saying where each byte it moves
    was before (module doc, "The heap boundary" and "A boundary that moves"): per side each owner
    rule it moves with the area it held, or null where it was counted nowhere, an area other than
    the one the rule places it in now. A transition that adds an area (`area`) names every owner
    rule of that area and no name rule places bytes in it, as a name places no file whose earlier
    area a rule could say; one that moves rules between declared areas restates the cases' rows
    (`rebased`, `rebased_findings`)."""
    transition = table.get("transition")
    if transition is None:
        return []
    where = f"{LEDGER.relative_to(ROOT)}: transition"
    if not isinstance(transition, dict):
        return [f"{where} is no object"]
    out = [f"{where} has the unknown key {key!r}"
           for key in sorted(set(transition) - TRANSITION_KEYS)]
    area = transition.get("area")
    if "area" in transition and (not isinstance(area, str) or area not in ids):
        return out + [f"{where}: area {area!r} is no declared area"]
    of_area = f" of {area!r}" if area is not None else ""
    rules = table.get("rules")
    for side in SIDES:
        before = transition.get(side)
        if not isinstance(before, dict):
            out.append(f"{where}: {side} is no object of the {side} owner rules it moves, each "
                       f"with the area it held before (null: counted nowhere)")
            continue
        spec = rules.get(side) if isinstance(rules, dict) else None
        if (not isinstance(spec, dict) or not isinstance(spec.get("owners"), dict)
                or not isinstance(spec.get("names"), dict)):
            continue
        owners = spec["owners"]
        for key, was in before.items():
            now = owners.get(key)
            if now is None or (area is not None and now != area):
                out.append(f"{where}: {side} names {key!r}, which is no {side} owner rule{of_area}")
                continue
            if was is not None and (not isinstance(was, str) or was not in ids or was == now):
                out.append(f"{where}: {side} says {key!r} held {was!r} before, which is no "
                           f"declared area other than {now!r}")
        if area is None:
            continue
        out += [f"{where}: the {side} owner rule {key!r} places bytes in {area!r}, and {side} does "
                f"not say where they were before" for key, placed in owners.items()
                if placed == area and key not in before]
        out += [f"{where}: the {side} name rule {key!r} places bytes in {area!r}, which the "
                f"boundary before cannot give an area; place them by an owner rule"
                for key, placed in spec["names"].items() if placed == area]
    return out + rebased_findings(table, ids)


def _byte_pair(value: object) -> tuple[int, int] | None:
    """`value` as a pair of byte counts `[wz, pico]`, or None where it is no such pair."""
    if (isinstance(value, list) and len(value) == 2
            and all(type(v) is int and v >= 0 for v in value)):
        return value[0], value[1]
    return None


def rebased_findings(table: dict, ids: list[str]) -> list[str]:
    """What keeps the transition's `rebased` record from restating each case's rows on the
    boundary it moves to by the bytes one build read on both (module doc, "A boundary that
    moves"): per case the tip that build was of and, for every declared area, its bytes on the
    boundary before and on the new one (`[wz, pico]`), whose sums are the same on each side, so
    the whole image's bytes and ratio stay; and, for an area whose bytes moved and whose row has a
    reading, the reading that row held (`was`), which the row's reading now is moved by those
    bytes and by nothing else. A row's bound is its reading's ratio rounded up (`row_findings`),
    so it moves with them. A transition that counts code counted nowhere before moves a total, and
    restates no row."""
    transition = table.get("transition")
    rebased = transition.get("rebased") if isinstance(transition, dict) else None
    if rebased is None:
        return []
    where = f"{LEDGER.relative_to(ROOT)}: transition: rebased"
    if not isinstance(rebased, dict):
        return [f"{where} is no object"]
    out: list[str] = []
    if transition.get("area") is not None or any(
            was is None for side in SIDES
            for was in (transition.get(side) or {}).values()):
        out.append(f"{where}: the transition adds an area or counts code counted nowhere before, "
                   f"which moves a total; it restates no row")
    cases = ledger_cases(table)
    for case_id, record in rebased.items():
        at = f"{where}: {case_id}"
        rows = cases.get(case_id)
        if not isinstance(rows, dict):
            out.append(f"{at}: no case of the ledger")
            continue
        if not isinstance(record, dict):
            out.append(f"{at} is no object")
            continue
        out += [f"{at} has the unknown key {key!r}" for key in sorted(set(record) - REBASED_KEYS)]
        tip = record.get("tip")
        if not isinstance(tip, str) or not COMMIT_ID.fullmatch(tip):
            out.append(f"{at}: its tip is no commit id: the commit whose build was read on both "
                       f"boundaries")
        areas = record.get("areas")
        if not isinstance(areas, dict) or set(areas) != set(ids):
            out.append(f"{at}: its areas are not every declared area, each read on both "
                       f"boundaries ({', '.join(ids)})")
            continue
        sums = {"before": [0, 0], "after": [0, 0]}
        whole = True
        for aid in ids:
            entry = areas[aid]
            if not isinstance(entry, dict):
                out.append(f"{at}: {aid} is no object")
                whole = False
                continue
            out += [f"{at}: {aid} has the unknown key {key!r}"
                    for key in sorted(set(entry) - REBASED_AREA_KEYS)]
            pairs = {when: _byte_pair(entry.get(when)) for when in ("before", "after")}
            if None in pairs.values():
                out.append(f"{at}: {aid} states its bytes before and after as [wz, pico] each")
                whole = False
                continue
            for when, pair in pairs.items():
                sums[when][0] += pair[0]
                sums[when][1] += pair[1]
            moved = (pairs["after"][0] - pairs["before"][0],
                     pairs["after"][1] - pairs["before"][1])
            row = rows.get(aid)
            reading = row.get("reading") if isinstance(row, dict) else None
            if moved == (0, 0) or not isinstance(reading, dict):
                if "was" in entry:
                    out.append(f"{at}: {aid} reads the same bytes on both boundaries or has no "
                               f"reading, so its row is not restated and names no reading it was")
                continue
            was = _byte_pair(entry.get("was"))
            if was is None:
                out.append(f"{at}: {aid}'s row moves with the boundary, and `was` does not state "
                           f"the reading it held before as [wz_text, pico_text]")
                continue
            want = [was[0] + moved[0], was[1] + moved[1]]
            now = [reading.get("wz_text"), reading.get("pico_text")]
            if now != want:
                out.append(f"{at}: {aid}'s reading is {now}, and the reading it held ({list(was)}) "
                           f"moved by the bytes the boundary moves ({moved[0]:+d}, {moved[1]:+d}) "
                           f"is {want}: a row moves with its boundary by those bytes and by "
                           f"nothing else")
        if whole and sums["before"] != sums["after"]:
            out.append(f"{at}: its areas sum to {sums['before']} on the boundary before and "
                       f"{sums['after']} on the new one: a boundary that moves gives bytes to "
                       f"another area, it neither adds nor drops one, so the whole image's bytes "
                       f"and ratio stay")
    return out


def row_population_findings(table: object) -> list[str]:
    """What keeps every declared area of every case from having exactly one well-formed row. A
    row whose ratio_at_most is null is well formed here (the unfilled form), and the grade refuses
    it."""
    where = LEDGER.relative_to(ROOT)
    ids = area_ids(table)
    out: list[str] = []
    for case_id, rows in ledger_cases(table).items():
        if not isinstance(rows, dict):
            out.append(f"{case_id}: its rows in {where} are no object")
            continue
        out += [f"{case_id}: {area}: no row in {where}: an area is held from the commit that "
                f"declares it, and a case from the commit that adds it; "
                f"{measure_command(case_id)} prints its row" for area in ids if area not in rows]
        for area, row in rows.items():
            if area not in ids:
                out.append(f"{case_id}: {area}: a row in {where} for no declared area")
            else:
                out += [f"{case_id}: {finding}" for finding in row_findings(area, row)]
    return out


def ledger_findings(table: object, case_ids: Iterable[str],
                    declared: Iterable[str] | None = None) -> list[str]:
    return rule_findings(table, case_ids, declared) + row_population_findings(table)


def unclassified_findings(side: str, tallied: Tally, limit: int) -> list[str]:
    if tallied.unclassified_bytes <= limit:
        return []
    shown = "; ".join(f"{size} B {' = '.join(names)}"
                      for size, names in tallied.unclassified[:UNCLASSIFIED_NAMED])
    return [f"{side}: {tallied.unclassified_bytes} bytes of text from {len(tallied.unclassified)} "
            f"owner(s) that no rule of {LEDGER.relative_to(ROOT)} places, over the {limit} it "
            f"allows; give each an area by a rule, largest first: {shown}"]


def unattributed_findings(side: str, tallied: Tally, limit: int | None) -> list[str]:
    """The finding for unattributed bytes over the limit, or for a limit not yet filled."""
    where = LEDGER.relative_to(ROOT)
    if limit is None:
        return [f"{side}: unattributed_bytes_at_most of {where} is null: this run reads "
                f"{tallied.unattributed_bytes} bytes of text no line, frame or symbol owner "
                f"places, and the limit is "
                f"set from a run of both sides"]
    if tallied.unattributed_bytes <= limit:
        return []
    shown = "; ".join(f"{size} B {' = '.join(names)}"
                      for size, names in tallied.unattributed[:UNCLASSIFIED_NAMED])
    return [f"{side}: {tallied.unattributed_bytes} bytes of text in {len(tallied.unattributed)} "
            f"bodies have no source line, no frame and no symbol that names an owner or an area, "
            f"over the {limit} {where} allows, so the areas no longer hold the code they are read "
            f"from; the bodies that hold most: {shown}"]


def area_readings(areas: list[str], wz: Tally, pico: Tally, pin: str, toolchain: str,
                  date: str) -> tuple[dict[str, dict], list[str]]:
    """Each area's reading, and the findings of the areas that have no ratio."""
    readings: dict[str, dict] = {}
    findings: list[str] = []
    for area in areas:
        mine, theirs = wz.by_area[area], pico.by_area[area]
        if mine == 0 or theirs == 0:
            side = "zenoh-pico" if theirs == 0 else "wz"
            findings.append(f"{area}: {side} has no byte in this area ({mine} of wz, {theirs} of "
                            f"zenoh-pico), so it has no ratio: the {side} rules give it none of "
                            f"{side}'s code")
            continue
        readings[area] = ceiling_reading(mine, theirs, pin, toolchain, date)
    return readings, findings


def grade_areas(rows: Mapping[str, object], readings: Mapping[str, dict],
                remeasure: str = MEASURE) -> tuple[list[str], list[str]]:
    """The findings and the notes of each area's reading against its well-formed row (one case's
    rows); a missing or malformed row is `row_population_findings`' to name. `remeasure` is the
    command that prints the case's rows."""
    findings: list[str] = []
    notes: list[str] = []
    for area, reading in readings.items():
        row = rows.get(area)
        if not isinstance(row, dict) or row_findings(area, row):
            continue
        found, said = grade_ceiling(area, row, reading, remeasure, table=LEDGER,
                                    win_closes_debt=False)
        findings += found
        notes += said
    return findings, notes


def row_debt(row: object) -> str | None:
    debt = row.get("debt") if isinstance(row, dict) else None
    return debt if isinstance(debt, str) else None


def held_at(row: object) -> str:
    if not isinstance(row, dict):
        return "no row"
    if "verdict" in row:
        return "win (locked)"
    if row.get("ratio_at_most") is None:
        return "unfilled"
    return f"at most {row['ratio_at_most']}"


def table_lines(table: dict, rows: Mapping[str, object], wz: Tally, pico: Tally) -> list[str]:
    """One case's areas against its rows, its total, and its unclassified and unattributed
    bytes."""
    lines = [f"  size-ledger:   {'area':<10} {'wz':>9} {'zenoh-pico':>11} {'ratio':>8}  row"]
    for area in table["areas"]:
        aid = area["id"]
        mine, theirs = wz.by_area[aid], pico.by_area[aid]
        ratio = f"{mine / theirs:.4f}" if theirs else "-"
        lines.append(f"  size-ledger:   {aid:<10} {mine:>9} {theirs:>11} {ratio:>8}  "
                     f"{held_at(rows.get(aid))}; {area['title']}")
    total = f"{wz.total / pico.total:.4f}" if pico.total else "-"
    lines.append(f"  size-ledger:   {'total':<10} {wz.total:>9} {pico.total:>11} {total:>8}  "
                 f"(the case's text is held by deploy/pico_host_ceiling.json)")
    lines.append(f"  size-ledger:   unclassified: {wz.unclassified_bytes} bytes of wz, "
                 f"{pico.unclassified_bytes} of zenoh-pico, at most "
                 f"{table['unclassified_bytes_at_most']} each")
    limit = table["unattributed_bytes_at_most"]
    lines.append(f"  size-ledger:   unattributed (no source line, frame or symbol owner): "
                 f"{wz.unattributed_bytes} "
                 f"bytes of wz, {pico.unattributed_bytes} of zenoh-pico, "
                 f"{'no limit yet' if limit is None else f'at most {limit} each'}")
    return lines


def boundary_before(transition: Mapping[str, object], side: str, pieces: Iterable[Piece],
                    rules: Rules, areas: list[str]) -> tuple[dict[str, int], int]:
    """One side's bytes of each area and its total as the boundary before `transition` read them
    (module doc, "The heap boundary" and "A boundary that moves"): a byte an owner rule the
    transition moves places goes back to the area that rule held, or is left out where it was
    counted nowhere; every other byte reads as it does. An area the transition adds is none of the
    boundary before's."""
    added = transition.get("area")
    held = transition[side]
    assert isinstance(held, dict)
    by_area = {area: 0 for area in areas if area != added}
    total = 0
    for piece in pieces:
        area = piece.area
        prefix = owner_rule(rules, piece.owner) if piece.owner is not None else None
        if prefix in held and area == rules.owners.get(prefix):
            was = held[prefix]
            if was is None:
                continue
            area = was
        total += piece.size
        if area in by_area:
            by_area[area] += piece.size
    return by_area, total


def rebase_record(table: dict, rows: Mapping[str, object], pieces: Mapping[str, list[Piece]],
                  tip: str) -> tuple[dict, dict]:
    """One case's record of the ledger's transition, read from one build of `tip` on both
    boundaries, and its rows restated on the new one (module doc, "A boundary that moves"): every
    declared area's bytes before and after as [wz, pico], and for an area whose bytes moved and
    whose row has a reading, the reading it was and the row moved by those bytes, its bound the
    moved reading's ratio rounded up."""
    transition = table["transition"]
    areas = area_ids(table)
    before = {side: boundary_before(transition, side, pieces[side], side_rules(table, side),
                                    areas)[0] for side in SIDES}
    after = {side: {aid: 0 for aid in areas} for side in SIDES}
    for side in SIDES:
        for piece in pieces[side]:
            if piece.area in after[side]:
                after[side][piece.area] += piece.size
    entries: dict[str, dict] = {}
    restated: dict[str, dict] = {}
    for aid in areas:
        entry = {"before": [before["wz"].get(aid, 0), before["pico"].get(aid, 0)],
                 "after": [after["wz"][aid], after["pico"][aid]]}
        entries[aid] = entry
        moved = (entry["after"][0] - entry["before"][0], entry["after"][1] - entry["before"][1])
        row = rows.get(aid)
        reading = row.get("reading") if isinstance(row, dict) else None
        if moved == (0, 0) or not isinstance(reading, dict):
            continue
        entry["was"] = [reading["wz_text"], reading["pico_text"]]
        wz_text, pico_text = reading["wz_text"] + moved[0], reading["pico_text"] + moved[1]
        again = {**row, "reading": {**reading, "wz_text": wz_text, "pico_text": pico_text}}
        if row.get("ratio_at_most") is not None:
            again["ratio_at_most"] = ceil_ratio(wz_text, pico_text)
        restated[aid] = again
    return {"tip": tip, "areas": entries}, restated


def head_commit() -> str | None:
    """The commit the tree's HEAD is, which a build of the tree is of; None where git says none."""
    done = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True,
                          text=True)
    head = done.stdout.strip()
    return head if done.returncode == 0 and COMMIT_ID.fullmatch(head) else None


#: What a reading's code tree leaves out (`code_tree`): the paths that hold readings, records and
#: prose, which no build reads, so committing a reading beside the code it was read from does not
#: change what it names.
CODE_TREE_EXCLUDED = ("docs/", "deploy/size-steps/", "deploy/entity_image.toml", "deploy/size_register.toml")
CODE_TREE_EXCLUDED_SUFFIXES = (".md",)


def code_tree(root: pathlib.Path = ROOT, rev: str = "HEAD") -> str | None:
    """The sha256 of what a build of 'rev' is made of: every entry of its tree (mode, kind, object
    and path; a submodule's commit among them) but those under CODE_TREE_EXCLUDED and the files
    CODE_TREE_EXCLUDED_SUFFIXES end, in git's order; None where git does not say. The measurement
    writes it (`measured_source`) and entity_image_gate.py asks it of the tree it judges, one
    function for both."""
    done = subprocess.run(["git", "-C", str(root), "ls-tree", "-r", "-z", "--full-tree", rev],
                          capture_output=True)
    if done.returncode != 0:
        return None
    digest = hashlib.sha256()
    for entry in done.stdout.split(b"\0"):
        path = entry.partition(b"\t")[2].decode("utf-8", "surrogateescape")
        if not entry or path.startswith(CODE_TREE_EXCLUDED) or path.endswith(CODE_TREE_EXCLUDED_SUFFIXES):
            continue
        digest.update(entry + b"\0")
    return digest.hexdigest()


def measured_source(root: pathlib.Path = ROOT) -> dict[str, object]:
    """What a reading of the checkout at `root` was measured from: its HEAD commit, that commit's
    tree, the code tree of it (`code_tree`), and whether a tracked file (a submodule's commit among
    them) differs from it, so the tree does not stand for what was built (None for each that git
    does not say)."""
    def said(*words: str) -> str | None:
        done = subprocess.run(["git", "-C", str(root), *words], capture_output=True, text=True)
        return done.stdout.strip() if done.returncode == 0 else None

    commit, tree = said("rev-parse", "--verify", "HEAD^{commit}"), said("rev-parse", "--verify", "HEAD^{tree}")
    status = said("status", "--porcelain", "--untracked-files=no")
    known = commit is not None and COMMIT_ID.fullmatch(commit) is not None
    return {"commit": commit if known else None,
            "tree": tree if tree and COMMIT_ID.fullmatch(tree) else None,
            "code_tree": code_tree(root) if known else None,
            "changed": None if status is None else status != ""}


def rebase_lines(table: dict, case_id: str, rows: Mapping[str, object],
                 pieces: Mapping[str, list[Piece]]) -> list[str]:
    """The record and the restated rows of one case under a transition that moves owner rules
    between declared areas, on one line (`REBASE_LINE`) for the change that commits them; none
    under a transition that adds an area, or none, or once the case's record is committed."""
    transition = table.get("transition")
    if not isinstance(transition, dict) or transition.get("area") is not None:
        return []
    rebased = transition.get("rebased")
    if isinstance(rebased, dict) and case_id in rebased:
        return []
    tip = head_commit()
    if tip is None:
        return ["  size-ledger:   no record of the transition: git names no HEAD commit"]
    record, restated = rebase_record(table, rows, pieces, tip)
    return [REBASE_LINE + json.dumps({"case": case_id, "record": record, "rows": restated})]


def before_lines(table: dict, pieces: Mapping[str, list[Piece]]) -> list[str]:
    """Each area and the total under the boundary before the ledger's `transition`, for the one
    transition it is kept for; none when the ledger has none."""
    transition = table.get("transition")
    if not isinstance(transition, dict):
        return []
    areas = area_ids(table)
    read = {side: boundary_before(transition, side, pieces[side], side_rules(table, side), areas)
            for side in SIDES}
    (wz, wz_total), (pico, pico_total) = read["wz"], read["pico"]
    moved = (f"the {transition['area']} area" if transition.get("area") is not None
             else "the owner rules the transition moves")
    lines = [f"  size-ledger:   before {moved} (printed for one transition; the rows grade the "
             f"table above):"]
    for aid in wz:
        ratio = f"{wz[aid] / pico[aid]:.4f}" if pico[aid] else "-"
        lines.append(f"  size-ledger:   {aid:<10} {wz[aid]:>9} {pico[aid]:>11} {ratio:>8}")
    total = f"{wz_total / pico_total:.4f}" if pico_total else "-"
    lines.append(f"  size-ledger:   {'total':<10} {wz_total:>9} {pico_total:>11} {total:>8}")
    return lines


# ── the per-job ratchet ────────────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class JobRow:
    """One row of a side's job table: the job (and family) of a byte whose owner label `owner`
    matches and, when `name` is stated, a name of whose body it matches; such a row places bytes
    in each case of `places_in`."""
    job: str
    family: str | None
    owner: re.Pattern[str]
    name: re.Pattern[str] | None
    places_in: frozenset[str] = frozenset()


def job_rows(table: dict, side: str) -> tuple[JobRow, ...]:
    return tuple(JobRow(row["job"], row.get("family"), re.compile(row["owner"]),
                        re.compile(row["name"]) if "name" in row else None,
                        frozenset(row.get("places_in", ())))
                 for row in table["jobs"][side])


def job_sites(table: dict, side: str) -> re.Pattern[str] | None:
    """The owners of a side's sites (module doc, "The jobs"), whose bytes inlined into other code
    the jobs read by that code's owner; None where the ledger states none for the side."""
    jobs = table.get("jobs")
    sites = jobs.get("sites", {}) if isinstance(jobs, dict) else {}
    pattern = sites.get(side) if isinstance(sites, dict) else None
    return None if pattern is None else re.compile(pattern)


def job_families(table: dict) -> dict[str, list[str]]:
    """Each job that has families -> its declared families."""
    families = table["jobs"].get("families", {})
    return {job: [entry["id"] for entry in listed] for job, listed in families.items()}


def job_keys(table: dict) -> list[str]:
    """Every key a case's job ceilings state, in order: each job, each of its families and its
    `other` family after it, and the job `other` last."""
    families = job_families(table)
    out: list[str] = []
    for entry in table["jobs"]["ids"]:
        job = entry["id"]
        out.append(job)
        if job in families:
            out += [f"{job}/{family}" for family in (*families[job], JOB_OTHER)]
    return out + [JOB_OTHER]


def job_row(rows: Iterable[JobRow], label: str, names: Iterable[str]) -> int | None:
    """The place in `rows` of the first row that places a byte of owner label `label` in a body
    of `names`, `None` where none does."""
    names = tuple(names)
    for at, row in enumerate(rows):
        if row.owner.search(label) and (row.name is None
                                        or any(row.name.search(name) for name in names)):
            return at
    return None


def row_job(rows: Sequence[JobRow], families: Mapping[str, list[str]],
            at: int | None) -> tuple[str, str | None]:
    """The job and the family of a byte the row at `at` of `rows` places (`job_row`): a job with
    families whose row names none puts it in its `other` family; no row puts it in the job
    `other`, which is reported and ratcheted like every job, never dropped."""
    if at is None:
        return JOB_OTHER, None
    row = rows[at]
    if row.family is None and row.job in families:
        return row.job, JOB_OTHER
    return row.job, row.family


def job_of(rows: Sequence[JobRow], families: Mapping[str, list[str]], label: str,
           names: Iterable[str]) -> tuple[str, str | None]:
    """The job and the family of a byte of owner label `label` in a body of `names`, by the first
    row that places it (`job_row`, `row_job`)."""
    return row_job(rows, families, job_row(rows, label, names))


@dataclass(frozen=True)
class JobReading:
    """One side's bytes of each job and each family (`jobs`, by `job_keys`) and of each row of
    its table, in the table's order (`rows`)."""
    jobs: dict[str, int]
    rows: tuple[int, ...]


# What a demangler writes where the source has no name: a closure, a shim, a constant
# (`{closure#0}`, `{shim:vtable#0}`; `{{closure}}` in the legacy form).
_DEMANGLER_TAG = re.compile(r"\{[a-z]+(?::[a-z]+)?#\d+\}|\{\{[a-z]+\}\}")


def job_names(body: Body, demangled: Mapping[str, str]) -> tuple[str, ...]:
    """The names of `body` a job row's `name` reads: each symbol's function (`clone_base`) as
    `--bodies` shows it, demangled (`demangled`; a name it does not hold, a C name among them,
    stands for itself), less the tags the demangler writes for what has no name in the source
    (`_DEMANGLER_TAG`). A v0 mangling writes an identifier after its length (`10open_group`), so
    a pattern written against the source's names would not match the mangled text; a tag is no
    such name, and `{closure#0}` would place every closure's bytes by the word `closure`. The
    generic arguments stay: the bytes of `drop_glue::<T>` are T's, as the mangling names T."""
    return tuple(sorted({_DEMANGLER_TAG.sub("", demangled.get(base, base))
                         for base in (clone_base(symbol.name) for symbol in body.names)}))


def job_bytes(pieces: Iterable[Piece], rows: tuple[JobRow, ...],
              families: Mapping[str, list[str]], keys: list[str],
              demangled: Mapping[str, str]) -> JobReading:
    """One side's bytes of each job and each family (`keys`), each piece by its owner label
    (`piece_label`) and the names of its body (`job_names`), and by the row that placed them."""
    out = {key: 0 for key in keys}
    by_row = [0] * len(rows)
    seen: dict[tuple[str, tuple[str, ...]], int | None] = {}
    for piece in pieces:
        label = piece.caller if piece.caller is not None else piece_label(piece)
        names = job_names(piece.body, demangled)
        if (label, names) not in seen:
            seen[(label, names)] = job_row(rows, label, names)
        at = seen[(label, names)]
        if at is not None:
            by_row[at] += piece.size
        job, family = row_job(rows, families, at)
        out[job] += piece.size
        if family is not None:
            out[f"{job}/{family}"] += piece.size
    return JobReading(out, tuple(by_row))


def name_rows(case_id: str, side: str, rows: Sequence[JobRow],
              placed: Sequence[int]) -> tuple[list[str], list[str]]:
    """The findings and the notes of a side's rows narrowed by name in the case `case_id` (module
    doc, "The jobs"): the bytes each placed, which is what its `places_in` is read from, and a
    row that placed none in a case its `places_in` names."""
    narrowed = [(n, row) for n, row in enumerate(rows) if row.name is not None]
    if not narrowed:
        return [], []
    findings = [f"{side} job row {n} ({row.job}{'/' + row.family if row.family else ''}, name "
                f"{row.name.pattern!r}) placed no byte of {case_id}, a case its places_in "
                f"names: its name matches no name of the case's bodies as `job_names` reads them, "
                f"or the work it names left the case, and the commit that removed it drops the "
                f"case from places_in"
                for n, row in narrowed if row.name is not None and case_id in row.places_in
                and placed[n] == 0]
    said = (f"the {side} job rows narrowed by name, the bytes each placed: "
            + ", ".join(f"row {n} {row.job}{'/' + row.family if row.family else ''} {placed[n]}"
                        for n, row in narrowed))
    return findings, [said]


def over_ceilings(at_most: Mapping[str, object], reading: Mapping[str, int]) -> list[str]:
    """The keys of `reading` over their ceiling in `at_most`; an unfilled ceiling is none."""
    return [key for key, value in reading.items()
            if type(at_most.get(key)) is int and value > at_most[key]]


def lowered(at_most: Mapping[str, object], reading: Mapping[str, int]) -> dict[str, int]:
    """Each key of `reading` at the lower of its ceiling and its reading, the reading where the
    ceiling is unfilled: the one rule a ceiling moves down by, which a run prints and the
    postsubmit sheriff commits (module doc, "The ratchet at every landing"). A reading with a job
    over its ceiling lowers none and only fills the unfilled ones: the ceilings are the last
    reading at which every job passed (docs/design/api-twin-reading-per-landing.md 3.3), and a ceiling
    lowered from a red one holds main to a tree no passing reading judged, so the landings that
    went in after that tree, inside the ceilings they landed under, read red at once."""
    red = bool(over_ceilings(at_most, reading))
    out: dict[str, int] = {}
    for key, value in reading.items():
        bound = at_most.get(key)
        if type(bound) is not int:
            out[key] = value
        else:
            out[key] = bound if red else min(bound, value)
    return out


def grade_jobs(case_id: str, ceiling: Mapping[str, object], wz: Mapping[str, int],
               date: str) -> tuple[list[str], list[str], dict]:
    """The findings and the notes of a case's wz job bytes against its ceilings, and the ceilings
    this reading sets (`lowered`), so a printed ceiling is never above the ledger's."""
    at_most = ceiling.get("wz_at_most")
    assert isinstance(at_most, dict)
    where = LEDGER.relative_to(ROOT)
    findings: list[str] = []
    lower: list[str] = []
    red = over_ceilings(at_most, wz)
    for key, reading in wz.items():
        bound = at_most.get(key)
        if type(bound) is not int:
            findings.append(f"{case_id}: job {key}: wz reads {reading} B and its ceiling in "
                            f"{where} is unfilled; commit the ceilings this run prints")
        elif reading > bound:
            findings.append(f"{case_id}: job {key}: wz reads {reading} B, {reading - bound} "
                            f"over its ceiling {bound} (set {ceiling.get('date')}): the job's work "
                            f"was written again larger, or grew; take the bytes back in the job, "
                            f"or name the job they moved from (`Size-Move`), as a ceiling only "
                            f"moves down")
        elif reading < bound:
            lower.append(f"{key} {bound} -> {reading}")
    tighter = lowered(at_most, wz)
    changed = tighter != {key: at_most.get(key) for key in wz}
    row: dict = {"date": date if changed else ceiling.get("date"), "wz_at_most": tighter}
    for kept in ("targets", "rebases"):
        if kept in ceiling:
            row[kept] = ceiling[kept]
    notes: list[str] = []
    if lower and red:
        notes.append(f"{case_id}: jobs under their ceilings ({', '.join(lower)}) keep them: "
                     f"{len(red)} job(s) read over theirs, and a reading with a job over its "
                     f"ceiling lowers none (`lowered`)")
    elif lower:
        notes.append(f"{case_id}: jobs under their ceilings ({', '.join(lower)}); commit the lower "
                     f"ceilings this run prints")
    return findings, notes, row


def job_lines(keys: list[str], wz: Mapping[str, int], pico: Mapping[str, int],
              ceiling: Mapping[str, object] | None) -> list[str]:
    """A case's jobs on both sides, each family under its job, with its ceiling and target; a
    job whose ceiling has reached its target is `met`, the end of its steps."""
    at_most = ceiling.get("wz_at_most", {}) if isinstance(ceiling, Mapping) else {}
    targets = ceiling.get("targets", {}) if isinstance(ceiling, Mapping) else {}
    assert isinstance(at_most, dict) and isinstance(targets, dict)
    lines = [f"  size-ledger:   {'job':<24} {'wz':>9} {'zenoh-pico':>11} {'ratio':>8} "
             f"{'ceiling':>9} {'target':>9}"]
    for key in keys:
        shown = f"  {key.split('/', 1)[1]}" if "/" in key else key
        ratio = f"{wz[key] / pico[key]:.4f}" if pico[key] else "-"
        bound = at_most.get(key)
        target = targets.get(key)
        met = " met" if type(bound) is int and type(target) is int and bound <= target else ""
        lines.append(f"  size-ledger:   {shown:<24} {wz[key]:>9} {pico[key]:>11} {ratio:>8} "
                     f"{'-' if bound is None else bound:>9} {'-' if target is None else target:>9}"
                     f"{met}")
    return lines


# ── the ratchet at every landing ──────────────────────────────────────────────────────────────

# The trailers of a commit that account for a ceiling moved up (COMMIT_FORMAT.md 3a): bytes moved
# from one job or family to another of one case, a move of the case's profile, and the one rebase
# of a case's ceilings to a reading.
SIZE_MOVE = re.compile(r"Size-Move: (?P<case>[a-z0-9-]+) (?P<src>[a-z0-9-]+(?:/[a-z0-9-]+)?) -> "
                       r"(?P<dst>[a-z0-9-]+(?:/[a-z0-9-]+)?) (?P<bytes>[1-9][0-9]*)")
SIZE_PROFILE = re.compile(r"Size-Profile: (?P<case>[a-z0-9-]+)")
SIZE_REBASE = re.compile(r"Size-Rebase: (?P<case>[a-z0-9-]+)")
# The keys of a case's rebase record, the key a rebase after the first adds (the owner's decision
# that allows it) and its form, and the line `--landing` prints its reading on.
REBASE_KEYS = frozenset(("date", "tip", "why"))
REBASE_APPROVED = "approved_by"
APPROVED_BY = re.compile(r"owner \d{4}-\d{2}-\d{2}")
LANDING_LINE = "size-ledger-landing: "
# Where the registered profiles are, and the line of one that names the preset it starts from.
PROFILES_DIR = "configs/profiles"
PROFILE_BASE = re.compile(r"#\s*base:\s*(?P<base>[A-Za-z0-9_.-]+)\s*$", re.M)


@dataclass(frozen=True)
class SizeTrailers:
    """What the size trailers of a change's commits say: each move (case, from, to, bytes), the
    cases whose profile it moves, and the cases whose ceilings it rebases."""
    moves: tuple[tuple[str, str, str, int], ...] = ()
    profiles: frozenset[str] = frozenset()
    rebases: frozenset[str] = frozenset()


def size_trailers(messages: Iterable[str]) -> SizeTrailers:
    """The size trailers of commit messages, read from each one's last paragraph alone, as the
    commit-msg hook reads a trailer paragraph."""
    moves: list[tuple[str, str, str, int]] = []
    profiles: set[str] = set()
    rebases: set[str] = set()
    for message in messages:
        paragraphs = [p for p in message.strip().split("\n\n") if p.strip()]
        if len(paragraphs) < 2:
            continue
        for line in paragraphs[-1].splitlines():
            line = line.strip()
            if (m := SIZE_MOVE.fullmatch(line)) is not None:
                moves.append((m["case"], m["src"], m["dst"], int(m["bytes"])))
            elif (m := SIZE_PROFILE.fullmatch(line)) is not None:
                profiles.add(m["case"])
            elif (m := SIZE_REBASE.fullmatch(line)) is not None:
                rebases.add(m["case"])
    return SizeTrailers(tuple(moves), frozenset(profiles), frozenset(rebases))


def _worktree_text(path: str) -> str | None:
    try:
        return (ROOT / path).read_text(encoding="utf-8")
    except OSError:
        return None


def profile_paths(case_id: str,
                  read: Callable[[str], str | None] = _worktree_text) -> list[str]:
    """The tracked files a case's features are read from, a change of which is a move of its
    profile: its registered profile and the preset that profile starts from (its `base` line,
    the profile's text read by `read`), or the cost gate's table, where a case with no profile
    states its features."""
    case = next((c for c in cost.CASES if c.id == case_id), None)
    if case is None or case.features_from is None:
        return ["scripts/lib/capability_cost_gate.py"]
    profile = f"{PROFILES_DIR}/{case.features_from}.conf"
    out = [profile]
    text = read(profile)
    found = PROFILE_BASE.search(text) if text is not None else None
    if found is not None:
        out.append(f"configs/{found['base']}_defconfig")
    return out


def _ceilings_of(of: object) -> dict:
    jobs = of.get("jobs") if isinstance(of, dict) else None
    found = jobs.get("ceilings") if isinstance(jobs, dict) else None
    return found if isinstance(found, dict) else {}


def _family_and_job(key: str) -> set[str]:
    """The keys a byte of `key` is counted in: a family's are the family and its job."""
    return {key, key.split("/", 1)[0]}


def rebases_of(ceiling: object) -> list:
    """The rebase records of a case's ceilings, oldest first: its `rebases`, or the one `rebase`
    of a ledger written before the list; none for ceilings of neither, or of no list."""
    if not isinstance(ceiling, dict):
        return []
    if "rebases" in ceiling:
        found = ceiling["rebases"]
        return list(found) if isinstance(found, list) else []
    return [ceiling["rebase"]] if "rebase" in ceiling else []


def approved(record: object) -> bool:
    """Whether a rebase record names the owner's decision that allows it, by its day."""
    return (isinstance(record, dict) and isinstance(record.get(REBASE_APPROVED), str)
            and APPROVED_BY.fullmatch(record[REBASE_APPROVED]) is not None)


def rebase_findings(where: object, case_id: str, records: object) -> list[str]:
    """What keeps the rebase records of a case's ceilings from being a list, each stating its date,
    the tip it was read at (a commit id) and why, and each after the first the owner's decision
    that allowed it (`approved_by`)."""
    if not isinstance(records, list):
        return [f"{where}: the rebases of {case_id} are no list of records"]
    out: list[str] = []
    for n, record in enumerate(records):
        needed = REBASE_KEYS if n == 0 else REBASE_KEYS | {REBASE_APPROVED}
        if (not isinstance(record, dict) or not needed <= set(record)
                or not set(record) <= REBASE_KEYS | {REBASE_APPROVED}
                or not all(isinstance(record[k], str) and record[k].strip() for k in REBASE_KEYS)
                or not COMMIT_ID.fullmatch(record["tip"])
                or (REBASE_APPROVED in record and not approved(record))):
            owner = ("" if n == 0 else f", and the owner's decision that allowed it "
                                       f"({REBASE_APPROVED}: owner YYYY-MM-DD)")
            out.append(f"{where}: rebase {n + 1} of {case_id} states its date, the tip it was read "
                       f"at (a commit id) and why{owner}")
    return out


def raised_ceilings(before: object, table: object, trailers: SizeTrailers = SizeTrailers(),
                    profiled: Iterable[str] = ()) -> list[str]:
    """Each job ceiling of `before` (the ledger a change starts from) that `table` raises, leaves
    unfilled or drops, beyond what the change's size trailers account for: a ceiling only moves
    down, but by a move between two keys of one case that nets to 0 or less (`Size-Move`), a move
    of the case's profile (`Size-Profile`, valid for the cases of `profiled`, whose profile the
    change moves) and the case's one rebase (`Size-Rebase`, with the rebase record it adds)."""
    where = LEDGER.relative_to(ROOT)
    then_all, now_all = _ceilings_of(before), _ceilings_of(table)
    profiled = set(profiled)
    out: list[str] = []
    named = {move[0] for move in trailers.moves} | trailers.profiles | trailers.rebases
    out += [f"{case_id}: a size trailer names it, and {where} at the change's base holds no "
            f"ceilings of it" for case_id in sorted(named - set(then_all))]
    for case_id, then in sorted(then_all.items()):
        was = then.get("wz_at_most") if isinstance(then, dict) else None
        was = was if isinstance(was, dict) else {}
        ceiling_now = now_all.get(case_id)
        held = ceiling_now.get("wz_at_most") if isinstance(ceiling_now, dict) else None
        held = held if isinstance(held, dict) else {}
        records, added = rebases_of(then), rebases_of(ceiling_now)
        if added[:len(records)] != records:
            out.append(f"{case_id}: its rebase records in {where} change one the change's base "
                       f"holds; a record once written is never changed")
        added = added[len(records):]
        free = False
        if case_id in trailers.rebases:
            if len(added) != 1:
                out.append(f"{case_id}: `Size-Rebase` names it, and its ceilings in {where} add "
                           f"{len(added)} rebase records, not one (its date, tip and why)")
            elif records and not approved(added[0]):
                out.append(f"{case_id}: `Size-Rebase` names it, and its ceilings were rebased "
                           f"already ({records[-1]}); a later rebase names the owner's decision "
                           f"that allows it (`{REBASE_APPROVED}: owner YYYY-MM-DD`)")
            else:
                free = True
        elif added:
            out.append(f"{case_id}: its ceilings in {where} add a rebase record, and no "
                       f"`Size-Rebase` names it")
        if case_id in trailers.profiles:
            if case_id not in profiled:
                out.append(f"{case_id}: `Size-Profile` names it, and the change moves none of "
                           f"{', '.join(profile_paths(case_id))}")
            else:
                free = True
        flow: dict[str, int] = {}
        for _, src, dst, size in (m for m in trailers.moves if m[0] == case_id):
            unknown = [key for key in (src, dst) if key not in was]
            if unknown or src == dst:
                out.append(f"{case_id}: `Size-Move` {src} -> {dst} names "
                           f"{'no move' if not unknown else ', '.join(unknown)}; a move is "
                           f"between two keys of the case's ceilings")
                continue
            for key in _family_and_job(src) - _family_and_job(dst):
                flow[key] = flow.get(key, 0) - size
            for key in _family_and_job(dst) - _family_and_job(src):
                flow[key] = flow.get(key, 0) + size
        for key, bound in sorted(was.items()):
            if type(bound) is not int:
                continue
            new = held.get(key)
            if type(new) is not int:
                out.append(f"{case_id}: job {key}: its ceiling of {bound} B is gone or unfilled in "
                           f"{where}; a ceiling only moves down")
                continue
            if free:
                continue
            allowed = flow.get(key, 0)
            if new - bound > allowed:
                if key not in flow:
                    out.append(f"{case_id}: job {key}: its ceiling moved up from {bound} to {new} B "
                               f"in {where}; a ceiling only moves down")
                elif allowed >= 0:
                    out.append(f"{case_id}: job {key}: its ceiling moved up by {new - bound} B, "
                               f"more than the {allowed} B the `Size-Move` trailers move into it")
                else:
                    out.append(f"{case_id}: job {key}: the `Size-Move` trailers move {-allowed} B "
                               f"out of it, and its ceiling moved {new - bound:+d} B; a move lowers "
                               f"the key it moves from by at least its bytes")
    return out


def range_facts(base: str, head: str = "HEAD") -> tuple[list[str], list[str]]:
    """The commit messages of `base..head` and the paths it changes; ValueError when git cannot
    read them."""
    def git(*args: str) -> str:
        done = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)
        if done.returncode != 0:
            raise ValueError(f"git {' '.join(args)}: {done.stderr.strip()}")
        return done.stdout
    messages = [m for m in git("log", "--format=%B%x00", f"{base}..{head}").split("\0") if m.strip()]
    changed = [p for p in git("diff", "--name-only", "-z", base, head).split("\0") if p]
    return messages, changed


def range_findings(before: object, table: object, base: str, head: str = "HEAD") -> list[str]:
    """`raised_ceilings` of the change `base..head`, its trailers and the profiles it moves read
    from git."""
    try:
        messages, changed = range_facts(base, head)
    except ValueError as e:
        return [f"the change {base}..{head} could not be read: {e}"]
    def at_head(path: str) -> str | None:
        done = subprocess.run(["git", "-C", str(ROOT), "show", f"{head}:{path}"],
                              capture_output=True, text=True)
        return done.stdout if done.returncode == 0 else None

    moved = set(changed)
    profiled = [case_id for case_id in _ceilings_of(table)
                if moved & set(profile_paths(case_id, at_head))]
    return (raised_ceilings(before, table, size_trailers(messages), profiled)
            + moved_rows(before, table))


def _is_bound(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _moves(transition: object) -> object:
    """A transition without its `about`: what it moves and the record of the move. A change that
    rewords only the prose of a transition the base already holds moves no boundary, so it is not
    judged as one."""
    if not isinstance(transition, dict):
        return transition
    return {key: value for key, value in transition.items() if key != "about"}


def moved_rows(before: object, table: object) -> list[str]:
    """Each area ratchet of `before` (the ledger a change starts from) that `table` raises beyond a
    boundary that moves (module doc, "A boundary that moves"): a ratchet only moves down, but with
    its boundary, from the reading it held at the change's base by the bytes one build read moving
    (`rebased_findings` holds the arithmetic); and of each owner rule the transition moves, the
    area it says the rule held is the one the base's rules placed it in."""
    where = LEDGER.relative_to(ROOT)
    out: list[str] = []
    transition = table.get("transition") if isinstance(table, dict) else None
    transition = transition if isinstance(transition, dict) else {}
    then = before.get("transition") if isinstance(before, dict) else None
    if transition and _moves(transition) != _moves(then) and isinstance(before, dict):
        for side in SIDES:
            held = transition.get(side)
            if not isinstance(held, dict):
                continue
            try:
                base_rules = side_rules(before, side)
            except (KeyError, TypeError, AttributeError, re.error):
                out.append(f"transition: the {side} rules at the change's base could not be read")
                continue
            for key, was in held.items():
                if was is None:
                    continue
                prefix = owner_rule(base_rules, key)
                placed = base_rules.owners.get(prefix) if prefix is not None else None
                if placed != was:
                    out.append(f"transition: {side} says {key!r} held {was!r} before, and the "
                               f"rules at the change's base place it in {placed!r}")
    rebased = transition.get("rebased")
    rebased = rebased if isinstance(rebased, dict) else {}
    now_cases = ledger_cases(table)
    for case_id, then_rows in sorted(ledger_cases(before).items()):
        now_rows = now_cases.get(case_id)
        if not isinstance(then_rows, dict) or not isinstance(now_rows, dict):
            continue
        record = rebased.get(case_id)
        areas = record.get("areas") if isinstance(record, dict) else None
        areas = areas if isinstance(areas, dict) else {}
        for aid, then_row in sorted(then_rows.items()):
            now_row = now_rows.get(aid)
            if not isinstance(then_row, dict) or not isinstance(now_row, dict):
                continue
            bound, was_bound = now_row.get("ratio_at_most"), then_row.get("ratio_at_most")
            if not _is_bound(bound) or not _is_bound(was_bound) or bound <= was_bound:
                continue
            reading = then_row.get("reading")
            held = ([reading.get("wz_text"), reading.get("pico_text")]
                    if isinstance(reading, dict) else None)
            entry = areas.get(aid)
            if not isinstance(entry, dict) or entry.get("was") != held:
                out.append(f"{case_id}: {aid}: its ratchet moved up from {was_bound} to {bound} in "
                           f"{where}, and no record of the transition moves it from the reading "
                           f"it held at the change's base ({held}); a ratchet only moves down, or "
                           f"with its boundary")
    return out


def ceilings_span(text: str) -> tuple[int, int, str]:
    """Where the value of the ledger's `jobs.ceilings` lies in its text, and the indent of its
    key's line; ValueError when the text holds no one such key."""
    found = list(re.finditer(r'^(?P<indent>[ ]*)"ceilings": ', text, re.M))
    if len(found) != 1:
        raise ValueError(f"the ledger's text names \"ceilings\" {len(found)} times, not once")
    start = found[0].end()
    _, length = json.JSONDecoder().raw_decode(text[start:])
    return start, start + length, found[0]["indent"]


def ceilings_text(ceilings: Mapping[str, Mapping[str, object]], indent: str) -> str:
    """The ledger's `jobs.ceilings` written as the ledger writes it: a case an object, each of its
    fields on a line of its own and the field's value on that line."""
    if not ceilings:
        return "{}"
    inner = indent + "  "
    cases = []
    for case_id, ceiling in ceilings.items():
        fields = ",\n".join(f"{inner}  {json.dumps(key)}: {json.dumps(value)}"
                            for key, value in ceiling.items())
        cases.append(f"{inner}{json.dumps(case_id)}: {{\n{fields}\n{inner}}}")
    return "{\n" + ",\n".join(cases) + f"\n{indent}}}"


def with_ceilings(text: str, ceilings: Mapping[str, Mapping[str, object]]) -> str:
    """The ledger's text with its `jobs.ceilings` written again as `ceilings`, the rest as it is."""
    start, stop, indent = ceilings_span(text)
    return text[:start] + ceilings_text(ceilings, indent) + text[stop:]


def landing_readings(log: str) -> dict[str, dict]:
    """Each case's reading in a log of `--landing` (its last `LANDING_LINE`): its date, library
    digest and wz bytes by job."""
    out: dict[str, dict] = {}
    for line in log.splitlines():
        at = line.find(LANDING_LINE)
        if at < 0:
            continue
        try:
            reading = json.loads(line[at + len(LANDING_LINE):])
        except ValueError:
            continue
        jobs = reading.get("jobs") if isinstance(reading, dict) else None
        if (isinstance(jobs, dict) and isinstance(reading.get("case"), str)
                and isinstance(reading.get("date"), str)
                and all(type(v) is int and v >= 0 for v in jobs.values())):
            out[reading["case"]] = reading
    return out


def lowered_text(text: str, readings: Mapping[str, dict]) -> tuple[str, list[str]]:
    """The ledger's text with each case's ceilings lowered to its reading (`lowered`), and a line
    per key moved; the text unchanged when no reading is under a ceiling. A reading whose keys are
    not its case's ceilings' lowers nothing (ValueError): the reading is of another ledger."""
    table = json.loads(text)
    ceilings = json.loads(json.dumps(_ceilings_of(table)))
    said: list[str] = []
    for case_id, reading in sorted(readings.items()):
        ceiling = ceilings.get(case_id)
        if not isinstance(ceiling, dict) or not isinstance(ceiling.get("wz_at_most"), dict):
            continue
        at_most = ceiling["wz_at_most"]
        if set(reading["jobs"]) != set(at_most):
            raise ValueError(f"{case_id}: the reading's jobs are not the keys of its ceilings")
        tighter = lowered(at_most, reading["jobs"])
        moved = [f"{case_id}: job {key} {at_most[key]} -> {tighter[key]}"
                 for key in at_most if tighter[key] != at_most[key]]
        if moved:
            ceiling["wz_at_most"] = {key: tighter[key] for key in at_most}
            ceiling["date"] = reading["date"]
            said += moved
    return (with_ceilings(text, ceilings) if said else text), said


def lowers_only(before: str, after: str) -> bool:
    """Whether the ledger's text `after` differs from `before` only in ceilings each at most
    the one before, and the dates of the cases that moved: the sheriff's lowering."""
    try:
        then, now = json.loads(before), json.loads(after)
        ceilings_then, ceilings_now = _ceilings_of(then), _ceilings_of(now)
        if with_ceilings(after, ceilings_then) != before or set(ceilings_then) != set(ceilings_now):
            return False
    except ValueError:
        return False
    for case_id, ceiling in ceilings_then.items():
        moved = ceilings_now[case_id]
        if (not isinstance(ceiling, dict) or not isinstance(moved, dict)
                or set(ceiling) != set(moved)
                or any(moved[k] != ceiling[k] for k in ceiling if k not in ("date", "wz_at_most"))):
            return False
        was, held = ceiling.get("wz_at_most"), moved.get("wz_at_most")
        if not isinstance(was, dict) or not isinstance(held, dict) or set(was) != set(held):
            return False
        for key, bound in was.items():
            new = held[key]
            if new != bound and (type(bound) is not int or type(new) is not int or new > bound):
                return False
    return True


def merged_ceilings(base: Mapping, ours: Mapping, theirs: Mapping) -> tuple[dict, list[str]]:
    """The three-way merge of the ledger's `jobs.ceilings`, key by key: a value one side changed
    is that side's; a ceiling both sides lowered is the lower, and its case's date the later; any
    other value both sides changed differently is a conflict, named."""
    def pick(path: str, o: object, a: object, b: object) -> tuple[object, list[str]]:
        if a == b:
            return a, []
        if a == o:
            return b, []
        if b == o:
            return a, []
        if isinstance(o, dict) and isinstance(a, dict) and isinstance(b, dict):
            out: dict = {}
            said: list[str] = []
            for key in [*a, *(k for k in b if k not in a)]:
                if key in a and key in b:
                    value, why = pick(f"{path}.{key}", o.get(key), a[key], b[key])
                    out[key] = value
                    said += why
                    continue
                kept = a if key in a else b
                if key not in o:
                    out[key] = kept[key]
                elif kept[key] != o[key]:
                    said.append(f"{path}.{key}: one side removed it and the other changed it")
            return out, said
        if path.split(".")[-2:-1] == ["wz_at_most"] and all(type(v) is int for v in (o, a, b)):
            assert isinstance(a, int) and isinstance(b, int) and isinstance(o, int)
            if a < o and b < o:
                return min(a, b), []
        if path.endswith(".date") and all(isinstance(v, str) for v in (a, b)):
            assert isinstance(a, str) and isinstance(b, str)
            return max(a, b), []
        return a, [f"{path}: both sides changed it differently ({o!r}: {a!r}, {b!r})"]

    merged, said = pick("ceilings", dict(base), dict(ours), dict(theirs))
    assert isinstance(merged, dict)
    return merged, said


def merge_files(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path, label: str,
                marker_size: int) -> int:
    """The ledger's merge driver (`[land.merge.size-ledger]`): everything but `jobs.ceilings`
    by git's text merge, the ceilings by `merged_ceilings`, the result written to `ours`; 0 when
    it merged, 1 when a conflict is left in `ours` for its reader."""
    texts = [path.read_text(encoding="utf-8") for path in (base, ours, theirs)]

    def text_merge(o: str, a: str, b: str) -> tuple[str, int]:
        with tempfile.TemporaryDirectory(prefix="wz-size-ledger-") as held:
            paths = []
            for name, text in (("ours", a), ("base", o), ("theirs", b)):
                path = pathlib.Path(held) / name
                path.write_text(text, encoding="utf-8")
                paths.append(str(path))
            done = subprocess.run(["git", "merge-file", "-p", f"--marker-size={marker_size}",
                                   "-L", label, "-L", "base", "-L", "theirs", *paths],
                                  capture_output=True, text=True)
        return done.stdout, done.returncode

    try:
        tables = [json.loads(text) for text in texts]
        o_ceil, a_ceil, b_ceil = (_ceilings_of(table) for table in tables)
        neutral = [with_ceilings(text, o_ceil) for text in texts]
    except ValueError as e:
        merged, _ = text_merge(*texts)
        ours.write_text(merged, encoding="utf-8")
        print(f"size-ledger merge: {label}: a side does not read as the ledger ({e}); git's text "
              f"merge is left for its reader", file=sys.stderr)
        return 1
    merged, rc = text_merge(*neutral)
    ceilings, said = merged_ceilings(o_ceil, a_ceil, b_ceil)
    if rc != 0 or said:
        conflict, _ = text_merge(*texts)
        ours.write_text(conflict, encoding="utf-8")
        for why in said or ["a region outside the ceilings both sides changed"]:
            print(f"size-ledger merge: {label}: {why}", file=sys.stderr)
        return 1
    try:
        result = with_ceilings(merged, ceilings)
        json.loads(result)
    except ValueError as e:
        ours.write_text(text_merge(*texts)[0], encoding="utf-8")
        print(f"size-ledger merge: {label}: the merged text does not read ({e})", file=sys.stderr)
        return 1
    ours.write_text(result, encoding="utf-8")
    return 0


def base_ledger(ref: str) -> tuple[object, str]:
    """The ledger as `ref` holds it, or None and why git could not read it there."""
    done = subprocess.run(["git", "-C", str(ROOT), "show",
                           f"{ref}:{LEDGER.relative_to(ROOT).as_posix()}"],
                          capture_output=True, text=True)
    if done.returncode != 0:
        said = done.stderr.strip().splitlines()
        return None, said[-1] if said else f"git show exited {done.returncode}"
    try:
        return json.loads(done.stdout), ""
    except ValueError as e:
        return None, f"it does not read: {e}"


def places_in_findings(where: str, side: str, n: int, row: dict, cases: set[str]) -> list[str]:
    """What keeps the job row `row` (the `n`th of `side`) from naming the cases it places bytes
    in when, and only when, its `name` narrows it (module doc, "The jobs")."""
    if "name" not in row:
        return ([f"{where}: {side} row {n} states places_in and no name: a row of an owner alone "
                 f"places every byte of it"] if "places_in" in row else [])
    held = row.get("places_in")
    if (not isinstance(held, list) or not held
            or not all(isinstance(case, str) and case in cases for case in held)
            or len(set(held)) != len(held)):
        return [f"{where}: {side} row {n} is narrowed by name, so it states the cases it places "
                f"bytes in (places_in), a list of distinct cases of the ledger"]
    return []


def jobs_findings(table: dict, case_ids: Iterable[str]) -> list[str]:
    """What keeps the ledger's `jobs` from classifying every byte into one declared job and
    family and holding the cases it names to a ceiling for each."""
    cases = set(case_ids)
    where = f"{LEDGER.relative_to(ROOT)}: jobs"
    jobs = table.get("jobs")
    if not isinstance(jobs, dict):
        return [f"{where} is no object: each case's jobs are held there"]
    out = [f"{where} has the unknown key {key!r}" for key in sorted(set(jobs) - JOBS_KEYS)]
    missing = sorted(JOBS_KEYS - {"about", "families", "sites"} - set(jobs))
    if missing:
        return out + [f"{where} states no {', '.join(missing)}"]
    ids: list[str] = []
    for n, entry in enumerate(jobs["ids"] if isinstance(jobs["ids"], list) else [None]):
        if (not isinstance(entry, dict) or set(entry) != {"id", "title"}
                or not isinstance(entry["id"], str) or not AREA_ID.fullmatch(entry["id"])
                or entry["id"] == JOB_OTHER or entry["id"] in ids
                or not isinstance(entry["title"], str) or not entry["title"].strip()):
            out.append(f"{where}: ids entry {n} is no distinct id of the form {AREA_ID.pattern} "
                       f"(not {JOB_OTHER!r}) with a title")
            continue
        ids.append(entry["id"])
    families_spec = jobs.get("families", {})
    families: dict[str, list[str]] = {}
    if not isinstance(families_spec, dict):
        out.append(f"{where}: families is no object of each job's families")
        families_spec = {}
    for job, listed in families_spec.items():
        if job not in ids or not isinstance(listed, list):
            out.append(f"{where}: families of {job!r}, which is no declared job, or no list")
            continue
        seen: list[str] = []
        for entry in listed:
            if (not isinstance(entry, dict) or set(entry) != {"id", "title"}
                    or not isinstance(entry["id"], str) or not AREA_ID.fullmatch(entry["id"])
                    or entry["id"] == JOB_OTHER or entry["id"] in seen):
                out.append(f"{where}: a family of {job!r} is no distinct id with a title")
                continue
            seen.append(entry["id"])
        families[job] = seen
    sites = jobs.get("sites", {})
    if (not isinstance(sites, dict) or not set(sites) <= set(SIDES)
            or not all(isinstance(pattern, str) for pattern in sites.values())):
        out.append(f"{where}: sites is no object of one regular expression per side")
    else:
        for side, pattern in sites.items():
            try:
                re.compile(pattern)
            except re.error as e:
                out.append(f"{where}: sites of {side} is no regular expression ({e})")
    if out:
        return out
    placed: dict[str, set[str]] = {"wz": set(), "pico": set()}
    for side in SIDES:
        rows = jobs[side]
        if not isinstance(rows, list) or not rows:
            out.append(f"{where}: {side} is no list of rows")
            continue
        for n, row in enumerate(rows):
            if (not isinstance(row, dict) or not {"job", "owner"} <= set(row)
                    or not set(row) <= JOB_ROW_KEYS):
                out.append(f"{where}: {side} row {n} must state its job and owner, and may state "
                           f"its family, and its name with the cases it places bytes in")
                continue
            if row["job"] not in ids:
                out.append(f"{where}: {side} row {n} names {row['job']!r}, which is no "
                           f"declared job")
                continue
            family = row.get("family")
            if family is not None and family not in families.get(row["job"], []):
                out.append(f"{where}: {side} row {n} names the family {family!r}, which is no "
                           f"declared family of {row['job']!r}")
                continue
            for key in ("owner", "name"):
                if key in row:
                    try:
                        re.compile(row[key])
                    except (re.error, TypeError) as e:
                        out.append(f"{where}: {side} row {n}'s {key} is no regular expression "
                                   f"({e})")
            out += places_in_findings(where, side, n, row, cases)
            placed[side].add(row["job"] if family is None else f"{row['job']}/{family}")
    out += [f"{where}: no wz row places the job {job!r}" for job in ids
            if not any(key == job or key.startswith(f"{job}/") for key in placed["wz"])]
    out += [f"{where}: no wz row places the family {job}/{family}" for job, listed in
            families.items() for family in listed if f"{job}/{family}" not in placed["wz"]]
    if out:
        return out
    keys = set(job_keys(table))
    known = set(cases)
    ceilings = jobs["ceilings"]
    if not isinstance(ceilings, dict):
        return out + [f"{where}: ceilings is no object of each case's ceilings"]
    for case_id, ceiling in ceilings.items():
        if case_id not in known:
            out.append(f"{where}: ceilings of {case_id!r}, which is no case of the ledger")
            continue
        if (not isinstance(ceiling, dict) or not {"date", "wz_at_most"} <= set(ceiling)
                or not set(ceiling) <= CEILING_KEYS or not isinstance(ceiling["date"], str)):
            out.append(f"{where}: the ceilings of {case_id} state their date and wz_at_most, and "
                       f"may state targets")
            continue
        at_most = ceiling["wz_at_most"]
        if not isinstance(at_most, dict) or set(at_most) != keys:
            out.append(f"{where}: the ceilings of {case_id} state exactly every job, every family "
                       f"and {JOB_OTHER!r}")
        elif not all(bound is None or (type(bound) is int and bound >= 0)
                     for bound in at_most.values()):
            out.append(f"{where}: a ceiling of {case_id} is no byte count and not null")
        targets = ceiling.get("targets", {})
        if (not isinstance(targets, dict) or not set(targets) <= keys
                or not all(type(t) is int and t >= 0 for t in targets.values())):
            out.append(f"{where}: the targets of {case_id} are no byte counts of its jobs")
        out += rebase_findings(where, case_id, ceiling.get("rebases", []))
    return out


# ── what holds an area's bytes: --explain ──────────────────────────────────────────────────────

# The disambiguator `c++filt` prints after a crate name, and the hash a legacy name ends with.
_CRATE_HASH = re.compile(r"(?<=[A-Za-z0-9_])\[[0-9a-f]{1,16}\]")
_LEGACY_HASH = re.compile(r"::h[0-9a-f]{16}$")


def clean_demangled(text: str) -> str:
    """A demangled name without the hashes that differ between builds of the same code."""
    return _LEGACY_HASH.sub("", _CRATE_HASH.sub("", text))


def demangle_names(names: Iterable[str],
                   tool: str = DEMANGLER) -> tuple[dict[str, str], list[str]]:
    """Each name -> its demangled text (`clean_demangled`), and a note when the tool could not be
    read, in which case every name stands for itself."""
    unique = sorted(set(names))
    if not unique:
        return {}, []
    try:
        lines = subprocess.run([tool], input="\n".join(unique) + "\n", capture_output=True,
                               text=True, check=True).stdout.splitlines()
    except (OSError, subprocess.CalledProcessError) as e:
        return {n: n for n in unique}, [f"{tool} could not demangle ({e}), so names are shown "
                                        f"mangled"]
    if len(lines) != len(unique):
        return {n: n for n in unique}, [f"{tool} gave {len(lines)} lines for {len(unique)} names, "
                                        f"so names are shown mangled"]
    return {name: clean_demangled(text) for name, text in zip(unique, lines)}, []


def generic_key(name: str) -> str:
    """A demangled name with every generic argument list removed (`drop_glue::<T>` and `Rc<T>`
    become `drop_glue` and `Rc`), so the copies of one generic function share it. The brackets of
    a qualified path (`<T as Trait>::f`, `<T>::f`) open after no name and are kept; an `->` inside
    a removed list closes nothing."""
    out: list[str] = []
    depth = 0
    i = 0
    while i < len(name):
        c = name[i]
        if depth:
            if name.startswith("->", i):
                i += 2
                continue
            if c == "<":
                depth += 1
            elif c == ">":
                depth -= 1
            i += 1
            continue
        prev = out[-1] if out else ""
        if c == "<" and prev and (prev.isalnum() or prev in "_:"):
            while out and out[-1] == ":":
                out.pop()
            depth = 1
        else:
            out.append(c)
        i += 1
    return "".join(out)


def _ranked(groups: Mapping[str, Mapping[int, int]], key: str) -> list[dict]:
    """Each group's bytes, its bodies and its largest body's bytes in it, largest first; `groups`
    maps a key to the bytes each body (by address) has in it."""
    rows = [{key: k, "bytes": sum(sizes.values()), "bodies": len(sizes),
             "largest": max(sizes.values())} for k, sizes in groups.items()]
    return sorted(rows, key=lambda row: (-row["bytes"], row[key]))


def owner_symbols(sizes: Mapping[int, int], names: Mapping[int, str],
                  limit: int = EXPLAIN_OWNER_SYMBOLS) -> dict:
    """Which bodies hold an owner's bytes, since a body holds the inlined code of owners besides
    its own: `sizes` maps a body (by address) to the owner's bytes in it, `names` a body to the
    name it is shown by. Gives the name of the body `largest` counts (`largest_symbol`), the `limit` bodies
    that hold the most of the owner's bytes with those bytes, largest first, and the bytes and
    bodies of the rest, so the list and the rest add up to the owner's bytes."""
    rows = sorted(({"symbol": names[address], "bytes": size} for address, size in sizes.items()),
                  key=lambda row: (-row["bytes"], row["symbol"]))
    rest = rows[limit:]
    return {"largest_symbol": rows[0]["symbol"] if rows else None, "symbols": rows[:limit],
            "symbols_rest": sum(row["bytes"] for row in rest), "symbols_rest_bodies": len(rest)}


def explain_area(side: str, pieces: Iterable[Piece], demangled: Mapping[str, str],
                 by_symbol: int | None) -> dict:
    """What holds one side's bytes of one area: its owners (a wz module, a zenoh-pico file), its
    bodies by their bytes here, and on the wz side its source files and its generic functions with
    more than one copy; each list whole, largest first. `by_symbol` is what the symbol reading
    gives the area, `inlined` the bytes of language runtime code inlined into the area's
    functions that are counted in it by the file of the call (`to_frames`), in `inlined_bodies`
    bodies, `framed` the bytes of no source line counted in it by the file of the frame that
    holds them (`frame_file`), in `framed_bodies` bodies, and `symbol_placed` the bytes of no
    source line and no frame counted in it by its body's symbols (`symbol_piece`), in
    `symbol_placed_bodies` bodies, and `runtime` the inlined bytes by the language runtime module
    they are of (`runtime_label`). Each owner's row also names the bodies that hold its bytes
    (`owner_symbols`)."""
    owners: dict[str, dict[int, int]] = {}
    files: dict[str, dict[int, int]] = {}
    generics: dict[str, dict[int, int]] = {}
    held: dict[int, tuple[Body, dict[str, int]]] = {}
    total = 0
    inlined: dict[int, int] = {}
    runtime: dict[str, dict[int, int]] = {}
    framed: dict[int, int] = {}
    placed: dict[int, int] = {}
    for piece in pieces:
        total += piece.size
        body = piece.body
        if piece.inlined:
            inlined[body.address] = inlined.get(body.address, 0) + piece.size
            sizes = runtime.setdefault(runtime_label(piece.inlined), {})
            sizes[body.address] = sizes.get(body.address, 0) + piece.size
        if piece.framed:
            framed[body.address] = framed.get(body.address, 0) + piece.size
        if piece.symbol_placed:
            placed[body.address] = placed.get(body.address, 0) + piece.size
        label = piece_label(piece)
        name = demangled.get(body.lead.name, body.lead.name)
        for groups, key in ((owners, label), (files, piece.source or NO_LINE),
                            (generics, generic_key(name))):
            sizes = groups.setdefault(key, {})
            sizes[body.address] = sizes.get(body.address, 0) + piece.size
        by_owner = held.setdefault(body.address, (body, {}))[1]
        by_owner[label] = by_owner.get(label, 0) + piece.size
    symbols = [{"bytes": sum(by_owner.values()), "aliases": len(body.names) - 1,
                "owner": " + ".join(sorted(by_owner, key=lambda k: (-by_owner[k], k))),
                "name": demangled.get(body.lead.name, body.lead.name)}
               for body, by_owner in held.values()]
    symbols.sort(key=lambda row: (-row["bytes"], row["name"]))
    names = {address: demangled.get(body.lead.name, body.lead.name)
             for address, (body, _) in held.items()}
    ranked_owners = _ranked(owners, "owner")
    for row in ranked_owners:
        row.update(owner_symbols(owners[row["owner"]], names))
    out = {"bytes": total, "by_symbol": by_symbol, "bodies": len(symbols),
           "inlined": sum(inlined.values()), "inlined_bodies": len(inlined),
           "framed": sum(framed.values()), "framed_bodies": len(framed),
           "symbol_placed": sum(placed.values()), "symbol_placed_bodies": len(placed),
           "runtime": _ranked(runtime, "owner"), "owners": ranked_owners, "symbols": symbols}
    if side == "wz":
        out["files"] = _ranked(files, "file")
        out["generics"] = [row for row in _ranked(generics, "function") if row["bodies"] > 1]
    return out


def runtime_label(path: str) -> str:
    """The language runtime module a file inlined into a library is of: the standard library's
    owner read from its path (`std_owner`, `core::option`), else the file itself (a C toolchain
    header, a file below `library/` outside a crate's `src`)."""
    return std_owner(path) or path


def piece_area(piece: Piece) -> str:
    """The area --explain lists a piece under: its own, or the unclassified or the unattributed."""
    if unattributed(piece):
        return UNATTRIBUTED_AREA
    return piece.area if piece.area is not None else UNCLASSIFIED_AREA


def origin_bytes(pieces: Iterable[Piece], origins: Mapping[str, str]) -> dict[str, int]:
    """The bytes of wz `pieces` by who wrote their source, every origin of `ORIGINS` listed: a
    piece's file's origin (`origins`, which names every source file of the library), and NO_LINE
    for a piece of no source file (bytes its body's symbols placed, or none did)."""
    out = {origin: 0 for origin in ORIGINS}
    for piece in pieces:
        origin = NO_LINE if piece.source is None else origins[piece.source]
        out[origin] += piece.size
    return out


def symbol_bytes(tallied: Tally, area: str) -> int | None:
    """What the symbol reading gives an area (none for the unattributed, which it has not)."""
    if area == UNCLASSIFIED_AREA:
        return tallied.unclassified_bytes
    if area == UNATTRIBUTED_AREA:
        return None
    return tallied.by_area.get(area)


def fact_layers(path: pathlib.Path = FACT_OWNERS) -> dict[str, str]:
    """The layer of each crate the fact register places above L3, by the name its symbols carry
    (`wz_capi_coop`); empty when the register cannot be read, which fact_owner_gate refuses on its
    own, so the reading has no layer and counts every byte as the rest."""
    try:
        rows = json.loads(path.read_text(encoding="utf-8"))["layers"]
        return {row["crate"].replace("-", "_"): row["layer"] for row in rows}
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return {}


def layer_bytes(pieces: Iterable[Piece], layers: Mapping[str, str]) -> dict[str, int]:
    """The wz bytes of `pieces` by the layer `layers` gives the crate of their owner, each layer
    it names listed in its order, and REST_OF_LAYERS for every other byte."""
    out = {layer: 0 for layer in dict.fromkeys(layers.values())}
    out[REST_OF_LAYERS] = 0
    for piece in pieces:
        krate = "" if piece.owner is None else piece.owner.split("::")[0]
        out[layers.get(krate, REST_OF_LAYERS)] += piece.size
    return out


def explain_report(case_id: str, pin: str, toolchain: str, date: str, areas: list[str],
                   pieces: Mapping[str, list[Piece]], demangled: Mapping[str, str],
                   by_symbol: Mapping[str, Tally],
                   sources: Mapping[str, Mapping[str, tuple[str | None, str | None]]],
                   origins: Mapping[str, str], layers: Mapping[str, str] | None = None,
                   measured: Mapping[str, object] | None = None) -> dict:
    """Each area's explanation on both sides, then the unclassified and the unattributed bytes'
    when there are any, and every source file of each side with its owner, how the owner was read
    and its bytes. The wz side of each area, and the whole wz library (`origins` of the report),
    also say their bytes by who wrote their source (`origin_bytes` over `origins`, each wz source
    file's origin), and each wz source file's row says its origin; the areas are graded as
    before, so the split moves no row."""
    report: dict = {"schema": EXPLAIN_SCHEMA, "case": case_id, "pin": pin, "toolchain": toolchain,
                    "date": date, "measured": None if measured is None else dict(measured),
                    "areas": {}, "sources": {}}
    listed = list(areas) + [extra for extra in (UNCLASSIFIED_AREA, UNATTRIBUTED_AREA)
                            if any(piece_area(p) == extra for side in SIDES for p in pieces[side])]
    for area in listed:
        report["areas"][area] = {
            side: explain_area(side, [p for p in pieces[side] if piece_area(p) == area], demangled,
                               symbol_bytes(by_symbol[side], area))
            for side in SIDES}
        report["areas"][area]["wz"]["origins"] = origin_bytes(
            [p for p in pieces["wz"] if piece_area(p) == area], origins)
    report["origins"] = origin_bytes(pieces["wz"], origins)
    report["layers"] = layer_bytes(pieces["wz"], fact_layers() if layers is None else layers)
    for side in SIDES:
        held: dict[str, int] = {}
        for piece in pieces[side]:
            if piece.source is not None:
                held[piece.source] = held.get(piece.source, 0) + piece.size
        report["sources"][side] = sorted(
            ({"file": path, "owner": owner, "how": how, "bytes": held.get(path, 0),
              **({"origin": origins[path]} if side == "wz" else {})}
             for path, (owner, how) in sources[side].items()),
            key=lambda row: (-row["bytes"], row["file"]))
    return report


def previous_bytes(previous: object, area: str, side: str) -> int | None:
    """An area's bytes on one side in the report a run replaced, or None when it has none."""
    try:
        value = previous["areas"][area][side]["bytes"]
    except (KeyError, TypeError):
        return None
    return value if type(value) is int else None


def fit(text: str, width: int = EXPLAIN_NAME_WIDTH) -> str:
    return text if len(text) <= width else text[:width - 3] + "..."


def explain_table(title: str, rows: list[dict], shown: int, columns: tuple[str, ...],
                  text: Callable[[dict], str]) -> list[str]:
    if not rows:
        return [f"    {title}: none"]
    out = [f"    {title}, the largest {min(shown, len(rows))} of {len(rows)}:",
           "      " + " ".join(f"{c:>8}" for c in columns)]
    for row in rows[:shown]:
        out.append("      " + " ".join(f"{row[c]:>8}" for c in columns) + f"  {fit(text(row))}")
    return out


def explain_owner_bodies(title: str, rows: list[dict], owners: int,
                         shown: int = EXPLAIN_OWNER_SYMBOLS_SHOWN) -> list[str]:
    """Under each of the `owners` first rows of `rows` (`explain_area`'s owners), the `shown`
    bodies that hold the most of its bytes, then what its other bodies hold."""
    if not rows:
        return [f"    {title}: none"]
    out = [f"    {title}, the largest {shown} bodies of each of the largest "
           f"{min(owners, len(rows))} of {len(rows)}:"]
    for row in rows[:owners]:
        out.append(f"      {fit(row['owner'])}: {row['bytes']} B in {row['bodies']} bodies")
        listed = row["symbols"][:shown]
        out += [f"      {symbol['bytes']:>8}  {fit(symbol['symbol'])}" for symbol in listed]
        rest = row["bytes"] - sum(symbol["bytes"] for symbol in listed)
        if rest:
            out.append(f"      {rest:>8}  in {row['bodies'] - len(listed)} other bodies")
    return out


def previous_origins(previous: object, area: str | None) -> dict[str, int]:
    """An area's wz bytes by origin in the report a run replaced (the whole library's when `area`
    is None), each origin it gives as a number; empty when it gives none (a report of schema 5 or
    earlier, which had no split)."""
    try:
        found = previous["origins"] if area is None else previous["areas"][area]["wz"]["origins"]
    except (KeyError, TypeError):
        return {}
    if not isinstance(found, dict):
        return {}
    return {origin: value for origin, value in found.items() if type(value) is int}


def origin_text(now: Mapping[str, int], before: Mapping[str, int]) -> str:
    """Bytes by origin, each against `before`'s when it has that origin."""
    said = []
    for origin in ORIGINS:
        delta = ("" if origin not in before
                 else f" ({now[origin] - before[origin]:+d} since the previous)")
        said.append(f"{origin} {now[origin]} B{delta}")
    return ", ".join(said)


def explain_lines(report: dict, previous: object) -> list[str]:
    """The head of each list of `report`, each area's bytes against `previous`'s when it has
    them, and the wz bytes by who wrote their source, each area's and the whole library's."""
    lines: list[str] = []
    for area, sides in report["areas"].items():
        said = []
        for side, label in (("wz", "wz"), ("pico", "zenoh-pico")):
            now = sides[side]
            before = previous_bytes(previous, area, side)
            delta = "" if before is None else f" ({now['bytes'] - before:+d} since the previous)"
            by_symbol = now.get("by_symbol")
            symbol = ("" if by_symbol is None
                      else f", {by_symbol} B by symbol ({now['bytes'] - by_symbol:+d})")
            said.append(f"{label} {now['bytes']} B in {now['bodies']} bodies{symbol}{delta}")
        lines.append(f"  size-ledger explain: {area}: {', '.join(said)}")
        wz, pico = sides["wz"], sides["pico"]
        lines.append(f"    wz by who wrote its source: "
                     f"{origin_text(wz['origins'], previous_origins(previous, area))}")
        lines.append(f"    language runtime code inlined into functions and counted here by "
                     f"its caller's file: wz {wz.get('inlined', 0)} B in "
                     f"{wz.get('inlined_bodies', 0)} bodies, zenoh-pico {pico.get('inlined', 0)} "
                     f"B in {pico.get('inlined_bodies', 0)} bodies")
        lines.append(f"    code of no source line counted here by the file of its frame: wz "
                     f"{wz.get('framed', 0)} B in {wz.get('framed_bodies', 0)} bodies, "
                     f"zenoh-pico {pico.get('framed', 0)} B in {pico.get('framed_bodies', 0)} "
                     "bodies")
        lines.append(f"    code of no source line and no frame counted here by its body's symbol: "
                     f"wz {wz.get('symbol_placed', 0)} B in {wz.get('symbol_placed_bodies', 0)} "
                     f"bodies, zenoh-pico {pico.get('symbol_placed', 0)} B in "
                     f"{pico.get('symbol_placed_bodies', 0)} bodies")
        lines += explain_table("language runtime inlined into the area's wz functions, by its "
                               "module", wz.get("runtime", []), EXPLAIN_FILES,
                               ("bytes", "bodies"), lambda row: row["owner"])
        lines += explain_table("wz modules", wz["owners"], EXPLAIN_OWNERS,
                               ("bytes", "bodies"), lambda row: row["owner"])
        lines += explain_owner_bodies("wz modules by the bodies that hold their bytes",
                                      wz["owners"], EXPLAIN_OWNERS)
        lines += explain_table("wz source files", wz["files"], EXPLAIN_OWNERS,
                               ("bytes", "bodies"), lambda row: row["file"])
        lines += explain_table("wz bodies (bytes in this area; aliases: the other names of its "
                               "address)",
                               wz["symbols"], EXPLAIN_SYMBOLS, ("bytes", "aliases"),
                               lambda row: f"{row['name']}  [{row['owner']}]")
        lines += explain_table("wz generic functions with more than one copy",
                               wz["generics"], EXPLAIN_GENERICS, ("bytes", "bodies", "largest"),
                               lambda row: row["function"])
        lines += explain_table("zenoh-pico files", pico["owners"], EXPLAIN_FILES,
                               ("bytes", "bodies"), lambda row: row["owner"])
        lines += explain_owner_bodies("zenoh-pico files by the bodies that hold their bytes",
                                      pico["owners"], EXPLAIN_FILES)
    if isinstance(report.get("layers"), dict):
        lines.append("  size-ledger explain: wz bytes by the layer deploy/fact_owners.json places "
                     "their crate in (a reading; it grades nothing): "
                     + ", ".join(f"{layer} {value} B" for layer, value in report["layers"].items()))
    lines.append(f"  size-ledger explain: every wz byte by who wrote its source: "
                 f"{origin_text(report['origins'], previous_origins(previous, None))}")
    return lines


def explain_path(case_id: str) -> pathlib.Path:
    return cost.TARGET / EXPLAIN_DIR / f"explain-{case_id}.json"


def write_explain(report: dict, path: pathlib.Path) -> object:
    """Write `report` to `path`, moving the report it replaces to `.previous.json` beside it,
    and return that report (None when there was none or it does not read)."""
    previous = None
    if path.is_file():
        try:
            previous = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            previous = None
        path.replace(path.with_suffix(".previous.json"))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
    return previous


# ── zenoh-pico's allocator: the heap boundary ──────────────────────────────────────────────────

# What picolibc's <sys/cdefs.h> gives the allocator's files when GCC builds picolibc, for a host
# whose C library is another (module doc, "The heap boundary"). The compiler reads it before the
# first line of each file, so it includes no header: one would fix the C library's feature macros
# before the files state theirs. Macros only, so it brings no code.
ALLOCATOR_CDEFS_NAME = "wz-picolibc-cdefs.h"
ALLOCATOR_CDEFS = """\
#ifndef WZ_PICOLIBC_CDEFS_H
#define WZ_PICOLIBC_CDEFS_H
#define __disable_sanitizer
#define __align_up(x, y) \\
    ((__typeof__(x))(((__UINTPTR_TYPE__)(x) + ((y) - 1)) & (~((y) - 1))))
#define __strong_reference(sym, aliassym) \\
    extern __typeof(sym) aliassym __attribute__((__alias__(#sym)))
#define __GNUCLIKE_PRAGMA_DIAGNOSTIC 1
#define __HAVE_BUILTIN_MUL_OVERFLOW 1
#endif
"""
# What picolibc's <sys/lock.h> gives them in its default build, which is not single-threaded: the
# allocator's lock is a call into the retargetable lock hooks, which the platform defines, as it
# defines the mutex zenoh-pico's own code takes. Declarations and macros only.
ALLOCATOR_LOCK = """\
#ifndef __SYS_LOCK_H__
#define __SYS_LOCK_H__
struct __lock;
typedef struct __lock *_LOCK_T;
void __retarget_lock_acquire_recursive(_LOCK_T lock);
void __retarget_lock_release_recursive(_LOCK_T lock);
extern struct __lock __lock___libc_recursive_mutex;
#define __LIBC_LOCK() __retarget_lock_acquire_recursive(&__lock___libc_recursive_mutex)
#define __LIBC_UNLOCK() __retarget_lock_release_recursive(&__lock___libc_recursive_mutex)
#endif
"""
# The arguments of a compile that name zenoh-pico's own build rather than how it compiles: alone,
# with the argument after them, or joined to their value.
_COMPILE_ALONE = frozenset(("-c", "-MD", "-MMD", "-MP"))
_COMPILE_WITH_VALUE = frozenset(("-o", "-MF", "-MT", "-MQ", "-D", "-U", "-I", "-isystem", "-iquote",
                                 "-idirafter", "-include", "-imacros"))
_COMPILE_JOINED = ("-D", "-U", "-I", "-MF", "-MT", "-MQ")
# The one define of a compile that is the build type's and not zenoh-pico's.
_BUILD_TYPE_DEFINE = "NDEBUG"


def reference_compile_flags(arguments: list[str], source: str) -> list[str]:
    """How one compile of the reference compiles (`arguments`, its compiler first): its arguments
    less zenoh-pico's defines (the build type's `NDEBUG` is kept), its include paths, its
    dependency outputs, its output and its source `source`."""
    out: list[str] = []
    at = 1
    while at < len(arguments):
        arg = arguments[at]
        if arg in _COMPILE_WITH_VALUE:
            if arg == "-D" and at + 1 < len(arguments) and arguments[at + 1] == _BUILD_TYPE_DEFINE:
                out += [arg, arguments[at + 1]]
            at += 2
            continue
        at += 1
        if arg == f"-D{_BUILD_TYPE_DEFINE}":
            out.append(arg)
        elif arg not in _COMPILE_ALONE and arg != source and not arg.startswith(_COMPILE_JOINED):
            out.append(arg)
    return out


def reference_compile(build: pathlib.Path) -> tuple[str, list[str]]:
    """The compiler and the flags (`reference_compile_flags`) of an object of zenoh-pico's shared
    target, read from the `compile_commands.json` its CMake writes in its tree `build`; a
    RuntimeError when that file names none."""
    path = build / "compile_commands.json"
    try:
        entries = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as e:
        raise RuntimeError(f"{path} does not read: {e}") from e
    for entry in entries if isinstance(entries, list) else []:
        if not isinstance(entry, dict) or not isinstance(entry.get("file"), str):
            continue
        arguments = entry.get("arguments")
        if not isinstance(arguments, list):
            arguments = shlex.split(entry.get("command", "") or "")
        output = entry.get("output")
        if not isinstance(output, str) and "-o" in arguments[:-1]:
            output = arguments[arguments.index("-o") + 1]
        if arguments and isinstance(output, str) and PICO_TARGET_OBJECTS.name in output.split("/"):
            return arguments[0], reference_compile_flags(arguments, entry["file"])
    raise RuntimeError(f"{path} names no compile of an object of {PICO_TARGET_OBJECTS.name}, whose "
                       f"flags the allocator is compiled with")


def imported_names(listing: str) -> set[str]:
    """The names an `nm -D --undefined-only` listing names, without their symbol version."""
    out: set[str] = set()
    for line in listing.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[0] in ("U", "w", "v"):
            out.add(parts[1].split("@", 1)[0])
    return out


def defined_names(listing: str) -> set[str]:
    """The names an `nm --defined-only` listing of an archive defines (its member lines skipped)."""
    return {parts[2] for parts in (line.split() for line in listing.splitlines())
            if len(parts) == 3 and parts[1] not in ("U", "w", "v")}


def allocator_definitions(tree: pathlib.Path, files: Iterable[str]) -> dict[str, set[str]]:
    """Each function the allocator's files under `tree` define -> its owners, `allocator/` and the
    path of each file that defines it."""
    owners: dict[str, set[str]] = {}
    for rel in sorted(files):
        for name in c_definitions((tree / rel).read_text(encoding="utf-8", errors="replace")):
            owners.setdefault(name, set()).add(f"{ALLOCATOR_OWNER}/{rel}")
    return owners


def moved_symbols(symbols: Iterable[Symbol], by: int) -> list[Symbol]:
    return [replace(symbol, address=symbol.address + by) for symbol in symbols]


def moved_spans(spans: Iterable[Span], by: int) -> list[Span]:
    return [replace(span, start=span.start + by, end=span.end + by) for span in spans]


@dataclass(frozen=True)
class AllocatorRead:
    """zenoh-pico's allocator as one reference links it: its text symbols and line spans at
    `ALLOCATOR_ADDRESS_BASE` on, the functions of it the reference imports, and its tree as the
    build's line tables and as this host write it."""
    symbols: list[Symbol]
    spans: list[Span]
    imports: tuple[str, ...]
    tree: tuple[str, ...]


def read_allocator(spec: Mapping[str, object], work: pathlib.Path, env: Mapping[str, str],
                   prefixes: build_normalization.Prefixes) -> AllocatorRead:
    """Build the allocator the reference in `work` links (the ledger's `allocator`, `spec`) as
    that reference was built, and read it (module doc, "The heap boundary"). Built in the
    reference's directory with it held, as two cases can share the reference."""
    tree = ROOT / str(spec["tree"])
    written = (mapped_path(str(tree), prefixes), str(tree))
    listing = subprocess.run(["nm", "-D", "--undefined-only", str(work / PICO_LIBRARY)],
                             capture_output=True, text=True, check=True).stdout
    imported = imported_names(listing)
    api = spec["api"]
    sources = spec["sources"]
    files = spec["files"]
    assert isinstance(api, list) and isinstance(sources, list) and isinstance(files, dict)
    wanted = [name for name in api if name in imported]
    if not wanted:
        return AllocatorRead([], [], (), written)
    compiler, flags = reference_compile(work / "build")
    out = work / ALLOCATOR_BUILD
    host = out / "host"
    with cost.reference_held(work):
        shutil.rmtree(out, ignore_errors=True)
        (host / "sys").mkdir(parents=True)
        (host / ALLOCATOR_CDEFS_NAME).write_text(ALLOCATOR_CDEFS, encoding="utf-8")
        (host / "sys" / "lock.h").write_text(ALLOCATOR_LOCK, encoding="utf-8")
        objects: list[str] = []
        for rel in sources:
            obj = out / f"{pathlib.PurePosixPath(rel).name}.o"
            cost.run_quiet([compiler, *flags, "-I", str(host), "-include",
                            str(host / ALLOCATOR_CDEFS_NAME), "-c", str(tree / rel),
                            "-o", str(obj)], env)
            objects.append(str(obj))
        archive = out / "liballocator.a"
        cost.run_quiet(["ar", "rcs", str(archive), *objects], env)
        defined = defined_names(subprocess.run(
            ["nm", "--defined-only", str(archive)], capture_output=True, text=True,
            check=True).stdout)
        missing = [name for name in wanted if name not in defined]
        if missing:
            raise RuntimeError(f"the reference imports {', '.join(missing)}, which no file of "
                               f"{spec['tree']} defines, so the allocator it links would be read "
                               f"short")
        image = out / "liballocator.so"
        cost.run_quiet([compiler, "-shared", "-nostdlib", "-o", str(image),
                        *(f"-Wl,-u,{name}" for name in wanted), str(archive)], env)
        spans, _ = read_library(image)
        symbols = pico_symbols(nm_text(image), allocator_definitions(tree, files), {})
    return AllocatorRead(moved_symbols(symbols, ALLOCATOR_ADDRESS_BASE),
                         moved_spans(spans, ALLOCATOR_ADDRESS_BASE), tuple(wanted), written)


# ── reading the case ───────────────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class CaseRead:
    # The symbols of each side's build, whose file without debug information the cost gate
    # measured.
    wz: list[Symbol]
    pico: list[Symbol]
    unread: list[str]
    pin: str
    toolchain: str
    # The line spans of each side's build (`read_library`).
    spans: Mapping[str, list[Span]]
    # The directory of the zenoh-pico export as the build's line tables and as this host write it.
    pico_export: tuple[str, ...]
    # The frames of the wz build, read with its spans, and the digest of that build's bytes
    # (`library_digest`), which the frames record carries.
    frames: list[Frame]
    wz_digest: str
    # zenoh-pico's allocator (`read_allocator`), whose symbols and spans are the reference's too:
    # its tree as the build's line tables and as this host write it, and what of it the reference
    # imports; empty when the ledger names none.
    allocator_tree: tuple[str, ...] = ()
    allocator_imports: tuple[str, ...] = ()


def nm_text(lib: pathlib.Path) -> str:
    return subprocess.run(["nm", "--defined-only", "-S", str(lib)], capture_output=True, text=True,
                          check=True).stdout


def object_symbols(objects_dir: pathlib.Path) -> dict[str, set[str]]:
    objects = sorted(objects_dir.rglob("*.o")) if objects_dir.is_dir() else []
    if not objects:
        return {}
    listing = subprocess.run(["nm", "-A", "--defined-only", *(str(o) for o in objects)],
                             capture_output=True, text=True, check=True).stdout
    return object_owners(listing, str(objects_dir))


def read_case(case: cost.Case, env: Mapping[str, str],
              prefixes: build_normalization.Prefixes,
              target_dir: pathlib.Path | None = None,
              allocator: Mapping[str, object] | None = None,
              lines: bool = False) -> tuple[CaseRead | None, list[str]]:
    """Build the case and its zenoh-pico reference as Layer C1cs does (both are the cost gate's
    builds, so a run after it builds nothing again) and read the symbols and the line spans of
    each build, whose file without debug information is the one the cost gate measured; or say
    why a figure read from them would be none. The case is built in `target_dir`, its own
    directory (`capability_cost_gate.case_target`) when not given. `allocator` is the ledger's
    allocator, read beside the reference as the code its image links (`read_allocator`).
    `lines` reads each library's spans with their lines (`dwarf_reading`)."""
    got = cost.build(case, env, prefixes, target_dir=target_dir)
    asked = wz_config.pico_reference(wz_config.load_decl(), cost.case_features(case))
    link, cflags = cost.reference_build(got.link_args)
    # At the C level of the case's level, the reference the cost gate built for it.
    c_level = cost.reference_level(case)
    ref = cost.pico_reference_build(asked, env, prefixes, link, cflags, c_level=c_level)
    work, _, _ = cost.pico_reference_tree(asked, env, link, cflags, c_level=c_level)
    wz_plan = cost.case_build(case, env, prefixes=prefixes, target_dir=target_dir)
    wz_lib = wz_plan.lib
    reference = f"{case.id} (its zenoh-pico reference)"
    findings = (cost.purity_findings(case.id, got.leaked) + cost.link_findings(case.id, got)
                + cost.purity_findings(reference, ref.leaked) + cost.link_findings(reference, ref))
    built = object_symbols(work / PICO_TARGET_OBJECTS)
    if not built:
        findings.append(f"{reference}: no object file under {work / PICO_TARGET_OBJECTS}, so no "
                        f"zenoh-pico symbol has a source")
    spans: dict[str, list[Span]] = {}
    frames: dict[str, list[Frame]] = {}
    # The case's library is built by the packaging rule and read through its inverse; the reference
    # is built by the gate's rule alone.
    for side, subject, lib, names in (("wz", case.id, wz_lib, wz_plan.names),
                                      ("pico", reference, work / PICO_LIBRARY, None)):
        try:
            spans[side], frames[side] = read_library(lib, names, lines)
        except (DwarfError, elf_facts.ElfError) as e:
            findings.append(f"{subject}: the line tables of {lib} could not be read: {e}")
    held: AllocatorRead | None = None
    if allocator is not None and not findings:
        try:
            held = read_allocator(allocator, work, env, prefixes)
        except (DwarfError, elf_facts.ElfError, RuntimeError, OSError,
                subprocess.CalledProcessError) as e:
            findings.append(f"{reference}: the allocator it links ({allocator.get('tree')}) could "
                            f"not be built or read: {e}")
    if findings:
        return None, findings
    compiled = {rel for files in built.values() for rel in files if rel.endswith(".c")}
    definitions = pico_definitions(work / "src", compiled)
    wz, unread = wz_symbols(nm_text(wz_lib))
    pico = pico_symbols(nm_text(work / PICO_LIBRARY), definitions, built)
    if held is not None:
        pico += held.symbols
        spans["pico"] = spans["pico"] + held.spans
    export = str(work / "src")
    return CaseRead(wz, pico, unread, ref.pin, ref.toolchain, spans,
                    (mapped_path(export, prefixes), export), frames["wz"],
                    library_digest(wz_lib), held.tree if held is not None else (),
                    held.imports if held is not None else ()), []


def rust_roots(prefixes: build_normalization.Prefixes) -> list[tuple[str, pathlib.Path]]:
    """The roots a wz source path can be under: each mapped prefix as the binary writes it and as
    it is on this host."""
    roots: list[tuple[str, pathlib.Path]] = []
    for src, dst in build_normalization.mappings(prefixes):
        roots += [(dst, pathlib.Path(src)), (src, pathlib.Path(src))]
    return roots


def shard_case_ids(selection: cost.Selection) -> list[str]:
    weights = census_shard_plan.read_weights(cost.CASE_WEIGHTS.read_text(encoding="utf-8"))
    notes: list[str] = []
    ids = cost.selection_cases(selection, weights, notes)
    for note in notes:
        print(f"  size-ledger: {note}", file=sys.stderr)
    return ids


READ_ERRORS = (subprocess.CalledProcessError, OSError, RuntimeError, elf_facts.ElfError,
               wz_config.PresetError)


@dataclass(frozen=True)
class Counted:
    """A case's bytes read by area: each side's by line (`wz`, `pico`) and by symbol
    (`by_symbol`), the pieces the line reading placed, the owner of each source file, and who
    wrote each wz source file (`origins`)."""
    wz: Tally
    pico: Tally
    pieces: Mapping[str, list[Piece]]
    by_symbol: Mapping[str, Tally]
    sources: Mapping[str, Mapping[str, tuple[str | None, str | None]]]
    origins: Mapping[str, str]


def count_case(read: CaseRead, table: dict, prefixes: build_normalization.Prefixes) -> Counted:
    """The bytes of each area of a case `read_case` read, by the areas and rules of `table`."""
    areas = area_ids(table)
    rules = {side: side_rules(table, side) for side in SIDES}
    placed = {"wz": place_bodies(read.wz, rules["wz"], areas),
              "pico": place_bodies(read.pico, rules["pico"], areas)}
    by_symbol = {side: tally_bodies(*placed[side], areas) for side in SIDES}
    reader = RustSources(rust_roots(prefixes), ROOT)
    sources = {"wz": wz_source_owners(read.spans["wz"], placed["wz"][0], reader),
               "pico": pico_source_owners(read.spans["pico"], read.pico_export,
                                          read.allocator_tree)}
    pieces = {side: attribute(placed[side][0], read.spans[side], sources[side], rules[side], areas,
                              job_sites(table, side))
              for side in SIDES}
    return Counted(tally_pieces(*pieces["wz"], areas), tally_pieces(*pieces["pico"], areas),
                   {side: listed for side, (listed, _) in pieces.items()}, by_symbol, sources,
                   wz_source_origins(sources["wz"], reader))


@dataclass(frozen=True)
class Listings:
    """What --explain lists whole beside its tables: each body an owner or the name of matches
    `bodies` (`--bodies`, `matching_bodies`), and the bytes of each body whose name matches
    `lines` by the file and line they are read from (`--lines`, `body_line_bytes`)."""
    bodies: re.Pattern[str] | None = None
    lines: re.Pattern[str] | None = None


def cmd_run(mode: str, shard: cost.Selection | None, only: Iterable[str] = (),
            listed: Listings | None = None) -> int:
    """`mode` is check, measure or explain; only check grades the rows. `only` names the cases
    of the ledger to read, every case when it names none; `listed` what explain lists whole."""
    measure_only = mode != "check"
    table = load_ledger()
    blocking = rule_findings(table, pico_case_ids())
    if isinstance(table, dict):
        blocking += reading_lane_findings(table.get("allocator"),
                                          RUNCI.read_text(encoding="utf-8"),
                                          LANES_DECL.read_text(encoding="utf-8"))
    rows_found = [] if blocking else row_population_findings(table)
    for finding in blocking:
        print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
    if blocking or not isinstance(table, dict):
        return 1
    cases = ledger_cases(table)
    named = list(only)
    unknown = [case_id for case_id in named if case_id not in cases]
    if unknown:
        print(f"  size-ledger: no case of {LEDGER.relative_to(ROOT)}: {unknown}", file=sys.stderr)
        return 2
    rc = 0
    base_ref = os.environ.get(LEDGER_BASE_VARIABLE) or abi_register.base_name()
    before, unread_base = base_ledger(base_ref)
    if before is None:
        print(f"  size-ledger: note: the ledger at {base_ref} could not be read "
              f"({unread_base}), so no job ceiling was compared with it; set "
              f"{LEDGER_BASE_VARIABLE} to the ref a change starts from")
    else:
        rows_found += range_findings(before, table, base_ref)
    for finding in rows_found:
        if measure_only:
            print(f"  size-ledger: note: {finding}")
        else:
            print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
            rc = 1
    chosen = [case_id for case_id in cases if not named or case_id in named]
    if shard is not None:
        try:
            planned = set(shard_case_ids(shard))
        except (OSError, ValueError) as e:
            print(f"  size-ledger: {cost.CASE_WEIGHTS.name}: {e}", file=sys.stderr)
            return 2
        for case_id in chosen:
            if case_id not in planned:
                print(f"  size-ledger: {case_id} is not built by {cost.selection_name(shard)}; "
                      f"this run checked the ledger itself")
        chosen = [case_id for case_id in chosen if case_id in planned]
        if not chosen:
            return rc
    try:
        env, prefixes = cost.build_env()
        linker = cost.gnu_ld_version(env)
        cost.strip_tool()
    except (ValueError, RuntimeError) as e:
        print(f"  size-ledger: {e}", file=sys.stderr)
        return 2
    today = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    by_id = {c.id: c for c in cost.CASES}
    for case_id in chosen:
        rows = cases[case_id] if isinstance(cases[case_id], dict) else {}
        rc = max(rc, run_case(mode, by_id[case_id], rows, table, env, prefixes, linker, today,
                              listed))
    return rc


def run_case(mode: str, case: cost.Case, rows: Mapping[str, object], table: dict,
             env: Mapping[str, str], prefixes: build_normalization.Prefixes, linker: str,
             today: str, listed: Listings | None = None) -> int:
    """Read one case of the ledger and print its areas and the rows it reads; in check mode grade
    each area against its row of `rows` and each job against its ceiling, in landing mode each job
    alone, printing the reading on one line (`LANDING_LINE`), and in explain and landing mode say
    what holds each area's bytes."""
    measure_only = mode != "check"
    grading = mode in ("check", "landing")
    try:
        read, refused = read_case(case, env, prefixes, allocator=table.get("allocator"),
                                  lines=listed is not None and listed.lines is not None)
    except READ_ERRORS as e:
        print(f"  size-ledger FAIL: {case.id}: the case or its reference could not be read: {e}",
              file=sys.stderr)
        return 1
    for finding in refused:
        print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
    if read is None:
        return 1
    areas = area_ids(table)
    counted = count_case(read, table, prefixes)
    wz, pico = counted.wz, counted.pico
    print(f"  size-ledger: {case.id}: function bytes by area, each byte by the source its line "
          f"table names (inlined language runtime code by its caller's, code of no line by its "
          f"frame's, else by its body's symbols), against zenoh-pico "
          f"{read.pin} as the same build ({read.toolchain}; both linked by {linker})")
    for line in (table_lines(table, rows, wz, pico) + before_lines(table, counted.pieces)
                 + rebase_lines(table, case.id, rows, counted.pieces)):
        print(line)
    notes: list[str] = []
    spec = table.get("allocator")
    if read.allocator_imports and isinstance(spec, dict):
        notes.append(f"zenoh-pico's allocator is {spec['tag']} of {spec['upstream']} "
                     f"({spec['tree']}), the closure of {', '.join(read.allocator_imports)} the "
                     f"reference imports, compiled as the reference was")
    if read.unread:
        notes.append(f"{len(read.unread)} wz symbol(s) begin _R and do not read as v0, so no "
                     f"owner places them in the symbol reading: "
                     f"{', '.join(read.unread[:UNCLASSIFIED_NAMED])}")
    for side, tallied in (("wz", wz), ("pico", pico)):
        idle = unused_rules(table, side, tallied.used)
        if idle:
            notes.append(f"the {side} rules that placed no byte of this case: {', '.join(idle)}")
    read_by = {how: sum(1 for _, found in counted.sources["wz"].values() if found == how)
               for how in (BY_PATH, BY_INCLUDE, BY_FUNCTIONS, BY_OUT_TREE, None)}
    notes.append(f"the owners of the wz source files: {read_by[BY_PATH]} read from their path, "
                 f"{read_by[BY_INCLUDE]} from the include! that brings them in, "
                 f"{read_by[BY_FUNCTIONS]} from the functions that begin in them, "
                 f"{read_by[BY_OUT_TREE]} from their directory under {OUT_TREE}/, "
                 f"{read_by[None]} not read")
    limit = table["unclassified_bytes_at_most"]
    unlined = table["unattributed_bytes_at_most"]
    findings = (unclassified_findings("wz", wz, limit)
                + unclassified_findings("zenoh-pico", pico, limit)
                + unattributed_findings("wz", wz, unlined)
                + unattributed_findings("zenoh-pico", pico, unlined)
                + keep_frames(case.id, read.wz_digest, read.frames, measured_source()))
    readings, missing = area_readings(areas, wz, pico, read.pin, read.toolchain, today)
    # An area with no ratio is the area rows' finding, which landing mode does not grade.
    if mode == "landing":
        notes += missing
    else:
        findings += missing
    if not measure_only:
        graded, said = grade_areas(rows, readings, measure_command(case.id))
        findings += graded
        notes += said
    keys = job_keys(table)
    families = job_families(table)
    # zenoh-pico's names are C names, which a job row reads as they are.
    demangled, said = demangle_names(clone_base(symbol.name) for piece in counted.pieces["wz"]
                                     for symbol in piece.body.names)
    notes += said
    tables = {side: job_rows(table, side) for side in SIDES}
    jobs_read = {side: job_bytes(counted.pieces[side], tables[side], families, keys,
                                 demangled if side == "wz" else {})
                 for side in SIDES}
    by_job = {side: jobs_read[side].jobs for side in SIDES}
    for side in SIDES:
        idle, said = name_rows(case.id, side, tables[side], jobs_read[side].rows)
        findings += idle
        notes += said
    ceiling = table["jobs"]["ceilings"].get(case.id)
    print(f"  size-ledger: {case.id}: function bytes by job (`jobs` of "
          f"{LEDGER.relative_to(ROOT)}), each byte by its owner and the names of its body:")
    for line in job_lines(keys, by_job["wz"], by_job["pico"], ceiling):
        print(line)
    if isinstance(ceiling, dict):
        over, said, ceiling_set = grade_jobs(case.id, ceiling, by_job["wz"], today)
        findings += over
        notes += said
    else:
        ceiling_set = {"date": today, "wz_at_most": by_job["wz"]}
        notes.append(f"no job ceilings hold this case; {measure_command(case.id)} prints the ones "
                     f"its reading sets")
    for note in notes:
        print(f"  size-ledger: {case.id}: {note}")
    if readings:
        print(f"  size-ledger: {case.id}: the rows this run reads for its rows in "
              f"{LEDGER.relative_to(ROOT)} (`cases`, {json.dumps(case.id)}; each replaces the "
              f"row of its area):")
        for n, (area, reading) in enumerate(readings.items(), 1):
            row = ceiling_row(reading, row_debt(rows.get(area)))
            print(f"    {format_row(area, row)}{',' if n < len(readings) else ''}")
    print(f"  size-ledger: {case.id}: the job ceilings this run reads (`jobs`, `ceilings`, "
          f"{json.dumps(case.id)}; never above the ledger's):")
    print(f"    {json.dumps(case.id)}: {json.dumps(ceiling_set)}")
    if mode == "landing":
        print(landing_total_line(case.id, by_job["wz"], ceiling))
        print(LANDING_LINE + json.dumps({"case": case.id, "date": today,
                                         "library_sha256": read.wz_digest,
                                         "jobs": by_job["wz"]}, sort_keys=True))
    rc = 0
    for finding in findings:
        if not grading:
            print(f"  size-ledger: {case.id}: note: {finding}")
        else:
            print(f"  size-ledger FAIL: {case.id}: {finding}", file=sys.stderr)
            rc = 1
    if rc == 0 and mode == "landing":
        print(f"  size-ledger: {case.id}: every job and family under its ceiling, unclassified "
              f"text within {limit} bytes and text of no source line within {unlined} bytes on "
              f"each side")
    if rc == 0 and not measure_only:
        print(f"  size-ledger: {case.id}: {len(readings)} area(s) under their rows against "
              f"zenoh-pico, unclassified text within {limit} bytes and text of no source line "
              f"within {unlined} bytes on each side")
    if mode in ("explain", "landing"):
        rc = max(rc, explain_case(case.id, read, areas, counted.pieces, counted.by_symbol,
                                  counted.sources, counted.origins, today, listed))
    return rc


def landing_total_line(case_id: str, wz: Mapping[str, int], ceiling: object) -> str:
    """The total of a case's jobs beside the sum of their ceilings and of their targets: a job
    each under its ceiling keeps the total under the sum, so the total is printed, not graded."""
    jobs = [key for key in wz if "/" not in key]
    total = sum(wz[key] for key in jobs)
    at_most = ceiling.get("wz_at_most", {}) if isinstance(ceiling, dict) else {}
    targets = ceiling.get("targets", {}) if isinstance(ceiling, dict) else {}
    bounds = [at_most.get(key) for key in jobs]
    aims = [targets.get(key) for key in jobs]
    bound = sum(b for b in bounds if type(b) is int) if all(type(b) is int for b in bounds) else None
    aim = sum(t for t in aims if type(t) is int) if all(type(t) is int for t in aims) else None
    return (f"  size-ledger: {case_id}: total {total} B of wz's jobs, their ceilings "
            f"{'unfilled' if bound is None else f'{bound} B'}, their targets "
            f"{'not all stated' if aim is None else f'{aim} B'}")


def cmd_ceilings(base: str, head: str) -> int:
    """`--ceilings BASE..HEAD`: the job ceilings the change raises beyond what its size trailers
    account for (`range_findings`), read from git at both ends; no build."""
    before, unread = base_ledger(base)
    after, unread_after = base_ledger(head)
    if after is None:
        print(f"  size-ledger FAIL: the ledger at {head} could not be read ({unread_after})",
              file=sys.stderr)
        return 1
    if before is None:
        print(f"  size-ledger: the ledger at {base} could not be read ({unread}); no ceiling of "
              f"{head} is compared with it")
        return 0
    found = range_findings(before, after, base, head)
    for finding in found:
        print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
    if not found:
        print(f"  size-ledger: no job ceiling of {base}..{head} moved up beyond its size trailers, "
              f"and no area ratchet beyond its boundary's move")
    return 1 if found else 0


def explain_case(case_id: str, read: CaseRead, areas: list[str],
                 pieces: Mapping[str, list[Piece]], by_symbol: Mapping[str, Tally],
                 sources: Mapping[str, Mapping[str, tuple[str | None, str | None]]],
                 origins: Mapping[str, str], date: str, listed: Listings | None = None) -> int:
    """Print what holds each area's bytes and keep the whole report as JSON (`--explain`), and
    what `listed` asks for, whole (`--bodies`, `--lines`)."""
    demangled, notes = demangle_names(p.body.lead.name for p in pieces["wz"])
    for note in notes:
        print(f"  size-ledger: note: {note}")
    report = explain_report(case_id, read.pin, read.toolchain, date, areas, pieces, demangled,
                            by_symbol, sources, origins, measured=measured_source())
    path = explain_path(case_id)
    try:
        previous = write_explain(report, path)
    except OSError as e:
        print(f"  size-ledger FAIL: the explanation could not be kept at {path}: {e}",
              file=sys.stderr)
        return 1
    for line in explain_lines(report, previous):
        print(line)
    kept = (f", the one it replaced at {path.with_suffix('.previous.json')}"
            if previous is not None else "")
    print(f"  size-ledger: every row of these lists is at {path}{kept}")
    if listed is not None and listed.bodies is not None:
        for side in SIDES:
            for line in body_lines(side, listed.bodies,
                                   matching_bodies(pieces[side], demangled, listed.bodies)):
                print(line)
    if listed is not None and listed.lines is not None:
        for side in SIDES:
            for line in line_lines(side, listed.lines, pieces[side], read.spans[side],
                                   sources[side], demangled):
                print(line)
    return 0


def matching_bodies(pieces: Iterable[Piece], demangled: Mapping[str, str],
                    pattern: re.Pattern[str]) -> list[dict]:
    """Each body of a side whose demangled name or one of whose owner labels `pattern` matches,
    over every area: its bytes, its owners by their bytes in it (`piece_label`), largest first,
    and its demangled name, largest body first. What a function's work costs, its own and what
    was inlined into it, is read from here whole, as the area tables cut each list and name."""
    held: dict[int, tuple[Body, dict[str, int]]] = {}
    for piece in pieces:
        by_owner = held.setdefault(piece.body.address, (piece.body, {}))[1]
        label = piece_label(piece)
        by_owner[label] = by_owner.get(label, 0) + piece.size
    rows = []
    for body, by_owner in held.values():
        name = demangled.get(body.lead.name, body.lead.name)
        if pattern.search(name) or any(pattern.search(owner) for owner in by_owner):
            rows.append({"bytes": sum(by_owner.values()), "name": name,
                         "owners": sorted(by_owner.items(), key=lambda kv: (-kv[1], kv[0]))})
    rows.sort(key=lambda row: (-row["bytes"], row["name"]))
    return rows


def body_line_bytes(body: Body, spans: list[Span], starts: list[int]
                    ) -> dict[tuple[str | None, int | None, str | None], int]:
    """The bytes of `body` by the file and line the spans of a reading with lines give them
    (`dwarf_reading`), walked as `attribute` walks them, so each file's lines add up to the
    bytes `attribute` gives that file: a file with no line holds bytes of no source line its
    frame's file holds, or runtime code inlined at a call no line states; (None, None, None) the
    bytes no span gives a source, which `attribute` places by the body's symbols. The third part
    is the language runtime module of bytes inlined at the line (`runtime_label`), None for the
    line's own, so a line's runtime code is told apart from what it writes itself."""
    low, high = body.address, body.address + body.size
    out: dict[tuple[str | None, int | None, str | None], int] = {}
    covered = 0
    at = max(bisect.bisect_right(starts, low) - 1, 0)
    while at < len(spans) and spans[at].start < high:
        span = spans[at]
        at += 1
        count = min(span.end, high) - max(span.start, low)
        if count <= 0:
            continue
        covered += count
        runtime = runtime_label(span.inlined) if span.inlined is not None else None
        key = ((span.source, span.line, runtime) if span.source is not None
               else (None, None, None))
        out[key] = out.get(key, 0) + count
    if body.size > covered:
        out[(None, None, None)] = out.get((None, None, None), 0) + body.size - covered
    return out


def line_lines(side: str, pattern: re.Pattern[str], pieces: Iterable[Piece], spans: list[Span],
               sources: Mapping[str, tuple[str | None, str | None]],
               demangled: Mapping[str, str]) -> list[str]:
    """Each body of a side whose demangled name `pattern` matches, largest first, and its bytes
    by file and line (`body_line_bytes`), largest first, each with the owner of its file: one
    line a row, nothing cut."""
    found: dict[int, Body] = {}
    for piece in pieces:
        if pattern.search(demangled.get(piece.body.lead.name, piece.body.lead.name)):
            found.setdefault(piece.body.address, piece.body)
    starts = [span.start for span in spans]
    held = sorted(((body, demangled.get(body.lead.name, body.lead.name))
                   for body in found.values()), key=lambda pair: (-pair[0].size, pair[1]))
    lines = [f"  size-ledger lines: {side}: {len(held)} bodies whose name matches "
             f"{pattern.pattern!r}, each byte by the file and line its owner is read from"]
    for body, name in held:
        lines.append(f"    {body.size:>8} B  {name}")
        rows = sorted(body_line_bytes(body, spans, starts).items(),
                      key=lambda kv: (-kv[1], kv[0][0] or "", kv[0][1] or 0, kv[0][2] or ""))
        for (source, line, runtime), size in rows:
            if source is None:
                lines.append(f"      {size:>8}  (no source line or frame: by the body's symbols)")
                continue
            owner = sources.get(source, (None, None))[0] or NO_OWNER
            inlined = "" if runtime is None else f"  [{runtime}]"
            lines.append(f"      {size:>8}  {owner}  {source}:{'-' if line is None else line}"
                         f"{inlined}")
    return lines


def body_lines(side: str, pattern: re.Pattern[str], rows: list[dict]) -> list[str]:
    """`matching_bodies` of a side, one line a body, nothing cut."""
    lines = [f"  size-ledger bodies: {side}: {len(rows)} bodies whose owner or name matches "
             f"{pattern.pattern!r}, {sum(row['bytes'] for row in rows)} B"]
    for row in rows:
        owners = " + ".join(f"{owner} {size}" for owner, size in row["owners"])
        lines.append(f"    {row['bytes']:>8}  {owners}  {row['name']}")
    return lines


# ── a Windows DLL by area: --explain --dll ──────────────────────────────────────────────────────

# --explain --dll (docs/c-abi-migration/dll-explain.md): the report's schema; a PE section's flags
# that say it holds code; the debug directory's index, the size of one of its entries and the
# kind and signature of the CodeView record that names the DLL's PDB; the int3 a linker fills
# between functions with.
DLL_EXPLAIN_SCHEMA = 1
IMAGE_SCN_CNT_CODE = 0x00000020
IMAGE_SCN_MEM_EXECUTE = 0x20000000
DEBUG_DIRECTORY = 6
DEBUG_ENTRY = 28
IMAGE_DEBUG_TYPE_CODEVIEW = 2
CODEVIEW_RSDS = b"RSDS"
INT3 = 0xCC
# The parts of a DLL's text (dll-explain.md 5), in the order they are printed.
BRIDGE_FUNCTIONS = "functions"
BRIDGE_UNRECORDED = "functions with no debug record"
BRIDGE_INT3 = "fill between functions: int3"
BRIDGE_ZERO = "fill between functions: zero"
BRIDGE_OTHER_CODE = "other code outside every function"
BRIDGE_UNWIND_TABLE = "unwind table (.pdata)"
BRIDGE_UNWIND_RECORDS = "unwind records (.xdata)"
BRIDGE_IMPORTS = "import tables (.idata)"
BRIDGE_EXPORTS = "export table (.edata)"
BRIDGE_DATA = "other read-only data"
BRIDGE_OUTSIDE = "section bytes outside every group"
BRIDGE_KINDS = (BRIDGE_FUNCTIONS, BRIDGE_UNRECORDED, BRIDGE_INT3, BRIDGE_ZERO, BRIDGE_OTHER_CODE,
                BRIDGE_UNWIND_TABLE, BRIDGE_UNWIND_RECORDS, BRIDGE_IMPORTS, BRIDGE_EXPORTS,
                BRIDGE_DATA, BRIDGE_OUTSIDE)
# How many owners of an area the twin's table prints, by their excess.
TWIN_OWNERS = 15
# A file of a registry crate as cargo unpacks it, and the segments the debugger writes in a name
# where an item has none (impl$3, closure$0) or where it wraps a type (enum2$<T>, ref$<T>).
_REGISTRY_SOURCE = re.compile(r"/registry/src/[^/]+/([A-Za-z0-9_.-]+?)-\d[^/]*/src/(.+)$")
_ANONYMOUS_SEGMENT = re.compile(r"^[a-z_][a-z0-9_]*\$\d+$")
_WRAPPED_TYPE = re.compile(r"^[a-z_][a-z0-9_]*\$<(.*)>$")
_PATH_SEGMENT = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")


def dll_cases() -> dict[str, str]:
    """Each Windows case of the ceiling table -> its width: the all-doors DLL's, the like-for-like
    library's and each door's over it (pico_windows_package.py)."""
    cases = dict(pico_windows_package.CEILING_CASES)
    cases.update({case: arch for case, (arch, _) in pico_windows_package.FEATURE_CASES.items()})
    return cases


def dll_machine_finding(case_id: str, machine: int) -> str | None:
    """Why a DLL of `machine` is no reading of `case_id`, or None when its machine is the case's
    width's."""
    arch = dll_cases()[case_id]
    wanted = pico_windows_package.MACHINES[arch]
    if machine == wanted:
        return None
    return (f"the DLL is of machine {machine:#06x} and {case_id} is the {arch} DLL "
            f"({wanted:#06x})")


def twin_case(case_id: str, ledger_ids: Iterable[str]) -> str | None:
    """The ledger case built on Linux from the profile the Windows case `case_id` is built from
    (dll-explain.md 6): the like-for-like library of each width has one; the all-doors DLL and a
    door's row have none."""
    found = pico_windows_package.FEATURE_CASES.get(case_id)
    if found is None or found[1] is not None:
        return None
    return like_profile_case(ledger_ids)


def like_profile_case(ledger_ids: Iterable[str]) -> str | None:
    """The one ledger case built on Linux from the profile the Windows package is built from
    (`pico_windows_package.LIKE_PROFILE`), `None` where the ledger holds none or several: the
    API twin, whose jobs every landing reads."""
    ids = set(ledger_ids)
    twins = [case.id for case in cost.CASES
             if case.features_from == pico_windows_package.LIKE_PROFILE and case.id in ids]
    return twins[0] if len(twins) == 1 else None


@dataclass(frozen=True)
class PeSection:
    """A section of a DLL: its number (the segment a PDB record names), name, address, size in
    memory, size stored, file offset and characteristics."""
    number: int
    name: str
    rva: int
    size: int
    stored: int
    offset: int
    flags: int

    @property
    def code(self) -> bool:
        return bool(self.flags & (IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE))

    @property
    def counted(self) -> bool:
        """Whether the Windows rows count it as text (`pe_sizes`: loaded, read-only, stored)."""
        return not self.flags & (pico_windows_package.SCN_MEM_DISCARDABLE
                                 | pico_windows_package.SCN_CNT_UNINITIALIZED_DATA
                                 | pico_windows_package.SCN_MEM_WRITE)


def dll_sections(image: bytes) -> list[PeSection]:
    """The sections of a DLL, read by the Windows lane's PE reader (one reader of the format)."""
    named = pico_windows_package.pe_sections(image)
    placed, _ = pico_windows_package.pe_directories(image)
    return [PeSection(n + 1, name, rva, size, stored, offset, flags)
            for n, ((name, size, flags), (rva, _, stored, offset)) in enumerate(zip(named, placed))]


def image_bytes(image: bytes, section: PeSection, start: int, end: int) -> bytes:
    """The bytes of addresses [start, end) of `section` as loaded: what it stores, then zeros."""
    stop = min(end, section.rva + section.stored)
    held = (image[section.offset + start - section.rva:section.offset + stop - section.rva]
            if stop > start else b"")
    return held + bytes(end - start - len(held))


def dll_codeview(image: bytes) -> tuple[bytes, int, str]:
    """(GUID, age, PDB name) of the CodeView record a DLL's debug directory points at, which pairs
    it with its PDB; a DLL with no such record is refused."""
    refusal = pico_windows_package.Refusal
    sections, directories = pico_windows_package.pe_directories(image)
    if len(directories) <= DEBUG_DIRECTORY or not directories[DEBUG_DIRECTORY][0]:
        raise refusal("the DLL has no debug directory, so no PDB is its")
    address, size = directories[DEBUG_DIRECTORY]
    at = pico_windows_package.pe_offset(sections, address)
    for n in range(size // DEBUG_ENTRY):
        entry = image[at + DEBUG_ENTRY * n:at + DEBUG_ENTRY * (n + 1)]
        if len(entry) < DEBUG_ENTRY:
            raise refusal("the DLL's debug directory runs past the file")
        kind, length, _, stored = struct.unpack_from("<IIII", entry, 12)
        if kind != IMAGE_DEBUG_TYPE_CODEVIEW:
            continue
        found = image[stored:stored + length]
        if len(found) < 24 or found[:4] != CODEVIEW_RSDS:
            raise refusal("the DLL's CodeView record is not the RSDS form that names a PDB 7.00")
        name = found[24:].split(b"\0", 1)[0].decode("utf-8", "replace")
        return found[4:20], int.from_bytes(found[20:24], "little"), name
    raise refusal("the DLL's debug directory holds no CodeView record, so no PDB is its")


def pdb_path(name: str) -> str:
    """A file name a PDB holds, as the ledger reads a path: / for a backslash, .. resolved."""
    return posixpath.normpath(name.replace("\\", "/"))


def _top_level(name: str) -> list[str]:
    """The segments of a debugger's name split at each :: outside its generic arguments (an -> in
    them closes nothing)."""
    parts: list[str] = []
    depth = start = i = 0
    while i < len(name):
        if name.startswith("->", i):
            i += 2
            continue
        c = name[i]
        if c == "<":
            depth += 1
        elif c == ">":
            depth = max(depth - 1, 0)
        elif depth == 0 and name.startswith("::", i):
            parts.append(name[start:i])
            i += 2
            start = i
            continue
        i += 1
    parts.append(name[start:])
    return parts


def codeview_owner(name: str) -> tuple[str, ...]:
    """The owner the symbol reading gives a procedure's name in a PDB (dll-explain.md 4): its path
    with the generic arguments, the nameless segments (impl$3, closure$0) and the debugger's type
    wrappers (enum2$<T>) removed, which is the module that wrote an impl as v0 names it; none for
    a name that is no path."""
    segments = _top_level(name)
    wrapped = _WRAPPED_TYPE.match(segments[0])
    if wrapped is not None:
        segments = _top_level(wrapped.group(1)) + segments[1:]
    path: list[str] = []
    for segment in segments:
        base = segment.split("<", 1)[0]
        if _ANONYMOUS_SEGMENT.match(base):
            continue
        if not _PATH_SEGMENT.match(base):
            return ()
        path.append(base)
    return ("::".join(path),) if len(path) > 1 else ()


def public_owners(name: str) -> tuple[str, ...]:
    """The owner of a public name: a v0 name's (`_R`, or `__R` with x86's leading underscore),
    read by the ledger's v0 reader; none for another name."""
    text = name[1:] if name.startswith("__R") else name
    if not text.startswith("_R"):
        return ()
    try:
        return ("::".join(v0_owner(text)),)
    except ManglingError:
        return ()


def registry_owner(path: str) -> str | None:
    """The owner of a registry crate's file read from its path alone (dll-explain.md 4), for a
    crate this host has no manifest of."""
    found = _REGISTRY_SOURCE.search(path)
    if found is None:
        return None
    modules = module_of_file(found.group(2), "lib.rs")
    return None if modules is None else "::".join([found.group(1).replace("-", "_"), *modules])


class DllSources(RustSources):
    """`RustSources` over the paths a DLL's PDB holds: a registry crate this host has no manifest
    of is read from its path."""

    def owner(self, path: str) -> str | None:
        found = super().owner(path)
        return found if found is not None else registry_owner(path)


def binary_roots(paths: Iterable[str], checkout: pathlib.Path,
                 cargo_home: pathlib.Path) -> list[tuple[str, pathlib.Path]]:
    """The roots a DLL's source paths are under (dll-explain.md 4): the checkout the binary names,
    the prefix most of its paths share before crates/<dir>/ or out/<dir>/ where <dir> is a
    directory of `checkout`'s, standing for `checkout`; and each cargo home it names, the prefix
    before registry/src/, standing for `cargo_home`."""
    votes: dict[str, int] = {}
    homes: set[str] = set()
    for path in paths:
        for tree in ("crates", "out"):
            marker = f"/{tree}/"
            at = path.find(marker)
            while at >= 0:
                head = path[at + len(marker):].split("/", 1)[0]
                if head and (checkout / tree / head).is_dir():
                    votes[path[:at]] = votes.get(path[:at], 0) + 1
                    break
                at = path.find(marker, at + 1)
        at = path.find("/registry/src/")
        if at > 0:
            homes.add(path[:at])
    roots: list[tuple[str, pathlib.Path]] = []
    if votes:
        roots.append((max(votes, key=lambda prefix: (votes[prefix], prefix)), checkout))
    roots += [(home, cargo_home) for home in sorted(homes)]
    return roots


def host_cargo_home() -> pathlib.Path:
    home = os.environ.get("CARGO_HOME")
    return pathlib.Path(home) if home else pathlib.Path.home() / ".cargo"


def procedure_frames(at: int, module: pdb_facts.Module, procedure: pdb_facts.Procedure
                     ) -> tuple[list[LineRow], list[Frame]]:
    """The line rows and the frames of one procedure's code at address `at` (dll-explain.md 3):
    each byte has the source of the deepest inline site that covers it, else of the procedure's
    row that does; a line of no source, and a byte nothing covers, have none. The procedure is a
    frame of depth 0 declared in the file of its first row; each range of a site is a frame of
    the site's depth, its call in the file the enclosing frame's rows give the range's first byte,
    declared in the file the module's inlinee lines give its function."""
    files = {file: pdb_path(name) for file, name in module.files.items()}

    def source(file: int | None, line: int) -> str | None:
        if file is None or line in pdb_facts.NO_SOURCE_LINES:
            return None
        return files.get(file)

    size = procedure.size
    block = module.lines.get((procedure.segment, procedure.offset))
    rows = list(block.rows) if block is not None else []
    painted: list[str | None] = [None] * size
    outer: list[tuple[int, int, int | None]] = []
    for n, row in enumerate(rows):
        end = rows[n + 1].offset if n + 1 < len(rows) else block.size
        start, end = max(row.offset, 0), min(end, size)
        if end > start:
            painted[start:end] = [source(row.file, row.line)] * (end - start)
            outer.append((start, end, row.file))
    frames = [Frame(at, at + size, 0, None, files.get(rows[0].file) if rows else None)]
    for site in sorted(procedure.sites, key=lambda s: s.depth):
        enclosing = (outer if site.parent < 0 else
                     [(r.start, r.end, r.file) for r in procedure.sites[site.parent].ranges])
        place = module.inlinees.get(site.inlinee)
        declared = files.get(place[0]) if place is not None else None
        for piece in site.ranges:
            start, end = max(piece.start, 0), min(piece.end, size)
            if end <= start:
                continue
            painted[start:end] = [source(piece.file, piece.line)] * (end - start)
            call = next((files.get(file) for low, high, file in enclosing
                         if low <= piece.start < high and file is not None), None)
            frames.append(Frame(at + start, at + end, site.depth, call, declared))
    line_rows: list[LineRow] = []
    for offset, named in enumerate(painted):
        if not line_rows or line_rows[-1].source != named:
            line_rows.append(LineRow(at + offset, named, 0))
    return line_rows, frames


@dataclass(frozen=True)
class DllRead:
    """What --explain --dll reads of a DLL and its PDB: the DLL's machine and sections, every name
    of every body, the line spans of its code read with its frames, the addresses of the bodies a
    procedure record describes, the name each name is shown by, the section groups of the
    sections the rows count (section, start, end, name), and every file name the PDB holds."""
    machine: int
    sections: list[PeSection]
    symbols: list[Symbol]
    spans: list[Span]
    recorded: frozenset[int]
    shown: Mapping[str, str]
    groups: list[tuple[PeSection, int, int, str]]
    files: list[str]


def dll_groups(sections: list[PeSection], pdb: pdb_facts.Pdb
               ) -> list[tuple[PeSection, int, int, str]]:
    """The groups of each section the rows count, as the linker's module records them, clipped to
    the section and to the groups before them; a section with no group record is one group of its
    own name."""
    recorded: dict[int, list[pdb_facts.Group]] = {}
    for module in pdb.modules:
        for group in module.groups:
            recorded.setdefault(group.segment, []).append(group)
    out: list[tuple[PeSection, int, int, str]] = []
    for section in sections:
        if not section.counted or not section.size:
            continue
        groups = recorded.get(section.number) or [
            pdb_facts.Group(section.number, 0, section.size, section.flags, section.name)]
        reach = section.rva
        for group in sorted(groups, key=lambda g: (g.offset, g.name)):
            start = max(section.rva + group.offset, reach)
            end = min(section.rva + group.offset + group.size, section.rva + section.size)
            if end > start:
                out.append((section, start, end, group.name))
                reach = end
    return out


def read_dll(image: bytes, pdb_data: bytes) -> DllRead:
    """Read a DLL and its PDB (dll-explain.md 3 and 4): a PDB whose GUID and age are not the ones
    the DLL's CodeView record names is refused. Each address of code a procedure record names is
    one body at its largest size, its lines and frames those of its first record in module order;
    a public in code at no procedure's address and inside no procedure's code is a body up to the
    next body or its section's end, less the fill before it."""
    refusal = pico_windows_package.Refusal
    sections = dll_sections(image)
    machine = pico_windows_package.pe_header(image)[0]
    guid, age, _ = dll_codeview(image)
    pdb = pdb_facts.read_pdb(pdb_data)
    if (pdb.guid, pdb.age) != (guid, age):
        raise refusal(f"the PDB is not the DLL's: the DLL names GUID {guid.hex()} age {age}, the "
                      f"PDB is {pdb.guid.hex()} age {pdb.age}")
    code = [(s.rva, s.rva + s.size) for s in sections if s.code and s.size]

    def address(segment: int, offset: int) -> int | None:
        if not 1 <= segment <= len(sections):
            return None
        at = sections[segment - 1].rva + offset
        return at if any(low <= at < high for low, high in code) else None

    first: dict[int, tuple[pdb_facts.Module, pdb_facts.Procedure]] = {}
    sizes: dict[int, int] = {}
    named: dict[int, list[str]] = {}
    for module in pdb.modules:
        for procedure in module.procedures:
            at = address(procedure.segment, procedure.offset)
            if at is None or not procedure.size:
                continue
            first.setdefault(at, (module, procedure))
            sizes[at] = max(sizes.get(at, 0), procedure.size)
            named.setdefault(at, []).append(procedure.name)
    publics: dict[int, list[str]] = {}
    for public in pdb.publics:
        at = address(public.segment, public.offset)
        if at is not None:
            publics.setdefault(at, []).append(public.name)
    starts = sorted(set(sizes) | set(publics))
    lone: dict[int, int] = {}
    recorded = sorted(sizes)
    for n, at in enumerate(starts):
        if at in sizes:
            continue
        before = bisect.bisect_right(recorded, at) - 1
        if before >= 0 and at < recorded[before] + sizes[recorded[before]]:
            continue
        section = next(s for s in sections if s.code and s.rva <= at < s.rva + s.size)
        bound = section.rva + section.size
        if n + 1 < len(starts):
            bound = min(bound, starts[n + 1])
        size = len(image_bytes(image, section, at, bound).rstrip(bytes((INT3, 0))))
        if size:
            lone[at] = size
    symbols: list[Symbol] = []
    shown: dict[str, str] = {}
    for at, size in sorted(sizes.items()):
        symbols += [Symbol(at, size, name, codeview_owner(name)) for name in named[at]]
        symbols += [Symbol(at, size, name, public_owners(name)) for name in publics.get(at, ())]
        display = first[at][1].name
        for name in named[at] + publics.get(at, []):
            shown.setdefault(name, display)
    for at, size in sorted(lone.items()):
        symbols += [Symbol(at, size, name, public_owners(name)) for name in publics[at]]
    sequences: list[LineSequence] = []
    frames: list[Frame] = []
    for at, (module, procedure) in sorted(first.items()):
        rows, found = procedure_frames(at, module, procedure)
        sequences.append((rows, at + procedure.size))
        frames += found
    spans = to_frames(live_spans(sequences, code), frames)
    files = sorted({pdb_path(name) for module in pdb.modules for name in module.files.values()})
    return DllRead(machine, sections, symbols, spans, frozenset(sizes), shown,
                   dll_groups(sections, pdb), files)


@dataclass(frozen=True)
class DllCounted:
    """A DLL's bytes by area under the ledger's rules: its bodies, the pieces the line reading
    placed and their tally, the symbol reading's tally, and the owner of each source file."""
    bodies: list[Body]
    pieces: list[Piece]
    tallied: Tally
    by_symbol: Tally
    sources: Mapping[str, tuple[str | None, str | None]]


def count_dll(read: DllRead, table: dict, checkout: pathlib.Path = ROOT,
              cargo_home: pathlib.Path | None = None) -> DllCounted:
    """The bytes of each area of a DLL `read_dll` read, by the wz areas and rules of `table`, with
    the Linux ledger's own functions (`place_bodies`, `wz_source_owners`, `attribute`)."""
    areas = area_ids(table)
    rules = side_rules(table, "wz")
    bodies, used = place_bodies(read.symbols, rules, areas)
    home = cargo_home if cargo_home is not None else host_cargo_home()
    reader = DllSources(binary_roots(read.files, checkout, home), checkout)
    sources = wz_source_owners(read.spans, bodies, reader)
    pieces, placed = attribute(bodies, read.spans, sources, rules, areas)
    return DllCounted(bodies, pieces, tally_pieces(pieces, placed, areas),
                      tally_bodies(bodies, used, areas), sources)


def group_kind(section: PeSection, name: str) -> str | None:
    """The part of the text a group of a section that holds no code is (dll-explain.md 5); None
    for a group of code, whose bytes are read one by one."""
    if section.code:
        return None
    if section.name == ".pdata" or name.startswith(".pdata"):
        return BRIDGE_UNWIND_TABLE
    if name.startswith(".xdata"):
        return BRIDGE_UNWIND_RECORDS
    if name.startswith(".idata"):
        return BRIDGE_IMPORTS
    if name.startswith(".edata"):
        return BRIDGE_EXPORTS
    return BRIDGE_DATA


def dll_bridge(image: bytes, read: DllRead, bodies: Iterable[Body]) -> dict:
    """The DLL's text by part (dll-explain.md 5): in each group of code, the bytes of the bodies a
    procedure record describes, of the bodies of a public alone, and between them the int3 and
    zero fill and every other byte; each other group by its kind; and each counted section's bytes
    outside its groups. The parts add up to the text `pe_sizes` reads."""
    kinds = {kind: 0 for kind in BRIDGE_KINDS}
    held = sorted((body.address, body.address + body.size, body.address in read.recorded)
                  for body in bodies)
    starts = [start for start, _, _ in held]
    groups: list[dict] = []
    for section, start, end, name in read.groups:
        kind = group_kind(section, name)
        groups.append({"section": section.name, "group": name, "bytes": end - start,
                       "kind": kind or "code"})
        if kind is not None:
            kinds[kind] += end - start
            continue
        at = start
        n = max(bisect.bisect_right(starts, start) - 1, 0)
        while at < end:
            while n < len(held) and held[n][1] <= at:
                n += 1
            if n < len(held) and held[n][0] <= at:
                stop = min(held[n][1], end)
                kinds[BRIDGE_FUNCTIONS if held[n][2] else BRIDGE_UNRECORDED] += stop - at
                at = stop
                continue
            stop = min(held[n][0], end) if n < len(held) else end
            gap = image_bytes(image, section, at, stop)
            fill, zero = gap.count(INT3), gap.count(0)
            kinds[BRIDGE_INT3] += fill
            kinds[BRIDGE_ZERO] += zero
            kinds[BRIDGE_OTHER_CODE] += len(gap) - fill - zero
            at = stop
    for section in read.sections:
        if section.counted:
            inside = sum(end - start for s, start, end, _ in read.groups
                         if s.number == section.number)
            kinds[BRIDGE_OUTSIDE] += section.size - inside
    return {"total": sum(kinds.values()), "kinds": kinds, "groups": groups}


def twin_from_report(report: object) -> dict[str, dict] | None:
    """Each area's wz bytes and its owners' bytes in a Linux explain report (`explain_report`), or
    None when `report` is no such report."""
    if not isinstance(report, dict) or report.get("kind") == "dll":
        return None
    areas = report.get("areas")
    if not isinstance(areas, dict) or not areas:
        return None
    out: dict[str, dict] = {}
    for area, sides in areas.items():
        wz = sides.get("wz") if isinstance(sides, dict) else None
        if not isinstance(wz, dict) or type(wz.get("bytes")) is not int:
            return None
        owners = {row["owner"]: row["bytes"] for row in wz.get("owners", [])
                  if isinstance(row, dict) and isinstance(row.get("owner"), str)
                  and type(row.get("bytes")) is int}
        out[area] = {"bytes": wz["bytes"], "owners": owners}
    return out


def twin_from_rows(rows: Mapping[str, object]) -> dict[str, dict]:
    """Each area's wz bytes in the twin's committed ledger rows, with the date of its reading."""
    out: dict[str, dict] = {}
    for area, row in rows.items():
        reading = row.get("reading") if isinstance(row, dict) else None
        if isinstance(reading, dict) and type(reading.get("wz_text")) is int:
            out[area] = {"bytes": reading["wz_text"], "date": reading.get("date")}
    return out


def twin_comparison(areas: Mapping[str, dict], twin: Mapping[str, dict]) -> dict[str, dict]:
    """Each area's DLL bytes (`explain_area`'s) against the twin's, and, when the twin has its
    owners, each owner's in both, the largest excess first (dll-explain.md 6)."""
    out: dict[str, dict] = {}
    for area in list(areas) + [a for a in twin if a not in areas]:
        dll = areas.get(area, {}).get("bytes", 0)
        theirs = twin.get(area, {})
        row: dict = {"dll": dll, "twin": theirs.get("bytes", 0),
                     "excess": dll - theirs.get("bytes", 0)}
        if "owners" in theirs:
            mine = {r["owner"]: r["bytes"] for r in areas.get(area, {}).get("owners", [])}
            row["owners"] = sorted(
                ({"owner": owner, "dll": mine.get(owner, 0), "twin": theirs["owners"].get(owner, 0),
                  "excess": mine.get(owner, 0) - theirs["owners"].get(owner, 0)}
                 for owner in set(mine) | set(theirs["owners"])),
                key=lambda r: (-r["excess"], r["owner"]))
        out[area] = row
    return out


def twin_text_split(dll_text: int, dll_functions: int, twin_text: int,
                    twin_functions: int) -> dict[str, int]:
    """The DLL's text over the twin's, split into the function bytes' excess and the rest's: the
    bytes that are no function on either side (dll-explain.md 6)."""
    excess = dll_text - twin_text
    functions = dll_functions - twin_functions
    return {"dll_text": dll_text, "twin_text": twin_text, "excess": excess,
            "functions": functions, "rest": excess - functions}


def dll_report(case_id: str, dll: str, pdb: str, machine: int, date: str, areas: list[str],
               counted: DllCounted, shown: Mapping[str, str], text: int, bridge: dict) -> dict:
    """The DLL's report: its text and its parts, each area's explanation in the shape of the wz
    side of a Linux report (`explain_area`), then the unclassified and the unattributed bytes' when
    there are any, and every source file with its owner, how it was read and its bytes."""
    report: dict = {"schema": DLL_EXPLAIN_SCHEMA, "kind": "dll", "case": case_id, "dll": dll,
                    "pdb": pdb, "machine": f"{machine:#06x}", "date": date, "text": text,
                    "bridge": bridge, "areas": {}, "sources": {}}
    listed = list(areas) + [extra for extra in (UNCLASSIFIED_AREA, UNATTRIBUTED_AREA)
                            if any(piece_area(p) == extra for p in counted.pieces)]
    for area in listed:
        report["areas"][area] = {"wz": explain_area(
            "wz", [p for p in counted.pieces if piece_area(p) == area], shown,
            symbol_bytes(counted.by_symbol, area))}
    held: dict[str, int] = {}
    for piece in counted.pieces:
        if piece.source is not None:
            held[piece.source] = held.get(piece.source, 0) + piece.size
    report["sources"]["wz"] = sorted(
        ({"file": path, "owner": owner, "how": how, "bytes": held.get(path, 0)}
         for path, (owner, how) in counted.sources.items()),
        key=lambda row: (-row["bytes"], row["file"]))
    return report


def dll_lines(report: dict, previous: object) -> list[str]:
    """The head of each list of a DLL's report, each area's bytes against `previous`'s when it has
    them, the parts of its text, and the twin's comparison when it has one."""
    case = report["case"]
    lines = [f"  size-ledger explain {case}: text {report['text']} B ({report['dll']}, machine "
             f"{report['machine']}), by part:"]
    lines += [f"    {report['bridge']['kinds'][kind]:>10}  {kind}" for kind in BRIDGE_KINDS]
    for area, sides in report["areas"].items():
        now = sides["wz"]
        before = previous_bytes(previous, area, "wz")
        delta = "" if before is None else f" ({now['bytes'] - before:+d} since the previous)"
        by_symbol = now.get("by_symbol")
        symbol = ("" if by_symbol is None
                  else f", {by_symbol} B by symbol ({now['bytes'] - by_symbol:+d})")
        lines.append(f"  size-ledger explain {case}: {area}: {now['bytes']} B in {now['bodies']} "
                     f"bodies{symbol}{delta}")
        lines.append(f"    language runtime code inlined and counted here by its caller's file "
                     f"{now['inlined']} B in {now['inlined_bodies']} bodies; code of no source "
                     f"line by its frame's file {now['framed']} B in {now['framed_bodies']} "
                     f"bodies, by its body's symbol {now['symbol_placed']} B in "
                     f"{now['symbol_placed_bodies']} bodies")
        lines += explain_table("modules", now["owners"], EXPLAIN_OWNERS, ("bytes", "bodies"),
                               lambda row: row["owner"])
        lines += explain_owner_bodies("modules by the bodies that hold their bytes", now["owners"],
                                      EXPLAIN_OWNERS)
        lines += explain_table("source files", now["files"], EXPLAIN_OWNERS, ("bytes", "bodies"),
                               lambda row: row["file"])
        lines += explain_table("bodies (bytes in this area; aliases: the other names of its "
                               "address)", now["symbols"], EXPLAIN_SYMBOLS, ("bytes", "aliases"),
                               lambda row: f"{row['name']}  [{row['owner']}]")
        lines += explain_table("generic functions with more than one copy", now["generics"],
                               EXPLAIN_GENERICS, ("bytes", "bodies", "largest"),
                               lambda row: row["function"])
    twin = report.get("twin")
    if isinstance(twin, dict):
        lines.append(f"  size-ledger explain {case}: against its Linux twin {twin['case']}, read "
                     f"from {twin['source']}:")
        for area, row in twin["areas"].items():
            lines.append(f"    {area}: {row['dll']} B against {row['twin']} B, "
                         f"{row['excess']:+d}")
            if "owners" in row:
                lines += explain_table(f"{area}: owners by their excess", row["owners"],
                                       TWIN_OWNERS, ("excess", "dll", "twin"),
                                       lambda r: r["owner"])
        split = twin.get("text")
        if isinstance(split, dict):
            lines.append(f"    text {split['dll_text']} B against the twin's row "
                         f"{split['twin_text']} B ({twin['text_date']}): {split['excess']:+d}, of "
                         f"which functions {split['functions']:+d} and the rest "
                         f"{split['rest']:+d}")
    return lines


def explain_twin(report: dict, case_id: str, table: dict, twin_path: pathlib.Path | None
                 ) -> str | None:
    """Add the twin's comparison to a DLL's report when its case has a twin (dll-explain.md 6);
    say why when the twin it was given cannot be read."""
    cases = ledger_cases(table)
    twin_id = twin_case(case_id, cases)
    if twin_id is None:
        return None if twin_path is None else f"{case_id} has no Linux twin to compare with"
    path = twin_path if twin_path is not None else explain_path(twin_id)
    twin = None
    source = ""
    if path.is_file():
        try:
            twin = twin_from_report(json.loads(path.read_text(encoding="utf-8")))
        except (OSError, ValueError):
            twin = None
        source = f"its explain report {path}"
    if twin is None and twin_path is not None:
        return f"{twin_path} is no explain report of {twin_id} that reads"
    if twin is None:
        rows = cases.get(twin_id)
        twin = twin_from_rows(rows if isinstance(rows, dict) else {})
        dates = sorted({str(row.get("date")) for row in twin.values()})
        source = f"its rows of {LEDGER.relative_to(ROOT)} ({', '.join(dates)})"
    areas = {area: sides["wz"] for area, sides in report["areas"].items()}
    entry: dict = {"case": twin_id, "source": source, "areas": twin_comparison(areas, twin),
                   "text": None, "text_date": None}
    row = ceiling_rows(load_ceiling()).get(twin_id)
    reading = row.get("reading") if isinstance(row, dict) else None
    if isinstance(reading, dict) and type(reading.get("wz_text")) is int:
        functions = sum(side["bytes"] for side in areas.values())
        entry["text"] = twin_text_split(report["text"], functions, reading["wz_text"],
                                        sum(t["bytes"] for t in twin.values()))
        entry["text_date"] = reading.get("date")
    report["twin"] = entry
    return None


def cmd_explain_dll(case_id: str, dll: pathlib.Path, pdb: pathlib.Path | None,
                    twin_path: pathlib.Path | None) -> int:
    """--explain --dll: read a Windows DLL and its PDB by area under the ledger's rules, print what
    holds each area and the parts of its text, compare it with its Linux twin when its case has
    one, and keep the report as JSON (dll-explain.md 7). It grades nothing."""
    cases = dll_cases()
    if case_id not in cases:
        print(f"  size-ledger: {case_id} is no Windows case: {', '.join(sorted(cases))}",
              file=sys.stderr)
        return 2
    table = load_ledger()
    blocking = rule_findings(table, pico_case_ids())
    for finding in blocking:
        print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
    if blocking or not isinstance(table, dict):
        return 1
    pdb_file = pdb if pdb is not None else dll.with_suffix(".pdb")
    try:
        image = dll.read_bytes()
        read = read_dll(image, pdb_file.read_bytes())
    except (OSError, pdb_facts.PdbError, pico_windows_package.Refusal) as e:
        print(f"  size-ledger FAIL: {case_id}: {dll} and {pdb_file} do not read as a DLL and its "
              f"PDB: {e}", file=sys.stderr)
        return 1
    refused = dll_machine_finding(case_id, read.machine)
    if refused is not None:
        print(f"  size-ledger FAIL: {refused}", file=sys.stderr)
        return 1
    counted = count_dll(read, table)
    today = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    report = dll_report(case_id, dll.name, pdb_file.name, read.machine, today, area_ids(table),
                        counted, read.shown, pico_windows_package.pe_sizes(image)["text"],
                        dll_bridge(image, read, counted.bodies))
    if report["bridge"]["total"] != report["text"]:
        print(f"  size-ledger FAIL: {case_id}: its parts add up to {report['bridge']['total']} B "
              f"and its text is {report['text']} B", file=sys.stderr)
        return 1
    twin_refused = explain_twin(report, case_id, table, twin_path)
    if twin_refused is not None:
        print(f"  size-ledger FAIL: {twin_refused}", file=sys.stderr)
        return 1
    path = explain_path(case_id)
    try:
        previous = write_explain(report, path)
    except OSError as e:
        print(f"  size-ledger FAIL: the explanation could not be kept at {path}: {e}",
              file=sys.stderr)
        return 1
    for line in dll_lines(report, previous):
        print(line)
    kept = (f", the one it replaced at {path.with_suffix('.previous.json')}"
            if previous is not None else "")
    print(f"  size-ledger: every row of these lists is at {path}{kept}")
    return 0


# ── one feature at a time: --per-feature ────────────────────────────────────────────────────────


#: The selectors a build of the pico ABI holds one of (`crates/wz-capi-pico/src/lib.rs`, its
#: `compile_error!`s): a step whose feature turns one on drops each feature of the chain its row
#: names, so the chain from a base of one arm reaches a case of the other.
EXCLUSIVE_SELECTORS: dict[str, frozenset[str]] = {
    "single-thread": frozenset({"multi-thread"}),
    "multi-thread": frozenset({"single-thread"}),
}


def feature_steps(start: list[str], target: list[str], enabled: Callable[[list[str]], set[str]]
                  ) -> tuple[list[tuple[str, list[str]]], list[str]]:
    """The chain from the features `start` to those of `target`: each feature of `target`, in
    its order, that the features before it do not already turn on (`enabled`, cargo's resolution
    of a list), with the list its step builds (`start` and every feature added up to it, less
    those a selector it turns on excludes, `EXCLUSIVE_SELECTORS`); and the features `start` turns
    on that `target` does not and no step dropped, which every step keeps."""
    current = list(start)
    steps: list[tuple[str, list[str]]] = []
    for feature in target:
        if feature in enabled(current):
            continue
        refused = set().union(*(EXCLUSIVE_SELECTORS.get(on, frozenset())
                                for on in enabled([feature])))
        current = [*(f for f in current if f not in refused), feature]
        steps.append((feature, current))
    goal, still = enabled(target), enabled(current)
    return steps, sorted(f for f in enabled(start) if f not in goal and f in still)


def step_id(base_id: str, features: list[str]) -> str:
    """The id of the step of `base_id`'s chain that builds `features`, in their order: the base,
    the count of the features and the first `STEP_DIGEST_CHARS` hexadecimal digits of the SHA-256
    of the list, one feature a line. Two lists differ in it, and its length does not grow with
    the chain."""
    digest = hashlib.sha256("\n".join(features).encode("utf-8")).hexdigest()[:STEP_DIGEST_CHARS]
    return f"{base_id}+{len(features)}-{digest}"


def side_bytes(tallied: Tally, areas: list[str]) -> dict[str, int]:
    """One side's bytes by area, with its unclassified and its unattributed bytes apart: together
    every byte of its text (`Tally.total`), so what a step adds sums to what it adds in all."""
    out = {area: tallied.by_area[area] for area in areas}
    out[UNCLASSIFIED_AREA] = tallied.unclassified_bytes
    out[UNATTRIBUTED_AREA] = tallied.unattributed_bytes
    return out


def added_bytes(before: Mapping[str, int], after: Mapping[str, int]) -> dict[str, int]:
    """What a step added to each area of one side, negative where it took bytes away."""
    return {key: after[key] - before.get(key, 0) for key in after}


def switch_moves(before: Mapping[str, int], after: Mapping[str, int]) -> list[str]:
    """The zenoh-pico switches a step's reference sets otherwise than the step's before it."""
    return [f"{name} {before.get(name)}->{after[name]}" for name in sorted(after)
            if before.get(name) != after[name]]


@dataclass(frozen=True)
class Step:
    """One build of a chain: the feature it adds (None for the base), the features it builds,
    what else that feature turns on, the switches its zenoh-pico reference is built with, and
    each side's bytes (`side_bytes`)."""
    feature: str | None
    features: tuple[str, ...]
    turns_on: tuple[str, ...]
    switches: Mapping[str, int]
    wz: Mapping[str, int]
    pico: Mapping[str, int]
    #: The features of the step before it this step's selector excludes (`EXCLUSIVE_SELECTORS`).
    drops: tuple[str, ...] = ()


def per_feature_report(case_id: str, base_id: str, pin: str, toolchain: str, date: str,
                       kept: list[str], steps: list[Step]) -> dict:
    """The chain from `base_id` to `case_id` as JSON, `steps[0]` the base: each step's bytes,
    what it added on each side by area, wz's addition over zenoh-pico's (`excess`), and the
    switches of zenoh-pico it moved."""
    rows = []
    for before, step in zip(steps, steps[1:]):
        wz = added_bytes(before.wz, step.wz)
        pico = added_bytes(before.pico, step.pico)
        rows.append({"feature": step.feature, "features": list(step.features),
                     "turns_on": list(step.turns_on), "drops": list(step.drops),
                     "switches": switch_moves(before.switches, step.switches),
                     "wz": dict(step.wz), "pico": dict(step.pico), "wz_added": wz,
                     "pico_added": pico, "excess": {key: wz[key] - pico[key] for key in wz}})
    base = steps[0]
    return {"schema": PER_FEATURE_SCHEMA, "case": case_id, "base": base_id, "pin": pin,
            "toolchain": toolchain, "date": date, "kept": list(kept),
            "base_features": list(base.features), "base_wz": dict(base.wz),
            "base_pico": dict(base.pico), "steps": rows}


def ratio_text(wz: int, pico: int) -> str:
    return f"{wz / pico:.4f}" if pico else "-"


def per_feature_lines(report: dict, areas: list[str]) -> list[str]:
    """`report` (`per_feature_report`) as tables: each step's additions by area, then the
    features by how much more each costs wz than zenoh-pico, and the whole chain's ratio."""
    keys = [*areas, UNCLASSIFIED_AREA, UNATTRIBUTED_AREA]
    head = f"  size-ledger per-feature: {report['case']}"
    lines = [f"{head}: from {report['base']} ({', '.join(report['base_features'])}), one feature "
             f"at a time in the order the case names them, each step {report['base']}'s build "
             f"with the features before it and its own, against zenoh-pico {report['pin']} with "
             f"the switches those features answer ({report['toolchain']})"]
    if report["kept"]:
        lines.append(f"{head}: {report['base']} turns on {', '.join(report['kept'])}, which "
                     f"{report['case']} does not; every step keeps them")
    for n, step in enumerate(report["steps"], 1):
        wz, pico, excess = step["wz_added"], step["pico_added"], step["excess"]
        also = f", which turns on {', '.join(step['turns_on'])}" if step["turns_on"] else ""
        if step.get("drops"):
            also += f", dropping {', '.join(step['drops'])}, which it is refused beside"
        moved = (f"zenoh-pico {', '.join(step['switches'])}" if step["switches"]
                 else "zenoh-pico built as before: no switch of its answers it")
        lines.append(f"{head}: step {n} +{step['feature']}{also} ({moved}): "
                     f"wz {sum(wz.values()):+d} B, zenoh-pico {sum(pico.values()):+d} B, "
                     f"wz - zenoh-pico {sum(excess.values()):+d} B")
        lines.append(f"      {'area':<16} {'wz':>9} {'zenoh-pico':>11} {'wz - pico':>10}")
        lines += [f"      {key:<16} {wz[key]:>+9d} {pico[key]:>+11d} {excess[key]:>+10d}"
                  for key in keys if wz[key] or pico[key]]
    lines.append(f"{head}: the features by what each costs wz over what it costs zenoh-pico, "
                 f"most first:")
    lines.append(f"      {'feature':<24} {'wz':>9} {'zenoh-pico':>11} {'wz - pico':>10}  "
                 f"the areas it costs wz most over zenoh-pico in")
    for step in sorted(report["steps"], key=lambda s: (-sum(s["excess"].values()), s["feature"])):
        excess = step["excess"]
        top = sorted((key for key in keys if excess[key] > 0), key=lambda k: (-excess[k], k))
        where = ", ".join(f"{key} {excess[key]:+d}" for key in top[:3]) or "none"
        lines.append(f"      {step['feature']:<24} {sum(step['wz_added'].values()):>+9d} "
                     f"{sum(step['pico_added'].values()):>+11d} {sum(excess.values()):>+10d}  "
                     f"{where}")
    last = report["steps"][-1] if report["steps"] else None
    first_wz, first_pico = sum(report["base_wz"].values()), sum(report["base_pico"].values())
    end_wz = sum(last["wz"].values()) if last else first_wz
    end_pico = sum(last["pico"].values()) if last else first_pico
    lines.append(f"{head}: function bytes, wz against zenoh-pico: {first_wz} against "
                 f"{first_pico} ({ratio_text(first_wz, first_pico)}) at {report['base']}, "
                 f"{end_wz} against {end_pico} ({ratio_text(end_wz, end_pico)}) after the last "
                 f"step")
    return lines


def per_feature_path(case_id: str) -> pathlib.Path:
    return cost.TARGET / EXPLAIN_DIR / f"per-feature-{case_id}.json"


def cmd_per_feature(only: Iterable[str]) -> int:
    """Step from the ledger's base case to each case `only` names (every other case of the
    ledger when it names none) one feature at a time, and print and keep what each feature adds to
    each area on each side (`--per-feature`). It grades nothing: 0 when every step was read, 1
    when one could not be, 2 on a usage error or a host that cannot build."""
    table = load_ledger()
    blocking = rule_findings(table, pico_case_ids())
    for finding in blocking:
        print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
    if blocking or not isinstance(table, dict):
        return 1
    cases = ledger_cases(table)
    named = list(only)
    unknown = [case_id for case_id in named if case_id not in cases]
    if unknown:
        print(f"  size-ledger: no case of {LEDGER.relative_to(ROOT)}: {unknown}", file=sys.stderr)
        return 2
    base_id = table["base_case"]
    targets = [case_id for case_id in (named or list(cases)) if case_id != base_id]
    if not targets:
        print(f"  size-ledger: no case to step to from {base_id}, the ledger's base",
              file=sys.stderr)
        return 2
    by_id = {c.id: c for c in cost.CASES}
    base = by_id[base_id]
    manifest = wz_config.manifest_features(cost.CRATES / base.package / "Cargo.toml")

    def enabled(features: list[str]) -> set[str]:
        return wz_config.enabled_features(manifest, features)

    try:
        env, prefixes = cost.build_env()
        linker = cost.gnu_ld_version(env)
        cost.strip_tool()
        lists = {case_id: cost.feature_list(by_id[case_id]) for case_id in [base_id, *targets]}
    except (ValueError, RuntimeError) as e:
        print(f"  size-ledger: {e}", file=sys.stderr)
        return 2
    defaults = [case_id for case_id, listed in lists.items() if listed is None]
    if defaults:
        print(f"  size-ledger: {', '.join(defaults)} build their crate's default features, which "
              f"no chain of named features reaches", file=sys.stderr)
        return 2
    start = [f for f in lists[base_id].split(",") if f]
    decl = wz_config.load_decl()
    areas = area_ids(table)
    today = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    # Each build once a run, by the features it turns on: two chains through one set share it.
    measured: dict[frozenset[str], tuple[dict[str, int], dict[str, int], dict[str, int]]] = {}
    origin = {"pin": "", "toolchain": ""}
    print(f"  size-ledger per-feature: every library and zenoh-pico reference is linked by "
          f"{linker}")

    def measure(features: list[str]) -> tuple[dict[str, int], dict[str, int],
                                              dict[str, int]] | None:
        on = frozenset(enabled(features))
        if on not in measured:
            step = replace(base, id=step_id(base.id, features), features=",".join(features),
                           features_from=None)
            added = [f for f in features if f not in start]
            print(f"  size-ledger per-feature: reading {step.id} "
                  f"({'+' + ', +'.join(added) if added else 'the base'})")
            try:
                kept_list = cost.SHIPPED_TARGET / step.id / STEP_FEATURES
                kept_list.parent.mkdir(parents=True, exist_ok=True)
                kept_list.write_text("".join(f"{f}\n" for f in features), encoding="utf-8")
                # The steps build one after another, all in the base case's directory: one of
                # each step's own would build every dependency again for each step.
                read, refused = read_case(step, env, prefixes, cost.case_target(base),
                                          allocator=table.get("allocator"))
            except READ_ERRORS as e:
                print(f"  size-ledger FAIL: {step.id}: the build or its reference could not be "
                      f"read: {e}", file=sys.stderr)
                return None
            for finding in refused:
                print(f"  size-ledger FAIL: {finding}", file=sys.stderr)
            if read is None:
                return None
            counted = count_case(read, table, prefixes)
            origin.update(pin=read.pin, toolchain=read.toolchain)
            measured[on] = (wz_config.pico_reference(decl, set(on)), side_bytes(counted.wz, areas),
                            side_bytes(counted.pico, areas))
        return measured[on]

    rc = 0
    for case_id in targets:
        chain, kept = feature_steps(start, [f for f in lists[case_id].split(",") if f], enabled)
        steps: list[Step] = []
        before: set[str] = set()
        listed: list[str] = start
        for feature, features in [(None, start), *chain]:
            got = measure(features)
            if got is None:
                break
            on = enabled(features)
            also = tuple(sorted(on - before - {feature})) if feature is not None else ()
            drops = tuple(f for f in listed if f not in features)
            steps.append(Step(feature, tuple(features), also, *got, drops))
            before, listed = on, features
        if len(steps) != len(chain) + 1:
            rc = 1
            continue
        report = per_feature_report(case_id, base_id, origin["pin"], origin["toolchain"], today,
                                    kept, steps)
        path = per_feature_path(case_id)
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
        except OSError as e:
            print(f"  size-ledger FAIL: the chain of {case_id} could not be kept at {path}: {e}",
                  file=sys.stderr)
            rc = 1
        for line in per_feature_lines(report, areas):
            print(line)
        print(f"  size-ledger per-feature: {case_id}: every number of these tables is at {path}")
    return rc


# ── selftest ───────────────────────────────────────────────────────────────────────────────────

def _built_dll(sections: list[tuple[bytes, int, bytes, int]], guid: bytes, age: int,
               debug: tuple[int, int], machine: int = 0x8664, pdb_name: str = "t.pdb") -> bytes:
    """A DLL of `sections` (name, address, stored bytes, characteristics; each stored whole), its
    CodeView record naming `guid`, `age` and `pdb_name` written at offset debug[1] of section
    debug[0] right after the one entry of the debug directory, which its optional header points
    at; the selftest's input."""
    first = 112
    optional = bytearray(first + 16 * 8)
    optional[0:2] = (0x20B).to_bytes(2, "little")
    optional[2:4] = bytes((14, 0))
    optional[first - 4:first] = (16).to_bytes(4, "little")
    header = 0x40 + 4 + 20 + len(optional) + 40 * len(sections)
    placed: list[int] = []
    at = -(-header // 0x200) * 0x200
    for _, _, data, _ in sections:
        placed.append(at)
        at += -(-len(data) // 0x200) * 0x200
    index, offset = debug
    name, rva, data, flags = sections[index]
    found = CODEVIEW_RSDS + guid + age.to_bytes(4, "little") + pdb_name.encode() + b"\0"
    entry = struct.pack("<IIHHIIII", 0, 0, 0, 0, IMAGE_DEBUG_TYPE_CODEVIEW, len(found),
                        rva + offset + DEBUG_ENTRY, placed[index] + offset + DEBUG_ENTRY)
    data = data[:offset] + entry + found + data[offset + DEBUG_ENTRY + len(found):]
    sections = list(sections)
    sections[index] = (name, rva, data, flags)
    optional[first + 8 * DEBUG_DIRECTORY:first + 8 * DEBUG_DIRECTORY + 8] = struct.pack(
        "<II", rva + offset, DEBUG_ENTRY)
    image = bytearray(b"MZ" + b"\0" * 0x3E)
    image[0x3C:0x40] = (0x40).to_bytes(4, "little")
    image += (b"PE\0\0" + struct.pack("<HHIIIHH", machine, len(sections), 0, 0, 0, len(optional), 0)
              + bytes(optional))
    for (name, rva, data, flags), stored_at in zip(sections, placed):
        image += name.ljust(8, b"\0") + struct.pack("<IIIIIIHHI", len(data), rva, len(data),
                                                    stored_at, 0, 0, 0, 0, flags)
    for (_, _, data, _), stored_at in zip(sections, placed):
        image = image.ljust(stored_at, b"\0") + data
    return bytes(image)


def dll_selftest(expect: Callable[[str, bool], None]) -> None:
    """The arm "a Windows DLL by area" (dll-explain.md 10): the PDB reader, the placing of a DLL's
    bytes, its parts and its twin, on a DLL and a PDB built here."""
    pf = pdb_facts

    def refused(call: Callable[[], object]) -> bool:
        try:
            call()
        except (pf.PdbError, pico_windows_package.Refusal):
            return True
        return False

    # The binary annotations, opcode by opcode.
    def ranges(ops: list[tuple[int, ...]], file: int | None = 7, line: int = 1) -> list[tuple]:
        return [(r.start, r.end, r.file, r.line)
                for r in pf.site_ranges(pf.annotations(ops), file, line)]

    expect("a code offset opens a range at the inlinee's file and line, and a length ends it",
           ranges([(pf.BA_CHANGE_CODE_OFFSET, 0x10), (pf.BA_CHANGE_CODE_LENGTH, 0x10)])
           == [(0x10, 0x20, 7, 1)])
    expect("a range opened after another ends that one where it begins, with the line moved",
           ranges([(pf.BA_CHANGE_CODE_OFFSET, 0),
                   (pf.BA_CHANGE_CODE_OFFSET_AND_LINE_OFFSET, pf.signed_operand(1) << 4 | 4),
                   (pf.BA_CHANGE_CODE_LENGTH, 2)]) == [(0, 4, 7, 1), (4, 6, 7, 2)])
    expect("a length and an offset together open a range of that length, a file change moves the "
           "file and a line offset may be negative",
           ranges([(pf.BA_CHANGE_CODE_LENGTH_AND_CODE_OFFSET, 8, 0x20), (pf.BA_CHANGE_FILE, 16),
                   (pf.BA_CHANGE_LINE_OFFSET, pf.signed_operand(-1)),
                   (pf.BA_CHANGE_CODE_OFFSET, 0xC), (pf.BA_CHANGE_CODE_LENGTH, 3)])
           == [(0x20, 0x28, 7, 1), (0x2C, 0x2F, 16, 0)])
    expect("an absolute code offset moves without opening a range, and a column is passed over",
           ranges([(pf.BA_CODE_OFFSET, 0x40), (pf.BA_CHANGE_COLUMN_START, 5),
                   (pf.BA_CHANGE_CODE_OFFSET, 0), (pf.BA_CHANGE_CODE_LENGTH, 8)])
           == [(0x40, 0x48, 7, 1)])
    expect("a range that nothing ends is not kept", ranges([(pf.BA_CHANGE_CODE_OFFSET, 4)]) == [])
    expect("a zero opcode, the record's padding, ends the annotations",
           [(r.start, r.end) for r in pf.site_ranges(
               pf.annotations([(pf.BA_CHANGE_CODE_OFFSET, 0), (pf.BA_CHANGE_CODE_LENGTH, 2)])
               + b"\0\x03\x05", None, 0)] == [(0, 2)])
    expect("an opcode the format does not define is refused",
           refused(lambda: pf.site_ranges(bytes((14, 0)), None, 0)))
    expect("an operand cut short is refused",
           refused(lambda: pf.site_ranges(bytes((pf.BA_CHANGE_CODE_OFFSET,)), None, 0))
           and refused(lambda: pf.site_ranges(bytes((pf.BA_CHANGE_CODE_OFFSET, 0x81)), None, 0)))
    expect("a number that begins with a byte no length encodes is refused",
           refused(lambda: pf.site_ranges(bytes((pf.BA_CHANGE_CODE_OFFSET, 0xE0)), None, 0)))
    expect("each width of a compressed number reads back",
           all(pf.site_ranges(pf.annotations([(pf.BA_CHANGE_CODE_OFFSET, v),
                                              (pf.BA_CHANGE_CODE_LENGTH, 1)]), None, 0)[0].start
               == v for v in (0, 0x7F, 0x80, 0x3FFF, 0x4000, 0x1FFFFFFF)))

    # The container.
    multi = pf.msf_file([b"", b"x" * 1000, None, b"y" * 512])
    expect("streams are read across blocks, a nil stream is empty, and one of a block exactly",
           pf.msf_streams(multi) == [b"", b"x" * 1000, b"", b"y" * 512])
    expect("bytes that are no MSF container are refused",
           refused(lambda: pf.msf_streams(b"Microsoft C/C++ MSF 2.00" + bytes(600))))
    expect("a container shorter than the blocks its superblock counts is refused",
           refused(lambda: pf.msf_streams(multi[:-512])))

    # The DLL: three sections the rows count (code, read-only data, the unwind table), one they
    # do not (written data) and one dropped once loaded (relocations).
    guid = bytes(range(16))
    nop, fill = b"\x90", bytes((INT3,))
    text = (nop * 0x40 + fill * 0x10 + nop * 0x20 + b"\0" * 4 + b"\xff\x25\x11\x22\x33\x44"
            + fill * 6 + nop * 8 + fill * 8)
    rdata = bytes(range(0x50)) + bytes(DEBUG_ENTRY + 24 + len("t.pdb") + 1)
    sections = [(b".text", 0x1000, text, 0x60000020), (b".rdata", 0x2000, rdata, 0x40000040),
                (b".pdata", 0x3000, b"\1" * 24, 0x40000040), (b".data", 0x4000, b"\0" * 16, 0xC0000040),
                (b".reloc", 0x5000, b"\0" * 8, 0x42000040)]
    image = _built_dll(sections, guid, 3, (1, 0x50))
    tx = "C:\\w\\crates\\wz-session-core\\src\\tx_buf.rs"
    ptr = "/rustc/0123abcd\\library\\core\\src\\ptr\\mod.rs"
    matcher = "C:\\w\\crates\\wz-keyexpr-match\\src\\lib.rs"
    vec = ("C:\\Users\\u\\.cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\heapless-0.8.0"
           "\\src\\vec.rs")
    put = "C:\\w\\crates\\wz-capi-pico\\src\\put.rs"
    end_site = pf.record(pf.S_INLINESITE_END, b"")
    end = pf.record(pf.S_END, b"")
    linker = pf.ModuleSpec("* Linker *", symbols=(
        pf.section_record(1, 0x1000, len(text), 0x60000020, ".text"),
        pf.group_record(1, 0, len(text), 0x60000020, ".text$mn"),
        pf.section_record(2, 0x2000, len(rdata), 0x40000040, ".rdata"),
        pf.group_record(2, 0, 0x20, 0x40000040, ".rdata"),
        pf.group_record(2, 0x20, 0x10, 0x40000040, ".xdata"),
        pf.group_record(2, 0x30, 0x10, 0x40000040, ".edata"),
        pf.group_record(2, 0x40, 8, 0xC0000040, ".idata$5"),
        pf.section_record(3, 0x3000, 24, 0x40000040, ".pdata"),
        pf.group_record(3, 0, 24, 0x40000040, ".pdata")))
    code = pf.ModuleSpec("wz", files=(tx, ptr, matcher, vec, put), symbols=(
        pf.procedure_record(1, 0, 0x40, "wz_session_core::tx_buf::impl$3::write_wire<u8>"),
        pf.site_record(0x1001, [(pf.BA_CHANGE_CODE_OFFSET, 0x10), (pf.BA_CHANGE_CODE_LENGTH, 0x10)]),
        pf.site_record(0x1002, [(pf.BA_CHANGE_CODE_OFFSET, 0x18), (pf.BA_CHANGE_CODE_LENGTH, 4)]),
        end_site, end_site,
        pf.site_record(0x1003, [(pf.BA_CHANGE_CODE_LENGTH_AND_CODE_OFFSET, 8, 0x20),
                                (pf.BA_CHANGE_FILE, pf.built_file_id(0)),
                                (pf.BA_CHANGE_CODE_OFFSET_AND_LINE_OFFSET,
                                 pf.signed_operand(2) << 4 | 8),
                                (pf.BA_CHANGE_CODE_LENGTH, 4)], kind=pf.S_INLINESITE2),
        end_site, end,
        pf.procedure_record(1, 0x50, 0x20, "wz_capi_pico::put::z_put", kind=pf.S_GPROC32_ID),
        pf.record(pf.S_PROC_ID_END, b"")),
        lines=((1, 0, 0x40, ((0, 0, 10), (0x30, 0, 0))), (1, 0x50, 0x20, ((0, 4, 3),))),
        inlinees=((0x1001, 2, 5), (0x1002, 1, 100), (0x1003, 3, 7)))
    # A function the linker folded into z_put: its record is read second, and its rows (of
    # tx_buf.rs) are no row of the body's.
    folded = pf.ModuleSpec("folded", files=(tx,), symbols=(
        pf.procedure_record(1, 0x50, 0x20, "wz_capi_pico::put::z_put_alias"), end),
        lines=((1, 0x50, 0x20, ((0, 0, 1),)),))
    publics = (pf.public_record(1, 0x50, "z_put"), pf.public_record(1, 0x80, "__chkstk"),
               pf.public_record(2, 0x10, "a_constant"))
    pdb = pf.build_test_pdb(guid, 3, 0x8664, [linker, code, folded], publics)

    facts = pf.read_pdb(pdb)
    module = facts.modules[1]
    write_wire = module.procedures[0]
    expect("the PDB's GUID, age, machine, modules and publics read back",
           (facts.guid, facts.age, facts.machine) == (guid, 3, 0x8664)
           and [m.name for m in facts.modules] == ["* Linker *", "wz", "folded"]
           and [(p.segment, p.offset, p.name) for p in facts.publics]
           == [(1, 0x50, "z_put"), (1, 0x80, "__chkstk"), (2, 0x10, "a_constant")])
    expect("a procedure's sites keep their depth and parent, and a site's ranges start from its "
           "inlinee's declared file and line",
           [(s.parent, s.depth, s.inlinee) for s in write_wire.sites]
           == [(-1, 1, 0x1001), (0, 2, 0x1002), (-1, 1, 0x1003)]
           and [(r.start, r.end, r.file, r.line) for r in write_wire.sites[2].ranges]
           == [(0x20, 0x28, pf.built_file_id(3), 7), (0x28, 0x2C, pf.built_file_id(0), 9)])
    expect("an ID procedure closed by its own end record reads as a procedure",
           [(p.offset, p.size, p.name) for p in module.procedures]
           == [(0, 0x40, "wz_session_core::tx_buf::impl$3::write_wire<u8>"),
               (0x50, 0x20, "wz_capi_pico::put::z_put")])
    expect("a line block's rows and a module's files read back, by the file's checksum entry",
           [(r.offset, r.file, r.line) for r in module.lines[(1, 0)].rows]
           == [(0, 0, 10), (0x30, 0, 0)]
           and module.files[pf.built_file_id(4)] == put
           and module.inlinees[0x1003] == (pf.built_file_id(3), 7))
    expect("the linker's sections and groups read back",
           [(s.number, s.rva, s.name) for s in facts.modules[0].sections]
           == [(1, 0x1000, ".text"), (2, 0x2000, ".rdata"), (3, 0x3000, ".pdata")]
           and [(g.segment, g.offset, g.size, g.name) for g in facts.modules[0].groups][1:3]
           == [(2, 0, 0x20, ".rdata"), (2, 0x20, 0x10, ".xdata")])
    expect("a scope left open at a module's end is refused",
           refused(lambda: pf.read_pdb(pf.build_test_pdb(guid, 3, 0x8664, [pf.ModuleSpec(
               "open", symbols=(pf.procedure_record(1, 0, 4, "f"),))]))))
    expect("a scope closed that was never opened is refused",
           refused(lambda: pf.read_pdb(pf.build_test_pdb(guid, 3, 0x8664, [pf.ModuleSpec(
               "closed", symbols=(end,))]))))

    # The data records and the section contributions: an object of a library whose function holds
    # a static and which puts two runs into .rdata, an import module with no symbol stream, and a
    # lone object. No public names the statics.
    obj, rlib = "C:\\w\\target\\wz_x.o", "C:\\w\\target\\libwz_x.rlib"
    lib_object = pf.ModuleSpec(obj, object_file=rlib, symbols=(
        pf.data_record(2, 0x40, "wz_x::TABLE", 0x1004),
        pf.procedure_record(1, 0x10, 8, "wz_x::f", kind=pf.S_LPROC32),
        pf.data_record(3, 8, "wz_x::f::COUNT", kind=pf.S_LDATA32), end),
        contributions=((2, 0x60, 4, 0x40000040), (1, 0x10, 8, 0x60000020),
                       (2, 0x40, 0x10, 0x40000040), (3, 8, 4, 0xC0000040)))
    imports = pf.ModuleSpec("Import:KERNEL32.dll", object_file="C:\\k\\kernel32.lib",
                            streamless=True, contributions=((2, 0x50, 8, 0xC0000040),))
    lone = pf.ModuleSpec("wz_y.o", object_file="wz_y.o", contributions=((1, 0, 0x10, 0x60000020),))
    held = pf.read_pdb(pf.build_test_pdb(guid, 3, 0x8664, [lib_object, imports, lone]))
    expect("a module's data records read back, a function's static among them, beside its "
           "procedure, with no public for either",
           [(d.segment, d.offset, d.type, d.name, d.is_global) for d in held.modules[0].data]
           == [(2, 0x40, 0x1004, "wz_x::TABLE", True), (3, 8, 0, "wz_x::f::COUNT", False)]
           and [(p.offset, p.size, p.name) for p in held.modules[0].procedures]
           == [(0x10, 8, "wz_x::f")]
           and held.publics == () and held.modules[1].data == ())
    expect("a module's object or library file reads back, and a module of no stream is no module",
           [(m.name, m.object_file) for m in held.modules] == [(obj, rlib), ("wz_y.o", "wz_y.o")]
           and [(m.name, m.object_file) for m in facts.modules][0] == ("* Linker *", ""))
    by_place = [(c.segment, c.offset, c.size, c.characteristics, c.module, c.module_name,
                 c.object_file) for c in held.contributions]
    expect("each section contribution reads back with its module's index, name and file, a module "
           "of no stream named too",
           by_place == [(1, 0, 0x10, 0x60000020, 2, "wz_y.o", "wz_y.o"),
                        (1, 0x10, 8, 0x60000020, 0, obj, rlib),
                        (2, 0x40, 0x10, 0x40000040, 0, obj, rlib),
                        (2, 0x50, 8, 0xC0000040, 1, "Import:KERNEL32.dll", "C:\\k\\kernel32.lib"),
                        (2, 0x60, 4, 0x40000040, 0, obj, rlib),
                        (3, 8, 4, 0xC0000040, 0, obj, rlib)])
    expect("a module's several contributions to one section are each kept, so its bytes there sum",
           [(c.offset, c.size) for c in held.contributions if (c.module, c.segment) == (0, 2)]
           == [(0x40, 0x10), (0x60, 4)]
           and sum(c.size for c in held.contributions if (c.module, c.segment) == (0, 2)) == 0x14)
    expect("the second version of the substream, an entry of 32 bytes, reads the same",
           pf.read_pdb(pf.build_test_pdb(guid, 3, 0x8664, [lib_object, imports, lone],
                                         contribution_version=pf.SECTION_CONTRIBUTIONS_V2)
                       ).contributions == held.contributions)
    expect("a PDB whose modules state no contribution has none, and its other facts are unmoved",
           facts.contributions == ()
           and pf.build_test_pdb(guid, 3, 0x8664, [linker, code, folded], publics) == pdb)
    marked = pf.ModuleSpec("m.o", contributions=((1, 0x13572468, 0x2468ACE0, 0x0BADC0DE),))
    one = pf.build_test_pdb(guid, 3, 0x8664, [marked])
    entry_at = one.index(struct.pack("<III", 0x13572468, 0x2468ACE0, 0x0BADC0DE))
    version_at = one.index(struct.pack("<I", pf.SECTION_CONTRIBUTIONS_V60))

    def patched(at: int, value: bytes) -> bytes:
        return one[:at] + value + one[at + len(value):]

    expect("a contribution that names a module past the module list is refused",
           pf.read_pdb(one).contributions[0].module_name == "m.o"
           and refused(lambda: pf.read_pdb(patched(entry_at + 12, struct.pack("<H", 1)))))
    expect("a substream of a version the format does not define is refused",
           refused(lambda: pf.read_pdb(patched(version_at, struct.pack("<I", 0x1234)))))
    expect("a substream that ends inside an entry is refused",
           refused(lambda: pf.read_pdb(patched(version_at,
                                               struct.pack("<I", pf.SECTION_CONTRIBUTIONS_V2)))))
    expect("a data record that ends before its name is refused",
           refused(lambda: pf.read_pdb(pf.build_test_pdb(guid, 3, 0x8664, [pf.ModuleSpec(
               "short", symbols=(pf.record(pf.S_GDATA32, bytes(6)),))]))))

    # The names and the paths.
    expect("a debugger's name owns its path without generic arguments and nameless segments",
           codeview_owner("wz_session_core::tx_buf::impl$3::write_wire<wz_x::Y<u8> >")
           == ("wz_session_core::tx_buf::write_wire",)
           and codeview_owner("wz_x::m::f::closure$0") == ("wz_x::m::f",)
           and codeview_owner("core::ptr::drop_in_place<wz_x::Y>") == ("core::ptr::drop_in_place",))
    expect("a method of an enum is read through the debugger's wrapper of its type",
           codeview_owner("enum2$<wz_session_core::sn::Sn>::next")
           == ("wz_session_core::sn::Sn::next",))
    expect("a name of one segment, and one that is no path, own nothing",
           codeview_owner("memcpy") == () and codeview_owner("tuple$<u8,u8>::f") == ())
    shim = "_RNvCs9hJ03s5DiqP_7___rustc35___rust_no_alloc_shim_is_unstable_v2"
    expect("a v0 public is read by the v0 reader, with or without x86's leading underscore",
           public_owners(shim) == ("__rustc::__rust_no_alloc_shim_is_unstable_v2",)
           and public_owners("_" + shim) == public_owners(shim)
           and public_owners("z_put") == () and public_owners("_z_put") == ())
    expect("a PDB's path reads with / and .. resolved",
           pdb_path("C:\\w\\crates\\x\\..\\y\\src\\a.rs") == "C:/w/crates/y/src/a.rs"
           and pdb_path(ptr) == "/rustc/0123abcd/library/core/src/ptr/mod.rs"
           and language_runtime_file(pdb_path(ptr)))
    expect("a registry crate's file is read from its path when no manifest is at hand",
           registry_owner(pdb_path(vec)) == "heapless::vec"
           and registry_owner("C:/c/registry/src/i/foo-bar-1.2.3/src/lib.rs") == "foo_bar"
           and registry_owner("C:/w/crates/wz-x/src/a.rs") is None)
    roots = binary_roots([pdb_path(tx), pdb_path(vec), pdb_path(ptr)], ROOT,
                         pathlib.Path("/no/cargo"))
    expect("the checkout and the cargo home a DLL names are found from its paths",
           roots == [("C:/w", ROOT), ("C:/Users/u/.cargo", pathlib.Path("/no/cargo"))])

    # Reading the DLL.
    read = read_dll(image, pdb)
    expect("a PDB of another build is refused, by its GUID and by its age",
           refused(lambda: read_dll(image, pf.build_test_pdb(bytes(16), 3, 0x8664, [code])))
           and refused(lambda: read_dll(image, pf.build_test_pdb(guid, 4, 0x8664, [code]))))
    directory = 0x40 + 4 + 20 + 112 + 8 * DEBUG_DIRECTORY
    expect("a DLL whose debug directory names no PDB is refused",
           refused(lambda: dll_codeview(image[:directory] + bytes(8) + image[directory + 8:])))
    by_address = {}
    for symbol in read.symbols:
        by_address.setdefault(symbol.address, set()).add((symbol.name, symbol.size))
    expect("one body per address at its largest size, a folded record's name beside it, and a "
           "public alone sized to its section's end less the fill",
           by_address == {0x1000: {("wz_session_core::tx_buf::impl$3::write_wire<u8>", 0x40)},
                          0x1050: {("wz_capi_pico::put::z_put", 0x20),
                                   ("wz_capi_pico::put::z_put_alias", 0x20), ("z_put", 0x20)},
                          0x1080: {("__chkstk", 8)}}
           and read.recorded == frozenset((0x1000, 0x1050)))
    expect("a public is shown by the debugger's name of its body's first record",
           read.shown["z_put"] == "wz_capi_pico::put::z_put"
           and read.shown["wz_capi_pico::put::z_put_alias"] == "wz_capi_pico::put::z_put")
    placed = [(s.start, s.end, s.source, s.inlined, s.framed) for s in read.spans
              if s.start < 0x1040]
    expect("each byte goes to its innermost site's file, a runtime file inlined to its caller's, "
           "and a line 0 to its function's file",
           placed == [(0x1000, 0x1010, pdb_path(tx), None, False),
                      (0x1010, 0x1018, pdb_path(matcher), None, False),
                      (0x1018, 0x101C, pdb_path(matcher), pdb_path(ptr), False),
                      (0x101C, 0x1020, pdb_path(matcher), None, False),
                      (0x1020, 0x1028, pdb_path(vec), None, False),
                      (0x1028, 0x102C, pdb_path(tx), None, False),
                      (0x102C, 0x1030, pdb_path(tx), None, False),
                      (0x1030, 0x1040, pdb_path(tx), None, True)])
    expect("a folded body's lines are its first record's",
           [(s.start, s.end, s.source) for s in read.spans if 0x1050 <= s.start < 0x1070]
           == [(0x1050, 0x1070, pdb_path(put))])

    # By area, under rules of the test's own, so the arm holds the reading and not the ledger's.
    table = {"areas": [{"id": a} for a in ("transport", "keyexpr", "doors", "language")],
             "rules": {"wz": {"names": {"^_?z[a-z]?_": "doors"},
                              "owners": {"wz_session_core": "transport",
                                         "wz_keyexpr_match": "keyexpr",
                                         "wz_capi_pico": "doors", "heapless": "language"}},
                       "pico": {"names": {}, "owners": {}}}}
    counted = count_dll(read, table, cargo_home=pathlib.Path("/no/cargo"))
    expect("the DLL's bytes by area: the frames rule, a name rule over its own file, a folded "
           "record left out, and a public alone unattributed",
           counted.tallied.by_area == {"transport": 40, "keyexpr": 16, "doors": 32, "language": 8}
           and counted.tallied.unattributed == [(8, ("__chkstk",))]
           and counted.tallied.total == 104)
    expect("the owners of the files are read from the checkout and from a registry path",
           counted.sources[pdb_path(tx)] == ("wz_session_core::tx_buf", BY_PATH)
           and counted.sources[pdb_path(vec)] == ("heapless::vec", BY_PATH))
    bridge = dll_bridge(image, read, counted.bodies)
    expect("the text by part adds up to the text the Windows rows read",
           bridge["kinds"] == {BRIDGE_FUNCTIONS: 96, BRIDGE_UNRECORDED: 8, BRIDGE_INT3: 30,
                               BRIDGE_ZERO: 4, BRIDGE_OTHER_CODE: 6, BRIDGE_UNWIND_TABLE: 24,
                               BRIDGE_UNWIND_RECORDS: 16, BRIDGE_IMPORTS: 8, BRIDGE_EXPORTS: 16,
                               BRIDGE_DATA: 32, BRIDGE_OUTSIDE: len(rdata) - 0x48}
           and bridge["total"] == pico_windows_package.pe_sizes(image)["text"] == 306)
    report = dll_report("pico-api-windows-x64", "t.dll", "t.pdb", read.machine, "2026-11-28",
                        area_ids(table), counted, read.shown, 306, bridge)
    expect("the report lists every area and the unattributed bytes, and reads back as JSON",
           list(report["areas"]) == ["transport", "keyexpr", "doors", "language",
                                     UNATTRIBUTED_AREA]
           and report["areas"]["keyexpr"]["wz"]["inlined"] == 4
           and report["areas"]["transport"]["wz"]["framed"] == 16
           and json.loads(json.dumps(report)) == report
           and any(line.endswith("keyexpr: 16 B in 1 bodies, 0 B by symbol (+16)")
                   for line in dll_lines(report, None)))

    # The case and the twin.
    expect("a DLL of the other width than its case's is refused, and one of its width is not",
           dll_machine_finding("pico-api-windows-x86", 0x8664) is not None
           and dll_machine_finding("pico-api-windows-x64", 0x8664) is None)
    ledger_ids = list(ledger_cases(load_ledger()))
    expect("the like-for-like DLL's twin is the ledger case of its profile, and the all-doors DLL "
           "and a door's row have none",
           twin_case("pico-api-windows-x64", ledger_ids) == "pico-api-coop-nostd"
           and twin_case("pico-api-windows-x86", ledger_ids) == "pico-api-coop-nostd"
           and twin_case("pico-release-windows-x64", ledger_ids) is None
           and twin_case("pico-api-windows-x64-with-time-base", ledger_ids) is None
           and twin_case("pico-api-windows-x64", []) is None)
    twin = twin_from_report({"areas": {"transport": {"wz": {"bytes": 30, "owners": [
        {"owner": "wz_session_core::tx_buf", "bytes": 25},
        {"owner": "wz_session_core::sn", "bytes": 5}]}, "pico": {}}}})
    compared = twin_comparison({a: s["wz"] for a, s in report["areas"].items()}, twin or {})
    expect("the excess by area and, from a report, by owner, the largest first",
           compared["transport"]["excess"] == 10
           and [(r["owner"], r["excess"]) for r in compared["transport"]["owners"]]
           == [("wz_session_core::tx_buf", 15), ("wz_session_core::sn", -5)]
           and compared["keyexpr"] == {"dll": 16, "twin": 0, "excess": 16})
    expect("the committed rows give area totals alone, and a DLL's report is no twin",
           twin_from_rows({"transport": {"reading": {"wz_text": 30, "date": "d"}},
                           "codec": {"verdict": "win"}}) == {"transport": {"bytes": 30, "date": "d"}}
           and "owners" not in twin_comparison({}, {"transport": {"bytes": 30}})["transport"]
           and twin_from_report(report) is None)
    expect("the text's excess splits into the functions' and the rest's",
           twin_text_split(306, 104, 250, 90)
           == {"dll_text": 306, "twin_text": 250, "excess": 56, "functions": 14, "rest": 42})


_SELFTEST_C = """\
/* a comment with a body { in it } */
#include <stddef.h>
#define _Z_MAKE(x) static int x##_made(void) { return 0; }
static const char *_z_text = "{ not a body }";
int _z_plain(int a, char *b) {
    return a;
}
z_result_t _z_multi(const void *zs,
                    int (*cb)(void *)) {
    if (zs) { return 0; }
    return 1;
}
static inline void _z_inline(void) { }
void _z_declared(void);
__attribute__((unused)) static void _z_attributed(void) {
}
#if A
int _z_twice(void) {
#else
int _z_twice(void) {
#endif
    return 0;
}
typedef struct {
    int x;
} _z_type_t;
static const int _z_table[] = {1, 2};
    int _z_indented(void) { return 0; }
char _z_quote(void) { return '{'; }
"""


# The sources of the self test's crate `wz-x`: an `include!` written out in its `mod` block past
# a brace in a comment and in a character literal, a mention of a file in a comment, and a macro
# that pairs each module with its file.
INCLUDING_ROOT = """//! include!("/../../out/wz-x/nothing.rs") in a comment brings nothing in.
pub mod machine {
    // a "}" in a comment
    const BRACE: char = '}';
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/wz-x", "/machine_sm.rs"));
}
macro_rules! group {
    ([ $( ($name:ident, $file:literal) ),+ ]) => {
        $( pub mod $name {
            include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/wz-x/", $file));
        } )+
    };
}
group!([(frame, "frame_body.rs")]);
pub mod keys;
"""
# A macro whose arm declares `mod $name` and includes the file `stringify!($name)` names.
INCLUDING_KEYS = """mod generated {
    macro_rules! generated {
        ($($name:ident),* $(,)?) => {
            $(
                pub(super) mod $name {
                    include!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../out/wz-x/",
                        stringify!($name),
                        ".rs"
                    ));
                }
            )*
        };
    }
    generated!(key_shape, key_walk);
}
"""


def cmd_selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  size-ledger selftest FAIL: {name}", file=sys.stderr)

    def owner(symbol: str) -> tuple[str, ...] | None:
        try:
            return v0_owner(symbol)
        except ManglingError:
            return None

    def _raises(call: Callable[[], object]) -> bool:
        try:
            call()
        except DwarfError:
            return True
        return False

    # The v0 reader, on names read from the package library of the case.
    expect("an item's owner is its path",
           owner("_RNvNtCs4aQLcTZGdSB_15wz_session_core16handshake_encode17encode_keep_alive")
           == ("wz_session_core", "handshake_encode", "encode_keep_alive"))
    expect("a trait impl's owner is the module that wrote the impl, through a back-reference",
           owner("_RNvXs0_NtCs4aQLcTZGdSB_15wz_session_core4sinkNtB5_11PlainSampleNtB5_"
                 "10SampleView4kind") == ("wz_session_core", "sink", "kind"))
    expect("an impl for another crate's type is the impl's module's, not the type's crate's",
           owner("_RNvXs4_NtCs6cZY5cGSJiU_15wz_runtime_coop13session_driveINtNtCs40k4W9msRzi_"
                 "5alloc2rc2RcINtNtB7_8ip_stack8IpDriverNtNtCsgbwRwihG2QS_16wz_runtime_posix3net"
                 "14PosixUdpSocketNtNtB1Q_6stream14PosixTcpSocketNtNtB7_11stream_link8NoStream"
                 "NtNtB7_12link_storage8RxBufferNtB3G_8TxBufferEENtB5_19SessionDatagramLink"
                 "11keeps_inputCsh5MnEZfGlYB_12wz_capi_pico")
           == ("wz_runtime_coop", "session_drive", "keeps_input"))
    expect("a trait item with no impl (a default method) is the trait's",
           owner("_RNvYINtNtCs6cZY5cGSJiU_15wz_runtime_coop8ip_stack8IpDriverNtNtCsgbwRwihG2QS_"
                 "16wz_runtime_posix3net14PosixUdpSocketNtNtBY_6stream14PosixTcpSocketNtNtB7_"
                 "11stream_link8NoStreamNtNtB7_12link_storage8RxBufferNtB2N_8TxBufferENtNtCs4aQ"
                 "LcTZGdSB_15wz_session_core4link15BoxedLinkDriver14shape_tx_queueCsh5MnEZfGlYB_"
                 "12wz_capi_pico")
           == ("wz_session_core", "link", "BoxedLinkDriver", "shape_tx_queue"))
    expect("a generic function is its own path's, whatever its arguments",
           owner("_RINvNtCs6cZY5cGSJiU_15wz_runtime_coop8executor11drop_erasedNtNtCs4aQLcTZGdSB_"
                 "15wz_session_core11driver_loop13DriverOutcomeECsh5MnEZfGlYB_12wz_capi_pico")
           == ("wz_runtime_coop", "executor", "drop_erased"))
    expect("drop glue is core's, whatever type it drops",
           owner("_RINvNtCscI6d9CVNmLh_4core3ptr9drop_glueNtNtCsgbwRwihG2QS_16wz_runtime_posix"
                 "6stream12StreamReaderEBF_") == ("core", "ptr", "drop_glue"))
    expect("an inherent impl over a placeholder type reads",
           owner("_RNvNvMs_NtCs40k4W9msRzi_5alloc3vecINtB6_3VecppE6remove13assert_failed")
           == ("alloc", "vec", "remove", "assert_failed"))
    expect("a closure's shim is the trait item's, and the closure and shim add no segment",
           owner("_RNSNvYNCINvNtCs4aQLcTZGdSB_15wz_session_core15network_message19try_for_each_"
                 "recordNCNvNtBb_5drive20frame_records_extent0E0INtNtNtCscI6d9CVNmLh_4core3ops8"
                 "function6FnOnceuE9call_once6vtableBb_")
           == ("core", "ops", "function", "FnOnce", "call_once"))
    expect("an identifier that starts with an underscore keeps it",
           owner("_RNvCs9hJ03s5DiqP_7___rustc35___rust_no_alloc_shim_is_unstable_v2")
           == ("__rustc", "__rust_no_alloc_shim_is_unstable_v2"))
    expect("a toolchain suffix after the name is not read",
           owner("_RNvNtCs4aQLcTZGdSB_15wz_session_core16handshake_encode17encode_keep_alive"
                 ".llvm.4242") == ("wz_session_core", "handshake_encode", "encode_keep_alive"))
    expect("a name that ends inside a production does not read", owner("_RNvC") is None)
    expect("a legacy-mangled name is not v0",
           owner("_ZN4core3ptr13drop_in_place17h0123456789abcdefE") is None)
    expect("a back-reference that does not point back does not read", owner("_RNvB9_3foo") is None)
    expect("a back-reference into its own text ends instead of looping",
           owner("_RNSNvYNCINvNtCs4aQLcTZGdSB_15wz_session_core15network_message19try_for_each_"
                 "recordNCNvNtB6_5drive20frame_records_extent0E0INtNtNtCscI6d9CVNmLh_4core3ops8"
                 "function6FnOnceuE9call_once6vtableBb_") is None)

    # The C reader: a head at column 0 followed by a body, and nothing else.
    defined = c_definitions(_SELFTEST_C)
    expect("the C reader finds every definition at column 0",
           {"_z_plain", "_z_multi", "_z_inline", "_z_attributed", "_z_twice",
            "_z_quote"} <= defined)
    expect("the C reader takes no declaration, type, table, macro body or indented head",
           not defined & {"_z_declared", "_z_type_t", "_z_table", "_z_text", "x", "_z_made",
                          "_z_indented", "if", "_Z_MAKE"})
    expect("comments, literals and preprocessor lines are blanked with their newlines kept",
           strip_c('a /* x\ny */ b "c{" \'}\'\n#define D(x) { x }\ne').count("\n") == 3
           and "{" not in strip_c('"{" /* { */ \'{\'\n#if X {\n'))

    # The owners of a zenoh-pico symbol.
    parsed = {"_z_both": {"src/a.c", "src/b.c"}, "_z_inline": {"include/x.h"}}
    objects = {"_z_both": {"src/a.c"}, "_z_inline": {"src/a.c", "src/b.c"},
               "_z_made_elem_clear": {"src/a.c", "src/c.c"}}
    expect("a name two files define narrows to the one the build compiled it in",
           pico_owners("_z_both", parsed, objects) == {"src/a.c"})
    expect("a header's inline function is the header's, not its includers'",
           pico_owners("_z_inline", parsed, objects) == {"include/x.h"})
    expect("a name only a macro writes is owned by the objects that define it",
           pico_owners("_z_made_elem_clear", parsed, objects) == {"src/a.c", "src/c.c"})
    expect("an object listing reads as sources",
           object_owners("/b/o/src/api/api.c.o:0000000000000010 T z_open\n"
                         "/b/o/src/api/api.c.o:0000000000000000 t _z_helper.isra.0\n"
                         "/b/o/src/x.c.o:0000000000000000 d _z_data\n"
                         "/b/o/src/x.c.o:0000000000000000 T z_open\n", "/b/o")
           == {"z_open": {"src/api/api.c", "src/x.c"}, "_z_helper": {"src/api/api.c"}})
    expect("a listing keeps only sized text symbols",
           text_symbols("0000000000000010 0000000000000020 T a\n0000000000000040 t b\n"
                        "0000000000000050 0000000000000008 d c\n"
                        "0000000000000060 0000000000000004 W d\n"
                        "0000000000000070 0000000000000000 t e\n")
           == [(0x10, 0x20, "a"), (0x60, 0x4, "d")])

    # The rules.
    rules = Rules(names=(("^z_", re.compile("^z_"), "door"),
                         ("_elem_[a-z]+$", re.compile("_elem_[a-z]+$"), "lang")),
                  owners={"a": "x", "a::b": "y"}, separator="::")
    expect("the longest owner prefix places a symbol, at a segment boundary only",
           classify(rules, Symbol(0, 1, "_R1", ("a::b::c",)))[0] == "y"
           and classify(rules, Symbol(0, 1, "_R2", ("a::bc",)))[0] == "x"
           and classify(rules, Symbol(0, 1, "_R3", ("ab",)))[0] is None)
    expect("a name rule comes before the owners, on the name without its clone suffix",
           classify(rules, Symbol(0, 1, "z_open", ()))[0] == "door"
           and classify(rules, Symbol(0, 1, "_z_q_elem_clear.isra.0", ("a::b",)))[0] == "lang")
    expect("several owners place a symbol only when their rules agree",
           classify(rules, Symbol(0, 1, "f", ("a::b", "a::b::c")))[0] == "y"
           and classify(rules, Symbol(0, 1, "f", ("a::b", "a::q")))[0] is None
           and classify(rules, Symbol(0, 1, "f", ("a::b", "zz")))[0] is None)
    expect("a symbol with no owner and no name rule is unclassified",
           classify(rules, Symbol(0, 1, "memcpy", ()))[0] is None)
    expect("a source path matches at a directory boundary",
           classify(Rules((), {"src/session": "s", "src/session/keyexpr.c": "k"}, "/"),
                    Symbol(0, 1, "f", ("src/session/keyexpr.c",)))[0] == "k"
           and classify(Rules((), {"src/session": "s"}, "/"),
                        Symbol(0, 1, "f", ("src/sessionx.c",)))[0] is None)
    counted = tally([Symbol(0x10, 8, "_R1", ("a::b",)), Symbol(0x10, 8, "_R2", ("a::b",)),
                     Symbol(0x20, 4, "_R3", ("a",)),
                     Symbol(0x30, 2, "_R4", ("a",)), Symbol(0x30, 2, "_R5", ("a::b",)),
                     Symbol(0x40, 16, "_R6", ("a",)), Symbol(0x40, 16, "_R7", ("a::b",)),
                     Symbol(0x40, 12, "_R8", ("a::b::c",)),
                     Symbol(0x50, 32, "memcpy", ())], rules, ["door", "lang", "x", "y"])
    expect("the names of one address are one body, counted once at its largest size",
           counted.total == 8 + 4 + 2 + 16 + 32)
    expect("a body goes to the area most of its names are in, a tie to the area listed first",
           counted.by_area == {"door": 0, "lang": 0, "x": 4 + 2, "y": 8 + 16})
    expect("an unplaced body is unclassified with its names",
           counted.unclassified == [(32, ("memcpy",))] and counted.unclassified_bytes == 32)
    expect("the rules a run used are recorded",
           counted.used == {"owners a", "owners a::b"})
    expect("unclassified bytes at the limit pass and over it fail, naming the largest",
           unclassified_findings("wz", counted, 32) == []
           and len(unclassified_findings("wz", counted, 31)) == 1
           and "memcpy" in unclassified_findings("wz", counted, 31)[0])

    # The ratchet, with the pico ceiling's rule.
    debt = "debt-pico-host-size-ceiling"

    def rd(wz: int, pico: int) -> dict:
        return ceiling_reading(wz, pico, "6a881c21dad1", "cc 1", "2026-11-23")

    ratchet = ceiling_row(rd(200_000, 100_000), debt)
    unfilled = {"ratio_at_most": None, "debt": debt, "reading": None}
    locked = ceiling_row(rd(90_000, 100_000), debt)
    graded, said = grade_areas(
        {"up": ratchet, "down": ratchet, "blank": unfilled, "lost": locked, "won": ratchet},
        {"up": rd(230_000, 100_000), "down": rd(150_000, 100_000), "blank": rd(120_000, 100_000),
         "lost": rd(120_000, 100_000), "won": rd(90_000, 100_000)})
    expect("an area over its ratchet fails", any(f.startswith("up:") for f in graded))
    expect("an area under its ratchet passes and prints the tighter row",
           not any(f.startswith("down:") for f in graded)
           and any(n.startswith("down:") and '"ratio_at_most": 1.5' in n for n in said))
    expect("an unfilled area fails, naming the ledger and the command that prints its row",
           any(f.startswith("blank:") and str(LEDGER.relative_to(ROOT)) in f and "--measure" in f
               for f in graded))
    expect("a locked area that reads no WIN fails", any(f.startswith("lost:") for f in graded))
    expect("an area that reaches WIN fails until locked, and closes no debt of its own",
           any(f.startswith("won:") and '"verdict": "win"' in f and "close" not in f
               for f in graded))
    expect("a malformed row is left to the population check",
           grade_areas({"bad": {"ratio_at_most": 2.0}}, {"bad": rd(300_000, 100_000)}) == ([], []))
    readings, missing = area_readings(
        ["a", "b", "c"], Tally({"a": 10, "b": 0, "c": 5}), Tally({"a": 5, "b": 5, "c": 0}),
        "p", "cc 1", "2026-11-23")
    expect("an area with no byte on either side has no ratio and fails",
           list(readings) == ["a"] and len(missing) == 2
           and any(m.startswith("b:") and "wz has no byte" in m for m in missing)
           and any(m.startswith("c:") and "zenoh-pico has no byte" in m for m in missing))

    # The ledger: the committed one is well formed, and each refusal is reached.
    committed = load_ledger()
    cases = pico_case_ids()
    expect("the committed ledger is well formed and names pico cases of the cost gate",
           isinstance(committed, dict) and ledger_findings(committed, cases) == [])
    expect("the committed ledger holds the nostd client, the cooperative peer and the twin of the "
           "Windows like-for-like library, and steps from the client",
           {"pico-client-coop-nostd", "pico-peer-coop", "pico-api-coop-nostd"}
           <= set(ledger_cases(committed))
           and isinstance(committed, dict)
           and committed.get("base_case") == "pico-client-coop-nostd")
    expect("an unfilled row names the command that prints its case's rows",
           measure_command("c") == f"{MEASURE} c")
    if isinstance(committed, dict) and ledger_cases(committed):
        def broken(change) -> list[str]:
            table = json.loads(json.dumps(committed))
            change(table)
            return ledger_findings(table, cases)

        first = area_ids(committed)[0]
        held = next(iter(ledger_cases(committed)))
        expect("an area of a case without a row is refused, naming the case",
               any("no row" in f and f.startswith(f"{held}: ")
                   for f in broken(lambda t: t["cases"][held].pop(first))))
        expect("a row for no area is refused",
               any("for no declared area" in f
                   for f in broken(lambda t: t["cases"][held].update({"ghost": unfilled}))))
        expect("a case whose rows are no object is refused",
               any("are no object" in f
                   for f in broken(lambda t: t["cases"].update({held: []}))))
        expect("a ledger of no case is refused",
               any("cases is no object" in f for f in broken(lambda t: t.update({"cases": {}}))))
        expect("a base case that is none of its cases is refused",
               any("base_case 'ghost' is none of its cases" in f
                   for f in broken(lambda t: t.update({"base_case": "ghost"})))
               and any("base_case" in f for f in broken(lambda t: t.pop("base_case")))
               and any("base_case" in f for f in broken(lambda t: t.update({"base_case": []}))))
        expect("a rule naming no declared area is refused",
               any("no declared area" in f
                   for f in broken(lambda t: t["rules"]["wz"]["owners"].update({"zz": "ghost"}))))
        expect("a name rule that is no regular expression is refused",
               any("no regular expression" in f
                   for f in broken(lambda t: t["rules"]["pico"]["names"].update({"(": first}))))
        expect("an owner rule of the wrong shape is refused",
               any("no relative source path" in f
                   for f in broken(lambda t: t["rules"]["pico"]["owners"].update({"../x": first}))))

        def lonely(t: dict) -> None:
            t["areas"].append({"id": "lonely", "title": "l"})
            for rows in t["cases"].values():
                rows["lonely"] = unfilled
            t["rules"]["wz"]["owners"]["zz"] = "lonely"

        expect("an area no rule of a side names is refused",
               any("no pico rule names the area 'lonely'" in f for f in broken(lonely)))
        expect("a case that is no pico case of the cost gate is refused",
               any("no pico case" in f
                   for f in broken(lambda t: t["cases"].update({"ghost": {}}))))
        expect("a case the cost gate says the ledger reads and the ledger lacks is refused, "
               "naming the command that prints its rows",
               any(f"no case {held!r}" in f and measure_command(held) in f
                   for f in broken(lambda t: t["cases"].pop(held))))
        expect("a pico case of the cost gate the ledger holds and the cost gate does not say it "
               "reads is refused",
               any(f"case {held!r} is a pico case" in f and "ledger=True" in f
                   for f in ledger_findings(committed, cases,
                                            set(ledger_cases(committed)) - {held})))
        expect("the cases the cost gate says the ledger reads are the committed ledger's",
               set(ledger_case_ids()) == set(ledger_cases(committed)))
        expect("an area declared twice is refused",
               any("declared twice" in f
                   for f in broken(lambda t: t["areas"].append(dict(t["areas"][0])))))
        expect("a negative unclassified limit is refused",
               any("no byte count" in f
                   for f in broken(lambda t: t.update({"unclassified_bytes_at_most": -1}))))
        expect("an unattributed limit is a byte count or null, and is stated",
               any("unattributed_bytes_at_most is no byte count" in f
                   for f in broken(lambda t: t.update({"unattributed_bytes_at_most": -1})))
               and any("has no unattributed_bytes_at_most" in f
                       for f in broken(lambda t: t.pop("unattributed_bytes_at_most")))
               and not any("unattributed" in f
                           for f in broken(lambda t: t.update({"unattributed_bytes_at_most": 0})))
               and not any("unattributed" in f for f in broken(
                   lambda t: t.update({"unattributed_bytes_at_most": None}))))
        expect("a side missing from the rules is refused",
               any("exactly the sides" in f for f in broken(lambda t: t["rules"].pop("pico"))))

        # The committed rules decide the areas the architecture names.
        sides = {side: side_rules(committed, side) for side in SIDES}

        def placed(side: str, name: str, *owners: str) -> str | None:
            return classify(sides[side], Symbol(0, 1, name, owners))[0]

        expect("the committed wz rules place the engine, the doors, the transport, the codec, the "
               "key expressions, the driver and the language support",
               placed("wz", "_R", "wz_capi_coop::engine::Engine::step") == "sessions"
               and placed("wz", "z_open") == "doors"
               and placed("wz", "_R", "wz_capi_pico::pubsub::declare") == "doors"
               and placed("wz", "_R", "wz_session_core::session_actions::open") == "transport"
               and placed("wz", "_R", "wz_session_core::inbound::parse_inbound") == "codec"
               and placed("wz", "_R", "wz_codecs::msg_put::encode") == "codec"
               and placed("wz", "_R", "wz_keyexpr_match::intersects") == "keyexpr"
               and placed("wz", "_R", "wz_runtime_coop::executor::run") == "driver"
               and placed("wz", "_R", "core::ptr::drop_glue") == "language"
               and placed("wz", "_R", "core_arch::x86::sse2") == "language"
               and placed("wz", "rust_eh_personality") == "language")
        expect("the committed wz rules place what the peer and the like-for-like library bring as "
               "zenoh-pico's rules place its counterpart",
               placed("wz", "_R", "wz_ext_pubsub::advanced_publisher::put") == "doors"
               and placed("pico", "ze_declare_advanced_publisher",
                          "src/api/advanced_publisher.c") == "doors"
               and placed("wz", "_R", "wz_session_core::multicast_rx::receive") == "transport"
               and placed("pico", "_z_multicast_recv_t_msg", "src/transport/multicast/rx.c")
               == "transport"
               and placed("wz", "_R", "wz_session_core::join_decode::decode") == "codec"
               and placed("wz", "_R", "wz_session_core::lent_request::encode") == "codec"
               and placed("wz", "_R", "wz_session_core::lent_response::encode") == "codec"
               and placed("wz", "_R", "wz_node_time::node_clock::stamp") == "driver")
        expect("the committed zenoh-pico rules place the same areas by source",
               placed("pico", "_z_transport_rx", "src/transport/unicast/rx.c") == "transport"
               and placed("pico", "_z_keyexpr_intersects", "src/session/keyexpr.c") == "keyexpr"
               and placed("pico", "_z_subscribe", "src/net/primitives.c") == "sessions"
               and placed("pico", "z_open", "src/api/api.c") == "doors"
               and placed("pico", "_z_push_encode", "src/protocol/codec/network.c") == "codec"
               and placed("pico", "_z_bytes_len", "include/zenoh-pico/collections/bytes.h")
               == "language"
               and placed("pico", "_z_open_tcp", "src/system/unix/network.c") == "driver"
               and placed("pico", "memcpy", "toolchain/usr/include/x86_64-linux-gnu/bits/"
                          "string_fortified.h") == "language"
               and placed("pico", "_z_arc_slice_elem_clear", "src/api/api.c",
                          "src/net/sample.c") == "language")

    # --explain: the names, the groups and the report.
    expect("a demangled name loses its crate disambiguators and its legacy hash, and keeps a slice",
           clean_demangled("wz_session_core[30a105b5be83598f]::handshake_encode::encode")
           == "wz_session_core::handshake_encode::encode"
           and clean_demangled("core::ptr::drop_in_place::h0123456789abcdef")
           == "core::ptr::drop_in_place"
           and clean_demangled("<[f32]>::len") == "<[f32]>::len")
    expect("every generic argument list is removed and a qualified path's brackets are kept",
           generic_key("core::ptr::drop_glue::<wz_runtime_posix::stream::StreamReader>")
           == "core::ptr::drop_glue"
           and generic_key("<alloc::rc::Rc<wz::IpDriver<A, B>> as wz::Link>::keeps_input")
           == "<alloc::rc::Rc as wz::Link>::keeps_input"
           and generic_key("<alloc::vec::Vec<_, _>>::remove::assert_failed")
           == "<alloc::vec::Vec>::remove::assert_failed"
           and generic_key("<x::each<x::drive::{closure#0}>::{closure#0} as core::ops::function::"
                           "FnOnce<()>>::call_once::{shim:vtable#0}")
           == "<x::each::{closure#0} as core::ops::function::FnOnce>::call_once::{shim:vtable#0}"
           and generic_key("core::ptr::drop_in_place<x::Y>") == "core::ptr::drop_in_place"
           and generic_key("f::<fn(u8) -> u16>::g") == "f::g"
           and generic_key("z_open") == "z_open")
    expect("a demangler that cannot run leaves every name mangled and says so",
           demangle_names(["_Rb", "_Ra", "_Rb"], tool="/nonexistent/wz-no-demangler")[0]
           == {"_Ra": "_Ra", "_Rb": "_Rb"}
           and len(demangle_names(["_Ra"], tool="/nonexistent/wz-no-demangler")[1]) == 1
           and demangle_names([]) == ({}, []))
    shown, shown_used = place_bodies(
        [Symbol(0x10, 4, "z_open", ()), Symbol(0x10, 4, "z_x", ()),
         Symbol(0x10, 4, "_R9", ("a::b",)), Symbol(0x20, 2, "memmove", ()),
         Symbol(0x20, 2, "mm", ())], rules, ["door", "lang", "x", "y"])
    expect("a body is shown by the shortest of its names placed in its area, with its aliases",
           [(b.address, b.area, b.lead.name, len(b.names)) for b in shown]
           == [(0x10, "door", "z_x", 3), (0x20, None, "mm", 2)]
           and shown_used == {"names ^z_", "owners a::b"})
    # The line tables: DWARF 4 and 5 line programs, the units that name their directories.
    def uleb(value: int) -> bytes:
        out = bytearray()
        while True:
            byte, value = value & 0x7F, value >> 7
            out.append(byte | (0x80 if value else 0))
            if not value:
                return bytes(out)

    def sleb(value: int) -> bytes:
        out = bytearray()
        while True:
            byte, value = value & 0x7F, value >> 7
            done = (value == 0 and not byte & 0x40) or (value == -1 and byte & 0x40)
            out.append(byte | (0 if done else 0x80))
            if done:
                return bytes(out)

    # The standard opcodes' operand counts, line base -5, line range 14, opcode base 13.
    shape = bytes([1, 1, 1, 0xFB, 14, 13, 0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1])

    def special(address: int, line: int) -> bytes:
        return bytes([(line + 5) + 14 * address + 13])

    def at(address: int) -> bytes:
        return b"\x00" + uleb(9) + b"\x02" + struct.pack("<Q", address)

    end_sequence = b"\x00\x01\x01"
    v4_head = (shape + b"src\x00/abs/inc\x00\x00"
               + b"lib.rs\x00" + uleb(1) + b"\x00\x00" + b"x.h\x00" + uleb(2) + b"\x00\x00"
               + b"../../out/wz-x/gen.rs\x00" + uleb(1) + b"\x00\x00" + b"\x00")
    v4_program = (at(0x1000) + b"\x04\x02" + b"\x03" + sleb(9) + b"\x01" + special(4, 1)
                  + b"\x04\x01\x03" + sleb(-11) + b"\x02\x04\x01"
                  + b"\x03\x05\x02\x08\x01" + b"\x04\x03" + special(4, 2)
                  + b"\x02\x0c" + end_sequence
                  + at(0) + b"\x01\x02" + uleb(0x2000) + end_sequence)
    v4_body = struct.pack("<HI", 4, len(v4_head)) + v4_head + v4_program
    v4_table = struct.pack("<I", len(v4_body)) + v4_body
    line_str = b"/pico/build\x00/wz/p/src/src\x00"
    v5_head = (shape
               + b"\x01" + uleb(1) + uleb(0x1F) + uleb(2) + struct.pack("<II", 0, 12)
               + b"\x02" + uleb(1) + uleb(0x08) + uleb(2) + uleb(0x0B) + uleb(2)
               + b"api.c\x00\x01" + b"/usr/include/bits/string_fortified.h\x00\x00")
    v5_program = (at(0x3000) + b"\x01" + b"\x04\x00" + special(2, 1) + b"\x02\x06"
                  + end_sequence)
    v5_body = b"\x05\x00\x08\x00" + struct.pack("<I", len(v5_head)) + v5_head + v5_program
    v5_table = struct.pack("<I", len(v5_body)) + v5_body
    abbrev = (uleb(1) + uleb(0x11) + b"\x00" + uleb(0x10) + uleb(0x17) + uleb(0x1B) + uleb(0x08)
              + b"\x00\x00" + uleb(2) + uleb(0x11) + b"\x00" + uleb(0x1B) + uleb(0x1F)
              + uleb(0x10) + uleb(0x17) + b"\x00\x00" + b"\x00")
    unit4 = (struct.pack("<HIB", 4, 0, 8) + uleb(1) + struct.pack("<I", 0)
             + b"/wz/crates/wz-x\x00")
    unit5 = (struct.pack("<HBBI", 5, 1, 8, 0) + uleb(2) + struct.pack("<II", 0, len(v4_table)))
    info = (struct.pack("<I", len(unit4)) + unit4 + struct.pack("<I", len(unit5)) + unit5)
    dwarf = {".debug_line": v4_table + v5_table, ".debug_info": info, ".debug_abbrev": abbrev,
             ".debug_line_str": line_str}
    expect("each unit names its line table's directory, by an inline string or by .debug_line_str",
           unit_directories(dwarf, True) == {0: "/wz/crates/wz-x", len(v4_table): "/pico/build"})
    sequences = line_sequences(dwarf, True)
    expect("a DWARF 4 program reads to rows: a file from its directory, the unit's directory under "
           "a relative one, line 0 to no source, .. resolved",
           [(r.address, r.source, r.line) for r in sequences[0][0]]
           == [(0x1000, "/abs/inc/x.h", 10), (0x1004, "/abs/inc/x.h", 11), (0x1008, None, 0),
               (0x1010, "/wz/crates/wz-x/src/lib.rs", 5),
               (0x1014, "/wz/crates/out/wz-x/gen.rs", 7)]
           and sequences[0][1] == 0x1020
           and [(r.address, r.line) for r in sequences[1][0]] == [(0, 1)]
           and sequences[1][1] == 0x2000)
    expect("a DWARF 5 program numbers its files from 0, the second its first row's by default",
           [(r.address, r.source, r.line) for r in sequences[2][0]]
           == [(0x3000, "/usr/include/bits/string_fortified.h", 1),
               (0x3002, "/wz/p/src/src/api.c", 2)]
           and sequences[2][1] == 0x3008 and len(sequences) == 3)
    spans = live_spans(sequences, [(0x1000, 0x1100), (0x3000, 0x3100)])
    expect("each row runs to the next; a sequence outside the code (a discarded function) is none",
           [(s.start, s.end, s.source) for s in spans]
           == [(0x1000, 0x1004, "/abs/inc/x.h"), (0x1004, 0x1008, "/abs/inc/x.h"),
               (0x1008, 0x1010, None), (0x1010, 0x1014, "/wz/crates/wz-x/src/lib.rs"),
               (0x1014, 0x1020, "/wz/crates/out/wz-x/gen.rs"),
               (0x3000, 0x3002, "/usr/include/bits/string_fortified.h"),
               (0x3002, 0x3008, "/wz/p/src/src/api.c")])
    expect("where two sequences overlap, the bytes are the one's that starts first",
           [(s.start, s.end, s.source) for s in live_spans(
               [([LineRow(0x10, "a", 1)], 0x20), ([LineRow(0x18, "b", 1)], 0x28)], [(0, 0x100)])]
           == [(0x10, 0x20, "a"), (0x20, 0x28, "b")])
    expect("a line table of an unknown version is refused",
           _raises(lambda: line_sequences({".debug_line": struct.pack("<IH", 2, 9)}, True)))
    # A library built by the packaging rule: its unit's directory is the workspace's token, a
    # member's file is its name, and a build script's file is under the target directory's token.
    lib_name = build_normalization.ship_name("a :src/lib.rs")
    ship_head = (shape + b"_target/gen\x00\x00"
                 + lib_name.encode() + b"\x00" + uleb(0) + b"\x00\x00"
                 + b"out.rs\x00" + uleb(1) + b"\x00\x00" + b"\x00")
    ship_program = at(0x1000) + b"\x01" + b"\x04\x02" + special(4, 1) + b"\x02\x04" + end_sequence
    ship_body = struct.pack("<HI", 4, len(ship_head)) + ship_head + ship_program
    ship_unit = struct.pack("<HIB", 4, 0, 8) + uleb(1) + struct.pack("<I", 0) + b"_workspace\x00"
    ship_dwarf = {".debug_line": struct.pack("<I", len(ship_body)) + ship_body,
                  ".debug_info": struct.pack("<I", len(ship_unit)) + ship_unit, ".debug_abbrev": abbrev}
    ship_gate = build_normalization.resolve_prefixes({}, repo_root="/srv/tree", artifacts="/srv/tree",
                                                     cargo_home="/opt/cargo")
    ship_roots = [("/srv/tree", "_checkout"), ("/srv/tree/crates", "_workspace"),
                  ("/srv/tree/target", "_target")]
    ship_names = build_normalization.ShipNames(
        [*ship_roots, ("/srv/tree/crates/a/src/lib.rs", lib_name), ("a/src/lib.rs", lib_name)], ship_gate)
    expect("a library built by the packaging rule reads, through its inverse, as a build by the "
           "gate's rule: a file's name as its file, a token's path under its directory",
           [(r.address, r.source, r.line) for r in line_sequences(ship_dwarf, True, ship_names)[0][0]]
           == [(0x1000, "/wz/crates/a/src/lib.rs", 1), (0x1004, "/wz/target/gen/out.rs", 2)]
           and [r.source for r in line_sequences(ship_dwarf, True)[0][0]]
           == [f"_workspace/{lib_name}", "_workspace/_target/gen/out.rs"])
    try:
        line_sequences(ship_dwarf, True, build_normalization.ShipNames(ship_roots, ship_gate))
        expect("a file name the library's packaging rule did not give refuses the reading", False)
    except DwarfError as e:
        expect("a file name the library's packaging rule did not give refuses the reading, by name",
               lib_name in str(e))
    expect("frames and spans of a library built by the packaging rule read through its inverse",
           {s.source for s in dwarf_spans(ship_dwarf, True, [(0x1000, 0x1100)], ship_names)}
           == {"/wz/crates/a/src/lib.rs", "/wz/target/gen/out.rs"})
    plain_text = b"line tables"
    packed = (struct.pack("<IIQQ", ELFCOMPRESS_ZLIB, 0, len(plain_text), 1)
              + zlib.compress(plain_text))
    ident = b"\x7fELF\x02\x01" + b"\x00" * 10
    zstd = struct.pack("<IIQQ", 2, 0, 4, 1) + b"xxxx"
    expect("a compressed section is inflated, and one compressed otherwise than zlib refused",
           _section_data(ident + packed, elf_facts.Section(".debug_line", 1, 16, len(packed), 0,
                                                           SHF_COMPRESSED)) == plain_text
           and _raises(lambda: _section_data(ident + zstd, elf_facts.Section(
               ".debug_line", 1, 16, len(zstd), 0, SHF_COMPRESSED))))
    expect("the code is the executable sections, where they are loaded",
           code_ranges([elf_facts.Section(".text", 1, 0, 0x40, 0, SHF_EXECINSTR | 2, 0x1000),
                        elf_facts.Section(".rodata", 1, 0, 0x40, 0, 2, 0x2000),
                        elf_facts.Section(".init", 1, 0, 0, 0, SHF_EXECINSTR | 2, 0x900)])
           == [(0x1000, 0x1040)])

    # Who wrote a source file.
    expect("a manifest names its library's crate and root file, an array of tables none",
           manifest_crate('[package]\nname = "wz-x"\n[lib]\npath = "src/root.rs"\n'
                          '[[bin]]\nname = "other"\npath = "src/main.rs"\n')
           == ("wz_x", "src/root.rs")
           and manifest_crate('[package]\nname = "a-b"\n[lib]\nname = "c_d"\n')
           == ("c_d", "src/lib.rs")
           and manifest_crate('[workspace]\nmembers = ["x"]\n') is None)
    expect("a file's module is its path, mod.rs its directory, the root file the crate",
           module_of_file("a/b.rs", "lib.rs") == ["a", "b"]
           and module_of_file("a/b/mod.rs", "lib.rs") == ["a", "b"]
           and module_of_file("lib.rs", "lib.rs") == [] and module_of_file("x.c", "lib.rs") is None)
    expect("a standard library file is its crate's module, a crate below library/ its own",
           std_owner("/rustc/2d8144b7/library/core/src/ptr/mod.rs") == "core::ptr"
           and std_owner("/rustc/2d8144b7/library/alloc/src/lib.rs") == "alloc"
           and std_owner("/rustc/2d8144b7/library/stdarch/crates/core_arch/src/x86/sse2.rs")
           == "core_arch::x86::sse2"
           and std_owner("/x/lib/rustlib/src/rust/library/core/src/option.rs") == "core::option"
           and std_owner("/cargo/registry/0123456789abcdef/compiler_builtins-0.1.160/src/mem/mod.rs")
           == "compiler_builtins::mem"
           and std_owner("/wz/crates/wz-x/src/lib.rs") is None)
    split = build_normalization.Prefixes("/h/w", "/h/w/art", "/h/c")
    expect("a path is mapped as the build maps it, the longer prefix first",
           mapped_path("/h/w/src/a", split) == "/wz/src/a"
           and mapped_path("/h/w/art/b", split) == "/wz/b"
           and mapped_path("/h/c/registry/x", split) == "/cargo/registry/x"
           and mapped_path("/elsewhere/y", split) == "/elsewhere/y")
    with tempfile.TemporaryDirectory() as tmp:
        tree, home = pathlib.Path(tmp) / "tree", pathlib.Path(tmp) / "cargo"
        for manifest, text in (
                (tree / "crates" / "Cargo.toml", '[workspace]\nmembers = []\n'),
                (tree / "crates" / "wz-x" / "Cargo.toml", '[package]\nname = "wz-x"\n'),
                (home / "registry" / "src" / "i" / "hashbrown-0.15.2" / "Cargo.toml",
                 '[package]\nname = "hashbrown"\n')):
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text(text, encoding="utf-8")
        (tree / "crates" / "wz-x" / "src").mkdir(parents=True, exist_ok=True)
        (tree / "crates" / "wz-x" / "src" / "lib.rs").write_text(INCLUDING_ROOT, encoding="utf-8")
        (tree / "crates" / "wz-x" / "src" / "keys.rs").write_text(INCLUDING_KEYS, encoding="utf-8")
        reader = RustSources([("/wz", tree), ("/cargo", home), (str(tree), tree)], tree)
        expect("a source file is the module of the crate whose manifest is above it",
               reader.owner("/wz/crates/wz-x/src/a/b.rs") == "wz_x::a::b"
               and reader.owner("/wz/crates/wz-x/src/lib.rs") == "wz_x"
               and reader.owner(f"{tree}/crates/wz-x/src/k.rs") == "wz_x::k"
               and reader.owner("/cargo/registry/src/i/hashbrown-0.15.2/src/raw/mod.rs")
               == "hashbrown::raw")
        expect("a file outside every source tree has no owner by its path, and out/ names a crate",
               reader.owner("/wz/out/wz-x/gen.rs") is None
               and reader.owner("/wz/crates/wz-x/tests/t.rs") is None
               and reader.owner("/elsewhere/z.rs") is None
               and reader.out_crate("/wz/out/wz-x/gen.rs") == "wz_x"
               and reader.out_crate("/wz/out/gone/gen.rs") is None)
        found_bodies, _ = place_bodies(
            [Symbol(0x10, 8, "_Ra", ("wz_x::inc::gen::f",)),
             Symbol(0x20, 8, "_Rb", ("wz_x::inc::g",)),
             Symbol(0x30, 8, "_Rc", ("wz_x::a::f",)), Symbol(0x30, 8, "_Rd", ("wz_y::b::f",))],
            Rules((), {}, "::"), ["x"])
        owned = wz_source_owners(
            [Span(0x10, 0x18, "/wz/out/wz-x/gen.rs"), Span(0x20, 0x28, "/wz/out/wz-x/gen.rs"),
             Span(0x28, 0x30, "/wz/out/wz-x/other.rs"), Span(0x30, 0x38, "/wz/out/gone/two.rs"),
             Span(0x38, 0x40, "/wz/crates/wz-x/src/a.rs"), Span(0x40, 0x48, None),
             Span(0x48, 0x50, "/wz/out/wz-x/machine_sm.rs"),
             Span(0x50, 0x58, "/wz/out/wz-x/key_shape.rs"),
             Span(0x58, 0x60, "/wz/out/wz-x/frame_body.rs")],
            found_bodies, reader)
        expect("an included file is the module its functions share; one with none, its out/ "
               "directory's crate; an alias body of two modules says nothing",
               {path: found for path, found in owned.items() if found[1] != BY_INCLUDE}
               == {"/wz/out/wz-x/gen.rs": ("wz_x::inc", BY_FUNCTIONS),
                   "/wz/out/wz-x/other.rs": ("wz_x", BY_OUT_TREE),
                   "/wz/out/gone/two.rs": (None, None),
                   "/wz/crates/wz-x/src/a.rs": ("wz_x::a", BY_PATH)})
        expect("a generated file is the module whose include! brings it in, written out in its "
               "mod block, listed to a macro that stringifies its name, or paired with its file; "
               "a mention in a comment brings nothing in",
               {path: found for path, found in owned.items() if found[1] == BY_INCLUDE}
               == {"/wz/out/wz-x/machine_sm.rs": ("wz_x::machine", BY_INCLUDE),
                   "/wz/out/wz-x/key_shape.rs": ("wz_x::keys::generated::key_shape", BY_INCLUDE),
                   "/wz/out/wz-x/frame_body.rs": ("wz_x::frame", BY_INCLUDE)}
               and reader.includer("/wz/out/wz-x/nothing.rs") is None
               and reader.includer("/wz/out/wz-x/gen.rs") is None
               and reader.includer("/wz/crates/wz-x/src/a.rs") is None)
        hashbrown_rs = "/cargo/registry/src/i/hashbrown-0.15.2/src/raw/mod.rs"
        expect("a source file is read in the checkout by its path, and one outside it is not",
               reader.checkout_file("/wz/out/wz-x/gen.rs") == "out/wz-x/gen.rs"
               and reader.checkout_file(f"{tree}/vendor/sce/r/src/lib.rs")
               == "vendor/sce/r/src/lib.rs"
               and reader.checkout_file(hashbrown_rs) is None
               and reader.checkout_file("/rustc/0123/library/core/src/ptr/mod.rs") is None)
        expect("a file under out/ is generated, one under vendor/sce/ the SCE runtime, every other "
               "file hand-written, each read by its path's segments",
               wz_source_origins(
                   ["/wz/out/wz-x/gen.rs", "/wz/out/gone/two.rs",
                    "/wz/vendor/sce/backends/rust/runtime/src/lib.rs",
                    f"{tree}/vendor/sce/backends/rust/forge-runtime/src/lib.rs",
                    "/wz/crates/wz-x/src/a.rs", "/wz/output/x.rs", "/wz/vendor/scel/x.rs",
                    "/wz/vendor/other/x.rs", hashbrown_rs,
                    "/rustc/0123/library/core/src/ptr/mod.rs"], reader)
               == {"/wz/out/wz-x/gen.rs": GENERATED, "/wz/out/gone/two.rs": GENERATED,
                   "/wz/vendor/sce/backends/rust/runtime/src/lib.rs": SCE_RUNTIME,
                   f"{tree}/vendor/sce/backends/rust/forge-runtime/src/lib.rs": SCE_RUNTIME,
                   "/wz/crates/wz-x/src/a.rs": HAND_WRITTEN, "/wz/output/x.rs": HAND_WRITTEN,
                   "/wz/vendor/scel/x.rs": HAND_WRITTEN, "/wz/vendor/other/x.rs": HAND_WRITTEN,
                   hashbrown_rs: HAND_WRITTEN,
                   "/rustc/0123/library/core/src/ptr/mod.rs": HAND_WRITTEN}
               and source_origin(None) == HAND_WRITTEN and source_origin("out") == GENERATED)
    expect("an include! is read past the literals and comments around it, in the mod blocks open "
           "around it",
           rust_included_files(INCLUDING_ROOT, "out/wz-x/")
           == {"machine_sm.rs": ["machine"], "frame_body.rs": ["frame"]}
           and rust_included_files(INCLUDING_KEYS, "out/wz-x/")["key_walk.rs"]
           == ["generated", "key_walk"]
           and rust_included_files(INCLUDING_KEYS, "out/wz-y/") == {})
    expect("a zenoh-pico file is its path in the export, a file outside it the toolchain's",
           pico_source_owners([Span(0, 1, "/wz/p/src/src/api/api.c"),
                               Span(1, 2, "/usr/include/bits/x.h"), Span(2, 3, None)],
                              ("/wz/p/src", "/h/p/src"))
           == {"/wz/p/src/src/api/api.c": ("src/api/api.c", BY_PATH),
               "/usr/include/bits/x.h": ("toolchain/usr/include/bits/x.h", BY_PATH)})

    # Each byte by its source: an inlined helper goes to its own area.
    lrules = Rules(names=(("^z_", re.compile("^z_"), "door"),),
                   owners={"wz_x": "x", "wz_x::k": "k", "wz_d": "door", "wz_q": "k"},
                   separator="::")
    lareas = ["door", "x", "k"]
    # Bodies no row covers: one no rule places and no owner names, one whose owner no rule
    # places, one whose owner a rule places.
    lbodies, _ = place_bodies(
        [Symbol(0x100, 0x40, "z_open", ()), Symbol(0x200, 0x20, "_Ra", ("wz_x::m::f",)),
         Symbol(0x300, 0x10, "_Rb", ("wz_x::g::h",)), Symbol(0x300, 0x10, "_Rc", ("wz_x::g::i",)),
         Symbol(0x400, 8, "_start_c", ()), Symbol(0x500, 8, "_Rz", ("wz_z::q",)),
         Symbol(0x600, 0x10, "_Rq", ("wz_q::r",))],
        lrules, lareas)
    lspans = [Span(0x100, 0x110, "/s/doors.rs"), Span(0x110, 0x120, "/s/k.rs"),
              Span(0x120, 0x128, None), Span(0x128, 0x130, "/s/unknown.rs"),
              Span(0x200, 0x220, "/s/m.rs"), Span(0x300, 0x310, "/s/gen.rs")]
    lsources = {"/s/doors.rs": ("wz_x::doors", BY_PATH), "/s/k.rs": ("wz_x::k", BY_PATH),
                "/s/unknown.rs": (None, None), "/s/m.rs": ("wz_x::m", BY_PATH),
                "/s/gen.rs": ("wz_x::g", BY_FUNCTIONS)}
    lpieces, lused = attribute(lbodies, lspans, lsources, lrules, lareas)
    lines_read = tally_pieces(lpieces, lused, lareas)
    by_name = tally(sum((list(b.names) for b in lbodies), []), lrules, lareas)
    expect("an inlined helper's bytes go to its source's area, not to the door it was inlined into",
           lines_read.by_area == {"door": 0x10 + 0x18, "x": 0x20 + 0x10, "k": 0x10 + 0x10}
           and by_name.by_area == {"door": 0x40, "x": 0x30, "k": 0x10})
    expect("a name rule places the body's own file, even where the owner rule names another area",
           any(p.source == "/s/doors.rs" and p.area == "door" and p.owner == "wz_x::doors"
               for p in lpieces)
           and lused == {"names ^z_", "owners wz_x::k", "owners wz_x", "owners wz_q"})
    expect("bytes no line and no frame gives a source go to the area the body's symbols are placed "
           "in, by a name rule or by an owner rule",
           [(p.size, p.area, p.owner, piece_label(p)) for p in lpieces if p.symbol_placed
            and p.area is not None]
           == [(8 + 0x10, "door", None, BY_SYMBOL), (0x10, "k", "wz_q::r", "wz_q::r")]
           and explain_area("wz", [p for p in lpieces if piece_area(p) == "door"], {},
                            None)["symbol_placed"] == 0x18)
    expect("such bytes are unclassified under the owner their symbols carry when no rule places "
           "it, and unattributed only when they carry none, by the body that holds them",
           lines_read.unattributed == [(8, ("_start_c",))]
           and lines_read.unattributed_bytes == 8
           and [piece_area(p) for p in lpieces if p.body.address == 0x400] == [UNATTRIBUTED_AREA]
           and [piece_area(p) for p in lpieces if p.body.address == 0x500] == [UNCLASSIFIED_AREA])
    expect("a file with no owner is unclassified, named by its file",
           lines_read.unclassified == [(8, (f"{NO_OWNER} /s/unknown.rs",)), (8, ("wz_z::q",))])
    expect("every byte of every body is counted once, the same total as by symbol",
           lines_read.total == by_name.total == 0x40 + 0x20 + 0x10 + 8 + 8 + 0x10
           and sum(lines_read.by_area.values()) + lines_read.unclassified_bytes
           + lines_read.unattributed_bytes == lines_read.total)
    expect("unattributed bytes at the limit pass, over it fail naming the bodies, and no limit is "
           "a finding with the reading",
           unattributed_findings("wz", lines_read, 8) == []
           and len(over := unattributed_findings("wz", lines_read, 7)) == 1
           and "_start_c" in over[0]
           and len(unset := unattributed_findings("wz", lines_read, None)) == 1
           and "null" in unset[0] and "8 bytes" in unset[0])

    # Inlined standard library code goes to its caller's file; a library body keeps its own.
    wz_rs, ptr_rs = "/wz/crates/wz-x/src/lib.rs", "/rustc/abc/library/core/src/ptr/mod.rs"
    opt_rs = "/rustc/abc/library/core/src/option.rs"
    # A site's file, a second site's and two callers' (`inlined_callers`, `site_caller`).
    site_rs, guard_rs = "/wz/crates/wz-sync/src/lib.rs", "/wz/crates/wz-sync/src/guard.rs"
    a_rs, c_rs = "/wz/crates/wz-x/src/a.rs", "/wz/crates/wz-x/src/c.rs"
    fortified = "/usr/include/x86_64-linux-gnu/bits/string_fortified.h"
    expect("a language runtime file is one of Rust's standard library, a crate it vendors or a C "
           "toolchain's header, and no file of a crate or of zenoh-pico",
           language_runtime_file(ptr_rs)
           and language_runtime_file("/x/lib/rustlib/src/rust/library/alloc/src/vec/mod.rs")
           and language_runtime_file("/cargo/registry/0123456789abcdef/hashbrown-0.15.2/src/raw/mod.rs")
           and language_runtime_file(fortified)
           and language_runtime_file("/usr/lib/gcc/x86_64-linux-gnu/13/include/stddef.h")
           and language_runtime_file("/opt/a/lib/gcc/arm-none-eabi/13.2.1/include/stdint.h")
           and language_runtime_file("/usr/lib/arm-none-eabi/include/string.h")
           and language_runtime_file("/sysroot/usr/include/string.h")
           and not language_runtime_file(wz_rs)
           and not language_runtime_file("/cargo/registry/src/i/heapless-0.8.0/src/vec.rs")
           and not language_runtime_file("/wz/p/src/include/zenoh-pico/api/types.h")
           and not language_runtime_file("/home/u/zenoh-pico/include/zenoh-pico/config.h")
           and not language_runtime_file("/wz/p/src/src/api/api.c"))

    def q8(value: int) -> bytes:
        return struct.pack("<Q", value)

    def u4(value: int) -> bytes:
        return struct.pack("<I", value)

    # DWARF 4: a unit, a namespace, functions by low_pc and high_pc, calls by both and by ranges.
    abbrev4 = (uleb(1) + uleb(0x11) + b"\x01" + uleb(0x10) + uleb(0x17) + uleb(0x11) + uleb(0x01)
               + b"\x00\x00"
               + uleb(2) + uleb(0x2E) + b"\x01" + uleb(0x11) + uleb(0x01) + uleb(0x12) + uleb(0x06)
               + b"\x00\x00"
               + uleb(3) + uleb(0x1D) + b"\x00" + uleb(0x11) + uleb(0x01) + uleb(0x12) + uleb(0x06)
               + uleb(0x58) + uleb(0x0B) + b"\x00\x00"
               + uleb(4) + uleb(0x1D) + b"\x01" + uleb(0x55) + uleb(0x17) + uleb(0x58) + uleb(0x0B)
               + b"\x00\x00"
               + uleb(5) + uleb(0x39) + b"\x01" + b"\x00\x00" + b"\x00")

    def function(low: int, size: int) -> bytes:
        return uleb(2) + q8(low) + u4(size)

    def call(low: int, size: int, file_: int) -> bytes:
        return uleb(3) + q8(low) + u4(size) + bytes([file_])

    entries4 = (uleb(1) + u4(0) + q8(0) + uleb(5)
                + function(0x1000, 0x40) + call(0x1010, 8, 1)
                + uleb(4) + u4(0) + bytes([1]) + call(0x1018, 8, 3) + b"\x00"
                + call(0x1030, 8, 1) + b"\x00"
                + function(0x1100, 0x20) + call(0x1110, 0x10, 3) + b"\x00"
                + function(0, 0x10) + call(0, 8, 1) + b"\x00"
                + b"\x00" + b"\x00")
    unit_4 = struct.pack("<HIB", 4, 0, 8) + entries4
    ranges4 = q8(2 ** 64 - 1) + q8(0x1000) + q8(0x18) + q8(0x28) + q8(0) + q8(0)
    # DWARF 5: a function by an index into .debug_addr, a call by an index into .debug_rnglists.
    abbrev5 = (uleb(1) + uleb(0x11) + b"\x01" + uleb(0x10) + uleb(0x17) + uleb(0x11) + uleb(0x01)
               + uleb(0x73) + uleb(0x17) + uleb(0x74) + uleb(0x17) + b"\x00\x00"
               + uleb(2) + uleb(0x2E) + b"\x01" + uleb(0x11) + uleb(0x1B) + uleb(0x12) + uleb(0x06)
               + b"\x00\x00"
               + uleb(3) + uleb(0x1D) + b"\x00" + uleb(0x55) + uleb(0x23) + uleb(0x58) + uleb(0x0B)
               + b"\x00\x00" + b"\x00")
    entries5 = (uleb(1) + u4(0) + q8(0) + u4(8) + u4(12)
                + uleb(2) + uleb(0) + u4(0x100) + uleb(3) + uleb(0) + b"\x00" + b"\x00" + b"\x00")
    unit_5 = struct.pack("<HBBI", 5, 1, 8, len(abbrev4)) + entries5
    addr5 = struct.pack("<IHBB", 0, 5, 8, 0) + q8(0x2000) + q8(0x2010)
    rnglists5 = (struct.pack("<IHBBI", 0, 5, 8, 0, 1) + u4(4)
                 + bytes([1]) + uleb(1) + bytes([4]) + uleb(0) + uleb(8)
                 + bytes([3]) + uleb(0) + uleb(4) + b"\x00")
    inline_tree = {".debug_info": struct.pack("<I", len(unit_4)) + unit_4
            + struct.pack("<I", len(unit_5)) + unit_5,
            ".debug_abbrev": abbrev4 + abbrev5, ".debug_ranges": ranges4,
            ".debug_addr": addr5, ".debug_rnglists": rnglists5}
    named = {0: "/wz/crates/wz-y/src/lib.rs", 1: wz_rs, 3: opt_rs}.get
    frames = code_frames(inline_tree, True, [(0x1000, 0x1200), (0x2000, 0x2100)], {0: named})
    wzy_rs = "/wz/crates/wz-y/src/lib.rs"
    expect("each function and each inlined call is read with its depth and its call's file, by "
           "high_pc, by a range list of either version and by an address index; a discarded "
           "function's frames are none",
           [(f.start, f.end, f.depth, f.call, f.origin) for f in frames]
           == [(0x1000, 0x1040, 0, None, None), (0x1010, 0x1018, 1, wz_rs, None),
               (0x1018, 0x1028, 1, wz_rs, None), (0x1018, 0x1020, 2, opt_rs, None),
               (0x1030, 0x1038, 1, wz_rs, None), (0x1100, 0x1120, 0, None, None),
               (0x1110, 0x1120, 1, opt_rs, None), (0x2000, 0x2100, 0, None, None),
               (0x2010, 0x2018, 1, wzy_rs, None), (0x2000, 0x2004, 1, wzy_rs, None)])
    bare_unit = _Unit(0, 0, 4, 5, DW_UT_COMPILE, 8, 0, 0)
    expect("an index into .debug_addr or .debug_rnglists with no base named is refused",
           _raises(lambda: _Places({}, True, bare_unit, {}).address((0x1B, 0)))
           and _raises(lambda: _Places({}, True, bare_unit, {}).ranges(
               {DW_AT_RANGES: (DW_FORM_RNGLISTX, 0)})))
    expect("the frames at an address are its chain, the innermost first, its homes the calls' "
           "files out to the function's own",
           [(start, end, frame_homes(chain)) for start, end, chain in frame_chains(frames[:7])]
           == [(0x1000, 0x1010, (None,)), (0x1010, 0x1018, (wz_rs, None)),
               (0x1018, 0x1020, (opt_rs, wz_rs, None)), (0x1020, 0x1028, (wz_rs, None)),
               (0x1028, 0x1030, (None,)), (0x1030, 0x1038, (wz_rs, None)),
               (0x1038, 0x1040, (None,)), (0x1100, 0x1110, (None,)),
               (0x1110, 0x1120, (opt_rs, None))]
           and caller_file((opt_rs, wz_rs)) == wz_rs and caller_file((opt_rs,)) is None
           and caller_file((None, wz_rs)) is None and caller_file(()) is None)
    homed = to_frames(
        [Span(0x1000, 0x1010, wz_rs), Span(0x1010, 0x1018, ptr_rs), Span(0x1018, 0x1020, ptr_rs),
         Span(0x1020, 0x1028, opt_rs), Span(0x1028, 0x1030, wz_rs), Span(0x1030, 0x1040, ptr_rs),
         Span(0x1100, 0x1110, opt_rs), Span(0x1110, 0x1120, ptr_rs), Span(0x1200, 0x1208, None)],
        frames[:7])
    expect("inlined standard library bytes go to the innermost caller outside it, a body of its "
           "own and its own inlines keep their file, and a span half inlined is split",
           [(s.start, s.end, s.source, s.inlined) for s in homed]
           == [(0x1000, 0x1010, wz_rs, None), (0x1010, 0x1020, wz_rs, ptr_rs),
               (0x1020, 0x1028, wz_rs, opt_rs), (0x1028, 0x1030, wz_rs, None),
               (0x1030, 0x1038, wz_rs, ptr_rs), (0x1038, 0x1040, ptr_rs, None),
               (0x1100, 0x1110, opt_rs, None), (0x1110, 0x1120, ptr_rs, None),
               (0x1200, 0x1208, None, None)]
           and not any(s.framed for s in homed))
    expect("a span says the files its bytes are inlined into, the runtime's left out and up to a "
           "file no entry states, and a function's own code and bytes no frame holds none",
           [s.callers for s in homed]
           == [(), (wz_rs,), (wz_rs,), (), (wz_rs,), (), (), (), ()]
           and inlined_callers((Frame(0, 4, 2, site_rs), Frame(0, 8, 1, ptr_rs),
                                Frame(0, 16, 0, None, a_rs))) == (site_rs, a_rs)
           and inlined_callers((Frame(0, 4, 1, a_rs), Frame(0, 8, 0, None, a_rs))) == (a_rs,)
           and inlined_callers((Frame(0, 4, 1, None), Frame(0, 8, 0, None, a_rs))) == ()
           and inlined_callers((Frame(0, 8, 0, None, site_rs),)) == ()
           and span_files([Span(0, 1, a_rs, callers=(c_rs,)), Span(1, 2, None)]) == {a_rs, c_rs})
    line_head = (shape + b"/wz/crates/wz-x/src\x00\x00"
                 + b"lib.rs\x00" + uleb(1) + b"\x00\x00" + ptr_rs.encode() + b"\x00" + uleb(0)
                 + b"\x00\x00" + b"\x00")
    line_program = (at(0x1000) + special(0, 0) + b"\x04\x02" + special(0x10, 1)
                    + b"\x04\x01" + special(8, 1) + b"\x02\x08" + end_sequence)
    line_body = struct.pack("<HI", 4, len(line_head)) + line_head + line_program
    read_tree = {**inline_tree, ".debug_line": struct.pack("<I", len(line_body)) + line_body}
    expect("a library's spans take the call's file from its unit's line table, and the bytes no "
           "row covers in a call no entry declares a function for go to the call's file",
           [(s.start, s.end, s.source, s.inlined, s.framed)
            for s in dwarf_spans(read_tree, True, [(0x1000, 0x1200)])]
           == [(0x1000, 0x1010, wz_rs, None, False), (0x1010, 0x1018, wz_rs, ptr_rs, False),
               (0x1018, 0x1020, wz_rs, None, False), (0x1020, 0x1028, wz_rs, None, True),
               (0x1030, 0x1038, wz_rs, None, True)])
    lined_ = dwarf_reading(read_tree, True, [(0x1000, 0x1200)], None, True)[0]
    plain_ = dwarf_spans(read_tree, True, [(0x1000, 0x1200)])

    def by_source_(spans_: list[Span]) -> dict[str | None, int]:
        out_: dict[str | None, int] = {}
        for s in spans_:
            out_[s.source] = out_.get(s.source, 0) + s.end - s.start
        return out_

    expect("a reading with lines gives each span its row names a source for its line and a framed "
           "one none, and holds each file's bytes as the reading without, whose spans carry no "
           "line",
           all(s.line is not None for s in lined_
               if s.source is not None and s.inlined is None and not s.framed)
           and all(s.line is None for s in lined_ if s.framed)
           and by_source_(lined_) == by_source_(plain_)
           and all(s.line is None for s in plain_))
    # A unit whose entries after its first the frame reader refuses (an unknown abbreviation).
    broken = {**dwarf, ".debug_info": struct.pack("<I", len(unit4) + 1) + unit4 + b"\x7f"
              + struct.pack("<I", len(unit5)) + unit5}
    expect("a library whose functions cannot be read is refused, not read from its lines alone, "
           "and one whose units hold no function is its line spans",
           _raises(lambda: code_frames(broken, True, [(0x1000, 0x1100)], {}))
           and _raises(lambda: dwarf_spans(broken, True, [(0x1000, 0x1100), (0x3000, 0x3100)]))
           and dwarf_spans(dwarf, True, [(0x1000, 0x1100), (0x3000, 0x3100)]) == spans)
    irules = Rules((), {"wz_x": "x", "core": "language"}, "::")
    ibodies, _ = place_bodies([Symbol(0x1000, 0x40, "_Ra", ("wz_x::f",)),
                               Symbol(0x1100, 0x20, "_Rb", ("core::option::g",))],
                              irules, ["x", "language"])
    isources = {wz_rs: ("wz_x", BY_PATH), ptr_rs: ("core::ptr", BY_PATH),
                opt_rs: ("core::option", BY_PATH)}
    ipieces, iused = attribute(ibodies, homed, isources, irules, ["x", "language"])
    iread = tally_pieces(ipieces, iused, ["x", "language"])
    unhomed, _ = attribute(ibodies, [Span(0x1000, 0x1010, wz_rs), Span(0x1010, 0x1028, ptr_rs),
                                     Span(0x1028, 0x1030, wz_rs), Span(0x1030, 0x1040, ptr_rs),
                                     Span(0x1100, 0x1120, opt_rs)],
                           isources, irules, ["x", "language"])
    expect("a wz function's inlined core is in the function's area, a core body's bytes language",
           iread.by_area == {"x": 0x38, "language": 0x28}
           and tally_pieces(unhomed, set(), ["x", "language"]).by_area
           == {"x": 0x18, "language": 0x48})
    ireport = explain_report(
        "c", "p", "cc 1", "d", ["x", "language"], {"wz": ipieces, "pico": []}, {},
        {"wz": tally(sum((list(b.names) for b in ibodies), []), irules, ["x", "language"]),
         "pico": Tally({"x": 0, "language": 0})}, {"wz": isources, "pico": {}},
        {path: HAND_WRITTEN for path in isources})
    ilines = explain_lines(ireport, None)
    expect("--explain says per area how many bytes of inlined standard library code it counts",
           ireport["areas"]["x"]["wz"]["inlined"] == 0x20
           and ireport["areas"]["x"]["wz"]["inlined_bodies"] == 1
           and ireport["areas"]["language"]["wz"]["inlined"] == 0
           and ireport["areas"]["x"]["wz"]["runtime"]
           == [{"owner": "core::ptr", "bytes": 24, "bodies": 1, "largest": 24},
               {"owner": "core::option", "bytes": 8, "bodies": 1, "largest": 8}]
           and ireport["areas"]["language"]["wz"]["runtime"] == []
           and "      " + f"{24:>8} {1:>8}  core::ptr" in ilines
           and "    language runtime code inlined into functions and counted here by its caller's "
               "file: wz 32 B in 1 bodies, zenoh-pico 0 B in 0 bodies" in ilines
           and "    code of no source line counted here by the file of its frame: wz 0 B in 0 "
               "bodies, zenoh-pico 0 B in 0 bodies" in ilines)

    # Code of no source line by its frame, and a C toolchain header inlined by its caller.
    api_c, helper_rs = "/wz/p/src/src/api/api.c", "/wz/crates/wz-x/src/helper.rs"
    frame_abbrev = (
        uleb(1) + uleb(0x11) + b"\x01" + uleb(0x10) + uleb(0x17) + uleb(0x11) + uleb(0x01)
        + b"\x00\x00"
        + uleb(2) + uleb(0x2E) + b"\x01" + uleb(0x11) + uleb(0x01) + uleb(0x12) + uleb(0x06)
        + uleb(0x3A) + uleb(0x0B) + b"\x00\x00"
        + uleb(3) + uleb(0x2E) + b"\x00" + uleb(0x3A) + uleb(0x0B) + b"\x00\x00"
        + uleb(4) + uleb(0x2E) + b"\x00" + uleb(0x47) + uleb(0x13) + b"\x00\x00"
        + uleb(5) + uleb(0x2E) + b"\x01" + uleb(0x11) + uleb(0x01) + uleb(0x12) + uleb(0x06)
        + uleb(0x31) + uleb(0x13) + b"\x00\x00"
        + uleb(6) + uleb(0x1D) + b"\x00" + uleb(0x11) + uleb(0x01) + uleb(0x12) + uleb(0x06)
        + uleb(0x58) + uleb(0x0B) + uleb(0x31) + uleb(0x13) + b"\x00\x00"
        + uleb(7) + uleb(0x2E) + b"\x01" + uleb(0x11) + uleb(0x01) + uleb(0x12) + uleb(0x06)
        + uleb(0x31) + uleb(0x10) + b"\x00\x00" + b"\x00")
    # A DWARF 4 unit's header is its length, its version, its abbreviations' offset and its
    # address size: 11 bytes, which a unit-relative reference counts from.
    frame_entries = bytearray(uleb(1) + u4(0) + q8(0))

    def put(entry: bytes) -> int:
        offset = 11 + len(frame_entries)
        frame_entries.extend(entry)
        return offset

    decl_wz = put(uleb(3) + bytes([2]))
    decl_helper = put(uleb(3) + bytes([4]))
    decl_opt = put(uleb(3) + bytes([3]))
    spec = put(uleb(4) + u4(decl_wz))
    put(uleb(2) + q8(0x4000) + u4(0x20) + bytes([1])
        + uleb(6) + q8(0x4008) + u4(8) + bytes([1]) + u4(decl_opt) + b"\x00")
    put(uleb(5) + q8(0x4100) + u4(0x10) + u4(spec)
        + uleb(6) + q8(0x4108) + u4(4) + bytes([2]) + u4(decl_helper) + b"\x00")
    put(uleb(7) + q8(0x4200) + u4(0x10) + u4(spec) + b"\x00")
    put(uleb(5) + q8(0x4300) + u4(0x10) + u4(decl_opt) + b"\x00")
    put(uleb(2) + q8(0x4500) + u4(0x10) + bytes([1]) + b"\x00")
    put(uleb(2) + q8(0x4600) + u4(8) + bytes([5]) + b"\x00")
    put(b"\x00")
    frame_unit = struct.pack("<HIB", 4, 0, 8) + bytes(frame_entries)
    frame_tree = {".debug_info": struct.pack("<I", len(frame_unit)) + frame_unit,
                  ".debug_abbrev": frame_abbrev}
    frame_files = {1: api_c, 2: wz_rs, 3: opt_rs, 4: helper_rs, 5: fortified}.get
    read_frames = code_frames(frame_tree, True, [(0x4000, 0x4700)], {0: frame_files})
    expect("a frame's function is declared in its own file, or in the file of the entry its "
           "abstract origin or its specification names, by a unit offset or a section offset",
           [(f.start, f.end, f.depth, f.call, f.origin) for f in read_frames]
           == [(0x4000, 0x4020, 0, None, api_c), (0x4008, 0x4010, 1, api_c, opt_rs),
               (0x4100, 0x4110, 0, None, wz_rs), (0x4108, 0x410C, 1, wz_rs, helper_rs),
               (0x4200, 0x4210, 0, None, wz_rs), (0x4300, 0x4310, 0, None, opt_rs),
               (0x4500, 0x4510, 0, None, api_c), (0x4600, 0x4608, 0, None, fortified)])
    by_frames = to_frames(
        [Span(0x4000, 0x4004, api_c), Span(0x4004, 0x4008, None), Span(0x4008, 0x400C, fortified),
         Span(0x400C, 0x4010, None), Span(0x4100, 0x4110, None), Span(0x4300, 0x4308, None),
         Span(0x4400, 0x4404, None), Span(0x4500, 0x4510, fortified),
         Span(0x4600, 0x4608, fortified)],
        read_frames)
    frame_rows = [(s.start, s.end, s.source, s.inlined, s.framed) for s in by_frames]
    expect("a byte of no source line is its innermost frame's: the function's file, an inlined "
           "function's own file, a runtime function inlined its caller's, a runtime body its own; "
           "a byte no frame holds stays unattributed",
           [row for row in frame_rows if row[3] is None and row[2] != fortified]
           == [(0x4000, 0x4004, api_c, None, False), (0x4004, 0x4008, api_c, None, True),
               (0x400C, 0x4010, api_c, None, True), (0x4010, 0x4020, api_c, None, True),
               (0x4100, 0x4108, wz_rs, None, True),
               (0x4108, 0x410C, helper_rs, None, True), (0x410C, 0x4110, wz_rs, None, True),
               (0x4200, 0x4210, wz_rs, None, True), (0x4300, 0x4310, opt_rs, None, True),
               (0x4400, 0x4404, None, None, False)])
    expect("a C toolchain header's code inlined into a zenoh-pico function is the function's, by "
           "the inlined call's file or, with no inline tree, the function's own; a header "
           "function's own body keeps the header",
           [row for row in frame_rows if row[3] is not None or row[2] == fortified]
           == [(0x4008, 0x400C, api_c, fortified, False),
               (0x4500, 0x4510, api_c, fortified, False),
               (0x4600, 0x4608, fortified, None, False)]
           and len(frame_rows) == 13)
    frules = Rules((), {"src": "x", TOOLCHAIN_OWNER: "language"}, "/")
    fbodies, _ = place_bodies([Symbol(0x4000, 0x20, "_z_a", ("src/api/api.c",)),
                               Symbol(0x4500, 0x10, "_z_e", ("src/api/api.c",)),
                               Symbol(0x4600, 8, "__memcpy_chk", ())], frules, ["x", "language"])
    fsources = pico_source_owners(by_frames, ("/wz/p/src",))
    fpieces, fused = attribute(fbodies, by_frames, fsources, frules, ["x", "language"])
    fread = tally_pieces(fpieces, fused, ["x", "language"])
    fx = explain_area("pico", [p for p in fpieces if piece_area(p) == "x"], {}, None)
    expect("zenoh-pico's inlined header code and its code of no line are its functions' area, "
           "and --explain counts both",
           fread.by_area == {"x": 0x30, "language": 8} and fread.unattributed_bytes == 0
           and (fx["inlined"], fx["inlined_bodies"], fx["framed"], fx["framed_bodies"])
           == (0x14, 2, 0x18, 1))

    # --explain: the names, the groups and the report.
    xrules = Rules((), {"wz_x": "x"}, "::")
    xbodies, _ = place_bodies(
        [Symbol(0x10, 40, "_Ra", ("wz_x::m::glue",)), Symbol(0x40, 24, "_Rb", ("wz_x::m::glue",)),
         Symbol(0x60, 100, "_Rc", ("wz_x::n::big",)), Symbol(0x60, 100, "_Rd", ("wz_x::n::big2",)),
         Symbol(0x100, 8, "z_open", ())],
        xrules, ["x"])
    xsources = {"/s/m.rs": ("wz_x::m", BY_PATH), "/s/n.rs": ("wz_x::n", BY_PATH),
                "/s/z.c": (None, None)}
    xpieces, _ = attribute(
        xbodies, [Span(0x10, 0x38, "/s/m.rs"), Span(0x40, 0x58, "/s/m.rs"),
                  Span(0x60, 0x90, "/s/n.rs"), Span(0x90, 0xC4, "/s/m.rs"),
                  Span(0x100, 0x104, "/s/z.c")], xsources, xrules, ["x"])
    xnames = {"_Ra": "wz_x::m::glue::<wz_x::A>", "_Rb": "wz_x::m::glue::<wz_x::B>",
              "_Rc": "wz_x::n::big", "_Rd": "wz_x::n::big2"}
    xwz = explain_area("wz", [p for p in xpieces if piece_area(p) == "x"], xnames, 164)
    expect("the wz owners are modules, largest first, with the bodies that hold their bytes",
           xwz["bytes"] == 164 and xwz["by_symbol"] == 164 and xwz["bodies"] == 3
           and [(o["owner"], o["bytes"], o["bodies"], o["largest"]) for o in xwz["owners"]]
           == [("wz_x::m", 116, 3, 52), ("wz_x::n", 48, 1, 48)]
           and [(f["file"], f["bytes"]) for f in xwz["files"]]
           == [("/s/m.rs", 116), ("/s/n.rs", 48)])
    expect("a wz body is listed by its bytes in the area, with its aliases and its owners",
           [(s["bytes"], s["aliases"], s["owner"], s["name"]) for s in xwz["symbols"]]
           == [(100, 1, "wz_x::m + wz_x::n", "wz_x::n::big"),
               (40, 0, "wz_x::m", "wz_x::m::glue::<wz_x::A>"),
               (24, 0, "wz_x::m", "wz_x::m::glue::<wz_x::B>")])
    expect("the copies of one generic function are one row, and a single copy is none",
           xwz["generics"] == [{"function": "wz_x::m::glue", "bytes": 64, "bodies": 2,
                                "largest": 40}])
    expect("bytes with no owner and bytes with no line are named so",
           explain_area("wz", [p for p in xpieces if piece_area(p) == UNCLASSIFIED_AREA], xnames,
                        None)["owners"][0]["owner"] == f"{NO_OWNER} /s/z.c"
           and explain_area("wz", [p for p in xpieces if piece_area(p) == UNATTRIBUTED_AREA],
                            xnames, None)["owners"][0]["owner"] == NO_LINE)
    yrules = Rules((), {"wz_y": "y"}, "::")
    ybodies, _ = place_bodies([Symbol(0x10, 20, "_Re", ("wz_y::s::f",)),
                               Symbol(0x40, 64, "_Rf", ("wz_y::s::g",))], yrules, ["y"])
    ypieces, _ = attribute(
        ybodies, [Span(0x10, 0x24, "/s/r.rs"), Span(0x40, 0x4C, "/s/r.rs"),
                  Span(0x4C, 0x80, "/s/s.rs")],
        {"/s/r.rs": ("wz_y::r", BY_PATH), "/s/s.rs": ("wz_y::s", BY_PATH)}, yrules, ["y"])
    ywz = explain_area("wz", [p for p in ypieces if piece_area(p) == "y"],
                       {"_Re": "wz_y::s::f", "_Rf": "wz_y::s::g"}, None)
    yrows = {row["owner"]: row for row in ywz["owners"]}
    expect("an owner split over two bodies names both by its bytes in each, largest first, and "
           "they add up to its bytes",
           [row["owner"] for row in ywz["owners"]] == ["wz_y::s", "wz_y::r"]
           and yrows["wz_y::r"] == {"owner": "wz_y::r", "bytes": 32, "bodies": 2, "largest": 20,
                                    "largest_symbol": "wz_y::s::f",
                                    "symbols": [{"symbol": "wz_y::s::f", "bytes": 20},
                                                {"symbol": "wz_y::s::g", "bytes": 12}],
                                    "symbols_rest": 0, "symbols_rest_bodies": 0}
           and list(yrows["wz_y::r"])[:4] == ["owner", "bytes", "bodies", "largest"]
           and yrows["wz_y::s"]["symbols"] == [{"symbol": "wz_y::s::g", "bytes": 52}]
           and all(sum(s["bytes"] for s in row["symbols"]) + row["symbols_rest"] == row["bytes"]
                   for row in ywz["owners"] + xwz["owners"]))
    expect("an owner's bodies inlined into another owner's body are named by that body",
           [(o["owner"], o["largest_symbol"], [s["bytes"] for s in o["symbols"]])
            for o in xwz["owners"]]
           == [("wz_x::m", "wz_x::n::big", [52, 40, 24]), ("wz_x::n", "wz_x::n::big", [48])])
    many = owner_symbols({i: i + 1 for i in range(EXPLAIN_OWNER_SYMBOLS + 1)},
                         {i: f"s{i:03d}" for i in range(EXPLAIN_OWNER_SYMBOLS + 1)})
    expect("an owner's row names its largest bodies up to the limit and sums the rest",
           owner_symbols({0x10: 7, 0x20: 30, 0x30: 12, 0x40: 7},
                         {0x10: "c", 0x20: "a", 0x30: "b", 0x40: "d"}, 2)
           == {"largest_symbol": "a", "symbols": [{"symbol": "a", "bytes": 30},
                                                  {"symbol": "b", "bytes": 12}],
               "symbols_rest": 14, "symbols_rest_bodies": 2}
           and owner_symbols({0x10: 5, 0x20: 5}, {0x10: "z", 0x20: "y"})["symbols"]
           == [{"symbol": "y", "bytes": 5}, {"symbol": "z", "bytes": 5}]
           and len(many["symbols"]) == EXPLAIN_OWNER_SYMBOLS
           and many["symbols"][0] == {"symbol": f"s{EXPLAIN_OWNER_SYMBOLS:03d}",
                                      "bytes": EXPLAIN_OWNER_SYMBOLS + 1}
           and (many["symbols_rest"], many["symbols_rest_bodies"]) == (1, 1))
    expect("the tables print each owner's largest bodies and what its other bodies hold",
           explain_owner_bodies("t", ywz["owners"], 2, 1)
           == ["    t, the largest 1 bodies of each of the largest 2 of 2:",
               "      wz_y::s: 52 B in 1 bodies", "            52  wz_y::s::g",
               "      wz_y::r: 32 B in 2 bodies", "            20  wz_y::s::f",
               "            12  in 1 other bodies"]
           and explain_owner_bodies("t", ywz["owners"], 1)
           == ["    t, the largest 3 bodies of each of the largest 1 of 2:",
               "      wz_y::s: 52 B in 1 bodies", "            52  wz_y::s::g"]
           and explain_owner_bodies("t", [], 2) == ["    t: none"])
    prules = Rules((), {"src": "x"}, "/")
    psymbols = [Symbol(0x10, 30, "_z_a", ("src/a.c",)), Symbol(0x30, 12, "_z_b", ("src/b.c",))]
    psources = {"/p/src/a.c": ("src/a.c", BY_PATH), "/p/src/b.c": ("src/b.c", BY_PATH)}
    ppieces, _ = attribute(place_bodies(psymbols, prules, ["x"])[0],
                           [Span(0x10, 0x2E, "/p/src/a.c"), Span(0x30, 0x3C, "/p/src/b.c")],
                           psources, prules, ["x"])
    xpico = explain_area("pico", ppieces, {}, 42)
    expect("the zenoh-pico owners are files, with no file or generic list beside them",
           [(o["owner"], o["bytes"]) for o in xpico["owners"]] == [("src/a.c", 30), ("src/b.c", 12)]
           and "generics" not in xpico and "files" not in xpico)
    expect("a zenoh-pico file's row names the functions that hold its bytes",
           [(o["largest_symbol"], o["symbols"]) for o in xpico["owners"]]
           == [("_z_a", [{"symbol": "_z_a", "bytes": 30}]),
               ("_z_b", [{"symbol": "_z_b", "bytes": 12}])])
    xreport = explain_report(
        "c", "p", "cc 1", "2026-11-25", ["x"], {"wz": xpieces, "pico": ppieces}, xnames,
        {"wz": tally(sum((list(b.names) for b in xbodies), []), xrules, ["x"]),
         "pico": tally(psymbols, prules, ["x"])},
        {"wz": xsources, "pico": psources},
        {"/s/m.rs": GENERATED, "/s/n.rs": HAND_WRITTEN, "/s/z.c": HAND_WRITTEN})
    expect("the report explains every area, the unclassified and the unattributed bytes, and every "
           "source with its owner",
           list(xreport["areas"]) == ["x", UNCLASSIFIED_AREA, UNATTRIBUTED_AREA]
           and xreport["areas"][UNCLASSIFIED_AREA]["wz"]["bytes"] == 4
           and xreport["areas"][UNCLASSIFIED_AREA]["wz"]["by_symbol"] == 8
           and xreport["areas"][UNATTRIBUTED_AREA]["wz"]["by_symbol"] is None
           and xreport["areas"][UNATTRIBUTED_AREA]["pico"]["bytes"] == 0
           and xreport["sources"]["wz"][0] == {"file": "/s/m.rs", "owner": "wz_x::m",
                                                "how": BY_PATH, "bytes": 116, "origin": GENERATED}
           and xreport["sources"]["wz"][-1] == {"file": "/s/z.c", "owner": None, "how": None,
                                                 "bytes": 4, "origin": HAND_WRITTEN}
           and "origin" not in xreport["sources"]["pico"][0]
           and json.loads(json.dumps(xreport)) == xreport
           and xreport["measured"] is None
           and explain_report("c", "p", "cc 1", "d", ["x"], {"wz": [], "pico": ppieces}, xnames,
                              {"wz": Tally({"x": 0}), "pico": Tally({"x": 42})},
                              {"wz": {}, "pico": psources}, {},
                              measured={"commit": "a" * 40, "tree": "b" * 40, "changed": True}
                              )["measured"] == {"commit": "a" * 40, "tree": "b" * 40, "changed": True}
           and list(explain_report("c", "p", "cc 1", "d", ["x"], {"wz": [], "pico": ppieces},
                                   xnames, {"wz": Tally({"x": 0}), "pico": Tally({"x": 42})},
                                   {"wz": {}, "pico": psources}, {})["areas"]) == ["x"])
    xlines = explain_lines(xreport, {"areas": {"x": {"wz": {"bytes": 200}}}})
    expect("an area's bytes are read beside the symbol reading's and against the previous report's",
           "  size-ledger explain: x: wz 164 B in 3 bodies, 164 B by symbol (+0) (-36 since the "
           "previous), zenoh-pico 42 B in 2 bodies, 42 B by symbol (+0)" in xlines
           and "  size-ledger explain: (unattributed): wz 4 B in 1 bodies, zenoh-pico 0 B in 0 "
               "bodies" in xlines
           and not any("since the previous" in line for line in explain_lines(xreport, None))
           and "    wz modules by the bodies that hold their bytes, the largest "
               f"{EXPLAIN_OWNER_SYMBOLS_SHOWN} bodies of each of the largest 2 of 2:" in xlines
           and "      wz_x::m: 116 B in 3 bodies" in xlines
           and previous_bytes({"areas": {"x": {"wz": {"bytes": "200"}}}}, "x", "wz") is None)
    expect("--explain splits each area's wz bytes, and the whole library's, by who wrote their "
           "source, and the parts add up to the bytes",
           xreport["areas"]["x"]["wz"]["origins"]
           == {GENERATED: 116, SCE_RUNTIME: 0, HAND_WRITTEN: 48, NO_LINE: 0}
           and xreport["areas"][UNCLASSIFIED_AREA]["wz"]["origins"]
           == {GENERATED: 0, SCE_RUNTIME: 0, HAND_WRITTEN: 4, NO_LINE: 0}
           and xreport["areas"][UNATTRIBUTED_AREA]["wz"]["origins"]
           == {GENERATED: 0, SCE_RUNTIME: 0, HAND_WRITTEN: 0, NO_LINE: 4}
           and xreport["origins"] == {GENERATED: 116, SCE_RUNTIME: 0, HAND_WRITTEN: 52, NO_LINE: 4}
           and all(sum(sides["wz"]["origins"].values()) == sides["wz"]["bytes"]
                   for sides in xreport["areas"].values())
           and "origins" not in xreport["areas"]["x"]["pico"]
           and list(xreport["origins"]) == list(ORIGINS))
    olines = explain_lines(xreport, {"areas": {"x": {"wz": {
        "bytes": 160, "origins": {GENERATED: 100, HAND_WRITTEN: "48"}}}},
        "origins": {GENERATED: 110, NO_LINE: 4}})
    expect("--explain prints the split of each area and of the library, each part against the "
           "previous report's where it has that part as a number",
           "    wz by who wrote its source: generated 116 B, SCE runtime 0 B, hand-written 48 B, "
           "(no source line) 0 B" in xlines
           and "  size-ledger explain: every wz byte by who wrote its source: generated 116 B, SCE "
               "runtime 0 B, hand-written 52 B, (no source line) 4 B" == xlines[-1]
           and "    wz by who wrote its source: generated 116 B (+16 since the previous), SCE "
               "runtime 0 B, hand-written 48 B, (no source line) 0 B" in olines
           and "  size-ledger explain: every wz byte by who wrote its source: generated 116 B (+6 "
               "since the previous), SCE runtime 0 B, hand-written 52 B, (no source line) 4 B "
               "(+0 since the previous)" == olines[-1]
           and previous_origins({"areas": {"x": {"wz": {"bytes": 1}}}}, "x") == {}
           and previous_origins({"origins": [1]}, None) == {}
           and previous_origins(None, "x") == {})
    lreport = explain_report(
        "c", "p", "cc 1", "2026-11-25", ["x"], {"wz": xpieces, "pico": ppieces}, xnames,
        {"wz": tally(sum((list(b.names) for b in xbodies), []), xrules, ["x"]),
         "pico": tally(psymbols, prules, ["x"])},
        {"wz": xsources, "pico": psources},
        {"/s/m.rs": GENERATED, "/s/n.rs": HAND_WRITTEN, "/s/z.c": HAND_WRITTEN},
        {"wz_y": "L0", "wz_x": "L4"})
    owned_x = sum(p.size for p in xpieces
                  if p.owner is not None and p.owner.split("::")[0] == "wz_x")
    with tempfile.TemporaryDirectory(prefix="wz-size-ledger-layers-") as held_layers:
        register = pathlib.Path(held_layers) / "fact_owners.json"
        register.write_text(json.dumps({"layers": [{"crate": "wz-x", "layer": "L4"}]}),
                            encoding="utf-8")
        read_layers = fact_layers(register)
        unread_layers = fact_layers(pathlib.Path(held_layers) / "absent.json")
    expect("--explain reads the wz bytes by the layer the fact register places their crate in, "
           "every layer listed, the rest apart, the parts adding up to the library",
           owned_x > 0
           and lreport["layers"] == {"L0": 0, "L4": owned_x,
                                     REST_OF_LAYERS: sum(p.size for p in xpieces) - owned_x}
           and layer_bytes(xpieces, {}) == {REST_OF_LAYERS: sum(p.size for p in xpieces)}
           and read_layers == {"wz_x": "L4"} and unread_layers == {}
           and "  size-ledger explain: wz bytes by the layer deploy/fact_owners.json places their "
               f"crate in (a reading; it grades nothing): L0 0 B, L4 {owned_x} B, "
               f"{REST_OF_LAYERS} {sum(p.size for p in xpieces) - owned_x} B"
               in explain_lines(lreport, None)
           and not any("by the layer" in line for line in explain_lines({"areas": {}, "origins":
                       xreport["origins"]}, None)))
    expect("a table prints the head of its list and says how long the list is",
           explain_table("t", [{"bytes": 3, "k": "a"}, {"bytes": 2, "k": "b"},
                               {"bytes": 1, "k": "c"}], 2, ("bytes",), lambda r: r["k"])
           == ["    t, the largest 2 of 3:", "         bytes", "             3  a",
               "             2  b"]
           and explain_table("t", [], 2, ("bytes",), lambda r: r["k"]) == ["    t: none"]
           and fit("x" * 200) == "x" * (EXPLAIN_NAME_WIDTH - 3) + "...")
    with tempfile.TemporaryDirectory() as tmp:
        kept_at = pathlib.Path(tmp) / "explain-c.json"
        first = write_explain({"n": 1}, kept_at)
        second = write_explain({"n": 2}, kept_at)
        expect("a report replaces the one before it and keeps it beside it for a diff",
               first is None and second == {"n": 1}
               and json.loads(kept_at.read_text(encoding="utf-8")) == {"n": 2}
               and json.loads(kept_at.with_suffix(".previous.json").read_text(encoding="utf-8"))
               == {"n": 1})

    # --per-feature: the chain, the bytes of a step, and the report.
    graph = {"a": [], "b": ["a"], "c": [], "d": ["c"], "x": []}

    def turned_on(features: list[str]) -> set[str]:
        return wz_config.enabled_features(graph, features)

    expect("a chain adds each feature of the case in its order, past what is already on",
           feature_steps(["a"], ["b", "a", "d", "c"], turned_on)
           == ([("b", ["a", "b"]), ("d", ["a", "b", "d"])], [])
           and feature_steps(["a", "x"], ["b"], turned_on) == ([("b", ["a", "x", "b"])], ["x"])
           and feature_steps(["a"], ["a"], turned_on) == ([], []))
    arms = {"a": [], "b": [], "single-thread": [], "multi-thread": [],
            "mt-aggregate": ["multi-thread"]}

    def arm_on(features: list[str]) -> set[str]:
        return wz_config.enabled_features(arms, features)

    expect("a step whose selector excludes a feature of the chain drops it, directly or through "
           "a feature that turns the selector on, and the base's dropped selector is not kept",
           feature_steps(["a", "single-thread"], ["multi-thread", "b"], arm_on)
           == ([("multi-thread", ["a", "multi-thread"]), ("b", ["a", "multi-thread", "b"])],
               ["a"])
           and feature_steps(["single-thread", "a"], ["mt-aggregate"], arm_on)
           == ([("mt-aggregate", ["a", "mt-aggregate"])], ["a"])
           and feature_steps(["a", "single-thread"], ["b"], arm_on)
           == ([("b", ["a", "single-thread", "b"])], ["a", "single-thread"]))
    dropping = per_feature_lines(per_feature_report(
        "t", "base", "p", "cc 1", "2026-11-30", [],
        [Step(None, ("single-thread",), (), {}, {"x": 1, UNCLASSIFIED_AREA: 0,
                                                 UNATTRIBUTED_AREA: 0},
              {"x": 1, UNCLASSIFIED_AREA: 0, UNATTRIBUTED_AREA: 0}),
         Step("multi-thread", ("multi-thread",), (), {}, {"x": 2, UNCLASSIFIED_AREA: 0,
                                                          UNATTRIBUTED_AREA: 0},
              {"x": 1, UNCLASSIFIED_AREA: 0, UNATTRIBUTED_AREA: 0}, ("single-thread",))]), ["x"])
    expect("a step that drops a selector says so",
           any(line.startswith("  size-ledger per-feature: t: step 1 +multi-thread, dropping "
                               "single-thread, which it is refused beside")
               for line in dropping))
    forty = [f"capability-number-{n:02d}-of-a-long-chain" for n in range(40)]
    long_step = step_id("pico-client-coop-nostd", ["os-host", "link-udp", *forty])
    expect("a step of forty features is named under NAME_MAX, by its list and nothing else",
           len(long_step.encode("utf-8")) <= NAME_MAX
           and long_step.startswith("pico-client-coop-nostd+42-")
           and long_step == step_id("pico-client-coop-nostd", ["os-host", "link-udp", *forty])
           and long_step != step_id("pico-client-coop-nostd", ["link-udp", "os-host", *forty])
           and step_id("b", ["a"]) != step_id("b", ["a", "c"])
           and len("+".join(["pico-client-coop-nostd", *forty]).encode("utf-8")) > NAME_MAX)
    counted_side = Tally({"x": 5, "y": 0}, total=12, unclassified=[(4, ("o",))],
                         unattributed=[(3, ("n",))])
    expect("a side's bytes by area, with the unclassified and the unattributed apart, are its text",
           side_bytes(counted_side, ["x", "y"])
           == {"x": 5, "y": 0, UNCLASSIFIED_AREA: 4, UNATTRIBUTED_AREA: 3}
           and sum(side_bytes(counted_side, ["x", "y"]).values()) == counted_side.total)
    expect("a step's switches are those it set otherwise than the step before it",
           switch_moves({"Z_A": 0, "Z_B": 1}, {"Z_A": 1, "Z_B": 1}) == ["Z_A 0->1"]
           and switch_moves({"Z_A": 1}, {"Z_A": 1}) == [])

    def bytes_of(x: int, y: int, unplaced: int = 0) -> dict[str, int]:
        return {"x": x, "y": y, UNCLASSIFIED_AREA: unplaced, UNATTRIBUTED_AREA: 0}

    chain = [Step(None, ("a",), (), {"Z_A": 0}, bytes_of(10, 5), bytes_of(8, 5)),
             Step("b", ("a", "b"), ("c",), {"Z_A": 1}, bytes_of(30, 5, 2), bytes_of(12, 6)),
             Step("d", ("a", "b", "d"), (), {"Z_A": 1}, bytes_of(31, 5, 2), bytes_of(12, 6))]
    pf_report = per_feature_report("t", "base", "p", "cc 1", "2026-11-27", [], chain)
    expect("a step adds its bytes over the step before it, on each side and area by area",
           [s["feature"] for s in pf_report["steps"]] == ["b", "d"]
           and pf_report["steps"][0]["wz_added"] == bytes_of(20, 0, 2)
           and pf_report["steps"][0]["pico_added"] == bytes_of(4, 1)
           and pf_report["steps"][0]["excess"] == bytes_of(16, -1, 2)
           and pf_report["steps"][0]["switches"] == ["Z_A 0->1"]
           and pf_report["steps"][1]["switches"] == []
           and json.loads(json.dumps(pf_report)) == pf_report)
    pf_lines = per_feature_lines(pf_report, ["x", "y"])
    ranked_at = next((i for i, line in enumerate(pf_lines) if line.endswith("most first:")), -2)
    expect("the chain is printed step by step and its features most expensive first",
           "  size-ledger per-feature: t: step 1 +b, which turns on c (zenoh-pico Z_A 0->1): "
           "wz +22 B, zenoh-pico +5 B, wz - zenoh-pico +17 B" in pf_lines
           and any(line.startswith("  size-ledger per-feature: t: step 2 +d (zenoh-pico built "
                                   "as before") for line in pf_lines)
           and pf_lines[ranked_at + 2].split()[0] == "b"
           and pf_lines[ranked_at + 2].endswith("x +16, (unclassified) +2")
           and pf_lines[ranked_at + 3].split()[0] == "d"
           and pf_lines[-1].endswith("15 against 13 (1.1538) at base, 38 against 18 (2.1111) "
                                     "after the last step"))

    x_rs, y_rs, z_rs = "/wz/x.rs", "/wz/y.rs", "/wz/z.rs"
    u_rs, v_rs, w_rs = "/wz/u.rs", "/wz/v.rs", "/wz/w.rs"
    to_place = [Frame(0x6000, 0x6040, 0, None, None, "body", 300),
                Frame(0x6008, 0x6020, 1, x_rs, None, "f<u8>", 301, 12),
                Frame(0x6010, 0x6018, 2, y_rs, None, "g", 302, 29),
                Frame(0x6020, 0x6028, 1, x_rs, z_rs, "h", 303, 14),
                Frame(0x6030, 0x6038, 1, x_rs, None, "k", 304),
                Frame(0x6038, 0x6040, 1, x_rs, None, "m", 305, 16),
                Frame(0x6038, 0x6040, 2, v_rs, None, "n", 306, 3)]
    placing_rows = [(0x6000, 0x6008, LineRow(0x6000, x_rs, 10)),
                    (0x6008, 0x6010, LineRow(0x6008, y_rs, 30)),
                    (0x6010, 0x6018, LineRow(0x6010, w_rs, 5)),
                    (0x6018, 0x6020, LineRow(0x6018, None, 0)),
                    (0x6020, 0x6028, LineRow(0x6020, z_rs, 7)),
                    (0x6028, 0x6030, LineRow(0x6028, x_rs, 15)),
                    (0x6038, 0x6040, LineRow(0x6038, u_rs, 50))]
    expect("a frame's function is placed in the file it declares, else the file of the rows of "
           "the bytes it holds itself, else the file its own inlined calls are written in; its "
           "line is the least of that file its rows and its calls name; a copy of neither is "
           "placed nowhere",
           [(f.entry, f.home, f.line) for f in placed_frames(to_place, placing_rows)]
           == [(300, x_rs, 10), (301, y_rs, 29), (302, w_rs, 5), (303, z_rs, 7),
               (304, None, None), (305, v_rs, 3), (306, u_rs, 50)])

    kept_frames = [Frame(0x10, 0x40, 0, None, "/wz/a.rs", "_Ra", 11, None, "/wz/a.rs", 3),
                   Frame(0x18, 0x20, 1, "/wz/a.rs", "/wz/b.rs", "_Rb", 12, 7, "/wz/b.rs", 20),
                   Frame(0x20, 0x28, 1, "/wz/a.rs", None, "c<u8>", 13, 9, "/wz/c.rs", None),
                   Frame(0x20, 0x28, 1, "/wz/a.rs", None, None, None)]
    kept = frames_bytes("c", "ab" * 32, kept_frames)
    expect("a case's frames record reads back as the frames it was written from, and one reading "
           "writes the same bytes",
           frames_from_bytes(kept) == ("c", "ab" * 32, kept_frames)
           and frames_bytes("c", "ab" * 32, kept_frames) == kept)

    def unread(data: bytes) -> bool:
        try:
            frames_from_bytes(data)
        except ValueError:
            return True
        return False

    record = json.loads(gzip.decompress(kept))
    expect("a frames record that does not inflate, of another schema (the one before the frames "
           "were placed included), or with a row that is no frame or a string it has not is "
           "refused",
           unread(b"not a record")
           and unread(gzip.compress(json.dumps({**record, "schema": 1}).encode(), mtime=0))
           and unread(gzip.compress(json.dumps({**record, "frames": [[1, 2]]}).encode(), mtime=0))
           and unread(gzip.compress(json.dumps(
               {**record, "frames": [[1, 2, 0, -1, -1, -1, -1]]}).encode(), mtime=0))
           and unread(gzip.compress(json.dumps(
               {**record, "frames": [[1, 2, 0, 9, -1, -1, -1, -1, -1, -1]]}).encode(), mtime=0))
           and unread(gzip.compress(json.dumps(
               {**record, "frames": [[1, 2, 0, -1, -1, -1, -1, "7", -1, -1]]}).encode(),
               mtime=0)))
    given_source = {"commit": "a" * 40, "tree": "b" * 40, "changed": False}
    sourced = json.loads(gzip.decompress(frames_bytes("c", "ab" * 32, kept_frames, given_source)))
    # Red if a frames record stops naming the commit and the tree its build was read from, or one
    # without that key (a record of the schema before) reads.
    expect("a frames record names what was measured, and one without the key is refused",
           sourced["measured"] == given_source and record["measured"] is None
           and frames_from_bytes(gzip.compress(json.dumps(sourced).encode(), mtime=0))[2]
           == kept_frames
           and unread(gzip.compress(json.dumps(
               {k: v for k, v in sourced.items() if k != "measured"}).encode(), mtime=0))
           and unread(gzip.compress(json.dumps({**sourced, "measured": ["a"]}).encode(), mtime=0)))
    measured_here = measured_source()
    with tempfile.TemporaryDirectory() as nowhere:
        measured_lost = measured_source(pathlib.Path(nowhere))
    # Red if the checkout's commit or tree is not read, or a directory git does not know is given one.
    expect(f"what was measured is this checkout's HEAD commit and tree, and nothing outside a "
           f"checkout ({measured_here}, {measured_lost})",
           measured_here["commit"] == head_commit()
           and COMMIT_ID.fullmatch(str(measured_here["tree"])) is not None
           and isinstance(measured_here["changed"], bool)
           and measured_here["code_tree"] == code_tree()
           and measured_lost == {"commit": None, "tree": None, "code_tree": None, "changed": None})
    with tempfile.TemporaryDirectory() as held:
        def commit_file(path: str, text: str) -> str | None:
            (pathlib.Path(held) / path).parent.mkdir(parents=True, exist_ok=True)
            (pathlib.Path(held) / path).write_text(text, encoding="utf-8")
            for words in (["add", "-A"], ["-c", "user.name=t", "-c", "user.email=t@t", "-c",
                                          "core.hooksPath=/dev/null", "commit", "-q", "-m", path]):
                subprocess.run(["git", "-C", held, *words], capture_output=True)
            return code_tree(pathlib.Path(held))
        subprocess.run(["git", "-C", held, "init", "-q"], capture_output=True)
        first = commit_file("crates/a.rs", "fn a() {}\n")
        prose = [commit_file(p, "x\n") for p in ("docs/n.md", "deploy/size-steps/readings/c.toml",
                                                "deploy/entity_image.toml", "README.md")]
        moved = commit_file("crates/a.rs", "fn b() {}\n")
    # Red if a reading or a document committed beside the code moves the code tree, or code does not.
    expect("the code tree is the same over a commit of readings and prose, and moves with code",
           first is not None and prose == [first] * 4 and moved not in (None, first))

    # The heap boundary (module doc, "The heap boundary").
    expect("a compile of the reference reads as its flags, less zenoh-pico's defines, include "
           "paths, dependency outputs, output and source, with the build type's NDEBUG kept",
           reference_compile_flags(
               ["/usr/bin/cc", "-DZENOH_LINUX", "-Dzenohpico_shared_EXPORTS", "-I/r/build/include",
                "-I", "/r/src/include", "-ffile-prefix-map=/c=/wz", "-g1", "-O3", "-DNDEBUG",
                "-std=gnu11", "-fPIC", "-MD", "-MT", "x.o", "-MF", "x.o.d", "-o",
                "CMakeFiles/zenohpico_shared.dir/src/api/api.c.o", "-c", "/r/src/src/api/api.c"],
               "/r/src/src/api/api.c")
           == ["-ffile-prefix-map=/c=/wz", "-g1", "-O3", "-DNDEBUG", "-std=gnu11", "-fPIC"])
    expect("a separated NDEBUG define is kept and any other separated define is not",
           reference_compile_flags(["cc", "-D", "NDEBUG", "-D", "Z_X=1", "-O2"], "a.c")
           == ["-D", "NDEBUG", "-O2"])
    with tempfile.TemporaryDirectory() as tmp:
        build = pathlib.Path(tmp)
        commands = build / "compile_commands.json"
        commands.write_text(json.dumps([
            {"directory": tmp, "file": "/r/a.c",
             "command": "/usr/bin/cc -DX -O3 -o CMakeFiles/zenohpico_static.dir/a.c.o -c /r/a.c"},
            {"directory": tmp, "file": "/r/a.c",
             "command": "/usr/bin/cc -DX -O2 -fPIC -o CMakeFiles/zenohpico_shared.dir/a.c.o "
                        "-c /r/a.c"},
        ]), encoding="utf-8")
        compiled = reference_compile(build)
        commands.write_text("[]", encoding="utf-8")
        try:
            reference_compile(build)
            named_none = False
        except RuntimeError:
            named_none = True
    expect("the reference's compile is its shared target's, read from compile_commands.json, and a "
           "tree whose file names none fails",
           compiled == ("/usr/bin/cc", ["-O2", "-fPIC"]) and named_none)
    expect("an import listing names its functions without their versions, and an archive listing "
           "what its members define",
           imported_names("                 U free@GLIBC_2.2.5\n"
                          "                 U malloc@GLIBC_2.2.5\n"
                          "                 w __gmon_start__\n")
           == {"free", "malloc", "__gmon_start__"}
           and defined_names("\nmalloc.c.o:\n0000000000000000 T malloc\n                 U sbrk\n"
                             "free.c.o:\n0000000000000000 T __malloc_free\n"
                             "0000000000000000 T free\n")
           == {"malloc", "__malloc_free", "free"})
    expect("the allocator's headers define what its files ask of picolibc's, and open no body",
           all(f"#define {name}" in ALLOCATOR_CDEFS
               for name in ("__disable_sanitizer", "__align_up", "__strong_reference",
                            "__GNUCLIKE_PRAGMA_DIAGNOSTIC", "__HAVE_BUILTIN_MUL_OVERFLOW"))
           and "#define __LIBC_LOCK()" in ALLOCATOR_LOCK
           and "#define __LIBC_UNLOCK()" in ALLOCATOR_LOCK
           and "{" not in ALLOCATOR_CDEFS + ALLOCATOR_LOCK)
    expect("a file of the allocator's tree is owned allocator/ and its path, beside the export and "
           "the toolchain",
           pico_source_owners([Span(0, 1, "/wz/p/src/src/api/api.c"),
                               Span(1, 2, "/wz/v/m/libc/stdlib/malloc.c"),
                               Span(2, 3, "/usr/include/string.h")],
                              ("/wz/p/src",), ("/wz/v/m", "/home/x/v/m"))
           == {"/wz/p/src/src/api/api.c": ("src/api/api.c", BY_PATH),
               "/wz/v/m/libc/stdlib/malloc.c": ("allocator/libc/stdlib/malloc.c", BY_PATH),
               "/usr/include/string.h": ("toolchain/usr/include/string.h", BY_PATH)})
    base = ALLOCATOR_ADDRESS_BASE
    expect("the allocator's symbols and spans are read past every address of the reference",
           moved_symbols([Symbol(0x10, 4, "malloc", ("allocator/m.c",))], base)
           == [Symbol(base + 0x10, 4, "malloc", ("allocator/m.c",))]
           and moved_spans([Span(0x10, 0x14, "/m.c", None, True)], 8)
           == [Span(0x18, 0x1C, "/m.c", None, True)])
    heap_areas = ["doors", "driver", "heap"]
    heap_table = {"rules": {"pico": {"names": {}, "owners": {"src": "doors", "allocator": "heap"}},
                            "wz": {"names": {}, "owners": {"a": "driver", "a::cells": "heap"}}}}
    heap_rules = {side: side_rules(heap_table, side) for side in SIDES}
    pico_heap = [Symbol(0x100, 8, "z_put", ("src/api.c",)),
                 Symbol(base + 0x10, 8, "malloc", ("allocator/libc/stdlib/malloc.c",))]
    pico_heap_spans = [Span(0x100, 0x108, "/e/src/api.c"),
                       Span(base + 0x10, base + 0x18, "/v/libc/stdlib/malloc.c")]
    pico_bodies, _ = place_bodies(pico_heap, heap_rules["pico"], heap_areas)
    pico_pieces, _ = attribute(pico_bodies, pico_heap_spans,
                               pico_source_owners(pico_heap_spans, ("/e",), ("/v",)),
                               heap_rules["pico"], heap_areas)
    wz_heap = [Symbol(0x100, 10, "_Rcells", ("a::cells",))]
    wz_heap_spans = [Span(0x100, 0x104, "/w/cells.rs"), Span(0x104, 0x10A, "/w/a.rs")]
    wz_bodies, _ = place_bodies(wz_heap, heap_rules["wz"], heap_areas)
    wz_pieces, _ = attribute(wz_bodies, wz_heap_spans,
                             {"/w/cells.rs": ("a::cells", BY_PATH), "/w/a.rs": ("a", BY_PATH)},
                             heap_rules["wz"], heap_areas)
    heap_transition = {"area": "heap", "wz": {"a::cells": "driver"}, "pico": {"allocator": None}}
    expect("the allocator's bytes are zenoh-pico's heap and a cell's are wz's",
           tally_pieces(pico_pieces, set(), heap_areas).by_area
           == {"doors": 8, "driver": 0, "heap": 8}
           and tally_pieces(wz_pieces, set(), heap_areas).by_area
           == {"doors": 0, "driver": 6, "heap": 4})
    expect("the boundary before gives a cell's bytes back to the area its rule held and leaves the "
           "allocator's out, the total with them",
           boundary_before(heap_transition, "wz", wz_pieces, heap_rules["wz"], heap_areas)
           == ({"doors": 0, "driver": 10}, 10)
           and boundary_before(heap_transition, "pico", pico_pieces, heap_rules["pico"], heap_areas)
           == ({"doors": 8, "driver": 0}, 8))
    # The lanes that read a case build the allocator, so each declares its tree.
    lanes_fixture = ('schema = "wz-lanes/4"\n\n'
                     '[[lane]]\nid = "R"\nfn = "layer_r_read"\nclass = "D"\ntier = "postsubmit"\n'
                     'decl = ["vendor/alloc/**"]\n\n'
                     '[[lane]]\nid = "U"\nfn = "layer_u_read"\nclass = "D"\ntier = "postsubmit"\n\n'
                     '[[lane]]\nid = "S"\nfn = "layer_s_static"\nclass = "D"\ntier = "postsubmit"\n')
    runci_fixture = ("layer_r_read() {\n    python3 scripts/lib/size_ledger_gate.py --check\n}\n\n"
                     "layer_u_read() {\n    python3 scripts/lib/size_ledger_gate.py --landing x\n}\n\n"
                     "layer_s_static() {\n    python3 scripts/lib/size_ledger_gate.py --selftest\n}\n\n"
                     "layer_n_none() {\n    python3 scripts/lib/size_ledger_gate.py --measure\n}\n")
    alloc_fixture = {"tree": "vendor/alloc", "files": {"a.c": "0" * 64, "sub/b.h": "0" * 64}}
    lane_found = reading_lane_findings(alloc_fixture, runci_fixture, lanes_fixture)
    # Red if a reading lane with no decl of the tree passes, if a lane that declares it is named, if
    # a lane that only runs the selftest is held to it, or if a reading function no entry names
    # passes.
    expect("a lane that reads a case and does not declare the allocator's tree is named, with "
           "every file of it, and so is a reading function no entry names; a lane that declares "
           "it, or only runs the selftest, is not",
           len(lane_found) == 2
           and lane_found[0].startswith("lane U (layer_u_read)")
           and "vendor/alloc/a.c, vendor/alloc/sub/b.h" in lane_found[0]
           and lane_found[1].startswith("layer_n_none of scripts/run-ci.sh"))
    if isinstance(committed, dict):
        committed_lanes = reading_lane_findings(committed.get("allocator"),
                                                RUNCI.read_text(encoding="utf-8"),
                                                LANES_DECL.read_text(encoding="utf-8"))
        expect(f"every lane of this tree that reads the ledger's cases declares the allocator's "
               f"tree ({'; '.join(committed_lanes)})", committed_lanes == [])
    vendored = []
    if isinstance(committed, dict) and isinstance(committed.get("allocator"), dict):
        spec = committed["allocator"]
        vendored = [(ROOT / spec["tree"] / rel).read_text(encoding="utf-8")
                    for rel in spec["files"] if (ROOT / spec["tree"] / rel).is_file()]
    expect("the macros the allocator's headers give are the ones its vendored files use",
           bool(vendored) and all(any(name in text for text in vendored)
                                  for name in ("__disable_sanitizer", "__align_up",
                                               "__strong_reference", "__LIBC_LOCK",
                                               "__HAVE_BUILTIN_MUL_OVERFLOW")))
    if isinstance(committed, dict) and isinstance(committed.get("allocator"), dict):
        def refused(change: Callable[[dict], object], said: str) -> bool:
            table = json.loads(json.dumps(committed))
            change(table)
            return any(said in finding for finding in ledger_findings(table, cases))

        expect("an allocator file that is not the one pinned, and a ledger with no allocator, are "
               "refused",
               refused(lambda t: t["allocator"]["files"].update(
                   {"libc/stdlib/malloc.c": "0" * 64}), "is not the file the ledger pins")
               and refused(lambda t: t.pop("allocator"), "allocator is no object"))
        expect("an allocator api with a name twice, and a source it does not pin, are refused",
               refused(lambda t: t["allocator"].update({"api": ["malloc", "malloc"]}),
                       "api is no list")
               and refused(lambda t: t["allocator"]["sources"].append("libc/stdlib/x.c"),
                           "sources is no list"))
        def heap_form(t: dict) -> None:
            # The transition that added the heap area, whatever transition the ledger holds now.
            t["transition"] = {
                "area": "heap",
                "wz": {k: "driver" for k, v in t["rules"]["wz"]["owners"].items() if v == "heap"},
                "pico": {k: None for k, v in t["rules"]["pico"]["owners"].items() if v == "heap"}}

        expect("a heap owner rule the transition does not give an earlier area is refused",
               refused(lambda t: (heap_form(t), t["rules"]["wz"]["owners"].update({"zz": "heap"})),
                       "does not say where they were before"))
        expect("a name rule placing bytes in the added area is refused",
               refused(lambda t: (heap_form(t),
                                  t["rules"]["wz"]["names"].update({"^zz$": "heap"})),
                       "the boundary before cannot give an area"))
        expect("a transition naming an earlier area not declared, or a rule not of its area, is "
               "refused",
               refused(lambda t: (heap_form(t), t["transition"]["wz"].update(
                   {"wz_runtime_coop::kept": "ghost"})), "no declared area other than")
               and refused(lambda t: (heap_form(t),
                                      t["transition"]["wz"].update({"wz_capi_pico": "doors"})),
                           "which is no wz owner rule of 'heap'"))
        held_before = committed.get("transition") or {}
        expect("each owner rule the committed transition names places its bytes away from the "
               "area it held",
               all(committed["rules"][side]["owners"].get(key) not in (None, was)
                   for side in SIDES for key, was in (held_before.get(side) or {}).items()))

    # A boundary that moves (module doc, "A boundary that moves"): owner rules moved between
    # declared areas, and each row of a case restated on the new boundary by the bytes one build
    # read on both.
    move_areas = ["driver", "language", "sessions", "transport"]
    move_rules = {"wz": {"names": {}, "owners": {"a": "driver", "a::faces": "transport",
                                                 "b": "sessions", "b::slots": "language"}},
                  "pico": {"names": {}, "owners": {"src/link": "driver",
                                                   "src/transport": "transport",
                                                   "src/session": "sessions",
                                                   "src/collections": "language"}}}
    move_body = wz_bodies[0]
    move_pieces = {
        "wz": [Piece(move_body, size, None, owner, area) for owner, area, size in (
            ("a", "driver", 100), ("a::faces", "transport", 40), ("b", "sessions", 200),
            ("b::slots", "language", 30))],
        "pico": [Piece(move_body, size, None, owner, area) for owner, area, size in (
            ("src/link", "driver", 50), ("src/transport", "transport", 60),
            ("src/session", "sessions", 100), ("src/collections", "language", 90))]}

    def move_row(wz_text: int, pico_text: int, locked: bool = False) -> dict:
        reading = ceiling_reading(wz_text, pico_text, "6a881c21dad1", "cc 13", "2026-11-30")
        if locked:
            return {"verdict": "win", "reading": reading}
        return {"ratio_at_most": ceil_ratio(wz_text, pico_text), "debt": "debt-x",
                "reading": reading}

    move_rows = {"driver": move_row(120, 50), "transport": move_row(70, 60),
                 "sessions": move_row(210, 100), "language": move_row(5, 90, locked=True)}
    move_base = {"areas": [{"id": aid, "title": aid} for aid in move_areas],
                 "rules": {"wz": {"names": {}, "owners": {"a": "driver", "b": "sessions"}},
                           "pico": move_rules["pico"]},
                 "cases": {"c": move_rows}}
    move_head = {**move_base, "rules": move_rules, "transition": {
        "about": "a", "wz": {"a::faces": "driver", "b::slots": "sessions"}, "pico": {}}}
    move_side_rules = {side: side_rules(move_head, side) for side in SIDES}
    expect("the boundary before gives a moved rule's bytes back to the area it held, every "
           "declared area read on both boundaries",
           boundary_before(move_head["transition"], "wz", move_pieces["wz"],
                           move_side_rules["wz"], move_areas)
           == ({"driver": 140, "language": 0, "sessions": 230, "transport": 0}, 370)
           and boundary_before(move_head["transition"], "pico", move_pieces["pico"],
                               move_side_rules["pico"], move_areas)
           == ({"driver": 50, "language": 90, "sessions": 100, "transport": 60}, 300))
    move_record, moved_rows_ = rebase_record(move_head, move_rows, move_pieces, "a" * 40)
    expect("a case read on both boundaries restates each row the move reaches by the bytes it "
           "moves, and keeps the whole image's bytes, so its ratio",
           move_record["tip"] == "a" * 40
           and move_record["areas"]["transport"] == {"before": [0, 60], "after": [40, 60],
                                                     "was": [70, 60]}
           and move_record["areas"]["driver"] == {"before": [140, 50], "after": [100, 50],
                                                  "was": [120, 50]}
           and moved_rows_["transport"]["reading"]["wz_text"] == 110
           and moved_rows_["transport"]["ratio_at_most"] == ceil_ratio(110, 60)
           and moved_rows_["driver"]["ratio_at_most"] == ceil_ratio(80, 50)
           and moved_rows_["language"] == move_row(35, 90, locked=True)
           and all(sum(entry[when][at] for entry in move_record["areas"].values())
                   == sum(entry["after" if when == "before" else "before"][at]
                          for entry in move_record["areas"].values())
                   for when in ("before", "after") for at in (0, 1)))
    move_after = json.loads(json.dumps({**move_head, "cases": {"c": {**move_rows,
                                                                     **moved_rows_}}}))
    move_after["transition"]["rebased"] = {"c": move_record}

    def move_refused(change: Callable[[dict], object], said: str) -> bool:
        table = json.loads(json.dumps(move_after))
        change(table)
        return any(said in finding for finding in rebased_findings(table, move_areas))

    def moved_reading(t: dict, wz_text: int) -> None:
        t["cases"]["c"]["transport"] = move_row(wz_text, 60)

    expect("the restated rows and their record pass, and a row moved by other bytes, a record "
           "whose totals differ, an area left out, a move of code counted nowhere and a reading "
           "it was for an area that did not move are each refused",
           rebased_findings(move_after, move_areas) == []
           and move_refused(lambda t: moved_reading(t, 111), "moved by the bytes the boundary")
           and move_refused(lambda t: t["transition"]["rebased"]["c"]["areas"]["driver"].update(
               {"after": [101, 50]}), "neither adds nor drops")
           and move_refused(lambda t: t["transition"]["rebased"]["c"]["areas"].pop("language"),
                            "every declared area")
           and move_refused(lambda t: t["transition"]["wz"].update({"a::faces": None}),
                            "counted nowhere")
           and move_refused(lambda t: t["transition"]["rebased"]["c"]["areas"]["sessions"].update(
               {"before": [200, 100], "after": [200, 100]}), "the same bytes on both"))

    def ceilings_moved(change: Callable[[dict], object]) -> list[str]:
        table = json.loads(json.dumps(move_after))
        change(table)
        return moved_rows(move_base, table)

    expect("at landing a ratchet that rises is taken only as its boundary's move, from the "
           "reading it held at the change's base and the area the base's rules placed each moved "
           "rule in",
           ceilings_moved(lambda t: None) == []
           and any("only moves down" in f for f in ceilings_moved(
               lambda t: t["transition"].pop("rebased")))
           and any("only moves down" in f for f in ceilings_moved(
               lambda t: t["transition"]["rebased"]["c"]["areas"]["transport"].update(
                   {"was": [69, 60]})))
           and any("the rules at the change's base place it in 'driver'" in f
                   for f in ceilings_moved(
                       lambda t: t["transition"]["wz"].update({"a::faces": "sessions"}))))

    landed = json.loads(json.dumps(move_after))
    reworded = json.loads(json.dumps(landed))
    reworded["transition"]["about"] = "the same move, its prose reworded"
    expect("a later change that rewords only the prose of a transition its base already holds is "
           "not judged as a boundary move",
           moved_rows(landed, reworded) == [])

    # The jobs (module doc, "The jobs").
    jobs_table = {"jobs": {
        "ids": [{"id": "doors", "title": "d"}, {"id": "heap", "title": "h"}],
        "families": {"doors": [{"id": "payload", "title": "p"}]},
        "wz": [{"job": "heap", "owner": "^a::cells(::|$)"},
               {"job": "doors", "family": "payload", "owner": "^a", "name": "bytes"},
               {"job": "doors", "owner": "^a"}],
        "pico": [{"job": "doors", "owner": "^src/api/"}],
        "ceilings": {}}}
    job_keys_ = job_keys(jobs_table)
    job_rows_ = job_rows(jobs_table, "wz")
    families_ = job_families(jobs_table)
    expect("a ledger's job keys are each job, its families and its other family, and other last",
           job_keys_ == ["doors", "doors/payload", "doors/other", "heap", "other"])
    expect("a byte goes to the first row its owner and its body's names match; a job's byte no "
           "family row places is its other family, and a byte no row places is the job other",
           job_of(job_rows_, families_, "a::cells", ["x"]) == ("heap", None)
           and job_of(job_rows_, families_, "a::b", ["z_bytes_len"]) == ("doors", "payload")
           and job_of(job_rows_, families_, "a::b", ["z_put"]) == ("doors", "other")
           and job_of(job_rows_, families_, "b::c", ["z_bytes_len"]) == ("other", None))

    def job_piece(owner_: str, name: str, size: int) -> Piece:
        symbol = Symbol(0, size, name, (owner_,))
        return Piece(Body(0, size, (symbol,), "doors", symbol), size, "/x.rs", owner_, "doors")

    def body_piece(address: int, owner_: str, name: str, size: int) -> Piece:
        symbol = Symbol(address, size, name, (owner_,))
        return Piece(Body(address, size, (symbol,), "driver", symbol), size, "/x.rs", owner_,
                     "driver")

    long_ = "<a::State<" + "b::Face<c::Links>, " * 20 + ">>::open_group"
    found_ = matching_bodies(
        [body_piece(1, "a::state", "_Rx", 30), body_piece(1, "b::other", "_Rx", 50),
         body_piece(2, "a::faces", "_Ry", 7), body_piece(3, "c::codec", "_Rz", 9)],
        {"_Rx": long_, "_Ry": "a::faces::step"}, re.compile(r"open_group|^a::faces$"))
    shown_ = body_lines("wz", re.compile("x"), found_)
    expect("--bodies lists every body an owner or its demangled name matches, its bytes over "
           "every owner, its owners largest first, and its name uncut",
           [(row["bytes"], row["owners"], row["name"]) for row in found_]
           == [(80, [("b::other", 50), ("a::state", 30)], long_),
               (7, [("a::faces", 7)], "a::faces::step")]
           and shown_[0].endswith("2 bodies whose owner or name matches 'x', 87 B")
           and shown_[1] == f"          80  b::other 50 + a::state 30  {long_}")
    # Red if a part of one case reads another case, or a name that is no part is taken.
    case_part = parse_request(["g", "--check", "--part", "case-pico-client-coop-nostd"])
    expect("a part of one case reads that case alone, and a name that is no part is refused",
           isinstance(case_part, Request) and case_part.shard == "case-pico-client-coop-nostd"
           and shard_case_ids("case-pico-client-coop-nostd") == ["pico-client-coop-nostd"]
           and parse_request(["g", "--check", "--part", "case-no-such-case"]) == 2
           and parse_request(["g", "--check", "--part", "case-pico-client", "--shards", "2"]) == 2)
    expect("--bodies goes with --explain of a case's library alone, and as a regular expression",
           parse_request(["g", "--check", "--bodies", "a"]) == 2
           and parse_request(["g", "--explain", "--bodies", "("]) == 2
           and parse_request(["g", "--explain", "--dll", "x.dll", "--bodies", "a", "c"]) == 2)
    expect("--lines goes with --explain of a case's library alone, and as a regular expression",
           parse_request(["g", "--measure", "--lines", "a"]) == 2
           and parse_request(["g", "--explain", "--lines", "["]) == 2
           and parse_request(["g", "--explain", "--dll", "x.dll", "--lines", "a", "c"]) == 2)
    # CONTROL: the patterns those refusals turn on are read where they belong.
    expect("--bodies and --lines are read by --explain of a case's library",
           parse_request(["g", "--explain", "--bodies", "a", "--lines", "b", "c"])
           == Request("explain", ("c",), None, Listings(re.compile("a"), re.compile("b"))))

    # --lines: a body's bytes by file and line, read as the owners are. The body holds its own
    # lines, runtime code inlined at line 8, bytes of no line its frame holds, and bytes past
    # every span and frame.
    lrules_ = Rules((), {"wz_x": "x"}, "::")
    lbodies_, _ = place_bodies([Symbol(0x10, 0x34, "_Rl", ("wz_x::lib",))], lrules_, ["x"])
    lspans_ = to_frames(
        [Span(0x10, 0x18, wz_rs, line=5), Span(0x18, 0x20, wz_rs, line=7),
         Span(0x20, 0x28, ptr_rs, line=900), Span(0x28, 0x2C, None),
         Span(0x2C, 0x30, wz_rs, line=5)],
        [Frame(0x10, 0x40, 0, None, wz_rs), Frame(0x20, 0x28, 1, wz_rs, ptr_rs, call_line=8)])
    lsources_ = {wz_rs: ("wz_x::lib", BY_PATH)}
    lpieces_, _ = attribute(lbodies_, lspans_, lsources_, lrules_, ["x"])
    by_line_ = body_line_bytes(lbodies_[0], lspans_, [s.start for s in lspans_])
    by_file_: dict[str | None, int] = {}
    for (source_, _, _), size_ in by_line_.items():
        by_file_[source_] = by_file_.get(source_, 0) + size_
    by_piece_: dict[str | None, int] = {}
    for piece_ in lpieces_:
        by_piece_[piece_.source] = by_piece_.get(piece_.source, 0) + piece_.size
    shown_lines_ = line_lines("wz", re.compile("lib"), lpieces_, lspans_, lsources_,
                              {"_Rl": "wz_x::lib::run"})
    expect("--lines gives a body's bytes by file and line, runtime code inlined at its call's "
           "line, bytes of no line its frame holds the file alone, and each file's lines add up "
           "to the bytes its owner is given",
           by_line_ == {(wz_rs, 5, None): 12, (wz_rs, 7, None): 8, (wz_rs, 8, "core::ptr"): 8,
                        (wz_rs, None, None): 20, (None, None, None): 4}
           and f"             8  wz_x::lib  {wz_rs}:8  [core::ptr]" in shown_lines_
           and by_file_ == by_piece_ == {wz_rs: 48, None: 4}
           and shown_lines_[1] == "          52 B  wz_x::lib::run"
           and shown_lines_[2] == f"            20  wz_x::lib  {wz_rs}:-"
           and shown_lines_[-1]
           == "             4  (no source line or frame: by the body's symbols)")

    read_job_ = job_bytes([job_piece("a::cells", "c", 4), job_piece("a::b", "z_bytes_len", 5),
                           job_piece("a::b", "z_put", 6), job_piece("b::c", "y", 7)],
                          job_rows_, families_, job_keys_, {})
    by_job_ = read_job_.jobs
    expect("a side's bytes sum by job and by family, and an owner no row places is counted in "
           "other, not dropped",
           by_job_ == {"doors": 11, "doors/payload": 5, "doors/other": 6, "heap": 4, "other": 7})
    expect("a side's bytes sum by the row that placed them, in the table's order, a byte no row "
           "places in none",
           read_job_.rows == (4, 5, 6))

    # A site (a lock wrapper, a cell's access) inlined into other code is that code's job, and
    # moves no area; its own code left out of line keeps its owner.
    sowners_ = {site_rs: ("wz_sync", BY_PATH), guard_rs: ("wz_sync::guard", BY_PATH),
                a_rs: ("wz_x::a", BY_PATH)}
    sites_ = re.compile(r"^wz_sync(::guard)?$")
    expect("a site's bytes are read by the first owner they are inlined into that is no site's, "
           "and a site's own code, another owner's bytes, a caller whose owner is not read and a "
           "side with no sites by none",
           site_caller((a_rs,), "wz_sync", sowners_, sites_) == "wz_x::a"
           and site_caller((guard_rs, a_rs), "wz_sync", sowners_, sites_) == "wz_x::a"
           and site_caller((guard_rs,), "wz_sync", sowners_, sites_) is None
           and site_caller((), "wz_sync", sowners_, sites_) is None
           and site_caller((c_rs, a_rs), "wz_sync", sowners_, sites_) is None
           and site_caller((a_rs,), "wz_x::a", sowners_, sites_) is None
           and site_caller((a_rs,), "wz_sync", sowners_, None) is None)
    srules_ = Rules((), {"wz_x": "x", "wz_sync": "sys"}, "::")
    sbodies_, _ = place_bodies([Symbol(0x1000, 0x20, "_Ra", ("wz_x::a::f",)),
                                Symbol(0x1100, 0x10, "_Rs", ("wz_sync::lock",))],
                               srules_, ["x", "sys"])
    sspans_ = [Span(0x1000, 0x1010, a_rs), Span(0x1010, 0x1018, site_rs, callers=(a_rs,)),
               Span(0x1018, 0x1020, site_rs, callers=(guard_rs, a_rs)),
               Span(0x1100, 0x1110, site_rs)]
    sited_, sused_ = attribute(sbodies_, sspans_, sowners_, srules_, ["x", "sys"], sites_)
    unsited_, uused_ = attribute(sbodies_, sspans_, sowners_, srules_, ["x", "sys"])
    srows_ = job_rows({"jobs": {"wz": [{"job": "session", "owner": "^wz_x"},
                                       {"job": "system", "owner": "^wz_sync"}]}}, "wz")
    skeys_ = ["session", "system", "other"]
    expect("a site inlined into a function is that function's job and its own body the site's, "
           "where no sites leave every byte its owner's job, and the areas read alike",
           job_bytes(sited_, srows_, {}, skeys_, {}).jobs
           == {"session": 0x20, "system": 0x10, "other": 0}
           and job_bytes(unsited_, srows_, {}, skeys_, {}).jobs
           == {"session": 0x10, "system": 0x20, "other": 0}
           and tally_pieces(sited_, sused_, ["x", "sys"]).by_area
           == tally_pieces(unsited_, uused_, ["x", "sys"]).by_area == {"x": 0x10, "sys": 0x20}
           and [(p.size, p.caller) for p in sited_ if p.owner == "wz_sync"]
           == [(0x10, "wz_x::a"), (0x10, None)])

    # A row's name is read against the demangled names --bodies shows: a v0 mangling writes an
    # identifier after its length, which no word boundary precedes.
    group_rows_ = {"jobs": {"wz": [
        {"job": "multicast", "owner": "^a::state$", "name": "\\bopen_group\\b",
         "places_in": ["c"]},
        {"job": "tasks", "owner": "^a::state$"}]}}
    group_mangled_ = "_RNvMNtCs4fqI2P2rA04_1a5stateNtB2_5State10open_group"
    group_piece_ = [job_piece("a::state", group_mangled_ + ".llvm.42", 9)]
    group_keys_ = ["multicast", "tasks", "other"]
    group_read_ = job_bytes(group_piece_, job_rows(group_rows_, "wz"), {}, group_keys_,
                            {group_mangled_: "<a::state::State>::open_group"})
    group_unread_ = job_bytes(group_piece_, job_rows(group_rows_, "wz"), {}, group_keys_, {})
    expect("a job row's name matches the demangled name of a v0 symbol, its clone suffix cut, "
           "where the mangled text alone falls through to the owner's next row",
           group_read_.jobs == {"multicast": 9, "tasks": 0, "other": 0}
           and group_read_.rows == (9, 0)
           and group_unread_.jobs == {"multicast": 0, "tasks": 9, "other": 0})
    tag_rows_ = {"jobs": {"wz": [
        {"job": "doors", "family": "ownership", "owner": "^a$", "name": "closure|_drop"},
        {"job": "doors", "owner": "^a$"}]}}
    tag_names_ = {"_Rc": "<a::Answerer>::answer::{closure#0}",
                  "_Rs": "<a::make::{closure#1} as core::ops::FnOnce>::call_once::{shim:vtable#0}",
                  "_Rd": "a::closure_drop",
                  "_Rg": "core::ptr::drop_glue::<a::closures::Held>"}
    tag_read_ = job_bytes([job_piece("a", "_Rc", 1), job_piece("a", "_Rs", 2),
                           job_piece("a", "_Rd", 4), job_piece("a", "_Rg", 8)],
                          job_rows(tag_rows_, "wz"), {"doors": ["ownership"]},
                          ["doors", "doors/ownership", "doors/other", "other"], tag_names_)
    expect("a demangler's tag for what has no name in the source ({closure#0}, {shim:vtable#0}) "
           "matches no row's name, where a name of the source and a generic argument do",
           tag_read_.jobs == {"doors": 15, "doors/ownership": 12, "doors/other": 3, "other": 0})
    narrowed_ = job_rows(group_rows_, "wz")
    idle_c_, said_c_ = name_rows("c", "wz", narrowed_, group_unread_.rows)
    idle_d_, _ = name_rows("d", "wz", narrowed_, group_unread_.rows)
    expect("a row narrowed by name that places no byte of a case its places_in names is a "
           "finding, of a case it does not name none, and each such row's bytes are said",
           len(idle_c_) == 1 and idle_c_[0].startswith("wz job row 0 (multicast, name ")
           and idle_d_ == [] and name_rows("c", "wz", narrowed_, group_read_.rows)[0] == []
           and said_c_ == ["the wz job rows narrowed by name, the bytes each placed: "
                           "row 0 multicast 0"]
           and name_rows("c", "wz", narrowed_[1:], (9,)) == ([], []))
    expect("the API twin is the one ledger case built from the package's profile",
           like_profile_case(["pico-api-coop-nostd", "pico-client-coop-nostd"])
           == "pico-api-coop-nostd"
           and like_profile_case(["pico-client-coop-nostd"]) is None)
    ceiling_ = {"date": "2026-11-30", "targets": {"doors": 9},
                "wz_at_most": {"doors": 10, "doors/payload": 6, "doors/other": None, "heap": 4,
                               "other": 0}}
    graded_, said_, set_ = grade_jobs("c", ceiling_, by_job_, "2026-12-01")
    expect("a job over its ceiling fails, the job other included, and an unfilled ceiling fails",
           any(f.startswith("c: job doors:") and "over its ceiling 10" in f for f in graded_)
           and any(f.startswith("c: job other:") for f in graded_)
           and any(f.startswith("c: job doors/other:") and "unfilled" in f for f in graded_)
           and not any(f.startswith(("c: job heap:", "c: job doors/payload:")) for f in graded_))
    expect("a reading with a job over its ceiling lowers none: the ceilings printed are the "
           "ledger's, the unfilled filled with the reading, its targets kept, and the jobs under "
           "theirs are said kept",
           any("doors/payload 6 -> 5" in n and "keep them: 2 job(s) read over" in n for n in said_)
           and not any("commit the lower" in n for n in said_)
           and set_ == {"date": "2026-12-01", "targets": {"doors": 9},
                        "wz_at_most": {"doors": 10, "doors/payload": 6, "doors/other": 6,
                                       "heap": 4, "other": 0}})
    passed_, passed_said_, passed_set_ = grade_jobs(
        "c", ceiling_, {"doors": 9, "doors/payload": 5, "doors/other": 6, "heap": 4, "other": 0},
        "2026-12-01")
    expect("a reading with every job within its ceiling prints each ceiling at the lower of it "
           "and the reading (the reading where unfilled), its targets kept",
           [f for f in passed_ if "unfilled" not in f] == []
           and any("doors 10 -> 9" in n and "doors/payload 6 -> 5" in n
                   and "commit the lower" in n for n in passed_said_)
           and passed_set_ == {"date": "2026-12-01", "targets": {"doors": 9},
                               "wz_at_most": {"doors": 9, "doors/payload": 5, "doors/other": 6,
                                              "heap": 4, "other": 0}})
    expect("a case's jobs print one line each, a family under its job",
           len(job_lines(job_keys_, by_job_, dict.fromkeys(job_keys_, 0), ceiling_))
           == len(job_keys_) + 1
           and any(line.split()[1] == "payload"
                   for line in job_lines(job_keys_, by_job_, dict.fromkeys(job_keys_, 0), None)))

    def ceilings_table(values: dict) -> dict:
        return {"jobs": {"ceilings": {"c": {"date": "d", "wz_at_most": values}}}}

    expect("a ceiling moved down or filled passes, and one moved up, unfilled or dropped fails",
           raised_ceilings(ceilings_table({"doors": 10, "heap": 4, "x": None}),
                           ceilings_table({"doors": 9, "heap": 4, "x": 3})) == []
           and len(raised_ceilings(ceilings_table({"doors": 10}),
                                   ceilings_table({"doors": 11}))) == 1
           and len(raised_ceilings(ceilings_table({"doors": 10}),
                                   ceilings_table({"doors": None}))) == 1
           and len(raised_ceilings(ceilings_table({"doors": 10}), ceilings_table({}))) == 1
           and raised_ceilings(None, ceilings_table({"doors": 10})) == [])

    # The ratchet at every landing (module doc).
    expect("a ceiling is lowered to its reading, filled where unfilled, and never raised",
           lowered({"a": 10, "b": None, "c": 5}, {"a": 8, "b": 3, "c": 5})
           == {"a": 8, "b": 3, "c": 5})
    expect("a reading with a job over its ceiling lowers none, fills the unfilled and raises none",
           lowered({"a": 10, "b": None, "c": 5}, {"a": 8, "b": 3, "c": 7})
           == {"a": 10, "b": 3, "c": 5}
           and over_ceilings({"a": 10, "b": None, "c": 5}, {"a": 8, "b": 3, "c": 7}) == ["c"])
    change_id = "Change-Id: I" + "0" * 40
    said_ = size_trailers([
        f"feat: x\n\n- y\n\nSize-Move: c doors/payload -> session 40\nSize-Profile: c\n{change_id}\n",
        "fix: y\n\nSize-Rebase: d\n\n- z\n\nRepays: C1tw\n",
        "fix: z\n\nSize-Move: c a -> b 0\n"])
    expect("the size trailers are read from the last paragraph alone, and a move of no bytes is "
           "no move",
           said_.moves == (("c", "doors/payload", "session", 40),)
           and said_.profiles == frozenset({"c"}) and said_.rebases == frozenset())
    moved_base = ceilings_table({"session": 100, "doors": 60, "doors/payload": 50, "heap": 5})

    def raised(after: dict, trailers: SizeTrailers, profiled: Iterable[str] = ()) -> list[str]:
        return raised_ceilings(moved_base, ceilings_table(after), trailers, profiled)

    move_ = SizeTrailers(moves=(("c", "doors/payload", "session", 40),))
    expect("a move raises its key by at most its bytes and lowers the family it leaves and the "
           "family's job by at least them",
           raised({"session": 140, "doors": 20, "doors/payload": 10, "heap": 5}, move_) == []
           and raised({"session": 120, "doors": 10, "doors/payload": 5, "heap": 4}, move_) == [])
    expect("a raise past a move's bytes, a key it leaves that falls by less, a raise of a key no "
           "move names and a move between keys the case has not are each refused",
           len(raised({"session": 141, "doors": 20, "doors/payload": 10, "heap": 5}, move_)) == 1
           and len(raised({"session": 140, "doors": 20, "doors/payload": 15, "heap": 5}, move_))
           == 1
           and len(raised({"session": 140, "doors": 20, "doors/payload": 10, "heap": 6}, move_))
           == 1
           and any("names ghost" in f for f in raised(
               {"session": 100, "doors": 60, "doors/payload": 50, "heap": 5},
               SizeTrailers(moves=(("c", "ghost", "session", 1),)))))
    expect("a move of the case's profile raises its ceilings only when the change moves the "
           "profile",
           raised({"session": 300, "doors": 60, "doors/payload": 50, "heap": 9},
                  SizeTrailers(profiles=frozenset({"c"})), ["c"]) == []
           and len(raised({"session": 300, "doors": 60, "doors/payload": 50, "heap": 5},
                          SizeTrailers(profiles=frozenset({"c"})))) == 2)
    record_ = {"date": "2026-12-08", "tip": "a" * 40, "why": "w"}
    approved_ = {**record_, "tip": "b" * 40, REBASE_APPROVED: "owner 2026-12-08"}

    def rebased(records: object, session: int = 300, key: str = "rebases") -> dict:
        return {"jobs": {"ceilings": {"c": {"date": "d", key: records, "wz_at_most": {
            "session": session, "doors": 60, "doors/payload": 50, "heap": 5}}}}}

    rebased_ = rebased([record_])
    rebase_ = SizeTrailers(rebases=frozenset({"c"}))
    expect("a first rebase raises a case's ceilings with its record, and a trailer naming a case "
           "the base holds no ceilings of is refused",
           raised_ceilings(moved_base, rebased_, rebase_) == []
           and len(raised({"session": 300, "doors": 60, "doors/payload": 50, "heap": 5},
                          rebase_)) == 2
           and any(f.startswith("ghost:") for f in raised_ceilings(
               moved_base, moved_base, SizeTrailers(rebases=frozenset({"ghost"})))))
    expect("a second rebase raises them only with the owner's decision that allows it, by one "
           "record added after the first",
           raised_ceilings(rebased_, rebased([record_, approved_], 400), rebase_) == []
           and any("rebased already" in f for f in raised_ceilings(
               rebased_, rebased([record_, {**record_, "tip": "b" * 40}], 400), rebase_))
           and any("rebased already" in f for f in raised_ceilings(
               rebased_, rebased([record_, {**approved_, REBASE_APPROVED: "yes"}], 400), rebase_))
           and any("add 2 rebase records" in f for f in raised_ceilings(
               rebased_, rebased([record_, approved_, approved_], 400), rebase_))
           and any("add 0 rebase records" in f for f in raised_ceilings(rebased_, rebased_,
                                                                       rebase_)))
    expect("a rebase record once written is never changed, and none is added without the trailer",
           any("never changed" in f for f in raised_ceilings(
               rebased_, rebased([{**record_, "why": "v"}, approved_]), rebase_))
           and any("no `Size-Rebase` names it" in f for f in raised_ceilings(
               rebased_, rebased([record_, approved_]))))
    expect("a base holding its one record as `rebase`, as the ledger did before the list, is read "
           "as the list of it",
           raised_ceilings(rebased(record_, key="rebase"), rebased([record_, approved_], 400),
                           rebase_) == []
           and raised_ceilings(rebased(record_, key="rebase"), rebased_) == []
           and rebases_of(rebased(record_, key="rebase")["jobs"]["ceilings"]["c"]) == [record_])
    expect("each rebase record states its date, its tip and why, and each after the first the "
           "owner's decision that allowed it",
           rebase_findings("l", "c", [record_, approved_]) == []
           and rebase_findings("l", "c", [{**record_, REBASE_APPROVED: "owner 2026-12-08"}]) == []
           and len(rebase_findings("l", "c", [record_, record_])) == 1
           and len(rebase_findings("l", "c", [{**record_, "tip": "x"}])) == 1
           and len(rebase_findings("l", "c", [record_, {**approved_, REBASE_APPROVED: "owner"}]))
           == 1
           and len(rebase_findings("l", "c", record_)) == 1)
    expect("a case's profile is its registered profile and the preset it starts from",
           profile_paths("pico-api-coop-nostd",
                         lambda path: "# base: zenoh-pico\n" if path.endswith(".conf") else None)
           == [f"{PROFILES_DIR}/{pico_windows_package.LIKE_PROFILE}.conf",
               "configs/zenoh-pico_defconfig"]
           and profile_paths("ghost") == ["scripts/lib/capability_cost_gate.py"])
    blank_ledger = '{\n  "about": "x",\n  "jobs": {\n    "ceilings": {}\n  }\n}\n'
    small = with_ceilings(blank_ledger, {"c": {"date": "2026-12-01", "wz_at_most": {"a": 10, "b": 10},
                                              "targets": {"a": 4}}})
    lower_text_, lower_said_ = lowered_text(small, {"c": {"case": "c", "date": "2026-12-08",
                                                          "jobs": {"a": 8, "b": 10}}})
    expect("the sheriff's lowering writes each ceiling at the lower of it and the reading, with "
           "the reading's day, and changes nothing else; a reading under none changes nothing",
           lower_said_ == ["c: job a 10 -> 8"]
           and _ceilings_of(json.loads(lower_text_)) == {"c": {
               "date": "2026-12-08", "wz_at_most": {"a": 8, "b": 10}, "targets": {"a": 4}}}
           and lower_text_.startswith('{\n  "about": "x",\n  "jobs": {\n    "ceilings": {\n')
           and lowered_text(small, {"c": {"case": "c", "date": "2026-12-08",
                                          "jobs": {"a": 10, "b": 11}}}) == (small, [])
           and lowered_text(small, {"c": {"case": "c", "date": "2026-12-08",
                                          "jobs": {"a": 8, "b": 12}}}) == (small, []))
    expect("a landing that lowers ceilings and changes nothing else lowers only; a raise, a target "
           "moved or a line outside the ceilings does not",
           lowers_only(small, lower_text_) and not lowers_only(lower_text_, small)
           and not lowers_only(small, small.replace('"about": "x"', '"about": "y"'))
           and not lowers_only(small, small.replace('"targets": {"a": 4}', '"targets": {"a": 3}')))
    expect("the reading of a log is the last landing line of each case, other lines ignored",
           landing_readings(
               "noise\n  size-ledger-landing: {\"case\": \"c\", \"date\": \"d\", \"jobs\": {\"a\": 1}}\n"
               "x size-ledger-landing: {\"case\": \"c\", \"date\": \"e\", \"jobs\": {\"a\": 2}}\n"
               "size-ledger-landing: not json\n")
           == {"c": {"case": "c", "date": "e", "jobs": {"a": 2}}})
    o_ = {"c": {"date": "2026-12-01", "wz_at_most": {"a": 10, "b": 10, "d": 10}}}
    a_ = {"c": {"date": "2026-12-02", "wz_at_most": {"a": 8, "b": 9, "d": 10}}}
    b_ = {"c": {"date": "2026-12-03", "wz_at_most": {"a": 9, "b": 10, "d": 12}}}
    merged_, merge_said_ = merged_ceilings(o_, a_, b_)
    expect("ceilings merge key by key: a key one side moved is that side's, a key both lowered "
           "the lower, the date the later",
           merge_said_ == [] and merged_ == {"c": {"date": "2026-12-03",
                                                   "wz_at_most": {"a": 8, "b": 9, "d": 12}}})
    expect("a ceiling one side lowered and the other raised, or both raised, is a conflict",
           len(merged_ceilings(o_, a_, {"c": {"date": "2026-12-01", "wz_at_most": {
               "a": 11, "b": 10, "d": 10}}})[1]) == 1
           and len(merged_ceilings(o_, {"c": {"date": "2026-12-01", "wz_at_most": {
               "a": 10, "b": 10, "d": 13}}}, b_)[1]) == 1)
    with tempfile.TemporaryDirectory(prefix="wz-size-ledger-selftest-") as held_:
        held_path = pathlib.Path(held_)

        def merge_of(ours_text: str, theirs_text: str) -> tuple[int, str]:
            for name, text in (("o", small), ("a", ours_text), ("b", theirs_text)):
                (held_path / name).write_text(text, encoding="utf-8")
            rc_ = merge_files(held_path / "o", held_path / "a", held_path / "b", "ledger", 7)
            return rc_, (held_path / "a").read_text(encoding="utf-8")

        theirs_ = with_ceilings(small.replace('"about": "x"', '"about": "y"'), {"c": {
            "date": "2026-12-09", "wz_at_most": {"a": 10, "b": 7}, "targets": {"a": 4}}})
        rc_merged, text_merged = merge_of(lower_text_, theirs_)
        expect("the ledger's driver merges the text as git does and the ceilings key by key",
               rc_merged == 0 and json.loads(text_merged)["about"] == "y"
               and _ceilings_of(json.loads(text_merged))["c"]["wz_at_most"] == {"a": 8, "b": 7}
               and _ceilings_of(json.loads(text_merged))["c"]["date"] == "2026-12-09")
        rc_refused, _ = merge_of(with_ceilings(small, {"c": {
            "date": "2026-12-01", "wz_at_most": {"a": 12, "b": 10}, "targets": {"a": 4}}}),
            lower_text_)
        expect("the ledger's driver refuses a ceiling both sides changed otherwise than down",
               rc_refused == 1)
    kept_ = grade_jobs("c", {"date": "d", "rebases": [record_], "wz_at_most": {"a": 3}},
                       {"a": 2}, "2026-12-08")[2]
    expect("the ceilings a run prints keep the case's rebase records and its targets",
           kept_ == {"date": "2026-12-08", "wz_at_most": {"a": 2}, "rebases": [record_]})
    expect("a job whose ceiling reached its target prints met, one above it does not",
           job_lines(["a", "b"], {"a": 1, "b": 1}, {"a": 1, "b": 1},
                     {"wz_at_most": {"a": 4, "b": 9}, "targets": {"a": 4, "b": 5}})[1]
           .endswith(" met")
           and not job_lines(["a", "b"], {"a": 1, "b": 1}, {"a": 1, "b": 1},
                             {"wz_at_most": {"a": 4, "b": 9}, "targets": {"a": 4, "b": 5}})[2]
           .endswith(" met"))
    expect("the total is the sum of the jobs, families left out, beside their ceilings' sum",
           "total 7 B of wz's jobs, their ceilings 12 B, their targets not all stated"
           in landing_total_line("c", {"a": 3, "a/x": 2, "b": 4},
                                 {"wz_at_most": {"a": 5, "a/x": 2, "b": 7}, "targets": {"a": 1}}))
    try:
        ledger_text = LEDGER.read_text(encoding="utf-8")
        expect("the committed ledger's ceilings are written as the ledger writer writes them",
               with_ceilings(ledger_text, _ceilings_of(json.loads(ledger_text))) == ledger_text)
    except (OSError, ValueError) as e:
        expect(f"the committed ledger reads ({e})", False)
    if isinstance(committed, dict) and isinstance(committed.get("jobs"), dict):
        def jobs_refused(change: Callable[[dict], object], said: str) -> bool:
            table = json.loads(json.dumps(committed))
            change(table)
            return any(said in finding for finding in ledger_findings(table, cases))

        twin = "pico-api-coop-nostd"
        expect("a job row naming no declared job or family, or no regular expression, is refused",
               jobs_refused(lambda t: t["jobs"]["wz"].append({"job": "ghost", "owner": "x"}),
                            "which is no declared job")
               and jobs_refused(lambda t: t["jobs"]["wz"].append(
                   {"job": "doors", "family": "ghost", "owner": "x"}), "no declared family")
               and jobs_refused(lambda t: t["jobs"]["pico"].append({"job": "doors", "owner": "("}),
                                "no regular expression"))
        expect("a row narrowed by name that names no cases it places bytes in, or names a case "
               "the ledger has not, or one twice, and an owner's row that names cases, are "
               "refused",
               jobs_refused(lambda t: t["jobs"]["wz"].insert(
                   0, {"job": "doors", "owner": "x", "name": "y"}), "is narrowed by name")
               and jobs_refused(lambda t: t["jobs"]["wz"].insert(
                   0, {"job": "doors", "owner": "x", "name": "y", "places_in": ["ghost"]}),
                   "is narrowed by name")
               and jobs_refused(lambda t: t["jobs"]["wz"].insert(
                   0, {"job": "doors", "owner": "x", "name": "y", "places_in": [twin, twin]}),
                   "is narrowed by name")
               and jobs_refused(lambda t: t["jobs"]["wz"].insert(
                   0, {"job": "doors", "owner": "x", "places_in": [twin]}), "and no name"))
        expect("sites that are no object of a regular expression per side are refused",
               jobs_refused(lambda t: t["jobs"].update({"sites": {"wz": "("}}),
                            "sites of wz is no regular expression")
               and jobs_refused(lambda t: t["jobs"].update({"sites": {"ghost": "x"}}),
                                "sites is no object")
               and jobs_refused(lambda t: t["jobs"].update({"sites": ["x"]}),
                                "sites is no object"))
        wz_sites_, pico_sites_ = job_sites(committed, "wz"), job_sites(committed, "pico")
        expect("the committed sites are the lock wrappers and the cells on both sides, not the "
               "platform's own code",
               wz_sites_ is not None and pico_sites_ is not None
               and all(wz_sites_.search(o) for o in (
                   "wz_host_sync", "wz_host_sync::in_place", "wz_session_core::runtime_cell"))
               and not any(wz_sites_.search(o) for o in (
                   "wz_host_sync::unix", "wz_session_core::runtime_cells", "wz_session_core"))
               and all(pico_sites_.search(o) for o in (
                   "include/zenoh-pico/session/utils.h", "include/zenoh-pico/collections/atomic.h"))
               and not any(pico_sites_.search(o) for o in (
                   "src/collections/atomic.c", "src/system/unix/system.c",
                   "include/zenoh-pico/utils/pointers.h")))
        # The counts of a value's holders are zenoh-pico's `src/collections/refcount.c`, and where a
        # datagram was sent is read by the sockets of the links.
        committed_rules_ = side_rules(committed, "wz")
        committed_rows_ = job_rows(committed, "wz")

        def placed_(owner_label: str) -> tuple[str | None, str]:
            rule = owner_rule(committed_rules_, owner_label)
            return (committed_rules_.owners.get(rule) if rule is not None else None,
                    job_of(committed_rows_, families_, owner_label, ["x"])[0])

        expect("the committed ledger places the ownership kernel beside zenoh-pico's counts and the "
               "read of a datagram's destination beside the sockets",
               all(placed_(o) == ("language", "collections") for o in (
                   "wz_own", "wz_own::count", "wz_own::owed", "wz_own::under", "wz_own::claim"))
               and all(placed_(o) == ("driver", "links") for o in (
                   "wz_dgram_dest", "wz_dgram_dest::posix", "wz_dgram_dest::windows")))
        expect("a declared job no wz row places, and a ledger with no jobs, are refused",
               jobs_refused(lambda t: t["jobs"]["ids"].append({"id": "lonely", "title": "l"}),
                            "no wz row places the job 'lonely'")
               and jobs_refused(lambda t: t.pop("jobs"), "jobs is no object"))
        expect("ceilings of no case of the ledger, or missing a job, are refused",
               jobs_refused(lambda t: t["jobs"]["ceilings"].update(
                   {"ghost": t["jobs"]["ceilings"][twin]}), "which is no case of the ledger")
               and jobs_refused(lambda t: t["jobs"]["ceilings"][twin]["wz_at_most"].pop(JOB_OTHER),
                                "state exactly every job"))
        held_ceilings = committed["jobs"]["ceilings"]
        expect("the committed ledger holds the twin and the nostd client to a ceiling for every "
               "job, the doors' families unfilled until measured, and the twin's doors targets "
               "sum to zenoh-pico's doors as the design read them, with its open of a session",
               {twin, "pico-client-coop-nostd"} <= set(held_ceilings)
               and all(type(held_ceilings[c]["wz_at_most"][key]) is int
                       for c in (twin, "pico-client-coop-nostd")
                       for key in job_keys(committed) if "/" not in key)
               and sum(t for key, t in held_ceilings[twin]["targets"].items()
                       if key.startswith("doors/")) == 34_067)
        expect("the twin's job targets are zenoh-pico's bytes of each job, which sum to its "
               "reading of 302,040 B, a target for every job",
               all(key in held_ceilings[twin]["targets"]
                   for key in job_keys(committed) if "/" not in key)
               and sum(t for key, t in held_ceilings[twin]["targets"].items() if "/" not in key)
               == 302_040)

    dll_selftest(expect)

    print(f"  size-ledger selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


@dataclass(frozen=True)
class Request:
    """A measuring mode's arguments: the mode without its dashes, the cases it names, the shard it
    runs on, what --explain lists whole, and a Windows case's DLL with its PDB and twin."""
    mode: str
    ids: tuple[str, ...]
    shard: cost.Selection | None
    listed: Listings
    dll: pathlib.Path | None = None
    pdb: pathlib.Path | None = None
    twin: pathlib.Path | None = None


def parse_request(argv: list[str]) -> Request | int:
    """The arguments of the measuring mode `argv[1]`, or 2 with the refusal printed. Read apart
    from main's dispatch, so the selftest holds every refusal without naming a mode's run."""
    parser = argparse.ArgumentParser(prog=f"size_ledger_gate.py {argv[1]}", add_help=False)
    parser.add_argument("--shards", type=int)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--part")
    parser.add_argument("--dll")
    parser.add_argument("--pdb")
    parser.add_argument("--twin")
    parser.add_argument("--bodies")
    parser.add_argument("--lines")
    parser.add_argument("ids", nargs="*")
    try:
        args = parser.parse_intermixed_args(argv[2:])
    except SystemExit:
        return 2
    patterns: dict[str, re.Pattern[str]] = {}
    for flag, given in (("--bodies", args.bodies), ("--lines", args.lines)):
        if given is None:
            continue
        if argv[1] != "--explain" or args.dll is not None:
            print(f"  size-ledger: {flag} is read by --explain of a case's library",
                  file=sys.stderr)
            return 2
        try:
            patterns[flag] = re.compile(given)
        except re.error as e:
            print(f"  size-ledger: {flag} is no regular expression ({e})", file=sys.stderr)
            return 2
    listed = Listings(patterns.get("--bodies"), patterns.get("--lines"))
    if args.dll is None and (args.pdb is not None or args.twin is not None):
        print("  size-ledger: --pdb and --twin go with --dll", file=sys.stderr)
        return 2
    if args.dll is not None:
        if (argv[1] != "--explain" or len(args.ids) != 1 or args.part is not None
                or args.shards is not None or args.shard is not None):
            print("  size-ledger: --dll is read by --explain, for one Windows case, on no shard",
                  file=sys.stderr)
            return 2
        return Request(argv[1][2:], tuple(args.ids), None, listed, pathlib.Path(args.dll),
                       None if args.pdb is None else pathlib.Path(args.pdb),
                       None if args.twin is None else pathlib.Path(args.twin))
    shard: cost.Selection | None = None
    if argv[1] == "--per-feature" and (args.part is not None or args.shards is not None
                                       or args.shard is not None):
        print("  size-ledger: --per-feature reads its chains on one host, not on a shard",
              file=sys.stderr)
        return 2
    if args.part is not None:
        if args.shards is not None or args.shard is not None:
            print("  size-ledger: give a part or --shards N --shard K, not both", file=sys.stderr)
            return 2
        try:
            cost.part_cases(args.part, {}, [])
        except ValueError as e:
            print(f"  size-ledger: {e}", file=sys.stderr)
            return 2
        shard = args.part
    elif args.shards is not None or args.shard is not None:
        if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
            print("  size-ledger: give --shards N and --shard K with 0 <= K < N", file=sys.stderr)
            return 2
        shard = (args.shards, args.shard)
    if argv[1] == "--landing" and (not args.ids or shard is not None):
        print("  size-ledger: --landing reads the cases it names, on no shard", file=sys.stderr)
        return 2
    return Request(argv[1][2:], tuple(args.ids), shard, listed)


def main(argv: list[str]) -> int:
    modes = ("--check", "--measure", "--explain", "--landing", "--per-feature", "--selftest",
             "--ceilings", "--merge")
    if len(argv) < 2 or argv[1] not in modes or (argv[1] == "--selftest" and len(argv) != 2):
        print(__doc__, file=sys.stderr)
        return 2
    if argv[1] == "--selftest":
        return cmd_selftest()
    if argv[1] == "--ceilings":
        ends = argv[2].split("..") if len(argv) == 3 else []
        if len(ends) != 2 or not all(ends):
            print("  size-ledger: --ceilings takes one range, BASE..HEAD", file=sys.stderr)
            return 2
        return cmd_ceilings(ends[0], ends[1])
    if argv[1] == "--merge":
        marker = [a for a in argv[2:] if a.startswith("--marker-size=")]
        paths = [a for a in argv[2:] if not a.startswith("--marker-size=")]
        if len(paths) != 4 or len(marker) > 1 or not all(
                m.removeprefix("--marker-size=").isdigit() for m in marker):
            print("  size-ledger: --merge takes BASE OURS THEIRS PATH [--marker-size=N]",
                  file=sys.stderr)
            return 2
        size = int(marker[0].removeprefix("--marker-size=")) if marker else 7
        return merge_files(pathlib.Path(paths[0]), pathlib.Path(paths[1]),
                           pathlib.Path(paths[2]), paths[3], size)
    request = parse_request(argv)
    if isinstance(request, int):
        return request
    sys.stdout.reconfigure(line_buffering=True)
    if request.dll is not None:
        return cmd_explain_dll(request.ids[0], request.dll, request.pdb, request.twin)
    if request.mode == "per-feature":
        return cmd_per_feature(request.ids)
    return cmd_run(mode=request.mode, shard=request.shard, only=request.ids,
                   listed=request.listed)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
