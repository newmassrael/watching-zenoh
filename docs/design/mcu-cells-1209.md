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
| receive buffers | one a link (`crates/wz-capi-coop/src/arena.rs` @ `const fn receive_buffers`) x the batch 2,048 | 2,048 |
| reassembly buffers | `REASSEMBLY_CHAINS` 3 (no value of the pico preset, the default) x `PICO_FRAG_MAX_BYTES` 4,096 | 12,288 |
| send buffer | `LINK_TX_SLOTS` 1 x the batch | 2,048 |
| the rest: state, tables, key arena (1,024), engine | | about 11,000, by difference |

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

The question for each term of arm W's reservation is then whether it is the bound of what can be in
it at once, read from the value that states it, or a count stated apart from what holds it. The held
values of the pico preset (`HELD_SESSIONS`, `HELD_SAMPLES`, the payload blocks, ...) are its contract,
what a program may hold at once (the coordinator's ruling of 2026-12-09, on the owner's delegation):
they stay inputs, and only the bytes reserved for them are in question. Section 5.2 reads each term.

The target: the region and the session image are each the sum, over the things that can be held
at once, of their count times their bound, every count and bound read from the configuration that
already states it, nothing counted twice and nothing rounded to a class. The no-heap decision is
kept whole: the sums are computed when the region and the open are planned, both reserved in one
block as today, and nothing is taken after the open; what changes is where each term comes from.

### 5.2 The heap

Each term of section 2 was read against the principle; two of the three structures this note first
proposed derive nothing, and are recorded here so they are not proposed again.

- **The receive buffers are already derived** (withdrawn). The plan lends a session that dials one
  receive buffer a link, and a pool of at most `RX_POOL_BUFFERS` and no more than the links only to a
  build that listens (`crates/wz-capi-coop/src/arena.rs` @ `const fn receive_buffers`): arm W holds
  2,048 B, as zenoh-pico's transport holds its one read buffer.
- **The payload pools are already the promise's worst case** (rejected). The preset's held values
  are its contract: what a program may hold at once. The three pools promise each its own count of
  blocks, each block the bound of its class: `HELD_SMALL_PAYLOAD_BLOCKS` payloads of up to 48 bytes,
  `HELD_MEDIUM_PAYLOAD_BLOCKS` of up to 1,024 and `HELD_LARGE_PAYLOAD_BLOCKS` of up to the largest
  message, a 16-byte head each. A store derived from those counts and bounds, every holder at its
  bound at once, is 128 x 64 + 8 x 1,040 + 4 x 4,176 = 33,216 B: what the three pools reserve
  now. An exact-fit store (two-level segregated fit) holding the same promise adds its heads and its
  bound of fragmentation to that sum and never takes from it. A smaller store is right only under a
  joint bound, one budget of bytes the three classes are held under together, and none exists: a
  payload's bytes are taken by the program's own calls (`z_bytes_copy_from_buf`,
  `z_string_copy_from_str`, ...) through `crates/wz-capi-pico/src/bytes.rs` @ `fn take_block(bytes: usize)`,
  each against its class's free list and no shared count; `APP_LINK_QUEUE_BYTES` bounds the bytes a
  link holds unread, not what a program keeps; and a received payload is lent from the receive
  buffer it arrived in (`RECEIVE` in `bytes.rs`), not from these pools. A program that copies 128
  short payloads, 8 of 1,024 bytes and 4 of 4,096 and keeps them all is within the promise and fills
  every pool. The region shrinks only when the held values do, which is the owner's to decide and not
  this lane's.
