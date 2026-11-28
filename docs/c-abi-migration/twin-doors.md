# The API twin's `advanced` feature, part by part, and the steps that take its bytes (twin-doors)

Status: a reading of what the `advanced` feature adds to the zenoh-pico preset twin
(`pico-api-coop-nostd`) against what zenoh-pico 1.10.2 adds for the same switches, the causes
read in the listing, and the steps in byte order. Nothing here was built or run by this lane: every
figure is read from the reports of int-1128m at `cd4e64b41a` (the explain and per-feature reports
the main session built there, and the libraries they were read from), and every figure a step is
expected to move is an **estimate** from the listing.

The lane began on the doors area as a whole (146,257 B against 61,195; the client case 35,432
against 19,034) and was re-scoped on 2026-11-28 to the `advanced` feature, all its areas. What
the doors reading found outside `advanced` is kept in section 5 for the lanes that own it.

## 1. Readings

- The per-feature report: step 8, `+advanced` (`Z_FEATURE_ADVANCED_PUBLICATION`,
  `Z_FEATURE_ADVANCED_SUBSCRIPTION`, `Z_FEATURE_UNSTABLE_API` on in zenoh-pico): wz +94,906 B,
  zenoh-pico +33,748 B, wz - zenoh-pico **+61,158 B**: doors +35,794 (wz +61,519, pico +25,725),
  sessions +17,362 (+20,328, +2,966), driver +4,433, language +2,242, transport +849, keyexpr
  +339, codec +139.
- The two step libraries the report linked, `pico-client-coop-nostd+9` (every feature before
  `advanced`) and `+10` (with it), read symbol by symbol (`nm -S`, demangled): +95,113 B of
  function symbols, 393 symbols changed. This is what the table of section 2 is.
- The frames record of `pico-api-coop-nostd` (`frames-pico-api-coop-nostd.json.gz`, library
  sha256 `7d4b5e9a`), read by inlined frame: each byte to the innermost frame outside the language
  runtime, so an inline copy of a helper is counted where it was copied (section 3).

## 2. What the feature adds, by part

| part | wz bytes | symbols | what it is |
|---|---:|---:|---|
| `wz-ext-pubsub` (`advanced_subscriber` host, state, plans, sources; `advanced_cache` and its ring; `advanced_publisher`; `advanced_ke`; `time_range`) | +43,504 | 107 | the advanced protocol, generic over the engine (`EngineHold<CoopEngine<..>>`), one instantiation per build |
| `wz-capi-pico` advanced doors (`advanced.rs`, `advanced_forms.rs`, `advanced_plane.rs`, the `ze_*` exports) | +27,899 | 79 | `declare_subscriber_state` 8,312, `ze_declare_advanced_publisher` 5,578, `PicoSubscriberForms::form` 2,710, the cache queryable's closure 2,098, the undeclares 1,266 and 1,062 |
| the cooperative engine, beside the bodies below | +8,600 | 47 | the periodic jobs (`ticker`), `hand_lent_push` +1,590, `read_direct` +1,406, `poll_groups` +888, `tell_in_one_lap` 831 |
| `wz-session-core` text and time | +4,349 | 9 | the time range's float reader (`decimal_digits` 1,981, `parse_edge` 1,655, `add_secs` 877), `zenoh_hex_to_zid` 802 |
| the rest of the doors, the port and the session core | +9,833 | 122 | the liveliness and queryable bodies the feature declares through, `check_outbound_keyexpr_pico_safe` 589, the cancellation token 750 |
| bodies outlined for a second caller | -93 | 18 | `get_on_wire` 4,945, `declare_liveliness_subscriber_on_wire` 2,318, `fan_get` 2,899, `declare_queryable_on` 2,496 and three more, each body the feature calls a second time, against the same bytes gone from its first caller (`issue_get` -5,281, `declare_queryable_in` -2,236, ...) |
| language and glue | +1,021 | 11 | |

The outlined bodies are a wash (-93 B over 18 symbols): a body the feature calls again leaves its
first caller's inline copy and becomes one symbol. So the excess is in the protocol's own code
(`wz-ext-pubsub` and the doors that hold it) and not in what it calls of the rest of the session.

