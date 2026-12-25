# The tables' memory at the open, and no other moment

Replacement `ALLOC-open`: a structural replacement of the cell `heap`. The owner ruled on
2026-12-23 that the form whose tables take their memory at each table's first row
(`tables-on-use`, `CONFIG_WZ_TABLE_MEMORY_ON_USE`) is retired: a session's tables take their memory
at the open and nothing after. Step 2 has deleted the form (section 4). The ruling follows the one of 2026-12-19 (memory is allocated at
the open only) and reverses, for the zenoh-pico preset, the choice of 2026-11-27 that
`docs/size/steps/heap-native.md` section 9 carried out.

Sections 1 and 2 read the tree before the replacement, by the line numbers of origin/main at
cd00a9bd7de. A figure is marked with where it was read; a figure
that names no run is a reading of the code.

## 1. Which build took which moment

The axis `table-memory` named a cargo feature on the pico ABI alone (`wz_config.py`
`axis_option_features`, `_with_axis_features`), so the value a defconfig stated was read by no build
of another ABI. Since step 2 the axis, the feature and the two size cases are gone and every row
below reads: at the open.

| build | moment before | where it is chosen | after step 1 |
|---|---|---|---|
| `pico-default` (pdef), the crate's default build | on use | `crates/wz-capi-pico/Cargo.toml:172`, `default` | at the open |
| `pico-client-coop-nostd` (nostd) | at the open | its feature list names no `tables-on-use` (`deploy/image_forms.toml`) | the same |
| `pico-api-coop-nostd` (api) | at the open | `configs/profiles/host-peer-admin.conf:27` | the same |
| `pico-ship-dll` (ship) | at the open | the same profile | the same |
| the nine profiles of `configs/profiles` that state the axis | at the open | `CONFIG_WZ_TABLE_MEMORY_AT_OPEN=y` in each | the same |
| a configuration merged onto `configs/zenoh-pico_defconfig` that states nothing | on use | the defconfig's line 14 | at the open |
| the pico library of the Zephyr images | at the open | `deploy/zephyr-capi-pico/rust/Cargo.toml`: `default-features = false`, no `tables-on-use` | the same |
| `wz-capi-c`, `wz-zenoh` | at the open | neither names the feature; the value in their defconfigs reaches no build | the same |
| `pico-client-coop-nostd-on-use`, `pico-peer-coop-on-use` | on use | the feature, by name (`scripts/lib/capability_cost_gate.py:1438`, `:1705`) | the same until step 2 deletes them |
| `wz-capi-coop --all-features` | on use | the feature is one of them | the same until step 2 |

So one of the four images of the verdict moves at step 1: pdef.

## 2. Every place the on-use form reached

- **The declaration**: `deploy/wz-config.toml:13776` (the axis and its two options) and what is
  written from it: `deploy/Kconfig.axes:42`, `configs/zenoh_defconfig`,
  `configs/zenoh-c_defconfig`, `configs/zenoh-pico_defconfig`, each at line 14.
