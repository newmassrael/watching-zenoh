# The size boundary and the per-job ratchets

The size ledger (`scripts/lib/size_ledger_gate.py`, rows in `deploy/size_ledger.json`, Layer C1cs)
compares the pico C ABI's library and zenoh-pico (pin `6a881c21dad1`) built as the same build, by
area. Two of its rules are changed here, by the owner's choices: wz's no-heap cells stay counted
and the boundary becomes symmetric (zenoh-pico's allocator is counted too), and each case gains a
ratchet per job, so a lane that deletes in one job and rewrites in another of the same area cannot
land at net zero.

Figures are read from the explain reports of `def2719abe` (`crates/target/size-ledger/explain-*.json`
of a build of that commit), every body's bytes by the owner of the line that holds them, summed over
every area.

## 1. The asymmetry

zenoh-pico's dynamic memory goes through the C library. On the host platform its three doors are
one line each (`vendor/zenoh-pico/src/system/unix/system.c` @
`void *z_malloc(size_t size) { return malloc(size); }`, and `z_realloc`, `z_free` beside it), and
`malloc`, `realloc` and `free` are imports of `libzenohpico.so`: their code is in the C
library, outside the image the reference measures and outside every area.

wz has no heap in these builds. What places its objects is its own code, inside its library and so
inside its count: the arena's counted spans (`wz_runtime_coop::kept`), the links' cells
(`wz_runtime_coop::link_cells`), the byte tables links borrow (`wz_session_core::byte_cells`),
the process pools (`wz_capi_pico::process_pool`) and the slot an object is placed in
(`wz_capi_pico::object_slot`). They read 11,131 B in `pico-api-coop-nostd` and 5,663 B in
`pico-client-coop-nostd`, today split between the driver (6,619 and 3,414) and the doors (4,512
and 2,249), against nothing on zenoh-pico's side.

## 2. The rule

Allocator code is compared with allocator code. A new area, `heap` (dynamic memory), holds on
the zenoh-pico side the allocator its image links and on the wz side the five owners above. Every
other byte stays where it is.

### 2.1 Which allocator, and how it is measured

Two ways were open:

- (a) link the reference's allocator imports against a pinned small allocator of the target's C
  library class, compiled by the reference's own compiler with the reference's own flags, and read
  what the linker pulls;
- (b) read the allocator's object sizes from the C library archive the toolchain ships.

(a) is taken. The figure wanted is what a deployed image carries, and:

- a deployed no-std image links a small embedded C library's allocator (newlib-nano's and
  picolibc's nano allocator are the one family the embedded toolchains ship), never a host's
  general-purpose one. Read on this host, (b) measures the host C library's allocator, a
  multi-arena allocator no such image carries, whose size moves with the distribution. Read from a
  cross toolchain's archive, (b) measures code of another instruction set and another compiler
  than every other byte of both sides, so the area would compare unlike with unlike;
- an object's size is not a link's closure: it counts the functions of the object the link does
  not need and misses what a pulled object pulls from another. The linker's own closure is what
  an image carries;
- (a) is reproducible from the repository alone: the sources are pinned by digest and the flags
  are the reference build's own, so every host that builds the reference measures the same bytes
  for the same compiler, as it does for zenoh-pico.

The allocator is picolibc's (tag `1.8.12`, commit `2ae376c6cdf4fef90ca2388ecf7a07457fa63cff`,
`libc/stdlib`): the nano allocator of newlib-nano's line (the same algorithm and the same
copyright), BSD-3-Clause. Its six files are vendored verbatim under `vendor/picolibc-malloc/`, at
their upstream paths, and the ledger's `allocator` names each with its sha256: a file that differs
from its digest fails the gate before anything is compiled.

It is built in picolibc's default configuration (`meson_options.txt`: `malloc-small-bucket` 0,
`malloc-clear-freed` and `malloc-error-abort` off, `single-thread` off) as GCC builds it: `free`
is an alias of `__malloc_free`, and the allocator's lock is a call into the retargetable lock
hooks. Two macro-only headers in the gate give the files what picolibc's `<sys/cdefs.h>` and
`<sys/lock.h>` give them on a host whose C library is another; they declare and define macros and
bring no code.

The flags are zenoh-pico's: the compile command of an object of its shared target, read from the
reference build's `compile_commands.json` (zenoh-pico's CMake writes it), less zenoh-pico's own
defines, include paths, dependency outputs, output and source. So the allocator is the same build
as every zenoh-pico byte: the same compiler, optimisation, line tables, path maps and unwind
choice.

