# The payload memory as one arena: values as large as the memory, with no heap

Status: design, 2026-12-18, revised to the owner's decision of 2026-12-19; lane
capi-pico-arena-design-1218. Replacement PA, steps PA-1 to PA-5 (section 5,
`deploy/size-steps/register/PA-*.toml`). PA-1, the allocator and its measurement, is written
(`crates/wz-heap/src/tlsf.rs`); nothing links it yet. Every figure marked "est." is an estimate,
every other one is read from the source at the pin, computed from the constants this note names,
or read from PA-1's replay (5.1). Kind: a structural replacement, asked for by a correctness
requirement (owner, 2026-12-18), judged at PA-5 (section 5.6).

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

The owner's decision of 2026-12-19 fixed the questions this note had asked (section 7):

- one arena, run by TLSF (Masmano et al. 2004: a constant number of steps per take and give, and
  a proven bound on the worst fragmentation); PA-1's replay picks the second level (SLI 2 or 3)
  and the first level's floor, a binary buddy measured beside it as the baseline only;
- no fallback to the largest free block: what the data path will keep is reserved when the entity
  that keeps it is declared or opened (admission control, 3.10), so the data path never fails to
  allocate and a refusal is only ever a declaration's return value;
- `PAYLOAD_CHAIN_PIECES` retired; one limit, `HELD_PAYLOAD_BYTES`; a statement in block counts
  accepted and turned into bytes, the usage report given a kind in bytes; the control carved from
  the arena; a kept sample a chain where its payload is a share of received memory; a default
  build's RAM unchanged.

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
## 3. The target

### 3.1 One memory, one allocator

The three pools become **one arena**: the same bytes of the same region, laid where the three
pools are laid today and taken when they are taken (on an on-use session too, where the pool is
taken at the first payload, `docs/size/steps/heap-native.md` 3.7), run by one good-fit allocator. Every block the doors take, a payload's, a
piece's, a table's, an alias record's, a slice's, a string's, a kept sample's, comes from it, and a
block given back joins its free neighbours at once. There is no size of block and no count of
pieces: a value a program makes is refused only when no free block holds it (3.5), and what the
session keeps for an entity is reserved when the entity is made (3.10).

The allocator is TLSF, two-level segregated fit (M. Masmano, I. Ripoll, A. Crespo, J. Real,
"TLSF: a new dynamic memory allocator for real-time systems", ECRTS 2004): free blocks on lists by
size class, a first level by the power of two and a second level of 2^SLI linear classes inside
it, a bitmap of non-empty lists at each level, so a take and a give are a constant number of steps;
blocks joined by boundary tags (D. E. Knuth, The Art of Computer Programming, vol. 1, 2.5, the
boundary-tag method). It is written once, `wz_heap::tlsf::Tlsf<SLI, SHIFT>` (PA-1), with no heap
and no `alloc`, over a span it is handed. Below the first level's floor, 2^(SLI + SHIFT) granules,
the classes are linear, 2^SHIFT granules wide. PA-1's replay picked SLI 2 with a floor of 128 bytes
(SHIFT 1), the control of 240 bytes in a default build (5.1).

### 3.2 The block

| word | used block | free block |
|---|---|---|
| 0 (head) | `refs`, the holders (unchanged) | unread by the allocator |
| 1 (head) | the size word: the block's bytes, head included, in granules of 16, so its low four bits are the arena's: `FREE` (bit 0, clear) and `PREV_FREE` (bit 1); its top four bits the holder's flags (`ALIAS` 63, `RECEIVE` 62, `TABLE` 61), which the allocator neither reads as size nor keeps when the block is given back | the same word: the size, `FREE` set |
| 2 (body) | the value's bytes | `next` and `prev` of its free list, two `u32` granule indices |
| last | the value's bytes | the block's size again (the boundary tag), read by the block after it when it is given back |

So the head stays 16 bytes and is still a receive cell's layout; a used block carries nothing more
than today; the allocator's links and tag live in free memory. The granule is 16 (`SLOT_ALIGN`),
the least block 32 (head, links, tag). At PA-2 `Block::room` reads the size word less the head
and the holder's bits, and `Block::with_room` writes `refs` and the holder's bits and keeps the
arena's, as dlmalloc's chunk keeps its in-use bits in the low bits of its size.

### 3.3 The control block

