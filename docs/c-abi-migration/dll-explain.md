# Windows DLL by area: the size ledger read from a PDB (lane dll-explain)

Status: design and tooling of lane dll-explain (branch `dll-explain-1128`). Nothing here was
built, run or measured by this lane: the reader and the mode it adds were written against the
formats as documented and as LLVM and `lld-link` write them, and are held by a selftest on
synthetic input; their first reading of a real DLL is main's (section 9). Figures quoted from
other documents keep their source.

It extends `scripts/lib/size_ledger_gate.py` (the size ledger, `docs/c-abi-architecture.md`
P9) with an additive mode, and `docs/c-abi-migration/arch-win-ext.md` (section 2.3, the release
DLL by crate, read from `llvm-pdbutil` text) with the reading that section could not give.

## 1. What is missing

The closure table (`docs/size/readings/closure.md`, branch `closure-table-1128`) holds four Windows size rows above
1 whose residue no design owns: `pico-api-windows-x64` and `-x86` ("the Windows-only excess over
the Linux twin (no area reading of the DLL)") and `pico-release-windows-x64` and `-x86` ("the
DLL's excess over its Linux twin beyond loop and function padding (unwind data the x64 dispatch
reads, ...) has no attribution by area"). On the readings that table quotes, the like-for-like
DLL reads 1,072,858 bytes of text (2026-11-25) and its Linux twin `pico-api-coop-nostd` 933,265
(2026-11-27), both rows of `deploy/pico_host_ceiling.json`: about 140 KB, of which no figure says
how much is code, in which area, and how much is the PE format's own.

What exists:

- the Linux ledger reads the twin by area (`deploy/size_ledger.json`, case
  `pico-api-coop-nostd`), each byte by the source file its line table names, with the frames
  rule for inlined runtime code and for code of no line (`size_ledger_gate.py`, "Who wrote a
  byte");
- `arch-win-ext.md` 2.3 reads the release DLL's function bytes by the FIRST PATH SEGMENT of each
  body's name (a crate), from `llvm-pdbutil dump --symbols`: no line table, so the bytes a body
  inlines from other crates stay in its own crate, which is the reading the ledger left behind on
  2026-11-25 because it moved bytes across areas unseen;
- `arch-win-ext.md` 2.4 names three reasons the Windows row reads more (the case, the ruler, the
  denominator) and estimates the ruler's part (about 30 bytes a body), without a measured split.

## 2. What the reading gives

`size_ledger_gate.py --explain --dll DLL CASE` reads one Windows DLL and its PDB and prints, and
keeps as `size-ledger/explain-CASE.json` under the cost gate's target directory:

1. **The DLL's function bytes by the ledger's areas**, by the ledger's rules
   (`deploy/size_ledger.json` `rules.wz`, `areas`) and the ledger's own placing functions
   (`attribute`, `to_frames`, `place_bodies`, `explain_area`): the same owners, files, bodies
   and generic copies the Linux `--explain` prints for an area, so a Windows area and the twin's
   same area are one quantity read from two builds.
2. **The bridge from the row to the functions**: the row's text (`pico_windows_package.pe_sizes`,
   every section loaded read-only) split by the linker's section groups into function bytes,
   bytes of functions with no debug record, fill between functions, other code outside every
   function, the unwind table (`.pdata`), the unwind records (`.xdata`), the import and export
   tables, other read-only data and the section bytes outside every group. The parts add up to
   the row exactly; the selftest holds that.
3. **The excess over the Linux twin** (for `pico-api-windows-x64` and `-x86`, whose twin is the
   ledger case built from the same profile): per area, the DLL's bytes against the twin's, and,
   when the twin's own explain report is given, per owner within each area; then the row's
   excess split into the function bytes' and the rest's.

It grades nothing and writes no row: the Windows ceiling rows stay `pico_windows_package.py`'s,
and the ledger's rows stay Linux's.

## 3. Where each fact of the Linux reading is in a PDB

The Linux ledger reads DWARF; a DLL's debug information is CodeView in a PDB (an MSF 7.00
container of streams). The rule is the ledger's; only where each fact is read from changes:

| fact the rule needs | DWARF (Linux) | PDB (Windows) |
|---|---|---|
| a body: an address and its bytes | `nm -S` text symbol | a procedure record (`S_GPROC32`, `S_LPROC32`, their `_ID` and `_DPC` forms) of a module's symbol stream: its segment, offset and code size |
| the names the name rules read | every `nm` name of the address | the procedure names of the address and the public names (`S_PUB32` of the symbol record stream) at it |
| the source of a byte, innermost | the `.debug_line` row that covers it | the binary annotations of the deepest inline site (`S_INLINESITE`, `S_INLINESITE2`) whose ranges cover it; else the procedure's line block (`DEBUG_S_LINES`) row that covers it |
| a byte of no source line | a row of line 0, or no row | a row or annotation of line 0, `0xFEEFEE` or `0xF00F00` (the hidden-line markers), or none |
| a function's frame | `DW_TAG_subprogram` ranges | the procedure's own range, depth 0 |
| an inlined call's frame | `DW_TAG_inlined_subroutine` ranges | each range of an inline site, its depth the number of sites it is nested in |
| the file of an inlined call | `DW_AT_call_file` | the file the enclosing frame's rows (the procedure's lines, or the parent site's annotations) give the call's first byte |
| the file a function is declared in | `DW_AT_decl_file` | an inlinee's `DEBUG_S_INLINEELINES` entry; a procedure's first line block |
| a file's name | the line table's file entry | the module's `DEBUG_S_FILECHKSMS` entry, whose name is in the `/names` stream |
| the code sections | `SHF_EXECINSTR` | the DLL's section table (`IMAGE_SCN_CNT_CODE`, `IMAGE_SCN_MEM_EXECUTE`) |

Two properties of CodeView make that table correct, and the reader relies on both:

- A procedure's line block describes the outermost function only. LLVM writes each byte inlined
  into it as the location of the CALL in that function (`CodeViewContext::getFunctionLineEntries`
  synthesises the inlined-at location for a child site's code), and each inline site's
  annotations do the same for the sites nested in it. So the innermost source of a byte is the
  deepest site that covers it, and the file of a call is what the enclosing frame's rows say at
  the call's first byte: the two DWARF facts, read from one structure.
- The annotations' code offsets are from the start of the PROCEDURE (LLVM starts their label at
  the function's), and a site's starting file and line are its inlinee's declaration, which the
  module's inlinee lines state.

Segment `k` of a record is section `k` of the DLL (the identity section map `lld-link` and
`link` write), so an address is the section's RVA plus the offset. The DLL and the PDB are paired
by the DLL's CodeView debug record (`RSDS`: the PDB's GUID and age, read from the debug
directory) against the PDB information stream's; a PDB of another build is refused, never read.

## 4. Bodies, names and owners on Windows

- **One body per address.** `lld-link /OPT:ICF` folds identical functions, and each folded
  function keeps its procedure record at the kept body's address. As the Linux ledger counts the
  names of one address as one body at its largest size, so does this reading; the body's lines and
  frames are those of the FIRST procedure record at its address in the DBI module order (each
  record of a folded body describes the same bytes, and the first is a fixed choice).
