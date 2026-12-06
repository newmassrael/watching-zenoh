# A1: the entity's one declare and one undeclare, what is left

Status: design, 2026-12-06, on `origin/main` `364679925`. Size lane, step A1 of
`api-one-body-per-job.md` section 3.1 (`l3-parity.md` E1 and E2). Nothing here was built by
this note. Byte figures are `nm -S` of main's images (the main session's reading of
`364679925`, 2026-12-06; "reading P"; twin = `pico-api-coop-nostd`, client =
`pico-client-coop-nostd`) and the call lists of `peerit-1206`'s shipped twin read with
`objdump -d`. A range no reading holds is named an estimate.

## 1. What landed of A1

E1a (one declaration of every kind of the one table, `declare_entity_on`, `admit_listener`,
`put_entity`), H5 (the matching listener a row of the one table) and H6a (an entity's
undeclaration read once). `l3-parity.md` section 4's cluster stood at 18,664 B before them.

## 2. Reading P

| body | twin B | client B | what it holds (call list) |
|---|---:|---:|---|
| `CoopEngine::declare_row` | 8,401 | 4,955 | the planned closure; `declare_entity_on`'s kinds; the write filter's `put_filter` whole (`admit_key`, `number_and_hold`, the plane's room walk `next_row` x2); the listener's `put_listener` (`number_and_hold`); `lent_key`; `announce_whole`; `remove_row`; the liveliness ask; the matching read |
| `SessionApi::declare_entity` | 2,744 | 879 | the port's order made per kind, `declare_row` called 3 times, a history's hand-out (`hand_history` x3) and its plan |
| `SessionTables::undeclare_row` | 2,169 | 1,901 | `undeclare_listener` and `undeclare_retracted` inlined: `read_row`, `wire_form`, `undeclare_slot`, the row's parts, the filter's count |
| `admit_listener` | 1,559 | 1,144 | the kind's room (`subscriber_kind_has_room`, a walk of the table per kind), `admit_key` |
| `CoopEngine::undeclare_row` | 1,367 | 414 | the live path and the path of a session a step ended, each with `join_entity` and the tables' undeclaration |
| `wz_capi_pico::door::declare_entity` | (inlined) | 771 | the door's entry |
| `Core::remove_row` | 747 | 479 | |
| `local_declares` | 594 | 300 | one walk per plane |
| `CoopEngine::unwatch`, tables' `unwatch`, `Core::unwatch_filter` | 1,303 | 1,110 | |
| the rest (`release_keyexpr` x2, `undeclare_slot`, `let_go_of_keyexpr`, `undeclare_write_filter`, `undeclare_entity`, `remove_row_at`, closure) | 1,495 | 1,049 | |
| **sum** | **20,379** | **13,002** | |

Beside them, read on `peerit-1206`'s shipped images (not reading P):
`declare_filter_matching_listener` 1,808 B on the twin and 732 on the client, which inlines
`declare_matching_listener` with the listener's put again (`number_and_hold`).

zenoh-pico's for the same job: 9,483 B (`l3-parity.md` section 4.1), four copies of one flow.

### 2.1 `declare_row` by line (A1b)

The twin's debug image built by the capability-cost lane on `peerit2-1206`, whose four A1 bodies
read the same bytes as reading P (`declare_row` 8,401, `declare_entity` 2,744, `undeclare_row`
2,169, `admit_listener` 1,559), read with `objdump -d -l --inlines`. Each instruction is
counted to the innermost workspace function of its inline chain:

| innermost function | B |
|---|---:|
| `declare_row` itself: each kind's callback moved field by field from its order into its ask | 2,057 |
| `declare_entity_on` itself: each kind's ask taken apart and made again into the row's facts and callback | 1,640 |
| the write filter's put (`put_filter` 572, `kept_name` 277, `plane_has_room` 206) | 1,055 |
| the row's write (`put` 347, `put_listener` 278, the slot map's insert 269, `admit_if` 246) | 1,140 |
| `into_anchor`, inlined once per kind | 476 |
| the slot map's walks, `owning`, `planned_whole`, `lent_key`, `announce_whole`, the rest | 2,033 |

The two largest are one cost: the callback moved per kind twice before the one write. `put` and
`put_listener` are inlined again in `declare_filter_matching_listener`.

## 3. The shape A1 and A2 share

`KindFacts` is one table, read by every body that takes a row of any kind:
`ListenerKind::facts() -> KindFacts { table, record }`, `record` the `KindRecord` a call of the
kind is handed (sample, token, query, verdict, nothing), which A2's one pin reads. A1 defines it
and adds fields; A2 reads it. The kind enums (`Listener`, `ListenerCall`, `ListenerKind`) are
not changed by A1's steps; the write filter made a kind (A1g) would add arms whose call type is
uninhabited, as the token's is, and is announced to A2 before it is written.
`begin_entity`, `entity_call_ended` and `release_entity_over` keep their contract.

## 4. Steps

Each lands alone when the twin, the client and `pico-default` read <= 0 against its merge base;
a step that reads more is folded into the next.

| step | change | deletes | est. B (twin) |
|---|---|---|---:|
| A1a | `KindFacts` and `KindRecord`; `DeclaredTable::of_listener` reads the facts | the kind-to-table match as its own arms | about 0 |
| A1b | read `declare_row` by line (section 2.1) | none: the reading the next steps are cut by | 0 |
| A1c' | the ask of every kind with a callback one variant, `EntityAsk::Listener`, made as the row keeps it by `EntityAsk::subscriber` and its kin: `declare_entity_on` moves it to the write as it came | the ask taken apart and made again per kind | -800 to -1,400 |
| A1c | the listener's put one body (`put_listener` out of line), the one write of a row of the one table, which `declare_row` and `declare_matching_listener` each inline | the second copy | -300 to -700 |
| A1d | the port's declaration (`SessionApi::declare_entity`) one call of `declare_row`: the order made once, its kinds data | two of the three inlined calls and their order's drops | -500 to -1,200 |
| A1e | `CoopEngine::undeclare_row`'s two paths one: the tables' undeclaration and the owned filter's release one body under either hold | the step-ended path's own copy | -200 to -500 |
| A1f | the kind's room one count: the rows of each kind counted as rows are put and go, not walked | `subscriber_kind_has_room`'s walk per kind | -150 to -400 |
| A1g | the write filter a kind of the one relation (its own design note) | `put_filter` and the second table's insert and undeclaration | -1,500 to -3,000 |
| E2 | the groups' asks and retractions through the one tell over face rows (`l3-parity.md` E2) | `ask_filter`, `retract_from_group`, `end_liveliness_ask` | -1,546 to -1,846 (`l3-parity.md`) |

Sum: -5,000 to -9,000 on the twin (estimate). Section 2.1 puts A1c' first, then A1c to A1f; each
step's range is read again by line before it is written.
