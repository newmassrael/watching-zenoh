# One filtered declaration: the engine keeps what the entity's row holds

The publisher's and the querier's declaration, read against zenoh-pico's `z_declare_publisher`,
`_z_declare_publisher` and `_z_write_filter_create`: what the door does after the engine has
declared the entity, and where it goes. This is the engine's half of D5 in
`docs/c-abi-migration/doors-l4.md` section 12.3 ("one declaration"); the door's half is the doors
lane's step of `left-doors-small`. Owner: decl-table-1218.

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

| step | what | deletes | estimate (client) |
|---|---|---|---:|
| FD-1 | the engine keeps the id and the plain way, answers the loan (this note, section 4) | nothing yet: the door still writes them | -300 to 0 |
| D5 door (`left-doors-small`) | the door asks once and writes the loan and the handle | `write_filter::declare_filtered`'s loan, facts and refusal; `PlainPublisher::declare`'s `keep_plain`; the door's calls of `filter_key_loan`, `filter_facts`, `keep_write_filter_plain` | 1,400 to 2,200 with FD-1 |
| FD-2 | the id and the plain way written as the row is made, under `declare_row`'s take | FD-1's second take; `SessionApi::filter_facts` and `keep_write_filter_plain` where no caller is left | 100 to 400 |

FD-1 grows the images alone; it is a step of a structural replacement and is judged with the
door's step on top (owner 2026-12-17).

## 6. The completion proof

The finished replacement is read on the same three cases and the api image:

- the publisher's declaration bodies (section 1's rows, `declare_row` apart) at or under
  2,000 B client and peer and 2,300 B api, against zenoh-pico's 1,442 and 1,586;
- no door calls `filter_key_loan`, `filter_facts` or `keep_write_filter_plain` at a
  declaration; one declaration takes the session at most twice (FD-1) and once after FD-2;
- the tests held by name: `a_filtered_declaration_keeps_its_id_and_its_plain_way_in_its_row`
  (coop), `a_filtered_entity_whose_record_keeps_no_key_is_refused` (the port's body,
  `wz-ext-pubsub` with `advanced-subscriber,engine-host`), and the door's refusal test the
  doors lane writes;
- no RAM grows: the request gains one `Option<PlainPutParams>` on the stack, the answer one word.

Measured: FD-1 on `dd17322b33` is read by the coordinator; the deltas go into `FD-1`'s row.
