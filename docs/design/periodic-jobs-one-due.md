# The periodic jobs: one due, one turn

The session's periodic jobs (`wz_session_core::periodic_jobs`, the `ticker` feature of
`wz-capi-coop`) run the jobs the program's entities ask for: the advanced publisher's heartbeat
(`wz_capi_pico::advanced_block`, `beacon_run`) and the advanced subscriber's periodic gets, a job of
the declaration or one a source. zenoh-pico runs the same two as futures of its runtime
(`vendor/zenoh-pico/src/api/advanced_publisher.c` @
`return _z_fut_fn_result_wake_up_after(heartbeat_period_ms);`). This note reads both mechanisms in
the one case that links them, sets the target, and names the steps and the bodies each deletes.

## 1. The cell

Read in `pico-api-coop-nostd` (explain report of 2026-12-17, pin `6a881c21dad1`; the wz bodies
from the frames of the same build, each with what is inlined into it). The client and peer cases
link none of it: their reports of the same day hold no body of the table and no ticker.

| side | mechanism | bytes |
|---|---|---:|
| zenoh-pico | the executor: `_z_executor_*` with the hash map, deque and priority queue it instantiates | 4,554 |
| zenoh-pico | the background executor: `_z_background_executor_*`, the thread that spins it | 3,894 |
| zenoh-pico | **the mechanism** | **8,448** |
| wz | `run_due_tickers` (inlined into its caller; of it `take_next_due` 525, `rearm` 188) | 1,396 |
| wz | `PeriodicJobs::take_all` (inlined into the close) | 704 |
| wz | `Session::stop_ticker` | 651 |
| wz | `Session::start_ticker` | 507 |
| wz | `PeriodicJobs::next_due_ms` | 297 |
| wz | the table's drop | 148 |
| wz | `Timing::jobs_due_at` | 56 |
| wz | **the mechanism** | **3,759** |

The users, apart: zenoh-pico's heartbeat future 519 (`_ze_advanced_publisher_heartbeat_handler`
399, 85 and 35 inlined from the headers) against wz's `beacon_run` 230 and `beacon_let_go` 103.

The reading that paired `run_due_tickers` with zenoh-pico's lease and keep-alive tasks (885) paired a
table with two of the futures it would run: wz's lease and keep-alive are no periodic jobs, they
are each link's dues, read in the lease family and moved by the read lane's L2
(`docs/design/read-life-by-events.md`). Mechanism against mechanism, wz is under the reference by
4,689 B, so this is no losing cell and its steps are a diet. The register's family `executor` reads
both mechanisms by their sources wherever they were inlined (`deploy/size_register.toml`); before
it, zenoh-pico's executor counted in `platform` and wz's table in `tasks`, `lease`, `read-turn` and
`open-close`, which showed the cell as lost. The family's rows still split by area: wz's table is in
`sessions` and zenoh-pico's executor in `driver`. What the register then still reads in
`read-turn` is the run's own lines in the engine, inlined into `session_turn`.

## 2. zenoh-pico's bodies, read

The executor (`vendor/zenoh-pico/src/runtime/executor.c` @
`_z_fut_handle_t _z_executor_spawn(_z_executor_t *executor, _z_fut_t *fut) {`), with the bytes of
each function and what it inlines; `_z_executor_null` is its header's
(`vendor/zenoh-pico/include/zenoh-pico/runtime/executor.h` @
`static inline void _z_executor_null(_z_executor_t *executor) {`):

| function | lines | bytes | what it does |
|---|---|---:|---|
| `_z_executor_spawn` | 17-35 | 556 | moves the future into the hash map, pushes its index on the ready deque |
| `_z_executor_get_status` | 37-61 | 226 | the ready deque, else the sleeping queue's head against the clock |
| `_z_executor_get_next_fut` | 63-102 | 797 | pops the head of the sleeping queue when it is due, a ready task first |
| `_z_executor_spin` | 104-148 | 1,329 | runs one future, files it by its answer: ready, sleeping, done, suspended |
| `_z_executor_get_fut_status` | 150-160 | 104 | a handle's state |
| `_z_executor_cancel_fut` | 162-175 | 199 | destroys the future in place; the spin removes the empty entry |
| `_z_executor_resume_suspended_fut` | 177-195 | 173 | |
| `_z_executor_null` | header | 1,170 | the three collections' initialisation |

A cancel from another thread takes the executor's mutex, which its thread holds while a future
runs, so it returns only after that run (`vendor/zenoh-pico/src/runtime/background_executor.c` @
`z_result_t _z_background_executor_inner_cancel_fut(`): the same contract as wz's stop, which joins
a running job. A sleeping future is kept in a priority queue ordered by its wake time
(`vendor/zenoh-pico/src/runtime/executor.c` @
`_z_sleeping_fut_pqueue_push(&executor->_sleeping_tasks, &fut_idx);`), so the next due is the
queue's head and no walk.

