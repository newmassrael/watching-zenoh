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

## 5. The collections' core, not generic

Section 3's first row is why outlining alone does not pay: every instance's `find` and
`next_place` is compiled with its row's stride and its table's capacity as constants. The shape
that does pay is one core over `(base, stride, count)`, compiled once, that finds a slot and the
next place by bytes and generation words, under a thin typed wrapper, inlined, that turns a slot
into a reference to its row.

Read on 2026-12-02 (twin at `de3e25d85d`, client at `d827769569`), the collections these two presets
build already have that shape:

- the slot map: `Core::find`, `take_free`, `retire` and `pin`; `RawSlots::take` and `remove`;
  `find_lent_row`, `next_lent_row`, `take_lent_slot` and `add_free_lent_slot`;
- the lent table (`LentSeq`): `take_row_erased`, `remove_erased`, `retain_erased`,
  `drop_tail_erased` and `drop_rows`, each over the table's stride.

Each is one body in both libraries, and the one-body table holds them (`e354014689`). What is
left of the generic cost has two parts. The std vectors that grow are section 9's. The typed
shells at each call site are section 10's.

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
| `<wz_capi_coop::engine::CoreLock>::lock_called` (off a message's path; `lock` stays in line) | 1 | 0 (one thread: the flag's take in line) |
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
- `wz_session_core::session_tables`'s `get` and `next_in` per row kind, about 3,000, which are
  section 10's and are not outlined;
- `LiveCore`'s glue, 88 copies of 16 bytes on average, which is a call's size and is not a
  candidate.

Out of this lane, and why (twin at `8c855be70c`):

- `<alloc::raw_vec::RawVecInner>::finish_grow`, 7 copies, 926 bytes past the largest: one copy
  per crate that grows a vector, which no code of wz merges. The copies are not byte-identical
  (each holds its crate's element size as a constant), so the link stage's identical-code folding
  does not take them either (`docs/design/icf-link-folding.md`, section 3); they leave with
  section 9's growing vectors.
- `<wz_codecs::ext_entry::ExtEntryWire>::write_source_in` (3, 286), `write_parts_in` (2, 187)
  and `<wz_codecs::ext_entry::ExtEntryView>::read_with` (2, 209): codec bodies SCE's generator
  prints, one per sink or admission they are written for. They are SCE's to make one body
  (section 11).

## 9. What a no-heap image must not grow: the std vectors

The twin's `RawVec::grow_one` (8 element types, 590 bytes past the largest) and
`RawVecInner::finish_grow` (7 copies, one per crate that grows a vector, 926 bytes past the
largest) are not a collection's core to make generic over nothing. They are the cost of eight
vectors that grow while the session runs. In a system of this class every table is placed when
the session opens and sized from what the open knows, and nothing grows in steady state; the
region open of D5 and U1 is that structure. So each site becomes a column placed at open, sized
from the bound it already has, and the std vector leaves. Each site is an `alloc` vector today,
so a preset without an allocator cannot hold the path it is on.

| site, where it grows | element | the bound it has today | the placed column |
|---|---|---|---|
| `wz-session-core/src/multicast_member_scope.rs:70` (`MemberDeclarations::held`, inserted at :182) | `u64`, a raw id under its kind's rank | a member's declared subscribers, queryables and tokens; no per-member limit is stated (its keyexprs have one, `MAX_MEMBER_KEYEXPRS`) | closed by MP11 (`multicast-parity.md`), which removes the type and makes a member's declarations the session's remote declaration rows; until then `[HeldIds; 3]` from lane PO (`e6c63dfcf8`, `9c483bfcb6`), `MAX_REMOTE_DECLS` rows per kind, a new id past them refused and counted |
| `wz-session-core/src/multicast_dispatch.rs:952` (`departed`, pushed at :1607) | `MemberDeclarations` | the members that left owing retractions: at most the group's member rows, `MAX_GROUP_MEMBERS` (the dispatcher's `N`) | none: closed by MP11 (`multicast-parity.md`), which removes `departed` with `MemberDeclarations`; a departed member's rows are retracted through its peer chain |
| `wz-session-core/src/multicast_reply_sink.rs:379` (`GroupKeyexprAnswers::declared`, inserted at :536) | `(ExprId, String)`, the text a heap value too | the keyexprs the session declared to its group, `MAX_DECLARED_KEYEXPRS` | none: out of scope. Since `994e838921` the cooperative engine answers a member's keyexpr ask from its session table (`CoopTables`), so this vector is in no pico or coop image. Its one user is `wz-runtime-tokio`'s `GroupKeyexprs` (`session/mod.rs:703`), and it goes with that table when the tokio engine moves onto the one session core |
| the same file, :380 (`owed`, pushed at :558) | `OwedKeyexprs`: an interest id, a restriction `Option<String>`, whether it ends | the CURRENT interests asking for keyexprs that one turn of the group delivers before the answers go out; not stated | none: out of scope, as the row above (the same structure, the same one user) |
| `wz-capi-coop/src/engine/query.rs:412` (`ANSWERING`, pushed at :427) | `(ThreadId, usize, u64, RequestId)` | the threads answering a query at once, times the nesting of a callback that answers another session's query from inside its own; one set for the process | a static table of the threads the image runs times the nesting it allows, refused past it |
| `wz-ext-pubsub/src/advanced_subscriber/state.rs:2239` (`periodic_requests`, pushed at :2250) | `RecoveryRequest` | one for each sequenced source with no query pending, at most `MAX_ADVANCED_SOURCES`; a vector made and dropped every period | none: the requests handed to the caller one at a time, or a column of `MAX_ADVANCED_SOURCES` rows the subscriber holds |
| `wz-runtime-coop/src/faces.rs:2565` (`LinkSupervisor::listeners`, pushed at :2837) | `Listening<L::Listener>` | the listen endpoints the session's configuration names, known at open | the configuration's listen rows, counted at open |
| `wz-session-core/src/ext_listeners.rs:218` (`blocks`, pushed at :338) | `Box<[Row]>` | `EXT_LISTENER_ROWS`, `MAX_ADVANCED_SUBSCRIBERS` times `MAX_SAMPLE_MISS_LISTENERS`, grown one subscriber's block at a time | `EXT_LISTENER_ROWS` rows placed at open (the table's own place holds them already where it does not grow) |

