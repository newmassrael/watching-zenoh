# One declaration table: a declaration made once, in the tables, on one row

Status: design, 2026-12-18, lane `decl-table-1218`. Structural replacement `DT`; it carries the
size register's OL-8a (the declarations' job to its bound) and L3-1 (a declaration and an
undeclaration one body each), whose rows are folded into its steps. Nothing was built for this
note. The cell, the bodies and the bars are read as stated in each section; section 5 is the
experiment that measures the new body before any step lands.

Readings used:

- the size ledger's explain of main at `e54abad383` (schema 6, run by the coordinator) for the cases
  `pico-peer-coop`, `pico-api-coop-nostd` and `pico-client-coop-nostd`, by the register's
  families (`deploy/size_register.toml`, `declare` and `interest-replay`);
- the size verdict's receipts of main at `e54abad383` (this note's tip) for nostd, pdef and api, by
  symbol: the column "nostd / pdef / api" of the tables of sections 3 and 4;
- zenoh-pico at the pinned `6a881c21` (1.10.2), its bodies' bytes off the same explain.

Both readings are main's after L3-1's steps (b2) to (b5) (`a4762dbb9c`, `6df4e15056`, `09ad768458`,
`77cb2e499e`) and the tables' own give-back (`31938c9c48`). The code cited by line is main's at
`e54abad383`.

## 1. The cell

The register's `declare` family in the areas sessions, driver and transport, read on the explain
of main at `e54abad383` (2026-12-18) and parted by job. "own" is the session's own declarations
and undeclarations of every kind (the job this replacement takes); the rest are bodies the
family's patterns match that do other jobs, each owned elsewhere.

| case | family wz | own wz | zenoh-pico own | own over | other jobs in the family |
|---|---:|---:|---:|---:|---|
| peer | 17,580 | 15,757 | 4,561 | 3.45 | 1,823 a peer's declarations (`PinReach::reaches`, `registry::FaceSets`) |
| api | 32,352 | 21,366 | 4,974 | 4.30 | 6,621 a get's replies and an entity's calls (`registry::admit_to` 2,295, `Dispatch::pin_request` 1,186, `take_get` 871, `settle_leg` 589, `entity_call_ended` 554, `entity_as` 478); 1,975 the connectivity listener's door (zenoh-pico 500); 2,390 a peer's declarations |
| client | 17,140 | 15,724 | 4,561 | 3.45 | 1,416 a peer's declarations |

The family's `registry::` pattern takes in the get's reply admission, which is the query job's
(OL-8e) and no declaration: OL-8a's `deletes` named `registry::admit_to` for that reason. It
leaves this replacement and goes to its job's row (section 6).

Own, by the layer that owns each body's lines (peer / api / client): the session core 11,235 /
13,017 / 11,225; the engine 4,522 / 8,349 / 4,499.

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

Bytes nostd / pdef / api, receipts of main at `e54abad383` (this note's size verdict; the
all-doors DLL was not measured, its build failing on an input defect owned elsewhere).

| step | layer | body | where | bytes |
|---|---|---|---|---:|
| door | doors | `door::declare_entity` / `door::declare` / `declare_by` | `crates/wz-capi-pico/src/door.rs:390-513` | 861 / 1,118 / 1,155 |
| door | doors | `session::declaration_prologue` | session read, key canonized, closed refused (`door.rs:408-411`) | 347 / 557 / 545 |
| order | engine | `Session::declare_entity`, `declare_filtered` | `crates/wz-capi-coop/src/engine.rs:23000-23060` | 1,301 / 1,485 / 1,539 |
| take | engine | `Session::declare_row` | `engine.rs:19691-20004` | 2,357 / 4,367 / 4,350 |
| key | core | `SessionTables::name_key` | `crates/wz-session-core/src/session_tables/own_key.rs:685-737` | 423 / 423 / 423 |
| key | core | `SessionTables::declare_own` | `own_key.rs:645-676` | 730 / 749 / 739 |
| key | core | `SessionTables::declare_keyexpr_on` | `crates/wz-session-core/src/session_tables.rs:5212-5289` | 1,154 / 1,171 / 1,166 |
| row | core | `SessionTables::declare` | `own_key.rs:757-855` | 4,656 / 5,231 / 5,307 |
| row | core | `SessionTables::admit_listener` | `session_tables.rs:5657-5681` | 884 / 1,351 / 1,271 |
| row | core | `admit_key` | `session_tables.rs:4491-4548` | 703 / 912 / 703 |
| row | core | `number_and_hold` | `session_tables.rs:4576-4594` | 306 / 306 / 306 |
| row | core | `SubscriberPlace::write_listener` | `session_tables.rs:4734-4780` | 480 / 451 / 518 |
| tell | core | `SessionTables::tell_keyexpr` | `session_tables.rs:5346` | 119 / 141 / 119 |
| tell | engine | `Declarations::tell_keys` | `engine.rs:13301-13317` | 383 / 221 / 221 |
| undeclare | engine | `Session::undeclare_row_as`, `undeclare_entity_as` | `engine.rs:20042` | 582 / 1,336 / 1,200 |
| undeclare | engine | `Declarations::undo`, `tell_gone`, `tell_key_gone` | `engine.rs:13161-13249` | 657 / 1,324 / 1,341 |
| undeclare | core | `SessionTables::undeclare` (with `end_entity`, `settle` inlined) | `session_tables.rs:6039-6168` | 2,132 / 2,505 / 2,522 |
| key's end | engine, core | `Session::release_keyexpr`, `release_keyexpr`, `let_go_of_keyexpr` | `engine.rs:22949`, `session_tables.rs:4295`, `:5299` | 594 / 719 / 630 |