- **The features**: `crates/wz-capi-coop/Cargo.toml:1906`; `crates/wz-capi-pico/Cargo.toml` at
  `:172` (the default), `:1038` (the forward) and `:2102` (the documentation's list).
- **The build script**: `crates/wz-capi-coop/build.rs` @ `fn table_policy() -> TablePolicy {`
  (`TablePolicy::OnUse`, the cfg `wz_on_use`) and @ `fn link_supply(policy: &TablePolicy) -> LinkSupply {`
  (`LinkSupply::OnUse`).
- **The engine**: 36 files of `crates/wz-capi-coop/src` carry the cfg `wz_on_use`, 694 lines in
  all; `arena.rs` (215) and `engine.rs` (136) hold half of them.
- **The pico library**: `src/session.rs`, `src/session_places.rs` and `src/keyexpr.rs` read the
  feature, and four test files (`tests/allocation_faults.rs`,
  `tests/system/files/region_pages.rs`,
  `tests/subscriber_bound.rs`, `tests/it/files/session_memory_door.rs`).
- **The gates**: `scripts/lib/wz_config.py` (self test), `capability_cost_gate.py` (two cases, the
  pattern `ON_USE_ROWS`, pdef's `require`), `no_heap_ratchet_gate.py` with its port in
  `tools/wz-verify`, `miri_inventory.py:253`, `lock_form_rows.toml:180`, fifteen legs of
  `nondefault_test_legs.toml`, and the rows of the two cases in `deploy/size_ledger.json`,
  `deploy/size_register.toml`, `deploy/pico_host_ceiling.json` and `deploy/inline_copies.json`.
- **The records of builds**: five manifests of `deploy/fixtures/manifests/measured` list the
  feature. Each records a build that was made from a committed tree, so none is edited; a new record
  replaces it when its platform is built again.
- **The public header**: `crates/wz-capi-port/include/zext/memory.h` tells a program what
  `zext_config_get_plan` states in the on-use form.

The form is an axis option and not a capability: `deploy/wz-config.toml` gives it no id, the header
has no `ZEXT_CAP_*` or `ZEXT_FEATURE_*` name for it, and `zext_capability_present` cannot be asked of
it. So nothing is added to the retired ids (`retired_capabilities` in
`crates/wz-capi-pico/src/capability.rs`), which hold the numbers a later capability may not take, and
no break of the ABI is recorded. `scripts/lib/abi_register.py --check` is the judge of that at each step.

## 3. zenoh-pico's body for the same work

zenoh-pico at the pin takes each object from its heap when the object first exists. The sizes are
read off the declarations for a 64-bit target; a value's own size is written `sizeof`.

| work | zenoh-pico's body | heap it takes |
|---|---|---|
| a session | `vendor/zenoh-pico/src/api/api.c` @ `_z_session_t *s = (_z_session_t *)z_malloc(sizeof(_z_session_t));` | `sizeof(_z_session_t)`, its tables' heads in it |
| a row of a list table (subscribers, queryables, pending queries) | `vendor/zenoh-pico/src/collections/list.c` @ `static _z_slist_t *_z_slist_new_empty(size_t value_size) {` | 8 + the value |
| the subscriber behind that row | `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_t out = _z_subscription_rc_new_from_val(s);` | `sizeof(_z_subscription_t)`, and 16 for its two counts |
| those counts | `vendor/zenoh-pico/src/collections/refcount.c` @ `*cnt = z_malloc(sizeof(_z_inner_rc_t));` | 16 |
| a local token | `vendor/zenoh-pico/include/zenoh-pico/collections/intmap.h` @ `size_t *key = (size_t *)z_malloc(sizeof(size_t));` | 8 for its key, and the map's entry |

This cell is therefore not one wz wins against zenoh-pico in bytes held with few entities: a
session that declares one subscriber holds the room of every subscriber its build admits. It is
what the ruling chooses instead: the memory of a session is a fact of the build, a full heap refuses
at the open and nowhere after, and one engine has one storage form.

## 4. The bodies it deletes (step 2)

Step 1 stopped the default build from naming them; step 2 deleted them.

- `TablePolicy::OnUse`, `LinkSupply::OnUse` and the cfg `wz_on_use` with every arm it selects:
  `engine/open/on_use.rs`, `engine/registry/counted.rs`, `held_memory::taken_on_use`,
  `OnUsePlaces`, `OnUseRows`, `LinkRooms::make`, the arena plan's arm that counts rows and lays none,
  and the engine's `OnceRows` tables of faces and rooms.
- `link_cells::OnHeap`, `sync::LinksOnHeap`, `link_storage::HeapBuffers` with the heap arms of the
  link records (section 4 of `docs/size/steps/listener-face-at-open.md` lists them, line by line).
- In `wz-session-core`: `HeapBytes`, `HeapKey`, `KeyBudget`,
  `BudgetKeys`, `CountedIdMap`, `CountedSeq`, `OnUseTable`, `PagedRows`, `RequesterRows`,
  `HeapGates` and the `counted` and `count_to` constructors of the tables. A kept publish, a
  member's row and a hold have one form each, lent or laid inline.
- In `wz-capi-pico`: the feature, its arms, and the allocator's arm of `PRESET_MEMORY` where only
  the on-use form chose it.
- The axis itself: an axis of one option is refused by the declaration's own check, so
  `table-memory` goes whole, with its lines in the defconfigs and in the nine profiles.
- The test files `tests/on_use.rs` and `tests/on_use_listen.rs` of `wz-capi-coop`, the legs that
  ran the form alone and the two size cases. A leg that ran a feature set no other leg runs stays,
  without the form.
- The mode of `no_heap_ratchet_gate` that refused a release profile resolved to the form
  (`--release-form`): no profile can state it.

Three things had another user:

| item | its other user | what step 2 did |
|---|---|---|
| `page_of`, `page_shift`, `page_size`, `locate_row` | `slot_map::Chunked`, the growable policy's pages | they moved beside `Chunked` |
| `bounded::OnUse` and its column `on_use::FirstUse` | `wz-runtime-tokio` (`QueryFinals`) and the chains that grow (`ChainGrowth for GrowingTable`, `grow-with-peers`) | they stay, as a sequence of a stated count and no table form (below) |
| `on_use::Block` | `wz-runtime-tokio/src/loop_peers.rs` | `wz_session_core::peer_planner` re-exports `wz_heap::Block`, which its `try_boxed` returns |

`grow-with-peers` is not `tables-on-use`: `wz-capi-c` and `wz-zenoh` name it so that what remote
peers add may pass the rows the build fixes, on the allocator, after the open. It is outside this
replacement. `bounded::OnUse` stays while those two crates name it, for `ChainGrowth for
GrowingTable`, `ChainStore for OnUse`, `HeapChains`, `OwnSessionChains` and
`chain_staging::OwnStaging`: whether a chain with no limit of size may take memory after the open is
the owner's answer to give, and the step `ALLOC-grown-chains` of the register deletes the bodies or is
withdrawn by it.

## 5. The target

- **The images**: nostd, api and ship 0 B at both steps, since none names the form. pdef under 0 B
  of text at step 1. The two readings there are of what the on-use form costs in code are of a
  client: 207,452 B on use against 201,996 B at the open (`docs/design/like-for-like-size-path.md`),
  and 3,702 B more on use at its first reading. Step 2
  deletes what no shipped image linked any more: 0 B in all four.
- **Static RAM** (data and bss): 0 B in all four images on a host, where the block is the system's
  pages and not static storage.
- **The memory of an open**: it grows in pdef, by design. Section 6 states it.

## 6. What an open takes, before and after

Read by two tests on a 64-bit Linux host. The heap is `crates/wz-capi-pico/tests/open_heap.rs`'s: a
listening peer and the client that dials it in one process, each then declaring one key expression,
subscriber, publisher, queryable, querier, token and liveliness subscriber. The block is what
`the_record_states_the_block_the_door_plans` prints. On a host it is fresh pages of the system and
not heap, so the reading of the heap does not see it.

pdef, before step 1 (2da905d33dd) and after it (f601a89a151):

| phase | heap before, B | heap after, B |
|---|---:|---:|
| the peer's open | 6,448 | 88 |
| one of each on the peer | 7,942 | 0 |
| the client's open, and the face the peer took for it | 21,074 | 88 |
| the client's read task, and what each side was told | 1,732 | 0 |
| one of each on the client, and what the peer was told | 9,674 | 0 |
| the two sessions | 46,870 | 176 |

The block of an open, taken by no session of pdef before step 1:

| image | dialler, B | listener, B | before step 1 |
|---|---:|---:|---|
| pdef | 140,576 | 241,552 | none: the heap above |
| nostd | 100,816 | it takes no listener | the same |
| api and ship, read with their profile's features and limits | 2,855,120 | 3,260,160 | the same |

So the two sessions of pdef reserve 382,128 B where they took 46,870 B: 8.2 times as much. It is
address space on a host, where a page never written is not resident; what is resident is the RAM
reading of the coordinator and is not in this note. On a target with no such pages it would be RAM,
and no image of one takes the default (section 1). The api and ship figures are of the Linux layout;
their images are Windows'.

The counts of the build's limits that make it, from the rows `tests/system/files/region_pages.rs` prints with
`session-memory` (which adds 224 B to each block):

| rows | limit | listener, B | dialler, B |
|---|---|---:|---:|
| 11 faces, and 1 of a dialler | `MAX_FACES` | 51,744 | 4,704 |
| 232 subscribers, queryables, tokens and listeners | `MAX_SUBSCRIPTIONS` and the five counts beside it | 40,832 | 40,832 |
| what peers declared | `SESSION_MAX_REMOTE_DECLS` | 27,120 | 2,928 |
| 11 transmit slots, and 1 | `MAX_FACES + MAX_ACCEPT_PENDING` | 22,528 | 2,048 |
| 132 write filters | `MAX_PUBLISHERS + MAX_QUERIERS + MAX_MATCHING_LISTENERS` | 19,008 | 19,008 |
| 332 declared key expressions | `MAX_DECLARED_KEYEXPRS` | 15,936 | 15,936 |
| 3 reassembly buffers, and 2 | `REASSEMBLY_CHAINS` | 12,288 | 8,192 |
| the session's keys | `KEY_ARENA_BYTES` | 11,984 | 11,984 |
| 8 held replies | `MAX_PENDING_REPLIES` | 11,456 | 11,456 |

### 6.1 The pages a session writes, and why there are more of them

Resident memory grew at step 1, so step 1 does not land with the block laid as it is. The
measurement session read private anonymous memory, KiB, the median of five, base 28cedd45878:

| | open, before | open, after | declared, before | declared, after |
|---|---:|---:|---:|---:|
| listener | 152 | 164 | 176 | 216 |
| dialler | 160 | 172 | 176 | 196 |

`the_pages_an_open_and_each_entity_write_measured` (`crates/wz-capi-pico/tests/system/files/region_pages.rs`)
reads the pages of the block: pdef, release, one run of each form, the listener with no face yet,
then two key expressions, two subscribers and two publishers on each session.

| pages of the block | before | after | bytes written, after |
|---|---:|---:|---:|
| listener, open | 2 | 7 | 1,312 |
| listener, declared | 2 | 12 | 1,788 |
| dialler, open | 3 | 7 | 2,337 |
| dialler, declared | 4 | 12 | 2,699 |

Before, what the block does not hold lies on heap pages shared with the rest of the process, so
its cost is not in this table. The listener's ten pages more are the 40 KiB of the reading above;
the dialler's eight are 32 KiB, 12 of them given back by heap pages it no longer writes. The pages:

| page | what is written there | listener, B | dialler, B | breaks |
|---|---|---:|---:|---|
| 0 | the image's count, the key space's state, the first keys' text | 165 | 165 | 2 |
| 2, 3 | the registry, the state's places, the heads of the application's tables | 820 | 853 | 2 |
| 6 | declared keys: the end of page 6 holds both columns' first entries | 113 | 113 | 4 |
| 9 | entities, the metadata column | 2 | 2 | 4 |
| 10 | entities, the rows column | 105 | 104 | 4 |
| 19 | write filters, the metadata column | 2 | 2 | 4 |
| 20 | write filters, the rows column | 110 | 110 | 4 |
| 28 to the end | the arena rows the open writes: 28, 36, 37, 49, and 28 to 31 | 471 | 1,350 | 1 |

What each page breaks, by the principles of `docs/size/steps/listener-face-at-open.md` 8.11 to 8.13:

1. *The rows an open writes lie at the head.* Broken: the application's rows, pages 6 to 27, which
   no open writes, stand between the state and the arena's rows.
2. *Bodies no open writes lie after them.* Broken: the key space's blocks, 11,984 B, stand between
   its state and the registry.
3. *A laying writes no link per place.* Held: a table's slots and the pools' chunks past the first
   untouched one are read as free from zero, and no page above is of a list laid at the open.
4. *The first rows of the tables lie together.* No step of that note has it as a rule of all
   tables. Broken: a table is two columns apart, and the next table starts past the whole room of
   the last, so 332 bytes of first entries take five pages.

A declaration writes the key's text, its table's metadata and its row; a publisher's is the write
filters' table, and a subscriber's, a queryable's, a token's or a listener's the entities'.

### 6.2 The layout, and the forms of a table's columns compared

Counted for pdef with `AO-head` in the tree, from the rows `tests/system/files/region_pages.rs` prints: plans, not
measurements. The image head is 12,832 B. The open writes its first 3,936 and nothing of the rest,
arrays the state and the engine hold inline, so it writes page 0 alone. The head ends 544 B into
page 3, and what is laid right after it has the 3,552 B left of that page.

**For every form**: the arena rows the open writes come right after the head, the application's
rows after them (`AO-block-rows`, which this lane builds; section 6.3 is its reading). A listener's
are 1,704 B (records, rooms, runtime, texts, pool directory, waits, port rows), so its open writes 2
pages and page 3 keeps about 1.8 KB. A dialler's are 3,232 B, and its face's row and its link's two
buffers take 2 pages more.

A declaration writes seven places: the metadata column and the rows column of the declared keys, of
the entities and of the write filters, and the keys' text. The metadata columns are 2,656, 1,856 and
1,056 B; the rows columns 13,280, 38,976 and 17,952; the keys' blocks 11,984. A page holds the
start of any number of columns shorter than it in all, and then of one more.

| form | how the seven places fall | pages, listener declared | dialler declared |
|---|---|---:|---:|
| (a) two columns meet, one growing down and one up | the text on page 3; the entities' rows down against the three metadata columns up; the keys' rows down against the filters' up | 4 | 6 |
| (b) the metadata in the row | one of the four arrays on page 3, a page for each of the other three | 5 | 7 |
| (a) and (b) | the text on page 3; the entities against the filters; the keys | 4 | 6 |
| the rows in pages (`slot_map::Paged`) | the first rows on page 3; the metadata, still one run each, on the next with the text | 3 | 5 |
| (c): (b), and the first rows of each table apart from its rest | the first rows of the three and the text on page 3 | 2 | 4 |

Against the reading of 6.1, KiB over the base, a page being 4:

| form | listener, open | listener, declared | dialler, open | dialler, declared |
|---|---:|---:|---:|---:|
| (a), or (a) and (b) | -8 | +8 | 0 | -4 |
| (b) | -8 | +12 | 0 | 0 |
| `Paged` | -8 | +4 | 0 | -8 |
| (c) | -8 | 0 | 0 | -12 |

**What each costs a lookup.** `SpanCols::find` reads two spans off the set's handle, the metadata of
the slot, and answers `rows + i * stride`.

- (a): no load more; the rows' place is `rows - (i + 1) * stride`. The metadata columns are read as
  slices, so one of them cannot grow down.
- (b): a load of a span and an addition less, as one address serves both. Every body that takes the
  metadata as a slice is written again. A walk steps by the row's stride and not by 8 B; it passes
  the slots a table has made and no others, so it reads a line more for each free slot among them.
- `Paged`: a load more, of the page's place, on every row found.
- (c): `rows + i * stride`, and past the first rows a constant gap more. The gap lies in the span
  word (b) frees, beside the one already read, so it is a compare and a select and no load. Whether
  (b)'s saving pays for the two is to be measured.

Not counted above: a listener's open also writes inside the first face's row, the dial role's place
(106 B on page 37 of the reading of 6.1), which is 4,704 B long. While it does, every figure of the
listener may be a page, 4 KiB, higher in every form.

With that page gone, (c) alone holds the listener to its base, and with no page to spare: a page 3
whose first rows pass 1.8 KB writes one page more. (c) is the form to build, on one table first,
the entities'; it goes on to the others where the instructions of a receive, a put and a declare and
the four images' bytes come to no more than before. `Paged` is not built.

### 6.3 What the block's order gives, read at `AO-block-rows`

The block after the step, in the order it lies: the image head, the arena's small rows with the
directory of the peers' pools and the pools' heads, the ABI's places, the faces' rows, the links'
buffers, the pools' rows, the keys, and last the application's rows. Every row an open writes lies
in the first five.

The same test, release, pdef with `session-memory`, one run of each: *on use* and *before* at
8bdf1e31312, *after* at a2e872a285a, whose base is a later main. Each session declares, on one key,
a key expression, a subscriber, a publisher, a queryable, a querier and a token; the count is how
many of each.

| pages of the block | listener, before | after | dialler, before | after |
|---|---:|---:|---:|---:|
| open, no face | 7 | 4 | | |
| joined | 9 | 7 | 6 | 5 |
| 1 of each | 18 | 18 | 10 | 12 |
| 2 of each | 18 | 19 | 10 | 12 |
| 4 of each | 19 | 19 | 11 | 12 |
| 8 of each | 20 | 20 | 11 | 14 |

| KiB of anonymous memory the test's process grew by | on use | before | after |
|---|---:|---:|---:|
| listener open | 80 | 96 | 84 |
| listener joined | 132 | 160 | 148 |
| dialler joined | 148 | 168 | 156 |
| 1 of each on both | 176 | 224 | 236 |
| 2 of each | 176 | 224 | 244 |
| 4 of each | 208 | 240 | 248 |
| 8 of each | 224 | 244 | 260 |

The open and the join give back 12 KiB. A declaration gives back nothing and takes 1 to 2 pages
more: a table's two columns lie where its room puts them, and the three tables that took three
pages at the old offsets take four on the listener and six on the dialler at the new. No order of whole tables holds that figure, since
the next count a build states moves it again; what does is the form (c), whose first rows lie at the
head whatever the rooms are. A listener's peers' pools are the same case, their metadata and first
rows on 6 pages, so the form is theirs as well.

The fourth page of a listener's open is the end of the first face's row: the row is 4,640 B and the
dial role's place writes its first 960 and its last 224.

### 6.4 Whether every table in the form (c) comes under the on-use form: an estimate

The measure of the finished replacement is the on-use form's memory, not the memory *before*: that
the tables take their memory at the open is no reason for a process to hold more. In the readings of
6.3 the memory outside the blocks is the grown figure less 4 KiB a page of the two blocks, so what
the on-use form's four figures leave the blocks is a count of pages. An estimate throughout: no
build of it was read.

| reading | on use, KiB | outside the blocks now, KiB | pages both blocks may hold | they hold now |
|---|---:|---:|---:|---:|
| listener open | 80 | 68 | 3 | 4 |
| listener joined | 132 | 100 | 8 | 12 |
| dialler joined | 148 | 108 | 10 | 12 |
| 1 of each on both | 176 | 116 | 15 | 30 |

What takes pages off, and what each figure comes to with it and all above it, KiB:

| step | pages it takes off | listener open | listener joined | dialler joined | 1 of each |
|---|---|---:|---:|---:|---:|
| now | | 84 | 148 | 156 | 236 |
| the write filters' verdicts and the prepared puts' marks not written at the open (page 1, below) | page 1 of each block | 80 | 140 | 148 | 228 |
| the face's row in the order its place is made and its link placed | page 4 of a listener with no face | 76 | 140 | 148 | 228 |
| the form (c) in the application's three tables, the peers' pools and the keys' first block | 9 of a listener, 6 of a dialler, all first rows on one page of each | 76 | 140 | 148 | 168 |
| a face's link's two buffers beside its row | pages 16 and 17 of a listener, onto the row's last page and the next | 76 | 132 | 140 | 160 |
| on use | | 80 | 132 | 148 | 176 |

A build of the first step read the same 84, 144, 156 and 232: page 1 was still written, with zeros
alone. The step had left the tables as the image was taken, and the first let-go of a session, which
publishes the verdicts, cleared the prepared puts' marks and laid the words' marks anew over sets
that held no place. A mark is stored since where that changes it, and nowhere else.

Page 1 of the block is the end of the engine's value: the words of the write filters' verdicts
(`FilterVerdicts`, 528 B for the 132 filters of the build) from byte 3,680, which the open wrote
with zeros over the zeros the image was taken with, so the reading of the bytes written does not
show them; then the marks of those words, the engine's lock and conditions, its flags and its zid
to byte 4,272; then the prepared puts (`HeldPuts`, 8,448 B), whose marks the open wrote with zeros
too. The step lays the engine's fields before the two tables, ends them on page 0, and leaves the
tables as the image was taken.

Page 4 of a listener with no face is the end of the dial role's row: the compiler laid the rooms a
link is placed in between the parts the making writes, so a row with no link was written at both
ends. The step states the order: the parts first, those each message reads before the rest, the
read slot last of them, and then the rooms.

So the form (c) in every table does not bring the four under by itself. Three readings come under with
the first three steps; the listener joined does not until the fourth, and comes out equal, with no
page to spare. What stands in its way is no table's row: a listener lays its links' receive buffers
and transmit slots after the rows of all its faces (byte 65,881 and byte 70,000 of the block), so
its first link writes 48 B on two pages of their own, where a dialler's lie right after its one row.
Laid in the block of its face, one stride for the row and its two buffers, a link's buffers lie by
the row whichever face it is. That is the ground of `AO-link-page`, which this replacement needs in
that form.

### 6.5 The measure is the release form against main

6.4 reads the test's process, with both sessions in it. What decides is one session in a process of
its own, over the library as it is released: private anonymous memory, KiB, the median of five, and
in brackets what it grew by since the process started.

| reading | main bd712704361 | a6e2a7ef28c |
|---|---:|---:|
| listener, open | 152 (+36) | 152 (+36) |
| listener, joined | 164 (+48) | 164 (+48) |
| listener, one of each of six kinds | 176 (+60) | 208 (+92) |
| dialler, open | 160 (+40) | 160 (+44) |
| dialler, one of each | 176 (+56) | 184 (+68) |

The replacement is finished when every line is at or under main's. Whether a line wins against the
reference is judged by the measurement session, whose numbers stay out of this file.

What lies outside the block, by the pages this test reads: the read task's stack, its thread's own
data at its top, 2 pages of a listener and 3 of a dialler; the process's object pools, 1 page; and
2 pages this test does not name, of the heap, the main thread's stack or the library's data. That is
20 KiB for a listener and 24 for a dialler, and with the block's 4, 7 and 5 pages it comes to the
36, 48 and 44 read. The deepest byte a dialler's read task writes lies 8,935 B under its stack's top,
743 B past two pages; a listener's lies 6,440 B under.

The listener's declared line, tip by tip (within 4 KiB from one reading to the next): 180 at
8a91d32cad9, 220 at 8bdf1e31312, 212 at dddfc51ea18, 208 at a6e2a7ef28c.

What each step comes to in this form, an estimate in KiB grown, the pages outside the block held as
they are; only the first and the last line were read:

| step | listener open | joined | declared | dialler open | declared |
|---|---:|---:|---:|---:|---:|
| a6e2a7ef28c, read | 36 | 48 | 92 | 44 | 68 |
| the engine's page 1, the face row's order | 28 | 44 | 88 | 40 | 64 |
| the first rows of every table on one page, the pools' on another | 28 | 44 | 48 | 40 | 44 |
| a face's row and its link's buffers one block | 28 | 36 | 40 | 36 | 40 |

The first three steps in the test's process of 6.3, KiB grown, read:

| reading | on use | a6e2a7ef28c | page 1, the face row | a slot's mark before its row | the first rows on one page |
|---|---:|---:|---:|---:|---:|
| listener open | 80 | 84 | 80 | 80 | 80 |
| listener joined | 132 | 148 | 144 | 136 | 136 |
| dialler joined | 148 | 156 | 156 | 148 | 136 |
| 1 of each on both | 176 | 236 | 224 | 200 | 152 |
| 2 of each | 176 | 244 | 232 | 208 | 156 |
| 4 of each | 208 | 248 | 232 | 216 | 184 |
| 8 of each | 224 | 260 | 248 | 228 | 196 |

Every line is at or under the on-use form's but the listener joined, 4 KiB over: its first link's
receive buffers and transmit slots, a page each, which `AO-link-page` lays by the face's row.

The pages of its session's block a declaration writes beside those the join wrote:

| of each kind | listener, mark first | listener, one page | dialler, mark first | dialler, one page |
|---:|---:|---:|---:|---:|
| 1 | 8 | 1 | 4 | 1 |
| 2 | 8 | 1 | 5 | 1 |
| 4 | 9 | 4 | 6 | 5 |
| 8 | 10 | 5 | 7 | 6 |

At that tip the page was a run of whole rounds, a round being the slots one declaration of each kind
takes of the session's tables, and the build's plan laid as many rounds as a page holds, two here. So the
third entity of a kind was the first to write its table's own pages, and the step between two and
four is all of them at once. The keys' blocks started where the run ended, on the same page. 6.6
states the form that takes the run's place, and why.

The peers' pools had rounds of their own, a row of each pool a declaration of each kind takes, and
the plan laid as many as half a page holds with the pools' directory, eight here. They lay between
the faces' rows and the links' first receive buffer. A peer that declares has written that buffer,
so the page is one the link takes anyway. Two other places were tried and read:

- In the tables' run, a round of both together: two rounds fit, and a listener's third declaration
  then opened a page in each of four pools, 204 and 216 at 4 and 8 of each.
- Behind the pools' directory, in the head: the faces' rows after it moved by the rounds' 1,216 B,
  and the row of a listener's first link reached one page more, 144 at the join.

Where main's listener (bd712704361, the tables on use) grew from its start to the declaration, by the
mapping, KiB:

| place | main | what it is |
|---|---:|---|
| the heap | 12 | the process's own |
| a malloc arena | 16 | not taken apart yet |
| the read task's stack | 12 | |
| a mapping of 16 KiB | 8 | not tied to one caller; the two small reservations below are the size of it |
| a mapping of 332 KiB | 4 | the process's object pools |

Three reservations an open of that main makes by the page: the object pools (331 KiB, `process_pool.rs`, of which
the open writes 476 B on the first page), the place of an engine's row (4 KiB, `GrownPlaces::take` in
`reach.rs`, read off the code alone) and the image of the on-use form (11 KiB, `image::take`), which
the at-open form does not make. The two that stay are not made one: the pools are the process's and
an engine's place a session's, so either would hold the other's memory. What may still come off, each
after the tables and in a commit of its own, kept only if no image's static RAM grows:

- An engine's first row in a static place, or on the heap the session's block comes from. The heap
  takes the mapping away and is an allocation at the open; the static place moves a page into the
  library's data, a cell this library already loses, and leaves the second session's path standing.
- The pools' head, by the same two ways.
- The twin form: the plans, the published replies and the answers owed of the engine, 12,056 B, laid
  behind with the prepared puts. Not measured in the twin form.

One table in the form (c) leaves a declaration over main, so the tables land together. A dialler's
open is left one page over, with two ways to it: the endpoints' texts (2,240 B) and the peers' row
directory (672 B), of which the open writes little, laid after the face's block, so the row and its
buffers end a page sooner; and the 743 B of its read task's stack.

### 6.6 The slots beside one another, in place of a run of first rows

The run costs instructions. A slot found has two places it may lie, so every find and every step of
a walk compares its index with the run's length. Instructions at 5ebcac02bfa over main 4b5e47a8740,
each a total over the measured run of its call, for the run's two sessions, of which s1 asks and s2
answers:

| call | s1 | s2 |
|---|---:|---:|
| the queries | +568 | +8 |
| the declarations | +618 | +1,240 |
| the open | +314 | +307 |
| the close | +437 | +484 |
| a put of 8 B | -8 | +6 |

The form that takes its place has no comparison. Every slot lies at `first + index * step`, in every
build; `step` is written beside the table's span by the open:

- *Beside one another* (the build whose block is the system's pages): the session's tables, and the
  four peers' pools, share one step, the sum of their slots rounded to 16, and each starts at its
  own place in it. The slots lie down from the end, so `step` is below zero. The keys' blocks lie up
  from where the tables end, and the pools end where the links' receive buffers start.
- *Apart* (every other build, the static images among them): `step` is the table's own slot, and the
  bytes and the order are what they were.

A table's columns keep the 12 bytes they have on main: the first slot's offset, the step, and the
room and the count of slots in 16 bits each, the room at most the 65,535 slots a handle can name.

What it asks for and does not write. The shared step makes every table as long as the longest, so
the open's one request is larger than main's by 46,400 B at the build's limits, and by up to 4,080 B
that bring the tables' end to its place in a page. The pools' shared step adds bytes of its own to
the arena, not summed here yet. They are bytes of the reservation alone: the open writes none of
those past the arena, even over a memory that is not said zero
(`the_applications_rows_lie_last_and_the_open_writes_none_of_them`), and the memory report states
these in a row of their own, `places between tables`. A build with `commit-rows` commits the
shared column from its end, a chunk at a time and once for all its tables.

The keys' blocks are no row of the plan. They lie past the arena with the application's rows, and
their bytes are the limit's alone, so the open reads the limit where it takes the block and its plan
puts nothing for them. Main's plan puts a row of them since 1402835f16b, twice in the measured
open's run, which reads +75 instructions of the open over the commit before it.

Estimates, before any reading of this form; the readings go beside them:

| | main | 5ebcac02bfa | this form, estimated |
|---|---:|---:|---:|
| a slot found, instructions | 24 | 25 | 20 |
| a walk's step | 15 | 18 | 10 |
| a slot let go of, over main | | +15 | 0 |
| s1's queries, over main | | +568 | -270 |
| s2's declarations, over main | | +1,240 | -180 |
| the open, the keys' row alone, over main | | 0 | -75 |
| pages of the block a listener's 1, 2, 4, 8 of each kind write | | 1, 1, 4, 5 | 1, 1, 2, 3 |

The first query may write one page more on one side, where the pools and the receive buffer it
reads into no longer share the page they shared.

Read at 0dc31cc054b over main 4b5e47a8740 by the measurement session, the release form, instructions
in total over the measured run of each call. The rows of the table above that no reading below names
stay estimates, and the images are not measured yet at this tip:

| | s1 | s2 |
|---|---:|---:|
| the open's call | 68,685 to 68,555 | 66,090 to 65,808 |
| the links | -184 | -148 |
| the queries of the one that asks | -85 | |
| the declarations of the other | | -135 |
| the relink | | 3,485,129 to 3,485,969 (+840) |
| the stack at its deepest, bytes | 6,440, unchanged | 9,176, unchanged |

A put reads -1 and a receive 0, and the heap's top does not move. The queries came to -85 where -270
was estimated, the declarations to -135 where -180 was, the open to -130 and -282 where the keys' row
alone was -75.

Read by function, the +840 is two counts of a wake: `publish_verdicts_at` +2,079 over some 2,027 calls
and `look` -1,005 over 1,008. The first is one register moved before the comparison that returns: the
walk of the filters behind that comparison was compiled into the same body, and its registers are
saved by every call. The walk is a body of its own since, so a hold that moved no verdict pays for
the comparison alone. At 695746e123d over main 399f0a003b8 the relink reads -145, the queries -93 and
the declarations -109, before that change.

Private memory of a session, unnamed pages and the heap, KiB, five runs alike:

| | main | this form |
|---|---:|---:|
| each session more, bare | 76 | 68 |
| each session more, one subscriber on it | 96 | 76 |
| so a subscriber's share | 20 | 8 |
| the first session, bare | 136 | 128 |
| the first session, one subscriber on it | 156 | 136 |

What a session must come to is 6.8's: 26 KiB more a session and 32 with a subscriber on it. The 36 KiB
of the table of 6.5, a dialler's open after `AO-link-page`, was an estimate of a process of one
session, not a reading of these lines, and is no target any more.

### 6.7 What the steps after this layout keep to

`AO-engine-tail` moves the rows of the engine's tables off the fields the open writes, and
`AO-image-hot` joins the state's written bytes and the engine's in one run (section 8.15 of
`docs/size/steps/listener-face-at-open.md`). Both lay rows in the block this note lays out, whose
layout has one body, so each is read against four conditions before it lands:

1. *A place of its own.* The periodic jobs' rows are the state's, not the application's half's, and
   are no line of its description. In the build whose tables lie beside one another a line there
   widens the step every table shares: each declaration writes further apart, and the request grows
   by the jobs' slot at every place of the longest table. They lie apart, before the application's
   rows. Where those rows end and the keys start does not move: a session's first declaration writes
   one page, and it is that one.
2. *One sum.* What the open takes past its arena is `past_arena`'s alone, which the open and the
   layout of a static block both read, so a place added there is added in it. The place has a row of
   its own in the memory report, as `places between tables` counts the application's lines and no
   other. With `commit-rows` the place is committed at the open, whose walk knows the application's
   lines alone.
3. *The report counts what no plan does.* A report that lays the plan again in place of the copied
   rows reads two things beside it: the keys' bytes, the limit's (`key_arena_bytes`), and, where the
   memory gives each link of a program's transport its own queues, the queues apart and the table
   left in the arena without them.
4. *The head's length is read, not written down.* A step that changes it moves where in a page the
   arena starts, and with that the pages a face's row and its link's buffers cross. `AO-link-page`
   derives its places from the head, and the pages are read again after `AO-image-hot`.

### 6.8 One more session in 26 KiB, and in 32 with a subscriber

The targets are private memory a session adds, set on 2026-12-24: 26 KiB bare and 32 with one
subscriber, where this form reads 68 and 76 (6.6). Where the 68 lie is read from the second session
of `a_listening_sessions_resident_pages_measured` at 695746e123d, a dialler joined, release, in the
form with the comparison's features and limits. It holds 18 pages, 72 KiB, one page over the
measurement session's 17; which page that harness does not hold is not known.

The bytes are those of the runs that are not zero, two runs under 16 B apart joined. A field written
with zeros takes its page and is in no byte count, so a page's rounding is at most what is stated.

| place | pages | KiB | bytes | rounding, B | what is written there |
|---|---|---:|---:|---:|---|
| the state | 0-1 | 8 | 380 | 7,812 | the heads of its tables, up to byte 6,670 |
| the engine | 8-13 | 24 | 3,591 | 20,985 | its fields, between the rows of tables no one has used |
| the open's rows | 15-16 | 8 | 1,618 | 6,574 | the records, the runtime state, the texts, the peers' directory, the places |
| the face's row | 25-27 | 12 | 2,390 | 9,863 | the row's fields, over 8,272 B of it |
| the receive buffer | 27 | with the row's | 35 | | a message's front |
| the transmit slot | 28 | 4 | 42 | 4,054 | a message's front |
| the faces' claims and admission | 250 | 4 | 28 | 4,068 | two rows past 600,000 B of reassembly |
| the read task's stack | 3 pages | 12 | 2,093 | 10,195 | its frames, and the thread's own data at the top |
| all | 18 | 72 | 10,177 | 63,551 | |

A table's rows take none of it: a bare session writes no page of them. So 62 of the 72 KiB are
rounding, and no table made smaller takes a page off. What takes them off is that what the open
writes lies in one run.

**What must be gone for 26.** 26 KiB are 6 pages and a half, so 6:

| part | pages now | pages left | what must be gone |
|---|---:|---:|---|
| the read task's stack | 3 | 2 | its frames past two pages (`AO-rx-stack`); the thread's data at the top keeps the second |
| the run the open writes: the state, the engine, the open's rows, the face's row | 13 | 3 | every row not yet used that stands between two fields the open writes |
| the receive buffer and the transmit slot | 1, and a share of the row's last | 1 | the end of one page as the place both start in (`AO-link-page`) |
| the claims and admission | 1 | 0 | their place past the reassembly: they join the run |
| all | 18 | 6, 24 KiB | |

Three pages are 12,288 B. The run's parts, as they stand after the steps already designed, are 6,670
of the state, about 4,110 of the engine, 2,850 of the open's rows and 8,270 of the face's row: 21,900,
six pages. That form comes to 9 pages, 36 KiB, and is refused. Two parts are over: the state writes 380 B
over 6,670 and the face's row 2,390 over 8,270. So the structure is one rule for every part and not
for the engine alone: *a part that lies in the block is parted into its head, which the open writes,
and its rows, which their first user writes; the heads lie in one run and the rows after them.* The
run's budget:

| part | bytes at most | by |
|---|---:|---|
| the state's heads | 1,300 | `AO-image-hot`, with its arrays past the run |
| the engine's fields | 4,200 | `AO-engine-tail` |
| the open's rows, the claims and the admission among them | 2,900 | `AO-block-rows`, landed with this form; the two rows join it by `AO-link-page` |
| the face's row, the first of them | 3,800 | `AO-face-head`, a step of this replacement |
| all | 12,200 | |

88 B are to spare inside the three pages, and the place that yields more is named: *the page the
receive buffer and the transmit slot start in*. The two starts lie 2,080 B apart, and a handshake
message, the longest either writes at an open, takes some 300 B more, an estimate until its bound is
read. So about 1,700 B of that page lie ahead of the two, and `AO-link-page` lays the buffers right
behind the face's row: a run that passes its third page ends there and takes no page. Neither page
of the stack yields one, as its deepest path fills both, and no other page of a bare session does.

The budget is held where the block is laid out, by an assertion the build evaluates, and by no table:
each step brings the assertion of its part with it, as before the step its part is over. The open's
rows are `AO-link-page`'s: 2,976 B, the claims and the admission's rows among them, 320 of them the
runtime's, which the build's own limits size, so the assertion is on the 2,656 beside it
(`OPEN_ROWS_MOST`), the bytes the build itself stated. That is 76 B over the share above, taken from
the 88: 12 are to spare.

What the face's row is to be laid behind stands in the way until this step too: 38,096 B of the
program's objects (the advanced publishers', subscribers' and caches' places, written by their first
user) lie between the places the open writes and the first face's row. They go behind the buffers. What the face's
row writes with zeros is not read yet and is the first task of `AO-face-head`; past 3,800 B, the
places of the program's objects (808 B) are the next to leave the run.

**What must be gone for 32.** Read at e1337a9d137, a subscriber on the second session takes two pages
of the block: the one its row and key lie in, 507 B from first to last, and one of the state for a
single byte, at 11,984 of the block, past every field the open writes. It writes a few of the
engine's rows too, on pages the open holds today. So the place that yields a page here is named as
well: *the page of the first declaration*, of which about 3,500 B are free. The byte joins the
state's heads (`AO-image-hot`), and the engine's rows a first declaration writes, once
`AO-engine-tail` has taken them off the run, lie on that page and not on one of their own. Then a
subscriber takes one page, 28 KiB of the 32, and the fourth is the margin.

**The pages by who writes them first.** The measurement session read the 17 pages an added session
takes at 17b10ac82a9 by the call that first writes each. The last column is an estimate but for the
row of `AO-link-page`, which is read below:

| first written by | pages | what lies there | step | pages left |
|---|---:|---|---|---:|
| `place_session` | 4 | the engine | `AO-engine-tail` | |
| `take_block`, `place_head`, `session_links`, `engine_of`, `cells_record` | 5, one each | the state, the engine and the open's rows | `AO-image-hot`, `AO-engine-tail` | |
| `PeerRow::init_at` | 2 | the face's row | `AO-face-head` | the three rows together 3 |
| `take_place`, twice, and `open_dial_role` | 3, one each | the receive buffer, the transmit slot, the admission's row | `AO-link-page` | 1 |
| `pthread_create`, and two of no chain | 3 | the read task's stack; that the two are its frames is inferred, not read | `AO-rx-stack` | 2 |
| all | 17 | | | 6 |

So of the nine that one call each writes, `AO-link-page` gathers three into one, five join the run and
one is the stack's. `AO-process-page` gathers none of them: its pages are the first session's alone
(6.9). The block has 14 of the 17, where this repository's test reads 15; the one more lies in the
run or the face's row, and which it is stays open.

**Read at e357eb8da29, `AO-link-page` built.** A second session, bare, holds 13 pages of its block
where it held 15 at e1337a9d137, and 16 with its stack where it held 18: 64 KiB. With a subscriber it
holds 15 where it held 17. The claims and the admission's rows have no page of their own, and the
face's row starts on the page the open's rows end on. A third page was estimated to go and did not:
the face's row ends 1,670 B into a page, where the two fronts do not fit by the widest handshake
message, so the buffers start the next. The messages of this session, 47 B of the two, would have
fit; the place is judged by the widest one and not by them. Once `AO-face-head` has moved the row's
end the place is judged again, and that reading is a condition of the finished replacement: the bare
session's 24 KiB count one page for the two buffers and no page for a row that ends past the run.

**Read with `AO-face-front` built.** A face's making writes the front of its row alone, 2,506 of its
7,576 bytes with a listener and its groups, and leaves what a dial or a link puts in it later. No page
goes with it: over the same scene a joined dialler holds 12 pages of its block before the step and
after it, and its listener 16. Each part of the arena answers now who writes it first
(`ArenaPart::run`), and the plan takes the section a row lies in from that answer. Read off a dialling
session of 1,000 faces, over memory said zero, the open leaves every row zero that says its first user
writes it. Two rows ahead of them are long for what the open writes of them, the waits of a read, 6
bytes not zero of 24,048, and the faces' claims, none of 32,032: they are the links' one table's.

Every figure of this section not said to be read is an estimate. Nothing here allocates
past the open: each place is in the open's one block. The order is `AO-link-page`, `AO-engine-tail`,
`AO-image-hot`, `AO-face-head`, with `AO-rx-stack` apart from them, and the pages are read after each.

### 6.9 The first session, and what a process makes once

The first session may take 64 KiB bare and 72 with a subscriber, where main reads 128 and 148 and
this form 120 and 128. One session more takes 68 of the 120, so 52 KiB are the process's and made
once; main's are 52 as well, and the target leaves 38. They are what no step above touches: with one
session at the 24 KiB of 6.8 the first would stand at 76.

| made once | KiB | bytes written | what takes it off |
|---|---:|---:|---|
| the object pools' region: its head, the first free block's page and one byte at its end | 12 | 600 | the three on one page: 8 KiB |
| the place of an engine's row, a mapping of its own | 4 | not read | on the pools' page, or in the session's block: 4 KiB |
| the C library's and the loader's own data, before `main` or at a thread's first start | 36 | | none: no code of this repository |
| the heap's first page under a wake of the links' waits, and one under the C library's output | 8 | | the first is read before it is judged; the second is the program's |
| all | 60 | | 12 KiB, so 48 |

The measurement session's reading by place at 17b10ac82a9 has 32 pages for the first session and 17
for one more, so 15 pages are the process's. Two of the 32 are the heap's, which the 120 and the
target's 64 do not count: 30 pages are the 120. By that count 52 KiB are made once and 40 are left,
and with a session's 24 they are 64: the target met with nothing to spare, which is not won. The
heap's 8 are counted apart, for the target as for this form. The two that are named are one step,
`AO-process-page`: the pools' region starts with one page that holds its head, the head of its
payload's free list, the mark at its end and the first engine's row.

The nine pages of the C library and the loader are taken in any process that starts a thread, so a
margin comes from two places and no other:

- *The process page itself.* What it holds, some 600 B and an engine's row, may lie in the library's
  own static data, on a page the process has written before the first open: 4 KiB. Whether there is
  such a page with the room is not read. `AO-process-page` reads it first, and takes this form if so.
- *A page of the session's six.* The run is held to 12 B under three pages, the buffers' page is the
  fourth and the stack's two are full, so none is named today.

The finished replacement is judged on the first session at 64 and 72 with this margin read or its
absence stated.

### 6.10 The plan laid out when the build is compiled

Read at 673a74dc849, the second session's open in the form of one thread: laying the pools out is
17,576 instructions of the call, and 4,729 of them ask how many bytes a row takes and where it lies.
The reference asks nothing there: its rows have their places when it is compiled, and all its laying
is 9,611.

| what asks | instructions |
|---|---:|
| `Session::from_config`: the plan's walk (`lay_out_judged` 1,803, `put` 722, `put_table` 565, `entity_rows` 313) | 3,731 |
| `table_rows`, the entities' rows counted a second time, for the tables' lend | 378 |
| `abi_rows`, counted a third time, for the places' lend | 350 |
| `lay_peer_pools`, which also writes the pools' heads | 270 |

**The one function.** Where every row lies is one const function's answer, `lay_out_open`, of three
inputs: what the engine's types take (`OpenHolds`, the shape of the links' stack among them), the
numbers of the session's config (`PlanShape`) and the limits the session opens under. A region is
its answer at inputs the build knows, kept as a constant. That form exists and every open of the
four images takes it; a build whose config may state a limit has walked at every open instead,
though most configs state none that a row is counted by. So the step adds no layout. It gives such a
build the regions too, and an open takes one where all three of its inputs are the region's;
otherwise it calls the same function as before. Nothing keeps the answer of the comparison.

