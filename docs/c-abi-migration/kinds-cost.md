# The kinds' cost: `queryable`, `liveliness` and `liveliness-get` against zenoh-pico (kinds-cost)

The API twin `pico-api-coop-nostd` stepped one feature at a time (`size_ledger_gate.py
--per-feature`, main's integration `cbdfcef433`) puts the two answering kinds and the liveliness
get among the steps that cost wz most over zenoh-pico. This note reads what of their excess is the
session's and the doors' (the codec's share is the codec lane's: named here, not changed), states
the structure that replaces each part (`twin-budget.md` section 3.0, the owner's ruling of
2026-11-29), and prices the steps before any is written.

## 1. The readings

| step | wz | zenoh-pico | excess | sessions | doors | codec | the rest |
|---|---:|---:|---:|---:|---:|---:|---:|
| `queryable`, `cd4e64b41a` | +39,812 | +9,787 | +30,025 | +12,851 | +8,112 | +6,104 | +2,958 |
| `queryable`, `cbdfcef433` | +46,134 | +9,787 | +36,347 | +11,366 | +7,358 | +11,594 | +6,029 |
| moved | | | **+6,322** | -1,485 | -754 | **+5,490** | **+3,071** |
| `liveliness`, `cd4e64b41a` | | +9,149 | +7,829 | +10,368 | +1,852 | -4,222 | -169 |
| `liveliness`, `cbdfcef433` | +26,148 | +9,149 | +16,999 | +13,483 | +1,285 | +1,711 | +520 |
| moved | | | **+9,170** | **+3,115** | -567 | **+5,933** | +689 |
| `liveliness-get`, `cd4e64b41a` | | 0 | +5,364 | +3,214 | +932 | +23 | +1,195 |
| `liveliness-get`, `cbdfcef433` | +6,426 | 0 | +6,426 | +4,225 | +881 | | |
| moved | | | +1,062 | +1,011 | -51 | | |

The `cd4e64b41a` rows are `twin-budget.md` section 2.2 and `twin-query.md` section 1; "the
rest" is keyexpr, language, driver and transport together (the `cbdfcef433` reading names its
three largest areas only, so the rest is the total less those three).

What moved, read off the two tables:

- **The codec's share moved most** (+5,490 in `queryable`, +5,933 in `liveliness`): the codec
  lane's (codec-forge). The `liveliness` step's codec was negative at `cd4e64b41a` (-4,222: the
  step took codec out of the build, the generated reader of the Declare reaching the token arms
  through a path the base already linked); it is positive now. Which bodies moved is the codec
  lane's to read; this lane does not change the codec.
- **The session's share of `queryable` and both doors' shares fell** (-1,485, -754, -567): the
  twin-tables steps (T1 to T6a) folded each kind's declare and undeclare bodies into one, so the
  queryable's undeclaration and announcement are no longer bodies of the step.
- **The session's share of `liveliness` rose** (+3,115) and of `liveliness-get` (+1,011). The
  one declaration (`declare_entity_on_wire`), the one undeclaration (`undeclare_row`) and the
  one telling (`replay::told`, `Retract::tell`) are one body each, written once for every kind:
  the base step links them with the subscriber's arm alone, and each kind's step adds its arms to
  those bodies (`EntityOrder::Token`, `LivelinessSubscriber`, the group's ask of a liveliness
  subscriber, the Interest's Final as its retraction). Those arms are the kinds' data and stay;
  what is left per kind is section 2.
- **The rest of `queryable` rose** (+3,071) in areas this reading does not name. To be read off
  main's explain run (section 5) before a step is written for it.

## 2. What is still per kind in the session and the doors

Bodies by name, bytes from the twin's full-case reading by symbol (the newest one kept, before the
twin-tables steps; a body the steps folded is marked) and from `twin-query.md` section 3 (step
libraries at `cd4e64b41a`):

| part | bodies | bytes | zenoh-pico | the structure that replaces it |
|---|---|---:|---|---|
| P1 the let-go walks | `let_go_of_drained`, generic over each walk's closure: one instance per kind and per call site (`let_go_of_released` four, `call_queryables`, `hand_row_by_row`, `end_get_call`, `end_liveliness_call`, `end_own_call`), each with the session's lock, the slot walk and the row's drop inlined | inlined into `call_queryables::{closure#0}` 831 and `{closure#0}::{closure#0}` 1,066, `hand_row_by_row::{closure#0}` 535 and the delivery's walk | none: a row is freed where its undeclaration is | one walk over a table named as data (`SessionTables::release_drained_row`, a `TakenRow` the caller drops), the gets' walk one body: K1 |
| P2 the peers' tokens | `PeerTokens` (`declare/liveliness_subscriber.rs`): `bind_declared`, `unbind_undeclared`, `retracted_key`, `take_token_view`, `next_known_token`, `replay_known_tokens`, `flush_on_link_loss_while`, `sourced_id` | to read (section 5) | one map of id to key for every peer (`_remote_tokens`, `src/session/liveliness.c`) | the peers' tokens rows of the one peer table (`RemoteDeclPeer`, `declare/remote.rs`) under `DeclKind::Token`, a token's presence counted per key: K3 |
| P3 the token fan | `hand_token_row_by_row` 383 and its closure 166, `pin_next_liveliness_subscriber` 60, `end_liveliness_call` 52, beside `hand_row_by_row` and `pin_subscribers` | 661 | `_z_trigger_liveliness_subscriptions_declare` 245, `_undeclare` 220 | the one pinned fan over a row kind (twin-tables T5): K4 |
| P4 a declaration told per kind | `SubscriberRow::declare`, `QueryableRow::declare`, `liveliness::declare_token`, `liveliness::ask` and their retractions, each a send of its own (`send_declare_subscriber`, `send_declare_queryable`, `send_declare_token`) over the one `LentDeclaration` writer | to read | `_z_send_declare` once | one send of a `LentDeclaration` the row names: K2 |
| P5 the queryable's door | `query::declare_queryable_in` 2,972, `declare_queryable_on` 2,143, `queryable_sink_at` | 6,371 (step libraries) | `_z_declare_queryable`, `_z_register_queryable` 1,370 | the door validates and hands the session one declaration; the sink a row's handle (twin-doors 3.7): K5 |
| P6 the query object | `clone_query_marshal` 1,742 (seven drops of its copies) | 1,742 | `z_query_clone`: a count | the copies one value with one drop (about 100), then the query a row's handle (the clone a count): K6 |
| P7 the liveliness doors | `declare_liveliness_subscriber_in` 796, `declare_token` 361, `marshal_liveliness` 299, `declare_liveliness_subscriber_with` 287 | 1,743 | `z_liveliness_declare_token`, `z_liveliness_declare_subscriber` | the door family of the subscriber with the kind as data (one body for the two subscribers): after K5 |

