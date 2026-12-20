# Codec receive side: what a read written by hand deletes beyond SR31

Status: reading, 2026-12-18. Parts 1 to 3 of the six-part note, and section 4, C3's step with its
deleted bodies; the measured shapes follow as the spikes are read. Nothing here was measured by this
lane.

Basis: the size ledger's `--explain` of main `40e52bfc6e`, case `pico-api-coop-nostd` (codec area:
wz 57,152 B, zenoh-pico 32,742 B, +24,410), and its line table (bytes per body per source line). Every
figure with a body or line name is the explain's; a figure marked *est.* is this note's estimate and
holds nothing until a tip is measured.

## 1. zenoh-pico's same work

zenoh-pico decodes each message once, into the value its receivers read, and returns at the first
error (`_Z_RETURN_IF_ERR`). Its decode bodies in the api case come to about 10,800 B; the rest of its
codec area is encoders (about 7,900 B) and the constructors, copies and clears of the message values
(`_z_n_msg_make_*`, `_z_n_msg_copy`, `_z_t_msg_copy_*`, about 9,100 B).

| work | file @ phrase | bodies (B) |
|---|---|---|
| extension chain | `codec/ext.c` @ `while (has_next && ret == _Z_RES_OK)` | `_z_msg_ext_decode_iter` 120, `_z_msg_ext_decode` 76, `_z_msg_ext_unknown_body_decode` 51 |
| chain judgement | a callback a message, a `switch` on the full id whose `default` checks the M flag | push 159, declare 144, request 234, response 257, query 314, push body 242, undeclare 231, OAM 144, join 186, fragment 60, init 46, queryable 50, subscriber 26 |
| declarations | `codec/declarations.c` @ `switch (_Z_MID(header))` | `_z_declaration_decode` 346; kexpr 149, undecl kexpr 59, subscriber 165, queryable 173, token 160, undecl trivial 108 and three 68, final 26 |
| network messages | `codec/network.c` | `_z_network_message_decode` 320, request 280, response 252, push 159, OAM 205, interest 207 and 131, declare 131, response final 57 |
| zenoh messages | `codec/message.c` | put 257, del 160, reply 172, push body 268, source info 160, wire expr 149, id as slice 306, hello 188, scout 133, locators 220 |
| transport | `codec/transport.c` | `_z_transport_message_decode` 241, init 507 and 107, open 225 and 82, join 420, fragment 108, frame 85, keep alive 26 |
| primitives | `codec.c` | zint64 181, zint64 with reader 165, str 137, string 89, bytes 80 and 72, encoding 69, zint16 52, zint32 51, zsize 55 |

## 2. wz's bodies on the receive side

