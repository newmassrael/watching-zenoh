# The MCU demo image's runtime reserved for one task

Status: reference, 2026-12-22.

The Layer Q image `deploy/mcu-qemu-demo` (thumbv7m-none-eabi, mps2-an385; the bare lwIP UDP
floor of `scripts/check-footprint.sh`, artifact `qemu-demo`) is a single-task image. This note
states the form its runtime takes (step 3 of the executor diet) and what of the runtime's code it
does not take back. The figures of each target are the `qemu-demo` rows of
`scripts/check-footprint.sh`; the code is `deploy/mcu-qemu-demo/src/main.rs`.

The image spawns one task (`echo_task`) and sleeps it 1 ms at a time
(`deploy/mcu-qemu-demo/src/main.rs`): one cell and one timer entry.

## 1. The image's form

The MCU image's runtime is reserved for its one task, as a single-task image carries no executor
it does not use (main session, 2026-12-01, on the ultimate-structure basis). The image makes its
runtime reserved at its making (`CoopRuntime::try_reserved_for_one` with one cell of
`cell_bytes_of(echo_task)` bytes and one timer entry), and the `qemu-demo` footprint row measures
that form. The growing table stays where a test or another image makes it.

What the image still takes of its heap: the runtime's state, its one cell and its timer entry, once
at the making, and the socket's queue at its bind. The form with no heap at all (the runtime in a
`RuntimeCell` the image declares, under `session-slot`, and the socket in storage of its own) is
another build of the facade, without `alloc`, and another row of the no-allocator gate; it is not
this lane's.

### Step 3: the image makes its runtime reserved for its one task

The cause, read in the code: `CoopRuntime::try_new` makes the task table that grows
(`ExecutorState::try_growing`, a `Growing` behind `TakesMemory`), the timer table that grows
(`TimerQueue::growing`) and the walks of a table of any count of cells (`MANY_CELLS`). The image
hosts one task, whose size is known when it is built, and waits on one sleep at a time. What that
links in the image, by the listing of 23a7cba894 (`nm -S`, names as they are now):

| symbols | bytes there |
|---|---:|
| `Growing::take` with `add_chunk`, `fitted` and `fit_cell` folded in (`Taking::take` and its `find_map` closure there) | 802 |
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

Tests: `a_runtime_made_for_one_task_hosts_it_and_its_sleeps_in_one_timer_row` (`table_tests`): a
runtime made by `try_reserved_for_one` for an `async fn` task, its cell of `cell_bytes_of` that
function and one timer entry, hosts the task through `Runtime::spawn`; its three sleeps take the
entry in turn, none refused, and nothing allocates after the making; a second spawn while the task
holds the cell is refused for want of a cell, and the task in a cell a byte short as too large,
each counted. The image's own check is Layer Q's run (`Q.2`): the echo is read back within its
100 ms budget.

## 2. Not taken back, and why

- The batch of four wakers a section (493a551b05): behaviour, tested; its copies are one
  out-of-line look at the entries (`TimerQueue::entries`).
- `classify` out of line (493a551b05): one body for the two looks a pass takes at a cell.
- The refusal at the making (23a7cba894): behaviour of a fallible heap the image answers.
- The task-table executor itself (72465c27c9): the design of a spawn that allocates nothing.
- The look ahead of the timer walk (`TABLE_WALK.next`, `earliest_deadline`, 156 B at
  23a7cba894) is linked by every build that places a deadline, and this image never asks for the
  next one. A cached earliest deadline, kept by `register` and the pass, would take it out of the
  image, but would put a section into `next_deadline_us`, which the session steps of the
  cooperative engine call (`wake_budget_ms`, `due_ms`) and which reads one pointer there today:
  the pico cases would grow by it, so it is not taken.