The sites were read from the call sites of each `grow_one` body in the twin's library, so they are
the twin's; the client grows no vector (no `grow_one`), and its three `finish_grow` copies are the
reserves of its texts. The list goes to the lanes of U1 (`docs/design/u1-r1-region-open.md`,
the region open) and PO, which place the columns. The acceptance is the one-body gate's: in the
commit that takes the last growing vector out of a preset, that preset's case gets the rows
`<alloc::raw_vec::RawVec>::grow_one` and `<alloc::raw_vec::RawVecInner>::finish_grow` at 0
bodies, and its duplicate figure falls by their bytes.

## 10. The typed shells: acceptance rows of the entity relation (D2)

What a slot map's caller still compiles once per row kind is its shell: the choice of the column's
form, the handle split into place and generation, the call of the one core, and the check of the
row's `Option`. The inline-instance reading of the twin at `b62cc1f25b` (DWARF, an estimate that
ranks and is not the build's figure) names the largest:

| shell | copies | bytes |
|---|---:|---:|
| `SlotMap::get` of the write filters | 21 | 1,107 |
| `SlotMap::get` of the subscribers | 20 | 1,060 |
| `session_tables`' `next_in` of the subscribers | 17 | 1,036 |
| `SlotMap::next_place` of the subscribers | 17 | 948 |
| `SlotMap::find` of the write filters | 21 | 743 |
| `SlotMap::get` of the keyexprs | 14 | 698 |

They are not taken out of line: section 3 measured +1,172 for that, since each copy folds its
table's constants. They fall with the number of row kinds and of the sites that name one, which is
D2's design: one relation of entities keyed by kind, so a lookup names the relation and not one of
its kinds. These rows are that design's acceptance. The same reading, after D2, shows fewer
copies and fewer bytes for each row, and no new body of a slot map in the one-body table.

## 11. Request to SCE: one interpreter over descriptor tables

This section is written to be forwarded to the SCE session as it stands. It restates SR7 of
`docs/size/steps/codec-parity.md`, which asked for tables only where a codec's table form is smaller
than its printed form, in the terms of a design that has no per-codec code at all.

### 11.1 What the codec costs today

The bytes are each line's, given to the source file its line table names, with the runtime's and
the language's lines given to the body's own file (scratch attribution of this lane). The twin is
`pico-api-coop-nostd`'s features at `de3e25d85d`; the client is `pico-client-coop-nostd`'s
features at `d827769569`. Both are built with the `capi-nostd` profile and its configuration, with
line tables, and without the size cases' preset limits. The size ledger's codec job reads more
(63,994 and 32,328 at `def2719abe`, `docs/size/steps/codec-parity.md` section 1) because it also counts
the language runtime inlined into the codec bodies. The main session's ledger run is the reading
the acceptance is judged on.

