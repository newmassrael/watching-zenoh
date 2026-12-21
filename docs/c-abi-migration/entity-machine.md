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

K1 of the kinds' cost reading (one let-go walk, `SessionTables::release_drained_row`) is landed;
its K2 to K6 are steps of section 5 here, renumbered E1 to E6 in the order the structure needs
them.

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

## 4a. A token's fan: every row pinned in one hold, an undeclared row passed (K4)

The question E3 needs settled before code: when a liveliness subscriber's callback undeclares a
row (its own or another's) or declares one while a peer token is being handed out, which rows does
that token still reach?

- zenoh-pico takes every subscription the key reaches under its lock, as counted references, and
  calls each after it; a liveliness subscriber is the same row in its own list, reached by the same
  body (`vendor/zenoh-pico/src/session/subscription.c` @
  `return _z_trigger_subscriptions_impl(zn, _Z_SUBSCRIBER_KIND_LIVELINESS_SUBSCRIBER, &wireexpr2,`,
  and @ `_Z_SET_IF_OK(ret, __unsafe_z_get_subscriptions_rc_by_key(zn, kind, &out->ke, out->is_remote, &out->infos));`).
  A row a callback declares is not in the vector and is not called; a row a callback undeclares
  stays in the vector and is still called (the same file @ `sub_info->_callback(&sample, sub_info->_arg);`).
- wz's subscriber fan does the same shape: `SessionTables::pin_subscribers` begins a call on every
  reaching row in one hold and `pinned::hand_row_by_row` makes them after the lock.
- wz's token fan does not: `pinned::hand_token_row_by_row` pins one row per hold
  (`SessionTables::pin_next_liveliness_subscriber`), from the place after the last, so a row a
  callback declares at a later place is reached by the token under way, and a row undeclared by an
  earlier call begins no call. A pinned row's call checks the row's latch again before it hands
  (`crates/wz-capi-coop/src/engine/liveliness.rs` @
  `if let (false, Some(row)) = (self.retired(), self.row()) {`).
- The liveliness tests pin the undeclared half only: `session_tables/tests.rs` @
  `"a row undeclared between two pins begins no call"` and the history case
  `crates/wz-capi-coop/src/tests/liveliness.rs` @
  `fn a_history_subscriber_undeclared_from_its_history_is_let_go_of_before_its_declaration_returns`.
  No test hands a token to a row a callback declared.

The decision: the token fan pins every reaching row in one hold, as the subscriber fan and
zenoh-pico do, so a row a callback declares is handed the next token and not this one (zenoh-pico's
rule, and wz's for samples). A row a callback undeclares is still passed: its call was begun, and
the latch check in `LivelinessRow::hand` refuses to hand to a retired row, so the guarantee wz
gives today (no call after `z_undeclare` returns) stands where zenoh-pico's is weaker. The
pin-at-a-time walk and its cursor go; the undeclared-row test keeps its meaning against the
one-hold pin (a row undeclared after the pin and before its call is not handed).

## 5a. The form of each send the shipped cases link (E1)

`session_actions.rs` writes each of `send_declare_subscriber`, `send_declare_queryable` and
`send_declare_token` three times (`not(alloc)`; `alloc` with `tx-lend-only`; `alloc`
without it), and each retraction (`retract_subscriber`, `retract_queryable`, `retract_token`)
twice (`tx-lend-only` or not). Which one each case links, read from the build the size ledger
makes, not from a build:

1. `size_ledger_gate.py` reads a case through `read_case`
   (`scripts/lib/size_ledger_gate.py` @
   `asked = wz_config.pico_reference(wz_config.load_decl(), cost.case_features(case))`), and builds
   the wz side with the capability gate's `case_build`, which passes `--no-default-features` and
   the case's list (`scripts/lib/capability_cost_gate.py` @ `cmd += ["--no-default-features"]`).
2. `pico-client-coop-nostd` lists `os-host,link-udp` (`capability_cost_gate.py` @
   `Case("pico-client-coop-nostd", "wz-capi-pico", "libwz_capi_pico.so", "os-host,link-udp",`);
   `pico-api-coop-nostd` takes the `host-peer` profile's list
   (`features_from=pico_windows_package.LIKE_PROFILE`, `LIKE_PROFILE = "host-peer"`), which
   `library_features` refuses unless it names `ENGINE_FEATURE`, `os-host`
   (`scripts/lib/pico_windows_package.py` @ `if ENGINE_FEATURE not in features:`).
3. `os-host` turns on `wz-capi-coop/tx-lend-only` (`crates/wz-capi-pico/Cargo.toml` @
   `"wz-capi-coop/tx-lend-only",`), which is `wz-session-core/tx-lend-only`
   (`crates/wz-capi-coop/Cargo.toml` @ `tx-lend-only = ["wz-session-core/tx-lend-only"]`).
4. `alloc` of the session core is on in every build of the ABI crate: its dependency line names
   it (`crates/wz-capi-pico/Cargo.toml` @
   `wz-session-core = { path = "../wz-session-core", default-features = false, features = ["alloc"] }`),
   and so does the engine's (`crates/wz-capi-coop/Cargo.toml` @
   `wz-session-core = { path = "../wz-session-core", default-features = false, features = [`).
5. `session-reconnect` is on in neither case, so each `*_recorded` wrapper is its `emit()`.
   `cargo tree -e features -i wz-session-core` (read only) over `os-host,link-udp` and over the
   default list agrees: `alloc` and `tx-lend-only` on, `session-reconnect` absent.

Both cases link the second form alone: `alloc` with `tx-lend-only`, each declaration
`check_outbound` then `dispatch_declare_lent` of one `LentDeclaration`, each retraction
`named_key_body` then `dispatch_declare_lent`. The `not(alloc)` form (an MCU without a heap)
writes the same two calls without the recording wrapper. E1 therefore collapses the two lent forms
into one body per direction, `SessionLinkActions::send_declare_entity` and
`send_undeclare_entity`, keyed by the entity's kind as data (`DeclaredKind`), the recording made inside by the
kind; the per-kind sends keep only the owned form (`alloc` without `tx-lend-only`, the tokio
engine's) and call the one lent body otherwise. The coop engine's `told` and `Retract::tell` call
the one body directly, so `SubscriberRow::declare`, `QueryableRow::declare`,
`liveliness::declare_token` and their three retracts go. No fourth form is written.

## 5b. What the code steps did, and what E2 and E3 need first

- E1 (`fbbbd6b45e`): `DeclaredKind` and the two bodies of section 5a; the coop engine's `told`
  and `Retract::tell` call them (`Retract::Entity` carries the kind), and the per-kind wrappers
  `SubscriberRow::declare`/`retract`, `QueryableRow::declare`/`retract`,
  `liveliness::declare_token`/`retract_token` are gone.
- E1b (`db8e1246f4`): `told` is generic over the link's actions, so the explain lists it once per
  sink type (five bodies, 571+531+343+209+115 in section 2). The row is now read into a
  `Declared` value by one body generic over nothing (`replay::declared_value`), and only the send
  stays in each copy.
- E3 as written (the token fan pinning every row, section 4a) moves the behaviour but deletes no
  body: a one-hold pin of the liveliness rows is a second `pin_subscribers`, instantiated over
  another call type, with a stack array of `MAX_LIVELINESS_SUBSCRIPTIONS` calls beside it. The
  structure that deletes the token fan is zenoh-pico's: a liveliness subscriber is a subscriber
  row of another kind in the one subscriber table, reached by the one pinned walk keyed by the
  kind. That folds `LivelinessSubscribers` into `Subscribers` (row, sink and table), which is
  E3's real size; it is not started here.
- E2 (tokens as `DeclKind::Token` rows of `RemoteDeclPeer`) reaches `PeerTokens` in every
  host: the tokio registry, `OwedTokens` and `FaceToken` (the lost link's owed tokens), the
  lent and on-use policies' `keep_rows_in` and `split_off`, the quotas and the peer slot lines.
  It is not started here.

## 5. The steps, what each deletes, and the target per case

Bytes are the twin's explain before T2 to T6c (section 2); main's explain at each SHA replaces the
estimate. Every step deletes its old path in the same commit; no step leaves two.

| step | the structure | the bodies it deletes | twin | client | receive Ir |
|---|---|---|---:|---:|---|
| E1 (K2) | one tell: `told` and `Retract::tell` build one `LentDeclaration` from the row and send it once | `SubscriberRow::declare`, `QueryableRow::declare`, `liveliness::declare_token`, the three retracts; the per-kind arms of `send_declare_*` and `send_undeclare_*` in the form the shipped cases build | -600 to -1,200 | 0 to -150 | 0 (a send, not a read) |
| E2 (K3) | tokens as `DeclKind::Token` rows of `RemoteDeclPeer`, per token (section 4) | `PeerTokens`' table and bodies (`bind_declared`, `unbind_undeclared`, `take_lent_token`'s table half, `sourced_id`), `DeclaredKeys` as a peer table, the `Keyed<KeyRef>` line of `PeerSlot::Tokens` | -1,500 to -2,500 | 0 | must not rise (a token's Declare: one row insert, as today) |
| E3 (K4) | one pinned fan over a row kind | `hand_token_row_by_row` 383+166, `pin_next_liveliness_subscriber`, `end_liveliness_call` | -400 to -700 | 0 | must not rise |
| E4 (T5) | one hand-off of a record to the rows: **withdrawn** (section 5c, measured) | was: `hand_push`, `hand_request`, `hand_response`, `hand_declare` (10,142 at `f9c1237d46`) to one | measured +249 (api), +103 (peer) | measured -8 | unchanged: each kind's entry takes the session once for its read |
| E5 (K5, K6, P7) | doors as data: one `declare_entity` and one `undeclare_entity` in the port | the seven per-kind port methods and their wrappers in every engine; `declare_queryable_in` and `declare_queryable_on` (6,371 in the step libraries) to the subscriber's door family; `clone_query_marshal`'s seven drops | -2,500 to -4,500 | -100 to -300 | 0 |
| E6 | the groups' legs | `announce_*_to_groups`, `retract_from_groups`, `put_plain_groups_leg`, `publish_to_groups_on` (3,701) | with B2 (twin-sessions) | 0 | 0 |

Targets, fixed before the code:

- **Twin**: the kinds' families of section 2 from 46,682 to at most 24,000 (zenoh-pico's 20,168 and
  the interest bodies wz writes in its tell and remote tables), the sessions area about -22,700
  from the reading main takes at the first step's base. That alone takes the area from 4.05x to about
  3.6x; the rest of the 4.05x is section 1's other owners and their lanes.
- **Client**: the families from 11,170 to at most 9,500 (zenoh-pico 8,850), about -1,700.
- **Receive Ir**: no step raises it; a step on the receive path is read on the receive bench
  before it is kept.

## 5c. E4, measured and withdrawn

Built on int-1130b (`f9c1237d46`) as one lend of a record under one lookup of its face
(`45c7df95db`, `605d8333c0`) and one hand-off for every kind lent past the lock (`df30d2034f`),
then taken back (`3a3e1b6877`). Explain at `605d8333c0` against `f9c1237d46`: api +249, peer
+103, client -8. The four entries it replaced came to 10,142 on the twin, by owner:

| what | bytes at `f9c1237d46` | after one hand-off |
|---|---:|---:|
| each kind's decode, inlined into its entry (session core `pubsub`, `query`, `reply` `in_place`, `sample`, key facts, the liveliness tables) | about 4,400 | the same, one copy a kind |
| the wire expression's resolve, inlined into each entry (`wireexpr_resolve`) | 840 (101 + 274 + 241 + 224) | 850 |
| the extensions' read, inlined into each entry (`ext_view`) | 636 (268 + 174 + 194) | 671 |
| the entries' engine glue: face lookup, the lock, the deliveries' frames (`direct`, `registry`, `pinned`, `queries`, `deliveries`, `replies`) | about 3,000 | -1,594 removed, +1,719 added (the merged dispatch 894, rooms 378, `key_arena` 102, `sample` 91) |

Outside the entries the larger body moved the compiler's inlining: `hand_query` (+592),
`hand_token` (+242), `hand_reply` (+134) and `hand_peer_token` (+217) went out of line,
`look` (-313) and the ext keyexpr resolve (-160) shrank. On the peer case, a build of Pushes
alone, the one entry is 2,449 against `hand_push`'s 2,340: its kind, write flag and remap are
paid where one kind is all there is.

So the four bodies repeat their kinds' decode, not their glue: the key's resolve and the
extensions' read are inlined once in each kind's read, and no hand-off in the engine reaches them.
What the note priced for E4 would be the session core's: the record's wire expression resolved
and its extensions read once, before the kind is told apart. Read off the twin's frames at
`605d8333c0` (each kind's read inlined into one body, attributed by inline frame), its ceiling is
low: the code of `wireexpr_resolve.rs` is 526 bytes over the four reads (reply 207, token 154,
push 87, query 78) and that of `ext_view.rs` 690 (token 267, reply 249, push 174); the rest of
the owner's 850 and 671 is each kind composing its key in its own room. Shared out of line, most
of it does not fold (`last_of_each_in` is one instance per message's extension set) and what
does is inlined on purpose for the receive path (`resolve_viewed_parts_held_over` is
`inline(always)` so the two short key forms cost no call): at most 500 to 700 on api, with a call
added to every record's read. Read once before the kind, it needs the face's spaces under the
lock, which is E4's merged body again (+1,000 of its own). Peer and client share nothing either
way: no record is read by two kinds. The step is not taken. The tests written for E4 stay, over the
four entries: `every_lent_kind_is_read_under_one_take_of_the_session` and
`a_frames_records_are_handed_in_its_order_whatever_their_kinds` (`tests/direct_receive.rs`).

## 6. Order and what main reads

1. E2 first (largest deletion of this lane's own, and its behaviour is now settled), then E1, E3,
   E5; E4 is withdrawn, and the record's one key resolve and ext read with it (section 5c); E6
   with B2.
2. The cfg form E1 replaces is read in section 5a: both shipped cases link the lent form with
   `alloc` and `tx-lend-only`; E1 writes one lent body per direction and no fourth form.
3. At each step's SHA: both cases' whole-library explain, the sessions area and the families of
   section 2 by name; a step that does not shrink both cases is taken back.

## 7. What this note does not claim

- Nothing here was built or measured by this lane; every wz figure is an explain reading named in
  section 1, every step figure an estimate.
- The families of section 2 are matched by body name; a body inlined into another family's body is
  counted where it was inlined.

## 8. The undeclare family and the interest answers, priced (twin)

Reading: the whole-library explain of `pico-api-coop-nostd` main took at 17:57 on 11-29 (check tree
`chk-g-1129`, per-body JSON), the nearest per-body reading to this lane's base; bodies summed by
name over the areas the line tables split them into, the doors' undeclare bodies included on both
sides. Main's explain at `8c474756bc` against `c48b25780b` replaces these figures.

| family | wz | bytes | zenoh-pico | bytes |
|---|---|---:|---|---:|
| undeclare | `SessionTables::undeclare_row` 3,296, `CoopEngine::undeclare_row` 1,804, `Retract::tell` 1,337, `apply_undeclared` 994, `GroupFace::retract` 736, `retract_at` 725, `undeclare_write_filter_quietly` 557, `unwatch` 541, `undeclare_slot` 478, `retract_on` 472, `undeclare_token` 400, doors' `z_*`/`ze_*` undeclares 1,293, the rest 1,249 | 13,282 | `_z_interest_process_undeclares` 627, `_z_undeclare_subscriber` 577, `_z_undeclare_queryable` 550, `_z_undecl_decode_extensions` 307, the per-kind undeclares and unregisters, `_z_make_undecl_*` | 7,056 |
| interest answers | `answer_iteration_event` 696, `stage_concrete_chain` 623, the group stage's `GroupTxAnswers` 2,246, `end_interest` 54, the rest 161 | 3,780 | the `_z_interest_*` family: process declares 802, the four `send_decl_*` 2,995, `_z_add_interest` 676, process undeclares 627, process interest 544, replay 384, the rest | 9,303 |

What the readings say:

- **Undeclare is an excess of about 6 KB, and its largest body is one table set's undeclaration
  instantiated once per table.** `SessionTables::undeclare_row` (3,296) inlines
  `undeclare_retracted` once for each table an entity of the build is kept in: the subscribers'
  (both kinds since E3a-2), the queryables' and the tokens'. Each instance reads, retires and takes
  a row of its own type around the one untyped `undeclare_slot` (478). The engine's half
  (`CoopEngine::undeclare_row`, 1,804, and `retract_at`, 725) is already one body with the kind as
  data; `Retract::tell` (1,337) is that one retraction instantiated once per link type.
- **The interest answers are no excess by name.** wz's interest-named bodies are 3,780 against
  9,303, because a peer's interest is answered by the one tell (`replay::told`, priced in section 2
  under "tell") and the group's stage, not by a body per kind as zenoh-pico's
  `_z_interest_send_decl_*` are. A walk of its own over the entity table would add a body, not
  remove one: this lane writes none.

The structure that removes the undeclare excess is the row of section 3 taken whole: **every
entity a row of one table**. The queryables and the session's own tokens become rows of the one
table the subscribers and liveliness subscribers share since E3a-2, their kind the row callback's
variant, as the subscribers' kinds are. One table set holds one entity table, so the undeclaration
(`undeclare_retracted`), the reading of a declaration (`entity_of`, `declaration_of`), the
let-go walk and the slots of the replay are each one instance, and the queryables' and tokens'
tables, row types, region lines and presence switches go.

| step | the structure | deletes | twin | client |
|---|---|---|---:|---:|
| U1 | the session's tokens as rows of the entity table (kind `Token`, no callback) | `Tokens`, `TokenRow`'s table, its region line, `undeclare_token`'s instance, the tokens' arms of `entity_of`, `declaration_of`, `slots_of` | -800 to -1,400 | 0 |
| U2 | the queryables as rows of the entity table (kind `Queries`, `complete` a column) | `Queryables`, its region line and presence, `undeclare_queryable`'s instance and the queryables' arms | -1,200 to -2,000 | 0 to -200 |
| U3 | one `Retract::tell` body generic over nothing, the link's send passed as data | the per-link instances of the retraction tell | -400 to -800 | 0 |

Target for the family, fixed before the code: the twin's undeclare bodies from 13,282 to at most
9,000 (zenoh-pico 7,056; the rest is the doors' and the group's, other lanes' rows), receive Ir
unchanged (no step touches the receive), the client not grown.

Reading of U1 and U2 (main's per-body dumps at `d6f4c47f00`, against the base the target was
fixed from; the base is not an ancestor of the lane, so only the bodies the lane wrote are read):

| family | twin before | twin after | client before | client after |
|---|---:|---:|---:|---:|
| undeclare bodies (names holding `undeclare`) | 7,701 | 5,673 | 3,656 | 3,870 |
| `Retract::tell` | 1,412 | 1,316 | 598 | 577 |

- `SessionTables::undeclare_row` (3,296) and `undeclare_token` (400) are gone from the twin; the
  one `undeclare_retracted` instance (830) is out of line and `CoopEngine::undeclare_row` grew by
  838 as the tables' half folded into it: the family fell by 2,028.
- **U3 is dropped.** Each image links one `Retract::tell` instance: no per-link copy exists to fold,
  and a send passed as data would move its bytes, not remove them.
- The same reading found the declarations' row writes inlined once per kind into
  `declare_entity_on_wire` (+1,209 in the twin) and the one-caller costs of the walks (`declared_value`
  kept apart for its one caller, two holds in the pinned walk) in the client: `64a72ae2f2` admits
  and writes every kind's row by one body each, `cae4d41765` takes the one-caller costs back out.

E5, the port's half: the seven per-kind declare and undeclare methods of the port and its four
per-kind link-set declarations are one `declare_entity_on_wire` taking an `EntityOrder` (the
kind and the facts only it states), one `declare_entity_on_link_set` and one `undeclare_entity`
taking the row, in every engine (the cooperative one, the registry, the router node and the
advanced subscriber's scripted test engine). A door's request carries the order itself beside
the key the entity is announced on (none for its own declaration) and whether its retraction
names its key, so the key step's one body holds no match on the kind: the engine's one
declaration is the one place the kind is read. (The first cut kept a door-side kind enum and
turned it into the order in the key step; with the key step's take and settle inlined into both
declarations, the client's two key-step bodies were 2,322 bytes against the 974 of the pico
doors' key steps they replaced, em16 against the base.) An undeclaration reads the kind off the row: given a row of another kind it
retracts that row's entity, every kind being a row of the one table, so the per-kind refusal the
port documented is gone with the per-kind methods. The doors' half landed after it for pico:
`f00baa86f8` declares both queryable doors by one body, `10a149a92b` keeps a queryable as a row
with a subscriber's state (`declare_queryable_in` gone, `declare_queryable_on` the one body over
`declare_entity`), and `eb66c6c33e` lets an escaped query's copies go at one refusal
(`clone_query_marshal`). The zenoh-c doors (wz-capi-c) still declare through the registry's
per-kind methods and not through the port; moving them onto `declare_entity` and
`undeclare_entity` is lane em-e5c, after which those methods go.
