# One filtered declaration: the engine keeps what the entity's row holds

The publisher's and the querier's declaration, read against zenoh-pico's `z_declare_publisher`,
`_z_declare_publisher` and `_z_write_filter_create`: what the door does after the engine has
declared the entity, and where it goes. This is the engine's half of D5 in
`docs/c-abi-migration/doors-l4.md` section 12.3 ("one declaration"); the door's half is the doors
lane's step of `left-doors-small`. Owner: doors-struct-1218, both halves (the engine's lane, decl-table-1218,
is no longer live).

## 1. The cell

The declare family of the three smaller images and of the api image. Bytes of the bodies one
publisher's declaration runs, read by line at main `40e52bfc6e` (client is
`pico-client-coop-nostd`, peer `pico-peer-coop`, api `pico-api-coop-nostd`). The engine's
`declare_row` (2,357 B client), which every declaration shares, is left out of both sides, as
zenoh-pico's `_z_declare_resource` (273) and `_z_add_interest` (656) are.

| side | client | peer | api |
|---|---:|---:|---:|
| zenoh-pico: `z_declare_publisher` + `_z_declare_publisher` + `_z_write_filter_create` | 1,442 | 1,442 | 1,586 |
| wz: door (`z_declare_publisher`, `canonized_then`, `PlainPublisher::declare`) | 2,269 | 2,269 | 1,148 |
| wz: door bodies apart in the api image (`declare_publisher_into`, `write_filter::declare_filtered`) | - | - | 1,168 |
| wz: engine (`Session::declare_filtered`, `keep_write_filter_plain`, `filter_facts`, `filter_key_loan`) | 1,601 | 1,601 | 1,720 |
| **wz total** | **3,870** | **3,870** | **4,036** |

## 2. zenoh-pico, line by line

