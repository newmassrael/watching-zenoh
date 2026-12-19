# One layer per declaration (replacement ONE-decl-layer)

Declaring an entity is two layers in wz: the engine's `declare_row`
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
| 2 | the key's name read again: `row_keys`, `retraction`, `interest_name`, the second read of `DeclareOrder::new` | -400 to -800 |
| 3 | the place carried by value: `EntityPlace`, `SubscriberPlace` | -500 to -900 |
| 4 | the retraction's answer (`RowGone`) moved through `release_entity` and `undeclare_row_as` | -600 to -1,000 |
| 5 | the key row's two bodies, `declare_keyexpr_on` and `declared_as` | -400 to -700 |

The estimates are read off the line table; each step's measured bytes go to its own record under
`deploy/size-steps/register/`, and the rest of the table is read again after step 1.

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
