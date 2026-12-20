# One store of chunks: a free list both a lock and no lock take from

The register's step `WW-H` (`deploy/size_register.toml`), owned by `session-open-s1c-1216`. The
ruling (c9, 2026-12-17) is that the one store of fixed blocks is `ChunkTable`
(`wz_session_core::chunks`), moved under `wz_heap` by the pool lane. `BlockPool` becomes
`take_block` and `give_block` over it. This note is the second half: the byte cells' claims
are taken from the same free list, and the body of that list serves a holder behind a lock and a
holder with none.

## 0. The cell, zenoh-pico line by line, and the target

The cell is the heap area of the size ledger (`deploy/size_ledger.json`, area `heap`): the
bytes of every body that keeps a place of memory. Read on 2026-12-17 from the ledger's explain
reports (`size_ledger_gate.py --explain <case>`, zenoh-pico pin `6a881c21dad1`, main before this
step), function bytes, each body once.

zenoh-pico keeps no store of its own: every place it holds is the C library's allocator, linked
into the image, the same four bodies in every case.

| zenoh-pico body | file | bytes |
|---|---|---:|
| `realloc` | `allocator/libc/stdlib/realloc.c`, `local-malloc.h` | 465 |
| `malloc` | `allocator/libc/stdlib/malloc.c`, `local-malloc.h` | 430 |
| `__malloc_grow_chunk` | `allocator/libc/stdlib/malloc.c`, `local-malloc.h` | 325 |
| `cfree` | `allocator/libc/stdlib/free.c`, `local-malloc.h` | 301 |
| total | | 1,521 |

wz, by owner, in the three cases the ledger reads (bytes of the area, the inlined core and
alloc bodies counted with the owner that called them):

| wz owner | api-coop-nostd | client-coop-nostd | peer-coop | this replacement |
|---|---:|---:|---:|---|
| `wz_session_core::chunks` (pools, chains, `give_place`) | 1,703 | 466 | 466 | one free list, `wz_heap::chunks` |
| `wz_session_core::byte_cells` (flag walk, claims, counts) | 997 | 568 | 680 | goes: a class of the free list |
| `wz_runtime_coop::link_cells` (`lent_head`, `heap_head`, `CellHead`) | 738 | 594 | 656 | goes: a class of the free list |
| `wz_heap` (`take_block`) | 3 | 3 | 3 | the one block take |
| `wz_runtime_coop::kept` | 756 | 487 | 461 | stays: what a session keeps, not a store |
| `wz_capi_pico::object_slot` | 1,063 | 260 | 279 | stays: section 1 |
| `wz_capi_pico::process_pool` | 643 | 559 | 568 | stays: a table of the free list already |
| total | 5,903 | 2,937 | 3,113 | |

The target of this replacement, by case: the three owners it replaces (`chunks`,
`byte_cells`, `link_cells`; api 3,438, client 1,628, peer 1,802) become one free list, a take
and a give of the form of its head the case links (one task's in a build of one thread, the
atomic one where a cell is given back on another thread; each case links one): about 700 bytes.
So the heap area at most 3,200 in
api-coop-nostd, 2,000 in client-coop-nostd and 2,100 in peer-coop, against zenoh-pico's 1,521.
What is left over zenoh-pico's bytes is `kept`, `object_slot` and `process_pool`, which keep
a session's places and not a store of them, and is not this replacement's.

This target is not reached by this structure, and the replacement is closed at step 4 (section 9):
the bodies of `chunks` a merge into the shared class could delete are about 300 bytes of the
1,170 the area reads there, and the merge costs RAM. The heap cell's next replacement is
`docs/size/steps/one-give-of-objects.md` (`WW-P`).

The steps, in the order they land (`deploy/size-steps/register/WW-H1.toml` for steps 1 to 3,
`WW-H.toml` for the rest):

1. The shared class of chunks in `wz_heap`: one record for every form of its head (section 2).
2. The byte cells' tables are classes of it: the flag walk, its hint, `CellRecord`,
   `shape_of` and the cell count's walk go (section 1).
