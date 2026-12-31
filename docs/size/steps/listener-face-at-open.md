# A face a listener takes after the open: no allocation

Replacement `AO`: a structural replacement, the cell `heap` (sections 4.6 and 4.7 of
`docs/c-abi-no-heap-pools.md`), under the owner's ruling of 2026-12-19 that a session allocates
nothing after its open and that every byte it uses is sized by the build's counts and taken at the
open. Nothing here was built or measured when it was written: a wz byte figure is read off the
code, and the coordinator measures each step. Line numbers are of origin/main at 4d18f105836.

## 1. The cell

Two tests of `wz-capi-coop` hold a face accepted after the open to no allocation where the build
fixes a session's storage at its open (`SESSION_FIXED_STORAGE`, `c-library-form`):
`tests::listener_heap::a_face_accepted_after_the_open_takes_nothing_of_the_heap` (two tcp faces
in turn) and `tests::listener_heap::a_udp_face_accepted_after_the_open_takes_nothing_of_the_heap`
(one udp face). Both are red under `--all-features`, the one form that compiles
`c-library-form` beside `link-pipeline` (`LinkSupply::Pipeline`, `crates/wz-capi-coop/build.rs:845`)
and `tables-on-use` (`wz_on_use`). With the handshake's extension chain read where it lies
(`docs/size/steps/handshake-chain-in-place.md`), the coordinator's count of the blocks still taken
in the counted reads, read here to their lines:

| # | blocks | taken by | line | compiled by |
|---|-------:|----------|------|-------------|
| C1 | 128 | the receive pool a link keeps at Established: `RxRegion::kept`, one `Vec` and `buffers` zeroed blocks | `crates/wz-session-core/src/link/records.rs:806`, called by `StreamFlow::keep_pool` (`crates/wz-runtime-coop/src/stream_link.rs:3736`, from the receive at :3725 and `shape_rx_pool` at :4882) | `link-pipeline` |
| C2 | 6 | a lane's block, made at its first lend (`lazy`, the default, `crates/wz-session-core/src/link.rs:959`) or at the shape (`init`) | `heap_cells` in `TxLanes::lend` and `TxLanes::shape` (`crates/wz-session-core/src/link/lanes.rs:440`, :406) | `link-pipeline` |
| C3 | 6 | the lanes' book grown at Established: `fresh` and `made` | `TxLanes::shape` (`lanes.rs:393`-:401), reached through `TxRegion::shape` (`records.rs:175`) | `link-pipeline` |
| C4 | 6 | a link's buffers as it is taken: the boxed lanes and their book, and a receive buffer of one block | `PipelineBuffers::buffers_for` and `lending_buffers` (`crates/wz-runtime-coop/src/link_storage.rs:436`, :449): `TxRegion::lanes` (`records.rs:161`, `Box` of `TxLanes::new`, `lanes.rs:321`) and `RxRegion::kept(1, ..)` | `link-pipeline` |
| C5 | 4 | a face's row, made at its place's first face | `OnceRows::made` (`crates/wz-runtime-coop/src/once_rows.rs:250`, :395) through `OnUsePlaces` (`crates/wz-capi-coop/src/engine/registry.rs:1061`) | `wz_on_use` with `listen` or `group` |
| C6 | 1 | the face's place among the rooms a send waits on, made as its link is placed | `LinkRooms::make` (`crates/wz-capi-coop/src/engine.rs:5634`), called by `place_link_session` (`engine/direct.rs:15043`) | `wz_on_use` |
| C7 | 2 | a table's column at its first row | `on_use::take_rows` (`crates/wz-session-core/src/on_use.rs:88`) | `wz_on_use` |

The counts are of every seed the tests run. C1 is 32 blocks a tcp link: the default
`transport/link/rx/buffer_size`, 65,535 (`crates/wz-session-core/src/session_init_params.rs:340`),
over the test's negotiated batch (`LinkRxConf::pool_shape`, :346). C6 is read off the code (the
one allocation a `wz_on_use` build compiles under `place_link_session`) and is confirmed by the
first step's backtrace.

Two axes, two owners:

- C1 to C4 are the pipeline's link supply. Its blocks are the allocator's by design
  (`docs/design/link-buffer-supply.md` section 3): what upstream's pipeline allocates per link. The
  ruling of 2026-12-19 overrides that design for every form, and nothing waits on another answer.
  This replacement takes them.
- C5 to C7 are the table policy's on-use form (`CONFIG_WZ_TABLE_MEMORY_ON_USE`, zenoh-pico's
  preset and `wz-capi-pico`'s default `tables-on-use`), whose question is with the owner. The
  link supply of that form outside the pipeline, `HeapBuffers` (`LinkSupply::OnUse`,
  `link_storage.rs:254`, sized by `TransportRows::counted`, `crates/wz-capi-coop/src/arena.rs:1821`),
  is the same question. None of them is touched until the answer (section 5, A4). C7 is
  not touched by this replacement in any case.

## 2. zenoh-pico's body for the same work, with its bytes

zenoh-pico at the pin, its default `cmake/feature_config.cmake` (`BATCH_UNICAST_SIZE` 2,048,
`FRAG_MAX_SIZE` 4,096, `Z_FEATURE_CONNECTIVITY` 0), x86-64. The struct sizes were read with the
compiler from the pin's headers under that configuration (`sizeof(_z_transport_peer_unicast_t)` 240,
`sizeof(_z_transport_unicast_t)` 384). A peer listens on tcp only
(`vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(void *ctx, _z_executor_t *executor) {`,
under `Z_FEATURE_LINK_TCP == 1 || Z_FEATURE_LINK_TLS == 1`): a udp face accepted after the open is
wz beyond zenoh-pico, and its cells have no zenoh-pico body.

