# The twin's doors as data: one body per family, the type as data (twin-doors-data)

This is the lane design of step G of `twin-budget.md` (section 3.7) for the API twin
(`pico-api-coop-nostd`): a C ABI door validates its arguments, maps them to one call of a body
every door of its family shares, and holds no work of the session. It prices each door it changes
body by body from the twin's explain run, names the step that changes it, the bytes expected per
area, and the test whose line turns red if the step is undone.

Nothing in this document was built or measured by it. "Measured" numbers are the explain run of
section 1; "est." numbers are estimates with their basis beside them.

## 1. Readings

- Explain run: `explain-pico-api-coop-nostd.json` (schema 6, case `pico-api-coop-nostd`,
  zenoh-pico pin `6a881c21dad1`, 2026-11-28), whole-body bytes per symbol summed over the areas
  the line table splits them into. The doors area: wz 146,257 B, zenoh-pico 61,195 B.
- Per-feature run of the same date: the doors cell of each step, wz less zenoh-pico: scout
  +6,874, peer +331, multicast-transport +950, query +10,917, queryable +8,112, liveliness
  +1,852, liveliness-get +932, advanced +35,794, connectivity +2,385, multi-thread +517; the
  client base +16,398.
- Base of this lane: `93f372edb8`.

## 2. Who owns which door

| doors | owner | why |
|---|---|---|
| the client base's doors (`z_open`, `keyexpr`, `pubsub`, `bytes`, `session`, the shared `session_handle` and `keyexpr::lent_of`) | client-l2-1128 | the client's doors, by the brief |
| `ze_*` and the advanced feature's bodies (`wz_ext_pubsub::*`, `advanced`, `advanced_forms`, `advanced_plane`) | twin-advanced-1128 | B7, B8 |
| the reply doors, the querier's get, the one fan (`query`, `get`, `querier`) | twin-query (committed, int-1128n) | B0, B12; stepped here only on that lane's tip (section 5) |
| the connectivity values, the hello, the scout's views | this lane | `twin-doors.md` section 5's findings, which twin-edge left unstepped (`twin-edge.md` section 8: "the door bodies") |

`link_of_row` and `Connectivity::declare` wait for the face rows (B2, B14) and stay twin-edge's.

## 3. The doors of this lane, body by body

Whole bodies, doors area unless named; zenoh-pico's counterpart from the same run.

### 3.1 The connectivity values (step connectivity, doors +2,385)

`value_family!` writes each op's body once per type (transport, link, transport event, link
event), each over the type's own `ConnValue` impl:

| op | transport | link | transport event | link event |
|---|---:|---:|---:|---:|
| `z_internal_*_null` | (folded) | 35 | (folded) | 99 |
| `z_internal_*_check` | 19 | 19 | 20 | 20 |
| `z_*_take` | 70 | 221 | 78 | 300 |
| `z_*_take_from_loaned` | 74 | 225 | 82 | 304 |
| `z_*_clone` | 29 | 91 | 35 | 117 |
| `z_*_drop` | 20 | 72 (+12 driver) | 16 | 79 (+12 driver) |

With `<z_loaned_link_t as ConnValue>::duplicate` (225, +18 driver) the family is 2,254 B of doors
and 42 of driver. zenoh-pico's is 2,802 B of doors: its exports 868 and the `_z_info_*` bodies
they call 1,934. The loan and move exports are already one body each (the linker folds them;
`twin-doors.md` section 5).

The cause: every type's null value is all zero bits, so what differs from type to type is the
value's size, where its peer's zid lies, and where a link's two texts lie in it. The macro instead
copies each body per type, and `take`'s swap of a 96-byte value is unrolled in each.

### 3.2 The hello (step scout, doors +6,874)

| body | wz | zenoh-pico |
|---|---:|---:|
| `z_hello_clone` (with `KeptHello::write_at` and `keep` inlined) | 1,727 | 9 (`_z_hello_copy` 79 codec, `_z_svec_copy` 204 language) |

`write_at` loops over `SCOUT_HELLO_LOCATORS`, the build's constant (8), so the loop is unrolled
eight times, each with both arms of `StringArrayState::view`; `keep`'s sum of the locators' lengths
is vectorised over both arms.

### 3.3 The scout's views (step scout)

| body | wz | zenoh-pico |
|---|---:|---:|
| `z_scout` (with `lend_hello` 805 and `HelloRow::locator` 615 inlined) | 1,988 doors, 931 sessions, 266 driver | 451 doors (`_z_scout_inner` 1,992 sessions) |

`lend_hello` fills its table of views with `core::array::from_fn` over `MAX_ADMIN_LOCATORS`, which
unrolls the fill, and `HelloRow::locator` with its `from_utf8` with it, once per view.

## 4. The structure

