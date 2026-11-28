# Driver area of the pico client after the typed sinks (lane driver-diet)

The driver area (runtime and driver: executor, timers, links, platform) of the size ledger's case
`pico-client-coop-nostd` (`deploy/size_ledger.json`, `scripts/lib/size_ledger_gate.py`,
principle P9) is held to a ratchet of 22,810 B, against zenoh-pico's 16,049. Integration i read
22,810; main after integration j reads 23,804 (+994), over the limit the ratchet's 2.5% tolerance
gives (23,380). Integration k, this lane's base, reads 23,849 in its `--explain` document of
2026-11-28. A ratchet only moves down: this lane takes the growth back without giving up the
design that brought it (a closed stack's links read and sent through as their own type).

Bytes below are the driver area's as the ledger places them: an inlined function's bytes are its
own file's, so a session-core function that inlines a link's entry carries driver-area bytes, and
a call in its place carries none of the callee.

## 1. What grew

By owner, i to k (`--explain`, owners of the driver area):

| owner | i | k | delta |
|---|---:|---:|---:|
| `wz_runtime_coop::ip_link` | 0 | 1,136 | +1,136 |
| `wz_runtime_coop::link_storage` | 1,424 | 2,000 | +576 |
| `wz_runtime_coop::stream_link` | 1,817 | 2,122 | +305 |
| `wz_session_core::byte_cells` | 488 | 695 | +207 |
| `wz_runtime_coop::transport` | 160 | 273 | +113 |
| `wz_runtime_coop::udp_link` | 1,122 | 1,233 | +111 |
| `wz_runtime_coop::session_drive` | 1,680 | 1,151 | -529 |
| `wz_runtime_coop::ip_stack` | 1,562 | 1,078 | -484 |
| `wz_runtime_coop::transport::state` | 916 | 665 | -251 |
| `wz_runtime_coop::kept` | 1,505 | 1,364 | -141 |

The symbols that carry the growth are new at k, and each is a session-core or engine function
holding driver-file bytes inlined into it:

| symbol at k | B in the area | of which | at i |
|---|---:|---|---:|
| `TxLease<IpLink>::acquire` | 370 | link_storage 279, ip_link 47, stream_link 44 | 0 |
| `TxRoute::write_n_msg` | 280 | stream_link 109, ip_link 107, link_storage 61 | 3 |
| `TransportTx::emit_on_link` | 170 | udp_link 57, link_storage 48, net 46, ip_link 19 | 0 |
| `SessionActionsBinding::record_established_at` | 188 | ip_link 142, time 35, link_storage 11 | 35 |
| `TxRoute::send_lent_on` | 103 | stream_link 58, ip_link 24, link_storage 21 | 0 |
| `SessionActionsBinding::release_link` | 66 | stream_link 50, stream 11 | 0 |
| drop of `(LinkState, SessionCore)` | 65 | stream_link 26, link_storage 14 | 11 |
| `TxRoute::flush_conduit` | 51 | stream_link 28, link_storage 14, ip_link 9 | 0 |
| `CoopEngine::link_turn` | 1,698 | ip_link 255, udp_link 76, stream_link 63 | 1,500 |

Beside them, the drivers' own entries are still there, the same bodies at i and at k:
`<UdpDriver as BoxedLinkDriver>::tx_slot_acquire` 121, `tx_slot_storage` 50, `tx_slot_abort` 14,
`link_ends` 61, `link_mtu` 69; `<StreamDriver as BoxedLinkDriver>::tx_slot_acquire` 152,
`tx_slot_abort` 40, `link_ends` 71, `link_mtu_for` 69, `close_blocking` 77,
`tx_slot_send` 527 (and udp's 202).

## 2. Why: one body behind a table, copies beside it

At i the session held each link as `dyn BoxedLinkDriver` and `dyn SessionDatagramLink`: a call
on a link was one indirect call, and each driver entry was one body, the one its table holds.
Integration j's base-td lane closed the set (`ClosedSet`, `SharedPump::Sink = IpLink`): a call on
a link is now `IpLink`'s entry, a test of the link's kind and the variant's body
(`on_variant!`). Two tables stayed built, and the bodies they hold were copied again beside them:

1. **Each driver's `BoxedLinkDriver` table.** The copying send
   (`link_storage::copied_send`, out of line so each kind carries a call and not a copy) reads
   `tx_slot_acquire`, `tx_slot_storage`, `tx_slot_abort` and `tx_slot_send` behind
   `&dyn BoxedLinkDriver`, and both drivers' `send_blocking` hand it `self`. So each driver's
   whole table is built, every entry a standalone body: k still carries the trait's default
   entries of `StreamDriver` (`set_idle_flush`, `watch_room`, `try_reserve_room*`,
   `block_first_*`), which nothing but that table reaches. The tag test calls a variant by its
   type, so LLVM copied those same bodies into each place the test was inlined: `TxLease::acquire`
   took both drivers' `tx_slot_acquire`, `tx_slot_storage` and `tx_slot_abort` (279 B of
   link_storage), and every holder that lets a lease go took both `tx_slot_abort`s.
2. **`IpLink`'s `SessionDatagramLink` table.** What a face keeps to wait on the link, and the
   session's gate, read it behind a table (`DynLink::into_dyn`, `transport/state.rs` and
   `wz-capi-coop/src/engine.rs`), so `<IpLink as SessionDatagramLink>::*` are standalone at k
   (`keeps_input`, a 3-byte body no direct caller would leave out of line, is there). The
   session's own calls inlined the same entries, the test and both variants, into `link_turn`
   (ip_link 255, udp_link 76, stream_link 63), `place_link_session` and `LinkSession`'s input.
