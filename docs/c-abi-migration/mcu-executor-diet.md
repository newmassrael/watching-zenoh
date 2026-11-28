# The MCU image's runtime after the task-table executor (lane mcu-executor-diet)

The Layer Q image `deploy/mcu-qemu-demo` (thumbv7m-none-eabi, mps2-an385; the bare lwIP UDP
floor of `scripts/check-footprint.sh`, artifact `qemu-demo`) carried 24,940 B of ROM
(`.vector_table` + `.text` + `.rodata`) at 1ea9813d22 (11-23) and 27,136 B at main
163c093cd2. A first-parent walk with a neighbour ELF `nm` diff put every step over the footprint
gate's band of 256 B in `wz-runtime-coop`. This lane reads what each of those steps bought in the
code and in the image's listing, and takes back what the image pays for and does not use, or pays
for more than once, without dropping a behaviour.

The image uses the runtime through `CoopRuntime::try_new` (a task table that grows, a timer table
that grows), spawns one task (`echo_task`) and sleeps it 1 ms at a time
(`deploy/mcu-qemu-demo/src/main.rs`): one cell, one timer entry, the heap form of the runtime.

## 1. The steps and what they bought

Bytes are ROM of the image built at the step and at its first parent; symbol deltas are `nm -S`
sizes, the listings read with `arm-none-eabi-objdump -d`.

| step | ROM | symbols that moved | what the code bought |
|---|---:|---|---|
| 72465c27c9 | +780 | see below | one task-table executor in place of boxed futures and a binary heap of deadlines |
| 493a551b05 | +594 | `TimerQueue::pop_expired` +438, `TaskCell::meta_in` for `classify` +144 | due wakers taken out four to a section; the look at a cell out of line |
| bf96e8c57d | +530 | `Taking::take` +698, `TaskStore::grow`/`grown_at`/`make_cells` -386, `grow_by_one` +124 | the growing table and the open's added cells as one `TakesMemory`, behind a trait object |
| 5bf349984c | +476 | `TimerQueue::wake_due` +172, `Shared::last_boxed` +170 / `Arc::drop_slow` -176, `__aeabi_memclr8` +174 | timer entries lent by an arena (`Slots::Lent`); the runtime held by `kept::Shared` |
| 23a7cba894 | +334 | `mcu_qemu_demo::run` +208, drop of `RuntimeInner` +164, `__aeabi_memclr8` -174 | the heap's refusal answered at every making (`try_new` returns `None`) |

Read in the code:

- **72465c27c9.** The `nm` listing kept for this step is its parent's: both report `.text`
  21,668 and `.rodata` 2,248, so the reading that its named symbols sum to zero and the growth is
  padding is a reading of one tree twice, not of the step. Its parent (4d59a6d735) against the
  last listing of the walk (23a7cba894) says what the step did: the executor's symbols went from
  290 B (`executor_heap`, a boxed future per task) to 4,478 B, the timer's from 212 B
  (`BinaryHeap::sift_up`) to 1,078 B, and the spawn's own future (1,182 B) became the task's
  `poll_erased` (1,176 B). That is the design (a spawn allocates nothing, a refusal is counted),
  not a leak; what it costs the image is taken down by the steps below where it is paid twice.
- **493a551b05.** `pop_expired` takes due wakers out `WAKE_BATCH` (4) to a section. The
  listing of `wake_due` (at d83494cb1b) holds the batch loop **four times**: `with_slots`
  matches on where the entries lie and calls `f` in each arm, once over the borrowed entries and
  once over `&mut []` for a table already borrowed, and `f` is inlined into every call. The four
  per section and the order (earliest first, ties in registration order) are behaviour, held by
  `every_due_timer_is_woken_earliest_first_past_one_batch` and
  `due_timers_leave_the_table_four_to_a_section`; the copies are not.
- **bf96e8c57d.** `Taking` serves both tables that take memory after they are made: the growing
  one (`grows`) and the open's added cells (`sealed`, `fills`). One `take` carries both
  searches' conditions, the open's bookkeeping of `any` and `room` for its refusal, and the
  growth, so the image, whose table only grows, carries the open's work in its one `take`
  (822 B with its `find_map` closure of 106 B, at 23a7cba894).
- **5bf349984c.** `Slots::Lent` added a second place for the entries, and with it a second pair of
  arms in every `with_slots`: `wake_due` +172 is that second copy of the batch, and
  `earliest_deadline` calls `earliest` twice for the same reason. `Shared` in place of `Arc` is
  even (+170 / -176). The `memclr8` call zeroed 28 bytes of the runtime's state at its making and
  is gone again at 23a7cba894.
- **23a7cba894.** `try_new` answers `None` when the heap has no room, and the image prints its
  refusal and stops: the drop of a half-made `RuntimeInner` is now its own body, shared with the
  runtime's last release. Behaviour the image uses; nothing to take back.

