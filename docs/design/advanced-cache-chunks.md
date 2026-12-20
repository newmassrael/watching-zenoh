# Advanced cache in chained chunks (design C2)

Status: superseded, 2026-12-20, by `docs/size/steps/adv-kept-sample.md`: a kept sample is one block
of an arena, and no sample lies in a chain of chunks. What this note read of upstream (section 1)
stands.

The note as it was before code. Figures marked [measured] are
read from the size ledger's explain of `pico-api-coop-nostd` at origin/main `8e0b3c7fac`
(the advanced job, `deploy/size_ledger.json`). Figures marked [estimate] are this note's, read
from the bodies they name. They are what the finished step is measured against, not results.

## 1. What upstream does, read to the line

Each cache owns its own queue and bounds it by its own depth. No cache lets another's samples go.

- zenoh 1.10.2: `zenoh-ext/src/advanced_cache.rs` @ `cache: Arc<RwLock<VecDeque<Sample>>>,`
  (one queue per cache) and @ `if queue.len() >= self.max_samples.get() {` (its own depth
  only).
- zenoh-pico: `vendor/zenoh-pico/src/collections/advanced_cache.c` @
  `_Z_RETURN_IF_ERR(_z_sample_ring_init(&cache->_cache, options.max_samples));` (one ring per
  cache) and @ `_z_sample_ring_push_force_drop(&cache->_cache, s);` (its own ring only).
- zenoh-pico caches before it sends, and a failed cache add is logged and the put still goes
  out: `vendor/zenoh-pico/src/api/api.c` @ `res = _ze_advanced_cache_add(cache, &sample);`.
  A sample's memory is a heap block per sample (`advanced_cache.c` @
  `_z_sample_t *s = (_z_sample_t *)z_malloc(sizeof(_z_sample_t));`).

wz today keeps every cache of a session in one ring of variable-length records
(`crates/wz-ext-pubsub/src/advanced_cache/ring.rs`). A new record that finds no room lets
the ring's oldest record go, whichever cache kept it. That departs from both presets: a cache can
lose its samples to another cache's puts.

## 2. The structure

The textbook form for a bounded store of variable-length messages without a heap is a pool of
fixed-size chunks, each message a chain of them. This is BSD's mbuf cluster chain and lwIP's
pbuf pool.

- **The block table.** The session's cache memory is the cache's class of a table of fixed chunks,
  laid out by the open (section 3). Today the cache ring is one cell of `ADVANCED_CACHE_BYTES`
  (`crates/wz-capi-coop/src/engine.rs` @ `cache: Option<LentByteCells>,`). Chunks of one size
  never fragment the table: any free chunk serves any request.
- **A cache.** A cache is its queue: the index of its first and last sample, how many it holds,
  and its depth. The queue lies in one chunk of the table, taken at the declaration, so
  `CacheRows` stays plain data of the publisher's row (the chunk's index, the depth, the reply
  QoS). A declaration that finds no free chunk is refused with `Z_ERR_SYSTEM_OUT_OF_MEMORY`,
  as a ring too short for one record is refused today.
- **A sample.** A sample is a chain of chunks:
  - The first chunk holds the link to the next sample of its cache, the link to its own next
    chunk, and the sample's fixed header: kind, flags, lengths, time and zid, source id and
    number, and the handle of a buffer of shared memory when there is one.
  - The variable parts follow as one byte stream across the chain: encoding schema, payload,
    attachment.
  - The key is not stored. Every sample of an advanced publisher's cache is on the publisher's
    key, which the publisher's row already holds (`crates/wz-capi-pico/src/advanced_block.rs`
    @ `key: Option<Retained>,`). The answer is handed the key by its caller.
- **Keep and evict.** A sample takes `ceil(len / payload_of(C))` chunks.
  - Past its depth, a cache gives the chunks of its own oldest sample back to the table.
  - For room, a cache under `Overflow::EvictOldest` gives its own oldest samples' chunks back,
    and never another cache's.
  - Nothing moves: a sample is written once where its chunks lie and read there. No byte is
    moved to close a gap.
  - The waste is less than one chunk per sample, plus the chain links.
- **Admission.** The put asks its cache before it takes a time or a number, as it does today
  (`CacheStore::check_room`, `SampleKeep::check_room`).
  - The admission counts the chunks the sample needs and lets the cache's own oldest go until
    that many are free.
  - It holds those chunks for the put, by claiming them into a reserved chain the keep fills.
    So no other cache's put can take them between the admission and the keep, and a sample
    that was sent is kept.
  - A put that fails after its admission gives the reserved chain back (`withdraw`).
  - This is zenoh-pico's order, cache before send, with the room taken before the send rather
    than after.
