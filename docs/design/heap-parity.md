# Heap parity: the no-heap cells against zenoh-pico's allocator

Status: design, 2026-11-30, on `def2719abe`. The `heap` area of the size ledger
(`deploy/size_ledger.json` on branch `size-boundary-1130`, its rule in
`docs/design/size-boundary-and-job-ratchets.md` there) holds on the wz side the owners of the
no-heap cells: `wz_runtime_coop::kept`, `wz_runtime_coop::link_cells`,
`wz_session_core::byte_cells`, `wz_capi_pico::process_pool` and `wz_capi_pico::object_slot`; on
zenoh-pico's side the allocator its image links, picolibc's `malloc`, `free`, `realloc` and
`calloc` (`vendor/picolibc-malloc` on that branch). This note reads where wz's bytes come from,
lays the end state the area is designed to, and orders the steps to it. Nothing here was built or
measured by this lane; every figure is a reading of the explain report of tree `def2719abe` or an
estimate named as one. The contract kept throughout: the ship form is `no_std` with no heap after
the open (`docs/c-abi-architecture.md` P3), and every refusal is a value at the call that asks.

## 1. Readings

| case | wz `heap` | zenoh-pico `heap` | ratio |
|---|---:|---:|---:|
| `pico-api-coop-nostd` (the twin) | 11,131 | 1,521 | 7.32 |
| `pico-client-coop-nostd` | 5,663 | 1,521 | 3.72 |

By owner, as the explain report's sources place them (the remaining 96 B and 82 B are placed by
symbol rules):

| owner | twin | client |
|---|---:|---:|
| `wz_capi_pico::object_slot` | 2,870 | 852 |
| `wz_runtime_coop::kept` | 2,689 | 1,358 |
| `wz_session_core::byte_cells` | 2,521 | 1,115 |
| `wz_capi_pico::process_pool` | 1,569 | 1,325 |
| `wz_runtime_coop::link_cells` | 1,386 | 931 |

The breakdown below re-reads the case's frames record (`frames-<case>.json.gz` beside the explain
reports): each byte goes to the innermost frame outside the language runtime, the ledger's line
rule. The re-reading totals 11,246 B for the twin and 5,681 B for the client, within 2 % of the
gate's owner sums (11,035 and 5,581); the gate's figures are the ones a step is graded by.

## 2. Where the bytes come from

### 2.1 Own bodies and copies in callers

Of the twin's 11,246 B, 2,442 B are bodies of the five modules themselves and 8,804 B are their
code inlined into other bodies (the client: 1,921 and 3,760). So four bytes in five are not an
allocator at all: they are the cells' accessors, scans, moves and destructors copied into each
door, pump and runtime body that uses a cell.

### 2.2 By what the bytes do (twin; client in brackets)

