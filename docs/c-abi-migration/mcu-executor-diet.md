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

### Step 3: the image makes its runtime reserved for its one task

The measured gap: `qemu-demo` on thumbv7m reads 26,520 B at cd4e64b41a (steps 1 and 2 landed),
1,644 B over the row of 11-23 (24,876).

The cause, read in the code: `CoopRuntime::try_new` makes the task table that grows
(`ExecutorState::try_growing`, a `Growing` behind `TakesMemory`), the timer table that grows
(`TimerQueue::growing`) and the walks of a table of any count of cells (`MANY_CELLS`). The image
hosts one task, whose size is known when it is built, and waits on one sleep at a time. What that
links in the image, by the listing of 23a7cba894 (`nm -S`, names as they are now):

| symbols | bytes there |
|---|---:|
| `Growing::take` with `add_chunk`, `fitted` and `fit_cell` folded in (`Taking::take` and its `find_map` closure there; step 2 took part of it) | 802 |
| `Growing`'s `cell_at`, `count`, drop and vtable | about 290 |
| `give_back_fitted`, `timer::grow_by_one` | 102 |
| the growth of `RawVec` only the table of chunks and the growing timer entries reach (`grow_one` twice, `grow_amortized`, `finish_grow`, `capacity_overflow`, `handle_error`) | 330 |
| the walks of many cells: `claim_among`, `run_among`, `drop_among` | 986 |
| `ExecutorState::cell_at`, which only `run_among` and the diagnostics reach | 78 |

The change: `run` makes `CoopRuntime::try_reserved_for_one(SystickClockRef, RUNTIME_ROWS)`, with
`RuntimeRows { tasks: 1, task_bytes: cell_bytes_of(echo_task), timers: 1 }` a constant of the
image. Its walks are `ONE_CELL`'s (`claim_one`, `run_one`, `drop_one`), its task table one cell
reserved at the making (`TaskStore::try_new::<true>`), its timer table one entry
(`TimerQueue::reserved(1)`). Nothing in the runtime crate changes: the growing table is the same
code for the tests that hold it and the images that make it (`deploy/mcu-admin-node`,
`deploy/zephyr-admin-node`, the FreeRTOS two-session demo, `wz-mcu-session-acceptor`,
`wz-mcu-multicast-e2e`).

The behaviour is the image's echo as before. The task takes the one cell, whose bytes are what a
spawn checks it against (`cell_bytes_of`); each 1 ms sleep takes the timer entry the sleep before
it gave back. A spawn could be refused only for a cell too small or already taken, which the count
and the one spawn rule out; a sleep refused an entry would end by polling, correct and not idle.
The runtime's state and its cell are taken of the image's heap once, at the making, as the
socket's queue is; no spawn and no sleep allocates after it.

Expected: -1,200 to -1,900 B of ROM on thumbv7m, thumbv7em-hf and thumbv8m.main, the three targets
whose image makes the runtime (thumbv6m takes the sync path and does not move). The symbols above
leave (about 2,600 B there, of which step 2 took part of the first row), less what the fixed form
adds: the walks of one cell (about 350 B) and the reservation of one timer entry (`empty_slots`,
about 60 B). The lower bound allows for growth code a crate outside the runtime keeps and for what
step 2 already took. That puts thumbv7m near 24,600 to 25,300, so the row's figure is left to a
Layer Q reading of this commit, and the row's note says what it measures from now on. Receive Ir
and the pico cases do not move: no pico build makes this image's runtime, and no code they link
changes.

Tests: `a_runtime_made_for_one_task_hosts_it_and_its_sleeps_in_one_timer_row` (`table_tests`): a
runtime made by `try_reserved_for_one` for an `async fn` task, its cell of `cell_bytes_of` that
function and one timer entry, hosts the task through `Runtime::spawn`; its three sleeps take the
entry in turn, none refused, and nothing allocates after the making; a second spawn while the task
holds the cell is refused for want of a cell, and the task in a cell a byte short as too large,
each counted. The image's own check is Layer Q's run (`Q.2`): the echo is read back within its
100 ms budget.

## 3. Not taken back, and why

