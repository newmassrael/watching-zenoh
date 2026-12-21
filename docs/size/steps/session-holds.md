# The holds of the session an operation takes, against zenoh-pico's locks

Status: design, 2026-12-20, lane `one-owner`. Nothing was built for this note. The code is read at
`895e78bba6` (main `1974c3d434`). The instruction figures are one run's, main `86d4150f2f`, profile
`host-peer-admin` (several threads, one send lock, every send ends in its call), each the difference of
two runs divided by their operations. A hold is one call of `RawLock::unlock` on the session's lock.
The bytes are main's at `c83f2b1a01`; a body's are its whole symbol's.

The goal: an operation takes the session once at most, and no callback and no write on a link is made
inside the hold.

## 1. What is taken today

| operation | session holds | zenoh-pico's `_mutex_inner` | other locks, wz | other locks, zenoh-pico |
|---|---:|---:|---|---|
| a put sent | 0 | 0 | send 1, conduit 1 | peer list 1, `_mutex_tx` 1 |
| a get sent | 1 | 1 | send 1, conduit 1 | peer list 1, tx 1, peers count 1 |
| a reply received | 1 | 2 | | |
| a Final received, a reply held back | **3** | 1 | | |
| a query received | **2** | 2 | query plane 5 | |
| a reply sent | **1** | 0 | send 1, conduit 1, query plane 1 | peer list 1, tx 1 |
| a query's Final sent | **1** | 0 | send 1, conduit 1 | peer list 1, tx 1 |
| a put received | 1 | 2 | | |