The bodies of the area classed by what they do (a read, a walk, an admission, a view's lend), from
each owner's largest bodies; 3,108 B of the area sit in bodies the explain does not list by name and
are left out. Receive: about 31,000 B, against zenoh-pico's 10,800: the receive side holds about
20,000 B of the area's 24,410.

| group | receive (B) | largest owners |
|---|---:|---|
| SCE runtime | 10,217 | `chain` 4,217, `reader` 2,543, `codec` 1,059, `table::layout` 925, `view` 330, `storage` 210, `records` 185, `membership` 180 |
| generated (`out/wz-codecs`) | 15,057 | declare 1,619, response 1,072, request 1,007, push 775, put 769, query 610, reply 504, join 432, OAM 396, interest 392 |
| hand-written (`wz-session-core`) | 5,735 | `inbound` 1,404, `network_message` 1,102, `network_message::pull` 982, `ext_view` 804, `ext_admit::chain` 622 |

The largest receive bodies, every owner's lines summed:

| body | B |
|---|---:|
| `pull::lend_view`, seven copies, with the three readers they call (Declare 3,971, Interest 1,091, Response final 505, OAM 364, ...) | 11,477 |
| `inbound::read_control` | 2,414 |
| `network_message::read_response`, `read_request`, `read_push` | 1,891, 1,409, 1,152 |
| `MsgPutView::read_into_with` | 1,498 |
| `ChainAdmit::admit` | 1,149 |
| `walk_chain_with`, two copies (QueryExtensionsWalk, ExtEntryWalk) | 1,058, 1,002 |
| `QueryExtEntryView::read_into` | 1,047 |
| `QueryView::read_with`, `ReplyView::read_into_with`, `OamView`, `MsgDelView`, `TransportJoinView`, `InitBodyIn` | 850, 760, 467, 446, 430, 426 |
| `scouting_host::read_hello`, `fragment_head_in_place`, `unit_walk::read_head` | 676, 522, 458 |
| `SceCursor::read_vle_inner` | 523 |

Single source lines the line table charges across the whole image:

| line | what it is | B |
|---|---|---:|
| `chain.rs:1111` | `Kept::new`, built at every chain walk's call site with the scan's other by-value arguments | 2,570 |
| `table/layout.rs:101` | `Maybe::as_option` at each reader of a gated field | 1,012 |
| `reader.rs:186` | `settle`'s refusal arm, a default made at every step that can refuse | 695 |
| `reader.rs:623`, `:625` | `read_frame`'s begin and verdict, a frame each | 521 |
| `reader.rs:291` | `rest()` | 420 |
| `out/wz-codecs/*.rs:-` | code of no line in the generated reads (moves of views), `declare.rs` 650 of it | 1,430 |
| `declare.rs:1867` ... `:1923` | the arm made of its body's default before the body is read into it, 86 B an arm, and its `if let`, 44 B | about 1,100 |

## 3. The structural cause

**C1, a default before every read.** A view's arm is first made holding its body's default and then
read into (`declare.rs:1866` to `:1949`), and every refusable step makes a default of its value
(`settle`). SR31 is this cell: S1 stores an arm by one value read with no default, S2 reads a
variant-free view's inner body by value too (eight of the nine declaration arms by one `read_with`).
zenoh-pico writes the tag and decodes the body where it lies (`decl->_tag = ...; ret = ..._decode(&decl->_body...)`).

**C2, a generic chain walker called with a by-value argument tuple.** Each chain is read by
`walk_chain_with::<W, H, A, N>(cursor, &SCAN, SITE, hook, ChainScan { .. }, Kept::..., None)`: one
copy a walk type (2,060 B for two), seven arguments at each site (the 2,570 B of `chain.rs:1111`),
and `ChainAdmit::admit`, a table interpreter of identity rank, repeat, reserved value and body codec
(1,149 B). zenoh-pico has one walker of three register arguments (120 B) and the judgement as a
`switch` a message whose `default` is the M-flag check.

**C3, a shell a record kind.** Each kind's view is read once, where it lies: of the 11,477 B of the
`lend_view` copies and the three readers they call, 9,279 B is that one read (generated and SCE
runtime lines). The rest, 2,198 B in api (1,523 client, 1,685 peer), is a shell each kind repeats:
its record's default made before the read (`PushRead`, `RequestRead`, `ResponseRead`, 670 B, C1's
shape again), the walk's hand-over (`pull.rs`, 740 B), the chain hook made and named a kind
(`ext_admit/chain.rs`, 272 B) and the engine's hand (`direct.rs`, 125 B). zenoh-pico decodes into
the one `_z_network_message_t` its receivers read, behind one `switch`.

**What a read written by hand deletes beyond SR31** (all *est.*, none measured):

| cause | the hand-equivalent shape | deletes |
|---|---|---|
| C2 | one walker generic over nothing: reader, a `&'static` rule table, the hook as one trait object; two arguments at a site | the second `walk_chain_with` copy and most of the per-site tuple: about -3,000 B *est.* |
| C2 | the admission printed as a `match` on the identity a chain, its default the mandatory-bit check | `ChainAdmit::admit` against the printed matches: -0 to -600 B *est.* |
| C1 | a step that stops at the first refusal, its value never made | the `settle` defaults and the per-frame verdict: -500 to -1,000 B *est.* |
| C3 | one lend for every kind, its record read with no default | at most the 2,198 B shell, less one copy of it: -1,000 to -1,700 B *est.*; the lend is the R1 structure of `docs/size/steps/codec-one-form.md` section 3 (register row AX-6) and is not designed again here |

Together about -4,500 to -6,300 B *est.* beyond SR31, against a receive-side gap of about 20,000 B:
most of the gap is the reads themselves, generated and runtime lines that a hand read of zenoh-pico's
shape writes in fewer bytes, not a second read.
C2 and C1 are SCE's runtime and templates (requests to SCE, not wz edits); C3 is wz's side of the seam.
C2 is the register's row `codec-rx-C2`.

## 4. C3: each record kind handed over where it is read (register rows AX-6, AX-11, AX-12)