**The limits the layout reads.** All of them, by what they count:

| what is counted | limits |
|---|---|
| the links' buffers and the batch they hold | `PICO_UNICAST_BATCH_BYTES`, `RX_POOL_BUFFERS`, `APP_LINK_QUEUE_BYTES`, `UDP_PORT_SLOTS` |
| the messages rejoined, the publishes kept | `PICO_FRAG_MAX_BYTES`, `REASSEMBLY_CHAINS`, `HANDED_LEG_BYTES` |
| the faces and the links in their handshake | `MAX_FACES`, `MAX_ACCEPT_PENDING` |
| the session's own rows | `MAX_SUBSCRIPTIONS`, `MAX_QUERYABLES`, `MAX_HISTORY_QUERYABLES`, `MAX_LOCAL_TOKENS`, `MAX_LIVELINESS_SUBSCRIPTIONS`, `MAX_DECLARED_KEYEXPRS`, `MAX_PUBLISHERS`, `MAX_QUERIERS`, `MAX_MATCHING_LISTENERS`, `MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS`, `MAX_PENDING_REPLIES`, `MAX_PENDING_FINALS`, `MAX_DECL_WATCHES`, `MAX_TRANSPORT_EVENTS_LISTENERS`, `MAX_LINK_EVENTS_LISTENERS`, `MAX_ADVANCED_PUBLISHERS`, `MAX_ADVANCED_SUBSCRIBERS` |
| what the peers write | `MAX_PEER_KEYEXPR_ALIASES`, `MAX_REMOTE_DECLS`, `MAX_INBOUND_SUB_INTERESTS`, and the session's bound of each, `SESSION_MAX_` before the name |
| the keys' blocks, past the arena | `KEY_ARENA_BYTES` |
| no row, held to the build's value | `MAX_DECL_OBSERVERS`, `MAX_REPLY_PAYLOAD_BYTES` |

