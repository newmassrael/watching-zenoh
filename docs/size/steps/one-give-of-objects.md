# One give of every object a program holds: the heap cell after WW-H

The register's step `WW-P` (`deploy/size-steps/register/WW-P.toml`), carried by its steps
`WW-P1` to `WW-P3`, owned by `session-open-s1c-1216`. The heap cell of the api image loses by four times zenoh-pico's bytes.
`WW-H` (`docs/size/steps/one-store-of-chunks.md`) was closed at its step 4 (its section 9),
because the store of chunks is not where the rest of the loss lies. This note reads the three owners
that replacement left, `kept`, `object_slot` and `process_pool`, and replaces the ways an object
a program holds is taken and given back.

## 0. The cell, zenoh-pico line by line, and the target

Read on 2026-12-17 from the ledger's explain reports (`size_ledger_gate.py --explain <case>`,
zenoh-pico pin `6a881c21dad1`, main before `WW-H`). Bytes are function bytes, each body once.

zenoh-pico keeps no store and no give of its own: every object it holds is a block of the C
library's allocator, taken with `z_malloc` and given back with `z_free`, whatever the object is.
The same bodies appear in every case:

| zenoh-pico body | file | area | bytes |
|---|---|---|---:|
| `malloc` | `allocator/libc/stdlib/malloc.c` | heap | 371 |
| `__malloc_grow_chunk` | `allocator/libc/stdlib/malloc.c` | heap | 283 |
| `realloc` | `allocator/libc/stdlib/realloc.c` | heap | 393 |
| `cfree` | `allocator/libc/stdlib/free.c` | heap | 235 |
| the four, lines inlined from `local-malloc.h` | `allocator/libc/stdlib/local-malloc.h` | heap | 239 |
| `z_malloc`, `z_free`, `z_realloc` | `src/system/unix/system.c` | driver | 15 |
| heap area total | | | 1,521 |

What an object's teardown does beyond its `z_free` (`_z_session_clear`, `_z_sample_clear` and the
rest) lies in the areas of the work it tears down, not here. A take or a give is a call of a few
bytes in its caller's area. So the heap cell compares one allocator, called, against every way wz
keeps and gives back a place, much of it inlined into the doors and counted here by its source line.

wz, by owner, in the three cases the ledger reads (bytes of the area, a body inlined into a caller
counted with the owner whose source line it is):

| wz owner | api-coop-nostd | client-coop-nostd | peer-coop |
|---|---:|---:|---:|
| `wz_capi_pico::object_slot` (with `lend_into`, `give_back`) | 1,068 | 260 | 279 |
| `wz_runtime_coop::kept` | 759 | 534 | 502 |
| `wz_capi_pico::process_pool` (with `region`, `take_slot`, `give_back`) | 643 | 559 | 568 |
| the three | 2,470 | 1,353 | 1,349 |
| `chunks`, `byte_cells`, `link_cells`, `wz_heap` (`WW-H`, closed) | 3,356 | 1,579 | 1,675 |
| area total | 5,826 | 2,932 | 3,024 |

**Target**, by case, for the three owners: api-coop-nostd at most 2,150, client-coop-nostd at most
1,250, peer-coop at most 1,250. With `WW-H`'s owners as they stand, the heap area is then about
5,500, 2,830 and 2,920.

That is not zenoh-pico's 1,521. Two things stay over it:

- The store a session lends its places from (`chunks`, `byte_cells`, `link_cells`). zenoh-pico
  has no counterpart of it, as its sessions take every place from the one allocator with no bound
  of their own.
- The host region the process's pools lie in (`Reserved::region`, 280 bytes in each case). It
  is reserved from the system's pages, so that a program that let go of everything holds nothing.

A target at zenoh-pico's bytes asks the session's bound on its own memory gone. The owner has not
ruled that, and this note does not claim it.

## 1. The three owners, body by body

`pico-api-coop-nostd`, the bodies the report names for each owner, grouped by the way of holding
they belong to. A body inlined at a door is counted at that door.

