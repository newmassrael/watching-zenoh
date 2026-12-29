# The locks of a put and a get whose program steps its sessions, against zenoh-pico's

Kind: structural replacement `program-step-locks`, steps ML-1 to ML-4. Lane: `mt-put-locks-1221`.
Register rows: `deploy/size-steps/register/ML-1.toml` to `ML-3.toml`, `ML-4a.toml` and `ML-4b.toml`.

The form is the one the C library offers a program that drives its sessions: `app-transport`,
`time-base`, `session-step`, `config-drive`, `multi-thread`, a session's links the program's
streams, every session stepped by the program on its own thread with a timeout of 0, the time
told by the program (`zext_time_base_advanced`) once a pass. `docs/size/steps/put-locks.md` reads
the form with a read task of the library's; its section 1.3 reads this one off the code and counts
nothing. This note counts it. The target is 8 holds or fewer for a put, and a get at or near
zenoh-pico's count.

## 1. The count

`crates/wz-capi-pico/tests/it/files/lock_holds.rs` counts every release of a hold of the host's
lock (`wz_host_sync::RawLock`, through the `count-takes` feature) on the one thread that runs both
sessions, with the site each was let go at:

- a put: the sending session's share, 8 puts, its steps until the other session's subscriber has
  the sample (`a_put_costs_its_sender_no_more_holds_than_it_did`, `MOST_PER_PUT`);
- a get: both sessions, 8 gets of a queryable of the other session, each until its final
  (`a_get_costs_its_sessions_no_more_holds_than_it_did`, `MOST_PER_GET`).

Every wait is a count of turns, so the count is the same on every run. Measured at
`mt-put-locks-1221` on main `93b47b5844`, in three forms: D (the defaults and the five features
above), and the two legs of `scripts/lib/nondefault_test_legs.toml` that build the file with the
most features (`80ccec16`, A) and with none of the defaults (`a33780ce`, B):

| | D | A | B |
|---|---:|---:|---:|
| holds a put, the sender's | 16 | 16 | 16 |
| holds a get, both sessions' | 67 | 66 | 67 |

The three forms leave out `session-counts` (`zext_session_get_counts`), which brings the session
core's `transport-stats`. A build with it counted 51 a get and 6 a put where the bounds of the test
were 46 and 8, as each send, each receipt and each batch took the stats' lock whether or not the
runtime kept any: it now takes none where nothing is kept. Counted after that, a get and a put: 43
and 4 in the widest form (`session-counts` in or out), 29 and 3 in A, 34 and 4 in B, which are what
the bounds hold. The widest form's holds beyond B's are mostly the session's facts read by a send:
the link's QoS (6) and its key form (4).

The comparison lane's cost harness counts more (put 24 against 12, query 84 against 52 on the
scoreboard of `c961f33eae`): it adds the link settings' lease reads, which the drive lane turns
into a word and this note leaves out, and the harness's own.

## 2. A put, site by site (form D)

| | site, where it lets go | lock | a put | zenoh-pico | whose |
|---|---|---|---:|---|---|
| P1 | `Session::send_by_passes` (engine.rs) | the session's send lock | 1 | `_mutex_tx` 1 | kept: the one send lock |
| P2 | `SiteSend::drop` / `let_go_called` (wz-runtime-coop faces.rs) | the face's place | 1 | `_mutex_peer` 1 | `put-locks.md` PL-4 |
| P3 | `try_with_own` through `try_with_conduit` (transport_tx.rs) | the conduit's | 1 | none: under `_mutex_tx` | kept in `reader-never-waits` (`put-locks.md` section 7) |
| P4 | `AppTransport::send_once`, the gate | the transport's table | 1 | none | **ML-3** |
| P5 | `AppTransport::held_then_performed`, the send's answer | the transport's table | 1 | none | **ML-3** |
| P6 | `app_link::looked` through `AppTransport::waits_are_looks` | the transport's table | 1 | none | **ML-1** |
| P7 | `Port::asked_when_ready` through `waits_are_looks` | the transport's table | 1 | none | **ML-1**; rest-1 deletes the ask |
| P8 | `Port::accept` (app_link.rs) | the transport's table | 1 | none | rest-1 |
| P9 | `Found::pending` (app_link.rs) | the transport's table | 1 | none | rest-3 |
| P10 | `LiveCore::drop` in `session_turn` (direct.rs) | the session's lock | 1 | none | rest-1 |
| P11 | `LiveCore::drop` in `accept_links` | the session's lock | 1 | none | rest-1 |
| P12 | `LiveCore::drop` in `seat_wait` | the session's lock | 1 | none | rest-2 |
| P13 | `walk_rows`, the row's read slot (`seat_slot`) | the row's slot | 1 | `_mutex_peer` at a read, not a put | `put-locks.md` R1, drive lane |
| P14 | `WakeSection::enter` (wz-node-time time_base.rs) | the wake section's state | 1 | none | **ML-2** |
| P15 | `TimeBase::wake`, `locked(&self.sleepers)` | the sleepers' | 1 | none | **ML-2** |
| P16 | `InWake::drop` | the wake section's state | 1 | none | **ML-2** |