`PICO_MULTICAST_BATCH_BYTES` is not among them: it reaches the layout as a number of the config's
shape, the largest batch of a group it joins.

*Which fold.* In a build whose config states no limit (no `limit-selection`) every one of them is a
constant, the snapshot holds no byte and the comparison is a constant too: the four images are such.
In a build whose config may state limits every one of them is a session's value. No limit is in
between, so the step needs no list of the folded ones beside the one above.

*What a session varies beside the limits*: its shape, by its kind (dials, listens on a stream or on
`udp/`, joins a group, gossips), and the links' stack its config chose. The build holds a region for
each kind and each stack, and the open names the one of its kind.

**The list is held by a type and not by a table.** The layout is handed no snapshot of the limits.
It is handed `LaidLimits`, a view that has one reader for each limit of the list and none for any
other, and whose comparison with the build's values is made of the same readers by the same macro.
A layout that comes to read a further limit does not compile until the limit is in the list, and one
in the list is compared. So the two ways cannot give two answers: a session is given the region only
where every number its walk would read is the number the region was walked with.

**A region is laid out as the config of its kind.** Where every session of a build opens by a region,
a kind's region holds more than one session of the kind asks, so that any of them fits: text rows for
every endpoint the build dials, a stream's slots, a gossip's rows. Where a session may walk its config
the region is a session's only where the two are laid out from the same, so it is laid out as the
config of its kind that states nothing more: one endpoint dialled, no stream where none is opened,
the dial role a client's. The sessions that walk in such a build are then those of a limit of the list
stated, of more than one endpoint to dial or none but `udp/`, of a second group, of the other value of
`held-publish-drop` or `multicast-declarations`, or over both stacks at once, and in a build that
gossips a peer that listens on nothing. A walk is no refusal and no larger arena: it is what the
session took before.

