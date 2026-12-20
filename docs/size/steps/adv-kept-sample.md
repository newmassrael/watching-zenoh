# The advanced plane keeps a sample in one form, as zenoh-pico does

Status: built, 2026-12-20, lane `one-owner`, on the branch `adv-kept-sample-1220`: `ADV-K1` to `ADV-K3` of
the register. Two probe commits, `1de1184b76` and `1a24b08bab`, measured the design first and are not to land.

Sources. "Today" is the api image (`pico-api-coop-nostd`) of main `1974c3d434`, from its size receipt.
zenoh-pico is `6a881c21dad1`, read line by line; its bytes are the `189f264aa9` explain report's. A cell
read from that report on the wz side is marked `189f264aa9`, and is not today's value.

## 1. What ADV-1 to ADV-3 deleted

All three landed, and none of the names `adv-doors.md` section 4.3 and 4.4 lists for them is in
`wz-ext-pubsub`, `wz-capi-pico` or `wz-capi-coop`: `step`, `Walk`, `After`, `Reentered`, `KeptAs`,
`Afters`, `keep_reentered`, `keep_lent`, `keep_for_turn`, `walk_reentered`, `walk_kept`,
`KEPT_VIEW_BYTES`, `ask_kept`, `out_ask`, `keep_key`, `keyexpr_in`. `walk_machine` (2,282) is left as the
match over the entries alone; its re-entered half is gone.

`ADV-B` landed after them (`65a2814bf5`): a held sample lent its parts where its chunks lay, through
`WalkedSample`. That was the last consumer of a sample in pieces. No sample lies in pieces after this design, so
it deletes `WalkedSample` whole, and the runs `ADV-B` lent.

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

- `Record`, `#[repr(C)]`, a head of 20 bytes: the next record, a word of flags with the QoS, the arena's own word
  and the payload's length. Past it lies only what the sample has, in one order: the handle of a buffer of shared
  memory, the source, the time, the time's id (not where it is the source's own), one word each for the encoding's
  id and the lengths of the schema, the attachment and the key, and then the bytes of the key, schema, payload and
  attachment. A field the sample lacks takes no byte.
- The allocator is `wz_heap::tlsf::Tlsf<2, 1>`, the one the image links already for payloads. `CacheTable`
  becomes it. A chunk pool held nothing else in a chain or as a share, so its chains, its shares and `ChunkSpan` go.
- Samples of several caches lie between each other, so the bytes a cache may free can be enough and in no one
  block. Where a put would be refused for that alone, the kept samples are moved together first (`gather`): a
  queue's block and a record's shape word say what may move, and the ids that name a moved record are its queue's
  and its neighbour's, both in the arena.
- The cache's queue and the hold-back's lists name a record by its granule, as they name a chunk now.
- A reader gets the parts as slices. Nothing is joined, so nothing copies to read.
- The same spans are used, taken when the session opens: the cache's 1,712 bytes and the hold-back's share. A put
  still allocates nothing outside them.

No existing body could have been kept instead. zenoh-pico's form in wz is `KeptSample`, in `wz-capi-pico`, which
`wz-ext-pubsub` cannot name; it is about 500 bytes a sample (estimate), which the same RAM does not hold.
`Record` takes over the job of `sample_head`'s stream and of the chains, both deleted in the same commit.

## 4. What goes, measured

`size-verdict.sh`, each pair built by one set of tools, over `e5f68c8d78`, the declaration lane's tip this branch
is on:

| step | nostd | pdef | api | RAM |
|---|---:|---:|---:|---:|
| `ADV-K1` and `ADV-K2` (`4bb475517a`) | -584 | -912 | -4,192 | 0 |
| `ADV-K3` (`2e4f634287`) over them | 0 | -16 | -2,192 | 0 |
| the three | -584 | -928 | **-6,384** | 0 |

The last code of the branch, `a2edbbc2db`, over main `8b63f26613`: nostd -1,976, pdef -3,720, api -8,672, RAM 0.
That is with the declaration lane's `ONE-decl-body-1`, which is under this branch. One walk of a record (section 6)
is in it, the arena's and the record's bodies as they are below.

**The form.** Gone from api, as symbols: `ChunkQueue::admit` 708, `Held::place` 690, `read_record` 497,
`RecordRuns::sample` 472, `read_head` 431, `write_head` 412, `WalkedSample::view_over` 345, `::of_reply` 285,
`::of` 235, `::timestamp_hint` 117, `Stream::put` 270, `ChainRun::of` 241, `take_chain` 218, the chain's
`link_after` and `unlink` 212 each, `write_record` 183, `Rest::each` 183, `Run::copy_into` 141,
`read_encoding` 127, `encoding_over` 95, `key_in` 79, `attachment_over` 68, `give_chain` 56,
`ChunkSpan::after` 51, `Chain::next` 48, `write_cell_over` 46. Shrunk: `hand_adv_sample` -851,
`marshal_reply` -645, `write_layout` -278, `ChainWriter::append` -190, `for_each_held` -155, `walk_reply` -146,
`ByteBuf::read` -141, `hand_drain` -133.
New: `RecordQueue::admit` 818, `Record::write` 815, `records::gather` 646, `Record::view` 476,
`Chain::unlink` 78, `Chain::link_after` 63. Grown: `hold_back` +285, `send_on_advanced` +119.

**The arena's bodies once.** With two holders the compiler inlined the arena's take and give into each. Out of
line, `Block::with_room` -665, `records::take` -665, `let_go_part` -634, `give_back` -455, and one
`take_holding` of 707. An image with one holder pays nothing for it. `Tlsf::new` is left as it was.

