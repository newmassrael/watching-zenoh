# The session laid out by the build, the open writing what it uses

Status: in progress, 2026-12-10.

Design D5, built as section 9 reads it step by step. Sections 1 to 8 are the design as it was written
on 2026-12-02, on `origin/main` `2ba62534de`, before any code. Every byte figure comes from one of two readings of the build `int-1202w2`:

- the whole-image breakdown of that build (2026-12-02; not committed), which used the size
  ledger's explain run, `nm -S` and `objdump -d -l` of the cases `pico-api-coop-nostd` (the api
  twin) and `pico-client-coop-nostd` (the client);
- this lane's census of the api twin's allocator call sites (section 1.3), from that same
  `objdump -l` output.

Each figure is under the old size ruler (function bytes, export-all zenoh-pico reference). Section 6
fixes the acceptance criteria before any code, under the 12-02 ruler.

## 1. The problem

### 1.1 What the open costs

| body group | api twin | client | read from |
|---|---:|---:|---|
| the open's assembly: `CoopEngine::assemble` 5,025, `PartsAt::init` 3,201, `wz_capi_coop::arena`, `lend_session` | 9,858 | 5,100 | breakdown 3.1 (3), 3.9 |
| no-heap cells (`link_cells`, `byte_cells`, `object_slot`, `process_pool`, `kept`) against the allocator zenoh-pico's image links | 4,128 | 1,496 | breakdown 3.6 |
| the allocator entry and what is inlined around it (`wz_capi_pico::os`; ledger module row) | 4,929 | 2,584 | breakdown 3.3 (4c), 3.9 |
| the open, every job (door, config read, texts, zid, assembly, dial), against zenoh-pico's 7,093 | | 19,995 | `docs/c-abi-migration/session-open.md` 2 (2026-11-27) |

zenoh-pico's own assembly (`_z_session_init`, `_z_new_transport`, `_z_unicast_transport_create`,
`_zp_start_transport_tasks`) is 2,216 bytes. The client's on-use form was 3.7 KB larger than its
at-open twin at that build (breakdown 6, S5).

### 1.2 Why: the open is an interpreter of a plan the build already knows

After R1 and R1b (`orw-s3-1130`) every build but `tables-on-use` takes the region form. The
region's head is a struct the build lays out (`crates/wz-capi-coop/src/region.rs` @
`pub struct StateRegion`), zeroed, every table empty (`ZeroEmpty`). The open still walks:

- `StateRegion::place` walks the description its type states (`RegionLines`, `place_region`) and
  writes into every table the pointer to its rows and to its keys.
- `RegistryRegion::bind` binds the registry.
- `lend_session` lends the spans form's tables out of the arena after the head: `lend_peer_pools`,
  `Sets::reserved`, the face peer rows, `Departed::lent`.
- `SessionLent` and `LentHold` are written field by field and moved into `Core`, which
  `engine_of` writes again (`session-open.md` 3.1: the same tables moved three times).
- `lay_out_open` lays out the holds.

In a build without `runtime-plan` each offset that walk computes, each count it writes and each
pointer it joins is a function of constants: the build's limits (`caps`), `size_of` and
`offset_of`. Only the zid, the endpoints' texts, the config's lowered limits (`config-limits`) and
the dial face's life are known only at the open. The open is an interpreter whose program (the
plan) is static, run on every open.

The on-use form (`tables-on-use`, the zenoh-pico preset since `786649378e`) does the same walk
through constructors that count rows (`PlacedTables::counted`, `RoomPlaces::counted`,
`EntityPlaces::counted`, `Sets::counted`, `FaceTable::made_by(Allocated::counted(..))`). Each writes a count the build already knows into a header.

### 1.3 Why: memory owned in many places

The api twin calls the global allocator (`<CHeap as GlobalAlloc>`) from **365 sites**: dealloc
286, alloc 69, realloc 7, alloc_zeroed 3. By the crate of the innermost wz line before each call:

| owner | sites | what they are |
|---|---:|---|
| session structure (`wz-capi-coop`, `wz-session-core`, `wz-runtime-coop`, `wz-host-sync`) | 174 (149 dealloc) | drop glue of owned `Vec`, `Box` and `Rc` in session values: `bounded::drop_row::<GroupSlot>` 37 (`multicast_dispatch`), the `CoopEngine` drop 18 + 7, `TransportState`, `LinkSupervisor`, `driver_loop`, `face::copied` |
| host stack types dropped inside engine bodies (`wz-runtime-posix`) | 30 | `Core` 6, `TransportState` 9, `CoopEngine` 5, `GroupSlot` 4, `GroupPlace::build` 2 |
| doors (`wz-capi-pico`, `wz-capi-port`, `wz-ext-pubsub`) | 125 | connectivity 20, get 12, string arrays 10, handlers 9, pubsub 8, bytes 7, ... |
| not attributed (`finish_grow`, `drop_glue`, `drop_in_place`) | 36 | `Vec` growth and generic drop |

