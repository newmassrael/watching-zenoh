# Link sets and link slots: none where off, one lookup and one numbering where on

Status: design, 2026-12-17, read at `17ea7f8284` (the link-slot lane merged onto main at
`ffd7551167`), from the size receipts of that commit's tree, `52dcd486ed` (nostd, pdef and api
under one toolchain, ship as the all-doors DLL). Documentation only; the steps in section 4 are
code, each measured on its own against one base and reverted if no image shrinks.

## 0. The area and its contract

The area is everything that limits an entity, a get or a put to some of a session's links:

- the doors that state a set (`switch-doors`, `keyexpr-on-links`, `entity-link-rules`) and the
  doors that read one back (`link-set-reads`);
- the entity set lookup: what a declaration is limited to when its door states nothing, a set
  the config numbers and the closed key set's row names (`entity-link-table`, `named-link-sets`);
- the link-slots numbering: the slot each face, port and group is named by
  (`crates/wz-capi-coop/src/engine/link_sets.rs`, `LinkSlot` in
  `crates/wz-session-core/src/link_restriction.rs`), and its readers, which answer by slot
  (`matching-links`, `token-state`, `peer-slots`).

zenoh-pico has no link set. So the contract is two lines:

1. **Off:** a pico preset image built with none of the area's capabilities (nostd, pdef, api)
   holds 0 B of the area: no body, no branch, no byte of a carrier.
2. **On:** the image that carries the capabilities and turns them on by policy (ship) holds the
   area as **one lookup** (an entity's set made once, in one body) and **one numbering** (a link's
   slot made once and read back by one walk).

## 1. What each image holds

Read from the receipts' symbol lines (`nm -S -C`, defined text and data). The features of the
session core each image resolves were read with `cargo tree -i wz-session-core -e features` for
the image's feature list: none of the three off images resolves `link-sets`,
`publish-statements` or `shared-application-half`, so `RowLinks` and `FaceLink` are zero-sized
in them (`crates/wz-session-core/src/link_restriction.rs` @ `#[cfg(feature = "link-sets")]`).