| way | bodies (bytes) | object_slot | kept | process_pool | this note |
|---|---|---:|---:|---:|---|
| an advanced entity's place, lent by the session and given back | `declare_subscriber_state` 82, `free_advanced_publisher` 59, `retire_lent` 56, `ze_declare_background_advanced_subscriber` 49, `give_back_answering` 38 + 18, `release_advanced_subscriber` 37, `declare_advanced_in` 27, `ze_declare_advanced_publisher` 27, `Lender::give_back` 24, `give_back_lent_place` 21 | 438 | | | section 2 |
| the session's lend of a place | `Lender::lend_into` 107 + 20 | 127 | | | stays |
| a slot of a pool taken at a door, its refusal's give inlined | `keep_copy` 43 + 27 + 27, `one_shot` 43, `ze_serializer_finish` 36, `store_encoding` 34, `keep_hello` 23; `keep_hello` 31, `keep_copy` 10 x 3, `store_encoding` 15, `one_shot`, `z_config_clone`, `z_config_default`, `ze_serializer_empty` 10 each | 233 | | 116 | section 4 |
| a slot given back to its pool or the heap | `release_laid` 50, `object_slot::give_back` 10 | 60 | | | stays: the one give |
| a counted value's head and end | `place_head` 43, `end_placed` 20, `last_placed` 12 x 4 | | 111 | | section 3 |
| a counted value held and let go at its users | `assemble` 128, `runtime` 75, `retain_live` 43, `z_info_transports` 31, `start_reader` 25, `let_go_state` 24, `reach` 21, `z_info_links` 20, `clone` 18, `retain` 14, `drop_in_place` 14, `enumerate_peers` 14, `session_get` 13, `door::declare` 12 | | 452 | | stays: the count is the value's |
| the host region and an open judged against it | `Reserved::region` 245 + 35, `open_request` 134, `Block::with_room` 61, `process_pool::give_back` 31, `take_slot` 21 | | | 527 | stays |
| bodies of under 12 bytes each the report does not name | | 210 | 196 | 0 | |

In client-coop-nostd and peer-coop, no advanced entity is linked: no lent place is given back. Their
part of sections 3 and 4 is the same bodies, fewer of them: `release_laid` 29, the doors' takes
about 130 in `object_slot` and 70 in `process_pool`, and `place_head` 43, `end_placed` 20,
`last_placed` 12 x 4 and `free_boxed` 5 in `kept`.

## 2. One give of a lent place

An advanced entity's place is lent by its session (`Lender::lend_into`), and today it goes back by
five out-of-line layers, chosen by who lets go last:

- `retire_lent` and `give_back_lent`, for an owner's release;
- `give_back_answering`, one form for each kept type with an end of its own, and
  `give_back_place`, for a last closure;
- `give_back_lent_place` and `Lender::give_back`, for a place never filled.

The drop of `Slot` also carries the choice between a lent place and a pool's, by its `lent` flag,
inlined at every declare that can refuse after its take.

Replaced by one out-of-line give of a lent place, handed the place, its lender's offset and the end
of what it keeps:

`give_lent(place, lender_at, end: Option<unsafe fn(*mut u8)>)`

It runs the end where one is given, drops the count of closures, and gives the place back to its
session. A place never filled reaches it with no end. Its count is the one `lend_into` zeroes, so
the step makes a zeroed `OpenClosures` a count of none whose drop does nothing, and asserts that.
The owner's release (`retire_lent`) and the last closure (`count_of`'s give) call the same give;
the kept type's end is a function pointer, as a value's drop is (`drop_of`).

Deletes `give_back_lent`, `give_back_place`, `give_back_lent_place`, every form of
`give_back_answering` but none (the end is a value), and `Lender::give_back` folded into the give.
Estimate: api 120 to 220. Client and peer: 0, as they link no lent place. RAM: none more.

## 3. One end of a counted value

`Shared` keeps a value either placed in an arena or boxed on the heap:

- placed: `placed`, `place_head`, `last_placed`, `end_placed`;
- boxed: `try_boxed`, `box_head`, `last_boxed`, `end_boxed`, `free_boxed`.

So each held type has two last runs, and there are two ends and two writers of a head.

Replaced by one of each. The head is written by one body, handed the memory's count or none. The one
end is handed the type's layout as well as its drop. It drops the value, then gives back the memory's
count where the head names one, or the block with that layout (`wz_heap::give_block`) where it names
none. One `last` for each held type, one end, one head writer.

