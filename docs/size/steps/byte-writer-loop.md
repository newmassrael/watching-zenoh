# The doors' byte writer: zenoh-pico's fill-and-open loop, and the byte chain after it

Status: design, 2026-12-18, lane doors-struct-1218 (the doors area; the rows of e2e-core-c-1215 and
edge-doors are this lane's from this note's commit). Replacement BW, steps BW-1 to BW-4 (section 6,
`deploy/size-steps/register/BW-*.toml`). BW-1 is built (commit `03ed6315f0`) and measured
(section 5). Every other figure is a reading of the explain reports of main `e54abad383`
(`size_ledger_gate.py --explain`, zenoh-pico pin `6a881c21dad1`), or an estimate marked so.

## 0. Why the doors grew

The doors area is the widest cell of the three judged pico cases:

| case | wz doors | zenoh-pico doors | over |
|---|---:|---:|---:|
| pico-api-coop-nostd | 112,111 | 62,948 | +49,163 |
| pico-client-coop-nostd | 39,121 | 13,940 | +25,181 |
| pico-peer-coop | 42,502 | 14,465 | +28,037 |

One owner is the largest in all three: `wz_capi_pico::bytes` (14,083 / 11,999 / 12,023), with
`serde` beside it (2,007 each). On 2026-12-17 `t-bytes.md` 0 read the pair at 7,541 / 7,057 /
7,081, under zenoh-pico's same job (10,143 / 9,936 / 9,936). The pair is now 16,090 / 14,006 /
14,030: T-BYTES' steps TB-2a to TB-4 landed on 2026-12-18 (`e8a32e6e4d` to `65a2814bf5`,
unfiled: their rows still say not-started) and took it +8,549 / +6,949 / +6,949 against a target of at most
4,500. The writer's three bodies are 5,937 / 6,092 / 6,092 of the pair (section 2.1), where the
bodies TB-3a (`82995e5096`) deleted, `ByteBuf::append` with `reserve` and `put_after`, were 1,151
in the api image (`t-bytes.md` 2): the step that was to make the writer zenoh-pico's wrote one
five times zenoh-pico's. This note takes that job first: it is in every image, the same in each.

## 1. zenoh-pico, the same job, line by line

A writer is `{cache, bytes}` (`include/zenoh-pico/collections/bytes.h`); bytes are a vector of
arc slices. Every function, its lines at the pin, its bytes as linked in pico-client-coop-nostd
(its own body plus the copies of it the explain places in headers).

| function | file @ lines | bytes | what it does |
|---|---|---:|---|
| `_z_bytes_writer_write_all` | `src/collections/bytes.c` 368-384 | 152 + 23 | no cache: `init_cache`; else loop: `ensure_cache`, `memcpy` what the cache's room takes |
| `_z_bytes_writer_ensure_cache` | bytes.c 332-350 | 141 + 133 | the cache full: a slice of twice its length, wrapped, appended, made the cache |
| `_z_bytes_writer_init_cache` | bytes.c 352-366 | 110 | a slice copied from the bytes, exactly their length, appended, made the cache |
| `_z_bytes_writer_append_z_bytes` | bytes.c 386-390 | 60 + 24 | `_z_bytes_append_bytes`, the cache dropped |
| `_z_bytes_writer_append_slice` | bytes.c 392-396 | 62 + 49 | one slice appended, the cache dropped |
| `_z_bytes_writer_finish` | bytes.c 398-403 | 60 | the bytes moved out |
| `_z_bytes_writer_from_bytes` | bytes.c 314-319 | 28 | a writer over bytes, no cache |
| `_z_bytes_append_slice` | bytes.c 119-126 | 47 + 25 | the vector's append (`_z_arc_slice_svec_append`), the slice dropped on failure |
| `_z_bytes_append_bytes` | bytes.c 128-141 | 96 + 36 | each slice of the source moved in, the source dropped |
| `z_bytes_writer_finish`, `_empty`, `_write_all`, `_append` | `src/api/api.c` 389-404 | 107 | the doors (`t-bytes.md` 1.4) |
| the writer job | | **1,153** | |

zenoh-pico's write is one loop over one question, "has the cache room": it fills, else it opens.
It does not promise the writer as it was after a refusal (`_Z_RETURN_IF_ERR` in the loop returns
with what was copied kept), and its vector grows on the heap, so it has no piece limit.

## 2. wz, the area's bodies

### 2.1 The writer job (every image)