- The batch of four wakers a section (493a551b05): behaviour, tested; step 1 takes its copies.
- `classify` out of line (493a551b05): one body for the two looks a pass takes at a cell.
- The refusal at the making (23a7cba894): behaviour of a fallible heap the image answers.
- The task-table executor itself (72465c27c9): the design of a spawn that allocates nothing.
- The look ahead of the timer walk (`TABLE_WALK.next`, `earliest_deadline`, 156 B at
  23a7cba894) is linked by every build that places a deadline, and this image never asks for the
  next one. A cached earliest deadline, kept by `register` and the pass, would take it out of the
  image, but would put a section into `next_deadline_us`, which the session steps of the
  cooperative engine call (`wake_budget_ms`, `due_ms`) and which reads one pointer there today:
  the pico cases would grow by it, so it is not taken.

## 4. The image's form, decided

Decided on 2026-12-01 by the main session, under the owner's delegation of structural calls on
the ultimate-structure basis: the MCU image's runtime is reserved for its one task, as a
single-task image carries no executor it does not use.

The question this section put (whether the image keeps the growing table it makes with `try_new`,
for one task of a size known when it is built) is answered: the MCU demo image makes its runtime in
the form an MCU ships, reserved at its making (`CoopRuntime::try_reserved_for_one` with one cell of
`cell_bytes_of(echo_task)` bytes and one timer entry), and the `qemu-demo` footprint row measures
that form. The growing table stays where a test or another image makes it. Step 3 does it.

What the image still takes of its heap: the runtime's state, its one cell and its timer entry, once
at the making, and the socket's queue at its bind. The form with no heap at all (the runtime in a
`RuntimeCell` the image declares, under `session-slot`, and the socket in storage of its own) is
another build of the facade, without `alloc`, and another row of the no-allocator gate; it is not
this lane's.

## 5. Record and verification

Steps 1 and 2 were merged into int-1128m at 9cca4710d6. The main session's reading of them against
7bb87b5bf5: `qemu-demo` on thumbv7m 27,136 -> 26,520 B, `multicast-e2e` 75,768 -> 75,412 B, the
pico cases unchanged.

| commit | what |
|---|---|
| f58c5ab47c | the plan of steps 1 and 2 |
| ace275d1c3 | step 1: one look at the timer entries, wherever they lie |
| 2c56a07467 | step 2: the growing table and the open's added cells, each its own `TakesMemory` |
| b310f1f257 | the record of steps 1 and 2 |
| be0e367fe5 | the plan of step 3 and the answer of section 4 |
| 1c642fd4d9 | step 3: the image's runtime reserved for its one task; the test; the `qemu-demo` row's note |
| 9d5ae25c46 | the record of step 3 |

The three are the lane's `37086cd12b`, `75be8abd02` and `c0006fbd0c`, taken onto main's base by
cherry-pick on branch `mcu-1201`, each keeping its Change-Id.

Step 3 was not built, run or measured in the lane. On `mcu-1201`, `wz-runtime-coop` was checked with
clippy (default features and `alloc`, all targets) and its table tests run with `alloc`, the new
test among them; the image itself, its run in QEMU and the footprint gate are the main session's,
in the landing that moves the `qemu-demo` figures. What it changes: `deploy/mcu-qemu-demo/src/main.rs`
(the making and the constant `RUNTIME_ROWS`, the async path only), one test in
`crates/wz-runtime-coop/src/table_tests.rs`, and the note of the `qemu-demo` text rows in
`scripts/check-footprint.sh` (a comment; the figures are not moved). Its test holds the form the
image makes: a cell of exactly the `cell_bytes_of` of an `async fn` takes the task and one a byte
short refuses it as too large, the one timer entry serves sleep after sleep with no refusal, a
second spawn is refused for want of a cell, and nothing allocates after the making.

Per step, the image's ROM against the same base, with the Layer Q size lane
(`scripts/run-ci.sh --layer Q`, its `Q.1` builds and `Q.3` footprint of thumbv7m, thumbv7em-hf and
thumbv8m.main; `Q.2` runs the image, so its PASS is the image's own test). A step that does not
shrink the image is reverted. Expected of step 3: -1,200 to -1,900 B on each of the three, thumbv6m
unchanged, the pico cases and receive Ir unchanged. A reading outside the band of a row moves that
row's figure, with the reading, under the note step 3 wrote. The crate's tests are its heap profile:
`cargo test --manifest-path crates/Cargo.toml -p wz-runtime-coop --features alloc`, and the new
test alone with the filter `a_runtime_made_for_one_task_hosts_it_and_its_sleeps_in_one_timer_row`.
