# The querier's get against zenoh-pico

Status: in progress, 2026-12-22.

What the querier's get paid twice or for nothing against zenoh-pico's, the structure that took it
out (Q1 to Q7, landed; section 1), the reading that found it (section 2), what is left of the
excess (section 3) and one open question of the zenoh-pico preset's contract (section 4). The code
owns the get (`crates/wz-capi-pico/src/get.rs`, `reply_hold.rs`, `session_tables.rs`); the
commits and the ledger own the step records.

## 1. The structure

- **Q1. A query's reply key is judged by its row.** The door's `ReplyGate` is the key alone, and a
  get's place keeps one only where the door's reading and the row's differ (section 2, G-Q1 (a)) or the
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

The rest of the excess the run showed, each now one body or one look:

- **Q4. A get's last leg takes the asker's own leg.** The hold that knows a leg is the get's last
  hands it the asker's count, so the asker ends nothing; a row begun in an earlier hold is looked at
  once (`SessionTables::add_legs(get, 0)`).
- **Q5. One look at a reply's get.** `Registry::admit_reply` reads the handle off the reply's id
  (`get_of_request`), and `SessionTables::admit_reply` looks once, drops a row of another kind
  (`GetKind`, `PendingGetRow::is_of`) and begins the call of a reply let through on that row.
- **Q6. An answered get is forgotten on no face.** Every way a leg ends takes its entry out of its
  face's table first, so the deliver pass forgets the legs only of a get its deadline ended
  (`GetEnd::TimedOut`).
- **Q7. The door moves the options' parts once.** `GetMoved` adopts its closure where it lies and
  lends the get's ask off the same value.

## 2. Why: the reading

Run `host-20261128T113536-2631350` (tree `ba6ca3fc43`), the op role of
`scripts/pico-compare.sh opprofile get`, read wz's line at zenoh-pico's (11,846 against 11,832
instructions a get) with the excess in the entry, the reply, the register and the read task's turn,
and zenoh-pico paying in the Final what wz paid in the reply (its allocations and frees). What the
get paid twice, read in its callgrind files:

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

## 3. What is left

Q4 to Q7 took the register's and the entry's doubled looks and moves. What stays:

- **Executor** (+196) and wait: the read task's turn (`step_pump` 155,
  `TransportTimers::next_due_ms` 116, `DirectSlot::tell_facts` 85), step T3 of `query-heap.md` 6.3.
  Its first part landed: the duties' flags are private and counted as moves, so `ReadUnder` is the
  count and the handshake's standing. The held due and the facts word are not taken: each puts a
  field and a compare on the client's path for an Ir gain the store does not have.

## 4. Open: what a `Latest` get held back, at its deadline

Not code yet; recorded so the preset's contract is decided once, by the owner of the zenoh-pico
preset.

**zenoh-pico.** A get its deadline ends is dropped with every other pending query whose time has
passed (`vendor/zenoh-pico/src/session/query.c` @
`zn->_pending_queries = _z_pending_query_slist_drop_all_filter(zn->_pending_queries, _z_pending_query_timeout, NULL);`),
and the drop clears it: its dropper is called, and then the replies it held back are freed
(`_z_pending_query_clear` @ `_z_pending_reply_slist_free(&pen_qry->_pending_replies);`), never
handed to its callback. A `Latest` get hands what it held only at the Final of its last leg
(`_z_trigger_query_reply_final` @
`if (pen_qry->_consolidation == Z_CONSOLIDATION_MODE_LATEST && do_finalize) {`). So at a deadline a
zenoh-pico program sees its dropper alone, whatever replies had come.

**wz.** A get its deadline ended hands what it held first, on both engines: the cooperative
engine's deliver pass takes each held reply into its room and hands it before the get's end is
read (`CoopEngine::hand_out_ended_gets`, `SessionTables::take_held_into`), and the tokio sink
flushes before it tells the deadline (`ConsolidatingSink::on_timeout` calls `flush_latest`).
`DeadlineTold::Silent`, which the zenoh-pico door asks (`z_get`, `z_querier_get`,
`z_liveliness_get`), takes away the timeout reply and nothing else, so the zenoh-pico preset still
differs from zenoh-pico here: a `Latest` get with replies held at its deadline hands them, then ends.
`reply_sink::tests::a_boxed_sink_tells_its_deadline_as_its_get_said` asserts the wz behaviour
(`["held", "end"]` for a silent get).

**The item.** Decide whether the zenoh-pico preset forgets held replies at a deadline, as zenoh-pico does, or
keeps wz's delivery as an extension of the preset. Before deciding, read what upstream zenoh's own
timeout does with a `Latest` query's held replies in the pinned checkout. If the preset follows
zenoh-pico:

- how a deadline ends a get grows one field of what the get is asked with (`PendingGetAsk` in
  `session_tables.rs`, `QueryOptions` and `LivelinessGetOptions` for the tokio engine), so no
  signature grows with it; `DeadlineTold` is not overloaded to carry it, since a silent get's
  timeout reply and its held replies are two choices;
- the coop deliver pass forgets the held replies of a get that `GetEnd::TimedOut` ended and is
  asked to, with no call made, and the tokio `ConsolidatingSink` drops its `Latest` hold on
  that timeout in place of flushing it;
- tests: a `Latest` get with two held keys, ended by its deadline, hands both and then its end
  when asked as zenoh, and hands nothing before its dropper when asked as zenoh-pico, on each engine;
  the zenoh-pico C door's test reads a `z_get` with `Z_CONSOLIDATION_MODE_LATEST` whose deadline
  passes, its closure's `call` never run and its `drop` run once.