3. **`IpLink`'s `BoxedLinkDriver` entries** have no table, but each was inlined where the
   session reaches it: a lease's give-back from every holder, the ends at establishment and at
   each visit, the close.

Offsets that hid part of it: the stream driver now names its input waiter (`WaitedByOwner`), so
`<StreamDriver as SessionDatagramLink>::service` and `service_within` (177 B each at i) are gone,
and the dial's place and the transport state shrank (-484, -251).

## 3. Steps

The rule both steps keep: one body per behaviour. The test of a closed link's kind is made in one
place per entry, and calls the variant's body that the variant's table also holds.

### Step 1 (a7336d6050): the drivers' entries out of line

`UdpDriver` and `StreamDriver`: `tx_slot_acquire`, `tx_slot_storage`, `tx_slot_send`,
`tx_slot_abort`, `link_ends`, `link_mtu`, and the stream's `close_blocking`, carry
`#[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]`, as the
stream's `wait_for_room` already did for the same reason. The slot profile, which has no closed
set, keeps them inlinable. Entries that read a field and no more (`link_rx_capacity`,
`link_subject`) and `send_blocking` (a call of `copied_send`) stay inline.

Removes the driver bodies copied into `TxLease<IpLink>::acquire` (link_storage 279, stream_link
44), `TxRoute::write_n_msg` (stream_link 109, link_storage 61), `TransportTx::emit_on_link`
(udp_link 57, link_storage 48, net 46), `TxRoute::send_lent_on` (79), `TxRoute::flush_conduit`
(42), the session's drop (40) and `release_link` (61): about 950 B of copies, each replaced by a
call of the body the table holds. Expected: -600 to -800 B.

### Step 2 (7e400ff187): `IpLink`'s entries out of line

Every entry of `IpLink`'s two trait impls is `#[inline(never)]` but the ones whose answer is the
variant's alone, which a caller's branch on them folds: `keeps_input`, `takes_input`,
`lends_until_next_receive` (true for both kinds), `open_blocking` (nothing for both) and
`batch_length_prefixed`. For `SessionDatagramLink` the out-of-line entry is the one the face's
table already holds, so it costs nothing new; for `BoxedLinkDriver` each entry the client calls
is one body of a test and two calls (about 20 B, some 12 of them).

Removes the tag tests and variant bodies inlined into `CoopEngine::link_turn` (ip_link 255,
udp_link 76, stream_link 63), `record_established_at` (ip_link 142), `write_n_msg` (ip_link 107),
`TxLease::acquire` (ip_link 47), `place_link_session` (ip_link 50), `send_lent_on` and
`emit_on_link` (43), `LinkSession`'s input (about 70); a call at each, its bytes the caller's.
Expected: -300 to -500 B.

### Measured after steps 1 and 2 (59df7d6be2)

