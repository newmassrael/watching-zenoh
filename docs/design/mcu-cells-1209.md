# MCU cells 2026-12-09: where arm W's heap, stack and instructions go, and the structure for each

Status: design, 2026-12-09, on main `a65c97f3d8` (worktree `mcumem-1209`). Nothing in sections 5 and
6 is built or measured; every figure in sections 1 to 4 is a reading of the runs named with it. A
step is landed only with its own run against the base of section 1, and is reverted when its
figure does not go down. No ratchet or budget of `deploy/pico_perf_ceiling_mcu.json` is raised.

## 1. The base, measured

`bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 3` on `a65c97f3d8`
(run `20261209T140626`), medians of three repetitions. Instructions are per put, per received
sample and per round trip; stack is every thread's high-water mark summed; heap is the kernel
heap's peak.

| threads | workload | size | W instr | P instr | W/P | W stack | P stack | W heap | P heap |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| st | put | 8 | 10633 | 8459 | 1.257 | 6240 | 4080 | 64192 | 8360 |
| st | put | 64 | 10815 | 8486 | 1.274 | 6224 | 4096 | 64192 | 8416 |
| st | put | 1024 | 21025 | 18711 | 1.124 | 6224 | 4080 | 64192 | 9376 |
| st | sub | 8 | 11280 | 8721 | 1.293 | 6232 | 4080 | 64176 | 8216 |
| st | sub | 64 | 11775 | 9185 | 1.282 | 6232 | 4096 | 64176 | 8216 |
| st | sub | 1024 | 15287 | 12772 | 1.197 | 6232 | 4096 | 64176 | 8216 |
| st | rtt | 8 | 22588 | 17957 | 1.258 | 6248 | 4080 | 64192 | 9960 |
| st | rtt | 64 | 23335 | 18801 | 1.241 | 6248 | 4096 | 64192 | 9976 |
| st | rtt | 1024 | 38041 | 33404 | 1.139 | 6248 | 4096 | 64192 | 10936 |
| mt | put | 8 | 11582 | 8762 | 1.322 | 9536 | 5212 | 64736 | 8464 |
| mt | put | 64 | 11764 | 8789 | 1.339 | 9520 | 5212 | 64736 | 8520 |
| mt | put | 1024 | 21975 | 19014 | 1.156 | 9520 | 5212 | 64736 | 9480 |
| mt | sub | 8 | 11467 | 8999 | 1.274 | 9480 | 5572 | 64720 | 8312 |
| mt | sub | 64 | 11910 | 9433 | 1.263 | 9504 | 5576 | 64720 | 8312 |
| mt | sub | 1024 | 15700 | 13435 | 1.169 | 9480 | 5556 | 64720 | 8312 |
| mt | rtt | 8 | 26030 | 19573 | 1.330 | 9760 | 5556 | 64736 | 10072 |
| mt | rtt | 64 | 27672 | 20329 | 1.361 | 9760 | 5572 | 64736 | 10088 |
| mt | rtt | 1024 | 51292 | 34763 | 1.475 | 9760 | 5556 | 64736 | 11048 |

The matrix's table of 11-22 to 11-25 read sub at 2.2-2.4x and rtt at 1.56-1.85x; at this base the
instruction ratios are 1.12-1.48. The heap, read then at 1.6-4.1x, is now 5.9-7.8x: it is the
widest loss, then the stack (1.52-1.53 single-threaded, 1.70-1.83 multi-threaded). The fragmenting
cells (`frag-rel`, `frag-be`) were lost for both arms (no sample arrived), which is the harness's and
not read here.

## 2. The heap

Read with `scripts/host-bench/mcu_profile.py allocs` over a run with `--trace alloc` (run
`20261209T144247`, `--reps 1 --sizes 8 --workloads sub,rtt`): every entry of the kernel heap's doors, with
the program's step it was made in and the place it was asked from.

**Arm W** makes two allocations and frees nothing; nothing is allocated in any window:

| step | bytes asked | site |
|---|---:|---|
| `z_config_default` | 36,516 | `process_pool::Reserved::region`: the process's pools of held objects |
| `z_open` | 27,540 (st), 28,052 (mt) | `wz_capi_coop::image::take_block`: the session's image and its arena |
| `z_open` | 96 (st), 112 (mt) | four blocks of 8 to 60 bytes (a row claim, the link cells' head, a vector's growth, the reader's start in mt) |

The two blocks are the heap's peak (64,192 and 64,736 B with the allocator's heads).

The process's region, by the limits of `deploy/zephyr-mcu-speed/arm_w.conf` and the slot rule of
`crates/wz-capi-pico/src/process_pool.rs` (`PAYLOAD_BLOCKS`, `LARGEST_BLOCK`):

| pool | count | bytes a slot | bytes |
|---|---:|---:|---:|
| small payload blocks | `HELD_SMALL_PAYLOAD_BLOCKS` 128 | 64 | 8,192 |
| middle payload blocks | `HELD_MEDIUM_PAYLOAD_BLOCKS` 8 | 1,040 | 8,320 |
| largest payload blocks | `HELD_LARGE_PAYLOAD_BLOCKS` 4 | 4,176 (4,096 + a key of 64 + a head of 16) | 16,704 |
| the kinds' pools (samples 5, replies 3, queries 3, configs 2, encodings 2, writers 2, hellos 1) | | | 3,300 by difference |

The session's image, by the limits that size it (read in step M1 of section 6 row by row; these are
the parts a limit states alone):

