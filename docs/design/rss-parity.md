# RSS parity: the main thread's stack and the open's frames of the pico C ABI library

Status: in progress, 2026-12-14.

Read on `dff81b9d55` (2026-12-01). The perf matrix reads arm W (`libwz_capi_pico`, zenoh-pico's preset on the cooperative engine without
`std`) above arm P (zenoh-pico 1.10.2, the same switches) in the resident-set row of every judged
cell. This note reads what the difference is made of, names the largest part's cause in the code,
and lays the structure that removes it. The broader inventory of the resident set is
`docs/c-abi-migration/base-rss.md` and `docs/size/win-budget/rss.md`; this note adds what moved after
them.

## 1. Readings

The run: `scripts/pico-compare.sh perf` on the Linux host, tree `e359527c85`, `PERF_SMAPS=1`,
tcp and multicast, round trip, batching off. `rss_kib` (peak resident set of a cell's two probe
processes, summed) is W 5,230 to 5,290 KiB against P 4,836 to 4,856 in all 21 judged rows, cost
ratio 1.068 to 1.093, every bootstrap interval above 1.

Per process, the parts the probe reads from `/proc/self/smaps` after its role ran (the tcp round
trip cell, 8 bytes; KiB resident; client and server):

| part | W | P | W - P |
|---|---:|---:|---:|
| main thread's `[stack]` | 140, 144 (the whole mapping) | 24, 28 (of a 140 mapping) | +116, +116 |
| anonymous | 152, 200 | 52, 52 | +100, +148 |
| the library | 552, 552 (text 480 of 480, headers 44) | 428, 428 (text 272, headers 132) | +124, +124 |
| brk heap | 24, 20 | 28, 28 | -4, -8 |
| libc and the loader | 1,852, 1,788 | 1,852, 1,844 | 0, -56 |