zenoh-pico's side: `src/api/advanced_subscriber.c` 15,357 B, its header 2,965, `advanced_publisher.c`
4,785, its header 706 (doors); its time range is `_z_time_range_*` in `language` (about 2.8 KB, with
the C library's `strtod` not counted).

## 3. Causes read in the listing

**Bodies copied into each place that calls them.** The frames record names the helpers whose
inline copies hold more than their one body would:

| helper | copies | bytes in copies | where | the one body |
|---|---:|---:|---|---|
| `<CClosure<C> as Drop>::drop` (`ffi.rs`), the release of a program's closure | 43 | 1,460, and the `HeldIn` drop inside each (50 copies, 491) | every place a closure goes: the advanced subscriber's declaration 133, its sample and miss closures (`let_go_adv_sample` 79, `fire_adv_miss` 54, `MissRooms` 96, the miss listeners 78, `detect_publishers` 42), the get, querier and liveliness doors | nothing in it depends on the callback's type: one release body out of line, each place a call (AD1) |
| `CoopEngine::stop_ticker` (`engine.rs`), the walk of the job table | 3 | about 940: `ze_undeclare_advanced_subscriber` 330, `ze_undeclare_advanced_publisher` 356, `declare_subscriber_state`'s refusal 60 and the out-of-line `Tickers::stop` 254 it calls | the two undeclares and the subscriber's refusal | the engine's door operations are out of line by its own rule (the comment over `SessionEngine for CoopEngine`); `stop_ticker` was not (AD2) |
| `Sources<K, V>` (`state/sources.rs`), one table body per kind of source | 2 instantiations | `vacant_slot` 416 + 405, `find` 152 + 111, `slot_of` copies 277 | the sequenced and the timestamped sources | the search reads only whether a row is held, its `met` and the caller's test: one body over the row's layout (AD3) |

**Bodies larger than the work.** `declare_subscriber_state` (8,312 B) holds `declare_over` 1,889,
the options' reading 615, the detection token 483 and twenty smaller bodies inlined once each;
`ze_declare_advanced_publisher` (5,578) holds `AdvancedPublisherOn::declare_in` 2,405 and the
options' reading 505. These are one caller each: what they hold is the work of the declaration
written out, not copied, and a step on them is a reading of the work against zenoh-pico's
`ze_declare_advanced_subscriber` (3,241) and `ze_declare_advanced_publisher` (2,606) first (AD4).

**Work zenoh-pico counts elsewhere or not at all.** The time range's reader writes a literal for the
platform's `strtod` as zenoh-pico hands it one, and reads it to the same value (`decimal_digits`:
768 significant digits and a sticky one); zenoh-pico calls `strtod` and its bytes are the C
library's, not counted. That is parity of the value read, not a form to shrink without reading what
the owner ruled for it.

## 4. Steps, largest first

Each estimate is of the API twin's total bytes; receive Ir is untouched by every step (no step
changes a body a sample's receive runs: a closure is released at an undeclare or a close, a job is
stopped at an undeclare, a source row is searched for a source not met before).

| step | what | estimate (API twin) | client case | state |
|---|---|---:|---:|---|
| AD1 | the closure release in one body: `CClosure<C>`'s drop is a call of `ffi::release(context, &mut drop, &mut released)`, the hold in a `ManuallyDrop` so the drop glue holds no test of its own | -800 to -1,050 (the feature's share -250 to -350) | -20 to -60 (3 copies) | section 6 |
| AD2 | the job table's stop in one body: `#[inline(never)]` on `CoopEngine::stop_ticker`, as every other door operation of the engine | -400 to -650 | 0 (no ticker) | section 6 |
| AD3 | the sources table over the row's layout: one `vacant_slot` and `find` for both kinds | -350 to -500 | 0 | to design: the rows' `Option<Row<K, V>>` niche is the compiler's, so the row needs a stated layout first |
| AD4 | `declare_subscriber_state` and the publisher's declaration read against zenoh-pico's, body by body | to be read | 0 | not started |

