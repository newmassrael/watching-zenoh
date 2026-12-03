# Migration lane base-doors: the doors area of the minimal case

Status: a reading of the `doors` area of the size ledger's case `pico-client-coop-nostd`
(`wz-capi-pico-lib`, `os-host,link-udp`, profile `capi-nostd`), each wz body paired with what
zenoh-pico 1.10.2 does the same work with, the steps that take the area's bytes in byte order, and
the first step that needs no decision built (section 5). Nothing here was built, run or measured
by this lane: every figure is read from the explain document of the case (main at the arch-put
landing, 2026-11-27: the case 205,921 B against 170,500 B, 1.21; the area 40,715 B against
19,034 B, +21,681), and every figure a step is expected to move is an **estimate** from the code.

## 1. How the area is counted

The rules place every file of `wz-capi-pico` in `doors`. zenoh-pico's doors are thin: its owned
types' doors are `_Z_OWNED_FUNCTIONS_VALUE_IMPL` jumps to `_z_<type>_copy`, `_z_<type>_move`
and `_z_<type>_clear` in `src/collections` (`language`); `zp_config_insert` is
`_zp_config_insert` (`language`); `z_bytes_writer_append` is `_z_bytes_writer_append_z_bytes`
(`language`); `z_open` is `_z_open` and `_z_session_init` (`sessions`); the write filter a
publisher declares is `_z_write_filter_create` (`sessions`). wz's doors hold that work
themselves. So the area's 2.14 mostly reads WHERE the same work is counted, not how much there is:
the zenoh-pico functions named below outside `doors` hold about 33.7 KB (an upper bound: the
collections among them serve other areas too), against wz's 40.7 KB in the area.

