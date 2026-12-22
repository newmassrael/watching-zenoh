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
base), is 7,176 B **M** at aa9b6caa731. The compared library peaks at 6,624 B in the same run
**M** (`open-stages.md` section 0); its program thread alone at 2,952 B (s1) and 3,720 B (s2)
**M** (`stack-paths.md` section 4). zenoh-pico's open is 4,456 B on its program thread (the
executor's chain) and 2,680 B on its link's chain **M** (`open-stages.md` section 2); its read
task, a second thread, adds its own peak, 2,176 B for a reply read and 3,376 B for a query
answered **M** (`stack-paths.md` section 2), so its sum of the two threads is 6,632 B to
7,832 B **E**. wz does in one thread what pico does in two.

Replacement OP (`open-placement.md`) places the open's heap in the session's image and has
its own stack steps; its OP-S1 (the links and limits made once and moved once into the engine,
branch `open-links-once-1221`) is the first half of ST-8b below. ST-8 takes no step OP holds:
ST-8b starts from OP-S1 landed, and the heap's rows (OP-1 to OP-10) stay OP's.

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

## 2. The structure

One rule, the one pico's open follows: **the place is taken before its value is made, and the
maker writes there**. A stage is handed the places it fills (`*mut T` or `&mut MaybeUninit<T>`
of the session's image or a row) and returns a refusal or nothing; no stage returns, or hands
on, a value the session keeps. Concretely:

1. **The open's input is read into the engine.** The ABI's reading (`place_session`) writes the
   config, the statements and the policy into the engine's own fields, read by key where the
   ABI's config lies, as pico's `_z_config_get`. For that the engine's place is taken before the
   plan that sizes the arena: the image is taken in two parts of one reservation, the fixed part
   (the state and the engine, sizes of types) first and the arena after, sized by the plan the
   fixed part now holds. `OpenInput`, `OpenSource::open_with` and the input's by-value pass go.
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

## 3. Targets

| chain | now **M** | after **E** | pico **M** | compared **M** |
|---|---:|---:|---:|---:|
| the open (program thread) | 7,176 | 2,400 | 4,456 | 2,952 (program thread) |
| a link's session (`row_turn` down) | about 6,600 | 2,600 | 2,680 | |
| s1 (the run's peak, one thread) | 7,176 | at most 4,400 | 6,632 to 7,832 (two threads) | 6,624 |

s1 after is the larger of the open, a link's session and the read paths, the last owned by ST-1
to ST-3 (`stack-paths.md`; a query answered 7,616 B **M** today, target 3,376 B). The target
of this replacement is its two chains under pico's (2,400 under 4,456, 2,600 under 2,680) and s1
at most 4,400 B, under pico's sum of two threads and under the compared library's 6,624 B in the
same run.

## 4. The steps

| step | change | deletes | estimate |
|---|---|---|---|
| ST-8a | the plan a field of the image's fixed part, the fixed part taken first and the arena sized after; the kinds' and tables' rows kept by the plan | `laid_out`, `from_config`'s place argument, the lend's second judgement of `abi_rows`, `table_rows`, `held_queries` | the open -700 |
| ST-8b | the ABI's input read into the engine's fields | `OpenInput` by value, `OpenSource::open_with`'s pass, `place_session`'s input slot and its `Result<OpenReading>` | the open -1,800 |
| ST-8c | the lend writes every part at the engine's place | `Lent`, `LentBeside`, `OpenPlaces`, `TransportTables` as returned values, `EngineParts`, `engine_of`'s parts | the open -1,400 |
| ST-8d | the session's parameters made once at the open; a link's kernel written from them in place | `link_params`'s per-link value, `build_wire`'s struct updates, `HalvesMaking` | a link -1,100 |
| ST-8e | `place_wire` writes the records and the halves in the row | `WireMaking`, `WireBuilt`, `PlacedWire`, `FaceRecords` moved | a link -2,000 |
| ST-8f | `place_session` as the driver of stages in turn | what is left of its frame beyond its stage's words | the open to 2,400 |

Each step lands as it is ready and is measured by d9 at its tip; its tests are those of
`open-stages.md` section 5 (each ABI's `open`, `region` and `on_use` refusals giving back
what was taken, `arena`'s plan against the build's, a link's handshake tests).

## 5. What the replacement deletes

`OpenInput` handed by value and `OpenSource::open_with`; `assemble_unpublished`'s `laid_out`;
the lend's re-judging of rows (`of_limits!` of `abi_rows`, `table_rows`, `held_queries`);
`Lent`, `LentBeside`, `OpenPlaces`, `TransportTables` as values handed back, in `open.rs`,
`region.rs` and `on_use.rs`; `EngineParts` and `engine_of`'s parts argument;
`Engine::link_params`'s per-link `SessionInitParams` and `build_wire`'s struct updates;
`HalvesMaking`; `WireMaking`, `WireBuilt`, `PlacedWire`; `FaceRecords` built and moved
(ST-7d9's slot). ST-7 closes into this replacement: its row stays as the record of ST-7a to
ST-7d12.

## 6. Completion

Judged at ST-8f: both chains at or under their targets, s1 at most 4,400 B, no value of the
list in section 1 built in one frame and moved through another, no old body beside its
replacement, the four images not grown over the replacement, RAM not grown.

## 7. Questions

- **Q1** (d9): pico's two threads and the compared library's threads read in the same run as
  s1, so the targets compare like with like; the figures above are from two readings.
- **Q2** (owner, through c9): the image taken in two parts of one reservation (ST-8a) or kept
  one block with the plan laid out twice (a sizing walk, then the walk into the image).