Besides those 365, there are 46 calls that drop an `Arc<dyn Fn ...>`, 9 that drop an
`Rc<dyn Pace>`, 29 calls of `raw_vec::capacity_overflow` and 22 `RawVecInner` growths. The
allocator entry's own line (`no_std_host.rs:360`) is inlined into 162 bodies, 4,377 bytes
(breakdown 5).

Of those 365 sites, the contract needs one pair per kind of memory: the session's block, a table's
rows, a key, a door's object. The others are ownership spread over values. A session value that
holds a `Vec` is freed field by field through drop glue, where a region is freed once (P3: "No
reference counting inside a session").

## 2. The structure

### 2.1 Partial evaluation of the open (binding times)

The open is a function of three inputs with three binding times:

| input | known | examples |
|---|---|---|
| static | when the build is compiled | every `caps` bound, every type's size and offset, the policy, the features |
| open-time | at `z_open` | the zid, the endpoints, a config's lowered limits (`config-limits`, `runtime-plan`), the dial face's life |
| use-time | at each operation | rows, keys, links |

Specializing the open's interpreter for its static input leaves a residual program of the
open-time writes alone. This is the first Futamura projection, and binding-time analysis as
partial evaluation states it (Futamura 1971; Jones, Gomard and Sestoft, *Partial Evaluation and
Automatic Program Generation*, 1993, chapters 1 and 4). Rust's `const` evaluation is the
specializer: it knows `size_of` and `offset_of` exactly, which no generator outside the compiler
does. A build with `runtime-plan` makes the limits open-time. There the same plan function is
evaluated at the open, so one function serves both binding times and only the input's binding
time differs (`one-session-core.md` 3.6, `RegionPlan::of`).

### 2.2 The session image: one value whose zero is the empty session

The session's state is one `#[repr(C)]` type, the **image**. Its fields are the session core's
tables with their rows inline (`[MaybeUninit<Row>; N]`, N a `caps` constant), the face rows, the
key arena, and the engine and transport values (`Core`'s fields today). Two rules make the open
write nothing it does not use:

1. **Zero is empty.** Every field's empty state is all zero bytes (the `ZeroEmpty` contract,
   widened to the whole image). A count that a config may lower is stored as its difference from
   the build's bound, so zero is the build's bound. A pointer to rows does not exist: a table
   reaches its rows as a field beside its head, by offset. Memory the kernel or `calloc` hands
   zeroed is the empty session at no write and, on a host, at no resident page until a field is
   written (the System V ABI's `.bss` and anonymous mappings of zero-fill-on-demand pages).
2. **The open writes what differs.** The zid, the endpoints' texts, the lowered counts and the dial
   face's life. Nothing is lent, placed, bound or moved: `Core` is not built in a frame and moved
   in, because it is a field of the image.

This is data-oriented design (Acton, "Data-Oriented Design and C++", CppCon 2014; Fabian,
*Data-Oriented Design*, 2018). The layout is data the compiler computes, and code reaches it by
offset, with no pointer graph built at run time.

### 2.3 One owner: the region (or a table's first-use block)

Each memory a session reaches has exactly one owner: the image, or, in the on-use form, a
table's block taken at its first row. A row holds no owning pointer. A row with a callback holds
the C triple `(call, context, drop)` or its Rust equivalent as plain fields (P11). Its `drop` is
called by the row's latch when it is undeclared or at the close's walk of callback rows. Drop
glue never calls it. The close frees each owner once. This is region-based memory management
(Tofte and Talpin, "Region-Based Memory Management", *Information and Computation* 132(2), 1997)
in its explicit form, an arena per session. It deletes the 286 dealloc sites' shape: freeing a
region is one call, not a walk of every value that might own something.

### 2.4 One allocation entry per kind of memory (type erasure at the allocator)

The calls into the allocator are a non-generic core with typed wrappers (P5: "a non-generic core
plus thin typed wrappers"). It has four `#[inline(never)]` entry pairs over `(size, align)`:

| entry | what | form |
|---|---|---|
| `image::take` / `give` | the session's image (and, with `runtime-plan`, its tail) | both |
| `on_use::take_rows` / `give_rows` | a table's rows at its first row, all of its count, never moved | on-use |
| `on_use::take_key` / `give_key` | a key counted against the session's key budget (`HeapKey`) | on-use |
| `object::take` / `give` | a door's object zenoh-pico's API allocates (bytes, strings, a config) | both (a process pool behind it in the package) |

The pattern is the one `alloc::raw_vec` uses for its non-generic `finish_grow`. Here it is applied
to every allocation of the image, not only to growth.

The entries over the global heap have one body. The `no_std` leaf crate `wz-heap` holds
`GlobalHeap`, the first implementation of `wz_runtime_core::Allocator`; its body is the pair
`wz_heap::take_block` / `give_block`. `on_use`'s entries take through the pair, and
`wz_session_core::on_use` re-exports it. The blocks the session core, the cooperative runtime and
the engine take for themselves go through the same pair: the runtime's task table and fitted
cells, a kept value's head, the timer's slots, a once-made row, the peer planner, the cache ring
and the allocator's `ArenaMemory`. `wz-runtime-core` keeps its charter and holds no
implementation. `image` takes from an `ArenaMemory` and makes no call of its own.
`object` keeps its own body because a door answers a block of no bytes as a dangling address,
the shape it hands to a `Box`.

An entry does not make a call site smaller. The allocator's methods are already out of line
(`CHeap` in `wz-capi-pico/src/os/no_std_host.rs`), so what the line of the `#[global_allocator]`
static keeps at each of its 162 bodies (breakdown 5) is the call's argument setup: the size, the
alignment and the call. A call of `object::take` costs the same. What an entry buys is a refusal
answered as a value at every site that takes through it, and one place each kind's sites can be
counted. The bytes fall only where sites go away: rows that own no heap (D5.5), a region freed in
one call (2.3), and drop glue that gives back through an entry instead of each value's
`dealloc`. So D5.6 is accepted on the count of sites (C3), not on the shape of the entries.

### 2.5 The two forms over one structure

| | at-open (`CONFIG_WZ_TABLE_MEMORY_AT_OPEN`, every preset and profile, D12) | on-use (`CONFIG_WZ_TABLE_MEMORY_ON_USE`, retired by `docs/size/steps/tables-at-open.md`) |
|---|---|---|
| the open takes | one zeroed block: the image with every table's rows inline (and the `runtime-plan` tail) | the image with every table's head inline and no rows: a head is a zero pointer to a first-use block |
| a table's first row | writes the row | `on_use::take_rows` of the table's count, then writes the row |
| allocation after the open | none (C1nh: 0) | a table's first row, a key, a door's object: where zenoh-pico mallocs (`vendor/zenoh-pico/src/system/unix/system.c` @ `void *z_malloc(size_t size) { return malloc(size); }`) |
| a full heap refuses | the open | the call that needed the room, with zenoh-pico's code (`Z_ERR_SYSTEM_OUT_OF_MEMORY`) |
| the close | gives the block back | gives each taken table's block, then the image |

The plan function is one. Each form is a type argument of the table head (`Storage` in
`wz-session-core/src/bounded.rs`): `Region` holds the rows inline, `OnUse` holds a pointer
taken at first use. The algorithm over a table is written once, as now.

### 2.6 Zero overhead: what generality is kept, and where it is cut

"What you don't use, you don't pay for" (Stroustrup, *The Design and Evolution of C++*, 1994, 4.5)
is the rule for each generality the open keeps. Each one is cut at compile time, by a feature or a
type argument, so the zenoh-pico preset's image holds only the paths that preset uses. Each cut is
held by a check of the image itself (C9), never by the switch's name.

| generality kept | who needs it | where it is cut from the zenoh-pico preset | check (C9) |
|---|---|---|---|
| two storage forms (at-open, on-use) | the package (at-open, D12), the preset (on-use) | one per build: `tables-on-use`, the cfg `wz_on_use` (`crates/wz-capi-coop/build.rs` @ `fn table_policy()`), the `Storage` type argument instantiated once (P5) | in the on-use cells: `on_use::take_column` REQUIRED; `lend_session`, `bounded::Region`, `link_cells::OnLent`, `HostPages` FORBIDDEN. The reverse in the at-open cells, which are the live controls of each pattern |
| a plan evaluated at the open (limits from a config) | wz's `runtime-plan`, `config-limits` | the features themselves, off in `configs/zenoh-pico_defconfig`; the plan an image reads is a `const` there, so no load of a plan value is compiled | the explain's owner rows of the run-time plan and of `wz_capi_pico::config_limits` are 0 bytes in the on-use cells; a `runtime-plan` case is the live control |
| counts lowered below the build's bound (the difference fields of 2.2) | `config-limits` | a const-generic field that is zero-sized without the feature (`const _: () = assert!(size_of::<..>() == 0)` in the crate) | the assertion builds in every build without `config-limits`; `size_of` of the image equals the sum of its tables' with no difference field |
| the process pools of door objects reserved before a session (P7, decision Q1) | the package (no heap after the open) | `object-pool`; in the preset `object::take` reaches the allocator directly, as `z_malloc` does | `process_pool` FORBIDDEN in the on-use cells where the preset names no `object-pool` (D5.0 reads whether it does) |
| a callback in a Rust `Fn` form beside the C triple (P11) | the Rust ABIs, on the tokio engine | the pico ABI's rows hold the C triple only | no drop of `Arc<dyn ..>` in `wz-capi-coop`, `wz-session-core`, `wz-runtime-coop` (C3) |

The patterns are names of out-of-line bodies. A path that is inlined everywhere has no symbol, so
it is checked by the explain's owner rows (bytes by source module through the line table), which
see inlined code. The analysis agent's addendum to the 2026-12-02 breakdown gives this area's
unreached bytes. D5.0 records that figure beside the census.

## 3. Alternatives, and why each is rejected

| alternative | why not |
|---|---|
| A. Keep the run-time lend and shorten it (`session-open.md` O2 to O4, O9) | bounded at about -2,200 to -4,500 on the client by that lane's own estimate; the interpreter stays and every new table adds a line to its walk |
| B. A generator outside the compiler writes the offsets (`wz_config.py` emits Rust consts) | it cannot know `size_of` and `offset_of` of Rust types; two sources of truth for one layout. `wz_config.py` keeps generating the limits, as now |
| C. One static image in `.bss` (no allocation at all) | one session per process, and the RAM paid when no session is open; zenoh-pico opens any number of sessions. Stays the MCU images' own form (`wz-session-mcu`), outside this design |
| D. zenoh-pico's form: an allocation per object, lists (`_z_list`, `_z_hashmap`) | gives up the bounded tables (a table at its bound refuses as zenoh-pico's full heap does, `subscriber_bound`), generation-checked handles (P3, P10) and O(1) finds, and makes more allocation sites, not fewer |
| E. On-use tables that grow as entries come (doubling) | a row moves, and pinned rows and slot handles do not survive a move (P3, P11's latch); accepted 2026-12-02 that a first-use block of the whole bound is the on-use form |
| F. The at-open image for the zenoh-pico preset | the open writes and keeps every table's rows; this is what `58ae722d86` made, which `786649378e` undid (region probe: the open's written pages +8) |
| G. Box the callbacks (`Arc<dyn Fn>`) and keep drop glue | 46 `Arc` drop calls and the drop glue around them; P11 already makes a callback's life a property of its row |

## 4. Contracts this changes, and the switch that keeps each stronger one

| contract | before | after | switch |
|---|---|---|---|
| no allocation after the open (D12) | held by the region form | held by the at-open image | `table-memory=at-open`, on in the host profiles (`host-peer`, `host-peer-ext`), off in the zenoh-pico preset |
| the open refuses when the session's memory is missing | both forms reserve the state at the open | at-open: the whole image at the open; on-use: the image (heads only) at the open, each table at its first row | same switch |
| a config lowers a session's limits (`config-limits`) | the plan laid out at the open (`runtime-plan`) | stored as differences from the build's bound; with `runtime-plan` the plan function evaluated at the open | `config-limits`, `runtime-plan`: wz's own, off in the zenoh-pico preset (`configs/zenoh-pico_defconfig`) |
| a callback's drop runs once, after its last call (P11) | row latch plus drop glue | row latch alone; the close walks callback rows | none: kept in every form |
| a table at its bound refuses with zenoh-pico's code | kept | kept (`crates/wz-capi-pico/tests/subscriber_bound.rs`) | none |
| the number of sessions open at once is bounded (`ENGINE_ROWS`) | when a reader is built | unchanged here (`session-open.md` O5 decides it) | none in D5 |

No contract of zenoh-pico's is weakened in its preset. No contract stronger than zenoh-pico's is
added to the preset: `config-limits` and `runtime-plan` stay off there.

## 5. Steps, each landable alone

Each step deletes its old path in the same commit, keeps every test, and is read on the cells of
section 6 before it stays. A step that does not reach its floor is reverted or redesigned. It is
not kept at a smaller gain.

| step | change | deletes | waits on | floor (api / client, at-open; on-use cells in 6) |
|---|---|---|---|---|
| **D5.0** | measurement only: a case `pico-api-coop-nostd-on-use` (the api twin's features on the zenoh-pico preset's form, 12-02 ruling 5); the on-use rows' body (`on_use::take_column`) forbidden in the at-open cells, each the live control of its on-use twin (2.6's other patterns enter with the step that makes each cut, C9); the allocator call-site census in the size ledger's explain (calls of the global allocator's methods by owning module and method); every cell of section 6 read at the base | nothing | nothing: its readings are on main's ruler (section 6, Rulers) | 0 |
| **D5.1** | zero is the build's bound: every count a table or the open stores becomes the difference from its `caps` bound; the on-use `counted` constructors take nothing and write nothing | `PlacedTables::counted`, `RoomPlaces::counted`, `EntityPlaces::counted`, `Sets::counted`, `Allocated::counted` as writes | D5.0 | -500 / -300 |
| **D5.2** | rows inline in the region form: `Region`'s rows a field beside the table's head; `StateRegion` is the tables with their rows | `place_region`, `place_seqs`, `RegionLines` descriptions (`StateRegion::DESCRIPTION`, `REGISTRY_REGION_LINES`), `RegistryRegion::bind` | D5.1 | -2,000 / -1,200 |
| **D5.3** | the image: `Core`, the transport's and the engine's values and the face rows fields of one `#[repr(C)]` type, taken zeroed by `image::take`; the open writes the zid, the texts, the lowered counts and the dial face's life where they lie | `lend_session`, `SessionLent`, `LentHold`, `engine_of`'s second write, `assemble`'s moves, `lend_peer_pools`, `Sets::reserved`, `Departed::lent` at the open; `ArenaPlan` in a build without `runtime-plan` | D5.2; lane U1's S1 (the pump) is read first so the face rows' read half is not laid out twice | -4,000 / -2,500 |
| **D5.4** | `RegionPlan::of`: the image's tail offsets from one `const fn` of the limits; with `runtime-plan` the same function at the open, its result the head's one plan value, read by the accessors (folded to constants elsewhere) | `lay_out_open`, `OpenPlan`'s run-time walk, `region_plan`/`lay_region_plan` | D5.3 | -1,000 / 0 |
| **D5.5** | rows own no heap: `GroupSlot`'s and `MemberDeclarations`' vectors, the listener's `Listening` vector, `Arc<dyn Fn>` session callbacks, `Rc<dyn Pace>` become rows of tables the plan counts or plain fields (P11 triples, an enum for the pace). Out of scope: `GroupKeyexprAnswers` (`declared` and `owed`, the latter `OwedKeyexprs`). Since `994e838921` the cooperative engine answers a member's keyexpr ask from its session table (`CoopTables`), so neither vector is in a pico or coop image; their one user is `wz-runtime-tokio`'s `GroupKeyexprs`, and they go with that table when the tokio engine moves onto the one session core | drop glue of those types; their `dealloc` sites | D5.3 | -3,000 / -500 |
| **D5.6** | one allocation entry per kind (2.4): every remaining `Box`, `Vec`, `String` and `Arc` of the image goes through `image`, `on_use` or `object`; the census of D5.0 becomes a ratchet. Accepted on the site count (C3), since an entry leaves a call site's size as it was (2.4). Its first part, the doors' `object` entry with a link's texts refused as a value, is read before D5.5. Read (`3420bdaa50` against `2ba62534de`, api): +254 bytes, of which the three `object` bodies are +36 and the allocation refused as a value where the doors aborted before is +218 (a link's texts +144, a scouted hello's and a string array's copies +74), zenoh-pico's own contract (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`), accepted on correctness; the doors' +670 and the driver's -428 are the line tables moving `Connectivity::fan`'s code into the doors. The pico ABI's direct allocator calls fell from 14 to 10 (`edf5b8021c`), 4 of them outside `image`, `on_use`, `object` and `os` (`object_slot` 1, `process_pool` 3). The entries over the global heap have one body, `wz-heap`'s `GlobalHeap` (2.4, C3) | allocator call sites, each with its argument setup (162 bodies carry the entry's line today); `finish_grow` callers | D5.5 (the doors' part waits on nothing) | -2,500 / -1,000 |

