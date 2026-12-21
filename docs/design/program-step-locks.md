# The locks of a put and a get whose program steps its sessions, against zenoh-pico's

Kind: structural replacement `program-step-locks`, steps ML-1 to ML-4. Lane: `mt-put-locks-1221`.
Register rows: `deploy/size-steps/register/ML-1.toml` to `ML-3.toml`, `ML-4a.toml` and `ML-4b.toml`.

The form is the one the C library ships to a program that drives its sessions: `app-transport`,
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
its calls out (`Link::drive`, `Link::note_read`, `AppLinkTable::event`, `begin_send`,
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
