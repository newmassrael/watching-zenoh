# zenoh-pico's own API tests on the pico C ABI: the last two programs

Two of zenoh-pico's `tests/z_api_*_test.c` did not run against wz's pico C ABI in the integration
lane (`crates/wz-integration-tests/tests/it/files/pico_upstream_api_tests_on_wz.rs`, run-ci Layer
Z, `a.pico-api.shortfall` in `deploy/completeness_ratchet.json`): `z_api_source_info_test` and
`z_api_admin_space_test`. Both were held by a pin test that names the pico-private symbols the
program cannot link against wz, and the real library ran both (`Control::RunsBesideAZenohd`).
This note reads each program, lists what it calls and asserts, sets that against what the ABI
does, and states the design of each change and what is left.

The finding first: neither program fails on a behaviour wz lacks in the plane it is named for.
Source info is carried end to end already (put, delete, publisher, querier, get, query and reply,
remote and session-local), and the admin space's `@/<zid>/pico/**` documents are answered by
`crates/wz-capi-pico/src/admin_space.rs`. What stops the programs is how they READ: through
pico's concrete structs and its private helpers, which an opaque-handle drop-in does not have
unless it chooses to lay them out.

## `z_api_source_info_test`

### What it calls and asserts

`vendor/zenoh-pico/tests/z_api_source_info_test.c`, built only with publication, subscription,
query, queryable and the unstable API (the integration arm has all five).

| Case | Calls | Asserts |
|---|---|---|
| put / delete, remote subscriber (fifo) | `z_put` / `z_delete` with `opt.source_info`, or a publisher's `z_publisher_put` / `z_publisher_delete`; `z_session_id`, `z_publisher_id`, `z_source_info_new`, `z_random_u32` | the sample's payload by `z_bytes_to_string`; `z_sample_source_info` non-null; `z_source_info_id` / `z_source_info_sn` equal what was sent (zid all 16 bytes, eid, sn) |
| put, session-local subscriber (closure), `Z_FEATURE_LOCAL_SUBSCRIBER` | the same, the subscriber on the publishing session, its callback typed `void (*)(_z_sample_t *, void *)` | `sample->kind`, the payload by `_z_bytes_len(&sample->payload)` and `_z_bytes_to_buf`, and `sample->source_info._source_id` / `._source_sn`, all read as struct members |
| get / querier get, remote and session-local queryable | `z_get` / `z_querier_get` with `opt.source_info`, `z_querier_id`, `z_queryable_id`, `z_query_source_info`, `z_query_reply` with `opts.source_info`, `z_reply_ok` | the query's `si->_source_id` / `si->_source_sn` (a `z_source_info_t` read as a struct), and the reply sample's source info equal what each side sent |

### What wz did differently

1. The sample a callback is handed is `SampleMarshal` (`crates/wz-capi-pico/src/pubsub.rs`),
   which reproduced pico's `_z_sample_t` only through `payload` (for upstream's `z_pong.c`).
   `sample->kind` and `sample->source_info` read whatever wz kept there.
2. `_z_bytes_len` and `_z_bytes_to_buf` were not exported. pico declares them in
   `include/zenoh-pico/collections/bytes.h`, which the program includes.
3. Everything else was already there: `z_source_info_t` is pico's 24-byte layout (a program
   allocates it and reads its members), the query's source info is a `z_source_info_t` in the
   query marshal, a session-local put carries its options' source info into the loopback sample
   (`PublishOptions::loopback_sample`), and the interop legs `wz_source_info_to_pico_zsub`,
   `wz_del_source_info_to_pico_zsub`, `wz_query_source_info_to_pico_zqueryable` and
   `wz_reply_source_info_to_pico_zget` hold the wire.

### Design

The sample view IS pico's `_z_sample_t`, member for member, followed by wz's own fields. The
decode already put the source info and the kind in the `SampleRef` the marshal views; the marshal
writes the two into pico's members when it is made, the way it already wrote `payload`:

| `_z_sample_t` member | LP64 offset | in the marshal |
|---|---|---|
| `keyexpr` | 0 | inert, zeroes (`z_sample_keyexpr` answers it) |
| `payload` | 48 | the borrowed payload view, as before |
| `timestamp` | 80 | inert, zeroes (`z_sample_timestamp`) |
| `encoding` | 112 | inert, zeroes (`z_sample_encoding`) |
| `kind` | 152 | written; `z_sample_kind` reads this member |
| `qos` | 156 | inert |
| `attachment` | 160 | inert (`z_sample_attachment`) |
| `reliability` | 192 | inert (`z_sample_reliability`) |
| `source_info` | 196 | written, pico's null one when none was carried; `z_sample_source_info` hands out this member, or null when none was carried |

Each member is a `#[repr(C)]` field of the same C shape, so a 32-bit target places them by its
own alignment of a 64-bit word as its C compiler does; the LP64 offsets are held by `const`
assertions. The source-info view that was written lazily into the marshal's views is gone: the
member is the view. The members no program reads as a struct member stay zeroes and keep their
lazily written accessor views, so a callback still converts nothing it does not ask for.

