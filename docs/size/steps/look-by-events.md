# The look told by its events: the read's part P2 (RD-1-P2)

Status: designed 2026-12-18, lane `ol6a-1218`, split from `RD-1` by the coordinator's ruling of
that day (`RD-1` keeps P1, P3 and P4 with lane `unit-receive`). The part's earlier readings are
`docs/design/read-life-by-events.md` 8.4.1 and 8.4.2; this note reads it again on the explain
reports of main `e05fe3eebb` (zenoh-pico pin `6a881c21dad1`), bytes api / client / peer
(`pico-api-coop-nostd`, `pico-client-coop-nostd`, `pico-peer-coop`), a body's bytes its symbol's
summed over the areas **L**. **R** is read from the code; **M** is a measurement asked in 7.
Nothing here was measured by this lane.

## 1. zenoh-pico's same work, by line

zenoh-pico has no look. A link's life is told where the event is read, by a line of the task that
reads it, and the life's effects are the body that line calls:

| function (rooted path @ needle) | the lines that tell the life | api | client | peer |
|---|---|---:|---:|---:|
| `src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(` | `if (_z_unicast_process_messages(ztu, curr_peer, to_read) != _Z_RES_OK) {` and the return of `_zp_unicast_failed_result` after it: the loss told by the read that failed | 49 | 49 | 49 |
| `src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(` | `if (curr_peer->common._received) {` (17) and the call of `_zp_unicast_failed_result` (13): the expiry told by the lease's own time | 30 | 30 | 30 |
| `src/transport/unicast/transport.c` @ `static z_result_t _z_unicast_handshake_open(` | the open's steps, read by the open that blocks for them: no life is asked what it owes | in the open | in the open | in the open |

The whole symbols (`_zp_unicast_read_task_fn` 1,627 / 252 / 1,432, `_zp_unicast_lease_task_fn`
673 / 237 / 484 **L**) are P1's and P3's in `RD-1`; the part has 79 B of lines in them and no body.

## 2. wz's bodies of the part now

| body | api | client | peer | what its lines do **R** |
|---|---:|---:|---:|---|
| `Session::look` | 1,787 | 1,433 | 2,419 | the lock; the facts a loss ends; the input chosen (`look_input`); whether the life moves; the carry's call (`SessionState::look`, P3); the place read after it, the life's next due; in the client the session's bookkeeping (`books`: gets timed out, matching, the ledger settled, the jobs due) and the replay read again where only the books were owed; the let-go's hand-outs |
| `Session::look_input` | 1,689 | in `look` | in `look` | the choice: a placing left, the open owed, a dial owed, else the link's reading (`DirectFace::next_input`) |
| `Session::row_turn` | 1,306 | 857 | 1,070 | in the client a look before every step and again after a step that moved; elsewhere the step, then the test whether to look (`looks`) |
| sum | 4,782 | 2,290 | 3,489 | |

By line (M1 of `read-life-by-events.md` 8.4.2, `a1bca3395f`), the lines that are the look's own
form, choosing apart from the event: `look` 701 / 598 / 894, `look_input` 712 / - / -,
`row_turn`'s test 150 / 202 / 150, at most 1,563 / 800 / 1,044. The rest of the part is work that
moves with its event and stays: the carry's call, the place read after it, the life's next due, the
dial a life owes, the facts a loss ends, the hand-outs.

The client's look is the one the most over: it is made before every step whatever the link brought,
because the client's session has no entry of its own and its bookkeeping rides on the look. The api
and the peer serve the same bookkeeping in `Session::serve_session` (P4); the client's `books`
branch is a second copy of its ledger arm.

## 3. The structure

One body tells a face's life, `Session::tell`: under the lock, the facts a loss ends, the carry
called with the input it is handed, the place read after it, the life's next due, and the hand-outs
once the lock is let go of. It chooses nothing. Each event calls it with its input where the event
is read:

| event | read today | told in the structure |
|---|---|---|
| E1 a step that ended the pump or moved the link's session | `walk` answers `moved`; `row_turn` looks; `look_input` falls through to `next_input` | `row_turn`, after the step, with the link's reading (`DirectFace::next_input`) |
| E2 the life's own time | `row_turn`'s test `now_us >= face.read.due.life_us()` | the same reading, the row's life entry come at the pass's reading |
| E3 the open owed | `look_input`: `!dial_opened` and the life `Idle` | `open_links`, which owes it, tells the dial role's face `LinkInput::Open` |
| E4 a placing left (`wz_place_waits`) | `look_input`: `face.left.take_placing()` | `row_turn` on the row's mark, with `begin_handshake`'s answer |
| E5 a dial owed (`wz_place_waits`) | `look_input`: `dial_left` | `row_turn` on the life's owed dial, with `dial_left`'s answer |
| E6 the client's bookkeeping | the `books` branch of every look | the pass's own entry in the client: the clock read once under the lock, the ledger's arm of `serve_session` (one body, `Session::serve_ledger`, called by both), the jobs due |

So `row_turn` is one form in every build: the step first, the life told after it. The client's
look before the step goes, and with it the second copy of the ledger's arm and the replay read again
for a look made for the books alone. `look_input` goes: its five arms are the five sites above.

## 4. The target

By 2 **L** and **R**, api / client / peer:

| | api | client | peer |
|---|---:|---:|---:|
| the part now **L** | 4,782 | 2,290 | 3,489 |
| (a) the look's own form deleted, at most **R** | 1,563 | 800 | 1,044 |
| (b) added: the sites' calls, 20 to 50 B each over five sites; in the client the pass's entry **R** | 100 to 250 | 200 to 550 | 100 to 250 |
| **after** | 3,319 to 3,469 | 1,690 to 2,040 | 2,545 to 2,695 |
| **taken back** | 1,313 to 1,463 | 250 to 600 | 794 to 944 |

What stays is `Session::tell`, the work each event makes, over zenoh-pico's 79 B of lines because
zenoh-pico's carry is its failed result and reopen (P3's, `RD-1`). The read whole is `RD-1`'s
target, which counts this part's after as its P2.

## 5. What it deletes

`Session::look_input` (its five arms become the sites of 3); `Session::look` as a body that chooses
(it becomes `Session::tell`, which is handed its input); `row_turn`'s client form (the look before
the step, the `(now_us, now_ms, looked)` it carries) and its test `looks`; the client's `books`
branch, its `!moves_link` read of the replay and its `moves_link` test; `Looked::At`'s client
fields `now_ms` and `jobs_due_ms` and `RowsWalked::jobs_due_ms`, the pass's entry giving them;
`l3-W1`'s rows still on main: `Session::look`, `Session::look_input`, `DirectFace::next_input`
as a choice (its reading stays, called by E1 and E2), `Session::tell_found` where W2 leaves it.

## 6. The boundaries

With l3-readturn: this part takes `Session::look`, `look_input`, `DirectFace::next_input` and
`row_turn`'s test; l3-readturn keeps every body that builds, holds or hands in the pass's wait
(`link_wait`, `seat_wait`, the seat, `FoundPorts`, `end_wait`, `session_turn`'s `back` and
`told`), and `l3-W1`'s steps on its branches (L1 to L3 landed; L5 to L7b) stay its own. With
`RD-1` (unit-receive): P4 keeps `session_turn` and `serve_session`; the ledger's arm both forms
call (`serve_ledger`) is the body P4's ledger entry calls, written once here and kept there.

## 7. The steps, and the measurement asked for

1. The client's form (no `listen`, no `group`): `row_turn` one form, the pass's entry (E6),
   `look` without `books`. Measured against its merge base in the four images (**M**); it is the
   spike of `read-life-by-events.md` 8.5, and it lands where it reads at most 0 in every image
   with no RAM grown. Where it grows the client, the part is closed with what it is (2).
2. `look_input` folded: E3 told by `open_links`, E4 and E5 by `row_turn`'s marks, E1 and E2 with
   the link's reading; `Session::look` becomes `Session::tell`.
3. With P1 (W2): the life's entry read in the pass's walk, `row_turn`'s test gone.

**M**, the explain reading with `--bodies` of the three cases after step 1 and after step 2:
wz `Session<.*>::(look|tell|look_input|row_turn|serve_ledger|pass_books)$|DirectFace<.*>::next_input`.
