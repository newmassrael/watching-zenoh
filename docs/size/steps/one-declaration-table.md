# One declaration table: a declaration made once, in the tables, on one row

Status: design, 2026-12-18, lane `decl-table-1218`. Structural replacement `DT`; it carries the
size register's OL-8a (the declarations' job to its bound) and L3-1 (a declaration and an
undeclaration one body each), whose rows are folded into its steps. Nothing was built for this
note. The cell, the bodies and the bars are read as stated in each section; section 5 is the
experiment that measures the new body before any step lands.

Readings used:

- the size ledger's explain of 2026-12-17 (schema 6, measured commit `abd85582c6`) for the cases
  `pico-peer-coop`, `pico-api-coop-nostd` and `pico-client-coop-nostd`, by the register's
  families (`deploy/size_register.toml`, `declare` and `interest-replay`);
- the size verdict's receipts of `694b98496f` for the four images (nostd, pdef, api, ship), by
  symbol: the column "nostd/pdef/api/ship" of every table below;
- zenoh-pico at the pinned `6a881c21` (1.10.2), its bodies' bytes off the same explain.

Main moved after both readings: L3-1's steps (b2) to (b5) landed (`a4762dbb9c`, `6df4e15056`,
`09ad768458`, `77cb2e499e`) and the tables give a refused declaration back themselves
(`31938c9c48`, `give_back_named` deleted). The code cited by line is main's at `e54abad383`. The
bytes are re-read on this note's tip (section 4.4) before the first step.

## 1. The cell

The register's `declare` family in the areas sessions, driver and transport, parted by job. "own"
is the session's own declarations and undeclarations of every kind (the job this replacement
takes); the rest are bodies the family's patterns match that do other jobs, each owned elsewhere.

| case | family wz | own wz | zenoh-pico own | own over | other jobs in the family |
|---|---:|---:|---:|---:|---|
| peer | 16,077 | 14,244 | 4,561 | 3.12 | 1,833 a peer's declarations (`PinReach::reaches`, `registry::FaceSets`) |
| api | 31,883 | 20,189 | 4,974 | 4.06 | 6,800 a get's replies and an entity's calls (`registry::admit_to` 2,295, `Dispatch::pin_request` 1,354, `take_get` 921, `settle_leg` 589, `entity_call_ended` 554, `entity_as` 478); 2,465 the connectivity listener's door (zenoh-pico 731); 2,429 a peer's declarations |
| client | 15,705 | 14,279 | 4,561 | 3.13 | 1,426 a peer's declarations |

The family's `registry::` pattern takes in the get's reply admission, which is the query job's
(OL-8e) and no declaration: OL-8a's `deletes` named `registry::admit_to` for that reason. It
leaves this replacement and goes to its job's row (section 6).

Own, by layer (peer / api / client): the session core's tables 8,980 / 10,739 / 8,967; the
engine's declaration 4,336 / 7,921 / 4,384; the doors' share in these areas 928 / 1,088 / 928;
the api's group send of a declaration (`SessionLinkActions::send_declare_entity_in`) 441.

## 2. zenoh-pico's declaration, line by line

A subscriber, `vendor/zenoh-pico`. Bytes are each body's whole, every area, peer / api / client.