| wz body | api | client | peer | what it does |
|---|---:|---:|---:|---|
| `ChainWriter::write_all` (with `plan`, `write_planned`, `make_room`, `widen_last`, `gather`, `cut`, `owns_last` inlined) | 4,579 | 4,579 | 4,579 | section 3 |
| `ByteBuf::own_table` | 762 | 856 | 856 | makes or grows a chain's table: moved, shared into, or the one piece moved in |
| `ChainWriter::append` | 596 | 657 | 657 | shares each piece of the other payload in, the shares let go on a refusal |
| `z_bytes_writer_append`, `z_bytes_writer_write_all`, `serde::write_into` | 175 | 175 | 175 | the doors |
| the writer job | **6,112** | **6,267** | **6,267** | zenoh-pico: 1,153 |

### 2.2 The byte chain's readers (every image)

| wz body | api | client | peer |
|---|---:|---:|---:|
| `bytes::slice_from` | 773 | 773 | 773 |
| `ByteBuf::walk` (`&mut dyn FnMut`) | 295 | 310 | 310 |
| the closures and their vtable shims of `walk`, `pieces`, `piece`, `copy_to`, `joined` | 546 | 546 | 546 |
| `Block::with_room`, `Block` drop | 326 | 309 | 309 |

### 2.3 The rest of the area, by owner (client; api and peer in the explain reports)

| owner | client | api | peer |
|---|---:|---:|---:|
| `wz_capi_pico::bytes` | 11,999 | 14,083 | 12,023 |
| `wz_capi_pico::pubsub` | 5,659 | 7,402 | 5,691 |
| `wz_capi_pico::keyexpr` | 3,589 | 4,519 | 3,595 |
| `wz_capi_pico::session` | 3,089 | 6,265 | 3,786 |
| `wz_capi_pico::serde` | 2,007 | 2,007 | 2,007 |
| `wz_capi_pico::encoding` | 1,420 | 1,828 | 1,420 |
| `wz_capi_pico::config` | 1,374 | 1,533 | 1,398 |
| `wz_capi_pico::owned_rule` | 973 | 1,610 | 983 |
| `wz_capi_pico::ffi::boundary` | 765 | 1,047 | 767 |
| `wz_capi_pico::string_array` | 663 | 974 | 924 |
| `wz_capi_pico::scout` | 0 | 1,998 | 2,006 |
| the advanced owners (`wz_ext_pubsub::*`, `wz_capi_pico::advanced*`; zenoh-pico 21,732) | 0 | 33,773 | 0 |
| `admin_space`, `connectivity`, `get`, `query`, `querier` | 0 | 16,430 | 0 |