| kind | bytes | bodies, sites |
|---|---:|---|
| flag scans of the byte tables | 1,872 [557] | `LentByteCells::claim`'s `find` and `CellFlag::take` (808 + 222, 9 sites), `in_use`'s filtered count (834, 6 sites: `record`, `tell_facts`, `fact_waits_for_buffer`, two `wait_for_room`, `tx_slot_spare`), unrolled and vectorised at each site |
| destructors of held types | 1,174 [493] | `drop_in_place::<T>` inlined into `Shared::<T>::last_placed` (524: the engine 454 of it), `object_slot::release::<T>` (314: a kept hello 154), `release_entity::<T>` (70); `ManuallyDrop::drop` in `retire_entity::<T, K>` (266: the advanced publisher 183) |
| value moves into places | 1,026 [496] | `Slot::<T>::fill` (612: a query copy 282, a reply copy 212), `Shared::<T>::placed` (216: the runtime's inner value, task store and owner), `CountedByteCells::within`'s heads (69), cell heads (50) |
| handle accessors per site | 2,058 [988] | `Shared::deref` (636, 59 sites, the engine through `EngineHold`), `Shared`'s drop (435, 26 sites) and clone (167, 10), `CellRc`'s drop (546, 19 sites), deref (165, 16), clone (109, 5) |
| reference counts | 534 [99] | `Shared::retain_live` and its `fetch_update` closure (322, 10 sites), `link_cells::hold` and `let_go` per count kind (212, two kinds: `Atomic` and `OnLent<OneFace>`) |
| per-type copies of one body | 1,174 [~620] | `last_placed` for 4 types (671), `take_entity` for 9 types at 13 sites (336), `give_back_answering` for 5 pairs (88), `Placed::drop` for 3 types (79) |
| reserving the process pools | 1,018 [861] | `lay_stage` 357, `reserve_at_open` 170, `holds` 99, `Reserved::stage` 93, `lay_missing` 67, `open_reservation` 67, `at_open` 49 and closures |
| the allocator proper | ~1,170 [~940] | `Pool::take` and `take_slot` (356), `Pools::give_back` (261), `take_payload` (70), `lend_into` (176), the cell heads `lent_head`, `heap_head`, `head_of`, `give_back` (~230), `release_at` (80) |

The rows overlap at their edges (a scan's offset arithmetic is a bounds check too). Checked and
wrapping arithmetic of offsets and counts (`checked_add`, `checked_div`, `wrapping_mul`,
`saturating_sub`) is about 320 B spread over the rows; no row is a bounds check of its own.

### 2.3 zenoh-pico's allocator

One word of size before each chunk, one free list kept in address order, first fit with a split of
the remainder, coalescing with both neighbours on `free`, and an `sbrk` bump at the end when no
chunk fits; `malloc` zeroes what it hands out, `realloc` grows a chunk in place when it is the
last. Four entry points, no type, no count, no destructor: every caller passes a size and gets an
address, and the call instruction is the caller's. zenoh-pico's reference counts
(`src/collections/refcount.c`) and its types' clear functions are counted in their own areas.

## 3. What U1 and U3 change

Two lanes change who holds cells; a step here prices only what is left after them.

- **U3 TL1a to TL1d** (`docs/design/u3-closed-link-set.md`): a face's link lies in the face's row,
  every other holder keeps a handle of row and generation that counts nothing. What goes: the
  closed set's link cell claim, `ClosedLink`, the actions' cell, `OneFace`'s counted handles and
  every clone and drop of them. So `CellRc` over `IpLink`, `SessionLinkActions`,
  `dyn LinkFacts` and `dyn DrawsEntropy` disappears from the twin: the 546 B of drops, 165 B of
  derefs and 109 B of clones above, and the `OnLent<OneFace>` count kind. **U3 C2** puts the
  group's driver, a port's share and the group handles in the session's one count kind, so one
  kind's `hold`, `let_go` and cell heads are left (about 150 to 350 B with their sites).
- **U1 P1 and R1** (`docs/design/u1-one-session-core.md` on branch `u1-core-1130`): an entity is a
  row of the core and the open's plan one `const fn`. An entity's object then lies in its row, the
  door holding row and generation: `Slot::take_entity`, `Lender`, `InSession`, `lent_engine`,
  `lent_count`, `retire_*`, `give_back_lent*`, `release_entity` (1,570 B twin, 455 client) go.
- **U1 S3**: `CoopEngine` goes; the session's state is the core behind the session's one lock, and
  the process's table of sessions already reaches a session by row and generation
  (`wz_capi_coop::engine::hold::EngineHandle`). The engine's `Shared` and its 59 deref sites
  go with it.
- **U1 R1 and S1, U3 TL3**: a face's receive buffer and send place are the pump's columns of the
  face row, laid by the region plan, so the per-face claims of the byte tables
  (`begin_initiator`, `step_pump`, `read_faces`, `open_group`) and `within`'s head walk at the
  open go; the shared transmit lender and the receive pool a payload shares stay.

What no lane removes: the process pools (P7: the façade owns them), the byte tables a payload
shares, the runtime's counted values (`RuntimeInner`, `TaskStore`, `SetOwner`) that wakers and
join handles keep, and the session's own count by the program's handle.

## 4. The end state

One region core, non-generic, and typed views over it (P3 region memory, P5 a non-generic core
plus thin typed wrappers):

```
Region       base, end, per size class: a free list (address of the next in the first word)
             and the untouched slots after it (a bump with an explicit end)
             take(class) -> Option<NonNull<u8>>     the list's head, else the bump, else None
             give(at)                                the class is found by the address's place
             laid once from a const plan: the build's (process pools) or the open's (a session)

Counted      one word of holders and the drop of the value placed after it
             retain(at), retain_live(at) -> bool, release(at): one body each; the last release
             calls the type's own drop glue through a function pointer and gives the place back

views        Slot<T>, Placed<T>, Shared<T>, the byte tables, the link table:
             a pointer and a const (class, offset, drop); each method one call of the core
```

A view never carries a loop, a scan, a destructor or a move; what a site inlines of it is the
call. The class of a place is a constant of the view's type, so no table of layouts is read at
run time. A refusal is `None` at the take.

What is left, by estimate (twin, client in brackets):

| part | bytes |
|---|---:|
| region core: take, give, lay, the open's holds check | 450 to 650 [400 to 600] |
| counted core and its per-type tails (the runtime's three values, the session) | 180 to 300 [150 to 250] |
| byte tables a payload shares: claim, count, release, a buffer's drop | 250 to 400 [150 to 300] |
| views' sites: a call each, the pool objects' takes and releases | 150 to 300 [80 to 150] |
| the last counted link cells (U3 C2's one kind, on the counted core) | 0 to 100 [0 to 80] |
| total | 1,030 to 1,750 [780 to 1,380] |

So the client reaches parity, and the twin does in the lower two thirds of the range. The upper
end is carried by the region core's `lay` and by the byte tables; H13 and H12 (section 5) are
where the last bytes are won or lost, and H14 removes the runtime's counts if the core alone does
not suffice.

## 5. Steps

Bytes are the `heap` area's, twin and client, removed low to high; the step ranges overlap where
two steps touch one body, so their sum (7,980 to 10,210 twin) is wider than section 4's budget.
"Moves" marks a step whose bytes leave the area into the bodies of the types they destroy or
build, with the library's total about unchanged; every other step removes copies.

| step | what | twin | client | prerequisite |
|---|---|---:|---:|---|
| H1 | one claim and one count body per flag form | 1,450 to 1,650 | 300 to 430 | none |
| H2 | one body for taking a holder while one is left | 260 to 300 | 0 | none |
| H3 | one end for a counted value's last holder (moves) | 520 to 600 | 360 to 430 | none |
| H4 | a counted handle holds its value's address; clone and drop one call | 650 to 800 | 220 to 290 | none |
| H5 | objects released through one body (moves) | 750 to 900 | 150 to 230 | none |
| H6 | values built where they stay | 650 to 760 | 250 to 330 | none |
| H7 | entity places are the session's rows | 900 to 1,150 | 250 to 350 | U1 P1, R1; H5 |
| H8 | links held by the face rows | 950 to 1,150 | 550 to 700 | U3 TL1a to TL1d |
| H9 | the last counted cells on the counted core | 100 to 250 | 100 to 200 | U3 C2; H4 |
| H10 | the session held by its owner alone | 300 to 450 | 80 to 150 | U1 S3; H4 |
| H11 | per-face buffers laid by the region plan | 250 to 450 | 250 to 400 | U1 R1, S1; U3 TL3 |
| H12 | the process pools reserved once | 650 to 800 | 500 to 620 | ruling O1 (taken) |
| H13 | one region core under every view | 300 to 550 | 250 to 400 | H1, H8, H11, H12 |
| H14 | tasks named by slot and generation | 250 to 400 | 150 to 300 | U1 S1; H3, H4 |

### H1. One claim and one count body per flag form

`LentByteCells::claim`, `LentByteCells::in_use`, `CountedByteCells::claim` and
`CountedByteCells::in_use` out of line: one body per flag form a build uses (`Cell<bool>`,
`AtomicBool`), each site a call. Removes the 9 inlined copies of the claim's scan and take (1,030
B) and the 6 of the count (834 B); adds at most four bodies (220 to 420 B). The scans are not on a
path where a call matters: a claim is one per batch read or link opened, a count is a report or a
full-table test. Pinned by `byte_cells`'s tests `a_claim_is_lent_until_it_drops_and_the_table_refuses_past_its_cells`,
`a_lent_table_lends_each_cell_to_one_claim_until_it_drops`,
`a_counted_buffer_is_free_only_when_its_last_holder_goes`, `two_claims_never_share_bytes` and
`an_atomic_table_takes_back_a_cell_given_back_on_another_thread`; no behaviour changes.

### H2. One body for taking a holder while one is left

`Kept::retain_live` out of line, as `retain` and `release` are. Removes its 10 inlined copies
with their `fetch_update` closure (322 B); adds one body (40 to 60 B). Pinned by `kept`'s
`a_value_reached_by_its_place_is_held_only_while_a_holder_is_left` and
`a_count_past_its_bound_is_given_straight_back`.

### H3. One end for a counted value's last holder

`Shared::<T>::last_placed` and `last_boxed` become a tail call of one non-generic end each
(`end_placed`, `end_boxed`), handed the value's offset and the type's own drop glue as a function
pointer (`drop_in_place::<T>`, the form `link_cells`'s `Slot::WHOLE` already uses). Removes the
four per-type bodies with the engine's and the runtime's destructors inlined (671 B; client 489);
adds two ends and four tails (80 to 150 B). Moves: the destructors become their types' own bodies.
Pinned by `a_boxed_value_is_dropped_by_its_last_holder`,
`a_placed_value_keeps_its_memory_until_its_last_holder`, and a new test that a value aligned
past its head is dropped once, at its own place, by its last holder.

### H4. A counted handle holds its value's address

`Shared<T>` keeps the address of its value, the head found at a constant offset before it, so a
deref is the pointer itself; its `Clone` and `Drop` are each one out-of-line body per type that
calls `Kept::retain` and `Kept::release`, so a site holds a call and no head arithmetic.
Removes 59 deref sites' offset arithmetic (about 250 of 636 B), the 26 drops (435 B) and 10 clones
(167 B); adds four small bodies per kind (60 to 100 B). Pinned by the `kept` tests above,
`a_value_made_from_its_place_lies_there` and
`a_claimed_value_is_made_where_its_claim_lies_and_dropped_by_its_last_holder`, and a new test that
a handle's address is its value's and that its count is the one its head keeps.

### H5. Objects released through one body

`object_slot::release::<T>`, `release_entity::<T>` and `retire_entity::<T, K>` drop their object
through the type's own drop glue, handed as a function pointer to one non-generic body
(`release_laid`, `release_lent`), which also gives the place back. Removes the destructors inlined
at 23 sites (`release` 286, `release_entity` 254, `retire_entity` 281 B) and the inlined
`give_back_laid` (147 B); adds two bodies (60 to 100 B) and a call per site. Moves, as H3.
Pinned by `a_filled_slot_holds_its_value_and_a_release_drops_it_once`,
`an_object_a_box_made_is_released_like_one_a_slot_made`,
`a_heap_object_of_any_layout_goes_back_through_the_one_body`,
`an_entitys_place_goes_back_with_the_last_of_its_owner_and_closures`, and
`a_refused_fill_gives_the_lent_place_back_to_its_session`.

### H6. Values built where they stay

A door's copy of a query or a reply (`keep_copy`, `keep_reply_copy`) is written into its slot by
the copy itself (`deep_copy_into`) rather than built in a frame and moved; the runtime's inner
value, task store and owner are written through `SharedClaim::value` where they stay rather than
moved by `Shared::placed`. Removes the moves (`fill` 612 B, `placed` 285 B; client 72 and 285);
the writes stay in the types' own code once. Also removes the frame copy from the stack of each
door. Two commits: H6a the doors' copies (`ReplyMarshal::deep_copy_into`,
`QueryMarshal::write_deferred_copy`), H6b the runtime's placements (`runtime_impl`, `executor`,
`local`) through `SharedClaim`. Pinned by `an_object_written_in_place_is_held_and_let_go_once` and the door tests of
`z_reply_clone` and `z_query_clone`.

H6b landed. Removed: the three instances of `Shared::placed` that moved a whole value into its
place (`RuntimeInner` in `CoopRuntime::placed`, `TaskStore` in `TaskStore::placed`, `SetOwner`
in `CoopLocalSet::placed`); `TaskStore::over`'s `hold` closure, and with it `try_new`'s
`Shared::try_boxed` of the store and the `forget` of a store the heap refused a count for. Each
value is now written field by field at `SharedClaim::value` and held by `SharedClaim::written`:
`TaskStore::over` takes the claim, `SharedClaim::try_new` for a store of the heap and
`SharedClaim::placed` for one in a span, and `TaskStore::placed` answers the store rather than an
`Option`, as it is no longer refused. `Shared::placed` stays for a value handed whole and for
`kept`'s own tests. Pinned by
`a_placed_runtime_takes_nothing_of_the_heap_and_keeps_its_memory_to_its_last_holder`,
`a_runtime_placed_for_an_open_that_adds_cells_is_refused_by_a_full_heap` and
`a_runtime_the_heap_has_no_room_for_is_not_made`.

### H7. Entity places are the session's rows (after U1 P1, R1)

With an entity's object in its row of the core, the door holds row and generation, and the lent
places go: `take_entity`, `Lender`, `InSession`, `lent_engine`, `lent_count`, `retire_lent`,
`give_back_lent`, `give_back_lent_place`, `release_entity`, `retire_entity`, `retire_answering`,
`closures_of` (1,570 B twin, 455 client, less what H5 took). Pinned by the core's entity tests of
U1 P1 and `object_slot`'s refusal tests carried to rows.

### H8. Links held by the face rows (after U3 TL1a to TL1d)

`CellRc` leaves the closed set: the link, the actions, the facts and the entropy lie in the face
row; a handle is row and generation. Removes the drops, derefs and clones of `link_cells` at
their sites and the `OnLent<OneFace>` kind's `hold`, `let_go`, `lent_head` (about 1,050 B of
1,386). Pinned by U3 TL1's tests and `link_cells`'s tests of the kind left.

### H9. The last counted cells on the counted core (after U3 C2, H4)

The one kind left (group drivers, a port's share) counts on `Kept`'s three bodies instead of its
own `hold` and `let_go`, its cell taken from the region. Removes the remaining count paths and
heads of `link_cells`. Pinned by `link_cells`'s tests of the shared kind.

### H10. The session held by its owner alone (after U1 S3, H4)

The program's owned session is the session's one owner; every other reach is the table's row and
generation. `EngineHold`'s `Shared` and its per-site derefs, clones and drops go; the end of the
session is the owner's drop. Pinned by the close tests (`z_close` then a door on a dropped
session answers a closed session) and the row reach tests of `engine/reach.rs`.

### H11. Per-face buffers laid by the region plan (after U1 R1, S1; U3 TL3)

A face's receive buffer and send place are columns of the face row; the claims of the face path
and `CountedByteCells::within`'s head walk at the open go (the heads are laid zeroed by the plan:
a count of 0 is free). The shared transmit lender and the receive pool stay. Pinned by the region
plan's tests (`tests/arena.rs`) and the heap-count tests of each preset.

