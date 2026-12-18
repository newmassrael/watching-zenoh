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

## 4. The target, line group by line group

The rule (the coordinator's of 2026-12-18, the same as the GO verdict's): zenoh-pico has no body for
this part, so every byte the part keeps over zenoh-pico's is allowed only as a line group named here,
of one of two kinds, and a group that is neither goes:

- **A, work zenoh-pico does elsewhere**: the same work in another of its bodies, cited. It is kept at
  most at the bytes of zenoh-pico's lines for it; what wz spends past them is form and goes.
- **B, a wz feature zenoh-pico has not**: zenoh-pico's body that lacks it is cited, and the images the
  feature is built in are named.
- **C, form**: the look's choosing and carrying, which no event needs. It goes whole.

Lines are `crates/wz-capi-coop/src/engine/direct.rs` on main `8df67f3d7b` unless named otherwise.
The bytes by group are the line table asked as **M** in 7; until it is read, the row's estimate is
the bound of 2 and this table is the target's shape. A row's image letters are a (api), c (client),
p (peer).

| lines | what they do | kind | zenoh-pico (rooted path @ needle) | images |
|---|---|---|---|---|
| `row_turn` 11566 | a group's row turned by its own turn | A | `src/transport/multicast/read.c` @ `_z_fut_fn_result_t _zp_multicast_read_task_fn(`: a task per transport | a |
| `row_turn` 11573-11580 | the client's look before every step | C | none: the read task reads first (`src/transport/unicast/read.c` @ `if (!_z_unicast_client_read(ztu, curr_peer, &to_read)) {`) | c |
| `row_turn` 11587, `walk` 12445 on, inlined | the step: the link's input read and handed out | A, and not this part's | `src/transport/unicast/read.c` @ `static bool _z_unicast_client_read(` and @ `static z_result_t _z_unicast_process_messages(`: P1's (`RD-1`), where its bytes are to be counted | a c p |
| `walk`'s `wz_owes_answers` lines | the answers a link had no room for kept and sent first | B | none: a reply is sent at once with its query's congestion control, waiting or dropped (`src/net/primitives.c` @ `z_result_t _z_send_reply(`) | a |
| `walk`'s `not(wz_told_at_once)` lines | the declarations a link had no room for written before its input | B | none: a declaration's send waits for the transport's send mutex (`src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock(ztc, true);`), nothing is kept owed | a p |
| `row_turn` 11595-11604 | the test `looks` | C | none | a p |
| `look_input` 13302 | a placing left to the face's place tried again | B | none: a send waits for the transport's send mutex (`src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock(ztc, true);`), and the read places no send's parts | a (`wz_place_waits`) |
| `look_input` 13316 | the open owed to the dial role's life | A as the open's input, B as an open that returns at the dial (`OpenUntil::DialBegun`) | `src/net/session.c` @ `z_result_t _z_open(`, which blocks until the handshake | a c p |
| `look_input` 13319 | the dial a life still owes | B | none: `src/net/session.c` @ `_z_fut_fn_result_t _z_client_reopen_task_fn(` opens at once or waits 1 s | a (`wz_place_waits`) |
| `next_input` 5384 | a group's life told what its group came to | A | `src/transport/multicast/lease.c` @ `_z_fut_fn_result_t _zp_multicast_lease_task_fn(` | a |
| `next_input` 5393, `faces.rs` `read_face` 4823 on | the link's reading: a handshake completed or over, a dial answered, a link made at its dial | A for the end (`src/transport/unicast/read.c`'s failed process), B for the rest: a handshake and a dial read by a read that does not block | `src/transport/unicast/transport.c` @ `static z_result_t _z_unicast_handshake_open(` blocks in the open | a c p |
| `read_face`'s `read_node` (`listen`) | a node two links reached held by one face, the other standing by | B | none: `src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(` adds every peer it is handed | a p |
| `read_face`'s `read_departure` (`connectivity`) | the departure told before a dial again | A | `src/transport/unicast/lease.c` @ `_z_connectivity_peer_disconnected(zs, &disconnected_peer` | none of the three |
| `look` 11708 | the session's lock | A | `src/transport/unicast/lease.c` @ `_z_transport_peer_mutex_lock(&ztu->_common);` in the failed result | a c p |
| `look` 11716-11727 (`wz_face_joins`) | a link that joined the face carried over | B | none | none of the three |
| `look` 11728 | the facts a loss ends | A | `src/transport/unicast/lease.c` @ `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);` and `_z_transport_clear` | a c p |
| `look` 11732-11767 | the input chosen, `moves_link`, `dials`, `books` | C | none | a c p |
| `look` 11775, 11869-11876, 11886, 11895 (client) | the gets timed out, the matching read, the ledger settled, the jobs due | A, moved to E6 | `src/session/query.c` @ `_z_pending_query_process_timeout`, `src/net/filtering.c` @ `_z_write_filter_callback`, the executor's timed tasks | c |
| `look` 11780-11797 | the carry called with the input | A | `src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_failed_result(`: P3's | a c p |
| `look` 11798-11821 | the place read after the carry: a dial the program answered between two steps, the replay owed, the rest of the face, the endpoints besides | A for the replay (`src/net/session.c` @ `if (!_z_network_message_slist_is_empty(s->_declaration_cache)) {`) and the besides (`src/transport/manager.c` @ `_z_fut_fn_result_t _zp_add_peers_task_fn(`); B for the program's answer to a dial (app-driven); the rest is the wait's mark, P1's | as named | a c p |
| `look` 11822-11853 | the life's next due armed, or the session ended | A | the lease task's `_z_fut_fn_result_wake_up_after`; the failed result's `return _z_fut_fn_result_ready();` | a c p |
| `look` 11854-11866 (client) | the replay read again for a look made for the books alone | C | none | c |
| `look` 11877-11884 (`listen`) | the face marked at rest for the wait | P1's, not this part's | none: the read task waits on every peer (`_z_unicast_wait_peer_event`) | a p |
| `look` 11892-11925 | the hand-outs: a lost link's tokens, the gets a loss ended, the answers owed, the faces told | A for the tokens (`src/transport/unicast/lease.c` @ `_z_liveliness_subscription_undeclare_all(zs);`) and the faces told (`_z_connectivity_peer_disconnected`); B for the gets ended with the link that carried them (zenoh-pico ends them at their timeout or at the session's close, `src/session/utils.c` @ `_z_flush_pending_queries(zn);`) and for the answers owed | as named | a c p |
| `look` 11934-11958 | the replay's turn after the lock, the router's hold | A for the replay; the router is in none of the three | `src/net/session.c` @ `ret = _z_send_n_msg(s, n_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL);` in the reopen | a c p |
| `look` 11959-11972 | the open told it is over; what the look came to | A for the open (`_z_open`'s return); C for `Looked` | as named | a c p |

The lines that run where the dial role's look finds its face `Up` or `Held` and dials the
endpoints besides at once (l3-readturn's WP-1a, after `match looked`) are A
(`src/transport/manager.c` @ `_z_fut_fn_result_t _zp_add_peers_task_fn(`) and stay at that edge in `Session::tell`.

**The target in the ultimate structure**: the A groups at the bytes of the zenoh-pico lines each
cites, plus the B groups at their own, plus nothing else: every C group goes, and so does what an A
group spends past its zenoh-pico lines. The step inlined in `row_turn` is P1's and leaves this
part's count; the M reading gives each group its bytes, and the row's estimate is set from them.
The earlier bound (`read-life-by-events.md` 8.4.2, the look's own form 1,563 / 800 / 1,044 and the
sites 100 to 250 / 200 to 550 / 100 to 250 added) is the first two steps' share of that, not the
target.

**Why the read cannot simply carry the life as zenoh-pico's does.** What stays is the carry and the
work it calls (P3), and the structure above already tells it from the line that read the event, as
zenoh-pico's read task calls `_zp_unicast_failed_result` from its failed process. Two things keep
the carry a call under the session's lock rather than lines of the read: a session's read steps
many faces with nothing of the session held (`RD-1`'s pass), while the life's effects write the
session's tables (tokens, gets, the replay, the faces told), which zenoh-pico writes under its
session and peer mutexes too (`_z_session_transport_mutex_lock`, `_z_transport_peer_mutex_lock`);
and wz's open and dials do not block, so a handshake's and a dial's steps arrive by the same read and
are told to the same life, where zenoh-pico's open reads them in a blocking sequence of its own. The
life machine itself, its size against zenoh-pico's failed result and reopen, is P3's and `WW-E`'s.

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
`told`), and `l3-W1`'s steps on its branches (L1 to L3 landed; L5 to L7b) stay its own. Its WP-1a
(`l3-wp1a`) adds to `Session::look`, after `match looked`, the dial of the endpoints besides where
the dial role's face is found `Up` or `Held`: those lines stay at that edge in `Session::tell`. With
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
