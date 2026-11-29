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

- **F2 to F5, W1: reverted, to return on the per-arm writers.** Main measured, against the base
  182,670 client / 658,075 API twin: F1 `5691748f3d` client 0, twin -3,907 (kept, in main's
  integration); F2 with F3 (`a676156928`) client +1,820, twin +2,794 on F1; F5 (`59f1beb635`)
  client +3,051, twin +1,183; W1 (`ec99fd0d74`, `Layout`'s stores out of line) took 1,485 off
  F5's client, leaving client 186,056 (+3,386) and twin 655,385 (-2,690, F1's gain less the
  rest). Each generated writer was instantiated once, over `Layout`, and the count pass reused
  its body; what grew is that a whole-message generated writer stores at every field of every arm
  its message has, where the hand writer stored what the build sends, and that F5 brought the
  layout into the client. F2 (`f705ccf74a`, `a676156928`), F3 (`7694f95022`, with F4's
  reading of it), F5 (`b1cc48e344`, `59f1beb635`, `d43dca23e4`) and W1 are reverted, with
  the tests that held the generated writers; the hand writers and their tests are back as at F1.
  They return when SCE's codec ADR lands with an entry point per arm of a message
  (`write_<message>_<arm>(sink, fields)`, the request answered as R6): a sender that knows its
  arm calls that one and the linker drops the arms nobody calls, the whole-message writer staying
  for code that holds a message value. With it come R1, R2, R4 and R5 (section 3), and the
  readers' steps (4.1), whose hook adds the entry readers once per hook type (RD1 +469 B in the
  twin, RD2 +469 B in the client, both reverted).

