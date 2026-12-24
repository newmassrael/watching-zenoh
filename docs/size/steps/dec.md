# Receive decode: one straight read a message

Status: design, 2026-12-22, lane `red-b9a0-1219` (DEC), read at `76754640715` (SCE `dc6069b804`).
Documentation only. Register row `deploy/size-steps/register/DEC.toml`. The tip kind is a
structural replacement; its steps are judged when it is finished. This note builds on
`query-decode.md` (lane `fold-codec`), which read one query's decode line by line. It does not
repeat that reading. It states the structure that replaces the decode, and where that structure
has to live. Since the 2026-12-22 handover, the received decode and read belong to this note.
That covers `network_message`, `ext_admit`, the generated readers and `reply.rs`'s decode;
`get.md` section 10.5 withdrew GET-2 into it.

## 0. Where the figures come from

- **Stages.** These are pico-compare opcount figures for a tcp get of 8 B, as relayed by the
  measuring lane on 2026-12-22, in Ir per operation (zenoh-pico / wz):

  | stage | zenoh-pico | wz |
  |---|---:|---:|
  | asking side's decode | 1,434 | 2,235 |
  | answering side's decode | 861 | 1,730 |
  | answering side's read | 451 | 696 |

  The asking side's decode is the Response with its Reply and Put, and the Final.