| part | limit | bytes |
|---|---|---:|
| receive buffers | `RX_POOL_BUFFERS` 2 (pico preset) x the batch 2,048 | 4,096 |
| reassembly buffers | 2 x `PICO_FRAG_MAX_BYTES` 4,096, one a reliability (D1.10's form) | 8,192 |
| send buffer | the batch | 2,048 |
| delivery lane | `DELIVERY_LANE_BYTES` 4,180, and its 8 event slots | 4,180 + slots |
| the rest: state, tables, key arena (1,024), engine | | about 9,000 |

**Arm P** asks 14,232 B in its open, some of it let go before the workload (two of the three
1,450-byte write buffers and two of the three 2,048-byte read buffers the handshake used); what
stays is the session (`z_open`'s 3,056), one read buffer (2,048), one write buffer (1,450), the
transport (124) and the declarations' small blocks (1.0 to 1.6 KB). Then each received sample takes
and gives back four blocks (an 8-byte payload slice, an 8-byte count, the 16-byte trigger and the
32-byte vector of the subscriptions to call), 64 B: the peak is 8,216 to 11,048 B. Its demand is
paid in instructions instead: `sys_heap_alloc`, `sys_heap_free` and their free lists are about 1,800
instructions a round trip (section 4).

## 3. The stack

Static, from `scripts/lib/stack_frame_gate.py` over the W image (`target/mcu-speed/logs/stack-W-st.log`):
the chain under `z_open` is 5,976 B over 39 frames, its largest frames `lend_session` 3,040,
`z_open` 1,064, `place_link_session` 1,152 (in other chains), `send_to` 1,064. The chain under
`zp_spin_once` is 4,816 B. Measured high-water marks (run `20261209T140626`, sub 8 B):

| thread | W st | P st | W mt | P mt |
|---|---:|---:|---:|---:|
| main | 5,096 | 3,128 | 5,112 | 3,184 |
| the library's reader | | | 3,232 (`wz-os`) | 1,420 |
| the kernel's (rx, mgmt, workq, idle) | 1,136 | 952 | 1,136 | 968 |

The `MCU-SPEED STAGE` lines (commit `a16d4a3346`, run `20261209T144838`, one repetition of put, sub and
rtt at 8 B) say where each mark is set. Main's is set by the open in both arms: W's main reads
5,096 to 5,112 B right after `z_open` returns and no more at the cell's end, P's 3,128 to 3,184 B
the same. So of the single-threaded difference (about 2,150 B), about 1,950 B is the open's chain
and the rest the kernel's threads (about 180 B). In the multi-threaded arm the library's reader
adds the other half: W's `wz-os` thread is at about 80 B after the open and 3,256 B at the end, P's
reader 1,420 B: its mark is the workload's receive path.

## 4. The instructions

Read with `mcu_profile.py read` and `compare` over `--trace exec` runs (`20261209T143929` for put and rtt,
`20261209T144421` for sub at 20 samples a second; the cells at 200 a second dropped frames in the
guest and are not read). Per operation, the window's instructions, idle loop included:

| owner | st put W | st put P | st rtt W | st rtt P | st sub W | st sub P |
|---|---:|---:|---:|---:|---:|---:|
| wz crates (all) | 3,546 | | 8,600 | | 4,915 | |
| zenoh-pico | | 1,157 | | 3,290 | | 1,924 |
| zephyr-lib (the heap, net_buf, POSIX) | 248 | 593 | 711 | 2,407 | 463 | 1,703 |
| memcpy and the rest of zephyr-other | 397 | 231 | 1,603 | 875 | 1,151 | 537 |
| network stack, drivers, kernel, libc | 6,581 | 6,598 | 15,999 | 16,153 | 10,021 | 9,800 |
| all | 10,790 | 8,596 | 27,298 | 22,832 | 16,677 | 14,172 |

The kernel, the network stack and the driver cost the same in both arms to within 1 %. The whole
difference is the library's own work: wz's crates against zenoh-pico and its heap. W's put passes
twelve layers of 60 to 310 instructions each (`publisher_write`, `enter`, `decide_put`, `put_legs`,
`put_on_links`, `send_on_links`, `send_as`, `dispatch_network_message_in`, `write`, `write_wire`,
`send_batch`, `tx_slot_send`) where zenoh-pico's passes six
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_write(`). W copies more (memcpy 1,564 against 865 a
round trip) and still divides 64-bit numbers on the receive (`__udivmoddi4` and
`u64_div_rem`, about 105 a round trip). These are the send path's lane's and the receive design's
(`docs/design/receive-one-reader.md`) to take; this note hands them the tables and the tool.

## 5. The structure

### 5.1 The principle: every reserved byte derived from a bound something holds

The ship form keeps no heap after the open (`docs/c-abi-architecture.md` P3, the owner's decision of
2026-11-21, shipped 2026-12-01): what a node holds is reserved at its first object and its open, and
a take past it is a refusal returned at the call. zenoh-pico holds what it uses and asks the heap
for each piece as it comes (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`, `vendor/zenoh-pico/src/session/subscription.c` @
`*sub_infos = _z_subscription_rc_svec_make(_Z_SUBINFOS_VEC_SIZE);`). A static reservation can never
be below what is held at its worst moment; it can be exactly that. The textbook form of a no-heap
system (MISRA's dynamic-memory rule, the bounded pools of an RTOS) sizes each pool as the bound of
what can be in it at once, and states each bound once, where the thing that holds it is configured.

The reservation of arm W is not that today. Its terms are counts stated apart from what holds them:

- **Payload blocks** are three classes of fixed sizes and stated counts (33,216 B), not derived
  from the objects that hold payload bytes (kept samples, held replies and queries, the bytes a
  program builds) and their bounds. An 8-byte payload takes a 64-byte block, and a 64-byte one a
  1,040-byte block (the 16-byte head pushes it out of the small class).
- **The held values** (`HELD_SESSIONS` 2, `HELD_SAMPLES` 5, ...) are the pico preset's ("what zenoh-pico's
  own examples and API tests hold at once"), while this program opens one session, keeps no
  sample past its callback and holds at most one payload it built, of at most 1,024 bytes.
- **Receive buffers** are `RX_POOL_BUFFERS` 2, whose preset reason is a stream peer's partial batch;
  a datagram link never holds a partial batch, so a session of datagram links holds one buffer a
  link being read (zenoh-pico's UDP transport holds one:
  `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `ztu->_common._zbuf = _z_zbuf_make(zbuf_size);`).

The target: the region and the session image are each the sum, over the things that can be held
at once, of their count times their bound, every count and bound read from the configuration that
already states it, nothing counted twice and nothing rounded to a class. The no-heap decision is
kept whole: the sums are computed when the region and the open are planned, both reserved in one
block as today, and nothing is taken after the open; what changes is where each term comes from.

### 5.2 The heap

- **H1. Receive buffers derived from the links' kind.** The plan counts a receive buffer for each
  link being read, and a second only for a link that can hold part of a batch (a stream).
  `RX_POOL_BUFFERS` stays the ceiling a configuration may state. Arm W: 4,096 to 2,048 B, to be
  read in its run.
- **H2. Payload bytes in one store sized by its holders.** The three classes and their counts go;
  the region holds one payload store whose bytes are the sum over the holders: kept samples times
  the largest message a session delivers, held replies and queries times their bounds
  (`MAX_REPLY_PAYLOAD_BYTES`, the query's), and the bytes a program builds stated once as bytes. Inside
  it, a bounded exact-fit allocator (two-level segregated fit: constant time, a stated worst-case
  fragmentation, no heap) gives each payload its bytes and a head. A program that states what it
  holds then reserves what it holds. This changes the limits a program states (three counts become
  derived; one byte count is new), which is the coordinator's and the owner's to rule before code.
- **H3. The image states its program's held values.** `arm_w.conf` already states the session limits
  as "the numbers of this one program"; its held values are the preset's. Under H2's derivation the
  image states what the program holds: one session, no kept sample, reply, query or hello, one
  config, and the bytes of the largest payload it puts. This is a reading of the owner's ruling of
  2026-12-01 ("an MCU image states its size in its own Kconfig") and is asked, not assumed.
- **H4. The delivery lane** (4,180 B and its slots): delivery from the receive buffer where the
  message lies, as zenoh-pico hands its callbacks the batch it read, is
  `docs/design/receive-one-reader.md`'s direct delivery (D1.3, D1.11); not this note's.

### 5.3 The stack

- **S1. The open builds in place.** Main's mark is the open's (section 3). The open's chain holds
  `z_open` 1,064 B and `lend_session` 3,040 B: values the open makes in its frame and then writes into
  the session's image. `lend_session` already writes the engine's fields where they stay
  (`addr_of_mut!(...).write(...)`); the target is that every part it lends is made there, through a
  place handed down (the `Vacant` place the arena already lends), never as a local that is moved.
  The frame of each body on the chain is read before and after (`stack_frame_gate.py`'s chain), and
  the step is kept only if main's STAGE mark at the open goes down.
- **S2. The reader's mark** (3,256 B against 1,420 in the multi-threaded arm) is the receive path's
  chain, the same bodies section 4 hands to the receive design; read with the chain under the read
  task's entry once S1 is in.

## 6. Steps, each one commit, each measured against section 1's base

| step | change | measured by | reverted when |
|---|---|---|---|
| M1 | an ignored test of `wz-capi-coop` that prints the session arena's rows under arm W's limits, so section 2's last table is read row by row | the test's output | |
| H1 | receive buffers derived from the links' kind | `heap_peak_bytes` of every cell | not lower |
| S1 | the open's parts made where they stay, not in its frame | the STAGE line's `main_stack` at the open, `stack_bytes` | not lower |
| H2 | after the ruling: one payload store sized by its holders | `heap_peak_bytes`, and the pico API tests' pass | not lower, or a test refused |
| H3 | after the ruling: arm W's held values its program's | `heap_peak_bytes` | |

## 7. Asked of the coordinator

1. H2 and H3 change what a program states; rule them, or name who does.
2. The put path (section 4) goes to the send path's lane and the receive to D1's; confirm this lane
   keeps the tool and the heap and stack steps only.
