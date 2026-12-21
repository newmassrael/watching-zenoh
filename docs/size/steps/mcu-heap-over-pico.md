# MCU heap over zenoh-pico: what each arm holds, and the structure for each term

Status: design, 2026-12-10, on `origin/main` `b48f09e6a8`. It answers the 22 `heap_peak_bytes`
rows of `deploy/pico_perf_ceiling_mcu.json` that run `20261209T220839` (tree `0417e0183e`, three
repetitions, QEMU `mps2-an385`) read at 5.2 to 7.8 times zenoh-pico's: 18 over their held ratio,
and the four fragmenting rows, null on main, filled from that run on branch `mcuharness-1209`.
Nothing here was built or booted by this
lane. Section 1's peaks are that run's; the attribution of section 2 is the allocation trace of run
`20261209T144247` (`scripts/host-bench/mcu_profile.py allocs`, branch `mcumem-s2-1209`, whose
`docs/design/mcu-arm-w-memory-and-instructions.md` section 2 reads it), on a tree whose arm W peaked at the same bytes;
the static RAM of section 1.2 was read from the four images of run `20261209T220839` with
`arm-none-eabi-size -A` and `arm-none-eabi-nm -S --size-sort`. Every other figure is an estimate
and says so.

It reads beside `docs/c-abi-no-heap-pools.md` section 9, `docs/design/mcu-arm-w-memory-and-instructions.md` (branch
`mcumem-s2-1209`: the heap's terms, the coordinator's settlement of 2026-12-09, steps H4 and H5),
`docs/size/steps/heap-native.md` sections 6 and 9 (the moment a preset takes its memory) and
`docs/design/session-laid-out-by-build.md` (the session laid out by the build).

## 1. The rows

### 1.1 Peak heap per cell

Medians of three repetitions (every repetition read the same bytes). `ram` is section 1.2's
figure: the image's static RAM outside `noinit` plus the cell's heap peak.

| threads | workload | size | P heap | W heap | W/P heap | P ram | W ram | W/P ram |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| st | put | 8 | 8360 | 64192 | 7.678 | 28224 | 87424 | 3.098 |
| st | put | 64 | 8416 | 64192 | 7.627 | 28280 | 87424 | 3.091 |
| st | put | 1024 | 9376 | 64192 | 6.846 | 29240 | 87424 | 2.990 |
| st | sub | 8 | 8216 | 64176 | 7.811 | 28080 | 87408 | 3.113 |
| st | sub | 64 | 8216 | 64176 | 7.811 | 28080 | 87408 | 3.113 |
| st | sub | 1024 | 8216 | 64176 | 7.811 | 28080 | 87408 | 3.113 |
| st | rtt | 8 | 9960 | 64192 | 6.445 | 29824 | 87424 | 2.931 |
| st | rtt | 64 | 9976 | 64192 | 6.435 | 29840 | 87424 | 2.930 |
| st | rtt | 1024 | 10936 | 64192 | 5.870 | 30800 | 87424 | 2.838 |
| st | frag-rel | 3072 | 12344 | 64176 | 5.199 | 32208 | 87408 | 2.714 |
| st | frag-be | 3072 | 12344 | 64176 | 5.199 | 32208 | 87408 | 2.714 |
| mt | put | 8 | 8464 | 64736 | 7.648 | 28568 | 88192 | 3.087 |
| mt | put | 64 | 8520 | 64736 | 7.598 | 28624 | 88192 | 3.081 |
| mt | put | 1024 | 9480 | 64736 | 6.829 | 29584 | 88192 | 2.981 |
| mt | sub | 8 | 8312 | 64720 | 7.786 | 28416 | 88176 | 3.103 |
| mt | sub | 64 | 8312 | 64720 | 7.786 | 28416 | 88176 | 3.103 |
| mt | sub | 1024 | 8312 | 64720 | 7.786 | 28416 | 88176 | 3.103 |
| mt | rtt | 8 | 10072 | 64736 | 6.427 | 30176 | 88192 | 2.923 |
| mt | rtt | 64 | 10088 | 64736 | 6.417 | 30192 | 88192 | 2.921 |
| mt | rtt | 1024 | 11048 | 64736 | 5.860 | 31152 | 88192 | 2.831 |
| mt | frag-rel | 3072 | 12440 | 64720 | 5.203 | 32544 | 88176 | 2.709 |
| mt | frag-be | 3072 | 12440 | 64720 | 5.203 | 32544 | 88176 | 2.709 |

Arm W's peak is the same in every cell of a threading arm (64,176 to 64,192 single-threaded, 64,720
to 64,736 multi-threaded): nothing in a workload moves it. Arm P's follows the workload: 8,216 to
8,520 for put and sub, plus about 1,600 for the rtt cells' second publisher, subscriber and the copied
payload, plus about 1,000 for a 1,024-byte payload, plus 4,128 for the fragmenting cells' one
reassembly buffer.

### 1.2 Static RAM of the four images

