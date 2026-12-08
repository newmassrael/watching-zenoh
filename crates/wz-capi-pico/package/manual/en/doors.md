# The library's own doors

What each extension door does, which capability brings it, and the result codes the doors answer.

## Doors by capability

Every door is declared in `zext.h` with its arguments, its results and its refusals; a door of a
capability this build does not have is declared there too and does not link. The capabilities of
this build are listed in `RELEASE-NOTES.md` and `build-statement.json`. Its extension doors:

| Capability | Doors | What they do |
|---|---|---|
| app-transport | `zext_transport_*`, `zext_config_set_transport` | a network stack the program supplies, in place of the system's sockets |
| config-document | `zext_config_apply_document`, `zext_config_apply_file` | a configuration document handed to a config as text or as a file: the mode, endpoints and scouting, and the profile, policies and limits a session opens under, chosen at run time |
| e2e-sender | `zext_e2e_sender_*` | end-to-end protection of a message: a frame built under a profile, a counter per stream |
| e2e-receiver | `zext_e2e_receiver_*` | the receiving judge of protected frames: a verdict per frame, the payload always handed on |
| e2e-sender-demux | options of `zext_e2e_receiver_new` | the judge kept one per sender, keyed by the frame's sender identity |
| e2e-supervision | `zext_stream_supervisor_*` | a deadline per periodic stream, a loss told once, error counts |
| transfer-sender | `zext_transfer_sender_*` | a message larger than one frame cut into segments, each protected as a frame of its own on one stream of an end-to-end sender, and put on a publisher or handed to the program |
| transfer-receiver | `zext_transfer_receiver_*`, `zext_closure_transfer*` | the frames of such a message judged, its segments joined in storage the program lends, and the program told of each transfer completed or let go |
| instance-key | `zext_instance_keyer_*` | the instance of a message read from fields of its payload, a last value per instance |
| message-catalog | `zext_message_catalog_*` | a deployment's messages declared once as JSON5, and the senders, receivers and supervision rows made from it |
| message-payload | `zext_payload_schema_*`, `zext_message_payload_*` | a catalog message's payload set and read by field path under `.proto` files read at run time, its protobuf bytes encoded and decoded |
| replay-cache | `zext_replay_publisher_*`, `zext_replay_subscriber_*` | what each publisher last sent, replayed to a subscriber that arrives later |
| replay-cache | `zext_declare_declaration_listener`, `zext_declaration_listener_*` | the declarations a session's peers make and retract, told to the program |
| shared-key-ids | `zext_config_set_key_ids`, `zext_config_set_key_wire_form` | key ids every node of a deployment shares, used with no declaration first |
| switch-doors | `zext_link_set_from_slots`; the `links` member of the options of `zext_declare_publisher`, `zext_declare_subscriber`, `zext_declare_queryable`, `zext_liveliness_declare_token`, `zext_liveliness_declare_subscriber`, `zext_declare_querier`, `zext_get` and `zext_put` | an entity, a get or a put limited to a set of the session's links, each the upstream call with its options struct as one more argument, refused with `ZEXT_ERR_POLICY_OFF` until a config states `entity-link-restriction` on (`zext_config_set_policy`) |
| keyexpr-on-links | `zext_declare_keyexpr`, `zext_keyexpr_get_link_set` | a key expression declared to the nodes behind a set of links only, and the set a declared key was told to, read back; with switch-doors |
| matching-links | `zext_publisher_get_matching_links`, `zext_querier_get_matching_links` | where a publisher's or a querier's key is matched and routed, link by link |
| link-set-reads | `zext_publisher_get_link_set`, `zext_subscriber_get_link_set`, `zext_queryable_get_link_set`, `zext_querier_get_link_set`, `zext_liveliness_token_get_link_set` | the set each entity was declared on, read back; with switch-doors |
| entity-link-table | `zext_config_set_entity_links` | a config's table of rows that gives an entity declared with no set the set of the first row whose key includes its key, lent by the program or stated by the config's document (`zext/entity-links`); with switch-doors |
| publish-retry | the `retry` member of the options of `zext_put`, `zext_delete`, `zext_publisher_put` and `zext_publisher_delete` | a put or a delete, on a session or through a declared publisher, with a bounded retry for links that have no room; refused with `ZEXT_ERR_POLICY_OFF` until a config states `publisher-admission-retry` on (`zext_config_set_policy`), and with `ZEXT_ERR_UNSUPPORTED` on a link where the put is a chain of fragments longer than its queue |
| key-set-closed | `zext_config_set_key_set` | the closed key set a program lays out for the sessions a config opens: a session whose `key-set` policy resolves `closed` takes a peer's message, a key a peer declares, a reply and a local declaration only as the set admits them, a declaration outside it refused with `ZEXT_ERR_KEY_OUTSIDE_SET` and one in a role the set does not declare with `ZEXT_ERR_KEY_ROLE_UNDECLARED` |
| token-state | `zext_liveliness_token_get_state` | where a liveliness token stands with the peers of the links it may use: pending, opening, active or closed, and the links that hold it, named by the slots of a `zext_link_set_t` |
| conformance-digest | `zext_conformance_digest` | the digest of this build's configuration, equal to `build-statement.json`'s `digest` |
| capability-query | `zext_capability_present` | whether this build has a capability, asked by its stable id (`ZEXT_CAP_*`, declared in every build) |
| config-policy | `zext_config_set_policy`, `zext_config_set_profile` | one policy, or the profile, of the sessions a config opens, stated from code |
| device-requires | `zext_config_get_device_requires` | what an open of a config would ask of the operating system |
| time-base | `zext_time_base_*`, `zext_config_set_time_base` | a time the program supplies in place of the system's clock, which the timers of a session opened from a config naming it run on, for a session run in a simulation |
| (every build) | `zext_session_redeclare` | declarations re-sent |
| get-to-peer | the `destination` member of `zext_get`'s options | a get addressed to one node |
| (every build) | `zext_version_info` | which library a program runs on: its ABI major and revision, the switches that decide its types' layout, and its engine, to compare with what the program was compiled against (`ZEXT_ABI_MAJOR`, `ZEXT_ABI_REVISION`, `ZEXT_LAYOUT`) |
| (multi-threaded arm) | `zext_session_step` | one step of a session opened without its read task, made on the program's own cycle, and what it left: when the session is next due, the links up, what was not sent |
| (multi-threaded arm) | `zext_config_set_drive` | a session the application drives: no read task, every call into the program's transport on the thread that opened it, an open that waits for nothing |

