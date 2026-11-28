# Migration lane get-querier: the querier's get under zenoh-pico's

Status: design of lane `get-querier-1128`, on int-1128m `cd4e64b41a`. The subject is the op role of
`scripts/pico-compare.sh opprofile get`: the querier's whole process for one get, its Request sent,
its one reply and its ResponseFinal read through the relay (`query-heap.md` 2.1a), the program
told. Nothing here was built, run or measured by this lane: every figure of a step is an
**estimate** read off the callgrind files of the run below, to be judged by main's run of
`opprofile get` on each step against the base and by the size ledger's explain document.

## 1. The measured gap

Run `host-20261128T113536-2631350`, tree `ba6ca3fc43` (an ancestor of `cd4e64b41a`; the 22
commits between touch no body of the get's path: tests of `keyexpr.rs`, the region's dial rows of
`session.rs`, `pubsub.rs`). Instructions per get, the op role's line (n=1200 past n=200 over
1,000 gets), cut by the rules of `scripts/host-bench/op_stages.tsv`:

| stage | wz | zenoh-pico | wz - pico |
|---|---:|---:|---:|
| probe | 880.3 | 874.9 | 5 |
| entry | 757.0 | 295.4 | 462 |
| register | 1,239.4 | 1,107.6 | 132 |
| request | 2,116.0 | 2,270.9 | -155 |
| wait | 699.9 | 753.3 | -53 |
| executor | 399.2 | 202.9 | 196 |
| read | 1,199.4 | 1,390.3 | -191 |
| decode | 1,272.0 | 1,730.2 | -458 |
| reply | 2,612.1 | 1,430.1 | 1,182 |
| final | 575.5 | 1,772.2 | -1,197 |
| unclassified | 95.5 | 4.0 | 92 |
| **line** | **11,846.3** | **11,831.7** | **15 (1.00)** |

wz's reply and final together (3,188) are zenoh-pico's (3,202): wz pays in the reply what
zenoh-pico pays in the final (its allocations and their frees). The excess is entry, reply,
register and the read task's turn (wait and executor), which `turn-structure-1128` owns.

## 2. What the get pays for twice or for nothing (read in the callgrind files)

Each figure is per get, a function's own instructions with the shared bodies it called.