## 5. The doors area outside `advanced` (read before the re-scope)

For the lanes that own these features; each estimate is of the API twin unless named.

| finding | cause | step | estimate |
|---|---|---|---:|
| `z_hello_clone` 1,727 B against zenoh-pico's 9 (`_z_hello_copy` 79 + `_z_svec_copy` 204) | `KeptHello::write_at` loops over `SCOUT_HELLO_LOCATORS` (8), the build's constant, so the loop is unrolled eight times, each with both arms of `StringArrayState::view`; the text's sum before it is vectorised over both arms | one loop over the hello's own count, the locator's bytes read by one body out of line | -1,200 to -1,350 |
| `z_scout` 3,204 B: `lend_hello` 805 and `HelloRow::locator` 615 inlined in it | `core::array::from_fn` over `MAX_ADMIN_LOCATORS` unrolled, each with `HelloRow::locator` and its `from_utf8`; eight copies of `locator` in the library (812 B) | the views filled by one loop over the count; `HelloRow::locator` one body | -700 to -1,000 |
| the connectivity values (`z_*_take`, `_take_from_loaned`, `_clone`, `_drop`, `_null`, `_check` of link, link event, transport, transport event): 24 exports, 2,053 B, and `ConnValue::duplicate` 225 | `value_family!` writes each op's body for each type; each type's null is all zero bits, and what differs is the size, the zid's offset and where its two texts lie | one body per op over a static of the type's facts, as `abi::TypeFacts` is for the handle types | -1,100 to -1,400 |
| `session_handle` (22 copies, 545 B; client 12, 265) and `keyexpr::lent_of` (10 copies, 529; client 5, 402) | inlined into every door that reads a session or a loaned key | each one body out of line | -450 to -550; client -250 to -300 |
| `guarded` (`ffi/boundary.rs`, 2,278 B by the line table) | a premise read false: `guarded` is an `#[inline(always)]` plain call, and the bytes the line table gives its file are the doors' own instructions under its call line (the frames record gives the file none) | none | 0 |
| per-type `loan`, `drop`, `move`, `null`, `check` of the handle types | a premise read false: each is already a jump into the body every family shares (`abi.rs`, `TypeFacts`), and the linker folds the identical ones | none | 0 |

## 6. The steps landed

Nothing below was built or measured by this lane; each expected figure is an estimate, and the
main session's verification reads it against `cd4e64b41a`.

| step | commit | what it does | what its tests hold |
|---|---|---|---|
| AD1 | `1871d53648` | `CClosure<C>`'s drop is one call of `ffi::release(context, &mut drop, &mut released)`, `#[inline(never)]`, which runs the program's `drop(context)` once and then lets the owner's hold go; `released` is a `ManuallyDrop<Option<HeldIn>>`, taken only there, so a closure's drop glue is that call and holds no test of its own | `ffi.rs` `closure_tests`: `a_closure_lets_its_hold_go_after_its_drop_and_with_none` (a closure with no drop still lets its hold go; the program's drop runs while the closure is still counted: red if the hold goes first or the body returns early with no drop), `a_closure_whose_parts_are_handed_out_runs_no_drop` (`into_c_parts` leaves the drop to the row); the five tests before them hold the counts and the give-back unchanged |
| AD2 | `c217c21d17` | `CoopEngine::stop_ticker` is `#[inline(never)]`: the two advanced undeclares and the subscriber's refusal call one body of the job table's walk, where two held a copy and the third a lock beside a call of `Tickers::stop` | the engine's ticker tests (`crates/wz-capi-coop/src/tests/ticker.rs`) hold the stop; nothing new to hold, as no branch changed |

Expected, API twin against `cd4e64b41a`: AD1 -800 to -1,050 B (doors mostly; 43 copies of 34 B
become calls of about 16 B, and the `HeldIn` drops inside them go with them), AD2 -400 to -650 B
(sessions area, `wz-capi-coop`). Client case: AD1 -20 to -60 B, AD2 0 (no ticker). Receive Ir: 0
(neither body is on a sample's receive).