**The counts are made once.** The counts the lends read (`table_rows`, `abi_rows`, the held queries)
are one value, `CountedRows`: the build's constant beside a region, and otherwise made once, by the
open that walks, before the walk that reads it. Two of the three makings go, and `ArenaPlan::count`
with them.

**The tests.**

- Each limit a session may state is lowered in turn: where the plan of a shape moves, the session is
  given no region. The build's own values are given one.
- Each region of the pico library is what its shape's walk lays out, over each stack, and the config
  the library makes for each kind of session is laid out from what the region of its kind was: a
  client's, one that looks its node up, a listener's on a stream and on `udp/`, one that dials
  beside, a group's member.
- A config that states a limit of the list walks, and one that states another limit takes the region.
  Both open, and hold the arena their limits lay out.
- A config no region is of (two endpoints dialled, a second group) walks and opens as before.

Read once at d2bbbea3856, with a walk that refuses: of the library's 391 tests that open sessions,
listen, join a group or scout, in the features and limits of the DLL's package, none walked but those
of the list above.

**What it takes.** Nothing of a session's memory: the region of a session is the plan its walk would
have made, byte for byte, so no row moves. The regions are the library's constants, in a build whose
config may state limits and on a host with pages alone: an image that reserves its arena of a heap
keeps the walk and holds no region. The four images take the path they took, so 0 is asked of each.

