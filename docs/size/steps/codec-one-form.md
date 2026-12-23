# One form a message: the writer reads the record, the reader hands the record, a reply is a publication

The codec area of the API twin is 60,004 B against the reference's 36,707 (+23,297), by the job
reading of `docs/size/win-design/win-wire.md` section 6 (explain of 2026-12-15, crates at
`2046ddc676`). That note found the owned steps (AX-2b, the layout sink and heads, C6, C8, C9)
covering -6,800 to -14,000 B, and left two structures and the shortfall to their owners. This note
designs those two structures and a third the get's lane reported, registers them as steps, and sums
what the steps cover. Figures with a body name are the explain's, by body, every owner's lines summed;
an estimate is an estimate until its tip is measured. **L**: read at main; **R**: the structure.

## 1. What each form costs today

| form | bodies (api, B) | what the bytes do |
|---|---|---|
| a writer's parts tree | `RequestWriter::write_layout` 4,348, `ResponseWriter::write_layout` 1,708, `lay_push` 1,741, `LentDeclaration::lay` 1,631: 9,428 | each describes its message in the codec's `*Parts` (key, envelope, chain slots, body, body chain) and hands them to the generated entry (`RequestWire::encode_codec_zenoh_query`, `lent_request.rs` `fn write_layout`) |
| a reader a kind | `pull::lend_view` a kind: Declare 3,274, Interest 1,019, OAM 836, ResponseFinal 526, Response 335, Request 304, Push 268: 6,562 | each wraps the codec's view in a `LentView` (its `read_*`, the namespace's `admit`, a group's `scope`, `walked`) and hands it as a `RecordView` arm, which every consumer matches again (`InPlaceRecord::kind`, `push`, `request_read`, `response`, `driver_loop.rs`) |
| a reply's body read apart | `reply::in_place` 1,108 (R2), engine `hand_reply` 1,698 | `lent_reply_body`, `kept_attachment`, `kept_source_info`, `lent_timestamp`, `encoding_parts` read a Reply's Put or Del, the same `MsgPutView` and `MsgDelView` the Push's delivery reads by `pubsub::in_place::lent_body` over `Publication` |

The reference states each message once: one encoder and one decoder a message, a decoded message one
`_z_network_message_t` its receivers read. **L**.

## 2. W1: the writer reads the session's record, with no parts tree

**Cause.** SCE's writer of a codec takes the codec's source (`{Codec}Source`, `{Codec}EnvelopeSource`,
SCE ADR 0171 decision 1); a codec that lowers its source to its parts (`write_parts_in`) lowers it there,
so its wire stays one function (ADR 0171 decision 2). wz presents no source of its own: each writer
builds the parts tree by hand from the session's borrowed record (`GetParts`, `ReplyParts`, the Push's
parts, `LentDeclaration`), with placeholder entries in fixed slot arrays for the chains
(`EntrySlots`, `unused_entry`, `plain_entry`), and the generated writer then reads the tree. The record
is described twice: once as the session's, once as the codec's parts.

**R.** The session's record is the codec's source. `GetParts` implements the Request's envelope source
and the Query's source; `ReplyParts` the Response's and the Reply's; the Push's parts and
`LentDeclaration` theirs. Each accessor reads the record's field where it lies (the key's id and
suffix, the rid, the QoS, target and timeout as the entries they are, the value, the source info, the
attachment). A chain is a source of entries by identity (SCE ADR 0199: a chain's parts are placed by
identity), so a sender states the identities it holds and no slot array holds a placeholder. The
generated writer reads each accessor where its plan writes the field, in its one pass, and builds no
parts value; the count is the same writer over `Layout::count` (S-ONCE of
`docs/size/win-budget/codec-scale.md` section 4), so no second layout exists.