**G-Q1. The reply's key is judged twice, and the door keeps a key of its own to judge it.** The
get's row in the session's tables keeps the get's gate (`SessionTables::begin_get` with
`ReplyAcceptance::for_query`, read off the options by `QueryOptions::effective_accept_replies`), and
`SessionTables::admit_reply` admits each reply by it under the lock, the two texts compared before
any walk. The door keeps the same gate a second time (`get.rs` `ReplyGate`) and `fire_reply`
judges every admitted reply again (`received_reply_is_covered`, which walks with no text comparison
first): `keyexpr_match::relate` 254 (`keyexpr_walk` 152, `keyexpr_chunk_intersects` 76) in the
reply stage. To keep that key the door makes a `KeyText` of the session's key arena at every get:
`KeyText::kept` 178 in the entry stage (`SessionKeys::key`, `LentKeys::shared` 78 with its
`memcmp`, two holds of the session) and its drop 76 in the final. 508 a get, for a judgement the
row already made. Every engine's row judges a query's replies: the cooperative engine's by
`SessionTables::admit_reply` (`registry::admit_to`: a peer's reply by `Registry::admit_reply`, one of
the session's own queryables by `admit_local_reply`), the tokio engine's by `ReplyRegistry` (`ReplyAcceptanceStored::admits`, its
acceptance made by `ReplyAcceptance::for_query`), the router node's local face the same way.

Two readings differ, and the door keeps them. (a) zenoh-pico reads only a bare `_anyke` as the
flag (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`), zenoh any
`_anyke` key, a value allowed (`selector_params::has_param`), which is the row's reading: a get
whose parameters carry `_anyke=<value>` is matching for zenoh-pico and any for the row. For that
get alone the door keeps the key and judges, an Err passing as zenoh-pico passes it (its Err is
handed by `_z_trigger_query_reply_err`, with no key looked at). (b) A liveliness snapshot's rows
judge no key on either engine (`ReplyAcceptance::Any`, `claim_answering_token`), and zenoh-pico
judges each token (`vendor/zenoh-pico/src/session/liveliness.c` @
`if (!_z_keyexpr_intersects(&pq->_key, &ke)) {`): its door keeps its gate.

**G-Q2. A get with no token keeps a cancellation fan.** The get's place holds a
`CancellableFan` whatever the get was handed, and its drop takes the fan's state lock to learn
that no engine was told of it and no token holds it: `CancellableFan::drop` 71 in the final. A
fan is handed to an engine and registered on a token only when the get has a token.

**G-Q3. The reply a `Latest` get holds is written and moved whole.** The default get asks
`Z_CONSOLIDATION_MODE_AUTO`, which resolves to `Latest` (`ConsolidationMode::resolve_auto_on`), so
its reply is held in a row of the session's held replies (`reply_hold::HeldReplies`) until its
Final. A row is the room of a reply's key and payload (`HOLD_ROW_BYTES`, 1,024 + 256 bytes in the
preset). Each hold pushes a new row built whole (`HeldReply::empty` written by `LentSeq::push`:
a `memset` of 92 under `admit_to`), and the delivery takes it out by two moves of the whole row
(`HeldReplies::take`: `Vec::remove`'s read and the `Option`'s return, 173 and 173 in the
deliver pass), where the reply's parts are a few dozen bytes.

Not this lane's: the read task's turn (wait and executor, +143, `turn-structure-1128`); the
`memcpy` of 65 in `read_response_final` (`wz_codecs::lent::ResponseFinal::decode_into`, the
generated codec's: an SCE change); the request, read and decode, where wz pays less.

## 3. The structure

- **Q1. A query's reply key is judged by its row.** The door's `ReplyGate` is the key alone, and a
  get's place keeps one only where the door's reading and the row's differ (2, G-Q1 (a)) or the
  get's rows judge none (a liveliness snapshot, (b)); `fire_reply` judges by it only then. The get
  asks under the caller's key, which the engine keeps in its row (the key arena's shared block), so
  the door makes no `KeyText` for a query.
- **Q2. A get's place holds a fan only when the get has a token** (`Option<CancellableFan>`). The
  fan of a get with a token lies where it did, registered where it lies; the drop order (closure,
  then fan) is kept.
- **Q3. A held reply is written and taken where it lies.** A row of `HeldReplies` is made once, at
  the first hold that needs it, and from then on is filled, freed and filled again where it lies:
  a free row is marked, not removed, so no hold rebuilds it and no removal moves the rows after it.
  The delivery copies the parts of the reply it takes (its fields and the bytes it holds) into a
  room of the deliverer's, made once for the pass (`SessionTables::take_held_into`), and the row is
  freed; nothing moves a whole row.

## 4. Steps and expected effect

Each step is one commit; main measures each against `cd4e64b41a`.

| step | stages moved (estimate, per get) | line (estimate) | bytes, `pico-api-coop-nostd` (estimate) |
|---|---|---|---|
| Q1 | entry -178, reply -254, final -76; the row's acceptance read once more by the door, +10 to +15 | -495 | -100 to -200 (doors: `KeyText::of_session` out of `issue_get`, the walk's call out of the leg's `call`) |
| Q2 | final -70, register -5 (the fan's writes) | -75 | -20 to -50 |
| Q3 | reply -92 (no row built at a hold), deliver pass -346 + 100 to 170 (the parts copied, the room) | -240 to -320 | -100 to +100 |

After the three: about 11,000 against zenoh-pico's 11,832 (0.93), before the turn's lane.

## 5. Tests

Each step's tests are named in section 6 with the line whose change turns each red.

## 6. Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
