# Decoding one query, by instructions

Status: design, 2026-12-21, lane `fold-codec`, read at `41c1b4726e` (SCE `49224fe337`, the old pin).
Documentation only. `query-speed.md` section 5 leaves the decode to this note; `codec-parity.md` owns the
same bodies by bytes and the requests to SCE. The new pin is branch `body-once-1220` (`a1a4da3126`, SCE
`1395a394d50`).

## 0. Where the figures come from

The run of `query-speed.md` section 0: `scripts/pico-compare.sh opcount`, package form, commit
`fa4a429671`. A body's figure is its inclusive count for one query. A figure written "by subtraction" is
a body's count less those of the bodies it calls. Bytes are the symbols of the api image at `e928eddb7c`.
A row that says **not measured** has no count and none is guessed.

One correction to `query-speed.md`: its +288 on the asking side sets zenoh-pico's Response and Final
(1,326) against wz's Response alone (1,614). The run's own stage table, which sorts every function by the
work it does, reads the asking side's decode as 1,434 against 2,017, **+583**. The sum of that note's stages
is unmoved: the Final's read was counted in another stage.

## 1. The two questions

**Is the chain walk entered when there is no extension? No.** The generated read enters it on the header's
Z bit alone (`out/wz-codecs/request.rs` @ `if (header & 0x80u8) != 0 {`), for the Request's chain, its
Query's and the Response's, as zenoh-pico does
(`vendor/zenoh-pico/src/protocol/codec/network.c` @ `_z_msg_ext_decode_iter(zbf, _z_request_decode_extensions, msg)`).
The counted Request has two entries, the QoS and the timeout; the counted Response two, the QoS and the
responder. Both libraries write the same ones.

**Are the same bytes walked twice? Not in the counted Request; in the Response, one body.** An entry whose
identity names a codec for its body is read three times over:

1. the entry's read takes the length and the bytes (`ExtZbufView`);
2. the judgment reads the body by its codec, its length once more among it, and drops the view
   (`vendor/sce/backends/rust/forge-runtime/src/chain.rs` @ `let _ = W::read(reader, &[]);`);
3. the reader of the message reads the body again by hand, off the entry the view kept (section 4).

zenoh-pico takes the length and the bytes once and reads the body once, into the message's field. Four
identities name such a codec: the timestamp, the source info, the responder and an undeclaration's key.
The QoS, the target and the timeout name none, so a get's Request has no second read. **The +578 on the
answering side has no double read in it.**

## 2. The Request, side by side

| what | zenoh-pico | Ir | wz | Ir | difference | whose |
|---|---|---:|---|---:|---:|---|
| the key | `_z_wireexpr_decode` | 185 | `WireexprView::read_into`, 147 of it | 151 | -34 | generated |
| read two entries | `_z_msg_ext_decode` | 202 | `ExtEntryView::read_into` | 116 | -86 | generated |
| judge them, act on them | `_z_request_decode_extensions` | 33 | `ChainAdmit::admit` | 282 | +249 | SCE runtime |
| the walk's loop, by subtraction | `_z_msg_ext_decode_iter` | 88 | `walk_chain_with`, with `RuleScan`, `Kept::keep` | 266 | +178 | SCE runtime |
| show them to the hook | none | 0 | `ChainAdmission::show` | 34 | +34 | wz |
| the Query | `_z_query_decode` | 36 | `QueryView::read_with` 136, and 84 of its lines in its caller | 220 | +184 | generated |
| the header, the request id, the rest | `_z_request_decode`, `_z_network_message_decode` | 248 | `RequestView::read_into_with`, its `read_vle_u32` 98 | 200 | -48 | generated |
| the call and its verdict, by subtraction | none | 0 | `read_request`, `read_request_view`, `judged` | 101 | +101 | wz |
| **sum** | | 792 | | 1,370 | **+578** | |

`show` is counted on the asking side, which has two entries as well. Reading the bytes is cheaper than
zenoh-pico's already. The excess is what is done around them.

## 3. The five largest, line by line

**1. `<ChainAdmit>::admit`, +249, SCE runtime, 1,695 B.** 141 instructions an entry.
zenoh-pico's whole judgment is the `switch` on the entry's id and, for an id it does not name, one test of
the mandatory bit (`vendor/zenoh-pico/src/protocol/codec/network.c` @
`z_result_t _z_request_decode_extensions(_z_msg_ext_t *extension, void *ctx) {`). wz asks, in this order:

- whether the reader failed, and for the set it carries (`reader.admission()`);
- `judge`: the reserved encoding, where the set refuses it; the identity, the carrier under its mask;
- `find`: the word and the bit of the identity among 128, and its rank, one or two `count_ones`;
- whether the rank was seen, and the note of it; whether the build left the identity out;
- `read_body`: the set's own table of bodies by site and identity (`AdmissionSet::body_of`), then the
  rules' table by identity. An identity with no codec for its body goes through both and returns;
- the answer, `EntryAdmitted`, through a `Result` that names the refusal.

Two parts of it have no counterpart in zenoh-pico: the rank, which the keep needs, and the two searches for a
body's codec, which an identity without one need not enter.

**2. `QueryView::read_into_with`, +184, generated.** Its body is one line
(`out/wz-codecs/query.rs` @ `*_out = Self::read_with(cursor, _hook);`): the view is built in a temporary, its
three kept-entry slots among it, and copied into the message. Its caller has by then installed
`QueryView::default()` in the same place (`out/wz-codecs/request.rs` @
`_out.body = RequestViewVariant::CodecZenohQuery(QueryView::default());`). So the slots of a bare Query are
written three times: the default, the temporary's, the copy. zenoh-pico writes `msg->_body._query` where it
stands. `RequestView`, `ReplyView` and `MsgPutView` are read in place; a view that holds no body is not, by
the rule that it is "a value of a few words", which a view with kept slots is no longer.

**3. The loop of `walk_chain_with`, +178, SCE runtime, 818 B.** 133 instructions an entry over the read, the
judgment and the show. Each turn: `reader.mark`, the entry by value, `entry.carrier` (a range of the table),
`reader.since`, the judgment, `show_entry` (which asks `failed` and takes `since` again), `failed`,
`ChainScanned::counted`, the judge where there is one, `W::advance`, `Kept::keep` (the kind's table, the first of
its kind, the slot's table, the move of the entry) and `RuleScan::after` (the end's form, the depth, the flag
range). zenoh-pico's turn reads the entry, calls the callback and tests the Z bit. The timeout is kept in no
slot, so its turn through `keep` writes nothing.

**4. `read_request` and what it wraps, +101, wz.** `ChainAdmission::new`, the choice of the set, the read's
`Result` and `admitted`; and the record's bytes
(`crates/wz-session-core/src/network_message.rs` @ `request.wire = record.get(..read).unwrap_or_default();`),
which only a build that parks Requests reads (`wz_owes_answers` of `wz-capi-coop`). The counted form writes
in place and parks none. How the 101 divide is **not measured**.

**5. `<ChainAdmission>::show`, +34, wz, 88 B.** One test, of a Request's target past 2
(`crates/wz-session-core/src/ext_admit/chain.rs` @ `is_some_and(|target| target > 2)`), asked of every entry of
every chain. It goes when the document can state the range (request SR16 of `codec-parity.md`). A build with
no rule of its own (`ext-body-rules` off) calls `show` for this test and for one more duty, the patch level an
Init's chain announces (`ChainAnswers::note_shown`), which is asked of a Request's entries too and answers
nothing there. The second could be a `keep` in `transport_init.scxml`; the first has no other place that
refuses a bad target followed by a good one, which zenoh-pico refuses. So no body of wz's part goes today.

**wz's own part is at most 135 of the 578.** The other 611 of the bodies above zenoh-pico's are SCE's: 427 the
runtime's, 184 the generated view's. The reads below zenoh-pico's give 168 back.

## 4. The four bodies read twice

The new pin reads a body once in the walk, as the old one does, and hands the view to `BodyHook::body`
instead of dropping it. Our four impls are empty, so the view is dropped there and read again here:

| body | first read, old pin | second read | second read, Ir | bytes of the second read |
|---|---:|---|---:|---:|
| responder `0x43` | 133 a reply (`read_body<ResponderExtWalk>`) | `crates/wz-session-core/src/reply.rs` @ `pub fn decode_responder_ext_body(`, called once a reply from `crates/wz-session-core/src/reply/in_place.rs` @ `responder: super::response_responder(view.responder.as_option()),` | 40 of its own, and one VLE read, not told apart in the count | 154 |
| source info `0x41` | not in a counted operation | `crates/wz-session-core/src/sample.rs` @ `fn decode_source_info_payload(`, from `pubsub/in_place.rs`, `query/in_place.rs` and `reply/in_place.rs` | not measured | 320 |
| key of an undeclaration `0x5f` | 120 an operation of `declare-recv` | `crates/wz-session-core/src/declare_ext_keyexpr.rs` @ `fn parse_ext_keyexpr_body(`, from `declare/liveliness_subscriber.rs`, and from `judged.rs` in a build with filters | 0 for an id the table holds: read only for one it does not | inlined, not measured |
| timestamp `0x42` of a network message | not in a counted operation | none: no reader asks for it | 0 | 0 |