What each anonymous mapping of W's is, by its size against the build's facts: the session arena
(`wz_host_sync::pages`, one mapping of the plan's reserved bytes: 156 KiB with 92 resident on the
dialer, 388 with 152 on the listener; zenoh-pico keeps its session in its brk heap); the read
thread's stack (8 MiB mapped, 16 resident, P's executor thread 12); the library's `.bss` past its
last file page (10,632 B by `size -A`, the 4 and 8 KiB mappings after the library's `rw-p`). The
156 KiB mapping is not the `.bss`.

## 2. The cause of the stack: two frames of the open

Read from the measured library (`objdump -d` of the run's `lib-W`, prologues and their probe
loops; `addr2line -i` for the copies):

| function | frame | what is in it |
|---|---:|---|
| `registry::PartsAt::init` | 79,800 B | `FaceTable::made_by` built by value, then copied twice (39,424 and 39,600 B) into its place |
| `CoopEngine::assemble` | 42,568 B | `lent_at: MaybeUninit<SessionLent>` (40,280 B), then moved into the engine's place (40,280 B) |

`assemble` calls `lend_session`, which calls `PartsAt::init`, so the two lie on the stack at
once: 122 KB under `z_open`, every page of it written by the frames' stack probes. The main
thread's `[stack]` is then resident whole (140 KiB) and stays so: VmHWM keeps the peak, and the
pages are not given back.

Both frames are one value. The face table of a build that joins groups held its peers' rows inline
(`PeerRows<GROUP_PEERS, FACE_PLACES>`, `rows: [Option<PeerRow>; PN]`): `GROUP_PEERS` is
`MAX_TASKS` (11 under the preset) times `MAX_GROUP_MEMBERS` (32), 352 rows of 112 B, 39,424 B of
the table's 39,600. `made_by` wrote every row as `None`, whose niche is an all-ones word, so each
page of them was written. The same 39 KB then lay in the engine's place in the arena, written at
the open, about 36 KiB of the arena's resident pages. The rows came with the group's members held
as peer rows of the face table (`43f75c1f5b`, `f42ce86df2`, 2026-12-01); the earlier reading of
the main stack, 40 and 36 KiB (`base-rss.md` section 3), predates them.

## 3. The structure: a table's rows lie apart from the table

Every other table of a lent session holds its rows behind a handle to a span the open lends
(`BoundedVec<T, N, Lent>`), so the value that holds the table is a few words whatever its bound,
and its rows are written as they are taken. The peers' rows of the face table were the one table
inline. The fix makes them the same:

- **R1** (`wz-session-core`). `PeerRows<PN, FN, P>` takes the storage policy; its rows are a
  `BoundedVec<Option<PeerRow>, PN, P>`. `PeerRows::lent` takes them from the open's lender,
  `PeerRows::counted` counts them to be taken at the first peer (on use), and `Default` keeps the
  static and growable policies' own rows. A new peer takes a freed row, else the row past the last
  written, pushed then: the rows past the most peers held at once are never written.
  `FaceTable::made_with` takes the rows. The table is the same value whatever `PN`.
- **R2** (`wz-capi-coop`). The face table of a group build holds `PeerRows<.., RowPolicy>`.
  The plan lays a row `face peers` (`ArenaPart::FacePeers`): `MAX_GROUP_MEMBERS` rows for each
  group the config joins (`ArenaPlan::face_peer_rows`), `FACE_PEER_ROW_BYTES` each, so the rows
  are sized by the session's groups and not by the build's bound of tasks; `PartsAt::init` lends
  them and writes the table with them. An on-use session counts the same rows and takes them at
  its first member.

Measured on a build of the library with the run's features at the default limits (`cargo
build -p wz-capi-pico-lib --profile capi-nostd` with `crates/.cargo/capi-nostd.toml`, then
`objdump -d`; the earlier figures are the run's library, section 2): `PartsAt::init` is 728 B,
from 79,800; `assemble` is 12,120 B, from 42,568, of which its `SessionLent` is 9,832 B at those limits (about 856 B under the preset's, 40,280 less
the 39,424 of the rows). No frame of the library is above 12.2 KB.

Expected, to be read by the run of section 5: the main thread's `[stack]` near the 40 KiB read
before the rows came, about -100 KiB a process; the arena about -36 to -40 KiB a process (the
engine's place 39,424 B smaller, every page of which the open wrote; a member's row is written only
as a member comes). About -270 KiB a cell, W near
4,990 KiB against P's 4,846: still above it.

## 4. What remains, largest first

| part | W - P a process, after R2 (estimate) | the structure | where |
|---|---:|---|---|
| library text | +124 | less code in the run's windows: the run's code together (L1, landed, and why it did not hold: section 6) and less of it (L2) | `base-rss.md` section 5, section 6, the size lane |
| session arena | +60 to +110 | rows written when first taken, not at the open (L3) | `base-rss.md` L3 |
| `assemble`'s `SessionLent` | 0 to +4 | the lend written where the engine keeps it, as the parts already are (R3) | `crates/wz-capi-coop/src/engine.rs`, `assemble` |
| read thread's stack | +4 | none planned | |

R3 is a frame of about 1 KB under the preset; it moves the stack by at most one page and is left
for a step of its own. The verdict on the cell is the run's, not this table's.

## 5. The run that reads the steps

Through `bx`, from the repository root:

```
PERF_SMAPS=1 PICO_CMP_PERF_TRANSPORTS=tcp,multicast PICO_CMP_PERF_BATCHING=off \
  PICO_CMP_PERF_WORKLOADS=rtt bash scripts/pico-compare.sh perf 3 8
```

Read `rss_kib` and, per process, `smaps_client` and `smaps_server` of each cell in the run's
`perf.json`: the `[stack]` region, the arena's anonymous region and the library's `r-xp`.

## 6. The library's text: why the laid-out run did not hold

Status: read and fixed in four steps, 2026-12-02, branch `rss-text-1202` on `2ba62534de`. The
perf matrix reads W's library text resident whole: 480 KiB of a 480 KiB executable mapping in every
role, where zenoh-pico's whole 272 KiB mapping is resident (the page maps of a `PERF_SMAPS=1` run:
120 of 120 pages for W, 68 of 68 for P, every tcp and multicast cell). The run-text list (L1,
`crates/wz-capi-pico/link/run-text.ld`) was meant to keep a process's faults inside the windows of
the code it runs; this section reads why it kept none.

### 6.1 Readings

Of the library the matrix built on 2026-12-02 (arm W, `lib-W` of a perf build of `6c7c1fb1e1`,
GNU ld 2.42, rustc 1.97.0), read with `readelf`, `nm` and callgrind profiles of its own probes
(`perf_probe_W`, one process a role, run on the build host outside the matrix: tcp round trip
`ping` and `pong`, tcp throughput `pub` and `sub`, multicast round trip `ping` and `pong`):

| reading | value |
|---|---|
| the list applied to the matrix's build | yes: arm W is the size gate's optimised form (`perf_matrix.bench_case`, `NOSTD_RELEASE_FORM` with `capi-run-text.toml`), linked by GNU ld, and the library holds `.text.run` |
| `.text.run` | 6,447 bytes: 32 of the list's 739 lines name a function of the build |
| executable segment | 493,697 bytes, 1,791 functions; `.rodata` (10.9 KB) is a segment of its own |
| relocations | none on the text (no `TEXTREL`; `.relr.dyn` and `.rela.dyn` write the RW segment) |
| what a role runs, whole functions | 194,184 to 239,439 bytes (tcp `sub` to multicast `pong`) |
| what all six roles run | 291,434 bytes; what every one of them runs, 124,660 |
| what a role runs, instructions | tcp `ping`: 116,623 bytes of instructions in 222,261 bytes of the functions they lie in |

A fault on the text maps the 64 KiB window around it from the page cache
(`fault_around_bytes`), so a process holds every window that holds a byte it ran. A model of that
(each role's functions at their addresses, every window phase of the mapping averaged, the
segment's head and the C runtime's constructor run at the load) reads 488 KiB a process for the
library as linked, against the 480 measured.

### 6.2 Causes, largest first

1. **The list named another build's functions.** The compiler mangles by v0 (RFC 2603), and a v0
   name spells out what the build chose: each crate's disambiguator (a hash of cargo's metadata of
   the crate, which moves with any dependency, feature or compiler change), an impl's place among
   its module's impls, every generic argument (the engine's whole type stack, carried by each of
   its functions), the crate a generic was instantiated in, and back-references by offset.
   `run-text` matched by any characters only a legacy name's `17h<hash>E`, which a v0 name does
   not have, so its lines were the names of the build it traced, and every crate hash moved since:
   32 of 739 lines matched.
2. **Function boundaries move.** Matched by path (step 1 below), the 2026-11-27 list still names a
   function of today's build in 277 of its 639 lines, 127,355 bytes, 35 to 45% of what each role
   runs: in five days of landings the compiler took functions inline and put others out of line
   (`CoopEngine::pump`, `declare_row` and `put_on_faces` run now and no line names them;
   `pin_link_egress` and `due_ms` are lines that name no function now), and `lend_session`
   became generic. A list made from a trace holds for the
   build it traced and decays with the code on the run's path.
3. **The lines lay in name order.** Each role runs two thirds of what the six run together, and
   by name its functions are spread over the whole of it: a fresh list in name order holds 322 KiB
   a process.
4. **The load-time code lay past the run.** crtbegin's constructor (`frame_dummy`, run through
   `.init_array` at every load) stays in `.text`, after `.text.run`: one more window a process.

What did not cause it: the list's link (it is applied and GNU ld honours it), `.rodata` and the
relocations (neither touches a text page), lld (the optimised form names GNU ld).

### 6.3 The structure

- **S1, a line is a function's path** (`perf_matrix.V0Stem`, `section_patterns`). A v0 name is
  read by its grammar and written back with the build's parts (crate and impl disambiguators,
  generic arguments, instantiating crate, back-references) matched by any characters: what is left
  is the path a legacy name keeps before its hash. One line places every instantiation of a
  function; of the build's 1,175 v0 names, 1,089 distinct paths, the largest class the 21
  `drop_glue` copies. A name the grammar does not take (a constant of a structured type) is placed
  by itself as before. GNU ld and lld both take the wildcards (a link of the build's 1,791
  functions by the 639 lines: 0.67 s against 0.06 s without the script, the same `.text.run` from
  both linkers). The Windows order file reads the same paths (`order_names`).
- **S2, the order** (`run_text_order`). The lines every transport and role ran come first, then
  each transport and role's own, the one that adds the fewest bytes next, each block by name. A
  process holds about the windows from the run's head to its own last function, and this order
  (the shortest-processing-time rule) makes the sum of those spans least. `run-text` groups the
  profiles by transport and role (`trace_group`) and prints each group's span.
- **S3, the load-time code beside the head** (`.text.load`, `*crtbegin*.o(.text)`), in the
  window the loader's call of `.init` faults anyway. Its own output section, written whatever the
  list, so `.text.run` stays the list's alone and the size gate's finding for a list that placed
  nothing still fires. Under lld `.init` itself lies past `.text` (lld's own order); the optimised
  form is linked by GNU ld.
- **S4, a stale list is said without a run** (`perf_matrix.py run-text-check`). The lines that
  name a function of a build, by the same path; below 90% of the lines it exits 1 (STALE), and
  `scripts/pico-compare.sh perf` prints it for arm W at every build, so a reading of the text names
  the layout it read. The committed list reads STALE today (277 of 639) until it is made again.

### 6.4 Expected, by the model of 6.1

KiB of the library's text a process holds:

| layout | tcp roles | multicast roles |
|---|---:|---:|
| the linker's own order (today) | 488 | 488 |
| the 2026-11-27 list by path (S1, S3) | 481 to 487 | 483 |
| a list made from a trace of the build, by name | 322 | 322 |
| a list made from a trace of the build, ordered (S1 to S3) | 234 to 266 | 326 |
| zenoh-pico, its whole text | 272 | 272 |

The model's list was made from the six roles of 6.1; `scripts/pico-compare.sh run-text` traces
every tcp, udp and multicast cell, both workloads, batching off and on, three sizes, so its union
is larger and each role's span a little longer. The multicast roles come last in the order and
span the whole run; a role holds the windows of every function it ran whole, half of whose bytes
it never executes (6.1, tcp `ping`), so what is left past the layout is L2: the run's cold
branches moved out of its functions, and less code.

### 6.5 What the main session runs

The list is made again from a trace of the current build and committed as `run-text` writes it,
then the matrix reads the layout:

```
bx -- bash scripts/pico-compare.sh run-text
# commit crates/wz-capi-pico/link/run-text.ld as written
bx -- env PERF_SMAPS=1 PICO_CMP_PERF_TRANSPORTS=tcp,multicast PICO_CMP_PERF_BATCHING=off \
  PICO_CMP_PERF_WORKLOADS=rtt bash scripts/pico-compare.sh perf 3 8
python3 -I scripts/host-bench/perf_matrix.py resident-text <run>/perf.json <perf>/lib-W/libwz_capi_pico.so
```

`perf` prints `run-text-check` for arm W (0, every line but a tenth names a function of the build),
`resident-text` exits 0 when no role held a page past the laid-out run, and the library's `r-xp`
of `smaps_client` and `smaps_server` reads the figure of 6.4.

## 7. The layout made from the build it lays out

Read on `cbfe28f219` (2026-12-08); every byte figure is one of section 6's. Built: the plan is a module a
build outside the matrix calls (`scripts/lib/run_text.py`), a library is linked by a list of its own
at its link alone (`capi_library_build.release_command`, `--run-text`), and the Windows build orders
its second link (L4-3). L4-2's matrix half: `scripts/pico-compare.sh perf`
links each wz arm twice by default (`PICO_CMP_RUN_TEXT=own`): link A, a short trace of it, the
plan, link B, placed only where `run_text.py same` holds; the plan is kept by its key (link A's
bytes and the trace's words, `run_text.plan_key`), so a library traced before is relinked without
a trace. `PICO_CMP_RUN_TEXT=committed` keeps the committed list as the baseline of the earlier
layout. A pair (`perf-pair`) reads both sides by one layout: each side's tree laid out by this tree's
lay-out over its own compilation when both trees can link a first link, else both by the committed
list, the record naming the side that lacks its own (`perf_matrix.pair_layout`); a run whose sides
differ is refused. Left: the committed list and the fixed path of `capi-run-text.toml` (the Windows build's half).

### 7.1 Why a committed list does not hold

The list of section 6 is the trace of one build, committed (`crates/wz-capi-pico/link/run-text.ld`,
337 lines at `cbfe28f219`). Section 6.2 cause 2 is that it decays with every landing, and the tree
since its regeneration (`e65db65617`, Round 4851) shows it:

- Four commits edited its lines by hand as paths moved (`0cd23d17df`, `82049dace6`, `cc4dbaab37`,
  `505669978b`). A hand edit can follow a rename. It cannot follow a function the compiler took
  inline or put out of line since the trace; only a trace sees that.
- A regeneration is a pass of the matrix under callgrind. Round 4851 records one outlasting its
  4 h job on a shared host, so it runs rarely and the list is read stale most of the time.
- Every build of `scripts/lib/capi_library_build.py` with `--with-config capi-run-text` (lines 24
  and 73) reads the list. Those builds have other features and other crate
  hashes, so even a fresh list lays out a build it did not trace.
- No matrix reading of the regenerated list exists. The figures of 6.4 are the model's.

### 7.2 The structure (L4): each link of the library lays out its own trace

The library is linked twice from one compilation, and the list is an intermediate of the build,
never a file of the tree:

1. **Link A.** The optimised form as today, without the run-text script.
2. **Trace.** Each cell of the run-text set (transport, role, batching), a short run against link
   A under callgrind: enough messages to pass the open, the steady state and the close. Only the
   set of functions each process executed is read. Nothing is timed, so a busy host changes
   nothing (`perf_matrix.run_stands` already says so of a traced run).
3. **Plan.** `perf_matrix.run_text_plan` of those profiles and link A's symbols (S1 to S3 of
   6.3 unchanged), written into the build's target directory.
4. **Link B.** `cargo rustc -p <library crate>` with link A's profile, configurations and
   features, and `-- -C link-arg=-Wl,-T,<the plan's absolute path>`. Arguments after `--`
   reach the library crate alone, so no dependency is compiled again; the library crate is
   compiled again from the same input. The build asserts that link B's function symbols and
   their sizes are link A's, so the plan names link B's own functions by construction.
   `run-text-check` stays as that assertion: its held share is 1, and below it the build
   fails rather than links.

On Windows the steps are the same, and the plan is written as lld-link's order file
(`perf_matrix.py run-text-order`, `/ORDER:@`), which no package build links today.

Who reads link B: the matrix's arm W and the Windows build. The size gate keeps link A: the layout moves
where functions lie and not what they are, so the bytes differ by alignment alone
(`crates/.cargo/capi-run-text.toml` lines 14 to 15), and the trace's cost is paid only by a
build that lays out the library or reads its residency.

What L4 removes: the committed `run-text.ld` (its head becomes the plan writer's docstring), the
fixed path of `capi-run-text.toml`, the STALE verdict, and every hand edit of the list.

### 7.3 The alternatives

| option | holds across landings | effect on the size bar | why not |
|---|---|---|---|
| (a) the committed list, made again more often | no, it decays between passes | none | the cause of 7.1 |
| (b) `#[link_section]` on the run's functions in the source | no: a function inlined or outlined since moves, and each new function on the path needs a hand mark | none | a hand-kept copy of a trace |
| (c) PGO (`-Cprofile-generate`, `-Cprofile-use`) | in part: a changed function loses its profile | moves inlining and code, so the gate's bytes move with each profile | ties the resident set to the size bar, and its profile decays as the list does |
| (d) a post-link optimizer (BOLT) | yes, from a profile of the same binary | small | ELF only, a tool outside the pinned toolchain; it acts on blocks, so it belongs to L2 (7.4) |
| (e) L4 | yes, by construction | none | chosen |

### 7.4 What stays after L4: L2

By the model of 6.4, a laid-out tcp role holds 234 to 266 KiB of text against zenoh-pico's 272,
a multicast role 326. Multicast loses after any layout by function, because a role holds every
window of each function it ran, whole, and half of those bytes it never runs (6.1, tcp `ping`).
What is left is code: less of it, and the run's cold blocks out of its functions. Less code is the
size program's per-job ceilings (`docs/design/api-one-body-per-job.md` section 1 holds the twin's;
the case `pico-release-coop-nostd` gets its own rows). The cold blocks are one probe
before any design:

- **P1.** The optimised form with LLVM's hot-cold splitting (`-C llvm-args=-hot-cold-split=true`):
  a block that only reaches a cold call (`#[cold]`, a panic) is outlined into a function of its
  own, which no trace names, so L4 lays it past the run. Read, for link B with and without it, the
  size gate's case `pico-release-coop-nostd` and the model's resident text of 6.4. It is adopted
  only where the bytes do not rise past that case's ceiling.

### 7.5 Steps

- **L4-1** (`scripts/lib/capi_library_build.py`, `scripts/lib/capability_cost_gate.py`,
  `scripts/pico-compare.sh`, `scripts/host-bench/perf_matrix.py`): the two links and the plan
  as one function the consumers call; the trace's cells and message count as constants of
  `perf_matrix.py`; selftests of link B's command (only the library crate's arguments differ
  from link A's) and of the symbol assertion.
- **L4-2**: `crates/wz-capi-pico/link/run-text.ld` and the fixed path of `capi-run-text.toml`
  go; `capi_library_build.py`'s `capi-run-text` names the plan of the build. The matrix's half
  landed (`perf_matrix.py wz-arm --first-link`, `--run-text`, `lay-out`); the list stays while
  `PICO_CMP_RUN_TEXT=committed` reads the baseline and the Windows build has no plan of its own.
- **L4-3** (Windows): the Windows build links the order file. Built by 7.7, whose plan each package
  is given and none is committed.
- **Reading** (the main session): the run of 6.5 with `PERF_SMAPS=1` on link B, tcp and
  multicast, Linux and Windows; then P1. The debt is paid when no `rss_kib` row reads LOSS on
  either.

### 7.6 L4-2's package half (C4-2): the Linux package laid out by its own plan

Design, 2026-12-22. Nothing of it is built yet. The coordinator decided three things:

- D1. wz's Linux package build links its library by a plan of its own build: the first link, a trace of
  it, the plan, the second link (`wz_package.py --run-text`). A committed list goes stale with
  every change of code without saying so, so the package neither keeps its first link unordered nor
  leaves the order to its user. The trace runs the cells `perf_matrix.py lay-out-external`
  runs, by the one body that runs them, never a copy. Where the trace cannot run, the package build
  is refused; it does not fall back to a link without a plan.
- D2. The Windows DLL keeps the committed list until C4-5, as 7.5 says: this step cuts the Linux
  readers alone, and `crates/wz-capi-pico/link/run-text.ld` stays for one reader,
  `pico_windows_package.RUN_TEXT_LIST`, until C4-5 deletes it.
- D3. `scripts/pico-compare.sh` and `scripts/host-bench/perf_matrix.py` are the performance
  matrix's tools, and their half of this step is the matrix lane's.

**The tracer on the machines that build packages.** `bx-provision <host>` without `--apply`,
2026-12-22, of pc2, pc3, pc4, pc5, pc6, hkl001, hkl002 and this workstation: no declaration names
valgrind (no `[platform.linux.tools.valgrind]` in `bx.toml`; `pico-opcount`'s `needs` names it for
that command alone), so no host's report says whether it has it, and nothing provisions it. pc3
answered nothing (draining in the fleet) and pc2 had not answered when this was written. Of the
tools the reference and the probe build with, hkl001, hkl002, pc4 and this workstation report
`cmake`; hkl001, pc6 and this workstation report `cc`, pc4 lacks it, and pc5 lacks `python3`.
So the step declares the tracer as a tool of the lanes that package (`needed_by` the package lanes,
after the fleet's tools are prepared), and the hosted job that packages nightly installs it.

**The package's plan.** `pico-compare.sh`'s `perf_package_arm` holds the chain today: the headers of
the profile's build (`perf_matrix.py package-include`), the first link (`wz_package.py --first-link`),
arm X's probe built against it (`perf_external_arm`), the trace and the plan
(`perf_matrix.py lay-out-external`), then the package linked by it. Its first half, up to the plan,
becomes one command of the matrix's tool, which `perf_package_arm` calls in place of its own lines,
and `wz_package.py` calls for a C library of a GNU/Linux platform whose `--run-text` names no list:
`pico-compare.sh package-plan --platform ID (--profile ID | --profile-file PATH) --first-link LIB
--out LIST`, the plan of the first link `LIB` written to `LIST`, exit 0, or 2 and why. It does not
build the first link: `wz_package.py` has built it, and `perf_package_arm` builds it with
`wz_package.py --first-link` as today. The plan is kept by its key (`run_text.plan_key` of
the first link's bytes and the trace's words) in a store under the build's target directory, so
the second build of a reproducibility pair links by the plan the first made, and is byte for byte
the same. A refused trace, a plan that `run_text.check` does not hold, or a missing tool fails the
package build with what was refused.

**The size gate keeps the first link** (7.2): its package cases leave `capi-run-text` out, and a
case laid out by a plan takes it by `case_build`'s `run_text_list` alone. The layout moves where
functions lie and not what they are, so the images move by alignment alone, once, at that step.

| reader of the committed list | after this step | step |
|---|---|---|
| `crates/.cargo/capi-run-text.toml` (its fixed `-T` path) | deleted; the form's `capi-run-text` is the build's plan, rendered into its target directory (`laid_out_args`) | c |
| `capi_library_build.RELEASE_FORM`, `release_command` | `--release-form` lays out by `--run-text LIST`, refused without one unless `--without capi-run-text` names its absence | c |
| `capability_cost_gate` package cases | the cases leave the form's layout out (link A) | a |
| `capability_cost_gate.first_link`, `RUN_TEXT_CONFIG` | deleted once the matrix's tool no longer calls them | c |
| `capability_cost_gate.RUN_TEXT_SCRIPT`, `link_findings`'s committed default | deleted; the finding reads the plan a build was given | c |
| `wz_package.Layout` default | the build's own plan (`package-plan`, then the link by it) | c |
| `wz_cdylib_build::PICO_LINK_SCRIPTS` entry for the list | deleted: both links now name a plan by its content, so a new plan relinks without it | c |
| `run_text.RUN_TEXT_SCRIPT`, `run_text.py check`'s default list | deleted; `check` names its list | c |
| `pico_windows_package.RUN_TEXT_LIST` | the one reader left: the path, and the selftest that holds the list's shape (D2) | C4-5 |
| `lanes.toml` declarations of the list (C0hb, the three opcount lanes) | removed: none of their runs reads it | c |
| `pico-compare.sh` `PICO_CMP_RUN_TEXT=committed`, `run-text`, `PICO_CMP_FAULT_ADD`; `perf_matrix.py` `run-text-check`'s default script, `pair_layout`'s committed fallback | the matrix lane's (D3) | b |
| `lanes.toml` C0hb's declaration of the list (the matrix's selftest reads it) | the matrix lane's, with its selftest | b |

When a, b and c are in, no Linux build reads the committed list, and one Windows build does, until 7.7.

**Another GNU/Linux triple** (aarch64, i686) is laid out by the plan of the same build for the host:
the trace runs on the host, so `wz_package.own_plan_of` and `capi_library_build.plan_of_build` build
that first link too, trace it, and link the triple's compilation by its plan, held by `run_text.py
same` and `check` like the host's; a link the plan does not lay out fails the build. Residue: the plan
places functions by their names, so a function that exists on the triple alone (an arch's own
intrinsic, a `cfg(target_arch)` body) lies where the linker puts it, as it did under the committed
list, which was an x86-64 trace too. A trace on a machine of the triple is not a second path.

**A pinning repository's `--release-form`** lays its library out the same way. `--print` built
nothing before; with `--release-form` on GNU/Linux and no `--run-text` it now builds the first link,
traces it (`pico-compare.sh package-plan`) and prints the link by that plan, and it says so on the
first line of its stderr and in its help; the plan's path is the last line of stderr, under the
target directory's `wz-capi-build/plan/`. `--run-text LIST` (the repository's own list) and
`--without capi-run-text` (no layout) build nothing, as before.

| image | a | b | c | RAM |
|---|---|---|---|---|
| nostd, pdef, api | the layout's alignment alone, read by the size verdict | 0 (no image is built by the matrix's tools) | 0 (the size gate's cases are a's) | 0 |
| ship (Windows) | 0 | 0 | 0 | 0 |

The steps land in the order b, the tracer's declaration, a, c: the matrix's tool builds its arms
as the size gate builds their cases and its selftest holds a package case to the committed
configuration, so a waits for b, and c deletes what b stops calling. c is the step that refuses a
package build without the tracer, so the lanes that build a Linux package ask for it before c:
C1st and C1sp name `valgrind` among the programs they need (`runci_plan.py` `LANE_COMMANDS`), so
bx places them only on a machine that answers it, and the census names the hosted job that
installs it for them (`capi-c-arms`, which installs it for C1cc already). It is a program a lane
needs and not a tool of bx's store, as valgrind is for C1cc and `pico-opcount`: no plan reads its
version (`plan_key` keys the library's bytes and the trace's words), since callgrind counts the
guest's own instructions, and a pinned build would hold every tracer of the matrix to it as well. Step a is the one that can move an image, by the padding between `.text.run` and `.text`; its
verdict is read before c starts, and a growth is paid in a, not carried. The packages of the Linux
lanes cost a trace each (a short run of three transports under callgrind) and the build of the
zenoh-pico reference the probe needs, once for each first link, which the store keeps.

### 7.7 L4-3 (C4-5): the Windows package laid out by its own plan

**What was wrong.** The DLL's second link was ordered by a list committed to the tree. Read on
`068b7b6c718` (the multi-threaded DLL), 396 of the list's 715 lines named a function of it: 319 lines, 44.6
percent, placed nothing, and the build said nothing of it.

**The plan.** `pico_windows_package.py --plan PLAN` with the options that name a build (`--profile`,
`--profile-file`, `--preset`, `--library`) makes it on a Linux host with callgrind: the library of the
same crate, features and limits is linked for that host (`capi_library_build.plan_of_build`), run against
wz's cells, and its list written with what it is of: the source (`--source`), the digest of the features
and limits, the crate, and every function of the traced library. `--build` on Windows takes it
(`--plan PLAN`) and orders its second link by it. One plan serves both widths: their build is one. The
committed list and its reader are gone.

**Readings** (`068a9a2093`, the DLLs a Linux host links, `--dll-check-release --plans`):

| DLL | lines | name a function of it | share | functions the traced library has not |
|---|---|---|---|---|
| host-peer-ext-admin x64 | 1,048 | 1,010 | 96.37 % | 133 |
| host-peer-ext-admin-st x64 | 990 | 954 | 96.36 % | 127 |
| host-peer-ext-admin x86 | 1,048 | 1,009 | 96.28 % | 191 |
| host-peer-ext-admin-st x86 | 990 | 953 | 96.26 % | 183 |

By their names, 34 of the lines of each plan are code of a POSIX host alone, which is most of what is absent.
Two traces of one build gave one plan, byte for byte. A trace runs by the clock all the same (two cells of the
`-st` trace ended with no figure on a busy host, their functions counted), so the plan is an input of the DLL and not derived again
from the commit. The two packages of zenoh-pico's preset were not read. What the layout does to a process's
resident code is read on Windows.

**What is refused.** A plan of another commit, build or crate; a plan or a list fewer of whose lines name a
function of the DLL than `run_text.DLL_HELD_SHARE`, judged on the first link's map before the second
link; a single-form package that names none of `--plan`, `--run-text LIST` (a pinning repository's own
programs) and `--first-link` (no layout, for a build nothing ships); and a tag's package that no plan of
its build laid out (`--release`).

**What the trace runs.** The cells of `perf_matrix.py lay-out-external` over tcp, udp and multicast
(udp left out where the build has no `udp/` listener): `pub` and `ping` dial and put, `sub` and
`pong` listen and receive, batching off and on, 8, 64 and 1,024 bytes. No cell gets or answers a query, so
what only a query runs lies in the linker's order, as it did under the committed list.

**What no Linux trace names.** A function Windows alone has (its sockets, its waits) stays where the linker
puts it. The plan carries the traced library's functions, so the build counts those of the DLL that are none
of them, and the manifest's `layout` states the count beside the lines and how many of them name a function.

**Where it runs.** The Platform and release workflows make the plans in one Linux job
(`.github/actions/pico-windows-plans`), which the package jobs wait for; the fleet's performance runs take
the plans `bx --command pico-windows-plans` made. The plan is an input of the DLL: its digest is in the
manifest and the file is kept beside the package's input record.

## 8. A table's rows a page at a time

An on-use session took each slot map's whole count of rows at its first insert: the entity table
42,688 B (232 rows of 184) and the declared keys' 10,624 B (332 of 32) in the tcp round trip cell's
held heap (`perf_matrix.py heap-sites`, 53,328 B in two blocks under `take_column`), for the one or
two rows a role writes. The rows' column of that policy is now `on_use::PagedRows`: pages of the
most rows a power of two counts that fit in 4,096 B (16 entity rows, 128 key rows), each taken as a
row first reaches it, the list of their places taken with the first. Rows never move, so a handle's
place and a lent row's address stay as they were. The metadata column (8 B a row) is still taken
whole at the first insert.

How a column's rows lie is a property of its type (`slot_map::RowLayout`, `Storage::Layout`):
`Flat`, one place the rows follow one another from, a word, read as `first + at * stride` as every
column was before; and `Paged`, the place of the list of the pages' places, a word too, read as
`list[at >> shift] + (at & mask) * stride`, its shift read off the stride every body is handed
(`PageRows`: a page of memory's rows for the on-use policy, by bit operations and no division;
32 rows to a chunk for the growable policy). So a body called with a paged table's rows takes the
arguments it takes for a flat one. The fixed, the lent and the region policies' tables are flat;
the on-use policy's and the growable policy's are paged. The list is taken with the first page, in
one block, so a table's first row takes as many allocations as when its rows were taken whole. The
bodies every table shares (`find_row`, `next_row`, `RawSlots`) are one source generic over the
layout, which the compiler emits once for each layout a build keeps: no flag is read at run time,
and a build whose tables all lie flat is the code it was. The search of a row by an address inside
it walks the pages in one out-of-line body (`place_over_pages`).

The forms set aside:

- **V, every column read as a page list, a flat one as the one-entry list `&first`** (three words,
  `{first, pages, shift}`): one body and no flag, but every build with `alloc` paid the three
  words and the load for its flat tables too. Measured on the merge base of the time: the
  client image without the heap +1,272 B and its API twin +1,688 B, neither of which keeps a paged
  table.
- **`Paged` carrying its shift beside the list** (two words): every call of a shared body with a
  paged table's rows took one argument more, though the shift is a function of the stride; the
  on-use image grew 3,048 B, most of it spread over the callers of those bodies.
- **The list taken apart from the first page**: a table's first row took three allocations where
  it took two, and a declaration of a subscriber, a queryable or a publisher took ten where it
  took six.
- **The layout chosen by a cargo feature**: a feature is unified across the build graph, so it
  leaks into every crate that builds this one, and it cannot tell apart two forms of column kept
  in one build (a fixed table beside an on-use one). The column's type can.
- **R, the list's place kept in the table** (one more word a table, read by every `at()`): a
  table's rows would be reached through a field the column writes as it grows, so a lend of the
  rows would need that field in a `Cell` beside the table, 8 B more for every table of every
  build, and a write on a read path.
- **A, the flat column's place written as a page list of one by its address as an integer**: the
  one-entry list is then an integer turned back into a pointer, which holds only under exposed
  provenance, which the strict-provenance interpreter (`Vmiri`) refuses.

The tests (`slot_map::tests::a_paged_*` and `on_use::tests::a_page_holds_*`, both in the
interpreter's unit `paged-rows`) read: the first insert takes the metadata column, the list and one
page; rows across a page's edge read, change and are found by address; earlier rows stay where they
were; the count bounds the pages; a refused page leaves the table as it was and is taken after; a
refused list or first page keeps only the metadata column it was given; the drop gives back every
page taken and drops each row once; and each policy reads its tables by the layout its columns lie
in (`a_tables_rows_are_found_by_its_columns_layout`).

## 9. The library of `host-peer-ext-admin`: the open's frame, the relocated tables, the arena

Sections 1 to 8 read the zenoh-pico preset (arm W). That library is another build:
`configs/profiles/host-peer-ext-admin.conf`, every door of wz's own on, tables taken at the open.
A program measured over it, small messages, multi-threaded arm,
read its resident set 4 to 9 percent above the reference library's, in three parts and not in the
text: the main thread's stack (+24 to 28 KiB), the relocated data (+96 to 100 KiB, with the
`.bss` the library writes) and the session arena (104 to 188 KiB against 24 to 160 KiB of the
reference's `.bss`). The parts below are read from that profile's first link at `29748da225`
(`wz_package.py --platform linux-x86_64-glibc --artifact capi-pico --profile host-peer-ext-admin
--first-link`, symbols and line tables kept), with `objdump -d`, `readelf -r`, `nm -S` and
`addr2line -i`.

### 9.1 Readings

**The open's frame.** `open_on_coop` is 16,952 B, `Session::assemble` under it 4,504 and
`lend_session` 2,488: about 24 KB under `z_open`, every page written by the frames' probes. In the
preset's library the same open is 1,368 B (`z_open`, everything inlined). The frame is the sum of
values that live in one 600-line function at once: the stack of links, each wrapper built by
moving the one before it (`with_tls`, `waited_by_owner`, `placed_in`, `with_ws`, `with_serial`,
`with_unixpipe`, `with_quic`, then the program's transport, `AppLinks` 2,800 B and the either of
the two 1,456 and 1,304 B), the engine's config and its input, the session's own state and its
handle. The moves keep every value's lifetime open across the next, so the compiler's stack
colouring lays them side by side.

**The relocated data.** 2,744 relative relocations (the reference library: 82), all but 23 in
`.data.rel.ro` (50,488 B, 13 pages, every one written by the loader in every process):

| what the relocated word points at | words | the largest owners |
|---|---:|---|
| code (vtables, function tables) | 1,108 | the policy table's two functions a row (`policy_binding::select_at`, `held_at`, 146), closures 76, SCE's `SceSink` 53, `text_out::Pieces` 50, `BoxedLinkDriver` 46, `AppTransport` 44, drop glue 46, `TxBuf` 33, `EventSink` 29 |
| a string (`&'static str`) | 1,096 | the app plane's message and key texts (`wz_app_schema` 344, `wz_app_frame` 202, mostly the pieces of formatted messages), the capability names 133, the policy names 73, the limit names 53, the encoding names 53 |
| a panic location's file | 325 | `wz_app_frame` 186, `wz_app_schema` 36, the compiler's library 54 |
| another table | 192 | the encoding views 53, the app plane's schema tables |

By bytes of `.data.rel.ro`: the app plane 16.2 KB (4 pages), the vtables about 10 KB, the
capability names 3.2 KB, the encoding views 3.0 KB, the policy table 2.9 KB.

**The `.bss`.** 84,864 B: PSA Crypto's key slots 57,352 (`MBEDTLS_PSA_KEY_SLOT_COUNT` 1,024,
written a slot at a time as keys are held, D3), the log sink's ring 10,776, AES's round tables 8,192, the
host's process record 5,760.