The background executor, 3,894, is the thread
(`vendor/zenoh-pico/src/runtime/background_executor.c` @
`z_result_t _z_background_executor_inner_run_forever(_z_background_executor_inner_t *be, size_t thread_idx) {`): `inner_run_forever` 369, the
suspend and resume around each call from another thread (`suspend_and_lock` 263,
`unlock_and_resume` 95, `resume` 263), each call's wrapper (`spawn` 304 and 87,
`cancel_fut` 300, `get_fut_status` 314), the start and stop (182, 253) and the clear (533).

The per-line bytes of these bodies are asked for with the measurement (section 6): the report read
here is by function.

## 3. wz's bodies, read

- The table: `MAX_TICKERS` rows in the session (16 by default), each with its job, its period, its
  due, two flags (running, stopped) and the hold of the column that owns it. No start takes memory.
- `next_due_ms` walks every row for the earliest due; three readers call it: `jobs_due_at`, the
  quiet dues of the threads form and the due list of the form without threads.
- In the threads form, `MoveCount` counts every change of a due, so the hold that lets the session
  go writes the session's due only when the count moved (`LetGoInputs`, `due.tickers`); every
  operation of the table counts. The other forms build `NoMoves` and read the walk at each wait.
- `run_due_tickers`: under one take of the lock, `rearm` finds the job that ran by its id and
  `take_next_due` walks every row for the earliest due one; with no lock held the ended job is
  dropped; under a second take `let_go` walks for its row again. Three walks and two takes for a
  job that ends; two walks and one take for one that goes on.
- `take_all` moves the waiting jobs into a second table one by one and marks the running ones.

## 4. The structure

The table stays: the jobs belong to entities, and the reference keeps them in a table as well. Its
walks and its count go, and its run is the session row's ticker entry (the read lane's L4):

1. **The table keeps its earliest due**, a field every operation writes exactly in the walk it
   makes already: a start and a rearm lower it, a take and a stop write the earliest of the rows
   they walked past, a close writes none. `next_due_ms` is the field; the hold's let-go compares the
   field itself, and `MoveCount`, its trait and its every count go. The two flags and the job's
   `Option` are one state (waiting with its job, running, stopped), so the row pays for the field.
2. **One turn a job**: one out-of-line body of the table, under one take of the lock, puts back the
   job that ran, hands out the row's hold of a job stopped while it ran, and takes the next due one,
   in one walk. The run is the loop of turns, and the session row's ticker entry is its one caller.
3. **The close takes the table whole**: the waiting jobs leave with the table it swaps out, and only
   the running rows are moved back, so no row is pushed one by one.

## 5. The steps

| step | lands | deletes | test that turns red without it |
|---|---|---|---|
| T1 | the earliest due a field of the table, the row's state one value | `PeriodicJobs::next_due_ms`'s walk, `MoveCount`, `DueMoves`, `NoMoves` and the engine's `JobMoves`, `Timing::jobs_due_at`'s read of the walk | a stop of the earliest job moves the due to the next one, and a let-go after a stop writes it; a start under the earliest lowers it |
| T2 | one turn a job | `PeriodicJobs::rearm`, `PeriodicJobs::take_next_due`, `PeriodicJobs::let_go` as walks of their own, the second take of a job that ends | a job stopped while it runs is let go of by the turn that follows, and its stop returns after that; two jobs due at once run in their due order |
| T3 | the close takes the table whole | `PeriodicJobs::take_all`'s push of each row | a close during a run leaves the running job's row for its runner, and its stop returns after the run |

PJ-1 is a diet: each step lands only where none of the four images grows and RAM does not grow.
T1 changes no caller and lands as soon as it is ready. T2 lands after the read lane's L4 (register
row `l3-W1`), whose session row calls the run. Each step keeps the tests of
`wz_session_core::periodic_jobs` and the advanced publisher's and subscriber's tests as they are.

## 6. The targets

| case | today | target | estimate |
|---|---:|---:|---:|
| `pico-api-coop-nostd` | 3,759 | 1,600 to 2,400 | T1 -400 to -700, T2 -600 to -1,000, T3 -300 to -500 |
| `pico-client-coop-nostd`, `pico-peer-coop` | 0 | 0 | none linked |

Each step is measured on the api image after bx defect 626 is mended, with the per-line reading of
the bodies of section 2 and 3 (`_z_executor_|_z_background_executor_` and
`run_due_tickers|take_next_due|rearm|let_go|next_due_ms|take_all|start_ticker|stop_ticker|jobs_due_at`).
The images that build no ticker (`nostd`, `pdef`) stay at 0. RAM: T1 adds the field (8 B), removes
the count (4 B) and folds the two flags into the job's niche; each step holds the session at or
under today's size, read by the size verdict's RAM column.

## 7. The boundary with the read lane

The read lane's L4 owns the session row's ticker entry and its one call of the run; this lane owns
what that call runs and what the entry reads (`PeriodicJobs`, `Session::run_due_tickers`,
`Session::start_ticker`, `Session::stop_ticker`) and deletes no body L4 deletes (`session_turn`,
`tell_found`).
