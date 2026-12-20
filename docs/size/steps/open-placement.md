# The open in one placement: its stack and its heap (replacement OP)

Status: design, 2026-12-19, lane `open-place-1219`. Replacement OP, steps OP-1 to OP-7 and the
stack steps (section 5, `deploy/size-steps/register/OP-*.toml`). Kind: a structural replacement,
judged at its completion (section 6). It takes over OI-7 of `open-close-one-image.md` (10.4, item 1),
handed to this lane by the main session on 2026-12-19 (its lane had made no step for 17 hours), and
carries OI-7b's entropy cell (branch `oi7b-1218`) by cherry-pick. Figures are marked **M** where they
are a measurement of the main session's (the comparison run below), **R** where read from the
code at origin/main `13619cd1a8`, and **E** where estimated.

## 0. The cells

The comparison run of the pico C ABI over the cooperative engine (core `946d475d81`): the core's
static library of the shipped profile, x86_64 Linux, profile `capi-nostd`, its configuration
`configs/zenoh-pico_defconfig` with the shipped profile's lines merged (a peer, the program's
transport, a time base, an entropy source, the application's drive). Two sessions in one process,
the first listening and the second dialling it, each opened by `z_open` over the program's
transport, its time base and its entropy source, then driven by `zext_session_step` for 8 puts,
8 queries and 4 churns. Only the library's frames are counted on the stack. **M**

| cell | wz session 1 | wz session 2 | target |
|---|---:|---:|---:|
| stack peak, the library's frames | 26,024 | 26,024 | 2,872 / 5,192 |
| heap at open, bytes / blocks | 1,968 / 20 | 728 / 14 | 0 / 0 |

The targets are the main session's (2026-12-19): the stack peak at or under the given figure for
each session, and no block of the heap taken for the open: whatever the session keeps lies in the
one placement its open makes, the session's image, which the build or the program sizes (the
owner's ruling of 2026-12-19: one engine, memory taken only at the open). Both cells are the
open's: the stack peak is one chain under `z_open`, and every block is taken by the open or by
the objects the program makes for it.

## 1. What costs what

### 1.1 The stack: one chain

Both sessions peak at the open, in one chain of three frames (98 % of the peak) **M**:

| frame | bytes | where |
|---|---:|---|
| `place_session` | 10,544 | `crates/wz-capi-pico/src/session.rs` (`place_session`) |
| `Session::assemble` | 5,584 | `crates/wz-capi-coop/src/engine.rs` (`assemble`) |
| `Session::engine_of` | 9,344 | `crates/wz-capi-coop/src/engine.rs` (`engine_of`) |
| **the chain** | **25,472** | of 26,024 |

The values the chain makes, by their sizes in the debug information **M**: the open's input
`OpenInput` 1,376 (its `CoopConfig` 1,272), `config_limits::Stated` 648, `SessionLimits` 584,
`registry::Sets` 616; the engine's places, written where they stay: `EngineHalf` 6,376,
`SessionState` 7,336, `Session` 29,624. What each frame holds, its allocas and the frame the
linked image gives it, is the reading of section 1.3 (**M**, asked of the main session).

What the code does, read **R**:

- `place_session` reads the config into `OpenReading` and `Stated`, copies the limits and the
  policy into `OpenSnapshots`, builds the dial views, the groups, the links (`session_links`) and
  the storage, then builds the whole `OpenInput` (its `CoopConfig` of 40 fields) as an argument
  of `Engine::assemble`, in its own frame, and after it the handle's parts (`ExtParts`).
- `Session::assemble` takes `OpenInput` by value and moves its config into a local
  (`let mut config = config` where a field is taken out), plans the session (`plan_session`),
  inlines the lend (`lend_session`, which makes `registry::Sets` and `TransportTables` in this
  frame), and writes the state field by field at its place, the config last: the config is a
  value of this frame from the first line to the last.
