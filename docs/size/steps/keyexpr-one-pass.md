# Key expressions: one pass for the canonical form, one programme for the relations

Status: design, 2026-12-10, lane kxsize-1210. Step kx-C1 (section 3) is built on the lane's branch;
step kx-M1 (section 4) is designed here and not started. Nothing was built, run or measured by this
lane: every byte figure below is the twin explain reading named in section 1 or this note's
estimate, marked so.

## 1. The reading

The key expression family is already under zenoh-pico in every case the register reads
(`deploy/size_register.toml`, read at `f4a5cf0e13`):

| case | wz | zenoh-pico | ratio |
|---|---:|---:|---:|
| pico-api-coop-nostd | 9,722 | 14,439 | 0.67 |
| pico-client-coop-nostd | 9,149 | 13,490 | 0.68 |
| pico-client-coop-nostd-on-use | 9,139 | 13,490 | 0.68 |
| pico-peer-coop | 9,149 | 13,490 | 0.68 |

Below the row, the twin explain read by the edge lane at `f844` sets single bodies side by side,
and two of them lose:

| job | wz body | wz B | zenoh-pico body | zenoh-pico B |
|---|---|---:|---|---:|
| canonical form | `keyexpr_canon::CanonWalk::next` | 2,630 | `_z_keyexpr_canonize` | 872 |
| relations | `keyexpr_walk` 1,129, `keyexpr_relation_dp` 1,046, `relate` 854, `keyexpr_chunk_intersects` 850 | 3,879 | `keyexpr_match_template.h` (the whole template, `docs/design/api-one-body-per-job.md`) | 7,968 |

The zenoh-pico canonical form is not one body: `_z_keyexpr_canonize` calls `__zp_singleify`,
`__zp_canon_prefix` and `__zp_ke_write_chunk`, which the twin lists apart. The comparison a
landing is judged by is the job against the job: `CanonWalk::next` with what it calls
(`Parts::byte`) against those four. The measurement this note asks for (section 6) reads both
sides whole.

No step of the register named the family before this note, and no note under `docs/size/` or
`docs/design/` took the two jobs apart. `docs/c-abi-size-diet.md` item 7 asked whether the
matcher's walk, programme and chunk step share their chunk walk and left it, because the matcher
is generated from `sources/algorithms/keyexpr_*.scxml`; section 4 answers it.

## 2. The rules that do not move

The canonical form is the one both references write and the owner's ruling of 2026-11-25 keeps:
a text that is not its own canonical form is refused at every door that makes a key, and the
`*_autocanonize` doors write the form. Neither step below changes a form, a refusal or the kind of
a refusal, in either dialect (`KeyexprDialect`), on any storage policy:

- a run of `$*` tokens is written as one `$*`; a chunk that is `$*` tokens alone is written `*`;
- a maximal run of `*` and `**` chunks is written as every `*` first and then at most one `**`;
  in the zenoh-c dialect a lone-`$*` chunk is one of the run's `*`, in the zenoh-pico dialect it
  ends the run and is written `*` after it;
- a chunk is judged byte by byte as zenoh-pico's `in_dollar` machine judges it
  (`vendor/zenoh-pico/src/session/keyexpr.c` @ `zp_keyexpr_canon_status_t __zp_canon_prefix(const char *start, size_t *len) {`):
  `#` and `?` refused, `$` after `$` or `$*` refused unless it starts the next `$*` of a
  run, `*` with no `$` before it refused in a chunk that is not `*` or `**`, a `$` no `*`
  follows refused, an empty chunk refused;
- the bounds: a text whose collapsed length passes `MAX_KEYEXPR_BYTES` is refused first where the
  policy holds that bound, and a form of more than `MAX_KEYEXPR_CHUNKS` chunks where the working
  policy holds that one, at the chunk that would pass it;
- a refusal of the room a form is written into (a buffer too short, a text the form differs from)
  is `ExceedsCapacity` and comes after every grammar refusal of the chunk being written.

The relations keep theirs too: `@` chunks are reached only by an equal chunk and `**` does not
cross one; each wildcard switch makes its token a literal chunk; two keys of more than 63 chunks
each with `**` on both sides are refused, until kx-M2 answers them; on the fixed backing a key deeper
than `MAX_KEYEXPR_CHUNKS` is refused.

## 3. Step kx-C1: the canonical form in one pass over the text

### 3.1 What the walk does now

