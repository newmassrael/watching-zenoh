| ST-8b | the reading a stage of its own, the input moved once (section 4.1) | `read_open`, the scout's lookup and the TLS material inlined into `place_session`; `assemble_timed`'s second move of the input | `place_session` -1,350 |
# The open built in place: every value written where the session keeps it (replacement ST-8)

Status: design, 2026-12-22, lane `stack-paths-1221`. Replacement ST-8
(`deploy/size-steps/register/ST-8.toml`), which takes over the open's chain from ST-7d: the
steps ST-7d1 to ST-7d12 cut frames by tens to hundreds of bytes each (s1 7,352 to 7,176 **M**)
and the peak moved from branch to branch, because each step took one value out of one frame and
left the shape that makes the values: a stage builds a value, returns it, and the next frame
moves it on. This note replaces that shape. Kind: a structural replacement, judged at its
completion (section 6). Figures are **M** for a reading of a measured run or a library's machine
code, **R** read from the source at `st-7d` 9d210a20ef6, **E** estimated.

## 0. The cell

s1, session 1's stack peak in the deterministic run of the multi-threaded form (`tls/`, a time
base), is 7,016 B **M** at 401462115c3 (`place_session` 3,936, `assemble_unpublished` 2,448). The
compared library peaks at 6,624 B in the same run
**M** (`open-stages.md` section 0); its program thread alone at 2,952 B (s1) and 3,720 B (s2)
**M** (`stack-paths.md` section 4). zenoh-pico's open is 4,456 B on its program thread (the
executor's chain) and 2,680 B on its link's chain **M** (`open-stages.md` section 2); its read
task, a second thread, adds its own peak, 2,176 B for a reply read and 3,376 B for a query
answered **M** (`stack-paths.md` section 2), so its sum of the two threads is 6,632 B to
7,832 B **E**. wz does in one thread what pico does in two.

The same run (the package's cost gate, its scene `DETSIM_STACK`) measures each session **M**:

| session | wz | compared | over | zenoh-pico |
|---|---:|---:|---:|---|
| session 1 (its peak the open) | 7,016 | 6,624 | 392 | 8,544 (program 6,120 + executor 2,424) |
| session 2 (its peak a query read and answered) | 11,720 | 9,776 | 1,944 | 8,960 (program 6,120 + executor 2,840) |

zenoh-pico 1.10.2 is measured in the same scene, multi-threaded against multi-threaded, each
session on a stack of its own **M**: wz is under it in session 1 and over it by 2,760 B in
session 2. One asymmetry: zenoh-pico's peer does not dial a lost link again (`no_redial`), so its
session 2 holds no handshake of a link made again, which wz's does. Session 2's chain and its
structure are section 8.

Replacement OP (`open-placement.md`) places the open's heap in the session's image and has
its own stack steps; its OP-S1 (the links and limits made once and moved once into the engine,
branch `open-links-once-1221`) is the first half of ST-8b below. ST-8 takes no step OP holds:
ST-8b starts from OP-S1 landed (its change is on main, 2cd61258a5c), and the heap's rows (OP-1
to OP-10) stay OP's.

## 1. How each side builds its session

**zenoh-pico.** The session is taken of the heap first (`_z_session_rc_init`) and every stage
after writes into it through a pointer: the config is read by key where it lies
(`_z_config_get`), each locator is parsed where its link is made (`_z_open_link`, one
`_z_endpoint_t`), and the handshake's two messages are the deepest values (`_z_unicast_handshake_open`,
880 B). No stage returns a value larger than a result code; its one by-value return is the
executor (`_z_executor_null`, 4,104 B), which is its open's peak **R**:
`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open(`,
`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_init(`,
`vendor/zenoh-pico/src/transport/manager.c` @ `z_result_t _z_new_transport(`.

**The compared library.** Its open runs on its runtime's threads: the program thread blocks on
the runtime while the runtime builds the session in shared heap objects, each made where it is
kept and reached by a counted handle; the program thread's frames are the call and the wait.
Its peaks on the program thread are a put and a declare, not the open **M**.