**The arena.** Its pages are mapped fresh and told they are zero (`Arena::over_zeroed`), so a row
the open does not write is not resident: what is resident is what the open and the run write. Which
parts those are is read by a run (`PERF_SMAPS=1`, `PICO_CMP_PACKAGE_PROFILE=host-peer-ext-admin`),
not here.

**The heap and the stack of a run.** The same program over the `host-peer-ext-admin` library, one session: a heap
peak of 1.45 MB against the reference's 0, and a main-thread stack peak of 25.7 KB against its 3 KB.
The heap figure is `heap_peak.c`'s, the blocks of the C library's allocator, so none of it is the
session's arena or the process pools: on a host both are the system's fresh pages
(`HostPages`, `crates/wz-capi-pico/src/session.rs` @ `PRESET_MEMORY`, and
`crates/wz-capi-pico/src/process_pool.rs` @ `REGION_MEMORY`), mapped and not allocated, and a
config is a slot of those pools (`ConfigState::place`). The TLS library's arena is of the host's
pages too, reserved at the first TLS start (`crates/wz-capi-coop/src/tls/mbedtls.rs` @
`HOST_ROOM`), which a run over TCP does not make. What the code takes of the allocator is the pools of a program's own stated counts
(`stated_memory`), a `zext/e2e` profile and its CRC table (`Arc<SessionE2e>`, `Crc::boxed`), and
the drive thread's start (`OwnerPool::drive_owners`). None of these is 1.45 MB in a run that
states no TLS, no pool counts and no profile, so the code alone does not name the blocks: they are
read by a run that writes each block's site (`HEAP_SITES_FILE`, `scripts/pico-compare.sh heap-count`
with `PICO_CMP_HEAP_SITES=1` over this profile), which also tells a block the open takes from one
the run takes. The stack figure is the open's chain: `open_on_coop`, `Session::assemble` and
`lend_session` are about 21.6 KB of frames after S1, every page of them written by the frames'
probes, and nothing the run calls after the open goes deeper (D1, S1).