- `Session::engine_of` reads the state it was handed, makes the engine's parts (`ReaderOwn`,
  `RowsTimers`, `PathTasks`, the face slots `taken`, the plan room, the owed answers, the
  locks) and writes each through a field pointer of the claim (`addr_of_mut!(..).write(..)`):
  a part made by a call and written through a raw pointer is made in this frame first and then
  copied, since the compiler cannot prove the pointer's place free while the call runs.

### 1.2 The heap: twenty blocks

Each row is the first wz frame past the allocator **M**, its owner and what it is **R**. Session 2
takes the rows marked s2 as well (its own transport, its own links' waits and wakes, its one row
of admission and of claims); the time base and the entropy source are session 1's objects, which
session 2 is not handed.

| # | bytes s1 / s2 | site | what | kind |
|---:|---:|---|---|---|
| 1 | 352 / 32 | `LinkBook::try_with_order` (`wz-session-core/src/link_admission.rs`) | the admission's rows, `Vec<LinkRow>` reserved for the plan's links (11 x 32; 1 x 32) | open |
| 2 | 312 / 48 | `SeatWaits::reserved` (`wz-runtime-coop/src/faces/wait.rs`) | the seat's kept waits | **already 0**: `f53000daee` deleted the seat's waits |
| 3 | 264 / 24 | `ClaimRoom::reserved` (`wz-capi-coop/src/engine/direct.rs`) | a claim's place for each face set (11 x 24; 1 x 24), `alloc::alloc` | open |
| 4 | 200 / - | `Pool::take` (`wz-node-time/src/time_base.rs`) | a time base, `Box::leak` once per process | the program's object |
| 5 | 128 / - | `Sleepers::set_aside` (`wz-node-time/src/time_base.rs`) | the time base's table of watches grown for the session's slot | open |
| 6 | 104 / 104 | `transport_over` (`wz-capi-coop/src/program_port.rs`) | the transport's table behind its lock, `Box<PortLock>` | the program's object |
| 7 | 88 / 88 | `link_clock` (`wz-capi-coop/src/time_base.rs`) | the links' clock over the time base, `Arc<TimeBaseLinkClock>` | open |
| 8 | 72 / 72 | `clock_moves` (`wz-capi-coop/src/time_base.rs`) | the session's word that the time moved, `Arc<TimeBaseMoves>` | open |
| 9 | 64 / 64 | `Waits::new` (`wz-runtime-coop/src/app_link.rs`) | the program links' wake, `Arc<LinkWake>` | open |
| 10 | 56 / 56 | `zext_transport_new` (`wz-capi-pico/src/app_transport.rs`) | the transport's handle, `Arc<AppTransport>` | the program's object |
| 11 | 56 / 56 | `every_wake` (`wz-runtime-coop/src/either_links.rs`) | the session's wake of the stack, `Arc<Counted>` | open |
| 12 | 48 / 48 | `transport` (`wz-capi-coop/src/program_port.rs`) | the program's calls, `Box<ProgramCalls>` | the program's object |
| 13 | 48 / 48 | `SharedLast::try_new` (`wz-capi-pico/src/last_timestamp.rs`) | the session's last timestamp, a counted block | open |
| 14 | 48 (two) / - | `zext_entropy_new` (`wz-capi-pico/src/entropy.rs`) | the source's hold and its `Arc<ProgramEntropy>` | the program's object |
| 15 | 48 / 48 | `heap_head` (`wz-runtime-coop/src/link_cells.rs`) | the entropy source's counted cell (`SessionEntropy::try_held_by`, `HeapCells`) | open |
| 16 | 24 / - | `over_calls` (`wz-node-time/src/time_base/program_calls.rs`) | the program's time calls, `Box<dyn ProgramTime>` | the program's object |
| 17 | 24 / 24 | `Waits::stack_waker` (`wz-runtime-coop/src/app_link.rs`) | the stack's waker, `Arc<StackWoken>` | open |
| 18 | 16 / - | `zext_time_base_new` (`wz-capi-pico/src/time_base.rs`) | the time base's hold, `Box<TimeBaseHold>` | the program's object |
| 19 | 16 / 16 | `build_clock` (`wz-node-time/src/node_clock.rs`) | the node clock's epoch source, `Box<dyn EpochSource>` | open |