**Over the probes.** The second probe was -7,280 over `1974c3d434`. It had no shared-memory handle, gathered
nothing and left the head at 88 bytes.

## 5. RAM and what the same bytes hold

RAM is unchanged. Samples held at once by the default spans, computed from the layouts, eight subscribers live
(the cache keeps no key, the hold-back's column counts key and sample together):

| bytes | cache before | cache after | hold-back before | hold-back after |
|---:|---:|---:|---:|---:|
| 8 | 16 | 22 | 17 | 18 |
| 15 | 16 | 17 | 8 | 18 |
| 24 | 8 | 17 | | |
| 64 | 8 | 11 | | |
| 100 | 8 | 8 | 8 | 9 |
| 200 | 5 | 5 | | |
| 400 | 2 | 3 | | |

Fewer than before in these cases. A publisher's record is 20 bytes of head, 28 of source, 8 of time and then what
the sample has, in whole granules of 16 bytes. Past 80 bytes it takes a block of 96, a chunk's length, and the
arena's control and the queues are of the same span, so it holds fewer blocks of 96 than it held chunks:

| what the sample has | its bytes | why past 80 | before | after |
|---|---:|---|---:|---:|
| cache: an encoding id, a schema and an attachment, all three | 13 to 16 | three words of 4 | 16 | 14 |
| cache: a time whose id is not the publisher's | 9 to 16 | the id's 16 bytes | 16 | 14 |
| hold-back: an encoding id, a schema and an attachment, all three | 9 to 12, the key's too | four words of 4 | 17 | 15 |
| hold-back: a time whose id is not the sender's | 5 to 12, the key's too | the id's 16 bytes and the key's word | 17 | 15 |

The largest single sample while every subscriber lives is shorter too: the cache's 1,396 to about 1,384 bytes, the
hold-back's 1,484 to about 1,444.

**A depth given as a count** (`cache.max_samples`) is a ceiling before and after, and what a cache short of bytes
does is unchanged. The C doors' publisher lets its own oldest samples go until the put's fits, never another
cache's, and refuses the put only where all of them would not free enough. A cache declared to refuse instead
(`ZEXT_HISTORY_REFUSE_NEW`) refuses it and lets nothing go. So a depth of 16 in the cases above keeps the newest 14.
A span a program lends by the bytes it is told (`lent_span_bytes`) counts every field as there, and holds its depth
in every case.

**Fragmentation.** `a_long_mixed_run...` (`advanced_cache/records/tests.rs`) puts sizes mixed at random through
two and four caches of one arena, and the arena refuses no more puts than the chunks did on the same bytes. Without
`gather` it did: two caches of 15, 100 and 400 bytes, 2,378 refusals to 1,406. A hold-back is not gathered; a
simulation of one, 40,000 steps over one, two and four sources and six mixes of sizes, refuses fewer than chunks in
each.

## 6. Speed

A keep is one take and one copy of each part where it was a chunk at a time; a read joins nothing. The arena's
take and give are more instructions than a chunk's, and a put in a full cache does one of each. `op_probe`'s
`adv-put` counts that put on both libraries (`scripts/host-bench/op_probe.c`; `PICO_CMP_WZ_TURN_ON=advanced`
builds the wz arm with the publisher). Instructions of a put of 8 bytes into a cache of ten:

| | instructions |
|---|---:|
| main `8b63f26613` | 5,412.7 |
| `f1b8d6f62c`, the declaration lane's tip | 5,411.8 |
| `0fba7e411f`, the record counted twice and written by a third walk | 5,637.8 |
| `e0867f25cc`, the record written in one walk | **5,126.7** |

The first form walked the sample's parts to count the record at the admission, again when the put was sent, and to
write it, each part through a call and each absent one through a copy of nothing. Now the count is a sum, the write
is the one walk, and it stops at the end of its room, so nothing is counted after the send.

Left for a step of its own: a put into a full cache takes a block before it gives its oldest's back, which it might
take over where the length is the same. And the payload is copied twice, into the record and onto the wire; a put
sent from its record would copy it once, and that is the send path's to change.

## 7. Steps, tests and risks

1. **`ADV-K1`.** `Record` in the cache, the hold-back and the heap store; `CacheTable` is `Tlsf`; `gather`.
   Deletes `sample_head`, `walked`, `Stream`, `RecordRuns`, `write_record`, `read_record`.
2. **`ADV-K2`.** `byte_run` loses its chain (`ChainRun`, and a reply's rest) and `wz-capi-pico` the path of a
   sample lent in pieces (`LENDS_PIECES`, `key_in`, the schema's room). A put's run keeps its walker, which is
   the put path's. `ReplyRun` is a slice in all but its type.
3. **`ADV-K3`.** The arena's take and give out of line, and the chunk pool without chains, shares and span.

A put refused lets nothing go, as before: `RecordQueue::admit` asks whether a block would come free before it lets
the first sample go. The sizes a program is told to lend (`lent_span_bytes`, `hold_back_bytes`) follow the layout.

Not touched: the put's bodies under `send_on_advanced` (put lane), the declarations, the drive, the open and the
close.

## 8. What stays over zenoh-pico

After this the advanced plane still loses by reason 2 and reason 3 of section 2. Reason 2 is a property wz has
and zenoh-pico has not, so its bytes go only if that rule goes. Neither is proposed here.