Left out: the seat's lock and zenoh-pico's read task's, and on the answering side the payload pool's 2 and the
row lock's 1. The query plane's six are the run's callers of its lock: `arrive`, `answering`, `calling`,
`take_raised`, `end_owing` and a reply's `answer_of`. No run receives a put: its row is read off the source
(`DirectSink::take_session`, let go in `Session::pin_and_call` before the first call), as is zenoh-pico's
(the key's alias resolved under one lock, the subscribers found under another).

zenoh-pico's one hold at a Final covers the program's callbacks
(`vendor/zenoh-pico/src/session/query.c` @ `pen_qry->_callback(&pen_rep->_reply, pen_qry->_arg);`,
inside `_z_trigger_query_reply_final`'s hold). wz may not do that.

## 2. Each hold, in order

### 2.1 A get, asked and answered: 5

| # | where | why it lets go | what another thread may change before the next |
|---|---|---|---|
| 1 | `Session::issue_order`, through `ask_legs` and `decided` | the request is written on the link, which waits for room | anything |
| 2 | the Response: `DirectSink::take_session`, let go in `Session::hand_reply` | the get's callback | anything |
| 3 | the ResponseFinal: `take_session`, let go in `Session::end_held` | **no reason**: nothing runs between it and 4 | the get's row stands ended and claimed; no one else may take it |
| 4 | `Session::retire_gets_by`, its first take | the callbacks of the replies held back, and the callback's drop | anything |
| 5 | `retire_gets_by`, after its loop: `give_held_back` | the end | |

### 2.2 A query, answered by one reply and its Final: 4

| # | where | why it lets go | what another thread may change before the next |
|---|---|---|---|
| 1 | the Request: `take_session`, let go in `Session::hand_query` | the queryable's callback | anything |
| 2 | `hand_query`, after the calls: `self.live()` | **no reason to take it**: it reads whether the session closed, and the Final it owes goes to the query plane under that plane's lock | the session may close right after it, as right after a load |
| 3 | the reply: `Session::write_at_query_place` | the link's write | the send lock is held across both, so the face's link stays |
| 4 | the Final: the same body | the same | the same |

What 3 and 4 read under the session: that the session is open; that the place still holds the link the
query came on (`FaceWires::answer_wire`: the face's record, its `generation`); whether the place is a
group's; and, for a reply, `max_reply_payload_bytes`, which the open fixed.

A put reads the same three things with no hold of the session. `Session::write_lane` loads `closed`,
and `lend_after_take` compares the row's own number of its link (`DirectFace::up_from_take`) with the
number the put was decided at. A link's `generation` is a second number of the same event: both are
drawn under the session's lock as the link is placed, one from `Session::put_takes`, one from
`QueryPlane::next_generation`.

## 3. The one structure: the place says which link it holds, in one number

1. **One number a link.** A link's number is its `generation`, written in its row where
   `up_from_take` is written now, before the link is placed. A put's decision is stamped with the last
   number given: a link placed after it has a greater one, which is what the two counters tell today.
   A put sends where the row's number is not past its stamp. An answer sends where the row's number
   equals its query's.
2. **An answer is written as a put is:** under the send lock alone, with `closed` loaded, the place's
   link lent and its number compared. A group's row is asked through its own send part, which holds the
   join's `generation` and its end. The reply's limit is read from a copy beside `wire_dialect`.
3. **`hand_query` loads `closed`** where it took hold 2. `write_at_query_place` asks it again, as
   today.
4. **The hold that ends a get takes it.** `end_held` hands its hold to `retire_gets_by` as its first
   take, so 3 and 4 of section 2.1 are one. The walk's other callers, a cancellation and the close,
   take their own, as today.

With 2, no send takes the session under the send lock in this form, so `LiveCore` carries no send
lock. The few other callers of `live_to_send` (the statistics, the retries, the sets of nodes) take the
send lock in a variable before the session's. `LiveCore` is then `CoreGuard` and nothing else, and the
type goes.

No lock, type or second path is added. A face's record keeps its `generation` for the gates that read it.

### 3.1 The bodies that go

| body | pdef | api |
|---|---:|---:|
| `Session::live_to_send` | 128 | 128 |
| `LiveCore`, its drop, `keeping`, `of`, `into_guard`, both `Deref` | 33 | 33 |
| `FaceWires::answer_wire` | in `write_at_query_place` 561 | in it, 556 |
| the take of `hand_query`'s second hold | in `DirectSink::request` 676 | in it, 668 |
| the first take of `retire_gets_by` for a hold that ended a get | in it, 1,580 | in it, 1,297 |
| `QueryPlane::next_generation` and its counter, or `Session::put_takes`, `next_put` and `first_take_after` | no symbol | no symbol |

Whole symbols: 161 B on each. What the lines inside the other bodies come to is not measured. nostd has
none of the query's bodies, and its `LiveCore::drop` is 5 B. RAM: a counter of 8 B goes, the copy of the
limit comes.

### 3.2 Holds and instructions, before and after

| operation | holds | after | instructions |
|---|---:|---:|---:|
| a put sent | 0 | 0 | 0 |
| a get sent | 1 | 1 | -10 |
| a reply received | 1 | 1 | -10 |
| a Final received, a reply held back | 3 | 2 | -66 |
| a Final received, none held back | 2 | 1 | -66 |
| a query received | 2 | 1 | -93 |
| a reply sent | 1 | 0 | -81 |
| a query's Final sent | 1 | 0 | -81 |

The instructions are an estimate, from the run's own costs: a take 22 and its lock 5, `LiveCore::drop`
10, `CoreGuard::drop` 43 and its unlock 5. A get asked and answered: about -86 of 12,412, beside
zenoh-pico's 10,551. A query answered: about -255 of 10,938, beside 8,975. **Together some 340 of the 3,824
wz is over, 9 in a hundred.** Where LG-1 and LG-2 land first, `CoreGuard::drop` is cheaper and this
gives less.

## 4. What cannot be one hold

- **A Final that hands out what its get held back: 2.** The replies lie in rows of the session's table
  (`reply_hold::HeldReplies`) and are read there by the callbacks, with no lock held. The rows go back
  after the last call, under a hold. One hold would mean the callbacks inside it, as zenoh-pico has
  them, or a list the rows are left on with no lock, which is a new store.
- **The plan form's answer** (`wz_plans`) keeps its hold: the ticket that orders a face's writers is
  drawn under the session's lock. Neither measured form is of it.
- **The one-lock and one-thread forms** keep theirs: there the session's lock is the send lock.

## 5. Whose the rest is

- The seat's marks and `lead_read`: the drive lane. The conduit's lock: the put lane's SND-2b.
- PC-2 (`docs/design/pass-cost.md`) keeps one hold across a pass's own bodies. It and this note meet
  at `LiveCore`, which PC-2 would hand down: it would hand `CoreGuard` down instead.
- The query plane's lock, 6 takes a query of one reply, each with a search of its row by generation and
  request id.
  zenoh-pico keeps that state in the query the program holds, with no lock. Not part of this step:
  `query-object.md` reads it and does not take it.

## 6. What a test has to hold

- A reply and a Final to a place whose link was replaced since the query came send nothing and are
  counted stale. One whose link is down and still placed was counted stale by the face's record; it is
  now refused by the link, as a put is. This is the one change of behaviour.
- A link placed after a put was decided is still sent nothing (`tests/direct_receive.rs` holds it).
- A session closed inside a queryable's callback sends no Final.
- A get cancelled by another thread while its Final is read is handed out once.
- The holds of section 3.2, counted by `Takes::core` for each operation.
- To settle before code: `Deliveries::enter` runs under no hold today. It would run under the one that
  ended the get; its list's lock is held for list edits alone, so nothing under it waits for the session.