The sum of the floors is -13,000 on the api twin and -5,500 on the client, inside the breakdown's
estimate for S5 (8 to 15 KB api, 5 to 8 KB client) plus the allocation sites S5 names. Each
figure is an estimate to be read at its step.

Keys of the on-use form (D5.5). In the round form (`wz_round`) on `tables-on-use`, a key that
names a peer's alias is copied into the round's own `keys` for each such sample. It is not held
where the alias keeps it: `HeapKey::held()` is `None` (the `KeyBacking` default in
`bounded.rs`), and `Core::open` calls `Round::reads_keys_in` only without `wz_on_use`, so
`Table::held_key` never takes `Place::Held`. The lent form holds the arena block instead
(`KeyRef::hold_apart`). Once D5.5 puts the on-use keys in the region (`KeySpace`), the round reads
them where they lie, the copy goes, and the in-place test of a key named by an alias the peer
undeclares expects the declared key in both forms again.

D5.5, the rows of `MemberDeclarations`. Of d7 section 9's growing vectors, the two of
`MemberDeclarations`, its `held` ids and the dispatcher's `departed` members, are closed by
MP11 of `multicast-parity.md`: MP11 removes `MemberDeclarations`, `departed` and the state of a
member owing retractions, and a member's declarations become the session's remote declaration
rows, so a column placed for either here would be code MP11 deletes. The `held` column already
on this lane's branch (`e6c63dfcf8`, `9c483bfcb6`: `[HeldIds; 3]`, a new id past a kind's rows
refused and counted) stays until MP11 removes it with its type; `departed` gets no code in D5.5.
The other rows are other lanes' (`LinkSupervisor::listeners` and the ext listeners' `blocks`
U1's, `ANSWERING` D3's, `periodic_requests` the advanced lane's). The bytes of each row are
measured by the main session.