The closure: the allocator functions the reference's library imports (`nm -D --undefined-only`,
of `malloc`, `free`, `realloc` and `calloc`; the host platform imports the first three) are each
forced into a link of the allocator's archive (`-shared -nostdlib -Wl,-u,<name>`), and the linker
pulls the members that define them and what those need, as a firmware link against `libc.a` does.
What the allocator calls in turn (`memset`, `memcpy`, `sbrk`, `errno`, the lock hooks) stays the
C library's and the platform's, as zenoh-pico's own calls to them are. A function the image imports
that the vendored files do not define fails the gate: the closure would be short.

The image is read by the one reader every zenoh-pico byte has (its text symbols, its line tables
and its frames). A file of the vendored tree is owned `allocator/<its path there>` and placed by
the zenoh-pico owner rule `allocator`; the image's addresses are moved past every address of the
reference, so no body of one is read as a body of the other.

Not changed: the cost gate's reference library and the case texts `deploy/pico_host_ceiling.json`
holds (the allocator is an image of its own, read only by this gate), and zenoh-pico's one-line
platform doors (`z_malloc`, `z_free`), which stay in the driver area as wz's platform code does.

### 2.2 The wz side

The `heap` area's wz owner rules are the five owners of section 1. Not moved, on purpose:

- `wz_runtime_coop::cs`, the runtime's critical section: a lock every shared cell of the runtime
  is borrowed through, not code that places memory. Its counterpart is zenoh-pico's mutex (driver)
  and the platform's lock hooks the allocator calls, which neither side counts in `heap`;
- `wz_session_core::runtime_cell`, `due_word` and `once_built`: a flag or word in its
  concurrency's form, a link's due word and a value built on first read. None places memory;
- the session arena's layout (`wz_session_core::bounded`), in language with the bounded
  collections it shares its module with, as zenoh-pico's collections are.

## 3. The transition

Moving the five owners changes what the existing area rows read, so for one transition the gate
reads both boundaries. The ledger's `transition` names the area that was added, the area each moved
wz owner rule held before, and the zenoh-pico owner rule that was counted nowhere before. Each run
prints each area and the total under the boundary before beside the new ones. Grading is the new
rows' only, and no existing row can turn red by the move: wz loses bytes in the areas the cells
leave and gains them only in `heap`, and zenoh-pico gains bytes only in `heap`. An existing row
whose area lost the cells reads under its ratchet and prints the tighter row.

The `heap` row of every case starts unfilled (`ratio_at_most` null), as every new area does, and is
set from `--measure`'s output, never by hand. The case texts of `deploy/pico_host_ceiling.json` do
not move. The `transition` key is removed in the commit after the `heap` rows are filled and a
hosted run has read both boundaries.

| case | area | wz before | wz after | moved to heap |
|---|---|---:|---:|---:|
| pico-api-coop-nostd | driver | 82,183 | 75,564 | 6,619 |
| pico-api-coop-nostd | doors | 124,330 | 119,818 | 4,512 |
| pico-client-coop-nostd | driver | 22,030 | 18,616 | 3,414 |
| pico-client-coop-nostd | doors | 34,785 | 32,536 | 2,249 |

The zenoh-pico side of `heap` is not known before a run builds the allocator: about 1,500 to 4,000 B
was the closure analysis's range for an allocator of this class, not a measurement.

## 4. The per-job ratchet

### 4.1 Why

An area's ratio holds the area's bytes, not where in the area they are. A lane that removes a body
of one job and writes its work again in another job of the same area lands at the area's ratio and
passes, whatever the second body costs against zenoh-pico's. The closure analysis of 2026-11-30
read exactly that: the steps that landed between the lane base and `def2719abe`, beyond the measured
lane tips, netted about -200 B against designed savings of 18,000 to 30,000.

### 4.2 The jobs

A job is a unit of work both libraries do: the session tables and their interest, the read and
lease tasks, the unicast and the multicast transports, the links, the codec, the doors, the
advanced publisher and subscriber, connectivity events, scouting, key expressions, the text forms
(locators, endpoints, configuration, ids), the system (locks, clock, platform), collections and
language support, dynamic memory, and SCE's machines. The ledger's `jobs` holds them and, per side,
an ordered table of regular expressions over the owner label of a byte (a wz `crate::module`, a
zenoh-pico file, or the label the gate gives a byte of no source line), the first match giving the
job. The table is the closure analysis's classifier, reviewed into the ledger, with these changes:

- the jobs are its budget table's rows: wz's engine, port and session-core tables are one job,
  `session`, as zenoh-pico's session, interest and primitives files are, because no classifier can
  split wz's three owners along zenoh-pico's file lines; zenoh-pico's common transport files join
  `unicast`;
- `heap` is exactly the `heap` area's owners on both sides (`allocator/` on zenoh-pico's);
- `wz_runtime_coop::cs` and `runtime_cell` are `system`, `due_word` is `tasks`, `once_built` and
  `sce_portable_bytes` are `collections`, zenoh-pico's toolchain files are `collections`;
- a byte no row places is in `other`, whose ceiling is 0: an owner a change brings fails its
  case's jobs until a row names it, as an unclassified owner fails the areas.

### 4.3 The ratchet

Per case, `jobs.ceilings` holds each job's wz bytes at most, with the date they were read. The
gate fails a case whose job reads more wz bytes than its ceiling, with no tolerance: the wz build is
reproducible (the pinned compiler, the case's flags, mapped paths), so a byte more is a byte a
change brought. A job that reads fewer bytes passes and prints the case's ceilings with that job
lowered to the reading. A printed ceiling is never above the one in the ledger, so a ceiling only
moves down. The ceilings hold wz bytes, not ratios: zenoh-pico's side of a job moves only with the
pin, and a ratio would let a pin move open room in a job no wz change paid for.

Every case reports its jobs on both sides with their ratio. A case with no ceilings is reported
and not graded; `--measure` prints the ceilings its reading sets.

### 4.4 The ceilings

Read from the `def2719abe` explain reports (wz bytes are the ceilings; zenoh-pico's are reported
beside them, before the allocator is counted).

| job | api wz | api zenoh-pico | client wz | client zenoh-pico |
|---|---:|---:|---:|---:|
| session | 167,726 | 54,576 | 43,728 | 27,795 |
| tasks | 28,087 | 10,534 | 10,690 | 4,104 |
| unicast | 22,898 | 17,268 | 13,843 | 12,082 |
| multicast | 55,681 | 10,598 | 561 | 85 |
| links | 16,573 | 6,712 | 8,813 | 6,559 |
| codec | 63,994 | 36,890 | 32,328 | 35,569 |
| doors | 53,586 | 31,798 | 26,341 | 19,034 |
| advanced | 36,785 | 29,361 | 56 | 2,369 |
| connectivity | 8,677 | 5,584 | 0 | 0 |
| scouting | 8,983 | 2,361 | 0 | 7 |
| keyexpr | 11,551 | 14,439 | 9,786 | 13,490 |
| text | 20,022 | 10,041 | 5,180 | 9,380 |
| system | 25,954 | 4,403 | 5,599 | 3,008 |
| collections | 42,680 | 45,722 | 14,374 | 37,018 |
| heap | 11,131 | 0 | 5,663 | 0 |
| machines | 8,358 | 0 | 5,163 | 0 |
| other | 0 | 0 | 0 | 0 |
| total | 582,686 | 280,287 | 182,125 | 170,500 |

## 5. What the gate checks, statically

`rule_findings` (every shard and the selftest) refuses: an `allocator` whose tree, tag, commit,
API or files are malformed or whose files' digests differ; a `transition` that names an area not
declared, a wz owner rule of the moved area it does not name (or names with no earlier area), a name
rule placing bytes in the moved area, or a zenoh-pico rule that was counted before; `jobs` whose
ids are malformed or repeated, whose rows name an undeclared job or are no regular expression, a
declared job no wz row names, and ceilings for a case the ledger does not hold, or that do not
state every job and `other` as a byte count.

## 6. Verification

```
python3 scripts/lib/size_ledger_gate.py --selftest
python3 scripts/lib/size_ledger_gate.py --measure pico-api-coop-nostd
python3 scripts/lib/size_ledger_gate.py --measure pico-client-coop-nostd
```

`--measure` prints the `heap` rows to paste into `deploy/size_ledger.json` and each case's jobs.
After the rows are filled, `--check` grades both.

## 7. Open

- Whether the session arena's layout and the open's arena lend are allocator code (section 2.2):
  they share `wz_session_core::bounded` with the bounded collections, and owner rules read files,
  so moving them needs the arena in a module of its own first.
- The C library's string and number routines (`memchr`, `strtol`, `strstr`) zenoh-pico calls and
  wz carries are still on one side only; the closure analysis prices them at about 2,400 B (api)
  and 500 B (client).