**Where the region is read.** An open by a region asks for it in `assemble_unpublished` itself, and
not in its caller: a build that opens every session by a region names it by a constant there, so its
rows are folded into the open. The two ways are one trait, `OpenGround`, of which an image of the four
holds one form. The counts are lent by part (`LentCounts`): an image keeps the parts whose address a
lend takes, and not the whole of `CountedRows`.

**The frames.** `place_session` holds no plan. `assemble_unpublished` holds neither the plan nor the
counts of a session that walks: both lie in `assemble_walked`, which only such a session enters. Read
in the images at 6000f5b784d against 377c806f10f, in bytes taken below the pushed registers:

| | `assemble_unpublished` | `place_session` |
|---|---:|---:|
| nostd | 344 to 328 | 888 to 888 |
| pdef | 664 to 632 | 1,080 to 1,080 |
| api | 680 to 680 | 1,224 to 1,192 |

None of the three may walk, so none shows what the walk's two values took of a build that may; that
is read in the form that does.

**The pages.** The step moves no row, so the pages a session writes at its open are those it wrote.
What they are and how many they need is the order's to say, and the order is a step of its own.

**What it leaves of the 17,576.** The call loses to the reference before the step and after it.

| by | what of it | instructions |
|---|---|---:|
| the plan's sums (`open-put-b`) | `put` and `put_table`, read on the second session in the form of several threads | 1,511 |
| `AO-link-page` | none apart: its own rows are sums of the walk (`lay_link_buffers` 294), which go with it below; it takes pages | 0 |
| this step, `AO-const-plan` | the rest of the walk and the two further counts, 4,459 less the 1,511, less some 130 for the comparison (an estimate) | 2,820 |
| all | | 4,330 |

