# The session job read by closure: where wz's 2.75 times is

Status: reading, 2026-12-09, at `b8e1c846cb` (code equal to `sizestruct-a1`'s base). Size lane,
the session job of `deploy/size_ledger.json` (`jobs`) in the peer case, wz 77,867 B against
zenoh-pico's 28,325 B in this reading (the gate prints 77,689 at `b558141ff4`).

## 1. Method

- Source: `size_ledger_gate.py --explain pico-peer-coop --lines '.'` on pc5 at `b8e1c846cb`.
  Each row is a run of bytes put in the source line that wrote it, with code inlined into a
  caller put in the inlined function's own line. Summing rows by the function whose definition
  precedes the line therefore gathers each function's whole closure of inlined copies, wherever
  the compiler put them: the "call graph closure" without reading a call graph. A row with no
  line is put in its body's symbol (4.0 KB of wz's session job, section 3).
- Each row is given its job by the ledger's own rules (`jobs.wz`, `jobs.pico`, first matching
  owner and name, `places_in` of the case). The sums agree with the gate: zenoh-pico's session
  job is 28,325 B to the byte, wz's within 0.3%.
- Each source function is then put in one unit of work by its file and name, the same rules for
  both sides. A unit's two sums are compared, not its functions.
- zenoh-pico's session job holds only the session layer (`src/session/`, `src/net/`): its link
  life, handshakes, reads and leases are its `unicast` and `tasks` jobs. wz's session job also
  holds the C ABI engine's driving of the links (`wz_capi_coop::engine::direct` and its
  neighbours). Where a unit's zenoh-pico half lives in another job, that job's bytes are named
  beside it.

## 2. The units

| unit | wz | zenoh-pico | of which wz-only features (estimate) | structural excess (estimate) |
|---|---:|---:|---|---:|
| links: the session's driving of its links (dial walk, accept, dues, lookup, face table, handshake sieve, rejoin) | 18,106 | 0 here; its link life is `unicast` and `tasks` (below) | lookup 1,855; ports listened on again and held 800; second-link judgement and rejoin 1,100; refusal reasons 200: about 4,000 | see S1 |
| declare: own declarations, their tables and key names | 20,411 | 8,036 | write-filter plans and verdicts 900; key announce and retire policies, ledger 1,200: about 2,100 | about 10,000 |
| put: deciding, placing and sending a put | 11,238 | 1,381 (with `tx.c` 3,483 in `unicast`) | lent pushes without a copy 700; encoding hints 400: about 1,100 | about 6,000 (with wz's `transport_tx` 2,410) |
| open: the session's assembly and its arena | 12,044 | 6,578 | the planned arena in place of the heap: about 4,000 | about 1,500 |
| interest: declarations told to peers, remote names | 5,142 | 6,378 | none | wz smaller |
| deliver: a received sample to its subscribers | 2,676 | 5,769 | none | wz smaller here |
| other: the engine's code of no line (4,028), the port's glue | 8,250 | 183 | not read | not read |

**The links, across jobs.** wz drives a face's life in three layers: the C ABI engine
(`engine/direct.rs` 8442, `faces_added`, `face_table`, `handshake_sieve`, `face_rejoin` 4480,
`look_up` 1855, in the session job), the runtime's supervisor of faces
(`wz_runtime_coop::faces` 9,416 in `unicast`, its wait 1,446, `session_drive` 1,068 and
`transport::state` 915 in `tasks`) and the session core's link life
(`session_actions` 7,525, `link_life` 3,411, `drive` 3,560, `driver_loop` 865). The three
together: session-job links 18,106, `unicast` 25,713 and `tasks` 9,840, 53,659 B. zenoh-pico
does that work in one layer: `unicast` 13,697 (`transport/unicast/transport.c`, `manager.c`,
`peer.c`, `rx.c`, `tx.c`), `tasks` 5,926 (read, lease, executor) and the open's connecting
and reopen in `net/session.c` (about 2,600), 22,200 B. Less the features above (about 4,000),
the structural excess is about 27,000 B: the largest of the image's session side.

**The declarations.** Two writers of one table: the engine's (`Declarations`, `declare_row`,
`declare_on`, `declare_filtered`, the registry: 7834 B in wz_capi_coop) over the core's
tables (`session_tables` 10,937 and its neighbours: 11562 B in wz_session_core). zenoh-pico
has one: `primitives.c` registers into `resource.c` and `subscription.c`.

**The put.** Three layers each with its own walk of the links: the engine decides and fans out
(`decide_put`, `decide_alone`, `put_leg`, `leg_of`, `fan_out_unheld`, `LinkLeg`: 7253 B with
its waits for room and its pinned calls), the session core places it (`send_place`, `chunks`,
`publish_options`: 3957 B), and `transport_tx` sends it (2,410 B, `unicast` job). zenoh-pico:
`_z_write` builds the message and `_z_send_n_msg` sends it through `tx.c`, one walk of the
peers (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_send_n_msg_inner`).

## 3. The three steps of the largest structural excess

Estimates are of the step's saving, before any measurement, each a range because the reading
places bytes and does not yet name the code each step removes.

| step | the structure | estimate (peer) |
|---|---|---:|
| S1 | one driver of a face's life: the runtime's supervisor of faces drives the dial walk, the accept, the dues and the lookup, and the C ABI engine asks it, rather than the engine stepping its own copy of the life over the supervisor's | -300 to -600, S1-4 alone (read before code: `docs/size/steps/s1-link-life-owner.md` sections 2.3, 5 and 6) |
| S2 | one writer of the declaration tables: the core's tables are the declarations, and the engine's `Declarations` and registry become the C ABI's view of them | -4,000 to -7,000 |
| S3 | one walk of the links for a put: the decision, the placing and the send in one pass over the session's links, as `_z_send_n_msg` is | -3,000 to -5,000 |

- S1's first estimate took the gap of the jobs whole, the receive and the send in it; read by
  part (`docs/size/steps/s1-link-life-owner.md`), the life's own structural gap is smaller than S2's and S3's.
- B1b2 (one stepped scout, `docs/size/steps/b1-read-turn.md` section 8) puts the lookup's sockets behind a port
  table of the engine. S1's reading keeps the lookup in the engine (the life has one owner
  already, the core's face table), so B1b2 went ahead of S1 as the driver `z_scout` shares.
- The receive, the decode and the handshake are not in the session job (the `unicast` and
  `codec` jobs); the codec job is a win (wz 32,700 against 35,703) and the handshake is read
  under S1 with the link life.

## 4. Next

1. S1's reading and steps: `docs/size/steps/s1-link-life-owner.md`.
2. S2 and S3 read by part, with the other lanes' functions mapped: `docs/size/steps/s2-s3-declare-and-put.md`.