### H12. The process pools reserved once (owner ruling O1)

Today the pools are reserved in stages, each from the heap at the first object that needs it, and
the first open may state more of each held value than the build's counts. The main session's
ruling O1 (2026-11-30): the process pools are one region, reserved once and sized by the build's
counts, and an open whose config states more than they hold is refused with the existing limit
refusal, named and counted, never a silent failure; this follows P3 and the no-heap-after-open
ship form, as zenoh-pico fails an open whose allocation fails. So `lay_stage`, `Reserved::stage`, `lay_missing`, `at_open`,
`open_reservation` and the stage table go (1,018 B twin, 861 client), leaving the open's `holds`
check. Pinned by `process_pool`'s
reservation tests rewritten to the region and the open's refusal of counts past the build's.

Landed. Removed: `Stage` with `Stage::of`, `Stage::holding`, `Stage::ALL` and `STAGES`;
`Reserved::stage`, `Reserved::at_open`, `Reserved::holds`, `Reserved::whole`, `Reserved::give_back`
and the `whole` and `fixed` flags; `lay_stage` with its `Unlaid`; `lay_missing`; `Origin::Unfound`;
`reserve_at_open` and both `open_reservation`s; the stage argument of `Pools::lay`. In their
place one region (`Reserved { pools: Option<Pools> }`): `Reserved::region` reserves it from the
build's plan at the first asking (an object's take, a payload block's or an open's) and every
later asking finds it; `Reserved::lay` is the one place a region is laid, by `region` and by the
doors' `install`; `admit_open` judges an open against it (`Pools::admit`, the old `holds` over
one set of pools) and names its refusal, `OpenRefusal::NoMemory` or `OpenRefusal::PastCounts`,
the second counted in its pool's class as a take from a full pool is. `z_open` answers both with
`_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the code the unnamed refusal answered. An open no longer sizes the
pools: one that states fewer than the build's counts leaves the region at them. `heap_memory`
refuses zero bytes itself, which `lay_stage`'s `Empty` did. Pinned by
`the_region_is_reserved_once`, `an_open_past_the_regions_counts_is_refused_by_name_and_counted`,
`an_open_with_no_region_reserves_it_or_is_refused_for_want_of_memory` and the doors' arm 6b.

### H13. One region core under every view (after H1, H8, H11, H12)

The process pools' `Pool::take` and `Pools::give_back`, the byte tables' flags and the counted
values' memory become views of one `Region` (section 4): a free list per class and a bump with an
explicit end, the class of an address found by its place. Removes the three takes and three
give-backs that remain apart. Pinned by a region test per view (a take past the class's slots is
refused, a give-back is taken first, two takes never share bytes) and the views' own tests.

### H14. Tasks named by slot and generation (after U1 S1; H3, H4)

The runtime's wakers and join handles name a task by its slot and generation rather than keeping
the runtime's values by count, so `RuntimeInner`, `TaskStore` and `SetOwner` lie in the region
with one owner (P3: no reference counting inside a session). Removes the runtime's counted values
and their ends. Pinned by the executor's tests of a waker kept past its task and past the runtime.

## 6. Order

H1 to H6 need nothing and land first, one commit each. H7, H10, H11 and H14 follow U1; H8 and H9
follow U3; H12 follows H6 under ruling O1; H13 lands last, when only the region's views are left to join.
