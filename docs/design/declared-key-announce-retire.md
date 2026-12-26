# When a declared key goes on the wire, and when it leaves

Status: design, 2026-12-09.

Two session policies decide when the peers are told a key expression the program declares, and
when they are told it went: `declared-key-announce` and `declared-key-retire`. Both default to
upstream's behaviour, which zenoh-pico shares, and the runtime profile `extended` turns both on
(`at-first-entity` and `at-close`).
This note fixes the key table's states, the one place each move happens, and the tests, before
the code.

## 1. What upstream does

- **Announce.** zenoh sends a key's declaration as the program declares it
  (`zenoh/src/api/session.rs` @ `body: DeclareBody::DeclareKeyExpr(DeclareKeyExpr {`);
  zenoh-pico does the same (`vendor/zenoh-pico/src/net/primitives.c` @
  `z_result_t _z_declare_resource(_z_session_t *zn, const _z_string_t *key, uint16_t *out_id) {`).
- **Retire.** zenoh sends the undeclaration when the last holder lets go
  (`zenoh/src/api/session.rs` @ `body: DeclareBody::UndeclareKeyExpr(UndeclareKeyExpr { id: expr_id }),`);
  zenoh-pico likewise (`_z_undeclare_resource`).

Neither is required by the protocol: a peer resolves an id only on a message that names it, so a
declaration no message names is never read, and one never retracted costs the peer a row, not a
wrong answer.

## 2. The features

| | Meaning | wz mechanism | Package part | How a gain is measured |
|---|---|---|---|---|
| announce | Do not spend a declaration, and a peer's row, on a key that nothing is ever published or subscribed under. | `declared-key-announce` = `at-declare` (upstream) or `at-first-entity`: a key is told the peers when the first publisher, subscriber, queryable, querier, token or liveliness subscriber is declared on it; until then a put, a delete or a get on it sends the key whole. | It states `at-first-entity` in the session's extension document. | Declarations on the wire, and peer rows, for a program that declares keys it uses only for one-shot puts: counted from the frames of one run under each value. |
| announce, for a peer | Do not spend a declaration, and a peer's row, on the key of a publisher or a querier nobody listens to. | `declared-key-announce` = `at-first-match`: a publisher's key, a querier's and one the program only declared are told every link when a peer first declares a subscriber or a queryable whose key meets it or a key beneath it; a subscriber's, a queryable's and a token's as under `at-first-entity`. | It states `at-first-match` in the session's extension document. | As above, for a program whose publishers mostly have no subscriber. |
| retire | Do not churn declarations of a key that a program declares and lets go of again and again. | `declared-key-retire` = `at-undeclare` (upstream) or `at-close`: the last holder's release of a told key sends nothing; the key stays under its id until the close, and a new declaration of it takes the row back with nothing sent. A full table makes room of the oldest such key, retracted on the wire then. | It states `at-close`. | Declare and undeclare messages for a declare-release loop of N rounds: 1 + 0 under `at-close`, N + N under `at-undeclare`; counted from the frames. |

No gain is claimed until the counts are taken.

## 3. The key table's states

A row is in one of three states (`KeyexprStage` in `crates/wz-session-core/src/session_tables.rs`):

- `Local`: the session's alone. Every naming of a key reads the row only when it is told, so an
  entity's key, a put's, a delete's and a get's go whole while it is `Local`.
- `OnWire`: told the peers. Replayed to every new link.
- `Retired`: told, no holder left, kept under `at-close`. Replayed as `OnWire` is.

The moves, each at one place:

- made: `OnWire` under `at-declare`, else `Local` (the session's rules, set as the links open,
  before anything is declared);
- `Local` to `OnWire`: the engine's `name_key`, the one key step of every entity's declaration,
  before the entity is told; a matching listener tells nothing, since no peer is told of it; a
  refusal from a client's one link puts the row back to `Local` and refuses the entity;
- `Local` to `OnWire` for a match, under `at-first-match` alone: a write filter leaves its key
  `Local` unless a peer already declares what it names (`SessionTables::declare`), and the
  program's own declaration asks the same as it is made. After that the peer's declaration tells it:
  the read that writes the declaration finds that it reaches a held-back key, the write of the
  verdicts owes the telling (`Declarations::write_verdicts_at`), and the thread that let the
  session go tells it, ahead of the matching listeners (`Session::tell_matching`). It is told to
  every link, those whose peer declared nothing among them, so no state is kept per link and a put
  asks nothing it did not ask before; the subscriber's going does not take it back;
- `OnWire` to `Retired`: the last release under `at-close`;
- `Retired` to `OnWire`: the next declaration of the same key, held under its id;
- gone: the last release of a `Local` row (nothing sent), of an `OnWire` row under
  `at-undeclare` (retracted), a take-back of a declaration no link took, and the eviction of a
  `Retired` row when the table is full (retracted).

What the session receives is not touched: the peers' declarations are another table.

## 4. Costs

One state byte per key row, padded to the row's alignment. Nothing on the paths that do not name a
declared key. Under `at-first-match` a peer's declaration is read against the held-back keys once
per count of their moves, and a build whose domain lacks the value compiles that out
(`HOLDS_FOR_MATCH`).

## 5. Tests

- `wz-session-core`: `a_declaration_held_back_names_no_key_until_its_first_entity_tells_it`,
  `a_declaration_no_peer_was_told_goes_with_nothing_to_retract`,
  `a_retired_declaration_keeps_its_id_and_is_held_again_with_nothing_told`,
  `a_full_table_makes_room_of_a_retired_declaration`,
  `a_write_filters_key_waits_for_a_peers_match_where_the_policy_says`,
  `a_held_back_key_is_found_for_the_peers_declaration_it_waits_for`,
  `a_declaration_reaches_the_keys_it_meets_and_those_it_lies_beneath`.
- `wz-capi-coop`: `a_declared_key_goes_on_the_wire_with_its_first_entity_where_the_policy_says`,
  `a_key_no_entity_was_named_by_leaves_nothing_on_the_wire`,
  `a_released_key_stays_declared_until_the_close_where_the_policy_says`,
  `a_peers_declared_key_is_read_alike_under_every_announce_value`,
  `a_get_on_a_held_back_key_names_it_whole` (`query`), and for `at-first-match` the file
  `crates/wz-capi-coop/src/tests/key_at_first_match.rs`.