Owners. D5.4 is `RegionPlan::of` of `one-session-core.md` 3.6. Lane U1 holds no commit of
it (U1, 2026-12-02) and this lane takes it. D5.3 shares `engine.rs` and the face rows with U1's
S1, so its order against S1 is the main session's. Until the main session orders it, D5.3 is
written after S1.

## 6. Acceptance criteria, fixed before code

These follow the discipline of SCE ADR 0168: each criterion names its measurement, its cells and
its pass rule, and none is changed after the first commit of D5.1. A step that fails one is
reverted.

**Cells.** Every criterion is read on four cells:

| cell | features | form |
|---|---|---|
| `pico-client-coop-nostd` | client | at-open |
| `pico-client-coop-nostd-on-use` | client | on-use |
| `pico-api-coop-nostd` | the package twin's | at-open |
| `pico-api-coop-nostd-on-use` | same features | on-use (added by D5.0) |

**Rulers.** A step's readings are taken on main's ruler at the time of the step: the stripped
library's text against the zenoh-pico reference main builds, and the size ledger's function bytes
against the same reference. Those readings are the step's deltas, and section 5 records each one
beside its estimate, from the step's own run. The criteria that compare a cell with zenoh-pico at
its best (C1's ratio and C2's 2,216 bytes) are read on the 12-02 stick, `alloc-bytes/pico-best`
for the host ceiling and `function-bytes/pico-best` for the size ledger, once the reference build
of zenoh-pico at its best lands on main. Until then C1 and C2 are graded by their deltas alone.