By kind, at origin/main (row 2 gone) **R**:

| kind | session 1 | session 2 |
|---|---:|---:|
| the open's own blocks (rows 1, 3, 5, 7, 8, 9, 11, 13, 15, 17, 19) | 1,160 / 11 | 472 / 10 |
| the objects the program makes before the open (rows 4, 6, 10, 12, 14, 16, 18) | 496 / 8 | 208 / 3 |
| already 0 (row 2) | 312 / 1 | 48 / 1 |

### 1.3 The chain's frames, read (M1)

The comparison build compiled again with its IR kept (the same command, the same core), each
frame read twice: in the linked program (its prologue: `sub rsp`, six pushes and the return
address) and in the IR before link-time optimisation (the allocas, by size) **M**:

| frame | linked | IR allocas | the largest values of the IR |
|---|---:|---:|---|
| `place_session` | 10,672 | 112, 18,042 B | the session's links (`EitherLinks`, 2,784) three times: the value made, the `Result` it came in, and the argument's temporary (8,352); `OpenInput` 1,376; `OpenSnapshots` 664; `Stated` 648; `SessionLimits` 584; `UdpEndpoint` 448 twice |
| `Session::assemble` | 5,584 | 92, 10,891 B | the links' supervisor over them (`LinkSupervisor<EitherLinks>`, 2,824); `CoopConfig` 1,272; `registry::Sets` 616; the plan (`ArenaPlan<0>`) 600; `SessionLimits` 584; `EngineParts` 256; `PlacedNodeHlc` 168 twice |
| `Session::engine_of` | 9,344 | 8, 385 B | nothing large: its linked frame is what link-time inlining brought into it, the engine's half (`EngineHalf`, 6,376) made by a call and then written |

So the chain is three values moved, not three frames of work:

- the session's links, 2,784 B, are made by value in the door's frame, moved through a `Result`
  and an argument, and moved again into the supervisor (2,824 B) in the open's frame before they
  reach their place in the engine: four copies on the chain where the place holds one;
- the config (`CoopConfig` 1,272 B in `OpenInput` 1,376 B) is built in the door's frame and moved
  into the open's;
- the engine's half (6,376 B) is made by a call and returned into the frame that writes it.

Each is made where it stays in the stack steps (section 5, OP-S1 to OP-S3).

### 1.4 Readings asked (M2)

At each step's tip: the comparison run's stack peak and heap at open for both sessions, and the
size verdict's four images (`scripts/size-verdict.sh`).

## 2. The structure

**The session's memory is one placement.** The open reserves one image for the session (the
state's region, the engine's place and the arena the plan lays out after them,
`crate::image::take_with_arena`), from the memory the build names (`HostPages`, a region the
image places) or the region the program states (`object-pool-region`). Everything the session
keeps for its life is a row of that plan, laid out by the plan's one walk (`lay_out_open`, a
`const fn`, so a region the build lays out holds the rows too) and made at its offset by the lend,
as the waits of a read (`ArenaPart::ReadWaits`), the faces' rooms and the admission's own place
already are. A value made at its offset is owned by the session's state, dropped by its drop and
given back with the image; nothing takes a block of its own, so nothing is refused after the
image is taken and nothing is given back but the image.