- **Bodies.** The wz bodies come from the opcount run of tree `f550b25f1e` (base `eb32b96fd5`,
  arm W, the size gate's `pico-client-coop-nostd` form). Each figure is that run's count at
  1,200 gets less its count at 400, divided by 800. The call counts are worked out the same way.
- **Bytes and frames.** Both are read from the same run's x86-64 libraries, the wz library and
  zenoh-pico's, with `nm -S` for bytes and with the prologue for frames. A frame is
  `sub rsp` plus eight bytes a push plus the return address.
- **Not read here.** These are not the four images' bytes. The completion table (section 7)
  names the bodies; their image bytes are the size lane's to read with `size-explain` at step S0.
- **Session-2 stack peak.** The measuring lane read the peak at 11,720 B against zenoh-pico's
  9,776 B. Two frames of its chain belong to this note: `lend_view` at 1,312 B
  (`network_message/pull.rs` @ `V::lend(rules, cursor, |view| {`) and `walk_lent` at 960 B.
  The x86-64 read gives exactly 1,312 B to `read_request`, the frame entered from that line
  (section 3.3). The frames above them, `DirectSink::request` and the query answer's, are the
  ST lane's.

## 1. The cell

| side | body | wz Ir | calls | what it is |
|---|---|---:|---:|---|
| asking | `read_response`, inclusive | 1,658 | 1 | the Response, its Reply and Put |
| | `walk_chain_with<ExtEntryWalk, ..>`, inclusive | 981 | 1 | the Response's chain, two entries: QoS and responder |
| | of it: its own lines | 326 | | |
| | of it: `ChainAdmit::admit_judged` | 206 | 2 | |
| | of it: `judge_entry_body<SetBodies>` | 248 | 2 | the responder's body read |
| | of it: `ExtEntryView::read_into` | 129 | 2 | |
| | of it: `ChainAdmission::show` | 48 | 2 | |
| | of it: `RuleScan` next, after, close | 50 | 4 | |
| | `ReplyView::read_into_with`, inclusive | 240 | 1 | `MsgPutView`'s 166 among it |
| | `WireexprView::read_into` | 147 | 1 | |
| | `SceCursor::read_vle_inner` | 262 | 5 | 52 a ZInt |
| | `lend_view` of Response and of Final, their own lines | 195 | 2 | |
| answering | `read_request`, inclusive | 1,534 | 1 | |
| | `walk_chain_with<ExtEntryWalk, ..>`, inclusive | 787 | 1 | two entries: QoS and timeout |
| | `memcpy` from `read_request` | 154 | 1 | the Query's view copied into place (`query-decode.md` R2) |
| | `QueryView::read_with` | 136 | 1 | |
| | `WireexprView::read_into` | 147 | 1 | |
| | `lend_view<RequestRead>`, its own lines | 113 | 1 | |
| | `SceCursor::read_vle_inner`, `SceReader::read_vle_inner` | 111, 101 | 2, 6 | |
| read | `StreamFlow::receive`, its own lines | 749 asking, 409 answering | 2, 1 | the batch's framing and the pool's buffer |

zenoh-pico handles two entries of a chain in 323 Ir: the read 202, the judgment 33 and the loop
88 (`query-decode.md` section 2). wz spends 787 Ir answering and 981 Ir asking. **The chain is the
cell.** About 530 Ir of each side's walk is the walk and its admission, which have no
counterpart in zenoh-pico.

### 1.1 The asking side, part by part against zenoh-pico

One tcp get of 8 B at `17f32cf27a7` (`opcount`, host-peer-admin, the get stages): the Response
with its two entries, its Reply and Put, and the Final. zenoh-pico 1,434, wz 2,235, **+801**. Both
sides' Ir are the run's, by function, each its own lines only; the run gives no line of either, so
what a body's lines do is read from the source and no Ir is put on a single line.

| part | zenoh-pico | Ir | wz | Ir | wz less zenoh-pico | target |
|---|---|---:|---|---:|---:|---:|
| the message's kind, its record's place, its hand | `_z_network_message_decode` (2 messages) | 162 | `lend_view` of the Response 148, of the Final 130 | 278 | +116 | 180 |
| the Response's own fields | `_z_response_decode` | 66 | `read_response` | 152 | +86 | 90 |
| the key | `_z_wireexpr_decode` 44, `_z_string_decode` 29 | 73 | `WireexprView::read_into` | 119 | +46 | 75 |
| the Response's chain, two entries | `_z_msg_ext_decode_iter` 66, `_z_msg_ext_decode` 56, `_z_msg_ext_decode_zbuf` 26, `_z_response_decode_extension` 79 | 227 | `walk_chain_with` 326, `admit_judged` 206, `judge_entry_body` 138, `ExtEntryView::read_into` 62 | 732 | **+505** | 230 |
| the Reply | `_z_reply_decode` | 33 | `ReplyView::read_into_with` | 62 | +29 | 35 |
| the Put and its payload | `_z_push_body_decode` 30, `_z_bytes_decode` 78 | 108 | `MsgPutView::read_into_with` 152, `PublicationBody::lent` 38 | 190 | +82 | 110 |
| the ZInts and the single bytes | `_z_zint64_decode` 384, `_z_uint8_decode` 210, `_z_zsize_decode` 91 | 685 | `SceCursor::read_vle_inner` 277, `SceReader::read_vle_inner` 140, `cold::read_u8` 48 | 465 | **-220** | 465 |
| bodies the run's list does not name | | 80 | | 237 | +157 | 80 |
| **sum** | | **1,434** | | **2,235** | **+801** | **1,265** |

The targets are this note's, inside section 6's 1,300; none is a measurement. The 237 is what the
stage holds past its fourteen named bodies, and this run does not name them. An older run of another
scene (core `fc4d44604c`) does, at 239: `ChainAdmission::show` 36, `ExtZbufIn` 32, `EntityGlobalIdIn`
31, `end_frame` 26, `RuleScan::after` 24, `begin_frame` 22, `begin_within` 20, `RuleScan::next` 9,
`take_slice` 9, `ExtZint` 7, `end_within` 6, `RuleScan::close` 5, `read_vle_u64` 4, `read_vle_u32` 4,
`admitted` 4. By group: the entry's and the responder's bodies 105, the frame's open and close 48,
`show` and `admitted` 40, the `RuleScan` 38, ZInt thunks 8.

Line by line, what each side does and which of it the other lacks:

| zenoh-pico | wz | in wz only |
|---|---|---|
| `network.c`:630-668: the message zeroed, one byte taken by reference, one `switch` | `pull.rs` @ `fn lend_view<`: `ResponseRead::default()` made, read, then `hand_over` to the kind's consumer; the Final by `lend_where_read` | the Final: a `ChainAdmission` made and `hook.judged` round a read of one ZInt; the refusal named by the hook. The consumer's hand is in `lend_view`'s own lines, and zenoh-pico's is outside its decode |
| `network.c`:337-343: the request id, the key, `if Z` | `out/wz-codecs/response.rs` @ `pub fn read_into_with<H: ResponseHook`: the header, the request id, the key, three empty slots, `if Z` | three slots made and moved out; `header`, `request_id`, `extensions` and the slots held as locals and stored at the end |
| `message.c`:132-151: the id held to 16 bits, the suffix aliased | `out/wz-codecs/wireexpr.rs` @ `pub fn read_into(`: the arm chosen by the mapping bit, set where the view holds another, then the id and the suffix | a second match to reach the arm, and the arm installed where the key's mapping is not the default's (Local) |
| `ext.c`:226-238 and 130-142: a unit entry made, the header, the body by its encoding, the callback, the entry cleared, Z tested | `chain.rs` @ `pub fn walk_chain_with<`: the scan and its admission looked up; an entry: mark, read, `failed`, carrier, `admit`, the body step, `show_entry`, `failed`, count, `advance`, `ended`, `counted`, `after` | everything but the read, the count's loop and the Z test (section 3.1) |
| `network.c`:306-335: one `switch` on the full id: the QoS stored; the responder's zid and eid read into the message | `chain.rs` @ `fn admit_judged(`, then `pub fn judge_entry_body<`; later `reply.rs` @ `pub fn decode_responder_ext_body(` | the identity ranked among the known ones; the responder's body read once to judge it and again to use it |
| `network.c`:344-352: the body's header, one `switch` | the body's byte peeked, the arm installed unless held, `ReplyView::read_into_with` | the peek, then the header read again by the body; the refusal of a Reply's own chain asked of the view (`response_read.rs` @ `fn reply_refusal(`) |
| `message.c`:535-548: the consolidation, `if Z`, the put's header, one call | `out/wz-codecs/reply.rs` @ `pub fn read_into_with<H: ReplyHook`: the same, by a peek and an arm | the peek, as above; the Put is the default's arm and none is installed |
| `message.c`:337-357 and `codec.c`:264-274: three flag tests, the payload's length, its slice counted into the batch | `out/wz-codecs/msg_put.rs` @ `pub fn read_into_with<H: MsgPutHook`: the same tests, then two slots and one note for a chain that is absent, the length held to 32 bits, the slice bounded | the shared-memory gate asked of the notes three times (the length, the slice count, the arm of `extensions_has_0x12`) where the message has no chain; two slots made and moved |

Three things follow, and they move this note's plan:

1. **The ZInt is no loss on this side.** zenoh-pico pays a call a byte and wz pays 220 less for the
   same reads. Nothing here supports the 187 that section 8.1 first gave a ZInt step (section 4).
2. **Section 8.1's steps do not reach the target.** Its sum starts at 2,087, which leaves out
   `lend_view` of the Response (148 here; 2,235 less 2,087). With it, the straight read (-528) and the
   responder's second read (-40) take 2,235 to about 1,667: above zenoh-pico's 1,434 and above the
   target. Section 8.2 counts what is left. This adds measured and targeted figures of two trees,
   so it is a reading for the plan and not a result.
3. **What no step holds is +359**: the record's place and hand (+116), the Response's own fields
   (+86), the Put (+82), the key (+46) and the Reply (+29). No arm is installed over
   a default for the Reply or the Put of this get: `ResponseViewVariant`'s default is the Reply and
   `ReplyViewVariant`'s the Put. Only a key of the mapping that is not the default's pays it. What
   the Response, the Reply and the Put do share is a tag peeked and read again by the body, and
   fields held as locals and stored at the end. The request to SCE (S1) names each. The Final's
   130 is wz's own to take: a Final with no chain has nothing to judge, so its read needs no hook.

## 2. zenoh-pico, line by line

| body | bytes | frame | what it does |
|---|---:|---:|---|
| `_z_uint8_decode` (`codec.c`:64-71) | 38 | 0 | one bounds test, one load |
| `_z_zint64_decode` (`codec.c`:187-200) | 181 | 16 | one byte, then the loop only where bit 7 is set: about 20 instructions and one call for a one-byte value |
| `_z_zsize_decode` (`codec.c`:224-233) | 36 | 16 | the ZInt and one bound |
| `_z_network_message_decode` (`network.c`:630-668) | 320 | 64 | the MID's `switch`, one call |
| `_z_request_decode` (`network.c`:209-238) | 280 | 64 | rid, key, `if Z` the iterator, the body's `switch` |
| `_z_response_decode` (`network.c`:337-365) | 252 | 64 | the same shape |
| `_z_msg_ext_decode_iter` (`ext.c`:226-238) | 120 | 128 | the loop: read one entry, call the site's callback, test Z |
| `_z_msg_ext_decode` (`ext.c`:130-142) | 76 | 32 | header byte, body by its encoding, Z bit |
| `_z_msg_ext_unknown_body_decode` (`ext.c`:106-128) | 51 | | unit, ZInt or ZBuf |
| `_z_request_decode_extensions` (`network.c`:170-208) | 234 | 0 | one `switch` on the full id. QoS, timestamp, target (refused past 2), budget and timeout are written into `msg` fields. The default arm refuses an unknown entry only when its M bit is set |
| `_z_response_decode_extension` (`network.c`:306-335) | 257 | 96 | the same, the responder's body read in place (zid length, zid, eid) |
| `_z_query_decode` (`message.c`:490-510) | 242 | 32 | written where `msg->_body._query` stands |
| `_z_reply_decode` (`message.c`:535-548), `_z_push_body_decode` (`message.c`:337-372) | 172, 268 | 64, 48 | |
| `_z_response_final_decode` (`network.c`:378-386) | 57 | | `_z_msg_ext_skip_non_mandatories` |
| `_z_unicast_process_messages` | 281 | 336 | holds the message being decoded |

The answering side's decode chain is
`process_messages → network_message_decode → request_decode → ext_decode_iter → ext_decode`,
**624 B** of frames. Three things hold in zenoh-pico:

- an entry is read once;
- the site's judgment is the `switch` it writes the fields in;
- no entry is kept anywhere but in the message's field.

## 3. wz, the bodies the structure removes

### 3.1 The walk (SCE runtime, `forge-runtime/src/chain.rs` @ `pub fn walk_chain_with<`)

Each entry's turn runs these steps, as `query-decode.md` section 3 reads them:

1. `reader.mark`, the entry's read, `failed`;
2. the carrier from the table;
3. `admit`, an out-of-line `admit_judged` (chain.rs @ `fn admit_judged(`) that reads the
   identity and its rank among 128 bits and holds the seen-twice bit;
4. `body_step` and `judge_entry_body` for an identity whose body a codec reads;
5. `show_entry` to the hook;
6. `W::advance`, `keep.ended` and `keep.counted` into the view's slot by rank;
7. `RuleScan::after`.

The judgment holds nothing that is not static in the DLL. The rules a session judges by are
`ChainRules::PICO` there (`ext_admit.rs` @ `pub const PICO: Self`). The build turns off
`ext-body-rules`, and a single `reply-ext-chain` value is a constant. Every fact the walk looks
up at run time (the site's known identities, their slots, their body codecs, the mandatory bit)
is a fact of the document, known when the read is generated.

### 3.2 The hook and the second readers (wz)

- `ChainAdmission::show` (`ext_admit/chain.rs` @ `fn show(&mut self, site: ChainSite`) tests
  for a Request's target past 2 on every entry of every chain.
- The responder's and the source info's bodies are read a second time by hand, off the kept
  entry:
  - `reply.rs` @ `pub fn decode_responder_ext_body(`, 154 B;
  - `sample.rs` @ `fn decode_source_info_payload(`, 320 B.

### 3.3 The views on the stack

The generated read keeps each known entry as a `Maybe<ExtEntryView>` slot
(`out/wz-codecs/request.rs` @ `let mut _slots_extensions`). It also keeps the chain as a
`ListView`. It builds a Query's view in a temporary and then copies it
(`3u8 => _out.body = RequestViewVariant::CodecZenohQuery(QueryView::read_with(cursor, _hook)),`).
That copy is the `memcpy` of section 1.

| frame, x86-64 | bytes | zenoh-pico's counterpart | bytes |
|---|---:|---|---:|
| `lend_view<RequestRead>` (holds the Request's view) | 864 | `_z_unicast_process_messages` | 336 |
| `read_request` (the view's read and the Query's temporary) | 1,312 | `_z_request_decode` | 64 |
| `QueryView::read_with` | 496 | `_z_query_decode` | 32 |
| `walk_chain_with<QueryExtensionsWalk, ..>` / `<ExtEntryWalk, ..>` | 352 / 304 | `_z_msg_ext_decode_iter` | 128 |
| `lend_view<ResponseRead>` | 768 | | |
| `read_response` | 576 | `_z_response_decode` | 64 |
| `walk_lent` (the session-2 form, as the measuring lane read it) | 960 | | |

## 4. The structure that replaces it

One read a message, straight. The Request is shown here; every site has the same form:

```text
header = u8; rid = zint; key = wireexpr (a slice of the batch)
if header & Z {
    loop {
        h = u8
        match h & 0x7f {                      // id | encoding | M, the site's known set
            QOS     => msg.qos = zint as u8   // refused past 255, as zenoh-pico refuses it
            TARGET  => msg.target = zint      // refused past 2: the site's arm, no hook
            TIMEOUT => msg.timeout = zint
            _ if h & M => refuse(site, h)     // one cold function for every site
            _ => skip(h)                      // by the encoding: unit, ZInt or ZBuf
        }
        if h & Z == 0 { break }
    }
}
body = the MID's arm, read where msg.body stands
```

- **One read once, straight.** No mark or since, no carrier table, no rank, no slot, no
  `ListView` of the chain. The chain's bytes stay addressable as one slice of the batch, which
  is all a forwarder that re-sends it needs.
- **Known extensions read, the rest skipped.** A known entry's body is read straight into its
  field: the responder's zid and eid, the source info, the timestamp. Nothing reads it again, so
  section 3.2's readers go.
- **Admission in one place.**
  - The static admission becomes the site's arms. This covers the known set, the mandatory bit,
    the target's range (`codec-parity.md` SR16) and the refusal of a second entry of an identity
    the document refuses twice (a bit a known identity, in a register).
  - What a session decides at run time is judged once, after the read, over the fields, by one
    function. Those are C33's rules where `ext-body-rules` is on, and `reply-ext-chain`.
  - Decode holds no per-entry hook.
- **A ZInt of one byte in one test**, before the loop, in the one out-of-line read. This is the shape
  and not a repair: wz's builds do not set `FOR_SIZE`, so the short path (`forge-runtime/src/codec.rs`
  @ `let short = if FOR_SIZE {`) is already in the read that costs 52 Ir a call. What those 52 are is
  not read yet.
- **Borrowed from the received buffer.** The message is scalars and slices of the batch, read
  where the record stands: no slot of a kept entry, no temporary view, no copy. This shrinks the
  frames of section 3.3 and the Ir together.

## 5. Where it lives: the decision this note asks for

The decode is generated: the views, their `read_into_with`, and the walk and admission of the
SCE runtime. Three standing decisions bear on it:

- `codec-parity.md` section 3 makes one generated decoder a message the end state;
- the owner's 2026-12-19 ruling sends the decoder's shape to the SCE session as one request;
- the same week's ruling allows no new core structure beside an old one.

A reader written by hand in wz would sit beside the generated one, which the analyzer's builds
keep. That puts the old path beside the new.

**Proposal.**

1. **Spike S0 first.** It is a branch that does not land. It reads the Request's and the
   Response's chains in the section 4 form, by hand, in `request_read` and `response_read`, for
   the DLL form only. The measuring lane reads its Ir and its frames, and the size lane its four
   images. This is the shape measured before the replacement starts, as the 2026-12-18 rule
   asks.
2. **Then one request to SCE.** For a build that asks it, every chain of a participant's read is
   printed as section 4's straight read of its site. The walker is kept for an observer's read,
   which judges by no set. It extends the hot roots ADRs 0139 and 0140 already print in place,
   from a message's fields to its chains. It answers `query-decode.md` R1, R2 and R3 in one
   shape, and folds `codec-C12` (one walk an entry type).
3. **wz deletes what the pin move frees** (section 7).

The coordinator and the owner decide between this and a hand reader in wz. This note does not
start either before that decision.

## 6. Targets

| cell | zenoh-pico | wz now | target |
|---|---:|---:|---:|
| asking side's decode, Ir | 1,434 | 2,235 | <= 1,300 |
| answering side's decode, Ir | 861 | 1,730 | <= 780 |
| a chain of two entries, Ir | 323 | 787 / 981 | <= 150 |
| a one-byte ZInt, Ir a call | about 29 | 52 | <= 15 |
| answering decode chain's frames, B | 624 | 3,024 (864 + 1,312 + 496 + 352) | <= 400 |
| `lend_view`'s record frame, B | 336 | 1,312 (session-2 form) | <= 256 |
| `walk_lent`'s frame, B (session-2 form) | | 960 | <= 256 |
| the four images | | | <= 0 at completion |

The answering side's read (696 against 451) is `StreamFlow::receive`'s framing and buffer. That is
the read stage of `one-read` (`docs/design/one-read.md`, owner `one-drive-1220`, which deletes
`OnUnit` and `Asked` of that body) and of `RX`. This note names the cell and does not take it.

## 7. Completion table

These are the bodies the finished replacement deletes from the DLL, with their bytes in the
x86-64 library. Their four-image bytes are to be read at S0.

| body | x86-64 B | whose |
|---|---:|---|
| `walk_chain_with<ExtEntryWalk, ChainAdmission, ..>` | 1,128 | SCE runtime, instance |
| `walk_chain_with<QueryExtensionsWalk, ChainAdmission, ..>` | 913 | SCE runtime, instance |
| `ChainAdmit::admit_judged` | 718 | SCE runtime |
| `judge_entry_body<SetBodies>` | 589 | SCE runtime |
| `RuleScan::close`, `after`, `next` | 195 | SCE runtime |
| `ChainAdmit::refuse_body` | 64 | SCE runtime |
| `QueryExtEntryView::read_into` | 980 | generated |
| `ExtEntryView::read_into` | 173 | generated |
| `Judging<AfterKey<QueryExtensionsAfterShm, ..>>` | 57 | generated |
| `ChainAdmission::show`, `admitted` | 181 | wz |
| `decode_source_info_payload` | 320 | wz |
| `decode_responder_ext_body` | 154 | wz |
| **sum** | **5,472** | |

`ChainAdmission::refuse` (43 B) is step `C9-fin-c`'s and is not counted here. The sum leaves out the chain tables (anonymous read-only data, not attributable by `nm`). The
straight reads added in their place are S0's to measure: zenoh-pico's per-site switches are
234 to 314 B each, and its shared entry read is 247 B. The views' own reads
(`QueryView::read_with` 817, `ReplyView` 698, `MsgPutView` 1,597, `read_request` 1,295,
`read_response` 2,042) shrink rather than go, by an amount S0 measures.

## 8. Steps

| step | what | lands | judged on |
|---|---|---|---|
| S0 | spike: the Request's and the Response's chains straight, by hand | no | Ir, frames, four images, read by the measuring and size lanes |
| S1 | the request to SCE, section 5 point 2 | the SCE session's | |
| S2 | the pin move and regeneration | the pin's lane | the generated reads |
| S3 | delete the hook from the lent reads and the second readers (section 7, wz rows) | yes | section 6 |
| S4 | the views read in place on the batch, the frames of section 3.3 | yes, with S2 | section 6, frames |
| S5 | `ScoutingExtRule::ReadPast` behind `scouting-ext-read-past`, a Scout's and a Hello's read the document's set as a type (row `DEC-scout`) | yes | the four images |

### 8.0 S0, measured, and what S1 must finish

S0 (spike 59f6684b516 over 76754640715, measured by the measuring lane) bought a get 6.8% fewer
instructions and grew every image; RAM did not move:

| image | delta B |
|---|---:|
| nostd | +1,228 (text +1,072, rodata +156) |
| pdef | +2,504 |
| api | +2,504 |
| ship | +2,456 |

The cause is two decode bodies side by side: the straight reads were added (Request +2,059,
Response +2,739) and the old `read_request` (-994) and `read_response` (-1,626) were not all
deleted. The spike does not land and its branch is abandoned on the record.

S1 is complete when SCE's straight read replaces the walker's body at the site, no old
`read_request` / `read_response` body is left beside it, and each of the four images is at or
below its base.

Where the build says which reads are straight. The hot roots are one constant,
`HOT_DECODE_CODECS` in `xtask/src/main.rs` (now the frame header, the Frame and the Push), handed
by `regen_codecs` to `xtask/src/forge.rs` as `InlineDecode::Codecs` beside `ColdCodecs::Smaller`.
The Request and the Response are not hot today: no hot body reads them, the session reads each by
its own reader (`network_message/request_read.rs` @ `read_request_view`, `response_read.rs` @
`read_response_view`). Making them hot is adding `"request", "response"` to that constant, which
also changes the form of every codec their bodies read (query, reply, err, the Put and the Del, the
wire expression, the extension entry, the timestamp and the responder extensions), so the image
is measured twice: that line alone on the current pin, and that line with SCE's straight read.

Which sets a participant's read judges by. Every network message is read through one door,
`ChainAdmission::judged` (`ext_admit/chain.rs`) into `wz_codecs::read_judged_by`, by the set
`admission_set` chooses. A build without the session core's `ext-body-rules` (the core default
of the pico library: its default features do not name it and it takes `wz-capi-coop` without
defaults) has one value of `Added`, so `adds_body_rules` is a constant `false` and every
network message is judged by `AdmissionSet::DOCUMENT`; the policy cannot turn it on there. A
build that carries the rules (the package's release behaviours) chooses by a policy read at run
time, so the same read there is judged by a set the type cannot know. The declaration is one
build constant on that feature: the document's set, a straight read with no walker, without it;
the walker, with it. A Scout's and a Hello's read differs by `ScoutingExtRule` as well, which only
`scouting-ext-read-past` can make anything but `Refuse`; neither is a hot read.

Where the outer walker is still reached. Every read of the Request or the Response by an observer
(`wz_codecs::Observer`, `SceCursor::observing`) is under `cfg(test)`: `request_read.rs` and
`response_read.rs` (`through_the_codec`), `request_build.rs`, `response_build.rs`,
`network_message.rs`, `query/in_place.rs`, `reply/in_place.rs`, `pubsub.rs`. The observer
reads outside tests are the handshake's and scouting's (`inbound.rs` @ `parse_init`,
`parse_open`, `parse_close`, `decode_keep_alive`, `decode_join_message`, `decode_oam`;
`scouting_message.rs` @ `parse_scouting_consuming`; `scout_initiator.rs` @
`classify_ignored_scout_rx`), none of them a hot codec's, so in the core default the walker is
linked for those reads alone and S1's completion is judged on the network message reads.

### 8.1 S4, the borrowed view

S4 is wz's step after the pin (S2). The generated read then fills each kept slot with its entry's
body, read once (S1, and R3 of the SCE requests). S4 makes the consumers read those bodies and
deletes wz's second readers. The figures are d9's S0 measurement (spike `59f6684b516` against
`76754640715`, a get of 8 B over TCP, self Ir an op).

What each kept entry is now, who reads it again, and what replaces it:

| site, id | kept now | read again by (wz) | kept after R3 | S4 reads | wz body S4 deletes |
|---|---|---|---|---|---|
| Request `0x21` qos | `Maybe<ExtEntryView>` | `query/in_place.rs` @ `fn read_envelope_extensions(`: `ext.zint()`, `qos_of_raw` | the ZInt | the value | none (inlined) |
| Request `0x24` target (M) | `Maybe<ExtEntryView>` | the same function, `target_of_raw` | the ZInt, refused past 2 in the read (S1) | the value | `ChainAdmission::show`'s test (S3) |
| Request `0x47` ts_stack | `Maybe<ExtEntryView>` | `network_message.rs` @ `pub(crate) fn ts_stack(self)`: `is_some()` | the ZBuf's bytes | the slice | nothing: a test of presence stays |
| Query `0x41` source_info | `Maybe<QueryExtEntryView>` | `sample.rs` @ `pub fn extract_source_info_in<`, then `decode_source_info_payload` (320 B) | `SourceInfoView` | zid, eid, sn | the lent call of the 320 B body |
| Query `0x43` value, `0x45` attachment | `Maybe<QueryExtEntryView>` | `decode_query_value_ext_parts_in`, `decode_attachment_ext_in` | unchanged: no body codec is named | | none |
| Response `0x21` qos | `Maybe<ExtEntryView>` | `reply/in_place.rs`: `extract_qos_in(view.qos.as_option())` | the ZInt | the value | none (inlined) |
| Response `0x43` responder | `Maybe<ExtEntryView>` | `reply/in_place.rs`: `response_responder`, `last_by_eid_in`, `plain_zbuf_in`, `decode_responder_ext_body` (154 B, 40 Ir a get) | `ResponderExtView` | zid, eid | the lent call of the 154 B body and `response_responder`'s lent instance |
| Response `0x47` ts_stack | `Maybe<ExtEntryView>` | `is_some()` | the ZBuf's bytes | the slice | nothing |
| Put/Del `0x41` source_info | `Maybe<ExtEntryView>` | `reply/in_place.rs` @ `fn kept_source_info(`, then the 320 B body | `SourceInfoView` | zid, eid, sn | the lent call |

- **The body goes when its last caller in the DLL goes.** `decode_responder_ext_body` and
  `decode_source_info_payload` have a second caller, the owned decode (`reply.rs` @
  `responder: response_responder(extensions)`, `sample.rs` @ `pub fn extract_source_info(`). S4
  reads `nm` of the DLL after the lent callers go. Where the owned caller is still linked, it
  reads the same generated body read that R3 prints, so one reader stays: the generated one.
- **A slot holds a body, not an entry.** A `Maybe<ExtEntryView>` is `repr(C)`: a tag, the
  header and an arm that holds a ZBuf (a length and a slice), each padded to 8. That is at least
  48 B a slot on x86-64. The body after R3 is a ZInt (8 B and a tag) or a slice (16 B), a
  `ResponderExtView` is a zid slice and an eid, and a `SourceInfoView` adds sn. A Request keeps
  three slots and its Query three more. A Response keeps three slots and its Put or Del two.
  S4 adds a test that holds `size_of::<RequestRead>()` and `size_of::<ResponseRead>()` to
  what S4 measures. It turns red when a slot of a whole entry comes back.
- **No slot is filled by rank.** Section 3.1's step 6 (`W::advance`, `keep.ended`,
  `keep.counted`) goes with S1: the straight read writes an entry's body where its slot stands,
  and a repeated identity overwrites it, so the last one stays, as the generated read keeps it.
- **The Query is read where it stands.** R2 (views read in place) deletes the temporary
  `QueryView` and its copy, `memcpy` 154 Ir on the answering side (section 1).

The order of the walk:

| step | whose | removes, asking side Ir | removes, answering side Ir | frames |
|---|---|---:|---:|---|
| a short ZInt answered in place | SCE | no figure: its cause was misread (section 4) | no figure | none |
| R1 or S1, the straight read | SCE | measured by S0: -528 (2,087 to 1,559) | measured by S0: -446 (1,477 to 1,031) | S0 grew them +232 / +200; S1 prints the read in the view's body, no frame over `read_frame` |
| R2, views read in place | SCE | | the Query's copy: -154 | the temporary `QueryView` leaves `read_request`'s frame |
| R3, a keep slot holds the body view | SCE | the second read, `decode_responder_ext_body`: -40; the ZBuf read (`ExtZbufIn::read_into` 32) becomes the body's (`EntityGlobalIdIn::read_into`, 31 in arm B): about 0 | none: a ZInt is read once either way | the slots of the first table |
| S2, the pin and regeneration | the pin's lane | | | |
| S3, the hook and `show` out of the lent reads | wz | the per-entry call | the per-entry call | |
| S4, the consumers read the bodies | wz | the second reads of the table above | | `lend_view`'s record frame to at most 256 B |
| **sum after S0** | | **-40 of the gap of 259, 1,559 to 1,300** | **-154 of the gap of 251, 1,031 to 780** | |

These steps alone do not reach the targets. Section 8.2 counts the rest against zenoh-pico. Every
row is read again at S4 by the measuring lane, on the same get and the same arms.

### 8.2 The two cells, step by step, and whose each is

The cells as counted at `101af0bce23` (`get.md` 10.8): asking 2,234 against 1,434, answering 1,824
against 861. S0's figures and the Query's copy were counted on older trees, so the sums below are a
plan's arithmetic and not a result. A target is section 1.1's.

| step | whose | asking | answering | how it is known |
|---|---|---:|---:|---|
| the straight read of a chain | SCE | -528 | -446 | measured on the spike S0 |
| the Query read where it stands | SCE | | -154 | the copy's own count, older tree |
| the responder's second read | wz, after the pin | -40 | | counted, older tree |
| the record's place and hand: a Final read without a hook, a network read that carries no handshake facts | wz | -98 | not read | target |
| the Response's own fields | SCE | -62 | | target |
| the key | SCE | -44 | not read | target |
| the Reply | SCE | -27 | | target |
| the Put and its payload | SCE, and wz's `PublicationBody::lent` (38) | -80 | | target |
| **left** | | **about 1,355** | **about 1,224** | |
| zenoh-pico | | 1,434 | 861 | |

- **Asking, the targets reach under zenoh-pico only all together**: with the straight read and the
  second read alone the cell stands at about 1,666, 232 over.
- **Answering, about 363 has no step yet.** wz's own bodies there are `read_request` (314, the
  generated read inlined in it) and `lend_view` (113); `query-decode.md` puts at most 101 of the first
  on wz, so at most 214 is wz's and 149 stays unnamed after it. It is to be counted line by line from
  the compiled bodies.

