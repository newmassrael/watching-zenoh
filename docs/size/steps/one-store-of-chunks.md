# One store of chunks: a free list both a lock and no lock take from

The register's step `WW-H` (`deploy/size_register.toml`), owned by `session-open-s1c-1216`. The
ruling (c9, 2026-12-17) is that the one store of fixed blocks is `ChunkTable`
(`wz_session_core::chunks`), moved under `wz_heap` by the pool lane. `BlockPool` becomes
`take_block` and `give_block` over it. This note is the second half: the byte cells' claims
are taken from the same free list, and the body of that list serves a holder behind a lock and a
holder with none.

## 1. What goes, and what stays

Read at `7ae8f21e7a` in `pico-api-coop-nostd`, by the ledger's owner rule of the heap job
(`deploy/size_ledger.json`), named symbols only:

| body | bytes | fate |
|---|---:|---|
| `CountedByteCells::in_use` | 153 | goes: the pool keeps a held count |
| `LentByteCells::claim` (the flag walk `claim_cell` and its hint inlined) | 148 | goes: a pool's take |
| `CountedByteCells::claim` | 78 | goes: a pool's take |
| `LentByteCells::release_at`, `ByteBuf`'s drop of a flag | - | goes: a pool's give |
| `HeapByteCells`, `HeapCells` | - | goes: a pool over one heap block |
| `process_pool::Pools` | - | stays: it is a `ChunkTable` already |
| `object_slot::Lender` | 409 | stays: the session a place goes back to, not a store |
| `process_pool::Reserved::region` | 357 | stays: the reservation of the region, not a store |

`object_slot::Lender` and `process_pool::Reserved` are on the register's list of `WW-H`'s
deletions and are not deleted by it. The store under `Lender` is the session's `PicoPlaces`,
whose tables are `LentByteCells` (`crates/wz-capi-pico/src/session_places.rs`): they become pools by
this step, and `Lender` keeps the session it hands a place back to.

## 2. The structure

A `ChunkPool` keeps its free list as it does today: the head names the first free chunk, and
each free chunk's link names the next as the distance past the chunk after it, so a span of zeros
is every chunk free in order. Two things change.

- **The head.** It becomes one 64-bit word: the first free chunk in the low half and a tag in the
  high half, which every change of the head adds one to. A pool reached by one holder at a time
  (`&mut`, or behind its owner's lock) keeps the word in a `Cell`. A pool whose chunks are taken
  and given by several threads at once keeps it in an `AtomicU64`. The take and the give are
  one body over the two forms, as `byte_cells::CellFlag` is today for the flags.
- **Where a link lies.** In the `Cell` form, in the chunk's first bytes, as today: no holder of a
  free chunk exists. In the atomic form, in an array of `AtomicU32` beside the chunks, laid at
  the head of the span. A take that read the head may read the link of a chunk another thread
  has just taken and is writing. In the chunk that read races the holder's plain writes, which the
  memory model makes undefined however the compare-and-swap ends. Beside the chunks, it is
  an atomic read of a word no holder writes.

The take reads the head, reads the link of the chunk it names, and swaps the head to the next
chunk with its tag moved on. A failed swap reads again. The give writes the head it read into the
link of the chunk it gives, and swaps the head to that chunk with its tag moved on. The held count
is a word beside the head, added to by a take and taken from by a give. It is read for the reports
only, so the flag walk that counted the cells is gone.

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
and the take reads again. The tag is 32 bits: a swap succeeds on a stale read only if the head
changed a multiple of 2^32 times between the take's read and its swap.

A target with no 64-bit atomic (a Cortex-M core) still has threads, an RTOS's, so it takes the
atomic form too, in an `AtomicU32`: the first free chunk in the low 16 bits and the tag in the high
16. A class of that head has at most 65,535 chunks, which its span refuses past (`HeadWord::MOST`,
held by a const assertion against the half). Its window is narrower: a stale swap succeeds only if
a take is preempted between its read and its swap while the other threads change the head a
multiple of 65,536 times and leave it naming the chunk the take read. The `Cell` form is for a
build with no threads at all (a one-thread build), never for a target because it lacks the wide
word.

## 5. What each holder becomes

- **The byte cells** (`byte_cells`). `ByteCells`, `LentByteCells` and `CountedByteCells` become
  a `ChunkPool` over the span they lie in. A cell is a chunk. `ByteBuf` holds the pool and the
  chunk rather than a flag, and its drop gives the chunk back. The counted cells keep their
  `CellHead` at the start of the chunk, which is the holder's while the chunk is held, and the last
  holder of the count gives the chunk back. `CellFlag` names the head's form, `Cell` or atomic, where it now
  names the flag's. `HeapByteCells` is a pool over one block of the heap.
- **The session's places** (`PicoPlaces`). A table of a row is a pool in the `Cell` form: the
  places are claimed and given back under the session's lock (`Session::with_places`).
- **The process pools, the advanced caches.** Unchanged in what they call. Their pools take the
  `Cell` form, and the free list's body is the one the byte cells take.

## 6. What changes that is not a deletion

- **Order.** The flag walk took the cell no claim had held for longest, from a hint. The free list
  takes the cell given back last. Nothing read the order: the hint's own comment says it decides
  nothing. The test that held it, `a_claim_goes_round_to_a_free_cell_before_the_last_one_taken`,
  becomes one of the free list's order.
- **RAM.** A cell of the atomic form keeps a 4-byte link beside it where it kept a 1-byte flag, 3
  bytes more a cell, in the host libraries of several threads. A cell of the `Cell` form keeps
  its link in itself and no flag, 1 byte less a cell. The MCU images are of that form.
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
