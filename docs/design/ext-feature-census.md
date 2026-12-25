# Tests and gates that hold each extension capability

Status: reference, 2026-12-15.

An extension capability is a capability of a C ABI crate that the original the
crate stands in for does not turn on: its row of `deploy/wz-config.toml` names
the ABI in `abis` and leaves the original out of `upstream_on`. The library a
build that names nothing produces has none of them
(`scripts/lib/wz_config.py:7360`, `default_build_findings`). There are 101 of
`wz-capi-pico` and 17 of `wz-capi-c`.

This document is a census of what holds each of them: a row a capability, a
column a question. A cell is what a reading of the tree found, with the place
it was found, and `none` where the reading found nothing. No cell is an
inference: a capability that is plainly exercised by a test the reading does
not reach reads `none`, and section 6 says where the reading is narrow.

Every `file:line` is of the tree this document was added to.

## 1. The columns

**(a) On form: a test that exercises the capability in a build that has it.**
The first of these the reading found, and how many tests of that kind:

- `door`: a `#[test]` of the ABI crate whose body calls a door of the
  capability, with the first call and the door it names.
- `C`: a C program under the crate's `tests/` that calls one.
- `form`: a `#[test]` of the ABI crate compiled only in a build with the
  capability (its own `cfg`, its module's or file's, or the `required-features`
  of its target). The capability has no door of its own, or no test calls one.
- `branch`: a `#[test]` of the ABI crate whose body reads the capability
  (`cfg!(feature = ..)` or a statement under it), so one test asserts each
  form.
- `helper`: a file under the crate's `tests/` that reads the capability outside
  a `#[test]` body.
- `engine`: a `#[test]` of the crate the capability's line forwards to,
  compiled only with the forwarded feature or with the cfg that crate's build
  script makes of it; `engine-branch` where the test's body reads it. Shown
  where the ABI crate has no `door`, `C` or `form` test.

**(b) Off form.** Three questions of the build that names nothing.

- *Declared and exported* (`wz-capi-pico`): the value of the capability's
  switch in the ABI baseline of the arm that names no capability
  (`docs/abi/capi-pico/zenoh-pico--x86_64-linux-gnu.json`), how many of the
  capability's doors that baseline declares (`N+M`: N doors under the
  capability alone, M under it or another), and `held` where the capability has
  a door. `scripts/lib/capi_abi_baseline_gate.py` holds the baseline to the
  headers, and
  `crates/wz-integration-tests/tests/it/files/pico_abi_symbol_census.rs:620`
  holds the default library's `zext_*` exports to the baseline's declarations
  (section 4).
- *Behaviour*: `not`, a `#[test]` of the ABI crate compiled only without the
  capability; `branch`, as in (a); `policy`, the capability's line of
  `crates/wz-session-core/src/policy.rs:528`, which holds the policy the
  capability carries to upstream's value alone in a build that does not carry
  it; `engine-not` and `engine-branch`, as in (a), shown where the ABI crate
  has none of the others.

**(c) Full-capability profiles** (`wz-capi-pico`): `both` for
`configs/profiles/host-peer-ext-admin.conf` and its single-threaded twin
`host-peer-ext-admin-st.conf`, `mt` or `st` for one, `—` for neither.

**(d) Register**: the capability's id in the ABI register
(`docs/abi/capi-pico/register.toml`, `docs/abi/capi-c/register.toml`).

The **policy** column says whether a policy of the session core is bound to the
capability (`capability =` of a `[[policy]]` row).

## 2. wz-capi-pico