**Where a get stands against zenoh-pico, function by function.** Counted at `8973c7d13ee` (opcount,
host-peer-admin, tcp, 8 B, zenoh-pico 1.10.2, 800 gets by difference): asking 11,128.5 against
10,555.2, answering 9,526.9 against 8,961.6. A get loses on both sides, by 573 and by 565. Each stage
lists at most the fourteen bodies the count names, each its own lines, so a list may fall short of its
stage's total.

Asking:

| stage | zenoh-pico | wz | over | zenoh-pico's bodies | wz's bodies |
|---|---:|---:|---:|---|---|
| entry | 258 | 459 | +201 | `z_get_with_parameters_substr` 90, `z_get` 43, `_z_strstr` 32, `_z_bstrstr` 30, `z_get_options_default` 21, `_z_parameters_has_anyke` 18 | `get_on_session` 225, `write_defaults` 71, `stated_by` 46, `z_get` 36, `write_query` 18, `c_str_len` 17, `from_parameter_bytes_in` 16, `issue` 13 |
| register | 1,031 | 972 | -59 | `_z_unsafe_register_pending_query` 461, `_z_query` 440, `_z_n_msg_make_query` 60 | `issue_order` 930, `faces_reached` 42 |
| request | 1,971 | 1,823 | -148 | `_z_wbuf_write_bytes` 435, `_z_transport_tx_send_n_msg` 200, `_z_send_n_msg` 150 | `RequestWriter::write_wire` 260, `encode_zint_out` 182, `dispatch_network_message_in` 150 |
| wait | 677 | 696 | +19 | `_zp_unicast_read_task_fn` 255, `_z_socket_wait_readable` 126, `select` 124 | `seat_wait` 318, `poll_on` 139, `wait_rows` 91, `monotonic_ns` 63, `poll` 57 |
| executor | 173 | 391 | +218 | `_z_executor_spin` 70, `_z_executor_get_next_fut` 63, `_z_executor_get_status` 21, `_z_background_executor_inner_run_forever` 19 | `Session::pump` 214, `Session::row_turn` 177 |
| read | 1,235 | 1,379 | +144 | `_z_unicast_handle_frame` 208, `__z_iosli_init` 201, `_z_zbuf_make` 141, `_z_unicast_process_messages` 118, `_z_unicast_update_rx_buffer` 72, `recv` 64 | `StreamFlow::receive` 827, `walk_lent` 218, `walk_read` 117, `take_held` 110, `recv` 64, `holds_input` 30, `waits_for_buffer` 13 |
| **decode** | 1,434 | 2,236 | **+802** | section 1.1 | section 1.1 |
| reply | 1,299 | 1,200 | -99 | `_z_trigger_query_reply_partial_inner` 385, `_z_sample_move` 239, `_z_declared_keyexpr_move` 178 | `admit_to` 315, `hand_reply` 305, `call_pinned` 240 |
| final | 1,637 | 1,123 | -514 | `_z_trigger_query_reply_final` 518, `_z_default_deleter` 403, `_z_sample_clear` 366 | `take_get` 288, `settle_leg` 197, `retire_marked` 192 |
| no stage | 2 | 12 | +10 | | |