What is counted beyond the session (a waker the program may keep past the session's close) counts
the image itself, as the runtime's place already does (`runtime_place` of the arena: the block
goes back once the session and the runtime's last holder have let go), not a block of its own.

**No frame of the open holds a value it hands on.** The open's values are made where they stay:
the config, written once by the door into the input the engine moves into its place, is handed by
reference and moved once, from the door's frame into the engine's place; a part of the engine is
made through a pointer to its field (an `init_at` of the part, as `ReaderSeat::init_at`,
`PlanRoom::init_at` and `Deliveries::init_at` are) and not returned by a call and then copied;
the lend's tables are made at their offsets and handed on by their places, not as values of the
open's frame. Each frame of the chain is then its own bookkeeping, and the chain the sum of three
small frames.

### 2.1 Each block of the open, made at its offset

| # | the value | its row of the plan | what it lies in after | deletes |
|---:|---|---|---|---|
| 1 | the admission's rows | `ArenaPart::LinkAdmissionRows`: `plan.links()` rows of `LinkBook::row_bytes()`, beside `LinkAdmissionState` | `LinkBook` over the sequence it is handed (`SeqGrow<LinkRow>`): a `LentSeq` over the row in the cooperative engine, a `Vec` in the engines that grow (tokio, the router, the zenoh-c core), one body | `admission_rows` and its heap refusal; `LinkBook::try_with_order`'s reservation in this engine; `open_row`'s `try_reserve`/`spare_capacity_mut`/`set_len` (a `push_with` of the sequence) |
| 3 | the claims' places | `ArenaPart::ClaimRoom`: `plan.face_sets()` places of a claim's bytes (`OpenHolds::claim`), where reads lead (`wz_leaders`) | `ClaimRoom` over the span | `ClaimRoom::reserved` (`alloc::alloc`), its `Drop` (`dealloc`), `claim_room` and its refusal |
| 15 | the entropy source's cell | `ArenaPart::EntropyCell` (OI-7b) | `SessionEntropy::placed_by`, a `CellRc` owned by its place | OI-7b's list: `SessionEntropy::try_held_by`/`try_locked` at the open, their refusal |
| 9, 11, 17 | the program links' wake, the session's wake of it, the stack's waker | one row of the links' wake, laid with the links' place | a wake at its offset whose wakers count the image (`StackWake` over the place) | `Waits::new`'s `Arc<LinkWake>`, `every_wake`'s `Arc<Counted>`, `stack_waker`'s `Arc<StackWoken>` |
| 7, 8, 5 | the session's watches of its time base | one row of the session's watches (two: the session's word, the links' clock) | each watch a node the time base lists (an intrusive list, its node in the session's place); the time base keeps no table | `clock_moves`' and `link_clock`'s `Arc`, `TimeBaseHold::reserve`, `Sleepers::set_aside`'s growth and the watch table (`watching`, `watch_slots`) |
| 13 | the session's last timestamp | a place of the ABI's for the session (`PicoPlaces`, `AbiPlaces`) | `SharedLast` over the place, counted by the image | `SharedLast::try_new`'s block (`try_box`) |
| 19 | the node clock's epoch source | inline in the node clock's place (`PlacedNodeHlc`) | `NodeEpoch` holding its source by value | `build_clock`'s `Box<dyn EpochSource>` |

### 2.2 The objects the program makes

Rows 4, 6, 10, 12, 14, 16 and 18 (session 1: 496 B in 8 blocks; session 2: 208 B in 3) are the
objects the program makes for the open before it opens: `zext_transport_new`,
`zext_time_base_new` and `zext_entropy_new`, each held through an owned handle of one word. They
are this replacement's (the main session, 2026-12-19): the cell is heap 0 at the open, and the
reference keeps such state in storage the program gives it.

The library already has the one structure for an object a program holds through the ABI and no
session holds for it: a slot of the process pool of the object's kind (`object_slot::Kind`,
`crate::process_pool`), reserved with the pools by the first object, from the build's counts or
the program's (`zext_object_pool_reserve`), or placed over memory the program hands over
(`zext_object_pool_place`, `object-pool-region`), with no fall back to the heap: a pool with no
room refuses the object. A transport, a time base and an entropy source are such objects. Each
becomes one kind, its whole object one value in its slot, made in place:

| object | today (blocks) | in its slot | deletes |
|---|---|---|---|
| a transport | `Arc<AppTransport>` 56, `Box<PortLock>` 104, `Box<ProgramCalls>` 48 | the transport, its table's lock and the program's calls inline, counted by the slot's holds | the `Arc`, both `Box`es, `transport_over`'s boxing |
| a time base | `Pool::take`'s leaked `TimeBase` 200 (once per process), `Box<dyn ProgramTime>` 24, `Box<TimeBaseHold>` 16 | the time base and the program's calls inline | `Pool` and its `Box::leak`, `over_calls`' box, the hold's box |
| an entropy source | two blocks, 48 | the source inline | both blocks |

A slot is the object's for as long as a hold of it stands: the program's handle and each session
that was handed it hold it, as the `Arc`s do today, and the last to let go gives the slot back.
The pools' counts gain one count for each kind, at the end of the counts the program states
(`struct_size` reads a count past a shorter struct as none, the build's then), which changes the
C ABI's `zext_object_pool_counts_t`: the step records it under `docs/abi/pending`.
## 3. Boundaries

- The payload arena (replacement PA, `payload-arena.md`, lane `capi-pico-arena-pa4e-1219`) is not
  touched: no row of it moves, and no step here takes a block of it.
- OI-7 is folded into OP-1, OP-2 and OP-3; OI-7a (the read's wait room) landed before this note.
- The process pools' file is shared with the payload arena's lane: the kinds 2.2 adds are rows of
  the pools' plan beside its blocks, and no line of the arena's code moves.
- The rest of the open's cell (OI-1a to OI-10e) is `open-close-one-image.md`'s; a step here that
  touches `assemble` or the lend changes only what its row names.

## 4. The targets

| case | now | after OP-1 to OP-3 | after OP-4 to OP-7 | after the stack steps |
|---|---:|---:|---:|---:|
| heap at open, session 1 | 1,656 / 19 | 992 / 16 | 496 / 8 (the program's objects) | 0 / 0 after OP-8 to OP-10 |
| heap at open, session 2 | 680 / 13 | 576 / 10 | 208 / 3 (the program's objects) | 0 / 0 after OP-8 to OP-10 |
| stack peak, both sessions | 26,024 | as before | as before | at most 2,872 / 5,192 |

The heap figures are the rows of 1.2 taken out **R**; the session's image grows by the same bytes
less each block's allocator head, so RAM does not grow. The stack target is the main session's;
the stack steps reach it by the values section 1.3 names (section 5, OP-S1 to OP-S3).

Flash: each step adds a row to the plan's walk and a place's make, and deletes a take, a
refusal and a give; estimated -50 to +100 per step in each image **E**, the deltas measured at each
step (M2) and recorded in its row.

## 5. The steps

Each step lands as soon as its tests are green, its measured deltas written in its row.

- **OP-1** the link admission's rows a row of the image: `LinkBook<S>` over the sequence it is
  handed, the cooperative engine's a `LentSeq` over `ArenaPart::LinkAdmissionRows`.
- **OP-2** the claims' places a row of the image: `ClaimRoom` over `ArenaPart::FaceClaims`.
- **OP-3** the entropy source's cell a row of the image: OI-7b's chain, cherry-picked from
  `oi7b-1218` onto main (its Change-Ids kept; its register filing is this row). A stack of links
  states its platform's source as a type (`LinksEntropy::Source`, `IpLinks::drawing`,
  `AppLinks::drawing`), as it states its clock, and the open takes a value of it. The plan lays
  the cell out as one row (`ArenaPart::EntropyCell`, `entropy_cell_bytes`) and the open makes it
  there (`SessionEntropy::placed_by`, `placed_drawn_beside`), owned by the place: no take, no
  refusal, no give. A source states how its handles hold it (`EntropyHolding`): one of no bytes
  whose drop does nothing lies in no cell, as zenoh-pico's, and the plan lays no row; where reads
  lead, a source drawn through a shared reference takes no lock. An open whose tables take their
  memory on use keeps the heap cell.
- **OP-4** the program links' wake a row of the image: the plan lays the place of the links'
  one wake out (`ArenaPart::LinksWake`, of `SessionLinks::WAKE_LAYOUT`, before the program's
  queues, which stay the last row), and the open lends it (`SessionLinks::lend_wake`) before
  the session's waits are taken, so the waits, the session's wake and every waiter park on it.
  The wake is a `Shared` placed there, holding a count of the image; its wakers are raw wakers
  over it, each a count, one table for the links' and the stack's, whose word is the same with
  its low bit set: a waker the program keeps past the session keeps the image. A stack wake
  whose waker owns its target is held as it is (`SessionWake::into_owning`), so the session's
  wake of it takes no `Counted`. Links have no wake until the open lends one; a wake of the heap
  is its own call (`SessionLinks::lend_heap_wake`), made only by an open whose tables take their
  memory on use, so an image that lays the place out carries no heap path. The waits hold the
  wake by its waker alone, whose word names it. Over both stacks the program's links keep the
  system's own waker beside theirs and write it once until a wait over both ends
  (`LinkWaits::beside_waited`, a mark in the placed wake), and the session's wake is the
  program's: the joined wake (`ProgramSide`) takes no `Counted` and no flag of its own. The
  wake's alignment is the stack's, asserted when the build is made, and the plan lays its bytes.
  Left on the heap: the counted wake of a system stack whose waker counts nothing.
- **OP-5** the session's watches of its time base as nodes in its place: the time base's watch
  table and its growth go.
- **OP-6** the session's last timestamp in the ABI's session place.
- **OP-7** the node clock's epoch source inline.
- **OP-8** a transport the program makes, one value in a slot of its kind's pool (2.2).
- **OP-9** a time base the program makes, one value in a slot of its kind's pool: the process's
  pool of time bases (`Pool`) goes.
- **OP-10** an entropy source the program makes, one value in a slot of its kind's pool.
- **OP-S1** the session's links and its limits made once and moved once: the links by the door's
  maker as the open's argument, then into the supervisor's field in the engine; the limits where
  the door's reading states them, then into the engine's state. Section 1.3 gave the links -5.5 K
  of the door's frame and -2.8 K of the open's (section 5.2).
- **OP-S2** the tasks of the session's paths made in the box they stay in. Section 1.3 gave the
  frame of `engine_of` to the engine's half; the linked code gives it to `PathTasks::of`, inlined
  there (section 5.1), so the step is that body's.
- **OP-S3** the config handed by reference into the open and moved once, into the state's place.
  OP-S1 took the limits (584 B) out of it. Withdrawn: once OP-S4 took the close off the open's
  frame, the door's frames are not on the open's deepest chain (5.3), so a copy taken out of them
  lowers no maximum.
- **OP-S4** a refused open closed by its caller, past the open's frame, as zenoh-pico's `z_open`
  drops the session it made when a step after it fails (section 5.3).

### 5.1 OP-S2 as written

The frame of `engine_of` read in a linked library of the package's form: 9,288 B, of which two
values of one task (`AskedTask`, 3,000 each) and one lane (`DispatchHeld`, 2,808) are 8,808.
`assemble` had a second chain of the same kind: `DispatchLanes::of` 5,752 over
`CopiedLane::try_with_bounds`, 2,792 in that library.

Each task and each lane is now written field by field at its place, the task in the boxed slice the
session keeps, the lane in the block its task keeps. They are made once, in `assemble`, where the
heap may still refuse them.

Deleted: `AskedTask`, `DispatchLanes` with `into_lanes`, `EngineParts.dispatch_lanes`, the three
vectors the tasks were gathered in and their `append`s, `CopiedLane::try_with_bounds`, `over` and
`over_area`.

Measured on one build before (`8b63f26613`) and after, a test program linked whole (fat LTO, one
code unit) with the package's features but `window-joins`, whose crate feature is of another name:

| | before | after |
|---|---:|---:|
| `engine_of`, its frame | 9,400 | 328 |
| `engine_of`, its frame and the deepest of its callees | 11,552 | 2,584 |
| the body that makes the lanes (after: the tasks and the lanes), the same | 6,752 | 2,160 |
| `assemble`, its frame | 5,128 | 5,176 |
| `place_session`, its frame | 10,616 | 10,616 |
| `place_session` to the end of its deepest chain through `assemble` | 27,312 | 20,320 |
| `.text` of the program | 1,495,888 | 1,492,697 |
| heap of an open of three paths, each with its three tasks | 437,797 in 66 blocks | 420,973 in 55 |
| heap of an open of no path | 361,141 in 20 | 361,141 in 20 |

A path with three tasks takes 5,608 B less (two lanes' room in the two tasks that have none). The
chains are read off the code, so they hold the path of a refusal too, and the deepest one through
`assemble` is now the reading of a group's endpoint (`GroupRows::over`, 4,512).

A refusal gives back what was taken before it: the slice drops its tasks first to last, each its
name and its lane. The tasks are made after every refusal of the config that costs nothing.

zenoh-pico's own open, read the same way in its library: 6,560 at its deepest (`z_open` 120,
`_z_session_init` 120, `_z_background_executor_init_deferred` 56, its inner one 24,
`_z_executor_null` 6,200, an executor returned by value), and 2,904 through `_z_open_locators`.

What was left after it, estimated: OP-S1 takes the supervisor's value (about 2,840) out of
`assemble`. Measured: 2,960 with the limits' copy (section 5.2).

### 5.2 OP-S1 as written

Two large values went through the open's frames more than once, read off the block copies of the
linked bodies: the links (2,776 B) and the limits (584 B).

- The door asked the links it had made which stack they are, so they were a value it read and then
  handed on, and a value that was read is copied as it is handed on. It now reads the stack off
  what the links are made from, and the links' maker is called as the open's argument.
- The supervisor was made whole in the open's frame and then written. It is written field by field
  at its place, and a pattern that names every field keeps the writer whole.
- The limits were a field of the config, with a second copy in the maker of the faces' sets. The
  open now takes them by reference and writes them once, into the engine's state; a face's set is
  made under the state's own.

Deleted: `LinkSupervisor::new`, `LinkSupervisor::over`, `CoopConfig::limits`, `resolve_limits`,
`SetSource::limits`.

Measured on one build at main `cf626df666` and after, as in 5.1:

| | before | after |
|---|---:|---:|
| `place_session`, its frame | 9,624 | 6,280 |
| `assemble`, its frame | 5,720 | 2,760 |
| `engine_of`, its frame | 328 | 328 |
| the three together | 15,672 | 9,368 |
| `place_session` to the end of its deepest chain through `assemble` | 19,872 | 13,568 |
| the same through the close of a refused session | 25,144 | 21,800 |
| `.text` of the program | 1,489,056 | 1,489,008 |
| heap of an open, in one build with every feature | 361,141 in 20 blocks | 360,533 in 20 |

By the step's commits, over the main it was written on (`place_session` / `assemble`): 9,592 /
5,192; the links as the argument 6,872 / 5,192; the supervisor by its fields 6,872 / 2,792; the
limits by reference 6,280 / 3,368; the second copy of them gone 6,280 / 2,792.

The last row of the chains is read off the code: a refusal after the engine stands closes the
session, whose last steps reach a group's receive. An open that is accepted does not run it.

**One copy of the links stays**, from the door's frame into the image. Their place cannot be taken
first: the plan that sizes the image reads facts of the links (the bytes of a link's cell, whether
they take cells, whether they keep a program's queues), and which hold depends on the stack the
config chose. Where the tables take their memory on use, the links also lend their wake and their
waits before the image is taken. Making them in the image needs those facts stated apart from the
links, a maker's type beside them, and each refusal after it would have to drop the links in
place; the copy is one `memcpy` and the frame it costs is the door's 2,776 B.

**The addresses stay judged before the image is taken.** zenoh-pico takes its session first
and parses each address after it, as it makes the transport
(`vendor/zenoh-pico/src/net/session.c` @
`ret = _z_new_transport(&zn->_tp, zid, locator, zn->_mode, peer_op, config, &_Z_RC_IN_VAL(zs)->_runtime);`). Moving wz's reading behind `assemble` would not take its chain off the stack:
the open reads each address once more as it writes it into its row, and a refusal that has taken
nothing would become one that gives an image back.

What is left, in order: the groups' rows (4,512 under `assemble`), whose row is written in place
while the group's plan is read as a value that passes through the reader, the iterator and the
row's writer (`read_joins`, `GroupRows::filled`), over three frames of the address's reading
(1,096, 1,032, 632); and the door's own values: the links, the config, the stated limits.

### 5.3 OP-S4 as written

A refusal after the engine stands (a key set held, the table of peers judged, the session's
extension made) closed the engine inside `place_session`, so the close's whole chain ran under the
open's largest frame. zenoh-pico makes its session first and drops it from `z_open` when a later
step fails (`vendor/zenoh-pico/src/api/api.c` @ `z_session_drop(z_session_move(zs));`): the
drop is the caller's, on the caller's frame.

- The caller of the open (`open_of`) holds a slot for the engine (`unplaced`), and the open
  moves the engine there as soon as it stands. The handle takes it from that slot, its extension
  made first from the engine the slot holds.
- A refusal returns its code and leaves the engine in the slot; the caller lets the slot go after
  the open's frame has returned, and the engine closes as it drops. Nothing new is sent: a
  refusal closes the same engine, by the same close, one frame higher.

Deleted: the close of a refused engine in `place_session` (`drive.close()`), the drive handed
back with a refusal (`Err((ExtRefused, HeldDrive))` of `PicoSessionHandle::make_in`), and the
`inspect` / `and_then` chain the engine passed through as a `Result`.

Measured on one build with the package's features, by the sum of the frames on a chain that calls
no body twice:

| | before | after |
|---|---:|---:|
| `place_session` to the end of its deepest chain through `assemble` | 13,568 | 13,568 |
| the same through the close of a refused session | 21,800 | no such chain |
| `.text` of the program | | -1,040 |

The four images, OP-S1 and OP-S4 together against main `d74ccb6889` (`bash scripts/size-verdict.sh`):
nostd +64, pdef +16, api +224, ship +92, RAM +0 in all four. OP-S1 alone was nostd +0, pdef -16,
api +32, ship -16. What grew is `z_open` (+65 to +72 in each image), which now lets the slot go and
so carries the drop of the engine's hold, and `place_session` (+8 to +98), which writes the engine
into the slot and reads it back where it held it in a register. In those images no refusal can
follow the engine (no table of peers, no closed key set), so the close the step moves was never
linked into them, and the drop in `z_open` is linked whether or not it can run.

The test `an_open_refused_past_its_engine_dials_nothing_and_sends_nothing` holds what goes out:
an open refused by the table of peers dials nothing and carries nothing, and the same open with
a slot the session does not take dials and carries.

**What is left of the open's stack.** The deepest chain of `z_open` no longer passes through the
door: it is `open_of` > `open_links` > `read_until_open` > ... > `row_turn` > `group_turn` >
`leave_group_row` > `step_group` > ... > `hand_lent_push_held` > `pin_and_call` > ..., 46
frames, no body twice, 14,816 B with the panic chain at its end (about 13,400 without it). Those
are the bodies of the engine's turns and of the group's rows, and the chain is handed to the lanes
that own them. The one copy of the links (2,784 B in the door's frame) stays, for the reason of
5.2: making them in the image needs a maker's type beside them.

## 6. Completion

- the comparison run reads heap 0 at the open in both sessions, the program's objects included,
  and a stack peak at or under 2,872 / 5,192;
- no block of the heap is taken by an open: the deleted bodies of 2.1 are gone, and the
  cooperative engine links no heap path of them;
- RAM of the four images and of each session does not grow;
- every step's tests green, its deltas in its row.

The stack half closes with OP-S4: the steps OP-S1, OP-S2 and OP-S4 are its whole, OP-S3 is
withdrawn, and the deepest chain left (5.3) belongs to the engine's turns and the group's rows.

## 7. Questions

- **Q1** (main session, answered 2026-12-19): the program's objects are this lane's (2.2).