| part | twin | client |
|---|---:|---:|
| generated codecs (`out/wz-codecs`) | 20,370 | 11,256 |
| forge runtime (`backends/rust/forge-runtime`), inlined | 7,975 | 4,850 |
| wz's readers and writers over them (`ext_admit`, `lent_*`, `inbound`, `network_message`, ...) | 26,447 | 13,761 |
| total | 54,792 | 29,867 |

The generated part by kind of message:

| kind | twin | client |
|---|---:|---:|
| query, reply, response | 6,073 | 0 |
| data: push, put, del | 3,747 | 2,801 |
| declarations | 3,678 | 3,329 |
| transport (init, open, join, close, keep-alive, oam, frame header) | 2,756 | 1,968 |
| extension entries | 1,696 | 1,492 |
| shared fields | 1,196 | 677 |
| interest | 988 | 989 |
| scouting | 236 | 0 |

and by file, those of 400 bytes or more in either:

| generated file | twin | client |
|---|---:|---:|
| `msg_put` | 2,264 | 1,588 |
| `response` | 1,873 | 0 |
| `declare` | 1,744 | 1,675 |
| `request` | 1,416 | 0 |
| `ext_entry` | 1,280 | 1,109 |
| `push` | 991 | 913 |
| `init_body` | 983 | 827 |
| `interest` | 839 | 844 |
| `reply` | 680 | 0 |
| `query_ext_entry` | 629 | 0 |
| `msg_del` | 492 | 300 |
| `join` | 476 | 0 |
| `query` | 447 | 0 |
| `encoding` | 438 | 197 |
| `decl_token` | 432 | 192 |
| `decl_kexpr` | 420 | 270 |
| `decl_subscriber` | 192 | 441 |