**C1 Loaded bytes.**
- Measurement: the 12-02 ruler: the stripped library's `SHF_ALLOC`, non-`NOBITS` sections. The
  reference is zenoh-pico at its best (public API exports only, same compiler, opt level, LTO and
  gc-sections). Until that build exists, the current reference is used and the cell is read again
  when it lands.
- Per cell, each step: no area of the size ledger rises. One exception: a rise in one area is
  accepted only where the same commit's explain shows the bytes moved from another area of the
  same job and that job falls (P9's job rule).
- Per cell, end of D5.6: the total falls by at least the floors' sum (api at-open 13,000; client
  at-open 5,500; client on-use 9,000, which includes the on-use excess of 1.1; api on-use 15,000).

**C2 The open's assembly.**
- Bodies counted: `assemble`, `lend_session`, `engine_of`, `StateRegion::place`, `place_region`,
  `RegistryRegion::bind`, `lay_out_open`, the `counted` constructors, `image::take`, and what
  replaces them.
- Pass, end of D5.4: at most 2,216 bytes per cell, zenoh-pico's own assembly (1.1).

**C3 Allocator call sites.** D5.6's acceptance row. The entries' shape is not graded: it does not
change a site's size (2.4).
- Measurement: the D5.0 census.
- Pass, end of D5.6, per cell:
  - at most 16 sites;
  - every direct call of the global allocator lies in one of `wz_heap`, `object` or
    `wz_capi_pico::os`, which is where the sites are counted (`image` and `on_use` take through
    an `ArenaMemory` and `wz_heap`);
  - no drop of an `Arc<dyn ..>` or `Rc<dyn ..>` in `wz-capi-coop`, `wz-session-core` or
    `wz-runtime-coop`.
