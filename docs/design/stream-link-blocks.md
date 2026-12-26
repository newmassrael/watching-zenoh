# A stream link's transmit block taken with its row

Status: design, 2026-12-13.

The structure that has a stream link (tcp, tls) take its
buffers when it takes its row, as a link over a program's transport takes its queues
(`HostLinkPages`, `crates/wz-capi-coop/src/arena.rs:4294`), so a host session reserves at its
open the rows of its links and not the bytes of links it has not opened or been given.

## 1. What a stream link holds today

Where the arena lends the links' buffers (`wz_links_lent`: the tables take their memory at the
open, `crates/wz-capi-coop/build.rs:494`), the plan lays out two tables for them at the open
(`LinkRows::lent_from`, `crates/wz-session-core/src/link/records.rs:978`):

- the transmit table: one ring of `LINK_TX_SLOTS` = 1 batch for each link the session may hold
  (`MAX_FACES` + `ACCEPT_PENDING` + its dials), a `LentByteCells` whose record, flags and cells
  are one span of the arena;
- the receive pool: `RX_POOL_BUFFERS` batches (4 unless the config lowers it, held to the links),
  a `CountedByteCells` the links share, a link holding one only while it holds part of a batch.

A link claims both in `LinkTables::claim` (`LentBuffers::buffers_for`,
`crates/wz-runtime-coop/src/link_storage.rs:453`): a free transmit cell, or
`LinkOpenError::Exhausted`, and the pool's handle.

With the host's pages (`HostPages`, the arena of every `os-host` build,
`crates/wz-capi-pico/src/session.rs:3983`) the whole arena is reserved at the open: address space,
and commit charge where the system keeps one. A page no link writes is never resident, but it is
reserved, and that is what a listener's reservation reads (`docs/pico-perf-matrix.md`, reserve).

## 2. What it is worth, stated first

For the host package measured (`host-peer-ext-admin`: 11 links, batch 65,535 bytes), the
transmit table is 11 x 64 KiB = 704 KiB of the open's reservation, and the receive pool 4 x 64 KiB
= 256 KiB. The package's listener reserves about 20.4 MB at its open against zenoh-pico's 8.4 MB:
moving the transmit table moves 0.7 MB of a 12 MB difference. The rest is not attributed yet, and
is attributed before anything else is changed for it (section 7).

## 3. What replaces the transmit table

In a build whose arena may come from the host's pages and whose links the arena lends (a cfg
`wz_link_blocks`, set by `build.rs` where `wz_links_lent` holds and the feature `host-pages` is
on), the transmit table takes one of two forms, chosen at the open by the arena's memory:

- the memory gives each link a block (`ArenaMemory::link_queues` answers `Some`, as
  `HostPages` does): the arena keeps the table's record and its flags, one per link, and no cell;
  a link that takes a flag reserves a block of `slot_bytes` of that memory, and gives it back
  before its flag;
- it does not (a program's memory, `zext_memory_provide`; a static block): the table as today.

`LinkQueueMemory` (`crates/wz-session-core/src/app_link_table.rs:1230`) moves out of the
program transport's table into the link module, compiled where either user is, and
`ArenaMemory::link_queues` loses its `app-transport`-only gate the same way: one memory serves
both a program link's queues and a stream link's ring.

The new table is a table of flags (`BlockCells` in `byte_cells.rs`), and its claim a
`BlockBuf`: the claim of the flag (`ByteBuf`, unchanged) and the block's memory. `TxRegion` gains
`RegionBytes::Block`, laid as `TxRegion::slotted` lays a table's buffer. `LinkTables::tx` is an
enum of the two forms in a `wz_link_blocks` build and the plain `LentByteCells` elsewhere.

The plan keeps the table's record and flags in its rows and leaves the cells out of the
reservation, as `ArenaPlan::reserved_over` (`crates/wz-capi-coop/src/arena.rs`) leaves out the
queues of a program's links past the first; the lend of the table lends the flags alone.

A dial walk's look takes a transmit slot today where the plan laid no table for it
(`ArenaPlan::lay_lookup`, `crates/wz-capi-coop/src/arena.rs:2825`); in a `wz_link_blocks`
build the plan lays the look's own table of one cell (`look_up::cell_holding` of its sockets, a
few hundred bytes), so a look never maps pages.

The receive pool stays in the arena: it is the session's, not a link's (its count is
`RX_POOL_BUFFERS`, not the links), a payload keeps a share of a pooled buffer that the C ABI finds
by its address in one table (`CountedByteCells::head_of`, `byte_cells.rs:421`), and a buffer per
link would make the reservation at the links' limit larger than it is now.

## 4. The order a link takes and lets go of its row