The probe's own 839 and 838 are left out.

Answering:

| stage | zenoh-pico | wz | over | zenoh-pico's bodies | wz's bodies |
|---|---:|---:|---:|---|---|
| send and reply-encode, one work (`get.md` 10.8) | 3,359 | 2,791 | -568 | `_z_wbuf_write_bytes` 795, `_z_transport_tx_send_n_msg` 399, `_z_send_n_msg` 254 | `dispatch_network_message_in` 300, `encode_zint_out` 272, `commit_record` 254 |
| wait | 632 | 806 | +174 | `_zp_unicast_read_task_fn` 233, `_z_socket_wait_readable` 126, `select` 124 | `seat_wait` 410, `poll_on` 171, `wait_rows` 109, `poll` 57, `monotonic_ns` 42 |
| executor | 169 | 418 | +249 | `_z_executor_spin` 70, `_z_executor_get_next_fut` 61, `_z_executor_get_status` 21 | `Session::pump` 241, `Session::row_turn` 177 |
| read | 451 | 789 | +338 | `_z_unicast_handle_frame` 104, `recv` 64, `_z_unicast_process_messages` 59, `_z_iosli_to_bytes` 44 | `StreamFlow::receive` 488, `walk_read` 97, `recv` 64, `take_held` 55, `lend_left_request` 52, `holds_input` 20 |
| **decode** | 861 | 1,827 | **+966** | below | below |
| trigger | 3,458 | 2,740 | -718 | `_z_trigger_queryables` 1,293, `_z_queryable_cache_data_clear` 371, `z_bytes_drop` 232 | `write_at_query_place` 382, `pin_request` 344, `send_reply` 230 |
| no stage | 1 | 125 | +125 | | `frame_head_in_place` 77, `take_row_erased` 16, a drop of `Owed` 12 |