- Each step: the count never rises.
- The one body (`wz-heap`, 2.4), pass at its commits:
  - `wz-heap` is `no_std`, its one dependency `wz-runtime-core` with no feature;
  - `GlobalHeap` implements `wz_runtime_core::Allocator`, and its `alloc` and `dealloc` are
    `take_block(layout, false)` and `give_block`;
  - `wz-runtime-core` still holds no implementation;
  - `take_block(layout, zeroed)` and `give_block` are `#[inline(never)]` and generic over nothing;
  - a layout of no bytes answers `None` and takes nothing, and a refusal of the heap answers
    `None`; a unit test holds each of the two, and one holds a zeroed block reading zero;
  - `wz-session-core` and `wz-runtime-coop` name `wz-heap` only under their `alloc` feature,
    and each builds without that feature;
  - `wz_session_core::on_use` re-exports the pair and `wz-capi-coop` takes through it;
  - outside test code, `wz-session-core`, `wz-runtime-coop` and `wz-capi-coop` make no direct
    call of `alloc::alloc::{alloc, alloc_zeroed, dealloc, realloc}`;
  - a `Box` made over a block of the pair holds a block of the global allocator, so its drop
    gives the block back to the same heap;
  - the crate has its rows in the census (`crates.md`, `files.md`, slice S9).

