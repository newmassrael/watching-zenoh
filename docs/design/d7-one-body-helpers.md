# Helpers in one body and drops in one body (design D7)

Status: design and first steps, 2026-12-02, on the lane `codec-size-1201`. Scope: the language
and collection share of the twin library (`pico-api-coop-nostd`, the `capi-nostd` profile) that
the whole-image breakdown of 2026-12-02 files under D7: code of `core`, `alloc`, `heapless`,
`text_out` and `tx_buf`, and the wz helpers inlined into many bodies. Every figure below is a
reading named beside it. Readings of the library are its `.text` (`size -A`) as built by the
size lane's command for the twin with `profile.capi-nostd.debug="line-tables-only"`, so that
the inline instances can be read from DWARF; the line tables do not change the code.

## 1. The problem, in numbers

The breakdown (int-1202w2) reads 68,514 bytes of wz helpers inlined into two or more bodies in
the api image, about 47,200 of them recoverable by its estimate (the bytes of every copy past the
largest, less 6 bytes of call per body). Its largest rows: `wz_host_sync::unlock` in 72 bodies
(3,164), `slot_map::find` in 44 (2,069), `face_table::next` in 31 (1,700), `bounded::rows` in
72 (1,630), `__rust_dealloc` at 84 sites (1,402). Beside them the language's own inlined drop
glue is 11.5 KB over 291 bodies, with 11.6 KB of out-of-line drop bodies. zenoh-pico's image
holds none of this as copies: its lock is a call into the host's pthread, and its destructors are
277 functions called by name.

## 2. What paid, measured

Each row is one commit, read against the commit before it on this lane.

| commit | change | .text |
|---|---|---:|
| `2ca8228dd2` | a group's reply written once for either place | -6,912 |
| `76082fd0f0` | a group member found by its source in one body | -3,696 |
| `ce8cb6bc53` | the session's lock taken in one body (`CoreLock::lock`) | -2,080 |
| `644fdd8fee` | the tickers' next due weighed in one body | -608 |
| `fd43386d57` | a kept count (`lodge::Kept`) let go of in one body | -1,552 |
| `b62cc1f25b` | a group's receive half (`HostGroupReceive`) let go of in one body | -4,304 |
| `de3e25d85d` | the session's lock released inside its hold's out-of-line drop | -944 |

From 585,292 at `4853beb16f` to 565,196 at `de3e25d85d`: 20,096 bytes, 3.4 percent of the
library. The commits before `4853beb16f` on this lane (the host-sync lock and unlock in one body,
a key's facts, a table row's undeclare, a callback's parts, a taken listener, a key's bytes, a
walk of the faces, a copied row's text) were read the same way in their own reports.

## 3. What did not pay, measured

| change | .text | why, as read |
|---|---:|---|
| `slot_map::find` and `next_place` out of line | +1,172 | each inlined copy is specialised by its table's stride and capacity, constants at the site; the outlined body takes them as arguments and every caller sets them up |
| the reassembly census out of line | +76 | six copies, each folded into its caller's loop |
| `CacheBytes::with_cache_bytes` out of line | +48 | its six copies estimated 3,115 bytes; most of them were the lend's closure, which stays at each caller |
| `DirectParts` dropped in one body | +368 | the glue it replaced was already split by the holders' own drops; the new body and its calls cost more |

The estimate of section 1 counts an inlined copy's bytes, not what the copy would cost as a call:
the setup of the arguments, and the constants the site folded. It ranks candidates; only the
build decides, and a change that reads worse is not kept (the owner's rule: apply every measured
gain, and only those).

## 4. The pattern that paid: a drop in one body

A type that owns resources and is held by many holders is dropped by glue the compiler inlines
into every holder: `Drop::drop` first, then each field's drop. Marking `Drop::drop`
`#[inline(never)]` does not move the field drops, which follow it in the glue. The one body is
made by holding the owning fields in `core::mem::ManuallyDrop` and dropping them, in their
declared order, inside an `#[inline(never)]` `Drop::drop`. Each holder's glue is then one call.
Reads of the fields go through `Deref` and are unchanged; a pattern that matched the field by
reference reads `&*field`; an assignment writes `*field`. A type with `..Default::default()`
updates or moves out of its fields (`WireKey`) cannot take the pattern without changing those
sites, and was left as it is.

## 5. The collections' core, not generic (next step)

Section 3's first row is the reason the collections need more than an outline: `slot_map` and
the row pools are generic over the row type, and every instance's `find` and `next_place` are
compiled with the row's stride and the table's capacity as constants. The design is the one the
breakdown's S7 names: one core over `(base, stride, count)`, not generic, compiled once, that
finds a slot and the next place by bytes and generation words; a thin typed wrapper over it,
inlined, that turns a slot into a reference of its row. The wrapper holds the type; the core holds
the walk. Acceptance for that step is section 6's check plus a reading that the instances of
`find` and `next_place` in the twin fall to one body each and the `.text` falls.

## 6. Zero overhead for the presets

What generality is kept, and where it is cut, so that an image holds only the paths it uses:

- A one-body helper adds no path. It moves code that every holder already ran into one place.
  The image holds it only when a holder of it is linked.
- The drops are cut by the features that make their types. `HostGroupReceive` exists with
  `host-multicast` (a group joined on the host's sockets); a preset without a group links
  neither the type nor its drop. `Kept` is held by keys only with `key-anchors`. Without it, the
  anchor a row keeps is of no size, and no key drops a count.
- The out-of-line release of the session's lock (`CoreGuard`'s drop) is out of line only in the
  builds whose drop writes the session's due or marks the arena (threads with a listener or a
  group, or a debug build). Elsewhere the drop is the release alone and stays inline, because a
  call would cost more than it saves.