### 9.2 Decisions and their grounds

**D1, the open in stages.** A value's frame is given back only when the function that holds it
returns, so the open's stages are functions: the stage that stacks links over the host's sockets
(`stacked_links`) is out of line (`inline(never)`), takes the host's links and what of the request
only the stacks read, and returns the one value the engine is assembled over; the wrappers it built
through are gone before `Session::assemble` runs. The bound of a call graph is the deepest chain of
frames, not the sum of a function's values, which is the reason a staged construction is the
textbook answer to a large frame (the Linux kernel's `-Wframe-larger-than` discipline, and the same
step this note took for the face table's rows in section 3). The stage exists only in a build that
stacks links (`transport-link-ws`, `transport-link-serial`, `transport-link-unixpipe`,
`transport-link-quic`, `app-transport`): a build of the host's sockets alone holds one value there,
a call would cost its text and give no frame back, and the three judged images are such builds, so
they are the code they were (+0, +0, +0). Set aside: a stage for the session's state and handle as
well, measured at +193, +227 and +265 B on the three images (the call's moves and a callee the
inliner then kept out of line) for a frame those images do not have.

**D2, tables without pointers.** A table a shared library holds pointers in is relocated, so
written, in every process that loads it, whether or not the process reads it; the remedy is a table
of offsets into one string and a selector in place of a function pointer (Drepper, *How To Write
Shared Libraries*, 2011, section 2.4.3 on arrays of data pointers and 2.4.4 on arrays of function
pointers). So: the generated name tables (policies, limits, capabilities, encodings) as one string
and `u16` ends, read in place; the policy table's two function columns as one generated selector
over the row's index; a closed set of trait objects (the link drivers the build closes) dispatched by
an enum over the set, an open extension point left a trait object; the app plane's messages as error
values rendered in one place, not pieces at each site. Each moves what a process never reads out of
the written pages; none adds a heap.

The relocations are the measure, not the pages of `.data.rel.ro` alone: the `host-peer-ext-admin` library's
`.rela.dyn` is 68,112 B (2,748 relative relocations of 24 B, no `DT_RELR`), which the loader reads
whole in every process, beside the 50,528 B the relocations write, so a relocation costs about 32 B
resident. Packing them (`-z pack-relative-relocs`) is a column of the package's platform table,
derived from the platform's stated C library (a loader that reads `DT_RELR`: glibc 2.36, musl
1.2.4) and its linker, not a flag; the measured platform states glibc 2.34, so there the count is the
lever. The first part of the count is the app plane's sentences: a literal piece of `sentence!`
was `&"..."`, a constant that holds the text's address, one relocation a literal and three when a
whole sentence was literals and its list of pieces became a constant too. The macro joins a
sentence's literals into one text (`text_out::put_all`) and hands that as an argument, so its one
address is computed by the code that says the sentence (Drepper's PC-relative addressing, section
2.4), at every place at once and with no message moved out of the place that says it.