- **Lent bytes.** A cache over bytes a program lent it (`CacheMemory::lent`) lays the same table
  in those bytes, its queue in one chunk.
  - It runs the same queue code over its own table.
  - `Overflow::RefuseNew` refuses at the admission when the cache holds its depth or the table
    lacks the chunks, letting nothing go.
  - The two forms are one cache in one kind of memory (`CacheIn`, `CacheMemory`), differing only
    in whose bytes it lies over (`docs/design/abi-places-at-the-facade.md` section 3.6).
- **Answer.** The answer walks its own queue, oldest first, twice: count, then reply. It is as
  today (`answer_from_ring`) but over one cache's chain, with no walk past other caches'
  records.
  - Each reply's schema, payload and attachment are a chain's bytes, not one slice. So the reply
    path takes a gathered run of bytes (section 4).
- **The subscriber's hold-back** is a table of chunks of its own (section 9) and keeps each
  source's held samples as a chain of records in it (section 4,
  `advanced_subscriber/held.rs`). Where the host lends a span, the table is laid over that
  span. Otherwise the declaration reserves `HOLD_BACK_CHUNKS`
  (`ADVANCED_SUBSCRIBER_PENDING_BYTES` in whole chunks) of the session's table whole
  (`ChunkPool::reserve`, section 10), and the undeclare releases them. A table with too few free is
  refused by name (`HostError::HoldBackSpent`). A build with no table and no heap refuses the
  declaration.
  - The reserved chunks leave the parent's free list for the new table's, and the parent counts
    them held. Only the new table hands them out, and only `ChunkPool::release` takes them
    back, so no cache and no other subscriber reaches them. A table is neither `Clone` nor
    `Copy`, and `reserve`'s answer is `must_use`.
  - The session's plan counts the shares: the table is `ADVANCED_CACHE_BYTES` and
    `HOLD_BACK_BYTES` for each of `MAX_ADVANCED_SUBSCRIBERS` (`SessionRows::kind_rows`).

## 3. The block table's API (fixed by the heap lane, branch size-chunks-1207 at `a5b5e5987a`)

`wz_session_core::chunks::ChunkTable<N>` (`f35d61a125`) is one table of fixed chunks in `N`
classes (`ChunkClass { size, count }`), laid over a span by `over(base, &classes)`. It writes
nothing into the span when it is laid. The process pools take from one instance in the process's
memory (`a5b5e5987a`). The session's caches take from another in the session's arena, laid at
the open where the cache ring lies today (`ArenaPart::CacheRing`). Nothing is taken after the
open.

The cache's calls below are now a pool's, with no class (section 10): `take()`,
`take_chain(bytes)`, `free()`; the cache's class is the pool.

| call | what the cache uses it for |
|---|---|
| `ChunkId` | an index across the table; a chain's links and a queue's ends are ids |
| `class_for(bytes)` | the cache's class: the smallest class with chunks that holds a sample's fixed header and one byte |
| `take_in(class)` | the chunk a cache's queue lies in, taken at the declaration; none refuses the declaration |
| `take_chain(class, bytes)` | a sample's chain, all or nothing, taken at the put's admission |
| `free_in(class)` | how many chunks of the class are free, kept by the table; the admission reads it to refuse before letting anything go |
| `give(id)`, `give_chain(head)` | a queue's chunk at the retraction; an evicted or withdrawn sample's chain |
| `chained(id)`, `next(id)` | a chunk's bytes past its link, and the chain's next chunk; the answer hands them to the gathered write (section 4) |
| `over(base, &[ChunkClass { size, count: len / size }])` | the same table over bytes a program lent (`CacheMemory::lent`) |

A free chunk's first word names the next free chunk and a taken chunk's names its chain's next
one, so the table keeps no bytes beside its chunks. The table is `&mut self` throughout with no
atomics: the session's table is reached only under the session's cache lock, as the ring is today
(`with_cache_bytes`), and a lent cache's under its own lock. So the port's
`with_cache_bytes(&mut [u8])` becomes a call handing the table itself.

**The cache's class.** There is no setting of the cache's own. The session's plan derives the
class where it lays the table, in one place (the arena's plan):
- size = a sample's fixed header at its longest (80 bytes, the table's link included), plus 16
  bytes of its stream, rounded up to eight: 96 bytes, or 104 where a sample may be a buffer of
  shared memory. A sample of the reference payload (15 bytes) lies in one chunk; a chunk of the
  header and one byte would chain every sample past eight bytes into two;
- count = `ADVANCED_CACHE_BYTES / size`, plus one chunk per cache for its queue.

Every consumer asks the table for the class (`class_for(header + 1)`), so the lent table and the
session's agree by the same rule.

## 4. The reply path's gathered bytes

`AnswerParts::keyed_meta(key, payload: &[u8], meta)` and `ReplyMeta`'s schema and attachment
take one slice each (`crates/wz-session-core/src/query_sink.rs`).

