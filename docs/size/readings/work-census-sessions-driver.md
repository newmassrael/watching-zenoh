# The work of wz's sessions, driver and transport areas, against zenoh-pico's

Measured 2026-12-09 at `c2b25db097` (`size_ledger_gate.py --explain --lines '.'`, the cases
`pico-peer-coop` and `pico-client-coop-nostd`): every wz and zenoh-pico line of the three areas,
grouped by the function body it lies in, and every body put in one family of work by its name.
The table comes first; what each family is, and what follows from it, after.

## 1. The table

Bytes are the bytes the line table places in each body (line-covered: 158,442 of the 167,263 B
of wz's three areas in the peer, 95%; 60,312 of zenoh-pico's 63,815). The three areas are read
together because the two libraries draw the line between them at different places (section 4):
a family's work is compared whole, wherever each side counts it.

| family | peer wz | peer pico | excess | client wz | client pico | excess |
|---|---:|---:|---:|---:|---:|---:|
| read turn | 23,195 | 2,966 | 20,229 | 11,662 | 1,811 | 9,851 |
| declare | 21,671 | 4,402 | 17,269 | 20,096 | 4,402 | 15,694 |
| publish/tx | 21,520 | 4,582 | 16,938 | 21,117 | 4,582 | 16,535 |
| links | 21,478 | 6,562 | 14,916 | 17,082 | 6,562 | 10,520 |
| open/close | 17,429 | 3,875 | 13,554 | 10,816 | 3,662 | 7,154 |
| peers | 12,742 | 7,168 | 5,574 | 6,909 | 5,512 | 1,397 |
| platform | 6,636 | 3,595 | 3,041 | 4,824 | 3,595 | 1,229 |
| inbound | 5,732 | 3,182 | 2,550 | 4,278 | 3,182 | 1,096 |
| scouting | 4,738 | 2,504 | 2,234 | 0 | 7 | -7 |
| matching | 4,195 | 3,009 | 1,186 | 3,930 | 3,009 | 921 |
| sieve | 988 | 0 | 988 | 988 | 0 | 988 |
| interfaces | 1,729 | 883 | 846 | 0 | 883 | -883 |
| text | 5,088 | 4,272 | 816 | 3,775 | 4,272 | -497 |
| unclassified | 622 | 72 | 550 | 700 | 72 | 628 |
| lease | 1,570 | 1,026 | 544 | 1,542 | 687 | 855 |
| transport | 5,478 | 5,297 | 181 | 4,065 | 5,027 | -962 |
| payload | 1,068 | 2,094 | -1,026 | 1,068 | 2,094 | -1,026 |
| interest/replay | 2,563 | 4,823 | -2,260 | 2,443 | 4,823 | -2,380 |
| total | 158,442 | 60,312 | 98,130 | 115,295 | 54,182 | 61,113 |

What each family holds, with zenoh-pico's body that does the same work and the kind of the
difference (P: zenoh-pico does the same work; M: the work of the no-heap form, which zenoh-pico
does with its allocator; W: work zenoh-pico does not do):