The per-kind bodies that repeat one rule, read from the symbol table (a row counts the bodies of
one method name over the codecs' types, and the bytes past the largest):

| body | twin | client |
|---|---|---|
| `<..View>::read_with` | 9 bodies, 5,628 B, 3,380 past the largest | 6, 3,790, 1,542 |
| `<..In>::read_into` | 8, 1,543, 1,129 | 6, 1,079, 665 |
| `<..Wire>::write_envelope` | 5, 1,192, 931 | 2, 494, 231 |
| `<..Wire>::write_source` | 4, 1,876, 647 | 2, 389, 105 |
| `<..Wire>::write_source_in` | 5, 857, 572 | 3, 432, 286 |
| `<ExtEntryWire>::write_parts_in` | 2, 400, 187 | 2, 385, 187 |

These are not generic instances of one body: each is a different codec's printed read or write,
which is why only the generator can share them.

### 11.2 Why the tables of ADR 0155 read worse

`docs/size/steps/codec-parity.md` (C4, measured) built the cold codecs as ADR 0155's tables: the
client's codec job went from 32,316 to 38,635 bytes and the twin's from 64,308 to 75,629. Two causes
were read. First, the walker (`read_table` 2,549, `write_table` 2,093) is a fixed cost every
image that uses one cold codec links whole. Second, each table brought code of its own that was
larger than the printed body it replaced: a `TableSource` is four row matches (`number`,
`present`, `said`, `write`) per codec and per source type, and its nested writes went through
`DynSink`, a second instance of every nested writer. The tables were data plus a trait
implementation per codec, and the implementation cost more than the data saved.

### 11.3 The target: upb's shape

upb (the protobuf runtime in C) keeps no code per message. A message's layout is a table in
read-only data: one row per field with its number, its kind, its offset in the message's struct,
its presence (a has-bit or a oneof's case word) and, for a nested message, the index of its
table. One decoder and one encoder, each a single function for every message, read and write a
field by its row: the offset says where the value lies, the kind which wire form it has. A new
message costs its table's rows and no instruction. For the fields read most, a per-message
dispatch table of a few dozen entries, keyed by the tag's low bits, hands each field to a parse
function specialised by wire form and shared by every message (its fast table).

Asked of SCE, for the codecs of a set that are not hot (11.4):

1. **The table addresses the value, not a source.** The generated owned and view types are laid
   out `repr(C)`, and each row holds the offset of its field in them
   (`core::mem::offset_of!`), its wire form (u8, ZInt of a width, VLE, a length and its bytes, a
   nested codec by its table's index, an extension chain by its rule, a variant's arms, SR1), its
   presence (the flag bit in an earlier row) and its bound (SR2). The tables are `static` data.
2. **One reader and one writer, generic over nothing.** `decode(table, &mut SceReader, out:
   NonNull<u8>)` and `encode(table, value: NonNull<u8>, &mut dyn SceSink)`, `#[inline(never)]`,
   one body each per image. There is no trait implementation per codec and no second instance of a
   nested writer: a nested codec is a row that names a table, and the walker recurses on it.
3. **A sender's parts are the value.** wz's writers that send from parts (`lent_*`) fill the
   codec's owned type where it lies, or a parts type that is `repr(C)` with a table of its own, so
   the writer reads the value through the table as the decoder writes it.
4. **A chain and its admission are rows** (SR4, SR5): one chain walk reads a chain's rule and its
   admission from data, for every chain.
5. **Every composed message is parts (SR9).** wz still composes the interest and the response
   final as the codec's lent values (`lent_control::interest*`, `response_final`), so their chains
   are written from a third source form of the extension entry,
   `ExtEntryWire::write_source_in<&ExtEntryIn<Lent>, Layout>` (140 B on the twin). Under item 3
   they become parts as every other sender's are. wz did not convert them first (section 12.7):
   the step saves at most that one body, and the table's value form replaces both forms.
6. **The kept entries are the walk's, by row (SR10).** The generated `MsgPutView::read_with`
   reads the entries of a Put's chain after its shared-memory marker with no hook
   (`ExtEntryView::read_with::<()>`, 209 B, four of its nine calls on the twin). The other five
   are wz's consumers reading a declaration's chain a second time (`DirectSink`,
   `RemoteDeclTable`, `GroupStep::step`, `read_declare`, `InPlaceExtChain::read_folded`).
   Asked: the walk after the marker is the message's hooked walk, and the entries a consumer reads
   are kept by their rows in the record the reader fills. Then no unhooked read of an entry is
   left in the image.

The difference from 11.2 is that a codec contributes rows and no code. The walker is the only code,
and it is paid once.

### 11.4 What stays printed: the hot messages, chosen by a measured Ir row

The receive of a Push (the frame header, the frame, the push, and what their bodies read: the put,
the del, the extension entry, the timestamp, the encoding, the wire expression) and the write of a
Put into its frame stay the straight-line bodies the generator prints today (ADRs 0139, 0140; the
hot roots of `xtask`'s `HOT_DECODE_CODECS`). A codec leaves the table for a printed body only
where the Ir rows below show it: each regeneration that moves a codec to the table is read on those
rows, and a codec whose move raises a row is printed again. The query plane's per-reply reads (the
response, the reply, the request, the query) are held hot today by `docs/size/win-budget/codec-scale.md`
section 5; they stay hot only if the get's row says so.

### 11.5 Acceptance rows

Bytes, read by the size ledger's codec job on each case, with the walker counted:

| row | today | accepted |
|---|---|---|
| `pico-api-coop-nostd` codec job | the ledger's reading at the step's base | lower, and lower than with the codecs printed |
| `pico-client-coop-nostd` codec job | the same | at or under today's, and under zenoh-pico's 35,440 (its locked WIN) |
| a codec moved to the table | its printed bytes | its rows' bytes plus nothing; a codec whose table reads larger than its printed body stays printed (SR7) |
| the walker | none | `decode` and `encode` one body each in every case's one-body table |
| 11.1's per-kind rows (`read_with`, `read_into`, `write_*`) | the counts above | no body for a codec moved to the table |

Instructions, read by the perf matrix's harnesses on the shipped nostd form, each at or under
today's:

| row | today (wz) | source |
|---|---:|---|
| a received put, the subscriber's window, net | 4,836.7 | `docs/size/win-budget/ir-receive.md` section 1 (main `cf6ca0963`) |
| stage 3, the batch and the frame header | 223 | the same, section 2 |
| stage 4, the record's decode | 620 | the same, section 2 |
| a put sent, 8 bytes, the caller | 2,195.1 | `docs/size/win-budget/ir-send-query.md` section 1 |

The rows of the cold operations (declare and retract, open and close) are read and printed with
each step, and are not gated: a table costs a few instructions a field once per entity.

## 12. wz's own readers and writers over the codecs

Section 11 asks SCE for the generated codecs. This section covers what wz writes around them:
`wz-session-core`'s readers and writers. On the twin those are 26,447 bytes, more than the
generated codecs themselves (20,370). Readings are line-table attributions of the unstripped
library, with each inlined line counted in the file it comes from (`attr_lib`, the codec set of
section 11.1). The twin is read at `5831fd37c9` (`.text` 564,972) and the client at the same
commit (`.text` 187,640).

| part of the codec job | twin | client |
|---|---:|---:|
| generated codecs (`out/wz-codecs`) | 20,370 | 11,256 |
| forge runtime | 7,976 | 4,852 |
| wz's readers and writers (`wz-session-core`) | 26,447 | 13,761 |

### 12.1 By function

The writers come to 15,363 B on the twin, by file:

| file | B |
|---|---:|
| `lent_control` | 3,516 |
| `lent_request` | 3,162 |
| `lent_layout` | 2,672 |
| `lent_push` | 2,103 |
| `lent_response` | 1,956 |
| `handshake_encode` | 696 |
| `tx_buf/encode` | 541 |
| `frame_encode` | 510 |
| `ext_chain` | 207 |

The readers come to 11,084 B, by file:

| file | B |
|---|---:|
| `ext_admit` | 4,615 |
| `inbound` | 2,391 |
| `ext_view` | 929 |
| `network_message` and its `pull`, `*_read` | 2,563 |
| `join_decode` | 304 |
| `declare_ext_keyexpr` | 282 |

The largest functions, twin (wz bytes / whole body):

| function | mechanism | B |
|---|---|---|
| `RequestWriter::write_layout` | a Request from its parts over the layout | 3,443 / 4,183 |
| `LentDeclaration::write_wire` | every declaration, composed as the codec's lent value and written over `TxSink` | 2,922 / 3,683 |
| `inbound::read_control` | the transport messages, read inline | 1,959 / 2,676 |
| `lent_push::lay_push` | a Push of a Put or a Del from its parts over the layout | 1,249 / 1,367 |
| `ChainAdmission::show`, `show_query`, `finish`, `judge_entry` | the hook of the one chain walk | 2,549 / 2,759 |
| `ResponseWriter::write_layout`, `with_envelope`, `new` | a Response from its parts over the layout | 2,062 / 2,385 |
| `InPlaceExtChain::read_folded` | a chain read where it lies, after its message | 542 / 610 |
| `read_request`, `read_declare`, `read_response`, `read_push`, `read_response_final`, `read_interest`, `read_oam` | one reader per network kind | 2,680 / 11,029 |
| `walk_records` and `lend_body` x3 | the record walk | 789 / 823 |
| `store_tx`, `IdentityBody::new`, `Layout::{vle, bytes, byte}` | the layout's stores | 982 / 1,064 |
| `project_parts`, `encode_init_into`, `encode_open_head_into`, `send_control_lent` | Init and Open over `TxSink` | 738 / 2,261 |

Of `LentDeclaration::write_wire`'s 3,683 B:
- 1,457 B are `core::result`'s `?`: each kind's composer returns its `DeclarationOf<B>` by value
  in a `Result`, and the `?` moves it again.
- 2,043 B come from `core` in all.

Of `RequestWriter::write_layout`'s 4,183 B, at least 1,072 B are `Option` and `Flatten`: a chain
is laid out as an array of `Option` entries that are flattened.

### 12.2 Where one message has more than one mechanism

The reader side already has the textbook shape for the network messages:
- `walk_records` hands each record to one reader per kind (`lend_body<B>` -> `read_X`).
- Each reader is a view read whose one chain walk is hooked (`ChainAdmission`).
- The JOIN is read once (`join_at`, `08bd6a3f9a`).

The writers and the kept extensions are where one message has two mechanisms:

- **W1. Declarations alone are written over a second sink, from a second source form.**
  - Push, Request, Response, the response final and the interest are laid out once over
    `Layout`, through `store_tx` (the window of a slot, the count and the windowless sink in turn
    are one body). Push, Request and Response are laid out from the codec's `*Parts`.
  - Every declaration is instead composed as the codec's lent value (`DeclKexprIn<Lent>` and the
    rest, in a `DeclarationOf<B>`) and written through `DeclareWire::encode_source` over
    `TxSink`, whose `Error` is `CodecError`. So each writer it reaches is a second instance,
    with a branch at each store. The `TxSink` instances: `DeclareWire::write_envelope` 261,
    `DeclKexprWire` 267, `DeclTokenWire` 275, `WireexprWire` 105, `ExtEntryWire` 140.
  - Under `Layout` (`Error = Infallible`) the same writers carry no error branch, and the count
    of a declaration is the layout counted, not `DeclareWire::measure`.
  - Twin: 3,683 + 1,048 = 4,731 B. Client: 2,165 + its instances.
- **W2. The handshake writes Init and Open over `TxSink`.** `encode_init_into` and
  `send_control_lent` write the Init chain through `ExtEntryWire::write_parts_in<TxSink>` (213)
  and `write_source_in<&ExtEntryParts, TxSink>` (146), beside the layout's instances of the same
  writers (187, 146). Together, W1 and W2 keep `TxSink`'s `SceSink` implementation in the image:
  468 B, plus 1,407 B of codec writer instances over it (twin; client 468 + 1,136).
- **W3. The extension entry is written from three source forms**: `ExtEntryParts` by value
  (`write_parts_in`), `&ExtEntryParts`, and `&ExtEntryIn<Lent>` (the interest and the response
  final lay out lent entries). With two sinks that makes six bodies, 972 B on the twin. One source
  form over one sink is one body.
- **R1. The kept entries are moved out of the hook.** A reader makes its `ChainAdmission`, reads
  through it, then moves the entries it kept into its record
  (`out.exts = hook.take_request_exts()`). On the twin, `read_request` holds 369 B at that line
  and 309 B of `Option::take`, and `read_push` and `read_response` hold the same moves. The
  textbook hook keeps each entry in the record it fills, in place.
- **R2. The consumers read an extension entry a second time.** `ExtEntryView::read_with::<()>`
  (209) is a second read of entries the hooked walk (`read_with::<ChainAdmission>`, 209) has
  already read. Its callers are `DirectSink`, `RemoteDeclTable`, `GroupStep::step`,
  `read_declare`, `InPlaceExtChain::read_folded` and `MsgPutView::read_with`. A consumer that
  takes the entry the hook kept needs no second read. The hook keeps what the dispatch reads (R1);
  what a consumer reads beyond that, it walks again.

### 12.3 The textbook target

- **One writer per message kind**: its codec `*Parts` laid out over `Layout`, which is the
  seam's one sink.
  - `store_tx` stores a layout into a slot's window, counts it, or writes it in turn into
    `&mut dyn SceSink` for a buffer that lends no window.
  - No codec writer is instantiated over any sink but `Layout`.
  - The count of a message is its layout counted, never a second measure.
- **One reader per message kind**: a view whose one hooked chain walk keeps the entries in the
  record the reader fills. A consumer reads the kept entry. An owned form is made from the view
  (`to_owned`), never by a second decode.

### 12.4 The steps that do not wait on SCE, in order

| step | change | expected, twin |
|---|---|---|
| G1 | declarations laid out from `DeclareEnvelopeParts` and each kind's `*Parts` over `Layout` through `store_tx`; `encoded_len` is the layout counted | the `TxSink` instances of W1 gone, the `?` moves gone |
| G2 | Init and Open laid out over `Layout` | `ExtEntryWire::*<TxSink>` gone (measured a rise; 12.7) |
| G3 | the interest and the response final laid out from `*Parts`; one entry source form | three of the four remaining entry writer bodies gone |
| R1 | the hook keeps entries in the reader's record in place | the take-and-move lines gone from each reader |
| R2 | consumers read the entry the hook kept | `ExtEntryView::read_with::<()>` gone where its callers' entries are kept (waits on SCE; 12.7) |

Each step is one commit. It is measured by a build of both presets before and after, and kept only
when `.text` falls on both, or falls on one and does not rise on the other.

### 12.5 Acceptance rows

Bytes, from the unstripped library of the twin build and the client build, `.text` and the
wz part of the codec job (12.1). The figures are at `5831fd37c9`:

| row | twin today | client today | accepted |
|---|---:|---:|---|
| `.text` | 564,972 | 187,640 | lower after each step |
| wz's readers and writers | 26,447 | 13,761 | lower after each step |
| codec writer instances over `TxSink` | 1,407 | 1,136 | 0 after G2 (W1, W2) |
| `TxSink`'s `SceSink` implementation | 468 | 468 | linked only by the frame writer's own header |
| `LentDeclaration::write_wire` | 3,683 | 2,165 | one layout call, the kinds' writers over `Layout` |
| `ExtEntryWire` writer bodies | 6 / 972 | 5 / 817 | 1 after G3 |
| `ExtEntryView::read_with::<()>` | 209 | 209 | 0 after R2 |

### 12.6 What SCE's interpreter subsumes

Section 11's interpreter replaces the generated per-kind bodies: the `*Wire` writers, the
`*View::read_with` and `*In::read_into` reads, and the chain walks. It does not replace wz's
seam. The split, in the shape of the SR rows of `docs/size/steps/codec-parity.md`:

- **SR8. The sink is the caller's.** The interpreter's `encode(table, value, &mut dyn SceSink)` is
  called with wz's `Layout` (12.3). The window, count and in-turn stores stay wz's (`store_tx`).
  G1 and G2 put every writer behind that one sink, so the interpreter has one sink type to serve
  and the steps are not undone by it.
- **SR9. A sender's parts are the table's value.** The `*Parts` that G1 and G3 make the one source
  form are what section 11.3 item 3 asks to be `repr(C)` with a table. wz composes them, and the
  table writes them.
- **SR10. The hook keeps by row.** The admission (`ChainAdmission`'s verdicts) and the kept
  entries (R1, R2) become rows of the chain's rule (SR4, SR5): an entry id, its verdict, and the
  offset in the record it is kept at. The interpreter's one chain walk then fills the record, and
  `ext_admit`'s per-kind `take_*_exts` and the consumers' second reads have nothing left to do.
  Until then, R1 and R2 are wz's, and they lay the record out the way the row will name it.
- **Not built in wz**: wz keeps no type-erased vector of its own. A growth site of the standard
  `Vec` becomes a column placed when the session opens, a shell inlined at its callers becomes a
  D9 acceptance row, and the codec bodies are the interpreter's.
- **What wz still writes**:
  - the composition of each message's parts from a session's state (`lay_push`'s key, QoS and
    stamp choices, `RequestWriter`'s chain);
  - the verdict rules that are wz's policy (`judge_entry`);
  - the record walk (`walk_records`).

  The interpreter does not subsume these, and section 11's acceptance rows do not count them.

### 12.7 Measured

Each step was built on both presets at its commit; `.text` of the unstripped library:

| step | commit | twin | client |
|---|---|---:|---:|
| merge of main (baseline) | `5a769a66fb` | 564,988 | 187,640 |
| `lock_called` out of line under `threads` | `5831fd37c9` | 564,972 (-16) | 187,640 (0) |
| G1a: declarations over the one layout | `39ce718ff3` | 564,472 (-500) | 187,192 (-448) |
| G1c: laid out where composed | `cca17d6130` | 564,296 (-176) | 187,096 (-96) |
| G1b: laid out from the codec's parts | `0c490b2fb2` | 563,196 (-1,100) | 186,216 (-880) |
| R1: entries kept in the record in place | `c5dd1b35b4` | 561,692 (-1,504) | 186,104 (-112) |
| total | | -3,296 | -1,536 |

Dropped, not on the branch:

- **G2, Init, Open, the held chain, the bound and Close over `Layout`**: twin 563,708 (+512). The
  `TxSink` entry writer stayed, because a fragment's head writes its chain through it. With the
  fragment head laid out as well, both `TxSink` entry writers went (-213, -146), but the twin was
  still 563,276 (+80). The Init writer laid out in a closure (448) is larger than the Init written
  in line over `TxSink` was (265 of `encode_init_into`), and the Open head, the held chain and
  Close each gained a closure body of their own. W2 is left to SR8: under the interpreter there is
  one writer body whatever the sink, so the second sink costs no instance.
- **G2 built again, 2026-12-14, with the rest of the 12.3 target** (lane `codec-job-w`): the +80 B
  above was read before three changes that made every sink but the layout cost more than its
  instances. A printed cold body writes through `sce_forge_runtime::cold`'s `&mut dyn SceSink`
  (C10), so each sink type made a trait object links the whole `SceSink` table, its QUIC varint
  slots (the pin of 2026-12-07) and fixed-width slots included, which no zenoh codec writes; and a
  byte run is written by `bounded::write_walked` (ADR 0204), one copy per concrete sink and per
  trait object's error type. On main's API image at `cc3bd22f1e`: `SliceSink`'s table 1,171 B
  (made a trait object by the Scout's writer alone), the transmit sink's about 700 B, the
  layout's 370 B; `write_walked` over the transmit sink 210 B and over `dyn SceSink<Error =
  CodecError>` 342 B with `put_run`'s copy 150 B; `ExtEntryWire::write_printed_in` over the
  transmit sink 405 B. So the step is the whole target, judged as one replacement: the Init, the
  Open, its head, its held chain and its bound, the Close and the fragment head laid out over
  `Layout` (`store_tx`, in turn where a buffer hands out no window); the frame head stays main's
  one body, `frame_head::lay_frame_head` over its direct `HeadSink`, which a put at rest shares
  with `begin_frame`; the Scout,
  a named key's head and the `ext_keyexpr` body laid out over a window of the layout; and a
  layout in turn handed its buffer as `InTurnSink`, one method, not as the codec's sink.
- **G3, the interest and the response final from `*Parts`**: not coded. Its ceiling is the one
  `write_source_in<&ExtEntryIn<Lent>, Layout>` body (140, twin only), and removing it needs the
  lent `Interest` composers, which the group's sender and the session's call, to become parts. That
  is SR9's form, so the step is left to it.
- **R2**: four of the nine calls of `ExtEntryView::read_with::<()>` are in the generated
  `MsgPutView::read_with`, which reads the entries of a Put's chain after the shared-memory marker
  with no hook. The body stays as long as that read does, so the row is SCE's (SR10): the walk after
  the marker takes the message's hook.

The acceptance rows of 12.5 at `c5dd1b35b4`:

| row | twin | client |
|---|---:|---:|
| `.text` | 561,692 | 186,104 |
| codec writer instances over `TxSink` | 359 (the two entry writers, W2) | 344 |
| `LentDeclaration`'s writer | 1,966 (`lay`, over `Layout`) | 911 |
| `ExtEntryWire` writer bodies | 5 / 832 | 4 / 677 |
| `ExtEntryView::read_with::<()>` | 209 | 209 |
| `read_request`, `read_response`, `read_push` | 1,163, 2,077, 960 | -, -, 927 |

### 12.8 G3: the interest and the response final from their parts

Lane `sz-get`, branch `sz-get-1210`, commit `19b52e9732`. SCE now emits `InterestParts` and
`ResponseFinalParts` (`out/wz-codecs/interest.rs`, `out/wz-codecs/response_final.rs`), so the step
12.7 left to SR9 is a consumer change alone, with nothing under `out/` touched.

- **What was written twice.** The interest's composers (`interest`, `interest_exact`,
  `interest_unrestricted`, `interest_final`, `interest_propagated`) and `response_final` built
  the codec's borrowed view, whose `ext_qos` chain is a lent `ExtEntry`: its writer was inlined
  into `InterestOf`'s and `ResponseFinalOf`'s layout closures (in the coordinator's `--explain` of
  the twin on 2026-12-10, 145 B and 30 B of `wz_codecs::ext_entry` and `ext_zint` inside those two bodies), beside the
  `ExtEntryWire::write_parts_in::<Layout>` every message laid out from its parts already calls.
- **What it is now.** The composers return `InterestParts`, whose keyexpr is `WireexprParts` over
  `local_parts`; a propagated interest borrows one static chain, `DECLARE_QOS_CHAIN`, which the
  declarations' layout (`LentDeclaration::lay`) now borrows too; `ResponseFinalOf::encode` lays
  the final out from `ResponseFinalParts` with its one entry in its own frame, and is the count
  (`response_final_len`) and the store alike. The lent `ExtEntry` composers (`chain_of`,
  `qos_entry`, `local`) are the declarations' alone and carry `codec-declare`.
- **Expected.** The two inlined entry writers go, less the calls of the shared one: -100 to
  -170 B on the twin, and the interest's share on the client. The `TxSink` copy of
  `write_parts_in` (378 B, a fragment head's chain) is W2's and stays.
- **Measured** against `9fec812107`: -234 B on the twin and -152 B on the client.
- **Tests.** The byte-for-byte pairs of every composer against its owned builder stand
  (`lent_control`'s `an_exact_interest_is_written_as_its_builder_writes_it`,
  `a_response_final_is_written_as_its_builder_writes_it`, the propagated and final matrices, and
  `tests/lent_control_alloc.rs`'s `every_control_writer_costs_the_heap_nothing_and_its_builder_costs_it_something`):
  a parts composer that drops the `Z` bit, the chain or a keyexpr's suffix differs from its builder.