- A gathered form, `ByteRun<'a>`, is either one slice or a walk of a chain's slices with its
  total length.
- It lets the encoder write a length and then the parts in order, as the wire lays a payload
  out.
- The coop engine's reply sink is the one `ReplyOut` the pico library uses. It gains the
  gathered write.
- A sink that cannot gather (a test's, a runtime's) is handed a slice form only, which every
  existing caller keeps.

This is the one change outside the advanced crates. It is internal: no `z_*` or `zext_*` symbol,
header, error code or layout changes.

Every consumer reads the gathered form through one pair of out-of-line bodies, `RunRef::each` and
`RunRef::copy_into`: one slice is a run of one piece, and no consumer keeps a second path for it.
The subscriber's hold-back uses the same chunks and the same chain body (`ChunkSpan`, `ChainRun`),
by the coordinator's decision of 2026-12-08, which replaces the ring it kept until then. A held
sample goes on as its runs (`WalkedSample`, `Delivery`), each part one slice or a walk
across chunks, the way upstream `ZBytes` lends a fragmented payload. It is gathered once, and
only at a door that must hand one slice on: the pico library copies it into a block of its
payload pool, and the Rust door into a sample of its own (`Delivery::with_view`,
`into_sample`). A record of one chunk is lent where it lies. A record taken out of its chain is
read only through its token (`Kept`): who holds the token reads it with no lock and lets it go
once.

## 5. Settings

- No new setting: the cache's class is derived by the session's plan (section 3).
- `ADVANCED_CACHE_BYTES` keeps its name and meaning, the bytes a session reserves for its
  caches at its open. Its reason's arithmetic is restated in chunks. Ten samples of the
  reference (a 15-byte payload, no key stored) take one chunk each: with the queue's chunk, 11
  chunks of 96 bytes and the table's 40-byte head, 1,096 bytes. The default stays 1,712, which
  holds the head and 17 chunks.
- `zext_history_storage_size(samples, sample_bytes, out)` keeps its contract (the coordinator
  agreed): the bytes lent storage takes for `samples` samples of at most `sample_bytes` each.
  - The question is the program's, not the table's.
  - The same storage serves the subscriber's hold-back, which stores a key per sample. So a
    sample's bytes counted with its key bound both uses.
  - Only the number it answers changes, by the chunk arithmetic: no break.

## 6. Constraints this step keeps

- Public ABI (owner, 2026-12-07): it may change where the changed form is the right one.
  - Such a change is recorded in `abi_register` as a meaning or a break, with headers, docs and
    C examples matched on the same branch.
  - This design changes none: the history storage contract is kept (section 5). Every other
    change is inside the library.
- No pico or Windows release size grows at any landing. The steps below land as one branch
  whose sum shrinks the advanced job, or not at all.
- No heap after open: the table is laid by the open; keep, evict, answer and withdraw take
  nothing.
- Behaviour changes, stated in the commit body and in the upstream-parity row:
  - A cache never loses a sample to another cache's put.
  - A put whose cache cannot make room from its own samples is refused before it is sent, as
    today for a record past the whole ring.
- A step that changes the pico path reports the `wz-capi-pico` named tests and the C example
  run on it.

## 7. Steps (one branch, one landing)

| step | what | removes | adds |
|---|---|---|---|
| T1 | the chunk table (section 3), the heap lane's `f35d61a125`, landed first | | |
| T2 | the chained cache: queue, keep, admit, withdraw, evict, answer over one table | | one module, `advanced_cache/chunks.rs` |
| T3 | gathered reply bytes (section 4) in the reply encoder and the coop sink | | `ByteRun` and the gathered write |
| T4 | `CacheRows` and `LentCache` over T2; `advanced_block` passes the publisher's key to the answer | `MadeStore`/`CacheOf` two-arm code where the forms now agree; the ring's cache paths (`live` and `forget` owner walks, `Room::Bounded`/`Within`, `room_ahead`), per-record keys | |
| T5 | the plan's cache class (section 3), `ADVANCED_CACHE_BYTES`'s reason, the parity row | the ring's cache span (`CacheSpan`, `CacheRing`) | the class's derivation |

`[estimate]` The advanced job's cache side today is ring 8,179, of which about 5,500 is the
cache's rather than the hold-back's, plus advanced_cache 2,264 and lent 1,318 `[measured]`.
T2 and T4 replace the cache's ring paths and the two-form handling with one queue over one table.
T3 adds the gathered write to the reply encoder. The branch is measured before it is sent; a sum
that grows is not sent.

## 8. Tests

- One cache filling the table leaves another cache's samples standing: red if the eviction
  lets another cache's chunks go.
- Declaring and retracting caches between two that stay, again and again, keeps declaring at the
  same total: red if a retraction does not give its chunks back.