Of what is left `read_open`, which fixes the config, is 4,669 and the open's lane's (`RL-10`). What
stays of this replacement's is what the lends compute where the plan already knows the answer: `PicoPlaces::laid` 632, `lay_peer_pools` 270, `TransportRows::laid` 221 and
`laid_runtime` 177, 1,300 together. Which part of them writes and which asks is not read yet; that
reading is the first task of the next step, `AO-const-lends`.

### 6.11 The links over a program's transport: their rows in the run, one queue in the block

A session over a transport the program supplies keeps a table of its links: a row for each link and
group it may hold and one of no queue for each endpoint it listens on, and for each of the first a
queue of `APP_LINK_QUEUE_BYTES` that holds what the program handed in. The rows lay past every other
row of the block, each written at the lend, and each link mapped its queue as it took its row.

**What gives a page and what does not.** A queue takes a page wherever it lies, as its front alone is
written: one of the block or one mapped apart, the count is the same. The pages come from two things:
no row is written but the one a link takes, and the table lies in the run the open writes, ahead of
the faces' rows, where its first rows end on a page the open writes anyway. Laying each link's row,
claim and face beside one another in one stride was counted too and gives no page over tables that
lie dense, for a dialler and for a listener, and is worse where links are many: a page holds seven
rows of a dense table. So the tables stay dense and nothing states a stride.