- **The decode alone is more than either side's whole excess.** Taken to zenoh-pico's own count and
  nothing else moved, a get would stand 229 under asking and 401 under answering.
- **The rest that is over is the shell of a step**: wait, executor and read are 381 over asking and 761
  answering. They belong to the receive lane, and this note takes no step in them; its own are in
  the bodies under `Session::row_turn` that turn bytes into fields.
- `frame_head_in_place` (77) reads the frame's header and is named by no stage; zenoh-pico's
  `_z_frame_decode` and `_z_transport_message_decode` (53 together) are counted in its read.

The answering side's decode, part by part, as section 1.1 reads the asking side's:

| part | zenoh-pico | Ir | wz | Ir | wz less zenoh-pico |
|---|---|---:|---|---:|---:|
| the message's kind, its record's place, its hand | `_z_network_message_decode` | 82 | `lend_view` 116, `lent_projection` 47, `end_frame` 26 | 189 | +107 |
| the Request's own fields | `_z_request_decode` | 66 | `read_request` | 314 | +248 |
| the key | `_z_wireexpr_decode` 44, `_z_string_decode` 29 | 73 | `WireexprView::read_into` | 119 | +46 |
| the Request's chain, two entries | `_z_msg_ext_decode_iter` 66, `_z_msg_ext_decode` 56, `_z_request_decode_extensions` 33, `_z_msg_ext_unknown_body_decode` 12 | 167 | `walk_chain_with` 309, `admit_judged` 206, `judge_entry_body` 86, `ExtEntryView::read_into` 62, `ChainAdmission::show` 34 | 697 | **+530** |
| the Query | `_z_query_decode` | 26 | the two `read_with`, 108 and 54 | 162 | +136 |
| the ZInts and the single bytes | `_z_zint64_decode` 240, `_z_uint8_decode` 140, `_z_zsize_decode` 39, `_z_zint16_decode` 15, `_z_uint8_decode_as_ref` 9 | 443 | `SceReader::read_vle_inner` 125, `SceCursor::read_vle_inner` 111 | 236 | **-207** |
| bodies the count does not name | | 4 | | 110 | +106 |
| **sum** | | **861** | | **1,827** | **+966** |