The engine and core bodies of the declaration sum 13,496 / 16,808 / 16,662 B, those of the
undeclaration 3,965 / 5,884 / 5,693 B. Against the receipts of `694b98496f` (2026-12-17), L3-1's
(b2) to (b5) grew the declaration: `SessionTables::declare` 3,667 to 4,656 on nostd, `name_key`
215 to 423, `declare_filtered` 502 to 863, the prologue 148 to 347; the declaration's bodies
11,910 to 13,496 (+1,586) on nostd. Moving the engine's branches into the tables' body without
deleting their copies is what this replacement does not repeat (section 5).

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


**Measured: the records are not the cost (DT-1, 2026-12-18).** The premise of the structure first
drawn in section 4, that carrying the declaration between the layers as records (D3) costs bytes,
was measured false. A spike moved the telling into one core body over a trait the engine implements
once (`own_key::declare` over `DeclareHost`, called through its generic parameter) and deleted
`KeyTold`'s rows, `Made::told`, `NotDeclared`, `untell`, `key_step`, `TakeSide` and
`Declarations::tell_keys`. Its size verdict against `f9dd43f833`, nostd: flash +480, RAM +0.
By symbol: the new body +5,307 against the old `SessionTables::declare` -4,656 and
`Session::declare_row` -660 (its telling moved, about byte for byte); `tell_keys` -383, but the
telling it shared was inlined at each caller once it was gone (`acquire_keyexpr_on_links` +253);
the row's key form, read in two branches, was laid out apart (+611). The record form was the one
that shared the telling's body. The spike was abandoned on the record
(`refs/bx-wt/abandoned/dt1-host-1218`); pdef and api were not measured, nostd already above 0.

## 4. The structure

Sections 4.1 and 4.2 were drawn before DT-1 and stand as the record of what it tested: their sink,
the telling inside the tables' body and the deletion of the records (D3) are withdrawn by its
measurement (section 3). What stands is the duplication inside the procedure: the key held twice
(D1), the refusal taken back three ways (D2), closed read three times (D4) and the two numberings
(D5), which section 5 reads before any code. The reading by line (section 5) adds two: the key's
cut made again at each use (D6) and the declaration's answer moved by value through three returns
(D7).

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
  of the telling is the declaration writer's (decl-sync, `docs/design/l3-session-owners.md` section 4)
  and does not change.
- **The engine keeps one door each.** Declare: the closing check (once, the take's `None`), the
  lock with its legs, `SessionTables::declare`, and after the lock the callback let go of on a
  refusal and the features' tails that read the row once it stands (matching, a liveliness
  subscriber's history, the router's hosting, an aggregate). Undeclare: the lock, the undeclaration,
  the wait for the row's calls, and the callback let go of.

### 4.2 What goes

Whole, with their bytes (nostd / pdef / api):

