# One entry of every declaration (ONE-decl, the old door layer)

Status: design, 2026-12-19, lane `decl-ult-1218`. Kind: **structural replacement ONE-decl**
(`deploy/size-steps/register/ONE-decl.toml`, design `docs/size/steps/one-owner.md` section 6),
the steps that follow the one judgment and the one write already on `one-decl-fold-1218`.
Nothing here was built or measured by this lane past the receipts named in section 1 and the
probe of section 2; every "after" byte is an estimate and is marked as one.

## 1. The reading

The size receipts of the pinned toolchain, tip `2d66e92e66` against its merge-base `1614b4bb20`
(nostd / pdef / api / ship): +6,688 / +6,368 / +7,176 / +5,952 B, RAM 0. Of nostd's text
+6,734, the put lane's share is 1,741 and the declaration's +4,993. The declaration's moves
(nostd, B, before -> after):

| body | before | after | delta |
|---|---:|---:|---:|
| `SessionTables::declare` | 4,831 | 9,110 | +4,279 |
| `SessionTables::judge_own` | 0 | 1,233 | +1,233 |
| `Session::declare_row` | 3,492 | 4,512 | +1,020 |
| `place_keyexpr` | 0 | 423 | +423 |
| `SessionTables::find_declarations` | 0 | 402 | +402 |
| `EntityParts::admit_listener` | 0 | 679 | +679 |
| `SessionTables::admit_listener` | 884 | 400 | -484 |
| `SessionTables::declare_keyexpr_on` | 1,154 | 0 | -1,154 |
| `Session::order_of` | 585 | 0 | -585 |
| `door::declare_entity`, `PlainPublisher::declare`, `Session::declare_entity`, `declare_filtered`, `declare_matching` | 3,952 | 3,128 | -824 |

The bodies that `SessionTables::declare` calls are inlined into it (`judge_key`, `key_form_at`,
`own_at`, `row_keys`, `filter_room`, `admit_filter`, `name_made`, `put_entity`,
`KeyexprPlace::put`, `FilterPlace::put`, `hold_again`, `tell_own`, `owe_evicted`,
`interest_name`): the receipts carry no inlining, so section 2 reads them by a probe.