`z_declare_publisher` (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_declare_publisher(`,
175 B client): the options' defaults copied (66 B), then two calls, the publisher's
(`_z_declare_publisher(&pub->_val, zs, keyexpr,`, 45 B) and its filter's
(`_Z_SET_IF_OK(res, _z_write_filter_create(zs, &pub->_val._filter,`, 39 B), and the drop of a
refused publisher (25 B).

`_z_declare_publisher` (`vendor/zenoh-pico/src/net/primitives.c` @
`z_result_t _z_declare_publisher(_z_publisher_t *publisher,`, 266 B): the entity's id
(`publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`), the options written into the
publisher's own fields, the weak session, and the key declared
(`_z_declared_keyexpr_declare(zn, &publisher->_key, keyexpr)`).

`_z_write_filter_create` (`vendor/zenoh-pico/src/net/filtering.c` @
`z_result_t _z_write_filter_create(const _z_session_rc_t *zn,`, 1,001 B client): the filter's
context allocated and filled (223 B), the Interest asked (`_z_add_interest`, out of line), and
the session's register of the filter inlined
(`static z_result_t _z_write_filter_session_register(`, 297 B).

What zenoh-pico does once: every fact of the entity (its id, its options) is written into the
publisher's own struct by the one body that declares it, and nothing the door reads back is asked
of the session after the declaration.

## 3. wz, body by body

- The door's `write_filter::declare_filtered` (inlined into `PlainPublisher::declare` in the
  smaller images, 193 B there; 632 B apart in api) asks the engine's `declare_filtered`, then calls
  the engine three times more: `filter_key_loan` (101 B, a take of the session), the loan's write
  (`write_row_loan`, 55 B), `filter_facts` (101 B, a take) and the id written there; on no loan it
  undeclares the filter and refuses.
- `PlainPublisher::declare` (1,289 B client) then computes the plain way (`to_bits` 86,
  `plain_put_params` 73, `is_plain_apart_from_qos` 59) and calls `keep_write_filter_plain`
  (536 B, a take of the session and `republish`).
- The engine's `Session::declare_filtered` (863 B client) makes the key step, the entity's id and
  the filter's row under one take (`declare_row`), and answers the filter, the id and the key.

So one declaration takes the session four times, and what the row keeps of the entity is written
by the door through three engine calls a declaration alone makes.

## 4. The structure

One engine declare that returns with the row complete, as zenoh-pico's publisher is complete when
`_z_declare_publisher` returns:

- the request (`FilteredRequest`) carries the plain way the door read from its options
  (`plain: Option<PlainPutParams>`), which the engine keeps where a declaration names the key;
- the engine writes the entity's id in the row's facts;
- the answer (`DeclaredFiltered`) names the words the door lends the key in (`loan`); a filter
  whose record keeps no key or lends no words is refused as a closed session's
  (`DeclareRefusal::Entity(Refusal::Closed)`, which the door answers with `Z_ERR_GENERIC` as
  before), its filter undeclared;
- the door keeps the options it reads, the one request, the loan's write (D1's) and the handle.

The coop engine does this under one take after `declare_row`; the port's own body, which the
other engines run, through the trait's calls.

## 5. Steps

| step | what | deletes | estimate (nostd) |
|---|---|---|---:|
| FD-1 | the engine keeps the id and the plain way, answers the loan (this note, section 4) | nothing yet: the door still writes them | -300 to 0 |
| DS-5 | the door asks once and writes the loan and the handle | `write_filter::declare_filtered`'s loan, facts and refusal; `PlainPublisher::declare`'s `keep_plain`; the door's calls of `filter_key_loan`, `filter_facts`, `keep_write_filter_plain` | measured, section 7 |
| FD-2 | the id, the plain way and the loan written as the row is made, under `declare_row`'s take (section 7.3) | FD-1's second take of the session in `Session::declare_filtered`, its undeclaration on refusal | 400 to 600 |
| D1-a | the declarations' keys canonized where the tables keep them (`docs/c-abi-migration/doors-l4.md` 12.7) | `canonized_then` of `declare_publisher_into` and `declare_querier_into`; the advanced publisher's stays (12.7's last paragraph) | 100 to 200 (api 400 to 750) |
| DS-6 | the plain way read off the declared levels, not a put's options laid over a bare put | `PublisherQos::plain_way`'s `put_options`, `apply` and `plain_put_params` round | 100 to 200 |

FD-1 grows the images alone; it is a step of a structural replacement and is judged with the
door's step on top (owner 2026-12-17).

## 6. The completion proof

The finished replacement is read on the same three cases and the api image:

- every image at or under its merge-base once DS-6 is on (section 7.3), the declare family
  smaller in each case;
- the publisher's declaration bodies (section 1's rows, `declare_row` apart) at or under
  3,150 B nostd, against zenoh-pico's 1,442; the 2,000 B the rest asks for lies in the door's own
  declaration body, D5's next reading (section 7.3);
- no door calls `filter_key_loan`, `filter_facts` or `keep_write_filter_plain` at a
  declaration; one declaration takes the session at most twice (FD-1) and once after FD-2;
- the tests held by name: `a_filtered_declaration_keeps_its_id_and_its_plain_way_in_its_row`
  (coop), `a_filtered_entity_whose_record_keeps_no_key_is_refused` (the port's body,
  `wz-ext-pubsub` with `advanced-subscriber,engine-host`), and the door's
  `a_publisher_states_its_plain_way_unless_addressed_to_a_node` (DS-5);
- no RAM grows: the request gains one `Option<PlainPutParams>` on the stack, the answer one word.

Measured: section 7; the deltas are in the rows of `FD-1` and `DS-5`.

## 7. Measured, and the path to the finished replacement

### 7.1 The two steps against their merge-base

Measured by the coordinator against `7f65f0d6148f`, the merge-base of both (bytes of the image,
RAM 0 in each):

| step | nostd | pdef | api |
|---|---:|---:|---:|
| FD-1 `dd17322b33` | +832 | +928 | +976 |
| FD-1 and DS-5 `067faf3d1b` | -64 | +320 | +464 |
| DS-5's share | -896 | -608 | -512 |

The bodies that moved, read off the receipts' symbol tables (base, FD-1, FD-1 and DS-5):

| body | nostd | pdef | api |
|---|---|---|---|
| `Session::declare_filtered` | 686, 1,250, 1,250 | 669, 1,323, 1,323 | 706, 1,417, 1,417 |
| `PutHead::new` (apart) | -, 243, 243 | -, 243, 243 | -, 243, 243 |
| `Session::keep_write_filter_plain` | 536, 536, - | 553, 553, - | 572, 572, - |
| `Session::filter_key_loan` | 101, 101, - | 116, 116, - | 129, 129, - |
| `Session::filter_facts` | 101, 101, - | 116, 116, - | 129, 129, 129 |
| `write_filter::declare_filtered` (door) | inlined | 632, 642, 507 | 632, 642, 507 |
| `PlainPublisher::declare` | 1,289, 1,293, 1,167 | 894, 894, 944 | 894, 894, 944 |
| `canonized_then` of `declare_querier_into` | - | 251, 251, 529 | 251, 251, 529 |

### 7.2 What the growth is

- `Session::declare_filtered` is not a new body: the base has it (686 nostd, 706 api), and FD-1
  grows that one body by 564, 654 and 711. The growth is the second take FD-1 added after
  `declare_row`'s: the session taken again (`live`), the row found again by its handle
  (`row_of`, `write_filter`), the facts written, `SessionTables::keep_write_filter_plain` inlined
  with its own lookup of the row (`kept_write_filters`), `republish`, and on no row or no key the
  filter undeclared and the entity refused. No old path is left beside it once DS-5 is on: the
  door's three calls and their bodies (`keep_write_filter_plain`, `filter_key_loan`, and
  `filter_facts` in the smaller images) are gone; `filter_facts` stays in api for the doors that
  read an entity's id, which are readers, not declarations.
- `PutHead::new` was inlined into `Session::keep_write_filter_plain`, its one caller (the 536 B
  carried it). FD-1 inlines `SessionTables::keep_write_filter_plain` into a second body, so the
  head's maker had two callers and was set apart; with DS-5 it has one again and stays apart, the
  inliner's choice in a caller of 1,250 B, which the receipts do not explain (they hold sizes, not
  code). It is one body in the finished structure either way: the plain way's head is made once per
  declaration.
- So the move saved only the door's calls: what the three engine bodies did is done again in
  `declare_filtered`, under a take of its own. nostd: +564 +243 against -536 -101 -101 -122.
- api and pdef grow besides by `canonized_then` of the querier's declaration (+278): the closure is
  compiled twice in that generic, once on the caller's text and once on its canon form, so a byte
  its inlined callees gain is counted twice. Which callee gained it is not read (no code in the
  receipts). D1-a deletes that generic from every declaration.

### 7.3 Where the finished replacement wins

FD-2 writes what FD-1 writes, under the take that makes the row: `RowAsk::WriteFilter` carries the
plain way, the tables write the facts word and the plain way where they put the filter's row, and
`Made` names the loan's words. What it deletes is the whole of section 7.2's growth but the writes
themselves: the second take, the two lookups of the row, the undeclaration on refusal (a row the
tables made under the take stands, and its key is the key the tables wrote; the port's own body,
which other engines run, keeps its refusal).

| after | nostd | api | how it is read |
|---|---:|---:|---|
| FD-1 and DS-5 (measured) | -64 | +464 | section 7.1 |
| FD-2 | -460 to -660 | -140 to +60 | `declare_filtered` back to its base and the writes in `SessionTables::declare`, 50 to 150 |
| D1-a | -560 to -860 | -395 to -545 | `canonized_then` of the publisher's and the querier's declarations deleted (nostd 227, api 756 with DS-5), their closures once in the caller; the advanced publisher's 345 stays (`docs/c-abi-migration/doors-l4.md` 12.7) |
| DS-6 | -660 to -1,060 | -495 to -745 | the plain way off the levels, no `PublishOptions` made at a declaration |

RAM: the request and `RowAsk::WriteFilter` carry one `Option<PlainPutParams>` on the stack, the
answer one word; no row, table or arena grows. The finished replacement is judged at DS-6; the
publisher's declaration bodies (section 1's rows) are then 2,750 to 3,150 B nostd against
zenoh-pico's 1,442, the rest being the door's own declaration body (`z_declare_publisher` 753 B,
`door::declare_entity` 861 B), which is D5's next reading, not this replacement's.

### 7.4 FD-2 measured, and what is left to delete (2026-12-18)

The coordinator's reading of `3580ffe4d6` against `7f65f0d6148f`: nostd +88, pdef +648, api
+552, RAM 0. The bodies that moved, read off the receipts' per-symbol difference
(`size-receipts/diff/7f65f0d6148f-5ff45eacb40e-*`):

| body | nostd | pdef | api |
|---|---:|---:|---:|
| `SessionTables::declare` (4,483 to 5,393 nostd, 5,165 to 6,063 api) | +910 | +1,086 | +898 |
| `canonized_then` of `declare_querier_into` (251 to 529) | - | +278 | +278 |
| `Session::declare_filtered`, `declare_row`, `write_listener`, `declare_querier_into`, `PlainPublisher::declare` | +128 | +174 | +191 |
| `Session::keep_write_filter_plain` | -536 | -553 | -572 |
| `Session::filter_key_loan`, `filter_facts` | -202 | -232 | -129 |
| `PlainPublisher::declare` (nostd), door `write_filter::declare_filtered` (pdef, api) | -122 | -125 | -125 |
| `undeclare`, `admit_key`, `release_keyexpr`, `wire_form`, `find_row` | -93 | - | - |

FD-2 deleted what section 7.3 said it would (the second take, the row's lookups, the engine's
`keep_write_filter_plain`). But the tables' declaration grew by 910 to 1,086 against the 50 to 150
drawn there. The way's making (`PlainWay::of` with `PutHead::new`, the static key table's
lookup) is inlined into the one monomorph of `SessionTables::declare`. The way also rides in
`FilterAsk` by value through `put_entity_filter` and `put_filter`, which inline there too. So
the body that left the engine (536 to 572) came back about 1.7 times as large. That excess (374
nostd, 533 pdef, 326 api) is what keeps nostd above its base.

What is left, the largest first. Each estimate is a range until the coordinator's reading; the
column "after" adds it to FD-2's measured cumulative.

| step | deletes | estimate nostd / pdef / api | after nostd / pdef / api |
|---|---|---|---|
| DS-6 (`c8fcc2f912`, measured in line) | `PublisherQos::plain_way`'s put-options round, `PublisherQos::apply` | -100 to -200 each | -12 to -112 / +448 to +548 / +352 to +452 |
| D1-a (`dc0165561f`, measured in line) | `canonized_then` of the publisher's (227) and the querier's (529) declarations; adds `KeySpace`/`BudgetKeys::canon_key`, `canon_len`, `is_form_of`, the door's `declared_form` (250 to 450) | +23 to +223 / -306 to -506 / -306 to -506 | -89 to +211 / -58 to +242 / -154 to +146 |
| FD-3 | the way's making inlined into the declaration and carried through the put as a made way: the put carries the facts and the declaration (12 bytes, not the way's 24), and `PlainWay::of` is one body out of line, which `keep_write_filter_plain` calls too | -50 to -250 each | -339 to +161 / -308 to +192 / -404 to +96 |
| D5-door (after FD-3) | the publisher's three door bodies made one: `PlainPublisher::declare` (1,167 nostd, 944 api), `write_filter::declare_filtered` (507 api), the filtered half of `door::declare_entity` (861) | -600 to -1,000 | all images under their base |

So D1-a alone does not take nostd below its base: that image keeps the publisher's
`canonized_then` only (227), and the canon path D1-a adds is about as large. FD-3 takes the way's
making out of the declaration's body. How much of the +910 that is, the receipts cannot say: they
hold sizes, not code (`lay_push` is apart in both, so `PutHead::new` inlined is its small part).
So FD-3 is drawn at -50 to -250, and it need not take every image under its base. The door's merge
(D5-door) is the step that does in every case: section 7.3's last paragraph, and what brings the
publisher's declaration toward zenoh-pico's 1,442. RAM stays 0 in every
step: the way is written in the row the put makes, which keeps it today.