**D3, the PSA key store: in the arena.** The static store's 1,024 slots (57,352 B of `.bss`) were
virtual size more than resident set (a key takes the first empty slot from the front, so the pages
written are those up to the highest slot in use), but they were a second bound on sessions beside
the arena, and static memory of every program that links the channel, whether or not it ever holds
a key: the section sizes a library image is judged by count it whole. The store is the library's
default dynamic one (`MBEDTLS_PSA_KEY_STORE_DYNAMIC`), which zenoh-pico's `tls/` link runs on, as
it links the platform's Mbed TLS as built: slices of 16, 32, 64 and on taken from the channel's
arena as keys are made, so the arena is the one bound, and the cache of persistent and built-in
keys, which the channel never holds, is one slot (`wz_tls_crypto_config.h`). The resident set is
what it was within a slice's rounding, as the slices lie in pages of the arena the keys write;
`.bss` is 57,352 B smaller. The unit test `the_key_store_takes_its_slots_from_the_arena_as_keys_are_made`
(`wz-tls-mbedtls`) holds that keys past the free slots grow the store and the arena's use.

**D5, a profile's CRC table where it rests.** The deepest chain of direct calls from `z_open` is a
config's `zext/e2e` read (`SessionE2e::make`, the catalog's `receiver` and `protected`,
`Profile::from_tree`, `read_crc`, `read_crc_object`, `read_crc_engine`, `Crc::new`): 44,800 B
statically, every frame 2 to 6.5 KB because each holds and moves the engine, whose 256-entry table is
2,048 B, inside the value it returns. A table computed when the program is built (`.rodata`, shared,
no relocation) is the textbook form for a polynomial the program names, and no such table exists in
wz to reuse: the polynomial here is the caller's, read from the profile at run time (`e2e_crc` keeps
the mechanism and not a deployment's constants, which is why its tests carry the published sets and
the code none), and a byte-wise table depends on `width`, `poly` and `refin`, all three read. So
the table is derived once where it stays: the readers, which link only with `alloc`, take the engine
from `Crc::boxed`, which derives the table in its heap block, and pass up a pointer; the profile
already lives on the heap (`Arc<SessionE2e>`), so the session holds no more memory, and the read
happens at the config, before the open. An image without an allocator links `crc_table` alone and
keeps `Crc::new`, which derives the table in the value it returns, as it did.