| body | step | bytes |
|---|---|---:|
| `SessionTables::name_key` | DT-2 | 423 / 423 / 423 |
| `SessionTables::tell_keyexpr`, `untell`, `untell_keyexpr` as entries | DT-2 | 119 / 141 / 119 |
| `Declarations::tell_keys` | DT-2 | 383 / 221 / 221 |
| `Declarations::tell_gone`, `tell_key_gone` | DT-3 | 382 / 904 / 920 |
| `number_and_hold` | DT-6 | 306 / 306 / 306 |
| `Session::declare_entity`, `declare_filtered` as bodies apart | none: each kind's request (section 5) | 1,301 / 1,485 / 1,539 |

The records `Step`, `KeyTold`, `NotDeclared`, `RowGone` and `Made`'s `own`, `made`, `id` and
`told`, the key form's handed hold (`KeyForm::handed`, `own_at`, `owning`) and `take_holds` go with
their steps. Shrunk, not deleted: `SessionTables::declare` (it takes in the key step, the row's
write and the tells), `Session::declare_row` (the take keeps the lock and the features' tails;
its tell, its refusal under the lock and its after-lock take-back go), `admit_key` (its second
find of the prefix and of the named declaration), `declare_own` and `declare_keyexpr_on` (one key
step), `Declarations::undo` (the join and the features' tails), `undeclare_row_as`.

### 4.3 The bar, per case

The cell's bar is zenoh-pico's own declarations at 1.0: peer 4,561, api 4,974, client 4,561 B in
sessions, driver and transport, against 15,757, 21,366 and 15,724 now. The structure's estimate,
by the bodies of section 3: the declaration's engine and core bodies from 13,496 B on nostd to
about 5,200 (one table body of about 4,000, an engine door of about 1,200), the undeclaration's
from 3,965 to about 2,200; about -10,000 on nostd, and in proportion about -13,000 on pdef and api. Read by
family (an estimate: the family counts three areas of each body, the receipts the whole) that
lands peer and client near 6,000 (1.3) and api near 8,500 (1.7). The rest to 1.0
is the kinds' branches inside the one body (a write filter's, a queryable's, a token's, a
liveliness subscriber's, each a match arm where zenoh-pico links one copy per kind it uses), which
the experiment of section 5 reads by line; a kind's facts as data (`docs/size/win-design/sessions-one-layer.md`
S1) is the next step of this replacement if it does.

## 5. The completion proof: one monomorphic experiment per duplication

The rule stands: each step is first one experiment, measured on nostd and api by the size verdict
of its commit, and it passes when new minus deleted is at or below 0 with RAM not grown; one that
reads above 0 stops the steps after it and this note is read again. DT-1 (the records) failed it
(section 3).

**The next experiment, D1, read before its code.** `admit_key` (`session_tables.rs:4491-4548`)
finds the prefix by handle and checks its text, finds the entity's own declaration by handle or
the named one by id, and `take_holds` takes the holds the caller did not hand. That body is shared
by the two ways a key is named: by the entity's own declaration (`KeyStated::Own`), whose key step
found and held it already, and by the caller's (`KeyStated::Given`), which needs every find. So
D1 is a duplication at run time in one body, not two bodies: deleting the finds for the own key
alone writes a second path, and moving them into the key step for both moves them. By this
reading the experiment deletes at most the own path's lookups, about 100 to 200 B on nostd.

**The declaration's bodies by line (main `40e52bfc6e`, 2026-12-18).** Each byte of the five
bodies is read at the source line the line table gives it, an inlined callee's at its own line.
Bytes nostd / peer / api:

| what the lines do | lines | nostd | peer | api | step |
|---|---|---:|---:|---:|---|
| the five bodies: `SessionTables::declare`, `Session::declare_row`, `declare_keyexpr_on`, `admit_listener`, `admit_key` | | 9,754 | 9,780 | 12,797 | |
| D6, the key's cut made again at each use: `OwnPrefix::split`, `non_wild_len`, `OwnCut::of`, `measured`, `DeclareOrder::{cut, rest, refused}` | `own_key.rs:156-174`, `222-231`, `260-293`, `346-375`; the door's refusals, `engine.rs:19710-19728` | 580 | 586 | 583 | DT-4 |
| D7, the answer moved by value: `Made` built, out of the key step, into the take's answer, out of `declare_row` | `own_key.rs:841-850`; `engine.rs:19809`, `19929`, `19934`, `20003` | 883 | 906 | 1,233 | DT-5 |
| D1 and D5, the key's finds and holds and the row's number | `admit_key` (`session_tables.rs:4491-4548`: finds `4502-4517` 155 B, holds `4531-4533` 95 B), `number` (`4630-4631`), `KeyForm::{owning, handed}`, `own_at` | 733 | 733 | 732 | DT-6 |
| D2, the refusal taken back | `engine.rs:19812-19817`, `19856-19878`, `19900-19907`; `own_key.rs:772`, `852`, `untell` | 407 | 412 | 651 | DT-7 |
| D4, closed read | `engine.rs:19722-19724`, `19936-19937`, `is_closing` | 40 | 41 | 25 | DT-7 |
| the kinds' rows: `put_filter`, `declare_listener_on`, `put_listener`, `put_made`, `kept_name`, the retraction, the Interest's name, the row's keys | `session_tables.rs`; `own_key.rs:379-432`, `551` | 1,734 | 1,734 | 1,782 | the kinds as data (S1), after DT-7 |
| the room: `admit_if`, `admit_listener`, the slot map's vacancy and bounds | `session_tables.rs:4429-4456`, `5657-5681`; `slot_map.rs` | 1,969 | 1,974 | 2,231 | none of this replacement |
| the key's own declaration | `declare_keyexpr_on` (`session_tables.rs:5212-5289`) | 268 | 268 | 268 | stays |
| the rest: code of no line, the door's own lines, the telling's calls, the key's lending | | 3,140 | 3,126 | 5,292 | |

Outside the five bodies the same jobs hold: D6 again in `name_key` (156 of its 423 on every case)
and in `declare_filtered`'s refusal (84 nostd, 85 api), D7 on the doors' calls of `declare_row`
(`engine.rs:23025-23026`, `23077`: 303 nostd, 288 api), D2 in `give_back` (325 / 157 / 157), D5
in `number_and_hold` (306 each). The rest of the doors (`declare_filtered` 863 nostd, its own
lines 502; `Session::declare_entity` 438, its own 311) is each kind's request read into an order and
a row's ask: work of one kind each, which one door keeps as one arm each.

**The steps the lines draw, one experiment each, in this order:**

- **DT-4, the order carries its cut (D6).** Every door's order is made by one body
  (`Session::order_of`, out of line). The cut is made there once, by a constructor of the order in
  the core, and kept in it; `refused`, `rest`, `name_key`, the retraction and the Interest's name
  read it, and the door's refusals (`engine.rs:19710-19728`, `23075`) with them. It deletes the
  cut's copies in `declare_row` (268), `SessionTables::declare` (312), `name_key` (156) and
  `declare_filtered` (84), 820 on nostd, against one copy in `order_of` (at most the largest, 312)
  and the order's more words where it is written: estimate 400 to 550 on nostd, the same on api.
  Measured on nostd against `347a64e75e`: flash -288, RAM +0 (`order_of` +509 for the one cut and
  the order's words; `declare_row` -262, `name_key` -189, `declare_filtered` -177,
  `SessionTables::declare` -173).
- **DT-5, the answer written in place (D7).** As `declare_own` writes what it tells where its
  caller keeps it (`own_key.rs:642-643`), `SessionTables::declare` writes `Made` into a slot its
  caller hands, the key step answers only the refusal, the take's answer carries the key's lending
  and the row's word, and `declare_row` writes into its caller's slot. It deletes the moves of
  `engine.rs:19809`, `19929`, `19934`, `20003` and the doors' calls (1,018 nostd, 1,355 api);
  the record's build stays, as its writes: estimate 400 to 800 on nostd, 600 to 1,100 on api.
  Nothing told or refused changes.
- **DT-6, the key held once and the row numbered once (D1, D5)**, as D1 reads above: its lines are
  `admit_key`'s finds (155) and holds (95), `number` (167) and `number_and_hold` (306):
  estimate 100 to 300.