| step | where | body | bytes | what it does |
|---|---|---|---:|---|
| door | `src/api/api.c:2374-2399` | `z_declare_subscriber` | 190 / 190 / 190 | takes the closure, defaults the options, nulls the handle |
| entity | `src/net/primitives.c:253-263` | `_z_declare_subscriber` | 170 / 170 / 170 | weak session, drop sync group (`_z_sync_group_create` 159) |
| id | `src/net/primitives.c:214` | `_z_get_entity_id` | 16 | the session's next id |
| key | `src/net/primitives.c:219`, `src/session/keyexpr.c:556-563` | `_z_declared_keyexpr_declare_non_wild_prefix` | 125 | the key's non-wild prefix (`_z_keyexpr_non_wild_prefix_len` 70) |
| key | `src/session/keyexpr.c:506-531` | `_z_keyexpr_declare_prefix` | 416 | copies the whole key into the entity's key, an rc of the prefix's declaration |
| key | `src/session/keyexpr.c:28-37` | `_z_keyexpr_wire_declaration_new` | 113 | declares the prefix, keeps its id and length |
| key | `src/net/primitives.c:96-113` | `_z_declare_resource` | 273 | registers the prefix, sends its declaration, unregisters it on a refused send |
| key | `src/session/resource.c:181-188` | `_z_register_resource` | 78 / 124 / 78 | the lock |
| key | `src/session/resource.c:130-179` | `_z_register_resource_inner` | 835 | finds the key (`_z_get_resource_by_key_inner` 90) and counts it once more, or pushes a row with a new id (`_z_get_resource_id` 18) |
| key | `src/net/primitives.c:52-63` | `_z_send_declare` | 76 | the send and the reconnect cache (`_z_cache_declaration` 75) |
| row | `src/net/primitives.c:221-228` | `_z_sync_group_create_notifier` | 107 / 144 / 107 | the callback's drop notifiers |
| row | `src/session/subscription.c:164-203` | `_z_register_subscription` | 570 / 605 / 570 | rc of the row, lock if open, push on the list, unlock, the local write filters told |
| tell | `src/net/primitives.c:235-246` | `_z_register_subscriber` | 618 | names the key on the wire (`_z_declared_keyexpr_alias_to_wire` 104), builds (`_z_make_decl_subscriber` 94, `_z_n_msg_make_declare` 77) and sends the declaration |
| refusal | `src/net/primitives.c:242-245` | `_z_unregister_subscription` | 183 / 201 / 183 | a refused send takes the row back: the one take-back |
| undeclare | `src/net/primitives.c:265-315` | `_z_undeclare_subscriber` | 436 / 515 / 436 | finds the row by id (`_z_get_subscription_by_id` 46 / 90 / 46), builds and sends its retraction (`_z_make_undecl_subscriber` 120, `_z_send_undeclare` 76, `_z_prune_declaration` 292), unregisters the row (183), waits for the callbacks (`_z_sync_group_wait` 61 / 153 / 61) |
| key's end | `src/session/keyexpr.c:39-55`, `src/net/primitives.c:115-135`, `src/session/resource.c:190-215` | `_z_keyexpr_wire_declaration_undeclare`, `_z_undeclare_resource`, `_z_unregister_resource` | 153, 173, 183 / 223 / 183 | the row's key dropped: the prefix's count down, and its retraction sent at zero |

The declaration path sums 4,459 / 4,577 / 4,459 B and the undeclaration 2,124 / 2,397 / 2,124 B,
every area counted. What it does once that wz does more than once:

- the key is held once: the entity's key keeps one rc of the prefix's declaration, taken where
  the prefix is found or made (`vendor/zenoh-pico/src/session/resource.c` @
  `res->_refcount++;`, and @ `res->_refcount = 1;`);
- the row is written once and taken back by one body (`_z_unregister_subscription`), whether a
  send refused it or the program undeclared it;
- each message is built from the values in hand and sent where it is built; nothing describes a
  declaration to another layer to be told later;
- the session's state is checked once, by the lock that opens only on an open session
  (`vendor/zenoh-pico/src/session/subscription.c` @
  `if (_z_session_mutex_lock_if_open(zn) != _Z_RES_OK) {`).