**D4, the arena written as used.** The arena's rows are already untouched until taken; what remains is
read off a run, part by part, before a structure is chosen (section 5's rule: the verdict is the
run's).

### 9.3 Steps

| step | what | images (nostd, pdef, api) | read by |
|---|---|---|---|
| S1 | D1, the stage of stacked links | +0, +0, +0 | the `host-peer-ext-admin` library's frames, `objdump -d` of its first link |
| S1c | D5, the CRC table built where it rests | +0, +0, +0 | the `host-peer-ext-admin` library's frames on the `zext/e2e` read |
| S2 | D2, the generated name tables and the policy selector | | the `host-peer-ext-admin` library's relocations, `readelf -r` of its first link |
| S3 | D2, the closed sets of link drivers | | |
| S4 | D4 | | `PERF_SMAPS=1` of the `host-peer-ext-admin` library |

S1 read at `a298443eb5` (that profile's first link, frames from each function's prologue,
the deepest chain of direct calls from `z_open` counted statically): `open_on_coop` 17,000 B to
14,568, `stacked_links` 6,568 beside it and not on the deepest chain (its own deepest is 7,456 under
the open's 17,472), so the deepest chain through the open 34,480 B to 32,048 (-2,432). What the
open's frame still holds, by `addr2line -i` of the instructions that address it: the host's links
and their TLS wrapper, the engine's config and its input, the memory basis, and the session's state
and handle each moved through by-value builders. Set aside: the state and the handle made whole at
once (what the state keeps of the config written in place, the handle given its drive thread and
memory basis as it is made), which grew `z_open` of the api image by 109 B for a reason its symbols
do not name. The deepest chain from `z_open` statically is not the open's but a config's
`zext/e2e` read (44,800 B, `SessionE2e::make` to the CRC table), which a run that states none does
not take.

S1c read at `2ad8efe1db` the same way: the `zext/e2e` read's chain from `SessionE2e::make` 40,416 B to
8,224 (`make` 5,552 to 1,424, the catalog's `receiver` and `protected` about 5,100 to under 1,000
each, `Profile::from_tree` 5,072 to 1,008, `read_crc` and `read_crc_object` 6,500 each to 272 and
464), the open's request `open_request` 42,336 to 10,768, and the deepest chain from `z_open` 44,800
to 34,528, which is the open's own again. `Crc::boxed`'s frame (2,112) is the one table built
beside the heap block and copied into it, at the leaf, once.

S2, counted from the relocations of the first link at `2ad8efe1db` (2,751 relative relocations), to
be read on the next one. Each table below holds no address after it:

| table | relocations | now |
|---|---:|---|
| the policy table, two functions and the names a row | 222 | a row names its field of the snapshot (`SnapshotField`), whose names, selection and held value are one generated `match` each; a relative jump or lookup table, no address |
| the capability names (`zext_capability_present`) | 134 | the library's table is the ids and whether the build has each; the names are the tests' own table |
| the limit names (`CAPACITY_LIMITS`) | 53 | `PackedNames`: the names as one text and `u16` ends |
| the encoding names (`ENCODING_ID_TO_STR`) | 53 | `ENCODING_NAMES`, packed the same way; the authored list stays its one source |
| an object's allowed keys (`check_keys`), the catalog's shapes | 60 in the catalog's shapes, 10 in a segment profile's, and each other reader's list | one text a list (`key_names`), a shape a `match` (`catalog_plan::Shape`) |
| the literal pieces of `put_pieces!` | one a literal | one text an argument holds, as `sentence!`'s are |

A `match` over a closed set of policies is the selector D2 names: the compiler lays its arms as a
table of offsets from the table itself in a library built position-independent, so nothing in it is
relocated. A policy whose capability the build does not carry has no field, no arm and no
`PolicyField` (`carried_cfg`), so the build links none of its readers, as it linked no row of it.

## 10. The pages an open writes

The judge machine's perf run (`PERF_MEM`, median of three) reads the resident set of the package
library above the reference by about 108 KiB in the publish cell, 92 in the subscribe cell and 44
in the ping cell. Its smaps reading puts the difference in two places: the anonymous pages of the
two reservations an open maps (`wz_host_sync::pages::reserve`, fresh pages, `MADV_NOHUGEPAGE`),
and the libc code the dial's address reading reaches (`getaddrinfo`), which a numeric address no
longer reaches (`wz-runtime-posix` `net::resolve`). This section reads the first.

### 10.1 Reservations are not resident; the pages an open writes are

| reservation | where | sized by |
|---|---|---|
| the process's region, 9,859,072 B | `wz-capi-pico` `process_pool`: `Reserved::region`, `build_memory`, `arena_memory`, the first config's `z_config_default` | the build's bounds: the context, every pool of `open_plan(&Held::BUILD)`, the payload arena (`HELD_PAYLOAD_BYTES`), the instruments' tail |
| a session's block, 3,260,416 B | `wz-capi-coop` `image::take_block` under `open::region::lend_session`, from `z_open` | the image head (`ImageHead`: the session's state and the build's tables) and the rows the open's limits lay out (`ArenaPlan`) |

A page of either is resident once written and not before, so the size of a reservation is no part
of the resident set: a block of 452,000 B and one of 13.6 MB, opened alike, both held 68 to 92 KiB.
What the resident set counts is how many pages the open's writes fall on.

### 10.2 Reading

`crates/wz-capi-pico/tests/system/files/region_pages.rs`, `a_listening_sessions_resident_pages_measured`, run
with `--ignored --nocapture` in the form of the package library's Linux twin (its features with
`object-pool,session-memory`, the limits `WZ_LIMIT_PICO_FRAG_MAX_BYTES=300000`,
`WZ_LIMIT_MAX_PENDING_QUERIES=10000`, `WZ_LIMIT_HELD_SAMPLES=800`,
`WZ_LIMIT_HELD_PAYLOAD_BYTES=6106304`). Each held page is listed with the bytes on it that are
not zero; a row's page is where the rows before it in the report end.

A listening session, open, no face (written bytes by page):

| part | pages | bytes written |
|---|---|---:|
| the image head: the state and the build's tables (bytes 0 to 2,200,576) | 0 (297), 3 (733), 4 (947), 6 (189) | 2,166 |
| link rooms, runtime state, the ABI's place records | 537 (137) | 137 |
| the advanced caches' place record | 543 (3) | 3 |
| endpoint texts; the links' receive heads and transmit record | 546 (160), 547 (2) | 162 |
| the reassembly record | 553 (4) | 4 |
| the peers' alias pool | 773 (405) | 405 |
| read waits, port rows, the first face row | 781 (631), 782 (883) | 1,514 |
| the block | 12 pages, 48 KiB | 4,391 |
| the process's region | 0 (262), 88 (19), 92 (5), 93 (2), 914 (0), 915 (280), 2406 (3): 7 pages, 28 KiB | 571 |

A second session of the same process (dialling the first): its own block 13 pages, 5,118 B; the
region unchanged, 7 pages, 573 B; the first session's block one page more for the face (783).
A dialling session in a process of its own: block 13 pages, 4,936 B; region 7 pages, 573 B. Ten
faces: the listener's block 30 pages, 25,475 B, a face row about 1,500 B over its 5,520 B, the
transmit slots 44 B a page.

So the open writes 4,962 B of the two reservations and holds 19 pages for them: 76 KiB where
2 pages would hold the bytes. The bytes are few; they are scattered, one table's head to a page.

### 10.3 The structure

Allocation stays at the open, once, at the build's bounds (the owner's ruling of 2026-12-19). What
changes is where in each reservation the bytes the open writes lie: all of them together at its
front, the bodies the open does not write after them.