- A sample of `k` chunks wastes less than one chunk: red if a chain takes a chunk more than its
  length needs.
- The room an admission took is held for its put: red if another cache's admission takes it.
- A put refused at its admission sends nothing and lets nothing go: red if the cache's own
  samples go before the refusal is known.
- A sample written across chunks is answered whole, with each of its parts: red if a part is cut
  at a chunk's end.
- The pico library's named tests of the advanced publisher and its cache (`wz-capi-pico`), and
  the C example that recovers from a cache, run on the branch. Their results are part of the
  report.

## 9. One chain for the cache and the hold-back

Coordinator decision of 2026-12-09: a cache's samples and a source's held samples are the same
thing, records that are each a chain of chunks, so one list serves both. `Chain`
(`advanced_cache/chunks.rs`) is a record list: the first record, the last, and how many. Each
record links the next through the word after the table's link (`SAMPLE_NEXT`). It links after a
record, pushes, unlinks and pops for both roles. A cache keeps its chain in its queue's chunk,
and a source keeps its chain in its row. Both write a record with `write_record` and read it with
`read_record`. Two things differ: the order records are linked in (a cache appends, a source
inserts by sequence number or time), and the words a record keeps beside its header (a held
record keeps its key's length).

**Whether the hold-back needs chunks apart from the session's table.** No chunk is read by both
roles, but the table is used by both at once on one path: the session's own get, answered by its
own advanced publisher's cache.

- The cache's answer runs under the table's lock: `crates/wz-capi-pico/src/advanced_block.rs` @
  `.with_cache_table(&mut |table| cache.answer(`, and the lock is
  `crates/wz-capi-coop/src/engine.rs` @ `let mut held = self.cache.lock();`.
- A reply to the session's own get goes to the get's callback at once, on the same thread:
  `engine.rs` @ `if generation == query::LOCAL_QUERY {` and
  `self.deliveries.within(|_| call.hand(reply));`.
- That callback walks the subscriber's machine there: `advanced_subscriber/host.rs` @
  `shared.walk(Entry::Reply { tag: 0, reply });` and `engine.rs` @
  `unsafe { machine.walk(entry, now_ms) }`. The machine holds the reply back
  (`Held::hold_in`), copying its parts out of the cache's chunks into chunks it takes.

So a take under the table's lock on that path would wait on the lock its own caller holds.

Two forms were weighed:

- A. The hold-back takes from the session's table under its lock, and the answer hands each
  reply on only after it lets the lock go. Each reply would then have to be copied out first,
  into memory as long as the longest reply, or its chunks pinned past the lock against the
  eviction of another put. Refused: it costs a buffer per answer, or a pin the cache's
  eviction must honour.
- B. Chosen. The hold-back's chunks are a table of its own. `ChunkPool::reserve` moves
  `HOLD_BACK_CHUNKS` of the session's free chunks onto the free list of a one-class table over
  the same span. Only the hold-back takes from that table, with no lock, and
  `ChunkPool::release` gives the chunks back. A span a host lends becomes such a table too
  (`lent_table`). So the sharing has no type of its own: the one chain runs over a table in
  both roles, the cache over the session's table under its lock and the hold-back over its own.

## 10. One class of chunks, the unit every table is made of

Coordinator decision of 2026-12-09. The caches and the hold-back read one class of chunks, but
every step they took went through a table of `N` classes: find the class an index lies in, then
where in it, and ask the class index on every take, count and give. A cache took its class from
`class_for` and kept asking `free_in(class)`, `take_chain(class, ..)` and `class_of(id)` for a
table that has one class.

Three forms were weighed:

- A. Lay a record in one run of chunks that lie together, so every part of it is one slice.
  Refused: it brings back the outside fragmentation the chain removed (section 2). A put would
  be refused, or a cache would let more of its own go, while enough chunks are free but no run of
  them is long enough. That is a change of behaviour, and size comes after correctness.
- B'. A pool of one class for the caches beside the table of `N` classes. Refused: the same
  free-list steps would be written twice.
- B. Chosen, the slab form. `ChunkPool` (`wz-session-core/src/chunks.rs`) is one class: where
  its first chunk lies, the size and count of its chunks, its first free chunk, how many are
  held. Its take and its give are the only bodies over a free list. A chain taken and given whole,
  and a share reserved and released, are written once, on the pool. `ChunkTable<N>` is `N` pools
  and the index of each pool's first chunk among the table's. It finds the pool an index or a
  place is of and hands the step to it. The caches and the hold-back hold a pool
  (`CacheTable = ChunkPool`) and name no class anywhere on their path. The process pools keep
  `ChunkTable<N>` as they were.
- A chain's links are its pool's own indices, so a chain belongs to a pool and never to a table.
  A table hands out single chunks alone.