- The collections' core of section 5 is compiled once per image. A table type the image does not
  use adds no wrapper.

The acceptance check is a symbol check of the preset's unstripped library, the one the size lane
measures. For each listed helper it reads the count of bodies by name (`nm -C`, hash stripped):

| helper | twin (`pico-api-coop-nostd`) | client (`pico-client-coop-nostd`) |
|---|---|---|
| `<wz_capi_coop::engine::CoreLock>::lock` | 1 | 1 |
| `<wz_runtime_posix::multicast::HostGroupReceive<_> as Drop>::drop` | 1 | 0 (no group) |
| `<wz_capi_port::lodge::Kept as Drop>::drop` | 1 where `key-anchors` is on | 0 where it is off |
| `wz_session_core::multicast_dispatch::...::find_by_src` | 1 | 0 (no group) |
| `<...ticker::...>::next_due_ms` | 1 | 1 where the ticker is built |

The rows are committed in `deploy/one_body.json` and graded by section 7's mode.
A count of 0 where 1 is listed means the helper was inlined back or removed. A count of 2 or
more means it was made generic again. A count of 1 where 0 is listed means a preset links a path
it does not use. A preset's column is read from the features its job builds with; it is not
assumed.

## 7. The gate

A gate that holds section 6's table needs the library with its symbols. The shipped Linux
libraries have no symbol table (`6a05dfe2f8`), but the size lane's own build keeps one: each size
case leaves cargo's library in its target directory (`CASE_TARGETS`), and only the copy it
measures has its debug information taken off. So the gate is a mode of the size lane, run after
its builds, building nothing: `capability_cost_gate.py --one-body [ID...]`. It reads
`deploy/one_body.json`, runs `nm -S -C` on each named case's library, and holds two facts:

- each row's helper (a pattern matched whole against each code symbol's name with its generic
  arguments taken off) has the count of bodies the row states, the finding naming the helper,
  the case and both counts;
- the case's duplicate instantiation bytes, the bytes of every generic body's instances past its
  largest, are at most the committed figure. The figure may only fall: a reading under it passes
  and prints the figure to commit, and a case with none committed fails with its reading.

Each case prints its largest duplicate rows. Names are grouped with the type path kept
(`<wz::A<T> as Drop>::drop` reads `<wz::A as Drop>::drop`), so a row is one generic body's
instances and never two types' methods of one name. Those (the codecs' `read_with` of nine
types) are separate bodies the generator writes, which are the SCE side's to share, not this
figure's.

## 8. Candidates left, by the estimate (twin at `b62cc1f25b`)

To be measured one by one, and kept only where the reading falls:

- the drop glue of `LinkCells` and `SiteDebt`, about 1,000 together, though `DirectParts`, which
  holds `LinkCells`, read worse in one body (section 3);
- `RowTextOf<64>`'s glue in arrays, 571;
- `wz_session_core::session_tables`'s `get` and `next_in` per row kind (the collections of
  section 5), about 3,000;
- `LiveCore`'s glue, 88 copies of 16 bytes on average, which is a call's size and is not a
  candidate.