The Query's copy (`memcpy`, 154 on an older tree) is not among the bodies this count names, so the
-154 above is not to be taken from 1,827 before the step has read where it is counted now.

**The request to SCE (S1) and its answer.** The pin `d92d927eb41` holds nothing that answers the
walk. The request asks for the straight read and names four costs beside it: the Put's shared-memory
group built twice, the key's arm, the body's tag read twice, the frame's open and close. The answer
of 2026-12-23, relayed and not landed there yet:

- the straight read answers the chain, and moving the pin is not enough: a read names its admission as
  a type, `cursor.read_frame_by(ByDocument, &mut hook, ..)`;
- a codec not named hot shares one body out of line, so a read need not be hot to be straight;
- one read left on `BySet` links both walkers. So wz moves every read of an image to `ByDocument` in
  one step, and the images are judged on that form alone;
- the Declare's own read and the frame's open and close come after it.

This lane owns the move once the pin stands, and the declare-receive lane hands it the list of its
own reads.

**What the move needs in wz**, as the branch `dec-r4-1223` tried it (it did not compile, and is not
kept): one alias for the admission of a network read in `ext_admit/chain.rs`, `ByDocument` in a build
without `ext-body-rules` and `BySet` in one with it; `ChainAdmission` reading by it in place of
`judged` and `decode_with`; and its callers in `inbound.rs`, `join_decode.rs` and
`network_message/` (`pull.rs`, `push_read.rs`, `request_read.rs`, `response_read.rs`). It also named
`"request", "response"` hot in `xtask/src/main.rs`, which the answer above makes unnecessary: on the
present pin that line alone saves 7.0 Ir asking and 17.1 answering and grows the images by 864 to
1,252 B.

**Which bodies are whose.** The decode's steps are taken in the bodies that turn bytes into fields:
the implementations of `LentView::lend`, `lend_where_read`, `read_request`, `read_response`,
`read_push`, `ChainAdmission`, the generated reads and the second readers of an extension
(`decode_responder_ext_body`, `decode_source_info_payload`). The walk of a batch and the hand of a
record (`receive`, `walk_lent`, `hand_records`, `lend_next`, `lend_request`, `hand_over`) belong to the
receive lane, and `lend_view` is split between the two: its decode here, its hand there.

## 9. What this note does not claim

- No image's bytes: none were read for this note.
- No zenoh-pico Ir beyond the relayed stage figures and `query-decode.md`'s.
- Which lines make up `walk_lent`'s 960 B in the session-2 form. The x86-64 form's
  `walk_lent` is 192 B.
- That the straight read is smaller in bytes than the walk. S0 measures it.
