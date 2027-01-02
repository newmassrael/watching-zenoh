# Which slice reads each file

Every tracked `.rs` file under `src/` of a crate that `crates.md` says a slice
reads is either cited by a row of one of that crate's slices or left out with a
reason. `scripts/lib/logic_census_coverage_gate.py` holds this table to the
tracked tree: a file with no row, a row naming no tracked file, a slice that
`crates.md` does not name for the file's crate, a slice none of whose rows cites
the file, and an exclusion without a reason are each a failure.

A row of a slice cites a file by its full path, by a cited directory
`crates/<crate>/src/<dir>/` that holds it, or by its path below `src/` or a tail
of it at a `/` (`lib.rs:120`, `rt/router_forward.rs:610`), the short form S1 to
S6 use. A scope paragraph that names a whole `src/` cites no file. The short
form cannot tell two crates' `lib.rs` apart within one slice; the gate accepts it
as the slice's word.

The `Where` column holds the slices (`S1, S10`), or `excluded: <kind>`, where the
kind is `test` (test-only code or fixtures), `generated` (written by a
generator) or `scope` (a slice's scope paragraph leaves it out; the reason names
that slice). A test-only file by its name (`tests.rs`, `*_tests.rs`, a `tests/`
directory) is excluded as `test` with that reason.

