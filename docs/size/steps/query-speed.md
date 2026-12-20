# One query's path, by instructions

Status: QS-1 and QS-2 built on `query-once-1221`, 2026-12-21, lane `fold-codec`; sections 1 to 3 and 5 read
the code before them, at `6545ce9352`. It asks where
one get spends more instructions than zenoh-pico's, what each extra guards, and which bodies go.
`query-path.md`, `get-one-life.md`, `get-order.md` and `get-issue.md` ask the same path for bytes.

## 0. Where the figures come from

Counted: `scripts/pico-compare.sh opcount`, package form `host-peer-admin`, commit `fa4a429671`, one
peer asking and one answering over a relay, one reply a query, `Latest` consolidation. Net of the paced
loop and of the idle run:

| role | wz | zenoh-pico | difference |
|---|---:|---:|---:|
| asking | 11,818.0 | 10,394.6 | +1,424 |
| answering | 9,820.9 | 8,859.0 | +962 |

A stage is a difference of inclusive counts of the same run, so the stages add up to the whole. The
answering stages are before the idle run is taken off (10,015 against 8,997, +1,018). **Estimated**
marks a figure no run confirms; it comes from the self and inclusive counts of the bodies it names.
Locks are counted by reading the code; for wz's session lock the inclusive counts of its two guards'
drops divide to the same numbers. They are not measured for zenoh-pico.

## 1. One query in stages

Asking:

| stage | zenoh-pico | Ir | wz | Ir | difference |
|---|---|---:|---|---:|---:|
| register | `z_get`, `_z_query` less its send | 1,391 | `order_get`, `issue_order` less its send | 1,725 | +334 |
| write and send the Request | `_z_send_n_msg` | 1,856 | `write_lane`: `FaceSite::lend`, `RequestLeg::send_on`, `push` | 2,042 | +186 |
| drive, wait, read the frame | `_z_executor_spin` down to `_z_unicast_handle_frame` | 2,261 | `pump`, `row_turn`, `seat_wait`, `StreamFlow::receive` | 3,079 | +818 |
| decode the Response and the Final | `_z_network_message_decode` | 1,326 | `read_response` and the Final's read | 1,614 | +288 |
| the reply and its callback | `_z_trigger_query_reply_partial` | 1,446 | `hand_reply`: `admit_to`, `HeldReply::keep` | 905 | -541 |
| the Final and the release | `_z_trigger_query_reply_final` | 1,607 | `end_held`: `retire_gets_by`, `take_get`, `call_pinned` | 1,902 | +295 |
| the probe's own rest | | | | | +44 |
| **sum** | | | | | **+1,424** |

Answering:

| stage | zenoh-pico | Ir | wz | Ir | difference |
|---|---|---:|---|---:|---:|
| drive, wait, read the frame | as above | 1,382 | as above | 2,175 | +793 |
| decode the Request | `_z_network_message_decode` | 792 | `read_request`: `walk_chain_with` | 1,370 | +578 |
| find the queryable, make the query | `_z_trigger_queryables`, `_z_session_queryable_get_infos` | 1,951 | `DirectSink::request`, `pin_request`, `pin_walk`, `hand_query` | 1,538 | -413 |
| the callback's own work | `on_query` | 532 | `run_thin`, `on_query` | 408 | -124 |
| the reply, its send left out | `z_query_reply`, `_z_send_reply` | 779 | `send_reply`, `reply_query` | 1,141 | +362 |
| the reply's send | `_z_send_n_msg` | 2,163 | `Answer::send_to` | 1,858 | -305 |
| the Final and the release | `_z_query_clear`: `_z_query_send_reply_final` | 1,398 | `end_answer`: `send_response_final` | 1,525 | +127 |
| **sum** | | 8,997 | | 10,015 | **+1,018** |

**The query's own bodies are level with zenoh-pico's already.** Register, reply and Final of the asking
side come to +88; find, callback, reply outside its send and Final of the answering side come to -48.
The excess is below them:

| what | asking | answering | whose |
|---|---:|---:|---|
| drive, wait, read the frame | +818 | +793 | the drive lane and the link lane |
| decode | +288 | +578 | `query-decode.md`: the SCE runtime and the generated views |
| the send | +186 | -305 for the reply's | row `SND-2`, after `LNK-2` |

So no work on the query's bodies alone closes the gap. Section 4 deletes what guards nothing in them;
section 5 says what the two large stages would need.

## 2. The locks

Asking, one query and one reply:

| lock | zenoh-pico | wz |
|---|---|---|
| session | 4: register (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`), the reply's key (`vendor/zenoh-pico/src/session/resource.c` @ `z_result_t _z_get_keyexpr_from_wireexpr(`), the reply's row, the Final | 5: the issue, the reply, the Final, the ended get taken out, its held reply's row given back |
| peers, transmit | 4: the peers counted, the send's peers, the send's transmit, the read's peers | 1: the send lock |

Answering, one query and one reply:

| lock | zenoh-pico | wz |
|---|---|---|
| session | 2: the query's key, the queryables found (`vendor/zenoh-pico/src/session/queryable.c` @ `static z_result_t _z_session_queryable_get_infos(`) | 4: the Request, the reply's send, the session read again after the calls, the Final's send |
| peers, transmit | 5: two a send, the read's peers | 2: the send lock, once a send |
| the query's row | 0: a count in the query | 6: arrival, `answering`, `calling`, `answer_of`, `take_raised`, `keep_final` |

The locks of a face's read are the drive lane's and are not counted for wz.

## 3. What the extra work guards

**The Final (+295).** The hold that reads the Final marks the get's row with a claim and lets go
(`crates/wz-capi-coop/src/engine.rs` @ `let ended = self.ended_gets(&mut held.0);`). The walk then takes the
session again, searches the rows for the claim and takes the get out. zenoh-pico counts the Final down and
takes the record out in one hold (`vendor/zenoh-pico/src/session/query.c` @
`bool do_finalize = (pen_qry->_remaining_finals == 0);`). The claim guards one thing: that no other thread
hands out this get. A get taken out of the table in the hold that ended it has that by being gone. So the
second hold and the search guard nothing for the get this hold ended.

The last hold stays. The held reply is lent to the callback where its row lies, with no lock held, and the
row goes back under a lock. zenoh-pico calls the callback inside its session lock instead, which a
callback that uses the session must then re-enter.

**The answer (+362 outside the send, +127 at the Final).**

- After the calls `hand_query` takes the session to learn whether it closed
  (`crates/wz-capi-coop/src/engine/queries.rs` @ `// A session closed by a callback sends nothing more.`).
  In a form where the links do not live under the session's lock nothing is written under that hold: the
  query's row has its own lock, and the Final's send asks the session again. It guards nothing; the word
  `Session::is_closed` reads answers it.
- `calling` and `take_raised` mark a call so that a hold on the link's replies is let go of at its end. Only
  `query-replies-with-final` raises that hold (`crates/wz-session-core/src/transport_tx.rs` @
  `cfg!(feature = "query-replies-with-final")`). It is off by default, in the zenoh-pico preset and in
  `host-peer-admin`. There the two takes guard nothing.
- `reply_query` reads the facts of the reply's key (`crates/wz-capi-coop/src/engine/query.rs` @
  `facts: KeyFacts::of(key),`, 90 Ir) though the Request's pin read them for the same key. They are needed
  when the reply's key is not the query's, and guard nothing when it is. zenoh-pico compares the strings
  first.
- `end_owing` looks for one row three times under one lock (`crates/wz-session-core/src/query_rows.rs` @
  `pub fn end_owing(`: `at`, `owe`, `release`).

**The register (+334).** The row is filled, then found again to owe the legs (`owe_legs`, 98 Ir).
zenoh-pico counts its peers before it registers. In the form counted here every face reached is owed
before any is written, so the second search guards nothing. Where a face is owed as its send ends, in the
one-lock and one-thread forms, it is the only place the leg is known. The rest of the +334 is
`issue_order`'s own 870 Ir, which the function counts do not divide further: **not attributed**.

## 4. What goes, what stays

| step | deletes | stays | asking, estimated before | answering, estimated before | locks |
|---|---|---|---:|---:|---|
| QS-1, the Final ends and takes in one hold | the walk's first take for a get its caller's hold ended; that get's search in `next_to_end` | the walk for a lost link's, an owner's and the close's gets; the hold that gives the held rows back | -150 to -230 | 0 | asking: session 5 to 4 |
| QS-2, the answer asks once | `hand_query`'s second take; `calling` and `take_raised` where no hold is raised; the two repeated searches of `end_owing`; the facts read again for the query's own key; `KeyFacts::intersects_itself`, `QueryResponder::of_facts` and `QueryResponder::over` | the marks, whole, in a build with `query-replies-with-final`; the second take in the one-lock form, which lets go of held replies under it | 0 | -250 to -330 | answering: session 4 to 3, row 6 to 4 |

None adds a type, a switch or a field. They are items 4 and 3 of the structure `session-holds.md` section 3
reads; its items 1 and 2, one number a link and an answer written under the send lock alone, are not built.

**Measured**, the two together, `e928eddb7c` over main `41c1b4726e`, the instructions by one method on both
(`host-peer-admin`, one operation, net of the idle run):

| | before | after | difference | line set before the build |
|---|---:|---:|---:|---:|
| asking | 12,161.1 | 12,005.5 | **-155.6** | -150, met |
| answering | 10,511.0 | 10,275.0 | **-236.0** | -250, **missed by 14** |
| nostd, api, pdef | | | **0, -128, -176 B** | none grows, met |
| RAM | | | **0** | 0, met |

QS-1 alone counts 12,001.0 asking (-160) and 10,512.3 answering (0), so the answering side's difference is
all QS-2's.

Sending and the declarations received do not move. The answering side missed its line and the step was taken
**as an exception**, not by a lower line: the gain is measured, the step takes locks away, no image grows and
no body is added. The lines stand for the next step.

`hand_ended_gets` was to go as a body and stays, with the hold handed to it: taken into `end_held`, the walk
is compiled for a hold given and for none, and api grew by 560 B (probe, not landed).

The legs written with the row (`owe_legs`' second search, -60 to -100 **estimated** on the asking side) are
left as they are: the step is too small for a commit of its own.

Order in QS-1: the delivery is entered under the hold that ended the get, as the hand-out of every record a
read dispatches is; the get is taken out and counted as owed (`Deliveries::owe`, one atomic), and the hold is
let go of before its callback. A cancellation that finds the get gone waits for its calls as it does today.

The two take about a ninth of the asking side's +1,424 and a quarter of the answering side's +962. They were
built for the locks and the doubled work they remove, not as the answer to the gap.

## 5. What would close the gap

- **Decode, +288 and +578.** zenoh-pico reads each extension and switches on its id
  (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_request_decode_extensions(`; its loop is 323 Ir
  of the Request). wz walks the chain by `walk_chain_with` (698 Ir of the Request), which judges each entry by the
  message's admission set (`ChainAdmit::admit`, 282) before the message's hook sees it. The judgment guards
  something: an entry the document refuses ends the read. Its cost is not in what it refuses but in two bodies
  an entry passes through, and both are the SCE runtime's, not this repository's. `codec-parity.md` owns that
  design by bytes; `query-decode.md` reads its speed, and corrects the +288 to +583, as zenoh-pico's figure
  holds the Final's read and wz's does not.
- **Drive and read, +818 and +793.** A get wakes the reader once on each side, as zenoh-pico's does. What differs is the
  work of a wake. The step and the wait are the drive lane's, the stream's read the link lane's.