zenoh-pico declares a subscriber in one body
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_register_subscriber(`): its entity
id, its key's declaration, its record put in the session's list
(`_z_register_subscription`), then the wire name read off the caller's key
(`_z_declared_keyexpr_alias_to_wire(keyexpr`) and the declaration sent. The client case's
zenoh-pico declaration is 3,666 B (`one-owner.md` section 3.4); wz's door, engine and core
carry the same work in three layers.

## 2. The probe

Branch `probe-decl-inline-1218` at `56325cd30f` (one commit on `ebd3c73629`, abandoned after
it was read, never landed): `#[inline(never)]` on every callee of `SessionTables::declare` and on
`DeclareOrder::new`. Its receipts (tree `d551b356fa`) against the tip's (tree `d6b7b6f064`),
nostd / pdef / api, B:

| body | tip -> probe, nostd | pdef | api |
|---|---:|---:|---:|
| `SessionTables::declare`, its own body | 9,347 -> 4,252 | 9,681 -> 4,225 | 9,659 -> 4,327 |
| `Session::declare_row` | 4,512 -> 3,012 | 6,261 -> 4,706 | 5,999 -> 4,269 |
| `DeclareOrder::new` | inlined twice -> 588 | 588 | 588 |
| `EntityParts::admit_filter` | inlined -> 1,717 | 1,965 | 1,717 |
| `EntityPlace::write`, a filter's row | inlined -> 622 | 650 | 622 |
| `EntityPlace::write`, a listener's row | inlined -> 705 | 615 | 717 |
| `SubscriberPlace::write_listener` | 756 -> 215 | 712 -> 241 | 784 -> 259 |
| `judge_key` | inlined -> 369 | 343 | 372 |
| `FilterPlace::put` | inlined -> 339 | 342 | 339 |
| `filter_room` | inlined -> 320 | 443 | 320 |
| `RowPlace::refused` | inlined -> 229 | 482 | 246 |
| `declare_own` | 805 -> 501 | 807 -> 482 | 811 -> 504 |
| `hold_again`, `KeyexprPlace::put`, `tell_own` | inlined twice -> 403 | 419 | 406 |
| the declaration's bodies, all | 22,247 -> 21,107 | 29,747 -> 28,837 | 29,159 -> 27,920 |

So the probe alone is -1,140 / -910 / -1,239 B. By body, nostd: `DeclareOrder::new` was inlined
at the two arms of `Session::declare_row` and in `DeclareOrder::keyed`, -912 once it is one 588 B
body; the key's write (`hold_again`, `KeyexprPlace::put`, `tell_own`) was inlined in
`declare_own` and in the declaration, which with the rest of the declaration's callees out of line
are -392 net; a listener's `EntityPlace::write` had one caller, `write_listener`, and costs +164
out of line. The write
filter's arm of the declaration is 3,134 B nostd (`admit_filter`, its `EntityPlace::write`,
`FilterPlace::put`, `filter_room`, `interest_name`); the listener's is 776 B
(`EntityParts::admit_listener` 679 is a body of its own already, `put_entity` 92).

## 3. The old entries beside the one path

Every kind's declaration reaches `SessionTables::declare` through four layers today:

| layer | subscriber, queryable, token | publisher, querier | matching listener | nostd B |
|---|---|---|---|---:|
| door | `door::declare_entity` (one caller, `declare_with`) | `PlainPublisher::declare` (four callers) | `write_filter::declare_matching_listener` | 685 / 748 / - |
| port | `DeclareRequest` | `FilteredRequest` | `MatchingOn` | - |
| engine | `Session::declare_entity` | `Session::declare_filtered` | `Session::declare_matching` | 301 / 653 / 741 |
| engine, one take | `Session::declare_row` | `Session::declare_row` | `Session::planned` | 4,512 |
| core | `SessionTables::declare` | `SessionTables::declare` | `declare_matching`, `attach_listener`, `SessionTables::admit_listener` | 9,110 / 400 |

Each layer translates the request into the next one's form and reads the key again: the door's
`declaration_prologue` (362) and `wire_key_on` (148) find the caller's declaration and its wire
name, the port's request carries them as `held` and `announced_on`, the engine rebuilds them into
`KeyStated` and `RowOrder`, and the core's `find_declarations` (402) finds the same declaration
again. The matching listener has a declaration of its own in the core beside the one path.

The callers of each, read on `ebd3c73629` (tests left out):

- `door::declare_entity` (685): `door::declare_with` alone.
- `door::declare_by` (inlined): `door::declare_entity`, `advanced.rs` (`entity`),
  `liveliness.rs` (`declare_token`, `declare_liveliness_subscriber_in`), `query.rs` (`declare_as`).
- `PlainPublisher::declare` (748): `declare_publisher_into` (`pubsub.rs`, the publisher's door)
  and the advanced publisher's two (`advanced_block.rs`: `begin`, its own publisher, and
  `declare_rest`).
- `write_filter::declare_filtered` (inlined): `PlainPublisher::declare` and `querier.rs`'s
  `declare_querier_into`.
- `Session::declare_entity` (301): the port's `SessionApi::declare_entity`, which
  `door::declare_by` calls.
- `Session::declare_filtered` (653): `SessionApi::declare_filtered`, which
  `write_filter::declare_filtered` and `wz-capi-c`'s publisher call.
- `Session::declare_matching` (741): `declare_matching_listener` and
  `declare_matching_listener_in` (a listener on a key) and `declare_filter_matching_listener`.
- `DeclaredKeyexpr::keeping` (421) and `made_of` (327): `keyexpr.rs` alone (the key's door).

`DeclaredKeyexpr::keeping` (421) and `made_of` (327) are the C key handle's making
(`z_declare_keyexpr`, `z_keyexpr_from_str` and their kin): no entity's declaration calls them,
and they are the key lane's (`docs/size/steps/one-owner.md`, the key's row the one holder).

## 4. The steps

Each step deletes a body that does work the one path does already, with its callers wired to
the one path; none moves a body. The "after" bytes are estimates from the probe's sizes (section
2) and the bodies' own bytes (section 1); each is measured on the four images when it is built.

