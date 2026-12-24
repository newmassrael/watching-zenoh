# MCU receive and the kit's pico C ABI images at zenoh-pico's instructions, RAM and stack

Status: design, 2026-12-10.

Read on `6e0274026f`. It designs the two MCU cells no design covered (the
closure analysis of 2026-11-30, its section 7): the instructions per received sample of the MCU speed
matrix, and the RAM and reserved stack of the kit's queryable image. It reads beside
`docs/design/mcu-parity.md`, `docs/coop-mcu-stack.md`,
`docs/c-abi-no-heap-pools.md` section 9 and `docs/design/rx-sample-cost.md`. Every instruction figure that is not a committed reading is an estimate from the shape of
the code, marked "est.", and section 5 names the readings that replace them.

## 0. What the two cells are

| cell | committed reading | what it measures |
|---|---|---|
| `mps2-an385/{st,mt}/sub/{8,64,1024}/instr_per_sample` | ratchets 2.446, 2.429, 2.226 (st) and 2.321, 2.313, 2.201 (mt), runs of 2026-11-22, stale (`deploy/pico_perf_ceiling_mcu.json`) | busy instructions of every thread but idle over a 2 s window, per sample delivered; absolute 8.6k (P) against 21k (W) at 8 B and 12.8k against 28.5k at 1,024 B (`docs/design/rx-sample-cost.md`) |
| kit `ram` 1.2885, `stack_reserved` 1.4812 | run `20261031T063515` (`deploy/upstream_parity.json`) | the rows of `zephyr-pico-queryable` against `zephyr-pico-queryable-st` |

**The kit row is not a cell of wz.** Its image is `zephyr-pico-queryable`: zenoh-pico's own
multi-threaded arm, measured against zenoh-pico's single-threaded arm (148,580 against 115,316 bytes of
static RAM, 25,216 against 17,024 of reserved stack). D6 says the same: those rows are zenoh-pico's two
arms against each other (`docs/design/mcu-parity.md` section 1.2). In the same run the wz clients win
both cells (ram 0.9213 and 0.9428, stack_reserved 0.782).

The wz cells the brief means are those of wz's pico C ABI under the same program,
`zephyr-wz-pico-queryable` and `-st` (`deploy/zephyr-capi-pico`). Their fourteen cells have never
been read (`docs/design/mcu-parity.md` section 1.5). By their configuration they lose:

- **stack_reserved, st.** The main stack is 16,384 bytes where the reference's is 8,192
  (`deploy/zephyr-capi-pico/prj.conf` @ `CONFIG_MAIN_STACK_SIZE=16384`). With the kernel's other
  threads as in the reference (17,024 - 8,192 = 8,832), the image reserves 25,216: 1.4812, the same
  figure as zenoh-pico's multi-threaded arm by coincidence.
- **ram, st.** The kernel heap pool is 196,608 bytes where the reference's is 13,312
  (`deploy/zephyr-capi-pico/prj.conf` @ `CONFIG_HEAP_MEM_POOL_SIZE=196608`). Est.: 115,316 - 13,312 -
  8,192 + 196,608 + 16,384 = 306,804 bytes before the libraries' own statics differ, about 2.66.
- **mt** adds the read task's stack, 16,384 (`overlays/multi_thread.conf` and
  `CONFIG_WZ_OS_THREAD_STACK_SIZE=16384`).

Section 4 designs those cells to 1.0 or under. Section 1 to 3 design the receive.

## 1. The receive of one sample, layer by layer

The speed program's `sub` workload (`deploy/zephyr-mcu-speed/src/main.c`) declares one background
subscriber and, in the single-threaded arm, calls `zp_spin_once` in a loop with no sleep; in the
multi-threaded arm it sleeps a millisecond a loop and the library's read task receives. The pacer offers
1,000 samples a second at 8 and 64 bytes, so each sample arrives in a datagram of its own: a cost per
datagram is a cost per sample. The busy count includes Zephyr's network stack, which both arms share.

