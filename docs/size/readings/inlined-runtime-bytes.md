# The language runtime's bytes in wz's areas, by the pattern that writes them

Measured 2026-12-09 at `c2b25db097` (`size_ledger_gate.py --explain --lines '.'`, the cases
`pico-peer-coop` and `pico-client-coop-nostd`), with the two readings that commit and
`e098383e42` add: each area's inlined runtime bytes by module, and each line's runtime bytes as a
row of their own.

## 1. The question

The explain report counts the standard library's code inlined into a wz function in the area of
the function's file. In `pico-peer-coop` that is 28,430 B of the sessions area and 14,136 B of the
driver area, against zenoh-pico's 62 and 372 B. Read as a cause, it would be more than half of each
area's excess. This note reads what those bytes are.

## 2. What the bytes are

| case | wz bytes | inlined runtime bytes | share |
|---|---:|---:|---:|
| `pico-peer-coop` | 248,142 | 69,455 | 28% |
| `pico-client-coop-nostd` | 196,112 | 54,904 | 28% |

By module, `pico-peer-coop` (the client's order is the same):

| module | B | wz lines | lines holding half |
|---|---:|---:|---:|
| `core::option` | 12,786 | 680 | 120 |
| `core::ptr` | 12,039 | 432 | 56 |
| `core::num::uint_macros` | 8,650 | 526 | 87 |
| `core::result` | 7,316 | 283 | 42 |
| `core::mem` | 3,199 | 117 | 14 |
| `core::sync::atomic` | 2,766 | 161 | - |
| `core::slice::index` | 1,889 | 88 | - |

Read at their lines, these are the program's own operations whose line table names a file of
`core`, not code the library adds:

- `core::ptr` and `core::mem` are stores and moves: a value written in place
  (`crates/wz-session-core/src/session_actions.rs`'s field-by-field initializer, 746 B at one line;
  `crates/wz-capi-coop/src/engine/direct.rs`'s face row; `slot_map`'s row), and `Cell::set`,
  which is `mem::replace` (`crates/wz-session-core/src/runtime_cell.rs`'s word cells, 704 B over 55
  bodies). In C the same store is counted at the caller's line.
- `core::option` and `core::result` are the tests and moves of a value that may be absent or
  refused: `?`, `ok_or`, `map_or`, `map_err`. zenoh-pico writes the same test as an
  `if (... == NULL)` or a `z_result_t` compare.
- `core::num::uint_macros` is the arithmetic: `saturating_*`, `checked_*`, `wrapping_*`,
  `div_ceil`.
- `core::sync::atomic` is the loads and stores of the flags a place is held by.

No line holds more than 746 B, and half of each module's bytes are spread over 14 to 120 lines. The
bucket is not a structure: it is how much of wz's own work is spelt with the library's types. The
sessions area of `pico-peer-coop` without it is still 74 KB against zenoh-pico's 30 KB, so the
excess is the amount of work the areas' functions do, not the language.

## 3. The patterns, by the bytes of their lines

Each row is every byte of the lines whose text shows the pattern (the line's own bytes and the
runtime bytes inlined at it), so a row is an upper bound of what removing the pattern frees.

| pattern | peer B | peer lines | client B | client lines |
|---|---:|---:|---:|---:|
| bounded arithmetic (`saturating_*`, `checked_*`, `wrapping_*`) | 10,641 | 473 | 8,472 | 397 |
| an error rewrapped at a boundary (`map_err`) | 3,815 | 81 | 2,817 | 66 |
| atomic flags (`Ordering::`) | 3,309 | 169 | 2,752 | 135 |
| a slice read checked (`get(..)` then `?`, `unwrap_or`) | 1,904 | 55 | 1,650 | 45 |
| time converted between microseconds and milliseconds | 1,682 | 41 | 1,085 | 30 |
| absence turned into an error (`ok_or`) | 1,638 | 51 | 1,163 | 43 |
| a narrowing conversion (`try_from`) | 1,376 | 44 | 1,134 | 38 |

The bounded arithmetic and the checked slice reads are the work plus its bound; the bound is a
compare and a conditional move, a fraction of the row, and it is what keeps the code total (no
panic path is reached from a peer's input). They are not a structure either.

Two rows are structures wz chose and zenoh-pico does not have:

- **Errors rewrapped at each boundary.** A refusal is a type of its layer
  (`PosixNetError`, `Refusal`, `ArenaRefused`, `LinkOpenError`, the doors' codes) and is
  converted at every `?` that crosses into the next layer, its payload moved into the next enum.
  zenoh-pico answers one integer code through every layer
  (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `typedef int8_t z_result_t;`).
- **Two time units.** The session's dues are held in microseconds and the waits, sleeps and the
  scouting window are asked in milliseconds, so each place that hands a due to a wait divides it
  (`div_ceil(1000)` at 41 lines). zenoh-pico keeps the transport's times in milliseconds
  (`vendor/zenoh-pico/include/zenoh-pico/system/common/platform.h` @
  `unsigned long z_clock_elapsed_ms(z_clock_t *time);`).

## 4. Steps

Each step is its own commit, measured against its parent with `scripts/size-verdict.sh` and
reverted when no image falls.

| step | change | deletes | upper bound (peer / client) |
|---|---|---|---:|
| R1 | One unit for the driver's waits: a wait, a sleep and the link's wait carry microseconds, and the one conversion to the operating system's milliseconds is at the call that waits (`poll_on`, `sleep_ms`) | the divisions at the sites that hand a due to a wait | 1,682 / 1,085 |
| R2 | A refusal crosses a layer as the code the door answers, where the layer below has no other reader of its kind | the `map_err` conversions whose kind no caller reads | 3,815 / 2,817 |

The upper bounds hold the lines whole; what a step frees is the division or the conversion, not the
line, and is read only by measuring it.

## 5. What this note does not take

- The bounded arithmetic, the checked reads and the stores: they are the work.
- The compiler's options. Both sides are built at the same level (wz's `ship` profile at
  `opt-level = 3` with fat LTO, zenoh-pico's CMake `Release` at `-O3`), so the ratio is like for
  like. Building the code that runs once a session (the open, the configuration, the locator
  grammar) for size, as `wz-auth` and `wz-app-schema` already are, is a profile decision with its
  own measured pair (both sides at `-Os` / `opt-level = "s"`); it is proposed, not taken here.
- LK3 and the E-lane's T2-3 and T2-4, read at the same commit: `StreamFlow::receive`'s 2,663 B lie
  at no line above 90 B and are the pooled buffer, the handshake sieve, the ws link and the forms of
  the receive buffer, work zenoh-pico does not do; `LinkSupervisor`'s 4,785 B are its methods
  inlined into 30 bodies, which moving the layer does not remove (`docs/design/read-turn-over-due-rows.md` section 2.2).

## 6. The steps, read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build.

**R1.** The links' wait is asked in milliseconds (`wz_runtime_coop::faces::LinkWaits::wait` and
`wait_ready`, `timeout_ms: u32`; `IdleWait::Input`'s `ms`), while every due the read waits for is
on the session's clock in microseconds (`wz_session_core::session_timers`). So each place that hands
a due to a wait divides it: the engine's wait bounds (`crates/wz-capi-coop/src/engine.rs`, six
`div_ceil(1000)` sites: the faces' due, the session's due, the timers' bound, a sleep), the kept
wait (`engine/direct.rs` @ `fn kept_wait_ms`), a room's wait (`engine/room_wait.rs`), the life's
look (`crates/wz-session-core/src/link_life.rs`); and the operating system's wait then reads the
milliseconds back where it takes microseconds or a `timespec`. The structure: the wait is asked in
microseconds from the due to the one call that waits, which makes the one conversion to the
system's unit (`poll`'s milliseconds in `crates/wz-runtime-posix/src/net.rs` @ `fn poll_on`, the
Zephyr and Windows waits, the stand-ins of the tests); a program's bound in milliseconds
(`step_once(most_ms)`) is converted once where it enters.

| step | change | test, red when | estimate (api) |
|---|---|---|---|
| R1a | `LinkWaits::wait` and `wait_ready` and `IdleWait` carry microseconds; each implementor converts once at its system call | a wait handed 1,500 µs asks its system for 2 ms and one handed 999 µs for 1 ms, never 0 (red when the conversion rounds down: a due under a millisecond would be polled at once, again and again); the implementors' tests restated in microseconds | 0 to 1,682 (the lines whole, section 3) |
| R1b | the engine's and the life's bounds handed on in microseconds: the `div_ceil(1000)` sites of the read path go, and the session's own due word with them (`SessionDue`'s milliseconds and their conversion back, S1-4b, section 7.1 of `docs/size/steps/s1-link-life-owner.md`) | `a_message_reads_no_clock` and the wait tests of `wz-capi-coop` unchanged; a test that the wait the read asks equals the earliest due in microseconds (red when a bound is rounded to a millisecond on the way) | as R1a, the two together |

**R2.** A refusal is a type of its layer and is converted at each `?` that crosses into the next
(section 3). The step is taken where the layer below has no reader of its kind but the conversion:
read crate by crate (`map_err` sites whose target's variant no caller matches), starting where the
reading put the most (`PosixNetError` into `LinkOpenError` into the engine's `OpenError` into the
door's code), each crate's conversions one commit.

| step | change | test, red when | estimate (api) |
|---|---|---|---|
| R2a | the link layer's refusals answer the door's code where no caller reads their kind | the open's refusal tests read the same code at the door (red when a kind a caller read is folded away: that caller's test) | 0 to 1,500 |
| R2b | the engine's and the doors' conversions that rewrap a refusal no caller reads | as R2a | 0 to 2,315 |

Order: S1-4 (`docs/size/steps/s1-link-life-owner.md`), then R1, since both write the read's
wait; R2 after R1.

State: R1a is on branch `sz-dleft-1210`. `LinkWaits::wait`, `wait_ready` and `IdleWait` carry
microseconds; POSIX, Zephyr and Windows convert once in their wait (`session_drive::wait_ms`,
rounded up), and so do the engine's sleep (`sleep_us`) and the program's driven wait. Its red test
is `faces::tests::a_reads_sleep_ends_at_the_faces_time_to_the_microsecond`: a backoff 3,500 us
away slept `3` ms before. R1b's first part is on the branch too: the engine's own bounds
(`Timing::idle_wait`, `Dues`, `wait_until`, `group_receive_most_us`, `wake_beside`, `left_us`)
and the direct read's (`read_direct`, the kept set, the driven wait) carry microseconds. A
program's step bound converts once where the step enters (`step_bound_us`); what goes back to
the program (`StepReport::next_due_ms`, the driven wait) converts once on the way out. The three
`div_ceil(1000)` of `Timing::dues` are gone. Its red test is
`tests::get::a_reads_wait_ends_at_a_gets_deadline_to_the_microsecond`: a read 300 us off a
millisecond waited `51000` us for a get due in `50700` (form `query,queryable`). R1b's
second part, the session's own due word in microseconds, is S1-4b
(section 7.1 of `docs/size/steps/s1-link-life-owner.md`), on the branch too: R1 is whole there.