Deletes `last_boxed` (each form), `end_boxed`, `free_boxed` and `box_head`'s write of the head.
Estimate: 30 to 70 in each case. RAM: none more.

## 4. A slot of a pool and a lent place, two types

`Slot<T>` is either a pool's slot or a session's lent place, told apart by its `lent` flag at run
time. So every door that takes a pool's slot carries the lent branch of the drop inlined on its
refusal path, though no pool slot is ever lent. The doors of section 1's third row are those takes.

Replaced by two types, each with one drop:

- `Slot<T>`, a pool's slot or the heap's: its drop is the one give of a laid place.
- `LentSlot<T>`, made by `take_entity` alone: its drop is section 2's give.

`Slot::lent` goes, and with it the branch at every door; `Slot` is a word smaller. The take stays
the pools' one out-of-line body (`take_slot`); the door keeps a call and its refusal's give.

Deletes `Slot::lent` and the lent branch of `Slot`'s drop at every pool door. Estimate: api 80 to
150, client and peer 40 to 80. RAM: none more.

## 5. Steps and targets

| step | what | cases | estimate (bytes removed) |
|---|---|---|---:|
| `WW-P1` | section 2: one give of a lent place | api | 120 to 220 |
| `WW-P2` | section 3: one end of a counted value (withdrawn, section 7) | api, client, peer | 30 to 70 |
| `WW-P3` | section 4: a slot of a pool and a lent place, two types (withdrawn, section 7) | api, client, peer | 40 to 150 |

The steps land in that order, as each is ready. `WW-P3` follows `WW-P1`, whose give the lent type
drops into. Each step is read on its own. The replacement is judged when the three have landed,
against the targets of section 0: the three owners at most 2,150, 1,250 and 1,250, the old paths of
each section gone, and no RAM more.

What is left over zenoh-pico's bytes after this replacement is not in these three owners: section
0 names it.

## 6. The tests

| test | what it asserts | turned red by |
|---|---|---|
| a lent place goes back once, by whoever lets go last | the owner's release with a closure held leaves the place, the closure's drop gives it back once, and the session's count of its places is back where it was | the owner's give run before the last closure |
| a lent place never filled goes back with no end | a `LentSlot` dropped unfilled gives its place back, runs no end and drops a zeroed count | an end run on a place never filled |
| a kept type's end runs before its place goes | an advanced entity whose kept part has an end runs it once as the place goes back | the end passed as none |
| a boxed and a placed value end alike | a `Shared` of each, let go of last, drops its value once and gives back its memory to where it came from | an end that gives a placed value's arena to the heap |
| a pool's slot dropped unfilled goes to its pool | a `Slot` taken and dropped before its fill leaves its pool's count as it was | a drop that gives a pool's slot to the heap |

## 7. Read again at step 1: steps 2 and 3 withdrawn

Read on 2026-12-17 in the same explain reports, every area, the bodies each step was to delete:

| step | the bodies it deletes, as the measured images link them | bytes |
|---|---|---:|
| `WW-P2` | `last_boxed`, `end_boxed`, `box_head`: none linked in any of the three images, the boxed path removed by the linker; `free_boxed` 5, reached from `SharedClaim`'s drop alone | 5 |
| `WW-P3` | client and peer: no body of a lent place at all, as `Slot::lent` is a constant where a door makes and drops its slot and the branch folds; api: the lent branch is the entity doors' own give, which `WW-P1` made one body | 0 |

So `WW-P2` would delete 5 bytes and hand each of the four `last_placed` bodies a layout it does not
use. One `last` for every placed type instead asks the head to carry the drop and the value's
offset, a word more of RAM in each placed value, and `Kept::last` is the image's memory count's too
(`image.rs`). `WW-P3` deletes nothing. Both are withdrawn, and the replacement is `WW-P1` alone.

What is left of the three owners after it is not a second way of holding a place but the holding
itself at its users: a counted value retained and let go where the session is assembled and read
(452 bytes in api), the doors' takes (349) and the host region with the open's judgement (527).
None of them is a body a structure of these owners deletes, as each is the call or the count its
caller asks for. The heap cell's distance from zenoh-pico's 1,521 is the session store of section 0
and these uses, and no step of this note reaches it.