3. A class's link width is chosen at build by its kind (`LinkWord`), not asked at each take.
4. `link_cells`' heads (`lent_head`, `heap_head`, `CellHead`) on the same classes.
5. Withdrawn (section 9). It was `CountedByteCells` and `HeapByteCells` on the classes and
   `LentByteCells` the class itself; section 5 keeps the first two as they are (owner ruling,
   2026-12-17), and the alias alone deletes no body.
6. Withdrawn (section 9). The session image's own block (`image::take_block`, `take_tail`) is
   not this note's (section 8), and the static blocks of a build with no host pages are linked by
   no measured image, so their step measures 0.

## 1. What goes, and what stays

Read at `7ae8f21e7a` in `pico-api-coop-nostd`, by the ledger's owner rule of the heap job
(`deploy/size_ledger.json`), named symbols only:

| body | bytes | fate |
|---|---:|---|
| `CountedByteCells::in_use` | 153 | stays: a step of its own (section 5) |
| `LentByteCells::claim` (the flag walk `claim_cell` and its hint inlined) | 148 | goes: a pool's take |
| `CountedByteCells::claim` | 78 | stays: a step of its own (section 5) |
| `LentByteCells::release_at`, `ByteBuf`'s drop of a flag | - | goes: a pool's give |
| `LentByteCells::in_use` (the walk of the flags), `CellRecord`, `shape_of` | - | goes: the pool's held count and record |
| `HeapByteCells`, `HeapCells` | - | stays: one task's cells on the heap, no free list |
| `process_pool::Pools` | - | stays: it is a `ChunkTable` already |
| `object_slot::Lender` | 409 | stays: the session a place goes back to, not a store |
| `process_pool::Reserved::region` | 357 | stays: the reservation of the region, not a store |

`object_slot::Lender` and `process_pool::Reserved` are on the register's list of `WW-H`'s
deletions and are not deleted by it. The store under `Lender` is the session's `PicoPlaces`,
whose tables are `LentByteCells` (`crates/wz-capi-pico/src/session_places.rs`): they become pools by
this step, and `Lender` keeps the session it hands a place back to.

## 2. The structure

A class of the shared store (`wz_heap::chunks::SharedChunks`) keeps its free list as `ChunkPool`
does: the head names the first free chunk, and each free chunk's link names the next as the
distance past the chunk after it, so a span of zeros is every chunk free in order. The span is
one layout in every form: a 16-byte record (the head, the held count, the chunk size, the count),
the links, and the chunks from the next multiple of sixteen. Sixteen is the arena's alignment and
a cell's, so a lent table's cells start where they started behind the flags.

- **The head.** One word, the first free chunk and a tag that every change of the head adds one
  to. A class reached by one task (a build with no threads) keeps it in a `Cell<u32>`. A class
  whose chunks are given back on any thread keeps it in the target's widest atomic word
  (`NativeHead`): an `AtomicU64` of the chunk in 20 bits, the held count in 20 and the tag in 24,
  or an `AtomicU32` of the chunk in 16 and the tag in 16 with the held count beside it. The take
  and the give are one body over the forms (`HeadWord`), which `byte_cells::CellFlag::Head` names.
- **Where a link lies.** Beside the chunks, in every form: a take that read the head may read the
  link of a chunk another thread has just taken and is writing, and in the chunk that read races
  the holder's plain writes. A link is as wide as the kind of class says (`LinkWord`), chosen at
  build: a byte names up to 255 chunks, two up to 65,535, four above, and a take or a give reads
  that one width with no branch. The byte cells' tables are counted by the session's limits, not
  by the build, so they take two bytes a cell (`byte_cells::CellLink`, at most 65,535 cells). The
  link of a held chunk is all ones, so a give of a chunk not held changes nothing.

The take reads the head, reads the link of the chunk it names, and swaps the head to the next
chunk with its tag moved on. A failed swap reads again. The give writes the head it read into the
link of the chunk it gives, and swaps the head to that chunk with its tag moved on. The held count
is in the head's word or beside it, added to by a take and taken from by a give. It is read for the
reports only, so the flag walk that counted the cells is gone.

What only a holder alone takes stays a `&mut` method of the pool: a chain (`take_chain`,
`give_chain`), a share (`reserve`, `release`) and the commit of pages a take reaches
(`commit-rows`). A table of several threads is committed whole.