`FL` first-level classes of 2^SLI lists each: a list head a `u32` (a granule index, `u32::MAX`
for none) and a `u32` second-level bitmap per class, carved from the start of the span in whole
granules. The first-level bitmap, the area's start and size and the free bytes (the counter the
reservations and the usage report read) are the allocator's own record, a static of 40 bytes
(64-bit) beside the three `ChunkPool` records it replaces. `FL` follows from the arena's bytes
when the library is compiled (or from the program's statement on os-host), so the control is a
constant size per build; `Tlsf::control_bytes` computes it, and its test holds the default's:

| arena | bytes | SLI 3, floor 128 B: FL / control | SLI 3, floor 256 B | SLI 2, floor 64 B | SLI 2, floor 128 B |
|---|---:|---:|---:|---:|---:|
| default limits | 137,024 | 12 / 432 | 11 / 400 | 13 / 272 | 12 / 240 |
| the host programs' (`HELD_SMALL_PAYLOAD_BLOCKS` 1,056) | 188,224 | 12 / 432 | 11 / 400 | 13 / 272 | 12 / 240 |
| ship (`host-peer-ext-admin`) | 6,106,304 | 17 / 624 | 16 / 576 | 18 / 368 | 17 / 352 |
| `deploy/zephyr-mcu-speed/arm_w.conf` (one medium block) | 1,040 | 5 / 192 | 4 / 144 | 6 / 128 | 5 / 112 |
| `deploy/zephyr-mcu-speed/arm_w_preset.conf` | 33,984 | 10 / 368 | 9 / 336 | 11 / 224 | 10 / 208 |
| `deploy/zephyr-capi-pico/prj.conf` (no payload blocks) | 0 | - | 0 | - | 0 |

Every field is a `u32`, so the control is the same on 32-bit. The shape chosen (5.1) is SLI 2, floor
128 B: 240 bytes in a default build, 352 in ship, 112 in `arm_w.conf`, 208 in `arm_w_preset.conf`. It is carved from the arena's own
bytes (owner, 2026-12-19), so the region does not grow; it replaces the three `ChunkPool` records
of the payload pools and their counts in the `object-pool` build.

### 3.4 What each value takes

| value | takes | as zenoh-pico |
|---|---|---|
| a slice, a string, `Flat`, `z_bytes_to_slice` / `_to_string`, an alias record, a table, an admin text (`lend_area`) | one block of round16(16 + n), from the free arena | one `z_malloc` of n |
| `z_bytes_copy_from_buf`, `ByteBuf::copy_of` / `_parts` | one block, from the free arena (pico's one slice, so its contiguous view is the same) | three allocations, contiguous bytes |
| a writer's piece | pico's cut, unclamped: exactly the first write, then twice the last | `_z_slice_make` of the cut |
| a chain's table | grown by doubling, as `_z_svec_expand`: 16 + 8 + 24k bytes for k pieces, no bound but the memory | the vector, doubled |
| a sample, query or reply a zext entity keeps (a zext channel's element, a cache's or a recovery's sample) | a slot of the entity's reservation (3.10), never the free arena; its payload is a chain where it is a share of received memory, laid in the slot (`Block::laid`) otherwise | one `z_malloc` per element on the data path |
| an element of a zenoh-pico channel | one block from the free arena when it arrives; refused: dropped and counted (3.10) | the same, dropped and logged |

### 3.5 The refusal rule

- A value a program makes at a call (every row of 3.4 but the last) is refused exactly when no free
  block holds round16(16 + n), with -78 at that call and the gravestone. The constant-time search
  rounds the request up to the next class, so it can miss a block of the request's own class that
  is large enough; before it refuses, `Tlsf::take` walks that one list. A refusal therefore means
  no free block anywhere holds the value, which is zenoh-pico's rule (a `malloc` of a span the
  heap does not have), and the walk is paid only on the way to a refusal.
- There is no fallback (owner, 2026-12-19): a payload copy or a writer's piece is not cut into the
  largest free blocks when no free block holds it; it is refused as zenoh-pico's single
  allocation is.
- What a zext entity keeps is never refused on the data path: it lies in a reservation taken when
  the entity was made, and a refusal is that entity's constructor's, declaration's or open's
  return value (3.10). A zenoh-pico channel's element is taken when it arrives, as zenoh-pico's
  is, and dropped and counted when the free arena refuses it.
- With nothing taken or reserved, the default arena holds one value of 137,024 - 240 (the control
  of SLI 2, floor 128 B) - 16 = 136,768 bytes of room (136,767 for a string).
- Fragmentation is the residue no non-moving allocator removes (J. M. Robson, "Bounds for some
  functions concerning dynamic storage allocation", J. ACM 21(3), 1974): a contiguous value can be
  refused while the free bytes, scattered, would hold it. zenoh-pico's heap has the same residue;
  TLSF bounds it (Masmano et al. 2004), PA-1 measures it on the programs' patterns (5.1), and a
  reservation is taken whole, so it cannot reach the data path.

### 3.6 Byte targets, by case (64-bit; 32-bit the same unless shown)

| item | zenoh-pico (glibc) | wz today | target |
|---|---:|---:|---:|
| block head | 8 per allocation (glibc chunk head) | 16 | 16 (unchanged) |
| granule / least block | 16 / 32 | 64 (small block) | 16 / 32 |
| chain link (one piece in the table) | 24 / 12 + a counted cell of 40 / 20 | 24 / 12 | 24 / 12 |
| table of k pieces | 24 x capacity, doubled | 1,040 for 2 to 42 | round16(24 + 24k): 80 for 2, 416 for 16 |
| allocator metadata per used block | glibc's head | 0 past the head | 0 past the head |
| allocator control | glibc's arena | 3 pool records | 240 (SLI 2, floor 128 B), carved from the arena, and a record of 40 |
| `z_bytes_copy_from_buf`, n = 1 | 112 | 64 | 32 |
| n = 63 | 160 | 1,040 | 80 |
| n = 1,024 | 1,120 | 1,040 | 1,040 |
| n = 1,025 | 1,120 | 4,368 | 1,056 |
| n = 4,352 | 4,448 | 4,368 | 4,368 |
| n = 4,353 | 4,448 | refused | 4,384 |
| n = 65,536 | 65,632 | refused | 65,552 |
| `z_string_copy_from_str` of 65,536 bytes | 65,552 | refused | 65,568 (the terminator kept) |
| `z_slice_copy_from_buf`, n = 136,768 | 136,768 and glibc's head | refused | 136,784: the whole default arena |
| a writer of 100,000 bytes in 1,000-byte writes | 100,000 in slices of 1,000, 2,000, ... and their cells | refused past 69,632 | 100,000 in pieces of pico's cuts, heads 16 each |
| a FIFO channel of capacity c (`z_fifo_channel_sample_new`) | the ring of c element pointers; each element `z_malloc`ed when it arrives | the channel's own slots | as zenoh-pico: each element taken from the free arena when it arrives (3.10) |
| a channel of depth d and element bytes e (the zext constructor, 3.10) | - | - | d x round16(16 + e), reserved at construction |

### 3.7 RAM by configuration

The arena is the bytes the three pools have today, so no build's region moves:

| build | payload memory today | arena | control (SLI 2, floor 128 B) | region delta |
|---|---:|---:|---:|---:|
| default limits (nostd, pdef, api: host pages, not in their data or bss) | 137,024 | 137,024 | 240 | 0 |
| host programs, `scripts/lib/pico_upstream_programs.py` | 188,224 | 188,224 | 240 | 0 |
| ship (host pages, resident only where touched) | 6,106,304 | 6,106,304 | 352 | 0 |
| `arm_w.conf` (static `REGION_BLOCK`) | 1,040 | 1,040 | 112 | 0 |
| `arm_w_preset.conf` | 33,984 | 33,984 | 208 | 0 |
| `deploy/zephyr-capi-pico/prj.conf` | 0 | 0 | 0 | 0 |

Static data outside the region: the three `ChunkPool` records of the payload pools out (24 bytes
each on 64-bit, more with `commit-rows`), the allocator's record in (40 bytes on 64-bit). The
per-pool counts of the `object-pool` build become the arena's (in use, reserved, high water,
refused). RAM delta: 0 or less in every image. What changes is what the same bytes hold: a
reservation (3.10) takes its entity's worst case out of the free arena while the entity lives.

### 3.8 Why this and not the others

- **A chain of fixed blocks beside a separate arena**: the memory would be split in two by a
  constant, so a string would be refused while the chain blocks are free and a payload while the
  arena is, which is the defect again at a larger size. One arena serves both (owner, 2026-12-19).
- **A buddy allocator** (Knowlton 1965; Knuth 2.5): power-of-two blocks with a 16-byte in-band
  head round a 65,536-byte value to a 131,072-byte block and every value just past a power of two
  to twice it; it is the one wz had and left (`docs/c-abi-no-heap-pools.md` U9). PA-1 measures it
  as the baseline (5.1): on every pattern of the programs it needs 1.3 to 2 times the peak of live
  bytes where TLSF needs 1.0 to 1.5, and on the sweep it refuses 20 requests with the bytes free
  where TLSF refuses none; the adversary's pattern makes both refuse with the bytes free.
- **Fixed size classes** (today's pools, a slab per size): each class's memory is its own, so a
  value is refused while other classes are free; this is the cause of the defect.
- **Best fit over a sorted tree**: fewer misses than a segregated fit, but a take or a give is a
  walk, not a constant; TLSF with the one-list walk before a refusal answers the same as best fit
  wherever best fit takes a block of the request's own class, and keeps a constant time otherwise.
- **A fallback to the largest free block** (this note's first form): a copy or a writer would
  succeed as a chain where zenoh-pico refuses, but the data path would still allocate and could
  still fail; the owner chose admission control instead (2026-12-19), which moves every failure to
  a declaration.

### 3.9 Flash, by image (est.)

The four judged images all link the doors, the same in each (as BW-1 measured, the same delta in
nostd, pdef and api):

| part | each image (x86-64), est. |
|---|---:|
| TLSF take (map, bitmap search, list walk before a refusal, split) and give (join both sides, insert), PA-2 | +1,000 to +1,500 |
| deleted at PA-2: `take_payload`'s walk, the payload half of `give_back` | -200 to -300 |
| deleted at PA-3: `make_room`, `gather`, `ByteBuf::advance`, the cut's clamp, the piece limit's checks | -700 to -1,200 |
| the reservations: take at a constructor, a slot per kept element, release at the drop, PA-4 | +300 to +700 |
| the one limit, a statement in block counts turned into bytes, the report in bytes, PA-5 | -100 to +150 |
| **net** | **-300 to +1,450** |

RAM in every image 0 (3.7). ship carries the `object-pool` report as well (PA-5). A size
class's code is shared by every value, so no image that leaves a door off pays for it.

### 3.10 The reservation (admission control)

The owner's rule (2026-12-19): an entity that will keep data the session delivers takes its worst
case out of the arena when it is made, so the data path never allocates and never fails; a
refusal is the made entity's return value and nothing else. The worst case is the entity's own,
declared with it (coordinator, 2026-12-19): its **depth** d, how many elements it keeps at once,
and its **element bytes** e, the most one element holds (its key and its payload); it reserves
d x round16(16 + e). Growing the arena to a host's scale is not the answer to a large reservation;
a smaller e is. What zenoh-pico does not have is spelt with a `zext` name, and the zenoh-pico
names keep zenoh-pico's behaviour.

**Who reserves.**

| entity | made by | reserves |
|---|---|---|
| a zext channel of samples, queries or replies | `zext_channel_*_new_in`, its options' `capacity` (d) and a new field `element_bytes` (e) of `zext_channel_options_t`, read by its `struct_size` as the fields after `max_bytes` are (`crates/wz-capi-pico/src/placed_channel.rs:72`) | d slots of e |
| an advanced publisher's cache, an advanced subscriber's recovery | its declaration, the zext options' depth and a new `element_bytes` | depth slots of e |
| the admin space's texts | the session's open, with the admin space on | its texts' bytes |
| a zenoh-pico channel (`z_fifo_channel_*_new`, `z_ring_channel_*_new`) | its constructor | nothing: as zenoh-pico, each element is taken from the free arena when it arrives (`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @ `elem_owned_type *internal_elem = (elem_owned_type *)z_malloc(sizeof(elem_owned_type));`, line 71), and one the arena refuses is dropped, as zenoh-pico drops it at lines 73-74, and counted |

e left 0 is the default: today's largest element, `LARGEST_BLOCK` less the head (the largest
message and the largest key; 4,352 by default). An element larger than its entity's e is not
kept, and counted where the channel's counts are (`zext_channel_counts_t::refused`, as an element
past `max_bytes` is today). The slots are taken all or none, each a block of round16(16 + e), so
fragmentation cannot fail the data path either.

**When it is released.** At the entity's drop or undeclaration, once its last kept element is
gone: an element a program has received keeps its slot until the program drops it (the slot is
lent, not copied), so a zext channel's depth counts the elements the program holds as well as the
ones queued.

**The refusal.** A reservation the free arena cannot hold is refused with
`Z_ERR_SYSTEM_OUT_OF_MEMORY` (-78) at the constructor, declaration or open, the entity left
gravestoned and nothing taken. On the data path a full channel behaves as its options say
(`ZEXT_CHANNEL_FULL_REFUSE` or `ZEXT_CHANNEL_FULL_DROP_OLDEST`), never by a refusal of memory.

**Where it differs.**

- zenoh-pico's channels and wz's channels of the zenoh-pico names behave alike: the element is
  allocated on the data path and dropped when memory refuses it. A program of the zenoh-pico
  preset sees zenoh-pico's behaviour by default; wz counts the drop where zenoh-pico only logs it.
- A zext channel refuses at its constructor what zenoh-pico would drop later, with the value
  zenoh-pico's constructor gives when its own allocation is refused
  (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`, handlers.h lines 95, 100), and drops nothing for want of memory.
- A zext channel's depth counts the elements the program holds; zenoh-pico's capacity counts the
  queued ones only.
- Upstream zenoh (Rust) takes every buffer from the process's global allocator, where a refused
  allocation is the runtime's allocation-failure handling, not a value an API returns; it has no
  admission.

**What it costs.** d x round16(16 + e) while the entity lives. A default arena (136,784 bytes after
the control) holds 31 elements of the default e (4,352) in all, or 1,068 of e = 112 (a key of
64 and a payload of 32); ship, e left at its default (300,256), holds 20, so a ship program that
keeps many elements states its e.

As built (PA-4, the zext channels): a reservation is one block of the arena, its span: after the
block's head, the span's counts (the slots and the bytes each holds) and a word of free bits for
each 64 slots (32 on a 32-bit target), in whole granules, then the d slots, each laid out as a
block of 16 + round16(e) + 16 bytes. A slot's last granule holds the span's address, which the
slot's last holder reads to give it back: a block's room word holds whole granules and its top four
bits are the holder's, so neither the slot's index nor the span's address fits there, and an index
in the word would bring back the branch in `room` that PA-3 removed (coordinator, 2026-12-19). So a
reservation takes 16 + round16(W x (2 + ceil(d / 64))) + d x (32 + round16(e)) bytes where this
section states d x round16(16 + e): 16 bytes a slot more, and 48 or more for the span. Four slots
of the default e take 17,584 bytes against 17,472 (+112, 0.6 %); 256 of them 1,122,368. A put
claims a free bit by compare-and-swap with one share of the span; the copy is laid in the claimed
slot (`Block::laid`, the claim handed down through the element's keep copy), and a copy past e
leaves the claim unfilled and is counted refused, the arena untouched. The slot's last holder sets
its bit back and lets its share go; the channel lets its own share go at its release, so the span
goes back to the arena once the channel is gone and the program has dropped the last element it
received.

The default capacity (owner, 2026-12-19; at PA-5, coordinator 2026-12-20) is min(HELD_SAMPLES,
the most places of the default e whose reservation the build's arena takes while it holds nothing
else), at least 1 (`placed_channel.rs` `default_capacity`, worked out when the library is
compiled from `process_pool.rs` `BUILT_ARENA_AREA` and `Reservation::slots_within`). Until PA-5
the first term was HELD_LARGE_PAYLOAD_BLOCKS, the payloads of the largest size a program holds at
once; that limit is retired with the block counts, and HELD_SAMPLES, the samples a program holds at
once, states the same thing of what a channel holds until the program takes it, so the rule keeps
its form; a channel of the default options is made in every profile, the smallest among them. No count in the limits divides the arena among several channels: a program with a second
channel states its capacity or its e, as a zenoh-pico or zenoh-c program states every channel's
capacity (`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @ `if (capacity < 1) {`).
Per profile, e = round16(message + key + 16) - 16 and the arena its counts state:

| profile | e | arena (blocks' area) | admitted | HELD_SAMPLES | default capacity | before PA-5 |
|---|---|---|---|---|---|---|
| the limits' defaults | 4,352 | 136,784 | 31 | 18 | 18 | 20 |
| host-peer, host-peer-ext, host-dtls | 4,352 | 187,984 | 42 | 800 | 42 | 20 |
| host-peer-ext-admin, host-peer-all, and their -st | 300,256 | 6,105,952 | 20 | 800 | 20 | 20 |

The limits' defaults hold two fewer, the samples they state; the hosts of a 4,096-byte message as
many as their arena admits, which leaves a default channel's arena nothing else while it is full: a
program that owns payloads beside a full default channel there states the channel's capacity.
`placed_channel.rs` `each_named_profile_has_its_default_capacity` holds the three rows.

## 4. Every wz body the replacement deletes

No old path stays beside the new one: at PA-5 none of these exists.

| body | where | step |
|---|---|---|
| the three payload pools: `PAYLOAD_CLASSES`, `PAYLOAD_BLOCKS`, `payload_pool`, `PAYLOADS_END`'s three rows, `Plan::with_payloads`, `Counts.payload_blocks`, the three `HELD_ROWS` rows | process_pool.rs:130, 151-155, 331-353, 609, 803-821, 250-299 | PA-2 |
| `Pools::take_payload`, the payload half of `Pools::give_back`, `lies_in_payloads` | 1075-1105, 1166-1190, 1154-1160, 2218-2224 | PA-2 |
| `LARGEST_ROOM`, `MOST_PIECES`, the cut's clamp and its last-piece branch | bytes.rs:1204, 656, 1262-1273 | PA-3 |
| `ChainWriter::write_all`'s refusal past `LARGEST_ROOM` x `MOST_PIECES`, `open`'s turn to `make_room` | 1288-1290, 1323-1325 | PA-3 |
| `ChainWriter::make_room`, `ChainWriter::gather`, `ByteBuf::advance` (used by `gather` alone) | 1416-1436, 1442-1484, 1182-1190 | PA-3 |
| `append`'s piece limit, `own_table`'s `.min(MOST_PIECES)` | 1516, 1139 | PA-3 |
| the limit `PAYLOAD_CHAIN_PIECES` and its use in `crates/wz-session-core/src/byte_run.rs:28, 538` | `deploy/Kconfig.limits`, `deploy/wz-config.toml`, the generated `caps_generated.rs`, `caps_binding_generated.rs`, `limits_generated.rs`, `items_generated.rs` | PA-3 |
| every block the session's thread takes for no entity (the inventory's findings) | found at PA-4 | PA-4 |
| the limits `PAYLOAD_SMALL_BLOCK_BYTES`, `PAYLOAD_MEDIUM_BLOCK_BYTES`, `HELD_SMALL_PAYLOAD_BLOCKS`, `HELD_MEDIUM_PAYLOAD_BLOCKS`, `HELD_LARGE_PAYLOAD_BLOCKS`, for one, `HELD_PAYLOAD_BYTES` | the same files, `crates/wz-session-core/src/caps.rs:360-389`, the profiles under `configs/profiles/`, the Zephyr fragments, `deploy/zephyr-mcu-speed/src/main.c`'s three `BUILD_ASSERT`s | PA-5 |
| the object-pool kinds `ZEXT_OBJECT_POOL_KIND_*_PAYLOAD_BLOCK` (24, 25, 26), read from then on as one kind in bytes | `crates/wz-capi-core/include/zext/memory.h:54-66, 521-523`, `crates/wz-capi-pico/src/object_pool.rs`, `config_limits.rs` | PA-5 |

`LARGEST_MESSAGE` and `LARGEST_BLOCK` stay: they are E, the element a reservation holds (3.10).
The tests that name these are rewritten in the step that deletes them: `process_pool.rs`'s
pool-layout tests (2675-2683, 3568, 3650, 3693, 4724), `bytes.rs`'s writer tests past
`MOST_PIECES` (3573-4073), `pubsub.rs` 7850, 8313, 8380, `query.rs` 3223, `placed_channel.rs`
2162, `object_pool.rs` 958, and the integration tests `object_pool_doors.rs`,
`object_pool_unread_limits.rs`, `config_plan_door.rs`, `tests/it/programs.rs`.

## 5. The steps, in landing order

Each lands alone, with its tests green, as soon as it is ready; each is measured by
`bash scripts/size-verdict.sh nostd pdef api ship` against the merge base the command gives, its
deltas and the symbols that moved written in its register row, RAM read the same way. The
replacement is judged at PA-5 (5.6).

### 5.1 PA-1: the allocator, and the measurement that shapes it

`wz_heap::tlsf::Tlsf<SLI, SHIFT>` (`crates/wz-heap/src/tlsf.rs`): TLSF over a span it is handed,
the block of 3.2, the control of 3.3 carved from the span, take / give / free bytes / largest
free block, the walk of its own class's list before a refusal (3.5). Nothing calls it yet, so no
image links it: 0 in every image. Tests (`tlsf/tests.rs`): a take and its give leave one free
block; a give joins the free block after, before and both; the least block is 32 and a take of 0
is refused; a request the constant-time search skips is taken from its own list, and one no free
block holds is refused with the free bytes unchanged; a give of no block's start or of a free
block changes nothing; the holder's bits are not read as size; the control's bytes of 3.3; a
model check of 3,000 random takes and gives in each of six shapes, after each the free bytes
equal the model's, the blocks tile the area, no two free blocks touch and every refusal is exact.

The measurement (`tlsf/replay.rs`) replays, the same on every machine, the allocation patterns
of zenoh-pico's own test programs, read at the pin, through six shapes of TLSF (SLI 2 and 3, the
first level's floor at three values) and a binary buddy over the same span:

| pattern | what it replays |
|---|---|
| client | `vendor/zenoh-pico/tests/z_client_test.c` @ `#define MSG_LEN 1024`: 1,000 payloads of 1,024 bytes and 100 of 100,000 (`#define FRAGMENT_MSG_LEN 100000`), each copied, put and let go, and the queries' reply texts |
| multi | `vendor/zenoh-pico/tests/z_multi_pubsub_test.c` @ `test_multi_pub_multi_sub(10, 10);`: 80 puts, each kept by ten channels (key and payload in one block) until all are put, then drained, each read as a string |
| sweep | `vendor/zenoh-pico/tests/z_perf_tx.c` @ `unsigned long len_array[] = {1048576, 524288, 262144, 131072, 65536, 32768, 16384, 8192, 4096,`: each size copied twenty times, two in flight |
| ring | synthetic: a ring of 16 samples of log-uniform sizes from 8 to 8,191 bytes, the depth of `vendor/zenoh-pico/tests/z_api_advanced_pubsub_test.c` @ `ASSERT_OK(z_fifo_channel_sample_new(&closure, &handler, 10));` rounded up |
| adversary | synthetic: small and medium blocks alternated, the medium let go, twice a medium asked (Robson's shape) |

For each pattern and allocator it prints the control bytes, the peak of live bytes, the least
span that runs the pattern with no refusal (bisected to a granule) and its ratio to the peak, the
refusals in the default 137,024 bytes and how many came with the bytes free, the worst external
fragmentation there (1 - largest free / free, per mille), the rounding at the peak, and the worst
take and give in list and bitmap steps and in nanoseconds. Its assertions hold the replay (every
block given back, a TLSF refusal exact, a run the same twice); the figures are read, not judged.
The run that decides the shape is the release one:

    bx -- cargo test -p wz-heap --release tlsf::replay -- --nocapture --test-threads=1

The release run (`target/bx-logs/20261219T004622Z-cargo-test--p-wz-heap---release-tlsf--re.log`
of the lane, on the build machine), the span needed over the peak of live bytes for each pattern:

| allocator | control B | client | multi | sweep | ring | adversary | refused with the bytes free (sweep / adversary) | worst take / give steps | decision |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| SLI 2, floor 64 B | 272 | 1.002 | 1.049 | 1.000 | 1.502 | 1.956 | 0 / 48 | 4 / 3 |  |
| SLI 2, floor 128 B | 240 | 1.002 | 1.049 | 1.000 | 1.478 | 1.956 | 0 / 48 | 4 / 3 | **chosen** |
| SLI 2, floor 256 B | 224 | 1.002 | 1.117 | 1.000 | 1.500 | 1.955 | 0 / 48 | 4 / 3 |  |
| SLI 3, floor 128 B | 432 | 1.003 | 1.053 | 1.000 | 1.500 | 1.957 | 0 / 48 | 4 / 3 |  |
| SLI 3, floor 256 B | 400 | 1.003 | 1.052 | 1.000 | 1.413 | 1.957 | 0 / 48 | 4 / 3 |  |
| SLI 3, floor 512 B | 368 | 1.003 | 1.120 | 1.000 | 1.443 | 1.957 | 0 / 48 | 4 / 3 |  |
| buddy | 192 | 1.312 | 1.396 | 2.000 | 1.681 | 1.976 | 20 / 42 | 13 / 26 | baseline only |

Decision (coordinator, 2026-12-19): **TLSF, SLI 2, floor 128 B** (`Tlsf<2, 1>`). Its control is
240 bytes of a default arena where SLI 3's is 368 to 432, and an MCU's RAM comes first; on client,
multi, sweep and the adversary it needs the same span as SLI 3 or less, and on the ring 1.478
against SLI 3's best 1.413; the worst steps are the same (3 to 4). The times (one run each, tens of
nanoseconds, the outliers of 2 microseconds a shared machine's preemption) decide nothing. The
buddy needs 1.31 to 2.00 times the peak and refuses 20 requests of the sweep with the bytes free.
PA-2 fixes the shape.

### 5.2 PA-2: the three pools become the arena

The region lays one arena of the three pools' bytes (from the same five limits, so nothing a build
or a program states changes yet), `take_block` takes from it, `give_back_block` passes the
size it already has, `Block::room` and `with_room` keep the arena's bits. From this step a
contiguous value is refused only when no free block holds it: `z_string_copy_from_str` of 65,536
bytes is `Z_OK` on the default limits. The writer's clamp and piece limit are untouched (PA-3);
the session's blocks still come from the free arena (PA-4). A trace of the arena's takes and gives
is recorded from a real image in this step, in the replay's format, and replayed by PA-1's test.
Tests: the doors at 4,352, 4,353, 65,536 and 136,768 bytes (slice, string, payload copy) Z_OK, and
one past refused with -78 and the gravestone; an arena filled by small payloads refuses a large
string, and the same string is taken once one of them is dropped; a block given back is taken
again; a receive cell's head is still read as a block's (the layout assertion). Estimate +700 to
+1,300 in each image (the allocator linked, the pool walk deleted); RAM 0. A take is a bitmap
search and a split where it was a list's pop: the put's instruction count is read on the
performance matrix as a cost, not a verdict.

As built: the three kinds of payload blocks (numbers 24 to 26) stay as classes of no slot, their
sizes kept, and each reports the arena's blocks whose bytes its size is the smallest to hold (the
largest's past them all), so the kinds, the door's numbers and the reports are unchanged until
PA-5. A block's room word (`BlockHead::room`) is the arena's size word: the arena writes it when
it hands the block out and marks the free block before it in its low four bits while the block is
held, so the word is atomic, `with_room` writes only the holders' word, the holder's flags are
written with the room when the arena hands the block out (`Tlsf::take_holding`) and `room` reads
the word past those four bits (a receive cell's, which no arena
marks, whole). With `commit-rows` the arena lies in the span the region commits whole. The trace
from a real image is not recorded here: recording it runs an image, which is the measurement
lane's; PA-3 carries it.

Measured (tip `7acf63aadc`, base its merge-base with main; ship not measured, the build machine
failed to start its container): nostd +2,192 (text +2,144, rodata +48), pdef +2,176, api +2,176;
RAM 0 in all three. By symbol:

| part | symbols | nostd | pdef, api |
|---|---|---:|---:|
| TLSF take (search, list walk, split, the rest laid free) and the count by its home pool, inlined into the one body every door takes through | `Block::with_room` | +709 | +703 |
| TLSF give (both joins, the block laid free) and the count, inlined | `process_pool::give_back` | +650 | +655 |
| the arena laid with the region (control written, the area laid free) and the stated counts kept | `Reserved::region` | +326 | +326 |
| a list's removal, out of line | `Tlsf::remove` | +203 | +203 |
| the holder's flags set by an atomic read-modify-write | `ByteBuf::aliased`, `ByteBuf::own_table` | +60 | +72 |
| the room read past the arena's bits, with the receive cell's branch, at each reader | 13 readers, +3 to +19 each | +125 | +112 |
| the payload pools' take, left to the kinds' pools | `chunks::take` | -12 | -12 |
| symbols together (the rest of text is alignment) | | +2,061 | +2,059 |

Why it is past the estimate of 3.9 (+700 to +1,300): the deletion it counted (-200 to -300) was
not there to take, as the payload pools' walk was the chunk table's take, which the kinds' pools
keep (-12); the allocator came to about 1,890 bytes, not 1,000 to 1,500, because the free block's
laying (its head and tag, the next block's mark, the list and the bitmaps) was inlined at each of
its three places; and the holder's side, the atomic flags and the masked room at every reader
(about 185 to 200), was not in the estimate. The commit after this paragraph lays the free block
in one body (`Tlsf::lay_free`, est. -250 to -350) and writes the holder's flags with the room
when the arena hands the block out (`Tlsf::take_holding`), so the holder no longer writes the
word (est. 0 to -60); the receive cell's branch in `room` (about 110 to 125) is the one left,
as a receive cell's room is its cell's size, which no granule bounds. Measured at `b13d328043`
(the two together, est. -250 to -410): nostd +2,048, pdef +2,048, api +2,016, the commit -144,
-128 and -160; RAM 0; ship not measured, for the same machine's failure.

Where this leaves the replacement: the target at PA-5 is the net of 3.9, -300 to +1,450 in each
image; from +2,048 at the end of this step, PA-3 (-700 to -1,200), PA-4 (+300 to +700) and PA-5
(-100 to +150) put the finish at about +1,050 to +2,200, within the target only where PA-3 takes
out at least 1,000, so PA-3 is also held to taking the receive branch of `room` or an equal cost
out.

### 5.3 PA-3: chains bounded by the memory alone

The writer's cut is pico's, unclamped, refused when no free block holds it; a table grows by
doubling with no bound; the limit `PAYLOAD_CHAIN_PIECES` and every body of section 4 marked PA-3
go. Tests: a writer of 100,000 bytes in 1,000-byte writes on the default limits (where it was
refused past 69,632); a writer whose next cut no free block holds refused with -78 and left as it
was; an append of 40 payloads (past the old 16). Estimate -700 to -1,200 in each image; RAM 0.

As built: `ChainWriter::cut` is zenoh-pico's two cases alone (exactly the bytes left after a piece
that is not the writer's, else twice the last); `write_all` refuses no length before it writes
and cuts back what it wrote when a block is refused, where zenoh-pico keeps it; `open` only opens;
`own_table` doubles with no bound and tries no smaller table after a refused one, as
`_z_svec_expand` does; `append` takes any number of pieces. `make_room`, `gather`,
`ByteBuf::advance`, `MOST_PIECES` and `LARGEST_ROOM` are gone, and with them the test-only
blocks of the heap the two tests of the largest writer took. `PAYLOAD_CHAIN_PIECES` left
`deploy/wz-config.toml` and every file generated from it; a put's run holds its rest word in every
build (`byte_run::PUT_REST`), as it did in every build before, no build having set the limit to 1.
A receive buffer's claim writes its cell's room, a whole number of heads
(`byte_cells::CountedByteCells::claim`), so `Block::room` reads every head by one mask: the branch
5.2 left goes in this step. The change of meaning is the ABI record
`docs/abi/pending/pico-payload-pieces-bounded-by-memory.toml` (the owner, 2026-12-19). Tests: a
writer of 100,000 bytes in 1,000-byte writes on the build's own arena of the default limits is
seven pieces of zenoh-pico's cuts, and a byte past its full last piece, whose cut of 128,000 no
free block holds while a smaller one is free, is refused with -78, the writer as it was; forty
appends are forty shared pieces in at most seven tables, a write after them opens piece 41 and
copies none, and an append whose table no block holds is refused as it was; forty appends keep
every piece in order; a claim of a 33-byte receive buffer writes a room of 48.

Measured at `eeefb13e18` (base `ec69ab87aa`): nostd -1,152, pdef -1,088, api -1,088, ship -1,124,
RAM 0 in all four, against -810 to -1,325 estimated (-700 to -1,200 and the receive branch of
`room`, -110 to -125): `gather` -646, `write_all` -360 to -368, `own_table` -71 to -116. PA-1 to
PA-3 now stand at about +896 in nostd; with PA-4 (+300 to +700) and PA-5 (-100 to +150) the finish
is about +1,100 to +1,750, within the target (-300 to +1,450) only if PA-4 holds to its lower half.

### 5.4 PA-4: the reservations

The inventory: every block the session's own thread takes (every caller of `Block::with_room` and
`Block::laid` not on a program's call), each assigned to the entity that keeps it, one taken for
no entity a defect this step closes. Then `element_bytes` in `zext_channel_options_t` and in the
advanced entities' zext options (the ABI register moved with the header), each zext entity's
reservation taken at its constructor, declaration or open, its kept elements laid in its slots,
released at its drop; a zenoh-pico channel's element taken from the free arena when it arrives,
dropped and counted when refused. Tests: a zext channel of depth d and element bytes e takes
d x round16(16 + e) at its constructor and gives it back at its drop; one the free arena cannot hold
is refused with -78 at its constructor and takes nothing; e left 0 reserves the default; an element
past e is refused and counted; a full channel drops or refuses by its options with the free arena
untouched; an element the program holds keeps its slot; the advanced cache and recovery the same at
their declarations; a zenoh-pico channel's element the arena refuses is dropped and counted, the
constructor `Z_OK` as zenoh-pico's. Estimate -300 to -700 in each image (growth); RAM 0.

As built: PA-4 lands in four parts, each a row of the register, so each is measured and judged as
it lands: PA-4, the reservation and the zext channels; PA-4b, the advanced cache and recovery;
PA-4c, the admin space's texts at open; PA-4d, the zenoh-pico channels' drop and count and the
inventory of the session thread's blocks. PA-4 adds `element_bytes` after `max_bytes` (an
addition of the ABI) and the channels' slots taken at `new_in` (a meaning, the owner's rule of
3.10). A put that finds no free slot is handled as a full channel's: the refusing channel refuses
the newest, the ring drops its oldest until a slot is free, and a ring whose slots the program
holds alone refuses it. The tests are the reservation's own (`bytes::reservation`), a kept
reply laid in a claimed slot and refused past it with -78 (`get`), and the reply channel's
(`placed_channel`): the slots taken at `new_in` and given back at the drop, of e and of the
default; -78 at `new_in` with nothing taken; a reply past e refused and counted; a full channel
refusing or dropping by its options with the arena untouched, a received reply keeping its slot;
the span given back when the last reply the program held after the channel's drop is dropped.

Measured at b831720a8c (base 1d93e91be7): nostd 0, pdef 0, api 0, ship +1,620 (text +1,536,
rodata +84); RAM 0 in all four. At edd7457066 pdef was +16 and api +64: they leave
`placed-channels` off, so those bytes were the claim's argument and its branch, kept by every
copy where no claim is ever made (`keep_sample` +11, `keep_reply_into` +6, `take_into_block`
+2; in api also `write_kept` +8, `keep_query` +6, `lend_runs` +3). Where a kept copy lays its
bytes is now `bytes::LayIn`, of no size where `placed-channels` is off, so those copies pass and
test nothing for it. Read at edd7457066 (ship +1,604), the anonymous constants of the rodata
are the same sizes under the crate's new hash (+25,012 and -25,012, paired one for one),
so none of the growth is data: it is `placed_channel` (+843 net: `put`, `new_in`, `release`
and `evict_oldest` over the old `handle_drop` and `callback_dropped`), the slot's give-back in
`Block`'s drop (+224), the slot in `Block::laid` (+199), the claim's drop (+93), the copies'
claim (+130, the `z_*_clone` and `take_from_loaned` doors and the copies above), and 24 of unwind
tables.

#### PA-4e: a session's own pieces lent unflattened (owner, 2026-12-19)

Replaces the PA-4c design (a region of scratch blocks per entity, rejected on its flash). A sample
the session holds in pieces of its own store, an advanced subscriber's held or recovered sample and
a reply its own cache answers out of its chunks, is lent to the callback as those pieces: its
payload, attachment and schema each a payload of the chain of pieces it lies in
(`ByteBuf::lent_run`), nothing laid whole for the call. The marshal binds the attachment's and
the encoding's views over them before the call (`SampleMarshal::bind_lent`); the encoding's state
keeps its schema as a lent payload's words (`EncodingState::schema`). A contiguous copy is made
only in the program's own call, and its failure is that call's return: `z_bytes_to_slice`, a
clone or keep (`SampleParts::write_kept` lays each part whole), `z_encoding_to_string`,
`z_encoding_clone` and `zext_publisher_set_metadata` (the schema copied into the call's frame,
which holds the longest schema a message carries, so it is refused nothing), and
`z_encoding_equals` the same, each side into a room of its own; `z_bytes_get_contiguous_view` and
`zext_encoding_get_parts` refuse a part in pieces with `Z_EINVAL`, as they name one place. The
key, which `z_loaned_keyexpr_t` reads in one slice, is copied out of its pieces into a frame
buffer of `MAX_KEYEXPR_BYTES` where it lies across chunks (`advanced::key_in`, the only copy, out
of line); the hold-back keeps no key past that limit (`Held::place`), as it keeps no sample past
its chunks. zenoh-pico holds none of these in pieces, so its readers have no body for them.

Deleted: `bytes::lend_runs` and `read_part` (the one flattening body, a block of the arena taken
on the session's thread for every held sample and cached reply), `get::lend_parts` and
`hand_whole`, the advanced subscriber's closure over `lend_runs`; and, in its own last commit, the
policy `held-payload-pieces`, which has no meaning left. Tests: a reply lent walked lends each part
in its pieces, copied, compared, cloned, rendered and kept whole (`get`); a held sample handed
over chains the same (`pubsub`); a key past the session's limit is not held (`held`).

### 5.5 PA-5: one limit

`HELD_PAYLOAD_BYTES` (default 137,024) replaces the five limits of section 4 in Kconfig,
`deploy/wz-config.toml`, the profiles, the Zephyr fragments and `main.c`'s assertion. The block
counts are not read as bytes (coordinator, 2026-12-19: a finished replacement leaves no old path
beside the new): a build that states one of the five is refused by name, naming
`HELD_PAYLOAD_BYTES` (`[[retired_limit]]` in `deploy/wz-config.toml`), a config's limits key
refuses the three held counts as names no limit has, and the counts struct loses its three members
(`docs/abi/pending/payload-arena-bytes.toml`, a break); `payload_bytes` is read as the arena's
bytes; the object-pool report gives one kind in bytes, `ZEXT_OBJECT_POOL_KIND_PAYLOAD` 24 (in use,
reserved, high water, refused, and `largest_free_bytes` appended to the kind's report), in place of
the three, and no size class reports the arena; the
generator's output committed (`python3 scripts/lib/wz_config.py --write`); the ABI register moved
with the header. Tests: a build of `HELD_PAYLOAD_BYTES` 0 refuses every copy with -78; a
statement in a retired block count is refused; a statement of more bytes than the build's is
refused as a count past it is today; the report's in use, reserved and high water
follow a take, a reservation and their release. Estimate -100 to +150 in each image; RAM 0.

### 5.6 Completion, judged at PA-5

- no value a program makes is refused while a free block holds it: the tests of 5.2 and 5.3;
- the data path takes no block of the free arena and fails for no want of memory: the tests of 5.4;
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

| cell | zenoh-pico | wz today | wz at PA-2 | wz at PA-3 to PA-5 |
|---|---|---|---|---|
| `z_string_copy_from_str`, `z_slice_copy_from_buf`, `z_bytes_copy_from_buf` below and at `FRAG_MAX_SIZE` | Z_OK | Z_OK | equal | equal |
| the same, from 4,353 bytes to the arena's largest free block (default 136,768) | Z_OK | -78: **differs** | equal | equal |
| a writer, `z_bytes_writer_write_all` past 69,632 bytes in total, an append past 16 payloads | Z_OK | -78: **differs** | -78: differs | equal |
| any of them past the arena's bytes | Z_OK on a host heap | -78 | -78 | -78: a property cell (clean -78, gravestone, no leak), the arena's bytes read from the arm's `config.h` as `HELD_PAYLOAD_BYTES`, a role limit like `FRAG_MAX_SIZE` |
| a zenoh-pico channel whose elements the arena cannot hold | Z_OK, elements dropped | Z_OK | Z_OK | Z_OK, elements dropped and counted: equal |
| a zext channel whose reservation the arena cannot hold | - | - | - | -78 at the constructor: a wz property cell |

The class "longer than the arm's limit" then names a limit both libraries have in kind: the heap's
size for zenoh-pico, the arena's for wz; past it neither is equal by value, both are held to the
property. The ship arm states `FRAG_MAX_SIZE` 300,000: its cells up to its arena (6,106,304 less
its control) are equal.

## 7. Questions

Decided by the owner (2026-12-19): one arena; TLSF, its shape from PA-1's replay, the buddy a
baseline only; `PAYLOAD_CHAIN_PIECES` retired; one limit `HELD_PAYLOAD_BYTES`, block counts
accepted as bytes and the report given a kind in bytes; the control carved from the arena; a kept
sample a chain where its payload is a share of received memory; no fallback to the largest free
block, reservations at declaration instead (3.10); a default build's RAM unchanged. Decided by the
coordinator (2026-12-19): the shape SLI 2, floor 128 B (5.1); each entity declares its depth and
element bytes, the default today's largest element, the arena not grown to a host's scale; the
differences from zenoh-pico spelt with zext names, the zenoh-pico names keeping zenoh-pico's
behaviour (3.10). No question is open.