Before kx-C1, `CanonWalk` (`crates/wz-session-core/src/keyexpr_canon.rs`) is a pull iterator: each `next` returns one piece of the form, a span of the text by its place or a
spelling, and the five writers (the canonizer into a policy's string, the verdict, the canon
check, the writer into a caller's buffer, the writer over the text) each pull pieces in their own
loop. To find a chunk it reads to the next `/`; `analyze_span` then reads the chunk again to judge
it (first its length and its first two bytes, then whether it is `$*` tokens alone, then every
byte); the `Chunk` step reads it a third time to cut its `$*` runs. Every read is
`Parts::byte`, out of line, which walks the parts from the first one for each byte. The state
between two pieces is a five-arm `Step` holding places, and every place is a `saturating_add`.

### 3.2 The structure: a deterministic transducer with one counter

The form is a function of the text that a machine reading the text once, left to right, can write
with no lookahead and no buffer:

- **Inside a chunk** the machine needs only which of seven shapes the bytes read so far have:
  nothing; `*`; `**`; a text that is still one or more `$*` (`$*` tokens alone, with zenoh-pico's
  `in_dollar` 1 or 3); a literal chunk with `in_dollar` 0, 1 or 3; and a `$` read after a `$*`
  that a `*` must follow (held, not written: the `*` drops both, anything else is refused). This
  is pico's machine, with the shapes of the chunk's beginning added, so the judgement and the
  shape are one reading.
- **Across chunks** it holds the wild run as a count of `*` and one bit for `**`, the count of
  chunks written and one bit for a write the room refused. The count is the one register that is
  not finite; it is what lets the run be written `*`s first with nothing read twice.
- **Output** is written at three moments: the first literal byte of a chunk writes the run held,
  the `/` and, where the chunk began as `$*` tokens, the one `$*` they are; each literal byte
  after it is kept as it is read; the end of a chunk that ends the run (a lone `$*` in the pico
  dialect) or of the text writes the run held.

A refusal of the room is held in its bit and answered at the end of the chunk being read, after
the chunk's own grammar refusals: this is the order of the walk, which judges a chunk whole before
it writes it, kept with no second read. The form never grows past what is read (each written chunk
stands for a read one at least as long, each `/` for a read `/`), so a writer over the text writes
only bytes already read.

### 3.3 One pass, one interface for the writers

`canon_pass(out: &mut dyn FormOut, dialect, chunk_bound)` is the one body. `FormOut` is four
calls: `read` (the text's next byte), `keep` (the byte just read goes into the form), `spell` (a
spelling the text need not hold where it is written) and `settle` (a chunk has ended). The writers
are its five implementations, each a few lines: into a caller's room from a text in parts, over
the text itself, against the text (the canon check), into nothing (the verdict), and into a
policy's string through a sink of spans (a span ends at a dropped or spelled byte or at a chunk's
end, each an ASCII byte, so it is a `str`).

Deleted: `CanonWalk` (`new`, `next`, `step_on`, `count_chunk`, `fixed_chunk`), `Step`, `AfterRun`,
`Piece`, `Parts::byte` and `Parts::copy_into`, `analyze_span`, `is_dollar_star_at`,
`is_dollar_star_run_in`, and the writers' piece loops. The old walk moves into the tests whole, as
the oracle the pass is held to (section 5).

zenoh-pico does the job in three passes over the text (`__zp_singleify`, `__zp_canon_prefix`,
then the rewrite of `_z_keyexpr_canonize`, `vendor/zenoh-pico/src/session/keyexpr.c` @
`zp_keyexpr_canon_status_t _z_keyexpr_canonize(char *start, size_t *len) {`) and in place only.
zenoh writes it in one pass in place (`commons/zenoh-keyexpr/src/key_expr/canon.rs` @
`fn canonize(bytes: &mut [u8]) -> usize {`), which judges nothing: its caller judges the form
afterwards (`commons/zenoh-keyexpr/src/key_expr/owned.rs` @ `t.canonize();`, then `Self::new`, its `try_from`). The pass here judges and writes in the same reading and writes into any of the
five places.

### 3.4 Estimate

Removed, estimate: 900 to 1,600 B in each pico case. `CanonWalk::next` 2,630 and `Parts::byte` go;
the pass (one body, a seven-shape match and the run) and five small `FormOut` implementations
come; the writers' piece loops go. The landing is judged by the measurement of section 6, not by
this range.

## 4. Step kx-M1: one programme over the chunks and one chunk comparator

### 4.1 What the matcher does now

The relations are SCE `algorithm` documents generated into `out/wz-keyexpr-match/`.
`keyexpr_relation` reads both keys' shape and sends a pair to one of three bodies: text equality
(no `*`), the greedy walk with one backtrack frame (`keyexpr_walk`, exact while `**` is on one side
at most), or the dynamic programme over the two keys' chunk prefixes with `uint64` bit rows
(`keyexpr_relation_dp`, for `**` on both sides). `keyexpr_matches` sends every pair to the walk.
Each chunk pair is decided by one of three comparators, `keyexpr_chunk_intersects`,
`keyexpr_chunk_includes` and `keyexpr_chunk_matches`, which share their first half (the bounds,
byte equality, the `@` verbatim refusal, a whole-chunk `*`) and differ in which side's `*` and
`$*` count.