Verdicts: **form** (the same work, written larger): *overlapping layer* (the door does what
zenoh-pico's session or collection layer does, counted here), *generic copy*, *inline copy*,
*over-generalisation*, *moved by value* (a value written twice or copied where it could be written
once), *unread bookkeeping* (state written that nothing in the build reads). **Work** (wz does
something zenoh-pico does not): *switch* (the owner's ruling of 2026-11-27: a capability in
`deploy/wz-config.toml` with `upstream_off = ["zenoh-pico"]`), *no-heap* (the C library takes no
memory after its open, which zenoh-pico's heap does not need).

## 2. By group

Bytes are the area's (`doors`) for wz and zenoh-pico's doors, and the whole function for the
zenoh-pico counterparts in other areas.

| group | wz bodies (largest) | zenoh-pico counterparts | wz | pico doors | pico elsewhere | verdict |
|---|---|---|---:|---:|---:|---|
| open, close, drive doors | `z_open` 2,216, `open_request` 1,488, `release_handle` 113, `z_close` 82 | `z_open` 478, `zp_read` 97, `zp_spin_once` 81; `_z_session_init` 881, `_z_new_transport` 647, `_z_session_clear` 549, `_z_open` 430, `_z_config_client` 239 | 4,964 | 982 | 2,813 | form, overlapping layer; work: the stated limits (W1) and the pools' reservation at the open (no-heap) |
| config, endpoints | `ConfigEntries::insert` 704, `kept_text` 487, `state_over` 476, `write_text` 344, `zp_config_insert` 155, `position_named` 145, `trimmed` 109 | `_z_str_intmap_*` ~1,600, `_z_locator_from_string` 453, `_z_endpoint_*` ~1,100, `_zp_config_insert` 202, `_z_uuid_to_bytes` 190 | 2,991 | 416 | 4,605 | form, overlapping layer (a fixed table where zenoh-pico's intmap allocates); work: the limits key (W1, 730 B of bodies) |
| zid, info | `enumerate_peers` 322, `z_id_to_string` 125 | `z_info_peers_zid` 93, `z_info_routers_zid` 90, `z_id_to_string` 98 | 709 | 492 | 97 | same work |
| key expressions | `z_declare_keyexpr` 903, `kept_with` 882, `key_from` 728, `extended_from` 425, `store_canonized` 345, `key_compose` 337, `up_to` 298, `wire_key_of` 235, `KeyText::kept` 209, `outbound_keyexpr` 200 | `_z_register_resource_inner` 888, `_z_keyexpr_declare_prefix` 469, `_z_declare_resource` 310, `_z_undeclare_resource` 209, `_z_keyexpr_append_*` 423, view and owned constructors ~900 | 6,465 | 2,046 | 3,314 | form, overlapping layer; no-heap (the text kept in the session's key arena); work: the outbound gate (W2) |
| put, delete, publisher | `z_declare_publisher` 1,569, `publisher_write` 758, `session_write` 755, `PutCarried::fold` 418, `WriteFilter` drop 279 | `_z_write_filter_create` 1,054, `_z_write_filter_callback` 516, `_z_write` 361, `_z_write_filter_session_unregister` 311, `_z_publisher_put_impl` 302, `_z_declare_publisher` 266, `z_declare_publisher` 223, `z_put` 207, `_z_publisher_delete_impl` 203, `z_delete` 155 | 4,496 | 1,431 | 3,422 | form, overlapping layer (the write filter's rules in the door) |
| matching | `declare_on_filter` 592, `z_undeclare_matching_listener` 260 | `z_publisher_declare_matching_listener` 213, `_z_matching_listener_undeclare` 153, `_declare` 132, `_register` 125 | 1,100 | 572 | 590 | same work |
| subscribe, delivery | `declare_subscriber_with` 1,313, the sample views 422, `marshal_sample` 125 | `_z_undeclare_subscriber` 483, `_z_sample_steal_data` 332, `z_declare_subscriber` 222, `_z_declare_subscriber` 178, `_z_subscription_*` ~470 | 2,732 | 667 | 1,534 | form, overlapping layer; the receive path, left as it is |
| kept sample | `clone_sample_marshal` 1,150, `z_sample_clone` 133 | `_z_sample_copy_data` 329, `_z_sample_copy` 306, `_z_sample_move` 282, `_z_sample_duplicate` 252, `z_sample_take` 175 | 1,398 | 268 | 1,442 | form, overlapping layer; moved by value (F2) |
| bytes, slices, strings | `z_bytes_writer_append` 723, `slice_from` 645, `ByteBuf::reserve` 639, `Block::with_room` 441, `z_string_array_clone` 398, `store_slice` 329 | `_z_arc_slice_*`, `_z_bytes_*`, `_z_slice_*`, `_z_string_*`, `_z_svec_*` in `src/collections` | 7,522 | 4,698 | ~10,100 | form, overlapping layer (zenoh-pico's collections); the pools' take inlined (no-heap) |
| serialisation | `one_shot` 227, `write_into` 224, `deserialize_record` 210 | `ze_serialize_*`, `ze_deserialize_*` 150 to 200 each | 1,653 | 4,619 | 0 | wz smaller (one body for every width) |
| encoding | `z_encoding_set_schema_from_substr` 241, `z_encoding_to_string` 193 | `_z_encoding_convert_from_substr` 168, `_z_encoding_make` 164, `z_encoding_set_schema_from_substr` 141 | 1,611 | 1,343 | 635 | same work |
| time, clock, random, ids | `z_timestamp_new` 179, `interval` 139, `advance` 105, `z_time_now_as_str` 104 | `z_time_*`, `z_clock_*`, `z_sleep_*`, `z_random_*` in `src/system` (`driver`) | 1,433 | 471 | 2,038 | same work, wz smaller in all |
| channel substrate | `handlers::push` 409, `take_one` 181, `install` 180, `clear` 166, `_z_rc_*` | `_z_rc_*`, `_z_fifo_*`, `_z_ring_*`, `_z_sync_group_*` in `src/collections` | 1,366 | 0 | 3,078 | same work: `handlers.rs` defines zenoh-pico's own collection symbols |
| closures, callback guard | `callback_table::enter` 119, `CountIn::let_go` 95 | `z_closure_*` of five kinds | 329 | 531 | 0 | wz smaller |
| process pools, object places | `lay_stage` 378, `give_back` 322, `Pools::counted` 160, `take_slot` 146, `lend_into` 110 | none: `z_malloc` and `z_free` | 1,396 | 0 | 0 | no-heap; unread bookkeeping (F1, built) |
| ABI glue | `refusal_code` 119, `obj_drop` 60, `obj_move` 58 | `z_internal_*`, `*_loan`, `*_move` | 550 | 498 | 0 | same work |
| **total** | | | **40,715** | **19,034** | **~33,700** | |

## 3. By body

The forty largest wz bodies of the area (26,519 B, 65 %).

| # | wz body | wz B | zenoh-pico doing the same work (B, area) | verdict |
|---:|---|---:|---|---|
| 1 | `z_open` | 2,216 | `z_open` 478; `_z_open` 430 (sessions); `_z_session_init` 881 (sessions) | form, overlapping layer: the config's reading into the engine's open, which zenoh-pico does in `net/session.c`, is the door's (`open_on_coop`, inlined, one caller) |
| 2 | `z_declare_publisher` | 1,569 | `z_declare_publisher` 223; `_z_declare_publisher` 266; `_z_write_filter_create` 1,054 (sessions) | form, overlapping layer: the write filter's rules (`write_filter.rs`, 597 B inlined) |
| 3 | `open_request` | 1,488 | `_z_config_client` 239; `_z_uuid_to_bytes` 190 | work: the stated limits (W1, `resolve_open`) and the pools' reservation (no-heap, 493 B inlined) |
| 4 | `declare_subscriber_with` | 1,313 | `z_declare_subscriber` 222; `_z_declare_subscriber` 178; `_z_declared_keyexpr_declare_non_wild_prefix` 133 | form, overlapping layer |
| 5 | `clone_sample_marshal` | 1,150 | `z_sample_clone` 9 jumps to `_z_sample_copy` 306, `_z_sample_copy_data` 329 (sessions) | form, moved by value: the kept sample's marshal is written unbound and then written again over its parts (F2) |
| 6 | `z_declare_keyexpr` | 903 | `z_declare_keyexpr` 9; `_z_declare_resource` 310; `_z_register_resource_inner` 888 | form, overlapping layer; no-heap (the arena's place) |
| 7 | `DeclaredKeyexpr::kept_with` | 882 | `_z_declared_keyexpr_*` copy and move (keyexpr, language) | no-heap: the key's text shared in the session's arena |
| 8 | `publisher_write` | 758 | `_z_publisher_put_impl` 302+130; `_z_publisher_delete_impl` 203+60 | same work, one body for put and delete |
| 9 | `session_write` | 755 | `z_put` 207; `z_delete` 155; `_z_write` 361 (sessions) | same work; work: the canon refusal of the key (W2) |
| 10 | `key_from` | 728 | `z_view_keyexpr_from_substr` 140, `_autocanonize` 137, `z_keyexpr_from_*` | same work, one body for twelve doors |
| 11 | `z_bytes_writer_append` | 723 | `z_bytes_writer_append` 9 jumps to `_z_bytes_writer_append_z_bytes` 84, `_z_bytes_append_bytes` 169, `_z_bytes_writer_ensure_cache` 342 (language) | form, overlapping layer |
| 12 | `ConfigEntries::insert` | 704 | `_zp_config_insert` 202, `_zp_config_insert_string` 146 (language) | same work over a fixed table |
| 13 | `slice_from` | 645 | `z_slice_copy_from_buf` 91, `_z_slice_copy_from_buf` 114 | same work |
| 14 | `ByteBuf::reserve` | 639 | `_z_bytes_writer_ensure_cache` 342, `_z_svec_expand` 245 (language) | same work |
| 15 | `declare_on_filter` | 592 | `z_publisher_declare_matching_listener` 213; `_z_matching_listener_declare` 132, `_register` 125 | same work |
| 16 | `endpoint::kept_text` | 487 | `_z_endpoint_from_string` 97, `_z_locator_from_string` 453 (driver) | same work |
| 17 | `config_limits::state_over` | 476 | none | work, switch (W1) |
| 18 | `Block::with_room` | 441 | `_z_arc_slice` and `z_malloc` | no-heap: the payload pool's take inlined; F1 takes its count |
| 19 | `extended_from` | 425 | `_z_keyexpr_append_suffix` 287, `_append_substr` 87, `_append_str_array` 148 | same work |
| 20 | `PutCarried::fold` | 418 | the options read in `_z_publisher_put_impl` | same work, one body for both put doors |
| 21 | `handlers::push` | 409 | `_z_fifo_mt_push` 54, `_z_ring_mt_push` 54, `_z_fifo_push_drop` 74, `_z_ring_push_force_drop` 74 (language) | same work |
| 22 | `z_string_array_clone` | 398 | `z_string_array_clone` 9 jumps to `_z_svec_copy` 204 (language) | same work; form: two places for each entry (F3) |
| 23 | `process_pool::lay_stage` | 378 | none | no-heap |
| 24 | `store_canonized` | 345 | `_z_keyexpr_join` 150, `_z_keyexpr_concat` 107 | same work |
| 25 | `PicoEndpoint::write_text` | 344 | `_z_endpoint_config_from_string` 325 (driver) | same work |
| 26 | `key_compose` | 337 | `_z_declared_keyexpr_join` 115 and concat | same work |
| 27 | `store_slice` | 329 | the slice value doors | same work |
| 28 | `process_pool::give_back` | 322 | `z_free` | no-heap; F1 takes its count |
| 29 | `zid::enumerate_peers` | 322 | `z_info_peers_zid` 93, `z_info_routers_zid` 90 | form, over-generalisation (one walk for both, small) |
| 30 | `EntityKey::up_to` | 298 | `_z_keyexpr_declare_prefix` 469 | same work |
| 31 | `WriteFilter` drop | 279 | `_z_write_filter_clear` 241, `_z_write_filter_session_unregister` 311 | same work |
| 32 | `z_undeclare_matching_listener` | 260 | `z_undeclare_matching_listener` 37, `_z_matching_listener_undeclare` 153 | same work |
| 33 | `z_encoding_set_schema_from_substr` | 241 | the same door 141 | same work |
| 34 | `wire_key_of` | 235 | `_z_declared_keyexpr_alias_to_wire` (keyexpr) | same work |
| 35 | `z_bytes_slice_iterator_next` | 232 | the same door 99 | same work |
| 36 | the engine's `declare_subscriber_on_wire` | 231 | the sink's code inlined into the engine's body | same work |
| 37 | `serde::one_shot` | 227 | `ze_serialize_*` 150 to 200 each | wz smaller |
| 38 | `serde::write_into` | 224 | as above | wz smaller |
| 39 | `string_array_push` | 212 | `z_string_array_push_by_copy` 68, `_by_alias` 39 | same work |
| 40 | `serde::deserialize_record` | 210 | `ze_deserialize_*` | wz smaller |

Below the forty: `outbound_keyexpr` 200, `judge_canon` 93 and `proof_of_canon` 101 (W2);
`Pools::counted` 160 (F1); `position_named` 145 and `trimmed` 109 (W1); `take_slot` 146 (no-heap).

## 4. The shares and the steps

| share | bytes of the +21,681 | what |
|---|---:|---|
| same work counted in another area by zenoh-pico (form, overlapping layer) | ~17,900 | not a step of this area: the case total does not move with it |
| no-heap work | ~1,800 | pools, object places, the key arena; the owner's no-heap ruling holds them |
| work a switch takes (W1, W2) | ~1,500 | each a capability off in the zenoh-pico preset |
| form a step takes (F1 to F3) | ~450 | |

Of the same-work share, serialisation and the closures read 3.2 KB under zenoh-pico's; the rest is
work zenoh-pico counts in `language` (its collections and the `_z_rc_*` / `_z_fifo_mt_*` symbols
`handlers.rs` defines), `sessions` (open, write filter, sample copies) and `driver` (endpoints,
clocks). The area reaches 1.0 only if those moved, which is a rule of the ledger and not code.

The steps, largest first. Estimates are of the case's bytes, read off the bodies above.

| step | kind | what | estimate | needs |
|---|---|---|---:|---|
| W1 | work, switch `config-limits` | `ZEXT_CONFIG_LIMITS_KEY` read only with the capability: `state_over`, `position_named`, `trimmed`, `Stated::select`, `Held::select_at`, the judgement in `ConfigState::insert`, the read in `resolve_open`; without it the open's statement is the constant `Stated::OPENING` | -1,100 to -1,600 | a decision, below |
| W2 | work, switch | the outbound gate on a key a door sends or declares (`outbound_keyexpr`, the canon refusal in `session_write`) | -300 to -450 | a decision, below |
| F1 | form, unread bookkeeping | the pools' class counts kept only where the doors that report them are | -250 to -300 | none: built here |
| F2 | form, moved by value | a kept sample's marshal written once, over its parts in place, not unbound first | -80 to -150 | none |
| F3 | form, overlapping layer | a string array entry in one place, its view beside its bytes | -50 to -100 | none |

W1 decides what a session of a build without the key opens at. `config_limits.rs` and `zext.h` hold
that the zenoh-pico preset has the key, because a session that is not laid out by a region
(`OPENS_BY_REGION` false: `peer`, `multicast-transport` or `config-policy`) opens its tables at
`SessionLimits::PICO_PRESET` and the key is the only way to raise them to `PICO_PRESET_BOUND`. Off,
such a session either stays at the preset (a program holding more than zenoh-pico's examples
declare is refused; the perf probe states two subscribers, two publishers and four keys through the
key) or opens at the bound (every session's arena and the pools sized for it: the RSS the case
already loses). The minimal case is a region build, where the key only lowers quotas and states the
held counts, so the bytes are the same either way; the choice is for the preset's peer builds. The
change also names the capability in `crates/wz-capi-pico/Cargo.toml`, `crates/wz-capi-core/Cargo.toml`,
`crates/wz-fuzz/pico-ext/Cargo.toml`, the host profiles and the tokio legs of
`scripts/lib/nondefault-tests-gate.sh`, and regenerates the files `wz_config.py --emit` writes.

The owner decided the opening on 2026-12-01: every session that states nothing opens at the build's
bound, `SessionLimits::PICO_PRESET` (the pico preset's value where the build holds it, else the
build's own), in every build, with or without the key; `[limit.pico_open]` and
`PICO_PRESET_BOUND` are gone, and the key only lowers (a count above what a session opens with is
refused). A build that needs fewer states fewer in its Kconfig. W1 so no longer decides what a
session opens at, only whether a program can lower it.

W2 is wire-visible both ways: zenoh-pico sends whatever text its key holds, and the pico-safe half
of the gate keeps a zenoh-pico peer's canonizer from aborting on a key in canon form. A switch would
take the canon refusal alone or both; that is the owner's to say.

## 5. The steps landed

Nothing below was built or measured by this lane; each expected figure is an estimate from the
code, and the main session's verification reads it.

| step | commits | what it does | what its tests hold |
|---|---|---|---|
| W1 | `56703b1746` (switch), `ac84efc330` (absence), `bb0e02e3ef` (control) | `config-limits` (`CONFIG_WZ_CAP_CONFIG_LIMITS`, `upstream_off = ["zenoh-pico"]`, contract-switches C9): the key is read only with the capability; without it `ConfigState::insert` records it unjudged and `read_open` composes nothing over `Stated::OPENING` (`session.rs` `resolve_open`). `state_over`, `trimmed`, `position_named`, `Stated::select` and `Held::select_at` compile only with it | `config.rs` and `session.rs` tests of both forms; `capability_cost_gate.py` forbids `config_limits::state_over` in `pico-client-coop-nostd`, its on-use twin, `pico-peer-coop` and `pico-api-coop-nostd` (`host-peer`, the zenoh-pico preset twin of D-API-1, leaves the capability off), and requires it of `pico-default`, whose crate defaults carry it: the control that keeps the absence honest, moved there once the twin became the preset (`bb0e02e3ef`, with the twin's tighter ceiling row, 1.505 at 759,315 against 504,559) |
| F1 | `7e2b824fb4`, `8569bc0ed9` (built), `641e5e8ca1` (absence) | the pools' class counts (`ClassCount`, `Pools::counted`, the size classes) compiled only where `object-pool` reports them | `process_pool` tests read the counts under `test`; the cost gate forbids `process_pool::Pools::counted` in both client cases, its control pending (`CONTROL_PENDING`: no case builds `object-pool` yet) |
| F2 | `0584936b84` | a kept sample is written in its place: `SampleParts::write_kept` writes the parts where they lie and `SampleMarshal::write_over` writes the marshal once over them (`KeptSample::write_at` through `Slot::try_fill_in_place`); no unbound marshal, no by-value move of the parts into the slot. The reply's copy keeps the by-value `SampleParts::kept`, now a wrapper over the same body, and `unbound` is a reply's and the tests' alone | `a_kept_samples_source_identity_is_read_where_its_parts_keep_it` (red if the parts move after the marshal is written over them); `a_clone_refused_room_gives_its_place_back` (red if a refused clone keeps its slot, now that the slot is taken before the block); the clone tests already there |
| W2 | `a21febc337` (session core), `1a7e35bf79` (capability) | `outbound-key-canon` (`CONFIG_WZ_CAP_OUTBOUND_KEY_CANON`, `upstream_off = ["zenoh-pico"]`, contract-switches C32), one switch over both layers (section 6): the session core's feature, a default there, compiles out the walk of `NamedKey::check_outbound` (which then admits every key), the check in `emit_declare_keyexpr` and the row's `proven` judgement and field (`EntityKey`, `NamedKey`); the session's `outbound-key-canon` policy (off by default) decides whether a session is held to it, each session states the gate in `SessionInitParams::key_gate`, and the doors read the session's (`PicoSessionExt::key_gate`, the replay doors through `zext_session_facts_t::outbound_key_canon`) (`outbound_key` = `written_key` + `pico_safe_key`, `proof_of_canon`, the put's `written_key`, the replay doors' `pico_safe_key`), so a door never answers for a declaration the session would not make, on either engine (the tokio engine's runtime keeps the core's defaults). `wz-capi-coop`, `wz-capi-pico` (and `wz-capi-core`, a name only) forward it; `wz-session-mcu` names it from `client-core`, `adminspace-write` and `adminspace-fixed`, its declaring nodes, and not from the features `wz-capi-coop` takes it for | `named_key::tests::without_the_outbound_gate_every_key_passes`, `session_tables::tests::without_the_outbound_gate_a_rows_key_is_sent_as_held` (red if a send judges a key without the gate), the two gated tests already there; `wz-capi-coop` `a_key_expression_the_link_refuses_is_not_declared` and the `wz-capi-pico` door tests (`door_reading_tests`, `files::noncanon_keys_refused`, `listener_multipeer::declare_subscriber_rejects_a_pico_unsafe_keyexpr`) read the switch and hold the form the build has (red if the doors and the session disagree); gate legs run each without the feature |
| F3 | `d2f414463a` | a string array entry is one heap block, its view then its bytes (`StringArrayEntry(NonNull<z_loaned_string_t>)`), where it was a box of the view and a box of the bytes; the `vec_box` allow and `bytes::try_boxed_bytes` go | `an_entrys_bytes_lie_right_after_its_view` (red if the bytes are copied apart from the view); the pointer-stability and clone tests already there |

Expected: W1's and F1's absence checks move no byte (both were already off in the case); F2 takes
the unbound marshal's write and the move of the parts (about 80 to 150 B of `doors`, and one copy
of the parts' some 200 bytes off each clone's path); F3 takes one allocation, its refusal path and
one drop from each entry (about 50 to 100 B), and halves the heap blocks a string array holds. No
receive path is touched.

W2 expected, `pico-client-coop-nostd` (the switch off): doors -300 to -450 (the pico-safe walk
of `proof_of_canon` and `outbound_key`, the put's canon refusal), sessions -200 to -500 (the
inlined `check_outbound` of each `send_declare_*`, the keyexpr emit check, the row's judgement,
and `outbound_walked` once nothing calls it); RAM: the `proven` byte of each entity row and named
key, to padding; receive Ir 0 (no receive body is touched). `pico-api-coop-nostd` and the release
profile keep the gate: 0. Outputs the main session regenerates (this lane runs no generator):
`wz_config.py --write` (`deploy/Kconfig.capabilities`, `configs/zenoh-pico_defconfig`
`CONFIG_WZ_CAP_OUTBOUND_KEY_CANON=n`, `crates/wz-conformance-build/src/items_generated.rs`,
`statement_vectors.json`) and `sce_feature_model.py` in its write mode
(`sources/features/wz-session-core.scxml`, the new feature of the session core).

Verification for the main session: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico
--lib pubsub`, the same with `string_array` and `config`; `cargo clippy --manifest-path
crates/Cargo.toml -p wz-capi-pico --all-targets -- -D warnings`, the same with
`--no-default-features --features os-host,link-udp` and with `--features query`;
`capability_cost_gate.py --check`; `size_ledger_gate.py --measure pico-client-coop-nostd
pico-api-coop-nostd`.

## 6. W2 is not a switch of the doors alone

The outbound gate the doors apply (`keyexpr.rs` `outbound_keyexpr`, `outbound_key`; the canon
refusal in `pubsub.rs` `session_write`) is the up-front form of a gate the session core applies
to every declaration it sends, per face: `NamedKey::check_outbound` (`wz-session-core`
`named_key.rs`), called by `send_declare_subscriber`, `_queryable`, `_token` and the
`prepare_declare_*` bodies, and `check_outbound_keyexpr_pico_safe` in `emit_declare_keyexpr`
(`session_actions.rs`), which judges both halves (a key not in canon form, and the shape a
zenoh-pico peer's canonizer aborts on). A session declares per face at its best, so a face's
refusal is swallowed: the doors judge first exactly so a declaration the session would send to no
face is refused with its code (`query.rs`, the queryable's door, says so). A switch over the
doors alone would leave the session core refusing and the door answering `Z_OK` for a
declaration no face announces: a contract lost, not zenoh-pico's behaviour, which sends the key
as it is held.

What stays true: a put is gated by the door alone (the session core does not judge a push's key),
so its canon refusal could be switched by itself; but that is about 30 B and would leave puts and
declarations judging keys differently. The switch the owner's principle asks for is one capability
over both layers: a session-core feature that compiles out `check_outbound`, the gate in
`emit_declare_keyexpr` and the `proven` judgement of `SessionTables`, forwarded by
`wz-capi-coop` and `wz-capi-pico` (`outbound-key-canon`, contract-switches C32), with the
doors' gate under the same `cfg`, off in the zenoh-pico preset and on in the release profile.
It is wire-visible (a key not in canon form, or one a zenoh-pico peer aborts on, reaches the
peers, as zenoh-pico sends it), and it needs `wz_config.py --emit` to regenerate the Kconfig and
the conformance items, which this lane cannot run. It is the next step of this area, after the
main session's go on the session core's half. Built as W2 (section 5), on the main session's go of
2026-11-28: both halves, one switch.

## 7. Target layering: doors thin by construction

The owner's direction (2026-11-28): a door converts the ABI's types and calls ONE operation of the
layer that owns the work; the work is that layer's, shared by every door that needs it. Moving a
body from `doors` to another area is not the goal: the case's total goes down only where a door
holds work another door, or another layer, holds again. Read against that, the doors' groups of
section 2 split three ways.

| work | today | layer that owns it | what each door keeps | removes duplicated work? |
|---|---|---|---|---|
| declare an entity (publisher, subscriber, queryable, token, matching listener, declared key) | each door does: the session's handle, the outbound gate, `Slot::take_entity(kind)`, the declaration, the fill, the key lent (`z_declare_publisher` 1,569, `declare_subscriber_with` 1,313, `z_declare_keyexpr` 903, the queryable's and the token's doors) | one declaration body of the session layer, generic over the entity's kind only where the work depends on it (its table, its sink), so the sequence is compiled once and each kind adds its row | the options' conversion and the out-pointer's write | yes: the sequence is held five times today |
| the write filter's rules | `write_filter.rs`, inlined into `z_declare_publisher` (597 B) and read by `publisher_write` | the session layer (`wz-capi-port`'s `FilterPlane`, where the matching plane already reads the same interest) | nothing | yes where the port already holds the interest's state; to be read body by body first |
| bytes, slices, strings | `bytes.rs` (`ByteBuf`, `Block`, `slice_from` for 13 doors, `store_slice` for 8), `string_array.rs`, the serializer | already one collections module of the crate (`bytes.rs`), each door one call | the conversion | no: each kind of work is one body today; moving it to another file only moves area |
| config and endpoint text | `config.rs` (`ConfigEntries`), `endpoint.rs` (`kept_text`, `write_text`) | already the config layer's | the key's number and the out-pointer | no, as above |
| the open | `z_open` 2,216 with `open_on_coop` inlined (one caller), `open_request` 1,488 | the session layer's open (`read_open`, `resolve_open` are already one body for `z_open` and `zext_config_get_device_requires`) | the config's handle and the options | no: inlined once, not held twice; the limits are W1's |

So the structural step that removes work is the first row: ONE declaration path for every
entity door, the kind-independent sequence (handle, gate, place, declare, fill, lend) written once
and the kind's row added by a trait of the kind, monomorphised only where the body depends on the
kind. Its order of work, each a commit that keeps the ABI and the tests:

1. Read the five declaration doors side by side and write the sequence each holds, with the
   refusal codes and their order (the ABI's contract; each door's tests pin it).
2. Introduce the declaration trait (the kind's table, its sink, its state's place and its loan)
   and the one generic body; move the publisher's door onto it, its tests unchanged.
3. Move the subscriber's, the queryable's, the token's and the declared key's doors, one commit
   each, each with the expected bytes read off the bodies it removes.
4. Read the write filter against `FilterPlane` and move what the port already holds.

The first row is shared with the sessions area's own declaration path (lane `sessions-shape-1128`
collapses the engine's four layers into one); its door half should land on that lane's result, not
beside it, so step 2 waits for that lane's trait shape or is designed with it.

### 7.1 Step 1, read: the sequence each door holds

Read on this branch's tree (`wz-capi-pico`), each door in its order of work; the codes are the
ones each step answers.

| door | before the session | session | key | place | declare and fill |
|---|---|---|---|---|---|
| `z_declare_publisher` | out null: `Z_ERR_NULL`; the options' encoding spent | `session_handle`: `Z_ERR_NULL` (a closed session is not refused here) | `outbound_keyexpr` | `take_entity(Publisher)`: out of memory | `try_fill_in_place` (`PlainPublisher::declare_entity_at`, the state's fields), `bind_publisher`, the handle written |
| `z_declare_subscriber` (`declare_subscriber_with`) | callback null: `Z_ERR_NULL`; the closure spent | `open_session_handle`: `Z_ERR_NULL`, `_Z_ERR_SESSION_CLOSED` | `outbound_keyexpr` | `take_entity(Subscriber)` | the sink, `fill_subscriber_place`, `declare_subscriber_in` (`EntityKey::non_wild_prefix`, the wire key, the retraction, `declare_subscriber_on_wire`, `refusal_code`), `settle_subscriber` |
| `z_declare_queryable` (`declare_queryable_in`) | the closure spent | after the key: `open_session_handle` (`queryable_place`) | `outbound_keyexpr`, before the session | `take_entity(Queryable)` | `fill_answering`, `declare_queryable_on` (`EntityKey::non_wild_prefix`, `declare_queryable_on_wire`) |
| `z_liveliness_declare_token` | out null | `open_session_handle` | `outbound_keyexpr` | `take_entity` | the declaration, then `fill` |
| `z_liveliness_declare_subscriber` | the closure spent | `open_session_handle` | `outbound_keyexpr` | `take_entity(Subscriber)` | `fill_subscriber_place`, `EntityKey::whole`, `declare_liveliness_subscriber_on_wire`, `settle_subscriber` |
| `z_declare_querier` | out nulled; the options' encoding spent | `session_handle` | `outbound_keyexpr` | `take_entity` | the declaration, then `fill_in_place` |
| `z_declare_keyexpr` | out null | `session_handle` | `outbound_keyexpr` | `Slot::take(Keyexpr)`, a process pool's place, not the session's arena | `DeclaredKeyexpr::declare`, then `fill` |

What the reading finds against the premise of step 2:

- **The work of the sequence is already one body.** Each step is a call of a body every door
  shares: `open_session_handle` and `outbound_keyexpr` (each out of line, one copy),
  `Slot::take_entity` (a call of `Lender::lend_into` with the kind's layout), `try_fill_in_place`
  and `fill` (a write). The doors' bytes of section 2 are the kind's own work (the publisher's
  write filter and QoS, the subscriber's key and sink). What each door holds of the sequence is
  the glue: three calls and their refusal branches, an estimated 40 to 80 B a door. A body generic
  over the kind, monomorphised for each, holds that glue again for each kind and removes nothing;
  only a body that is not generic (the session and the key read once, handed back together)
  removes it: an estimated -100 to -250 B over the seven doors.
- **The order and the codes differ, and that is the contract.** Three doors read the session with
  `session_handle` and do not refuse a closed one where the others answer
  `_Z_ERR_SESSION_CLOSED`; the queryable judges the key before it reads the session, so a key the
  gate refuses on a closed session answers the key's code there and the session's code at the
  subscriber; the declared key's place is a process pool's where every entity's is its
  session's. One declaration path fixes one order and one set of codes, and which one is the ABI's
  contract: each door's zenoh-pico counterpart must be read for the order of its checks first.

So step 2 as written (a trait and one generic body) is not taken: it would move code without
removing it. The step that does both is a declaration prologue, one body out of line that reads the
session (`open_session_handle`) and the key (`outbound_keyexpr`) in the order zenoh-pico's doors
check them and hands back both; each door then asks it for its place (the admit of
`sessions-shape-1128` section 5.3: the place taken, the fallible step) and fills it (the put). Its
order of work: (1) read the seven zenoh-pico doors for the order of their checks, and record
which wz doors differ; (2) the prologue, with the doors whose order already matches moved onto it;
(3) each door that differs moved in a commit of its own, its changed code named and tested. It
touches the same doors as D-HOLD of the sessions lane (the `EntityKey` hold handed to the row), so
it lands after D-HOLD, on its doors.
