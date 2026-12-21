# zenoh-pico API tests that read its internals

Status: reference, 2026-11-30.

Two of zenoh-pico's `tests/z_api_*_test.c` do not run against wz's pico C ABI in the integration
lane (`crates/wz-integration-tests/tests/it/files/pico_upstream_api_tests_on_wz.rs`, run-ci Layer
Z): `z_api_source_info_test` and `z_api_admin_space_test`. Each is held by a pin test naming the
pico-private symbols it cannot link against wz, and the real library runs both
(`Control::RunsBesideAZenohd`). This note records what each program reads, what wz implements of
the behaviour it is named for, and how the two are classified.

## 1. The decision

wz's contract is zenoh-pico's PUBLIC C ABI: the calls and the types its headers give a program to
use. It is not pico's private struct layouts nor its `_z_*` internals. Both programs fail on wz
only where they read those, and both behaviours they are named for are implemented through the
public API and held by legs of public calls. So the two programs are classified as reaching the
private layer, the category the program lane already has (`NOT_RUN` in
`scripts/lib/pico_upstream_programs.py`, the `_PRIVATE` reason, each with the reads it makes),
and the completeness scoreboard counts them the way that lane does: in the declared population and
their pins, in neither the wz count nor the original's (`private_internals()`, read by
`scripts/lib/completeness_gate.py`). `a.pico-api.shortfall` moves from 2 to 0 and is locked;
`a.pico-api.wz-passes` stays 16 of 18.

Laying the sample out as pico's `_z_sample_t` and exporting `_z_bytes_*` and
`_z_keyexpr_append_*` was built and taken back (`04053391dc`, `dcb19b8a9c` and their reverts):
it put about 120 bytes on every sample marshal, kept sample and reply in every image, the size twin
`pico-api-coop-nostd` included, to carry pico's internals for two tests that read them.

## 2. `z_api_source_info_test`

### What it reads that is private

Its session-local subscriber's callback is typed `void (*)(_z_sample_t *, void *)` and reads
`sample->kind`, `sample->payload` and `sample->source_info._source_id` / `._source_sn` as struct
members, and the payload with `_z_bytes_len` and `_z_bytes_to_buf` (`collections/bytes.h`). wz's
`z_loaned_sample_t` is a view whose head reproduces `_z_sample_t` only through `payload` (for
upstream's `z_pong.c`); the two readers are not exported. The pin names them.

### What wz implements through the public API

Every assertion the program makes through public calls is a behaviour wz has:

- A put, a delete, a publisher's put and delete, a get, a querier's get and a query reply each
  carry the `source_info` of their options (`z_source_info_new`, `z_session_id`,
  `z_publisher_id`, `z_querier_id`, `z_queryable_id`), on the wire as the source-info
  extension, and the receiver reads it with `z_sample_source_info` / `z_query_source_info`,
  `z_source_info_id` and `z_source_info_sn` (`crates/wz-capi-pico/src/pubsub.rs`, `query.rs`).
  `z_source_info_t` is pico's 24-byte public value, so a program may read its members.
- A session-local put carries its options' source info into the loopback sample
  (`PublishOptions::loopback_sample` in `wz-session-core`), and a session-local get its own
  (`crates/wz-capi-coop/src/tests/local_query.rs`).
- The interop legs that hold it against zenoh-pico itself, each with public calls only:
  `wz_source_info_to_pico_zsub`, `wz_del_source_info_to_pico_zsub`,
  `wz_query_source_info_to_pico_zqueryable`, `wz_reply_source_info_to_pico_zget`,
  `wz_reply_del_source_info_to_pico_zget`, and the differentials
  `pico_source_info_twice_and_diff` and `pico_source_info_remaining_planes_twice_and_diff`
  (`crates/wz-integration-tests/tests/it/files/`).

## 3. `z_api_admin_space_test`

### What it reads that is private

- `_Z_RC_IN_VAL(zs)` (`zs->_val`) as pico's `_z_session_t`: `_local_zid`, `_mode`,
  `_admin_space_queryable_id` (its start / stop cases assert this id), `_tp._type`, the
  transport's `_link` (`_type`, `_endpoint._locator`, `_cap`) and its `_peers` slist of
  `_z_transport_peer_unicast_t`, from which it computes every expected document. In wz that word
  is the place of the session handle, whose state is wz's own.
- `_z_keyexpr_append_substr` (through the inline `_z_keyexpr_append_str`), the reply list made by
  `_Z_LIST_DEFINE` (`_z_list_push`, `_z_list_find`, `_z_list_len`, `_z_list_free`),
  `_z_slist_next` / `_z_slist_value` / `_z_slist_len`, and `_z_strstr`. The pin names the nine
  symbols.

Mirroring `_z_session_t` under `_val` would mean a second, pico-shaped copy of the session's
transport, link and peers kept up to date for reads no public call makes; it is not done.

### What wz implements through the public API

- `zp_start_admin_space`, `zp_stop_admin_space` and `z_open_options_t.auto_start_admin_space`
  (`crates/wz-capi-pico/src/admin_space.rs`, feature `admin-space`): one queryable on
  `@/<zid>/pico/**` answering pico's documents (`pico`, `pico/session`,
  `pico/session/transports`, `.../transports/0`, `.../transports/0/peers` and each peer), in
  pico's order, `application/json`, written and escaped as pico's encoder writes them.
