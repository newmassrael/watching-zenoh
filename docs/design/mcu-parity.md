# MCU parity: stack, static RAM and flash text against zenoh-pico on every MCU preset

Status: design, 2026-11-30, on the integration base `def2719abe` (int-1130a). It reads every MCU cell
the parity matrix and the gates hold, says what the structural lanes in flight do to each one that is
not a WIN or has no reading, lays out the structures no lane owns yet as numbered commit-sized steps,
and names the one measurement batch that refreshes every cell. Nothing here was built, booted or
measured by this lane: every figure is a committed reading (its file, date and tree named) or an
estimate named as one. The owner's form of the target is decision D1 of `docs/upstream-parity.md`
(only WIN counts), held by the ratchet and debt loop of D5, D8 and D10.

## 1. Every MCU cell, with its last reading

### 1.1 The instruments

| instrument | file | what it holds | presets |
|---|---|---|---|
| the kit matrix (D6) | `deploy/upstream_parity.json` | boot and build cells of a compare run on the kit, D1 verdicts | Zephyr kit: `zephyr-client-fixed`, `zephyr-client-heap` against `zephyr-pico-queryable-st` |
| the kit ceiling (D8, Layer Qzk) | `scripts/lib/pico_ceiling_gate.py` | the build cells of each matrix pair, rebuilt in the same run, WIN only, not committed | the same two pairs |
| the kit images' own rows | `deploy/text_budget.json`, `deploy/resource_budget.json`, `scripts/lib/stack_frame_gate.py`, `scripts/lib/stack_bound_gate.py` with `deploy/stack_call_contracts.json`, `deploy/session_slot_bytes.json` | each image against its own committed figure; no reference | every kit image of `scripts/kit-lane.sh images` and the node images |
| the MCU speed matrix (D10 on an emulated MCU) | `deploy/pico_perf_ceiling_mcu.json`, `scripts/host-bench/mcu_speed.py --gate` | W over P ratio ratchets with debts, the memory rows among them | Zephyr on QEMU `mps2-an385` (Cortex-M3), pico C ABI arm W against zenoh-pico arm P, `st` and `mt` |
| the arm-W stack row | `scripts/lib/stack_frame_gate.py` row `zephyr-mcu-speed-w` (Layer Qzp) | every frame under half the stack; no `peak` committed | the arm-W images |
| Layer Q | `scripts/check-footprint.sh`, rows `frt` and `frt2` of the stack gate | footprint baselines and stack chains of wz's own images | bare lwIP (`mcu-qemu-demo`, multicast e2e), FreeRTOS on QEMU (`mcu-freertos-demo`) |
| the no-heap probe (Q.0) | `deploy/mcu-noheap-probe`, `scripts/lib/no_allocator_link_gate.py` | a link with no allocator and a booted `stack: peak N of M` verdict | microbit (M0), mps2-an385 (M3), mps2-an386 (M4), mps2-an500 (M7) |

The mark **UNREAD** below means: no reading of the cell since 2026-11-28. Section 1.8 says why
nothing hosted has read one since 2026-11-27.

### 1.2 The kit matrix (D6)

Run `20261031T063515`, tree `609e7b5c21`, 24 boots of each image, alternating, compare builds,
reference `zephyr-pico-queryable-st` (zenoh-pico's single-threaded arm, the stronger of its two arms
in every cell). The rows of `zephyr-pico-queryable` against it are zenoh-pico's two arms against
each other (D6) and are no cell of wz.

| cell | fixed client | heap client | zenoh-pico st | verdict (fixed / heap) | mark |
|---|---:|---:|---:|---|---|
| text | 143,620 | 143,552 | 144,844 | WIN 0.9915 / WIN 0.9911 | UNREAD (superseded by the D8 reading, 1.3) |
| flash | 145,144 | 145,076 | 146,464 | WIN 0.991 / WIN 0.9905 | UNREAD (as above) |
| ram (data + bss, pool and stacks in it) | 106,239 | 108,719 | 115,316 | WIN 0.9213 / WIN 0.9428 | UNREAD (as above) |
| heap_peak | 0 | 8,252 | 9,280 | WIN 0 / WIN 0.8892 | UNREAD |
| stack_used (sum of every thread) | 5,652 | 5,652 | 5,820 | WIN 0.9711 / WIN 0.9711 | UNREAD |
| stack_reserved | 13,312 | 13,312 | 17,024 | WIN 0.782 / WIN 0.782 | UNREAD |
| turnaround (ms, median of boot medians) | 0.1879 | 0.1900 | 0.1960 | WIN 0.9586 [0.954, 0.9599] / WIN 0.9696 [0.9642, 0.9696] | UNREAD |

What has been read of the wz side since (not a cell, the reference was not run): on 2026-11-29 at
main `93f372edb` the kit lane read the fixed, heap and batching clients' main thread at 2,608 bytes
(one boot each, `scripts/kit-lane.sh run`, `deploy/resource_budget.json`), against 2,720 in the run
above, and the clients' main stacks were sized from their bounds to 3,904 bytes
(`overlays/t2g_client_fixed.conf` and `t2g_client_heap.conf`, commit `f271cd4bef`; 4,736 before).
If zenoh-pico's threads and the network stack's read as they did, stack_used is about 5,540 against
5,820 (about 280 bytes under, where the run read 168); that is arithmetic, not a reading.

