# A run of the pico C ABI read against wz's API promise

`TraceWzApi.tla` is the trace validation (Cirstea, Kuppe, Loillier and Merz, SEFM 2024; SCE ADR
0115, level 5) of a run of the pico C ABI against `../WzApi.tla`: one session's life
(`EntityLifecycleService`) and data (`WzApiService`, which is `PicoApiService` and DELIVERED)
joined at their calls. `scripts/lib/api_trace_check.py` reads a trace, projects it on each
session the process opened, writes each projection as a TLA+ module and has TLC search for a
behaviour of `WzApi` that takes every event. The run is accepted when every projection is.

## 1. What is here

| File | What it is |
|---|---|
| `TraceWzApi.tla` | the trace module: each event one step of `WzApi` or none of it, the steps the trace does not record taken between them only when the next event needs them |
| `traces/*.jsonl` | traces written by hand, each a control the selftest judges |
| `traces.json` | each trace's verdict, the event a refused one is refused at, and the altered runs of each accepted one |

## 2. The trace

A JSON Lines file. The first line is the header: `{"kind": "header", "v": 1, "lost": N,
"world": "closed" | "open", "keys": [...]}`. `lost` is how many events the recorder could not
keep; a trace with `lost` other than 0 judges nothing (exit 2), since a gap may hide the event
that breaks the promise. `keys` are the key expressions the events name, by index. `world` is
`closed` when every session the process's sessions hear from is in the trace (they reach each
other through a router, or directly), and `open` when another process may put, get or hold a
token: in an open world a hidden step stands for each of those, and in a closed world none does.

Each other line is one event, `seq` counting from 1, with `ev`, the thread `th` and the session
`ss` (but a settle, which is the process's):

| `ev` | Fields | Step of `WzApi` |
|---|---|---|
| `open`, `open_ret` | `rc` | the data's `Open` at the return, when it answers OK |
| `declare`, `declare_ret` | `e`, `kind` (`sub`, `qbl`, `lsub`, `pub`, `token`), `key`; `rc` | `Declare`, between the two (a callback may run before the return) |
| `get`, `get_ret` | `e`, `key`, `d`; `rc` | `Declare` of the get, its digest kept |
| `undeclare`, `undeclare_ret` | `e`; `rc` | the life's `Undeclare` at the begin, `ReturnWait` and the data's end at the return |
| `close`, `close_ret` | `rc` | `BeginClose`, then `ReturnWait` and the data's `Close` |
| `put`, `put_ret` | `e` (the publisher, 0 for a session's put), `key`, `cls`, `d`; `rc` | the data's `Put`, between the two |
| `reply`, `reply_ret` | `h`, `d`; `rc` | the data's `QReply` of the query `h` names |
| `cb` | `e`; `d` of a sample or a query, `h` of a query, `key` and `what` (`put`, `del`) of a liveliness telling | `CallBegin` with what the data hands: `Deliver`, `QCall`, `Receive`, a telling |
| `cb_ret` | `e` | `CallEnd` |
| `drop` | `e` | `Drop` of the closure |
| `final` | `h` | the data's `QFinish` |
| `link` | `up` | `Break` or `Reconnect` |
| `settle` | none | `Settle` |

`d` is a digest of what a call or a callback carries (a sample's key, kind and payload; a
query's key and parameters): a callback is given a sample of a put whose digest is its own. Every
begin of a call is paired with its return on its thread, and the return reads the begin's
fields: a begin altered is refused at its return.

A settle is the test's statement that a lease has passed with every link holding. A link lost
between two settles, on any session, makes the second state nothing (`settle_void`).

## 3. The projection

`PicoApiService` and `EntityLifecycleService` are the promise of one session ("this session").
A run of a process with several sessions is read once for each: its own events are its steps; of
the other sessions it sees what the data sees, their puts and gets, the declaration and the end of
their publishers and tokens (a close of one ends its publishers and tokens, `env_end`); the rest
of theirs is nothing it sees. A session's get answered by a queryable of another is answered, in
its projection, by one queryable of the environment (`EnvQbl`). The run is refused at the
earliest event any projection refuses.

## 4. What a trace cannot say

- A reply's content: the data counts the replies a query was sent and the querier given; the
  digest a reply carries is recorded and not read.
- Two processes: a trace is one process's, and the sessions of another are the environment of an
  open world.
- The order of two events of two threads with no order between them: the recorder writes each
  under one counter, at a point inside the call or the callback where its effect has happened (a
  return) or not yet (a begin), so the trace's order is one the run could have had.

## 5. The checks

`python3 scripts/lib/api_trace_check.py --selftest` judges each trace of `traces.json`: an
accepted trace is accepted, a refused one refused at the event declared, and each alteration of
an accepted trace (one field of one event changed) refused at the event declared, which is the
altered one but for a begin, read at its return, and the alterations whose `why` says where they
are read. Every kind of event an accepted trace holds is altered in one, or `unaltered` says why
no change of it is refused at its step. The two controls are `refuse_close_returns_inside_query`
(the close returns while the queryable's callback it ended runs on another thread, refused at the
close's return) and `refuse_settle_with_sample_owed` (a settle passes while a reliable BLOCK
sample of a declared publisher was never given to a known subscriber, refused at the settle).

`python3 scripts/lib/api_trace_check.py TRACE` checks one recorded run: exit 0 accepted, 1
refused (the event is printed), 2 no verdict.

## 6. Debts

| Id | What is owed | Paid when |
|---|---|---|
| `api-trace-checker-in-sce` | the checker is wz's, not SCE's one judge: `sce-codegen formal traces` reads the runs of a document against `AppendixD` and the runs of a door's and a link's tables against `HostHandle` and `LinkChannel`, and no hand-written model | a traces manifest of SCE names a module, its configuration and the map of a run's events to its actions, and judges altered runs at their step; the module and the traces move under it and this checker is deleted |
| `api-trace-model-runs` | the configurations of `WzApiService` and `WzApi` have not been run | the first record of section 6 of `../README.md` writes their state counts and each answers as `../models.json` declares |
| `api-trace-reply-content` | a reply's content is not read (section 4) | a query's replies are held to the digests sent for it |
| `api-trace-two-processes` | the sessions of another process are an open world's environment | the traces of two processes on one host merge by one clock and are read as one closed world |