**wz, at aa9b6caa731** **R**/**M**: the open is the chain `place_session` 3,936 >
`assemble_unpublished` 2,448 > (the deepest stage under it), and a link's session is the chain
`row_turn` 992 > `Session::look` 480 > `begin_handshake` 784 > `place_link_session` 3,280.
Between the stages, values are built and moved:

| value | B | made in | moved through | kept in |
|---|---:|---|---|---|
| `OpenInput` (its `CoopConfig` whole) | 1,072 | `place_session` | `assemble_from`'s closure, `assemble_unpublished`'s argument | the engine's `config` |
| `ArenaPlan` (`laid_out`) | 448 | `from_config` | `assemble_unpublished`'s frame until the lend ends | nowhere: read by the lend |
| `Result<Lent>` with `OpenPlaces`, `LentBeside`, `TransportTables` | 320 + 128 + 120 | `lend_session` | `assemble_unpublished`, destructured | the engine's fields, one by one |
| `Result<KindRows>`, `Result<TableRows>` | 128 + 112 | `abi_rows`, `table_rows` in the plan and again in the lend | the lend's frame | the plan's offsets (read twice) |
| `EngineParts` | 216 | `assemble_unpublished` | `engine_of`'s argument | the engine's fields |
| the unnamed temporaries | about 1,100 | the pieces above on their way | 85 `movups` in `assemble_unpublished` | the engine |
| `SessionInitParams` | 1,088 | `link_params`, again by struct update in `build_wire` | `place_wire`, `build_wire`, `place_actions`, `HalvesMaking` | the link's kernel (`SessionCore::params`) |
| `HalvesMaking` | params + place + clock | `build_held` | the hold's closure | `HalvesMaking::write`, field by field |
| `WireMaking`, `WireBuilt`, `PlacedWire` | 1,176, 1,872, a few words | `place_link_session`, `build_wire` | `place_wire` | the row (`RowRecords::Link`), the face's words |
| `FaceRecords` | 1,672 in three slots | `wire_parts` | `WireBuilt` | the row |

### 1.1 The two frames at 401462115c3, value by value

s1 at 401462115c3 is `place_session` 3,936 (painted; its static frame is 4,064: 4,008 B of locals
and 56 B of saved registers and return address) + `assemble_unpublished` 2,448 (2,392 + 56) + the
plan's walk under it, 632 (d9: `from_config` 280, `entity_rows` 144, `lay_out_judged` 160, `put_table`
and `put` 64 each; the deepest point 6,944, the peak at `put` 72 deeper). The walk's bodies are
small; the two frames above it are the cell. Read from the measured run's library by its debug
information (every variable's frame slot, `DW_OP_fbreg`, inlined scopes included) **M**. Slots
of values whose lives do not meet are shared, so a band lists what lies there in turn; the bytes
no variable names are temporaries (moves, spills), "unnamed" below.

`assemble_unpublished`, 2,392 B of locals:

| band | B | what lies there | deleted by | left **E** |
|---|---:|---|---|---:|
| 0-128 | 128 | pointers and spills of the lend (the claim, the arena's base, places), 52 unnamed | ST-8f, the stage's words | 96 |
| 128-240 | 112 | the dial's lease (`dial_life`, `LinkTimes` and its pair, 112), the kept queues (`KeptQueues` 56), the waits (`JoinedWaits` 72), the stages' `Result`s | ST-8d (`dial_life` made once), ST-8c | 32 |
| 240-480 | 240 | `PathTasks` 80, the lend's pointers, 84 unnamed | ST-8c | 64 |
| 480-720 | 240 | `OpenPlaces` 128 (and the `Result`s of 88 to 128 before it), 112 unnamed | ST-8c | 0 |
| 720-1184 | 464 | `LinksShape` 16, `JoinedWaits` 72, `LinkStatements` 72, the wake 32, 244 unnamed | ST-8a2 (the shape), ST-8b (the statements), ST-8c | 64 |
| 1184-1472 | 288 | `WaitRows` 16, `OpenEndpoints` 48, `Ports` 40, `TransportTables` 120 (or `LinkRecords` 56 and `LentBuffers` 48), the zid twice 32, `EndpointTexts` 32 | ST-8b (the endpoints, the zid), ST-8c | 0 |
| 1472-1600 | 128 | unnamed | ST-8c | 0 |
| 1600-1816 | 216 | `GroupRows` 16, `LinkRegistry` 64, `ListenRows` 16, `JudgedTexts` 16, the ports 40, `LentQueues` 48, 16 unnamed | ST-8c | 0 |
| 1816-2264 | 448 | the plan (`laid_out`, `OpenPlan`) | ST-8a2 | 0 |
| 2264-2392 | 128 | `PicoPlaces` 64, `PlanShape` 64 | ST-8c, ST-8a2 | 0 |
| saved | 56 | registers and return address | | 56 |
| sum | 2,448 | named 1,756, unnamed 636 | | 312 |

`place_session`, 4,008 B of locals:

| band | B | what lies there | deleted by | left **E** |
|---|---:|---|---|---:|
| 0-416 | 416 | spills and pointers of the reading, 226 unnamed | ST-8f | 200 |
| 416-576 | 160 | the policy 76, `reconnect` 32, the groups' `Vec` 24 | ST-8b | 0 |
| 576-992 | 416 | the connect list's iterator 152, two `Vec`s 88, 168 unnamed | ST-8b (the config read where it lies) | 100 |
| 992-1808 | 816 | the open's input (`OpenInput` 816), before it the reading's: the scouting locator's `Result` 448, an endpoint's TLS 184, the dials 136 | kept (4.1) | 816 |
| 1808-2032 | 224 | `OpenConfig` 64, a `Result` 88, the keyed `Option` 64, 72 unnamed | ST-8b | 64 |
| 2032-2296 | 264 | the links' parts (`MaybeUninit` 264), before them the endpoints' iterator 80 and an endpoint's TLS 184 | ST-8c (the parts written at their place) | 0 |
| 2296-2704 | 408 | the drive thread 32, `OpenEndpoints` 48, the listen text 16, 312 unnamed | ST-8b, ST-8f | 96 |
| 2704-3040 | 336 | the dial views (`BoundedVec` 136), `LinkStatements` 72, the locator 16, 112 unnamed | ST-8b | 136 |
| 3040-3376 | 336 | the policy again 76, `OpenKeyIds` 32, `OpenStorage` 32, a `Result` 32, 164 unnamed | ST-8b, ST-8f | 32 |
| 3376-4008 | 632 | the reading's statements (`Stated`, copied at entry and held to the end) | kept (4.1) | 632 |
| saved | 56 | registers and return address | | 56 |
| sum | 4,064 | named 2,926, unnamed 1,082 | | 2,132 |

The open's chain after ST-8f, summed, as section 4.1 reads it again at de13ea3bdb0:
`place_session` about 2,220 (the input and `Stated` kept) + the stage that lends a part, about
450 + the walk under it, 632 today (the walk's bodies kept) = about 3,302 **E**, under s1's
target of 4,400 and under zenoh-pico's 4,456. Then s1 is the larger of the open's chain, a link's session
(ST-8d and ST-8e, about 6,600 to 2,600) and the read paths (section 8 for session 2, and session
1's own); its target, at most 4,400, holds where those reach theirs. The link chain's frames are
asked of the measuring session in the same form as these.

## 2. The structure

One rule, the one pico's open follows: **the place is taken before its value is made, and the
maker writes there**. A stage is handed the places it fills (`*mut T` or `&mut MaybeUninit<T>`
of the session's image or a row) and returns a refusal or nothing; no stage returns, or hands
on, a value the session keeps. Concretely:

1. **The open's reading is a stage of its own.** `place_session` reads the config
   (`read_open`, the scout's lookup, the TLS material) in a frame that returns before the
   engine is assembled, and hands the engine one input, made once and read by the assembly where
   it lies; no frame moves it a second time. The input (`OpenInput` 816) and the reading's
   statements (`Stated`, whose limits the input names) stay in the driver's frame through the
   assembly: the chain reaches its target with them there (section 4.1). The input read twice,
   measured before the take and written after it, was ST-8b1 and is withdrawn: while the plan is
   measured, the chain's deepest point, it holds the same bytes in a frame above the assembly,
   and it cost 1,414 B of the assembly's code (d9 at de13ea3bdb0: s1 +80 B, the MT twin's
   `.text` +1,600 B).
2. **The plan is laid out in the image.** `ArenaPlan` is a field of the fixed part; `from_config`
   lays it out there and the lend reads it there. The rows of each kind and of each table
   (`KindRows`, `TableRows`) are judged once, by the walk, and kept by the plan; the lend reads
   the plan's offsets and judges nothing again (`of_limits!(abi_rows, ..)`, `table_rows`,
   `held_queries` in the lend go).
3. **The lend writes each part where the engine keeps it.** `lend_session` (both forms,
   `region.rs` and `on_use.rs`) writes the runtime, its local set, the rooms, the admission,
   the ports' rows, the waits, the faces' slots, the groups' rows and the watchers into their
   fields at the engine's place as it makes them, as it already writes the endpoints, the keys
   and the face table. `Lent`, `LentBeside`, `OpenPlaces`, `TransportTables` as values handed
   back, and `EngineParts`, go; `engine_of` keeps the claim and the lock alone.
4. **A link's session is written in its row.** The session's parameters are made once, at the
   open, in the engine (`TransportState`'s own parameters, the cookie key drawn per attempt into
   the kernel's field); a link's kernel is written field by field from them
   (`write_fields!`), the endpoint's statements and the offer written over the kernel's own
   `params` field where it lies. `link_params`'s value, the struct updates in `build_wire`,
   `HalvesMaking`, `WireMaking`, `WireBuilt` and `PlacedWire` go; `place_wire` is handed the
   row and writes the records (`RowRecords::Link`) and the halves there.
5. **Stages in turn.** `place_session` calls the open's stages one after another, each returning
   before the next, so the stack holds one stage's locals at a time: read the input into the
   engine; lay out the plan; take the arena; lend and write; make the links. Each stage's frame
   holds its own few words and the pointers it was handed.

### 2.1 Measured, then built in place: one walk, no plan kept

The image stays one block and the plan is walked twice by one body, and nothing of the plan is
kept: the walk is deterministic (the same shape and limits lay out the same rows) and a `const fn`,
so what the open needs of a row is computed again where the row is written, rather than stored
in a plan and read back.

The walk becomes a cursor over the image's rows (`PlanWalk`, `const`): its state is the shape,
the limits, the open's holds, the step it is at, the running offset and the first refusal, a few
words; each `next` answers the next row, its part, its count and entry bytes, its offset, and the
values its maker needs, computed from the shape and the limits at that step. It is drained by
sinks, each a loop over `next`, so every judgement is made by the one body:

1. the sizing sink, before the image is taken: the sum of the rows' spans and the first
   refusal. It alone refuses, so a refused open has taken nothing. Out of line, its frame holds
   the cursor and the sum.
2. the lend, once the block of that sum is taken: the same walk again, which cannot refuse (a
   refusal there is a defect, asserted); each row, as it comes, is handed to its maker, which
   makes its table at the row's offset in the image. Where the lend read a plan's offset it is
   handed the row instead, so no frame of the open holds a plan, and the image holds none.
3. a region laid out when the build is compiled (`ShapeRegion`, `ArenaPlan::planned`), drained
   by a `const` loop into the rows the region keeps in static memory, read by the open as the
   lend reads the walk's rows; and the memory report (`memory-rows`), whose copy of the plan's
   parts (`HeldMemory`'s `TransportRows` and `KindRows`) is kept only if a reader after the
   open needs it (ST-8a3).

Why this form: it is the textbook's measure-then-build (a serializer's sizing pass and writing
pass are one walk over the value), and it keeps nothing it can compute again. The two other forms
each cost memory for the session's life: the image taken in two parts, its head before the arena is
counted (section 4.3 takes it all the same, where a memory keeps its line); a plan kept in the image
costs its bytes (`OpenPlan`, 448 B **M**) in every session of a build that lays its plans out at
the open. The cost of this form is the second walk, run once at the open, cold.

The walk is not generic over a sink trait: a `const fn` cannot call a trait's method on a type
parameter on stable Rust. A sink is a loop over the cursor, and the cursor is the one body.

## 3. Targets

| chain | now **M** | after **E** | pico **M** | compared **M** |
|---|---:|---:|---:|---:|
| the open (program thread) | 7,176 | 2,400 | 4,456 | 2,952 (program thread) |
| the open of s1, single-threaded package form (section 4.3) | 6,240 | under 3,224 | | 3,224 (its whole session) |
| a link's session (`row_turn` down) | about 6,600 | 2,600 | 2,680 | |
| s1 (the run's peak, one thread) | 7,016 | at most 4,400 | 8,544 (program and executor) | 6,624 |
| s2, a query read and answered (section 8) | 11,720 | at most 6,800 | 8,960 (program and executor) | 9,776 |

s1 after is the larger of the open, a link's session and the read paths, the last owned by ST-1
to ST-3 (`stack-paths.md`; a query answered 7,616 B **M** today, target 3,376 B). The target
of this replacement is its two chains under pico's (2,400 under 4,456, 2,600 under 2,680) and s1
at most 4,400 B, under pico's sum of two threads and under the compared library's 6,624 B in the
same run, and s2 under the compared library's 9,776 B in the same run (section 8).

## 4. The steps

| step | change | deletes | estimate |
|---|---|---|---|
| ST-8a1 | the walk as a cursor over the image's rows (`PlanWalk`), its state a few words; `lay_out_open` the sink that keeps a plan (regions, tests, the report) and a sizing sink of its own; the open sized by the sizing sink, before the image is taken | the walk's writes into a plan's layers as its only form | the open's sizing branch -448; the plan still read by the lend until ST-8a2 |
| ST-8a2 | the lend a sink of the walk: each row handed to its maker as it comes, after the block is taken; a region's rows read the same way | `assemble_unpublished`'s `laid_out`, `from_config`'s place, the lend's reads of a plan (`plan.transport()`, `plan.places()`, `plan.session()`), the lend's second judgement of `abi_rows`, `table_rows`, `held_queries` | every branch under the assembly -448 to -700 |
| ST-8a3 | the memory report's copy of the plan's parts kept only where a reader after the open needs it: built as cfg-L2 (`one-session-config.md`), which keeps no copy | `HeldMemory`'s `TransportRows` and `KindRows` where no reader needs them | RAM of a reporting session -200 |
| ST-8b | the ABI's input read into the engine's fields | `OpenInput` by value, `OpenSource::open_with`'s pass, `place_session`'s input slot and its `Result<OpenReading>` | the open -1,800 |
| ST-8c | the lend writes every part at the engine's place | `Lent`, `LentBeside`, `OpenPlaces`, `TransportTables` as returned values, `EngineParts`, `engine_of`'s parts | the open -1,400 |
| ST-8d | the session's parameters made once at the open; a link's kernel written from them in place | `link_params`'s per-link value, `build_wire`'s struct updates, `HalvesMaking`, `init_core`'s copy of the 1,072 B `SessionInitParams` from the stack to the link's heap place | a link -1,100; the receive thread's handshake, 9,448 B over 3 pages, from 3 pages to 2 (its deepest point is that copy, under `begin_handshake` 768 > `place_link_session` 1,824 > `place_actions` 1,216) |
| ST-8e | `place_wire` writes the records and the halves in the row | `WireMaking`, `WireBuilt`, `PlacedWire`, `FaceRecords` moved | a link -2,000 |
| ST-8j | the session's head taken before its config is read (section 4.3) | the config, the limits and the policy held in the open's frame and moved into the session after | the open's own body 3,136 to 1,900 |
| ST-8f | `place_session` as the driver of stages in turn | what is left of its frame beyond its stage's words | the open to 2,400 |

The open's steps in order: ST-8c, ST-8a1, ST-8a2, ST-8j, ST-8f (2026-12-24), owned by the lane
`one-owner`. ST-8a1 keeps its order with the allocation's lane, whose `ArenaPlan::put` it walks.

Each step lands as it is ready and is measured by d9 at its tip; its tests are those of
`open-stages.md` section 5 (each ABI's `open`, `region` and `on_use` refusals giving back
what was taken, `arena`'s plan against the build's, a link's handshake tests).

### 4.1 ST-8b, and the proof that the chain reaches its target

Read at de13ea3bdb0, the run of the withdrawn ST-8b1 (d9's slot table: each frame's DWARF locals,
and the instructions that address the rest by `rsp`, with their source lines **M**). ST-8b1's
withdrawal gives `place_session` back its 80 B. A slot reached by no instruction through `rsp`
is reached through a register (an out-pointer a callee writes, or the source of a `memcpy`).

`place_session`, 4,144 B with its pushes (2,114 named, 2,030 unnamed):

| slots | B | what lies there | deleted by | the body deleted |
|---|---:|---|---|---|
| the reading's statements | 680 | `Stated` 632, its slot shared with `admit_held` (`process_pool.rs:1285`) and `assemble_at`'s arguments | kept | |
| the input | 816 | `OpenInput`, read by the assembly by pointer; the reading's temporaries share its slot (the lookup's `Result` 448, an endpoint's TLS 184, the dials 136) | kept | |
| the input's second move | 208 | `session_time.rs:268` `let mut input = input`, to set the clock's word | ST-8b2 | the move: the word written where the input lies |
| the reading's own | about 1,150 | `refused_open`'s iterators 200 + 168 (`app_transport.rs:641-642`), `OpenSnapshots` 224 (`session.rs:5521-5580`), the TLS material 152 twice, the policy's copies, the key ids, the groups' `Vec`s, the register-only part | ST-8b2 | `read_open`, `look_ask` and `resolve_session_tls` inlined into `place_session`: a stage out of line |
| the links' parts | 264 | `LinkParts` | ST-8c | the parts made where the engine keeps them |
| the stage's words | about 300 | `DialFrom` 120, the policy as an argument 76, the key ids, the storage and the drive thread 32 each, the assembly's `Result` 88 | ST-8f | what of them a stage hands on by value |
| left | about 2,220 | the input 816, `Stated` 680, the views the rows are written from 264 (`dial_views`, the listen text, the groups), about 460 | | |

`assemble_unpublished`, 2,448 B (1,619 named, 829 unnamed):

| slots | B | what lies there | deleted by |
|---|---:|---|---|
| the plan | 512 | `laid_out` 448, `PlanShape` 64 | ST-8a2 |
| the lend's values | about 1,150 | `Result<Lent>` 320, `KindRows` 128, `TableRows` 112, `TransportTables` 120, `PicoPlaces` 64, `EngineParts { .. paths }` 168 (`engine.rs:15970-15989`), the queues 112 (`region.rs:116`, `:410`), the waits 72, and of the 453 reached through registers the lend's out-pointers | ST-8c |
| the measure's link statements and path tasks | 160 | `LinkSettings::admit_under` (`link_settings.rs:693`), `PathTasks` | ST-8c |
| the dial's lease | 112 | `dial_life` | ST-8d |
| left | about 450 | the stage's words | |

The open's chain after: 2,220 + 450 + the walk 632 = 3,302 B **E**, under s1's target of 4,400.
s1 is the larger of this chain, a link's session (ST-8d, ST-8e) and the read paths (ST-1 to
ST-3, and S2 for session 2), so the target holds when those reach theirs too.

The TLS material is the second branch under `place_session` (d9 at de13ea3bdb0): `look_ask` and
`resolve_session_tls` are inlined into it, the first writing its answer into the input's slot
and adding a few words, the second calling two bodies out of line, `GenericShunt::next` 320 and
the endpoints' filter closure 1,808, so the branch is 4,016 + 320 + 1,808 = 6,144 B of static
frames **M**. The closure's frame holds one endpoint's link words three times: the out-pointer of
`read_link_config` 480 (`tls_config.rs:109`), `LocatorTls` 416 as the filter reads it, and the
`(role, row, LocatorTls)` 432 the map moves on (`own_endpoints`), beside the locator's text
being written, 272 (`LocatorText`, `tls_config.rs:585`), and the material's `Result` 128.
ST-8b2 moves this branch out of `place_session` into the reading's stage and does not shrink it;
ST-8b4 does:

| slots | B | deleted by | the body deleted |
|---|---:|---|---|
| the link words' second and third copies | 848 | ST-8b4 | `own_endpoints`' filter and map that carry `LocatorTls` by value: each endpoint's words read once, where its material is resolved |
| `GenericShunt::next` | 320 | ST-8b4 | the `collect` of `Result`s: a loop that pushes each endpoint's material and returns the first refusal |
| left | about 980 | | the words once 480, the text 272, the `Result` 128, a few words |

The branch after: `place_session` about 2,220 + the reading's stage about 600 + about 980 =
about 3,800 B **E**, under 4,400.

Measured at ST-8b4 (d622fcb3bd8, d9's slot table **M**): the 1,808 and 320 frames are gone and
the branch is `place_session` 3,424 + `read_open` 1,728 + 112 + 8 = 5,272 B. `read_open` grew
by 560: the place each endpoint is read into (`MaybeUninit<LocatorTls>` 488) and the
material's `Result` 128 moved from the closure into it, as `each_own_endpoint` is inlined
there; the iterator 88 and the `Vec` 24 left. The place leaves the reading's stage with
ST-8b5, the loop out of line under it, or with ST-8f where the stage's words go.

s1's peak is then a third branch, the engine's turn opening a link, which never passes
`place_session`: `row_turn` 992 > `look` 480 > `begin_handshake` 784 > `place_link_session`
3,792 > `LinkSettings::with_endpoint_config` 608 > `read_link_config_in` 160 > 8 = 6,824 B **M**.

| slots | B | deleted by | the body deleted |
|---|---:|---|---|
| `place_link_session`'s `dispatch` (`FaceRecords`) | 1,672 | ST-8e | the records made as a value of the frame: written at the session's slot they are kept in |
| `place_link_session`'s `params` (`SessionInitParams`, `LinkMaking`'s one copy) | 1,088 | ST-8d | the parameters made in the frame and copied to the link's place: read where they lie |
| `with_endpoint_config`'s reading of every key (`LinkConfigRead`, `link_settings.rs:603`) | 496 | ST-8d1 | the place of a reading of every key of the build: the words of the statement's own keys alone, 8 rows |
| `read_link_config_in`'s frame | 160 | ST-8d1 | the reading of every key's rows and its refusals, which the statement does not read |
| `stated` (`LinkSettings`) 176, `stage` 136, `fields` 128 | 440 | ST-8d, ST-8e | the statement and the pump's fields as values of the frame |
| left | about 1,500 | | `row_turn`, `look`, `begin_handshake`, the rest of `place_link_session` |

ST-8d1 alone takes about 500 off this branch, to about 6,330, under the assemble branch's 6,504:
s1 is then that branch's, 6,504, under the compared library's 6,624. ST-8d and ST-8e take the
branch to about 4,000 **E**.

Measured at ST-8d1 (2a69f6a1a65) **M**: `with_endpoint_config` 608 to 400 and the reading's rows
out of line (`rows_of` 264 under it), s1 6,712: the branch is 6,712, still the peak, as the
records' 1,672 stay in `place_link_session`. Its code and what pays it back:

| code (MT .text) | B | paid back by | the body deleted |
|---|---:|---|---|
| `rows_of` over every key of the table, against `read_link_config_in`'s loop | +914, -516 | ST-8d1 (after the measure) | the loop over keys with no row: `rows_of` reads the four that have one |
| `with_endpoint_config`'s walk in place of the reading's call | +412 | ST-8e1, ST-8d | the records' three moves of 1,672 B and the parameters' copy in the same frame |
| `read_open` +180, `walk_pairs` +139, the readers of a text +245 | +564 | ST-8e1, ST-8d | as above |

Measured at ST-8e1 (15a25effb5c) **M**: `place_link_session` 3,792 to 2,672, `SessionState::look`
3,056 to 3,408 (the records' place inlined into it), s1 6,536 (the assemble branch's; the link
branch 5,584), 88 under the compared library's 6,624. MT .text +1,340 against ST-8b4, all of it
the reading of ST-8d1: `rows_of` 895 and `read_link_config_in` 994 to 478 (+379 together),
`with_endpoint_config` 2,046 to 2,458 (+412), `read_open` +180, `walk_pairs` +139, the readers of
a text and `tls_config::source` +234. ST-8e1 moved no code (-16): the rows above that named it
are paid by the two steps below.

#### ST-8d's completion proof

The parameters (`SessionInitParams`, 1,088 B on the MT twin) go down as a value five times on the
link branch, and once more on a group's join (`place_group_link`, the s2 dial's 1,072 B at
`group.rs:1822`). ST-8d lends the kernel's place (`RowSession::kernel`, its `params` field) to
the making, zeroed there first, so the parameters are made where they lie and the statements are
written over them in place.

| stage | today | after ST-8d | B deleted (frame) |
|---|---|---|---|
| `link_params` (`engine.rs`) | a value in `place_link_session`'s frame | written at the kernel's `params` | 1,088 |
| `place_wire` | moved by value (inlined) | the place's token | 0 (a move) |
| `build_wire`'s statements | `let mut params = params`, fields written over it | written over the place | 0 (a move) |
| `place_actions` / `write_actions` | by value; `place_actions` is out of line where `group` is built | the place's token | 1,088 in its frame where out of line |
| `HalvesMaking` / `init_core` | moved again, `write_bytes` of the kernel, then `params: params` | the kernel zeroed before the parameters are made; `init_core` writes the rest | the copy's memcpy |
| a group's join (`place_group_link`, `group.rs:1822`) | a value in the dial's frame | written at its kernel's place | 1,072 on s2 |

What ST-8d deletes: `link_params`'s value and its `Result`; `SessionInitParams` as a field of
`HalvesMaking` and an argument of `place_wire`, `build_wire`, `place_actions`, `write_actions` and
`init_core`; `init_core`'s `write_bytes` of the parameters it then overwrites; the group dial's
value. Its code: each move is a `memcpy` call and the stores of a value that the place now takes
once, about -150 to -300 B **E**; the frames: the link branch -1,088, s2's open chain -1,072.

The reading's code is not ST-8d's to pay: +379 (`rows_of` beside `read_link_config_in`) and +412
(`with_endpoint_config`) are the glue of two readings that each make an array of words and its
rows, one of every key (`LinkConfigRead`) and one of the endpoint's (`PickedWords`). ST-8d2 makes
`read_link_config_in` the one maker of both (`LinkConfigRead` holding a `PickedWords` of the
build's keys, `with_endpoint_config` reading through the same out-of-line body with its set), so
the glue is one body: about -500 B **E**, read by objdump of the two before the step. If ST-8d
and ST-8d2 leave .text above ST-8b4's, what is left is split again by nm and paired before the
next step.

Measured at ST-8d (983a1ab1784) **M**: nostd +32, pdef +176, api +224, ship +96, RAM 0. The
machine code of the api image names two causes:

| cause | B (api) | ST-8d2 |
|---|---:|---|
| `link_params` inlined into `place_group_link` as well as `place_link_session`, with a `memset` of the kernel in each | +330 | one body both makings call |
| `init_core`'s stores of zero, dropped by the compiler where the zeroing lay in the same body as a whole write of the kernel | +76 | kept: zeroing the kernel in `init_core` on both sides of its parameters was tried at 4ddaa129e24 and measured 90 B more in `init_core` (nostd), as every store of zero stayed beside the `memset` |

None of the four images is built with `link-settings`, so the readings' glue is in none of them:
its bytes are the MT twin's.

Its stacks, d9's measure of the same tip **M**: s2 10,664 to 10,360 (-304), all of it in
`SessionState::look` (3,408 to 3,104), where the estimate was -1,072; s1 6,632, unmoved. The
estimate took the size of a deleted value for what its frame loses. A frame's slots are shared by
values whose lives do not meet, so a deleted value takes off only what it held above the next
largest values of its slot: here 304 of 1,072, the rest still held by what the other branches of
`look` keep there **E**. And s1's peak is the assembly's chain, which ST-8d does not touch. So an
estimate of a frame is counted by the bands of its slot table, with what stays in each band, as
section 1.1 does, and never by the size of the value.

#### ST-8d2: the open's input made by a stage of its own

s1 is the chain `place_session` 3,536 > `assemble_unpublished` 2,480 > `from_config` 320 >
`lay_out_judged` 192, 8 B over the compared library's 6,624. What stood in `place_session` under
the assembly, read in the source at 3570ef3312a:

| value | needed by the assembly | after ST-8d2 |
|---|---|---|
| the reading (`OpenReading`), in its `Result` and again in the locals it was taken apart into | its texts, policy and material, once | read where its answer holds it |
| the policy, copied into the snapshots and out of them | one | borrowed where the reading resolved it (`OpenSnapshots`) |
| the lookup's `Result`, the group's profile and joins on their way, the queue's and the links' numbers, the reconnect pace, the counts, the judgement | none: they are in the input once it is made | values of `state_input`'s frame, which has returned |
| the entities' sets and the admin space's end of the transport | none | made where the handle takes them |
| the input (`OpenInput`) | yes | at one place of the frame, written by `state_input` and read there by the assembly; the config is copied once, from there to the engine's place |

The slots of `place_session` at 983a1ab1784 (d9's slot table **M**; 3,528 B, 3,536 with the return
address) and what ST-8d2 leaves of each **E**:

| slots | B | what lies there | after |
|---|---:|---|---:|
| rsp+2760 | 632 | `Stated` | 632 |
| rsp+640 | 816 | `OpenInput`, sharing its slot with the reading's `Result` (624) | 816 |
| the reading's own | 0 | shared above today; it lies beside the input after, as what the input names is read there | 624 |
| rsp+2408 | 264 | `LinkParts` | 264 |
| rsp+1464, rsp+2688 | 152 + 152 | `SessionTls` twice (the first goes with ST-8's step of one TLS material) | 0, in the reading |
| rsp+104/108, 432, 528/544, 2032/2064, 2096, 2256/2304 | up to 456 | the policy, 76 B a copy | 0, in the reading |
| left | about 1,050 | the listen and group texts, `dial_views`, the lookup's temporaries, the stage's words | about 500 |
| sum | 3,528 | | about 2,840 |

The policy, copy by copy:

| copy | deleted by |
|---|---|
| the reading's, moved out of its `Result` | the reading read where its answer holds it |
| the one with `concurrent-reads` turned off | selected in the reading's |
| `OpenSnapshots`', and the one read out of it | `OpenSnapshots` holds a reference, the region build's a constant's |
| the engine's argument | the assembly takes a reference and copies it once, into the engine |
| the handle's argument (`ExtParts`) | a reference |

The chain is then about 5,940 **E** against 6,624, and about 5,430 **E** once ST-8a2 deletes the
plan's 504 B from `assemble_unpublished`; a declare's phase, 5,608 **M**, is the peak from there.
The reading beside the input is the price of the input made apart: a reading that kept only what
the assembly reads (texts, policy, material: about 380 B) would take 240 B more, and is not part
of this step.

What it deletes: `place_session`'s destructuring of the reading; `OpenSnapshots`' policy by value;
`assemble_unpublished`'s input by value and its rebinding of the config. It adds `state_input`,
`InputAsk`, `OpenBeside` and `OpenInput::written_at`.

The input read twice deletes the input and `Stated` from `place_session` (to about 820) but
measures in a read's frame above the assembly that holds them again with the measure's own values
(`Measured` 336): 820 + 450 + about 1,900 + 632 = 3,802 B with the walk under the measure, 3,170 B
with it after, 132 B under the chain above for 1,414 B of code and a config read three times.

| step | change | deletes | estimate |
|---|---|---|---|
| ST-8b2 | the pico ABI's reading a stage out of line, returning what the assembly and the driver's effects read; the clock's word written where the input lies | `read_open`, `look_ask` and `resolve_session_tls` inlined into `place_session`; `assemble_timed`'s `let mut input = input` | `place_session` -1,350 |
| ST-8b3 | the other ABIs' opens (`wz-capi-c`, `wz-zenoh`) the same | their readings inlined into their opens | their opens' frames |
| ST-8b4 | each `tls/` endpoint's material resolved in a loop, its words read once where they are used | `own_endpoints`' filter and map of `LocatorTls` by value, the `collect` through `GenericShunt` | the TLS branch -1,150 |
| ST-8b5 | the loop of ST-8b4 out of line under the reading's stage | `read_open`'s place of a `LocatorTls` | `read_open` -560 |
| ST-8d1 | a link's statement reads the words of its own keys alone (`PickedWords`) | `with_endpoint_config`'s place of a reading of every key, and its call of `read_link_config_in` | the link branch -500 |

Tests: each refusal of the reading answered before anything is acted on, as before (the reading
tests of `session.rs`); an open's engine fields the same whether the clock's word is set before
or by the assembly; each ABI's open tests unchanged.

### 4.2 What the steps so far cost the images, and what pays it

ST-8b2 to ST-8e1, by function, main at c2975fdaa81 against those steps merged onto it
(3b3f20717f2) **M**. The sections' growth is the register's (nostd 803, pdef 839, api 727); the
ship column is read off the DLL's link map and its sum was not checked against its sections. No
image was kept of a step alone, so a row is given to its step by its functions' history.

| where | nostd | pdef | api | ship |
|---|---:|---:|---:|---:|
| ST-8b2, ST-8b4: `read_open` out of line, less what left `place_session` | +643 | +367 | +408 | +415 |
| ST-8d1: `read_link_config`, `read_link_config_in`, `walk_pairs`, `rows_of` | +220 | +220 | +220 | +197 (`rows_of` not read) |
| an endpoint's text written in its row (`EndpointTexts::write`, `write_made`, `write_text`) | -27 | +181 | +79 | +85 |
| `endpoint::checked`, its callers and its body as they were | +124 | +10 | +10 | +10 |

ST-8d adds `place_group_link` +311 (pdef), +330 (api), +348 (ship) and `init_core` +45 to +80.
ST-8d2 takes nostd's text to 0 and leaves `.rodata` +144, by the machine code of 82ac9e00375 (the
code of 299f3947c2c) `KIND_PLACES`, nine `Option<usize>` of 16 B: `place_session` knew the kind of
its session as constants and folded the look-up, and reads the kind off the input now. pdef's
`.rodata` +80 is `OpenBeside::NONE`, a template of 80 B `place_session` copies in five loads; api
+80 and ship +72 are read as the same, their code not looked at.

A stage out of line buys stack with a call, and the image pays wherever the stack was not won. The
frames of `place_session` and `assemble_unpublished` together, read off the code of ST-8d2's pair:

| image | before | after | stack | flash of ST-8d2 |
|---|---:|---:|---:|---:|
| nostd | 1,376 | 1,392 | +16 | +144 |
| pdef | 2,080 | 1,920 | -160 | -96 |
| api | 2,032 | 1,984 | -48 | -16 |

The stage is not what nostd lost by: it took 32 B off `place_session`, and `assemble_unpublished` grew
by 48, the three lists of `OpenEndpoints` copied out of the input it reads in place since. ST-8d4
reads them where they lie, so one form serves every image. At 17e7b8f5748, with ST-8e2 under it, the
two frames are 1,328 B in nostd, 1,888 in pdef and 1,952 in api against 1,376, 2,080 and 2,064 on
main at 4b5e47a8740 **M**. What `read_open` out of line (ST-8b2) bought nostd
is not known: no code of nostd before it was kept.

The hand-over itself is small. In nostd `read_open` writes its answer where `place_session` keeps
it, 196 B of code, and only the dials are written twice, a call of 20 B; judging the answer is 51 B,
calling the input's stage 82 B, its reads of the reading 65 B, the two stages' prologues 64 B. A
stage that writes in place and returns success alone takes back the 20 B and part of the 51 B.

The steps left, in order. None of the four images has `runtime-plan` (`cargo tree` of each form),
so no byte of ST-8a1 and ST-8a2 is in them: those delete an old body and take 504 B off the
stack of a build that lays its plan out at the open.

| step | deletes | pays |
|---|---|---|
| ST-8d3 | the run-time bit count of a kept set | 78 B of nostd, pdef and api, 76 of ship **M** |
| ST-8e2 | `KIND_PLACES`' look-up where nothing listens, its rows of 16 B elsewhere; `OpenBeside::NONE`'s template | `.rodata` 144 (nostd), 80 (pdef) and the code that read them **E** |
| ST-8d4 | the assembly's copy of `OpenEndpoints` | 64 B of nostd's assembly frame, 448 to 384 **M** |
| ST-8e3 | `link_params`' value of the parameters on the frame, and its copy in a group's join | 144 B of nostd **M** |
| ST-8e4 | `place_record_with_router` and the two values it took, `WireBuilt`, the pump's config handed to `LinkSession::init_in`, the second value of `LinkSettings` | 290 B of nostd and, with ST-8e3, 560 of pdef **M**; `place_link_session`'s frame 480 to 176 B in nostd and 720 to 592 in pdef, with ST-8e3 **M** |
| ST-8b6 | `OpenReading` handed from one stage to the next: one stage reads and writes the input | 300 B of nostd at most |
| ST-8b7 | `OpenEndpoints::judge`, `JudgedTexts` and `admit`'s weighing of it: a text is judged once | 180 B of nostd at most |
| ST-8c | `Lent`, `LentBeside`, `OpenPlaces`, `TransportTables`, `EngineParts`, `LinkParts` | next to nothing of nostd: what the count of moves took for these, 154 B, are values computed there, none copied; 1,244 of pdef and 855 of api were counted the same way and not read again |
| ST-8e, the rest | `WireMaking`, `PlacedWire` | nothing of nostd beside ST-8e3 and ST-8e4, which take the 316 B counted here; 468 of pdef and 464 of api at most, the same two in them |
| ST-8b3 | the readings inlined in the other ABIs' opens | none of the four |
| ST-8a1, ST-8a2 | `laid_out`, `from_config`'s place, the lend's second judgement of rows | none of the four |
| ST-8a3 | `HeldMemory`'s copy of the plan's rows | RAM of a reporting session |
| ST-8b5, ST-8f | `read_open`'s place of a `LocatorTls`; what is left in `place_session` | s1, already won |

The ceilings of ST-8c and ST-8e are the bytes of code that store a value in the frame and load it back,
read off the machine code of 82ac9e00375 over straight runs of instructions, registers saved across a
call among them. nostd owed 901 B before ST-8e2, 693 after it, 709 with ST-8d4 and the two
refusals of an endpoint under it, 565 after ST-8e3 and 275 after ST-8e4 **M**, each step off the
image against main under it. Left are 480 B at most in ST-8b6 and ST-8b7, 240 at half, which leaves
35 unpaid. ST-8c and the rest of ST-8e hold nothing for nostd. So nostd is read again once
ST-8b6 and ST-8b7 are measured, each ceiling left taken at half.

ST-8b6 lands only where it is measured, in each of the four images, that the stage's own deepest chain
stays under the assembly's, and that a session's peak does not grow.

ST-8b7 is counted over RL-10's `ReadEndpoints`, which reads each endpoint once and leaves the judgement
of its length twice: `judge` 48 B, its walk's closure 34 and `admit` 161, less the count of the rows,
which stays. The length of every endpoint is judged by `endpoint::checked`, a text of no scheme refused
by its form as pico's reading refuses it, so the assembly's judgement finds nothing the open's reading
left. `endpoint_refusal_order_tests` holds each refusal's code and their order.

### 4.3 The head first, and the open's chain in the single-threaded form

The single-threaded package form lays its plan out at the open, so its open is the chain these
steps are for. s1's open is 6,240 B at cbb475cae40 and 6,072 at 10b58cbeeeb **M**; the reference's
whole session peaks at 3,224 in that run, and that is the target. **The open's chain does not win
s1's cell alone**: its telling and its receive stand at 3,816 to 3,960 beside it, other steps'.

With ST-8c s1's open is 5,472 and s2's 5,824 **M** (78e6abb20fb). The assembly's body is 1,664, 104
more than its count below, and its chain is no longer the deepest: the config's reading is, the
open's own body 3,168, `read_open` 912 and `resolve_session_tls` 1,312, which a session that
states nothing of TLS passes through too. A stage shortened in the table lessens the peak only down
to the reading's chain, so ST-8j takes that one first.

**ST-8j1.** The TLS material is read only where a session states any: a key of the twelve, or an
endpoint of a link that reads one. Any other session is answered the material no key gives, and its
deepest chain is the assembly's, 5,408 by the count of the same build's frames: the open's own body
3,104 under the paint, the assembly 1,664, `Session::from_config` and what it calls 640.

| frame | 10b58cbeeeb **M** | ST-8c **E** | ST-8a1, ST-8a2 **E** | ST-8j **E** | ST-8f **E** |
|---|---:|---:|---:|---:|---:|
| the open's own body | 3,136 | 3,136 | 3,136 | 1,900 | 1,040 |
| the assembly | 2,336 | 1,560 | 1,240 | 1,240 | - |
| the deepest stage | - | - | - | - | 1,450 |
| what it calls | 600 | 600 | 600 | 600 | 576 |
| **sum** | **6,072** | **5,296** | **4,976** | **3,740** | **3,066** |

A stage lessens a chain only where it has returned before the next is called, and it can return only
where what it found has a place that is not a frame. A stage of its own under the open's reading,
its values still in frames, was built and measured and is not taken: both stood, and the chain was
6,312, 240 more **M**. That place is the session's head.

**The lend's values, each by what makes it** (the assembly's 2,336 B, offsets off its machine code
**M**; ST-8c takes the rows marked so):

| B **M** | value | after |
|---:|---|---|
| 416 | the room of the calls' answers and arguments | stays; one stage's under ST-8f |
| 440 | the transport's tables: the links' records, the chains, the endpoints' rows, the groups' buffers | ST-8c: each made at the write that keeps it, `TransportRows::laid` deleted |
| 272 | the links' waits | ST-8c: made in the rooms, where the reader's wait lies |
| 64 | the ABI's places | ST-8c: written in the state's holds as they are laid |
| 72 | the look's place | ST-8c: made at the write of the engine's field |
| 56 | the wire's zid and the admission's row | the admission ST-8c: written in its place over its rows |
| 56 | the ports | handed to the links as they are made |
| 48 | the rows of a program's queues | ST-8c: made at the write that keeps them |
| 64 | the arena as it is laid | stays |
| about 320 **E** | the plan | ST-8a1, ST-8a2 |

**ST-8j.** The open takes the head of its session before it reads anything, as zenoh-pico's does
(`vendor/zenoh-pico/src/api/api.c` @ `z_result_t ret = _z_session_rc_init(zs, &zid);`), and what is
read is written there: the limits and the policy stated (632), the engine's config (584), the rest of
the open's input (232), all **M**. The build knows the head's size: the count, the state, the
engine's place and the application's rows.

This form was refused before for the sake of one reservation: the image is one block, sized once the
arena is counted. **That reason does not hold for a fixed block**, whose size is the build's and not
the count's: the head is the front of the block it has already, and the arena what follows. Each
memory has its own line, and one that cannot keep it stays as it is:

| memory | how the head comes first | what must hold |
|---|---|---|
| a fixed block, a static region | it is whole already: the head is its front | one block as today, RAM 0 |
| the allocator | two blocks, the head and the arena | the sum of the heap and a session's private pages no larger; both given back at the close |
| the host's pages | one span, its surplus given back once the arena is counted | one mapping, a session's private pages no more |

Memory is taken inside the open call alone, and a config refused is refused to the caller as today:
the same error, with nothing left taken. One hold with a mark of how far the open got lets go of what
stands; where the tables take their memory on use that hold exists (`OpenHold`).

**ST-8j2** is the line of the host's pages. The open takes the session's block before it reads the
config and reads the limits and the engine's config (1,168 B) where the engine keeps them; the
assembly finds them there and moves neither. The block's size is a guess: the open names the kind of
session its locators seem to open and asks for that kind's region, under the limits the region was
laid out by. The guess decides nothing. The assembly asks for its block from the config as before,
and lies in the one taken where both asks are the same: the layout, where the arena starts, the rows
committed late. Where they are not, the assembly takes nothing, the block goes back, and the open
reads the config again in a frame apart and takes the block it asks, as before this step. So no open
holds two blocks at once, and a session whose limits size its block (the keys' arena, a fragment's
bytes, not the count a table admits), or whose locators do not tell its block (several places to
dial), reads its config twice.

| memory | the open reads its config |
|---|---|
| the host's pages, tables in the block | into the block, where it is that memory that answers |
| a memory a program provides, a session's own region | in the open's frame: it is asked once, for the size the config came to |
| the allocator, a static region, tables that take memory on use | in the open's frame, in one body: no code of the block |
| a plan | in the open's frame: it takes nothing |

A refusal answers as before, in the same order, and leaves no block out. Before the block: a mode no
session opens in. With it, unused: the reading, the drive, the links' parts, the engine's judging of
the config. With the session in it: a table the memory has no room for, the bind, the dial. The
config is dropped before the block it lies in: the holder of the block counts itself among the
image's, and lets go last.

By the frames of the pdef image **M**: the open's own body 1,128 to 896 in two frames (264 and 632),
the assembly 496 to 504, the reading 376 to 424. In the single-threaded package form the
body's 3,168 **M** (78e6abb20fb) less the 1,168, with the thin frame, is about 2,260 **E**. What the
reading still holds in the open's frame, 616, and the links' parts are a later step's.

**ST-8j3** pays for it. ST-8j2 grew the images nostd 2,106, api 1,200 and pdef 1,416 **M**, by a guess
that read the locators beside the reading and a block with an owner beside its count. The open now
reads its role and its locators once and lends them to both; the reading writes the endpoints into
its caller's place, and the block taken ahead is one count of the session's image from its taking, so
the assembly clones a count where it made one. It takes nostd 1,920, api 656 and pdef 608 **M** back,
and **186, 544 and 808 are still owed**: OE-2b2 pays the api's and 688 of the pdef's **E**
(`open-engine-driven.md`, 8.2), and the later steps of ST-8j the rest before ST-8 is judged. The
places `read_open` and the open's bodies hold go down with it, by frames **M**:

| frame | nostd | api | pdef |
|---|---:|---:|---:|
| `place_session` | 224 to 160 | 272 to 240 | 272 to 240 |
| `place_in` | 544 to 512 | 720 to 688 | 640 to 608 |
| `read_open` | 352 to 128 | 480 to 208 | 432 to 128 |
| `state_input` | 128 to 144 | 304 to 320 | 304 to 320 |

This is the path that places a session, and it is the deepest of session 1's open alone. Session 2's
5,824 **M** (78e6abb20fb) is the other one, on which no frame of this section stands: `open_links` 336,
the two `look` 432 and 672, `dial_endpoint` 384, `answer_dial` 816, `begin_dial_on` 720,
`begin_next` 608, and 1,920 of the links' begin under them. It is OE-2b's and
`session2-stack.md`'s (section 9.3), and no step of ST-8 lowers it.

**Where ST-8 and the allocation's lane meet.** The allocation's lane (`tables-at-open.md`) owns
how a plan is counted and laid out, and what a region answers without a walk (`ArenaPlan`,
`LaidFrom`, `CountedRows`, `OpenGround`). ST-8 owns where what the open reads and lends is written
(`open_ahead.rs`, `image.rs`'s `take_block` and what follows it, `lend_session`). The seam is one
value each way: a plan's bytes, asked once, and the block they are laid in.

**The forms a change of the lend is checked in.** Two choices of a build cross in `arena.rs` and
`engine/open/`: rows laid out when it is compiled or grown with the peers, and tables in the block or
taken on use. Two legs read all four sides: `wz-capi-c` in its default form and `wz-capi-coop` in
the form of leg `329fc648` of `scripts/lib/nondefault_test_legs.toml`. A change there runs both.

**ST-8f** then calls the stages one after another from one thin body, no stage under another: read
the config (its chain 2,830 **E**), count the arena (1,890), lend the tables (3,070), write the engine
(2,320), what they hand on lying in the head.

### 4.4 The open's four chains against the cells that bound session 1

On one thread session 1 is judged scene by scene, and the scene of the lowest limit decides **M**:

| scene | reference | here, 6ea73786120 | what stands at it |
|---|---:|---:|---|
| a watcher | 2,840 | 4,424 | the open |
| a second session | 2,984 | 4,312 | a declaration received, then the open's 4,264 |
| a stream | 3,256 | not read at this tip | |
| the main workload | 3,528 | 7,848 | the links read for a program, then an answer received |
| a fan of queries | 3,528 | 4,824 | an answer received |

The open's own limit is therefore 2,840, and **no step of the open alone wins one of these scenes**:
beside it a declaration received stands at 4,312 in the first two, 2,496 of it the receive's before
the declaration's first own frame, and an answer received in the last two.

The open has four chains, and it is as deep as the deepest of them. Their frames at 6ea73786120, each
with its pushed registers and its return address **M**; which stand at one moment is read off the
calls, and the sums but the second are **E**:

| chain | the frames that stand, outermost first | sum |
|---|---|---:|
| the reading | `open_of` 96, `place_session` 272, `place_in` 1,936, `read_open` 736, `admit_at_open` 816, `state_path` 496 | at most 4,352 |
| the judging | 96, 272, 1,920, `state_input` 1,184, `judge` 64, `walk` 64, its closure 816, 8 | **4,424 M** |
| the assembling | 96, 272, 1,936, `assemble_unpublished` 1,200, `session_links` 512, a drop 48 | 4,064 |
| the dial | `open_links` 288 to 352, `look` 416, the life's `look` 432, `dial_endpoint` 240, `begin_on` 112, `begin_dial_on` 160 and 96, `begin_next` 144, `begin_on_side` 176, `begin` 416, `begin_endpoint` 96, `begin_open` 64, `ask_open` 416, `drive` 80, `wake` 64 | 3,200 to 3,264 |

The dial's was 5,264 **M** at e898d61c586, before OE-2b: session 2's limits, 4,152 where it answers no
query, are above it now. Its last 400 for session 1 are a step of the dial's.

`place_in` is 688 in the api image and 1,904 in this form. The form reads `tls/` material, link
statements, key ids and groups of a document, and drives its own links: the reading's answer 392, the
links' parts 296, the endpoints 184, the input 160, the assembled engine 112, the statements 72, what
the input names 64 **M**, where the api image has none of the material, the statements or the program's
transport.

**ST-8j4** takes out of the judging what few opens state: the lookup's ask, 448 of `state_input`, the
row a made text is judged in and the reading of a link config an endpoint states, most of the
closure's 816 **M**. The judging then stands at about 3,300 to 3,550 **E**, under the reading and the
assembling, so the open's peak falls to one of those and no further. The ask's answer had not left:
`state_input` held it twice, as the call answers it and as the config's `dial_from`, 240 bytes in
the api image **M**, where the frame was 368 against 304 at main 4eaeb3c1b3.

**ST-8j5** writes it once, where it stays. A field's place in the config is lent before the rest of
the config is written (`ValuePlace::part`), so the lookup's refusal is still the first of that stage
and a config with two faults is answered the code it was. `state_input` is 160 in the api image, 368
before **M**; its frame in the form the chains are read in has not been read since. No scene of
session 1 looks a node up, so the step moves no executed line there that is known.

**Read at 12524f1fa14, before ST-8j5.** The open's peak on one thread is 3,936 for session 1 and 4,080
for session 2, on many threads 3,928 and 3,912, against 4,344 and 4,168 at 4eaeb3c1b3 **M**. The lines
are the instruction lines a function's own code missed in the first cache in one open, session 2 on
many threads at a3c5f5a8c1c **M**: another main and another form than the frames, so they rank the
functions and are not added to them. A dash is a function that reading does not list.

| chain, one thread | the frames that stand, with each function's lines | peak |
|---|---|---:|
| the reading | `place_session` 208 (53), `place_in` 1,936, `read_open` 736 (78), the link settings' `admit_at_open` 816 (-), `state_path` 496 (-) | 4,192 **E** |
| the judging | 208, 1,936, `state_input` 848 (49), `judge` 64 (-), `walk` 64 (3), its closure 128 (3) | 3,248 **E** |
| the assembling | 208, 1,936, `assemble_unpublished` 1,232 (124), `session_links` 512 (8), a drop 48 (5) | 3,936 **M** |
| the dial | `open_links` 352, then as above with both `look` 432, `dial_endpoint` 240, `ask_open` 336 | 3,200 **E** |
| the answer | `open_links` 288, `read_until_open` 256, `pump` 224, `row_turn` 304, `walk_read` 448, `take_held` 192, `receive` 320, the unit's call 384, `control_unit` 288, `read_control_in_place` 416, `read_control` 576, `walk_chain_with` 304, `admit_judged` 80 | 4,080 **M** |

`place_in` is folded with `place_session` in the reading of the lines. The reading's full depth is not
reached in the scene, whose peak would be its 4,192: which of its frames do not stand together there
was not read. The many-threaded peak of session 1 is a declaration received, not the open.

**The judging at main 57d5640d7da, before ST-8j4 is on it.** Its watcher's open is 4,424 **M** in both
sessions, `place_in` 1,936, `state_input` 1,168 and the judging of an endpoint 944 standing at once,
over session 2's limit of 4,152. The table above is the same chain with ST-8j4, 3,248 **E**: session
2's open is then 4,080 **M**, under that limit, and session 1's 3,936 **M**, still over its 2,840.

**The lines, one by one.** The open's own work in `assemble_unpublished` 124, `read_open` 78,
`place_session` 53, `state_input` 49, `engine_of` 48, `lay_out_judged` 31 and `from_config` 22 is
long bodies run once. What one open does twice, found in the same reading and still so in the source:

| done twice | where | what it takes to do it once |
|---|---|---|
| the forms of the shared key ids, and their count held to the limit | the reading's `key_ids::admit_at_open`, then the engine's `OpenKeyIds::admit` | the engine's answer told in the ABI's codes, as the reading's is |
| the walk over the stated endpoints | `OpenEndpoints::judge`, then the assembling | nothing yet: a refusal must come before a link is made |
| the policies composed | the document's door, then the open | the document's reading, which another lane holds |

**What reaches 2,840.** The reading, the judging and the assembling stand on `place_in`, so with the
bodies below it as they are it may take 584 for the reading, 1,528 for the judging and 840 for the
assembling. Read by the debug information of cb323e95c62, on one thread **M**: the peak of session 1
is the assembling at 4,240 and that of session 2 a declaration sent at 4,248, and `place_in` is 1,952.
Of the 392 of the reading's answer the policy is 75, not most of it.

| value, in `place_in`'s frame **M** | B | after ST-8j6 |
|---|---:|---|
| the reading's answer | 392 | the room |
| the links' parts | 296 | the room |
| the endpoints read | 200 | the room |
| the engine's input | 160 | the room |
| the assembled engine, sharing its place with `asked` | 112 | the frame |
| a result on its way | 88 | the frame |
| the link statements | 72 | the room, inside the answer |
| what the input names | 64 | the frame |
| the plan's ground, the key ids, the links' shape, the groups | 136 | the frame |

**ST-8j6: the room.** The block is taken before the config is read, and the longest bytes in it that
nothing uses yet are the first buffer the session will use: the receive buffer of its first link, or,
in a session that joins a group alone, the ring of that group's sends. The open's values lie there
(`OpenRoom`, `ArenaPlan::first_buffer`) from before the reading until the engine is assembled, and are
written over with zeros before a link is opened. This note once said it cannot be done, since the
arena gives every byte zero and the tables are lent while the engine is assembled. What a table asks
zero as it is lent is the heads of its buffers and its links' words, not a buffer's bytes; the room
starts past both, and a test fills it with another pattern and reads zeros before the links open.

- A session whose first buffer is shorter than the room is given no block ahead and reads its config
  in a frame, as one of another size does. At the default limits no first buffer is; a build whose
  batch is under the room reads every config so.
- Memories with no block taken ahead keep the values in a frame, as they keep the limits and the
  config, and are not judged on this cell.
- No byte is added to the block, and no page: the first link's handshake writes the buffer.

The links are made where the engine keeps them and no longer returned (`IpMaking`, `EitherMaking`,
`MakeLinks::links` handed its place): 432 of `session_links` **M**. The stacks that wrap one of
those, over a WebSocket, a serial line, a pipe, QUIC or DTLS, still make the wrapped one by value.

By the frames above, the assembling's chain **E**: 4,240 less 1,120 of `place_in` and 432 of
`session_links` is 2,688, under the 2,840 and to be read on the image. The dial, 3,200, is then the
open's deepest, so **ST-8j6 does not win session 1 by itself**: the dial's last 400 for session 1 are
a step of its own, and a declaration received stands beside the open in the same scene.
Completion asks nostd at 0 or less over ST-8j4 to ST-8j6, and the row of the step holds what is owed.

**What the open's grown bodies stand in place of**, many threads, 12-23 (4b5e47a8740) to main
57d5640d7da **M**; the pairs are read off the source, a body inlined before and out of line since:

| now | B | before | B | |
|---|---:|---|---:|---:|
| `place_session` 615, `place_in` 4,549, `state_input` 4,698, `read_open` 5,297, `judged_endpoints` 304 | 15,463 | `place_session` 10,674 and two closures 1,582, `read_open` 7,496, `judged_endpoints` 744 | 20,496 | -5,033 |
| both `look` 7,485, `look_life` 3,359, `join` 4,402, `open_join` 1,477, `bring_up` 3,073 | 19,796 | both `look`, the other four inlined in them | 20,732 | -936 |
| `assemble_unpublished` 14,181, `assemble_walked` 4,698, `engine_of` 3,862 | 22,741 | `assemble_unpublished` 16,178, `engine_of` 2,894, `from_config` 1,364, `entity_rows` 840, `TransportRows::laid` 741 | 22,017 | +724 |
| `declare_row` 1,158, `decided_apart` 2,544 | 3,702 | `declare_row` | 3,151 | +551 |

No old body stands beside its new one in these four. The assembling's 724 is the walk of a config no
region was laid out for, which `assemble_walked` counts and hands to the one assembling body; the last
row's is a declaration decided in a frame that ends before a face is told, for its stack.

## 5. What the replacement deletes

The reading inlined into `place_session` and the input's second move; `assemble_unpublished`'s
`laid_out` and its place handed to `from_config`;
the lend's re-judging of rows (`of_limits!` of `abi_rows`, `table_rows`, `held_queries`);
`Lent`, `LentBeside`, `OpenPlaces`, `TransportTables` as values handed back, in `open.rs`,
`region.rs` and `on_use.rs`; `EngineParts` and `engine_of`'s parts argument;
`Engine::link_params`'s per-link `SessionInitParams` and `build_wire`'s struct updates;
`HalvesMaking`; `WireMaking`, `WireBuilt`, `PlacedWire`; `FaceRecords` built and moved
(ST-7d9's slot). ST-7 closes into this replacement: its row stays as the record of ST-7a to
ST-7d12.

## 6. Completion

Judged at ST-8f and ST-8i: both chains at or under their targets, s1 at most 4,400 B, s2 at
most 6,800 B (under zenoh-pico's 8,960 B and the compared library's 9,776 B), no value of the
list in section 1 built in one frame and moved through another, no old body beside its
replacement, the four images not grown over the replacement, RAM not grown.

**Session 1's peak in the multi-threaded form** is a cell lost at a3c5f5a8c1c: 8,744 B against
7,184 **M**, 1,561 to take. No body of the open, the close or the recover makes it as far as the
single-threaded run tells, whose peak, 7,848 **M** at 1c4cd2d0555, is `zext_session_get_links`
counting the links: 3,352 of it is `LinkTexts::read` and what it calls, texts the count drops. The
multi-threaded run was not read frame by frame, so that its peak is the same walk is **E**. The step
that counts in one hold and reads no text, d105a7f3e65, is on main after both readings. With the walk
gone the next peak was estimated at about 6,000 **E**, under the target; the open's own chain is
then the first to look at. Neither is measured, and the cell stays lost until a run of a main that
holds the step reads it.

## 7. Questions

- **Q1** (d9): pico's two threads and the compared library's threads read in the same run as
  s1, so the targets compare like with like; the figures above are from two readings.
- **Q2**, decided by the main session (2026-12-22), within the owner's ruling of 2026-12-19 (one
  engine, memory taken at the open alone): the image stays one block, and the plan is walked
  twice by one body: once to size the block, which is taken once of that size, and once as the
  lend, each row computed again where it is written, so no plan is kept (section 2.1).

## 8. Session 2: a query read and answered

Steps ST-8g to ST-8i belong to the session-2 stack replacement S2 (its note
`docs/size/steps/session2-stack.md`); this section is the reading it starts from, and ST-8 keeps
the open's path (ST-8a to ST-8f) and s1.

s2's peak, 11,720 B **M** at 401462115c3 (d9's stack sites of that run, scene `DETSIM_STACK`),
is a query read and answered in its own callback: the receive's chain down to the queryable's
callback, about 6,190 B, and on it the reply's chain down to the socket, about 4,900 B. The
compared library peaks at 9,776 B in the same run. It is `stack-paths.md`'s path "a query read
and answered" (7,616 B **M** there, in another run; zenoh-pico's read task 3,376 B).

- The receive: `row_turn` 992 > `walk_read` 608 > `StreamFlow::receive` > `OnUnit` >
  `walk_lent` 960 > `lend_view` 1,312 (`pull.rs:183`) > `DirectSink::request` 1,520
  (`direct.rs:2215`) > `call_pinned` 592 > `run_peer_queryable` 704 > the callback.
- The reply, on it: `send_reply` 480 > `reply_query` 816 (`query.rs:433`) >
  `write_at_query_place` > `write_plan` > `write_leg` > `Answer::send_to` >
  `dispatch_reply_parts` > `dispatch` > `TxRoute::push` > `push_within` > `send_batch` >
  `commit_record` > `hand_over` > `stream_write` > `send_once`.

zenoh-pico answers on its read task too, but each layer holds what it reads where it lies:
`_z_unicast_handle_frame` 408 (the message decoded in it), `_z_handle_request` 584,
`_z_trigger_queryables` 216, the callback, `z_query_reply` 104, `_z_send_reply` 456, then
`_z_send_n_msg` 72 and the send (`stack-paths.md` section 2).

Who owns what: the record's view and its decode (`lend_view`, `walk_lent`) are the receive
lane's (`docs/c-abi-migration/one-receive-walk.md`); the send's layers from `Answer::send_to`
down are LC-7's (`send_on_place`), which takes over `stack-paths.md`'s ST-3. This
replacement owns the frames of `DirectSink::request`, `call_pinned`, `run_peer_queryable` and
`reply_query`, and the structure that keeps the reply's send off the receive's frames; it takes
in `stack-paths.md`'s ST-1 and ST-2.

The structure, two moves:

1. What the receive hands the callback is lent where it lies, not built in the delivery's frame.
   `DirectSink::request` holds a key's room (`KeyexprBuf`), the arrival and the pinned query,
   and the pin's room of every row a record reaches (`PinnedRoom`, 808 B, `stack-paths.md`
   section 4.1); the room becomes a chunk with the walk fenced at its first pin (ST-1), the key
   read from the record where it lies, and each kind's call its own body (ST-2), so the
   queryable's call carries its kind's room alone.
2. The reply is written, not sent, under the callback. A reply written in a callback is encoded
   into its face's open batch at its place (`write_at_query_place` down to the row's open
   frame), and the batch is handed to the link by the row's turn once the receive's walk has
   returned, as the replies held for a query's Final already leave after the calls
   (`run_peer_queryable`, `query-replies-with-final`). The link's write (`send_batch` to
   `send_once`) then runs on `row_turn`'s frame, not on the receive's. A batch filled under
   the callback is handed over there by the same body, the one case it runs deeper.

| step | change | deletes | estimate |
|---|---|---|---|
| ST-8g | the pin's room a chunk, the walk fenced at its first pin; the query's key read where the record holds it | `PinnedRoom`'s bound by the kinds of rows; the key's room in `DirectSink::request` | `request` 1,520 to at most 584 |
| ST-8h | each kind's call by its own body | the kinds' arms inlined in `call_pinned`; the query's marshal in `run_peer_queryable`'s frame | `call_pinned` 592 and `run_peer_queryable` 704 each to at most 216 |
| ST-8i | the reply sent by LC-7's `send_on_place` with its flush at the face's turn: written into the face's open batch under the callback, handed to the link after the receive returns (the batch filled under the callback handed over there by the same body) | the link's write under the callback; what `reply_query` and `send_reply` stage beside the batch | s2 by the reply's link chain, about -1,500 |

Target: s2 at most 6,800 B **E**, under zenoh-pico's 8,960 B and the compared library's 9,776 B
in the same scene; with the receive lane's
`lend_view` at zenoh-pico's decode (408), about 5,900 B **E**. Each step's frames are read by d9
at its tip. Tests: those of `stack-paths.md` sections 4.1 and 4.2, and for ST-8i a reply written
in a callback reaches the peer after the receive returns, in order with the Final; a reply that
fills the batch under the callback is handed over there and the next one is written into a new
batch; a callback that writes no reply hands no batch.

## 9. An endpoint's pairs walked once

The open reads the `tout` of an endpoint it dials and refuses text that is no number, which cost
665 / 644 / 592 / 692 B (nostd / pdef / api / ship) **M** at 4147645c05 against d930f3885d. The bodies
of it: `stated_timeout` 292 in pdef, api and ship, inlined in `checked_view` in nostd (+206 there),
and `stated_number` 105 to 117.

- **`stated_number` has no reader to fold with.** The lease and the batch are numbers of the build
  (`SessionLimits::pico_lease_ms`, `pico_unicast_batch_bytes`): no body of the four images reads
  either from text. The scout's two keys and `tout` are the numbers read from text, and
  `stated_number` is already the one body of the three. Folding it with the lease and the batch
  gives back 0 B.
- **`stated_timeout` walks the pairs a second time.** `endpoint_extent` has walked every pair of the
  same span by the same rule when the text is judged (`config_extent`, a `walk_pairs` that keeps no
  value). `last_config_value`, inlined in `stated_timeout`, its one caller, walks it again for the
  last `tout`. The first walk takes the value as it passes (`walk_pairs` with one row, the rule's
  repeated key the last) and the text's reading hands it on, so what is left of `stated_timeout` is
  the look of the scheme and the call of `stated_number`.

| step | change | deletes | estimate |
|---|---|---|---|
| OP-tout | the walk that judges an endpoint's text keeps its `tout` | `last_config_value` and its walk in `stated_timeout` | -230 to -120 in each of pdef, api and ship, -160 to -60 in nostd **E** |