### 4.1 D1: the order made once, the key written by one body

- `Session::declare_row` made its `DeclareOrder` in a closure that each arm of `RowOrder` called,
  and `DeclareOrder::keyed` makes one again for a key kept in its canon form, so
  `DeclareOrder::new` was inlined three times. The wire key is read off the arm first and the
  order made once before the match, and `DeclareOrder::new` is one body for its two makers.
  About -900 B nostd (the probe: the row's body -1,500, one 588 B body beside it).
- The key's declaration is written by `SessionTables::declare_own` (the program's
  `z_declare_keyexpr`), `SessionTables::declare` (an entity's own key) and
  `declare_keyexpr_on` (a key on links, in the images with the heap form); `judge_own` and
  `place_keyexpr` are one body for them already, but each inlined `KeyexprPlace::put`,
  `hold_again` and `tell_own`. The write is in two steps (the declaration's place is taken before
  the entity's row is admitted and written after it), so the three are one body each, not one
  `write_key`. About -400 B nostd (the probe: `declare_own` -304 and the declaration's share,
  the three bodies 403 once).
- D1 is the probe's own measure without the one body it put out of line at a loss
  (`EntityPlace::write` of a listener, +164): about -1,300 B nostd. Built on
  `one-decl-fold-1218` as one commit; measured with the branch's next verdict.

### 4.2 D2: the matching listener a kind of the one declaration

`Session::declare_matching` (741) takes the session in a body of its own, and the core declares
the listener through `declare_matching`, `declare_key_listener`, `attach_listener` and the old
`SessionTables::admit_listener` (400), beside `SessionTables::declare`. The listener becomes a
kind of the one declaration (its row admitted under the matching bound, a listener on a key with
its filter's row, on a filter attached to it), so `Session::declare_row` takes it with the
others. Deletes `Session::declare_matching`, `SessionTables::declare_matching`,
`declare_key_listener`, `attach_listener` and `SessionTables::admit_listener`; adds its arm.
Estimate: -500 to -800 B nostd.

### 4.3 D3: one engine entry, the door's order the core's

The engine's `Session::declare_entity` (301) and `Session::declare_filtered` (653), and in the
forms that keep them `declare_entity_on_links` and `declare_write_filter_on_links`, take a port
request apart and build `KeyStated` and `RowOrder` of it. The port's one declaring method takes
the order as the core reads it (`KeyStated`, the row's ask, the links, the dialect), the door
builds it where it reads its options, and the engine's entry is `Session::declare_row` itself.
`door::declare_entity` (685) and `write_filter::declare_filtered` fold into their one caller
each (`declare_with`, `PlainPublisher::declare`), which keep only the ABI's work: the
closure's adoption or drop, the background's hold of the session, the handle written, the
publisher's word. Deletes `Session::declare_entity`, `Session::declare_filtered`,
`door::declare_entity` and `declare_by`; `DeclareRequest` and `FilteredRequest` become the one
request the port's default body (`wz-capi-port`'s `declare_request`, the other engine's) reads too.
Estimate: -400 to -700 B nostd.

### 4.4 D4: the caller's key read once

The door finds the caller's declaration twice before the take (`DeclaredKeyexpr::held_on`, its
hold on the engine; `wire_key_on` (148), its wire name for an entity announced on it), and the
core finds the same declaration again under the take (`find_declarations`, 402). As
zenoh-pico reads the wire name off the caller's key in the one register body, the door hands the
core the key's hold alone (`KeyHold`: its row and count) and the core reads the row's id and
links where it judges the key. Deletes `wire_key_on`'s call from the doors and the `announced_on`
leg of the request. Estimate: -150 to -300 B nostd.

### 4.5 D5: the kind a type

`RowAsk`, `RowPending` and `RowPlace` carry the kind as a run-time variant, so every instance of
`SessionTables::declare` compiles every kind's arm. The kind becomes a type: a trait `RowKind`
(listener, write filter, matching listener after D2) whose associated types are the ask, the
pending row and the place, and whose methods are the kind's admission and write
(`admit_listener` and `put_entity`, `admit_filter` and `FilterPlace::put`). The key's
judgment, the declarations found, the key's write and what is told are the kind's-free part,
one out-of-line body every kind calls (`declare_key`), so an image that declares no write filter
compiles no filter arm and one that declares both pays the kind-free part once. `RowPending` and
`RowPlace` merge into the kind's place. Estimate: -200 to -500 B where every kind is declared
(the variant's matches and moves), the filter arm's whole size (3,134 B nostd by the probe) where none
is; this step grows an image if the kind-free part is not out of line, which the probe's sizes
decide before it is built.

## 5. The base probe: where the declaration grew

Branch `probe-decl-base-1218` at `253807a657` (one commit on the merge-base `3a0dd0cf41`, as
`git merge-base` gives it for this branch and `origin/main`; abandoned after it was read): the
same marks on the base's bodies of the same names. nostd, base probe -> tip probe, B; the image
is 202,459 -> 207,510. By what each group of bodies does:

| role | base probe bodies | B | tip probe bodies | B | delta |
|---|---|---:|---|---:|---:|
| the entity, judged and written | `declare` 1,320, `declare_listener_on` 458, `put_entity_filter` 1,950, `plane_room` 241, `EntityPlace::put` (a filter's) 225, `put_listener` (an entity's) 271, `EntityPlace::write` 323 + 439 | 5,227 | `declare` 4,252, `admit_filter` 1,717, `EntityParts::admit_listener` 679, `EntityPlace::write` 622 + 705, `FilterPlace::put` 339, `filter_room` 320, `put_entity` 92 | 8,726 | +3,499 |
| the key, judged and written | `name_key` 234, `declare_keyexpr_on` 1,154, `evict_retired_keyexpr` 336, `give_back` 310, `untell_keyexpr` 51, `declare_own` 425, `admit_key` 681, `number_and_hold` 306 | 3,497 | `judge_own` 1,233, `judge_key` 369, `place_keyexpr` 423, `find_declarations` 402, `hold_again` 160, `KeyexprPlace::put` 131, `tell_own` 112, `declare_own` 501, `admit_key` 612, `number_and_hold` 176, `RowPlace::refused` 229, `RowPlace::put` 135, `name_made` 117 | 4,600 | +1,103 |
| the matching listener | `SessionTables::admit_listener` 615, `put_listener` (a listener's) 237, `Session::declare_matching` 935 | 1,787 | `SessionTables::admit_listener` 400, `Session::declare_matching` 741, `entity_word` 194, `kept_write_filter_mut` 58 | 1,393 | -394 |
| the engine | `declare_row` 2,791, `order_of` 75, `declare_entity` 444, `declare_filtered` 787 | 4,097 | `declare_row` 3,012, `DeclareOrder::new` 588, `declare_entity` 301, `declare_filtered` 653 | 4,554 | +457 |

The same groups in the other two images (base probe -> tip probe, B; the images 415,370 -> 420,313
and 502,207 -> 507,816):

| role | pdef | api |
|---|---:|---:|
| the entity, judged and written | 5,944 -> 9,070 (+3,126) | 6,026 -> 8,813 (+2,787) |
| the key, judged and written | 3,834 -> 5,168 (+1,334) | 3,545 -> 4,981 (+1,436) |
| the matching listener | 1,947 -> 1,024 (-923) | 1,911 -> 1,229 (-682) |
| the engine | 6,313 -> 6,277 (-36) | 5,957 -> 5,919 (-38) |

The marks alone (base probe against the base) are +732 / +796 / +668 B: the base's callees of the
declaration were each inlined once, where the tip's three were inlined twice (section 2).

The size explanation of the tip `f8ecb8c6b4` (`scripts/size-explain.sh`, pico-client-coop-nostd,
by source line) reads the declaration's 9,007 B (its callees inlined) so: the entity's admission
answered and carried (`own_key.rs`, the `map_err` of the admission, `RowPlace::Listener` and
`RowPlace::Filter` built, the order taken out of its place) 1,083; the key's place taken and
carried (`place_keyexpr`'s `map` and `transpose`, the refusal's `RowPlace::refused`) 525; the write
(the key put, the row put, what is told, `Made`) 869; `RowPlace`'s own bodies 250; the slots
taken and written (`slot_map.rs`) 532; the admission's parts in `session_tables.rs` (`admit_key`'s
answer, `EntityPlace` and `FilterPlace` built, the loan's declaration found) about 600; the key's
judgment 966.

The growth is the entity's body, +3,499 of it. In the base each kind's admission and write were
one body (`declare_listener_on` and `put_listener`, `put_entity_filter`): what was admitted was
written where it was found. Judged whole first, the tip admits into a place (`SubscriberPlace`,
`FilterPlace`: the slot taken and the borrows of the tables its write needs), carries it in
`RowPending` and `RowPlace` across the key's place, and writes it after: the two `EntityPlace::write`
bodies grew 323 -> 622 and 439 -> 705, and the declaration's own body carries both kinds' places
by value through its matches (4,252 against 1,320 with the arms out). The key's part is +1,103: the
judgment (`judge_own`, `judge_key`) and the write (`place_keyexpr`, `KeyexprPlace::put`,
`hold_again`) are two bodies each where `declare_keyexpr_on` was one, with the refusal's place
given back (`RowPlace::refused`) in place of the base's `give_back` of what was taken.

### 5.1 D6: a judgment that answers where, not a place that holds the tables

The judgment answers small values: the slot it found free in each table, the key's handle or
its new row's slot, the entity's id, all `Copy`, holding no borrow of the tables. The write then
takes `&mut self` and those values and writes each row where the judgment found room, which
nothing can refuse by then. `SubscriberPlace`, `FilterPlace` and `KeyexprPlace` stop carrying
the tables' borrows from the admission to the write, `RowPending` and `RowPlace` become the
kind's judged values (D5's kind type), and `RowPlace::refused` goes: a judgment that took nothing
gives nothing back. The target is the base's shape (admission and write as one body per kind,
5,227 + 3,497 B) with the judgment ahead of it: the entity's part back near 5,227 (-3,000 to
-3,500), the key's near 3,497 (-700 to -1,100). Of the steps, D6 is the one that pays the gap; D1
to D5 make the paths one, and D5 and D6 are one step where they meet (the kind's type carries the
judged values).

## 6. Where it ends

| step | deletes (nostd B now) | estimate nostd |
|---|---|---:|
| D1 | one copy each of `DeclareOrder::new` and the key's write | about -1,300 (from the probe) |
| D2 | `Session::declare_matching` 741, `SessionTables::admit_listener` 400, the core's matching declaration | -500 to -800 |
| D3 | `Session::declare_entity` 301, `Session::declare_filtered` 653, `door::declare_entity` 685 (its ABI part stays) | -400 to -700 |
| D4 | the door's second read of the key (`wire_key_on` 148 and its leg) | -150 to -300 |
| D5 + D6 | the kind's variant, the places that carry the tables' borrows, `RowPlace::refused` | -3,700 to -4,600 |

D1 to D4 are -2,350 to -3,100 B nostd; D5 and D6 together -3,700 to -4,600 (section 5.1). The
sum, -6,050 to -7,700, is over the declaration's +4,993, so the nostd image ends under the
merge-base's bytes by about 1,000 to 2,700 B when D6 lands near its target, pdef and api
are read the same way when the base probe's receipts of them come. D6 decides it: without it the four images stay about +1,400 to +2,450 B over.

RAM: no step adds a field to a row or a holder; D5 and D6 make the pending declaration a few
`Copy` values on the stack in place of the places that hold the tables' borrows.