zenoh-pico repeats this flow per kind (`_z_register_queryable`, the liveliness ones, the
publisher's), so its family grows with the kinds a build links; wz writes one body for every kind.
The family, not one kind's path, is the bar (section 4.3).

## 3. wz's same declaration, body by body

Bytes nostd / pdef / api / ship, receipts of `694b98496f`.

| step | layer | body | where | bytes |
|---|---|---|---|---:|
| door | doors | `door::declare_entity` / `door::declare` / `declare_by` | `crates/wz-capi-pico/src/door.rs:390-513` | 876 / 1,087 / 1,093 / 686 |
| door | doors | `session::declaration_prologue` | session read, key canonized, closed refused (`door.rs:408-411`) | 148 / 149 / 149 / 497 |
| order | engine | `Session::declare_entity`, `declare_filtered` | `crates/wz-capi-coop/src/engine.rs:23000-23060` | 888 / 2,027 / 2,087 / 2,622 |
| take | engine | `Session::declare_row` | `engine.rs:19691-20004` | 2,437 / 3,274 / 3,241 / 3,779 |
| key | core | `SessionTables::name_key` | `crates/wz-session-core/src/session_tables/own_key.rs:685-737` | 215 / 215 / 215 / 979 |
| key | core | `SessionTables::declare_own` | `own_key.rs:645-676` | 701 / 745 / 707 / 935 |
| key | core | `SessionTables::declare_keyexpr_on` | `crates/wz-session-core/src/session_tables.rs:5212-5289` | 1,160 / 1,184 / 1,175 / 1,639 |
| row | core | `SessionTables::declare` | `own_key.rs:757-855` | 3,667 / 4,255 / 4,367 / 4,293 |
| row | core | `SessionTables::admit_listener` | `session_tables.rs:5657-5681` | 876 / 1,374 / 1,252 / 1,129 |
| row | core | `admit_key` | `session_tables.rs:4491-4548` | 703 / 912 / 703 / 769 |
| row | core | `number_and_hold` | `session_tables.rs:4576-4594` | 306 / 306 / 306 / 321 |
| row | core | `SubscriberPlace::write_listener` | `session_tables.rs:4734-4780` | 480 / 451 / 518 / 652 |
| tell | core | `SessionTables::tell_keyexpr` | `session_tables.rs:5346` | 116 / 141 / 119 / 124 |
| tell | engine | `Declarations::tell_keys` | `engine.rs:13301-13317` | 361 / 221 / 221 / 175 |
| undeclare | engine | `Session::undeclare_row_as`, `undeclare_entity_as` | `engine.rs:20042` | 460 / 1,164 / 1,078 / 2,758 |
| undeclare | engine | `Declarations::undo`, `tell_gone`, `tell_key_gone` | `engine.rs:13161-13249` | 661 / 1,324 / 1,339 / 1,998 |
| undeclare | core | `SessionTables::undeclare` (with `end_entity`, `settle` inlined) | `session_tables.rs:6039-6168` | 2,154 / 2,508 / 2,560 / 2,998 |
| key's end | engine, core | `Session::release_keyexpr`, `release_keyexpr`, `let_go_of_keyexpr` | `engine.rs:22949`, `session_tables.rs:4295`, `:5299` | 609 / 728 / 640 / 876 |

The engine and core bodies of the declaration sum 11,910 / 15,105 / 14,911 / 17,417 B, those of
the undeclaration 3,884 / 5,724 / 5,617 / 8,630 B.

The data is one row already: every kind's row is a row of the one table of entities, holding the
engine's callback (`SubscriberRow`, `session_tables.rs:4758-4770`). What is done twice is the
procedure, run half in the core and half in the engine, with the declaration carried between them
as records (`DeclareOrder`, `Step`, `KeyTold`, `Made`, `NotDeclared`, `RowGone`):

- **D1, the key held twice.** `declare_keyexpr_on` looks the prefix up in the key arena
  (`session_tables.rs:5222`), finds its row on the same links (`:5230-5232`) and takes its hold
  (`:5250`, `:5282`). The row's admission then finds the prefix again by handle and checks the
  text (`admit_key`, `:4502-4507`), finds the named declaration by its id (`:4511-4520`), keeps the
  key in the arena again (`:4521`), and takes the holds again (`take_holds`, `:4556-4567`), less
  the one the step handed (`Step::handed`, `own_key.rs:591`; `taken = [form.handed(), None]`,
  `session_tables.rs:4531`). zenoh-pico takes one rc.
- **D2, the refusal taken back three ways.** In the tables before the row stands (`give_back`,
  `own_key.rs:874-893`); in the engine under the lock where a client's one link refused a tell
  (`untell` then `undo`, `engine.rs:19856-19907`); after the lock where the plan's write refused
  it (`undeclare_row`, `engine.rs:19944-19951`). zenoh-pico has one, `_z_unregister_subscription`.
- **D3, the tell carried as a record.** The tables write what the peers are to be told into
  `KeyTold` (`own_key.rs:572-582`, `:839-840`) and `Made`; the engine reads it back and looks
  each row up again to tell it (`tell_keys`, `engine.rs:13301-13317`), and on a refusal hands the
  count told back to `untell` (`own_key.rs:861-865`). zenoh-pico sends where it builds.
- **D4, closed checked three times.** The door's prologue (`OnClosed::Refuse`, `door.rs:411`), the
  engine (`is_closing`, `engine.rs:19722`) and the take (`None` for a closed session,
  `engine.rs:19937`). zenoh-pico: `_z_session_mutex_lock_if_open`.
- **D5, two numberings.** A write filter takes its id in the key step (`take_entity_id`,
  `own_key.rs:732-734`), a listener in the row's put (`number_and_hold`, `session_tables.rs:4580-4586`).
- **D6, the undeclaration carried back.** The tables answer `RowGone` (`session_tables.rs:6044-6069`),
  the engine tells it (`tell_gone`, `engine.rs:13208-13233`) and hands it back to be settled
  (`settle`, `session_tables.rs:6158-6168`): three passes over one going.

## 4. The structure

### 4.1 One table, one row, one body each

- **The row holds the facts of its declaration.** An entity's row in the one table of entities
  keeps, beside its callback: its key (the arena's), the one hold of the declaration its key is
  named by (its handle, `None` for a key named whole), its id, its links and whether the peers were
  told it. The key step's and the admission's results are these columns, written once, where the
  row is written; nothing else carries them.
- **The declaration is one body of the tables** (`SessionTables::declare`), in zenoh-pico's order:
  hold the key (found or made, one hold), admit and write the row (room, id, the hold moved into
  the row), tell the key's declaration and the entity through the session's sink, and on a tell the
  sink refuses, undeclare the row by the undeclaration's body with nothing told. Before the row
  stands, the only thing taken is the key's hold, given back by `let_go_of_keyexpr`.
- **The undeclaration is one body of the tables** (`SessionTables::undeclare`): it reads the facts
  off the row, takes the row out, tells the entity's retraction and each key declaration let go of
  last through the same sink, and answers only what the engine lets go of after the lock (the
  callback).
- **The sink** is one trait the core declares and the engine's `Legs` implements once per build:
  tell a key declaration, tell an entity, tell a key's retraction, tell an entity's retraction, each
  answering whether a client's one link refused it. Its bodies are the engine's calls into the
  telling as they are now (`announce_key`, `announce_whole`, `retract`, `end_interest`); the inside
  of the telling is the declaration writer's (decl-sync, `docs/design/l3-sessions-1215.md` section 4)
  and does not change.
- **The engine keeps one door each.** Declare: the closing check (once, the take's `None`), the
  lock with its legs, `SessionTables::declare`, and after the lock the callback let go of on a
  refusal and the features' tails that read the row once it stands (matching, a liveliness
  subscriber's history, the router's hosting, an aggregate). Undeclare: the lock, the undeclaration,
  the wait for the row's calls, and the callback let go of.

### 4.2 What goes

Whole, with their bytes (nostd / pdef / api / ship):

| body | step | bytes |
|---|---|---:|
| `SessionTables::name_key` | DT-2 | 215 / 215 / 215 / 979 |
| `SessionTables::tell_keyexpr`, `untell`, `untell_keyexpr` as entries | DT-2 | 116 / 141 / 119 / 124 |
| `Declarations::tell_keys` | DT-2 | 361 / 221 / 221 / 175 |
| `Declarations::tell_gone`, `tell_key_gone` | DT-3 | 382 / 904 / 920 / 800 |
| `number_and_hold` | DT-4 | 306 / 306 / 306 / 321 |
| `Session::declare_entity`, `declare_filtered` as bodies apart | DT-5 | 888 / 2,027 / 2,087 / 2,622 |

The records `Step`, `KeyTold`, `NotDeclared`, `RowGone` and `Made`'s `own`, `made`, `id` and
`told`, the key form's handed hold (`KeyForm::handed`, `own_at`, `owning`) and `take_holds` go with
their steps. Shrunk, not deleted: `SessionTables::declare` (it takes in the key step, the row's
write and the tells), `Session::declare_row` (the take keeps the lock and the features' tails;
its tell, its refusal under the lock and its after-lock take-back go), `admit_key` (its second
find of the prefix and of the named declaration), `declare_own` and `declare_keyexpr_on` (one key
step), `Declarations::undo` (the join and the features' tails), `undeclare_row_as`.

### 4.3 The bar, per case

The cell's bar is zenoh-pico's own declarations at 1.0: peer 4,561, api 4,974, client 4,561 B in
sessions, driver and transport, against 14,244, 20,189 and 14,279 now. The structure's estimate,
by the bodies of section 3: the declaration's engine and core bodies from 11,910 B on nostd to
about 5,200 (one table body of about 4,000, an engine door of about 1,200), the undeclaration's
from 3,884 to about 2,200; about -8,400 on nostd, and in proportion about -11,000 on pdef and api. Read by
family (an estimate: the family counts three areas of each body, the receipts the whole) that
lands peer and client near 6,000 (1.3) and api near 9,300 (1.9). The rest to 1.0
is the kinds' branches inside the one body (a write filter's, a queryable's, a token's, a
liveliness subscriber's, each a match arm where zenoh-pico links one copy per kind it uses), which
the experiment of section 5 reads by line; a kind's facts as data (`docs/size/win-design/sessions-one-layer.md`
S1) is the next step of this replacement if it does.

### 4.4 Re-read on this note's tip

The receipts of section 3 predate L3-1's (b2) to (b5) on main. The size verdict of this note's tip
measures main's code as it is (the note changes no code), and the table of section 3 is read again
from its receipts before DT-1.

## 5. The completion proof: one monomorphic experiment

Before DT-2, DT-1 routes the subscriber's declaration and undeclaration alone through the new
bodies: `SessionTables::declare` and `undeclare` with the sink, instantiated once, with the engine's
legs as the one sink type, every other kind on the old path. Its receipts are read by symbol on
the four images: the new bodies' bytes against the bytes of the old bodies section 4.2 deletes
whole and of the parts section 4.2 shrinks, as each is in the base. It passes when, on each of
nostd, pdef, api and ship, new minus deleted is at or below 0 for the whole path (declaration,
undeclaration, the engine's door). It fails when any image reads above 0; then the structure is
read by line and drawn again before DT-2, as L3-1's (b) was on 2026-12-16 when its bodies took the
engine's branches in and deleted none of the same size.

DT-1 lands as a step of this replacement whatever its image deltas (they are recorded in its row);
its pass or fail decides DT-2.

## 6. Steps

Each step deletes its old path whole and keeps every test green; each moved behaviour keeps the test
that holds it, named below.

| step | structure | deletes | held by |
|---|---|---|---|
| DT-1 | the sink, and the subscriber's declaration and undeclaration through it (section 5) | nothing yet: measured | `session_tables::tests` `the_one_declaration_reads_each_kinds_facts_and_hands_a_refused_callback_back`, `a_refused_declaration_spends_no_id_and_keeps_no_key`; `engine::replay` `a_refusal_fails_a_declaration_whole_in_a_clients_session_alone` |
| DT-2 | every kind's declaration through the sink; a refused tell undeclares the row inside the tables | `name_key`, `tell_keys`, `tell_keyexpr`, `untell`, `untell_keyexpr`, `give_back`, `Step`, `KeyTold`, `NotDeclared`, the engine's refusal under the lock | `a_key_step_evicts_a_retired_declaration_only_on_a_full_table`, `a_key_step_refuses_a_set_and_a_spent_id_with_nothing_declared`, `a_refused_entitys_last_hold_is_kept_for_the_table_to_let_go` |
| DT-3 | every undeclaration through the sink | `tell_gone`, `tell_key_gone`, `RowGone`'s telling fields, `settle` | the undeclaration tests of `session_tables::tests` and `engine` |
| DT-4 | the key held once, the row numbered once | `number_and_hold`, `take_holds`, `admit_key`'s second finds, `KeyForm::handed`, `own_at`, `owning`, the key step's `take_entity_id`; `declare_own` and `declare_keyexpr_on` one key step | `spent_entity_ids_refuse_a_declaration_rather_than_wrap`, `an_entity_whose_declaration_has_no_room_for_a_holder_is_refused`, `a_refused_id_retires_a_revived_declaration_again` |
| DT-5 | the engine one door each; closed read once | `Session::declare_entity` and `declare_filtered` as bodies apart, `order_of`, the prologue's closed refusal, the after-lock take-back of `declare_row` | the doors' declaration tests of `wz-capi-pico` |

The rows in `deploy/size-steps/register/`: `DT-1` to `DT-5`. OL-8a and L3-1 are folded into
them; `registry::admit_to`, which OL-8a named, is the get's (OL-8e). The replacement is judged when
DT-5 lands: the cell at or under the estimate of section 4.3, no old body beside its new one, RAM
not grown.