| File | Where | Reason |
|---|---|---|
| `crates/wz-access-control/src/lib.rs` | S6 | |
| `crates/wz-admin/src/admin_config_space.rs` | S6 | |
| `crates/wz-admin/src/admin_connect.rs` | S6 | |
| `crates/wz-admin/src/admin_reply.rs` | S6 | |
| `crates/wz-admin/src/adminspace.rs` | S6 | |
| `crates/wz-admin/src/content_encoding.rs` | S6 | |
| `crates/wz-admin/src/lib.rs` | S6 | |
| `crates/wz-ap-demo-app/src/lib.rs` | S10 | |
| `crates/wz-ap-demo-app/src/session.rs` | S10 | |
| `crates/wz-ap-demo/src/advanced_lines.rs` | S10 | |
| `crates/wz-ap-demo/src/args.rs` | S10 | |
| `crates/wz-ap-demo/src/coop_demo.rs` | S10 | |
| `crates/wz-ap-demo/src/coop_mesh.rs` | S10 | |
| `crates/wz-ap-demo/src/coop_storage_host.rs` | S10 | |
| `crates/wz-ap-demo/src/flags.rs` | S10 | |
| `crates/wz-ap-demo/src/group_join.rs` | S10 | |
| `crates/wz-ap-demo/src/main.rs` | S10 | |
| `crates/wz-ap-demo/src/runner.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_access.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_coop.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/meeting_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ap-demo/src/sessions_driver/mod.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/port.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/advanced_publish.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/advanced_subscribe.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/answer.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/delete.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/forward.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/get.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/group_member.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/group_view.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/liveliness_get.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/liveliness_subscribe.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/liveliness_token.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/mod.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/publish.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/pull.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/put_once.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/query.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/replay.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/scout.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/roles/subscribe.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/stream.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_driver/survey.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_facilities.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_run.rs` | S10 | |
| `crates/wz-ap-demo/src/sessions_scouting.rs` | S10 | |
| `crates/wz-ap-demo/src/shutdown.rs` | S10 | |
| `crates/wz-ap-demo/src/stop_event.rs` | S10 | |
| `crates/wz-ap-demo/src/surface.rs` | S10 | |
| `crates/wz-ap-demo/src/tasks.rs` | S10 | |
| `crates/wz-ap-demo/src/teardown.rs` | S10 | |
| `crates/wz-ap-demo/src/usage.rs` | S10 | |
| `crates/wz-app-frame/src/e2e_crc.rs` | S10 | |
| `crates/wz-app-frame/src/e2e_frame.rs` | S10 | |
| `crates/wz-app-frame/src/e2e_judge.rs` | S10, S11 | |
| `crates/wz-app-frame/src/e2e_optional_rules_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/e2e_receiver.rs` | S11 | |
| `crates/wz-app-frame/src/e2e_rules_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/e2e_stream_sender.rs` | S11 | |
| `crates/wz-app-frame/src/fixed_records_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/instance_key.rs` | S11 | |
| `crates/wz-app-frame/src/instance_key_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/lib.rs` | S10, S11 | |
| `crates/wz-app-frame/src/message_catalog.rs` | S11 | |
| `crates/wz-app-frame/src/message_catalog_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/message_layout.rs` | S11 | |
| `crates/wz-app-frame/src/message_layout_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/message_payload.rs` | S11 | |
| `crates/wz-app-frame/src/message_payload_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/proto_decode.rs` | S11 | |
| `crates/wz-app-frame/src/proto_descriptor_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/proto_range.rs` | S11 | |
| `crates/wz-app-frame/src/proto_write.rs` | S11 | |
| `crates/wz-app-frame/src/proto_write_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/replay_admission.rs` | S11 | |
| `crates/wz-app-frame/src/replay_pieces.rs` | S11 | |
| `crates/wz-app-frame/src/segment_chain.rs` | S11 | |
| `crates/wz-app-frame/src/segment_profile.rs` | S10 | |
| `crates/wz-app-frame/src/segment_sender.rs` | S10 | |
| `crates/wz-app-frame/src/transfer_protocol.rs` | S11 | |
| `crates/wz-app-frame/src/transfer_protocol_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-frame/src/transfer_reassembly.rs` | S11 | |
| `crates/wz-app-frame/src/transfer_sender.rs` | S11 | |
| `crates/wz-app-schema/src/catalog_plan.rs` | S11 | |
| `crates/wz-app-schema/src/crc_table.rs` | S10 | |
| `crates/wz-app-schema/src/e2e_profile.rs` | S10 | |
| `crates/wz-app-schema/src/e2e_values.rs` | S10 | |
| `crates/wz-app-schema/src/json_doc.rs` | S11 | |
| `crates/wz-app-schema/src/judge_config.rs` | S10 | |
| `crates/wz-app-schema/src/key_plan.rs` | S11 | |
| `crates/wz-app-schema/src/key_table.rs` | S11 | |
| `crates/wz-app-schema/src/layout_table.rs` | S11 | |
| `crates/wz-app-schema/src/lib.rs` | S11 | |
| `crates/wz-app-schema/src/message_catalog_table.rs` | S11 | |
| `crates/wz-app-schema/src/message_layout.rs` | S11 | |
| `crates/wz-app-schema/src/named.rs` | S11 | |
| `crates/wz-app-schema/src/piece_runs.rs` | S11 | |
| `crates/wz-app-schema/src/proto_descriptor.rs` | S11 | |
| `crates/wz-app-schema/src/proto_lex.rs` | S11 | |
| `crates/wz-app-schema/src/proto_nanopb.rs` | S11 | |
| `crates/wz-app-schema/src/proto_parse.rs` | S11 | |
| `crates/wz-app-schema/src/proto_schema.rs` | S11 | |
| `crates/wz-app-schema/src/proto_types.rs` | S11 | |
| `crates/wz-app-schema/src/proto_wire.rs` | S11 | |
| `crates/wz-app-schema/src/segment_profile.rs` | S10 | |
| `crates/wz-app-schema/src/transfer_endpoint.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_endpoint/parts.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_endpoint/receiving.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_endpoint/sending.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_endpoint/sending/links.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_endpoint/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-app-schema/src/transfer_message.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_options.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_plan.rs` | S11 | |
| `crates/wz-app-schema/src/transfer_protocol.rs` | S11 | |
| `crates/wz-auth/src/lib.rs` | S6 | |
| `crates/wz-auth/src/pubkey/mod.rs` | S6 | |
| `crates/wz-auth/src/pubkey/store.rs` | S6 | |
| `crates/wz-auth/src/usrpwd.rs` | S6 | |
| `crates/wz-capi-c/src/abi.rs` | S8 | |
| `crates/wz-capi-c/src/abi_origin.rs` | S8 | |
| `crates/wz-capi-c/src/acl_verdict.rs` | S8 | |
| `crates/wz-capi-c/src/advanced.rs` | S8 | |
| `crates/wz-capi-c/src/advanced_plane.rs` | S8 | |
| `crates/wz-capi-c/src/app_transport.rs` | S8 | |
| `crates/wz-capi-c/src/bytes.rs` | S8 | |
| `crates/wz-capi-c/src/cancellation.rs` | S8 | |
| `crates/wz-capi-c/src/clock_source.rs` | S8 | |
| `crates/wz-capi-c/src/config.rs` | S8 | |
| `crates/wz-capi-c/src/config_defaults.rs` | S8 | |
| `crates/wz-capi-c/src/config_surface.rs` | S8 | |
| `crates/wz-capi-c/src/config_verdict.rs` | S8 | |
| `crates/wz-capi-c/src/config_verdict_rows.rs` | S8 | |
| `crates/wz-capi-c/src/conformance.rs` | S8 | |
| `crates/wz-capi-c/src/drive_mode.rs` | S8 | |
| `crates/wz-capi-c/src/declared.rs` | S8 | |
| `crates/wz-capi-c/src/e2e_sender.rs` | S8 | |
| `crates/wz-capi-c/src/encoding.rs` | S8 | |
| `crates/wz-capi-c/src/entity.rs` | S8 | |
| `crates/wz-capi-c/src/event_log.rs` | S8 | |
| `crates/wz-capi-c/src/events.rs` | S8 | |
| `crates/wz-capi-c/src/fetching.rs` | S8 | |
| `crates/wz-capi-c/src/ffi.rs` | S8 | |
| `crates/wz-capi-c/src/get.rs` | S8 | |
| `crates/wz-capi-c/src/group.rs` | S8 | |
| `crates/wz-capi-c/src/handlers.rs` | S8 | |
| `crates/wz-capi-c/src/heap_after_open.rs` | excluded: test | What the sessions of the simulated world allocate after they open, by operation family; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-c/src/header_constants_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/heap_refusal_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/identity.rs` | S8 | |
| `crates/wz-capi-c/src/keyexpr.rs` | S8 | |
| `crates/wz-capi-c/src/layout.rs` | S8 | |
| `crates/wz-capi-c/src/lib.rs` | S8 | |
| `crates/wz-capi-c/src/lifecycle.rs` | S8 | |
| `crates/wz-capi-c/src/limits.rs` | S8 | |
| `crates/wz-capi-c/src/liveliness.rs` | S8 | |
| `crates/wz-capi-c/src/loan_at.rs` | S8 | |
| `crates/wz-capi-c/src/log.rs` | S8 | |
| `crates/wz-capi-c/src/matching.rs` | S8 | |
| `crates/wz-capi-c/src/nul_names.rs` | S8 | |
| `crates/wz-capi-c/src/offload.rs` | S8 | |
| `crates/wz-capi-c/src/owned_rows.rs` | excluded: test | The registry of the owned types and of their null and drop doors that the gravestone test walks; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-c/src/platform.rs` | S8 | |
| `crates/wz-capi-c/src/publisher.rs` | S8 | |
| `crates/wz-capi-c/src/put.rs` | S8 | |
| `crates/wz-capi-c/src/querier.rs` | S8 | |
| `crates/wz-capi-c/src/query.rs` | S8 | |
| `crates/wz-capi-c/src/refused_moves.rs` | excluded: test | The values a refused call takes, by the doors that refuse; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-c/src/reply_keyexpr.rs` | S8 | |
| `crates/wz-capi-c/src/result.rs` | S8 | |
| `crates/wz-capi-c/src/revision_generated.rs` | excluded: generated | generated from docs/abi/capi-c/register.toml |
| `crates/wz-capi-c/src/sample.rs` | S8 | |
| `crates/wz-capi-c/src/scout.rs` | S8 | |
| `crates/wz-capi-c/src/segment_sender.rs` | S8 | |
| `crates/wz-capi-c/src/serde.rs` | S8 | |
| `crates/wz-capi-c/src/session.rs` | S8 | |
| `crates/wz-capi-c/src/session/coop_engine.rs` | S8 | |
| `crates/wz-capi-c/src/session/coop_engine/session_admin.rs` | S8 | |
| `crates/wz-capi-c/src/session/coop_engine/tests/accept_bounds.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/admin_space.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/advanced.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/background.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/client_alone.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/connect_set.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/connectivity.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/credentials.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/fragmentation.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/get_refusals.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/get_shm_value.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/interceptors.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/interceptors/declarations.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/interceptors/queries.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/interceptors/subjects.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/key_ids.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/program_calls.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/lease_expiry.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/link_options.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/listen_set.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/local_delivery.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/locality.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/matching.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/offload.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/one_transport.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/pair.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/program_time.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/publication_cache.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/put_options.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/put_routing.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/puts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/queries.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/reply_replier.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/roles.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/segment_put.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/session_space.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/shared_memory.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/snapshot.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/stamps.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/stated_links.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/switch_doors.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/coop_engine/tests/tokens.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/session/quiet_peer.rs` | excluded: test | The quiet session the doors' unit tests declare on, reached only by `#[cfg(all(test, feature = "peer"))] mod quiet_peer` (`session.rs:63`). |
| `crates/wz-capi-c/src/session_step.rs` | S8 | |
| `crates/wz-capi-c/src/shm.rs` | S8 | |
| `crates/wz-capi-c/src/sim_world.rs` | excluded: test | The simulated world of the unit tests: sessions over a transport the program supplies, driven by the application and stepped from the test's thread; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-c/src/sized.rs` | S8 | |
| `crates/wz-capi-c/src/sized_in.rs` | S8 | |
| `crates/wz-capi-c/src/slice.rs` | S8 | |
| `crates/wz-capi-c/src/snapshot.rs` | S8 | |
| `crates/wz-capi-c/src/source_info.rs` | S8 | |
| `crates/wz-capi-c/src/statement.rs` | S8 | |
| `crates/wz-capi-c/src/string.rs` | S8 | |
| `crates/wz-capi-c/src/string_array.rs` | S8 | |
| `crates/wz-capi-c/src/sub.rs` | S8 | |
| `crates/wz-capi-c/src/supervision.rs` | S8 | |
| `crates/wz-capi-c/src/switch_doors.rs` | S8 | |
| `crates/wz-capi-c/src/sync.rs` | S8 | |
| `crates/wz-capi-c/src/task.rs` | S8 | |
| `crates/wz-capi-c/src/time_base.rs` | S8 | |
| `crates/wz-capi-c/src/timestamp.rs` | S8 | |
| `crates/wz-capi-c/src/transfer_endpoint.rs` | S8 | |
| `crates/wz-capi-c/src/transfer_endpoint/binding_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-c/src/zenoh_ext.rs` | S8 | |
| `crates/wz-capi-c/src/zid.rs` | S8 | |
| `crates/wz-capi-coop/src/admin_space.rs` | S7 | |
| `crates/wz-capi-coop/src/admin_space/config.rs` | S7 | |
| `crates/wz-capi-coop/src/admin_space/entities.rs` | S7 | |
| `crates/wz-capi-coop/src/admin_space/snapshot.rs` | S7 | |
| `crates/wz-capi-coop/src/advertised.rs` | S7 | |
| `crates/wz-capi-coop/src/arena.rs` | S7 | |
| `crates/wz-capi-coop/src/atomic.rs` | S7 | |
| `crates/wz-capi-coop/src/calls.rs` | S7 | |
| `crates/wz-capi-coop/src/dep_statements.rs` | S7 | |
| `crates/wz-capi-coop/src/endpoint_tails.rs` | S7 | |
| `crates/wz-capi-coop/src/engine.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/aggregation.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/answered.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/column.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/decl_watch.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/deliveries.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/beats.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/last_writes.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/left.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/member_lines.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/peer_turns.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/row_site.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/direct/send_wait.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/driven.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/dropped.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/egress.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/face_stats.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/faces_added.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/filter_scope.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/get.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/get_room.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/gossip.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/gossip/gateways.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/gossip/grown.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/gossip/held.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/group.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/group/life_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/engine/held_close.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/held_nodes.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/history_gates.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/hold.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/let_go_later.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/image_layout.rs` | excluded: test | A test-only measurement of the image's parts, built under `cfg(test)` alone. |
| `crates/wz-capi-coop/src/engine/ingress.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/jobs.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/keep_alive_judge.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/leader_seat.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/lease_task.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/lease_turn.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/ledger.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/link_report.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/link_sets.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/link_writer.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/liveliness.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/once_call.rs` | excluded: test | What a test sets for a point of the engine to run once, built under `cfg(test)` alone. |
| `crates/wz-capi-coop/src/engine/open.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/open/ahead.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/open/region.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/owed.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/owed_finals.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/own_msg.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/parked.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/path_tasks.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/path_tasks/dispatch.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/path_tasks/reads.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/owners.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/pinned.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/plan.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/atomic.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/deciding.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/published.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/put.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/receive.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/repeats.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/rows_moved.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/push/statements.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/queries.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/query.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/reach.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/reply_lacks_room.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/registry.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/registry/placed.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/registry/sets.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/replay.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/replay/at_once.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/replies.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/room_wait.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/router_role.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/router_role/becomes.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/router_role/own_get.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/router_role/own_put.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/routing_spans.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/runtime_variable.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/seat.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/standing.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/state_places.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/stated.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/table_rows.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/told.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/transport.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/two_ways.rs` | S7 | |
| `crates/wz-capi-coop/src/engine/unasked.rs` | S7 | |
| `crates/wz-capi-coop/src/form.rs` | S7 | |
| `crates/wz-capi-coop/src/held_memory.rs` | S7 | |
| `crates/wz-capi-coop/src/held_sockets.rs` | S7 | |
| `crates/wz-capi-coop/src/host_group.rs` | S7 | |
| `crates/wz-capi-coop/src/host_refusal.rs` | S7 | |
| `crates/wz-capi-coop/src/host_serial.rs` | S7 | |
| `crates/wz-capi-coop/src/host_unixpipe.rs` | S7 | |
| `crates/wz-capi-coop/src/image.rs` | S7 | |
| `crates/wz-capi-coop/src/lib.rs` | S7 | |
| `crates/wz-capi-coop/src/lifecycle.rs` | S7 | |
| `crates/wz-capi-coop/src/lifecycle/peers.rs` | S7 | |
| `crates/wz-capi-coop/src/look_up.rs` | S7 | |
| `crates/wz-capi-coop/src/look_up/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/open_plan.rs` | S7 | |
| `crates/wz-capi-coop/src/open_ahead.rs` | S7 | |
| `crates/wz-capi-coop/src/open_source.rs` | S7 | |
| `crates/wz-capi-coop/src/program_port.rs` | S7 | |
| `crates/wz-capi-coop/src/quic.rs` | S7 | |
| `crates/wz-capi-coop/src/quic/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/region.rs` | S7 | |
| `crates/wz-capi-coop/src/scout.rs` | S7 | |
| `crates/wz-capi-coop/src/scout/autoconnect.rs` | S7 | |
| `crates/wz-capi-coop/src/scout/autoconnect/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/scout/scouted.rs` | S7 | |
| `crates/wz-capi-coop/src/scout/survey_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/scout/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/scout_answer.rs` | S7 | |
| `crates/wz-capi-coop/src/scout_datagram.rs` | S7 | |
| `crates/wz-capi-coop/src/scout_port.rs` | S7 | |
| `crates/wz-capi-coop/src/scout_port/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/secure_material.rs` | S7 | |
| `crates/wz-capi-coop/src/session_time.rs` | S7 | |
| `crates/wz-capi-coop/src/start_window.rs` | S7 | |
| `crates/wz-capi-coop/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/access_rules.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/access_rules_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/crossing_links.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/datagram_congested.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/declaration_pace.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/declare_on_interest.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/declared_put.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/drop_waits.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/dtls_keys.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/entity_change.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/final_first.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/final_first/kept.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/first_values.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/fragment_pacing.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/gap_after_sync.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/handshake_axes.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/heard_to_end.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/heard_to_end/after_a_loss/asked_again.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/heard_to_end/after_a_loss/by_a_number.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/heard_to_end/after_a_loss/last_word.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/heard_to_end/after_a_loss/lost_number.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/heard_to_end/after_a_loss/unasked.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/keeps_between.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_dtls.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/key_at_first_match.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/key_told_by_link.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listen_entries.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/mutual_room.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/own_lease.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/path_lease.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/peer_dials.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/promised_put_heap.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/receive_table.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/replay_names.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/restarted_peer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/returning_open.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/row_timers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/scouting_clock.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/send_wait.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/session_counts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/session_holders.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/session_lifecycle.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/south_bound.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/south_interest.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/best_matching.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/buffer_turns.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/stats_registry.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/traffic_rules.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/warnings.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/advanced.rs` | S7 | |
| `crates/wz-capi-coop/src/tests/aggregation.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/answers_end.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_dial.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_listen.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_step.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_step/datagrams.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_step/drops.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_step/elsewhere.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_step/kept_puts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/app_step/seen_link.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/admission_heap.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listener_heap.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/arena.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/atomic_tx.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/atomic_tx/on_a_group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/compression.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_serial.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_unixpipe.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/router_group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/router_group/key_ids.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/router_links.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/router_role.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/router_role/becomes.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/router_role/counts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/routed_ping.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/rsa_identity.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/sample_verdict.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/user_password.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/arena_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/arena_links.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/arena_supply.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/calls_beside_a_loss.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/closure_drops.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_beside.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_tells.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_told.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_told/calls.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_told/calls/orders.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_told/calls/program.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_drain.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_ports.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_mark.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_quiet.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/close_rest.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/column.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/dial_set.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/direct_runtime.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/congestion.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/decl_watch.rs` | S7 | |
| `crates/wz-capi-coop/src/tests/declare_on_use.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/dial_in_flight.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/direct_receive.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/direct_receive_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/driven.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/driven_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/dropped.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/ended_session.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/endpoint_facts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/ends_in_the_call.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/entity_tables.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/face_order.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/face_rejoin.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/face_routers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/face_table.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/faces.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/filter_scope.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/get.rs` | S7 | |
| `crates/wz-capi-coop/src/tests/get_target.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/glare.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/gossip.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/scout_answer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/scout_autoconnect.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group/ended.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group/namespace.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group/stock.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/closing.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/laid.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/one_limit.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/owed.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/own_sends.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/program_wait.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/program_wait/held.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/program_wait/two_stacks.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/refused.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/send_wait.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/turns.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_congested/untold.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_first_close.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_first_token.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_held.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_rules.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_pace.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_beside.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_key_form.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_key_form/keyed_ask.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_key_form/silent_member.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_late.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_members.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_said.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_stack.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_long_answers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_restarted.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_restarted/life.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_restarted/life/apart.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_restarted/life/gets.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_restarted/life/numbers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_start.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_unjoined.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_wire.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/group_word.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/held_close.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/held_keys.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/held_puts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/held_puts/answers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/held_puts/links.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/held_puts/links/node.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/history_gate.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_quic.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_app.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_tls.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_unixsock.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/host_ws.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/in_place.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/interest_ids.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/joins_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/key_set.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/key_table.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/late_rows.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/lease_turn.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/let_go.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_accessors.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_accessors_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_facts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_facts_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_faults.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_interest.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_peer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_policies.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_sets.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/link_unplaced.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listen.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listen_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listen_locators.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listen_names.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/liveliness.rs` | S7 | |
| `crates/wz-capi-coop/src/tests/local.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/local_query.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/long_callback.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/long_keys.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/lost_in_a_wait.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/multilink_join.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/multilink_offer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/namespace.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/node_dial.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/node_heap.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/one_face.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/one_lock.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/one_group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/open_origin.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/one_thread.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/open_answer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/handshake_faults.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/handshake_faults/link_tag.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/open_turn.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/open_walk_time.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/owned_faces.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/owed_interests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/peer_interests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/quiet_read.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/place_turn.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/placing_left.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/peer_open_memory.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/plain_put.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/program_clock.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/program_order.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/program_thread.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/psk_sessions.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/push_runs.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/publish_fallback.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/put_targets.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/queryable.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/queryable/line_in_order.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/queryable/stopped_peer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/reader_room.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/reads_at_once.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/redial_heap.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/redial_step.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/redial_wait.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/region.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/listener_refused.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/relisten_heap.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/retry_budget.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/replay.rs` | S7 | |
| `crates/wz-capi-coop/src/tests/send_lock.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/shared_key_ids.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/shared_memory.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/short_writes.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/sim.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/snapshot.rs` | S7 | |
| `crates/wz-capi-coop/src/tests/start_conditions.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/stated.rs` | excluded: test | Test-only module under `tests/`: what the tests open a session from. |
| `crates/wz-capi-coop/src/tests/step.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/step_host.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/sync_timeout.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/two_groups.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/two_ways.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/tls_keys.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/told_at_once.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/took_in_part.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/ticker.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/timestamps.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/transmit_hold.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/transport_mode.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/tx_expiry.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/tx_pool.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/udp_loss.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/unasked.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/untold.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/vouched_peer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/waiting_replies.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/walk_lookup.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/wire_legality.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/work_counts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/world_group.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/world_group/last_word.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/tests/world_group/told_step.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-coop/src/time_base.rs` | S7 | |
| `crates/wz-capi-coop/src/tls.rs` | S7 | |
| `crates/wz-capi-coop/src/tls/dtls.rs` | S7 | |
| `crates/wz-capi-coop/src/tls/mbedtls.rs` | S7 | |
| `crates/wz-capi-coop/src/tls/rustls.rs` | S7 | |
| `crates/wz-capi-coop/src/tls/shared.rs` | S7 | |
| `crates/wz-capi-coop/src/wall.rs` | S7 | |
| `crates/wz-capi-pico/src/abi.rs` | S7 | |
| `crates/wz-capi-pico/src/config_policy/tests/kept_documents.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/config_policy/tests/listen_entries.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/config_policy/tests/plain_documents.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/config_policy/tests/protections.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/owned_rule.rs` | S7 | |
| `crates/wz-capi-pico/src/additional.rs` | S12 | |
| `crates/wz-capi-pico/src/door_reads.rs` | S12 | |
| `crates/wz-capi-pico/src/additional_view_tests.rs` | excluded: test | test-only by its name: the core's tests of the doors' library's view of the core (`crates/wz-capi-pico-ext/src/core_view.rs`) |
| `crates/wz-capi-pico/src/admin_space.rs` | S7 | |
| `crates/wz-capi-pico/src/advanced.rs` | S7 | |
| `crates/wz-capi-pico/src/advanced_block.rs` | S7 | |
| `crates/wz-capi-pico/src/advanced_refusals.rs` | excluded: test | test-only by its declaration in `lib.rs`: the advanced doors' answers to a refused call, beside the plain doors' |
| `crates/wz-capi-pico/src/app_transport.rs` | S12 | |
| `crates/wz-capi-pico/src/background_entities.rs` | excluded: test | test-only by its declaration in `lib.rs`: what ends a declaration made in the background |
| `crates/wz-capi-pico/src/bytes.rs` | S7 | |
| `crates/wz-capi-pico/src/c_enum.rs` | S7 | |
| `crates/wz-capi-pico/src/cache_answer_world.rs` | excluded: test | What an advanced publisher's cache answers a peer that answers as much itself or whose link is full, over the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/cache_answer_world/last_values.rs` | excluded: test | The last values of an advanced publisher whose link had no room for them, told of by its heartbeat alone, over the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/cache_answer_world/past_time.rs` | excluded: test | The history of an advanced subscriber that outlasts its timeout or is cut with its link, over the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/cache_answer_world/silent_beside.rs` | excluded: test | What an advanced subscriber hears of the publishers that answered beside a node that says nothing, over the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/cache_answer_world/unanswered.rs` | excluded: test | The live samples of an advanced subscriber whose history comes late or not at all, over the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/call_cause.rs` | S7 | |
| `crates/wz-capi-pico/src/call_cause_world.rs` | excluded: test | Why a call of a session of the simulated world failed: a limit, a state, a key, a link lost; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/callbacks.rs` | S7 | |
| `crates/wz-capi-pico/src/cancel_inside_world.rs` | excluded: test | Gets cancelled inside the library's own calls on the thread that steps the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/cancellation.rs` | S7 | |
| `crates/wz-capi-pico/src/capabilities_generated.rs` | excluded: generated | The ids of the capabilities, written by `scripts/lib/abi_register.py` from `docs/abi/capi-pico/register.toml`; read with `capability.rs`, which includes it. |
| `crates/wz-capi-pico/src/capability.rs` | S7 | |
| `crates/wz-capi-pico/src/clock_source.rs` | S7 | |
| `crates/wz-capi-pico/src/closures.rs` | S7 | |
| `crates/wz-capi-pico/src/codec.rs` | S7 | |
| `crates/wz-capi-pico/src/config.rs` | S7 | |
| `crates/wz-capi-pico/src/config_beside.rs` | S7 | |
| `crates/wz-capi-pico/src/config_limits.rs` | S7 | |
| `crates/wz-capi-pico/src/config_members.rs` | S7 | |
| `crates/wz-capi-pico/src/config_plan.rs` | S7 | |
| `crates/wz-capi-pico/src/config_plan/record.rs` | S7 | |
| `crates/wz-capi-pico/src/config_policy.rs` | S7 | |
| `crates/wz-capi-pico/src/config_policy/kept.rs` | S7 | |
| `crates/wz-capi-pico/src/config_policy/table.rs` | S7 | |
| `crates/wz-capi-pico/src/config_e2e.rs` | S12 | |
| `crates/wz-capi-pico/src/conformance.rs` | S7 | |
| `crates/wz-capi-pico/src/connectivity.rs` | S7 | |
| `crates/wz-capi-pico/src/coop_host.rs` | S7 | |
| `crates/wz-capi-pico/src/decl_watch.rs` | S7 | |
| `crates/wz-capi-pico/src/device_requires.rs` | S7 | |
| `crates/wz-capi-pico/src/door.rs` | S7 | |
| `crates/wz-capi-pico/src/door_links.rs` | S7 | |
| `crates/wz-capi-pico/src/drive_mode.rs` | S12 | |
| `crates/wz-capi-pico/src/e2e.rs` | S12 | |
| `crates/wz-capi-pico/src/e2e/handle_word.rs` | S12 | |
| `crates/wz-capi-pico/src/e2e/door_world.rs` | excluded: test | The simulated world as the doors' tests turn it, through its C surface; compiled only under `#[cfg(test)]` (`e2e.rs`). |
| `crates/wz-capi-pico/src/e2e/heap_refusal_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/e2e_receiver.rs` | S12 | |
| `crates/wz-capi-pico/src/e2e_verdict.rs` | S12 | |
| `crates/wz-capi-pico/src/e2e_sender.rs` | S12 | |
| `crates/wz-capi-pico/src/entity_settings.rs` | S7 | |
| `crates/wz-capi-pico/src/entropy.rs` | S12 | |
| `crates/wz-capi-pico/src/encoding.rs` | S7 | |
| `crates/wz-capi-pico/src/encoding_parts.rs` | S7 | |
| `crates/wz-capi-pico/src/endpoint.rs` | S7 | |
| `crates/wz-capi-pico/src/entity.rs` | S7 | |
| `crates/wz-capi-pico/src/entity_handle.rs` | S7 | |
| `crates/wz-capi-pico/src/entity_kind.rs` | S7 | |
| `crates/wz-capi-pico/src/event_log.rs` | S7 | |
| `crates/wz-capi-pico/src/ext_interface.rs` | S12 | |
| `crates/wz-capi-pico/src/ffi.rs` | S7 | |
| `crates/wz-capi-pico/src/ffi/boundary.rs` | S7 | |
| `crates/wz-capi-pico/src/get.rs` | S7 | |
| `crates/wz-capi-pico/src/get_end.rs` | S7 | |
| `crates/wz-capi-pico/src/get_row.rs` | S7 | |
| `crates/wz-capi-pico/src/get_to_peer.rs` | S7 | |
| `crates/wz-capi-pico/src/gossip.rs` | S7 | |
| `crates/wz-capi-pico/src/group_binding.rs` | S7 | |
| `crates/wz-capi-pico/src/handlers.rs` | S7 | |
| `crates/wz-capi-pico/src/header_internals.rs` | S7 | |
| `crates/wz-capi-pico/src/heap_refusal_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/hello.rs` | S7 | |
| `crates/wz-capi-pico/src/history_queryables.rs` | S7 | |
| `crates/wz-capi-pico/src/history_storage.rs` | S7 | |
| `crates/wz-capi-pico/src/instance_key.rs` | S12 | |
| `crates/wz-capi-pico/src/interface_version.rs` | S12 | |
| `crates/wz-capi-pico/src/key_ids.rs` | S12 | |
| `crates/wz-capi-pico/src/key_set.rs` | S7 | |
| `crates/wz-capi-pico/src/keyexpr.rs` | S7 | |
| `crates/wz-capi-pico/src/last_timestamp.rs` | S7 | |
| `crates/wz-capi-pico/src/lent_query.rs` | S7 | |
| `crates/wz-capi-pico/src/lent_reply.rs` | S7 | |
| `crates/wz-capi-pico/src/lib.rs` | S7, S12 | |
| `crates/wz-capi-pico/src/link_cause.rs` | S7 | |
| `crates/wz-capi-pico/src/link_facts.rs` | S7 | |
| `crates/wz-capi-pico/src/link_lease_world.rs` | excluded: test | Tests of a session of the simulated world whose own lease is shorter than its peer's keep-alive period, held for the peer's lease; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/link_peer.rs` | S7 | |
| `crates/wz-capi-pico/src/link_properties.rs` | S7 | |
| `crates/wz-capi-pico/src/link_reads.rs` | S7 | |
| `crates/wz-capi-pico/src/link_report.rs` | S7 | |
| `crates/wz-capi-pico/src/link_report/shape.rs` | S7 | |
| `crates/wz-capi-pico/src/link_sets.rs` | S7 | |
| `crates/wz-capi-pico/src/link_settings.rs` | S7 | |
| `crates/wz-capi-pico/src/link_slots.rs` | S7 | |
| `crates/wz-capi-pico/src/link_stability_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/link_stability_tests/thread_stacks.rs` | excluded: test | A module of a test-only file, compiled in its tests alone. |
| `crates/wz-capi-pico/src/link_table.rs` | S7 | |
| `crates/wz-capi-pico/src/liveliness.rs` | S7 | |
| `crates/wz-capi-pico/src/locality.rs` | S7 | |
| `crates/wz-capi-pico/src/log_sink.rs` | S7 | |
| `crates/wz-capi-pico/src/matching.rs` | S7 | |
| `crates/wz-capi-pico/src/memory_provider.rs` | S7 | |
| `crates/wz-capi-pico/src/message_catalog.rs` | S12 | |
| `crates/wz-capi-pico/src/message_payload.rs` | S12 | |
| `crates/wz-capi-pico/src/object.rs` | S7 | |
| `crates/wz-capi-pico/src/object_pool.rs` | S12 | |
| `crates/wz-capi-pico/src/object_slot.rs` | S7 | |
| `crates/wz-capi-pico/src/behaviours.rs` | S7 | |
| `crates/wz-capi-pico/src/carried.rs` | S7 | |
| `crates/wz-capi-pico/src/open_declared.rs` | S7 | |
| `crates/wz-capi-pico/src/open_measure.rs` | S7 | |
| `crates/wz-capi-pico/src/open_purpose.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/door.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/format_2.rs` | excluded: test | Bytes of a test, compiled in its tests alone. |
| `crates/wz-capi-pico/src/open_table/frame.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/state.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/open_table/text.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/tool.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/values.rs` | S7 | |
| `crates/wz-capi-pico/src/open_table/write.rs` | S7 | |
| `crates/wz-capi-pico/src/option_defaults.rs` | S7 | |
| `crates/wz-capi-pico/src/option_fields.rs` | S12 | |
| `crates/wz-capi-pico/src/os/answers.rs` | S7 | |
| `crates/wz-capi-pico/src/os/arith.rs` | S12 | |
| `crates/wz-capi-pico/src/os/freertos.rs` | S7 | |
| `crates/wz-capi-pico/src/os/mod.rs` | S7 | |
| `crates/wz-capi-pico/src/os/unix.rs` | S7 | |
| `crates/wz-capi-pico/src/os/windows.rs` | S7 | |
| `crates/wz-capi-pico/src/os/zephyr.rs` | S7 | |
| `crates/wz-capi-pico/src/os/zephyr_arith.rs` | S12 | |
| `crates/wz-capi-pico/src/owned_rows.rs` | excluded: test | The registry of the owned types and of their take and drop doors that the gravestone test walks; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/peer_slots.rs` | S7 | |
| `crates/wz-capi-pico/src/piece_put.rs` | S7 | |
| `crates/wz-capi-pico/src/placed_channel.rs` | S7 | |
| `crates/wz-capi-pico/src/platform.rs` | S7 | |
| `crates/wz-capi-pico/src/process_pool.rs` | S12 | |
| `crates/wz-capi-pico/src/program_call_world.rs` | excluded: test | The doors of this ABI called from inside a transport's own calls, over the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/proto_file.rs` | S12 | |
| `crates/wz-capi-pico/src/protections.rs` | S7 | |
| `crates/wz-capi-pico/src/publication.rs` | S7 | |
| `crates/wz-capi-pico/src/publish_retry.rs` | S7 | |
| `crates/wz-capi-pico/src/publisher_metadata.rs` | S7 | |
| `crates/wz-capi-pico/src/publisher_record.rs` | S7 | |
| `crates/wz-capi-pico/src/publisher_settings.rs` | S7 | |
| `crates/wz-capi-pico/src/pubsub.rs` | S7 | |
| `crates/wz-capi-pico/src/qos.rs` | S7 | |
| `crates/wz-capi-pico/src/querier.rs` | S7 | |
| `crates/wz-capi-pico/src/query.rs` | S7 | |
| `crates/wz-capi-pico/src/query/door_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/query_values.rs` | S7 | |
| `crates/wz-capi-pico/src/receive_place.rs` | S12 | |
| `crates/wz-capi-pico/src/redeclare.rs` | S12 | |
| `crates/wz-capi-pico/src/redial_world.rs` | excluded: test | Tests of a stream the program's stack loses in the simulated world, and the dial that follows; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/refusal.rs` | S7 | |
| `crates/wz-capi-pico/src/refusal_slot.rs` | S7 | |
| `crates/wz-capi-pico/src/replay_publisher.rs` | S12 | |
| `crates/wz-capi-pico/src/replay_publisher/answer_world.rs` | excluded: test | The answers of the library's history caches to peers of the simulated world that stop reading; compiled only under `#[cfg(test)]` (`replay_publisher.rs`). |
| `crates/wz-capi-pico/src/replay_subscriber.rs` | S12 | |
| `crates/wz-capi-pico/src/replay_subscriber/watch_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/reply_keyexpr.rs` | S7 | |
| `crates/wz-capi-pico/src/request_id.rs` | S7 | |
| `crates/wz-capi-pico/src/result.rs` | S7 | |
| `crates/wz-capi-pico/src/revision.rs` | S7 | |
| `crates/wz-capi-pico/src/revision_generated.rs` | excluded: generated | The ABI major, released majors and revision, written by `scripts/lib/abi_register.py` from `docs/abi/capi-pico/register.toml`; read with `revision.rs`, which includes it. |
| `crates/wz-capi-pico/src/sample_miss.rs` | S7 | |
| `crates/wz-capi-pico/src/scout.rs` | S7 | |
| `crates/wz-capi-pico/src/scout_world.rs` | excluded: test | The scouting group a unit test stands up for a scout's window and an open's lookup, and the tests over it; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/segment_sender.rs` | S7 | |
| `crates/wz-capi-pico/src/send_failure_world.rs` | excluded: test | Tests of a client of the simulated world whose link fails a write's send, holds no transport, or whose session is closed; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/send_wait.rs` | S7 | |
| `crates/wz-capi-pico/src/serde.rs` | S7 | |
| `crates/wz-capi-pico/src/session.rs` | S7 | |
| `crates/wz-capi-pico/src/session_counts.rs` | S7 | |
| `crates/wz-capi-pico/src/session_endpoint.rs` | S7 | |
| `crates/wz-capi-pico/src/session_groups.rs` | S7 | |
| `crates/wz-capi-pico/src/session_ext.rs` | S7 | |
| `crates/wz-capi-pico/src/session_memory.rs` | S7 | |
| `crates/wz-capi-pico/src/session_place.rs` | S7 | |
| `crates/wz-capi-pico/src/session_places.rs` | S7 | |
| `crates/wz-capi-pico/src/session_region.rs` | S7 | |
| `crates/wz-capi-pico/src/session_state.rs` | S7 | |
| `crates/wz-capi-pico/src/session_step.rs` | S12 | |
| `crates/wz-capi-pico/src/session_task.rs` | S7 | |
| `crates/wz-capi-pico/src/session_value.rs` | S7 | |
| `crates/wz-capi-pico/src/sim_world.rs` | excluded: test | The simulated world of the unit tests: sessions over a transport the program supplies, stepped from the test's thread; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/sim_world_surface.rs` | excluded: test | The simulated world as a test of a function written against the C ABI alone reaches it, by the symbols `zext_internal_sim_world_*`; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/sized.rs` | S7 | |
| `crates/wz-capi-pico/src/sized_in.rs` | S7 | |
| `crates/wz-capi-pico/src/sized_options.rs` | S7 | |
| `crates/wz-capi-pico/src/snapshot.rs` | S7 | |
| `crates/wz-capi-pico/src/stamped_writes.rs` | excluded: test | Tests of what a session told to stamp its writes is heard with, in the simulated world; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/stream_supervision.rs` | S12 | |
| `crates/wz-capi-pico/src/string_array.rs` | S7 | |
| `crates/wz-capi-pico/src/supervision.rs` | S7 | |
| `crates/wz-capi-pico/src/sync.rs` | S7 | |
| `crates/wz-capi-pico/src/task_attributes.rs` | S7 | |
| `crates/wz-capi-pico/src/test_heap.rs` | excluded: test | The allocator of the unit tests, `wz-heap`'s; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/time_base.rs` | S12 | |
| `crates/wz-capi-pico/src/tls_config.rs` | S7 | |
| `crates/wz-capi-pico/src/tls_memory.rs` | S7 | |
| `crates/wz-capi-pico/src/token_state.rs` | S7 | |
| `crates/wz-capi-pico/src/told_names.rs` | S7 | |
| `crates/wz-capi-pico/src/transfer_endpoint.rs` | S12 | |
| `crates/wz-capi-pico/src/transfer_endpoint/binding.rs` | S12 | |
| `crates/wz-capi-pico/src/transfer_endpoint/binding_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-capi-pico/src/transfer_endpoint/body.rs` | S12 | |
| `crates/wz-capi-pico/src/transfer_receiver.rs` | S12 | |
| `crates/wz-capi-pico/src/transfer_sender.rs` | S12 | |
| `crates/wz-capi-pico/src/transfer_sender/piece_put_world.rs` | excluded: test | A message put in pieces to two peers of the simulated world, one of which reads nothing; compiled only under `#[cfg(test)]` (`transfer_sender.rs`). |
| `crates/wz-capi-pico/src/transmit_hold.rs` | S7 | |
| `crates/wz-capi-pico/src/unload.rs` | S12 | |
| `crates/wz-capi-pico/src/unread_settings.rs` | S7 | |
| `crates/wz-capi-pico/src/vacated_entities.rs` | excluded: test | test-only by its declaration in `lib.rs`: what the doors that take a loaned entity answer once it is let go of |
| `crates/wz-capi-pico/src/version_info.rs` | S7 | |
| `crates/wz-capi-pico/src/whatami.rs` | S7 | |
| `crates/wz-capi-pico/src/world_time.rs` | excluded: test | The time base a unit test's sessions and scouts run on; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/write_filter.rs` | S7 | |
| `crates/wz-capi-pico/src/zext_headers.rs` | excluded: test | Where this crate's tests read the headers of its own doors; compiled only under `#[cfg(test)]` (`lib.rs`). |
| `crates/wz-capi-pico/src/zext_headers/place.rs` | excluded: test | The directory of those headers, compiled for the tests of this crate and of the doors' library alone (`#[cfg(test)]` in both). |
| `crates/wz-capi-pico/src/zid.rs` | S7 | |
| `crates/wz-capi-port/src/abi_places.rs` | S7 | |
| `crates/wz-capi-port/src/answering.rs` | S7 | |
| `crates/wz-capi-port/src/cancellation.rs` | S7 | |
| `crates/wz-capi-port/src/column.rs` | S7 | |
| `crates/wz-capi-port/src/decl_watch.rs` | S7 | |
| `crates/wz-capi-port/src/declare_request.rs` | S7 | |
| `crates/wz-capi-port/src/deliveries.rs` | S7 | |
| `crates/wz-capi-port/src/drive.rs` | S7 | |
| `crates/wz-capi-port/src/engine.rs` | S7 | |
| `crates/wz-capi-port/src/group.rs` | S7 | |
| `crates/wz-capi-port/src/face_record.rs` | S7 | |
| `crates/wz-capi-port/src/lent.rs` | S7 | |
| `crates/wz-capi-port/src/lib.rs` | S7 | |
| `crates/wz-capi-port/src/link_facts.rs` | S7 | |
| `crates/wz-capi-port/src/lodge.rs` | S7 | |
| `crates/wz-capi-port/src/payload.rs` | S7 | |
| `crates/wz-capi-port/src/payload/reservation.rs` | S12 | |
| `crates/wz-capi-port/src/payload/test_arena.rs` | excluded: test | Where a test's payload blocks come from, compiled only in a test build or under `test-doors`, which the dev-dependencies of the ABIs turn on. |
| `crates/wz-capi-port/src/payload/tests.rs` | excluded: test | The tests of the payload's body, compiled only under `#[cfg(test)]` (`payload.rs`). |
| `crates/wz-capi-port/src/peers.rs` | S7 | |
| `crates/wz-capi-port/src/query.rs` | S7 | |
| `crates/wz-capi-port/src/result_kind.rs` | S7 | |
| `crates/wz-capi-port/src/scout_ask.rs` | S7 | |
| `crates/wz-capi-port/src/struct_bases.rs` | S7 | |
| `crates/wz-capi-port/src/test_groups.rs` | excluded: test | The in-memory groups the tests of a session in several groups run over, compiled only under `test-groups`, which no build but the cooperative engine's tests turns on (`wz-capi-coop`'s dev-dependency). |
| `crates/wz-cdylib-runtime/src/lib.rs` | S7 | |
| `crates/wz-codecs/src/encoding_ids.rs` | S9 | |
| `crates/wz-codecs/src/lib.rs` | S9 | |
| `crates/wz-codecs/src/packed_names.rs` | S9 | |
| `crates/wz-codecs/src/vle.rs` | S9 | |
| `crates/wz-codecs/src/whatami.rs` | S9 | |
| `crates/wz-command-seal/src/cbor.rs` | S6 | |
| `crates/wz-command-seal/src/fresh.rs` | S6 | |
| `crates/wz-command-seal/src/key.rs` | S6 | |
| `crates/wz-command-seal/src/lib.rs` | S6 | |
| `crates/wz-command-seal/src/replay.rs` | S6 | |
| `crates/wz-command-seal/src/reply.rs` | S6 | |
| `crates/wz-command-seal/src/ring_es256.rs` | S6 | |
| `crates/wz-command-seal/src/tests.rs` | excluded: test | The crate's tests, by the file's name. |
| `crates/wz-dgram-dest/src/lib.rs` | S9 | |
| `crates/wz-dgram-dest/src/posix.rs` | S9 | |
| `crates/wz-dgram-dest/src/windows.rs` | S9 | |
| `crates/wz-driver-tokio/src/lib.rs` | S7 | |
| `crates/wz-eth-lan865x/src/an1760.rs` | S9 | |
| `crates/wz-eth-lan865x/src/config.rs` | S9 | |
| `crates/wz-eth-lan865x/src/identity.rs` | S9 | |
| `crates/wz-eth-lan865x/src/lib.rs` | S9 | |
| `crates/wz-eth-lan865x/src/model.rs` | excluded: test | Register-level model of the LAN8650/1 for the tests, reached only by `#[cfg(test)] mod model` (`lib.rs:147`). |
| `crates/wz-eth-lan865x/src/paced.rs` | S9 | |
| `crates/wz-eth-lan865x/src/regs.rs` | S9 | |
| `crates/wz-eth-lan865x/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-eth-mac-cyt4bf/src/dma.rs` | S9 | |
| `crates/wz-eth-mac-cyt4bf/src/lib.rs` | S9 | |
| `crates/wz-eth-mac-cyt4bf/src/phy.rs` | S9 | |
| `crates/wz-eth-mac-cyt4bf/src/regs.rs` | S9 | |
| `crates/wz-eth-mac-cyt4bf/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-eth-mac-lan9118/src/lib.rs` | S9 | |
| `crates/wz-ext-pubsub/src/advanced_cache.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_cache/memory.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_cache/records.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_cache/records/owed.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_cache/records/owed/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_cache/records/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_cache/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_cache/tests/borrowed.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_cache/tests/owed.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_contract.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_ke.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_publisher.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_publisher/host.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_publisher/host/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_publisher/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_subscriber/held.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/host.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/host/links.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/host/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_subscriber/miss_listeners.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/mod.rs` | S10 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/options.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/plans.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/plans/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/advanced_subscriber/state.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/state/sources.rs` | S6 | |
| `crates/wz-ext-pubsub/src/advanced_subscriber/state/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-ext-pubsub/src/group.rs` | S6 | |
| `crates/wz-ext-pubsub/src/group/aggregate.rs` | S6 | |
| `crates/wz-ext-pubsub/src/group/host.rs` | S6 | |
| `crates/wz-ext-pubsub/src/lib.rs` | S6, S10 | |
| `crates/wz-ext-pubsub/src/pico_time_range.rs` | S6 | |
| `crates/wz-ext-pubsub/src/sync.rs` | S6 | |
| `crates/wz-ext-pubsub/src/test_alloc.rs` | excluded: test | Allocation counter of the lib test binary, reached only by `#[cfg(all(test, feature = "advanced-recovery"))] mod test_alloc` (`lib.rs:65`). |
| `crates/wz-ext-pubsub/src/time_range.rs` | S6, S10 | |
| `crates/wz-heap/src/atomic.rs` | excluded: test | The crate's names for the atomics of the words threads share with no lock: `core`'s, or the model checker's (`wz-host-sync`) in a test build with `model`, re-exported; no logic of its own. |
| `crates/wz-heap/src/block.rs` | S9 | |
| `crates/wz-heap/src/capacity.rs` | S9 | |
| `crates/wz-heap/src/chunks.rs` | S3 | |
| `crates/wz-heap/src/chunks/shared.rs` | S3 | |
| `crates/wz-heap/src/forms.rs` | S9 | |
| `crates/wz-heap/src/kept.rs` | S9 | |
| `crates/wz-heap/src/late_commit.rs` | S3 | |
| `crates/wz-heap/src/lent.rs` | S9 | |
| `crates/wz-heap/src/lib.rs` | S9 | |
| `crates/wz-heap/src/test_heap.rs` | excluded: test | The allocator of a unit test binary, which counts and refuses allocations a test asks it to; compiled only under `#[cfg(any(test, feature = "test-doors"))]` (`lib.rs`). |
| `crates/wz-heap/src/tlsf.rs` | S3 | |
| `crates/wz-heap/src/tlsf/spans/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-heap/src/tlsf/replay.rs` | excluded: test | The measurement of replacement PA's first step, compiled only in the crate's tests (`#[cfg(test)] mod replay;`): zenoh-pico's test programs' allocation patterns replayed through the allocator's shapes and a buddy baseline. |
| `crates/wz-heap/src/tlsf/spans.rs` | S3 | |
| `crates/wz-heap/src/tlsf/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-heap/src/write_fields.rs` | S3 | |
| `crates/wz-host-file/src/lib.rs` | S9 | |
| `crates/wz-host-net/src/lib.rs` | S9 | |
| `crates/wz-host-net/src/link_interfaces.rs` | S9 | |
| `crates/wz-host-net/src/link_interfaces/adapter_table_reading.rs` | excluded: test | Tests of the Windows adapter table reading, reached only by `#[cfg(test)] mod adapter_table_reading` (`link_interfaces.rs:1242`). |
| `crates/wz-host-net/src/link_interfaces/expansion.rs` | excluded: test | Tests of the unspecified-address expansion order, reached only by `#[cfg(test)] mod expansion` (`link_interfaces.rs:1238`). |
| `crates/wz-host-net/src/link_interfaces/scouting_interface_reading.rs` | excluded: test | Tests of how `scouting/multicast/interface` is read, reached only by `#[cfg(test)] mod scouting_interface_reading` (`link_interfaces.rs:1246`). |
| `crates/wz-host-net/src/link_interfaces/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-host-net/src/multicast.rs` | S9 | |
| `crates/wz-host-net/src/multicast/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-host-sync/src/atomic.rs` | excluded: test | `core`'s atomic types re-exported in every build but the `model` feature's, whose wrappers hand each access to the model checker (`model.rs`), a test build's alone; no logic of its own in a library a program links. |
| `crates/wz-host-sync/src/attributes.rs` | S9 | |
| `crates/wz-host-sync/src/counter.rs` | S9 | |
| `crates/wz-host-sync/src/file.rs` | S9 | |
| `crates/wz-host-sync/src/file/unix.rs` | S9 | |
| `crates/wz-host-sync/src/file/windows.rs` | S9 | |
| `crates/wz-host-sync/src/in_place.rs` | S9 | |
| `crates/wz-host-sync/src/lib.rs` | S9 | |
| `crates/wz-host-sync/src/model.rs` | excluded: test | The model checker a test runs threads under, every schedule of them up to a bound; compiled only with the `model` feature, which a test build turns on and no library a program links carries (`lib.rs`). |
| `crates/wz-host-sync/src/once.rs` | S9 | |
| `crates/wz-host-sync/src/pages.rs` | S9 | |
| `crates/wz-host-sync/src/raw.rs` | S9 | |
| `crates/wz-host-sync/src/std_thread.rs` | S9 | |
| `crates/wz-host-sync/src/takes.rs` | excluded: test | The call each release of a hold of the host's lock makes, which a test that counts the holds an operation costs names; compiled only with the `count-takes` feature, which a test build turns on and no library a program links carries (`lib.rs`). |
| `crates/wz-host-sync/src/thread_words.rs` | S9 | |
| `crates/wz-host-sync/src/turn.rs` | S9 | |
| `crates/wz-host-sync/src/unix.rs` | S9 | |
| `crates/wz-host-sync/src/unix/pairs.rs` | S9 | |
| `crates/wz-host-sync/src/unix/timespec.rs` | S9 | |
| `crates/wz-host-sync/src/windows.rs` | S9 | |
| `crates/wz-host-sync/src/windows/image.rs` | S9 | |
| `crates/wz-host-sync/src/wipe.rs` | S9 | |
| `crates/wz-host-sync/src/word.rs` | excluded: test | The words of the crate's own locks: `core`'s atomics re-exported in every build but the `model` feature's, whose wrappers tell the model checker (`model.rs`) of each access, a test build's alone; no logic of its own in a library a program links. |
| `crates/wz-keyexpr-match/src/lib.rs` | S2, S6 | |
| `crates/wz-keyexpr-match/src/tests/benches/mod.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-library-abi/src/lib.rs` | S10 | |
| `crates/wz-library-abi/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-library-host/src/lib.rs` | S10 | |
| `crates/wz-library-host/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-link-cause/src/lib.rs` | S9 | |
| `crates/wz-link-lwip/src/datagram.rs` | S9 | |
| `crates/wz-link-lwip/src/ethernet.rs` | S9 | |
| `crates/wz-link-lwip/src/group.rs` | S9 | |
| `crates/wz-link-lwip/src/lib.rs` | S9 | |
| `crates/wz-link-lwip/src/links.rs` | S9 | |
| `crates/wz-link-lwip/src/mac_rx_pool.rs` | S9 | |
| `crates/wz-link-lwip/src/rx_pool.rs` | S9 | |
| `crates/wz-link-lwip/src/rx_ring.rs` | S9 | |
| `crates/wz-link-lwip/src/rx_sockets.rs` | S9 | |
| `crates/wz-link-lwip/src/static_slots.rs` | S9 | |
| `crates/wz-link-lwip/src/stream.rs` | S9 | |
| `crates/wz-link-lwip/src/tcp.rs` | S9 | |
| `crates/wz-link-lwip/src/tx_pool.rs` | S9 | |
| `crates/wz-link-quic/src/lib.rs` | S9 | |
| `crates/wz-link-quic/src/tuning.rs` | S9 | |
| `crates/wz-link-quic/src/wire.rs` | S9 | |
| `crates/wz-link-quic/src/wire/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-mcu-clock/src/lib.rs` | S9 | |
| `crates/wz-mcu-multicast-e2e/src/fixed.rs` | S9 | |
| `crates/wz-mcu-multicast-e2e/src/lib.rs` | S9 | |
| `crates/wz-mcu-session-acceptor/src/fixed.rs` | S9 | |
| `crates/wz-mcu-session-acceptor/src/lib.rs` | S9 | |
| `crates/wz-mcu-session-acceptor/src/lwip.rs` | S9 | |
| `crates/wz-mesh-client/src/lib.rs` | S10 | |
| `crates/wz-mesh-client/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-node-time/src/clock_registry.rs` | S9 | |
| `crates/wz-node-time/src/event_log.rs` | S9 | |
| `crates/wz-node-time/src/instruments.rs` | S9 | |
| `crates/wz-node-time/src/lib.rs` | S9 | |
| `crates/wz-node-time/src/node_clock.rs` | S9 | |
| `crates/wz-node-time/src/node_clock/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-node-time/src/observation/clock.rs` | S7 | |
| `crates/wz-node-time/src/observation/events.rs` | S7 | |
| `crates/wz-node-time/src/observation/mod.rs` | S7 | |
| `crates/wz-node-time/src/observation/snapshot.rs` | S7 | |
| `crates/wz-node-time/src/observation/supervision.rs` | S7 | |
| `crates/wz-node-time/src/program_closure.rs` | S9 | |
| `crates/wz-node-time/src/standing_cell.rs` | S9 | |
| `crates/wz-node-time/src/test_heap.rs` | excluded: test | The allocator of the unit tests, which counts the allocations a test makes; compiled only under `#[cfg(all(test, any(feature = "time-base", feature = "clock-source")))]` (`lib.rs`). |
| `crates/wz-node-time/src/time_base.rs` | S9 | |
| `crates/wz-node-time/src/time_base/program_calls.rs` | S9 | |
| `crates/wz-node-time/src/timestamp_source.rs` | S9 | |
| `crates/wz-node-time/src/timestamp_source/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-oa-tc6/src/lib.rs` | S9 | |
| `crates/wz-oa-tc6/src/proto.rs` | S9 | |
| `crates/wz-oa-tc6/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-open-plan/src/accept_bounds.rs` | S10 | |
| `crates/wz-open-plan/src/auth_statement.rs` | S5 | |
| `crates/wz-open-plan/src/configured_zid.rs` | S7 | |
| `crates/wz-open-plan/src/declaration_aggregation.rs` | S4 | |
| `crates/wz-open-plan/src/face_links.rs` | S7 | |
| `crates/wz-open-plan/src/gossip_policy.rs` | S4 | |
| `crates/wz-open-plan/src/lib.rs` | S5 | |
| `crates/wz-open-plan/src/lifecycle_seal.rs` | S4 | |
| `crates/wz-open-plan/src/node_declaration.rs` | S4 | |
| `crates/wz-open-plan/src/node_defaults.rs` | S5 | |
| `crates/wz-open-plan/src/node_role.rs` | S7 | |
| `crates/wz-open-plan/src/open_facilities.rs` | S7 | |
| `crates/wz-open-plan/src/open_plan.rs` | S7 | |
| `crates/wz-open-plan/src/open_plan/document_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-open-plan/src/plugin_search_dirs.rs` | S5 | |
| `crates/wz-open-plan/src/policy_statement.rs` | S4 | |
| `crates/wz-open-plan/src/pubkey_identity.rs` | S5 | |
| `crates/wz-open-plan/src/pubkey_pem.rs` | S5 | |
| `crates/wz-open-plan/src/scouting_plan.rs` | S7 | |
| `crates/wz-open-plan/src/secret_text.rs` | S5 | |
| `crates/wz-open-plan/src/session_defaults.rs` | S7 | |
| `crates/wz-open-plan/src/startup_phase.rs` | S4 | |
| `crates/wz-open-plan/src/usrpwd_file.rs` | S5 | |
| `crates/wz-open-plan/src/zenoh_config.rs` | S5 | |
| `crates/wz-open-plan/src/zenoh_config_finding.rs` | S5 | |
| `crates/wz-own/src/claim.rs` | S9 | |
| `crates/wz-own/src/count.rs` | S9 | |
| `crates/wz-own/src/fatal.rs` | S9 | |
| `crates/wz-own/src/interleavings.rs` | excluded: test | loom's scenarios of the kernel's counts and claims, compiled only in a test build with `--cfg loom`. |
| `crates/wz-own/src/lib.rs` | S9 | |
| `crates/wz-own/src/owed.rs` | S9 | |
| `crates/wz-own/src/sequences.rs` | excluded: test | Every short sequence of the kernel's operations run against a model of its holders, compiled only in a test build. |
| `crates/wz-own/src/sync.rs` | S9 | |
| `crates/wz-own/src/under.rs` | S9 | |
| `crates/wz-package-face/src/lib.rs` | S10 | |
| `crates/wz-package-slot/src/lib.rs` | S10 | |
| `crates/wz-packet-socket/src/lib.rs` | S9 | |
| `crates/wz-packet-socket/src/live_capture.rs` | S9 | |
| `crates/wz-packet-socket/src/raweth_socket.rs` | S9 | |
| `crates/wz-platform/src/caller_span.rs` | S7 | |
| `crates/wz-platform/src/file.rs` | S7 | |
| `crates/wz-platform/src/host_load.rs` | S7 | |
| `crates/wz-platform/src/image_stand_in.rs` | excluded: test | The functions an MCU image links for the platform's `os`, made of the test process's own `std` so the kernel arm's callers link as an image would; reached only by `mod image_stand_in` under `all(any(test, feature = "image-stand-in"), not(feature = "std"), not(feature = "os-sys"))` (`lib.rs:49`), the feature named by a dev-dependency alone. |
| `crates/wz-platform/src/lib.rs` | S7 | |
| `crates/wz-platform/src/os.rs` | S7 | |
| `crates/wz-platform/src/os/thread_set.rs` | S7 | |
| `crates/wz-platform/src/secret_bytes.rs` | S7 | |
| `crates/wz-platform/src/sync.rs` | S7 | |
| `crates/wz-platform/src/tls_material.rs` | S7 | |
| `crates/wz-plugin-abi/src/lib.rs` | S10 | |
| `crates/wz-plugin-abi/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/conformance.rs` | excluded: test | The vectors of RFC 9001 appendix A as a check of whatever fills the crypto trait, compiled under `cfg(any(test, feature = "conformance"))` (`lib.rs:21`); the feature's only consumer is a dev-dependency (`wz-tls-mbedtls`'s tests). |
| `crates/wz-quic/src/crypto.rs` | S9 | |
| `crates/wz-quic/src/keys.rs` | S9 | |
| `crates/wz-quic/src/lib.rs` | S9 | |
| `crates/wz-quic/src/limits_generated.rs` | excluded: generated | The value of each limit the crate sizes its tables by, written by `scripts/lib/wz_config.py` from `deploy/wz-config.toml`; read with `lib.rs`, which includes it. |
| `crates/wz-quic/src/protect.rs` | S9 | |
| `crates/wz-quic/src/table.rs` | S9 | |
| `crates/wz-quic/src/tests/mod.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/tests/other_ends.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/tests/refusals.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/tests/rfc9001.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/tests/ring_crypto.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/tests/table.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-quic/src/tls13.rs` | S9 | |
| `crates/wz-rest/src/admin.rs` | S10 | |
| `crates/wz-rest/src/bridge.rs` | S10 | |
| `crates/wz-rest/src/http.rs` | S10 | |
| `crates/wz-rest/src/json.rs` | S10 | |
| `crates/wz-rest/src/lib.rs` | S10 | |
| `crates/wz-rest/src/sse.rs` | S10 | |
| `crates/wz-rest/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/client_store.rs` | S5 | |
| `crates/wz-router-core/src/declared_rows.rs` | S5 | |
| `crates/wz-router-core/src/face.rs` | S4 | |
| `crates/wz-router-core/src/face_io.rs` | S4 | |
| `crates/wz-router-core/src/face_marks.rs` | S4 | |
| `crates/wz-router-core/src/future_interest.rs` | S4 | |
| `crates/wz-router-core/src/gateway_handover.rs` | S4 | |
| `crates/wz-router-core/src/gossip.rs` | S4 | |
| `crates/wz-router-core/src/gossip/rows.rs` | S4 | |
| `crates/wz-router-core/src/group_held.rs` | S4 | |
| `crates/wz-router-core/src/hash.rs` | S4 | |
| `crates/wz-router-core/src/heard_again.rs` | S4 | |
| `crates/wz-router-core/src/host_router.rs` | S4 | |
| `crates/wz-router-core/src/host_router/schedule_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/interceptor/access_control.rs` | S4 | |
| `crates/wz-router-core/src/interceptor/downsampling.rs` | S4 | |
| `crates/wz-router-core/src/interceptor/keyexpr.rs` | S4 | |
| `crates/wz-router-core/src/interceptor/low_pass.rs` | S4 | |
| `crates/wz-router-core/src/interceptor/mod.rs` | S4 | |
| `crates/wz-router-core/src/interceptor/qos_overwrite.rs` | S4 | |
| `crates/wz-router-core/src/interceptor_rules/downsampling.rs` | S4 | |
| `crates/wz-router-core/src/interceptor_rules/low_pass.rs` | S4 | |
| `crates/wz-router-core/src/interceptor_rules/mod.rs` | S4 | |
| `crates/wz-router-core/src/interceptor_rules/qos_overwrite.rs` | S4 | |
| `crates/wz-router-core/src/interest_broker.rs` | S4 | |
| `crates/wz-router-core/src/key_tree.rs` | S4 | |
| `crates/wz-router-core/src/keyexpr_index.rs` | S4 | |
| `crates/wz-router-core/src/lib.rs` | S4 | |
| `crates/wz-router-core/src/linkstate_interest.rs` | S4 | |
| `crates/wz-router-core/src/linkstate_pending.rs` | S4 | |
| `crates/wz-router-core/src/linkstate_routes.rs` | S4 | |
| `crates/wz-router-core/src/local_face.rs` | S4 | |
| `crates/wz-router-core/src/member_rows.rs` | S4 | |
| `crates/wz-router-core/src/net_handle.rs` | S4 | |
| `crates/wz-router-core/src/persistent_map.rs` | S5 | |
| `crates/wz-router-core/src/route_cache.rs` | S4 | |
| `crates/wz-router-core/src/router_engine.rs` | S4 | |
| `crates/wz-router-core/src/router_forward.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/answer_once.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/brokered_interest.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/client_hat_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/declaration_ids.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/egress.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/egress_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/every_node.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/face_key_form.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/face_key_form_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/face_rates.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/face_runtime.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/face_seats.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/face_table.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/face_watch_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/handing_over.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/handing_over_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/held_back.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/held_route.rs` | S10 | |
| `crates/wz-router-core/src/router_forward/kept_offloads.rs` | excluded: test | The offloaded sends a test keeps, compiled only under `#[cfg(all(test, ...))]`. |
| `crates/wz-router-core/src/router_forward/local_publish.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/peer_differential_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/peer_network_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/policy_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/schedule_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/replay_turns.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/replay_turns_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/shed.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/shed_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/table_heap_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/table_sharing_pair_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/table_sharing_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/table_sharing_tests/benches/mod.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/table_sharing_tests/benches/threads.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/tables.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/tables_cell.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/taken_keys.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/taken_keys_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/taken_over.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/taken_over_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/router_forward/told_unasked.rs` | S4 | |
| `crates/wz-router-core/src/router_forward/test_engine.rs` | excluded: test | The engine the router's own unit tests run it on, compiled only under `#[cfg(test)]` (`router_forward.rs:421-422`). |
| `crates/wz-router-core/src/router_forward/test_session.rs` | excluded: test | The sessions the router's own unit tests hand it as faces, compiled only under `#[cfg(test)]` (`router_forward.rs:423-424`). |
| `crates/wz-router-core/src/router_inbound.rs` | S4 | |
| `crates/wz-router-core/src/router_locks.rs` | S4 | |
| `crates/wz-router-core/src/routing_region.rs` | S4 | |
| `crates/wz-router-core/src/routing_spans.rs` | S4 | |
| `crates/wz-router-core/src/rows.rs` | S4 | |
| `crates/wz-router-core/src/session_auth.rs` | S4 | |
| `crates/wz-router-core/src/session_face.rs` | S4 | |
| `crates/wz-router-core/src/shm_relay.rs` | S5 | |
| `crates/wz-router-core/src/shm_relay/posix_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-router-core/src/tables_hold.rs` | S4 | |
| `crates/wz-router-core/src/test_heap.rs` | excluded: test | The allocator of the unit tests, which refuses every allocation of a thread that asks it to; compiled only under `#[cfg(all(test, feature = "gossip"))]` (`lib.rs`). |
| `crates/wz-router-core/src/tick.rs` | S4 | |
| `crates/wz-routing-graph/src/autoconnect.rs` | S4 | |
| `crates/wz-routing-graph/src/lib.rs` | S4 | |
| `crates/wz-routing-graph/src/versioned.rs` | S4 | |
| `crates/wz-runtime-coop/src/app_link.rs` | S12 | |
| `crates/wz-runtime-coop/src/atomic.rs` | S5 | |
| `crates/wz-runtime-coop/src/atomic_model.rs` | excluded: test | The atomics of `atomic.rs` in a test build with the model checker (`model`), re-exported from `wz-host-sync`; no logic of its own. |
| `crates/wz-runtime-coop/src/auth.rs` | S5 | |
| `crates/wz-runtime-coop/src/const_layout.rs` | S5 | |
| `crates/wz-runtime-coop/src/cs.rs` | S5 | |
| `crates/wz-runtime-coop/src/datagram_loss.rs` | S5 | |
| `crates/wz-runtime-coop/src/dial.rs` | S5 | |
| `crates/wz-runtime-coop/src/dtls_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/dtls_link/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/dtls_open.rs` | S5 | |
| `crates/wz-runtime-coop/src/dtls_slot.rs` | S5 | |
| `crates/wz-runtime-coop/src/dtls_slot/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/either_links.rs` | S5 | |
| `crates/wz-runtime-coop/src/erased_socket.rs` | S5 | |
| `crates/wz-runtime-coop/src/erased_socket/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/executor.rs` | S5 | |
| `crates/wz-runtime-coop/src/faces.rs` | S5 | |
| `crates/wz-runtime-coop/src/faces/ports.rs` | S5 | |
| `crates/wz-runtime-coop/src/faces/wait.rs` | S5 | |
| `crates/wz-runtime-coop/src/gates.rs` | S5 | |
| `crates/wz-runtime-coop/src/held_gates.rs` | S5 | |
| `crates/wz-runtime-coop/src/group_transport.rs` | S5 | |
| `crates/wz-runtime-coop/src/ip_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/ip_stack.rs` | S5 | |
| `crates/wz-runtime-coop/src/join_handle.rs` | S5 | |
| `crates/wz-runtime-coop/src/lib.rs` | S5, S10, S12 | |
| `crates/wz-runtime-coop/src/link_body.rs` | S5 | |
| `crates/wz-runtime-coop/src/link_body/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/link_cells.rs` | S5 | |
| `crates/wz-runtime-coop/src/link_storage.rs` | S5 | |
| `crates/wz-runtime-coop/src/local.rs` | S5 | |
| `crates/wz-runtime-coop/src/locator_text.rs` | S5 | |
| `crates/wz-runtime-coop/src/lockset.rs` | S5 | |
| `crates/wz-runtime-coop/src/look_gate.rs` | S5 | |
| `crates/wz-runtime-coop/src/once_rows.rs` | S7 | |
| `crates/wz-runtime-coop/src/owned_session.rs` | S5 | |
| `crates/wz-runtime-coop/src/peer_links.rs` | S5 | |
| `crates/wz-runtime-coop/src/pump_rows.rs` | S5 | |
| `crates/wz-runtime-coop/src/quic_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/quic_link/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/raweth_group.rs` | S5 | |
| `crates/wz-runtime-coop/src/read_right.rs` | S5 | |
| `crates/wz-runtime-coop/src/reading_out.rs` | S5 | |
| `crates/wz-runtime-coop/src/reassembly_rx.rs` | S5 | |
| `crates/wz-runtime-coop/src/runtime_impl.rs` | S5 | |
| `crates/wz-runtime-coop/src/serial_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/serial_link/framing.rs` | S5 | |
| `crates/wz-runtime-coop/src/serial_link/links.rs` | S5 | |
| `crates/wz-runtime-coop/src/session_drive.rs` | S5 | |
| `crates/wz-runtime-coop/src/session_runtime.rs` | S5 | |
| `crates/wz-runtime-coop/src/sock_stream_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/socket_place.rs` | S5 | |
| `crates/wz-runtime-coop/src/static_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/stream_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/stream_link/ahead.rs` | S5 | |
| `crates/wz-runtime-coop/src/stream_link/datagram.rs` | S5 | |
| `crates/wz-runtime-coop/src/stream_link/in_call.rs` | S5 | |
| `crates/wz-runtime-coop/src/stream_link/paced.rs` | S5 | |
| `crates/wz-runtime-coop/src/stream_link/rest.rs` | S5 | |
| `crates/wz-runtime-coop/src/sync.rs` | S5 | |
| `crates/wz-runtime-coop/src/table_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/time.rs` | S5 | |
| `crates/wz-runtime-coop/src/timer.rs` | S5 | |
| `crates/wz-runtime-coop/src/tls_stream.rs` | S5 | |
| `crates/wz-runtime-coop/src/transport.rs` | S5 | |
| `crates/wz-runtime-coop/src/transport/state.rs` | S5 | |
| `crates/wz-runtime-coop/src/udp_lanes.rs` | S5 | |
| `crates/wz-runtime-coop/src/udp_lanes/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/udp_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/unixpipe_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/unixsock_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/vsock_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/ws_link.rs` | S5 | |
| `crates/wz-runtime-coop/src/ws_link/handshake.rs` | S5 | |
| `crates/wz-runtime-coop/src/ws_link/links.rs` | S5 | |
| `crates/wz-runtime-coop/src/ws_link/links/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/ws_link/slot.rs` | S5 | |
| `crates/wz-runtime-coop/src/ws_link/slot/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/ws_link/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-coop/src/yield_now.rs` | S10 | |
| `crates/wz-runtime-core/src/allocator.rs` | S9 | |
| `crates/wz-runtime-core/src/error.rs` | S9 | |
| `crates/wz-runtime-core/src/eth_mac.rs` | S9 | |
| `crates/wz-runtime-core/src/lib.rs` | S9 | |
| `crates/wz-runtime-core/src/runtime.rs` | S9 | |
| `crates/wz-runtime-core/src/rx_slots.rs` | S9 | |
| `crates/wz-runtime-core/src/spi.rs` | S9 | |
| `crates/wz-runtime-core/src/time.rs` | S9 | |
| `crates/wz-runtime-freertos/src/lib.rs` | S9 | |
| `crates/wz-runtime-posix/src/console.rs` | S9 | |
| `crates/wz-runtime-posix/src/control.rs` | S9 | |
| `crates/wz-runtime-posix/src/datagram_loss.rs` | S9 | |
| `crates/wz-runtime-posix/src/glue.rs` | S9 | |
| `crates/wz-runtime-posix/src/group.rs` | S9 | |
| `crates/wz-runtime-posix/src/host.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces/asked.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces/netlink.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces/no_notices.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces/windows_notices.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces/notices.rs` | S9 | |
| `crates/wz-runtime-posix/src/interfaces/request.rs` | S9 | |
| `crates/wz-runtime-posix/src/lib.rs` | S9 | |
| `crates/wz-runtime-posix/src/links.rs` | S9 | |
| `crates/wz-runtime-posix/src/multicast.rs` | S9 | |
| `crates/wz-runtime-posix/src/net.rs` | S9 | |
| `crates/wz-runtime-posix/src/net/multicast.rs` | S9 | |
| `crates/wz-runtime-posix/src/net/ready.rs` | S9 | |
| `crates/wz-runtime-posix/src/net/scouting.rs` | S9 | |
| `crates/wz-runtime-posix/src/raweth.rs` | S9 | |
| `crates/wz-runtime-posix/src/resolve.rs` | S9 | |
| `crates/wz-runtime-posix/src/scouting.rs` | S9 | |
| `crates/wz-runtime-posix/src/serial.rs` | S9 | |
| `crates/wz-runtime-posix/src/slot.rs` | S9 | |
| `crates/wz-runtime-posix/src/sock_stream.rs` | S9 | |
| `crates/wz-runtime-posix/src/unixsock.rs` | S9 | |
| `crates/wz-runtime-posix/src/vsock.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/completion.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/group.rs` | S9 | |
| `crates/wz-runtime-posix/src/stream.rs` | S9 | |
| `crates/wz-runtime-posix/src/unixpipe.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/links.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/mod.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/net.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/posted.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/posted/rooms.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/serial.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/stream.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows/ws.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows_arith.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows_marks.rs` | S9 | |
| `crates/wz-runtime-posix/src/windows_packets.rs` | S9 | |
| `crates/wz-runtime-posix/src/ws.rs` | S9 | |
| `crates/wz-runtime-tokio/src/accept_loop.rs` | S4 | |
| `crates/wz-runtime-tokio/src/accept_loop/discovered_links.rs` | S4 | |
| `crates/wz-runtime-tokio/src/accept_loop/intake.rs` | S4 | |
| `crates/wz-runtime-tokio/src/advanced_cache.rs` | S4 | |
| `crates/wz-runtime-tokio/src/advanced_publisher.rs` | S4 | |
| `crates/wz-runtime-tokio/src/advanced_publisher/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/advanced_subscriber.rs` | S4 | |
| `crates/wz-runtime-tokio/src/capacity_control.rs` | S4 | |
| `crates/wz-runtime-tokio/src/config.rs` | S5 | |
| `crates/wz-runtime-tokio/src/config/forwarder_tests.rs` | excluded: test | The config's tests that drive the router the engine runs, compiled only under `#[cfg(all(test, ...))]` (`config.rs:3860-3861`). |
| `crates/wz-runtime-tokio/src/datagram_pacing.rs` | S5 | |
| `crates/wz-runtime-tokio/src/declare.rs` | S5 | |
| `crates/wz-runtime-tokio/src/emission_cost.rs` | S4 | |
| `crates/wz-runtime-tokio/src/extauth_pubkey_identity.rs` | S5 | |
| `crates/wz-runtime-tokio/src/face_pump.rs` | S4 | |
| `crates/wz-runtime-tokio/src/face_pump/link.rs` | S5 | |
| `crates/wz-runtime-tokio/src/frame_arena.rs` | S5 | |
| `crates/wz-runtime-tokio/src/group.rs` | S4 | |
| `crates/wz-runtime-tokio/src/interceptor/document.rs` | S4 | |
| `crates/wz-runtime-tokio/src/interceptor/mod.rs` | S4 | |
| `crates/wz-runtime-tokio/src/keepalive_pacer.rs` | S4 | |
| `crates/wz-runtime-tokio/src/lib.rs` | S4, S5, S10, S12 | |
| `crates/wz-runtime-tokio/src/link_collision.rs` | S4 | |
| `crates/wz-runtime-tokio/src/link_interfaces.rs` | S10 | |
| `crates/wz-runtime-tokio/src/link_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/link_rx_arena.rs` | S5 | |
| `crates/wz-runtime-tokio/src/link_rx_datagram.rs` | S5 | |
| `crates/wz-runtime-tokio/src/link_rx_pool.rs` | S10 | |
| `crates/wz-runtime-tokio/src/link_socket.rs` | S5 | |
| `crates/wz-runtime-tokio/src/link_tx_pool.rs` | S5 | |
| `crates/wz-runtime-tokio/src/linkstate_routes.rs` | S4 | |
| `crates/wz-runtime-tokio/src/liveness.rs` | S4 | |
| `crates/wz-runtime-tokio/src/loop_peers.rs` | S4 | |
| `crates/wz-runtime-tokio/src/multicast_glue.rs` | S5 | |
| `crates/wz-runtime-tokio/src/multicast_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/multilink.rs` | S4 | |
| `crates/wz-runtime-tokio/src/node_stats.rs` | S4 | |
| `crates/wz-runtime-tokio/src/observer.rs` | S5 | |
| `crates/wz-runtime-tokio/src/owned_declare.rs` | S2 | |
| `crates/wz-runtime-tokio/src/peer_board.rs` | S4 | |
| `crates/wz-runtime-tokio/src/peer_identity.rs` | S4 | |
| `crates/wz-runtime-tokio/src/periodic.rs` | S5 | |
| `crates/wz-runtime-tokio/src/plugins_config.rs` | S5 | |
| `crates/wz-runtime-tokio/src/pubsub.rs` | S5 | |
| `crates/wz-runtime-tokio/src/query.rs` | S5 | |
| `crates/wz-runtime-tokio/src/quic_config.rs` | S5 | |
| `crates/wz-runtime-tokio/src/quic_datagram_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/quic_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/quic_plaintext.rs` | S5 | |
| `crates/wz-runtime-tokio/src/reassembly.rs` | S5 | |
| `crates/wz-runtime-tokio/src/reconnect.rs` | S4 | |
| `crates/wz-runtime-tokio/src/reconnect_scout.rs` | S4 | |
| `crates/wz-runtime-tokio/src/reply.rs` | S5 | |
| `crates/wz-runtime-tokio/src/resource_snapshot_host.rs` | S5 | |
| `crates/wz-runtime-tokio/src/retry_period.rs` | S5 | |
| `crates/wz-runtime-tokio/src/router_forward/engine_face.rs` | S4 | |
| `crates/wz-runtime-tokio/src/router_forward/face_forwarder.rs` | S4 | |
| `crates/wz-runtime-tokio/src/router_forward/fanout_io_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/router_forward/forwarder.rs` | S4 | |
| `crates/wz-runtime-tokio/src/router_forward/joined_link_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/router_forward/mod.rs` | S4 | |
| `crates/wz-runtime-tokio/src/router_forward/router_engine.rs` | S4 | |
| `crates/wz-runtime-tokio/src/routing_policy.rs` | S4 | |
| `crates/wz-runtime-tokio/src/runtime_impl.rs` | S5 | |
| `crates/wz-runtime-tokio/src/runtime_pool.rs` | S5 | |
| `crates/wz-runtime-tokio/src/scouting_autoconnect.rs` | S4 | |
| `crates/wz-runtime-tokio/src/scouting_fanout.rs` | S4 | |
| `crates/wz-runtime-tokio/src/scouting_glue.rs` | S4 | |
| `crates/wz-runtime-tokio/src/scouting_responder.rs` | S4 | |
| `crates/wz-runtime-tokio/src/serial_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/session/admin_declarations.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/admin_space.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/buffered.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/decl_listener.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/frame_offer.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/group_reserve_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/session/held_query.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/liveliness.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/matching_listener.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/mod.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/probe_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/session/publish_common.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/publisher.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/put_route.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/querier.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/queryable.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/reserve_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/session/sample_round.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/shm_query_value_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/session/shm_reply_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/session/subscriber.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session/transport.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session_glue.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session_lifecycle_open.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session_open.rs` | S4 | |
| `crates/wz-runtime-tokio/src/session_spans.rs` | S5 | |
| `crates/wz-runtime-tokio/src/shm_link_handoff_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/startup_phase.rs` | S4 | |
| `crates/wz-runtime-tokio/src/storage_gc_service.rs` | S5 | |
| `crates/wz-runtime-tokio/src/storage_manager_service.rs` | S5 | |
| `crates/wz-runtime-tokio/src/storage_service.rs` | S5 | |
| `crates/wz-runtime-tokio/src/stream_link.rs` | S5 | |
| `crates/wz-runtime-tokio/src/sync.rs` | S4, S5 | |
| `crates/wz-runtime-tokio/src/sync/lock_order.rs` | S4 | |
| `crates/wz-runtime-tokio/src/sync/stand_in.rs` | excluded: test | What a test puts in the place of a wait on a condition variable; compiled only under `#[cfg(test)]` (`sync.rs`). |
| `crates/wz-runtime-tokio/src/test_fixtures.rs` | excluded: test | Fixtures for the crate's own unit tests, compiled only under `#[cfg(test)]` (`lib.rs:437`). |
| `crates/wz-runtime-tokio/src/tls_config.rs` | S5 | |
| `crates/wz-runtime-tokio/src/tls_keylog.rs` | S5 | |
| `crates/wz-runtime-tokio/src/tls_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/udp_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/udp_reliable_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/unixpipe_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/unixsock_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/vsock_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/writer_queue.rs` | S4 | |
| `crates/wz-runtime-tokio/src/ws_pipeline.rs` | S5 | |
| `crates/wz-runtime-tokio/src/zenoh_config_runtime_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-runtime-tokio/src/zero_copy.rs` | S5 | |
| `crates/wz-runtime-zephyr/src/calls.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/core_clock.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/fd.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/glue.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/lib.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/links.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/net.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/stack.rs` | S9 | |
| `crates/wz-runtime-zephyr/src/stream.rs` | S9 | |
| `crates/wz-session-control/src/change.rs` | S7 | |
| `crates/wz-session-control/src/change/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-control/src/lib.rs` | S7 | |
| `crates/wz-session-control/src/owed.rs` | S7 | |
| `crates/wz-session-control/src/owed/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/accept_cookie.rs` | S1 | |
| `crates/wz-session-core/src/accept_state.rs` | S1 | |
| `crates/wz-session-core/src/action_trace.rs` | S3 | |
| `crates/wz-session-core/src/address_text.rs` | S1 | |
| `crates/wz-session-core/src/admission_retry.rs` | S1 | |
| `crates/wz-session-core/src/advanced_key.rs` | S2 | |
| `crates/wz-session-core/src/after_answer.rs` | S7 | |
| `crates/wz-session-core/src/after_answer/link.rs` | S7 | |
| `crates/wz-session-core/src/answer_line.rs` | S2 | |
| `crates/wz-session-core/src/answer_place.rs` | S2 | |
| `crates/wz-session-core/src/app_link_table.rs` | S12 | |
| `crates/wz-session-core/src/app_link_table/rows.rs` | S12 | |
| `crates/wz-session-core/src/app_transport.rs` | S12 | |
| `crates/wz-session-core/src/ascii_split.rs` | S2 | |
| `crates/wz-session-core/src/atomic.rs` | excluded: test | The crate's names for the atomics its modules share across threads: `core`'s, or `portable-atomic`'s `AtomicU32` on a core with no compare-and-swap, re-exported, and the model checker's (`wz-host-sync`) in a test build with `model`; no logic of its own. |
| `crates/wz-session-core/src/atomic64.rs` | S3 | |
| `crates/wz-session-core/src/atomic_tx.rs` | S1 | |
| `crates/wz-session-core/src/atomic_update.rs` | S3 | |
| `crates/wz-session-core/src/attachment.rs` | S2 | |
| `crates/wz-session-core/src/auth_dispatch.rs` | S1 | |
| `crates/wz-session-core/src/bounded.rs` | S3 | |
| `crates/wz-session-core/src/bounded/placed_rows.rs` | S3 | |
| `crates/wz-session-core/src/bounded/placed_text.rs` | S3 | |
| `crates/wz-session-core/src/built_tables.rs` | excluded: test | The tables a test makes of its build's policy, reached only by `#[cfg(test)] mod built_tables` (`lib.rs:261`). |
| `crates/wz-session-core/src/byte_cells.rs` | S3 | |
| `crates/wz-session-core/src/byte_log.rs` | S3 | |
| `crates/wz-session-core/src/byte_run.rs` | S2 | |
| `crates/wz-session-core/src/cache_arena.rs` | S3 | |
| `crates/wz-session-core/src/callbacks.rs` | S2 | |
| `crates/wz-session-core/src/capacity.rs` | S3 | |
| `crates/wz-session-core/src/caps.rs` | S3 | |
| `crates/wz-session-core/src/caps_binding_generated.rs` | S10 | |
| `crates/wz-session-core/src/caps_generated.rs` | S3 | |
| `crates/wz-session-core/src/chain_loss.rs` | S1 | |
| `crates/wz-session-core/src/chain_staging.rs` | S1 | |
| `crates/wz-session-core/src/chunk_log.rs` | S3 | |
| `crates/wz-session-core/src/clock_standing.rs` | S1 | |
| `crates/wz-session-core/src/close_confirm.rs` | S1 | |
| `crates/wz-session-core/src/close_time.rs` | S1 | |
| `crates/wz-session-core/src/close_reason.rs` | S1 | |
| `crates/wz-session-core/src/codec_owned.rs` | S3 | |
| `crates/wz-session-core/src/column_log.rs` | S3 | |
| `crates/wz-session-core/src/column_out.rs` | S10 | |
| `crates/wz-session-core/src/compression.rs` | S1 | |
| `crates/wz-session-core/src/connect_endpoints.rs` | S1 | |
| `crates/wz-session-core/src/counter.rs` | S3 | |
| `crates/wz-session-core/src/credential_identity.rs` | S1 | |
| `crates/wz-session-core/src/datagram_peer.rs` | S1 | |
| `crates/wz-session-core/src/decl_sink.rs` | S2 | |
| `crates/wz-session-core/src/decl_watch.rs` | S7 | |
| `crates/wz-session-core/src/decl_watch/heard.rs` | S7 | |
| `crates/wz-session-core/src/declaration_sync.rs` | S2, S11 | |
| `crates/wz-session-core/src/declare.rs` | S2 | |
| `crates/wz-session-core/src/declare/cross_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/declare/lent_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/declare/liveliness.rs` | S2 | |
| `crates/wz-session-core/src/declare/liveliness_get.rs` | S2 | |
| `crates/wz-session-core/src/declare/liveliness_sample.rs` | S2 | |
| `crates/wz-session-core/src/declare/liveliness_subscriber.rs` | S2 | |
| `crates/wz-session-core/src/declare/local_token.rs` | S2 | |
| `crates/wz-session-core/src/declare/matching.rs` | S2 | |
| `crates/wz-session-core/src/declare/queryable.rs` | S2 | |
| `crates/wz-session-core/src/declare/remote.rs` | S2 | |
| `crates/wz-session-core/src/declare/row_said.rs` | S2 | |
| `crates/wz-session-core/src/declare/subscriber.rs` | S2 | |
| `crates/wz-session-core/src/declare_ext_keyexpr.rs` | S2 | |
| `crates/wz-session-core/src/declare_ext_qos.rs` | S2 | |
| `crates/wz-session-core/src/declare_form.rs` | S2 | |
| `crates/wz-session-core/src/declare_refusal.rs` | S7 | |
| `crates/wz-session-core/src/declare_reply_sink.rs` | S2 | |
| `crates/wz-session-core/src/declare_routing_context.rs` | S2 | |
| `crates/wz-session-core/src/declared_keyexprs.rs` | S1 | |
| `crates/wz-session-core/src/deferred_fire.rs` | S2 | |
| `crates/wz-session-core/src/delivery_lane.rs` | S1 | |
| `crates/wz-session-core/src/delivery_lane/copied.rs` | S1 | |
| `crates/wz-session-core/src/diag.rs` | S3 | |
| `crates/wz-session-core/src/dissect.rs` | S3 | |
| `crates/wz-session-core/src/dissect_schema.rs` | S3 | |
| `crates/wz-session-core/src/doc_out.rs` | S10 | |
| `crates/wz-session-core/src/drive.rs` | S1 | |
| `crates/wz-session-core/src/driver_loop.rs` | S1 | |
| `crates/wz-session-core/src/dropped.rs` | S3 | |
| `crates/wz-session-core/src/due_word.rs` | S1 | |
| `crates/wz-session-core/src/dues.rs` | S1 | |
| `crates/wz-session-core/src/duty_outbox.rs` | S2 | |
| `crates/wz-session-core/src/encoded_push.rs` | S2 | |
| `crates/wz-session-core/src/encoding.rs` | S2 | |
| `crates/wz-session-core/src/encoding_hint.rs` | S2 | |
| `crates/wz-session-core/src/endpoint.rs` | S1 | |
| `crates/wz-session-core/src/endpoint_tries.rs` | S1 | |
| `crates/wz-session-core/src/entity_global_id.rs` | S10 | |
| `crates/wz-session-core/src/entity_ids.rs` | S1 | |
| `crates/wz-session-core/src/entropy.rs` | S1 | |
| `crates/wz-session-core/src/epoch.rs` | S1 | |
| `crates/wz-session-core/src/event_ring.rs` | S3 | |
| `crates/wz-session-core/src/ext_admit.rs` | S1 | |
| `crates/wz-session-core/src/ext_admit/chain.rs` | S1 | |
| `crates/wz-session-core/src/ext_body_rules.rs` | S1 | |
| `crates/wz-session-core/src/ext_chain.rs` | S1 | |
| `crates/wz-session-core/src/ext_chain_role.rs` | S1 | |
| `crates/wz-session-core/src/ext_chains_cfg.rs` | S1 | |
| `crates/wz-session-core/src/ext_header.rs` | S1 | |
| `crates/wz-session-core/src/ext_name.rs` | S1 | |
| `crates/wz-session-core/src/ext_nodeid.rs` | S1 | |
| `crates/wz-session-core/src/ext_view.rs` | S1 | |
| `crates/wz-session-core/src/extauth.rs` | S1 | |
| `crates/wz-session-core/src/extbound.rs` | S1 | |
| `crates/wz-session-core/src/extcompression.rs` | S1 | |
| `crates/wz-session-core/src/extfragment.rs` | S1 | |
| `crates/wz-session-core/src/extkeytable.rs` | S12 | |
| `crates/wz-session-core/src/extlowlatency.rs` | S1 | |
| `crates/wz-session-core/src/extmultilink.rs` | S1 | |
| `crates/wz-session-core/src/extpatch.rs` | S1 | |
| `crates/wz-session-core/src/extqos.rs` | S1 | |
| `crates/wz-session-core/src/extqos_offer.rs` | S1 | |
| `crates/wz-session-core/src/extregion.rs` | S1 | |
| `crates/wz-session-core/src/extshm.rs` | S1 | |
| `crates/wz-session-core/src/face.rs` | S1 | |
| `crates/wz-session-core/src/face_listener_rows.rs` | S7 | |
| `crates/wz-session-core/src/face_listener_rows/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/face_plane.rs` | S2 | |
| `crates/wz-session-core/src/face_read.rs` | S1 | |
| `crates/wz-session-core/src/face_read/walk.rs` | S1 | |
| `crates/wz-session-core/src/face_rejoin.rs` | S1 | |
| `crates/wz-session-core/src/face_row.rs` | S1 | |
| `crates/wz-session-core/src/face_row/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/face_send.rs` | S1 | |
| `crates/wz-session-core/src/face_table.rs` | S10 | |
| `crates/wz-session-core/src/face_table/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/facilities.rs` | S3 | |
| `crates/wz-session-core/src/few.rs` | S3 | |
| `crates/wz-session-core/src/filter_verdicts.rs` | S2 | |
| `crates/wz-session-core/src/filter_verdicts/held.rs` | S2 | |
| `crates/wz-session-core/src/foreign_version.rs` | S10 | |
| `crates/wz-session-core/src/fragment_pacing.rs` | S1 | |
| `crates/wz-session-core/src/frame_encode.rs` | S1 | |
| `crates/wz-session-core/src/get_legs.rs` | S2 | |
| `crates/wz-session-core/src/get_legs/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/group_locator.rs` | S1 | |
| `crates/wz-session-core/src/group_membership.rs` | S1 | |
| `crates/wz-session-core/src/handshake_axes.rs` | S1 | |
| `crates/wz-session-core/src/handshake_bound.rs` | S1 | |
| `crates/wz-session-core/src/handshake_sieve.rs` | S1 | |
| `crates/wz-session-core/src/joined_names.rs` | S3 | |
| `crates/wz-session-core/src/listen_shares.rs` | S1 | |
| `crates/wz-session-core/src/message_name.rs` | S2 | |
| `crates/wz-session-core/src/peer_list.rs` | S1 | |
| `crates/wz-session-core/src/group_ask.rs` | S1 | |
| `crates/wz-session-core/src/peer_row.rs` | S10 | |
| `crates/wz-session-core/src/promise_word.rs` | S1 | |
| `crates/wz-session-core/src/promises.rs` | S1 | |
| `crates/wz-session-core/src/lent_share.rs` | S12 | |
| `crates/wz-session-core/src/receiver_ledger.rs` | S12 | |
| `crates/wz-session-core/src/receiver_ledger/said.rs` | S12 | |
| `crates/wz-session-core/src/send_as.rs` | S2 | |
| `crates/wz-session-core/src/send_lane.rs` | S1 | |
| `crates/wz-session-core/src/send_place.rs` | S1 | |
| `crates/wz-session-core/src/group_hold.rs` | S1 | |
| `crates/wz-session-core/src/group_step.rs` | S1 | |
| `crates/wz-session-core/src/group_view.rs` | S1 | |
| `crates/wz-session-core/src/handed.rs` | S1 | |
| `crates/wz-session-core/src/handshake_encode.rs` | S1 | |
| `crates/wz-session-core/src/heap_account.rs` | S3 | |
| `crates/wz-session-core/src/held_key.rs` | S7 | |
| `crates/wz-session-core/src/held_list.rs` | S2 | |
| `crates/wz-session-core/src/held_peers.rs` | S1 | |
| `crates/wz-session-core/src/held_place.rs` | S3 | |
| `crates/wz-session-core/src/held_slab.rs` | S7 | |
| `crates/wz-session-core/src/held_tick.rs` | S7 | |
| `crates/wz-session-core/src/hlc.rs` | S1 | |
| `crates/wz-session-core/src/id_map.rs` | S2 | |
| `crates/wz-session-core/src/id_order.rs` | S10 | |
| `crates/wz-session-core/src/identity_provision.rs` | S1 | |
| `crates/wz-session-core/src/inbound.rs` | S1 | |
| `crates/wz-session-core/src/initial_sn.rs` | S1 | |
| `crates/wz-session-core/src/instance_admission.rs` | S11 | |
| `crates/wz-session-core/src/integer_text.rs` | S1 | |
| `crates/wz-session-core/src/interest_build.rs` | S2 | |
| `crates/wz-session-core/src/interval_meter.rs` | S3 | |
| `crates/wz-session-core/src/join_decode.rs` | S3 | |
| `crates/wz-session-core/src/json.rs` | S3, S10 | |
| `crates/wz-session-core/src/json5.rs` | S3 | |
| `crates/wz-session-core/src/json5_lex.rs` | S3 | |
| `crates/wz-session-core/src/json5_rows.rs` | S3 | |
| `crates/wz-session-core/src/judged.rs` | S1 | |
| `crates/wz-session-core/src/kept_text.rs` | S12 | |
| `crates/wz-session-core/src/key_allowance.rs` | S2 | |
| `crates/wz-session-core/src/key_arena.rs` | S3 | |
| `crates/wz-session-core/src/key_arena/far.rs` | S3 | |
| `crates/wz-session-core/src/key_arena/postings.rs` | S3 | |
| `crates/wz-session-core/src/key_catalogue.rs` | S2 | |
| `crates/wz-session-core/src/key_gate.rs` | S1 | |
| `crates/wz-session-core/src/key_gate_open.rs` | S1 | |
| `crates/wz-session-core/src/keyexpr_canon.rs` | S2 | |
| `crates/wz-session-core/src/keyexpr_canon/pass.rs` | S2 | |
| `crates/wz-session-core/src/keyexpr_prefix.rs` | S2 | |
| `crates/wz-session-core/src/laid_puts.rs` | S7 | |
| `crates/wz-session-core/src/lease.rs` | S1 | |
| `crates/wz-session-core/src/lent_control.rs` | S2 | |
| `crates/wz-session-core/src/lent_ingress.rs` | S10 | |
| `crates/wz-session-core/src/lent_layout.rs` | S2 | |
| `crates/wz-session-core/src/lent_push.rs` | S2 | |
| `crates/wz-session-core/src/lent_request.rs` | S2 | |
| `crates/wz-session-core/src/lent_response.rs` | S2 | |
| `crates/wz-session-core/src/lib.rs` | S1, S3, S10, S11, S12 | |
| `crates/wz-session-core/src/lifecycle_contract.rs` | S1 | |
| `crates/wz-session-core/src/lifecycle_monitor.rs` | S1 | |
| `crates/wz-session-core/src/lifecycle_node.rs` | S1 | |
| `crates/wz-session-core/src/lifecycle_query.rs` | S2 | |
| `crates/wz-session-core/src/lifecycle_wire.rs` | S1 | |
| `crates/wz-session-core/src/lifecycle_wire/decision_words.rs` | S1 | |
| `crates/wz-session-core/src/limit_binding.rs` | S10 | |
| `crates/wz-session-core/src/limit_corpus.rs` | excluded: test | the documents and the snapshots each door's tests assert, shared by those tests; no machine reads it |
| `crates/wz-session-core/src/limits.rs` | S10 | |
| `crates/wz-session-core/src/limits_generated.rs` | S10 | |
| `crates/wz-session-core/src/link.rs` | S1 | |
| `crates/wz-session-core/src/link/interface_names.rs` | S1 | |
| `crates/wz-session-core/src/link/lanes.rs` | S5 | |
| `crates/wz-session-core/src/link/records.rs` | S5 | |
| `crates/wz-session-core/src/link_admission.rs` | S1 | |
| `crates/wz-session-core/src/link_class.rs` | S1 | |
| `crates/wz-session-core/src/link_facts.rs` | S1 | |
| `crates/wz-session-core/src/link_gate.rs` | S1 | |
| `crates/wz-session-core/src/link_gate/publishers.rs` | S7 | |
| `crates/wz-session-core/src/link_intent.rs` | S1 | |
| `crates/wz-session-core/src/link_life.rs` | S1 | |
| `crates/wz-session-core/src/link_report.rs` | S1 | |
| `crates/wz-session-core/src/link_restriction.rs` | S1 | |
| `crates/wz-session-core/src/link_settings.rs` | S1 | |
| `crates/wz-session-core/src/link_step.rs` | S12 | |
| `crates/wz-session-core/src/link_tag.rs` | S12 | |
| `crates/wz-session-core/src/linkstate_oam.rs` | S10 | |
| `crates/wz-session-core/src/listener_set.rs` | S7 | |
| `crates/wz-session-core/src/locality.rs` | S2 | |
| `crates/wz-session-core/src/locator.rs` | S1 | |
| `crates/wz-session-core/src/locator_directory.rs` | S1 | |
| `crates/wz-session-core/src/locator_grammar.rs` | S1 | |
| `crates/wz-session-core/src/machine_class_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/match_set.rs` | S2 | |
| `crates/wz-session-core/src/member_row.rs` | S1 | |
| `crates/wz-session-core/src/metadata.rs` | S3 | |
| `crates/wz-session-core/src/member_duty.rs` | S1 | |
| `crates/wz-session-core/src/member_life.rs` | S1 | |
| `crates/wz-session-core/src/member_life/count_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/member_node.rs` | S1 | |
| `crates/wz-session-core/src/multicast_dispatch.rs` | S1 | |
| `crates/wz-session-core/src/multicast_dispatch/nodes.rs` | S1 | |
| `crates/wz-session-core/src/multicast_dispatch/nodes/said_life_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/multicast_join.rs` | S1 | |
| `crates/wz-session-core/src/multicast_member_scope.rs` | S1 | |
| `crates/wz-session-core/src/multicast_params.rs` | S1 | |
| `crates/wz-session-core/src/multicast_peer_lost.rs` | S1 | |
| `crates/wz-session-core/src/multicast_peer_rows.rs` | S1 | |
| `crates/wz-session-core/src/multicast_reply_sink.rs` | S1, S2 | |
| `crates/wz-session-core/src/multicast_rx.rs` | S1 | |
| `crates/wz-session-core/src/multicast_stats.rs` | S1 | |
| `crates/wz-session-core/src/multicast_tx.rs` | S1 | |
| `crates/wz-session-core/src/named_key.rs` | S2 | |
| `crates/wz-session-core/src/namespace.rs` | S2 | |
| `crates/wz-session-core/src/network_message.rs` | S1 | |
| `crates/wz-session-core/src/network_message/pull.rs` | S1 | |
| `crates/wz-session-core/src/network_message/push_read.rs` | S1 | |
| `crates/wz-session-core/src/network_message/request_publication.rs` | S1 | |
| `crates/wz-session-core/src/network_message/request_read.rs` | S1 | |
| `crates/wz-session-core/src/network_message/response_read.rs` | S1 | |
| `crates/wz-session-core/src/ntp64.rs` | S1 | |
| `crates/wz-session-core/src/observer.rs` | S3 | |
| `crates/wz-session-core/src/oldest_instant.rs` | S10 | |
| `crates/wz-session-core/src/on_use.rs` | S3 | |
| `crates/wz-session-core/src/owed_replies.rs` | S3 | |
| `crates/wz-session-core/src/owned_row.rs` | S1 | |
| `crates/wz-session-core/src/owned_send.rs` | S1 | |
| `crates/wz-session-core/src/parse_error.rs` | S3 | |
| `crates/wz-session-core/src/passive.rs` | S3 | |
| `crates/wz-session-core/src/passive/sn_holes.rs` | S3 | |
| `crates/wz-session-core/src/passive_keyexpr.rs` | S3 | |
| `crates/wz-session-core/src/passive_messages.rs` | S3 | |
| `crates/wz-session-core/src/passive_messages/last_payload.rs` | S3 | |
| `crates/wz-session-core/src/peer_init_caps.rs` | S1 | |
| `crates/wz-session-core/src/peer_planner.rs` | S1 | |
| `crates/wz-session-core/src/peer_table.rs` | S1 | |
| `crates/wz-session-core/src/peer_tables.rs` | S1 | |
| `crates/wz-session-core/src/peer_target.rs` | S1 | |
| `crates/wz-session-core/src/pending_get.rs` | S2 | |
| `crates/wz-session-core/src/periodic_jobs.rs` | S7 | |
| `crates/wz-session-core/src/program_storage.rs` | S1 | |
| `crates/wz-session-core/src/placed.rs` | S3 | |
| `crates/wz-session-core/src/plane_lock.rs` | S2 | |
| `crates/wz-session-core/src/policy.rs` | S3 | |
| `crates/wz-session-core/src/policy_binding.rs` | S10 | |
| `crates/wz-session-core/src/policy_document.rs` | S10 | |
| `crates/wz-session-core/src/policy_generated.rs` | S3 | |
| `crates/wz-session-core/src/pool_gauge.rs` | S3 | |
| `crates/wz-session-core/src/process_limits.rs` | S10 | |
| `crates/wz-session-core/src/process_limits/snapshot.rs` | S10 | |
| `crates/wz-session-core/src/profile_rows.rs` | S10 | |
| `crates/wz-session-core/src/profile_table.rs` | S10 | |
| `crates/wz-session-core/src/publication_cache_store.rs` | S6 | |
| `crates/wz-session-core/src/publish_options.rs` | S2 | |
| `crates/wz-session-core/src/pubsub.rs` | S2 | |
| `crates/wz-session-core/src/pubsub/alias_absorb.rs` | S2 | |
| `crates/wz-session-core/src/pubsub/in_place.rs` | S2 | |
| `crates/wz-session-core/src/pubsub/kept_names.rs` | S7 | |
| `crates/wz-session-core/src/pubsub/placed_names.rs` | S7 | |
| `crates/wz-session-core/src/pubsub/repeated_push.rs` | S2 | |
| `crates/wz-session-core/src/push_build.rs` | S2 | |
| `crates/wz-session-core/src/push_routing_context.rs` | S2 | |
| `crates/wz-session-core/src/put_payload.rs` | S2 | |
| `crates/wz-session-core/src/qos.rs` | S2 | |
| `crates/wz-session-core/src/query.rs` | S2 | |
| `crates/wz-session-core/src/query/in_place.rs` | S2 | |
| `crates/wz-session-core/src/query/pinned.rs` | S2 | |
| `crates/wz-session-core/src/query_mode.rs` | S2 | |
| `crates/wz-session-core/src/query_options.rs` | S2 | |
| `crates/wz-session-core/src/query_parts.rs` | S2 | |
| `crates/wz-session-core/src/query_plane.rs` | S2 | |
| `crates/wz-session-core/src/query_plane/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/query_rows.rs` | S2 | |
| `crates/wz-session-core/src/query_rows/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/query_sink.rs` | S2 | |
| `crates/wz-session-core/src/query_value_ext.rs` | S2 | |
| `crates/wz-session-core/src/queryable_info.rs` | S2 | |
| `crates/wz-session-core/src/quota.rs` | S3 | |
| `crates/wz-session-core/src/raweth_link.rs` | S1 | |
| `crates/wz-session-core/src/reask.rs` | S1 | |
| `crates/wz-session-core/src/reassembly_dispatch.rs` | S1 | |
| `crates/wz-session-core/src/reconnect.rs` | S1 | |
| `crates/wz-session-core/src/region_partition.rs` | S1 | |
| `crates/wz-session-core/src/registry_error.rs` | S3 | |
| `crates/wz-session-core/src/reliability.rs` | S2 | |
| `crates/wz-session-core/src/replay_cursor.rs` | S3 | |
| `crates/wz-session-core/src/replay_pacing.rs` | S3 | |
| `crates/wz-session-core/src/replay_publisher.rs` | S11, S12 | |
| `crates/wz-session-core/src/replay_subscriber.rs` | S11, S12 | |
| `crates/wz-session-core/src/reply.rs` | S2 | |
| `crates/wz-session-core/src/reply/in_place.rs` | S2 | |
| `crates/wz-session-core/src/reply_acceptance.rs` | S2 | |
| `crates/wz-session-core/src/reply_hold.rs` | S2 | |
| `crates/wz-session-core/src/reply_pass.rs` | S2 | |
| `crates/wz-session-core/src/reply_sink.rs` | S2 | |
| `crates/wz-session-core/src/reply_stage.rs` | S2 | |
| `crates/wz-session-core/src/request_build.rs` | S2 | |
| `crates/wz-session-core/src/request_routing_context.rs` | S2 | |
| `crates/wz-session-core/src/reset_generations.rs` | S2 | |
| `crates/wz-session-core/src/resource_snapshot.rs` | S3 | |
| `crates/wz-session-core/src/response_build.rs` | S2 | |
| `crates/wz-session-core/src/response_final_build.rs` | S2 | |
| `crates/wz-session-core/src/response_sink.rs` | S2 | |
| `crates/wz-session-core/src/retry_period.rs` | S1 | |
| `crates/wz-session-core/src/round.rs` | S2 | |
| `crates/wz-session-core/src/round/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/routed_push.rs` | S2 | |
| `crates/wz-session-core/src/row_callback.rs` | S2 | |
| `crates/wz-session-core/src/row_link.rs` | S1 | |
| `crates/wz-session-core/src/row_pool.rs` | S3 | |
| `crates/wz-session-core/src/runtime_cell.rs` | S3 | |
| `crates/wz-session-core/src/rx_profile.rs` | S3 | |
| `crates/wz-session-core/src/sample.rs` | S2 | |
| `crates/wz-session-core/src/sample_kind.rs` | S2 | |
| `crates/wz-session-core/src/scout_initiator.rs` | S1 | |
| `crates/wz-session-core/src/scout_params.rs` | S1 | |
| `crates/wz-session-core/src/scout_responder.rs` | S1 | |
| `crates/wz-session-core/src/scout_static.rs` | S1 | |
| `crates/wz-session-core/src/scout_trace.rs` | S1 | |
| `crates/wz-session-core/src/scouting_host.rs` | S1 | |
| `crates/wz-session-core/src/scouting_host/hello_list.rs` | S1 | |
| `crates/wz-session-core/src/scouting_host/held_hello.rs` | S1 | |
| `crates/wz-session-core/src/scouting_host/held_hello/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/scouting_host/scouting_probe.rs` | excluded: test | The scouting machine driven through whole windows for a profiler, reached only by `#[cfg(test)] mod scouting_probe` (`scouting_host.rs:394`). |
| `crates/wz-session-core/src/scouting_host/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/scouting_host/window.rs` | S1 | |
| `crates/wz-session-core/src/scouting_host/window/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/scouting_message.rs` | S1 | |
| `crates/wz-session-core/src/scouting_message_parity.rs` | excluded: test | Parity tests of Scout and Hello against their documents, compiled only under `#[cfg(all(test, ...))]` (`lib.rs:1139`). |
| `crates/wz-session-core/src/sealed_command.rs` | S1 | |
| `crates/wz-session-core/src/seams/mod.rs` | S1 | |
| `crates/wz-session-core/src/seams/session_body.rs` | S1 | |
| `crates/wz-session-core/src/seams/session_generated/init_outcome.rs` | excluded: generated | Written by `sce-codegen generate` from `sources/session/proposed/session_seam.scxml` (`// SCE-GENERATED`); the body over it is S1 row 100. |
| `crates/wz-session-core/src/seams/session_generated/mod.rs` | S1 | |
| `crates/wz-session-core/src/seams/session_generated/session_seam.rs` | excluded: generated | Written by `sce-codegen generate` from `sources/session/proposed/session_seam.scxml` (`// SCE-GENERATED`); the body over it is S1 row 100. |
| `crates/wz-session-core/src/seams/transport_body.rs` | S1 | |
| `crates/wz-session-core/src/seams/transport_generated/init_outcome.rs` | excluded: generated | Written by `sce-codegen generate` from `sources/session/proposed/transport_seam.scxml` (`// SCE-GENERATED`); the body over it is S1 row 100. |
| `crates/wz-session-core/src/seams/transport_generated/link_tx.rs` | excluded: generated | Written by `sce-codegen generate` from `sources/session/proposed/transport_seam.scxml` (`// SCE-GENERATED`); the body over it is S1 row 100. |
| `crates/wz-session-core/src/seams/transport_generated/mod.rs` | S1 | |
| `crates/wz-session-core/src/seams/transport_generated/transport_seam.rs` | excluded: generated | Written by `sce-codegen generate` from `sources/session/proposed/transport_seam.scxml` (`// SCE-GENERATED`); the body over it is S1 row 100. |
| `crates/wz-session-core/src/seams/transport_generated/tx_result.rs` | excluded: generated | Written by `sce-codegen generate` from `sources/session/proposed/transport_seam.scxml` (`// SCE-GENERATED`); the body over it is S1 row 100. |
| `crates/wz-session-core/src/selector_params.rs` | S2 | |
| `crates/wz-session-core/src/send_declare_error.rs` | S3 | |
| `crates/wz-session-core/src/send_deferral.rs` | S1 | |
| `crates/wz-session-core/src/send_gate.rs` | S1 | |
| `crates/wz-session-core/src/send_wire_error.rs` | S3 | |
| `crates/wz-session-core/src/serde_codec.rs` | S3 | |
| `crates/wz-session-core/src/serde_format.rs` | S3 | |
| `crates/wz-session-core/src/serial_link.rs` | S1 | |
| `crates/wz-session-core/src/session_actions.rs` | S1 | |
| `crates/wz-session-core/src/session_actions/bundle_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/session_actions/bundle_tests/recorded_batches.rs` | excluded: test | Test-only file by the module that declares it. |
| `crates/wz-session-core/src/session_actions/bundle_tests/recorded_rooms.rs` | excluded: test | Test-only file by the module that declares it. |
| `crates/wz-session-core/src/session_actions/bundle_tests/recorded_sends.rs` | excluded: test | Test-only file by the module that declares it. |
| `crates/wz-session-core/src/session_actions/first_waits.rs` | S1 | |
| `crates/wz-session-core/src/session_actions/send_deferral.rs` | S1 | |
| `crates/wz-session-core/src/session_init_params.rs` | S1 | |
| `crates/wz-session-core/src/session_memory.rs` | S10 | |
| `crates/wz-session-core/src/session_settings.rs` | S1 | |
| `crates/wz-session-core/src/session_slot.rs` | S1 | |
| `crates/wz-session-core/src/session_state.rs` | S2 | |
| `crates/wz-session-core/src/session_tables.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/abandoned.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/change.rs` | S7 | |
| `crates/wz-session-core/src/session_tables/get_end.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/get_row.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/own_key.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/plans.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/row_fact.rs` | S7 | |
| `crates/wz-session-core/src/session_tables/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/session_tables/went.rs` | S2 | |
| `crates/wz-session-core/src/session_tables/told.rs` | S7 | |
| `crates/wz-session-core/src/session_tables/told/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/session_tables/told/tests/entity_change.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/session_timeouts.rs` | S1 | |
| `crates/wz-session-core/src/session_timers.rs` | S1 | |
| `crates/wz-session-core/src/session_zid.rs` | S10 | |
| `crates/wz-session-core/src/shared_key_ids.rs` | S12 | |
| `crates/wz-session-core/src/shared_key_ids/block.rs` | S12 | |
| `crates/wz-session-core/src/signing_key.rs` | S1 | |
| `crates/wz-session-core/src/sink.rs` | S3 | |
| `crates/wz-session-core/src/frame_verdict.rs` | S3 | |
| `crates/wz-session-core/src/rising_count.rs` | S2 | |
| `crates/wz-session-core/src/sip_hash.rs` | S2 | |
| `crates/wz-session-core/src/slot_map.rs` | S2 | |
| `crates/wz-session-core/src/slot_map/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/slot_observer.rs` | S3 | |
| `crates/wz-session-core/src/sn.rs` | S1 | |
| `crates/wz-session-core/src/sorted_chunks.rs` | S2 | |
| `crates/wz-session-core/src/sorted_vec.rs` | S3 | |
| `crates/wz-session-core/src/source_info.rs` | S2 | |
| `crates/wz-session-core/src/source_info_ext.rs` | S2 | |
| `crates/wz-session-core/src/stated_names.rs` | S10 | |
| `crates/wz-session-core/src/stated_policies.rs` | S10 | |
| `crates/wz-session-core/src/static_key_ids.rs` | S12 | |
| `crates/wz-session-core/src/static_key_ids/fixture_generated.rs` | excluded: generated | The table of the crate's test fixture `static_key_ids/fixture.json`, written by `scripts/lib/wz_config.py`; included by `static_key_ids.rs` in the crate's tests. |
| `crates/wz-session-core/src/static_key_ids/none_generated.rs` | excluded: generated | The empty table a build given no list holds, written by `scripts/lib/wz_config.py`; included by `static_key_ids.rs` through `build.rs`. |
| `crates/wz-session-core/src/stats.rs` | S3 | |
| `crates/wz-session-core/src/stats_registry.rs` | S3 | |
| `crates/wz-session-core/src/stats_registry/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/step_lend.rs` | S3 | |
| `crates/wz-session-core/src/stream_supervisor.rs` | S11, S12 | |
| `crates/wz-session-core/src/stream_window.rs` | S1 | |
| `crates/wz-session-core/src/supervisor.rs` | S1 | |
| `crates/wz-session-core/src/switchboard.rs` | S3 | |
| `crates/wz-session-core/src/table_growth.rs` | S1 | |
| `crates/wz-session-core/src/table_hasher.rs` | S1 | |
| `crates/wz-session-core/src/table_view.rs` | S1 | |
| `crates/wz-session-core/src/test_axes.rs` | excluded: test | The values a unit test walks of an axis, fewer of them under Miri; compiled only under `#[cfg(all(test, ...))]` (`lib.rs`). |
| `crates/wz-session-core/src/test_heap.rs` | excluded: test | The allocator of the unit tests, which refuses every allocation of a thread that asks it to; compiled only under `#[cfg(all(test, feature = "alloc"))]` (`lib.rs`). |
| `crates/wz-session-core/src/text_hash.rs` | S3, S12 | |
| `crates/wz-session-core/src/text_out.rs` | S3 | |
| `crates/wz-session-core/src/thin_call.rs` | S2 | |
| `crates/wz-session-core/src/time_range.rs` | S10 | |
| `crates/wz-session-core/src/timestamp_visibility.rs` | S2 | |
| `crates/wz-session-core/src/transfer_procedure.rs` | S11 | |
| `crates/wz-session-core/src/transmitted.rs` | S1 | |
| `crates/wz-session-core/src/transport_compose.rs` | S1 | |
| `crates/wz-session-core/src/transport_compose/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/transport_header_parity.rs` | excluded: test | Parity tests of the Frame and Fragment headers against their documents, compiled only under `#[cfg(all(test, ...))]` (`lib.rs:1149`). |
| `crates/wz-session-core/src/transport_message_parity.rs` | excluded: test | Parity tests of the handshake messages against their documents, compiled only under `#[cfg(all(test, ...))]` (`lib.rs:1128`). |
| `crates/wz-session-core/src/transport_mode.rs` | S1 | |
| `crates/wz-session-core/src/transport_place.rs` | S1 | |
| `crates/wz-session-core/src/transport_profile.rs` | S1 | |
| `crates/wz-session-core/src/transport_profile/owned.rs` | S1 | |
| `crates/wz-session-core/src/transport_refusal.rs` | S1 | |
| `crates/wz-session-core/src/transport_timers.rs` | S1 | |
| `crates/wz-session-core/src/transport_tx.rs` | S1 | |
| `crates/wz-session-core/src/transport_tx/link_place.rs` | S1 | |
| `crates/wz-session-core/src/transport_tx/ring_lend.rs` | S1 | |
| `crates/wz-session-core/src/ts_stack.rs` | S2 | |
| `crates/wz-session-core/src/tx_buf.rs` | S1 | |
| `crates/wz-session-core/src/tx_buf/encode.rs` | S1 | |
| `crates/wz-session-core/src/tx_deadline.rs` | S1 | |
| `crates/wz-session-core/src/tx_lease.rs` | S1 | |
| `crates/wz-session-core/src/tx_ring.rs` | S1 | |
| `crates/wz-session-core/src/tx_ring/book.rs` | S1 | |
| `crates/wz-session-core/src/unicast_rx.rs` | S1 | |
| `crates/wz-session-core/src/unit_walk.rs` | S1 | |
| `crates/wz-session-core/src/unicast_transport.rs` | S1 | |
| `crates/wz-session-core/src/unit_ext.rs` | S1 | |
| `crates/wz-session-core/src/unit_front.rs` | S3 | |
| `crates/wz-session-core/src/unit_skeleton.rs` | S3 | |
| `crates/wz-session-core/src/unmet.rs` | S1 | |
| `crates/wz-session-core/src/unsent_replies.rs` | S7 | |
| `crates/wz-session-core/src/usrpwd_dictionary.rs` | S6 | |
| `crates/wz-session-core/src/utf8_prefix.rs` | S3 | |
| `crates/wz-session-core/src/vle.rs` | S3 | |
| `crates/wz-session-core/src/way_number.rs` | S2 | |
| `crates/wz-session-core/src/wire.rs` | S1 | |
| `crates/wz-session-core/src/wire_bincode.rs` | S1 | |
| `crates/wz-session-core/src/wire_dialect.rs` | S2 | |
| `crates/wz-session-core/src/wire_id.rs` | S1 | |
| `crates/wz-session-core/src/wire_key.rs` | S2 | |
| `crates/wz-session-core/src/wire_noise.rs` | S1 | |
| `crates/wz-session-core/src/wireexpr_build.rs` | S1, S2 | |
| `crates/wz-session-core/src/wireexpr_resolve.rs` | S1, S2 | |
| `crates/wz-session-core/src/wrapping_ticks.rs` | S1 | |
| `crates/wz-session-core/src/write_failure.rs` | S1 | |
| `crates/wz-session-core/src/ws_link.rs` | S1 | |
| `crates/wz-session-core/src/ws_link/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-core/src/wz_root.rs` | S3 | |
| `crates/wz-session-core/src/zid_derivation.rs` | S12 | |
| `crates/wz-session-core/src/zid_hex.rs` | S3 | |
| `crates/wz-session-lwip/src/datagram.rs` | S9 | |
| `crates/wz-session-lwip/src/lib.rs` | S9 | |
| `crates/wz-session-lwip/src/links.rs` | S9 | |
| `crates/wz-session-lwip/src/listener.rs` | S9 | |
| `crates/wz-session-lwip/src/multicast_drive.rs` | S9 | |
| `crates/wz-session-lwip/src/session_drive.rs` | S9 | |
| `crates/wz-session-lwip/src/session_host.rs` | S9 | |
| `crates/wz-session-lwip/src/slot_node.rs` | S9 | |
| `crates/wz-session-lwip/src/stream.rs` | S9 | |
| `crates/wz-session-lwip/src/two_session_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-lwip/src/tx_pool_session_tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-mcu/src/admin_fixed.rs` | S5 | |
| `crates/wz-session-mcu/src/admin_host.rs` | S5 | |
| `crates/wz-session-mcu/src/admin_node.rs` | S10 | |
| `crates/wz-session-mcu/src/admin_status.rs` | S5 | |
| `crates/wz-session-mcu/src/app_layer.rs` | S5 | |
| `crates/wz-session-mcu/src/client_node.rs` | S10 | |
| `crates/wz-session-mcu/src/connect_manager.rs` | S5 | |
| `crates/wz-session-mcu/src/contract.rs` | excluded: test | Decision D7's conformance table and recording opener, compiled only for tests and the test-support feature (`lib.rs:70`); S5 row M19 calls it test support. |
| `crates/wz-session-mcu/src/control_port.rs` | S5 | |
| `crates/wz-session-mcu/src/decision_log.rs` | S5 | |
| `crates/wz-session-mcu/src/dial.rs` | S5 | |
| `crates/wz-session-mcu/src/get_mailbox.rs` | S5 | |
| `crates/wz-session-mcu/src/group_drive.rs` | S5 | |
| `crates/wz-session-mcu/src/group_drive/driver.rs` | S5 | |
| `crates/wz-session-mcu/src/group_drive/lent_tx.rs` | S5 | |
| `crates/wz-session-mcu/src/group_drive/stage.rs` | S5 | |
| `crates/wz-session-mcu/src/group_drive/tx_state.rs` | S5 | |
| `crates/wz-session-mcu/src/latest.rs` | S10 | |
| `crates/wz-session-mcu/src/lib.rs` | S5, S10 | |
| `crates/wz-session-mcu/src/memory.rs` | S5 | |
| `crates/wz-session-mcu/src/node_opening.rs` | S5 | |
| `crates/wz-session-mcu/src/run_arena.rs` | S10 | |
| `crates/wz-session-mcu/src/slot_active.rs` | S10 | |
| `crates/wz-session-mcu/src/slot_admin.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_client.rs` | S10 | |
| `crates/wz-session-mcu/src/slot_dial.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_getter.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_group.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_host.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_listener.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_listener/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-session-mcu/src/slot_node.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_plane.rs` | S10 | |
| `crates/wz-session-mcu/src/slot_publisher.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_querier.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_replay.rs` | S5 | |
| `crates/wz-session-mcu/src/slot_schedule.rs` | S5 | |
| `crates/wz-session-mcu/src/test_heap.rs` | excluded: test | The allocator of the unit tests, which refuses every allocation of a thread that asks it to; compiled only under `#[cfg(all(test, not(feature = "session-slot")))]` (`lib.rs:83`). |
| `crates/wz-shm-host/src/lib.rs` | S5 | |
| `crates/wz-shm-host/src/shm_auth_segment.rs` | S5 | |
| `crates/wz-shm-host/src/shm_buffer.rs` | S5 | |
| `crates/wz-shm-host/src/shm_reader.rs` | S5 | |
| `crates/wz-spi-scb/src/lib.rs` | S9 | |
| `crates/wz-spi-scb/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-statechart-bridge/src/lib.rs` | S9 | |
| `crates/wz-storage-filesystem/src/datainfo.rs` | S5 | |
| `crates/wz-storage-filesystem/src/keypath.rs` | S5 | |
| `crates/wz-storage-filesystem/src/lib.rs` | S5 | |
| `crates/wz-storage-host/src/aligner.rs` | S6 | |
| `crates/wz-storage-host/src/aligner/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage-host/src/garbage_collector.rs` | S6 | |
| `crates/wz-storage-host/src/lib.rs` | S6 | |
| `crates/wz-storage-host/src/manager.rs` | S6 | |
| `crates/wz-storage-host/src/manager/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage-host/src/periodic.rs` | S6 | |
| `crates/wz-storage-host/src/plugin.rs` | S6 | |
| `crates/wz-storage-host/src/plugin/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage-host/src/replication.rs` | S6 | |
| `crates/wz-storage-host/src/replication/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage-host/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage-volumes/src/dynamic_volume.rs` | S5 | |
| `crates/wz-storage-volumes/src/dynamic_volume/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage-volumes/src/lib.rs` | S5 | |
| `crates/wz-storage-volumes/src/volume_build.rs` | S5 | |
| `crates/wz-storage-volumes/src/volume_build/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage/src/lib.rs` | S6 | |
| `crates/wz-storage/src/replica_exchange.rs` | S6 | |
| `crates/wz-storage/src/replica_exchange/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-storage/src/storage_aligner.rs` | S6 | |
| `crates/wz-storage/src/storage_backend.rs` | S6 | |
| `crates/wz-storage/src/storage_config.rs` | S6 | |
| `crates/wz-storage/src/storage_history.rs` | S6 | |
| `crates/wz-storage/src/storage_manager.rs` | S6 | |
| `crates/wz-storage/src/storage_plugin_config.rs` | S6 | |
| `crates/wz-storage/src/storage_replication.rs` | S6 | |
| `crates/wz-storage/src/storage_service.rs` | S6 | |
| `crates/wz-storage/src/storage_state.rs` | S6 | |
| `crates/wz-storage/src/storage_strip_prefix.rs` | S6 | |
| `crates/wz-storage/src/storage_volume.rs` | S6 | |
| `crates/wz-switchboard-codegen/src/lib.rs` | S10 | |
| `crates/wz-switchboard-schema/src/lib.rs` | S10 | |
| `crates/wz-tls-mbedtls/src/arena.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/channel.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/datagram.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/es256.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/ffi.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/lib.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/lock.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/quic.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/refusal.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/sha256.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/stream.rs` | S9 | |
| `crates/wz-tls-mbedtls/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-tls-mbedtls/src/tests/psk/tls12_peer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-tls-mbedtls/src/windows_entropy.rs` | excluded: test | Test-only: its one `mod` is under `cfg(all(test, windows, feature = "vendored"))` (`lib.rs:58`). |
| `crates/wz-tls-pem/src/lib.rs` | S9 | |
| `crates/wz-tls-record/src/capture.rs` | S9 | |
| `crates/wz-tls-record/src/keylog.rs` | S9 | |
| `crates/wz-tls-record/src/lib.rs` | S9 | |
| `crates/wz-tls-record/src/pass.rs` | S9 | |
| `crates/wz-tls-record/src/quic.rs` | S9 | |
| `crates/wz-tls-record/src/quic/connection.rs` | S9 | |
| `crates/wz-tls-record/src/quic/fixture.rs` | excluded: test | QUIC packet builders for fixtures, compiled under `cfg(any(test, feature = "fixtures"))` (`quic.rs:56`); the feature's only consumer is a dev-dependency. |
| `crates/wz-tls-rustls/src/channel.rs` | S9 | |
| `crates/wz-tls-rustls/src/expiry.rs` | S9 | |
| `crates/wz-tls-rustls/src/lib.rs` | S9 | |
| `crates/wz-tls-rustls/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-tls-rustls/src/tests/channel.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-tls-rustls/src/trust.rs` | S9 | |
| `crates/wz-tls-rustls/src/verify.rs` | S9 | |
| `crates/wz-volume-abi/src/lib.rs` | S10 | |
| `crates/wz-volume-abi/src/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-workload/src/arrivals.rs` | S10 | |
| `crates/wz-workload/src/lib.rs` | S10 | |
| `crates/wz-workload/src/mutation.rs` | S10 | |
| `crates/wz-workload/src/pacing.rs` | S10 | |
| `crates/wz-workload/src/payload.rs` | S10 | |
| `crates/wz-zenoh-buffers/src/bbuf.rs` | S6 | |
| `crates/wz-zenoh-buffers/src/lib.rs` | S6 | |
| `crates/wz-zenoh-buffers/src/slice.rs` | S6 | |
| `crates/wz-zenoh-buffers/src/vec.rs` | S6 | |
| `crates/wz-zenoh-buffers/src/zbuf.rs` | S6 | |
| `crates/wz-zenoh-buffers/src/zslice.rs` | S6 | |
| `crates/wz-zenoh-codec/src/common/extension.rs` | S6 | |
| `crates/wz-zenoh-codec/src/common/mod.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/encoding.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/locator.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/mod.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/shm.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/timestamp.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/wire_expr.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/zbuf.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/zenohid.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/zint.rs` | S6 | |
| `crates/wz-zenoh-codec/src/core/zslice.rs` | S6 | |
| `crates/wz-zenoh-codec/src/lib.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/declare.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/interest.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/mod.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/oam.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/push.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/request.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/response.rs` | S6 | |
| `crates/wz-zenoh-codec/src/network/timestamp_stack.rs` | S6 | |
| `crates/wz-zenoh-codec/src/scouting/hello.rs` | S6 | |
| `crates/wz-zenoh-codec/src/scouting/mod.rs` | S6 | |
| `crates/wz-zenoh-codec/src/scouting/scout.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/batch.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/close.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/fragment.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/frame.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/init.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/join.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/keepalive.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/mod.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/oam.rs` | S6 | |
| `crates/wz-zenoh-codec/src/transport/open.rs` | S6 | |
| `crates/wz-zenoh-codec/src/zenoh/del.rs` | S6 | |
| `crates/wz-zenoh-codec/src/zenoh/err.rs` | S6 | |
| `crates/wz-zenoh-codec/src/zenoh/mod.rs` | S6 | |
| `crates/wz-zenoh-codec/src/zenoh/put.rs` | S6 | |
| `crates/wz-zenoh-codec/src/zenoh/query.rs` | S6 | |
| `crates/wz-zenoh-codec/src/zenoh/reply.rs` | S6 | |
| `crates/wz-zenoh-collections/src/int_hash_map.rs` | S6 | |
| `crates/wz-zenoh-collections/src/lib.rs` | S6 | |
| `crates/wz-zenoh-collections/src/ring_buffer.rs` | S6 | |
| `crates/wz-zenoh-collections/src/single_or_box_hashset.rs` | S6 | |
| `crates/wz-zenoh-collections/src/single_or_vec.rs` | S6 | |
| `crates/wz-zenoh-collections/src/stack_buffer.rs` | S6 | |
| `crates/wz-zenoh-config/src/connection_retry.rs` | S6 | |
| `crates/wz-zenoh-config/src/defaults.rs` | S6 | |
| `crates/wz-zenoh-config/src/gateway.rs` | S6 | |
| `crates/wz-zenoh-config/src/include.rs` | S6 | |
| `crates/wz-zenoh-config/src/lib.rs` | S6 | |
| `crates/wz-zenoh-config/src/mode_dependent.rs` | S6 | |
| `crates/wz-zenoh-config/src/qos.rs` | S6 | |
| `crates/wz-zenoh-config/src/wrappers.rs` | S6 | |
| `crates/wz-zenoh-core/src/lib.rs` | S6 | |
| `crates/wz-zenoh-core/src/macros.rs` | S6 | |
| `crates/wz-zenoh-ext/src/advanced_cache.rs` | S6 | |
| `crates/wz-zenoh-ext/src/advanced_cache/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-ext/src/advanced_publisher.rs` | S6 | |
| `crates/wz-zenoh-ext/src/advanced_publisher/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-ext/src/advanced_subscriber.rs` | S6 | |
| `crates/wz-zenoh-ext/src/advanced_subscriber/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-ext/src/group.rs` | S6 | |
| `crates/wz-zenoh-ext/src/lib.rs` | S6 | |
| `crates/wz-zenoh-ext/src/publication_cache.rs` | S6 | |
| `crates/wz-zenoh-ext/src/publication_cache/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-ext/src/publisher_ext.rs` | S6 | |
| `crates/wz-zenoh-ext/src/querying_subscriber.rs` | S6 | |
| `crates/wz-zenoh-ext/src/querying_subscriber/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-ext/src/serialization.rs` | S6 | |
| `crates/wz-zenoh-ext/src/serialization/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-ext/src/session_ext.rs` | S6 | |
| `crates/wz-zenoh-ext/src/subscriber_ext.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/borrowed.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/canon.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/format.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/format/parsing.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/format/support.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/format/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-keyexpr/src/key_expr/fuzzer.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/include.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/intersect.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/intersect/classical.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/mod.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/owned.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/key_expr/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/arc_tree.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/box_tree.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/impls.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/impls/hashmap_impl.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/impls/keyed_set_impl.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/impls/vec_set_impl.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/iters.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/iters/tree_iter.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/support.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/tests.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/traits.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/keyexpr_tree/traits/default_impls.rs` | S6 | |
| `crates/wz-zenoh-keyexpr/src/lib.rs` | S6 | |
| `crates/wz-zenoh-macros/src/annotate.rs` | S6 | |
| `crates/wz-zenoh-macros/src/format_macros.rs` | S6 | |
| `crates/wz-zenoh-macros/src/internal_trait.rs` | S6 | |
| `crates/wz-zenoh-macros/src/lib.rs` | S6 | |
| `crates/wz-zenoh-macros/src/runtime_derive.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/common/extension.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/common/mod.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/cowstr.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/encoding.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/endpoint.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/locator.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/mod.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/parameters.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/region.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/resolution.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/whatami.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/core/wire_expr.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/lib.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/declare.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/interest.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/mod.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/oam.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/push.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/request.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/response.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/network/timestamp_stack.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/scouting/hello.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/scouting/mod.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/scouting/scout.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/close.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/fragment.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/frame.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/init.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/join.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/keepalive.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/mod.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/oam.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/transport/open.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/zenoh/del.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/zenoh/err.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/zenoh/mod.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/zenoh/put.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/zenoh/query.rs` | S6 | |
| `crates/wz-zenoh-protocol/src/zenoh/reply.rs` | S6 | |
| `crates/wz-zenoh-result/src/lib.rs` | S6 | |
| `crates/wz-zenoh-runtime/src/lib.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/buffer/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/buffer/traits.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/buffer/typed.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/buffer/zshm.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/buffer/zshmmut.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/cleanup.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/client/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/client/shm_client.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/client/shm_segment.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/client_storage/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/common/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/common/types.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/common/with_id.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/posix_shm_client.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/posix_shm_provider_backend.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/posix_shm_provider_backend_binary_heap.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/posix_shm_provider_backend_buddy.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/posix_shm_provider_backend_talc.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/posix_shm_segment.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/protocol_implementations/posix/protocol_id.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/provider/chunk.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/provider/memory_layout.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/provider/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/provider/shm_provider.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/provider/shm_provider_backend.rs` | S6 | |
| `crates/wz-zenoh-shm/src/api/provider/types.rs` | S6 | |
| `crates/wz-zenoh-shm/src/cleanup.rs` | S6 | |
| `crates/wz-zenoh-shm/src/header/chunk_header.rs` | S6 | |
| `crates/wz-zenoh-shm/src/header/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/init.rs` | S6 | |
| `crates/wz-zenoh-shm/src/lib.rs` | S6 | |
| `crates/wz-zenoh-shm/src/metadata/allocated_descriptor.rs` | S6 | |
| `crates/wz-zenoh-shm/src/metadata/descriptor.rs` | S6 | |
| `crates/wz-zenoh-shm/src/metadata/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/metadata/segment.rs` | S6 | |
| `crates/wz-zenoh-shm/src/metadata/storage.rs` | S6 | |
| `crates/wz-zenoh-shm/src/metadata/subscription.rs` | S6 | |
| `crates/wz-zenoh-shm/src/posix_shm/array.rs` | S6 | |
| `crates/wz-zenoh-shm/src/posix_shm/cleanup.rs` | S6 | |
| `crates/wz-zenoh-shm/src/posix_shm/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/posix_shm/segment.rs` | S6 | |
| `crates/wz-zenoh-shm/src/posix_shm/struct_in_shm.rs` | S6 | |
| `crates/wz-zenoh-shm/src/reader.rs` | S6 | |
| `crates/wz-zenoh-shm/src/segment_cache.rs` | S6 | |
| `crates/wz-zenoh-shm/src/shm/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/shm/unix.rs` | S6 | |
| `crates/wz-zenoh-shm/src/shm/windows.rs` | S6 | |
| `crates/wz-zenoh-shm/src/version.rs` | S6 | |
| `crates/wz-zenoh-shm/src/watchdog/confirmator.rs` | S6 | |
| `crates/wz-zenoh-shm/src/watchdog/mod.rs` | S6 | |
| `crates/wz-zenoh-shm/src/watchdog/periodic_task.rs` | S6 | |
| `crates/wz-zenoh-shm/src/watchdog/validator.rs` | S6 | |
| `crates/wz-zenoh-sync/src/cache.rs` | S6 | |
| `crates/wz-zenoh-sync/src/condition.rs` | S6 | |
| `crates/wz-zenoh-sync/src/event.rs` | S6 | |
| `crates/wz-zenoh-sync/src/fifo_queue.rs` | S6 | |
| `crates/wz-zenoh-sync/src/lib.rs` | S6 | |
| `crates/wz-zenoh-sync/src/lifo_queue.rs` | S6 | |
| `crates/wz-zenoh-sync/src/mvar.rs` | S6 | |
| `crates/wz-zenoh-sync/src/object_pool.rs` | S6 | |
| `crates/wz-zenoh-sync/src/signal.rs` | S6 | |
| `crates/wz-zenoh-task/src/lib.rs` | S6 | |
| `crates/wz-zenoh-util/src/ffi/mod.rs` | S6 | |
| `crates/wz-zenoh-util/src/ffi/win.rs` | S6 | |
| `crates/wz-zenoh-util/src/lib.rs` | S6 | |
| `crates/wz-zenoh-util/src/lib_loader.rs` | S6 | |
| `crates/wz-zenoh-util/src/lib_search_dirs.rs` | S6 | |
| `crates/wz-zenoh-util/src/log.rs` | S6 | |
| `crates/wz-zenoh-util/src/net/mod.rs` | S6 | |
| `crates/wz-zenoh-util/src/time_range.rs` | S6 | |
| `crates/wz-zenoh-util/src/timer.rs` | S6 | |
| `crates/wz-zenoh/src/api/admin.rs` | S6 | |
| `crates/wz-zenoh/src/api/admin_keys.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/close.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/info.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/info_links.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/info_transport.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/liveliness.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/matching_listener.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/mod.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/publisher.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/querier.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/query.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/queryable.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/reply.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/sample.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/scouting.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/session.rs` | S6 | |
| `crates/wz-zenoh/src/api/builders/subscriber.rs` | S6 | |
| `crates/wz-zenoh/src/api/bytes.rs` | S6 | |
| `crates/wz-zenoh/src/api/cancellation.rs` | S6 | |
| `crates/wz-zenoh/src/api/config.rs` | S6 | |
| `crates/wz-zenoh/src/api/declaration_watch.rs` | S6 | |
| `crates/wz-zenoh/src/api/encoding.rs` | S6 | |
| `crates/wz-zenoh/src/api/handlers/callback.rs` | S6 | |
| `crates/wz-zenoh/src/api/handlers/fifo.rs` | S6 | |
| `crates/wz-zenoh/src/api/handlers/mod.rs` | S6 | |
| `crates/wz-zenoh/src/api/handlers/ring.rs` | S6 | |
| `crates/wz-zenoh/src/api/info.rs` | S6 | |
| `crates/wz-zenoh/src/api/key_expr.rs` | S6 | |
| `crates/wz-zenoh/src/api/liveliness.rs` | S6 | |
| `crates/wz-zenoh/src/api/library_plugin.rs` | S6 | |
| `crates/wz-zenoh/src/api/loader.rs` | S6 | |
| `crates/wz-zenoh/src/api/matching.rs` | S6 | |
| `crates/wz-zenoh/src/api/mod.rs` | S6 | |
| `crates/wz-zenoh/src/api/plugin_control.rs` | S6 | |
| `crates/wz-zenoh/src/api/plugins.rs` | S6 | |
| `crates/wz-zenoh/src/api/program_transport.rs` | S6 | |
| `crates/wz-zenoh/src/api/publisher.rs` | S6 | |
| `crates/wz-zenoh/src/api/querier.rs` | S6 | |
| `crates/wz-zenoh/src/api/query.rs` | S6 | |
| `crates/wz-zenoh/src/api/queryable.rs` | S6 | |
| `crates/wz-zenoh/src/api/receive_watch.rs` | S6 | |
| `crates/wz-zenoh/src/api/runtime.rs` | S6 | |
| `crates/wz-zenoh/src/api/runtime_admin.rs` | S6 | |
| `crates/wz-zenoh/src/api/sample.rs` | S6 | |
| `crates/wz-zenoh/src/api/scouting.rs` | S6 | |
| `crates/wz-zenoh/src/api/selector.rs` | S6 | |
| `crates/wz-zenoh/src/api/session.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/advanced_host.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/advanced_host/tests.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/coop_engine/group.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/coop_engine/links.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/auth.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/callbacks.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/compression.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/gossip.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/handshake.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/interceptors.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/known_tokens.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/lean_transport.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/links.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/multilink.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/node_admin.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/own_puts.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/peer_admin.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/plugins.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/program_calls.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/queries.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/regions.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/router_clients.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/router_rules.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/routers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/session_lifecycle.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/shared_memory.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/stamps.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/through_a_peer.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/coop_engine/tests/two_peers.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/port_glue.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/query_glue.rs` | S6 | |
| `crates/wz-zenoh/src/api/session/span_witness.rs` | excluded: test | The recorder the span tests of both engines share; reached only by `mod span_witness` under `all(test, feature = "engine-tokio")` (`session.rs`) and by the system layer's `spans.rs`. |
| `crates/wz-zenoh/src/api/session/tests/admin_bytes.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session/tests/declaration_watch.rs` | excluded: test | Test-only file by its name. |
| `crates/wz-zenoh/src/api/session_lifecycle.rs` | S6 | |
| `crates/wz-zenoh/src/api/shm.rs` | S6 | |
| `crates/wz-zenoh/src/api/sim_world.rs` | excluded: test | The simulated world of the unit tests: sessions opened for a driver over a transport the program supplies, turned from the test's thread; compiled only under `#[cfg(test)]` (`crates/wz-zenoh/src/api/mod.rs`). |
| `crates/wz-zenoh/src/api/subscriber.rs` | S6 | |
| `crates/wz-zenoh/src/api/time_base.rs` | S6 | |
| `crates/wz-zenoh/src/api/timestamp_stack.rs` | S6 | |
| `crates/wz-zenoh/src/lib.rs` | S6 | |
| `crates/wz-zenoh/src/net/mod.rs` | S6 | |
| `crates/wz-zenoh/src/net/runtime.rs` | S6 | |