### 1.1 zenoh-pico, single-threaded

At the pin, `zp_spin_once` runs one task of the session's executor, and the client's read task reads one
datagram and handles it. The `zp_read` chain the brief names (`_z_unicast_recv_t_msg`) is the
`single_read` arm of the deprecated `zp_read`
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_RETURN_IF_ERR(_z_unicast_recv_t_msg(ztu, &t_msg));`);
the program's path is:

1. `vendor/zenoh-pico/src/api/api.c` @ `return _z_runtime_spin_once((_z_runtime_t *)&_Z_RC_IN_VAL(zs)->_runtime);`
   then `vendor/zenoh-pico/src/runtime/executor.c` @ `_z_fut_fn_result_t fn_result = fut_data->_fut._fut_fn(fut_data->_fut._fut_arg, executor);`:
   the next ready task popped, run, pushed back.
2. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (!_z_unicast_client_read(ztu, curr_peer, &to_read)) {`:
   one `recvfrom` that waits, bounded by the socket's `SO_RCVTIMEO`
   (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @ `setsockopt(sock->_fd, SOL_SOCKET, SO_RCVTIMEO, (char *)&tv, sizeof(tv))`).
   The wait is the read: the datagram crosses the socket layer once.
3. `read.c` @ `peer->common._received = true;`: the lease is told by one store; no clock is read.
4. `read.c` @ `z_result_t ret = _z_transport_message_decode(&t_msg, &zbuf);`: the frame head; its payload
   stays a view of the receive buffer.