Already one: the queryable's answer path. A query read where it lies (`hand_lent_query`) and one
copied (`hand_owned_query`) end in `hand_query` and `call_queryables`, which read nothing of the
face the query came from (`engine/queries.rs`); a group's query takes the same walk.

## 3. The structure

As section 3.0 of `twin-budget.md` writes it for L3: entities are rows, the kind is data.

- **A row's life is one body.** Its declaration, its telling, its retraction and its let-go read
  the kind off its table (`DeclaredRow`, `DeclaredTable`); typed code is a column's move in and
  out alone (P5 of `docs/c-abi-architecture.md`).
- **A peer's declarations are one table.** Subscribers, queryables and tokens a peer declared are
  rows of `RemoteDeclPeer`, the kind passed; a token's presence is a count per key, so two
  tokens on one key are one presence and the last one's retraction alone is told (zenoh-pico keeps
  one map of id to key, `_remote_tokens`, and tells each token's own). Which of the two a
  subscriber is told is behaviour, settled in K3's design before its code.
- **One fan.** A record of any kind is handed to the rows of the kind its message reaches by one
  pinned walk, the calls made after the lock.
- **A door is a translation.** Validate, map the handle to a row, call one session body.

## 4. The steps

Each is one commit that compiles alone; each is read by main on both cases and taken back if it
does not shrink. "Red" names the line whose change turns its test red.

| step | what | `pico-api-coop-nostd` | `pico-client-coop-nostd` | receive Ir |
|---|---|---:|---:|---|
| K1 | one let-go walk: `SessionTables::release_drained_row(table, cursor)`, `CoopEngine::let_go_of_drained_rows(table)` and `let_go_of_drained_gets` replace the per-kind closures at every call site; out of line in the round form, the one that walks more than one table | -600 to -1,200 (seven inlined walks to two bodies): `queryable` -300 to -600, `liveliness` -150 to -300, `query` -100 to -250 | 0 (one walk, the subscribers', inlined as before) | 0: a walk runs only after a call that ended an undeclared row |
| K2 | one send of a declaration: `told` and `Retract::tell` hand the link a `LentDeclaration` built from the row, through one `send_declaration` | -300 to -700 | 0 to -100 | 0 |
| K3 | the peers' tokens rows of `RemoteDeclPeer` under `DeclKind::Token`, presence per key | `liveliness` -3,000 to -5,000 (to price off the explain run) | 0 (no liveliness) | must not rise (a Declare of a token) |
| K4 | the token fan the one pinned fan | -400 to -700 | 0 | must not rise |
| K5, K6 | the queryable's door and the query object | -1,500 to -3,000 | 0 | 0 |

K1 is written in this lane (section 6); K2 to K6 are written after main's explain run prices
them (section 5), K3 first, since it is the largest and its design is set by T6a's `DeclKind`.

## 5. What main is asked to read

1. `size_ledger_gate.py --explain` of `pico-api-coop-nostd`'s step libraries before and after
   `liveliness` at `cbdfcef433`, and the same pair at `cd4e64b41a`: which bodies the
   +3,115 of the session's share is, and the `liveliness` step's codec bodies (for the codec
   lane).
2. The same for `queryable`, the areas of "the rest" (+3,071) by body.
3. The twin's whole-library explain at K1's SHA: `let_go_of_drained` in two bodies, no walk
   inlined into `call_queryables` or `hand_row_by_row`.

## 6. Landed steps

None built in this lane; each row's bytes are the estimate main's reading replaces.

- **K1.** `SessionTables::release_drained_row(table, cursor)` answers a drained row of the table
  named as a `TakenRow`, `None` for a table whose rows hold no callback. In the engine,
  `let_go_of_drained_rows(table)` and `let_go_of_drained_gets()` are the two walks;
  `let_go_of_released` walks `CALLED_TABLES` with the first and the gets with the second, and
  the ends of a call (`call_queryables`, `hand_row_by_row`, `end_liveliness_call`,
  `end_own_call`, `end_get_call`) name their table. Both are out of line under `wz_round`
  alone, so the client, which walks one table at one place, keeps it inlined. Test:
  `session_tables::tests::one_walk_by_table_lets_go_of_each_kinds_drained_rows` (red: an arm of
  `release_drained_row` that calls another kind's `release_drained_*`, wraps another variant,
  or answers `Tokens` with a row); the engine's walks stay held by `tests::closure_drops`,
  `tests::round` and the queryable and liveliness tests, which let go of rows through them.