The two readers are thin exports in `crates/wz-capi-pico/src/bytes.rs`: `_z_bytes_len` is
`z_bytes_len` (the sum over every segment), and `_z_bytes_to_buf` copies the first `len` bytes of
the payload, whose segments lie one after another, and answers the count, as pico's does.

With both, the program runs as upstream wrote it, and the lane moves it from its pin to
`upstream_tests!` (`routed`, beside a zenohd).

### Price

Not measured here; the size ledger and the stack gates read it on the merged tree.

- The marshal grows by `sizeof(_z_sample_t)` less the 80 bytes it had and the 24-byte source-info
  view it no longer keeps: about 120 bytes on LP64, about 80 on a 32-bit ARM target. A marshal
  lives on the stack of each subscriber callback, inside each kept sample (`KeptSample`, the
  `Kind::Sample` pool slot) and inside each reply (`ReplyMarshal`, the `Kind::Reply` slot), so
  the pool rows grow by that much per slot; the rows read `size_of` and follow.
- Per callback: one 4-byte and one 24-byte store, and the inert members zeroed (about 120 bytes).
- Text: the zeroing and the two stores in the marshal's constructor, a few tens of bytes; the two
  exports, one a jump to `z_bytes_len` and one a bounded copy.
- `pico-api-coop-nostd` (the `host-peer` profile: the cooperative engine, peer, advanced, the
  unstable API, connectivity) includes all of it: none of it is behind a feature, because the
  members are those of pico's public `z_loaned_sample_t` in every configuration and the two
  readers are declared by pico's headers in every configuration.

## `z_api_admin_space_test`

### What it calls and asserts

`vendor/zenoh-pico/tests/z_api_admin_space_test.c`, built with `Z_FEATURE_ADMIN_SPACE`; its last
case also needs connectivity, unicast, TCP, multi-thread, publication and both session-local
switches, all of which the integration arm has.

| Case | Calls | Asserts |
|---|---|---|
| start / stop, auto start | `zp_start_admin_space`, `zp_stop_admin_space`, `z_open_options_t.auto_start_admin_space` | `_Z_RC_IN_VAL(zs)->_admin_space_queryable_id` is 0 when stopped and above 0 when running |
| a query while stopped / started / stopped | `z_get` on `@/<zid>/pico/**` from a second session, a fifo of replies | no reply, then some, then none |
| each endpoint (`pico`, `session`, `transports`, `transports/0`, `transports/0/peers`, each peer) | `z_get` on the exact key, `z_reply_ok`, `z_sample_keyexpr`, `z_sample_encoding`, `z_bytes_to_string` | exactly the expected replies, each `application/json`; the documents' text checked against `_Z_RC_IN_VAL(zs)`: `_local_zid`, `_mode`, `_tp._type`, `_tp._transport._unicast._common._link` (its `_type`, `_endpoint._locator._protocol` / `_address`, `_cap`), and the `_peers` slist of `_z_transport_peer_unicast_t` |
| connectivity half | a session-local `z_get` on `@/<zid>/session/**`; subscribers on `@/<zid>/session/transport/unicast/*` and `.../*/link/*` | transport documents with `zid`, `whatami`, `is_qos`, `is_shm`; link documents with `src`, `dst`, `"group":null`, `mtu`, `is_reliable`, `is_streamed` and no `zid`; a PUT of each when a third session connects and a DELETE of each when it leaves, link first; none of it seen by another session |

It builds its keys with `_z_keyexpr_append_str` (an inline call of `_z_keyexpr_append_substr`),
keeps the replies in a list made by `_Z_LIST_DEFINE` (`_z_list_push`, `_z_list_find`,
`_z_list_len`, `_z_list_free`), walks pico's peer list with `_z_slist_next` / `_z_slist_value` /
`_z_slist_len`, and searches the documents with `_z_strstr`.

### What wz does differently

1. `_z_keyexpr_append_substr` (and `_z_keyexpr_append_suffix`, `_z_keyexpr_append_str_array`)
   were not exported. They are declared in `include/zenoh-pico/api/primitives.h`, beside the
   public calls; the admin-space test builds every key with them.
2. The list, slist and string helpers are pico's collections, private to it
   (`include/zenoh-pico/collections/`); the test uses them as its own bookkeeping.
3. `_Z_RC_IN_VAL(zs)` is `zs->_val`. In wz that word is the place of `PicoSessionHandle`, not a
   `_z_session_t`, so every read of `_local_zid`, `_mode`, `_tp` and
   `_admin_space_queryable_id` reads wz's own state. The pico half of the documents is served,
   with pico's keys, order, encoder and encoding.
4. The connectivity half is not served: no session-local queryable on `@/<zid>/session/**`, and
   no session-local PUT / DELETE on a transport's or a link's arrival and departure
   (`admin_space.rs` states why it was left out while the session-local switches were off).

### Design