Taking, on a port (`StreamPort`'s `LinkListener::accept`,
`crates/wz-runtime-coop/src/ip_stack.rs:1472`) or a
dial:

1. the connection is off the port (a refused one is closed, not left queued: `ip_stack.rs:1480`);
2. the link takes a free flag of the transmit table; none free: `Exhausted`, no memory asked;
3. it reserves its block of the memory; none given: the flag is given back (a `Release` store,
   nothing written through it) and the link is refused `Exhausted`;
4. it lays its ring over the block and takes the pool's handle;
5. the engine gives it a face (`take_face`, `crates/wz-capi-coop/src/engine/direct.rs:12830`); a
   link past `max_faces` is dropped, which gives back what steps 2 and 3 took.

Letting go: the link's `TxRegion` drops its ring first (it is declared before the bytes,
`records.rs:94`), then the block goes back to its memory, then the flag is given back. The flag
last: a claim that finds it free reserves a block of its own, and no holder of the old one is left.

## 5. The refusal path

A link refused for want of a block is refused as one that finds every row held, on the paths that
refuse that today: the port's `next_accepted` answers the refusal and the session judges it
(`port_refused` with `PortRetry::Behind`, `direct.rs:12816`), a dial's open answers it and is
tried again at its next turn. Nothing new reaches the wire or the program. On Linux a reservation
is address space under the system's overcommit and is rarely refused; on Windows it is commit
charge and is refused when the charge is spent, which is when a session should refuse a link.

## 6. The images and an MCU

The cfg is false in every judged image, so none compiles a byte of it and none lays out its arena
differently:

| image | why the cfg is false | flash | RAM |
|---|---|---|---|
| nostd (`pico-client-coop-nostd`) | no `os-host`, so no `host-pages` | 0 | 0 |
| api (`pico-api-coop-nostd`) | no `os-host` | 0 | 0 |
| pdef (`pico-default`) | when this was read its links took the allocator's buffers as they opened, the form `docs/size/steps/tables-at-open.md` retired | 0 | 0 |
| an MCU (static blocks) | no `host-pages`; the arena is a static block | 0 | 0 |

An MCU keeps the static arena by design and not by a switch: its RAM is known when the image links,
it has no pages to map, and an open that succeeded refuses no link for memory. The choice is the
memory's, as it is for a program link's queues: a host build that wants every byte reserved at the
open provides its memory (`zext_memory_provide`) and keeps today's table.

The host package compiles it: a few hundred bytes of text (the claim's two forms), its open's
reservation 704 KiB smaller, and 64 KiB more for each link it holds. The per-link slope is the
package's batch (65,535 bytes against zenoh-pico's 2,048, `Z_BATCH_UNICAST_SIZE`,
`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`), which this change does not move.

## 7. Before it: attribute the 12 MB

The listen line of the probe (`scripts/host-bench/perf_probe.c`) already says the library's
threads (`library_threads`). A library thread on a POSIX host is started with the system's default
attributes (`crates/wz-host-sync/src/unix.rs:484`), so its stack is the process's stack limit
(8 MiB where the limit is the usual one), private writable memory that a listener's reservation
counts. If the package holds one library thread more than zenoh-pico at its listen, that thread is
most of the difference, and a stated stack size, derived as `scripts/lib/stack_bound_gate.py`
derives the bound, is the change to make first. The probe should also print the arena's own bytes
(`zext_config_get_plan`, `session_bytes`) where the build answers it, so the arena, the image's
writable segments and the threads are read apart.

## 8. Steps

Each step a commit with its tests, red first:

1. `LinkQueueMemory` into the link module; `link_queues` gated on either user. No behaviour.
2. `BlockCells`, `BlockBuf`, `RegionBytes::Block`. Tests: a claim reserves one block and its
   drop gives the block back before the flag (a counting memory; red: the release in
   `BlockBuf::drop`); a refused block leaves the flag free (red: the give-back on the refused
   branch); a table whose flags are all held asks the memory nothing (red: flag before block).
3. `LinkTables::tx` of two forms, `buffers_for` refusing `Exhausted` when the memory refuses
   (`link_storage.rs` tests, red: the mapping of the refused block), the plan's reservation and
   lend (as the program queues' test that the lend fits the reservation exactly), the look's own
   table.
4. The cfg in `build.rs`, `host-pages` turning on the session core's form. Checks: the coop crate
   without `host-pages`, and the size verdict of the three images at 0.
5. The reserve cells read again: the package's tcp listener 704 KiB less at its open, 64 KiB more
   per link.

## 9. Open questions

- Whether the at-open form's word, that a session takes no memory after its open, may give way on a
  host for a stream link as it already has for a program link. This design follows that precedent;
  the alternative is a switch of the host build, off by default.