- A family of value doors reads its type as data: one static of facts per type (`ValueFacts`:
  the value's size, the zid's offset, the offset of a link's texts), one out-of-line body per op,
  each export a cast of its pointers and a call with its type's facts last, so its arguments stay
  in the registers they came in. This is `abi::TypeFacts` for the value types.
- A door copies what it is handed by one loop over the count it is handed, never over the build's
  bound, and reads a locator's bytes through one body.

## 5. Steps

| step | change | expected bytes (twin) | receive Ir | the test, and the line whose change turns it red |
|---|---|---|---|---|
| DD1 | `refactor(capi-pico)`: the connectivity values' exports through one body per op over `ValueFacts`; `ConnValue::duplicate` goes (its one reader was the clone exports) | doors -1,200 to -1,600 (2,254 to about 600: five bodies about 330, 24 exports about 260), driver -30 | 0: no body of the receive walk changes (a listener's delivery builds its value as before) | `every_value_null_is_all_zero_bits` (a `null()` that sets a field reds it); `the_facts_find_each_values_zid` (the event facts' zid offset without the event's own offset of its value reds it); `a_link_event_clone_owns_its_texts_and_drop_releases_them` (`LINK_EVENT` without `texts_at` shares the texts: the `assert_ne!` of the starts reds); `a_transport_event_take_moves_and_nulls_the_source` and the refused null pointers |
| DD2 | `refactor(capi-pico)`: a kept hello written by one loop over its own count, a locator's bytes read by one out-of-line body, the views past the count left empty in one write | doors -1,100 to -1,300 (`z_hello_clone` 1,727 to about 500) | 0 | `a_kept_hello_writes_its_count_and_empties_the_rest` (over a place filled with `0xAA`: removing the views' or the text's tail write reds it); the existing `a_kept_hello_lies_in_the_pools_and_owns_its_locators` |
| DD3 | `refactor(capi-pico)`: the scout's views filled by one loop over the Hello's count | doors -700 to -1,000 (one copy of `HelloRow::locator` per kind of Hello, not eight) | 0 on a sample's receive; a delivered Hello reads its count of locators where it read the bound's | `a_hello_as_long_as_the_views_lends_each_locator` (a Hello of `MAX_ADMIN_LOCATORS` locators: a fill that stops short of the count leaves the last view empty and reds it); the existing `a_delivered_hello_lends_the_scouted_locators` and `a_window_row_lends_its_own_text` |

The three are independent and each compiles alone. Together: doors -3,000 to -3,900 est., in the
scout step's and the connectivity step's cells.

### 5.1 On twin-query's tip

The lane merged twin-query's tip (`21aa3c03eb`): its D1 (the three reply doors through one
`send_reply`) and D2 (`fan_get` non-generic) are landed there, and get-querier's Q1 to Q3 with
them, so those rows are not stepped again here. What is left, read on that tip:

| door | wz | zenoh-pico | step, or why not now |
|---|---:|---:|---|
| `z_reply_clone`, `z_reply_err_clone` | 336, 130 | 9, 9 | DQ1 below |
| `z_declare_querier` | 1,362 | 274 | the querier a get row's options: the write filter's declare (`FilteredKey::declare`) and the place's writes are the session's, which B6's one table set owns; a door step before it moves the bytes, it does not remove them |
| `z_querier_get_with_parameters_substr` | 1,640 | 409 | the querier's get and `get_inner` share the moved options, the adoption, the ask and the issue; one body of the two after the adoption is the step, written once the get's row is found once (get-querier section 7, "Register") so the two do not move the same lines twice |
| `clone_query_marshal` | 1,742 | 67 | the query object a row handle (B12, with B6); twin-query's interim candidate (the copies one value with one drop) is about 100 B |
| `z_liveliness_declare_token` | 253 | 9 | already a door that validates, takes its place and calls `declare_token`; zenoh-pico's 9 B is a jump into its declare, and wz's remaining bytes are the place's fill, which B6 moves |
| `issue_get`, `get_inner` | 1,768, 1,720 | 355 | get-querier's (its section 7) |

| step | change | expected bytes (twin) | receive Ir | the test, and the line whose change turns it red |
|---|---|---|---|---|
| DQ1 | `refactor(capi-pico)`: `z_reply_clone` and `z_reply_err_clone` through one body (`clone_reply_into`) with their owned type's facts; the kept copy one out-of-line body (`keep_reply_copy`) the take from a loan shares | doors -200 to -350 in the query step (the err clone's inlined slot, copy and bind, and the two doors' prologues) | 0: a clone is not on the receive walk | `get::tests::both_reply_clones_keep_a_copy_through_one_body` (a body that refuses a null source before it nulls the destination leaves the stale handle: the last assertion reds) |

## 6. Where the steps stand

Committed on `twin-doors-data-1128`, not built or run by this lane; main builds each SHA.

| step | commit | tests added |
|---|---|---|
| DD1 | `af2334726e` `refactor(capi-pico): Write the connectivity value doors as one body each` | `connectivity::tests`: `every_value_null_is_all_zero_bits`, `the_facts_find_each_values_zid`, `a_link_event_clone_owns_its_texts_and_drop_releases_them`, `a_transport_event_take_moves_and_nulls_the_source` |
| DD2 | `e7474dc4f6` `refactor(capi-pico): Write a kept hello by one loop over its own count` | `scout::tests::a_kept_hello_writes_its_count_and_empties_the_rest` (under `wz_process_pools`) |
| DD3 | `5b78389015` `refactor(capi-pico): Fill a scouted hello's views over its own count` | `scout::tests::a_hello_as_long_as_the_views_lends_each_locator` |
| merge | `b80f30e4e5` twin-query-1128 `21aa3c03eb` | (its own, `twin-query.md` section 5) |
| DQ1 | `5cac474544` `refactor(capi-pico): Clone a reply and a reply error through one body` | `get::tests::both_reply_clones_keep_a_copy_through_one_body` |

What to measure: the twin's per-feature run, its connectivity step's doors cell (+2,385 today)
and its scout step's (+6,874), against section 5's ranges; the client case does not change (none
of these bodies is in it); `subprofile` receive Ir unchanged.

## 7. Not stepped, and why

- `session_handle` (22 copies, 545 B; client 12, 265) and `keyexpr::lent_of` (10 copies, 529;
  client 5, 402): each one body out of line (`twin-doors.md` section 5), -450 to -550 in the twin;
  the client's doors, so client-l2's.
- The ownership families of the handle types: already one body each (`abi::TypeFacts`).
- `z_info_links`, `z_info_transports`, the listener declares: under zenoh-pico's own (579 and 624
  against 799 and 311; 359 and 267 against 1,465 and 1,268).