Driver area 23,849 to 22,930 B (-919): under the limit of 23,380, still 120 over the ratchet's
row of 22,810. The receive path (pico-compare subprofile, callgrind Ir per message received)
read 3,190.7 against the control's 3,175.6 (+15 Ir, +0.5%; zenoh-pico 4,042.6): step 2 put a call
on the walk of a link's input.

### Step 3 (9cbf4a7fc9): the receive entries inline again

Every `SessionDatagramLink` entry of `IpLink` is inline again. The session's walk of a link's
input reaches them at each message received: the turn (`service`, `service_within`,
`uses_wake_budget`, `lost`, `take_rx_dropped`), the read (`recv_with`, `try_recv`), the take of
what was read (`keep`, `keeps_input`, `takes_input`, `lends_until_next_receive`) and the face's
facts (`holds_input`, `owes_write`, `owes_write_if_free`, `input_wait`, `room_wait`). Out of line
stay `IpLink`'s `BoxedLinkDriver` entries (the transmit slot's, the send, the room, the close and
the setup reads: ends, subject, credential, bounds) and step 1's driver entries, none of which the
input walk reaches. Expected: the receive path reads the control's Ir; the area gives back the
part of step 2 that was the receive side's, an estimated +150 to +300 B.

### Step 4 (8b354eb179): a closed link's bytes sent through its own type

The two drivers' `BoxedLinkDriver` tables were built only for the copying send: each driver's
`send_blocking` hands `copied_send` itself as `&dyn BoxedLinkDriver`. `IpLink::send_blocking` now
runs the same send as `IpLink` (`link_storage::send_copied`, the body `copied_send` is over a
table), so its slot entries are reached as `IpLink`'s, and no variant's table is built in the
closed set. Each variant still checks the answer as its own send did (`check_copied`, reached for
a stream link through `StreamLink::copied`). Open sets keep `copied_send` over the table.

Removes the entries only those tables reached, 409 B at k: `<StreamDriver as
BoxedLinkDriver>::link_mtu_for` 69, `set_idle_flush` 25, `watch_room` 23, `try_reserve_room*` 57,
`send_prioritized`/`send_urgent` 42, `send_blocking` 21, `link_rx_capacity` 21 and the small rest;
`<UdpDriver as BoxedLinkDriver>::send_prioritized`/`send_urgent` 42, `send_blocking` 21,
`peer_credential_zid` 18 and the small rest. `copied_send` over the table (182) goes with them,
and its body comes back once inside `IpLink::send_blocking`. Expected: -350 to -450 B. A send handed
over as bytes no longer goes through a table: two direct calls where it took one indirect.

## 4. Expected result

Driver area of `pico-client-coop-nostd` after step 4: about 22,750 B (22,650 to 22,880), from
22,930 measured after step 2; the row is 22,810. The receive path: the control's Ir. These are
estimates from the explain rows of k; nothing was built in this lane, and the ledger's measure
after the merge decides.

A send through a lease now costs a direct call of `IpLink`'s entry and one of the driver's, where
i paid one call through a table; a receive is the tag test and the variant's body inline.

Left as it is: heap-native's link storage. `heap_link_buffers` (573 B at i) is inlined into
`begin_initiator` at k (part of its +339) with `own_link_buffers` (321) out of line: one caller
each, so one body each and no copy; the +87 net is the split, not a duplicate.

Not taken:

- A generic `copied_send` over each driver type would drop the drivers' tables and copy the send
  once per kind, which is what the table spares.
- `IpLink`'s entries out of line alone would still copy each variant's body into its entry
  beside the body the variant's table holds; step 1 is what makes them one.
- Calling a variant through its table from the tag test does not hold: LLVM reads a known table
  and inlines the entry again.

## 5. Verification for the main session

From `crates/`:

- `cargo test -p wz-runtime-coop`
- `cargo test -p wz-capi-coop` (the closed set's users)
- `cargo clippy -p wz-runtime-coop --all-targets -- -D warnings`
- `cargo clippy -p wz-runtime-coop --all-targets --all-features -- -D warnings`

Then, from the repository root: `python3 scripts/lib/size_ledger_gate.py --check`, and its
`--explain` for the driver area of `pico-client-coop-nostd` to read each step against section 3.