**C4 Instructions.**
- Measurement: callgrind with toggle-collect, through `scripts/pico-compare.sh`'s opprofile.
- Pass, each step: `z_open` Ir per call never rises.
- Pass, end of D5.4: `z_open` Ir per call at most 0.7 of the base.
- Pass, each step: the receive (put to callback) and the fragment rejoin Ir per message stay at
  most 1.01 of the base.
- No step adds an instruction on the receive path by design. A rise there is a finding.

**C5 Stack.**
- Pass, each step:
  - `stack_frame_gate.py`'s worst chain from `z_open` never rises;
  - no frame of 1 KiB or more is added;
  - the MCU image's static bound (`stack_bound_gate.py`, `deploy/resource_budget.json`
    `static_bound_bytes`) never rises.

**C6 RAM.**
- Measurement: the 12-02 RAM ruler, static (`.data` + `.bss`) + peak heap + peak stack under the
  parity workload, and `crates/wz-capi-pico/tests/system/files/region_pages.rs`'s `grown_kib` at `open`, at
  `one-face` and at `max-faces`, at the zenoh-pico preset's limits.
- Pass, each step, at-open: `grown_kib` at `open` never rises.
- Pass, each step, on-use: `grown_kib` at `open` stays at most 52, the reading of `786649378e`.
- Pass, each step, every cell: the RAM ruler's sum never rises.

**C7 MCU footprint.**
- Measurement: the firmware ruler (`deploy/upstream_parity.json`), the linked small-app image's
  text + rodata + data.
- Pass, each step: no MCU cell rises.

**C9 Zero overhead.**
- Measurement: the cuts of 2.6, as forbidden and required patterns of the four cells in
  `scripts/lib/capability_cost_gate.py` (its PRESENCE rule: each forbidden pattern is required in a
  live control), and as owner rows of the size ledger's explain.
- Pass, from the step that makes each cut: every FORBIDDEN pattern is absent from the zenoh-pico
  preset's cells and present in its control.
- Pass, end of D5.4: the unreached bytes of the open's job in the on-use cells, as the analysis
  agent's addendum counts them, are 0.

**C8 Contracts.** Each step keeps all of the following:
- C1nh at 0 for the package form (`scripts/lib/no_heap_ratchet_gate.py`; the C1nh refusal of a
  host profile resolved to on-use);
- `subscriber_bound`, `no_heap_after_open`, `open_heap`, `allocation_faults` (a failed
  allocation at every point of `z_open` and of a declaration, answered and leaking nothing);
- the key store's bound in both forms (`keyexpr::arena_key_tests`);
- the differential tests against zenoh-pico.

## 7. Documents this amends, when its step lands

| document | section | change | step |
|---|---|---|---|
| `docs/c-abi-architecture.md` | P3 | the region is "laid out by the build as a value of one type, zero its empty state; the open takes it zeroed and writes what differs" (at-open), or takes each table at its first row (on-use), and is "reserved at open" no longer as a walk | D5.3 |
| `docs/c-abi-architecture.md` | 5 (Migration), 9.1 | the open's cell and its owner | D5.3 |
| `docs/design/one-session-core.md` | 3.6 | `RegionPlan::of` as the image's tail; the image replaces "place the region by the same walk" | D5.4 |
| `docs/size/steps/heap-native.md` | 2.1, 9.1 | the two forms of 2.5 over one image | D5.3 |
| `docs/c-abi-migration/session-open.md` | 4 | O2, O3, O4 and O9 closed by D5.3 (the open no longer lends or moves its tables) | D5.3 |
| `docs/c-abi-migration/contract-switches.md` | C28 | the at-open form's open as the image | D5.3 |

