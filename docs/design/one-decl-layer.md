# One layer per declaration

Status: in progress, 2026-12-20.

Replacement `ONE-decl-layer`. Declaring an entity is two layers in wz: the engine's `declare_row`
(`crates/wz-capi-coop/src/engine.rs`) takes the session, has the tables' `SessionTables::declare`
(`crates/wz-session-core/src/session_tables/own_key.rs`) name the key and write the row, then
tells the peers. zenoh-pico does both in one body per kind. This note reads the two side by side,
states which body keeps each job, and names the wz bodies each step deletes.

Figures are the api image (`pico-api-coop-nostd`) at 14c06db55f, from its size receipt;
zenoh-pico's are the same build's explain report, by symbol (the report has no per-line reading of
zenoh-pico bodies, so the table names what a body does beside its bytes).

## 1. zenoh-pico: the row is filled in place, and an id is all that is answered

| body | bytes | what it does |
|---|---:|---|
| `_z_declare_subscriber` | 170 | fills the caller's `_z_subscriber_t`, declares the row, clears it on a refusal (`vendor/zenoh-pico/src/net/primitives.c` @ `_Z_CLEAN_RETURN_IF_ERR(ret, _z_subscriber_clear(subscriber));`) |
| `_z_register_subscriber` | 604 | one `_z_subscription_t` filled in place, its key declared into it (`vendor/zenoh-pico/src/net/primitives.c` @ `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr),`), the row registered, the peers told, the id answered (`vendor/zenoh-pico/src/net/primitives.c` @ `*sub_id = s._id;`) |
| `_z_register_subscription` | 605 | the row written under the session's lock |
| `_z_make_decl_subscriber` / `_z_send_declare` | 94 / 76 | the declaration made of the key and sent |
| `_z_unregister_subscription` | 201 | the row taken back where the send failed |

Nothing the caller handed is answered back to it: what the send needs is read from the caller's
arguments, which it still has.

## 2. wz: what the tables answer is a second copy

| body | bytes | what it does |
|---|---:|---|
| `Session::declare_row` | 3,433 | the session's take, the peers told, the row taken back |
| `SessionTables::declare` | 4,405 | the key named, the row written, the answer made |

The tables' answer (`Made`) carried three values beside the row, the entity's own declaration and
its id. Read against their uses:

| value | who else holds it | who read it |
|---|---|---|
| `Made::listener` (`ListenerFacts`) | the order the door made (`ListenerAsk`), and the row | the engine, for `history` and for how the router hosts it |
| `Made::interest` | the row (`WriteFilterRow::group_ask`) | no engine code |
| `Made::told` | nobody: it is the step's telling | the engine, which tells it |
| `NotDeclared::gone[1]` | nobody | the engine, which sent nothing for it: the declaration was made in the same take, so no peer was told it |

## 3. The one body of each job

The row and its key are written by `SessionTables::declare`, whoever declares; the session's take,
the telling and the take-back are `Session::declare_row`'s. No body is added. Each step deletes
what is carried between the two, or read twice.

| step | what goes | estimate, api bytes |
|---|---|---:|
| 1 | the answer's copies: `ListenerFacts`, `Made::{told,interest,listener}`, `Made::past_take`, `NotDeclared`, `SessionTables::untell`, `ListenerAsk::carrying` | -700 to -1,200 |
| 2 | a declaration's row found again: `own_at`, `row_keys`, the second lookups of `tell_keyexpr`, `declare_own`, `declare_keyexpr_on`, `admit_key` and `entity_over` | -200 to -500 |
| 3 | the retraction's answer (`RowGone`) moved through `release_entity` and `undeclare_row_as` | -600 to -1,000 |
| 4 | the place carried by value: `EntityPlace`, `SubscriberPlace` | -500 to -900 |
| 5 | the key row's two bodies, `declare_keyexpr_on` and `declared_as` | -400 to -700 |

The estimates are read off the line table; each step's measured bytes go to its own record under
`deploy/size-steps/register/`. Step 1 measured api -1,200, nostd -864, pdef -1,052 and ship
-1,712, and the order after it follows what a declaration costs as it runs: finding a row of the
tables is the part where a queryable costs most over a subscriber.

## 4. Step 1: nothing is answered twice

- The engine reads `history` and the hosting of the order before the take, where the order still
  lies in the door's place, as zenoh-pico reads its caller's arguments.
