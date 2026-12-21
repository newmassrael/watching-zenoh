# One hold per entity row

Status: reference, 2026-12-20.

Replacement `ONE-decl-hold`, built. A declared entity's row in the one table of entities (`SessionTables`,
`crates/wz-session-core/src/session_tables.rs`) held two key expression declarations: the
caller's, the key was announced on (`EntityKey::prefix`), and the entity's own
(`EntityKey::named`). zenoh-pico's entity holds one. This note reads the two side by side, states
the one hold that is left, and names the wz bodies the step deletes.

Figures are the api image (`pico-api-coop-nostd`) at main 9646a10e1b, from its size receipt;
zenoh-pico's are the same build's explain report at f8ecb8c6b4, by symbol (the report has no
per-line reading of zenoh-pico bodies, so the table names the lines a body is made of beside its
bytes rather than bytes per line).

## 1. zenoh-pico's entity holds its own declaration alone

| body | bytes | what it does with a declaration |
|---|---:|---|
| `_z_declare_subscriber` | 170 | declares the entity's own key, `s._key` (`vendor/zenoh-pico/src/net/primitives.c` @ `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr),`), registers the subscription holding it, and announces the entity on the caller's declaration, read and not held (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(keyexpr, _Z_RC_IN_VAL(zn));`) |
| `_z_register_subscription` / `_z_register_subscriber` | 605 / 604 | the row written: one key, one declaration |
| `_z_declared_keyexpr_declare_non_wild_prefix` | 125 | the own declaration made |
| `_z_interest_send_decl_subscriber` | (in `_z_interest_*`) | an entity told again names its own key (`vendor/zenoh-pico/src/session/interest.c` @ `_z_wireexpr_t wireexpr = _z_declared_keyexpr_alias_to_wire(&_Z_RC_IN_VAL(sub)->_key, zn);`) |
| `_z_undeclare_subscriber` | 505 | the row removed and its one declaration let go of |

The caller's declaration is the caller's: its undeclaration retracts it at once, whatever entity
was announced on it.

## 2. wz held both

| body | bytes | the second hold's part |
|---|---:|---|
| `admit_key` | 842 | the two holds filtered against each other and the handed one, two room checks |
| `number_and_hold` | 176 | a loop over the two holds |
| `SessionTables::undeclare` | 2,565 | the two holds let go of, each a `KeyexprGone` |
| `EntityPlace::write` | (in `declare`, 4,878) | the declaration the key is lent with found among the two |
| `entity_of`, `HeldKeyexprs` | | the pair handed to the engine's callers |

The pair is `HeldKeyexprs` (`(Option<KeyexprHandle>, Option<KeyexprHandle>)`), `RowGone::keys`
(`[Option<KeyexprGone>; 2]`), `KeyAdmitted::holds` and `found` (`[_; 2]` each).

## 3. The step: the row holds one declaration

`EntityKey::holds` answers one declaration, `named.or(prefix)`: the entity's own where it has
one, else the one its key is named by. That is the declaration the row's key is lent with already
(`EntityKey::lent`), so the loan and the hold are one. `prefix` stays a handle the first
announcement names the key by; it is read, not held, and a slot handle names a declaration only at
the generation it was taken at, so once the caller's declaration went (or another took its slot)
the key goes whole: `SessionTables::named` and `retraction_names` look the handle up and read
`KeyDeclarationRow::told` before they name it.

Deleted: `HeldKeyexprs`; the pair filtering and the second room check of `admit_key`; the
loop of `number_and_hold`; the second let-go of `undeclare`; `RowGone::keys` becomes
`RowGone::key`; `KeyAdmitted`'s and `EntityPlace`'s arrays become one `Option` each; the
engine's `tell_key_gone` loop. No type is added.

What changes on the wire, only where an entity was announced on a caller's declaration and owns
another (`entity-key-declaration`'s `OwnKeyRule::on_callers_key`): the caller's undeclaration of
its declaration is sent when the caller makes it, not when the last entity announced on it goes,
as zenoh-pico does; the entity's retraction then names its key whole where it was announced on
the declaration that went. Rows of one declaration (no own key, or the own key the caller's)
hold it as before.

What is not taken: the per-kind bounds of the one table (`MAX_SUBSCRIPTIONS` and the rest) are
the build's limits, not a second body.

## 4. Target and RAM

Target: api -150 to -400 B in the entity's bodies (`admit_key`, `number_and_hold`,
`undeclare`, `declare`), the same order in nostd and pdef; ship 0 or less. RAM: no static
changes (a row's fields are as before; `RowGone` and `KeyAdmitted` are frames, one word
smaller each). Measured per step in `deploy/size-steps/register/ONE-decl-hold.toml`.

## 5. Tests

`an_entity_outlives_the_callers_declaration_its_key_was_announced_on`
(`crates/wz-session-core/src/session_tables/tests.rs`): the caller's declaration retracted at
once, the entity named whole as made and in its retraction once it went (also when a later
declaration of the same key took its slot), told again by its own declaration, and its own
declaration retracted with the row. The tests of a row's holds read the one hold.

## 6. Left for the next replacement

The rest of the declaration cell is two layers doing one job: the engine's `declare_row` (3,433
B) and the tables' `declare` (4,878 B), where zenoh-pico's `_z_register_*` writes the row and
the caller's `_z_declare_*` sends the declaration. That is `ONE-decl-layer`, read in its own
note.
