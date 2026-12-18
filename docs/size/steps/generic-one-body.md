# One generic, one body: the copies of a generic function read by what they copy

Status: measured, 2026-12-18, lane rx-deliver-1218 (lane RXD), by the coordinating session's
assignment of the generic functions' copies (the gate and the owners of drop glue, the owner turn
and the faces' reader). Read from the explain reports of main `3123ff3d5f` (the three cases, by
symbol and by the report's `generics`, each generic function's bytes, copies and largest copy in each
area). The gate is `scripts/lib/size_register_gate.py` (`[[generic]]`, instance rows, check (f)).

## 1. zenoh-pico: the same job

zenoh-pico has no generic functions; a type's work is written once per type by its collection
macros (`_Z_ELEM_DEFINE`, `_Z_INT_MAP_DEFINE`, `_Z_LIST_DEFINE` ...), whose `static inline` bodies
are compiled into each translation unit that uses them. So it pays both forms a generic function
pays: a body per type, and the same body more than once.

- The same body more than once, as symbols of one name and one size in one area: api 2,391 B past
  the first copy of each (19 functions), client 1,329 (11), peer 1,429 (13). The largest:
  `_z_arc_slice_elem_clear` 121 B eight times in api, seven in client and peer (847 and 726 B);
  `_z_str_intmap_entry_elem_free` 70 B six times (350); `_z_declared_keyexpr_intmap_entry_elem_free`
  118 B three times (236); `_z_int_void_map_eq` 16 B nine times (128).
- A body per type, its clearing: the api report's zenoh-pico bodies named `*_clear`, `*_free`,
  `*_drop`, `*_reset` and `*_destroy` are 364 bodies, 18,354 B (client 221, 9,888 B; peer 230,
  10,023 B), the largest `_ze_undeclare_advanced_publisher_clear` 423, `_z_background_executor_inner_clear`
  371, `_ze_advanced_subscriber_clear` 318, `_ze_sample_miss_listener_drop` 301.

## 2. wz: the bodies and the bytes

The report's `generics` give, for each generic function in each area, its copies' bytes past the
largest copy: api 11,769 B (43 functions), client 3,822 (16), peer 4,095 (17). Twelve api functions
are 100 B or more past their largest copy, five in client and peer; they are the instance rows the
gate reads.

| function | api | client | peer | copies (api) |
|---|---:|---:|---:|---:|
| `network_message::pull::lend_view` | 2,870 | 1,996 | 2,022 | 7 |
| `<SessionState as Telling>::read_row` | 2,741 | - | - | 3 |
| `core::ptr::drop_glue` | 1,334 | 179 | 268 | 16 |
| `sce_forge_runtime::chain::walk_chain_with` | 1,002 | 945 | 1,002 | 2 |
| `<LendTx>::new::call` | 729 | - | - | 5 |
| `keyexpr::canonized_then` | 641 | - | - | 3 |
| `core::ptr::drop_in_place` | 640 | 263 | 296 | 9 |
| `<OwnerTurn>::new::call` | 484 | - | - | 3 |
| `sce_forge_runtime::chain::read_body` | 228 | 152 | 152 | 4 |
| `<Session>::end_answer` | 183 | - | - | 2 |
| `bounded::drop_row` | 174 | - | - | 7 |
| `<SlotMap>::get_in` | 142 | - | - | 4 |

What the copies hold, read by their names (the generic arguments the report takes off):

- The same body more than once (one name, one area, several symbols): `read_row` alone, its three
  copies 1,269, 1,241 and 1,092 B in sessions, 664, 213 and 164 in transport, 31 and 31 in language
  (2,741 B past the largest). No other function of the three images has two symbols of one name in
  one area: client and peer hold 0 B of it, against zenoh-pico's 1,329 and 1,429.
- A copy for each type: `drop_glue`, `drop_in_place` and `drop_row` are the drops of 16, 9 and 7
  types in the api image, each the work of its type's fields. A type's drop is one symbol in each
  image; the report splits its bytes among the areas its lines belong to. The whole drop work of wz,
  the drop glue, `drop_row`, `drop_rows` and every `Drop::drop`, is 99 bodies and 5,287 B in api
  (client 49, 1,874 B; peer 52, 2,454 B), against zenoh-pico's 18,354, 9,888 and 10,023 B above.
- A copy for each call it hands on: `OwnerTurn::new::call` is the thin callback a column's turn is
  handed (`wz-capi-port/src/column.rs` @ `pub struct OwnerTurn: FnMut(at: *mut c_void);`), one for
  each owner's call made through `in_turn` (`wz-ext-pubsub/src/advanced_subscriber/host.rs` @
  `fn in_turn<E: SubscriberHost>`): the retraction of a sample-miss listener 556 B, its declaration
  275 and the third turn 173, each that call's own work inlined in the thin body, which is the
  form `thin_fn_mut!` is for. What the three share is the `Option` taken and the column's place cast.