- Held by public calls: `crates/wz-capi-pico/tests/it/files/admin_space_roundtrip.rs` (a peer's
  `z_get` reads every document while the admin space runs and none before the start or after the
  stop; the open option starts it and defaults off), the unit tests of `admin_space.rs` (the whole
  tree in pico's order, the root document byte for byte, an exact query, another session's key
  space, escaping, link flags), and `crates/wz-capi-pico/tests/snapshot_admin_space.rs`.

### Not implemented, and owned separately

The admin space's connectivity half: with `Z_FEATURE_CONNECTIVITY` and both session-local
switches, pico also answers a session-local query on `@/<zid>/session/**` (a transport document at
`@/<zid>/session/transport/unicast/<peer>` with `zid`, `whatami`, `is_qos`, `is_shm`, and its
link at `.../<peer>/link/<peer>` with `src`, `dst`, `"group":null`, `mtu`, `is_reliable`,
`is_streamed`), and publishes each transport and link arrival as a session-local PUT and each
departure as a DELETE, link before transport (`vendor/zenoh-pico/src/api/admin_space.c` @
`static void _ze_admin_space_publish_link_event(`). `admin_space.rs` states why it was left out
while the session-local switches were off. It is a public behaviour wz lacks, independent of the
test's private reads; its design when it is taken up:

- In `zp_start_admin_space`, with `connectivity`, `local-queryable` and `local-subscriber`, a
  second queryable on `@/<zid>/session/**` declared session-local through the
  `declare_queryable_on` path `PlainQueryable::declare` uses, answering from the face snapshots.
- A transport and a link events listener declared by the admin space on its own session, as pico
  declares them, each event published as a session-local PUT of the document or DELETE of the key,
  undeclared with the queryables at stop. The connectivity hub already orders a peer's events as
  pico does.
- Each document written straight into the reply's or the put's payload through
  `wz_session_core::text_out`, with no intermediate allocation. `pico-api-coop-nostd` excludes it:
  its profile (`configs/profiles/host-peer.conf`) has neither `admin-space` nor the session-local
  switches.

## 4. How it is read

- The program lane: `NOT_RUN` gives each program its own `_PRIVATE` reason naming its reads;
  `private_internals()` is the three API tests that read pico's internals (the two here and
  `z_api_timestamp_test`, which builds a `_z_session_t` by hand).
- The scoreboard: a pinned program in `private_internals()` is in the population and in neither
  count; a test file that runs one is refused, so a program cannot be private on one board and run
  on the other.
- The integration lane is unchanged: both pins still assert the exact private symbols wz lacks,
  and under `WZ_PICO_API_ORACLE=1` both programs still run on the real library.