**What filling the hooks gives.** Asking: the responder's second read, 40 and a VLE read, of the +123 the new
pin costs. Answering: **nothing**. A get's Request carries none of the four bodies, so no hook of them is
called and the new pin's +196 is all the walk's own. Nor do the declarations received (+88) gain: an
undeclaration's key is read by the judgment and, for an id the table holds, by no one after. The new pin's
speed is SCE's to give back; the hooks give bytes, at most the 474 of the two bodies above less what the
hooks take.

**Where `body()` could put the view.** No place we hold now takes it:

- `ChainAdmission` holds the rules, the refusal and, for a handshake, its answers. None is of a Response.
- A `Kept` slot is a `Maybe<ExtEntryView>`: it holds the entry, not its body's view, and is the scan's, which
  moves the entry there after the hook returned.

So it takes a field: in `ChainAdmission`, moved to the message after the read, or a reference there to a field
of the message. With it the document drops `keep="responder"` (and `source_info`, `wire_expr`) and the slot goes.
That is zenoh-pico's form: `msg->_ext_responder` is the only place the body is ever written. The last entry of
a repeated identity wins in both, since each call writes over the last.

**The better place is the slot itself.** An identity that has both `keep` and `body` in its document could keep
the view of its body in its slot: the walk has just read it. Then no hook, no field and no `BodyHook` impl is
needed, the second readers read fields, and a build's observer is the one case left to state, for an observer's
read judges no chain and reads no body. This is a request to SCE (section 5, R3), and no step of ours comes
before its answer.

## 5. What goes to SCE

Names and shapes, to be set beside the size request on the chain walk that is open already:

| | body | shape | counted |
|---|---|---|---:|
| R1 | `<ChainAdmit>::admit` (its `judge`, `find`, `rank`, `read_body` inlined) | one function for every chain; an entry known, first of its identity and with no body codec takes the whole path of the hardest one | 282 for two entries |
| R1 | `walk_chain_with<ExtEntryWalk, ChainAdmission, &ChainAdmit, 0>` (its `RuleScan::next`, `after`, `close`, `ChainScanned::counted`, `Kept::keep`, `show_entry` inlined) | `since` and `failed` asked twice an entry; the table's end, depth and flag read each turn; `keep` entered for a rank with no slot | 266 for two entries |
| R2 | `QueryView::read_into_with`, and every view that holds no body but keeps entries | `*_out = Self::read_with(..)` after the caller installed the arm's default: three writes of each slot | 220 against 36 |
| R3 | the `keep` of an identity with a `body` | the slot holds the body's view instead of the entry | removes the second reads of section 4 |

R1 is the open size request's body: that one asks for its bytes, this for its path. R2 and R3 are in no
request of `codec-parity.md` section 6. SR17 is near R3: it asks other backends for the entries a view keeps.

## 6. Steps

| step | pin | deletes | instructions | bytes |
|---|---|---|---|---|
| none of ours | old | our part is at most 135 in five small bodies, none a structure | | |
| QD-1 | new, with R3 | `decode_responder_ext_body`, `decode_source_info_payload`, the lent callers of `parse_ext_keyexpr_body`, the four `BodyHook` impls | asking: 40 and a VLE read; answering: 0 | 474 less the field reads that replace them, to be probed |
| QD-1 without R3 | new | the same two bodies and the three `keep` of the documents, for one field each in `ChainAdmission` | the same | less than QD-1 by the fields' moves, to be probed |
| QD-2 | after SR16 | `ChainAdmission::show` from the lent reads | 34 a message of two entries | 88 |
| R1, R2 | SCE's | the judgment's and the loop's extra path; the view's copy | up to 427 and 184 | SCE's to measure |

One step is possible on the old pin and is **not proposed**: drop `body="codec_zenoh_responder_ext"` from
`response.scxml` and let the hook read and refuse the body by hand. It takes the judgment's 133 off the
asking side. It also moves a rule out of the document into our hook, the way back from step C9a of
`codec-parity.md`, and the new pin undoes it.

**The answer to the decode's gap is R1 and R2.** With both at zenoh-pico's figures the Request reads in 759
against 792. Nothing in this repository's own bodies does more than a quarter of that.