## 2. Steps of this lane

### Step 1 (ace275d1c3): one look at the timer entries, wherever they lie

`TimerQueue::with_slots` borrows the entries through one out-of-line body,
`TimerQueue::entries`, which knows the places (`Table`, `Owned`, `Lent`) and answers
`Option<RefMut<[TimerSlot]>>`; `with_slots` calls `f` once, over those entries or over none.
Every look keeps one copy of its work: `wake_due` one batch loop of four, `earliest_deadline`
one call of `earliest`, `register` one search for a free entry.

Expected: `wake_due` loses three of its four loop copies (about 85 B each in the listing),
`earliest_deadline` and `register` one arm each; `entries` adds about 70 B. About -250 to
-330 B of ROM. Receive Ir does not move: the engines of the pico preset keep their deadlines in
places of their own, register none, and a queue with no deadline placed walks nothing
(`TableWalk`).

Tests: the existing timer tests hold the order, the batch and the borrow inside a borrow over an
owned table; `a_table_over_lent_entries_places_wakes_and_is_borrowed_once` holds the same over
lent entries (placed, refused past them, woken, handed over as none inside its own borrow).

### Step 2 (2c56a07467): the growing table and the open's added cells, each its own `TakesMemory`

`Taking` becomes two types behind the same trait: `Growing` (chunks of bare cells, any free
cell refitted, a chunk as large as the table added when none is free) and `Adding` (the open's
one chunk, filled while the open lasts, never grown). Only `ExecutorState::try_growing` makes a
`Growing` and only `ExecutorState::opening_in` an `Adding`, so the image links `Growing::take`
alone: a search that takes the first free cell (`ExecutorState::take_free`, the body the
reserved tables use) and counts the cells it passes, which sizes the chunk added when none is free,
in place of a second section that summed the chunks. The open's cells are one optional chunk, no
table of chunks. `seal` is nothing for a growing table, as it was in effect.

One refusal is named more truly: a growing table that cannot add a chunk because its cells would
lie past the address space refuses for want of a cell (`NoTaskCell`); it read `TooLarge` when
no taken cell's bytes fitted the task, though a growing table refits any cell. The case needs a
table of more than half the address space, so no program meets it.

Expected: `Growing::take` without the open's conditions, its `room` and `any`, the `find_map`
closure and the call that summed the chunks: about -100 to -200 B of ROM on the image. Receive Ir
does not move: a pass and a claim over reserved cells do not reach `TakesMemory`.

Tests: the existing growth and opening tests
(`a_growing_table_refuses_a_task_the_heap_has_no_room_to_grow_it_for`,
`an_opening_table_takes_a_reserved_cell_first_and_fits_a_bare_one_after`, the opening runtime
tests of `table_tests`), and two new ones:
`a_growing_table_refits_a_free_cell_and_doubles_when_full` (a free cell too small is refitted, a
chunk is added only when every cell is taken and is as large as the table) and
`a_sealed_opening_table_gives_an_empty_cell_no_bytes` (sealed before its bare cell had bytes,
the open refuses a task no reserved cell fits as too large and one they fit for want of a cell).

## 3. Not taken back, and why

- The batch of four wakers a section (493a551b05): behaviour, tested; step 1 takes its copies.
- `classify` out of line (493a551b05): one body for the two looks a pass takes at a cell.
- The refusal at the making (23a7cba894): behaviour of a fallible heap the image answers.
- The task-table executor itself (72465c27c9): the design of a spawn that allocates nothing.

## 4. Open question for the owner

The image makes its runtime with `try_new`, so it carries the growing table (`Growing`, its
chunks, `fit_cell`, `give_back_fitted`, a store per chunk: about 1.5 KB at 23a7cba894) and the
growing timer table, for one task of a size known at build time. The ship form of an MCU image is
a table stated at its making: `CoopRuntime::try_reserved_for_one` with
`cell_bytes_of(echo_task)` and one timer row links none of that growth. Changing the image's
making changes what the `qemu-demo` footprint row measures (the floor of the growing heap form
today), so it is the owner's to decide; this lane does not change the image.

## 5. Verification for the main session

Landed on branch `mcu-executor-diet-1128` over 7bb87b5bf5: the plan (f58c5ab47c), step 1
(ace275d1c3), step 2 (2c56a07467). None of them was built or measured in the lane.

Per step, the image's ROM against the same base, with the Layer Q size lane
(`scripts/run-ci.sh --layer Q`, its `Q.1.mps2-an385` build and `Q.3` footprint of
`thumbv7m-none-eabi`). A step that does not shrink the image is reverted. The tests of both
steps are the crate's heap profile:
`cargo test --manifest-path crates/Cargo.toml -p wz-runtime-coop --features alloc`.
