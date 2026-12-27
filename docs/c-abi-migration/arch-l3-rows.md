# One table set (L3): the cooperative engine's rows in the session core's

Status: in progress, 2026-11-28.

Step 4 of `docs/c-abi-architecture.md` section 5 ("the cooperative engine's registry, targets and
key table fold into the session core's rows; the delivery lane is removed"): where each fact lies
by layer, what one feature costs and what holding it once leaves, and the steps D1 to D9 and H7
with what each did. Read against `origin/main` at `df994d7913` and the size ledger's explain
reports (`crates/target/size-ledger/explain-<case>.json`, schema 5, zenoh-pico pin
`6a881c21dad1`) of `pico-client-coop-nostd`, `pico-peer-coop` and `pico-api-coop-nostd`, built on
the integration branch of 2026-11-27 (`cbc0f6ecb3`). One entity kind at a time, subscribers first.

## 1. What of step 4 has landed

| fact | where it lies now | what went |
|---|---|---|
| a subscriber | one row of `SessionTables::subscribers` (`wz-session-core/src/session_tables.rs`, `SubscriberRow<Key, Cb>`: id, key in the key arena, key facts, origin, callback) whose `Cb` is the engine's callback record (`wz-capi-coop/src/engine.rs`, `SubscriberRow`: anchor, sink, timestamp choice, latch) | the registry's own entry and its copy of the key; the door keeps the id and a loan of the row's key (`wz-capi-pico/src/pubsub.rs`, `DeclaredSubscriber`) |
| the id a subscriber is numbered by (H1, step D1) | minted by the tables after the room and the key (`Declaring::mint`); the declaration answers the row's id | the engine's read of `next_entity_id()` ahead of the declaration and its `debug_assert` |
| the id a queryable and a liveliness subscriber are numbered by (H1, step D2) | as the subscriber's: `declare_queryable_on_wire` and `declare_liveliness_subscriber_on_wire` answer `declared.id` | the engine's read of `next_entity_id()` ahead of each declaration and its `debug_assert`; no entity of the engine reads an id ahead of its row now |
| the key a subscriber's retraction names (H3, step D3) | read off the row the undeclaration removes, while the declarations the row held still stand, with the row's own key moved out with it (`Undeclared::retraction`, `Retracting`); a row a call keeps in its slot is held once more for the length of the retraction | the engine's `retraction_of` ahead of the undeclaration and its second count of the key (`row.key().backing().clone()`) on every undeclaration |
| the key a queryable's and a token's retraction names (H3, steps D3q, D3t) | one undeclaration for every kind whose retraction is read off its row (`undeclare_retracted` over the private `RetractedEntity`, which the subscriber's, the queryable's and the token's rows implement); `undeclare_queryable` and `undeclare_token` answer `RetractedUndeclared`, the token's with no callback (`()`) | the engine's `retraction_of` and second count of the key ahead of the queryable's undeclaration; the engine's read of the token's names ahead of its undeclaration and the whole `TokenRow` it took back; `EntityKey::backing`, whose one use was that second count |
| a callback's life (P11) | the row's latch (`RowCallback` for the engine's row; `SessionTables::release_drained_subscriber`) | the per-door wait |
| the delivery of a sample | the read pins the rows its key reaches under the session's lock (`SessionTables::pin_subscribers`) and calls each row's callback after it (`engine/pinned.rs`, `hand_row_by_row`) | `wz-capi-coop/src/lane.rs`; `wz-session-core/src/delivery_lane.rs` is read only by the tokio engine (`wz-runtime-tokio/src/session/offload.rs`) |
| a queryable, a liveliness subscriber, a token | rows of the same table set (`QueryableRow` in `engine/query.rs`, `LivelinessRow`, `HeldTokens for SessionTables`) | their registries' entries |
| the session's own tokens (H9, steps D9a, D9b) | the application's tables, one holder for every bundle (`ObserverTables::held_tokens`): the session's one table set's rows on the cooperative engine, the registry the tables of the storage policies keep (`RegistryTables::local_tokens`) on the others; a peer's Interest is answered into that peer's staging (`TokenAnswers` in `PeerTables::token_answers`), under the staging's own bound and with its own count of refused chains | the observer's own `LocalTokenRegistry` field beside the tables, its region rows and line, its lend of no row on the lent and counted forms, the choice between two holders on every answer and drain (`held_tokens().unwrap_or(&self.local_tokens)`); the registry's bound of a staging it did not hold (`reply_quota`) and the observer's sum of the refusals it was handed |

The round of deliveries (`wz-capi-coop/src/round.rs`, `RoundDelivery::round`) is the one queue
left between a read and a callback. It is built only under `wz_round` (`wz-capi-coop/build.rs`:
`threads` where the form has no lock per value: a target without 8- and 64-bit atomics, or the
`WZ_COOP_VALUE_LOCKS=off` test leg). No build of the pico preset on a host with 64-bit atomics
has it.

## 2. Where each fact lies, by layer

Every wz body of the reports' symbol lists (each list sums to its area, so the lists are whole) is
summed over the areas it spans and placed in the layer of the crate whose function it is: the
session core (`wz-session-core`: L3, with L2 beside it), the cooperative engine (`wz-capi-coop`),
the port (`wz-capi-port`) and the doors (`wz-capi-pico` and the `z_*` / `zp_*` exports). A
body counts what it inlined, so this reads what each layer's own functions cost, not whose source
lines they hold. It is placed in the fact its function's path names (the declaration or retraction
of an entity, a key's hold, a face's set, a pending get's leg, a turn of the replay, the face
choice of a put); a held operation of the engine is placed by the operation it runs. The port
holds no body of its own in this reading: its operations are the engine's
(`<CoopEngine as SessionEngine>::...`); by the line tables its source holds 1,783, 1,867 and
13,996 bytes in the three cases.

Bytes as L3 / engine / port / doors, and in brackets the number of those layers that hold the fact:

| fact | client nostd | peer | api nostd |
|---|---:|---:|---:|
| entity tables (declarations, retractions, rows, delivery to their callbacks) | 6,968 / 8,653 / 0 / 5,922 (3) | 6,664 / 10,055 / 0 / 6,225 (3) | 20,573 / 31,262 / 1,239 / 21,815 (4) |
| counters (entity, key and request ids) | 37 / 0 / 0 / 0 (1) | 40 / 0 / 0 / 0 (1) | 40 / 0 / 0 / 0 (1) |
| keys (the key arena, the key expression declarations and their holds) | 2,734 / 1,598 / 0 / 7,475 (3) | 2,744 / 1,894 / 0 / 7,475 (3) | 2,744 / 3,560 / 0 / 7,586 (3) |
| shared key ids | not built | not built | not built |
| query plane (a peer's query to the queryables, the replies, a query kept) | not built | 0 / 0 / 0 / 0 | 11,202 / 12,441 / 0 / 15,970 (3) |
| pending gets (the get, its legs, its due time) | not built | 0 / 618 / 0 / 0 (1) | 7,016 / 19,412 / 0 / 14,847 (3) |
| round and deliveries | 0 / 994 / 0 / 0 (1) | 0 / 994 / 0 / 0 (1) | 0 / 5,952 / 0 / 0 (1) |
| declaration watches | not built | not built | not built |
| face reports (what a connectivity listener is told of the faces) | 0 / 193 / 0 / 480 (2) | 0 / 773 / 0 / 480 (2) | 0 / 5,257 / 0 / 22,531 (2) |
| replay (what a face that comes up is told again) | 0 / 2,624 / 0 / 0 (1) | 0 / 4,613 / 0 / 0 (1) | 0 / 7,104 / 0 / 0 (1) |
| which faces a publish goes to | 283 / 5,165 / 0 / 4,481 (3) | 283 / 8,061 / 0 / 4,710 (3) | 42 / 16,114 / 0 / 4,734 (3) |
| what each peer declared (the faces' sets) | 2,759 / 130 / 0 / 0 (2) | 5,301 / 1,195 / 0 / 0 (2) | 13,015 / 2,793 / 0 / 0 (2) |
| the registry around the tables (H6) | 336 / 765 / 0 / 0 (2) | 336 / 7,602 / 0 / 0 (2) | 4,760 / 13,782 / 0 / 0 (2) |
| everything else of the four layers (L0, L2, the open, the doors' objects) | 59,537 / 28,141 / 150 / 24,735 | 82,789 / 66,055 / 150 / 34,318 | 147,860 / 135,032 / 5,103 / 53,596 |

What the rows say:

- The replay, the round and the face choice are held once, in the engine: step 6 of the
  architecture moves them to L3 (6c, 6d); moving them removes nothing by itself.
- The doors' bytes of a fact are their own work on it (a key's canonization and its holds, a
  declaration's options and place, a sample's marshal), which section 3.2 of
  `docs/size/win-budget/size.md` designs; they are a second holder only where a door keeps a copy of
  what L3 keeps, which the subscriber's door does not.
- The facts held in three or four layers are the entity tables (every case), the keys (every
  case), the pending gets and the query plane (api). The registry is the one L3 fact whose second
  layer is nothing but a second holder.

## 3. What one feature costs, and what holding it once leaves

### 3.1 The steps between the cases

The four-layer sums of the explain reports (every area):

| case | wz | zenoh-pico | wz over zenoh-pico |
|---|---:|---:|---:|
| `pico-client-coop-nostd` | 198,987 | 170,500 | 28,487 |
| `pico-peer-coop` | 323,098 | 179,142 | 143,956 |
| `pico-api-coop-nostd` | 850,626 | 280,287 | 570,339 |

From the client case to the peer case wz grows by 124,111 bytes and zenoh-pico by 8,642. Of the
124,111, the rows of section 2's L3 facts are 18,466: the registry around the tables 6,837, what
each peer declared 3,607, the face choice of a publish 3,125, the replay 1,989, the entity tables
1,401, the gets 618, the face reports 580. The rest of the four layers is 70,749, and the runtime,
the codec and the language support 34,896: the read of several faces (`face_turn` +4,842,
`read_direct` +3,808, `wait_on_faces` +1,947, `open_links` +2,108), the scouting window
(`window_hellos` +14,427, `z_scout` +3,148, `z_hello_clone` +1,752), the accept side of the
handshake (`decode_accept_cookie` +2,286, `send_init_ack` +1,880), the receive of fragments and
control in place (`fragment_in_place` +3,967, `read_control_in_place` +2,812), the runtime's
multicast plan (+3,662). The peer step is L0 and L2, the driver lane's and the transport's; L3's
share of it is about a seventh. `docs/size/steps/peer-proportion.md` reads the same step owner by owner, and
parts its scouting from the `peer` step proper.

From the client case to the api case wz grows by 651,639 and zenoh-pico by 109,787. The L3 facts'
rows grow by 214,194 (entity tables 53,346, pending gets 41,275, query plane 39,613, face reports
27,115, the registry 17,441, what each peer declared 12,919, the face choice 10,961), the rest of
the four layers by 229,028.

### 3.2 Per feature

A feature's bodies, read in the sessions and doors areas of both libraries (the codec's are
apart), by layer, against zenoh-pico's bodies of the same job. "At most" is what holding the
feature in one layer can remove at the very most, every layer but its largest; "expected" is what
the rows of section 4 the feature has remove, each by its step's own expectation.

| case | feature | L3 | engine | doors | wz | zenoh-pico | at most | expected |
|---|---|---:|---:|---:|---:|---:|---:|---|
| client | subscriber | 3,329 | 4,056 | 2,787 | 10,172 | 5,978 | 6,116 | 300 to 700 (H2, H3, H4) |
| client | publish | 241 | 4,167 | 4,325 | 8,733 | 4,873 | 4,408 | none: the face choice is held once |
| peer | subscriber | 3,356 | 4,819 | 2,787 | 10,962 | 5,978 | 6,143 | 300 to 700, and a share of H6 |
| peer | publish | 241 | 6,538 | 4,555 | 11,334 | 4,873 | 4,796 | none |
| api | subscriber | 3,362 | 9,463 | 14,160 | 26,985 | 23,116 | 12,825 | 200 to 500 (H2, H3; the advanced plane keeps anchors) |
| api | queryable | 5,709 | 9,285 | 9,859 | 24,853 | 9,575 | 14,994 | H1, H2, H3, H5 of the kind, and H8 |
| api | liveliness | 8,792 | 9,687 | 5,581 | 24,701, the port's 641 among them | 10,824 | 15,014 | H9 |
| api | get | 5,035 | 11,660 | 11,424 | 28,119 | 7,429 | 16,459 | H7: the faces' legs and the due index beside the pending gets |
| api | publish | 0 | 12,935 | 2,835 | 15,770 | 12,587 | 2,835 | none |

What it shows:

- For the subscriber in the measured case the duplicated holders are a few hundred bytes of a
  4,194-byte excess. The rest is the size of bodies each layer runs once: L3's declaration
  (`Declaring::declare` 1,678 against `_z_register_subscription` 623), the door's declaration
  (`declare_subscriber_with` 1,409 and `z_declare_subscriber` 83 against `z_declare_subscriber`
  222), the engine's announcement and retraction (`declare_subscriber_on_wire` 1,522 and
  `undeclare_subscriber` 1,721 against `_z_declare_subscriber` and `_z_register_subscriber`
  849, `_z_undeclare_subscriber` and `_z_unregister_subscription` 666). The delivery is at par
  (`hand_row_by_row` 989, `pin_subscribers` 590 and `PinnedFanOut::new` 377, 1,956, against
  `_z_trigger_subscriptions_impl` and `_z_trigger_push` 2,046). Holding the subscriber once is
  right, and leaves most of its excess where S1 and section 3.2 of `docs/size/win-budget/size.md` find it.
- The features of three and four layers whose second holders are large are the api case's gets,
  query plane and liveliness, and the registry (H6) in the peer and api cases (7,938 and 18,542).
  Those are where folding into one layer is expected to remove kilobytes; each is measured before
  it is claimed.
- A feature added at the peer step costs wz mostly in L0 and L2 (section 3.1), which the thin
  driver (step 6) and the transport's lanes own, not L3.

## 4. What is still held twice

| # | fact | first holder | second holder | in the measured case | status |
|---|---|---|---|---|---|
| H1 | the id a declaration is numbered by | `SessionTables`'s `next_entity`, minted by `Declaring::mint` after the room and the key | none | no | gone (D1, D2) |
| H2 | which row an entity is | the row's handle (`Declared::handle`, generation-checked, P10), named across the port by the row's word (`EntityRow`) | none: the door keeps the row, and the entity id is read off the row (`SessionEngine::entity_id_of`) | no | gone (D4) |
| H3 | the key's text while a retraction is written | the row's `EntityKey` | none | no | gone (D3, D3q, D3t) |
| H4 | what keeps a key's declaration alive | the tables' count of the declaration (`KeyexprCount`) | none where no ABI makes an anchor: `KeyAnchor` is of no size without the port's `key-anchors`, which only the ABIs that retract by an object of their own name (the advanced subscriber's host, the Rust API) | no | gone (D5) |
| H5 | the callback protocol of a row | one record for every kind (`LatchedRow<S, A>` in `wz-capi-coop/src/engine.rs`) | none | no | gone (D6) |
| H6 | the session's L3 tables as a value | `SessionTables` and `PeerTables` in `wz-session-core` | `RegistryOf<H>` in `wz-capi-coop/src/engine/registry.rs`: the application's observer (`SlotObserverOf`, whose `tables` is the `SessionTables`), the faces' `FaceTables` (`peer`, `gets`, the due row), the holders' index and the written count; every operation reaches the tables through it | 1,101 bytes; 7,938 in the peer case, 18,542 in the api case | D7, read (6.6): what peer-rows R3 leaves of it |
| H7 | a pending get | each leg's entry in its face's table of pending gets (`FaceTables::gets`, `Requesters<ConsolidatingSink<LegSink, LegHold>>`); the tables' `PendingGetRow` is not built on this engine (6.3) | the get's own facts (mode, accepted key, deadline) once for each leg; the session's note of each leg went with H7a, the callback for each leg with H7b | no | D8: H7a, H7b, H7c1, H7c2a landed; H7c2b in part (the tables' row, the plane's queue); the rest of H7c2b, H7c2c (6.7), H7d (6.3) |
| H8 | a query kept past its callback | the queries' plane (`wz-session-core/src/query_plane.rs`, `FinalHold::kept`) | none: the engine keeps no copy, only the query's name across the port (`HeldQueryId`), read in 6.2 | no | not held twice |
| H9 | the session's own tokens | the application's tables (`ObserverTables::held_tokens`) | none; the tokens a lost face owes are kept apart (`OwedTokens`), read with D7 | no | gone (D9a, D9b) |
| H10 | a sample between a read and a callback | the read's frame | the round, under `wz_round` | no | D10 |

## 5. Target

Every row of section 4 has one holder, in L3: the session core's `SessionTables` and the faces'
peer tables, held by the engine under its one lock and reached by no wrapper of the engine's. A
row is named across every boundary by its handle (P10); the entity id is a field of the row, read
only where the wire names it. A declaration is numbered by the tables and refused in their one
order (room, key, id). An undeclaration names its retraction from the row it removes. A row keeps
an ABI's anchor only in a build whose ABI makes one. The engine (L0, step 6 of the architecture)
keeps the wait set, the timers and the read task, and calls L3.

## 6. Steps

Each lands on its own, is read on the case's sessions row and on the bodies its line names, and is
reverted when its row does not move by its expectation. The code names in 6.1 to 6.8 are those of
the tree each step landed on; the tables have since been carried on by
`docs/design/one-session-core.md`, which names what replaced them.

| step | holds once | status | files | expected, `pico-client-coop-nostd` | receive Ir | tests |
|---|---|---|---|---:|---|---|
| D1 | H1, the subscriber's | landed | `wz-capi-coop/src/engine.rs` (`declare_subscriber_on_wire`) | -15 to -40 (`declare_subscriber_on_wire` 1,522) | 0 | `entity_tables::a_subscriber_is_answered_the_id_its_row_was_numbered_by`, `entity_tables::a_full_subscribers_table_is_answered_before_an_id_is_asked_for` |
| D3 | H3, the subscriber's | landed | `wz-session-core/src/session_tables.rs` (`undeclare_entity`, `Undeclared`, `Retracting`), the engine's `undeclare_subscriber` | -20 to -150 (the engine's clone of the key and the drop of its count; the clone a kept row takes is the rare branch), read on `undeclare_subscriber` 1,721 and `SessionTables::undeclare_subscriber` 824 together | 0 | `session_tables::tests::a_subscribers_undeclaration_names_its_retraction_off_the_row_it_removes`, `a_subscriber_undeclared_while_its_callback_runs_names_its_retraction_past_the_row`; the retraction tests of `tests/held_keys.rs` and `tests/replay.rs` unchanged |
| D2 | H1, the queryable's and the liveliness subscriber's | landed | `declare_queryable_on_wire`, `declare_liveliness_subscriber_on_wire` | 0 (neither is built); -15 to -40 a kind where it is (`pico-client-coop`, the api case: the read of `next_entity` and its refusal branch) | 0 | `entity_tables::a_queryable_is_answered_the_id_its_row_was_numbered_by`, `a_full_queryables_table_is_answered_before_an_id_is_asked_for` and the two of the liveliness subscriber, one shared body each with the subscriber's (`CalledKind`) |
| D3q | H3, the queryable's | landed | `undeclare_retracted`, `RetractedEntity` (`wz-session-core/src/session_tables.rs`); the engine's `undeclare_queryable` | 0 (not built); the api case -20 to -150, as D3 read it for the subscriber | 0 | `session_tables::tests::a_queryables_undeclaration_names_its_retraction_off_the_row_it_removes`, `a_queryable_undeclared_while_its_callback_runs_names_its_retraction_past_the_row` |
| D3t | H3, the token's | landed | `RetractedEntity for TokenRow`, `undeclare_token`; the engine's `undeclare_liveliness_token` | 0 (not built); the api case 0 to -60 (the names are read once, in the tables; the row is no longer handed back whole) | 0 | `session_tables::tests::a_tokens_undeclaration_names_its_retraction_off_the_row_it_removes`; `tests/liveliness.rs` unchanged |
| D4 | H2, every kind at once | landed (6.4) | the port's `Declared` answers the row (`EntityRow`, the handle's bits on this engine, the id on an engine that has no rows); `undeclare_subscriber`, `undeclare_queryable` and the liveliness kinds take it; the doors keep it; L3's undeclarations by handle are there already | -150 to -300 (the walk of two tables by id), more where liveliness is built | 0 | an undeclaration by a row of an earlier generation finds nothing; one of a liveliness subscriber reaches its own table |
| D5 | H4 | landed (6.5) | the port's `KeyAnchor` as a type of no size where no ABI keeps an anchor | -100 to -200 text, 32 bytes a row of the region | 0 | the anchor test of `tests/liveliness.rs` kept on the build that keeps anchors; a size assertion of the row on one that does not |
| D6 | H5 | landed | `wz-capi-coop/src/engine.rs` (`LatchedRow<S, A>`, `RowCall<S, A>`, one `RowCallback` impl), `engine/query.rs` and `engine/liveliness.rs` (`QueryableRow`, `LivelinessRow` its instances); the subscriber's timestamp choice is the row's `shown` field, so its row is laid out as before | 0: the measured case builds the subscriber's instance alone, whose layout, constructor (out of line) and calls are unchanged; the api case 0 (each kind is still its own instance) | 0 | `closure_drops`, `queryable`, `liveliness`, `round` unchanged |
| D7 | H6 | read (6.6): its premise does not hold on this tree; read again on one that holds peer-rows R3b | the registry becomes the session core's (`wz-session-core`: the table set and the faces' sets, a face named by its set's handle) | -300 to -800; `pico-peer-coop` and the api case to be read (7,938 and 18,542 held now) | to be read: the receive's one look at its face's set is kept, and no call is added | the registry's tests move with it; `direct_receive`, `in_place` |
| D8 | H7 (H8 read as not held twice, 6.2) | H7a to H7c2c landed (6.3, 6.7, 6.8); the session's own leg's id and H7d to come | the note of each leg, then a callback for each leg, then the faces' copies of the get, then the snapshot's | 0; the api case by step (6.3) | 0; H7c read on the reply's receive | `get`, `local_query`, `queryable`, `snapshot`, `cancel` |
| D9a | H9: the answering apart from the holder | landed | `local_token.rs` (`TokenAnswers`), `peer_tables.rs` (`PeerTables::token_answers`), the observer's answer and drain | 0 (no liveliness); the api case 0 to -100 (the observer's sum of refusals and its `try_from`, read on `dispatch_event_among` and `answer_iteration_event`) | 0 (an Interest's path only) | `local_token::tests` (the staging's tests now stage through `TokenAnswers`, and `a_chain_that_does_not_fit_whole_is_refused_and_stages_nothing` reads the refusal it counts), `peer_tables::lent_tests::a_lent_peer_holds_a_liveliness_answer` (the refusal counted by the lent row's staging), `limits::tests::max_pending_declares_stated_refuses_the_next_chain_whole` (the quota reaches the staging through `PeerTables::limit_to`, and the observer reads the refusal off it) |
| D9b | H9: one holder | landed | `slot_observer.rs` (`RegistryTables::local_tokens`, `RegistryRows::local_tokens`, `ObserverTables::held_tokens` and `init_empty_at`; `ObserverRows` and the observer's field, region rows and line gone), `observer.rs` (the heap view reads the tables' registry), `local_token.rs` (the registry's region and counted forms gone), the coop engine's three callers of the observer's lent and counted forms and its region rows | 0 (no liveliness); the api case -100 to -400 (the observer's `LocalTokenRegistry<Region>` state, its region line, its lend of no row, its two `limit_*` calls, and the `HeldTokens` of `LocalTokenRegistry<Lent>`, whose vtable the `unwrap_or` named) | 0 | `slot_observer::lent_tests::a_lent_observers_tokens_are_a_registry_of_its_tables_lent_their_own_rows`; `limits::tests::max_local_tokens_*` (the token quota reaches the registry through `RegistryTables::hold_to`); `liveliness` |
| D10 | H10 | the MCU matrix | a lock per value on a target without 64-bit atomics (the kernel's), so no `threads` form keeps the round | 0 on a host; the MCU images' to be read | to be read on the MCU matrix | `one_thread`, `round` until they go |

With D1 and D3 the subscriber holds in L3 what L3 can hold without another lane's file: its id,
its row, its key, its retraction, its callback's life and its delivery. What is left of it is H2,
the port's identity of an entity; H4, the ABI's anchor; and H6, the registry around the tables.
With D2, D3q and D3t the queryable, the liveliness subscriber and the token hold their ids and
their retractions the same way: no kind's id is read ahead of its row, and every kind whose
retraction names its key reads it off the row it removes, by one undeclaration
(`undeclare_retracted`), so a kind added later implements `RetractedEntity` and costs nothing
more. The liveliness subscriber's retraction is its Interest's Final, which names no key.

### 6.1 D9, landed

D9's premise (`local_tokens` by `Presence`) held for one of the two facts `LocalTokenRegistry`
(`wz-session-core/src/declare/local_token.rs`) held: the session's own tokens, H9's second holder,
which the cooperative engine lent no row because its tables keep the tokens. The other, the
staging of a peer's liveliness Interest's answers and its bound (`MAX_PENDING_DECLARES`), is read
by every build that answers a peer whoever holds the tokens, so a field made absent by
`Presence` would have taken that bound with it. D9 is two steps:

- D9a. The staging and its bound are one value, `TokenAnswers`, and it is the peer's: a field of
  `PeerTables` in place of `pending_declares` and `token_interest_chains_refused`, as
  `FinalStage` holds its rows, its quota and its refusals, and as the subscriber plane's answers
  are held with their bound in `SubscriberPeer`. A value beside the observer's planes would have
  held one bound for the stagings of every peer, which is a bound of none of them. The staging is
  the one writer of its count of refused chains, so the observer no longer sums what the answer
  returns; `answer_iteration_event` and `answer_messages` return nothing, and the tests read the
  count off the staging. `PeerTables::limit_to` states the quota, as it states the subscriber
  plane's.
- D9b. Move 2 is not a `Presence`. Whether the session's tables keep its tokens is already a type,
  the bundle the sinks name (`ObserverSinks::Tables`); a presence chosen beside it answers the same
  question a second time, and the session's one table set without a tokens' table
  (`LivelinessPresence = Absent`) would have had no holder at all, the registry absent and the
  tables keeping none. The registry is a table of the storage policies' bundle instead
  (`RegistryTables::local_tokens`, lent by `RegistryRows::local_tokens`, held to its limits by
  `hold_to`), and `ObserverTables::held_tokens` names the one holder for every bundle, the table
  set answering for itself whether or not it keeps tokens. The observer's field goes, and with it
  its in-place write, its region rows and line (`ObserverRegionRows` loses its `LOCAL_TOKENS`
  parameter, `SLOT_OBSERVER_LINES` its line), its lent and counted forms (`ObserverRows`, which
  then wrapped the tables' rows alone, is gone: `lent` and `counted` take the tables' rows), and
  the registry's region and counted forms, which no bundle makes. The heap view reads
  `tables.local_tokens`; the tokio engine and the lwip drive register through it unchanged. The
  bundle of the storage policies is written field by field where it lies
  (`ObserverTables::init_empty_at`), so the observer's in-place write still holds one table at a
  time on its frame, the token registry among them.

The tokens a lost face owes (`OwedTokens`) are read with D7, whose faces' sets they would be rows
of.

### 6.2 D8, read

H8's premise does not hold in the code. The query a program keeps past its callback is a row of
the queries' plane already: `CoopEngine::keep` (`engine/query.rs`) asks the plane's holds
(`FinalHolds::keep`, `keep_again`, `release_kept`) and writes what the replies are built from
into the plane's row of that query's Final (`FinalHold::kept`, `KeptQuery`). What the engine
keeps is `HeldQueryId`, the link generation and the request id the row is found by, which is the
port's name of the kept query (`wz_capi_port::QueryHolder`), not a second record of it. Whether
that name should be the row's handle rather than a lookup by generation and id is H2's question,
one contract for every entity across the port, and goes with D4.

H7 holds: before H7a a get was recorded for each leg, in the engine's note, in each face's
requesters and in the deadline index (`Dues`), while the tables' row (`SessionTables::pending_gets`,
`PendingGetRow`) was not built on this engine. 6.3 designs the fold.

D4 is the façade lane's because the port's identity of an entity is one contract for every kind
and every engine: the cooperative engine, the tokio engine's port (`wz-capi-core/src/engine_port.rs`),
the router node's (`wz-capi-core/src/drive/router_node/engine.rs`) and the advanced subscriber's
test host each answer `Declared`, and each door keeps what it answers. Changed for the
subscriber alone it would be changed again for the queryable, the token and the liveliness
subscriber, each time in every engine; changed once with step 5, which takes the port out of the
library build (`arch-l4-facade` F7: the façade names L3's handles), the door keeps the L3 handle
itself.

### 6.3 H7, designed

Before H7a a get was recorded for each leg (a link's face, a group's, or the session's own
queryables'): the leg's entry in its face's table of pending gets (the request id, the Finals
owed, the deadline, the accepted key, a consolidating sink), the session's note of the leg (the
face, the leg's id and the fan that cancels it), the leg's callback row in the get plane, the
plane's held replies, and a leaf of `Dues` for each face's set. Each leg consolidated on its
own, which is right only for a get of one leg: zenoh consolidates over every Final of the query
and flushes once, at the last (`zenoh/src/api/session.rs` @ `if query.nb_final == 0 {`), and
zenoh-pico holds one pending query with its remaining Finals
(`_z_pending_query_t._remaining_finals`).

The facts held twice are the face and the entry's key, and the leg's id, in the entry and in the
note; the facts of the get itself (its mode, its accepted key, its deadline, its timestamp choice,
its callback) are held once for each of its legs. The target is zenoh's: a get is one row, the
tables' `PendingGetRow` (its request id, its accepted key, the Finals its legs owe, its deadline,
its callback), with its consolidation mode, its fan and its held replies (`SessionTables::held`,
by the get's handle); a face holds of a leg only what a face must, the get its Final counts against
and how many it owes, so a lost face ends its legs and the round of deliveries never meets a leg.
Four steps, each landing on its own:

| step | removes | reaches | expected | receive Ir |
|---|---|---|---|---|
| H7a | the session's note of each leg: the fan is a field of the leg's callback row (the get as its asker holds it: its callback, its timestamp choice, the fan that cancels it); a cancellation ends the first entry, over the faces' tables, whose sink's row is in the fan; a lost face's table is emptied as a set given back is; the close and the last handle empty every table | `pending_get.rs` (`PendingGet`, `PendingLegs`, `GetKind`, `SessionFaces::end_leg`, `LegTables::end_leg` go), `session_state.rs` (`SessionParts::PendingGets`, `note_pending` go), `get_plane.rs` (`GetCalls::Fan`, `LegRow::fan`, `GetPlane::in_fan`), `reply.rs` and `liveliness_get.rs` (`unregister_first`), the engine's four notes and their refusals, its close, its drop, its cancellation and the end's walk of the notes in every delivery that hands an end out, the arena's `pending legs` part and the region's rows of it | 0 (no get); the api case -200 to -600 text (the note's writes and refusals in `get_on_wire` and `liveliness_get_on_wire`, the walk in `deliver`, the close's and the drop's loops, `PendingLegs`' bodies) and 32 bytes a leg row of the arena (a note's 56 less the fan's 24 in the callback row) | 0: a reply is handed to its entry as before; the walk of the notes ran only where an end was handed out |
| H7b | a callback for each leg: the engine mints the get's callback once and every leg's sink holds a count of its row, so the leg rows are a row for each get, and the get is over when its one callback is dropped (the port's contract: "a get is over when the last callback it minted is dropped") | `get_on_wire`, `liveliness_get_on_wire`, `hold_leg` (`LegAsk` holds the opened row), `GetPlane::open_leg` and a hold of an opened row; the doors' count of legs read first | the api case: one mint for each get; the leg rows' table sized by gets, not by legs | 0 |
| H7c | the faces' copies of the get: the get is the tables' row (`GetPresence = Present` on this engine), its request id minted by the tables and carried by every leg, as zenoh and zenoh-pico carry one; its replies consolidated in the tables' held replies and flushed at its last Final, over every leg; its deadline in the row and the tables' watermark the one leaf of the index for queries (`Dues` keeps the snapshots' alone, or goes with H7d); a face's entry the get's handle and the Finals that face owes; the plane's held table and its leg rows go, the round's reply records holding the row's latch (P11) as a subscriber's do | `reply.rs` (the face's table of queries, its dispatch of a Response and a Final), `registry.rs` (`dispatch_reply`, `lend_reply`, `project_reply`, `take_reply`, `fire_reply`, `sweep_due_gets`, `Dues`), `get_plane.rs`, `round.rs`' reply records, the arena's gets parts | the api case: the faces' copies of the gate's key and of the deadline, the plane's held table and leg rows; kilobytes, to be read | must not grow: the request id carries the get's row as it carries the entry's now, and the Response's find is one look as now; read on the reply's receive before it lands |
| H7d | the snapshot's copies: a liveliness get's row in the same table, its Interest's id per face (an Interest id is the link's) and its DeclFinal counted as a query's Final | `liveliness_get.rs`, the registry's `claim_token`, `fire_token` | the api case, to be read | 0 |

What each step left:

- H7a. A leg is its entry in its face's table and its callback's row, and nothing besides: the
  session's note of each leg (`PendingGet`, `SessionParts::PendingGets`) and the arena's
  `pending legs` part are gone, with the `pending legs` row of
  `docs/size/steps/heap-native.md`'s table of first-use refusals.
- H7b. A get's callback is minted once, at its first leg, and every later leg holds a count of
  it, so a callback is dropped once every leg it served ended. The doors count callbacks, not
  legs, and needed no change.
- H7c landed as two steps. H7c1: the get consolidates over all its legs and ends once, whichever
  of its legs or its asker stands last. H7c2 (6.7): the get is the tables' row.

H7c changes what a program of a peer with two links sees of a `Latest` or `Monotonic` get: one
reply of a key over both legs, where it was handed one from each. That is the reference's
behaviour, held by `tests::local_query::a_latest_get_of_two_legs_hands_one_reply_of_a_key_over_both`.

### 6.4 D4, landed

An entity of the session's tables of declarations is named across the port by its row. The port's
`EntityRow` (`wz-capi-port/src/lib.rs`) is a word only the engine that wrote it reads: the
cooperative engine writes the row's word in its tables (`DeclaredRow::to_bits`, its table's code
above its handle's bits, `wz-session-core/src/session_tables.rs`), and an engine that keeps no rows
(the tokio engine's port, the router node, a test host) writes the entity id
(`EntityRow::by_id`, `Declared::by_id`). `declare_subscriber_on_wire`,
`declare_queryable_on_wire`, `declare_liveliness_subscriber_on_wire` and their link-set forms
answer `Declared<EntityRow>`, `declare_liveliness_token_on_wire` answers `EntityRow`, and
`undeclare_subscriber`, `undeclare_queryable` and `undeclare_liveliness_token` take it. The doors
keep the row (`DeclaredSubscriber::row`, `DeclaredQueryable::row`, `TokenState::row`,
`PlainQueryable::row`, the advanced subscriber's `Subscription` and `Token`, the zenoh-c plane's
cache queryable and token, the group node's held entities). The entity id is read off the row where
an ABI names it (`SessionEngine::entity_id_of`: `z_subscriber_id`, `z_queryable_id`, an advanced
subscriber's identity), so the door holds no copy of it; a closed session holds no row, and answers
the null id there, which is zenoh-pico's answer under its session check
(`vendor/zenoh-pico/src/api/api.c` @ `z_entity_global_id_t z_subscriber_id(`).

It departs from `arch-l4-facade.md` F5 in one point: the row is a value type of the port, not an
associated type of `SessionEngine`. The ABIs hold the engine as `Arc<dyn SessionEngine>` (the
zenoh-c plane, the group node, the advanced subscriber's host, the router node's port tests), and an
associated type would split that object type by engine; the word keeps one object type, and the
façade that names L3's handles with step 5 reads the same word.

On the cooperative engine an undeclaration reads its handle off the row's word
(`entity_handle::<K>`), with no walk of a table: the subscriber's and the queryable's walks of their
tables by id, enumerated for the row's rank, and the liveliness subscribers' walk ahead of the
subscribers' in `undeclare_subscriber` are gone, the rank read at the handle
(`Core::place_of`). A row of an earlier generation stands in no slot and retracts nothing; a row of
another table is no handle of the kind asked (`DeclaredRow::handle`), so the liveliness
subscriber's row reaches its own table (`CoopEngine::undeclare_liveliness_subscriber`) and no
other. The write filters were named by their rows' bits already (`row_id`, `row_of`).

No read takes any of it. Tests:
`session_tables::tests::a_rows_word_names_its_handle_in_its_own_table_alone` (red if the word leaves
out its table, or a handle is read off a row of another table);
`entity_tables::answers_the_id_its_row_was_numbered_by`, run for the subscriber, the queryable and
the liveliness subscriber (now also red if a row of an earlier generation retracts the entity that
took its slot, or the undeclared row still names an id);
`entity_tables::a_liveliness_subscribers_row_reaches_its_own_table_alone` (red if the liveliness
subscriber's row undeclares the subscriber holding the same handle's bits, or a queryable's
undeclaration takes a row of another table); `liveliness::a_history_subscriber_undeclared_from_its_history_is_let_go_of_before_its_declaration_returns`
(the callback finds its own row by the id the session hands out next); the router node's and the
tokio port's tests unchanged in what they hold, their ids read through `EntityRow::as_id`.

### 6.5 D5, landed

What a key keeps alive past its declaration is a capability of the port, `key-anchors`
(`wz-capi-port/Cargo.toml`), as the shared sinks are `shared-sinks`: it gates `WireKey::keeping`,
`WireKey::aliased_in`, the rest a key lends from what it keeps (`Suffix::Lent`) and the key's
`Keeps`. Without it `KeyAnchor` has no field, so the anchor every subscriber's, queryable's and
liveliness subscriber's row holds is of no size and has no drop, and a `WireKey` holds its name
alone. It is named where an anchor is made: `wz-ext-pubsub`'s `engine-host` (the advanced
subscriber's host, which the pico ABI's advanced plane and the zenoh-c ABI run), `wz-zenoh`'s port
dependency (the Rust API's keeps), and the cooperative engine's tests (`liveliness`'s kept name).
The pico preset without `advanced` builds none of it. The rest of `WireKey`'s forms another ABI
alone makes (`Suffix::Owned`) are `arch-l4-facade.md` F9's, on the same seam.

The anchor is touched by the declaration and the
row's drop alone. Tests: `wz-capi-port` `tests::an_anchor_is_of_no_size_where_no_abi_keeps_one`
(a build without `key-anchors`; red if the anchor or the key keeps an object's place);
`tests::a_kept_rest_is_lent_to_the_key` and `tests::a_kept_anchor_lives_until_what_the_key_kept_is_dropped`
with `key-anchors` (a row of `scripts/lib/nondefault-tests-gate.sh`); the cooperative engine's
`liveliness::a_tokens_kept_name_is_let_go_of_by_its_declaration_with_no_lock_held` unchanged, its
dev-dependency naming `key-anchors`.

### 6.6 D7, read

D7's premise as its row states it (the registry becomes the session core's: the table set and the
faces' sets, a face named by its set's handle) does not hold:

1. The faces' sets are `docs/size/steps/peer-rows.md` R3's. R3 takes the registry's sets out as a
   second table beside the face table: a face is a row of the face table and is named by that row,
   not by a set's handle; what the peers declare becomes relations with the face as a column,
   whose peer side is a trait of the session core; and what a set holds of the face's own (its
   staged replies, its Finals, its interests' answers, its queries' judge, its pending gets)
   becomes a part of the face's row (`docs/size/steps/peer-rows.md` 7.6). Moved into the session
   core ahead of R3, the sets would carry into L3 the shape R3 removes, named by the handle R3
   replaces.
2. R3a took the holders' composition out (`Holders`, `ManyHolders`, `OneHolder` and
   `RegistryOf<H>` gone, one `Registry` body). The sessions area of `pico-client-coop-nostd`
   read at `b5a09705b1` holds 403 B in `wz_capi_coop::engine::registry` (`dispatch_to` 102 of
   them, `rowless_over_zero`, `let_go`) against the 1,101 of section 2, so H6 in the client case
   is no longer a kilobyte item.
3. The application's half reaches the tables through `SessionParts::tables` and has no body of its
   own. What remains is the faces' sets as a second table beside the face table, which is R3b's;
   R3b waits on heap-native's relation, and D7 stays with it.

### 6.7 H7c2, designed on the reply's receive

**The receive before H7c2.** A peer's Response was read under the session's lock where its frame
lies, then handed past the lock to the face's table of pending gets, which walked every entry
comparing the id, while the get plane's capture found the leg's callback: five sections of the
plane's locks besides the session's, one inside another, none of them the reply's own work, each
the price of a get held apart from the tables. A Final was dispatched under the lock alone and
found the one entry its id names.

**The receive with H7c2.** Under the session's lock: the reply read as now; the get found by
its id in the tables (`SessionTables::pending_get`, the row the id carries, the id compared whole:
one look); its gate (`PendingGetRow::admits`); in mode `None`, or for an Err, a call begun on the
row's latch (`begin_reply`, P11, as a subscriber's); otherwise the tables' consolidation
(`consolidate_reply`, held by the get's handle), which begins the call of a reply it lets through.
The lock is let go of, the call made, and its end given back. No capture and no lock of a plane:
the code that holds the session's lock is the code that calls. A reply's receive is expected to
lose the walk, the face's second look for its place and the plane's five sections; a Push's is
untouched.

**Where each fact of a get lands.**

| fact | before H7c2 | with H7c2 |
|---|---|---|
| its request id | a serial of the face's or the group's counter over the row of the leg's entry in that face's table (`LegRid::Serial`), or the session's own (`local_requests`, `LegRid::Taken`): one id a leg | one id a get, minted by the tables over its row's index (`request_id_at(serial, index)`), carried by every leg and by the query the session's own queryables are asked; `mint_request`'s walk for an id no get holds, and `pending_get`'s walk, go |
| the key a reply must intersect | each entry's `ReplyAcceptanceStored`, a key a leg in the key arena | the row's `gate`, one key |
| its deadline | each entry's `deadline_ms`, each table's `due_ms`, a leaf of `Dues` a set | the row's `deadline`; the tables keep their earliest as gets come and go, as `ReplyRegistry::due_ms` is kept, the queries' one leaf; `Dues` keeps the snapshots' until H7d |
| its consolidation | each entry's `ConsolidatingSink` | a field of the row (`PendingGetRow::mode`), as zenoh keeps the reception mode in the query's state |
| what it holds back | the plane's `HeldReplies<LegId>`, and its `VecDeque` of what an entry gave up whole | the tables' `held` (`HeldReplies<PendingGetHandle>`); the queue goes unreplaced: no sink is handed a reply owned (`ReplySink::on_reply_owned` has no caller), so it is never written, and a reply `Latest` has no room for is handed on at once (`reply_hold::consolidate`'s `Refused`) |
| its callback, timestamp choice and fan | the plane's `LegRow`, held by count and by what stands | the row's callback record (`RowCallbacks::Reply` of `CoopRows`, a `LatchedRow` instance: the callback, `shown`, the fan), its life the latch's (P11) |
| the Finals it is owed | each entry's `remaining_finals`, and the row's count of what stands | the row's `legs`, and each face's count of the Finals it owes |
| a leg | an entry `Pending { rid, remaining_finals, deadline_ms, sink, accept }` | the get's handle and the Finals its face owes (a table of the session core's, `GetLegs`): what a lost face ends and nothing else |
| its end | `LegEnd`'s drop, `stand_down`, `EndedLegs` | the row's last leg (`end_leg`), its deadline or its cancellation (`end_get`) marks the row ended and lets no reply begin; the deliveries hand out what it held and its timeout (`timeout_reply` of the row's one id), then retire the row and drop the callback with no lock held |
| a reply of the session's own queryables | a capture of the plane's | the replier finds the row by its id under the lock and calls after it, as a peer's reply is called |
| a reply the round holds (`wz_round`) | a record with a count of the plane's row | a record with a begun call of the row, as a subscriber's records hold it |

**Steps.**

- H7c2a. The reply handed past the lock finds its entry in one look, the row its id carries read
  first and the id compared whole, as the Final's dispatch finds its entry.
- H7c2b. The get in the tables' row: its callback record, mode, gate, deadline and Finals in the
  row, its consolidation in the tables' held replies, its end a state of the row handed out by the
  deliveries; the get plane, its rows of callbacks, its ends, its held table and its capture are
  gone. A face's `Gets` is two tables of legs (`GetLegs`): its queries' under their request ids
  and its snapshots' under their Interest ids. A snapshot's row has mode `None` and accepts any
  key, so it keeps no key in the key arena, and its timeout is the row's, swept with the queries'.
- H7c2c. One id a get, and a face's entry the get's handle and the Finals that face owes (6.8).

**Rulings that hold.**

- The engine hands every reply and every Final of its faces itself, in both forms, so the face's
  legs and the tables' row meet under one hold with no fan between them: the session core's fan
  reaches a face's table of gets with `&mut self` of the observer that holds the tables, so
  nothing handed there could reach the tables' row.
- The snapshot moved onto the row in the same change as the queries, so no call type was ever
  written for the plane only to be taken out.
- A get's row keeps no anchor: a get holds no key of the ABI's, so
  `LatchedRow` takes what its row keeps of the key as a parameter (`LatchedRow<S, A, K = KeyAnchor>`)
  and a get's row is `LatchedRow<ReplyCallback, GetShown, ()>`: one row type, and no anchor paid
  per get where the ABI keeps keys. And a cancellation ends delivery: once a get's cancel returns its
  callback is handed nothing more, held, owed by a round or begun and not yet made, and only its drop
  runs, as zenoh and zenoh-pico end a get its asker undeclares; an end by answer or by deadline still
  hands what the get held back and its timeout. The two ends differ where a call is made, with no
  lock held and after the tables' row was retired: the call reads only the get's record (a call is
  where the record lies), so the record says how the get ended (`GetShown::cancelled`, set under the
  lock before the cancellation retires the row and read as each call is made), and the tables' row
  keeps the ends that leave it in place to be handed out (`GetEnd::Answered`, `TimedOut`). The
  cancellation then waits, as an undeclaration does, until no call of the get runs
  (`wait_for_get_release`); the session's close ends each get as a cancellation.
- The gets' table holds each kind of get to its own bound in one table, and a face's legs are
  bound by the kind of get they name, so a build whose snapshots outnumber its queries is not
  refused at its open and a session that states one query cannot hold a second in a snapshot's
  row.
- A get past its table is refused whole in its first hold, before any callback is made or leg
  minted, as zenoh-pico refuses a query it cannot register before it sends anything.
- A group's leg owes a Final of each member it holds when the get is asked; a link's leg and the
  session's own queryables' owe one.
- A get's end is noted in every dispatch's hold of the direct read, so a delivery hands out an end
  in the read that read its Final, not at the face's next look.
- The hand-out after the loss of a link that also ended the session reaches the session until the
  program's close has let go of it, as the retractions of the link's tokens are handed past the
  end.
- The test crate's router stand-in answers a tokens Interest itself where its session core does not
  (`answer_token_interests`, `all(liveliness, not(interest-answer))`), as a router answers one
  whatever its asker is built with; a build with `interest-answer` keeps the observer's own answer,
  so no Interest is answered twice.

**Whether an ABI shows a reply's request id: none does.** zenoh's `Reply` (`zenoh/src/api/query.rs` @ `pub struct Reply {`) holds its result and, behind
`unstable`, its replier's id; zenoh-c's accessors, as `crates/wz-capi-c/src/get.rs` implements
them, are `z_reply_is_ok`, `z_reply_ok`, `z_reply_err`, `z_reply_replier_id` and the
clone, loan, take and drop of a reply; zenoh-pico's `_z_reply_t` holds a `_z_reply_data_t` of
`_result`, `replier_id` and `_tag` (`vendor/zenoh-pico/include/zenoh-pico/net/reply.h` @
`typedef struct _z_reply_data_t {`), and
`crates/wz-capi-pico/src/get.rs` keeps the same accessors. `ReplyView::rid` is read inside wz
alone, by the tables that find a reply's get. So the timeout the deliveries hand out names the row's
id, which H7c2c makes the one id every leg carries.

### 6.8 What is left of step 4, and one id a get

No entity kind is held outside the tables: the subscriber, the queryable, the liveliness
subscriber, the token, the matching listener, the write filter and the get are rows of
`SessionTables`, and `wz-capi-coop` names none of `TargetKey`, `Resolved`, `KexprEntry`,
`QblEntry`, `TokenEntry`, `LiveSubEntry`, `MatchEntry`, `FilterEntry`, `InterestHold` or
`SharedLane`; the session's declared keys are the tables' (`SessionTables::keyexprs`). What is
left is H6's rest (6.6), H7c2c's last part, H7d and H10. The engine's own sessions bodies in the
client case are the open (`assemble` 3,095), the put (`put_on_links` 1,643), `lend_session`
(1,103) and the declarations' announcements: the per-body size of section 3.2, not a second
holder.

**H7c2c, the peers' legs.**

- A get's request id is its handle's word (`session_tables::request_of`: the index's low byte,
  the generation just above it, what is left of the index above both), so the find of a get by its id is one look with the generation
  compared. A row held again is named by another id, so an answer to the get it held before finds
  none; an id is held again only when its row's generation wraps.
- Every leg to a peer, a link's or a group's, carries the get's id; the link's and the group's
  request counters are not read by a get. A peer's Response is read through the tables' key gate
  and then found in the tables by its id, whatever face it came by, as zenoh-pico finds a reply's
  query among the session's by its id alone; a snapshot's row is never a Response's. A face's legs
  keep the id for its Finals and for the loss of the face.
- Tests: `session_tables::tests::a_request_id_names_its_get_and_no_later_get_of_its_row` (red if
  `request_of` drops the generation or the find ignores it),
  `a_get_whose_gate_is_too_long_is_refused_and_keeps_no_row`,
  `tests::get::a_gets_leg_carries_the_id_of_its_row` (the router stand-in records each Request's
  id: red if a leg carries an id its face counts), `session_tables::tests::a_responses_id_names_its_query`,
  `a_responses_id_never_names_a_snapshot`.
- Left: the session's own queryables' leg keeps its id (`local_requests`), since the hold of its
  Final is taken before the get's row is begun, so that a session with no Final free refuses the
  get whole; it moves when the row is begun ahead of that hold. A Final finds its leg in the face's
  table by a walk of that face's legs (each get has at most one there), as the id no longer
  carries the face's row.

## 7. The receive

None of D1 to D6, D3q and D3t is on the receive or the put; their receive instructions a message
are expected unchanged (about 3,073 in this reading; `docs/size/win-budget/size.md` section 8
reads 3,078). D2 changes two declarations, D3q and D3t two undeclarations, none of which a read
calls; the queryable's receive bodies (`next_queryable_reached`, `QueryableCall`) take none of
their code. D9a and D9b are on the receive of an Interest only, which the measured receive (a
Push) does not reach: `dispatch_event_among` calls the tokens' staging for every record as it
did, with the holder read off the tables instead of chosen between two, so a Push's path through it
is the event match that finds no Interest, unchanged.
D3 changes the undeclaration only: `undeclare_entity`, `Undeclared` and the engine's
`undeclare_subscriber`. `wire_of` and `retraction_of` became calls of one free function each,
which the receive reaches through neither: the receive's subscriber bodies (`hand_lent_push`,
`hand_plain_puts`, `hand_copied_records`, `hand_row_by_row`, `pin_subscribers`,
`PinnedFanOut::new`, `SubscriberRow::hand`, `SubscriberSink::call_ref`) take none of the code
D3 moved.

The receive already calls the program's callback from the row: the rows a key reaches are pinned
in one hold of the session (`pin_subscribers` into the frame's `PinnedSubscribers`), the lock is
let go of, and each call reads its sink where the row lies. No lane lies between the row and the
callback in a host build, so there is no copy to take off the receive. What lies there still
is per row reached: the latch's begin and end (P11) and the call's place in the frame's array,
against zenoh-pico's list of the subscriptions a key reaches (`_z_subscription_get_infos`), which
it takes under its lock as well. A walk that called each row as it found it would take the lock
once a row (`pin_next_subscriber`), which is more instructions with two subscribers or more, so
the array stays. The receive-side items of section 4 are H6 (the second look at the face's set
for its class, after `lend_push`, a constant where the key gate is open; section 8) and H10, each
read on the receive before it is claimed.

## 8. Read and not designed here

- A face's class is read in a second look at its set on each record the read hands out
  (`RegistryOf::peer_class` after `lend_push`, `take_subscriber_record`, `plain_put_key`). In a
  build of the open key gate `ClassId` has no value (`key_gate_open.rs`), so the look folds to a
  constant and costs nothing; only a closed key set pays it. Not a step of the measured case.
- The shape of the declaration and the undeclaration (the parts moved by value, the refusal paths)
  is design S1 of `docs/size/win-budget/size.md`; the write filter's row is S-FILTER there.
- The per-body sizes section 3.2 finds (L3's declaration, the door's declaration pipeline, the
  engine's announcement) are S1's and section 3.2 of `docs/size/win-budget/size.md`'s, read on the
  same bodies.