**The queue of the first link is the block's.** The open reserves it with the block, whichever
memory the block is of, so the first link never finds a memory with none to give: what could be
refused is refused at the open. The queues of the links past the first are the arena's last row. A
memory that gives each link its own (`ArenaMemory::link_queues`, a host's pages) reserves none of
them; one that does not (a program's memory, an arena laid out when the build is compiled) holds
them all. A build for a target with no such pages lays rows and queues as one span, as before, so
its RAM is what it was.

**One door.** `Run::queue_at` gives a link its queue and `Run::queue_back` takes it back; the two
know which of the places it is, and no caller does. `reserved_over` stays: a session whose memory the
program supplies holds every queue in its block and one of the host's pages does not, and which of
the two it is is known only at the open, so one plan states both ends. `queues_apart` is a cell of
the memory report alone, as the report states what lies outside the block.

**Read.** Two sessions joined over a program's transport, in the features and limits of the
comparison, ten faces, release
(`the_pages_of_two_sessions_over_a_programs_transport_measured`), pages held:

| | before | after |
|---|---:|---:|
| the listener's block | 19 | 17 |
| the dialler's block | 13 | 13 |
| the two links' queues, mapped apart | 2 | 0 |
| all | 34 | 30 |

The dialler's queue takes the page its link's row left. The four images take no program's transport
and carry none of it.

**What it owes.** The queue of a link past the first is still mapped as the link comes, and a link
refused one is refused then, with nothing taken and the session as it was. The form that owes
nothing holds the number of links that keep a queue at once to a limit of its own, reserves that many
at the open and refuses the next by the limit: at 262,144 B a queue, 1 MiB of addresses for 4 links,
4 MiB for 16 and 16 MiB for 64. It is a promise of the settings, so it waits on the owner's ruling.

### 6.12 Every head the open writes, then the first rows, then the arrays

The memory reading of two sessions that open and join, at 705ac2c67ac in the form of several threads,
is 49 pages; in the form of one thread 43. The two blocks are 40 of the 49 and hold
7,303 B that are not zero, 3,931 and 3,372. So nearly all of it is rounding, and each page is one
part's head that lies beside its own array:

| pages of a block | the head written there | what stands between it and the next |
|---|---|---|
| 0, 1 | the state's | the state's arrays |
| 7 to 13 | the engine's fields, in seven places | the rows of its tables |
| 15, 16 | the open's rows: records, runtime, texts, directory, places, claims, admission | the first face's row |
| 25 to 29 | the row of the joined face and its link's parts | the parts of the row no one has used |
| 1,668, 1,669, in the listener | the link's receive buffer and its transmit slot | the rows of every other face, the reassembly |
| 1,748 to 1,750, and 249 in the dialler | the program's links' rows | gone with 6.11, one page for the queue left |
| 2,380, 2,381, and 879, 880 in the dialler | the keys' arena: its table and its first key | every table of the application's |

Page 175 of the dialler is a slot map's first free span; which part it belongs to is not read yet.

**The rule.** The block lies in three runs: *every head an open writes, then the first row of each
table a link or a face takes, then the arrays.* A part is not placed by hand. It states its head and
its array apart, and the layout puts the one in the first run and the other in the last; `ArenaPart::run`
answers for a part of one of the two. The state and the engine are parts like the rest, so their
fields come before every array of theirs.

**The target.** A session holds its run, a page its first link writes and the page its rows and keys
meet on, and no order alone comes to that: a table grows from one end and a run has two. Section 6.14
gives each table its end, and counts.

### 6.13 What a region keeps of its numbers

The regions of 6.10 are constants of the image, one for each shape over each stack. In the package's
extended form, 7 shapes over 2 stacks, they were 7,728 B of it, two tables of 3,864. Read in the form
of several threads over a program's transport, one region was 496 B:

| part of a region | before | after |
|---|---:|---:|
| the transport's rows | 136 | 92 |
| the session's rows | 96 | 48 |
| the places | 104 | 56 |
| the refusal of a walk, which a region that is laid out never holds | 32 | 0 |
| the bytes of the head and of the body, the handles | 24 | 12 |
| the shape it was laid out for | 56 | 32 |
| the links' shape, the lookup's place and whether the limits are the build's | 48 | 0 |
| all | 496 | 240 |

**What moved.** Three things, and no row with them:

- A plan counted in words of the address and placed in 32 bits. It counts in the 32 bits it places in
  (`Count`), and refuses a number past them where it refuses an offset past them, as past the address
  space.
- The refusal belongs to the walk (`ArenaPlan`), and an open and a region hold the rows alone
  (`LaidPlan`).
- What every region of a set is laid out under is one value beside them (`LaidOver`). The lookup's
  place is asked of the sessions that look up alone.

The type that laid the tables of a region out by themselves, before the engine's places were known
(`ArenaRegion`), and the open of one region apart from a set go: a set of one shape is that.

**What does not move.** The regions of one shape over the two stacks lie at other offsets, a
program's links taking rows of their own, and the offsets are what an open by a region exists not to
work out. A table of the shapes
alone with the offsets summed at the open is smaller by the most of what is left and gives back the
walk 6.10 took out of the open, so the offsets stay.

**The open.** It reads the numbers it read, each a load of 32 bits where it was one of 64, and
compares the shape by the same fields. A session that walks writes a plan of 240 B on its stack where
it wrote one of 384.

### 6.14 Where each table's end lies: a session in five pages

A design. The bytes are section 8.19's of `listener-face-at-open.md`, read at 7105f524875 in the
library's two forms; the pages of the last column are counted from them and not read.

**What a page is taken by.** A table is written from its first row on, so it shares a page only at
that end. A part of fixed length has two ends to give. The tables an open or its first link writes a
row of, and the way each grows:

| table | grows | why |
|---|---|---|
| the queue of the first link, 262,144 B in the library's form | up | its bytes are handed in from its first |
| a program's links' rows, one for each endpoint listened on and then one a link | up | its head and its rows are one slice, walked |
| the session's keys | up | a bump area |
| the faces' rows, the links' transmit slots, the claims, the admission's rows: a row a face | either | a row is reached by its number alone |
| the application's tables and the peers' pools | down | they are so since 6.6 |

Three tables grow up, so three runs of pages have an upper end to give, and each lower end may take
one that grows down. That gives the block:

```text
[room to a page][row N-1 .. row 1][row 0][count, state's heads][engine's fields][the open's small rows][first queue ..]
[the state's, the engine's and the arena's rows no open writes]
[room to a page][receive cells ..][first receive cell][a program's links' rows ..]
[the application's rows and the peers' pools, one step, down][keys ..]
```

| run | bytes the open and the first link write | pages |
|---|---|---:|
| the session's: the first face's written fields 3,000, its transmit slot and the slots' links 2,080, the state's heads and the count 1,264, the engine's fields 3,084, the small rows 2,976, the queue's first 98 | 12,502 | 3, and 214 B over |
| the first receive cell 2,064, the head of a program's rows and two of them 1,208 | 3,272 | 1 |
| a declaration's rows, a peer's first row and the first keys | under 2,300 | 1 |
| a session | | **5** |

With the one page of the process's pools the two sessions come to **11 pages in the form of one
thread and 12 in that of several**, where a session that publishes holds one page more, its list's.
Both win.

**What the three pages of the first run hold.** 214 B have to leave it, and the three cuts
`AO-one-place` names come to 974: 264 of the state's heads, 334 of the engine's fields, 376 of the
small rows. With them the run is 11,528 B and 760 are left. So the condition is one sum, and what
breaks it is known: more than 760 B put into any of the parts of the first line. Then a session is six
pages, the two 13 and 14, and the form of one thread loses. The sum is held by the build, in place of
`OPEN_ROWS_MOST` and `PROGRAM_ROW_MOST`: one assertion over the parts of the first line, the queue's
first bytes counted as the longest handshake message, so a field that passes it fails the build and
the compiler states by how much. The pages are held by the test of section 8.17, by place.

| who | what | bytes |
|---|---|---:|
| the open's lane | the row's rooms first; the front of the block; the assertion and the test | |
| `AO-image-hot`, `AO-engine-tail` | the state's and the engine's arrays past the run, without which it is not one | |
| `AO-one-place` | the three cuts, of which the first 214 B are the condition | 974 |
| `AO-one-place`, a step after | the first link read from its queue: the receive cell is not written, and nothing here moves | 0 pages |

**Why the faces' rows go down.** Left as they are, after the heads and growing up, four tables grow
up. The heads and the queue are then 2 pages, the transmit slot and a program's rows 1, the receive
cell and the first face's row 2, the keys' page 1: six, so 13 and 14, and the form of one thread
loses. The other way to part the first row from the rest, a place of its own that a read compares its
number with, costs every put and every receive that comparison (6.6 read what one costs). Down, a row
is reached as it is now: `first + number * step`, the step below zero and the sum wrapping. One body
says it, beside `Strided`, and `Strided`, `BlockRows` with its two walks, and the cells of a table of
buffers call it; no second sum of a row's place is left.

**A row a face, one step.** The faces' rows, the transmit slots, the claims and the admission's rows lie
in one step, as the application's tables do. Within it the row comes first and its own order turns
round: the rooms a dial or a link leaves something in, then the parts a making writes, so what the
first face writes ends where the slots start. The rooms are 3,344 of the row's 6,344 B, and in the
order of today they would lie in the middle of the run.

**The pages of the last reading, one by one**, a line for each page of the two forms:

| page of today | what is on it | what takes it |
|---|---|---|
| 0 | the count and the state's heads | the run |
| 1, with several threads | the bit of the faces told | gone, landed (`AO-told-head`) |
| 7, 8, 9, and 10 with several threads | the engine's fields | the run |
| 11 or 12 | the small rows | the run |
| 13, and 12 with one thread | the first face's written fields | the run, at its lower end |
| 14, 15 and the listener's 1,651 to 1,655 | the row's rooms, the receive cell, the transmit slot | the run and the page of the receive cell |
| 163, 164, 1,654, and the listener's second | the first slot of what a peer declares | the keys' page: the pools take the application's step |
| 247 to 250, 1,742 to 1,748 | a program's links' rows | the page of the receive cell |
| 248 and 1,746, with several threads | the list of rows published | stays, one for a session that publishes |
| 249 and 1,745, with several threads | a plan's slot | gone, landed (`AO-plan-hold`) |
| 877, 880, 2,373, 2,378 | the first declared row and its key | stays |
| 885 and 888, 3,297, and a mapping of one page | the process's pools, a clock's mark, an engine's row | one page, landed |

**The peers' pools beside the application's tables.** They are the fourth table that grows down where
three upper ends are. Their slots, some 200 B, join the step the application's tables share, 2,048 B,
so an entity declared is a tenth further from the next. In return a peer's declaration opens no page
of its own, the pools' rows are described with the application's and written by the same folded
writes, and three rows of the plan and the sums of `lay_peer_pools` go. The room of a pool is the
build's, held to the session's limit as each of the application's tables is. Condition 1 of 6.7 kept
the periodic jobs out of this step for their share of it; the pools are rows of declarations, which is
what the step is for.

**The image.** A block with rows before its count is one whose first byte is not the count's:

| body | today | then |
|---|---|---|
| `ImageKept` | the `Layout` of the block | its bytes and the bytes before the count, no longer than before; the alignment is the image type's constant |
| `reserve_block` | writes the count at the block's first byte, zeroes the head where the memory is not zero | writes it past the front, zeroes the front and the head; the pages committed at once take the front in |
| `give` | gives the count's address back | the address less the front |
| `BlockAsk::of`, `block_layout` | the head and the tail | the front, the head and the tail: one body for both |
| `take_with_arena`, `ImageTail` | the arena's place from the block's first byte | from the count's, and the front's end to the plan's front rows |
| `AheadBlock::take`, `is_of` | asked by the head and the tail | the front with them, as the two must be one ask |
| `AheadBlock::engine_at`, `byte_at`, the open's room in the first buffer | from the count's address | no change: the count is what they start from |

Only a build whose block is the system's pages lays a front. Every other image reserves its rows
beside one another as it does, its front is no byte, and its RAM does not move.

**What it deletes.** The step's word beside each row's place as a value of its own sum; the second
walk's sum in `BlockRows::iter_mut`; `ArenaPlan::place_link_buffers`, `LINK_PAGE`, the arena's place
in the open's holds and the part `LinkBufferRoom`; the plan's rows of the three peers' pools and
`ArenaPlan`'s sums of them; `OPEN_ROWS_MOST` and `PROGRAM_ROW_MOST`; the arm of `lay_out_judged` that
lays the links' buffers in one of two places. No layout of today stays beside it.

**What shows it right.**

- Rows of 1, 2 and the build's most, each step a row takes: the last row starts at or after the
  block's first byte, the first ends at the count, no two overlap, each lies on the arena's
  alignment, and the number of rows and the one past it are refused by `get`, by `made` and by both
  walks.
- The same block taken, let go and given back over a memory that records what it handed out: the
  address and the layout are the ones it gave, with the front and without, by the state's holder last,
  the arena's last and the engine's last.
- A block taken ahead is the image's where the front is the one asked, and is not where the front
  alone differs.
- The session's run of a dialling session, and the pages of the two sessions by place.

**The steps.** Each lands by itself.

| step | what | pages by itself |
|---|---|---:|
| `ALLOC-row-rooms` | the row's rooms before its parts | 0 |
| `ALLOC-heads-first` | the front: the rows a face each before the count, one body for a row's place | 1 to 2 a session |
| `ALLOC-pools-beside` | the peers' pools in the application's step | 1 a session |
| `ALLOC-ends-meet` | the first queue at the run's end, the receive cells down to a program's rows; the assertion and the test | 1 to 2 a session |

The rest of the way to five is the engine's and the state's arrays, `AO-engine-tail` and
`AO-image-hot`, 2 to 3 a session.

## 7. The steps

1. **ALLOC-1**: the axis's default and the three originals to `at-open`, the pico crate's default
   without `tables-on-use`, and the gates that name the default's form. Section 6 is filled. The
   coordinator reads size and RAM at its tip.
2. **AO-block-rows** and **ALLOC-first-rows**: the open's rows and then every table's first rows
   together (6.3, 6.5), so that the memory of step 1 costs no process more than the form before it.
   The three land as one item.
3. **AO-link-page**: a face's row and its link's buffers in one block (6.4, 6.5).
4. **AO-engine-tail**, **AO-image-hot** and **AO-face-head** (6.8), the first two steps of `docs/size/steps/listener-face-at-open.md`,
   stand on step 3 and keep to 6.7.
5. **AO-const-plan** and then **AO-const-lends** (6.10), on step 3 and apart from step 4.
6. **ALLOC-link-rows** (6.11), and then the four steps of 6.14, **ALLOC-row-rooms**,
   **ALLOC-heads-first**, **ALLOC-pools-beside** and **ALLOC-ends-meet**, which take what is left of
   step 4 into the one rule of 6.12.
7. **ALLOC-2**: section 4. Done.

Each step's tests are green on its own. `docs/size/steps/heap-native.md` stays as the record of how
the on-use form was built; it describes no form of the tree.