5. `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `_Z_RETURN_IF_ERR(_z_network_message_decode(&curr_nmsg, msg->_payload, &arcs, (uintptr_t)&peer->common));`:
   the SN checked, each network message decoded once with every extension, the payload an arc slice of
   the buffer.
6. `vendor/zenoh-pico/src/session/rx.c` @ `ret = _z_trigger_push(zn, &msg->_body._push, msg->_reliability, peer);`:
   one switch on the tag.
7. `vendor/zenoh-pico/src/session/subscription.c` @ `_Z_RETURN_IF_ERR(_z_get_keyexpr_from_wireexpr(zn, &out->ke, wireexpr, peer, true));`:
   the key aliased when literal, else composed on the heap
   (`vendor/zenoh-pico/src/session/resource.c` @ `return _z_string_concat(&ret->_keyexpr, &ke_prefix._keyexpr, &expr->_suffix, NULL, 0);`);
   the subscriptions walked into a vector on the heap; the lock is nothing in this arm.
8. `subscription.c` @ `sub_info->_callback(&sample, sub_info->_arg);`: the callback on the decoded bytes;
   the sample, the key and the vector freed after it.

### 1.2 wz, single-threaded (arm W: `os-zephyr`, no `threads`)

1. `crates/wz-capi-pico/src/session.rs` @ `crate::ffi::guard_val(|| session_handle(zs).is_some_and(|handle| handle.drive.spin_once()))`
   to `crates/wz-capi-coop/src/engine.rs` @ `self.read(false).is_ok()` and the read of a session that
   steps its faces itself, `crates/wz-capi-coop/src/engine/direct.rs` @ `pub(super) fn read_faces(&self, task: bool, most_ms: u32) -> Result<(), SessionClosed> {`.
   The session's lock is a flag in this form (`crates/wz-capi-coop/src/form.rs` @ `pub(crate) type CoopForm = OneThread;`).
2. The wait, gathered under the session: `direct.rs` @ `fn link_wait(` and
   `engine.rs` @ `fn idle_wait(&mut self, most_ms: u32) -> IdleWait {` (the next get's deadline, each
   face's replay turn, the tickers, the link's due, the clock read when one is due), then one `poll`
   over the session's sockets with that bound
   (`crates/wz-runtime-zephyr/src/fd.rs` @ `let answered = unsafe { poll(fds.as_mut_ptr(), nfds, timeout) } >= 0;`).
3. The look under the session: `direct.rs` @ `fn life_turn(`: the closed facts, the wait handed back,
   `core.now_us()` and `session_time.ms_at`, the link's input, the chains' and the ledger's dues, the
   jobs' due, the tokens a loss retracts. Every read makes it, a datagram or not.
4. The pump: `direct.rs` @ `fn step_pump(` and `fn take_held_input`: the pump's own due, the Router
   lent, the link's input taken. The receive is `crates/wz-runtime-coop/src/udp_link.rs` @
   `let Some((len, from)) = self.socket.try_recv(buf)? else {`, which on Zephyr asks `poll` again with
   no timeout before it reads
   (`crates/wz-runtime-zephyr/src/net.rs` @ `let ready = unsafe { poll(&mut pfd, 1, 0) };`): the
   session's wait in step 2 never sets the socket's `readable` mark, so every datagram crosses the
   socket layer three times (the waiting `poll`, the `poll` of no time, the `recvfrom`), where
   zenoh-pico's crosses it once.
5. The frame and its records walked where they lie (`frame_in_place`, `walk_records_in_place`), each
   record handed by its kind: `direct.rs` @ `self.engine.hand_lent_push(self.records.face, &record);`.
6. The Push: `crates/wz-capi-coop/src/engine/pinned.rs` @ `let push = hand.lend_push(face, record, &mut room);`
   (the face's set looked up, the key resolved, the Push's view read again for its fields), the payload's
   cell, the peer's class, `PinnedFanOut::new`, then
   `pinned.rs` @ `let reached = self.hand_row_by_row(held, &sample, &mut fan);`: every subscriber the
   key reaches pinned under the flag, the flag let go, each call made (`call.hand_pinned(sample);`) and
   ended. No lane and no copy: the callback runs from the read on the datagram's bytes.
7. After the walk: the run's drains, the link asked for more input, `direct.rs` @ `self.deliver();`,
   the wait handed back, the due tickers.

### 1.3 wz, multi-threaded

`crates/wz-capi-coop/build.rs` @ `let round = threads && !value_locks;`, where value locks need a host lock and
64-bit atomics (`build.rs` @ `host_lock && has("8") && has("64")`). Arm W's `mt` image is
`os-zephyr` on `thumbv7m-none-eabi`: no host lock and no 64-bit atomics, so it is the round form. Its
read task steps the faces as tasks of one executor set, writes each sample's record in the round and
hands it out after the step (`round.rs`, `DELIVERY_LANE_EVENTS` rows), and takes the kernel's mutex at
every hold of the session. The host's direct read (`docs/c-abi-architecture.md` section 8) never reached
this image.

### 1.4 The layers, priced

Est. instructions per sample, Cortex-M3, st, 8 B, one subscriber, a datagram a sample. The network stack
row is the same work in both arms; every other row is read from the source. A k_mutex pair through the
port is about 150 to 250 (mt only), a Zephyr heap allocation and free about 250 to 400, a `zsock_poll` of
one descriptor about 500 to 1,200 (the prepare and update calls, `k_poll`), a `recvfrom` about 400 to 700
before its copy.

| # | layer | zenoh-pico (est.) | wz now (est.) | where wz's extra is |
|---|---|---:|---:|---|
| 0 | driver, IP, UDP, the socket's queue, the wake of the waiting thread | 4,000 to 5,000 | same | none |
| 1 | the socket calls | 400 to 700 (one `recvfrom`) | 1,400 to 2,700 | two `poll`s more (1.2 step 2 and 4) |
| 2 | the call's entry and the wait's bound | 200 to 400 (executor pop, task state, buffer compaction) | 400 to 800 | `link_wait`, `idle_wait`'s gather, the read slot's try, the program's guard |
| 3 | the look | 0 (one store) | 500 to 1,000 | `life_turn` on every read: clock, 64-bit divisions by 1,000 on a core with no 64-bit divide, the ledger's and jobs' dues |
| 4 | the pump | 100 | 300 to 600 | the pump's due, the Router's lend, `tell_facts`, `pay_site`, the binding's admission |
| 5 | frame head and SN | 150 to 250 | 150 to 300 | none in shape |
| 6 | the record's decode | 700 to 900 | 500 to 900 | the extension chain judged as it is walked (`ext_admit`) |
| 7 | key, match, pin | 800 to 1,500 (two heap pairs) | 900 to 1,600 | `lend_in_place` reads the Push's fields a second time; `payload_cell`, `PinnedFanOut` |
| 8 | the call | 100 to 300 (sample cleared, vector freed) | 300 to 600 | `hand_pinned`'s reverse and pop, the latch, `SubscriberCall`, the marshal |
| 9 | after the record | 100 | 200 to 400 | the drains' word, `holds_input`, `deliver`, the hand-back, the tickers' due |
| | **sum** | **6,550 to 9,250** (8,600 measured, stale) | **8,650 to 13,900** | **1.32 to 1.50 est., each end against the same end** |

The reading of 2026-11-22 (21k) predates the receive's lane removal, the lock words, the marshal's views
and the direct read on this form (`docs/design/rx-sample-cost.md` items 1 to 12); the table prices the tree of
`6e0274026f`, so the ratio the batch reads should fall from 2.4 to about that range. Rows 1 and 3 are
specific to the MCU: the host's receive is 0.79 of zenoh-pico's (`docs/size/readings/closure.md`,
nostd form), because a host's `poll` and 64-bit division are cheap where Zephyr's and the Cortex-M3's are
not.

## 2. The target

One receive, the shape zenoh-pico's is, with nothing it does past it:

1. **The wait is the read.** On a read that waits on one face's socket alone (the dial role's face, no
   listener, no group: every pico preset image), the read's wait is the link's own `recvfrom` bounded
   by `SO_RCVTIMEO`, the datagram taken in the same call; `UdpDriver::wait_for_datagram` does this
   already for the slot profile (`udp_link.rs` @ `match self.socket.recv_waiting(bytes) {`). The timeout is
   set again only when the wait's bound changes. A read over several sockets keeps the one `poll`, and
   its receive after it is one `recvfrom` that does not wait.
2. **One decode in place.** The frame and its records are walked once where they lie; the reader's one
   walk of each extension chain marks the entries the hand reads (L3 H2 and H2b), so the Push's fields
   are slices of the view and no chain is walked twice.
3. **No staging.** A sample is never written anywhere before its callback: the read pins the subscribers
   its key reaches and calls them on the datagram's bytes (single-threaded already; the multi-threaded
   form too after R7).
4. **The callback from the read, with no queue.** On the single-threaded preset the read makes the calls
   itself, in the table's order, and the owed list (L3 D1) holds only what a callback left owed.
5. **No look when nothing is due.** The face row folds the life's and the pump's due times into one
   (U1 3.2, `due_us`); a read that brings a datagram before that time tells the lease by one store, as
   zenoh-pico's `_received` does, and makes no look.

Per-layer budget after the steps (est., st, 8 B):

| # | layer | target | how |
|---|---|---:|---|
| 1 | socket calls | 400 to 700 | R1, R2: one `recvfrom` |
| 2 | entry and wait | 200 to 350 | R5: the wait's bound is the face row's due and the session's one due word |
| 3 | look | 0 to 50 | R5: a store when nothing is due; R8: no 64-bit division on the path |
| 4 | pump | 80 to 150 | R5 (U1 S1's `FaceRead::walk`) |
| 5 | frame head and SN | 150 to 250 | unchanged |
| 6 | decode | 400 to 700 | R4: the Push's reader printed in place, a one-byte ZInt inline |
| 7 | key, match, pin | 500 to 900 | R3: the fields off the marked view; no heap |
| 8 | call | 100 to 250 | R6: the pinned calls made in order with no reverse |
| 9 | after the record | 50 to 100 | R5, R6: one word read when nothing is owed |
| | **sum, past row 0** | **1,880 to 3,450** | zenoh-pico 2,550 to 4,250 est. |

Every row is at or under zenoh-pico's, so the whole is under it by structure: 5,900 to 8,450 against
6,550 to 9,250 est. At 1,024 bytes both arms pay the same per byte (the driver's and `recvfrom`'s copies;
wz copies nothing more), so the ratio follows the fixed part.

## 3. Steps

Each step is one commit that builds and keeps every test, and is read on arm W before the next lands.
"Expected" is the change of `instr_per_sample` at st, 8 B, from the step's own layers (est.).

| # | step | prerequisite | expected | crates | test, and what turns it red |
|---|---|---|---:|---|---|
| R1 | **One pass for a receive that does not wait.** Zephyr's `try_recv` is one `recvfrom` asked not to wait (`MSG_DONTWAIT`), its "nothing queued" read off `errno` by the board's `wz_net_recv_timed_out`, as the POSIX runtime's is; the `poll` of no time and the `readable` mark go | none | -500 to -1,200 | `wz-runtime-zephyr` (`net.rs`) | host: the outcome of a `recvfrom` return (`read_outcome`) is nothing for a quiet -1, a failure for any other -1, the datagram and its source otherwise (red if a quiet -1 reads as a failure or a failure as quiet); target: Layer Qzp's boot and the speed matrix's sub cells deliver |
| R2 | **The wait is the read.** A read that waits on one face's socket alone waits in the link's `recv_waiting`, the timeout re-armed only when the bound changes (`set_receive_timeout`), the datagram held for the walk that follows; a read over several keeps `poll` | U1 S1 (the pump's wait over face rows is where the choice lives) | -500 to -1,200 | `wz-runtime-coop` (`udp_link`, the link's wait), `wz-capi-coop` or S1's pump | a read of one face makes one socket call a datagram (a counting socket in `wz-runtime-coop`'s tests: red at two); a bound that does not change sets no timeout (red if every wait sets one); a face beside another waits by `poll` (red if one face's read starves the other) |
| R3 | **The Push's fields from the one walk.** `SubscriberPeer::lend_in_place` reads the attachment, the source and the timestamp off the entries the reader marked, as H2 does for the Response and H2b for the Request | L3 H2 and H2b (landed) and their Push arm | -150 to -400 | `wz-session-core` (`pubsub/in_place.rs`, the reader) | for every order of a Push's chain, the fields the view hands equal the owned decode's (red if an entry is read from a second walk that a test counts); an unknown mandatory extension is still refused |
| R4 | **The Push's reader printed in place.** The frame head, the frame and the Push are hot roots whose bodies are printed where they are read; the cursor's one-byte ZInt inline | codec-parity's hot roots (SCE ADR 0139, 0140; F1, F3) | -200 to -400 | `wz-session-core`, `out/wz-codecs` | the codec's corpus decodes equal before and after (red on any field); the instruction count is the speed matrix's |
| R5 | **One look a due.** The read's face row holds one due (U1 3.2); a read before it tells the lease by one store and steps the walk with no look, the session's dues read from one word; the look runs at the due | U1 S1 | -700 to -1,500 | `wz-session-core` (`SessionState::look`, `FaceRead::walk`), the pump | a read of a datagram before any due makes no look (a counter in the core's tests: red at one); the lease and the keep-alive fire at their due within one read of it (red if late); a get's deadline still ends it |
| R6 | **The calls made where they were pinned.** One owed list (L3 D1); the pinned calls made in the table's order with no reverse; `deliver` reads one word when nothing is owed | L3 D1 | -200 to -400 | `wz-capi-coop` (`pinned.rs`, `deliveries`) or the core | order and undeclare-during-call tests of `tests/direct_receive.rs` and `tests/closure_drops.rs` unchanged (red if a row is called out of order or dropped twice) |
| R7 | **The multi-threaded form reads directly on a 32-bit core.** The read task runs the one read body under the kernel's mutex (twin-driver B13); a value lock for a target with no 64-bit atomics (the kernel's mutex through the port, 64-bit counters through the image's critical section), so `wz_round` is never set for `os-zephyr`. Superseded by D6's ruling of 2026-12-03 (`docs/design/one-lock.md` section 4.1.1): an image's threads form is the one-lock form (`Confined<UnderCoreLock>`, the kernel's mutex made in place, no value locks), and D6.5b deletes `wz_round` | U1 S1 | mt: -1,500 to -2,500 | `wz-capi-coop` (`build.rs`, `form.rs`), `wz-runtime-coop` (`sync`) | the build of `os-zephyr,multi-thread` names no `wz_round` (a build-script test: red if the round comes back); the mt image links no round symbol (an `nm` check in Layer Qzp) |
| R8 | **No 64-bit division on the read's path.** Deadlines compared in the clock's own units; a conversion to milliseconds made once a look, not once a read | M2's reading naming the divisions; U1 S1 | -100 to -400 | `wz-session-core` (`session_time`), the pump | the deadlines' tests unchanged; an `nm` count of `__aeabi_uldivmod` call sites under the read's symbols (red if one is on it) |

Order: R1 now. R3 and R6 when L3 lands, R4 with codec-parity. R2, R5, R7 on U1 S1, then R8 after M2's
reading. Expected `instr_per_sample` at st, 8 B (est., from the 1.4 table, each step's delta taken at
the same end as the layers it prices): 8,650 to 13,900 today; after R1 8,150 to 12,700; after R3 and R4
7,800 to 11,900; after R6 7,600 to 11,500; after R2 7,100 to 10,300; after R5 6,400 to 8,800; after R8
6,300 to 8,400, against zenoh-pico's 6,550 to 9,250 est. (8,600 read on 2026-11-22). The reading of each
step, not this arithmetic, decides whether the next is enough; the bar is the reference's reading in the
same run.

## 4. The kit's pico C ABI images: RAM and reserved stack

### 4.1 What exceeds zenoh-pico's

| item | zenoh-pico st (`deploy/zephyr-pico-compare/prj.conf`) | wz st (`deploy/zephyr-capi-pico/prj.conf`) | basis of wz's |
|---|---:|---:|---|
| kernel heap pool (in `ram`) | 13,312 (peak 9,280 by the quarter-free rule) | 196,608 | a starting figure; never read |
| main stack (in `ram` and `stack_reserved`) | 8,192 (peak 2,888) | 16,384 | a starting figure; never read |
| read task stack, mt | its tasks' stacks: 8,192 more reserved in its mt arm | 16,384 (`CONFIG_WZ_OS_THREAD_STACK_SIZE`) | a starting figure |
| the libraries' `.data` and `.bss` | zenoh-pico's | wz's staticlib's | never compared; K0 reads it |

What the heap peak holds (`docs/c-abi-no-heap-pools.md` section 9.2, est.): the image states no limit of
its program, so its tables are the preset's: 100 subscribers, 100 queryables and 100 publishers
(`deploy/Kconfig.limits`: `WZ_LIMIT_MAX_SUBSCRIPTIONS`, `WZ_LIMIT_MAX_QUERYABLES` and
`WZ_LIMIT_MAX_PUBLISHERS` have no preset value), 306 declared keys, 101 pending declarations, keys of
256 bytes, the receive buffer and one transmit slot (4,096), two reassembly buffers (8,192), in the
multi-threaded arm the round's 64 records; the engine and its objects beside. Est. 34,000 to 60,000 bytes
against 9,280.

The frames that set the main thread's peak are those of `docs/coop-mcu-stack.md` after its findings,
plus the query's: the open's assembly (`z_open` 0.5 to 0.8 KB, `CoopEngine::assemble` 3 to 5 KB,
`PeerTables::init_in` 0.5 to 4.5 KB, est.: 5 to 11 KB, returned before the dial), the dial's (3.5 to 4.5
KB), and the read of a query with its reply under the program's callback (`read_faces`, `face_turn`, the
walk, `hand_lent` with `lend_record` inlined, `hand_query`, the callback, `z_query_reply` and the reply's
writer into the link's slot, never read). zenoh-pico's main thread peaks at 2,888 in the same program.

### 4.2 Target

- **Tables sized by the program.** The image states its program's limits, as the speed image does
  (`deploy/zephyr-mcu-speed/arm_w.conf`): two queryables, keys of at most 64 bytes, its config's two
  entries, replies of its two bodies, and what the router writes to one client.
- **Pool and stacks from readings.** Each is the reading by the quarter-free rule the reference's pool
  follows (`peak * 4 <= pool * 3`), in units of 1,024, never a starting figure.
- **Memory taken on use.** The zenoh-pico preset's library took its memory on use when this was
  written (`docs/size/steps/heap-native.md` 11.1, R1 to R4), and takes it at the open since
  `docs/size/steps/tables-at-open.md`. On use: a reassembly buffer at a chain's first
  fragment, a table at its first row (`docs/design/mcu-parity.md` step 6).
- **Turn-bounded frames.** The open is a walk over a constant plan and a turn's temporaries live in one
  arena (`docs/design/mcu-parity.md` steps 2 to 5); a frame over the image's cap fails the build.

### 4.3 Steps

| # | step | prerequisite | expected (st) | files |
|---|---|---|---|---|
| K0 | **First reading.** A compare run of the four images and, from each ELF, `.data` and `.bss` by object, so the libraries' statics are compared | the batch's prerequisites (`docs/design/mcu-parity.md` 4.1) and a lab day | the 14 cells read | none |
| K1 | **The program's limits.** `deploy/zephyr-capi-pico/prj.conf` states the queryable program's tables, keys, config, replies and the router's bounds, and the round's records for the mt arm | none | heap_peak 34,000-60,000 to 25,000-44,000 est.; ram and stack_reserved unchanged (configured) | `deploy/zephyr-capi-pico/prj.conf` |
| K2 | **Pool and stacks from the reading.** `CONFIG_HEAP_MEM_POOL_SIZE`, `CONFIG_MAIN_STACK_SIZE` and the read task's stack set by the quarter-free rule from K0 | K0 after K1 | ram 2.66 to 1.2-1.47; stack_reserved 1.48 to 1.16-1.46 | the same file, `overlays/multi_thread.conf` |
| K3 | **On use.** The pico C ABI images take `tables-on-use` (`docs/design/mcu-parity.md` step 6) | heap-parity's region allocator; heap-native R1b | heap_peak -8,000 to -12,000; ram 1.07-1.3 | `deploy/zephyr-capi-pico/rust/Cargo.toml` |
| K4 | **Turn-bounded frames and their row.** `docs/design/mcu-parity.md` steps 2 to 5, and a row of `scripts/lib/stack_frame_gate.py` for `zephyr-wz-pico-queryable-st` with the frame cap of its step 1 | U1 R1, U1 S1, mcu-parity step 1 | main peak 3,000-4,500, stack 4,096-6,144: stack_reserved 0.76-0.88 | `wz-capi-coop`, `scripts/lib/stack_frame_gate.py` |
| K5 | **No round in the mt arm** (R7), the read task's stack from its bound | U1 S1 | mt: the round's records go; read task 2.5-3.5 KB peak | as R7 |
| K6 | **The engine's objects at zenoh-pico's.** What the open takes outside the session's region (the engine, its planes, the registry's rows of the peer's declarations) taken on use as K3 takes the tables | K3 | heap_peak 7,000-9,500; ram 0.95-1.02 before the libraries' statics | `wz-capi-coop` |

After K4 the stack_reserved cell is a WIN at both ends. The ram cell reaches 1.0 only once the heap's
peak is at zenoh-pico's (K3, K6) and the libraries' statics are no larger than zenoh-pico's, which only
K0 can say. The mt arm is held against the reference's single-threaded arm (D6), so its read task's
stack is an addition the reference does not have: est. stack_reserved 0.96 to 1.15 after K4 and K5,
against 0.65 to 0.77 if it were held against zenoh-pico's own mt arm.

## 5. Measurements

### 5.1 The speed matrix (M0, M1)

M0, the first reading of the receive on this tree, after the batch's prerequisites
(`docs/design/mcu-parity.md` 4.1: arm W's `wz-capi-pico` lays out an arena for every shape, Layer Qzp):

```sh
bx -- bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 3 --sizes 8,64,1024
python3 scripts/host-bench/mcu_speed.py --gate <run>/mcu-speed.json --table deploy/pico_perf_ceiling_mcu.json
```

M1, the instructions of a sample net of the idle work, as the host's window harness takes them
(`docs/size/win-budget/ir-receive.md` section 1): the sub cells again at a quarter of the offer, and the
slope of the two.

```sh
bx -- bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 3 --sizes 8,64,1024 -- --workloads sub --offer-rate 250 --offer-bytes 32000
```

For each arm, threading arm and size, from each cell's console line
`MCU-SPEED RESULT workload=sub ... received=R ... busy_cycles=B hz=H` (the run's
`r<rep>-<arm>-<threads>-sub-<size>.console`): instructions I = B * 1e9 / H at shift 0; the sample's
cost is (I_full - I_quarter) / (R_full - R_quarter), the median over the repetitions, and the idle work
a second is what is left. The two arms' slopes compared are the receive alone; the idle work compared is
the wait and the timers alone.

### 5.2 The layers (M2)

The busy count does not say which layer an instruction is in. The emulator's TCG plugins do: a run of
one sub cell with `-plugin <dir>/libhotblocks.so` (QEMU's `contrib/plugins`, built for the host's QEMU
version) counts each translated block's executions, and each block's address is given to its function by
`arm-none-eabi-nm -n --defined-only` of the image. Prerequisite: `bx-provision <host>` (without
`--apply`) shows the host's QEMU built with plugins, or the contrib plugins are built for it; until then
M2 is not run and the 1.4 table stays an estimate. With it, the harness gains a `--plugin` option that
passes the plugin to one cell's QEMU and writes the attributed counts beside the console.

### 5.3 The kit (K0)

```sh
bash scripts/kit-lane.sh preflight --deep
bash scripts/kit-lane.sh compare --boots 24 zephyr-pico-queryable-st zephyr-pico-queryable zephyr-wz-pico-queryable-st zephyr-wz-pico-queryable
python3 scripts/lib/kit_compare.py --run <compare run dir> --ref zephyr-pico-queryable-st --format rows
arm-none-eabi-size -A <image build dir>/zephyr/zephyr.elf
arm-none-eabi-nm --size-sort -S -t d --defined-only <image build dir>/zephyr/zephyr.elf
```

The `nm` listing of the `.data` and `.bss` symbols of each pair, split by the object that defines them
(the staticlib's against zenoh-pico's), is the statics' comparison. The main thread's frames are read as
`docs/coop-mcu-stack.md` reads them, from the prologues of the image's functions.

## 6. What this note does not claim

- No figure in sections 1.4, 2, 3 or 4 was measured. The instruction prices of a `poll`, a `recvfrom`, a
  mutex pair and a heap pair on Zephyr are estimates from the shape of the calls; M2 replaces them.
- That the 2026-11-22 ratios hold on this tree: the receive changed after them (`docs/design/rx-sample-cost.md`).
- That the kit's pico C ABI images build or boot today: they have not been through a compare run.
- That K1's limits are enough for every exchange of the kit's workload: they hold what the program
  declares and what one router writes to one client, as `arm_w.conf` does for the speed program; a refusal
  past them is counted, and K0 reads the counts.