- **DT-R, a row's room judged once, by the take of its slot.** An entity's admission reads its
  table full before its key (`session_tables.rs:4443`), its kind's room reads it again
  (`entity_room`, `5059-5062`), and the take of the slot (`vacant_in`, `slot_map.rs:2597-2620`)
  judges it a third time, where it refuses as full what has no slot after all. The take is one body
  for every table already (`take_span_slot`); the reads before it are each table type's glue,
  inlined in each body (`is_full`, `room`, `limit`, `has_room`: 141 in `SessionTables::declare`,
  118 in `admit_listener`, 67 in `declare_keyexpr_on` on nostd). The slot is taken first and the
  key admitted after it, a refused key dropping the slot taken (`Vacant`'s drop), so the table's
  refusal still comes first: estimate 200 to 400 on nostd.
- **DT-7, the engine one door each (D2, D4)**, where the replacement is judged. By its lines the
  doors' bytes were not what it was credited with: what of them is the same work twice is DT-4's
  and DT-5's lines (the cut, the call and its answer), and the rest is each kind's request, which
  one door keeps. It deletes `order_of` (76) and its calls (78), the refusal taken back one way of
  three (D2, 407 in the five bodies and part of `give_back`) and closed read once (D4, 40):
  estimate 200 to 500.

Its proof cannot come before DT-4 and DT-5: the bytes of the doors that one door would delete are
theirs.

**What the steps sum to.** By these lines DT-4 to DT-7 and DT-R delete about 1,300 to 2,550 B on
nostd, not the 10,000 of section 4.3, which counted the sink section 3 withdrew. The kinds' rows
(1,734 nostd) are no step of this replacement: the kinds as data (S1) take them after DT-7.

## 6. Steps

Each step deletes its old path whole and keeps every test green; each moved behaviour keeps the test
that holds it, named below.

| step | structure | deletes | held by |
|---|---|---|---|
| DT-1 | withdrawn: the telling in one core body over one host (section 3, measured nostd +480) | nothing | `session_tables::tests` `the_one_declaration_reads_each_kinds_facts_and_hands_a_refused_callback_back`, `a_refused_declaration_spends_no_id_and_keeps_no_key`; `engine::replay` `a_refusal_fails_a_declaration_whole_in_a_clients_session_alone` |
| DT-2 | withdrawn with DT-1: every kind's declaration through the sink | `name_key`, `tell_keys`, `tell_keyexpr`, `untell`, `untell_keyexpr`, `give_back`, `Step`, `KeyTold`, `NotDeclared`, the engine's refusal under the lock | `a_key_step_evicts_a_retired_declaration_only_on_a_full_table`, `a_key_step_refuses_a_set_and_a_spent_id_with_nothing_declared`, `a_refused_entitys_last_hold_is_kept_for_the_table_to_let_go` |
| DT-3 | withdrawn with DT-1: every undeclaration through the sink | `tell_gone`, `tell_key_gone`, `RowGone`'s telling fields, `settle` | the undeclaration tests of `session_tables::tests` and `engine` |
| DT-4 | the order carries its key's cut, made once where the door makes the order | `DeclareOrder::cut`, the cut's copies in `Session::declare_row`, `SessionTables::declare` and `name_key` | `a_refusal_before_the_key_step_is_read_at_the_step_it_would_refuse`, `a_filter_on_its_declarations_own_key_asks_with_no_rest`, `a_filters_interest_names_its_key_as_its_own_declaration_does`; `link_sets` `a_key_past_the_bound_is_refused_at_the_key_before_a_set_a_table_or_a_close` |
| DT-5 | the declaration's answer written in the caller's slot | the moves of `Made` out of the key step, the take and `declare_row` | every declaration test of `session_tables::tests` and of the doors of `wz-capi-pico` |
| DT-6 | the key held once, the row numbered once | `number_and_hold`, `take_holds`, `admit_key`'s second finds, `KeyForm::handed`, `own_at`, `owning`, the key step's `take_entity_id`; `declare_own` and `declare_keyexpr_on` one key step | `spent_entity_ids_refuse_a_declaration_rather_than_wrap`, `an_entity_whose_declaration_has_no_room_for_a_holder_is_refused`, `a_refused_id_retires_a_revived_declaration_again` |
| DT-R | a row's room judged once, by the take of its slot | the admission's `is_full` before the key, the kind's room's second read of it | `an_entity_whose_declaration_has_no_room_for_a_holder_is_refused`, `spent_entity_ids_refuse_a_declaration_rather_than_wrap` and the full tables' tests of `session_tables::tests` |
| DT-7 | the engine one door each; the refusal taken back one way; closed read once | `order_of`, the prologue's closed refusal, the after-lock take-back of `declare_row` | the doors' declaration tests of `wz-capi-pico` |
| DT-U1 | the undeclaration's answer written in place (section 7) | the moves of `RowGone` and `Undone` out of the tables, `undo` and the take | the undeclaration tests of `session_tables::tests` and `engine` |

The rows in `deploy/size-steps/register/`: `DT-1` to `DT-7`, `DT-R` and `DT-U1`. OL-8a and L3-1 are folded into
them; `registry::admit_to`, which OL-8a named, is the get's (OL-8e). The replacement is judged when
DT-7 lands: the declaration's bodies down by the sum of section 5's estimates, no old body beside
its new one, RAM not grown.

## 7. The undeclaration by line

DT-3, the undeclaration through the sink, went with DT-1 (section 3); the undeclaration had no
step left. Read as the declaration was (section 5), on the same line table (main `40e52bfc6e`):
its bodies are `SessionTables::undeclare` (2,132 nostd / 2,522 api), `Session::undeclare_row_as`
(361 / 979, and its closure 263 on api), `Declarations::tell_gone` (334 / 813), `Declarations::undo`
(275 / 421), `entity_call_ended` (api 665), `release_entity` (api 295), `TakenRow::of_listener`
(78 / 251), both `release_keyexpr` (261 and 218 / 261 and 251), `undeclare_entity_as` (221),
`let_go_of_keyexpr` (115 / 118), `tell_key_gone` (48 / 107) and `undeclare_write_filter` (16):
4,059 nostd, 4,037 peer, 7,183 api, against zenoh-pico's undeclarations (`_z_undeclare_*`,
`_z_unregister_*`, `_z_write_filter_session_unregister`, `_z_send_undeclare` and their kin) of
1,718 nostd and 3,667 api: over by 2,341 and 3,516.

