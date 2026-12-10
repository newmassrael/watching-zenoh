# A codec with no hand code: what SCE generates

Status: request to the SCE session, forwarded by the coordinator. The owner's direction of
2026-12-07: the codec's end state is no hand code in wz, so the placement of a chain's entries, the
length of a body and the shared-memory arm are generated too. The figures are the codec job of the
size ledger on `pico-api-coop-nostd` at `8e0b3c7fac` (61,596 B against zenoh-pico's 36,890 B),
read with `scripts/lib/size_ledger_gate.py --explain`; every byte figure below is that reading
unless it says est.

It restates the open rows of `docs/size/steps/codec-parity.md` section 6 (SR1 to SR7) and adds what
they left to wz. Numbers start at SR11, since `docs/design/d7-one-body-helpers.md` uses SR8 to
SR10.

## 1. What every item keeps

- The wire bytes: the `wz-codecs` document vectors, `codec_roundtrip` over its corpus and
  `it_zenoh_pico_sys` (every codec against zenoh-pico) pass unchanged.
- No allocation after a session opens: generated code reaches no allocator in a build without
  `alloc`, and nothing new is sized at run time.
- Size: an item is taken only where the codec job of `pico-api-coop-nostd` and of
  `pico-client-coop-nostd` does not rise. The counter-example is C4's table form (client 32,316
  to 38,635 B, codec-parity section 10).
- The Rust backend alone is asked; another backend may refuse each by name, as section 2.24 of
  `SCE_ACCEPTED_SUBSET.md` does.

## 2. What the pinned SCE already gives, and what wz takes of it

| SCE | wz today |
|---|---|
| ADR 0171: an arm's entry writes the arm the sender knows | taken (every writer) |
| ADR 0100 section 1: identity dispatch of a chain entry | taken for the Query's entry (C13) |
| ADR 0173 decision 3: a cold body reads and writes out of line | taken (`ColdCodecs::Printed`) |
| ADR 0173 decision 4, ADR 0195: a chain's scan is data, one walk | taken (`walk_chain_with`) |
| ADR 0155, 0173, 0180: a cold codec or variant as a table | not taken: larger than printed (SR17) |
| ADR 0173 section 2.24, ADR 0180 D6: admission and `keep` | not taken: the gaps of SR11 |

## 3. Requests

### SR11. Admission complete enough that wz judges no chain (C9)

The document's admission (`unknown-mandatory="refuse"`, `<sce:known id repeat keep>`) states
one rule per chain. wz's rule needs six more things, which is why no document of
`sources/codecs` states admission and `ext_admit` (4,234 B, of them `ChainAdmission::show` 772,
`judge_entry` 677, `show_query` 365 and its lines in each reader) judges every chain by hand:

1. Rules chosen by the reader at run time. A session reads by zenoh-pico's rule or by the stricter
   one of the `ext-body-rules` door (`ChainRules`, `crates/wz-session-core/src/ext_admit.rs:243`),
   and a scouting reader refuses or reads past an unknown mandatory entry (`ScoutingExtRule`,
   `ext_admit.rs:186`). Asked: named admission sets in the document, and a view's decode taking
   the set as a value (`&'static ChainAdmit`) the caller chooses.
2. A known identity under a build feature. A Put's and an Err's shared-memory marker is known only
   in a build with the shared-memory transport (`reads_mandatory`, `ext_admit.rs:583`). Asked:
   `<sce:known id feature="...">`, unknown (so refused when mandatory) without the feature.
3. A known identity's body read by its own codec within the entry's length, a refusal of that
   codec the frame's (`body_rule`, `ext_admit.rs:2768`, and its readers to `:2907`): the
   timestamp, the Request's target (0 to 2), the responder's entity id, an undeclaration's wire
   expression, the source info, a Query value held as bytes. Whether bytes the body's fields leave
   unread are refused is a choice of the set (zenoh-pico reads past them;
   `crates/wz-session-core/src/ext_body_rules.rs` refuses them).
4. The reserved encoding `0b11` refused, as a choice of the set (`ext_body_rules.rs`).
5. A refusal that names the entry's identity and its reason: unknown mandatory, reserved
   encoding, malformed body (`ExtAdmission`, `ext_admit.rs:130`), which wz reports as its parse
   errors. `ChainEntryRefused` carries neither.