| image | area capabilities | area bodies with a symbol | bytes |
|---|---|---:|---:|
| nostd (pico-client-coop-nostd) | none | 0 | 0 |
| pdef (pico-default) | none | 0 | 0 |
| api (pico-api-coop-nostd, the package's twin) | none | 0 | 0 |
| ship (host-peer-ext-admin DLL) | all | 18 | 1,964 |

The ship bodies:

| job | bodies (B) | total |
|---|---|---:|
| statement at the door | `stated_on::<zext_querier_options_t>` 193, `stated_on::<zext_keyexpr_options_t>` 95, `links_on` 76, `ruled_on` 21, `zext_link_set_from_slots` 82, `zext_declare_keyexpr` 70 | 537 |
| option defaults | `SUBSCRIBER_DEFAULTS`, `QUERYABLE_DEFAULTS`, `QUERIER_DEFAULTS`, `LIVELINESS_TOKEN_DEFAULTS`, `LIVELINESS_SUBSCRIBER_DEFAULTS`, `KEYEXPR_DEFAULTS`, 40 each | 240 |
| config's sets | `zext_config_set_link_sets` 216, `DocumentRows::read_link_sets`'s closure 152 | 368 |
| read back | `link_reads::entity_links` 561, `zext_keyexpr_get_link_set` 140, `zext_publisher_get_link_set` 59, `zext_liveliness_token_get_link_set` 59 | 819 |

Beside them, the readers of the numbering that answer by slot: `link_reads::matching_links`
1,872, `zext_publisher_get_matching_links` 74, `zext_liveliness_token_get_state` 1,555 and
`zext_config_set_peer_slots` 442 (3,943 B). The engine's two walks that name each face and group
by its slot (`filter_links_in`, `token_state_in` in `crates/wz-capi-coop/src/engine.rs`) have no
symbol of their own: they are inlined into the first two.

What has no symbol at all, and so is not in the table: the numbering at a face's making
(`link_sets::dialled`, `taken`, `group`, `set_face_link`, `named_by_peer`), the key set's
lookup (`EntitySets::entity_set`, inlined into `session::declaration_prologue`, 497 B), the row
made of a set (`link_sets::of_set`, `of_entity`, `table_of`) inside the engine's `declare_row`
(3,723 B) and `declare_entity` (1,734 B), and each door's share: `zext_declare_subscriber`,
`zext_declare_queryable` and `zext_liveliness_declare_subscriber` are 108 B against 49 for their
upstream twins, `zext_declare_querier` 100 against 48, `zext_liveliness_declare_token` 87 against
39, 277 B over the five.

## 2. Off: what is left, and why

No symbol of the area is in nostd, pdef or api. What their code still holds, by reading:

- **R1, the carrier crosses by value.** `EntityLinks` and `LinkRestriction` are unconditional
  types, and the door-to-engine calls take them in every build:
  `SessionApi::declare_entity_on_links` (`EntityLinks`), `get_on_link_set`
  (`LinkRestriction`), `limit_write_filter_links`, the declaration's request, and a query's
  ask (`crates/wz-session-core/src/query_parts.rs` @
  `pub links: crate::link_restriction::LinkRestriction,`). `EntityLinks` is the set, a 16-byte
  enum, and a rule byte where `entity-link-rules` is on
  (`crates/wz-session-core/src/link_restriction.rs` @ `pub struct EntityLinks {`).
- **R2, the engine reads it.** The door makes the value as a constant in an off build
  (`DoorLinks` is zero-sized without `switch-doors`:
  `crates/wz-capi-pico/src/door_links.rs` @ `Ok(EntityLinks::ANY)`), but the reader is one
  body out of line shared by every declaration kind and every get, so the constant is not seen
  there: `declare_row` @ `restricted: links.is_restricted(),`, `declare_entity_on_links` @
  `if links.is_restricted() && self.refuses_links() {`, `get_on_link_set` @
  `wz_capi_port::LinksNotHonoured::unless_unrestricted(links)?;` and
  `link_sets::refused_of_query` @ `stated.is_restricted()`. Without `link-sets`
  `refuses_links()` is `true`, so each site is a test of the carried tag and a refusal arm
  (`Declined::NotHonoured(StatementNotHonoured::Links)`) that no off build can reach.

**Why it remained.** The rows' representation follows the build (`RowLinks` and `FaceLink` keep
no byte without `link-sets`); the carrier's does not. The value is a constant where it is made
and a variable where it is read.

**What it costs.** Not readable by symbol: the tests and arms are inside `declare_row` and the
get's bodies. Step L1's verdict is its measure; the estimate is 100 to 300 B per off image,
most in api, which has the query, liveliness and write-filter doors.

**The structure that removes it (L1).** The carrier follows the build as the rows do:
`EntityLinks` holds its set only under `link-sets` and is zero-sized otherwise, `set()` and
`is_restricted()` reading `Any` and `false` as `const fn`; a query's ask carries
`EntityLinks` in place of a bare `LinkRestriction`. Each engine site then tests a constant and
its arm is gone at compile time, and a build without `link-sets` asserts
`size_of::<EntityLinks>() == 0`, which holds the contract as a type fact rather than a reading.
A set stated in a build that cannot carry one is refused where it is stated, by the
`LinkRestriction::admit_by` the doors already call, before a carrier is made; no pico door can
state one without `switch-doors`, and the doors of the other ABIs that can are checked in L1.

## 3. On: one lookup, one numbering

### 3.1 Where an entity's set is read today

| | where | what |
|---|---|---|
| a | the door | the options' `links` and `link_rule` read by `stated_on::<T>`, a body for each options type (six types of two layouts), then `ruled_on` and `links_on`; six default tables |
| b | the prologue | `EntitySets::entity_set`: the closed key set's row names a set by number, read off the config's table |
| c | the door again | `RowLinks::keeping(links.set())` for the hold of a key already declared, below the table |
| d | the engine | `link_sets::of_set` or `of_entity(links, table_of(self.peer_slots))`: the row's `RowLinks`, with the table of peers folded into a mask on every declaration |
| e | gets and puts | `of_set(query.links)` at three sites, the publish statements' `of_set` |

Row c is `crates/wz-capi-pico/src/door.rs` @
`.and_then(|existing| existing.held_on(engine, RowLinks::keeping(links.set()))),`.

