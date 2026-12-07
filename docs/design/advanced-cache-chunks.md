# Advanced cache in chained chunks (design C2)

Status: design, fixed before code. Nothing below is built yet. Figures marked [measured] are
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

- **The block table.** The session's cache memory is a class of `N` chunks of `C` bytes in the
  session's one table of fixed chunks, laid out by the open (section 3). Today the cache ring is
  one cell of `ADVANCED_CACHE_BYTES` (`crates/wz-capi-coop/src/engine.rs` @
  `cache: Option<LentByteCells>,`). Chunks of one size never fragment the table: any free chunk
  serves any request.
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
- **Lent bytes.** A cache over bytes a program lent it (`LentCache`) lays the same table in
  those bytes: flags, then chunks, its queue in one chunk.
  - It runs the same queue code over its own table.
  - `Overflow::RefuseNew` refuses at the admission when the cache holds its depth or the table
    lacks the chunks, letting nothing go.
  - The two forms become one cache over a table, differing only in whose table it is and under
    which lock.
- **Answer.** The answer walks its own queue, oldest first, twice: count, then reply. It is as
  today (`answer_from_ring`) but over one cache's chain, with no walk past other caches'
  records.
  - Each reply's schema, payload and attachment are a chain's bytes, not one slice. So the reply
    path takes a gathered run of bytes (section 4).
- **The subscriber's hold-back** keeps `RecordRing` over its own storage
  (`ADVANCED_SUBSCRIBER_PENDING_BYTES`). It hands a held sample to a program's callback as one
  slice, which a chain cannot give without a copy. It is not part of this step.

## 3. The block table's API (settled with the heap lane, branch size-small-jobs-1207)

The session has one table of fixed chunks, which the process pools and the caches take from:
`wz_session_core::chunks::ChunkTable`, laid once at the open by a `ChunkPlan` of classes (chunk
bytes, count) derived from the build's limits, over memory the open reserved; nothing is taken
after it. The heap lane owns the table; the cache uses it as below.

| call | what the cache uses it for |
|---|---|
| `ChunkId(u32)` | an index across the table; a chain's links and a queue's ends are ids |
| `take_in(class) -> Option<ChunkId>` | the chunk a cache's queue lies in, taken at the declaration |
| `take_chain(total, class) -> Option<ChunkId>` | a sample's chain, all or nothing, taken at the put's admission |
| `give(id)`, `give_chain(head)` | a queue's chunk at the retraction; an evicted or withdrawn sample's chain |
| `bytes(id) -> &mut [u8]`, `chain(head)` | a chunk's payload; a chain's payload pieces in order, which the answer hands to the gathered write (section 4) |
| `free_in(class) -> usize` | how many chunks of the class are free, one word of the table; the admission reads it to refuse before letting anything go |
| `over(span, chunk_bytes)` | the same table laid over bytes a program lent (`LentCache`) |

The free list is intrusive: a free chunk's first word names the next free one, so a take and a
give are each a step, with no flags beside the chunks. A taken chunk's first word is its chain's
next link. The cache's class is one class of the plan. It is shared with a pool class of the same
size, or else added. Its payload holds a sample's fixed header whole (at most 96 bytes), so the
header is read in place.

Every take, give, write and read of the cache runs under the session's cache lock, as the ring's
do today (`with_cache_bytes`). Whether the table's own free list is atomic is the pools' rule,
since a pool's buffer may be given back on another thread.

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

## 5. Settings

- `ADVANCED_CACHE_CHUNK_BYTES`, new unless a pool class of the same size serves, the chunk size
  `C`: `[estimate]` default 128 (124 bytes of payload past the link), so a sample of the
  reference arithmetic (a 15-byte payload, no key stored) takes one chunk.
- `ADVANCED_CACHE_BYTES` keeps its name and meaning, the bytes a session reserves for its
  caches at its open. The class's count is `ADVANCED_CACHE_BYTES / C`, the free list costing no
  bytes beside the chunks. Both are read once at the open; nothing is taken after it.
- `zext_history_storage_size(samples, sample_bytes, out)` keeps its meaning: the bytes lent
  storage takes for `samples` samples of at most `sample_bytes` each. Its value is computed by
  the chunk arithmetic, so a program that asks it is given enough. Its result changes as a
  number only. The subscriber's storage, which the same call sizes, is sized as today.

The reference arithmetic of `ADVANCED_CACHE_BYTES`'s reason (ten records of 168 bytes, 1,712
bytes) is restated in chunks with the new default. If the default no longer holds ten such
samples, the default moves in the same step, and the reason says why.

## 6. Constraints this step keeps

- No public surface changes: no `z_*`/`zext_*` symbol, header, error code or struct layout
  changes meaning or goes away. `zext_history_storage_size` keeps its meaning (section 5).
- No pico or Windows release size grows at any landing. The steps below land as one branch
  whose sum shrinks the advanced job, or not at all.
- No heap after open: the table is laid by the open; keep, evict, answer and withdraw take
  nothing.
- Behaviour changes, stated in the commit body and in the upstream-parity row:
  - A cache never loses a sample to another cache's put.
  - A put whose cache cannot make room from its own samples is refused before it is sent, as
    today for a record past the whole ring.

## 7. Steps (one branch, one landing)

| step | what | removes | adds |
|---|---|---|---|
| T1 | the session's chunk table (section 3), the heap lane's, landed first | | |
| T2 | the chained cache: queue, keep, admit, withdraw, evict, answer over one table | | one module, `advanced_cache/chunks.rs` |
| T3 | gathered reply bytes (section 4) in the reply encoder and the coop sink | | `ByteRun` and the gathered write |
| T4 | `CacheRows` and `LentCache` over T2; `advanced_block` passes the publisher's key to the answer | `MadeStore`/`CacheOf` two-arm code where the forms now agree; the ring's cache paths (`live` and `forget` owner walks, `Room::Bounded`/`Within`, `room_ahead`), per-record keys | |
| T5 | settings (section 5), the generator's output, the parity row | | `ADVANCED_CACHE_CHUNK_BYTES` |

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