- **No delivery lane; the third chain is derived from what claims the pool (H5).** No delivery
  lane is in arm W's image: `DeliveryLane` is read only by the tokio host's and the C ABI's
  offload, no row of the cooperative engine's arena is sized by a `DELIVERY_LANE_*` limit, and the
  image names none of its symbols (the 4,180 read earlier was the absolute symbol
  `CONFIG_WZ_LIMIT_DELIVERY_LANE_BYTES`). The engine already delivers directly
  (`receive-one-reader.md` 8.6: a hand makes the calls a record pinned before it returns), and a
  rejoined message's buffer goes back when its walk ends (`EventSink::end_rejoined`'s default,
  which no sink overrides). The pool of chain buffers was laid at the stated `REASSEMBLY_CHAINS`,
  3, whose third buffer is the Router's: it frees its slot for a message it hands kept, so a chain
  that starts meanwhile needs one more. Arm W holds no Router (`reassembly-router` off): a link
  rejoins in its own buffers, one a reliability, and hands the message in that buffer, so no chain
  of a one-link session can take a third, as zenoh-pico holds one buffer a reliability
  (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`).
  Each claimant now declares the most it holds at once (`ChainClaims`: a link's own buffers 2, a
  Router its slots and the kept message, a group's member rows 2 each, `None` for a table that
  grows), and the arena lays the stated count up to their sum over the session's links and
  groups, as it lays no receive buffer past the links. What stays, 8,192 B, is the price of
  reserving at the open what zenoh-pico allocates at a first fragment, the no-heap-after-open
  contract, which is the owner's.

### 5.3 The stack

- **S1. The open builds in place.** Main's mark is the open's (section 3). The open's chain holds
  `z_open` 1,064 B and `lend_session` 3,040 B: values the open makes in its frame and then writes into
  the session's image. `lend_session` already writes the engine's fields where they stay
  (`addr_of_mut!(...).write(...)`); the target is that every part it lends is made there, through a
  place handed down (the `Vacant` place the arena already lends), never as a local that is moved.
  The frame of each body on the chain is read before and after (`stack_frame_gate.py`'s chain), and
  the step is kept only if main's STAGE mark at the open goes down.
- **S2. The reader's mark** (3,256 B against 1,420 in the multi-threaded arm) is the receive path's
  chain. Read frame by frame from the W image after S1 (`push`, `stmdb`, `vpush` and `sub sp`
  of each body on the chain under the read task's entry, a Push of 8 B handed to one subscriber):

  | body | W frame | P body | P frame |
  |---|---:|---|---:|
  | the read task, `pump`, `face_pass`, `row_turn` | 48 + 136 + 8 + 168 | `_zp_unicast_read_task_fn` | 112 |
  | the link's session, `receive`, `dispatch_datagram` | 128 + 120 + 240 | `_z_unicast_process_messages` | 176 |
  | `walk_lent`, `walk_records` | 152 + 56 | `_z_unicast_handle_transport_message` | 272 |
  | `lend_next`, `lend_slot`, the walk's closure, `record` | 544 + 28 + 44 + 80 | `_z_handle_network_message` | 40 |
  | `hand_lent_push_held`, `pin_and_call` | 568 + 112 | `_z_trigger_push` | 80 |
  | `call_pinned`, `InCallback::run` | 600 + 28 | `_z_trigger_subscriptions_impl` | 408 |
  | sum | 3,060 | | 1,088 |

  The sums match the marks (3,176 to 3,400 and 1,076 to 1,420 with the program's callback). Three
  bodies hold 1,712 B, and each is one body for every kind it hands, so its frame holds the
  largest kind's locals whatever kind it hands:
  - `lend_next` lays each kind's view in one place of its frame (its own comment says so): the
    disassembly writes a Request's view up to 512 B, a Push's up to 280 B, a Declare's to 56 B.
  - `hand_lent_push_held` holds the owned projection (`Option<Sample>`, made only for a Push the
    lent form does not represent), the key row and the room beside the lent sample.
  - `call_pinned` is the one hand-out of samples, tokens, queries and verdicts, each arm's call
    inlined (`run_queryable`'s query, `tell_token`).
  zenoh-pico decodes into one union too (`_z_network_message_t`, in
  `_z_unicast_handle_transport_message`'s 272 B), but hands a Push through `_z_trigger_push`, whose
  frame is a Push's alone (`vendor/zenoh-pico/src/session/push.c` @ `if (push->_body._is_put) {`).
  The target: a body on the receive chain holds the locals of the kind it hands and no other: each
  kind's read and hand-out out of line in its own body, the shared walk (`lend_slot`, the pin, the
  calls' loop) generic over the kind, and the rare form (the owned projection) in a body of its
  own that the lent path does not enter. The sizes each step moves are read with
  `-Zprint-type-sizes` of the W image before the step is written.

## 6. Steps, each one commit, each measured against section 1's base

| step | change | measured by | reverted when |
|---|---|---|---|
| S1 | the open's parts made where they stay, not in its frame | the STAGE line's `main_stack` at the open, `stack_bytes` | not lower |
| M1 | an ignored test of `wz-capi-coop` that prints the session arena's rows under arm W's limits, so the about 7,000 B of section 2's last table are read row by row | the test's output | |
| S2a | `lend_next`: each kind's view in its own out-of-line body | `stack_bytes` of the sub cells, the reader's mark | not lower |
| S2b | `hand_lent_push_held`: the owned projection in a body the lent path does not enter | the same | not lower |
| S2c | `call_pinned`: each kind's hand in its own body, the calls' loop shared | the same | not lower |
| H4 | the lookup's place laid only for a shape whose dial role looks its node up; a scouting pico build lays that shape as a region of its own | `heap_peak_bytes`, the images' text | heap not lower, or text grown past the heap given back |
| H5 | the pool of chain buffers sized by what its claimants hold at once | `heap_peak_bytes` | not lower |

H4, read against `83b62fa217` (three repetitions each): `heap_peak_bytes` 1,216 B lower in every
W cell (st 64,208 to 62,992, mt 64,752 to 63,536); text 324 B more in the st image and 344 B in
the mt one (the second region); `stack_bytes` within the runs' spread (st put 6,224 to 6,248, as
6,240 and 6,224 were read for one tree before). Kept.

The receive buffers and the payload pools take no step here (section 5.2).

## 7. Settled with the coordinator, 2026-12-09

1. The preset's held values are its contract and stay; only reserved bytes derived from them may
   change, with a test that the derived store holds the promise's worst case and fails one byte
   short. Section 5.2 found no term where that derivation is smaller than today's.
2. The put path and the receive path's instructions (section 4) are the send path's lane's and the
   receive design's; this lane keeps the tool, the heap reading and the stack steps.
3. The delivery lane is not in the image and its 4,180 B were misread (section 5.2); the third
   chain is this lane's, sized by what the pool's claimants declare (H5), not by a branch of each
   form.
