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
- **A ZInt of one byte in one test.** `SceCursor::read_vle_inner` drops its short path where the
  build asks for size (`FOR_SIZE`, `forge-runtime/src/codec.rs` @ `let short = if FOR_SIZE {`),
  so every one-byte ZInt runs the whole loop, 52 Ir. A test of bit 7 on the first byte, before
  the loop, costs one compare and one branch, once, in the one out-of-line read.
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

## 9. What this note does not claim

- No image's bytes: none were read for this note.
- No zenoh-pico Ir beyond the relayed stage figures and `query-decode.md`'s.
- Which lines make up `walk_lent`'s 960 B in the session-2 form. The x86-64 form's
  `walk_lent` is 192 B.
- That the straight read is smaller in bytes than the walk. S0 measures it.
