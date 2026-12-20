# The query a session answers: its state in the query's object, against the query plane

Status: reading and measurement, 2026-12-20, lane `one-owner`. No code was written: the whole cost of
the query plane is under both stop lines, so the structure is not taken. The instruction figures are one
run's, main `86d4150f2f`, profile `host-peer-admin`, the answering side's reading thread, each the
difference of the 1,200 and the 400 query runs divided by 800. A line of the profile counts as the plane's
where the library's own line table puts every instruction of that line inside a frame of
`FinalHolds` or `QueryPlane`; no line was split between the plane and its caller. The api bytes are counted
the same way over the whole library of that run's tree, the pdef bytes over the library of tree
`e01aba9ba85f076b`, whose `run_peer_queryable` is 900 bytes and not main's 645. nostd has no queryable.

## 1. zenoh-pico's query

`_z_query_t` holds the key, the value, the attachment, the parameters, the request id, the QoS, whether any
key is accepted and a weak session, behind one count (`_Z_REFCOUNT_DEFINE(_z_query, _z_query)`). The Final is
the object's destructor (`vendor/zenoh-pico/src/net/query.c` @
`void _z_query_clear(_z_query_t *q) {`), so whichever thread drops the last count sends it. There is
no table and nothing is searched for. The object is allocated for each query, which wz does not do after an
open.

## 2. What the plane costs a query of one reply

| body | step | inline | called | sum |
|---|---|---:|---:|---:|
| `pin_request` | `arrive` | 22 | lock 10, push 16 | 48 |
| `DirectSink::request` | `answering` | 29 | lock 10 | 39 |
| `run_peer_queryable` | `calling`, `take_raised` | 42 | lock 20 | 62 |
| `reply_query` | `answer_of` | 35 | lock 10 | 45 |
| `keep_final` | `end_owing` | 64 | lock 10, remove 41 | 115 |
| sum | | 192 | 117 | **309** |

By kind: the lock 94, the search 71 (eight walks of the rows, three of them in `end_owing`), the row taken out
49, the row put in 29, the marks, counts and facts written and read 66. One query was held at a time; with
more held at once each walk steps over the rows before its own, which no run measured.

Bytes, every frame of the plane in every symbol: api **1,807**, pdef 2,003, nostd 0.

| symbol | api, plane / whole | pdef, plane |
|---|---:|---:|
| `keep_final` | 324 / 415 | 338 |
| `reply_query` (pdef: in `query::send_reply`) | 291 / 1,386 | 314 |
| `end_hold` | 266 / 295 | 260 |
| `pin_request` | 178 / 1,311 | 250 |
| `run_peer_queryable` | 172 / 732 | 206 |
| `query::keep_query` | 171 / 1,370 | 179 |
| `Arrival::close` | 170 | 193 |
| `DirectSink::request` | 104 / 668 | 112 |
| the drop of an `Arrival` | 99 | 107 |
| the session's drop (api), `end_placed` (pdef) | 32 | 44 |

## 3. Why the plane is there, and what each reason becomes

| reason | with the state in the object |
|---|---|
| fixed memory, `MAX_PENDING_FINALS` queries a session | the object's seat is the plane's row: the table stays, and its refusal of a query with no row |
| a handle must find its row | the handle names the row by index, checked by its generation and request id. Rows may then not move: `BoundedVec::take` shifts the later rows down, so a row is marked free and `arrive` looks for a free one |
| one query handed to several queryables | the calls run one after another in the dispatch, which holds the query by its arrival alone; no count is taken for a call today either |
| a query kept past its callback | the program's copy has its own block, key and parameters already; its one hold on the row stays, taken from any thread, so the row's count is atomic or locked |
| a query kept past its session | the copy's weak session refuses it before the row is reached, as zenoh-pico's does; unchanged |
| a Final held back for want of room (`wz_owes_answers`, not in the DLL) | **not solved**: the Final outlives the last hold and is found by place (`owed_at`) and by link (`take_owed`) in the order the rows lie, which is the arrival order only while rows are packed |
| a close that waits for kept queries (`keeps_a_query`) | **not solved**: it asks about all queries at once, which needs the table |
| the admin space's queryables and the session's own get | answer by the same row; unchanged |

So the table cannot go. What can go is the search, the shift of the rows, and the lock where a row's
marks and count become one atomic word.

## 4. The verdict

| | instructions | api bytes |
|---|---:|---:|
| stop line | 350 | 2,000 |
| every instruction and byte of the plane, nothing in its place | 309 | 1,807 |
| the same, with `hand_query`'s second take of the session (`session-holds.md` 2.2, 83 to 93) | 392 to 402 | not counted |
| the same, less the 66 that write and read the row's facts, which the object writes too | 326 to 336 | |
| estimate of the structure that keeps the table: search, shift and lock replaced by a check, a free mark and an atomic word | about 180 | not estimated |

The line is passed only by a query that keeps no state at all. The structure is not taken. The estimate of the
last row was not built.

zenoh-pico's own object costs it more than the plane costs wz: moving the parts into it is 295 and clearing
it, its Final apart, 255, before its allocation and its count.

## 5. Where the answering side's excess is

The same two runs, wz 10,937.6 and zenoh-pico 8,974.6, by stage; the stages add up to the difference.

| stage | wz | zenoh-pico | difference |
|---|---:|---:|---:|
| the reader around the message: wait, receive, frame | 2,016 | 1,313 | **+703** |
| the Request decoded and handed to its handler | 1,519 | 839 | **+680** |
| the queryable found, the query made, its state kept | 1,538 | 1,951 | -413 |
| the callback, its reply written and sent | 4,070 | 3,474 | **+596** |
| the Final written and sent, the query let go of | 1,795 | 1,398 | **+397** |
| sum | 10,938 | 8,975 | +1,963 |

The stage the plane serves is the one wz wins. The loss is in the reader, the Request's decoding and the
two sends.