### 4.2 Upstream

zenoh decides the intersection by a recursion over the two texts
(`commons/zenoh-keyexpr/src/key_expr/intersect/classical.rs` @
`fn it_intersect<const STAR_DSL: bool>(mut it1: &[u8], mut it2: &[u8]) -> bool {`), which
branches twice at each `**` and so is exponential in the number of `**` on both sides, over one
chunk comparator (`commons/zenoh-keyexpr/src/key_expr/intersect/classical.rs` @
`fn star_dsl_intersect(mut it1: &[u8], mut it2: &[u8]) -> bool {`). The inclusion is a second
walk with a second comparator (`commons/zenoh-keyexpr/src/key_expr/include.rs` @
`fn non_double_wild_chunk_includes(&self, lchunk: &[u8], rchunk: &[u8]) -> bool {`). The quick
checks before both (`commons/zenoh-keyexpr/src/key_expr/intersect/mod.rs` @
`match left.match_complexity() as u8 | right.match_complexity() as u8 {`) are what wz's shape
read does. zenoh-pico has one intersect and one include over one template.

### 4.3 The structure

The programme is already the general algorithm: the relation of two chunk sequences with `**`
on either side is the reachability of the last cell of a grid whose cell (i, j) says whether the
first i chunks of one key and the first j of the other relate; a `**` row or column is a cell
reached from above or from the left, any other pair from the diagonal through the chunk
comparator, and a `@` chunk stops a `**`. With no `**` the grid is its diagonal, and with `**`
on one side it is the walk's answer. So:

- **One programme**: `keyexpr_relation_dp` takes the relation (0 match, 1 intersect, 2 include)
  in place of its `includes` flag, and `keyexpr_relation` and `keyexpr_matches` hand it every pair
  with a `*`. The bits stand for the side of fewer chunks; where the backing is fixed both sides
  have at most `MAX_KEYEXPR_CHUNKS` (32) chunks, so the 63-chunk row always holds and the walk is
  not reached. The `bounded` argument is a constant of the build, so the walk's call is folded away
  there. On the growable backing the walk stays for a pair whose shorter side passes 63 chunks with
  `**` on one side, which is the one pair the programme cannot hold and the walk answers today.
- **One chunk comparator**: `keyexpr_chunk_relate(a, b, relation)` is the shared first half and
  the relation's own arm: a `*` on `b` counts for the intersection only, a `$*` on `b` for the
  intersection only, the two-sided `$*` case for the intersection only, and a match reads `b` as
  literal bytes. The three comparators and the walk's own `*`-chunk arm for a match go.

Deleted where the backing is fixed: `keyexpr_walk`, `keyexpr_chunk_includes`,
`keyexpr_chunk_matches`. The documents change and are regenerated together
(`scripts/regen-codegen.sh`), so the Rust, C11 and C++ that read them stay one definition.
This lane cannot run the regeneration (a `cargo run` of the xtask): the step waits for a lane
that can, with the guard of section 5 already on main.

### 4.4 Estimate

Removed, estimate: 900 to 1,600 B in each pico case: the walk 1,129, two comparators of about 300
to 450 each, less the relation's arm in the programme and the comparator (100 to 400).

### 4.5 What the branch builds, and what it leaves

The documents are as 4.3 says, with two corrections found on the way:

- The programme takes `r_first` (r is the relation's first side) and reads whose `**` stretches from
  the relation: both sides' for the intersection, the first side's for the inclusion and the match.
  A `**` that is a wildcard and does not stretch relates to no single chunk; the match's key reads
  `**` as two bytes, so there it relates as a chunk. A row with no bit set ends the programme, and a
  cell that neither the row above (at or past its column) nor its left neighbour reaches ends its row,
  so a pair that differs early is not filled.
- The pico cases link the GROWABLE backing (`alloc` on, `bounded-heapless` off), where a key has no
  chunk bound and the walk is the first pass; only the fixed backing builds the programme alone.
  Deleting the walk there needs the refusal of two keys of more than 63 chunks each to cover every
  pair with a wildcard, not only `**` on both sides (the row holds 63 chunks): a change of what the
  matcher answers, left to the owner. Without it the pico cases lose the two chunk steps and the
  match's own document, and keep the walk.

zenoh-pico answers the same relations without a bound in linear time
(`vendor/zenoh-pico/include/zenoh-pico/session/keyexpr_match_template.h` @
`bool _ZP_CAT(_z_keyexpr_forward, _ZP_KE_MATCH_OP)(const char *lbegin, const char *lend, const char *rbegin,`):
the chunks before the first `**` matched from the front, those after the last from the back, the
middle by a greedy search, and the keys cut at their verbatim chunks first. That is the structure a
bound-free programme would take; it is larger than the walk it would replace.

### 4.6 Step kx-M2: one matcher without a bound

Refusing more pairs to delete the walk is not taken (2026-12-10): a key of more than 63 chunks
with a wildcard is a key upstream answers, so the refusal would take from the presets' contract.
The walk and the programme become one as a walk that answers every pair, with no bound and no
buffer.

**The one fact it stands on.** Cut both keys at their verbatim chunks, which no `**` crosses. Where
a segment of both keys holds a `**`, the two share a key exactly where their chunks before the first
`**` of either meet one by one, and so do their chunks behind the last `**` of each, as many as the
shorter has: whatever lies between is spelled inside the other key's `**`. So no search is made
there, and a segment with a `**` in one key alone is the greedy walk's, which keeps one place to go
back to. The walk therefore goes on, at a `**` of its second key:

- where the first key holds one in the segment too (behind it, or ahead of it), in the last chunks of
  both, as many as the shorter tail has (`keyexpr_tail` reads a tail, `keyexpr_chunks_on` steps the
  longer one);
- where it holds none, with the two keys in each other's place, from where it stood.

The inclusion and the match keep one direction: the second key's `**` stretches in neither.

| case | what is read | bodies |
|---|---|---|
| texts that part before a `*` | each byte up to there, once | `keyexpr_relation` |
| one key with a wildcard | each chunk of both once, more behind a `**` that is gone back to | `keyexpr_walk`, `keyexpr_chunk_relate` |
| `**` in both keys | the same, and each tail once more | and `keyexpr_tail`, `keyexpr_chunks_on` |
| a build with a chunk bound | the facts of both keys before the walk | and `key_facts`, which the crate has |

The chunks before the byte two texts part at are not walked again: the relation hands the walk the
place its chunk begins. The walk answers a `*` by the two chunks' kinds, which it has read, so the
chunk step (`keyexpr_chunk_relate`) holds the `$*` alone.

**Bodies it deletes.** `keyexpr_relation_dp` (the table of the prefixes and its row of 63 chunks),
`keyexpr_shape` with its record, the `*` arms of the chunk step, and the refusal of two keys of
more than 63 chunks each. In the tests, the copy of the matcher from before kx-M1.

**Target, an estimate.** 900 to 1,200 B less in each pico case, at least 32 B less in the nostd
image, no byte more in the api and pdef images, RAM +0. A new key asked against a pattern: from 883
instructions to 440 or fewer. The step is judged by the measured figures.

**What it is held to.** A table of the prefixes written in the tests, which keeps every way a `**` is
read, on every pair of one to three chunks over every kind of chunk, on malformed and over-deep
keys under every setting of the switches, and on 40,500 generated pairs, 500 of them of up to 70
chunks a side.

## 5. Tests

- Red first: `keyexpr_canon::tests::every_writer_reads_each_byte_of_the_text_once` counts the
  bytes the writers read through the text's reader and holds each to the text's length. The walk
  reads every chunk two or three times, so it is red on the walk and green on the pass.
- The pass against the walk: `keyexpr_canon::tests::the_pass_writes_what_the_walk_wrote`, the old
  walk kept in the tests whole, on texts from a fixed-seed generator over the bytes that reach
  every arm (`a`, `b`, a two-byte character, `@`, `*`, `$`, `/`, `#`, `?`), every writer, both
  dialects, rooms of the text's length, half of it and three bytes, a text cut into three parts at
  generated places, and the pico abort verdict where the build has it. The form, the refusal and
  its kind are compared.
- The relations against the hand-written descent: `tests::the_relations_answer_what_the_descent_answers_on_generated_pairs`
  in `wz-keyexpr-match`, pairs from a fixed-seed generator over chunks that reach every arm, the
  three relations under the build's switches. It is green on the documents of today and holds kx-M1
  to them.

## 6. Measurement asked

kx-C1: the four pico cases at the lane's base and at its tip, with the twin explain of
`CanonWalk::next` and its callees against `_z_keyexpr_canonize`, `__zp_canon_prefix`,
`__zp_singleify` and `__zp_ke_write_chunk`. The landing is held to its case rows of the keyexpr
family not growing, and to the canonical-form job at or under zenoh-pico's job.