| what the lines do | nostd | peer | api |
|---|---:|---:|---:|
| the answer handed on by value: `RowGone` built and `Undone` returned (`session_tables.rs:6069-6070`, `6122`, `6127-6136`), out of `undo` (`engine.rs:13179-13181`, `13203`) and of the take (`20086`, `20105`, `20114-20115`) | 408 | 408 | 991 |
| the slot's work: the lend, the pin, the take out, the discard | 623 | 622 | 879 |
| the tables' own lines: `end_entity`, `undeclare`, `end_filter` | 661 | 661 | 705 |
| the retraction's names, read while the row's holds stand | 313 | 307 | 403 |
| the door and the take: `undeclare_row_as`, the two calls of `undo` (the live session's and the ended one's), the join | 438 | 417 | 1,005 |
| letting the row and its callback go, a call of it running past the lock (P11) | 400 | 390 | 1,413 |
| the telling: `tell_gone`, `retract`, `tell_key_gone` | 214 | 198 | 508 |
| code of no line, and the rest | 1,002 | 1,034 | 1,279 |

**The step the lines draw.** The answer handed on by value is the declaration's D7 again, the
undeclaration's record moved out of the tables, out of `undo` and out of the take:

- **DT-U1, the undeclaration's answer written in place**, as DT-5 writes the declaration's: the
  tables write `RowGone` where `undo` keeps it, and `undo` answers the take what the door lets go
  of. It deletes the moves above (408 nostd, 991 api): estimate 200 to 300 on nostd, 400 to 700 on
  api. It follows DT-5, whose measurement says whether an answer written in place pays.

**What the lines do not draw.** Letting go (1,413 api) is the row kept for a call running on
another thread until that call ends (P11), which zenoh-pico, whose callbacks end under its lock,
does not have: a semantic of the session, no duplication. The slot's work is one small body per
slot operation, inlined in each of the undeclaration's bodies, as the room is in the declaration's
(DT-R). The telling is the declaration writer's.

## 8. The doors' declaration, read by body

The doors' share of the declaration job (`docs/size/readings/doors-by-job.md` section 3.3) is three
layers of the door before the engine: its entry (`door::declare` 642 api, `declare_by` 513), the
kind's own declare (`PlainPublisher::declare` 894, `declare_publisher_into` 536,
`declare_querier_into` 645, `PublisherQos::declared_by` 241) and the write filter's door
(`write_filter::declare_filtered` 632, `door_entity` 117, `matching::declare_on_filter` 212), with
`EntityHandle::declared` (282): 4,741 api, 2,368 nostd and peer, against zenoh-pico's 2,767 and 1,815
(bound -1,974 api, -553 nostd). By the line table, 2,754 B of the api bodies are each body's own
lines; the helpers each two kinds call are inlined twice (`with_sent_key` 112, the encoding's
`is_constant` and `take_moved_encoding` 166, `declared_on` and `held_on` 106, `write_row_loan`
138, `declared_of` 41: about 560, of which one copy each stays). The structure that bound counts
(one engine declare with the kind as data, the door writing the handle, `left-doors-small` D5)
deletes the kinds' own lines, which the next reading takes line by line before its step is drawn.
