# Codec lane (codec-forge): one generated codec, read and write, one output for every writer

The plan `docs/c-abi-migration/twin-budget.md` (section 3.0, the owner's ruling of 2026-11-29) sets
layer L1 as one codec generated from the schema (SCE forge), read and write, a feature adding only its
message's fields, in place of the hand-written lent writers and the per-feature encoders. This note
reads where the codec area's bytes lie in the two explain runs, states the one structure, orders the
steps, and names what the generator has to print that it does not today.

Nothing here was built or measured by this lane. The figures are main's explain runs of
`pico-api-coop-nostd` (the twin) and `pico-client-coop-nostd` (the client) on `cd4e64b41a`
(report schema 6), read by symbol: a body's bytes are summed over the areas its line table splits it
into ("whole"), or only its codec-area lines ("codec"). twin-query's T1 and T2 (`bc44d13736`,
`a99b7a915f`, merged here) came after that run and are not in its figures.

## 1. The reading

| case | wz codec | zenoh-pico codec | generated (origin) | SCE runtime | hand-written | no source line |
|---|---:|---:|---:|---:|---:|---:|
| twin | 67,493 | 36,707 | 13,290 | 17,291 | 33,904 | 3,008 |
| client | 30,108 | 35,440 | | | | |

The codec-area lines by the body that holds them split into writers 23,144 and readers 42,276 in the
twin, 8,048 and 21,832 in the client (a body is a writer by its name: write, encode, a writer's
count). The twin's writers are three times the client's; its readers twice.

### 1.1 The writers, by body (twin; client where it has the body)

| body | whole | codec | client whole | what it is |
|---|---:|---:|---:|---|
| `LentDeclaration::write_wire` | 4,192 | 4,091 | 2,372 | every declaration from its parts: per kind a `DeclarationOf<B>` written by `DeclareWire::encode_source` over `TxSink`; lines of `lent_control` 2,770 (the composers inlined, one per kind), generated 1,321 |
| reply: `write_window` 2,166, `encode_tx` 2,074, `direct_len` 1,711, `IdentityBody::new` 428, `new` 408, `direct_bounds` 396, `write_chain` 334 and 233, `Window::vle` 275 | 8,025 | 7,872 | | the reply laid out by hand; T1 since folds the three layouts into one (`Layout`) |
| get: `encode::<TxSink>` 1,295, `encoded_len` 957, `checked_body` 664, `measured` 448, `write_body` 314 | 3,678 | 3,509 | | the get written by hand; T2 since lays it out once |
| push: `write_push::<TxSink>` 1,767, `write_publication` 241, `write_plain_put` 42, `GroupFace::publish` 348, the link's put closure 402 | 2,800 | 1,820 | 2,348 | a publication written by hand through `Head` (a 24-byte staging list) and the transmit sink |
| `InterestWire::write_source::<InterestIn<Lent>, TxSink>` | 694 | 694 | 699 (inlined in the link's interest send) | the generated writer over the lent form, as its own copy for `TxSink` |
| `DeclTokenWire::write_source`, `DeclKexprWire::write_source` (`DeclSubscriberWire` in the client), `DeclareWire::write_envelope::<TxSink, ..>` | 822 | 822 | 544 | the generated writers over the lent `Declare` (every kind in one variant), a second form of a declaration beside `DeclarationOf<B>` |
| `ExtEntryWire::write_parts_in::<SliceSink>` 484, `::<TxSink>` 187, `write_source_in` 149 and 141 (client) | 671 | 671 | 459 | one extension entry writer per sink: a slice sink (the `NamedKeyexpr` body), the transmit sink, and per source form |
| `Retract::tell` 684, `told` 167, `ResponseFinalOf::write_wire` 153 | 1,004 | 1,004 | 277 | the retraction and the final, the generated writers over `TxSink` |
| handshake: `encode_init_into` 651, `project_parts` 262, `encode_open_head_into` 217 | 1,130 | 1,130 | 626 | the transport handshake's writers (L2's to keep; the codec's form of them is this lane's) |
| `frame_encode::write_fragment` 561, `BodyWindow` 216 | 777 | 777 | 714 | the fragment header and its window |