**Needs SCE.** A codec whose write lowers its source to parts keeps the parts tree inside the
generated code: the gain needs a writer that reads a source in place, one function a source type,
out of line (ADR 0126's rule), and a chain source by identity. This is SR18 (SR15 to SR17 are the codec
lane's, on its branch); it goes to SCE before any code of W1.

**Deletes.** The parts construction of the four writers (9,428 B of bodies), against the accessor
impls, each a field read inlined into the one generated body of its kind. Estimate -2,000 to -4,000 B.
**Holds:** `lent_request::tests`, `lent_response`'s writer tests, `lent_push`'s and
`lent_control`'s byte-equality tests against the owned builders, over every combination they state;
no byte on the wire changes. A writer under a feature keeps its accessor under the same `cfg`.

**Order.** After the layout sink line (`ax-sink-1216`, the in-turn sink and the heads over
`Layout`), whose `Layout` it writes through, and after AX-2b-2, which edits the same writers' tests.

## 3. R1: the codec's record is the record the session reads, one hand

**Cause.** C8 replaces the hand dispatch on the message id (`pull::lend_next`) with SCE's generated
record pull (ADR 0130 section 1: `{Codec}Records::next` hands a `{Codec}Record`, a handle of two words,
read by `read_with(hook)` where the consumer asks). It leaves what stands between that record and the
session: a `lend_view` instance a kind, a `LentView` impl a kind, the `RecordView` enum, and the
engine's per-kind hands that match the kind again (`direct::hand_record` over `RecordKind`,
`hand_reply`, `hand_lent_push_held`, `take_record_apart`). The kind is chosen three times: by the
pull, by `RecordView`, by the hand.

**R.** The generated record is the one record of the receive. L3-4's one record hand
(`docs/design/l3-session-owners.md` section 4: F4, one hand from L3's dispatch to the rows' callbacks)
takes the `NetworkMessageRecord` and matches its arm once; in that arm it reads the view with the
session's chain hook (`ChainAdmission`), applies the face's ingress (the namespace's strip, a group
member's scope: facts of the face, read in the hand) and hands the arm's view to the row it reaches.
`LentView`, `lend_view`, `RecordView` and `WalkedRecord::Lent` go; `InPlaceRecord` holds the
generated record's arm and the frame's place.

**Deletes.** `lend_view` a kind (6,562 B less the reads they inline, which stay as the arms' reads),
`take_record_apart`, the `RecordView` matches. Estimate -2,000 to -4,000 B, C8's own -700 not counted
again. **Holds:** `pull`'s walk tests (every kind of record, a transport id ending the walk, a record
handed and not read), `request_read::tests` and `response_read::tests`, the in-place dispatch
tests of each plane; the receive's Ir rows (`docs/size/win-budget/ir-receive.md` section 1) at or under
today's. **Red first:** a record of a kind the consumer does not read is skipped by the next head
as its own kind (ADR 0130), pinned before the walk changes.

**Order.** After C8 (the generated pull) and L3-4 (the one hand). AX-2b-1 is C8's arms.

## 4. F: a reply's body is a publication's body, and the reply is a publication with a rid

**Cause.** A Reply's body is a Put or a Del of the same codecs a Push carries (`MsgPutView`,
`MsgDelView`). Its delivery reads it by `reply::in_place`'s own readers into `LentBody` and then
`ReplyRef`; a Push's and a Request's Put or Del are read by `pubsub::in_place::lent_body` over
`Publication` into `SampleRef`. One body, two readers and two record shapes of the same fields (kind,
payload, encoding, timestamp, attachment, source info).

**R.** `Publication` gains the Reply of a Response (`Publication::Reply`), so the body is read by
`lent_body` alone; the reply a get is handed is the publication's sample fields and the Response's
envelope (the rid, the responder, the QoS, the timestamp stack), read once. An Err is the one arm of a
Response no publication carries and keeps its own two fields (payload, encoding). In the engine the
reply's hand is the publication's hand with the rid naming the get's row in place of the key's
subscribers (`hand_reply` and `hand_lent_push_held` one body over the record).