6. Each chain of a view judged against its own codec's set, in read order, the first offender the
   frame's: a Declare's own chain then its declaration's, a Push's then its Put's
   (`ChainAdmission::carrier_at`, `ext_admit.rs:1589`; `declaration_verdict`, `:1472`; the kind
   match of `read_declare`, `crates/wz-session-core/src/network_message.rs:2650`).

Not asked: the answer for a message id the build has no codec for stays wz's (`Unjudged`).

Deletes in wz: `ext_admit.rs` but `ExtAdmission` and the scouting setting, `ext_body_rules.rs`,
the identity tables of `ext_name.rs` (`:480` to `:527`). Est. -3,000 to -4,500 B.

Acceptance: the verdict tables of `ext_admit::tests` and `ext_body_rules`'s tests as document
vectors per set; `mandatory_extension_rule_tests`, `repeated_extension_tests`;
`it_zenoh_pico_sys` `layer3_inbound_ext_chain`; a build without the shared-memory feature refuses
a marked Put.

### SR12. A chain's site is a number (SR4 restated)

`ChainSite` (`vendor/sce/backends/rust/forge-runtime/src/records.rs:30`) is two strings, and the
one walk shows a hook `rule.site` read at run time, so a hook that tells sites apart compares
strings in the walk: `carrier_at` compares five, 175 B inside
`walk_chain_with::<ExtEntryWalk, ChainAdmission, AdmitsEvery>` (875 B). Asked: a generated
`ChainSiteId` per chain (a small integer, or the address of the chain's static rule), compared
as one word. Acceptance: the chain tests of `chain.rs` with sites compared by id; the walk
instance's size. Moot once SR11 leaves the hook no site to tell apart.

### SR13. A chain's entries placed by the codec (the written side of SR11)

A chain's parts are a list of entries a writer fills, so wz stages each chain by hand:
`EntrySlots` and `UNUSED_ENTRY` (`crates/wz-session-core/src/lent_layout.rs:234` to `:290`), the
get's envelope and Query chains (`crates/wz-session-core/src/lent_request.rs:151`, `:221`,
`unused_entry` `:293`, `envelope_extensions` `:313`), the reply's (`lent_response.rs:358`,
`:497`), the publication's (`lent_push.rs:582`, `:633`). Asked: from the same `<sce:known>` list,
a chain's parts as one optional field per known identity in wire order, and a slice of entries
the sender forwards unread; the generated writer writes the present ones in that order and sets
each `Z` bit by place, as it does today. Deletes the staging above (est. -1,500 to -2,500 B with
C14's share). Acceptance: every `lent_request`, `lent_response`, `lent_push` writer-against-
builder test; the document vectors.

### SR14. A length computed, not written twice

A length-prefixed body is written twice: `QueryValueZbufWire::write_printed`
(`out/wz-codecs/query_value_zbuf.rs:495`) runs the value's writer over `CountSink` for
`value_len`, then again for the bytes, and `count_printed` (`:527`) runs the whole writer over
`CountSink`. wz does the same one level up: `store_tx` lays a message out once to count it and
once to write it into a buffer that lends no room (`lent_layout.rs:207` to `:209`). Asked: a
generated size of each codec's value (`fn size_of(src) -> usize`, the sum of its fields' widths
with one out-of-line VLE width), used by the writer for each length prefix, and public so a
caller reserves the exact window. Acceptance: for every codec, a generated property test that
`size_of` equals the bytes written over the corpus; the document vectors.

### SR15. The shared-memory arm under a feature

The get's writer carries the Query value's `AfterShm` arm (an encoding and a list of
`zbuf_slice`) though no wz build without the shared-memory transport writes it
(`QueryValueZbufAfterShm`, `query_value_zbuf.rs:118` to `:131`, its write `:488` to `:519`), and
the Query chain's law reads the marker's input (`QueryExtensionsAfterShm`,
`out/wz-codecs/query.rs:385` to `:400`). On the read side wz names the Put's marker by hand
(`SHM_MARKER`, `ext_admit.rs:1208`; `put_marker`, `:1973`). Asked: `sce:feature` on an arm and
on a known identity, emitted under the codec crate's `#[cfg(feature)]`: the arm's parts, read,
write and law input exist only with it. Acceptance: no `zbuf_slice` symbol in a build without the
feature; `it_zenoh_pico_sys`; the shared-memory transport's tests with it.

### SR16. The network and the transport message as variant codecs whose read is the dispatch (C8, SR6)

