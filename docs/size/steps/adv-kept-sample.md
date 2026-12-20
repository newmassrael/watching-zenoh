# The advanced plane keeps a sample in one form, as zenoh-pico does

Status: design, 2026-12-20, lane `one-owner`. No code of it is on a branch that lands. The two probe
commits `1de1184b76` and `1a24b08bab` (branch `probe-adv-record-1220`) measured it and are not to land.

Sources. "Today" is the api image (`pico-api-coop-nostd`) of main `1974c3d434`, from its size receipt.
zenoh-pico is `6a881c21dad1`, read line by line; its bytes are the `189f264aa9` explain report's. A cell
read from that report on the wz side is marked `189f264aa9`, and is not today's value.

## 1. What ADV-1 to ADV-3 deleted

All three landed, and none of the names `adv-doors.md` section 4.3 and 4.4 lists for them is in
`wz-ext-pubsub`, `wz-capi-pico` or `wz-capi-coop`: `step`, `Walk`, `After`, `Reentered`, `KeptAs`,
`Afters`, `keep_reentered`, `keep_lent`, `keep_for_turn`, `walk_reentered`, `walk_kept`,
`KEPT_VIEW_BYTES`, `ask_kept`, `out_ask`, `keep_key`, `keyexpr_in`. `walk_machine` (2,282) is left as the
match over the entries alone; its re-entered half is gone.

`WalkedSample::copy_whole` stayed by that note's own statement, as the one reader of a sample that lies in
pieces. `ADV-B` (not started) was to delete it with `WalkedSample::flat` and `get::read_part`. `read_part` is
gone already. This design deletes the other two, because no sample lies in pieces after it, so it takes
`ADV-B`'s place.

## 2. One job, zenoh-pico's bodies and wz's

| job | zenoh-pico | bytes | wz today | bodies |
|---|---|---:|---:|---:|
| put and keep | `publisher_put`, `publisher_delete`, `cache_add` | 1,052 | 5,431 | 14 |
| answer out of the cache | `cache_query_handler` | 1,581 | 4,746 | 16 |
| take a sample in | `handle_sample`, `sortedmap_insert`, two element frees | 3,220 | 9,488 | 30 |
| a reply in | in `query_reply_handler` | 749 | 828 | 3 |

The pairing is by job and not exact: zenoh-pico's put also enters `publisher_put_impl` (953) and its copies
`_z_sample_copy` (306), `_move` (282) and `_clear` (214), which every door shares.

Where wz splits what zenoh-pico does in one body, for three reasons:

1. **The kept form.** zenoh-pico keeps one `_z_sample_t` in the cache's ring, in the sorted maps and in the
   reply's clone. wz writes a sample as a byte stream over a chain of 96-byte chunks (`write_head`, `Stream::put`,
   `take_chain`), and reads it back as pieces (`read_head`, `read_record`, `RecordRuns::sample`, `ChainRun::of`,
   `WalkedSample`), which each reader then joins (`copy_into`, `copy_whole`, `key_in`, `Rest::each`).
2. **The call out.** zenoh-pico calls the program's handler with the state's mutex held, so `handle_sample`
   decides, delivers and flushes in one body. wz lets the state go at each call out, and finds the source again
   after it (`admit`, `hand_run`, `hand_drain`, `next_of`). That is ADV-2's rule, which lets a program call the same
   subscriber from its handler.
3. **The row.** wz's publisher and its cache are rows of the session, borrowed by `send_on_advanced` and
   `answer_cache`; zenoh-pico passes the cache in as a pointer.

The four groups that lose (`189f264aa9`, not today's: publisher +3,883, samples and held store +3,666, cache
+3,437, declared subscriber +2,141) all read or write the kept form, and reason 1 is the only one of the three
that all four share. Reasons 2 and 3 stay as they are here.

## 3. The structure

**A kept sample is one block of the arena, read as a plain `SampleRef`.**

- `Record`, `#[repr(C)]`, 88 bytes: the next record, flags, QoS, time and time id, source, the four part
  lengths. The key, the schema, the payload and the attachment follow it, one after the other.
- The allocator is `wz_heap::tlsf::Tlsf<2, 1>`, the one the image links already for payloads. `CacheTable`
  becomes it. `ChunkPool` is no longer a store of samples.
- The cache's queue and the hold-back's lists name a record by its granule, as they name a chunk now.
- A reader gets the parts as slices. Nothing is joined, so nothing copies to read.
- The same spans are used, taken when the session opens: the cache's 1,712 bytes and the hold-back's share. A put
  still allocates nothing outside them.

No existing body could have been kept instead. zenoh-pico's form in wz is `KeptSample`, in `wz-capi-pico`, which
`wz-ext-pubsub` cannot name; it is about 500 bytes a sample (estimate), which the same RAM does not hold.
`Record` takes over the job of `sample_head`'s stream and of the chains, both deleted in the same commit.

## 4. What goes, measured

`size-verdict.sh` of the second probe against `1974c3d434`:

| image | flash | RAM |
|---|---:|---:|
| api | 459,804 to 452,524, **-7,280** | 0 |
| nostd | 190,881 to 190,945, +64 | 0 |
| pdef | 377,489 to 377,537, +48 | 0 |

**The form alone** (first probe, api only): -5,344. 27 bodies gone, 5,278 bytes:
`Held::place` 690, `read_record` 497, `RecordRuns::sample` 472, `read_head` 431, `write_head` 412,
`WalkedSample::view_over` 345, `::of_reply` 285, `::of` 235, `::timestamp_hint` 117, `Stream::put` 270,
`ChainRun::of` 241, `take_chain` 218, `write_record` 183 and its closure 80, `Run::copy_into` 141 and its closure
169, `HeldReply::keep`'s closure 180, `key_in` 79, `give_chain` 56, `ChunkSpan::after` 51, `Chain::next` 48,
`ChunkSpan::bytes` 34, `ChunkPool::bytes` 25, `Run::len` 19. Shrunk: `hand_adv_sample` -851, `marshal_reply` -453,
`write_layout` -278, `for_each_held` -186, `Rest::each` -172, `hand_drain` -149, `walk_reply` -146.
New: `Record::write` 562, `::view` 339, `::laid` 193.

**The arena's bodies once** (second probe): a further -1,936. With two holders the compiler inlined the arena's
take and give into each. Marked out of line, `Block::with_room`, `process_pool::give_back` and `let_go_part` call
them. nostd and pdef have one holder, so there it costs the +64 and +48. `Tlsf::new` was marked too; it is the
likely part of that cost to leave unmarked, and that is not measured.

By job after it: put and keep 5,475, the answer 2,927, a sample in 7,185, a reply in 397. The put does not
shrink: its rest is `send_on_advanced` and `stamp_and_send` (3,176), the row and the send, which are not this
design's.

**Stop line.** Net -4,000 in api, half at -2,000 after step 1. The probe is past it, but it is a probe: it has no
shared-memory handle, the heap store still writes the old stream, and it carries no tests (section 7).

## 5. RAM and what the same bytes hold

RAM is unchanged. Capacity is not. Samples held at once by the default spans, computed from the layouts and not
run, assuming no fragmentation; the cache keeps no key, the hold-back's column counts key and sample together:

| bytes | cache today | cache after | hold-back today | hold-back after |
|---:|---:|---:|---:|---:|
| 8 | 16 | 15 | 17 | 15 |
| 15 | 16 | 13 | 8 | 13 |
| 24 | 8 | 13 | 8 | 13 |
| 64 | 8 | 9 | 8 | 9 |
| 100 | 8 | 7 | 8 | 7 |
| 400 | 2 | 2 | 2 | 3 |

The stated need of `ADVANCED_CACHE_BYTES` is ten samples of 15 bytes: 13 hold. Samples of at most 16 bytes,
and around 100, hold fewer than today.

## 6. Speed

A keep is one take and one copy of each part where it was a chunk at a time; a read joins nothing. A take and a
give of the arena are more instructions than one of a single chunk. **Instruction counts are not measured**; they
have to be read for a cached put and for a recovered sample before the first step lands, and must not rise.

## 7. Steps, tests and risks

1. **K-1.** `Record` in the cache, the hold-back and the heap store; `CacheTable` is `Tlsf`; the arena's take and
   give out of line. Deletes `sample_head`, `walked`, `Stream`, `RecordRuns`, `write_record`, `read_record`.
2. **K-2.** `byte_run` loses its chain (`ChainRun`, `Rest`, `REPLY_REST`) and `wz-capi-pico` the path of a sample
   lent in pieces (`LENDS_PIECES`, `key_in`).

Each step has its row and its pending file; no old form is left beside the new one after K-1.

Tests to rewrite: the advanced cache's, `held`, `state`, the subscriber host's, `session_places` and the doors'
`get`, `pubsub` and `bytes`. New: a record round trip with every part absent and present; a full span under
each overflow rule; a sample larger than the span; a give that joins both neighbours.

Risks:

- **Fragmentation.** Chunks of one size never fragment. With blocks of many sizes, a cache that evicts its oldest
  may let several go and still find no block. Today's rule is that a put refused lets nothing go; the probe keeps
  it only by a check of the bytes summed. K-1 has to keep it exactly, or state the change.
- **Shared memory.** A cached chunk of shared memory keeps its handle; `Record` has to carry it.
- **Lent storage.** `lent_span_bytes` and `hold_back_bytes` are the sizes a program is told to lend, so they
  change with the layout.
- **Shared crate.** `wz-capi-c`, `wz-runtime-tokio` and `wz-zenoh-ext` host the same `wz-ext-pubsub`. The probe did
  not compile them.

Not touched: the put's bodies under `send_on_advanced` (put lane), the declarations, the drive, the open and the
close.

## 8. What stays over zenoh-pico

After this the advanced plane still loses by reason 2 and reason 3 of section 2. Reason 2 is a property wz has
and zenoh-pico has not, so its bytes go only if that rule goes. Neither is proposed here.