## 3. The memory orders, and why

- **Give, the swap: `Release`.** The holder's writes to the chunk come before the swap that
  makes the chunk free. The take that finds it acquires them, so the next holder never reads a
  write of the last one after its own.
- **Give, the link's store: `Relaxed`.** It is published by the swap's `Release` after it. A
  take reads it only after an `Acquire` read of a head that names the chunk.
- **Take, the head's load and a failed swap: `Acquire`.** The link read next is the one the give
  stored before its `Release` swap that wrote this head.
- **Take, the swap: `Acquire`.** It reads from the last write of the head, whose `Release` the
  chunk's last give made. That is the edge that hands the chunk's bytes to the new holder.
- **The link's load: `Relaxed`.** It is ordered by the head's `Acquire` load before it. Read too
  late, it is a value of a newer give, and the swap then fails on the tag.
- **The held count: `Relaxed`.** It orders nothing; the reports read it as a gauge.

## 4. The tag

The tag is what makes a stale link harmless. A take reads the head `(k, t)` and the link of
`k`. If other threads then take `k`, take its next, and give `k` back, the head is `k` again
with a link that is no longer the one read. The head's tag has moved past `t`, so the swap fails
and the take reads again. The tag of the 64-bit head is 24 bits: a swap succeeds on a stale read only if
the head changed a multiple of 2^24 times between the take's read and its swap, and a class of
that head has at most 2^20 - 1 chunks.

A target with no 64-bit atomic (a Cortex-M core) still has threads, an RTOS's, so it takes the
atomic form too, in an `AtomicU32`: the first free chunk in the low 16 bits and the tag in the high
16. A class of that head has at most 65,535 chunks, which its span refuses past (`HeadWord::MOST`,
held by a const assertion against the half). Its window is narrower: a stale swap succeeds only if
a take is preempted between its read and its swap while the other threads change the head a
multiple of 65,536 times and leave it naming the chunk the take read. The `Cell` form is for a
build with no threads at all (a one-thread build), never for a target because it lacks the wide
word.

## 5. What each holder becomes

- **The byte cells** (`byte_cells`). `ByteCells` and `LentByteCells` are a class of the shared
  store over the span they lie in, a `static` one too. A cell is a chunk. `ByteBuf` holds the
  class and the chunk rather than a flag, and its drop gives the chunk back. `CellFlag` names the
  head's form. `CountedByteCells` keeps its counts as it is (owner ruling, 2026-12-17): a cell's
  distance kept in its `CellHead` is measured as a step of its own after this one.
  `HeapByteCells` is one task's cells on the heap and keeps no free list.
- **The session's places** (`PicoPlaces`). A table of a row is a pool in the `Cell` form: the
  places are claimed and given back under the session's lock (`Session::with_places`).
- **The process pools, the advanced caches.** Unchanged in what they call. Their pools take the
  `Cell` form, and the free list's body is the one the byte cells take.

## 6. What changes that is not a deletion

- **Order.** The flag walk took the cell no claim had held for longest, from a hint. The free list
  takes the cell given back last. Nothing read the order: the hint's own comment says it decides
  nothing. The test that held it, `a_claim_goes_round_to_a_free_cell_before_the_last_one_taken`,
  becomes one of the free list's order.
- **RAM.** A table keeps a link of two bytes a cell where it kept a flag of one, and its record
  stays 16 bytes; the links end at the next multiple of sixteen, so a table of up to eight cells
  is the bytes it was in every form, and a larger one a byte a cell more, to sixteen. A `static` table writes its shape at its first claim, so its bytes stay zero and
  it stays in `.bss`.
- **Code.** The take and the give are a loop of a load, a read and a swap. The flag walk, the hint
  and the count's walk go (section 1).

## 7. The tests

The free list's tests run in the crate that holds `chunks` after the move. The model searches run
under the repository's model checker (`wz_host_sync::model`, `check` and `scope`). It searches the
schedules of the threads and the stores each atomic load may read (C11 orders, as `loom`), so a
weaker order than section 3's is a schedule it finds. The crate takes a `model` feature that
swaps its atomics for the checker's, as `wz_session_core::atomic` does.

