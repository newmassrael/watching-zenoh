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
| A1c | the listener's row written by one body out of line (`write_listener`), handed the admitted place whole and the id `EntityPlace::number` gave it, so no caller builds the row's fields again | the second copy | read with A1c' (section 4.1) |
| A1d | the port's declaration (`SessionApi::declare_entity`) one call of `declare_row`: the order made once, its kinds data | two of the three inlined calls and their order's drops | withdrawn: read +733 B api and +648 B pdef over A1c (`declare_row` +1,484 against `declare_entity` -495) |
| A1e | `CoopEngine::undeclare_row`'s two paths one: the tables' undeclaration and the owned filter's release one body under either hold | the step-ended path's own copy | -200 to -500; replaced by A1e' (section 5.5) |
| A1f | the kind's room and the queryables' share read off one walk of the table (`held_of_kind`) | the second walk (`queryables_held`'s own) | withdrawn: `admit_listener` read +148 B on the client, -292 and -297 on pdef and the twin |
| A1g | the write filter a kind of the one relation | `put_filter` and the second table's insert and undeclaration | not built (section 5): its ceiling, 1.0 to 1.5 KB, is below what D9.2 added for the same move |
| E2 | the groups' asks and retractions through the one tell over face rows (`l3-parity.md` E2) | `ask_filter`, `retract_from_group`, `end_liveliness_ask` | -1,546 to -1,846 (`l3-parity.md`) |

Sum: read per step in section 4.1; A1d and A1f withdrawn, A1g not built (section 5). Section 2.1
puts A1c' first, then A1c and A1e'; each step's range is read again by line before it is written.

### 4.1 What the steps read

Against `44fa25e8d2`, by `nm -S` of the three images (client, pdef, twin):

| tip | client | pdef | twin |
|---|---:|---:|---:|
| A1c' `51a190f815` | +549 | -826 | -689 |
| A1c `00233b382f` | +443 | -1,000 | -862 |
| A1d `a35e72bb98` | +429 | -352 | -129 |
| A1f `7254478621` | +577 | -644 | -426 |
| A1c landed, `42926bfb70` | -60 | -1,728 | -1,537 |

On the client, whose one table holds one kind with a callback, A1c' merges nothing and only moves
the ask. Its line table (`00233b382f`) put 425 B on the two calls of `write_listener`, which
built the numbered row's fields again as a value of their own; the place is now handed whole.

## 5. A1g read against D9.2, and what A1 takes instead

### 5.1 The step as section 4 names it

The write filter's row made a kind of the one table: a `Listener` variant whose call type is
uninhabited, a `KindFacts` row (`DeclaredTable::Interests`, `KindRecord::Nothing`), its
declaration through `declare_entity_on`'s one admission and `write_listener`, its undeclaration
through `undeclare_row`.

### 5.2 What it could delete, read

On the twin's debug image of section 2.1, each instruction counted to its innermost workspace frame:

| what | B |
|---|---:|
| the filters' typed slot code under their callers (`unwatch` x2, `unwatch_filter`, `declare_filtered`, `keep_write_filter_plain`, `write_filter_active`, `filter_key_loan`, `filter_facts`, `filter_schema`, `undeclare_write_filter`, `publish_filtered`): `place` 200, `find` 88, `get` 51, `lend` 41, `into_raw` 39, `discard` 21 | 440 |
| `put_filter` 572, `kept_name` 277, `plane_has_room` 206 in `declare_row` (section 2.1), of which a kind of the one table keeps the name, the Interest and a room check | at most 1,055 |
| the filter's share of the slot code in `declare_row` (580 for both tables, not split by table) | under 580 |

Its ceiling is about 1.0 to 1.5 KB on the twin, as if what replaces it cost nothing. The ceiling
`d9-entity-relation.md` section 9.2 read for the filters and the listeners together was 948 B client
and 1,091 B api.

### 5.3 What it adds

- **D9.2 built this move** into its relation (`0deef08c7f`) and read client +60 and api +1,111.
  It added 1,008 and 2,202 B for the walk of a kind, the room check of a kind and the views. That
  build was refused and reverted (`d9-entity-relation.md` sections 9.2 and 10.2).
- **The tables still share their untyped core** (`slot_map::Core`, `RawSlots`). A step can
  therefore remove only the typed shell, so the reason D9.2 did not pay still holds on main.
- **A filter's room is three bounds, not one.** They are a publisher's, a querier's and a key
  listener's, each by plane and owner (`plane_has_room`). The kind's count of section 4's A1f does
  not give them.
- **Every row of the one table would be sized by its largest variant.** A filter's row is 168 B,
  against 208 B (api) and 176 B (client) for a row of the one table with an 88 or 56 B
  `Listener` (`d9-entity-relation.md` section 2.2). The filter's own fields (plane, name, owner,
  listener count, facts, schema, verdict, plain way) would go into the `Listener` and grow it, and
  with it every row the region lays out.
- **Every walk of the one table would read the filters' rows too.** That means a sample's pin, the
  fan, the kind's count and the replay. It is the receive cost D9's guard M2 holds.

### 5.4 Verdict

Not built. Its ceiling is below what its twin added, on both images. `Listener`, `ListenerKind`
and `KindFacts` are not changed by A1, so the boundary of section 3 with A2 stands as written.

### 5.5 What A1 takes instead: an ended session's undeclaration through the live body

Two bodies keep a second, tables-only copy of their work for a session a step ended
(`Self::unreleased`):

- `CoopEngine::undeclare_row`: `join_entity`, `owned_filter`, `SessionTables::undeclare_row`,
  the owned filter's `unwatch` and `undeclare_keyexpr`.
- `CoopEngine::unwatch`: `listener_on`, `SessionTables::unwatch`, `undeclare_keyexpr`.

On the image of section 2.1, `CoopEngine::unwatch` reads 527 B. About 200 B of that is its ended
path with `unreleased`'s lock, inlined.

**A1e'.** One body under either hold: `Core::take_entity` (the join, the owned filter,
`Core::remove_row`, `Core::unwatch_filter`) and `Core::unwatch_filter`. On a live session they
run under the operation's hold as now. On an ended session they run on the core `unreleased`
holds, through `Legs::untold`: no plan slot is taken and nothing is told. Each tables-only copy
goes.

- **What a tell does on an ended session.** Nothing. A step that ends the session does not end
  its links (the close does, `Core::end_links`), so a face's link may still stand. The legs say
  that no send reaches a link (`Legs::lends_no_link`) and tell no group. The replays' order is
  still moved past the row.
- **What the copies did that the live body does not.** They called
  `SessionTables::undeclare_row`, where the live body's `remove_row` calls `undeclare_entity`
  (the kind check H6a added). An ended session now refuses a row of another kind than its table
  says, as a live one does. The key's hold is given back by `let_go_of_keyexpr` in both, and
  `undeclare_keyexpr` is that call.
- **Estimate:** -200 to -450 on the twin. The client keeps both paths, so it should fall too.
- **Tests:** the tests of `tests/ended_session.rs` and `tests/closure_drops.rs`, unchanged.
- **New tests:** `an_ended_sessions_filter_goes_with_its_key_given_back` (a filter undeclared after a
  step ended the session, its key's declaration let go of) and
  `an_undeclaration_after_a_step_ended_the_session_tells_no_link`.

Section 4's A1e and A1g rows are replaced by this step.