Read across the table, one cause: **a writer is compiled once per output, and per form of its
message**. The same message is written into a transmit sink (`TxSink`, each byte a call through the
buffer's table), a slice sink, a count (`CountSink`, `CountTxBuf`, a measure), and from two or three
forms of the value (the lent value, `DeclarationOf<B>`, a hand layout), each a copy of the generated
encoder or a hand-written second statement of it. zenoh-pico writes each message once, into its
`_z_wbuf_t`, and counts nothing.

### 1.2 The readers, the largest bodies (twin)

`read_push` 3,001, `read_declare` 2,856, `inbound::read_control` 2,837, `MemberRecords::record` 1,882
(the group's second read, plan section 3.2's), `read_response` 1,809, `read_chain::<PushExts>` 1,522,
`hand_lent_reply`'s codec lines 1,327, `read_request` 1,221, `read_put::<InPlace>` 1,166,
`judge_entry` 953. The readers are the generated views with a hand dispatch over them; the group's
second read leaves with the plan's B2 (one receive walk), and `read_put::<InPlace>` beside the Push's
instance is twin-query's section 2 reading (kept apart for the receive Ir bound). They are not this
lane's first steps; section 4 lists them.

## 2. The structure

1. **One output.** Every writer writes into `lent_layout::Layout`: a window of a transmit buffer, the
   codec's sink in turn for a buffer that hands out no window, or nothing, each byte counted. A
   message's count is its writer run into a count, its store its writer run into the window. One
   non-generic store, `lent_layout::store_tx`, puts a laid-out message into a transmit sink (the
   whole room of a slot, a window of the counted length, or in turn), so no writer states the three
   places itself. `Layout` is a `SceSink` that refuses nothing, so a generated writer over it is one
   copy for all three.
2. **One writer, the generated one.** A message is written by its generated `XxxWire::write_source`
   over its generated parts form (`XxxParts`: references and slices within their bounds, a few words)
   into `Layout`: one copy per message, whatever sends it. What a lent writer keeps is the
   description of the message in the parts form (which arm, which extensions, which bytes), not a
   second statement of its bytes. A feature adds its fields to the description and the generated
   writer of its message, nothing else.
3. **One form per message.** A declaration has one form a sender hands over (`LentDeclaration`,
   the arguments), written by the one writer; the lent `Declare` value and `DeclarationOf<B>` are
   the composers' and the tests'.

Why this is the long-lived form: the bytes of every message are stated once, in the schema; a writer
cannot drift from its reader; the count cannot drift from the write; and adding an output (a new
buffer kind) is a `Layout` place, not a copy of every writer.

## 3. What the generator does not print today (request to SCE, for main to forward)

The parts form and `write_source` exist for every codec (ADR 0058, 0126). Three writers cannot be
described in it without a copy of what the caller holds:

- **R1. A ZBuf extension whose body is a codec of its own.** The generated `ExtZbuf` body is one
  `bytes` field after its length. A Query's value is an encoding and a payload (the payload is the
  caller's, of any length), a source info is a nibble, a zid and two VLEs, the timestamp stack is a
  list. To write them through the parts form the caller makes the body first, in a buffer, and the
  writer copies it. Asked: a length-delimited embed (`sce:embed` with `sce:length-prefix="vle"` or a
  `length-ref` field the writer computes), whose writer counts the embedded body (the body's own
  writer run into a count) and writes the length then the body, and whose reader reads the length and
  the body within it. `query_value_zbuf.scxml` (the `!after_shm` arm) and a source-info body would
  then be described as their fields. Without it the get (`lent_request`) keeps its hand layout on
  `Layout` (T2), and a reply's identity bodies keep their 27-byte arrays.
- **R2. A bytes field given as several slices.** A get's parameters are the stated bytes and the
  `_anyke` suffix (`QueryParts::anyke`), written one after the other under one length. Asked: a
  bytes source of a list of slices (`Bytes` over `&[&[u8]]`, its length their sum), so the
  parameters are described where they lie.
- **R3. The printed writer over the one output.** `write_source` is generic over the sink; a build
  instantiates it once per sink type. With every caller on `Layout` that is one copy, which this
  lane gets by convention. Asked, so the convention is the generator's: an option that prints a
  message's writer for one named sink type (`--sink-type`), non-generic, out of line where two or
  more places call it, so a writer is one body by construction and a second sink is a build error,
  not a silent copy.

The readers (section 4.1) add two, both about the hook a generated read shows each chain entry
to (`sce_forge_runtime::codec::ChainHook`, ADR 0130), which is what lets the generated walk be the
one walk of a record, its chains judged and kept as they are read:

- **R4. The entry shown as the walk read it, with the frame's lifetime.** `ChainHook::entry` is
  shown the entry's bytes for the call alone, while `walk_chain` holds the decoded entry
  (`W::read_with`) and the reader holds the frame for `'f`. A hook can judge an entry by its
  header, but to judge a body it decodes the entry a second time, and it cannot keep one. Asked:
  the hook shown the entry the walk decoded (`&W::Entry<'f>`, here `ExtEntryView<'f>`) and its
  bytes as `&'f [u8]`, so a receive hook keeps the entries its delivery reads (`PushExts`: the
  QoS, the attachment, the source info) and judges a body-ruled entry from the one decode. Uses:
  a Push, a Response and a Request read by the generated walk (RD4); the answers a handshake
  chain's readers take (RD5).
- **R5. The chain's site a constant of the walk's instance.** `walk_chain` is out of line per
  walk, rule and hook, and is handed the site (`ChainSite { codec, field }`) as a value, so a
  hook that tells its chains apart (a Declare's envelope and its declaration's, a Push's and its
  Put's or Del's, which the rule judges against different spaces) compares the codec's name for
  every entry. Asked: the site as a constant of the chain rule (`C::SITE`, read in the instance)
  or a number per chain, so a hook's dispatch on it folds in the instance. Uses: RD3, RD4.

## 4. Steps

Each step names the bytes expected by area (est., from the bodies above), the client case, the
receive Ir (no step here touches a reader) and the test whose line turns it red.

| step | change | bytes, expected (twin) | client | receive Ir | held by |
|---|---|---|---|---|---|
| F1 | `lent_layout::store_tx`: the one store of a laid-out message into a transmit sink; the reply's and the get's `encode_tx` call it | codec -150 to -350: the get's copy of the three-way store (T1 and T2 each wrote it) | 0: no reply or get | 0 | `lent_layout::tests::a_laid_out_message_is_stored_in_each_place_a_buffer_offers` (new); `lent_response::tests`, `lent_request::tests` as before |
| F2 | the reply written by the generated `ResponseWire::write_source` over its parts into `Layout`; the hand layout (`BodyView`, `BodyExtras`, `write_encoding`, `direct_bounds`) gone, the bounds the parts' own (`codec_owned::sent`) | codec -800 to +600 (the hand layout after T1, about 2,200 to 2,600, against the generated envelope, Reply, Put, Del and Err writers over one sink, which write arms the hand layout skipped: consolidation, the Reply's own chain, the shared-memory arm of a Put) | 0 | 0 | `lent_response::tests`: `a_reply_is_written_as_the_owned_path_writes_it` and `an_err_is_written_as_the_owned_path_writes_it` (the owned path, independent of the writer), the count and the window against the bytes |
| F3 | every declaration written by the generated `DeclareWire::write_source` into `Layout`: `LentDeclaration`'s count and its store are its one composition run into a count and a window (`store_tx`); the count by `DeclareWire::measure` (a second copy of each kind's encoder over `CountSink`) and the write over `TxSink` (a call per byte) gone | codec -600 to -1,400 (twin), the measure's copy where the build counts by it and the per-byte calls of 4,091 B | -300 to -700 | 0 | `lent_control::tests::the_one_writer_of_a_declaration_writes_its_kind_alone` and `the_count_of_a_declaration_is_the_bytes_its_store_writes` (new) |
| F4 | the second form of a declaration retired: the senders of the lent `Declare` (`DeclKexprWire`, `DeclTokenWire`, `DeclSubscriberWire` over `DeclareIn<Lent>` and `TxSink`) hand `LentDeclaration` | codec -500 to -822 (twin), -300 to -544 (client) | as left | 0 | the senders' declaration tests |
| F5 | the push on the generated `PushWire::write_source` into `Layout` (`Head` and `write_push` gone), the interest (`InterestWire` over `InterestIn<Lent>`) and the retraction and final likewise | codec -700 to -1,500 (twin), -500 to -1,000 (client) | the same | 0 (the publish's Ir to be read: the stores into a window replace calls per byte) | `lent_push::tests` against the owned builder |
| F6 | with R1 and R2: the get on `RequestWire::write_source`; with R3, the writers printed for `Layout` | codec -1,000 to -2,000 (T2's hand layout and its bounds) | 0 | 0 | `lent_request::tests` |

The lane's whole (F1 to F6): codec -2,750 to -6,900 in the twin, -800 to -2,200 in the client, on
top of T1 and T2. The plan's B9 and B10 estimated -7,500 to -12,500 together from the 14,178 B of
lines the four lent modules own; the reading lowers it because T1 and T2 have since taken the
reply's and the get's second and third layouts (-3,300 to -4,900 est.), and because a writer moved
onto the generated codec still writes its message: what leaves is the hand statement beside the
generated one and each second copy per output, not the message's bytes.

### 4.1 The readers

The readers of a frame's records are the generated views with a hand dispatch over them, and three
of them are hand readers beside the generated one: a Push (`push_read`, `body_read`), a
Response (`response_read`) and a Request (`request_read`) are read by hand so that each chain is
judged by the admission rule and the entries the delivery reads are kept in the read's one walk,
which the generated read could not do. The control records are read into the lent builder form
(`wz_codecs::lent::X`, chains held at the node's capacity and filled for every record) and walked
a second time to be judged (`*_view_admission`). The target, per message: one generated view read
(`XView::decode_with`) whose chain hook is the rule (`ext_admit::Judging`) and, where the
delivery keeps entries, the keeping; the dispatch reads the view.

The hook can do that today for a message whose chain is judged against one space and whose
entries are only judged (R4 and R5 are not needed): a ResponseFinal, an Interest, an Oam. It can
for a Declare at the cost of a name compare per entry (R5). It cannot for a Push, a Response or a
Request without a second decode of each kept entry and a name compare per entry, which would raise
receive Ir: those wait for R4 and R5.

| step | change | bytes, expected (twin) | client | receive Ir | held by |
|---|---|---|---|---|---|
| RD1 | `ext_admit::Judging`, the rule as a chain hook (an entry the screen passes read past by its header, one it cannot decoded from the shown bytes and judged by the rule's one body; the verdict `judge_entries` gives); a ResponseFinal read as `ResponseFinalView` with it, handed to the dispatch as the view | -100 to -400 (`ResponseFinalIn<Lent>`'s decode into a list at the node's capacity and `response_final_view_admission`'s walk, against `ResponseFinalView::read_with::<Judging>`) | the same where it reads finals | a final lower (no list filled, one walk); data path 0 | `ext_admit::tests::the_judging_hook_gives_the_verdict_the_rule_gives_the_chains_own_walk` (new); `network_message::record_walk_tests::control::` (a mandatory unknown extension refuses the final as the owned walk does) |
| RD2 | the Interest and the Oam read as their views with `Judging` (one chain each); their consumers (`session_actions`, `observer`, `pubsub`, `declare::local_token`, `multicast_tx`, the stats class) read the view; `multicast_reply_sink::asked_lent` is the group's and moves with B2's owner's agreement | -300 to -800 (two lent decodes into node lists, two second walks) | the same where it reads Interests | an Interest lower; data path 0 | the lent walk's control tests, `declare::lent_tests` (Interest kept as the owned one) |
| RD3 | the Declare read as `DeclareView` with `Judging` keyed by the chain's site (the envelope's, then the declaration's against its kind); the dispatch (`driver_loop`'s record, `liveliness_get`, `declaration_sync`, `declare_routing_context`, `declare_ext_qos`, `pubsub`) reads the view; `multicast_member_scope`'s rewrite of a member's Declare is B2's (below) | -700 to -1,400 of `read_declare` 2,856 (nine kinds' chains no longer filled into node lists, the second walk gone) | -400 to -900 | each declaration lower; a name compare per entry until R5 (a declaration rarely carries one) | `declare::lent_tests`, the control walk tests, `multicast_member_scope::tests` |
| RD4 | with R4 and R5: a Push, a Response and a Request read by `PushView`, `ResponseView`, `RequestView` `::decode_with` whose hook judges and keeps (`PushExts` for a Push; nothing for the others); `body_read`, `push_read`'s envelope and body, `response_read`, `request_read` gone; the data stream's plain lane (`plain_push`) keeps its envelope read until the generated read can stop at the body's header | -2,000 to -4,200: the hand readers `read_push` 3,001, `read_chain::<PushExts>` 1,522, `read_response` 1,809, `read_request` 1,221, `read_put::<InPlace>` 1,166 (8,719) against the generated reads of a Push, a Response, a Request and their Put, Del, Reply, Err and Query bodies (est. 4,500 to 6,500) | -800 to -1,800 | 0 or lower, held by the bound: one decode per entry, the site folded | `push_read::tests`, `response_read::tests`, `request_read::tests` rewritten against the generated read (error for error, verdict for verdict), the lent walk tests |
| RD5 | `inbound::read_control`: the handshake chains (Init, Open, Close, KeepAlive) judged and answered by a hook in their views' one read, where `read_handshake_chain` walks each again; the Join and the transport Oam refused in the same read | -400 to -900 of 2,837 | the same | the open lower; data path 0 | `inbound::tests` (the reading `parse_inbound_consuming_into` gives) |

Where this meets the twin-sessions lane: `MemberRecords::record` (1,882, the group's second read
of a member's Frame) leaves with B2 (one receive walk), which hands a member's Frame and Fragment
to the links' walk (`walk_records_in_place`, `pull::hand_records`), so after B2 a member's
records are read by these readers. This lane does not touch `multicast_dispatch`, the walk code
of `driver_loop` or `GroupRun::step`: RD1 changes only the type of the record `driver_loop`
lends (`LentRecord::ResponseFinal`, `InPlaceRecord::response_final`), and RD2 and RD3 change the
group's record readers (`multicast_reply_sink::asked_lent`, `multicast_member_scope`) only with
B2's owner, or after B2 has landed.

## 5. Landed steps

(Each commit adds its row: the change, the tests, and the line whose change turns each red.)

- **F1.** `lent_layout::store_tx(sink, windowless, lay)`, generic over the buffer as the writers'
  `encode_tx` were, holds the three places: the whole room of a slot (given back past the message
  by `rewind_to`), a window of the counted length, appends in turn where `windowless` (the reply's
  `WINDOWLESS_REACHABLE`, the get's `true`), `BufferOverflow` elsewhere; `lay` returns the
  layout's refusal, which keeps nothing in the sink. `ResponseWriter::encode_tx` and
  `RequestWriter::encode_tx` are `store_tx` over their `write_layout`; `write_direct` is gone.
  Test: `lent_layout::tests::a_laid_out_message_is_stored_in_each_place_a_buffer_offers` (red if
  `rewind_to`'s position keeps the room, if a refused layout's bytes are kept (`filter(|_|
  laid.is_ok())`), if the `None if windowless` arm loses its guard, or if the counted window is
  not filled to `Some(0)`); `lent_response::tests` and `lent_request::tests` as before hold the two
  writers' places.
- **F2.** The reply is written by the codec's generated writer: `ResponseWriter::write_layout` is
  `ResponseWire::write_source` over the reply's parts (`with_parts`, the codec's `ResponseParts`,
  `ReplyParts`, `MsgPutParts`, `MsgDelParts`, `ErrParts` over the stage's borrowed fields) into
  `Layout`, out of line, so the generated envelope, Reply, Put, Del and Err writers are one copy
  over one sink for the count, the slot and the sink in turn. The hand layout (`BodyView`,
  `BodyExtras`, `write_encoding`, `direct_view`, `direct_bounds`, the header flag constants) is
  gone; a field past its bound is refused by the parts' own construction (`codec_owned::sent`,
  `sent_suffix`), `LengthOutOfRange` before a byte is laid out, which `store_tx` keeps nothing of.
  The parts' construction was the tests' reference; the tests' `encode_generic` is now the same
  parts through the codec's `encode_source` into a vector, and the independent reference is the
  owned path (`QueryReply::into_response`). Tests as before: `a_reply_is_written_as_the_owned_path_writes_it`
  and `an_err_is_written_as_the_owned_path_writes_it` (red if `with_reply_parts` drops the
  timestamp, the encoding or an entry, or `with_envelope` names the key or the QoS otherwise than
  the owned reply), `a_reply_past_a_protocol_bound_is_refused_by_both_paths` (red if a bound's
  `sent` is taken out), `a_reply_that_does_not_fit_is_refused_whole` and
  `a_buffer_that_hands_out_no_window_is_written_in_turn` (the layout's places). Expected: codec
  -800 to +600 B in the `queryable` step and the full case (section 4), `pico-client-coop-nostd`
  byte for byte (no `codec-response`), receive Ir unchanged; the reply's send Ir is to be read by
  `opprofile` (the generated walk reads its parts through the source trait where the hand layout
  stored bytes directly).
- **F3.** Every declaration is laid out by the codec's generated `DeclareWire` writer into
  `Layout`: `LentDeclaration::encoded_len` is its one composition run into a count
  (`LayDeclaration` over `Layout::count`), and `write_wire` is `store_tx` of the same composition
  (in turn for a buffer with no window, which a count of a transmit buffer and the fragment window
  are). `CountDeclaration` (each kind's encoder a second time under `DeclareWire::measure`, the
  count of a build with no heap) and `WriteDeclaration` (each kind over `TxSink`, a call through the
  buffer's table per byte) are gone, so each kind's encoder is one copy, over the layout, in every
  build. `Layout`'s `SceSink` writes a generated writer's VLE by the layout's one VLE
  (`write_vle_inner`), and `lent_layout` is compiled wherever `LentDeclaration` is. Tests:
  `lent_control::tests::the_one_writer_of_a_declaration_writes_its_kind_alone` (now also: the
  declaration stored into the whole room of a slot keeps it alone, a slot it does not fit keeps
  nothing, a refused declaration leaves the vector empty; red if `encoded_len` counts another
  composition than `write_wire` stores, or `store_tx` keeps a refused one);
  `lent_layout::tests::a_vle_of_each_width_is_laid_out_as_the_codecs_sink_writes_it` (new: the
  16-, 32- and 64-bit VLE of a generated writer through the layout against `SliceSink`, in each of
  the three places; red if `write_vle_inner` lays out another value or a short one). Expected:
  codec -600 to -1,400 B in the twin (the measure's copies where the build counts by it, the per-byte
  calls of 4,091 B), -300 to -700 B in the client (its four kinds: keyexpr, final, undeclarations of
  a keyexpr and a subscriber), the declare's send Ir lower or equal (stores into a window where each
  byte was a call), receive Ir unchanged.
- **F2, the entry it left.** `Layout::zbuf_entry` laid out a reply's ZBuf extension entries for
  the hand layout F2 retired; with the reply on the generated writer nothing called it, and a build
  with `codec-response` refused it as dead code. It and its test are gone; every other item of
  `lent_layout` is reached from `store_tx` or the layout's `SceSink` impl, which every caller
  (`lent_response`, `lent_request`, `LentDeclaration::write_wire`) calls under the module's own
  cfg. Expected: no bytes (a dead item), `lent_layout::` 7 tests in every build.

- **F4, read: taken by F3.** The `DeclKexprWire`, `DeclTokenWire` and `DeclSubscriberWire`
  bodies over `TxSink` of section 1.1 are `write_source::<DeclXIn<Lent>, TxSink>`: the body
  writers `DeclareWire::encode_source` calls for a `DeclarationOf<DeclX>`, whose body is the
  kind's lent value. Their one caller in a build with no heap was `WriteDeclaration` over
  `TxSink`, which F3 replaced by `LayDeclaration` over `Layout`; a grep of the session crates
  and the C ABI engines finds no other writer of a `Declare` in such a build (the owned
  `DeclareOwned` items of `multicast_tx` and `frame_encode` are `alloc`'s, measured and written
  by the owned form). So F4 has no code of its own. Expected in the next explain run: no
  `write_source::<_, TxSink>` of a declaration kind, and `write_source::<_, Layout>` once per
  kind the build declares, in both cases; if one is still there, its caller is the finding.

- **F5, the push.** A Put or a Del from its parts is laid out by the codec's generated
  `PushWire::write_source` over the codec's `PushParts` (`lent_push::lay_push`, out of line),
  into `Layout`, and stored by `store_tx` (in turn for a buffer with no window):
  `write_plain_put` and `write_publication` take the transmit sink (`&mut TxSink<'_>`, their
  callers' one sink) and are no longer generic. The hand writer (`write_push`, the `Head`
  staging list and its `SceSink`, `BodyParts::refused`) is gone: a field past its bound is
  refused by the parts' construction (`codec_owned::sent`), nothing laid out. `PutHead::new`
  lays out the Put with no payload and keeps all but its last byte (the zero length), so the
  head is the same writer's. The identity body (`IdentityBody`), the chain compaction
  (`filled`) and the unused entry (`UNUSED_ENTRY`) move from `lent_response` to
  `lent_layout`, shared by the reply and the push; `lent_layout` is compiled for
  `codec-push` with `alloc`. Kept: `plain_put_len` / `publication_len` (the arithmetic length
  of a plain Put, the send's size hint on the publish path, held equal to the stored bytes by
  the tests), and `PutHead::write` (a copy of the head, no codec writer). A publication that
  starts a timestamp stack (`pubsub-ts-stack`) encodes the stack's body into a vector to hand it
  as the extension's bytes, as the owned builder does, until SCE R1. Tests:
  `lent_push::tests` as before against the owned builders (`a_publication_written_from_its_parts_is_the_owned_builders_bytes`,
  red if `lay_push` drops a field, orders the chain otherwise, or names the attachment's id of
  the other arm; `the_direct_writer_is_the_codecs_bytes`, red if the key's arm or the QoS entry
  differs; `a_put_written_from_its_head_is_the_direct_writers_bytes`, red if `PutHead::new`
  keeps a byte more or less than the head); new
  `a_plain_publication_is_stored_whole_into_a_slot_or_not_at_all` (red if `store_push` keeps the
  room of a slot past the Put or the part of one that does not fit) and
  `lent_layout::tests::an_identity_body_is_its_nibble_its_zid_and_its_numbers` (expected bytes);
  the two tests of `Head` are gone with it. Expected: codec -700 to -1,200 B in the twin and the
  client where they publish (`write_push::<TxSink>` 1,767 B and `Head`'s writes against one
  generated Push writer over `Layout`); receive Ir unchanged. To be read: the publish's send Ir
  in a heap build whose buffer is a vector (no lending), where a Put is now counted by the
  layout and then stored into a window, where `write_push` appended once; and `Layout::count`'s
  per-byte cold call (`past`), which a count reaches for every byte.

- **F5, the interest and the final.** An Interest written from its parts is written by one body,
  `lent_control::InterestOf` (`WireWrite`, out of line), which stores the lent Interest's
  generated writer over `Layout` by `store_tx`; the link's lend-only send
  (`dispatch_interest_lent`) and the group's (`multicast_tx_interest`) hand it, where each
  wrote `interest.encode` over `TxSink` in a closure of its own. `ResponseFinalOf` stores the
  final over `Layout` the same way, and `response_final_len` counts it by `Layout::count` in
  place of `ResponseFinalWire::measure` (the count's own copy of the writer over `CountSink`).
  So `lent_layout` is compiled in every build with the storage profile (`lib.rs`: its cfg is
  `storage-profile` alone). `Retract::tell` (C ABI engine) is a dispatch over the link's senders,
  whose declaration and Interest writers are now these bodies; it has no writer of its own to
  move. Tests: `lent_control::tests::the_one_writer_of_an_interest_writes_the_borrowed_interests_bytes`
  (new; red if `InterestOf` lays out another message than its own, or its count differs from its
  store) and `the_one_writer_of_a_final_writes_the_borrowed_finals_bytes` (now also
  `response_final_len` against the stored bytes; red if the count's composition differs).
  Expected: codec -150 to -500 B in the twin (the Interest writer over `TxSink`, 694 B, and the
  final's over `TxSink` and `CountSink`, against one copy each over `Layout`), the client alike
  where it asks an Interest; receive Ir unchanged.

- **RD1.** The admission rule is a chain hook, `ext_admit::Judging`: the generated read shows it
  each entry right after reading it; an entry whose header the rule's screen passes is read past,
  one it cannot pass is decoded from the shown bytes and judged by the rule's one body
  (`judge_one`), and the verdict is the one `judge_entries` gives the chain (the first answer,
  else the end of a chain against the carrier's space, admissible with no chain). It admits every
  entry, so a decode error stays the decode's and a refusal is the verdict's, read after the
  decode as before. A ResponseFinal is read as `ResponseFinalView::decode_with` with it
  (`read_response_final`) and handed to the dispatch as the view (`WalkedRecord`,
  `LentRecord`, `InPlaceRecord::response_final`; every consumer reads `request_id`, a `u32`
  in both forms); `response_final_view_admission` is gone, and the stats class reads the chain's
  QoS by the view's walk. A final whose chain is longer than the node's capacity is now read, as
  the owned walk reads it, where the lent form refused it. Tests:
  `ext_admit::tests::the_judging_hook_gives_the_verdict_the_rule_gives_the_chains_own_walk` (new;
  red if the hook's `answer.is_none()` guard goes (a later offender would replace the first:
  `0x9E, 0x1F` gives `0x1F`), if `judge_shown` answers nothing (`0x1F` admitted), or if
  `chain` is not set (an unnamed carrier's chain would be admissible, not unjudged)); the lent
  walk's `a_mandatory_extension_nobody_defines_refuses_each_control_kind_as_the_owned_walk_does`
  and `declare::lent_tests::a_lent_response_final_ends_the_pending_get_as_the_owned_one_does` as
  before. Expected: -100 to -400 B where a build reads finals (`rx-response` with
  `rx-lent-control`), receive Ir of a final lower, of a data record unchanged.

- **RD2, the Oam.** An Oam is read as `OamView::decode_with` with `Judging` against the Oam's
  space (`read_oam`) and handed to the walk as the view (`WalkedRecord::Oam`, which only the
  counters' class reads, by the view's walk of the chain); `oam_view_admission` is gone and
  `Judging` is compiled where either reader is. The Interest is RD2's rest: its consumers include
  the group's `multicast_reply_sink::asked_lent`, which waits for B2's owner. Tests:
  `ext_admit::tests::the_judging_hook_judges_an_oams_chain_against_the_oams_space` (new; red if
  `read_oam`'s carrier were another's, which this test does not reach, or the hook answered
  otherwise than the rule over the view's walk: `0x1E` admitted, or `0x0E` refused), and the
  lent walk's mandatory-extension test, whose `oam` case refuses as the owned walk does (red if
  `read_oam` judged against another space). Expected: -100 to -300 B where a build reads Oams
  lent (`rx-control`, `rx-lent-control`), receive Ir of an Oam lower, of a data record unchanged.

- **RD5, the handshake chains.** `inbound::read_control` reads an Init, an Open, a Close and a
  KeepAlive as their views' `decode_with` with one hook, `ext_chain::HandshakeChain`, which the
  read shows each entry of the chain: the header rule's verdict, the patch level and the remote
  bound (`ChainAnswers::note_shown`, which decodes only an entry of their one identity, a z64 at
  id 0x7) and, on `session-slot`, the refusal of keeping an entry, held and answered by
  `finish` after the body's own refusals, in the decoder's order. `read_handshake_chain` and
  its walk over the view (each entry decoded a second time, through a trait object) are gone. An
  Init's region name is taken from the view at the last region entry the read showed
  (`finish_init`), so a chain without one is walked once. A build that keeps no chain lent
  every entry to see whether it refused; the lent form of an entry holds whatever the view read
  (its arms copy the view's fields, a destination of the view's own bounds), so the lend is gone
  and the read is the check. Tests: `control_read_tests::the_region_is_read_at_the_last_region_entry_the_read_showed`
  (new; red if `self.shown += 1` moves under the region's test, or `ChainAnswers::answers`
  stops naming the patch identity), `control_read_tests::an_entry_the_view_reads_is_lent_whole`
  (new; red if the lent form of an entry gains a bound the view does not apply, which would make
  the dropped lend a refusal again), and the reader-against-decoder oracle on every wire and
  prefix (`the_in_place_reader_agrees_with_the_decoder_on_every_wire_and_prefix`, the slot
  profile included) as before. Expected: -300 to -700 B in the client and the API twin
  (`read_walk` about 460 B, the four arms' `walked` set-ups, against one out-of-line
  `show` and the four views' reads instantiated with the hook); open Ir lower (one decode per
  entry where two were, a second only for a patch level, a bound or a kept entry); data path 0.
  The Join and the transport Oam keep `check_ext_chain` in this step.

## 6. Verification (the main session's)

Listed per step with the commit, in section 5.

- F1: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-response lent_layout::`
  (7 tests), `... --features codec-request lent_layout::` (6), `... --features codec-response,transport-fragmentation lent_response::`
  and `... --features codec-request,query-selector-parameters,query-value,query-source-info,query-attachment lent_request::`
  (as twin-query section 5 counts them); clippy of `wz-session-core` with `--features codec-response --all-targets`
  and `--no-default-features --features alloc,codec-request --all-targets`.
- F2: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-response,transport-fragmentation lent_response::`
  (8), `... --features codec-response,pubsub-timestamp,pubsub-attachment,reply-source-info,pubsub-encoding,query-reply-err,transport-fragmentation lent_response::`
  (10), `... --features shared-key-ids,codec-response lent_response::` (9); clippy of `wz-session-core`
  with `--features codec-response --all-targets`, with `--no-default-features --features alloc,codec-response --all-targets`
  and with `--no-default-features --features codec-response,transport-shm` (the parts' shared-memory arm);
  the group's reply: `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features group,codec-response,codec-response-final,liveliness-token group_drive::stage::`.
- F3: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-declare,declare-final,codec-response-final,declare-subscriber,tx-lend-only,transport-tx-lend lent_control::`
  and `... --features codec-declare,declare-final,codec-response-final,declare-subscriber,session-multicast,liveliness-token lent_control::`;
  `... --features codec-response lent_layout::` (8 tests then, 7 after the F2 entry fix); clippy of `wz-session-core` with
  `--no-default-features --features codec-declare,declare-subscriber --all-targets` (no heap, the
  layout compiled for the declaration alone), `--no-default-features --features alloc,codec-declare --all-targets`
  (no `LentDeclaration`, no layout) and `--features codec-declare,session-multicast --all-targets`;
  the group's declarations: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features group,app-transport,query,queryable tests::group::`.
- F2 entry fix: clippy of `wz-session-core` with `--features codec-response,transport-fragmentation --all-targets`
  and of `wz-capi-coop` with `--features group,app-transport --all-targets` (the two builds that
  refused `zbuf_entry`); `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-response lent_layout::`
  (7 tests).
- F5 push: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-push,pubsub-qos lent_push::`,
  `... --features codec-push,pubsub-qos,pubsub-timestamp,pubsub-encoding,pubsub-source-info,pubsub-attachment,transport-tx-lend lent_push::`,
  `... --features codec-push,pubsub-ts-stack lent_push::` and `... --features codec-push,pubsub-source-info lent_layout::`;
  `... --features codec-response,transport-fragmentation lent_response::` (the moved identity
  body); clippy of `wz-session-core` with `--features codec-push --all-targets`,
  `--features codec-push,pubsub-source-info,pubsub-ts-stack --all-targets`,
  `--no-default-features --features alloc,codec-push --all-targets` and
  `--features codec-response --all-targets`; the senders: `wz-capi-coop` with
  `--features group,app-transport` (`multicast_tx_publication`).
- F5 interest and final: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-declare,declare-final,codec-response-final,declare-subscriber,tx-lend-only,transport-tx-lend lent_control::`
  and `... --features codec-declare,declare-final,codec-response-final lent_control::`; clippy of
  `wz-session-core` with `--no-default-features --features storage-profile --all-targets` (the
  layout with the Interest writer alone), `--features declare-interest,tx-lend-only,transport-tx-lend --all-targets`
  and `--features codec-push,codec-response-final --all-targets`; the group's: `wz-capi-coop`
  with `--features group,app-transport --all-targets`.
- RD1: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,codec-response-final,rx-response,rx-lent-control,rx-control,codec-declare,declare-final ext_admit::tests::the_judging_hook`
  (1 test) and `... network_message::record_walk_tests::control::` (as before), and
  `declare::lent_tests::a_lent_response_final_ends_the_pending_get_as_the_owned_one_does` in the
  build that compiles `declare::lent_tests`; clippy of `wz-session-core` with
  `--features codec-frame,codec-response-final,rx-response,rx-lent-control --all-targets` and
  `--no-default-features --features storage-profile,session-multicast,codec-frame,codec-response-final,rx-response,rx-lent-control`
  (no heap: `Judging` without `alloc`); the consumers of `InPlaceRecord::response_final`:
  `wz-capi-coop` with `--features group,app-transport,query --all-targets`, `wz-session-mcu`
  and `wz-runtime-coop` (default).
- RD2 (the Oam): `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,codec-response-final,rx-response,rx-lent-control,rx-control,codec-declare,declare-final ext_admit::tests::the_judging_hook`
  (2 tests) and `... network_message::record_walk_tests::` (as before); clippy of
  `wz-session-core` with `--features codec-frame,rx-control,rx-lent-control --all-targets` (the
  Oam's reader without a final's), `--features codec-frame,rx-control,rx-lent-control,transport-stats --all-targets`
  (the counters' class) and `--no-default-features --features storage-profile,session-multicast,codec-frame,rx-control,rx-lent-control`.
- RD5 (the handshake chains): `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features storage-profile,session-unicast,codec-frame,codec-init-body,codec-open-body,codec-close,codec-keep-alive control_read_tests::`
  (`handshake-regions` is a default), the same with `,session-slot` (the kept-entry refusal),
  `... --no-default-features --features alloc,storage-profile,session-unicast,codec-frame,codec-init-body,codec-open-body,codec-close,codec-keep-alive control_read_tests::` (no regions) and
  `... --no-default-features --features alloc,storage-profile,session-unicast,codec-frame,codec-close control_read_tests::`
  (no answers: `note_shown` reads nothing); clippy of `wz-session-core` with each of those
  feature sets `--all-targets`; the consumers of `read_control`: `wz-capi-coop` with
  `--features group,app-transport --all-targets`.