**Done in this change.** The keyexpr append family (1) is exported in
`crates/wz-capi-pico/src/keyexpr.rs`, as pico defines it (`src/api/api.c`): the text viewed
unchecked and joined after a `/` by `z_keyexpr_join`, which canonizes the whole; an empty key
becomes a copy of the appended one; an empty key with nothing to append is `_Z_ERR_INVALID`; a
refused join leaves the key as it was. The pin drops `_z_keyexpr_append_substr` from the symbols
wz lacks.

**Not done: the session struct (3).** A drop-in reproduces pico's layout where a public type IS a
concrete struct a program may read (the sample, the source info, the connectivity values). The
session is the opposite case: `z_loaned_session_t` is an rc whose value is pico's internal
`_z_session_t`, which holds the transport union with its mutexes, buffers and tasks, the
resource tables and the peer list, whose size moves with nearly every switch. Laying a live
mirror of it under `_val` would mean keeping a second, pico-shaped copy of the session's peers
and link up to date on every change, for reads no public call makes. That is not done. The
textbook route is the one this lane already takes for `z_client_test`
(`CLIENT_TEST_PUBLIC_API`): exact-match corrections that replace each private read with the public
call that means the same. Most have one: `_local_zid` is `z_info_zid`; the transport's type, its
link and its peers are `z_info_transports` / `z_info_links` and their accessors (connectivity is
on in the arm); `_z_strstr` is a bounded `memmem`; the list and slist are an array. Two have
none, and a correction for them changes what the program asserts rather than how it reads it:

- `_admin_space_queryable_id > 0`: no public call says whether the admin space runs. Its public
  meaning is that a remote `z_get` on `@/<zid>/pico` is answered, which the program asserts
  separately in its third case.
- `_mode`: no public call answers a session's own role. The program opens every session from
  `z_config_default` (pico's default mode, `client`) or with an explicit `Z_CONFIG_MODE_KEY`, so
  the correction can read the mode from the config the program itself built, before `z_open`.

These two are the owner's call (whether a correction may restate an assertion through another
observable); until then the program stays pinned against wz, its control keeps running it on the
real library, and `a.pico-api.shortfall` reads 1.

**Not done: the connectivity half (4).** It is a behaviour wz lacks, independent of how the test
reads, and it is designed here so that it lands on its own:

- In `zp_start_admin_space`, with `connectivity`, `local-queryable` and `local-subscriber`, a
  second queryable on `@/<zid>/session/**` declared session-local (`Locality::SessionLocal`, the
  `declare_queryable_on` path `PlainQueryable::declare` already calls with the default
  locality), answering from `face_snapshots` the documents pico writes in
  `_ze_admin_space_encode_connectivity_transport_payload` and
  `_ze_admin_space_encode_connectivity_link_payload`: the transport at
  `@/<zid>/session/transport/unicast/<peer>`, its link at `.../<peer>/link/<peer>` (pico names a
  unicast link by its peer).
- A transport and a link events listener declared by the admin space on its own session, as pico
  declares them, publishing each event as a session-local PUT of the document or DELETE of the key
  (`allowed_destination` `SessionLocal`, encoding `application/json`), and undeclared by
  `zp_stop_admin_space` with the queryables (`Running::retract`). The connectivity hub already
  orders a peer's events as pico does (transport then link on arrival, link then transport on
  departure), so the published order follows.
- Price: the documents are short JSON written per query or per event. At pico's cost means no
  intermediate allocation: each document is written straight into the reply's or the put's
  payload through `wz_session_core::text_out`, the writer the connectivity plane already uses,
  rather than through `String`s as the pico half is today. `pico-api-coop-nostd` excludes all of
  it: its profile has neither `admin-space` nor the session-local switches, as zenoh-pico's
  default build has neither.

### Price of what is done

Three exported functions over `z_keyexpr_join` / `z_keyexpr_clone` and a view: an estimated few
hundred bytes of text, not measured here, and no data. They are not behind a feature: pico's
`api/primitives.h` declares them in every configuration, so `pico-api-coop-nostd` includes them.

## How the result is read

- The lane: `upstreams_source_info_test_passes_on_wz_beside_a_zenohd` runs the program against
  wz's integration-arm build; `upstreams_admin_space_test_reaches_pico_internals_wz_does_not_export_zenohd_lane`
  pins the eight private symbols left (the list, slist and string helpers). Both under
  `WZ_PICO_API_ORACLE=1` run against the real library.
- The ratchet: `a.pico-api.wz-passes` 17 and `a.pico-api.shortfall` 1, written with the change
  that moves them.
- The unit tests that pin the same observables without a router: the sample's `kind` and
  `source_info` read at pico's offsets of a lent marshal and of a kept copy
  (`pubsub::tests::a_samples_kind_and_source_info_are_its_pico_fields`), the two readers over a
  payload of segments (`bytes::block_tests::picos_private_readers_read_a_payload_of_segments_in_order`),
  and the append family (`keyexpr::append_tests`).
