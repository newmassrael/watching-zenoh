# An entity's settings changed between its declarations, and read back

A program may keep an entity's settings across its declarations: it changes how a publisher sends,
what metadata its writes carry by default, what a subscriber or a queryable admits, while the
entity is not declared, and the next declaration takes them. It may also read back what a
publisher was admitted with, read an encoding written as free text as its MIME type and schema,
check a locality value before it declares with it, and read the id of the request a query came
under. This note decides, for each of those, what
wz offers in general and what is left to the program's own adapter layer, by the rule the owner
set on 2026-12-09: wz carries only a mechanism that generalises the need, in wz's and upstream's
words; a shape that belongs to one consumer (its function names, its arguments, its lifecycle) is
built in that consumer's adapter, on wz's general doors; and a gain over another implementation is
stated only once measured.

**The ruling.** A live publisher holds its own sending settings, its retry and its default metadata,
read back and changed by wz's doors of the `publisher-settings` capability
(`docs/design/zext-publication-options.md` section 2), since what they hold is laid under every write
and only the library lays it without a copy at each. The other needs are met by a door wz already
exports or by an upstream door wz implements; what is left of them is a record the program keeps and
the order in which it calls those doors, which is the adapter's. The seventh, a query's request id,
is refused (section 7): it is the wire's, and a test pairs it on the wire. The sections say, for
each need, its meaning, the wz mechanism, the adapter's share and how a gain would be measured.

## 0. What a change between declarations means on the wire