- A copy for each table: `SlotMap::get_in` is four copies of 47 to 49 B, each the call of the one
  out-of-line `find` with the table's row size (`wz-session-core/src/slot_map.rs` @
  `pub fn get_in(&self, lend: SlotsLend<T, N, P>, handle: Handle<K>) -> Option<&T>`): the generic
  shell over a body of bytes and lengths already.
- A copy for each call that differs in one call: `Session::end_answer` (`wz-capi-coop/src/engine.rs`
  @ `fn end_answer(`, the form without `wz_owes_answers`) is generic over `due`, the one call that
  lets go of the turn's hold. Its two callers, the answer's turn (`Self::answer`) and the Final of a
  dispatch (`Self::send_final`), make two copies, 215 and 175 B in sessions, 8 and 8 in driver,
  with two of each closure it hands the place (`{closure#2}` 80 and 30 B) and of the
  `replay::Answer` the group's send takes (`send_to` and `answer_group` 48 B each, `to_face`, `told`).
- The codec's and the other lanes' (`lend_view` by message kind, `walk_chain_with` and `read_body`
  by chain, `LendTx::new::call` by the group's send, `canonized_then` by caller): read by their lanes
  (section 6).

## 3. The structural cause, as measured

The excess past the largest copy counts every copy of a generic function but one, whether the
copies hold the same work or each its own. Read by what they hold, the api image's 11,769 B are:

- 2,741 B of one body copied (`read_row`): the release build's interprocedural constant
  propagation makes a copy of the out-of-line reader for each constant row its callers ask
  (`docs/size/steps/conn-one-reader.md` section 6.1). zenoh-pico's same cause is its `static inline`
  bodies in each translation unit, 2,391 B.
- Work of each type or each call, which a single body would hold all of too: the drops (2,148 B of
  drop glue, `drop_in_place` and `drop_row` past the largest of each), the owner turns (484), the
  tables' lookups (142). The drop work as a whole is a third of zenoh-pico's.
- A shell around one call that differs (`end_answer`, 183 B past the largest, and the closures and
  `replay::Answer` copies its two forms make): the textbook cause, a generic parameter used for
  one call where a reference to the call would do.
- The other lanes' copies (5,470 B: `lend_view`, `walk_chain_with`, `read_body`, `LendTx`,
  `canonized_then`), which hold some of each.
- 601 B of functions each under 100 B past its largest copy, no instance row.

## 4. Target structure and what it would delete

A generic function is a generic shell over a body that is not: what does not depend on the type is
written once, taking the type's part as a reference to a call (`&dyn Fn`), a thin callback, or bytes
and a length, and the shell is the type's part alone. Measured against that:

- `read_row`: one body for every row asked (RXD-C3, two forms on their branches, the coordinating
  session choosing by measure): deletes the 2,741 B of copies less what the one body grows.
- `end_answer`: `due` a `&dyn Fn` (RXD-G1, section 6.1): one body of `end_answer`, one of each of
  its closures and of the `replay::Answer` the group's send takes. Deletes the second copy (175 B
  and 8 in driver), the second `{closure#2}` (30) and the second `replay::Answer` impls (about 100):
  an estimate of 150 to 400 B in api, less an indirect call and its vtable.
- The drops, `OwnerTurn::new::call` and `get_in`: at the target already, a body of each type's or
  each call's own work, or a shell of one call over a body of bytes and lengths. Their instance rows
  are owned by the reason, not a step.
- The other lanes' rows by their steps (section 6).

## 5. Completion proof

The instance rows of a reading after each step: `read_row` none (its copies one body), `end_answer`
none (below 100 B past its largest, as one copy is none), the api image's total of the generics
excess lower by the step's measure, and no image grown by it (each a diet). The gate refuses an
instance row no generic owns, so a generic function compiled into new copies is read at the first
reading after it, and its owner writes the step or the reason.

## 6. Steps

The owners of the instance rows are the register's `[[generic]]` entries:

- `lend_view`: the codec-tx lane. The shell each copy repeats is AX-6 (codec-rx); the read bodies
  of each kind inlined in a copy are its steps RXH-1 to RXH-4, rows on its branches; the number of
  copies has no step yet.
- `walk_chain_with` and `read_body`: the codec-rx lane, its step codec-rx-C2, an ask of the SCE
  runtime, a row on its branch.
- `LendTx::new::call`: the group-one lane, its step G0-lt, a row it writes.
- `canonized_then`: the door-query lane, QP-1 (the get's and the put's copies, a row on its branch)
  and D1-a (the declarations').
- `read_row`: this lane, RXD-C3.
- `end_answer`: this lane, RXD-G1.
- The drops, `OwnerTurn::new::call` and `get_in`: this lane, by the reading of sections 2 and 3.

### 6.1 RXD-G1: one body for the end of an answer's turn

`Session::end_answer` takes `due` as `&dyn Fn() -> (Option<usize>, Option<QosLevel>)`, its two
callers handing a reference to their closure. Its two calls of `due` stay where they are;
nothing else changes. The images that build it are those with
`queryable` and without `wz_owes_answers` (every send in place): api among the verdict's.
