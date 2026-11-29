# One entity machine for the session's kinds (entity-machine)

The API twin `pico-api-coop-nostd` spends 223,349 B in its sessions area against zenoh-pico's
55,128 (4.05x, main's reading of 11-29); the client `pico-client-coop-nostd` 49,263 against
27,508 (the newest whole-case explain of both, 11-28). This note is the L3 row of the owner's
ruling (`twin-budget.md` section 3.0: one session, every face a row, entities and gets rows, the
kind data, one receive walk, one sink, one transmit walk; shared state holds data only) applied to
the part of the sessions area that is per kind: the declaration, the retraction, the telling, the
peers' declarations, the fan of a record to its rows and the doors. It reads how zenoh-pico does
each job and what it spends, lists the wz bodies the structure deletes with their bytes, fixes a
byte target per case before any code, and settles the one behaviour the structure would change
(a peer token's report, section 4).

It replaces nothing of `kinds-cost.md`: K1 stands (landed), and K2 to K6 are steps of section 5
here, renumbered E1 to E6 in the order the structure needs them.

## 1. Readings

Whole case, sessions area (`size_ledger_gate.py --explain`, the newest both-case explain, pin of
11-28; the per-feature step readings are main's of 11-29):

| case | wz | zenoh-pico | ratio |
|---|---:|---:|---:|
| `pico-api-coop-nostd` (11-29) | 223,349 | 55,128 | 4.05 |
| `pico-api-coop-nostd` (explain, 11-28) | 239,438 | 55,128 | 4.34 |
| `pico-client-coop-nostd` (explain, 11-28) | 49,263 | 27,508 | 1.79 |

The steps whose sessions share is the kinds' (twin, per feature, 11-29):

| step | wz | zenoh-pico | excess | sessions |
|---|---:|---:|---:|---:|
| `query` | +55,045 | +8,704 | +46,341 | +15,291 |
| `queryable` | +46,134 | +9,787 | +36,347 | +11,366 |
| `liveliness` | +26,148 | +9,149 | +16,999 | +13,483 |
| `liveliness-get` | +6,426 | 0 | +6,426 | +4,225 |

The sessions area is not all the kinds'. Its largest owners in the twin's explain: the engine
44,246, `engine::direct` (the link walk) 24,771, `session_tables` 15,227, `slot_map` 13,727,
`engine::group` 13,610, `row_pool` 9,947, `multicast_dispatch` 9,737, `engine::registry`
5,864, `time_range` 5,769, `face` 5,429. The group's second session (`twin-sessions.md`, B2),
the walk and sinks (B), the table cores (B6, T6c) and the selector's time range (a behaviour
section 2.4 of `twin-budget.md` prices) are other lanes' rows. This lane's part is section 2.

## 2. What zenoh-pico spends, and what wz spends, per job

Bodies by name, summed over the areas the line tables split them into; zenoh-pico's are its
sessions-area symbols in the same explain. The wz figures are before the twin-tables steps T2 to
T6c and K1 (each folded some of these bodies; main's next explain replaces them).

| job | zenoh-pico | bytes | wz (twin) | bytes | wz (client) | zenoh-pico (client) |
|---|---|---:|---|---:|---:|---:|
| declare | `_z_register_subscriber`, `_z_register_queryable`, `_z_declare_liveliness_token`, `_z_register_liveliness_subscriber`, `_z_register_subscription`, `_z_register_session_queryable`, `_z_send_declare` | 4,743 | 22 bodies: the per-kind `declare_*_on_wire`, `declare_entity_on_wire`, `admit_subscriber`, `declare_write_filter` | 7,452 | 3,752 | 1,777 |
| undeclare | `_z_undeclare_subscriber`, `_z_undeclare_queryable`, `_z_undeclare_liveliness_token`, `_z_undeclare_liveliness_subscriber`, `_z_unregister_*`, `_z_send_undeclare` | 2,656 | 38 bodies: `undeclare_subscriber` 952+381+127, `undeclare_queryable` 812+384, `undeclare_entity` 869+388, `undeclare_liveliness_subscriber` 577+407, `undeclare_token` 424+295, `apply_undeclared` 535+245 | 8,341 | 4,320 | 1,015 |
| tell (a declaration to a face) | in each register body: `_z_make_decl_*`, then `_z_send_declare` 76 | (in declare) | 43 bodies: `replay::told` 571+531+343+209+115, `tell_in_one_lap` 545, `announce_on` 395+122, `retract_at` 237, `Retract::tell` 118+112 | 4,628 | 1,356 | (in declare) |
| a record to its rows | `_z_trigger_subscriptions_impl`, `_z_trigger_queryables`, `_z_trigger_liveliness_subscriptions_*`, `_z_liveliness_subscription_trigger_history`, `_z_trigger_query_reply_*` | 5,655 | 46 bodies: `call_queryables` and its closures, `hand_row_by_row`, `hand_token_row_by_row`, `pin_queryable` x3, the let-go walks | 8,248 | 1,742 | 1,860 |
| the record's hand-off | (in `_z_handle_network_message`) | | 59 bodies: `hand_lent_push` 1,349+533+408+227+139, `hand_lent_reply` 1,254+606+580+302, `hand_lent_query` 796+577+128+116, `hand_lent_token`, `hand_history` | 10,781 | 0 | |
| a peer's tokens | `_z_liveliness_process_remote_token_declare`, `_undeclare`, `_z_liveliness_subscription_undeclare_all`, `_z_liveliness_clear` | 825 | 22 bodies: `bind_declared` 445+356+39, `take_lent_token` 327+123+114+88+31, `unbind_undeclared` 148+10, `take_lost`, `sourced_id` | 2,943 | 0 | 0 |
| a peer's subscribers and queryables | (one resource table, `_z_interest_process_declares`) | (in interest) | `declare::subscriber`, `declare::queryable`, `declare::remote` | 588 | 0 (the owner `declare::subscriber` holds 791) | |
| the groups' legs | none (one session over two transports) | 0 | 34 bodies: `announce_*_to_groups`, `retract_from_groups`, `put_plain_groups_leg`, `ask_liveliness_subscriber` | 3,701 | 0 | 0 |
| interests | `_z_interest_*` (send of each kind's declaration, process of declares and undeclares, replay) | 6,289 | (in tell, the remote tables and the observer) | | | 4,198 |
| **total** | | **20,168** | | **46,682** | **11,170** | **8,850** |

How zenoh-pico does each, line by line:

- **One register body per kind, over one table body with the kind as data.** A subscriber and a
  liveliness subscriber are the same `_z_subscription_t` in one of two lists, chosen by
  `_z_subscriber_kind_t` inside the one insert
  (`vendor/zenoh-pico/src/session/subscription.c` @
  `_z_subscription_rc_t _z_register_subscription(_z_session_t *zn, _z_subscriber_kind_t kind`);
  the register bodies (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_register_subscriber(`,
  `vendor/zenoh-pico/src/net/liveliness.c` @ `z_result_t _z_register_liveliness_subscriber(`) fill
  the row, insert it, make the declaration and send it.
- **One send.** Every declaration of every kind goes out through
  `vendor/zenoh-pico/src/net/primitives.c` @
  `z_result_t _z_send_declare(_z_session_t *zn, const _z_network_message_t *n_msg) {` (76 B),
  which also caches it for the reconnect; every retraction through `_z_send_undeclare` beside it.
- **One fan.** A sample of either subscriber kind reaches its rows through one body keyed by the
  kind (`vendor/zenoh-pico/src/session/subscription.c` @
  `z_result_t _z_trigger_subscriptions_impl(_z_session_t *zn, _z_subscriber_kind_t sub_kind`); a
  token's `Put` and `Delete` are two six-line calls of it.
- **A peer's tokens are one map of id to key.** A declaration of an id already held is a repeat
  and tells nothing (`vendor/zenoh-pico/src/session/liveliness.c` @ `if (pkeyexpr != NULL) {`);
  a new one is inserted and its `Put` told; a retraction removes the id and tells its `Delete`
  under the key it was declared on (the same file @
  `_z_keyexpr_intmap_remove(&zn->_remote_tokens, id);`). A history replay walks the same map
  (`vendor/zenoh-pico/src/net/liveliness.c` @
  `_z_keyexpr_intmap_iterator_t iter = _z_keyexpr_intmap_iterator_make(&zn->_remote_tokens);`).
- **An interest's answer per kind** is one static body each
  (`vendor/zenoh-pico/src/session/interest.c` @ `static z_result_t _z_interest_send_decl_token(`
  and its three siblings, about 600 B each), the one place zenoh-pico writes a body per kind.

## 3. The target structure

As section 3.0 writes L3, for the entities:

- **One declaration row.** A declared entity is a row of the session's one table set
  (`SessionTables`), its kind a value (`DeclaredTable`, `EntityOrder`, `DeclKind`); typed code is
  a column's move in and out alone. Already true of the tables' declare and undeclare
  (twin-tables T2, T3b, T4: `SessionTables::declare_entity`, `undeclare_slot`) and of the
  engine's (`CoopEngine::declare_entity_on_wire`, `undeclare_row`, `undeclare_of`).
- **One tell body.** A row is told to a face by one body that reads the kind off the row and
  writes one declaration value (`LentDeclaration`) through one send
  (`LinkActions::dispatch_declare_lent`); a retraction likewise. Today `replay::told` and
  `Retract::tell` read the kind once and then call one of three per-kind sends
  (`send_declare_subscriber`, `send_declare_queryable`, `send_declare_token` and their
  retractions, each in three cfg forms in `session_actions.rs`).
- **One remote-declaration table.** What a peer declared of any kind is a row of `RemoteDeclPeer`
  under its `DeclKind`: subscribers and queryables already (T6a); tokens become
  `DeclKind::Token` rows (E2), so `PeerTokens`' own table, its row shape in the peer pools
  (`PeerSlot::Tokens` as `Keyed<KeyRef>`) and its bind and unbind bodies go.
- **One fan keyed by kind.** A record reaches the rows of the kind its message names by one pinned
  walk, the calls made after the lock (`pinned::hand_row_by_row` for every kind; the token fan
  `hand_token_row_by_row` and `pin_next_liveliness_subscriber` go).
- **One hand-off.** The receive's records are handed to the rows by one body (twin-tables T5),
  the kind read off the record.
- **Doors as data.** A door validates, maps its handle to a row and calls one session body; the
  port's seven per-kind declare and undeclare methods (`wz-capi-port/src/engine.rs`
  `declare_subscriber_on_wire` to `declare_liveliness_subscriber_on_wire`) become one
  `declare_entity` taking the kind's order and one `undeclare_entity` taking the row.
- **Shared state holds data only.** The tables and the peers' rows; what a call changes is its
  context (the delivery, the link's actions), passed down.

## 4. A peer token: reported per token, presence counted only where a half is shared

The question K3 left open: when two tokens of one peer stand on one key, is a liveliness
subscriber told each token's `Put` and `Delete`, or one presence per key?

Both references report per token, on one face:

- zenoh-pico: one map of id to key per session; a new id tells its `Put`, its retraction its
  `Delete`, whatever else stands on the key (section 2).
- zenoh at the pinned version: the session inserts each new token id and tells its subscribers
  (`zenoh/src/api/session.rs` @ `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id) {`),
  and a retraction removes the id and tells its `Delete`
  (`zenoh/src/api/session.rs` @ `if let Some(key_expr) = state.remote_tokens.remove(&m.id) {`);
  the history a subscriber asks for is every held token that intersects its key
  (`zenoh/src/api/session.rs` @ `.filter(|token| key_expr.intersects(token))`).

The decision: a `DeclKind::Token` row of `RemoteDeclPeer` is one token, keyed by its id, holding
its key and nothing else (its completeness column unused); it tells per token, as both references
do. A presence per key stays where it is today and only there: a half several faces share
(`crates/wz-session-core/src/slot_observer.rs` @ `fn tells(`), which counts the faces holding a
token on a key so that one face's token does not retract another face's presence. No count is
added to the peer's table; a token declared by its key alone (id 0, the form a broker sends) keeps
its id above `SOURCED_ID_BASE` in the same rows.

## 5. The steps, what each deletes, and the target per case

Bytes are the twin's explain before T2 to T6c (section 2); main's explain at each SHA replaces the
estimate. Every step deletes its old path in the same commit; no step leaves two.

| step | the structure | the bodies it deletes | twin | client | receive Ir |
|---|---|---|---:|---:|---|
| E1 (K2) | one tell: `told` and `Retract::tell` build one `LentDeclaration` from the row and send it once | `SubscriberRow::declare`, `QueryableRow::declare`, `liveliness::declare_token`, the three retracts; the per-kind arms of `send_declare_*` and `send_undeclare_*` in the form the shipped cases build | -600 to -1,200 | 0 to -150 | 0 (a send, not a read) |
| E2 (K3) | tokens as `DeclKind::Token` rows of `RemoteDeclPeer`, per token (section 4) | `PeerTokens`' table and bodies (`bind_declared`, `unbind_undeclared`, `take_lent_token`'s table half, `sourced_id`), `DeclaredKeys` as a peer table, the `Keyed<KeyRef>` line of `PeerSlot::Tokens` | -1,500 to -2,500 | 0 | must not rise (a token's Declare: one row insert, as today) |
| E3 (K4) | one pinned fan over a row kind | `hand_token_row_by_row` 383+166, `pin_next_liveliness_subscriber`, `end_liveliness_call` | -400 to -700 | 0 | must not rise |
| E4 (T5) | one hand-off of a record to the rows | `hand_lent_push`, `hand_lent_reply`, `hand_lent_query`, `hand_lent_token` as four bodies (10,781 over their area splits) to one | -5,000 to -6,000 | 0 to -300 | must not rise (one match on the record's kind where four entry points stood) |
| E5 (K5, K6, P7) | doors as data: one `declare_entity` and one `undeclare_entity` in the port | the seven per-kind port methods and their wrappers in every engine; `declare_queryable_in` and `declare_queryable_on` (6,371 in the step libraries) to the subscriber's door family; `clone_query_marshal`'s seven drops | -2,500 to -4,500 | -100 to -300 | 0 |
| E6 | the groups' legs | `announce_*_to_groups`, `retract_from_groups`, `put_plain_groups_leg`, `publish_to_groups_on` (3,701) | with B2 (twin-sessions) | 0 | 0 |

Targets, fixed before the code:

- **Twin**: the kinds' families of section 2 from 46,682 to at most 24,000 (zenoh-pico's 20,168 and
  the interest bodies wz writes in its tell and remote tables), the sessions area about -22,700
  from the reading main takes at the first step's base. That alone takes the area from 4.05x to about
  3.6x; the rest of the 4.05x is section 1's other owners and their lanes.
- **Client**: the families from 11,170 to at most 9,500 (zenoh-pico 8,850), about -1,700.
- **Receive Ir**: no step raises it; E4 is read on the receive bench before it is kept.

## 6. Order and what main reads

1. E2 first (largest deletion of this lane's own, and its behaviour is now settled), then E1, E3,
   E5; E4 after twin-driver's per-face send places are on main (twin-tables section 6); E6 with
   B2.
2. Before E1, main reads which cfg form of `send_declare_*` and `send_undeclare_*` the two
   shipped cases build (`alloc`, `tx-lend-only`, neither: `session_actions.rs` writes each
   send three times, and the retractions' non-lend-only form builds an owned message), so E1
   deletes the form the cases link and does not add a fourth.
3. At each step's SHA: both cases' whole-library explain, the sessions area and the families of
   section 2 by name; a step that does not shrink both cases is taken back.

## 7. What this note does not claim

- Nothing here was built or measured by this lane; every wz figure is an explain reading named in
  section 1, every step figure an estimate.
- The families of section 2 are matched by body name; a body inlined into another family's body is
  counted where it was inlined.