A door whose options hold members of several capabilities (`zext_put`, `zext_delete`,
`zext_publisher_put`, `zext_publisher_delete`, `zext_declare_publisher`, `zext_get`) is in a build
with any one of them, and answers `ZEXT_ERR_UNSUPPORTED` for a member, set, of one this build
does not have.

## Result codes

Each door returns zenoh-pico's result codes, and the library's own, which lie outside their range
and are each named in `zext/errors.h`: `ZEXT_ERR_POLICY_OFF` (-9), a call the build's policy does
not allow, `ZEXT_ERR_UNSUPPORTED` (-10), a call this engine or build does not do, and
`ZEXT_ERR_NOT_FOUND` (-11), a look-up that found nothing; `zext_session_step`
answers `ZEXT_ERR_READ_TASK_RUNS` (-18) while the session's read task runs, and a session the
application drives answers `ZEXT_ERR_APP_DRIVEN` (-19) to a start of the read task,
`ZEXT_ERR_NOT_DRIVE_THREAD` (-20) to a step or a close off its drive thread and
`ZEXT_ERR_STEP_REENTERED` (-21) to a step from inside a step or a transport call; `z_open` answers
`ZEXT_ERR_NO_OWNED_ADDRESS` (-22) for a zid to derive from the node's own address with none
stated ([the zext member](runtime-config.md#the-zext-member)); a declaration a closed key set refuses answers `ZEXT_ERR_KEY_OUTSIDE_SET` (-33)
or `ZEXT_ERR_KEY_ROLE_UNDECLARED` (-34). A door that refuses a text
it reads (a profile, a catalog) writes why into the `z_owned_string_t` it is handed, which the
program drops. The message payload's doors answer a refused call with `ZEXT_ERR_PAYLOAD_PATH`
(-41), `_TYPE` (-42), `_RANGE` (-43), `_ABSENT` (-44) or `_WIRE` (-45), and write its sentence
into the `z_owned_string_t *refusal` each takes last (NULL asks for none).
