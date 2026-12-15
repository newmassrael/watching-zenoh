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
(`docs/design/l3-sessions-1215.md` section 4: F4, one hand from L3's dispatch to the rows' callbacks)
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

## 5. The coverage sum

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
| transport message read | +3,060 | none | - | 0 |
| unread | +4,430 | none | - | 0 |
| primitives and scouting | +395 | none | - | 0 |
| definitions of a message | -11,475 | - | - | - |
| **sum** | **+23,297** | | | **-11,300 / -23,200** |

Short by 97 to 11,997 B. The two jobs with no step (transport message read +3,060, unread +4,430) are
the next reading of this lane; neither is designed here. **L** for the overs, estimates as stated.

## 6. Steps

| step | after | deletes |
|---|---|---|
| AX-5 (W1) | the layout sink line, AX-2b-2, SR18 in the pin | the four writers' parts trees |
| AX-6 (R1) | codec-C8, and L3-4 of `docs/design/l3-sessions-1215.md` | `lend_view` a kind, `LentView`, `RecordView`, `take_record_apart` |
| AX-7 (F) | codec-C6 | `reply::in_place`'s body readers and `LentBody` |

Each is measured on its tip against its merge base by the size verdict's four images (nostd, pdef, api,
ship), each at or below the base, and is not landed otherwise.

## 7. What this note does not claim

No estimate here is measured. Whether SCE takes SR18 in the form section 2 states is SCE's to decide;
without it W1 deletes nothing. R1's bytes depend on L3-4's shape, not designed here.
