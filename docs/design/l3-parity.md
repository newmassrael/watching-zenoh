# The L3 session's unpriced clusters at zenoh-pico's bytes (lane L3P)

Status: design, 2026-11-30, on `def2719abe`. It prices and steps the clusters of the L3 session job of
`pico-api-coop-nostd` (167,726 B against zenoh-pico's 54,576 B) that the closure analysis of
2026-11-30 found named by a design but priced and stepped by none: the record hand-off
(`RecordHand`), the delivery pass, the entity declare and undeclare, the put's routing, and the
engine's leftovers. Nothing here was built or measured by this lane.

**Measured** means read from the size ledger of the tree `def2719abe`: a body's whole bytes summed over
every area of `explain-pico-api-coop-nostd.json`, and, where a body is split into the calls inlined
into it, the split read from the same build's frames record (`frames-pico-api-coop-nostd.json.gz`:
each DWARF inline frame's address range, function and call line; a figure `f @file:line` below is the
bytes of the frames of `f` inlined at that call). zenoh-pico figures are its functions in the same
report (pin `6a881c21dad1`). **Estimated** means a figure this note derives: every target, every
written body and every step's range.

What this note does not take, so that no body is counted twice (the closure analysis's rule: one body,
one step):

- U1 (`docs/design/u1-one-session-core.md` on the U1 lane's branch; its sections are cited as "U1 3.3"
  and so on) S1 (the pump, `look`, `walk`, `face_turn`, `read_faces`, `hold_faces`), U1 R1 (the open's
  lend), U1 P1 (`<CoopEngine as SessionEngine>::declare_entity` 3,254 and the port's other
  forwarding), entity-machine E1 as the closure analysis's E-tell (`announce_row`, `retract_at`,
  `tell_in_one_lap`), E-rows (`RemoteDeclTable::dispatch_record_with_local`), U6 (`make_get_call`,
  the query responder, the reply holds), A (the group bodies named by group), and plan step G, which
  owns `link_of_row::{closure#1}::{closure#0}` 1,327 (the brief's "face closure"): it is listed in
  section 6 and priced by G.
- Where a step here waits on one of those, the table of section 7 says which, and prices only the
  bodies listed under it.

## 1. Readings

| cluster | wz bodies (measured, whole B) | wz B | zenoh-pico counterpart (measured B) | pico B |
|---|---|---:|---|---:|
| RecordHand | `CoopEngine::hand_lent` 11,486; `<DirectSink as EventSink>::record` 4,988; `SlotObserverOf::dispatch_record_but_samples` 2,235; `CoopEngine::let_go_of_drained` 1,486; `CoopEngine::hand_pinned::{closure#0}` 1,025; `<DirectSink as EventSink>::event` 526; `walk_lent` 449 + 23 + 11; `RecordsLent::dispatch` 418, `::dispatch_record` 415, `::owe_final` 400; `CoopEngine::hand_pinned` 399 | 23,861 | `_z_handle_network_message` 776, `_z_handle_request` 612, `_z_trigger_push` 212, `_z_trigger_reply_partial` 38, `_z_trigger_reply_err` 9, `_z_trigger_reply_final` 23, `_z_liveliness_process_token_declare` 98, `_token_undeclare` 16, `_declare_final` 35 | 1,819 |
| delivery pass | `CoopEngine::deliver::{closure#0}` 12,232; `call_queryables::{closure#0}::{closure#0}` 1,485; `call_queryables::{closure#0}` 1,084; `SessionTables::pin_queryables` 1,203; `SessionTables::pin_subscribers` 784; `Deliveries::within` 270 | 17,058 | data: `_z_trigger_subscriptions_impl` 1,908, `_z_trigger_queryables` 2,508, `_z_trigger_liveliness_subscriptions_declare` 245, `_undeclare` 220 (4,881); face events: `_z_connectivity_peer_connected` 413, `_peer_disconnected` 409, `_dispatch_link_put_for_peer` 636, `_dispatch_link_event` 300, `_dispatch_transport_event` 251, `_peer_event_data_copy_from_common` 121, `_clear` 105, `_alias_from_common` 58, `_peer_disconnected_from_transport` 105 (2,398); matching: `_z_write_filter_callback` 567; a get's end: `_z_trigger_query_reply_final` 284, `_z_pending_query_process_timeout_task_fn` 120, `_z_pending_query_process_timeout` 60 (464) | 8,310 |
| entity declare and undeclare | `CoopEngine::declare_row` 10,105; `CoopEngine::undeclare_row` 3,647 (+ its `{closure#1}` 101); `undeclare_retracted` 1,217; `EntityPlace::put` 1,049; `Declaring::keyed` 816; `SessionTables::admit_listener` 755; `undeclare_slot` 516; `SessionTables::local_declares` 458 | 18,664 | `_z_register_subscriber` 671, `_z_register_subscription` 682, `_z_declare_subscriber` 178, `_z_undeclare_subscriber` 577, `_z_unregister_subscription` 201, `_z_get_subscription_by_id` 90, `_z_register_queryable` 685, `_z_register_session_queryable` 530, `_z_declare_queryable` 186, `_z_undeclare_queryable` 550, `_z_unregister_session_queryable` 153, `_z_get_session_queryable_by_id` 146, `_z_declare_liveliness_token` 759, `_z_undeclare_liveliness_token` 389, `_z_register_liveliness_subscriber` 716, `_z_declare_liveliness_subscriber` 178, `_z_undeclare_liveliness_subscriber` 300, `_z_liveliness_send_declare_token` 204, `_z_liveliness_send_undeclare_token` 204, `_z_send_declare` 76, `_z_send_undeclare` 76, `_z_get_entity_id` 20, `_z_declared_keyexpr_declare_non_wild_prefix` 133 (7,704); the write filter's row, which `declare_row` also makes: `_z_write_filter_create` 1,195, `_z_write_filter_clear` 241, `_z_write_filter_session_unregister` 343 (1,779) | 9,483 |
| the put's routing | `CoopEngine::put_on_faces` 3,596; `CoopEngine::decide_put` 1,237; `put_on_faces::{closure#0}` 671; `CoopEngine::filter_active_in` 272; `CoopEngine::put_on_links` 240; `CoopEngine::decide_alone` 120 | 6,136 | `_z_write` 361, `_z_send_n_msg` 397 (the push's make, `_z_n_msg_make_push_put` 434 and `_del` 181, is the codec's) | 758 |
| engine leftovers | `<FaceLinkRow as Clone>::clone` 1,832; `Core::left_due_ms` 798; `OpenEndpoints::write_into` 405 and `write_text` 259; (`link_of_row::{closure#1}::{closure#0}` 1,327, G's) | 4,621 (3,294 without G's) | none: zenoh-pico keeps no session due (each task waits its own socket timeout), hands its config's locator texts to the open in place (`_z_config_get` 66), and copies a peer's event data once (counted in the delivery pass) | 66 |
| **sum** | | **70,340** (69,013 without G's) | | **20,436** |

The closure analysis compared the delivery pass with 4,881 (zenoh-pico's data delivery alone). The
measured body is mostly the hand-out of face changes, matching verdicts and the ends of gets (section 3),
whose zenoh-pico counterparts lie in `connectivity.c` and `filtering.c`; this note compares the cluster
with all of them (8,310) and leaves the closure analysis's job table as it is.

## 2. RecordHand

### 2.1 zenoh-pico's data flow

`vendor/zenoh-pico/src/session/rx.c` @ `_z_handle_network_message`: the transport decodes each network
message into one owned `_z_network_message_t` (every extension read in the same walk,
`_z_msg_ext_decode_iter`), and the session switches on its tag once: a Push to `_z_trigger_push`, a
Request to `_z_handle_request` (a second switch: a query to `_z_trigger_queryables`, a Put or Del to the
subscriptions and a Final sent back), a Response to `_z_trigger_reply_partial` or `_err`, a
ResponseFinal to `_z_trigger_reply_final`, a Declare to `_z_handle_declare_inner` (a switch on the
declaration's tag, each arm one call of the table that owns the fact), an Interest to
`_z_interest_process_interest`. The message is freed by the layer that took it. One switch per level,
one call per kind, no lock in the hand itself: each trigger takes the session's lock for its own lookup.

### 2.2 Where wz's 23,861 B are

From the frames record:

- `hand_lent` 11,486: `Registry::lend_record` 7,782 inlined (`reply::lend_response` 3,749, of it
  `lent_body` 2,538, `last_of_each_in` 384, `resolve_wireexpr_viewed_held` 355;
  `queries::pin_request_in_place` 2,227, of it `InPlaceQuery::of` 750, `read_envelope_extensions` 433,
  `read_two_z64_of` 351; `take_token_view` 405 and `claim_answering_token_view` 325;
  `mapping_spaces_over` twice, 241), `hand_query` 632, `tell_declaration` 504, `hand_token` 288,
  `owe_finals` 153, `hand_reply` 93; its own code 1,839.
- `<DirectSink as EventSink>::record` 4,988: `hand_record` 4,655, of it `hand_lent_push` 4,128
  (`SubscriberPeer::lend_in_place` 2,812, `PinnedFanOut::new` 391, `payload_cell` 355,
  `hand_row_by_row` 114); the group sink's `let_go` and `hold_again` 209.
- `dispatch_record_but_samples` 2,235: `take_control_of_record` 1,467, `planes_of_record` 736.
- `let_go_of_drained` 1,486 (the take closure 752, `lock` 142); `hand_pinned::{closure#0}` 1,025
  (`reverse` 190, `pop` 55, the per-kind `hand` 103, `pin_hold` 75; own code 403); `hand_pinned` 399.
- `event` 526 (`hand` 222, `let_go`/`hold_again` 193); `RecordsLent::dispatch` 418 and
  `::dispatch_record` 415 (each `owe_finals` 107 and `flush_pending_replies` 87 to 93 again);
  `owe_final` 400 (`with_holds` 261).

The extra bytes come from:

1. **The kind read four times.** `DirectSink::hand_record` (`crates/wz-capi-coop/src/engine/direct.rs`)
   matches the kind; `Registry::lend_record` (`engine/registry.rs`) matches it again for the face's
   set and a third time for the read; `hand_lent` matches the `Lent` it answered; a control record is
   dispatched by `planes_of_record` over every plane that might read it. zenoh-pico switches once.
2. **The record's body read in the hand**, 9,518 B: `lend_response` 3,749, `pin_request_in_place`
   2,227, `lend_in_place` 2,812, the token's claim and take 730. The codec's reader (plan step F's
   `read_response` 2,151, `read_request` 1,195, `read_push` 1,286, `MsgPutView::read_with` 1,911)
   reads the view; the hand then walks each extension chain a second time for the attachment, the
   source info and the timestamp (`reply/in_place.rs` @ `fn lent_body`: `ext_view::walked_from`,
   `last_of_each_in`). zenoh-pico reads every Push, Request and Response body and its extensions once,
   4,896 B in all (`_z_push_body_decode` and its extensions, `_z_request_decode`,
   `_z_response_decode`, `_z_query_decode`, `_z_reply_decode`, `_z_put_decode`, `_z_del_decode`,
   `_z_err_decode`, `_z_source_info_decode`, `_z_msg_ext_*`), counted in its codec.
3. **A lookup per kind**: `face_set` in three arms, `mapping_spaces_over` per arm.
4. **A lock per arm and a let-go per path**: every arm takes `live()` itself; the group's sink lets the
   session go and takes it again around every record (`DirectSink::let_go`, `hold_again`, 402 B over
   `record` and `event`).
5. **The Finals owed three times over**: three inlined `owe_finals` and two `flush_pending_replies`
   (561 B), and `owe_final` 400.
6. **The calls' end per table**: `hand_pinned` reverses its pinned calls before popping them, and
   `let_go_of_drained` walks a table under one lock take per row it lets go of.

The owned projection (`project_push`, `project_reply`, `hand_projected_query`, `hand_copied_records`)
has no frame in this image; nothing here steps it.

### 2.3 Target

**Amended by D1** (`docs/design/receive-one-reader.md`, sections 4.3, 6 and 8.6). The table of
function pointers by kind (`KINDS`) below is replaced by one `match` on the record's kind, each arm
the plane that reads it, and the owed list by the two phases of the producer: the rows pinned under
the lock, their calls made by the thread that pinned them after it lets the lock go. No record
returns owing (`Walked::Owed` is gone), and `RecordHand` is the receive's sink (`EventSink`) with
`reads_on`.

The hand is the one way the read half of a face row reaches the session half (U1 3.3, `RecordHand`).
One body, the kind as data:

```rust
/// What a record of a face hands the session: the calls it pinned, for the read to make with no
/// lock held before it reads on (U1's `Walked::Owed`).
pub trait RecordHand {
    fn record(&mut self, face: FaceHandle, record: &RecordView<'_>) -> Handed;
}

/// One entry per record kind, laid out at compile time; a kind the build has no plane for is
/// `drop_record`, so a build without `queryable` refuses a Request by its entry, not by a cfg arm.
struct KindEntry {
    apply: fn(&mut SessionState, PeerRef<'_>, &RecordView<'_>, &mut Owed) -> Handed,
    reads_peer: bool,
}
```

`record` takes the session's lock once, looks the face's peer up once (today the face's set by
`HeldFace`; after U1 K3 the heads in the face row), calls `KINDS[kind].apply`, and lets go. Each
`apply` is one call of the owner of its fact: a Push pins the subscribers its key reaches (section 3's
`pin`); a Request pins the queryables and owes its Final in the query's hold, once; a Response or a
ResponseFinal admits to the get's leg (U6's `admit_to`, not here); a Declare is the tables' (E-rows'
`RemoteDeclTable` body and the token's news); an Interest the interests'. The body's fields come from
the view: the reader's one walk of each chain marks the entries the delivery hands (attachment, source
info, timestamp, encoding, payload), so `RecordView` answers each by a slice and no chain is walked
twice. The calls pinned go to the session's owed list (section 3), whose hand-out makes and ends them.

### 2.4 Price (estimated)

| written body | low | high | zenoh-pico's for the same job |
|---|---:|---:|---|
| `RecordHand::record`: one lock, one peer lookup, one indexed call | 450 | 650 | `_z_handle_network_message` 776 |
| Push entry: key through the peer's mapping, pin | 150 | 250 | `_z_trigger_push` 212 |
| Request entry: key, pin, the Final owed once | 300 | 450 | `_z_handle_request` 612 |
| Response and ResponseFinal entries | 150 | 250 | `_z_trigger_reply_*` 70 |
| Declare entry and the token's news | 200 | 350 | the declare switch, `_z_liveliness_process_token_*` 149 |
| Interest and the dropped kinds | 50 | 100 | |
| the Final owed in the query's hold | 100 | 200 | |
| field accessors over the marked view | 400 | 900 | (in the codec) |
| the reader's marks in its one walk (codec bytes) | 300 | 800 | (in the codec's 4,896) |
| **sum** | **2,100** | **3,950** | 1,819 + the codec's share |

The hand proper (all but the marks) is 1,800 to 3,150 against 1,819: the bar (1.2x, 2,180) is met at the
low end and missed by up to 970 at the high end. Where the rest would come from if the step reads high:
the Response and ResponseFinal entries are one entry over the leg (the Final is a reply of no body), and
the Final's owing lives in the query's hold alone.

## 3. The delivery pass

### 3.1 zenoh-pico's data flow

`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`: under the session's
lock, the key resolved (`_z_get_keyexpr_from_wireexpr`) and the subscriptions it reaches taken as one
reference-counted vector (from the LRU cache, or by a walk of the list), the lock let go; one sample
made; each callback called with it (a copy for all but the last); the vector dropped, which drops a
subscription undeclared meanwhile after its last call. `_z_trigger_queryables` does the same for the
queryables with the query. A face event is dispatched by the transport's task as the peer comes or
goes (`connectivity.c`), a matching verdict by the write filter's callback (`filtering.c`), a get's end
by the timeout task or the Final (`query.c`).

### 3.2 Where wz's 17,058 B are

- `deliver::{closure#0}` 12,232 is `hand_out_entered` (`crates/wz-capi-coop/src/engine.rs` @
  `fn hand_out_entered`), whose passes each read their own word and take the lock their own way: the
  face changes `next_face_change` 7,928 (`Core::take_face_change` in `engine/told.rs`; of it the group
  members' `first_untold` 1,999 and `take_untold` 2,778, read off each group's member rows; the face
  places' `take_first_untold` and `let_go_if_spent` 445; the face plane's claim, tell and sink about
  1,050), the ended gets `hand_out_ended_gets` 1,941 (a cursor walk of the tables per hold), the
  matching verdicts `owed_matching` 677 and `take_owed_matching` 298, and about 1,390 of words, drop
  glue (the `FaceLinkRow` and sinks each pass moves) and the reentrancy guard.
- `call_queryables::{closure#0}` 1,084 (`hand` 450, `reverse` 209, `pin_queryables` 82, `pop` 76) and its
  inner closure 1,485 (`run_queryable` 1,433): the queryables' own walk of their pinned calls, beside the
  subscribers' (`hand_pinned`, section 2).
- `pin_queryables` 1,203 (its per-row closure 692, `reaches` 140) and `pin_subscribers` 784
  (`fan_reaches` 334, `begin` 129): one pin per kind over the one table that already holds every kind
  of listener (`SessionTables::subscribers`, `ListenerKind`).

The extra bytes come from five queues of owed calls with five hand-out passes (round, face changes,
matching, declaration watches, ended gets), two pinned walks (subscribers, queryables) each reversing
its calls, the face changes kept apart per group member, and the event row copied out by value
through every pass.

### 3.3 Target

**Amended by D1** (`docs/design/receive-one-reader.md`, sections 4.3, 4.4 and 6). There is no owed
list and no hand-out pass: every producer (a record's dispatch, the look, a timer) pins under the
session's lock and calls after it lets the lock go, on its own thread. A sample and a token are
handed out by one body for every source (`engine/pinned.rs` @ `fn call_pinned`, D1.11), and an
undeclared row is let go of on its own count of calls in flight (D1.6).

One owed list per session, written under the session's lock by whoever made a call owed, read by one
hand-out:

```rust
/// A call the session owes the program, made with no lock held. Bounded by the rows that can hold
/// a call (entity rows, gets, matching listeners, face rows), so writing one refuses nothing.
struct OwedCall {
    kind: CallKind,   // Sample, Token, Query, Reply, GetEnd, Matching, FaceUp, FaceDown, DeclWatch
    row: RawHandle,   // the row whose latch the call was begun on
}
```

`hand_out(handed)` takes the owed calls under one lock (each begun on its row's latch), lets go, makes
each through `CALLS[kind]` (one entry per kind, as `KINDS` in section 2) and ends it; the rows whose last
call ended are let go of by one walk of the one entity relation keyed by its kind column, and of the
gets (`release_drained(kind)`). A face change is owed by the look that changed the face's life (the
face row's `told` mark, U1 3.2) and its event read at the call from the face row, a plain value
(section 6), so no pass copies a row. The group's members are face rows after U1 S2 (twin-sessions B2),
so their changes are owed as any face's. One `pin(kind, key, class, owed)` walks the relation's rows of
one kind. `Deliveries::within` stays: a callback that steps the session hands nothing out inside itself.

Kept, each held by a test today: a callback runs with no lock and sees the session as the records before
it left it (`tests/direct_receive.rs`); a row undeclared during its call keeps its slot until its last
call ends and its callback is dropped once (`tests/closure_drops.rs`); face changes are told in the
order the face table made them and a departed place is given up only once its departure is told
(`tests/faces.rs`, `engine/told.rs` @ `fn place_is_spent`); a pin that does not reach the table's end
is taken up again where it stopped (`engine/pinned.rs` @ `fn hand_pinned`).

### 3.4 Price (estimated)

| written body | low | high | zenoh-pico's for the same job |
|---|---:|---:|---|
| `hand_out`: one take, the calls, their ends | 500 | 800 | the call loop of `_z_trigger_subscriptions_impl` |
| `CALLS`: Sample, Token, Reply entries | 280 | 450 | |
| Query entry (`run_queryable`: responder, answer, the hold let go) | 800 | 1,100 | the call part of `_z_trigger_queryables` |
| GetEnd entry (timeout reply or the callback's drop, legs forgotten) | 400 | 600 | 464 |
| Matching entry | 150 | 250 | 567 |
| FaceUp and FaceDown entry, the look's `told` mark | 400 | 700 | 2,398 |
| `release_drained` by kind | 200 | 350 | |
| `pin` by kind | 500 | 800 | the lookup of `_z_trigger_subscriptions_impl` and `_z_trigger_queryables` |
| `Deliveries::within` | 150 | 270 | |
| **sum** | **3,380** | **5,320** | 8,310 (data alone 4,881) |

The sum holds the call ends section 2 deletes (`hand_pinned`, its closure, `let_go_of_drained`, 2,910
measured), so the cluster after its steps is 3,380 to 5,520 with D3b's member column (section 7),
under zenoh-pico's 8,310 and within 1.2x of its data delivery alone (5,857).

## 4. Entity declare and undeclare

### 4.1 zenoh-pico's data flow

`vendor/zenoh-pico/src/net/primitives.c` @ `_z_register_subscriber`: the next entity id; the
subscription's struct (callback, drop, origin, the key with its declared prefix,
`_z_declared_keyexpr_declare_non_wild_prefix`) moved into a new reference-counted value and pushed on the
session's list under its lock (`_z_register_subscription`, which also tells the write filters of a
local subscriber); the Declare made from the key's wire form and sent to every peer
(`_z_send_declare`), the registration undone if the send fails. `_z_undeclare_subscriber`: the row found
by id, the Undeclare made (a client names no key) and sent, the row removed from the list, then a wait on
the sync group until the callback is dropped. Queryables, tokens and liveliness subscribers repeat the
same shape, each in its own functions: four copies of one flow.

### 4.2 Where wz's 18,664 B are

- `declare_row` 10,105: the closure that `live_on_link` runs under the faces' send places (9,367,
  its frame's home `engine/direct.rs`) holds `SessionTables::declare_entity` 4,458, which inlines
  one function per kind whole: `put_filter` 1,691 (the write filter's own table and row),
  `declare_queryable` 578, `declare_liveliness_subscriber` 564, `declare_subscriber` 456,
  `declare_token` 397, each its own `admit_listener`, `put_listener` and `retag`; beside it the group's
  `ask_filter` 497, `lent_key` 495 (the key read back from the row it was just put in),
  `settle_faces` 187.
- `undeclare_row` 3,647: its closure 3,243 holds `retract_from_group` 1,048 (each group retracted
  from its row), `SessionTables::undeclare_row` 759, `end_liveliness_ask` 301, `entity_of` 216,
  `settle_faces` 197, `retraction_of` 138.
- `undeclare_retracted` 1,217 (`read_row` 480: generic over the row type), `EntityPlace::put` 1,049
  (the row's make closure 481, `insert` 169, `holds` 88), `Declaring::keyed` 816 (`entity_key` 570),
  `admit_listener` 755 (`admit_if` 346, `subscriber_kind_has_room` 217), `undeclare_slot` 516,
  `local_declares` 458 (two walks of the table, 333).

The extra bytes come from: the kind turned into code twice (the engine's `RowOrder` to `EntityAsk` arms
and the subscriber's admission before the order is taken apart, then the tables' per-kind
`declare_*`), the write filter as a second table with its own insert, the groups' asks and
retractions as loops of their own inside both bodies, the key's declarations counted when the key is
admitted and held again when the row is put, and the retraction read by a function generic over each
row type.

### 4.3 Target

One declare and one undeclare in the session's tables, the kind a column of the one relation
(entity-machine E3's form, which the table already has for the four listener kinds) and a row of a
const table:

```rust
/// What a kind of entity is, read once by the one declare and the one undeclare.
struct KindFacts {
    bound: usize,          // the kind's own bound inside the one table
    announced: bool,       // told to the faces as a declaration (false: a liveliness subscriber's Interest)
    counts_local: bool,    // a matching listener of its plane counts it
    retraction: RetractionForm,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    pub fn declare(&mut self, kind: EntityKind, key: &str, form: KeyForm, facts: RowFacts,
                   listener: Listener<F>) -> Result<Declared, Refused<Listener<F>>>;
    pub fn undeclare(&mut self, row: DeclaredRow) -> Option<Undeclared<TakenRow<F>, P::Key>>;
}
```

`declare`: the kind's room, the key admitted with its declarations' holds counted once, the id minted,
one insert of the row (the write filter and the matching listener are kinds of the same relation, their
payload a column of their own). The engine's `declare_row`: one take of the session, `tables.declare`,
the one tell (E-tell) over the face rows, the matching listeners owed a verdict (section 3) when
`counts_local`. `undeclare`: the row removed (kept, retired, while a call of it runs), its retraction
read by its kind's form, its holds let go; then the one tell's retraction, and the wait for the last
call (P11) as today.

### 4.4 Price (estimated)

| written body | low | high |
|---|---:|---:|
| engine `declare_row` (take, declare, tell, owe) | 900 | 1,400 |
| engine `undeclare_row` (take, undeclare, retract, owe, wait) | 500 | 800 |
| tables `declare` (room, key holds once, id, insert) | 900 | 1,300 |
| tables `undeclare` (remove, retraction by form, holds let go) | 600 | 900 |
| `local_declares` by kind | 150 | 250 |
| `KINDS` (read-only data) | 50 | 100 |
| the group's asks once groups are face rows (E2) | 0 | 300 |
| **sum** | **3,100** | **5,050** |

Against 9,483 (7,704 without the write filter): 0.33x to 0.53x. zenoh-pico's figure is four copies of one
flow, each with its allocation, list push and sync group; the wz form is one body.

## 5. The put's routing

### 5.1 zenoh-pico's data flow

`vendor/zenoh-pico/src/net/primitives.c` @ `_z_write`: QoS from the call's options; when the destination
admits a remote, the key's wire form (`_z_declared_keyexpr_alias_to_wire`), one Push made (Put or Del),
`_z_send_n_msg`; when it admits the session itself, `_z_session_deliver_push_locally`.
`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_send_n_msg`: by the transport's type; a client sends
on its one link, a peer takes the peer list's lock and writes the message to every peer
(`_z_transport_tx_send_n_msg`, the transport's job). The write filter's answer is read by the door before
`_z_write`. 758 B.

### 5.2 Where wz's 6,136 B are

- `put_on_faces` 3,596: its own code 1,558 (three forms of a put, `PutBy::Options`, `Plain(Some)` and
  `Plain(None)` with its plan, each building its `(kind, meta, send, head, plan_at, planned)`; the
  answer protocol `Asked`; the groups' branch for a session whose faces all rest), `on_face_legs` 496,
  `keep_plan` 282, `leg_of` 267, `mark_faces_up` 212, `put_on_groups` twice 313, `any_awake` 114.
- `decide_put` 1,237: own code 440, `planned_put` 278, `write_filter_row_open` 208, `filter_row` 96.
- `put_on_faces::{closure#0}` 671 (`send_leg_alone` 630), `filter_active_in` 272, `put_on_links` 240
  (the statement check, droppable and remote, the answer's match), `decide_alone` 120 (the take of its
  own when no leg answered).

The extra bytes come from three forms of one put, an answer protocol written for the build whose faces
share one send place (`not(wz_face_places)`) that the twin keeps beside its own one-take decision, the
plan of a plain put kept and read in two bodies, and the groups as a second path.

### 5.3 Target

One put form, decided once under one take, its legs written per face row:

```rust
/// What a put is: the door makes it once, a plain put's parameters its metadata.
pub struct Put<'a> { key: &'a str, wire: &'a WireKey, payload: Payload<'a>, meta: PushMetadata,
                     filter: Option<FilterId> }

impl<P: SessionParts> SessionState<P> {
    /// Under the session's lock: the filter's answer, the destination, the leg made once, the faces
    /// it goes to. The caller sends the leg through each face's send place (U1 K4).
    pub fn put(&mut self, put: &Put<'_>) -> Result<PutLegs<'_>, Answer>;
}
```

The plan of a plain put stays a column of its filter's row, read once in `put` and kept there, only
if `tests/plain_put.rs`'s counts read again at the step show it still saves the session a search per
put; else it goes. Congestion (`face_send::droppable`, the session's lock tried and a droppable put
dropped on each face's place) stays as `tests/congestion.rs` holds it.

### 5.4 Price (estimated)

| written body | low | high |
|---|---:|---:|
| `SessionState::put`: answer, destination, leg, face set | 500 | 800 |
| the plan, read and kept in one body (0 if it goes) | 0 | 300 |
| the faces' legs written per face row, groups as face rows (P2) | 200 | 400 |
| **sum** | **700** | **1,500** |

Against 758 (bar 910): met at the low end, with the plan gone; missed by up to 590 at the high end. The
send per face (`send_leg_alone`) is the transport's (`_z_transport_tx_send_n_msg` 1,365 in zenoh-pico),
kept out of line where it is and counted there.

## 6. Engine leftovers

| body | where its bytes are | target | prerequisite |
|---|---|---|---|
| `<FaceLinkRow as Clone>::clone` 1,832 | the derived clone of `RowEnds` (four variants), `LentEnd` and `RowTextOf` (`crates/wz-session-core/src/face.rs`), whose `Spilled(String)` variant clones a heap string (182) in an image that takes no heap after its open; plus the row's drop glue in every pass that moves it | the row a plain value (`Copy`) in a build without a heap engine: `RowTextOf::Spilled` and `RowEnds::Written` compiled only where a heap engine or a snapshot reader builds them; a locator longer than the row refused at the face's arrival, as an engine that reserves its memory refuses it today. 0 to 100 | none |
| `Core::left_due_ms` 798 | `quiet_due_ms` 532 (the earliest of the gets' deadline, each link's due, the tickers, the groups) and a cache of it keyed by `due_inputs` 116 | the core's `due_us()` reading the face rows' `due_us` column and the bookkeeping's (U1 3.3): no cache. 150 to 300 | U1 K3 |
| `OpenEndpoints::write_into` 405, `write_text` 259 | the endpoint texts copied from the ABI's config into rows the open lent, per role, each refusal mapped to its role and row | the region plan (U1 R1) lays the texts' column and its walk writes them, one loop; the refusals by role and row kept. 150 to 250 | U1 R1 |
| `link_of_row::{closure#1}::{closure#0}` 1,327 | `write_src` 484, `write_dst` 460, `write_group_text` 212 | plan step G's (closure analysis 3.3); after L1 its input is a plain row, its price G's | G |

## 7. Steps

Each step is one commit that deletes its old path, keeps every test, adds the tests named, and is read on
main's explain at its SHA: taken back if its bodies do not fall. A test file named `tests/...` below is
in `crates/wz-capi-coop/src/tests/` unless a crate is named. "Deletes" are measured whole bodies or
measured inline frames; "writes" are section 2 to 6's estimates.

| step | change | deletes (measured B) | writes (est. B) | net (est. B, high / low) | prerequisite | tests that pin it |
|---|---|---:|---:|---|---|---|
| **H1** | `RecordHand::record`: one switch, one peer lookup, one lock per record; `KINDS` entries | `hand_lent`'s own code and per-kind glue, `DirectSink::record`, `event`, `walk_lent` (3), `RecordsLent::dispatch`, `dispatch_record`, `owe_final`, `dispatch_record_but_samples` (all of section 2.2 but H2's reads and D1's call ends): 11,433 | 1,400 to 2,250 | -10,033 / -9,183 | none of U1; lands before U1 S1, which then moves one body | `tests/direct_receive.rs`, `tests/in_place.rs`, `tests/queryable.rs`, `tests/get.rs`, `tests/liveliness.rs`, `tests/decl_watch.rs` (all in `crates/wz-capi-coop/src/tests`); new: a record of each kind takes the session's lock once and looks its face up once (the engine's `takes` and `lookups` seams); a record of a kind the build has no plane for takes no lock and hands nothing |
| **H2** | the reader's one walk marks the delivered entries; the hand reads fields off the view | `lend_response` 3,749, `pin_request_in_place` 2,227, `lend_in_place` 2,812, token claim and take 730: 9,518 | 700 to 1,700 | -8,818 / -7,818 | none of U1; written on plan step F's readers (F1, F3) where they have landed | `tests/in_place.rs`, `tests/timestamps.rs`, the unit tests of `reply/in_place.rs` and `pubsub/in_place.rs`; new: for each body kind and every order of its chain's entries, the fields the view hands equal the owned decode's; an unknown mandatory extension is still refused (`ext_admit`) |
| **D1** | one owed list and one hand-out, `CALLS` by kind, `release_drained` by kind | `deliver::{closure#0}` but its face changes (4,304), `call_queryables`' two closures 2,569, `let_go_of_drained` 1,486, `hand_pinned` and its closure 1,424, `Deliveries::within` 270: 10,053 | 2,480 to 3,820 | -7,573 / -6,233 | H1 | `tests/closure_drops.rs`, `tests/direct_receive.rs`, `tests/local.rs`, `tests/get.rs`, `tests/decl_watch.rs`, `tests/queryable.rs`; new: the calls owed by one record are made in the table's order, each ended once; a row undeclared by its own call is let go of after that call ends; a get ended by its deadline is handed its timeout once and its callback dropped once |
| **D2** | one `pin(kind, key, class, owed)` over the relation | `pin_subscribers` 784, `pin_queryables` 1,203: 1,987 | 500 to 800 | -1,487 / -1,187 | D1 | `tests/entity_tables.rs`, `tests/local.rs`, `tests/liveliness.rs`; new: a pin of one kind takes rows of that kind alone, in table order, and resumes where a pin past the bound stopped |
| **D3a** | face changes owed by the look; the event read at the call from the face's record | the face places' part of `next_face_change` (7,928 less D3b's 4,777): 3,151 | 400 to 700 | -2,751 / -2,451 | none (today's `Face::untold`); U1 K3 moves the mark into the face row's `told` | `tests/faces.rs`, `crates/wz-capi-pico/tests/observation_links.rs`; new: changes of two faces told in the order the face table made them; a departed place given up only after its departure is told; a face refused for places that all owe a departure, observed by its outcome (the counter of such refusals withdrawn: nothing read it) |
| **D3b** | a group member's changes owed as a face row's | `first_untold` 1,999, `take_untold` 2,778 inlined in `deliver::{closure#0}`: 4,777 | 0 to 200 | -4,777 / -4,577 | U1 S2 and twin-sessions B2 (members as peers of a group row) | `tests/group.rs`; new: a member's arrival and departure told once, ordered with the unicast faces' |
| **E1** | one declare and one undeclare in the tables, `KindFacts`; the write filter a kind of the relation | the cluster less E2's frames: 16,818 | 3,100 to 4,750 | -13,718 / -12,068 | none of U1 (entity-machine E3's table has landed); E-tell is the tell it calls | `tests/entity_tables.rs`, `tests/closure_drops.rs`, `tests/held_keys.rs`, `tests/liveliness.rs`, `tests/local.rs`, `crates/wz-session-core/src/session_tables/tests.rs`; new: each kind refused by its full bound hands its callback back and spends no id; a key whose declaration's holds are full refuses with nothing kept; a build without `queryable` or `liveliness` refuses that kind by its `KindFacts` row |
| **E1k** | E1's first step: a request's key step and its entity under one take of the session, as zenoh-pico's `_z_register_subscriber` declares the key and registers the entity in one call; `CoopEngine::declare_entity` and `declare_filtered` override the port's bodies (`declare_request::declare`, `declare_filtered`), which take the session twice with a `KeyHold` between; the port keeps them, and the rule that no engine overrides them, for an engine that declares a key apart, its key step one shared reading (`OwnKeyStep`, `OwnDeclaration`) | `declare::<CoopEngine>` 2,955, `declare_filtered::<CoopEngine>`, the port's key step and settle for the engine, the refused hold's `release_keyexpr` take: measured at its landing | 300 to 900 | measured at its landing; no growth of the pico or the Windows release accepted | none | `tests/held_keys.rs`; new: a request that declares its key takes the session as often as one on a key the caller declared (`takes`), for an entity and for a write filter; a refused entity gives back only the hold its key step took; the port's key step names what declares a prefix already |
| **E2** | the groups' asks and retractions through the one tell over face rows | `ask_filter` 497, `retract_from_group` 1,048, `end_liveliness_ask` 301 (frames): 1,846 | 0 to 300 | -1,846 / -1,546 | U1 S2, entity-machine E1 | `tests/group.rs`, `tests/replay.rs`; new: a group's face row is told an entity's declaration and its retraction once |
| **P1** | one put form decided once (`SessionState::put`), the plan read once or gone | `put_on_faces` but its face and group legs, `decide_put`, `put_on_links`, `decide_alone`, `filter_active_in`, the closure: 5,001 | 500 to 1,100 | -4,501 / -3,901 | none of U1 | `tests/plain_put.rs` (its counts of takes and peer looks, read again), `tests/congestion.rs`, `tests/local.rs`, `tests/one_face.rs`; new: a publish stating what the engine does not honour sends nothing; a held-back filter sends nothing and answers `Suppressed`; a plain put a local subscriber wants goes the general way |
| **P2** | the legs written per face row through U1 K4, groups as face rows | `on_face_legs` 496, `put_on_groups` 313, `mark_faces_up` 212, `any_awake` 114: 1,135 | 200 to 400 | -935 / -735 | U1 K4, U1 S2 | `tests/congestion.rs`, `tests/group.rs`; new: a put to two up faces and a group writes one leg per row, a stale row's leg answers `WriterGone` |
| **L1** | `FaceLinkRow` a plain value where no heap engine is built | `<FaceLinkRow as Clone>::clone` 1,832 | 0 to 100 | -1,832 / -1,732 | none | `tests/faces.rs`, `crates/wz-capi-pico/tests/observation_links.rs`; new: a locator past the row refused at the face's arrival; a compile-time check that the row is `Copy` in the build without a heap engine |
| **L2** | `due_us()` read off the face rows, no cache | `left_due_ms` 798 | 150 to 300 | -648 / -498 | U1 K3 | `tests/step.rs`, `tests/program_clock.rs`, `tests/redial_wait.rs`; new: the due is the least of the rows' and the gets' deadline and moves when a row goes |
| **L3** | the endpoint texts laid by the region plan's walk | `write_into` 405, `write_text` 259 | 150 to 250 | -514 / -414 | U1 R1 | `tests/region.rs`, `tests/arena.rs`; new: an endpoint past its row refused by its role and its row of the config |
| **sum** | | **69,013** | **9,580 to 16,670** | **-59,433 / -52,343** | | |

Order: H1, H2, D1, D2, E1, P1 and L1 need nothing of U1 and land first, so U1 S1 moves one hand and one
hand-out rather than the bodies of section 2 and 3; D3a with or before U1 K3; L2 after K3; L3 after R1;
D3b and E2 after U1 S2; P2 after U1 K4 and S2.

## 8. The clusters after the steps

| cluster | wz B (measured) | pico B (measured) | target B (1.0x to 1.2x) | after (est. B) | steps | prerequisite |
|---|---:|---:|---|---|---|---|
| RecordHand | 23,861 | 1,819 | 1,819 to 2,183 | 2,100 to 3,950 (hand 1,800 to 3,150; reader marks 300 to 800, codec bytes) | H1, H2 (D1 makes its call ends) | none of U1; before U1 S1 |
| delivery pass | 17,058 | 8,310 (data 4,881) | at most 8,310 | 3,380 to 5,520 | D1, D2, D3a, D3b | H1; D3b: U1 S2, B2 |
| entity declare and undeclare | 18,664 | 9,483 (7,704 without the write filter) | at most 9,483 | 3,100 to 5,050 | E1, E2 | E2: U1 S2, entity-machine E1 |
| the put's routing | 6,136 | 758 | 758 to 910 | 700 to 1,500 | P1, P2 | P2: U1 K4, S2 |
| engine leftovers | 3,294 (+ G's 1,327) | 66 | at most 650 | 300 to 650 | L1, L2, L3 | L2: U1 K3; L3: U1 R1; G's closure: G |
| **sum** | **69,013** | **20,436** | | **9,580 to 16,670** | | |

The five clusters together end at 0.47x to 0.82x of zenoh-pico's bytes for the same jobs. Two of them
miss their own bar in the high case: the hand by up to 970 and the put's routing by up to 590, each named
in its section with what would close it. On the L3 session job (167,726 against 54,576) the steps are
-52,343 to -59,433 by body list: -31,449 to -35,439 on RecordHand and the delivery pass, where the
closure analysis put -25,000 to -33,000 unpriced, and -13,614 to -15,564 on the entity declare, where it
put about -10,000; beside what U1 S1, R1 and P1 price for their own bodies.

The client (`pico-client-coop-nostd`, measured, not priced here) holds the same clusters smaller:
`hand_lent_push` 2,148, `event` 1,028, `dispatch_record_but_samples` 1,293, `hand_pinned::{closure#0}`
908, `walk_lent` 423; `deliver::{closure#0}` 748, `pin_subscribers` 490; `declare_row` 3,791,
`SessionTables::undeclare_row` 1,553, `Declaring::keyed` 816, `CoopEngine::undeclare_row` 773,
`undeclare_slot` 516, `admit_listener` 490, `local_declares` 219; `put_on_links` 2,599, `decide_alone`
749; `write_into` 405, `write_text` 259. H1, H2, D1, E1, P1 and L3 change the bodies it links; each step
reads both cases.

## 9. Interlocks

| lane, step | the seam | how these steps take it |
|---|---|---|
| U1 S1 (pump, look, walk; `RecordHand`) | `engine/direct.rs`, `engine.rs` | H1 and D1 land before S1 and never beside it in one integration; S1 moves `RecordHand::record` and `hand_out` into the pump |
| U1 K3 (face row) | the `told` mark, `due_us` | D3a writes the owed change from today's `Face::untold`; K3 moves the mark; L2 waits on K3 |
| U1 K4 (link per send) | the put's legs | P1 makes one leg; P2 writes it per row through K4 |
| U1 S2, twin-sessions B2 (group as face row) | members' changes, the groups' asks and puts | D3b, E2 and P2 wait on them; A's body list holds none of their bodies (`deliver::{closure#0}` is this note's by the closure analysis's name rule) |
| U1 R1 (region open) | the endpoint texts | L3 waits on R1 |
| U1 T2 to T4 (table core) | `session_tables.rs`'s typed calls | E1 calls the untyped core; no file both edit beyond `session_tables.rs`'s declare bodies, which E1 alone rewrites |
| entity-machine E1 (one tell), E-rows | the announce and the remote declarations | E1 calls the one tell; H1's Declare entry calls `RemoteDeclTable`'s body |
| plan step F (F1, F3, ADR 0155) | the reader's walk | H2's marks are written in whichever reader stands when it lands; its bytes are the codec's |
| U6 | the reply's admission, the responder | H1's Response entry calls `admit_to`; D1's Query entry calls the responder as `run_queryable` does |
| plan step G | `link_of_row` | L1 changes its input type only |

## 10. What this note does not claim

- No figure was built or measured by this lane: the wz and zenoh-pico figures are the explain report and
  frames record of `def2719abe`; every written body and every step's range is an estimate.
- That a step moves its estimate: each is read on main's explain at its SHA and taken back if its
  bodies do not fall. The closure analysis found the steps of the last window delivering close to
  nothing net; these steps name the bodies they delete so that reading is a lookup.
- That the hand and the put reach 1.2x in their high cases: sections 2.4 and 5.4 say by how much they
  may miss.

## 11. What each step removed

Each entry names the bodies a step's commit deleted and what it left for a later step, so the
reading on main's explain at its SHA is a lookup. Nothing below was built or measured by this lane.

- **H1.** Removed: `CoopEngine::hand_lent` (its `Lent` match and per-kind glue), `Registry`'s
  `Dispatch::lend_record` with the `Lent`, `LentFor` and `RecordRoom` types it answered through,
  and `DirectSink::dispatch_under_lock`; the Interest drop moved out of both
  `RecordsLent::dispatch_record` bodies. Written: `DirectSink::entry_of`, one entry per
  `RecordKind`, chosen by an exhaustive match, since release code may not index (`hand_push`,
  `hand_request`, `hand_response`, `hand_response_final`, `hand_declare`, `hand_interest`,
  `hand_control`, `drop_record`), each reading its kind alone
  through a lender of its own (`Dispatch::pin_request`, `Dispatch::lend_reply`, now in every
  build with `query`, `Dispatch::lend_token`) and taking the session once; an Interest a link
  drops and an Oam take no lock. Left: the lookup-once half (the `Dispatch` helpers
  `dispatch_record`, `flush_pending_replies`, `take_pending_final_rids`, `take_lent_answer` and
  `admit_reply` each look the face up again by its handle, which U1 K3a's face row replaces), the
  three `walk_lent` bodies (session-core's sink walk, which U1 S1's `walk<H: RecordHand>`
  replaces), `dispatch_record_but_samples`, `RecordsLent::dispatch` and `owe_final`. Tests:
  `tests/direct_receive.rs` @ `a_reply_its_final_and_a_declaration_each_take_the_session_once`
  and `an_interest_a_link_drops_is_handed_with_the_session_not_taken`, over the engine's
  `Takes::record_hands` and `record_holds`.
- **H2 (the Response).** Removed: the Response's chain walks in `reply/in_place.rs` (the own
  chain's `last_of_each_in` over `walked`, and `lent_chain_fields`, `lent_attachment`,
  `lent_source_info` and `AttachmentOf` over the body's chain). Written: `ResponseRead` and
  `ResponseExts` (`network_message.rs`), kept by the reader's one decode through the chain hook
  (`ChainAdmission::response`, `ResponseExts::keep_own_entry`, `keep_body_entry`) as a Push's
  already were; the record lends them (`InPlaceRecord::response_read`) and `lend_response`,
  `dispatch_response_in_place` read the responder, QoS, timestamp stack, attachment and source
  info off them. Left: the Request (`pin_request_in_place`, `InPlaceQuery::of`,
  `read_envelope_extensions` still walk the envelope's and the Query's chains) and the token's claim
  and take, which read no chain. Tests: `network_message/response_read.rs` @
  `the_entries_kept_for_the_delivery_are_those_walks_of_the_chains_find`; `reply/in_place.rs`'s
  tests now hand the delivery the walked entries (`ResponseExts::walked`).
- **H2b (the Request).** Removed: `QueryExts` and its walk of the Query's chain
  (`QueryExts::of`), and `read_envelope_extensions`' walk of the Request's own chain
  (`read_two_z64_of` over `walked`), and the timestamp stack's walk in `pin_request_in_place` and
  `dispatch_lent`. Written: `RequestRead` and `RequestExts` (`network_message.rs`), kept by the
  reader's one decode (`ChainAdmission::request`, `RequestExts::keep_own_entry` from `show`,
  `keep_query_entry` from `show_query`); the record lends them (`InPlaceRecord::request_read`).
  The token's claim and take read the declaration's key and interest id, fields of the view, and
  walk no chain, so they keep nothing. Tests: `network_message/request_read.rs` @
  `the_entries_kept_for_the_dispatch_are_those_walks_of_the_chains_find`; `query/in_place.rs`'s
  tests hand the dispatch the walked entries (`RequestExts::walked`).
- **Order after H2b.** D1 and D2 follow U1 S1, and E1 follows U1 K4: S1 moves the hand-out
  (`hand_out_entered`, `hand_pinned`, `call_queryables`) into the pump, and K4 rewrites the
  registry and engine surface that `declare_row` and `undeclare_row` sit in. D1 is written
  against S1's pump, and E1 against K4's face rows: written first, the same bodies would be
  written twice. P1, L1 and D3a (where `engine/told.rs` is free of U1) go first.
- **P1.** Removed: the answer protocol (`Asked`) from every build whose faces' legs are sent
  apart (`wz_face_places`): `put_on_faces` hands back the answer its one take decided (`None`
  for a put no take decided), and `decide_alone` no longer reads or writes an `Asked`. A build
  whose faces share one send place keeps `Asked` for its legs (`put_leg`), through
  `Asked::answer_or`. Left: the three forms of a put (options, a plain put with its facts, a bare
  put of its filter's way) and the plan kept beside the filter's row, which `tests/plain_put.rs`'s
  counts still show saves a search per put; the faces' and groups' legs (P2). Tests:
  `tests/plain_put.rs` @ `a_put_no_face_decides_is_answered_by_its_filter_under_one_take`.
- **E1a (one declaration of every kind of the one table).** Removed: the four per-kind arms of
  `SessionTables::declare_entity` that each called its kind's own `declare_*` (each inlining its
  admission, its put and its refusal's rewrap, `Refused::taking`), and the engine's second path for a
  subscriber in `declare_row` (its admission before the order was taken, `admit_subscriber`, and its
  own put). Written: `RowFacts::kind`, read by the one admission (`admit_listener`) for the kind's
  bound; `SubscriberPlace::put_entity`, the one write that names the row by its kind's table;
  `DeclaredTable::listener` and `of_listener`, the kind as data both ways, which `entity_row` reads.
  `declare_row` makes every kind one `EntityAsk` and hands a refused callback back in one `TakenRow`,
  let go of after the lock in every build. Left for E1: the write filter as a kind of the same
  relation (its own table and `put_filter`), the key's holds counted once, `local_declares` by kind,
  and the per-kind `declare_*` kept for their callers and tests; the groups' asks and retractions
  are E2's. Tests: `session_tables/tests.rs` @
  `the_one_declaration_reads_each_kinds_facts_and_hands_a_refused_callback_back`,
  `each_entity_table_names_its_kind_and_is_named_back`,
  `tables_that_keep_no_token_refuse_one_through_the_one_declaration`.
- **L1 (a face's row a plain value in every build).** Written as the main session ruled, not as
  section 6 first put it: a type that is `Copy` in one build and not another, with a refusal of long
  locators beside it, is two forms of one row and a `clone` that one build rejects. So the row holds
  no text: its texts are entries of tables that own them, named by handles. A link's end names are
  the engine's table (`EndNames`, kept with the cooperative engine's face record and taken from its
  facts as the link comes up); a group's endpoint is its row of the session's list of groups
  (`EndpointId`), which every member's row names, the sharing `GroupEndpoint`'s count gave, with no
  count. A reader under the engine's lock reads through the table (`RowTexts`); one that holds no
  lock (a watcher, a walk of the faces) is handed the row with the texts it names copied out
  (`LinkTexts::copied`), in place up to their bounds and spilled past them as before, so no heap
  engine's locator is refused and none is cut. Removed: `GroupEndpoint` and its `Arc`; the texts in
  `RowEnds` and `LentEnd` (now `TextId` handles); `FaceLinkRow`'s clone; `FaceLinkRow::of_actions`,
  `each_of_actions` and `links_of`, which nothing called; `GroupLabel::snapshot` and
  `member_snapshots` (the group's members' snapshots are read off their rows, one reading of a
  member). Written: `TextId`, `EndpointId`, `RowTexts`, `EndNames`, `LinkTexts`, `group_locator`,
  the engine's `FaceTexts`; the readers (`SessionEngine::face_link_at`, `announced_face_link_at`,
  `NumberedRow::texts`) are handed the texts. Tests: `face.rs` @ `a_row_is_a_plain_value`,
  `a_row_copied_out_with_its_texts_reads_as_it_read_through_its_table`,
  `a_members_row_names_the_endpoint_its_group_holds_by_its_row`; the coop walks of
  `tests/faces.rs` and `tests/group.rs` still allocate nothing.
- **D3a, read after L1: no step of its own is left.** Its two parts are written or are another
  step's. "The event read at the call from the face's record" is L1's: a change is taken out of the
  face's record (its facts' row, or the row its departure holds) as a plain value, with the texts it
  names copied once (`LinkTexts::copied`), where before the row was cloned through each pass of the
  hand-out. "Owed by the look" is today's form: the look's effects hold the change in the face's
  record (`Core::bring_up_with` and `Core::lose_face_link`, through `FacePlane::came` and `went`).
  What is left of the face places' part of `next_face_change` is the walk of the places for the
  lowest stamp, the place let go of once its departure is told, and the plane's claim and tell:
  the walk goes with D1's one owed list (which waits on U1 S1g), the told mark's holder with U1 K3,
  and the rest is the behaviour the tests pin (`tests/faces.rs`, `engine/told.rs` @
  `place_is_spent`, `full_for_untold`). Bytes: read on main's explain at L1's SHA.