- `SessionTables::declare` writes what is to be told to a `KeyTold` of the caller's, and answers
  `RefusedAt` alone where it refuses. What is left to retract then is the retired declaration a
  full table evicted, which `KeyTold::evicted` names.
- A declaration the refused step made goes with its row (`KeyGoes::WithRow`): no peer was told it,
  so it is neither retired nor answered. One that was held again is let go of as its holder's going
  does.
- The program's callback is not carried with the key's wire name: the row keeps no such name.

The order of the refusals, what is told and the order it is told in are as before. RAM: no static
changes; the answers are frames.

## 5. Tests of step 1

In `crates/wz-session-core/src/session_tables/tests.rs`:
`a_refused_id_retires_a_revived_declaration_again` (a refused declaration's own key gone with its
row, the evicted one left to retract), `a_declaration_takes_its_key_and_row_in_one_step` (a refused row leaves nothing declared),
`an_asks_facts_reach_the_row_and_come_back_with_a_refusal`, and
`a_filter_asks_its_faces_as_its_rule_says_and_keeps_its_groups_name` (the groups' name read of
the row).

## 6. Step 2: a declaration's row is found once

One declaration of a queryable on a key not declared before looked the same key expression row up
seven times, a subscriber's five; every lookup but the one that reads it is deleted. The whole
declaration runs under one take of the session, so no row can go between the find and the use, and
the handle the first find answers names it to the end.

| body | queryable, before | after | subscriber, before | after |
|---|---:|---:|---:|---:|
| `declare_own`: whether it is told, whether the gate refuses it | 2 | 1 | 2 | 1 |
| the key's form: the declaration it is named by, the one it owns | 2 | 0 | 1 | 0 |
| `admit_key`: its count, at the same two | 2 | 1 | 1 | 1 |
| `tell_keyexpr`: the entity's own, told as it was made | 1 | 0 | 1 | 0 |
| | 7 | 2 | 5 | 2 |

A declaration the program made and hands is found once by `keyexpr_at`, as the handle the caller
keeps may be of a row that went before the call. A key declared again is held at the row the walk
found (`declare_keyexpr_on`), a retired one alone being looked up again, as it is changed. The
address of an entity's own words answers the row with its handle (`SlotsRef::row_over`).
`evict_retired_keyexpr` keeps its second lookup: the walk reads and the entry it takes out
changes the table, and it runs on a full table alone.

Tests: `a_declaration_held_back_names_no_key_until_its_first_entity_tells_it` and those of `declare_own` and
`declare` in `crates/wz-session-core/src/session_tables/tests.rs`, which read what is told, held
and given back, and `a_paged_table_reads_and_changes_rows_across_its_pages` in
`crates/wz-session-core/src/slot_map/tests.rs`.

## 7. Step 3: what a row tells is read of the row

A value that follows from another the row keeps is kept once and read where it is told.

| value | kept beside | read now |
|---|---|---|
| what a declaration tells a face | a reader of its own in the walk of a face's replay (`next_declared`) and one for a declaration told as it is made | one reader, `SessionTables::declared_as` |
| the name of a write filter's Interest (`InterestName`, `KeptName`, `HeldInterest`) | the key declaration the row holds and the key | `SessionTables::filter_interest`, by the declaration as it stands |
| a write filter's entity id in the port (`SessionApi::filter_facts`) | the facts' words beside the key's loan | `FilterFacts::beside_loan` |
| the key an entity's retraction names (`RetractionKey` in `Retraction`, `RetractAs`) | the declaration of the entity's own key the row holds | `retraction_names`, by that declaration as it stands |

A door that names a declaration for the retraction states it as the entity's own
(`Session::declare_entity_on_links`), so the row's one hold is what the retraction is named by, and
the search of the key expressions' rows by the id it named is gone with it.

A row of a kind the build declares to no peer tells a face nothing, so the walk passes over it: the
face is settled by the walk's end and owes no retraction of it.

Tests: `a_kind_the_build_declares_to_no_peer_is_passed_over` in
`crates/wz-session-core/src/session_tables/told/tests.rs`, and
`a_retraction_names_what_its_declaration_stated`,
`a_named_retraction_without_its_declaration_names_the_key_whole` and
`an_entitys_retraction_is_read_off_its_kind` in `crates/wz-session-core/src/session_tables/tests.rs`.