### 3.2 Where a link's slot is made and read today

| | where | what |
|---|---|---|
| a | the face's making | `link_sets::dialled(row)`, `taken(row)`, `group(row)`, `attached()`, then `set_face_link`; `named_by_peer` at the handshake |
| b | the session core | `LinkSlot::dial`, `listener`, `group` and their ranges, which the header states |
| c | the open | `session_groups::slot_of` and `slot_of_id` (`named-link-sets`): a group row's place turned into its slot |
| d | the readers | two walks over the faces and the groups, each naming a link by `face_link(..).slot()` and an absent group's face as `FaceLink::UNNAMED`: `filter_links_in` (matching-links) and `token_state_in` (token-state) |

### 3.3 The design

**One lookup.** An entity's statement is read once, by one body, and its row made once:

- The door reads its options by one non-generic body over the head every declaring options
  struct shares (`struct_size`, `links` at offset 8, and `link_rule` at offset 16 in the three
  that have it), told the layout and whether the entity hears samples; `stated_on::<T>` and the
  `DeclareOptions` trait go. The six default tables become two, one a layout.
- The prologue's `entity_set` stays the one place a set is chosen (stated, else the key set's
  row), and hands `EntityLinks`; the door's own `RowLinks::keeping` (3.1 c) goes: the hold of a
  key already declared reads the row the engine makes.
- The engine makes `RowLinks` once per declaration from `EntityLinks`, with the table of peers'
  mask made once at the open and kept beside the table, in place of `table_of` on every
  declaration.

**One numbering.** A link's slot is made by one function and read by one walk:

- The face's making names its origin once (`dial(row)`, `port(row)`, `group(row)`, none) and one
  function of the session core turns an origin into its `FaceLink`; the open's group numbering
  (3.2 c) is that function's group arm, so the header, the open and the engine cannot disagree.
- The two reader walks (3.2 d) become one engine walk that hands each up face and each joined
  group with its slot; matching-links and token-state each fold it with their own test.

### 3.4 Estimate (ship)

| step | removes | estimate |
|---|---|---:|
| L2 | `stated_on::<T>` bodies and the doors' inlined copies, four default tables | -300 to -500 |
| L3 | the door's second row making, `table_of` per declaration | -80 to -160 |
| L4 | one of the two reader walks and its face and group naming | -500 to -1,000 |
| L5 | closed: each origin function is a one-line wrapper of a `LinkSlot` range, inlined as a few instructions where it is called, so no body goes | 0 |
| L6 | the second read of a row's set: an entity's and a write filter's, each its own hold of the session | -80 to -200 |

Ship total -960 to -1,860 B; off images -100 to -300 B each from L1. Each estimate is read
against the step's own verdict; a step that does not shrink its image is reverted.

## 4. Steps and their order

| step | what | images it must shrink | tests that turn red if it is wrong |
|---|---|---|---|
| L1 | the carrier zero-sized without `link-sets` (section 2) | nostd, pdef, api; ship unchanged | a compile-time size assertion without `link-sets`; the existing refusal tests of a set stated where the session honours none (`a_querys_set_is_refused_only_where_the_session_honours_none`) |
| L2 | one statement reader, two default tables | ship | the door tests of `crates/wz-capi-pico/src/link_sets.rs` for each options type: no set, a set, a rule, a reserved byte |
| L3 | one row making, the peer mask at the open | ship | `crates/wz-capi-pico/src/link_table.rs` and `crates/wz-capi-coop/src/tests/link_sets.rs` |
| L4 | one reader walk | ship | the matching-links and token-state tests (`crates/wz-capi-pico/src/link_reads.rs`, `crates/wz-capi-pico/src/token_state.rs`) |
| L5 | closed, not a size step (3.4); the group's second numbering goes with the tokio engine (`docs/design/tokio-engine-exit.md`, T7) | none | `the_groups_are_numbered_by_their_row`, `the_open_joins_the_rows_after_the_keys_group` |
| L6 | one read of a row's set, an entity's or a write filter's | ship | `an_entitys_set_is_read_back_off_its_row`, `each_entity_reads_back_the_set_it_was_declared_on` |

L1 first: it is the contract's first line, and the only step that moves the three off images.
