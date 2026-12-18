# The payload memory as one arena: values as large as the memory, with no heap

Status: design, 2026-12-18, lane capi-pico-arena-design-1218. Replacement PA, steps PA-1 to PA-4
(section 5, `deploy/size-steps/register/PA-*.toml`). Nothing of it is built; every figure
marked "est." is an estimate, every other one is read from the source at the pin or computed from
the constants this note names. Kind: a structural replacement, asked for by a correctness
requirement (owner, 2026-12-18), judged at PA-4 (section 5.5).

## 0. The defect, and the requirement

The pico C ABI of wz refuses (`Z_ERR_SYSTEM_OUT_OF_MEMORY`, -78) any string, slice or payload a
program makes that is larger than the largest block of the payload pools: 4,352 bytes of room in a
build of the default limits (section 2.2), where zenoh-pico takes the bytes from its heap and
accepts, for one, a `z_string_copy_from_str` of 65,536 bytes. The owner's decision of 2026-12-18:

- wz stays no_std and has no heap;
- the limit becomes the memory the build or the program states, not the size of one block, and
  -78 answers only a request that memory really cannot hold;
- a payload (`z_bytes`) is a chain of blocks, as an lwIP pbuf chain or a BSD mbuf chain is, and
  zenoh-pico's own `z_bytes` is a list of slices (section 1);
- the values the API requires to be contiguous (a string, a slice, a one-span view) come from an
  allocator over a static arena carved from the same memory;
- the RAM of a default build does not grow; the flash each judged image (nostd, pdef, api, ship)
  pays is estimated here and measured at each step.

## 1. zenoh-pico, read line by line

zenoh-pico 1.10.2, the submodule's `6a881c21da`. Struct sizes are those of the ABI readings
`docs/abi/capi-pico/zenoh-pico--x86_64-linux-gnu.json` (64-bit) and
`docs/abi/capi-pico/zenoh-pico--x86-windows.json` (32-bit); code bytes, where given, are
`docs/size/steps/t-bytes.md` 1's reading of pico-api-coop-nostd.

### 1.1 The shapes

| zenoh-pico type | where | layout | bytes (64 / 32-bit) |
|---|---|---|---:|
| `_z_slice_t` | `vendor/zenoh-pico/include/zenoh-pico/collections/slice.h` @ `_z_delete_context_t _delete_context;`, lines 60-64 | `len`, `start`, a deleter and its context (`vendor/zenoh-pico/include/zenoh-pico/collections/slice.h` @ `void *context;`, lines 28-31) | 32 / 16 |
| `_z_string_t` | `vendor/zenoh-pico/include/zenoh-pico/collections/string.h` @ `_z_slice_t _slice;`, lines 70-72 | one slice; no terminator is counted or kept | 32 / 16 |
| `_z_svec_t` | `vendor/zenoh-pico/include/zenoh-pico/collections/vec.h` @ `bool _aliased;`, lines 84-89 | `_capacity`, `_len`, `_val` (the elements, on the heap), `_aliased` | 32 / 16 |
| `_z_arc_slice_t` | `vendor/zenoh-pico/include/zenoh-pico/collections/arc_slice.h` @ `_z_slice_simple_rc_t slice;`, lines 44-48 | a counted slice (one pointer), `start`, `len`: a window of a shared buffer | 24 / 12 |
| `_z_bytes_t` | `vendor/zenoh-pico/include/zenoh-pico/collections/bytes.h` @ `_z_arc_slice_svec_t _slices;`, lines 42-44, its vector made at line 32 (`vendor/zenoh-pico/include/zenoh-pico/collections/bytes.h` @ `_Z_SVEC_DEFINE(_z_arc_slice, _z_arc_slice_t)`) | **a list of slices**: a vector of arc slices | 32 / 16 |
| the counted cell of a slice | `vendor/zenoh-pico/src/collections/refcount.c` @ `#define RC_CNT_SIZE sizeof(_z_inner_simple_rc_t)`, lines 122-126 | an atomic count, then the slice it counts, in one allocation | 8 + 32 = 40 / 4 + 16 = 20 |

### 1.2 Where each byte comes from

Every allocation below is `z_malloc`, the platform's heap:
`vendor/zenoh-pico/src/system/unix/system.c` @ `void *z_malloc(size_t size) { return malloc(size); }` (line 101) and
`vendor/zenoh-pico/src/system/zephyr/system.c` @ `void *z_malloc(size_t size) { return k_malloc(size); }` (line 49).