**Shape.** Each kind keeps its own `lend_view` instance, so the frame a record is handed from holds
its own kind's view and no larger one. `hand_over` is compiled into it: the record's kind is a
constant there, so the consumer's `take_record` (`LentRecords::take_record` and
`report_lent_record`, both inlined) folds to that kind's hand alone, and no kind is asked of the
record at run time. Each kind's hand is in one read only, as each case of one `switch` is: the copies
hold what differs by kind (the read, the hand of the kind), and what does not is one body for each
consumer or sink, out of every read: the refusal of a record the namespace drops (`refuse`), the
sink's admission (`EventSink::admit`, called by `admission_of`) and the alias literal of a group
member (`member_literal`). What `report_lent_record` keeps in a copy is of the kind: the record's
facts (`JudgedFacts::of_record`) and its fields set in place (`sent_by`, `with_literal_key`,
`set_effective_qos`), so the step that would have moved its middle out (AX-11) is withdrawn. `EachRecord::take_record_apart` and `LentView::HANDED_IN_PLACE` go: every kind is handed in
place, as only Declare was. It is built on today's walk (`lend_next`), so it does not wait on
codec-C8; the generated record pull changes what calls `lend_view`, not this body.

**Not this shape: one hand for every kind's read (AX-10, withdrawn).** `lend_view` generic over the
kind alone, its hand one `dyn FnMut(&mut dyn LentView)`, read the pair `declare-recv` at 3,314.0
Ir an operation against 3,157.5 (x1.05, about +78 a declaration) and `get` at +38: the consumer's
`take_record` is handed a record whose kind it no longer knows, and asks it again for every record.
A copy of the read for each consumer would cost only where an image walks two consumer types,
which the walk's questions (`K`: `KnowsNone`, `KnowsRepeats`) could make; none does, for a sink
walks with one `K` only (every `lend_view` copy of the three cases is `LentRecords<DirectSink,
KnowsNone>`), so the step that would have folded them (AX-12) is withdrawn.

**Nor one out-of-line judge of every kind's read (withdrawn).** `c52b59bec1` kept each kind's read
generic and moved the chain hook and the frame's read into one body, `read_judged`, handed the rest
of the read as a `&mut dyn FnMut`. With it `declare-recv` read 3,657.6 Ir an operation
(`388ad5b042`); with that commit alone undone, 3,522.9 (`d28ff669c8`): a call and an indirect call
for each record. Undoing it gives back 524 B of api flash, 120 of nostd, 540 of pdef and 996 of ship.

**(a) The bodies it deletes or shrinks**, by the line table of main `40e52bfc6e`:

| what | api | client | peer |
|---|---:|---:|---:|
| `take_record_apart` (becomes `hand_over`, kept) | 1,229 | 476 | 476 |
| the consumer's `take_record` inlined in `lend_view<DeclareView>` (`direct.rs`, `registry.rs`, `region.rs`, `engine.rs`) | 125 | 137 | 276 |
| `pull.rs` shell of the copies (Declare, Interest, Response final, OAM, Response, Request, Push) | 97, 188, 121, 109, 75, 75, 75: 740 | 549 | 539 |

What can go: the inlined `take_record` and the part of each copy's shell that was the two hand-over
branches; *est.* -300 to -700 B a case. Not here: the `PushRead`, `RequestRead` and `ResponseRead`
defaults (203, 204, 263 B), a view with an arm read in place, which is SR31's cell (section 3, C1).

**(b) The new shape, measured**: the spike `a5fc7a61d1` (branch `codec-rx-c3`, one out-of-line
`hand_over` for every kind) against its merge-base, read by the coordination session: api -80 B,
RAM 0; pdef not read (the two builds' fingerprints differed), nostd not measured. Its instructions
were not read; it handed Declare out of place, which the shape above does not. The shape above is
measured at each of its two steps: the pair `declare-recv` and `get` at or below main, and the three
images.

**(c)** -80 B in api, below the estimate: the inlined `take_record` and the shells were mostly the
calls that stay. The step keeps its row: the codec-tx lane's hand reads of each kind (its rows RXH-*: the
kinds' read bodies and the `PushRead`, `RequestRead` and `ResponseRead` defaults) build on
`hand_over`, and `ext_admit`'s `ChainAdmission` stays with row C9-fin. Each body is one row's. **Holds:** the pull's walk tests and the in-place dispatch tests of each plane,
unchanged; no byte on the wire and no record handed changes.

## Not in this note

Parts 4 to 6 (target structure with its deleted bytes, the spike-measured proof, the step plan). The
SR31 spikes are three branches on one base: `codec-rx-sr31-base` (SCE `a71526308b4`, the parent of
S1), `codec-rx-sr31-s1` and `codec-rx-sr31-s2`; S1 and S2 are read against the base, because the
base itself moves SCE 97 commits past the pin of main. Their figures, and C2's, are read before the
codec-tx lane's RXH steps: a kind whose generated read those steps take out of an image leaves less
for SR31 and C2 to take in it.