## 8. What this note does not claim

- No figure here was built or measured by this lane. The census of 1.3 was read from the build of
  that day.
- That the floors are reached. Each is read at its step and the step is reverted when it is not.
- That D5.3's order against U1's S1 is decided. It is the main session's.

## 9. What is left, read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build.

| step | on main | evidence |
|---|---|---|
| D5.0 | in: the on-use cases are read by the register | `docs/size/README.md` (`pico-client-coop-nostd-on-use`) |
| D5.2 | in: `place_region` gone, the rows at fixed offsets | `docs/design/region-rows-at-fixed-offsets.md` |
| D5.3 (the image) | in: the open takes the session's image zeroed (`image::take`, `image::take_with_arena`), `SessionLent` gone; the lent and the region columns are one type | `crates/wz-capi-coop/src/engine/open/region.rs`, `open/on_use.rs`; `crates/wz-session-core/src/bounded.rs` (`SpanVec`, `SpanSlots`) |
| D5.4 | in as a `const fn` of the limits (`region_plan`, `lay_out_open`) | `crates/wz-capi-coop/src/arena.rs`, `engine.rs` |
| D5.5 | in for the pace (`PlacedRef<dyn Pace>`, no `Rc`); the member rows are MP11's (section 5) | `crates/wz-capi-coop/src/engine/group.rs` |
| D5.6 | in: its first part (`3420bdaa50`), the rest as D5-L2a to D5-L2d (`d4c2907d5a`, `c18689d433`, `6a0db161c6`, `6f27e81dfe`) | section 5, below |
| D5.1 | in since this reading, as D5-L1; it read: the `counted` constructors still write each table's count at the open | `crates/wz-capi-coop/src/engine/registry/counted.rs`, `state_places.rs`, `registry/sets.rs`, `arena.rs`, `engine/group.rs`, `engine/gossip/held.rs` |

**Why the cells stand.** The open-close cell (sessions 21,312 B against 3,266; driver 2,304 against
233) and the heap cell (4,590 against 1,521) are, after the steps above, the open still writing what
the build knows: every table's count stored at the open (D5.1), and the allocation sites not yet
behind the one entry of their kind (D5.6's rest). The open as a plan of the build, the close a Close
per face and the endpoint form are the sessions lane's step rem-P5
(`docs/design/sessions-remainder.md` 4e), which writes the same open: this lane does not write it.

| step | change | deletes | test, red when | estimate (api / client) |
|---|---|---|---|---|
| D5-L1 | D5.1: zero is the build's bound; a table's count is the difference from its `caps` bound, so a table the open does not lower is written by no store | the `counted` constructors as writes | a session image taken zeroed reads each table's room at its build bound with no store of the open (red when a `counted` store is kept: the image's bytes after the open differ from zero at the count's place) | 300 to 500 / 200 to 300 |
| D5-L2 | D5.6's rest: every allocation of the image through the entry of its kind, the census a ratchet | each remaining direct allocator call's argument setup | the census's ratchet (red on a site added outside `image`, `on_use`, `object`) | 0 to 2,500 / 0 to 1,000 (section 2.4: an entry leaves a site's size as it was) |

Order: after rem-P5, which writes the open these steps read; D5-L1 before D5-L2. D5-L1 is on main
(api -4,311, client -1,466). It did not wait on rem-P5, and D5-L2 does not either where its sites
are not in the open.

**D5-L2's sites**, by the callers of the allocator in an image of each cell (2026-12-11, lane
sized-1210): 41 bodies in `pico-client-coop-nostd`, 87 in `pico-api-coop-nostd`. As section 2.4
says, a site falls only where it goes away, so the step takes the sites of what no build fills:

| part | site | why it goes |
|---|---|---|
| D5-L2a | `FrameExtensions`' drop (138 B, 7 callers in the client) | every frame's records are lent, so the outcome it is a field of never holds an entry |
| D5-L2b | `WaitRoom::reserved`'s own copy of `RawVecInner::finish_grow` (146 B) | a buffer of a known size is one block of `wz-heap`, not a growth |
| D5-L2c | `Arc<dyn OwnMappingSpace>`'s drop (105 B) in a face row | the cooperative engine reads its own ids from the session's tables and installs no handle |
| D5-L2d | the growth of `z_encoding_to_string`'s buffer (`push_heap_bytes` 162 B and its `finish_grow` 122 B) | the rendering is at most three parts, written into the string's own block |
| rest | the session's own drop glue | D8-L2, on the close rem-P5 leaves |