| zenoh-pico function | lines | what it allocates | code bytes |
|---|---|---|---:|
| `_z_slice_init` | `src/collections/slice.c` 39-54 | `capacity` bytes, contiguous (`vendor/zenoh-pico/src/collections/slice.c` @ `bs->start = (uint8_t *)z_malloc(capacity);`); none: -78 | |
| `_z_slice_copy_from_buf` | slice.c 62-68 (`vendor/zenoh-pico/src/collections/slice.c` @ `_z_slice_t _z_slice_copy_from_buf(const uint8_t *p, size_t len) {`) | `_z_slice_init` of `len`, then a copy | |
| `_z_slice_copy` | slice.c 81-94 (`vendor/zenoh-pico/src/collections/slice.c` @ `z_result_t ret = _z_slice_init(dst, src->len);`) | the same | |
| `_z_simple_rc_init` | `src/collections/refcount.c` 132-142 | the count and the value in one block (`vendor/zenoh-pico/src/collections/refcount.c` @ `*rc = z_malloc(RC_CNT_SIZE + val_size);`), called with the slice's size (`vendor/zenoh-pico/include/zenoh-pico/collections/refcount.h` @ `_z_simple_rc_init(&p._val, val, sizeof(type##_t));`) | |
| `_z_arc_slice_wrap` | `src/collections/arc_slice.c` 22-33 | one counted cell (`vendor/zenoh-pico/src/collections/arc_slice.c` @ `arc_s.slice = _z_slice_simple_rc_new_from_val(s);`) | 107 |
| `_z_svec_expand` | `src/collections/vec.c` 224-238 | the element array, doubled from 1 (`vendor/zenoh-pico/src/collections/vec.c` @ `size_t _capacity = v->_capacity == 0 ? 1 : v->_capacity << 1;`, `vendor/zenoh-pico/src/collections/vec.c` @ `void *_val = (void *)z_malloc(_capacity * element_size);`): **no limit on the slices of a payload** | |
| `_z_bytes_from_slice` | `src/collections/bytes.c` 83-88 (`vendor/zenoh-pico/src/collections/bytes.c` @ `z_result_t _z_bytes_from_slice(_z_bytes_t *b, _z_slice_t *s) {`) | a counted cell, the vector's first array | 111 |
| `_z_bytes_from_buf` | bytes.c 90-96 (`vendor/zenoh-pico/src/collections/bytes.c` @ `z_result_t _z_bytes_from_buf(_z_bytes_t *b, const uint8_t *src, size_t len) {`) | a slice of `len`, then the two above | 95 |
| `_z_bytes_to_slice` | bytes.c 98-117 | one contiguous slice of the payload's length (`vendor/zenoh-pico/src/collections/bytes.c` @ `*s = _z_slice_make(len);`) | 172 |
| `_z_bytes_writer_write_all` | bytes.c 368-384 | the first write a slice of exactly its bytes (`vendor/zenoh-pico/src/collections/bytes.c` @ `if (writer->cache == NULL) {  // no cache - append data as a single slice`) | 175 |
| `_z_bytes_writer_ensure_cache` | bytes.c 332-350 | the next slice twice the last (`vendor/zenoh-pico/src/collections/bytes.c` @ `_z_slice_t s = _z_slice_make(writer->cache->len * 2);`), with no bound | 281 |
| `_z_string_copy_from_str` | `src/collections/string.c` 24-28 | one slice of `strlen` bytes (`vendor/zenoh-pico/src/collections/string.c` @ `s._slice = _z_slice_copy_from_buf((uint8_t *)value, strlen(value));`) | |
| `_z_string_copy_from_substr` | string.c 30-34 | one slice of `len` (`vendor/zenoh-pico/src/collections/string.c` @ `s._slice = _z_slice_copy_from_buf((uint8_t *)value, len);`) | |
| `_z_string_preallocate` | string.c 121-128 | one slice of `len` (`vendor/zenoh-pico/src/collections/string.c` @ `if (_z_slice_init(&s._slice, len) != _Z_RES_OK) {`) | |
| `z_slice_copy_from_buf` | `src/api/api.c` 224-231 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_slice_copy_from_buf(z_owned_slice_t *slice, const uint8_t *data, size_t len) {`) | one slice | |
| `z_bytes_copy_from_buf` | api.c 291-296 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_bytes_copy_from_buf(z_owned_bytes_t *bytes, const uint8_t *data, size_t len) {`) | `_z_bytes_from_buf` | |
| `z_bytes_to_slice`, `z_bytes_to_string` | api.c 252-255, 257-269 (`vendor/zenoh-pico/src/api/api.c` @ `s->_val = _z_string_preallocate(len);`) | one contiguous copy of the whole payload | 36, 119 |
| `z_string_copy_from_str`, `_substr` | api.c 1300-1306 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_string_copy_from_str(z_owned_string_t *str, const char *value) {`), 1316-1319 | one slice | |

### 1.3 What a value costs zenoh-pico, by case

| request | allocations | heap bytes asked (64 / 32-bit) |
|---|---|---|
| `z_bytes_copy_from_buf(n)` | three: the bytes, the counted cell, the vector of one slice | n + 40 + 24 / n + 20 + 12 |
| `z_slice_copy_from_buf(n)`, `z_string_copy_from_str` of n bytes | one | n |
| a writer's k-th slice | one slice of twice the last, one counted cell, the vector doubled at 1, 2, 4, ... slices | the cut + 40, + 24 x capacity at each doubling |

Each allocation pays the platform heap's own head and rounding as well. On glibc (x86-64) a chunk
is the request plus 8, rounded up to 16, at least 32: a one-byte `z_bytes` copy takes
32 + 48 + 32 = 112 bytes of heap, a 65,536-byte one 65,552 + 48 + 32 = 65,632.

The refusal rule of zenoh-pico is therefore the heap's: a contiguous value is refused when the heap
has no free span that holds it, a payload when one of its three allocations is refused; nothing
bounds the size of one value or the slices of a payload.

## 2. wz today, read the same way

### 2.1 The shapes

| wz body | where | layout | bytes (64 / 32-bit) |
|---|---|---|---:|
| `BlockHead` | `crates/wz-capi-pico/src/bytes.rs:163-169` | `refs` (atomic count), `room` (the bytes after the head, flags `ALIAS` bit 63, `RECEIVE` bit 62, `TABLE` bit 61 at 174-191), `repr(C, align(16))`; one layout with a receive cell's (`wz_session_core::byte_cells::CellHead`, asserted at bytes.rs 193-199) | 16 / 16 |
| `ByteBuf` | bytes.rs:627-640 | `start`, `extent` (size, `CHAIN`, `STANDING`), `block`: one piece, a chain whose block is its table, a lent chain, or an alias | 24 / 12 |
| a chain's table | `Block::table_for`, bytes.rs:458-467 | a block: the head, a count word, then the pieces (`PIECE` = one `ByteBuf`, 653), at most `MOST_PIECES` = `PAYLOAD_CHAIN_PIECES` (656), 16 by default | 16 + 8 + 24k / 16 + 4 + 12k |
| `ChainWriter` | bytes.rs:1227-1231 | the chain and the room its last piece still promises (pico's cache) | 32 / 16 |
| `Flat` | bytes.rs:1588 | a payload of one piece: a slice, a string (its terminator in the block, not in its size, `text_of` 1693) | 24 / 12 |

### 2.2 Where each byte comes from

Every block is taken through one door, `bytes::take_block` (bytes.rs:203-211) into
`process_pool::take_block` (`crates/wz-capi-pico/src/process_pool.rs:2253`), and given back
through `give_back_block` (bytes.rs:217-228), whose size it already passes and the pools ignore:
they find the pool by the address.

| wz body | where | what it does |
|---|---|---|
| the three payload pools | `PAYLOAD_CLASSES` = 3 (process_pool.rs:130), `PAYLOAD_BLOCKS` (151-155) | fixed blocks of `PAYLOAD_SMALL_BLOCK_BYTES` (64), `PAYLOAD_MEDIUM_BLOCK_BYTES` (1,040) and `LARGEST_BLOCK`, counted by `HELD_SMALL_PAYLOAD_BLOCKS` (256), `HELD_MEDIUM_PAYLOAD_BLOCKS` (32), `HELD_LARGE_PAYLOAD_BLOCKS` (20) (`crates/wz-session-core/src/caps_generated.rs:111-120`) |
| `LARGEST_MESSAGE`, `LARGEST_BLOCK` | process_pool.rs:134-147 | the larger of `PICO_FRAG_MAX_BYTES` (4,096) and the batch sizes (2,048), plus `MAX_KEYEXPR_BYTES` (256) and the head: **4,368**, so 4,352 bytes of room. The ship profile states `PICO_FRAG_MAX_BYTES` 300,000 (`configs/profiles/host-peer-ext-admin.conf:167`): 300,272 |
| the region | `Plan::with_payloads` (803-821), `HELD_ROWS` (250-299, the last three rows) | the three pools laid after the kinds' pools in one `ChunkTable` (`crates/wz-heap/src/chunks.rs`), in host pages on os-host, in `REGION_BLOCK` (static, 2043-2045) on an image, from the allocator with `event-ring` or `clock-source` |
| `Pools::take_payload` | 1075-1105 | the smallest pool whose blocks hold the bytes and has one free; none: refused, counted |
| `Pools::give_back` | 1166-1190 | the pool found by the address, the slot pushed back |
| `Block::with_room` | bytes.rs:330-341 | a block of the head plus the room; its `room` is the block's bytes less the head |
| `ByteBuf::copy_of`, `copy_of_parts` | bytes.rs:776-799 | one block for the whole copy: **refused past 4,352 bytes** |
| `ChainWriter::cut` | bytes.rs:1262-1273 | pico's cut, clamped to `LARGEST_ROOM` (1204) |
| `ChainWriter::write_all` | 1282-1316 | **refused past `LARGEST_ROOM` x `MOST_PIECES`** (69,632 by default) at 1288 |
| `ChainWriter::open`, `make_room`, `gather` | 1321-1343, 1416-1436, 1442-1484 | past `MOST_PIECES` pieces, pieces made fuller by copying them into larger blocks |
| `ChainWriter::append`, `ByteBuf::own_table` | 1503-1540, 1133-1180 | more than `MOST_PIECES` pieces refused (1516); the table grown by doubling up to it (1139) |
| `z_slice_copy_from_buf`, `z_string_copy_from_str`, `_substr`, `z_bytes_copy_from_buf`, `z_bytes_to_slice`, `z_bytes_to_string` | bytes.rs 2905, 3007, 3028, 2275, 2379, 2398 | one block each: **refused past 4,352 bytes** (4,351 for a string, which carries its terminator) |

Code bytes of the area, as read before (explain reports of main `e54abad383`, before BW-1, in
`docs/size/steps/byte-writer-loop.md` 2 and 5): `ChainWriter::write_all` 1,815 and
`ChainWriter::gather` 636 after BW-1, `ByteBuf::own_table` 762 / 856 / 856,
`Block::with_room` and its drop 326 / 309 / 309 (api / client / peer). PA-1's base is read
by body again before PA-2 is built (section 5).

### 2.3 What a value costs wz today, by case

| request (default limits) | block taken | bytes |
|---|---|---:|
| a payload, slice or string of 1 to 48 bytes (47 for a string) | small | 64 |
| 49 to 1,024 bytes | medium | 1,040 |
| 1,025 to 4,352 bytes | largest | 4,368 |
| past 4,352 bytes | none | refused, -78, with 137,024 bytes of the pools free |
| a chain's table of 2 to 42 pieces | medium | 1,040 |
| a writer past 16 pieces | the pieces copied into fuller blocks | up to 2 x the largest room copied |

The pools' memory is 64 x 256 + 1,040 x 32 + 4,368 x 20 = **137,024 bytes** by default, and a
value is refused while most of it is free: the pools give each size its own memory, so the limit
of one value is the largest block, not the memory. That is the defect. Its history:
`docs/c-abi-no-heap-pools.md` 4.1 and U9 tell how a buddy area of `HELD_PAYLOAD_BYTES`
(2026-11-23) became the three pools (2026-11-25), the buddy splitting and joining its blocks in
halves; section 3.8 says why this replacement is not that buddy again.

## 3. The target

### 3.1 One memory, one allocator

The three pools become **one arena**: the same bytes of the same region, laid where the three
pools are laid today and taken when they are taken (on an on-use session too, where the pool is
taken at the first payload, `docs/size/steps/heap-native.md` 3.7), run by one good-fit allocator. Every block the doors take, a payload's, a
piece's, a table's, an alias record's, a slice's, a string's, a kept sample's, comes from it, and a
block given back joins its free neighbours at once. There is no size of block and no count of
pieces: a value is refused only when the arena cannot hold it (3.5).

The allocator is TLSF, two-level segregated fit (M. Masmano, I. Ripoll, A. Crespo, J. Real,
"TLSF: a new dynamic memory allocator for real-time systems", ECRTS 2004): free blocks on lists by
size class, a first level by the power of two and a second level of 2^SLI linear classes inside
it, a bitmap of non-empty lists at each level, so a take and a give are a constant number of steps;
blocks joined by boundary tags (D. E. Knuth, The Art of Computer Programming, vol. 1, 2.5, the
boundary-tag method). It is written once, in `wz-heap` beside `ChunkTable` (PA-1), with no
heap and no `alloc`, over a span it is handed.

### 3.2 The block

| word | used block | free block |
|---|---|---|
| 0 (head) | `refs`, the holders (unchanged) | `next` and `prev` of its free list, two `u32` granule indices (32-bit: in the body's first word) |
| 1 (head) | `room`: the block's bytes less the head, with the doors' flags as today in the high bits and the arena's two in the low four bits, which a size in granules of 16 always leaves zero: `FREE` (clear) and `PREV_FREE` | the same word: the size, `FREE` set |
| last | the value's bytes | the block's size again (the boundary tag), read by the block after it when it is given back |

So the head stays 16 bytes and is still a receive cell's layout; a used block carries nothing more
than today; the allocator's links and tag live in free memory. The granule is 16 (`SLOT_ALIGN`),
the least block 32 (head, links, tag). `Block::room` masks the low four bits as it masks the
flags (bytes.rs:452), and `Block::with_room` writes `refs` and keeps the arena's bits of
`room`, as dlmalloc's chunk keeps its in-use bits in the low bits of its size.

### 3.3 The control block

`FL` first-level classes of 2^SLI lists each, a list head a `u32` (a granule index, `u32::MAX`
for none), a second-level bitmap per class, a first-level bitmap, and the free bytes (one word): the
counter that refuses a chain before it takes a block (3.5) and that the object-pool report reads.
`FL` follows from the arena's bytes when the library is compiled (or from the program's
statement on os-host), so the control is a constant size per build:

| arena | bytes | FL (SLI 3) | control, SLI 3 (64 / 32-bit) | FL (SLI 2) | control, SLI 2 |
|---|---:|---:|---:|---:|---:|
| default limits | 137,024 | 12 | 408 / 404 | 13 | 228 / 224 |
| the host programs' (`HELD_SMALL_PAYLOAD_BLOCKS` 1,056) | 188,224 | 12 | 408 / 404 | 13 | 228 / 224 |
| ship (`host-peer-ext-admin`) | 6,106,304 | 17 | 576 / 572 | 18 | 312 / 308 |
| `deploy/zephyr-mcu-speed/arm_w.conf` (one medium block) | 1,040 | 5 | 180 / 176 | 6 | 112 / 108 |
| `deploy/zephyr-mcu-speed/arm_w_preset.conf` | 33,984 | 10 | 344 / 340 | 11 | 196 / 192 |
| `deploy/zephyr-capi-pico/prj.conf` (no payload blocks) | 0 | - | 0 | - | 0 |

The control is carved from the arena's own bytes, in whole granules (416 of a default build's),
so the region does not grow (question 6). It
replaces the three `ChunkPool` records of the payload pools and their counts in the
`object-pool` build.

### 3.4 What each value takes

| value | takes | as zenoh-pico |
|---|---|---|
| a slice, a string, `Flat`, `z_bytes_to_slice` / `_to_string`, an alias record, a table, a kept sample's laid parts (`Block::laid`), an admin text (`lend_area`) | one block of round16(16 + n) | one `z_malloc` of n |
| `z_bytes_copy_from_buf`, `ByteBuf::copy_of` / `_parts` | one block when one free block holds it (pico's one slice, so its contiguous view is the same); else a chain of the largest free blocks | three allocations, contiguous bytes |
| a writer's piece | pico's cut, unclamped: exactly the first write, then twice the last; when no free block holds the cut, the largest free block (stronger than pico, whose write is refused there, question 8) | `_z_slice_make` of the cut |
| a chain's table | grown by doubling, as `_z_svec_expand`: 16 + 8 + 24k bytes for k pieces, no bound but the memory | the vector, doubled |

### 3.5 The refusal rule

- A contiguous value is refused exactly when no free block holds round16(16 + n). The constant-time
  search rounds the request up to the next class, so it can miss a block of the request's own class
  that is large enough; before it refuses, the allocator walks that one list. A refusal therefore
  means no free block anywhere holds the value, which is zenoh-pico's rule (a `malloc` of a
  span the heap does not have), and the walk is paid only on the way to a refusal.
- A payload, a writer and a table are refused exactly when the free bytes cannot hold the bytes
  plus the heads of the blocks they would take and the table that lists them: checked against the
  free counter before a block is taken, then taken largest first.
- With nothing taken, the default arena holds one value of 137,024 - 416 (the control, carved in
  whole granules) - 16 = 136,592 bytes of room (136,591 for a string).
- Fragmentation is the residue no non-moving allocator removes (J. M. Robson, "Bounds for some
  functions concerning dynamic storage allocation", J. ACM 21(3), 1974): a contiguous value can be
  refused while the free bytes, scattered, would hold it. zenoh-pico's heap has the same residue;
  a payload does not, since it is taken as a chain.

### 3.6 Byte targets, by case (64-bit; 32-bit the same unless shown)

| item | zenoh-pico (glibc) | wz today | target |
|---|---:|---:|---:|
| block head | 8 per allocation (glibc chunk head) | 16 | 16 (unchanged) |
| granule / least block | 16 / 32 | 64 (small block) | 16 / 32 |
| chain link (one piece in the table) | 24 / 12 + a counted cell of 40 / 20 | 24 / 12 | 24 / 12 |
| table of k pieces | 24 x capacity, doubled | 1,040 for 2 to 42 | round16(24 + 24k): 80 for 2, 416 for 16 |
| allocator metadata per used block | glibc's head | 0 past the head | 0 past the head |
| allocator control | glibc's arena | 3 pool records | 408 (SLI 3) or 228 (SLI 2), carved from the arena |
| `z_bytes_copy_from_buf`, n = 1 | 112 | 64 | 32 |
| n = 63 | 160 | 1,040 | 80 |
| n = 1,024 | 1,120 | 1,040 | 1,040 |
| n = 1,025 | 1,120 | 4,368 | 1,056 |
| n = 4,352 | 4,448 | 4,368 | 4,368 |
| n = 4,353 | 4,448 | refused | 4,384 |
| n = 65,536 | 65,632 | refused | 65,552 |
| `z_string_copy_from_str` of 65,536 bytes | 65,552 | refused | 65,568 (the terminator kept) |
| `z_slice_copy_from_buf`, n = 136,592 | 136,600 and glibc's head | refused | 136,608: the whole default arena |
| a writer of 100,000 bytes in 1,000-byte writes | 100,000 in slices of 1,000, 2,000, ... and their cells | refused past 69,632 | 100,000 in pieces of pico's cuts, heads 16 each |

### 3.7 RAM by configuration

The arena is the bytes the three pools have today, so no build's region moves:

| build | payload memory today | arena | control (SLI 3) | region delta |
|---|---:|---:|---:|---:|
| default limits (nostd, pdef, api: host pages, not in their data or bss) | 137,024 | 137,024 | 408 | 0 |
| host programs, `scripts/lib/pico_upstream_programs.py` | 188,224 | 188,224 | 408 | 0 |
| ship (host pages, resident only where touched) | 6,106,304 | 6,106,304 | 576 | 0 |
| `arm_w.conf` (static `REGION_BLOCK`) | 1,040 | 1,040 | 176 (32-bit) | 0 |
| `arm_w_preset.conf` | 33,984 | 33,984 | 340 | 0 |
| `deploy/zephyr-capi-pico/prj.conf` | 0 | 0 | 0 | 0 |

Static data outside the region: the three `ChunkPool` records of the payload pools out (24 bytes
each on 64-bit, more with `commit-rows`), one span of the arena in (two words). The per-pool
counts of the `object-pool` build become the arena's (in use, high water, refused). RAM delta: 0
or less in every image.

### 3.8 Why this and not the others

- **A chain of fixed blocks beside a separate arena** (the decision's words): the memory would be
  split in two by a constant, so a string would be refused while the chain blocks are free and a
  payload while the arena is, which is the defect again at a larger size; and a fixed piece wastes
  its tail (a one-byte payload in a 256-byte piece). One arena serves both: a payload is still a
  chain of blocks (3.4), its blocks are the arena's. Question 1 keeps the choice the owner's.
- **A buddy allocator** (Knowlton 1965; Knuth 2.5): power-of-two blocks with a 16-byte in-band
  head round a 65,536-byte value to a 131,072-byte block and every value just past a power of two
  to twice it; it is the one wz had and left (`docs/c-abi-no-heap-pools.md` U9). TLSF's
  classes are 2^SLI per power of two, so its rounding is at most 1/8 (SLI 3) and the block is cut
  to the granule.
- **Fixed size classes** (today's pools, a slab per size): each class's memory is its own, so a
  value is refused while other classes are free; this is the cause of the defect.
- **Best fit over a sorted tree**: fewer misses than a segregated fit, but a take or a give is a
  walk, not a constant; TLSF with the one-list walk before a refusal answers the same as best fit
  wherever best fit takes a block of the request's own class, and keeps a constant time otherwise.

### 3.9 Flash, by image (est.)

The four judged images all link the doors, the same in each (as BW-1 measured, the same delta in
nostd, pdef and api):

| part | each image (x86-64), est. |
|---|---:|
| TLSF take (map, bitmap search, list walk before a refusal, split) and give (join both sides, insert), PA-2 | +1,000 to +1,500 |
| deleted at PA-2: `take_payload`'s walk, the payload half of `give_back` | -200 to -300 |
| a chain taken largest first (the copy's fallback, a writer's piece), PA-3 | +200 to +400 |
| deleted at PA-3: `make_room`, `gather`, `ByteBuf::advance`, the cut's clamp, the limit checks | -700 to -1,200 |
| the one limit and the report in bytes, PA-4 | -100 to +150 |
| **net** | **-400 to +1,150** |

RAM in every image 0 (3.7). ship carries the `object-pool` report as well (PA-4). A size
class's code is shared by every value, so no image that leaves a door off pays for it.

## 4. Every wz body the replacement deletes

No old path stays beside the new one: at PA-4 none of these exists.

| body | where | step |
|---|---|---|
| the three payload pools: `PAYLOAD_CLASSES`, `PAYLOAD_BLOCKS`, `payload_pool`, `PAYLOADS_END`'s three rows, `Plan::with_payloads`, `Counts.payload_blocks`, the three `HELD_ROWS` rows | process_pool.rs:130, 151-155, 331-353, 609, 803-821, 250-299 | PA-2 |
| `Pools::take_payload`, the payload half of `Pools::give_back`, `lies_in_payloads` | 1075-1105, 1166-1190, 1154-1160, 2218-2224 | PA-2 |
| `LARGEST_MESSAGE`, `LARGEST_BLOCK`, `larger` | 134-147, 158-164 | PA-3 |
| `LARGEST_ROOM`, `MOST_PIECES`, the cut's clamp and its last-piece branch | bytes.rs:1204, 656, 1262-1273 | PA-3 |
| `ChainWriter::write_all`'s refusal past `LARGEST_ROOM` x `MOST_PIECES`, `open`'s turn to `make_room` | 1288-1290, 1323-1325 | PA-3 |
| `ChainWriter::make_room`, `ChainWriter::gather`, `ByteBuf::advance` (used by `gather` alone) | 1416-1436, 1442-1484, 1182-1190 | PA-3 |
| `append`'s piece limit, `own_table`'s `.min(MOST_PIECES)` | 1516, 1139 | PA-3 |
| the limit `PAYLOAD_CHAIN_PIECES` and its use in `crates/wz-session-core/src/byte_run.rs:28, 538` | `deploy/Kconfig.limits`, `deploy/wz-config.toml`, the generated `caps_generated.rs`, `caps_binding_generated.rs`, `limits_generated.rs`, `items_generated.rs` | PA-3 |
| the limits `PAYLOAD_SMALL_BLOCK_BYTES`, `PAYLOAD_MEDIUM_BLOCK_BYTES`, `HELD_SMALL_PAYLOAD_BLOCKS`, `HELD_MEDIUM_PAYLOAD_BLOCKS`, `HELD_LARGE_PAYLOAD_BLOCKS`, for one, `HELD_PAYLOAD_BYTES` | the same files, `crates/wz-session-core/src/caps.rs:360-389`, the profiles under `configs/profiles/`, the Zephyr fragments, `deploy/zephyr-mcu-speed/src/main.c`'s three `BUILD_ASSERT`s | PA-4 |
| the object-pool kinds `ZEXT_OBJECT_POOL_KIND_*_PAYLOAD_BLOCK` (24, 25, 26) and the three counts of the program's statement | `crates/wz-capi-core/include/zext/memory.h:54-66, 521-523`, `crates/wz-capi-pico/src/object_pool.rs`, `config_limits.rs` | PA-4 (question 5) |

The tests that name these are rewritten in the step that deletes them: `process_pool.rs`'s
`LARGEST_BLOCK` and pool-layout tests (2649-2653, 2675-2683, 3568, 3650, 3693, 4724),
`bytes.rs`'s writer tests past `MOST_PIECES` (3573-4073), `pubsub.rs` 7850, 8313, 8380,
`query.rs` 3223, `placed_channel.rs` 2162, `object_pool.rs` 958, and the integration tests
`object_pool_doors.rs`, `object_pool_unread_limits.rs`, `config_plan_door.rs`,
`tests/it/programs.rs`.

## 5. The steps, in landing order

Each lands alone, with its tests green, as soon as it is ready; each is measured by
`bash scripts/size-verdict.sh nostd pdef api ship` against the merge base the command gives, its
deltas and the symbols that moved written in its register row, RAM read the same way. The
replacement is judged at PA-4 (5.5).

### 5.1 PA-1: the allocator, alone

`wz_heap::FitArena` (name to be fixed in the step): TLSF over a span it is handed, the block
of 3.2, the control of 3.3 sized by a constant, take / give / free bytes / largest free block.
Nothing calls it yet, so no image links it. Tests, in `wz-heap`: a take and its give leave the
arena as it was (one free block); a split's rest goes back on its list; a give joins the free block
after, before, and both; the least block is 32 and a take of 0 is refused; a request the
constant-time search misses but a block of its own list holds is taken (the walk of 3.5), and a
request no free block holds is refused with the free bytes unchanged; a model check: random takes
and gives against a list of spans, after each the free bytes equal the model's, no two free blocks
touch, no two used blocks overlap; the control's bytes for the arenas of 3.3. Measured: 0 in every
image (estimate 0).

### 5.2 PA-2: the three pools become the arena

The region lays one arena of the three pools' bytes (from the same five limits, so nothing a build
or a program states changes yet), `take_block` takes from it, `give_back_block` passes the
size it already has, `Block::room` and `with_room` keep the arena's bits. From this step a
contiguous value is refused only when no free block holds it: `z_string_copy_from_str` of 65,536
bytes is `Z_OK` on the default limits. The writer's clamp and piece limit are untouched (PA-3).
Tests: the doors at 4,352, 4,353, 65,536 and 136,592 bytes (slice, string, payload copy) Z_OK, and
136,593 refused with -78 and the gravestone; an arena filled by small payloads refuses a large
string, and the same string is taken once one of them is dropped; a block given back is taken
again; a receive cell's head is still read as a block's (the layout assertion). Estimate +700 to
+1,300 in each image (the allocator linked, the pool walk deleted); RAM 0. A take is a bitmap
search and a split where it was a list's pop: the put's instruction count is read on the
performance matrix as a cost, not a verdict.

### 5.3 PA-3: chains bounded by the memory alone

The writer's cut is pico's, unclamped, falling back to the largest free block; a table grows by
doubling with no bound; a payload copy falls back to a chain when no free block holds it; the
limit `PAYLOAD_CHAIN_PIECES` and every body of section 4 marked PA-3 go. Tests: a writer of
100,000 bytes in 1,000-byte writes on the default limits (where it was refused past 69,632); a
writer past the arena refused and cut back to what it held; an append of 40 payloads (past the old
16); a payload copy of 100,000 bytes into an arena whose largest free block is 60,000 is a chain of
two pieces, and its `z_bytes_to_slice` is -78 there and Z_OK once a block that large is free.
Estimate -300 to -1,000 in each image (the bodies deleted, the fallback added); RAM 0.

### 5.4 PA-4: one limit

`HELD_PAYLOAD_BYTES` (default 137,024) replaces the five limits of section 4 in Kconfig,
`deploy/wz-config.toml`, the profiles, the Zephyr fragments and `main.c`'s assertion; the
program's statement and the object-pool report read the arena (question 5); the generator's output
committed (`python3 scripts/lib/wz_config.py --write`); the ABI register moved with the header.
Tests: a build of `HELD_PAYLOAD_BYTES` 0 refuses every copy with -78; a program's statement of
more bytes than the build's is refused as a count past it is today; the report's in-use and high
water follow a take and a give. Estimate -100 to +150 in each image; RAM 0.

### 5.5 Completion, judged at PA-4

- no value a program makes is refused while a free block holds it (a contiguous value) or the free
  bytes hold it (a payload, a writer, a table): the tests of 5.2 and 5.3;
- none of the bodies of section 4 is left;
- RAM 0 in every image, the region of every build the bytes it had;
- flash within the estimate of 3.9, the deltas of each step in its row.

## 6. What the differential cells will show

`docs/capi-pico-differential.md` classes the text and the payload size: `text` has the class
"longer than the arm's limit that bounds it" (3.1), the payload size role the classes below, at and
above each limit of the arm, read from its `config.h` (3.2); an equal record means an equal
return code and an equal observation (4.2, 4.3); allocation failure is compared only as a property,
a clean error and no leak, in the sanitizer arm (10). No cell is in
`deploy/capi-pico-differential/cells.toml` yet; once the cell runner holds them:

| cell | zenoh-pico | wz today | wz at PA-2 | wz at PA-3 / PA-4 |
|---|---|---|---|---|
| `z_string_copy_from_str`, `z_slice_copy_from_buf`, `z_bytes_copy_from_buf` below and at `FRAG_MAX_SIZE` | Z_OK | Z_OK | equal | equal |
| the same, from 4,353 bytes to the arena's largest free block (default 136,592) | Z_OK | -78: **differs** | equal | equal |
| a writer, `z_bytes_writer_write_all` past 69,632 bytes in total, an append past 16 payloads | Z_OK | -78: **differs** | -78: differs | equal |
| any of them past the arena's bytes | Z_OK on a host heap | -78 | -78 | -78: a property cell (clean -78, gravestone, no leak), the arena's bytes read from the arm's `config.h` as `HELD_PAYLOAD_BYTES`, a role limit like `FRAG_MAX_SIZE` |

The class "longer than the arm's limit" then names a limit both libraries have in kind: the heap's
size for zenoh-pico, the arena's for wz; past it neither is equal by value, both are held to the
property. The ship arm states `FRAG_MAX_SIZE` 300,000: its cells up to its arena (6,106,304 less
its control) are equal.

## 7. Open questions for the owner

1. **One arena, or a split.** This note serves chains and contiguous values from one arena (3.8),
   because a fixed split refuses one kind while the other's memory is free. The decision's words
   name a chain of fixed blocks beside an arena. Keep one arena? If a split is wanted for isolation
   (a string cannot starve payloads), at what ratio, and is -78 then right while the other side has
   memory?
2. **TLSF, SLI 2 or 3.** SLI 3 rounds a request up by at most 1/8 and costs 408 bytes of control in
   a default build; SLI 2 at most 1/4 and 228. Or a buddy, which this note advises against (3.8)?
3. **Retire `PAYLOAD_CHAIN_PIECES`.** A payload's pieces are then bounded by the memory alone,
   as zenoh-pico's slices are. It also decides whether a lent run exists
   (`byte_run.rs:28`); after it, always. Retire it?
4. **One limit.** `HELD_PAYLOAD_BYTES`, default 137,024 (today's sum, RAM unchanged), in place of
   the five; the host programs' statement of 1,056 small blocks becomes 188,224 bytes, the Zephyr
   fragments their sums (1,040; 33,984; 0). Is the name and default right, and may the five go in
   one step (a build that states them is refused, not translated)?
5. **ABI.** `payload_bytes` of the program's statement is refused today when not 0; it becomes the
   arena's bytes. The three block counts: refused when not 0 (a breaking revision), or read as
   bytes (count x today's block size, summed), so a program written for the pools still opens? And
   the object-pool report's three payload kinds (24, 25, 26) become one kind, reported in bytes
   (in use, high water, refused, largest free block)?
6. **The control's bytes.** Carved from the arena (RAM unchanged; a default build holds 416 bytes
   less of values; `arm_w.conf`'s 1,040-byte arena keeps 864) or added on top (+416 / +176
   RAM)? A program that sized the pools exactly for its counts may need the arena stated a little
   larger, and a mixture of sizes can now fragment.
7. **A kept sample.** `Block::laid` lays a kept sample's key and bytes in one block. Keep it one
   block (refused when no free block holds it, as zenoh-pico's `malloc`), or fall back to a chain
   as a payload copy does?
8. **Stronger than zenoh-pico.** A writer's piece and a payload copy fall back to the largest free
   block where zenoh-pico's single allocation is refused. A cell of a fragmented heap cannot be made
   equal anyway (section 6); is the stronger answer wanted, or should the writer refuse where
   zenoh-pico would?