Form A writes the put by `put_prepared` (put.rs) where D does by `send_by_passes`, and lets its place
go by `SiteSend::drop`; form B has no `Found::pending` and two place releases. Each is 16.

zenoh-pico's put in a peer: `_z_send_n_msg` takes the peer list
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_peer_mutex_lock(ztc);`) and the
transmit lock inside it (`vendor/zenoh-pico/src/transport/common/tx.c` @
`_z_transport_tx_send_n_msg(`): **2**. Its read of a link with nothing on it takes none
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(`), and it reads the
time with no lock (`vendor/zenoh-pico/src/net/primitives.c` @ `pq->_start_time = z_clock_now();`).

So a put is two kinds of hold: the ones of the operation (P1 to P5: 5, zenoh-pico's 2), and the ones
of the step around it (P6 to P16: 11, zenoh-pico's 0).

## 3. A get, site by site (form D, both sessions)

| group | sites | a get | zenoh-pico | whose |
|---|---|---:|---|---|
| the transport's table, sends | `send_once` gate 3, its answer (`held_then_performed`) 3: the Request, the reply, the Final | 6 | none | **ML-3** |
| the transport's table, hand-ins | `held_then_performed` of `received`: the program hands in the three | 3 | none | **ML-3** |
| the transport's table, reads | `AppStreamSocket::try_read` 2 | 2 | none | **ML-3** |
| the transport's table, looks | `waits_are_looks` 6, `Found::pending` 4, `Port::accept` 2 | 12 | none | ML-1 (6, of which rest-1 deletes the ports'), rest-1, rest-3 |
| the session's lock, the step | `seat_wait` 4, `session_turn` 2, `accept_links` 2 | 8 | none | rest-1, rest-2 |
| the session's lock, the get | `decided`, `hand_reply`, `retire_gets_by` 2, `hand_query`, `has_transport`, `PlaceSession::read`, `live_on_link` and its send lock | 9 | `_mutex_inner` 4 | `session-holds.md` (lane `one-owner`) |
| the query plane | `arrive`, `answering`, `reply_query`, `reply_behind_owed`, `keep_final`, `write_owed` 3 | 8 | none: `_mutex_inner` above | **ML-4** |
| the sends | send lock 1 (`send_by_passes`), conduit 3 (`try_with_own`), places 3, `send_owed_at` 1, `ReachEngine::reach` 1 | 9 | `_mutex_peer` and `_mutex_tx`, 3 each | kept, PL-4 |
| rows | `walk_rows` 4 | 4 | none | R1, drive lane |
| the time told | `TimeBase::wake` 3, twice | 6 | none | **ML-2** |

67 in all. Form A's 66 differ in the query's path alone (`run_peer_queryable`, `write_at_query_place`).

zenoh-pico's get round trip, both sessions, peer mode, read in its source:

| | where | lock |
|---|---|---|
| 1 | the peers counted for the finals (`vendor/zenoh-pico/src/transport/transport.c` @ `size_t _z_transport_get_peers_count(_z_transport_t *zt)`) | `_mutex_peer` |
| 2 | the pending query registered (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`) | `_mutex_inner` |
| 3, 4 | the Request sent | `_mutex_peer`, `_mutex_tx` |
| 5 | the queryables found (`vendor/zenoh-pico/src/session/queryable.c` @ `static z_result_t _z_session_queryable_get_infos(`) | `_mutex_inner` |
| 6, 7 | the reply sent | `_mutex_peer`, `_mutex_tx` |
| 8, 9 | the Final sent at the query's drop | `_mutex_peer`, `_mutex_tx` |
| 10 | the reply handed (`vendor/zenoh-pico/src/session/query.c` @ `static z_result_t _z_trigger_query_reply_partial_inner(`) | `_mutex_inner` |
| 11 | the Final handed (`vendor/zenoh-pico/src/session/query.c` @ `z_result_t _z_trigger_query_reply_final(_z_session_t *zn, _z_zint_t id)`) | `_mutex_inner` |

**11.** zenoh-pico holds a query's Final back behind its replies by answering in its read task
before the query is dropped, so it keeps no table of the Finals owed.

## 4. The steps of this lane

### 4.1 ML-1: whether the transport is bound, read with no lock

`AppTransport::waits_are_looks` and `in_program_call` read `AppLinkTable::is_bound` under the
table's lock, and `may_call` reads `AppLinkTable::may_call` there, at every look of every step. What
they read is one word, the drive thread's, written at a session's open and close alone
(`bind_drive`, `release_drive`). The word moves out of the table into the transport, an
`AtomicUsize` written in the hold that counts the binders and read with no hold anywhere; the
table keeps the count alone. A reader that acts on what it read acts after the hold either way, so
a read of the word with no hold sees what a read under the hold saw.

Deletes: `AppLinkTable::drive`, `is_bound`, `may_call` and the hold of each of their readers in
`AppTransport`. Target: a put 16 to 14 (P6, P7), a get 67 to 61.

The word is each link's own since one transport carries sessions of either drive: a look reads
which its session is where its links are made, and `in_program_call` reads the count of calls
under way before it takes the table.

### 4.2 ML-2: the time told takes the sleepers' lock once

`TimeBase::wake` enters a section (a mutex and a condvar: who wakes, how deep), takes the sleepers
under their own lock, wakes the batch with neither held and leaves the section: three holds at
every time told. The section's state is one word, the waking thread's and its depth, taken by an
exchange and left by a store, the condvar waited on only by a thread that found it taken, as the
host's lock is. The sleepers' lock stays: its lists are what it guards.

Deletes: `Waking`'s mutex. Target: the time told 3 to 1; a put 14 to 12, a get 61 to 57.

### 4.3 ML-3: a send of the session takes the table once (withdrawn)

A send takes the table twice (the gate: may it call, is the link open and idle, mark it sending;
the answer: what the program took, the wakes it leaves). zenoh-pico's link is the socket, written
under `_mutex_tx` alone. Read against the code, the one shape that takes neither hold keeps each
row's send in a word the sender reaches with no lock: OPEN (the link open, no call of the program's
out, nothing due) and OUT (a send let through by the word), the gate an exchange OPEN to OUT, a
whole `Wrote` an exchange back, and every hold of the table that moves the row's state, its dues or
its calls out (`Link::drive`, `Link::note_read`, `HeldTable::event`, `begin_send`,
`send_answered`, `release`) taking the bits back first, an OUT read as a call out.

It is not taken, for what it costs against the finished replacement's terms:

- The table's gate and answer stay beside it: a link's first send, a link that was blocked, a row
  of the heap and a run with no room in its word go the table's way. Two paths for one send.
- The word has no room in the run's head: `ReadyWord` holds a bit for each of 32 rows, and the
  head is 40 bytes on a 64-bit target (`the_ready_word_takes_no_memory_of_its_own`). A word of its
  own adds 8 bytes to each session's lent storage; folding the send bits into the ready word gives
  3 bits a row to a run of 10 rows or fewer, and none to a longer run.
- The sender has no way to its run: the link's holder (`Held`, `wz-runtime-coop` app_link.rs)
  keeps the transport, the handle and the wake, and the run's word is the session's
  (`AppWaits::ready`). Reaching it adds a pointer, 8 bytes, to every link's holder.

The put reaches 8 or fewer without it: ML-1, ML-2 and ML-4 here, the lease read that takes the link
settings' lock five times a put turned into a word (the drive lane), and rest-1 to rest-3.

### 4.4 ML-4: a query's Final, one hold of the plane for each change of its row

The plane's eight holds a get are the reads and writes of the query's row in `FinalHolds`, each in a
hold of its own: `arrive` and `answering` at the arrival, `reply_query` and `reply_behind_owed`'s
`is_short` at the reply, `keep_final` at the callback's end, and `write_owed`'s `owed_at`,
`is_short` and `final_left` with the next `owed_at` at the Final's write.

- **ML-4a**, the Final's write: `owed_at` and `is_short` read the same row one hold after the other,
  with nothing between them another thread is waited for. `FinalHolds::owed_at_short` reads both in
  one, and the hold that lets a Final go reads the next one so. The write takes 2 holds, not 3.
- **ML-4b**, the arrival: `answering` writes the query's QoS and the replies it accepts into the row
  `arrive` took, after the walk and before the calls. Both are known as the Request is read (the
  face's reading of reply keys and the selector's parameters), so the session core takes a query
  with them (`Arrival::asked`, `RequestFinals::arrive_asked`, provided as `arrive`), and the
  engine's keeper writes them in the hold that takes the row. 2 holds to 1. The session's own get
  keeps its `answering`: it has no arrival.
- The reply's two stay. `reply_behind_owed` reads the shortness again as it writes the reply: read
  with `answer_of` instead, a loss marked between the two would let a reply past it, which
  `4978fcca67` closed.

Deletes: `write_owed`'s read of `is_short` in a hold of its own (4a), `answering`'s hold (4b).
Target: the plane 8 to 6; a get 57 to 55.

## 5. Where the count goes

| | a put | a get |
|---|---:|---:|
| now | 16 | 67 |
| ML-1 | 14 | 61 |
| ML-2 | 12 | 57 |
| ML-4a (measured) | 12 | 56 |
| ML-4b | 12 | 55 |
| with the drive lane's rest-1 to rest-3 (P8 to P12; a get's looks and step holds, 14 at most) | **7** | 41 or more |
| with PL-4 | 6 | not read |

A put reaches the target of 8 once the drive lane's steps and ML-1, ML-2 and ML-4 are in, whichever order:
each step deletes its own holds. Each step lowers `MOST_PER_PUT` and `MOST_PER_GET` to what it
measures, in its own commit. What stays of a put is its send (the send lock, the place, the
conduit), the program's table at the send (ML-3, withdrawn), the row's slot and the time told: 7,
against zenoh-pico's 2 and its socket.

## 6. Bytes and RAM

ML-1 moves one word from the table to the transport and deletes three bodies' holds. ML-2 replaces
a mutex with a word. ML-3 is withdrawn for its bytes and its second path (section 4.3). ML-4
deletes holds and one body. Each step's bytes are measured with it and written in
its row.

## 7. The other lanes

- The drive lane (`one-drive-1220`, `docs/design/step-at-rest.md`) owns P7 to P12 and the lease
  reads of the link settings; this note counts them and builds none.
- `heap-e234-1221` lays the transport and the time base in the program's storage, in the files ML-1
  and ML-2 change: whichever lands second merges the other.
- `session-holds.md` owns the session's holds of a get, `put-locks.md` the place (PL-4) and the
  conduit in `reader-never-waits`.

## 8. A get against zenoh-pico's, phase by phase (at ML-4b)

Counted at `fd37f8d942` in form D: 55 holds a get, both sessions (form A 54: the query's path alone,
section 3). Every site is the release the count names; a group's sites are listed with their counts.
zenoh-pico's are its get round trip in peer mode (section 3), 11.

| phase | zenoh-pico, its locks | n | wz, its holds | m | the wz bodies that hold more, and whose |
|---|---|---:|---|---:|---|
| the get issued | the peers counted (`_mutex_peer`), the pending query registered (`_mutex_inner`) | 2 | `decided` 1, `has_transport` 1, `live_on_link` 2 (the session's lock and the link's send under it, `planned_told`), `ReachEngine::reach` 1 (the door's reach of its engine) | 5 | `has_transport` is a read of whether a transport stands; `live_on_link`'s second hold and `reach` are holds zenoh-pico's issue has none of: `session-holds.md` (lane `one-owner`) |
| three sends: the Request, the reply, the Final | each its peer and its transmit lock (`_mutex_peer`, `_mutex_tx`) | 6 | the send lock 2 (`send_by_passes`, `send_owed_at`), the place 3, the conduit 3 (`try_with_own`), the program's table 6 (`send_once`'s gate 3 and its answer 3) | 14 | the conduit's 3: `put-locks.md` (`reader-never-waits`); the table's 6 are the program's transport's, which zenoh-pico's socket link has no counterpart of, and stay (ML-3 withdrawn, section 4.3) |
| three arrivals handed in by the program | none: its read task reads the socket | 0 | `AppTransport::received` 3 (`held_then_performed`) | 3 | the program's transport's: the bytes are queued in the table for the session's read, and stay |
| the answerer: the query handed and answered | the queryables found (`_mutex_inner`); the reply and the Final take only their sends | 1 | `hand_query` 1, `PlaceSession::read` 1; the query plane 6: `arrive_asked` 1, `reply_query` 1, `reply_behind_owed` 1, `keep_final` 1, `write_owed` 2 | 8 | `hand_query` is zenoh-pico's 1. The plane's 6: **ML-5** below. `PlaceSession::read`: `session-holds.md` |
| the querier: the reply and the Final handed | the reply handed, the Final handed (`_mutex_inner`) | 2 | `hand_reply` 1, `retire_gets_by` 2 | 3 | `retire_gets_by`'s second hold: `session-holds.md` |
| the steps around them | none: a read task blocked on its socket, the time read with no lock | 0 | the session's step: `seat_wait` 4, `session_turn` 2, `accept_links` 2; the table's looks: `Found::pending` 4, `Port::accept` 2; the sessions' reads of the table, `try_read` 2; the rows' slots, `walk_rows` 4; the time told, `TimeBase::wake` 2 | 22 | rest-1 to rest-3 of the drive lane (14); `walk_rows` (R1, the drive lane); `try_read` the program's transport's; the time's: ML-6 below |
| all | | **11** | | **55** | |

What a get keeps once every row above lands: zenoh-pico's 11, the program's transport's 11 (sends 6,
arrivals 3, reads 2), the conduit's 3 until `reader-never-waits` and the rows' slots 4: 29 of the
55, and 18 or fewer where the session's links are sockets, which keep no table.

### 8.1 ML-5: the query's row reached by its handle, its holds and marks a word

zenoh-pico keeps no table of the queries a session answers: a query is a counted object
(`vendor/zenoh-pico/include/zenoh-pico/session/session.h` @ `typedef struct _z_query_rc_t _z_query_rc_t;`),
its replies written through it with no lock of the session, and its Final sent once the query is
let go of (`vendor/zenoh-pico/src/net/query.c` @ `z_result_t _z_query_send_reply_final(_z_query_t *q) {`). wz keeps each in a row of `FinalHolds`, in a table whose rows move
as one is taken out (`BoundedVec`), so every reach of a row is a look-up by link generation and
request id under the plane's lock: the reply's read of what it is built from (`answer_of`), its read
of a loss (`is_short`), a keep (`keep_final`), and the Final's write.

The structure: a row stays where it was taken until its Final left (a free list over the table's
storage, as the program's transport keeps its rows, section 4.3's `Rows`); the handle a reply and a
keep are made by (`QueryRow`) names its slot and the row's generation; the row's holds, keeps and
marks are one atomic word, and what a reply is built from (accept, QoS, place) is written once at
the arrival and read with no lock after the word's generation is checked. The plane's lock stays
for what changes the table: a row taken (`arrive_asked`) and a Final's row let go of
(`write_owed`).

Deletes: the look-ups by generation and request id (`FinalHolds::at`, `row`, `answer_of`'s), the
holds of `reply_query`, `reply_behind_owed` and `keep_final`, and `write_owed`'s read of the
next Final (the word says which rows owe one). Target: the plane 6 to 2; a get 55 to 51. The
cost to be read before it is built: the word takes the 4 bytes of `holds`, `keeps` and `marks`,
so no row grows by it; the free list's index is 2 bytes a row, which the row's padding takes or the
row grows by.

ML-5a, the first step: a reply reads whether its query fell short in the hold that reads what it is
built from (`answer_of`, whose `RowAnswer::short` every form now has), and a write of it on a later
pass reads it again; `reply_behind_owed`'s own hold goes. A loss between the two reads of one
reply is another thread's, which no order puts before the reply. Measured: a get 53 to 52 (51 in
A).

The rest of ML-5 is not taken now. A reply's read of its row with no lock needs the row to stay
where it was taken, and the table is a `BoundedVec` whose storage grows on use where the session
takes its memory on use (`wz_on_use`): there the rows move as it grows, so that form would keep
its hold beside the lock-free read of the forms whose rows are fixed, two bodies of one read. (That
form has since been deleted, `docs/size/steps/tables-at-open.md` step 2, so this first reason is gone.) The
first read of `write_owed` cannot be handed in from `keep_final` either: `write_owed` is the one
writer of its place under the place's send place, and a Final read outside it may have left by
the time it is sent.

### 8.2 ML-6: the watches walked in the section a word wakes in

`zext_time_base_advanced` took the lock of the time base's waits and watches (`TimeBase::wake`,
`take_due`) at every advance, once a pass of the program: 2 holds a get, 1 a put, in this count; 6
a get in the comparison harness's (section 8.3), where a pump thread of the harness's tells the time
as well. zenoh-pico reads the time with no lock. Every session on a time base links a watch for as
long as it stands (`TimeBaseLinkClock::watch_moves`, `crates/wz-capi-coop/src/time_base.rs`), so
a word that skips the lock only where no watch is linked saves nothing in the form; and every word
already enters the time base's section (`WakeSection`, a word since ML-2), one thread at a time,
which a watch's drop passes through so no thread wakes a clone of its waker after the drop.

The structure: the list of watches is read and written inside that section, and no longer under
the lock, which keeps the waits alone; the count of the waits linked and the count of the words
begun are one atomic word, raised by a word and by a wait's link in one modification order, so a
wait linked after a word began reads the time that word tells, and a word begun after a wait was
linked counts it and takes the lock to wake it. A word on a time base with no wait linked, as the
cooperative engine's is (its waits are watches), takes no lock. Deletes: `TimeBase::wake`'s hold
where no wait is linked, `Sleepers::link_watch` under the lock and `WakeSection::pass`. Such a word does not read the
program's time either (`docs/size/steps/turn-work.md` 11). Measured
(`lock_holds`, forms D, A and B): a put 12 to 11, a get 55 to 53 (52 in A). Cost: the time base
moves its list of watches and its words out of the lock's value; no field is added.

### 8.3 The comparison harness's count

The package's comparison harness (`d9`'s) runs both sessions in one process of its deterministic
simulator, in the multi-threaded form on x64 under callgrind, and counts the executions of
`RawLock::unlock` inside the measured span (a take and an inlined `try_lock` that succeeds; a
read of a reader-writer lock and an atomic are not counted), over every thread of the process,
per operation: a put the first session's share, a get both sessions'. A get read 78 at `38a6` and
84 at `c961f33eae`; zenoh-pico's reference reads 52, its executor's runs and task calls included.
The sites it names with the largest shares: the first session's `CoreGuard::drop` 15,
`TimeBase::wake` 6, `pump`, `Port::accept`, `Found::pending` and `Port::asked_when_ready` 3 each;
the second's `CoreGuard::drop` 6, `AppTransport::send_once` 4, `wait_rows` 3.

Against this count's 55: the harness's pump and executor threads drive the sessions inside its span
(its `TimeBase::wake`, `pump`, `Port::accept`), and the multi-threaded form takes the session's
lock again at each crossing of a thread (`CoreGuard`), where this count's one thread takes it once a
site. `Port::asked_when_ready` is gone with rest-1. The largest of its cells, the session's lock
(21) and the time told (6), are rows of section 8: the session's lock is held by the step
(`seat_wait` 4, `session_turn` 2, `accept_links` 2: rest-1 and rest-2) and by the get
(`decided`, `has_transport`, `live_on_link` 2, `PlaceSession::read`, `hand_query`,
`hand_reply`, `retire_gets_by` 2: `session-holds.md`); a hold taken again at each crossing of a
thread is the multi-threaded form's, which this count does not see and the harness's does: a row
for whichever lane takes the session's crossings (`session-holds.md`), read on the harness.

## 9. The session's lock in a get against zenoh-pico's session mutex

The session's lock (`CoreGuard`, its release at `engine.rs`'s `LiveCore` drop) is taken 16 times a
get of the two sessions in each form of `lock_holds`, the multi-threaded one (B) as the others:
the engine takes it again at no crossing of a thread of its own. The comparison harness reads 21
(section 8.3); its 5 more are the drive of its pump and executor threads, rows of the steps below.
zenoh-pico takes its session mutex 4 times a get, each once, and never for a read or a send, which
take the transport's own mutexes:

- the get's pending query, registered (`vendor/zenoh-pico/src/net/primitives.c` @
  `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`);
- the queryables a query reaches, read (`vendor/zenoh-pico/src/session/queryable.c` @
  `cache_entry = _z_queryable_lru_cache_get(&zn->_queryable_cache, out);`);
- a reply, matched to its pending query (`vendor/zenoh-pico/src/session/query.c` @
  `static z_result_t _z_trigger_query_reply_partial_inner(`);
- the Final, which drops it (`vendor/zenoh-pico/src/session/query.c` @
  `z_result_t _z_trigger_query_reply_final(_z_session_t *zn, _z_zint_t id) {`).

| site | wz | pico | structure |
|---|---:|---:|---|
| `decided` (the get's take) | 1 | 1 | kept: the pending query's registration |
| `has_transport` | 1 | 0 | none to take: whether a transport is held, a word written where the core sets or clears it, as `groups_joined` is read for a group |
| `live_on_link` (the request's send) | 1 | 0 | none to take: the send under its face's send place alone, as zenoh-pico's `_z_send_n_msg` takes the transport's |
| `PlaceSession::read` (`answers_unsent` of the owed write) | 1 | 0 | none to take: the place's session generation a word, read under the face's send place the write holds |
| `hand_query` | 1 | 1 | kept: the queryables a query reaches |
| `hand_reply` | 1 | 1 | kept: the reply matched to its get |
| `retire_gets_by` | 2 | 1 | taken once: the rows the ended walk held given back in the next hold of the session rather than one of their own |
| steps (`seat_wait` 4, `session_turn` 2, `accept_links` 2) | 8 | 0 | the drive's rows (rest-1, rest-2) |

Target: 16 to 4 with the drive's rows, 12 to 4 without them; what each row deletes is the hold it
names.

SL-1, the first row taken: a get reads whether a driven session holds a transport in the hold
that takes it (`Session::unlinked_under`, the one body `write_unlinked` reads too), and the
hold of its own ahead of the walk goes. A query no link is up for now meets the refusals of its
statement (a set of links the session honours none of) before the count, as they need no hold.
Measured: a get 52 to 51 (A 51 to 50).

SL-2, `retire_gets_by`: the free rows of the held replies are no chain any more but a mark in
each row (`HeldReply::free`), set by whoever let go of the row after its last read of it and
cleared by the hold that fills it. The holder of a lent chain marks its rows with no lock
(`HeldLentChain::give_back`), so the hand-out of an ended get takes no hold to give them back;
the hold's head of the free chain (`HeldReplies::free`) and its links through free rows go. The
mark lies in the row, apart from every `&mut` of the tables, where a word of the hold or of the
session would lie under one; it needs a store and a load, no read-modify-write. A row's `next`
stays: it orders a get's chain. A chunk of shared memory a lent row holds is let go of by the
same holder (`HeldChunk`). Measured: a get 51 to 50 (A 50 to 49).