Observed behaviour of the implementation compared against: a setting may change only while its
entity is not declared; a change sends nothing; the setting is held and the next declaration is
made with it; a change asked of a declared entity is refused as busy, leaving it as it was. In
zenoh's API an entity that is not declared has no handle (`z_undeclare_subscriber` drops it), so
"an entity not declared that keeps its settings" is a record the program keeps, and a change made
between declarations is, on the wire, the undeclaration and the declaration zenoh-pico makes
anyway: a subscriber or a queryable whose origin admits remote samples is retracted from the peers
(`vendor/zenoh-pico/src/net/primitives.c` @ `declaration = _z_make_undecl_subscriber(sub->_entity_id, &expr);`)
and declared again with what it now states, a queryable's completeness among it
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_make_decl_queryable(&wire_expr, q._id, q._complete, _Z_QUERYABLE_DISTANCE_DEFAULT);`),
under a new entity id. A declaration already sent is never sent again by the change itself, and
nothing goes out while the entity is not declared. A publisher's QoS, stamping and metadata are not
on the wire until a write carries them (`vendor/zenoh-pico/src/net/primitives.c` @
`_z_n_msg_make_push_put(&msg, &wireexpr, payload, encoding, qos, timestamp, attachment, reliability,`).

zenoh 1.10.2 changes none of these settings on a live entity: a publisher reads its QoS back and
sets none (`zenoh/src/api/publisher.rs` @ `pub fn congestion_control(&self) -> CongestionControl {`),
and a queryable's one setter is its background flag (`zenoh/src/api/queryable.rs` @
`pub fn set_background(&mut self, background: bool) {`). So the meaning above is upstream's
undeclare and declare, which every wz preset already implements, and nothing in it needs a new
message or a new door.

## 1. A publisher's sending settings: QoS, stamping, reach

- **Meaning.** A program changes how a publisher's writes are sent (congestion control, priority,
  reliability, express), whether each is stamped with the session's time, and whether it reaches
  the session's own subscribers, the peers or both, without rebuilding the rest of its state.
- **wz mechanism.** Between declarations: `z_undeclare_publisher` and `z_declare_publisher` with
  the held `z_publisher_options_t` (QoS and `allowed_destination`). On a live publisher, beyond
  the need: `zext_publisher_set_settings` changes the QoS and the destination from the next write
  on, and whether each write that carries no time is stamped with the session's, and sends nothing
  (`docs/design/zext-publication-options.md` section 2), as upstream's session stamps one when its
  timestamping is on
  (`zenoh/src/api/session.rs` @ `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`),
  a session-wide switch; zenoh-pico stamps only what a write carries. Whether a build delivers to its
  own session is `ZEXT_CAP_LOCAL_SUBSCRIBER` (`zext_capability_present`) or the
  `Z_FEATURE_LOCAL_SUBSCRIBER` the build's header states.
- **Adapter's share.** The held record and its validation before anything is written; the refusal
  of a change while declared; a session-local reach refused where the build delivers nothing to
  itself, never widened to the peers; any rule tying congestion control to the platform's blocking
  wait.
- **Measurement.** Bytes a link carries for one change of a publisher's priority, counted outside
  both sessions by a relay on the TCP link between a dialling session and a listening one (the
  relay of `wz_host_test_support::stream_relay`; keep-alives left out, each batch counted with its
  two-byte length): the live door, `zext_publisher_set_settings`, 0 bytes each way; undeclaring
  the publisher and declaring it again, 56 bytes from the dialling session and 0 back; one put
  after the change, the control that the relay counts, 14 bytes. The test
  `a_live_settings_change_sends_nothing_where_declaring_again_does` (`crates/wz-capi-pico`,
  features `publisher-settings`, `peer`, `config-limits`) holds the live change to 0 and
  the other two to more than 0; the figures are of that build on 2026-12-09. The gain is the
  live door's over declaring again, which the adapter's own path (section 0) does not take: a
  change there is made while the publisher is not declared, so it costs what declaring costs.

## 2. A publisher's default write metadata: encoding, attachment, source

- **Meaning.** A publisher holds an encoding, an attachment and a source identity that its writes
  carry unless a write states its own, each switched on or off without losing what it holds.
- **wz mechanism.** The publisher holds them: `zext_publisher_set_metadata` copies each into bytes
  reserved as the publisher was declared (`zext_publisher_options_t`'s `schema_capacity` and
  `attachment_capacity`), refusing what is past them, and each write that states none of its own
  carries it, copied once, into the frame
  (`docs/design/zext-publication-options.md` section 2). A write states its own in the `encoding`,
  `attachment` and, with `unstable-api`, `source_info` members of `z_publisher_put_options_t`
  (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @ `} z_publisher_put_options_t;`).
- **Adapter's share.** The switch that leaves a default's bytes in place while off, and the clearing
  of one by an empty value.
- **Measurement plan.** Bytes copied and heap taken per write that carries a held attachment and
  source: one copy into the frame and no heap after open are the expected figures (the
  `no_heap_after_open` harness counts the heap); not claimed until run.

## 3. A subscriber's origin, a queryable's completeness and origin

- **Meaning.** A program changes which samples a subscriber admits by where they come from, and
  whether a queryable answers as complete and from which origin, between declarations.
- **wz mechanism.** The declaration options carry them (`z_subscriber_options_t::allowed_origin`
  with `local-subscriber`, `z_queryable_options_t::complete` and, with `local-queryable`,
  `allowed_origin`); a change is the undeclaration and the declaration of section 0.
  `ZEXT_CAP_LOCAL_SUBSCRIBER` and `ZEXT_CAP_LOCAL_QUERYABLE` say whether a session-local origin
  is honoured.
- **Adapter's share.** The held record, the refusal while declared, and a session-local origin
  refused where the build has no local delivery, never turned into a remote one.
- **Measurement plan.** Declarations sent per change: two (an undeclaration and a declaration) on
  this path. A change of a live entity re-sent once under its own id, which receivers already take
  as an update, would send one; that is the carried lane of
  `docs/design/zext-publication-options.md` section 3, built only with the measurement that shows
  it, and not claimed here.

## 4. A publisher's admitted settings, read back

- **Meaning.** A program reads what a publisher was admitted with, to check it against what it
  asked for.
- **wz mechanism.** `zext_publisher_get_settings` (QoS, destination, stamping and retry; the QoS one
  atomic word read with no lock), `zext_publisher_get_metadata`, `zext_publisher_get_capacity` and
  `zext_publisher_get_encoding`.
- **Adapter's share.** Whether it watches matching; that a listener's place is there when it does is
  the declaration's (`zext_publisher_options_t::matching_listeners`).
- **Measurement plan.** None: a read of figures the adapter holds has nothing to compare.

## 5. An encoding written as free text, read as MIME type and schema

- **Meaning.** An encoding made from text whose type the library's table does not name is read
  back as that text's own type and schema.
- **wz mechanism.** zenoh-pico keeps such a text whole as the schema of the default id
  (`vendor/zenoh-pico/src/api/encoding.c` @ `// By default store the string as schema`), where
  zenoh 1.10.2 keeps it whole as the schema of its custom id
  (`zenoh/src/api/encoding.rs` @ `let (id, mut schema) = t.split_once(Encoding::SCHEMA_SEP).unwrap_or((t, ""));`)
  and renders it back as that schema alone
  (`zenoh/src/api/encoding.rs` @ `(Some(""), Some(s)) => Cow::Owned(su8_to_str(s).into()),`).
  `zext_encoding_get_parts` hands the id, the table's text and the schema where the encoding holds
  it, with no copy.
- **Adapter's share.** Reading the default id's schema as `type;schema`, split at its first
  `;`: a choice about the default id, which the library also gives to an encoding of
  `zenoh/bytes` with a schema set on it, so it cannot be wz's general reading.
- **Measurement plan.** Copies: none on either side; nothing to compare.

## 6. A locality value checked

- **Meaning.** A program refuses a locality value before it declares with one the library names
  none of.
- **wz mechanism.** `Z_LOCALITY_ANY`, `Z_LOCALITY_SESSION_LOCAL` and `Z_LOCALITY_REMOTE`, and
  `zext_locality_allows_local` and `zext_locality_allows_remote`, which answer as zenoh-pico's
  own predicates do, a value they do not name admitting both
  (`vendor/zenoh-pico/include/zenoh-pico/utils/locality.h` @ `static inline bool _z_locality_allows_local(z_locality_t locality) {`).
- **Adapter's share.** The check of the three values, and with it whether the build honours a
  session-local one (section 1).
- **Measurement plan.** None.

## 7. A query's request id: refused

- **Meaning.** A program that tests a queryable ties the query it is handed to the request a
  requester sent on the link, so that its replies and its final can be matched to that request.
- **Ruling: no door.** wz exports no reader of a query's request id. A conformance test arranged
  by the coordinated method of ISO/IEC 9646, and its TTCN-3 form, divides the work between two
  testers: the upper tester drives the implementation under test through its own API and names
  each of its objects by the handle that API gives it, and the lower tester, at the far end of the
  link, sees the protocol's units and matches them to what the upper tester asked. The request id
  is a field of those units (`commons/zenoh-protocol/src/network/request.rs` @
  `pub type RequestId = u32;`), numbered by each requester and echoed by every reply and final;
  pairing it with a query is the lower tester's work, done on the wire. A door that handed it out
  through the API would draw a field of the implementation's inside into the test's contract, and
  a contract that names it could not be kept by an implementation that numbers its requests
  another way. Neither upstream exposes it: zenoh 1.10.2 keeps it in the query for its replies to
  echo (`zenoh/src/api/queryable.rs` @ `pub(crate) qid: RequestId,`), zenoh-pico in its query
  (`vendor/zenoh-pico/include/zenoh-pico/net/query.h` @ `uint32_t _request_id;`), and no
  public function of either reads it.
- **What a program uses instead.** The query's handle names the query inside the implementation:
  the loaned query a queryable's callback is handed, or the owned copy `z_query_clone` and
  `z_query_take_from_loaned` make of it, which keeps the query, and holds its final, until the
  last copy is let go. `zext_query_get_link_peer` says which node's link the query came over
  (`ZEXT_ERR_NOT_FOUND` for a query of the session's own), which is what a test that runs one
  lower tester per link needs to know of the query from inside.
- **Adapter's share.** A function that reads the request id through the program's API is a
  deviation of the adapter's surface from wz's, recorded there as one, and not built on a wz door.
- **Measurement plan.** None: no door.

## 8. Tests

The wz doors each need already have their tests, in `crates/wz-capi-pico`:
`a_publisher_is_heard_with_the_settings_it_was_changed_to`, `a_change_lays_only_what_it_states`
and `a_change_refuses_what_it_cannot_take` (section 1);
`a_publisher_is_heard_with_the_metadata_it_was_changed_to`,
`metadata_is_held_until_a_change_states_none_of_it` and
`a_change_writes_over_nothing_a_write_is_sent_with` (section 2);
`put_options_source_info_crosses_the_wire_and_null_leaves_it_absent`,
`source_info_reaches_the_wire_from_delete_and_both_publisher_paths` and
`a_publisher_delete_carries_its_timestamp` (sections 1 and 2); `the_localities_filter_both_ways`,
`a_pico_sessions_own_put_does_not_reach_its_own_subscriber` and
`a_pico_sessions_own_get_does_not_reach_its_own_queryable` (section 3);
`the_settings_read_as_pico_values` (section 4);
`an_unknown_prefix_becomes_a_schema_on_the_default_id` and
`an_encoding_reads_as_its_id_its_text_and_its_schema_in_place` (section 5);
`the_exported_predicates_answer_picos_table` (section 6); `each_id_answers_its_feature` for the
capability reads. The behaviour of the held record is the adapter's, and so are its tests. Section
7 adds no door, so no test.