| family | wz bodies (peer B) | zenoh-pico counterpart | kind |
|---|---|---|---|
| read turn | `Session::session_turn` 4,280, `SessionState::look::<DirectIo>` 3,829, `Session::look` 2,830, `link_wait` 2,469, `ReadSink<DirectSink>` 2,248, `FaceRx::serve` 1,661, `pump` 1,064, `row_turn` 1,026 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(` 1,308, `vendor/zenoh-pico/src/system/unix/network.c` @ `z_result_t _z_socket_wait_readable(` 396 | P |
| declare | `Session::declare_row` 5,000, `undeclare_row` 1,591, `declare_own_key` 1,131, `declare_key_row` 994, `admit_listener` 787; the tables `session_tables` 10,937 and `slot_map` 6,343 as modules | `vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_declare_subscriber(`, `vendor/zenoh-pico/src/session/resource.c` @ `z_result_t _z_register_resource_inner(`, `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_t _z_register_subscription(`; its lists in its language area (section 4) | P, M (tables) |
| publish/tx | `fan_out_unheld` 2,548, `put_on_links` 2,346, `TxRoute::write` 1,802, `send_as` 1,682, `hand_lent_push_held` 1,432, `decide_put` 1,195, `send_on_links` 784, `call_pinned` 631 | `vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_write(` 328, `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(` 1,261 | P |
| links | `StreamFlow::receive` 2,526, six bodies of `LinkSupervisor<.., 11, registry::Sets>` 2,451 (named without their method in the report), `begin_initiator_for` 1,888, `dial::begin` 843, `bind` 799, `hand_over` 700; `erased_socket` 1,775 as a module | `vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_open_link(`, `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `z_result_t _z_tcp_open(`, `vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @ `z_result_t _z_udp_unicast_open(`; the erasure is `vendor/zenoh-pico/include/zenoh-pico/link/link.h` @ `typedef struct _z_link_t {` | P, M (`link_region`) |
| open/close | `Session::assemble` 3,832, `open::region::lend_session` 2,802, `open_links` 2,708, `CoreGuard::drop` 749, `z_open` 725, `close` 684; `arena` 3,033 as a module | `vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open(` 558, `_z_session_init` 454 | P, M (arena, plan, image) |
| peers | `place_link_session` 2,578, `TransportState::listen_row` 1,551, `end_links` 1,484, `dial_besides` 1,081, `take_dial_answer` 826 | `vendor/zenoh-pico/src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(`, `vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(`, `vendor/zenoh-pico/src/net/session.c` @ `static z_result_t _z_open_connect_locator(` 1,138 | P |
| platform | the runtime's `init_core` 739, the link FSM's `process_event` 507, `block` 375, the host's futex and sleep | `vendor/zenoh-pico/src/runtime/executor.c` @ `_z_executor_status_t _z_executor_spin(` 557 | P |
| inbound | the timed runtime's dispatch 1,820, `dispatch_record_with_local` 1,021, `dispatch_declare_record` 996 | `vendor/zenoh-pico/src/session/rx.c` @ `z_result_t _z_handle_network_message(` 635 | P |
| scouting | `z_scout` 1,650, `scout::members_walked` 1,339, `parse_multicast_locator` 559; modules `look_up` 1,855, `scouting_host::hello_table` 1,178, `window` 1,075, `wz_runtime_posix::scouting` 906 | `vendor/zenoh-pico/src/session/scout.c` @ `_z_hello_slist_t *_z_scout_inner(` 1,992 (the `Z_FEATURE_SCOUTING == 1` definition), called by the open too: `vendor/zenoh-pico/src/net/session.c` @ `_z_scout_inner(` | P |
| matching | `declare_filter_matching_listener` 902, `unwatch_filter` 776, `declare_filtered` 557 | `vendor/zenoh-pico/src/net/filtering.c` @ `z_result_t _z_write_filter_create(` 895 | P |
| sieve | `handshake_sieve`'s `take` 988 | none: zenoh-pico reads a handshake into a buffer of its batch, `vendor/zenoh-pico/src/transport/common/rx.c` @ `_z_zbuf_t zbf = _z_zbuf_make(Z_BATCH_UNICAST_SIZE);` | M |
| interfaces | `interfaces::ask`'s visit 871, `Fold::keep` 473, `each_interface` 295 (the module: 2,266) | `vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @ `bool _z_udp_unicast_interface_iterator_next(` 216, with its init and clear 388 in all | P |
| text | locator and address text, `locator_text::reading`, `kept_text`, `address_text` | `vendor/zenoh-pico/src/link/endpoint.c` @ `z_result_t _z_endpoint_from_string(`, and a socket's addresses as text, `vendor/zenoh-pico/include/zenoh-pico/link/transport/socket.h` @ `z_result_t _z_socket_get_endpoints(` 495 | P |
| lease | keep-alive and lease dues | `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(` | P |
| transport | the link's life and its actions (`link_life`, `session_actions`, `unicast_link`) read from the engine | `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `static z_result_t _z_unicast_handshake_open(` | P |
| payload | sample and encoding | `vendor/zenoh-pico/src/net/sample.c` @ `z_result_t _z_sample_copy(_z_sample_t *dst` | P |
| interest/replay | the replay of declarations to a new face | `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_declares(` | P |

Two corrections to the figures the lane started from:

- zenoh-pico's 495 B beside wz's `interfaces` is `_z_socket_get_endpoints`, the text of a
  socket's two addresses, which is `text`'s work; zenoh-pico's walk of the interfaces is the
  iterator's 388 B. wz's module is 2,266 B in the peer and 0 in the client.
- `erased_socket` (1,775 B) is not work zenoh-pico lacks: it is the table of a socket type's calls,
  as zenoh-pico's link value holds its function pointers. It is counted in `links`.

## 2. What is work zenoh-pico does not do (W, M)

The pico cases already build no extension of wz's: their resolved features (`cargo tree -p
wz-capi-pico --no-default-features --features os-host,link-udp,peer -e features`) name, beyond the
roles and codecs, only the memory form and the no-heap contract:

- `wz-capi-coop`: `c-library-form host-pages host-sys listen lookup-walk scout scout-datagram
  tx-lend-only`;
- `wz-runtime-coop`: `alloc listen reassembly reassembly-slots session-unicast
  session-unicast-accept single-context transport-batching transport-keepalive` and the codecs;
- `wz-session-core`: the protocol's planes and codecs, and `heap-tables-refused
  limits-lent-at-open peer-row-pools rx-lent-only rx-in-place session-fixed-storage
  storage-profile tx-lend-only`.

So no row of the table is a wz extension the preset could leave off. The work zenoh-pico does not
do is the no-heap form itself (M): the arena and its plan (`arena` 3,033, `open::region` 1,367,
`image` 464), the tables in it (`slot_map` 6,343, `row_pool` 2,691, `key_arena` 1,796,
`chunks` 485), the link's regions (`link_region` 1,717, `link_storage` 628) and the sieve its
fixed buffers need (988). Peer total about 19.5 KB. Each is the C library's contract (owner
2026-11-23: the library is built no_std and no-heap; `os-host`'s note in
`crates/wz-capi-pico/Cargo.toml`), not wz's choice of the preset: leaving any of them off is the
owner's decision, which this note does not take. One row is a seam defect inside it:

- **A1.** The on-use column (`wz_session_core::on_use`, 1,009 B inlined in `listen_row` and
  `session_turn`) is linked in `pico-peer-coop`, a build without `tables-on-use`, whose tables
  take their memory at the open (`crates/wz-capi-coop/build.rs`, `table_policy`). The column is
  compiled under `alloc` alone (`crates/wz-session-core/src/lib.rs`, `pub mod on_use;`), and some
  table of the listening path (none in the client, which reads 0 B of it) names `OnUse` whatever
  the policy; which one is not yet found. The step finds it, makes its policy the build's
  (`StatePolicy` or `RowPolicy`), and holds the build without `tables-on-use` to no on-use column.
- **A1, read.** The table was the supervisor's ports (`LinkSupervisor`'s listeners and the ports
  kept apart to listen on again), `OnUse` whatever the policy. Made the transport's policy and
  lent by the open, the on-use column read 0 B in the peer, and the image +154 B: the lent rows'
  own shells came in its place (`retain_rows_at` 206, `remove_row_at` 118, `retain_erased` and
  `remove_erased` 39) beside the open's lend of two tables (`port_tables` 184, `assemble`
  +164), against `listen_row` -165, `session_turn` -252 and the column's own bodies -87.
  The cause is the shape, not the policy: a port is looked for by its row and taken out by a
  retain, a port with no listener kept in a second table. zenoh-pico holds its one listened
  locator in place (`vendor/zenoh-pico/src/net/session.c` @
  `z_result_t _z_open_locators_peer(_z_session_rc_t *zn, _z_string_t *listen_locator,`).
- **A1'.** One table of the ports' rows (`ListenRows`), a row for each port the configuration
  lists at the port's place in the list (`PortRow`: free, the port, or kept apart to listen on
  again): a port is reached by its row, let go of by freeing it, and never moved, so no retain,
  remove or find is compiled for it, and the open lends one table, not two.
- **A1', read** (pc5, one compiler, against `99eaca8f46`): the peer image 261,193 to 261,001 B
  (-192; -346 against A1 alone), api 580,290 to 580,249, the client and on-use cases unchanged.
  By body: the on-use column -1,009 (`drop_column` -60, `take_column` -27, the rest inlined);
  `listen_row` -299; `session_turn` -659 with the refusal of a port taken out of it
  (`port_refused_at`, 394 B, a body of its own now), -265 the pair; no `retain_rows_at`,
  `remove_row_at` or erased shell; the supervisor's bodies as they were (`ports_again_us` +38,
  `seen` -7). What is left is the open's lend of the one table (`listen_rows` 184,
  `assemble` +164): the cost every lent table pays in its own plan body and its own lend, which
  M1 (one description of a table's place) is the candidate for.

## 3. Where the work both do is larger (P), by its structure

The five largest families hold 82,906 B of the peer's 98,130 B excess. In most of them wz does one job
in more bodies than zenoh-pico does:

- **B1, read turn (+20,229 peer, +9,851 client).** zenoh-pico's read task reads its socket, decodes
  and hands each message on; the link's open, its lease and its reopen are tasks of their own. wz's
  read turn does the link's life in the same turn: the session state's look
  (`SessionState::look::<DirectIo>`, 3,829), the session's look under its lock
  (`Session::look`, 2,830, of which 794 B is the open's lookup from `look_up.rs`), the dues
  (`walk_dues`, `row_turn`), and `session_turn` and `link_wait` around them, beside the read itself
  (`ReadSink`, `FaceRx::serve`). The step reads the pair body by body first; the hypothesis to test
  is that the life's turn belongs out of the read, as zenoh-pico's lease and open tasks are, so the
  read is one body per link form.
- **B2, publish (+16,938, +16,535).** zenoh-pico has one put path (`_z_write` to
  `_z_send_n_msg` to the transmit path). wz has a form for each way a put meets its faces:
  `fan_out_unheld`, `put_on_links`, `send_on_links`, `hand_lent_push_held`, `decide_put` with
  its plan, and `send_as` with an owned message for a link that rewrites keys. The target is one
  put body over one face iterator, the plan and the rewrite as data of the face it reads.
- **B3, declare (+17,269, +15,694).** `declare_row` is already one body for every kind. The excess
  is its tables: `session_tables` and `slot_map` are the session's own containers, which
  zenoh-pico keeps in its generic lists and hash maps (`vendor/zenoh-pico/src/collections/list.c`
  @ `_z_list_t *_z_list_push(`), counted in its language area (section 4). The pair is read with
  zenoh-pico's language bytes before any step.
- **B4, links (+14,916, +10,520).** `StreamFlow::receive` (2,526) against zenoh-pico's
  `_z_link_recv_t_msg` and its stream form (457), and six bodies of the link supervisor
  instantiated over the registry's `Sets` (2,451) whose methods the report does not name. The step
  names them first (the explain report's demangled names end at the type), then reads each against
  zenoh-pico's link calls.
- **B5, open (+13,554, +7,154).** The plan, the arena and the region (M) and `assemble`,
  `open_links` and `lend_session` around them. zenoh-pico's open is `_z_open` and `_z_session_init`
  over its allocator. The step reads which part is the plan's (M) and which repeats the plan's
  arithmetic in each of the three bodies.
- **B6, scouting (+2,234 peer).** zenoh-pico's `_z_scout_inner` serves `z_scout` and the open's
  lookup. wz has one window (`scouting_host::window`) and two drivers around it, each with its
  sockets: `wz_capi_coop::scout` for `z_scout` and `look_up` for the open. The target is one driver,
  as zenoh-pico's, the lookup a window that ends at its first Hello.
- **B7, interfaces (+1,878 against the iterator).** One visit answers five questions
  (`interfaces::Question`), compiled whole wherever any is asked; zenoh-pico's iterator answers the
  one its scouting asks. The target is a visit for each question, so a build links the questions
  it asks.

## 4. The areas each side counts the work in

Two pairs of work fall in different areas on the two sides, which the area ratios read as excess:

- The table of faces and the accept (`wz_runtime_coop::faces`, 9,163 B in the peer) are counted in
  wz's driver area; zenoh-pico's (`vendor/zenoh-pico/src/transport/peer.c` @
  `z_result_t _z_transport_peer_unicast_add(`, `vendor/zenoh-pico/src/transport/unicast/accept.c` @
  `_z_fut_fn_result_t _zp_unicast_accept_task_fn(`) in its transport area.
- zenoh-pico's containers (lists, the hash map template, slices: 46,674 B of its language area in
  the peer) serve its sessions; wz's (`slot_map`, `row_pool`, `key_arena`, `chunks`: 11,315 B in
  the peer, 8,089 B in the client) are counted in wz's sessions area.

Read over every area, the attributed image is 261,193 B against 180,663 B in the peer (1.45) and
206,759 B against 172,021 B in the client (1.20). The sessions area alone reads 3.28 and 2.66.
Moving the area rules is the ledger's correspondence, as `docs/design/size-boundary-and-job-ratchets.md`
section 4.2 did for the jobs; it is proposed to the coordinator and not done here.

## 5. Order

1. A1 (the on-use column), a seam defect: about 1 KB, measured alone.
2. B1, B2, B3, the three largest, each a design of its own before code: the function pairs read
   side by side, the bodies merged, one step a commit, each measured against one base.
3. B4, B6, B7, smaller and local.
4. B5 with the owner's reading of the no-heap form's cost (M, about 19.5 KB in the peer).
5. R1 and R2 of `docs/size/readings/inlined-runtime-bytes.md` (at most 1.7 and 3.8 KB), after these.

## 6. How the table was made

Each wz row of `--lines` names its body, its owner and the area its owner falls in; each
zenoh-pico row its function and file. A body's bytes in the three areas are summed and the body is
put in the first family whose names it matches (the family's names are the bodies listed in
section 1's second table and their neighbours: `declare`, `undeclare`, `admit_key` in
`declare`; `put`, `fan_out`, `TxRoute` in `publish/tx`; and so on). Bodies no family names:
622 B of wz's and 72 B of zenoh-pico's in the peer.