wz dispatches each record by hand: the record pull (`lend_next`,
`crates/wz-session-core/src/network_message/pull.rs:48`, and one lend per kind) and the transport
read (`read_control`, `crates/wz-session-core/src/inbound.rs:2425` to `:2621`). Asked: a
peek-byte variant codec of each, every arm under its build feature, whose generated read hands the
arm's view to a hook method per arm. Acceptance: `network_message::record_walk_tests`, the
control read tests of `inbound`, `codec_roundtrip`. Est. -700 to -1,500 B.

### SR17. A table no larger than the printed body it replaces (SR7 restated)

C10 and C11 (every cold codec and cold variant as a table) wait on it: at the C4 reading the
walker was a fixed 4,886 B (`read_table` 2,549, `write_table` 2,093, `Gate::open` 244), each
table's code larger than its printed body (`init_body` 453 to 710, `decl_kexpr` 275 to 480), and
a nested writer instantiated a second time over `DynSink`. wz keeps `ColdCodecs::Printed` per
codec until a codec's table is the smaller. Acceptance: the size ledger's explain per codec.

## 4. Order

SR12, SR14 and SR15 stand alone and are small. SR11 and SR13 share the `<sce:known>` list and
are one design. SR16 follows SR6. SR17 is the precondition of C10 and C11.

## 5. What wz does meanwhile

wz writes no new hand rule, staging or length in the files each request deletes; a fix there is a
fix, not a feature. Each request's deletions are listed above so the consumer change is one
commit per request on a regenerated tree, held by the acceptance named.

## 6. Where wz takes each answer

SCE took every request (2026-12-07): SR14 as ADR 0200, SR15 as ADR 0201, SR11 with SR12 and SR13
as ADR 0199, SR16 as ADR 0202 after 0199, SR17 as ADR 0203. On each landing wz moves its SCE pin,
regenerates `out/wz-codecs`, deletes the hand code the request names and adds the tests below, in
one item; a step that grows the release libraries' codec job is held until its deletion lands with
it. The existing tests listed hold the wire and the verdicts; the new ones are written in the
consumer's commit, against the generated items they name.

| ADR | wz deletes | existing tests that must pass unchanged | new wz tests |
|---|---|---|---|
| 0200 (SR14) | the count pass of `store_tx` (`lent_layout.rs:207` to `:209`) | `lent_layout::tests::a_laid_out_message_is_stored_in_each_place_a_buffer_offers`, every `lent_*` writer-against-builder test, `wz-codecs` `it` | `wz-codecs` `it` `files::declared_sizes` (the generated size of every codec equals the bytes written, over the document vectors); `lent_layout::tests::a_message_is_reserved_at_the_size_its_codec_states` |
| 0201 (SR15) | nothing in a build with the shared-memory transport; the shm arm leaves a build without it | `wz-codecs` `it` `files::put_marker_identity`, `files::query_marker_identity`; `ext_admit::tests::the_put_marker_is_the_entry_the_puts_codec_names` | `wz-codecs` `it` `files::shm_arm_feature` (no shm arm, part or law input without the feature; the arm round-trips with it) |
| 0199 (SR11, SR12, SR13) | `ext_admit.rs` but `ExtAdmission` and `ScoutingExtRule`; `ext_body_rules.rs`; the identity tables of `ext_name.rs`; `EntrySlots` and `UNUSED_ENTRY`; the staging of `lent_request`, `lent_response`, `lent_push`; the hand chain sites of `ext_admit`'s `body_chain` | `ext_admit::tests` (as document vectors per admission set), `network_message::mandatory_extension_rule_tests`, `network_message::repeated_extension_tests`, `network_message::record_walk_tests`, `push_read`, `request_read`, `response_read` tests, `inbound::control_read_tests`, `it_zenoh_pico_sys` `layer3_inbound_ext_chain` | `wz-codecs` `it` `files::chain_admission_sets` (each set's verdicts, the shared-memory identity with and without its feature, the refusal's identity and reason); `lent_layout::tests` gives way to `wz-codecs` `it` `files::chain_parts_in_wire_order` |
| 0202 (SR16) | `pull::lend_next` and the per-kind lends; the dispatch of `inbound::read_control` | `network_message::record_walk_tests`, `inbound::control_read_tests`, `it_zenoh_pico_sys` | `wz-codecs` `it` `files::message_dispatch` (every arm reached by its id, an id of no arm refused as today) |
| 0203 (SR17) | per codec, `ColdCodecs::Printed` where its table is the smaller | the regen-diff lane, `wz-codecs` vectors, `it_zenoh_pico_sys` | none: the size ledger's explain per codec is the acceptance |