**Deletes.** `lent_reply_body`, `kept_attachment`, `kept_source_info`, `lent_timestamp`,
`encoding_parts` and `LentBody` of `reply::in_place`; the second reading of the body in the engine's
reply hand. Estimate -500 to -1,200 B. **Holds:** `reply::in_place`'s tests (a lent reply equals the
owned projection field for field), `pubsub::in_place`'s; **red first:** a reply whose Put carries a
repeated attachment and source info is delivered by their last entries, as a Push is
(`a_puts_repeated_attachment_and_source_info_are_read_lent_by_their_last_entries`'s case on a reply).

**Order.** With AX-2b-2 (the reply's projection), on C6's tip, whose views keep the body's entries.

## 5. C8: the record walk is the codec's record pull

**Cause.** `network_message::pull` dispatches on the message id by hand (`hand_records`, `record_at`,
`is_request`, `is_push`, `lend_next`'s seven arms), and reads each kind through a `LentView` impl of
its own (`lend_view` a kind). SCE generates the same walk from a document: a variant on a peeked byte
with no field of its own gets `{Codec}Records` (ADR 0130 section 1), whose `next` hands a record of the
arm the masked tag names, a handle of two words (asserted at compile time), read by `read_with(hook)`
where the consumer asks, skipped as its own arm when it is not read, ending at a tag no arm names. The
pinned SCE holds the runtime (`forge-runtime`'s `records.rs`) and the conformance document
(`codec_zenoh_network_envelope`); wz has no envelope document.

**R.** `sources/codecs/network_message.scxml`: a `<sce:variant tag="peek.mid">` over a
`<sce:peek-byte>` of five bits, one arm a kind (Interest, ResponseFinal, Response, Request, Push,
Declare, OAM), each but the Interest and the OAM, which every build has, under the build feature its
codec is (`codec-*`). The seven ids leave the tag's range open, so the variant states a default arm (SCE
ADR 0100), the OAM; one message's decode reads it and the records do not (ADR 0130 section 1), so a
transport id ends the walk where it begins. `hand_records` becomes one loop over `NetworkMessageRecords::next`;
`record_at`, `is_request`, `is_push` and `lend_next` go, and the owned walk (`decode_one_record`)
reads the same records, so the third dispatch on the id goes.

**The walk.** Where a record starts is `consumed()` before `next()` once the record before it was
read, and those bytes and the ones the consumer knew of a Push it took by its bytes (`take_known`)
where it was not. What the consumer is asked before a read (`takes`) it is asked of the handle, whose
arm says whether it is a Request. Each arm the build reads is handed unread to one body of its kind,
out of line (`lend::<K>`), which reads it by `read_with` with `ChainAdmission`, asks the namespace and
scopes a group member's Declare, and hands the view from its own frame, as `lend_view` does today: the
loop's frame holds no view. A refusal is the sequence's `verdict()`, named by the hook
(`ChainAdmission::named`). A Push the consumer asks about (`read_alone`) is told after its body
returns, its bytes `consumed()` before and after. When `next()` is `None` with a clean verdict and
bytes left, a transport id ends the walk there and any other id is one skipped record with the rest,
as today. A kind whose codec the build has and whose records it does not read (`rx-*` off) is one
skipped record with the rest, not read.

**SR22 (to send). A record's read hands the bytes it read.** Extends ADR 0130 section 1. A
Request's `wire`, which a consumer that dispatches it later keeps, and under `wz_relay_wire` a Push's
`tail` are the record's own bytes, read in its kind's body, where the walk's `consumed()` is out of
reach: `Record` borrows the sequence and its `read_with` consumes the handle. Asked: the read of a
record hands its verdict and the bytes it went through beside the view
(`Record::read_spanned_with(hook) -> Result<(View, &'f [u8]), CodecError>`, the reader's position
before and after, `read_spanned` likewise), so the body that hands a record holds its span and
knows it read whole: today a view is handed out whether or not its read was refused, and only the
sequence's `verdict()`, out of the body's reach, says which. Without it either the loop hands a Request from its own frame, which
then holds the largest view, or the hand cursor (`lend_next`) stays, which C8 deletes.

**Decided before code.**
- `take_known`: the consumer may know a Push by its bytes and hand it itself. A network message in a
  Frame carries no length of its own: upstream reads a Frame's payload as messages one after another
  until the reader is empty (`commons/zenoh-codec/src/transport/frame.rs` @ `while reader.can_read() {`),
  each by its id (`commons/zenoh-codec/src/network/mod.rs` @ `fn read_not_push<R: Reader>(`). So no
  runtime passes a record by a length the wire does not hold, and none is asked of SCE: the consumer is
  asked with the bytes from `consumed()`, a record it takes is left unread, and the next head passes it
  as its own arm (`skip_record`), which builds nothing of the consumer's. The receive's Ir row
  (`docs/size/win-budget/ir-receive.md` section 1) is measured on the step's tip.
- A kind the build reads no record of (`rx-push`, `rx-response`, `rx-control` off while its codec is
  built): today it takes the rest of the payload as one skipped record (`WalkedRecord::Skipped`), and
  the walk keeps that.
- A kind whose codec the build leaves out: its tag is refused by name, as a Request is today in a build
  without `rx-request` (`VariantArmNotBuilt`, by `Records::fail`).

**Holds:** `pull`'s walk tests; `request_read::tests`, `response_read::tests`, `push_read::tests`;
the frame corpus of section 7 of `docs/size/steps/codec-parity.md`. Today's walk is pinned
already, and the step keeps these green unchanged: a tag no arm names takes the rest of the payload
as one skipped record (`an_unknown_mid_is_skipped_and_ends_the_walk`,
`an_unknown_mid_is_skipped_with_the_rest_and_ends_the_walk`), a Request in a build without
`rx-request` is refused by name (`a_request_is_refused_by_name_where_the_build_reads_none`), and a
transport id ends the walk before it (`a_transport_mid_ends_the_walk_before_it_and_the_walk_says_where`).
**Red first:** a Push in a build that reads none (`codec-push` without `rx-push`) is one skipped record
with the rest, the case no test holds today, written before the walk changes. Estimate 0 to -700 B (`docs/size/steps/codec-parity.md`
section 11.4), and AX-6 follows it.

## 6. AX-8: a transport message read by its view alone

**Cause.** A transport message that carries no data is read by `inbound::read_control`, which
dispatches on the id by hand, reads the message's view and copies what the judgement reads into a
second form, `ControlFacts` (`InitFacts`, `OpenFacts`, a Close's reason and scope). The judgement
(`drive::read_control_in_place` and what it inlines) then matches that copy again by kind. A message
decoded into an `InboundFrame` is projected into the same copy (`InboundFrame::control_facts`,
`SessionLinkActions::observe_inbound`), which is why the copy exists: one judgement serves two reads.

**What the bytes are** (frames of the api case's wz library, 2026-12-17, read by the inlined calls
of `read_control`, whose call lines are those of main at that date):

| part of `read_control` | bytes |
|---|---|
| its own code: the hand dispatch, the facts made of each view, the cookie, zid and role refusals, the answer for an unread id | 884 |
| the Init's read (`TransportInitView::decode_with`) | 316 |
| the Open's read | 247 |
| the Close's read | 105 |
| the transport OAM's pass (`pass_oam`) | 214 |
| the JOIN's pass (`pass_join`; its read `join_at`, 490, is out of line and shared) | 98 |
| the hook made (`ChainAdmission::new`) and the cursor | 135 |
| the hook's finish, `lease_from_wire` | 72 |
| `Option`/`Result` glue (`as_option`, `?`, `saturating_sub`) | 218 |
| **`read_control`** | **2,289** |
| `read_keep_alive`, out of line | 137 |

The client and peer cases read 2,141 and 137. The judgement that reads the copy,
`read_control_in_place`, is 2,427 in the api case: `decide_admitted` 1,663, its own 401,
`observe_control` 187, `control_event` 56; each matches `ControlFacts` by kind again.

**R.** `sources/codecs/transport_message.scxml` states the transport message as a variant on the
peeked id, as `network_message.scxml` states the network one: eight arms, the OAM the default every
build has, each other arm under the build feature of its codec. Its read is the generated dispatch
(SCE ADR 0202): one method an arm, handed the arm's view read whole under the session's hook.

**Step 1/2 (AX-8a).** `read_control` reads by that dispatch through one visitor whose methods make what
the judgement reads today. An id the reader does not take (a Frame, a Fragment, an id of no
transport message) is answered as today, unread with extent 0, by one test of the id ahead of the
dispatch: the default arm would otherwise read it as an OAM and refuse it. A build without an
arm's codec answers that id unread from the visitor's `unbuilt`. Deletes the hand dispatch and
`read_keep_alive`, whose read is the KeepAlive arm's. Target: `read_control` with the KeepAlive's
read at or under 2,426 B, the same reads made by one dispatch.

**Step 2/2 (AX-8b).** The decoded read leaves the judgement: `InboundFrame::control_facts`,
`observe_inbound` and the reads that hand a decoded message to the judgement go, and the tests that
drive the judgement with a decoded message (`wz-runtime-tokio`, `wz-session-lwip`) drive it with
the message's bytes through the read in place. The judgement then reads the arm's view through the
visitor (`is_ack`, `zid`, `lease`, `initial_sn`, `cookie` as the view's accessors), and
`ControlFacts`, `InitFacts` and `OpenFacts` go. Target: the facts' construction in
`read_control`'s own 884 B and the matches by kind in the judgement's 2,427 B. Its note states the
stack bytes of the judgement's frame with the view against the copy, before the code.

**Holds:** `inbound`'s control-read tests (`read_control` gives the reading
`parse_inbound_consuming_into` gives, refusals and extents included), the handshake tests, and a
test that an id of no transport message and a Frame are answered unread with extent 0. No delivery
changes, so no test turns red by behaviour.

**Order.** The document repeats C8's pattern, which is in the tree. `read_folded` is C6b's and is
not counted here.

## 7. The unread bytes

The job reading counts 4,430 B of the codec area that no job names (win-wire section 6, "unread"). No
lane claims them. They are registered with C8's walk (AX-9): the first step is the reading that names
each body and its caller on C8's tip, since a body the generated walk no longer calls is gone with it;
the bytes left after that reading get a structure of their own. Estimate 0 to -4,430 B until named.

## 8. The coverage sum

| job (api) | over | step | owner | estimate (B) |
|---|---:|---|---|---:|
| network message write | +12,428 | AX-2b | ax-form | -2,000 / -4,000 |
|  |  | the layout sink and heads (`ax-sink-1216`) | ax-form | -1,000 / -2,000 |
|  |  | W1: no parts tree | ax-form | -2,000 / -4,000 |
| network message read | +9,323 | C6, C8 | ax-form (C8), codec (C6) | -1,000 / -3,200 |
|  |  | R1: one record hand | ax-form, l3-sessions | -2,000 / -4,000 |
|  |  | F: a reply is a publication | ax-form | -500 / -1,200 |
| extensions | +3,582 | C9a, C9b | codec | -2,500 / -4,000 |
| transport message write | +1,554 | heads over `Layout` | ax-form | -300 / -800 |
| transport message read | +3,060 | AX-8a, AX-8b: one dispatch, then the view alone | tls-ext | 0 / -1,021 |
| unread | +4,430 | AX-9: named in C8's walk | ax-form | 0 / -4,430 |
| primitives and scouting | +395 | none | - | 0 |
| definitions of a message | -11,475 | - | - | - |
| **sum** | **+23,297** | | | **-12,300 / -29,630** |

At the low side short by 10,997 B; the high side covers it. Every job over its bound has a step.
**L** for the overs, estimates as stated.

## 9. Steps

| step | after | deletes |
|---|---|---|
| AX-5 (W1) | the layout sink line, AX-2b-2, SR18 in the pin | the four writers' parts trees |
| AX-6 (R1) | codec-C8, and L3-4 of `docs/design/l3-session-owners.md` | `lend_view` a kind, `LentView`, `RecordView`, `take_record_apart` |
| AX-7 (F) | codec-C6 | `reply::in_place`'s body readers and `LentBody` |
| AX-8a | codec-C8, codec-C6 | `read_control`'s dispatch, `read_keep_alive` |
| AX-8b | AX-8a | `ControlFacts`, `InitFacts`, `OpenFacts`, `InboundFrame::control_facts`, `observe_inbound` |
| AX-9 | codec-C8 | the unread bodies the reading on C8's tip names |

Each is measured on its tip against its merge base by the size verdict's four images (nostd, pdef, api,
ship), each at or below the base, and is not landed otherwise.

## 10. What this note does not claim

No estimate here is measured. Whether SCE takes SR18 in the form section 2 states is SCE's to decide;
without it W1 deletes nothing. R1's bytes depend on L3-4's shape, not designed here.