### 1.3 The kit ceiling (D8, Layer Qzk)

Last reading: Layer Qzk on a lab build host, tree `a12702273`, 2026-11-21 (D8 item 6 and the caveat
of run `20261031T063515`; the gate's cells are not committed, D8 item 5). Hosted Qzk has not reached
the ceiling since at least 2026-11-27 (1.8).

| cell | fixed client | heap client | zenoh-pico st (built in the same run) | verdict | mark |
|---|---:|---:|---:|---|---|
| text (compare build) | 144,820 | WIN, figure not recorded | 147,912 | WIN by 3,092 | UNREAD |
| flash | 146,344 | WIN, figure not recorded | 149,532 | WIN by 3,188 | UNREAD |
| static RAM | 105,983 | 108,975 | 115,316 | WIN by 9,333 / 6,341 | UNREAD |
| stack objects | 11,972 | WIN, figure not recorded | 15,428 | WIN by 3,456 | UNREAD |
| storage block (heap client) | - | 7,712 | 9,280 (the matrix run's heap peak) | WIN | UNREAD |

The wz side has moved since, read by `scripts/kit-lane.sh build` on main `93f372edb` (2026-11-29,
kit builds, not compare builds): the text rows are 140,892 (fixed) and 140,964 (heap), against 143,720
and the heap client's row of 2026-11-21. A compare build carried about 1,100 bytes over the kit
build in every reading so far, so the text cells would read about 141,990 and 142,060 against
147,912 if the reference did not move (estimate: about 5.9 KB under). The main stack's 832 bytes less
come off static RAM and the stack objects alike (estimate: 105,151, 108,143 and 11,140).

### 1.4 The kit images held only to their own rows

These have no pair in the matrix, so no cell holds them under zenoh-pico. Their rows (2026-11-29,
main `93f372edb`, `f271cd4bef` and `29df63780a`; the node images' readings are older, as dated):

| image | text row | stack chain | stack bound | kit peak (main thread) | main stack | zenoh-pico counterpart | verdict |
|---|---:|---:|---:|---:|---:|---|---|
| `zephyr-client-fixed` | 140,892 | 2,280 | 2,928 | 2,608 | 3,904 | paired (1.2, 1.3) | see 1.2, 1.3 |
| `zephyr-client-heap` | 140,964 | 2,280 | 2,928 | 2,608 | 3,904 | paired | see 1.2, 1.3 |
| `zephyr-client-fixed-batching` | 142,044 | 2,280 | 2,928 | 2,608 | 3,904 | `zp_batch_start` (`include/zenoh-pico/api/primitives.h`) | no reference: UNREAD as a cell |
| `zephyr-client-fixed-get` | 159,332 | 2,376 | 3,024 | 2,800 | 4,032 | `z_get` | no reference: UNREAD as a cell |
| `zephyr-client-fixed-tls` | no row | 4,248 | 5,052 | 3,920 | 6,784 | `Z_FEATURE_LINK_TLS` (`CMakeLists.txt`) | no reference: UNREAD as a cell |
| `zephyr-admin-fixed-tls` | 354,800 | 10,368 | 11,812 | 8,336 | 16,000 | none (a wz extension: the listening admin node) | no reference by design |
| `zephyr-fixed` (lwIP node) | no row | 12,616 | - | 13,736 (2026-11-05) | 65,536 | none | no reference by design |
| `zephyr-fixed-tcp` | no row | 12,032 | - | 13,240 (2026-11-05) | 65,536 | none | no reference by design |

The typed session slot is 38,904 bytes in `zephyr-admin-node` and 38,912 in `mcu-admin-node`
(`deploy/session_slot_bytes.json`, 2026-11-29).

### 1.5 wz's pico C ABI on the kit

`zephyr-wz-pico-queryable` and `zephyr-wz-pico-queryable-st` (`deploy/zephyr-capi-pico`, the
comparison program linked to wz in zenoh-pico's place) are in `scripts/kit-lane.sh`'s
`COMPARE_IMAGES` and no run of the matrix holds them (D6). Every one of their fourteen cells (the
seven of 1.2 in each arm) is UNREAD and has never been read. Their configuration states starting
figures, not readings: a main stack of 16,384 bytes and a kernel heap pool of 196,608
(`deploy/zephyr-capi-pico/prj.conf`), against 8,192 and 13,312 in the reference
(`deploy/zephyr-pico-compare/prj.conf`), so the ram and stack_reserved cells are LOSS by their
configuration until a compare run sets the pool and the stack by the quarter-free rule.

### 1.6 The MCU speed matrix's memory rows (QEMU `mps2-an385`)

Runs of 2026-11-22 (`deploy/pico_perf_ceiling_mcu.json`): each row holds the upper end of the
bootstrap interval of W over P, so every figure below is a LOSS ratchet with the debt
`debt-mcu-speed-behind-pico`. `docs/c-abi-migration/closure.md` section 5.3 marks every row stale:
the receive and put work and the stack findings of `docs/coop-mcu-stack.md` landed after them.

| figure | threads | put 8 / 64 / 1024 | sub 8 / 64 / 1024 | rtt 8 / 64 / 1024 | frag-rel, frag-be 3072 | mark |
|---|---|---|---|---|---|---|
| `stack_bytes` (every thread's mark, summed) | st | 3.136 / 3.086 / 3.14 | 3.142 / 3.142 / 3.099 | 3.111 / 3.142 / 3.142 | null, never read | UNREAD |
| `stack_bytes` | mt | 3.656 / 3.642 / 3.642 | 3.527 / 3.527 / 3.491 | 3.527 / 3.502 / 3.527 | null, never read | UNREAD |
| `heap_peak_bytes` | st | 1.67 / 1.659 / 1.627 | 1.836 / 1.954 / 2.151 | 1.581 / 1.588 / 1.712 | null, never read | UNREAD |
| `heap_peak_bytes` | mt | 3.621 / 3.597 / 3.368 | 3.933 / 3.938 / 4.133 | 3.22 / 3.224 / 3.241 | null, never read | UNREAD |

Absolute figures of the 8-byte cells of that run (`docs/coop-mcu-stack.md`): st sub, P 4,016
(main 3,128) against W 12,616 (main 11,504); mt sub, P 5,532 (main 3,184, read task 1,420) against W
19,368 (main 11,512, read task 6,744). The whole gap is the two threads the library drives; the
image that carried the lent tables of the no-heap track did not boot (its main thread overflowed in
`z_open`). Findings 1 to 6 and 10 to 12 of that page were changed after it and are not read.

Text, flash and static RAM of the four images (W and P, st and mt): **no gate and no reading**. The
images are built by Layer Qzp and `scripts/mcu-speed.sh`, and nothing reads their sizes against each
other. UNREAD, never read. Arm W's configuration states a main stack of 16,384 and a pool of 262,144
(`deploy/zephyr-mcu-speed/prj.conf`), starting figures as in 1.5.

### 1.7 FreeRTOS on QEMU, bare lwIP, and the no-heap probe

None of these has a zenoh-pico arm, so none has a verdict; each holds wz to its own figure.

| cell | figure | read | mark |
|---|---|---|---|
| `frt` stack chain (`mcu-freertos-demo`, `wz_task`) | 7,652 (`wz_task` 5,376 of it) | hosted run `44669791897` at `cd240d4b4`, 2026-11-20 | UNREAD, no reference |
| `frt2` stack chain (two sessions in one task) | 2,512; the QEMU run's own reading 8,968 of 32,768 | hosted run `43914611055` at `65ec9acd16` | UNREAD, no reference |
| `mcu-qemu-demo` footprint (text / data / bss) | thumbv6m 20,064 / 4 / 12,064; thumbv7m 24,876 / 4 / 270,112; thumbv7em 24,924 / 4 / 270,112 | baselines of `scripts/check-footprint.sh` | UNREAD, no reference |
| multicast e2e footprint (text) | thumbv7m 85,116; thumbv7em 85,152 | baselines of 2026-11-22 | UNREAD, no reference |
| no-heap probe: link with no allocator | gated clean on four cores | Layer Q.0 and Q.0n | UNREAD |
| no-heap probe: stack peak | printed per boot, not committed | Layer Q.0 | UNREAD, no row |

zenoh-pico cannot have a no-heap arm: its platform layer allocates through `z_malloc`
(`vendor/zenoh-pico/include/zenoh-pico/system/common/platform.h` @ `void *z_malloc(size_t size);`).
It does have a FreeRTOS system (`vendor/zenoh-pico/src/system/freertos`), over FreeRTOS-Plus-TCP and not
lwIP, so a FreeRTOS arm is possible with a platform that differs (step 11).

### 1.8 Why nothing has been read since 2026-11-27

Every hosted run on main from 2026-11-27 to 2026-11-30 failed before the MCU layers measured
anything (each job's own log read; run `46290543292` at `0a65e6315a` quoted):

- **Layer Qz** fails first in its job, so the Qzb and Qzk steps after it do not run:
  `deploy/zephyr-tls-loopback` does not compile (`error[E0049]: associated type `Link` has 2 type
  parameters but its trait declaration has 3 type parameters`).
- **Layer G** fails first in its job, so Layer Q (Q.0, Q.frt, footprint) does not run: G.7, the
  scouting-static MCU synth for `thumbv7em-none-eabihf` and `thumbv6m-none-eabi`, stops in
  `wz-session-core` (`unresolved import `core::sync::atomic::AtomicU64``; on thumbv6m also
  `no method named `compare_exchange_weak` found for struct `Atomic<T>``).
- **Layer Qzp** (2026-11-30): arm W's image does not build: `wz-capi-pico` stops at
  `error[E0080]: evaluation panicked: the pico preset lays out no arena for a shape of this build under
  its limits`.

These are the batch's prerequisites (section 4.1): a cell cannot be read while its image does not
build. The integration base of this note (`def2719abe`) has not been through these layers.

## 2. What the lanes change, as they landed

Read against `origin/main` at `3101ff64a1` (2026-12-01). The lanes this section named in flight have
landed or closed; each paragraph says what of it is on main, and what it changes in each cell. No
cell below was re-read on an MCU after them: the estimates stay estimates until the batch of
section 4.

### 2.1 Which code each MCU image links

The lanes reach the MCU images unevenly, because the images are built on two different session
holders:

- **The kit clients and nodes** (1.2 to 1.4) run the slot profile: `wz_session_mcu::slot_node` over
  `wz-session-core` with `session-slot`, `wz-runtime-coop`'s executor and `wz-runtime-zephyr` (or
  lwIP). They do not link the cooperative engine (`wz-capi-coop`) or the pico C ABI.
- **Arm W** (1.5, 1.6) is the pico C ABI (`wz-capi-pico` with `os-zephyr`) on the cooperative engine
  (`wz-capi-coop`, `wz-capi-port`) over `wz-session-core`: the host twin's code on an MCU.
- **FreeRTOS and the probe** (1.7) link `wz-session-core` and their runtime, not the engine.

So the lanes that collapse the cooperative engine (U1's S, R and P steps, U3's face steps) move arm W
and not the kit clients; the lanes that change `wz-session-core`'s seams (U1's K4, the codec) move
every image.

### 2.2 Lane by lane

**U1, one session core** (`docs/design/u1-one-session-core.md`). K4a to K4e are recorded as built
(`25545f0b1e`, `b07b0dde7e`, `72f236c7fe`), and P1 is closed as read, with no bytes to take
(`9f122cd685`): the doors reach the engine as its own type through E5's one declaration already,
so no dispatch is left for P1 to delete. The client's 284 B of `EntityOrder` drop glue go with the
port's features instead.

- *K4a and RAM.* Every `LinkTx` holds its link's facts from the placement on
  (`wz_session_core::link_facts::PlacedFacts`): `FactWords`, seven words of the runtime's
  (`reliable_mtu`, `best_effort_mtu`, `rx_capacity`, `flags`, `zid` twice, `kind`), each a
  `u64` cell (`Cell<u64>` where one task holds the link, `AtomicU64` where threads do), so 56
  bytes; the ends under a lock of the runtime's, `Option<HeldLinkEnds>`, two `HeldLinkEnd` (an
  `core::net::SocketAddr` or a `LocatorText` of `MAX_LOCATOR_LEN` bytes) and a kind; and, with
  `alloc`, the subject under a second lock. **It moves RAM.** On the kit clients
  (`CONFIG_WZ_LIMIT_MAX_LOCATOR_LEN=32`, `overlays/t2g_client.conf`; no `alloc`) an end is about 40
  bytes and the whole about 150 bytes per `LinkTx` (estimate from the types; the compiler's layout
  is what `session_slot_bytes.py` reads). One session slot per client, so about +150 bytes of
  `.bss` in the fixed client, +150 in the heap client's storage block, and +150 per slot in the
  node images, whose `deploy/session_slot_bytes.json` rows move with it. On arm W (the crate's
  default locator length, 64) about 210 bytes per face's `LinkTx`, reserved at open for every face
  the limits allow, so on its heap peak. Verdicts: the kit's static RAM (9.3 KB and 6.3 KB under) and
  storage block (about 7,860 against 9,280) stay WIN.
- *K4a and the stack.* `LinkFacts::of` returns the facts by value (about 100 to 150 bytes on the
  kit) to `PlacedFacts::of` or `place`, at the link's placement, which on the kit clients lies under
  the dial's claim of a slot, the path that set the kit's peak more than once. Estimate 0 to +150
  bytes on the kit chain, against a margin of about 280 (1.2). The step that removes the risk is a
  placement that writes the facts where they lie (`PlacedFacts::place_from(&driver)`), so no
  `LinkFacts` value is on a frame; it belongs to K4a's own lane and is recommended to it.
- *K4b, K4c on the kit.* The intents and the per-send resolve: 0 bytes per link (K4c: the place is the
  type the sink was). Text: the `link_driver` calls go and the hold and its resolve come in; an
  estimate of +0.5 to -1 KB per kit image, read by Layer Qzk against a text margin of about 5.9 KB.
- *S1, S3, K3, R1 on arm W.* These collapse the engine's bodies into the core: the twin's
  estimate is about -85 KB (sessions -74 KB, driver -8 KB). Arm W links the same bodies
  (`CoopEngine::read_faces`, `assemble`, `lend_session`, `Registry::init_at`, `drive_link`) under a
  smaller feature set, so most of it applies to arm W's text, unmeasured on the MCU. R1 (the open as one
  const region plan) replaces the open's assembly, which `docs/coop-mcu-stack.md` puts at 5 to 11 KB
  of arm W's main-thread depth after its findings; it removes the by-value tables, but it does not by
  itself bound the frames of the walk that writes the plan, which is what brings the open under
  zenoh-pico's main thread (section 3, step 2). S1's one step removes the task's poll and
  `run_until_idle` from every chain (640 bytes).
- *Estimate after U1, arm W, mps2:* st main thread 3.5 to 4.5 KB plus about 1.1 KB of other threads,
  against P's 4,016: 1.15 to 1.4, a LOSS still; mt adds the read task at 2.5 to 3.5 KB against P's
  1,420.

**U3, the closed link set** (`docs/design/u3-closed-link-set.md`; the step closed as the lane left
it, `023a2d34b8`). Every cooperative link is held by one owner, the session's sink, and read through
references that count nothing; the counted handles and sets and the seams that named their kind
are deleted. Its own section 5: the slot profile's `IpDriver` is a closed enum already and
`SessionLinks` is absent there, so **nothing changes on the kit clients or nodes** (0 bytes in every
cell of 1.2 to 1.4). On arm W (Zephyr's `IpLinks` with `NoGroups`): TL1, TL3, TL4 change what a
face holds of its link (a face's link in the face's place, opened once from its plan); the twin's
estimate for them is -4,800 to -9,000 bytes in the driver area. Arm W has the dial and the datagram
driver and no group or listener, so an estimate of -2 to -6 KB of text, and a few hundred bytes
of heap per face where the link's copies (the datagram driver about 176 bytes) go.

**heap-parity** (`docs/design/heap-parity.md`; merged through `e2e70317e0`, with `53f10826ec`).
The lane reads the size ledger's `heap` area: the text of the no-heap cells' own code (the cells'
accessors, scans, moves and destructors and the process pools' reservation; the twin 11,131 B and
the pico client 5,663 B against zenoh-pico's allocator, 1,521 B), not the heap a run takes. On main:
H6b, the runtime's placed values written where they stay (`53f10826ec`), and H12, the process pools
reserved once. So it moves text, on arm W and on the pico client, and no `heap_peak_bytes` row: the
region allocator this paragraph assumed before is not the lane's design, and the peak's gap stays
step 6's (what the region holds against what zenoh-pico touches). The kit fixed clients link none of
the five owners it reads and stay at 0.

**codec-parity** (`docs/design/codec-parity.md`; merged in steps, `88f40dc058` to `f4e6ebd6f2`, its
section 10 listing each landed step, C1 to C3 and C13 among them). The kit clients' codec
owners are small: `wz_codecs` 2,906 and `sce_forge_runtime` 1,156 bytes in the fixed client,
3,832 and 1,738 in the get client (`deploy/text_budget.json`). At parity with zenoh-pico's codec
the kit gains at most 1 to 2 KB of text; the twin's codec job (64.0 KB against 36.9 KB) is arm W's,
where the gain is larger and unmeasured. On the stack, an owned decode on a frame is a codec form:
`network_message::decode_one_record` holds an owned `NetworkMessage` of 2,720 bytes on arm W's
copying receive (`docs/coop-mcu-stack.md` finding 7, open); a lent decode into the caller's slot,
as the kit client's `parse_unit_into` does, removes it.

### 2.3 The cells after the lanes

| cell | last reading | verdict | lane that closes it, and the estimate after it |
|---|---|---|---|
| kit fixed and heap: text, flash | 144,820 vs 147,912 (2026-11-21) | WIN | none needed; U1 K4 +0.5 to -1 KB, codec-parity -1 to -2 KB: stays WIN (about 5.9 KB under) |
| kit fixed and heap: static RAM | 105,983 / 108,975 vs 115,316 | WIN | none needed; K4a +150 B: stays WIN |
| kit fixed and heap: stack objects, stack_reserved | 11,972 vs 15,428; 13,312 vs 17,024 | WIN | none needed; a bound that K4a raises raises the derived main stack (bound times 4/3, to 64): +200 B at most |
| kit heap: storage block, heap_peak | 7,712 vs 9,280; 8,252 vs 9,280 | WIN | none needed; K4a +150 B |
| kit fixed and heap: stack_used | 5,652 vs 5,820 (2026-10-31) | WIN, thin | K4a 0 to +150 B against about 280; K4a placed in place (2.2) keeps it; step 8 makes the margin structural |
| kit: turnaround | 0.9586 / 0.9696 | WIN | none; re-read with the batch |
| kit batching, get, tls clients: every cell | no reference | none | step 9 (zenoh-pico arms) |
| kit W (`zephyr-wz-pico-queryable`, `-st`): all 14 cells | never read | LOSS by configuration in ram and stack_reserved | U1, U3, codec-parity and heap-parity for text; steps 2 to 7 for stack, heap and RAM |
| mps2 W/P `stack_bytes`, 18 rows | 3.09 to 3.66 (2026-11-22, stale) | LOSS | U1 (R1, S1) to 1.15 to 1.4 (st); steps 2 to 5 to under 1 |
| mps2 W/P `heap_peak_bytes`, 18 rows | 1.58 to 4.13 (stale) | LOSS | none of the lanes (heap-parity moves text, not the peak); step 6 closes |
| mps2 frag-rel and frag-be stack and heap, 8 rows | null | never read | first read by the batch; steps 2 to 6 |
| mps2 W/P text, flash, static RAM | not held | never read | step 7 holds them; U1, U3, codec-parity and heap-parity move them |
| arm-W stack row `zephyr-mcu-speed-w` | no peak | no reading | the batch commits its first peak; step 1 caps its frames |
| FreeRTOS `frt`, `frt2`, footprint, multicast | 7,652; 2,512; baselines | no reference | steps 10 and 11 |
| no-heap probe stack peak | not committed | no reference possible | step 12 |

## 3. The cells no lane closes, and the structures that would

Five cells or families are left after the lanes: arm W's stack (the open's chain and the read
task), arm W's heap peak, arm W's build cells, the images with no zenoh-pico arm, and the figures
no row holds. Each has a textbook structure:

1. **Every frame bounded by one turn's arena.** A turn's temporaries (the decoded unit, the actions
   it emits, a reply being built, the parameters of a session being opened) live in one arena whose
   size is a constant of the preset, lent to the turn and empty after it; no function builds a table
   or a message by value. The stack then holds only call frames of a bounded size, the deepest chain
   is the call depth times that bound, and the gate holds the bound per frame. The kit clients do
   this at node level already (`NodeStorage::run`, a `RunArena` built in the zeroed static; the
   in-place decode `parse_unit_into`); arm W does not.
2. **The open is a walk over a constant plan.** The session's region is laid out at compile time from
   the preset's limits (U1 R1's `RegionPlan`); the open zeroes it and walks the plan, each table
   written where it lies by an `init_in` whose frame holds no table. No table is built and moved.
3. **One engine and no tasks in the single-thread preset.** The session is a state machine stepped by
   one function (`spin_once(now) -> next_due`), called by the program (`zp_spin_once`) or by the node's
   loop; no executor, no task table, no waker, no timer queue is linked. A multi-threaded preset runs
   the same step from its read task under the session's lock: one body, two callers.
4. **Static tables sized by the preset's limits, taken on use.** Every table's capacity is a limit of
   the preset, equal to the counterpart's configuration value where the counterpart has one
   (zenoh-pico's `BATCH_UNICAST_SIZE` and the like); what is taken at open is what every run needs,
   and what a run may not need (a defragmentation buffer, a peer's tables) is taken from the region
   on its first use and given back at its end.
5. **Every image has its counterpart, and every figure has its row.** A cell with no reference is a
   claim nobody can check; a printed figure with no committed row cannot be held.

### 3.1 Steps

Each step is one commit (two where marked), builds and keeps every test on its own, and is read on
the images it moves before the next lands. "Red if" names the change that would turn the step's
test red.

| # | step | prerequisite | crates and files | test, and what turns it red |
|---|---|---|---|---|
| 1 | **A frame cap per image.** `stack_frame_gate.py`'s `Image` gains `frame_cap` beside the half-stack rule: a frame over the cap fails, naming the function. Mechanism with no cap set (one commit), then the cap set at the first reading of arm W (second commit, after step 2). | none | `scripts/lib/stack_frame_gate.py` | selftest: a frame of `cap + 4` fails and names its function, one of `cap` passes, an image with no cap keeps only the half-stack rule. Red if the comparison is `>=` or the cap is read for every image. |
| 2 | **The engine's open as a walk.** After U1 R1: each table of the region written in place by its `init_in` (`FaceTables::rowless_in`, `PeerTables::init_in`, `SampleLane::over_in` exist); the remaining by-value builds on the open (`CoopEngine::assemble`'s config and core, 1.5 to 2.5 KB estimated after finding 3) written into the region; the copying receive decodes into a lent slot (finding 7). | U1 R1 | `wz-capi-coop` (`engine/`), `wz-session-core` (`network_message`) | a decode into a lent slot equals the by-value decode for every record kind of the corpus (red if a field is left unwritten); `RegionPlan::of` at compile time equals its run-time evaluation (U1 section 7); the frame gate on arm W with the cap of step 1 (red if a frame over the cap comes back). |
| 3 | **A turn arena in the engine.** One `TurnArena` per session, its size a constant of the plan (the largest of the turn's temporaries, checked by a `const` assertion), lent to the step and reset at its end; the step's decoded unit, actions and reply builders placed in it. | step 2, U1 S1 | `wz-capi-coop`, `wz-session-core` (`drive`) | a turn's placement past the arena's size is refused at compile time (a `const` test that a plan with a larger temporary does not build); the arena is empty after every step (red if a value outlives its turn, which the borrow checker refuses); the kit client's `RunArena` tests unchanged. |
| 4 | **No executor in the single-thread preset.** `wz-runtime-coop`'s executor behind a feature the st preset leaves off; `spin_once(now) -> next_due` steps the session; `zp_spin_once` and the kit client's loop call it. Two commits: the step function beside the executor, then the executor out of the st builds. The executor lane (`docs/c-abi-migration/mcu-executor-diet.md`) went first on the QEMU image: its step 3 reserves that image's runtime for its one task (one cell of the task's size, one timer entry, no table that grows), the form decided on 2026-12-01 that a single-task image carries no executor it does not use. That reserved form is the image's until this step, and this step ends it: once the session is stepped by `spin_once`, the st builds link no executor at all, so the two are one direction and not two end states. | U1 S1 (the one step); the executor lane's step 3 on the QEMU image | `wz-runtime-coop`, `wz-capi-pico` (`zp_spin_once`), `wz-session-mcu` (`slot_node`) | a spin with nothing due does no I/O and answers the earliest due time; timers fire in the executor's order (its timer tests ported, red if ties break otherwise); an st image links no `poll_erased`, `CoopLocalSet` or timer queue symbol (an `nm` check in Layer Qzp and Qzk, red if one is linked). |
| 5 | **The read task runs the step.** In the mt preset the read task calls `spin_once` under the session's lock; no second body. | step 4 | `wz-capi-pico` (`session.rs`, `start_read_task`), `wz-capi-coop` | the mt image's read task's chain equals the step's chain plus the task's entry (a frame gate row for the read task's entry, red if a second body appears); the existing mt tests of `wz-capi-pico`. |
| 6 | **The pico preset's region sized by its limits, taken on use.** The region plan of the pico preset computed from its limit values (`configs/zenoh-pico_defconfig`); one transmit and one receive batch, a defragmentation buffer per reliability taken from the region on its first fragment and given back at the message's end, the peer's tables on the peer's first declaration. | heap-parity's region allocator; the on-use policy of `docs/c-abi-migration/heap-native.md` (R1b switch) | `wz-capi-coop`, `wz-session-core` (`object_slot`, `row_pool`) | the region's high-water mark after an open with no fragment equals the plan's base (red if a defragmentation buffer is taken at open); after a fragmented sample it is the base plus one buffer, and back to the base after; a refusal past a limit names the limit. |
| 7 | **Arm W's build cells held.** `mcu_speed.py` reads text, flash, static RAM and the stack objects of the four images with `pico_ceiling_gate.py`'s readers (`Size`, the stack objects by type) into rows `mps2-an385/<threads>/image/<cell>` of `deploy/pico_perf_ceiling_mcu.json`, ratchet and debt like the speed rows. | the batch's first run of the matrix (null rows fail) | `scripts/host-bench/mcu_speed.py`, `deploy/pico_perf_ceiling_mcu.json` | selftest on synthetic `size` and `readelf` outputs (red if flash is text alone or static RAM leaves out bss); `--check-table` holds the new rows' population (red if a row is missing). |
| 8 | **The kit client's facts and claim in place.** If K4a lands as built: `PlacedFacts::place_from(&driver)` writes the facts where they lie, and the dial's claim of a slot (`SessionSlots::claim_with`) holds no `SessionInitParams` value (a maker writes it in the slot), so the kit chain's largest frames are `wz_app_main` and the receive's. | U1 K4a | `wz-session-core` (`link_facts`, `session_slot`) | the facts placed from a driver equal `LinkFacts::of` of it (red if a field is not written); the kit clients' chain and bound rows do not rise (Layer Qzk, red if they do). |
| 9 | **zenoh-pico arms for the batching, get and TLS clients.** `deploy/zephyr-pico-compare` gains an asking program (`z_get` on the get client's keys), a batching overlay (`zp_batch_start` around the answer) and a TLS overlay (`Z_FEATURE_LINK_TLS`, if zenoh-pico's TLS link builds on Zephyr; read first, and if it does not, the TLS client's cells stay without a reference and say so), each a key of `image_spec` in `scripts/kit-lane.sh`; a compare run pairs them and Qzk then holds them (D8). | the batch (a compare run gives the pairs) | `deploy/zephyr-pico-compare`, `scripts/kit-lane.sh` | `kit-lane.sh --selftest`'s plane check holds each pair to the same switches (red if a switch is on in one image only); `pico_ceiling_gate.py --selftest` cuts the new ceiling groups into parts (red if an image is in no part). |
| 10 | **The FreeRTOS task holds no session.** `mcu-freertos-demo`'s session in static storage (the `NodeStorage` form of the Zephyr clients), `wz_task`'s frame (5,376 bytes of the 7,652 chain) down to its locals; the `frt` row moved by the reading. | none | `deploy/mcu-freertos-demo` | Q.frt boots and passes; the `frt` row's `peak` falls by the frame and the gate holds it (red if `wz_task` holds the session again). |
| 11 | **A zenoh-pico FreeRTOS arm.** An image of the same program over zenoh-pico's FreeRTOS system on QEMU `mps2-an385`; whether FreeRTOS-Plus-TCP has a network interface for the emulated card is read first; since its network stack is not wz's (lwIP), the cells compare the libraries' own owners (`scripts/lib/text_owner_gate.py`'s attribution: zenoh-pico's objects against wz's crates) and the task stacks, not the whole image. | step 10 | `deploy/` (a new image), Layer Q | a build in Layer Q; an owner comparison selftest (red if a platform owner is counted on one side only). |
| 12 | **The no-heap probe's stack peak as a row.** The `stack: peak N of M` Q.0 prints, per core, committed and held with the stack gate's tolerance. | the batch's first green Q.0 | `scripts/run-ci.sh` (Q.0), a row file | a peak over its row and tolerance fails Q.0 (red if the line is read and not compared); a missing line fails as today. |

The order: 1, then 2 and 8 (beside U1 R1 and K4a), 3 to 5 (on U1 S1), 6 (on heap-parity), 7, 9,
10 to 12 at any time. Steps 2 to 6 are what take arm W's stack and heap cells under zenoh-pico: an
estimate of an st main thread of 2 to 3 KB (`main`, `z_open` at 0.6 KB, a walk frame under the cap,
the step's chain with no task frames) and about 1.1 KB of other threads, against P's 4,016 (0.8 to 1.0);
mt adds a read task of the step's chain against P's 1,420, which stays the tightest cell. None of
those figures is a reading.

## 4. The measurement batch

Run once on main after the prerequisites land (no integration branch is made, owner 2026-12-10). The machine for each part is
chosen when it runs (`bx` for the builds and the emulated matrix; the kit lane on the host the kit is
cabled to). Every reading becomes a row only from the tool's own output.

### 4.1 Prerequisites (the reds of 1.8)

- `deploy/zephyr-tls-loopback` compiles against the link trait's three type parameters (Layer Qz).
- `wz-session-core` compiles for `thumbv7em-none-eabihf` and `thumbv6m-none-eabi` with no
  `core::sync::atomic::AtomicU64` (Layer G, G.7).
- arm W's `wz-capi-pico` lays out an arena for every shape of its build under its limits (Layer Qzp).

### 4.2 The builds and the emulator (no kit)

```sh
bash scripts/run-ci.sh --layer G
bash scripts/run-ci.sh --layer Q
bash scripts/run-ci.sh --layer Qz
bash scripts/run-ci.sh --layer Qzb
bash scripts/run-ci.sh --layer Qzk
bash scripts/run-ci.sh --layer Qzp
bx -- bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 3
python3 scripts/host-bench/mcu_speed.py --gate <run>/mcu-speed.json --table deploy/pico_perf_ceiling_mcu.json
```

- `--layer Q`: Q.0 (the no-heap probe on four cores, its stack line), Q.0n (the no-allocator link
  proof), Q.0s (the session slot bytes), the footprint of `mcu-qemu-demo` and the multicast image
  against their baselines, Q.frt and Q.frt2 (the `frt` and `frt2` chains). `--layer G` is listed
  first because its G.7 failure is a prerequisite (4.1) and the hosted job runs it before Q.
- `--layer Qzb`: the node images' chains (`zephyr-fixed`, `zephyr-fixed-tcp`).
- `--layer Qzk`: every kit image built with its gates (arena, chain, bound, text), then the ceiling of
  the fixed and heap clients under zenoh-pico's single-threaded arm. It can run one part at a time:
  `bash scripts/kit-lane.sh parts` lists the parts and `WZ_QZK_PART=<part> bash scripts/run-ci.sh
  --layer Qzk` runs one; the run of every part is the whole.
- `--layer Qzp`: arm W's two images and their frame row (`zephyr-mcu-speed-w`), one cell booted.
- `scripts/mcu-speed.sh`: the 132 boots of the default matrix, both arms, both threading arms, the
  fragmenting cells included (their 16 rows are filled from this run's gate output). The images it
  leaves (`target/mcu-speed/images/{W,P}-{st,mt}.elf` under the artifact root) are the ones whose
  sizes are read by hand for 1.6 until step 7 holds them: `arm-none-eabi-size` of each.
- The rows each tool prints are the commits: `deploy/text_budget.json`, `deploy/resource_budget.json`,
  the stack gate's rows and `deploy/stack_call_contracts.json` where Qzk or Q moved them (each with
  its reason), `deploy/session_slot_bytes.json` by `session_slot_bytes.py --write`, the
  `zephyr-mcu-speed-w` row's first `peak`, and `deploy/pico_perf_ceiling_mcu.json` from the gate's
  output.

### 4.3 The kit (the lab)

```sh
bash scripts/kit-lane.sh preflight --deep
bash scripts/kit-lane.sh all zephyr-client-fixed zephyr-client-heap zephyr-client-fixed-batching zephyr-client-fixed-get zephyr-client-fixed-tls zephyr-admin-fixed-tls zephyr-fixed zephyr-fixed-tcp
bash scripts/kit-lane.sh compare --boots 24 zephyr-pico-queryable-st zephyr-pico-queryable zephyr-client-fixed zephyr-client-heap zephyr-wz-pico-queryable-st zephyr-wz-pico-queryable
python3 scripts/lib/kit_compare.py --run <compare run dir> --ref zephyr-pico-queryable-st --format rows
```

- `all`: each image built, flashed, run and held to its rows; the main-thread peaks of 1.4.
- `compare`: the matrix of 1.2 and, for the first time, the fourteen cells of 1.5, 24 boots of each
  image alternating (the reference first, so `--ref` is also the default). The W keys are compare
  images and not in `kit-lane.sh images`, so Layer Qzk does not hold their pairs: their rows enter
  `deploy/upstream_parity.json` as D5 debts, a run beside the run of 2026-10-31, and the fixed and
  heap clients' rows replace that run's.
- Nothing builds on the kit's host while `compare` runs: a build during the matrix moves the
  turnaround cells.

## 5. What this note does not claim

- No cell here was read by this lane. The figures of section 1 are the files', dated; the estimates of
  sections 1 to 3 are arithmetic over those figures and the types named, and each is to be read by the
  batch before anything is decided on it.
- That the lanes' estimates for the host twin carry to arm W: arm W's feature set is smaller, and its
  text has never been read against zenoh-pico.
- That the kit cells hold today: the base has not built through Layer Qzk since 2026-11-27.