| test | what it asserts | turned red by |
|---|---|---|
| two threads never take one chunk (model) | two threads each take from a pool of two; both are answered and the two chunks differ; after both give, the pool holds two free | a take whose swap is a load and a store |
| a stale head is refused by its tag (model) | one thread takes; another takes two and gives the first back; no chunk is held by two holders at once, each holder marking its chunk in a flag of the test | a swap that compares the chunk without the tag |
| a give on another thread hands its writes to the next take (model) | a thread writes a word in its chunk and gives it; the take on the other thread that answers the chunk reads that word | the give's swap `Relaxed`, or the take's |
| the held count is the takes less the gives (model) | after the threads join, the count is what they hold | a count written with a load and a store |
| a zeroed span is every chunk free in order | a pool laid over zeros answers its chunks first to last, and the atomic form's links are zero | a laid link that is not zero |
| the chunk given back last is taken first | the order of section 6 | a take that skips the head |
| a pool refuses when every chunk is held, and a wrong give changes nothing | the refusals of today's `ChunkPool` tests, in both forms | a give of a place that is no chunk's start accepted |
| a byte cell is a chunk | a `ByteBuf` claimed, dropped and claimed again is the same chunk; a counted cell is given back by its last holder alone | the drop of a counted buffer giving the chunk before its last holder |

## 8. Order

1. The pool lane moves `chunks` under `wz_heap`. It lands first.
2. On that tip: the head's two forms, the links beside the chunks of the atomic form, and the
   section 7 tests. No holder moves yet. Measured: an image grows by nothing it does not take.
3. The byte cells and the session's places take the pool (section 5), and the bodies of section 1
   are deleted. Read in the four images, and it lands at 0 or below in each.
4. `link_cells`' heads (`lent_head`, `heap_head`) on the same pool. Read on its own.

The session image's own block (`image::take_block`, `take_tail`) is not part of this note. Its
size is read from the measurement that separates the open's write from what came before it. The
static blocks of a build with no host pages go last. No measured image links them, so their step
measures 0.

## 9. Closed at step 4

Read on 2026-12-17 in `pico-api-coop-nostd` at the tip of step 3, function bytes of every body of
`wz_heap::chunks` the image links, each once:

| body | bytes | a merge of the pool into the shared class |
|---|---:|---|
| `chunks::give_place` (a table's give by place) | 220 | half stays: the class of a place is the table's to find |
| `ChunkPool::take_chain` | 218 | stays: a chain is its holder's, written over any take |
| `SharedChunks<AtomicU64>::give_place` | 211 | stays: the one give |
| `SharedChunks<AtomicU64>::take_place` | 189 | stays: the one take |
| `ChunkPool::give_at` | 57 | goes |
| `ChunkPool::give_chain` | 56 | stays: as `take_chain` |
| `ChunkSpan::after` | 51 | stays: a chain's walk |
| `ChunkPool::step_along` | 39 | goes |
| `ChunkPool::take_at` | 39 | goes |
| `ChunkSpan::bytes`, `ChunkPool::bytes` | 59 | stays: a holder's read |
| `chunks::take` | 31 | goes |
| total | 1,170 | about 300 go |

A pool on the shared class takes the atomic form of its head where the byte cells do, so the
links lie beside its chunks (section 2): two bytes a chunk and a 16-byte record a class more RAM
than a pool that links its free chunks through their first bytes, which a chunk held writes over.
A pool's share (`reserve`, `release`) is a second head over the same chunks, which a record
placed by its span cannot name, and the pages a take commits (`commit-rows`) have no form in the
shared class. About 300 bytes for that RAM does not pass the judgement of a whole replacement
(owner, 2026-12-17), so steps 5 and 6 are withdrawn and the replacement ends at step 4:
`deploy/size-steps/register/WW-H.toml` states it, and `WW-H1` and `WW-H2` carry what landed.
The heap area of api-coop-nostd stays above 3,200 by this structure. What is left of it is read
again, owner by owner, in `docs/size/steps/one-give-of-objects.md`.

## 10. The verdict of steps 1 to 4

Read on 2026-12-17 whole, the tip of step 4 (49e90ef42c) against the commit before step 1
(dd18a6457f), no merge between, in the four images: nostd +240 (text +256, rodata -16), pdef -88,
api +496 (text +512, rodata -16), ship -584; RAM 0 in each. nostd and api grow, so by the rule of
a whole replacement (its cell less, no old path beside the new) the replacement fails its verdict,
and what grew is its debt, `deploy/size-steps/register/WW-H3.toml`.

The bodies, by symbol (the explain report, which counts an inlined body with its owner, was not
read at this tip). `chunks` moved from `wz_session_core` to `wz_heap` whole, its bodies byte for
byte, so its rows are left out.

| body | nostd | api | pdef | in the heap cell |
|---|---:|---:|---:|---|
| `SharedChunks::take_place`, `give_place` (new) | +244 | +400 | +402 | yes |
| `LentByteCells::claim` (now inline, a take of the class) | -147 | -148 | -148 | yes |
| `link_cells`' `lent_head`, `heap_head`, `give_back`, `let_go`, `release` | -20 | -20 | +3 | yes |
| `object_slot::Lender::give_back`, `lend_into` | | -149 | | yes |
| heap cell | +77 | +83 | +257 | |
| `drive::fragment_in_face` and its walk's closure, now out of line | +280 | +250 | | no |
| `MemberRejoin::hand`'s walk's closure, now out of line | | +351 | | no |
| `group_step`, `StepReads`, `RejoinPair::fragment` | | +99 | | no |
| `bounded::Placer::cells_record`, `drop_row` | +32 | +57 | | no |
| a link's drop (`LinkBody`), `slotted`, `place_session`, the rest | -144 | -384 | -302 | no |
| total | +245 | +456 | -45 | |

So the heap cell itself grows by the free list's take and give over the claims they deleted (+77
nostd, +83 api), and the rest is its callers: where a rejoin claims its buffer (`fragment_in_face`
for a face, `MemberRejoin` for a group's member), the claim's take is now inline and the walk of
the rejoined message moved out into a closure of its own, about 280 B in nostd and 600 in api.
Taking the claim out of line again was tried and grew the callers more (api +432 over its parent),
so the debt is the walk's place, not the claim's. Steps 1 and 2 measured +864 nostd and +968 api
at their tip; if that tip is read against the same base, step 3 (`WW-H2`, the link cell's
one-word claim) took about 620 nostd and 470 api back.

## 10. Who is told that a slot was given back twice

`ChunkPool::give_at` kept a mark in the chunk given back and read it at the next give. The bytes it
read were the last holder's, or no one's where the pool was laid over memory not cleared, so the
read was of bytes never written. The mark, its walk of the free list and `step_along`, `ready`,
`free_after`, `on_free_list` are deleted. A pool and a table refuse what they can tell of
themselves: an index of no chunk, a place of no chunk's start, a pool that holds none.

The callers, counted by `grep -rnE "process_pool::give_back|ChunkTable|ChunkPool" crates`:

| caller | what it holds | can it give twice |
|---|---|---|
| `wz_capi_pico::process_pool::Pools::give_back`, the one holder of a `ChunkTable` | a place handed in by the three below | as they do |
| `object_slot::give_back_laid` | an object behind a handle of the program's, or a `Slot` or `Placed` dropped | yes: a handle is the program's to copy |
| `cancellation::give_back_token` | a token's lodging, given back by its last count | no: the count ends once |
| `bytes::give_back_block` | a payload's block, in the arena and no chunk | no: the block's count ends once |

`ChunkPool` is private to `wz_heap` and has no holder but the table. So the program's handles reach
the chunks through one door, and the question is asked there, in every library: the pools keep one
bit for each slot, set when the slot is handed out, and a slot whose bit is not set is refused with
nothing changed. The table finds the chunk of the place once and asks of it before it changes
anything (`ChunkTable::give_place`). The bits lie after the slots and before the payload arena, outside
every slot, so no holder writes one and no byte of a slot is read. They take one byte for each eight
slots, rounded up to a slot's alignment, in the one block the pools are reserved in. Past the arena
they would take no rounding and a page: the laying writes the arena's first bytes and not its last,
so a host's first object would touch the block's last page for the bits alone.
