# The language runtime's code inlined into wz's bodies, read whole: a reading, not a cell

Status: design reading, 2026-12-18, lane core-inline-1218. Nothing was built or run by this lane.
Every figure is read from the explain reports of main `40e52bfc6e` (`size_ledger_gate.py --explain
--lines '.'`, run by the coordinating session for `pico-api-coop-nostd` (api),
`pico-client-coop-nostd` (client) and `pico-peer-coop` (peer)): each wz and zenoh-pico body, each
byte by its file and line, a byte of `core` inlined into a wz line tagged with its module. It reads
the question `docs/size/readings/inlined-runtime-bytes.md` read on 2026-12-09 again, on every body of
the three cases, and answers the brief "is this bucket a structure to replace".

Answer: no. The bucket is the line table's name for wz's own work, spread evenly over every area,
and no structure inside it removes a material share of an image. Section 6 says so plainly and
names where the bytes are instead.

## 1. The bucket

| case | wz | inlined `core`/`alloc` | share | zenoh-pico | zenoh-pico inlined |
|---|---:|---:|---:|---:|---:|
| api | 503,336 | 128,839 | 26% | 267,790 | 51 |
| client | 202,656 | 49,440 | 24% | 150,228 | 42 |
| peer | 250,616 | 61,884 | 25% | 158,543 | 42 |

By area (api; wz bytes, inlined, share, zenoh-pico):

| area | wz | inlined | share | zenoh-pico |
|---|---:|---:|---:|---:|
| sessions | 153,760 | 43,331 | 28% | 50,259 |
| doors | 112,111 | 29,078 | 26% | 62,948 |
| transport | 84,090 | 23,921 | 28% | 25,185 |
| driver | 49,592 | 12,058 | 24% | 22,125 |
| codec | 57,152 | 7,546 | 13% | 32,742 |
| keyexpr | 9,704 | 1,364 | 14% | 13,201 |
| language | 29,951 | 8,890 | 30% | 59,809 |
| heap | 6,211 | 2,579 | 42% | 1,521 |

The share is a quarter in the losing areas and in the winning one (language) alike; the generated
codec and key matcher are lower because their code is written without the library's types. Taken
out whole, the api would still be 374,497 B against 267,790 (1.40); sessions alone 110,429 against
50,259.

## 2. zenoh-pico's same work, by line

zenoh-pico has no runtime library to inline (51 B in the api, from the C toolchain), so the same
operations are counted on its own lines. Read on the api reference build:

- A refusal tested and passed up: `src/net/primitives.c` `_z_declare_resource`, 273 B: the
  register at line 100 (24 B), `if (ret == _Z_RES_OK)` at line 101 (4 B), the send at line 106
  (17 B), `if (ret != _Z_RES_OK)` at line 107 (4 B), the unregister at 108 (17 B), the message
  cleared at 110 (8 B), the return at 113 (45 B with the frame's epilogue). The refusal is one
  `int8_t` (`include/zenoh-pico/utils/result.h` @ `typedef int8_t z_result_t;`), tested by
  `_Z_RETURN_IF_ERR` and `_Z_CLEAN_RETURN_IF_ERR`: a compare and a branch.
- An absence tested: the same file's `_z_query` (1,061 B) tests its parameters for NULL at line
  547 (14 B) and its dropper for NULL at each exit through `_z_drop_handler_execute`
  (`include/zenoh-pico/session/session.h` lines 42 and 43, 97 B inlined into it).
- A count bounded: `src/collections/refcount.c` `_z_rc_increase_strong` (45 B) tests the counter
  for NULL and the increment against `_Z_RC_MAX_COUNT`, as wz's `checked_add` does.
- Atomics: `src/collections/atomic.c` keeps one out-of-line body per operation, 4 to 25 B each,
  and the reference counts call them: `_z_rc_*` and `_z_simple_rc_*` hold 715 B in both the api
  and the client. In the client's single-threaded arm the same bodies are plain loads and stores
  (`atomic.c`'s `#if Z_FEATURE_MULTI_THREAD == 1` arm is off); the bodies and their calls stay.
- Panics: none; a failed check is an error code or nothing.

## 3. Every wz body of the bucket

The bucket lies in 1,936 api bodies (1,050 client, 1,192 peer) and 5,863 distinct lines. The 10
largest holders take 18,523 B (14%), the 100 largest 64,970 (50%), the 50 largest lines 14,847
(12%). The 10 largest api holders, with what the inlined code does at their lines:

| body | bytes | inlined | modules | what the inlined code is |
|---|---:|---:|---|---|
| `Session::get_on` | 8,321 | 2,520 | ptr 825, option 517, uint 154 | the row written into its slot (`slot_map.rs:3344` `place.write(Some(row))`, 246 B), the scope's drops (`engine.rs:21131`, 169 B), the room read as data (`bounded.rs:97`, 120 B, a volatile read by design) |
| `Session::assemble` | 5,808 | 2,498 | ptr 1,251, result 586 | the core's parts written where they lie (`addr_of_mut!((*at).x).write(..)`, 16 lines of 25 to 125 B) and the open's `?` (`region.rs:366`, 134 B) |
| `ChainWriter::write_all` | 4,579 | 2,215 | option 468, uint 451, ptr 364, cmp 325 | the chain's block tested (`bytes.rs:857`, 220 B), the cut clamped and doubled (`bytes.rs:1214`, `1207`), the bytes copied (`bytes.rs:502`) |
| `declare_subscriber_state` | 4,838 | 1,978 | ptr 849, option 376, result 239 | the state's rows written in place, the live session tested (`engine.rs:25075`), the periods made into durations |
| `Session::link_wait` | 3,759 | 1,807 | option 290, atomic 136, maybe_uninit 134 | the earliest due of the faces (`engine.rs:13786` `.min()`, 239 B over three modules), a wait's row pushed |
| `Session::session_turn` | 5,594 | 1,636 | ptr 359, slice iter 180, option 178 | the earliest periodic job (`periodic_jobs.rs:239`, 175 B), a port row freed |
| `SessionTables::declare` | 5,307 | 1,617 | result 362, option 324, mem 275 | the holds taken (`session_tables.rs:4631` `mem::take`, 143 B), the row written into its slot, the key admitted (`?`, 113 B) |
| `SessionState::look` | 5,344 | 1,470 | option 632, atomic 283 | the standing facts made (`standing.rs:101` `Option::insert`, 232 B), a listener row's word read |
| `place_session` | 6,006 | 1,406 | result 344, option 306, slice cmp 170 | the configuration's words compared (`session.rs:2166`, `2283`), its refusals mapped to the door's code |
| `IpLinks::begin_initiator_for` | 2,538 | 1,147 | result 686, option 205 | a socket's refusal mapped to the link's (`stream.rs:391`, `udp_link.rs:690`, 235 B), the dial's `?` |

Each is the body's own work: a value written in place, an absence or a refusal tested, a bound
applied, a minimum found. None is a layer the language adds.

## 4. The bucket by what its lines do

Each inlined byte is classed by the text of the wz line it is counted at (first rule that matches:
read-modify-write of an atomic, load or store of one, a panicking call, an error converted, a `?`,
an absence combinator, bounded arithmetic, a byte order, a scope's end, a store or move).

| class | api | client | peer | zenoh-pico's form of it |
|---|---:|---:|---:|---|
| absence tests and combinators (`map`, `filter`, `is_some`, `unwrap_or`, `take`) | 39,458 | 13,767 | 17,527 | `if (p == NULL)` on the C line |
| other (accessors, iterator steps, compares) | 31,367 | 11,882 | 15,529 | the same on the C line |
| stores and moves (`ptr::write`, `mem::replace`, `Cell::set`) | 14,293 | 6,213 | 7,118 | the C store |
| `?` | 13,779 | 4,912 | 6,202 | `_Z_RETURN_IF_ERR` |
| bounded arithmetic (`checked_`, `saturating_`, `wrapping_`, `div_ceil`, `try_from`) | 9,266 | 4,694 | 6,105 | the counter's bound (`refcount.c`) |
| a scope's end (drops) | 6,481 | 2,280 | 2,583 | the clear at each exit (`_Z_CLEAN_RETURN_IF_ERR`) |
| atomic loads and stores | 5,337 | 2,300 | 2,806 | `atomic.c` calls, or plain in the single-threaded arm |
| an error converted (`map_err`, `ok_or`) | 4,286 | 2,286 | 2,862 | none: one code through every layer |
| atomic read-modify-write | 3,145 | 489 | 522 | `atomic.c` calls |
| panicking calls (`unwrap`, `expect`, an index) | 1,004 | 339 | 396 | none |
| no line text / byte order | 423 | 278 | 234 | |

## 5. The levers, each against what it could take

| lever | where | upper bound api / client / peer | why it is not a structure |
|---|---|---:|---|
| atomics only where a second thread can be | client and peer (single-threaded arm); the api is multi-threaded, as its zenoh-pico reference is | 0 / 2,789 / 3,328 | on x86-64 an atomic load or store (but a sequentially consistent store) is the plain `mov` a `Cell` makes, so the 2,300 / 2,806 B of loads and stores stay; the structure is in place: the session's flags, words and counts take `Cell` where the runtime is one task (`wz-session-core/src/runtime_cell.rs`) and the host's lock in a build of one thread is a flag of one load and one store (`wz-host-sync/src/raw.rs` @ `unsafe impl RawMutex for Flag`); the read-modify-writes left (489 / 522 B) lie on 29 lines, a 64-bit word's compare (`atomic64.rs:84`, 115 B) the largest |
| bounded arithmetic whose check cannot fire | all | 9,266 / 4,694 / 6,105, lines whole | the bound is one compare inside the line's own work; zenoh-pico bounds the same counters (`_Z_RC_MAX_COUNT`); the driver's waits carry microseconds since `irb-R1`; the largest left is `engine.rs:9217` `sleep_ms(us.div_ceil(1_000))`, 214 B over 5 bodies |
| error paths: one code across layers | link open, configuration, door | 4,286 / 2,286 / 2,862, lines whole | the enums are one byte each (`transport_refusal.rs` @ `pub enum LinkOpenError`) and their kinds are read: `Exhausted` is retried, `Unsupported` is not, the door maps each; the step is registered (`irb-R2`, not started) and its bound is these lines |
| panics to one abort path | all | 1,004 / 339 / 396 | done: the handler aborts (`wz-cdylib-runtime`, `abort` 7 B) and the panic bodies are 9 B each; what is left is the test before each call |
| drops at a scope's end | all | 6,481 / 2,280 / 2,583 | the cleanup the C writes at each exit by hand; generic drop glue copies beyond the largest are 1,984 B in the api |
| a value moved out of a `Result` (`?` of a large `Ok`) | all | part of 13,779 / 4,912 / 6,202 | the test is the C's compare; the move is the price of returning by value where C writes through an out pointer, and it is spread over 375 lines, no line above 200 B |
| inline copies of one line in several bodies | all | 19,065 / 4,916 / 6,539 (runtime lines), outlined at 5 B a call | held already by `scripts/lib/inline_copies_gate.py` (families of 4 copies and 600 B); what is left is under that bar by family |

Summed, the bounds of the classes that could be written away (error conversion, bounded
arithmetic, panic tests, the single-threaded atomics) are 14,556 B of the api (2.9% of the image)
and 10,108 B of the client (5.0%), and each bound holds its lines whole: what a change frees is
the check, not the line. No lever reaches a cell.

## 6. Target structure and completion proof

None, and the proof does not come out: there is no structure in this bucket whose deletion a
spike could show, because the bucket is not a structure. Its bytes are evenly a quarter of every
area, winning and losing, and each line is wz's own work spelt with the library's types; the
reading of 2026-12-09 found the same on two cases and this one finds it on all three, body by
body. A spike of any lever of section 5 would measure at most its bound, spread over hundreds of
lines; it would be a diet step, not the proof of a structure.

What does carry the gap is the amount of work the losing areas' bodies do. With every inlined
byte taken out, the api's sessions area is still 110,429 B against 50,259, its transport 60,169
against 25,185, its doors 83,033 against 62,948. Those are the cells: each needs its structural
replacement, designed from zenoh-pico's bodies of the same job, and
measured by its own image. This lane proposes to be moved to the largest of them that has no live
replacement lane, rather than to step this bucket.

## 7. Steps

None. The two diets that touch the bucket are registered already (`irb-R2`, the error conversions;
the inline-copies gate's families); this note adds no step to the register.