- **H1, RD5: the crate's one chain hook, first on the handshake read.** `ext_admit::ChainAdmission`
  is the one `ChainHook` type of the crate: one concrete type for every reader, told apart by the
  carrier it holds (a transport chain judged by its headers, as `judge_ext_chain` judges one), so
  the generated read tree (`walk_chain`, each view's `read_with`) is instantiated once for the hook
  whatever reads through it. The reverted RD1, RD2 and RD5 each paid for a hook type of its own
  (`Judging`, `HandshakeChain`); every reader below joins this one. `inbound::read_control` reads
  an Init, an Open, a Close and a KeepAlive by `decode_with` with it, which judges, answers
  (`ChainAnswers::note_shown`, the region by its place, `finish_init`) and holds the first refusal
  of keeping an entry (`session-slot`) in the one read; `ext_chain::read_handshake_chain` and its
  trait-object walk `read_walk` (423 B in the client explain) are gone, and the not-slot lend of
  each entry with them (a lend refuses nothing the view read). Expected: client and twin -100 to
  -300 each (`read_walk` and the four second walks inlined in `drive::read_control_in_place`,
  against one `walk_chain` body for the hook and `ChainAdmission::show`); in the client no
  `()` read of the four views remains (the owned `parse_unit` is not linked), so nothing is read
  twice. Receive Ir: the open lower (one walk of each chain, no second decode of every entry);
  data path 0. Tests (`inbound::control_read_tests`):
  `a_keep_alive_chain_is_judged_by_the_hook_as_the_rule_judges_its_headers` (red if the
  `self.answer.is_none()` guard in `ChainAdmission::show` goes),
  `the_region_is_read_at_the_last_region_entry_the_read_showed` (red if `self.shown += 1` moves
  under the region's test, or `ChainAnswers::answers` stops naming the patch level),
  `an_entry_the_view_reads_is_lent_whole` (red if the lent entry gains a bound the view lacks);
  the module's reader-against-decoder tests hold every wire and prefix as before.

- **RD1 on the one hook: a ResponseFinal read as its view.** `network_message::read_response_final`
  reads `ResponseFinalView::decode_with` with `ChainAdmission` (the carrier the final's space), and
  the record lends the view (`WalkedRecord`, `LentRecord`, `InPlaceRecord::response_final`); the
  lent decode into a list at the node's capacity and `response_final_view_admission`'s second walk
  are gone. The hook gains the judging of a chain that is not a transport one
  (`ChainAdmission::judge`: the entry decoded from the shown bytes, judged by `judge_entry`), compiled
  only where a reader of such a chain reads through the hook, so the client, which reads no final,
  links none of it. This is the reverted RD1 (`601e153d19`) on the one hook type: its +469 B in
  the twin was the second hook type's tree (`Judging`), which the twin no longer builds.
  Expected: client 0 (no final read); twin -100 to -400 (the lent decode and its walk, against the
  final's view read and the judging branch). Receive Ir: a final lower (no list filled, one walk);
  data path 0. Tests: `ext_admit::tests::the_chain_hook_gives_a_final_the_verdict_the_rule_gives_its_own_walk`
  (red if the `self.answer.is_none()` guard in `ChainAdmission::show` goes: the fourth case
  reports the later entry), `declare::lent_tests::a_lent_response_final_ends_the_pending_get_as_the_owned_one_does`.

- **RD2 (the Oam) on the one hook.** `network_message::read_oam` reads `OamView::decode_with` with
  `ChainAdmission` against the Oam's space and the record lends the view (`WalkedRecord::Oam`); the
  lent decode into node lists and `oam_view_admission`'s second walk are gone. The hook's judging of
  a non-transport chain is now compiled where a final or an Oam is read through it. This is the
  reverted RD2 Oam part (`7f4ec4f9ed`) on the one hook: its +469 B in the client was the first
  build of a hook type there (`Judging`'s `walk_chain` body and judging), where the client now has
  the hook from H1. What it cannot take alone: `read_chain_into` and `ExtEntryIn<Lent>::read_into`
  (287 B and 180 B in the client explain) stay while the Interest and the Declare are read lent.
  Expected: client -200 to -500 (`read_oam` 890 B against the Oam's view read inlined there and the
  judging branch of `ChainAdmission::judge`, about 150 B); twin -150 to -400 (the branch is the
  twin's since RD1). Receive Ir: an Oam lower; data path 0. Test:
  `ext_admit::tests::the_chain_hook_judges_an_oams_chain_against_the_oams_space` (red if
  `self.answer = self.judge(header, entry)?` in `ChainAdmission::show` stops asking the rule).

- **RD2 (the Interest) on the one hook.** `network_message::read_interest` reads
  `InterestView::decode_with` with `ChainAdmission` against the Interest's space, and the record
  lends the view (`WalkedRecord::Interest`, `LentRecord::Interest`, `InPlaceRecord::interest`);
  `interest_view_admission`'s second walk and the lent decode into node lists are gone. The
  receivers read the view: `observer` (a queryables interest), `pubsub` (a subscribers interest),
  `declare::local_token` (a tokens interest), the stats class (the chain's own walk,
  `ext_view::walked`), and the group's `multicast_reply_sink::asked_lent`, whose change is its
  parameter's type and the arm's name alone (its reading is B2's). Keys are resolved by
  `wireexpr_resolve::resolve_wireexpr_viewed` and `resolve_wireexpr_viewed_over` (new, the own
  space given apart), the arm copied into the codec's variant as the Request's read does. The
  senders that write an Interest from its parts (`session_actions::dispatch_interest_lent`,
  `multicast_tx::multicast_tx_interest`) keep the lent builder form: they write, not read. The
  cfg of the hook is the Oam's, so it is not widened. What it cannot take alone: `read_chain_into`
  and `ExtEntryIn<Lent>::read_into` stay while the Declare is read lent (RD3). Expected: client
  and twin -100 to -400 each (`InterestIn<Lent>::read_into` with its body and the chain's fill,
  and `interest_view_admission`'s walk, against `InterestView::read_with::<ChainAdmission>` with
  its body's and wireexpr's reads); if `WireexprView::read_with::<ChainAdmission>` is a new instance
  it can eat the gain, which RD3 then takes back with the Declare's lent wireexpr read. Receive Ir:
  an Interest lower (no list filled, one walk); data path 0. Tests:
  `network_message::record_walk_tests::control::an_interests_node_id_is_judged_against_the_interests_space_as_the_owned_walk_judges_it`
  (new; red if `read_interest` judges against another carrier than
  `ChainAdmission::new(C::Network(N::Interest))`), `...::a_mandatory_extension_nobody_defines_refuses_each_control_kind_as_the_owned_walk_does`
  (red if `admit_lent(hook.verdict())` in `read_interest` stops refusing), and
  `declare::lent_tests` (the lent Interest answered as the owned one, now from the view).

- **RD6: a group's step past a control message by the link's one control read.** In a build with
  the session's reader of a control message (`inbound::read_control`: `alloc` with
  `session-unicast`), the walk of a group datagram (`multicast_rx::multicast_message_len`)
  steps past a Close, a KeepAlive, a transport OAM, an Init and an Open by that reader
  (`multicast_rx::control_message_len`), which it already took for an Init and an Open; the
  second read of the first three (`inbound::control_extent`: each message's view read with no
  hook, its chain walked again by `judge_stepped_chain` or `check_ext_chain`) is compiled only
  in a build without that reader. The two readers answered the same extents and refusals, both
  being the owned decode's (`parse_inbound_consuming`), which the module's tests hold. Expected:
  twin -400 to -900 (the twin's `TransportCloseView::decode` 281 and
  `TransportKeepAliveView::decode` 252, unhooked copies beside `read_control`'s hooked reads,
  and the chain re-walk of each, inlined in the walk); client 0 (no group). Receive Ir: a group's
  Close, KeepAlive and OAM read once, by the hooked view; data path 0. Tests
  (`multicast_rx::control_extent_tests`): every case now runs through `control_message_len` in a
  build with the reader, and `control_extent`'s own asserts only in one without;
  `a_keep_alive_and_an_oam_whose_chain_is_cut_end_the_walk_as_their_decode_refuses_them` (new;
  red if `control_message_len` reports an extent for a read `read_control` refused), and
  `a_close_and_a_keep_alive_are_stepped_over_as_far_as_their_decode_reads` with
  `a_close_with_a_byte_string_extension_is_stepped_over_as_its_decode_reads_it` (red if
  `.map(|(_, used)| used)` gives another extent than the owned decode's).

- **W2: a declaration's envelope as its one entry.** `DeclarationOf`, the form every
  `LentDeclaration` arm composes and `DeclareWire::encode_source` writes, holds the envelope's
  one `ext_qos` entry as `Option<ExtEntry>` (`None` for the token reply's envelope, which carries
  none), walked by `BoundedIter::new` over that one entry, where it
  held a list of the codec's capacity (`Bounded<HeaplessVec<ExtEntry, 8>>`) that each of the
  thirteen arms built by `Bounded::one` and moved with the declaration. The walk yields the same
  item type (`&ExtEntryIn<Lent>`), so the one `write_envelope` instance is the same; the bytes are
  the same. Expected: twin -300 to -800 (`LentDeclaration::write_wire`: 2,772 B of composer lines
  and 418 B of `sce_forge_runtime::bounded` lines, the list's building inlined in each arm), client
  -200 to -600 (its `write_wire` 2,294 B); each declaration's frame smaller by seven entries.
  Receive Ir 0; a declaration's send a little lower. Test:
  `lent_control::tests::a_declarations_envelope_is_its_one_qos_entry_and_not_a_list` (new; red if
  the envelope is held as a list again, by its size against a body and the list, or if the entry
  written is not the lent `Declare`'s envelope, with and without an interest id); the module's
  writer-against-builder tests hold every kind's bytes as before.

- **RD7: a refused JOIN or OAM read once.** `inbound::refuse_join` and `refuse_oam` (the
  participant's in-place read and its read into the receive's slot), the OAM arm of
  `control_extent` (now `refuse_oam` itself, of which it was a copy) and the heap arm of
  `judge_stepped_chain` walked the chain a second time after the view's read, lending each entry
  (`ext_chain::check_ext_chain`). That walk refuses nothing: an entry the view read is lent whole
  (`an_entry_the_view_reads_is_lent_whole`) and the owned decode stores it on the heap, which
  refuses no body. The walk and `check_ext_chain`, `check_walk` and `lend_entry` are gone; no
  hook replaces them, since a message refused whatever it says has no verdict to read and no
  entry to keep, and a hook would add a call per entry for neither. Expected: client -100 to -250
  (`check_walk` 88 and the entries' second read through `ExtEntryView::read_with::<()>` in
  `refuse_oam`), twin -100 to -300 (`check_walk` 70, the Join's and the OAM's second walks).
  Receive Ir: a refused JOIN or OAM lower (one read of its chain); data path 0. Test:
  `inbound::control_read_tests::the_in_place_reader_agrees_with_the_decoder_on_every_wire_and_prefix`
  over two new wires, an OAM and a JOIN whose chain holds every entry shape (`every_entry_shape`:
  a unit, a z64, ZBufs of 0 and 300 bytes, an encoding no extension names), held on every prefix
  to the owned decode, which keeps every entry (red if the slot or in-place read refuses, or
  reaches, other than that decode).

- **RD4, the Push (the wz half, on `codec-forge-rd4-pin`; needs the SCE pin of the codec ADR).**
  Written against the chain hook as the SCE codec decision accepts it, which the pinned runtime
  does not have, so the branch does not build until the pin moves and its code is regenerated.
  The form assumed, held in the one impl block that names the trait
  (`impl ChainHook<'a, ExtEntryView<'a>> for ChainAdmission<'a>`):
  `trait ChainHook<'f, E> { fn entry(&mut self, site: ChainSite, entry: &E, bytes: &'f [u8])
  -> Result<(), EntryRefused>; }`, implemented by `()` for every `E`; a view's
  `decode_with<H: ChainHook<'a, ExtEntryView<'a>>>`; `walk_chain` showing the entry its walk
  decoded with its bytes for the frame's lifetime, and the chain rule's constant site (`C::SITE`).
  If the accepted spelling differs (a generic method, a site number), the impl block and the three
  site constants are what change. What it does:
  - `ChainAdmission` judges each chain against its own space (`carrier_at`: the Push's own chain,
    a Put's and a Del's by their sites), in the order the read shows them, the first chain that is
    not admissible being the message's verdict, as `then_judge` orders a held message's chains; a
    Put's first shared-memory marker is judged by the marker's own header and kept nothing of; an
    entry is judged from the read's decode (`JudgedEntry::of`), not decoded again, and a handshake's
    answers read it the same way (`ChainAnswers::note_shown` takes the view).
  - `ChainAdmission::push` keeps the entries a Push's delivery reads (`PushExts`) from that decode.
  - `push_read::read_push` is `PushView::decode_with` with that hook; the owned parse is the same
    read and `PushView::into_builder`. Gone: the hand reads of a Push's body (`read_push_view`,
    `read_body`), `PushExts`' sink, the owned parse's sink (`Owning`, `PutKept`). `body_read`'s
    Put and Del readers are the Response's and the Request's alone; the plain lane keeps the
    envelope read (`read_envelope`), since no generated read stops at a body's header.
  Expected (est., to measure after the pin): twin -1,500 to -3,000 (`read_push` 3,001,
  `read_chain::<PushExts>` 1,522 and the Push's instances of the Put and Del readers, against
  `PushView`'s, `MsgPutView`'s and `MsgDelView`'s hooked reads); client -800 to -1,800. Receive
  Ir: a Push about as before (one decode of each entry, the site folded), to be read. Tests
  (`push_read::tests`, as before over every shape, cut and damaged byte, now through the
  generated read): `every_identity_on_each_chain_is_judged_against_that_chains_space` (new; red if
  `carrier_at` names no body site, or a body's verdict replaces the Push's own), and the delivery's
  kept entries against the walks of the view on every shape, a refused Del included.

- **RD4, the Response and the Request (on `codec-forge-rd4-pin`; needs the SCE pin).** The hook
  gains the Reply's, the Err's and the Query's sites (`body_chain`), a second impl for the Query's
  entries (`ChainHook<'a, QueryExtEntryView<'a>>`, judging through the entry type's
  `ext_view::ExtEntryView`, kept out of line in `show_query`), and a chain no rule judges
  (`current: None`): a Request's Put or Del in a build without `request-put-del`, which
  `read_request_view` answers `Unjudged` past the Request's own chain, as the owned rule does.
  `read_response_view` and `read_request_view` are `decode_with` with the hook; gone: their hand
  reads of the envelope, the Reply and the body, the Request's second walk in a build without
  `request-put-del`, and `body_read`'s Put and Del readers, chain sink and `InPlace`.
  `body_read` is the plain lane's envelope and payload reads alone (`alloc`, `codec-push`).
  Expected (est.): twin -1,500 to -2,800 (`read_response` 1,809, `read_request` 1,221, the Put and
  Del readers' instances 1,153 and 658, against the generated Response, Reply, Err, Request and
  Query reads with the hook); client 0 to -300 (it reads no Response or Request). Tests: the two
  modules' tests, as before over every shape, cut and damaged byte, now through the generated read
  (red if a body's site is missing from `ChainAdmission::carrier_at`); the Request's refusal count
  reads 1 without `request-put-del` (the Put's and the Del's chains are not judged there).

- **F2 again, on the arm's entry (SCE codec ADR 0171, decisions 1 and 2).** `ResponseWriter`
  describes a reply as the codec's envelope parts (`ResponseEnvelopeParts`) and its arm
  (`ArmParts`: a Reply over its Put or Del, or an Err), and `write_layout` hands them to that
  arm's entry, `ResponseWire::encode_codec_zenoh_reply` or `encode_codec_zenoh_err`, into
  `Layout`. The hand layout (`BodyView`, `BodyExtras`, `write_encoding`, `direct_bounds`) is
  gone, as in the reverted F2; what differs is that no whole-message writer is called, so a build
  without `query-reply-err` calls no Err entry and holds no Err writer, and the default arm's
  writer is compiled nowhere. `Layout` writes a generated writer's VLE by its one loop
  (`write_vle_inner`), and `zbuf_entry` goes with its last caller. Expected: twin -500 to
  +300 against the hand layout (the generated envelope, Reply, Put, Del writers over one sink,
  which write the arms the hand layout skipped: consolidation, the Reply's own chain, a Put's
  shared-memory arm); client 0 (it sends no reply). Tests: `lent_response::tests` hold the
  entry's bytes against the owned path (`a_reply_is_written_as_the_owned_path_writes_it`,
  `an_err_is_written_as_the_owned_path_writes_it`) and against the whole-message writer over
  another sink (`encode_generic`, red if `write_layout` hands an arm the envelope of another, or
  `with_envelope` drops the chain); `lent_layout::tests::a_vle_of_each_width_is_laid_out_as_the_codecs_sink_writes_it`
  (red if `write_vle_inner` lays out another value than it is handed).

- **F5 again, the publication on the arm's entry, with W1.** `lent_push::lay_push` describes a
  Push's envelope as `PushEnvelopeParts` (the key, the QoS and the timestamp stack on the outer
  chain) and hands it with the body's parts to `PushWire::encode_codec_zenoh_msg_put` or
  `encode_codec_zenoh_msg_del`, into `Layout`; `write_plain_put`, `write_publication` and
  `PutHead::new` lay out through it, and `store_push` stores it by `lent_layout::store_tx`. The
  hand writer (`write_push`, `Head`) is gone, as in the reverted F5; the identity body and the
  chain helpers (`IdentityBody`, `filled`, `UNUSED_ENTRY`) are `lent_layout`'s, shared with
  the reply; every store of `Layout` is out of line (W1). What differs from the reverted step is
  that the writer of the arm a tag no arm names is read as (`encode_default`) is called nowhere,
  and the Push's envelope is written by its one `write_envelope` for both arms. Expected: client
  and twin to be measured against F2 (the reverted step measured client +3,051 and twin +1,183
  with the whole-message writer, W1 -1,485 in the client). Tests: `lent_push::tests` (every
  shape against the owned builders, the count against the bytes, a refused field keeping nothing),
  `session_actions`'s lent frame tests (`WRITER_RUNS`), `lent_layout::tests::an_identity_body_is_its_nibble_its_zid_and_its_numbers`
  (red if `IdentityBody::new` writes a sequence number for a responder).

- **F5's Interest and final again.** `lent_control::InterestOf`, the one writer of a lent
  Interest a link (`dispatch_interest_lent`) and a group (`multicast_tx_interest`) send, stores
  it over `Layout` (`store_tx`); `ResponseFinalOf` does the same, and `response_final_len` is
  the final run into `Layout::count`, so the codec's writer of each is one copy, over the layout,
  for its count and its store. `lent_layout` is compiled wherever the storage profile is.
  Neither codec has a variant, so no arm entry is involved. Tests:
  `lent_control::tests::the_one_writer_of_an_interest_writes_the_borrowed_interests_bytes` (new;
  red if `InterestOf` lays out another Interest than it holds) and
  `the_one_writer_of_a_final_writes_the_borrowed_finals_bytes`, which now holds
  `response_final_len` to the bytes (red if the count runs another final).

- **F6, interim, on R2 and the arm's entry.** `RequestWriter::write_layout` hands the envelope as
  `RequestEnvelopeParts` (the key, the QoS, the target, the timeout, the timestamp stack) and the
  Query as `GetQuery`, a `QuerySource` of the module's own, to
  `RequestWire::encode_codec_zenoh_query`, into `Layout`. `GetQuery` presents the parameters
  and the `_anyke` flag as one `Gathered` run, and each ZBuf entry of its chain (`GetEntry`,
  `GetBody`) as the run of slices it lies in: the value as its encoding head, its schema and its
  payload, the source info as its identity body, the attachment as itself; nothing is copied
  together. The hand layout (the header flags, `continued`, `BodyExtension`, `checked_body`,
  `write_body`) is gone; the bounds are the parts' construction. Interim: the value's encoding
  head (the id word and the schema's length) is still laid out here, because every ZBuf entry of
  a Query is one codec (`query_value_zbuf`) and an R1 description of the value's body would
  misread the attachment and the source info; it goes when the Query's entries are told apart by
  their id (SCE, ADR 0100 sections 1.1 and 1.2, in progress). `lent_layout::filled` is generic
  over the entry. Expected: twin -1,000 to -2,000 against the hand layout (to be measured); client
  0 (it sends no get). Tests: `lent_request::tests` as before, against the owned builder for
  every key, envelope extension and body extension, refusals before a byte is written, the count
  against the bytes (red if `GetQuery` presents the parameters without the flag, or an entry's
  run leaves a slice out).

## 6. Verification (the main session's)

Listed per step with the commit, in section 5.

- F1: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-response lent_layout::`
  (7 tests), `... --features codec-request lent_layout::` (6), `... --features codec-response,transport-fragmentation lent_response::`
  and `... --features codec-request,query-selector-parameters,query-value,query-source-info,query-attachment lent_request::`
  (as twin-query section 5 counts them); clippy of `wz-session-core` with `--features codec-response --all-targets`
  and `--no-default-features --features alloc,codec-request --all-targets`.
- H1/RD5: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,session-unicast,codec-init-body,codec-open-body,codec-close,codec-keep-alive control_read_tests::`
  (default features, `handshake-regions` among them), the same with `session-slot` added, and with
  `--no-default-features --features alloc,codec-frame,session-unicast,codec-init-body,codec-keep-alive`
  (no regions); clippy of `wz-session-core` with each of those `--all-targets`.
- RD1: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,codec-response-final,rx-response,rx-lent-control,session-unicast ext_admit::tests::the_chain_hook`
  (1 test) and `... declare::lent_tests::a_lent_response_final` (1); clippy of `wz-session-core` with
  those features `--all-targets`, and with `--no-default-features --features session-slot,session-multicast,codec-frame,codec-response-final,rx-response,rx-lent-control`
  (the hook without a handshake reader).
- RD2 (Oam): `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,rx-control,rx-lent-control,session-unicast ext_admit::tests::the_chain_hook`
  (1 test without `codec-response-final`, 2 with it); clippy of `wz-session-core` with those features
  `--all-targets`, and `--no-default-features --features session-slot,session-multicast,codec-frame,rx-control,rx-lent-control`.
- RD2 (Interest): `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,codec-declare,declare-final,codec-response-final,rx-control,rx-response,rx-lent-control,session-unicast record_walk_tests::control::`
  (the module's tests, one more than before), `... declare::lent_tests` with the features the module
  already needs, and `... observer::`; clippy of `wz-session-core` with those features
  `--all-targets`, `--no-default-features --features session-slot,session-multicast,codec-frame,rx-control,rx-lent-control`,
  and the pico client and API twin images (`wz-capi-coop`), which read Interests lent.
- RD6: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features session-multicast,session-unicast,codec-join,codec-frame,codec-close,codec-keep-alive,storage-profile,codec-init-body,codec-open-body control_extent_tests::`
  (8 tests: the reader's family), and `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --no-default-features --features alloc,session-multicast,codec-join,codec-frame,codec-close,codec-keep-alive,storage-profile control_extent_tests::`
  (6 tests: the view's family, no `session-unicast`); clippy of `wz-session-core` with each of
  those feature sets `--all-targets`, and the API twin image (`wz-capi-coop`, its group).
- W2: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-declare,declare-final,codec-response-final lent_control::tests::`
  (the module's tests, one more than before), and the same with `declare-subscriber,declare-queryable,liveliness-token,tx-lend-only`
  added; clippy of `wz-session-core` with each `--all-targets`, and the pico client and API twin
  images (`wz-capi-coop`), whose declarations are all written by `LentDeclaration`.
- RD7: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-frame,session-unicast,codec-init-body,codec-open-body,codec-close,codec-keep-alive,codec-join control_read_tests::`
  (the module's tests, as many as before, over two more wires), the same with `session-slot` added,
  and `... --features session-multicast,codec-join,codec-frame,codec-close,codec-keep-alive,storage-profile control_extent_tests::`;
  clippy of `wz-session-core` with each `--all-targets`, and `--no-default-features --features alloc,session-multicast,codec-join,codec-frame,codec-close,storage-profile --all-targets`
  (`judge_stepped_chain`'s heap arm); both images.

## 7. The codec area re-priced by body (twin, main's bodies file of 2026-11-29)

Read from main's per-body file of `pico-api-coop-nostd` (tab-separated bytes, area, owner, body;
the rows of area `codec`): 68,484 B in 555 rows over 185 bodies, against zenoh-pico's 36,707
(section 1); the client's file reads 30,109. The image is main's, so it holds none of H1, RD1,
RD2 or RD6 (this branch) nor the receive-walk lane's RD3 (`capi-c-engine-1128`, `8ba8c91b1c`).
A row's owner is the module its lines come from; a body is summed over its owners.

| kind | twin B | bodies (B) | a second statement of | step, owner, waits on |
|---|---:|---|---|---|
| hand data readers | 12,222 | `read_push` 3,001, `read_chain::<PushExts>` 1,522, `read_response` 1,809, `read_request` 1,221, `read_put::<InPlace>` 1,153, `read_chain::<InPlace>` 658, `pull::lend_body` (seven) 1,219, `walk_records` 363, the query's in-place reads 743 | the generated `PushView`, `ResponseView`, `RequestView` reads | RD4, this lane; SCE R4, R5 |
| generated body views read with no hook | 2,464 | `QueryExtEntryView::read_with::<()>` 855, `QueryView::read_with::<()>` 675, `ErrView::decode_into` 555, `MsgDelView` 266, `walk_chain::<Query..>` 113 | the same bodies read through the one hook once RD4 reads the envelope so | leave with RD4 |
| lent control readers | 9,090 | `read_declare` 2,856, `walk_lent_payload::<DirectSink>` 1,934 (the lent Declare's receivers), `read_interest` 874, `read_oam` 765, `read_response_final` 599, `resolve_ext_keyexpr_in` 342, `read_chain_into` 265, the lent bodies' `read_into` | the generated views with the one hook | RD1, RD2 (this branch), RD3 (receive-walk lane) |
| transport control reads | 10,798 | `inbound::read_control` 2,803, `ext_chain::read_walk` 371, `TransportOamView::decode` 459, `TransportCloseView::decode` 281, `TransportKeepAliveView::decode` 252, `check_walk` 70, the engine's control drive | Close and KeepAlive: `read_control`'s hooked reads; `read_walk`: the hook | H1 (`read_walk`), RD6 (the group's unhooked Close and KeepAlive reads and their chain walks); the OAM's read is `refuse_oam`'s alone and stays |
| owned group reply writers | 5,415 | `multicast_tx::ReplyBody::write_wire` 3,013, `MsgPutWire::write_source::<MsgPutIn<Heap>, TxSink>` 1,182, `ReplyWire` over `Heap` 744, `ResponseWire::write_envelope` over `Heap` 204, `ExtEntryWire` over `Heap` 165, `WireexprWire` over `Heap` 107 | the unicast writers of the same messages, `ResponseWriter` and `LentDeclaration` | below; B2 and TR2's files; no SCE wait |
| declaration writer | 4,697 | `LentDeclaration::write_wire` 3,939, its lent bodies out of line (`DeclTokenWire` 260, `DeclKexprWire` 252, `DeclareWire::write_envelope` 246) | none | one writer; smaller only with per-arm writers (R6) |
| reply writer | 4,341 | `ResponseWriter::write_layout` 2,483, `::new` 683, `BodyExtras::write_chain` 421, `direct_bounds` 418, `multicast_tx_reply_parts` 336 | the generated `ResponseWire` | F2; SCE R1, R6 |
| get writer | 3,594 | `RequestWriter::write_layout` 1,850, `checked_body` 648, `encode_tx` 480, `measured` 448, `encoded_len` 168 | the generated `RequestWire` | F6; SCE R1, R2, R6 |
| push writer | 2,024 | `write_push::<TxSink>` 1,156, the group's and the link's publish 586, `write_publication` 232 | the generated `PushWire` | F5; SCE R1, R6 |
| handshake and fragment writers | 2,206 | `encode_init_into` 651, `project_parts` 262, `encode_open_head_into` 213, the fragment header and window 797 | none | L2's |
| Interest, final, retraction | 1,733 | `InterestWire::write_source::<InterestIn<Lent>, TxSink>` 731, `Retract::tell` 684 and `told` 167 (the retraction senders inlined), `ResponseFinalOf` 151 | none | none |
| extension entry writers | 952 | `write_parts_in::<SliceSink>` 484, `write_parts_in::<TxSink>` 182, `write_source_in::<&ExtEntryParts, TxSink>` 146, `write_source_in::<&ExtEntryIn<Lent>, TxSink>` 140 | one entry writer per sink and per source form (the last two also in the client, 149 and 141) | the slice sink is the named key's ZBuf body made apart (R1); the two sources become one when the envelope and the Interest are written from parts (R6) |
| group reads | 2,394 | `GroupRun::step` 1,494, `JoinIn<Lent>::read_into` 531, `TransportJoinView::decode` 369 | the Join read lent and as its view | B2 |
| rule, runtime, keyexpr matching, other | 6,554 | `judge_entry` 953, SCE primitives 953, the generated keyexpr matchers 941, scouting's `HelloTable::stage` 709, `InitBodyIn<Lent>::read_into` 770 and `OpenBodyIn` 172 (the transport views' own body reads, not a second read) | none | none |

**Corrected: F4 has no target in the twin.** The lent `DeclKexprWire`, `DeclTokenWire` and
envelope writers are `LentDeclaration`'s own bodies (its `DeclarationOf<'a, DeclKexpr<'a>>`
composes the lent kinds), not a second form of a declaration: no sender in the twin writes a
lent `Declare` value.

**The owned group reply writers, the largest wz-side duplicate.** The group's stage writes every
reply through `MulticastReply::encoded` (`crates/wz-session-mcu/src/group_drive/stage.rs` @
`reply.encoded(`), whose `Response` arm (a reply a handler built owned,
`crates/wz-session-core/src/multicast_reply_sink.rs` @ `fn send_response(&self, response:`)
goes to `MulticastTxReply::encoded` and `ReplyBody`
(`crates/wz-session-core/src/multicast_tx.rs` @ `struct ReplyBody<'a>(MulticastTxReply<'a>);`),
which matches the owned `Response` and the owned `Declare` in one body: so every generated
writer over `Heap` is linked in a lend-only image, beside `ResponseWriter` and
`LentDeclaration`, which write the same messages for a link and, through
`MulticastReply::Parts` and `DeclarationReply`, for the group. The structure: the group's sink
takes a reply as its parts and a declaration as its writer's arguments only, an owned reply is
handed as parts where a heap handler built it (or its arm gated to builds whose handlers build
owned replies), and `ReplyBody` leaves the lend path, the owned item (`to_item`) staying for a
backing that queues owned items. Expected: twin -3,000 to -5,400; client 0. The files are B2's
(`multicast_reply_sink`) and TR2's (`multicast_tx`, its owned emit TR2c): main to assign.

**What the wz-side steps reach.** From 68,484: the owned group writers (-3,000 to -5,400), RD1 to
RD3 (-1,000 to -2,500), RD6 (-400 to -900) leave about 60 to 64 KB with no SCE answer; RD4 with
R4 and R5 (-2,000 to -4,200) and the writer steps on R1, R2 and R6 (-2,750 to -6,900) about
49 to 59 KB. What stays above zenoh-pico's 36,707 after those is the generated views' own reads
and the hand dispatch over them, which this table does not yet split.

### 7.1 Generated reads and writes against the hand code above them

Each row of the per-body file names the module its lines come from, so a body splits into
lines of the generated codec and the SCE runtime (`wz_codecs::*`, `sce_forge_runtime::*`) and
lines written by hand (`wz_session_core::*` and the crates above it). The twin's codec area is
35,127 B generated or runtime and 33,357 B by hand.

| kind | twin B | generated or runtime | hand | the hand part is |
|---|---:|---:|---:|---|
| hand data readers | 12,222 | 3,458 | 8,764 | the dispatch over each Push, Response and Request read by hand (`body_read`, `push_read`, `response_read`, `request_read`, `pull`, the rule's walks): RD4 |
| transport control reads | 10,798 | 4,404 | 6,394 | `read_control`'s dispatch and the engine's control drive; H1 and RD6 take the second walks |
| lent control readers | 9,090 | 6,841 | 2,249 | mostly generated: the lent decodes into node lists that RD1 to RD3 replace by the views' reads |
| rule, runtime, matching, other | 6,554 | 5,496 | 1,058 | `judge_entry`'s rule |
| owned group reply writers | 5,415 | 5,415 | 0 | none: a whole second generated writer per message; the transport lane's TR2c |
| declaration writer | 4,697 | 1,925 | 2,772 | the composers of `LentDeclaration`, one per arm, each building the envelope again: W2 |
| reply writer | 4,341 | 0 | 4,341 | the hand layout: F2 on R1 and R6 |
| get writer | 3,594 | 138 | 3,456 | the hand layout: F6 on R1, R2, R6 |
| body views read with no hook | 2,464 | 2,464 | 0 | none: leave with RD4 |
| group reads | 2,394 | 1,677 | 717 | B2's |
| handshake and fragment writers | 2,206 | 650 | 1,556 | L2's |
| push writer | 2,024 | 426 | 1,598 | `write_push`: F5 on R1 and R6 |
| Interest, final, retraction | 1,733 | 1,281 | 452 | the senders inlined in `Retract::tell` |
| extension entry writers | 952 | 952 | 0 | none |

The readers' hand dispatch is 8,764 + 6,394 + 2,249 + 717 = 18,124 B above 16,380 B of generated
reads; the writers' hand code is 14,175 B beside 10,787 B of generated writers, 5,415 of them the
owned group copy. The generated part alone (35,127) is about zenoh-pico's whole codec area
(36,707): the excess is the hand code, so the lane's steps are the hand dispatch and layouts. The only hand
duplicate of hand code that waits on no SCE answer is the declaration writer's envelope (W2,
below). The largest are RD4's readers (R4 and R5) and the layouts (R1, R2, R6), now accepted
into one SCE codec ADR after 0168 stage 1.