| cell | zenoh-pico's body | when | heap bytes |
|------|-------------------|------|-----------:|
| C1, the receive buffer | one buffer for the transport and every peer, made at the listen's open: `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `ztu->_common._zbuf = _z_zbuf_make(zbuf_size);` | the open | 2,048 once |
| C1, a stream read in part | the peer's own buffer of the rest of one batch, made while a read is partial and freed at its end: `vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);` | after the open, per partial batch | at most 2,048 |
| C2, C3, transmit | one write buffer for the transport, made at the open: `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `ztu->_common._wbuf = _z_wbuf_make(wbuf_size, false);`; no lanes, no book | the open | 2,048 once |
| C4, the handshake | each message read into a buffer of its own and each sent from one: `vendor/zenoh-pico/src/transport/common/rx.c` @ `_z_zbuf_t zbf = _z_zbuf_make(Z_BATCH_UNICAST_SIZE);`, `vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_wbuf_t wbf = _z_wbuf_make(mtu, false);`, two of each for an accept (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `z_result_t _z_unicast_handshake_listen(`) | after the open, per accept, freed after each message | 4 x 2,048 transient |
| C5, the face's row | the peer's list node, made at the accept: `vendor/zenoh-pico/src/transport/peer.c` @ `ztu->_peers = _z_transport_peer_unicast_slist_push_empty(ztu->_peers);` | after the open, per accept | 248 (8 of the node, 240 of the peer) |
| C5, fragments | the two defragmentation buffers of a peer, made at its first fragment: `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);` | after the open, per peer | up to 2 x 4,096 |
| C6, the rooms | none: zenoh-pico's sender waits on no room | - | 0 |

So zenoh-pico allocates for every peer it accepts: 248 bytes it keeps, 8,192 it takes and gives
back around the handshake, and up to 10,240 more as the peer's traffic asks. wz's target is none
of that after the open: the same work in places the open reserved.

## 3. The ultimate structure, and the build counts that size it

A link's batches are rows of the session's arena in every form: one supply, the lent one
(`LentBuffers`, `wz_links_lent`). The pipeline is a shape of those rows, not a source of its
own: the lanes' blocks and the receive pool of each link the session may hold are laid out at the
open beside the rings the lent form lays out today (`TransportRows::link_rows`, `arena.rs:1904`),
and `TxLanes` and the pool lend them as they lend the heap's blocks today. What a link does with
its blocks (the lanes' order, the pool's carry of the handshake's unread bytes, the Close last,
`docs/design/link-buffer-supply.md` sections 4.1 to 4.3) does not change.

The counts are the build's, each a limit of `deploy/wz-config.toml` the profile states and a
document cannot raise:

| count | sizes | a document's key above it |
|-------|-------|---------------------------|
| the links the session may hold (`links` of the plan, `1 + MAX_FACES + MAX_ACCEPT_PENDING` for a session that listens) | everything below, once a link | a connection past them is closed unread, as today |
| `LINK_TX_LANE_BATCHES` (new): the blocks a link's lanes hold, every priority together | the transmit rows of a link: that many blocks of the batch | `transport/link/tx/queue/size/*` summing above it is refused at the open by name |
| `LINK_RX_POOL_BUFFERS` (new): the receive buffers a link keeps | the receive rows of a link: that many blocks of the batch | `transport/link/rx/buffer_size` over the batch above it is refused at the open by name, as a receive width above its capacity is (owner, 2026-12-22) |
| `RING_RECORDS` | the loose records before Established, taken from the link's transmit rows | - |

`allocation/mode` keeps its two values: `init` lends every block from the shape and `lazy` as a
lane first wants one, as now, but the bytes of both lie in the arena from the open. A key the
build cannot honour is refused; one it honours with memory it already holds is not.

On a host the arena is one grant of the OS at the open (`ArenaMemory`, `crates/wz-capi-coop/src/arena.rs`);
the pages of a link no face holds are never touched, so the worst case the profile states costs
address space and not resident memory until a face uses it. An image lays the same rows in its
static region. No image of the four (`pico-client-coop-nostd`, `pico-default`,
`pico-api-coop-nostd`, `pico-ship-dll`) compiles `link-pipeline`; the zenoh-c ABI's
`os-host` does (`crates/wz-capi-c/Cargo.toml:238`).

## 4. The bodies it deletes

- `PipelineBuffers` and its `BufferSource` impl (`link_storage.rs:368`-:466) and
  `LinkSupply::Pipeline` with `wz_link_pipeline` (`crates/wz-capi-coop/build.rs:852`, :311):
  `link-pipeline` becomes a shape of the lent rows (`wz_links_lent` with lanes), so the
  `links_from` of the pipeline (`arena.rs:1927`) and the `PipelineBuffers::sized` of
  `TransportRows::counted` (`arena.rs:1823`) go.
- `RxRegion::kept`, `RxBytes::Kept`, `RxRegion::is_kept` and `RxRegion::buffers`
  (`records.rs:684`, :806-:830): the pool is the link's rows.
- `RegionBytes::Lanes(Box<TxLanes>)` (`records.rs:48`) and `TxRegion::lanes` (:161): the lanes
  are a value over the link's rows, no box.
- `TxLanes::new`'s `Vec` book (`lanes.rs:321`-:337), `TxLanes::shape`'s `fresh` and `made`
  (:393-:422) and the two `heap_cells` of the lanes (:406, :440): the book is an array of the
  build's `RING_RECORDS + LINK_TX_LANE_BATCHES`, each block a row.
- `StreamFlow::keep_pool`'s take of a pool of the heap (`stream_link.rs:3736`-:3767): the pool is
  there from the link's making; what stays is the carry of the handshake's unread bytes to the
  pool's first block where the handshake read into another.

With the on-use form, whose retirement is the replacement `ALLOC-open` (A4): `HeapBuffers`
(`link_storage.rs:254`-:358), the heap arm of `Option<LinkTables>` (`heap_link_buffers`, :485,
and `own_tx`, :513), `LinkSupply::OnUse`, `RegionBytes::Heap`, `RxBytes::Heap`,
`TxRegion::heap`, `try_heap`, `for_link`, `try_for_link`, `TxAsk`, `heap_cells`, `cells_of`,
`link_shape` (`records.rs:42`, :108-:152, :585-:664, :673), `OnUsePlaces` and `OnUseRows`
(`registry.rs:1061`-:1134) with `once_rows`'s made-on-use rows, and `LinkRooms::make`
(`engine.rs:5634`). These are the same bodies section 10.5 of `docs/c-abi-no-heap-pools.md`
names for step 5 of the replacement `NH-coop` (`link_cells::OnHeap` with
`link_storage::HeapBuffers`): these two are deleted by the step `ALLOC-2`, and neither by this
replacement nor by `NH-coop`, so each body has one owner.

## 5. Steps

Every step keeps the tests green and lands as it is ready. Each starts on main after
`NH-ext-chain` (`nh-ext-1222`) landed.

- **A1**: this note and its register row (`deploy/size-steps/register/AO.toml`).
- **A2**: the two counts (`LINK_TX_LANE_BATCHES`, `LINK_RX_POOL_BUFFERS`) as limits of
  `deploy/wz-config.toml` with the generator's output, their refusal at the open where a
  document asks above them, and the arena's rows for them where the build carries
  `link-pipeline`. Nothing reads the rows yet. Red first: an open whose queue sizes or receive
  buffer ask one block past a count is refused by the count's name; one at the count opens.
- **A3**: the lanes and the pool over those rows, and the deletions of section 4's first list.
  C1 to C4 go. Red first: the two `listener_heap` tests under `c-library-form` with
  `link-pipeline` and without `tables-on-use`, and the pipeline's own tests
  (`docs/design/link-buffer-supply.md` section 5, S3) with their heap counts replaced by the rows
  lent: `init` lends every block at the shape, `lazy` one a lane at its first lend, a full lane
  refuses, the pool keeps its count through a read.
- **A4**: after the owner's answer on `CONFIG_WZ_TABLE_MEMORY_ON_USE`, and only if it is "at the
  open": the second list of section 4, C5 and C6 with it. C7 is that answer's own lane.

The two tests turn green under `--all-features` only when A4 has landed and C7's lane has: under
`wz_on_use` C5 to C7 are allocations after the open by that form's design. If the answer keeps
the on-use form, the tests cannot be green in that form without a change of what they hold
(`SESSION_FIXED_STORAGE` alone), which is the coordinator's to decide, not this lane's.

## 6. Bytes and RAM

- The four images: none compiles `link-pipeline`, so A2 and A3 are 0 B in each, the deleted
  bodies and the new ones alike: only `wz-capi-c` names `wz-capi-coop/link-pipeline`
  (`crates/wz-capi-c/Cargo.toml:238`), and `cargo tree -p wz-capi-pico -e features -i wz-runtime-coop`
  of the default form names no `link-pipeline`. A2's limits are read by no code of those forms. A4 moves them, by the answer;
  its completion table is made from their explain reports when the answer comes.
- The zenoh-c ABI (`wz-capi-c`, `os-host`), not one of the four: text, estimate -400 to +200 B
  (the book's growth and the boxed lanes go, the rows' carving comes); RAM, the arena grows at the
  open by `links x (LINK_TX_LANE_BATCHES + LINK_RX_POOL_BUFFERS) x batch` of address space, of
  which a face's share is touched when the face uses it, and the heap after the open falls by the
  same at every face. The C1cc legs that read the zenoh-c heap's growth on traffic
  (`crates/wz-integration-tests/tests/it/files/zenoh_c_link_resources_twice_and_diff.rs`) read
  then no growth after the open on wz, by this ruling: their relation is the coordinator's to
  restate.
- Stack: the book becomes an array in the link's row, not on the stack; no frame grows.

## 7. Tests

- Red before A3, green after, unchanged: the two `listener_heap` tests in a form with
  `c-library-form` and `link-pipeline` and without `tables-on-use`. Under `--all-features`
  after A4 and C7's lane.
- `tests::listener_heap::a_listener_takes_a_peers_face_and_its_puts_as_a_clients` keeps its
  `wz_on_use` arm until A4.
- The pipeline's tests in `wz-runtime-coop` and `wz-session-core` (the lanes' order, the pool's
  carry, the Close last) keep their assertions; the ones that count blocks of the heap count rows
  lent instead.

## 8. The anonymous memory of a process: the plan of its split

The coordinator's reading of d9's R4 (2026-12-22): the library's code pages are fewer for wz in all
three cells, but its anonymous memory is 272 to 324 KiB against the reference product's 148 to
168 KiB, 124 to 148 KiB more. The threads' stacks are the stack lane's (`ST`); what a session's
image, its arena and the buffers the open takes hold of it is this replacement's to account for.
Sections 8.1 to 8.4 are read off the code; section 8.3 is what d9 measured (R4, M1 to M5), and
sections 8.5 to 8.7 place d9's written pages on the rows of the block and set the steps.

### 8.1 The classes

Each anonymous mapping of the process at R4's moment is put in one class, by its name in
`/proc/<pid>/smaps` or, unnamed, by its size and its address against the blocks the session
reports. The figure of a class is its `Private_Dirty`: the pages written, which is what resident
anonymous memory is; `Size` (address space) is kept beside it, as a page reserved and never
written is no RAM on a host.

| class | how a mapping is put in it | owner |
|-------|----------------------------|-------|
| K1 thread stacks | a mapping of the thread stack size (8 MiB by default) behind a guard page, one a thread | `ST` |
| K2 the main heap | `[heap]` (the program break) | split by K4 to K7 |
| K3 the allocator's other arenas | the per-thread arenas glibc makes for a thread that allocates (64 MiB of address space each, most `---p`) | split by K4 to K7 |
| K4 the session's block | on a host, in the pico ABI as in the zenoh-c ABI, `HostPages`: a mapping of its own, fresh pages said zero (`crates/wz-capi-pico/src/session.rs:4451`, `PRESET_MEMORY`; the process pools' region is the same memory, `process_pool.rs:2145`); `AllocatorMemory` only off a host (`process_pool.rs:2162`, `session.rs:4593`) | this replacement |
| K5 the state and the engine | where the tables take their memory on use, an allocation each apart from the arena (`tables-on-use` in `crates/wz-capi-coop/Cargo.toml`), and `OwnHandle` (`crates/wz-capi-coop/src/arena.rs:5053`) | this replacement |
| K6 the buffers a link takes | in the pico ABI's form (`LinkSupply::OnUse`), `HeapBuffers`: a receive buffer and `LINK_TX_SLOTS` slots each link, taken of the allocator as the link opens (`crates/wz-runtime-coop/src/link_storage.rs:336`) | this replacement (A4) |
| K7 the process pools and the tables taken on use | the ABI's object pools (`process_pool.rs`) and the on-use columns (`on_use::take_rows`) | the on-use answer, and `NH-coop` for the pools |
| K8 the rest | what no class above takes | read case by case |

### 8.2 Written or only reserved, read off the code

- K4 with `HostPages`: fresh pages said zero (`ArenaMemory::reserves_zeroed`, `arena.rs:4722`),
  laid over as they lie, so a row the session does not use is never written and never resident
  (`arena.rs:4774`-:4780). Its `Size` is the reservation and its `Private_Dirty` the rows used. It
  is the pico ABI's block on a host too (section 8.5), so the first suspect of section 8 as it was
  first written, an arena on the allocator, is not the gap: the gap is which rows are written.
- K4 with `AllocatorMemory` (off a host): not said zero (`arena.rs:4755`-:4761), so the open writes
  every row that must read empty and no other.
- K5 and `OwnHandle`: zeroed allocations (`take_block(layout, true)`, `arena.rs:5067`); glibc's
  `calloc` writes the zeros of a block it carves from pages used before and not of a fresh one.
- K6: each buffer zeroed as it is taken (`zeroed_bytes`, `records.rs:592`, :724), then written
  by what the link reads and sends: a receive buffer up to the largest batch read, a slot up to
  the largest frame sent.
- zenoh-pico, the same classes: its transport's two buffers of 2,048 B at the open, its peers'
  nodes of 248 B, its session's tables on use (section 2), all of the allocator, so in K2 or K3;
  no arena, so no K4.

### 8.3 What d9 is asked to measure

Each item in the cells of R4, for wz and the reference product, at R4's moment:

- **M1**: `/proc/<pid>/smaps` whole (every mapping's `Size`, `Rss`, `Private_Dirty`,
  `Anonymous`, its permissions and its name), so the table of 8.1 is filled from one read.
- **M2**: the allocator's own figures at the same moment (`malloc_info`, or `malloc_stats`
  called from a debugger): how many arenas, each one's bytes in use and free, so K3 is split from
  K2 and what glibc holds free from what the program holds.
- **M3**: the threads (each one's stack mapping by its stack pointer) and the session's report of
  its memory (`zext_session_get_memory`, its rows): the base and the bytes of the arena, so K4 is
  found by address.
- **M4**: R4 once more with `MALLOC_ARENA_MAX=1`, both products: K3's share as one figure.
- **M5**: the anonymous figure with no face, one face and two faces taken: the share a face adds,
  K6 and K7, apart from the open's.

### 8.4 What follows from the split

- A class written at the open that the session does not use is this replacement's to leave
  unwritten: on fresh pages a row that is empty at zero needs no write. Section 8.5 names the rows
  and section 8.7 the steps.
- A class that grows with the faces (K6) is A3's and A4's, whose rows lie in the arena from the
  open: written only as a face uses them.
- K1 goes to `ST`; K3, if it is the allocator's arenas of threads that allocate, is the allocations
  after the open that this replacement deletes and the stack lane's thread count, read together.

### 8.5 Where d9's written pages lie

The twin d9 measured is `pico-ship-dll` (`deploy/image_forms.toml`) under
`configs/profiles/host-peer-admin.conf`, whose `CONFIG_WZ_TABLE_MEMORY_AT_OPEN=y` leaves
`tables-on-use` off: the open lays the session's tables out in one block (a region), the head
(the state's region and the engine), the application's rows after it, and the arena last
(`crate::image::take_with_arena`, `crates/wz-capi-coop/src/image.rs`), on `HostPages`. So d9's
range of 868 pages (dial) or 976 (listen) above the read thread's stack is that one block whole,
the listen's pages 868 to 974 among them: the arena is the block's last bytes, so an arena row is
named from the block's end and a head part from its start. The process pools' region (2,416 pages)
is the mapping above it.

Four probes print the parts (`--ignored` measurements, run once through bx; none is a check):

- `wz-capi-pico` `session::preset_region_tests::the_block_of_each_shape_by_part_measured`,
  pico's own types, the twin's features, the profile's four `CONFIG_WZ_LIMIT_*` lines as
  `WZ_LIMIT_*`: engine 12,944 B; the dial role's block 2,854,880 B (697 pages), its head and
  application rows 2,200,288 B, its arena 654,592 B (places 44,256 B of it); the listener's block
  3,259,920 B (796 pages), arena 1,059,632 B (places 99,616 B).
- `wz-capi-coop` `engine::image_layout::print_the_parts_of_a_sessions_image`,
  `tests::arena_host::print_where_each_row_of_a_sessions_block_lies` and
  `engine::registry::placed::tests::print_where_each_column_of_the_application_rows_lies`, the same
  form over the coop tests' types (`HostLinks`, `PortCallbacks`): the head by field, the
  application rows by column, the arena by row. Their offsets differ from pico's by the types (the
  ABI's places are none under `PortCallbacks`), not by the order.

d9's blocks are 697,696 B (dial) and 735,744 B (listen) larger than the pico probe's. The twin's
build holds its profile's whole `WZ_LIMIT_*` environment, the probe four lines of it; where the
difference lies is Q1, which the pico probe run in d9's build tree answers. Until then the head is
placed from the block's start, the arena from its end, and the application rows between.

| d9's pages (dial; listen) | part | bytes | written |
|---------------------------|------|------:|---------|
| 0, 2-4; 0, 2-5 | head: the count (48 B), the state's region (13,552 B: the registry's half, the state's places, the key arena), the engine (12,944 B: its half 1.9 KB, the faces' table, `prepared` 8,472 B, the verdicts 548 B) | 26,5xx | at the open: the count, the key arena's head, and the engine field by field (`engine/open/region.rs`), its zero fields too |
| 7-11 | application rows: the watchers' columns, the keys' index (332 x 8) and rows (332 x 40) | 16,192 | as a key is declared |
| 11-13, 15-19; same | the entities' index (232 x 8) and rows (232 x 192) | 46,400 | as an entity is declared |
| 25 (rtt, listen) | the write filters' index (132 x 8) and rows (132 x 160) | 22,176 | as a publisher is declared |
| 36-37 (pub, ping, pong; not sub) | the pending gets' index (10,008 x 8) | 80,064 | as a get waits, or what the twin's larger rows put here (Q1) |
| 633, 639, 642-643 (644 at rtt-1024); 649 | the pending gets' rows (10,008 x 208, `MAX_PENDING_QUERIES` 10,000) and the held replies (8 x 1,432): 2,093,120 B in coop's layout, more in the twin's (Q1); which of their rows these pages hold is Q2 | 2,093,120 | at run time |
| arena's first 11; 12 | the faces' rooms, the runtime's span, the ABI's places (the twin's 44,256 / 99,616 B less those), the endpoint texts, the receive and transmit rows | - | rooms and runtime at the open; the link rows not (the twin reads and sends through the pools) |
| 790; 868-869, 871-872 | the reassembly chains (2 or 3 x 300,000, `PICO_FRAG_MAX_BYTES`) | 600,000; 900,000 | at run time, which chain's which bytes is Q2 |
| 865-867; 954-959 | the peers' alias and declaration pools, the row directory, the read waits, the port's row, and the dial role's face row (6,528) | 10,0xx; 33,1xx | at the open and the first peer |
| -; 961, 963-964, 966, 968, 970, 972, 974 | the listener's 11 face places, 6,528 B each, one page of each present | 71,808 | read, not written, as d9 reads it: the listen form's present pages exceed its `Rss` by 9, a page read and never written being the kernel's zero page, and these alternating pages are the candidates. The places are zero until a face takes one (`engine/open/region.rs:388`); what reads each is Q3 |

The process pools' region: page 0 the context's head (`process_pool.rs:1674`); 3, 94-95 and 99 the
marks and slots of the kinds the session took; 922-923 the payload allocator's control words and
its free block's head (`crates/wz-heap/src/tlsf.rs:151`-:160, `NONE` written in every second-level
word); 2414-2415 the free block's last word (`write_free`, `tlsf.rs:506`).

Q1 to Q3 go to d9: the pico probe in the twin's build tree (Q1), and a write watch on the pages
633 to 649, 790 and 868 to 974 at the open and at the first put (Q2, Q3).

### 8.5.1 The pico form, which the targets are read in

The twin d9 measured carries 99 features (`twin.json` of its run), among them the extensions the
reference product's pico form has not (the e2e protection, the transfer endpoint, the session
groups, TLS): its block is 697,696 B (dial) and 735,744 B (listen) larger than the pico form's,
under the same twelve `WZ_LIMIT_*` lines. The targets are read in the pico form alone (the
coordinator, 2026-12-22): `wz-capi-pico` with the features of `configs/profiles/host-peer-admin.conf`
and those twelve lines, by `tests/system/files/region_pages.rs`
(`a_listening_sessions_resident_pages_measured`
with `object-pool,session-memory`, its rows as the library reports them). A listener, open, no
face; the bytes written on each page are read by the same test on the branch `rss-c1-1221`
(`docs/design/rss-parity.md` section 10.2 there):

| page | rows | bytes written | written |
|------|------|------:|---------|
| 0, 3, 4, 6 | the image head: the count, the session state (15,584 B), the session keys (11,984 B) | 2,166 | at the open |
| 6 to 537 | the application rows: keys 332 x 48, entities 232 x 192, write filters 132 x 144, pending queries 10,008 x 208, held replies 8 x 1,432, watchers 8 x 48 | 0 | as a declaration or a get takes a row |
| 537 | link rooms, runtime state, the ABI's place records | 137 | at the open |
| 543 | the advanced caches' place record | 3 | at the open |
| 546, 547 | endpoint texts; the links' receive heads and transmit record | 162 | at the open |
| 553 | the reassembly record | 4 | at the open |
| 773 | the peers' alias pool | 405 | at the open |
| 781, 782 | read waits, port rows, the first face row (11 x 5,520) | 1,514 | at the open |
| 783 to 795 | the other face rows | | one page and a half a face |

The block holds 12 pages at the open for 4,391 B; a dialler 13. The process's pools hold 7 pages
for 571 B before A6, 6 after it (`pools resident=28672` to `24576`): page 2406 held 3 bytes, the
tag of the payload arena's one free block, which ends the area. So in the pico form the open writes
no application row, and the pages d9 read at 633 to 643 of the twin are the arena's first rows
(537 to 547 here, the same spacing 96 pages on), not the pending queries.

### 8.6 The target, by role

The table below is d9's R4 of the twin. Its block and pools are larger than the pico form's
(section 8.5.1: the pico listener holds 48 KiB of its block and 24 KiB of its pools at the open, the
twin's 84 and 36 at the same moment); the coordinator asked d9 for R4 of the pico form, and the
targets are restated from it when it comes. Until then the row of each role gives the reference's
KiB beside wz's as they were measured.

d9's figures of R4 (each the median of 3, KiB): the process's anonymous `Rss` (`RssAnon`), wz and
the reference product on the same line, and wz's parts. The second thread's mapping is its stack
and the block and the pools above it in one VMA (d9's split by `pagemap`); the reference's is its
receive thread's stack alone. "Other" is the library's rest that the reference has not: RELRO 12,
`.bss` 4, the 4 KiB mapping 4, and the main thread's stack over the reference's. The programs'
own `.data` and `.bss`, -28 to -40 in wz's favour, differ by their sources and stay as they are.

| role | wz | reference | gap | thread stack (ref) | block + pools now | other | block + pools at most, with `ST` and other gone |
|------|---:|----------:|----:|------:|------:|------:|------:|
| pub (dial) | 276 | 148 | +128 | 12 (8) | 124 (88 + 36) | +28 | 28 |
| sub (listen) | 296 | 168 | +128 | 16 (12) | 140 (104 + 36) | +24 | 40 |
| ping (dial) | 296 | 148 | +148 | 16 (8) | 132 (96 + 36) | +32 | 24 |
| pong (listen) | 316 | 168 | +148 | 20 (12) | 156 (120 + 36) | +24 | 40 |

The block and the pools alone cannot close the gap: at zero they leave pub at +4 and ping at +16
with the other shares in place. So the target is the last column, reached together with `ST`'s
thread stack and the other shares.

### 8.7 The steps, and the bodies each deletes

Each step lands as it is ready, is measured by `region_pages` in the pico form and by d9's R4,
and records its deltas in `deploy/size-steps/register/AO.toml`. The order is the pages each frees.

- **A5**: the probes of section 8.5 and this section. Deletes nothing.
- **A6**: the tag of a free block that ends the payload arena's area is not written: no block
  follows it to read it. Deletes that write (`Tlsf::write_free`). Pools 7 to 6 pages, measured. Not
  done, as it freed no page here: the control's bitmaps left unwritten over fresh pages (they share
  their page with the heads and the first block's head, which the open writes).
- **A7**: the arena's rows the open writes together at its front, the bodies after them, the face
  rows first: the step `C1` of `docs/design/rss-parity.md` (section 10), its branch merged onto
  main. Measured there in the pico form: a listener's block 12 pages to 8 at the open (0, 3, 4, 6,
  537, 545, 546, 560), a dialler's 13 to 10, ten faces 30 to 28; images nostd +256, pdef -128, api
  +192, ship +224, RAM +0, which A9's completion pays. Deletes the record-then-entries span of each
  table as the open lays it and the plan's one cursor.
- **A8**: the image head's written fields together (`C2` there): 4 pages to 1 or 2. Deletes the
  field order that scatters them, read first by `-Zprint-type-sizes` of the pico form.
- **A9**: the process region's heads together (`C3` there): the context, the slots' marks, the
  payload allocator's control and first block at its front; pools 6 pages to 2. Deletes the layout
  of each pool's head beside its slots.
- **A2 to A4**: as section 5; A2 starts once `NH-ext-chain` has landed.

The application rows' column order (section 8.5's first reading) is no step: in the pico form the
open writes none of them, and a role's first declarations write one page of each table they use.

### 8.8 Where the retirement of `tables-on-use` meets this replacement

The form is deleted (`docs/size/steps/tables-at-open.md`, step 2). As asked: the owner is asked to retire the table policy's on-use form (`CONFIG_WZ_TABLE_MEMORY_ON_USE`,
`wz-capi-pico`'s default `tables-on-use`, the cfg `wz_on_use`), so that every session's tables are
reserved at its open. If it is, these bodies go with it, and they are the ones this replacement's
steps reach, so the retirement is AO's next step and not a lane beside it:

- Section 4's second list (A4): `HeapBuffers` and `LinkSupply::OnUse` (`crates/wz-capi-coop/build.rs:865`),
  the heap arms of the link records, `OnUsePlaces` and `OnUseRows`, `once_rows`' rows made on use
  and `LinkRooms::make`. A4 then waits on no answer, and C5 to C7 of section 1 go with it: the two
  `listener_heap` tests hold under `--all-features`.
- `on_use::take_rows` and `on_use::PagedRows` (`crates/wz-session-core/src/on_use.rs:88`, :562), the
  page lists of a slot map's column (`docs/design/rss-parity.md` section 8); the paged layout stays
  only where the growable policy keeps it.
- The arena plan's on-use arm, which counts the tables' rows and lays none
  (`tests::on_use::an_on_use_plan_from_the_config_lays_out_no_row_of_the_tables_it_counts`): A7
  lays the head and the bodies in one form only.
- The `wz_on_use` arms of `wz-capi-coop` (37 files carry the cfg), among them the image's and the
  open's (`image.rs`, `engine/open/on_use.rs`): the pico default becomes the region form that
  sections 8.5.1 to 8.7 measure, and `region_pages` loses its "no reservation" reading.

What does not overlap: the payload arena (A6, A9) and the image head's fields (A8) are the same in
both forms. The images move by the retirement (the pico default's tables are then laid at the
open), which is that step's verdict, not A7's.

### 8.9 The target, by how the two references take their anonymous memory

The coordinator turned this replacement (2026-12-22): the target is set by how the two references
take anonymous memory, cell by cell, and each step is chosen from the table below, not by the page
the last reading freed. The two references are the reference product's multi-threaded form, the
same form as wz's, and zenoh-pico 1.10.2 (`vendor/zenoh-pico`). The reference product's figures are
d9's R4 (section 8.6) and `docs/design/rss-parity.md` section 9.1; zenoh-pico's open is read line by
line below, its resident figures those of `docs/design/rss-parity.md` section 1 (its `P` column,
the TCP round trip). wz's are `region_pages` in the pico form (section 8.5.1) on A7, at the open and
with faces, and d9's R4 of the twin where a role ran.

**zenoh-pico's open, in the order it takes memory** (all of it the C library's allocator):

1. `src/api/api.c:896`: the session, `z_malloc(sizeof(_z_session_t))`; `_z_session_init`
   (`src/session/utils.c:57`) writes its locks and counters and leaves every table a null list
   (`:98` to `:122`): a table takes a block at each declaration, none at the open.
2. `src/transport/manager.c:71` (client) or `:128` (peer): the link, `z_malloc(sizeof(_z_link_t))`.
3. `src/transport/common/rx.c:76`: the handshake's receive buffer, `Z_BATCH_UNICAST_SIZE` (65,535 B,
   `GNUmakefile:80`), given back when the handshake ends.
4. `src/transport/unicast/transport.c:51`, `:52`: the transport's send buffer of the link's MTU and its
   receive buffer of the batch size, 65,535 B each, taken once; a page of each is written by the
   first batch sent or read, the rest as batches grow.
5. `src/transport/peer.c:200`: a peer's node; `src/transport/unicast/read.c:197`: in a peer's
   stream, a buffer of each message's size; `src/transport/unicast/rx.c:208`: a defragmentation
   buffer of `Z_FRAG_MAX_SIZE` (300,000 B, `GNUmakefile:79`) only when a fragment arrives.
6. `src/runtime/background_executor.c:188`: the executor's state; `src/net/session.c:765`: each of
   the transport's tasks (keep-alive, lease, read, adding peers; joins on multicast) a future in it,
   no thread of its own.
7. `src/api/api.c:961`, `src/runtime/background_executor.c:173`, `src/system/unix/system.c:110`: one
   thread, `pthread_create` with the open's `executor_task_attributes`, null by default
   (`src/api/api.c:876`): its stack is the host's default, the soft stack limit, 8 MiB reserved.
   What that thread allocates (5) comes from an arena the allocator makes for it.

Measured (`docs/design/rss-parity.md` section 1): the heap 28 KiB resident, the executor's stack
12 KiB, the main thread's stack 24 to 28 KiB, 52 KiB anonymous in all.

**The reference product**: no heap block in a run (peak 0) and its session in `.bss`
(`docs/design/rss-parity.md` section 9.1); its receive thread's stack 8 MiB reserved, 8 KiB written
dialling and 12 listening; anonymous `Rss` 148, 168, 148, 168 KiB (pub, sub, ping, pong).

**The cells** (pages of 4 KiB; "now" is A7 in the pico form unless named):

| cell | the reference product | zenoh-pico | wz now | target (pub, sub, ping, pong) |
|------|-----------------------|------------|--------|-------------------------------|
| second thread's stack, reserved | 8 MiB | 8 MiB (7) | 8 MiB, the host's default | the same |
| its pages written | 2 dialling, 3 listening (R4) | 3 (12 KiB) | open: 3 listening, 6 dialling; with faces up, 15 (60 KiB, `second-session`, `max-faces`); twin R4 3, 4, 4, 5 | 2, 3, 2, 3 |
| session state | `.bss` | the heap: session, link, executor (1, 2, 6) | the image head, 27,552 B: 4 pages written at the open (0, 3, 4, 6) | 2 |
| transport buffers | `.bss` | 2 x 65,535 B at the open, a page each written (4); 300,000 B on the first fragment (5) | the arena's rows: receive 2 x 2,048, transmit 11 x 2,048, reassembly 3 x 300,000; written at the open: 4 pages listening (537, 545, 546, 560), 6 dialling | 2 at the open, 1 a face more |
| tables | `.bss` | none at the open, a block each declaration (1) | the application rows, none written at the open; a page of each table a role first uses | a page of each table used |
| process pools | none | none | the region, 6 pages at the open (A6) | 2 (A9) |
| the session's block in all | | | open: 8 listening, 10 dialling; one face 11, ten 28 | with the pools, at R4: 7, 10, 6, 10 (section 8.6) |
| `.bss` past the file | | | +4 KiB (d9) | the reloc-free lane's (`docs/size/steps/reloc-free.md`, rows `RL-*`) |
| main thread's stack | | 24 to 28 KiB | +4 to +12 KiB over the reference product's (d9) | the stack lane's (rows `ST-*`) |

Read against the target, the largest gap is the second thread's stack once a face is up: 15 pages
written against 3, 48 KiB, more than the block and the pools together hold over their target. Its
frames are the receive owner's read of a face (`region_pages` writes the stack's pages at each
point), and the step that takes them is the next of this replacement, before the head (A8's two
commits, 4 pages to 3 measured, kept on their branch) and the pools (A9). The frames themselves are
also the stack lane's subject (`ST-*`): the step names which of its frames it takes.

**The steps the table gives, in the order of the pages each frees** (the coordinator, 2026-12-22):

1. The receive owner's stack once a face is up, 15 pages to 3 (section 8.10). Its frames are
   measured before a step is written.
2. The image head's written fields together, 4 pages to 3: the prepared puts last in the engine
   and their marks before their slots, measured (one page off the block at the open, images +0,
   -16, -16, -16 against A7, RAM +0). Lands after A6 and A7.
3. The session keys' 12,064 B of blocks out of the image head, 3 pages to 2: the keys' state stays
   in the session state, its blocks lie past every field the open writes (the state's own pointer
   to its blocks, `KeyStore::blocks`, already names them apart).
4. The process pools' heads together (A9), 6 pages to 2.

### 8.10 The receive owner's stack once a face is up

`region_pages` in the pico form reads the stack of the listener's read task: 3 pages written at the
open (2,268 B), 15 once a second session has dialled it (pages 2,033 to 2,047, 18,008 B), and 15
with ten faces; a dialling session alone writes 6 at its open. The reference product's receive
thread writes 2 dialling and 3 listening at R4, zenoh-pico's executor 3.

Which frames write those pages is measured, not read off the bodies: the measurement session is
asked for the chain of frames at the read task's deepest point (each frame's function, its bytes
and its largest locals), whether one chain or several make the depth, and the same chain of
zenoh-pico's executor thread over the same scene. A step is written from that chain, frame by
frame against zenoh-pico's, whose receive path is, from the thread down:
`_zp_unicast_read_task_fn` (`src/transport/unicast/read.c:379`), `_zp_unicast_process_peer_event`
(`:300`), `_z_unicast_peer_read` (`:209`) and `_z_unicast_process_messages` (`:40`),
`_z_unicast_handle_transport_message` (`src/transport/unicast/rx.c:276`), `_z_unicast_handle_frame`
(`:100`, its one network message a local at `:135`), then the session's handler of that message.
The main thread's open (`place_session`, `assemble_at`, `from_config`, `lay_out`) is the stack
lane's and no part of this step.

### 8.11 The target in KiB, the release build, and the steps still to land

Every figure before this section is of the debug build (`cargo test` without `--release`,
`[profile.dev]` at opt-level 0), and two of them are not what a deployer runs. Read again in the
release build (`cargo test --release`, the pico form, the twelve limits of section 8.5.1), at
origin/main `76754640715` and at branch `ao-a8h-1222` (A6, A7, A8), each one run:

| reading | main, debug | main, release | A8, debug | A8, release |
|---------|------------:|--------------:|----------:|------------:|
| listener's block at the open, pages | 12 | 14 | 7 | 8 |
| dialler's block at the open | 13 | 14 | 9 | 10 |
| ten faces | 30 | 32 | 27 | 28 |
| process pools at the open | 7 | 7 | 6 | 6 |
| receive thread's stack, open / faces up | 3 / 15 | 2 / 3 | 3 / 15 | 2 / 3 |

`AO-pools` (branch `ao-pools-1222`, over `ao-row-1222`) reads the process pools at 1 page in the
release build, page 0 with 588 B written, at the open, at a second session's and with ten faces
up, for the listener and the dialler alike: the arena's control lies right past the context, the
configs' pool is laid first with its marks before its slots, a config's counts, rows and text lie
at its front, and the arena writes none of its blocks until one is taken (the untouched tail).

- The receive thread's 15 pages of section 8.10 are the debug build's moves of values by copy
  (the measurement session read `SessionInitParams`, 1,072 B, moved 22 times); the release build
  writes 3, against the reference product's 2 dialling and 3 listening and zenoh-pico's 2 (its
  deepest write 7,944 B, its own frames 1,600 B). d9's release chain puts the third page at a link's
  placing, not at the wait: `begin_handshake` 768 > `place_link_session` 1,824 > `place_actions`
  1,216 > `init_core` 48 > its copy of `SessionInitParams` (1,072 B) to the heap, 9,448 B deep,
  wz's own frames 4,920 B; the wait's walk taking a KeepAlive is 7,392 B, 2 pages. Two pages need
  1,256 B off the placing: the stack lane's `ST-8d` (the parameters built once at the open) takes
  1,072 and `AO-rx-stack` the other 184 or more, the stage and the built wire handed back by value.
- The release build writes the image head's pages 0, 2, 3 and 4 where the debug build writes 0, 3
  and 4: its written spans run 0 to 83 and 12,208 to 19,032 B, so the state region's fields lie in
  another order (the session keys' 12,064 B ahead of the places). A8's page (6) is off in both.

**The target** (KiB of anonymous memory; the four roles of d9's R4, pub, sub, ping, pong; the
twin's figures of section 8.6):

| | pub | sub | ping | pong |
|--|---:|---:|---:|---:|
| wz's process now | 276 | 296 | 296 | 316 |
| the reference product's process | 148 | 168 | 148 | 168 |
| AO's cells now: the receive thread's stack, the block, the pools | 136 | 156 | 148 | 176 |
| the same with `AO-pools` (pools 6 pages to 1) | 116 | 136 | 128 | 156 |
| the reference's same cells, the most they hold with its total | 36 | 52 | 32 | 52 |
| AO's target: stack + block + pools | 32 (8 + 20 + 4) | 40 (12 + 24 + 4) | 36 (8 + 24 + 4) | 44 (12 + 28 + 4) |
| under the reference's cells by | 4 | 12 | -4 | 8 |
| with ping's two tables on one page (`AO-block-rows`) | | | 32, 0 | |
| with a link's transmit slot and receive buffer on one page (`AO-link-page`) | 28, 8 | 36, 16 | 28, 4 | 40, 12 |

The block's target is the cells of section 8.9: the state 2 pages, the link's buffers 2 at the open
and 1 a face more, a page of each table used (pub 1, sub 1, ping 2, pong 2); the pools keep their
one page, the context's, since the region is mapped apart from the block. Ping is over its cell by
4 until `AO-block-rows` lays its two tables on one page, and then equal to it; the target is under
in every cell, so `AO-link-page` takes one page more of every role's block: a link's receive buffer
(2,048 B) and transmit slot (2,048 B) lie apart now (the second session's buffer from page 549's
byte 2,352, its slot from page 550's byte 320) and write a page each at the open, as zenoh-pico
writes a page of each of its two buffers; laid as one room, the slot at a page's front and the
buffer after it, a message under 2 KiB each way writes both fronts on that page. zenoh-pico's
heap and executor stack of a TCP round trip are 28 + 8 = 36 KiB (`docs/design/rss-parity.md`
section 1): AO's cells are under it for pub, equal for sub. The rest of the process's gap is the stack lane's (`ST-*`) and the reloc-free
lane's (`RL-*`): RELRO 12, `.bss` 4, a 4 KiB mapping, the main thread's stack.

What is not passed, and why: the receive thread's stack matches both references and goes no lower
(its top page holds the thread's descriptor, and a face's read is deeper than the rest of that
page); ping's block matches the reference's at 6 pages, its two tables a page each; zenoh-pico's
36 KiB is no listener's reading, so sub and pong are judged against it when the measurement
session reads zenoh-pico listening.

**The steps still to land** (register rows; A6, A7 as `rss-C1`, and A8 are queued on
`ao-a8h-1222`):

| row | cell | release pages now | after |
|-----|------|------------------:|------:|
| `AO-rx-stack` | the receive thread's stack at a link's placing | 3 | 2 |
| `AO-head` | the image head: the keys' blocks lent past the rows (section 8.12) | 4 | 2 |
| `AO-block-rows` | the rows the open writes beside the state (pages 537, 545, 546, 560) | 4 | 2, 1 a face more |
| `AO-link-page` | a link's transmit slot and receive buffer, after `AO-block-rows` | 2 | 1 |
| `AO-pools` | the process pools: the context, the arena's control and the configs together | 6 | 1 (measured) |


### 8.12 The image head in two pages: the keys' blocks past the rows (`AO-head`)

**What the head writes now.** The session's image is the one block the open takes
(`crates/wz-capi-coop/src/image.rs`, module documentation): its count, the state, the engine's
place, the rows the build sizes, then the arena of what the open sizes. The state is a
`StateRegion` (`crates/wz-capi-coop/src/region.rs` @ `pub struct StateRegion`): the registry,
the places of the state's own values, and the key arena `keys: KeyArena<{ caps::KEY_ARENA_BYTES }>`,
which holds its state and its blocks inline (`crates/wz-session-core/src/key_arena.rs` @
`pub struct KeyArena`, `repr(C, align(16))`). In the release build, pico form, the state is
15,552 B, 12,064 of them the key arena (its 80 B state and 11,984 B of blocks), laid first by the
compiler for its alignment; the open writes bytes 0 to 83 (the key arena's state) and 12,224 to
19,032 (the registry, the places and the heads of the rows after the state): pages 0, 2, 3 and 4.
The 11,984 B of blocks are written only as keys are made, and they stand between the two.

**Three layouts, the pages each writes at the open:**

| layout | order in the image | pages written |
|--------|--------------------|--------------:|
| now (compiler's order) | key state, key blocks, registry and places, engine, rows | 0, 2, 3, 4 |
| `repr(C)` alone, keys last | registry and places, key state, key blocks, engine, rows | 0, 3, 4 |
| the step: key state in the region, blocks the arena's last row | registry, places and key state, engine, rows, ..., key blocks | 0, 1 |

A stated field order alone leaves the blocks between the state and the rows the open writes, so it
takes one page, not two. The step takes the blocks out of the state: the state keeps the key
space's state (80 B) with the registry, about 3.6 KB, and the heads the open writes in the rows
after it follow at once, about 7 KB in all, two pages.

**The two references.** zenoh-pico takes its session as one heap block at `z_open`
(`vendor/zenoh-pico/src/api/api.c` @ `z_malloc(sizeof(_z_session_t))`) and each key's text as a
block of its own when the key is made (`_z_string_copy`, `vendor/zenoh-pico/src/session/resource.c`
@ `_z_get_keyexpr_from_wireexpr_inner`, which allocates in `_z_slice_init`,
`vendor/zenoh-pico/src/collections/slice.c` @ `z_malloc(capacity)`): no byte of key text lies
among the session's fields, and a key's bytes are written in the heap's pages as it is made. The
reference product takes no heap block in a run and keeps its session in `.bss`
(`docs/design/rss-parity.md` section 9.1); where in that session its key text lies is not read
here, and the cell compared is its written pages. The step lays wz's keys as zenoh-pico's lie: apart
from the fields the open writes, their pages written as keys are made.

**What "lent from the image" is.** The key blocks become the last row of the arena's plan, after
every row the open writes; the key space's state stays in the state region, where the open writes
it. The space is one handle over the two: its state already names its blocks by a pointer
(`KeyStore::blocks`, `crates/wz-session-core/src/key_arena.rs`), so the one body that lays a
space, `KeySpace::over`, takes the state's place and the blocks' place apart, as `Tlsf::new` took
its control and its area apart in `AO-pools`; `Arena::lend_keys`
(`crates/wz-session-core/src/bounded.rs` @ `pub fn lend_keys`) hands it the two halves of one
span, the region hands it its field and the blocks' row. The arena is the tail of the image, so the
blocks are bytes of the one block the open took. The row is sized by the config's
`KEY_ARENA_BYTES` (`SessionLimits::key_arena_bytes`), where the inline field is the build's bound
whatever the config states. A span with the state at its front, laid at the back, would write one
page more at the open, its state's.

**The ruling of 2026-12-19** (one engine; every byte reserved at the open, sized by counts; on a
host one grant of the system at the open, on an MCU a static region): the image is that grant or
that region, and its plan, the key row with it, is laid at the open; a key made after the open takes
a block of the lent span through the key space's own lists, as it does in the inline field today,
and no call reaches an allocator. The step moves where the blocks lie in the one block, not when or
from where they are taken, so it holds to the ruling as the field does.

**What it deletes:** the `keys` field of `StateRegion` (state and blocks inline) and its opening in
`StateRegion::place` (`KeyArena::space_at` over the field), and `KeySpace::over`'s blocks read as
the bytes after its state; the key row as a constant of the block's build rows
(`held_memory.rs` @ `build_rows`), which becomes a row of the arena's plan. `KeyArena` itself
stays while the slot profile's observer and the tests that lay one hold it, and goes with the slot
profile (the ruling's stage 4). Bytes: the same key bytes, moved; no row more, so RAM does not grow.
Tests: a layout test that the key space's blocks lie past the last row the open writes, and
`region_pages` in the release build, the head 4 pages to 2, listener and dialler.

### 8.13 The completion condition on pc5, and what each step moves there

The verdict of AO's cells is read on pc5, the measurement host: the peak resident set (VmHWM) of
wz over the reference product's, the kernel's fault-around at 65,536 B, 30 runs, CPUs 6 and 7, at
main. **AO is complete when the upper bound of the ratio's interval is at or under 1.0 in all four
roles there.** The condition was read at a fault-around of 4,096 B until 2026-12-23. It moved
because one library under one setting read 130 KiB apart there, by the shape of the page cache:
more than any step of AO moves, so no ratio read there tells a step's gain or loss.

The pc5 reading at 4,096 B at main, before `AO-pools` and `AO-head`, kept for what each step was
estimated to move and not judged by:

| | pub | sub | ping | pong |
|--|---:|---:|---:|---:|
| VmHWM, wz / the reference product | 1.046 | 1.006 | 1.041 | 0.986 |
| over the reference, KiB | about +95 | +12 (2,084 / 2,072) | about +85 | about -29 |
| `AO-pools`, the process pools 6 pages to 1 | -20 | -20 | -20 | -20 |
| `AO-head`, the image head 4 pages to 2 | -8 | -8 | -8 | -8 |
| after both, KiB | about +67 | about -16 | about +57 | about -57 |
| `AO-block-rows`, `AO-link-page`, `AO-rx-stack` | -8 | -8 | -12 | -8 |
| after every AO step, KiB | about +59 | about -24 | about +45 | about -65 |

Only sub's figure is in KiB; pub's, ping's and pong's are the ratio's excess times the reference's
VmHWM, taken as sub's 2,072 KiB until their own are read. The steps move written pages of
anonymous memory, each one a fault at pc5's fault-around, so each page is 4 KiB of VmHWM: the pools'
5 pages and the head's 2 are the same in every role, as every role opens one session and its
process reserves one set of pools (`region_pages`, release: the pools at 1 page, the block at the
open 8 pages to 6 for the listener and 10 to 8 for the dialler).

**`AO-pools` took its 20 KiB, read on pc5.** The cores before and with it under one harness, the
kernel's fault-around at 65,536 B, KiB (the engine mapping is the engine thread's stack, the
session's block and the process pools together, in the sample of largest resident set; the ratio
is of 30 runs):

| | pub | sub | ping | pong |
|--|---:|---:|---:|---:|
| `6a5fb28f9dd` over the reference product | 0.934 | 0.970 | 0.953 | 0.956 |
| engine mapping before `AO-pools` | 128 | 152 | 144 | 168 |
| engine mapping with it | 108 | 132 | 124 | 148 |

The mapping lost 20 KiB in every role, the pools' five pages, and the same at a fault-around of
4,096 B. The upper bounds of the ratios' intervals at `6a5fb28f9dd` and 65,536 B, 30 runs, are
0.9363, 0.9708, 0.9553 and 0.9574, so the condition is met at that commit. It is read once more at
a main that holds `AO-head` (`4b5e47a8740` is the first) before this replacement is closed.

**What a further session of one process adds.** The condition above is of one session a process.
`region_pages` (release, the twin's features and limits, one run) reads a second, dialling session
at 19 pages, 76 KiB: 16 of its block (0-1, 8-13, 629-633, 642-643, 864) and 3 of its thread's
stack, none of the process pools. zenoh-pico's round trip holds 28 KiB of heap and 8 of stack, 36
(`docs/design/rss-parity.md` 1). No reading of several sessions of the two side by side exists, so
the comparison is of two harnesses. The steps that take the difference, KiB, every figure below
the first row an estimate:

| cell | takes | owner |
|------|------:|-------|
| a further dialling session now (read) | 76 | |
| the engine's fields the open leaves zero gathered at its end (pages 8-13, `AO-engine-tail`) | -12 to -16 | AO |
| `AO-block-rows` (pages 629-631 and 864) | -8 | the open's lane |
| `AO-link-page` (pages 642 and 643) | -4 | the open's lane |
| `AO-rx-stack`, 3 pages to 2 | -4 | AO |
| the written fields of the face's row gathered (`AO-face-front`) | 0, read: -4 was the estimate | the open's lane, built on its branch |
| the state's written bytes and the engine's in one run (`AO-image-hot`, section 8.15) | -4 to -8 | AO |
| left after them | 36 | |
| zenoh-pico | 36 | |
| candidate to go under it: the arena's rows an open writes ending the image's run, 5 pages to 4 (section 8.15) | -4 | AO, no step yet |

A listener's private memory after its declarations is a cell of its own: d9 read 208 KiB at
`a6e2a7ef28c`, where `8a91d32cad9` held 180. The rows a declaration writes make it, not the open.

The rest of this section reasons from the first table's 4,096 B ratios, and holds as far as they
do. By the estimate sub passes with `AO-pools` and `AO-head`, pong is under already, and pub and
ping stay over by about 59 and 45 KiB once every AO step has landed. The stack lane's and the
reloc-free lane's cells (RELRO 12, `.bss` 4, a 4 KiB mapping and the main thread's stack, 24 to 32
KiB a role, section 8.11) do not close that gap either. pc6 read pub at 0.985, where its
fault-around maps 16 pages a fault; at 4,096 B every page of the text a run touches counts alone.
So the rest of pub's and ping's gap is probably file-backed pages of the text, not anonymous
memory, but this is not read yet. The next reading pc5 is asked for is the split of each role's
VmHWM into anonymous and file-backed pages (`/proc/<pid>/smaps_rollup` at the peak) on both
sides. If the text is the gap, the step that closes it is a cell of the image lanes, the text's
pages a run touches, not a step of AO. AO's own cells are held to the targets of section 8.11.

**What pub and ping hold that sub and pong do not, read off the code.** In AO's cells a dialling
role holds less than a listening one: the dialler's block writes 8 pages at the open with its one
face (0-1, 534, the dial face's row over 535 to 537, the link's buffers on 546 and 547), the
listener's 10 once a face is up, and the receive thread's stack is 2 pages dialling against 3
listening. The transmit slot, the receive buffer and the writer's rows are the same rows in every
role. R4 of the twin read the anonymous gap the same in pub and sub (+128) and in ping and pong
(+148). So pc5's split between the dialling roles (over) and the listening ones (at par) does not
come from an anonymous row that a dialler holds more. It comes from the file-backed share of the
dial path or from the reference's listener holding more, which the smaps split decides. The
resolver is not the cost: both sides of the harness dial a numeric host (`tcp/127.0.0.1`), which
wz reads without `getaddrinfo` (`crates/wz-runtime-posix/src/net.rs` @ `numeric_address`). What
is left to tell apart, by the split of each mapping: the text pages the dial path touches, the
threads and their stacks, or anonymous pages held only by a dialling open.

**Further structural steps, opened as rows only if the split shows anonymous pages** (KiB,
estimates):

| step | what it moves | pub | ping |
|------|---------------|----:|-----:|
| `AO-dial-face` | the fields of the dial face's row that the open writes, moved to the row's front: 535 to 537 become one page | -8 | -8 |
| `AO-head-1` | the head's 1,505 written bytes on one page, and the records of page 534 right after it | -8 | -8 |
| `AO-put-loop` | measure the pool pages a throughput publisher writes when it outruns the link (a put-loop case of `region_pages`), then keep the payload blocks it holds on one page | not measured | - |
| after these, the AO steps above, and `ST`/`RL` | | about +15 | about 0 to +5 |

**The split of each mapping on pc5** (d9, core `7d37a7fe347`, the twin, the sample of largest
resident set; KiB, wz less the reference). The mapping d9's classifier names the second thread's
stack (a writable anonymous mapping behind a guard page) is 21,324 KiB dialling and 21,760
listening, where the thread's stack is the C library's default 8 MiB (`pthread_create` with no
attributes, `crates/wz-capi-pico/src/os/unix.rs` @ `task_spawn`, as zenoh-pico's and the
reference's 8,192 KiB). The rest of it is the process pools (9,859,072 B) and the session's block
(2,859,008 B dialling, 3,260,416 listening, and the twin's 697,696 and 735,744 B more), mapped
right above the stack with the same permissions, so the kernel keeps the three as one mapping:
8,192 + 9,628 + 2,792 + 681 = 21,293 dialling, 8,192 + 9,628 + 3,184 + 719 = 21,723 listening. Its
resident 128, 152, 144 and 172 KiB are AO's three cells together, and they agree with R4's
(section 8.6: 136, 156, 148, 176). No deep frame of the thread is behind them, and the stack lane's
cell is only the stack's own 8 to 12 KiB in it.

| part | pub | sub | ping | pong | owner |
|------|----:|----:|-----:|-----:|-------|
| all of the sample | +288 | +200 | +288 | +184 | |
| stack, block and pools (one mapping) | +120 | +140 | +132 | +160 | AO |
| the rest of the anonymous pages | -8 | -20 | -8 | -20 | |
| the library's text | +108 | +24 | +100 | +28 | the text a role's path touches |
| the library's read-only pages | +76 | +72 | +76 | +72 | `RL` |
| other files (libc, ld.so, program) | -8 | -16 | -12 | -56 | |
| AO's mapping at its target (section 8.11, 28, 36, 28, 40 against 8, 12, 12, 12) | +20 | +24 | +16 | +28 | |
| so AO's mapping removes | -100 | -116 | -116 | -132 | AO |
| left once AO is done | +188 | +84 | +172 | +52 | text and `RL` |

The dialling roles lose by their text. The library's text that pub and ping make resident exceeds
the reference's by 100 to 108 KiB, where sub and pong exceed it by 24 to 28. That is the cell of the
text a dialling role's path touches, not AO's. The read-only pages are `RL`'s cell. AO's share is
the mapping above, and its completion condition stays as section 8.13 states it. The
reference's reported peak is 108 to 152 KiB above the sample at its largest, taken in the last 11 ms
of its run, after its session's unregister. So the reported ratios compare wz's peak just after the
open against the reference's peak at its end.

**The text and the mapping read again page by page** (d9, pc5, the twin at main `7d37a7fe347`,
six processes a role, `/proc/self/pagemap` read twice in the program: before the session closes
and after it). Two readings above do not hold:

- The text cell is not reproduced. At a run's end the library's text holds 214 to 217 of its 327
  pages for wz and 207 to 230 of 283 for the reference: wz less the reference -2, +10, -13 and -4
  pages for pub, ping, sub and pong. No dialling role holds 100 KiB of text more, so the row
  `AO-text` is withdrawn.
- The one anonymous mapping splits, once the session is closed, into the thread's stack below and
  the process pools above, the block unmapped between them, so its parts are measured, not
  computed. The thread's stack holds 12 to 20 KiB (the reference's 8 to 12): the stack lane's
  cell, a page or two. The session's block, 3,551,232 B dialling and 3,997,696 listening, holds 84
  to 156 KiB. The mapping above it is 9,895,936 B and holds 32 KiB. It is the twin's process region
  whole (the context's head, the pools and the instruments' tail after them,
  `process_pool::region_bytes`), kept after the close as the region is. The 9,859,072 B it was
  compared with is that region in the pico form of `region_pages`, which has no event log and no
  clock registry and other limits, so the 9 pages are the twin's larger region, not a mapping
  beside it.

**The block's pages by step** (the completion proof of AO's block cell). The pages are d9's live
reading of the twin (present pages, each 4 KiB). What a step takes is read in the pico form by
`region_pages` in the release build: measured for `AO-head`, the design's count for the two
steps not yet built.

| pages of the session's block | pub | ping | sub | pong |
|------------------------------|----:|-----:|----:|-----:|
| present at main, the twin, live | 21 | 24 | 35 | 38-39 |
| `AO-pools`: none of the block (the pools are the mapping above: 8 pages to about 3) | 0 | 0 | 0 | 0 |
| `AO-head`: the head's pages 0, 2, 3, 4 to 0-1 (measured) | -2 | -2 | -2 | -2 |
| `AO-block-rows`: the rows the open writes beside the state, 4 pages to 2 | -2 | -2 | -2 | -2 |
| `AO-link-page`: a link's receive buffer and transmit slot, 2 pages to 1 | -1 | -1 | -1 | -1 |
| after the four steps | 16 | 19 | 30 | 33-34 |
| the block's target (section 8.11) | 5 | 6 | 6 | 7 |
| pages of the run no step above touches | 11 | 13 | 24 | 26-27 |

The four steps take 5 pages of every role's block, about 20 KiB, and the pools' 5 more. The rest
are the pages the run writes after the open: the application rows a role declares (a page of each
table), the pending gets of a querying role, the twin's rows the pico form has not (its block is
697,696 B and 735,744 B larger), and for a listener the face places a face reads, which pagemap
counts present where they are the kernel's zero page and `Rss` does not. Which page holds which
row is read from d9's present pages of the block by its offset, against the twin's row layout (Q1
of section 8.5). Each step the attribution names is filed as a row of its own.

**The twin's block by part** (`the_block_of_each_shape_by_part_measured`, release, the twin's 99
features and 13 `WZ_LIMIT_*` values, with `AO-head` in the tree, `f1335b9a7e8`). The engine is
26,536 B. In every shape the head and the application rows take 2,578,688 B, pages 0 to 629, and
the arena starts on page 629. Every batch is 2,048 B.

| shape | block, B | pages | arena, B | its tables, B | the places, B |
|-------|---------:|------:|---------:|--------------:|--------------:|
| 8 dials, no face | 3,553,120 | 868 | 974,432 | 914,432 | 60,000 |
| the same, names looked up | 3,556,400 | 869 | 977,712 | 914,432 | 63,280 |
| 8 dials, 7 faces | 3,961,024 | 968 | 1,382,336 | 1,264,160 | 118,176 |
| 8 dials, 1 listen, 9 faces | 3,994,096 | 976 | 1,415,408 | 1,280,144 | 135,264 |
| 1 listen, 10 faces | 4,000,176 | 977 | 1,421,488 | 1,277,936 | 143,552 |
| 8 dials, 1 listen, 1 UDP listen, 9 faces | 4,016,400 | 981 | 1,437,712 | 1,302,000 | 135,712 |
| 1 listen, 1 UDP listen, 10 faces | 4,022,480 | 983 | 1,443,792 | 1,299,792 | 144,000 |
| 1 group | 3,870,448 | 945 | 1,291,760 | 1,211,632 | 80,128 |

d9's blocks, 867 pages dialling and 976 listening, are within a page of the dialling and the
listening shapes here, so the excess over the pico form is the twin's features and limits and no
other memory. d9's pages 11 to 36 lie among the head and the application rows. Its pages 632 to 636
and 645 to 646 were read before `AO-head`, which moves the arena's start, so they are placed in the
arena only as an estimate. The table gives the parts and not the rows: which row wrote a page stays
open.

### 8.14 The receive thread's chains past two pages, read frame by frame (`AO-rx-stack`)

The row was written from one chain, a link's placing, and asked 184 B of it beside the stack
lane's parameters. Read again at `a8cac6893a1` (`region_pages`, release, the twin's features and
limits, one run on one machine), the thread's third page is reached by six chains, not one. The
figures are the return addresses the thread's stack held after the open and with ten faces up,
each with the frame its function takes in the machine code; a depth is counted from the top of
the stack's mapping, and 4,360 B of it lie above the thread's own entry (the C library's
descriptor, the static thread-locals and its start). Two pages are 8,192 B.

| chain, below the read's turn | frames, B | deepest | past two pages | owner |
|---|---|---:|---:|---|
| a link's placing | `place_link_session` 2,552 > `with_endpoint_config` 392 > its callees | 9,816 or less | 1,624 or less | `ST-8` |
| a Declare taken | `walk_lent` 1,064 > `lend_view` 616 > `DirectSink::declare` 1,208 > `snapshot_get` 56 > 8 | 9,816 | 1,624 | the declaration receive lane |
| a life's look | `look` 3,112 > `forget_told` 184 | 9,192 and its callee | 1,000 and its callee | `AO-rx-stack` |
| the declaration watches told | `tell_decl_watches` 928 > the release of a lock | 8,200 and its callee | 8 and its callee | `AO-rx-stack` |
| a send, its caller not read | `TxRoute::push` 144 > `send_batch` 96 > `offer_lent` 16 > `commit_record` 48 > `StreamFlow::hand_over` 128 > the socket's write 64 > the C library's | 8,760 and its callee | 568 and its callee | `AO-rx-stack` |
| a control record that is no declaration | `read_control_in_place` 424 > `read_control` 712 | 8,344 and its callee | 152 and its callee | `AO-rx-stack` |

The last column but one is each owner's target: that much off its chain, by deleting what puts
a large value on the stack, not by a body moved out of line below it, which leaves the deepest
path as it was. The row closes on the day all six are under.

The send stood in the watches' row before: the words a stack keeps are of calls made at different
times, and the frames above `TxRoute::push` were written over by the watches' and the control
record's own. Who calls it is read by stopping the thread at its first write of the third page and
walking its frames there, not by the words it leaves.

Deleted since, each read in the listing by source line and none of them measured again yet:

- The hand of a link's walk (`DirectSink`, 176 B) stood three times in `walk_read`'s frame: made,
  handed back by `FaceRead::walk_beside` with what the walk came to, and unwrapped for its end. The
  walk lets it go where it was made. 352 B off each chain a record is handed under (a Declare taken,
  the watches told, a control record), with two copies of 168 B a walk.
- The record the log facade reads (`diag::__write`, 96 B) was built in the frame of each function
  that writes a diagnostic: `look`, `control_unit` and `read_control_in_place` here. One body
  builds it now, off every path that writes none.
- `look` made a group's join records of four 224 B constants, twice over, and the join's
  parameters (`MulticastParams`) in its own frame, and copied both to the row. The row holds what
  is written at its place; the parameters, one value for every join of a group, are written once.
  The same constant stood in `place_link_session`'s frame, by the link's making of its records.
- A watch's event was copied whole, key room and all, into a second `Told` of
  `tell_decl_watches`' frame before it took the first's place. Its key's own bytes are copied.

The page comes back only when all of them are under 8,192 B: a step on one of them takes no page, so
the 4 KiB a session is the gain of all of them together. What the row names to delete, the stage
handed back by value (136 B) and `WireBuilt` (224 B), lies in the first chain alone and does not
bring that chain under either; `WireBuilt` with `WireMaking` and `PlacedWire` is also what the
stack lane keeps for the rest of `ST-8e` (`open-in-place.md` 4.2). The largest slots of the first
chain's frame are one of 784 B and four of 112 to 288 B, not yet named by the value each holds.

**Read again with those deleted, by unwinding** (main `399f0a003b8` merged with them, the same
form, one run on one machine). The third page was made unreadable again and again while one session
of the same process dialled the listener, declared a subscriber and a queryable, and ten clients
came; the thread was unwound where it touched the page. A frame's size is the distance from its
lower end to its caller's, and a depth is that of a lower end. Three chains touched it, not six: a
life's look, the watches told and a control record that is no declaration did not in that run, which
runs no lease out and makes no group join.

| chain | frames, B | crosses in | owner |
|---|---|---|---|
| a link's placing | `pump` 256 > `row_turn` 352 > `look` 576 > `begin_handshake` 768 > `place_link_session` 1,328 > `of_node` 464 | `of_node`, to 8,448 | `ST-8` |
| a Declare taken | `pump` 256 > `row_turn` 352 > `walk_read` 256 > the link's read 192, 336 and 400 > `walk_lent` 1,056 > `lend_view` 528 > `DirectSink::declare` 1,232 | `declare`, to 9,312 | the declaration receive lane |
| a face told what it is owed | `pump` 256 > `row_turn` 352 > `look` 576 > `replay_face` 224 > `transfer` 64 > `tell_owed` 848 > `OwedSend` 32 and 48 > `send_change` 432 > the session's send 32, 64 and 272 > `TxRoute::push` 176 > `push_within` 272 > the batch's write and the socket's 416 | `push_within` to 8,352, the C library's `send` past 8,768 | `AO-rx-stack` |

The send whose caller was not read is the last: the read thread writing a new face the session's
declarations. Two of the three stood on frames neither needs, and that is what was taken out:

- A look at a life is three parts, and the middle one held 288 B under the other two. The life's own
  look (`look_life`) is a call of its own, between the placing of a taken link and the replay's
  turn, and what a group is told is out of a link's look.
- The turn of a row held the hand its walk reads by (`DirectSink`, 176 B) under the look it made
  after. The step (`row_step`) answers that a look is owed, and its caller makes it: 352 B off both
  chains. A message's own path makes the calls it made.
- `tell_owed` held a change twice, as the tables' reader returned it and as the walk keeps it, and
  a copy of the whole set of told rows. The reader writes the change where the walk keeps it, and the
  sets are read in place. 848 to 736 B, and `transfer`, a call of it alone, is no frame.

Read a third time with those in: the send does not touch the third page. Two chains do:

| chain | frames, B | crosses in | left |
|---|---|---|---|
| a link's placing | `pump` 256 > `look` 288 > `begin_handshake` 768 > `place_link_session` 1,328 > `with_endpoint_config` 400 > `read_span` 272 > `walk_pairs` 224 | `walk_pairs`, to 8,240 | 48 B and its callees |
| a Declare taken | as above | `declare`, to 9,312 | 1,120 B and its callees |

A chain the run did not take is not shown to be under: the two that hang on a lease or a join are
read when these two are.

Read a fourth time, merged with the declaration receive lane's two steps (`b8bb984f012`). A reading
holds the first touch of the page and lets the page go for a moment after it, so a chain that comes
right behind another is hidden by it. With the placing off the page, one behind it showed:

| chain | frames, B | crosses in | past two pages |
|---|---|---|---|
| a handshake message's chain walked | `receive` 336 > the unit's hand 384 > `control_unit` 272 > `read_control_in_place` 320 > `read_control` 720 > `walk_chain_with` 304 > `admit_judged` 80 | `admit_judged`, to 8,208 | 16 B and its callees |
| a Declare taken | the unit's hand 384 > `walk_lent` 48 > `walk_behind_front` 256 > `lend_view` 528 > `DirectSink::declare` 992 | `declare`, to 8,336 | 144 B and its callees |

- The control read answered what it read by value: the arm to the dispatch, the dispatch to the
  chain's judge, the judge to the read and the read to its caller, who had a place for it all along.
  Each arm writes the message in that place. `read_control` 720 to 624 B, 144 B of code less, and
  `read_control_in_place` as it was with 12 B of code more. Writing it in a place of the read's own
  was tried first and took nothing (736 B): it stood under the walk just as the copies had.

With that in, the first face and the ten faces reach the third page by no chain at all: no touch was
met in either stage, so none is hidden there. The Declare's is the one left in this run. The deepest
byte of the whole run is at 9,576, some 1,240 B under `declare`'s lower end, by a callee not read.

### 8.15 The engine's fields the open writes, in two pages (`AO-engine-tail`)

A design, of which three parts are built (`AO-engine-unwritten`, `AO-engine-rows` and
`AO-engine-owed`, below). The field sizes are those `print_the_parts_of_a_sessions_image` printed at
`72ee3aa1be4`, with the twin's features and limits and the fields a test build alone has taken off. That build carries debug assertions: its fields sum to 26,832 B where the release engine
is 26,536, and the 296 B between are not named. What the open writes was read off the code of each
field's making; the pages and the bytes that are not zero were measured in the release build.

**What a session's open writes of the engine.** It starts 3,432 B into page 8 of the block. A write
of zeros over the zeros the block came with takes its page as any write does, and the bytes that are
not zero do not show it, so the last column is of the code.

| fields, in the order they lie | bytes | the open writes |
|-------------------------------|------:|-----------------|
| the state's clocks, its ledger, how it ended | 152 | all |
| the config, the limits, the policy, the groups' redial | 1,344 | all |
| the links, the endpoints, the entropy, the wakes, the lookup | 856 | all |
| the periodic jobs (`tickers`) | 1,176 | a head of about 24; 16 rows, none of a job |
| the rest of the state: the faces' table, the watchers, what it holds | 416 | all |
| the read slots, the due, the reader's seat | 224 | all |
| the plans (`plans`) | 6,512 | a head, and three fields of each of 4 slots 1,600 B apart |
| the claims, the owners, the paths' tasks | 224 | all |
| the answers owed (`answers_owed`) | 2,224 | a head, and the 8 heads of the replies held; not their bytes |
| the requests kept, the node's clock, the read task, the deliveries | 472 | all |
| the lists published (`published`) | 3,320 | **every byte, zeros** (`write_bytes`), then a head |
| the planes' handles, the longest key | 64 | all |
| the memory report's rows (`memory`) | 672 | all, a copy of the plan's list |
| the filters' verdicts, then the lock, the flags and the zid | 704 | all |
| the prepared puts (`prepared`) | 8,472 | the marks |

So 1,293 B that are not zero take six pages: four tables of rows nobody has used yet stand among the
fields, and three of them are written, with zeros or with an empty mark, where the block is zero.

**The layout.** Each of the tables is parted into its head, which stays among the fields, and its
rows, which the open does not write:

1. The plans. `PlanRoom::take` clears a slot as an operation takes it, so the slots' making in
   `init_at` is a second one. A slot is written by its taker alone (`MaybeUninit`), and the head
   (the free slots, the waiters' lock and condition, two counts) stays.
2. The lists published. All zero bytes are the empty lists, as the making's own comment says, so
   `write_bytes` goes; the head (which list the readers are on, the gate, the counts) stays, each
   list's length and count of readers with it.
3. The answers owed. `count` says how many heads stand, so a head past it is never read and needs no
   `None`; the heads lie by the replies' bytes, and the lock, the counts and the mark of the bytes
   stay.
4. The periodic jobs. They lie in the state, whose place is the engine's first, so their rows are not
   moved to the engine's end: they are lent to the table from the rows past the arena, where the
   application's lie, and the state's drop lets go of the jobs in them as now. The bytes are the same.
   They are a span of their own, below the application's rows and no line of their description: on
   the open's lane's branch those tables share one step, which a line more would widen, and their
   end, where the keys start, is the page a first declaration writes. The span is counted where that
   branch counts what lies past the arena (`past_arena`), has a row of its own in the report, and is
   committed at the open where the memory commits in parts (`commit-rows`).
5. The memory report. Its rows are the plan's list again, 672 B copied at every open for a report
   most programs never ask. The report lays the plan again from the config's counts and the limits,
   both held by the state, and the copy goes. Two things the plan alone does not say are counted
   beside it: the keys' bytes, which that branch reads off the limit, and the queues a link over a
   program's transport takes apart, with the table they leave shorter.

The rows of 1 to 3 then end the engine, before the filters' verdicts, ways and prepared puts, which
`f312be7f07c` (on the open's lane's branch) leaves as the block is taken. The first rows to be used
stand together: the plans' slots from the last to the first, then the lists published, so the first
declaration writes one run.

**What it comes to.** The fields without the tables' rows are 5,756 B, less 1,152 of the jobs' rows
and 672 of the report, and about 180 of heads stay from the three tables: about 4,110 B. From
3,432 B into page 8 they end about 7,540 B in, inside page 9 with some 650 to spare. Without the
report's rows gone they end past it, so all five are of one step. Estimates, not measured:

| a session, its engine's pages | now | after | KiB |
|-------------------------------|----:|------:|----:|
| opened | 6 | 2 | -16 |
| a declaration made: a plan's slot and the two lists | 6 | 3 to 4 | -8 to -12 |

The row's own estimate is the open's, -12 to -16, as the release fields may fall otherwise. A read of
a page never written maps the kernel's zero page and is in no resident figure. No table grows, no
row is added and nothing is allocated, at the open or after it; an image in static storage holds the
same bytes, but for what aligning a head apart from its rows takes, which each of the four images is
to be read for.

**What it deletes:** `HeldMemory`'s rows and the copy in its `write_at`. The heads of the replies
held and the jobs' rows inline in the state are gone with the parts built. The four slots' making in
`PlanRoom::init_at` and the empty places of the nodes that wait for an answer (section 8.16) are gone
with the part built, and `write_bytes` in `PublishedRows::init_at` went before it.

**The part built (`AO-engine-unwritten`).** The open writes the plans' head and no slot, which its
taker writes as it takes it, and the head of the nodes that wait for an answer and none of their 32
places. The rows stay where they lay, so no page is expected to go by it: in the release reading of
`region_pages` the four slots lie 1,616 B apart from about byte 41,800 of the block to 48,300, over
pages 10 and 11, and the open writes other fields on both. It is what lets the rows go behind: a
row the open wrote would hold its page wherever it lay. Where they go is the open's lane's to lay.

**The second part built (`AO-engine-rows`).** The rows of four tables leave the engine for one row of
the arena ("engine rows"), which the open's plan lays out and the open writes no byte of: the
periodic jobs', the waiting queries', the two published lists' and the plans' slots, in that order.
Their count and size are constants of the build. Each table is a bounded table over rows it is
lent, and its head stays where it was, on it alone; the made-by-hand arrays of unwritten places the
lists and the waiting queries kept are gone with the reads that needed them. Two things differ from
the layout above. The jobs' rows lie with the others and not in a span past the arena, since the
arena's rows carry their place, their report and their commit already. And which page of the arena
the row stands on is the open's lane's to choose, from what the plan says of it.

It holds where an open lays its tables in the pages of the host (`wz_rows_apart` in
`crates/wz-capi-coop/build.rs`). A build whose tables are static, or take their memory on use, keeps
the rows inside each table as before, so an image without pages has neither the row nor a pointer
to it.

The heads, printed by the test build with the listener, the group, the replay cache, the periodic
jobs and the read team (not the twin's form):

| table | was, B | stays in the engine, B |
|-------|-------:|-----------------------:|
| the periodic jobs | 1,176 | 32 |
| the waiting queries | 416 | 48 |
| the lists published | 3,320 | 136 |
| the plans | 6,512 | 64 |

A test holds each to 160 B. With them out, the memory report's copy (672 B) and the replies' heads
and bytes (2,224 B) were what still stood between the engine's written fields.

Read after it was built, over the two sessions of the comparison's open together (`3e2bf7d371b`
against `a3c5f5a8c1c`): 5 pages fewer in the form of many threads, 3 in the form of one. The estimate
was 3 a session, taken from the form of many threads, whose engine stood on six pages. In the form
of one thread it stood on four, so there was less to give. Which pages went was not read.

**The third part built (`AO-engine-owed`).** The replies made and not sent for want of room
(`UnsentReplies`) are a store of the session core, as the waits for an answer are, over rows it is
lent: the rows that name the replies and the bytes they share. Both lie in the engine's row of the
arena, first of it, since a session holds a reply seldom. The engine keeps the store's lock, its
marks and its counts, 72 B where 2,224 stood in the same test build. The open writes neither rows nor
bytes: the first reply held writes the bytes whole, and a row is written as its reply is held. The
count kept by hand, the mark that said whether the bytes were written, and the reads of unwritten
memory both needed are gone. Of what the open writes, only the report's copy still parts the
engine's fields.

**Its tests:** every table made over zeroed memory reads as empty, and one made over bytes that are
not zero does too where its owner writes before it reads (the plans, the heads of the replies); a
slot taken twice reads nothing of the first taker's; the image's layout holds the fields the open
writes before the first table, and their end inside the engine's second page, in the build's own
form; the report of a session states the rows it stated before; `region_pages` reads pages 8 and 9
and not 10 to 13 at the open.

**Two things to settle before it is built.** Laying the plan again for the report puts a plan in the
asking thread's stack, whose bytes are not read here. And the file's order is the open's lane's:
`AO-block-rows` and the first rows of the tables move the same fields, so the step starts once they
have landed and lays its rows by that lane's one body, which that lane reads before it is submitted.

**The 4 to 8 KiB no step took.** After every step above it, a further dialling session stands at 40
KiB with the engine in two pages and at 44 with it in three. What is left of it over zenoh-pico's 36
is the seam between two parts of the image. The state's region (36,104 B) writes nothing past byte
6,670 of the block (pages 0 and 1) and the engine starts at byte 36,200, so the two runs the open
writes, about 6,670 and 4,110 B, take four or five pages where one run of 10,780 B takes three.
The step that joins them is `AO-image-hot`: the rows both keep inline for later, the engine's tables
above and the arrays of the region, laid past the arena with the application's rows, whose place
there the open's lane built (`AfterArena`, on its branch), and the engine right after the region's
written fields. It takes 4 KiB after an engine of two pages and 8 after one of three: 36 either way,
even with zenoh-pico and with no page to spare. The arena's rows an open writes would then follow
that run on its third page, which has about 1,500 B left, so `AO-block-rows` may take a page more;
that is not counted. The same seam is the candidate to go under zenoh-pico and not only even with
it: the run's three pages and the two `AO-block-rows` leaves come to four where the rows an open
writes are at most 5,604 B (16,384 less 10,780). They are 3,232 B for a dialler in pdef's form; the
twin's are not read yet, and decide it.

Which arrays of the region stand past byte 6,670 is read in section 8.16. The head's length sets where in a page the arena starts, and so which pages a
face's row and its link's buffers cross, which `AO-link-page` settles: this step is built after that
one, and the pages of both are read again then.

### 8.16 The heads of the state and of the engine, against the run's budget

The run a session's open writes is to hold in three pages (`docs/size/steps/tables-at-open.md`, the
section on one more session in 26 KiB): 1,300 B for the state's head, `AO-image-hot`, and 4,200 for
the engine's, `AO-engine-tail`, of 12,200 in all. This is what the fields come to at the code of
`c12bda99f52`. The offsets were printed by a test build of the engine with the comparison library's
features and limits, its test fields taken off, and set against the bytes a session's open left that
are not zero, as the pages test of that library prints them. A head's bytes are the sum of the fields
that stay. Nothing is built, and what aligning a head takes is not counted.

**The state fits, with 36 B to spare.**

| part | bytes | in the head | what goes behind |
|---|---:|---:|---|
| the image's count | 48 | 48 | |
| the queryables' plane and its rows | 184 | 56 | the Finals held, 128 |
| the faces' rooms | 704 | 0 | all: a face writes its own as it stands |
| the declaration watches | 1,264 | 120 | the watches' rows, 512, and the room of what was heard, 624 |
| the faces' plane | 4,040 | 392 | the queue's seats, 2,992, and the listeners' rows, 656 |
| the key space's state | 48 | 48 | |
| the handles of the application's other tables | 232 | 232 | |
| the head and the tail of the entities' tables | 328 | 328 | |
| what the faces were told (`ToldRows`) | 29,944 | 40 | six columns, 29,696, gone to the rows' slots (`AO-told-tail`), and the two sets of places, 208, which the first declaration writes |
| all | 36,792 | 1,264 | |

The listeners' 656 B are not a printed size: they are what the library's places are longer by than
the test build's, whose program declares no listener. They are read in the library's form before the
step is built.

**The byte of the first subscriber.** A session's first subscriber writes one byte of the state past
its head, at 11,984 of the block, and holds a page for it. It is the told set of the first entity
(`ToldRows::entities`): the told rows start at 6,672 and that column 5,312 into them. The column is
232 rows of 16 B, so a head that held its first row alone would send the second subscriber back to a
page of its own. The first rows of its three columns belong with the first rows of the tables, on
the page the first declaration writes whatever it declares. That page has room: its lane reads about
3,500 B of it free, where three more columns of 16 B widen the tables' step from 496 to 544 B. What
it costs, as that lane estimates: 4,800 B more reserved and never written, for a page less held by a
session with a subscriber.

Built, `AO-told-tail`, and not as columns of their own: a slot of a table has a part past its row
(`RowCell`), and a row's told set and what its retraction says lie there. A column beside the tables'
would have kept a second way to a row's place, a handle and three spans among the state's heads, and
the slots made of it to count. In the slot the set is found by the row's place, is made with the slot,
and lies on the lines the declaration writes its row in. The six columns, their two ways to be read and
the unwritten debts' unsafe reads are deleted, and the state keeps the sets of the rows told and gone
alone. A view of a table does not name the part: a lent slot's place is told by its metadata, and a
table that keeps its rows itself hands its view the bytes of a cell. A build that tells its one face as
it declares has no part.

A column packs what a slot pads: a told set is 136 B at 1,000 faces, and the 4 B of an id beside it
take 8. A key expression's slot keeps no such id, as the head the slot already has holds it past the
row's going; a write filter's slot has no head and keeps it. At that bound a slot's step goes from 48
to 184 B for a key, from 192 to 400 for an entity and from 168 to 312 for a filter, the state loses
109,888 B, and the block's rows end 800 B lower than before.

**The row itself, `AO-told-row`.** The slots' part cost what the columns did not: a column is written
where a row is told, and a slot's step is taken by every row made. In the library's form a key's slot
grew by 16 B, an entity's by 88 and a filter's by 24, whether a face was told the row or not, so a
session of 100 subscribers and 100 keys with no face held 10,400 B more. Two things in the part were
copies: what a retraction says, which the row says while it stands, and the set's own words, where the
row had bytes to spare.

So the row that went stays in its slot until its retraction was taken, retired and pinned as one a
call of which runs, and the retraction is read off it. The told set lies in the row, six bytes in the
library's form (`RowTold`), where the entities' key keeps its `KeyFacts` and a filter's verdict lost
its padding. The slot's part, the record of a retraction's words (`Debt`), the state of a slot kept
with no row, and the walk that dropped the debts as the tables end are deleted.

What the rows' tables take more than the same tables with no told set, in bytes, by the sizes of the
types in the library's form. The rows are entities and as many keys; the columns are what a session
wrote of them, of the 29,696 it reserved.

| faces told | rows of each | columns, written | the slots' part | the row |
|---:|---:|---:|---:|---:|
| 0 | 1 | 0 | 104 | 0 |
| 0 | 100 | 0 | 10,400 | 0 |
| 0 | 232 | 0 | 24,128 | 0 |
| 1 | 1 | 32 | 104 | 0 |
| 1 | 100 | 3,200 | 10,400 | 0 |
| 1 | 232 | 7,424 | 24,128 | 0 |
| 10 | 1 | 32 | 104 | 0 |
| 10 | 100 | 3,200 | 10,400 | 0 |
| 10 | 232 | 7,424 | 24,128 | 0 |

The count of faces moves none of them: a set has a bit for each place of the face table. The text of a
key or a filter that went is held until its retraction was taken, where before it went with the row.
At 1,000 faces a set is some 130 B of each row. The pages a session holds are not measured.

**The engine does not fit, by about 140 B.**

| part | in the head |
|---|---:|
| the engine's state, but for the 1,152 B of the periodic jobs' rows | 2,792 |
| the read slots, the due, the reader's seat, the head of the nodes that wait for an answer | 248 |
| the plans' head | 112 |
| the claims, the owners, the paths' tasks | 328 |
| the head of the answers owed | 72 |
| the requests kept, the node's clock, the read task, the deliveries | 456 |
| the head of the lists published | 112 |
| the planes' handles, the longest key | 64 |
| the lock, the flags and the zid | 156 |
| all | 4,340 |

Section 8.15's 4,110 was read before a table joined the engine: the nodes that wait for an answer
(`Answered`, 416 B), whose 32 rows the open writes. Its rows go behind as the others' do, a sixth
body of that step, and the 4,340 is without them. The zeros written over the lists published are gone
already.

The open's rows come to 2,976 B where their share is 2,900, as that lane reads them at the build's
own counts, so the four shares then come to 12,380 B, 92 past the three pages' 12,288. Two fields can leave the
head besides: why a look ended the session (`ended_by`, 88 B, of which the open needs the mark), and
the owner of each face (about 48 B), written as a face is owned. With both the run fits, and the
engine stands about 12 B past its own share where the state has 36 to spare. So the assertion that
binds is the run's, 12,288 B, and the shares under it are to be set by what each head came to.

### 8.17 What the open of two sessions holds, by place, and when the cell is done

The cell counts the pages a process writes while a listening and a dialling session come up, the two
together. Read of `3e2bf7d371b` in the form of one thread, page by page with the code that first wrote
each: 42 pages, of which 36 are the engine's and 6 are static data and the program's own. The bytes
in the 36 that are not zero are 7,265, under two pages' worth: the open does not write too much, it
writes it apart.

| place | pages, listening and dialling | bytes not zero |
|---|---:|---:|
| the process's pools: their record, the log's, the clock's registration | 3 | 629 |
| the block's head | 1 and 1 | 80 and 82 |
| the state's region, a bit of the faces a get asked | 0 and 1 | 2 |
| the seam and the engine, pages 7 to 10 | 4 and 4 | 1,099 and 1,075 |
| the arena's first rows: the planes' values, the faces' rows, their locks and links, pages 12 to 16 | 5 and 4 | 1,883 and 1,675 |
| the records of the lent byte cells | 2 and 0 | 133 |
| the rows of the link table | 3 and 1 | 272 and 51 |
| a list of free places | 0 and 1 | 10 |
| the keys' arena: the head of its free blocks, and the first key | 2 and 2 | 94 and 180 |
| the queues of the program's link | 1 and 1 | the bytes received |
| all of the engine's | 36 | |

**The sum.** The queues stay as they are, 2 pages, and the 6 that are not the engine's are not this
note's. The pools come to 1 page with their three records together. Then a session has **two pages**,
8,192 B, for the block's head, the state, the engine, the first row of every table an open writes and
the head of the keys: 1 and 2 and 4 are 7 of the engine's, 13 in all.

The three pages a session of section 8.16's run do not do: they come to 15. That run counts what the
open writes with zeros in it, 12,288 B, where a session's bytes that are not zero are 3,561 and
3,075. So a field the open writes with the zeros the block came with is either not written or stands
outside the two pages, and the run's assertion becomes 8,192.

**Section 8.18 replaces this sum.** The queues' pages are among the 6 counted here as not the
engine's, the first declaration's page was left out, and one of the 42 was the measuring tool's own.

**Completion:** 13 pages for the two sessions. Nothing is spare in it: one table whose first row an
open writes on a page of its own takes the cell back. So the step that lands last brings a test that
opens the two sessions in the library's form, holds the pages **of each place** and names the place
that grew. A test of the sum alone would let one place's gain hide another's growth.

The steps are the open's rows in one run (the open's lane), `AO-image-hot` once the report's copy has
left the engine, and the pools' records together. None of them alone, nor any two, brings the cell to
its end.

### 8.18 The block in two parts: what the open writes, and what its first use writes

A design; the print it is read from is built. The layout inside the block is the open's lane's
(`docs/size/steps/tables-at-open.md`, section 6), so this is a proposal to it.

**What was read.** `print_the_words_the_opens_of_two_sessions_leave_by_part` opens a peer that
listens and one that dials it over fresh pages, and prints the pages each wrote and the words
(8 B) each part of its block holds that are not zero. The figures are of the release profile. The
form is the engine's with the listener, the group, the replay cache, the periodic jobs, the read
team, the report's rows and 1,000 faces, over the host's tcp links: not the library's, whose faces
are fewer. The test profile is no measure of it: a face's row is 7,992 B there and 6,344 in release,
and copies carry a debug stack's bytes into rooms nothing wrote.

| place | field bytes | words the dialler leaves, B | the listener's, B |
|---|---:|---:|---:|
| the image's count | 48 | 48 | 48 |
| the state | 143,896 | 344 | 8,352 |
| the engine: its config | 432 | 320 | 312 |
| its limits | 600 | 552 | 552 |
| the report's copy of the plan | 520 | 328 | 328 |
| the owner of each face | 4,200 | 4,072 | 4,072 |
| its other fields | 3,064 | 1,136 | about 1,260 |
| the arena's small rows and the ports' | 1,296 and 25,488 | 624 | 728 |
| the faces' rows | 6,344 each | 3,064 | 6,536 |
| the fronts of the link's buffers | | 48 | 64 |

**What the dialler's words are.** The print compares each word with the one at the same place of a
second session that dials alike. Without the owners' table (a word a face, and one face in a
library's dialler) and the fields a test alone has, 808 words are left, 6,464 B:

| what a word is | words | B | where | why it is there, and what takes it |
|---|---:|---:|---|---|
| a small value or a mark | 312 | 2,496 | the face's session 51, its read half 26, the state 24, the peers' directory 18 | the same in both sessions as they stand at the open; some change later, so only those that never do can be shared |
| the limits | 138 | 1,104 | the engine 69, the face's session 69 | two copies of one snapshot (`SessionInitParams::limits` is the second, one a face). 78 of the 138 say "no bound", all ones |
| a place in the session's own block | 100 | 800 | the peers' directory 12, the read half 11, the state 9 | an address the block's start and a constant give again, where the reader holds the start |
| the config | 64 | 512 | the engine 40, the face's session 24 | the session's parameters copied for each face |
| what a frame left | 52 | 416 | the read half 31, the face's link and row 18 | no value: a record with rooms nothing wrote is moved by value, and the stack's bytes come with it |
| the report's copy | 41 | 328 | the engine | `HeldMemory` |
| the session's own | 35 | 280 | | the ids, the times, the sockets, the wakes |
| an address of the program | 30 | 240 | the peers' directory 7, the runtime 5 | the same for every session of the build |
| "no bound" elsewhere | 25 | 200 | the face's row 19 | all ones where zero could say it |
| an empty list's pointer | 11 | 88 | | 8, the address of nothing |

So 35 words of 808 are the session's own. The first 138, the report's 41 and the frames' 52 go
with no change of meaning, 1,848 B; the faces' copy of the config and the peers' directory, which
the build and the plan's offsets give again, are 61 words more, 488 B. That leaves 4,128 B of words.

**Four writes the open owes nobody**, found by the same print in the listener:

1. `RoomTable::over` writes an empty room for every face, 32 B apart: eight pages at 1,000 faces.
   Taken away (`AO-late-marks`): the open writes none, and a face that takes a place writes the ones
   before it.
2. The owners' table writes a word for every two faces: a page, and its bytes part the engine's
   fields. Taken away with it: a mark of zero is a row nobody owns, the first eight marks stay among
   the fields and the rest lie last in the engine's row of the arena.
3. The dial role's row is made in a session that dials nobody, ahead of the first face's: pages 13
   and 14 of the listener in section 8.17's map, 444 B not zero. `AO-dial-place` makes none.
4. A third row is written though one face was taken: a port's look asks for the place of its next
   link, and the row is made with it (`Session::free_place`, `row_for`), before a connection waits.

A walk of the rows for their marks also reads each of the 1,000 rows, 997 pages mapped to the
system's page of zeros. That is no memory of the process, but a fault each. Its caller is not read.

**The rules.**

1. *A region says when it is first written.* `ArenaPart::in_body`, which answers where a part lies
   and leaves what the open writes to a comment and to the order of the calls, becomes one answer a
   part: written at the open, or written on use. The image's fields and what lies past the arena say
   it in the same words. The plan sums the two apart, so the parts of the first kind are one run from
   the block's first byte and no call's place in `lay_out_open` decides it.
2. *A table is one or the other, and one table may be both.* A run has one end, so a single table may
   start in it and go on past it. The tables of a row for each link (the claims, the admission's
   rows, the faces' rows, the program's links) are therefore one table of one step, as the entity
   tables are in section 6.6 of that note, and a step of it is as long in every session:
   a link's queue, whose length the limits set, lies outside the step. The row of the session's first
   link ends the run and the next starts what is written on use. Reaching a row costs what it costs now. The
   run ends in the first face's row in every session: the dial role's where the session dials, and
   where it dials nobody the first place is left to the first face it takes (`AO-dial-place`), so
   no role's row lies ahead of it and the count of places is the faces' and the groups' alone
   (`arena::places_of`). A build that takes no face beside its dial role's reaches that row with no
   look (`PumpRows::dial`). One queue lies in the block, past the table: that of the session's first
   link. Each other link's is mapped as
   its link stands, for a listener's queues, all reserved, would take about 288 MB at the default
   limits.
3. *A fresh page's zero is the arena's promise.* A part is made by the bytes that are not zero. No
   maker writes a zero or an empty mark; the empty value of a row is the zero one, and a place taken
   again is cleared by the one who takes it. Memory not said zero is cleared once, by the arena.

**The regions.** Bytes are the library's where section 8.16 states them, and otherwise this print's.

| region | bytes | first written |
|---|---:|---|
| the state's heads, the image's count among them | 1,264 | at the open |
| the engine's fields, less the limits, `ended_by` and the owners | 3,604 | at the open |
| the session's own small rows: the records, the wait for room, the runtime, the texts, the peers' directory, the reads' waits, the entropy, the wake, the ABI's places the open writes, the admission | 2,976 with the claims and the admission's rows | at the open |
| row 0 of the links' one table: the face's written fields | 3,800, the share of `AO-face-head` | at the open |
| row 0 of the program's links | about 200 | at the open |
| the first link's receive queue, its first bytes | what a handshake brings | as the link opens |
| the face's late parts; rows 1 and on; the ports' and groups' rows past those the config names | | on use |
| the state's tables: the rooms, the watches, the seats, the listeners' rows, the told columns | 35,528 | on use |
| the engine's rows; the filters' verdicts, ways and prepared puts | 13,296; 9,020 | on use |
| the first link's receive buffer and its first transmit slot, the handshake read into one and written in the other | 2,048 and 2,064 | as the link opens |
| the other links' buffers and slots, the cells, the reassembly, the handed legs, the kept records | | on use |
| the peers' pools, the gossip, the lookup, the ABI's other places | | on use |
| the limits, where a config chose others than the build's | 600 | at that open alone; else the build's own are read where they stand |
| the application's rows and the keys | | on use, by the first declaration |

**The sum.** 1,264 + 3,604 + 2,976 + 3,800 + 200 is 11,844 B of fields. The first link's receive
buffer and transmit slot are written as it opens too: 109 B and 24 B not zero on two pages of the
listener in section 8.17's map. Whole, as the run has one end, they bring it to 15,956 of four pages'
16,384, which leaves 428 for the queue's first bytes. So a session's run is **four pages** with its
queue's page among them, where today the queue is a page beside them. Two conditions are read before
their step is built: that the face's written fields come to 3,800 B in the library's form (their words
are 3,064 here, and 1,928 without the limits, the config and what a frame left), and that a
handshake's bytes fit in what is left.

The cell's scene declares each session's entities before it reads its pages, so the first
declaration's page counts too: a row and its key, which meet on one page by `AfterArena`. It cannot
join the run. The rows grow down from where they meet the keys, which grow up, and the run's end is
taken by the links' table, so a session is **five pages**.

The pages that are not the engine's were read since: of the 42, one was the measuring tool's, two
are the queues counted above, and one is a row the process's table of engines grew by
(`GrownPlaces::take` maps a page for it). The process's static data and the program's own session
objects hold one each, which any library's do. So:

| | pages now | after |
|---|---:|---:|
| the two sessions, their queues among them | 33 | 10 |
| the pools | 3 | 1 |
| the grown row of the table of engines | 1 | 0 |
| the static data and the program's objects | 2 | 2 |
| all | 39 | **13** |

**Three pages for a run, and so 11,** is not shown and not ruled out. The fields would have to come
from 11,844 B to under 8,176, less the queue's first bytes. The words left after the cuts above are
4,128 B; what decides it is how many of a head's fields the open leaves zero: the state's 1,264 B hold
344 of words and the engine's 3,604 about 1,450. Rule 3 sends such a field past the run with the late
ones, and each is read for that as its head is made.

**A question, not read:** whether a link's bytes can be read where the queue holds them, with no copy
into the receive buffer. The buffer would leave the run, which then comes to 13,908 B: a page less only
once 1,620 B of fields and the queue's first bytes go too.

**A page each session can lose at once.** The first key starts on a page's last bytes:
`3e2bf7d371b` left 86 and 172 bytes not zero on the page where the rows meet the keys, and 8 on the
next. `AfterArena::MEET` parts that page as the rows' bytes and the keys' are to each other, which
leaves the keys fewer bytes than the first ones take. A floor under the keys' share, of the keys of a
declaration or two, takes that next page away in both sessions.

**The steps.** None waits for a later one.

| step | what goes | whose | pages |
|---|---|---|---:|
| the keys' share of the meeting page has a floor | the crossing | the open's lane | 2 |
| the report lays the plan again | `HeldMemory` and its copy | the open's lane | with the next |
| `AO-image-hot` | the state's tables past its heads; both copies of the limits; `ended_by` and the owners out of the engine; the first, second and fourth writes above; the rooms a frame's bytes come into, written in place | this lane | 7, and by the faces a listener holds |
| `AO-session-tells` (built) | the marks of the whole session out of the dial role's row: the parts owed, the send lock's tell, the tell to sort | this lane | 0 by itself |
| `AO-dial-place` (built): no dial role's row in a session that dials nobody, whose first place the first face takes | the third write above, the set of no rows and the count that told the two sessions' places apart | this lane | 2, the listener's |
| the first rows of the process's table of engines in its static data | the page `GrownPlaces` maps for one row | this lane | 1 |
| the parts say when they are written | `in_body`, the order by hand, `OPEN_ROWS_MOST` | the open's lane | 0 by itself |
| the links' one table, and the first link's queue in the block | the rows of the claims, the faces and the program's links as tables of their own, and that queue's block | the open's lane | 11 |
| the entities' list of free places beside their first rows | its page | the open's lane | 1 |
| the pools' three records on one page | the log's and the clocks' records apart | this lane | 2 |

The pages are section 8.17's map of `3e2bf7d371b` read against the regions, not measured of a build:
26 of the 39.

**The test.** One test opens the two sessions in the library's form and asserts that every page
written before the first declaration lies in the run, and that the declaration writes one more,
naming the part that a page outside them belongs to; `region_pages` has the
sessions and this print has the parts and the count of pages written. It holds all three rules: a
part that lies about when it is written, a table that parts the run, and a maker that writes a zero
each show as a page outside. It lands with the step that brings the last page in, and until then the
print states what is still outside.

### 8.19 Every page of the two forms, and what brings them under the sum asked

Read at `7105f524875` in the library's two forms, the arrays of the measuring program left out:
152,000 B of the process's own with several threads and 135,616 with one. That is 36 pages and 32,
and 4,544 B of the library's objects in the program's memory, 2,272 a session. A page of static data
and a page only read are the process's own in neither number: eight of the listener's were mapped by
a read alone, the marks of face rows nobody made, and the system's page of zeros answered them, a
fault each. `BlockRows` now walks to the last row made and maps none of them.

A page is a line below, with the bytes in it that are not zero as the sessions stand open.

| place, and who writes it first | dialler, several / one | listener, several / one | goes by |
|---|---:|---:|---|
| the state's heads (`take_block`) | 88 / 88 | 86 / 86 | packed |
| the faces told of the first subscriber (`ToldRows::tell`, by `get_legs::set_bit`) | 2 / 2 | | the row itself (`AO-told-row`) |
| the engine's fields, first page (`write_laid_out`) | 85 / 101 | 157 / 95 | packed |
| the engine's fields, second page (its lock, its state) | 50 / 138 | 40 / 124 | packed |
| the engine's fields, third page (`place_in`) | 980 / 847 | 979 / 849 | packed |
| the parked waits | 215 / | 219 / | packed |
| the records of the lent cells | / 189 | / 193 | packed |
| the open's small rows (`place_head`) | 616 / 741 | 623 / 678 | packed |
| the first face's row, its front | 663 / 564 | 450 / 503 | packed |
| the first face's row, its session and the receive buffer | 274 / 26 | 584 / 181 | packed, the buffer not written |
| the first transmit slot | 26 / | 24 / 24 | packed |
| the first slot of what a peer declares (`take_span_slot`) | 10 / 13 | 42 / 42 | a page's other half |
| the list of rows published (`RowList::write`) | 12 / | | a page's other half |
| the first plan's slot (`Plan::init_at`) | 1 / | 1 / | its three words to the operation's hold |
| a program's link rows (`write_row`) | 59 / 55 | 7, 168 and 100 / 156, 103 and 16 | packed |
| the application's first row and key | 166 / 171 | 94 / 95 | stays |
| **a session** | **15 / 12** | **15 / 14** | |

| outside the sessions | pages, both forms | bytes | goes by |
|---|---:|---:|---|
| the pools' head, and the log's record past its ring | 2 | 629 | the ring at the region's end, so one page |
| the two links' queues, mapped apart | 2 | 79 / 98 | the block's (tables-at-open, 6.11) |
| the row the table of engines grew by | 1 | 17 | a first row in static data |
| the last page of the pools' mapping, an empty mark in a place for a program's clock | 1 | 1 | not written |
| **all** | **6** | | |

**What packing alone gives.** Section 6.12 of `tables-at-open.md` comes to a run of four pages and
two pages where two parts meet: 12 for the two sessions, and 1 outside them: 13 with one thread.
With several it is 16, as that sum leaves out the list published and the plans' slots, which are
read above. Neither is under the sum asked. So packing in that order stops at 16 and 13, and what
stops it is not bytes, which come to under 7,000 for the two sessions, but two things:

- *ends.* A table grows from one end, and shares a page only where its first row meets another's.
  A run has two ends and so has a page. The tables an open writes one row of are the links' step, the
  peers' pools, the first queue, the application's rows, the keys and, with several threads, the
  list published: five and six.
- *prefixes.* The receive buffer and the transmit slot are 2,064 and 2,080 B of a run for about 110
  and 24 written.

**The larger structure: one place a session, in the order it is written.**

| part | what changes | what it frees |
|---|---|---|
| the first face's row ends the run at its lower end | the faces' rows lie down from the run, before the count: a row is reached by its number and a step below zero, as it is by one above, so no read of a row asks whether it is the first. No step of link cells and row together, as only the first row was to share the run | the run's second end |
| the first link's bytes are read where the queue holds them | the receive buffer is written only where a frame wraps round the queue's end | 2,064 B of the run, and a copy of each batch |
| the pools' first slot ends where the run starts, and the queue starts where the run ends | the run's two ends each take a table | a page a session |
| the application's rows end where the keys start | as now | |
| a plan's words, and which entry is the operation's own message, lie in the hold of the operation that took its slot | the slot itself is written by an operation that tells a group a change | a page a session, several threads |
| a field the open leaves zero lies past the run | rule 3 of section 8.18 | about 1,000 B |

The run's bytes, where a page is 4,096:

| what | fields | after |
|---|---:|---:|
| the state's heads and the image's count | 1,264 | 1,000 |
| the engine's fields, the report's copy gone | 3,084 | 2,750 |
| the open's small rows | 2,976 | 2,600 |
| a program's first link | 624 | 624 |
| the first face's written fields, its copy of the limits gone | 3,000 | 3,000 |
| the first transmit slot and its table's links | 2,080 | 2,080 |
| the first slot of the pools, and the first bytes of the queue | 234 | 234 |
| all, of three pages' 12,288 | 13,262 | 12,288 |

The left column is read; the right one is what each part may keep, and leaves nothing over. It is the
condition of the third page, not a finding: each head is read for the fields the open leaves zero as
its step is made, and 4,128 B of words that are not zero (section 8.18) say there is room for it.

| | several threads | one thread |
|---|---:|---:|
| now | 36 | 32 |
| packed in the order of 6.12 | 16 | 13 |
| the larger structure, its run of four pages | **12** | **11** |
| the larger structure, its run of three | 10 | 9 |

A session is then the run and the page where rows and keys meet, 4 pages, and one more where the
several threads' session publishes: the page of its list; a run of four pages adds one to each. The
completion is the run of four, 12 pages and 11: it is under the sum asked in both forms, and asks neither that the run lose 1 KB of fields nor that the receive buffer leave it. The run
of three stays the step after it. The fields to go for it are named one by one before it is built.

**The steps**, in the order of what each frees; none waits for a later one.

| step | whose | pages, several / one |
|---|---|---:|
| the walk of the rows ends at the last one made (built) | this lane | 0, and eight faults |
| the pools' head on one page, the clocks' places unwritten, the first engines' rows static (built) | this lane | 3 / 3 |
| the plan's three words in the operation's hold (built); the entities' told rows beside the words every declaration writes (built) | this lane | 3 / 1 |
| the owners' marks past the first eight and the rooms of faces no link took, written by no open (built, `AO-late-marks`) | this lane | the packing |
| the first queue in the block (`ALLOC-link-rows`) | the open's lane | 2 / 2 |
| the engine's and the state's tables past their heads, and the limits' copies out | this lane | the packing |
| the told sets of a table's rows in the rows (built, `AO-told-tail`, `AO-told-row`) | this lane | the packing |
| the faces' rows down from the run's lower end | the open's lane | the packing |
| the first link read from its queue | this lane | with the run's third page |
| the test of section 8.17, by place | whoever lands last | 0 |

### 8.20 The warm part: what an open and the first work write, in one run

Section 8.19 packs what the open writes. What the first put, the first bytes read and the first end
of a link write lies elsewhere: at 336046410e4 a session holds a page more for each of a kept put, an
application's row given back, a key given back and an answer held. The rule for both is one: each
table's head and its first rows lie in the warm part, its other rows behind it, two tables set with
their first rows facing, and a list of the free rows is written from the first row given back on, not
at the open. A table says how many of its rows are warm and the plan places them, so no table is moved
by hand.

| step | what changes | what goes | pages of a session, read off the places |
|---|---|---|---:|
| `AO-prepared-apart` | the slots of the prepared puts (`HeldPuts`), 8,006 B between two parts of the state the open writes, are a row of the engine's late rows; the engine keeps their handle | the array in the engine, where the rows lie apart | -1 at the open, -1 at the first put |
| free rows | a table of rows given back keeps the count of the rows never used, and its list starts at the first one given back | the walk that writes the list | -1 at the first end |
| the program's places | the places of the ABI's objects an open writes lie beside the other rows it writes | a part of the plan of their own | -2 with several threads |
| the published lists | the two lists are one table, each row a place of both | the second table | -2 with several threads |
| the links' heads | a link's first transmit slot, its link words and its wake lie on one page | the pages between them | with the open's lane |

The state an open writes ends at about 4,600 B once the slots are gone. Where the rows are their
tables' (a build whose block is not the system's pages) nothing moves and the puts hold their slots.
None of these is a step of the first cache: the lines two sessions both map to the same set go from
ten to nine with the first of them, which is the estimate and not a measurement.

### 8.21 The lines of a step, and of a face

What a warm call costs a session of several is the lines it reads that the other sessions' calls
turned out: a cache of 32 KiB holds 512 lines in 64 sets of eight, and each session's block starts
at a page, so the line at one offset of every session lies in one set. Three rules lay the words
out, and none of them takes a byte:

1. **A structure is laid out as declared, its hot end against its neighbour's.** In the compiler's
   order the fields fall by alignment, so a word read at every step lies among those an open writes
   once. The parts of a face's row (`peer_row`, "Lines"), of its link's actions and send place, and
   of the read's record declare what a step reads, then what a send reads, then the rest, and two
   parts that lie beside each other turn those ends to each other. An assertion beside each holds
   how far the hot end reaches.
2. **What a step that finds nothing reads is one run after the session's state** (`Session`, from
   `direct` to `due`): the faces' table, the reading the dues count from, the rooms, what the last
   look left, the marks of a move and of the close, the wait's bound and the clock: 48 bytes and the
   table's and the clock's own on a 64-bit host, held by `Session::STEP_WORDS`. The face's words are one run too: the counts of its
   link's writes, its due, its marks and what it owes.
3. **No two of those lines lie in one set.** Where the row lies is the open's plan's to say, so no
   constant of the build holds this: `the_words_of_a_step_that_finds_nothing_share_no_set_of_the_cache`
   reads the runs off an open session (`Session::step_words`) in the build's own layout and counts
   their lines and their sets.

What an order cannot reach: the tables a face's lock guards, which stand by their own bounds, and
the words of a face's due, which a step reads once for each face. Every writer of a due or of a
write left owed with nothing of the session held would have to say that it moved it
(`Stirred::stir`) for the step to read the session's run alone, whatever its faces. Those writers
are a send that brings the batch's due forward, a request to close and a link's end asked from
another thread; the first writes in the core, which holds no handle of the session.

Starting each session's block a few lines further into its page ("colouring") keeps the same
offsets of several sessions in different sets. It takes no page where the block's size leaves a
tail in its last page longer than the offset, and no word, as the block's start is its page's; past
eight sessions it is the only way, since their equal lines overfill a set however few they are. The
pool places the blocks, so the offset is the pool's to give.

### 8.22 The pages a session writes while it runs

A session that is open and does its first work wrote one page more for each table whose first row
lay alone. The rule of 8.20 names where such a row goes; this step (`AO-first-rows`) lays three of
them where a page is written already, and moves no table by hand:

| the first row of | where it lay | where it lies |
|---|---|---|
| a pending query, and the first reply held for it | each at the start of its own table, the reply across two pages | the queries' table lies down from its end, so its first row meets the first reply's; the place in a page the keys start at (`AfterArena::MEET`) is chosen so the two are on one page |
| a prepared put | the middle of the engine's rows | the end of them, right before the first link's queue: the slots are given from the last one |
| a payload the process's pools hold | a page of its own | beside the clocks' places, at the pools' end |

A table that lies down beside no other commits its own rows as it grows (`column_down`), and the
tables that lie beside one another go on sharing one count of what they committed.

Read off the page map of two joined sessions over a transport in memory, in the build of the host
tests: once each did its first work, the session that listens holds 10 pages and held 12, and the
one that dials holds 8 and held 8. The page of the process's pools is reckoned and not read.

The test that holds these numbers counts the pages apart from the session's own body
(`pages_apart`): the body is as long as the features of its build make it, so a count that took it in
held in one build and not in another. Apart from the body, two joined sessions hold 3 pages and 1 in
the least build and in the one of every feature, and 5 and at most 4 once each did its first work.

That the first query's row and the first reply's lie on one page is a test
(`a_gets_first_rows_lie_in_one_page`) and not an assertion of the build: a build sets the tables'
limits, and with rows long enough no place serves, where the rows lie as before.

### 8.23 The lists of an allocator that nothing was given back to

The allocator of an area (`Tlsf`) keeps a control beside the blocks: a second-level bitmap for each
first level and the heads of the free lists. The lay wrote all of it, the bitmaps as no list and the
heads as no block, though the takes of an open are cut from the area's untouched tail and need none
of it. The levels already say what stands: the first-level bitmap, which the allocator holds itself,
says which second-level bitmaps hold a list, and a bitmap says which heads hold a block. So
(`CL-1`) a word is read only where the level above it says it stands, and is written with the first
free block laid there:

| the word | read before | read now |
|---|---|---|
| a second-level bitmap | by every search and every block laid or taken out | where the first-level bitmap holds its bit (`Tlsf::lists_of`) |
| a list's head | by every block laid or taken out | where its class's bitmap holds its bit (`Tlsf::first_of`) |

A block taken out of its list writes the head only where another block follows it, and does not read
it again to learn that the list is empty: the block's own two links say so.

The memory of the control needs no value, so an allocator is laid over a region a program lends as
over pages of the system. Estimated and not measured: an open leaves about five lines of data of the
lists untouched in the single-thread profile.

### 8.24 The limits a session keeps, in the width of their ranges

An open copies the build's limits (`SessionLimits`) from the image to where the session keeps them,
one word for each limit whose domain is more than one value, and writes over them what its config
states. The word was the machine's, eight bytes on a 64-bit host, and no range of the build's menu
passes four. So (`CL-2`) a snapshot keeps each limit in 32 bits on every target:

| what | on a 64-bit host before | now |
|---|---:|---:|
| the table in the image, and the copy a session keeps, of 72 limits | 576 B each | 288 B each |
| a limit's row (least, most, capacity) | 32 B | 20 B |

Keeping only the limits a config states and reading the rest from the image was weighed and not
taken: the image's lines are read all the same, and each read of a limit would have to ask which of
the two holds it.

A bound that is none is every bit of the word set, as it was of the machine's: a read widens the
word so that this value stays every bit set, with no comparison. The last value of the word is so no
bound, as it always was on a 32-bit target, and a larger one that a config states is refused.
Estimated and not measured: about nine lines of data fewer in an open.

### 8.25 What a first link writes, on pages of a count

A session's first link writes the front of six rows that lie far apart: its peers' pools, its receive
buffer, its transmit slot, the engine's rows, the program's first queue, and its face's row. Where in
a page each front fell was the sum of what the plan laid out before it, so a field added anywhere
ahead could push one over a page's end, and it did: rows grown by 1,104 B took two pages that held no
new byte. This step (`AO-warm-pages`) lets the plan choose the place instead of inheriting it.

| the run | what meets in it | where it lies |
|---|---|---|
| the peers and the links, in a session of many faces | the pools' slots, down; the first receive buffer and the first transmit slot, up | the two meet where the first slot ends on the page, whole if the pools keep their part of it |
| the links, in a session of one face | the end of the face's row; the first receive buffer and the first transmit slot, up | right past the row, where its last page holds a handshake's bytes of the slot, and else at the next page's start |
| the engine and the program | the engine's rows, whose end the first prepared put takes; the first program link's queue, up; past it the queries held, up, where the queue leaves the page a place | the rows end as far before the page's end as the first prepared put's takes do (`FIRST_PREPARED`) |

- A room of a page less one span lies ahead of each run (`ArenaPart::LinkBufferRoom`,
  `ArenaPart::EngineRowRoom`), and `ArenaPlan::place_on_pages` moves the run back into it once every
  row is laid out. No open writes the room.
- The first receive buffer lies ahead of the rings and the pool's others past them, however many the
  session's links share, so the first buffer and the first slot lie side by side in every session
  (`LinkRows::laid_apart`, `CountedByteCells::apart`). The table knows two places, the first cell's
  and the others': on a host the cells' length is counted from the buffers', so the table is no
  longer, and a target with no pages keeps its cells in one run and this code out.
- The process's dictionary of key ids starts on the page of the pools' marks, where it took two of
  its own.
- The queries a session holds unanswered are a row of the plan (`ArenaPart::HeldQueries`) right past the
  first queue, which the open writes the front of. They led the engine's rows, 150 KB ahead of that
  page, beside the subscribers' lists: once a list named its rows by their places and left, the first
  query a session answered wrote a page for its 16 bytes alone. The queues of the further links lie past
  them, still the arena's last rows. A queue longer than what the page has left takes the first query
  held to the page the queue ends on.
- Whether the pools meet the buffers is one answer (`LaidPlan::pools_meet_links`), asked by the walk
  that lays them out, the placing and the count. The rows of many faces part the first face's from
  whatever lies past them, so there the buffers take a page that is not the open's either way, and
  the pools share it. A session of one face has its row's last page beside them, which its open
  writes: past the pools, its first handshake record would take a page of its own before any peer
  declares. One face whose links share buffers that wait to be committed keeps them past the pools,
  the order a system that commits its pages in parts commits the two in.
- The page is shared by the batch (`TransportRows::front_in`): the first transmit slot lies on
  it whole where the pools keep 256 bytes beside it, and else by room for a Put of 1500 payload
  bytes, and the pools have the rest. Two batches of 2048 bytes and their heads are longer than a
  page, so at that batch a longer record writes the page after. A slot that not even a handshake's
  bytes of fit, past the heads of a hundred rings or at a batch that fills the page, lies on a page
  of its own, which the count below takes in.
- `Session::OPEN_PAGES` counts the pages each run lies on from the layout as the compiler reads it, and
  `OPEN_PAGES_MOST` holds the count, so a row that would push a front over a page's end fails the
  build and not a measurement.

The count is of every page the open and its first link write, in a session of one face, from the
block's first byte: seven at most, in each shipped form, and eight in a build with rustls, serial or
unixpipe links, whose listeners are longer than those of zenoh-pico's links and lie by value in the
port's row (`WIDER_STACK`). A first form of it counted from the page the
arena starts in, four at most, and rose where a state grew shorter: the arena then starts a page
earlier, and a page the engine fills anyway is counted. By that count the single-threaded extended
form had five. By this one it has seven, before and after its state lost 1,312 B.

What lay on a page too many was held in the front of the block and written by no open, so it lies in
rows past the faces' now, or in what already held it:

| what | bytes in the front | where it lies |
|---|--:|---|
| the seats of the faces' changes held untold, for the members of every group the build admits | 2,992 | `ArenaPart::FaceSeats`, for the session's own faces and groups |
| the publishers' history gates | 1,144 | the engine's late rows, made by the first gated publisher |
| the counts of a group's ended joins | 608 | the links' ledger, which keeps an ended link's |
| the gossip's dials under way | 568 at most, with its heads | `ArenaPart::GossipDials` |

Left of this step: the count goes to six once the listener's small tables take one stride with the
program's link rows and the write filters' verdicts, 552 B, leave the engine's front. The watches of
the peers' declarations, 1,224 B, lie in the front too. Where the memory
commits its pages in parts, the rooms lie in the runs that are committed whole at the open: they cost
such a system less than two pages a session of memory committed and not written.