| Capability | Policy | (a) On form | (b) Switch · doors declared · export | (b) Behaviour | (c) | (d) |
|---|---|---|---|---|---|---|
| `multicast-declarations` | yes | branch ×1: `crates/wz-capi-pico/src/session.rs:6593`; engine wz-capi-coop `multicast-declarations` ×6: `crates/wz-capi-coop/src/engine/registry/counted.rs:313` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/session.rs:6593`; policy: `crates/wz-session-core/src/policy.rs:555` | — | 5 |
| `raweth-transport` | — | form ×1: `crates/wz-capi-pico/tests/it/files/raweth_door.rs:43` | 0 · no door | branch ×3: `crates/wz-capi-pico/src/device_requires.rs:456` | — | 6 |
| `advanced` | — | door ×11: `crates/wz-capi-pico/src/advanced.rs:2711` `zext_advanced_subscriber_get_losses` | 0 · 0 of 8 · held | not ×9: `crates/wz-capi-pico/src/last_timestamp.rs:432` | both | 11 |
| `advanced-source-retention` | yes | branch ×1: `crates/wz-capi-pico/src/advanced.rs:2769`; engine wz-ext-pubsub `advanced-retention` ×7: `crates/wz-ext-pubsub/src/advanced_cache/ring.rs:1510` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/advanced.rs:2769`; policy: `crates/wz-session-core/src/policy.rs:558` | — | 12 |
| `advanced-node-clock` | yes | form ×4: `crates/wz-capi-pico/src/pubsub.rs:1337` | 0 · no door | not ×1: `crates/wz-capi-pico/src/advanced_block.rs:1427`; policy: `crates/wz-session-core/src/policy.rs:559` | — | 13 |
| `advanced-time-grammar` | yes | form ×1: `crates/wz-capi-pico/src/advanced_block.rs:1025` | 0 · no door | branch ×2: `crates/wz-capi-pico/src/advanced.rs:3201`; policy: `crates/wz-session-core/src/policy.rs:560` | — | 14 |
| `advanced-miss-self-retract` | yes | engine wz-session-core `ext-listeners-reentrant` ×8: `crates/wz-session-core/src/ext_listeners/tests.rs:223` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:561` | — | 15 |
| `advanced-number-after-time` | — | branch ×1: `crates/wz-capi-pico/src/advanced_block.rs:1403`; engine wz-ext-pubsub `number-after-time` ×1: `crates/wz-ext-pubsub/src/advanced_publisher/tests.rs:364` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/advanced_block.rs:1403` | — | 100 |
| `advanced-periodic-at-declare` | — | branch ×1: `crates/wz-capi-pico/src/advanced.rs:2814`; engine wz-ext-pubsub `periodic-jobs-at-declare` ×1: `crates/wz-ext-pubsub/src/advanced_subscriber/options.rs:977` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/advanced.rs:2814` | — | 101 |
| `scout-group-socket` | yes | branch ×1: `crates/wz-capi-pico/src/scout.rs:1405`; engine wz-capi-coop `scout-group-socket` ×4: `crates/wz-capi-coop/src/scout/tests.rs:447` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/scout.rs:1405`; policy: `crates/wz-session-core/src/policy.rs:565` | — | 16 |
| `scout-rx-verdicts` | yes | branch ×1: `crates/wz-capi-pico/src/scout.rs:1437`; engine wz-capi-coop `scout-rx-verdicts` ×12: `crates/wz-capi-coop/src/scout/tests.rs:615` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/scout.rs:1437`; policy: `crates/wz-session-core/src/policy.rs:566` | — | 17 |
| `clock-source` | — | door ×3: `crates/wz-capi-pico/src/clock_source.rs:123` `zext_clock_source_register` | 0 · 0 of 3 · held | not ×2: `crates/wz-capi-pico/src/advanced_block.rs:1427` | both | 18 |
| `event-ring` | — | door ×5: `crates/wz-capi-pico/src/event_log.rs:254` `zext_event_read` | 0 · 0 of 4 · held | branch ×2: `crates/wz-capi-pico/src/additional_view_tests.rs:346` | both | 19 |
| `supervision` | — | door ×2: `crates/wz-capi-pico/tests/observation_links.rs:144` `zext_closure_supervision` | 0 · 0 of 14 · held | branch ×2: `crates/wz-capi-pico/src/config_policy.rs:2957` | both | 20 |
| `resource-snapshot` | — | door ×3: `crates/wz-capi-pico/tests/observation_links.rs:174` `zext_snapshot_poll` | 0 · 0 of 4 · held | engine-branch wz-session-core `resource-snapshot` ×1: `crates/wz-session-core/src/resource_snapshot.rs:1374` | both | 21 |
| `session-memory` | — | door ×2: `crates/wz-capi-pico/src/session_memory.rs:235` `zext_session_get_memory` | 0 · 0 of 2 · held | none | both | 22 |
| `panic-report-formatted` | — | form ×2: `crates/wz-capi-pico/src/os/no_std_host.rs:984` | 0 · no door | none | — | 110 |
| `declarations-synced-event` | — | branch ×1: `crates/wz-capi-pico/tests/it/files/decl_watch_doors.rs:344`; engine-branch wz-capi-coop `declarations-synced-event` ×2: `crates/wz-capi-coop/src/tests/arena.rs:2768` | 0 · 0 of 0+15 · held | branch ×1: `crates/wz-capi-pico/tests/it/files/decl_watch_doors.rs:344` | both | 23 |
| `remote-declaration-watch` | — | branch ×2: `crates/wz-capi-pico/tests/it/files/decl_watch_doors.rs:345`; engine wz-capi-coop `remote-declaration-watch` ×1: `crates/wz-capi-coop/src/engine/registry.rs:3836` | 0 · 0 of 0+15 · held | branch ×2: `crates/wz-capi-pico/tests/it/files/decl_watch_doors.rs:345` | both | 24 |
| `gossip` | — | form ×13: `crates/wz-capi-pico/src/config_policy.rs:3057` | 0 · no door | none | — | 25 |
| `unstable-api` | — | form ×17: `crates/wz-capi-pico/src/cancellation.rs:353` | not defined · no door | not ×2: `crates/wz-capi-pico/src/pubsub.rs:3725` | both | 26 |
| `connectivity` | — | door ×6: `crates/wz-capi-pico/src/connectivity.rs:1060` `zext_internal_link_event_with_cause_check` | 0 · 0 of 18 · held | not ×1: `crates/wz-capi-pico/src/session_ext.rs:459` | both | 27 |
| `link-event-cause` | — | door ×4: `crates/wz-capi-pico/src/connectivity.rs:1060` `zext_internal_link_event_with_cause_check` | 0 · 0 of 16 · held | none | both | 28 |
| `link-facts` | — | door ×2: `crates/wz-capi-pico/src/link_facts.rs:402` `zext_link_get_facts` | 0 · 0 of 2 · held | none | both | 29 |
| `admin-space` | — | form ×21: `crates/wz-capi-pico/src/admin_space.rs:769` | 0 · no door | not ×2: `crates/wz-capi-pico/src/callbacks.rs:872` | both | 30 |
| `local-subscriber` | yes | form ×6: `crates/wz-capi-pico/tests/it/files/client_only_dials_a_listener.rs:1504` | 0 · no door | branch ×5: `crates/wz-capi-pico/src/advanced.rs:1054`; policy: `crates/wz-session-core/src/policy.rs:556` | — | 31 |
| `local-queryable` | yes | form ×6: `crates/wz-capi-pico/tests/it/files/client_only_dials_a_listener.rs:726` | 0 · no door | branch ×7: `crates/wz-capi-pico/src/version_info.rs:307`; policy: `crates/wz-session-core/src/policy.rs:557` | — | 32 |
| `session-step` | — | door ×12: `crates/wz-capi-pico/src/drive_mode.rs:406` `zext_session_step` | 0 · 0 of 6 · held | none | mt | 34 |
| `config-drive` | — | door ×4: `crates/wz-capi-pico/src/drive_mode.rs:225` `zext_config_set_drive` | 0 · 0 of 1 · held | none | mt | 35 |
| `redeclare` | — | door ×2: `crates/wz-capi-pico/src/redeclare.rs:125` `zext_session_redeclare` | 0 · 0 of 4 · held | none | both | 36 |
| `testing-doors` | — | door ×3: `crates/wz-capi-pico/src/transmit_hold.rs:96` `zext_session_hold_transmit` | 0 · 0 of 1 · held | none | — | 104 |
| `transmit-hold` | — | form ×1: `crates/wz-capi-pico/src/transmit_hold.rs:163` | 0 · no door | not ×1: `crates/wz-capi-pico/src/transmit_hold.rs:139` | — | 37 |
| `open-declared` | — | door ×2: `crates/wz-capi-pico/src/open_declared.rs:1127` `zext_open_options_default` | 0 · 0 of 4 · held | none | both | 38 |
| `link-peer` | — | door ×4: `crates/wz-capi-pico/src/get.rs:2371` `zext_reply_get_link_peer` | 0 · 0 of 3 · held | none | both | 39 |
| `get-to-peer` | — | form ×6: `crates/wz-capi-pico/src/get_to_peer.rs:135` | 0 · 0 of 0+2 · held | branch ×1: `crates/wz-capi-pico/src/get_end.rs:706` | both | 40 |
| `get-options` | — | door ×2: `crates/wz-capi-pico/src/get_end.rs:1027` `zext_liveliness_get` | 0 · 0 of 2+2 · held | not ×1: `crates/wz-capi-pico/src/callbacks.rs:897` | both | 41 |
| `callbacks-refused` | — | door ×1: `crates/wz-capi-pico/src/ffi.rs:551` `zext_callbacks_get_refused` | 0 · 0 of 1 · held | branch ×1: `crates/wz-capi-pico/src/ffi.rs:550` | both | 42 |
| `locality-check` | — | door ×1: `crates/wz-capi-pico/src/locality.rs:144` `zext_locality_allows_local` | 0 · 0 of 2 · held | none | both | 43 |
| `encoding-parts` | — | door ×4: `crates/wz-capi-pico/src/encoding_parts.rs:160` `zext_encoding_get_parts` | 0 · 0 of 1 · held | none | both | 44 |
| `publication-options` | — | form ×10: `crates/wz-capi-pico/src/publication.rs:1914` | 0 · 0 of 0+10 · held | branch ×4: `crates/wz-capi-pico/src/publication.rs:1606` | both | 45 |
| `publisher-settings` | — | door ×3: `crates/wz-capi-pico/src/publication.rs:2892` `zext_publisher_get_settings` | 0 · 0 of 3 · held | branch ×1: `crates/wz-capi-pico/src/publication.rs:2881` | both | 46 |
| `link-tls` | — | helper: `crates/wz-capi-pico/tests/no_heap_after_open.rs:606` | 0 · no door | none | both | 47 |
| `tls-mbedtls` | — | door ×2: `crates/wz-capi-pico/src/tls_memory.rs:72` `zext_tls_memory_place` | 0 · 0 of 2 · held | branch ×2: `crates/wz-capi-pico/src/endpoint.rs:406` | both | 48 |
| `e2e-sender` | — | door ×12: `crates/wz-capi-pico/src/e2e_sender.rs:483` `zext_e2e_sender_options_default` | 0 · 0 of 14+7 · held | none | both | 49 |
| `e2e-receiver` | — | door ×18: `crates/wz-capi-pico/src/e2e_receiver.rs:705` `zext_e2e_receiver_options_default` | 0 · 0 of 12+7 · held | none | both | 50 |
| `e2e-sender-demux` | — | door ×3: `crates/wz-capi-pico/src/e2e_receiver.rs:770` `zext_e2e_receiver_get_counts` | 0 · 0 of 2 · held | not ×2: `crates/wz-capi-pico/tests/it/files/e2e_doors.rs:493` | both | 51 |
| `instance-key` | — | door ×12: `crates/wz-capi-pico/src/instance_key.rs:994` `zext_instance_keyer_options_default` | 0 · 0 of 17+7 · held | none | both | 52 |
| `segment-sender` | — | door ×9: `crates/wz-capi-pico/src/segment_sender.rs:690` `zext_segment_put_options_default` | 0 · 0 of 12 · held | none | both | 53 |
| `transfer-receiver` | — | door ×12: `crates/wz-capi-pico/src/transfer_receiver.rs:1369` `zext_transfer_receiver_storage_size` | 0 · 0 of 21 · held | none | both | 106 |
| `transfer-sender` | — | door ×11: `crates/wz-capi-pico/src/transfer_sender.rs:637` `zext_transfer_sender_options_default` | 0 · 0 of 13 · held | none | both | 105 |
| `e2e-supervision` | — | door ×12: `crates/wz-capi-pico/src/stream_supervision.rs:945` `zext_stream_supervisor_new` | 0 · 0 of 28+7 · held | branch ×2: `crates/wz-capi-pico/src/config_policy.rs:2967` | both | 54 |
| `replay-cache` | — | door ×14: `crates/wz-capi-pico/src/replay_publisher.rs:1155` `zext_replay_serve_options_default` | 0 · 0 of 31+7 · held | branch ×1: `crates/wz-capi-pico/src/door.rs:825` | both | 55 |
| `message-catalog` | — | door ×10: `crates/wz-capi-pico/src/message_catalog.rs:793` `zext_message_catalog_get_entry` | 0 · 0 of 17+7 · held | branch ×2: `crates/wz-capi-pico/src/config_policy.rs:2985` | both | 56 |
| `message-payload` | — | door ×10: `crates/wz-capi-pico/src/message_payload.rs:1330` `zext_message_payload_options_default` | 0 · 0 of 34 · held | none | both | 57 |
| `proto-text` | — | door ×2: `crates/wz-capi-pico/tests/it/files/instance_key_doors.rs:789` `zext_instance_keyer_new` | 0 · 0 of 2 · held | none | both | 58 |
| `app-transport` | — | door ×13: `crates/wz-capi-pico/src/app_transport.rs:738` `zext_transport_new` | 0 · 0 of 12 · held | branch ×4: `crates/wz-capi-pico/src/config_policy.rs:2174` | both | 59 |
| `time-base` | — | door ×14: `crates/wz-capi-pico/src/ext_interface.rs:764` `zext_time_base_new` | 0 · 0 of 10 · held | not ×2: `crates/wz-capi-pico/src/stream_supervision.rs:1221` | both | 60 |
| `object-pool` | — | door ×9: `crates/wz-capi-pico/src/object_pool.rs:824` `zext_object_pool_storage_size` | 0 · 0 of 6 · held | none | both | 61 |
| `object-pool-region` | — | door ×3: `crates/wz-capi-pico/src/session_region.rs:349` `zext_session_region_get_state` | 0 · 0 of 3 · held | branch ×1: `crates/wz-capi-pico/tests/object_pool_doors.rs:493` | both | 62 |
| `placed-channels` | — | door ×10: `crates/wz-capi-pico/src/placed_channel.rs:1136` `zext_channel_options_default` | 0 · 0 of 32 · held | none | both | 63 |
| `shared-key-ids` | — | door ×4: `crates/wz-capi-pico/src/key_ids.rs:256` `zext_config_set_key_ids` | 0 · 0 of 2 · held | not ×1: `crates/wz-capi-pico/src/config_policy.rs:2204` | both | 64 |
| `link-settings` | — | door ×2: `crates/wz-capi-pico/src/link_settings.rs:409` `zext_link_settings_default` | 0 · 0 of 2 · held | none | both | 65 |
| `switch-doors` | — | door ×8: `crates/wz-capi-pico/src/link_reads.rs:902` `zext_declare_subscriber` | 0 · 0 of 11+6 · held | branch ×5: `crates/wz-capi-pico/src/publication.rs:1638` | both | 66 |
| `publish-retry` | — | form ×9: `crates/wz-capi-pico/src/door_links.rs:104` | 0 · 0 of 0+8 · held | branch ×2: `crates/wz-capi-pico/src/publication.rs:1630` | both | 67 |
| `keyexpr-on-links` | — | door ×3: `crates/wz-capi-pico/src/link_reads.rs:491` `zext_keyexpr_get_link_set` | 0 · 0 of 3 · held | branch ×2: `crates/wz-capi-pico/src/link_reads.rs:490` | both | 68 |
| `matching-links` | — | door ×3: `crates/wz-capi-pico/src/link_reads.rs:446` `zext_publisher_get_matching_links` | 0 · 0 of 2 · held | engine-not wz-capi-coop `filter-links` ×1: `crates/wz-capi-coop/src/tests/link_sets.rs:575` | both | 69 |
| `link-set-reads` | — | door ×5: `crates/wz-capi-pico/src/link_reads.rs:481` `zext_publisher_get_link_set` | 0 · 0 of 5 · held | branch ×1: `crates/wz-capi-pico/src/link_reads.rs:480` | both | 70 |
| `entity-link-table` | — | door ×2: `crates/wz-capi-pico/src/link_table.rs:304` `zext_config_set_link_sets` | 0 · 0 of 1 · held | not ×1: `crates/wz-capi-pico/src/config_policy.rs:3055` | both | 71 |
| `token-state` | — | door ×1: `crates/wz-capi-pico/src/token_state.rs:216` `zext_liveliness_token_get_state` | 0 · 0 of 1 · held | none | both | 72 |
| `key-set-closed` | — | door ×1: `crates/wz-capi-pico/src/key_set.rs:353` `zext_config_set_key_set` | 0 · 0 of 1 · held | branch ×1: `crates/wz-capi-pico/src/session.rs:2351` | both | 73 |
| `config-policy` | — | door ×5: `crates/wz-capi-pico/src/advanced.rs:3191` `zext_config_set_policy` | 0 · 0 of 2 · held | not ×2: `crates/wz-capi-pico/src/config_policy.rs:3283` | both | 74 |
| `conformance-digest` | — | door ×1: `crates/wz-capi-pico/src/conformance.rs:48` `zext_conformance_digest` | 0 · 0 of 1 · held | none | both | 75 |
| `capability-query` | — | door ×2: `crates/wz-capi-pico/src/capability.rs:66` `zext_capability_present` | 0 · 0 of 1 · held | none | both | 76 |
| `config-document` | — | door ×10: `crates/wz-capi-pico/src/config_policy.rs:2039` `zext_config_apply_document` | 0 · 0 of 2 · held | branch ×3: `crates/wz-capi-pico/src/config_policy.rs:1695` | both | 77 |
| `device-requires` | — | door ×1: `crates/wz-capi-pico/src/device_requires.rs:764` `zext_config_get_device_requires` | 0 · 0 of 1 · held | none | both | 78 |
| `tx-expiry-run` | — | helper: `crates/wz-capi-pico/tests/no_heap_after_open.rs:605`; engine wz-session-core `tx-expiry-run` ×6: `crates/wz-session-core/src/policy_document.rs:3340` | 0 · no door | not ×1: `crates/wz-capi-pico/src/config_limits.rs:354` | both | 80 |
| `tx-fragment-credit` | yes | engine wz-capi-coop `tx-fragment-credit` ×10: `crates/wz-capi-coop/src/tests/group.rs:3405` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:569` | — | 81 |
| `tx-held-wait` | yes | engine wz-capi-coop `tx-held-wait` ×31: `crates/wz-capi-coop/src/tests/congestion.rs:136` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:570` | — | 82 |
| `dial-in-flight` | yes | engine wz-capi-coop `dial-in-flight` ×8: `crates/wz-capi-coop/src/tests/sim.rs:3077` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:571` | — | 84 |
| `dial-address-reader` | yes | branch ×1: `crates/wz-capi-pico/src/device_requires.rs:552`; engine wz-capi-coop `dial-address-reader` ×6: `crates/wz-capi-coop/src/tests/link_policies.rs:163` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/device_requires.rs:552`; policy: `crates/wz-session-core/src/policy.rs:572` | — | 85 |
| `listen-in-background` | yes | engine wz-capi-coop `listen-in-background` ×2: `crates/wz-capi-coop/src/tests/app_listen.rs:484` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:573` | — | 111 |
| `accept-pending-close` | yes | engine wz-capi-coop `accept-pending-close` ×1: `crates/wz-capi-coop/src/tests/listen.rs:587` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:574` | — | 112 |
| `config-limits` | — | form ×40: `crates/wz-capi-pico/src/advanced.rs:2905` | 0 · no door | not ×2: `crates/wz-capi-pico/src/config.rs:949` | both | 86 |
| `interest-future` | yes | engine wz-session-core `interest-future` ×29: `crates/wz-session-core/src/session_tables/tests.rs:5997` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:575` | — | 87 |
| `interest-answer` | yes | form ×1: `crates/wz-capi-pico/tests/it/files/app_transport_doors.rs:1579` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:576` | — | 88 |
| `multicast-locator-keys` | — | branch ×1: `crates/wz-capi-pico/src/group_binding.rs:301`; engine wz-session-core `multicast-locator-keys` ×1: `crates/wz-session-core/src/group_locator.rs:424` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/group_binding.rs:301` | both | 89 |
| `query-replies-with-final` | yes | engine wz-capi-coop `query-replies-with-final` ×2: `crates/wz-capi-coop/src/tests/queryable.rs:157` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:577` | — | 90 |
| `multicast-send-hold` | yes | engine wz-capi-coop `multicast-send-hold` ×14: `crates/wz-capi-coop/src/tests/group.rs:3405` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:578` | — | 91 |
| `multicast-beside-unicast` | — | form ×1: `crates/wz-capi-pico/src/session.rs:5010` | 0 · no door | engine-not wz-capi-coop `multicast-beside-unicast` ×6: `crates/wz-capi-coop/src/tests/arena.rs:900` | — | 102 |
| `group-shared-port` | — | engine wz-capi-coop `group-shared-port` ×3: `crates/wz-capi-coop/src/host_group.rs:299` | 0 · no door | engine-not wz-capi-coop `group-shared-port` ×2: `crates/wz-capi-coop/src/host_group.rs:171` | — | 113 |
| `udp-listen` | — | form ×1: `crates/wz-capi-pico/tests/it/files/udp_batches_fit_a_datagram.rs:151` | 0 · no door | engine-not wz-capi-coop `udp-listen` ×1: `crates/wz-capi-coop/src/tests.rs:5253` | both | 92 |
| `link-admission` | yes | form ×1: `crates/wz-capi-pico/tests/it/files/mutual_dial.rs:255` | 0 · no door | policy: `crates/wz-session-core/src/policy.rs:579` | — | 93 |
| `accept-cookie` | — | engine wz-capi-coop `accept-cookie` ×12: `crates/wz-capi-coop/src/tests.rs:4787` | 0 · no door | engine-not wz-capi-coop `accept-cookie` ×2: `crates/wz-capi-coop/src/tests.rs:4817` | — | 94 |
| `face-send-places` | — | engine wz-capi-coop `cfg wz_face_places` ×14: `crates/wz-capi-coop/src/engine.rs:22097` | 0 · no door | engine-not wz-capi-coop `cfg wz_face_places` ×2: `crates/wz-capi-coop/src/engine.rs:22378` | — | 95 |
| `concurrent-reads` | — | engine wz-capi-coop `cfg wz_leaders` ×15: `crates/wz-capi-coop/src/engine/leader_seat.rs:185` | 0 · no door | engine-not wz-capi-coop `cfg wz_leaders` ×2: `crates/wz-capi-coop/src/tests/listen_host.rs:1606` | — | 107 |
| `reassembly-router` | — | engine wz-capi-coop `reassembly-router` ×11: `crates/wz-capi-coop/src/tests.rs:2258` | 0 · no door | engine-not wz-capi-coop `reassembly-router` ×3: `crates/wz-capi-coop/src/tests/face_rejoin.rs:121` | — | 109 |
| `handshake-regions` | yes | branch ×1: `crates/wz-capi-pico/src/session.rs:6422`; engine-branch wz-session-core `handshake-regions` ×8: `crates/wz-session-core/src/inbound.rs:4318` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/session.rs:6422`; policy: `crates/wz-session-core/src/policy.rs:580` | — | 96 |
| `ext-body-rules` | yes | branch ×2: `crates/wz-capi-pico/src/scout.rs:1504`; engine wz-session-core `ext-body-rules` ×13: `crates/wz-session-core/src/ext_admit.rs:3284` | 0 · no door | branch ×2: `crates/wz-capi-pico/src/scout.rs:1504`; policy: `crates/wz-session-core/src/policy.rs:581` | — | 97 |
| `outbound-key-canon` | yes | form ×2: `crates/wz-capi-pico/src/entity_handle.rs:363` | 0 · no door | branch ×3: `crates/wz-capi-pico/tests/it/files/listener_multipeer.rs:640`; policy: `crates/wz-session-core/src/policy.rs:582` | — | 98 |
| `scouting-ext-read-past` | yes | branch ×1: `crates/wz-capi-pico/src/scout.rs:1470`; engine-branch wz-session-core `scouting-ext-read-past` ×2: `crates/wz-session-core/src/ext_admit.rs:3415` | 0 · no door | branch ×1: `crates/wz-capi-pico/src/scout.rs:1470`; policy: `crates/wz-session-core/src/policy.rs:568` | — | 99 |
| `declaration-refusal-excludes` | — | engine wz-capi-coop `declaration-refusal-excludes` ×2: `crates/wz-capi-coop/src/tests/multilink_join.rs:701` | 0 · no door | engine-branch wz-capi-coop `declaration-refusal-excludes` ×1: `crates/wz-capi-coop/src/engine/replay.rs:3346` | — | 103 |

## 3. wz-capi-c

`crates/wz-capi-c/include/wz_capi_c.h` declares every `wz_capi_c_*` door in
every build: no door stands under a feature switch (the one conditional of the
header is `Z_FEATURE_UNSTABLE_API`). So the off form of a door here is a
declared function the library does not export. **Doors** counts the exported
functions the crate compiles only with the capability, upstream's names among
them (`advanced`).

| Capability | Doors | (a) On form | (b) Behaviour | (b) Export | (c) | (d) |
|---|---|---|---|---|---|---|
| `advanced` | 46 | door ×10: `crates/wz-capi-c/src/advanced.rs:2214` `ze_advanced_subscriber_declare_background_sample_miss_listener` | none | none | — | none |
| `advanced-periodic-at-declare` | — | branch ×1: `crates/wz-capi-c/src/advanced.rs:2397`; engine wz-ext-pubsub `periodic-jobs-at-declare` ×1: `crates/wz-ext-pubsub/src/advanced_subscriber/options.rs:977` | branch ×1: `crates/wz-capi-c/src/advanced.rs:2397` | no door | — | none |
| `clock-source` | 3 | door ×4: `crates/wz-capi-c/src/clock_source.rs:130` `wz_capi_c_clock_source_register` | engine-not wz-session-core `clock-source` ×1: `crates/wz-session-core/src/clock_standing.rs:162` | none | — | none |
| `event-ring` | 4 | door ×2: `crates/wz-capi-c/src/event_log.rs:184` `wz_capi_c_event_emit` | none | none | — | none |
| `supervision` | 7 | door ×3: `crates/wz-capi-c/src/supervision.rs:153` `wz_capi_c_supervision_start` | engine-branch wz-session-core `supervision` ×1: `crates/wz-session-core/src/resource_snapshot.rs:1378` | none | — | none |
| `resource-snapshot` | 4 | door ×3: `crates/wz-capi-c/src/snapshot.rs:148` `wz_capi_c_snapshot_poll` | engine-branch wz-session-core `resource-snapshot` ×1: `crates/wz-session-core/src/resource_snapshot.rs:1374` | none | — | none |
| `group` | 39 | door ×1: `crates/wz-capi-c/src/session/coop_engine.rs:6049` `wz_capi_c_member_options_default` | none | none | — | none |
| `e2e-sender` | 8 | C ×1: `crates/wz-capi-c/tests/c_e2e_sender_consumer.c:101` `wz_capi_c_internal_e2e_sender_null` | none | none | — | none |
| `config-verdict` | 26 | door ×10: `crates/wz-capi-c/src/config_verdict.rs:1367` `wz_capi_c_config_validate_topology` | none | none | — | none |
| `identity-make` | 1 | door ×1: `crates/wz-capi-c/src/identity.rs:394` `wz_capi_c_identity_make` | none | none | — | none |
| `lifecycle-doors` | 2 | door ×2: `crates/wz-capi-c/src/lifecycle.rs:304` `wz_capi_c_lifecycle_key` | none | none | — | none |
| `segment-sender` | 10 | C ×1: `crates/wz-capi-c/tests/c_segment_sender_consumer.c:100` `wz_capi_c_segment_sender_new` | none | none | — | none |
| `time-base` | 8 | door ×3: `crates/wz-capi-c/src/session/coop_engine.rs:6529` `wz_capi_c_time_base_new` | none | none | — | none |
| `shared-key-ids` | — | form ×3: `crates/wz-capi-c/src/config.rs:2426` | not ×1: `crates/wz-capi-c/src/config.rs:2472` | no door | — | none |
| `rx-callback-offload` | 3 | door ×3: `crates/wz-capi-c/src/offload.rs:652` `wz_capi_c_offload_options_default` | none | none | — | none |
| `switch-doors` | 13 | door ×4: `crates/wz-capi-c/src/session/coop_engine.rs:7864` `wz_capi_c_put_ext` | none | none | — | none |
| `lease-expiry-close` | — | engine wz-session-core `lease-expiry-close` ×1: `crates/wz-session-core/src/session_actions/bundle_tests.rs:8856` | engine-not wz-session-core `lease-expiry-close` ×1: `crates/wz-session-core/src/session_actions/bundle_tests.rs:8903` | no door | — | none |

The two full-capability profiles are of the pico ABI, so column (c) is empty here, and
the register `docs/abi/capi-c/register.toml` has no `[[capability]]` row.

## 4. What holds every row at once

- **No extension in a build that names nothing.**
  `scripts/lib/wz_config.py:7360` (`default_build_findings`, a rule of
  `--check`) holds each ABI crate's cargo default to its defconfig, which has
  every extension off.
- **Nothing declared.** `scripts/lib/capi_abi_baseline_gate.py:297` reads the
  headers under the `config.h` of each arm; the arm `zenoh-pico` is the build
  that names nothing, and its baseline declares 84 `zext_*` functions:
  `zext_version_info`, `zext_session_set_history_queryables` (under
  `Z_FEATURE_QUERYABLE`) and 82 inline helpers of the handle types.
- **Nothing exported** (`wz-capi-pico`).
  `crates/wz-integration-tests/tests/it/files/pico_abi_symbol_census.rs:620`
  (`the_default_library_exports_no_door_its_headers_leave_out`), with its
  control at `:587`, added with this census: the `zext_*` symbols of the
  default library are among the functions that baseline declares. It reads the
  built library, so it runs in the lane that builds it
  (`scripts/run-ci.sh:20403`). Before it, the reading found the exports of a
  library held to its declarations only for the feature list of
  `scripts/pico-additional-forms.sh:35`.
- **A carried policy stays upstream's.**
  `crates/wz-session-core/src/policy.rs:528`: `on` is in a policy's domain
  exactly where the build carries the capability.
- **The wire of the default build against zenoh-pico** was not read capability
  by capability. The drop-in legs of Layers E, E5, E10, M, S and Z link the
  reference form of the library, the features a reference `config.h` states,
  and Layers Epico and C1cc link the default form
  (`crates/wz-integration-tests/src/lib.rs:928`, `:931`); which of their tests
  compare the wire with zenoh-pico's is not part of this census. Section 7 is
  the design of the test that reads it.

## 5. What the census found

**(a) On form.** No row of either ABI is `none`. Of the 101 of `wz-capi-pico`:
52 have a test that calls a door, 19 a test of the form, 13 a test that
branches on it, and 17 have no test in the ABI crate that the reading reached:

- engine tests only: `advanced-miss-self-retract`, `tx-fragment-credit`,
  `tx-held-wait`, `dial-in-flight`, `listen-in-background`,
  `accept-pending-close`, `interest-future`, `query-replies-with-final`,
  `multicast-send-hold`, `group-shared-port`, `accept-cookie`,
  `face-send-places`, `concurrent-reads`, `reassembly-router`,
  `declaration-refusal-excludes`;
- a round of a measuring test (`helper`) and engine tests: `tx-expiry-run`;
- a round of a measuring test alone: `link-tls`, the switch of the `tls/` link,
  which a build has only with a secure channel
  (`crates/wz-capi-pico/src/lib.rs:205`); the tests of that link stand under
  `tls-mbedtls`.

Each of the first group is a behaviour of the engine with no door, and its
tests are the engine's. `transmit-hold` was one of them with a door of its own
(`zext_session_hold_transmit`, declared under `testing-doors`) that no test
called in a build with the hold; `crates/wz-capi-pico/src/transmit_hold.rs:163`
is that test, added with this census.

**(b) Behaviour.** 29 rows of `wz-capi-pico` are `none`: `session-memory`,
`panic-report-formatted`, `gossip`, `link-event-cause`, `link-facts`,
`session-step`, `config-drive`, `redeclare`, `testing-doors`, `open-declared`,
`link-peer`, `locality-check`, `encoding-parts`, `link-tls`, `e2e-sender`,
`e2e-receiver`, `instance-key`, `segment-sender`, `transfer-receiver`,
`transfer-sender`, `message-payload`, `proto-text`, `object-pool`,
`placed-channels`, `link-settings`, `token-state`, `conformance-digest`,
`capability-query`, `device-requires`. All but `panic-report-formatted`,
`gossip`, `link-tls` have doors, so their off form is the doors' absence, which
the declared and exported column holds; what a build without them does where a
program of the on form would have called them is not a question a test asks. 11
rows of `wz-capi-c` are `none`: `advanced`, `event-ring`, `group`,
`e2e-sender`, `config-verdict`, `identity-make`, `lifecycle-doors`,
`segment-sender`, `time-base`, `rx-callback-offload`, `switch-doors`.

**(b) Export, wz-capi-c.** `none` for every row with a door. The header
declares each door in every build, `scripts/lib/capi_c_wz_door_header.py`
compares the header with the crate's sources whatever their `cfg`, and the
symbol census of the built library
(`crates/wz-integration-tests/tests/it/files/zenoh_c_abi_symbol_census.rs:832`)
counts upstream's prefixes only: it holds the functions of `advanced`, which
carry upstream's names, to the oracle library of the arm it is paired with, and
reads no `wz_capi_c_*` name. No gate reads the `wz_capi_c_*` exports of a build
against the capabilities it has.
`crates/wz-integration-tests/tests/it/files/zenoh_c_abi_capability_doors.rs`,
added after the census, is that gate: a table of the doors of each capability,
held to the `cfg` each door stands under and to the register, with the default
library exporting no door of the table and the library a lane builds with
capabilities on exporting the doors of those and of no other.

**(c) Full-capability profiles.** 61 capabilities are on in both, `session-step`,
`config-drive` in the multi-threaded one alone, and 38 in neither. On in them with
no `door` or `form` test in the ABI crate: `declarations-synced-event`,
`remote-declaration-watch`, `link-tls`, `tx-expiry-run`,
`multicast-locator-keys`. On in them with `none` under (b) behaviour: 26 of the 29
above.

**(d) Register.** Every row of `wz-capi-pico` has an id. No row of `wz-capi-c`
has one: its register holds revisions and symbols and no capability.

**A pin that describes another build.**
`scripts/lib/capability_cost_gate.py:1613` (`pico-default`) pins the default
library at `exports=834` (`:1661`) with the note "every capability on"
(`:1662`). The default build has no extension (`default_build_findings` holds
it so), so the count and the note describe the build it was before.

## 6. How the cells were read, and what the reading misses

The doors of `wz-capi-pico` are the `zext_*` functions declared in
`crates/wz-capi-core/include/zext.h`, `zext/*.h`, `zext_spi.h` and
`zext_testing.h`, each with the preprocessor conditions it stands under; a
condition names a capability by `ZEXT_FEATURE_<ID>` or by the upstream switch
the declaration maps to it. Those of `wz-capi-c` are the `#[no_mangle]`
functions of the crate under a `cfg` that requires the capability.

Tests are the `#[test]` functions of the ABI crates and of the crates their
capabilities forward to, each with the `cfg` of the function, of the modules
around it, of its file and of its target. The reading is of the source text:

- a door a test calls only through a helper function is not counted as `door`;
- `form` says the test is compiled only with the capability, not that its body
  reaches the capability's code;
- a test whose name or module the capability's `cfg` reaches through a macro is
  not found;
- a cfg the engine's build script sets for the capability is read as the
  capability's though another feature sets it too (`wz_face_places`, which
  `threads` sets as well);
- the engine half is the feature of the capability's own name, the core's
  `carries-<capability>`, or the one feature the capability's manifest line
  names for it under another name; a capability whose engine half is spread
  over several features reads only those.

A `none` is therefore a place to look, and a cell that is not `none` is a place
to start reading, not a proof of coverage.

## 7. Design: the wire of the default build against zenoh-pico, capability by capability

Section 4 ends on what the census did not read. This section is the design of
the test that reads it, written before the test. Its `file:line`s are of the
tree the section was added to.

### 7.1 The claim, and what holds it now

The claim: a program written against zenoh-pico's API, run on the library a
build that names nothing produces, puts on the wire what the same program puts
there on zenoh-pico built with zenoh-pico's own defaults.

Parts of it are held, and no test reads it:

- **By construction.** The default build has no extension feature
  (`scripts/lib/wz_config.py:7368`), declares and exports no door of one
  (section 4), and a policy admits `on` only where the build carries its
  capability (`crates/wz-session-core/src/policy.rs:528`). Each says the code
  of a capability is absent. None reads a byte a peer receives.
- **The compile-twice legs** (`pico_*_twice_and_diff.rs`, 12 files, and
  `pico_connectivity_diff.rs`) compare what one program prints on the two
  libraries. The wz side is the default form in the three lanes that state it
  (`scripts/run-ci.sh:20351`, `:22751`, `:28189`) and the reference form in
  the others. The zenoh-pico side is one library in every lane, built with five
  switches over zenoh-pico's defaults
  (`scripts/build-zenoh-pico-cli.sh:554`–`:559`: the unstable API, the
  advanced publisher and subscriber, the serial and TLS links, connectivity).
- **One test reads the wire**,
  `crates/wz-integration-tests/tests/it/files/pico_additional_split_wire.rs`,
  and it compares two forms of wz with each other.

So the zenoh-pico of every comparison is a build zenoh-pico's defaults do not
produce, the comparisons read a program's output and not the wire, and none is
of one capability.

### 7.2 Which capabilities the wire can tell

A capability reaches the wire of a program that calls zenoh-pico's API alone
only if it acts without a door of its own being called.

- **57 rows have doors** (section 2, column (b)). The default library exports
  none of them and the default headers declare none, so the program of the
  claim calls none. Their off form is the export gate of section 4. A
  capability with doors that also acts with no door called is not told apart
  by the census column; 7.7 says what that leaves open.
- **44 rows have no door**: the capability is a behaviour of the session.
  - 24 carry a policy, and the policy's row of `deploy/wz-config.toml` states
    `wire` (`:182`: what a peer sees when the value changes): 15 `visible`,
    6 `timing`, 3 `none`.
  - 20 carry none: `raweth-transport`, `advanced-number-after-time`,
    `advanced-periodic-at-declare`, `panic-report-formatted`, `gossip`,
    `unstable-api`, `admin-space`, `transmit-hold`, `link-tls`,
    `tx-expiry-run`, `config-limits`, `multicast-locator-keys`,
    `multicast-beside-unicast`, `group-shared-port`, `udp-listen`,
    `accept-cookie`, `face-send-places`, `concurrent-reads`,
    `reassembly-router`, `declaration-refusal-excludes`. Nothing in the
    catalog says what a peer sees of them.

The population of the test is the 44. For the 20 the first step is to state
the word, with its reason, row by row; some are plainly `none` (a panic's
message, the pool a fragment rejoins in) and some plainly `visible` (what a
stateless acceptor seals into its InitAck), and the reading has to be of each
capability's code, not of its name.

**Decision asked (D1): where the word lives.** Either the capability's row of
the catalog states `wire` in the words a policy uses, for a capability no
policy is bound to, and `wz_config.py`, which already holds that vocabulary
for policies and limits (`:2244`, `:2638`), refuses an extension capability
with neither a bound policy nor a word; or the test's own table states it. The
catalog is proposed: the word is a fact of the capability, a second table
would have to be held to the first, and the generator can write the rows the
test reads.

### 7.3 The libraries, and the four readings of a row

One C program per row, written against zenoh-pico's API, compiled once per
library (`compile_pico_source`,
`crates/wz-integration-tests/src/lib.rs:1972`):

- **R**, zenoh-pico built with its own defaults: a new arm of
  `scripts/build-zenoh-pico-cli.sh`, beside the arms it builds with one switch
  changed (`:54`–`:66`), configured with no `-DZ_FEATURE_*`. Only its library
  and headers are used.
- **D**, wz's default form (`PicoLibraryForm::Default`,
  `crates/wz-integration-tests/src/lib.rs:932`).
- **X**, wz with every extension on: the features of
  `configs/profiles/host-peer-all.conf`, the build the cost gate's
  `pico-peer-all` case holds.

Each row is read four times:

1. **R against R.** Two runs of the reference give the same reading under the
   row's rule. A rule that compares something the scheduler chooses fails
   here, before it is used to judge wz.
2. **D against R: the claim.**
3. **X as built against R**, for a row with a policy: the policy is at its
   default, which is upstream's, so the library that carries the capability
   puts upstream's bytes on the wire. This is the claim of section 4's fourth
   line, read on the wire, and it is the form a build with extensions
   runs.
4. **X with the capability acting against R: the control.** The two differ,
   in the way the row states. Without it a program that never reaches the
   capability passes reading 2 for every capability. For a row with a policy
   the capability acts when the program sets that one policy
   (`zext_config_set_policy`, `crates/wz-capi-pico/src/config_policy.rs:1424`,
   which X has); that call is the only statement of the program outside
   zenoh-pico's API, compiled into this reading alone. For a row without one,
   X as built is the capability acting.

**Decision asked (D2): one library with everything on, or one per
capability.** With a policy, reading 4 attributes the difference to the
capability by itself: one policy moved, in one library. Without one, X has 98
capabilities on, and the build attributes nothing; the row does, by naming the
message or the field its capability adds and asserting that one. A library per
capability (the default and the capability with what it implies) attributes by
the build and costs a build of the C library a row, 20 of them. Proposed: one
X, and a library of its own only for a row whose difference cannot be named.

### 7.4 What is read, and the rule of each word

A unicast row runs its two sessions through the recording relay
(`wire_tap::tap_relay`, `crates/wz-integration-tests/src/lib.rs:9788`) and
reads the recording as `pico_additional_split_wire.rs:153` does
(`synthesise_pcap`, `:10073`, into `wz_capture::Dissection`). A row of a group
or of scouting has a recorder joined to the group, as
`pico_peer_multicast_on_wz_capi.rs:277` has (`synthesise_multicast_pcap`,
`:9917`). The zenoh ids are fixed in the program.

- `visible`: the network messages each side sent, each with its channel, as a
  multiset (the rule of `pico_additional_split_wire.rs`), and the messages of
  the establishment (Init, Open, and a group's Join), field by field, with
  what an end chooses for itself (a cookie's bytes, a nonce) compared by
  length and presence and not by value. That test leaves the establishment
  out; the rows of `accept-cookie`, `handshake-regions` and `link-admission`
  are in it. Keep-alives are not compared: a timer sends them.
- `timing`: the multiset of `visible`, which must be equal in every reading,
  and one property of order or of batching the row names (which message
  leaves in which frame, what goes out before a Final). Reading 1 refuses a
  property the reference itself does not repeat.
- `none`: the rule of `visible`, and reading 4 expects equality too. It holds
  the catalog's word, and the row shows its program reached the capability by
  what the program prints.

### 7.5 The table, and its completeness

The test file holds one row per capability of the population: the capability,
its word, its program, and what reading 4 expects. A test that reads the
sources alone holds the rows to the catalog: every extension capability of
`wz-capi-pico` with no door has a row, or a stated reason for none (a link
that needs a privilege or a secure channel the lane has not:
`raweth-transport`, `link-tls`), and a row's word is the catalog's.

### 7.6 Where it runs, and the order of the work

The readings need three libraries. D is built by the lanes that state the
default form. R is one more configuration of a script that builds five. X is
built by no lane outside the cost gate, whose build is a release one in the
gate's own directory, so the lane of this test builds it. The rows are timed
programs between two sessions on one host, so the lane is of the postsubmit
tier, and the `timing` rows are judged as a sample (`scripts/lib/lanes.toml`,
`sample`). The script's arm and the lane's lines are outside this test's
files.

1. The R arm and its resolver; the harness; readings 1 and 2 of one program
   that uses no capability (open, a subscriber, a publisher, a put, a get,
   close). That one row is the first reading in the tree of the default wire
   against zenoh-pico's default, before any capability has a row.
2. The X build, and reading 3 of that program.
3. D1, the table and its completeness test.
4. The 15 `visible` rows with a policy, each with reading 4 by its one policy.
5. The 20 rows without one, word by word; then the 6 `timing` rows.

### 7.7 What it will not show

- Equality of the programs' wires, not of every wire: a row is one program.
- A capability with doors that acts with no door called: the 57 are outside
  the population by the census column, which reads declarations. The
  whole-default row of step 1 reads them together, with no control.
- The zenoh-c ABI. Its default against zenoh-c's is the same question with
  another reference library and is not designed here.
- A row whose link the lane cannot open.