| step | what | the pages of the open, one listener | removes |
|---|---|---|---|
| C1 | the block's rows: each table's head (its record, flags, free head) and each small row the open writes in one head section, first in the arena; the bodies after it, the face rows first | 8 to 3 (-20 KiB) | the record-then-entries span of each table as the open lays it, and the plan's one cursor |
| C2 | the image head: the state's fields the open writes first in it | 4 to 1 (-12 KiB) | the field order that scatters them |
| C3 | the process's region: the context, each pool's head, the payload allocator's control and the instruments' head at its front | 7 to 1 (-24 KiB) | the region's layout of each pool's head beside its slots |

Each step is judged by the run of section 5 (`PERF_MEM`, the median of three) and by this test's
pages, its images and static RAM at 0 or less. C2 first reads which fields of the state lie on the
pages 0, 3, 4 and 6 (`-Zprint-type-sizes` of the twin's build).

### 10.4 C1, measured

C1 is two steps (register row `rss-C1`). The first laid the head's rows at the arena's front and
the bodies after them. The second gives each transport table's record a slot of its own at the
head's front, a constant of the build (`TableRecord`), and lays the table's links with its cells
in the body. The record holds the distances to both. So the plan keeps one place for each table.
The ABI's tables keep their walking cursor: their records take one head row past the runtime state.

| | the listener's block | pages outside the image head | images (nostd, pdef, api, ship) |
|---|---|---|---|
| before C1 | 12 pages | 8 | |
| step 1 | 8 pages | 4 | +16, +16, +768, +792 |
| steps 1 and 2 | 8 pages: 0, 3, 4, 6, 537, 545, 546, 560 | 4 | +64, +16, +800, +840 |

RAM is +0 in all four. Pages 537 (the records, link rooms, runtime state and endpoint texts,
711 B), 545 and 546 (read waits, port rows, the first face row) and 560 (the ABI's tables, 37 B)
are what C1 leaves. A session's report of its memory counted a table's links in the state row, since they no longer
share a row with the record; the third step gives them a row of their own (10.5).

### 10.5 C1, the completion proof

Every figure is a size verdict against the merge base `d9c30d7c65`, read off its receipts; RAM is
+0 in all four images at every row. The third step writes a table's record in one body out of line
(`Laid::cells_record`), keeps the plan's two sums in 32 bits with one mark past them, and reads
the kept publishes' table where the plan put it, in place of a walk at the open. It also gives the
tables' links a row of their own in a session's report of its memory, which section 10.4 left in
the state row.

| tip | nostd | pdef | api | ship |
|---|---|---|---|---|
| steps 1 and 2 (`19f145bd97`) | +64 | +16 | +800 | +840 |
| the record's one body (`f45e5aa87d`) | +288 | +16 | +352 | +368 |
| the plan's sums in 32 bits (`064b2cd815`, the tip) | +288 | -128 | +208 | +224 |
| the transport's tables inline in the open (spike, dropped) | +176 | -128 | +384 | +260 |
| S6a: the transport's records by one loop over shapes (spike, `b008d2226f`) | +176 | -128 | +1008 | +1084 |
| S6b: an ABI place's record by the same loop (spike, `cebdd3dc4a`) | +776 | -128 | +1200 | +1216 |

At the tip, what C1 deleted (a) and what it added (b), in bytes linked:

| image | (a) deleted | (b) added | (b)-(a) | verdict |
|---|---|---|---|---|
| nostd | 106: `SharedChunks` take 57, give 41, the open 8 | 366: `TransportRows::laid` 202, `Laid::cells_record` 72, `PlaceRow::lend` 72, `PicoPlaces::laid` 20 | +260 | +288 |
| pdef | 120: `SharedChunks` take 41, give 31, the regions 48 | 0 | -120 | -128 |
| api | 175: `take_block` 45, `SharedChunks` take 41, give 37, the regions 48, `PlaceRow::lend` 4 | 392: the open 210, `Laid::cells_record` 117, `PicoPlaces::laid` 32, `TransportRows::laid` 29, `lay_peer_pools` 4 | +217 | +208 |
| ship | 180: `SharedChunks` take 53, give 38, `take_block` 41, the regions 48 | 422: the open 189, `Laid::cells_record` 135, `TransportRows::laid` 43, `PicoPlaces::laid` 42, `lay_peer_pools` 9, `PlaceRow::lend` 4 | +242 | +224 |

The sums differ from the verdict by the alignment between functions (nostd +28, pdef -8, api -9,
ship -18). The nostd image opens by one region, so its plan is a constant: a record written inline folds to
four stores of constants, and the out-of-line body costs it 224 bytes. The api and ship images
open by one of six regions, chosen at the open, so no record folds there, and five inline copies of
about 100 bytes each cost them 448 and 472. Making the transport's tables inline in the open helps
the one and hurts the others again (the spike's row). No placement of the one body wins in all four.

What is left, and what each would delete; estimates, not measured:

| step | deletes | nostd | pdef | api | ship |
|---|---|---|---|---|---|
| S4: every place an offset from the arena's first byte, the plan laid out twice so the body starts past the head | `At`'s body bit and the choice of base at each place read (12 in the api image), `Laid`'s second base, the open's check of head plus body | -20 to -40 | -20 | -110 to -165 | -110 to -165 |
| S5: an ABI table's record in the slot of its row | the record cursor `PlaceRow::lend` steps, `CellsAt` | -40 to -60 | 0 | -30 to -50 | -30 to -50 |

S6, every record written by one loop over the shapes the plan keeps, was measured as a spike in two
commits, kept on the branch `rss-s6-1221` and not on this one. It deleted what it named: the
record writes of `TransportRows::laid` (nostd -202, api -146 against the tip), the per-table
places of the plan, and at its second commit `Laid::cells_record` and the lend that wrote its own
record. What it added is larger in every image but pdef, for two reasons the code cannot avoid in
this form:

- The shapes are data in the plan, twelve bytes a table, so every region's plan carries them:
  `PRESET_REGIONS` +288 in api and ship, and +280 in nostd once the loop no longer folds there.
  Before, the plan's fields became immediates of the code that read them.
- The loop's trip counts are constants of its callers (the transport's slots, an ABI's one row),
  so the compiler unrolls it to the longest: `Laid::lay_records` 67 bytes in nostd with one caller,
  430 with two, 634 to 930 in api and ship. Rolled, its body is about 130 bytes, still above the
  76 of `cells_record`, as it reads each shape from memory.

| image | S6b's `lay_records` | its regions | `PlaceRow::lend` | the open | verdict |
|---|---|---|---|---|---|
| nostd | 430 | +280 | 108 | +37 | +776 |
| api | 898 | +288 | 83 | +188 | +1200 |
| ship | 930 | +288 | | +161 | +1216 |

Rolled, the loop would bring nostd, api and ship each to about +450 to +500. S6 does not
close the proof in any form measured or estimated here, and S4 and S5 do not close it without it:
with them api and ship come to about -7 to +68 and +9 to +84, and nostd to about +190 to +230. A
step of a structural replacement starts on a completion proof that closes in all four images, so
no further step of C1 starts on this table.

### 10.6 C1's second step alone, and what would take its bytes back

The step the reading of resident memory credited (`db7c09fac7`, code `19f145bd97`: the head's
rows at the arena's front, each transport table's record in a slot), measured alone against the
merge base `d9c30d7c65`: nostd +64, pdef +16, api +800, ship +840, RAM +0 in all four. No image is
at or below 0, so the step does not land by itself either.

| image | grew | shrank |
|---|---|---|
| nostd | `PlaceRow::lend` 86, `PicoPlaces::laid` 20, the open 17 | `SharedChunks` take 57, give 41 |
| pdef | the regions 96 | `SharedChunks` take 41, give 31 |
| api | `TransportRows::laid` 462, the open 247, `PlaceRow::lend` 103, the regions 96, `PicoPlaces::laid` 32, `lay_peer_pools` 4 | `take_block` 45, `SharedChunks` take 41, give 37 |
| ship | `TransportRows::laid` 452, the open 245, `PlaceRow::lend` 104, the regions 96, `PicoPlaces::laid` 42, `lay_peer_pools` 9 | `take_block` 41, `SharedChunks` take 53, give 38 |

What would take each growth back, against this step:

| growth | its cause | the body that would go | nostd | pdef | api | ship | basis |
|---|---|---|---|---|---|---|---|
| `TransportRows::laid` | five records written inline from a plan the open chose of six, so none folds | the inline writes, for one out-of-line record body in a build that opens by its preset regions (`wz_preset_regions`, which the coop crate would have to be handed), inline where the plan is a constant | 0 | 0 | -448 | -472 | measured in `f45e5aa87d`, whose nostd paid +224 for having it out of line too |
| the regions | the plan's two sums as `Option<usize>` | the two sums in 32 bits with one mark past them | 0 | -144 | -144 | -144 | measured in `064b2cd815` |
| the open | the choice of base at each place read, the second base, the check of head plus body | S4 of 10.5 | -20 to -40 | -20 | -110 to -165 | -110 to -165 | estimate |
| `PlaceRow::lend`, `PicoPlaces::laid` | the cursor of two sections an ABI table steps | S5 of 10.5 | -40 to -60 | 0 | -30 to -50 | -30 to -50 | estimate |

Together, on this step: nostd about -36 to +4, pdef about -148, api about -7 to +68, ship about +9
to +84. Only pdef is certain to close; the others close only at the favourable end of the two
estimates, and a step starts on a proof that closes, so C1 stops here and C4 goes first.

## 11. The code a run executes, together whatever the build (C4)

Status: design, 2026-12-22, after C1 of section 10. Nothing was built or run for this section;
its figures are the judge machine's reading of the numeric dial host fix (`c048b7912fe` against
`d9c30d7c65`, `PERF_MEM` and `smaps_rollup`, the median of three runs a cell).

### 11.1 Reading

| reading | value |
|---|---|
| the library's `.text` | 148,796 B against 148,926: less than a page more |
| libc's code resident, the dialling roles (`pub`, `ping`) | 1,184 KiB against 1,120 (-64), every run |
| libc's code resident, the listening roles (`sub`, `pong`) | unchanged |
| the library's code resident, every role and cell | +88 to +176 KiB, the listening roles too |
| the whole resident set | +36 to +180 KiB; one cell 0 |

The text grew by a few hundred bytes and the library's resident code by up to 44 pages, in roles
that run none of the new code. A read fault on the text maps the 64 KiB window around it (6.1); a
text of 145 KiB is three windows, so the code a process holds is the number of windows its run's
functions fall in, a whole window each, and a shift of a few hundred bytes moves a function the run
executes across a window's edge. That is a property of the binary, not of the host: three runs of
one build read the same, so a median of three removes the host's noise and none of this, and two
builds compared differ by their layouts as well as by their code.

### 11.2 What exists, and why it did not hold here

Sections 6 and 7 built the means: a list of the functions a traced run executed, laid out ahead of
`.text` (`.text.run`, `run_text.py`), made by path so it holds across crate hashes (6.3 S1), ordered
so each role holds the windows from the run's head to its own last function (S2); and L4 (7.2),
each link of the library laid out by its own trace, whose matrix half landed (`PICO_CMP_RUN_TEXT=own`,
`perf_matrix.pair_layout`) and whose package half did not. What the judge reads is neither: a
library a pinning repository builds with its own features (7.1, third point), linked by wz's
committed list, made from another build's trace and read STALE (6.3 S4), or by none. Its run's
functions lie in the linker's order, so its residency moves with any change of code before them.
What is missing is not a means but three uses of it: the package half of L4, a trace for a build
wz does not make, and a reading that tells layout from code.

### 11.3 The structure

**The order, and what keeps it from decaying.** The order is the measured call order of the build
it lays out: L4's short trace of each cell under callgrind, the functions each process executed,
ordered by S2. The committed artifacts are the generator and its inputs (`run_text.run_text_plan`,
the cells and message counts of `perf_matrix.py`), which no landing makes stale; the list itself
is an intermediate of the build, kept in its target directory by its key (`run_text.plan_key`). A
committed list was the first form and decays with every landing that moves a function on the run's
path (7.1: four hand edits, a regeneration that outlasts its job, 277 of 639 lines matching), and
it lays out the trace of one feature set in builds of others. Kept by construction: link B's
functions and their sizes are link A's (`run_text.py same`), and the share of the plan's lines that
name a function of the build is 1 (`run_text.check_listed`), so a build whose plan names another
build's functions fails rather than lands. Until the package half lands, the committed list is
held by the size gate's finding for a list that placed nothing (`capability_cost_gate.link_findings`).
A pinning repository's library is laid out by the same steps over its own programs
(`capi_library_build.release_command --run-text`, from `run_text.py make` of their trace): wz gives
it the steps and their selftests, not a list.

**Hot and cold apart.** The trace places what a run executes; what it does not execute (refusals,
diagnostics, the config's parse, the paths only a failure takes) lies after `.text.run` without a
mark. Two things the order cannot reach are marked in the code: a function only those paths call,
which in a build with no plan (a development link, a consumer without a trace) still lies among the
run's, and a cold block inside a function the run executes, which keeps the function's window
whole. The first is `#[cold]` with `#[inline(never)]`, whose function LLVM puts in
`.text.unlikely.<name>` and GNU ld's own script lays together ahead of `.text.*`; the second is P1
of 7.4 (LLVM's hot-cold splitting), adopted where the package case's bytes do not rise.

**Each linker.**

| linker | where | how the order is applied | cold code |
|---|---|---|---|
| GNU ld 2.42 (`-fuse-ld=bfd`) | the Linux package form (`capi_library_build.RELEASE_FORM`), arm W | the plan as an INSERT script before `.text` (`-T`) | its default script lays `.text.unlikely.*` together |
| lld (ELF) | a pinning repository that links with it | the same INSERT script (6.3 S1: the same `.text.run` from both); `--symbol-ordering-file` takes exact names and is not used | read on a link before C4-4 relies on it: lld keeps `.text.unlikely` apart only under `-z keep-text-section-prefix` |
| mold 2.30 | development builds only | none: it reads no SECTIONS script and has no ordering option (`mold --help`); the size gate refuses a package form it linked (`link_findings`) | none |
| lld-link | the Windows DLL (`crates/.cargo/capi-nostd.toml`) | `/ORDER:@file` of exact COFF names from link A's map (`/lldmap`, `/demangle:no`), L4-3 (`capi_library_build.ordered_link_args`) | a function a COMDAT, placed after the order |
| MSVC link.exe | a pinning repository that links the DLL with it | the same `/ORDER:@file`, the names read from its `/MAP`, a form `run_text.link_sections` does not read yet | as lld-link |

**A reading that layout does not sway.**

- R1. A residency reading is of a laid-out library: it refuses one with no `.text.run`, one whose
  plan's held share is below 1, and one whose `.comment` names a linker the table gives no order.
- R2. Both sides of a comparison are laid out, each by its own trace (`perf_matrix.pair_layout`);
  never one laid out and one not.
- R3. The resident set is read by part, each step judged on the part it changes: anonymous memory
  (C1 to C3), the library's code, libc's code, the rest. The library's code is judged by windows:
  `perf_matrix.py resident-text` exits 0 (no page past the window of the run's last function) and the
  windows the run spans, a number of the binary and its trace, not of the host.
- R4. A cross-check on the judge machine with fault-around off (`fault_around_bytes` 4096, root)
  reads the pages a run touched without the 64 KiB rounding, so a change of code is seen page by
  page.

The median of three stays for the host's noise; it is not a remedy for layout.

### 11.4 Steps, after C1

| step | what | judged by |
|---|---|---|
| C4-1 | the reading of R1 to R3 in the judge's measurement | the judge machine (its own tree) |
| C4-2 | the package half of L4: the package form links by its own plan; the committed list and the fixed path of `capi-run-text.toml` go | R3 on the package library; the size gate (alignment alone, 5.4) |
| C4-3 | a pinning repository's library laid out by the same steps over its own programs; wz's part is the command and its selftests | R3 on that library |
| C4-4 | `#[cold]` and `#[inline(never)]` on the functions only refusal, diagnostic and parse paths reach; then P1 | the size verdict (images at 0 or less) and R3 |
| C4-5 | the Windows DLL's second link by the plan of its own build (L4-3, section 7.7); the committed list goes; its working set read on Windows | the Windows reading |