Every RAM section but `noinit` (`datas`, `bss` and the kernel's object areas). `noinit` holds the
kernel heap pool (262,252 B, the same in all four) and the threads' stacks, which the image
configures and `stack_bytes` judges.

| image | static RAM | of it `bss` | `noinit` |
|---|---:|---:|---:|
| P st | 19,864 | 18,084 | 330,944 |
| W st | 23,232 | 21,216 | 330,944 |
| P mt | 20,104 | 18,168 | 396,480 (zenoh-pico's `thread_stack_area`, 4 x 16,384) |
| W mt | 23,456 | 21,440 | 347,328 (the read task's stack, 16,384) |

Arm W's 3,368 bytes more (st) are, by symbol: `portable_atomic::imp::fallback::lock::LOCKS` 2,144
(the lock table of the 64-bit atomics a Cortex-M3 lacks), `wz_capi_pico::process_pool::RESERVED` 680,
`k_sem_area` 96 more and `k_mutex_area` 20 more, the rest small statics of the staticlib.

### 1.3 After H4, H5, T1, T2, T5a and P1: run `20261211T103038`

Run `20261211T103038` on `84881c8b6b` (H4, H5, T1, T2a, T2b, T5a and P1 landed, the 64-bit
atomics' lock table gone, and `deploy/zephyr-mcu-speed/arm_w.conf` holding the program's own values),
three repetitions, QEMU `mps2-an385`, on the Zephyr pin without the patch queue: every put, sub and
rtt cell was measured three times in both arms, and every fragmenting and hold cell was lost in both,
the guest's driver dropping the first IPv4 fragment of every datagram past the MTU
(`docs/mcu-speed-matrix.md` section 8). Run `20261211T110507`, the same commit on the pin with the
queue, measured all 144 cells; its put, sub and rtt rows are the first run's to the byte, and the
fragmenting and hold rows below are its.

| threads | workload | size | P heap | W heap | P ram | W ram | W/P ram |
|---|---|---:|---:|---:|---:|---:|---:|
| st | put | 8 | 8360 | 112 | 28212 | 37348 | 1.324 |
| st | put | 64 | 8416 | 112 | 28268 | 37348 | 1.321 |
| st | put | 1024 | 9376 | 112 | 29228 | 37348 | 1.278 |
| st | sub | 8 | 8216 | 112 | 28068 | 37348 | 1.331 |
| st | sub | 64 | 8216 | 112 | 28068 | 37348 | 1.331 |
| st | sub | 1024 | 8216 | 112 | 28068 | 37348 | 1.331 |
| st | rtt | 8 | 9960 | 112 | 29812 | 37348 | 1.253 |
| st | rtt | 64 | 9976 | 112 | 29828 | 37348 | 1.252 |
| st | rtt | 1024 | 10936 | 112 | 30788 | 37348 | 1.213 |
| mt | put | 8 | 8464 | 144 | 28556 | 38388 | 1.344 |
| mt | put | 64 | 8520 | 144 | 28612 | 38388 | 1.342 |
| mt | put | 1024 | 9480 | 144 | 29572 | 38388 | 1.298 |
| mt | sub | 8 | 8312 | 144 | 28404 | 38388 | 1.351 |
| mt | sub | 64 | 8312 | 144 | 28404 | 38388 | 1.351 |
| mt | sub | 1024 | 8312 | 144 | 28404 | 38388 | 1.351 |
| mt | rtt | 8 | 10072 | 144 | 30164 | 38388 | 1.273 |
| mt | rtt | 64 | 10088 | 144 | 30180 | 38388 | 1.272 |
| mt | rtt | 1024 | 11048 | 144 | 31140 | 38388 | 1.233 |
| st | frag-rel, frag-be | 3072 | 12344 | 112 | 32196 | 37348 | 1.160 |
| mt | frag-rel, frag-be | 3072 | 12440 | 144 | 32532 | 38388 | 1.180 |
| st | hold | 3072 | 50096 | 112 | 69948 | 72692 | 1.039 |
| mt | hold | 3072 | 50192 | 144 | 70284 | 73732 | 1.049 |

The hold cells run arm W's image of the preset's held values; every other cell its image of the
program's. The image rows the gate holds (`<threads>/image/worst/ram_bytes`) are each threading arm's
worst cell but the hold, the fragmenting cell: st 37,348 against 32,196 (1.160), mt 38,388 against
32,532 (1.180).

Static RAM of the images, the same rule as section 1.2: P st 19,852, W st 37,236, P mt 20,092, W mt
38,244; arm W's images of the preset's held values (`arm_w_preset.conf`, which only the hold cells
run) st 72,580, mt 73,588. Arm W's session image and process pools are now static (P1), so its heap is
what the open still takes (112, mt 144) and its RAM is the same in every cell of a threading arm.

The places of st put 8 B, both arms. The static symbols are read with `arm-none-eabi-nm -S` from the
images the same commit builds on the pin with the queue, whose static RAM is 16 B above the run's in all
four images and whose library symbols are the same; arm P's parts are section 2.2's, the library
being the same; the rows of arm W's image block are the plan's arithmetic at `arm_w.conf`'s limits,
not read from the image, and its rest is the difference.

| place | P | W | W - P |
|---|---:|---:|---:|
| the kernel, the network stack, the program (static, both images) | 19,852 | 19,855 | +3 |
| receive buffer, the batch | 2,048 | 2,048 | 0 |
| transmit buffer, the UDP link's MTU | 1,450 | 1,450 | 0 |
| reassembly: P takes a reliability's buffer at its first fragment, W reserves one at its open | 0 | 4,096 | +4,096 |
| key arena (`KEY_ARENA_BYTES`); arm P keeps keys in its declarations' blocks | 0 | 592 | +592 |
| the session: P's session (3,056), transport (124), declarations and the rest (1,434); W's block's rest | 4,614 | 6,806 | +2,192 |
| config and held values: P's config on its heap; W's process pools (`REGION_BLOCK` 1,168, `RESERVED` 680) | 248 | 1,848 | +1,600 |
| arm W's other statics: `answering::HEADS` 100, `process_limits` 32, five words 17; the C library's and the POSIX layer's own (time zone, locks), 392 | 0 | 541 | +541 |
| arm W's heap after its open | 0 | 112 | +112 |
| **ram** | **28,212** | **37,348** | **+9,136** |

The image block (`SESSION_IMAGES`) is 14,992 B in st and 15,776 B in mt. Of the 9,136 bytes, 4,096 are
the reassembly buffer reserved at the open, the price of a contract section 3.1 names; 1,600 are the held
values the program states (one config and one payload of at most 1,024 bytes); the session and its key
arena are 2,784 more than zenoh-pico's session, transport and declarations. In the fragmenting cells
arm P takes its reassembly buffer too (4,128), and the gap is 5,152.

The places of the st hold cell, where both programs hold the preset's held values at once over a
frag-rel window. Arm P's heap is its frag-rel cell's (12,344) and what the values take of it (37,752,
the difference); arm W's static RAM is its preset image's, whose only symbol that differs from the
program's image is the pools' region (`REGION_BLOCK` 36,512 against 1,168).

| place | P | W | W - P |
|---|---:|---:|---:|
| the kernel, the network stack, the program (static, both images) | 19,852 | 19,855 | +3 |
| receive buffer, the batch | 2,048 | 2,048 | 0 |
| transmit buffer, the UDP link's MTU | 1,450 | 1,450 | 0 |
| reassembly: one reliability's buffer, P at its first fragment, W at its open | 4,128 | 4,096 | -32 |
| key arena | 0 | 592 | +592 |
| the session: P's session, transport, declarations and the rest; W's block's rest | 4,470 | 6,806 | +2,336 |
| config and held values: P on its heap (248 and 37,752); W's process pools (36,512 and 680) | 38,000 | 37,192 | -808 |
| arm W's other statics | 0 | 541 | +541 |
| arm W's heap after its open | 0 | 112 | +112 |
| **ram** | **69,948** | **72,692** | **+2,744** |

Under the same promise the held values and the reassembly buffer cost arm W 840 bytes less than arm P,
which takes a block's head with each value; what loses the hold cell is the session and its key arena
(2,928 more) and arm W's other statics and heap (653).

## 2. What holds each arm's heap

### 2.1 Arm W

The trace sees five allocations and no free (st sub, 64,152 bytes asked):

| step | bytes | site |
|---|---:|---|
| `z_config_default` | 36,516 | the process pools' region (`process_pool::Reserved::region`) |
| `z_open` | 27,540 (st), 28,052 (mt) | the session's image and its arena (`wz_capi_coop::image::take_block`) |
| `z_open` | 96 (st), 112 (mt) | a row claim (12), the link cells' head (24), a vector's growth (`finish_grow`, 60), in mt the reader's start (16) |

Both large blocks come from the kernel heap because an image's memory is the allocator's
(`crates/wz-capi-pico/src/session.rs` @ `&wz_capi_coop::arena::AllocatorMemory;`), the one place
both the arena and the region are reserved from.

The region, from the counts `deploy/zephyr-mcu-speed/arm_w.conf` states and the block rule of
`crates/wz-capi-pico/src/process_pool.rs` (`PAYLOAD_BLOCKS`, `LARGEST_BLOCK`):

| pool | count | bytes a block | bytes |
|---|---:|---:|---:|
| small payload blocks | 128 | 64 | 8,192 |
| middle payload blocks | 8 | 1,040 | 8,320 |
| largest payload blocks | 4 | 4,176 (4,096, a key of 64, a head of 16) | 16,704 |
| the kinds' slots (samples 5, queries 3, configs 2, encodings 2, writers 2, hellos 1) | | | about 3,300, by difference |

The program holds at most one payload block at a time (`z_bytes_clone` shares the block,
`crates/wz-capi-pico/src/bytes.rs` @ `pub(crate) fn try_clone(&self) -> Result<Self, NoRoom> {`, and
every received sample is lent, not kept) and one config: of the 36,516 bytes it uses at most 1,040
and one config slot. The counts are the pico preset's held values, what zenoh-pico's own examples
and API tests hold at once; the coordinator's settlement of 2026-12-09 keeps them as the preset's
contract (`mcu-arm-w-memory-and-instructions.md` section 7, item 1).

The image, from `mcu-arm-w-memory-and-instructions.md` section 2:

| part | bytes | bound |
|---|---:|---|
| receive buffer | 2,048 | the batch: a whole datagram, as zenoh-pico's read buffer |
| transmit slot | 2,048 | `LINK_TX_SLOTS` 1 x the larger of the batch and the handshake's room (`crates/wz-capi-coop/src/arena.rs` @ `const fn link_capacity(`) |
| reassembly buffers | 12,288 | `REASSEMBLY_CHAINS` 3 x `PICO_FRAG_MAX_BYTES`; 8,192 after H5 (in flight) |
| state, tables, key arena (1,024), engine | about 11,000 | by difference; H4 (in flight) takes 1,216 of it |

### 2.2 Arm P (zenoh-pico 1.10.2, the submodule's `6a881c21da`)

From the same trace, what stays after its open: the session (3,056 B,
`vendor/zenoh-pico/src/api/api.c` @ `_z_session_t *s = (_z_session_t *)z_malloc(sizeof(_z_session_t));`),
one read buffer of the batch (2,048) and one write buffer of the link's MTU (1,450), the write buffer
being the smaller of the two (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`uint16_t mtu = (zl->_mtu < param->_batch_size) ? zl->_mtu : param->_batch_size;`, the UDP link's
MTU `vendor/zenoh-pico/src/link/unicast/udp.c` @ `uint16_t _z_get_link_mtu_udp_unicast(void) {`,
1,450), the transport (124), the config's 248 bytes, and the declarations' blocks (1.0 to
1.6 KB). Two more read and write buffers the handshake used are let go before the workload. Then:

- each received sample takes and gives back four blocks (its payload slice, a count, the trigger's
  16 bytes and the 32-byte vector of the subscriptions to call,
  `vendor/zenoh-pico/src/session/subscription.c` @
  `*sub_infos = _z_subscription_rc_svec_make(_Z_SUBINFOS_VEC_SIZE);`);
- each put of a copied payload takes its bytes for the put's length
  (`vendor/zenoh-pico/src/api/api.c` @ `s._val = _z_slice_copy_from_buf(data, len);`): the 1,024-byte
  cells' extra thousand;
- the first fragment of a reliability takes that reliability's reassembly buffer
  (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`;
  one for each, `vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
  `_z_wbuf_t _dbuf_best_effort;`): the fragmenting cells' 4,128. A run that rejoined both
  reliabilities at once would take 8,192 + 16.

The multi-threaded arm's tasks' stacks are a static array, not heap
(`vendor/zenoh-pico/src/system/zephyr/system.c` @
`K_THREAD_STACK_ARRAY_DEFINE(thread_stack_area, Z_THREADS_NUM, Z_PTHREAD_STACK_SIZE_DEFAULT);`), as
arm W's read task's is (`deploy/zephyr-mcu-speed/arm_w_mt.conf`).

### 2.3 The allocation trace of put 8 B, both arms (step M0)

Run `20261209T235506`, over the `mcumem-s2-1209` lane (H4 and H5 in), single-threaded unless said:

| arm | step | allocations | bytes | site |
|---|---|---:|---:|---|
| W | `z_config_default` | 1 | 36,516 | the process pools' region (`process_pool::Reserved::region`) |
| W | `z_open` | 1 | 22,244 (mt 22,756) | the session's image and its arena (`wz_capi_coop::image::take_block`) |
| W | `z_open` | 1 | 12 | a row of the engines' table on the heap policy (`EngineRows<0, true>::claim`) |
| W | `z_open` | 1 | 24 | a link cell no table is lent for (`link_cells::heap_head`) |
| W | `z_open` | 1 | 60 | the room of a read's waits (`faces::WaitRoom::reserved`) |
| W | `z_open`, mt | 2 | 16 | the read task's start (`start_reader`, the kernel's own) |
| W | `z_declare` | 1 | 8 | the buffer a key is composed in, of the heap policy (`KeyexprBuf`) |
| W | the window | 0 | 0 | |
| P | `z_config_default` | 25 | 248 | the config's strings, lists and map |
| P | `z_open` | 31 | 14,232 | the session (3,056), the read and write buffers (6,144 and 4,350), the transport and the rest |
| P | `z_declare` | 24 | 808 | the declaration's lists, slices and filter |
| P | the window | 2,000 | 24,000 | `_z_svec_copy`, 12 bytes for each put, each freed again |

Arm W allocates nothing after its open; arm P frees 2,027 of its 2,080 blocks. The two vectors' growth
(`finish_grow`) is read off the image's code (`arm-none-eabi-objdump -d` of `W-st.elf`): it has two
callers, `grow_amortized`, called only from `wz_session_core::bounded::push_heap_bytes` (the heap
policy's text, here `KeyexprBuf`), and `try_reserve_exact`, called only from `WaitRoom::reserved`
(`crates/wz-runtime-coop/src/faces.rs` @ `waits_room.try_reserve_exact(waits).ok()?;`).

Static RAM outside `noinit`: W 23.2 KB (`bss` 21,220), P 19.9 KB (`bss` 18,088). The RAM of the
cell, static plus heap: W 82.7 KB, P 28.3 KB (2.9 times); of the 54.4 KB between them, the two blocks of
the first two rows are 58.8 KB, so the gap is the region and the image, and what P1 moves.

What P1 moves:

- the region: one block of static storage of the bytes of the build's plan, a constant of the build
  (`crates/wz-capi-pico/src/process_pool.rs` @ `const BUILT_REGION_BYTES: usize`);
- the image: `caps::HELD_SESSIONS` blocks, each the largest image an open by one of the build's
  regions takes, sized by the open's own layout (`Session::image_block_layout`,
  `crates/wz-capi-pico/src/session.rs` @ `const SESSION_IMAGE_BYTES: usize`);
- the key buffer: `KeyexprBuf` is the fixed `KeyexprRow` where the session's storage is fixed
  (`session-fixed-storage`, which the C library names), so a key past `MAX_KEYEXPR_BYTES`, which
  such a build's tables already refuse, is refused here too.

The image blocks are `HELD_SESSIONS`, a count the build states: the measured image states the one
session its program opens (`deploy/zephyr-mcu-speed/arm_w.conf`), so its static RAM holds one image,
as the heap held one, and both arms are read under the same promise. Left on the heap after P1: the row claim (12), the link cell (24), the waits'
room (60) and, mt, the read task's start (16): T4.

## 3. The three kinds of term

### 3.1 The price of a contract arm W keeps and arm P does not

- **The held values, 36,516 B.** A promise that a program may hold 128 short payloads, 8 of a
  kilobyte, 4 of the largest message and the objects beside them, reserved at its first object so
  that no take after it fails for want of memory. zenoh-pico makes no such promise: it allocates each
  payload when it is made and returns `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when its heap has none. No store
  of the same promise is smaller (`mcu-arm-w-memory-and-instructions.md` section 5.2: every holder at its bound at once
  is exactly the region's 33,216 payload bytes).
- **The reassembly buffers reserved at the open, 8,192 B.** zenoh-pico takes one on a first
  fragment of each reliability. Arm W's two are zenoh-pico's worst case, which the measured cells
  never reach: in a cell both are the contract's price, and in an image whose worst cell rejoins
  (section 3.3, 1) the second alone is.

These terms cannot fall below zenoh-pico's peak by any structure while the contract stands: the
region alone is 2.9 times the largest P peak of the matrix (12,440). Whether the pico preset keeps the
contract is the owner's (section 5).

### 3.2 Allocations the target structure moves or derives

The target: every byte arm W holds is in static storage the build lays out, its size a constant of
the image's limits, and each size the bound of what can be held there at once, derived from the
value that states it (`mcu-arm-w-memory-and-instructions.md` section 5.1). Arm W already reserves only bounded blocks;
what is left is where they lie and which bounds are not yet derived.

| term | today | target | expected |
|---|---:|---|---:|
| the region and the image on the kernel heap | 64,056 | a static region the build lays out (D5's session image, and the region's plan is already a `const` of the build's counts) | heap -64,056, static +64,056: no RAM, no allocator left in the image |
| the four small blocks of the open | 96 to 112 | each in the image (a vector's growth is the one growable allocation left in the open) | heap -96 to -112 |
| the transmit slot | 2,048 | the link's MTU on a datagram link (`crates/wz-session-core/src/link.rs` @ `pub const UDP_LINK_MTU: usize = 1450;`), as zenoh-pico's write buffer is, and no less than the handshake's room | -598 (est.) |
| the third reassembly buffer | 4,096 | H5: the pool sized by what its claimants hold at once | -4,096 (by its arithmetic; not yet read) |
| the lookup's place | 1,216 | H4: laid only for a shape that looks up | -1,216 (H4's reading) |
| the image's rest | about 9,800 after H4 | read row by row (`mcu-arm-w-memory-and-instructions.md` step M1), each row derived; a local declaration's key held once | -1,500 to -3,000 (est.) |
| the 64-bit atomics' lock table | 2,144 static | no 64-bit atomic on an image's path (the one lock of `docs/design/one-lock.md`, `docs/design/mcu-rx-parity.md` R7) | static -2,144 |

### 3.3 What the figure measures

**The heap alone is not a fair figure, and the target structure would game it.** Arm W's heap is
where its reservations lie, not what it uses: moving the region and the image into static storage
(3.2, first row) drops `heap_peak_bytes` to under 200 bytes and the W/P heap ratio under 0.03 with
not one byte of RAM saved. A held figure that the ultimate structure wins by relocation is the wrong
figure; it also misses the 3,368 bytes of static RAM arm W holds more (1.2), which no heap row sees.
The figure both arms are held to must not move when a reservation moves between the heap and the
image's statics.

**The RAM sum is that figure.** `ram_bytes` = the image's RAM sections outside `noinit` + the
cell's heap peak. For arm P its heap peak is RAM it needs (its pool must hold the peak); for arm W the
static region and the heap block are the same bytes either way. The kernel heap pool and the
threads' stacks stay out: they are the image's configuration, the same pool in both arms, and the
stacks' use is `stack_bytes`'s. This is what the kit matrix's `ram` reads, less the pool and the
stacks the speed images set alike. Today it reads 2.71 to 3.11 (1.1): arm W loses on it as clearly
as on the heap, so the change is a correction of the instrument, not a relief.

**The sum still compares a promise with a use.** Arm W's figure is its contract's worst case, arm
P's is what one cell used. Two readings put them on one footing:

1. **One image, its worst cell.** One image runs every cell, so the RAM it needs is its worst
   cell's: zenoh-pico's pool must hold the fragmenting cell's 12,344 whatever cell runs. A row per
   image (`<threads>/image/ram_bytes`, the largest heap of the image's cells) is that need; the
   per-cell rows stay, read and not held. Today 2.71 (st) and 2.71 (mt).
2. **The same promise.** A workload `hold` in which the program holds the preset's payload pools at
   their bounds at once (128 payloads of 48 bytes, 8 of 1,024, 4 of 4,096) and a config besides the
   open's while reliable fragmented messages are rejoined: each arm's RAM for the same contract. It
   keeps no sample, since a kept sample's payload takes a block of the same pools, and rejoins one
   reliability, since zenoh-pico frees a reliability's buffer when its message is whole and two
   publishers' chains do not reliably overlap on the link; arm W's reservation for the second
   reliability stays in its figure as a price of the contract (3.1). Arm P then holds each payload with its allocations' heads and counts
   (est. 36,000 to 41,000 for the payloads, 8,192 for the two reassembly buffers); arm W holds what
   it held before. Est. W/P 1.12 to 1.20 today, 0.97 to 1.07 after H4, H5 and T1 to T4. This is where the
   two storage structures are compared like for like.

Whether to judge on the RAM sum: yes, for the reason above, and only together with 1 and 2. A switch
to the RAM sum alone would leave every row a LOSS that no structure inside the contract closes, and
would hold a promise to a use.

## 4. Steps

Each step is one commit, measured against run `20261209T220839`, and reverted when its figure does
not move as stated. No held ratio is raised.

| # | step | figure, expected | files | overlaps |
|---|---|---|---|---|
| J1 | `ram_bytes` held, `heap_peak_bytes` read and not held: `mcu_speed.py` reads each image's RAM sections (`size -A`, every section at or above the RAM base but `noinit`) and adds the cell's heap; the 22 heap rows become `ram_bytes` rows, filled from a run | none moves; the instrument is placement-invariant | `scripts/host-bench/mcu_speed.py`, `deploy/pico_perf_ceiling_mcu.json`, `docs/mcu-speed-matrix.md` | `docs/design/mcu-parity.md` step 7 (the images' static RAM rows, the same reader) |
| J2 | the image rows (`<threads>/image/ram_bytes`): the largest heap of the image's cells plus its static RAM | st 2.71, mt 2.71 today | the same | the same |
| J3 | the `hold` workload in `deploy/zephyr-mcu-speed/src/main.c` and the harness | W/P 1.12 to 1.20 today, 0.97 to 1.07 after H4 to T4 (est.) | `main.c`, `mcu_speed.py`, the table | none |
| H4, H5 | the lookup's place; the chain pool by its claimants | heap -1,216, -4,096 | `wz-capi-coop` | lane `mcuram` (branch `mcuram-1210`) |
| T1 | a link's transmit slot apart from its receive buffer: a datagram's at its MTU, no less than the handshake's room (4.1) | -598 a link (est.) | `wz-capi-coop` `arena.rs` (`slot_capacity`), `wz-runtime-coop` (`HeapBuffers::slotted`), `wz-capi-pico` (T1b) | lane `mcuram` |
| T2 | the image's rest row by row (M1, 4.2), each row derived | -1,500 to -3,000 (est.) | `wz-capi-coop` | lane `mcuram` |
| T3 | no 64-bit atomic on the image's path | static -2,144 | `wz-capi-coop`, `wz-runtime-coop` | D6 (`docs/design/one-lock.md`), `docs/design/mcu-rx-parity.md` R7 |
| T4 | the open's four small blocks in the image | heap -96 to -112 | `wz-capi-coop`, `wz-runtime-coop` | D5 |
| P1 | the region and the image in static storage laid out by the build (after J1, never before it) | ram 0; heap -64,056, static +64,056 | `wz-capi-pico` (`PRESET_MEMORY` of an image), `wz-capi-coop` | D5 (`docs/design/session-laid-out-by-build.md`), U1 R1, `no_allocator_link_gate.py` |

Expected `ram_bytes`, st put 8 B (est., P 28,224): today W 87,424 (3.10); after H4 and H5 82,112
(2.91); after T1 to T4 76,300 to 77,800 (2.70 to 2.76). The held values (36,516) and the second
reassembly buffer (4,096) are what is left of the contract: without them 35,700 to 37,200 (1.26 to
1.32), the rest being the first reassembly buffer reserved at the open (4,096, which zenoh-pico's
put cell does not hold), the state and tables against zenoh-pico's session and lists (about 2,100
to 3,600 more) and static RAM T3 does not reach (about 1,200).

### 4.1 T1: a link's transmit slot apart from its receive buffer

The cause: the arena lays one length out for a link's receive buffer and for each of its transmit
slots (`link_capacity`: the batch, or the handshake's room where that is wider). A receive buffer
must hold the whole batch a peer may send; a slot holds only what this side frames, and a datagram
link frames no batch past UDP's link MTU (`crates/wz-runtime-coop/src/udp_link.rs` @
`storage.min(UDP_LINK_MTU)`, 1,450 B), so of arm W's 2,048-byte slot 598 bytes are never written.
zenoh-pico sizes its write buffer the same way, the smaller of the link's MTU and the batch, and
its read buffer at the batch (`vendor/zenoh-pico/src/transport/common/rx.c` @
`_z_zbuf_t zbf = _z_zbuf_make(Z_BATCH_UNICAST_SIZE);`).

- **T1a** (branch `mcuram-t1-1210`): the slot is a row of its own (`slot_capacity`). A session
  whose links are datagrams alone (every endpoint it dials and listens on is `udp/`, it looks no
  node up and does not gossip: `PlanShape::streams`) holds slots of `min(batch, UDP_LINK_MTU)`,
  never less than the handshake's room; a session that may open a stream keeps slots of the
  batch. A region laid out for streams admits a session of datagrams, and the other way is refused
  under `ShapeDiffersFromBuild`. A link never frames past its slot (a stream at
  `framing.mtu(slot_len)`, a datagram at `link_mtu`), so a slot shorter than the batch bounds
  only what one batch of this side carries. The build's constant shapes (`PlanShape::dial_only`
  and the constructors over it) name a session that may open a stream, so a build-planned region
  (P1) is unchanged by T1a alone.
- **T1b** (branch `mcuram-t1-1210`): the pico ABI's `Z_FEATURE_LINK_TCP` as a capability of
  its own (`link-tcp`, on by default, class `maps` in `deploy/wz-config.toml`; `link-tls`
  implies it). Arm P's image is built with it off (`deploy/zephyr-mcu-speed/CMakeLists.txt` @
  `Z_FEATURE_QUERY Z_FEATURE_LINK_TCP`) and `CONFIG_NET_TCP=n`; arm W, built without it,
  carries no stream dial (`NoDial`) and refuses a `tcp/` endpoint as a scheme no link of the
  build opens. Whether a session's links may open a stream is read from the links' type
  (`SessionLinks::STREAMS`: an `IpLinks` that names a stream dial, a pair of stacks where
  either does, every other stack), and both the open's shape and the build's regions are
  narrowed by it (`PlanShape::over`), so the two never disagree and the static block of P1
  shrinks by the same 598 B a link. Every build list that named the pico crate's features
  without its default (the size ledger's cases, the test legs, the CI's builds) names
  `link-tcp`, so no case loses the link.

Figure: arm W `ram_bytes` -598 a link (est.), in the image's static block once P1 lands.

### 4.2 T2: the image's rest, row by row

M1 is `wz-capi-coop` `tests::arena_host::print_the_arena_of_the_speed_client_under_arm_w_limits`
(ignored; `--ignored --nocapture`): the plan of the speed program's client under
`deploy/zephyr-mcu-speed/arm_w.conf`'s limits, its links' cells the host's. Read at `ddc2f5c543`
in the crate's default form (not arm W's: that form has `reassembly-router`, which counts three
chains a link), 18,048 B: endpoint texts 288, the receive buffer 2,048 and its head 16, the
transmit record 32 and slot 2,048, reassembly 32 and 3 x 4,096, link cells 32 and 864, rooms 48,
the runtime 352. The same test in arm W's form of the crate (`--no-default-features --features
c-library-form,engine-rows,host-pages,host-sys,liveliness,lookup-walk,queryable,scout-datagram,tx-lend-only`)
is the reading T2 derives from; each row is then held to what the client uses, a row a test that
names the limit it follows, and the session image's head (`SESSION_IMAGE_BYTES`) read beside it
in `wz-capi-pico`.

Arm W's block (`SESSION_IMAGE_BYTES`, compiled for `thumbv7m-none-eabi` in the image's own features
and limits) was 30,288 B at `73b479cbca`: the arena 14,336, the application's rows 1,920 and the
engine's head 14,032, whose largest field is the store of Requests read while a link owes its
answers (`parked::KeptRequests`), 6,312 B. The rows of T2, each a commit of its own:

- **T2a** the lookup reads each datagram into the record it keeps the first Hello in
  (`FirstHello::reading`), so its place holds one Hello's bytes and no buffer beside them. Arm W's
  block after it, on main 6b77a485e6: 23,664 to 23,136 B, -528.
- **T2b** the kept Requests are a place of the plan, laid out for a session that may open a stream
  (`PlanShape::streams`) and for no other: a session of datagram links leaves a Request in its
  datagram while it owes (`docs/design/reader-stops-for-room.md`, section 5). Arm W's block after
  it: 24,000 B, -6,288.

### 4.3 T5: the static block of the sessions the program opens

Cause. A build lays out one region for each shape of session it can open and makes each static
block as large as the largest (`SESSION_IMAGE`, `largest_image`). A client that looks its node
up is one of them where the build scouts, and its region alone holds the lookup's place
(`HeldPlaces::lookup_of`): the program that states the endpoint it dials carries it all the same,
though it never looks. It was 1,216 B in arm W's block before T2a; what T2a left is 688 B (est.).

Steps, in this order:

- **T5a** the lookup's place is a transmit slot of the session's links. A look is the dial role's
  dial: it begins with no link of its own held (`begin_look`) and its answer is written to the
  walk's rows before the link is dialled (`step_look`), so the slot counted for that link, 1,450 B
  in arm W, has no reader meanwhile. Each look claims one of the links' slots from their own table
  and gives it back once its answer is read (`Lookup::write_rows`) or it ends with none, so
  nothing reads the bytes two ways and a build that listens is served too. The receive buffer is
  not the one: a sample the program keeps may hold it past its link, and links that share a pool
  hold none of their own. The plan lays a place of the look's own only where a slot is too short
  (`ArenaPlan::lay_lookup`), as a host's 270-byte locators make it; where the tables take their
  memory on use the place is the lookup's own, an allocation of the open's. The look reads its
  place the same way in both; who holds it is all that differs (`PlaceHolder`).
- **T5b** a key that names the shapes of session a program opens, all by default, from which the
  regions and so the block are laid out; an open of a shape left out is refused by name
  (`ShapeDiffersFromBuild`). Worth its key only where shapes differ after T5a: a peer's, whose
  listening region holds every face it admits.

Figure: arm W `ram_bytes` -688 (est.) by T5a, 0 by T5b.

## 5. What the owner decides

1. **The figure** (J1 to J3): the RAM sum, an image row of the worst cell, and a cell of the same
   promise. Recommended, for 3.3's reasons.
2. **The contract of the pico preset.** The per-cell rows close only if the pico preset stops
   promising its held values ahead of use. The owner's ruling of 2026-11-27 already states that
   preset's tables `on-use` (`heap-native.md` section 6.1 (c); `configs/zenoh-pico_defconfig` @
   `CONFIG_WZ_TABLE_MEMORY_ON_USE=y`), and `wz-capi-pico`'s default build names `tables-on-use`; the
   speed image's arm W is built without it (`deploy/zephyr-capi-pico/rust/Cargo.toml` names no such
   feature), so the matrix reads the release's at-open form against zenoh-pico's on-use heap. Either
   (a) arm W stays the release's form (no heap after the open, 2026-11-21 and 2026-12-01) and the
   per-cell rows are that contract's price, read beside J2 and J3 which judge the structure; or
   (b) arm W is built as the preset's own form, `tables-on-use`, which takes the reassembly buffers
   at a first fragment (`heap-native.md` section 7.28) but still reserves the held values at the
   first object (`process_pool.rs` has no on-use form), so (b) also needs the process pools taken on
   use, designed nowhere yet. (a) is this note's recommendation: it keeps one form shipped and
   measured, and J3 is the cell where the structure must win.

3. **Ruled by the owner, 2026-12-10.** Arm W reserves at the open and allocates nothing after its
   initialisation (the ISO 26262 and MISRA form); the target is no heap at all: the pools and the
   session's image in static storage the build lays out, sized by the configuration (P1). The
   verdict is `ram_bytes` (static RAM outside `noinit` and the heap's peak), not
   `heap_peak_bytes`, with the image row of its worst cell (J2) and the hold workload under the
   same promise on both arms (J3). Items 1 and 2 are decided by it: the figure as recommended, and
   (a) for the pico preset's contract.

## 6. Measurements for the coordinator to run

From a tree with `scripts/host-bench/mcu_profile.py` (branch `mcumem-s2-1209` or after it lands):

```sh
# M0: the allocation trace of the cells section 2 did not trace (put, frag), both arms, both threads
bx -- bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 1 --sizes 8,1024 -- --workloads put,frag-rel,frag-be --trace alloc
python3 scripts/host-bench/mcu_profile.py allocs --log <run>/r1-W-st-put-8.qemu-trace --image target/mcu-speed/images/W-st.elf --nm <run>/W-st.nm
python3 scripts/host-bench/mcu_profile.py allocs --log <run>/r1-P-st-frag-rel-3072.qemu-trace --image target/mcu-speed/images/P-st.elf --nm <run>/P-st.nm
#   and the same for r1-{P,W}-{st,mt}-{put-8,put-1024,frag-rel-3072,frag-be-3072}
# M1: the static RAM of the four images and the symbols that differ
arm-none-eabi-size -A target/mcu-speed/images/{P,W}-{st,mt}.elf
arm-none-eabi-nm -S --size-sort -t d target/mcu-speed/images/W-st.elf
arm-none-eabi-nm -S --size-sort -t d target/mcu-speed/images/P-st.elf
# M2: after each of H4, H5, T1 to T4 and J1, the matrix and its gate
bx -- bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 3
python3 scripts/host-bench/mcu_speed.py --gate <run>/mcu-speed.json --table deploy/pico_perf_ceiling_mcu.json
```

M0 settles what this note reads by difference: arm P's put-cell blocks per put, the fragmenting
cells' second buffer, and which vector of arm W's open grows (`finish_grow`, 60 bytes).

## 7. What this note does not claim

- That the image's rest (about 11,000 before H4) is the rows named; it is a difference, M1 of
  `mcu-arm-w-memory-and-instructions.md` reads it.
- Any figure marked est., the `hold` cell's above all: zenoh-pico's bytes for a held payload are
  read from the trace's blocks for a received one, not from a run that holds them.
- That T1's slot holds every handshake message of the image's link at the MTU: the room it must keep
  is read from `link_capacity`'s handshake bound before the step is written.