The largest bodies outside the byte chain are `session::place_session` (5,162 / 2,114 / 3,172:
the open's request read across every config key, row `open-close-one-image.md` 538),
`advanced::declare_subscriber_state` 3,697 and `declare_advanced_in` 2,651 (api only, ADV-2),
`pubsub::write_family` 1,192 / 1,248 / 1,248 and `SampleParts::write_kept` 1,151 / 1,078 / 1,078
(the put's join, TB-PUT). Language runtime inlined into the area's bodies: 29,078 / 10,643 / 11,797
(`core::ptr`, `core::option`, `core::result`, `uint_macros`, in that order).

## 3. The cause

Read against section 1, the writer pays four times for one job:

1. **Two layers doing one job.** `plan` walks the cuts of a write to count the pieces it opens;
   `write_planned` walks the same cuts again to open them. Each inlines `cut` (its `checked_mul`,
   `clamp`, the limit's branch) into its loop. zenoh-pico computes the cut once, when it opens.
2. **A rollback written as a second write.** To leave the writer as it was, `write_planned` writes
   every new piece past the table's count, commits the count last, and on a refused block drops the
   uncounted pieces (`drop_in_place` of a slice of `ByteBuf`, which inlines the `Option<Block>`
   drop per piece). The first write of an empty writer is a third path (`copy_of` of the head,
   then `write_all` of the rest, reset on its refusal).
3. **Two bodies of room-making.** `widen_last` (grow the last piece) and `gather` (fill the first
   short piece) are one job, a piece laid into a fuller block, written twice.
4. **The piece count through the dyn walk.** `pieces()` counts by `walk(&mut dyn FnMut)`, a
   closure and a vtable shim, and the writer asks it six times; `piece_bufs()` already holds the
   count for every chain a writer can hold.

## 4. The structure

**One loop, zenoh-pico's:** while bytes are left, fill the last piece's room if the writer owns it,
else open a piece (`open`: the cut computed once, the piece's block taken, the piece put after the
table's count). Where the writer holds `PAYLOAD_CHAIN_PIECES` pieces, opening is making room, one
body (`gather(first, room)`): the last piece, when its cut promised less than the largest room,
laid into a block of twice that (the old `widen_last`), else the first short piece filled to the
largest room (the old `gather`). A write refused for a block is cut back to the bytes it found
(`cut_back`: the pieces past them let go, the one they end in shortened), the room kept unless a
piece was made fuller during the write, in which case the next write opens a piece (`CLOSED`):
the promise is held, where zenoh-pico keeps the partial write. A write past what the pieces can
hold is refused before a byte is written, as before.

Unchanged: the cuts (first write exactly its bytes, then twice the last, clamped to the largest
room, the last piece the table holds taking every byte left), the piece limit, the append, the
owned value's words, every door's answer. No new state: `ChainWriter` is `{chain, room}` as before.

**Deleted:** `Plan`, `ChainWriter::plan`, `ChainWriter::write_planned`, `ChainWriter::widen_last`,
the first write's own path, and the writer's six `pieces()` calls through the dyn walk.

**RAM:** no static area, no pool, no field. Making room took one block at a time before and does
now; a widened last piece is now always copied into a new block (before, a block whose room already
held the wider cut was kept): one more take of a block of the pools in that case, given back at once.

## 5. The proof: BW-1 measured

BW-1 (`03ed6315f0`, Change-Id `I32b169ae9660602092b8415cfb0653d1f159a899`) is the whole structure of
section 4 for the write; `append` and `own_table` are untouched. `scripts/size-verdict.sh nostd pdef
api` against the merge base `40e52bfc6e`:

| image | flash base | flash head | delta | RAM delta | symbols that moved |
|---|---:|---:|---:|---:|---|
| nostd (pico-client-coop-nostd) | 221,962 | 219,834 | **-2,128** | 0 | `ChainWriter::write_all` -2,764, `ChainWriter::gather` +636 (now out of line, called from both arms of `make_room`) |
| pdef (pico-default) | 451,787 | 449,659 | **-2,128** | 0 | the same two |
| api (pico-api-coop-nostd) | 541,478 | 539,350 | **-2,128** | 0 | the same two |
| peer (pico-peer-coop) | 250,616 | 248,488 | **-2,128** | | not a verdict image: the explain of 03ed6315f0 against 40e52bfc6e, function bytes; doors -2,128 (`bytes.rs` -2,135), every other area 0 |

New minus deleted is -2,128 in every image read, RAM 0. The write's job is now `write_all` 1,815 and
`gather` 636, 2,451 where it was 4,579; the writer job (2.1) is 3,984 / 4,139 / 4,139.

Tests (`cargo test -p wz-capi-pico --lib`, by name, 21 run, 21 passed): the writer's eleven tests
of `bytes::block_tests` as they were, the serializer's five, and the new
`a_write_refused_for_a_block_leaves_the_writer_as_it_was` (pools drained mid-write: the bytes put
into the last piece's room are cut back, the room restored). Clippy of the crate, all targets:
clean.

## 6. Steps

Each lands as it is ready, with its tests green; the replacement is judged at BW-4.

| step | what | deletes | estimate (B, each image) |
|---|---|---|---:|
| BW-1 | the write as one fill-and-open loop (section 4) | `plan`, `write_planned`, `widen_last`, the first write's path | measured, section 5 |
| BW-2 | the count of a chain read from its table (`pieces` walks only a lent run); one out-of-line body (`Block::let_go_past`) lets a table's pieces past a count go, which `Block`'s drop, `cut_back` and a refused `append` share; `own_room` one out-of-line body | the `pieces` closure and shim, three inlined copies of the pieces' drop, `owns_last` inlined at each write | measured: nostd -328, pdef -376, api -376 (estimate -100 to -250, section 6.1) |
| BW-3 | the readers' walk without `dyn`: `piece`, `copy_to` and `joined` are a `Reading` (pieces or bytes to pass, then a copy or a find) that one out-of-line `Reading::step` reads; `ByteBuf::read` walks a table's pieces, or a lent chain through `RunRef::each`, one closure the lender's walk keeps | `ByteBuf::walk`, the closures and shims of `piece`, `copy_to`, `joined` (546 with `pieces`') | measured: nostd -600, pdef -600, api -584 (estimate -300 to -500) |
| BW-4 | `slice_from` already reads its modes as a table of facts (`SliceMode`); what is left is a body per C type: an owned payload, slice and string are stored by one body (`store_bytes`), their one layout asserted in constants (size, alignment, the tag word's place); a copy and an alias are already the one piece a slice keeps, so they skip `ByteBuf::kept`; a taken payload's standing-or-alias choice moves into `slice_from`'s one arm for every alias | `store_kept`, `store_aliased_payload`, `slice_from`'s calls of `store_slice` | measured: nostd -144, pdef -144, api -144 (estimate -150 to -300) |

Measured at BW-4's tip against the merge-base: BW-2 to BW-4 together nostd -1,072, pdef -1,120,
api -1,104, RAM 0, no image grown. The pair is read again, by body, on main's explain after the landing.

Completion, judged at BW-4: the writer job at most 2,300 B (twice zenoh-pico's 1,153) and the pair
(`bytes` plus `serde`) at most zenoh-pico's same job (10,143 / 9,936 / 9,936) in the three cases,
no image grown, no RAM added. After BW-1 the pair reads 13,962 / 11,878 / 11,902 (the reading less
2,128); the estimates of BW-2 to BW-4 sum to -1,000 to -1,700, so they reach the writer's bound and
leave the pair 200 to 900 over zenoh-pico's at their high end: what is left is read again on
BW-4's tip, by body, and its step named then, not promised now. The other
losing bodies of the area have their own rows (ADV-2 for the advanced subscriber, KH-1 and KH-2 for
the declared key, TB-PUT for the put's join); `place_session` has none and is the next design of
this lane.

### 6.1 BW-2 as measured, and the widening it does not restore

BW-2's first form was read at nostd +648 against 66c2aa5f70: `own_table`'s arms as one
move-or-share loop +222 and an `append` unwound through `cut_back`, which was then laid into it,
+290. Those two keep their own bodies; the step is what is left: `pieces` reads a table's count
(-18 and its vtable), the pieces past a count go through `Block::let_go_past` (+67, `Block`'s drop
-36, `append` -16) and `own_room` is one out-of-line body (`write_all` -283 with it, the body
+122). The estimate of -500 to -800 was wrong: what BW-2 takes is about -180.

BW-1 lays a widening last piece into a new block every time, where the code before it grew it in
its own block when the pools' block was larger than the cut. Growing it in place again cost
`gather` +173 in nostd, and is not restored (coordinator, 2026-12-18). zenoh-pico has no such
path to lose to: its slices have no limit and its writer opens another slice, copying none
(`vendor/zenoh-pico/src/collections/bytes.c` @ `_z_slice_t s = _z_slice_make(writer->cache->len * 2);`).
So the path is a performance cost of the piece limit, recorded in BW-2's row: it is taken only
past `MOST_PIECES` pieces with a last piece cut short, and from a piece of one byte to the largest
room it copies fewer than twice the largest room in all and takes one block per doubling, which
`a_last_piece_widened_past_the_most_pieces_copies_less_than_twice_the_largest_room` holds.

### 6.2 LC-8P: a payload no deleter releases, made in one short body

A program that keeps its bytes makes a payload of them for every put, so what `z_bytes_from_static_buf`
runs is part of the put's cost (replacement LC-8, `docs/design/put-link-choice.md`). It ran
`slice_from`, the body of every constructor, whose modes, release and refusal for want of room say
nothing of such a payload. The bodies an 8 B payload passes in a put with no options, instructions and
stores (a push and a call are stores), x86_64:

| place | zenoh-pico 1.10.2 | instr / stores | wz | before | after, expected |
|---|---|---:|---|---:|---:|
| made | `z_bytes_from_static_buf`, `z_bytes_from_slice`, `_z_slice_steal`, `_z_arc_slice_wrap`, `_z_svec_append`; two allocations | 359 / 89 | `slice_from`, `store_bytes` | 77 / 13 | 12 / 3 |
| handed down | `_z_publisher_put_impl`, `_z_write`, `_z_n_msg_make_push_put`: the payload's share | 16 / 5 | `z_publisher_put`, `publish_kept`, `send_kept`: the payload's share | 18 / 6 | the same |
| written | `_z_bytes_encode`: the payload alone | 216 / 38 | `PushWire::write_wire`: the message's head and key too | 60 / 9 | the same |
| let go | `z_bytes_drop`; two frees, two locked operations | 285 / 54 | `z_bytes_drop` in the put's door | 10 / 2 | the same |

zenoh-pico's making, writing and letting go were counted by stepping those functions of its release
library alone, on the third call; the rest is read from assembly, wz's from more than one image, so
the sums are not a measurement of a put. No processor count is claimed here.

The step: `bytes_from_static_buf` writes the value's words itself, and `slice_from` calls it for a
payload no deleter releases, so one body makes every such payload. The other form, `slice_from`'s body
compiled again for the constant mode, took 144 B more in nostd and pdef and is not taken.