- **A public with no procedure** (code a module was built without debug information for: the
  compiler's assembly helpers) is a body sized to the next body or its section's end, less the
  int3 or zero fill before it; a public inside a procedure's code is no body of its own. It has no line and no frame, so its bytes go by its names (`symbol_piece`):
  a name rule, else unattributed, counted and printed as the Linux reading counts them.
- **Owners from names.** A procedure's name in a PDB is the debugger's qualified name, not a
  mangled one: `wz_session_core::tx_buf::impl$3::write_wire<...>`, an enum's inherent method
  `enum2$<wz_x::m::E>::f`. The symbol reading's owner of such a name is its path with the generic
  arguments, the anonymous segments (`impl$N`, `closure$N`) and the debugger's type wrappers
  removed, which is the module that wrote an impl as v0 names it. A public that is a v0 name
  (`_R...`, `__R...` on x86) is read by the ledger's v0 reader. This is the symbol reading only;
  the byte reading goes by files.
- **Owners of files.** A PDB keeps the build's own paths: a Windows checkout (`C:\...\crates\...`),
  the cargo home, and the standard library as `/rustc/<hash>\library\...`. Each name is read with
  `/` for `\` and `..` resolved, so the ledger's standard library and language runtime patterns
  read it unchanged. The checkout the binary names is found from the names themselves: the prefix
  before `crates/<dir>/` or `out/<dir>/` where `<dir>` is a directory of this checkout's, the one
  most files share; the cargo home is the prefix before `registry/src/`, standing for this host's
  (`CARGO_HOME`, else `~/.cargo`). A file under either is read by the ledger's `RustSources`; a
  registry crate this host has no manifest of is read from its path's shape
  (`registry/src/<index>/<name>-<version>/src/<module path>`), as the standard library's vendored
  crates are. So a DLL built on a hosted runner reads on any host with a checkout of its commit.
- **Crates only Windows links.** `wz_msvc_runtime` (the C runtime the library defines) and
  `wz_capi_pico_lib` (the DLL's root crate) have no owner rule: their bytes read as unclassified,
  by owner, which is the reading's answer to "how much of the excess is the C runtime". Placing
  them in an area is a rule of `deploy/size_ledger.json`, the owner's; this lane adds none.

## 5. The bridge

Each section the row counts is split by the linker's section groups: the linker module of the PDB
(`* Linker *`) holds an `S_SECTION` for each output section and an `S_COFFGROUP` for each group
of input sections of one name within it (`.text$mn`, `.rdata`, `.xdata`, `.edata`,
`.idata$5`, ...), with its offset and size. A section with no group record (a linker that writes
none) is one group of its own name.

| kind | what it is | read from |
|---|---|---|
| functions | the bodies with a procedure record | the bodies inside a code group |
| functions with no debug record | the bodies of a public alone | the same |
| fill between functions | `int3` (`0xCC`) and zero bytes outside every body in a code group: function alignment (`arch-win-ext.md` step W2) | the DLL's bytes |
| other code | any other byte outside every body in a code group: a thunk the linker writes | the DLL's bytes |
| unwind table | `.pdata`: 12 bytes a function on x64; x86 has no section of it | the section |
| unwind records | the `.xdata` groups | the groups |
| import tables | the `.idata$*` groups | the groups |
| export table | the `.edata` groups | the groups |
| other read-only data | every other group (constants, string literals, jump tables, panic locations) | the groups |
| outside every group | alignment between groups in a section | the section's size less its groups' |

Read-only data is read by group only. Its constants carry no record of their own in the PDB (LLVM
writes none for a private global), and fat LTO makes the whole library one module, so the section
contributions of the DBI stream say nothing of who wrote them. That is the one residue of this
reading (section 8).

## 6. The twin

The twin of a Windows case is the ledger case built from the same profile: the case of
`capability_cost_gate.py` whose `features_from` is `pico_windows_package.LIKE_PROFILE`, today
`pico-api-coop-nostd`, which is the twin of `pico-api-windows-x64` and `pico-api-windows-x86`.
The release DLL and the `-with-DOOR` rows have no Linux case and read without a twin.

- **By area**: the twin's explain report when it is given (`--twin FILE`) or found where the
  Linux `--explain pico-api-coop-nostd` keeps it; else the ledger's committed reading of each of
  the twin's areas, with its date. A report gives owners, so each area's excess is listed owner by
  owner, the largest first; the committed rows give area totals alone.
- **The row**: the twin's text is its row of `deploy/pico_host_ceiling.json`, with its date. The
  DLL's excess is split into the functions' (the sum of the area excesses, the unclassified and
  the unattributed) and the rest's (the DLL's bytes that are no function, less the twin's text
  that is no function: its row less its function bytes). The dates of the three sources are
  printed beside the figures, since a row older than the DLL's commit moves the split.

## 7. Command and where it runs

```sh
python3 scripts/lib/size_ledger_gate.py --explain --dll DLL [--pdb PDB] [--twin JSON] CASE
```

`CASE` is a Windows ceiling or feature case (`pico_windows_package.CEILING_CASES`,
`FEATURE_CASES`); the DLL's machine must be its width's. `--pdb` defaults to the DLL's name with
`.pdb`. Exit 0 when the DLL is read, 1 when it or its PDB cannot be read or do not belong
together, 2 on a usage error. The reader is the standard library alone, so it runs on pc3-win and
on Linux alike.

On pc3-win, the like-for-like DLL of a commit: the build from `crates/` (`arch-win-ext.md` 2.5's,
with the debug information on so the PDB names every body), then the reading from the checkout:

```sh
CARGO_PROFILE_CAPI_NOSTD_DEBUG=full cargo rustc -p wz-capi-pico-lib --lib \
  --target x86_64-pc-windows-msvc --no-default-features --features <the host-peer list> \
  --profile capi-nostd --config .cargo/capi-nostd.toml --target-dir target/api-x64 \
  -- -C link-arg=/Brepro -C link-arg=/PDBALTPATH:%_PDB%
python scripts/lib/size_ledger_gate.py --explain --twin explain-pico-api-coop-nostd.json \
  --dll crates/target/api-x64/x86_64-pc-windows-msvc/capi-nostd/deps/wz_capi_pico.dll \
  pico-api-windows-x64
```

The twin's report is the one a Linux host writes with `--explain pico-api-coop-nostd` at the same
commit, copied over. On Linux, a hosted package's release DLL and PDB (`bin/` of the package)
read the same way against `pico-release-windows-x64`.

## 8. What it cannot say yet, and the steps after

- **Read-only data by area** (section 5): needs a record per constant, which the PDB has not.
  The step that would give it is a link map (`/MAP` of `lld-link`, which names each input
  section's symbol) or the object file before the link; neither is in this lane.
- **The reference's own areas**: zenoh-pico's DLL is built by `size_ceiling.ps1` without a PDB.
  Built with `/Zi` and `/DEBUG` beside an explicit `/OPT:REF,ICF` (`/DEBUG` alone turns both
  off), the same reader reads it by file, and the Windows ledger could hold both sides by area as
  Linux does. That is a change of the reading's build and of its row's comparison, the owner's.
- **The doors' rows**: `--size-features` builds several `-with-DOOR` DLLs in turn into each of its
  target directories; reading each by area means calling this mode on the copy it keeps of each.

## 9. Verification (main's)

1. `python3 scripts/lib/size_ledger_gate.py --selftest`: every arm passes, the new arm among
   them (section 10).
2. On run 45923879841's release DLL x64 and its PDB (`arch-win-ext.md` 2.3 read 3,020 bodies of
   1,520,749 bytes from it with `llvm-pdbutil`, one body per address): `--explain --dll` against
   `pico-release-windows-x64` reads the same count of bodies with a procedure record, and bytes
   equal or above (this reading keeps an address's largest size, the awk of 2.3 its first).
   The bridge's sum equals the row's text the size line prints.
3. On pc3-win, the like-for-like DLL x64 of a commit and the twin's report of the same commit:
   the unattributed bytes are those of bodies with no record alone, every area reads, and the
   excess per area plus the rest equals the DLL's text less the twin's row.

## 10. The selftest arm

`size_ledger_gate.py --selftest` gains the arm "a Windows DLL by area", on a synthetic DLL and
PDB built in the test (`pdb_facts.build_test_pdb`, a PE image beside it):

- the container: streams read across blocks, a nil stream, bytes that are no container and a
  file shorter than its superblock says refused; the information stream's GUID and age, and
  `/names` found by the named stream map;
- the module stream: a procedure and its nested inline sites with their depths, the line block
  and its file checksums, the inlinee lines, `S_SECTION` and `S_COFFGROUP`; the publics;
- the binary annotations: each opcode that moves the code offset, the file or the line, a gap
  closed by a code length, and a short or unknown opcode refused;
- the placing: a byte of the innermost site's file; a site's call file from its parent; a site of
  a standard library file given to its caller's file; line 0 given to its frame's file; two
  procedures folded at one address read once; a public with no procedure placed by its name;
- the bridge: functions, fill, other code, unwind, imports, exports, data and the rest add up to
  `pe_sizes` text;
- the pairing: a PDB whose GUID or age is not the DLL's is refused, and a DLL of the other width
  than its case's;
- the owners of files: a Windows checkout path, a standard library path written with `\`, and
  a registry crate with no manifest on this host;
- the twin: the excess by area from committed rows and by owner from a report.

## 11. Rejected alternatives

- **`llvm-pdbutil` text** (`arch-win-ext.md` 2.5): not in the pinned toolchain's `llvm-tools`
  (it ships `llvm-nm`, `llvm-objdump`, `llvm-readobj` and no `llvm-pdbutil`), and its dump is
  text made for a reader, whose layout is no interface. The ledger already reads DWARF from the
  build's bytes for the same reason (one rule, no tool's prose in between).
- **DIA or dbghelp**: Windows only, so a hosted package could not be read on Linux, and the
  selftest could not run in Layer C0.
- **A Rust reader (the `pdb` crate)**: a build in a lane that builds nothing, for a tool whose
  every other part is Python.
- **The symbol reading alone** (2.3's): it is the reading the ledger replaced on 2026-11-25,
  because fat LTO moves inlined code across owners.
