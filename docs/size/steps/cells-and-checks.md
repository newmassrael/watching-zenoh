# Cells and checks: OL-4b and OL-5 measured before they are designed

Status: measured, 2026-12-18, lane rx-deliver-1218 (lane RXD). OL-4b and OL-5 are this lane's since
2026-12-18 by the coordinating session's decision (their lane has no branch and no worktree). Both
rows are "measure first" in `docs/size/win-design/sessions-one-layer.md` sections 3 (S2, S6) and 6.
Read from the explain reports of main `3123ff3d5f` (by owner, by language runtime owner and by
symbol, the three cases) and, where a figure needs the bytes of each source line, from the line table
of main `40e52bfc6e` (the one this lane holds by line; the two differ by a few hundred bytes in
these modules). Every figure not read off a report is an estimate and says so.

## 1. zenoh-pico: the same job

The job is how a session's code reaches its state: a table's row by its handle, a flag or a count
written without a lock, a table placed in the session's memory.

- zenoh-pico reaches its state as fields of `_z_session_t` and finds a row by walking a list or a map
  (`vendor/zenoh-pico/src/session/resource.c` @ `_z_get_resource_by_key_inner` 90 B,
  `vendor/zenoh-pico/src/session/subscription.c` @ `_z_get_subscription_by_id` 90 and 84,
  `_z_get_interest_by_id` 108, `_z_get_session_queryable_by_id` 138,
  `_z_unsafe_get_pending_query_by_id` 81, its maps' `_z_hashmap_get` 97 and `_z_sortedmap_get` 93): a
  body per kind, each with its not-found arm (NULL), called where the row is wanted. The api
  report's bodies of zenoh-pico named for a get, a find or a lookup are 64, 6,750 B, not all of them
  rows.
- Its counts and locks are the platform's and its reference counts' bodies
  (`_z_rc_increase_strong`, `_z_rc_decrease_strong`, `_z_rc_weak_upgrade`, `_z_mutex_rec_init` ...): 1,320 B
  in the api report, built the same with threads and without.

## 2. wz: the bodies and the bytes

By owner (the module of each byte's source line), main `3123ff3d5f`:

| owner | api | client | peer | what it is |
|---|---:|---:|---:|---|
| `wz_session_core::runtime_cell` | 3,490 (103 bodies) | 859 (47) | 1,047 (54) | a flag, word or count's load, store or swap: an atomic where the image threads, a `Cell` where it does not |
| `wz_capi_coop::engine::open::region` | 1,236 (1) | 615 (1) | 877 (1) | the open's layout of the session's region, in one body |
| `wz_session_core::placed` | 470 (29) | 81 (9) | 74 (6) | a value placed where it stays, reached through its place |
| `wz_capi_coop::region` | 405 (35) | 275 (25) | 306 (26) | a table of the region reached through the region's base |
| `wz_session_core::table_growth` | 325 (13) | 0 | 0 | a table that grows to its limit |
| `wz_session_core::plane_lock` | 263 (6) | 0 | 0 | a plane behind its lock |
| `wz_capi_coop::engine::state_places::StatePlaces::faces` | 392 (1 body, 2 areas) | 0 | 0 | the faces' places looked up (connectivity) |

By language runtime owner (inlined core code, each byte by its caller's line), all areas:

| runtime owner | api | client | peer |
|---|---:|---:|---:|
| `core::option` | 27,260 | 8,980 | 11,031 |
| `core::num::uint_macros` (checked and saturating arithmetic) | 12,491 | 5,803 | 7,461 |
| `core::result` | 10,527 | 4,560 | 5,904 |
| `core::sync::atomic` | 10,337 | 2,632 | 3,383 |
| `core::slice::index` | 2,393 | 909 | 1,372 |

By source line (main `40e52bfc6e`), the lines whose text is an atomic's read-modify-write
(`fetch_*`, `compare_exchange`, `swap`): api 165 B, client 48, peer 48; the lines whose text is a
load or a store with an ordering: api 1,243, client 552, peer 654; the lines whose text looks a row
or a slice up by a handle or a range (`.get(`, `.get_mut(`, `.place(`, `.row_at(` ... with an argument):
api 153 lines, 2,762 B; client 68 lines, 1,046 B. A line's bytes are the whole line's: the load the
lookup makes and the use of what it found are in them with its check.

## 3. The structural cause, as measured

The rows' figures (OL-4b 2,000 to 3,000, OL-5 3,000 to 6,000) were read off owners: bytes whose line
is an accessor's. Read by what those bytes do, most of them are the work, not the indirection or the
check:

- **Atomics (OL-5).** The api image is the Linux twin of the Windows library
  (`scripts/lib/capability_cost_gate.py` @ `pico-api-coop-nostd` is the Linux twin): a library a program
  calls from its threads. Its atomics are its contract, and a threadless form does not apply to it.
  The client is built `single-thread`, and its flags and counts are `Cell`s already
  (`crates/wz-session-core/src/runtime_cell.rs` @ `impl FlagCell for Cell<bool>`); what it keeps of
  atomics' read-modify-writes is 48 B (the handlers' and the bytes' reference counts and two
  compare-exchanges of the session's tables). A load or a store is the one move a plain field is on
  the measured target. The atomic half of OL-5 is 0 in api and at most 48 B in client and peer.
- **Cells (OL-4b).** `runtime_cell`'s 3,490 B are the flag, word and count operations themselves,
  which a field would perform with the same instructions; in client they are `Cell` reads and writes
  already. `open::region` is one body, the open's layout of runtime-sized tables, which stay
  runtime-sized (`sessions-one-layer.md` section 3, S2: owner decision of the runtime config). What
  a field form deletes is the indirection a site pays to reach a placed table through its base:
  `region` 405 B over 35 sites, `placed` 470 over 29, `table_growth` 325 over 13, `plane_lock` 263 over 6
  (api), a load or two of each site's 11 to 44 B.
- **Checks (OL-5).** The checks a handle proves away are the bounds and presence tests of the 153
  lookup lines of api (2,762 B with their loads and uses) and the not-found arms they lead to. A
  check is a compare and a branch, 6 to 12 B a site on the measured target; the arms are shared
  where they return `None` or an error up. `?` on a `Result` that carries a real error is not a
  check a handle proves.

## 4. Target structure and what it would delete

- OL-5, checks: a row handle checked where it is made (its generation against its row's), and reads
  through it with no bounds or presence test; zenoh-pico's form is a pointer to the row, held by the
  entity, with no lookup at all. It deletes the compare and branch of each lookup site and the
  not-found arms only lookups reach: by the figures of section 3, about 153 x 6 to 12 B = 900 to
  1,800 B of api at most, less the arms that stay for a stale handle (a handle outlives its row in the
  C ABI: an undeclared entity's handle is still passed in, and zenoh-pico answers it by its NULL
  check); estimate api 500 to 1,500, client 200 to 600.
- OL-5, atomics: 0 in api (the library threads by its contract); in client and peer the reference
  counts of the handlers and the bytes as `Cell`s where the build is `single-thread`: 0 to 48 B.
- OL-4b: each placed table read as a field of the session's state where its size is fixed at build
  time, and through its base where the runtime sizes it (S2's decision keeps those): 300 to 700 B of
  api, client and peer by the `region` and `placed` sites they hold (about 100 to 250).

## 5. Completion proof

Not built: these figures are line and owner readings. The rows' estimates are re-read from them, and
no experiment is committed for either:

| row | was | measured reading | why |
|---|---:|---:|---|
| OL-4b | 2,000 to 3,000 | api 300 to 700, client and peer 100 to 250 | the cells' bytes are their operations; the indirection is a load a site |
| OL-5 | 3,000 to 6,000 | api 500 to 1,500, client 200 to 600 | the api threads by contract (atomics 0); a check is a compare and a branch of each of 153 lookup lines |

The first experiment that would read OL-5's checks is one table's lookups made infallible by a
handle (the faces' table: `faces.get_mut(at)?` in `crates/wz-capi-coop/src/engine.rs` and
`direct.rs`, about 10 sites in api), measured against its parent before a second table is taken.

## 6. Steps

| step | what | kind | estimate |
|---|---|---|---|
| OL-4b | fields, not cells: the fixed-size placed tables read as fields | diet | api 300 to 700, client and peer 100 to 250 |
| OL-5 | rows proven by their handle: the faces' table first, then by measure | diet | api 500 to 1,500, client 200 to 600; atomics 0 to 48 |

Neither is a large structure: together they are under 2.2 KB of api at their high ends, against the
9 KB the two rows carried. They are left behind the larger steps of this lane's jobs.
